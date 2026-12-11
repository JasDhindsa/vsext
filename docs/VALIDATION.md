# Validation record

This file records checks performed in the Windows development environment. CI configuration describes intended coverage and is not evidence that a remote workflow has run. Interactive window-switching and macOS permission behavior require separate desktop acceptance testing.

## Executed successfully

- TypeScript compilation and strict type checking (`npm run build`, `npm run lint`).
- Ten Node tests: endpoint validation, empty/multi-root labels, UTF-8 metadata bounds, unique changed-file counts, local branch counts and query errors, detached HEAD labels, forward-compatible version handling, package/companion version alignment, and real TCP upgrade/registration/catalogue/selection/reconnection. Loopback tests require execution outside this environment's network-restricted sandbox.
- Twenty-one Rust unit tests: mapping policy, persisted window-link restoration, branch counts independent of changed-file counts (including zero), stale focus rejection, mapping eviction/closed handles, display-label bounds, protocol compatibility, command/token rejection, MRU limits/order, open/recent exclusion, history round-trip/corruption, integrated search matching, relative age formatting and screen clamping.
- Rustfmt and Clippy with warnings denied on Windows x64, Windows ARM64, macOS ARM64, and macOS x64 (the non-host platforms were cross-target checks).
- Windows x64 optimized native build.
- Native-process smoke on Windows x64: startup, single instance, authentication, registration, Open/Recent separation, reopen dispatch, history surviving restart, persisted-history clearing, restart/shutdown. The extended `--idle` run also verified that the hidden app honors its 45-second grace period after the final registration disconnects.
- Real VS Code 1.149.0 extension-host test with a separate profile/runtime directory: UI-host activation, command registration, enable, bundled helper startup, authenticated IPC, native popover search-command invocation and disable. The v0.3.9 run additionally verified real Git API branch counting in an isolated repository with two local branches, one tag and one remote-tracking ref; the badge count was two.
- Visual Windows inspection of the v0.3 reference preview: dark rounded translucent panel, pointer, folder icons, blue selection, two-line open rows, counts, recent ages and fixed bottom search field. Typing `mcp` in the integrated field visibly filtered the Open section to mcp-server and the Recent section to zero. Native accessibility exposes workspace buttons and the search edit field. Fixture data is confined to an explicit developer preview; normal mode shows real editor data.
- v0.3.1 compact preview inspection: 392 × 421 logical pixels for the reference's three open/five recent rows, semibold system type and tighter rows; searching `mcp` shrank the actual window to 392 × 229 while retaining keyboard focus. The legacy 548-pixel width and extra vertical space were removed. Routine hover tooltips are now limited to truncated text and duplicate names.
- Windows x64 VSIX generation, with architecture verification. Archive inspection confirms only manifest, compiled JS, license, README, docs, and the native helper are packaged; no development tools or test runtime are shipped.
- npm dependency audit: zero known vulnerabilities after applying the documented packaging-only minimatch override.

## Not executed / environment limitations

- Windows ARM64 linking failed because the required ARM64 MSVC linker/toolset is absent. Compile checks passed; no ARM64 VSIX was fabricated.
- macOS packages cannot be linked/signed/notarized on this Windows host without Apple's SDK and credentials. Both macOS architectures passed Rust checks; no Mac runtime testing is claimed.
- No interactive tray-click switching, minimized-window restoration, multi-window Git display, macOS Accessibility grant flow, Spaces/fullscreen, Remote SSH, WSL, or Dev Container acceptance has been performed. Follow DISTRIBUTION.md's matrix before release.
- Older v0.2 editor-hosted picker inspection hit a computer-use binding error. The separate native v0.3 popover preview was successfully targetable and inspected. Native focus switching and minimized restoration still need interactive acceptance; preview fixtures do not establish that behavior.
- No code signing, notarization, Marketplace publishing, GitHub-hosted workflow execution, or CPU/memory benchmark was performed. The provisional Marketplace publisher must be replaced by a real registered identity.

The generated Windows x64 VSIX is an **unsigned local testing artifact**, not a signed public release.

- v0.3.10 regression checks cover late window-link restoration, fallback precedence and remote-URI rejection, and read-only real Git queries for missing/empty repositories, local branches, tags and remote-tracking refs.

- v0.3.11: isolated real Git fixtures verify clean branch switching, local-branch-only selection, and rejection of untracked, staged and unstaged changes created after a clean menu snapshot. File contents and current branch remain intact on blocked operations. A further fixture verifies that ignored local files are not overwritten even when Git status is otherwise clean. Headless native UI input verifies right-click requests for Open/Recent and suppression of background actions while a popup is open.
