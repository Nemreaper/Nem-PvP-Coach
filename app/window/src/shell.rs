//! The window frame: top bar and tabs, imports and news, keyboard, banners.
use crate::{
    APP_NAME,
    app::{App, Folder, News, Page, Toast, ToastKind},
    draw::*,
    export::{self, ExportOutcome},
    logger_addon::{self, AddonStatus},
    theme::*,
    updater::{self, UpdateStatus},
    util::*,
    worker::{Cmd, Msg},
};
use eframe::egui::{
    self, Align2, CornerRadius, Frame, Key, Margin, Rect, RichText, Sense, Stroke, Ui, pos2, vec2,
};
use engine::{Match, Outcome, Round};

pub const TOP_H: f32 = 54.0;
/// No click or key for this long means a new result may open by itself.
const BUSY_S: f64 = 20.0;
const TABS: [(Page, &str); 4] = [
    (Page::Matches, "Matches"),
    (Page::Review, "Review"),
    (Page::Trends, "Trends"),
    (Page::Settings, "Settings"),
];

impl App {
    pub fn choose_folder(&mut self) {
        if let Some(p) = rfd::FileDialog::new()
            .set_title("Choose your World of Warcraft folder")
            .pick_folder()
        {
            let logs = crate::paths::normalize_choice(&p);
            let _ = self.update_settings(|s| {
                s.logs_dir = Some(logs.clone());
            });
            self.logs = Some(logs.clone());
            self.folder = Folder::Unknown;
            self.error = None;
            self.pending_reset = false;
            self.reset_failed = false;
            self.worker_seen = false;
            self.export_source_cache = None;
            let _ = self.worker.tx.send(Cmd::SetLogs(logs));
        }
    }

    pub fn refresh(&mut self) {
        self.status = "Checking for new matches…".into();
        self.manual_refresh = true;
        self.pending_reset = false;
        self.reset_failed = false;
        self.export_source_cache = None;
        self.clear_failed_snapshot();
        let _ = self.worker.tx.send(Cmd::Refresh);
    }

    /// Forget the saved results and build them again from the logs that still exist.
    /// Keeps existing saved results visible until the worker confirms deletion succeeded.
    pub fn reset_database(&mut self) {
        self.status = "Resetting saved results…".into();
        self.error = None;
        self.pending_reset = true;
        self.reset_failed = false;
        let _ = self.worker.tx.send(Cmd::Reset);
    }

    pub(crate) fn keyboard(&mut self, ctx: &egui::Context) {
        if egui::Popup::is_any_open(ctx) {
            return;
        }
        let any_focus = ctx.memory(|m| m.focused().is_some());
        let key = |k| ctx.input(|i| i.key_pressed(k));
        let (up, down) = (!any_focus && key(Key::ArrowUp), !any_focus && key(Key::ArrowDown));
        match self.page {
            Page::Matches => {
                let enter = !any_focus && key(Key::Enter);
                if !(up || down || enter) {
                    return;
                }
                let cache = self.ensure_matches_cache();
                let list = &cache.visible;
                if list.is_empty() {
                    return;
                }
                let here = list.iter().position(|&i| Some(i) == self.sel);
                let next = match here {
                    None if up || down => Some(0),
                    Some(p) if up => Some(p.saturating_sub(1)),
                    Some(p) if down => Some((p + 1).min(list.len() - 1)),
                    _ => None,
                };
                if let Some(p) = next {
                    let target = list[p];
                    self.select(target);
                }
                if enter && here.is_some() {
                    self.review_list = None;
                    self.page = Page::Review;
                }
            }
            Page::Review => {
                // Up and Down walk the active match sequence (Trends list when opened from Trends,
                // else Matches list, else all allowed matches); Left and Right walk Shuffle rounds.
                if up || down {
                    let list: Vec<usize> = if let Some(rl) = &self.review_list
                        && self.sel.is_some_and(|s| rl.contains(&s))
                    {
                        rl.clone()
                    } else {
                        let cache = self.ensure_matches_cache();
                        if self.sel.is_some_and(|s| cache.visible.contains(&s)) {
                            cache.visible.clone()
                        } else {
                            (0..self.report.matches.len())
                                .rev()
                                .filter(|&i| {
                                    self.log_modes
                                        .allows_bracket(&self.report.matches[i].bracket)
                                })
                                .collect()
                        }
                    };
                    if let Some(p) = list.iter().position(|&i| Some(i) == self.sel) {
                        if up && p > 0 {
                            let target = list[p - 1];
                            self.select(target);
                        }
                        if down && p + 1 < list.len() {
                            let target = list[p + 1];
                            self.select(target);
                        }
                    }
                }
                let rounds = self.current().map_or(1, |m| m.rounds.len());
                if !any_focus && key(Key::ArrowLeft) && self.round > 0 {
                    self.set_round(self.round - 1);
                }
                if !any_focus && key(Key::ArrowRight) && self.round + 1 < rounds {
                    self.set_round(self.round + 1);
                }
                if key(Key::Escape) {
                    self.page = Page::Matches;
                }
            }
            Page::Trends | Page::Settings => {}
        }
    }

