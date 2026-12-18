//! Settings: where the logs are, companion PvP logger & mode filters, and saved data.
use crate::{
    app::{App, Folder},
    draw::*,
    logger_addon::AddonStatus,
    theme::*,
    updater::{self, UpdateStatus},
    util::date_parts,
};
use eframe::egui::{self, Align2, Color32, CornerRadius, Frame, Margin, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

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
                        ui.add_space(20.0);
                    },
                );
            });
        });
}

fn folder(app: &mut App, ui: &mut Ui) {
    card(ui, |ui| {
        heading(ui, "World of Warcraft logs");
        let path = app
            .logs
            .as_ref()
            .map_or("Not found".into(), |p| p.display().to_string());
        ui.label(RichText::new(path).font(mono(13.0)).color(INK2));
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
    let resp = Frame::new()
        .fill(bg)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(10, 3))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (r, _) = ui.allocate_exact_size(vec2(8.0, 14.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 3.5, dot);
                ui.label(RichText::new(label).font(semi(12.0)).color(fg));
            });
        })
        .response;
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

fn mode_tile(ui: &mut Ui, label: &str, on: &mut bool, width: f32) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 34.0), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let p = ui.painter();
    let (fill, border, fg) = if *on {
        (SURFACE2, if resp.hovered() { ORANGE } else { BORDER_HI }, INK)
    } else {
        (WELL, if resp.hovered() { BORDER_HI } else { BORDER }, MUTED)
    };
    p.rect_filled(rect, 5.0, fill);
    p.rect_stroke(rect, 5.0, Stroke::new(1.0, border), StrokeKind::Inside);

    // Compact switch/check indicator on the left.
    let box_rect = egui::Rect::from_center_size(pos2(rect.left() + 18.0, rect.center().y), vec2(14.0, 14.0));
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
        p.rect_stroke(box_rect, 3.0, Stroke::new(1.0, BORDER_HI), StrokeKind::Inside);
    }

    p.text(
        pos2(rect.left() + 34.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        semi(13.0),
        fg,
    );

    if resp.clicked() {
        *on = !*on;
        true
    } else {
        false
    }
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
    let b = egui::Button::new(RichText::new(text).font(body(12.5)).color(color))
        .frame(false);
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
    let status = app.logger_status.clone();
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

        let path_text = app
            .addons_dir
            .as_ref()
            .map_or_else(|| "WoW AddOns folder not found".into(), |p| p.display().to_string());
        Frame::new()
            .fill(WELL)
            .stroke(Stroke::new(1.0, BORDER))
            .corner_radius(CornerRadius::same(5))
            .inner_margin(Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(path_text).font(mono(13.0)).color(INK2));
            });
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

        if app.logger_just_installed
            && matches!(app.logger_status, AddonStatus::Installed { .. })
        {
            ui.label(
                RichText::new("Installed. Type /reload if WoW is already open.")
                    .font(body(12.5))
                    .color(WIN),
            );
        }
        if let Some(err) = &app.logger_error {
            wrapped(ui, err, body(12.5), LOSS_TXT);
        }

        divider(ui);

        let is_installed = matches!(
            app.logger_status,
            AddonStatus::Installed { .. } | AddonStatus::UpdateAvailable { .. }
        );
        let section_label = if is_installed {
            "Modes to log & import"
        } else {
            "Desktop import filters"
        };
        ui.label(RichText::new(section_label).font(semi(12.5)).color(INK2));
        ui.add_space(2.0);

        let mut modes = app.log_modes;
        let mut changed = false;
        let col_w = ((ui.available_width() - 10.0) / 2.0).max(160.0);
        egui::Grid::new("pvp_mode_toggles")
            .num_columns(2)
            .spacing(vec2(10.0, 6.0))
            .show(ui, |ui| {
                changed |= mode_tile(ui, "2v2 Arena", &mut modes.arena_2v2, col_w);
                changed |= mode_tile(ui, "Rated Battlegrounds", &mut modes.rated_bg, col_w);
                ui.end_row();
                changed |= mode_tile(ui, "3v3 Arena", &mut modes.arena_3v3, col_w);
                changed |= mode_tile(ui, "Battleground Blitz", &mut modes.bg_blitz, col_w);
                ui.end_row();
                changed |= mode_tile(ui, "Solo Shuffle", &mut modes.solo_shuffle, col_w);
                changed |= mode_tile(ui, "Unrated Battlegrounds", &mut modes.unrated_bg, col_w);
                ui.end_row();
            });
        if changed {
            app.set_log_modes(modes);
        }

        ui.add_space(4.0);
        wrapped(
            ui,
            "No slash commands needed. Toggles filter app imports right away, and WoW applies disk-logging changes on next launch or /reload (Advanced Combat Logging turns on automatically).",
            body(12.5),
            MUTED,
        );

        divider(ui);

        state(
            ui,
            last_info.as_ref().map(|_| true),
            "Combat logging: handled automatically by NemPvPLogger above, or use your own combat logger.",
        );
        state(
            ui,
            last_info.as_ref().map(|(has_acl, _)| *has_acl),
            "Advanced Combat Logging: turned on automatically by NemPvPLogger (or enable in WoW Options -> Network). Needed for your spec, health, and cooldowns.",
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

fn data(app: &mut App, ui: &mut Ui) {
    let notes = app.notes();
    card(ui, |ui| {
        heading(ui, "Saved data");
        ui.label(
            RichText::new(app.data.display().to_string())
                .font(mono(13.0))
                .color(INK2),
        );
        ui.label(
            RichText::new("Your logs are only read. Nothing is sent anywhere.")
                .font(body(13.5))
                .color(INK2),
        );
        let busy = matches!(
            app.updater.status,
            UpdateStatus::Checking { .. }
                | UpdateStatus::Downloading { .. }
                | UpdateStatus::Verifying { .. }
                | UpdateStatus::Applying { .. }
        );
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
                UpdateStatus::Downloading { .. } => {
                    ui.label(
                        RichText::new(updater::STATUS_DOWNLOADING)
                            .font(body(13.0))
                            .color(ORANGE_HI),
                    );
                }
                UpdateStatus::Verifying { .. } => {
                    ui.label(
                        RichText::new(updater::STATUS_VERIFYING)
                            .font(body(13.0))
                            .color(ORANGE_HI),
                    );
                }
                UpdateStatus::Applying { version } => {
                    ui.label(
                        RichText::new(updater::label_updating_restarting(version))
                            .font(body(13.0))
                            .color(WIN),
                    );
                }
                UpdateStatus::Cancelled { .. } => {
                    ui.label(
                        RichText::new(updater::STATUS_CANCELLED)
                            .font(body(13.0))
                            .color(INK2),
                    );
                }
                UpdateStatus::Idle
                | UpdateStatus::MacFinderFallback { .. }
                | UpdateStatus::Error { .. } => {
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

impl App {
    /// Engine warnings in plain words.
    pub fn notes(&self) -> Vec<String> {
        let mut out = vec![];
        for w in &self.report.warnings {
            let s = if w.contains("COMBATANT_INFO") {
                let what = w.split(" lacks").next().unwrap_or("");
                format!(
                    "{}: your spec is missing from this log. Turn on Advanced Combat Logging in the game options under Network.",
                    pretty_when(what)
                )
            } else if w.contains("unsupported build") {
                let what = w.split(" uses").next().unwrap_or("");
                format!(
                    "{}: recorded on a game version this coach does not know yet. Cooldown estimates and possible kicks are off for it.",
                    pretty_when(what)
                )
            } else if w.contains("older rounds need source logs") {
                w.replace(
                    "older rounds need source logs to recompute.",
                    "older results need their log files to be read again with the current rules.",
                )
            } else {
                w.clone()
            };
            if !out.contains(&s) {
                out.push(s);
            }
        }
        out
    }
}

fn pretty_when(s: &str) -> String {
    let mut parts = s.splitn(3, ' ');
    let (d, t, rest) = (
        parts.next().unwrap_or(""),
        parts.next().unwrap_or(""),
        parts.next().unwrap_or(""),
    );
    let (day, _, time) = date_parts(&format!("{d} {t}"));
    format!("{day} {time} · {rest}")
}
