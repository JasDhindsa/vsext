use std::path::Path;

#[derive(Clone, Debug)]
pub struct Snapshot {
    pub branches: Vec<String>,
    pub current: Option<String>,
    pub blocker: Option<String>,
}

#[derive(Clone, Debug)]
pub enum CheckoutError {
    Dirty(String),
    Git(String),
}
impl From<String> for CheckoutError {
    fn from(error: String) -> Self {
        Self::Git(error)
    }
}
pub(crate) fn run(path: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let output = crate::git_counts::command(path)
        .args(args)
        .output()
        .map_err(|error| format!("Could not run Git: {error}"))?;
    if output.status.success() {
        return Ok(output.stdout);
    }
    let error = String::from_utf8_lossy(&output.stderr)
        .trim()
        .chars()
        .take(400)
        .collect::<String>();
    if error.contains("not a git repository") {
        return Err("This folder is not a Git repository.".into());
    }
    Err(if error.is_empty() {
        "Git could not complete the operation.".into()
    } else {
        error
    })
}
pub(crate) fn checkout_blocker(path: &Path) -> Result<Option<String>, String> {
    let status = run(
        path,
        &[
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=normal",
            "--ignore-submodules=none",
        ],
    )?;
    let Some(first) = status
        .split(|byte| *byte == 0)
        .find(|entry| !entry.is_empty())
    else {
        return Ok(None);
    };
    // The first record starts with XY and a space. Its path is unquoted in -z
    // mode and is the destination if the record describes a rename or copy.
    let label = match first.get(..3) {
        Some(b"?? ") => "Untracked",
        Some(b"AA " | b"DD " | b"AU " | b"UD " | b"UA " | b"DU " | b"UU ") => "Unmerged",
        Some([b' ', _, b' ']) => "Unstaged",
        Some([_, b' ', b' ']) => "Staged",
        _ => "Changed",
    };
    let path = first
        .get(3..)
        .map(String::from_utf8_lossy)
        .unwrap_or_default();
    let path = crate::model::display_text(&path, 100);
    Ok(Some(if path.is_empty() {
        "Git reports local changes.".into()
    } else {
        format!("{label} · {path}")
    }))
}
fn local_branches(path: &Path) -> Result<Vec<String>, String> {
    let bytes = run(
        path,
        &["for-each-ref", "--format=%(refname:strip=2)", "refs/heads/"],
    )?;
    let text =
        String::from_utf8(bytes).map_err(|_| "Git branch names could not be read.".to_string())?;
    Ok(text
        .lines()
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect())
}
pub fn snapshot(path: &Path) -> Result<Snapshot, String> {
    let branches = local_branches(path)?;
    let current = run(path, &["symbolic-ref", "--quiet", "--short", "HEAD"])
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .map(|name| name.trim().to_owned());
    Ok(Snapshot {
        branches,
        current,
        blocker: checkout_blocker(path)?,
    })
}
pub fn checkout(path: &Path, branch: &str) -> Result<(), CheckoutError> {
    // Revalidate at click time: the menu's earlier clean-state snapshot is not authority.
    if !local_branches(path)?.iter().any(|name| name == branch) {
        return Err(CheckoutError::Git(
            "That local branch no longer exists. Reopen the branch menu.".into(),
        ));
    }
    if let Some(blocker) = checkout_blocker(path)? {
        return Err(CheckoutError::Dirty(blocker));
    }
    // Never force, merge, stash, create branches, recurse into submodules or overwrite ignored files.
    run(
        path,
        &[
            "switch",
            "--no-guess",
            "--no-overwrite-ignore",
            "--no-recurse-submodules",
            "--",
            branch,
        ],
    )?;
    Ok(())
}

