//! Settings: where the logs are, companion PvP logger & mode filters, and saved data.
use crate::{
    app::{App, Folder},
    draw::*,
    logger_addon::AddonStatus,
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
            let w = (ui.available_width() - 48.0).min(820.0);
            ui.vertical_centered(|ui| {
                ui.allocate_ui_with_layout(
                    vec2(w, 0.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.spacing_mut().item_spacing.y = 6.0;
                        ui.add_space(20.0);
                        folder(app, ui);
                        ui.add_space(8.0);
                        companion_logger(app, ui, now);
                        ui.add_space(8.0);
                        data(app, ui);
                        ui.add_space(8.0);
                        coaching_rules(app, ui);
                        ui.add_space(20.0);
                    },
                );
            });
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
    enabled: bool,
    width: f32,
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 32.0), Sense::click());
    let resp = resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(format!("{summary} ({slug})"));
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

    text_fit(
        p,
        pos2(rect.left() + 30.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        semi(12.5),
        fg,
        (rect.width() - 38.0).max(20.0),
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
                        if rule_tile(ui, rule.label, rule.summary, rule.slug, enabled, col_w) {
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
        render_settings(&mut app, &ctx, size, 0.0);
        let txt = render_settings(&mut app, &ctx, size, 0.1);
        for expected in [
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
            "Saved data",
            "Check for updates",
        ] {
            assert!(txt.contains(expected), "missing {expected:?} in:\n{txt}");
        }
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
            "Version v1.2.0 is available.",
            "Green means the newest logged round,",
        ] {
            assert!(txt.contains(expected), "missing {expected:?} in:\n{txt}");
        }

        // 2. UpdateAvailable + Checking status.
        app.logger.status = AddonStatus::UpdateAvailable {
            installed: "0.9.0".into(),
            bundled: "1.0.0".into(),
        };
        app.logger.just_installed = false;
        app.logger.error = None;
        app.updater.status = UpdateStatus::Checking { manual: true };
        let txt = render_settings(&mut app, &ctx, size, 1.2);
        assert!(txt.contains("Update available"), "{txt}");
        assert!(txt.contains("Update NemPvPLogger"), "{txt}");
        assert!(txt.contains("Checking for updates…"), "{txt}");

        // 3. Skipped + another logger detected with ACL vs missing ACL (`own.id == 0`).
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

        let size = egui::vec2(1440.0, 2200.0);
        render_settings(&mut app, &ctx, size, 0.0);
        let txt = render_settings(&mut app, &ctx, size, 0.1);

        // BG toggles explicitly carry "Auto-log only (no coaching)" labels.
        assert!(txt.contains("Rated Battlegrounds"));
        assert!(txt.contains("Battleground Blitz"));
        assert!(txt.contains("Unrated Battlegrounds"));
        assert!(txt.contains("Auto-log only (no coaching)"));

        // Coaching rules card renders all 6 groups and all 21 rule labels, with cd.unused & cd.shelf under Cooldowns.
        assert!(txt.contains("Coaching rules"));
        assert!(txt.contains("0 muted"));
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
}
