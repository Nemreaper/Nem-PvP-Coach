//! Ticket 06 end-to-end rendered UI suite (`local_replays_e2e`):
//! Uses `MockProcessLauncher` and `set_live_video_state_for_test` so zero external OS binaries
//! are spawned during `cargo test`.

use super::{frame, press, wait_db};
use crate::{
    Args,
    app::{App, Page, ToastKind},
    paths::{ReplayPlayerKind, Settings},
    replay_bridge::{LiveVideoState, MockProcessLauncher, ResolvedBackend},
    theme,
};
use eframe::egui::{self, Key, Rect, pos2, vec2};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

static SEQ: AtomicU64 = AtomicU64::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir =
        std::env::temp_dir().join(format!("nem-t06-replays-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

struct DirGuard(PathBuf);
impl Drop for DirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn combatant_line(ts: &str, guid: &str, team: u32, spec: u32) -> String {
    format!(
        "{ts}  COMBATANT_INFO,{guid},{team},{}{spec},[(1,100,1)],(0,0,0,0),[(270605,528,(),(),())],[]",
        "0,".repeat(22)
    )
}

/// Write a real-format WoWCombatLog containing:
/// 1) One 3v3 Arena match on Nagrand Arena (`map_id = 1505`) starting `12/14/2026 15:13:20.450-8`
/// 2) One 3-round partial Solo Shuffle on Mugambala (`map_id = 1911`) starting `12/14/2026 16:19:45.676-8`
///    (triggers `partial_strip` simultaneously with `replay_strip`!)
fn write_synthetic_wow_log(logs_dir: &Path) {
    let mut lines = vec![
        "12/14/2026 15:13:19.000-8  COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7,PROJECT_ID,1".to_string(),
        // Match 1: 3v3 Arena on Nagrand Arena (1505), start 1797290000450
        "12/14/2026 15:13:20.450-8  ARENA_MATCH_START,1505,33,3v3,1".to_string(),
        combatant_line("12/14/2026 15:13:20.450-8", "Player-0", 0, 254),
        combatant_line("12/14/2026 15:13:20.450-8", "Player-1", 0, 256),
        combatant_line("12/14/2026 15:13:20.450-8", "Player-2", 0, 71),
        combatant_line("12/14/2026 15:13:20.450-8", "Player-3", 1, 63),
        combatant_line("12/14/2026 15:13:20.450-8", "Player-4", 1, 261),
        combatant_line("12/14/2026 15:13:20.450-8", "Player-5", 1, 65),
        "12/14/2026 15:13:21.000-8  SPELL_CAST_SUCCESS,Player-0,\"Owner\",0x511,0x0,Player-3,\"Mage\",0x548,0x0,19434,\"Aimed Shot\",0x1".to_string(),
        "12/14/2026 15:13:50.450-8  SPELL_CAST_SUCCESS,Player-0,\"Owner\",0x511,0x0,Player-3,\"Mage\",0x548,0x0,147362,\"Counter Shot\",0x1".to_string(),
        "12/14/2026 15:15:20.450-8  ARENA_MATCH_END,0,120,2100,2110".to_string(),
    ];

    // Match 2: Partial 3-round Solo Shuffle on Mugambala (1911)
    // In real WoW Solo Shuffle logs, intermediate rounds end on UNIT_DIED without ARENA_MATCH_END.
    let shuffle_rounds = [
        (
            "12/14/2026 16:19:45.676-8",
            "12/14/2026 16:21:45.676-8",
            false,
        ),
        (
            "12/14/2026 16:22:35.013-8",
            "12/14/2026 16:24:25.013-8",
            false,
        ),
        (
            "12/14/2026 16:25:11.101-8",
            "12/14/2026 16:26:41.101-8",
            true,
        ),
    ];
    for (start_ts, end_ts, is_last) in shuffle_rounds {
        lines.push(format!(
            "{start_ts}  ARENA_MATCH_START,1911,42,Rated Solo Shuffle,0"
        ));
        lines.push(combatant_line(start_ts, "Player-0", 0, 254));
        lines.push(combatant_line(start_ts, "Player-1", 0, 256));
        lines.push(combatant_line(start_ts, "Player-2", 0, 71));
        lines.push(combatant_line(start_ts, "Player-3", 1, 63));
        lines.push(combatant_line(start_ts, "Player-4", 1, 261));
        lines.push(combatant_line(start_ts, "Player-5", 1, 65));
        lines.push(format!(
            "{start_ts}  SPELL_CAST_SUCCESS,Player-0,\"Owner\",0x511,0x0,Player-3,\"Mage\",0x548,0x0,19434,\"Aimed Shot\",0x1"
        ));
        lines.push(format!(
            "{end_ts}  UNIT_DIED,0000000000000000,nil,0x80000000,0x80000000,Player-3,\"Mage\",0x548,0x0,0"
        ));
        if is_last {
            lines.push(format!("{end_ts}  ARENA_MATCH_END,0,90,2200,2205"));
        }
    }

    let content = lines.join("\r\n") + "\r\n";
    fs::write(logs_dir.join("WoWCombatLog-121426_151319.txt"), content).unwrap();
}

/// Write matching WarcraftRecorder sidecars + dummy `.mp4` files:
/// - 3v3 Nagrand match (`2026-12-14_15-13-20_-_3v3.mp4` + `.json`)
/// - Solo Shuffle Mugambala starting at R2 (`2026-12-14_16-22-35_-_Solo_Shuffle.mp4` + `.json`):
///   R1 is `OutsideRecording`, R2 and R3 are `Covered`!
/// - One orphan `.json` without `.mp4` (`orphan_skip.json`) to verify skip count.
fn write_synthetic_replays(replays_dir: &Path) -> (PathBuf, PathBuf) {
    let mp4_3v3 = replays_dir.join("2026-12-14_15-13-20_-_3v3.mp4");
    fs::write(&mp4_3v3, b"fake-mp4-3v3").unwrap();
    fs::write(
        replays_dir.join("2026-12-14_15-13-20_-_3v3.json"),
        r#"{
            "category": "3v3",
            "flavour": "Retail",
            "zoneID": 1505,
            "zoneName": "Nagrand Arena",
            "start": 1797290000000,
            "duration": 123.0,
            "overrun": 3,
            "player": { "_specID": 254 }
        }"#,
    )
    .unwrap();

    let mp4_shuffle = replays_dir.join("2026-12-14_16-22-35_-_Solo_Shuffle.mp4");
    fs::write(&mp4_shuffle, b"fake-mp4-shuffle").unwrap();
    fs::write(
        replays_dir.join("2026-12-14_16-22-35_-_Solo_Shuffle.json"),
        r#"{
            "category": "Solo Shuffle",
            "flavour": "Retail",
            "zoneID": 1911,
            "zoneName": "Mugambala",
            "start": 1797294155000,
            "duration": 360.0,
            "overrun": 3,
            "player": { "_specID": 254 }
        }"#,
    )
    .unwrap();

    fs::write(
        replays_dir.join("orphan_skip.json"),
        r#"{"category":"3v3","start":1797290000000,"duration":60.0}"#,
    )
    .unwrap();

    (mp4_3v3, mp4_shuffle)
}

