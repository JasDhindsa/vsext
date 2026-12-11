import { test } from "node:test";
import * as assert from "node:assert/strict";
import {
  assignedPullRequests,
  assignedPullRequestsAcrossRepositories,
  githubLogin,
  pullRequestDetails,
} from "../src/github-pull-requests";

test("assigned PR count excludes issues and deduplicates entries across GitHub pages", async (t) => {
  const pr = {
    number: 8,
    title: "Update the homepage",
    updated_at: "2026-12-10T00:00:00Z",
    user: { login: "author" },
    pull_request: {},
  };
  t.mock.method(globalThis, "fetch", async (input: URL) => {
    if (input.pathname === "/user") return Response.json({ login: "reviewer" });
    if (input.pathname === "/repos/team/site/pulls/8") {
      return Response.json({
        state: "open",
        head: { ref: "homepage", sha: "a".repeat(40) },
      });
    }
    assert.equal(input.origin, "https://api.github.com");
    assert.equal(input.pathname, "/repos/team/site/issues");
    assert.equal(input.searchParams.get("assignee"), "reviewer");
    assert.equal(input.searchParams.get("state"), "open");
    if (input.searchParams.get("page") === "1") {
      return Response.json([{ number: 4, title: "Regular issue" }, pr], {
        headers: {
          Link: '<https://api.github.com/repos/team/site/issues?page=2>; rel="next"',
        },
      });
    }
    assert.equal(input.searchParams.get("page"), "2");
    return Response.json([pr, { ...pr, number: 9 }]);
  });
  const login = await githubLogin("test-token");
  const result = await assignedPullRequests("team/site", "test-token", login);
  assert.deepEqual(
    result.map(({ number }) => number),
    [8, 9],
  );
  assert.equal(result[0]?.user?.login, "author");
  assert.equal(
    (await pullRequestDetails("team/site", 8, "test-token")).head.ref,
    "homepage",
  );
});

test("the shared PR list includes distinct repositories, preserving same-numbered PRs", async (t) => {
  const paths: string[] = [];
  t.mock.method(globalThis, "fetch", async (input: URL) => {
    paths.push(input.pathname);
    if (input.pathname.includes("hidden"))
      return new Response(null, { status: 404 });
    return Response.json([
      {
        number: 8,
        title: "Update docs",
        updated_at: input.pathname.includes("recent")
          ? "2026-12-10T00:00:00Z"
          : "2026-12-09T00:00:00Z",
        pull_request: {},
      },
    ]);
  });
  const { pulls, unavailable } = await assignedPullRequestsAcrossRepositories(
    ["team/open", "TEAM/OPEN", "team/recent", "team/hidden"],
    "test-token",
    "reviewer",
  );
  assert.deepEqual(paths.sort(), [
    "/repos/team/hidden/issues",
    "/repos/team/open/issues",
    "/repos/team/recent/issues",
  ]);
  assert.deepEqual(
    pulls.map(({ repository, number }) => [repository, number]),
    [
      ["team/recent", 8],
      ["team/open", 8],
    ],
  );
  assert.deepEqual(unavailable, ["team/hidden"]);
});
