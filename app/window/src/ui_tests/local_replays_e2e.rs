//! Ticket 06 end-to-end rendered UI suite (`local_replays_e2e`):
//! Uses `MockProcessLauncher` and `set_live_video_state_for_test` so zero external OS binaries
//! are spawned during `cargo test`.

use super::{frame, press, wait_db, wait_frame_ready};
use crate::{
    Args,
    app::{App, Page, SettingsTab, ToastKind},
    logger_addon::AddonStatus,
    paths::{ImpactFilter, ReplayPlayerKind, ReplaySpeed, Settings},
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

    // 2. Settings tab -> Local Replays sub-tab: promoted card shows privacy notice, counts, loop/speed defaults, and Custom .bat rejection.
    app.page = Page::Settings;
    app.settings_tab = crate::app::SettingsTab::Replays;
    let settings_txt = frame(&mut app, &ctx, vec2(1180.0, 900.0));
    assert!(settings_txt.contains("Local Replays (WarcraftRecorder)"));
    assert!(settings_txt.contains(
        "100% local. Reads WarcraftRecorder .mp4 + .json files read-only. Never uploads, edits, or deletes recordings."
    ));
    assert!(settings_txt.contains("2 indexed · 2 matched · 1 skipped"));
    assert!(settings_txt.contains("Active: mpv (live sync)"));
    assert!(settings_txt.contains("Default playback speed (mpv)"));
    assert!(settings_txt.contains("Loop mistake window by default (mpv)"));

    app.set_resolved_backend_for_test(None);
    app.set_replay_player(ReplayPlayerKind::Custom);
    app.set_replay_custom_exe(Some(r"C:\scripts\bad.cmd".into()));
    wait_ready(&mut app);
    let custom_txt = frame(&mut app, &ctx, vec2(1180.0, 900.0));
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
    assert!(r2_txt.contains("Watch mistake"));
    assert!(r2_txt.contains("Video 00:30 · Watch 00:27 (-3s)"));
    assert!(r2_txt.contains("Sync 0.0 s"));
    assert!(r2_txt.contains("0.5x") && r2_txt.contains("0.75x") && r2_txt.contains("1x"));
    assert!(r2_txt.contains("Loop L"));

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
    assert!(
        !calls[0].1.iter().any(|a| a == "--pause"),
        "V hotkey must launch mpv with PlayMode::Play (omitting --pause)"
    );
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
        updated_at: std::time::Instant::now(),
    }));
    let (live_txt, live_shapes) = render_shapes(&mut app, &ctx, vec2(1180.0, 720.0));
    assert!(live_txt.contains("mpv live"));
    assert!(live_txt.contains("⏸"));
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

    // Space hotkey toggles pause via IPC; L hotkey toggles Mistake Loop Window via IPC.
    let ipc_before = app.recorded_ipc_commands_for_test().len();
    press(&mut app, &ctx, Key::Space);
    let ipc_after = app.recorded_ipc_commands_for_test();
    assert_eq!(ipc_after.len(), ipc_before + 1);
    assert_eq!(
        ipc_after.last().map(String::as_str),
        Some("{\"command\":[\"cycle\",\"pause\"]}\n")
    );

    let ipc_before_loop = app.recorded_ipc_commands_for_test().len();
    press(&mut app, &ctx, Key::L);
    assert!(app.replay_loop_mistake, "L hotkey must toggle loop on");
    assert_eq!(
        app.recorded_ipc_commands_for_test().len(),
        ipc_before_loop + 2,
        "L hotkey must emit ab-loop-a and ab-loop-b IPC commands"
    );
    press(&mut app, &ctx, Key::L);
    assert!(!app.replay_loop_mistake, "L hotkey must toggle loop off");

    // Auto-follow switches round when mpv playback crosses into R3 WITHOUT firing seek-back.
    let ipc_before_follow = app.recorded_ipc_commands_for_test().len();
    app.set_live_video_state_for_test(Some(LiveVideoState {
        video_path: mp4_shuffle.clone(),
        pos_ms: 170_000,
        paused: false,
        connected: true,
        mapped_round: Some((2, 13_399)),
        updated_at: std::time::Instant::now(),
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

/// Build a real minimal ISO BMFF MP4 file with valid `ftyp` + `moov` -> `mvhd` v0 header
/// so `engine::local_replays::probe_mp4_duration_ms` genuinely parses exact container duration.
fn build_valid_mp4(duration_ms: u64) -> Vec<u8> {
    let timescale: u32 = 1000;
    let duration_units = duration_ms.min(u32::MAX as u64) as u32;
    let mut mvhd = Vec::new();
    mvhd.extend_from_slice(&108u32.to_be_bytes());
    mvhd.extend_from_slice(b"mvhd");
    mvhd.push(0); // version 0
    mvhd.extend_from_slice(&[0u8; 3]); // flags
    mvhd.extend_from_slice(&0u32.to_be_bytes()); // creation_time
    mvhd.extend_from_slice(&0u32.to_be_bytes()); // modification_time
    mvhd.extend_from_slice(&timescale.to_be_bytes());
    mvhd.extend_from_slice(&duration_units.to_be_bytes());
    mvhd.resize(108, 0);

    let mut moov = Vec::new();
    moov.extend_from_slice(&((8 + mvhd.len()) as u32).to_be_bytes());
    moov.extend_from_slice(b"moov");
    moov.extend_from_slice(&mvhd);

    let mut ftyp = Vec::new();
    ftyp.extend_from_slice(&20u32.to_be_bytes());
    ftyp.extend_from_slice(b"ftyp");
    ftyp.extend_from_slice(b"isom");
    ftyp.extend_from_slice(&0u32.to_be_bytes());
    ftyp.extend_from_slice(b"isom");

    let mut out = Vec::with_capacity(ftyp.len() + moov.len());
    out.extend_from_slice(&ftyp);
    out.extend_from_slice(&moov);
    out
}

/// Render a full frame preserving every `ClippedShape.clip_rect` for strict clip-aware
/// layout-floor assertions (verifying real visual visibility, never raw text presence alone).
fn render_clipped_shapes(
    app: &mut App,
    ctx: &egui::Context,
    size: egui::Vec2,
    events: Vec<egui::Event>,
) -> Vec<(Rect, egui::Shape)> {
    let input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
        events,
        ..Default::default()
    };
    let mut host = eframe::Frame::_new_kittest();
    let mut out = ctx.run_ui(input, |ui| eframe::App::ui(app, ui, &mut host));
    out.textures_delta.clear();
    let mut items = Vec::new();
    fn walk(clip: Rect, shape: &egui::Shape, out: &mut Vec<(Rect, egui::Shape)>) {
        match shape {
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(clip, s, out)),
            other => out.push((clip, other.clone())),
        }
    }
    for cs in &out.shapes {
        walk(cs.clip_rect, &cs.shape, &mut items);
    }
    items
}

fn click_clipped(
    app: &mut App,
    ctx: &egui::Context,
    size: egui::Vec2,
    pos: egui::Pos2,
) -> Vec<(Rect, egui::Shape)> {
    let _ = render_clipped_shapes(app, ctx, size, vec![egui::Event::PointerMoved(pos)]);
    let _ = render_clipped_shapes(
        app,
        ctx,
        size,
        vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    let _ = render_clipped_shapes(
        app,
        ctx,
        size,
        vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    render_clipped_shapes(app, ctx, size, Vec::new())
}

fn clipped_texts(items: &[(Rect, egui::Shape)]) -> Vec<(String, Rect, Rect)> {
    items
        .iter()
        .filter_map(|(clip, s)| match s {
            egui::Shape::Text(t) => Some((
                t.galley.text().to_owned(),
                Rect::from_min_size(t.pos, t.galley.size()),
                *clip,
            )),
            _ => None,
        })
        .collect()
}

/// Write a rich combat log with a 3-round partial Solo Shuffle (`partial_strip` active!),
/// 6 distinct Arena specs, >= 5 casts around a lethal death at 1:12 with Aspect of the Turtle
/// ready (producing a `DeathWindow` mistake + `0.00s` highlighted death cast with `READY` badge),
/// plus an earlier Opportunity kick and unused cooldown (`cd.unused`) for Track B E2E checks.
fn write_rich_track_b_log(logs_dir: &Path) {
    let mut lines = vec![
        "12/14/2026 16:19:40.000-8  COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7,PROJECT_ID,1".to_string(),
    ];
    let rounds = [
        (
            "12/14/2026 16:19:45.676-8",
            "12/14/2026 16:21:15.676-8",
            false,
            false,
        ),
        (
            "12/14/2026 16:22:35.013-8",
            "12/14/2026 16:23:47.013-8",
            true,
            false,
        ),
        (
            "12/14/2026 16:25:11.101-8",
            "12/14/2026 16:26:41.101-8",
            false,
            true,
        ),
    ];
    for (start_ts, end_ts, owner_dies_rich, is_last) in rounds {
        lines.push(format!(
            "{start_ts}  ARENA_MATCH_START,1911,42,Rated Solo Shuffle,0"
        ));
        lines.push(combatant_line(start_ts, "Player-0", 0, 254)); // Marksmanship Hunter (owner)
        lines.push(combatant_line(start_ts, "Player-1", 0, 256)); // Discipline Priest
        lines.push(combatant_line(start_ts, "Player-2", 0, 71)); // Arms Warrior
        lines.push(combatant_line(start_ts, "Player-3", 1, 63)); // Fire Mage
        lines.push(combatant_line(start_ts, "Player-4", 1, 261)); // Subtlety Rogue
        lines.push(combatant_line(start_ts, "Player-5", 1, 65)); // Holy Paladin
        lines.push(format!(
            "{start_ts}  SPELL_CAST_SUCCESS,Player-0,\"Owner\",0x511,0x0,Player-3,\"Mage\",0x548,0x0,19434,\"Aimed Shot\",0x1,Player-0,0000000000000000,100000,100000,0,0,0,0,0,0,0,0.0,0.0,1911,0.0,1"
        ));
        if owner_dies_rich {
            // Early combat engagement at t = 1.0 s makes active_ms = 71 s (>= 60 s) so genuine
            // `cd.unused` (Freezing Trap / Trueshot unused all round) fires deterministically!
            lines.push("12/14/2026 16:22:36.013-8  SPELL_DAMAGE,Player-0,\"Owner\",0x511,0x0,Player-3,\"Mage\",0x548,0x0,19434,\"Aimed Shot\",0x1,Player-3,0000000000000000,88000,100000,0,0,0,0,0,0,0,0,0,0,10.00,10.00,1911,0.0,100,12000,12000,-1,1,0,0,0,nil,nil,nil,ST".into());
            // Earlier Opportunity kick miss at t = 20.0 s for CriticalHigh filter parity checks.
            lines.push("12/14/2026 16:22:55.013-8  SPELL_CAST_SUCCESS,Player-0,\"Owner\",0x511,0x0,Player-3,\"Mage\",0x548,0x0,147362,\"Counter Shot\",0x1".into());
            // Multiple casts around the death at 16:23:47.013-8 (72.0 s into Round 2) with exact
            // 17-field advanced combat log layout and >= 1.5 s reaction window so D1 Aspect of the Turtle
            // fires and Casts Around has >= 5 realistic rows with 0.00s death hit and protected READY badge.
            lines.push("12/14/2026 16:23:44.600-8  SPELL_CAST_SUCCESS,Player-4,\"Rogue\",0x548,0x0,Player-0,\"Owner\",0x511,0x0,185313,\"Shadow Dance\",0x1".into());
            lines.push("12/14/2026 16:23:45.200-8  SPELL_CAST_SUCCESS,Player-3,\"Mage\",0x548,0x0,Player-0,\"Owner\",0x511,0x0,190319,\"Combustion\",0x4".into());
            lines.push("12/14/2026 16:23:45.500-8  SPELL_CAST_SUCCESS,Player-3,\"Mage\",0x548,0x0,Player-0,\"Owner\",0x511,0x0,11366,\"Pyroblast\",0x4".into());
            lines.push("12/14/2026 16:23:45.500-8  SPELL_DAMAGE,Player-3,\"Mage\",0x548,0x0,Player-0,\"Owner\",0x511,0x0,11366,\"Pyroblast\",0x4,Player-0,0000000000000000,45000,100000,0,0,0,0,0,0,0,0,0,0,10.00,10.00,1911,0.0,100,55000,55000,-1,4,0,0,0,nil,nil,nil,ST".into());
            lines.push("12/14/2026 16:23:46.100-8  SPELL_CAST_SUCCESS,Player-1,\"Priest\",0x512,0x0,Player-0,\"Owner\",0x511,0x0,47540,\"Penance\",0x2".into());
            lines.push("12/14/2026 16:23:46.600-8  SPELL_CAST_SUCCESS,Player-3,\"Mage\",0x548,0x0,Player-0,\"Owner\",0x511,0x0,108853,\"Fire Blast\",0x4".into());
            lines.push("12/14/2026 16:23:47.013-8  SPELL_CAST_SUCCESS,Player-4,\"Rogue\",0x548,0x0,Player-0,\"Owner\",0x511,0x0,196819,\"Eviscerate\",0x1".into());
            lines.push("12/14/2026 16:23:47.013-8  SPELL_DAMAGE,Player-4,\"Rogue\",0x548,0x0,Player-0,\"Owner\",0x511,0x0,196819,\"Eviscerate\",0x1,Player-0,0000000000000000,0,100000,0,0,0,0,0,0,0,0,0,0,10.00,10.00,1911,0.0,100,50000,50000,5000,1,0,0,0,nil,nil,nil,ST".into());
            lines.push(format!(
                "{end_ts}  UNIT_DIED,0000000000000000,nil,0x80000000,0x80000000,Player-0,\"Owner\",0x511,0x0,0"
            ));
        } else {
            lines.push(format!(
                "{end_ts}  UNIT_DIED,0000000000000000,nil,0x80000000,0x80000000,Player-3,\"Mage\",0x548,0x0,0"
            ));
        }
        if is_last {
            lines.push(format!("{end_ts}  ARENA_MATCH_END,0,90,2200,2205"));
        }
    }
    fs::write(
        logs_dir.join("WoWCombatLog-121426_161940.txt"),
        lines.join("\r\n") + "\r\n",
    )
    .unwrap();
}

#[test]
fn t07_clip_aware_layout_floors_and_whitespace_ceilings_1180_and_1440() {
    let root = DirGuard(temp_dir("t07-floors"));
    let data = root.0.join("data");
    let logs = root.0.join("logs");
    let replays = root.0.join("replays");
    fs::create_dir_all(&data).unwrap();
    fs::create_dir_all(&logs).unwrap();
    fs::create_dir_all(&replays).unwrap();

    write_rich_track_b_log(&logs);
    let mp4 = replays.join("2026-12-14_16-22-35_-_Solo_Shuffle.mp4");
    fs::write(&mp4, build_valid_mp4(360_000)).unwrap();
    fs::write(
        replays.join("2026-12-14_16-22-35_-_Solo_Shuffle.json"),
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

    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = App::new(
        &cc,
        Args {
            data_dir: Some(data.clone()),
            logs: Some(logs.clone()),
            replays: Some(replays.clone()),
            no_detect: true,
            ..Default::default()
        },
        data.clone(),
        Instant::now(),
    );
    app.set_resolved_backend_for_test(Some(Ok(ResolvedBackend::Mpv(PathBuf::from(
        "mock-mpv.exe",
    )))));
    // Worst-case top logger banner active simultaneously with partial_strip AND matched replay!
    app.logger.addons_dir = Some(root.0.join("AddOns"));
    app.logger.status = AddonStatus::NotInstalled;
    wait_ready(&mut app);

    let shuffle_idx = app
        .report
        .matches
        .iter()
        .position(|m| m.bracket == engine::Bracket::Shuffle)
        .expect("partial shuffle match must import");
    app.open_round(shuffle_idx, 1); // Round 2: owner lethal death with Turtle ready + 6 players + >= 5 casts
    let _ = wait_frame_ready(&mut app, &ctx, vec2(1180.0, 720.0));

    // Confirm worst-case banners + matched replay + DeathWindow mistake active simultaneously.
    for size in [vec2(1180.0, 720.0), vec2(1440.0, 900.0)] {
        let _ = render_clipped_shapes(&mut app, &ctx, size, Vec::new());
        let clipped = render_clipped_shapes(&mut app, &ctx, size, Vec::new());
        let texts = clipped_texts(&clipped);
        let full_text: String = texts
            .iter()
            .map(|(s, _, _)| s.as_str())
            .collect::<Vec<_>>()
            .join("\n");

        assert!(
            full_text.contains("3 of 6 rounds logged"),
            "partial_strip must be visible at {size:?}"
        );
        assert!(
            full_text.contains("Install NemPvPLogger") || full_text.contains("NemPvPLogger"),
            "worst-case logger banner must be visible at {size:?}"
        );
        assert!(
            full_text.contains("▶ Watch mistake"),
            "matched replay Verdict dock must be visible at {size:?}"
        );

        // 1. Verdict strip height <= 100 px (measured from the painted Verdict card border enclosing `▶ Watch mistake`).
        let watch_rect = texts
            .iter()
            .find(|(s, _, _)| s.contains("▶ Watch mistake"))
            .map(|(_, r, _)| *r)
            .expect("▶ Watch mistake button rect");
        let verdict_card = clipped
            .iter()
            .filter_map(|(_, s)| match s {
                egui::Shape::Rect(rs)
                    if rs.fill == theme::SURFACE
                        && rs.rect.contains(watch_rect.center())
                        && rs.rect.width() > 400.0 =>
                {
                    Some(rs.rect)
                }
                _ => None,
            })
            .min_by(|a, b| a.height().total_cmp(&b.height()))
            .expect("verdict_strip SURFACE card rect");
        assert!(
            verdict_card.height() <= 100.5,
            "verdict_strip height must be <= 100 px at {size:?}, got {:.1} px",
            verdict_card.height()
        );

        // 2. All 6 Arena State units lie completely inside their `ClippedShape.clip_rect` AND `arena_card` bounds.
        let arena_heading = texts
            .iter()
            .find(|(s, _, _)| s.starts_with("ARENA STATE"))
            .map(|(_, r, _)| *r)
            .expect("ARENA STATE heading");
        let arena_card = clipped
            .iter()
            .filter_map(|(_, s)| match s {
                egui::Shape::Rect(rs)
                    if rs.fill == theme::SURFACE
                        && rs.rect.contains(arena_heading.center())
                        && rs.rect.height() > 120.0 =>
                {
                    Some(rs.rect)
                }
                _ => None,
            })
            .min_by(|a, b| a.area().total_cmp(&b.area()))
            .expect("arena_card SURFACE rect");

        let expected_units = ["MM Hunter", "Disc", "Arms", "Fire", "Sub", "Holy"];
        let mut unclipped_units = 0usize;
        for unit in expected_units {
            let found = texts.iter().find(|(s, r, clip)| {
                s.contains(unit)
                    && arena_card.contains(r.center())
                    && r.top() >= clip.top() - 0.5
                    && r.bottom() <= clip.bottom() + 0.5
                    && r.top() >= arena_card.top() - 0.5
                    && r.bottom() <= arena_card.bottom() + 0.5
            });
            assert!(
                found.is_some(),
                "Arena State unit `{unit}` clipped or missing inside arena_card {arena_card:?} at {size:?}"
            );
            unclipped_units += 1;
        }
        assert_eq!(
            unclipped_units, 6,
            "all 6 Arena State units must be unclipped at {size:?}"
        );

        // 3. Casts Around renders >= 3 full rows (>= 87 px viewport) strictly inside `clip_rect`
        // above `YOUR KEY COOLDOWNS`, including `0.00s` with protected `READY` badge!
        let casts_heading = texts
            .iter()
            .find(|(s, _, _)| s.starts_with("CASTS AROUND"))
            .map(|(_, r, _)| *r)
            .expect("CASTS AROUND heading");
        let casts_card = clipped
            .iter()
            .filter_map(|(_, s)| match s {
                egui::Shape::Rect(rs)
                    if rs.fill == theme::SURFACE
                        && rs.rect.contains(casts_heading.center())
                        && rs.rect.height() > 120.0 =>
                {
                    Some(rs.rect)
                }
                _ => None,
            })
            .min_by(|a, b| a.area().total_cmp(&b.area()))
            .expect("casts_card SURFACE rect");
        let cds_heading = texts
            .iter()
            .find(|(s, _, _)| s.starts_with("YOUR KEY COOLDOWNS"))
            .map(|(_, r, _)| *r)
            .expect("YOUR KEY COOLDOWNS heading");
        let casts_viewport_h = cds_heading.top() - casts_heading.bottom();
        assert!(
            casts_viewport_h >= 87.0,
            "Casts Around viewport above YOUR KEY COOLDOWNS must be >= 87 px at {size:?}, got {casts_viewport_h:.1} px"
        );

        let visible_cast_offsets: Vec<(&str, Rect, Rect)> = texts
            .iter()
            .filter(|(s, r, clip)| {
                (s.ends_with('s')
                    && (s.starts_with('−')
                        || s.starts_with('-')
                        || s.starts_with('+')
                        || s == "0.00s"))
                    && casts_card.contains(r.center())
                    && r.bottom() <= cds_heading.top() + 1.0
                    && r.top() >= clip.top() - 0.5
                    && r.bottom() <= clip.bottom() + 0.5
            })
            .map(|(s, r, c)| (s.as_str(), *r, *c))
            .collect();
        let all_casts_card_texts: Vec<&str> = texts
            .iter()
            .filter(|(_, r, _)| casts_card.contains(r.center()))
            .map(|(s, _, _)| s.as_str())
            .collect();
        assert!(
            visible_cast_offsets.len() >= 3,
            "Casts Around must render >= 3 unclipped rows at {size:?}, got {}: {visible_cast_offsets:?}; all casts_card texts={all_casts_card_texts:?}",
            visible_cast_offsets.len()
        );
        assert!(
            visible_cast_offsets.iter().any(|(s, _, _)| *s == "0.00s"),
            "0.00s death cast must be visible without scrolling at {size:?}: {visible_cast_offsets:?}"
        );
        let ready_badge_visible = texts.iter().any(|(s, r, clip)| {
            s.contains("READY")
                && casts_card.contains(r.center())
                && r.bottom() <= cds_heading.top() + 1.0
                && r.top() >= clip.top() - 0.5
                && r.bottom() <= clip.bottom() + 0.5
        });
        assert!(
            ready_badge_visible,
            "protected READY badge on 0.00s death cast must be unclipped at {size:?}"
        );
    }

    // 4. 1440x900 Review sync dock unoccupied horizontal gap <= 240 px (BOTH mpv AND ffplay!).
    for (backend_name, backend) in [
        ("mpv", ResolvedBackend::Mpv(PathBuf::from("mock-mpv.exe"))),
        (
            "ffplay",
            ResolvedBackend::Ffplay(PathBuf::from("mock-ffplay.exe")),
        ),
    ] {
        app.set_resolved_backend_for_test(Some(Ok(backend)));
        let _ = render_clipped_shapes(&mut app, &ctx, vec2(1440.0, 900.0), Vec::new());
        let clipped = render_clipped_shapes(&mut app, &ctx, vec2(1440.0, 900.0), Vec::new());
        let texts = clipped_texts(&clipped);
        let watch_rect = texts
            .iter()
            .find(|(s, _, _)| s.contains("▶ Watch mistake"))
            .map(|(_, r, _)| *r)
            .expect("watch rect");
        let sync_rect = texts
            .iter()
            .find(|(s, _, _)| s.starts_with("Sync "))
            .map(|(_, r, _)| *r)
            .expect("sync rect");
        // Collect every painted text/rect span inside the Verdict dock band between Watch and Sync.
        let mut dock_spans: Vec<(f32, f32)> = texts
            .iter()
            .filter(|(_, r, _)| {
                (r.center().y - watch_rect.center().y).abs() < 12.0
                    && r.left() >= watch_rect.left() - 20.0
                    && r.right() <= sync_rect.right() + 20.0
            })
            .map(|(_, r, _)| (r.left(), r.right()))
            .collect();
        for (_, shape) in &clipped {
            if let egui::Shape::Rect(rs) = shape
                && (rs.rect.center().y - watch_rect.center().y).abs() < 10.0
                && rs.rect.height() <= 28.0
                && rs.rect.width() < 260.0
                && rs.rect.left() >= watch_rect.left() - 20.0
                && rs.rect.right() <= sync_rect.right() + 20.0
            {
                dock_spans.push((rs.rect.left(), rs.rect.right()));
            }
        }
        dock_spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut max_gap = 0.0f32;
        let mut cur_right = dock_spans.first().map_or(watch_rect.right(), |s| s.1);
        for (l, r) in dock_spans.into_iter().skip(1) {
            if l > cur_right {
                max_gap = max_gap.max(l - cur_right);
            }
            cur_right = cur_right.max(r);
        }
        assert!(
            max_gap <= 240.0,
            "1440x900 Review dock unoccupied horizontal gap for {backend_name} must be <= 240 px, got {max_gap:.1} px"
        );
    }

    // 5. 1440x900 Trends `Recent Matches` unoccupied horizontal gap <= 160 px.
    app.page = Page::Trends;
    let _ = render_clipped_shapes(&mut app, &ctx, vec2(1440.0, 900.0), Vec::new());
    let trends_clipped = render_clipped_shapes(&mut app, &ctx, vec2(1440.0, 900.0), Vec::new());
    let trends_texts = clipped_texts(&trends_clipped);
    let recent_hdr = trends_texts
        .iter()
        .find(|(s, _, _)| s.contains("RECENT MATCHES"))
        .map(|(_, r, _)| *r)
        .expect("RECENT MATCHES heading");
    let first_tile_left = trends_clipped
        .iter()
        .filter_map(|(_, s)| match s {
            egui::Shape::Rect(rs)
                if rs.fill == theme::WELL
                    && rs.rect.width() >= 90.0
                    && rs.rect.height() >= 20.0
                    && rs.rect.height() <= 32.0
                    && (rs.rect.center().y - (recent_hdr.center().y + 10.0)).abs() < 24.0
                    && rs.rect.left() > recent_hdr.right() =>
            {
                Some(rs.rect.left())
            }
            _ => None,
        })
        .min_by(|a, b| a.total_cmp(b))
        .expect("first Recent Matches tile rect");
    let trends_gap = first_tile_left - recent_hdr.right();
    assert!(
        trends_gap <= 160.0,
        "1440x900 Trends Recent Matches horizontal gap must be <= 160 px, got {trends_gap:.1} px"
    );

    app.release_background_workers();
}

#[test]
fn t07_sync_controls_live_watch_chips_popover_calibration_and_navigation() {
    let root = DirGuard(temp_dir("t07-sync-e2e"));
    let data = root.0.join("data");
    let logs = root.0.join("logs");
    let replays = root.0.join("replays");
    fs::create_dir_all(&data).unwrap();
    fs::create_dir_all(&logs).unwrap();
    fs::create_dir_all(&replays).unwrap();

    write_rich_track_b_log(&logs);
    let mp4_shuffle = replays.join("2026-12-14_16-22-35_-_Solo_Shuffle.mp4");
    // Valid 360 s MP4 initially.
    fs::write(&mp4_shuffle, build_valid_mp4(360_000)).unwrap();
    fs::write(
        replays.join("2026-12-14_16-22-35_-_Solo_Shuffle.json"),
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

    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = App::new(
        &cc,
        Args {
            data_dir: Some(data.clone()),
            logs: Some(logs.clone()),
            replays: Some(replays.clone()),
            no_detect: true,
            page: Some("settings".into()),
            tab: Some("replays".into()),
            ..Default::default()
        },
        data.clone(),
        Instant::now(),
    );
    let launcher = Arc::new(MockProcessLauncher::new());
    app.set_launcher_for_test(launcher.clone());
    app.set_resolved_backend_for_test(Some(Ok(ResolvedBackend::Mpv(PathBuf::from(
        "mock-mpv.exe",
    )))));
    wait_ready(&mut app);

    // 1. `--page settings --tab replays` renders Local Replays directly on frame 1.
    assert_eq!(app.page, Page::Settings);
    assert_eq!(app.settings_tab, SettingsTab::Replays);
    let f1_settings = frame(&mut app, &ctx, vec2(1440.0, 900.0));
    assert!(f1_settings.contains("Local Replays (WarcraftRecorder)"));

    // 2. Clicking Matches `▶` replay badge opens Review directly on that match.
    app.page = Page::Matches;
    let _ = render_clipped_shapes(&mut app, &ctx, vec2(1440.0, 900.0), Vec::new());
    let m_clipped = render_clipped_shapes(&mut app, &ctx, vec2(1440.0, 900.0), Vec::new());
    let badge_center = m_clipped
        .iter()
        .find_map(|(_, s)| match s {
            egui::Shape::Path(path) if path.fill == theme::INFO && path.points.len() == 3 => {
                Some(Rect::from_points(&path.points).center())
            }
            _ => None,
        })
        .expect("Matches ▶ replay badge triangle");
    let _ = click_clipped(&mut app, &ctx, vec2(1440.0, 900.0), badge_center);
    assert_eq!(
        app.page,
        Page::Review,
        "clicking Matches ▶ replay badge must open Review directly"
    );
    assert_eq!(
        app.round, 1,
        "clicking partial Shuffle ▶ badge opens first covered round (R2)"
    );

    // 3. DeathWindow applies >= 5 s lead-in (`-5s`) even when `replay_lead_in_secs == 3`,
    //    and Mistake card `▶` Watch chip launches `MockProcessLauncher` for both `mpv` and `ffplay`.
    let _ = wait_frame_ready(&mut app, &ctx, vec2(1440.0, 900.0));
    let rev_clipped = render_clipped_shapes(&mut app, &ctx, vec2(1440.0, 900.0), Vec::new());
    let rev_texts = clipped_texts(&rev_clipped);
    assert!(
        rev_texts
            .iter()
            .any(|(s, _, _)| s.contains("(-5s)") && s.contains("Video 01:12")),
        "DeathWindow must display exact 01:12 and >= 5 s lead-in (-5s)"
    );
    let card_watch_pos = rev_texts
        .iter()
        .find(|(s, r, _)| s.starts_with("▶ ") && !s.contains("Watch") && r.left() < 360.0)
        .map(|(_, r, _)| r.center())
        .expect("Mistake card ▶ Watch chip");
    let _ = click_clipped(&mut app, &ctx, vec2(1440.0, 900.0), card_watch_pos);
    let calls_mpv = launcher.calls();
    assert_eq!(calls_mpv.len(), 1);
    assert_eq!(calls_mpv[0].0, PathBuf::from("mock-mpv.exe"));
    assert!(
        !calls_mpv[0].1.iter().any(|a| a == "--pause"),
        "Mistake card ▶ click must launch mpv with PlayMode::Play (no --pause)"
    );
    // Exact launch timestamp: round_base_ms(13) + at_ms(72_000) - death_lead_in(5_000) = 67_013 ms -> 67.013
    assert!(
        calls_mpv[0].1.iter().any(|a| a == "--start=67.013"),
        "Mistake card ▶ mpv launch must pass exact --start=67.013, got: {:?}",
        calls_mpv[0].1
    );

    // Switch to ffplay and click Mistake card ▶ Watch chip -> launches ffplay with exact `-ss 67.013`.
    app.set_resolved_backend_for_test(Some(Ok(ResolvedBackend::Ffplay(PathBuf::from(
        "mock-ffplay.exe",
    )))));
    let _ = click_clipped(&mut app, &ctx, vec2(1440.0, 900.0), card_watch_pos);
    let calls_ff = launcher.calls();
    assert_eq!(calls_ff.len(), 2);
    assert_eq!(calls_ff[1].0, PathBuf::from("mock-ffplay.exe"));
    let ss_idx = calls_ff[1]
        .1
        .iter()
        .position(|a| a == "-ss")
        .expect("ffplay must receive -ss flag");
    assert_eq!(
        calls_ff[1].1.get(ss_idx + 1).map(String::as_str),
        Some("67.013"),
        "Mistake card ▶ ffplay launch must pass exact -ss 67.013, got: {:?}",
        calls_ff[1].1
    );

    // 4. Verdict speed (`0.5x`, `0.75x`, `1x`) and `Loop L` controls dispatch exact IPC & persist settings.
    app.set_resolved_backend_for_test(Some(Ok(ResolvedBackend::Mpv(PathBuf::from(
        "mock-mpv.exe",
    )))));
    app.set_live_video_state_for_test(Some(LiveVideoState {
        video_path: mp4_shuffle.clone(),
        pos_ms: 72_513,
        paused: false,
        connected: true,
        mapped_round: Some((1, 72_000)),
        updated_at: Instant::now(),
    }));
    let live_clipped = render_clipped_shapes(&mut app, &ctx, vec2(1440.0, 900.0), Vec::new());
    let live_texts = clipped_texts(&live_clipped);
    let watch_dock_y = live_texts
        .iter()
        .find(|(s, _, _)| s.contains("Watch mistake"))
        .map(|(_, r, _)| r.center().y)
        .expect("Watch mistake dock row y");
    for (label, expected_speed, expected_ipc) in [
        (
            "0.5x",
            ReplaySpeed::Half,
            "{\"command\":[\"set_property\",\"speed\",0.5]}\n",
        ),
        (
            "0.75x",
            ReplaySpeed::ThreeQuarter,
            "{\"command\":[\"set_property\",\"speed\",0.75]}\n",
        ),
        (
            "1x",
            ReplaySpeed::Normal,
            "{\"command\":[\"set_property\",\"speed\",1.0]}\n",
        ),
    ] {
        let ipc_before = app.recorded_ipc_commands_for_test().len();
        let sp_pos = live_texts
            .iter()
            .find(|(s, r, _)| s == label && (r.center().y - watch_dock_y).abs() < 16.0)
            .map(|(_, r, _)| r.center())
            .unwrap_or_else(|| panic!("{label} speed pill in Verdict dock"));
        let _ = click_clipped(&mut app, &ctx, vec2(1440.0, 900.0), sp_pos);
        assert_eq!(app.replay_speed, expected_speed);
        assert_eq!(Settings::load(&data).unwrap().replay_speed, expected_speed);
        let dispatched = &app.recorded_ipc_commands_for_test()[ipc_before..];
        assert!(
            dispatched.iter().any(|c| c == expected_ipc),
            "clicking {label} must dispatch `{expected_ipc}`, got: {dispatched:?}"
        );
    }

    let ipc_before_loop = app.recorded_ipc_commands_for_test().len();
    let loop_pos = live_texts
        .iter()
        .find(|(s, _, _)| s == "Loop L")
        .map(|(_, r, _)| r.center())
        .expect("Loop L button");
    let _ = click_clipped(&mut app, &ctx, vec2(1440.0, 900.0), loop_pos);
    assert!(app.replay_loop_mistake);
    assert!(Settings::load(&data).unwrap().replay_loop_mistake);
    let loop_cmds = &app.recorded_ipc_commands_for_test()[ipc_before_loop..];
    assert!(
        loop_cmds
            .iter()
            .any(|c| c.contains("\"ab-loop-a\"") && !c.contains("\"no\""))
            && loop_cmds
                .iter()
                .any(|c| c.contains("\"ab-loop-b\"") && !c.contains("\"no\"")),
        "clicking Loop L must dispatch numeric ab-loop-a and ab-loop-b IPC commands: {loop_cmds:?}"
    );

    // 5. `Sync ▾` popover: explicit `Gate is here` & `Mistake is here` both save exact calibrated offsets,
    //    inline `Pause video` renders, and ZERO mention of `"Space"` inside the popover (`shell.rs:27`).
    // Refresh live_video_state timestamp right before opening popover so parallel test CPU load
    // never trips the 500 ms unpaused freshness guard while verifying inline "Pause video" + calibration.
    app.set_live_video_state_for_test(Some(LiveVideoState {
        video_path: mp4_shuffle.clone(),
        pos_ms: 72_513,
        paused: false,
        connected: true,
        mapped_round: Some((1, 72_000)),
        updated_at: Instant::now(),
    }));
    app.open_sync_popover = true;
    let _ = render_clipped_shapes(&mut app, &ctx, vec2(1180.0, 720.0), Vec::new());
    let pop_clipped = render_clipped_shapes(&mut app, &ctx, vec2(1180.0, 720.0), Vec::new());
    let pop_texts = clipped_texts(&pop_clipped);
    assert!(pop_texts.iter().any(|(s, _, _)| s == "Video Sync"));
    assert!(
        pop_texts
            .iter()
            .any(|(s, _, _)| s.contains("Jump to Gate Open"))
    );
    assert!(pop_texts.iter().any(|(s, _, _)| s == "Gate is here"));
    assert!(pop_texts.iter().any(|(s, _, _)| s == "Mistake is here"));
    assert!(pop_texts.iter().any(|(s, _, _)| s.contains("Pause video")));
    assert!(
        !pop_texts.iter().any(|(s, _, _)| s.contains("Space")),
        "Sync popover must never promise Space hotkey while popup is open (shell.rs:27)"
    );
    // Pause right before clicking Mistake is here so calibration is immune to CPU-load jitter.
    app.set_live_video_state_for_test(Some(LiveVideoState {
        video_path: mp4_shuffle.clone(),
        pos_ms: 72_513,
        paused: true,
        connected: true,
        mapped_round: Some((1, 72_000)),
        updated_at: Instant::now(),
    }));
    let mistake_here_pos = pop_texts
        .iter()
        .find(|(s, _, _)| s == "Mistake is here")
        .map(|(_, r, _)| r.center())
        .expect("Mistake is here button");
    let _ = click_clipped(&mut app, &ctx, vec2(1180.0, 720.0), mistake_here_pos);
    assert_eq!(
        app.replay_offset_for_stem("2026-12-14_16-22-35_-_solo_shuffle"),
        500,
        "Mistake is here calibration must compute +500 ms offset (72513 - 72013)"
    );
    assert_eq!(
        Settings::load(&data)
            .unwrap()
            .replay_offsets
            .get("2026-12-14_16-22-35_-_solo_shuffle"),
        Some(&500)
    );

    // Click `Gate is here` inside the Sync popover with live pos_ms = 1_213 (round_base_ms = 13 -> +1_200 ms).
    app.set_live_video_state_for_test(Some(LiveVideoState {
        video_path: mp4_shuffle.clone(),
        pos_ms: 1_213,
        paused: true,
        connected: true,
        mapped_round: Some((1, 1_200)),
        updated_at: Instant::now(),
    }));
    app.open_sync_popover = true;
    let _ = render_clipped_shapes(&mut app, &ctx, vec2(1180.0, 720.0), Vec::new());
    let pop_gate_clipped = render_clipped_shapes(&mut app, &ctx, vec2(1180.0, 720.0), Vec::new());
    let pop_gate_texts = clipped_texts(&pop_gate_clipped);
    let gate_here_pos = pop_gate_texts
        .iter()
        .find(|(s, _, _)| s == "Gate is here")
        .map(|(_, r, _)| r.center())
        .expect("Gate is here button");
    let _ = click_clipped(&mut app, &ctx, vec2(1180.0, 720.0), gate_here_pos);
    assert_eq!(
        app.replay_offset_for_stem("2026-12-14_16-22-35_-_solo_shuffle"),
        1_200,
        "Gate is here calibration must compute +1200 ms offset (1213 - 13)"
    );
    assert_eq!(
        Settings::load(&data)
            .unwrap()
            .replay_offsets
            .get("2026-12-14_16-22-35_-_solo_shuffle"),
        Some(&1_200)
    );
    // Reset offset to 0.0 s cleanly before subsequent assertions.
    app.reset_replay_offset(4.0);
    assert_eq!(
        app.replay_offset_for_stem("2026-12-14_16-22-35_-_solo_shuffle"),
        0
    );

    // 6. Genuine `cd.unused` MUST exist (never silently skipped!) and render `"Round span"` pointing to `00:00`.
    let cd_unused_mistake = {
        let m = app.current().unwrap();
        let r = &m.rounds[1];
        crate::model::mistakes(r, false)
            .into_iter()
            .find(|x| x.rule.as_deref() == Some("cd.unused"))
            .expect("cd.unused mistake must be present in E2E fixture")
    };
    app.set_review_impact_filter(ImpactFilter::All);
    app.pick_finding(1, &cd_unused_mistake, 5.0);
    let unused_txt = frame(&mut app, &ctx, vec2(1440.0, 900.0));
    assert!(
        unused_txt.contains("Round span") && unused_txt.contains("Video 00:00 (Gate 0:00)"),
        "cd.unused must render Round span pointing to Gate Open 00:00:\n{unused_txt}"
    );

    // 7. V / L / Space hotkeys under `CriticalHigh` filter parity:
    //    Round 2 contains an earlier Opportunity kick (20 s) AND Critical DeathWindow (72 s).
    //    Close Sync popover first (shell.rs:27 suppresses hotkeys while popups are open),
    //    then under CriticalHigh with cleared focus verify V/L/Space target the visible Critical
    //    mistake (67.013 s = 72.013 - 5.0 lead-in), never the hidden Opportunity mistake.
    egui::Popup::close_all(&ctx);
    app.set_review_impact_filter(ImpactFilter::CriticalHigh);
    app.focus = None;
    app.replay_loop_mistake = false;
    app.set_live_video_state_for_test(Some(LiveVideoState {
        video_path: mp4_shuffle.clone(),
        pos_ms: 10_000,
        paused: true,
        connected: true,
        mapped_round: Some((1, 10_000)),
        updated_at: Instant::now(),
    }));
    let _ = frame(&mut app, &ctx, vec2(1440.0, 900.0));
    let ipc_before_v = app.recorded_ipc_commands_for_test().len();
    press(&mut app, &ctx, Key::V);
    let v_cmds = &app.recorded_ipc_commands_for_test()[ipc_before_v..];
    assert!(
        v_cmds
            .iter()
            .any(|c| c.contains("\"seek\"") && c.contains("67.013")),
        "V hotkey under CriticalHigh must seek Critical DeathWindow (67.013), not hidden Opportunity: {v_cmds:?}"
    );
    assert!(
        v_cmds
            .iter()
            .any(|c| c == "{\"command\":[\"set_property\",\"pause\",false]}\n"),
        "V hotkey under CriticalHigh must unpause (PlayMode::Play): {v_cmds:?}"
    );

    let ipc_before_l = app.recorded_ipc_commands_for_test().len();
    press(&mut app, &ctx, Key::L);
    assert!(
        app.replay_loop_mistake,
        "L hotkey under CriticalHigh must toggle loop on"
    );
    let l_cmds = &app.recorded_ipc_commands_for_test()[ipc_before_l..];
    assert!(
        l_cmds
            .iter()
            .any(|c| c.contains("\"ab-loop-a\"") && c.contains("67.013")),
        "L hotkey under CriticalHigh must arm ab-loop-a at Critical mistake 67.013: {l_cmds:?}"
    );
    let ipc_before_space = app.recorded_ipc_commands_for_test().len();
    press(&mut app, &ctx, Key::Space);
    let space_cmds = &app.recorded_ipc_commands_for_test()[ipc_before_space..];
    assert_eq!(
        space_cmds,
        &["{\"command\":[\"cycle\",\"pause\"]}\n"],
        "Space hotkey under CriticalHigh must toggle mpv pause via IPC"
    );

    // 7b. F1 rendered UI proof: clicking an Event row `▶` Watch chip on the Events tab
    //     must NOT arm ab-loop-a/b, must NOT write last_watched_anchor, and must NOT allow
    //     "Mistake is here" to save an offset.
    app.tab = crate::app::ReviewTab::Events;
    app.last_watched_anchor = None;
    app.focus = None;
    app.replay_loop_mistake = true;
    app.set_review_impact_filter(ImpactFilter::CriticalHigh);
    let ev_clipped = render_clipped_shapes(&mut app, &ctx, vec2(1440.0, 900.0), Vec::new());
    let ev_texts = clipped_texts(&ev_clipped);
    let ev_watch_pos = ev_texts
        .iter()
        .find(|(s, r, _)| s.starts_with("▶ 00:20") && r.left() < 360.0)
        .map(|(_, r, _)| r.center())
        .expect("Events tab ▶ 00:20 Watch chip for Counter Shot");
    let ipc_before_ev = app.recorded_ipc_commands_for_test().len();
    let _ = click_clipped(&mut app, &ctx, vec2(1440.0, 900.0), ev_watch_pos);
    let ev_cmds = &app.recorded_ipc_commands_for_test()[ipc_before_ev..];
    assert!(
        !ev_cmds
            .iter()
            .any(|c| c.contains("\"ab-loop-a\"") && !c.contains("\"no\"")),
        "F1 UI: Events tab ▶ click must NOT arm numeric ab-loop-a: {ev_cmds:?}"
    );
    assert!(
        app.last_watched_anchor.is_none(),
        "F1 UI: Events tab ▶ click must NOT write last_watched_anchor"
    );
    assert!(
        !app.calibrate_replay_from_mistake(6.0),
        "F1 UI: Mistake is here must reject after non-mistake Events tab ▶ click"
    );
    app.tab = crate::app::ReviewTab::Mistakes;

    // 8. Truncated MP4 (`AfterRecordingEnd`) disables Watch, renders `"Past video end"`,
    //    and triggers ZERO launcher calls on Watch button click or V hotkey.
    app.set_live_video_state_for_test(None);
    fs::write(&mp4_shuffle, build_valid_mp4(40_000)).unwrap(); // 40 s < 72 s death!
    app.rescan_replays();
    wait_ready(&mut app);
    // Use ffplay backend so a playable target would genuinely invoke MockProcessLauncher
    // (never absorbed by an existing mock mpv child IPC bridge).
    app.set_resolved_backend_for_test(Some(Ok(ResolvedBackend::Ffplay(PathBuf::from(
        "mock-ffplay.exe",
    )))));
    app.focus = None; // Focus back on primary DeathWindow mistake at 72 s.
    let trunc_clipped = render_clipped_shapes(&mut app, &ctx, vec2(1440.0, 900.0), Vec::new());
    let trunc_texts = clipped_texts(&trunc_clipped);
    assert!(
        trunc_texts
            .iter()
            .any(|(s, _, _)| s.contains("Past video end")),
        "truncated MP4 shorter than mistake timestamp must render Past video end"
    );
    let calls_before_oob = launcher.calls().len();
    let disabled_watch_pos = trunc_texts
        .iter()
        .find(|(s, _, _)| s.contains("Watch mistake"))
        .map(|(_, r, _)| r.center())
        .expect("disabled Watch mistake button rect");
    let _ = click_clipped(&mut app, &ctx, vec2(1440.0, 900.0), disabled_watch_pos);
    assert_eq!(
        launcher.calls().len(),
        calls_before_oob,
        "clicking disabled Watch mistake on AfterRecordingEnd must trigger ZERO launches"
    );
    app.toast = None;
    press(&mut app, &ctx, Key::V);
    assert_eq!(
        launcher.calls().len(),
        calls_before_oob,
        "V hotkey on AfterRecordingEnd must trigger ZERO launches"
    );
    assert_eq!(
        app.toast.as_ref().map(|t| t.kind),
        Some(ToastKind::Warning),
        "V hotkey on AfterRecordingEnd must emit a fresh warning toast"
    );
    assert!(
        app.toast
            .as_ref()
            .is_some_and(|t| t.text.contains("past the end")),
        "AfterRecordingEnd warning toast must explain past-the-end truncation: {:?}",
        app.toast
    );

    app.release_background_workers();
}

fn right_click_clipped(
    app: &mut App,
    ctx: &egui::Context,
    size: egui::Vec2,
    pos: egui::Pos2,
) -> Vec<(Rect, egui::Shape)> {
    let _ = render_clipped_shapes(app, ctx, size, vec![egui::Event::PointerMoved(pos)]);
    let _ = render_clipped_shapes(
        app,
        ctx,
        size,
        vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Secondary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    let _ = render_clipped_shapes(
        app,
        ctx,
        size,
        vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Secondary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    render_clipped_shapes(app, ctx, size, Vec::new())
}

fn write_native_recording_for_nagrand(recording_dir: &Path, pinned: bool) -> (PathBuf, PathBuf) {
    let stem = "2026-12-14_15-13-20_-_3v3_nagrand_native";
    let mp4 = recording_dir.join(format!("{stem}.mp4"));
    let json = recording_dir.join(format!("{stem}.json"));
    fs::write(&mp4, build_valid_mp4(123_000)).unwrap();
    let sidecar = engine::local_replays::NativeSidecar {
        schema_version: engine::local_replays::NATIVE_SIDECAR_SCHEMA_VERSION,
        source: engine::local_replays::NATIVE_SIDECAR_SOURCE.to_string(),
        category: "3v3".to_string(),
        flavour: "Retail".to_string(),
        zone_id: Some(1505),
        zone_name: Some("Nagrand Arena".to_string()),
        start: 1_797_290_000_450,
        frame0_utc_ms: 1_797_290_000_450,
        match_start_utc_ms: Some(1_797_290_000_450),
        first_round_offset_s: Some(0.0),
        duration: 123.0,
        overrun: 3.0,
        anchor_method: "frame0_qpc".to_string(),
        video: engine::local_replays::NativeSidecarVideo {
            width: 1920,
            height: 1080,
            fps: 60,
            codec: "h264".to_string(),
            encoder: "hw".to_string(),
            audio: "game_only".to_string(),
        },
        solo_shuffle_timeline: Vec::new(),
        deaths: Vec::new(),
        pinned,
        truncated_by_safety_cap: false,
        player: Some(engine::local_replays::NativeSidecarPlayer { spec_id: 254 }),
    };
    engine::local_replays::write_native_sidecar(&json, &sidecar).unwrap();
    (mp4, json)
}

#[test]
fn t07_settings_3card_layout_frame1_900px_and_mpv_states() {
    use crate::coordinators::RecordingStorageStats;
    use crate::mpv_installer::{
        InstalledMpvInfo, MpvInstallCapability, MpvInstallStatus, PINNED_MPV_ASSET, PINNED_MPV_TAG,
        mpv_install_capability_for,
    };

    let root = DirGuard(temp_dir("t07-settings-3card"));
    let data = root.0.join("data");
    let logs = root.0.join("logs");
    let replays = root.0.join("replays");
    let recordings = root.0.join("recordings");
    fs::create_dir_all(&data).unwrap();
    fs::create_dir_all(&logs).unwrap();
    fs::create_dir_all(&replays).unwrap();
    fs::create_dir_all(&recordings).unwrap();

    write_synthetic_wow_log(&logs);
    let _ = write_synthetic_replays(&replays);

    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = App::new(
        &cc,
        Args {
            data_dir: Some(data.clone()),
            logs: Some(logs.clone()),
            replays: Some(replays.clone()),
            recording_dir: Some(recordings.clone()),
            no_detect: true,
            page: Some("settings".into()),
            tab: Some("replays".into()),
            ..Default::default()
        },
        data.clone(),
        Instant::now(),
    );
    app.set_resolved_backend_for_test(Some(Ok(ResolvedBackend::Mpv(PathBuf::from(
        "mock-mpv.exe",
    )))));
    app.set_mpv_installer_status_for_test(MpvInstallStatus::Idle);
    wait_ready(&mut app);

    assert!(
        !app.recording_enabled,
        "built-in recording must default OFF"
    );
    assert_eq!(app.page, Page::Settings);
    assert_eq!(app.settings_tab, SettingsTab::Replays);

    // 1. Frame-1 visibility inside 900 px at BOTH 1180x900 and 1440x900 (C5 / G7),
    //    plus clean render at 1180x720.
    for size in [
        vec2(1180.0, 900.0),
        vec2(1440.0, 900.0),
        vec2(1180.0, 720.0),
    ] {
        let _ = render_clipped_shapes(&mut app, &ctx, size, Vec::new());
        let clipped = render_clipped_shapes(&mut app, &ctx, size, Vec::new());
        let texts = clipped_texts(&clipped);
        let full: String = texts
            .iter()
            .map(|(s, _, _)| s.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            full.contains("Built-In Recording"),
            "Card 1 missing at {size:?}"
        );
        assert!(
            full.contains("Playback Player (mpv Live Sync)"),
            "Card 2 missing at {size:?}"
        );
        assert!(
            full.contains("Local Replays (WarcraftRecorder)"),
            "Card 3 missing at {size:?}"
        );

        if size.y >= 900.0 {
            let required_in_900px = [
                "Built-In Recording",
                "Playback Player (mpv Live Sync)",
                "Active: mpv (live sync)",
                "Default playback speed (mpv)",
                "Loop mistake window by default (mpv)",
                "Local Replays (WarcraftRecorder)",
                "100% local. Reads WarcraftRecorder .mp4 + .json files read-only. Never uploads, edits, or deletes recordings.",
                "2 indexed · 2 matched · 1 skipped",
            ];
            for needle in required_in_900px {
                let visible = texts.iter().any(|(s, r, clip)| {
                    s.contains(needle)
                        && r.top() >= clip.top() - 0.5
                        && r.bottom() <= clip.bottom() + 0.5
                        && r.bottom() <= 900.0
                });
                assert!(
                    visible,
                    "C5/G7 frame-1 text `{needle}` clipped or below 900 px at {size:?}"
                );
            }
        }
    }

    // 2. Expand Card 1 and assert storage cap bar (pinned + unpinned) and cap presets render.
    app.recording_card_expanded = true;
    app.set_recording_storage_stats_for_test(RecordingStorageStats {
        total_bytes: 18 * 1024 * 1024 * 1024,
        pinned_bytes: 6 * 1024 * 1024 * 1024,
        unpinned_bytes: 12 * 1024 * 1024 * 1024,
        cap_bytes: 50 * 1024 * 1024 * 1024,
        native_count: 14,
        pinned_count: 4,
        cap_exceeded_by_pinned: false,
    });
    let exp_txt = frame(&mut app, &ctx, vec2(1440.0, 900.0));
    assert!(exp_txt.contains("Storage:"));
    assert!(exp_txt.contains("pinned") && exp_txt.contains("unpinned"));
    for preset in ["25 GB", "50 GB", "100 GB", "200 GB", "1080p60", "30 min"] {
        assert!(
            exp_txt.contains(preset),
            "expanded Card 1 missing `{preset}`"
        );
    }

    // 3. Card 2 mpv installer states (`Idle`, `Downloading`, `Verifying`, `Installed`, `Error`)
    //    plus macOS Homebrew guidance helper.
    app.recording_card_expanded = false;
    if cfg!(windows) {
        app.set_mpv_installer_status_for_test(MpvInstallStatus::Idle);
        let t_idle = frame(&mut app, &ctx, vec2(1440.0, 900.0));
        assert!(t_idle.contains("Install mpv for Live Sync"));

        app.set_mpv_installer_status_for_test(MpvInstallStatus::Downloading {
            downloaded_bytes: 10 * 1024 * 1024,
            total_bytes: Some(28_696_222),
        });
        let t_dl = frame(&mut app, &ctx, vec2(1440.0, 900.0));
        assert!(t_dl.contains("Downloading mpv v0.42.0") && t_dl.contains("Cancel"));

        app.set_mpv_installer_status_for_test(MpvInstallStatus::Verifying);
        let t_ver = frame(&mut app, &ctx, vec2(1440.0, 900.0));
        assert!(t_ver.contains("Verifying mpv v0.42.0"));

        app.set_mpv_installer_status_for_test(MpvInstallStatus::Installed(InstalledMpvInfo {
            exe_path: data.join("players").join("mpv").join("mpv.exe"),
            tag: PINNED_MPV_TAG.to_string(),
            asset: PINNED_MPV_ASSET.to_string(),
            sha256: "8dd69cbab079086765fa5d873c09513b2834b85d146c1301718a757e8c0595ef".to_string(),
            installed_at_utc_ms: 1_797_290_000_000,
        }));
        let t_inst = frame(&mut app, &ctx, vec2(1440.0, 900.0));
        assert!(t_inst.contains("Installed (v0.42.0)") && t_inst.contains("Uninstall"));

        app.set_mpv_installer_status_for_test(MpvInstallStatus::Error(
            "mpv.exe could not verify on this PC. Install Microsoft Visual C++ 2015-2022 Redistributable (x64).".into(),
        ));
        let t_err = frame(&mut app, &ctx, vec2(1440.0, 900.0));
        assert!(t_err.contains("could not verify") && t_err.contains("Retry"));
    }

    assert_eq!(
        mpv_install_capability_for(true),
        MpvInstallCapability::Supported
    );
    match mpv_install_capability_for(false) {
        MpvInstallCapability::ExternalGuidance { command, url } => {
            assert_eq!(command, "brew install mpv");
            assert!(url.starts_with("https://"));
        }
        MpvInstallCapability::Supported => panic!("non-Windows must return ExternalGuidance"),
    }

    app.release_background_workers();
}

#[test]
fn t07_top_bar_rec_pill_visibility_non_overlap_click_and_review_layout_floors() {
    use crate::recorder::{CaptureCapability, RecorderStatus};
    use crate::updater::{ReleaseInfo, UpdateStatus};

    let root = DirGuard(temp_dir("t07-rec-pill-floors"));
    let data = root.0.join("data");
    let logs = root.0.join("logs");
    let replays = root.0.join("replays");
    fs::create_dir_all(&data).unwrap();
    fs::create_dir_all(&logs).unwrap();
    fs::create_dir_all(&replays).unwrap();

    write_rich_track_b_log(&logs);
    fs::write(
        replays.join("2026-12-14_16-22-35_-_Solo_Shuffle.mp4"),
        build_valid_mp4(360_000),
    )
    .unwrap();
    fs::write(
        replays.join("2026-12-14_16-22-35_-_Solo_Shuffle.json"),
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

    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = App::new(
        &cc,
        Args {
            data_dir: Some(data.clone()),
            logs: Some(logs.clone()),
            replays: Some(replays.clone()),
            no_detect: true,
            ..Default::default()
        },
        data.clone(),
        Instant::now(),
    );
    app.set_resolved_backend_for_test(Some(Ok(ResolvedBackend::Mpv(PathBuf::from(
        "mock-mpv.exe",
    )))));
    // Worst-case top-bar Update pill + logger banner + partial_strip simultaneously!
    app.updater.status = UpdateStatus::Available(ReleaseInfo {
        version: "1.4.0".into(),
        tag: "v1.4.0".into(),
        release_url: "https://github.com/Nemreaper/Nem-PvP-Coach/releases/tag/v1.4.0".into(),
        summary: "Test release".into(),
        assets: Vec::new(),
    });
    app.logger.addons_dir = Some(root.0.join("AddOns"));
    app.logger.status = AddonStatus::NotInstalled;
    wait_ready(&mut app);

    let shuffle_idx = app
        .report
        .matches
        .iter()
        .position(|m| m.bracket == engine::Bracket::Shuffle)
        .expect("partial shuffle match");
    app.open_round(shuffle_idx, 1);
    let _ = wait_frame_ready(&mut app, &ctx, vec2(1180.0, 720.0));

    // 1. Pill MUST stay hidden when Disabled or Idle.
    for inactive in [
        RecorderStatus::Disabled,
        RecorderStatus::Idle {
            capability: CaptureCapability::Hardware {
                adapter: "Test GPU".into(),
            },
        },
    ] {
        app.set_recorder_status_for_test(inactive);
        let txt = frame(&mut app, &ctx, vec2(1180.0, 720.0));
        assert!(
            !txt.contains("ARMED") && !txt.contains("REC 0"),
            "REC/ARMED pill must remain hidden while inactive"
        );
    }

    // 2. ArmedPrep shows ARMED pill in top bar.
    app.set_recorder_status_for_test(RecorderStatus::ArmedPrep {
        started_at: Instant::now(),
        map_id: Some(1911),
    });
    let armed_txt = frame(&mut app, &ctx, vec2(1180.0, 720.0));
    assert!(
        armed_txt.contains("ARMED"),
        "ArmedPrep must render ARMED pill"
    );

    // 3. Recording shows `REC MM:SS` pill with ZERO horizontal overlap at 1180x720 AND preserves
    //    every v1.3.0 clip-aware Review layout floor at 1180x720 & 1440x900 (G8).
    app.set_recorder_status_for_test(RecorderStatus::Recording {
        started_at: Instant::now()
            .checked_sub(Duration::from_secs(84))
            .unwrap_or_else(Instant::now),
        bracket: engine::Bracket::Shuffle,
        map_id: 1911,
        round_count: 2,
        encoder: "NVENC H.264".into(),
    });

    let _ = render_clipped_shapes(&mut app, &ctx, vec2(1180.0, 720.0), Vec::new());
    let clipped_1180 = render_clipped_shapes(&mut app, &ctx, vec2(1180.0, 720.0), Vec::new());
    let texts_1180 = clipped_texts(&clipped_1180);

    let (_, rec_rect, _) = texts_1180
        .iter()
        .find(|(s, r, _)| s.starts_with("REC ") && r.bottom() <= crate::shell::TOP_H)
        .expect("REC MM:SS pill in top bar at 1180x720");
    // Check zero horizontal overlap between the REC pill (including padding) and EVERY other
    // top-bar text item (brand, Matches/Review/Trends/Settings tabs, Update pill, Status, Refresh).
    let rec_pill_bounds = Rect::from_min_max(
        pos2(rec_rect.left() - 20.0, rec_rect.top() - 4.0),
        pos2(rec_rect.right() + 8.0, rec_rect.bottom() + 4.0),
    );
    for (label, r, _) in &texts_1180 {
        if r.bottom() <= crate::shell::TOP_H && !label.starts_with("REC ") {
            assert!(
                !rec_pill_bounds.intersects(*r),
                "G8: top-bar REC pill {rec_pill_bounds:?} overlaps `{label}` ({r:?}) at 1180x720"
            );
        }
    }
    assert!(
        texts_1180
            .iter()
            .any(|(s, r, _)| s.contains("Update") && r.bottom() <= crate::shell::TOP_H),
        "Update pill must be simultaneously active during G8 1180x720 check"
    );

    // Verify v1.3.0 Review floors WITH REC pill active at 1180x720:
    // (a) verdict_strip <= 100 px
    let watch_rect = texts_1180
        .iter()
        .find(|(s, _, _)| s.contains("▶ Watch mistake"))
        .map(|(_, r, _)| *r)
        .expect("▶ Watch mistake rect at 1180x720");
    let verdict_card = clipped_1180
        .iter()
        .filter_map(|(_, s)| match s {
            egui::Shape::Rect(rs)
                if rs.fill == theme::SURFACE
                    && rs.rect.contains(watch_rect.center())
                    && rs.rect.width() > 400.0 =>
            {
                Some(rs.rect)
            }
            _ => None,
        })
        .min_by(|a, b| a.height().total_cmp(&b.height()))
        .expect("verdict_strip card at 1180x720");
    assert!(
        verdict_card.height() <= 100.5,
        "verdict_strip height must stay <= 100 px with REC pill active, got {:.1}",
        verdict_card.height()
    );

    // (b) All 6 Arena State units unclipped
    let arena_heading = texts_1180
        .iter()
        .find(|(s, _, _)| s.starts_with("ARENA STATE"))
        .map(|(_, r, _)| *r)
        .expect("ARENA STATE heading");
    let arena_card = clipped_1180
        .iter()
        .filter_map(|(_, s)| match s {
            egui::Shape::Rect(rs)
                if rs.fill == theme::SURFACE
                    && rs.rect.contains(arena_heading.center())
                    && rs.rect.height() > 120.0 =>
            {
                Some(rs.rect)
            }
            _ => None,
        })
        .min_by(|a, b| a.area().total_cmp(&b.area()))
        .expect("arena_card rect");
    for unit in ["MM Hunter", "Disc", "Arms", "Fire", "Sub", "Holy"] {
        assert!(
            texts_1180.iter().any(|(s, r, clip)| {
                s.contains(unit)
                    && arena_card.contains(r.center())
                    && r.top() >= clip.top() - 0.5
                    && r.bottom() <= clip.bottom() + 0.5
            }),
            "Arena State unit `{unit}` clipped with REC pill active at 1180x720"
        );
    }

    // (c) >= 3 full Casts Around rows inside clip_rect
    let casts_heading = texts_1180
        .iter()
        .find(|(s, _, _)| s.starts_with("CASTS AROUND"))
        .map(|(_, r, _)| *r)
        .expect("CASTS AROUND heading");
    let casts_card = clipped_1180
        .iter()
        .filter_map(|(_, s)| match s {
            egui::Shape::Rect(rs)
                if rs.fill == theme::SURFACE
                    && rs.rect.contains(casts_heading.center())
                    && rs.rect.height() > 120.0 =>
            {
                Some(rs.rect)
            }
            _ => None,
        })
        .min_by(|a, b| a.area().total_cmp(&b.area()))
        .expect("casts_card rect");
    let visible_cast_rows = texts_1180
        .iter()
        .filter(|(s, r, clip)| {
            (s.starts_with('−') || s.starts_with('-') || s.starts_with('+') || s == "0.00s")
                && s.ends_with('s')
                && casts_card.contains(r.center())
                && r.top() >= clip.top() - 0.5
                && r.bottom() <= clip.bottom() + 0.5
        })
        .count();
    assert!(
        visible_cast_rows >= 3,
        "Casts Around must keep >= 3 visible rows with REC pill active at 1180x720, got {visible_cast_rows}"
    );

    // (d) At 1440x900, Review sync dock gap <= 240 px with REC pill active.
    let _ = render_clipped_shapes(&mut app, &ctx, vec2(1440.0, 900.0), Vec::new());
    let clipped_1440 = render_clipped_shapes(&mut app, &ctx, vec2(1440.0, 900.0), Vec::new());
    let texts_1440 = clipped_texts(&clipped_1440);
    let dock_y = texts_1440
        .iter()
        .find(|(s, _, _)| s.contains("▶ Watch mistake"))
        .map(|(_, r, _)| r.center().y)
        .expect("dock_y at 1440x900");
    let mut dock_xs: Vec<(f32, f32)> = texts_1440
        .iter()
        .filter(|(_, r, _)| (r.center().y - dock_y).abs() < 14.0 && r.left() > 340.0)
        .map(|(_, r, _)| (r.left(), r.right()))
        .collect();
    dock_xs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let max_gap = dock_xs
        .windows(2)
        .map(|w| (w[1].0 - w[0].1).max(0.0))
        .fold(0.0f32, f32::max);
    assert!(
        max_gap <= 240.0,
        "Review sync dock gap must stay <= 240 px at 1440x900 with REC pill active, got {max_gap:.1} px"
    );

    // 4. Clicking the top-bar `REC MM:SS` pill navigates directly to Settings -> Local Replays.
    let rec_click_pos = texts_1180
        .iter()
        .find(|(s, r, _)| s.starts_with("REC ") && r.bottom() <= crate::shell::TOP_H)
        .map(|(_, r, _)| r.center())
        .expect("REC pill click target");
    let _ = click_clipped(&mut app, &ctx, vec2(1180.0, 720.0), rec_click_pos);
    assert_eq!(app.page, Page::Settings);
    assert_eq!(app.settings_tab, SettingsTab::Replays);

    app.release_background_workers();
}

#[test]
fn t07_review_sync_popover_provenance_keep_pin_and_matches_context_menu() {
    let root = DirGuard(temp_dir("t07-pin-context"));
    let data = root.0.join("data");
    let logs = root.0.join("logs");
    let replays = root.0.join("replays");
    let recordings = root.0.join("recordings");
    fs::create_dir_all(&data).unwrap();
    fs::create_dir_all(&logs).unwrap();
    fs::create_dir_all(&replays).unwrap();
    fs::create_dir_all(&recordings).unwrap();

    write_synthetic_wow_log(&logs);
    // Native recording for Match 1 (3v3 Nagrand), WarcraftRecorder for Match 2 (Solo Shuffle Mugambala).
    let (_native_mp4, native_json) = write_native_recording_for_nagrand(&recordings, false);
    let wr_mp4 = replays.join("2026-12-14_16-22-35_-_Solo_Shuffle.mp4");
    let wr_json = replays.join("2026-12-14_16-22-35_-_Solo_Shuffle.json");
    fs::write(&wr_mp4, build_valid_mp4(360_000)).unwrap();
    let wr_json_bytes = r#"{
        "category": "Solo Shuffle",
        "flavour": "Retail",
        "zoneID": 1911,
        "zoneName": "Mugambala",
        "start": 1797294155000,
        "duration": 360.0,
        "overrun": 3,
        "player": { "_specID": 254 }
    }"#;
    fs::write(&wr_json, wr_json_bytes).unwrap();

    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut app = App::new(
        &cc,
        Args {
            data_dir: Some(data.clone()),
            logs: Some(logs.clone()),
            replays: Some(replays.clone()),
            recording_dir: Some(recordings.clone()),
            no_detect: true,
            ..Default::default()
        },
        data.clone(),
        Instant::now(),
    );
    app.set_resolved_backend_for_test(Some(Ok(ResolvedBackend::Mpv(PathBuf::from(
        "mock-mpv.exe",
    )))));
    wait_ready(&mut app);

    let nagrand_idx = app
        .report
        .matches
        .iter()
        .position(|m| m.bracket == engine::Bracket::Arena3v3)
        .expect("3v3 Nagrand match");
    let shuffle_idx = app
        .report
        .matches
        .iter()
        .position(|m| m.bracket == engine::Bracket::Shuffle)
        .expect("Solo Shuffle match");
    let nagrand_id = app.report.matches[nagrand_idx].id.clone();
    let shuffle_id = app.report.matches[shuffle_idx].id.clone();

    // 1. Review Sync popover on Native recording shows `Built-in` + `Pin to keep`.
    app.open_round(nagrand_idx, 0);
    let _ = wait_frame_ready(&mut app, &ctx, vec2(1440.0, 900.0));
    app.open_sync_popover = true;
    let _ = render_clipped_shapes(&mut app, &ctx, vec2(1440.0, 900.0), Vec::new());
    let pop_native = render_clipped_shapes(&mut app, &ctx, vec2(1440.0, 900.0), Vec::new());
    let pop_native_texts = clipped_texts(&pop_native);
    assert!(
        pop_native_texts.iter().any(|(s, _, _)| s == "Built-in"),
        "native Sync popover must show Built-in provenance"
    );
    assert!(
        !pop_native_texts
            .iter()
            .any(|(s, _, _)| s == "WarcraftRecorder"),
        "native Sync popover must not show WarcraftRecorder provenance"
    );
    let pin_btn_pos = pop_native_texts
        .iter()
        .find(|(s, _, _)| s == "Pin to keep")
        .map(|(_, r, _)| r.center())
        .expect("Pin to keep button in native Sync popover");
    let _ = click_clipped(&mut app, &ctx, vec2(1440.0, 900.0), pin_btn_pos);
    wait_ready(&mut app);

    let stem = "2026-12-14_15-13-20_-_3v3_nagrand_native";
    assert!(app.is_replay_pinned(&nagrand_id));
    assert!(app.pinned_replays.contains(stem));
    assert!(
        Settings::load(&data).unwrap().pinned_replays.contains(stem),
        "Pin to keep must persist in settings.pinned_replays"
    );
    assert!(
        fs::read_to_string(&native_json)
            .unwrap()
            .contains("\"pinned\": true"),
        "Pin to keep must update native sidecar JSON pinned=true"
    );
    assert!(
        app.starred.is_empty(),
        "Keep/Pin must remain completely independent of Match Star"
    );

    // Re-open Sync popover on Native recording -> shows `Pinned — protected from cleanup`.
    app.open_sync_popover = true;
    let _ = render_clipped_shapes(&mut app, &ctx, vec2(1440.0, 900.0), Vec::new());
    let pop_pinned = render_clipped_shapes(&mut app, &ctx, vec2(1440.0, 900.0), Vec::new());
    assert!(
        clipped_texts(&pop_pinned)
            .iter()
            .any(|(s, _, _)| s.contains("Pinned — protected from cleanup")),
        "pinned native recording must show Pinned — protected from cleanup"
    );

    // 2. Review Sync popover on WarcraftRecorder recording shows `WarcraftRecorder` and omits Pin.
    egui::Popup::close_all(&ctx);
    app.open_round(shuffle_idx, 1);
    let _ = wait_frame_ready(&mut app, &ctx, vec2(1440.0, 900.0));
    app.open_sync_popover = true;
    let _ = render_clipped_shapes(&mut app, &ctx, vec2(1440.0, 900.0), Vec::new());
    let pop_wr = render_clipped_shapes(&mut app, &ctx, vec2(1440.0, 900.0), Vec::new());
    let pop_wr_texts = clipped_texts(&pop_wr);
    assert!(
        pop_wr_texts.iter().any(|(s, _, _)| s == "WarcraftRecorder"),
        "WR Sync popover must show WarcraftRecorder provenance"
    );
    assert!(
        !pop_wr_texts
            .iter()
            .any(|(s, _, _)| s.contains("Pin to keep") || s.contains("Pinned —")),
        "WR Sync popover must NOT render Keep/Pin toggle"
    );
    app.toggle_pin_replay(&shuffle_id, 5.0);
    assert!(!app.is_replay_pinned(&shuffle_id));
    assert_eq!(
        fs::read_to_string(&wr_json).unwrap(),
        wr_json_bytes,
        "WarcraftRecorder sidecar must remain byte-identical"
    );

    // 3. Matches view: PIN badge renders with zero overlap + right-click context menu shows
    //    `Unpin recording` / `Pin recording` strictly for native recordings and omits for WR.
    egui::Popup::close_all(&ctx);
    app.page = Page::Matches;
    for size in [vec2(1180.0, 720.0), vec2(1440.0, 900.0)] {
        let _ = render_clipped_shapes(&mut app, &ctx, size, Vec::new());
        let m_clipped = render_clipped_shapes(&mut app, &ctx, size, Vec::new());
        let m_texts = clipped_texts(&m_clipped);
        let (_, pin_rect, _) = m_texts
            .iter()
            .find(|(s, _, _)| s == "PIN")
            .expect("pinned native match must display PIN badge in Matches view");
        for (label, r, _) in &m_texts {
            if label != "PIN" && (r.center().y - pin_rect.center().y).abs() < 16.0 {
                assert!(
                    !pin_rect.intersects(*r),
                    "PIN badge {pin_rect:?} overlaps `{label}` ({r:?}) at {size:?}"
                );
            }
        }
    }

    // Right-click Native match row (Nagrand Arena) -> `Unpin recording` appears; clicking unpins it.
    let m_clipped = render_clipped_shapes(&mut app, &ctx, vec2(1440.0, 900.0), Vec::new());
    let m_texts = clipped_texts(&m_clipped);
    let nagrand_row_pos = m_texts
        .iter()
        .find(|(s, r, _)| s.contains("Nagrand Arena") && r.left() > 260.0)
        .map(|(_, r, _)| r.center())
        .expect("Nagrand Arena match row");
    let ctx_native = right_click_clipped(&mut app, &ctx, vec2(1440.0, 900.0), nagrand_row_pos);
    let ctx_native_texts = clipped_texts(&ctx_native);
    let unpin_pos = ctx_native_texts
        .iter()
        .find(|(s, _, _)| s == "Unpin recording")
        .map(|(_, r, _)| r.center())
        .expect("native match context menu must show Unpin recording");
    let _ = click_clipped(&mut app, &ctx, vec2(1440.0, 900.0), unpin_pos);
    wait_ready(&mut app);
    assert!(
        !app.is_replay_pinned(&nagrand_id),
        "clicking Unpin recording in Matches context menu must unpin native recording"
    );

    // Right-click Native row again -> now shows `Pin recording`.
    let ctx_native2 = right_click_clipped(&mut app, &ctx, vec2(1440.0, 900.0), nagrand_row_pos);
    assert!(
        clipped_texts(&ctx_native2)
            .iter()
            .any(|(s, _, _)| s == "Pin recording"),
        "unpinned native match context menu must show Pin recording"
    );

    // Right-click WarcraftRecorder match row (Mugambala) -> omits Pin/Unpin recording completely.
    egui::Popup::close_all(&ctx);
    let _ = render_clipped_shapes(&mut app, &ctx, vec2(1440.0, 900.0), Vec::new());
    let wr_row_pos = m_texts
        .iter()
        .find(|(s, r, _)| s.contains("Mugambala") && r.left() > 260.0)
        .map(|(_, r, _)| r.center())
        .expect("Mugambala WR match row");
    let ctx_wr = right_click_clipped(&mut app, &ctx, vec2(1440.0, 900.0), wr_row_pos);
    let ctx_wr_texts = clipped_texts(&ctx_wr);
    assert!(
        ctx_wr_texts
            .iter()
            .any(|(s, _, _)| s == "Export match (.zip)"),
        "WR match context menu must still open with Export match (.zip)"
    );
    assert!(
        !ctx_wr_texts
            .iter()
            .any(|(s, _, _)| s == "Pin recording" || s == "Unpin recording"),
        "WR match context menu must NOT offer Pin/Unpin recording"
    );

    app.release_background_workers();
}