pub fn create(path: &Path, branch: &str) -> Result<(), CheckoutError> {
    if branch.is_empty()
        || branch.starts_with('-')
        || branch.contains("@{")
        || branch.chars().any(char::is_control)
        || run(path, &["check-ref-format", "--branch", branch]).is_err()
    {
        return Err(CheckoutError::Git("Enter a valid Git branch name.".into()));
    }
    if local_branches(path)?.iter().any(|name| name == branch) {
        return Err(CheckoutError::Git(
            "That local branch already exists.".into(),
        ));
    }
    if let Some(blocker) = checkout_blocker(path)? {
        return Err(CheckoutError::Dirty(blocker));
    }
    run(
        path,
        &[
            "switch",
            "--no-guess",
            "--no-overwrite-ignore",
            "--no-recurse-submodules",
            "--no-track",
            "-c",
            branch,
            "--",
            "HEAD",
        ],
    )?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    struct Fixture(std::path::PathBuf);
    impl Fixture {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "switcher-checkout-{}-{}",
                std::process::id(),
                rand::random::<u64>()
            ));
            std::fs::create_dir(&path).unwrap();
            let fixture = Self(path);
            fixture.git(&["init", "--initial-branch=main"]);
            std::fs::write(fixture.0.join("tracked.txt"), "original").unwrap();
            fixture.git(&["add", "tracked.txt"]);
            fixture.commit();
            fixture.git(&["branch", "feature/test"]);
            fixture.git(&["tag", "tag-only"]);
            fixture
        }
        fn git(&self, args: &[&str]) {
            run(&self.0, args).unwrap();
        }
        fn commit(&self) {
            self.git(&[
                "-c",
                "user.name=Switcher Test",
                "-c",
                "user.email=switcher@example.invalid",
                "commit",
                "-m",
                "Fixture",
            ]);
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let root = std::env::temp_dir().canonicalize().unwrap();
            let path = self.0.canonicalize().unwrap();
            assert!(path.starts_with(&root) && path != root);
            std::fs::remove_dir_all(path).unwrap();
        }
    }
    #[test]
    fn switcher_commands_ignore_repository_hooks_and_monitors() {
        let f = Fixture::new();
        f.git(&["config", "core.hooksPath", "local-hooks"]);
        f.git(&["config", "core.fsmonitor", "local-monitor"]);
        for (setting, expected) in [("core.hooksPath", "/dev/null"), ("core.fsmonitor", "false")] {
            let bytes = run(&f.0, &["config", "--get", setting]).unwrap();
            assert_eq!(String::from_utf8_lossy(&bytes).trim(), expected);
        }
        assert!(checkout_blocker(&f.0).unwrap().is_none());
    }
    #[test]
    fn creation_respects_clean_tree_rejects_existing_and_never_overwrites() {
        let f = Fixture::new();
        for name in [
            "",
            "feature/test",
            "--force",
            "@{-1}",
            "bad name",
            "foo..bar",
        ] {
            assert!(create(&f.0, name).is_err());
        }
        std::fs::write(f.0.join("extra"), "keep").unwrap();
        assert!(matches!(
            create(&f.0, "feature/new"),
            Err(CheckoutError::Dirty(_))
        ));
        assert_eq!(snapshot(&f.0).unwrap().current.as_deref(), Some("main"));
        f.git(&["add", "extra"]);
        f.commit();
        create(&f.0, "feature/new").unwrap();
        assert_eq!(
            snapshot(&f.0).unwrap().current.as_deref(),
            Some("feature/new")
        );
        assert_eq!(
            run(&f.0, &["rev-parse", "HEAD"]).unwrap(),
            run(&f.0, &["rev-parse", "main"]).unwrap()
        );
    }
    #[test]
    fn clean_checkout_selects_only_existing_local_branches() {
        let fixture = Fixture::new();
        let before = snapshot(&fixture.0).unwrap();
        assert!(before.blocker.is_none());
        assert_eq!(before.current.as_deref(), Some("main"));
        assert_eq!(before.branches, vec!["feature/test", "main"]);
        assert!(checkout(&fixture.0, "tag-only").is_err());
        assert!(checkout(&fixture.0, "--orphan=other").is_err());
        checkout(&fixture.0, "feature/test").unwrap();
        assert_eq!(
            snapshot(&fixture.0).unwrap().current.as_deref(),
            Some("feature/test")
        );
        assert_eq!(
            std::fs::read_to_string(fixture.0.join("tracked.txt")).unwrap(),
            "original"
        );
    }
    #[test]
    fn pull_request_checkout_fetches_the_review_ref_without_resetting_an_existing_branch() {
        let fixture = Fixture::new();
        fixture.git(&["branch", "pr/42"]);
        fixture.git(&["switch", "feature/test"]);
        std::fs::write(fixture.0.join("tracked.txt"), "pull request version").unwrap();
        fixture.git(&["add", "tracked.txt"]);
        fixture.commit();
        fixture.git(&["update-ref", "refs/pull/42/head", "HEAD"]);
        fixture.git(&["switch", "main"]);
        let path = fixture.0.to_str().unwrap();
        let head = String::from_utf8(run(&fixture.0, &["rev-parse", "refs/pull/42/head"]).unwrap())
            .unwrap();
        let main = String::from_utf8(run(&fixture.0, &["rev-parse", "main"]).unwrap()).unwrap();
        assert!(
            crate::pull_requests::fetch_and_checkout(&fixture.0, path, 42, main.trim())
                .unwrap_err()
                .contains("changed")
        );
        assert_eq!(
            snapshot(&fixture.0).unwrap().current.as_deref(),
            Some("main")
        );
        let branch =
            crate::pull_requests::fetch_and_checkout(&fixture.0, path, 42, head.trim()).unwrap();
        assert!(branch.starts_with("pr/42-"));
        assert_eq!(
            snapshot(&fixture.0).unwrap().current.as_deref(),
            Some(branch.as_str())
        );
        assert_eq!(
            run(&fixture.0, &["rev-parse", "main"]).unwrap(),
            run(&fixture.0, &["rev-parse", "pr/42"]).unwrap()
        );
        assert_eq!(
            std::fs::read_to_string(fixture.0.join("tracked.txt")).unwrap(),
            "pull request version"
        );
        assert!(run(
            &fixture.0,
            &["for-each-ref", "refs/workspace-switcher/review/"]
        )
        .unwrap()
        .is_empty());
        std::fs::write(fixture.0.join("tracked.txt"), "keep changes").unwrap();
        assert!(
            crate::pull_requests::fetch_and_checkout(&fixture.0, path, 42, head.trim())
                .unwrap_err()
                .contains("Unstaged")
        );
    }
    #[test]
    fn ignored_files_are_not_overwritten_even_when_status_is_clean() {
        let fixture = Fixture::new();
        fixture.git(&["switch", "feature/test"]);
        std::fs::write(fixture.0.join("private.env"), "branch version").unwrap();
        fixture.git(&["add", "private.env"]);
        fixture.commit();
        fixture.git(&["switch", "main"]);
        std::fs::write(fixture.0.join(".gitignore"), "private.env\n").unwrap();
        fixture.git(&["add", ".gitignore"]);
        fixture.commit();
        std::fs::write(fixture.0.join("private.env"), "keep local values").unwrap();
        assert!(snapshot(&fixture.0).unwrap().blocker.is_none());
        assert!(checkout(&fixture.0, "feature/test").is_err());
        assert_eq!(
            snapshot(&fixture.0).unwrap().current.as_deref(),
            Some("main")
        );
        assert_eq!(
            std::fs::read_to_string(fixture.0.join("private.env")).unwrap(),
            "keep local values"
        );
    }
    #[test]
    fn dirty_checkout_is_blocked_for_untracked_staged_and_unstaged_changes() {
        let fixture = Fixture::new();
        // The tree was clean when the menu opened; changes made afterward must still block.
        assert!(snapshot(&fixture.0).unwrap().blocker.is_none());
        std::fs::create_dir(fixture.0.join("dist")).unwrap();
        std::fs::write(fixture.0.join("dist/new.txt"), "keep this").unwrap();
        assert!(
            matches!(checkout(&fixture.0, "feature/test"), Err(CheckoutError::Dirty(reason)) if reason == "Untracked · dist/")
        );
        fixture.git(&["add", "dist/new.txt"]);
        assert_eq!(
            snapshot(&fixture.0).unwrap().blocker.as_deref(),
            Some("Staged · dist/new.txt")
        );
        assert!(
            matches!(checkout(&fixture.0, "feature/test"), Err(CheckoutError::Dirty(reason)) if reason == "Staged · dist/new.txt")
        );
        fixture.commit();
        std::fs::write(fixture.0.join("tracked.txt"), "keep edits").unwrap();
        assert!(
            matches!(checkout(&fixture.0, "feature/test"), Err(CheckoutError::Dirty(reason)) if reason == "Unstaged · tracked.txt")
        );
        assert_eq!(
            snapshot(&fixture.0).unwrap().current.as_deref(),
            Some("main")
        );
        assert_eq!(
            std::fs::read_to_string(fixture.0.join("tracked.txt")).unwrap(),
            "keep edits"
        );
    }
}
