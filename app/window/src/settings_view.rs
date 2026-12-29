//! Settings: where the logs are, companion PvP logger & mode filters, and saved data.
use crate::{
    app::{App, Folder, SettingsTab},
    draw::*,
    logger_addon::AddonStatus,
    paths::{self, ReplayPlayerKind, ReplaySpeed},
    replay_bridge,
    theme::*,
    updater::{self, UpdateStatus},
    util::date_parts,
};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, Frame, Margin, RichText, Sense, Stroke, StrokeKind, Ui,
    pos2, vec2,
};

fn heading(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(display(16.0)).color(INK));
    ui.add_space(4.0);
}

fn state(ui: &mut Ui, ok: Option<bool>, text: &str) {
    let color = match ok {
        Some(true) => WIN,
        Some(false) => GOLD,
        None => MUTED,
    };
    ui.horizontal_wrapped(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(10.0, 16.0), egui::Sense::hover());
        ui.painter().circle_filled(r.center(), 4.0, color);
        ui.label(RichText::new(text).font(body(14.0)).color(INK));
    });
}

pub fn show(app: &mut App, ui: &mut Ui, now: f64) {
    egui::ScrollArea::vertical()
        .id_salt("settings")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let w = (ui.available_width() - 48.0).min(860.0);
            ui.vertical_centered(|ui| {
                ui.allocate_ui_with_layout(
                    vec2(w, 0.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.spacing_mut().item_spacing.y = 6.0;
                        ui.add_space(16.0);
                        settings_subtabs(app, ui);
                        ui.add_space(10.0);
                        match app.settings_tab {
                            SettingsTab::Capture => {
                                folder(app, ui);
                                ui.add_space(8.0);
                                companion_logger(app, ui, now);
                            }
                            SettingsTab::Replays => {
                                local_replays(app, ui, now);
                            }
                            SettingsTab::Rules => {
                                coaching_rules(app, ui);
                            }
                            SettingsTab::Data => {
                                data(app, ui);
                            }
                        }
                        ui.add_space(20.0);
                    },
                );
            });
        });
}

fn settings_subtabs(app: &mut App, ui: &mut Ui) {
    let muted_count = app.muted_rules.len();
    let rules_label = if muted_count > 0 {
        format!(
            "Coaching Rules ({} · {muted_count} muted)",
            engine::COACH_RULES.len()
        )
    } else {
        format!("Coaching Rules ({})", engine::COACH_RULES.len())
    };
    let tabs = [
        (SettingsTab::Capture, "Capture & Folders".to_string()),
        (SettingsTab::Replays, "Local Replays".to_string()),
        (SettingsTab::Rules, rules_label),
        (SettingsTab::Data, "Saved Data".to_string()),
    ];
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        for (tab, label) in tabs {
            if chip(ui, &label, app.settings_tab == tab) {
                app.settings_tab = tab;
            }
        }
    });
}

fn path_box(ui: &mut Ui, path: &str) {
    Frame::new()
        .fill(WELL)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            wrapped(ui, path, mono(13.0), INK2);
        });
}

fn folder(app: &mut App, ui: &mut Ui) {
    card(ui, |ui| {
        heading(ui, "World of Warcraft logs");
        let path = app
            .logs
            .as_ref()
            .map_or("Not found".into(), |p| p.display().to_string());
        path_box(ui, &path);
        ui.add_space(2.0);
        let ok = app.folder != Folder::Missing;
        let text = if ok {
            format!("Watching this folder. {} log files.", app.log_files)
        } else {
            "No folder to watch. Choose your World of Warcraft folder.".into()
        };
        state(ui, Some(ok), &text);
        if chip(ui, "Choose folder…", false) {
            app.choose_folder();
        }
    });
}

fn status_pill(ui: &mut Ui, status: &AddonStatus) {
    let (label, dot, fg, bg, border, hover) = match status {
        AddonStatus::Installed { version } => (
            "Installed",
            WIN,
            WIN,
            WIN_BG,
            WIN_BORDER,
            Some(format!("NemPvPLogger v{version}")),
        ),
        AddonStatus::UpdateAvailable { installed, bundled } => (
            "Update available",
            ORANGE,
            ORANGE,
            ORANGE_BG,
            ORANGE,
            Some(format!("Installed v{installed}, bundled v{bundled}")),
        ),
        AddonStatus::NotInstalled => ("Not installed", GOLD, INK, NEUTRAL_BG, BORDER_HI, None),
        AddonStatus::Skipped => ("Skipped", MUTED, INK2, NEUTRAL_BG, BORDER, None),
    };
    let g = ui.painter().layout_no_wrap(label.into(), semi(12.0), fg);
    let pill_w = 10.0 + 7.0 + 6.0 + g.size().x + 10.0;
    let pill_h = (g.size().y + 8.0).max(22.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(pill_w, pill_h), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 11.0, bg);
    p.rect_stroke(rect, 11.0, Stroke::new(1.0, border), StrokeKind::Inside);
    p.circle_filled(pos2(rect.left() + 13.5, rect.center().y), 3.5, dot);
    p.galley(
        pos2(rect.left() + 23.0, rect.center().y - g.size().y / 2.0),
        g,
        fg,
    );
    if let Some(tip) = hover {
        resp.on_hover_text(tip);
    }
}

fn divider(ui: &mut Ui) {
    ui.add_space(6.0);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter()
        .hline(r.x_range(), r.center().y, Stroke::new(1.0, ROW_LINE));
    ui.add_space(6.0);
}

