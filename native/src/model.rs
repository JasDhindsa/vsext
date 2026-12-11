use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Registration {
    pub id: String,
    pub name: String,
    pub detail: String,
    pub branch: String,
    #[serde(default)]
    pub uri: Option<String>,
    #[serde(default)]
    pub changes: Option<u32>,
    #[serde(default, rename = "branchCount")]
    pub branch_count: Option<u32>,
    #[serde(default, rename = "assignedPullRequestCount")]
    pub _assigned_pull_request_count: Option<u32>,
    #[serde(default, rename = "pullRequests")]
    pub pull_requests: bool,
    #[serde(default, rename = "pullRequestRoots")]
    pub pull_request_roots: Option<Vec<String>>,
    #[serde(default, rename = "pullRequestHandoff")]
    pub pull_request_handoff: bool,
    pub focused: bool,
    #[serde(rename = "observedAt")]
    pub observed_at: u64,
}
impl Registration {
    pub fn valid(&self) -> bool {
        !self.id.is_empty()
            && self.id.len() <= 128
            && !self.name.is_empty()
            && self.name.len() <= 1024
            && self.detail.len() <= 8192
            && self.branch.len() <= 4096
            && self
                .pull_request_roots
                .as_deref()
                .is_none_or(valid_pull_roots)
            && self
                .uri
                .as_ref()
                .is_none_or(|uri| uri.len() <= 8192 && reopenable(uri))
    }
}

pub fn valid_pull_roots(roots: &[String]) -> bool {
    roots.len() <= 64
        && roots.iter().all(|uri| local_uri(uri))
        && roots.iter().map(String::len).sum::<usize>() <= 12 * 1024
}

fn local_uri(uri: &str) -> bool {
    uri.starts_with("file:///") && reopenable(uri)
}

fn same_folder(first: &str, second: &str) -> bool {
    if first == second {
        return true;
    }
    let local_path = |uri: &str| {
        let parsed = url::Url::parse(uri).ok()?;
        let path = parsed.to_file_path().ok()?;
        let path = path.to_str()?;
        Some(if cfg!(windows) {
            path.to_lowercase()
        } else {
            path.to_owned()
        })
    };
    matches!((local_path(first), local_path(second)), (Some(a), Some(b)) if a == b)
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PullReview {
    pub id: String,
    pub uri: String,
    pub roots: Vec<String>,
    pub repository: String,
    pub number: u64,
}

impl PullReview {
    pub fn valid(&self) -> bool {
        !self.id.is_empty()
            && self.id.len() <= 128
            && self.uri.len() <= 8192
            && local_uri(&self.uri)
            && valid_pull_roots(&self.roots)
            && self.repository.len() <= 201
            && self
                .repository
                .split_once('/')
                .is_some_and(|(owner, repo)| {
                    [owner, repo].iter().all(|part| {
                        !part.is_empty()
                            && !matches!(*part, "." | "..")
                            && part
                                .bytes()
                                .all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte))
                    })
                })
            && self.number > 0
    }

    pub fn matches(&self, registration: &Registration) -> bool {
        registration
            .pull_request_roots
            .iter()
            .flatten()
            .chain(&registration.uri)
            .any(|root| {
                same_folder(root, &self.uri)
                    || self.roots.iter().any(|alias| same_folder(root, alias))
            })
    }
}
#[derive(Clone, Debug)]
pub struct NativeWindow {
    pub id: String,
    pub title: String,
    pub focused: bool,
}
pub struct Entry {
    pub registration: Registration,
    pub window: Option<String>,
}
#[derive(Default)]
pub struct Model {
    pub entries: HashMap<u64, Entry>,
}
impl Model {
    pub fn register(
        &mut self,
        connection: u64,
        registration: Registration,
        windows: &[NativeWindow],
        now: u64,
    ) {
        // Learn only from a fresh focus notification and an OS-verified Code window.
        // No workspace-title heuristic, URI opening, or process-wide activation.
        let focused = if registration.focused
            && now.saturating_sub(registration.observed_at) < 1000
            && registration.observed_at <= now + 100
        {
            windows.iter().find(|w| w.focused).map(|w| w.id.clone())
        } else {
            None
        };
        if let Some(ref id) = focused {
            for entry in self.entries.values_mut() {
                if entry.window.as_ref() == Some(id) {
                    entry.window = None;
                }
            }
        }
        let old = self.entries.remove(&connection).and_then(|e| e.window);
        self.entries.insert(
            connection,
            Entry {
                registration,
                window: focused
                    .or(old)
                    .filter(|id| windows.iter().any(|w| &w.id == id)),
            },
        );
    }
}