    fn top_bar(&mut self, ui: &mut Ui) {
        let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), TOP_H), Sense::hover());
        let p = ui.painter().clone();
        p.rect_filled(bar, 0.0, RAIL);
        p.hline(bar.x_range(), bar.bottom() - 0.5, Stroke::new(1.0, BORDER));
        let y = bar.center().y;
        hex_logo(&p, pos2(bar.left() + 39.0, y), 28.0);
        let mut x = bar.left() + 65.0;
        for (word, color) in [("NEM ", INK), ("PVP ", ORANGE), ("COACH", INK)] {
            let g = p.layout_job(job(word, display(16.0), color, 1.3));
            let w = g.size().x;
            p.galley(pos2(x, y - g.size().y / 2.0), g, color);
            x += w;
        }
        // Four tabs, centred.
        let w = 97.0;
        let left = bar.center().x - w * 2.0;
        for (i, (page, name)) in TABS.into_iter().enumerate() {
            let r =
                Rect::from_min_size(pos2(left + w * i as f32, bar.top()), vec2(w, bar.height()));
            let resp = ui
                .interact(r, ui.scope_id().with(("tab", i)), egui::Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let on = self.page == page;
            if on {
                p.rect_filled(
                    Rect::from_min_max(
                        pos2(r.left() + 2.0, r.bottom() - 2.0),
                        pos2(r.right() - 2.0, r.bottom()),
                    ),
                    0.0,
                    ORANGE,
                );
            }
            if resp.has_focus() {
                p.rect_stroke(
                    r.shrink2(vec2(3.0, 6.0)),
                    4.0,
                    Stroke::new(1.5, ORANGE_HI),
                    egui::StrokeKind::Inside,
                );
            }
            let color = if on || resp.hovered() { INK } else { INK2 };
            p.text(r.center(), Align2::CENTER_CENTER, name, semi(14.0), color);
            if resp.clicked() {
                self.page = page;
            }
        }
        // Refresh, then the watch state to its left.
        let button = Rect::from_min_max(
            pos2(bar.right() - 92.0, y - 14.0),
            pos2(bar.right() - 24.0, y + 14.0),
        );
        let resp = ui
            .interact(button, ui.scope_id().with("refresh"), egui::Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let fill = if resp.hovered() { SURFACE2 } else { SURFACE };
        p.rect_filled(button, 5.0, fill);
        p.rect_stroke(
            button,
            5.0,
            Stroke::new(
                if resp.has_focus() { 1.5 } else { 1.0 },
                if resp.has_focus() { ORANGE_HI } else { BORDER },
            ),
            egui::StrokeKind::Inside,
        );
        p.text(
            button.center(),
            Align2::CENTER_CENTER,
            "Refresh",
            body(13.0),
            INK,
        );
        if resp.clicked() {
            self.refresh();
        }
        let (dot, text) = match (&self.folder, self.importing) {
            (_, Some((d, t))) => (GOLD, format!("Reading log {} of {t}", d + 1)),
            (Folder::Missing, _) => (LOSS, "No WoW folder".into()),
            _ if self.error.is_some() => (LOSS, "Import failed".into()),
            _ => (WIN, "Watching WoW logs".into()),
        };
        let g = p.layout_no_wrap(text, body(13.0), INK2);
        let pill = Rect::from_min_max(
            pos2(button.left() - 14.0 - g.size().x - 34.0, y - 14.0),
            pos2(button.left() - 14.0, y + 14.0),
        );
        p.rect_filled(pill, 5.0, SURFACE);
        p.rect_stroke(
            pill,
            5.0,
            Stroke::new(1.0, BORDER),
            egui::StrokeKind::Inside,
        );
        p.circle_filled(pos2(pill.left() + 15.0, y), 4.0, dot);
        p.galley(pos2(pill.left() + 25.0, y - g.size().y / 2.0), g, INK2);
        ui.interact(pill, ui.scope_id().with("status"), egui::Sense::hover())
            .on_hover_text(&self.status);

        // Update pill: 8px left of the Watching WoW logs status pill.
        if let Some(upd_text) = self.updater.pill_text() {
            let is_err = matches!(self.updater.status, UpdateStatus::Error { .. });
            let (dot_col, fg, bg, border_idle, border_hi) = if is_err {
                (
                    LOSS,
                    LOSS,
                    egui::Color32::from_rgb(0x2A, 0x18, 0x1D),
                    LOSS,
                    LOSS,
                )
            } else {
                (ORANGE, ORANGE_HI, ORANGE_BG, ORANGE, ORANGE_HI)
            };
            let ug = p.layout_no_wrap(upd_text, semi(12.5), fg);
            let upd_w = ug.size().x + 34.0;
            let upd_pill = Rect::from_min_max(
                pos2(pill.left() - 8.0 - upd_w, y - 13.0),
                pos2(pill.left() - 8.0, y + 13.0),
            );
            let uresp = ui
                .interact(
                    upd_pill,
                    ui.scope_id().with("update_pill"),
                    egui::Sense::click(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let stroke_col = if uresp.hovered() || self.updater.drawer_open {
                border_hi
            } else {
                border_idle
            };
            p.rect_filled(upd_pill, 5.0, bg);
            p.rect_stroke(
                upd_pill,
                5.0,
                Stroke::new(1.0, stroke_col),
                egui::StrokeKind::Inside,
            );
            p.circle_filled(pos2(upd_pill.left() + 14.0, y), 4.0, dot_col);
            p.galley(
                pos2(upd_pill.left() + 24.0, y - ug.size().y / 2.0),
                ug,
                fg,
            );
            if uresp.clicked() {
                self.updater.drawer_open = !self.updater.drawer_open;
            }
        }
    }

    /// Non-blocking inline update drawer anchored directly below `top_bar`.
    pub(crate) fn update_drawer(&mut self, ui: &mut Ui) {
        if !self.updater.drawer_open {
            return;
        }
        let status = self.updater.status.clone();
        if matches!(
            status,
            UpdateStatus::Idle | UpdateStatus::Checking { .. } | UpdateStatus::UpToDate
        ) {
            return;
        }

        let err_fill = egui::Color32::from_rgb(0x2A, 0x18, 0x1D);
        let (fill, border) = match &status {
            UpdateStatus::Error { .. } => (err_fill, LOSS),
            _ => (SURFACE2, BORDER_HI),
        };

        let mut retry_check = false;
        let mut open_url = None;
        let mut dismiss_clicked = false;

        Frame::new()
            .inner_margin(Margin {
                left: 16,
                right: 16,
                top: 8,
                bottom: 2,
            })
            .show(ui, |ui| {
                Frame::new()
                    .fill(fill)
                    .stroke(Stroke::new(1.0, border))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::symmetric(14, 10))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        match &status {
                            UpdateStatus::Available(info) => {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(updater::label_version_available(
                                            &info.version,
                                        ))
                                        .font(semi(13.5))
                                        .color(INK),
                                    );
                                    ui.add_space(6.0);
                                    Frame::new()
                                        .fill(WELL)
                                        .stroke(Stroke::new(1.0, BORDER))
                                        .corner_radius(CornerRadius::same(4))
                                        .inner_margin(Margin::symmetric(7, 2))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 4.0;
                                                ui.label(
                                                    RichText::new(format!(
                                                        "v{}",
                                                        updater::CURRENT_VERSION
                                                    ))
                                                    .font(mono(12.0))
                                                    .color(INK2),
                                                );
                                                ui.label(
                                                    RichText::new("→")
                                                        .font(mono(12.0))
                                                        .color(MUTED),
                                                );
                                                ui.label(
                                                    RichText::new(format!("v{}", info.version))
                                                        .font(mono(12.0))
                                                        .color(ORANGE_HI),
                                                );
                                            });
                                        });
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let x_btn = egui::Button::new(
                                                RichText::new("×").font(semi(15.0)).color(MUTED),
                                            )
                                            .frame(false);
                                            if ui
                                                .add(x_btn)
                                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                .on_hover_text("Remind me next launch")
                                                .clicked()
                                            {
                                                dismiss_clicked = true;
                                            }
                                        },
                                    );
                                });
                                ui.add_space(4.0);
                                ui.horizontal(|ui| {
                                    if !info.summary.is_empty() {
                                        ui.label(
                                            RichText::new(&info.summary)
                                                .font(body(12.5))
                                                .color(INK2),
                                        );
                                        ui.add_space(6.0);
                                    }
                                    let link = egui::Button::new(
                                        RichText::new(updater::LINK_RELEASE_NOTES)
                                            .font(semi(12.5))
                                            .color(ORANGE_HI),
                                    )
                                    .frame(false);
                                    if ui
                                        .add(link)
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .clicked()
                                    {
                                        open_url = Some(info.release_url.clone());
                                    }
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let cta = egui::Button::new(
                                                RichText::new(updater::BTN_DOWNLOAD_ON_GITHUB)
                                                    .font(semi(13.0))
                                                    .color(BG),
                                            )
                                            .fill(ORANGE)
                                            .corner_radius(CornerRadius::same(5))
                                            .min_size(vec2(0.0, 28.0));
                                            if ui
                                                .add(cta)
                                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                .clicked()
                                            {
                                                open_url = Some(info.release_url.clone());
                                            }
                                        },
                                    );
                                });
                            }
                            UpdateStatus::Error {
                                message,
                                release_url,
                            } => {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(message).font(semi(13.0)).color(LOSS));
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let x_btn = egui::Button::new(
                                                RichText::new("×").font(semi(15.0)).color(MUTED),
                                            )
                                            .frame(false);
                                            if ui
                                                .add(x_btn)
                                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                .clicked()
                                            {
                                                dismiss_clicked = true;
                                            }
                                            if chip(ui, updater::BTN_OPEN_GITHUB_RELEASE, false) {
                                                open_url = Some(release_url.clone());
                                            }
                                            if chip(ui, updater::BTN_RETRY, false) {
                                                retry_check = true;
                                            }
                                        },
                                    );
                                });
                            }
                            UpdateStatus::Idle
                            | UpdateStatus::Checking { .. }
                            | UpdateStatus::UpToDate => {}
                        }
                    });
            });

        if retry_check {
            self.updater.start_check(true);
        } else if let Some(url) = open_url {
            updater::open_release_url(&url);
        } else if dismiss_clicked {
            self.updater.dismiss_drawer();
        }
    }

    /// Short confirmations, such as "No new matches" and match export notifications.
    fn toast(&mut self, ctx: &egui::Context, now: f64) {
        let Some(toast) = self.toast.clone() else {
            return;
        };
        if now - toast.since > toast.duration {
            self.toast = None;
            return;
        }
        let border = match toast.kind {
            ToastKind::Info => BORDER_HI,
            ToastKind::Success => WIN_BORDER,
            ToastKind::Warning => GOLD,
        };
        let font = match toast.kind {
            ToastKind::Info => semi(14.0),
            ToastKind::Success | ToastKind::Warning => semi(13.5),
        };
        let mut reveal: Option<std::path::PathBuf> = None;
        egui::Area::new(egui::Id::unique("toast"))
            .anchor(Align2::RIGHT_BOTTOM, vec2(-20.0, -16.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(SURFACE2)
                    .stroke(Stroke::new(1.0, border))
                    .corner_radius(6)
                    .inner_margin(Margin::symmetric(14, 9))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            if toast.kind == ToastKind::Warning {
                                let (dot_rect, _) =
                                    ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                                ui.painter().circle_filled(dot_rect.center(), 4.0, GOLD);
                            }
                            ui.label(RichText::new(&toast.text).font(font).color(INK));
                            if let Some(path) = &toast.reveal_path {
                                ui.add_space(4.0);
                                let g = ui.painter().layout_no_wrap(
                                    "Show in folder".into(),
                                    semi(13.0),
                                    ORANGE_HI,
                                );
                                let btn_size = vec2(g.size().x + 14.0, g.size().y + 6.0);
                                let (btn_rect, btn_resp) =
                                    ui.allocate_exact_size(btn_size, Sense::click());
                                let btn_resp =
                                    btn_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                                if btn_resp.hovered() {
                                    ui.painter().rect_filled(btn_rect, 4.0, ORANGE_BG);
                                }
                                ui.painter().galley(
                                    pos2(
                                        btn_rect.left() + 7.0,
                                        btn_rect.center().y - g.size().y / 2.0,
                                    ),
                                    g,
                                    ORANGE_HI,
                                );
                                if btn_resp.clicked() {
                                    reveal = Some(path.clone());
                                }
                            }
                        });
                    });
            });
        if let Some(path) = reveal {
            export::reveal_in_folder(&path);
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(500));
    }

    /// Tell the owner about a match or round that was finished or changed, whether or not
    /// it was already listed. Returns false when there is nothing of that kind.
    fn announce(&mut self, changed: &[String], viewed: Option<&str>, now: f64) -> bool {
        let finished = |r: &Round| r.complete || r.has_end;
        let matches = &self.report.matches;
        let Some((i, round)) = matches.iter().enumerate().rev().find_map(|(i, m)| {
            m.rounds
                .iter()
                .rposition(|r| finished(r) && changed.contains(&r.id))
                .map(|round| (i, round))
        }) else {
            return false;
        };
        // An older match must never be shown as if it were the latest result.
        let latest = matches.iter().rposition(|m| m.rounds.iter().any(finished));
        let m = &matches[i];
        if latest != Some(i) {
            let (day, _, time) = date_parts(&m.date);
            self.toast = Some(Toast::info(
                format!("Older match updated: {} · {day} {time}", m.map),
                now,
            ));
            return true;
        }
        let news = News {
            match_id: m.id.clone(),
            round,
            text: news_text(m, round),
            opened: now - self.last_input >= BUSY_S,
            since: now,
        };
        if news.opened {
            self.open(i);
            self.round = round;
        } else if viewed == Some(news.match_id.as_str()) {
            // Their round stays; the panel already draws the new data.
            self.focus = None;
        }
        self.toast = None;
        self.news = Some(news);
        true
    }

    /// The newest result, clearly, until it has been seen.
    pub(crate) fn news_banner(&mut self, ui: &mut Ui, now: f64) {
        let Some(n) = &self.news else { return };
        let Some(i) = self.report.matches.iter().position(|m| m.id == n.match_id) else {
            self.news = None;
            return;
        };
        let showing = self.page == Page::Review && self.sel == Some(i) && self.round == n.round;
        // An opened result fades after a while. One not yet seen stays.
        if (n.opened && now - n.since > 30.0) || (!n.opened && showing) {
            self.news = None;
            return;
        }
        let (text, opened, round) = (n.text.clone(), n.opened, n.round);
        let (mut open, mut dismiss) = (false, false);
        Frame::new()
            .fill(NEUTRAL_BG)
            .stroke(Stroke::new(2.0, GOLD))
            .inner_margin(Margin::symmetric(12, 7))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(text).font(display(17.0)).color(INK));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        dismiss = ui.button("Dismiss").clicked();
                        if !opened {
                            open = ui.button("Open").clicked();
                        }
                    });
                });
            });
        ui.add_space(6.0);
        if open {
            self.open(i);
            self.round = round;
        }
        if open || dismiss {
            self.news = None;
        }
    }

    pub(crate) fn poll(&mut self, now: f64) {
        self.updater.poll();
        while let Ok(outcome) = self.export_rx.try_recv() {
            match outcome {
                ExportOutcome::Exported {
                    match_id,
                    path,
                    file_name,
                    size_bytes,
                } => {
                    self.exporting.remove(&match_id);
                    if let Some(m) = self.report.matches.iter().find(|m| m.id == match_id) {
                        let keys = m
                            .rounds
                            .iter()
                            .map(crate::app::RoundSliceKey::from_round)
                            .collect();
                        self.export_source_cache = Some(((match_id, keys), true));
                    } else {
                        self.export_source_cache = None;
                    }
                    let kb = export::format_kb(size_bytes);
                    self.toast = Some(Toast::export_success(
                        format!("Exported {file_name} ({kb} KB)"),
                        now,
                        path,
                    ));
                }
                ExportOutcome::MissingLog { match_id } => {
                    self.exporting.remove(&match_id);
                    if let Some(m) = self.report.matches.iter().find(|m| m.id == match_id) {
                        let keys = m
                            .rounds
                            .iter()
                            .map(crate::app::RoundSliceKey::from_round)
                            .collect();
                        self.export_source_cache = Some(((match_id, keys), false));
                    } else {
                        self.export_source_cache = None;
                    }
                    self.toast = Some(Toast::export_warning(
                        "Can't export: original WoW combat log file was moved or deleted.",
                        now,
                    ));
                }
                ExportOutcome::Failed { match_id, message } => {
                    self.exporting.remove(&match_id);
                    self.toast = Some(Toast::export_warning(
                        format!("Can't export: {message}"),
                        now,
                    ));
                }
            }
        }
        self.poll_timelines();
        loop {
            match self.worker.rx.try_recv() {
                Ok(msg) => match msg {
                    Msg::InitialReport { report, load_ms } => {
                        self.db_loaded = true;
                        self.load_ms = load_ms;
                        if report.matches.is_empty() && !self.report.matches.is_empty() {
                            continue;
                        }
                        let prev = self.current().map(|m| m.id.clone());
                        let had_default = self.filters.spec == self.default_spec()
                            && self.rec_spec == self.default_spec();
                        self.report = (*report).into();
                        self.report_gen = self.report_gen.wrapping_add(1);
                        self.sel = prev
                            .as_ref()
                            .and_then(|id| self.report.matches.iter().position(|m| &m.id == id))
                            .or_else(|| self.visible().first().copied());
                        if had_default {
                            self.reset_specs();
                        }
                        self.export_source_cache = None;
                        self.apply_args();
                    }
                    Msg::Progress { done, total } => {
                        self.db_loaded = true;
                        self.worker_seen = true;
                        self.importing = Some((done, total));
                        self.folder = Folder::Ok;
                    }
                    Msg::Report {
                        report,
                        changed,
                        auto,
                        files,
                    } => {
                        self.db_loaded = true;
                        self.worker_seen = true;
                        // The very first import of a folder has nothing to compare with.
                        let first =
                            self.report.matches.is_empty() && !auto && !self.manual_refresh;
                        let prev = self.current().map(|m| m.id.clone());
                        let had_default = self.filters.spec == self.default_spec()
                            && self.rec_spec == self.default_spec();
                        self.report = (*report).into();
                        self.report_gen = self.report_gen.wrapping_add(1);
                        self.log_files = files;
                        self.folder = Folder::Ok;
                        self.importing = None;
                        self.error = None;
                        self.pending_reset = false;
                        self.reset_failed = false;
                        let n = self.report.matches.len();
                        self.sel = prev
                            .as_ref()
                            .and_then(|id| self.report.matches.iter().position(|m| &m.id == id))
                            .or(n.checked_sub(1));
                        if had_default {
                            self.reset_specs();
                        }
                        // Valid slices stay cached by (round_id, file, start, end); clear only errors.
                        self.clear_failed_snapshot();
                        self.export_source_cache = None;
                        self.status = watching(files);
                        let told = !first && self.announce(&changed, prev.as_deref(), now);
                        if !told && self.manual_refresh {
                            self.toast = Some(Toast::info("No new matches", now));
                        }
                        self.manual_refresh = false;
                        self.apply_args();
                    }
                    Msg::Idle { files } => {
                        self.db_loaded = true;
                        self.worker_seen = true;
                        self.folder = Folder::Ok;
                        self.log_files = files;
                        self.importing = None;
                        self.export_source_cache = None;
                        self.clear_failed_snapshot();
                        self.status = watching(files);
                        if self.manual_refresh {
                            self.toast = Some(Toast::info("No new matches", now));
                        }
                        self.manual_refresh = false;
                    }
                    Msg::ResetCleared => {
                        self.db_loaded = true;
                        self.worker_seen = true;
                        self.report = Default::default();
                        self.report_gen = self.report_gen.wrapping_add(1);
                        self.sel = None;
                        self.clear_all_snapshots();
                        self.export_source_cache = None;
                        self.news = None;
                        self.pending_reset = false;
                        self.reset_failed = false;
                        self.error = None;
                    }
                    Msg::NoFolder => {
                        self.db_loaded = true;
                        self.worker_seen = true;
                        self.folder = Folder::Missing;
                        self.importing = None;
                        self.pending_reset = false;
                        self.status = "No WoW folder chosen".into();
                        self.manual_refresh = false;
                    }
                    Msg::Error(e) => {
                        self.db_loaded = true;
                        self.worker_seen = true;
                        self.error = Some(e);
                        self.importing = None;
                        if self.pending_reset {
                            self.pending_reset = false;
                            self.reset_failed = true;
                        }
                        self.status = "Import failed".into();
                        self.manual_refresh = false;
                    }
                },
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.db_loaded = true;
                    self.worker_seen = true;
                    self.importing = None;
                    self.manual_refresh = false;
                    if self.error.is_none() {
                        self.error = Some(
                            "The background log importer stopped unexpectedly. Restart the app to resume watching logs."
                                .into(),
                        );
                    }
                    self.status = "Import thread stopped".into();
                    break;
                }
            }
        }
    }

    pub(crate) fn empty_state(&mut self, ui: &mut Ui) {
        let fix = "Install NemPvPLogger above or in Settings to auto-log PvP matches, or turn on your combat logger.";
        let logs = self
            .logs
            .as_ref()
            .map(|l| l.display().to_string())
            .unwrap_or_default();
        let stale = self.stale_rounds();
        // Saved history that cannot be shown is not the same as a new installation.
        let (title, text, choose, refresh): (String, String, bool, bool) = if stale > 0 {
            (
                "Your saved matches need their logs".into(),
                self.stale_text(stale),
                true,
                true,
            )
        } else if self.folder == Folder::Missing {
            if self.logs.is_some() {
                (
                    "World of Warcraft folder not found".into(),
                    format!(
                        "{APP_NAME} looked for combat logs in {logs}, but that folder does not exist. Choose your World of Warcraft folder. The _retail_ folder or the Logs folder works too."
                    ),
                    true,
                    true,
                )
            } else {
                #[cfg(windows)]
                let expected_logs = "World of Warcraft\\_retail_\\Logs";
                #[cfg(not(windows))]
                let expected_logs = "World of Warcraft/_retail_/Logs";
                (
                    "Where is World of Warcraft?".into(),
                    format!(
                        "{APP_NAME} reads the combat logs that WoW writes into {expected_logs}. It could not find that folder on this computer. Choose your World of Warcraft folder. The _retail_ folder or the Logs folder works too."
                    ),
                    true,
                    false,
                )
            }
        } else if self.importing.is_some() || !self.worker_seen {
            let p = self
                .importing
                .map(|(d, t)| format!(" File {} of {}.", d + 1, t))
                .unwrap_or_default();
            (
                "Reading your combat logs…".into(),
                format!(
                    "This takes a few seconds the first time.{p} Results appear here as soon as they are ready."
                ),
                false,
                false,
            )
        } else if self.log_files == 0 {
            (
                "No combat logs found".into(),
                format!(
                    "There is no WoWCombatLog file in {logs}. Combat logging was off. {fix} Your next match then shows up here by itself."
                ),
                true,
                true,
            )
        } else {
            (
                "No arena matches in your logs".into(),
                format!(
                    "{} combat logs were read, but none holds a rated arena match or Solo Shuffle. Combat logging may have been off during arena. {fix}",
                    self.log_files
                ),
                true,
                true,
            )
        };
        ui.add_space((ui.available_height() * 0.2).max(16.0));
        ui.vertical_centered(|ui| {
            let w = ui.available_width().min(640.0);
            ui.allocate_ui(vec2(w, 300.0), |ui| {
                Frame::new()
                    .fill(SURFACE)
                    .stroke(Stroke::new(1.0, BORDER))
                    .inner_margin(Margin::same(24))
                    .show(ui, |ui| {
                        ui.set_width(w - 50.0);
                        ui.vertical(|ui| {
                            ui.label(RichText::new(title).font(display(25.0)).color(INK));
                            ui.add_space(8.0);
                            wrapped(ui, &text, body(16.5), INK2);
                            ui.add_space(14.0);
                            ui.horizontal(|ui| {
                                if choose {
                                    let b = egui::Button::new(
                                        RichText::new("Choose folder…").font(semi(15.5)).color(BG),
                                    )
                                    .fill(ORANGE)
                                    .corner_radius(CornerRadius::same(1));
                                    if ui.add(b).clicked() {
                                        self.choose_folder();
                                    }
                                }
                                if refresh {
                                    let b = egui::Button::new(
                                        RichText::new("Refresh").font(semi(15.5)).color(INK),
                                    )
                                    .fill(SURFACE2)
                                    .stroke(Stroke::new(1.0, BORDER_HI))
                                    .corner_radius(CornerRadius::same(1));
                                    if ui.add(b).clicked() {
                                        self.refresh();
                                    }
                                }
                            });
                        });
                    });
            });
        });
    }

    /// Non-blocking first-run onboarding banner for NemPvPLogger (hidden on Settings).
    /// Full 2-line bar on Matches; slim single-line strip on Review and Trends so tight
    /// 1180x720 viewports keep maximum vertical room for Arena State and Trends cards.
    pub(crate) fn onboarding_banner(&mut self, ui: &mut Ui, now: f64) {
        if self.page == Page::Settings || self.logger_status != AddonStatus::NotInstalled {
            return;
        }
        let mut install_clicked = false;
        let mut browse_clicked = false;
        let mut skip_clicked = false;
        let full_path = self.addons_dir.as_ref().map(|p| p.display().to_string());
        let max_path_chars = ((ui.available_width() - 560.0) / 7.2).clamp(36.0, 96.0) as usize;
        let path_note = full_path
            .as_deref()
            .map(|s| logger_addon::truncate_path(s, max_path_chars));
        let has_addons_dir = self.addons_dir.is_some();
        let slim = self.page != Page::Matches;

        Frame::new()
            .inner_margin(Margin {
                left: 16,
                right: 16,
                top: if slim { 6 } else { 8 },
                bottom: 2,
            })
            .show(ui, |ui| {
                let resp = Frame::new()
                    .fill(ORANGE_BG)
                    .stroke(Stroke::new(1.0, ORANGE))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::symmetric(14, if slim { 6 } else { 8 }))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            if slim {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                ui.label(
                                    RichText::new("Auto-log PvP matches")
                                        .font(semi(13.0))
                                        .color(INK),
                                );
                                let sub = ui.label(
                                    RichText::new(
                                        "· Install NemPvPLogger for automatic PvP logs & Advanced Combat Logging.",
                                    )
                                    .font(body(12.0))
                                    .color(INK2),
                                );
                                if let Some(p) = &full_path {
                                    sub.on_hover_text(format!("Installs into: {p}"));
                                }
                            } else {
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 2.0;
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing.x = 8.0;
                                        ui.label(
                                            RichText::new("Auto-log PvP matches")
                                                .font(semi(13.5))
                                                .color(INK),
                                        );
                                        if let Some(p) = &path_note {
                                            let lbl = ui.label(
                                                RichText::new(p).font(mono(11.5)).color(MUTED),
                                            );
                                            if let Some(full) = &full_path {
                                                lbl.on_hover_text(full);
                                            }
                                        }
                                    });
                                    ui.label(
                                        RichText::new(
                                            "Install NemPvPLogger to auto-record PvP logs & ACL. Already logging PvP with Archon, WarcraftLogs, or another addon? Click Skip.",
                                        )
                                        .font(body(12.0))
                                        .color(INK2),
                                    );
                                });
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                let skip_label = if slim {
                                    "Skip"
                                } else {
                                    "Skip, I already log PvP"
                                };
                                let skip_btn = egui::Button::new(
                                    RichText::new(skip_label).font(body(12.0)).color(MUTED),
                                )
                                .frame(false);
                                if ui
                                    .add(skip_btn)
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .on_hover_text("Hide this prompt (already logging PvP)")
                                    .clicked()
                                {
                                    skip_clicked = true;
                                }
                                if !has_addons_dir && chip(ui, "Browse WoW folder…", false) {
                                    browse_clicked = true;
                                }
                                let cta = egui::Button::new(
                                    RichText::new("Install NemPvPLogger")
                                        .font(semi(12.5))
                                        .color(BG),
                                )
                                .fill(ORANGE)
                                .corner_radius(CornerRadius::same(5));
                                if ui
                                    .add(cta)
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    install_clicked = true;
                                }
                            });
                        });
                    })
                    .response;
                // 3px solid ORANGE left accent bar inset cleanly inside the rounded corners.
                let bar = Rect::from_min_size(
                    pos2(resp.rect.left() + 1.0, resp.rect.top() + 5.0),
                    vec2(3.0, (resp.rect.height() - 10.0).max(0.0)),
                );
                ui.painter().rect_filled(bar, 1.5, ORANGE);
            });
        ui.add_space(if slim { 2.0 } else { 4.0 });

        if install_clicked {
            self.install_or_update_logger(now);
        } else if browse_clicked {
            self.choose_addons_folder();
        } else if skip_clicked {
            self.skip_logger();
        }
    }

    pub(crate) fn settings_notice_banner(&mut self, ui: &mut Ui) {
        let Some(notice) = self.settings_notice.clone() else {
            return;
        };
        let mut dismiss = false;
        Frame::new()
            .fill(NEUTRAL_BG)
            .stroke(Stroke::new(1.0, GOLD))
            .inner_margin(Margin::symmetric(14, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Settings notice").font(semi(14.0)).color(GOLD));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        dismiss = ui.button("Dismiss").clicked();
                    });
                });
                wrapped(ui, &notice, body(13.5), INK);
            });
        ui.add_space(8.0);
        if dismiss {
            self.settings_notice = None;
        }
    }

    pub(crate) fn error_banner(&mut self, ui: &mut Ui) {
        let Some(e) = self.error.clone() else { return };
        Frame::new()
            .fill(LOSS_BG)
            .stroke(Stroke::new(1.0, LOSS_BORDER))
            .inner_margin(Margin::symmetric(14, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Import error").font(semi(14.5)).color(LOSS_TXT));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Try again").clicked() {
                            self.error = None;
                            if self.reset_failed {
                                self.reset_database();
                            } else {
                                self.refresh();
                            }
                        }
                    });
                });
                wrapped(
                    ui,
                    &format!("{e} Saved results are still shown. If a log uploader holds the file, close it and try again."),
                    body(14.0),
                    INK,
                );
            });
        ui.add_space(8.0);
    }
}

