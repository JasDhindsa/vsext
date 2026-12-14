# Native Workspace Switcher

Switch between your open VS Code projects in one click—from the Windows system tray or macOS menu bar. Native Workspace Switcher keeps your existing windows available, remembers recent repositories, and puts search, Git status, saved workspaces, and pull requests in one fast popover.

![Workspace Switcher showing open and recent repositories](docs/screenshots/switcher-overview.png)

_Open and recent repositories from the native menu bar popover._

![Workspace Switcher filtering repositories by branch](docs/screenshots/switcher-search.png)

_Search repositories by branch, path, status, or name without leaving your workflow._

## Why you’ll like it

- **Instant window switching** — focus an existing VS Code window without hunting through the OS window list.
- **Native on Windows and macOS** — a system tray or menu bar companion with a lightweight VS Code extension.
- **Search everywhere** — find repositories by name, branch, path, Git status, pin, or pull request.
- **Recent repositories and saved workspaces** — reopen projects quickly and group related repositories together.
- **Git-aware workflow** — see branches, changed files, ahead/behind counts, and switch local branches safely.
- **Optional GitHub pull requests** — browse assigned and review-requested PRs without leaving the switcher.
- **Keyboard-first** — use `Alt+Space` on Windows or `Option+Space` on macOS, with configurable shortcuts.

The extension includes its native companion in each platform-specific VSIX. It does not use Electron, webviews, an external background service, or telemetry.

## Install

Install the VSIX matching your operating system and CPU from **Extensions: Install from VSIX**. The companion is bundled, so you do not need Rust, Node.js, or a separate background service.

On macOS, enable the bundled companion under **System Settings → Privacy & Security → Accessibility**, then restart the companion from the extension command palette. Windows users can enable the companion directly from the first-run prompt.

## Quick start

1. Run **Workspace Switcher: Enable Native Integration**.
2. Press `Alt+Space` on Windows or `Option+Space` on macOS.
3. Select a repository to focus its existing VS Code window.
4. Use the search field, saved workspaces, or right-click menus to manage larger project sets.

This is an MVP for real desktop testing. See [architecture and limitations](docs/ARCHITECTURE.md), [release procedures](docs/DISTRIBUTION.md), and the [validation record](docs/VALIDATION.md). Signing and interactive platform acceptance are release gates, not claims made by this source tree.

## Install and use

The VSIX includes the native switcher. You can run it without installing Rust, Node.js or a separate background service. Git features use your local Git installation.

1. Install the VSIX matching your desktop OS and CPU using **Extensions: Install from VSIX**. Remote SSH, WSL, and Dev Container users install it on the local desktop side.
2. Choose **Enable** in the first-run prompt, or run **Workspace Switcher: Enable Native Integration**.
3. On macOS, select **Accessibility Settings** in the native menu. Add the bundled `Workspace Switcher.app` to **Privacy & Security → Accessibility**, enable it, then run **Workspace Switcher: Restart Companion**. The app is inside the installed extension's `native` folder. The companion displays a permission message until access is granted. No permission is granted automatically.
4. Left-click the tray/menu bar icon to open the custom dark workspace popover. Select a workspace to restore and activate its existing window. Right-click the Windows tray icon for settings, history clearing, restart and Quit; you can also right-click inside the popover for these actions.
5. Focus each open VS Code window once to associate its repository/branch metadata. Before association, native title labels remain usable for switching. Branch/path subtitles and path tooltips distinguish duplicate names.

## Open, Recent, and Search

Press **Alt+Space** on Windows or **Option+Space** on macOS to open the switcher in the centre of the screen from any app. Press it again to dismiss. This replaces the usual function of that combination while the switcher is running. Change `workspaceSwitcher.globalShortcut` in VS Code Settings to another combination such as `Ctrl+Alt+K`, or clear the setting to disable it. If another app owns that shortcut, the tray remains available.

The compact popover is 392 logical pixels wide, with a charcoal panel, thin border, small folder outlines, a subtle selection mark and a top search field. It uses regular/semibold system typography. The height stays at 420 logical pixels as you expand workspaces, filter results or browse pull requests. Scroll inside either list while the search and footer controls stay in place. **Open Repositories** focuses an existing window; **Recent Repositories** reopens a saved folder or workspace. Open rows show the Git branch and shortened path; the right badge counts local Git branches when Git metadata is available. Long text uses an ellipsis and full-path tooltips. Recent rows show relative last-used times. Windows uses Ctrl+K; macOS uses ⌘K.

