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
  draft: boolean;
  head: { ref: string; sha: string };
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
