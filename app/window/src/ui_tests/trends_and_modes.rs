use super::{frame, wait_frame_ready};
use crate::{
    app::{App, Page},
    logger_addon::AddonStatus,
};
use eframe::egui;
use engine::{Match, Outcome, Round};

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
    app.logger.addons_dir = Some(addons.clone());
    app.refresh_logger_status();

    // Populate one match per PvP mode bracket.
    let brackets = ["2v2", "3v3", "Shuffle", "RBG", "Blitz", "Unrated BG"];
    for (idx, b) in brackets.iter().enumerate() {
        app.report.matches.push(
            Match {
                id: format!("m-{idx}"),
                date: "12/17/2026 12:00:00.000-8".into(),
                bracket: (*b).into(),
                map: "Nagrand Arena".into(),
                complete: true,
                result: Outcome::Win,
                ..Default::default()
            }
            .into(),
        );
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
    assert!(
        matches_seen.contains("Auto-log PvP matches"),
        "{matches_seen}"
    );
    assert!(
        matches_seen.contains(
            "Already logging PvP with Archon, WarcraftLogs, or another addon? Click Skip."
        ),
        "{matches_seen}"
    );
    app.page = Page::Settings;
    frame(&mut app, &ctx, size);
    let settings_seen = frame(&mut app, &ctx, size);
    assert!(
        !settings_seen.contains("Auto-log PvP matches"),
        "{settings_seen}"
    );

    // Install addon -> banner disappears and toast is set.
    app.install_or_update_logger(1.0);
    assert_eq!(
        app.logger.status,
        AddonStatus::Installed {
            version: "1.0.0".into()
        }
    );
    assert_eq!(
        app.toast.as_ref().map(|t| t.text.as_str()),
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
    let mut modes = app.logger.log_modes;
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
    let saved = crate::paths::Settings::load(&dir).unwrap();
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
        format!(
            "12/17/2026 01:{:02}:{:02}.000-8  {body}\r\n",
            t / 60,
            t % 60
        )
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
    app.report = report.into();

    let visible_brackets = |a: &App| -> Vec<String> {
        a.visible()
            .into_iter()
            .map(|i| a.report.matches[i].bracket.as_str().to_string())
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
    type ModeCheck<'a> = (&'a str, fn(&mut crate::paths::LogModes), &'a [&'a str]);
    let single_checks: [ModeCheck<'_>; 6] = [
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
            assert!(
                got.contains(&(*e).to_string()),
                "mode {name}: missing {e} in {got:?}"
            );
        }
    }

    drop(app);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn p5_trends_ui_surfaces_unsupported_build_exclusion_notice() {
    let dir = std::env::temp_dir().join(format!("mc-p5-ui-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let args = crate::Args {
        no_detect: true,
        ..Default::default()
    };
    let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());

    let own = engine::Spec {
        id: 254,
        class: "Hunter".into(),
        name: "Marksmanship".into(),
    };
    let mut matches = Vec::new();
    for i in 0..10 {
        matches.push(Match {
            id: format!("sup-{i}"),
            date: "12/14/2026 12:00:00.000-8".into(),
            bracket: "3v3".into(),
            map: "Nagrand Arena".into(),
            own: own.clone(),
            complete: true,
            result: Outcome::Loss,
            rounds: vec![Round {
                id: format!("sup-r-{i}"),
                date: "12/14/2026 12:00:00.000-8".into(),
                bracket: "3v3".into(),
                map: "Nagrand Arena".into(),
                complete: true,
                has_end: true,
                result: Outcome::Loss,
                own: own.clone(),
                replay: engine::Replay {
                    build: "12.1.7".into(),
                    ..Default::default()
                },
                findings: vec![engine::Finding {
                    round: 1,
                    at_ms: 90_000,
                    fact: "No Scatter Shot cast was logged in 90 s of combat.".into(),
                    confidence: "High".into(),
                    tip: "Review Scatter.".into(),
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        });
    }
    for i in 0..10 {
        matches.push(Match {
            id: format!("unsup-{i}"),
            date: "12/14/2026 13:00:00.000-8".into(),
            bracket: "3v3".into(),
            map: "Nagrand Arena".into(),
            own: own.clone(),
            complete: true,
            result: Outcome::Loss,
            rounds: vec![Round {
                id: format!("unsup-r-{i}"),
                date: "12/14/2026 13:00:00.000-8".into(),
                bracket: "3v3".into(),
                map: "Nagrand Arena".into(),
                complete: true,
                has_end: true,
                result: Outcome::Loss,
                own: own.clone(),
                replay: engine::Replay {
                    build: "12.2.0".into(),
                    ..Default::default()
                },
                ..Default::default()
            }],
            ..Default::default()
        });
    }
    app.report.records = engine::records(&matches);
    app.report.matches = matches.into_iter().map(std::sync::Arc::new).collect();
    app.caches.bump_report();
    app.page = Page::Trends;
    let txt = frame(&mut app, &ctx, egui::vec2(1440.0, 900.0));
    assert!(
        txt.contains("10 scored rounds from unsupported WoW builds excluded"),
        "Trends UI must announce excluded unsupported-build rounds: {txt}"
    );
    assert!(
        !txt.contains("Improving"),
        "Trends UI must not report false Improving verdict: {txt}"
    );

    drop(app);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v6_trends_ui_excludes_v5_rounds_and_shows_clear_notice() {
    let dir = std::env::temp_dir().join(format!("mc-v6-ui-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let args = crate::Args {
        no_detect: true,
        ..Default::default()
    };
    let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());
    let own = engine::Spec {
        id: 254,
        class: "Hunter".into(),
        name: "Marksmanship".into(),
    };
    let mut matches = Vec::new();
    for i in 0..10 {
        matches.push(Match {
            id: format!("v5-{i}"),
            date: "12/14/2026 11:00:00.000-8".into(),
            bracket: "3v3".into(),
            map: "Nagrand Arena".into(),
            own: own.clone(),
            complete: true,
            result: Outcome::Win,
            rounds: vec![Round {
                id: format!("v5-r-{i}"),
                date: "12/14/2026 11:00:00.000-8".into(),
                bracket: "3v3".into(),
                map: "Nagrand Arena".into(),
                complete: true,
                has_end: true,
                result: Outcome::Win,
                own: own.clone(),
                rules: (5, 0),
                replay: engine::Replay {
                    build: "12.1.7".into(),
                    ..Default::default()
                },
                ..Default::default()
            }],
            ..Default::default()
        });
    }
    for i in 0..10 {
        matches.push(Match {
            id: format!("v6-{i}"),
            date: "12/14/2026 12:00:00.000-8".into(),
            bracket: "3v3".into(),
            map: "Nagrand Arena".into(),
            own: own.clone(),
            complete: true,
            result: Outcome::Loss,
            rounds: vec![Round {
                id: format!("v6-r-{i}"),
                date: "12/14/2026 12:00:00.000-8".into(),
                bracket: "3v3".into(),
                map: "Nagrand Arena".into(),
                complete: true,
                has_end: true,
                result: Outcome::Loss,
                own: own.clone(),
                rules: (engine::RULE_VERSION, engine::DATA_REVISION),
                replay: engine::Replay {
                    build: "12.1.7".into(),
                    ..Default::default()
                },
                slips: vec![engine::Slip {
                    rule: "ctl.walled".into(),
                    at_ms: 20_000,
                    impact: engine::MistakeImpact::High,
                    confidence: "High".into(),
                    spell_id: 24394,
                    spell_name: "Intimidation".into(),
                    target: None,
                    fact: "Intimidation did nothing. Frost Mage had already taken two stuns."
                        .into(),
                    tip: "Wait for stun reset.".into(),
                }],
                ..Default::default()
            }],
            ..Default::default()
        });
    }
    app.report.records = engine::records(&matches);
    app.report.matches = matches.into_iter().map(std::sync::Arc::new).collect();
    app.caches.bump_report();
    app.page = Page::Trends;
    let txt = frame(&mut app, &ctx, egui::vec2(1440.0, 900.0));
    assert!(
        txt.contains("10 scored rounds from older coaching rules excluded"),
        "Trends UI must announce excluded older-rule rounds: {txt}"
    );
    assert!(
        !txt.contains("Worsening"),
        "Trends UI must not report false Worsening across v5->v6 boundary: {txt}"
    );

    drop(app);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn p1_6_unverified_build_shows_analysis_unavailable_instead_of_clean_round() {
    let dir = std::env::temp_dir().join(format!("mc-p1-6-ui-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let args = crate::Args {
        no_detect: true,
        ..Default::default()
    };
    let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());
    let own = engine::Spec {
        id: 254,
        class: "Hunter".into(),
        name: "Marksmanship".into(),
    };
    app.report.matches = vec![
        Match {
            id: "m-unverified".into(),
            date: "12/14/2026 12:00:00.000-8".into(),
            bracket: "3v3".into(),
            map: "Nagrand Arena".into(),
            own: own.clone(),
            duration_ms: 90_000,
            complete: true,
            result: Outcome::Win,
            rounds: vec![Round {
                id: "r-unverified".into(),
                date: "12/14/2026 12:00:00.000-8".into(),
                bracket: "3v3".into(),
                map: "Nagrand Arena".into(),
                duration_ms: 90_000,
                complete: true,
                has_end: true,
                result: Outcome::Win,
                own,
                rules: (engine::RULE_VERSION, engine::DATA_REVISION),
                replay: engine::Replay {
                    build: "12.2.0".into(),
                    ..Default::default()
                },
                ..Default::default()
            }],
            ..Default::default()
        }
        .into(),
    ];
    app.report.records = engine::records(&app.report.matches);
    app.caches.bump_report();

    // Matches row shows "Unverified build", never "Clean match".
    app.page = Page::Matches;
    let matches_txt = frame(&mut app, &ctx, egui::vec2(1440.0, 900.0));
    assert!(
        matches_txt.contains("Unverified build"),
        "Matches row must label unverified builds: {matches_txt}"
    );
    assert!(
        !matches_txt.contains("Clean match"),
        "Matches row must not say Clean match for unverified build: {matches_txt}"
    );

    // Review tab shows "Analysis unavailable for build 12.2.0.", never "Clean round".
    app.open(0);
    let review_txt = wait_frame_ready(&mut app, &ctx, egui::vec2(1440.0, 900.0));
    assert!(
        review_txt.contains("Analysis unavailable for build 12.2.0."),
        "Review must report unverified build: {review_txt}"
    );
    assert!(
        !review_txt.contains("Clean round"),
        "Review must not say Clean round for unverified build: {review_txt}"
    );

    drop(app);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn p1_9_six_round_shuffle_with_undecided_sixth_round_does_not_blame_missing_data() {
    let dir = std::env::temp_dir().join(format!("mc-p1-9-ui-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let args = crate::Args {
        no_detect: true,
        ..Default::default()
    };
    let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());
    let own = engine::Spec {
        id: 254,
        class: "Hunter".into(),
        name: "Marksmanship".into(),
    };
    let mut rounds = Vec::new();
    for i in 0..6 {
        let outcome = match i {
            0 | 2 | 3 => Outcome::Win,
            1 | 4 => Outcome::Loss,
            _ => Outcome::Unknown,
        };
        rounds.push(Round {
            id: format!("shuf-r{i}"),
            date: "12/14/2026 12:00:00.000-8".into(),
            bracket: "Shuffle".into(),
            map: "Nagrand Arena".into(),
            duration_ms: 60_000,
            complete: true,
            has_end: i == 5,
            result: outcome,
            own: own.clone(),
            rules: (engine::RULE_VERSION, engine::DATA_REVISION),
            ..Default::default()
        });
    }
    app.report.matches = vec![
        Match {
            id: "shuf-6-undecided".into(),
            date: "12/14/2026 12:00:00.000-8".into(),
            bracket: "Shuffle".into(),
            map: "Nagrand Arena".into(),
            own,
            duration_ms: 360_000,
            complete: false,
            result: Outcome::Unknown,
            rounds,
            ..Default::default()
        }
        .into(),
    ];
    app.report.records = engine::records(&app.report.matches);
    app.caches.bump_report();
    app.open(0);

    let txt = wait_frame_ready(&mut app, &ctx, egui::vec2(1440.0, 900.0));
    assert!(
        txt.contains("All 6 rounds recorded, but 1 round ended without a death"),
        "6-round Shuffle with undecided 6th round must explain all 6 recorded: {txt}"
    );
    assert!(
        !txt.contains("Check your combat logger"),
        "must not blame combat logger when all 6 rounds were recorded: {txt}"
    );

    drop(app);
    let _ = std::fs::remove_dir_all(&dir);
}
