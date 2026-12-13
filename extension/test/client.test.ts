import { test } from "node:test";
import * as assert from "node:assert/strict";
import * as net from "node:net";
import * as fs from "node:fs/promises";
import * as os from "node:os";
import * as path from "node:path";
import { CompanionClient } from "../src/client";
import { COMPANION_VERSION } from "../src/protocol";

test("upgrades a legacy companion, requests repositories and reconnects over real sockets", async () => {
  const dir = await fs.mkdtemp(path.join(os.tmpdir(), "switcher-test-"));
  const token = "b".repeat(64);
  const proof = "c".repeat(64);
  const sockets = new Set<net.Socket>();
  const messages: Record<string, unknown>[] = [];
  let logins = 0;
  const server = net.createServer((socket) => {
    sockets.add(socket);
    socket.on("close", () => sockets.delete(socket));
    let buffer = "";
    socket.on("data", (chunk) => {
      buffer += chunk.toString();
      let i;
      while ((i = buffer.indexOf("\n")) >= 0) {
        const message = JSON.parse(buffer.slice(0, i)) as Record<
          string,
          unknown
        >;
        buffer = buffer.slice(i + 1);
        messages.push(message);
        if (message.type === "hello") {
          assert.equal(message.token, token);
          socket.write(
            ++logins === 1
              ? JSON.stringify({ type: "ready", proof }) + "\n"
              : JSON.stringify({
                  type: "ready",
                  proof: logins === 2 ? token : proof,
                  features: logins === 2 ? [] : ["repositories", "popover"],
                  version: COMPANION_VERSION,
                }) + "\n",
          );
        }
        if (message.type === "register")
          assert.ok(
            logins >= 3,
            "No metadata before the server proves its identity",
          );
        if (message.type === "restart") {
          assert.equal(logins, 1, "Restart requires a verified companion");
          socket.end();
        }
        if (message.type === "list")
          socket.write(
            JSON.stringify({
              type: "catalogue",
              requestId: message.requestId,
              open: [],
              recent: [
                {
                  id: "file:///repo",
                  name: "repo",
                  detail: "/repo",
                  branch: "main",
                  active: false,
                },
              ],
            }) + "\n",
          );
      }
    });
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const port = (server.address() as net.AddressInfo).port;
  await fs.writeFile(
    path.join(dir, "endpoint.json"),
    JSON.stringify({ version: 1, port, token, proof }),
  );
  const client = new CompanionClient(
    dir,
    path.join(dir, "no-binary"),
    () => {},
    () => {},
  );
  const until = async (predicate: () => boolean) => {
    const deadline = Date.now() + 5000;
    while (!predicate()) {
      if (Date.now() > deadline) throw new Error("Timed out waiting for IPC");
      await new Promise((resolve) => setTimeout(resolve, 20));
    }
  };
  try {
    client.update({
      id: "window-1",
      name: "repo",
      detail: "/repo",
      branch: "main",
      focused: true,
      observedAt: Date.now(),
    });
    client.start();
    await until(() => messages.some((m) => m.type === "register"));
    assert.ok(
      messages.some((m) => m.type === "restart") &&
        messages.findIndex((m) => m.type === "restart") <
          messages.findIndex((m) => m.type === "register"),
      "New registration fields must not be sent to the old server",
    );
    assert.equal(
      messages.find((m) => m.type === "register")?.focused,
      false,
      "Reconnect snapshot cannot act as a fresh focus event",
    );
    client.update({
      id: "window-1",
      name: "repo",
      detail: "/repo",
      branch: "feature",
      focused: true,
      observedAt: Date.now(),
    });
    await until(() => messages.some((m) => m.branch === "feature"));
    const catalogue = await client.list();
    assert.equal(catalogue.recent[0]?.name, "repo");
    client.pullSessionChanged();
    client.publishPanel(73, {
      pendingChecks: true,
      rows: Array.from({ length: 19 }, (_, i) => ({
        number: i + 1,
        repository: "test/repo",
        title: '"'.repeat(1024),
        author: "me",
        updated: 1,
        status: ["Approved"],
      })),
    });
    await until(() =>
      messages.some((m) => m.type === "pullpage" && m.done === true),
    );
    const pages = messages.filter((m) => m.type === "pullpage");
    assert.ok(messages.some((m) => m.type === "pullsessionchanged"));
    assert.equal(pages.at(-1)?.pendingChecks, true);
    assert.equal(pages.flatMap((m) => m.rows as unknown[]).length, 19);
    assert.ok(
      pages.every(
        (page) =>
          page.requestId === 73 &&
          Buffer.byteLength(JSON.stringify(page) + "\n") <= 32768,
      ),
    );
    client.select("recent", catalogue.recent[0]!.id);
    await until(() =>
      messages.some((m) => m.type === "select" && m.id === "file:///repo"),
    );
    for (const socket of sockets) socket.destroy();
    await until(() => messages.filter((m) => m.type === "hello").length === 4);
    await until(
      () => messages.filter((m) => m.type === "register").length >= 3,
    );
    client.dispose();
  } finally {
    client.dispose();
    for (const socket of sockets) socket.destroy();
    await new Promise<void>((resolve) => server.close(() => resolve()));
    await fs.rm(dir, { recursive: true, force: true });
  }
});
