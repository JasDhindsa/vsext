# Native Workspace Switcher

A TypeScript VS Code extension and a small Rust companion that switches **existing** VS Code windows from the Windows system tray or macOS menu bar. No Electron, webviews, external service, or telemetry. The companion is included in each platform-specific VSIX.

This is an MVP for real desktop testing. See [architecture and limitations](docs/ARCHITECTURE.md), [release procedures](docs/DISTRIBUTION.md), and the [validation record](docs/VALIDATION.md). Signing and interactive platform acceptance are release gates, not claims made by this source tree.

## Install and use

1. Install the VSIX matching your desktop OS and CPU using **Extensions: Install from VSIX**. Remote SSH, WSL, and Dev Container users install it on the local desktop side.
2. Choose **Enable** in the first-run prompt, or run **Workspace Switcher: Enable Native Integration**.
3. On macOS, select **Accessibility Settings** in the native menu. Add the bundled `Workspace Switcher.app` to **Privacy & Security → Accessibility**, enable it, then run **Workspace Switcher: Restart Companion**. The app is inside the installed extension's `native` folder. The companion displays a permission message until access is granted. No permission is granted automatically.
4. Left-click the tray/menu bar icon to open the custom dark workspace popover. Select a workspace to restore and activate its existing window. Right-click the Windows tray icon for settings, history clearing, restart and Quit; you can also right-click inside the popover for these actions.
5. Focus each open VS Code window once to associate its repository/branch metadata. Before association, native title labels remain usable for switching. Branch/path subtitles and path tooltips distinguish duplicate names.

## Open, Recent, and Search

The compact popover is 392 logical pixels wide, with a charcoal panel, thin border, small folder outlines, blue selection and a bottom search field. It uses regular/semibold system typography. The height follows the visible rows (up to 480 logical pixels), so small lists and search results do not leave a large empty panel. **Open Workspaces** focuses an existing window; **Recent Workspaces** reopens a saved folder or workspace. Open rows show the Git branch and shortened path; the right badge counts local Git branches when Git metadata is available. Long text uses an ellipsis and full-path tooltips. Recent rows show relative last-used times. Windows uses Ctrl+K; macOS uses ⌘K.

Click the bottom **Search workspaces…** field, press Ctrl+K/⌘K while the panel is open, or run **Workspace Switcher: Search Repositories** from the Command Palette to open the panel with search focused. Search filters names, branches and paths directly inside the tray popover, with all query words matched case-insensitively. Use the arrow keys and Enter to choose a result; Escape or clicking outside dismisses the panel. Open results switch to their native window; Recent results open a new window. The UI uses Rust/egui with OpenGL and native accessibility support; there is no browser, HTML renderer or webview.

The last 20 repositories are remembered locally, ordered by use. Already-open repositories stay out of Recent. Long lists scroll while the search field stays fixed. History starts when a repository registers with this extension; it does not import VS Code's private recent-workspace database. Empty and unsaved windows are not stored. Use **Clear recent workspaces** from the context menu or **Workspace Switcher: Clear Recent Repositories** to erase the saved list. Currently open repositories can be remembered again when used.

Commands also include **Disable Native Integration**, **Restart Companion**, and **Open Accessibility Settings** (macOS). Quit asks all connected extension instances to disable integration. The enable setting has application scope and is shared across profiles in the same VS Code user-data installation. Disable unregisters affected instances; the companion exits 45 seconds after its final registration disconnects. Separate installations with independent user-data settings can remain connected.

Git branches use VS Code's built-in Git extension API. Local multi-root windows show the distinct branches of available repositories. Branch metadata may be absent in remote windows because their Git extension runs in a different extension host; the native title and workspace name still work. Repositories are never scanned or executed by the companion.

## Develop

Requires Node.js 22+, a stable Rust toolchain, and Windows with Visual Studio C++ build tools or macOS with Xcode command line tools. Linux and browser-hosted VS Code are not supported by this MVP.

```sh
npm ci --ignore-scripts
npm run build
npm run lint
npm test
cargo test --locked
cargo clippy --locked -- -D warnings
cargo fmt --check
npm run format:check
```

