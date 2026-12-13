import { spawnSync } from "node:child_process";
import os from "node:os";
import path from "node:path";
import { root, targets } from "./stage-native.mjs";

const target = process.argv[2] ?? `${process.platform}-${process.arch}`;
if (!Object.hasOwn(targets, target)) throw new Error("Unsupported VSIX target");

// Rust can include absolute paths in panic messages even in stripped binaries.
// Cargo's encoded format keeps spaces in profile and project paths intact.
const flags =
  process.env.CARGO_ENCODED_RUSTFLAGS?.split("\x1f") ??
  (process.env.RUSTFLAGS ?? "").split(/\s+/).filter(Boolean);
const home = os.homedir();
const paths = [
  [home, "home"],
  [root, "workspace"],
  [process.env.CARGO_HOME || path.join(home, ".cargo"), "cargo"],
  [process.env.RUSTUP_HOME || path.join(home, ".rustup"), "rustup"],
].sort(([a], [b]) => a.length - b.length);
for (const [dir, label] of paths) {
  flags.push(`--remap-path-prefix=${path.resolve(dir)}=${label}`);
}
const result = spawnSync(
  "cargo",
  ["build", "--release", "--locked", "--target", targets[target][0]],
  {
    cwd: root,
    stdio: "inherit",
    env: { ...process.env, CARGO_ENCODED_RUSTFLAGS: flags.join("\x1f") },
  },
);
if (result.error) throw result.error;
process.exitCode = result.status ?? 1;
