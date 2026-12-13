interface Change {
  uri: { toString(): string };
}
export function branchLabel(
  head: { name?: string; commit?: string } | undefined,
): string {
  return (
    head?.name || (head?.commit ? `${head.commit.slice(0, 7)} (detached)` : "")
  );
}
export interface RepositoryState {
  indexChanges?: readonly Change[];
  workingTreeChanges?: readonly Change[];
  untrackedChanges?: readonly Change[];
  mergeChanges?: readonly Change[];
}
export function changedFileCount(states: readonly RepositoryState[]): number {
  return new Set(
    states
      .flatMap((state) => [
        ...(state.indexChanges ?? []),
        ...(state.workingTreeChanges ?? []),
        ...(state.untrackedChanges ?? []),
        ...(state.mergeChanges ?? []),
      ])
      .map((change) => change.uri.toString()),
  ).size;
}

export function trackingCounts(head?: {
  ahead?: number;
  behind?: number;
  upstream?: unknown;
}) {
  if (!head?.upstream) return;
  const { ahead, behind } = head;
  if (
    typeof ahead === "number" &&
    Number.isSafeInteger(ahead) &&
    ahead >= 0 &&
    typeof behind === "number" &&
    Number.isSafeInteger(behind) &&
    behind >= 0
  )
    return { ahead, behind };
}
