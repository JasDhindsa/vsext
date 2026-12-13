import { execFile } from "node:child_process";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { promisify } from "node:util";

const run = promisify(execFile);

// Keep the session header out of local repository config, hooks, command
// arguments and logs. Only the GitHub fetch process receives it.
export async function withGitHubPullRef(
  directory: string,
  repository: string,
  number: number,
  token: string,
  checkout: (source: string) => Promise<string>,
): Promise<string> {
  if (
    !/^[\w.-]+\/[\w.-]+$/.test(repository) ||
    repository.split("/").some((part) => part === "." || part === "..") ||
    !Number.isSafeInteger(number) ||
    number < 1
  ) {
    throw new Error("Invalid pull request target.");
  }
  const source = await mkdtemp(join(tmpdir(), "workspace-switcher-pr-"));
  const env: NodeJS.ProcessEnv = {};
  for (const [key, value] of Object.entries(process.env)) {
    if (!/^GIT_/i.test(key)) env[key] = value;
  }
  env.GIT_CONFIG_NOSYSTEM = "1";
  env.GIT_CONFIG_GLOBAL = process.platform === "win32" ? "NUL" : "/dev/null";
  env.GIT_TERMINAL_PROMPT = "0";
  const opts = { cwd: source, windowsHide: true, timeout: 90_000, env };
  try {
    // Share existing objects read-only so a small PR doesn't require a full download.
    await run(
      "git",
      [
        "clone",
        "--bare",
        "--local",
        "--shared",
        "--no-tags",
        "--template=",
        "--",
        directory,
        source,
      ],
      opts,
    );
    const url = `https://github.com/${repository}.git`;
    const ref = `refs/pull/${number}/head`;
    const basic = Buffer.from(`x-access-token:${token}`).toString("base64");
    try {
      await run(
        "git",
        [
          "-C",
          source,
          "-c",
          "http.followRedirects=false",
          "-c",
          "credential.helper=",
          "--config-env=http.https://github.com/.extraHeader=WORKSPACE_SWITCHER_AUTH",
          "fetch",
          "--no-tags",
          "--no-recurse-submodules",
          "--no-write-fetch-head",
          "--no-auto-maintenance",
          "--",
          url,
          `${ref}:${ref}`,
        ],
        {
          ...opts,
          env: {
            ...env,
            WORKSPACE_SWITCHER_AUTH: `Authorization: Basic ${basic}`,
          },
        },
      );
    } catch {
      throw new Error(
        `GitHub could not download ${repository} #${number}. Check your network and the signed-in account’s repository access.`,
      );
    }
    return await checkout(source);
  } finally {
    await rm(source, { recursive: true, force: true, maxRetries: 3 });
  }
}