pub fn reopenable(uri: &str) -> bool {
    (uri.starts_with("file:///") || uri.starts_with("vscode-remote://"))
        && !uri.chars().any(char::is_control)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecentRepository {
    pub uri: String,
    pub name: String,
    pub detail: String,
    pub branch: String,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "pullRequestRoots"
    )]
    pub pull_request_roots: Option<Vec<String>>,
    #[serde(rename = "lastOpened")]
    pub last_opened: u64,
}

#[derive(Default)]
pub struct History {
    pub repositories: Vec<RecentRepository>,
}
impl History {
    pub fn remember(&mut self, registration: &Registration, now: u64) -> bool {
        let Some(uri) = registration.uri.as_ref().filter(|uri| reopenable(uri)) else {
            return false;
        };
        let existing = self.repositories.iter().position(|repo| &repo.uri == uri);
        if let Some(index) = existing {
            let old = &self.repositories[index];
            if !registration.focused
                && old.name == registration.name
                && old.branch == registration.branch
                && old.detail == registration.detail
                && (registration.pull_request_roots.is_none()
                    || old.pull_request_roots == registration.pull_request_roots)
            {
                return false;
            }
        }
        let last_opened = match existing {
            Some(index) if !registration.focused => self.repositories[index].last_opened,
            _ => now,
        };
        let pull_request_roots = registration.pull_request_roots.clone().or_else(|| {
            existing.and_then(|index| self.repositories[index].pull_request_roots.clone())
        });
        self.repositories.retain(|repo| &repo.uri != uri);
        self.repositories.push(RecentRepository {
            uri: uri.clone(),
            name: registration.name.clone(),
            detail: registration.detail.clone(),
            branch: registration.branch.clone(),
            pull_request_roots,
            last_opened,
        });
        self.repositories
            .sort_by(|a, b| b.last_opened.cmp(&a.last_opened).then(a.uri.cmp(&b.uri)));
        self.repositories.truncate(20);
        true
    }
    pub fn closed<'a>(&'a self, model: &Model) -> Vec<&'a RecentRepository> {
        self.repositories
            .iter()
            .filter(|repo| {
                !model
                    .entries
                    .values()
                    .any(|entry| entry.registration.uri.as_ref() == Some(&repo.uri))
            })
            .collect()
    }
}

pub fn pull_request_roots(model: &Model, history: &History) -> (Vec<String>, Vec<String>) {
    fn roots<'a>(
        uri: Option<&'a str>,
        known: Option<&'a [String]>,
    ) -> impl Iterator<Item = &'a str> {
        known
            .into_iter()
            .flatten()
            .map(String::as_str)
            .chain(uri.filter(|uri| known.is_none() && local_uri(uri)))
    }
    let open: BTreeSet<_> = model
        .entries
        .values()
        .flat_map(|entry| {
            roots(
                entry.registration.uri.as_deref(),
                entry.registration.pull_request_roots.as_deref(),
            )
        })
        .collect();
    let recent = history
        .closed(model)
        .into_iter()
        .flat_map(|entry| roots(Some(&entry.uri), entry.pull_request_roots.as_deref()));
    // Keep the scope comfortably below the outbound IPC frame limit.
    let mut bytes = 0;
    let combined: Vec<String> = open
        .iter()
        .copied()
        .chain(recent)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .take_while(|uri| {
            bytes += uri.len() + 3;
            bytes <= 320 * 1024
        })
        .map(str::to_owned)
        .collect();
    let open = combined
        .iter()
        .filter(|root| open.contains(root.as_str()))
        .cloned()
        .collect();
    (combined, open)
}

#[derive(Clone, Debug, Serialize)]
pub struct RepositoryRow {
    pub id: String,
    pub name: String,
    pub detail: String,
    pub branch: String,
    pub active: bool,
    pub changes: Option<u32>,
    #[serde(rename = "branchCount")]
    pub branch_count: Option<u32>,
    #[serde(rename = "lastOpened")]
    pub last_opened: Option<u64>,
}
#[derive(Clone, Debug, Serialize)]
pub struct Catalogue {
    pub open: Vec<RepositoryRow>,
    pub recent: Vec<RepositoryRow>,
    pub assigned_pull_request_count: Option<u32>,
}
pub fn display_text(value: &str, limit: usize) -> String {
    value
        .chars()
        .filter(|c| !c.is_control())
        .take(limit)
        .collect()
}
fn fallback_name(title: &str) -> &str {
    // Default Code titles may include an active file. This only simplifies a
    // display label; IDs and activation never depend on title parsing.
    let trimmed = title
        .strip_suffix(" - Visual Studio Code")
        .or_else(|| title.strip_suffix(" - Visual Studio Code - Insiders"));
    trimmed.map_or(title, |title| title.rsplit(" - ").next().unwrap_or(title))
}
fn workspace_title_name(title: &str) -> Option<&str> {
    let (label, suffix) = title.rsplit_once(" - Visual Studio Code")?;
    // Match the standard title and its built-in edition/accessibility suffixes.
    if !matches!(
        suffix,
        "" | " - Insiders" | " - Untracked" | " - Insiders - Untracked"
    ) {
        return None;
    }
    Some(label.rsplit(" - ").next().unwrap_or(label))
}