fn wait_ready(app: &mut App) {
    wait_db(app);
    let start = Instant::now();
    while (!app.worker_seen || app.importing.is_some() || !app.replays.is_scan_idle())
        && start.elapsed() < Duration::from_secs(5)
    {
        app.poll(1.0);
        std::thread::sleep(Duration::from_millis(10));
    }
    app.poll(1.0);
    assert!(app.worker_seen, "log worker did not settle");
    assert!(app.replays.is_scan_idle(), "replay scan did not settle");
}

fn render_shapes(
    app: &mut App,
    ctx: &egui::Context,
    size: egui::Vec2,
) -> (String, Vec<egui::Shape>) {
    let input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
        ..Default::default()
    };
    let mut host = eframe::Frame::_new_kittest();
    let mut out = ctx.run_ui(input, |ui| eframe::App::ui(app, ui, &mut host));
    out.textures_delta.clear();
    let mut text = String::new();
    let mut flat = Vec::new();
    fn walk(shape: &egui::Shape, text: &mut String, flat: &mut Vec<egui::Shape>) {
        match shape {
            egui::Shape::Text(t) => {
                text.push_str(t.galley.text());
                text.push('\n');
                flat.push(shape.clone());
            }
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, text, flat)),
            other => flat.push(other.clone()),
        }
    }
    out.shapes
        .iter()
        .for_each(|s| walk(&s.shape, &mut text, &mut flat));
    (text, flat)
}

