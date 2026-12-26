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
#[ignore = "requires local host logs; run manually with --ignored"]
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
#[ignore = "requires local host logs; run manually with --ignored"]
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
#[ignore = "requires local host logs; run manually with --ignored"]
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

// ============================================================================
// Deterministic synthetic Ticket 01 tests (clean-env safe; zero host DB usage)
// ============================================================================

fn syn_spec(id: u32, class: &str, name: &str) -> Spec {
    Spec {
        id,
        class: class.into(),
        name: name.into(),
    }
}

fn syn_round(id: &str, date: &str, bracket: Bracket, result: Outcome) -> Round {
    Round {
        id: id.into(),
        date: date.into(),
        bracket,
        map: "Nagrand Arena".into(),
        map_id: 1505,
        duration_ms: 120_000,
        active_ms: 100_000,
        complete: true,
        has_end: true,
        result,
        own: syn_spec(254, "Hunter", "Marksmanship"),
        enemies: vec![syn_spec(64, "Mage", "Frost")],
        replay: Replay {
            build: VERIFIED_BUILDS[0].into(),
            ..Default::default()
        },
        rules: (RULE_VERSION, DATA_REVISION),
        ..Default::default()
    }
}

fn syn_match(id: &str, date: &str, bracket: Bracket, rounds: Vec<Round>) -> Match {
    Match {
        id: id.into(),
        date: date.into(),
        bracket,
        map: "Nagrand Arena".into(),
        own: syn_spec(254, "Hunter", "Marksmanship"),
        complete: true,
        result: rounds.first().map_or(Outcome::Unknown, |r| r.result),
        rounds,
        ..Default::default()
    }
}

