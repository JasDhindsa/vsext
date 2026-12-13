use crate::{
    branches::Snapshot,
    popover::{line, search_icon, semibold},
    theme::{selection_mark, BORDER, DIVIDER, HOVER, MUTED, POPUP, SELECTED, TEXT, WARNING},
};
use eframe::egui::{self, vec2, Align2, Color32, FontId, Id, Sense, Stroke};
use std::path::PathBuf;

const WIDTH: f32 = 296.0;
const ROW: f32 = 28.0;

pub struct BranchMenu {
    pub request: u64,
    pub window: String,
    pub recent: bool,
    pub path: Option<PathBuf>,
    pub name: String,
    pub creating: bool,
    pub filter: String,
    pub focus_filter: bool,
    pub snapshot: Option<Snapshot>,
    pub error: Option<String>,
    pub busy: bool,
    pub visible: bool,
}

impl BranchMenu {
    pub fn ui(&mut self, ctx: &egui::Context) -> Option<String> {
        let height = ctx.content_rect().height();
        let modal = egui::Modal::new(Id::unique("repository-branches"))
            .backdrop_color(Color32::from_black_alpha(92))
            .frame(
                egui::Frame::new()
                    .fill(POPUP)
                    .stroke(Stroke::new(1.0_f32, BORDER))
                    .corner_radius(10.0)
                    .inner_margin(12),
            )
            .show(ctx, |ui| {
                ui.set_width(WIDTH);
                let (title, _) = ui.allocate_exact_size(vec2(WIDTH, 23.0), Sense::hover());
                line(
                    ui.painter(),
                    title.left_center(),
                    &self.name,
                    semibold(14.0),
                    TEXT,
                    WIDTH,
                );
                if let Some(error) = &self.error {
                    ui.add_space(5.0);
                    ui.label(egui::RichText::new(error).color(WARNING));
                }
                let Some(snapshot) = &self.snapshot else {
                    if self.error.is_none() {
                        ui.add_space(5.0);
                        ui.label(egui::RichText::new("Loading branches…").color(MUTED));
                    }
                    return None;
                };
                if snapshot.branches.is_empty() && !self.creating {
                    ui.label(egui::RichText::new("No local branches").color(MUTED));
                    return None;
                }
                if self.busy {
                    ui.label(egui::RichText::new("Switching…").color(MUTED));
                } else if let Some(blocker) = &snapshot.blocker {
                    ui.label(egui::RichText::new(blocker).color(WARNING));
                    ui.label(
                        egui::RichText::new("Switching requires a clean working tree.")
                            .color(MUTED),
                    );
                }
                ui.add_space(4.0);
                let (search, _) = ui.allocate_exact_size(vec2(WIDTH, 32.0), Sense::hover());
                if !self.creating {
                    search_icon(ui.painter(), search.left_center() + vec2(10.0, -1.0));
                }
                let input = search.shrink2(vec2(0.0, 2.0));
                let input = egui::Rect::from_min_max(
                    input.min + vec2(if self.creating { 8.0 } else { 25.0 }, 0.0),
                    input.max,
                );
                let filter = ui.put(
                    input,
                    egui::TextEdit::singleline(&mut self.filter)
                        .id_salt(self.request)
                        .frame(egui::Frame::NONE)
                        .margin(egui::Margin::ZERO)
                        .align(Align2::LEFT_CENTER)
                        .font(FontId::proportional(13.0))
                        .text_color(TEXT)
                        .hint_text(
                            egui::RichText::new(if self.creating {
                                "New branch name…"
                            } else {
                                "Find a branch…"
                            })
                            .color(MUTED)
                            .size(13.0),
                        ),
                );
                if self.focus_filter {
                    filter.request_focus();
                    self.focus_filter = false;
                }
                ui.painter().hline(
                    search.x_range(),
                    search.bottom(),
                    Stroke::new(0.75_f32, DIVIDER),
                );
                ui.add_space(5.0);
                if self.creating {
                    let enabled =
                        !self.busy && snapshot.blocker.is_none() && !self.filter.trim().is_empty();
                    let button = ui.add_enabled(
                        enabled,
                        egui::Button::new("Create and switch").min_size(vec2(WIDTH, 30.0)),
                    );
                    if enabled
                        && (button.clicked()
                            || (filter.lost_focus()
                                && ctx.input(|i| i.key_pressed(egui::Key::Enter))))
                    {
                        return Some(self.filter.trim().to_owned());
                    }
                    return None;
                }
                let query = self.filter.trim().to_lowercase();
                let mut branches: Vec<_> = snapshot
                    .branches
                    .iter()
                    .filter(|branch| branch.to_lowercase().contains(&query))
                    .collect();
                branches.sort_by_key(|branch| snapshot.current.as_ref() != Some(*branch));
                if branches.is_empty() {
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new("No matching branches").color(MUTED));
                    return None;
                }
                let max_height = (height
                    - if snapshot.blocker.is_some() || self.error.is_some() {
                        205.0
                    } else {
                        144.0
                    })
                .clamp(30.0, 224.0);
                let list_height = (branches.len() as f32 * ROW).min(max_height);
                egui::ScrollArea::vertical()
                    .id_salt(("branch-list", self.request))
                    .max_height(list_height)
                    .min_scrolled_height(list_height)
                    .show(ui, |ui| {
                        for branch in branches {
                            let current = snapshot.current.as_ref() == Some(branch);
                            let available = snapshot.blocker.is_none() && !self.busy && !current;
                            let (rect, response) = ui.allocate_exact_size(
                                vec2(ui.available_width(), ROW),
                                if available {
                                    Sense::click()
                                } else {
                                    Sense::hover()
                                },
                            );
                            response.widget_info(|| {
                                egui::WidgetInfo::selected(
                                    egui::Role::Button,
                                    available,
                                    current,
                                    branch,
                                )
                            });
                            let painter = ui.painter();
                            if current || response.has_focus() {
                                painter.rect_filled(rect, 6.0, SELECTED);
                                if response.has_focus() {
                                    selection_mark(painter, rect);
                                }
                            } else if response.hovered() && available {
                                painter.rect_filled(rect, 6.0, HOVER);
                            }
                            let label_width = rect.width() - if current { 68.0 } else { 16.0 };
                            let truncated = line(
                                painter,
                                rect.left_center() + vec2(8.0, 0.0),
                                branch,
                                FontId::proportional(13.0),
                                if current || available { TEXT } else { MUTED },
                                label_width,
                            );
                            if current {
                                painter.text(
                                    rect.right_center() - vec2(8.0, 0.0),
                                    Align2::RIGHT_CENTER,
                                    "Current",
                                    FontId::proportional(11.5),
                                    MUTED,
                                );
                            }
                            if available && response.clicked() {
                                return Some(branch.clone());
                            }
                            if truncated {
                                response.on_hover_text(branch);
                            }
                        }
                        None
                    })
                    .inner
            });
        if modal.should_close() {
            self.visible = false;
        }
        modal.inner
    }
}
