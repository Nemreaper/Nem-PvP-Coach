use super::{frame, press, wait_db, wait_frame_ready};
use crate::{
    app::{App, Page, ReviewTab, TrendTab},
    logger_addon::AddonStatus,
};
use eframe::egui::{self, Key};
use engine::{Match, Outcome, Round};

#[test]
fn arrow_keys_walk_the_match_list() {
    let dir = std::env::temp_dir().join(format!("mc-keys-{}", std::process::id()));
    let logs = dir.join("Logs");
    std::fs::create_dir_all(&logs).unwrap();
    let line = |h: u32, body: &str| format!("12/1/2026 {h:02}:00:00.000-8  {body}\r\n");
    let mut text = line(
        1,
        "COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7",
    );
    for h in [1, 2, 3] {
        text += &line(h, "ARENA_MATCH_START,1505,42,3v3,1");
        text += &line(h, "ARENA_MATCH_END,0,40,0,0");
    }
    std::fs::write(logs.join("WoWCombatLog.txt"), text).unwrap();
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
    assert_eq!(app.sel, Some(2), "starts on the newest match");
    assert_eq!(app.visible(), [2, 1, 0], "newest first");
    press(&mut app, &ctx, Key::ArrowDown);
    assert_eq!(app.sel, Some(1));
    press(&mut app, &ctx, Key::ArrowDown);
    press(&mut app, &ctx, Key::ArrowDown);
    assert_eq!(app.sel, Some(0), "stops at the oldest");
    press(&mut app, &ctx, Key::ArrowUp);
    assert_eq!(app.sel, Some(1));
    drop(app);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn every_tab_draws_and_enter_opens_review() {
    use crate::worker::testlog::{death, line, round_start};
    let dir = std::env::temp_dir().join(format!("mc-views-{}", std::process::id()));
    let logs = dir.join("Logs");
    std::fs::create_dir_all(&logs).unwrap();
    let mut text = line(
        0,
        "COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7",
    );
    for (n, &win) in [true, false, true, true, false, true].iter().enumerate() {
        let t = 100 * (n as u32 + 1);
        text += &(round_start(t, n) + &death(t + 60, n, win));
    }
    text += &line(670, "ARENA_MATCH_END,0,300,0,0");
    std::fs::write(logs.join("WoWCombatLog.txt"), text).unwrap();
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
    for size in [egui::vec2(1180.0, 720.0), egui::vec2(1440.0, 900.0)] {
        app.page = Page::Matches;
        app.set_round(0);
        // Two frames: the first one only lays fonts and sizes out.
        frame(&mut app, &ctx, size);
        let seen = frame(&mut app, &ctx, size);
        for word in [
            "Nem ",
            "PvP Coach",
            "Matches",
            "Review",
            "Trends",
            "Settings",
        ] {
            assert!(seen.contains(word), "{word} at {size:?}: {seen}");
        }
        assert!(
            seen.contains("All Matches") && seen.contains("WIN 4–2"),
            "{seen}"
        );
        for seg in ["R1 W", "R2 L", "R3 W", "R4 W", "R5 L", "R6 W"] {
            assert!(
                seen.contains(seg),
                "missing round strip {seg} at {size:?}: {seen}"
            );
        }

        press(&mut app, &ctx, Key::Enter);
        assert_eq!(app.page, Page::Review);
        let seen = wait_frame_ready(&mut app, &ctx, size);
        for word in [
            "← Matches",
            "ROUND 1 TIMELINE",
            "Mistakes",
            "ARENA STATE AT",
            "CASTS AROUND",
            "local combat log",
        ] {
            assert!(seen.contains(word), "{word} at {size:?}: {seen}");
        }
        for tab in [ReviewTab::Deaths, ReviewTab::Cooldowns, ReviewTab::Events] {
            app.tab = tab;
            frame(&mut app, &ctx, size);
        }
        press(&mut app, &ctx, Key::ArrowRight);
        assert_eq!(app.round, 1);
        app.tab = ReviewTab::Deaths;
        assert!(frame(&mut app, &ctx, size).contains("You died at"));
        press(&mut app, &ctx, Key::Escape);
        assert_eq!(app.page, Page::Matches);

        app.page = Page::Trends;
        frame(&mut app, &ctx, size);
        let seen = frame(&mut app, &ctx, size);
        for word in [
            "RECORD",
            "TOUGHEST MATCHUP",
            "FIX ONE THING",
            "MISTAKE TREND",
            "PREVENTABLE & FIRST DEATHS",
            "CONTROL & TRINKET TEMPO",
            "7 Days",
        ] {
            assert!(seen.contains(word), "{word} at {size:?}: {seen}");
        }
        for tab in [TrendTab::Matchups, TrendTab::Maps, TrendTab::Charts] {
            app.trend_tab = tab;
            let tseen = frame(&mut app, &ctx, size);
            if tab == TrendTab::Matchups {
                assert!(
                    tseen.contains("By Spec") && tseen.contains("By Class"),
                    "{tseen}"
                );
            }
        }
        app.trend_tab = TrendTab::Repeats;

        app.page = Page::Settings;
        frame(&mut app, &ctx, size);
        let seen = frame(&mut app, &ctx, size);
        assert!(
            seen.contains("Companion PvP Logger (NemPvPLogger)"),
            "{seen}"
        );
        assert!(seen.contains("Install NemPvPLogger"), "{seen}");
        assert!(
            seen.contains("2v2 Arena") && seen.contains("Unrated Battlegrounds"),
            "{seen}"
        );
        assert!(!seen.contains("/eqol"), "{seen}");
        assert!(!seen.contains("/nempvp"), "{seen}");
    }
    drop(app);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The window open on a growing log: a result for an already listed lobby is
/// shown, and a recent click keeps the window where it is.
#[test]
fn a_finished_listed_match_is_shown() {
    use crate::worker::testlog::{death, line, round_start};
    use std::{io::Write, time::Instant};
    let dir = std::env::temp_dir().join(format!("mc-news-{}", std::process::id()));
    let logs = dir.join("Logs");
    std::fs::create_dir_all(&logs).unwrap();
    let path = logs.join("WoWCombatLog.txt");
    let wins = [true, false, true, true, false, true];
    let mut text = line(
        0,
        "COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7",
    ) + &line(1, "ARENA_MATCH_START,1505,42,3v3,1")
        + &line(2, "ARENA_MATCH_END,0,40,0,0");
    for (n, &win) in wins.iter().enumerate().take(5) {
        let t = 100 * (n as u32 + 1);
        text += &(round_start(t, n) + &death(t + 60, n, win));
    }
    text += &round_start(600, 5);
    std::fs::write(&path, text).unwrap();
    engine::import(&logs, dir.join("coach.sqlite")).unwrap();

    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx);
    let args = crate::Args {
        no_detect: true,
        logs: Some(logs),
        ..Default::default()
    };
    let mut app = App::new(&cc, args, dir.clone(), Instant::now());
    wait_db(&mut app);
    assert_eq!(app.sel, Some(1), "the unfinished lobby is listed");
    let mut log = std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap();
    let start = Instant::now();
    let wait = |app: &mut App, text: &str| {
        app.news = None;
        for _ in 0..100 {
            app.poll(start.elapsed().as_secs_f64() + 100.0);
            if app.news.as_ref().is_some_and(|n| n.text.contains(text)) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        panic!("no news with {text}");
    };

    // the player is looking at an older match and has not clicked for a while.
    app.select(0);
    let end = death(660, 5, wins[5]) + &line(670, "ARENA_MATCH_END,0,300,0,0");
    log.write_all(end.as_bytes()).unwrap();
    wait(&mut app, "Shuffle WIN 4–2");
    assert_eq!((app.sel, app.round), (Some(1), 5));
    assert!(app.news.as_ref().unwrap().opened);

    // A 3v3 directly after it, with a click just before its end: no switch.
    log.write_all(line(671, "ARENA_MATCH_START,1505,42,3v3,1").as_bytes())
        .unwrap();
    app.select(0);
    app.last_input = start.elapsed().as_secs_f64() + 100.0;
    log.write_all(line(800, "ARENA_MATCH_END,0,100,0,0").as_bytes())
        .unwrap();
    wait(&mut app, "3v3");
    assert_eq!(app.sel, Some(0));
    assert!(!app.news.as_ref().unwrap().opened);
    drop((log, app));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[ignore = "requires local host logs; run manually with --ignored"]
fn real_17_matches_trends_and_round_strip_render_cleanly() {
    let Some(local) = std::env::var_os("LOCALAPPDATA") else {
        return;
    };
    let src = std::path::PathBuf::from(local)
        .join("NemPvPCoach")
        .join("coach.sqlite");
    if !src.is_file() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("mc-real17-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(&src, dir.join("coach.sqlite")).unwrap();

    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let args = crate::Args {
        no_detect: true,
        ..Default::default()
    };
    let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());
    wait_db(&mut app);
    let size = egui::vec2(1440.0, 900.0);

    // Matches tab shows the 6-round Mugambala strip (R1 L, R2 L, R3 W..R6 W).
    app.page = Page::Matches;
    frame(&mut app, &ctx, size);
    let matches_txt = frame(&mut app, &ctx, size);
    for seg in ["R1 L", "R2 L", "R3 W", "R4 W", "R5 W", "R6 W", "R2 –"] {
        assert!(matches_txt.contains(seg), "missing {seg}: {matches_txt}");
    }

    let has_current_rules = app
        .report
        .matches
        .iter()
        .flat_map(|m| &m.rounds)
        .any(|r| r.rules == (engine::RULE_VERSION, engine::DATA_REVISION));

    // Trends tab on default Marksmanship Hunter: all 6 insights + quiet below-minimum trend note.
    app.page = Page::Trends;
    frame(&mut app, &ctx, size);
    let mm_txt = frame(&mut app, &ctx, size);
    for expected in [
        "TOUGHEST MATCHUP",
        "Frost Mage",
        "FIX ONE THING",
        "MISTAKE TREND",
        "PREVENTABLE & FIRST DEATHS",
        "18% first death",
        "CONTROL & TRINKET TEMPO",
    ] {
        assert!(mm_txt.contains(expected), "missing {expected}: {mm_txt}");
    }
    if has_current_rules {
        for expected in [
            "COUNTER SHOT DISCIPLINE",
            "92%",
            "Scatter Shot",
            "needs 9 more rounds",
        ] {
            assert!(mm_txt.contains(expected), "missing {expected}: {mm_txt}");
        }
    } else {
        assert!(
            mm_txt.contains("INTERRUPT DISCIPLINE"),
            "missing INTERRUPT DISCIPLINE: {mm_txt}"
        );
        assert!(
            mm_txt.contains("older coaching rules excluded"),
            "older-rule fallback rounds must surface exclusion notice: {mm_txt}"
        );
    }
    // No external uppercase-dash-digits rule-ID codes may appear in rendered UI text.
    for raw in mm_txt.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-')) {
        if let Some((prefix, suffix)) = raw.split_once('-') {
            let looks_like_rule_id = prefix.len() >= 2
                && prefix.bytes().all(|b| b.is_ascii_uppercase())
                && suffix.len() >= 3
                && suffix.bytes().all(|b| b.is_ascii_digit());
            assert!(
                !looks_like_rule_id,
                "unexpected rule-ID token {raw} found in Trends text"
            );
        }
    }

    // Every numeric percentage rendered on Trends must come from local engine calculations.
    let ins = engine::insights(
        &app.report.matches,
        app.rec_spec.as_deref(),
        app.rec_bracket.as_deref(),
        app.rec_window,
        chrono::Utc::now().timestamp_millis(),
    );
    let mut allowed_pcts: std::collections::BTreeSet<String> = [
        ins.record.win_pct,
        ins.deaths.first_death_pct,
        ins.kicks.accuracy_pct,
        ins.tempo.avg_control_ready_pct,
    ]
    .into_iter()
    .flatten()
    .map(|p| format!("{p:.0}%"))
    .collect();
    for row in &ins.habits.rows {
        if let Some(p) = row.round_pct {
            allowed_pcts.insert(format!("{p:.0}%"));
        }
    }
    for row in &ins.matchups.by_spec {
        if let Some(p) = row.score.win_pct {
            allowed_pcts.insert(format!("{p:.0}%"));
        }
    }
    let mut rendered_pcts = 0usize;
    for tok in mm_txt.split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '%')) {
        if let Some(num) = tok.strip_suffix('%')
            && !num.is_empty()
            && num.bytes().any(|b| b.is_ascii_digit())
        {
            rendered_pcts += 1;
            assert!(
                allowed_pcts.contains(tok),
                "rendered percentage {tok} does not match local calculations {allowed_pcts:?}"
            );
        }
    }
    let min_pcts = if has_current_rules { 4 } else { 2 };
    assert!(
        rendered_pcts >= min_pcts,
        "expected at least {min_pcts} local percentages on Trends, found {rendered_pcts}"
    );

    // Trends tab on All Specs: Mistake Trend unlocks a verdict on current rules (22 >= 20),
    // or surfaces the older-rules exclusion notice when loading pre-reimport v5 rows.
    app.rec_spec = None;
    frame(&mut app, &ctx, size);
    let all_txt = frame(&mut app, &ctx, size);
    if has_current_rules {
        assert!(
            all_txt.contains("Improving")
                || all_txt.contains("Steady")
                || all_txt.contains("Worsening"),
            "expected trend verdict on All Specs: {all_txt}"
        );
    } else {
        assert!(
            all_txt.contains("22 scored rounds from older coaching rules excluded"),
            "expected older-rules exclusion notice on All Specs: {all_txt}"
        );
    }
    assert!(all_txt.contains("Discipline Priest"), "{all_txt}");

    // Below-minimum spec (Assassination Rogue: 4 rounds) shows quiet "Needs N more rounds" lines.
    app.rec_spec = Some("Assassination Rogue".into());
    frame(&mut app, &ctx, size);
    let low_txt = frame(&mut app, &ctx, size);
    if has_current_rules {
        assert!(low_txt.contains("Needs 1 more round"), "{low_txt}");
    } else {
        assert!(
            low_txt.contains("4 scored rounds from older coaching rules excluded"),
            "{low_txt}"
        );
    }

    drop(app);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn unpreventable_death_is_excluded_from_mistakes_and_filter_but_kept_in_deaths() {
    use engine::{Death, DeathFinding, DeathRule, Finding, Participant, Side, Spec};
    use std::collections::BTreeMap;

    let dir = std::env::temp_dir().join(format!("mc-death-ui-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let args = crate::Args {
        no_detect: true,
        ..Default::default()
    };
    let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());

    let priest = Spec {
        id: 256,
        class: "Priest".into(),
        name: "Discipline".into(),
    };
    let recap = Finding {
        round: 1,
        at_ms: 92_000,
        fact: "Marksmanship Hunter · Aimed Shot dealt 250000 effective damage in the last five seconds. Absorbed damage and overkill are excluded.".into(),
        tip: "Check the timing of Aimed Shot from the Hunter against your last defensive.".into(),
        confidence: "Medium".into(),
        ..Default::default()
    };
    let unpreventable_round = Round {
        id: "r-unprev".into(),
        date: "12/17/2026 12:00:00.000-8".into(),
        bracket: "3v3".into(),
        map: "Nagrand Arena".into(),
        duration_ms: 95_000,
        complete: true,
        result: Outcome::Loss,
        own: priest.clone(),
        death: Some(Death {
            at_ms: 92_000,
            damage: BTreeMap::from([("Marksmanship Hunter · Aimed Shot".into(), 250_000)]),
            ..Default::default()
        }),
        findings: vec![recap.clone()],
        ..Default::default()
    };
    let owner = Participant {
        side: Side::Owner,
        slot: 1,
        spec: priest.clone(),
    };
    let preventable_round = Round {
        id: "r-prev".into(),
        death_findings: vec![DeathFinding {
            rule: DeathRule::D2,
            actor: owner.clone(),
            victim: owner,
            spell_id: 33206,
            spell: "Pain Suppression".into(),
            lethal_source: "Aimed Shot".into(),
            distance_yd: None,
            finding: Finding {
                round: 1,
                at_ms: 92_000,
                fact:
                    "Pain Suppression was estimated ready for you when you died after Aimed Shot."
                        .into(),
                tip: "Check whether Pain Suppression could have covered the final Aimed Shot hit."
                    .into(),
                confidence: "High".into(),
                ..Default::default()
            },
        }],
        ..unpreventable_round.clone()
    };

    app.report.matches = vec![
        Match {
            id: "m-unprev".into(),
            date: "12/17/2026 12:00:00.000-8".into(),
            bracket: "3v3".into(),
            map: "Nagrand Arena".into(),
            own: priest.clone(),
            duration_ms: 95_000,
            complete: true,
            result: Outcome::Loss,
            rounds: vec![unpreventable_round],
            findings: vec![recap.clone()],
            ..Default::default()
        }
        .into(),
        Match {
            id: "m-prev".into(),
            date: "12/17/2026 12:10:00.000-8".into(),
            bracket: "3v3".into(),
            map: "Mugambala".into(),
            own: priest,
            duration_ms: 95_000,
            complete: true,
            result: Outcome::Loss,
            rounds: vec![preventable_round],
            findings: vec![recap],
            ..Default::default()
        }
        .into(),
    ];

    // "Has Mistakes" filter excludes the unpreventable death match and keeps the preventable one.
    app.filters.mistakes_only = true;
    assert_eq!(app.visible(), vec![1]);
    app.filters.mistakes_only = false;

    // Open the unpreventable death match in Review: Mistakes tab is clean, Deaths tab shows damage recap.
    let size = egui::vec2(1280.0, 800.0);
    app.open(0);
    app.tab = ReviewTab::Mistakes;
    frame(&mut app, &ctx, size);
    let mistakes_txt = frame(&mut app, &ctx, size);
    assert!(
        mistakes_txt.contains("Clean round. No mistakes flagged."),
        "{mistakes_txt}"
    );
    assert!(
        !mistakes_txt.contains("Aimed Shot"),
        "killing-blow damage must not appear on Mistakes tab: {mistakes_txt}"
    );

    app.tab = ReviewTab::Deaths;
    frame(&mut app, &ctx, size);
    let deaths_txt = frame(&mut app, &ctx, size);
    assert!(deaths_txt.contains("You died at"), "{deaths_txt}");
    assert!(
        deaths_txt.contains("Marksmanship Hunter · Aimed Shot") && deaths_txt.contains("250.0k"),
        "{deaths_txt}"
    );

    // Open the preventable death match in Review: Mistakes tab shows Pain Suppression CRITICAL SURVIVAL card.
    app.open(1);
    app.tab = ReviewTab::Mistakes;
    frame(&mut app, &ctx, size);
    let prev_txt = frame(&mut app, &ctx, size);
    assert!(
        prev_txt.contains("SURVIVAL") && prev_txt.contains("CRITICAL"),
        "{prev_txt}"
    );
    assert!(prev_txt.contains("Pain Suppression"), "{prev_txt}");

    drop(app);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v2_review_1180_fits_all_six_players_and_matches_narrow_overflow() {
    use crate::worker::testlog::line;
    let dir = std::env::temp_dir().join(format!("mc-v2-1180-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let logs = dir.join("Logs");
    std::fs::create_dir_all(&logs).unwrap();

    let mut text = line(
        0,
        "COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7",
    );
    text += &line(10, "ARENA_MATCH_START,1505,42,Rated Solo Shuffle,1");
    // 6 distinct specs (3 allies + 3 enemies) so every row in ARENA STATE is uniquely verifiable.
    let specs = [
        (0, 0, 254), // MM Hunter (owner)
        (1, 0, 260), // Outlaw Rogue (ally)
        (2, 0, 264), // Resto Shaman (ally)
        (3, 1, 103), // Feral Druid (enemy)
        (4, 1, 267), // Destro Warlock (enemy)
        (5, 1, 256), // Disc Priest (enemy — 6th player!)
    ];
    for (i, team, spec) in specs {
        text += &line(
            10,
            &format!(
                "COMBATANT_INFO,Player-{i},{team},{}{spec},[]",
                "0,".repeat(22)
            ),
        );
    }
    // Owner casts + health samples for all 6 players, then enemy dies to finish R1 (1 of 6 partial Shuffle).
    text += &line(
        20,
        "SPELL_CAST_SUCCESS,Player-0,\"P0\",0x511,0,Player-4,\"P4\",0x548,0,147362,\"Counter Shot\",0x1,Player-0,0,88,100,0,0,0,0,0,0,0,0,0,0,0,0,0,0",
    );
    text += &line(
        70,
        "UNIT_DIED,0000000000000000,nil,0x80000000,0x80000000,Player-3,\"P3\",0x548,0x0,0",
    );
    text += &line(75, "ARENA_MATCH_END,0,65,0,0");

    std::fs::write(logs.join("WoWCombatLog.txt"), text).unwrap();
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
    app.logger.status = AddonStatus::NotInstalled;
    let size = egui::vec2(1180.0, 720.0);

    // Matches at 1180x720: partial 1-of-6 Shuffle with 0 findings shows "No findings" (not "Clean match"),
    // and enemy roster never silently drops players (either Disc Priest renders or a +N badge renders).
    app.page = Page::Matches;
    frame(&mut app, &ctx, size);
    let matches_seen = frame(&mut app, &ctx, size);
    assert!(matches_seen.contains("Feral Druid"), "{matches_seen}");
    assert!(
        matches_seen.contains("Disc Priest")
            || matches_seen.contains("+1")
            || matches_seen.contains("+2"),
        "narrow Matches row must show all enemies or a +N overflow badge: {matches_seen}"
    );
    if app.report.matches[0].rounds[0].findings.is_empty() {
        assert!(
            !matches_seen.contains("Clean match"),
            "partial Shuffle row must not claim Clean match: {matches_seen}"
        );
    }

    // Review at 1180x720 with BOTH onboarding banner AND partial-lobby strip open:
    // collect drawn text along with its clip-intersected vertical bounds and prove all 6 players fit!
    app.page = Page::Review;
    wait_frame_ready(&mut app, &ctx, size);
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(Default::default(), size)),
        ..Default::default()
    };
    let mut host = eframe::Frame::_new_kittest();
    let mut out = ctx.run_ui(input, |ui| eframe::App::ui(&mut app, ui, &mut host));
    out.textures_delta.clear();

    let mut visible_texts: Vec<String> = Vec::new();
    fn collect_visible(shape: &egui::Shape, clip: egui::Rect, out: &mut Vec<String>) {
        match shape {
            egui::Shape::Text(t) => {
                let r = egui::Rect::from_min_size(t.pos, t.galley.size());
                if r.top() >= clip.top() - 2.0 && r.bottom() <= clip.bottom() + 2.0 {
                    out.push(t.galley.text().to_string());
                }
            }
            egui::Shape::Vec(v) => v.iter().for_each(|s| collect_visible(s, clip, out)),
            _ => {}
        }
    }
    for cs in &out.shapes {
        collect_visible(&cs.shape, cs.clip_rect, &mut visible_texts);
    }
    let joined = visible_texts.join("\n");
    for expected in [
        "MM Hunter (You)",
        "Outlaw Rogue",
        "Resto Shaman",
        "Feral Druid",
        "Destro Warlock",
        "Disc Priest",
    ] {
        assert!(
            joined.contains(expected),
            "1180x720 Review with banners clipped player {expected:?}; visible texts:\n{joined}"
        );
    }

    drop(app);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v3_review_arrows_follow_trends_list_outside_matches_filters() {
    let dir = std::env::temp_dir().join(format!("mc-v3-nav-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let logs = dir.join("Logs");
    std::fs::create_dir_all(&logs).unwrap();
    let line = |h: u32, body: &str| format!("12/1/2026 {h:02}:00:00.000-8  {body}\r\n");
    let mut text = line(
        1,
        "COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7",
    );
    for h in [1, 2, 3] {
        text += &line(h, "ARENA_MATCH_START,1505,42,3v3,1");
        text += &line(h, "ARENA_MATCH_END,0,40,0,0");
    }
    std::fs::write(logs.join("WoWCombatLog.txt"), text).unwrap();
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

    // Filter Matches to Starred (empty), while Trends opens match index 2 with list [2, 1, 0].
    app.filters.shelf = crate::app::Shelf::Starred;
    assert!(app.visible().is_empty());
    app.review_list = Some(vec![2, 1, 0]);
    app.open(2);
    assert_eq!(app.page, Page::Review);
    assert_eq!(app.sel, Some(2));

    press(&mut app, &ctx, Key::ArrowDown);
    assert_eq!(
        app.sel,
        Some(1),
        "ArrowDown in Review must walk Trends list"
    );
    press(&mut app, &ctx, Key::ArrowDown);
    assert_eq!(app.sel, Some(0));
    press(&mut app, &ctx, Key::ArrowUp);
    assert_eq!(app.sel, Some(1));

    drop(app);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn r27_review_verdict_strip_renders_fair_and_not_fair_controls() {
    let dir = std::env::temp_dir().join(format!("mc-r27-ui-{}", std::process::id()));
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
        id: 261,
        class: "Rogue".into(),
        name: "Subtlety".into(),
    };
    app.report.matches = vec![
        Match {
            id: "cal-m1".into(),
            date: "12/14/2026 12:00:00.000-8".into(),
            bracket: "3v3".into(),
            map: "Nagrand Arena".into(),
            own: own.clone(),
            complete: true,
            result: Outcome::Loss,
            rounds: vec![Round {
                id: "cal-r1".into(),
                date: "12/14/2026 12:00:00.000-8".into(),
                bracket: "3v3".into(),
                map: "Nagrand Arena".into(),
                duration_ms: 90_000,
                complete: true,
                has_end: true,
                result: Outcome::Loss,
                own,
                rules: (engine::RULE_VERSION, engine::DATA_REVISION),
                slips: vec![engine::Slip {
                    rule: "ctl.stacked".into(),
                    at_ms: 25_000,
                    impact: engine::MistakeImpact::High,
                    confidence: "High".into(),
                    spell_id: 1833,
                    spell_name: "Cheap Shot".into(),
                    target: None,
                    fact: "Cheap Shot overlapped Hammer of Justice on Holy Priest with 2.1 s left."
                        .into(),
                    tip: "Wait until Hammer of Justice is about to fade.".into(),
                }],
                ..Default::default()
            }],
            ..Default::default()
        }
        .into(),
    ];
    app.report.records = engine::records(&app.report.matches);
    app.caches.bump_report();
    app.open(0);
    let txt = frame(&mut app, &ctx, egui::vec2(1440.0, 900.0));
    assert!(
        txt.contains("Fair"),
        "Review verdict strip must show Fair control: {txt}"
    );
    assert!(
        txt.contains("Not fair"),
        "Review verdict strip must show Not fair control: {txt}"
    );

    drop(app);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn synthetic_trends_and_round_strip_render_cleanly() {
    let dir = std::env::temp_dir().join(format!("mc-syn-trends-{}", std::process::id()));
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
    let own = engine::Spec {
        id: 254,
        class: "Hunter".into(),
        name: "Marksmanship".into(),
    };
    let mage = engine::Spec {
        id: 64,
        class: "Mage".into(),
        name: "Frost".into(),
    };
    let mk_round = |idx: usize, res: Outcome| engine::Round {
        id: format!("syn-shuf-r{idx}"),
        date: "12/14/2026 12:00:00.000-8".into(),
        bracket: "Shuffle".into(),
        map: "Mugambala".into(),
        duration_ms: 95_000,
        active_ms: 90_000,
        complete: true,
        has_end: idx == 5,
        result: res,
        own: own.clone(),
        enemies: vec![mage.clone()],
        replay: engine::Replay {
            build: engine::VERIFIED_BUILDS[0].into(),
            ..Default::default()
        },
        rules: (engine::RULE_VERSION, engine::DATA_REVISION),
        kicks: vec![engine::Kick {
            at_ms: 15_000,
            spell: "Counter Shot".into(),
            landed: true,
            reason: "Interrupted Polymorph.".into(),
            outcome: Some(engine::KickOutcome::Interrupted {
                spell: "Polymorph".into(),
            }),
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
    let rounds = vec![
        mk_round(0, Outcome::Loss),
        mk_round(1, Outcome::Loss),
        mk_round(2, Outcome::Win),
        mk_round(3, Outcome::Win),
        mk_round(4, Outcome::Win),
        mk_round(5, Outcome::Win),
    ];
    app.report.matches = vec![
        Match {
            id: "syn-shuf-1".into(),
            date: "12/14/2026 12:00:00.000-8".into(),
            bracket: "Shuffle".into(),
            map: "Mugambala".into(),
            own: own.clone(),
            complete: true,
            result: Outcome::Win,
            rounds,
            ..Default::default()
        }
        .into(),
    ];
    app.report.records = engine::records(&app.report.matches);
    app.caches.bump_report();

    let size = egui::vec2(1440.0, 900.0);
    app.page = Page::Matches;
    frame(&mut app, &ctx, size);
    let matches_txt = frame(&mut app, &ctx, size);
    for seg in ["R1 L", "R2 L", "R3 W", "R4 W", "R5 W", "R6 W"] {
        assert!(matches_txt.contains(seg), "missing {seg}: {matches_txt}");
    }

    app.page = Page::Trends;
    frame(&mut app, &ctx, size);
    let trends_txt = frame(&mut app, &ctx, size);
    for expected in [
        "TOUGHEST MATCHUP",
        "Frost Mage",
        "FIX ONE THING",
        "MISTAKE TREND",
        "PREVENTABLE & FIRST DEATHS",
        "COUNTER SHOT DISCIPLINE",
        "CONTROL & TRINKET TEMPO",
    ] {
        assert!(
            trends_txt.contains(expected),
            "missing {expected}: {trends_txt}"
        );
    }

    drop(app);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn t03_g1_d2_dismissing_last_active_lower_ranked_save_keeps_verdict_strip_anchored() {
    let dir = std::env::temp_dir().join(format!("mc-t03-g1d2-{}", std::process::id()));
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

    let owner = engine::Participant {
        side: engine::Side::Owner,
        slot: 1,
        spec: engine::Spec {
            id: 70,
            class: "Paladin".into(),
            name: "Retribution".into(),
        },
    };
    let fact_top = "Divine Shield was estimated ready for you when you died after Chaos Bolt.";
    let fact_low =
        "Shield of Vengeance was estimated ready for you when you died after Chaos Bolt.";
    let round = engine::Round {
        id: "r-g1d2".into(),
        date: "12/14/2026 12:00:00.000-8".into(),
        bracket: "3v3".into(),
        map: "Nagrand Arena".into(),
        duration_ms: 90_000,
        active_ms: 85_000,
        complete: true,
        has_end: true,
        result: Outcome::Loss,
        own: owner.spec.clone(),
        replay: engine::Replay {
            build: engine::VERIFIED_BUILDS[0].into(),
            ..Default::default()
        },
        rules: (engine::RULE_VERSION, engine::DATA_REVISION),
        death_findings: vec![
            engine::DeathFinding {
                rule: engine::DeathRule::D1,
                actor: owner.clone(),
                victim: owner.clone(),
                spell_id: 642,
                spell: "Divine Shield".into(),
                lethal_source: "Chaos Bolt".into(),
                distance_yd: None,
                finding: engine::Finding {
                    round: 1,
                    at_ms: 50_000,
                    fact: fact_top.into(),
                    confidence: "Medium".into(),
                    tip: "Divine Shield was estimated ready before Chaos Bolt -> press earlier."
                        .into(),
                    ..Default::default()
                },
            },
            engine::DeathFinding {
                rule: engine::DeathRule::D2,
                actor: owner.clone(),
                victim: owner.clone(),
                spell_id: 184662,
                spell: "Shield of Vengeance".into(),
                lethal_source: "Chaos Bolt".into(),
                distance_yd: None,
                finding: engine::Finding {
                    round: 1,
                    at_ms: 50_000,
                    fact: fact_low.into(),
                    confidence: "Low".into(),
                    tip: "Shield of Vengeance was estimated ready before Chaos Bolt -> press earlier."
                        .into(),
                    ..Default::default()
                },
            },
        ],
        ..Default::default()
    };

    // Legacy partial dismissal: top-ranked Divine Shield was ALREADY individually dismissed in v6.
    app.calibration
        .toggle(
            &dir,
            &round.id,
            50_000,
            "death.d1",
            fact_top,
            crate::paths::CalibrationVerdict::NotFair,
        )
        .unwrap();
    app.bump_filter_gen();

    app.report.matches = vec![
        Match {
            id: "m-g1d2".into(),
            date: "12/14/2026 12:00:00.000-8".into(),
            bracket: "3v3".into(),
            map: "Nagrand Arena".into(),
            own: owner.spec,
            complete: true,
            result: Outcome::Loss,
            rounds: vec![round.clone()],
            ..Default::default()
        }
        .into(),
    ];
    app.report.records = engine::records(&app.report.matches);
    app.caches.bump_report();
    app.open(0);

    // Before dismissing B: active list shows only lower-ranked Shield of Vengeance.
    let before = app.cached_mistakes_with_dismissed(&round);
    assert_eq!(before.len(), 1);
    assert!(!before[0].dismissed);
    assert_eq!(before[0].text, fact_low);

    // Dismiss the last active lower-ranked save B via `toggle_calibration`.
    let b = before[0].clone();
    app.toggle_calibration(
        &round.id,
        &b,
        crate::paths::CalibrationVerdict::NotFair,
        1.0,
    );

    // After dismissing B: group re-projects top-ranked Divine Shield as dismissed (`member_keys` holds both).
    let after = app.cached_mistakes_with_dismissed(&round);
    assert_eq!(after.len(), 1);
    assert!(after[0].dismissed);
    assert_eq!(after[0].text, fact_top);
    assert!(
        after[0]
            .member_keys
            .iter()
            .any(|(r, f)| r == "death.d2" && f == fact_low)
    );

    // G1-D2: Review renders the anchored verdict strip attached to projected dismissed row A!
    let txt = frame(&mut app, &ctx, egui::vec2(1440.0, 900.0));
    assert!(
        txt.contains("Dismissed locally — click Not fair again to restore"),
        "G1-D2: anchored verdict strip must stay attached after group re-projects top-ranked save: {txt}"
    );
    assert!(
        txt.contains(fact_top),
        "G1-D2: anchored strip must display projected top-ranked save text: {txt}"
    );
    assert!(
        !txt.contains("No mistake at this second."),
        "G1-D2: verdict strip must not detach: {txt}"
    );

    // Clicking Not fair again on the projected dismissed row restores BOTH saves in one click (G1-D1 + G1-D2).
    let projected_a = after[0].clone();
    app.toggle_calibration(
        &round.id,
        &projected_a,
        crate::paths::CalibrationVerdict::NotFair,
        2.0,
    );
    assert!(app.calibration.entries.is_empty());
    let restored_txt = frame(&mut app, &ctx, egui::vec2(1440.0, 900.0));
    assert!(restored_txt.contains("also estimated ready: Shield of Vengeance"));

    drop(app);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn t03_review_sorting_filtering_confidence_dismissal_cooldowns_and_caches() {
    let dir = std::env::temp_dir().join(format!("mc-t03-review-{}", std::process::id()));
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

    let own = engine::Spec {
        id: 254,
        class: "Hunter".into(),
        name: "Marksmanship".into(),
    };
    let owner = engine::Participant {
        side: engine::Side::Owner,
        slot: 1,
        spec: own.clone(),
    };
    let r = engine::Round {
        id: "r-t03-main".into(),
        date: "12/14/2026 12:00:00.000-8".into(),
        bracket: "3v3".into(),
        map: "Nagrand Arena".into(),
        duration_ms: 95_000,
        active_ms: 90_000,
        complete: true,
        has_end: true,
        result: Outcome::Loss,
        own: own.clone(),
        replay: engine::Replay {
            build: engine::VERIFIED_BUILDS[0].into(),
            ..Default::default()
        },
        rules: (engine::RULE_VERSION, engine::DATA_REVISION),
        cooldowns: vec![
            engine::Cooldown {
                id: 109248,
                spell: "Binding Shot".into(),
                category: "control".into(),
                uses: 1,
                cd_ms: 45_000,
                longest_unused_ms: 90_000,
                ready_unused_ms: Some(90_000),
                ..Default::default()
            },
            engine::Cooldown {
                id: 213691,
                spell: "Scatter Shot".into(),
                category: "control".into(),
                uses: 0,
                cd_ms: 30_000,
                longest_unused_ms: 70_000,
                ready_unused_ms: Some(70_000),
                ..Default::default()
            },
        ],
        all_findings: vec![engine::Finding {
            round: 1,
            at_ms: 10_000,
            fact: "No Scatter Shot cast was logged in 90 s of combat.".into(),
            confidence: "High".into(),
            tip: "Scatter Shot was estimated ready -> press earlier.".into(),
            kind: Some(engine::FindingKind::UnusedCooldown {
                spell_id: 213691,
                spell: "Scatter Shot".into(),
                seconds: 90,
            }),
        }],
        slips: vec![
            engine::Slip {
                rule: "ctl.empty".into(),
                at_ms: 15_000,
                impact: engine::MistakeImpact::Opportunity,
                confidence: "Low".into(),
                spell_id: 213691,
                spell_name: "Scatter Shot".into(),
                target: None,
                fact: "Scatter Shot on Frost Mage logged no control aura or miss event.".into(),
                tip: "Check for blink or line of sight.".into(),
            },
            engine::Slip {
                rule: "ctl.walled".into(),
                at_ms: 30_000,
                impact: engine::MistakeImpact::High,
                confidence: "High".into(),
                spell_id: 19577,
                spell_name: "Intimidation".into(),
                target: None,
                fact: "Intimidation did nothing. Frost Mage had already taken two stuns.".into(),
                tip: "Wait for stun reset.".into(),
            },
        ],
        death_findings: vec![engine::DeathFinding {
            rule: engine::DeathRule::D1,
            actor: owner.clone(),
            victim: owner,
            spell_id: 186265,
            spell: "Aspect of the Turtle".into(),
            lethal_source: "Chaos Bolt".into(),
            distance_yd: None,
            finding: engine::Finding {
                round: 1,
                at_ms: 85_000,
                fact: "Aspect of the Turtle was estimated ready for you when you died after Chaos Bolt."
                    .into(),
                confidence: "Medium".into(),
                tip: "Aspect of the Turtle was estimated ready -> press earlier.".into(),
                ..Default::default()
            },
        }],
        ..Default::default()
    };
    app.report.matches = vec![
        Match {
            id: "m-t03-main".into(),
            date: "12/14/2026 12:00:00.000-8".into(),
            bracket: "3v3".into(),
            map: "Nagrand Arena".into(),
            own,
            complete: true,
            result: Outcome::Loss,
            rounds: vec![r.clone()],
            ..Default::default()
        }
        .into(),
    ];
    app.report.records = engine::records(&app.report.matches);
    app.caches.bump_report();
    app.open(0);

    // 1. Impact-first sorting: Critical (85s) -> High (30s) -> Opportunity (10s) -> Opportunity (15s).
    let sorted = app.cached_mistakes_with_dismissed(&r);
    assert_eq!(sorted.len(), 4);
    assert_eq!(sorted[0].impact, crate::model::Impact::Critical);
    assert_eq!(sorted[1].impact, crate::model::Impact::High);
    assert_eq!(sorted[2].impact, crate::model::Impact::Opportunity);
    assert_eq!(sorted[2].at_ms, 10_000);
    assert_eq!(sorted[3].impact, crate::model::Impact::Opportunity);
    assert_eq!(sorted[3].at_ms, 15_000);

    // 2. Render Review with `All`: LOW CONFIDENCE badge renders for ctl.empty.
    let txt_all = frame(&mut app, &ctx, egui::vec2(1440.0, 900.0));
    assert!(
        txt_all.contains("LOW CONFIDENCE"),
        "missing LOW CONFIDENCE: {txt_all}"
    );

    // 3. Switch to `Critical + High`: hides 2 Opportunity mistakes with Show all reset cue.
    app.set_review_impact_filter(crate::paths::ImpactFilter::CriticalHigh);
    let txt_hi = frame(&mut app, &ctx, egui::vec2(1440.0, 900.0));
    assert!(
        txt_hi.contains("Showing Critical + High (2 Opportunity hidden"),
        "expected hidden Opportunity notice: {txt_hi}"
    );
    assert!(txt_hi.contains("Show all"));
    app.set_review_impact_filter(crate::paths::ImpactFilter::All);

    // 4. Cache invalidation (`filter_gen`) across Matches, Review, and Trends on dismissal + muting.
    let m_cache_1 = app.ensure_matches_cache();
    let t_cache_1 = app.ensure_trends_cache(1_800_000_000_000);
    assert_eq!(t_cache_1.insights.trend.total_mistakes, 4);

    // Dismiss the High-impact ctl.walled mistake.
    let walled = sorted[1].clone();
    app.toggle_calibration(
        &r.id,
        &walled,
        crate::paths::CalibrationVerdict::NotFair,
        1.0,
    );
    let m_cache_2 = app.ensure_matches_cache();
    let t_cache_2 = app.ensure_trends_cache(1_800_000_000_000);
    assert!(m_cache_2.recomputes > m_cache_1.recomputes);
    assert!(t_cache_2.recomputes > t_cache_1.recomputes);
    assert_eq!(t_cache_2.insights.trend.total_mistakes, 3);

    // Show dismissed (1) chip renders; turning show_dismissed ON renders card's DISMISSED badge
    // distinctly from the verdict strip (F4d: focus an active card so strip has no DISMISSED text).
    let txt_dis_off = frame(&mut app, &ctx, egui::vec2(1440.0, 900.0));
    assert!(txt_dis_off.contains("Show dismissed (1)"));
    assert!(txt_dis_off.contains("Dismissed locally — click Not fair again to restore"));
    app.pick_finding(0, &sorted[0], 1.5);
    app.show_dismissed = true;
    let txt_dis_on = frame(&mut app, &ctx, egui::vec2(1440.0, 900.0));
    assert!(
        !txt_dis_on.contains("Dismissed locally"),
        "verdict strip must show active card, not dismissed banner: {txt_dis_on}"
    );
    assert!(
        txt_dis_on.lines().any(|l| l.trim() == "DISMISSED"),
        "card DISMISSED pill must render distinctly from verdict strip: {txt_dis_on}"
    );
    app.show_dismissed = false;

    // 5. F4(e): Cooldowns tab UI-level check: when `cd.unused` is active, flagged Scatter Shot
    // (70s unused) sorts ABOVE unflagged Binding Shot (90s unused); muting `cd.unused` clears
    // the highlight and re-sorts Binding Shot above Scatter Shot on screen!
    app.tab = crate::app::ReviewTab::Cooldowns;
    let cd_before = frame(&mut app, &ctx, egui::vec2(1440.0, 900.0));
    let pos_scatter_before = cd_before
        .find("Scatter Shot")
        .expect("Scatter Shot visible in Cooldowns tab");
    let pos_binding_before = cd_before
        .find("Binding Shot")
        .expect("Binding Shot visible in Cooldowns tab");
    assert!(
        pos_scatter_before < pos_binding_before,
        "flagged cd.unused Scatter Shot must sort before higher-unused Binding Shot:\n{cd_before}"
    );
    app.toggle_muted_rule("cd.unused");
    let cd_after = frame(&mut app, &ctx, egui::vec2(1440.0, 900.0));
    let pos_scatter_after = cd_after
        .find("Scatter Shot")
        .expect("Scatter Shot visible in Cooldowns tab after mute");
    let pos_binding_after = cd_after
        .find("Binding Shot")
        .expect("Binding Shot visible in Cooldowns tab after mute");
    assert!(
        pos_binding_after < pos_scatter_after,
        "muting cd.unused must clear Cooldowns highlight so Binding Shot (90s) sorts above Scatter Shot (70s):\n{cd_after}"
    );

    // 6. F4(f): `--finding N` (`args.focus`) indexes into the Impact-sorted active list.
    // Raw unsorted order has [Critical 85s, Opportunity 10s, Opportunity 15s, High 30s];
    // Impact-sorted order has [Critical 85s, High 30s, Opportunity 10s, Opportunity 15s].
    // Index 2 distinguishes sorted (30s High) from unsorted (10s Opportunity)!
    app.reset_muted_rules();
    // Restore walled so all 4 mistakes are active.
    app.toggle_calibration(
        &r.id,
        &walled,
        crate::paths::CalibrationVerdict::NotFair,
        2.0,
    );
    app.pending_args = Some(crate::Args {
        focus: Some(2),
        ..Default::default()
    });
    app.apply_args();
    assert_eq!(
        app.focus.as_ref().map(|f| f.at_ms),
        Some(30_000),
        "--focus 2 must select the 2nd Impact-sorted mistake (High at 30s, not raw index 2 at 10s)"
    );

    drop(app);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn t03_review_six_empty_states_mixed_precedence_and_matches_bg_badge() {
    let dir = std::env::temp_dir().join(format!("mc-t03-empty-{}", std::process::id()));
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
    let own = engine::Spec {
        id: 254,
        class: "Hunter".into(),
        name: "Marksmanship".into(),
    };
    let mk_m = |id: &str, r: engine::Round| {
        Match {
            id: id.into(),
            date: "12/14/2026 12:00:00.000-8".into(),
            bracket: r.bracket.clone(),
            map: "Nagrand Arena".into(),
            own: own.clone(),
            complete: true,
            result: Outcome::Win,
            rounds: vec![r],
            ..Default::default()
        }
        .into()
    };
    let base_round = |id: &str, bracket: &str, build: &str| engine::Round {
        id: id.into(),
        date: "12/14/2026 12:00:00.000-8".into(),
        bracket: bracket.into(),
        map: "Nagrand Arena".into(),
        duration_ms: 90_000,
        active_ms: 85_000,
        complete: true,
        has_end: true,
        result: Outcome::Win,
        own: own.clone(),
        replay: engine::Replay {
            build: build.into(),
            ..Default::default()
        },
        rules: (engine::RULE_VERSION, engine::DATA_REVISION),
        ..Default::default()
    };

    // Match 0: BG Blitz round (Priority 1 + Matches "Auto-log only" badge)
    let r_bg = base_round("r-bg", "Blitz", engine::VERIFIED_BUILDS[0]);
    // Match 1: Unverified build (Priority 2)
    let r_unv = base_round("r-unv", "3v3", "12.9.9");
    // Match 2: Mixed state (1 dismissed High + 1 Opportunity filtered by Critical+High -> Priority 3 + Show dismissed (1), A2!)
    let mut r_mix = base_round("r-mix", "3v3", engine::VERIFIED_BUILDS[0]);
    let walled_fact = "Intimidation did nothing. Frost Mage had already taken two stuns.";
    r_mix.slips = vec![
        engine::Slip {
            rule: "ctl.walled".into(),
            at_ms: 20_000,
            impact: engine::MistakeImpact::High,
            confidence: "High".into(),
            spell_id: 19577,
            spell_name: "Intimidation".into(),
            target: None,
            fact: walled_fact.into(),
            tip: "Wait for stun reset.".into(),
        },
        engine::Slip {
            rule: "ctl.empty".into(),
            at_ms: 35_000,
            impact: engine::MistakeImpact::Opportunity,
            confidence: "Low".into(),
            spell_id: 213691,
            spell_name: "Scatter Shot".into(),
            target: None,
            fact: "Scatter Shot logged no aura.".into(),
            tip: "Check blink or LoS.".into(),
        },
    ];
    // Match 3: Clean verified Arena round (Priority 6)
    let r_clean = base_round("r-clean", "3v3", engine::VERIFIED_BUILDS[0]);

    app.report.matches = vec![
        mk_m("m-bg", r_bg),
        mk_m("m-unv", r_unv),
        mk_m("m-mix", r_mix.clone()),
        mk_m("m-clean", r_clean),
    ];
    app.report.records = engine::records(&app.report.matches);
    app.caches.bump_report();

    // Matches view shows "Auto-log only" for BG match.
    app.page = Page::Matches;
    let m_txt = frame(&mut app, &ctx, egui::vec2(1440.0, 900.0));
    assert!(
        m_txt.contains("Auto-log only"),
        "BG row must say Auto-log only: {m_txt}"
    );

    // Priority 1: BG round empty state.
    app.open(0);
    let t1 = frame(&mut app, &ctx, egui::vec2(1440.0, 900.0));
    assert!(t1.contains(
        "Battleground auto-log only. Arena coaching rules do not run on Battleground rounds."
    ));

    // Priority 2: Unverified build empty state.
    app.open(1);
    let t2 = frame(&mut app, &ctx, egui::vec2(1440.0, 900.0));
    assert!(
        t2.contains(
            "Analysis unavailable for build 12.9.9. Coaching pauses until this patch's spell tables are verified"
        ),
        "unexpected unverified build text: {t2}"
    );

    // Priority 3 (A2 mixed precedence): 1 dismissed + 1 Opportunity filtered under Critical+High.
    app.open(2);
    app.calibration
        .toggle(
            &dir,
            &r_mix.id,
            20_000,
            "ctl.walled",
            walled_fact,
            crate::paths::CalibrationVerdict::NotFair,
        )
        .unwrap();
    app.bump_filter_gen();
    app.set_review_impact_filter(crate::paths::ImpactFilter::CriticalHigh);
    let t3 = frame(&mut app, &ctx, egui::vec2(1440.0, 900.0));
    assert!(
        t3.contains("No Critical or High mistakes (1 Opportunity hidden"),
        "A2: mixed state must render Priority 3 impact-filter notice: {t3}"
    );
    assert!(
        t3.contains("Show dismissed (1)"),
        "A2: Show dismissed (1) chip must stay visible in header: {t3}"
    );
    assert!(!t3.contains("Clean round"));

    // Priority 4: All unmuted mistakes dismissed (mute ctl.empty so only dismissed ctl.walled remains, filter = All).
    app.set_review_impact_filter(crate::paths::ImpactFilter::All);
    app.toggle_muted_rule("ctl.empty");
    let t4 = frame(&mut app, &ctx, egui::vec2(1440.0, 900.0));
    assert!(t4.contains("All mistakes in this round are dismissed (1 dismissed"));

    // Priority 5: Muted-only (mute ctl.walled too so 0 unmuted while raw > 0).
    app.toggle_muted_rule("ctl.walled");
    let t5 = frame(&mut app, &ctx, egui::vec2(1440.0, 900.0));
    assert!(t5.contains("No mistakes shown with your current Coaching rules settings."));

    // Priority 6: Clean verified Arena round.
    app.reset_muted_rules();
    app.open(3);
    let t6 = frame(&mut app, &ctx, egui::vec2(1440.0, 900.0));
    assert!(t6.contains("Clean round. No mistakes flagged."));

    drop(app);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn t04_locked_a3_copy_mistakes_vocabulary_dynamic_verified_builds_and_export_privacy() {
    let dir = std::env::temp_dir().join(format!("mc-t04-a3-copy-{}", std::process::id()));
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
    let own = engine::Spec {
        id: 254,
        class: "Hunter".into(),
        name: "Marksmanship".into(),
    };
    let mk_slip = |at_ms, rule: &str, fact: &str| engine::Slip {
        rule: rule.into(),
        at_ms,
        impact: engine::MistakeImpact::High,
        confidence: "High".into(),
        spell_id: 19577,
        spell_name: "Intimidation".into(),
        target: None,
        fact: fact.into(),
        tip: "Wait for stun DR reset -> track enemy stuns.".into(),
    };

    // 1. Matches badges: "No mistakes" (partial clean shuffle), "1 mistake", "2 mistakes".
    let partial_shuffle = Match {
        id: "m-partial".into(),
        date: "12/14/2026 12:00:00.000-8".into(),
        bracket: "Shuffle".into(),
        map: "Mugambala".into(),
        own: own.clone(),
        complete: false,
        result: Outcome::Win,
        rounds: vec![engine::Round {
            id: "r-partial".into(),
            date: "12/14/2026 12:00:00.000-8".into(),
            bracket: "Shuffle".into(),
            map: "Mugambala".into(),
            duration_ms: 60_000,
            complete: true,
            result: Outcome::Win,
            own: own.clone(),
            replay: engine::Replay {
                build: engine::VERIFIED_BUILDS[0].into(),
                ..Default::default()
            },
            rules: (engine::RULE_VERSION, engine::DATA_REVISION),
            ..Default::default()
        }],
        ..Default::default()
    };
    let one_mistake = Match {
        id: "m-one".into(),
        date: "12/14/2026 12:10:00.000-8".into(),
        bracket: "3v3".into(),
        map: "Nagrand Arena".into(),
        own: own.clone(),
        complete: true,
        result: Outcome::Loss,
        rounds: vec![engine::Round {
            id: "r-one".into(),
            date: "12/14/2026 12:10:00.000-8".into(),
            bracket: "3v3".into(),
            map: "Nagrand Arena".into(),
            duration_ms: 80_000,
            complete: true,
            result: Outcome::Loss,
            own: own.clone(),
            replay: engine::Replay {
                build: engine::VERIFIED_BUILDS[0].into(),
                ..Default::default()
            },
            rules: (engine::RULE_VERSION, engine::DATA_REVISION),
            slips: vec![mk_slip(20_000, "ctl.walled", "Intimidation walled.")],
            ..Default::default()
        }],
        ..Default::default()
    };
    let two_mistakes = Match {
        id: "m-two".into(),
        date: "12/14/2026 12:20:00.000-8".into(),
        bracket: "3v3".into(),
        map: "Dalaran Sewers".into(),
        own: own.clone(),
        complete: true,
        result: Outcome::Loss,
        rounds: vec![engine::Round {
            id: "r-two".into(),
            date: "12/14/2026 12:20:00.000-8".into(),
            bracket: "3v3".into(),
            map: "Dalaran Sewers".into(),
            duration_ms: 80_000,
            complete: true,
            result: Outcome::Loss,
            own: own.clone(),
            replay: engine::Replay {
                build: engine::VERIFIED_BUILDS[0].into(),
                ..Default::default()
            },
            rules: (engine::RULE_VERSION, engine::DATA_REVISION),
            slips: vec![
                mk_slip(20_000, "ctl.walled", "Intimidation walled 1."),
                mk_slip(40_000, "ctl.walled", "Intimidation walled 2."),
            ],
            ..Default::default()
        }],
        ..Default::default()
    };
    // Unverified build round for Trends dynamic VERIFIED_BUILDS copy check.
    let unverified = Match {
        id: "m-unv".into(),
        date: "12/14/2026 12:30:00.000-8".into(),
        bracket: "3v3".into(),
        map: "Nagrand Arena".into(),
        own,
        complete: true,
        result: Outcome::Loss,
        rounds: vec![engine::Round {
            id: "r-unv".into(),
            date: "12/14/2026 12:30:00.000-8".into(),
            bracket: "3v3".into(),
            map: "Nagrand Arena".into(),
            duration_ms: 80_000,
            complete: true,
            result: Outcome::Loss,
            replay: engine::Replay {
                build: "12.9.9".into(),
                ..Default::default()
            },
            rules: (engine::RULE_VERSION, engine::DATA_REVISION),
            ..Default::default()
        }],
        ..Default::default()
    };

    app.report.matches = vec![
        partial_shuffle.into(),
        one_mistake.into(),
        two_mistakes.into(),
        unverified.into(),
    ];
    app.report.records = engine::records(&app.report.matches);
    app.caches.bump_report();

    app.page = Page::Matches;
    let m_txt = frame(&mut app, &ctx, egui::vec2(1440.0, 900.0));
    assert!(
        m_txt.contains("No mistakes"),
        "expected No mistakes: {m_txt}"
    );
    assert!(m_txt.contains("1 mistake"), "expected 1 mistake: {m_txt}");
    assert!(m_txt.contains("2 mistakes"), "expected 2 mistakes: {m_txt}");
    assert!(!m_txt.contains("No findings"));
    assert!(!m_txt.contains("1 finding"));
    assert!(!m_txt.contains("2 findings"));

    // 2. Review footer uses "Click a mistake or marker" (no stray "finding").
    app.open(1);
    let r_txt = frame(&mut app, &ctx, egui::vec2(1440.0, 900.0));
    assert!(r_txt.contains("Click a mistake or marker"));
    assert!(!r_txt.contains("Click a finding or marker"));

    // 3. Trends dynamic VERIFIED_BUILDS copy & zero hardcoded "12.1.7" in trends_view.rs source.
    let trends_src = include_str!("../trends_view.rs");
    assert!(
        !trends_src.contains("12.1.7"),
        "trends_view.rs must not hardcode 12.1.7 anywhere"
    );
    assert!(
        !trends_src.contains("SAME SLIP"),
        "trends_view.rs must use SAME MISTAKE, not SAME SLIP"
    );

    // 4. Export success toast carries raw-log privacy warning.
    app.exports
        .tx
        .send(crate::export::ExportOutcome::Exported {
            match_id: "m-one".into(),
            path: dir.join("match.zip"),
            file_name: "match.zip".into(),
            size_bytes: 2048,
        })
        .unwrap();
    let toast = app
        .exports
        .poll(&app.report.matches, 1.0)
        .expect("export toast expected");
    assert!(
        toast.text.contains("raw combat logs") && toast.text.contains("private tickets"),
        "export success toast must warn about raw combat logs & private tickets: {}",
        toast.text
    );

    drop(app);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Render one frame and return both flattened text and `(text, bounding_rect)` for every text shape.
fn frame_with_text_rects(
    app: &mut App,
    ctx: &egui::Context,
    size: egui::Vec2,
    events: Vec<egui::Event>,
) -> (String, Vec<(String, egui::Rect)>) {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(Default::default(), size)),
        events,
        ..Default::default()
    };
    let mut host = eframe::Frame::_new_kittest();
    let mut out = ctx.run_ui(input, |ui| eframe::App::ui(app, ui, &mut host));
    out.textures_delta.clear();
    fn walk(shape: &egui::Shape, text: &mut String, rects: &mut Vec<(String, egui::Rect)>) {
        match shape {
            egui::Shape::Text(t) => {
                let s = t.galley.text().to_string();
                let r = t
                    .galley
                    .rows
                    .iter()
                    .find(|row| !row.glyphs.is_empty())
                    .map(|row| row.rect().translate(t.pos.to_vec2()))
                    .unwrap_or_else(|| egui::Rect::from_min_size(t.pos, t.galley.size()));
                text.push_str(&s);
                text.push('\n');
                rects.push((s, r));
            }
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, text, rects)),
            _ => {}
        }
    }
    let mut text = String::new();
    let mut rects = Vec::new();
    out.shapes
        .iter()
        .for_each(|s| walk(&s.shape, &mut text, &mut rects));
    (text, rects)
}

/// Simulate a primary mouse click at `pos` over egui frames (hover, press, release) and return final text.
fn click_at(app: &mut App, ctx: &egui::Context, size: egui::Vec2, pos: egui::Pos2) -> String {
    let _ = frame_with_text_rects(app, ctx, size, vec![egui::Event::PointerMoved(pos)]);
    let _ = frame_with_text_rects(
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
    let _ = frame_with_text_rects(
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
    frame(app, ctx, size)
}

#[test]
fn f2_show_dismissed_under_critical_high_reveals_dismissed_opportunity_row() {
    use crate::paths::{CalibrationVerdict, ImpactFilter};
    use engine::{Match, MistakeImpact, Outcome, Slip, Spec};

    let dir = std::env::temp_dir().join(format!(
        "nem-f2-show-dismissed-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let logs = dir.join("logs");
    std::fs::create_dir_all(&logs).unwrap();
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let args = crate::Args {
        no_detect: true,
        logs: Some(logs),
        ..Default::default()
    };
    let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());
    wait_db(&mut app);

    let own = Spec {
        id: 70,
        class: "Paladin".into(),
        name: "Retribution".into(),
    };
    let opp_fact = "Empty CC landed on an off-target without follow-up.";
    let r = engine::Round {
        id: "r-f2".into(),
        date: "12/14/2026 12:00:00.000-8".into(),
        bracket: "3v3".into(),
        map: "Nagrand Arena".into(),
        duration_ms: 90_000,
        active_ms: 90_000,
        complete: true,
        has_end: true,
        result: Outcome::Loss,
        own: own.clone(),
        replay: engine::Replay {
            build: engine::VERIFIED_BUILDS[0].into(),
            ..Default::default()
        },
        slips: vec![Slip {
            at_ms: 25_000,
            rule: "ctl.empty".into(),
            impact: MistakeImpact::Opportunity,
            confidence: "Medium".into(),
            spell_id: 853,
            spell_name: "Hammer of Justice".into(),
            target: None,
            fact: opp_fact.into(),
            tip: "Hold crowd control for a go.".into(),
        }],
        rules: (engine::RULE_VERSION, engine::DATA_REVISION),
        ..Default::default()
    };
    let m = Match {
        id: "m-f2".into(),
        date: "12/14/2026 12:00:00.000-8".into(),
        bracket: "3v3".into(),
        map: "Nagrand Arena".into(),
        own,
        complete: true,
        result: Outcome::Loss,
        rounds: vec![r.clone()],
        ..Default::default()
    };
    app.report.matches = vec![m.into()];
    app.report.records = engine::records(&app.report.matches);
    app.caches.bump_report();
    app.open(0);

    // Dismiss the single Opportunity mistake, clear focus, and enable Critical + High filter.
    let initial = app.cached_mistakes_with_dismissed(&r);
    assert_eq!(initial.len(), 1);
    app.toggle_calibration("r-f2", &initial[0], CalibrationVerdict::NotFair, 1.0);
    app.focus = None;
    app.show_dismissed = false;
    app.set_review_impact_filter(ImpactFilter::CriticalHigh);

    let size = egui::vec2(1440.0, 900.0);
    // Warm up one frame so egui's ScrollArea and horizontal_wrapped layout settle before clicking.
    let _ = frame(&mut app, &ctx, size);
    let (txt_before, rects_before) = frame_with_text_rects(&mut app, &ctx, size, Vec::new());
    assert!(
        txt_before.contains("All mistakes in this round are dismissed (1 dismissed"),
        "expected dismissed empty state before clicking Show dismissed: {txt_before}"
    );
    assert!(
        !txt_before.contains(opp_fact),
        "dismissed Opportunity card must be hidden before clicking Show dismissed"
    );

    // Click the inline "Show dismissed" link — must turn show_dismissed ON AND reset impact filter to All.
    let link_rect = rects_before
        .iter()
        .find(|(s, _)| s.trim() == "Show dismissed")
        .map(|(_, r)| *r)
        .expect("inline 'Show dismissed' link must be rendered");
    let txt_after = click_at(&mut app, &ctx, size, link_rect.center());
    assert!(
        app.show_dismissed,
        "show_dismissed must be true after click at {:?} (link_rect={:?}, all_show={:?})",
        link_rect.center(),
        link_rect,
        rects_before
            .iter()
            .filter(|(s, _)| s.contains("Show"))
            .collect::<Vec<_>>()
    );
    assert_eq!(
        app.review_impact_filter,
        ImpactFilter::All,
        "impact filter must reset to All so dismissed Opportunity row becomes visible"
    );
    assert!(
        txt_after.contains(opp_fact),
        "dismissed Opportunity card text must now be visible: {txt_after}"
    );
    assert!(
        txt_after.lines().any(|l| l.trim() == "DISMISSED"),
        "DISMISSED card badge must be visible: {txt_after}"
    );

    // Secondary path: if user switches back to Critical + High while Show dismissed is ON,
    // surface the dedicated dismissed-Opportunity hidden message + clickable Show all link.
    app.set_review_impact_filter(ImpactFilter::CriticalHigh);
    let _ = frame(&mut app, &ctx, size);
    let (txt_hidden, rects_hidden) = frame_with_text_rects(&mut app, &ctx, size, Vec::new());
    assert!(
        txt_hidden.contains("No Critical or High mistakes (1 dismissed Opportunity hidden"),
        "expected dismissed Opportunity hidden empty state: {txt_hidden}"
    );
    assert!(
        !txt_hidden.contains("All mistakes in this round are dismissed"),
        "must not show dead Show dismissed empty state when show_dismissed is already ON"
    );
    let show_all_rect = rects_hidden
        .iter()
        .find(|(s, _)| s.trim() == "Show all")
        .map(|(_, r)| *r)
        .expect("'Show all' link must be rendered");
    let txt_restored = click_at(&mut app, &ctx, size, show_all_rect.center());
    assert_eq!(app.review_impact_filter, ImpactFilter::All);
    assert!(txt_restored.contains(opp_fact));

    // Also verify clicking the header "Show dismissed (1)" chip while Critical + High is active.
    app.show_dismissed = false;
    app.set_review_impact_filter(ImpactFilter::CriticalHigh);
    let _ = frame(&mut app, &ctx, size);
    let (_, rects_chip) = frame_with_text_rects(&mut app, &ctx, size, Vec::new());
    let chip_rect = rects_chip
        .iter()
        .find(|(s, _)| s.trim() == "Show dismissed (1)")
        .map(|(_, r)| *r)
        .expect("header 'Show dismissed (1)' chip must be rendered");
    let txt_chip = click_at(&mut app, &ctx, size, chip_rect.center());
    assert!(app.show_dismissed);
    assert_eq!(app.review_impact_filter, ImpactFilter::All);
    assert!(txt_chip.contains(opp_fact));

    drop(app);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn f3_trends_cache_excludes_battleground_matches_from_records_and_charts() {
    use engine::{Cooldown, Match, Outcome, Spec, TimeWindow};

    let dir = std::env::temp_dir().join(format!(
        "nem-f3-trends-bg-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let logs = dir.join("logs");
    std::fs::create_dir_all(&logs).unwrap();
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let args = crate::Args {
        no_detect: true,
        logs: Some(logs),
        ..Default::default()
    };
    let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());
    wait_db(&mut app);

    let own = Spec {
        id: 70,
        class: "Paladin".into(),
        name: "Retribution".into(),
    };
    let make_match = |id: &str, bracket: &str, map: &str, result: Outcome, control_ms: u32| Match {
        id: id.into(),
        date: "12/14/2026 12:00:00.000-8".into(),
        bracket: bracket.into(),
        map: map.into(),
        own: own.clone(),
        complete: true,
        result,
        rounds: vec![engine::Round {
            id: format!("r-{id}"),
            date: "12/14/2026 12:00:00.000-8".into(),
            bracket: bracket.into(),
            map: map.into(),
            duration_ms: 90_000,
            active_ms: 90_000,
            control_ms,
            complete: true,
            has_end: true,
            result,
            own: own.clone(),
            replay: engine::Replay {
                build: engine::VERIFIED_BUILDS[0].into(),
                ..Default::default()
            },
            cooldowns: vec![Cooldown {
                id: 31884,
                spell: "Avenging Wrath".into(),
                category: "offense".into(),
                cd_ms: 120_000,
                uses: 0,
                longest_unused_ms: 60_000,
                ready_unused_ms: Some(60_000),
                ..Default::default()
            }],
            rules: (engine::RULE_VERSION, engine::DATA_REVISION),
            ..Default::default()
        }],
        ..Default::default()
    };

    app.report.matches = vec![
        make_match("m-arena", "3v3", "Nagrand Arena", Outcome::Win, 15_000).into(),
        make_match(
            "m-blitz",
            "Battleground Blitz",
            "Warsong Gulch",
            Outcome::Loss,
            40_000,
        )
        .into(),
        make_match(
            "m-rbg",
            "Rated Battleground",
            "Arathi Basin",
            Outcome::Loss,
            30_000,
        )
        .into(),
    ];
    app.report.records = engine::records(&app.report.matches);
    // Explicitly enable all BG log modes to confirm Trends cache excludes BGs regardless of toggle.
    app.logger.log_modes.bg_blitz = true;
    app.logger.log_modes.rated_bg = true;
    app.logger.log_modes.unrated_bg = true;
    app.rec_spec = None;
    app.rec_bracket = None;
    app.rec_window = TimeWindow::All;
    app.caches.bump_report();

    let cache = app.ensure_trends_cache(0);
    assert_eq!(
        cache.filtered_indices,
        vec![0],
        "Trends cache must exclude BG matches from filtered_indices"
    );
    assert_eq!(
        cache.records.overall.n, 1,
        "BG matches must not count toward Trends records.overall.n"
    );
    assert_eq!(
        cache.records.overall.wins, 1,
        "BG losses must not dilute Trends records.overall.wins"
    );
    assert_eq!(
        cache.unused_points.len(),
        1,
        "BG rounds must not enter Trends unused_points"
    );
    assert_eq!(cache.unused_points[0].0, 0);
    assert_eq!(
        cache.cc_points.len(),
        1,
        "BG rounds must not enter Trends cc_points"
    );
    assert_eq!(cache.cc_points[0].0, 0);
    assert_eq!(
        cache.insights.matches_count, 1,
        "BG matches must not enter Trends insights.matches_count"
    );

    drop(app);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn f4_t03_two_sibling_ui_dismiss_and_restore_safety() {
    use crate::paths::CalibrationVerdict;
    use engine::{Match, MistakeImpact, Outcome, Slip, Spec};

    let dir = std::env::temp_dir().join(format!(
        "nem-f4-two-sibling-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let logs = dir.join("logs");
    std::fs::create_dir_all(&logs).unwrap();
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let args = crate::Args {
        no_detect: true,
        logs: Some(logs),
        ..Default::default()
    };
    let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());
    wait_db(&mut app);

    let own = Spec {
        id: 65,
        class: "Paladin".into(),
        name: "Holy".into(),
    };
    let fact_a = "Root sat on Ally Priest for 5.0 s while Cleanse was ready.";
    let fact_b = "Root sat on Ally Warrior for 5.0 s while Cleanse was ready.";
    let r = engine::Round {
        id: "r-sib".into(),
        date: "12/14/2026 12:00:00.000-8".into(),
        bracket: "3v3".into(),
        map: "Nagrand Arena".into(),
        duration_ms: 90_000,
        active_ms: 90_000,
        complete: true,
        has_end: true,
        result: Outcome::Loss,
        own: own.clone(),
        replay: engine::Replay {
            build: engine::VERIFIED_BUILDS[0].into(),
            ..Default::default()
        },
        slips: vec![
            Slip {
                at_ms: 20_000,
                rule: "clr.linger".into(),
                impact: MistakeImpact::High,
                confidence: "High".into(),
                spell_id: 4987,
                spell_name: "Cleanse".into(),
                target: None,
                fact: fact_a.into(),
                tip: "Cleanse roots off your healer.".into(),
            },
            Slip {
                at_ms: 20_000,
                rule: "clr.linger".into(),
                impact: MistakeImpact::High,
                confidence: "High".into(),
                spell_id: 4987,
                spell_name: "Cleanse".into(),
                target: None,
                fact: fact_b.into(),
                tip: "Cleanse roots off your warrior.".into(),
            },
        ],
        rules: (engine::RULE_VERSION, engine::DATA_REVISION),
        ..Default::default()
    };
    let m = Match {
        id: "m-sib".into(),
        date: "12/14/2026 12:00:00.000-8".into(),
        bracket: "3v3".into(),
        map: "Nagrand Arena".into(),
        own,
        complete: true,
        result: Outcome::Loss,
        rounds: vec![r.clone()],
        ..Default::default()
    };
    app.report.matches = vec![m.into()];
    app.report.records = engine::records(&app.report.matches);
    app.caches.bump_report();
    app.open(0);

    let size = egui::vec2(1440.0, 900.0);
    let txt_initial = frame(&mut app, &ctx, size);
    assert!(txt_initial.contains(fact_a));
    assert!(txt_initial.contains(fact_b));

    let before = app.cached_mistakes_with_dismissed(&r);
    assert_eq!(before.len(), 2);
    assert_eq!(before[0].triple_count, 2);
    assert_eq!(before[1].triple_count, 2);
    let sib_a = before
        .iter()
        .find(|x| x.text == fact_a)
        .expect("sibling A")
        .clone();

    // Dismiss ONLY sibling A. Sibling B must stay active, and verdict strip must stay anchored to A.
    app.toggle_calibration("r-sib", &sib_a, CalibrationVerdict::NotFair, 1.0);
    let txt_dismissed = frame(&mut app, &ctx, size);
    assert!(
        txt_dismissed.contains(fact_b),
        "undismissed sibling B must remain visible in active feed: {txt_dismissed}"
    );
    assert!(
        txt_dismissed.contains("Show dismissed (1)"),
        "expected Show dismissed (1) chip: {txt_dismissed}"
    );
    assert!(
        txt_dismissed.contains("Dismissed locally"),
        "anchored verdict strip must stay attached to dismissed sibling A: {txt_dismissed}"
    );
    let after_dismiss = app.cached_mistakes_with_dismissed(&r);
    assert_eq!(after_dismiss.len(), 2);
    let a_after = after_dismiss.iter().find(|x| x.text == fact_a).unwrap();
    let b_after = after_dismiss.iter().find(|x| x.text == fact_b).unwrap();
    assert!(a_after.dismissed, "sibling A must be dismissed");
    assert!(!b_after.dismissed, "sibling B must remain undismissed");

    // Second click on NotFair restores sibling A without touching sibling B.
    app.toggle_calibration("r-sib", a_after, CalibrationVerdict::NotFair, 2.0);
    assert!(
        app.calibration.entries.is_empty(),
        "restoring sibling A must clear its calibration entry"
    );
    let txt_restored = frame(&mut app, &ctx, size);
    assert!(txt_restored.contains(fact_a));
    assert!(txt_restored.contains(fact_b));
    assert!(!txt_restored.contains("Show dismissed"));

    drop(app);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn f5_deaths_tab_excludes_defensive_cd_rules_when_no_death() {
    use crate::app::ReviewTab;
    use engine::{Cooldown, Finding, FindingKind, Match, Outcome, Spec};

    let dir = std::env::temp_dir().join(format!(
        "nem-f5-deaths-tab-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let logs = dir.join("logs");
    std::fs::create_dir_all(&logs).unwrap();
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let args = crate::Args {
        no_detect: true,
        logs: Some(logs),
        ..Default::default()
    };
    let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());
    wait_db(&mut app);

    let own = Spec {
        id: 70,
        class: "Paladin".into(),
        name: "Retribution".into(),
    };
    let r = engine::Round {
        id: "r-f5".into(),
        date: "12/14/2026 12:00:00.000-8".into(),
        bracket: "3v3".into(),
        map: "Nagrand Arena".into(),
        duration_ms: 90_000,
        active_ms: 90_000,
        complete: true,
        has_end: true,
        result: Outcome::Win,
        own: own.clone(),
        replay: engine::Replay {
            build: engine::VERIFIED_BUILDS[0].into(),
            ..Default::default()
        },
        death: None,
        cooldowns: vec![Cooldown {
            id: 642,
            spell: "Divine Shield".into(),
            category: "defense".into(),
            cd_ms: 210_000,
            uses: 0,
            longest_unused_ms: 85_000,
            ready_unused_ms: Some(85_000),
            ..Default::default()
        }],
        all_findings: vec![Finding {
            round: 1,
            at_ms: 10_000,
            fact: "No Divine Shield cast was logged in 85 s of combat.".into(),
            confidence: "High".into(),
            tip: "Divine Shield was estimated ready -> press earlier.".into(),
            kind: Some(FindingKind::UnusedCooldown {
                spell_id: 642,
                spell: "Divine Shield".into(),
                seconds: 85,
            }),
        }],
        rules: (engine::RULE_VERSION, engine::DATA_REVISION),
        ..Default::default()
    };
    let m = Match {
        id: "m-f5".into(),
        date: "12/14/2026 12:00:00.000-8".into(),
        bracket: "3v3".into(),
        map: "Nagrand Arena".into(),
        own,
        complete: true,
        result: Outcome::Win,
        rounds: vec![r],
        ..Default::default()
    };
    app.report.matches = vec![m.into()];
    app.report.records = engine::records(&app.report.matches);
    app.caches.bump_report();
    app.open(0);

    let size = egui::vec2(1440.0, 900.0);
    fn feed_slice(full: &str) -> &str {
        full.split("ROUND 1 TIMELINE")
            .next()
            .expect("review timeline header must render")
    }
    // Confirm the defensive cd.unused Survival mistake card appears in the Mistakes tab feed.
    app.tab = ReviewTab::Mistakes;
    let mistakes_txt = frame(&mut app, &ctx, size);
    let mistakes_feed = feed_slice(&mistakes_txt);
    assert!(
        mistakes_feed.contains("Divine Shield"),
        "expected defensive cd.unused Survival mistake card in Mistakes tab feed: {mistakes_feed}"
    );

    // Switch to Deaths tab: no death occurred, and cd.unused must NOT appear in the Deaths tab feed.
    app.tab = ReviewTab::Deaths;
    let deaths_txt = frame(&mut app, &ctx, size);
    let deaths_feed = feed_slice(&deaths_txt);
    assert!(
        deaths_feed.contains("You did not die in this round."),
        "expected no-death message in Deaths tab feed: {deaths_feed}"
    );
    assert!(
        !deaths_feed.contains("Divine Shield"),
        "defensive cd.unused must not appear in Deaths tab feed when player did not die: {deaths_feed}"
    );

    drop(app);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn t04_moment_chips_bracket_hotkeys_overlay_pins_any_focus_and_bg_timeline() {
    use crate::timeline::{
        KeyMomentKind, OverlayPin, activate_key_moment, step_moment, timeline_step_moments,
    };
    use engine::{
        Bracket, Finding, FindingKind, GoodTrade, Kick, KickOutcome, Spec, TimelineBand,
        TimelineCc, TimelineDefensive, TimelineDefensiveKind, TimelineSummary,
    };

    let dir = std::env::temp_dir().join(format!(
        "nem-t04-timeline-chips-hotkeys-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let logs = dir.join("logs");
    std::fs::create_dir_all(&logs).unwrap();
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let args = crate::Args {
        data_dir: Some(dir.clone()),
        logs: Some(logs),
        no_detect: true,
        ..Default::default()
    };
    let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());
    wait_db(&mut app);

    let own = Spec {
        id: 71,
        class: "Warrior".into(),
        name: "Arms".into(),
    };
    let arena_round = engine::Round {
        id: "r-t04-arena".into(),
        date: "12/26/2026 12:00:00.000-8".into(),
        bracket: Bracket::Arena3v3,
        map: "Nagrand Arena".into(),
        duration_ms: 120_000,
        active_ms: 110_000,
        complete: true,
        has_end: true,
        result: Outcome::Loss,
        own: own.clone(),
        replay: engine::Replay {
            build: engine::VERIFIED_BUILDS[0].into(),
            ..Default::default()
        },
        kicks: vec![Kick {
            at_ms: 55_000,
            spell: "Pummel".into(),
            target: Spec {
                id: 256,
                class: "Priest".into(),
                name: "Discipline".into(),
            },
            target_participant: None,
            landed: false,
            reason: "The kick was late by 80 ms after Fear completed.".into(),
            precognition: false,
            outcome: Some(KickOutcome::Late {
                spell: "Fear".into(),
                late_ms: 80,
            }),
        }],
        all_findings: vec![Finding {
            round: 1,
            at_ms: 55_000,
            fact:
                "You used Pummel on Disc Priest. The kick was late by 80 ms after Fear completed."
                    .into(),
            confidence: "Medium".into(),
            tip: "Kick earlier.".into(),
            kind: Some(FindingKind::KickMiss {
                spell: "Pummel".into(),
            }),
        }],
        death: Some(engine::Death {
            at_ms: 105_000,
            ..Default::default()
        }),
        timeline: Some(TimelineSummary {
            owner_deaths: vec![105_000],
            enemy_offensives: vec![TimelineBand {
                start_ms: 20_000,
                end_ms: 40_000,
                spell_id: 31884,
                spell_name: "Avenging Wrath".into(),
                caster_class: "Paladin".into(),
                caster_spec_id: 70,
            }],
            player_defensives: vec![TimelineDefensive {
                at_ms: 21_500,
                end_ms: Some(29_500),
                spell_id: 118038,
                spell_name: "Die by the Sword".into(),
                kind: TimelineDefensiveKind::Defense,
            }],
            cc_windows: vec![TimelineCc {
                start_ms: 42_000,
                end_ms: 48_000,
                spell_name: "Polymorph".into(),
                category: "incapacitate".into(),
                dr_step: 0,
                on_healer: true,
                broken: false,
            }],
            owner_hp_curve: vec![(0, 100), (50_000, 74), (103_000, 5)],
            good_trades: vec![GoodTrade {
                at_ms: 21_500,
                reaction_ms: 1_500,
                defensive_spell: "Die by the Sword".into(),
                enemy_spells: vec!["Avenging Wrath".into()],
            }],
        }),
        rules: (engine::RULE_VERSION, engine::DATA_REVISION),
        ..Default::default()
    };

    let bg_round = engine::Round {
        id: "r-t04-bg".into(),
        date: "12/26/2026 12:30:00.000-8".into(),
        bracket: Bracket::Blitz,
        map: "Arathi Basin".into(),
        duration_ms: 900_000,
        active_ms: 880_000,
        complete: true,
        has_end: true,
        result: Outcome::Win,
        own: own.clone(),
        replay: engine::Replay {
            build: engine::VERIFIED_BUILDS[0].into(),
            ..Default::default()
        },
        timeline: Some(TimelineSummary {
            owner_deaths: vec![180_000, 720_000],
            enemy_offensives: vec![TimelineBand {
                start_ms: 60_000,
                end_ms: 80_000,
                spell_id: 31884,
                spell_name: "Avenging Wrath".into(),
                caster_class: "Paladin".into(),
                caster_spec_id: 70,
            }],
            player_defensives: vec![TimelineDefensive {
                at_ms: 61_000,
                end_ms: Some(69_000),
                spell_id: 118038,
                spell_name: "Die by the Sword".into(),
                kind: TimelineDefensiveKind::Defense,
            }],
            cc_windows: vec![],
            owner_hp_curve: vec![
                (0, 100),
                (178_000, 4),
                (450_000, 92),
                (718_000, 2),
                (900_000, 88),
            ],
            good_trades: vec![GoodTrade {
                at_ms: 61_000,
                reaction_ms: 1_000,
                defensive_spell: "Die by the Sword".into(),
                enemy_spells: vec!["Avenging Wrath".into()],
            }],
        }),
        rules: (engine::RULE_VERSION, engine::DATA_REVISION),
        ..Default::default()
    };

    let arena_match = Match {
        id: "m-t04-arena".into(),
        date: arena_round.date.clone(),
        bracket: Bracket::Arena3v3,
        map: arena_round.map.clone(),
        own: own.clone(),
        complete: true,
        result: Outcome::Loss,
        rounds: vec![arena_round.clone()],
        ..Default::default()
    };
    let bg_match = Match {
        id: "m-t04-bg".into(),
        date: bg_round.date.clone(),
        bracket: Bracket::Blitz,
        map: bg_round.map.clone(),
        own,
        complete: true,
        result: Outcome::Win,
        rounds: vec![bg_round.clone()],
        ..Default::default()
    };

    app.report.matches = vec![arena_match.into(), bg_match.into()];
    app.report.records = engine::records(&app.report.matches);
    app.caches.bump_report();
    app.open(0);

    // 1. Render Arena review at 1180x720 (both collapsed and expanded) — chips & 4 tracks render.
    let min_size = egui::vec2(1180.0, 720.0);
    let txt_collapsed = frame(&mut app, &ctx, min_size);
    assert!(
        txt_collapsed.contains("Enemy Offensives"),
        "{txt_collapsed}"
    );
    assert!(
        txt_collapsed.contains("Your Defensives & Kicks"),
        "{txt_collapsed}"
    );
    assert!(txt_collapsed.contains("CC / DR Windows"), "{txt_collapsed}");
    assert!(txt_collapsed.contains("Your HP %"), "{txt_collapsed}");
    assert!(txt_collapsed.contains("Good Trade"), "{txt_collapsed}");
    app.timeline_expanded = true;
    let txt_expanded = frame(&mut app, &ctx, min_size);
    assert!(txt_expanded.contains("Enemy Offensives"), "{txt_expanded}");

    // 2. Chip sync via `activate_key_moment` -> `app.pick_finding` by `(at_ms, rule, text)` + pan centering.
    let filter = app.mistake_filter();
    let engine_mistakes = engine::round_mistakes_filtered(&arena_round, false, &filter);
    let ui_mistakes = crate::model::mistakes_filtered(&arena_round, false, &filter);
    let extra_pins = vec![OverlayPin {
        at_ms: 10_000,
        label: "Call: Swap".into(),
        text: "Swap healer".into(),
    }];
    let moments = timeline_step_moments(&arena_round, &engine_mistakes, &extra_pins);
    assert_eq!(
        moments.len(),
        5,
        "OverlayPin + GoodTrade + HealerCc + Mistake + Death"
    );

    app.timeline_zoom = 4.0; // visible span = 30s
    app.sync_timeline_pan(&arena_round.id, arena_round.duration_ms);
    app.timeline_pan_start_ms = 0; // visible [0..30s]
    let mistake_moment = moments
        .iter()
        .find(|m| matches!(m.kind, KeyMomentKind::Mistake { .. }))
        .expect("mistake moment present");
    activate_key_moment(&mut app, &arena_round, 0, mistake_moment, &ui_mistakes, 1.0);
    let f = app.focus.as_ref().expect("focus set by chip activation");
    assert_eq!(f.at_ms, 55_000);
    assert_eq!(f.pick, Some(ui_mistakes[0].key()));
    assert_eq!(f.pick_identity, Some(ui_mistakes[0].identity()));
    assert!(
        app.timeline_pan_start_ms > 0 && app.timeline_pan_start_ms <= 55_000,
        "activating off-screen chip must center pan: {}",
        app.timeline_pan_start_ms
    );

    // 3. Function-level `[` / `]` stepping over OverlayPin and all moment kinds (DN3 / MT-F11).
    app.set_focus(0, 10_000, 1.0);
    let s1 = step_moment(
        &mut app,
        &arena_round,
        0,
        &engine_mistakes,
        &ui_mistakes,
        &extra_pins,
        1,
        2.0,
    )
    .unwrap();
    assert_eq!(s1.kind, KeyMomentKind::GoodTrade);
    let s2 = step_moment(
        &mut app,
        &arena_round,
        0,
        &engine_mistakes,
        &ui_mistakes,
        &extra_pins,
        1,
        3.0,
    )
    .unwrap();
    assert_eq!(s2.kind, KeyMomentKind::HealerCc);
    let s3 = step_moment(
        &mut app,
        &arena_round,
        0,
        &engine_mistakes,
        &ui_mistakes,
        &extra_pins,
        1,
        4.0,
    )
    .unwrap();
    assert!(matches!(s3.kind, KeyMomentKind::Mistake { .. }));
    assert_eq!(
        app.focus.as_ref().and_then(|f| f.pick_identity.clone()),
        Some(ui_mistakes[0].identity())
    );
    let s4 = step_moment(
        &mut app,
        &arena_round,
        0,
        &engine_mistakes,
        &ui_mistakes,
        &extra_pins,
        1,
        5.0,
    )
    .unwrap();
    assert_eq!(s4.kind, KeyMomentKind::Death);
    // Step back all the way to OverlayPin at 10_000 ms.
    let _ = step_moment(
        &mut app,
        &arena_round,
        0,
        &engine_mistakes,
        &ui_mistakes,
        &extra_pins,
        -1,
        6.0,
    );
    let _ = step_moment(
        &mut app,
        &arena_round,
        0,
        &engine_mistakes,
        &ui_mistakes,
        &extra_pins,
        -1,
        7.0,
    );
    let _ = step_moment(
        &mut app,
        &arena_round,
        0,
        &engine_mistakes,
        &ui_mistakes,
        &extra_pins,
        -1,
        8.0,
    );
    let back_to_pin = step_moment(
        &mut app,
        &arena_round,
        0,
        &engine_mistakes,
        &ui_mistakes,
        &extra_pins,
        -1,
        9.0,
    )
    .unwrap();
    assert_eq!(back_to_pin.kind, KeyMomentKind::OverlayPin);
    assert_eq!(back_to_pin.at_ms, 10_000);

    // 4. `App::keyboard` `[` / `]` hotkeys + `!any_focus` suppression (MT-F8).
    app.set_focus(0, 21_500, 10.0);
    press(&mut app, &ctx, Key::CloseBracket);
    assert_eq!(app.focus.as_ref().map(|f| f.at_ms), Some(42_000));
    press(&mut app, &ctx, Key::OpenBracket);
    assert_eq!(app.focus.as_ref().map(|f| f.at_ms), Some(21_500));

    // When a widget has keyboard focus (`any_focus == true`), `[` / `]` must be suppressed!
    let focus_id = egui::Id::unique("test_focused_input");
    ctx.memory_mut(|m| m.request_focus(focus_id));
    press(&mut app, &ctx, Key::CloseBracket);
    assert_eq!(
        app.focus.as_ref().map(|f| f.at_ms),
        Some(21_500),
        "MT-F8: ] must be suppressed when any_focus is true"
    );
    ctx.memory_mut(|m| m.surrender_focus(focus_id));

    // 5. Switching to BG round resets pan to 0 (MT-N6), renders 4-track timeline + chips + BG banner,
    //    while Arena coaching rules stay suppressed and Trends excludes BG (MT-N1).
    assert!(app.timeline_pan_start_ms > 0);
    app.open(1);
    let bg_txt = frame(&mut app, &ctx, min_size);
    assert_eq!(
        app.timeline_pan_start_ms, 0,
        "MT-N6: switching to another round.id resets timeline pan to 0"
    );
    assert!(
        bg_txt.contains("Battleground auto-log only."),
        "MT-N1: BG banner must remain intact: {bg_txt}"
    );
    assert!(bg_txt.contains("Enemy Offensives"), "{bg_txt}");
    assert!(bg_txt.contains("Good Trade"), "{bg_txt}");
    assert!(
        engine::round_mistakes_filtered(&bg_round, false, &filter).is_empty(),
        "Arena coaching rules must stay suppressed on BG"
    );
    let trends = app.ensure_trends_cache(0);
    assert!(
        trends
            .filtered_indices
            .iter()
            .all(|&idx| !app.report.matches[idx].bracket.is_bg()),
        "Trends must continue excluding BG matches"
    );

    drop(app);
    let _ = std::fs::remove_dir_all(&dir);
}