#[test]
fn synthetic_insights_all_six_cards_and_below_minimum_gates() {
    let mut matches = Vec::new();
    for i in 0..11 {
        let date = if i < 2 {
            "12/01/2026 12:00:00.000-8"
        } else {
            "12/14/2026 12:00:00.000-8"
        };
        let result = if i < 7 { Outcome::Win } else { Outcome::Loss };
        let mut r = syn_round(&format!("mm-r{i}"), date, Bracket::Shuffle, result);
        r.kicks = vec![
            Kick {
                at_ms: 10_000,
                spell: "Counter Shot".into(),
                landed: true,
                reason: "Interrupted Polymorph.".into(),
                outcome: Some(KickOutcome::Interrupted {
                    spell: "Polymorph".into(),
                }),
                ..Default::default()
            },
            Kick {
                at_ms: 25_000,
                spell: "Counter Shot".into(),
                landed: i != 0 && i != 1,
                precognition: i == 0 || i == 1,
                reason: if i == 0 || i == 1 {
                    "The kick was late by 40 ms after Chaos Bolt completed. The target gained Precognition."
                        .into()
                } else {
                    "Interrupted Fear.".into()
                },
                outcome: Some(if i == 0 || i == 1 {
                    KickOutcome::Late {
                        spell: "Chaos Bolt".into(),
                        late_ms: 40,
                    }
                } else {
                    KickOutcome::Interrupted {
                        spell: "Fear".into(),
                    }
                }),
                ..Default::default()
            },
        ];
        r.cooldowns = vec![Cooldown {
            id: 213691,
            spell: "Scatter Shot".into(),
            category: "control".into(),
            ready_unused_ms: Some(55_000),
            cd_ms: 30_000,
            ..Default::default()
        }];
        r.trinkets = vec![Trinket {
            at_ms: 30_000,
            removed: vec!["Kidney Shot".into()],
        }];
        if i < 4 {
            r.control.push(Control {
                spell: "Fear".into(),
                at_ms: 32_000,
                duration_ms: 3_000,
                ..Default::default()
            });
            r.all_findings.push(Finding {
                round: 1,
                at_ms: 30_000,
                fact: "Kidney Shot ended at Medallion use.".into(),
                confidence: "High".into(),
                tip: "Before pressing Medallion, check for their next control. Fear hit you 2.0 s after you broke Kidney Shot."
                    .into(),
                kind: Some(FindingKind::TrinketUse { followup_cc: true }),
            });
        }
        if i >= 9 {
            let mut dmg = std::collections::BTreeMap::new();
            dmg.insert("Frost Mage · Glacial Spike".into(), 220_000);
            r.death = Some(Death {
                at_ms: 85_000,
                damage: dmg,
                first: Some(true),
                ..Default::default()
            });
        }
        matches.push(syn_match(
            &format!("mm-{i}"),
            date,
            Bracket::Shuffle,
            vec![r],
        ));
    }

    let ins = insights(
        &matches,
        Some("Marksmanship Hunter"),
        None,
        TimeWindow::All,
        ref_now(),
    );
    assert_eq!(ins.matches_count, 11);
    assert_eq!(ins.scored_rounds, 11);
    assert_eq!((ins.record.wins, ins.record.losses), (7, 4));
    assert_eq!(ins.deaths.own_deaths, 2);
    assert_eq!(ins.deaths.first_deaths, 2);
    assert!(ins.deaths.first_death_pct.is_some());
    assert!(ins.habits.top.is_some());
    assert!(ins.trend.overall_rate.is_some());
    assert!(ins.trend.verdict.is_none());
    assert_eq!(ins.trend.needs_rounds_for_verdict, 9);
    assert_eq!(ins.matchups.toughest.as_ref().unwrap().spec, "Frost Mage");
    assert_eq!(ins.kicks.spell_name.as_deref(), Some("Counter Shot"));
    assert_eq!((ins.kicks.landed, ins.kicks.attempts), (20, 22));
    assert_eq!(ins.kicks.precog_misses, 2);
    assert_eq!(ins.tempo.valid_rounds, 11);
    assert!((ins.tempo.avg_control_ready_pct.unwrap() - 55.0).abs() < 1e-6);

    // Last 7 Days slice: 9 scored rounds (< 10 gates first-death % and habit round %).
    let ins_7d = insights(
        &matches,
        Some("Marksmanship Hunter"),
        None,
        TimeWindow::Last7Days,
        ref_now(),
    );
    assert_eq!(ins_7d.scored_rounds, 9);
    assert!(ins_7d.deaths.first_death_pct.is_none());
    assert_eq!(ins_7d.deaths.first_death_needs_rounds, 1);

    // Empty bracket slice cleanly below all minimums.
    let empty = insights(&matches, None, Some("2v2"), TimeWindow::All, ref_now());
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
fn t01_bg_gate_emits_zero_mistakes_deaths_slips_possible_and_trends() {
    // 1. Direct projection and Trends gating across Blitz, Rbg, and UnratedBg.
    let mut matches = Vec::new();
    for (idx, bracket) in [Bracket::Blitz, Bracket::Rbg, Bracket::UnratedBg]
        .into_iter()
        .enumerate()
    {
        let mut r = syn_round(
            &format!("bg-{idx}"),
            "12/14/2026 12:00:00.000-8",
            bracket.clone(),
            Outcome::Loss,
        );
        assert!(r.bracket.is_bg());
        r.kicks.push(Kick {
            at_ms: 15_000,
            spell: "Counter Shot".into(),
            landed: false,
            precognition: true,
            outcome: Some(KickOutcome::Late {
                spell: "Chaos Bolt".into(),
                late_ms: 40,
            }),
            ..Default::default()
        });
        r.slips.push(Slip {
            rule: "ctl.walled".into(),
            at_ms: 20_000,
            impact: MistakeImpact::High,
            confidence: "High".into(),
            spell_id: 1833,
            target: None,
            fact: "Stunned into DR.".into(),
            tip: "Wait.".into(),
        });
        assert!(round_mistakes(&r, true).is_empty());
        assert!(round_mistakes_with_dismissed(&r, true, &MistakeFilter::default()).is_empty());
        matches.push(syn_match(
            &format!("bg-m-{idx}"),
            "12/14/2026 12:00:00.000-8",
            bracket,
            vec![r],
        ));
    }
    let ins = insights(&matches, None, None, TimeWindow::All, ref_now());
    assert_eq!(ins.matches_count, 0);
    assert_eq!(ins.scored_rounds, 0);
    assert_eq!(ins.deaths.own_deaths, 0);
    assert_eq!(ins.kicks.attempts, 0);

    // 2. F4(a): End-to-end import using a combat log that genuinely produces death_findings and
    // Arena mistakes when parsed as `3v3`, proving the BG gate (not an empty log) suppresses them
    // across Blitz, Rbg, and UnratedBg while keeping neutral death recaps intact.
    let dir = std::env::temp_dir().join(format!("nem-t01-bg-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let mk_log = |bracket_label: &str| {
        format!(
            "\
12/14/2026 12:00:00.000-8  COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7,PROJECT_ID,1
12/14/2026 12:00:00.000-8  ARENA_MATCH_START,1505,42,{bracket_label},1
12/14/2026 12:00:00.000-8  COMBATANT_INFO,Player-0,0,{zeros}254,[(1,126488,1)],(0),[]
12/14/2026 12:00:00.000-8  COMBATANT_INFO,Player-1,1,{zeros}261,[(1,112585,1)],(0),[]
12/14/2026 12:00:00.000-8  COMBATANT_INFO,Player-2,0,{zeros}260,[],(0),[]
12/14/2026 12:00:00.000-8  COMBATANT_INFO,Player-3,1,{zeros}260,[],(0),[]
12/14/2026 12:00:01.000-8  SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-1,nil,0x548,0,99,\"Test\",1
12/14/2026 12:00:08.000-8  SPELL_DAMAGE,Player-1,nil,0,0,Player-0,nil,0,0,123,\"Hit\",1,100,100,-1,1
12/14/2026 12:00:10.000-8  SPELL_DAMAGE,Player-1,nil,0,0,Player-0,nil,0,0,123,\"Hit\",1,100,100,-1,1
12/14/2026 12:00:10.000-8  UNIT_DIED,0,nil,0,0,Player-0,nil,0,0,0
12/14/2026 12:00:15.000-8  ARENA_MATCH_END,0,15,0,0
",
            zeros = "0,".repeat(22)
        )
    };
    let arena_log = dir.join("WoWCombatLog-arena.txt");
    fs::write(&arena_log, mk_log("3v3")).unwrap();
    let arena_rep = import(&arena_log, ":memory:").unwrap();
    let r_arena = &arena_rep.matches[0].rounds[0];
    assert!(
        !r_arena.death_findings.is_empty(),
        "3v3 control fixture must emit death_findings (Aspect of the Turtle D1)"
    );
    assert!(
        !round_mistakes(r_arena, true).is_empty(),
        "3v3 control fixture must emit Arena mistakes"
    );

    for (tag, label, expected) in [
        ("blitz", "Battleground Blitz", Bracket::Blitz),
        ("rbg", "Rated Battleground", Bracket::Rbg),
        ("unrated", "Unrated Battleground", Bracket::UnratedBg),
    ] {
        let log_path = dir.join(format!("WoWCombatLog-{tag}.txt"));
        fs::write(&log_path, mk_log(label)).unwrap();
        let report = import(&log_path, ":memory:").unwrap();
        assert_eq!(report.matches.len(), 1);
        let r = &report.matches[0].rounds[0];
        assert_eq!(r.bracket, expected);
        assert!(r.death_findings.is_empty());
        assert!(r.slips.is_empty());
        assert!(r.possible.is_empty());
        assert!(round_mistakes(r, true).is_empty());
        assert!(r.death.is_some(), "neutral death recap stays intact");
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn synthetic_temp_db_copy_is_isolated_and_cleaned_up() {
    // Un-ignored synthetic counterpart to `real_db_directory_is_never_modified` (F4).
    let base = std::env::temp_dir().join(format!("nem-syn-db-iso-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let src_dir = base.join("source_appdata").join("NemPvPCoach");
    let work_dir = base.join("isolated_work");
    fs::create_dir_all(&src_dir).unwrap();
    fs::create_dir_all(&work_dir).unwrap();

    let log_path = base.join("WoWCombatLog-syn.txt");
    let log = format!(
        "\
12/14/2026 12:00:00.000-8  COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7,PROJECT_ID,1
12/14/2026 12:00:01.000-8  ARENA_MATCH_START,1505,42,3v3,1
12/14/2026 12:00:01.100-8  COMBATANT_INFO,Player-0,0,{zeros}254,[],[],[]
12/14/2026 12:00:01.100-8  COMBATANT_INFO,Player-1,1,{zeros}64,[],[],[]
12/14/2026 12:00:02.000-8  SPELL_CAST_SUCCESS,Player-0,\"Self\",0x511,0,Player-1,\"Enemy\",0x548,0,147362,\"Counter Shot\",1
12/14/2026 12:00:30.000-8  ARENA_MATCH_END,0,30,2000,1990
",
        zeros = "0,".repeat(22)
    );
    fs::write(&log_path, log).unwrap();
    let src_db = src_dir.join("coach.sqlite");
    let _ = import(&log_path, &src_db).unwrap();
    let src_bytes_before = fs::read(&src_db).unwrap();

    let copied_db = work_dir.join("coach.sqlite");
    fs::copy(&src_db, &copied_db).unwrap();
    assert!(!copied_db.starts_with(&src_dir));
    let loaded = load(&copied_db).unwrap();
    assert_eq!(loaded.matches.len(), 1);
    assert_eq!(
        fs::read(&src_db).unwrap(),
        src_bytes_before,
        "source sqlite file must remain byte-identical"
    );

    fs::remove_dir_all(&work_dir).unwrap();
    assert!(!work_dir.exists());
    assert!(src_db.is_file());
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn t01_death_grouping_mute_dismiss_estimated_ready_and_top_missed_save() {
    let owner = Participant {
        side: Side::Owner,
        slot: 1,
        spec: syn_spec(70, "Paladin", "Retribution"),
    };
    let mut r = syn_round(
        "r-death-grp",
        "12/14/2026 12:00:00.000-8",
        Bracket::Arena3v3,
        Outcome::Loss,
    );
    r.own = owner.spec.clone();
    r.death = Some(Death {
        at_ms: 45_000,
        estimated_ready: vec![
            "Divine Shield".into(),
            "Shield of Vengeance".into(),
            "Divine Protection".into(),
        ],
        first: Some(true),
        ..Default::default()
    });
    let mk_df = |rule: DeathRule, spell_id: u32, spell: &str, conf: &str| DeathFinding {
        rule,
        actor: owner.clone(),
        victim: owner.clone(),
        spell_id,
        spell: spell.into(),
        lethal_source: "Chaos Bolt".into(),
        distance_yd: None,
        finding: Finding {
            round: 1,
            at_ms: 45_000,
            fact: format!("{spell} was estimated ready for you when you died after Chaos Bolt."),
            confidence: conf.into(),
            tip: format!("Use {spell} before Chaos Bolt."),
            kind: Some(FindingKind::DeathSave {
                rule,
                spell: spell.into(),
            }),
        },
    };
    r.death_findings = vec![
        mk_df(DeathRule::D2, 403876, "Divine Protection", "Medium"),
        mk_df(DeathRule::D1, 642, "Divine Shield", "Medium"),
        mk_df(DeathRule::D2, 184662, "Shield of Vengeance", "Low"),
    ];

    // 1. Default projection: 1 grouped card (D1 ranked first, D2 saves appended), all 3 preserved in estimated_ready & top_missed_save.
    let active = round_mistakes(&r, false);
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].rule_slug, "death.d1");
    assert_eq!(active[0].spell.as_deref(), Some("Divine Shield"));
    assert!(
        active[0]
            .text
            .contains("also estimated ready: Divine Protection, Shield of Vengeance")
    );
    assert_eq!(active[0].member_keys.len(), 3);
    assert_eq!(r.death.as_ref().unwrap().estimated_ready.len(), 3);

    // Add a second round where ONLY Divine Protection (D2) is ready so `top_missed_save`
    // distinguishes counting ALL unmuted saves inside each active grouped card (A1: Divine Protection = 2)
    // from primary-only counting (where Divine Shield = 1 would win D1 < D2 tie-break over Divine Protection = 1).
    let mut r2 = syn_round(
        "r-death-grp-2",
        "12/14/2026 12:05:00.000-8",
        Bracket::Arena3v3,
        Outcome::Loss,
    );
    r2.own = owner.spec.clone();
    r2.death = Some(Death {
        at_ms: 50_000,
        estimated_ready: vec!["Divine Protection".into()],
        first: Some(true),
        ..Default::default()
    });
    let mut df_r2 = mk_df(DeathRule::D2, 403876, "Divine Protection", "Medium");
    df_r2.finding.at_ms = 50_000;
    r2.death_findings = vec![df_r2];

    let m_pair = syn_match(
        "m-death-pair",
        "12/14/2026 12:00:00.000-8",
        Bracket::Arena3v3,
        vec![r.clone(), r2],
    );
    let ins_all = insights_filtered(
        std::slice::from_ref(&m_pair),
        None,
        None,
        TimeWindow::All,
        ref_now(),
        &MistakeFilter::default(),
    );
    assert_eq!(ins_all.deaths.own_deaths, 2);
    assert_eq!(ins_all.deaths.preventable_deaths, 2);
    // A1 proof: secondary save Divine Protection inside R1's D1-led card + R2's D2 card = 2 (> Divine Shield = 1).
    assert_eq!(
        ins_all.deaths.top_missed_save,
        Some(("Divine Protection".into(), 2)),
        "A1: secondary unmuted save inside an active grouped card must be counted in top_missed_save"
    );

    let m = syn_match(
        "m-death",
        "12/14/2026 12:00:00.000-8",
        Bracket::Arena3v3,
        vec![r.clone()],
    );

    // 2. Muting death.d1 promotes unmuted death.d2 cleanly with zero leaked muted save names.
    let mut mute_d1 = MistakeFilter::default();
    mute_d1.muted_rules.insert("death.d1".into());
    let muted_cards = round_mistakes_filtered(&r, false, &mute_d1);
    assert_eq!(muted_cards.len(), 1);
    assert_eq!(muted_cards[0].rule_slug, "death.d2");
    assert_eq!(muted_cards[0].spell.as_deref(), Some("Divine Protection"));
    assert!(!muted_cards[0].text.contains("Divine Shield"));
    assert!(
        muted_cards[0]
            .text
            .contains("also estimated ready: Shield of Vengeance")
    );

    let ins_mute_d1 = insights_filtered(
        std::slice::from_ref(&m),
        None,
        None,
        TimeWindow::All,
        ref_now(),
        &mute_d1,
    );
    assert_eq!(ins_mute_d1.deaths.preventable_deaths, 1);
    assert_eq!(
        ins_mute_d1.deaths.top_missed_save,
        Some(("Divine Protection".into(), 1))
    );

    // 3. Dismissing R1's grouped card hides the whole death card and contributes 0 saves to
    // preventable_deaths & top_missed_save (dropping Divine Protection from 2 -> 1 across m_pair).
    let dismiss_grp = MistakeFilter {
        calibration: vec![CalibrationRecord {
            round_id: r.id.clone(),
            at_ms: 45_000,
            rule: "death.d1".into(),
            fact: active[0].text.clone(),
            verdict: CalibrationVerdict::NotFair,
        }],
        ..Default::default()
    };
    assert!(round_mistakes_filtered(&r, false, &dismiss_grp).is_empty());
    let ins_dis_single = insights_filtered(
        std::slice::from_ref(&m),
        None,
        None,
        TimeWindow::All,
        ref_now(),
        &dismiss_grp,
    );
    assert_eq!(
        ins_dis_single.deaths.own_deaths, 1,
        "raw own_deaths stays unchanged"
    );
    assert_eq!(ins_dis_single.deaths.preventable_deaths, 0);
    assert_eq!(ins_dis_single.deaths.top_missed_save, None);

    let ins_dis_pair = insights_filtered(
        std::slice::from_ref(&m_pair),
        None,
        None,
        TimeWindow::All,
        ref_now(),
        &dismiss_grp,
    );
    assert_eq!(ins_dis_pair.deaths.own_deaths, 2);
    assert_eq!(ins_dis_pair.deaths.preventable_deaths, 1);
    assert_eq!(
        ins_dis_pair.deaths.top_missed_save,
        Some(("Divine Protection".into(), 1))
    );
}

#[test]
fn t01_mn_f4_one_of_two_and_both_dismissed_same_rule_death_saves() {
    let owner = Participant {
        side: Side::Owner,
        slot: 1,
        spec: syn_spec(70, "Paladin", "Retribution"),
    };
    let mut r = syn_round(
        "r-mn-f4",
        "12/14/2026 12:00:00.000-8",
        Bracket::Arena3v3,
        Outcome::Loss,
    );
    let fact_a = "Divine Protection was estimated ready for you when you died after Chaos Bolt.";
    let fact_b = "Shield of Vengeance was estimated ready for you when you died after Chaos Bolt.";
    r.death_findings = vec![
        DeathFinding {
            rule: DeathRule::D2,
            actor: owner.clone(),
            victim: owner.clone(),
            spell_id: 403876,
            spell: "Divine Protection".into(),
            lethal_source: "Chaos Bolt".into(),
            distance_yd: None,
            finding: Finding {
                round: 1,
                at_ms: 50_000,
                fact: fact_a.into(),
                confidence: "Medium".into(),
                tip: "Use Divine Protection.".into(),
                ..Default::default()
            },
        },
        DeathFinding {
            rule: DeathRule::D2,
            actor: owner.clone(),
            victim: owner.clone(),
            spell_id: 184662,
            spell: "Shield of Vengeance".into(),
            lethal_source: "Chaos Bolt".into(),
            distance_yd: None,
            finding: Finding {
                round: 1,
                at_ms: 50_000,
                fact: fact_b.into(),
                confidence: "Low".into(),
                tip: "Use Shield of Vengeance.".into(),
                ..Default::default()
            },
        },
    ];

    // 1. Legacy NotFair on save A only -> pre-exclusion triple_count == 2 -> A excluded by exact match,
    // B remains active without fallback mistakenly matching A onto B!
    let filter_a = MistakeFilter {
        calibration: vec![CalibrationRecord {
            round_id: r.id.clone(),
            at_ms: 50_000,
            rule: "death.d2".into(),
            fact: fact_a.into(),
            verdict: CalibrationVerdict::NotFair,
        }],
        ..Default::default()
    };
    let rows_a = round_mistakes_with_dismissed(&r, false, &filter_a);
    assert_eq!(rows_a.len(), 1);
    assert!(
        !rows_a[0].dismissed,
        "unmarked sibling B must remain active"
    );
    assert_eq!(rows_a[0].triple_count, 2);
    assert_eq!(rows_a[0].text, fact_b);
    assert_eq!(
        rows_a[0].member_keys,
        vec![("death.d2".into(), fact_b.into())]
    );

    // 2. Legacy NotFair on BOTH A and B -> single top-ranked dismissed card with both member_keys.
    let filter_both = MistakeFilter {
        calibration: vec![
            CalibrationRecord {
                round_id: r.id.clone(),
                at_ms: 50_000,
                rule: "death.d2".into(),
                fact: fact_a.into(),
                verdict: CalibrationVerdict::NotFair,
            },
            CalibrationRecord {
                round_id: r.id.clone(),
                at_ms: 50_000,
                rule: "death.d2".into(),
                fact: fact_b.into(),
                verdict: CalibrationVerdict::NotFair,
            },
        ],
        ..Default::default()
    };
    let rows_both = round_mistakes_with_dismissed(&r, false, &filter_both);
    assert_eq!(rows_both.len(), 1);
    assert!(rows_both[0].dismissed);
    assert_eq!(rows_both[0].triple_count, 2);
    assert_eq!(rows_both[0].text, fact_a);
    assert_eq!(
        rows_both[0].member_keys,
        vec![
            ("death.d2".into(), fact_a.into()),
            ("death.d2".into(), fact_b.into()),
        ]
    );
}

#[test]
fn t01_two_sibling_dismissal_and_mn_f5_fair_notfair_and_lobby_invariance() {
    let mut r = syn_round(
        "r-sib",
        "12/14/2026 12:00:00.000-8",
        Bracket::Arena3v3,
        Outcome::Loss,
    );
    let fact_a = "Frost Mage sat in Fear for 4.0 s while you were free with Purify ready.";
    let fact_b = "Subtlety Rogue sat in Fear for 4.0 s while you were free with Purify ready.";
    r.slips = vec![
        Slip {
            rule: "clr.linger".into(),
            at_ms: 20_000,
            impact: MistakeImpact::High,
            confidence: "Medium".into(),
            spell_id: 527,
            target: None,
            fact: fact_a.into(),
            tip: "Cleanse Fear.".into(),
        },
        Slip {
            rule: "clr.linger".into(),
            at_ms: 20_000,
            impact: MistakeImpact::High,
            confidence: "Medium".into(),
            spell_id: 527,
            target: None,
            fact: fact_b.into(),
            tip: "Cleanse Fear.".into(),
        },
    ];

    // 1. Two siblings at shared triple: dismissing A hides ONLY A; wording-drift fallback returns None when current_triple_count == 2.
    let f_one = MistakeFilter {
        calibration: vec![CalibrationRecord {
            round_id: r.id.clone(),
            at_ms: 20_000,
            rule: "clr.linger".into(),
            fact: fact_a.into(),
            verdict: CalibrationVerdict::NotFair,
        }],
        ..Default::default()
    };
    let rows = round_mistakes_with_dismissed(&r, false, &f_one);
    assert_eq!(rows.len(), 2);
    assert!(rows[0].dismissed && rows[0].text == fact_a);
    assert!(!rows[1].dismissed && rows[1].text == fact_b);
    assert_eq!(rows[0].triple_count, 2);
    assert_eq!(rows[1].triple_count, 2);

    // Wording drift with 2 current siblings -> fallback must NOT match!
    assert_eq!(
        match_calibration_index(
            &f_one.calibration,
            &r.id,
            20_000,
            "clr.linger",
            "Slightly reworded fact",
            2,
            |c| (&c.round_id, c.at_ms, &c.rule, &c.fact),
        ),
        None
    );

    // 2. MN-F5: A marked Fair, B marked NotFair at same triple; B suppressed in v7 (only A remains)
    // -> stored_triple_count == 2 so A stays active under both exact match AND wording drift!
    let mut r_v7 = r.clone();
    r_v7.slips.truncate(1);
    r_v7.slips[0].fact = "Reworded Frost Mage Fear fact in v7.".into();
    let f_mixed = MistakeFilter {
        calibration: vec![
            CalibrationRecord {
                round_id: r.id.clone(),
                at_ms: 20_000,
                rule: "clr.linger".into(),
                fact: fact_a.into(),
                verdict: CalibrationVerdict::Fair,
            },
            CalibrationRecord {
                round_id: r.id.clone(),
                at_ms: 20_000,
                rule: "clr.linger".into(),
                fact: fact_b.into(),
                verdict: CalibrationVerdict::NotFair,
            },
        ],
        ..Default::default()
    };
    let rows_v7 = round_mistakes_with_dismissed(&r_v7, false, &f_mixed);
    assert_eq!(rows_v7.len(), 1);
    assert!(
        !rows_v7[0].dismissed,
        "mixed Fair+NotFair stored_triple_count == 2 must not fall back to NotFair on A"
    );

    // 3. include_lobby invariance: adding a lobby death at the exact same timestamp/rule never alters owner triple_count.
    let owner = Participant {
        side: Side::Owner,
        slot: 1,
        spec: syn_spec(70, "Paladin", "Retribution"),
    };
    let ally = Participant {
        side: Side::Ally,
        slot: 2,
        spec: syn_spec(64, "Mage", "Frost"),
    };
    r_v7.death_findings = vec![
        DeathFinding {
            rule: DeathRule::D1,
            actor: owner.clone(),
            victim: owner,
            spell_id: 642,
            spell: "Divine Shield".into(),
            lethal_source: "Chaos Bolt".into(),
            distance_yd: None,
            finding: Finding {
                round: 1,
                at_ms: 40_000,
                fact: "Divine Shield ready.".into(),
                confidence: "Medium".into(),
                tip: "Use Divine Shield.".into(),
                ..Default::default()
            },
        },
        DeathFinding {
            rule: DeathRule::D1,
            actor: ally.clone(),
            victim: ally,
            spell_id: 45438,
            spell: "Ice Block".into(),
            lethal_source: "Chaos Bolt".into(),
            distance_yd: None,
            finding: Finding {
                round: 1,
                at_ms: 40_000,
                fact: "Ice Block ready.".into(),
                confidence: "Medium".into(),
                tip: "Use Ice Block.".into(),
                ..Default::default()
            },
        },
    ];
    let no_lobby = round_mistakes_with_dismissed(&r_v7, false, &MistakeFilter::default());
    let with_lobby = round_mistakes_with_dismissed(&r_v7, true, &MistakeFilter::default());
    let owner_no = no_lobby
        .iter()
        .find(|m| m.rule_slug == "death.d1" && m.actor.is_none())
        .unwrap();
    let owner_yes = with_lobby
        .iter()
        .find(|m| m.rule_slug == "death.d1" && m.actor.is_none())
        .unwrap();
    let lobby_row = with_lobby
        .iter()
        .find(|m| m.rule_slug == "death.d1" && m.actor.is_some())
        .unwrap();
    assert_eq!(owner_no.triple_count, 1);
    assert_eq!(owner_yes.triple_count, 1);
    assert_eq!(lobby_row.triple_count, 0);
}

#[test]
fn t01_trk_calm_and_followup_post_filter_four_case_matrix_and_cd_categories() {
    let mut r = syn_round(
        "r-trk-cd",
        "12/14/2026 12:00:00.000-8",
        Bracket::Arena3v3,
        Outcome::Loss,
    );
    let calm_fact = "Medallion cleared Kidney Shot while the team was above 80% health and no enemy burst was active.";
    let followup_fact = "Kidney Shot ended at Medallion use.";
    r.slips.push(Slip {
        rule: "trk.calm".into(),
        at_ms: 20_000,
        impact: MistakeImpact::High,
        confidence: "Medium".into(),
        spell_id: 336126,
        target: None,
        fact: calm_fact.into(),
        tip: "Hold Medallion when healthy.".into(),
    });
    r.all_findings.push(Finding {
        round: 1,
        at_ms: 20_040,
        fact: followup_fact.into(),
        confidence: "High".into(),
        tip: "Before pressing Medallion, check for their next control. Fear hit you 2.0 s after you broke Kidney Shot.".into(),
        kind: Some(FindingKind::TrinketUse { followup_cc: true }),
    });

    // Case 1: Both active -> merged into 1 trk.calm with follow-up sentence appended.
    let c1 = round_mistakes_with_dismissed(&r, false, &MistakeFilter::default());
    assert_eq!(c1.len(), 1);
    assert_eq!(c1[0].rule_slug, "trk.calm");
    assert!(
        c1[0]
            .tip
            .contains("Fear hit you 2.0 s after you broke Kidney Shot.")
    );

    // Case 2a: trk.calm muted -> trk.followup emitted standalone.
    let mut f_mute_calm = MistakeFilter::default();
    f_mute_calm.muted_rules.insert("trk.calm".into());
    let c2a = round_mistakes_with_dismissed(&r, false, &f_mute_calm);
    assert_eq!(c2a.len(), 1);
    assert_eq!(c2a[0].rule_slug, "trk.followup");
    assert!(!c2a[0].dismissed);

    // Case 2b: trk.calm dismissed -> trk.calm kept dismissed=true, trk.followup active standalone.
    let f_dis_calm = MistakeFilter {
        calibration: vec![CalibrationRecord {
            round_id: r.id.clone(),
            at_ms: 20_000,
            rule: "trk.calm".into(),
            fact: calm_fact.into(),
            verdict: CalibrationVerdict::NotFair,
        }],
        ..Default::default()
    };
    let c2b = round_mistakes_with_dismissed(&r, false, &f_dis_calm);
    assert_eq!(c2b.len(), 2);
    assert!(c2b.iter().any(|m| m.rule_slug == "trk.calm" && m.dismissed));
    assert!(
        c2b.iter()
            .any(|m| m.rule_slug == "trk.followup" && !m.dismissed)
    );

    // Case 3a: trk.followup muted -> trk.calm emitted WITHOUT follow-up note.
    let mut f_mute_fu = MistakeFilter::default();
    f_mute_fu.muted_rules.insert("trk.followup".into());
    let c3 = round_mistakes_with_dismissed(&r, false, &f_mute_fu);
    assert_eq!(c3.len(), 1);
    assert_eq!(c3[0].rule_slug, "trk.calm");
    assert!(!c3[0].tip.contains("Fear hit you"));

    // Case 3b (F4c): trk.calm active + trk.followup dismissed -> trk.calm emitted standalone
    // WITHOUT follow-up note, and trk.followup preserved with dismissed=true in with_dismissed.
    let f_dis_fu = MistakeFilter {
        calibration: vec![CalibrationRecord {
            round_id: r.id.clone(),
            at_ms: 20_040,
            rule: "trk.followup".into(),
            fact: followup_fact.into(),
            verdict: CalibrationVerdict::NotFair,
        }],
        ..Default::default()
    };
    let c3b = round_mistakes_with_dismissed(&r, false, &f_dis_fu);
    assert_eq!(c3b.len(), 2);
    let calm_3b = c3b.iter().find(|m| m.rule_slug == "trk.calm").unwrap();
    let fu_3b = c3b.iter().find(|m| m.rule_slug == "trk.followup").unwrap();
    assert!(!calm_3b.dismissed);
    assert!(!calm_3b.tip.contains("Fear hit you"));
    assert!(fu_3b.dismissed);
    let c3b_active = round_mistakes_filtered(&r, false, &f_dis_fu);
    assert_eq!(c3b_active.len(), 1);
    assert_eq!(c3b_active[0].rule_slug, "trk.calm");
    assert!(!c3b_active[0].tip.contains("Fear hit you"));

    // Case 4: Both dismissed -> both kept dismissed=true in with_dismissed, 0 in filtered.
    let f_dis_both = MistakeFilter {
        calibration: vec![
            CalibrationRecord {
                round_id: r.id.clone(),
                at_ms: 20_000,
                rule: "trk.calm".into(),
                fact: calm_fact.into(),
                verdict: CalibrationVerdict::NotFair,
            },
            CalibrationRecord {
                round_id: r.id.clone(),
                at_ms: 20_040,
                rule: "trk.followup".into(),
                fact: followup_fact.into(),
                verdict: CalibrationVerdict::NotFair,
            },
        ],
        ..Default::default()
    };
    let c4 = round_mistakes_with_dismissed(&r, false, &f_dis_both);
    assert_eq!(c4.len(), 2);
    assert!(c4.iter().all(|m| m.dismissed));
    assert!(round_mistakes_filtered(&r, false, &f_dis_both).is_empty());

    // Dynamic cd.unused & cd.shelf category resolution (Offense -> Pressure, Defense -> Survival).
    let mut r_cd = syn_round(
        "r-cd-cat",
        "12/14/2026 12:00:00.000-8",
        Bracket::Arena3v3,
        Outcome::Loss,
    );
    r_cd.cooldowns = vec![
        Cooldown {
            id: 31884,
            spell: "Avenging Wrath".into(),
            category: "offense".into(),
            cd_ms: 120_000,
            ..Default::default()
        },
        Cooldown {
            id: 642,
            spell: "Divine Shield".into(),
            category: "defense".into(),
            cd_ms: 300_000,
            ..Default::default()
        },
    ];
    r_cd.all_findings = vec![
        Finding {
            round: 1,
            at_ms: 90_000,
            fact: "No Avenging Wrath cast was logged in 90 s of combat.".into(),
            confidence: "High".into(),
            tip: "Use Avenging Wrath.".into(),
            kind: Some(FindingKind::UnusedCooldown {
                spell_id: 31884,
                spell: "Avenging Wrath".into(),
                seconds: 90,
            }),
        },
        Finding {
            round: 1,
            at_ms: 90_000,
            fact: "No Divine Shield cast was logged in 90 s of combat.".into(),
            confidence: "High".into(),
            tip: "Use Divine Shield.".into(),
            kind: Some(FindingKind::UnusedCooldown {
                spell_id: 642,
                spell: "Divine Shield".into(),
                seconds: 90,
            }),
        },
    ];
    r_cd.slips = vec![Slip {
        rule: "cd.shelf".into(),
        at_ms: 80_000,
        impact: MistakeImpact::Opportunity,
        confidence: "Medium".into(),
        spell_id: 31884,
        target: None,
        fact: "Avenging Wrath sat ready for 65 s.".into(),
        tip: "Press Avenging Wrath earlier.".into(),
    }];
    let cd_ms = round_mistakes(&r_cd, false);
    assert_eq!(cd_ms.len(), 3);
    assert_eq!(cd_ms[0].category, MistakeCategory::Pressure);
    assert_eq!(cd_ms[1].category, MistakeCategory::Survival);
    assert_eq!(cd_ms[2].category, MistakeCategory::Pressure);
}

#[test]
fn t02_coach_rules_catalog_trk_followup_prefix_stripping_and_zero_blank_tips() {
    // 1. Canonical COACH_RULES catalog: 21 unique slugs across 6 explicit RuleGroups.
    assert_eq!(COACH_RULES.len(), 21);
    let mut slugs = std::collections::BTreeSet::new();
    let mut counts: std::collections::BTreeMap<RuleGroup, usize> =
        std::collections::BTreeMap::new();
    for desc in COACH_RULES {
        assert!(
            slugs.insert(desc.slug),
            "duplicate COACH_RULES slug: {}",
            desc.slug
        );
        assert!(!desc.label.trim().is_empty());
        assert!(!desc.summary.trim().is_empty());
        *counts.entry(desc.group).or_default() += 1;
    }
    assert_eq!(counts[&RuleGroup::Survival], 5);
    assert_eq!(counts[&RuleGroup::Interrupt], 1);
    assert_eq!(counts[&RuleGroup::Control], 7);
    assert_eq!(counts[&RuleGroup::Cooldowns], 2);
    assert_eq!(counts[&RuleGroup::Trinket], 2);
    assert_eq!(counts[&RuleGroup::Pressure], 4);
    assert!(
        COACH_RULES
            .iter()
            .any(|d| d.slug == "cd.unused" && d.group == RuleGroup::Cooldowns)
    );
    assert!(
        COACH_RULES
            .iter()
            .any(|d| d.slug == "cd.shelf" && d.group == RuleGroup::Cooldowns)
    );

    // 2. A3: trk.followup strips BOTH legacy v5/v6 prefix AND new v7 prefix cleanly.
    let mut r_trk = syn_round(
        "r-trk-prefix",
        "12/14/2026 12:00:00.000-8",
        Bracket::Arena3v3,
        Outcome::Loss,
    );
    r_trk.all_findings = vec![
        Finding {
            round: 1,
            at_ms: 10_000,
            fact: "Kidney Shot ended at Medallion use.".into(),
            confidence: "High".into(),
            tip: "Before pressing Medallion, check for their next control. Fear hit you 2.0 s after you broke Kidney Shot.".into(),
            kind: Some(FindingKind::TrinketUse { followup_cc: true }),
        },
        Finding {
            round: 1,
            at_ms: 140_000,
            fact: "Polymorph ended at Medallion use.".into(),
            confidence: "High".into(),
            tip: "Enemy follow-up CC was still available -> wait for their next control before pressing Medallion. Cyclone hit you 1.5 s after you broke Polymorph.".into(),
            kind: Some(FindingKind::TrinketUse { followup_cc: true }),
        },
    ];
    let trk_ms = round_mistakes(&r_trk, false);
    assert_eq!(trk_ms.len(), 2);
    assert_eq!(
        trk_ms[0].example,
        "Fear hit you 2.0 s after you broke Kidney Shot."
    );
    assert_eq!(
        trk_ms[1].example,
        "Cyclone hit you 1.5 s after you broke Polymorph."
    );

    // 3. Zero-blank-tips invariant across promoted kicks, non-actionable kicks, legacy rows,
    // deaths, slips, unused cooldowns, trinkets, and `Other` findings.
    let owner = Participant {
        side: Side::Owner,
        slot: 1,
        spec: syn_spec(70, "Paladin", "Retribution"),
    };
    let mut r_tips = syn_round(
        "r-zero-blank",
        "12/14/2026 12:00:00.000-8",
        Bracket::Arena3v3,
        Outcome::Loss,
    );
    r_tips.kicks = vec![
        Kick {
            at_ms: 10_000,
            spell: "Rebuke".into(),
            target: syn_spec(64, "Mage", "Frost"),
            landed: false,
            precognition: false,
            reason: "The kick was late by 50 ms after Polymorph completed.".into(),
            outcome: Some(KickOutcome::Late {
                spell: "Polymorph".into(),
                late_ms: 50,
            }),
        },
        Kick {
            at_ms: 20_000,
            spell: "Rebuke".into(),
            target: syn_spec(256, "Priest", "Discipline"),
            landed: false,
            precognition: true,
            reason: "No interrupt logged after Penance began. The target gained Precognition."
                .into(),
            outcome: Some(KickOutcome::Penance),
        },
        Kick {
            at_ms: 30_000,
            spell: "Rebuke".into(),
            target: syn_spec(267, "Warlock", "Destruction"),
            landed: false,
            precognition: false,
            reason: "Kicked after a stopped Fear cast (300 ms after start).".into(),
            outcome: Some(KickOutcome::StoppedCast {
                spell: "Fear".into(),
                after_ms: Some(300),
            }),
        },
    ];
    r_tips.all_findings = vec![
        // Non-actionable Late kick with empty Finding.tip (must fall back to shared kick_tip!)
        Finding {
            round: 1,
            at_ms: 10_000,
            fact: "You used Rebuke on Frost Mage. The kick was late by 50 ms after Polymorph completed.".into(),
            confidence: "Medium".into(),
            tip: String::new(),
            kind: Some(FindingKind::KickMiss {
                spell: "Rebuke".into(),
            }),
        },
        Finding {
            round: 1,
            at_ms: 60_000,
            fact: "No Avenging Wrath cast was logged in 90 s of combat.".into(),
            confidence: "High".into(),
            tip: String::new(),
            kind: Some(FindingKind::UnusedCooldown {
                spell_id: 31884,
                spell: "Avenging Wrath".into(),
                seconds: 90,
            }),
        },
        Finding {
            round: 1,
            at_ms: 70_000,
            fact: "Legacy other finding.".into(),
            confidence: "Medium".into(),
            tip: String::new(),
            kind: Some(FindingKind::Other),
        },
    ];
    r_tips.death_findings = vec![DeathFinding {
        rule: DeathRule::D1,
        actor: owner.clone(),
        victim: owner,
        spell_id: 642,
        spell: "Divine Shield".into(),
        lethal_source: "Chaos Bolt".into(),
        distance_yd: None,
        finding: Finding {
            round: 1,
            at_ms: 85_000,
            fact: "Divine Shield was estimated ready for you when you died after Chaos Bolt."
                .into(),
            confidence: "Medium".into(),
            tip: String::new(),
            ..Default::default()
        },
    }];
    let all_ms = round_mistakes(&r_tips, true);
    assert!(all_ms.len() >= 6);
    for m in &all_ms {
        assert!(
            !m.tip.trim().is_empty(),
            "zero-blank-tips invariant violated for rule {} ({}): {:?}",
            m.rule_slug,
            m.text,
            m
        );
    }
    assert!(
        all_ms
            .iter()
            .find(|m| m.rule_slug == "death.d1")
            .unwrap()
            .tip
            .contains("estimated ready")
    );
    assert!(
        all_ms
            .iter()
            .find(|m| m.rule_slug == "cd.unused")
            .unwrap()
            .tip
            .contains("estimated ready")
    );
}
