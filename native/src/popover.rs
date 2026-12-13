use crate::library::{List, Reorder};
use crate::model::{Catalogue, RepositoryRow, SavedGroup};
use crate::theme::{selection_mark, DIVIDER, HOVER, MUTED, PANEL, SELECTED, TEXT, WARNING};
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, FontFamily, FontId, Id, Key, Rect, Sense, Stroke,
};
use std::collections::HashSet;

pub const WIDTH: f32 = 392.0;

pub(crate) const PANEL_RADIUS: f32 = 12.0;
const OPEN_ROW: f32 = 38.0;
const RECENT_ROW: f32 = 29.0;
const HEADER: f32 = 24.0;
const SEARCH_HEIGHT: f32 = 46.0;
const LIST_INSET: f32 = 8.0;
const LIST_TOP: f32 = 4.0;
const GROUP_GAP: f32 = 8.0;
const EMPTY_HEIGHT: f32 = 40.0;
const FOOTER: f32 = 28.0;
pub const HEIGHT: f32 = 420.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selection {
    pub kind: &'static str,
    pub id: String,
}
#[derive(Default)]
pub struct Popover {
    pub visible: bool,
    pub query: String,
    pub selected: usize,
    pub reorder: Option<Reorder>,
    expanded: HashSet<String>,
    scroll_to_selection: bool,
    focus_search: bool,
    anchor: Option<[f32; 2]>,
    pub pulls: crate::pull_panel::Panel,
    pub showing_pulls: bool,
    pointer_down: bool,
    pointer_x: Option<f32>,
    pub opened_at: Option<std::time::Instant>,
    pub pull_refresh_started: Option<std::time::Instant>,
}
pub fn matches(row: &RepositoryRow, query: &str) -> bool {
    let text = format!("{} {} {}", row.name, row.branch, row.detail).to_lowercase();
    query.split_whitespace().all(|raw| {
        let word = raw.to_lowercase();
        match word.as_str() {
            "!dirty" => row.changes.is_some_and(|n| n > 0),
            "!clean" => row.changes == Some(0),
            "!ahead" => row.tracking.is_some_and(|t| t.ahead > 0),
            "!behind" => row.tracking.is_some_and(|t| t.behind > 0),
            "!pinned" => row.pin_order.is_some(),
            _ if word.starts_with('@') => {
                !row.branch.is_empty() && row.branch.to_lowercase().contains(&word[1..])
            }
            _ => {
                text.contains(&word)
                    || word.starts_with("~/") && row.detail.to_lowercase().starts_with(&word[1..])
            }
        }
    })
}
pub fn relative_time(timestamp: Option<u64>, now: u64) -> String {
    let Some(timestamp) = timestamp else {
        return String::new();
    };
    let minutes = now.saturating_sub(timestamp) / 60000;
    match minutes {
        0 => "now".into(),
        1..60 => format!("{minutes}m ago"),
        60..1440 => format!("{}h ago", minutes / 60),
        1440..10080 => format!("{}d ago", minutes / 1440),
        _ => format!("{}w ago", minutes / 10080),
    }
}
#[derive(Clone, Copy)]
enum Item<'a> {
    Group(&'a SavedGroup, bool, usize),
    Repo {
        row: &'a RepositoryRow,
        recent: bool,
        nested: Option<(usize, usize)>,
    },
}
impl Item<'_> {
    fn drag(self) -> Option<Drag> {
        match self {
            Self::Group(_, _, index) => Some(Drag {
                list: List::Groups,
                index,
            }),
            Self::Repo {
                nested: Some((group, index)),
                ..
            } => Some(Drag {
                list: List::Members(group),
                index,
            }),
            Self::Repo { row, .. } => row.pin_order.map(|index| Drag {
                list: List::Pins,
                index,
            }),
        }
    }
    fn select(self, context: bool) -> Selection {
        match self {
            Self::Group(group, _, _) => Selection {
                kind: if context {
                    "workspaceMenu"
                } else {
                    "toggleGroup"
                },
                id: group.name.clone(),
            },
            Self::Repo { row, recent, .. } => Selection {
                kind: match (recent, context) {
                    (true, true) => "recentBranches",
                    (false, true) => "branches",
                    (true, false) => "recent",
                    (false, false) => "open",
                },
                id: row.id.clone(),
            },
        }
    }
}
type Section<'a> = (&'static str, Vec<Item<'a>>);
fn sections<'a>(
    catalogue: &'a Catalogue,
    query: &str,
    expanded: &HashSet<String>,
) -> [Section<'a>; 4] {
    let mut sections: [Section; 4] = [
        ("Pinned", vec![]),
        ("Saved Workspaces", vec![]),
        ("Open Repositories", vec![]),
        ("Recent Repositories", vec![]),
    ];
    let mut nested_ids = HashSet::new();
    let searching = !query.trim().is_empty();
    for (gi, group) in catalogue.groups.iter().enumerate() {
        let name = group.name.to_lowercase();
        if !query
            .split_whitespace()
            .all(|word| name.contains(&word.to_lowercase()))
        {
            continue;
        }
        let show = expanded.contains(&group.name);
        sections[1].1.push(Item::Group(group, show, gi));
        if show {
            for (mi, row) in group.members.iter().enumerate() {
                let recent = row.last_opened.is_some();
                nested_ids.insert((recent, row.id.as_str()));
                sections[1].1.push(Item::Repo {
                    row,
                    recent,
                    nested: Some((gi, mi)),
                });
            }
        }
    }
    for (rows, recent) in [(&catalogue.open, false), (&catalogue.recent, true)] {
        for row in rows.iter().filter(|row| matches(row, query)) {
            if row.pin_order.is_none() && nested_ids.contains(&(recent, row.id.as_str())) {
                continue;
            }
            let index = if row.pin_order.is_some() {
                0
            } else if recent {
                3
            } else {
                2
            };
            sections[index].1.push(Item::Repo {
                row,
                recent,
                nested: None,
            });
        }
    }
    // Saved folders can outlive Recent. Search covers them even while folded.
    if searching {
        for row in catalogue.groups.iter().flat_map(|g| &g.members) {
            if row.last_opened == Some(0)
                && row.pin_order.is_none()
                && matches(row, query)
                && nested_ids.insert((true, row.id.as_str()))
            {
                sections[1].1.push(Item::Repo {
                    row,
                    recent: true,
                    nested: None,
                });
            }
        }
    }
    sections[0].1.sort_by_key(|item| match item {
        Item::Repo { row, .. } => row.pin_order,
        _ => None,
    });
    sections
}
pub fn position(anchor: [f32; 2], size: [f32; 2], screen: [f32; 2]) -> egui::Pos2 {
    let x = (anchor[0] - size[0] * 0.5).clamp(0.0, (screen[0] - size[0]).max(0.0));
    let y = if anchor[1] > screen[1] * 0.5 {
        anchor[1] - size[1] - 6.0
    } else {
        anchor[1] + 6.0
    };
    pos2(x, y.clamp(0.0, (screen[1] - size[1]).max(0.0)))
}
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Outline {
    pub panel: Rect,
    pub caret: Option<[egui::Pos2; 3]>,
}

