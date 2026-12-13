# Validation record

This file records checks performed in the Windows development environment. CI configuration describes intended coverage and is not evidence that a remote workflow has run. Interactive window-switching and macOS permission behavior require separate desktop acceptance testing.

## 0.3.31 release checks on Windows x64

- The release uses eframe 0.38 with Glow and AccessKit. Rust tests (44), Node tests (18), TypeScript checks and Clippy for the four Windows and macOS targets passed. Runtime testing covered Windows x64 only.
- A local scan against the December 12 crates.io OSV snapshot found no matching advisories in the four supported dependency trees. The lockfile still contains glib, proc-macro-error and zbus-related advisory matches outside those trees. Neither paste nor ttf-parser remains in the lockfile.
- The Windows smoke test opened and dismissed the panel twice, measured 0 ms of CPU time over four hidden seconds and verified shutdown after the 45-second grace period both after the last disconnect and when no editor ever registered. The disposable PR checkout test passed with Git 2.56.1.windows.2 and simulated GitHub responses.
- In six alternating launches per version with fresh runtime directories, median time from spawning the process to its first authenticated catalogue response was 198 ms on 0.3.29 and 220 ms on 0.3.31. These timings exclude VS Code startup and the first visible paint.
- After two opens and dismissals, a separate ten-second hidden sample measured 0 ms of CPU time on 0.3.29 and 15.6 ms on 0.3.31. Final working sets were 82.7 MiB and 71.4 MiB respectively, with 60.7 MiB and 46.5 MiB of private memory. Memory varied across runs. These samples cover the companion alone and do not establish a long-term limit. The Windows x64 executable grew from 5.48 MiB to 6.15 MiB.

## 0.3.29 release checks on Windows x64

- 18 Node tests and 44 Rust tests passed. TypeScript, formatting and Rust Clippy checks passed. Cross-target checks cover Windows ARM64 and macOS x64 and ARM64. Only Windows x64 was run.
- The local IPC test rejects a server that returns the client token instead of its independent proof. Missing or revoked trust disables Git work. The checkout test verifies the Git hook and filesystem monitor overrides.
- A disposable local repository and simulated GitHub responses exercised direct review checkout, withdrawal during confirmation, dirty-tree rejection, the authenticated retry, and cleanup. No real PR was checked out.
- In separate isolated runs we opened and dismissed the same release panel and sampled process CPU time and working set for 20 seconds. Windows reported 18.28 CPU seconds for 0.3.28 and 0 measurable CPU seconds for 0.3.29. The latter ended at 76.2 MiB resident and 54.2 MiB private. The samples exclude VS Code and Git subprocesses, and do not establish a long-term memory ceiling. The Windows smoke test with `--idle` checks for sustained polling even when no frames are drawn.
- The npm audit returned no advisories. A local check of Cargo.lock against the December 12 OSV crates.io snapshot identified two [serde_json](https://rustsec.org/advisories/RUSTSEC-2026-0650.html) [advisories](https://rustsec.org/advisories/RUSTSEC-2026-0649.html) addressed by 1.0.157. The four target dependency trees still include the unmaintained ttf-parser via egui. Windows also uses the unmaintained paste build macro. The glib and quick-xml advisory matches in the lockfile are absent from these four build graphs.
- The local Windows package is unsigned. A dependency scan cannot establish the absence of defects. Keep the host Git installation updated and perform release validation on each supported OS before public distribution.

## Historical validation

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
- No code signing, notarization, Marketplace publishing or GitHub-hosted workflow execution was performed. The provisional Marketplace publisher must be replaced by a real registered identity.

The generated Windows x64 VSIX is an **unsigned local testing artifact**, not a signed public release.

- v0.3.10 regression checks cover late window-link restoration, fallback precedence and remote-URI rejection, and read-only real Git queries for missing/empty repositories, local branches, tags and remote-tracking refs.

- v0.3.11: isolated real Git fixtures verify clean branch switching, local-branch-only selection, and rejection of untracked, staged and unstaged changes created after a clean menu snapshot. File contents and current branch remain intact on blocked operations. A further fixture verifies that ignored local files are not overwritten even when Git status is otherwise clean. Headless native UI input verifies right-click requests for Open/Recent and suppression of background actions while a popup is open.
