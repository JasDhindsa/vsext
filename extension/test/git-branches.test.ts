import { test } from "node:test";
import * as assert from "node:assert/strict";
import { countLocalBranches } from "../src/git-branches";

test("branch badges count distinct local branches per repository", async () => {
  assert.equal(
    await countLocalBranches([
      {
        getBranches: async (query) => {
          assert.deepEqual(query, { remote: false });
          return [
            { name: "main" },
            { name: "feature/tools" },
            { name: "main" },
            {},
          ];
        },
      },
      { getBranches: async () => [{ name: "main" }] },
    ]),
    3,
  );
  assert.equal(await countLocalBranches([{ getBranches: async () => [] }]), 0);
  assert.equal(await countLocalBranches([]), undefined);
});

test("a failed branch query does not produce a misleading partial total", async () => {
  await assert.rejects(
    countLocalBranches([
      { getBranches: async () => [{ name: "main" }] },
      {
        getBranches: async () => {
          throw new Error("Git unavailable");
        },
      },
    ]),
    /Git unavailable/,
  );
});
