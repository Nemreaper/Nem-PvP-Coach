use super::{frame, wait_db, wait_frame_ready, wait_source_avail, wait_timeline};
use crate::{
    app::{App, Folder, Page},
    coordinators::{SourceAvailability, TimelineState},
    logger_addon::AddonStatus,
    theme::{BG, INK, body, display, mono, monob, semi},
    updater::{self, UpdateStatus},
    worker::{Cmd, Msg},
};
use eframe::egui::{self, Frame, Ui};
use engine::{Match, Outcome, Round};
use std::sync::Arc;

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
    let why = engine::replay::RoundSnapshot::open(&round)
        .err()
        .unwrap()
        .to_string();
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

    // Settings Saved Data sub-tab: Check for updates, Checking for updates…, Up to date.
    app.page = Page::Settings;
    app.settings_tab = crate::app::SettingsTab::Data;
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

    // Available: stationary top-bar button shows Update v0.5.0 with no dropdown and no GitHub link.
    let info = updater::ReleaseInfo {
        version: "0.5.0".into(),
        tag: "v0.5.0".into(),
        release_url: "https://github.com/Nemreaper/Nem-PvP-Coach/releases/tag/v0.5.0".into(),
        summary: "Faster combat log review.".into(),
        assets: Vec::new(),
    };
    app.page = Page::Matches;
    app.updater.status = UpdateStatus::Available(info.clone());
    let avail = frame(&mut app, &ctx, size);
    assert!(avail.contains("Update v0.5.0"), "{avail}");
    for forbidden in [
        "Download on GitHub",
        "Open GitHub Release",
        "Release notes",
        "Version v0.5.0 is available.",
    ] {
        assert!(
            !avail.contains(forbidden),
            "forbidden dropdown/GitHub label {forbidden:?} in: {avail}"
        );
    }

    // Error state: stationary top-bar button shows Retry update without any GitHub link.
    app.updater.status = UpdateStatus::Error {
        message: updater::ERR_OFFLINE_CHECK.into(),
        retry_info: None,
        can_retry: true,
    };
    let err = frame(&mut app, &ctx, size);
    assert!(err.contains(updater::BTN_RETRY_UPDATE), "{err}");
    assert!(!err.contains("GitHub"), "{err}");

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

    for size in [egui::vec2(1280.0, 800.0), egui::vec2(960.0, 620.0)] {
        app.page = Page::Matches;
        app.logger.status = AddonStatus::NotInstalled;
        app.logger.addons_dir = Some(dir.join("Interface/AddOns"));
        let h_onb_some = measure(&ctx, size, &mut |ui| app.onboarding_banner(ui, 1.0));
        app.logger.addons_dir = None;
        let h_onb_none = measure(&ctx, size, &mut |ui| app.onboarding_banner(ui, 1.0));

        app.error = Some("Test error message".into());
        let h_err_banner = measure(&ctx, size, &mut |ui| app.error_banner(ui));

        for (name, h) in [
            ("onboarding_some", h_onb_some),
            ("onboarding_none", h_onb_none),
            ("error_banner", h_err_banner),
        ] {
            assert!(
                h > 20.0 && h < 140.0,
                "{name} at {size:?} expanded to {h:.1}px!"
            );
        }

        // Onboarding banner renders the exact verbatim skip-clarity copy cleanly at both sizes.
        app.page = Page::Matches;
        app.logger.status = AddonStatus::NotInstalled;
        app.logger.addons_dir = Some(dir.join("Interface/AddOns"));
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
                assert!(
                    glyph.size().x > 0.0,
                    "font {fname} zero-width glyph for {ch:?}"
                );
            }
        }
    });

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
    let base_round = Round {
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
    app.report.matches = matches.into_iter().map(Arc::new).collect();
    app.caches.bump_report();
    app.sel = Some(1999);

    let size = egui::vec2(1440.0, 900.0);

    // 1. Matches tab: first frame builds cache, second frame hits cache with 0 recomputes.
    app.page = Page::Matches;
    let t_cold_matches = std::time::Instant::now();
    let _ = frame(&mut app, &ctx, size);
    let cold_matches_ms = t_cold_matches.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(app.caches.matches.as_ref().unwrap().recomputes, 1);

    let t_hit_matches = std::time::Instant::now();
    let _ = app.ensure_matches_cache();
    let cache_hit_matches_us = t_hit_matches.elapsed().as_secs_f64() * 1_000_000.0;
    assert_eq!(app.caches.matches.as_ref().unwrap().recomputes, 1);

    let t_warm_matches = std::time::Instant::now();
    let _ = frame(&mut app, &ctx, size);
    let warm_matches_ms = t_warm_matches.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(
        app.caches.matches.as_ref().unwrap().recomputes,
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
    assert_eq!(app.caches.matches.as_ref().unwrap().recomputes, 2);
    let _ = frame(&mut app, &ctx, size);
    assert_eq!(app.caches.matches.as_ref().unwrap().recomputes, 2);

    // 2. Trends tab: first frame builds cache, second frame hits cache with 0 recomputes.
    app.page = Page::Trends;
    let t_cold_trends = std::time::Instant::now();
    let _ = frame(&mut app, &ctx, size);
    let cold_trends_ms = t_cold_trends.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(app.caches.trends.as_ref().unwrap().recomputes, 1);

    let now_ms = chrono::Utc::now().timestamp_millis();
    let t_hit_trends = std::time::Instant::now();
    let _ = app.ensure_trends_cache(now_ms);
    let cache_hit_trends_us = t_hit_trends.elapsed().as_secs_f64() * 1_000_000.0;
    assert_eq!(app.caches.trends.as_ref().unwrap().recomputes, 1);

    let t_warm_trends = std::time::Instant::now();
    let _ = frame(&mut app, &ctx, size);
    let warm_trends_ms = t_warm_trends.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(
        app.caches.trends.as_ref().unwrap().recomputes,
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
    assert_eq!(app.caches.trends.as_ref().unwrap().recomputes, 2);
    let _ = frame(&mut app, &ctx, size);
    assert_eq!(app.caches.trends.as_ref().unwrap().recomputes, 2);

    // Changing log_modes invalidates both caches.
    let mut modes = app.logger.log_modes;
    modes.arena_2v2 = false;
    app.set_log_modes(modes);
    app.page = Page::Matches;
    let _ = frame(&mut app, &ctx, size);
    assert_eq!(app.caches.matches.as_ref().unwrap().recomputes, 3);
    app.page = Page::Trends;
    let _ = frame(&mut app, &ctx, size);
    assert_eq!(app.caches.trends.as_ref().unwrap().recomputes, 3);

    eprintln!(
        "P1 2000-match timing: matches cold={cold_matches_ms:.2}ms warm_frame={warm_matches_ms:.2}ms cache_hit={cache_hit_matches_us:.1}us | trends cold={cold_trends_ms:.2}ms warm_frame={warm_trends_ms:.2}ms cache_hit={cache_hit_trends_us:.1}us"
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
    let mut modes = app.logger.log_modes;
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
    app.worker = crate::worker::Worker::from_channels(cmd_tx, msg_rx);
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
    std::fs::write(logs.join("WoWCombatLog.txt"), &log_text).unwrap();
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
    assert!(app.timelines.has_failed());

    // Restore the log and deliver Msg::Idle as happens when Refresh finds no changed manifest entry.
    std::fs::write(&log_path, &log_text).unwrap();
    let (cmd_tx, _cmd_rx) = std::sync::mpsc::channel();
    let (msg_tx, msg_rx) = std::sync::mpsc::channel();
    app.worker = crate::worker::Worker::from_channels(cmd_tx, msg_rx);
    msg_tx.send(Msg::Idle { files: 1 }).unwrap();
    app.poll(2.0);

    assert!(
        !app.timelines.has_failed(),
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
    app.caches.bump_report();
    app.sel = Some(0);
    app.folder = Folder::Ok;

    let (cmd_tx, cmd_rx) = std::sync::mpsc::channel();
    let (msg_tx, msg_rx) = std::sync::mpsc::channel();
    app.worker = crate::worker::Worker::from_channels(cmd_tx, msg_rx);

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
    assert!(
        txt.contains("Nagrand Arena"),
        "existing match must stay shown: {txt}"
    );
    assert!(
        txt.contains("Import error") && txt.contains("Saved results are still shown"),
        "{txt}"
    );

    // Clicking "Try again" after a failed Reset must retry Cmd::Reset, not Cmd::Refresh.
    let mut retry_rect = None;
    let run_banner =
        |events: Vec<egui::Event>, rect_out: &mut Option<egui::Rect>, app: &mut App| {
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
            out.shapes
                .iter()
                .for_each(|s| find_try_again(&s.shape, rect_out));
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
            let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o644));
        }
    }
    #[cfg(unix)]
    let _restore_mode = {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&settings_path, std::fs::Permissions::from_mode(0o000)).unwrap();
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
fn p1_8_fast_source_check_cache_keying_and_worker_timeline_load() {
    use crate::worker::testlog::{death, line, round_start};
    let dir = std::env::temp_dir().join(format!("mc-p1-8-ui-{}", std::process::id()));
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

    // Off-thread source availability probe returns Checking immediately, then caches Available.
    assert_eq!(
        app.source_log_availability(&m),
        SourceAvailability::Checking,
        "source_log_availability must never block the UI thread on first check"
    );
    assert_eq!(
        wait_source_avail(&mut app, &m),
        SourceAvailability::Available
    );
    // Repeat call hits the cache synchronously.
    assert_eq!(
        app.source_log_availability(&m),
        SourceAvailability::Available
    );

    // Changing round slice bounds misses export source cache and resolves to Missing off-thread.
    let mut shifted_match = (*m).clone();
    shifted_match.rounds[0].replay.end = log_text.len() as u64 + 1000;
    let shifted_arc = Arc::new(shifted_match);
    assert_eq!(
        app.source_log_availability(&shifted_arc),
        SourceAvailability::Checking,
        "changing round slice bounds must miss export source cache"
    );
    assert_eq!(
        wait_source_avail(&mut app, &shifted_arc),
        SourceAvailability::Missing,
        "shifted slice bounds must fail off-thread quick check"
    );

    // Worker timeline load returns Loading immediately, then Ready(Ok) once background finishes.
    let initial = app.timelines(&round);
    assert!(
        matches!(initial, TimelineState::Loading),
        "timelines() must not block UI thread on first request"
    );
    let loaded = wait_timeline(&mut app, &round).expect("timeline must load on worker");
    assert!(!loaded.is_empty());

    // Same key hits cache synchronously; changed slice end misses cache cleanly.
    assert!(matches!(app.timelines(&round), TimelineState::Ready(Ok(_))));
    let mut moved_round = round.clone();
    moved_round.replay.end = log_text.len() as u64 + 1000;
    assert!(
        matches!(app.timelines(&moved_round), TimelineState::Loading),
        "timeline cache must be keyed by (round_id, file, start, end)"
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

#[test]
fn self_updater_drawer_phases_relaunch_args_and_d3_worker_lifecycle() {
    use crate::self_update::{DownloadProgress, InstallCapability, SelfUpdateError, StagedUpdate};
    use std::path::PathBuf;

    let dir = std::env::temp_dir().join(format!("mc-self-upd-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let args = crate::Args {
        data_dir: Some(PathBuf::from("rel-pvp-data")),
        shot: Some(dir.join("ignored-shot.png")),
        page: Some("settings".into()),
        no_detect: true,
        ..Default::default()
    };
    let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());
    let size = egui::vec2(1280.0, 800.0);

    // 1. Relaunch args preserve absolutized --data-dir and NEVER forward --shot or --page.
    let cfg = app.self_update_config();
    assert_eq!(cfg.data_dir, dir);
    assert_eq!(cfg.relaunch_args.len(), 2);
    assert_eq!(cfg.relaunch_args[0], "--data-dir");
    assert!(PathBuf::from(&cfg.relaunch_args[1]).is_absolute());
    assert!(cfg.relaunch_args[1].ends_with("rel-pvp-data"));
    assert!(!cfg.relaunch_args.iter().any(|a| a.contains("shot")));

    let info = updater::ReleaseInfo {
        version: "0.9.6".into(),
        tag: "v0.9.6".into(),
        release_url: "https://github.com/Nemreaper/Nem-PvP-Coach/releases/tag/v0.9.6".into(),
        summary: "Self-updater release.".into(),
        assets: Vec::new(),
    };
    let staged = StagedUpdate {
        version: "0.9.6".into(),
        sha256_hex: "0".repeat(64),
        zip_path: dir.join("update.zip"),
        staging_dir: dir.join("staging"),
        install_target: dir.join("NemPvPCoach.exe"),
        companions_to_swap: Vec::new(),
    };

    // 2. Stationary top-bar button renders Available, Downloading, Verifying, ReadyToInstall,
    //    Installing, and Error phases cleanly without any dropdown or GitHub link.
    app.updater
        .set_test_capability(InstallCapability::Supported);
    app.updater.status = UpdateStatus::Available(info.clone());
    let t_sup = frame(&mut app, &ctx, size);
    assert!(t_sup.contains("Update v0.9.6"), "{t_sup}");
    assert!(!t_sup.contains("GitHub"), "{t_sup}");

    // Read-only install capability transitions to non-retryable Error when start_download is called.
    app.updater.set_test_capability(InstallCapability::ReadOnly(
        "Install folder is read-only.".into(),
    ));
    let cfg = app.self_update_config();
    app.updater.start_download(info.clone(), cfg);
    assert!(matches!(
        app.updater.status,
        UpdateStatus::Error {
            can_retry: false,
            retry_info: None,
            ..
        }
    ));
    let t_ro = frame(&mut app, &ctx, size);
    assert!(t_ro.contains(updater::LABEL_UPDATE_FAILED), "{t_ro}");
    assert!(!t_ro.contains("GitHub"), "{t_ro}");

    app.updater
        .set_test_capability(InstallCapability::Supported);
    app.updater.status = UpdateStatus::Downloading {
        info: info.clone(),
        progress: DownloadProgress {
            downloaded_bytes: 2 * 1024 * 1024,
            total_bytes: Some(4 * 1024 * 1024),
        },
    };
    let t_dl = frame(&mut app, &ctx, size);
    assert!(t_dl.contains(updater::STATUS_UPDATING), "{t_dl}");

    app.updater.status = UpdateStatus::Verifying { info: info.clone() };
    let t_ver = frame(&mut app, &ctx, size);
    assert!(t_ver.contains(updater::STATUS_VERIFYING_SHORT), "{t_ver}");

    // 3. ReadyToInstall shows stationary Install v0.9.6 button without any dropdown.
    app.updater.status = UpdateStatus::ReadyToInstall {
        info: info.clone(),
        staged: staged.clone(),
    };
    let t_ready = frame(&mut app, &ctx, size);
    assert!(t_ready.contains("Install v0.9.6"), "{t_ready}");
    assert!(!t_ready.contains("Later"), "{t_ready}");
    assert!(!t_ready.contains("GitHub"), "{t_ready}");
    assert_eq!(app.updater.pill_text().as_deref(), Some("Install v0.9.6"));

    // Wait for initial test worker sync to finish so worker.is_busy() is false.
    let start = std::time::Instant::now();
    while app.worker.is_busy() {
        assert!(start.elapsed() < std::time::Duration::from_secs(5));
        std::thread::sleep(std::time::Duration::from_millis(5));
    }

    // 4. D3 safety guard: active import or active export blocks install without releasing workers.
    app.importing = Some((0, 2));
    assert!(app.install_block_reason().is_some());
    assert!(!app.apply_update_with(&ctx, |_, _| panic!("must not run while importing")));
    assert!(app.worker.is_running());
    app.importing = None;

    app.exports.insert_test_active("match-1");
    assert!(app.install_block_reason().is_some());
    assert!(!app.apply_update_with(&ctx, |_, _| panic!("must not run while exporting")));
    app.exports.clear_test_active();
    assert!(app.install_block_reason().is_none());

    // 5. Locked order on simulated failure: workers are released & joined strictly BEFORE swap/spawn,
    //    install_in_progress is latched during swap, and on Err workers restart cleanly with RollbackFailed UX.
    let mut saw_released_before_swap = false;
    let ok = app.apply_update_with(&ctx, |a, _staged| {
        assert!(a.updater.install_in_progress());
        assert!(
            !a.worker.is_running(),
            "import worker must be released before swap"
        );
        assert!(
            !a.timelines.is_running(),
            "timeline worker must be released before swap"
        );
        assert!(
            !a.updater.is_check_worker_alive(),
            "updater worker must be released before swap"
        );
        saw_released_before_swap = true;
        Err(SelfUpdateError::RollbackFailed {
            backup_path: dir.join("NemPvPCoach.exe.old"),
            target_path: dir.join("NemPvPCoach.exe"),
            cause: "access denied".into(),
            additional_failures: Vec::new(),
        })
    });
    assert!(!ok);
    assert!(saw_released_before_swap);
    assert!(!app.updater.install_in_progress());
    assert!(
        app.worker.is_running(),
        "import worker must restart cleanly after rollback"
    );
    assert!(
        app.timelines.is_running(),
        "timeline worker must restart cleanly after rollback"
    );
    assert!(
        app.updater.is_check_worker_alive(),
        "updater worker must restart cleanly after rollback"
    );
    assert!(matches!(
        app.updater.status,
        UpdateStatus::Error {
            can_retry: false,
            retry_info: None,
            ..
        }
    ));
    let t_rb = frame(&mut app, &ctx, size);
    assert!(t_rb.contains(updater::LABEL_UPDATE_FAILED), "{t_rb}");
    assert!(
        t_rb.contains("NemPvPCoach.exe.old"),
        "RollbackFailed manual-restore instructions must be persistently visible without hover: {t_rb}"
    );
    assert!(
        !t_rb.contains(updater::BTN_RETRY_UPDATE),
        "RollbackFailed must suppress Retry update label: {t_rb}"
    );
    assert!(!t_rb.contains("GitHub"), "{t_rb}");

    // 6. Locked order on simulated success: workers released before swap, latch stays true so poll()
    //    does not emit a spurious "Import thread stopped" error while closing.
    let start = std::time::Instant::now();
    while app.worker.is_busy() {
        assert!(start.elapsed() < std::time::Duration::from_secs(5));
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    app.updater.status = UpdateStatus::ReadyToInstall { info, staged };
    app.error = None;
    let ok = app.apply_update_with(&ctx, |a, _| {
        assert!(a.updater.install_in_progress());
        assert!(!a.worker.is_running());
        Ok(())
    });
    assert!(ok);
    assert!(app.updater.install_in_progress());
    app.poll(10.0);
    assert!(
        app.error.is_none(),
        "poll() must not flash disconnect error while closing after install: {:?}",
        app.error
    );

    drop(app);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stationary_update_button_triggers_in_place_update_without_dropdown_or_github() {
    let dir = std::env::temp_dir().join(format!("mc-stationary-upd-{}", std::process::id()));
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

    let info = updater::ReleaseInfo {
        version: "0.9.6".into(),
        tag: "v0.9.6".into(),
        release_url: "https://github.com/Nemreaper/Nem-PvP-Coach/releases/tag/v0.9.6".into(),
        summary: "In-place update.".into(),
        assets: Vec::new(),
    };
    // Use ReadOnly capability so start_download deterministically transitions without network I/O.
    app.updater
        .set_test_capability(crate::self_update::InstallCapability::ReadOnly(
            "Install folder is read-only.".into(),
        ));
    app.updater.status = UpdateStatus::Available(info);

    let run_bar =
        |events: Vec<egui::Event>, target: &str, app: &mut App| -> (Option<egui::Rect>, String) {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(Default::default(), size)),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                egui::CentralPanel::default()
                    .frame(Frame::new().fill(BG))
                    .show(ui, |ui| {
                        app.top_bar(ui);
                    });
            });
            out.textures_delta.clear();
            let mut found = None;
            let mut text = String::new();
            fn walk(
                shape: &egui::epaint::Shape,
                target: &str,
                found: &mut Option<egui::Rect>,
                text: &mut String,
            ) {
                match shape {
                    egui::epaint::Shape::Text(t) => {
                        let s = t.galley.text();
                        text.push_str(s);
                        text.push('\n');
                        if s == target {
                            *found = Some(t.visual_bounding_rect());
                        }
                    }
                    egui::epaint::Shape::Vec(v) => {
                        for child in v {
                            walk(child, target, found, text);
                        }
                    }
                    _ => {}
                }
            }
            for s in &out.shapes {
                walk(&s.shape, target, &mut found, &mut text);
            }
            (found, text)
        };

    let (btn_rect, before_txt) = run_bar(vec![], "Update v0.9.6", &mut app);
    assert!(!before_txt.contains("GitHub"), "{before_txt}");
    let pos = btn_rect
        .expect("stationary Update v0.9.6 button must render in top bar")
        .center();

    // Primary click on the stationary button directly invokes start_download (no dropdown).
    let _ = run_bar(
        vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
        "Update v0.9.6",
        &mut app,
    );
    let _ = run_bar(
        vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
        "Update v0.9.6",
        &mut app,
    );

    assert!(
        matches!(
            app.updater.status,
            UpdateStatus::Error {
                can_retry: false,
                retry_info: None,
                ..
            }
        ),
        "clicking stationary Update button must immediately invoke start_download: {:?}",
        app.updater.status
    );
    let (_, after_txt) = run_bar(vec![], updater::LABEL_UPDATE_FAILED, &mut app);
    assert!(
        after_txt.contains(updater::LABEL_UPDATE_FAILED),
        "{after_txt}"
    );
    assert!(!after_txt.contains("GitHub"), "{after_txt}");

    drop(app);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn auto_install_blocks_during_active_recording_and_defers_swap_one_frame_to_paint_installing() {
    use crate::recorder::{CaptureCapability, RecorderStatus};
    use crate::self_update::StagedUpdate;

    let dir = std::env::temp_dir().join(format!("mc-rec-defer-upd-{}", std::process::id()));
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

    // Wait for initial test worker sync so only the recorder blocks installation.
    let start = std::time::Instant::now();
    while app.worker.is_busy() {
        assert!(start.elapsed() < std::time::Duration::from_secs(5));
        std::thread::sleep(std::time::Duration::from_millis(5));
    }

    let info = updater::ReleaseInfo {
        version: "0.9.7".into(),
        tag: "v0.9.7".into(),
        release_url: "https://github.com/Nemreaper/Nem-PvP-Coach/releases/tag/v0.9.7".into(),
        summary: "Deferred install test.".into(),
        assets: Vec::new(),
    };
    let staged = StagedUpdate {
        version: "0.9.7".into(),
        sha256_hex: "0".repeat(64),
        zip_path: dir.join("update.zip"),
        staging_dir: dir.join("staging"),
        install_target: dir.join("NemPvPCoach.exe"),
        companions_to_swap: Vec::new(),
    };

    app.updater.status = UpdateStatus::ReadyToInstall {
        info: info.clone(),
        staged: staged.clone(),
    };
    app.updater.arm_auto_install_for_test();

    // 1. Active recording MUST block auto-install and manual request_install_update.
    app.set_recorder_status_for_test(RecorderStatus::Recording {
        started_at: std::time::Instant::now(),
        bracket: engine::Bracket::Shuffle,
        map_id: 1505,
        round_count: 1,
        encoder: "Hardware".into(),
    });
    assert_eq!(
        app.install_block_reason(),
        Some("Recording active — finish match before installing.")
    );
    let txt_rec = frame(&mut app, &ctx, size);
    assert!(txt_rec.contains("Install v0.9.7"), "{txt_rec}");
    assert!(
        matches!(app.updater.status, UpdateStatus::ReadyToInstall { .. }),
        "auto-install must stay deferred while recording is active"
    );
    assert!(!app.updater.install_in_progress());
    assert!(!app.request_install_update(&ctx));

    // 2. Once recording finishes (Idle), auto-install arms `Installing…` and waits 1 painted frame
    //    before `is_deferred_install_ready()` becomes true.
    app.set_recorder_status_for_test(RecorderStatus::Idle {
        capability: CaptureCapability::Hardware {
            adapter: "Test GPU".into(),
        },
    });
    assert!(app.install_block_reason().is_none());

    // Frame 1 after recording stops: auto-install arms Installing…, top_bar paints Installing…,
    // and marks the frame painted so the next frame can execute the synchronous swap.
    let txt_installing = frame(&mut app, &ctx, size);
    assert!(
        txt_installing.contains(updater::STATUS_INSTALLING_SHORT),
        "Installing… must visibly paint before synchronous swap: {txt_installing}"
    );
    assert!(app.updater.install_in_progress());
    assert!(
        app.updater.is_deferred_install_ready(),
        "deferred install should be ready immediately after Installing… painted"
    );

    // Execute the deferred swap via testable seam and confirm it runs cleanly.
    let mut ran_swap = false;
    let ok = app.run_deferred_install_with(&ctx, |_a, got_staged| {
        ran_swap = true;
        assert_eq!(got_staged.version, "0.9.7");
        Ok(())
    });
    assert!(ok);
    assert!(ran_swap);
    assert!(!app.updater.is_deferred_install_ready());

    drop(app);
    let _ = std::fs::remove_dir_all(&dir);
}
