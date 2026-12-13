import { readFile, readdir } from "node:fs/promises";
import path from "node:path";
import { buffer } from "node:stream/consumers";
import { fileURLToPath } from "node:url";
import { openPromise } from "yauzl";
import {
  macIcon,
  root,
  stagedBinary,
  targets,
  validateBinary,
} from "./stage-native.mjs";

const extension = path.join(root, "extension");
const metadata = JSON.parse(
  await readFile(path.join(extension, "package.json"), "utf8"),
);
const icon = await readFile(path.join(extension, "icon.png"));
const contents = "extension/native/Workspace Switcher.app/Contents";
const filename = (target) => `workspace-switcher-${target}.vsix`;

// Inspect the actual archive without extracting or running its contents.
async function readArchive(file) {
  const zip = await openPromise(file);
  const files = new Map();
  let remaining = 64 * 1024 * 1024;
  try {
    for await (const entry of zip.eachEntry()) {
      const name = entry.fileName;
      if (files.has(name)) throw new Error(`Duplicate file: ${name}`);
      remaining -= entry.uncompressedSize;
      if (remaining < 0) throw new Error("Unexpectedly large VSIX");
      files.set(name, {
        data: await buffer(await zip.openReadStreamPromise(entry)),
        mode: entry.externalFileAttributes >>> 16,
      });
    }
  } finally {
    zip.close();
  }
  return files;
}

export async function validatePackage(files, target) {
  const get = (name) => {
    const entry = files.get(name);
    if (!entry?.data.length) throw new Error(`Missing or empty ${name}`);
    return entry.data;
  };
  const pkg = JSON.parse(get("extension/package.json"));
  const manifest = get("extension.vsixmanifest").toString();
  const identity = manifest.match(/<Identity\s[^>]*>/)?.[0] ?? "";
  for (const [attribute, value] of Object.entries({
    Id: metadata.name,
    Version: metadata.version,
    Publisher: metadata.publisher,
    TargetPlatform: target,
  })) {
    if (!identity.includes(` ${attribute}="${value}"`))
      throw new Error(`Wrong VSIX ${attribute}, expected ${value}`);
  }
  for (const key of ["name", "publisher", "version", "icon", "main"]) {
    if (pkg[key] !== metadata[key]) throw new Error(`Wrong extension ${key}`);
  }
  if (
    !manifest.includes("<Icon>extension/icon.png</Icon>") ||
    !get("extension/icon.png").equals(icon)
  )
    throw new Error("Stale Marketplace icon");

  const mac = target.startsWith("darwin");
  const binaryName = path
    .relative(root, stagedBinary(target))
    .split(path.sep)
    .join("/");
  const binary = get(binaryName);
  validateBinary(binary, target);
  // The companion embeds CARGO_PKG_VERSION in its IPC handshake.
  if (!binary.includes(metadata.version))
    throw new Error("Expected extension version missing from native helper");
  const tray = await readFile(
    path.join(root, "native", "icons", mac ? "template.png" : "tray.png"),
  );
  if (!binary.includes(tray) || !binary.includes(icon))
    throw new Error("Stale embedded tray or window icon");
  if (mac) {
    if (!(files.get(binaryName).mode & 0o100))
      throw new Error("Missing macOS execute permission");
    const info = get(`${contents}/Info.plist`).toString();
    if (
      !info.includes(
        `<key>CFBundleShortVersionString</key><string>${metadata.version}</string>`,
      ) ||
      !info.includes(
        "<key>CFBundleIconFile</key><string>Switcher.icns</string>",
      ) ||
      !get(`${contents}/Resources/Switcher.icns`).equals(macIcon(icon))
    )
      throw new Error("Wrong macOS app version or icon");
  }
  get("extension/dist/extension.js");
  const dist = path.join(extension, "dist");
  for (const name of await readdir(dist)) {
    if (!name.endsWith(".js")) continue;
    const expected = await readFile(path.join(dist, name), "utf8");
    const actual = get(`extension/dist/${name}`).toString();
    if (actual.replaceAll("\r\n", "\n") !== expected.replaceAll("\r\n", "\n"))
      throw new Error(`Stale extension code: ${name}`);
  }
}

export async function checkPackage(target) {
  const files = await readArchive(path.join(root, "dist", filename(target)));
  await validatePackage(files, target);
  console.log(
    `Verified ${metadata.publisher}.${metadata.name} ${metadata.version} for ${target}`,
  );
}

if (
  process.argv[1] &&
  path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)
) {
  const packages = await readdir(path.join(root, "dist"));
  const missing = Object.keys(targets).filter(
    (target) => !packages.includes(filename(target)),
  );
  if (missing.length)
    throw new Error(`Incomplete release. Missing ${missing.join(", ")}`);
  for (const target of Object.keys(targets)) await checkPackage(target);
}
