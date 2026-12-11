import { test } from "node:test";
import * as assert from "node:assert/strict";
import {
  parseEndpoint,
  workspaceLabel,
  truncateUtf8,
  COMPANION_VERSION,
  companionNeedsUpgrade,
} from "../src/protocol";
test("older clients do not downgrade a newer compatible companion", () => {
  assert.equal(companionNeedsUpgrade(undefined), true);
  assert.equal(companionNeedsUpgrade("0.3.1"), true);
  assert.equal(companionNeedsUpgrade(COMPANION_VERSION), false);
  assert.equal(companionNeedsUpgrade("0.3.23"), false);
});
test("companion version tracks the packaged extension version", () => {
  assert.equal(COMPANION_VERSION, require("../../package.json").version);
});

test("accepts only versioned loopback endpoints with a full random token", () => {
  assert.equal(
    parseEndpoint(
      JSON.stringify({ version: 1, port: 1234, token: "a".repeat(64) }),
    ).port,
    1234,
  );
  for (const value of [
    null,
    {},
    { version: 2, port: 1, token: "a".repeat(64) },
    { version: 1, port: 0, token: "a".repeat(64) },
    { version: 1, port: 65536, token: "a".repeat(64) },
    { version: 1, port: 1, token: "short" },
  ]) {
    assert.throws(() => parseEndpoint(JSON.stringify(value)));
  }
});
test("handles empty and multi-root windows", () => {
  assert.equal(workspaceLabel(undefined, []), "Empty Window");
  assert.equal(
    workspaceLabel(undefined, [{ name: "a" }, { name: "b" }]),
    "a, b",
  );
  assert.equal(
    workspaceLabel("Named workspace", [{ name: "a" }]),
    "Named workspace",
  );
});
test("metadata byte budgets preserve Unicode code points", () => {
  assert.equal(truncateUtf8("a\n\tb", 100), "ab");
  assert.equal(truncateUtf8("a🌱b", 5), "a🌱");
  assert.equal(truncateUtf8("🌱".repeat(500), 1024).length, 512);
});
