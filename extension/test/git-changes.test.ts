import { test } from "node:test";
import * as assert from "node:assert/strict";
import {
  branchLabel,
  changedFileCount,
  trackingCounts,
} from "../src/git-changes";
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

test("tracking requires an upstream and complete nonnegative counts", () => {
  assert.deepEqual(trackingCounts({ upstream: {}, ahead: 2, behind: 3 }), {
    ahead: 2,
    behind: 3,
  });
  assert.equal(trackingCounts({ ahead: 1, behind: 0 }), undefined);
  assert.equal(
    trackingCounts({ upstream: {}, ahead: -1, behind: 0 }),
    undefined,
  );
  assert.equal(
    changedFileCount([
      { untrackedChanges: [{ uri: { toString: () => "new" } }] },
    ]),
    1,
  );
});
