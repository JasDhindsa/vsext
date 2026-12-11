import { rm } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
const output = process.argv[2];
if (!["dist", "dist-test"].includes(output))
  throw new Error("Only extension build outputs may be cleaned");
const root = path.resolve(
  path.dirname(fileURLToPath(import.meta.url)),
  "..",
  "extension",
);
const target = path.resolve(root, output);
if (path.dirname(target) !== root)
  throw new Error("Output must remain in the extension directory");
await rm(target, { recursive: true, force: true });