fn mode_tile(ui: &mut Ui, label: &str, sublabel: Option<&str>, on: &mut bool, width: f32) -> bool {
    let h = if sublabel.is_some() { 42.0 } else { 34.0 };
    let (rect, resp) = ui.allocate_exact_size(vec2(width, h), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let p = ui.painter();
    let (fill, border, fg) = if *on {
        (
            SURFACE2,
            if resp.hovered() { ORANGE } else { BORDER_HI },
            INK,
        )
    } else {
        (WELL, if resp.hovered() { BORDER_HI } else { BORDER }, MUTED)
    };
    p.rect_filled(rect, 5.0, fill);
    p.rect_stroke(rect, 5.0, Stroke::new(1.0, border), StrokeKind::Inside);

    // Compact switch/check indicator on the left.
    let box_rect =
        egui::Rect::from_center_size(pos2(rect.left() + 18.0, rect.center().y), vec2(14.0, 14.0));
    if *on {
        p.rect_filled(box_rect, 3.0, ORANGE);
        p.line_segment(
            [
                pos2(box_rect.left() + 3.0, box_rect.center().y),
                pos2(box_rect.center().x - 1.0, box_rect.bottom() - 3.5),
            ],
            Stroke::new(2.0, BG),
        );
        p.line_segment(
            [
                pos2(box_rect.center().x - 1.0, box_rect.bottom() - 3.5),
                pos2(box_rect.right() - 2.5, box_rect.top() + 3.5),
            ],
            Stroke::new(2.0, BG),
        );
    } else {
        p.rect_filled(box_rect, 3.0, BG);
        p.rect_stroke(
            box_rect,
            3.0,
            Stroke::new(1.0, BORDER_HI),
            StrokeKind::Inside,
        );
    }

    if let Some(sub) = sublabel {
        p.text(
            pos2(rect.left() + 34.0, rect.center().y - 7.0),
            Align2::LEFT_CENTER,
            label,
            semi(13.0),
            fg,
        );
        p.text(
            pos2(rect.left() + 34.0, rect.center().y + 8.5),
            Align2::LEFT_CENTER,
            sub,
            body(11.0),
            MUTED,
        );
    } else {
        p.text(
            pos2(rect.left() + 34.0, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            semi(13.0),
            fg,
        );
    }

    if resp.clicked() {
        *on = !*on;
        true
    } else {
        false
    }
}

fn rule_tile(
    ui: &mut Ui,
    label: &str,
    summary: &str,
    slug: &str,
    live_verified: bool,
    enabled: bool,
    width: f32,
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 32.0), Sense::click());
    let hover = if live_verified {
        format!("{summary} ({slug})")
    } else {
        format!(
            "{summary} ({slug})\nValidation: synthetic-only (awaiting live 12.1.7 owner-POV positive detection)."
        )
    };
    let resp = resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(hover);
    let p = ui.painter();
    let (fill, border, fg) = if enabled {
        (
            SURFACE2,
            if resp.hovered() { ORANGE } else { BORDER_HI },
            INK,
        )
    } else {
        (WELL, if resp.hovered() { BORDER_HI } else { BORDER }, MUTED)
    };
    p.rect_filled(rect, 5.0, fill);
    p.rect_stroke(rect, 5.0, Stroke::new(1.0, border), StrokeKind::Inside);

    let box_rect =
        egui::Rect::from_center_size(pos2(rect.left() + 16.0, rect.center().y), vec2(13.0, 13.0));
    if enabled {
        p.rect_filled(box_rect, 3.0, ORANGE);
        p.line_segment(
            [
                pos2(box_rect.left() + 2.5, box_rect.center().y),
                pos2(box_rect.center().x - 1.0, box_rect.bottom() - 3.0),
            ],
            Stroke::new(1.8, BG),
        );
        p.line_segment(
            [
                pos2(box_rect.center().x - 1.0, box_rect.bottom() - 3.0),
                pos2(box_rect.right() - 2.0, box_rect.top() + 3.0),
            ],
            Stroke::new(1.8, BG),
        );
    } else {
        p.rect_filled(box_rect, 3.0, BG);
        p.rect_stroke(
            box_rect,
            3.0,
            Stroke::new(1.0, BORDER_HI),
            StrokeKind::Inside,
        );
    }

    let mut label_right = rect.right() - 8.0;
    if !live_verified {
        let tag_g = p.layout_no_wrap("SYNTHETIC".into(), mono(9.5), MUTED);
        let tag_w = tag_g.size().x + 10.0;
        let tag_h = (tag_g.size().y + 4.0).max(16.0);
        let tag_rect = egui::Rect::from_min_size(
            pos2(rect.right() - 8.0 - tag_w, rect.center().y - tag_h / 2.0),
            vec2(tag_w, tag_h),
        );
        p.rect_filled(tag_rect, 3.0, WELL);
        p.rect_stroke(tag_rect, 3.0, Stroke::new(1.0, BORDER), StrokeKind::Inside);
        p.galley(
            pos2(
                tag_rect.center().x - tag_g.size().x / 2.0,
                tag_rect.center().y - tag_g.size().y / 2.0,
            ),
            tag_g,
            MUTED,
        );
        label_right = tag_rect.left() - 6.0;
    }

    text_fit(
        p,
        pos2(rect.left() + 30.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        semi(12.5),
        fg,
        (label_right - (rect.left() + 30.0)).max(20.0),
    );
    resp.clicked()
}

fn primary_button(ui: &mut Ui, text: &str, accented: bool) -> bool {
    let (fill, fg, stroke) = if accented {
        (ORANGE, BG, Stroke::NONE)
    } else {
        (SURFACE2, INK, Stroke::new(1.0, BORDER_HI))
    };
    let b = egui::Button::new(RichText::new(text).font(semi(13.5)).color(fg))
        .fill(fill)
        .stroke(stroke)
        .corner_radius(CornerRadius::same(5));
    ui.add(b)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

fn ghost_button(ui: &mut Ui, text: &str, color: Color32) -> bool {
    let b = egui::Button::new(RichText::new(text).font(body(12.5)).color(color)).frame(false);
    ui.add(b)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

fn companion_logger(app: &mut App, ui: &mut Ui, now: f64) {
    let last_info = app
        .report
        .matches
        .last()
        .and_then(|m| m.rounds.last())
        .map(|r| (r.own.id != 0, r.date.clone()));
    let status = app.logger.status.clone();
    card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Companion PvP Logger (NemPvPLogger)")
                    .font(display(16.0))
                    .color(INK),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                status_pill(ui, &status);
            });
        });
        ui.add_space(6.0);

        let path_text = app.logger.addons_dir.as_ref().map_or_else(
            || "WoW AddOns folder not found".into(),
            |p| p.display().to_string(),
        );
        path_box(ui, &path_text);
        ui.add_space(4.0);

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            match &status {
                AddonStatus::NotInstalled | AddonStatus::Skipped => {
                    if primary_button(ui, "Install NemPvPLogger", true) {
                        app.install_or_update_logger(now);
                    }
                }
                AddonStatus::UpdateAvailable { .. } => {
                    if primary_button(ui, "Update NemPvPLogger", true) {
                        app.install_or_update_logger(now);
                    }
                }
                AddonStatus::Installed { .. } => {
                    if primary_button(ui, "Reinstall", false) {
                        app.install_or_update_logger(now);
                    }
                }
            }
            if chip(ui, "Browse WoW folder…", false) {
                app.choose_addons_folder();
            }
            match &status {
                AddonStatus::NotInstalled => {
                    if ghost_button(ui, "Skip, I already log PvP", MUTED) {
                        app.skip_logger();
                    }
                }
                AddonStatus::Installed { .. } | AddonStatus::UpdateAvailable { .. } => {
                    if ghost_button(ui, "Remove", MUTED) {
                        app.remove_logger();
                    }
                }
                AddonStatus::Skipped => {}
            }
        });

        if app.logger.just_installed && matches!(app.logger.status, AddonStatus::Installed { .. }) {
            ui.label(
                RichText::new("Installed. Type /reload if WoW is already open.")
                    .font(body(12.5))
                    .color(WIN),
            );
        }
        if let Some(err) = &app.logger.error {
            wrapped(ui, err, body(12.5), LOSS_TXT);
        }

        divider(ui);

        let is_installed = app.logger.is_installed();
        let section_label = if is_installed {
            "Modes to log & import"
        } else {
            "Desktop import filters"
        };
        ui.label(RichText::new(section_label).font(semi(12.5)).color(INK2));
        ui.add_space(2.0);

        let mut modes = app.logger.log_modes;
        let mut changed = false;
        let col_w = ((ui.available_width() - 10.0) / 2.0).max(160.0);
        const BG_SUB: &str = "Auto-log only (no coaching)";
        egui::Grid::new("pvp_mode_toggles")
            .num_columns(2)
            .spacing(vec2(10.0, 6.0))
            .show(ui, |ui| {
                changed |= mode_tile(ui, "2v2 Arena", None, &mut modes.arena_2v2, col_w);
                changed |= mode_tile(
                    ui,
                    "Rated Battlegrounds",
                    Some(BG_SUB),
                    &mut modes.rated_bg,
                    col_w,
                );
                ui.end_row();
                changed |= mode_tile(ui, "3v3 Arena", None, &mut modes.arena_3v3, col_w);
                changed |= mode_tile(
                    ui,
                    "Battleground Blitz",
                    Some(BG_SUB),
                    &mut modes.bg_blitz,
                    col_w,
                );
                ui.end_row();
                changed |= mode_tile(ui, "Solo Shuffle", None, &mut modes.solo_shuffle, col_w);
                changed |= mode_tile(
                    ui,
                    "Unrated Battlegrounds",
                    Some(BG_SUB),
                    &mut modes.unrated_bg,
                    col_w,
                );
                ui.end_row();
            });
        if changed {
            app.set_log_modes(modes);
        }

        ui.add_space(4.0);
        wrapped(
            ui,
            "No slash commands needed. Arena and Solo Shuffle run full coaching; Battleground toggles are auto-log only (no coaching). Toggles filter app imports right away, and WoW applies disk-logging changes on next launch or /reload (Advanced Combat Logging turns on automatically).",
            body(12.5),
            MUTED,
        );

        divider(ui);

        let log_state_text = if is_installed {
            "Combat logging: managed automatically by NemPvPLogger."
        } else if last_info.is_some() {
            "Combat logging: logs detected from another logger (or install NemPvPLogger above)."
        } else {
            "Combat logging: no logs detected yet. Install NemPvPLogger above or enable a combat logger."
        };
        let acl_state_text = match (
            is_installed,
            last_info.as_ref().map(|(has_acl, _)| *has_acl),
        ) {
            (true, _) => {
                "Advanced Combat Logging: turned on automatically by NemPvPLogger. Needed for spec, health, and cooldowns."
            }
            (false, Some(true)) => {
                "Advanced Combat Logging: detected in your latest logged round. Needed for spec, health, and cooldowns."
            }
            (false, Some(false)) => {
                "Advanced Combat Logging: missing in your latest round. Install NemPvPLogger above or enable it in WoW Options -> Network."
            }
            (false, None) => {
                "Advanced Combat Logging: install NemPvPLogger above or enable it in WoW Options -> Network."
            }
        };
        state(ui, last_info.as_ref().map(|_| true), log_state_text);
        state(
            ui,
            last_info.as_ref().map(|(has_acl, _)| *has_acl),
            acl_state_text,
        );
        if let Some((_, date)) = &last_info {
            let (day, _, time) = date_parts(date);
            ui.label(
                RichText::new(format!(
                    "Green means the newest logged round, {day} {time}, had it."
                ))
                .font(body(12.5))
                .color(MUTED),
            );
        }
    });
}