impl eframe::App for App {
    fn clear_color(&self, _v: &egui::Visuals) -> [f32; 4] {
        BG.to_normalized_gamma_f32()
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        // Above 2560x1440 at 100% (a 4K screen) text grows instead of only adding space.
        let native = ctx.content_rect().size() * ctx.zoom_factor();
        let zoom = self
            .zoom
            .unwrap_or_else(|| (native.x / 2560.0).min(native.y / 1440.0).clamp(1.0, 1.5));
        if (zoom - ctx.zoom_factor()).abs() > 0.02 {
            ctx.set_zoom_factor(zoom);
        }
        // Any click or key press counts as the owner being busy with the window.
        if ctx.input(|i| {
            i.pointer.any_pressed()
                || i.events
                    .iter()
                    .any(|e| matches!(e, egui::Event::Key { pressed: true, .. }))
        }) {
            self.last_input = now;
        }
        self.poll(now);
        self.keyboard(&ctx);
        egui::CentralPanel::default()
            .frame(Frame::new().fill(BG))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                self.top_bar(ui);
                self.update_drawer(ui);
                ui.spacing_mut().item_spacing.y = 4.0;
                self.onboarding_banner(ui, now);
                self.settings_notice_banner(ui);
                self.error_banner(ui);
                self.news_banner(ui, now);
                let body = ui.available_rect_before_wrap();
                at(ui, body, |ui| match self.page {
                    Page::Settings => crate::settings_view::show(self, ui, now),
                    _ if self.report.matches.is_empty() => {
                        // A failed import already explains itself in the banner above.
                        if self.error.is_none() {
                            self.empty_state(ui);
                        }
                    }
                    Page::Matches => crate::matches_view::show(self, ui),
                    Page::Review => crate::review_view::show(self, ui, now),
                    Page::Trends => crate::trends_view::show(self, ui),
                });
            });
        self.toast(&ctx, now);
        if self.focus.as_ref().is_some_and(|f| now - f.since < 1.6) {
            ctx.request_repaint();
        }
        self.frames += 1;
        if self.first_frame {
            self.first_frame = false;
            let ms = self.started.elapsed().as_secs_f64() * 1000.0;
            let _ = std::fs::write(
                self.data.join("startup.log"),
                format!(
                    "first frame after {ms:.0} ms (saved results loaded in {:.0} ms, {} matches)\n",
                    self.load_ms,
                    self.report.matches.len()
                ),
            );
        }
        if let Some(s) = &mut self.shot {
            let ready = self.db_loaded
                && self.worker_seen
                && self.importing.is_none()
                && self.timeline_inflight.is_none()
                && (self.pending_args.is_none() || self.frames > 400)
                && self.frames > 15;
            if ready && !s.requested {
                s.requested = true;
                let path = s.path.clone();
                let done = s.done.clone();
                let c2 = ctx.clone();
                ctx.request_screenshot(move |img| {
                    save_png(&path, &img);
                    *done.lock().unwrap() = true;
                    c2.request_repaint();
                });
            }
            if *s.done.lock().unwrap() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            ctx.request_repaint();
        }
    }
}

fn watching(files: usize) -> String {
    let s = if files == 1 { "" } else { "s" };
    format!("Watching · {files} log{s} read")
}

pub(crate) fn save_png(path: &std::path::Path, img: &egui::ColorImage) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let Ok(file) = std::fs::File::create(path) else {
        return;
    };
    let mut enc = png::Encoder::new(
        std::io::BufWriter::new(file),
        img.width() as u32,
        img.height() as u32,
    );
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let bytes: Vec<u8> = img
        .pixels()
        .iter()
        .flat_map(|c| [c.r(), c.g(), c.b(), 255])
        .collect();
    if let Ok(mut w) = enc.write_header() {
        let _ = w.write_image_data(&bytes);
    }
}

