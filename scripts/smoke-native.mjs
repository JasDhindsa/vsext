import { spawn } from "node:child_process";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import net from "node:net";
import assert from "node:assert/strict";

const executable = path.resolve(
  process.argv[2] ??
    "target/x86_64-pc-windows-msvc/release/workspace-switcher.exe",
);
const dir = await mkdtemp(path.join(os.tmpdir(), "workspace-switcher-smoke-"));
let stderr = "";
const launch = () => {
  const child = spawn(executable, ["--runtime", dir], {
    stdio: ["ignore", "pipe", "pipe"],
    windowsHide: true,
  });
  child.stderr.on("data", (chunk) => {
    stderr += chunk;
  });
  return child;
};
let child = launch();
const delay = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const waitFor = async (predicate, timeout = 10000) => {
  const deadline = Date.now() + timeout;
  while (!(await predicate())) {
    if (Date.now() > deadline)
      throw new Error(`Smoke test timed out: ${stderr}`);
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
  const socket = net.createConnection({
    host: "127.0.0.1",
    port: endpoint.port,
  });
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
  await new Promise((resolve, reject) => {
    socket.once("connect", resolve);
    socket.once("error", reject);
  });
  socket.write(JSON.stringify({ type: "hello", version: 1, token }) + "\n");
  if (ready)
    await waitFor(() =>
      inbox.get(socket).some((message) => message.type === "ready"),
    );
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
  assert.equal(
    await new Promise((resolve) => duplicate.once("exit", resolve)),
    0,
  );
  const rejected = await connect("0".repeat(64), false);
  await waitFor(() => rejected.destroyed);
  const owner = await connect(endpoint.token);
  owner.write(
    JSON.stringify({
      type: "register",
      id: "smoke",
      name: "Smoke repository",
      detail: "/smoke/repo",
      branch: "main",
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
  observer.write(
    JSON.stringify({
      type: "register",
      id: "open",
      name: "Open workspace",
      detail: "Open workspace",
      branch: "main",
      focused: false,
      observedAt: 0,
      pullRequests: true,
      pullRequestHandoff: true,
      pullRequestRoots: [openUri, openUri],
    }) + "\n",
  );
  const combined = await list(observer);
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
  observer.write('{"type":"restart"}\n');
  await waitFor(() => child.exitCode !== null);
  assert.equal(child.exitCode, 0);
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
    const disconnected = performance.now();
    restored.end();
    await waitFor(() => child.exitCode !== null, 55000);
    const elapsed = Math.round(performance.now() - disconnected);
    assert.ok(
      elapsed >= 44000,
      `Expected a 45-second idle grace period, got ${elapsed} ms (exit ${child.exitCode}). ${stderr}`,
    );
  } else {
    restored.write('{"type":"restart"}\n');
    await waitFor(() => child.exitCode !== null);
  }
  assert.equal(child.exitCode, 0);
  console.log(
    "Native smoke passed: single instance, authentication, Open/Recent separation, shared PR count, PR window handoff, reopen dispatch, persisted history, clear history, shutdown.",
  );
} finally {
  for (const socket of sockets) socket.destroy();
  if (child.exitCode === null) {
    child.kill();
    await new Promise((resolve) => child.once("exit", resolve));
  }
  await rm(dir, { recursive: true, force: true });
}
