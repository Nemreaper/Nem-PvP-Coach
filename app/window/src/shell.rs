//! The window chrome: top bar and tabs, update drawer, toasts, keyboard, banners, and eframe host.
use crate::{
    APP_NAME,
    app::{App, Folder, Page, SettingsTab, ToastKind},
    draw::*,
    export,
    logger_addon::{self, AddonStatus},
    recorder::RecorderStatus,
    self_update::InstallCapability,
    theme::*,
    updater::{self, UpdateStatus},
};
use eframe::egui::{
    self, Align2, CornerRadius, Frame, Key, Margin, Rect, RichText, Sense, Stroke, Ui, pos2, vec2,
};
use std::sync::atomic::Ordering;

pub const TOP_H: f32 = 52.0;
const TABS: [(Page, &str); 4] = [
    (Page::Matches, "Matches"),
    (Page::Review, "Review"),
    (Page::Trends, "Trends"),
    (Page::Settings, "Settings"),
];

impl App {
    pub(crate) fn keyboard(&mut self, ctx: &egui::Context) {
        // G12: Suppress all Review/Matches hotkeys (`V`, `Space`, `L`, `[`, `]`, arrows) while
        // any egui popup or popover (such as the `Sync ▾` popover) is open; popovers therefore
        // provide inline controls instead of promising `Space` while open.
        if egui::Popup::is_any_open(ctx) {
            return;
        }
        let any_focus = ctx.memory(|m| m.focused().is_some());
        let key = |k| ctx.input(|i| i.key_pressed(k));
        let (up, down) = (
            !any_focus && key(Key::ArrowUp),
            !any_focus && key(Key::ArrowDown),
        );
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
                                    self.logger
                                        .log_modes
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
                    self.set_round_manual(self.round - 1);
                }
                if !any_focus && key(Key::ArrowRight) && self.round + 1 < rounds {
                    self.set_round_manual(self.round + 1);
                }
                let prev_moment = !any_focus && key(Key::OpenBracket);
                let next_moment = !any_focus && key(Key::CloseBracket);
                if prev_moment || next_moment {
                    let now = ctx.input(|i| i.time);
                    if let Some(m) = self.current().cloned()
                        && let Some(r) = m.rounds.get(self.round)
                    {
                        let filter = self.mistake_filter();
                        let engine_mistakes: Vec<engine::RoundMistake> =
                            engine::round_mistakes_filtered(r, self.lobby, &filter)
                                .into_iter()
                                .filter(|m| {
                                    self.review_impact_filter == crate::paths::ImpactFilter::All
                                        || m.impact != engine::MistakeImpact::Opportunity
                                })
                                .collect();
                        let ui_mistakes = self.cached_mistakes_with_dismissed(r);
                        let active_ui: Vec<crate::model::Mistake> = ui_mistakes
                            .iter()
                            .filter(|x| {
                                !x.dismissed
                                    && (self.review_impact_filter
                                        == crate::paths::ImpactFilter::All
                                        || x.impact != crate::model::Impact::Opportunity)
                            })
                            .cloned()
                            .collect();
                        let delta = if next_moment { 1 } else { -1 };
                        crate::timeline::step_moment(
                            self,
                            r,
                            self.round,
                            &engine_mistakes,
                            &active_ui,
                            &[],
                            delta,
                            now,
                        );
                    }
                }
                if !any_focus && key(Key::V) {
                    let now = ctx.input(|i| i.time);
                    self.watch_active_moment(now);
                }
                if !any_focus && key(Key::L) && self.replays.is_mpv_connected() {
                    let now = ctx.input(|i| i.time);
                    self.toggle_replay_loop(now);
                }
                if !any_focus && key(Key::Space) && self.replays.is_mpv_connected() {
                    self.toggle_replay_pause();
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
        let icon_rect = Rect::from_min_size(pos2(bar.left() + 16.0, y - 14.0), vec2(28.0, 28.0));
        p.image(
            self.brand_icon.id(),
            icon_rect,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            egui::Color32::WHITE,
        );
        let mut x = icon_rect.right() + 10.0;
        for (word, color) in [("Nem ", INK), ("PvP Coach", ORANGE)] {
            let g = p.layout_job(job(word, display(16.0), color, 0.3));
            let w = g.size().x;
            p.galley(pos2(x, y - g.size().y / 2.0), g, color);
            x += w;
        }
        // Four tabs in a recessed #090909 pill container, centred.
        let tab_w = 92.0;
        let tab_gap = 4.0;
        let tab_pad = 3.0;
        let tab_h = 32.0;
        let tabs_w = tab_w * TABS.len() as f32
            + tab_gap * (TABS.len().saturating_sub(1)) as f32
            + tab_pad * 2.0;
        let left = bar.center().x - tabs_w / 2.0;
        let tabs_well = Rect::from_min_size(
            pos2(left, y - (tab_h + tab_pad * 2.0) / 2.0),
            vec2(tabs_w, tab_h + tab_pad * 2.0),
        );
        p.rect_filled(tabs_well, 8.0, WELL);
        p.rect_stroke(
            tabs_well,
            8.0,
            Stroke::new(1.0, BORDER),
            egui::StrokeKind::Inside,
        );

        // Quiet built-in recording pill (`ARMED` or `REC MM:SS`) strictly when actively armed or
        // recording, placed in the open left lane between brand (`x`) and centered tabs (`left`)
        // so it has zero horizontal overlap against tab pills or Update pill at 1180x720 (G8).
        let rec_status = self.recorder_status();
        let rec_label = if !rec_status.is_active() {
            None
        } else {
            match rec_status {
                RecorderStatus::ArmedPrep { .. } => {
                    Some(("ARMED".to_string(), GOLD, NEUTRAL_BG, GOLD))
                }
                RecorderStatus::Recording { .. } | RecorderStatus::Overrun { .. } => {
                    let secs = rec_status
                        .elapsed(std::time::Instant::now())
                        .unwrap_or_default()
                        .as_secs();
                    let mins = secs / 60;
                    let rem = secs % 60;
                    Some((format!("REC {mins:02}:{rem:02}"), LOSS, LOSS_BG, LOSS))
                }
                _ => None,
            }
        };
        if let Some((text, dot_col, bg_col, bd_col)) = rec_label {
            // N1: Keep the live `REC MM:SS` timer ticking cleanly every second even while idle.
            if matches!(
                rec_status,
                RecorderStatus::Recording { .. } | RecorderStatus::Overrun { .. }
            ) {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_secs(1));
            }
            let rg = p.layout_no_wrap(text, monob(11.5), dot_col);
            let pill_w = rg.size().x + 28.0;
            let pill_left = x + 14.0;
            if pill_left + pill_w <= left - 8.0 {
                let rec_rect = Rect::from_min_max(
                    pos2(pill_left, y - 12.0),
                    pos2(pill_left + pill_w, y + 12.0),
                );
                let rresp = ui
                    .interact(rec_rect, ui.scope_id().with("rec_pill"), Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(
                        "Built-in local recording active — click to open Recording settings",
                    );
                p.rect_filled(rec_rect, 11.0, bg_col);
                p.rect_stroke(
                    rec_rect,
                    11.0,
                    Stroke::new(1.0, if rresp.hovered() { INK } else { bd_col }),
                    egui::StrokeKind::Inside,
                );
                p.circle_filled(pos2(rec_rect.left() + 11.0, y), 3.5, dot_col);
                p.galley(
                    pos2(rec_rect.left() + 20.0, y - rg.size().y / 2.0),
                    rg,
                    dot_col,
                );
                if rresp.clicked() {
                    self.page = Page::Settings;
                    self.settings_tab = SettingsTab::Replays;
                }
            }
        }
        for (i, (page, name)) in TABS.into_iter().enumerate() {
            let r = Rect::from_min_size(
                pos2(
                    tabs_well.left() + tab_pad + (tab_w + tab_gap) * i as f32,
                    tabs_well.top() + tab_pad,
                ),
                vec2(tab_w, tab_h),
            );
            let resp = ui
                .interact(r, ui.scope_id().with(("tab", i)), egui::Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let on = self.page == page;
            if on {
                p.rect_filled(r, 6.0, ORANGE_BG);
                p.rect_filled(
                    Rect::from_min_max(
                        pos2(r.left() + 6.0, r.bottom() - 2.0),
                        pos2(r.right() - 6.0, r.bottom()),
                    ),
                    1.0,
                    ORANGE,
                );
            } else if resp.hovered() {
                p.rect_filled(r, 6.0, SURFACE2);
            }
            if resp.has_focus() {
                p.rect_stroke(
                    r.shrink(1.0),
                    6.0,
                    Stroke::new(1.5, ORANGE_HI),
                    egui::StrokeKind::Inside,
                );
            }
            let color = if on || resp.hovered() { INK } else { MUTED };
            p.text(r.center(), Align2::CENTER_CENTER, name, semi(14.0), color);
            if resp.clicked() {
                self.page = page;
            }
        }
        // Quiet ghost utility controls: Refresh, then the watch state to its left.
        let button = Rect::from_min_max(
            pos2(bar.right() - 88.0, y - 14.0),
            pos2(bar.right() - 16.0, y + 14.0),
        );
        let resp = ui
            .interact(button, ui.scope_id().with("refresh"), egui::Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if resp.hovered() {
            p.rect_filled(button, 6.0, SURFACE_HI);
        }
        p.rect_stroke(
            button,
            6.0,
            Stroke::new(
                if resp.has_focus() { 1.5 } else { 1.0 },
                if resp.has_focus() {
                    ORANGE_HI
                } else if resp.hovered() {
                    BORDER_HI
                } else {
                    BORDER
                },
            ),
            egui::StrokeKind::Inside,
        );
        p.text(
            button.center(),
            Align2::CENTER_CENTER,
            "Refresh",
            body(13.0),
            if resp.hovered() { INK } else { INK2 },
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
            pos2(button.left() - 10.0 - g.size().x - 32.0, y - 14.0),
            pos2(button.left() - 10.0, y + 14.0),
        );
        p.rect_filled(pill, 6.0, WELL);
        p.rect_stroke(
            pill,
            6.0,
            Stroke::new(1.0, BORDER),
            egui::StrokeKind::Inside,
        );
        p.circle_filled(pos2(pill.left() + 14.0, y), 4.0, dot);
        p.galley(pos2(pill.left() + 24.0, y - g.size().y / 2.0), g, INK2);
        ui.interact(pill, ui.scope_id().with("status"), egui::Sense::hover())
            .on_hover_text(&self.status);

        // Update pill: 8px left of the Watching WoW logs status pill.
        if let Some(upd_text) = self.updater.pill_text() {
            let is_err = matches!(self.updater.status, UpdateStatus::Error { .. });
            let (dot_col, fg, bg, border_idle, border_hi) = if is_err {
                (LOSS, LOSS, LOSS_BG, LOSS, LOSS)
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
            p.galley(pos2(upd_pill.left() + 24.0, y - ug.size().y / 2.0), ug, fg);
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

        let (fill, border) = match &status {
            UpdateStatus::Error { .. } => (LOSS_BG, LOSS),
            _ => (SURFACE2, BORDER_HI),
        };

        let mut retry_check = false;
        let mut start_download_info = None;
        let mut cancel_download = false;
        let mut install_now = false;
        let mut defer_install = false;
        let mut open_url = None;
        let mut dismiss_clicked = false;
        let capability = self.updater.capability();
        let block_reason = self.install_block_reason();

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
                                            ui.spacing_mut().item_spacing.x = 8.0;
                                            if matches!(capability, InstallCapability::Supported) {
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
                                                    start_download_info = Some(info.clone());
                                                }
                                                if chip(ui, updater::BTN_DOWNLOAD_ON_GITHUB, false)
                                                {
                                                    open_url = Some(info.release_url.clone());
                                                }
                                            } else {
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
                                            }
                                        },
                                    );
                                });
                                if let InstallCapability::ReadOnly(reason)
                                | InstallCapability::Unsupported(reason) = &capability
                                {
                                    ui.add_space(4.0);
                                    wrapped(ui, reason, body(12.0), GOLD);
                                }
                            }
                            UpdateStatus::Downloading { info, progress } => {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "Downloading v{}…",
                                            info.version
                                        ))
                                        .font(semi(13.5))
                                        .color(INK),
                                    );
                                    ui.add_space(8.0);
                                    ui.label(
                                        RichText::new(progress.format_label())
                                            .font(mono(12.0))
                                            .color(INK2),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if chip(ui, updater::BTN_CANCEL, false) {
                                                cancel_download = true;
                                            }
                                        },
                                    );
                                });
                                ui.add_space(6.0);
                                let bar = egui::ProgressBar::new(progress.fraction().unwrap_or(0.0))
                                    .animate(progress.fraction().is_none())
                                    .desired_height(8.0);
                                ui.add(bar);
                            }
                            UpdateStatus::Verifying { info } => {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(updater::STATUS_VERIFYING)
                                            .font(semi(13.5))
                                            .color(INK),
                                    );
                                    ui.add_space(6.0);
                                    ui.label(
                                        RichText::new(format!("v{}", info.version))
                                            .font(mono(12.0))
                                            .color(ORANGE_HI),
                                    );
                                });
                            }
                            UpdateStatus::ReadyToInstall { info, .. } => {
                                wrapped(
                                    ui,
                                    &format!(
                                        "Version v{} is downloaded and verified (SHA-256). Close and restart {APP_NAME} to install?",
                                        info.version
                                    ),
                                    semi(13.0),
                                    INK,
                                );
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    if let Some(reason) = block_reason {
                                        ui.label(
                                            RichText::new(reason).font(body(12.5)).color(GOLD),
                                        );
                                    }
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.spacing_mut().item_spacing.x = 8.0;
                                            let can_install = block_reason.is_none();
                                            let cta = egui::Button::new(
                                                RichText::new(updater::BTN_CLOSE_AND_INSTALL_NOW)
                                                    .font(semi(13.0))
                                                    .color(if can_install { BG } else { MUTED }),
                                            )
                                            .fill(if can_install { ORANGE } else { SURFACE })
                                            .corner_radius(CornerRadius::same(5))
                                            .min_size(vec2(0.0, 28.0));
                                            let resp = ui.add_enabled(can_install, cta);
                                            let resp = if can_install {
                                                resp.on_hover_cursor(egui::CursorIcon::PointingHand)
                                            } else {
                                                resp
                                            };
                                            if resp.clicked() {
                                                install_now = true;
                                            }
                                            if chip(ui, updater::BTN_LATER, false) {
                                                defer_install = true;
                                            }
                                        },
                                    );
                                });
                            }
                            UpdateStatus::Installing { info } => {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(updater::STATUS_INSTALLING)
                                            .font(semi(13.5))
                                            .color(ORANGE_HI),
                                    );
                                    ui.add_space(6.0);
                                    ui.label(
                                        RichText::new(format!("v{}", info.version))
                                            .font(mono(12.0))
                                            .color(INK2),
                                    );
                                });
                            }
                            UpdateStatus::Error {
                                message,
                                release_url,
                                retry_info,
                                can_retry,
                            } => {
                                ui.horizontal(|ui| {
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
                                            let gh_label = if retry_info.is_some() || !can_retry {
                                                updater::BTN_DOWNLOAD_ON_GITHUB
                                            } else {
                                                updater::BTN_OPEN_GITHUB_RELEASE
                                            };
                                            if chip(ui, gh_label, false) {
                                                open_url = Some(release_url.clone());
                                            }
                                            if *can_retry && chip(ui, updater::BTN_RETRY, false) {
                                                if let Some(info) = retry_info
                                                    && matches!(
                                                        capability,
                                                        InstallCapability::Supported
                                                    )
                                                {
                                                    start_download_info = Some(info.clone());
                                                } else {
                                                    retry_check = true;
                                                }
                                            }
                                            ui.with_layout(
                                                egui::Layout::left_to_right(egui::Align::Center),
                                                |ui| {
                                                    wrapped(ui, message, semi(13.0), LOSS);
                                                },
                                            );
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

        if install_now {
            let ctx = ui.ctx().clone();
            self.apply_update_now(&ctx);
        } else if defer_install {
            self.updater.defer_install();
        } else if cancel_download {
            self.updater.cancel_download();
        } else if let Some(info) = start_download_info {
            let cfg = self.self_update_config();
            self.updater.start_download(info, cfg);
        } else if retry_check {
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
        if self.page == Page::Settings || self.logger.status != AddonStatus::NotInstalled {
            return;
        }
        let mut install_clicked = false;
        let mut browse_clicked = false;
        let mut skip_clicked = false;
        let full_path = self
            .logger
            .addons_dir
            .as_ref()
            .map(|p| p.display().to_string());
        let max_path_chars = ((ui.available_width() - 560.0) / 7.2).clamp(36.0, 96.0) as usize;
        let path_note = full_path
            .as_deref()
            .map(|s| logger_addon::truncate_path(s, max_path_chars));
        let has_addons_dir = self.logger.addons_dir.is_some();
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
                    ui.label(
                        RichText::new("Settings notice")
                            .font(semi(14.0))
                            .color(GOLD),
                    );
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
                && self.timelines.is_idle()
                && self.replays.is_scan_idle()
                && (self.pending_args.is_none() || self.frames > 400)
                && self.frames > 15;
            if ready && !s.requested {
                s.requested = true;
                let path = s.path.clone();
                let done = s.done.clone();
                let c2 = ctx.clone();
                ctx.request_screenshot(move |img| {
                    save_png(&path, &img);
                    done.store(true, Ordering::Release);
                    c2.request_repaint();
                });
            }
            if s.done.load(Ordering::Acquire) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            ctx.request_repaint();
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{News, Toast};
    use engine::{Match, Outcome, Round, Spec};

    fn make_test_app(slug: &str) -> (App, egui::Context, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("mc-shell-{slug}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let args = crate::Args {
            no_detect: true,
            ..Default::default()
        };
        let app = App::new(&cc, args, dir.clone(), std::time::Instant::now());
        (app, ctx, dir)
    }

    fn render_panel(ctx: &egui::Context, size: egui::Vec2, mut f: impl FnMut(&mut Ui)) -> String {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(Default::default(), size)),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            egui::CentralPanel::default()
                .frame(Frame::new().fill(BG))
                .show(ui, |ui| f(ui));
        });
        out.textures_delta.clear();
        let mut text = String::new();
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
        out.shapes.iter().for_each(|s| walk(&s.shape, &mut text));
        text
    }

    fn press_key(app: &mut App, ctx: &egui::Context, key: Key) {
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

    fn sample_match(id: &str, rounds: usize) -> Match {
        let own = Spec {
            id: 254,
            class: "Hunter".into(),
            name: "Marksmanship".into(),
        };
        Match {
            id: id.into(),
            date: "12/20/2026 12:00:00.000-8".into(),
            bracket: if rounds > 1 {
                "Shuffle".into()
            } else {
                "3v3".into()
            },
            map: "Nagrand Arena".into(),
            own: own.clone(),
            complete: true,
            result: Outcome::Win,
            rounds: (0..rounds)
                .map(|i| Round {
                    id: format!("{id}-r{i}"),
                    date: "12/20/2026 12:00:00.000-8".into(),
                    bracket: if rounds > 1 {
                        "Shuffle".into()
                    } else {
                        "3v3".into()
                    },
                    map: "Nagrand Arena".into(),
                    own: own.clone(),
                    complete: true,
                    result: Outcome::Win,
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn keyboard_handles_empty_selection_round_bounds_and_page_transitions() {
        let (mut app, ctx, dir) = make_test_app("keys");
        // Empty match list: navigation keys do nothing without panicking.
        app.page = Page::Matches;
        app.sel = None;
        press_key(&mut app, &ctx, Key::ArrowDown);
        press_key(&mut app, &ctx, Key::Enter);
        assert_eq!(app.sel, None);
        assert_eq!(app.page, Page::Matches);

        // Populated with two matches (newest first in visible = [1, 0]).
        app.report.matches = vec![sample_match("m0", 1).into(), sample_match("m1", 3).into()];
        app.caches.bump_report();
        app.sel = None;

        // Enter with no selection stays on Matches; ArrowDown picks newest (1).
        press_key(&mut app, &ctx, Key::Enter);
        assert_eq!(app.page, Page::Matches);
        press_key(&mut app, &ctx, Key::ArrowDown);
        assert_eq!(app.sel, Some(1));

        // Enter opens Review and clears stale review_list.
        app.review_list = Some(vec![0]);
        press_key(&mut app, &ctx, Key::Enter);
        assert_eq!(app.page, Page::Review);
        assert!(app.review_list.is_none());

        // Left/Right clamp round to [0, rounds - 1].
        app.round = 0;
        press_key(&mut app, &ctx, Key::ArrowLeft);
        assert_eq!(app.round, 0);
        press_key(&mut app, &ctx, Key::ArrowRight);
        assert_eq!(app.round, 1);
        press_key(&mut app, &ctx, Key::ArrowRight);
        assert_eq!(app.round, 2);
        press_key(&mut app, &ctx, Key::ArrowRight);
        assert_eq!(app.round, 2, "must clamp at last round");

        // Escape returns to Matches; Trends/Settings ignore arrows.
        press_key(&mut app, &ctx, Key::Escape);
        assert_eq!(app.page, Page::Matches);
        app.page = Page::Settings;
        press_key(&mut app, &ctx, Key::ArrowDown);
        assert_eq!(app.sel, Some(1));

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn empty_state_renders_all_branch_messages_without_panics() {
        let (mut app, ctx, dir) = make_test_app("empty-states");
        let size = egui::vec2(1280.0, 800.0);

        // 1. Missing folder with no logs path.
        app.folder = Folder::Missing;
        app.logs = None;
        let t1 = render_panel(&ctx, size, |ui| app.empty_state(ui));
        assert!(t1.contains("Where is World of Warcraft?"), "{t1}");

        // 2. Missing folder with explicit logs path.
        app.logs = Some(dir.join("MissingLogs"));
        let t2 = render_panel(&ctx, size, |ui| app.empty_state(ui));
        assert!(t2.contains("World of Warcraft folder not found"), "{t2}");

        // 3. Importing in progress.
        app.folder = Folder::Ok;
        app.importing = Some((0, 3));
        let t3 = render_panel(&ctx, size, |ui| app.empty_state(ui));
        assert!(t3.contains("Reading your combat logs…"), "{t3}");
        assert!(t3.contains("File 1 of 3."), "{t3}");

        // 4. Folder OK, worker seen, 0 log files.
        app.importing = None;
        app.worker_seen = true;
        app.log_files = 0;
        let t4 = render_panel(&ctx, size, |ui| app.empty_state(ui));
        assert!(t4.contains("No combat logs found"), "{t4}");

        // 5. Folder OK, worker seen, 2 log files but 0 arena matches.
        app.log_files = 2;
        let t5 = render_panel(&ctx, size, |ui| app.empty_state(ui));
        assert!(t5.contains("No arena matches in your logs"), "{t5}");
        assert!(t5.contains("2 combat logs were read"), "{t5}");

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn news_banner_toast_and_banners_transition_cleanly() {
        let (mut app, ctx, dir) = make_test_app("banners");
        let size = egui::vec2(1280.0, 800.0);
        app.report.matches = vec![sample_match("m1", 2).into()];
        app.caches.bump_report();

        // 1. News banner for unknown match ID auto-clears.
        app.news = Some(News {
            match_id: "unknown".into(),
            round: 0,
            text: "Gone".into(),
            opened: false,
            since: 0.0,
        });
        let _ = render_panel(&ctx, size, |ui| app.news_banner(ui, 1.0));
        assert!(app.news.is_none());

        // 2. Unopened news stays visible on Matches, auto-clears when already viewing that round on Review.
        app.page = Page::Matches;
        app.news = Some(News {
            match_id: "m1".into(),
            round: 1,
            text: "New Shuffle result".into(),
            opened: false,
            since: 0.0,
        });
        let seen = render_panel(&ctx, size, |ui| app.news_banner(ui, 5.0));
        assert!(seen.contains("New Shuffle result"), "{seen}");
        assert!(app.news.is_some());

        app.page = Page::Review;
        app.sel = Some(0);
        app.round = 1;
        let _ = render_panel(&ctx, size, |ui| app.news_banner(ui, 6.0));
        assert!(
            app.news.is_none(),
            "viewing the round must clear unopened news"
        );

        // 3. Opened news fades after 30 s.
        app.news = Some(News {
            match_id: "m1".into(),
            round: 0,
            text: "Auto-opened".into(),
            opened: true,
            since: 10.0,
        });
        let seen = render_panel(&ctx, size, |ui| app.news_banner(ui, 35.0));
        assert!(seen.contains("Auto-opened"), "{seen}");
        assert!(app.news.is_some());
        let _ = render_panel(&ctx, size, |ui| app.news_banner(ui, 41.0));
        assert!(app.news.is_none(), "opened news must expire after 30 s");

        // 4. Toast renders all three kinds and expires past duration.
        for (toast, now_ok, now_expired) in [
            (Toast::info("No new matches", 10.0), 12.0, 17.0),
            (
                Toast::export_success("Exported match.zip", 10.0, dir.join("match.zip")),
                12.0,
                19.0,
            ),
            (Toast::export_warning("Export failed", 10.0), 12.0, 19.0),
        ] {
            let expected = toast.text.clone();
            app.toast = Some(toast);
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(Default::default(), size)),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| app.toast(ui.ctx(), now_ok));
            out.textures_delta.clear();
            assert!(app.toast.is_some(), "toast {expected} should stay active");

            let input2 = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(Default::default(), size)),
                ..Default::default()
            };
            let mut out2 = ctx.run_ui(input2, |ui| app.toast(ui.ctx(), now_expired));
            out2.textures_delta.clear();
            assert!(app.toast.is_none(), "toast {expected} should expire");
        }

        // 5. Settings notice, error banner, and slim onboarding banner on Review vs hidden on Settings.
        app.settings_notice = Some("Recovered settings.json".into());
        app.error = Some("Disk full".into());
        app.logger.status = AddonStatus::NotInstalled;
        app.page = Page::Review;
        let combined = render_panel(&ctx, size, |ui| {
            app.onboarding_banner(ui, 1.0);
            app.settings_notice_banner(ui);
            app.error_banner(ui);
        });
        assert!(combined.contains("Auto-log PvP matches"), "{combined}");
        assert!(combined.contains("Recovered settings.json"), "{combined}");
        assert!(combined.contains("Disk full"), "{combined}");

        app.page = Page::Settings;
        let on_settings = render_panel(&ctx, size, |ui| app.onboarding_banner(ui, 1.0));
        assert!(
            on_settings.is_empty(),
            "onboarding banner must stay hidden on Settings: {on_settings}"
        );

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
