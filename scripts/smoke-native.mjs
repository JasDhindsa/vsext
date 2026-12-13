import { spawn, execFileSync } from "node:child_process";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { once } from "node:events";
import { connectLoopback } from "./smoke-connection.mjs";
import assert from "node:assert/strict";

const executable = path.resolve(
  process.argv[2] ??
    "target/x86_64-pc-windows-msvc/release/workspace-switcher.exe",
);
const dir = await mkdtemp(path.join(os.tmpdir(), "workspace-switcher-smoke-"));
let phase = "initial startup";
const diagnostics = new Map();
const launch = (runtime = dir) => {
  const child = spawn(executable, ["--runtime", runtime], {
    stdio: ["ignore", "ignore", "pipe"],
    windowsHide: true,
  });
  const info = { phase, stderr: "", error: null };
  diagnostics.set(child, info);
  child.once("error", (error) => {
    info.error = error;
  });
  child.stderr.setEncoding("utf8").on("data", (chunk) => {
    info.stderr = (info.stderr + chunk).slice(-8192);
  });
  return child;
};
let child = launch();
let unregistered;
const checkAlive = () => {
  const { error } = diagnostics.get(child);
  if (error) throw error;
  if (child.exitCode !== null || child.signalCode !== null)
    throw new Error(`Companion exited unexpectedly during ${phase}`);
};
const delay = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const waitFor = async (predicate, timeout = 10000, expectExit = false) => {
  const deadline = Date.now() + timeout;
  while (!(await predicate())) {
    if (!expectExit) checkAlive();
    if (Date.now() > deadline)
      throw new Error(`Smoke test timed out during ${phase}`);
    await delay(25);
  }
};
const sockets = [];
const inbox = new Map();
let endpoint;
const readEndpoint = async (oldToken) =>
  waitFor(async () => {
    try {
      endpoint = JSON.parse(
        await readFile(path.join(dir, "endpoint.json"), "utf8"),
      );
      return endpoint.token !== oldToken;
    } catch {
      return false;
    }
  });
