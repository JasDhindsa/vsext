interface GitHubIssue {
  number: number;
  title: string;
  updated_at: string;
  user: { login: string } | null;
  pull_request?: object;
}

export interface PullRequestDetails {
  title: string;
  state: string;
  assignees: { login: string }[];
  requested_reviewers?: { login: string }[];
  draft: boolean;
  head: { ref: string; sha: string; repo?: { full_name: string } | null };
  base: { ref: string };
  changed_files: number;
}

function repositoryEndpoint(repository: string, endpoint: string): URL {
  const parts = repository.split("/");
  if (
    parts.length !== 2 ||
    parts.some(
      (part) => !/^[\w.-]+$/.test(part) || part === "." || part === "..",
    )
  ) {
    throw new Error("Git did not return a valid GitHub repository.");
  }
  return new URL(
    `https://api.github.com/repos/${parts.map(encodeURIComponent).join("/")}/${endpoint}`,
  );
}

async function gitHub<T>(
  url: URL,
  token: string,
): Promise<{ data: T; response: Response }> {
  const response = await fetch(url, {
    headers: {
      Authorization: `Bearer ${token}`,
      Accept: "application/vnd.github+json",
      "User-Agent": "VS-Code-Workspace-Switcher",
    },
    redirect: "error",
    signal: AbortSignal.timeout(12_000),
  });
  if (!response.ok) {
    throw new Error(
      response.status === 404
        ? "GitHub could not find the repository or pull request. Check that your account has access."
        : `Could not load pull requests from GitHub (HTTP ${response.status}).`,
    );
  }
  return { data: (await response.json()) as T, response };
}

export async function githubLogin(token: string): Promise<string> {
  const { data } = await gitHub<{ login: string }>(
    new URL("https://api.github.com/user"),
    token,
  );
  return data.login;
}

export async function assignedPullRequests(
  repository: string,
  token: string,
  login: string,
): Promise<GitHubIssue[]> {
  const endpoint = repositoryEndpoint(repository, "issues");
  endpoint.search = new URLSearchParams({
    state: "open",
    assignee: login,
    per_page: "100",
    sort: "updated",
    direction: "desc",
  }).toString();
  const pulls = new Map<number, GitHubIssue>();
  for (let page = 1; ; page++) {
    endpoint.searchParams.set("page", String(page));
    const { data, response } = await gitHub<GitHubIssue[]>(endpoint, token);
    for (const issue of data) {
      if (
        issue.pull_request &&
        Number.isSafeInteger(issue.number) &&
        issue.number > 0
      ) {
        pulls.set(issue.number, issue);
      }
    }
    if (!response.headers.get("link")?.includes('rel="next"'))
      return [...pulls.values()];
  }
}

export async function assignedPullRequestsAcrossRepositories(
  repositories: readonly string[],
  token: string,
  login: string,
) {
  const unique = [...new Set(repositories.map((repo) => repo.toLowerCase()))];
  const pulls: (GitHubIssue & { repository: string })[] = [];
  const unavailable: string[] = [];
  for (let index = 0; index < unique.length; index += 8) {
    await Promise.all(
      unique.slice(index, index + 8).map(async (repository) => {
        try {
          const items = await assignedPullRequests(repository, token, login);
          pulls.push(...items.map((item) => ({ ...item, repository })));
        } catch {
          unavailable.push(repository);
        }
      }),
    );
  }
  pulls.sort(
    (left, right) =>
      right.updated_at.localeCompare(left.updated_at) ||
      left.repository.localeCompare(right.repository) ||
      right.number - left.number,
  );
  return { pulls, unavailable };
}

type InboxPull = GitHubIssue & {
  repository: string;
  assigned: boolean;
  reviewRequested: boolean;
};

// One paginated search across the account avoids a search quota hit per clone.
// Only rows belonging to a known local GitHub origin can enter the switcher.
async function directReviews(repositories: Set<string>, token: string) {
  const endpoint = new URL("https://api.github.com/search/issues");
  endpoint.searchParams.set("q", "is:pr is:open user-review-requested:@me");
  endpoint.searchParams.set("per_page", "100");
  const reviews: InboxPull[] = [];
  let incomplete = false;
  try {
    for (let page = 1; page <= 10; page++) {
      endpoint.searchParams.set("page", String(page));
      const { data, response } = await gitHub<{
        items: (GitHubIssue & { repository_url: string })[];
        incomplete_results: boolean;
        total_count: number;
      }>(endpoint, token);
      incomplete ||= data.incomplete_results || data.total_count > 1000;
      for (const item of data.items) {
        const repository =
          /^https:\/\/api\.github\.com\/repos\/([^/]+\/[^/]+)$/i
            .exec(item.repository_url)?.[1]
            ?.toLowerCase();
        if (
          !repository ||
          !repositories.has(repository) ||
          !item.pull_request ||
          !Number.isSafeInteger(item.number) ||
          item.number < 1
        )
          continue;
        reviews.push({
          ...item,
          repository,
          assigned: false,
          reviewRequested: true,
        });
      }
      if (!response.headers.get("link")?.includes('rel="next"')) break;
    }
  } catch {
    incomplete = true;
  }
  return { reviews, incomplete };
}

