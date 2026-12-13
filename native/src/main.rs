#![cfg_attr(windows, windows_subsystem = "windows")]
mod actions;
mod bindings;
mod branch_menu;
mod branches;
mod git_counts;
mod history;
mod ipc;
mod library;
mod model;
mod platform;
mod popover;
mod pull_panel;
mod pull_requests;
mod shortcut;
mod terminal;
mod theme;

use eframe::egui;
use ipc::Peer;
use library::Library;
use model::{Catalogue, History, Model, PullReview, Registration, RepositoryRow};
use platform::{NativePlatform, WindowPlatform};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{mpsc, Arc, OnceLock},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tray_icon::{
    menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem},
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
};

#[derive(Clone, Debug)]
pub enum AppEvent {
    Register(u64, Registration, Peer),
    Disconnected(u64),
    Menu(MenuId),
    Restart,
    List(u64, Peer),
    Select(String, String, Peer),
    ClearHistory,
    PullSessionChanged(u64),
    PullCount(u64, u64, Option<u32>),
    PullPage(u64, pull_panel::Page),
    PullReview(u64, PullReview),
    CancelPullReview(u64, String),
    Show(Option<[f32; 2]>, bool),
    ShowSettings([f32; 2]),
    Shortcut(u32),
    WorkStatus(u64, Vec<(String, git_counts::Status)>),
    LocalGit(PathBuf, git_counts::GitMetadata),
    BranchesLoaded(u64, Result<branches::Snapshot, String>),
    BranchCheckedOut(u64, String, Result<(), branches::CheckoutError>),
}
#[derive(Clone)]
pub struct AppSender {
    tx: mpsc::SyncSender<AppEvent>,
    ui_thread: std::thread::ThreadId,
    wake: Arc<OnceLock<egui::Context>>,
}
impl AppSender {
    pub fn send_event(&self, event: AppEvent) -> Result<(), std::io::Error> {
        // Readers apply backpressure when the GUI is busy. A tray callback
        // runs on the GUI thread itself and must never block on that queue.
        if std::thread::current().id() == self.ui_thread {
            self.tx
                .try_send(event)
                .map_err(|_| std::io::Error::from(std::io::ErrorKind::WouldBlock))?;
        } else {
            self.tx.send(event).map_err(|_| {
                std::io::Error::new(
                    std::io::ErrorKind::BrokenPipe,
                    "Companion event loop closed",
                )
            })?;
        }
        self.repaint();
        Ok(())
    }
    fn repaint(&self) {
        // eframe wakes hidden windows for logic and coalesces pending requests.
        if let Some(ctx) = self.wake.get() {
            ctx.request_repaint();
        }
    }
}
#[derive(Clone, Copy)]
enum Action {
    Search,
    ClearHistory,
    Restart,
    Settings,
    Permissions,
    Quit,
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
fn tray_icon() -> Icon {
    #[cfg(target_os = "macos")]
    let png = include_bytes!("../icons/template.png");
    #[cfg(not(target_os = "macos"))]
    let png = include_bytes!("../icons/tray.png");
    let image = eframe::icon_data::from_png_bytes(png).expect("valid tray image");
    Icon::from_rgba(image.rgba, image.width, image.height).expect("valid tray icon")
}
fn settings_menu() -> (Menu, HashMap<MenuId, Action>) {
    let menu = Menu::new();
    let mut actions = HashMap::new();
    for (label, action) in [
        ("Search workspaces…", Action::Search),
        ("Extension settings", Action::Settings),
        ("Clear recent workspaces", Action::ClearHistory),
        ("Accessibility settings", Action::Permissions),
        ("Restart companion", Action::Restart),
        ("Quit", Action::Quit),
    ] {
        if cfg!(windows) && matches!(action, Action::Permissions) {
            continue;
        }
        if matches!(action, Action::Quit) {
            let _ = menu.append(&PredefinedMenuItem::separator());
        }
        let item = MenuItem::new(label, true, None);
        actions.insert(item.id().clone(), action);
        let _ = menu.append(&item);
    }
    (menu, actions)
}
struct Switcher {
    runtime: PathBuf,
    platform: NativePlatform,
    model: Model,
    history: History,
    library: Library,
    dialog: Option<actions::View>,
    dialog_error: Option<String>,
    work_status: HashMap<String, git_counts::Status>,
    scan: u64,
    last_scan: Option<Instant>,
    scanning: bool,
    opening: HashMap<String, Instant>,
    bindings: bindings::Bindings,
    branch_counts: git_counts::Counts,
    branch_menu: Option<branch_menu::BranchMenu>,
    branch_request: u64,
    checkout_busy: bool,
    peers: HashMap<u64, Peer>,
    active_peer: Option<u64>,
    pull_roots: Vec<String>,
    open_pull_roots: Vec<String>,
    pending_pull_reviews: HashMap<String, (u64, PullReview, Instant)>,
    pull_provider: Option<u64>,
    pull_revision: u64,
    catalogue: Catalogue,
    popover: popover::Popover,
    status: Option<String>,
    last_empty: Instant,
    rx: mpsc::Receiver<AppEvent>,
    actions: HashMap<MenuId, Action>,
    _tray: TrayIcon,
    quitting: bool,
    preview: bool,
    settings: Option<egui::Pos2>,
    shortcut: shortcut::Shortcut,
    signal: AppSender,
}
impl Switcher {
    fn new(
        cc: &eframe::CreationContext<'_>,
        runtime: PathBuf,
        rx: mpsc::Receiver<AppEvent>,
        sender: AppSender,
        preview: bool,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        #[cfg(windows)]
        NativePlatform::hide_system_border(cc);
        popover::fonts(&cc.egui_ctx);
        let mut style = (*cc.egui_ctx.global_style()).clone();
        style.visuals = theme::visuals();
        style.spacing.item_spacing = egui::vec2(0.0, 0.0);
        style.spacing.scroll = egui::style::ScrollStyle::thin();
        style
            .text_styles
            .insert(egui::TextStyle::Body, egui::FontId::proportional(12.0));
        style
            .text_styles
            .insert(egui::TextStyle::Button, egui::FontId::proportional(12.0));
        style
            .text_styles
            .insert(egui::TextStyle::Small, egui::FontId::proportional(11.0));
        cc.egui_ctx.set_global_style(style);
        sender
            .wake
            .set(cc.egui_ctx.clone())
            .map_err(|_| "Duplicate UI context")?;
        let (menu, actions) = settings_menu();
        let proxy = sender.clone();
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            let _ = proxy.send_event(AppEvent::Menu(event.id));
        }));
        let tray_sender = sender.clone();
        TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
            if let TrayIconEvent::Click {
                button,
                button_state: MouseButtonState::Up,
                rect,
                ..
            } = event
            {
                if button == MouseButton::Left
                    || (cfg!(target_os = "macos") && button == MouseButton::Right)
                {
                    let anchor = [
                        rect.position.x as f32 + rect.size.width as f32 / 2.0,
                        rect.position.y as f32,
                    ];
                    let _ = tray_sender.send_event(if button == MouseButton::Right {
                        AppEvent::ShowSettings(anchor)
                    } else {
                        AppEvent::Show(Some(anchor), true)
                    });
                }
            }
        }));
        let mut builder = TrayIconBuilder::new()
            .with_tooltip("Workspace Switcher")
            .with_icon(tray_icon())
            .with_icon_as_template(cfg!(target_os = "macos"))
            .with_menu_on_left_click(false);
        if cfg!(windows) {
            builder = builder.with_menu(Box::new(menu));
        }
        let tray = builder.build()?;
        let history = history::load(&runtime);
        let bindings = bindings::Bindings::load(&runtime);
        let mut app = Self {
            library: Library::load(&runtime),
            dialog: None,
            dialog_error: None,
            work_status: HashMap::new(),
            scan: 0,
            last_scan: None,
            scanning: false,
            opening: HashMap::new(),
            runtime,
            platform: NativePlatform::new(),
            model: Model::default(),
            history,
            bindings,
            branch_counts: git_counts::Counts::default(),
            branch_menu: None,
            branch_request: 0,
            checkout_busy: false,
            peers: HashMap::new(),
            active_peer: None,
            pull_roots: vec![],
            open_pull_roots: vec![],
            pending_pull_reviews: HashMap::new(),
            pull_provider: None,
            pull_revision: 0,
            catalogue: Catalogue {
                groups: vec![],
                open: vec![],
                recent: vec![],
                assigned_pull_request_count: None,
            },
            popover: popover::Popover::default(),
            status: None,
            last_empty: Instant::now(),
            rx,
            actions,
            _tray: tray,
            quitting: false,
            preview,
            settings: None,
            shortcut: shortcut::Shortcut::new(sender.clone()),
            signal: sender,
        };
        app.refresh();
        if preview {
            app.catalogue = preview_catalogue();
            app.popover.show(&cc.egui_ctx, &app.catalogue, None, true);
        }
        Ok(app)
    }
    fn refresh(&mut self) {
        if self.preview {
            return;
        }
        let visible_history = self.library.with_saved(&self.history);
        let previous_count = self.catalogue.assigned_pull_request_count;
        match self.platform.discover() {
            Ok(mut windows) => {
                if !windows.iter().any(|window| window.focused) {
                    if let Some(id) = self
                        .active_peer
                        .and_then(|peer| self.model.entries.get(&peer))
                        .and_then(|entry| entry.window.as_ref())
                    {
                        if let Some(window) = windows.iter_mut().find(|window| &window.id == id) {
                            window.focused = true;
                        }
                    }
                }
                self.catalogue = model::catalogue(&self.model, &visible_history, &windows);
            }
            Err(error) => {
                self.status = Some(error);
                self.catalogue = model::catalogue(&self.model, &visible_history, &[]);
            }
        }
        for row in &mut self.catalogue.recent {
            row.pin_order = self.library.pin_order(&row.id);
            if let Some(status) = self.work_status.get(&row.id) {
                row.changes = Some(u32::from(status.dirty));
                row.tracking = status.tracking;
                row.branch = status.branch.clone().unwrap_or_default();
            }
        }
        for row in &mut self.catalogue.open {
            if let Some(r) = self
                .model
                .entries
                .values()
                .find(|e| e.window.as_ref() == Some(&row.id))
                .map(|e| &e.registration)
            {
                if let Some(uri) = &r.uri {
                    row.pin_order = self.library.pin_order(uri);
                    if let Some(status) = self.work_status.get(uri) {
                        row.changes.get_or_insert(u32::from(status.dirty));
                        if !r.repository_actions && status.branch.as_deref() == Some(&row.branch) {
                            row.tracking = status.tracking;
                        }
                    }
                }
            }
        }
        self.library
            .populate_groups(&self.model, &mut self.catalogue);
        let (roots, open_roots) = model::pull_request_roots(&self.model, &self.history);
        self.open_pull_roots = open_roots;
        let provider = self
            .model
            .entries
            .iter()
            .filter(|(id, entry)| {
                self.peers.contains_key(id)
                    && entry.registration.pull_requests
                    && entry.registration.pull_request_roots.is_some()
            })
            .min_by_key(|(id, e)| {
                (
                    !e.registration.review_requests,
                    !e.registration.pull_panel,
                    **id,
                )
            })
            .map(|(&id, _)| id);
        if roots != self.pull_roots || provider != self.pull_provider {
            self.pull_roots = roots;
            self.pull_provider = provider;
            self.invalidate_pulls();
        } else {
            self.catalogue.assigned_pull_request_count = previous_count;
            // Registrations include a heartbeat even when the tray is hidden.
            if self.panel_ready() && self.popover.pulls.needs_refresh() {
                self.request_pulls();
            }
        }
    }
    fn panel_ready(&self) -> bool {
        self.pull_provider
            .and_then(|id| self.model.entries.get(&id))
            .is_some_and(|e| e.registration.pull_panel)
    }
    fn invalidate_pulls(&mut self) {
        self.catalogue.assigned_pull_request_count = None;
        self.popover.pull_refresh_started = None;
        self.popover.pulls = Default::default();
        self.request_pulls();
        if self.popover.showing_pulls && !self.panel_ready() {
            self.popover.pulls.notice =
                Some("Reload a trusted local VS Code window to load PRs.".into());
        }
    }
    fn request_pulls(&mut self) {
        self.pull_revision += 1;
        if let Some(peer) = self.pull_provider.and_then(|id| self.peers.get(&id)) {
            if self.panel_ready() {
                let request = self.popover.pulls.start();
                ipc::send(
                    peer,
                    &serde_json::json!({"type":"action","action":"loadPullPanel","requestId":request}),
                );
            } else {
                // Older windows can provide the count until a panel-capable window connects.
                ipc::action(peer, "pullRequestScopeChanged");
            }
        }
    }
    fn peer(&self) -> Option<&Peer> {
        self.active_peer
            .and_then(|id| self.peers.get(&id))
            .or_else(|| self.peers.values().next())
    }
    fn branch_directory(&self, recent: bool, id: &str) -> Option<PathBuf> {
        self.target(recent, id)
            .ok()
            .filter(|t| t.local)?
            .workspace
            .local()
    }
    fn open_branches(&mut self, recent: bool, id: &str, creating: bool, ctx: &egui::Context) {
        self.status = None;
        ctx.memory_mut(|memory| memory.surrender_focus(egui::Id::unique("workspace-search")));
        self.branch_request += 1;
        let request = self.branch_request;
        let path = self.branch_directory(recent, id);
        let unlinked = !recent
            && !self
                .model
                .entries
                .values()
                .any(|entry| entry.window.as_deref() == Some(id));
        let name = self
            .catalogue
            .open
            .iter()
            .chain(&self.catalogue.recent)
            .chain(self.catalogue.groups.iter().flat_map(|g| &g.members))
            .find(|row| row.id == id)
            .map(|row| row.name.clone())
            .unwrap_or_default();
        self.settings = None;
        self.branch_menu = Some(branch_menu::BranchMenu {
            request,
            window: id.into(),
            recent,
            path: path.clone(),
            name,
            creating,
            filter: String::new(),
            focus_filter: true,
            snapshot: None,
            error: path.is_none().then(|| {
                if unlinked {
                    "Open the workspace once to link its window, then try again.".into()
                } else {
                    "Branch switching requires a local repository folder.".into()
                }
            }),
            busy: self.checkout_busy,
            visible: true,
        });
        if let Some(path) = path {
            let sender = self.signal.clone();
            std::thread::spawn(move || {
                let result = branches::snapshot(&path);
                let _ = sender.send_event(AppEvent::BranchesLoaded(request, result));
            });
        }
    }
    fn checkout_branch(&mut self, branch: String) {
        if self.checkout_busy {
            return;
        }
        let Some(menu) = &self.branch_menu else {
            return;
        };
        if menu.busy {
            return;
        }
        let Some(path) = menu.path.clone() else {
            return;
        };
        let request = menu.request;
        let creating = menu.creating;
        let linked = self.branch_directory(menu.recent, &menu.window).as_ref() == Some(&path);
        let live = menu.recent
            || self
                .platform
                .discover()
                .is_ok_and(|windows| windows.iter().any(|window| window.id == menu.window));
        let menu = self.branch_menu.as_mut().unwrap();
        if !linked || !live {
            menu.error = Some(
                "This repository window has changed or closed. Reopen its branch menu.".into(),
            );
            return;
        }
        menu.busy = true;
        self.checkout_busy = true;
        menu.error = None;
        let sender = self.signal.clone();
        std::thread::spawn(move || {
            let result = if creating {
                branches::create(&path, &branch)
            } else {
                branches::checkout(&path, &branch)
            };
            let _ = sender.send_event(AppEvent::BranchCheckedOut(request, branch, result));
        });
    }
    fn open_pull_requests(&mut self) {
        self.settings = None;
        self.status = None;
        self.popover.showing_pulls = true;
        self.popover.pulls.open();
        if !self.panel_ready() {
            self.popover.pulls.notice =
                Some("Reload a trusted local VS Code window to load PRs.".into());
        } else if self.popover.pulls.needs_refresh() {
            self.request_pulls();
        }
    }
    fn panel_action(&mut self, kind: &str, key: &str, ctx: &egui::Context) {
        if !self.popover.showing_pulls && !self.popover.searching_pulls() {
            return;
        }
        let panel = &self.popover.pulls;
        let Some(id) = self.pull_provider else { return };
        let Some(peer) = self.peers.get(&id) else {
            return;
        };
        if kind == "signInPulls" {
            if let Some(window) = self
                .model
                .entries
                .get(&id)
                .and_then(|e| e.window.as_deref())
            {
                let _ = self.platform.focus(window);
            }
            ipc::action(peer, kind);
        } else if let Some(row) = panel.rows.iter().find(|r| r.key() == key) {
            ipc::send(
                peer,
                &serde_json::json!({"type":"action","action":kind,"pull":{"repository":row.repository,"number":row.number}}),
            );
        } else {
            return;
        }
        self.popover.hide(ctx);
    }
    fn route_pull_review(&mut self, requester: u64, review: PullReview) {
        let Some(peer) = self.peers.get(&requester).cloned() else {
            return;
        };
        if !self.model.entries.get(&requester).is_some_and(|entry| {
            entry.registration.pull_requests && entry.registration.pull_request_handoff
        }) || !(self.pull_roots.contains(&review.uri)
            || review
                .roots
                .iter()
                .any(|root| self.pull_roots.contains(root)))
        {
            ipc::send(
                &peer,
                &serde_json::json!({"type":"action","action":"notice",
                "message":"This repository is no longer in Open or Recent. Reopen the PR list."}),
            );
            return;
        }
        let uri = review.uri.clone();
        let id = review.id.clone();
        if self
            .pending_pull_reviews
            .values()
            .any(|(_, pending, time)| {
                pending.uri == uri && time.elapsed() < Duration::from_secs(120)
            })
        {
            ipc::send(
                &peer,
                &serde_json::json!({"type":"action","action":"notice",
                "message":"Waiting for the repository window. Check its workspace trust prompt."}),
            );
            return;
        }
        self.pending_pull_reviews
            .insert(id.clone(), (requester, review, Instant::now()));
        if !self.dispatch_pull_review(&id) {
            ipc::send(
                &peer,
                &serde_json::json!({"type":"action","action":"openPullReviewWindow","uri":uri,"reviewId":id}),
            );
        }
    }
    fn dispatch_pull_review(&mut self, request_id: &str) -> bool {
        let Some((requester, review, requested_at)) = self.pending_pull_reviews.get(request_id)
        else {
            return false;
        };
        if requested_at.elapsed() > Duration::from_secs(120) {
            if let Some(peer) = self.peers.get(requester) {
                ipc::send(
                    peer,
                    &serde_json::json!({"type":"action","action":"notice",
                    "message":"The PR window took too long to connect. Check workspace trust and select the PR again."}),
                );
            }
            self.pending_pull_reviews.remove(request_id);
            return false;
        }
        let Some((id, entry)) = self
            .model
            .entries
            .iter()
            .filter(|(id, entry)| {
                self.peers.contains_key(id) && review.matches(&entry.registration)
            })
            .min_by_key(|(id, entry)| {
                (
                    !entry.registration.pull_request_handoff,
                    !entry.registration.pull_requests,
                    entry.window.is_none(),
                    Some(**id) != self.active_peer,
                    **id,
                )
            })
        else {
            return false;
        };
        if entry.registration.pull_request_handoff && !entry.registration.pull_requests {
            return true;
        }
        let reveal = entry
            .window
            .as_deref()
            .is_none_or(|window| self.platform.focus(window).is_err());
        let peer = &self.peers[id];
        if !entry.registration.pull_request_handoff {
            self.pending_pull_reviews.remove(request_id);
            ipc::send(
                peer,
                &serde_json::json!({"type":"action","action":"notice",
                "message":"Reload this VS Code window, then select the pull request again."}),
            );
        } else if let Some((_, review, _)) = self.pending_pull_reviews.remove(request_id) {
            ipc::send(
                peer,
                &serde_json::json!({"type":"action","action":"confirmPullReview","review":review,"reveal":reveal}),
            );
        }
        true
    }
    fn clear(&mut self) {
        self.history.repositories.clear();
        self.work_status.clear();
        self.scan += 1;
        self.last_scan = None;
        self.status = history::save(&self.runtime, &self.history)
            .err()
            .map(|_| "Could not clear recent workspaces".into());
        self.refresh();
    }
    fn select(
        &mut self,
        kind: &str,
        id: &str,
        ctx: &egui::Context,
        requester: Option<&Peer>,
    ) -> Result<(), String> {
        if kind == "pullRequests" {
            if !self.popover.visible {
                self.popover.show(ctx, &self.catalogue, None, false);
            }
            self.open_pull_requests();
            return Ok(());
        }
        if kind == "refreshPullRequests" {
            if self.pull_provider.is_none() {
                return Err("Open a trusted local VS Code window to refresh pull requests.".into());
            }
            self.popover.pull_refresh_started = Some(Instant::now());
            self.request_pulls();
            return Ok(());
        }
        self.popover.hide(ctx);
        if self.preview {
            return Ok(());
        }
        if kind == "open" {
            self.platform.focus(id)?;
            if !self
                .model
                .entries
                .values()
                .any(|entry| entry.window.as_deref() == Some(id))
            {
                for peer in self.peers.values() {
                    ipc::action(peer, "refresh");
                }
            }
            return Ok(());
        }
        if let Some(entry) = self.model.entries.values().find(|entry| {
            entry
                .registration
                .uri
                .as_deref()
                .is_some_and(|uri| model::same_folder(uri, id))
        }) {
            return entry
                .window
                .as_ref()
                .ok_or_else(|| {
                    "This workspace is already open. Focus it once to link its window.".into()
                })
                .and_then(|window| self.platform.focus(window));
        }
        let repo = self
            .catalogue
            .recent
            .iter()
            .chain(
                self.catalogue
                    .groups
                    .iter()
                    .flat_map(|g| &g.members)
                    .filter(|row| row.last_opened.is_some()),
            )
            .find(|repo| repo.id == id)
            .ok_or("Recent workspace is no longer available")?;
        let peer = requester
            .or_else(|| self.peer())
            .ok_or("Open a VS Code window to reopen this workspace")?;
        ipc::send(
            peer,
            &serde_json::json!({"type":"action","action":"openRecent","uri":repo.id}),
        );
        Ok(())
    }
    fn action(&mut self, action: Action, ctx: &egui::Context) {
        match action {
            Action::Search => {
                self.refresh();
                self.dialog = None;
                self.branch_menu = None;
                self.scan_status();
                self.popover.show(ctx, &self.catalogue, None, true);
            }
            Action::ClearHistory => self.clear(),
            Action::Restart => {
                self.quitting = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Action::Settings => {
                if let Some(peer) = self.peer() {
                    ipc::action(peer, "settings");
                }
            }
            Action::Permissions => {
                self.status = self.platform.permission_settings().err();
            }
            Action::Quit => {
                for peer in self.peers.values() {
                    ipc::action(peer, "quit");
                }
                self.quitting = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }
    fn event(&mut self, event: AppEvent, ctx: &egui::Context) {
        let mut changed = false;
        match event {
            AppEvent::Register(connection, mut registration, peer) => {
                if let Some(value) = &registration.global_shortcut {
                    if let Err(message) = self.shortcut.configure(value) {
                        ipc::send(
                            &peer,
                            &serde_json::json!({"type":"action","action":"notice","message":message}),
                        );
                    }
                }
                if let Some(path) = self.branch_counts.register(connection, &mut registration) {
                    let sender = self.signal.clone();
                    std::thread::spawn(move || {
                        let metadata = git_counts::query(&path);
                        let _ = sender.send_event(AppEvent::LocalGit(path, metadata));
                    });
                }
                if !self.popover.visible
                    && registration.observed_at == 0
                    && self
                        .model
                        .entries
                        .get(&connection)
                        .is_some_and(|e| e.registration.same_metadata(&registration))
                {
                    // Hidden heartbeats still drive PR expiry and branch fallback above.
                    // Window discovery happens on the next show, focus or list request.
                    if self.panel_ready() && self.popover.pulls.needs_refresh() {
                        self.request_pulls();
                    }
                    return;
                }
                if let Some(uri) = &registration.uri {
                    self.opening.retain(|key, _| !model::same_folder(key, uri));
                }
                if self.library.update_saved(&registration)
                    && self.library.save(&self.runtime).is_err()
                {
                    self.status = Some("Could not update saved workspace.".into());
                }
                if self.history.remember(&registration, now())
                    && history::save(&self.runtime, &self.history).is_err()
                {
                    self.status = Some("Could not save recent workspaces".into());
                }
                if registration.focused {
                    self.active_peer = Some(connection);
                }
                let windows = self.platform.discover().unwrap_or_default();
                let remembered = self.bindings.find(&registration, &windows);
                bindings::restore(
                    &mut self.model,
                    connection,
                    &registration,
                    remembered,
                    &windows,
                );
                self.model
                    .register(connection, registration, &windows, now());
                if let Some(entry) = self.model.entries.get(&connection) {
                    if let Some(window) = &entry.window {
                        if self
                            .bindings
                            .remember(&entry.registration, window, &windows)
                            && self.bindings.save(&self.runtime).is_err()
                        {
                            self.status = Some("Could not save workspace window links".into());
                        }
                    }
                }
                self.peers.insert(connection, peer);
                for id in self
                    .pending_pull_reviews
                    .keys()
                    .cloned()
                    .collect::<Vec<_>>()
                {
                    self.dispatch_pull_review(&id);
                }
                changed = true;
            }
            AppEvent::Disconnected(connection) => {
                self.branch_counts.remove(connection);
                if self.peers.remove(&connection).is_some() {
                    self.model.entries.remove(&connection);
                    if self.peers.is_empty() {
                        let _ = self.shortcut.configure("");
                        self.last_empty = Instant::now();
                    }
                    changed = true;
                }
            }
            AppEvent::Restart => self.action(Action::Restart, ctx),
            AppEvent::WorkStatus(scan, results) => {
                self.scanning = false;
                if scan == self.scan {
                    self.work_status = results.into_iter().collect();
                    self.refresh();
                }
            }
            AppEvent::LocalGit(path, metadata) => {
                changed = self.branch_counts.finish(&path, metadata, &mut self.model);
            }
            AppEvent::BranchesLoaded(request, result) => {
                if let Some(menu) = self
                    .branch_menu
                    .as_mut()
                    .filter(|menu| menu.request == request)
                {
                    match result {
                        Ok(snapshot) => menu.snapshot = Some(snapshot),
                        Err(error) => menu.error = Some(error),
                    }
                }
            }
            AppEvent::BranchCheckedOut(request, branch, result) => {
                self.checkout_busy = false;
                if result.is_ok() {
                    self.last_scan = None;
                    self.scan_status();
                    for peer in self.peers.values() {
                        ipc::action(peer, "refresh");
                    }
                    changed = true;
                }
                if let Some(menu) = &mut self.branch_menu {
                    menu.busy = false;
                }
                if let Some(menu) = self
                    .branch_menu
                    .as_mut()
                    .filter(|menu| menu.request == request)
                {
                    menu.busy = false;
                    match result {
                        Ok(()) => {
                            for entry in self
                                .model
                                .entries
                                .values_mut()
                                .filter(|entry| entry.window.as_deref() == Some(&menu.window))
                            {
                                if !entry.registration.branch.contains(", ") {
                                    entry.registration.branch = branch.clone();
                                    entry.registration.tracking = None;
                                }
                            }
                            self.branch_menu = None;
                        }
                        Err(branches::CheckoutError::Dirty(blocker)) => {
                            if let Some(snapshot) = &mut menu.snapshot {
                                snapshot.blocker = Some(blocker);
                            }
                        }
                        Err(branches::CheckoutError::Git(error)) => menu.error = Some(error),
                    }
                }
            }
            AppEvent::List(request, peer) => {
                self.refresh();
                let provider = self.pull_provider.and_then(|id| self.peers.get(&id));
                let p = &self.popover.pulls;
                ipc::send(
                    &peer,
                    &serde_json::json!({"type":"catalogue","frame":ctx.cumulative_pass_nr(),"visible":self.popover.visible,"shortcut":self.shortcut.active(),"repositoryActions":self.model.entries.values().filter(|e|e.registration.repository_actions).count(),"requestId":request,"open":self.catalogue.open,"recent":self.catalogue.recent,
                        "pullRequests": {"revision":self.pull_revision, "roots":self.pull_roots,
                            "provider":provider.is_some_and(|p| Arc::ptr_eq(p, &peer)), "openRoots":self.open_pull_roots,
                            "panelReady":self.panel_ready(),
                            "cachedCount":p.loaded_at.map(|_|p.rows.len()),
                            "reviewsReady":self.pull_provider.and_then(|id| self.model.entries.get(&id)).is_some_and(|e| e.registration.review_requests),
                            "reviewCount":p.review_count(),
                            "panel":self.popover.showing_pulls.then(||serde_json::json!({"loading":p.loading.is_some(),"count":p.rows.len(),"notice":p.notice})),
                            "refreshing":self.popover.pull_refreshing()},
                        "assignedPullRequestCount":self.catalogue.assigned_pull_request_count}),
                );
            }
            AppEvent::PullPage(connection, page) => {
                let panel = &mut self.popover.pulls;
                if self.pull_provider == Some(connection) && panel.apply(page) {
                    self.catalogue.assigned_pull_request_count =
                        panel.notice.is_none().then_some(panel.rows.len() as u32);
                    self.popover.pull_refresh_started = None;
                }
            }
            AppEvent::PullSessionChanged(connection) => {
                if self.pull_provider == Some(connection) {
                    self.invalidate_pulls();
                }
            }
            AppEvent::PullCount(connection, revision, count) => {
                if revision == self.pull_revision && self.pull_provider == Some(connection) {
                    if !self.panel_ready() {
                        self.catalogue.assigned_pull_request_count = count;
                        self.popover.pull_refresh_started = None;
                    } else if count.is_none() {
                        // A 0.3.26 provider sends null when its GitHub session changes.
                        self.invalidate_pulls();
                    } else if count != self.catalogue.assigned_pull_request_count
                        && self.popover.pulls.loading.is_none()
                    {
                        self.request_pulls();
                    }
                }
            }
            AppEvent::PullReview(connection, review) => self.route_pull_review(connection, review),
            AppEvent::CancelPullReview(connection, id) => {
                if self
                    .pending_pull_reviews
                    .get(&id)
                    .is_some_and(|(requester, _, _)| *requester == connection)
                {
                    self.pending_pull_reviews.remove(&id);
                }
            }
            AppEvent::Select(kind, id, peer) => {
                self.status = self.select(&kind, &id, ctx, Some(&peer)).err();
                if let Some(error) = &self.status {
                    ipc::send(
                        &peer,
                        &serde_json::json!({"type":"action","action":"notice","message":error}),
                    );
                }
                changed = true;
            }
            AppEvent::ClearHistory => {
                self.clear();
                changed = true;
            }
            AppEvent::Shortcut(id) => {
                if self.shortcut.matches(id) {
                    if self.popover.visible && self.popover.centered() {
                        self.popover.hide(ctx);
                    } else {
                        self.event(AppEvent::Show(None, true), ctx);
                    }
                }
            }
            AppEvent::Show(anchor, search) => {
                self.branch_menu = None;
                self.settings = None;
                self.status = None;
                self.refresh();
                self.dialog = None;
                self.scan_status();
                self.popover.show(ctx, &self.catalogue, anchor, search);
            }
            AppEvent::ShowSettings(anchor) => {
                self.refresh();
                self.dialog = None;
                self.branch_menu = None;
                self.popover.show(ctx, &self.catalogue, Some(anchor), false);
                self.settings = Some(egui::pos2(25.0, 45.0));
            }
            AppEvent::Menu(id) => {
                if let Some(action) = self.actions.get(&id).copied() {
                    self.action(action, ctx);
                    changed = true;
                }
            }
        }
        if changed {
            self.refresh();
        }
    }
}
impl eframe::App for Switcher {
    fn raw_input_hook(&mut self, _: &egui::Context, input: &mut egui::RawInput) {
        // The panel only needs a small glyph atlas, even on high-DPI displays.
        // Preserve lower device limits and let egui grow the atlas vertically.
        if let Some(side) = &mut input.max_texture_side {
            *side = (*side).min(2048);
        }
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        for i in 0..64 {
            let Ok(event) = self.rx.try_recv() else {
                break;
            };
            self.event(event, ctx);
            if i == 63 {
                self.signal.repaint();
            }
        }
        if !self.preview && self.peers.is_empty() && !self.quitting {
            // Schedule from the same clock used to check expiry. An early wake
            // must re-arm the remaining delay, even if no client ever registers.
            let remaining = Duration::from_secs(45).saturating_sub(self.last_empty.elapsed());
            if remaining.is_zero() {
                self.quitting = true;
            } else {
                ctx.request_repaint_after(remaining);
            }
        }
        if self.quitting {
            self.popover.visible = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if ctx.input(|input| input.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.popover.hide(ctx);
        }
        if !self.preview
            && self.popover.visible
            && self
                .popover
                .opened_at
                .is_some_and(|time| time.elapsed() > Duration::from_millis(250))
            && ctx.input(|input| input.viewport().focused == Some(false))
        {
            self.popover.hide(ctx);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = &ui.ctx().clone();
        if !self.popover.visible {
            // eframe automatically shows a window after its first rendered frame.
            if ctx.cumulative_pass_nr() == 0 {
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            }
            return;
        }
        #[cfg(windows)]
        self.platform.clip_panel(
            _frame,
            self.popover.outline(ui.max_rect()),
            ctx.pixels_per_point(),
        );
        if (self.branch_menu.is_some() || self.dialog.is_some())
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.branch_menu = None;
            self.dialog = None;
        }
        let mut row_context = false;
        if let Some(selection) = self.popover.ui(
            ui,
            &self.catalogue,
            self.status.as_deref(),
            now(),
            self.branch_menu.is_some() || self.dialog.is_some(),
        ) {
            if selection.kind == "branches" || selection.kind == "recentBranches" {
                row_context = true;
                match self.target(selection.kind == "recentBranches", &selection.id) {
                    Ok(t) => self.navigate(actions::View::Repository(t), ctx),
                    Err(error) => self.status = Some(error),
                }
            } else if selection.kind == "groups" {
                self.navigate(actions::View::Edit(None, library::Group::default()), ctx);
            } else if selection.kind == "workspaceMenu" {
                row_context = true;
                if let Some(i) = self
                    .library
                    .groups
                    .iter()
                    .position(|g| g.name == selection.id)
                {
                    self.navigate(actions::View::Workspace(i), ctx);
                }
            } else if selection.kind == "pullRequests" {
                self.open_pull_requests();
            } else if selection.kind == "refreshPanel" {
                self.request_pulls();
            } else if matches!(
                selection.kind,
                "reviewPanelPull" | "browsePanelPull" | "signInPulls"
            ) {
                self.panel_action(selection.kind, &selection.id, ctx);
            } else {
                self.branch_menu = None;
                self.status = self.select(selection.kind, &selection.id, ctx, None).err();
            }
            if let Some(error) = &self.status {
                if let Some(peer) = self.peer() {
                    ipc::send(
                        peer,
                        &serde_json::json!({"type":"action","action":"notice","message":error}),
                    );
                }
            }
        }
        if let Some(change) = self.popover.reorder.take() {
            self.status = self
                .handle_action(actions::Action::Reorder(change), ctx)
                .err();
            ctx.request_repaint();
        }
        if self.popover.visible {
            if !row_context
                && self.dialog.is_none()
                && !self.popover.showing_pulls
                && !self.popover.searching_pulls()
                && self.branch_menu.is_none()
                && ctx.input(|input| input.pointer.button_clicked(egui::PointerButton::Secondary))
            {
                self.settings = ctx.input(|input| input.pointer.interact_pos());
            }
            if let Some(position) = self.settings {
                let mut chosen = None;
                let area = egui::Area::new(egui::Id::unique("workspace-settings"))
                    .order(egui::Order::Foreground)
                    .fixed_pos(position)
                    .constrain_to(self.popover.outline(ui.max_rect()).panel.shrink(4.0))
                    .show(ctx, |ui| {
                        egui::Frame::popup(&ctx.global_style()).show(ui, |ui| {
                            for (label, action) in [
                                ("Extension settings", Action::Settings),
                                ("Clear recent workspaces", Action::ClearHistory),
                                ("Accessibility settings", Action::Permissions),
                                ("Restart companion", Action::Restart),
                                ("Quit", Action::Quit),
                            ] {
                                if cfg!(windows) && matches!(action, Action::Permissions) {
                                    continue;
                                }
                                if ui.button(label).clicked() {
                                    chosen = Some(action);
                                }
                            }
                        });
                    });
                if let Some(action) = chosen {
                    self.settings = None;
                    self.action(action, ctx);
                } else if ctx.input(|input| {
                    input.pointer.primary_pressed()
                        && input
                            .pointer
                            .interact_pos()
                            .is_some_and(|point| !area.response.rect.contains(point))
                }) {
                    self.settings = None;
                }
            }
            if let Some(dialog) = &mut self.dialog {
                let choices = if matches!(dialog, actions::View::Edit(..)) {
                    self.library.choices(&self.model, &self.history)
                } else {
                    Vec::new()
                };
                if let Some(action) =
                    dialog.ui(ctx, &self.library, &choices, self.dialog_error.as_deref())
                {
                    if let Err(error) = self.handle_action(action, ctx) {
                        self.dialog_error = Some(error);
                    }
                }
            } else if let Some(menu) = &mut self.branch_menu {
                let branch = menu.ui(ctx);
                if !menu.visible {
                    self.branch_menu = None;
                }
                if let Some(branch) = branch {
                    self.checkout_branch(branch);
                }
            }
        }
    }
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }
}
#[cfg(test)]
fn test_frame(
    ctx: &egui::Context,
    input: egui::RawInput,
    draw: impl FnMut(&mut egui::Ui),
) -> egui::FullOutput {
    let mut output = ctx.run_ui(input, draw);
    // Headless tests inspect shapes and events without a GPU texture consumer.
    output.textures_delta.clear();
    output
}

fn preview_catalogue() -> Catalogue {
    let open = [
        ("agent-platform", "main", 12),
        ("mcp-server", "feature/tools", 7),
        ("backend-api", "develop", 18),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (name, branch, changes))| RepositoryRow {
        id: format!("preview-{i}"),
        name: name.into(),
        detail: format!("/Code/{name}"),
        branch: branch.into(),
        active: i == 0,
        changes: None,
        tracking: None,
        branch_count: Some(changes),
        last_opened: None,
        pin_order: None,
    })
    .collect();
    let recent = [
        ("sample-portfolio", 2),
        ("frontend", 4),
        ("python-scripts", 7),
        ("demo-app", 14),
        ("ai-experiments", 14),
    ]
    .into_iter()
    .map(|(name, days)| RepositoryRow {
        id: format!("file:///preview/{name}"),
        name: name.into(),
        detail: format!("/Code/{name}"),
        branch: String::new(),
        active: false,
        changes: None,
        tracking: None,
        branch_count: None,
        last_opened: Some(now().saturating_sub(days * 86400000)),
        pin_order: None,
    })
    .collect();
    Catalogue {
        groups: vec![],
        open,
        recent,
        assigned_pull_request_count: Some(3),
    }
}
fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 || args[1] != "--runtime" {
        return Err(
            "Usage: workspace-switcher --runtime <private absolute directory> [--preview]".into(),
        );
    }
    let runtime = PathBuf::from(&args[2]);
    let preview = args.iter().any(|arg| arg == "--preview");
    let (tx, rx) = mpsc::sync_channel(128);
    let sender = AppSender {
        tx,
        ui_thread: std::thread::current().id(),
        wake: Arc::new(OnceLock::new()),
    };
    let Some(_server) = ipc::start(&runtime, sender.clone())? else {
        return Ok(());
    };
    #[allow(unused_mut)]
    let mut options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(if preview {
                "Workspace Switcher Preview"
            } else {
                "Workspace Switcher"
            })
            .with_inner_size([popover::WIDTH, popover::HEIGHT])
            .with_decorations(false)
            .with_has_shadow(false)
            .with_icon(
                eframe::icon_data::from_png_bytes(include_bytes!("../../extension/icon.png"))
                    .expect("valid window icon"),
            )
            .with_resizable(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_taskbar(preview)
            .with_visible(preview)
            .with_active(preview),
        renderer: eframe::Renderer::Glow,
        system_font_fallback: false,
        ..Default::default()
    };
    #[cfg(target_os = "macos")]
    {
        use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
        options.event_loop_builder = Some(Box::new(|builder| {
            builder.with_activation_policy(ActivationPolicy::Accessory);
        }));
    }
    eframe::run_native(
        "Workspace Switcher",
        options,
        Box::new(move |cc| Ok(Box::new(Switcher::new(cc, runtime, rx, sender, preview)?))),
    )?;
    Ok(())
}
fn main() {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if matches!(
        args.first().map(String::as_str),
        Some(
            "--github-target" | "--pr-origin" | "--pr-target" | "--pr-repository" | "--checkout-pr"
        )
    ) {
        match pull_requests::command(&args) {
            Ok(output) => println!("{output}"),
            Err(error) => {
                eprintln!("{error}");
                std::process::exit(1);
            }
        }
        return;
    }
    if let Err(error) = run() {
        eprintln!(
            "{{\"level\":\"error\",\"event\":\"startup_failed\",\"error\":{}}}",
            serde_json::to_string(&error.to_string()).unwrap_or_default()
        );
        std::process::exit(1);
    }
}
