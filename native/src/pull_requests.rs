use crate::branches::{checkout, checkout_blocker, run, CheckoutError};
use serde::Serialize;
use std::path::Path;

#[derive(Serialize)]
struct RepositoryInfo {
    repository: String,
    blocker: Option<String>,
}

#[derive(Serialize)]
struct PullTarget {
    repository: String,
    directory: String,
}

fn github_repository(remote: &str) -> Option<String> {
    let remote = remote.trim();
    let path = remote.strip_prefix("git@github.com:").or_else(|| {
        remote
            .strip_prefix("https://github.com/")
            .or_else(|| remote.strip_prefix("ssh://git@github.com/"))
    })?;
    let (owner, repository) = path.trim_end_matches('/').split_once('/')?;
    let repository = repository.strip_suffix(".git").unwrap_or(repository);
    let valid = |part: &str| {
        !part.is_empty()
            && !matches!(part, "." | "..")
            && part.len() <= 100
            && part
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'))
    };
    (valid(owner) && valid(repository)).then(|| format!("{owner}/{repository}"))
}

fn origin(path: &Path) -> Result<(String, String), String> {
    let bytes = run(path, &["remote", "get-url", "origin"])
        .map_err(|_| "Add a GitHub origin remote to browse assigned pull requests.".to_owned())?;
    let remote = String::from_utf8_lossy(&bytes).trim().to_owned();
    let repository = github_repository(&remote)
        .ok_or("Assigned pull requests require a github.com origin remote.")?;
    Ok((remote, repository))
}

fn require_clean(path: &Path) -> Result<(), String> {
    match checkout_blocker(path)? {
        Some(blocker) => Err(format!(
            "{blocker}. Switching requires a clean working tree."
        )),
        None => Ok(()),
    }
}

fn checkout_commit(path: &Path, number: u64, commit: &str) -> Result<String, String> {
    if !matches!(commit.len(), 40 | 64) || !commit.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err("Git did not return a valid pull request commit.".into());
    }
    let mut branch = format!("pr/{number}");
    let resolve = |name: &str| {
        run(
            path,
            &["rev-parse", "--verify", &format!("refs/heads/{name}")],
        )
        .ok()
    };
    let branch_matches = |oid: &[u8]| String::from_utf8_lossy(oid).trim() == commit;
    if resolve(&branch).is_some_and(|oid| !branch_matches(&oid)) {
        branch = format!("pr/{number}-{}", &commit[..12]);
    }
    if let Some(oid) = resolve(&branch) {
        if !branch_matches(&oid) {
            return Err(format!(
                "Local branch {branch} already points to a different commit."
            ));
        }
        checkout(path, &branch).map_err(|error| match error {
            CheckoutError::Dirty(blocker) => {
                format!("{blocker}. Switching requires a clean working tree.")
            }
            CheckoutError::Git(error) => error,
        })?;
    } else {
        require_clean(path)?;
        run(
            path,
            &[
                "switch",
                "--no-guess",
                "--no-overwrite-ignore",
                "--no-recurse-submodules",
                "--no-track",
                "-c",
                &branch,
                "--",
                commit,
            ],
        )?;
    }
    Ok(branch)
}

pub(crate) fn fetch_and_checkout(
    path: &Path,
    remote: &str,
    number: u64,
    expected_commit: &str,
) -> Result<String, String> {
    require_clean(path)?;
    // Use a private, unique ref so background fetches cannot redirect this checkout.
    let temporary_ref = format!(
        "refs/workspace-switcher/review/{:016x}",
        rand::random::<u64>()
    );
    let refspec = format!("refs/pull/{number}/head:{temporary_ref}");
    let result = (|| {
        let mut fetch = crate::git_counts::command(path);
        let result = fetch
            .env("GCM_INTERACTIVE", "never")
            .args([
                "-c",
                "credential.interactive=false",
                "-c",
                "http.followRedirects=false",
                "fetch",
                "--no-tags",
                "--no-recurse-submodules",
                "--no-write-fetch-head",
                "--no-auto-maintenance",
                "--",
                remote,
                &refspec,
            ])
            .output()
            .map_err(|error| format!("Could not run Git: {error}"))?;
        if !result.status.success() {
            // The extension can retry a private HTTPS fetch using its authorized
            // GitHub session. Never retry a dirty tree or a changed PR head.
            if remote.starts_with("https://github.com/") {
                return Err("GITHUB_FETCH_FAILED".into());
            }
            return Err(String::from_utf8_lossy(&result.stderr)
                .trim()
                .chars()
                .take(400)
                .collect());
        }
        let bytes = run(
            path,
            &[
                "rev-parse",
                "--verify",
                &format!("{temporary_ref}^{{commit}}"),
            ],
        )?;
        let commit = String::from_utf8_lossy(&bytes);
        if !commit.trim().eq_ignore_ascii_case(expected_commit) {
            return Err(
                "The pull request changed since you opened it. Refresh the list and try again."
                    .into(),
            );
        }
        checkout_commit(path, number, commit.trim())
    })();
    let _ = run(path, &["update-ref", "-d", &temporary_ref]);
    result
}

