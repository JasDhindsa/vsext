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
        self.owners.remove(&connection);
    }
}

pub fn local_directory(registration: &Registration) -> Option<PathBuf> {
    let path = if let Some(uri) = &registration.uri {
        let uri = url::Url::parse(uri).ok()?;
        if uri.scheme() != "file" || uri.host_str().is_some_and(|host| host != "localhost") {
            return None;
        }
        uri.to_file_path().ok()?
    } else {
        // Older clients send a local absolute folder path instead of a URI.
        // Remote labels, workspace-file paths and title-derived names are never queried.
        let detail = &registration.detail;
        let detail = if cfg!(windows)
            && detail.starts_with('/')
            && detail.as_bytes().get(2) == Some(&b':')
        {
            &detail[1..]
        } else {
            detail.as_str()
        };
        PathBuf::from(detail)
    };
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
            branch_count: None,
            _assigned_pull_request_count: None,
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
            let status = Command::new("git")
                .current_dir(&path)
                .env("GIT_CONFIG_COUNT", "0")
                .args(args)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .unwrap();
            assert!(status.success());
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
        // Only remove the unique fixture directory created by this test.
        let root = std::env::temp_dir().canonicalize().unwrap();
        let fixture = path.canonicalize().unwrap();
        assert!(fixture.starts_with(&root) && fixture != root);
        std::fs::remove_dir_all(fixture).unwrap();
    }
}