impl Popover {
    pub(crate) fn outline(&self, bounds: Rect) -> Outline {
        let panel = Rect::from_min_max(
            bounds.min + vec2(8.0, if self.pointer_down { 8.0 } else { 16.0 }),
            bounds.max - vec2(8.0, if self.pointer_down { 16.0 } else { 8.0 }),
        );
        let caret = self.pointer_x.map(|x| {
            let (edge, direction) = if self.pointer_down {
                (panel.bottom(), 1.0)
            } else {
                (panel.top(), -1.0)
            };
            let base = edge - direction * 1.5;
            [
                pos2(x - 8.5, base),
                pos2(x, edge + direction * 8.0),
                pos2(x + 8.5, base),
            ]
        });
        Outline { panel, caret }
    }

    pub fn reveal_group(&mut self, catalogue: &Catalogue, name: String) {
        self.query.clear();
        self.expanded.insert(name.clone());
        self.selected = sections(catalogue, "", &self.expanded)
            .iter()
            .flat_map(|(_, rows)| rows)
            .position(|r| matches!(r,Item::Group(g,..) if g.name==name))
            .unwrap_or(0);
        self.scroll_to_selection = true;
    }
    pub fn searching_pulls(&self) -> bool {
        crate::pull_panel::smart_query(&self.query)
    }
    pub fn centered(&self) -> bool {
        self.anchor.is_none()
    }
    fn place(&mut self, ctx: &egui::Context) {
        let h = HEIGHT;
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(vec2(WIDTH, h)));
        if let Some(anchor) = self.anchor {
            let (scale, screen) = ctx.input(|i| {
                (
                    i.viewport().native_pixels_per_point.unwrap_or(1.0),
                    i.viewport().monitor_size.unwrap_or(vec2(1920.0, 1080.0)),
                )
            });
            let logical = [anchor[0] / scale, anchor[1] / scale];
            let origin = position(logical, [WIDTH, h], [screen.x, screen.y]);
            self.pointer_down = points_down(logical[1], origin.y, h);
            self.pointer_x = Some((logical[0] - origin.x).clamp(22.0, WIDTH - 22.0));
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(position(
                [anchor[0] / scale, anchor[1] / scale],
                [WIDTH, h],
                [screen.x, screen.y],
            )));
        } else {
            let screen = ctx.input(|i| i.viewport().monitor_size.unwrap_or(vec2(1920., 1080.)));
            let center = (screen - vec2(WIDTH, h)) * 0.5;
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(pos2(
                center.x.max(0.),
                center.y.max(0.),
            )));
            self.pointer_down = cfg!(windows);
            self.pointer_x = None;
        }
    }
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        catalogue: &Catalogue,
        anchor: Option<[f32; 2]>,
        search: bool,
    ) {
        self.visible = true;
        self.query.clear();
        self.expanded
            .retain(|name| catalogue.groups.iter().any(|g| &g.name == name));
        let entries = sections(catalogue, "", &self.expanded);
        self.selected = entries
            .iter()
            .flat_map(|(_, rows)| rows)
            .position(|r| matches!(r,Item::Repo{row,..} if row.active))
            .unwrap_or(0);
        self.anchor = anchor;
        self.focus_search = search;
        self.opened_at = Some(std::time::Instant::now());
        self.showing_pulls = false;
        self.place(ctx);
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        ctx.request_repaint();
    }
    pub fn hide(&mut self, ctx: &egui::Context) {
        self.visible = false;
        self.showing_pulls = false;
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
    }
    pub fn pull_refreshing(&self) -> bool {
        self.pull_refresh_started
            .is_some_and(|start| start.elapsed().as_secs() < 30)
    }
    pub fn ui(
        &mut self,
        root: &mut egui::Ui,
        catalogue: &Catalogue,
        status: Option<&str>,
        now: u64,
        blocked: bool,
    ) -> Option<Selection> {
        if !self.visible {
            return None;
        }
        let ctx = &root.ctx().clone();
        if !blocked && ctx.input(|i| i.key_pressed(Key::Escape)) {
            if std::mem::take(&mut self.showing_pulls) {
                self.focus_search = true;
                ctx.request_repaint();
            } else {
                self.hide(ctx);
            }
            return None;
        }
        if !blocked && ctx.input(|i| i.modifiers.command && i.key_pressed(Key::K)) {
            self.focus_search = true;
        }
        let mut activate = None;
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(root, |ui| {
                let Outline { panel, caret } = self.outline(ui.max_rect());
                let p = ui.painter();
                #[cfg(not(windows))]
                for (spread, alpha) in [(5.0, 6), (3.0, 9), (1.0, 14)] {
                    p.rect_filled(
                        panel.translate(vec2(0.0, 2.5)).expand(spread),
                        PANEL_RADIUS + spread,
                        Color32::from_black_alpha(alpha),
                    );
                }
                p.rect_filled(panel, PANEL_RADIUS, PANEL);
                if let Some(points) = caret {
                    p.add(egui::Shape::convex_polygon(
                        points.to_vec(),
                        PANEL,
                        Stroke::NONE,
                    ));
                }
                if self.showing_pulls {
                    activate = self.pulls.ui(ui, panel, now, None);
                    return;
                }
                let search = Rect::from_min_size(panel.min, vec2(panel.width(), SEARCH_HEIGHT));
                let search_id = Id::unique("workspace-search");
                let center = search.left_center() + vec2(22.0, -1.0);
                search_icon(p, center);
                let shortcut = if cfg!(target_os = "macos") {
                    "⌘K"
                } else {
                    "Ctrl+K"
                };
                let search_end = search.right() - 16.0;
                p.text(
                    pos2(search_end, search.center().y),
                    Align2::RIGHT_CENTER,
                    shortcut,
                    FontId::proportional(11.5),
                    MUTED,
                );
                let input = Rect::from_min_max(
                    search.min + vec2(38.0, 3.0),
                    pos2(search_end - 49.0, search.bottom() - 3.0),
                );
                let edit = ui.put(
                    input,
                    egui::TextEdit::singleline(&mut self.query)
                        .id(search_id)
                        .interactive(!blocked)
                        .font(FontId::proportional(14.0))
                        .text_color(TEXT)
                        .align(Align2::LEFT_CENTER)
                        .margin(egui::Margin::ZERO)
                        .frame(egui::Frame::NONE)
                        .hint_text(
                            egui::RichText::new("Search workspaces…")
                                .color(MUTED)
                                .font(FontId::proportional(14.0)),
                        ),
                );
                if self.focus_search && !blocked {
                    edit.request_focus();
                    self.focus_search = false;
                }
                if edit.changed() {
                    self.selected = 0;
                }
                rule(ui.painter(), search, search.bottom());
                if !blocked && self.searching_pulls() {
                    activate = self
                        .pulls
                        .ui(ui, panel, now, Some((&self.query, edit.changed())));
                    return;
                }
                let groups = sections(catalogue, &self.query, &self.expanded);
                let count = groups.iter().map(|(_, rows)| rows.len()).sum::<usize>();
                self.selected = self.selected.min(count.saturating_sub(1));
                let mut navigation = std::mem::take(&mut self.scroll_to_selection);
                if count > 0 && !blocked {
                    if ctx.input(|input| input.key_pressed(Key::ArrowDown)) {
                        self.selected = (self.selected + 1) % count;
                        navigation = true;
                    }
                    if ctx.input(|input| input.key_pressed(Key::ArrowUp)) {
                        self.selected = (self.selected + count - 1) % count;
                        navigation = true;
                    }
                }
                let footer_top = panel.bottom() - FOOTER;
                let content = Rect::from_min_max(
                    pos2(panel.left() + LIST_INSET, search.bottom() + LIST_TOP),
                    pos2(
                        panel.right() - LIST_INSET,
                        (footer_top - LIST_INSET).max(search.bottom() + LIST_TOP),
                    ),
                );
                ui.scope_builder(egui::UiBuilder::new().max_rect(content), |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("workspaces")
                        .max_height(content.height())
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            if count == 0 {
                                empty(
                                    ui,
                                    if self.query.is_empty() {
                                        "No workspaces yet"
                                    } else {
                                        "No matching workspaces"
                                    },
                                );
                            }
                            if egui::DragAndDrop::has_payload_of_type::<Drag>(ctx) {
                                ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                                if let Some(pos) =
                                    ctx.pointer_interact_pos().filter(|p| content.contains(*p))
                                {
                                    let delta = (content.top() + 20. - pos.y).max(0.)
                                        - (pos.y - content.bottom() + 20.).max(0.);
                                    if delta != 0. {
                                        ui.scroll_with_delta(vec2(0., delta * 0.45));
                                        ctx.request_repaint();
                                    }
                                }
                            }
                            let mut ordinal = 0;
                            for (label, rows) in &groups {
                                if rows.is_empty() {
                                    continue;
                                }
                                if ordinal > 0 {
                                    ui.add_space(GROUP_GAP);
                                }
                                section(ui, label);
                                for &item in rows {
                                    let selected = self.selected == ordinal;
                                    let response = match item {
                                        Item::Group(group, expanded, _) => {
                                            group_row(ui, group, expanded, selected)
                                        }
                                        Item::Repo {
                                            row,
                                            recent,
                                            nested,
                                        } => {
                                            let nested = nested.is_some();
                                            let duplicate = nested
                                                || catalogue
                                                    .open
                                                    .iter()
                                                    .chain(&catalogue.recent)
                                                    .filter(|other| other.name == row.name)
                                                    .nth(1)
                                                    .is_some();
                                            workspace_row(
                                                ui, row, recent, selected, now, duplicate, nested,
                                            )
                                        }
                                    };
                                    if !blocked && self.query.trim().is_empty() {
                                        if let Some(drag) = item.drag() {
                                            if let Some(change) = drag.interact(ui, &response) {
                                                self.reorder = Some(change);
                                                self.selected = ordinal;
                                            }
                                        }
                                    }
                                    if (navigation || edit.changed()) && selected {
                                        response.scroll_to_me(Some(egui::Align::Center));
                                    }
                                    if !blocked
                                        && (response.clicked() || response.secondary_clicked())
                                    {
                                        self.selected = ordinal;
                                        activate = Some(item.select(response.secondary_clicked()));
                                    }
                                    ordinal += 1;
                                }
                            }
                        });
                });
                let p = ui.painter();
                rule(p, panel, footer_top);
                let footer = panel.left_bottom() + vec2(16.0, -FOOTER * 0.5);
                if let Some(status) = status {
                    line(
                        p,
                        footer,
                        status,
                        FontId::proportional(11.5),
                        WARNING,
                        panel.width() - 32.0,
                    );
                } else {
                    let rect = Rect::from_min_size(footer - vec2(8.0, 11.0), vec2(126.0, 22.0));
                    let groups_button = ui.interact(
                        rect,
                        Id::unique("groups"),
                        if blocked {
                            Sense::hover()
                        } else {
                            Sense::click()
                        },
                    );
                    groups_button.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Button, !blocked, "New workspace")
                    });
                    let hovered = groups_button.hovered() || groups_button.has_focus();
                    if hovered {
                        p.rect_filled(rect, 5.0, HOVER);
                    }
                    p.text(
                        footer,
                        Align2::LEFT_CENTER,
                        "+ New workspace",
                        FontId::proportional(11.5),
                        if hovered { TEXT } else { MUTED },
                    );
                    if !blocked && groups_button.clicked() {
                        activate = Some(Selection {
                            kind: "groups",
                            id: String::new(),
                        });
                    }
                    groups_button.on_hover_text("Save a collection of repositories");
                    let label = catalogue.assigned_pull_request_count.map_or_else(
                        || "Pull Requests".into(),
                        |count| format!("Pull Requests · {count}"),
                    );
                    let font = FontId::proportional(11.5);
                    let width = p
                        .layout_no_wrap(label.clone(), font.clone(), MUTED)
                        .size()
                        .x
                        + 36.0;
                    let refresh_rect = Rect::from_center_size(
                        pos2(panel.right() - 19.0, footer.y),
                        vec2(22.0, FOOTER - 6.0),
                    );
                    let rect = Rect::from_min_size(
                        pos2(refresh_rect.left() - 2.0 - width, footer_top + 3.0),
                        vec2(width, refresh_rect.height()),
                    );
                    let response = ui.interact(
                        rect,
                        Id::unique("assigned-pull-requests"),
                        if blocked {
                            Sense::hover()
                        } else {
                            Sense::click()
                        },
                    );
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Button, !blocked, label.clone())
                    });
                    let p = ui.painter();
                    let highlighted = response.hovered() || response.has_focus();
                    if highlighted {
                        p.rect_filled(rect, 5.0, HOVER);
                    }
                    let color = if highlighted { TEXT } else { MUTED };
                    let icon = rect.left_center() + vec2(10.0, -5.5);
                    branch(p, icon, color, if highlighted { HOVER } else { PANEL });
                    p.text(
                        rect.left_center() + vec2(25.0, 0.0),
                        Align2::LEFT_CENTER,
                        label,
                        font,
                        color,
                    );
                    if !blocked && response.clicked() {
                        activate = Some(Selection {
                            kind: "pullRequests",
                            id: String::new(),
                        });
                    }
                    response.on_hover_text(
                        "Assigned PRs and review requests across open and recent workspaces",
                    );
                    let refreshing = self.pull_refreshing();
                    let enabled = !blocked && !refreshing;
                    let refresh = ui.interact(
                        refresh_rect,
                        Id::unique("refresh-assigned-pulls"),
                        if enabled {
                            Sense::click()
                        } else {
                            Sense::hover()
                        },
                    );
                    refresh.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::Role::Button,
                            enabled,
                            "Refresh pull requests",
                        )
                    });
                    let highlighted = refresh.hovered() || refresh.has_focus();
                    if highlighted {
                        ui.painter().rect_filled(refresh_rect, 5.0, HOVER);
                    }
                    let angle = if refreshing {
                        ctx.request_repaint_after(std::time::Duration::from_millis(32));
                        ctx.input(|input| (input.time.fract() as f32) * std::f32::consts::TAU)
                    } else {
                        0.0
                    };
                    refresh_icon(
                        ui.painter(),
                        refresh_rect.center(),
                        angle,
                        if highlighted || refreshing {
                            TEXT
                        } else {
                            MUTED
                        },
                    );
                    if enabled && refresh.clicked() {
                        activate = Some(Selection {
                            kind: "refreshPullRequests",
                            id: String::new(),
                        });
                    }
                    refresh.on_hover_text(if refreshing {
                        "Refreshing pull requests…"
                    } else {
                        "Refresh pull requests"
                    });
                }
                if !blocked
                    && activate.is_none()
                    && !ctx.memory(|memory| {
                        memory.has_focus(Id::unique("groups"))
                            || memory.has_focus(Id::unique("assigned-pull-requests"))
                            || memory.has_focus(Id::unique("refresh-assigned-pulls"))
                    })
                    && ctx.input(|input| input.key_pressed(Key::Enter))
                {
                    if let Some(item) = groups.iter().flat_map(|(_, rows)| rows).nth(self.selected)
                    {
                        activate = Some(item.select(false));
                    }
                }
            });
        if activate.as_ref().is_some_and(|s| s.kind == "back") {
            self.showing_pulls = false;
            self.focus_search = true;
            ctx.request_repaint();
            return None;
        }
        if let Some(selection) = activate.as_ref().filter(|s| s.kind == "toggleGroup") {
            if !self.expanded.remove(&selection.id) {
                self.expanded.insert(selection.id.clone());
            }
            ctx.request_repaint();
            return None;
        }
        activate
    }
}
#[derive(Clone, Copy)]
struct Drag {
    list: List,
    index: usize,
}
impl Drag {
    fn interact(self, ui: &egui::Ui, response: &egui::Response) -> Option<Reorder> {
        let ctx = ui.ctx();
        if response.drag_started_by(egui::PointerButton::Primary) {
            response.dnd_set_drag_payload(self);
        }
        let rect = response.rect;
        let indent = if matches!(self.list, List::Members(_)) {
            20.
        } else {
            0.
        };
        if response.hovered() || response.dragged() {
            let center = rect.left_center() + vec2(indent + 16., 0.);
            let p = ui.painter();
            p.rect_filled(Rect::from_center_size(center, vec2(19., 17.)), 3., HOVER);
            for x in [-2., 2.] {
                for y in [-4., 0., 4.] {
                    p.circle_filled(center + vec2(x, y), 1.1, MUTED);
                }
            }
            if response.hovered() {
                ctx.set_cursor_icon(egui::CursorIcon::Grab);
            }
        }
        let source = response.dnd_hover_payload::<Drag>()?;
        if source.list != self.list || source.index == self.index {
            return None;
        }
        let after = ctx.pointer_interact_pos()?.y >= rect.center().y;
        let to = self.index + usize::from(after) - usize::from(source.index < self.index);
        if source.index == to {
            return None;
        }
        let y = if after {
            rect.bottom() - 1.
        } else {
            rect.top() + 1.
        };
        ui.painter().line_segment(
            [
                pos2(rect.left() + indent + 4., y),
                pos2(rect.right() - 4., y),
            ],
            Stroke::new(2.0_f32, crate::theme::ACCENT),
        );
        response.dnd_release_payload::<Drag>()?;
        Some(Reorder {
            list: self.list,
            from: source.index,
            to,
        })
    }
}
fn group_row(
    ui: &mut egui::Ui,
    group: &SavedGroup,
    expanded: bool,
    selected: bool,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(
        vec2(ui.available_width(), RECENT_ROW),
        Sense::click_and_drag(),
    );
    let count = group.members.len();
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::Role::Button,
            true,
            selected,
            format!(
                "{} · {count} repositories · {}",
                group.name,
                if expanded { "expanded" } else { "collapsed" }
            ),
        )
    });
    let p = ui.painter();
    if selected || response.hovered() {
        p.rect_filled(rect, 7.0, if selected { SELECTED } else { HOVER });
    }
    if selected {
        selection_mark(p, rect);
    }
    let center = rect.left_center() + vec2(16.0, 0.0);
    let rotation = egui::emath::Rot2::from_angle(if expanded {
        std::f32::consts::FRAC_PI_2
    } else {
        0.0
    });
    p.add(egui::Shape::line(
        [vec2(-2.0, -4.0), vec2(2.0, 0.0), vec2(-2.0, 4.0)]
            .map(|v| center + rotation * v)
            .to_vec(),
        Stroke::new(1.5_f32, MUTED),
    ));
    line(
        p,
        rect.left_center() + vec2(33.0, 0.0),
        &group.name,
        semibold(13.5),
        TEXT,
        rect.width() - 116.0,
    );
    p.text(
        rect.right_center() - vec2(8.0, 0.0),
        Align2::RIGHT_CENTER,
        format!("{count} {}", if count == 1 { "repo" } else { "repos" }),
        FontId::proportional(11.5),
        MUTED,
    );
    response.on_hover_text(format!("{}\nRight-click to open all or edit", group.name))
}
pub(crate) fn refresh_icon(
    painter: &egui::Painter,
    center: egui::Pos2,
    angle: f32,
    color: Color32,
) {
    let rotate = egui::emath::Rot2::from_angle(angle);
    let stroke = Stroke::new(1.3_f32, color);
    let arc = (0..=24)
        .map(|step| {
            let theta = (20.0 + 305.0 * step as f32 / 24.0).to_radians();
            center + rotate * (vec2(theta.cos(), theta.sin()) * 5.0)
        })
        .collect();
    painter.add(egui::Shape::line(arc, stroke));
    let tip = center + rotate * vec2(4.5, -2.5);
    painter.add(egui::Shape::line(
        vec![
            tip - rotate * vec2(3.6, 0.0),
            tip,
            tip - rotate * vec2(0.0, 3.6),
        ],
        stroke,
    ));
}
fn points_down(anchor_y: f32, window_y: f32, height: f32) -> bool {
    anchor_y > window_y + height * 0.5
}
pub(crate) fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("heading".into()))
}
pub(crate) fn search_icon(painter: &egui::Painter, center: egui::Pos2) {
    let stroke = Stroke::new(1.25_f32, MUTED);
    painter.circle_stroke(center, 5.0, stroke);
    painter.line_segment([center + vec2(3.7, 3.7), center + vec2(7.0, 7.0)], stroke);
}
pub(crate) fn rule(painter: &egui::Painter, rect: Rect, y: f32) {
    painter.line_segment(
        [pos2(rect.left() + 1.0, y), pos2(rect.right() - 1.0, y)],
        Stroke::new(0.75_f32, DIVIDER),
    );
}
fn section(ui: &mut egui::Ui, title: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEADER), Sense::hover());
    ui.painter().text(
        rect.left_center() + vec2(8.0, 0.0),
        Align2::LEFT_CENTER,
        title,
        semibold(11.5),
        MUTED,
    );
}
fn empty(ui: &mut egui::Ui, text: &str) {
    let (rect, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), EMPTY_HEIGHT), Sense::hover());
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        FontId::proportional(13.0),
        MUTED,
    );
}
pub(crate) fn line(
    p: &egui::Painter,
    at: egui::Pos2,
    text: &str,
    font: FontId,
    color: Color32,
    width: f32,
) -> bool {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap.max_width = width.max(1.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    let galley = p.layout_job(job);
    let elided = galley.elided;
    let top = at.y - galley.size().y * 0.5;
    p.galley(pos2(at.x, top), galley, color);
    elided
}
fn workspace_row(
    ui: &mut egui::Ui,
    row: &RepositoryRow,
    recent: bool,
    selected: bool,
    now: u64,
    duplicate: bool,
    nested: bool,
) -> egui::Response {
    let compact = recent && row.pin_order.is_none();
    let (rect, response) = ui.allocate_exact_size(
        vec2(
            ui.available_width(),
            if compact { RECENT_ROW } else { OPEN_ROW },
        ),
        if nested || row.pin_order.is_some() {
            Sense::click_and_drag()
        } else {
            Sense::click()
        },
    );
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::Role::Button,
            true,
            selected,
            format!("{} {} {}", row.name, row.branch, row.detail),
        )
    });
    let p = ui.painter();
    let hovered = response.hovered();
    let row_bg = if selected {
        SELECTED
    } else if hovered {
        HOVER
    } else {
        PANEL
    };
    if selected || hovered {
        p.rect_filled(rect, 7.0, row_bg);
    }
    if selected {
        selection_mark(p, rect);
    }
    let indent = if nested { 20.0 } else { 0.0 };
    folder(
        p,
        pos2(rect.left() + indent + 8.0, rect.center().y - 6.5),
        if selected { TEXT } else { MUTED },
    );
    let left = rect.left() + indent + 33.0;
    let right = rect.right() - 8.0;
    let reserve = if recent {
        60.0
    } else if row.branch_count.is_some() {
        48.0
    } else {
        0.0
    };
    let dirty = row.changes.unwrap_or(0) > 0;
    let mut sync = Vec::new();
    if let Some(tracking) = row.tracking {
        if tracking.ahead > 0 {
            sync.push(format!("↑{}", tracking.ahead));
        }
        if tracking.behind > 0 {
            sync.push(format!("↓{}", tracking.behind));
        }
    }
    let sync = sync.join(" ");
    let y = if compact {
        rect.center().y
    } else {
        rect.top() + 10.5
    };
    let available = right - reserve - left;
    let extra = if compact && !sync.is_empty() {
        p.layout_no_wrap(sync.clone(), FontId::proportional(11.5), MUTED)
            .size()
            .x
            + 10.0
    } else {
        0.0
    };
    let name_width = available - extra - if dirty { 12.0 } else { 0.0 };
    let mut elided = line(
        p,
        pos2(left, y),
        &row.name,
        semibold(13.5),
        TEXT,
        name_width,
    );
    let end = left
        + p.layout_no_wrap(row.name.clone(), semibold(13.5), TEXT)
            .size()
            .x
            .min(name_width);
    if dirty {
        p.circle_filled(pos2(end + 7.0, y), 2.4, WARNING);
    }
    if recent {
        p.text(
            pos2(right, rect.center().y),
            Align2::RIGHT_CENTER,
            if row.last_opened == Some(0) {
                String::new()
            } else {
                relative_time(row.last_opened, now)
            },
            FontId::proportional(11.5),
            MUTED,
        );
    }
    if compact {
        if !sync.is_empty() {
            p.text(
                pos2(end + if dirty { 16.0 } else { 8.0 }, y),
                Align2::LEFT_CENTER,
                &sync,
                FontId::proportional(11.5),
                MUTED,
            );
        }
    } else {
        let branch_label = [row.branch.as_str(), sync.as_str()]
            .into_iter()
            .filter(|v| !v.is_empty())
            .collect::<Vec<_>>()
            .join("  ");
        let text = [branch_label.as_str(), &row.detail]
            .into_iter()
            .filter(|v| !v.is_empty())
            .collect::<Vec<_>>()
            .join("  ·  ");
        elided |= line(
            p,
            pos2(left, rect.top() + 27.0),
            &text,
            FontId::proportional(11.5),
            MUTED,
            available,
        );
        if let Some(count) = row.branch_count {
            let badge_color = MUTED;
            let label = count.to_string();
            let galley = p.layout_no_wrap(label, FontId::proportional(12.0), badge_color);
            let text_w = galley.size().x;
            branch(
                p,
                pos2(right - text_w - 14.0, rect.center().y - 5.5),
                badge_color,
                row_bg,
            );
            p.galley(
                pos2(right - text_w, rect.center().y - galley.size().y * 0.5),
                galley,
                badge_color,
            );
        }
    }
    if elided || duplicate || dirty || !sync.is_empty() {
        let mut tooltip = vec![row.detail.clone()];
        if dirty {
            tooltip.push("Uncommitted changes".into());
        }
        if let Some(t) = row.tracking.filter(|_| !sync.is_empty()) {
            tooltip.push(format!("{} ahead · {} behind upstream", t.ahead, t.behind));
        }
        response.on_hover_text(tooltip.join("\n"))
    } else {
        response
    }
}
fn folder(p: &egui::Painter, at: egui::Pos2, color: Color32) {
    let s = Stroke::new(1.35_f32, color);
    let pts = vec![
        at + vec2(0.5, 2.5),
        at + vec2(0.8, 1.4),
        at + vec2(1.9, 0.8),
        at + vec2(5.6, 0.8),
        at + vec2(6.5, 1.2),
        at + vec2(8.0, 3.0),
        at + vec2(8.8, 3.3),
        at + vec2(14.3, 3.3),
        at + vec2(15.4, 3.8),
        at + vec2(15.9, 4.9),
        at + vec2(15.9, 11.2),
        at + vec2(15.4, 12.3),
        at + vec2(14.3, 12.8),
        at + vec2(2.1, 12.8),
        at + vec2(1.0, 12.3),
        at + vec2(0.5, 11.2),
    ];
    p.add(egui::epaint::PathShape::closed_line(pts, s));
}
fn branch(p: &egui::Painter, at: egui::Pos2, color: Color32, bg: Color32) {
    let s = Stroke::new(1.15_f32, color);
    p.line_segment([at + vec2(1.8, 2.8), at + vec2(1.8, 8.2)], s);
    p.add(egui::epaint::CubicBezierShape::from_points_stroke(
        [
            at + vec2(1.8, 7.6),
            at + vec2(1.8, 4.8),
            at + vec2(6.8, 6.2),
            at + vec2(6.8, 2.8),
        ],
        false,
        Color32::TRANSPARENT,
        s,
    ));
    for offset in [vec2(1.8, 1.8), vec2(1.8, 9.2), vec2(6.8, 1.8)] {
        p.circle_filled(at + offset, 1.65, bg);
        p.circle_stroke(at + offset, 1.65, s);
    }
}
pub fn fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let candidates: &[(&str, &str)] = if cfg!(windows) {
        &[
            (
                "C:/Windows/Fonts/segoeui.ttf",
                "C:/Windows/Fonts/seguisb.ttf",
            ),
            (
                "C:/Windows/Fonts/segoeui.ttf",
                "C:/Windows/Fonts/segoeuib.ttf",
            ),
        ]
    } else {
        &[
            (
                "/System/Library/Fonts/SFNS.ttf",
                "/System/Library/Fonts/SFNS.ttf",
            ),
            (
                "/System/Library/Fonts/Helvetica.ttc",
                "/System/Library/Fonts/Helvetica.ttc",
            ),
        ]
    };
    let mut fallback = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    for (normal, _) in candidates {
        if let Ok(data) = std::fs::read(normal) {
            fonts
                .font_data
                .insert("system".into(), egui::FontData::from_owned(data).into());
            fallback.insert(0, "system".into());
            break;
        }
    }
    let regular = fallback.clone();
    let mut heading = fallback;
    for (_, bold) in candidates {
        if let Ok(data) = std::fs::read(bold) {
            fonts.font_data.insert(
                "system-semibold".into(),
                egui::FontData::from_owned(data).into(),
            );
            heading.insert(0, "system-semibold".into());
            break;
        }
    }
    fonts.families.insert(FontFamily::Proportional, regular);
    fonts
        .families
        .insert(FontFamily::Name("heading".into()), heading);
    ctx.set_fonts(fonts);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn filters_combine_without_guessing_missing_git_state() {
        let mut row = crate::preview_catalogue().open[0].clone();
        assert!(!matches(&row, "!clean"));
        assert!(!matches(&row, "!dirty"));
        row.changes = Some(3);
        row.pin_order = Some(0);
        row.tracking = Some(crate::model::Tracking {
            ahead: 2,
            behind: 1,
        });
        assert!(matches(&row, "agent @MAIN !dirty !pinned !ahead !behind"));
        assert!(!matches(&row, "@agent"));
        row.changes = Some(0);
        assert!(matches(&row, "!clean"));
        assert!(!matches(&row, "!dirty"));
    }

    #[test]
    fn drag_reorders_pins_groups_and_members_without_opening_them() {
        use egui::{Event, PointerButton};
        for (list, start, end) in [
            (List::Pins, 108., 156.),
            (List::Groups, 102., 140.),
            (List::Members(0), 137., 184.),
        ] {
            let ctx = egui::Context::default();
            ctx.global_style_mut(|s| s.spacing.item_spacing = vec2(0., 0.));
            fonts(&ctx);
            let mut data = crate::preview_catalogue();
            let mut popover = Popover {
                visible: true,
                ..Default::default()
            };
            if list == List::Pins {
                data.open[0].pin_order = Some(1);
                data.recent[0].pin_order = Some(0);
                let sorted = sections(&data, "", &HashSet::new());
                assert_eq!(sorted[0].1[0].select(false).kind, "recent");
            } else {
                for name in ["Team", "Side"] {
                    data.groups.push(SavedGroup {
                        name: name.into(),
                        members: data.open[..2].to_vec(),
                    });
                }
                if matches!(list, List::Members(_)) {
                    popover.expanded.insert("Team".into());
                }
            }
            let mut frame = |events| {
                let _ = crate::test_frame(
                    &ctx,
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            egui::Pos2::ZERO,
                            vec2(WIDTH, HEIGHT),
                        )),
                        events,
                        ..Default::default()
                    },
                    |root| {
                        assert!(popover.ui(root, &data, None, 0, false).is_none());
                    },
                );
            };
            let pos = |y| pos2(66., y);
            let button = |y, pressed| Event::PointerButton {
                pos: pos(y),
                pressed,
                button: PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
            };
            frame(vec![]);
            frame(vec![Event::PointerMoved(pos(start)), button(start, true)]);
            frame(vec![Event::PointerMoved(pos(start + 9.))]);
            frame(vec![Event::PointerMoved(pos(end))]);
            frame(vec![button(end, false)]);
            assert_eq!(
                popover.reorder,
                Some(Reorder {
                    list,
                    from: 0,
                    to: 1
                })
            );
        }
    }

    #[test]
    fn pinned_open_and_closed_results_keep_their_original_actions() {
        let mut data = crate::preview_catalogue();
        data.open[1].pin_order = Some(0);
        data.recent[0].pin_order = Some(1);
        let groups = sections(&data, "", &HashSet::new());
        assert_eq!(groups[0].1.len(), 2);
        assert_eq!(groups[0].1[0].select(false).kind, "open");
        assert_eq!(groups[0].1[1].select(false).kind, "recent");
        assert_eq!(groups[2].1.len(), 2);
        assert_eq!(groups[3].1.len(), 4);
        let filtered = sections(&data, "sample-portfolio", &HashSet::new());
        assert_eq!(filtered[0].1.len(), 1);
        assert!(filtered[3].1.is_empty());
    }
    #[test]
    fn long_workspace_list_scrolls_without_resizing_the_panel() {
        let ctx = egui::Context::default();
        ctx.global_style_mut(|s| s.spacing.item_spacing = vec2(0.0, 0.0));
        fonts(&ctx);
        let mut data = crate::preview_catalogue();
        let template = data.open[0].clone();
        data.open = (0..24)
            .map(|i| RepositoryRow {
                id: i.to_string(),
                name: format!("Repo {i}"),
                ..template.clone()
            })
            .collect();
        let mut popover = Popover {
            visible: true,
            ..Default::default()
        };
        let mut frame = |events| {
            let output = crate::test_frame(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(WIDTH, HEIGHT))),
                    events,
                    ..Default::default()
                },
                |root| {
                    popover.ui(root, &data, None, 0, false);
                },
            );
            assert!(!output
                .viewport_output
                .values()
                .flat_map(|v| &v.commands)
                .any(|c| matches!(c, egui::ViewportCommand::InnerSize(_))));
            let y = |label: &str| {
                output.shapes.iter().find_map(|s| match &s.shape {
                    egui::Shape::Text(text) if text.galley.text() == label => Some(text.pos.y),
                    _ => None,
                })
            };
            (
                y("Repo 4"),
                y("+ New workspace"),
                y("Ctrl+K").or_else(|| y("⌘K")),
            )
        };
        let pos = pos2(100.0, 130.0);
        frame(vec![egui::Event::PointerMoved(pos)]);
        let before = frame(vec![]);
        frame(vec![egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            delta: vec2(0.0, -90.0),
            modifiers: egui::Modifiers::NONE,
        }]);
        let after = frame(vec![]);
        assert!(after.0.unwrap() < before.0.unwrap());
        assert_eq!(before.1.unwrap(), after.1.unwrap());
        assert_eq!(before.2.unwrap(), after.2.unwrap());
    }
    #[test]
    fn workspace_expands_inline_and_routes_members_without_duplicate_rows() {
        use egui::{Event, PointerButton};
        let ctx = egui::Context::default();
        ctx.global_style_mut(|s| s.spacing.item_spacing = vec2(0.0, 0.0));
        fonts(&ctx);
        let mut data = crate::preview_catalogue();
        data.open.truncate(1);
        data.recent.truncate(1);
        data.groups.push(SavedGroup {
            name: "Team".into(),
            members: vec![data.open[0].clone(), data.recent[0].clone()],
        });
        let mut popover = Popover {
            visible: true,
            ..Default::default()
        };
        let mut frame = |events| {
            let mut selected = None;
            let _ = crate::test_frame(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(WIDTH, 375.0))),
                    events,
                    ..Default::default()
                },
                |root| {
                    selected = popover.ui(root, &data, None, 0, false);
                },
            );
            (selected, popover.expanded.contains("Team"))
        };
        let click = |y, button| {
            let pos = pos2(90.0, y);
            let mut events = vec![Event::PointerMoved(pos)];
            for pressed in [true, false] {
                events.push(Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            events
        };
        let top = 16.0 + SEARCH_HEIGHT + LIST_TOP + HEADER;
        let header = top + RECENT_ROW / 2.0;
        let first = top + RECENT_ROW + OPEN_ROW / 2.0;
        let second = top + RECENT_ROW + OPEN_ROW + RECENT_ROW / 2.0;
        assert_eq!(frame(vec![]), (None, false));
        assert_eq!(frame(click(header, PointerButton::Primary)), (None, true));
        frame(vec![]);
        assert_eq!(
            frame(click(first, PointerButton::Primary)).0.unwrap(),
            Selection {
                kind: "open",
                id: data.open[0].id.clone()
            }
        );
        assert_eq!(
            frame(click(second, PointerButton::Secondary))
                .0
                .unwrap()
                .kind,
            "recentBranches"
        );
        assert_eq!(
            frame(click(second, PointerButton::Primary)).0.unwrap(),
            Selection {
                kind: "recent",
                id: data.recent[0].id.clone()
            }
        );
        assert_eq!(
            frame(click(header, PointerButton::Secondary))
                .0
                .unwrap()
                .kind,
            "workspaceMenu"
        );
        assert_eq!(frame(click(header, PointerButton::Primary)), (None, false));
        let rows = sections(&data, "", &HashSet::from(["Team".into()]));
        assert_eq!(rows[1].1.len(), 3);
        assert!(rows[2].1.is_empty() && rows[3].1.is_empty());
        assert_eq!(sections(&data, "TEAM", &HashSet::new())[1].1.len(), 1);
        assert_eq!(
            sections(&data, "agent-platform", &HashSet::new())[2]
                .1
                .len(),
            1
        );
    }
    #[test]
    fn right_click_requests_actions_without_opening_a_workspace() {
        let ctx = egui::Context::default();
        let mut style = (*ctx.global_style()).clone();
        style.spacing.item_spacing = vec2(0.0, 0.0);
        ctx.set_global_style(style);
        fonts(&ctx);
        let row = |id: &str| RepositoryRow {
            id: id.into(),
            name: id.into(),
            detail: "/repo".into(),
            branch: "main".into(),
            active: false,
            changes: None,
            tracking: None,
            branch_count: Some(2),
            last_opened: None,
            pin_order: None,
        };
        let catalogue = Catalogue {
            groups: vec![],
            open: vec![row("open")],
            recent: vec![row("recent")],
            assigned_pull_request_count: Some(10),
        };
        let mut popover = Popover {
            visible: true,
            ..Default::default()
        };
        let frame = |popover: &mut Popover, events, blocked| {
            let mut result = None;
            let _ = crate::test_frame(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(WIDTH, 229.0))),
                    events,
                    ..Default::default()
                },
                |root| {
                    result = popover.ui(root, &catalogue, None, 0, blocked);
                },
            );
            result
        };
        let click = |y| {
            let pos = pos2(80.0, y);
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Secondary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Secondary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ]
        };
        frame(&mut popover, vec![], false);
        let open_center = 16.0 + SEARCH_HEIGHT + LIST_TOP + HEADER + OPEN_ROW * 0.5;
        let recent_center = open_center + OPEN_ROW * 0.5 + GROUP_GAP + HEADER + RECENT_ROW * 0.5;
        assert_eq!(
            frame(&mut popover, click(open_center), false),
            Some(Selection {
                kind: "branches",
                id: "open".into()
            })
        );
        assert!(popover.visible);
        assert_eq!(
            frame(&mut popover, click(recent_center), false),
            Some(Selection {
                kind: "recentBranches",
                id: "recent".into()
            })
        );
        assert!(frame(&mut popover, click(open_center), true).is_none());
        // The previous frame had a branch menu over the disabled footer.
        frame(&mut popover, vec![], false);

        let footer_click = |x| {
            let pos = pos2(x, 229.0 - 8.0 - FOOTER * 0.5);
            let mut events = vec![egui::Event::PointerMoved(pos)];
            for pressed in [true, false] {
                events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            events
        };
        assert_eq!(
            frame(&mut popover, footer_click(WIDTH - 27.0), false)
                .unwrap()
                .kind,
            "refreshPullRequests"
        );
        assert!(popover.visible);
        assert_eq!(
            frame(&mut popover, footer_click(40.0), false).unwrap().kind,
            "groups"
        );
        popover.pull_refresh_started = Some(std::time::Instant::now());
        assert!(frame(&mut popover, footer_click(WIDTH - 27.0), false).is_none());
        assert_eq!(
            frame(&mut popover, footer_click(WIDTH - 85.0), false)
                .unwrap()
                .kind,
            "pullRequests"
        );

        // Search is immediately editable and a keystroke plus Enter chooses from
        // the filtered rows, rather than opening the previously selected row.
        popover.focus_search = true;
        frame(&mut popover, vec![], false);
        assert_eq!(
            frame(
                &mut popover,
                vec![
                    egui::Event::Text("recent".into()),
                    egui::Event::Key {
                        key: Key::Enter,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    }
                ],
                false
            ),
            Some(Selection {
                kind: "recent",
                id: "recent".into()
            })
        );
    }
    #[test]
    fn search_matches_across_name_branch_and_path() {
        let row = RepositoryRow {
            id: "1".into(),
            name: "Agent Platform".into(),
            branch: "feature/tools".into(),
            detail: "/Code/agent-platform".into(),
            active: true,
            changes: Some(12),
            tracking: None,
            branch_count: Some(12),
            last_opened: None,
            pin_order: None,
        };
        assert!(matches(&row, "AGENT tools"));
        assert!(matches(&row, "/Code"));
        assert!(matches(&row, "~/Code"));
        assert!(!matches(&row, "backend"));
    }
    #[test]
    fn ages_and_position_are_clamped() {
        assert_eq!(relative_time(Some(0), 2 * 86400000), "2d ago");
        assert_eq!(relative_time(Some(0), 14 * 86400000), "2w ago");
        assert_eq!(relative_time(Some(100), 0), "now");
        assert_eq!(
            position([1900.0, 1040.0], [392.0, 421.0], [1920.0, 1080.0]),
            pos2(1528.0, 613.0)
        );
        let bottom = position([1900.0, 1040.0], [392.0, 421.0], [1920.0, 1080.0]);
        assert!(points_down(1040.0, bottom.y, 421.0));
        let top = position([1000.0, 24.0], [392.0, 421.0], [1920.0, 1080.0]);
        assert!(!points_down(24.0, top.y, 421.0));
    }
}
