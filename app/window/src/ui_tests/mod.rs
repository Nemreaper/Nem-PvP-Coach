//! Cross-view UI kittest suites grouped by domain.
mod arena_mistakes_e2e;
mod lifecycle_and_recovery;
mod local_replays_e2e;
mod navigation_and_views;
mod trends_and_modes;

use crate::{
    app::App,
    coordinators::{SourceAvailability, TimelineState},
};
use eframe::egui::{self, Key};
use std::sync::Arc;

pub(super) fn wait_db(app: &mut App) {
    let start = std::time::Instant::now();
    while !app.db_loaded && start.elapsed() < std::time::Duration::from_secs(5) {
        app.poll(0.0);
        if !app.db_loaded {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    assert!(app.db_loaded, "startup DB load timed out");
}

pub(super) fn wait_timeline(
    app: &mut App,
    round: &engine::Round,
) -> Result<Arc<engine::replay::RoundSnapshot>, String> {
    let start = std::time::Instant::now();
    loop {
        app.poll_timelines();
        if let TimelineState::Ready(res) = app.timelines(round) {
            return res;
        }
        assert!(
            start.elapsed() < std::time::Duration::from_secs(5),
            "background timeline load timed out"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

pub(super) fn wait_source_avail(app: &mut App, m: &Arc<engine::Match>) -> SourceAvailability {
    let start = std::time::Instant::now();
    loop {
        app.poll_timelines();
        let state = app.source_log_availability(m);
        if state != SourceAvailability::Checking {
            return state;
        }
        assert!(
            start.elapsed() < std::time::Duration::from_secs(5),
            "background source availability probe timed out"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

pub(super) fn wait_frame_ready(app: &mut App, ctx: &egui::Context, size: egui::Vec2) -> String {
    let start = std::time::Instant::now();
    loop {
        let txt = frame(app, ctx, size);
        if app.timelines.is_idle() || start.elapsed() > std::time::Duration::from_secs(5) {
            return txt;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

pub(super) fn press(app: &mut App, ctx: &egui::Context, key: Key) {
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

/// One whole frame, returning every piece of text it drew.
pub(super) fn frame(app: &mut App, ctx: &egui::Context, size: egui::Vec2) -> String {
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