Click the **Search workspaces…** field, press Ctrl+K/⌘K while the panel is open, or run **Workspace Switcher: Search Repositories** from the Command Palette to open the panel with search focused. Search filters names, branches and paths directly inside the tray popover, with all query words matched case-insensitively. Use the arrow keys and Enter to choose a result; Escape or clicking outside dismisses the panel. Open results switch to their native window; Recent results open a new window. The UI uses Rust/egui with OpenGL and native accessibility support; there is no browser, HTML renderer or webview.

Combine search terms to narrow the results. For example, `@main !dirty` finds changed repositories with a branch containing “main”. Unknown Git status is excluded from both clean and dirty results.

| Search              | Matches                                                            |
| ------------------- | ------------------------------------------------------------------ |
| `@feature`          | Current branch names containing “feature”                          |
| `!dirty`, `!clean`  | Repositories with or without local changes                         |
| `!ahead`, `!behind` | Outgoing or incoming commits relative to the last fetched upstream |
| `!pinned`           | Pinned repositories                                                |
| `#42`, `#auth`      | A PR number or text in your combined PR list                       |
| `!review`           | Direct review requests, optionally combined with PR search terms   |

The last 20 repositories are remembered locally, ordered by use. Already-open repositories stay out of Recent. Long lists scroll while the search field stays fixed. History starts when a repository registers with this extension; it does not import VS Code's private recent-workspace database. Empty and unsaved windows are not stored. Use **Clear recent workspaces** from the context menu or **Workspace Switcher: Clear Recent Repositories** to erase the saved list. Currently open repositories can be remembered again when used.

Commands also include **Disable Native Integration**, **Restart Companion**, and **Open Accessibility Settings** (macOS). Quit asks all connected extension instances to disable integration. The enable setting has application scope and is shared across profiles in the same VS Code user-data installation. Disable unregisters affected instances; the companion exits 45 seconds after its final registration disconnects. Separate installations with independent user-data settings can remain connected.

Git branches use VS Code's built-in Git extension API. Local multi-root windows show the distinct branches of available repositories. Branch metadata may be absent in remote windows because their Git extension runs in a different extension host; the native title and workspace name still work. The companion uses local Git for branch operations and status. An amber dot marks uncommitted changes. Nonzero ↑ and ↓ counts show outgoing and incoming commits relative to the last fetched upstream. The switcher does not fetch to update these counts. Open windows follow Git events. Closed local folders refresh when the panel opens, with a five-second cache.

## Pins, saved workspaces and shortcuts

