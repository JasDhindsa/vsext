# Building, signing, and publishing

## Platform builds

The CI matrix builds `darwin-arm64` / `aarch64-apple-darwin`, `darwin-x64` / `x86_64-apple-darwin`, `win32-x64` / `x86_64-pc-windows-msvc`, and `win32-arm64` / `aarch64-pc-windows-msvc`. macOS linking requires the Apple SDK; Windows linking requires the matching MSVC libraries. Cross-compilation checks are not runtime testing. ARM64 Windows CI uses MSVC's cross environment. CI artifacts are unsigned testing packages; CI does not publish automatically.

On a platform with the correct SDK:

```sh
npm ci --ignore-scripts
npm run build
rustup target add <rust-triple>
cargo build --release --locked --target <rust-triple>
node scripts/stage-native.mjs <vsce-target>
# Sign here when preparing a release.
npm run package -- <vsce-target> --staged
```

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

## Marketplace

Follow the official [publishing guide](https://code.visualstudio.com/api/working-with-extensions/publishing-extension), including platform-specific VSIX targets and current authentication requirements. Register your publisher, set its identity in `extension/package.json`, add your actual repository and support URLs, review the generated README/LICENSE, and inspect every VSIX. Keep credentials in protected CI environments. Use the current supported Marketplace authentication method and publish each signed platform package with `vsce publish --packagePath <vsix>`. Keep unsigned PR builds separate from release artifacts. A tag/release should require all tests, code-sign/notary verification and the interactive acceptance matrix; credentials are intentionally not preconfigured in this repository.

## Acceptance matrix before a release

On each requested OS/CPU, install from the produced VSIX into a clean VS Code profile. Verify first-run opt-in, native menu appearance, both Windows buttons, active marker, duplicate folder names, multi-root/empty windows, branch changes, minimized restoration, closing/crashing windows, extension host reload, concurrent startup of many windows, disable/enable/restart, Quit across profiles, uninstall grace period, and companion update adoption. Test Remote SSH, WSL (Windows), and Dev Containers, confirming the companion process is local. On macOS test permission denial/grant/revocation, signing/TCC persistence and Spaces/fullscreen. On Windows test foreground denial and elevated editors. Record startup time, idle CPU and resident memory rather than assuming a budget from library choice.
