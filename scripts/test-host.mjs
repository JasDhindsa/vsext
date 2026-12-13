import { spawn } from "node:child_process";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { root } from "./stage-native.mjs";
import { downloadAndUnzipVSCode } from "@vscode/test-electron";

const sandbox = path.join(root, ".tools", "vscode-test");
const extensionPath =
  process.env.SWITCHER_TEST_EXTENSION ?? path.join(root, "extension");
const cachePath = path.join(sandbox, "runtime");
// The VS Code downloader only creates the last directory on a fresh runner.
await mkdir(cachePath, { recursive: true });
const executable =
  process.argv[2] ?? (await downloadAndUnzipVSCode({ cachePath }));
await mkdir(path.join(sandbox, "workspace"), { recursive: true });
const env = { ...process.env };
// The isolated editor must not inherit the runner's per-command Git config pairs.
for (const key of Object.keys(env)) {
  if (/^GIT_CONFIG_(COUNT|KEY_\d+|VALUE_\d+)$/.test(key)) delete env[key];
}
env.WORKSPACE_SWITCHER_TEST_RUNTIME = path.join(sandbox, "state");
delete env.ELECTRON_RUN_AS_NODE;
const child = spawn(
  executable,
  [
    "--user-data-dir",
    path.join(sandbox, "profile"),
    "--extensions-dir",
    path.join(sandbox, "extensions"),
    `--extensionDevelopmentPath=${extensionPath}`,
    `--extensionTestsPath=${path.join(root, "extension", "dist-test", "test", "host.js")}`,
    "--skip-welcome",
    "--skip-release-notes",
    "--disable-workspace-trust",
    "--new-window",
    path.join(sandbox, "workspace"),
  ],
  {
    env,
    stdio: "inherit",
    windowsHide: process.env.SWITCHER_VISUAL_TEST !== "1",
  },
);
const timer = setTimeout(() => {
  child.kill();
  process.exitCode = 1;
}, 90000);
child.on("error", (error) => {
  clearTimeout(timer);
  console.error(error);
  process.exitCode = 1;
});
child.on("exit", (code) => {
  clearTimeout(timer);
  process.exitCode = code ?? 1;
});
