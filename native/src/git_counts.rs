use crate::model::{Model, Registration};
use std::{
    collections::HashMap,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

struct Cached {
    metadata: GitMetadata,
    checked: Instant,
    pending: bool,
}
#[derive(Clone, Debug, Default)]
pub struct GitMetadata {
    count: Option<u32>,
    branch: Option<String>,
}

struct Owner {
    path: PathBuf,
    needs_count: bool,
    needs_branch: bool,
}
impl Owner {
    fn apply(&self, registration: &mut Registration, metadata: &GitMetadata) {
        if self.needs_count {
            registration.branch_count = metadata.count;
        }
        if self.needs_branch {
            registration.branch = metadata.branch.clone().unwrap_or_default();
        }
    }
}
#[derive(Default)]
pub struct Counts {
    cache: HashMap<PathBuf, Cached>,
    owners: HashMap<u64, Owner>,
}
impl Counts {
    pub fn register(
        &mut self,
        connection: u64,
        registration: &mut Registration,
    ) -> Option<PathBuf> {
        self.owners.remove(&connection);
        let needs_count = registration.branch_count.is_none();
        let needs_branch = registration.branch.is_empty();
        if !needs_count && !needs_branch {
            return None;
        }
        let path = local_directory(registration)?;
        let owner = Owner {
            path: path.clone(),
            needs_count,
            needs_branch,
        };
        self.owners.insert(connection, owner);
        self.cache
            .retain(|key, _| self.owners.values().any(|owner| &owner.path == key));
        let cached = self.cache.entry(path.clone()).or_insert(Cached {
            metadata: GitMetadata::default(),
            checked: Instant::now() - Duration::from_secs(60),
            pending: false,
        });
        self.owners[&connection].apply(registration, &cached.metadata);
        if !cached.pending && cached.checked.elapsed() >= Duration::from_secs(30) {
            cached.pending = true;
            Some(path)
        } else {
            None
        }
    }
    pub fn finish(&mut self, path: &Path, metadata: GitMetadata, model: &mut Model) -> bool {
        let Some(cached) = self.cache.get_mut(path) else {
            return false;
        };
        cached.metadata = metadata;
        cached.checked = Instant::now();
        cached.pending = false;
        let mut updated = false;
        for (id, owner) in self.owners.iter().filter(|(_, owner)| owner.path == path) {
            if let Some(entry) = model.entries.get_mut(id) {
                owner.apply(&mut entry.registration, &cached.metadata);
                updated = true;
            }
        }
        updated
    }
    pub fn remove(&mut self, connection: u64) {
        if let Some(old) = self.owners.remove(&connection) {
            if !self.owners.values().any(|o| o.path == old.path) {
                self.cache.remove(&old.path);
            }
        }
    }
}

pub fn local_directory(registration: &Registration) -> Option<PathBuf> {
    if !registration.allows_local_git() {
        return None;
    }
    let path = url::Url::parse(registration.uri.as_ref()?)
        .ok()?
        .to_file_path()
        .ok()?;
    (path.is_absolute() && path.is_dir()).then_some(path)
}

pub fn command(path: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .current_dir(path)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_COMMON_DIR")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_NAMESPACE")
        .env_remove("GIT_CONFIG_PARAMETERS")
        .env_remove("GIT_OBJECT_DIRECTORY")
        .env_remove("GIT_ALTERNATE_OBJECT_DIRECTORIES")
        .env_remove("GIT_CONFIG")
        .env_remove("WORKSPACE_SWITCHER_AUTH")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .args([
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .env("GIT_CONFIG_COUNT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command
}
fn read_git(path: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let mut command = command(path);
    command
        .args(args)
        .stderr(Stdio::null())
        .stdout(Stdio::piped());
    let mut child = command.spawn().ok()?;
    let stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut output = Vec::new();
        stdout.take(1024 * 1024 + 1).read_to_end(&mut output).ok()?;
        (output.len() <= 1024 * 1024).then_some(output)
    });
    let deadline = Instant::now() + Duration::from_secs(3);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let output = reader.join().ok().flatten()?;
    status?.success().then_some(output)
}
pub fn query(path: &Path) -> GitMetadata {
    let Some(refs) = read_git(path, &["for-each-ref", "--format=x", "refs/heads/"]) else {
        return GitMetadata::default();
    };
    let count = u32::try_from(
        refs.split(|byte| *byte == b'\n')
            .filter(|line| *line == b"x")
            .count(),
    )
    .ok();
    let branch = read_git(path, &["symbolic-ref", "--quiet", "HEAD"])
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .and_then(|name| name.trim().strip_prefix("refs/heads/").map(str::to_owned));
    GitMetadata { count, branch }
}

#[derive(Clone, Debug, Default)]
pub struct Status {
    pub dirty: bool,
    pub tracking: Option<crate::model::Tracking>,
    pub branch: Option<String>,
}
impl Status {
    pub fn read(path: &Path) -> Option<Self> {
        let bytes = read_git(
            path,
            &[
                "status",
                "--porcelain=v2",
                "--branch",
                "--untracked-files=normal",
                "--ignore-submodules=none",
            ],
        )?;
        let mut status = Self::default();
        for line in String::from_utf8_lossy(&bytes).lines() {
            if let Some(name) = line.strip_prefix("# branch.head ") {
                if name != "(detached)" {
                    status.branch = Some(name.into())
                }
            } else if let Some(counts) = line.strip_prefix("# branch.ab +") {
                if let Some((ahead, behind)) = counts.split_once(" -") {
                    status.tracking = Some(crate::model::Tracking {
                        ahead: ahead.parse().ok()?,
                        behind: behind.parse().ok()?,
                    });
                }
            } else if !line.starts_with('#') && !line.is_empty() {
                status.dirty = true
            }
        }
        Some(status)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn registration(detail: String) -> Registration {
        Registration {
            id: "legacy".into(),
            name: "repo".into(),
            detail,
            branch: "main".into(),
            uri: None,
            changes: None,
            tracking: None,
            branch_count: None,
            _assigned_pull_request_count: None,
            repository_actions: false,
            pull_panel: false,
            review_requests: false,
            global_shortcut: None,
            pull_requests: false,
            pull_request_roots: None,
            pull_request_handoff: false,
            focused: false,
            observed_at: 0,
        }
    }
    #[test]
    fn fallback_is_local_only_and_never_overrides_api_counts() {
        let path = std::env::temp_dir();
        let mut registration = registration(path.to_string_lossy().into_owned());
        let mut counts = Counts::default();
        let mut model = Model::default();
        assert_eq!(counts.register(1, &mut registration), None);
        let uri = url::Url::from_directory_path(&path).unwrap().to_string();
        registration.uri = Some(uri.clone());
        registration.pull_request_roots = Some(vec![uri]);
        assert_eq!(counts.register(1, &mut registration), None);
        registration.pull_requests = true;
        assert_eq!(counts.register(1, &mut registration), Some(path.clone()));
        model.register(1, registration.clone(), &[], 0);
        assert!(counts.finish(
            &path,
            GitMetadata {
                count: Some(4),
                branch: Some("fallback".into())
            },
            &mut model
        ));
        assert_eq!(model.entries[&1].registration.branch, "main");
        assert_eq!(counts.register(1, &mut registration), None);
        assert_eq!(registration.branch_count, Some(4));
        registration.branch_count = Some(7);
        registration.branch.clear();
        counts.register(1, &mut registration);
        assert_eq!(registration.branch, "fallback");
        assert_eq!(registration.branch_count, Some(7));
        counts.register(1, &mut registration);
        assert!(!counts.finish(
            &path,
            GitMetadata {
                count: Some(99),
                branch: None
            },
            &mut model
        ));
        registration.branch_count = None;
        registration.uri = Some("vscode-remote://ssh-remote+host/repo".into());
        assert!(local_directory(&registration).is_none());
        assert!(counts.register(2, &mut registration).is_none());
    }
    #[test]
    fn real_git_fallback_counts_local_refs_and_handles_empty_or_missing_repos() {
        let path = std::env::temp_dir().join(format!(
            "switcher-counts-{}-{}",
            std::process::id(),
            rand::random::<u64>()
        ));
        std::fs::create_dir(&path).unwrap();
        let git = |args: &[&str]| {
            crate::branches::run(&path, args)
                .unwrap_or_else(|error| panic!("git {args:?}: {error}"));
        };
        assert_eq!(query(&path).count, None);
        git(&["init", "--initial-branch=main"]);
        let unborn = query(&path);
        assert_eq!(unborn.count, Some(0));
        assert_eq!(unborn.branch.as_deref(), Some("main"));
        git(&[
            "-c",
            "user.name=Switcher Test",
            "-c",
            "user.email=switcher@example.invalid",
            "commit",
            "--allow-empty",
            "-m",
            "Fixture",
        ]);
        git(&["branch", "feature/test"]);
        git(&["tag", "v1"]);
        git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
        assert_eq!(query(&path).count, Some(2));
        git(&["remote", "add", "origin", "."]);
        git(&["branch", "--set-upstream-to=origin/main", "main"]);
        git(&[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "--allow-empty",
            "-m",
            "outgoing",
        ]);
        let ahead = Status::read(&path).unwrap();
        assert_eq!(ahead.tracking.unwrap().ahead, 1);
        assert!(!ahead.dirty);
        git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
        git(&["switch", "feature/test"]);
        git(&["branch", "--set-upstream-to=origin/main", "feature/test"]);
        std::fs::write(path.join("new.txt"), "new").unwrap();
        let behind = Status::read(&path).unwrap();
        assert!(behind.dirty);
        assert_eq!(behind.tracking.unwrap().behind, 1);
        // Only remove the unique fixture directory created by this test.
        let root = std::env::temp_dir().canonicalize().unwrap();
        let fixture = path.canonicalize().unwrap();
        assert!(fixture.starts_with(&root) && fixture != root);
        std::fs::remove_dir_all(fixture).unwrap();
    }
}
