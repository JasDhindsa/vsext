# Building, signing, and publishing

## Platform builds

The CI matrix builds `darwin-arm64` / `aarch64-apple-darwin`, `darwin-x64` / `x86_64-apple-darwin`, `win32-x64` / `x86_64-pc-windows-msvc`, and `win32-arm64` / `aarch64-pc-windows-msvc`. macOS linking requires the Apple SDK; Windows linking requires the matching MSVC libraries. Cross-compilation checks are not runtime testing. ARM64 Windows CI uses MSVC's cross environment. CI artifacts are unsigned testing packages; CI does not publish automatically.

On a platform with the correct SDK:

```sh
npm ci --ignore-scripts
npm run build
rustup target add <rust-triple>
npm run native:build -- <vsce-target>
node scripts/stage-native.mjs <vsce-target>
# Sign here when preparing a release.
npm run package -- <vsce-target> --staged
```

Use the native build script for release builds. It remaps local profile, workspace and Rust toolchain paths that may otherwise survive symbol stripping. Staging checks for profile paths and rejects affected binaries, including pre-signed binaries. Run `node --test scripts/stage-native.test.mjs` to check this guard.

The package script checks the PE/Mach-O CPU type to prevent shipping a wrong-architecture helper. It includes the native executable/app, compiled TypeScript, license and README. `--staged` preserves signatures and stapled tickets. Inspect archives before distribution and verify the helper's executable mode on macOS after VSIX extraction. Root lockfiles make dependency resolution repeatable. Replace the provisional `publisher` with your registered identity and add the real repository URL before Marketplace publication; no repository or publisher ownership has been invented here.

The packaging tool currently needs a patched `minimatch` override (11.0.10+) because its declared 10.x range triggers security advisories. This development-only override is locked and exercised by the VSIX packaging check; it is never included in the installed extension.

Windows locks a running executable. The staging script reuses an identical Windows binary, but replacing a changed development companion requires disabling integration and waiting for the 45-second grace period. Use `--staged` when packaging an already staged/signed payload.

## macOS release gate

Review Apple's [notarization documentation](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution) and [Accessibility trust API](https://developer.apple.com/documentation/applicationservices/1459186-axisprocesstrustedwithoptions). Use a Developer ID Application certificate associated with your Apple Developer team. Keep `dev.workspaceswitcher.companion` stable (or choose your owned reverse-DNS identity before the first public release). Sign the staged `.app` with hardened runtime and a secure timestamp. A tray-only Rust application does not require disabling the sandbox protections of VS Code, JIT entitlements, or bypassing TCC.

```sh
codesign --force --options runtime --timestamp --sign "Developer ID Application: YOUR IDENTITY" "extension/native/Workspace Switcher.app"
codesign --verify --deep --strict --verbose=2 "extension/native/Workspace Switcher.app"
ditto -c -k --keepParent "extension/native/Workspace Switcher.app" companion-notarize.zip
xcrun notarytool submit companion-notarize.zip --keychain-profile YOUR_PROFILE --wait
xcrun stapler staple "extension/native/Workspace Switcher.app"
xcrun stapler validate "extension/native/Workspace Switcher.app"
spctl --assess --type execute --verbose=2 "extension/native/Workspace Switcher.app"
npm run package -- darwin-arm64 --staged
```

Repeat per architecture. Configure the notarytool credentials in a secure developer keychain; release CI should import a certificate into an ephemeral keychain and use protected environment secrets or an App Store Connect API key. Never commit certificate material or passwords. Run these checks on the actual extracted VSIX app as well: ZIP/VSIX transport can affect permissions and quarantine behavior. Notarize the app payload and staple it before packaging; a VSIX is not itself a notarizable macOS app bundle. Never remove quarantine attributes as an installation step. A signed app still needs the user's explicit Accessibility grant in System Settings. After updates, verify the stable identity preserves the grant; if macOS requests access again, guide the user through settings.

## Windows release gate

Use a trusted Authenticode identity (organization certificate with protected key, hardware-backed signing, or an approved cloud signing provider). Microsoft's [SignTool documentation](https://learn.microsoft.com/en-us/windows/win32/seccrypto/signtool) describes the supported signing/verification flow. Sign the staged executable with SHA-256 and your provider's RFC 3161 timestamp endpoint, then verify before packaging:

```powershell
signtool sign /a /fd SHA256 /tr <provider-timestamp-url> /td SHA256 extension/native/workspace-switcher.exe
signtool verify /pa /all /v extension/native/workspace-switcher.exe
npm run package -- win32-x64 --staged
```

Sign each architecture. SmartScreen reputation is independent of merely having a signature. Do not promise that a newly signed build will never prompt, disable Defender, or require elevation. Perform standard-user testing of local, remote, minimized and duplicate windows.

## Coordinated Windows and macOS release

Use one Marketplace listing and the same version for all four [platform-specific packages](https://code.visualstudio.com/api/working-with-extensions/publishing-extension#platform-specific-extensions). VS Code selects the package for the user's OS and CPU.

1. Register the publisher, confirm the ID in `extension/package.json`, add the actual repository and support URLs, and review the README and license. Keep the native and extension versions synchronized. Increment the Mac bundle build number for each release.
2. Run **Build and validate** on the release commit. The final job waits for all four builds, checks the archives together and produces `unsigned-switcher-<version>-windows-macos` for testing. The Mac jobs extract the app, check its permissions, plist and icon, and run the companion smoke test on Apple Silicon. CI has no publishing credentials.
3. Build from that same commit on the respective signing hosts. Follow both signing sections above and package each signed payload with `--staged`. Collect only these four signed VSIX files in a clean `dist/` on the release machine. Verify signatures on the extracted payloads and complete the acceptance matrix below.
4. From the repository root, run `npm ci --ignore-scripts`, `npm run build`, then `npm run release:check`. The check compares platform, CPU, publisher, version, extension code and icons against the checkout. It does not verify signing or notarization.
5. Once all checks pass and the release is approved, authenticate using the [Marketplace publishing guide](https://code.visualstudio.com/api/working-with-extensions/publishing-extension). Submit all four signed packages in one invocation.

```sh
npx --no-install vsce publish --packagePath dist/workspace-switcher-win32-x64.vsix dist/workspace-switcher-darwin-arm64.vsix dist/workspace-switcher-darwin-x64.vsix dist/workspace-switcher-win32-arm64.vsix
```

[VSCE uploads packages sequentially](https://github.com/microsoft/vscode-vsce/blob/main/src/publish.ts). If submission is interrupted, check which targets reached the Marketplace and retry only the missing packages. Announce the release after confirming that all four targets are available under the same version.

## Acceptance matrix before a release

On each requested OS/CPU, install from the produced VSIX into a clean VS Code profile. Verify first-run opt-in, native menu appearance, both Windows buttons, active marker, duplicate folder names, multi-root/empty windows, branch changes, minimized restoration, closing/crashing windows, extension host reload, concurrent startup of many windows, disable/enable/restart, Quit across profiles, uninstall grace period, and companion update adoption. Test Remote SSH, WSL (Windows), and Dev Containers, confirming the companion process is local. On macOS test permission denial/grant/revocation, signing/TCC persistence and Spaces/fullscreen. On Windows test foreground denial and elevated editors. Record startup time, idle CPU and resident memory rather than assuming a budget from library choice.
