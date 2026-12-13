use crate::model::{reopenable, valid_pull_roots, History, RecentRepository};
use std::{
    fs::{self, OpenOptions},
    io::{Read, Write},
    path::Path,
};

pub fn load(directory: &Path) -> History {
    let path = directory.join("recent.json");
    let read = || -> Result<History, Box<dyn std::error::Error>> {
        if fs::symlink_metadata(&path)?.file_type().is_symlink() {
            return Err("History must not be a symlink".into());
        }
        let file = fs::File::open(path)?;
        let mut bytes = Vec::new();
        file.take(512 * 1024 + 1).read_to_end(&mut bytes)?;
        if bytes.len() > 512 * 1024 {
            return Err("History too large".into());
        }
        let mut repositories: Vec<RecentRepository> = serde_json::from_slice(&bytes)?;
        for repo in &mut repositories {
            if repo
                .pull_request_roots
                .as_deref()
                .is_some_and(|roots| !valid_pull_roots(roots))
            {
                repo.pull_request_roots = None;
            }
        }
        repositories.retain(|repo| {
            reopenable(&repo.uri)
                && repo.uri.len() <= 8192
                && repo.name.len() <= 1024
                && repo.detail.len() <= 8192
                && repo.branch.len() <= 4096
        });
        repositories.sort_by_key(|repo| std::cmp::Reverse(repo.last_opened));
        let mut seen = std::collections::HashSet::new();
        repositories.retain(|repo| seen.insert(repo.uri.clone()));
        repositories.truncate(20);
        Ok(History { repositories })
    };
    read().unwrap_or_default()
}
pub fn save(directory: &Path, history: &History) -> std::io::Result<()> {
    save_json(directory, "recent", &history.repositories)
}
pub fn save_json(
    directory: &Path,
    name: &str,
    value: &impl serde::Serialize,
) -> std::io::Result<()> {
    let pending = directory.join(format!("{name}.pending"));
    let mut options = OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let _ = fs::remove_file(&pending);
    let mut file = options.open(&pending)?;
    file.write_all(serde_json::to_string(value)?.as_bytes())?;
    file.sync_all()?;
    drop(file);
    let destination = directory.join(format!("{name}.json"));
    fs::rename(pending, destination)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn history_round_trips_and_corrupt_data_does_not_break_startup() {
        let dir = std::env::temp_dir().join(format!("switcher-history-{}", rand::random::<u64>()));
        fs::create_dir(&dir).unwrap();
        let history = History {
            repositories: vec![RecentRepository {
                uri: "file:///repo".into(),
                name: "repo".into(),
                detail: "/repo".into(),
                branch: "main".into(),
                pull_request_roots: Some(vec!["file:///repo".into()]),
                last_opened: 123,
            }],
        };
        save(&dir, &history).unwrap();
        save(&dir, &history).unwrap();
        assert_eq!(load(&dir).repositories[0].uri, "file:///repo");
        fs::write(dir.join("recent.json"), b"not JSON").unwrap();
        assert!(load(&dir).repositories.is_empty());
        fs::remove_dir_all(dir).unwrap();
    }
}
