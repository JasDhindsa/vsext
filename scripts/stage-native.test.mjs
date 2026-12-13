import { test } from "node:test";
import assert from "node:assert/strict";
import { validateBinary } from "./stage-native.mjs";

function fixture() {
  const bytes = Buffer.alloc(128);
  bytes.write("MZ");
  bytes.writeUInt32LE(64, 60);
  bytes.write("PE", 64);
  bytes.writeUInt16LE(0x8664, 68);
  return bytes;
}

test("staging rejects profile paths in UTF-8 and UTF-16, including unaligned strings", () => {
  for (const path of [
    "C:/Users/example/build",
    "/Users/example/code",
    "/home/example/src",
  ]) {
    for (const encoding of ["utf8", "utf16le"]) {
      for (const offset of [0, 1]) {
        const bytes = Buffer.concat([
          fixture(),
          Buffer.alloc(offset),
          Buffer.from(path, encoding),
        ]);
        assert.throws(
          () => validateBinary(bytes, "win32-x64"),
          /local user path/,
        );
      }
    }
  }
});

test("staging accepts remapped paths and still checks native architecture", () => {
  const bytes = Buffer.concat([
    fixture(),
    Buffer.from("cargo/registry/src/example/lib.rs"),
  ]);
  validateBinary(bytes, "win32-x64");
  assert.throws(() => validateBinary(bytes, "win32-arm64"), /architecture/);
});
