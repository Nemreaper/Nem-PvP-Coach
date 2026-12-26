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
        for word in ["NEM ", "Matches", "Review", "Trends", "Settings"] {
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
