import * as assert from "node:assert/strict";
import * as fs from "node:fs/promises";
import * as path from "node:path";
import * as net from "node:net";
import * as vscode from "vscode";
import { execFile } from "node:child_process";
import { promisify } from "node:util";
import { BranchRepository, countLocalBranches } from "../src/git-branches";
import { runtimeDirectory } from "../src/client";
import { parseEndpoint } from "../src/protocol";

// Run only in the isolated VS Code test profile, never in the user's active editor.
export async function run(): Promise<void> {
  const extension = vscode.extensions.getExtension(
    "workspace-switcher.native-workspace-switcher",
  );
  assert.ok(extension, "Development extension must be installed");
  await extension.activate();
  const gitExtension = vscode.extensions.getExtension<{
    getAPI(version: 1): {
      openRepository(uri: vscode.Uri): Promise<BranchRepository | null>;
    };
  }>("vscode.git");
  assert.ok(gitExtension);
  const gitAPI = (await gitExtension.activate()).getAPI(1);
  const fixture = await fs.mkdtemp(
    path.join(
      vscode.workspace.workspaceFolders![0]!.uri.fsPath,
      "branch-count-",
    ),
  );
  const runGit = (args: string[]) =>
    promisify(execFile)("git", ["-C", fixture, ...args], { windowsHide: true });
  await runGit(["init", "--initial-branch=main"]);
  await runGit([
    "-c",
    "user.name=Switcher Test",
    "-c",
    "user.email=switcher@example.invalid",
    "commit",
    "--allow-empty",
    "-m",
    "Branch count fixture",
  ]);
  await runGit(["branch", "feature/test"]);
  await runGit(["tag", "v1"]);
  await runGit(["update-ref", "refs/remotes/origin/main", "HEAD"]);
  const repository = await gitAPI.openRepository(vscode.Uri.file(fixture));
  assert.ok(repository, "Git API must discover the isolated fixture");
  assert.equal(
    await countLocalBranches([repository]),
    2,
    "Count local branches without remote refs or tags",
  );
  assert.equal(extension.extensionKind, vscode.ExtensionKind.UI);
  const commands = await vscode.commands.getCommands(true);
  assert.ok(commands.includes("workspaceSwitcher.enable"));
  assert.ok(commands.includes("workspaceSwitcher.search"));
  assert.ok(commands.includes("workspaceSwitcher.pullRequests"));
  assert.ok(commands.includes("workspaceSwitcher.clearRecent"));
  const runtime = await runtimeDirectory(
    process.env.WORKSPACE_SWITCHER_TEST_RUNTIME,
  );
  try {
    await vscode.commands.executeCommand("workspaceSwitcher.enable");
    const deadline = Date.now() + 20000;
    let connected = false;
    while (!connected) {
      try {
        const endpoint = parseEndpoint(
          await fs.readFile(path.join(runtime, "endpoint.json"), "utf8"),
        );
        await new Promise<void>((resolve, reject) => {
          const socket = net.createConnection({
            host: "127.0.0.1",
            port: endpoint.port,
          });
          socket.setTimeout(2000);
          socket.once("connect", () =>
            socket.write(
              JSON.stringify({
                type: "hello",
                version: 1,
                token: endpoint.token,
              }) + "\n",
            ),
          );
          socket.once("data", (data) => {
            if (process.env.SWITCHER_VISUAL_TEST === "1") {
              const demo = vscode.Uri.file(
                path.join(
                  process.env.WORKSPACE_SWITCHER_TEST_RUNTIME!,
                  "design-system",
                ),
              );
              socket.write(
                JSON.stringify({
                  type: "register",
                  id: "visual-fixture",
                  name: "design-system",
                  detail: demo.fsPath,
                  uri: demo.toString(),
                  branch: "main",
                  focused: false,
                  observedAt: 0,
                }) + "\n",
              );
            }
            socket.end();
            assert.match(data.toString(), /"type":"ready"/);
            resolve();
          });
          socket.once("error", reject);
          socket.once("timeout", () => {
            socket.destroy();
            reject(new Error("Handshake timeout"));
          });
        });
        connected = true;
      } catch (error) {
        if (Date.now() > deadline) throw error;
        await new Promise((resolve) => setTimeout(resolve, 200));
      }
    }
    assert.equal(
      vscode.workspace.getConfiguration("workspaceSwitcher").get("enabled"),
      true,
    );
    await vscode.commands.executeCommand("workspaceSwitcher.search");
    if (process.env.SWITCHER_VISUAL_TEST === "1") {
      const ready = path.join(
        process.env.WORKSPACE_SWITCHER_TEST_RUNTIME!,
        "visual.ready",
      );
      const done = path.join(
        process.env.WORKSPACE_SWITCHER_TEST_RUNTIME!,
        "visual.done",
      );
      await fs.rm(done, { force: true });
      await fs.writeFile(ready, "ready");
      const until = Date.now() + 60000;
      while (Date.now() < until) {
        try {
          await fs.access(done);
          break;
        } catch {}
        await new Promise((resolve) => setTimeout(resolve, 200));
      }
    }
    await vscode.commands.executeCommand("workbench.action.closeQuickOpen");
    console.log(
      "EXTENSION_HOST_TEST_PASSED: real Git API branch counting, UI activation, commands, opt-in, bundled helper launch, authenticated IPC.",
    );
  } finally {
    await vscode.commands.executeCommand("workspaceSwitcher.disable");
    assert.equal(
      vscode.workspace.getConfiguration("workspaceSwitcher").get("enabled"),
      false,
    );
  }
}
