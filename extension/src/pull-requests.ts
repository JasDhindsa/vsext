import { execFile } from "node:child_process";
import { randomUUID } from "node:crypto";
import { stat } from "node:fs/promises";
import * as path from "node:path";
import { promisify } from "node:util";
import * as vscode from "vscode";
import {
  assignedPullRequestsAcrossRepositories,
  githubLogin,
  pullRequestDetails,
  pullInbox,
  canReview,
  pullStatusLabels,
  PullStatus,
  githubUrl,
  branchPulls,
} from "./github-pull-requests";
import {
  PullRequestScope,
  PullReview,
  PullKey,
  PanelResult,
  truncateUtf8,
} from "./protocol";
import { withGitHubPullRef } from "./github-fetch";

const run = promisify(execFile);

interface RepositoryInfo {
  blocker: string | null;
}
interface PullTarget {
  repository: string;
  directory: string;
}
interface LocalClone {
  directory: string;
  roots: Set<string>;
}

function directoryKey(directory: string): string {
  const normalized = path.normalize(directory);
  return process.platform === "win32" ? normalized.toLowerCase() : normalized;
}

async function companion(executable: string, args: string[]): Promise<string> {
  try {
    const { stdout } = await run(executable, args, {
      cwd: path.dirname(executable),
      windowsHide: true,
      timeout: args[0] === "--checkout-pr" ? 120_000 : 20_000,
      maxBuffer: 64 * 1024,
    });
    return stdout.trim();
  } catch (error) {
    const stderr = (error as { stderr?: string }).stderr?.trim();
    throw new Error(stderr || "Could not run Workspace Switcher’s Git helper.");
  }
}

function localPath(uri: vscode.Uri): string | undefined {
  if (uri.scheme !== "file" || uri.authority || /^[\\/]{2}/.test(uri.fsPath))
    return;
  return path.isAbsolute(uri.fsPath) ? uri.fsPath : undefined;
}

async function findTargets(executable: string, roots: readonly string[]) {
  const origins = new Map<string, Map<string, LocalClone>>();
  // Only directories registered by a trusted window are candidates. Never
  // expand a saved workspace file again after the window has closed.
  const sources = new Map<string, Set<string>>();
  for (const uri of roots) {
    const directory = localPath(vscode.Uri.parse(uri, true));
    if (!directory) continue;
    const aliases = sources.get(directory) ?? new Set<string>();
    aliases.add(uri);
    sources.set(directory, aliases);
  }
  const directories = [...sources];
  const concurrency = 3;
  for (let index = 0; index < directories.length; index += concurrency) {
    await Promise.all(
      directories
        .slice(index, index + concurrency)
        .map(async ([directory, aliases]) => {
          const target: PullTarget | undefined = await companion(executable, [
            "--pr-target",
            directory,
          ])
            .then((value) => JSON.parse(value) as PullTarget)
            .catch(() => undefined);
          if (!target) return;
          const repository = target.repository.toLowerCase();
          const clones =
            origins.get(repository) ?? new Map<string, LocalClone>();
          const key = directoryKey(target.directory);
          const clone = clones.get(key) ?? {
            directory: path.normalize(target.directory),
            roots: new Set<string>(),
          };
          for (const alias of aliases) clone.roots.add(alias);
          clones.set(key, clone);
          origins.set(repository, clones);
        }),
    );
  }
  return origins;
}

function cleanText(text: string): string {
  return text.replace(/[\u0000-\u001f\u007f]/g, " ");
}

export async function reviewSession() {
  return (
    (await vscode.authentication.getSession("github", ["repo"], {
      silent: true,
    })) ??
    (await vscode.authentication.getSession("github", ["repo"], {
      createIfNone: {
        detail:
          "Read assigned PRs and review requests, and fetch PRs for local checkout. GitHub’s repo permission also grants write access. This extension does not push changes.",
      },
    }))
  );
}

export async function revealReviewWindow() {
  if (vscode.window.state.focused) return;
  const workspace =
    vscode.workspace.workspaceFile ??
    vscode.workspace.workspaceFolders?.[0]?.uri;
  if (workspace?.scheme === "file" && !workspace.authority) {
    // Opening the registered workspace lets VS Code focus its existing window.
    await vscode.commands.executeCommand("vscode.openFolder", workspace, {
      forceNewWindow: true,
    });
  }
}

type AssignedPull = Awaited<
  ReturnType<typeof assignedPullRequestsAcrossRepositories>
>["pulls"][number];
interface PullItem extends vscode.QuickPickItem {
  pull: AssignedPull;
}

