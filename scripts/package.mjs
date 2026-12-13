import { readFile, mkdir, copyFile, writeFile, cp } from "node:fs/promises";
import { spawnSync } from "node:child_process";
import path from "node:path";
import { checkPackage } from "./check-release.mjs";
import {
  root,
  stage,
  stagedBinary,
  targets,
  validateBinary,
} from "./stage-native.mjs";

const target = process.argv[2];
if (!targets[target])
  throw new Error(
    "Usage: npm run package -- <win32-x64|win32-arm64|darwin-x64|darwin-arm64> [--staged]",
  );
if (!process.argv.includes("--staged")) await stage(target);
validateBinary(await readFile(stagedBinary(target)), target);
// A repository URL must be supplied by the eventual publisher. Keep the test
// package's README self-contained instead of manufacturing public source links.
const readme = (await readFile(path.join(root, "README.md"), "utf8")).replace(
  /\[([^\]]+)\]\((docs\/[^)]+)\)/g,
  "$1 (bundled as `$2`)",
);
await writeFile(path.join(root, "extension", "README.md"), readme);
await cp(path.join(root, "docs"), path.join(root, "extension", "docs"), {
  recursive: true,
});
await copyFile(
  path.join(root, "LICENSE"),
  path.join(root, "extension", "LICENSE"),
);
await mkdir(path.join(root, "dist"), { recursive: true });
// Execute JS directly: no shell interpolation and no global vsce installation.
const result = spawnSync(
  process.execPath,
  [
    path.join(root, "node_modules", "@vscode", "vsce", "vsce"),
    "package",
    "--target",
    target,
    "--no-dependencies",
    "--allow-missing-repository",
    "--out",
    path.join(root, "dist", `workspace-switcher-${target}.vsix`),
  ],
  { cwd: path.join(root, "extension"), stdio: "inherit" },
);
if (result.error) throw result.error;
if (result.status === 0) await checkPackage(target);
process.exitCode = result.status ?? 1;
