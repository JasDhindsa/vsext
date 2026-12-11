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
  mergeChanges?: readonly Change[];
}
export function changedFileCount(states: readonly RepositoryState[]): number {
  return new Set(
    states
      .flatMap((state) => [
        ...(state.indexChanges ?? []),
        ...(state.workingTreeChanges ?? []),
        ...(state.mergeChanges ?? []),
      ])
      .map((change) => change.uri.toString()),
  ).size;
}
