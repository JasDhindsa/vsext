use crate::model::{Catalogue, RepositoryRow};
use crate::theme::{selection_mark, BORDER, DIVIDER, HOVER, MUTED, PANEL, SELECTED, TEXT, WARNING};
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, FontFamily, FontId, Id, Key, Rect, Sense, Stroke, StrokeKind,
};

pub const WIDTH: f32 = 392.0;

const PANEL_RADIUS: f32 = 12.0;
const OPEN_ROW: f32 = 38.0;
const RECENT_ROW: f32 = 29.0;
const HEADER: f32 = 24.0;
const SEARCH_HEIGHT: f32 = 46.0;
const LIST_INSET: f32 = 8.0;
const LIST_TOP: f32 = 4.0;
const GROUP_GAP: f32 = 8.0;
const EMPTY_HEIGHT: f32 = 40.0;
const FOOTER: f32 = 28.0;
const MAX_HEIGHT: f32 = 480.0;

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
    focus_search: bool,
    anchor: Option<[f32; 2]>,
    last_height: f32,
    pointer_down: bool,
    pointer_x: Option<f32>,
    pub opened_at: Option<std::time::Instant>,
    pub pull_refresh_started: Option<std::time::Instant>,
}
pub fn matches(row: &RepositoryRow, query: &str) -> bool {
    let text = format!("{} {} {}", row.name, row.branch, row.detail).to_lowercase();
    query
        .split_whitespace()
        .all(|word| text.contains(&word.to_lowercase()))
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
fn content_height(open: usize, recent: usize) -> f32 {
    let groups = usize::from(open > 0) + usize::from(recent > 0);
    let rows = if groups == 0 {
        EMPTY_HEIGHT
    } else {
        HEADER * groups as f32
            + OPEN_ROW * open as f32
            + RECENT_ROW * recent as f32
            + GROUP_GAP * groups.saturating_sub(1) as f32
    };
    (24.0 + SEARCH_HEIGHT + LIST_TOP + rows + LIST_INSET + FOOTER).min(MAX_HEIGHT)
}
pub fn height(catalogue: &Catalogue) -> f32 {
    content_height(catalogue.open.len(), catalogue.recent.len())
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
impl Popover {
    fn resize(&mut self, ctx: &egui::Context, h: f32) {
        self.last_height = h;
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
        self.selected = catalogue.open.iter().position(|r| r.active).unwrap_or(0);
        self.anchor = anchor;
        self.focus_search = search;
        self.opened_at = Some(std::time::Instant::now());
        self.resize(ctx, height(catalogue));
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        ctx.request_repaint();
    }
    pub fn hide(&mut self, ctx: &egui::Context) {
        self.visible = false;
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
    }
    pub fn pull_refreshing(&self) -> bool {
        self.pull_refresh_started
            .is_some_and(|start| start.elapsed().as_secs() < 30)
    }
    pub fn ui(
        &mut self,
        ctx: &egui::Context,
        catalogue: &Catalogue,
        status: Option<&str>,
        now: u64,
        blocked: bool,
    ) -> Option<Selection> {
        if !self.visible {
            return None;
        }
        if !blocked && ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.hide(ctx);
            return None;
        }
        if !blocked && ctx.input(|i| i.modifiers.command && i.key_pressed(Key::K)) {
            self.focus_search = true;
        }
        let mut activate = None;
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                let bounds = ui.max_rect();
                let panel = Rect::from_min_max(
                    bounds.min + vec2(8.0, if self.pointer_down { 8.0 } else { 16.0 }),
                    bounds.max - vec2(8.0, if self.pointer_down { 16.0 } else { 8.0 }),
                );
                let p = ui.painter();
                for (spread, alpha) in [(5.0, 6), (3.0, 9), (1.0, 14)] {
                    p.rect_filled(
                        panel.translate(vec2(0.0, 2.5)).expand(spread),
                        PANEL_RADIUS + spread,
                        Color32::from_black_alpha(alpha),
                    );
                }
                p.rect_filled(panel, PANEL_RADIUS, PANEL);
                p.rect_stroke(
                    panel,
                    PANEL_RADIUS,
                    Stroke::new(1.0_f32, BORDER),
                    StrokeKind::Inside,
                );
                let x = self.pointer_x.unwrap_or(panel.center().x);
                let edge = if self.pointer_down {
                    panel.bottom()
                } else {
                    panel.top()
                };
                let base = edge + if self.pointer_down { -1.5 } else { 1.5 };
                let tip = edge + if self.pointer_down { 8.0 } else { -8.0 };
                let caret = vec![pos2(x - 8.5, base), pos2(x, tip), pos2(x + 8.5, base)];
                p.add(egui::Shape::convex_polygon(
                    caret.clone(),
                    PANEL,
                    Stroke::NONE,
                ));
                p.add(egui::Shape::line(caret, Stroke::new(1.0_f32, BORDER)));
                let search = Rect::from_min_size(panel.min, vec2(panel.width(), SEARCH_HEIGHT));
                let search_id = Id::new("workspace-search");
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
                        .vertical_align(egui::Align::Center)
                        .margin(egui::Margin::ZERO)
                        .frame(false)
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
                let open: Vec<_> = catalogue
                    .open
                    .iter()
                    .filter(|row| matches(row, &self.query))
                    .collect();
                let recent: Vec<_> = catalogue
                    .recent
                    .iter()
                    .filter(|row| matches(row, &self.query))
                    .collect();
                let count = open.len() + recent.len();
                self.selected = self.selected.min(count.saturating_sub(1));
                let mut navigation = false;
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
                let height = content_height(open.len(), recent.len());
                if self.last_height != height {
                    self.resize(ctx, height);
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
                            let mut ordinal = 0;
                            for (rows, all_rows, is_recent, label) in [
                                (&open, &catalogue.open, false, "Open Workspaces"),
                                (&recent, &catalogue.recent, true, "Recent Workspaces"),
                            ] {
                                if rows.is_empty() {
                                    continue;
                                }
                                if ordinal > 0 {
                                    ui.add_space(GROUP_GAP);
                                }
                                section(ui, label);
                                for row in rows {
                                    let duplicate = all_rows
                                        .iter()
                                        .filter(|other| other.name == row.name)
                                        .count()
                                        > 1;
                                    let response = workspace_row(
                                        ui,
                                        row,
                                        is_recent,
                                        self.selected == ordinal,
                                        now,
                                        duplicate,
                                    );
                                    if (navigation || edit.changed()) && self.selected == ordinal {
                                        response.scroll_to_me(Some(egui::Align::Center));
                                    }
                                    if !blocked && response.clicked() {
                                        activate = Some(Selection {
                                            kind: if is_recent { "recent" } else { "open" },
                                            id: row.id.clone(),
                                        });
                                    }
                                    if !blocked && response.secondary_clicked() {
                                        self.selected = ordinal;
                                        activate = Some(Selection {
                                            kind: if is_recent {
                                                "recentBranches"
                                            } else {
                                                "branches"
                                            },
                                            id: row.id.clone(),
                                        });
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
                    if count > 0 {
                        p.text(
                            footer,
                            Align2::LEFT_CENTER,
                            "Right-click for branches",
                            FontId::proportional(11.5),
                            MUTED,
                        );
                    }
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
                        Id::new("assigned-pull-requests"),
                        if blocked {
                            Sense::hover()
                        } else {
                            Sense::click()
                        },
                    );
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::WidgetType::Button,
                            !blocked,
                            format!("Assigned {label}"),
                        )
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
                    response
                        .on_hover_text("Assigned pull requests across open and recent workspaces");
                    let refreshing = self.pull_refreshing();
                    let enabled = !blocked && !refreshing;
                    let refresh = ui.interact(
                        refresh_rect,
                        Id::new("refresh-assigned-pulls"),
                        if enabled {
                            Sense::click()
                        } else {
                            Sense::hover()
                        },
                    );
                    refresh.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::WidgetType::Button,
                            enabled,
                            "Refresh assigned pull requests",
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
                        "Refreshing assigned pull requests…"
                    } else {
                        "Refresh assigned pull requests"
                    });
                }
                if !blocked
                    && activate.is_none()
                    && !ctx.memory(|memory| {
                        memory.has_focus(Id::new("assigned-pull-requests"))
                            || memory.has_focus(Id::new("refresh-assigned-pulls"))
                    })
                    && ctx.input(|input| input.key_pressed(Key::Enter))
                {
                    if let Some(row) = open.iter().chain(recent.iter()).nth(self.selected) {
                        activate = Some(Selection {
                            kind: if self.selected < open.len() {
                                "open"
                            } else {
                                "recent"
                            },
                            id: row.id.clone(),
                        });
                    }
                }
            });
        activate
    }
}
fn refresh_icon(painter: &egui::Painter, center: egui::Pos2, angle: f32, color: Color32) {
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
fn rule(painter: &egui::Painter, rect: Rect, y: f32) {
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
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(
        vec2(
            ui.available_width(),
            if recent { RECENT_ROW } else { OPEN_ROW },
        ),
        Sense::click(),
    );
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Button,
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
    folder(
        p,
        pos2(rect.left() + 8.0, rect.center().y - 6.5),
        if selected { TEXT } else { MUTED },
    );
    let left = rect.left() + 33.0;
    let right = rect.right() - 8.0;
    let reserve = if recent {
        60.0
    } else if row.branch_count.is_some() {
        48.0
    } else {
        0.0
    };
    let mut elided = line(
        p,
        pos2(
            left,
            if recent {
                rect.center().y
            } else {
                rect.top() + 10.5
            },
        ),
        &row.name,
        semibold(13.5),
        TEXT,
        right - reserve - left,
    );
    if recent {
        p.text(
            pos2(right, rect.center().y),
            Align2::RIGHT_CENTER,
            relative_time(row.last_opened, now),
            FontId::proportional(11.5),
            MUTED,
        );
    } else {
        let y = rect.top() + 27.0;
        let text = match (row.branch.is_empty(), row.detail.is_empty()) {
            (true, _) => row.detail.clone(),
            (_, true) => row.branch.clone(),
            _ => format!("{}  ·  {}", row.branch, row.detail),
        };
        elided |= line(
            p,
            pos2(left, y),
            &text,
            FontId::proportional(11.5),
            MUTED,
            right - reserve - left,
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
    if elided || duplicate {
        response.on_hover_text(if recent {
            format!("Reopen {}", row.detail)
        } else {
            row.detail.clone()
        })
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
    fn right_click_requests_branches_without_opening_a_workspace() {
        let ctx = egui::Context::default();
        let mut style = (*ctx.style()).clone();
        style.spacing.item_spacing = vec2(0.0, 0.0);
        ctx.set_style(style);
        fonts(&ctx);
        let row = |id: &str| RepositoryRow {
            id: id.into(),
            name: id.into(),
            detail: "/repo".into(),
            branch: "main".into(),
            active: false,
            changes: None,
            branch_count: Some(2),
            last_opened: None,
        };
        let catalogue = Catalogue {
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
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(WIDTH, 229.0))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    result = popover.ui(ctx, &catalogue, None, 0, blocked);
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
            detail: "~/Code/agent-platform".into(),
            active: true,
            changes: Some(12),
            branch_count: Some(12),
            last_opened: None,
        };
        assert!(matches(&row, "AGENT tools"));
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
