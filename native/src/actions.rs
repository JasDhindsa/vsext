use crate::{
    library::{Group, Library, Workspace},
    popover::{line, semibold},
    theme::{BORDER, HOVER, MUTED, POPUP, TEXT, WARNING},
};
use eframe::egui::{self, vec2, Align2, Color32, FontId, Sense, Stroke};

#[derive(Clone)]
pub struct Target {
    pub workspace: Workspace,
    pub id: String,
    pub recent: bool,
    pub local: bool,
}
pub enum View {
    Repository(Target),
    Github(Target),
    Groups(Workspace),
    Workspace(usize),
    Edit(Option<usize>, Group),
    Delete(usize),
}
pub enum Action {
    Close,
    Navigate(View),
    Pin(Workspace),
    Reorder(crate::library::Reorder),
    Save(Option<usize>, Group),
    Remove(usize),
    Open(usize),
    Branches(Target, bool),
    External(Target, &'static str),
}

const WIDTH: f32 = 292.0;
fn item(ui: &mut egui::Ui, label: &str, hint: &str) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 29.0), Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    let painter = ui.painter();
    if r.hovered() || r.has_focus() {
        painter.rect_filled(rect, 6.0, HOVER);
    }
    let width = painter
        .text(
            rect.right_center() - vec2(9.0, 0.0),
            Align2::RIGHT_CENTER,
            hint,
            FontId::proportional(12.0),
            MUTED,
        )
        .width();
    line(
        painter,
        rect.left_center() + vec2(9.0, 0.0),
        label,
        FontId::proportional(13.0),
        TEXT,
        rect.width() - width - 27.0,
    );
    r
}
fn title(ui: &mut egui::Ui, label: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(WIDTH, 27.0), Sense::hover());
    line(
        ui.painter(),
        rect.left_center() + vec2(9.0, 0.0),
        label,
        semibold(14.0),
        TEXT,
        WIDTH - 18.0,
    );
    ui.add_space(3.0);
}
fn divider(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(WIDTH, 9.0), Sense::hover());
    ui.painter().hline(
        rect.shrink(8.0).x_range(),
        rect.center().y,
        Stroke::new(0.75_f32, BORDER),
    );
}
impl View {
    pub fn ui(
        &mut self,
        ctx: &egui::Context,
        library: &Library,
        choices: &[Workspace],
        error: Option<&str>,
    ) -> Option<Action> {
        let modal = egui::Modal::new(egui::Id::unique("workspace-actions"))
            .backdrop_color(Color32::from_black_alpha(92))
            .frame(
                egui::Frame::new()
                    .fill(POPUP)
                    .stroke(Stroke::new(1.0_f32, BORDER))
                    .corner_radius(10.0)
                    .inner_margin(10),
            )
            .show(ctx, |ui| {
                ui.set_width(WIDTH);
                if let Some(message) = error {
                    ui.label(egui::RichText::new(message).color(WARNING));
                }
                match self {
                    Self::Repository(t) => {
                        title(ui, &t.workspace.name);
                        let label = if library.pinned(&t.workspace.uri) {
                            "Unpin workspace"
                        } else {
                            "Pin workspace"
                        };
                        if item(ui, label, "").clicked() {
                            return Some(Action::Pin(t.workspace.clone()));
                        }
                        if item(ui, "Add to workspace", "›").clicked() {
                            return Some(Action::Navigate(Self::Groups(t.workspace.clone())));
                        }
                        if t.local {
                            divider(ui);
                            if item(ui, "Switch branch", "›").clicked() {
                                return Some(Action::Branches(t.clone(), false));
                            }
                            if item(ui, "Create branch…", "").clicked() {
                                return Some(Action::Branches(t.clone(), true));
                            }
                            divider(ui);
                            if item(ui, "Open in terminal", "").clicked() {
                                return Some(Action::External(t.clone(), "terminal"));
                            }
                            if item(ui, "Open on GitHub", "›").clicked() {
                                return Some(Action::Navigate(Self::Github(t.clone())));
                            }
                        }
                    }
                    Self::Github(t) => {
                        title(ui, "Open on GitHub");
                        for (label, action) in [
                            ("Repository", "githubRepository"),
                            ("Current branch", "githubBranch"),
                            ("Current pull request", "githubPull"),
                        ] {
                            if item(ui, label, "").clicked() {
                                return Some(Action::External(t.clone(), action));
                            }
                        }
                        divider(ui);
                        if item(ui, "←  Back", "").clicked() {
                            return Some(Action::Navigate(Self::Repository(t.clone())));
                        }
                    }
                    Self::Workspace(i) => {
                        let group = &library.groups[*i];
                        title(ui, &group.name);
                        if item(ui, "Open all", "").clicked() {
                            return Some(Action::Open(*i));
                        }
                        if item(ui, "Edit workspace…", "").clicked() {
                            return Some(Action::Navigate(Self::Edit(Some(*i), group.clone())));
                        }
                        divider(ui);
                        if item(ui, "Delete workspace…", "").clicked() {
                            return Some(Action::Navigate(Self::Delete(*i)));
                        }
                    }
                    Self::Groups(add) => {
                        title(ui, "Add to workspace");
                        if item(ui, "New workspace…", "+").clicked() {
                            return Some(Action::Navigate(Self::Edit(
                                None,
                                Group {
                                    name: String::new(),
                                    members: vec![add.clone()],
                                },
                            )));
                        }
                        if !library.groups.is_empty() {
                            divider(ui);
                        }
                        return egui::ScrollArea::vertical()
                            .id_salt("group-list")
                            .max_height(170.0)
                            .show(ui, |ui| {
                                for (i, g) in library.groups.iter().enumerate() {
                                    let added = g.members.iter().any(|w| w.matches(&add.uri));
                                    let row = item(ui, &g.name, if added { "Added" } else { "" });
                                    if !added && row.clicked() {
                                        let mut group = g.clone();
                                        group.members.push(add.clone());
                                        return Some(Action::Save(Some(i), group));
                                    }
                                }
                                None
                            })
                            .inner;
                    }
                    Self::Edit(index, group) => {
                        title(
                            ui,
                            if index.is_some() {
                                "Edit workspace"
                            } else {
                                "New workspace"
                            },
                        );
                        ui.add_sized(
                            [WIDTH, 28.0],
                            egui::TextEdit::singleline(&mut group.name)
                                .char_limit(64)
                                .hint_text("Workspace name")
                                .font(FontId::proportional(13.0)),
                        );
                        ui.add_space(4.0);
                        egui::ScrollArea::vertical()
                            .id_salt("group-members")
                            .max_height(125.0)
                            .show(ui, |ui| {
                                for workspace in choices {
                                    let selected =
                                        group.members.iter().any(|m| m.matches(&workspace.uri));
                                    if item(ui, &workspace.name, if selected { "✓" } else { "" })
                                        .on_hover_text(&workspace.uri)
                                        .clicked()
                                    {
                                        if selected {
                                            group.members.retain(|m| !m.matches(&workspace.uri))
                                        } else {
                                            group.members.push(workspace.clone())
                                        }
                                    }
                                }
                            });
                        divider(ui);
                        if item(
                            ui,
                            "Save workspace",
                            &format!("{} selected", group.members.len()),
                        )
                        .clicked()
                        {
                            return Some(Action::Save(*index, group.clone()));
                        }
                        if let Some(i) = index {
                            if item(ui, "Delete workspace…", "").clicked() {
                                return Some(Action::Navigate(Self::Delete(*i)));
                            }
                        }
                        if item(ui, "Cancel", "").clicked() {
                            return Some(Action::Close);
                        }
                    }
                    Self::Delete(i) => {
                        title(ui, &library.groups[*i].name);
                        ui.label(
                            egui::RichText::new("Only the saved workspace will be removed.")
                                .color(MUTED),
                        );
                        divider(ui);
                        if item(ui, "Delete workspace", "").clicked() {
                            return Some(Action::Remove(*i));
                        }
                        if item(ui, "Cancel", "").clicked() {
                            return Some(Action::Close);
                        }
                    }
                }
                None
            });
        if modal.should_close() {
            Some(Action::Close)
        } else {
            modal.inner
        }
    }
}
impl crate::Switcher {
    pub(crate) fn target(&self, recent: bool, id: &str) -> Result<Target, String> {
        let (mut workspace, allowed) = if recent {
            let history = self.library.with_saved(&self.history);
            let repo = history
                .repositories
                .iter()
                .find(|r| r.uri == id)
                .ok_or("This workspace is no longer available.")?;
            (
                Workspace::new(&repo.uri, &repo.name),
                repo.allows_local_git(),
            )
        } else {
            let r = &self
                .model
                .entries
                .values()
                .find(|e| e.window.as_deref() == Some(id))
                .ok_or("Focus this VS Code window once to link it.")?
                .registration;
            (
                Workspace::new(
                    r.uri.as_deref().ok_or("Save or open a folder first.")?,
                    &r.name,
                ),
                r.allows_local_git(),
            )
        };
        let local = allowed
            && workspace.uri.starts_with("file:///")
            && !workspace.uri.ends_with(".code-workspace");
        workspace.local_actions = local;
        Ok(Target {
            workspace,
            id: id.into(),
            recent,
            local,
        })
    }
    pub(crate) fn navigate(&mut self, view: View, ctx: &egui::Context) {
        self.status = None;
        self.settings = None;
        self.dialog_error = None;
        ctx.memory_mut(|memory| memory.surrender_focus(egui::Id::unique("workspace-search")));
        self.dialog = Some(view);
    }
    pub(crate) fn scan_status(&mut self) {
        if self.preview
            || self.scanning
            || self.last_scan.is_some_and(|t| t.elapsed().as_secs() < 5)
        {
            return;
        }
        self.last_scan = Some(std::time::Instant::now());
        self.scanning = true;
        self.scan += 1;
        let scan = self.scan;
        let sender = self.signal.clone();
        let mut work: Vec<_> = self
            .library
            .with_saved(&self.history)
            .closed(&self.model)
            .iter()
            .filter(|r| r.allows_local_git())
            .map(|r| Workspace::new(&r.uri, &r.name))
            .collect();
        for e in self.model.entries.values() {
            let r = &e.registration;
            if r.allows_local_git() && (!r.repository_actions || r.changes.is_none()) {
                if let Some(uri) = &r.uri {
                    work.push(Workspace::new(uri, &r.name));
                }
            }
        }
        std::thread::spawn(move || {
            let results = work
                .into_iter()
                .filter_map(|w| {
                    let status = crate::git_counts::Status::read(&w.local()?)?;
                    Some((w.uri, status))
                })
                .collect();
            let _ = sender.send_event(crate::AppEvent::WorkStatus(scan, results));
        });
    }
    fn open_group(&mut self, i: usize, ctx: &egui::Context) -> Result<(), String> {
        let peer = self.peer().cloned().ok_or("Open VS Code first.")?;
        self.opening.retain(|_, t| t.elapsed().as_secs() < 30);
        let mut opened = 0;
        let mut missing = 0;
        for workspace in &self.library.groups[i].members {
            if workspace.is_open(&self.model)
                || self.opening.keys().any(|key| workspace.matches(key))
            {
                continue;
            }
            if workspace.uri.starts_with("file:///")
                && !url::Url::parse(&workspace.uri)
                    .ok()
                    .and_then(|u| u.to_file_path().ok())
                    .is_some_and(|path| path.exists())
            {
                missing += 1;
                continue;
            }
            crate::ipc::send(
                &peer,
                &serde_json::json!({"type":"action","action":"openRecent","uri":workspace.uri}),
            );
            self.opening
                .insert(workspace.uri.clone(), std::time::Instant::now());
            opened += 1;
        }
        if missing > 0 {
            crate::ipc::send(
                &peer,
                &serde_json::json!({"type":"action","action":"notice","message":format!("Skipped {missing} missing workspace(s). Right-click the workspace to edit it.")}),
            );
        }
        if opened == 0 && missing == 0 {
            return Err("All repositories are already open or opening.".into());
        }
        self.popover.hide(ctx);
        self.dialog = None;
        Ok(())
    }
    pub(crate) fn handle_action(
        &mut self,
        action: Action,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        self.dialog_error = None;
        let mut next = self.library.clone();
        let mut expanded = None;
        match action {
            Action::Navigate(view) => {
                self.navigate(view, ctx);
                return Ok(());
            }
            Action::Close => {
                self.dialog = None;
                return Ok(());
            }
            Action::Open(i) => return self.open_group(i, ctx),
            Action::Pin(w) => next.toggle_pin(w),
            Action::Reorder(change) => next.reorder(change)?,
            Action::Save(index, group) => {
                expanded = Some(group.name.trim().to_owned());
                next.group(index, group)?;
            }
            Action::Remove(i) => {
                next.groups.remove(i);
            }
            Action::Branches(t, _) | Action::External(t, _)
                if !self
                    .target(t.recent, &t.id)?
                    .workspace
                    .matches(&t.workspace.uri) =>
            {
                return Err("The workspace changed. Reopen its menu.".into())
            }
            Action::Branches(t, create) => {
                self.dialog = None;
                self.open_branches(t.recent, &t.id, create, ctx);
                return Ok(());
            }
            Action::External(t, action) => {
                let directory = t
                    .workspace
                    .local()
                    .ok_or("This local folder is unavailable.")?;
                if !self.target(t.recent, &t.id)?.local {
                    return Err("This local folder is unavailable.".into());
                }
                if action == "terminal" {
                    crate::terminal::open(&directory)
                        .map_err(|error| format!("Could not open a terminal. {error}"))?;
                    self.popover.hide(ctx);
                    self.dialog = None;
                    return Ok(());
                }
                let (id, _) = self
                    .model
                    .entries
                    .iter()
                    .filter(|(id, e)| {
                        self.peers.contains_key(id)
                            && e.registration.repository_actions
                            && e.registration.pull_requests
                    })
                    .min_by_key(|(id, e)| {
                        (
                            e.registration
                                .uri
                                .as_deref()
                                .is_none_or(|uri| !t.workspace.matches(uri)),
                            Some(**id) != self.active_peer,
                        )
                    })
                    .ok_or("Reload a trusted local VS Code window to use this action.")?;
                crate::ipc::send(
                    &self.peers[id],
                    &serde_json::json!({"type":"action","action":action,"uri":t.workspace.uri}),
                );
                self.popover.hide(ctx);
                self.dialog = None;
                return Ok(());
            }
        }
        next.save(&self.runtime)?;
        self.library = next;
        self.refresh();
        self.dialog = None;
        if let Some(name) = expanded {
            self.popover.reveal_group(&self.catalogue, name);
            ctx.request_repaint();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn click(mut view: View, label: &str, button: egui::PointerButton) -> Action {
        let ctx = egui::Context::default();
        crate::popover::fonts(&ctx);
        ctx.global_style_mut(|s| s.spacing.item_spacing = vec2(0.0, 0.0));
        let repo = Workspace::new("file:///repo", "Repository A");
        let lib = Library {
            pins: vec![],
            groups: vec![Group {
                name: "Team".into(),
                members: vec![repo.clone()],
            }],
        };
        let mut frame = |events| {
            let mut action = None;
            let output = crate::test_frame(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(392.0, 334.0),
                    )),
                    events,
                    ..Default::default()
                },
                |root| {
                    action = view.ui(root.ctx(), &lib, std::slice::from_ref(&repo), None);
                },
            );
            (action, output)
        };
        frame(vec![]);
        frame(vec![]);
        let shapes = frame(vec![]).1.shapes;
        let pos = shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(text) if text.galley.text() == label => {
                    Some(text.pos + vec2(5.0, 6.0))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing {label}"));
        assert!(pos.y > 0.0 && pos.y < 334.0);
        let mut events = vec![egui::Event::PointerMoved(pos)];
        for pressed in [true, false] {
            events.push(egui::Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
        frame(events)
            .0
            .unwrap_or_else(|| panic!("Click on {label} did not dispatch"))
    }
    #[test]
    fn actions_and_group_editor_dispatch_from_the_compact_panel() {
        use egui::PointerButton::Primary;
        let target = Target {
            workspace: Workspace::new("file:///repo", "Repo"),
            id: "1".into(),
            recent: false,
            local: true,
        };
        let menu = || View::Repository(target.clone());
        assert!(matches!(
            click(menu(), "Pin workspace", Primary),
            Action::Pin(_)
        ));
        assert!(matches!(
            click(menu(), "Add to workspace", Primary),
            Action::Navigate(View::Groups(_))
        ));
        assert!(matches!(
            click(menu(), "Switch branch", Primary),
            Action::Branches(_, false)
        ));
        assert!(matches!(
            click(menu(), "Create branch…", Primary),
            Action::Branches(_, true)
        ));
        assert!(matches!(
            click(menu(), "Open in terminal", Primary),
            Action::External(_, "terminal")
        ));
        assert!(matches!(
            click(menu(), "Open on GitHub", Primary),
            Action::Navigate(View::Github(_))
        ));
        assert!(matches!(
            click(View::Github(target), "Current pull request", Primary),
            Action::External(_, "githubPull")
        ));
        assert!(matches!(
            click(View::Workspace(0), "Open all", Primary),
            Action::Open(0)
        ));
        assert!(matches!(
            click(View::Workspace(0), "Edit workspace…", Primary),
            Action::Navigate(View::Edit(Some(0), _))
        ));
        assert!(matches!(
            click(
                View::Edit(Some(0), Group::default()),
                "Delete workspace…",
                Primary
            ),
            Action::Navigate(View::Delete(0))
        ));
    }
}
