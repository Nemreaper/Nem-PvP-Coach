//! The window frame: top bar and tabs, imports and news, keyboard, banners.
use crate::{
    APP_NAME,
    app::{App, Folder, News, Page},
    draw::*,
    logger_addon::{self, AddonStatus},
    theme::*,
    updater::{self, RetryAction, UpdateStatus},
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
            let mut s = crate::paths::Settings::load(&self.data);
            s.logs_dir = Some(logs.clone());
            s.save(&self.data);
            self.logs = Some(logs.clone());
            self.folder = Folder::Unknown;
            self.error = None;
            self.worker_seen = false;
            let _ = self.worker.tx.send(Cmd::SetLogs(logs));
        }
    }

    pub fn refresh(&mut self) {
        self.status = "Checking for new matches…".into();
        self.manual_refresh = true;
        let _ = self.worker.tx.send(Cmd::Refresh);
    }

    /// Forget the saved results and build them again from the logs that still exist.
    pub fn reset_database(&mut self) {
        self.report = Default::default();
        self.sel = None;
        self.snapshot = None;
        self.news = None;
        let _ = self.worker.tx.send(Cmd::Reset);
    }

    pub(crate) fn keyboard(&mut self, ctx: &egui::Context) {
        if ctx.memory(|m| m.focused().is_some()) {
            return;
        }
        let key = |k| ctx.input(|i| i.key_pressed(k));
        let (up, down) = (key(Key::ArrowUp), key(Key::ArrowDown));
        match self.page {
            Page::Matches => {
                let list = self.visible();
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
                    self.select(list[p]);
                }
                if key(Key::Enter) && here.is_some() {
                    self.page = Page::Review;
                }
            }
            Page::Review => {
                // Up and Down walk the listed matches, Left and Right the Shuffle rounds.
                let list = self.visible();
                if let Some(p) = list.iter().position(|&i| Some(i) == self.sel) {
                    if up && p > 0 {
                        self.select(list[p - 1]);
                    }
                    if down && p + 1 < list.len() {
                        self.select(list[p + 1]);
                    }
                }
                let rounds = self.current().map_or(1, |m| m.rounds.len());
                if key(Key::ArrowLeft) && self.round > 0 {
                    self.set_round(self.round - 1);
                }
                if key(Key::ArrowRight) && self.round + 1 < rounds {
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
            Stroke::new(1.0, BORDER),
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

    /// Non-blocking inline auto-updater drawer anchored directly below `top_bar`.
    pub(crate) fn update_drawer(&mut self, ui: &mut Ui, now: f64) {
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
            UpdateStatus::Error { .. }
            | UpdateStatus::MacFinderFallback {
                permission_denied: true,
                ..
            } => (err_fill, LOSS),
            UpdateStatus::Applying { .. }
            | UpdateStatus::MacFinderFallback {
                permission_denied: false,
                ..
            } => (SURFACE2, WIN_BORDER),
            _ => (SURFACE2, BORDER_HI),
        };

        let mut start_download = None;
        let mut cancel_clicked = false;
        let mut retry_action = None;
        let mut open_url = None;
        let mut reveal_path = None;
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
                                                RichText::new(updater::BTN_DOWNLOAD_UPDATE)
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
                                                start_download = Some(info.clone());
                                            }
                                        },
                                    );
                                });
                            }
                            UpdateStatus::Downloading {
                                downloaded, total, ..
                            } => {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(updater::STATUS_DOWNLOADING)
                                            .font(semi(13.5))
                                            .color(INK),
                                    );
                                    let progress_txt = match *total {
                                        Some(t) if t > 0 => format!(
                                            "{} / {}",
                                            updater::format_bytes_mb(*downloaded),
                                            updater::format_bytes_mb(t)
                                        ),
                                        _ => updater::format_bytes_mb(*downloaded),
                                    };
                                    ui.add_space(6.0);
                                    ui.label(
                                        RichText::new(progress_txt).font(mono(12.0)).color(INK2),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if chip(ui, updater::BTN_CANCEL, false) {
                                                cancel_clicked = true;
                                            }
                                        },
                                    );
                                });
                                ui.add_space(6.0);
                                let frac = total
                                    .filter(|&t| t > 0)
                                    .map(|t| (*downloaded as f32 / t as f32).clamp(0.0, 1.0));
                                draw_update_progress_bar(ui, frac, now);
                            }
                            UpdateStatus::Verifying { .. } => {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(updater::STATUS_VERIFYING)
                                            .font(semi(13.5))
                                            .color(INK),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if chip(ui, updater::BTN_CANCEL, false) {
                                                cancel_clicked = true;
                                            }
                                        },
                                    );
                                });
                                ui.add_space(6.0);
                                draw_update_progress_bar(ui, None, now);
                            }
                            UpdateStatus::Applying { version } => {
                                ui.horizontal(|ui| {
                                    let (dot_r, _) =
                                        ui.allocate_exact_size(vec2(10.0, 16.0), Sense::hover());
                                    ui.painter().circle_filled(dot_r.center(), 4.0, WIN);
                                    ui.label(
                                        RichText::new(updater::label_updating_restarting(version))
                                            .font(semi(13.5))
                                            .color(WIN),
                                    );
                                });
                            }
                            UpdateStatus::MacFinderFallback {
                                version,
                                app_path,
                                permission_denied,
                            } => {
                                ui.horizontal(|ui| {
                                    ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing.y = 3.0;
                                        let (msg, col) = if *permission_denied {
                                            (updater::ERR_MACOS_PERMISSIONS.to_string(), LOSS)
                                        } else {
                                            (updater::label_macos_finder_fallback(version), WIN)
                                        };
                                        ui.label(RichText::new(msg).font(semi(13.0)).color(col));
                                        ui.label(
                                            RichText::new(updater::MACOS_GATEKEEPER_NOTE)
                                                .font(body(12.0))
                                                .color(INK2),
                                        );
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
                                                .clicked()
                                            {
                                                dismiss_clicked = true;
                                            }
                                            let cta = egui::Button::new(
                                                RichText::new(updater::BTN_SHOW_IN_FINDER)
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
                                                reveal_path = Some(app_path.clone());
                                            }
                                        },
                                    );
                                });
                            }
                            UpdateStatus::Cancelled { info } => {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(updater::STATUS_CANCELLED)
                                            .font(semi(13.0))
                                            .color(INK2),
                                    );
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
                                            if chip(ui, updater::BTN_RETRY, false) {
                                                retry_action =
                                                    Some(RetryAction::Download(info.clone()));
                                            }
                                        },
                                    );
                                });
                            }
                            UpdateStatus::Error {
                                message,
                                retry,
                                release_url,
                                ..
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
                                                retry_action = Some(retry.clone());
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

        if let Some(info) = start_download {
            self.updater.start_download(info);
        } else if cancel_clicked {
            self.updater.cancel_active();
        } else if let Some(action) = retry_action {
            match action {
                RetryAction::Check => self.updater.start_check(true),
                RetryAction::Download(info) => self.updater.start_download(info),
            }
        } else if let Some(url) = open_url {
            updater::open_release_url(&url);
        } else if let Some(path) = reveal_path {
            updater::reveal_in_finder(&path);
        } else if dismiss_clicked {
            self.updater.dismiss_drawer();
        }
    }

    /// Short confirmations, such as "No new matches".
    fn toast(&mut self, ctx: &egui::Context, now: f64) {
        let Some((text, at)) = self.toast.clone() else {
            return;
        };
        if now - at > 6.0 {
            self.toast = None;
            return;
        }
        egui::Area::new(egui::Id::unique("toast"))
            .anchor(Align2::RIGHT_BOTTOM, vec2(-20.0, -16.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(SURFACE2)
                    .stroke(Stroke::new(1.0, BORDER_HI))
                    .corner_radius(6)
                    .inner_margin(Margin::symmetric(14, 9))
                    .show(ui, |ui| {
                        ui.label(RichText::new(text).font(semi(14.0)).color(INK));
                    });
            });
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
            self.toast = Some((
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
        if let Some(upd_toast) = self.updater.poll(now) {
            self.toast = Some((upd_toast, now));
        }
        while let Ok(msg) = self.worker.rx.try_recv() {
            self.worker_seen = true;
            match msg {
                Msg::Progress { done, total } => {
                    self.importing = Some((done, total));
                    self.folder = Folder::Ok;
                }
                Msg::Report {
                    report,
                    changed,
                    auto,
                    files,
                } => {
                    // The very first import of a folder has nothing to compare with.
                    let first = self.report.matches.is_empty() && !auto && !self.manual_refresh;
                    let prev = self.current().map(|m| m.id.clone());
                    let had_default = self.filters.spec == self.default_spec()
                        && self.rec_spec == self.default_spec();
                    self.report = *report;
                    self.log_files = files;
                    self.folder = Folder::Ok;
                    self.importing = None;
                    self.error = None;
                    let n = self.report.matches.len();
                    self.sel = prev
                        .as_ref()
                        .and_then(|id| self.report.matches.iter().position(|m| &m.id == id))
                        .or(n.checked_sub(1));
                    if had_default {
                        self.reset_specs();
                    }
                    // A round still being written has new lines to read.
                    self.snapshot = None;
                    self.status = watching(files);
                    let told = !first && self.announce(&changed, prev.as_deref(), now);
                    if !told && self.manual_refresh {
                        self.toast = Some(("No new matches".into(), now));
                    }
                    self.manual_refresh = false;
                    self.apply_args();
                }
                Msg::Idle { files } => {
                    self.folder = Folder::Ok;
                    self.log_files = files;
                    self.importing = None;
                    self.status = watching(files);
                    if self.manual_refresh {
                        self.toast = Some(("No new matches".into(), now));
                    }
                    self.manual_refresh = false;
                }
                Msg::NoFolder => {
                    self.folder = Folder::Missing;
                    self.importing = None;
                    self.status = "No WoW folder chosen".into();
                    self.manual_refresh = false;
                }
                Msg::Error(e) => {
                    self.error = Some(e);
                    self.importing = None;
                    self.status = "Import failed".into();
                    self.manual_refresh = false;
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
    pub(crate) fn onboarding_banner(&mut self, ui: &mut Ui, now: f64) {
        if self.page == Page::Settings || self.logger_status != AddonStatus::NotInstalled {
            return;
        }
        let mut install_clicked = false;
        let mut browse_clicked = false;
        let mut skip_clicked = false;
        let path_note = self.addons_dir.as_ref().map(|p| {
            let s = p.display().to_string();
            logger_addon::truncate_path(&s, 56)
        });
        let has_addons_dir = self.addons_dir.is_some();

        let resp = Frame::new()
            .fill(ORANGE_BG)
            .stroke(Stroke::new(1.0, ORANGE))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(
                            RichText::new("Auto-log PvP matches")
                                .font(semi(14.0))
                                .color(INK),
                        );
                        ui.label(
                            RichText::new(
                                "Install the lightweight NemPvPLogger addon to automatically record your PvP combat logs and turn on Advanced Combat Logging.",
                            )
                            .font(body(12.5))
                            .color(INK2),
                        );
                        if let Some(p) = &path_note {
                            ui.label(RichText::new(p).font(mono(12.0)).color(MUTED));
                        }
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let skip_btn = egui::Button::new(
                            RichText::new("Skip, I already log PvP")
                                .font(body(12.5))
                                .color(MUTED),
                        )
                        .frame(false);
                        if ui
                            .add(skip_btn)
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            skip_clicked = true;
                        }
                        if !has_addons_dir && chip(ui, "Browse WoW folder…", false) {
                            browse_clicked = true;
                        }
                        let cta = egui::Button::new(
                            RichText::new("Install NemPvPLogger")
                                .font(semi(13.5))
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
        // 3px solid ORANGE left accent bar on inner left edge.
        let bar = Rect::from_min_size(
            pos2(resp.rect.left() + 1.0, resp.rect.top() + 1.0),
            vec2(3.0, (resp.rect.height() - 2.0).max(0.0)),
        );
        ui.painter().rect_filled(bar, 2.0, ORANGE);
        ui.add_space(6.0);

        if install_clicked {
            self.install_or_update_logger(now);
        } else if browse_clicked {
            self.choose_addons_folder();
        } else if skip_clicked {
            self.skip_logger();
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
                            self.refresh();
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
                self.update_drawer(ui, now);
                ui.spacing_mut().item_spacing.y = 4.0;
                self.onboarding_banner(ui, now);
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
        if let Some(exit_at) = self.updater.exit_at {
            if now >= exit_at {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(50));
            }
        }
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
            let ready = self.worker_seen
                && self.importing.is_none()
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

fn draw_update_progress_bar(ui: &mut Ui, fraction: Option<f32>, now: f64) {
    let (track, _) = ui.allocate_exact_size(vec2(ui.available_width(), 8.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(track, 4.0, WELL);
    match fraction {
        Some(f) => {
            let w = (track.width() * f.clamp(0.0, 1.0)).max(0.0);
            if w > 0.5 {
                let fill = Rect::from_min_size(track.min, vec2(w, track.height()));
                p.rect_filled(fill, 4.0, ORANGE);
            }
        }
        None => {
            let seg_w = (track.width() * 0.28).max(40.0);
            let travel = (track.width() - seg_w).max(0.0);
            let phase = ((now * 0.85) % 1.0) as f32;
            let x = track.left() + travel * phase;
            let fill = Rect::from_min_size(pos2(x, track.top()), vec2(seg_w, track.height()));
            p.rect_filled(fill, 4.0, ORANGE);
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(40));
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
            frame(&mut app, &ctx, size);
            let seen = frame(&mut app, &ctx, size);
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
        frame(&mut app, &ctx, size);
        let seen = frame(&mut app, &ctx, size);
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
        let size = egui::vec2(1440.0, 900.0);

        // Matches tab shows the 6-round Mugambala strip (R1 L, R2 L, R3 W..R6 W).
        app.page = Page::Matches;
        frame(&mut app, &ctx, size);
        let matches_txt = frame(&mut app, &ctx, size);
        for seg in ["R1 L", "R2 L", "R3 W", "R4 W", "R5 W", "R6 W", "R2 –"] {
            assert!(matches_txt.contains(seg), "missing {seg}: {matches_txt}");
        }

        // Trends tab on default Marksmanship Hunter: all 6 insights + quiet below-minimum trend note.
        app.page = Page::Trends;
        frame(&mut app, &ctx, size);
        let mm_txt = frame(&mut app, &ctx, size);
        for expected in [
            "TOUGHEST MATCHUP",
            "Frost Mage",
            "FIX ONE THING",
            "Medallion, then new control",
            "MISTAKE TREND",
            "needs 9 more rounds",
            "PREVENTABLE & FIRST DEATHS",
            "18% first death",
            "COUNTER SHOT DISCIPLINE",
            "92%",
            "CONTROL & TRINKET TEMPO",
            "Scatter Shot",
        ] {
            assert!(mm_txt.contains(expected), "missing {expected}: {mm_txt}");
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
        assert!(
            rendered_pcts >= 4,
            "expected local percentages on Trends, found {rendered_pcts}"
        );

        // Trends tab on All Specs: Mistake Trend unlocks a verdict (22 >= 20 scored rounds).
        app.rec_spec = None;
        frame(&mut app, &ctx, size);
        let all_txt = frame(&mut app, &ctx, size);
        assert!(
            all_txt.contains("Improving")
                || all_txt.contains("Steady")
                || all_txt.contains("Worsening"),
            "expected trend verdict on All Specs: {all_txt}"
        );
        assert!(all_txt.contains("Discipline Priest"), "{all_txt}");

        // Below-minimum spec (Assassination Rogue: 4 rounds) shows quiet "Needs N more rounds" lines.
        app.rec_spec = Some("Assassination Rogue".into());
        frame(&mut app, &ctx, size);
        let low_txt = frame(&mut app, &ctx, size);
        assert!(low_txt.contains("Needs 1 more round"), "{low_txt}");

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
            app.report.matches.push(Match {
                id: format!("m-{idx}"),
                date: "12/17/2026 12:00:00.000-8".into(),
                bracket: (*b).into(),
                map: "Nagrand Arena".into(),
                complete: true,
                result: Outcome::Win,
                ..Default::default()
            });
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
            app.toast.as_ref().map(|(t, _)| t.as_str()),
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
        let saved = crate::paths::Settings::load(&dir);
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
        app.report = report;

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
        let single_checks: [(&str, fn(&mut crate::paths::LogModes), &[&str]); 6] = [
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

        // Available: pill shows Update v0.4.0; snoozing hides pill.
        let info = updater::ReleaseInfo {
            version: "0.4.0".into(),
            tag: "v0.4.0".into(),
            asset_name: "Nem-PvP-Coach-v0.4.0-windows-x64.zip".into(),
            asset_url: "https://github.com/Nemreaper/Nem-PvP-Coach/releases/download/v0.4.0/Nem-PvP-Coach-v0.4.0-windows-x64.zip".into(),
            asset_size: 20 * 1024 * 1024,
            checksums_url: Some("https://github.com/Nemreaper/Nem-PvP-Coach/releases/download/v0.4.0/SHA256SUMS.txt".into()),
            release_url: "https://github.com/Nemreaper/Nem-PvP-Coach/releases/tag/v0.4.0".into(),
            summary: "In-app auto-updater with SHA-256 verification.".into(),
        };
        app.page = Page::Matches;
        app.updater.status = UpdateStatus::Available(info.clone());
        app.updater.drawer_open = true;
        let avail = frame(&mut app, &ctx, size);
        for expected in [
            "Update v0.4.0",
            "Version v0.4.0 is available.",
            "Release notes",
            "Download & Update",
        ] {
            assert!(avail.contains(expected), "missing {expected}: {avail}");
        }

        // Snoozing hides pill and drawer.
        app.updater.snooze_current();
        let snoozed = frame(&mut app, &ctx, size);
        assert!(!snoozed.contains("Update v0.4.0"), "{snoozed}");
        assert!(!snoozed.contains("Download & Update"), "{snoozed}");

        // Downloading & Verifying states.
        app.updater.snoozed_version = None;
        app.updater.drawer_open = true;
        app.updater.status = UpdateStatus::Downloading {
            info: info.clone(),
            downloaded: 10 * 1024 * 1024,
            total: Some(20 * 1024 * 1024),
        };
        let dl = frame(&mut app, &ctx, size);
        assert!(dl.contains("Downloading…"), "{dl}");
        assert!(dl.contains("Downloading… 50%"), "{dl}");
        assert!(dl.contains("Cancel"), "{dl}");

        app.updater.status = UpdateStatus::Verifying { info: info.clone() };
        let ver = frame(&mut app, &ctx, size);
        assert!(ver.contains("Verifying checksum…"), "{ver}");

        // Applying state.
        app.updater.status = UpdateStatus::Applying {
            version: "0.4.0".into(),
        };
        let applying = frame(&mut app, &ctx, size);
        assert!(
            applying.contains("Updating to v0.4.0 and restarting…"),
            "{applying}"
        );

        // macOS Finder fallback (standard + /Applications permission denied).
        app.updater.status = UpdateStatus::MacFinderFallback {
            version: "0.4.0".into(),
            app_path: dir.join("Nem PvP Coach.app"),
            permission_denied: false,
        };
        let mac_ok = frame(&mut app, &ctx, size);
        assert!(
            mac_ok.contains(
                "Downloaded and verified v0.4.0. Drag the new app into Applications to replace the old one."
            ),
            "{mac_ok}"
        );
        assert!(mac_ok.contains("Show in Finder"), "{mac_ok}");
        assert!(
            mac_ok.contains("Note: macOS may ask for Open Anyway once on the new version."),
            "{mac_ok}"
        );

        app.updater.status = UpdateStatus::MacFinderFallback {
            version: "0.4.0".into(),
            app_path: dir.join("Nem PvP Coach.app"),
            permission_denied: true,
        };
        let mac_perm = frame(&mut app, &ctx, size);
        assert!(
            mac_perm.contains(
                "Couldn't replace the app in /Applications due to permissions. Click Show in Finder and drag the new app into Applications manually."
            ),
            "{mac_perm}"
        );

        // Error & Cancelled states.
        app.updater.status = UpdateStatus::Error {
            message: updater::ERR_SHA256_MISMATCH.into(),
            retry: RetryAction::Download(info.clone()),
            release_url: info.release_url.clone(),
            info: Some(info.clone()),
        };
        let err = frame(&mut app, &ctx, size);
        assert!(
            err.contains(
                "Update aborted: SHA-256 checksum didn't match the release manifest. Nothing was changed."
            ),
            "{err}"
        );
        assert!(err.contains("Retry"), "{err}");
        assert!(err.contains("Open GitHub Release"), "{err}");

        app.updater.status = UpdateStatus::Cancelled { info };
        let cancelled = frame(&mut app, &ctx, size);
        assert!(cancelled.contains("Update cancelled."), "{cancelled}");

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
