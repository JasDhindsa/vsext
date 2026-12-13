export const VERSION = 1;
export const COMPANION_VERSION = "0.3.34";
export function companionNeedsUpgrade(version: unknown): boolean {
  if (typeof version !== "string" || !/^\d+\.\d+\.\d+$/.test(version))
    return true;
  const actual = version.split(".").map(Number);
  const required = COMPANION_VERSION.split(".").map(Number);
  for (let index = 0; index < required.length; index++) {
    const actualPart = actual[index] ?? 0;
    const requiredPart = required[index] ?? 0;
    if (actualPart !== requiredPart) return actualPart < requiredPart;
  }
  return false;
}
export const MAX_FRAME = 32 * 1024;
export interface WorkspaceMetadata {
  id: string;
  name: string;
  detail: string;
  branch: string;
  focused: boolean;
  observedAt: number;
  uri?: string;
  changes?: number;
  tracking?: { ahead: number; behind: number };
  repositoryActions?: boolean;
  pullPanel?: boolean;
  reviewRequests?: boolean;
  globalShortcut?: string;
  branchCount?: number;
  pullRequests?: boolean;
  pullRequestRoots?: string[];
  pullRequestHandoff?: boolean;
}
export interface RepositoryRow {
  id: string;
  name: string;
  detail: string;
  branch: string;
  active: boolean;
  branchCount?: number | null;
}
export interface PullRequestScope {
  revision: number;
  roots: string[];
  openRoots?: string[];
  provider: boolean;
}
export interface Catalogue {
  open: RepositoryRow[];
  recent: RepositoryRow[];
  pullRequests?: PullRequestScope;
}
export interface PullKey {
  repository: string;
  number: number;
}
export interface PullRow extends PullKey {
  title: string;
  author: string;
  updated: number;
  status: string[];
  assigned?: boolean;
  reviewRequested?: boolean;
}
export interface PanelResult {
  rows: PullRow[];
  notice?: string;
  signIn?: boolean;
  pendingChecks?: boolean;
  retryable?: boolean;
}
export interface CompanionAction {
  requestId?: number;
  pull?: PullKey;
  action: string;
  uri?: string;
  message?: string;
  reviewId?: string;
  review?: PullReview;
  reveal?: boolean;
}
export interface PullReview {
  id: string;
  uri: string;
  roots: string[];
  repository: string;
  number: number;
}

function localUris(roots: unknown): roots is string[] {
  return (
    Array.isArray(roots) &&
    roots.every(
      (root) => typeof root === "string" && root.startsWith("file:///"),
    )
  );
}

export function parsePullReview(input: unknown): PullReview | undefined {
  const review = input as PullReview | undefined;
  if (
    review &&
    typeof review.id === "string" &&
    typeof review.uri === "string" &&
    review.uri.startsWith("file:///") &&
    localUris(review.roots) &&
    typeof review.repository === "string" &&
    /^[\w.-]+\/[\w.-]+$/.test(review.repository) &&
    Number.isSafeInteger(review.number) &&
    review.number > 0
  )
    return review;
  return undefined;
}
export function parseCatalogue(value: unknown): Catalogue {
  if (!value || typeof value !== "object")
    throw new Error("Invalid repository list");
  const catalogue = value as Catalogue;
  for (const rows of [catalogue.open, catalogue.recent]) {
    if (
      !Array.isArray(rows) ||
      rows.length > 512 ||
      !rows.every(
        (row) =>
          row &&
          ["id", "name", "detail", "branch"].every(
            (key) => typeof row[key as keyof RepositoryRow] === "string",
          ) &&
          typeof row.active === "boolean",
      )
    )
      throw new Error("Invalid repository list");
  }
  const { pullRequests } = catalogue;
  if (
    pullRequests !== undefined &&
    (!pullRequests ||
      !Number.isSafeInteger(pullRequests.revision) ||
      typeof pullRequests.provider !== "boolean" ||
      !localUris(pullRequests.roots) ||
      (pullRequests.openRoots !== undefined &&
        !localUris(pullRequests.openRoots)))
  )
    throw new Error("Invalid pull request scope");
  return pullRequests
    ? { open: catalogue.open, recent: catalogue.recent, pullRequests }
    : { open: catalogue.open, recent: catalogue.recent };
}
export function truncateUtf8(value: string, bytes: number): string {
  // Controls cannot be useful in native menu labels and may expand sixfold in JSON.
  value = value.replace(/[\u0000-\u001f\u007f-\u009f]/g, "");
  if (Buffer.byteLength(value, "utf8") <= bytes) return value;
  let result = "";
  let used = 0;
  for (const character of value) {
    const length = Buffer.byteLength(character, "utf8");
    if (used + length > bytes) break;
    result += character;
    used += length;
  }
  return result;
}
export interface Endpoint {
  version: number;
  port: number;
  token: string;
  proof?: string;
}
export function parseEndpoint(value: string): Endpoint {
  const e: unknown = JSON.parse(value);
  if (!e || typeof e !== "object") throw new Error("Invalid endpoint");
  const v = e as Record<string, unknown>;
  if (
    v.version !== VERSION ||
    !Number.isInteger(v.port) ||
    Number(v.port) < 1 ||
    Number(v.port) > 65535 ||
    (v.proof !== undefined &&
      (typeof v.proof !== "string" ||
        !/^[a-f0-9]{64}$/.test(v.proof) ||
        v.token === v.proof)) ||
    typeof v.token !== "string" ||
    !/^[a-f0-9]{64}$/.test(v.token)
  )
    throw new Error("Invalid endpoint");
  return v as unknown as Endpoint;
}
export function workspaceLabel(
  name: string | undefined,
  folders: readonly { name: string }[],
): string {
  return (
    name ||
    (folders.length ? folders.map((f) => f.name).join(", ") : "Empty Window")
  );
}
