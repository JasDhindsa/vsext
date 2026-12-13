use crate::model::{Model, NativeWindow, Registration};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Write},
    path::Path,
};

#[derive(Clone, Serialize, Deserialize)]
struct Binding {
    registration: String,
    uri: Option<String>,
    window: String,
}
#[derive(Default)]
pub struct Bindings {
    entries: Vec<Binding>,
}
impl Bindings {
    pub fn load(directory: &Path) -> Self {
        // macOS AX IDs are companion-local; only the stable Win32 IDs may persist.
        if !cfg!(windows) {
            return Self::default();
        }
        let read = || -> Option<Self> {
            let path = directory.join("window-bindings.json");
            if fs::symlink_metadata(&path).ok()?.file_type().is_symlink() {
                return None;
            }
            let mut bytes = Vec::new();
            fs::File::open(path)
                .ok()?
                .take(256 * 1024 + 1)
                .read_to_end(&mut bytes)
                .ok()?;
            if bytes.len() > 256 * 1024 {
                return None;
            }
            let entries: Vec<Binding> = serde_json::from_slice(&bytes).ok()?;
            Some(Self {
                entries: entries
                    .into_iter()
                    .filter(|b| {
                        b.registration.len() <= 128
                            && b.window.len() <= 128
                            && b.uri.as_ref().is_none_or(|uri| uri.len() <= 8192)
                    })
                    .take(256)
                    .collect(),
            })
        };
        read().unwrap_or_default()
    }
    pub fn find(&self, registration: &Registration, windows: &[NativeWindow]) -> Option<String> {
        if !cfg!(windows) {
            return None;
        }
        let alive = |b: &&Binding| windows.iter().any(|w| w.id == b.window);
        if let Some(binding) = self
            .entries
            .iter()
            .filter(alive)
            .find(|b| b.registration == registration.id)
        {
            return Some(binding.window.clone());
        }
        let uri = registration.uri.as_ref()?;
        let candidates: Vec<_> = self
            .entries
            .iter()
            .filter(alive)
            .filter(|b| b.uri.as_ref() == Some(uri))
            .collect();
        if candidates.len() == 1 {
            Some(candidates[0].window.clone())
        } else {
            None
        }
    }
    pub fn remember(
        &mut self,
        registration: &Registration,
        window: &str,
        windows: &[NativeWindow],
    ) -> bool {
        if !cfg!(windows) {
            return false;
        }
        self.entries
            .retain(|b| windows.iter().any(|w| w.id == b.window));
        if self.entries.iter().any(|b| {
            b.registration == registration.id && b.uri == registration.uri && b.window == window
        }) {
            return false;
        }
        self.entries
            .retain(|b| b.registration != registration.id && b.window != window);
        self.entries.push(Binding {
            registration: registration.id.clone(),
            uri: registration.uri.clone(),
            window: window.into(),
        });
        true
    }
    pub fn save(&self, directory: &Path) -> std::io::Result<()> {
        if !cfg!(windows) {
            return Ok(());
        }
        let pending = directory.join("window-bindings.pending");
        let _ = fs::remove_file(&pending);
        let mut file = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&pending)?;
        file.write_all(serde_json::to_string(&self.entries)?.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(pending, directory.join("window-bindings.json"))
    }
}
pub fn restore(
    model: &mut Model,
    connection: u64,
    registration: &Registration,
    window: Option<String>,
    windows: &[NativeWindow],
) {
    let Some(window) = window else {
        return;
    };
    if model
        .entries
        .get(&connection)
        .is_some_and(|entry| entry.window.is_some())
        || !windows.iter().any(|w| w.id == window)
        || model
            .entries
            .values()
            .any(|e| e.window.as_ref() == Some(&window))
    {
        return;
    }
    model.entries.insert(
        connection,
        crate::model::Entry {
            registration: registration.clone(),
            window: Some(window),
        },
    );
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    fn registration(id: &str) -> Registration {
        Registration {
            id: id.into(),
            name: "repo".into(),
            detail: "/repo".into(),
            branch: "main".into(),
            uri: Some("file:///repo".into()),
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
    fn retained_binding_restores_without_focus_and_rejects_closed_windows() {
        let windows = vec![NativeWindow {
            id: "123:456:789".into(),
            title: "repo".into(),
            focused: false,
        }];
        let mut cache = Bindings::default();
        let r = registration("client");
        cache.remember(&r, &windows[0].id, &windows);
        let mut model = Model::default();
        restore(&mut model, 1, &r, cache.find(&r, &windows), &windows);
        model.register(1, r.clone(), &windows, 100);
        assert_eq!(model.entries[&1].window.as_deref(), Some("123:456:789"));
        assert!(cache.find(&r, &[]).is_none());
        assert!(cache
            .find(&registration("reloaded-client"), &windows)
            .is_some());
    }
    #[test]
    fn a_reloaded_client_can_recover_an_initially_unmapped_connection() {
        let windows = vec![NativeWindow {
            id: "stable".into(),
            title: "repo".into(),
            focused: false,
        }];
        let mut cache = Bindings::default();
        let old = registration("old");
        let new = registration("new");
        cache.remember(&old, "stable", &windows);
        let mut model = Model::default();
        restore(&mut model, 1, &old, cache.find(&old, &windows), &windows);
        restore(&mut model, 2, &new, cache.find(&new, &windows), &windows);
        model.register(2, new.clone(), &windows, 100);
        assert!(
            model.entries[&2].window.is_none(),
            "Do not steal a live owner's handle"
        );
        model.entries.remove(&1);
        restore(&mut model, 2, &new, cache.find(&new, &windows), &windows);
        assert_eq!(model.entries[&2].window.as_deref(), Some("stable"));
    }
    #[test]
    fn duplicate_workspace_uris_are_never_guessed() {
        let windows = vec![
            NativeWindow {
                id: "one".into(),
                title: "repo".into(),
                focused: false,
            },
            NativeWindow {
                id: "two".into(),
                title: "repo".into(),
                focused: false,
            },
        ];
        let mut cache = Bindings::default();
        cache.remember(&registration("a"), "one", &windows);
        cache.remember(&registration("b"), "two", &windows);
        assert!(cache.find(&registration("new"), &windows).is_none());
    }
}
