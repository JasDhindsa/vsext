export interface BranchRepository {
  getBranches(query: {
    remote: boolean;
  }): Promise<readonly { name?: string }[]>;
}

export async function countLocalBranches(
  repositories: readonly BranchRepository[],
): Promise<number | undefined> {
  if (repositories.length === 0) return undefined;
  const counts = await Promise.all(
    repositories.map(async (repository) => {
      const branches = await repository.getBranches({ remote: false });
      return new Set(branches.map((branch) => branch.name).filter(Boolean))
        .size;
    }),
  );
  return counts.reduce((total, count) => total + count, 0);
}