Build the companion for your platform, then stage it before pressing F5 to launch the extension development host:

```sh
rustup target add x86_64-pc-windows-msvc
cargo build --release --locked --target x86_64-pc-windows-msvc
node scripts/stage-native.mjs win32-x64
```

For Apple Silicon replace the Rust target with `aarch64-apple-darwin` and the stage target with `darwin-arm64`. Supported stage/package targets are `darwin-arm64`, `darwin-x64`, `win32-x64`, and `win32-arm64`.

```sh
npm run package -- win32-x64
```

The command validates the binary architecture and writes `dist/workspace-switcher-win32-x64.vsix`. It never downloads a companion at runtime. Signing requires staging first and then packaging with `--staged`; see the release guide. Run the native IPC smoke test on a desktop with `node scripts/smoke-native.mjs <absolute-path-to-built-companion>`; it briefly creates a tray icon and removes its own process afterward.

After `npm test` compiles the test files and the helper is staged, run `node scripts/test-host.mjs` for the real extension-host integration test. The official `@vscode/test-electron` development tool downloads a separate editor runtime into `.tools/vscode-test`, uses an isolated editor profile, enables integration, checks authenticated helper startup, then disables it. An optional absolute Code executable path uses an existing installation instead. Test-runtime downloads are development-only; installed extensions contain everything they need. The companion may remain visible for its 45-second shutdown grace period after this test.

## Privacy and troubleshooting

The authenticated listener binds only to `127.0.0.1` on an ephemeral port. A fresh 256-bit token lives in a per-login, current-user-only runtime directory under `~/.native-workspace-switcher`. Windows uses the current user's SID ACL; macOS uses directory mode 0700 and files mode 0600. Repository labels and paths travel only over this local authenticated connection. Recent repository names, paths, URIs, last branches, and use timestamps are saved in `recent.json` in that private runtime directory, survive companion restarts, and can be cleared from the menu. History is scoped to that desktop session's directory. When you authorize Pull Requests, the extension contacts GitHub for repository and PR information. Processes already running as your user, and administrators, are outside this isolation boundary. The extension logs lifecycle errors to **Output → Workspace Switcher**, without logging tokens or workspace metadata.

If a window is missing, ensure it belongs to VS Code stable or Insiders in this desktop session, and check macOS Accessibility access. Custom VS Code builds, elevated Windows editors, other login sessions, and other virtual desktops/Spaces need separate acceptance testing. Windows may refuse a foreground request under its focus-stealing rules; click the tray again. No synthetic keyboard input or security bypass is used. A registration that has not been focused is deliberately not guessed from a workspace title.

There is no startup agent or installed service. After closing all participating VS Code windows, the companion exits after its grace period. VS Code does not expose a general extension uninstall callback: uninstall/deactivation is handled through socket closure and that same grace period. Runtime files can remain after a crash and are safely replaced by the next lock owner. macOS Accessibility entries may need manual removal after uninstall or identity changes.

MIT licensed. The bundled icon is an original bracket/ribbon glyph; this project is not affiliated with Microsoft.

Right-click a local repository in Open or Recent to see its local branches. The current branch is marked. Switching is disabled while there are staged, unstaged or untracked changes, and Git status is checked again when a branch is selected. No automatic stash, force checkout or discard is performed.

Click **Pull Requests** in the footer, or run **Workspace Switcher: Assigned Pull Requests** in VS Code. After you authorize GitHub access, the footer shows the combined number of open pull requests assigned to you across open and recent workspaces with a `github.com` origin. Each GitHub repository counts once. The searchable picker shows the repository, title, author and update date for each PR. Selecting a PR focuses the repository's open VS Code window or opens its folder in a new window. If several local copies are available, the picker prefers open copies and lets you choose between equally suitable ones. The repository window shows the PR's branches, draft status and changed file count. **Checkout branch** checks out the commit shown in a local `pr/<number>` branch, adding a commit suffix when needed to preserve an existing branch. Checkout requires a clean working tree. If Git cannot fetch the PR over HTTPS, the extension retries the download with your VS Code GitHub session in a temporary bare repository. Git receives the authorization header only for that fetch.