fn display_registration<'a>(
    model: &'a Model,
    window: &NativeWindow,
    windows: &[NativeWindow],
) -> Option<&'a Registration> {
    if let Some(entry) = model
        .entries
        .values()
        .find(|entry| entry.window.as_ref() == Some(&window.id))
    {
        return Some(&entry.registration);
    }
    // Recover display metadata before the first focus event. Never persist a title
    // match or use one to resolve the target of a checkout.
    let name = workspace_title_name(&window.title)?;
    if windows
        .iter()
        .any(|other| other.id != window.id && workspace_title_name(&other.title) == Some(name))
    {
        return None;
    }
    let mut matching = model
        .entries
        .values()
        .filter(|entry| entry.registration.name == name);
    let entry = matching.next()?;
    (entry
        .window
        .as_ref()
        .is_none_or(|id| !windows.iter().any(|window| &window.id == id))
        && matching.next().is_none())
    .then_some(&entry.registration)
}
fn pretty_path(detail: &str) -> String {
    let normalized = detail.replace('\\', "/");
    let candidate = if cfg!(windows)
        && normalized.starts_with('/')
        && normalized.as_bytes().get(2) == Some(&b':')
    {
        &normalized[1..]
    } else {
        &normalized
    };
    if let Some(home) = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }) {
        let home = home.to_string_lossy().replace('\\', "/");
        let same = if cfg!(windows) {
            candidate.to_lowercase().starts_with(&home.to_lowercase())
        } else {
            candidate.starts_with(&home)
        };
        if same
            && (candidate.len() == home.len()
                || candidate.as_bytes().get(home.len()) == Some(&b'/'))
        {
            return format!("~{}", &candidate[home.len()..]);
        }
    }
    candidate.to_string()
}
pub fn catalogue(model: &Model, history: &History, windows: &[NativeWindow]) -> Catalogue {
    let mut open: Vec<RepositoryRow> = windows
        .iter()
        .map(|window| {
            let registration = display_registration(model, window, windows);
            RepositoryRow {
                id: window.id.clone(),
                name: display_text(
                    registration.map_or(fallback_name(&window.title), |r| &r.name),
                    120,
                ),
                detail: display_text(&pretty_path(registration.map_or("", |r| &r.detail)), 300),
                branch: display_text(registration.map_or("", |r| &r.branch), 120),
                active: window.focused,
                changes: registration.and_then(|r| r.changes),
                branch_count: registration.and_then(|r| r.branch_count),
                last_opened: None,
            }
        })
        .collect();
    open.sort_by(|a, b| {
        b.active
            .cmp(&a.active)
            .then(a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then(a.id.cmp(&b.id))
    });
    let recent = history
        .closed(model)
        .into_iter()
        .map(|repo| RepositoryRow {
            id: repo.uri.clone(),
            name: display_text(&repo.name, 120),
            detail: display_text(&pretty_path(&repo.detail), 300),
            branch: display_text(&repo.branch, 120),
            active: false,
            changes: None,
            branch_count: None,
            last_opened: Some(repo.last_opened),
        })
        .collect();
    Catalogue {
        open,
        recent,
        assigned_pull_request_count: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn review_matches_encoded_folder_paths_and_rejects_sibling_clones() {
        let review = PullReview {
            id: "request".into(),
            uri: "file:///c%3A/Code/My%20Project".into(),
            roots: vec![],
            repository: "owner/repo".into(),
            number: 42,
        };
        let mut window = registration(false, 0);
        window.uri = Some("file:///c:/Code/My%20Project".into());
        assert!(review.matches(&window));
        if cfg!(windows) {
            window.uri = Some("file:///C:/code/my%20project".into());
            assert!(review.matches(&window));
        }
        window.uri = Some("file:///c:/Code/My%20Project-copy".into());
        assert!(!review.matches(&window));
    }
    #[test]
    fn branch_counts_are_independent_of_file_changes_and_preserve_zero() {
        let mut registration = registration(true, 100);
        registration.changes = Some(99);
        registration.branch_count = Some(3);
        let mut model = Model::default();
        model.register(1, registration.clone(), &windows(), 100);
        let rows = catalogue(&model, &History::default(), &windows());
        let row = rows.open.iter().find(|row| row.id == "1").unwrap();
        assert_eq!(row.branch_count, Some(3));
        assert_eq!(row.changes, Some(99));
        assert_eq!(serde_json::to_value(row).unwrap()["branchCount"], 3);
        registration.branch_count = Some(0);
        model.register(1, registration, &windows(), 100);
        assert_eq!(
            catalogue(&model, &History::default(), &windows()).open[0].branch_count,
            Some(0)
        );
    }
    fn registration(focused: bool, observed_at: u64) -> Registration {
        Registration {
            id: "abc".into(),
            name: "same".into(),
            detail: "/repo".into(),
            branch: "main".into(),
            uri: None,
            changes: None,
            branch_count: None,
            _assigned_pull_request_count: None,
            pull_requests: false,
            pull_request_roots: None,
            pull_request_handoff: false,
            focused,
            observed_at,
        }
    }
    fn windows() -> Vec<NativeWindow> {
        vec![
            NativeWindow {
                id: "1".into(),
                title: "same".into(),
                focused: true,
            },
            NativeWindow {
                id: "2".into(),
                title: "same".into(),
                focused: false,
            },
        ]
    }
    #[test]
    fn identical_titles_are_not_used_for_mapping() {
        let mut model = Model::default();
        model.register(1, registration(false, 100), &windows(), 100);
        assert!(model.entries[&1].window.is_none());
        model.register(1, registration(true, 100), &windows(), 100);
        assert_eq!(model.entries[&1].window.as_deref(), Some("1"));
    }
    #[test]
    fn unique_startup_title_recovers_metadata_without_authorizing_checkout() {
        let mut model = Model::default();
        let window = NativeWindow {
            id: "1".into(),
            title: "README.md - same - Visual Studio Code - Untracked".into(),
            focused: false,
        };
        let mut registration = registration(false, 0);
        registration.branch_count = Some(4);
        model.register(1, registration.clone(), std::slice::from_ref(&window), 100);
        let history = History::default();
        let rows = catalogue(&model, &history, std::slice::from_ref(&window));
        assert_eq!(rows.open[0].detail, "/repo");
        assert_eq!(rows.open[0].branch, "main");
        assert_eq!(rows.open[0].branch_count, Some(4));
        assert!(model.entries[&1].window.is_none());
        let duplicate = NativeWindow {
            id: "2".into(),
            ..window.clone()
        };
        assert!(catalogue(&model, &history, &[window.clone(), duplicate])
            .open
            .iter()
            .all(|row| row.detail.is_empty()));
        model.register(2, registration, std::slice::from_ref(&window), 100);
        assert!(catalogue(&model, &history, &[window]).open[0]
            .detail
            .is_empty());
    }
    #[test]
    fn delayed_focus_and_heartbeats_cannot_rebind() {
        let mut model = Model::default();
        model.register(1, registration(true, 100), &windows(), 2000);
        assert!(model.entries[&1].window.is_none());
        model.register(1, registration(false, 0), &windows(), 2000);
        assert!(model.entries[&1].window.is_none());
    }
    #[test]
    fn new_owner_evicts_previous_mapping_and_closed_handles_are_removed() {
        let mut model = Model::default();
        model.register(1, registration(true, 100), &windows(), 100);
        model.register(2, registration(true, 100), &windows(), 100);
        assert!(model.entries[&1].window.is_none());
        model.register(2, registration(false, 0), &[], 200);
        assert!(model.entries[&2].window.is_none());
    }
    #[test]
    fn display_labels_strip_controls_and_bound_length() {
        assert_eq!(display_text("a&b\n\t", 240), "a&b");
        assert_eq!(display_text(&"x".repeat(500), 240).len(), 240);
    }
    #[test]
    fn history_is_mru_unique_bounded_and_ignores_heartbeats() {
        let mut history = History::default();
        for number in 0..25 {
            let mut r = registration(true, number);
            r.uri = Some(format!("file:///repo{number}"));
            history.remember(&r, number);
        }
        assert_eq!(history.repositories.len(), 20);
        assert_eq!(history.repositories[0].uri, "file:///repo24");
        let mut r = registration(false, 0);
        r.uri = Some("file:///repo5".into());
        assert!(!history.remember(&r, 100));
        assert_eq!(history.repositories[0].uri, "file:///repo24");
        r.focused = true;
        history.remember(&r, 101);
        assert_eq!(history.repositories[0].uri, "file:///repo5");
        assert_eq!(history.repositories.len(), 20);
    }
    #[test]
    fn recent_excludes_open_even_before_handle_mapping_and_empty_windows() {
        let mut history = History::default();
        let mut model = Model::default();
        let mut r = registration(false, 0);
        assert!(!history.remember(&r, 1));
        r.uri = Some("file:///repo".into());
        history.remember(&r, 1);
        model.register(1, r, &windows(), 1);
        assert!(history.closed(&model).is_empty());
        model.entries.clear();
        assert_eq!(history.closed(&model).len(), 1);
        assert!(!reopenable("command://danger"));
        assert!(!reopenable("https://example.com"));
        assert!(reopenable("vscode-remote://ssh-remote+host/home/repo"));
    }
}