fn coaching_rules(app: &mut App, ui: &mut Ui) {
    let muted_count = engine::COACH_RULES
        .iter()
        .filter(|r| app.muted_rules.iter().any(|s| s == r.slug))
        .count();
    let mut toggled: Option<&'static str> = None;
    let mut reset_clicked = false;
    card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Coaching rules")
                    .font(display(16.0))
                    .color(INK),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if muted_count > 0 && chip(ui, "Reset all", false) {
                    reset_clicked = true;
                }
                let count_color = if muted_count > 0 { ORANGE_HI } else { MUTED };
                ui.label(
                    RichText::new(format!("{muted_count} muted"))
                        .font(monob(12.0))
                        .color(count_color),
                );
            });
        });
        ui.add_space(2.0);
        wrapped(
            ui,
            "Turn off rules you do not want flagged across Matches, Review, Cooldowns, and Trends.",
            body(12.5),
            MUTED,
        );
        let col_w = ((ui.available_width() - 10.0) / 2.0).max(160.0);
        for group in engine::RuleGroup::ALL {
            ui.add_space(6.0);
            ui.label(
                RichText::new(group.label().to_uppercase())
                    .font(semi(11.5))
                    .color(INK2),
            );
            ui.add_space(2.0);
            let group_rules: Vec<&engine::RuleDescriptor> = engine::COACH_RULES
                .iter()
                .filter(|r| r.group == group)
                .collect();
            egui::Grid::new(("coaching_rules_group", group))
                .num_columns(2)
                .spacing(vec2(10.0, 5.0))
                .show(ui, |ui| {
                    for (idx, rule) in group_rules.iter().enumerate() {
                        let enabled = !app.muted_rules.iter().any(|s| s == rule.slug);
                        if rule_tile(
                            ui,
                            rule.label,
                            rule.summary,
                            rule.slug,
                            rule.live_verified,
                            enabled,
                            col_w,
                        ) {
                            toggled = Some(rule.slug);
                        }
                        if idx % 2 == 1 {
                            ui.end_row();
                        }
                    }
                    if group_rules.len() % 2 == 1 {
                        ui.end_row();
                    }
                });
        }
    });
    if reset_clicked {
        app.reset_muted_rules();
    } else if let Some(slug) = toggled {
        app.toggle_muted_rule(slug);
    }
}