// Keep the list interactive while GitHub computes mergeability and checks.
async function choosePull(
  pulls: AssignedPull[],
  token: string,
): Promise<AssignedPull | undefined> {
  const picker = vscode.window.createQuickPick<PullItem>();
  picker.title = "Assigned pull requests";
  picker.placeholder = "Search by pull request, repository, or author";
  picker.matchOnDescription = true;
  picker.matchOnDetail = true;
  const rows = (statuses: Map<string, PullStatus>): PullItem[] =>
    pulls.map((pull) => {
      const { icons, tooltip } = statuses.get(
        pull.repository + "#" + pull.number,
      ) ?? { icons: "", tooltip: "" };
      return {
        label: "#" + pull.number + "  " + cleanText(pull.title),
        description: pull.repository,
        detail: [
          icons,
          pull.user ? "@" + pull.user.login : "",
          pull.updated_at
            ? "Updated " + new Date(pull.updated_at).toLocaleDateString()
            : "",
        ]
          .filter(Boolean)
          .join(" · "),
        buttons: [
          {
            iconPath: new vscode.ThemeIcon("github"),
            tooltip: [tooltip, "Open on GitHub"].filter(Boolean).join(" — "),
          },
        ],
        pull,
      };
    });
  picker.items = rows(new Map());
  picker.busy = true;
  let closed = false;
  try {
    return await new Promise<AssignedPull | undefined>((resolve) => {
      picker.onDidAccept(() =>
        resolve((picker.selectedItems[0] ?? picker.activeItems[0])?.pull),
      );
      picker.onDidHide(() => resolve(undefined));
      picker.onDidTriggerItemButton(({ item }) => {
        const { repository, number } = item.pull;
        void openUrl(githubUrl(repository, undefined, number)).catch((error) =>
          vscode.window.showWarningMessage(String(error)),
        );
      });
      picker.show();
      void pullStatusLabels(pulls, token).then((statuses) => {
        if (closed) return;
        picker.busy = false;
        if (!statuses.size) return;
        const focused = picker.activeItems[0]?.pull;
        const items = rows(statuses);
        picker.keepScrollPosition = true;
        picker.items = items;
        const active = items.find((row) => row.pull === focused);
        if (active) picker.activeItems = [active];
      });
    });
  } finally {
    closed = true;
    picker.dispose();
  }
}

export async function pickAssignedPullRequest(
  executable: string,
  scope: PullRequestScope,
): Promise<PullReview | undefined> {
  if (!vscode.workspace.isTrusted || vscode.env.remoteName) {
    throw new Error(
      "Pull request checkout requires a trusted local workspace.",
    );
  }
  const repositories = await findTargets(executable, scope.roots);
  if (repositories.size === 0) {
    throw new Error("Open a workspace with a local GitHub repository first.");
  }
  const session = await reviewSession();
  const login = await githubLogin(session.accessToken);
  const { pulls, unavailable } = await vscode.window.withProgress(
    {
      location: vscode.ProgressLocation.Notification,
      title: "Finding assigned pull requests",
    },
    () =>
      assignedPullRequestsAcrossRepositories(
        [...repositories.keys()],
        session.accessToken,
        login,
      ),
  );
  if (unavailable.length) {
    const message = `Could not load pull requests for ${unavailable.sort().join(", ")}. Check your GitHub access and try again.`;
    if (pulls.length === 0) throw new Error(message);
    void vscode.window.showWarningMessage(message);
  }
  if (pulls.length === 0) {
    void vscode.window.showInformationMessage(
      "No open pull requests are assigned to you across open and recent workspaces.",
    );
    return undefined;
  }
  const selected = await choosePull(pulls, session.accessToken);
  if (!selected) return undefined;
  return resolveReview(repositories, scope, selected);
}

