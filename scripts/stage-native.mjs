import {
  mkdir,
  readFile,
  copyFile,
  chmod,
  rm,
  writeFile,
} from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

export const root = path.resolve(
  path.dirname(fileURLToPath(import.meta.url)),
  "..",
);
export const targets = {
  "win32-x64": ["x86_64-pc-windows-msvc", "workspace-switcher.exe", 0x8664],
  "win32-arm64": ["aarch64-pc-windows-msvc", "workspace-switcher.exe", 0xaa64],
  "darwin-x64": ["x86_64-apple-darwin", "workspace-switcher", 0x01000007],
  "darwin-arm64": ["aarch64-apple-darwin", "workspace-switcher", 0x0100000c],
};
export function validateBinary(bytes, target) {
  const specification = targets[target];
  if (!specification) throw new Error(`Unsupported target: ${target}`);
  // A stripped release can retain source locations in Rust panic strings.
  // Also check UTF-16LE, including paths starting at an odd byte offset.
  const profilePath =
    /(?:[a-z]:[\\/]+users[\\/]+|\/(?:users|home)\/)[^\\/\0\r\n]+[\\/]/i;
  if (
    profilePath.test(bytes.toString("latin1")) ||
    profilePath.test(bytes.toString("utf16le")) ||
    profilePath.test(bytes.toString("utf16le", 1))
  ) {
    throw new Error(
      "Native binary contains a local user path. Rebuild with npm run native:build before packaging.",
    );
  }
  const machine = specification[2];
  if (target.startsWith("win32")) {
    if (bytes.length < 64 || bytes.readUInt16LE(0) !== 0x5a4d)
      throw new Error("Expected a PE executable");
    const pe = bytes.readUInt32LE(0x3c);
    if (
      pe + 6 > bytes.length ||
      bytes.readUInt32LE(pe) !== 0x4550 ||
      bytes.readUInt16LE(pe + 4) !== machine
    )
      throw new Error("PE architecture does not match VSIX target");
  } else if (
    bytes.length < 8 ||
    bytes.readUInt32LE(0) !== 0xfeedfacf ||
    bytes.readUInt32LE(4) !== machine
  )
    throw new Error("Mach-O architecture does not match VSIX target");
}
export function stagedBinary(target) {
  if (!targets[target]) throw new Error(`Unsupported target: ${target}`);
  return path.join(
    root,
    "extension",
    "native",
    ...(target.startsWith("darwin")
      ? ["Workspace Switcher.app", "Contents", "MacOS", "workspace-switcher"]
      : ["workspace-switcher.exe"]),
  );
}
// ic08 stores a 256px PNG directly, so Finder uses the exact Marketplace artwork.
export function macIcon(png) {
  if (png.readUInt32BE(16) !== 256 || png.readUInt32BE(20) !== 256)
    throw new Error("Expected a 256px extension icon");
  const header = Buffer.alloc(16);
  header.write("icns");
  header.writeUInt32BE(16 + png.length, 4);
  header.write("ic08", 8);
  header.writeUInt32BE(8 + png.length, 12);
  return Buffer.concat([header, png]);
}

export async function stage(target) {
  const specification = targets[target];
  if (!specification)
    throw new Error("Pass win32-x64, win32-arm64, darwin-x64, or darwin-arm64");
  const [triple, executable] = specification;
  const source = path.join(root, "target", triple, "release", executable);
  const sourceBytes = await readFile(source);
  validateBinary(sourceBytes, target);
  const destination = stagedBinary(target);
  if (target.startsWith("win32")) {
    // A recently closed development host may still have this exact executable
    // running during the shared companion's grace period. No replacement is needed.
    try {
      if (sourceBytes.equals(await readFile(destination))) return;
    } catch (error) {
      if (error.code !== "ENOENT") throw error;
    }
  }
  const nativeDir = path.join(root, "extension", "native");
  // Fixed workspace child path: never delete a user-supplied directory.
  try {
    await rm(nativeDir, { recursive: true, force: true });
  } catch (error) {
    if (error.code === "EPERM" || error.code === "EBUSY")
      throw new Error(
        "The staged companion is running. Disable integration and wait 45 seconds before replacing it, or use package --staged to package the existing payload.",
        { cause: error },
      );
    throw error;
  }
  await mkdir(path.dirname(destination), { recursive: true });
  await copyFile(source, destination);
  await chmod(destination, 0o755);
  if (target.startsWith("darwin")) {
    const contents = path.resolve(path.dirname(destination), "..");
    const resources = path.join(contents, "Resources");
    const { version } = JSON.parse(
      await readFile(path.join(root, "extension", "package.json"), "utf8"),
    );
    await mkdir(resources, { recursive: true });
    await writeFile(
      path.join(resources, "Switcher.icns"),
      macIcon(await readFile(path.join(root, "extension", "icon.png"))),
    );
    await writeFile(
      path.join(contents, "Info.plist"),
      `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>dev.workspaceswitcher.companion</string>
<key>CFBundleName</key><string>Workspace Switcher</string>
<key>CFBundleExecutable</key><string>workspace-switcher</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleIconFile</key><string>Switcher.icns</string>
<key>CFBundleShortVersionString</key><string>${version}</string>
<key>CFBundleVersion</key><string>37</string>
<key>LSUIElement</key><true/>
<key>LSMinimumSystemVersion</key><string>11.0</string>
</dict></plist>
`,
    );
  }
}
if (
  process.argv[1] &&
  path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)
)
  await stage(process.argv[2]);