fn replay_backend_pill(
    ui: &mut Ui,
    resolved: Option<&Result<replay_bridge::ResolvedBackend, replay_bridge::ReplayLaunchError>>,
) {
    let (label, dot, fg, bg, border) = match resolved {
        Some(Ok(b)) => (b.status_label(), WIN, WIN, WIN_BG, WIN_BORDER),
        Some(Err(_)) => ("Player unavailable", GOLD, GOLD, NEUTRAL_BG, BORDER_HI),
        None => ("Checking player…", MUTED, INK2, NEUTRAL_BG, BORDER),
    };
    let g = ui.painter().layout_no_wrap(label.into(), semi(12.0), fg);
    let pill_w = 10.0 + 7.0 + 6.0 + g.size().x + 10.0;
    let pill_h = (g.size().y + 8.0).max(22.0);
    let (rect, _) = ui.allocate_exact_size(vec2(pill_w, pill_h), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 11.0, bg);
    p.rect_stroke(rect, 11.0, Stroke::new(1.0, border), StrokeKind::Inside);
    p.circle_filled(pos2(rect.left() + 13.5, rect.center().y), 3.5, dot);
    p.galley(
        pos2(rect.left() + 23.0, rect.center().y - g.size().y / 2.0),
        g,
        fg,
    );
}

fn format_offset_secs(ms: i32) -> String {
    let secs = f64::from(ms) / 1_000.0;
    if ms > 0 {
        format!("+{secs:.1} s")
    } else if ms < 0 {
        format!("{secs:.1} s")
    } else {
        "0.0 s".to_string()
    }
}

fn local_replays(app: &mut App, ui: &mut Ui, now: f64) {
    let resolved = app.replays.cached_backend().cloned();
    let diag = app.replays.diagnostics().clone();
    let scan_err = app.replays.last_error().map(ToOwned::to_owned);

    let mut browse_clicked = false;
    let mut autodetect_clicked = false;
    let mut clear_clicked = false;
    let mut rescan_clicked = false;
    let mut next_player = app.replay_player;
    let mut next_lead_in = app.replay_lead_in_secs;
    let mut next_default_offset = app.replay_default_offset_ms;
    let mut next_follow = app.replay_follow_video;
    let mut next_loop = app.replay_loop_mistake;
    let mut next_speed = app.replay_speed;
    let mut custom_exe_buf = app.replay_custom_exe_draft.clone();
    let mut custom_args_buf = app.replay_custom_args.clone();
    let mut custom_exe_changed = false;
    let mut custom_exe_lost_focus = false;
    let mut custom_args_changed = false;

    card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Local Replays (WarcraftRecorder)")
                    .font(display(16.0))
                    .color(INK),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                replay_backend_pill(ui, resolved.as_ref());
            });
        });
        ui.add_space(2.0);
        wrapped(
            ui,
            "100% local. Reads WarcraftRecorder .mp4 + .json files read-only. Never uploads, edits, or deletes recordings.",
            body(12.5),
            INK2,
        );
        ui.add_space(4.0);

        let path_display = match &app.replays_dir {
            Some(p) if app.replays_dir_cli_override => {
                format!("{} (CLI --replays override)", p.display())
            }
            Some(p) => p.display().to_string(),
            None => "Not configured".into(),
        };
        path_box(ui, &path_display);
        ui.add_space(4.0);

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if chip(ui, "Browse…", false) {
                browse_clicked = true;
            }
            if chip(ui, "Auto-detect", false) {
                autodetect_clicked = true;
            }
            if app.replays_dir.is_some() && chip(ui, "Clear", false) {
                clear_clicked = true;
            }
            if app.replays_dir.is_some() && chip(ui, "Rescan", false) {
                rescan_clicked = true;
            }
        });

        if let Some(err) = &scan_err {
            state(ui, Some(false), &format!("Replay scan error: {err}"));
        } else if app.replays_dir.is_some() || diag.indexed > 0 {
            let diag_line = format!(
                "{} indexed · {} matched · {} skipped",
                diag.indexed,
                diag.matched,
                diag.total_skipped()
            );
            let tip = format!(
                "Missing .mp4: {} · Non-PvP/clips: {} · Deleted: {} · Missing start: {} · Invalid: {}",
                diag.skipped_missing_mp4,
                diag.skipped_non_pvp_or_clip,
                diag.skipped_deleted,
                diag.skipped_missing_start,
                diag.skipped_invalid
            );
            ui.horizontal_wrapped(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(10.0, 16.0), Sense::hover());
                ui.painter().circle_filled(
                    r.center(),
                    4.0,
                    if diag.indexed > 0 { WIN } else { GOLD },
                );
                ui.label(RichText::new(diag_line).font(body(13.5)).color(INK))
                    .on_hover_text(tip);
            });
        } else {
            state(
                ui,
                None,
                "No replay folder configured. Click Auto-detect or Browse… to link local recordings.",
            );
        }

        divider(ui);

        ui.label(
            RichText::new("External video player")
                .font(semi(12.5))
                .color(INK2),
        );
        ui.add_space(2.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for kind in ReplayPlayerKind::ALL {
                if chip(ui, kind.label(), next_player == kind) {
                    next_player = kind;
                }
            }
        });
        match resolved.as_ref() {
            Some(Ok(backend)) => {
                let detail = match backend {
                    replay_bridge::ResolvedBackend::Mpv(p)
                    | replay_bridge::ResolvedBackend::Ffplay(p)
                    | replay_bridge::ResolvedBackend::Vlc(p)
                    | replay_bridge::ResolvedBackend::Custom(p) => {
                        format!("{} — {}", backend.status_label(), p.display())
                    }
                    replay_bridge::ResolvedBackend::OsDefault => {
                        "Active: OS Default (opens video and copies target timestamp)".into()
                    }
                };
                wrapped(ui, &detail, mono(11.5), MUTED);
            }
            Some(Err(err)) => {
                wrapped(ui, &err.to_string(), body(12.5), LOSS_TXT);
            }
            None => {
                wrapped(ui, "Checking installed video players…", body(12.0), MUTED);
            }
        }

        if next_player == ReplayPlayerKind::Custom {
            ui.add_space(4.0);
            ui.label(
                RichText::new("Custom player executable (.exe)")
                    .font(semi(12.0))
                    .color(INK2),
            );
            let exe_resp = ui.add(
                egui::TextEdit::singleline(&mut custom_exe_buf)
                    .id_salt("custom_replay_exe")
                    .desired_width(ui.available_width())
                    .hint_text(r"C:\Program Files\mpv\mpv.exe")
                    .font(mono(12.5)),
            );
            if exe_resp.changed() {
                custom_exe_changed = true;
            }
            if exe_resp.lost_focus() {
                custom_exe_lost_focus = true;
            }
            ui.add_space(2.0);
            ui.label(
                RichText::new("Custom player arguments")
                    .font(semi(12.0))
                    .color(INK2),
            );
            let args_resp = ui.add(
                egui::TextEdit::singleline(&mut custom_args_buf)
                    .desired_width(ui.available_width())
                    .hint_text(paths::DEFAULT_REPLAY_CUSTOM_ARGS)
                    .font(mono(12.5)),
            );
            if args_resp.changed() {
                custom_args_changed = true;
            }
            wrapped(
                ui,
                "Placeholders: {file}, {seconds}, {seconds_int}, {ms}, {hms} — executed directly as argv with zero shell expansion.",
                body(11.5),
                MUTED,
            );
            if let Err(err) = replay_bridge::tokenize_custom_args(&custom_args_buf) {
                wrapped(ui, &err.to_string(), body(12.0), LOSS_TXT);
            }
        }

        divider(ui);

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.label(RichText::new("Mistake lead-in").font(semi(13.0)).color(INK));
            if chip(ui, "−1 s", false) {
                next_lead_in = next_lead_in.saturating_sub(1);
            }
            ui.label(
                RichText::new(format!("{next_lead_in} s"))
                    .font(monob(13.0))
                    .color(INK),
            );
            if chip(ui, "+1 s", false) {
                next_lead_in = paths::clamp_replay_lead_in(next_lead_in.saturating_add(1));
            }
            ui.label(
                RichText::new("(Deaths always use ≥ 5 s)")
                    .font(body(11.5))
                    .color(MUTED),
            );
            ui.add_space(12.0);
            ui.label(
                RichText::new("Default sync offset")
                    .font(semi(13.0))
                    .color(INK),
            );
            if chip(ui, "−0.5 s", false) {
                next_default_offset =
                    paths::clamp_replay_offset_ms(next_default_offset.saturating_sub(500));
            }
            ui.label(
                RichText::new(format_offset_secs(next_default_offset))
                    .font(monob(13.0))
                    .color(INK),
            );
            if chip(ui, "+0.5 s", false) {
                next_default_offset =
                    paths::clamp_replay_offset_ms(next_default_offset.saturating_add(500));
            }
        });

        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.label(
                RichText::new("Default playback speed (mpv)")
                    .font(semi(13.0))
                    .color(INK),
            );
            for sp in ReplaySpeed::ALL {
                if chip(ui, sp.label(), next_speed == sp) {
                    next_speed = sp;
                }
            }
        });

        ui.add_space(6.0);
        let tile_w = ui.available_width().min(520.0);
        mode_tile(
            ui,
            "Loop mistake window by default (mpv)",
            Some(
                "Automatically loop the mistake window when launching Watch Mistake (toggle anytime with L)",
            ),
            &mut next_loop,
            tile_w,
        );
        ui.add_space(4.0);
        mode_tile(
            ui,
            "Follow video playhead on timeline",
            Some("When mpv live sync is connected, switch rounds as playback progresses"),
            &mut next_follow,
            tile_w,
        );
    });

    if browse_clicked {
        app.choose_replays_folder();
    } else if autodetect_clicked {
        app.auto_detect_replays_folder(now);
    } else if clear_clicked {
        app.clear_replays_folder();
    } else if rescan_clicked {
        app.rescan_replays();
    }
    if next_player != app.replay_player {
        app.set_replay_player(next_player);
    }
    if custom_exe_changed {
        app.set_replay_custom_exe_draft(custom_exe_buf);
    }
    if custom_exe_lost_focus {
        app.commit_replay_custom_exe();
    }
    if custom_args_changed {
        app.set_replay_custom_args(custom_args_buf);
    }
    if next_lead_in != app.replay_lead_in_secs {
        app.set_replay_lead_in(next_lead_in);
    }
    if next_default_offset != app.replay_default_offset_ms {
        app.set_replay_default_offset_ms(next_default_offset);
    }
    if next_loop != app.replay_loop_mistake {
        app.toggle_replay_loop(now);
    }
    if next_speed != app.replay_speed {
        app.set_replay_speed(next_speed, now);
    }
    if next_follow != app.replay_follow_video {
        app.set_replay_follow_video(next_follow);
    }
}

