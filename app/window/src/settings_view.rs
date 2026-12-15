//! Settings: where the logs are, the two game options that matter, and the saved data.
use crate::{
    app::{App, Folder},
    draw::*,
    theme::*,
    util::date_parts,
};
use eframe::egui::{self, RichText, Ui, vec2};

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

pub fn show(app: &mut App, ui: &mut Ui) {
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
                        checks(app, ui);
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

fn checks(app: &mut App, ui: &mut Ui) {
    // The newest round says whether advanced logging was on for it.
    let last = app.report.matches.last().and_then(|m| m.rounds.last());
    card(ui, |ui| {
        heading(ui, "In the game");
        state(
            ui,
            last.map(|_| true),
            "Combat logging: type /eqol, open Gameplay, turn on Combat logging and check PvP.",
        );
        state(
            ui,
            last.map(|r| r.own.id != 0),
            "Advanced Combat Logging: game options, Network. Needed for your spec, health and cooldowns.",
        );
        if let Some(r) = last {
            let (day, _, time) = date_parts(&r.date);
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
        ui.horizontal(|ui| {
            if chip(ui, "Open data folder", false) {
                let _ = std::process::Command::new("explorer")
                    .arg(&app.data)
                    .spawn();
            }
        });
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