pub fn command(args: &[String]) -> Result<String, String> {
    let [action, directory, rest @ ..] = args else {
        return Err("A repository directory is required.".into());
    };
    let path = Path::new(directory);
    if !path.is_absolute() || !path.is_dir() {
        return Err("This workspace is not a local folder.".into());
    }
    let (remote, repository) = origin(path)?;
    match (action.as_str(), rest) {
        ("--github-target", []) => {
            let read = |args: &[&str]| {
                run(path, args)
                    .ok()
                    .and_then(|b| String::from_utf8(b).ok())
                    .map(|v| v.trim().to_string())
            };
            let branch = read(&["symbolic-ref", "--quiet", "HEAD"])
                .and_then(|s| s.strip_prefix("refs/heads/").map(str::to_owned));
            let commit = read(&["rev-parse", "--verify", "HEAD"]);
            Ok(
                serde_json::json!({"repository":repository,"branch":branch,"commit":commit})
                    .to_string(),
            )
        }
        ("--pr-origin", []) => Ok(repository),
        ("--pr-target", []) => {
            let directory = run(path, &["rev-parse", "--show-toplevel"])?;
            let directory = String::from_utf8(directory).map_err(|error| error.to_string())?;
            serde_json::to_string(&PullTarget {
                repository,
                directory: directory.trim_end_matches(['\r', '\n']).into(),
            })
            .map_err(|error| error.to_string())
        }
        ("--pr-repository", []) => serde_json::to_string(&RepositoryInfo {
            repository,
            blocker: checkout_blocker(path)?,
        })
        .map_err(|error| error.to_string()),
        ("--checkout-pr", [expected_repository, number, expected_commit, source @ ..])
            if expected_repository.eq_ignore_ascii_case(&repository) && source.len() <= 1 =>
        {
            let number = number
                .parse::<u64>()
                .ok()
                .filter(|number| *number > 0)
                .ok_or("Invalid pull request number.")?;
            if !matches!(expected_commit.len(), 40 | 64)
                || !expected_commit.bytes().all(|c| c.is_ascii_hexdigit())
            {
                return Err("Invalid pull request commit.".into());
            }
            let source = match source {
                [] => remote.as_str(),
                [directory]
                    if Path::new(directory).is_absolute()
                        && Path::new(directory).is_dir()
                        && remote.starts_with("https://github.com/") =>
                {
                    directory.as_str()
                }
                _ => return Err("Invalid PR download. Reopen the pull request picker.".into()),
            };
            fetch_and_checkout(path, source, number, expected_commit)
        }
        ("--checkout-pr", _) => {
            Err("The GitHub origin changed. Reopen the pull request picker.".into())
        }
        _ => Err("Invalid pull request action.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_github_origin_without_accepting_other_hosts_or_urls() {
        for remote in [
            "https://github.com/team/site.git",
            "git@github.com:team/site.git",
            "ssh://git@github.com/team/site",
        ] {
            assert_eq!(github_repository(remote).as_deref(), Some("team/site"));
        }
        for remote in [
            "https://github.com.example.org/team/site",
            "https://github.com/team/site?token=secret",
            "git@github.com:team/site/extra",
            "https://github.com/../site",
        ] {
            assert!(github_repository(remote).is_none());
        }
    }
}
