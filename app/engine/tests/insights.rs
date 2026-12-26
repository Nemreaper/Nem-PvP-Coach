//! End-to-end insight tests (I1–I6 + below-minimum cases) against a temp copy of the real 17 imported matches.
use engine::*;
use std::{
    fs,
    path::{Path, PathBuf},
};

struct TempCopy(PathBuf);
impl TempCopy {
    fn from_real_db() -> Option<Self> {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let base = std::env::var_os("LOCALAPPDATA")?;
        let src = PathBuf::from(base).join("NemPvPCoach").join("coach.sqlite");
        if !src.is_file() {
            return None;
        }
        let dir = std::env::temp_dir().join(format!(
            "nem-insights-test-{}-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let dst = dir.join("coach.sqlite");
        fs::copy(&src, &dst).unwrap();
        Some(Self(dir))
    }
    fn db(&self) -> PathBuf {
        self.0.join("coach.sqlite")
    }
}
impl Drop for TempCopy {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn ref_now() -> i64 {
    parse_timestamp_ms("12/14/2026 23:59:59.000-8").unwrap()
}

#[test]
fn real_17_matches_all_insights_and_below_minimum_cases() {
    let Some(copy) = TempCopy::from_real_db() else {
        return;
    };
    let report = load(copy.db()).unwrap();
    assert!(
        report.matches.len() >= 17,
        "expected at least 17 real matches, got {}",
        report.matches.len()
    );
    // Freeze to the exact 17 matches through Dec 14 2026 so future imports do not break counts.
    let cutoff_17 = parse_timestamp_ms("12/14/2026 23:59:59.000-8").unwrap();
    let matches_17: Vec<Match> = report
        .matches
        .into_iter()
        .filter(|m| parse_timestamp_ms(&m.date).is_some_and(|ts| ts <= cutoff_17))
        .collect();
    assert_eq!(matches_17.len(), 17);

    // 1. Default Marksmanship Hunter filter (6 Shuffle matches, 11 scored rounds)
    let mm = insights(
        &matches_17,
        Some("Marksmanship Hunter"),
        None,
        TimeWindow::All,
        ref_now(),
    );
    assert_eq!(mm.matches_count, 6);
    assert_eq!(mm.scored_rounds, 11);
    assert_eq!((mm.record.wins, mm.record.losses), (7, 4));

    // I1: Preventable & First Deaths (2 own deaths in Mugambala R1 & R2, 0 preventable, 2/11 = 18.18%)
    assert_eq!(mm.deaths.own_deaths, 2);
    assert_eq!(mm.deaths.preventable_deaths, 0);
    assert_eq!(mm.deaths.first_deaths, 2);
    assert_eq!(mm.deaths.first_death_needs_rounds, 0);
    let fd_pct = mm.deaths.first_death_pct.expect("11 >= 10 scored rounds");
    assert!((fd_pct - (200.0 / 11.0)).abs() < 1e-6);
    assert!(mm.deaths.top_lethal_spec.is_some());
    assert!(mm.deaths.latest_preventable.is_none());
    assert!(mm.deaths.latest_death.is_some());

    let has_current_rules = matches_17
        .iter()
        .flat_map(|m| &m.rounds)
        .any(|r| r.rules == (RULE_VERSION, DATA_REVISION));

    // I2: Fix One Thing (per scored round, >= 2 matches & >= 2 occurrences)
    if has_current_rules {
        let top_habit = mm.habits.top.as_ref().expect("MM has repeating habits");
        assert!(top_habit.round_pct.is_some(), "11 >= 10 rounds unlocks %");
        assert!(
            mm.habits
                .rows
                .iter()
                .any(|h| h.title == "Medallion, then new control" && h.rounds == 4),
            "Medallion, then new control appears in 4 rounds under v6 6s window: {:?}",
            mm.habits.rows
        );
        assert!(
            mm.habits
                .rows
                .iter()
                .any(|h| h.title == "Scatter Shot unused" && h.rounds == 4),
            "Scatter Shot unused appears in 4 rounds: {:?}",
            mm.habits.rows
        );
        assert!(
            mm.habits
                .rows
                .iter()
                .any(|h| h.title == "Kick after the cast finished" && h.rounds == 2),
            "Late kick appears in 2 rounds across 2 matches: {:?}",
            mm.habits.rows
        );

        // I3: Mistake Trend (11 rounds -> rate shown, verdict gated needing 9 more rounds)
        assert!(mm.trend.overall_rate.is_some(), "11 >= 5 unlocks rate");
        assert_eq!(mm.trend.needs_rounds_for_rate, 0);
        assert!(mm.trend.verdict.is_none(), "11 < 20 gates verdict");
        assert_eq!(mm.trend.needs_rounds_for_verdict, 9);
    } else {
        // Pre-reimport v5 fallback rows remain visible in records/deaths/matchups/kicks/tempo
        // while cleanly staying excluded from v6 habits and trends.
        assert_eq!(mm.habits.scored_rounds, 0);
        assert_eq!(mm.habits.older_rule_rounds, 11);
        assert_eq!(mm.trend.scored_rounds, 0);
        assert_eq!(mm.trend.older_rule_rounds, 11);
        assert!(mm.trend.verdict.is_none());
    }

    // I4: Toughest Matchup (Frost Mage 3-2 n=5 < Mistweaver Monk 4-2 n=6; win_pct gated until 10)
    let tough = mm
        .matchups
        .toughest
        .as_ref()
        .expect("Frost Mage has 5 scored rounds");
    assert_eq!(tough.spec, "Frost Mage");
    assert_eq!(
        (tough.score.wins, tough.score.losses, tough.score.n),
        (3, 2, 5)
    );
    assert_eq!(tough.first_deaths, 2);
    assert!(tough.score.win_pct.is_none(), "n=5 < 10 gates win %");
    assert_eq!(tough.needs_rounds_for_pct, 5);

    // I5: Counter Shot Discipline (22/24 landed = 91.67%, 2 Precog, possible prompts excluded; N5 excludes older rules)
    if has_current_rules {
        assert_eq!(mm.kicks.spell_name.as_deref(), Some("Counter Shot"));
        assert_eq!((mm.kicks.landed, mm.kicks.attempts), (22, 24));
        assert_eq!(mm.kicks.precog_misses, 2);
        assert!((mm.kicks.accuracy_pct.unwrap() - (2200.0 / 24.0)).abs() < 1e-6);
        assert!(mm.kicks.top_late_cast.is_some());
        assert!(
            mm.kicks.possible_count > 0,
            "possible prompts tracked separately"
        );
        assert!(mm.kicks.latest_miss.is_some());

        // I6: Control & Trinket Tempo (11 valid 12.1.7 rounds, 4 core MM controls = 55.22%, Scatter Shot most held)
        assert_eq!(mm.tempo.valid_rounds, 11);
        assert_eq!(mm.tempo.needs_rounds, 0);
        let cc_pct = mm
            .tempo
            .avg_control_ready_pct
            .expect("11 >= 5 valid rounds");
        assert!(
            (cc_pct - 55.22).abs() < 0.05,
            "expected ~55.22%, got {cc_pct:.4}%"
        );
        assert_eq!(
            mm.tempo.most_held_spell.as_ref().map(|(s, _)| s.as_str()),
            Some("Scatter Shot")
        );
        assert!(mm.tempo.medallion_uses >= 8);
        assert_eq!(mm.tempo.medallion_cc_within_6s, 5);
    } else {
        assert_eq!(mm.kicks.attempts, 0);
        assert_eq!(mm.kicks.older_rule_rounds, 11);
        assert_eq!(mm.tempo.valid_rounds, 0);
        assert_eq!(mm.tempo.older_rule_rounds, 11);
    }

    // 2. All Specs filter (17 matches, 22 scored rounds -> unlocks I3 Mistake Trend verdict on v6!)
    let all = insights(&matches_17, None, None, TimeWindow::All, ref_now());
    assert_eq!(all.matches_count, 17);
    assert_eq!(all.scored_rounds, 22);
    if has_current_rules {
        assert!(
            all.trend.verdict.is_some(),
            "22 >= 20 rounds unlocks trend verdict"
        );
        assert_eq!(all.trend.needs_rounds_for_verdict, 0);
        assert_eq!((all.trend.recent_rounds, all.trend.prior_rounds), (10, 10));
    } else {
        assert_eq!(all.trend.older_rule_rounds, 22);
        assert!(all.trend.verdict.is_none());
    }
    let all_tough = all
        .matchups
        .toughest
        .as_ref()
        .expect("Discipline Priest has 6 scored rounds");
    assert_eq!(all_tough.spec, "Discipline Priest");
    assert_eq!((all_tough.score.wins, all_tough.score.losses), (2, 4));
    assert!(all.kicks.spell_name.is_none(), "mixed Counter Shot + Kick");

    // 3. Last 7 Days filter on MM Hunter (Dec 8, 9, 14 = 4 matches, 9 scored rounds -> tests below-10 gates!)
    let mm_7d = insights(
        &matches_17,
        Some("Marksmanship Hunter"),
        None,
        TimeWindow::Last7Days,
        ref_now(),
    );
    assert_eq!(mm_7d.matches_count, 4);
    assert_eq!(mm_7d.scored_rounds, 9);
    // Below 10 scored rounds: first-death % and habit round % are gated!
    assert!(mm_7d.deaths.first_death_pct.is_none());
    assert_eq!(mm_7d.deaths.first_death_needs_rounds, 1);
    if has_current_rules {
        assert!(
            mm_7d.habits.top.as_ref().unwrap().round_pct.is_none(),
            "9 < 10 gates habit round %"
        );
        assert_eq!(mm_7d.habits.needs_rounds_for_pct, 1);
        assert!(mm_7d.trend.overall_rate.is_some());
        assert!(mm_7d.trend.verdict.is_none());
        assert_eq!(
            (mm_7d.trend.recent_rounds, mm_7d.trend.prior_rounds),
            (9, 2)
        );
        let cc_pct_7d = mm_7d
            .tempo
            .avg_control_ready_pct
            .expect("9 >= 5 valid rounds");
        assert!(
            (cc_pct_7d - 53.86).abs() < 0.05,
            "expected ~53.86%, got {cc_pct_7d:.4}%"
        );
    } else {
        assert_eq!(mm_7d.habits.older_rule_rounds, 9);
        assert_eq!(mm_7d.trend.older_rule_rounds, 11);
        assert_eq!(mm_7d.tempo.older_rule_rounds, 9);
    }

    // 4. Below-minimum cases on a real small slice (Assassination Rogue: 4 matches, 4 scored rounds, 1 kick)
    let assa = insights(
        &matches_17,
        Some("Assassination Rogue"),
        None,
        TimeWindow::All,
        ref_now(),
    );
    assert_eq!(assa.scored_rounds, 4);
    assert!(assa.deaths.first_death_pct.is_none());
    assert_eq!(assa.deaths.first_death_needs_rounds, 6);
    if let Some(h) = &assa.habits.top {
        assert!(h.round_pct.is_none(), "4 < 10 gates habit round %");
        assert!(h.matches >= 2 && h.occurrences >= 2);
    }
    if has_current_rules {
        assert_eq!(assa.habits.needs_rounds_for_pct, 6);
        assert!(assa.trend.overall_rate.is_none());
        assert_eq!(assa.trend.needs_rounds_for_rate, 1);
        assert!(assa.trend.verdict.is_none());
        assert_eq!(assa.trend.needs_rounds_for_verdict, 16);
    } else {
        assert_eq!(assa.habits.older_rule_rounds, 4);
        assert_eq!(assa.trend.older_rule_rounds, 4);
    }
    assert!(assa.matchups.toughest.is_none());
    assert!(assa.matchups.needs_rounds > 0);
    if has_current_rules {
        assert_eq!(assa.kicks.attempts, 1);
        assert!(assa.kicks.accuracy_pct.is_none());
        assert_eq!(assa.kicks.needs_attempts, 4);
        assert_eq!(assa.kicks.needs_rounds, 2);
        assert!(assa.tempo.avg_control_ready_pct.is_none());
        assert_eq!(assa.tempo.needs_rounds, 1);
    } else {
        assert_eq!(assa.kicks.older_rule_rounds, 4);
        assert_eq!(assa.tempo.older_rule_rounds, 4);
    }

    // 4b. Single-match slice -> I2 habit cannot qualify (needs 1 more match).
    let one_mm = insights(&matches_17[..1], None, None, TimeWindow::All, ref_now());
    assert!(one_mm.habits.top.is_none());
    if has_current_rules {
        assert_eq!(one_mm.habits.needs_matches, 1);
    } else {
        assert!(one_mm.habits.older_rule_rounds >= 1);
    }

    // 5. Empty bracket slice (2v2 has 0 matches) -> every insight cleanly below minimum.
    let empty = insights(&matches_17, None, Some("2v2"), TimeWindow::All, ref_now());
    assert_eq!(empty.scored_rounds, 0);
    assert_eq!(empty.deaths.first_death_needs_rounds, 10);
    assert_eq!(empty.habits.needs_matches, 2);
    assert_eq!(empty.trend.needs_rounds_for_rate, 5);
    assert_eq!(empty.matchups.needs_rounds, 5);
    assert_eq!(empty.kicks.needs_attempts, 5);
    assert_eq!(empty.kicks.needs_rounds, 3);
    assert_eq!(empty.tempo.needs_rounds, 5);
}

#[test]
fn real_db_directory_is_never_modified() {
    // Sanity check that TempCopy cleans up and uses temp_dir, not LOCALAPPDATA.
    let Some(copy) = TempCopy::from_real_db() else {
        return;
    };
    assert!(copy.db().starts_with(std::env::temp_dir()));
    assert!(!copy.db().to_string_lossy().contains("NemPvPCoach"));
    let p = copy.0.clone();
    drop(copy);
    assert!(!Path::new(&p).exists());
}

#[test]
fn fresh_v6_import_matches_v6_insight_expectations() {
    // When the real local logs exist on this machine, verify a fresh v6 import into an
    // isolated :memory: DB passes all current-rule (v6) insight assertions end-to-end.
    let configured_logs = std::env::var_os("LOCALAPPDATA")
        .map(|base| {
            PathBuf::from(base)
                .join("NemPvPCoach")
                .join("settings.json")
        })
        .and_then(|p| fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| {
            v.get("logs_dir")
                .and_then(|d| d.as_str())
                .map(PathBuf::from)
        });
    let logs = [
        std::env::var_os("NEM_PVP_COACH_LOGS").map(PathBuf::from),
        configured_logs,
        Some(PathBuf::from(DEFAULT_LOGS)),
    ]
    .into_iter()
    .flatten()
    .find(|p| p.is_dir());
    let Some(logs) = logs else {
        return;
    };
    let report = import(&logs, ":memory:").unwrap();
    let cutoff_17 = parse_timestamp_ms("12/14/2026 23:59:59.000-8").unwrap();
    let matches_17: Vec<Match> = report
        .matches
        .into_iter()
        .filter(|m| parse_timestamp_ms(&m.date).is_some_and(|ts| ts <= cutoff_17))
        .collect();
    if matches_17.len() != 17 {
        return;
    }
    assert!(
        matches_17
            .iter()
            .flat_map(|m| &m.rounds)
            .all(|r| r.rules == (RULE_VERSION, DATA_REVISION)),
        "fresh v6 import must stamp every round with current rules"
    );

    let mm = insights(
        &matches_17,
        Some("Marksmanship Hunter"),
        None,
        TimeWindow::All,
        ref_now(),
    );
    assert_eq!(mm.scored_rounds, 11);
    assert_eq!(mm.habits.scored_rounds, 11);
    assert_eq!(mm.habits.older_rule_rounds, 0);
    assert!(mm.habits.top.is_some());
    assert!(
        mm.habits
            .rows
            .iter()
            .any(|h| h.title == "Medallion, then new control" && h.rounds == 5),
        "fresh v6 MM Medallion-then-new-control must be 5 rounds (untruncated via all_findings): {:?}",
        mm.habits.rows
    );
    assert!(
        mm.habits
            .rows
            .iter()
            .any(|h| h.title == "Scatter Shot unused" && h.rounds == 4),
        "fresh v6 MM Scatter Shot unused must be 4 rounds: {:?}",
        mm.habits.rows
    );
    assert!(
        mm.habits
            .rows
            .iter()
            .any(|h| h.title == "Kick after the cast finished" && h.rounds == 2),
        "fresh v6 MM late kick must be 2 rounds: {:?}",
        mm.habits.rows
    );
    assert!(mm.trend.overall_rate.is_some());
    assert!(mm.trend.verdict.is_none());
    assert_eq!(mm.trend.needs_rounds_for_verdict, 9);

    let all = insights(&matches_17, None, None, TimeWindow::All, ref_now());
    assert_eq!(all.trend.scored_rounds, 22);
    assert!(all.trend.verdict.is_some());
    assert_eq!(all.trend.needs_rounds_for_verdict, 0);

    // Fresh current-rule import populates I5 and I6 cleanly.
    assert_eq!(mm.kicks.spell_name.as_deref(), Some("Counter Shot"));
    assert_eq!((mm.kicks.landed, mm.kicks.attempts), (22, 24));
    assert_eq!(mm.kicks.older_rule_rounds, 0);
    assert_eq!(mm.tempo.valid_rounds, 11);
    assert_eq!(mm.tempo.older_rule_rounds, 0);
    let cc_pct = mm
        .tempo
        .avg_control_ready_pct
        .expect("11 >= 5 valid rounds");
    assert!(
        (cc_pct - 55.22).abs() < 0.05,
        "expected ~55.22%, got {cc_pct:.4}%"
    );
}
