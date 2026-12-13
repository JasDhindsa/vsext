import { test } from "node:test";
import * as assert from "node:assert/strict";
import {
  assignedPullRequests,
  assignedPullRequestsAcrossRepositories,
  githubLogin,
  pullInbox,
  canReview,
  pullRequestDetails,
  githubUrl,
  branchPulls,
  pullStatusLabels,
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

test("PR status batches distinguish repositories, preserve partial data and degrade safely", async (t) => {
  const pulls = ["a/site", "b/site", "c/site", "d/site"].map((repository) => ({
    repository,
    number: 3,
  }));
  const stub = t.mock.method(
    globalThis,
    "fetch",
    async (url: URL, options: RequestInit) => {
      assert.equal(url.href, "https://api.github.com/graphql");
      assert.equal(options.method, "POST");
      const { query } = JSON.parse(String(options.body));
      assert.match(query, /p1: repository\(owner:"b"/);
      return Response.json({
        data: {
          p0: {
            pullRequest: {
              reviewDecision: "APPROVED",
              commits: {
                nodes: [
                  { commit: { statusCheckRollup: { state: "SUCCESS" } } },
                ],
              },
            },
          },
          p1: {
            pullRequest: {
              mergeable: "CONFLICTING",
              commits: {
                nodes: [
                  { commit: { statusCheckRollup: { state: "FAILURE" } } },
                ],
              },
            },
          },
          p2: {
            pullRequest: {
              reviewDecision: "CHANGES_REQUESTED",
              commits: { nodes: [] },
            },
          },
          p3: null,
        },
      });
    },
  );
  const labels = await pullStatusLabels(pulls, "fake");
  assert.match(labels.get("a/site#3")!.tooltip, /Checks.*Approved/);
  assert.match(labels.get("b/site#3")!.tooltip, /Failed.*Conflict/);
  assert.match(labels.get("c/site#3")!.tooltip, /Changes requested/);
  assert.equal(labels.has("d/site#3"), false);
  stub.mock.mockImplementation(async () => new Response(null, { status: 403 }));
  assert.equal((await pullStatusLabels(pulls, "fake")).size, 0);
});

test("GitHub links are restricted to the origin and preserve branch slashes and reserved characters", async (t) => {
  assert.equal(githubUrl("team/site"), "https://github.com/team/site");
  assert.equal(
    githubUrl("team/site", "feature/ui#2%"),
    "https://github.com/team/site/tree/feature/ui%232%25",
  );
  assert.equal(
    githubUrl("team/site", undefined, 3),
    "https://github.com/team/site/pull/3",
  );
  assert.throws(() => githubUrl("evil.example/site/.."));
  assert.throws(() => githubUrl("team/site", "../other"));
  assert.throws(() => githubUrl("team/site", undefined, -1));
  t.mock.method(globalThis, "fetch", async (url: URL) => {
    assert.equal(url.searchParams.get("head"), "team:feature/ui#2%");
    assert.equal(url.searchParams.get("state"), "open");
    return Response.json([
      { number: 10, head: { ref: "feature/ui#2%" } },
      { number: 12, head: { ref: "other" } },
    ]);
  });
  assert.deepEqual(
    (await branchPulls("team/site", "feature/ui#2%", "fake")).map(
      (p) => p.number,
    ),
    [10],
  );
});

test("review requests are scoped, paginated and counted once even for assigned PRs", async (t) => {
  const sample = (repo: string, number: number) => ({
    repository_url: "https://api.github.com/repos/" + repo,
    number,
    title: "PR",
    updated_at: "2026-12-10T00:00:00Z",
    pull_request: {},
    user: null,
  });
  t.mock.method(globalThis, "fetch", async (url: URL) => {
    if (url.pathname === "/repos/team/a/issues")
      return Response.json([sample("team/a", 42)]);
    if (url.pathname === "/repos/team/b/issues")
      return Response.json([sample("team/b", 7)]);
    assert.equal(url.pathname, "/search/issues");
    assert.equal(
      url.searchParams.get("q"),
      "is:pr is:open user-review-requested:@me",
    );
    const first = url.searchParams.get("page") === "1";
    return Response.json(
      {
        items: first
          ? [sample("TEAM/A", 42), sample("other/outside", 3)]
          : [sample("team/b", 42), sample("team/b", 42)],
        incomplete_results: false,
        total_count: 4,
      },
      first ? { headers: { link: '<next>; rel="next"' } } : {},
    );
  });
  const result = await pullInbox(["team/a", "team/b"], "token", "tester");
  assert.equal(result.reviewsIncomplete, false);
  assert.deepEqual(
    result.pulls.map((p) => [
      p.repository,
      p.number,
      p.assigned,
      p.reviewRequested,
    ]),
    [
      ["team/a", 42, true, true],
      ["team/b", 42, false, true],
      ["team/b", 7, true, false],
    ],
  );
});
test("an unavailable review search preserves assignments", async (t) => {
  t.mock.method(globalThis, "fetch", async (url: URL) =>
    url.pathname === "/search/issues"
      ? new Response(null, { status: 403 })
      : Response.json([
          { number: 1, updated_at: "2026-12-10", pull_request: {} },
        ]),
  );
  const result = await pullInbox(["team/a"], "token", "tester");
  assert.equal(result.reviewsIncomplete, true);
  assert.equal(result.pulls.length, 1);
});
test("checkout requires an open assignment or a current direct review request", () => {
  const pr = {
    state: "open",
    title: "Fix",
    head: { ref: "topic", sha: "a" },
    base: { ref: "main" },
    draft: false,
    changed_files: 1,
    assignees: [],
    requested_reviewers: [{ login: "me" }],
  };
  assert.ok(canReview(pr, "ME"));
  assert.ok(canReview({ ...pr, assignees: [{ login: "other" }] }, "other"));
  assert.equal(canReview({ ...pr, state: "closed" }, "me"), false);
  assert.equal(canReview({ ...pr, requested_reviewers: [] }, "me"), false);
  assert.equal(canReview(pr, "someone"), false);
});
