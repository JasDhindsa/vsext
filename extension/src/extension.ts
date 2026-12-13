import * as vscode from "vscode";
import * as path from "node:path";
import { access } from "node:fs/promises";
import { randomUUID } from "node:crypto";
import { CompanionClient, runtimeDirectory } from "./client";
import { PullReview, workspaceLabel } from "./protocol";
import { branchLabel, changedFileCount, trackingCounts } from "./git-changes";
import { BranchRepository, countLocalBranches } from "./git-branches";
import {
  confirmPullReview,
  loadPullPanel,
  selectPanelPull,
  reviewSession,
  openRepositoryAction,
  pickAssignedPullRequest,
  revealReviewWindow,
} from "./pull-requests";

interface GitRepository extends BranchRepository {
  rootUri: vscode.Uri;
  state: {
    HEAD?: {
      name?: string;
      commit?: string;
      upstream?: unknown;
      ahead?: number;
      behind?: number;
    };
    indexChanges?: readonly { uri: vscode.Uri }[];
    workingTreeChanges?: readonly { uri: vscode.Uri }[];
    untrackedChanges?: readonly { uri: vscode.Uri }[];
    mergeChanges?: readonly { uri: vscode.Uri }[];
    onDidChange: vscode.Event<void>;
  };
}
interface GitAPI {
  repositories: GitRepository[];
  onDidOpenRepository: vscode.Event<GitRepository>;
  onDidCloseRepository: vscode.Event<GitRepository>;
}
let client: CompanionClient | undefined;
export async function activate(
  context: vscode.ExtensionContext,
): Promise<void> {
  const output = vscode.window.createOutputChannel("Workspace Switcher", {
    log: true,
  });
  context.subscriptions.push(output);
  if (
    !["win32", "darwin"].includes(process.platform) ||
    vscode.env.uiKind !== vscode.UIKind.Desktop ||
    context.extension.extensionKind !== vscode.ExtensionKind.UI
  ) {
    output.info(
      "Native integration requires a local Windows or macOS desktop UI extension host.",
    );
    return;
  }
  const id = randomUUID();
  let git: GitAPI | undefined;
  let branchCount: number | undefined;
  let branchGeneration = 0;
  let branchTimer: ReturnType<typeof setTimeout> | undefined;
  const gitSubscriptions = new Map<GitRepository, vscode.Disposable>();
  const canBrowsePullRequests = () =>
    vscode.workspace.isTrusted && !vscode.env.remoteName;
  const pullRoots = () => {
    if (!canBrowsePullRequests()) return [];
    const roots = new Set<string>();
    let bytes = 0;
    for (const uri of [
      ...(git?.repositories ?? []).map((repo) => repo.rootUri),
      ...(vscode.workspace.workspaceFolders ?? []).map((folder) => folder.uri),
    ]) {
      if (uri.scheme !== "file" || uri.authority) continue;
      const root = uri.with({ query: "", fragment: "" }).toString();
      if (roots.has(root)) continue;
      const size = Buffer.byteLength(root);
      if (bytes + size > 12 * 1024 || roots.size >= 64) continue;
      roots.add(root);
      bytes += size;
    }
    return [...roots].sort();
  };
  const update = () => {
    const folders = vscode.workspace.workspaceFolders ?? [];
    const shortcut = vscode.workspace
      .getConfiguration("workspaceSwitcher")
      .get("globalShortcut", "Alt+Space");
    const uri = vscode.workspace.workspaceFile ?? folders[0]?.uri;
    client?.update({
      id,
      name: workspaceLabel(vscode.workspace.name, folders),
      detail: uri
        ? `${vscode.env.remoteName ? vscode.env.remoteName + " · " : ""}${uri.authority}${uri.path}`
        : "No folder open",
      branch: [
        ...new Set(
          git?.repositories
            .map((repo) => branchLabel(repo.state.HEAD))
            .filter(Boolean),
        ),
      ].join(", "),
      branchCount,
      tracking:
        git?.repositories.length === 1
          ? trackingCounts(git.repositories[0]?.state.HEAD)
          : undefined,
      repositoryActions: canBrowsePullRequests(),
      pullPanel: canBrowsePullRequests(),
      reviewRequests: canBrowsePullRequests(),
      globalShortcut:
        typeof shortcut === "string" && shortcut.length <= 64
          ? shortcut.trim()
          : "",
      pullRequests: canBrowsePullRequests(),
      pullRequestRoots: pullRoots(),
      pullRequestHandoff: true,
      changes:
        git && git.repositories.length > 0
          ? changedFileCount(git.repositories.map((repo) => repo.state))
          : undefined,
      focused: vscode.window.state.focused,
      observedAt: Date.now(),
      uri:
        uri && ["file", "vscode-remote"].includes(uri.scheme)
          ? uri.with({ query: "", fragment: "" }).toString()
          : undefined,
    });
  };
  const refreshBranchCount = () => {
    const current = ++branchGeneration;
    if (branchTimer) clearTimeout(branchTimer);
    const repositories = [...(git?.repositories ?? [])];
    branchTimer = setTimeout(() => {
      void countLocalBranches(repositories).then(
        (count) => {
          if (current !== branchGeneration) return;
          if (branchCount === count) return;
          branchCount = count;
          update();
        },
        () => {
          if (current !== branchGeneration) return;
          branchCount = undefined;
          output.info("Git branch count unavailable.");
          update();
        },
      );
    }, 100);
  };
  const gitChanged = () => {
    if (!client) return;
    update();
    if (git) refreshBranchCount();
  };
  const executable =
    process.platform === "darwin"
      ? path.join(
          context.extensionPath,
          "native",
          "Workspace Switcher.app",
          "Contents",
          "MacOS",
          "workspace-switcher",
        )
      : path.join(context.extensionPath, "native", "workspace-switcher.exe");
  let panelTimer: ReturnType<typeof setTimeout> | undefined;
  const loadPanel = async (requestId: number) => {
    const connection = client;
    if (!connection) return;
    try {
      const { pullRequests: scope } = await connection.list();
      if (!scope?.provider || client !== connection) return;
      const result = await loadPullPanel(executable, scope, (preview) => {
        if (client === connection) connection.publishPanel(requestId, preview);
      });
      if (client === connection) connection.publishPanel(requestId, result);
    } catch {
      if (client === connection)
        connection.publishPanel(requestId, {
          rows: [],
          retryable: true,
          notice: "GitHub is unavailable. Refresh to try again.",
        });
    }
  };
  let reviewing = false;
  const review = async (reveal = false) => {
    if (reviewing) return;
    reviewing = true;
    try {
      const connection = client;
      if (!connection) throw new Error("Enable native integration first.");
      if (reveal) await revealReviewWindow();
      const { pullRequests: scope } = await connection.list();
      if (!scope) throw new Error("Restart Workspace Switcher and try again.");
      const selected = await pickAssignedPullRequest(executable, scope);
      if (selected && client === connection)
        connection.routePullReview(selected);
    } catch (error) {
      void vscode.window.showWarningMessage(
        error instanceof Error ? error.message : String(error),
      );
    } finally {
      reviewing = false;
    }
  };
  let confirmingPullRequest = false;
  const checkoutReview = async (
    review: PullReview,
    reveal: boolean | undefined,
  ) => {
    if (confirmingPullRequest) {
      void vscode.window.showInformationMessage(
        "Finish or dismiss the pull request checkout already open in this window.",
      );
      return;
    }
    confirmingPullRequest = true;
    try {
      if (await confirmPullReview(executable, review, pullRoots, reveal))
        gitChanged();
    } catch (error) {
      void vscode.window.showWarningMessage(
        error instanceof Error ? error.message : String(error),
      );
    } finally {
      confirmingPullRequest = false;
    }
  };
  let generation = 0;
  const gitListeners: vscode.Disposable[] = [];
  const stopGit = () => {
    branchGeneration++;
    clearTimeout(branchTimer);
    for (const sub of gitListeners.splice(0)) sub.dispose();
    for (const sub of gitSubscriptions.values()) sub.dispose();
    gitSubscriptions.clear();
    git = undefined;
    branchCount = undefined;
  };
  const startGit = async (current: number) => {
    if (!canBrowsePullRequests() || !client || git) return;
    try {
      const extension = vscode.extensions.getExtension<{
        getAPI(version: 1): GitAPI;
      }>("vscode.git");
      if (!extension) return;
      const api = (await extension.activate()).getAPI(1);
      if (current !== generation || !client || git || !canBrowsePullRequests())
        return;
      git = api;
      const watch = (repo: GitRepository) => {
        if (!gitSubscriptions.has(repo))
          gitSubscriptions.set(repo, repo.state.onDidChange(gitChanged));
      };
      git.repositories.forEach(watch);
      gitListeners.push(
        git.onDidOpenRepository((repo) => {
          watch(repo);
          gitChanged();
        }),
        git.onDidCloseRepository((repo) => {
          gitSubscriptions.get(repo)?.dispose();
          gitSubscriptions.delete(repo);
          branchCount = undefined;
          gitChanged();
        }),
      );
      gitChanged();
    } catch {
      output.info("Git branch metadata unavailable.");
    }
  };
  const configure = async () => {
    const current = ++generation;
    client?.dispose();
    client = undefined;
    clearTimeout(panelTimer);
    stopGit();
    if (
      !vscode.workspace
        .getConfiguration("workspaceSwitcher")
        .get<boolean>("enabled")
    )
      return;
    try {
      const dir = await runtimeDirectory(
        context.extensionMode === vscode.ExtensionMode.Test
          ? process.env.WORKSPACE_SWITCHER_TEST_RUNTIME
          : undefined,
      );
      if (current !== generation) return;
      await access(executable);
      if (current !== generation) return;
      client = new CompanionClient(
        dir,
        executable,
        (message) => output.info(message),
        (message) => {
          const action = message.action;
          if (
            message.uri &&
            ["githubRepository", "githubBranch", "githubPull"].includes(action)
          ) {
            void openRepositoryAction(executable, action, message.uri).catch(
              (error) => {
                void vscode.window.showWarningMessage(
                  error instanceof Error ? error.message : String(error),
                );
              },
            );
          }
          if (
            action === "loadPullPanel" &&
            typeof message.requestId === "number"
          ) {
            // Coalesce registrations from windows reconnecting together at startup.
            const request = message.requestId;
            clearTimeout(panelTimer);
            panelTimer = setTimeout(() => void loadPanel(request), 120);
          }
          if (action === "signInPulls" && canBrowsePullRequests()) {
            void reviewSession().then(
              () => client?.pullSessionChanged(),
              () => undefined,
            );
          }
          if (
            (action === "reviewPanelPull" || action === "browsePanelPull") &&
            message.pull &&
            !reviewing
          ) {
            const connection = client;
            const pull = message.pull;
            if (connection) {
              reviewing = true;
              void connection
                .list()
                .then(async ({ pullRequests: scope }) => {
                  if (client !== connection || !scope?.provider) return;
                  const selected = await selectPanelPull(
                    executable,
                    scope,
                    pull,
                    action === "browsePanelPull",
                  );
                  if (selected && client === connection)
                    connection.routePullReview(selected);
                })
                .catch((error) =>
                  vscode.window.showWarningMessage(
                    error instanceof Error ? error.message : String(error),
                  ),
                )
                .finally(() => {
                  reviewing = false;
                });
            }
          }
          if (action === "refresh") gitChanged();
          if (action === "search") client?.showPopover();
          if (action === "assignedPullRequests") void review(message.reveal);
          if (action === "confirmPullReview" && message.review)
            void checkoutReview(message.review, message.reveal);
          if (
            action === "openPullReviewWindow" &&
            message.uri &&
            message.reviewId
          ) {
            const connection = client;
            const id = message.reviewId;
            const uri = vscode.Uri.parse(message.uri, true);
            if (uri.scheme !== "file" || uri.authority) {
              connection?.cancelPullReview(id);
              return;
            }
            void vscode.commands
              .executeCommand("vscode.openFolder", uri, {
                forceNewWindow: true,
              })
              .then(undefined, () => {
                connection?.cancelPullReview(id);
                output.error("Could not open the PR workspace.");
                void vscode.window.showErrorMessage(
                  "Could not open the pull request repository in VS Code.",
                );
              });
          }
          if (action === "notice" && message.message)
            void vscode.window.showInformationMessage(message.message);
          if (action === "openRecent" && message.uri) {
            const uri = vscode.Uri.parse(message.uri, true);
            if (["file", "vscode-remote"].includes(uri.scheme)) {
              void vscode.commands
                .executeCommand("vscode.openFolder", uri, {
                  forceNewWindow: true,
                })
                .then(undefined, () => {
                  output.error("Could not open the recent workspace.");
                  void vscode.window.showErrorMessage(
                    "Could not reopen the repository. Check that its folder or remote connection is available.",
                  );
                });
            }
          }
          if (action === "settings")
            void vscode.commands.executeCommand(
              "workbench.action.openSettings",
              "workspaceSwitcher",
            );
          if (action === "quit")
            void vscode.workspace
              .getConfiguration("workspaceSwitcher")
              .update("enabled", false, vscode.ConfigurationTarget.Global);
        },
      );
      client.start();
      update();
      void startGit(current);
    } catch (error) {
      output.error("Could not start the native integration.");
      void vscode.window.showErrorMessage(
        `Workspace Switcher could not start: ${String(error)}`,
      );
    }
  };
  const enable = () =>
    vscode.workspace
      .getConfiguration("workspaceSwitcher")
      .update("enabled", true, vscode.ConfigurationTarget.Global);
  context.subscriptions.push(
    vscode.commands.registerCommand("workspaceSwitcher.pullRequests", review),
    vscode.commands.registerCommand("workspaceSwitcher.search", () => {
      try {
        if (!client) throw new Error("Enable native integration first.");
        client.showPopover();
      } catch (error) {
        void vscode.window.showInformationMessage(
          error instanceof Error ? error.message : String(error),
        );
      }
    }),
    vscode.commands.registerCommand("workspaceSwitcher.clearRecent", () =>
      client?.clearHistory(),
    ),
    vscode.commands.registerCommand("workspaceSwitcher.enable", enable),
    vscode.commands.registerCommand("workspaceSwitcher.disable", () =>
      vscode.workspace
        .getConfiguration("workspaceSwitcher")
        .update("enabled", false, vscode.ConfigurationTarget.Global),
    ),
    vscode.commands.registerCommand("workspaceSwitcher.restart", () =>
      client?.restart(),
    ),
    vscode.commands.registerCommand("workspaceSwitcher.permissions", () =>
      vscode.env.openExternal(
        vscode.Uri.parse(
          "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility",
        ),
      ),
    ),
    vscode.workspace.onDidChangeConfiguration((event) => {
      if (event.affectsConfiguration("workspaceSwitcher.enabled"))
        void configure();
      else if (event.affectsConfiguration("workspaceSwitcher.globalShortcut"))
        update();
    }),
    vscode.workspace.onDidChangeWorkspaceFolders(() => {
      gitChanged();
    }),
    vscode.workspace.onDidGrantWorkspaceTrust(() => {
      update();
      void startGit(generation);
    }),
    vscode.window.onDidChangeWindowState(gitChanged),
    vscode.authentication.onDidChangeSessions((event) => {
      if (event.provider.id === "github") client?.pullSessionChanged();
    }),
    {
      dispose: () => {
        generation++;
        clearTimeout(panelTimer);
        stopGit();
        client?.dispose();
        client = undefined;
      },
    },
  );
  await configure();
  if (!context.globalState.get<boolean>("introduced")) {
    await context.globalState.update("introduced", true);
    void vscode.window
      .showInformationMessage(
        "Switch existing VS Code windows from your system tray or menu bar. macOS requires Accessibility access for the bundled companion. Workspace names stay on this computer.",
        "Enable",
        "Later",
      )
      .then((choice) => {
        if (choice === "Enable") return enable();
        return undefined;
      });
  }
}
export function deactivate(): void {
  client?.dispose();
  client = undefined;
}
