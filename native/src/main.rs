#![cfg_attr(windows, windows_subsystem = "windows")]
mod bindings;
mod branch_menu;
mod branches;
mod git_counts;
mod history;
mod ipc;
mod model;
mod platform;
mod popover;
mod pull_requests;
mod theme;

use eframe::egui;
use ipc::Peer;
use model::{Catalogue, History, Model, PullReview, Registration, RepositoryRow};
use platform::{NativePlatform, WindowPlatform};
#[cfg(windows)]
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{mpsc, Arc, Condvar, Mutex},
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
    PullCount(u64, u64, Option<u32>),
    PullReview(u64, PullReview),
    CancelPullReview(u64, String),
    Show(Option<[f32; 2]>, bool),
    ShowSettings([f32; 2]),
    CheckIdle,
    LocalGit(PathBuf, git_counts::GitMetadata),
    BranchesLoaded(u64, Result<branches::Snapshot, String>),
    BranchCheckedOut(u64, String, Result<(), branches::CheckoutError>),
}
#[derive(Clone)]
pub struct AppSender {
    tx: mpsc::Sender<AppEvent>,
    wake: Arc<Mutex<Option<egui::Context>>>,
    #[cfg(windows)]
    native_window: Arc<AtomicUsize>,
}
impl AppSender {
    pub fn send_event(&self, event: AppEvent) -> Result<(), std::io::Error> {
        self.tx.send(event).map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "Companion event loop closed",
            )
        })?;
        self.repaint();
        Ok(())
    }
    fn repaint(&self) {
        if let Ok(wake) = self.wake.lock() {
            if let Some(ctx) = wake.as_ref() {
                ctx.request_repaint();
            }
        }
        #[cfg(windows)]
        {
            use windows::Win32::{
                Foundation::{HWND, LPARAM, WPARAM},
                UI::WindowsAndMessaging::{PostMessageW, WM_PAINT},
            };
            let handle = self.native_window.load(Ordering::Relaxed);
            // Post to our own UI thread: normal invalidations do not paint hidden windows.
            if handle != 0 {
                unsafe {
                    let _ =
                        PostMessageW(Some(HWND(handle as *mut _)), WM_PAINT, WPARAM(0), LPARAM(0));
                }
            }
        }
    }
}
type IdleTimer = Arc<(Mutex<Option<Instant>>, Condvar)>;
fn arm_timer(timer: &IdleTimer, deadline: Option<Instant>) {
    if let Ok(mut value) = timer.0.lock() {
        *value = deadline;
        timer.1.notify_one();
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
fn icon() -> Icon {
    let mut rgba = vec![0; 24 * 24 * 4];
    let accent = theme::ACCENT.to_array();
    for y in 3usize..21 {
        for x in 3usize..21 {
            if x >= 16 || (x.abs_diff(y) <= 2 && x < 17) || (x.abs_diff(23 - y) <= 2 && x < 17) {
                let i = (y * 24 + x) * 4;
                rgba[i..i + 4].copy_from_slice(&accent);
            }
        }
    }
    Icon::from_rgba(rgba, 24, 24).expect("valid built-in icon")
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
    signal: AppSender,
    idle_timer: IdleTimer,
}
impl Switcher {
    fn new(
        cc: &eframe::CreationContext<'_>,
        runtime: PathBuf,
        rx: mpsc::Receiver<AppEvent>,
        sender: AppSender,
        preview: bool,
        idle_timer: IdleTimer,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        popover::fonts(&cc.egui_ctx);
        let mut style = (*cc.egui_ctx.style()).clone();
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
        cc.egui_ctx.set_style(style);
        *sender.wake.lock().map_err(|_| "Wake lock poisoned")? = Some(cc.egui_ctx.clone());
        #[cfg(windows)]
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let RawWindowHandle::Win32(handle) = cc.window_handle()?.as_raw() {
                sender
                    .native_window
                    .store(handle.hwnd.get() as usize, Ordering::Relaxed);
            }
        }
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
            .with_icon(icon())
            .with_menu_on_left_click(false);
        if cfg!(windows) {
            builder = builder.with_menu(Box::new(menu));
        }
        let tray = builder.build()?;
        let history = history::load(&runtime);
        let bindings = bindings::Bindings::load(&runtime);
        let mut app = Self {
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
            signal: sender,
            idle_timer,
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
                self.catalogue = model::catalogue(&self.model, &self.history, &windows);
            }
            Err(error) => {
                self.status = Some(error);
                self.catalogue = model::catalogue(&self.model, &self.history, &[]);
            }
        }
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
            .map(|(&id, _)| id)
            .min();
        if roots != self.pull_roots || provider != self.pull_provider {
            self.pull_roots = roots;
            self.pull_provider = provider;
            self.popover.pull_refresh_started = None;
            self.request_pull_count();
        } else {
            self.catalogue.assigned_pull_request_count = previous_count;
        }
    }
    fn request_pull_count(&mut self) {
        // A new revision bypasses the extension's three-minute cache and
        // prevents a slower, earlier response from overwriting this refresh.
        self.pull_revision += 1;
        if let Some(peer) = self.pull_provider.and_then(|id| self.peers.get(&id)) {
            ipc::action(peer, "pullRequestScopeChanged");
        }
    }
    fn peer(&self) -> Option<&Peer> {
        self.active_peer
            .and_then(|id| self.peers.get(&id))
            .or_else(|| self.peers.values().next())
    }
    fn branch_directory(&self, recent: bool, id: &str) -> Option<PathBuf> {
        if recent {
            let repository = self
                .history
                .repositories
                .iter()
                .find(|repo| repo.uri == id)?;
            git_counts::local_directory(&Registration {
                id: "recent".into(),
                name: repository.name.clone(),
                detail: repository.detail.clone(),
                branch: repository.branch.clone(),
                uri: Some(repository.uri.clone()),
                changes: None,
                branch_count: None,
                _assigned_pull_request_count: None,
                pull_requests: false,
                pull_request_roots: None,
                pull_request_handoff: false,
                focused: false,
                observed_at: 0,
            })
        } else {
            self.model
                .entries
                .values()
                .find(|entry| entry.window.as_deref() == Some(id))
                .and_then(|entry| git_counts::local_directory(&entry.registration))
        }
    }
    fn open_branches(&mut self, recent: bool, id: &str, ctx: &egui::Context) {
        self.status = None;
        ctx.memory_mut(|memory| memory.surrender_focus(egui::Id::new("workspace-search")));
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
            let result = branches::checkout(&path, &branch);
            let _ = sender.send_event(AppEvent::BranchCheckedOut(request, branch, result));
        });
    }
    fn open_pull_requests(&mut self, ctx: &egui::Context) -> Result<(), String> {
        if self.preview {
            return Ok(());
        }
        let (connection, entry) = self
            .model
            .entries
            .iter()
            .filter(|(id, entry)| {
                self.peers.contains_key(id)
                    && entry.registration.pull_requests
                    && entry.registration.pull_request_roots.is_some()
                    && entry.registration.pull_request_handoff
            })
            .min_by_key(|(id, entry)| {
                (entry.window.is_none(), Some(**id) != self.active_peer, **id)
            })
            .ok_or("Open or reload a trusted local VS Code window to use Pull Requests.")?;
        let reveal = entry
            .window
            .as_deref()
            .is_none_or(|window| self.platform.focus(window).is_err());
        self.popover.hide(ctx);
        ipc::send(
            &self.peers[connection],
            &serde_json::json!({"type":"action","action":"assignedPullRequests","reveal":reveal}),
        );
        Ok(())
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
        if kind == "refreshPullRequests" {
            if self.pull_provider.is_none() {
                return Err("Open a trusted local VS Code window to refresh pull requests.".into());
            }
            self.popover.pull_refresh_started = Some(Instant::now());
            self.request_pull_count();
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
        if let Some(entry) = self
            .model
            .entries
            .values()
            .find(|entry| entry.registration.uri.as_deref() == Some(id))
        {
            return entry
                .window
                .as_ref()
                .ok_or_else(|| {
                    "This workspace is already open. Focus it once to link its window.".into()
                })
                .and_then(|window| self.platform.focus(window));
        }
        let repo = self
            .history
            .repositories
            .iter()
            .find(|repo| repo.uri == id)
            .ok_or("Recent workspace is no longer available")?;
        let peer = requester
            .or_else(|| self.peer())
            .ok_or("Open a VS Code window to reopen this workspace")?;
        ipc::send(
            peer,
            &serde_json::json!({"type":"action","action":"openRecent","uri":repo.uri}),
        );
        Ok(())
    }
    fn action(&mut self, action: Action, ctx: &egui::Context) {
        match action {
            Action::Search => {
                self.refresh();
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
                if let Some(path) = self.branch_counts.register(connection, &mut registration) {
                    let sender = self.signal.clone();
                    std::thread::spawn(move || {
                        let metadata = git_counts::query(&path);
                        let _ = sender.send_event(AppEvent::LocalGit(path, metadata));
                    });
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
                arm_timer(&self.idle_timer, None);
                changed = true;
            }
            AppEvent::Disconnected(connection) => {
                self.branch_counts.remove(connection);
                if self.peers.remove(&connection).is_some() {
                    self.model.entries.remove(&connection);
                    if self.peers.is_empty() {
                        self.last_empty = Instant::now();
                        arm_timer(
                            &self.idle_timer,
                            Some(self.last_empty + Duration::from_secs(45)),
                        );
                    }
                    changed = true;
                }
            }
            AppEvent::Restart => self.action(Action::Restart, ctx),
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
                ipc::send(
                    &peer,
                    &serde_json::json!({"type":"catalogue","requestId":request,"open":self.catalogue.open,"recent":self.catalogue.recent,
                        "pullRequests": {"revision":self.pull_revision, "roots":self.pull_roots,
                            "provider":provider.is_some_and(|p| Arc::ptr_eq(p, &peer)), "openRoots":self.open_pull_roots,
                            "refreshing":self.popover.pull_refreshing()},
                        "assignedPullRequestCount":self.catalogue.assigned_pull_request_count}),
                );
            }
            AppEvent::PullCount(connection, revision, count) => {
                if revision == self.pull_revision
                    && self.model.entries.get(&connection).is_some_and(|entry| {
                        entry.registration.pull_requests
                            && entry.registration.pull_request_roots.is_some()
                    })
                {
                    self.catalogue.assigned_pull_request_count = count;
                    self.popover.pull_refresh_started = None;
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
            AppEvent::Show(anchor, search) => {
                self.branch_menu = None;
                self.settings = None;
                self.status = None;
                self.refresh();
                self.popover.show(ctx, &self.catalogue, anchor, search);
            }
            AppEvent::ShowSettings(anchor) => {
                self.refresh();
                self.popover.show(ctx, &self.catalogue, Some(anchor), false);
                self.settings = Some(egui::pos2(25.0, 45.0));
            }
            AppEvent::CheckIdle => {}
            AppEvent::Menu(id) => {
                if let Some(action) = self.actions.get(&id).copied() {
                    self.action(action, ctx);
                    changed = true;
                }
            }
        }
        if changed {
            self.refresh();
            for peer in self.peers.values() {
                ipc::action(peer, "catalogueChanged");
            }
        }
    }
}
impl eframe::App for Switcher {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        while let Ok(event) = self.rx.try_recv() {
            self.event(event, ctx);
        }
        if !self.preview && self.peers.is_empty() {
            let remaining = Duration::from_secs(45).saturating_sub(self.last_empty.elapsed());
            if remaining.is_zero() {
                self.quitting = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else {
                // The sleeping timer also wakes a hidden native window.
            }
        }
        if self.quitting {
            self.popover.visible = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            self.signal.repaint();
        } else if !self.popover.visible {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
        if ctx.input(|input| input.viewport().close_requested()) && !self.quitting {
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
        if self.branch_menu.is_some()
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.branch_menu = None;
        }
        let mut row_context = false;
        if let Some(selection) = self.popover.ui(
            ctx,
            &self.catalogue,
            self.status.as_deref(),
            now(),
            self.branch_menu.is_some(),
        ) {
            if selection.kind == "branches" || selection.kind == "recentBranches" {
                row_context = true;
                self.open_branches(selection.kind == "recentBranches", &selection.id, ctx);
            } else if selection.kind == "pullRequests" {
                self.status = self.open_pull_requests(ctx).err();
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
        if self.popover.visible {
            if !row_context
                && self.branch_menu.is_none()
                && ctx.input(|input| input.pointer.button_clicked(egui::PointerButton::Secondary))
            {
                self.settings = ctx.input(|input| input.pointer.interact_pos());
            }
            if let Some(position) = self.settings {
                let mut chosen = None;
                let area = egui::Area::new("workspace-settings".into())
                    .order(egui::Order::Foreground)
                    .fixed_pos(position)
                    .show(ctx, |ui| {
                        egui::Frame::popup(&ctx.style()).show(ui, |ui| {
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
            if let Some(menu) = &mut self.branch_menu {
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
        detail: format!("~/Code/{name}"),
        branch: branch.into(),
        active: i == 0,
        changes: None,
        branch_count: Some(changes),
        last_opened: None,
    })
    .collect();
    let recent = [
        ("personal-website", 2),
        ("frontend", 4),
        ("python-scripts", 7),
        ("demo-app", 14),
        ("ai-experiments", 14),
    ]
    .into_iter()
    .map(|(name, days)| RepositoryRow {
        id: format!("file:///preview/{name}"),
        name: name.into(),
        detail: format!("~/Code/{name}"),
        branch: String::new(),
        active: false,
        changes: None,
        branch_count: None,
        last_opened: Some(now().saturating_sub(days * 86400000)),
    })
    .collect();
    Catalogue {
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
    let (tx, rx) = mpsc::channel();
    let sender = AppSender {
        tx,
        wake: Arc::new(Mutex::new(None)),
        #[cfg(windows)]
        native_window: Arc::new(AtomicUsize::new(0)),
    };
    let idle_timer: IdleTimer = Arc::new((
        Mutex::new(if preview {
            None
        } else {
            Some(Instant::now() + Duration::from_secs(45))
        }),
        Condvar::new(),
    ));
    let timer = idle_timer.clone();
    let timer_sender = sender.clone();
    std::thread::spawn(move || loop {
        let Ok(mut deadline) = timer.0.lock() else {
            return;
        };
        while deadline.is_none() {
            let Ok(value) = timer.1.wait(deadline) else {
                return;
            };
            deadline = value;
        }
        let expected = *deadline;
        let remaining = expected.unwrap().saturating_duration_since(Instant::now());
        let Ok((mut deadline, result)) = timer.1.wait_timeout(deadline, remaining) else {
            return;
        };
        if result.timed_out() && *deadline == expected {
            *deadline = None;
            drop(deadline);
            if timer_sender.send_event(AppEvent::CheckIdle).is_err() {
                return;
            }
        }
    });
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
            .with_inner_size([popover::WIDTH, 491.0])
            .with_decorations(false)
            .with_resizable(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_taskbar(preview)
            .with_visible(preview)
            .with_active(preview),
        renderer: eframe::Renderer::Glow,
        vsync: true,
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
        Box::new(move |cc| {
            Ok(Box::new(Switcher::new(
                cc, runtime, rx, sender, preview, idle_timer,
            )?))
        }),
    )?;
    Ok(())
}
fn main() {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if matches!(
        args.first().map(String::as_str),
        Some("--pr-origin" | "--pr-target" | "--pr-repository" | "--checkout-pr")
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
