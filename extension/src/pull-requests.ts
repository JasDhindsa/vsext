import { execFile } from "node:child_process";
import { randomUUID } from "node:crypto";
import { readFile, stat } from "node:fs/promises";
import * as path from "node:path";
import { promisify } from "node:util";
import * as vscode from "vscode";
import {
  assignedPullRequestsAcrossRepositories,
  githubLogin,
  pullRequestDetails,
} from "./github-pull-requests";
import { PullRequestScope, PullReview } from "./protocol";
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

// Older history stored a saved workspace file instead of its repository roots.
async function workspacePaths(uri: string): Promise<string[]> {
  const file = localPath(vscode.Uri.parse(uri, true));
  if (!file) return [];
  const info = await stat(file);
  if (info.isDirectory()) return [file];
  if (
    !info.isFile() ||
    !file.endsWith(".code-workspace") ||
    info.size > 1024 * 1024
  )
    return [];
  const input = await readFile(file, "utf8");
  // Keep quoted text intact while removing JSONC comments and trailing commas.
  const json = input
    .replace(/^\uFEFF/, "")
    .replace(
      /"(?:[^"\\]|\\[\s\S])*"|\/\*[\s\S]*?\*\/|\/\/[^\r\n]*/g,
      (token) => (token.startsWith('"') ? token : " "),
    )
    .replace(/"(?:[^"\\]|\\[\s\S])*"|,\s*(?=[}\]])/g, (token) =>
      token.startsWith('"') ? token : "",
    );
  const { folders } = JSON.parse(json) as { folders?: unknown };
  if (!Array.isArray(folders)) return [];
  return folders.slice(0, 64).flatMap((folder) => {
    const candidate =
      typeof folder?.path === "string"
        ? vscode.Uri.file(path.resolve(path.dirname(file), folder.path))
        : typeof folder?.uri === "string"
          ? vscode.Uri.parse(folder.uri, true)
          : undefined;
    const directory = candidate && localPath(candidate);
    return directory ? [directory] : [];
  });
}

async function findTargets(executable: string, roots: readonly string[]) {
  const origins = new Map<string, Map<string, LocalClone>>();
  for (let index = 0; index < roots.length; index += 8) {
    const candidates = await Promise.all(
      roots.slice(index, index + 8).map(async (uri) => ({
        uri,
        paths: await workspacePaths(uri).catch(() => []),
      })),
    );
    const sources = new Map<string, Set<string>>();
    for (const { uri, paths } of candidates) {
      for (const directory of paths) {
        const aliases = sources.get(directory) ?? new Set<string>();
        aliases.add(uri);
        sources.set(directory, aliases);
      }
    }
    const directories = [...sources];
    for (let start = 0; start < directories.length; start += 8) {
      await Promise.all(
        directories
          .slice(start, start + 8)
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
  }
  return origins;
}

export async function countAssignedPullRequests(
  executable: string,
  roots: readonly string[],
): Promise<number | undefined> {
  if (!vscode.workspace.isTrusted || vscode.env.remoteName) return undefined;
  if (roots.length === 0) return undefined;
  const session = await vscode.authentication.getSession("github", ["repo"], {
    silent: true,
  });
  if (!session) return undefined;
  const repositories = await findTargets(executable, roots);
  if (repositories.size === 0) return undefined;
  const login = await githubLogin(session.accessToken);
  const { pulls, unavailable } = await assignedPullRequestsAcrossRepositories(
    [...repositories.keys()],
    session.accessToken,
    login,
  );
  return unavailable.length ? undefined : pulls.length;
}

function cleanText(text: string): string {
  return text.replace(/[\u0000-\u001f\u007f]/g, " ");
}

async function reviewSession() {
  return (
    (await vscode.authentication.getSession("github", ["repo"], {
      silent: true,
    })) ??
    (await vscode.authentication.getSession("github", ["repo"], {
      createIfNone: {
        detail:
          "Read pull requests assigned to you in your GitHub repositories.",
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

export async function pickAssignedPullRequest(
  executable: string,
  scope: PullRequestScope,
  onListed: (count: number | undefined) => void,
): Promise<PullReview | undefined> {
  if (!vscode.workspace.isTrusted || vscode.env.remoteName) {
    throw new Error(
      "Pull request checkout requires a trusted local workspace.",
    );
  }
  const repositories = await findTargets(executable, scope.roots);
  if (repositories.size === 0) {
    onListed(undefined);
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
  onListed(unavailable.length ? undefined : pulls.length);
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
  const selected = await vscode.window.showQuickPick(
    pulls.map((pull) => ({
      label: `#${pull.number}  ${cleanText(pull.title)}`,
      description: pull.repository,
      detail: pull.updated_at
        ? `${pull.user ? `@${pull.user.login} · ` : ""}Updated ${new Date(pull.updated_at).toLocaleDateString()}`
        : undefined,
      number: pull.number,
      repository: pull.repository,
    })),
    {
      title: "Assigned pull requests",
      placeHolder: "Search by pull request, repository, or author",
      matchOnDescription: true,
      matchOnDetail: true,
    },
  );
  if (!selected) return undefined;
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
  if (
    details.state !== "open" ||
    !details.assignees.some(
      (person) => person.login.toLowerCase() === login.toLowerCase(),
    )
  ) {
    throw new Error(
      "That pull request is no longer open and assigned to you. Reopen the list.",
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
    ],
    {
      title: `${selected.repository} #${selected.number} · ${cleanText(details.title)}`,
      placeHolder: info.blocker ?? "Check out this pull request locally",
      ignoreFocusOut: true,
    },
  );
  if (!confirm) return false;
  await verifyWorkspace();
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
