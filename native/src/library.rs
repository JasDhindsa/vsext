use crate::model::{reopenable, same_folder, History, Model, RecentRepository};
use serde::{Deserialize, Serialize};
use std::{fs, io::Read, path::Path};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Workspace {
    pub uri: String,
    pub name: String,
    #[serde(default)]
    pub local_actions: bool,
}
impl Workspace {
    pub fn new(uri: &str, name: &str) -> Self {
        Self {
            uri: uri.into(),
            name: name.into(),
            local_actions: false,
        }
    }
    pub fn matches(&self, uri: &str) -> bool {
        same_folder(&self.uri, uri)
    }
    pub fn is_open(&self, model: &Model) -> bool {
        model.entries.values().any(|e| {
            e.registration
                .uri
                .as_deref()
                .is_some_and(|uri| self.matches(uri))
        })
    }
    pub fn local(&self) -> Option<std::path::PathBuf> {
        let url = url::Url::parse(&self.uri).ok()?;
        if !self.uri.starts_with("file:///") || url.host_str().is_some() {
            return None;
        }
        let path = url.to_file_path().ok()?;
        (path.is_absolute() && path.is_dir()).then_some(path)
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Group {
    pub name: String,
    pub members: Vec<Workspace>,
}
#[derive(Clone, Default, Serialize, Deserialize, Debug, PartialEq, Eq)]
pub struct Library {
    pub pins: Vec<Workspace>,
    pub groups: Vec<Group>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum List {
    Pins,
    Groups,
    Members(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reorder {
    pub list: List,
    pub from: usize,
    pub to: usize,
}

impl Library {
    pub fn reorder(&mut self, change: Reorder) -> Result<(), String> {
        fn apply<T>(items: &mut [T], from: usize, to: usize) -> Result<(), String> {
            if from >= items.len() || to >= items.len() {
                return Err("The list has changed. Try dragging again.".into());
            }
            if from < to {
                items[from..=to].rotate_left(1)
            } else {
                items[to..=from].rotate_right(1)
            }
            Ok(())
        }
        let Reorder { list, from, to } = change;
        match list {
            List::Pins => apply(&mut self.pins, from, to),
            List::Groups => apply(&mut self.groups, from, to),
            List::Members(i) => apply(
                &mut self
                    .groups
                    .get_mut(i)
                    .ok_or("Workspace no longer exists.")?
                    .members,
                from,
                to,
            ),
        }
    }
    pub fn pin_order(&self, uri: &str) -> Option<usize> {
        self.pins.iter().position(|p| p.matches(uri))
    }

    pub fn load(dir: &Path) -> Self {
        let path = dir.join("library.json");
        let read = || -> Option<Self> {
            let meta = fs::symlink_metadata(&path).ok()?;
            if !meta.is_file() || meta.len() > 4 * 1024 * 1024 {
                return None;
            }
            let library: Self =
                serde_json::from_reader(fs::File::open(path).ok()?.take(4 * 1024 * 1024)).ok()?;
            library.valid().then_some(library)
        };
        read().unwrap_or_default()
    }
    fn valid(&self) -> bool {
        self.groups.iter().all(|g| {
            !g.members.is_empty()
                && !g.name.trim().is_empty()
                && g.name.chars().count() <= 64
                && !g.name.chars().any(char::is_control)
        }) && self
            .pins
            .iter()
            .chain(self.groups.iter().flat_map(|g| &g.members))
            .all(|repo| reopenable(&repo.uri) && repo.uri.len() <= 8192 && repo.name.len() <= 1024)
    }
    pub fn save(&self, dir: &Path) -> Result<(), String> {
        if !self.valid() || serde_json::to_vec(self).map_or(true, |v| v.len() > 4 * 1024 * 1024) {
            return Err("Check the group name and number of saved workspaces.".into());
        }
        crate::history::save_json(dir, "library", self)
            .map_err(|_| "Could not save pins and groups.".into())
    }
    pub fn pinned(&self, uri: &str) -> bool {
        self.pin_order(uri).is_some()
    }
    pub fn toggle_pin(&mut self, repo: Workspace) {
        if self.pinned(&repo.uri) {
            self.pins.retain(|p| !p.matches(&repo.uri))
        } else {
            self.pins.push(repo)
        }
    }
    pub fn group(&mut self, index: Option<usize>, mut group: Group) -> Result<(), String> {
        group.name = group.name.trim().to_owned();
        if group.name.is_empty() || group.members.is_empty() {
            return Err("Enter a name and select at least one repository.".into());
        }
        if self
            .groups
            .iter()
            .enumerate()
            .any(|(i, g)| Some(i) != index && g.name.to_lowercase() == group.name.to_lowercase())
        {
            return Err("That workspace name is in use.".into());
        }
        if let Some(i) = index {
            self.groups[i] = group
        } else {
            self.groups.push(group)
        }
        Ok(())
    }
    pub fn update_saved(&mut self, registration: &crate::model::Registration) -> bool {
        let Some(uri) = &registration.uri else {
            return false;
        };
        let allowed = registration.allows_local_git()
            && uri.starts_with("file:///")
            && !uri.ends_with(".code-workspace");
        let mut changed = false;
        for workspace in self
            .pins
            .iter_mut()
            .chain(self.groups.iter_mut().flat_map(|g| &mut g.members))
        {
            if workspace.matches(uri)
                && (workspace.local_actions != allowed || workspace.name != registration.name)
            {
                workspace.local_actions = allowed;
                workspace.name = registration.name.clone();
                changed = true;
            }
        }
        changed
    }
    pub fn populate_groups(&self, model: &Model, catalogue: &mut crate::model::Catalogue) {
        // Resolve open actions only from verified window bindings. A saved
        // URI remains usable if the repository has aged out of Recent.
        catalogue.groups = self
            .groups
            .iter()
            .map(|group| {
                let members = group
                    .members
                    .iter()
                    .map(|workspace| {
                        let open = catalogue.open.iter().find(|row| {
                            model.entries.values().any(|e| {
                                e.window.as_ref() == Some(&row.id)
                                    && e.registration
                                        .uri
                                        .as_deref()
                                        .is_some_and(|u| workspace.matches(u))
                            })
                        });
                        open.or_else(|| catalogue.recent.iter().find(|r| workspace.matches(&r.id)))
                            .cloned()
                            .unwrap_or_else(|| crate::model::RepositoryRow {
                                id: workspace.uri.clone(),
                                name: crate::model::display_text(&workspace.name, 120),
                                detail: workspace.uri.clone(),
                                branch: String::new(),
                                changes: None,
                                tracking: None,
                                active: false,
                                branch_count: None,
                                pin_order: None,
                                last_opened: Some(0),
                            })
                    })
                    .collect();
                crate::model::SavedGroup {
                    name: group.name.clone(),
                    members,
                }
            })
            .collect();
        catalogue
            .recent
            .retain(|row| row.pin_order.is_some() || row.last_opened != Some(0));
    }
    pub fn with_saved(&self, history: &History) -> History {
        let mut repositories = history.repositories.clone();
        for pin in self
            .pins
            .iter()
            .chain(self.groups.iter().flat_map(|g| &g.members))
        {
            if !repositories.iter().any(|r| pin.matches(&r.uri)) {
                repositories.push(RecentRepository {
                    uri: pin.uri.clone(),
                    name: pin.name.clone(),
                    detail: url::Url::parse(&pin.uri)
                        .ok()
                        .and_then(|u| u.to_file_path().ok())
                        .map(|p| p.display().to_string())
                        .unwrap_or_else(|| pin.uri.clone()),
                    branch: String::new(),
                    last_opened: 0,
                    pull_request_roots: pin.local_actions.then(|| vec![pin.uri.clone()]),
                });
            }
        }
        History { repositories }
    }
    pub fn choices(&self, model: &Model, history: &History) -> Vec<Workspace> {
        let mut choices = Vec::new();
        for repo in model
            .entries
            .values()
            .filter_map(|e| {
                let mut w = Workspace::new(e.registration.uri.as_ref()?, &e.registration.name);
                w.local_actions = e.registration.allows_local_git();
                Some(w)
            })
            .chain(history.repositories.iter().map(|r| {
                let mut w = Workspace::new(&r.uri, &r.name);
                w.local_actions = r.allows_local_git();
                w
            }))
            .chain(self.pins.iter().cloned())
            .chain(self.groups.iter().flat_map(|g| g.members.iter().cloned()))
        {
            if !choices.iter().any(|p: &Workspace| p.matches(&repo.uri)) {
                choices.push(repo)
            }
        }
        choices.sort_by_key(|r| r.name.to_lowercase());
        choices
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn moves_persist_and_bad_indices_dont_change_the_library() {
        let dir = std::env::temp_dir().join(format!("switcher-order-{}", rand::random::<u64>()));
        fs::create_dir(&dir).unwrap();
        let repos: Vec<_> = ["a", "b", "c"]
            .into_iter()
            .map(|n| Workspace::new(&format!("file:///{n}"), n))
            .collect();
        let mut lib = Library {
            pins: repos.clone(),
            groups: ["One", "Two"]
                .into_iter()
                .map(|n| Group {
                    name: n.into(),
                    members: repos.clone(),
                })
                .collect(),
        };
        for (list, from, to) in [
            (List::Groups, 1, 0),
            (List::Members(0), 0, 2),
            (List::Pins, 2, 0),
        ] {
            lib.reorder(Reorder { list, from, to }).unwrap();
        }
        assert_eq!(lib.pins[0].name, "c");
        assert_eq!(lib.groups[0].name, "Two");
        assert_eq!(lib.groups[0].members[2].name, "a");
        assert_eq!(lib.groups[1].members[0].name, "a");
        lib.save(&dir).unwrap();
        assert!(lib
            .reorder(Reorder {
                list: List::Pins,
                from: 0,
                to: 3
            })
            .is_err());
        assert_eq!(lib, Library::load(&dir));
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn pins_and_groups_survive_history_clear_and_avoid_duplicate_windows() {
        let dir = std::env::temp_dir().join(format!("switcher-library-{}", rand::random::<u64>()));
        fs::create_dir(&dir).unwrap();
        let repo = Workspace::new("file:///project", "project");
        let mut lib = Library::default();
        lib.toggle_pin(repo.clone());
        let group = Group {
            name: "Work".into(),
            members: vec![repo.clone()],
        };
        lib.group(None, group.clone()).unwrap();
        assert!(lib.group(None, group).is_err());
        lib.save(&dir).unwrap();
        assert_eq!(lib, Library::load(&dir));
        let mut model = Model::default();
        let r=serde_json::from_str(r#"{"id":"a","name":"project","branch":"main","detail":"","uri":"file:///project","observedAt":0,"focused":false}"#).unwrap();
        let history = History::default();
        assert_eq!(lib.with_saved(&history).closed(&model).len(), 1);
        model.register(1, r, &[], 0);
        assert!(repo.is_open(&model));
        assert!(lib.with_saved(&history).closed(&model).is_empty());
        assert_eq!(lib.choices(&model, &history).len(), 1);
        lib.toggle_pin(repo);
        model.entries.clear();
        let mut data = crate::model::catalogue(&model, &lib.with_saved(&history), &[]);
        lib.populate_groups(&model, &mut data);
        assert!(data.recent.is_empty());
        assert_eq!(data.groups[0].members[0].id, "file:///project");
        assert!(lib.pins.is_empty());
        assert_eq!(lib.groups.len(), 1);
        fs::remove_dir_all(dir).unwrap();
    }
}