- Right-click a registered workspace to pin it above saved workspaces. Select it to focus the existing window or reopen the saved workspace. Right-click again to unpin.
- With search cleared, drag a pinned repository, saved workspace or repository inside an expanded workspace. The line shows where it will land. Order is saved separately within each list.
- Choose **+ New workspace** in the footer, name it, select repositories and save. Click a row in **Saved Workspaces** to expand or collapse it. Select a repository to focus or reopen it. Search includes workspace names and saved repositories even if they no longer appear in Recent.
- Right-click a saved workspace for **Open all**, **Edit workspace**, or **Delete workspace**. Open all skips repositories that are already open or opening. Right-click a repository and choose **Add to workspace** to add it to an existing collection. Clearing Recent preserves pins and saved workspaces in the local `library.json` file.
- Right-click a trusted local folder for **Open in terminal** or **Open on GitHub**. The terminal opens in a separate window in the repository directory, including for closed repositories. Windows uses Windows Terminal's default profile when available and falls back to Command Prompt. macOS uses Terminal. GitHub links use the github.com origin and can open the repository, current branch or associated PR.
- **Create branch** creates a local branch from HEAD and switches to it after checking for changes. Existing names are rejected. **Switch branch** lists existing local branches.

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
npm run native:build -- win32-x64
node scripts/stage-native.mjs win32-x64
```

For Apple Silicon replace the Rust target with `aarch64-apple-darwin` and the stage target with `darwin-arm64`. Supported stage/package targets are `darwin-arm64`, `darwin-x64`, `win32-x64`, and `win32-arm64`.

```sh
npm run package -- win32-x64
```

The command validates the binary architecture and writes `dist/workspace-switcher-win32-x64.vsix`. It never downloads a companion at runtime. Signing requires staging first and then packaging with `--staged`; see the release guide. Run the native IPC smoke test on a desktop with `node scripts/smoke-native.mjs <absolute-path-to-built-companion>`; it briefly creates a tray icon and removes its own process afterward.

After `npm test` compiles the test files and the helper is staged, run `node scripts/test-host.mjs` for the real extension-host integration test. The official `@vscode/test-electron` development tool downloads a separate editor runtime into `.tools/vscode-test`, uses an isolated editor profile, enables integration, checks authenticated helper startup, then disables it. An optional absolute Code executable path uses an existing installation instead. Test-runtime downloads are development-only; installed extensions contain everything they need. The companion may remain visible for its 45-second shutdown grace period after this test.

## Privacy and troubleshooting

Git operations require a trusted local folder. Reopen older saved entries in a trusted window to enable Git actions. The switcher disables Git hooks and filesystem monitor commands for its own Git processes. If your workflow needs a post-checkout hook, use Git directly for that switch. Keep your system Git up to date. Only trust repositories and PR code you are comfortable running locally.

The authenticated listener binds only to `127.0.0.1` on an ephemeral port. Each launch creates separate 256-bit secrets for the extension and the companion. The endpoint file lives in a per-login, current-user-only runtime directory under `~/.native-workspace-switcher`. Windows uses the current user's SID ACL; macOS uses directory mode 0700 and files mode 0600. The extension shares workspace metadata with the companion over that connection. Recent repository names, paths, URIs, last branches, and use timestamps are saved in `recent.json` in that private runtime directory, survive companion restarts, and can be cleared from the menu. History is scoped to that desktop session's directory. Pinned folders and workspace groups are stored in `library.json`. Window associations are stored in `window-bindings.json`. Clearing recent workspaces leaves those separate files intact. To remove all local switcher data, disable integration in every profile, wait for the companion to exit, then remove `~/.native-workspace-switcher`.

Pull requests are optional. With GitHub authorization, the extension sends repository identifiers and account-specific queries to GitHub for open and recent repositories. It requests the GitHub [`repo` scope](https://docs.github.com/en/apps/oauth-apps/building-oauth-apps/scopes-for-oauth-apps), which also permits writing to private repositories. The switcher reads PR information and fetches commits for local checkout. It does not push changes. VS Code manages the sign-in session. Processes already running as your user, and administrators, are outside this isolation boundary. The extension logs lifecycle errors to **Output → Workspace Switcher**, without logging tokens or workspace metadata.

If a window is missing, ensure it belongs to VS Code stable or Insiders in this desktop session, and check macOS Accessibility access. Custom VS Code builds, elevated Windows editors, other login sessions, and other virtual desktops/Spaces need separate acceptance testing. Windows may refuse a foreground request under its focus-stealing rules; click the tray again. No synthetic keyboard input or security bypass is used. A registration that has not been focused is deliberately not guessed from a workspace title.

There is no startup agent or installed service. After closing all participating VS Code windows, the companion exits after its grace period. VS Code does not expose a general extension uninstall callback: uninstall/deactivation is handled through socket closure and that same grace period. Runtime files can remain after a crash and are safely replaced by the next lock owner. macOS Accessibility entries may need manual removal after uninstall or identity changes.

MIT licensed. The icon is an original folded ribbon. This project is independent of Microsoft.

Choose **Switch branch** in the repository menu to see local branches. The current branch is marked. Switching is disabled while there are staged, unstaged or untracked changes, and Git status is checked again when a branch is selected. No automatic stash, force checkout or discard is performed.

Click **Pull Requests** in the footer. Switch between **Assigned** and **Review requested** by clicking a tab or pressing Ctrl+Tab. Review requests include direct requests for your GitHub account. The footer counts each PR once even if it appears in both tabs. Search by number, title, repository, author or status. Use the back arrow or Escape to return to your workspace list. The separate **Workspace Switcher: Assigned Pull Requests** command remains available in VS Code. After you authorize GitHub access, the footer shows the combined number of open pull requests assigned to you or awaiting your review across open and recent workspaces with a `github.com` origin. Each GitHub repository counts once. The searchable picker shows the repository, title, author and update date for each PR. GitHub checks, approvals, requested changes and conflicts appear as small icons when available. Hover a PR for its full title and status text. Right-click to open it on GitHub. The switcher preloads the list in memory and refreshes it about every three minutes. PR titles can appear before checks finish. Both refresh buttons update the list and count together. Changing GitHub sessions or the set of repository folders clears the cached list. Selecting a PR focuses the repository's open VS Code window or opens its folder in a new window. If several local copies are available, the picker prefers open copies and lets you choose between equally suitable ones. The repository window shows the PR's branches, draft status and changed file count. **Checkout branch** checks out the commit shown in a local `pr/<number>` branch, adding a commit suffix when needed to preserve an existing branch. Checkout requires a clean working tree. If Git cannot fetch the PR over HTTPS, the extension retries the download with your VS Code GitHub session in a temporary bare repository. Git receives the authorization header only for that fetch.