export async function loadPullPanel(
  executable: string,
  scope: PullRequestScope,
  onPreview?: (preview: PanelResult) => void,
): Promise<PanelResult> {
  if (!vscode.workspace.isTrusted || vscode.env.remoteName)
    return { rows: [], notice: "Open a trusted local workspace." };
  const session = await vscode.authentication.getSession("github", ["repo"], {
    silent: true,
  });
  if (!session)
    return {
      rows: [],
      signIn: true,
      notice: "Sign in to GitHub to see pull requests.",
    };
  const targets = await findTargets(executable, scope.roots);
  if (!targets.size)
    return { rows: [], notice: "No GitHub repositories in Open or Recent." };
  const token = session.accessToken;
  const { pulls, unavailable, reviewsIncomplete } = await pullInbox(
    [...targets.keys()],
    token,
    await githubLogin(token),
  );
  const result: PanelResult = {
    rows: pulls.map((p) => ({
      assigned: p.assigned,
      reviewRequested: p.reviewRequested,
      repository: p.repository,
      number: p.number,
      title: truncateUtf8(cleanText(p.title), 1024),
      author: truncateUtf8(p.user?.login ?? "", 100),
      updated: Math.max(0, Date.parse(p.updated_at) || 0),
      status: [],
    })),
    notice: unavailable.length
      ? "Some repositories could not be reached."
      : reviewsIncomplete
        ? "Review requests may be incomplete."
        : undefined,
    retryable: !pulls.length && unavailable.length === targets.size,
  };
  if (!pulls.length) return result;
  onPreview?.({ ...result, pendingChecks: true });
  const statuses = await pullStatusLabels(pulls, token);
  return {
    ...result,
    rows: result.rows.map((row) => ({
      ...row,
      status: statuses.get(row.repository + "#" + row.number)?.labels ?? [],
    })),
  };
}

export async function selectPanelPull(
  executable: string,
  scope: PullRequestScope,
  pull: PullKey,
  browser: boolean,
) {
  if (!vscode.workspace.isTrusted || vscode.env.remoteName)
    throw new Error("Open a trusted local workspace.");
  const url = githubUrl(pull.repository, undefined, pull.number);
  if (browser) {
    await openUrl(url);
    return;
  }
  const targets = await findTargets(executable, scope.roots);
  if (!targets.has(pull.repository))
    throw new Error(
      "The repository is no longer available. Refresh your pull requests.",
    );
  return resolveReview(targets, scope, pull);
}
async function resolveReview(
  repositories: Awaited<ReturnType<typeof findTargets>>,
  scope: PullRequestScope,
  selected: PullKey,
): Promise<PullReview | undefined> {
  const clones = [...(repositories.get(selected.repository)?.values() ?? [])];
  const openRoots = new Set(scope.openRoots);
  const open = clones.filter((clone) =>
    [...clone.roots].some((root) => openRoots.has(root)),
  );
  const choices = open.length ? open : clones;
  const clone =
    choices.length <= 1
      ? choices[0]
      : (
          await vscode.window.showQuickPick(
            choices
              .sort((a, b) => a.directory.localeCompare(b.directory))
              .map((clone) => ({ label: clone.directory, clone })),
            {
              title: `Choose a local checkout of ${selected.repository}`,
            },
          )
        )?.clone;
  if (!clone) return undefined;
  // Prefer aliases that match open windows and stay within the companion frame budget.
  const roots = [...clone.roots].sort(
    (a, b) => Number(openRoots.has(b)) - Number(openRoots.has(a)),
  );
  let bytes = 0;
  return {
    id: randomUUID(),
    uri: vscode.Uri.file(clone.directory).toString(),
    roots: roots.slice(0, 64).filter((root) => {
      bytes += Buffer.byteLength(root);
      return bytes <= 12 * 1024;
    }),
    repository: selected.repository,
    number: selected.number,
  };
}

