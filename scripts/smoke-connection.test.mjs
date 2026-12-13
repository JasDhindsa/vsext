import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import net from "node:net";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { connectLoopback } from "./smoke-connection.mjs";

function simulate(t, ...outcomes) {
  const sockets = [];
  t.mock.method(net, "createConnection", ({ host }) => {
    assert.equal(host, "127.0.0.1");
    const socket = new net.Socket();
    sockets.push(socket);
    const outcome = outcomes.shift();
    queueMicrotask(() => {
      if (!outcome) socket.emit("connect");
      else
        socket.emit(
          "error",
          Object.assign(new Error(outcome), { code: outcome }),
        );
    });
    return socket;
  });
  t.after(() => sockets.forEach((socket) => socket.destroy()));
  return sockets;
}

test("refused connections are discarded before retrying", async (t) => {
  const sockets = simulate(t, "ECONNREFUSED", "ECONNREFUSED");
  const socket = await connectLoopback(1234, () => {});
  assert.equal(socket, sockets[2]);
  assert.deepEqual(
    sockets.map((s) => s.destroyed),
    [true, true, false],
  );
});

test("unrelated connection errors fail immediately", async (t) => {
  const sockets = simulate(t, "EACCES");
  await assert.rejects(
    connectLoopback(1234, () => {}),
    { code: "EACCES" },
  );
  assert.equal(sockets.length, 1);
  assert.ok(sockets[0].destroyed);
});

test("the deadline includes retries and retains the last refusal", async (t) => {
  const sockets = simulate(t, "ECONNREFUSED", "ECONNREFUSED");
  await assert.rejects(
    connectLoopback(1234, () => {}, 50),
    (error) => {
      assert.match(error.message, /Timed out connecting to 127.0.0.1:1234/);
      assert.equal(error.cause.code, "ECONNREFUSED");
      return true;
    },
  );
  assert.ok(sockets.every((s) => s.destroyed));
});

test("a companion that exits during startup reports its status and stderr", () => {
  // Node rejects the companion's --runtime flag and exits without writing an endpoint.
  const script = fileURLToPath(new URL("./smoke-native.mjs", import.meta.url));
  const result = spawnSync(process.execPath, [script, process.execPath], {
    timeout: 8000,
    encoding: "utf8",
    windowsHide: true,
    env: { ...process.env, GITHUB_ACTIONS: "false" },
  });
  assert.ifError(result.error);
  assert.equal(result.status, 1);
  assert.match(result.stderr, /initial startup: pid=\d+ exit=\d+/);
  assert.match(result.stderr, /stderr: .*--runtime/);
});