fn news_text(m: &Match, round: usize) -> String {
    let word = |o| match o {
        Outcome::Win => "WIN",
        Outcome::Loss => "LOSS",
        Outcome::Draw => "DRAW",
        Outcome::Unknown => "no result",
    };
    let (w, l) = round_counts(m);
    let (_, _, time) = date_parts(&m.rounds[round].date);
    let what = if !is_shuffle(m) {
        format!("{} {}", m.bracket, word(m.result))
    } else if m.complete {
        format!("Shuffle {} {w}–{l}", word(m.result))
    } else {
        let o = word(round_outcome(&m.rounds[round]));
        format!("Shuffle round {} {o}, {w}–{l} so far", round + 1)
    };
    format!("New result: {what} · {} · {time}", m.map)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{ReviewTab, TrendTab};

    fn wait_db(app: &mut App) {
        let start = std::time::Instant::now();
        while !app.db_loaded && start.elapsed() < std::time::Duration::from_secs(5) {
            app.poll(0.0);
            if !app.db_loaded {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
        assert!(app.db_loaded, "startup DB load timed out");
    }

    fn wait_timeline(
        app: &mut App,
        round: &engine::Round,
    ) -> Result<std::sync::Arc<crate::snapshot::Timelines>, String> {
        let start = std::time::Instant::now();
        loop {
            app.poll_timelines();
            if let crate::app::TimelineState::Ready(res) = app.timelines(round) {
                return res;
            }
            assert!(
                start.elapsed() < std::time::Duration::from_secs(5),
                "background timeline load timed out"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    fn wait_frame_ready(app: &mut App, ctx: &egui::Context, size: egui::Vec2) -> String {
        let start = std::time::Instant::now();
        loop {
            let txt = frame(app, ctx, size);
            if app.timeline_inflight.is_none() || start.elapsed() > std::time::Duration::from_secs(5)
            {
                return txt;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    fn press(app: &mut App, ctx: &egui::Context, key: Key) {
        let input = egui::RawInput {
            events: vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Default::default(),
            }],
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| app.keyboard(ui.ctx()));
        out.textures_delta.clear();
    }

    #[test]
    fn arrow_keys_walk_the_match_list() {
        let dir = std::env::temp_dir().join(format!("mc-keys-{}", std::process::id()));
        let logs = dir.join("Logs");
        std::fs::create_dir_all(&logs).unwrap();
        let line = |h: u32, body: &str| format!("12/1/2026 {h:02}:00:00.000-8  {body}\r\n");
        let mut text = line(
            1,
            "COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7",
        );
        for h in [1, 2, 3] {
            text += &line(h, "ARENA_MATCH_START,1505,42,3v3,1");
            text += &line(h, "ARENA_MATCH_END,0,40,0,0");
        }
        std::fs::write(logs.join("WoWCombatLog.txt"), text).unwrap();
        engine::import(&logs, dir.join("coach.sqlite")).unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let args = crate::Args {
            no_detect: true,
            logs: Some(logs),
            ..Default::default()
        };
        let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());
        wait_db(&mut app);
        assert_eq!(app.sel, Some(2), "starts on the newest match");
        assert_eq!(app.visible(), [2, 1, 0], "newest first");
        press(&mut app, &ctx, Key::ArrowDown);
        assert_eq!(app.sel, Some(1));
        press(&mut app, &ctx, Key::ArrowDown);
        press(&mut app, &ctx, Key::ArrowDown);
        assert_eq!(app.sel, Some(0), "stops at the oldest");
        press(&mut app, &ctx, Key::ArrowUp);
        assert_eq!(app.sel, Some(1));
        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// One whole frame, returning every piece of text it drew.
    fn frame(app: &mut App, ctx: &egui::Context, size: egui::Vec2) -> String {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(Default::default(), size)),
            ..Default::default()
        };
        let mut host = eframe::Frame::_new_kittest();
        let mut out = ctx.run_ui(input, |ui| eframe::App::ui(app, ui, &mut host));
        out.textures_delta.clear();
        fn walk(shape: &egui::Shape, out: &mut String) {
            match shape {
                egui::Shape::Text(t) => {
                    out.push_str(t.galley.text());
                    out.push('\n');
                }
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        let mut text = String::new();
        out.shapes.iter().for_each(|s| walk(&s.shape, &mut text));
        text
    }

    #[test]
    fn every_tab_draws_and_enter_opens_review() {
        use crate::worker::testlog::{death, line, round_start};
        let dir = std::env::temp_dir().join(format!("mc-views-{}", std::process::id()));
        let logs = dir.join("Logs");
        std::fs::create_dir_all(&logs).unwrap();
        let mut text = line(
            0,
            "COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7",
        );
        for (n, &win) in [true, false, true, true, false, true].iter().enumerate() {
            let t = 100 * (n as u32 + 1);
            text += &(round_start(t, n) + &death(t + 60, n, win));
        }
        text += &line(670, "ARENA_MATCH_END,0,300,0,0");
        std::fs::write(logs.join("WoWCombatLog.txt"), text).unwrap();
        engine::import(&logs, dir.join("coach.sqlite")).unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let args = crate::Args {
            no_detect: true,
            logs: Some(logs),
            ..Default::default()
        };
        let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());
        wait_db(&mut app);
        for size in [egui::vec2(1180.0, 720.0), egui::vec2(1440.0, 900.0)] {
            app.page = Page::Matches;
            app.set_round(0);
            // Two frames: the first one only lays fonts and sizes out.
            frame(&mut app, &ctx, size);
            let seen = frame(&mut app, &ctx, size);
            for word in ["NEM ", "Matches", "Review", "Trends", "Settings"] {
                assert!(seen.contains(word), "{word} at {size:?}: {seen}");
            }
            assert!(
                seen.contains("All Matches") && seen.contains("WIN 4–2"),
                "{seen}"
            );
            for seg in ["R1 W", "R2 L", "R3 W", "R4 W", "R5 L", "R6 W"] {
                assert!(seen.contains(seg), "missing round strip {seg} at {size:?}: {seen}");
            }

            press(&mut app, &ctx, Key::Enter);
            assert_eq!(app.page, Page::Review);
            let seen = wait_frame_ready(&mut app, &ctx, size);
            for word in [
                "← Matches",
                "ROUND 1 TIMELINE",
                "Mistakes",
                "ARENA STATE AT",
                "CASTS AROUND",
                "local combat log",
            ] {
                assert!(seen.contains(word), "{word} at {size:?}: {seen}");
            }
            for tab in [ReviewTab::Deaths, ReviewTab::Cooldowns, ReviewTab::Events] {
                app.tab = tab;
                frame(&mut app, &ctx, size);
            }
            press(&mut app, &ctx, Key::ArrowRight);
            assert_eq!(app.round, 1);
            app.tab = ReviewTab::Deaths;
            assert!(frame(&mut app, &ctx, size).contains("You died at"));
            press(&mut app, &ctx, Key::Escape);
            assert_eq!(app.page, Page::Matches);

            app.page = Page::Trends;
            frame(&mut app, &ctx, size);
            let seen = frame(&mut app, &ctx, size);
            for word in [
                "RECORD",
                "TOUGHEST MATCHUP",
                "FIX ONE THING",
                "MISTAKE TREND",
                "PREVENTABLE & FIRST DEATHS",
                "CONTROL & TRINKET TEMPO",
                "7 Days",
            ] {
                assert!(seen.contains(word), "{word} at {size:?}: {seen}");
            }
            for tab in [TrendTab::Matchups, TrendTab::Maps, TrendTab::Charts] {
                app.trend_tab = tab;
                let tseen = frame(&mut app, &ctx, size);
                if tab == TrendTab::Matchups {
                    assert!(tseen.contains("By Spec") && tseen.contains("By Class"), "{tseen}");
                }
            }
            app.trend_tab = TrendTab::Repeats;

            app.page = Page::Settings;
            frame(&mut app, &ctx, size);
            let seen = frame(&mut app, &ctx, size);
            assert!(
                seen.contains("Companion PvP Logger (NemPvPLogger)"),
                "{seen}"
            );
            assert!(seen.contains("Install NemPvPLogger"), "{seen}");
            assert!(seen.contains("2v2 Arena") && seen.contains("Unrated Battlegrounds"), "{seen}");
            assert!(!seen.contains("/eqol"), "{seen}");
            assert!(!seen.contains("/nempvp"), "{seen}");
        }
        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// History from an earlier version with its log gone says so, and a new
    /// installation does not.
    #[test]
    fn a_deleted_log_is_explained() {
        use crate::worker::testlog::{death, line, round_start};
        let dir = std::env::temp_dir().join(format!("mc-gone-{}", std::process::id()));
        let logs = dir.join("Logs");
        std::fs::create_dir_all(&logs).unwrap();
        let path = logs.join("WoWCombatLog.txt");
        let text = line(
            0,
            "COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7",
        ) + &round_start(100, 0)
            + &death(160, 0, true)
            + &line(170, "ARENA_MATCH_END,0,60,0,0");
        std::fs::write(&path, text).unwrap();
        let db = dir.join("coach.sqlite");
        let round = engine::import(&logs, &db).unwrap().matches[0].rounds[0].clone();
        std::fs::remove_file(&path).unwrap();
        let why = crate::snapshot::Timelines::read(&round).err().unwrap();
        assert!(
            why.contains("deleted") && why.contains("WoWCombatLog.txt"),
            "{why}"
        );

        let open = |dir: &std::path::Path, logs: &std::path::Path| {
            let ctx = egui::Context::default();
            let cc = eframe::CreationContext::_new_kittest(ctx.clone());
            let args = crate::Args {
                no_detect: true,
                logs: Some(logs.to_path_buf()),
                ..Default::default()
            };
            let mut app = App::new(&cc, args, dir.to_path_buf(), std::time::Instant::now());
            for _ in 0..100 {
                app.poll(0.0);
                if app.worker_seen {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            (app, ctx)
        };
        let size = egui::vec2(1180.0, 720.0);
        // Saved results are current: Review says why there is no snapshot.
        let (mut app, ctx) = open(&dir, &logs);
        app.open(0);
        let seen = wait_frame_ready(&mut app, &ctx, size);
        assert!(seen.contains("deleted, moved or replaced"), "{seen}");
        drop(app);

        // The same results saved by an earlier rule version.
        let c = rusqlite::Connection::open(&db).unwrap();
        c.execute("UPDATE rounds SET version = version - 1", [])
            .unwrap();
        drop(c);
        let (mut app, ctx) = open(&dir, &logs);
        assert_eq!(app.stale_rounds(), 1);
        frame(&mut app, &ctx, size);
        let seen = frame(&mut app, &ctx, size);
        assert!(
            seen.contains("1 saved round from an older version"),
            "{seen}"
        );
        assert!(!seen.contains("Combat logging was off"), "{seen}");
        drop(app);

        let fresh = dir.join("fresh");
        std::fs::create_dir_all(&fresh).unwrap();
        let (mut app, ctx) = open(&fresh, &logs);
        frame(&mut app, &ctx, size);
        let seen = frame(&mut app, &ctx, size);
        assert!(seen.contains("No combat logs found"), "{seen}");
        assert!(!seen.contains("older version"), "{seen}");
        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The window open on a growing log: a result for an already listed lobby is
    /// shown, and a recent click keeps the window where it is.
    #[test]
    fn a_finished_listed_match_is_shown() {
        use crate::worker::testlog::{death, line, round_start};
        use std::{io::Write, time::Instant};
        let dir = std::env::temp_dir().join(format!("mc-news-{}", std::process::id()));
        let logs = dir.join("Logs");
        std::fs::create_dir_all(&logs).unwrap();
        let path = logs.join("WoWCombatLog.txt");
        let wins = [true, false, true, true, false, true];
        let mut text = line(
            0,
            "COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7",
        ) + &line(1, "ARENA_MATCH_START,1505,42,3v3,1")
            + &line(2, "ARENA_MATCH_END,0,40,0,0");
        for (n, &win) in wins.iter().enumerate().take(5) {
            let t = 100 * (n as u32 + 1);
            text += &(round_start(t, n) + &death(t + 60, n, win));
        }
        text += &round_start(600, 5);
        std::fs::write(&path, text).unwrap();
        engine::import(&logs, dir.join("coach.sqlite")).unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx);
        let args = crate::Args {
            no_detect: true,
            logs: Some(logs),
            ..Default::default()
        };
        let mut app = App::new(&cc, args, dir.clone(), Instant::now());
        wait_db(&mut app);
        assert_eq!(app.sel, Some(1), "the unfinished lobby is listed");
        let mut log = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        let start = Instant::now();
        let wait = |app: &mut App, text: &str| {
            app.news = None;
            for _ in 0..100 {
                app.poll(start.elapsed().as_secs_f64() + 100.0);
                if app.news.as_ref().is_some_and(|n| n.text.contains(text)) {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            panic!("no news with {text}");
        };

        // the player is looking at an older match and has not clicked for a while.
        app.select(0);
        let end = death(660, 5, wins[5]) + &line(670, "ARENA_MATCH_END,0,300,0,0");
        log.write_all(end.as_bytes()).unwrap();
        wait(&mut app, "Shuffle WIN 4–2");
        assert_eq!((app.sel, app.round), (Some(1), 5));
        assert!(app.news.as_ref().unwrap().opened);

        // A 3v3 directly after it, with a click just before its end: no switch.
        log.write_all(line(671, "ARENA_MATCH_START,1505,42,3v3,1").as_bytes())
            .unwrap();
        app.select(0);
        app.last_input = start.elapsed().as_secs_f64() + 100.0;
        log.write_all(line(800, "ARENA_MATCH_END,0,100,0,0").as_bytes())
            .unwrap();
        wait(&mut app, "3v3");
        assert_eq!(app.sel, Some(0));
        assert!(!app.news.as_ref().unwrap().opened);
        drop((log, app));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn real_17_matches_trends_and_round_strip_render_cleanly() {
        let Some(local) = std::env::var_os("LOCALAPPDATA") else {
            return;
        };
        let src = std::path::PathBuf::from(local)
            .join("NemPvPCoach")
            .join("coach.sqlite");
        if !src.is_file() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("mc-real17-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::copy(&src, dir.join("coach.sqlite")).unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let args = crate::Args {
            no_detect: true,
            ..Default::default()
        };
        let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());
        wait_db(&mut app);
        let size = egui::vec2(1440.0, 900.0);

        // Matches tab shows the 6-round Mugambala strip (R1 L, R2 L, R3 W..R6 W).
        app.page = Page::Matches;
        frame(&mut app, &ctx, size);
        let matches_txt = frame(&mut app, &ctx, size);
        for seg in ["R1 L", "R2 L", "R3 W", "R4 W", "R5 W", "R6 W", "R2 –"] {
            assert!(matches_txt.contains(seg), "missing {seg}: {matches_txt}");
        }

        let has_current_rules = app
            .report
            .matches
            .iter()
            .flat_map(|m| &m.rounds)
            .any(|r| r.rules == (engine::RULE_VERSION, engine::DATA_REVISION));

        // Trends tab on default Marksmanship Hunter: all 6 insights + quiet below-minimum trend note.
        app.page = Page::Trends;
        frame(&mut app, &ctx, size);
        let mm_txt = frame(&mut app, &ctx, size);
        for expected in [
            "TOUGHEST MATCHUP",
            "Frost Mage",
            "FIX ONE THING",
            "MISTAKE TREND",
            "PREVENTABLE & FIRST DEATHS",
            "18% first death",
            "CONTROL & TRINKET TEMPO",
        ] {
            assert!(mm_txt.contains(expected), "missing {expected}: {mm_txt}");
        }
        if has_current_rules {
            for expected in [
                "COUNTER SHOT DISCIPLINE",
                "92%",
                "Scatter Shot",
                "needs 9 more rounds",
            ] {
                assert!(mm_txt.contains(expected), "missing {expected}: {mm_txt}");
            }
        } else {
            assert!(
                mm_txt.contains("INTERRUPT DISCIPLINE"),
                "missing INTERRUPT DISCIPLINE: {mm_txt}"
            );
            assert!(
                mm_txt.contains("older coaching rules excluded"),
                "older-rule fallback rounds must surface exclusion notice: {mm_txt}"
            );
        }
        // No external uppercase-dash-digits rule-ID codes may appear in rendered UI text.
        for raw in mm_txt.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-')) {
            if let Some((prefix, suffix)) = raw.split_once('-') {
                let looks_like_rule_id = prefix.len() >= 2
                    && prefix.bytes().all(|b| b.is_ascii_uppercase())
                    && suffix.len() >= 3
                    && suffix.bytes().all(|b| b.is_ascii_digit());
                assert!(
                    !looks_like_rule_id,
                    "unexpected rule-ID token {raw} found in Trends text"
                );
            }
        }

        // Every numeric percentage rendered on Trends must come from local engine calculations.
        let ins = engine::insights(
            &app.report.matches,
            app.rec_spec.as_deref(),
            app.rec_bracket.as_deref(),
            app.rec_window,
            chrono::Utc::now().timestamp_millis(),
        );
        let mut allowed_pcts: std::collections::BTreeSet<String> = [
            ins.record.win_pct,
            ins.deaths.first_death_pct,
            ins.kicks.accuracy_pct,
            ins.tempo.avg_control_ready_pct,
        ]
        .into_iter()
        .flatten()
        .map(|p| format!("{p:.0}%"))
        .collect();
        for row in &ins.habits.rows {
            if let Some(p) = row.round_pct {
                allowed_pcts.insert(format!("{p:.0}%"));
            }
        }
        for row in &ins.matchups.by_spec {
            if let Some(p) = row.score.win_pct {
                allowed_pcts.insert(format!("{p:.0}%"));
            }
        }
        let mut rendered_pcts = 0usize;
        for tok in mm_txt.split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '%')) {
            if let Some(num) = tok.strip_suffix('%')
                && !num.is_empty()
                && num.bytes().any(|b| b.is_ascii_digit())
            {
                rendered_pcts += 1;
                assert!(
                    allowed_pcts.contains(tok),
                    "rendered percentage {tok} does not match local calculations {allowed_pcts:?}"
                );
            }
        }
        let min_pcts = if has_current_rules { 4 } else { 2 };
        assert!(
            rendered_pcts >= min_pcts,
            "expected at least {min_pcts} local percentages on Trends, found {rendered_pcts}"
        );

        // Trends tab on All Specs: Mistake Trend unlocks a verdict on current rules (22 >= 20),
        // or surfaces the older-rules exclusion notice when loading pre-reimport v5 rows.
        app.rec_spec = None;
        frame(&mut app, &ctx, size);
        let all_txt = frame(&mut app, &ctx, size);
        if has_current_rules {
            assert!(
                all_txt.contains("Improving")
                    || all_txt.contains("Steady")
                    || all_txt.contains("Worsening"),
                "expected trend verdict on All Specs: {all_txt}"
            );
        } else {
            assert!(
                all_txt.contains("22 scored rounds from older coaching rules excluded"),
                "expected older-rules exclusion notice on All Specs: {all_txt}"
            );
        }
        assert!(all_txt.contains("Discipline Priest"), "{all_txt}");

        // Below-minimum spec (Assassination Rogue: 4 rounds) shows quiet "Needs N more rounds" lines.
        app.rec_spec = Some("Assassination Rogue".into());
        frame(&mut app, &ctx, size);
        let low_txt = frame(&mut app, &ctx, size);
        if has_current_rules {
            assert!(low_txt.contains("Needs 1 more round"), "{low_txt}");
        } else {
            assert!(
                low_txt.contains("4 scored rounds from older coaching rules excluded"),
                "{low_txt}"
            );
        }

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn six_mode_filter_updates_immediately_and_rewrites_addon_config() {
        let dir = std::env::temp_dir().join(format!("mc-modes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let addons = dir.join("_retail_").join("Interface").join("AddOns");
        std::fs::create_dir_all(&addons).unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let args = crate::Args {
            no_detect: true,
            ..Default::default()
        };
        let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());
        app.addons_dir = Some(addons.clone());
        app.refresh_logger_status();

        // Populate one match per PvP mode bracket.
        let brackets = ["2v2", "3v3", "Shuffle", "RBG", "Blitz", "Unrated BG"];
        for (idx, b) in brackets.iter().enumerate() {
            app.report.matches.push(
                Match {
                    id: format!("m-{idx}"),
                    date: "12/17/2026 12:00:00.000-8".into(),
                    bracket: (*b).into(),
                    map: "Nagrand Arena".into(),
                    complete: true,
                    result: Outcome::Win,
                    ..Default::default()
                }
                .into(),
            );
        }

        // Default modes: 5 rated modes ON, Unrated BG OFF -> 5 visible.
        assert_eq!(app.visible().len(), 5);
        assert!(
            !app.visible()
                .iter()
                .any(|&i| app.report.matches[i].bracket == "Unrated BG")
        );

        // First-run onboarding banner appears on Matches when NotInstalled, hidden on Settings.
        let size = egui::vec2(1280.0, 800.0);
        app.page = Page::Matches;
        frame(&mut app, &ctx, size);
        let matches_seen = frame(&mut app, &ctx, size);
        assert!(matches_seen.contains("Auto-log PvP matches"), "{matches_seen}");
        assert!(
            matches_seen.contains(
                "Already logging PvP with Archon, WarcraftLogs, or another addon? Click Skip."
            ),
            "{matches_seen}"
        );
        app.page = Page::Settings;
        frame(&mut app, &ctx, size);
        let settings_seen = frame(&mut app, &ctx, size);
        assert!(!settings_seen.contains("Auto-log PvP matches"), "{settings_seen}");

        // Install addon -> banner disappears and toast is set.
        app.install_or_update_logger(1.0);
        assert_eq!(
            app.logger_status,
            AddonStatus::Installed {
                version: "1.0.0".into()
            }
        );
        assert_eq!(
            app.toast.as_ref().map(|t| t.text.as_str()),
            Some("Installed. Type /reload if WoW is already open.")
        );
        app.page = Page::Matches;
        frame(&mut app, &ctx, size);
        let after_install = frame(&mut app, &ctx, size);
        assert!(
            !after_install.contains("Auto-log PvP matches"),
            "{after_install}"
        );

        // Flip 2v2 OFF and Unrated BG ON -> takes effect immediately in app.visible() and Config.lua.
        let mut modes = app.log_modes;
        modes.arena_2v2 = false;
        modes.unrated_bg = true;
        app.set_log_modes(modes);
        let visible_brackets: Vec<&str> = app
            .visible()
            .into_iter()
            .map(|i| app.report.matches[i].bracket.as_str())
            .collect();
        assert!(!visible_brackets.contains(&"2v2"));
        assert!(visible_brackets.contains(&"Unrated BG"));
        assert_eq!(visible_brackets.len(), 5);

        let cfg = std::fs::read_to_string(addons.join("NemPvPLogger").join("Config.lua")).unwrap();
        assert!(cfg.contains("arena2v2 = false,"));
        assert!(cfg.contains("unratedBG = true,"));

        // Verify persisted in settings.json.
        let saved = crate::paths::Settings::load(&dir).unwrap();
        assert!(!saved.log_modes.arena_2v2);
        assert!(saved.log_modes.unrated_bg);

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn six_mode_end_to_end_parse_import_and_filter() {
        let dir = std::env::temp_dir().join(format!("mc-modes-e2e-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let logs_dir = dir.join("Logs");
        std::fs::create_dir_all(&logs_dir).unwrap();

        let mk_line = |t: u32, body: &str| {
            format!("12/17/2026 01:{:02}:{:02}.000-8  {body}\r\n", t / 60, t % 60)
        };
        let mut log = mk_line(
            0,
            "COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7",
        );
        let raw_modes = [
            "2v2",
            "3v3",
            "Rated Solo Shuffle",
            "Rated Battleground",
            "Battleground Blitz",
            "Unrated Battleground",
            "Skirmish",
        ];
        for (idx, mode) in raw_modes.iter().enumerate() {
            let t = (idx as u32) * 120 + 10;
            log += &mk_line(t, &format!("ARENA_MATCH_START,1505,42,{mode},1"));
            for i in 0..6 {
                let team = i % 2;
                let spec = if team == 0 { 254 } else { 257 };
                log += &mk_line(
                    t,
                    &format!(
                        "COMBATANT_INFO,Player-{i},{team},{}{spec},[(102402,126466,1)],(0,213691),[]",
                        "0,".repeat(22)
                    ),
                );
            }
            log += &mk_line(
                t + 1,
                "SPELL_CAST_SUCCESS,Player-0,\"TestSelf\",0x511,0,Player-1,\"TestOther\",0x548,0,147362,\"Counter Shot\",1",
            );
            log += &mk_line(t + 30, "ARENA_MATCH_END,0,30,1800,1790");
        }
        std::fs::write(logs_dir.join("WoWCombatLog-20261217.txt"), log).unwrap();

        // Parse & import via real engine::import -> SQLite -> Report.
        let report = engine::import(&logs_dir, dir.join("coach.sqlite")).unwrap();
        assert_eq!(report.matches.len(), 7);

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let args = crate::Args {
            no_detect: true,
            ..Default::default()
        };
        let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());
        app.report = report.into();

        let visible_brackets = |a: &App| -> Vec<String> {
            a.visible()
                .into_iter()
                .map(|i| a.report.matches[i].bracket.clone())
                .collect()
        };

        // Default modes: 5 rated modes ON (+ Skirmish via 2v2||3v3), Unrated BG OFF -> 6 visible.
        let def = visible_brackets(&app);
        assert_eq!(def.len(), 6, "{def:?}");
        assert!(!def.contains(&"Unrated BG".to_string()));
        for b in ["2v2", "3v3", "Shuffle", "RBG", "Blitz", "Skirmish"] {
            assert!(def.contains(&b.to_string()), "missing {b} in {def:?}");
        }

        // All 6 modes OFF -> 0 visible (Skirmish and all modes are strictly filtered out).
        let all_off = crate::paths::LogModes {
            arena_2v2: false,
            arena_3v3: false,
            solo_shuffle: false,
            rated_bg: false,
            bg_blitz: false,
            unrated_bg: false,
        };
        app.set_log_modes(all_off);
        assert!(app.visible().is_empty(), "{:?}", visible_brackets(&app));

        // Enable each single mode in isolation and verify exact filtering.
        type ModeCheck<'a> = (&'a str, fn(&mut crate::paths::LogModes), &'a [&'a str]);
        let single_checks: [ModeCheck<'_>; 6] = [
            ("2v2", |m| m.arena_2v2 = true, &["2v2", "Skirmish"]),
            ("3v3", |m| m.arena_3v3 = true, &["3v3", "Skirmish"]),
            ("Shuffle", |m| m.solo_shuffle = true, &["Shuffle"]),
            ("RBG", |m| m.rated_bg = true, &["RBG"]),
            ("Blitz", |m| m.bg_blitz = true, &["Blitz"]),
            ("Unrated BG", |m| m.unrated_bg = true, &["Unrated BG"]),
        ];
        for (name, enable, expected) in single_checks {
            let mut m = all_off;
            enable(&mut m);
            app.set_log_modes(m);
            let got = visible_brackets(&app);
            assert_eq!(got.len(), expected.len(), "mode {name}: got {got:?}");
            for e in expected {
                assert!(got.contains(&(*e).to_string()), "mode {name}: missing {e} in {got:?}");
            }
        }

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn auto_updater_ui_states_and_verbatim_microcopy() {
        let dir = std::env::temp_dir().join(format!("mc-upd-ui-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let args = crate::Args {
            no_detect: true,
            ..Default::default()
        };
        let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());
        let size = egui::vec2(1280.0, 800.0);

        // Idle: top-bar pill is hidden.
        frame(&mut app, &ctx, size);
        let idle = frame(&mut app, &ctx, size);
        assert!(!idle.contains("Update v"), "{idle}");

        // Settings footer: Check for updates, Checking for updates…, Up to date (v0.3.0).
        app.page = Page::Settings;
        frame(&mut app, &ctx, size);
        let s_idle = frame(&mut app, &ctx, size);
        assert!(s_idle.contains("Check for updates"), "{s_idle}");

        app.updater.status = UpdateStatus::Checking { manual: true };
        let s_chk = frame(&mut app, &ctx, size);
        assert!(s_chk.contains("Checking for updates…"), "{s_chk}");

        app.updater.status = UpdateStatus::UpToDate;
        let s_ok = frame(&mut app, &ctx, size);
        assert!(
            s_ok.contains(&format!("Up to date (v{})", updater::CURRENT_VERSION)),
            "{s_ok}"
        );
        assert!(!s_ok.contains("Update v"), "{s_ok}");

        // Available: pill shows Update v0.5.0; snoozing hides pill and drawer.
        let info = updater::ReleaseInfo {
            version: "0.5.0".into(),
            tag: "v0.5.0".into(),
            release_url: "https://github.com/Nemreaper/Nem-PvP-Coach/releases/tag/v0.5.0".into(),
            summary: "Faster combat log review.".into(),
        };
        app.page = Page::Matches;
        app.updater.status = UpdateStatus::Available(info.clone());
        app.updater.drawer_open = true;
        let avail = frame(&mut app, &ctx, size);
        for expected in [
            "Update v0.5.0",
            "Version v0.5.0 is available.",
            "Release notes",
            "Download on GitHub",
        ] {
            assert!(avail.contains(expected), "missing {expected}: {avail}");
        }

        // Snoozing hides pill and drawer.
        app.updater.snooze_current();
        let snoozed = frame(&mut app, &ctx, size);
        assert!(!snoozed.contains("Update v0.5.0"), "{snoozed}");
        assert!(!snoozed.contains("Download on GitHub"), "{snoozed}");

        // Error state.
        app.updater.snoozed_version = None;
        app.updater.drawer_open = true;
        app.updater.status = UpdateStatus::Error {
            message: updater::ERR_OFFLINE_CHECK.into(),
            release_url: updater::RELEASES_PAGE_URL.into(),
        };
        let err = frame(&mut app, &ctx, size);
        assert!(err.contains(updater::ERR_OFFLINE_CHECK), "{err}");
        assert!(err.contains("Retry"), "{err}");
        assert!(err.contains("Open GitHub Release"), "{err}");

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn banner_and_drawer_layout_heights_stay_compact() {
        let dir = std::env::temp_dir().join(format!("mc-layout-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let args = crate::Args {
            no_detect: true,
            ..Default::default()
        };
        let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());

        let measure = |ctx: &egui::Context, size: egui::Vec2, f: &mut dyn FnMut(&mut Ui)| -> f32 {
            let mut height = 0.0_f32;
            for _ in 0..2 {
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(Default::default(), size)),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| {
                    egui::CentralPanel::default()
                        .frame(Frame::new().fill(BG))
                        .show(ui, |ui| {
                            let start_y = ui.cursor().top();
                            f(ui);
                            height = ui.cursor().top() - start_y;
                        });
                });
                out.textures_delta.clear();
            }
            height
        };

        let info = updater::ReleaseInfo {
            version: "0.5.0".into(),
            tag: "v0.5.0".into(),
            release_url: "https://github.com/Nemreaper/Nem-PvP-Coach/releases/tag/v0.5.0".into(),
            summary: "Faster combat log review.".into(),
        };

        for size in [egui::vec2(1280.0, 800.0), egui::vec2(960.0, 620.0)] {
            app.page = Page::Matches;
            app.logger_status = AddonStatus::NotInstalled;
            app.addons_dir = Some(dir.join("Interface/AddOns"));
            let h_onb_some = measure(&ctx, size, &mut |ui| app.onboarding_banner(ui, 1.0));
            app.addons_dir = None;
            let h_onb_none = measure(&ctx, size, &mut |ui| app.onboarding_banner(ui, 1.0));

            app.updater.drawer_open = true;
            app.updater.status = UpdateStatus::Available(info.clone());
            let h_avail = measure(&ctx, size, &mut |ui| app.update_drawer(ui));

            app.updater.status = UpdateStatus::Error {
                message: updater::ERR_OFFLINE_CHECK.into(),
                release_url: updater::RELEASES_PAGE_URL.into(),
            };
            let h_err = measure(&ctx, size, &mut |ui| app.update_drawer(ui));

            app.error = Some("Test error message".into());
            let h_err_banner = measure(&ctx, size, &mut |ui| app.error_banner(ui));

            for (name, h) in [
                ("onboarding_some", h_onb_some),
                ("onboarding_none", h_onb_none),
                ("update_available", h_avail),
                ("update_error", h_err),
                ("error_banner", h_err_banner),
            ] {
                assert!(
                    h > 20.0 && h < 140.0,
                    "{name} at {size:?} expanded to {h:.1}px!"
                );
            }

            // Onboarding banner renders the exact verbatim skip-clarity copy cleanly at both sizes.
            app.page = Page::Matches;
            app.logger_status = AddonStatus::NotInstalled;
            app.addons_dir = Some(dir.join("Interface/AddOns"));
            frame(&mut app, &ctx, size);
            let onb_text = frame(&mut app, &ctx, size);
            assert!(
                onb_text.contains(
                    "Already logging PvP with Archon, WarcraftLogs, or another addon? Click Skip."
                ),
                "missing verbatim skip-clarity line at {size:?}: {onb_text}"
            );
        }

        // Verify glyph coverage via egui Fonts for all non-ASCII chars used in UI across all 5 font families.
        let families = [
            ("body", body(14.0)),
            ("semi", semi(14.0)),
            ("display", display(14.0)),
            ("mono", mono(14.0)),
            ("monob", monob(14.0)),
        ];
        let chars = ['·', '×', '–', '—', '…', '←', '→', '−'];
        ctx.fonts_mut(|fonts| {
            for (fname, fid) in &families {
                for &ch in &chars {
                    let g = fonts.layout_no_wrap(ch.to_string(), fid.clone(), INK);
                    let glyph = &g.rows[0].glyphs[0];
                    assert_eq!(glyph.chr, ch, "font {fname} replaced {ch:?}");
                    assert!(glyph.size().x > 0.0, "font {fname} zero-width glyph for {ch:?}");
                }
            }
        });

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unpreventable_death_is_excluded_from_mistakes_and_filter_but_kept_in_deaths() {
        use engine::{Death, DeathFinding, DeathRule, Finding, Participant, Side, Spec};
        use std::collections::BTreeMap;

        let dir = std::env::temp_dir().join(format!("mc-death-ui-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let args = crate::Args {
            no_detect: true,
            ..Default::default()
        };
        let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());

        let priest = Spec {
            id: 256,
            class: "Priest".into(),
            name: "Discipline".into(),
        };
        let recap = Finding {
            round: 1,
            at_ms: 92_000,
            fact: "Marksmanship Hunter · Aimed Shot dealt 250000 effective damage in the last five seconds. Absorbed damage and overkill are excluded.".into(),
            tip: "Check the timing of Aimed Shot from the Hunter against your last defensive.".into(),
            confidence: "Medium".into(),
        };
        let unpreventable_round = Round {
            id: "r-unprev".into(),
            date: "12/17/2026 12:00:00.000-8".into(),
            bracket: "3v3".into(),
            map: "Nagrand Arena".into(),
            duration_ms: 95_000,
            complete: true,
            result: Outcome::Loss,
            own: priest.clone(),
            death: Some(Death {
                at_ms: 92_000,
                damage: BTreeMap::from([("Marksmanship Hunter · Aimed Shot".into(), 250_000)]),
                ..Default::default()
            }),
            findings: vec![recap.clone()],
            ..Default::default()
        };
        let owner = Participant {
            side: Side::Owner,
            slot: 1,
            spec: priest.clone(),
        };
        let preventable_round = Round {
            id: "r-prev".into(),
            death_findings: vec![DeathFinding {
                rule: DeathRule::D2,
                actor: owner.clone(),
                victim: owner,
                spell_id: 33206,
                spell: "Pain Suppression".into(),
                lethal_source: "Aimed Shot".into(),
                distance_yd: None,
                finding: Finding {
                    round: 1,
                    at_ms: 92_000,
                    fact: "Pain Suppression was estimated ready for you when you died after Aimed Shot.".into(),
                    tip: "Check whether Pain Suppression could have covered the final Aimed Shot hit.".into(),
                    confidence: "High".into(),
                },
            }],
            ..unpreventable_round.clone()
        };

        app.report.matches = vec![
            Match {
                id: "m-unprev".into(),
                date: "12/17/2026 12:00:00.000-8".into(),
                bracket: "3v3".into(),
                map: "Nagrand Arena".into(),
                own: priest.clone(),
                duration_ms: 95_000,
                complete: true,
                result: Outcome::Loss,
                rounds: vec![unpreventable_round],
                findings: vec![recap.clone()],
                ..Default::default()
            }
            .into(),
            Match {
                id: "m-prev".into(),
                date: "12/17/2026 12:10:00.000-8".into(),
                bracket: "3v3".into(),
                map: "Mugambala".into(),
                own: priest,
                duration_ms: 95_000,
                complete: true,
                result: Outcome::Loss,
                rounds: vec![preventable_round],
                findings: vec![recap],
                ..Default::default()
            }
            .into(),
        ];

        // "Has Mistakes" filter excludes the unpreventable death match and keeps the preventable one.
        app.filters.mistakes_only = true;
        assert_eq!(app.visible(), vec![1]);
        app.filters.mistakes_only = false;

        // Open the unpreventable death match in Review: Mistakes tab is clean, Deaths tab shows damage recap.
        let size = egui::vec2(1280.0, 800.0);
        app.open(0);
        app.tab = ReviewTab::Mistakes;
        frame(&mut app, &ctx, size);
        let mistakes_txt = frame(&mut app, &ctx, size);
        assert!(
            mistakes_txt.contains("Clean round. No mistakes flagged."),
            "{mistakes_txt}"
        );
        assert!(
            !mistakes_txt.contains("Aimed Shot"),
            "killing-blow damage must not appear on Mistakes tab: {mistakes_txt}"
        );

        app.tab = ReviewTab::Deaths;
        frame(&mut app, &ctx, size);
        let deaths_txt = frame(&mut app, &ctx, size);
        assert!(deaths_txt.contains("You died at"), "{deaths_txt}");
        assert!(
            deaths_txt.contains("Marksmanship Hunter · Aimed Shot") && deaths_txt.contains("250.0k"),
            "{deaths_txt}"
        );

        // Open the preventable death match in Review: Mistakes tab shows Pain Suppression CRITICAL SURVIVAL card.
        app.open(1);
        app.tab = ReviewTab::Mistakes;
        frame(&mut app, &ctx, size);
        let prev_txt = frame(&mut app, &ctx, size);
        assert!(prev_txt.contains("SURVIVAL") && prev_txt.contains("CRITICAL"), "{prev_txt}");
        assert!(prev_txt.contains("Pain Suppression"), "{prev_txt}");

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn p1_caches_recompute_only_on_key_change_and_2000_match_budget() {
        let dir = std::env::temp_dir().join(format!("mc-p1-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let args = crate::Args {
            no_detect: true,
            ..Default::default()
        };
        let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());

        let mk_spec = |id, class: &str, name: &str| engine::Spec {
            id,
            class: class.into(),
            name: name.into(),
        };
        let own = mk_spec(254, "Hunter", "Marksmanship");
        let enemies = vec![
            mk_spec(64, "Mage", "Frost"),
            mk_spec(259, "Rogue", "Assassination"),
            mk_spec(256, "Priest", "Discipline"),
        ];
        let base_round = engine::Round {
            id: "r".into(),
            date: "12/14/2026 12:00:00.000-8".into(),
            bracket: "Shuffle".into(),
            map: "Nagrand Arena".into(),
            map_id: 1505,
            duration_ms: 95_000,
            active_ms: 90_000,
            complete: true,
            has_end: true,
            result: Outcome::Win,
            own: own.clone(),
            enemies,
            replay: engine::Replay {
                build: "12.1.7".into(),
                ..Default::default()
            },
            kicks: vec![engine::Kick {
                at_ms: 15_000,
                spell: "Counter Shot".into(),
                landed: true,
                reason: "Interrupted Fear.".into(),
                ..Default::default()
            }],
            cooldowns: vec![engine::Cooldown {
                id: 213691,
                spell: "Scatter Shot".into(),
                category: "control".into(),
                ready_unused_ms: Some(45_000),
                cd_ms: 30_000,
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut matches = Vec::with_capacity(2000);
        for i in 0..2000usize {
            let day = 1 + (i % 14);
            let date = format!("12/{day}/2026 12:00:00.000-8");
            let mut rounds = Vec::with_capacity(6);
            for ri in 0..6usize {
                let mut r = base_round.clone();
                r.id = format!("m-{i}-r-{ri}");
                r.date = date.clone();
                r.result = if (i + ri) % 2 == 0 {
                    Outcome::Win
                } else {
                    Outcome::Loss
                };
                rounds.push(r);
            }
            matches.push(Match {
                id: format!("m-{i}"),
                date,
                bracket: "Shuffle".into(),
                map: "Nagrand Arena".into(),
                own: own.clone(),
                duration_ms: 570_000,
                complete: true,
                result: Outcome::Draw,
                rounds,
                ..Default::default()
            });
        }
        app.report.records = engine::records(&matches);
        app.report.matches = matches.into_iter().map(std::sync::Arc::new).collect();
        app.report_gen = app.report_gen.wrapping_add(1);
        app.sel = Some(1999);

        let size = egui::vec2(1440.0, 900.0);

        // 1. Matches tab: first frame builds cache, second frame hits cache with 0 recomputes.
        app.page = Page::Matches;
        let t_cold_matches = std::time::Instant::now();
        let _ = frame(&mut app, &ctx, size);
        let cold_matches_ms = t_cold_matches.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(app.matches_cache.as_ref().unwrap().recomputes, 1);

        let t_hit_matches = std::time::Instant::now();
        let _ = app.ensure_matches_cache();
        let cache_hit_matches_us = t_hit_matches.elapsed().as_secs_f64() * 1_000_000.0;
        assert_eq!(app.matches_cache.as_ref().unwrap().recomputes, 1);

        let t_warm_matches = std::time::Instant::now();
        let _ = frame(&mut app, &ctx, size);
        let warm_matches_ms = t_warm_matches.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(
            app.matches_cache.as_ref().unwrap().recomputes,
            1,
            "idle Matches frame must not recompute cache"
        );
        assert!(
            cache_hit_matches_us < 1000.0,
            "cached Matches lookup must be sub-millisecond, got {cache_hit_matches_us:.1} us"
        );

        // Changing a filter invalidates Matches cache exactly once.
        app.filters.oldest_first = true;
        let _ = frame(&mut app, &ctx, size);
        assert_eq!(app.matches_cache.as_ref().unwrap().recomputes, 2);
        let _ = frame(&mut app, &ctx, size);
        assert_eq!(app.matches_cache.as_ref().unwrap().recomputes, 2);

        // 2. Trends tab: first frame builds cache, second frame hits cache with 0 recomputes.
        app.page = Page::Trends;
        let t_cold_trends = std::time::Instant::now();
        let _ = frame(&mut app, &ctx, size);
        let cold_trends_ms = t_cold_trends.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(app.trends_cache.as_ref().unwrap().recomputes, 1);

        let now_ms = chrono::Utc::now().timestamp_millis();
        let t_hit_trends = std::time::Instant::now();
        let _ = app.ensure_trends_cache(now_ms);
        let cache_hit_trends_us = t_hit_trends.elapsed().as_secs_f64() * 1_000_000.0;
        assert_eq!(app.trends_cache.as_ref().unwrap().recomputes, 1);

        let t_warm_trends = std::time::Instant::now();
        let _ = frame(&mut app, &ctx, size);
        let warm_trends_ms = t_warm_trends.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(
            app.trends_cache.as_ref().unwrap().recomputes,
            1,
            "idle Trends frame must not recompute cache"
        );
        assert!(
            cache_hit_trends_us < 1000.0,
            "cached Trends lookup must be sub-millisecond, got {cache_hit_trends_us:.1} us"
        );

        // Changing a Trends filter invalidates Trends cache once.
        app.rec_bracket = Some("Shuffle".into());
        let _ = frame(&mut app, &ctx, size);
        assert_eq!(app.trends_cache.as_ref().unwrap().recomputes, 2);
        let _ = frame(&mut app, &ctx, size);
        assert_eq!(app.trends_cache.as_ref().unwrap().recomputes, 2);

        // Changing log_modes invalidates both caches.
        let mut modes = app.log_modes;
        modes.arena_2v2 = false;
        app.set_log_modes(modes);
        app.page = Page::Matches;
        let _ = frame(&mut app, &ctx, size);
        assert_eq!(app.matches_cache.as_ref().unwrap().recomputes, 3);
        app.page = Page::Trends;
        let _ = frame(&mut app, &ctx, size);
        assert_eq!(app.trends_cache.as_ref().unwrap().recomputes, 3);

        eprintln!(
            "P1 2000-match timing: matches cold={cold_matches_ms:.2}ms warm_frame={warm_matches_ms:.2}ms cache_hit={cache_hit_matches_us:.1}us | trends cold={cold_trends_ms:.2}ms warm_frame={warm_trends_ms:.2}ms cache_hit={cache_hit_trends_us:.1}us"
        );

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn p5_trends_ui_surfaces_unsupported_build_exclusion_notice() {
        let dir = std::env::temp_dir().join(format!("mc-p5-ui-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let args = crate::Args {
            no_detect: true,
            ..Default::default()
        };
        let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());

        let own = engine::Spec {
            id: 254,
            class: "Hunter".into(),
            name: "Marksmanship".into(),
        };
        let mut matches = Vec::new();
        for i in 0..10 {
            matches.push(Match {
                id: format!("sup-{i}"),
                date: "12/14/2026 12:00:00.000-8".into(),
                bracket: "3v3".into(),
                map: "Nagrand Arena".into(),
                own: own.clone(),
                complete: true,
                result: Outcome::Loss,
                rounds: vec![engine::Round {
                    id: format!("sup-r-{i}"),
                    date: "12/14/2026 12:00:00.000-8".into(),
                    bracket: "3v3".into(),
                    map: "Nagrand Arena".into(),
                    complete: true,
                    has_end: true,
                    result: Outcome::Loss,
                    own: own.clone(),
                    replay: engine::Replay {
                        build: "12.1.7".into(),
                        ..Default::default()
                    },
                    findings: vec![engine::Finding {
                        round: 1,
                        at_ms: 90_000,
                        fact: "No Scatter Shot cast was logged in 90 s of combat.".into(),
                        confidence: "High".into(),
                        tip: "Review Scatter.".into(),
                    }],
                    ..Default::default()
                }],
                ..Default::default()
            });
        }
        for i in 0..10 {
            matches.push(Match {
                id: format!("unsup-{i}"),
                date: "12/14/2026 13:00:00.000-8".into(),
                bracket: "3v3".into(),
                map: "Nagrand Arena".into(),
                own: own.clone(),
                complete: true,
                result: Outcome::Loss,
                rounds: vec![engine::Round {
                    id: format!("unsup-r-{i}"),
                    date: "12/14/2026 13:00:00.000-8".into(),
                    bracket: "3v3".into(),
                    map: "Nagrand Arena".into(),
                    complete: true,
                    has_end: true,
                    result: Outcome::Loss,
                    own: own.clone(),
                    replay: engine::Replay {
                        build: "12.2.0".into(),
                        ..Default::default()
                    },
                    ..Default::default()
                }],
                ..Default::default()
            });
        }
        app.report.records = engine::records(&matches);
        app.report.matches = matches.into_iter().map(std::sync::Arc::new).collect();
        app.report_gen = app.report_gen.wrapping_add(1);
        app.page = Page::Trends;
        let txt = frame(&mut app, &ctx, egui::vec2(1440.0, 900.0));
        assert!(
            txt.contains("10 scored rounds from unsupported WoW builds excluded"),
            "Trends UI must announce excluded unsupported-build rounds: {txt}"
        );
        assert!(
            !txt.contains("Improving"),
            "Trends UI must not report false Improving verdict: {txt}"
        );

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn v6_trends_ui_excludes_v5_rounds_and_shows_clear_notice() {
        let dir = std::env::temp_dir().join(format!("mc-v6-ui-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let args = crate::Args {
            no_detect: true,
            ..Default::default()
        };
        let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());
        let own = engine::Spec {
            id: 254,
            class: "Hunter".into(),
            name: "Marksmanship".into(),
        };
        let mut matches = Vec::new();
        for i in 0..10 {
            matches.push(Match {
                id: format!("v5-{i}"),
                date: "12/14/2026 11:00:00.000-8".into(),
                bracket: "3v3".into(),
                map: "Nagrand Arena".into(),
                own: own.clone(),
                complete: true,
                result: Outcome::Win,
                rounds: vec![engine::Round {
                    id: format!("v5-r-{i}"),
                    date: "12/14/2026 11:00:00.000-8".into(),
                    bracket: "3v3".into(),
                    map: "Nagrand Arena".into(),
                    complete: true,
                    has_end: true,
                    result: Outcome::Win,
                    own: own.clone(),
                    rules: (5, 0),
                    replay: engine::Replay {
                        build: "12.1.7".into(),
                        ..Default::default()
                    },
                    ..Default::default()
                }],
                ..Default::default()
            });
        }
        for i in 0..10 {
            matches.push(Match {
                id: format!("v6-{i}"),
                date: "12/14/2026 12:00:00.000-8".into(),
                bracket: "3v3".into(),
                map: "Nagrand Arena".into(),
                own: own.clone(),
                complete: true,
                result: Outcome::Loss,
                rounds: vec![engine::Round {
                    id: format!("v6-r-{i}"),
                    date: "12/14/2026 12:00:00.000-8".into(),
                    bracket: "3v3".into(),
                    map: "Nagrand Arena".into(),
                    complete: true,
                    has_end: true,
                    result: Outcome::Loss,
                    own: own.clone(),
                    rules: (engine::RULE_VERSION, engine::DATA_REVISION),
                    replay: engine::Replay {
                        build: "12.1.7".into(),
                        ..Default::default()
                    },
                    slips: vec![engine::Slip {
                        rule: "ctl.walled".into(),
                        at_ms: 20_000,
                        impact: engine::MistakeImpact::High,
                        confidence: "High".into(),
                        spell_id: 24394,
                        target: None,
                        fact: "Intimidation did nothing. Frost Mage had already taken two stuns."
                            .into(),
                        tip: "Wait for stun reset.".into(),
                    }],
                    ..Default::default()
                }],
                ..Default::default()
            });
        }
        app.report.records = engine::records(&matches);
        app.report.matches = matches.into_iter().map(std::sync::Arc::new).collect();
        app.report_gen = app.report_gen.wrapping_add(1);
        app.page = Page::Trends;
        let txt = frame(&mut app, &ctx, egui::vec2(1440.0, 900.0));
        assert!(
            txt.contains("10 scored rounds from older coaching rules excluded"),
            "Trends UI must announce excluded older-rule rounds: {txt}"
        );
        assert!(
            !txt.contains("Worsening"),
            "Trends UI must not report false Worsening across v5->v6 boundary: {txt}"
        );

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn p6_startup_with_corrupt_settings_preserves_bad_file_and_shows_notice() {
        let dir = std::env::temp_dir().join(format!("mc-p6-startup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let corrupt = b"not valid json { starred: [1, 2, ";
        std::fs::write(dir.join("settings.json"), corrupt).unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        // Simulate startup with folder detection enabled (`no_detect: false`) or explicit save.
        let args = crate::Args {
            no_detect: false,
            ..Default::default()
        };
        let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());

        // Original corrupt bytes must be preserved in settings.json.bad.
        assert_eq!(
            std::fs::read(dir.join("settings.json.bad")).unwrap(),
            corrupt
        );
        assert!(
            app.settings_notice
                .as_deref()
                .is_some_and(|n| n.contains("settings.json.bad")),
            "expected startup settings notice, got {:?}",
            app.settings_notice
        );

        // Notice is rendered visibly in the UI.
        let txt = frame(&mut app, &ctx, egui::vec2(1280.0, 800.0));
        assert!(
            txt.contains("Settings notice") && txt.contains("settings.json.bad"),
            "settings notice must render in UI: {txt}"
        );

        // Startup with no_detect leaves settings_dirty == false, yet default settings.json was written
        // after backup so subsequent Settings::update actions (toggle_star, skip_logger, set_log_modes) succeed.
        assert!(!app.settings_read_failed);
        app.toggle_star("m-recovered");
        app.skip_logger();
        let mut modes = app.log_modes;
        modes.unrated_bg = true;
        app.set_log_modes(modes);
        assert!(!app.settings_read_failed);
        let saved = crate::paths::Settings::load(&dir)
            .expect("settings.json must be valid JSON after corrupt recovery + updates");
        assert_eq!(saved.starred, vec!["m-recovered".to_string()]);
        assert!(saved.logger_skipped);
        assert!(saved.log_modes.unrated_bg);
        assert_eq!(
            std::fs::read(dir.join("settings.json.bad")).unwrap(),
            corrupt,
            "settings.json.bad must still hold original corrupt bytes"
        );

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn n1_startup_with_corrupt_calibration_preserves_bad_file_and_shows_notice() {
        let dir = std::env::temp_dir().join(format!("mc-n1-cal-startup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let corrupt = b"{ \"entries\": [ broken";
        std::fs::write(dir.join("calibration.json"), corrupt).unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let args = crate::Args {
            no_detect: true,
            ..Default::default()
        };
        let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());

        assert_eq!(
            std::fs::read(dir.join("calibration.json.bad")).unwrap(),
            corrupt
        );
        assert!(
            app.settings_notice
                .as_deref()
                .is_some_and(|n| n.contains("calibration.json.bad")),
            "expected startup calibration notice, got {:?}",
            app.settings_notice
        );

        let txt = frame(&mut app, &ctx, egui::vec2(1280.0, 800.0));
        assert!(
            txt.contains("calibration.json.bad"),
            "calibration notice must render in UI: {txt}"
        );

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn p9_disconnected_worker_surfaces_visible_error() {
        let dir = std::env::temp_dir().join(format!("mc-p9-disc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let args = crate::Args {
            no_detect: true,
            ..Default::default()
        };
        let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());

        // Replace worker with a channel whose sender is immediately dropped.
        let (cmd_tx, _cmd_rx) = std::sync::mpsc::channel();
        let (msg_tx, msg_rx) = std::sync::mpsc::channel();
        drop(msg_tx);
        app.worker = crate::worker::Worker {
            tx: cmd_tx,
            rx: msg_rx,
        };
        app.folder = Folder::Ok;
        app.importing = Some((0, 3));

        app.poll(1.0);
        assert!(app.importing.is_none());
        assert!(
            app.error
                .as_deref()
                .is_some_and(|e| e.contains("stopped unexpectedly")),
            "expected visible disconnect error, got {:?}",
            app.error
        );
        let txt = frame(&mut app, &ctx, egui::vec2(1280.0, 800.0));
        assert!(
            txt.contains("Import failed")
                && txt.contains("Import error")
                && txt.contains("stopped unexpectedly"),
            "UI must display worker disconnect error: {txt}"
        );

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn p16_restored_log_clears_failed_snapshot_on_idle_refresh() {
        use crate::worker::testlog::{death, line, round_start};
        let dir = std::env::temp_dir().join(format!("mc-p16-snap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let logs = dir.join("Logs");
        std::fs::create_dir_all(&logs).unwrap();
        let log_path = logs.join("WoWCombatLog.txt");
        let log_text = line(
            0,
            "COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7",
        ) + &round_start(10, 0)
            + &death(60, 0, true)
            + &line(70, "ARENA_MATCH_END,0,60,0,0");
        std::fs::write(&log_path, &log_text).unwrap();
        engine::import(&logs, dir.join("coach.sqlite")).unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let args = crate::Args {
            no_detect: true,
            logs: Some(logs.clone()),
            ..Default::default()
        };
        let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());
        wait_db(&mut app);
        let round = app.report.matches[0].rounds[0].clone();

        // Remove the log so timelines() caches a failed snapshot.
        std::fs::remove_file(&log_path).unwrap();
        assert!(wait_timeline(&mut app, &round).is_err());
        assert!(!app.timeline_failed.is_empty());

        // Restore the log and deliver Msg::Idle as happens when Refresh finds no changed manifest entry.
        std::fs::write(&log_path, &log_text).unwrap();
        let (cmd_tx, _cmd_rx) = std::sync::mpsc::channel();
        let (msg_tx, msg_rx) = std::sync::mpsc::channel();
        app.worker = crate::worker::Worker {
            tx: cmd_tx,
            rx: msg_rx,
        };
        msg_tx.send(Msg::Idle { files: 1 }).unwrap();
        app.poll(2.0);

        assert!(
            app.timeline_failed.is_empty(),
            "Msg::Idle must clear cached failed snapshots"
        );
        assert!(
            wait_timeline(&mut app, &round).is_ok(),
            "restored log must load immediately after Idle refresh"
        );

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn n1_failed_reset_preserves_results_and_retry_resends_reset() {
        let dir = std::env::temp_dir().join(format!("mc-n1-reset-ui-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let args = crate::Args {
            no_detect: true,
            ..Default::default()
        };
        let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());
        app.report.matches.push(
            Match {
                id: "m-keep".into(),
                date: "12/14/2026 12:00:00.000-8".into(),
                bracket: "3v3".into(),
                map: "Nagrand Arena".into(),
                complete: true,
                result: Outcome::Win,
                ..Default::default()
            }
            .into(),
        );
        app.report_gen = app.report_gen.wrapping_add(1);
        app.sel = Some(0);
        app.folder = Folder::Ok;

        let (cmd_tx, cmd_rx) = std::sync::mpsc::channel();
        let (msg_tx, msg_rx) = std::sync::mpsc::channel();
        app.worker = crate::worker::Worker {
            tx: cmd_tx,
            rx: msg_rx,
        };

        // Triggering Reset must NOT clear visible matches before the worker confirms deletion.
        app.reset_database();
        assert!(matches!(cmd_rx.try_recv(), Ok(Cmd::Reset)));
        assert_eq!(app.report.matches.len(), 1);

        // Worker reports a delete failure: saved results remain shown and reset_failed is set.
        msg_tx
            .send(Msg::Error("Could not remove coach.sqlite: locked".into()))
            .unwrap();
        app.poll(1.0);
        assert_eq!(
            app.report.matches.len(),
            1,
            "failed Reset must keep existing saved results visible"
        );
        assert!(app.reset_failed);

        let txt = frame(&mut app, &ctx, egui::vec2(1280.0, 800.0));
        assert!(txt.contains("Nagrand Arena"), "existing match must stay shown: {txt}");
        assert!(txt.contains("Import error") && txt.contains("Saved results are still shown"), "{txt}");

        // Clicking "Try again" after a failed Reset must retry Cmd::Reset, not Cmd::Refresh.
        let mut retry_rect = None;
        let run_banner = |events: Vec<egui::Event>, rect_out: &mut Option<egui::Rect>, app: &mut App| {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    Default::default(),
                    egui::vec2(1280.0, 800.0),
                )),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                app.error_banner(ui);
            });
            out.textures_delta.clear();
            fn find_try_again(shape: &egui::Shape, out: &mut Option<egui::Rect>) {
                match shape {
                    egui::Shape::Text(t) if t.galley.text() == "Try again" => {
                        *out = Some(egui::Rect::from_min_size(t.pos, t.galley.size()));
                    }
                    egui::Shape::Vec(v) => v.iter().for_each(|s| find_try_again(s, out)),
                    _ => {}
                }
            }
            out.shapes.iter().for_each(|s| find_try_again(&s.shape, rect_out));
        };
        run_banner(vec![], &mut retry_rect, &mut app);
        let pos = retry_rect.expect("Try again button must render").center();
        run_banner(
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            &mut retry_rect,
            &mut app,
        );
        run_banner(
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            &mut retry_rect,
            &mut app,
        );
        assert!(
            matches!(cmd_rx.try_recv(), Ok(Cmd::Reset)),
            "Try again after failed Reset must send Cmd::Reset"
        );

        // Once the worker confirms ResetCleared, the UI clears old results cleanly.
        msg_tx.send(Msg::ResetCleared).unwrap();
        app.poll(2.0);
        assert!(app.report.matches.is_empty());
        assert!(!app.reset_failed);
        assert!(app.error.is_none());

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn n1_startup_missing_db_with_stale_manifest_still_reimports_logs() {
        let dir = std::env::temp_dir().join(format!("mc-n1-missing-db-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let logs = dir.join("Logs");
        std::fs::create_dir_all(&logs).unwrap();
        let log_path = logs.join("WoWCombatLog-01.txt");
        let body = "12/1/2026 01:00:00.000-8  COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7\r\n\
                    12/1/2026 01:00:01.000-8  ARENA_MATCH_START,1505,42,3v3,1\r\n\
                    12/1/2026 01:01:00.000-8  ARENA_MATCH_END,0,59,0,0\r\n";
        std::fs::write(&log_path, body).unwrap();

        // Create a stale imported-files.json matching the log's exact (size, modified),
        // while coach.sqlite does NOT exist on disk.
        let listed = crate::paths::list_logs(&logs);
        assert_eq!(listed.len(), 1);
        let (p, size, modified) = &listed[0];
        let stale_manifest = serde_json::json!({
            "rule": engine::RULE_VERSION,
            "data": engine::DATA_REVISION,
            "files": {
                p.to_string_lossy().to_string(): [size, modified]
            }
        });
        std::fs::write(
            dir.join("imported-files.json"),
            serde_json::to_string(&stale_manifest).unwrap(),
        )
        .unwrap();
        assert!(!dir.join("coach.sqlite").exists());

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let args = crate::Args {
            no_detect: true,
            logs: Some(logs),
            ..Default::default()
        };
        let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());

        let start = std::time::Instant::now();
        while app.report.matches.is_empty() && start.elapsed() < std::time::Duration::from_secs(5) {
            app.poll(start.elapsed().as_secs_f64());
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        assert_eq!(
            app.report.matches.len(),
            1,
            "startup with missing coach.sqlite must not recreate an empty DB before worker invalidates stale manifest"
        );

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn v2_review_1180_fits_all_six_players_and_matches_narrow_overflow() {
        use crate::worker::testlog::line;
        let dir = std::env::temp_dir().join(format!("mc-v2-1180-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let logs = dir.join("Logs");
        std::fs::create_dir_all(&logs).unwrap();

        let mut text = line(
            0,
            "COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7",
        );
        text += &line(10, "ARENA_MATCH_START,1505,42,Rated Solo Shuffle,1");
        // 6 distinct specs (3 allies + 3 enemies) so every row in ARENA STATE is uniquely verifiable.
        let specs = [
            (0, 0, 254), // MM Hunter (owner)
            (1, 0, 260), // Outlaw Rogue (ally)
            (2, 0, 264), // Resto Shaman (ally)
            (3, 1, 103), // Feral Druid (enemy)
            (4, 1, 267), // Destro Warlock (enemy)
            (5, 1, 256), // Disc Priest (enemy — 6th player!)
        ];
        for (i, team, spec) in specs {
            text += &line(
                10,
                &format!("COMBATANT_INFO,Player-{i},{team},{}{spec},[]", "0,".repeat(22)),
            );
        }
        // Owner casts + health samples for all 6 players, then enemy dies to finish R1 (1 of 6 partial Shuffle).
        text += &line(
            20,
            "SPELL_CAST_SUCCESS,Player-0,\"P0\",0x511,0,Player-4,\"P4\",0x548,0,147362,\"Counter Shot\",0x1,Player-0,0,88,100,0,0,0,0,0,0,0,0,0,0,0,0,0,0",
        );
        text += &line(
            70,
            "UNIT_DIED,0000000000000000,nil,0x80000000,0x80000000,Player-3,\"P3\",0x548,0x0,0",
        );
        text += &line(75, "ARENA_MATCH_END,0,65,0,0");

        std::fs::write(logs.join("WoWCombatLog.txt"), text).unwrap();
        engine::import(&logs, dir.join("coach.sqlite")).unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let args = crate::Args {
            no_detect: true,
            logs: Some(logs),
            ..Default::default()
        };
        let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());
        wait_db(&mut app);
        app.logger_status = AddonStatus::NotInstalled;
        let size = egui::vec2(1180.0, 720.0);

        // Matches at 1180x720: partial 1-of-6 Shuffle with 0 findings shows "No findings" (not "Clean match"),
        // and enemy roster never silently drops players (either Disc Priest renders or a +N badge renders).
        app.page = Page::Matches;
        frame(&mut app, &ctx, size);
        let matches_seen = frame(&mut app, &ctx, size);
        assert!(matches_seen.contains("Feral Druid"), "{matches_seen}");
        assert!(
            matches_seen.contains("Disc Priest")
                || matches_seen.contains("+1")
                || matches_seen.contains("+2"),
            "narrow Matches row must show all enemies or a +N overflow badge: {matches_seen}"
        );
        if app.report.matches[0].rounds[0].findings.is_empty() {
            assert!(
                !matches_seen.contains("Clean match"),
                "partial Shuffle row must not claim Clean match: {matches_seen}"
            );
        }

        // Review at 1180x720 with BOTH onboarding banner AND partial-lobby strip open:
        // collect drawn text along with its clip-intersected vertical bounds and prove all 6 players fit!
        app.page = Page::Review;
        wait_frame_ready(&mut app, &ctx, size);
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(Default::default(), size)),
            ..Default::default()
        };
        let mut host = eframe::Frame::_new_kittest();
        let mut out = ctx.run_ui(input, |ui| eframe::App::ui(&mut app, ui, &mut host));
        out.textures_delta.clear();

        let mut visible_texts: Vec<String> = Vec::new();
        fn collect_visible(shape: &egui::Shape, clip: egui::Rect, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(t) => {
                    let r = egui::Rect::from_min_size(t.pos, t.galley.size());
                    if r.top() >= clip.top() - 2.0 && r.bottom() <= clip.bottom() + 2.0 {
                        out.push(t.galley.text().to_string());
                    }
                }
                egui::Shape::Vec(v) => v.iter().for_each(|s| collect_visible(s, clip, out)),
                _ => {}
            }
        }
        for cs in &out.shapes {
            collect_visible(&cs.shape, cs.clip_rect, &mut visible_texts);
        }
        let joined = visible_texts.join("\n");
        for expected in [
            "MM Hunter (You)",
            "Outlaw Rogue",
            "Resto Shaman",
            "Feral Druid",
            "Destro Warlock",
            "Disc Priest",
        ] {
            assert!(
                joined.contains(expected),
                "1180x720 Review with banners clipped player {expected:?}; visible texts:\n{joined}"
            );
        }

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn v3_review_arrows_follow_trends_list_outside_matches_filters() {
        let dir = std::env::temp_dir().join(format!("mc-v3-nav-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let logs = dir.join("Logs");
        std::fs::create_dir_all(&logs).unwrap();
        let line = |h: u32, body: &str| format!("12/1/2026 {h:02}:00:00.000-8  {body}\r\n");
        let mut text = line(
            1,
            "COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7",
        );
        for h in [1, 2, 3] {
            text += &line(h, "ARENA_MATCH_START,1505,42,3v3,1");
            text += &line(h, "ARENA_MATCH_END,0,40,0,0");
        }
        std::fs::write(logs.join("WoWCombatLog.txt"), text).unwrap();
        engine::import(&logs, dir.join("coach.sqlite")).unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let args = crate::Args {
            no_detect: true,
            logs: Some(logs),
            ..Default::default()
        };
        let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());
        wait_db(&mut app);

        // Filter Matches to Starred (empty), while Trends opens match index 2 with list [2, 1, 0].
        app.filters.shelf = crate::app::Shelf::Starred;
        assert!(app.visible().is_empty());
        app.review_list = Some(vec![2, 1, 0]);
        app.open(2);
        assert_eq!(app.page, Page::Review);
        assert_eq!(app.sel, Some(2));

        press(&mut app, &ctx, Key::ArrowDown);
        assert_eq!(app.sel, Some(1), "ArrowDown in Review must walk Trends list");
        press(&mut app, &ctx, Key::ArrowDown);
        assert_eq!(app.sel, Some(0));
        press(&mut app, &ctx, Key::ArrowUp);
        assert_eq!(app.sel, Some(1));

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn r27_review_verdict_strip_renders_fair_and_not_fair_controls() {
        let dir = std::env::temp_dir().join(format!("mc-r27-ui-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let args = crate::Args {
            no_detect: true,
            ..Default::default()
        };
        let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());
        let own = engine::Spec {
            id: 261,
            class: "Rogue".into(),
            name: "Subtlety".into(),
        };
        app.report.matches = vec![
            Match {
                id: "cal-m1".into(),
                date: "12/14/2026 12:00:00.000-8".into(),
                bracket: "3v3".into(),
                map: "Nagrand Arena".into(),
                own: own.clone(),
                complete: true,
                result: Outcome::Loss,
                rounds: vec![engine::Round {
                    id: "cal-r1".into(),
                    date: "12/14/2026 12:00:00.000-8".into(),
                    bracket: "3v3".into(),
                    map: "Nagrand Arena".into(),
                    duration_ms: 90_000,
                    complete: true,
                    has_end: true,
                    result: Outcome::Loss,
                    own,
                    rules: (engine::RULE_VERSION, engine::DATA_REVISION),
                    slips: vec![engine::Slip {
                        rule: "ctl.stacked".into(),
                        at_ms: 25_000,
                        impact: engine::MistakeImpact::High,
                        confidence: "High".into(),
                        spell_id: 1833,
                        target: None,
                        fact: "Cheap Shot overlapped Hammer of Justice on Holy Priest with 2.1 s left."
                            .into(),
                        tip: "Wait until Hammer of Justice is about to fade.".into(),
                    }],
                    ..Default::default()
                }],
                ..Default::default()
            }
            .into(),
        ];
        app.report.records = engine::records(&app.report.matches);
        app.report_gen = app.report_gen.wrapping_add(1);
        app.open(0);
        let txt = frame(&mut app, &ctx, egui::vec2(1440.0, 900.0));
        assert!(txt.contains("Fair"), "Review verdict strip must show Fair control: {txt}");
        assert!(
            txt.contains("Not fair"),
            "Review verdict strip must show Not fair control: {txt}"
        );

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn p0_1_app_startup_with_locked_settings_blocks_overwrite_and_surfaces_notice() {
        let dir = std::env::temp_dir().join(format!("mc-p0-1-ui-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let original = serde_json::json!({
            "starred": ["important-match-1"],
            "logger_skipped": false
        });
        let settings_path = dir.join("settings.json");
        let original_bytes = serde_json::to_vec_pretty(&original).unwrap();
        std::fs::write(&settings_path, &original_bytes).unwrap();

        #[cfg(windows)]
        let _lock = {
            use std::os::windows::fs::OpenOptionsExt;
            std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .share_mode(0)
                .open(&settings_path)
                .unwrap()
        };
        #[cfg(unix)]
        struct RestoreMode(std::path::PathBuf);
        #[cfg(unix)]
        impl Drop for RestoreMode {
            fn drop(&mut self) {
                use std::os::unix::fs::PermissionsExt;
                let _ =
                    std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o644));
            }
        }
        #[cfg(unix)]
        let _restore_mode = {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&settings_path, std::fs::Permissions::from_mode(0o000))
                .unwrap();
            RestoreMode(settings_path.clone())
        };

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let args = crate::Args {
            no_detect: true,
            ..Default::default()
        };
        let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());
        assert!(
            app.settings_read_failed,
            "startup read failure must set settings_read_failed"
        );
        assert!(
            app.settings_notice.is_some(),
            "startup read failure must surface settings_notice"
        );

        // User actions must NOT wipe or overwrite the unreadable settings.json.
        app.toggle_star("another-match");
        app.skip_logger();
        assert!(app.settings_read_failed);

        #[cfg(windows)]
        drop(_lock);
        #[cfg(unix)]
        drop(_restore_mode);

        assert_eq!(
            std::fs::read(&settings_path).unwrap(),
            original_bytes,
            "settings.json must stay byte-identical while unreadable"
        );

        // Once readable again, toggle_star merges against the disk copy and preserves important-match-1.
        app.toggle_star("another-match");
        assert!(!app.settings_read_failed);
        let reloaded = crate::paths::Settings::load(&dir).unwrap();
        assert_eq!(
            reloaded.starred,
            vec!["important-match-1".to_string(), "another-match".to_string()]
        );

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn p1_6_unverified_build_shows_analysis_unavailable_instead_of_clean_round() {
        let dir = std::env::temp_dir().join(format!("mc-p1-6-ui-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let args = crate::Args {
            no_detect: true,
            ..Default::default()
        };
        let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());
        let own = engine::Spec {
            id: 254,
            class: "Hunter".into(),
            name: "Marksmanship".into(),
        };
        app.report.matches = vec![
            Match {
                id: "m-unverified".into(),
                date: "12/14/2026 12:00:00.000-8".into(),
                bracket: "3v3".into(),
                map: "Nagrand Arena".into(),
                own: own.clone(),
                duration_ms: 90_000,
                complete: true,
                result: Outcome::Win,
                rounds: vec![engine::Round {
                    id: "r-unverified".into(),
                    date: "12/14/2026 12:00:00.000-8".into(),
                    bracket: "3v3".into(),
                    map: "Nagrand Arena".into(),
                    duration_ms: 90_000,
                    complete: true,
                    has_end: true,
                    result: Outcome::Win,
                    own,
                    rules: (engine::RULE_VERSION, engine::DATA_REVISION),
                    replay: engine::Replay {
                        build: "12.2.0".into(),
                        ..Default::default()
                    },
                    ..Default::default()
                }],
                ..Default::default()
            }
            .into(),
        ];
        app.report.records = engine::records(&app.report.matches);
        app.report_gen = app.report_gen.wrapping_add(1);

        // Matches row shows "Unverified build", never "Clean match".
        app.page = Page::Matches;
        let matches_txt = frame(&mut app, &ctx, egui::vec2(1440.0, 900.0));
        assert!(
            matches_txt.contains("Unverified build"),
            "Matches row must label unverified builds: {matches_txt}"
        );
        assert!(
            !matches_txt.contains("Clean match"),
            "Matches row must not say Clean match for unverified build: {matches_txt}"
        );

        // Review tab shows "Analysis unavailable for build 12.2.0.", never "Clean round".
        app.open(0);
        let review_txt = wait_frame_ready(&mut app, &ctx, egui::vec2(1440.0, 900.0));
        assert!(
            review_txt.contains("Analysis unavailable for build 12.2.0."),
            "Review must report unverified build: {review_txt}"
        );
        assert!(
            !review_txt.contains("Clean round"),
            "Review must not say Clean round for unverified build: {review_txt}"
        );

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn p1_8_fast_source_check_cache_keying_and_worker_timeline_load() {
        use crate::worker::testlog::{death, line, round_start};
        let dir = std::env::temp_dir().join(format!("mc-p1-8-ui-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let logs = dir.join("Logs");
        std::fs::create_dir_all(&logs).unwrap();
        let log_path = logs.join("WoWCombatLog.txt");
        let log_text = line(
            0,
            "COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7",
        ) + &round_start(10, 0)
            + &death(60, 0, true)
            + &line(70, "ARENA_MATCH_END,0,60,0,0");
        std::fs::write(&log_path, &log_text).unwrap();
        engine::import(&logs, dir.join("coach.sqlite")).unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let args = crate::Args {
            no_detect: true,
            logs: Some(logs),
            ..Default::default()
        };
        let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());
        wait_db(&mut app);

        let m = app.report.matches[0].clone();
        let round = m.rounds[0].clone();

        // Fast source availability check succeeds and caches by (match_id, Vec<RoundSliceKey>).
        assert!(app.source_log_available(&m));
        let mut shifted_match = (*m).clone();
        shifted_match.rounds[0].replay.end = log_text.len() as u64 + 1000;
        assert!(
            !app.source_log_available(&shifted_match),
            "changing round slice bounds must miss export_source_cache and fail fast check"
        );

        // Worker timeline load returns Loading immediately, then Ready(Ok) once background finishes.
        let initial = app.timelines(&round);
        assert!(
            matches!(initial, crate::app::TimelineState::Loading),
            "timelines() must not block UI thread on first request"
        );
        let loaded = wait_timeline(&mut app, &round).expect("timeline must load on worker");
        assert!(!loaded.is_empty());

        // Same key hits cache synchronously; changed slice end misses cache cleanly.
        assert!(matches!(
            app.timelines(&round),
            crate::app::TimelineState::Ready(Ok(_))
        ));
        let mut moved_round = round.clone();
        moved_round.replay.end = log_text.len() as u64 + 1000;
        assert!(
            matches!(app.timelines(&moved_round), crate::app::TimelineState::Loading),
            "timeline cache must be keyed by (round_id, file, start, end)"
        );

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn p1_9_six_round_shuffle_with_undecided_sixth_round_does_not_blame_missing_data() {
        let dir = std::env::temp_dir().join(format!("mc-p1-9-ui-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let args = crate::Args {
            no_detect: true,
            ..Default::default()
        };
        let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());
        let own = engine::Spec {
            id: 254,
            class: "Hunter".into(),
            name: "Marksmanship".into(),
        };
        let mut rounds = Vec::new();
        for i in 0..6 {
            let outcome = match i {
                0 | 2 | 3 => Outcome::Win,
                1 | 4 => Outcome::Loss,
                _ => Outcome::Unknown,
            };
            rounds.push(engine::Round {
                id: format!("shuf-r{i}"),
                date: "12/14/2026 12:00:00.000-8".into(),
                bracket: "Shuffle".into(),
                map: "Nagrand Arena".into(),
                duration_ms: 60_000,
                complete: true,
                has_end: i == 5,
                result: outcome,
                own: own.clone(),
                rules: (engine::RULE_VERSION, engine::DATA_REVISION),
                ..Default::default()
            });
        }
        app.report.matches = vec![
            Match {
                id: "shuf-6-undecided".into(),
                date: "12/14/2026 12:00:00.000-8".into(),
                bracket: "Shuffle".into(),
                map: "Nagrand Arena".into(),
                own,
                duration_ms: 360_000,
                complete: false,
                result: Outcome::Unknown,
                rounds,
                ..Default::default()
            }
            .into(),
        ];
        app.report.records = engine::records(&app.report.matches);
        app.report_gen = app.report_gen.wrapping_add(1);
        app.open(0);

        let txt = wait_frame_ready(&mut app, &ctx, egui::vec2(1440.0, 900.0));
        assert!(
            txt.contains("All 6 rounds recorded, but 1 round ended without a death"),
            "6-round Shuffle with undecided 6th round must explain all 6 recorded: {txt}"
        );
        assert!(
            !txt.contains("Check your combat logger"),
            "must not blame combat logger when all 6 rounds were recorded: {txt}"
        );

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn p2_2_and_p2_3_async_startup_load_and_cached_mistakes() {
        use crate::worker::testlog::{death, line, round_start};
        let dir = std::env::temp_dir().join(format!("mc-p2-23-ui-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let logs = dir.join("Logs");
        std::fs::create_dir_all(&logs).unwrap();
        let log_text = line(
            0,
            "COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7",
        ) + &round_start(10, 0)
            + &death(60, 0, true)
            + &line(70, "ARENA_MATCH_END,0,60,0,0");
        std::fs::write(logs.join("WoWCombatLog.txt"), &log_text).unwrap();
        engine::import(&logs, dir.join("coach.sqlite")).unwrap();

        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx);
        let args = crate::Args {
            no_detect: true,
            logs: Some(logs),
            ..Default::default()
        };
        // P2-2: App::new returns without loading SQLite synchronously on the UI thread.
        let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());
        assert!(!app.db_loaded);
        assert!(app.report.matches.is_empty());

        wait_db(&mut app);
        assert_eq!(app.report.matches.len(), 1);

        // P2-3: cached_mistakes returns the same Rc allocation until key changes.
        let round = app.report.matches[0].rounds[0].clone();
        let a = app.cached_mistakes(&round);
        let b = app.cached_mistakes(&round);
        assert!(std::rc::Rc::ptr_eq(&a, &b));

        app.lobby = !app.lobby;
        let c = app.cached_mistakes(&round);
        assert!(!std::rc::Rc::ptr_eq(&a, &c));

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