export async function pullInbox(
  repositories: string[],
  token: string,
  login: string,
) {
  const [assigned, requested] = await Promise.all([
    assignedPullRequestsAcrossRepositories(repositories, token, login),
    directReviews(new Set(repositories.map((r) => r.toLowerCase())), token),
  ]);
  const byKey = new Map<string, InboxPull>();
  const key = (p: { repository: string; number: number }) =>
    p.repository + "#" + p.number;
  for (const p of assigned.pulls)
    byKey.set(key(p), { ...p, assigned: true, reviewRequested: false });
  for (const p of requested.reviews) {
    const previous = byKey.get(key(p));
    if (previous) previous.reviewRequested = true;
    else byKey.set(key(p), p);
  }
  const pulls = [...byKey.values()].sort(
    (a, b) =>
      b.updated_at.localeCompare(a.updated_at) || key(a).localeCompare(key(b)),
  );
  return {
    pulls,
    unavailable: assigned.unavailable,
    reviewsIncomplete: requested.incomplete,
  };
}

export function canReview(details: PullRequestDetails, login: string) {
  const me = (person: { login: string }) =>
    person.login.toLowerCase() === login.toLowerCase();
  return (
    details.state === "open" &&
    (details.assignees.some(me) || !!details.requested_reviewers?.some(me))
  );
}

export async function pullRequestDetails(
  repository: string,
  number: number,
  token: string,
): Promise<PullRequestDetails> {
  const { data } = await gitHub<PullRequestDetails>(
    repositoryEndpoint(repository, `pulls/${number}`),
    token,
  );
  return data;
}

interface StatusNode {
  reviewDecision?: string | null;
  mergeable?: string;
  latestReviews?: { nodes?: { state: string }[] };
  commits?: {
    nodes?: { commit: { statusCheckRollup?: { state: string } | null } }[];
  };
}

export interface PullStatus {
  labels: string[];
  icons: string;
  tooltip: string;
}
function statusLabel(node: StatusNode): PullStatus {
  const labels: string[] = [],
    icons: string[] = [];
  function add(icon: string, label: string) {
    icons.push("$(" + icon + ")");
    labels.push(label);
  }
  switch (node.commits?.nodes?.[0]?.commit.statusCheckRollup?.state) {
    case "SUCCESS":
      add("pass", "Checks passed");
      break;
    case "ERROR":
    case "FAILURE":
      add("error", "Failed checks");
      break;
    case "EXPECTED":
    case "PENDING":
      add("clock", "Pending checks");
      break;
  }
  const reviews = node.latestReviews?.nodes ?? [];
  if (
    node.reviewDecision === "CHANGES_REQUESTED" ||
    (!node.reviewDecision &&
      reviews.some((r) => r.state === "CHANGES_REQUESTED"))
  )
    add("diff-modified", "Changes requested");
  else if (
    node.reviewDecision === "APPROVED" ||
    (!node.reviewDecision && reviews.some((r) => r.state === "APPROVED"))
  )
    add("check", "Approved");
  if (node.mergeable === "CONFLICTING") add("warning", "Conflict");
  return { labels, icons: icons.join(" "), tooltip: labels.join(" · ") };
}

// Status is optional. A partial GraphQL response must never hide a PR or prevent checkout.
export async function pullStatusLabels(
  pulls: readonly { repository: string; number: number }[],
  token: string,
) {
  const labels = new Map<string, PullStatus>();
  const signal = AbortSignal.timeout(3500);
  for (let start = 0; start < pulls.length && !signal.aborted; start += 20) {
    const batch = pulls.slice(start, start + 20);
    const fields = batch.map(({ repository, number }, i) => {
      const [owner, name] = repository.split("/");
      return `p${i}: repository(owner:${JSON.stringify(owner)},name:${JSON.stringify(name)}) {
        pullRequest(number:${Number(number)}) {
          reviewDecision mergeable latestReviews(first:30) {nodes {state}}
          commits(last:1) {nodes {commit {statusCheckRollup {state}}}}
        }
      }`;
    });
    try {
      const response = await fetch(new URL("https://api.github.com/graphql"), {
        method: "POST",
        headers: {
          Authorization: `Bearer ${token}`,
          "User-Agent": "VS-Code-Workspace-Switcher",
          "Content-Type": "application/json",
        },
        redirect: "error",
        signal,
        body: JSON.stringify({
          query: `query SwitcherStatus { ${fields.join("\n")} }`,
        }),
      });
      if (!response.ok) break;
      const { data } = (await response.json()) as {
        data?: Record<string, { pullRequest?: StatusNode } | null>;
      };
      batch.forEach((pull, i) => {
        const node = data?.[`p${i}`]?.pullRequest;
        if (node)
          labels.set(`${pull.repository}#${pull.number}`, statusLabel(node));
      });
    } catch {
      break;
    }
  }
  return labels;
}

export function githubUrl(
  repository: string,
  branch?: string,
  number?: number,
): string {
  repositoryEndpoint(repository, "");
  const base = `https://github.com/${repository}`;
  if (number !== undefined) {
    if (!Number.isSafeInteger(number) || number < 1)
      throw new Error("Invalid pull request number.");
    return `${base}/pull/${number}`;
  }
  if (!branch) return base;
  const parts = branch.split("/");
  if (parts.some((part) => !part || part === "." || part === ".."))
    throw new Error("Invalid Git branch.");
  return base + "/tree/" + parts.map(encodeURIComponent).join("/");
}

export async function branchPulls(
  repository: string,
  branch: string,
  token: string,
) {
  const endpoint = repositoryEndpoint(repository, "pulls");
  endpoint.search = new URLSearchParams({
    state: "open",
    head: `${repository.split("/")[0]}:${branch}`,
    per_page: "100",
  }).toString();
  const { data } = await gitHub<
    {
      number: number;
      title: string;
      head: { ref: string };
      base: { ref: string };
    }[]
  >(endpoint, token);
  return data.filter(
    (p) =>
      p.head.ref === branch && Number.isSafeInteger(p.number) && p.number > 0,
  );
}
