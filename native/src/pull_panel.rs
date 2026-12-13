use crate::{
    popover::{line, refresh_icon, relative_time, rule, semibold, Selection},
    theme::{selection_mark, ACCENT, HOVER, MUTED, SELECTED, TEXT, WARNING},
};
use eframe::egui::{self, pos2, vec2, Align2, FontId, Key, Rect, Sense, Stroke};
use serde::Deserialize;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Pull {
    pub repository: String,
    pub number: u64,
    title: String,
    author: String,
    updated: u64,
    status: Vec<String>,
    #[serde(default = "legacy_assigned")]
    assigned: bool,
    #[serde(default)]
    review_requested: bool,
}
fn legacy_assigned() -> bool {
    true
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
enum View {
    #[default]
    Assigned,
    Review,
    Search,
}
impl View {
    fn includes(self, pull: &Pull) -> bool {
        match self {
            Self::Assigned => pull.assigned,
            Self::Review => pull.review_requested,
            Self::Search => true,
        }
    }
}
pub fn smart_query(query: &str) -> bool {
    query
        .split_whitespace()
        .any(|word| word.starts_with('#') || word.eq_ignore_ascii_case("!review"))
}

impl Pull {
    pub fn key(&self) -> String {
        format!("{}#{}", self.repository, self.number)
    }
    fn matches(&self, query: &str) -> bool {
        let text = format!(
            "{} {} @{} {}",
            self.key(),
            self.title,
            self.author,
            self.status.join(" ")
        )
        .to_lowercase();
        query.split_whitespace().all(|word| {
            if word.eq_ignore_ascii_case("!review") {
                return self.review_requested;
            }
            if let Some(value) = word.strip_prefix('#') {
                if !value.is_empty() && value.bytes().all(|c| c.is_ascii_digit()) {
                    return value.parse::<u64>().ok() == Some(self.number);
                }
                return text.contains(&value.to_lowercase());
            }
            text.contains(&word.to_lowercase())
        })
    }
    fn selection(&self, browse: bool) -> Selection {
        Selection {
            kind: if browse {
                "browsePanelPull"
            } else {
                "reviewPanelPull"
            },
            id: self.key(),
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Page {
    request_id: u32,
    rows: Vec<Pull>,
    done: bool,
    notice: Option<String>,
    #[serde(default)]
    sign_in: bool,
    #[serde(default)]
    pending_checks: bool,
    #[serde(default)]
    retryable: bool,
}

#[derive(Default)]
pub struct Panel {
    pub rows: Vec<Pull>,
    pending: Vec<Pull>,
    pub loaded_at: Option<Instant>,
    pub loading: Option<Instant>,
    request_id: u32,
    pub notice: Option<String>,
    sign_in: bool,
    view: View,
    query: String,
    selected: usize,
    focus: bool,
}
const REFRESH: Duration = Duration::from_secs(180);
const TIMEOUT: Duration = Duration::from_secs(30);

impl Panel {
    pub fn review_count(&self) -> usize {
        self.rows.iter().filter(|r| r.review_requested).count()
    }
    pub fn open(&mut self) {
        self.view = if self.rows.iter().any(|r| r.assigned) || self.rows.is_empty() {
            View::Assigned
        } else {
            View::Review
        };
        self.query.clear();
        self.selected = 0;
        self.focus = true;
    }
    pub fn needs_refresh(&self) -> bool {
        match self.loading {
            Some(start) => start.elapsed() >= TIMEOUT,
            None => self.loaded_at.is_none_or(|t| t.elapsed() >= REFRESH),
        }
    }
    pub fn start(&mut self) -> u32 {
        self.request_id = rand::random();
        self.loading = Some(Instant::now());
        self.sign_in = false;
        self.pending.clear();
        self.notice = None;
        self.request_id
    }
    pub fn apply(&mut self, page: Page) -> bool {
        if page.request_id != self.request_id || self.loading.is_none() {
            return false;
        }
        if self.pending.len() + page.rows.len() > 10000
            || page.rows.iter().any(|r| {
                !crate::model::valid_repository(&r.repository)
                    || r.number == 0
                    || r.title.len() > 1024
                    || r.author.len() > 100
                    || r.status.len() > 3
            })
        {
            self.notice = Some("Could not read the PR list. Try refreshing.".into());
            self.pending.clear();
            self.loading = None;
            return false;
        }
        self.pending.extend(page.rows);
        if !page.done {
            return false;
        }
        // Publish the first list before GitHub finishes the optional checks.
        // On a warm refresh, keep the previous complete list until checks arrive.
        if page.pending_checks && self.loaded_at.is_some() {
            self.pending.clear();
            return false;
        }
        if !page.pending_checks {
            self.loading = None;
        }
        self.sign_in = page.sign_in;
        self.notice = page.notice;
        self.loaded_at = Some(Instant::now());
        if page.retryable && !self.sign_in && !self.rows.is_empty() {
            self.pending.clear();
            return true;
        }
        let selected = self
            .rows
            .iter()
            .filter(|r| self.view.includes(r) && r.matches(&self.query))
            .nth(self.selected)
            .map(Pull::key);
        let first = self.rows.is_empty();
        self.rows = std::mem::take(&mut self.pending);
        if first
            && self.view == View::Assigned
            && !self.rows.is_empty()
            && !self.rows.iter().any(|p| p.assigned)
        {
            self.view = View::Review;
        }
        self.selected = selected
            .and_then(|key| {
                self.rows
                    .iter()
                    .filter(|r| self.view.includes(r) && r.matches(&self.query))
                    .position(|r| r.key() == key)
            })
            .unwrap_or_default();
        true
    }
    fn action(kind: &'static str) -> Selection {
        Selection {
            kind,
            id: String::new(),
        }
    }
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        panel: Rect,
        now: u64,
        inline: Option<(&str, bool)>,
    ) -> Option<Selection> {
        let ctx = ui.ctx().clone();
        let mut action = None;
        if let Some(start) = self.loading {
            let remaining = TIMEOUT.saturating_sub(start.elapsed());
            if remaining.is_zero() {
                self.notice = Some("GitHub timed out. Refresh to retry.".into());
                self.loading = None;
                self.pending.clear();
            } else {
                ctx.request_repaint_after(Duration::from_millis(32));
            }
        }
        let header = Rect::from_min_size(panel.min, vec2(panel.width(), 46.0));
        let mut navigate;
        let mut list_top = header.bottom();
        if let Some((query, changed)) = inline {
            navigate = changed || self.view != View::Search || self.query != query;
            self.view = View::Search;
            if navigate {
                self.query = query.to_owned();
            }
        } else {
            let back =
                Rect::from_center_size(header.left_center() + vec2(22.0, 0.0), vec2(28.0, 28.0));
            let r = ui.interact(back, egui::Id::unique("pull-back"), Sense::click());
            r.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, true, "Back to workspaces")
            });
            if r.hovered() || r.has_focus() {
                ui.painter().rect_filled(back, 6.0, HOVER);
            }
            let center = back.center();
            let stroke = Stroke::new(1.4_f32, TEXT);
            ui.painter()
                .line_segment([center - vec2(6.0, 0.0), center + vec2(6.0, 0.0)], stroke);
            ui.painter().add(egui::Shape::line(
                vec![
                    center - vec2(1.0, 5.0),
                    center - vec2(6.0, 0.0),
                    center + vec2(-1.0, 5.0),
                ],
                stroke,
            ));
            if r.on_hover_text("Back to workspaces (Esc)").clicked() {
                return Some(Self::action("back"));
            }
            let edit = ui.put(
                Rect::from_min_max(header.min + vec2(43.0, 4.0), header.max - vec2(13.0, 4.0)),
                egui::TextEdit::singleline(&mut self.query)
                    .id_salt("pull-search")
                    .font(FontId::proportional(14.0))
                    .hint_text(egui::RichText::new("Search pull requests…").color(MUTED))
                    .text_color(TEXT)
                    .frame(egui::Frame::NONE)
                    .margin(egui::Margin::ZERO)
                    .align(Align2::LEFT_CENTER),
            );
            if self.focus || ctx.input(|i| i.modifiers.command && i.key_pressed(Key::K)) {
                edit.request_focus();
                self.focus = false;
            }
            rule(ui.painter(), panel, header.bottom());
            navigate = edit.changed();
            let tabs = Rect::from_min_size(
                header.left_bottom() + vec2(12., 4.),
                vec2(header.width() - 24., 28.),
            );
            list_top = tabs.bottom();
            let toggle = ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, Key::Tab));
            let mut next = self.view;
            for (index, (view, title)) in [
                (View::Assigned, "Assigned"),
                (View::Review, "Review requested"),
            ]
            .into_iter()
            .enumerate()
            {
                let rect = Rect::from_min_size(
                    tabs.min + vec2(index as f32 * tabs.width() * 0.5, 0.),
                    vec2(tabs.width() * 0.5, tabs.height()),
                )
                .shrink2(vec2(2., 0.));
                let response =
                    ui.interact(rect, egui::Id::unique(("pr-tab", index)), Sense::click());
                let active = self.view == view;
                let count = self.rows.iter().filter(|p| view.includes(p)).count();
                let label = format!("{title}  {count}");
                response.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::Tab, true, active, &label)
                });
                if active || response.hovered() || response.has_focus() {
                    ui.painter()
                        .rect_filled(rect, 6., if active { SELECTED } else { HOVER });
                }
                ui.painter().text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    label,
                    semibold(12.),
                    if active { TEXT } else { MUTED },
                );
                if response.clicked() || (toggle && !active) {
                    next = view;
                    edit.request_focus();
                }
            }
            if next != self.view {
                self.view = next;
                navigate = true;
            }
        }
        let visible: Vec<_> = self
            .rows
            .iter()
            .filter(|r| self.view.includes(r) && r.matches(&self.query))
            .collect();
        let count = visible.len();

        if navigate {
            self.selected = 0
        }
        self.selected = self.selected.min(count.saturating_sub(1));
        if count > 0 {
            if ctx.input(|i| i.key_pressed(Key::ArrowDown)) {
                self.selected = (self.selected + 1) % count;
                navigate = true;
            }
            if ctx.input(|i| i.key_pressed(Key::ArrowUp)) {
                self.selected = (self.selected + count - 1) % count;
                navigate = true;
            }
        }
        let footer = Rect::from_min_size(
            panel.left_bottom() - vec2(0.0, 32.0),
            vec2(panel.width(), 32.0),
        );
        let list = Rect::from_min_max(
            pos2(header.left() + 8., list_top + 6.),
            footer.right_top() - vec2(8.0, 6.0),
        );
        ui.scope_builder(egui::UiBuilder::new().max_rect(list), |ui| {
            egui::ScrollArea::vertical()
                .id_salt(("pull-list", self.view))
                .max_height(list.height())
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if count == 0 {
                        let message = if self.loading.is_some() && self.loaded_at.is_none() {
                            "Loading pull requests…"
                        } else if let Some(notice) = self.notice.as_deref() {
                            notice
                        } else if self.query.is_empty() {
                            if self.view == View::Review {
                                "No pending review requests"
                            } else {
                                "No open pull requests assigned to you"
                            }
                        } else {
                            "No matching pull requests"
                        };
                        ui.add_space((list.height() * 0.42).max(0.0));
                        ui.vertical_centered(|ui| {
                            ui.label(egui::RichText::new(message).color(MUTED).size(13.0));
                            if self.sign_in {
                                ui.add_space(10.0);
                                if ui.button("Sign in with GitHub").clicked() {
                                    action = Some(Self::action("signInPulls"));
                                }
                            }
                        });
                    }
                    for (index, pull) in visible.iter().enumerate() {
                        let selected = self.selected == index;
                        let response = pull_row(ui, pull, selected, now);
                        if selected && navigate {
                            response.scroll_to_me(Some(egui::Align::Center));
                        }
                        if response.clicked() || response.secondary_clicked() {
                            action = Some(pull.selection(response.secondary_clicked()));
                        }
                    }
                });
        });
        rule(ui.painter(), panel, footer.top());
        let label = if self.loading.is_some() {
            "Refreshing…".into()
        } else if self.notice.is_some() && !self.rows.is_empty() {
            self.notice.clone().unwrap_or_default()
        } else if self.query.is_empty() {
            if self.view == View::Review {
                format!("Awaiting review · {count}")
            } else {
                format!("Assigned to me · {count}")
            }
        } else {
            format!(
                "{count} of {} pull requests",
                self.rows.iter().filter(|r| self.view.includes(r)).count()
            )
        };
        line(
            ui.painter(),
            footer.left_center() + vec2(16.0, 0.0),
            &label,
            FontId::proportional(11.5),
            MUTED,
            footer.width() - 60.0,
        );
        let refresh =
            Rect::from_center_size(footer.right_center() - vec2(20.0, 0.0), vec2(24.0, 24.0));
        let r = ui.interact(
            refresh,
            egui::Id::unique("pull-reload"),
            if self.loading.is_some() {
                Sense::hover()
            } else {
                Sense::click()
            },
        );
        r.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::Button,
                self.loading.is_none(),
                "Refresh pull requests",
            )
        });
        if r.hovered() || r.has_focus() {
            ui.painter().rect_filled(refresh, 5.0, HOVER);
        }
        let angle = self
            .loading
            .map_or(0.0, |t| t.elapsed().as_secs_f32() * std::f32::consts::TAU);
        refresh_icon(
            ui.painter(),
            refresh.center(),
            angle,
            if r.hovered() { TEXT } else { MUTED },
        );
        if r.on_hover_text("Refresh pull requests").clicked() {
            return Some(Self::action("refreshPanel"));
        }
        if action.is_none()
            && ctx.input(|i| i.key_pressed(Key::Enter))
            && !ctx.memory(|m| {
                m.has_focus(egui::Id::unique("pull-reload"))
                    || m.has_focus(egui::Id::unique("pull-back"))
                    || (0..2usize).any(|i| m.has_focus(egui::Id::unique(("pr-tab", i))))
            })
        {
            action = visible.get(self.selected).map(|p| p.selection(false));
        }
        action
    }
}