const connect = async (token, ready = true) => {
  const socket = await connectLoopback(endpoint.port, checkAlive);
  sockets.push(socket);
  inbox.set(socket, []);
  socket.setEncoding("utf8");
  let buffer = "";
  socket.on("data", (chunk) => {
    buffer += chunk;
    let i;
    while ((i = buffer.indexOf("\n")) >= 0) {
      inbox.get(socket).push(JSON.parse(buffer.slice(0, i)));
      buffer = buffer.slice(i + 1);
    }
  });
  socket.on("error", () => {});
  socket.write(JSON.stringify({ type: "hello", version: 1, token }) + "\n");
  if (ready) {
    await waitFor(() => {
      if (socket.destroyed) throw new Error("Companion closed before ready");
      return inbox.get(socket).some((message) => message.type === "ready");
    });
    assert.match(endpoint.proof, /^[a-f0-9]{64}$/);
    assert.ok(endpoint.proof !== endpoint.token);
    assert.ok(
      inbox
        .get(socket)
        .some((m) => m.type === "ready" && m.proof === endpoint.proof),
    );
  }
  return socket;
};
let requestId = 0;
const list = async (socket) => {
  const id = ++requestId;
  socket.write(JSON.stringify({ type: "list", requestId: id }) + "\n");
  await waitFor(() =>
    inbox.get(socket).some((message) => message.requestId === id),
  );
  return inbox.get(socket).find((message) => message.requestId === id);
};
const uri = "file:///workspace-switcher-smoke-repo";
try {
  await readEndpoint();
  const duplicate = spawn(executable, ["--runtime", dir], {
    stdio: "ignore",
    windowsHide: true,
  });
  try {
    const [duplicateExit] = await once(duplicate, "exit", {
      signal: AbortSignal.timeout(10000),
    });
    assert.equal(duplicateExit, 0);
  } finally {
    if (
      duplicate.pid &&
      duplicate.exitCode === null &&
      duplicate.signalCode === null
    )
      duplicate.kill();
  }
  const rejected = await connect("0".repeat(64), false);
  await waitFor(() => rejected.destroyed);
  const owner = await connect(endpoint.token);
  phase = "workspace and PR checks";
  owner.write(
    JSON.stringify({
      type: "register",
      id: "smoke",
      name: "Smoke repository",
      detail: "/smoke/repo",
      branch: "main",
      pullRequests: true,
      pullRequestRoots: [uri],
      uri,
      focused: false,
      observedAt: 0,
    }) + "\n",
  );
  const observer = await connect(endpoint.token);
  assert.ok(
    !(await list(observer)).recent.some((repo) => repo.id === uri),
    "Open repos must not appear in Recent",
  );
  owner.destroy();
  await waitFor(async () =>
    (await list(observer)).recent.some((repo) => repo.id === uri),
  );
  const openUri = "file:///workspace-switcher-smoke-open";
  const register = (pullPanel, roots = [openUri, openUri]) =>
    observer.write(
      JSON.stringify({
        type: "register",
        id: "open",
        repositoryActions: true,
        pullPanel,
        reviewRequests: pullPanel,
        globalShortcut: pullPanel ? "" : "Ctrl+Alt+Shift+F10",
        tracking: { ahead: 2, behind: 3 },
        name: "Open workspace",
        detail: "Open workspace",
        branch: "main",
        focused: false,
        observedAt: 0,
        pullRequests: true,
        pullRequestHandoff: true,
        pullRequestRoots: roots,
      }) + "\n",
    );
  register(false);
  const combined = await list(observer);
  assert.equal(combined.repositoryActions, 1);
  assert.equal(combined.shortcut, "Ctrl+Alt+Shift+F10");
  assert.deepEqual(combined.pullRequests.roots, [openUri, uri]);
  assert.deepEqual(combined.pullRequests.openRoots, [openUri]);
  assert.equal(combined.pullRequests.provider, true);
  const report = (revision, count) =>
    observer.write(
      JSON.stringify({ type: "pullcount", revision, count }) + "\n",
    );
  report(combined.pullRequests.revision, 6);
  assert.equal((await list(observer)).assignedPullRequestCount, 6);
  report(combined.pullRequests.revision - 1, 24);
  assert.equal((await list(observer)).assignedPullRequestCount, 6);
  report(combined.pullRequests.revision, 0);
  assert.equal((await list(observer)).assignedPullRequestCount, 0);
  const beforeRefresh = inbox.get(observer).length;
  observer.write(
    JSON.stringify({ type: "select", kind: "refreshPullRequests", id: "" }) +
      "\n",
  );
  const refresh = await list(observer);
  assert.equal(refresh.pullRequests.refreshing, true);
  assert.equal(
    refresh.pullRequests.revision,
    combined.pullRequests.revision + 1,
  );
  assert.equal(refresh.assignedPullRequestCount, 0);
  const actions = inbox
    .get(observer)
    .slice(beforeRefresh)
    .map((item) => item.action);
  assert.ok(actions.includes("pullRequestScopeChanged"));
  assert.ok(!actions.includes("assignedPullRequests"));
  report(combined.pullRequests.revision, 99);
  assert.equal((await list(observer)).assignedPullRequestCount, 0);
  report(refresh.pullRequests.revision, 3);
  const refreshed = await list(observer);
  assert.equal(refreshed.assignedPullRequestCount, 3);
  assert.equal(refreshed.pullRequests.refreshing, false);
  observer.write(
    JSON.stringify({ type: "select", kind: "recent", id: uri }) + "\n",
  );
  await waitFor(() =>
    inbox
      .get(observer)
      .some(
        (message) => message.action === "openRecent" && message.uri === uri,
      ),
  );
  const showPulls = () =>
    observer.write(
      JSON.stringify({ type: "select", kind: "pullRequests", id: "" }) + "\n",
    );
  register(true);
  await waitFor(() =>
    inbox.get(observer).some((m) => m.action === "loadPullPanel"),
  );
  const load = inbox.get(observer).find((m) => m.action === "loadPullPanel");
  assert.ok(
    !inbox.get(observer).some((m) => m.action === "assignedPullRequests"),
  );
  const page = (id, done, rows) =>
    JSON.stringify({ type: "pullpage", requestId: id, rows, done }) + "\n";
  observer.write(page((load.requestId + 1) >>> 0, true, []));
  const sample = {
    repository: "team/example",
    number: 14,
    title: "Test the panel",
    assigned: true,
    reviewRequested: true,
    author: "fixture",
    updated: 100,
    status: ["Approved"],
  };
  observer.write(page(load.requestId, false, [sample]));
  assert.equal((await list(observer)).pullRequests.cachedCount, null);
  observer.write(page(load.requestId, true, []));
  const warm = await list(observer);
  assert.equal(warm.shortcut, null);
  assert.equal(warm.pullRequests.reviewsReady, true);
  assert.equal(warm.pullRequests.reviewCount, 1);
  assert.equal(warm.pullRequests.panel, null);
  assert.equal(warm.pullRequests.cachedCount, 1);
  assert.equal(warm.assignedPullRequestCount, 1);
  showPulls();
  const panel = await list(observer);
  assert.equal(panel.pullRequests.panel.count, 1);
  assert.equal(panel.pullRequests.panel.loading, false);
  assert.equal(panel.assignedPullRequestCount, 1);
  const loads = () =>
    inbox.get(observer).filter((m) => m.action === "loadPullPanel");
  showPulls();
  assert.equal((await list(observer)).pullRequests.panel.loading, false);
  assert.equal(loads().length, 1);
  observer.write(
    JSON.stringify({ type: "select", kind: "refreshPullRequests", id: "" }) +
      "\n",
  );
  const during = await list(observer);
  assert.equal(during.pullRequests.panel.loading, true);
  assert.equal(during.pullRequests.panel.count, 1);
  assert.equal(loads().length, 2);
  const stale = loads().at(-1).requestId;
  observer.write(JSON.stringify({ type: "pullsessionchanged" }) + "\n");
  observer.write(page(stale, true, [sample]));
  const cleared = await list(observer);
  assert.equal(cleared.pullRequests.panel.count, 0);
  assert.equal(cleared.pullRequests.cachedCount, null);
  assert.equal(cleared.assignedPullRequestCount, null);
  observer.write(page(loads().at(-1).requestId, true, [sample]));
  assert.equal((await list(observer)).pullRequests.cachedCount, 1);
  register(true, [openUri, "file:///workspace-switcher-another"]);
  assert.equal((await list(observer)).pullRequests.cachedCount, null);
  register(true);
  await list(observer);
  observer.write(page(loads().at(-1).requestId, true, []));
  showPulls();
  const empty = await list(observer);
  assert.equal(empty.pullRequests.cachedCount, 0);
  assert.equal(empty.pullRequests.panel.loading, false);
  assert.equal(empty.assignedPullRequestCount, 0);
  const reviewMessage = (id, target) =>
    JSON.stringify({
      type: "pullreview",
      review: {
        id,
        uri: target,
        roots: [target],
        repository: "team/example",
        number: 14,
      },
    }) + "\n";
  observer.write(reviewMessage("already-open", openUri));
  await waitFor(() =>
    inbox
      .get(observer)
      .some(
        (m) =>
          m.action === "confirmPullReview" && m.review.id === "already-open",
      ),
  );
  assert.ok(!inbox.get(observer).some((m) => m.reviewId === "already-open"));

  observer.write(reviewMessage("needs-window", uri));
  await waitFor(() =>
    inbox
      .get(observer)
      .some(
        (m) =>
          m.action === "openPullReviewWindow" &&
          m.uri === uri &&
          m.reviewId === "needs-window",
      ),
  );
  assert.ok(!inbox.get(observer).some((m) => m.review?.id === "needs-window"));
  const destination = await connect(endpoint.token);
  const reportDestination = (trusted) =>
    destination.write(
      JSON.stringify({
        type: "register",
        id: "destination",
        name: "Target repository",
        detail: "/target",
        branch: "main",
        uri,
        pullRequestHandoff: true,
        pullRequests: trusted,
        pullRequestRoots: trusted ? [uri] : [],
        focused: false,
        observedAt: 0,
      }) + "\n",
    );
  reportDestination(false);
  await list(destination);
  assert.ok(
    !inbox.get(destination).some((m) => m.action === "confirmPullReview"),
  );
  reportDestination(true);
  await waitFor(() =>
    inbox
      .get(destination)
      .some(
        (m) =>
          m.action === "confirmPullReview" && m.review.id === "needs-window",
      ),
  );
  reportDestination(true);
  await list(destination);
  assert.equal(
    inbox.get(destination).filter((m) => m.action === "confirmPullReview")
      .length,
    1,
  );
  destination.destroy();
  const oldToken = endpoint.token;
  phase = "restart shutdown";
  observer.write('{"type":"restart"}\n');
  await waitFor(() => child.exitCode !== null, 10000, true);
  assert.equal(child.exitCode, 0);
  phase = "restart startup";
  child = launch();
  await readEndpoint(oldToken);
  const restored = await connect(endpoint.token);
  assert.ok(
    (await list(restored)).recent.some((repo) => repo.id === uri),
    "History must survive restart",
  );
  restored.write('{"type":"clearhistory"}\n');
  await waitFor(async () => (await list(restored)).recent.length === 0);
  assert.deepEqual(
    JSON.parse(await readFile(path.join(dir, "recent.json"), "utf8")),
    [],
  );
  if (process.argv.includes("--idle")) {
    phase = "idle checks";
    if (process.platform === "win32") {
      // A hidden window can leave the event loop polling without rendering
      // any more frames. Check process CPU as well as frame count.
      let hidden = await list(restored);
      assert.equal(hidden.visible, false);
      // Exercise the first paint and a subsequent wake from hidden logic.
      for (let attempt = 0; attempt < 2; attempt++) {
        restored.write(JSON.stringify({ type: "show", search: true }) + "\n");
        await waitFor(async () => {
          const shown = await list(restored);
          return shown.visible && shown.frame > hidden.frame;
        });
        restored.write(
          JSON.stringify({ type: "select", kind: "recent", id: "" }) + "\n",
        );
        hidden = await list(restored);
        assert.equal(hidden.visible, false);
        await delay(500);
      }
      const cpuMs = Number(
        execFileSync(
          path.join(
            process.env.SystemRoot,
            "System32",
            "WindowsPowerShell",
            "v1.0",
            "powershell.exe",
          ),
          [
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            `$p=Get-Process -Id ${child.pid} -ErrorAction Stop; $before=$p.TotalProcessorTime; Start-Sleep -Seconds 4; $p.Refresh(); [int]($p.TotalProcessorTime-$before).TotalMilliseconds`,
          ],
          { windowsHide: true, encoding: "utf8", timeout: 15000 },
        ).trim(),
      );
      const after = await list(restored);
      assert.ok(
        after.frame - hidden.frame < 40,
        "The hidden panel is repainting continuously",
      );
      assert.ok(
        cpuMs < 800,
        `Idle companion consumed ${cpuMs} ms of CPU in four seconds`,
      );
      console.log(
        `Hidden companion CPU time after dismissal: ${cpuMs} ms over four seconds.`,
      );
    }
    restored.write(
      JSON.stringify({
        type: "register",
        id: "idle-check",
        name: "Empty Window",
        detail: "",
        branch: "",
        focused: false,
        observedAt: 0,
      }) + "\n",
    );
    await list(restored);
    // A companion may start just as the editor exits, before registration.
    const emptyDir = await mkdtemp(path.join(dir, "empty-"));
    const disconnected = performance.now();
    restored.end();
    phase = "idle shutdown";
    unregistered = launch(emptyDir);
    let firstExit;
    const recordExit = () => (firstExit ??= performance.now());
    unregistered.once("exit", recordExit);
    child.once("exit", recordExit);
    await waitFor(
      () => child.exitCode !== null && unregistered.exitCode !== null,
      55000,
      true,
    );
    assert.equal(unregistered.exitCode, 0);
    const elapsed = Math.round(firstExit - disconnected);
    assert.ok(
      elapsed >= 44000,
      `Expected a 45-second idle grace period, got ${elapsed} ms (exit ${child.exitCode}).`,
    );
  } else {
    restored.write('{"type":"restart"}\n');
    phase = "final shutdown";
    await waitFor(() => child.exitCode !== null, 10000, true);
  }
  assert.equal(child.exitCode, 0);
  console.log(
    "Native smoke passed: single instance, authentication, Open/Recent separation, shared PR count, PR window handoff, reopen dispatch, persisted history, clear history, shutdown.",
  );
} catch (error) {
  console.error(`Native smoke failed during ${phase}`);
  for (const [proc, info] of diagnostics) {
    const status = `pid=${proc.pid ?? "none"} exit=${proc.exitCode ?? "none"} signal=${proc.signalCode ?? "none"}`;
    const stderr = info.stderr.trim() || "(empty)";
    console.error(
      `Companion launched during ${info.phase}: ${status}\nstderr: ${stderr}`,
    );
    if (
      process.env.GITHUB_ACTIONS === "true" &&
      (proc === child || proc === unregistered)
    ) {
      const summary = `${phase}: ${status}, stderr: ${stderr.slice(-1024)}`
        .replaceAll("%", "%25")
        .replaceAll("\r", "%0D")
        .replaceAll("\n", "%0A");
      console.error(`::error title=Native smoke test::${summary}`);
    }
  }
  throw error;
} finally {
  for (const socket of sockets) socket.destroy();
  for (const process of [child, unregistered]) {
    if (
      process?.pid &&
      process.exitCode === null &&
      process.signalCode === null
    ) {
      process.kill();
      await new Promise((resolve) => process.once("exit", resolve));
    }
  }
  await rm(dir, { recursive: true, force: true });
}