#[test]
fn local_replays_e2e_settings_matches_review_hotkeys_playhead_and_migration() {
    let root = DirGuard(temp_dir("full"));
    let data = root.0.join("data");
    let logs = root.0.join("logs");
    let replays = root.0.join("replays");
    fs::create_dir_all(&data).unwrap();
    fs::create_dir_all(&logs).unwrap();
    fs::create_dir_all(&replays).unwrap();

    // 1. Seed a v1.1.0 settings.json (no replay_* fields) to verify clean zero-.bad migration.
    fs::write(
        data.join("settings.json"),
        r#"{"logs_dir":null,"starred":[],"logger_skipped":true,"rule_split_migration":1}"#,
    )
    .unwrap();

    write_synthetic_wow_log(&logs);
    let (mp4_3v3, mp4_shuffle) = write_synthetic_replays(&replays);

    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let args = Args {
        data_dir: Some(data.clone()),
        logs: Some(logs.clone()),
        replays: Some(replays.clone()),
        no_detect: true,
        ..Default::default()
    };
    let mut app = App::new(&cc, args, data.clone(), Instant::now());
    let launcher = Arc::new(MockProcessLauncher::new());
    app.set_launcher_for_test(launcher.clone());
    app.set_resolved_backend_for_test(Some(Ok(ResolvedBackend::Mpv(PathBuf::from(
        "mock-mpv.exe",
    )))));

    assert!(
        !data.join("settings.json.bad").exists(),
        "v1.1.0 settings migration must never create settings.json.bad"
    );
    assert_eq!(app.replay_lead_in_secs, 3);
    assert!(app.replay_follow_video);
    assert_eq!(app.replay_custom_args, "--start={seconds} {file}");

    wait_ready(&mut app);
    assert_eq!(app.report.matches.len(), 2);
    assert_eq!(app.replays.diagnostics().indexed, 2);
    assert_eq!(app.replays.diagnostics().matched, 2);
    assert_eq!(app.replays.diagnostics().skipped_missing_mp4, 1);

    // 2. Settings tab: Local Replays card shows privacy notice, counts, and Custom .bat rejection.
    app.page = Page::Settings;
    let settings_txt = frame(&mut app, &ctx, vec2(1180.0, 2800.0));
    assert!(settings_txt.contains("Local Replays (WarcraftRecorder)"));
    assert!(settings_txt.contains(
        "100% local. Reads WarcraftRecorder .mp4 + .json files read-only. Never uploads, edits, or deletes recordings."
    ));
    assert!(settings_txt.contains("2 indexed · 2 matched · 1 skipped"));
    assert!(settings_txt.contains("Active: mpv (live sync)"));

    app.set_resolved_backend_for_test(None);
    app.set_replay_player(ReplayPlayerKind::Custom);
    app.set_replay_custom_exe(Some(r"C:\scripts\bad.cmd".into()));
    wait_ready(&mut app);
    let custom_txt = frame(&mut app, &ctx, vec2(1180.0, 2800.0));
    assert!(custom_txt.contains("cannot be a .bat or .cmd script"));

    // Restore mock mpv backend for Matches & Review scenarios.
    app.set_replay_player(ReplayPlayerKind::Auto);
    app.set_resolved_backend_for_test(Some(Ok(ResolvedBackend::Mpv(PathBuf::from(
        "mock-mpv.exe",
    )))));

    // 3. Matches tab: Has Replay chip visible + ▶ badge non-overlap at 1180x720 and 1440x900.
    app.page = Page::Matches;
    for size in [vec2(1180.0, 720.0), vec2(1440.0, 900.0)] {
        let (txt, shapes) = render_shapes(&mut app, &ctx, size);
        assert!(txt.contains("Has Replay"), "missing Has Replay at {size:?}");
        let text_rects: Vec<(String, Rect)> = shapes
            .iter()
            .filter_map(|s| match s {
                egui::Shape::Text(t) => Some((
                    t.galley.text().to_string(),
                    Rect::from_min_size(t.pos, t.galley.size()),
                )),
                _ => None,
            })
            .collect();
        let play_badges: Vec<Rect> = shapes
            .iter()
            .filter_map(|s| match s {
                egui::Shape::Path(path) if path.fill == theme::INFO && path.points.len() == 3 => {
                    let b = Rect::from_points(&path.points);
                    Some(Rect::from_center_size(b.center(), vec2(22.0, 22.0)))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            play_badges.len(),
            2,
            "expected 2 replay play badges at {size:?}"
        );
        for badge in &play_badges {
            for (label, r) in &text_rects {
                if (r.center().y - badge.center().y).abs() < 20.0 {
                    assert!(
                        !badge.intersects(*r),
                        "replay badge {badge:?} overlaps {label:?} ({r:?}) at {size:?}"
                    );
                }
            }
        }
    }

    // 4. Review on Partial Solo Shuffle at 1180x720:
    //    Both partial_strip AND replay_strip render simultaneously; DN4 / MT-N4 >= 260 px preserved!
    let shuffle_idx = app
        .report
        .matches
        .iter()
        .position(|m| m.bracket == engine::Bracket::Shuffle)
        .unwrap();
    app.open_round(shuffle_idx, 0); // R1 is OutsideRecording
    let (r1_txt, _) = render_shapes(&mut app, &ctx, vec2(1180.0, 720.0));
    assert!(
        r1_txt.contains("3 of 6 rounds logged, so there is no lobby result."),
        "partial_strip must render on partial shuffle:\n{r1_txt}"
    );
    assert!(
        r1_txt.contains("Round outside recording"),
        "R1 must display OutsideRecording guard:\n{r1_txt}"
    );

    // Switch to R2 (Covered, round_base_ms = 13) and verify DN4/MT-N4 vertical height floor.
    app.set_round(1);
    app.set_focus(1, 30_000, 1.0);
    let (r2_txt, r2_shapes) = render_shapes(&mut app, &ctx, vec2(1180.0, 720.0));
    assert!(r2_txt.contains("Watch moment"));
    assert!(r2_txt.contains("00:27")); // 13 + 30_000 - 3_000 = 27_013 -> 00:27
    assert!(r2_txt.contains("(-3s lead-in)"));

    // Verify verdict + arena/casts combined vertical space >= 260 px (DN4 / MT-N4).
    let timeline_title_y = r2_shapes
        .iter()
        .find_map(|s| match s {
            egui::Shape::Text(t) if t.galley.text().contains("ROUND 2 TIMELINE") => Some(t.pos.y),
            _ => None,
        })
        .expect("ROUND 2 TIMELINE heading");
    let arena_heading_y = r2_shapes
        .iter()
        .find_map(|s| match s {
            egui::Shape::Text(t) if t.galley.text().contains("ARENA STATE") => Some(t.pos.y),
            _ => None,
        })
        .expect("ARENA STATE heading");
    // Verdict sits above ARENA STATE; verify bottom stage region below timeline is >= 260 px.
    let timeline_bottom_approx = timeline_title_y + 168.0;
    let below_timeline = (720.0 - 16.0) - timeline_bottom_approx;
    assert!(
        below_timeline >= 260.0,
        "DN4/MT-N4 violation at 1180x720 with both partial_strip and replay_strip: below_timeline={below_timeline}"
    );
    assert!(arena_heading_y > timeline_title_y + 140.0);

    // 5. Offset nudge (+0.5 s) updates readout & persists to settings.json cleanly.
    app.nudge_replay_offset(500, 2.0);
    let persisted = Settings::load(&data).unwrap();
    assert_eq!(
        persisted
            .replay_offsets
            .get("2026-12-14_16-22-35_-_solo_shuffle"),
        Some(&500)
    );
    let nudge_txt = frame(&mut app, &ctx, vec2(1180.0, 720.0));
    assert!(nudge_txt.contains("+0.5 s"));

    // 6. V hotkey launches mock mpv with exact argv; Space toggles pause over IPC.
    press(&mut app, &ctx, Key::V);
    let calls = launcher.calls();
    assert_eq!(
        calls.len(),
        1,
        "V hotkey must invoke MockProcessLauncher once"
    );
    assert_eq!(calls[0].0, PathBuf::from("mock-mpv.exe"));
    assert!(calls[0].1.iter().any(|a| a == "--force-window=yes"));
    assert!(calls[0].1.iter().any(|a| a == "--start=27.513")); // 13 + 30_000 + 500 - 3_000
    assert_eq!(
        calls[0].1.last().map(String::as_str),
        Some(mp4_shuffle.to_string_lossy().as_ref())
    );

    // Simulate live mpv state in Round 2 -> verify cyan secondary playhead line renders on Timeline.
    app.set_live_video_state_for_test(Some(LiveVideoState {
        video_path: mp4_shuffle.clone(),
        pos_ms: 45_513,
        paused: false,
        connected: true,
        mapped_round: Some((1, 45_000)),
    }));
    let (live_txt, live_shapes) = render_shapes(&mut app, &ctx, vec2(1180.0, 720.0));
    assert!(live_txt.contains("mpv · Sync"));
    assert!(live_txt.contains("Pause"));
    let has_cyan_video_line = live_shapes.iter().any(|s| match s {
        egui::Shape::LineSegment { stroke, points } => {
            stroke.color == theme::INFO && (points[0].x - points[1].x).abs() < 0.5
        }
        _ => false,
    });
    assert!(
        has_cyan_video_line,
        "Timeline must draw secondary cyan video playhead line when live_video_state maps to active round"
    );

    // Space hotkey toggles pause via IPC.
    let ipc_before = app.recorded_ipc_commands_for_test().len();
    press(&mut app, &ctx, Key::Space);
    let ipc_after = app.recorded_ipc_commands_for_test();
    assert_eq!(ipc_after.len(), ipc_before + 1);
    assert_eq!(
        ipc_after.last().map(String::as_str),
        Some("{\"command\":[\"cycle\",\"pause\"]}\n")
    );

    // Auto-follow switches round when mpv playback crosses into R3 WITHOUT firing seek-back.
    let ipc_before_follow = app.recorded_ipc_commands_for_test().len();
    app.set_live_video_state_for_test(Some(LiveVideoState {
        video_path: mp4_shuffle.clone(),
        pos_ms: 170_000,
        paused: false,
        connected: true,
        mapped_round: Some((2, 13_399)),
    }));
    let _ = frame(&mut app, &ctx, vec2(1180.0, 720.0));
    assert_eq!(app.round, 2, "replay_follow_video must follow mpv into R3");
    assert_eq!(
        app.recorded_ipc_commands_for_test().len(),
        ipc_before_follow,
        "replay_follow_video must NEVER fire a seek-back command"
    );

    // 7. Missing .mp4 deleted mid-session emits warning toast and triggers rescan without panic.
    let arena_idx = app
        .report
        .matches
        .iter()
        .position(|m| m.bracket == engine::Bracket::Arena3v3)
        .unwrap();
    app.open_round(arena_idx, 0);
    app.set_focus(0, 30_000, 3.0);
    fs::remove_file(&mp4_3v3).unwrap();
    press(&mut app, &ctx, Key::V);
    assert_eq!(app.toast.as_ref().map(|t| t.kind), Some(ToastKind::Warning));
    wait_ready(&mut app);
    assert!(
        app.current_matched_replay().is_none(),
        "rescan after missing .mp4 must clear stale link"
    );

    app.release_background_workers();
}
