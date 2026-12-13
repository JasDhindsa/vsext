import assert from "node:assert/strict";
import { readFile, readdir } from "node:fs/promises";
import path from "node:path";
import { test } from "node:test";
import { validatePackage } from "./check-release.mjs";
import { macIcon, root, targets } from "./stage-native.mjs";

const app = "extension/native/Workspace Switcher.app/Contents";
const pkg = JSON.parse(
  await readFile(path.join(root, "extension/package.json")),
);
const icon = await readFile(path.join(root, "extension/icon.png"));

// Minimal PE/Mach-O headers exercise release validation without cross-linking.
async function fixture(target) {
  const mac = target.startsWith("darwin");
  const files = new Map();
  const put = (name, data) =>
    files.set(name, { data: Buffer.from(data), mode: 0o755 });
  put("extension/package.json", JSON.stringify(pkg));
  put(
    "extension.vsixmanifest",
    `<Identity Id="${pkg.name}" Publisher="${pkg.publisher}" Version="${pkg.version}" TargetPlatform="${target}"/><Icon>extension/icon.png</Icon>`,
  );
  put("extension/icon.png", icon);
  const dist = path.join(root, "extension/dist");
  for (const name of await readdir(dist)) {
    if (name.endsWith(".js"))
      put(`extension/dist/${name}`, await readFile(path.join(dist, name)));
  }
  const header = Buffer.alloc(80);
  const tray = await readFile(
    path.join(root, "native/icons", mac ? "template.png" : "tray.png"),
  );
  if (mac) {
    header.writeUInt32LE(0xfeedfacf);
    header.writeUInt32LE(targets[target][2], 4);
    put(`${app}/Resources/Switcher.icns`, macIcon(icon));
    put(
      `${app}/Info.plist`,
      `<key>CFBundleShortVersionString</key><string>${pkg.version}</string><key>CFBundleIconFile</key><string>Switcher.icns</string>`,
    );
  } else {
    header.write("MZ");
    header.writeUInt32LE(64, 60);
    header.write("PE", 64);
    header.writeUInt16LE(targets[target][2], 68);
  }
  put(
    mac
      ? `${app}/MacOS/workspace-switcher`
      : "extension/native/workspace-switcher.exe",
    Buffer.concat([header, tray, icon, Buffer.from(pkg.version)]),
  );
  return files;
}

test("all four target layouts carry the current branding and JS", async () => {
  for (const target of Object.keys(targets))
    await validatePackage(await fixture(target), target);
});

test("rejects a mixed release or stale logo", async () => {
  const files = await fixture("win32-x64");
  const check = () => validatePackage(files, "win32-x64");
  await assert.rejects(validatePackage(files, "win32-arm64"), /TargetPlatform/);
  const js = files.get("extension/dist/extension.js");
  js.data[0] ^= 1;
  await assert.rejects(check(), /Stale extension code/);
  js.data[0] ^= 1;
  const exe = files.get("extension/native/workspace-switcher.exe").data;
  exe.fill(0, 80, exe.length - pkg.version.length);
  await assert.rejects(check(), /embedded/);
  files.get("extension/icon.png").data.fill(0);
  await assert.rejects(check(), /Marketplace icon/);
  files.get("extension/package.json").data = Buffer.from(
    JSON.stringify({ ...pkg, version: "0.0.0" }),
  );
  await assert.rejects(check(), /extension version/);
});

test("rejects an unlaunchable Mac helper or missing Finder icon", async () => {
  const files = await fixture("darwin-arm64");
  const binary = files.get(`${app}/MacOS/workspace-switcher`);
  binary.mode = 0o644;
  await assert.rejects(
    validatePackage(files, "darwin-arm64"),
    /execute permission/,
  );
  binary.mode = 0o755;
  files.delete(`${app}/Resources/Switcher.icns`);
  await assert.rejects(validatePackage(files, "darwin-arm64"), /Switcher.icns/);
});