fn data(app: &mut App, ui: &mut Ui) {
    let notes = app.notes();
    card(ui, |ui| {
        heading(ui, "Saved data");
        path_box(ui, &app.data.display().to_string());
        ui.add_space(2.0);
        ui.label(
            RichText::new(
                "Your combat logs stay local and are never uploaded. Only release-version checks contact GitHub.",
            )
            .font(body(13.5))
            .color(INK2),
        );
        let busy = app.updater.is_busy();
        let mut check_clicked = false;
        let mut open_drawer = false;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if chip(ui, "Open data folder", false) {
                crate::paths::open_folder(&app.data);
            }
            let btn = egui::Button::new(
                RichText::new(updater::BTN_CHECK_FOR_UPDATES)
                    .font(semi(13.0))
                    .color(if busy { MUTED } else { INK2 }),
            )
            .fill(SURFACE)
            .stroke(Stroke::new(1.0, BORDER))
            .corner_radius(5);
            let resp = ui.add_enabled(!busy, btn);
            let resp = if busy {
                resp
            } else {
                resp.on_hover_cursor(egui::CursorIcon::PointingHand)
            };
            if resp.clicked() {
                check_clicked = true;
            }
            match &app.updater.status {
                UpdateStatus::Checking { .. } => {
                    ui.label(
                        RichText::new(updater::STATUS_CHECKING)
                            .font(body(13.0))
                            .color(INK2),
                    );
                }
                UpdateStatus::UpToDate => {
                    let (r, _) = ui.allocate_exact_size(vec2(8.0, 14.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 3.5, WIN);
                    ui.label(
                        RichText::new(updater::label_up_to_date(updater::CURRENT_VERSION))
                            .font(body(13.0))
                            .color(WIN),
                    );
                }
                UpdateStatus::Available(info) => {
                    let link = egui::Button::new(
                        RichText::new(updater::label_version_available(&info.version))
                            .font(semi(13.0))
                            .color(ORANGE_HI),
                    )
                    .frame(false);
                    if ui
                        .add(link)
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        open_drawer = true;
                    }
                }
                UpdateStatus::Downloading { info, progress } => {
                    ui.label(
                        RichText::new(format!(
                            "Downloading v{} ({})…",
                            info.version,
                            progress.format_label()
                        ))
                        .font(body(13.0))
                        .color(INK2),
                    );
                }
                UpdateStatus::Verifying { .. } => {
                    ui.label(
                        RichText::new(updater::STATUS_VERIFYING)
                            .font(body(13.0))
                            .color(INK2),
                    );
                }
                UpdateStatus::ReadyToInstall { info, .. } => {
                    let link = egui::Button::new(
                        RichText::new(format!("Ready to install v{}", info.version))
                            .font(semi(13.0))
                            .color(ORANGE_HI),
                    )
                    .frame(false);
                    if ui
                        .add(link)
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        open_drawer = true;
                    }
                }
                UpdateStatus::Installing { .. } => {
                    ui.label(
                        RichText::new(updater::STATUS_INSTALLING)
                            .font(body(13.0))
                            .color(ORANGE_HI),
                    );
                }
                UpdateStatus::Idle | UpdateStatus::Error { .. } => {
                    ui.label(
                        RichText::new(format!("v{}", updater::CURRENT_VERSION))
                            .font(mono(12.5))
                            .color(MUTED),
                    );
                }
            }
        });
        if check_clicked {
            app.updater.start_check(true);
        } else if open_drawer {
            app.updater.snoozed_version = None;
            app.updater.drawer_open = true;
        }
        egui::CollapsingHeader::new(format!("Notes from the logs ({})", notes.len()))
            .id_salt("notes")
            .show(ui, |ui| {
                for n in &notes {
                    wrapped(ui, n, body(13.5), INK2);
                }
            });
        egui::CollapsingHeader::new("Reset saved results")
            .id_salt("reset")
            .show(ui, |ui| {
                wrapped(
                    ui,
                    "Deletes the saved results and reads the logs again. Matches whose log files you have deleted do not come back.",
                    body(13.5),
                    GOLD,
                );
                if !app.confirm_reset {
                    app.confirm_reset = chip(ui, "Reset saved results…", false);
                } else {
                    ui.horizontal(|ui| {
                        if chip(ui, "Yes, delete and read again", true) {
                            app.confirm_reset = false;
                            app.reset_database();
                        }
                        if chip(ui, "Cancel", false) {
                            app.confirm_reset = false;
                        }
                    });
                }
            });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        app::{App, Folder, Page},
        logger_addon::AddonStatus,
        updater::{ReleaseInfo, UpdateStatus},
    };
    use engine::{Match, Outcome, Round, Spec};

    fn render_settings(app: &mut App, ctx: &egui::Context, size: egui::Vec2, now: f64) -> String {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(Default::default(), size)),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            egui::CentralPanel::default()
                .frame(Frame::new().fill(BG))
                .show(ui, |ui| show(app, ui, now));
        });
        out.textures_delta.clear();
        fn walk(shape: &egui::Shape, buf: &mut String) {
            match shape {
                egui::Shape::Text(t) => {
                    buf.push_str(t.galley.text());
                    buf.push('\n');
                }
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, buf)),
                _ => {}
            }
        }
        let mut text = String::new();
        out.shapes.iter().for_each(|s| walk(&s.shape, &mut text));
        text
    }

    fn make_test_app(slug: &str) -> (App, egui::Context, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("mc-settings-{slug}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let args = crate::Args {
            no_detect: true,
            ..Default::default()
        };
        let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());
        app.page = Page::Settings;
        (app, ctx, dir)
    }

    #[test]
    fn settings_view_empty_and_missing_folder_state() {
        let (mut app, ctx, dir) = make_test_app("empty");
        app.logs = None;
        app.folder = Folder::Missing;
        app.logger.status = AddonStatus::NotInstalled;
        app.logger.addons_dir = None;
        app.updater.status = UpdateStatus::Idle;

        let size = egui::vec2(1180.0, 720.0);
        app.settings_tab = SettingsTab::Capture;
        render_settings(&mut app, &ctx, size, 0.0);
        let txt = render_settings(&mut app, &ctx, size, 0.1);
        for expected in [
            "Capture & Folders",
            "Local Replays",
            "Saved Data",
            "World of Warcraft logs",
            "Not found",
            "No folder to watch. Choose your World of Warcraft folder.",
            "Companion PvP Logger (NemPvPLogger)",
            "Not installed",
            "WoW AddOns folder not found",
            "Install NemPvPLogger",
            "Skip, I already log PvP",
            "Desktop import filters",
            "Combat logging: no logs detected yet.",
        ] {
            assert!(txt.contains(expected), "missing {expected:?} in:\n{txt}");
        }
        app.settings_tab = SettingsTab::Data;
        let txt_data = render_settings(&mut app, &ctx, size, 0.2);
        assert!(txt_data.contains("Saved data"), "{txt_data}");
        assert!(txt_data.contains("Check for updates"), "{txt_data}");
        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn settings_view_populated_addon_statuses_acl_and_error_states() {
        let (mut app, ctx, dir) = make_test_app("populated");
        app.logs = Some(dir.join("Logs"));
        app.folder = Folder::Ok;
        app.log_files = 4;
        app.logger.addons_dir = Some(dir.join("Interface/AddOns"));
        app.logger.status = AddonStatus::Installed {
            version: "1.0.0".into(),
        };
        app.logger.just_installed = true;
        app.logger.error = Some("AddOns directory is read-only.".into());
        app.confirm_reset = true;

        let spec = Spec {
            id: 254,
            class: "Hunter".into(),
            name: "Marksmanship".into(),
        };
        app.report.matches = vec![
            Match {
                id: "m1".into(),
                date: "12/20/2026 14:30:00.000-8".into(),
                bracket: "3v3".into(),
                map: "Nagrand Arena".into(),
                own: spec.clone(),
                complete: true,
                result: Outcome::Win,
                rounds: vec![Round {
                    id: "r1".into(),
                    date: "12/20/2026 14:30:00.000-8".into(),
                    bracket: "3v3".into(),
                    map: "Nagrand Arena".into(),
                    own: spec,
                    complete: true,
                    result: Outcome::Win,
                    ..Default::default()
                }],
                ..Default::default()
            }
            .into(),
        ];

        let size = egui::vec2(1440.0, 900.0);
        // 1. Installed + just_installed + error + updater Available.
        app.updater.status = UpdateStatus::Available(ReleaseInfo {
            version: "1.2.0".into(),
            tag: "v1.2.0".into(),
            release_url: "https://github.com/Nemreaper/Nem-PvP-Coach/releases/tag/v1.2.0".into(),
            summary: "New release.".into(),
            assets: Vec::new(),
        });
        app.settings_tab = SettingsTab::Capture;
        render_settings(&mut app, &ctx, size, 1.0);
        let txt = render_settings(&mut app, &ctx, size, 1.1);
        for expected in [
            "Watching this folder. 4 log files.",
            "Installed",
            "Reinstall",
            "Remove",
            "Installed. Type /reload if WoW is already open.",
            "AddOns directory is read-only.",
            "Modes to log & import",
            "Combat logging: managed automatically by NemPvPLogger.",
            "Green means the newest logged round,",
        ] {
            assert!(txt.contains(expected), "missing {expected:?} in:\n{txt}");
        }
        app.settings_tab = SettingsTab::Data;
        let txt_data = render_settings(&mut app, &ctx, size, 1.15);
        assert!(
            txt_data.contains("Version v1.2.0 is available."),
            "{txt_data}"
        );

        // 2. UpdateAvailable + Checking status.
        app.logger.status = AddonStatus::UpdateAvailable {
            installed: "0.9.0".into(),
            bundled: "1.0.0".into(),
        };
        app.logger.just_installed = false;
        app.logger.error = None;
        app.updater.status = UpdateStatus::Checking { manual: true };
        app.settings_tab = SettingsTab::Capture;
        let txt = render_settings(&mut app, &ctx, size, 1.2);
        assert!(txt.contains("Update available"), "{txt}");
        assert!(txt.contains("Update NemPvPLogger"), "{txt}");
        app.settings_tab = SettingsTab::Data;
        let txt_chk = render_settings(&mut app, &ctx, size, 1.25);
        assert!(txt_chk.contains("Checking for updates…"), "{txt_chk}");

        // 3. Skipped + another logger detected with ACL vs missing ACL (`own.id == 0`).
        app.settings_tab = SettingsTab::Capture;
        app.logger.status = AddonStatus::Skipped;
        app.updater.status = UpdateStatus::Error {
            message: updater::ERR_OFFLINE_CHECK.into(),
            release_url: updater::RELEASES_PAGE_URL.into(),
            retry_info: None,
            can_retry: true,
        };
        let txt = render_settings(&mut app, &ctx, size, 1.3);
        assert!(txt.contains("Skipped"), "{txt}");
        assert!(
            txt.contains("detected in your latest logged round"),
            "{txt}"
        );

        let mut no_acl_match = (*app.report.matches[0]).clone();
        no_acl_match.rounds[0].own.id = 0;
        app.report.matches[0] = no_acl_match.into();
        let txt = render_settings(&mut app, &ctx, size, 1.4);
        assert!(
            txt.contains("missing in your latest round"),
            "missing ACL text expected: {txt}"
        );

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn t04_settings_coaching_rules_six_groups_bg_autolog_labels_and_mute_reset() {
        let dir = std::env::temp_dir().join(format!("mc-t04-settings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let logs_dir = dir.join("logs");
        std::fs::create_dir_all(&logs_dir).unwrap();
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let args = crate::Args {
            no_detect: true,
            logs: Some(logs_dir),
            ..Default::default()
        };
        let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());
        app.page = Page::Settings;

        let size = egui::vec2(1440.0, 2400.0);
        app.settings_tab = SettingsTab::Capture;
        render_settings(&mut app, &ctx, size, 0.0);
        let txt_cap = render_settings(&mut app, &ctx, size, 0.1);

        // BG toggles explicitly carry "Auto-log only (no coaching)" labels.
        assert!(txt_cap.contains("Rated Battlegrounds"));
        assert!(txt_cap.contains("Battleground Blitz"));
        assert!(txt_cap.contains("Unrated Battlegrounds"));
        assert!(txt_cap.contains("Auto-log only (no coaching)"));

        // Coaching rules sub-tab renders all 7 groups (incl. DISPEL) and all 29 rule labels.
        app.settings_tab = SettingsTab::Rules;
        let txt = render_settings(&mut app, &ctx, size, 0.15);
        assert_eq!(engine::RuleGroup::ALL.len(), 7);
        assert_eq!(engine::COACH_RULES.len(), 29);
        assert_eq!(
            engine::COACH_RULES
                .iter()
                .filter(|r| r.live_verified)
                .count(),
            17
        );
        assert_eq!(
            engine::COACH_RULES
                .iter()
                .filter(|r| !r.live_verified)
                .count(),
            12
        );
        assert!(txt.contains("Coaching rules"));
        assert!(txt.contains("0 muted"));
        assert!(txt.contains("DISPEL"), "missing DISPEL group header");
        assert!(
            txt.contains("Kick locked nobody out"),
            "P3: Settings must show renamed kick.miss label"
        );
        assert!(txt.contains("Slow decurse"), "P3: Slow decurse label");
        assert!(txt.contains("Slow Sanctuary"), "P3: Slow Sanctuary label");
        assert!(
            txt.contains("SYNTHETIC"),
            "C4: Settings must show muted SYNTHETIC badge on !live_verified tiles"
        );
        for group in engine::RuleGroup::ALL {
            assert!(
                txt.contains(&group.label().to_uppercase()),
                "missing group header {} in:\n{txt}",
                group.label()
            );
        }
        assert!(
            engine::COACH_RULES
                .iter()
                .any(|r| r.slug == "cd.unused" && r.group == engine::RuleGroup::Cooldowns)
        );
        assert!(
            engine::COACH_RULES
                .iter()
                .any(|r| r.slug == "cd.shelf" && r.group == engine::RuleGroup::Cooldowns)
        );
        for desc in engine::COACH_RULES {
            assert!(
                txt.contains(desc.label),
                "missing rule label {} ({}) in:\n{txt}",
                desc.label,
                desc.slug
            );
        }

        // Mute two rules, verify persistence, muted count, Reset all button, and reset round-trip.
        let gen0 = app.filter_gen;
        app.toggle_muted_rule("cd.unused");
        app.toggle_muted_rule("ctl.empty");
        assert!(app.filter_gen > gen0);
        let persisted = crate::paths::Settings::load(&dir).unwrap();
        assert_eq!(
            persisted.muted_rules,
            vec!["cd.unused".to_string(), "ctl.empty".to_string()]
        );
        let txt_muted = render_settings(&mut app, &ctx, size, 0.2);
        assert!(txt_muted.contains("2 muted"));
        assert!(txt_muted.contains("Reset all"));

        let gen1 = app.filter_gen;
        app.reset_muted_rules();
        assert!(app.filter_gen > gen1);
        assert!(app.muted_rules.is_empty());
        let persisted_after = crate::paths::Settings::load(&dir).unwrap();
        assert!(persisted_after.muted_rules.is_empty());

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn t04_settings_local_replays_card_states_and_custom_validation() {
        let (mut app, ctx, dir) = make_test_app("local-replays");
        app.settings_tab = SettingsTab::Replays;
        app.set_resolved_backend_for_test(Some(Ok(replay_bridge::ResolvedBackend::Ffplay(
            std::path::PathBuf::from(r"C:\WinGet\ffplay.exe"),
        ))));

        let size = egui::vec2(1180.0, 900.0);
        render_settings(&mut app, &ctx, size, 0.0);
        let txt_empty = render_settings(&mut app, &ctx, size, 0.1);
        for expected in [
            "Local Replays (WarcraftRecorder)",
            "100% local. Reads WarcraftRecorder .mp4 + .json files read-only. Never uploads, edits, or deletes recordings.",
            "Not configured",
            "Active: ffplay",
            "Mistake lead-in",
            "3 s",
            "Default sync offset",
            "0.0 s",
            "Default playback speed (mpv)",
            "Loop mistake window by default (mpv)",
            "Follow video playhead on timeline",
        ] {
            assert!(
                txt_empty.contains(expected),
                "missing {expected:?} in empty state:\n{txt_empty}"
            );
        }

        // Configured folder with 1 indexed + 1 skipped + 1 matched.
        let rdir = dir.join("replays");
        std::fs::create_dir_all(&rdir).unwrap();
        std::fs::write(rdir.join("m1.mp4"), b"mp4").unwrap();
        std::fs::write(
            rdir.join("m1.json"),
            r#"{"category":"3v3","zoneID":1505,"start":1797290000000,"duration":123.0}"#,
        )
        .unwrap();
        std::fs::write(rdir.join("orphan.json"), r#"{"category":"3v3"}"#).unwrap();

        app.report.matches = vec![
            Match {
                id: "m1".into(),
                date: "12/14/2026 15:13:20.450-8".into(),
                bracket: engine::Bracket::Arena3v3,
                map: "Nagrand Arena".into(),
                duration_ms: 120_000,
                complete: true,
                rounds: vec![Round {
                    id: "r1".into(),
                    date: "12/14/2026 15:13:20.450-8".into(),
                    bracket: engine::Bracket::Arena3v3,
                    map_id: 1505,
                    duration_ms: 120_000,
                    ..Default::default()
                }],
                ..Default::default()
            }
            .into(),
        ];
        app.caches.bump_report();
        app.set_replays_folder(Some(rdir.clone()));

        let start = std::time::Instant::now();
        while !app.replays.is_scan_idle() {
            app.poll(1.0);
            assert!(start.elapsed() < std::time::Duration::from_secs(5));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        app.poll(1.0);

        let txt_cfg = render_settings(&mut app, &ctx, size, 1.0);
        assert!(
            txt_cfg.contains("1 indexed · 1 matched · 1 skipped"),
            "expected diagnostic line in:\n{txt_cfg}"
        );

        // Custom player .bat rejection + missing-exe inline validation.
        app.set_resolved_backend_for_test(None);
        app.set_replay_player(ReplayPlayerKind::Custom);
        app.set_replay_custom_exe(Some(r"C:\bad\launch.bat".into()));
        let start_bat = std::time::Instant::now();
        while !app.replays.is_scan_idle() {
            app.poll(1.1);
            assert!(start_bat.elapsed() < std::time::Duration::from_secs(5));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        app.poll(1.1);
        let txt_bat = render_settings(&mut app, &ctx, size, 1.1);
        assert!(
            txt_bat.contains("cannot be a .bat or .cmd script"),
            "expected .bat rejection message in:\n{txt_bat}"
        );
        assert!(
            txt_bat.contains("{file}, {seconds}, {seconds_int}, {ms}, {hms}"),
            "expected placeholder hint in:\n{txt_bat}"
        );

        app.set_replay_custom_exe(Some(dir.join("missing_player.exe").display().to_string()));
        let start_missing = std::time::Instant::now();
        while !app.replays.is_scan_idle() {
            app.poll(1.2);
            assert!(start_missing.elapsed() < std::time::Duration::from_secs(5));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        app.poll(1.2);
        let txt_missing = render_settings(&mut app, &ctx, size, 1.2);
        assert!(
            txt_missing.contains("Custom player executable not found"),
            "expected missing exe validation in:\n{txt_missing}"
        );

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn f4_custom_player_path_preserves_spaces_across_frames_while_typing() {
        let (mut app, ctx, dir) = make_test_app("f4-spaces");
        app.settings_tab = SettingsTab::Replays;
        app.set_replay_player(ReplayPlayerKind::Custom);
        let size = egui::vec2(1180.0, 900.0);

        // Frame 1: user types "C:\Program " (trailing space before "Files\mpv.exe").
        app.set_replay_custom_exe_draft(r"C:\Program ".to_string());
        let _ = render_settings(&mut app, &ctx, size, 0.1);
        assert_eq!(
            app.replay_custom_exe_draft, r"C:\Program ",
            "F4: trailing space must NOT be stripped between frames while editing"
        );

        // Frame 2: user continues typing "Files\mpv.exe" across another frame.
        let continued = format!("{}{}", app.replay_custom_exe_draft, r"Files\mpv.exe");
        app.set_replay_custom_exe_draft(continued);
        let _ = render_settings(&mut app, &ctx, size, 0.2);
        assert_eq!(app.replay_custom_exe_draft, r"C:\Program Files\mpv.exe");

        // On focus loss: trims outer whitespace and persists exact path with inner space.
        app.set_replay_custom_exe_draft(r"  C:\Program Files\mpv.exe  ".to_string());
        app.commit_replay_custom_exe();
        assert_eq!(
            app.replay_custom_exe.as_deref(),
            Some(r"C:\Program Files\mpv.exe")
        );
        assert_eq!(app.replay_custom_exe_draft, r"C:\Program Files\mpv.exe");
        let persisted = crate::paths::Settings::load(&dir).unwrap();
        assert_eq!(
            persisted.replay_custom_exe.as_deref(),
            Some(r"C:\Program Files\mpv.exe")
        );

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn t06_cli_page_settings_tab_replays_selects_replays_on_frame_one() {
        let dir = std::env::temp_dir().join(format!("mc-t06-replays-f1-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let args = crate::Args {
            no_detect: true,
            page: Some("settings".into()),
            tab: Some("replays".into()),
            ..Default::default()
        };
        let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());
        assert_eq!(app.page, Page::Settings);
        assert_eq!(app.settings_tab, SettingsTab::Replays);
        let txt = render_settings(&mut app, &ctx, egui::vec2(1440.0, 900.0), 0.0);
        assert!(
            txt.contains("Local Replays (WarcraftRecorder)"),
            "frame 1 must render Local Replays directly without scrolling:\n{txt}"
        );
        assert!(
            !txt.contains("Kick locked nobody out"),
            "Coaching Rules must stay on its own sub-tab, not above Local Replays"
        );
        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
