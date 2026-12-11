import { test } from "node:test";
import * as assert from "node:assert/strict";
import { branchLabel, changedFileCount } from "../src/git-changes";
test("detached HEAD shows its commit rather than an empty branch", () => {
  assert.equal(branchLabel({ name: "main", commit: "abcdef12345" }), "main");
  assert.equal(branchLabel({ commit: "abcdef12345" }), "abcdef1 (detached)");
  assert.equal(branchLabel(undefined), "");
});
test("change badges count files once across staged, unstaged and merge lists", () => {
  const change = (path: string) => ({ uri: { toString: () => path } });
  assert.equal(
    changedFileCount([
      {
        indexChanges: [change("a"), change("b")],
        workingTreeChanges: [change("a"), change("c")],
        mergeChanges: [change("c")],
      },
      { workingTreeChanges: [change("d")] },
    ]),
    4,
  );
  assert.equal(changedFileCount([{}]), 0);
});