fn pull_row(ui: &mut egui::Ui, pull: &Pull, selected: bool, now: u64) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 50.0), Sense::click());
    let p = ui.painter();
    let title = format!("#{}  {}", pull.number, pull.title);
    let mut detail = pull.repository.clone();
    if !pull.author.is_empty() {
        detail.push_str(&format!("  ·  @{}", pull.author))
    }
    let statuses = pull.status.join(" · ");
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::Role::Button,
            true,
            selected,
            format!("{title}, {detail}, {statuses}"),
        )
    });
    if selected || response.hovered() {
        p.rect_filled(rect, 7.0, if selected { SELECTED } else { HOVER });
    }
    if selected {
        selection_mark(p, rect);
    }
    let left = rect.left() + 10.0;
    let right = rect.right() - 10.0;
    let first = rect.top() + 15.0;
    let second = rect.top() + 34.0;
    let age = relative_time((pull.updated > 0).then_some(pull.updated), now);
    let age_width = p
        .text(
            pos2(right, second),
            Align2::RIGHT_CENTER,
            age,
            FontId::proportional(11.5),
            MUTED,
        )
        .width();
    line(
        p,
        pos2(left, second),
        &detail,
        FontId::proportional(11.5),
        MUTED,
        right - left - age_width - 10.0,
    );
    let mut x = right;
    for status in pull.status.iter().rev() {
        let (symbol, color) = match status.as_str() {
            "Checks passed" => ("✓", MUTED),
            "Failed checks" => ("×", WARNING),
            "Pending checks" => ("◷", MUTED),
            "Changes requested" => ("↺", WARNING),
            "Approved" => ("✓", ACCENT),
            "Conflict" => ("!", WARNING),
            _ => continue,
        };
        x -= 16.0;
        if status.ends_with("checks") || status == "Checks passed" {
            p.circle_stroke(pos2(x + 9.0, first), 6.0, Stroke::new(1.0_f32, color));
        }
        p.text(
            pos2(x + 9.0, first),
            Align2::CENTER_CENTER,
            symbol,
            semibold(if status == "Approved" { 14.0 } else { 11.5 }),
            color,
        );
    }
    line(
        p,
        pos2(left, first),
        &title,
        semibold(13.5),
        TEXT,
        x - left - 6.0,
    );
    response.on_hover_text(
        [
            title,
            detail,
            statuses,
            "Click to review · Right-click for GitHub".into(),
        ]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::popover::{Popover, HEIGHT, WIDTH};
    use egui::{Event, PointerButton};
    fn pull(number: u64) -> Pull {
        Pull {
            repository: "team/site".into(),
            number,
            title: format!("Improve test {number}"),
            author: "developer".into(),
            updated: 100,
            assigned: true,
            review_requested: false,
            status: vec!["Checks passed".into(), "Approved".into()],
        }
    }
    #[test]
    fn only_the_active_request_can_replace_the_complete_list() {
        let mut panel = Panel::default();
        let stale = panel.start();
        let request = panel.start();
        let page = |request_id, rows, done| Page {
            request_id,
            rows,
            done,
            notice: None,
            sign_in: false,
            pending_checks: false,
            retryable: false,
        };
        assert!(!panel.apply(page(stale, vec![pull(99)], true)));
        assert!(!panel.apply(page(request, vec![pull(3)], false)));
        assert!(panel.rows.is_empty());
        assert!(panel.apply(page(request, vec![pull(4)], true)));
        assert!(!panel.apply(page(request, vec![], true)));
        assert_eq!(panel.rows.len(), 2);
        assert!(panel.rows[0].matches("#3 DEVELOPER site approved"));
        assert!(!panel.rows[1].matches("#3"));
        let invalid = panel.start();
        let mut bad = pull(1);
        bad.repository = "../site".into();
        assert!(!panel.apply(page(invalid, vec![bad], true)));
        assert!(panel.notice.is_some());
        assert_eq!(panel.rows.len(), 2);
    }
    #[test]
    fn preloading_keeps_a_warm_list_and_selection_during_refresh() {
        let mut panel = Panel::default();
        let page = |request_id, rows, pending_checks| Page {
            request_id,
            rows,
            done: true,
            pending_checks,
            notice: None,
            sign_in: false,
            retryable: false,
        };
        assert!(panel.needs_refresh());
        let id = panel.start();
        panel.open();
        assert!(!panel.needs_refresh());
        assert!(panel.apply(page(id, vec![pull(1), pull(2)], true)));
        assert_eq!(panel.rows.len(), 2);
        assert!(panel.loading.is_some());
        panel.selected = 1;
        assert!(panel.apply(page(id, vec![pull(1), pull(2)], false)));
        assert_eq!(panel.selected, 1);
        assert!(!panel.needs_refresh());
        panel.loaded_at = Some(Instant::now() - REFRESH);
        assert!(panel.needs_refresh());
        let id = panel.start();
        assert!(!panel.apply(page(id, vec![pull(2)], true)));
        assert_eq!(panel.rows.len(), 2);
        assert!(panel.apply(page(id, vec![pull(2), pull(1)], false)));
        assert_eq!(panel.selected, 0);
        let id = panel.start();
        let mut failed = page(id, vec![], false);
        failed.retryable = true;
        failed.notice = Some("offline".into());
        assert!(panel.apply(failed));
        assert_eq!(panel.rows.len(), 2);
        let id = panel.start();
        assert!(panel.apply(page(id, vec![], false)));
        assert!(panel.rows.is_empty());
        assert!(!panel.needs_refresh());
        panel.loading = Some(Instant::now() - TIMEOUT);
        assert!(panel.needs_refresh());
    }
    #[test]
    fn review_tabs_and_inline_search_route_the_correct_pull() {
        let ctx = egui::Context::default();
        ctx.global_style_mut(|s| s.spacing.item_spacing = vec2(0., 0.));
        crate::popover::fonts(&ctx);
        let data = crate::preview_catalogue();
        let mut pop = Popover::default();
        pop.visible = true;
        let mut review = pull(42);
        review.title = "Auth fix".into();
        review.assigned = false;
        review.review_requested = true;
        assert!(review.matches("#auth !review"));
        assert!(!review.matches("#4"));
        assert!(!pull(42).matches("!review"));
        pop.pulls.rows = vec![pull(7), review];
        pop.pulls.open();
        pop.showing_pulls = true;
        let frame = |pop: &mut Popover, events| {
            let mut action = None;
            let _ = crate::test_frame(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(WIDTH, HEIGHT))),
                    events,
                    ..Default::default()
                },
                |root| {
                    action = pop.ui(root, &data, None, 0, false);
                },
            );
            action
        };
        let click = |x, y| {
            let pos = pos2(x, y);
            let mut events = vec![Event::PointerMoved(pos)];
            for pressed in [true, false] {
                events.push(Event::PointerButton {
                    pos,
                    pressed,
                    button: PointerButton::Primary,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            events
        };
        frame(&mut pop, vec![]);
        frame(&mut pop, click(278., 80.));
        assert_eq!(pop.pulls.view, View::Review);
        frame(&mut pop, vec![]);
        assert_eq!(
            frame(&mut pop, click(100., 122.)).unwrap().id,
            "team/site#42"
        );
        pop.showing_pulls = false;
        for (q, expected) in [
            ("#42", "team/site#42"),
            ("#auth", "team/site#42"),
            ("!review", "team/site#42"),
            ("#7", "team/site#7"),
        ] {
            pop.query = q.into();
            frame(&mut pop, vec![]);
            assert_eq!(frame(&mut pop, click(100., 92.)).unwrap().id, expected);
        }
    }
    #[test]
    fn native_list_search_refresh_review_browser_and_back() {
        let ctx = egui::Context::default();
        ctx.global_style_mut(|s| s.spacing.item_spacing = vec2(0.0, 0.0));
        crate::popover::fonts(&ctx);
        let data = crate::preview_catalogue();
        let mut ui = Popover::default();
        ui.visible = true;
        ui.query = "agent".into();
        ui.pulls.rows = (1..=20).map(pull).collect();
        ui.pulls.open();
        ui.showing_pulls = true;
        let mut frame = |events| {
            let mut selected = None;
            let output = crate::test_frame(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(WIDTH, HEIGHT))),
                    events,
                    ..Default::default()
                },
                |root| {
                    selected = ui.ui(root, &data, None, 1000, false);
                },
            );
            assert!(!output
                .viewport_output
                .values()
                .flat_map(|v| &v.commands)
                .any(|c| matches!(c, egui::ViewportCommand::InnerSize(_))));
            selected
        };
        let click = |x, y, button| {
            let pos = pos2(x, y);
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
        frame(vec![]);
        frame(vec![]);
        frame(vec![Event::Text("#17".into())]);
        frame(vec![]);
        let selected = frame(click(90.0, 122.0, PointerButton::Primary)).unwrap();
        assert_eq!(selected.id, "team/site#17");
        assert_eq!(selected.kind, "reviewPanelPull");
        assert_eq!(
            frame(click(90.0, 122.0, PointerButton::Secondary))
                .unwrap()
                .kind,
            "browsePanelPull"
        );
        assert_eq!(
            frame(click(WIDTH - 28.0, HEIGHT - 24.0, PointerButton::Primary))
                .unwrap()
                .kind,
            "refreshPanel"
        );
        assert!(frame(click(30.0, 39.0, PointerButton::Primary)).is_none());
        assert!(!ui.showing_pulls);
        assert_eq!(ui.pulls.rows.len(), 20);
        assert_eq!(ui.query, "agent");
    }
}