export async function confirmPullReview(
  executable: string,
  selected: PullReview,
  workspaceRoots: () => string[],
  reveal: boolean | undefined,
): Promise<boolean> {
  const directory = localPath(vscode.Uri.parse(selected.uri, true));
  const verifyWorkspace = async () => {
    if (!vscode.workspace.isTrusted || vscode.env.remoteName) {
      throw new Error(
        "Pull request checkout requires a trusted local workspace.",
      );
    }
    const targets = await findTargets(executable, workspaceRoots());
    if (
      !directory ||
      !targets.get(selected.repository)?.has(directoryKey(directory))
    ) {
      throw new Error(
        "The pull request repository is not available in this VS Code window. Reopen the PR list.",
      );
    }
    return directory;
  };
  const target = await verifyWorkspace();
  if (reveal) await revealReviewWindow();
  const session = await reviewSession();
  const login = await githubLogin(session.accessToken);
  const details = await vscode.window.withProgress(
    {
      location: vscode.ProgressLocation.Notification,
      title: `Loading PR #${selected.number}`,
    },
    () =>
      pullRequestDetails(
        selected.repository,
        selected.number,
        session.accessToken,
      ),
  );
  if (!canReview(details, login)) {
    throw new Error(
      "This PR must still be open and assigned to you or awaiting your review. Refresh the list.",
    );
  }
  const info = JSON.parse(
    await companion(executable, ["--pr-repository", target]),
  ) as RepositoryInfo;
  const summary = `${details.draft ? "Draft · " : ""}${details.changed_files} changed ${details.changed_files === 1 ? "file" : "files"}`;
  const confirm = await vscode.window.showQuickPick(
    [
      {
        label: "Checkout branch",
        description: target,
        detail: `${cleanText(details.head.ref)} → ${cleanText(details.base.ref)} · ${summary}`,
      },
      { label: "Open on GitHub", browser: true },
    ],
    {
      title: `${selected.repository} #${selected.number} · ${cleanText(details.title)}`,
      placeHolder: info.blocker ?? "Check out this pull request locally",
      ignoreFocusOut: true,
    },
  );
  if (!confirm) return false;
  if ("browser" in confirm) {
    await openUrl(githubUrl(selected.repository, undefined, selected.number));
    return false;
  }
  await verifyWorkspace();
  const active = await vscode.authentication.getSession("github", ["repo"], {
    silent: true,
  });
  if (!active || active.accessToken !== session.accessToken)
    throw new Error("The GitHub session changed. Open the PR again.");
  const current = await pullRequestDetails(
    selected.repository,
    selected.number,
    active.accessToken,
  );
  if (!canReview(current, login) || current.head.sha !== details.head.sha)
    throw new Error(
      "The PR or review request changed. Refresh the list before checkout.",
    );
  const branch = await vscode.window.withProgress(
    {
      location: vscode.ProgressLocation.Notification,
      title: `Checking out PR #${selected.number}`,
    },
    async () => {
      const args = [
        "--checkout-pr",
        target,
        selected.repository,
        String(selected.number),
        details.head.sha,
      ];
      try {
        return await companion(executable, args);
      } catch (error) {
        if (
          !(error instanceof Error) ||
          error.message !== "GITHUB_FETCH_FAILED"
        )
          throw error;
        return withGitHubPullRef(
          target,
          selected.repository,
          selected.number,
          session.accessToken,
          async (source) => {
            await verifyWorkspace();
            return companion(executable, [...args, source]);
          },
        );
      }
    },
  );
  void vscode.window.showInformationMessage(
    `Checked out ${selected.repository} #${selected.number} on ${branch}.`,
  );
  return true;
}

async function openUrl(url: string) {
  if (!(await vscode.env.openExternal(vscode.Uri.parse(url, true))))
    throw new Error("Could not open GitHub in the default browser.");
}

export async function openRepositoryAction(
  executable: string,
  action: string,
  uri: string,
) {
  if (!vscode.workspace.isTrusted || vscode.env.remoteName)
    throw new Error("Use a trusted local VS Code window.");
  const directory = localPath(vscode.Uri.parse(uri, true));
  if (!directory || !(await stat(directory)).isDirectory())
    throw new Error("This repository folder is unavailable.");
  const { repository, branch, commit } = JSON.parse(
    await companion(executable, ["--github-target", directory]),
  ) as { repository: string; branch: string | null; commit: string | null };
  if (action === "githubRepository") return openUrl(githubUrl(repository));
  if (!branch) throw new Error("This checkout has no current branch.");
  if (action !== "githubPull" && action !== "githubBranch") return;
  // Reviews fetched from forks use the switcher's local pr/N[-sha] convention.
  const review = /^pr\/(\d+)(?:-[a-f0-9]{12})?$/.exec(branch);
  if (action === "githubBranch" && !review)
    return openUrl(githubUrl(repository, branch));
  const session = await reviewSession();
  if (review && commit) {
    const number = Number(review[1]);
    if (Number.isSafeInteger(number) && number > 0) {
      const details = await pullRequestDetails(
        repository,
        number,
        session.accessToken,
      ).catch(() => undefined);
      if (details?.head.sha === commit) {
        if (action === "githubBranch" && details.head.repo)
          return openUrl(
            githubUrl(details.head.repo.full_name, details.head.ref),
          );
        return openUrl(githubUrl(repository, undefined, number));
      }
    }
  }
  if (action === "githubBranch") return openUrl(githubUrl(repository, branch));
  const pulls = await branchPulls(repository, branch, session.accessToken);
  if (!pulls.length)
    throw new Error("No open pull request found for this branch on GitHub.");
  const selected =
    pulls.length === 1
      ? pulls[0]
      : await vscode.window.showQuickPick(
          pulls.map((p) => ({
            number: p.number,
            label: `#${p.number}  ${cleanText(p.title)}`,
            description: cleanText(p.base.ref),
          })),
          { title: "Open pull request on GitHub" },
        );
  if (selected)
    await openUrl(githubUrl(repository, undefined, selected.number));
}
