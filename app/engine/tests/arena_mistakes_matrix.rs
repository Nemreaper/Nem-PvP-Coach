//! Ticket 06 cross-slice integration & mode-boundary suite (`arena_mistakes_matrix`).
//!
//! Verifies system-wide invariants across all 29 `COACH_RULES` slugs, 1-to-1 parity with
//! `research/RULE-COVERAGE.md` (14 `Live-verified` / 15 `Synthetic-only`), P1-P5 checkpoints,
//! BG and unverified build gates (`ADR-0001`/`ADR-0002`), `v5`–`v9` SQLite fallback exclusion
//! from `v10` Trends, duplicate-import idempotency, forward-only `history.rs:321-337` Medallion
//! propagation parity, and legacy `Calibration` C8 parent->child fallback.

use engine::{
    Bracket, COACH_RULES, CalibrationRecord, CalibrationVerdict, DATA_REVISION, MistakeFilter,
    RULE_VERSION, RuleGroup, TimeWindow, import, insights_filtered, load, match_calibration_index,
    parent_split_slug, round_mistakes_filtered, round_mistakes_with_dismissed,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

static SEQ: AtomicU64 = AtomicU64::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("nem-t06-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

#[test]
fn t06_coach_rules_29_slugs_7_groups_p3_labels_and_rule_coverage_doc_parity() {
    assert_eq!(RULE_VERSION, 10);
    assert_eq!(DATA_REVISION, 5);
    assert_eq!(COACH_RULES.len(), 29);

    let mut slugs = BTreeSet::new();
    let mut group_counts: BTreeMap<RuleGroup, usize> = BTreeMap::new();
    let mut live_count = 0usize;
    let mut synthetic_count = 0usize;
    for r in COACH_RULES {
        assert!(slugs.insert(r.slug), "duplicate slug {}", r.slug);
        assert!(!r.label.trim().is_empty(), "empty label on {}", r.slug);
        assert!(!r.summary.trim().is_empty(), "empty summary on {}", r.slug);
        *group_counts.entry(r.group).or_default() += 1;
        if r.live_verified {
            live_count += 1;
        } else {
            synthetic_count += 1;
        }
    }
    assert_eq!(group_counts.len(), 7);
    assert_eq!(group_counts[&RuleGroup::Survival], 6);
    assert_eq!(group_counts[&RuleGroup::Interrupt], 1);
    assert_eq!(group_counts[&RuleGroup::Control], 5);
    assert_eq!(group_counts[&RuleGroup::Dispel], 6);
    assert_eq!(group_counts[&RuleGroup::Cooldowns], 2);
    assert_eq!(group_counts[&RuleGroup::Trinket], 2);
    assert_eq!(group_counts[&RuleGroup::Pressure], 7);
    assert_eq!(
        live_count, 17,
        "expected 17 live_verified rules (F1/Rev 5a)"
    );
    assert_eq!(
        synthetic_count, 12,
        "expected 12 synthetic-only rules (F1/Rev 5a)"
    );

    // P3 renamed labels
    let label_of = |slug: &str| {
        COACH_RULES
            .iter()
            .find(|r| r.slug == slug)
            .unwrap_or_else(|| panic!("missing slug {slug}"))
            .label
    };
    assert_eq!(label_of("kick.miss"), "Kick locked nobody out");
    assert_eq!(label_of("clr.curse_slow"), "Slow decurse");
    assert_eq!(label_of("clr.haven_slow"), "Slow Sanctuary");

    // 1-to-1 parity with research/RULE-COVERAGE.md (status AND Label column!).
    // `research/` is excluded from public-mirror `git archive` exports via `.gitattributes`,
    // so run the doc-parity block whenever the file exists and skip only that block otherwise.
    let doc_path = repo_root().join("research").join("RULE-COVERAGE.md");
    if doc_path.exists() {
        let doc = fs::read_to_string(&doc_path)
            .unwrap_or_else(|e| panic!("failed to read {}: {e}", doc_path.display()));
        assert!(
            doc.contains("Engine rule version 10"),
            "RULE-COVERAGE.md must document Engine rule version 10"
        );
        for r in COACH_RULES {
            let expected_status = if r.live_verified {
                "`Live-verified`"
            } else {
                "`Synthetic-only`"
            };
            let expected_label_cell = format!("| `{}` |", r.label);
            let row_prefix = format!("| `{}` |", r.slug);
            let row = doc
                .lines()
                .find(|line| line.starts_with(&row_prefix))
                .unwrap_or_else(|| panic!("missing row for `{}` in RULE-COVERAGE.md", r.slug));
            assert!(
                row.contains(expected_status),
                "RULE-COVERAGE.md row for `{}` must contain {expected_status}, got: {row}",
                r.slug
            );
            assert!(
                row.contains(&expected_label_cell),
                "RULE-COVERAGE.md Label column for `{}` must match COACH_RULES `{}` 1-to-1, got: {row}",
                r.slug,
                r.label
            );
        }
        // Required caveats, omitted whiff rows, corrected Black Arrow citation (Guardrail #4), and P1-P5
        assert!(doc.contains("splash/cleave") && doc.contains("live-verified"));
        for omitted in ["197214", "343527", "198013", "262161", "370965"] {
            assert!(
                doc.contains(omitted),
                "RULE-COVERAGE.md must record omitted brst.whiff row {omitted}"
            );
        }
        assert!(
            doc.contains("721007"),
            "RULE-COVERAGE.md must cite corrected Black Arrow damage line 721007"
        );
        for checkpoint in ["`P1`", "`P2`", "`P3`", "`P4`", "`P5`"] {
            assert!(
                doc.contains(checkpoint),
                "RULE-COVERAGE.md must record pre-public checkpoint {checkpoint}"
            );
        }
        assert!(doc.contains("catalog-v1.json:183") && doc.contains("LGPL-2.1"));
    }
}

#[test]
fn t06_mode_boundaries_bg_and_unverified_build_and_idempotent_import() {
    let dir = temp_dir("boundaries");
    let db = dir.join("coach.sqlite");

    // 1. Unverified build (12.1.8) -> zero Arena slips, death_findings, possible prompts, or mistakes.
    let unverified_log = concat!(
        "12/28/2026 19:00:00.000-8  COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.8,PROJECT_ID,1\r\n",
        "12/28/2026 19:00:00.000-8  ARENA_MATCH_START,2563,33,2v2,1\r\n",
        "12/28/2026 19:00:00.000-8  COMBATANT_INFO,Player-0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,261,[],(0,0,0,0),[(270605,528,(),(),())],[]\r\n",
        "12/28/2026 19:00:00.000-8  COMBATANT_INFO,Player-1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,256,[],(0,0,0,0),[(270605,528,(),(),())],[]\r\n",
        "12/28/2026 19:00:00.000-8  COMBATANT_INFO,Player-2,1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,64,[],(0,0,0,0),[(270605,528,(),(),())],[]\r\n",
        "12/28/2026 19:00:00.000-8  COMBATANT_INFO,Player-3,1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,105,[],(0,0,0,0),[(270605,528,(),(),())],[]\r\n",
        "12/28/2026 19:00:05.000-8  SPELL_CAST_SUCCESS,Player-0,\"Owner\",0x511,0x0,Player-2,\"Mage\",0x548,0x0,280719,\"Secret Technique\",0x1\r\n",
        "12/28/2026 19:00:40.000-8  ARENA_MATCH_END,0,40,2000,2000\r\n",
    );
    let p_unv = dir.join("WoWCombatLog-unverified.txt");
    fs::write(&p_unv, unverified_log).unwrap();
    let rep_unv = import(&p_unv, &db).unwrap();
    assert_eq!(rep_unv.matches.len(), 1);
    let r_unv = &rep_unv.matches[0].rounds[0];
    assert!(r_unv.slips.is_empty());
    assert!(r_unv.death_findings.is_empty());
    assert!(r_unv.possible.is_empty());
    assert!(round_mistakes_with_dismissed(r_unv, false, &MistakeFilter::default()).is_empty());

    // 2. BG modes (Blitz, Rbg, UnratedBg) emit zero mistakes / death_findings / slips / possible.
    for bg_bracket in [Bracket::Blitz, Bracket::Rbg, Bracket::UnratedBg] {
        let mut bg_round = r_unv.clone();
        bg_round.bracket = bg_bracket.clone();
        bg_round.replay.build = "12.1.7".into();
        assert!(
            round_mistakes_filtered(&bg_round, false, &MistakeFilter::default()).is_empty(),
            "BG bracket {bg_bracket:?} must emit zero mistakes"
        );
    }

    // 3. Verified 12.1.7 Arena log imported twice -> idempotent (zero duplicate rounds/mistakes),
    //    and every emitted mistake has a non-empty tip.
    let arena_log = concat!(
        "12/28/2026 19:10:00.000-8  COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7,PROJECT_ID,1\r\n",
        "12/28/2026 19:10:00.000-8  ARENA_MATCH_START,2563,33,2v2,1\r\n",
        "12/28/2026 19:10:00.000-8  COMBATANT_INFO,Player-0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,261,[],(0,0,0,0),[(270605,528,(),(),())],[]\r\n",
        "12/28/2026 19:10:00.000-8  COMBATANT_INFO,Player-1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,256,[],(0,0,0,0),[(270605,528,(),(),())],[]\r\n",
        "12/28/2026 19:10:00.000-8  COMBATANT_INFO,Player-2,1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,64,[],(0,0,0,0),[(270605,528,(),(),())],[]\r\n",
        "12/28/2026 19:10:00.000-8  COMBATANT_INFO,Player-3,1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,105,[],(0,0,0,0),[(270605,528,(),(),())],[]\r\n",
        "12/28/2026 19:10:05.000-8  SPELL_CAST_SUCCESS,Player-0,\"Owner\",0x511,0x0,Player-2,\"Mage\",0x548,0x0,1766,\"Kick\",0x1\r\n",
        "12/28/2026 19:10:12.000-8  SPELL_CAST_SUCCESS,Player-0,\"Owner\",0x511,0x0,Player-2,\"Mage\",0x548,0x0,280719,\"Secret Technique\",0x1\r\n",
        "12/28/2026 19:10:40.000-8  ARENA_MATCH_END,0,40,2000,2000\r\n",
    );
    let p_arena = dir.join("WoWCombatLog-arena.txt");
    fs::write(&p_arena, arena_log).unwrap();
    let db2 = dir.join("coach2.sqlite");
    let first = import(&p_arena, &db2).unwrap();
    let second = import(&p_arena, &db2).unwrap();
    let loaded = load(&db2).unwrap();
    assert_eq!(first.matches.len(), 1);
    assert_eq!(second.matches.len(), 1);
    assert_eq!(
        loaded.matches.len(),
        1,
        "duplicate import must be idempotent"
    );
    assert_eq!(loaded.matches[0].rounds.len(), 1);
    let ms = round_mistakes_with_dismissed(
        &loaded.matches[0].rounds[0],
        false,
        &MistakeFilter::default(),
    );
    assert!(ms.iter().any(|m| m.rule_slug == "kick.miss"));
    assert!(ms.iter().any(|m| m.rule_slug == "brst.whiff"));
    for m in &ms {
        assert!(!m.tip.trim().is_empty(), "zero blank tips allowed: {m:?}");
    }

    // 4. v5-v9 fallback rounds load cleanly without contaminating v10 Trends (is_current_rules).
    let mut legacy_match = loaded.matches[0].clone();
    legacy_match.id = "legacy-v9-match".into();
    legacy_match.rounds[0].id = "legacy-v9-r1".into();
    legacy_match.rounds[0].rules = (9, DATA_REVISION);
    assert_ne!(legacy_match.rounds[0].rules, (RULE_VERSION, DATA_REVISION));
    assert_eq!(
        loaded.matches[0].rounds[0].rules,
        (RULE_VERSION, DATA_REVISION)
    );
    let ins_legacy_only = insights_filtered(
        &[legacy_match],
        None,
        None,
        TimeWindow::All,
        0,
        &MistakeFilter::default(),
    );
    assert_eq!(
        ins_legacy_only.habits.scored_rounds, 0,
        "v5-v9 fallback rounds must not contaminate v10 Habits"
    );
    assert_eq!(ins_legacy_only.habits.older_rule_rounds, 1);
    assert_eq!(
        ins_legacy_only.trend.scored_rounds, 0,
        "v5-v9 fallback rounds must not contaminate v10 Trends"
    );
    assert_eq!(ins_legacy_only.trend.older_rule_rounds, 1);
    assert_eq!(ins_legacy_only.trend.total_mistakes, 0);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn t06_legacy_calibration_c8_counts_all_matching_parent_entries_before_verdict() {
    assert_eq!(parent_split_slug("brst.parry"), Some("brst.evade"));
    assert_eq!(parent_split_slug("clr.curse"), Some("clr.linger"));
    assert_eq!(parent_split_slug("clr.curse_slow"), Some("clr.slow"));
    assert_eq!(parent_split_slug("clr.haven_slow"), Some("clr.haven"));
    assert_eq!(parent_split_slug("kick.miss"), None);

    fn key_of(r: &CalibrationRecord) -> (&str, u32, &str, &str) {
        (
            r.round_id.as_str(),
            r.at_ms,
            r.rule.as_str(),
            r.fact.as_str(),
        )
    }
    fn verdict_of(r: &CalibrationRecord) -> CalibrationVerdict {
        r.verdict
    }

    // Single NotFair parent -> inherits onto child when current_triple_count == 1.
    let single_not_fair = vec![CalibrationRecord {
        round_id: "r1".into(),
        at_ms: 15_000,
        rule: "brst.evade".into(),
        fact: "legacy parry text".into(),
        verdict: CalibrationVerdict::NotFair,
    }];
    assert_eq!(
        match_calibration_index(
            &single_not_fair,
            "r1",
            15_000,
            "brst.parry",
            "new parry text",
            1,
            key_of,
            verdict_of
        ),
        Some(0)
    );

    // C8: Two stored entries matching (round_id, at_ms, parent) — one Fair, one NotFair —
    // must count ALL matching parent entries BEFORE verdict check and refuse to inherit!
    let ambiguous_parent = vec![
        CalibrationRecord {
            round_id: "r1".into(),
            at_ms: 15_000,
            rule: "brst.evade".into(),
            fact: "entry 1".into(),
            verdict: CalibrationVerdict::Fair,
        },
        CalibrationRecord {
            round_id: "r1".into(),
            at_ms: 15_000,
            rule: "brst.evade".into(),
            fact: "entry 2".into(),
            verdict: CalibrationVerdict::NotFair,
        },
    ];
    assert_eq!(
        match_calibration_index(
            &ambiguous_parent,
            "r1",
            15_000,
            "brst.parry",
            "new parry text",
            1,
            key_of,
            verdict_of
        ),
        None,
        "C8: 2 stored parent entries (1 Fair + 1 NotFair) must NOT inherit"
    );
}

#[test]
fn t06_shuffle_medallion_forward_only_parity_between_resumed_incremental_and_full_reimport() {
    // End-to-end parity check through SQLite import (C1 / G2):
    // Round 1 casts 336126 with an unlisted trinket pair (999001, 270603);
    // Round 2 (same Shuffle lobby, identical pair, within 299_999 ms) inherits medallion proof
    // without casting 336126;
    // Compare incremental resumed import (R1 imported, then R2 appended and re-imported) vs fresh full import.
    let make_ci = |t: &str, gear: &str| {
        let mut s = String::new();
        for (i, (team, spec)) in [(0, 261), (0, 256), (0, 71), (1, 64), (1, 105), (1, 254)]
            .iter()
            .enumerate()
        {
            let g = if i == 0 { gear } else { "[]" };
            s.push_str(&format!(
                "{t}  COMBATANT_INFO,Player-{i},{team},{}{spec},[],(0,0,0,0),{g},[]\r\n",
                "0,".repeat(22)
            ));
        }
        s
    };
    let mut gear_slots = vec!["(0,0,(),(),())"; 18];
    gear_slots[12] = "(999001,344,(),(),())"; // unlisted Medallion item ID
    gear_slots[13] = "(270603,344,(),(),())"; // Insignia
    let unlisted_pair = format!("[{}]", gear_slots.join(","));

    let mut r1 = String::from(
        "12/28/2026 20:00:00.000-8  COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7,PROJECT_ID,1\r\n\
         12/28/2026 20:00:00.000-8  ARENA_MATCH_START,2563,42,Rated Solo Shuffle,1\r\n",
    );
    r1.push_str(&make_ci("12/28/2026 20:00:00.000-8", &unlisted_pair));
    r1.push_str(
        "12/28/2026 20:00:05.000-8  SPELL_CAST_SUCCESS,Player-0,\"Owner\",0x511,0,Player-0,\"Owner\",0x511,0,336126,\"Gladiator's Medallion\",0x1\r\n\
         12/28/2026 20:00:20.000-8  UNIT_DIED,0000000000000000,nil,0x80000000,0x80000000,Player-3,\"Mage\",0x548,0,0\r\n",
    );

    let mut r2 = String::from(
        "12/28/2026 20:01:00.000-8  ARENA_MATCH_START,2563,42,Rated Solo Shuffle,1\r\n",
    );
    r2.push_str(&make_ci("12/28/2026 20:01:00.000-8", &unlisted_pair));
    r2.push_str(
        "12/28/2026 20:01:05.000-8  SPELL_CAST_SUCCESS,Player-0,\"Owner\",0x511,0,Player-3,\"Mage\",0x548,0,185438,\"Shadowstrike\",0x1\r\n\
         12/28/2026 20:01:20.000-8  ARENA_MATCH_END,0,80,2000,2000\r\n",
    );

    // Path A: incremental import (import R1, then append R2 and import again)
    let dir_inc = temp_dir("med-inc");
    let log_inc = dir_inc.join("WoWCombatLog-shuf.txt");
    let db_inc = dir_inc.join("coach.sqlite");
    fs::write(&log_inc, &r1).unwrap();
    let _ = import(&log_inc, &db_inc).unwrap();
    let full_text = format!("{r1}{r2}");
    fs::write(&log_inc, &full_text).unwrap();
    let rep_inc = import(&log_inc, &db_inc).unwrap();

    // Path B: fresh full import
    let dir_full = temp_dir("med-full");
    let log_full = dir_full.join("WoWCombatLog-shuf.txt");
    let db_full = dir_full.join("coach.sqlite");
    fs::write(&log_full, &full_text).unwrap();
    let rep_full = import(&log_full, &db_full).unwrap();

    assert_eq!(rep_inc.matches.len(), 1);
    assert_eq!(rep_full.matches.len(), 1);
    assert_eq!(rep_inc.matches[0].rounds.len(), 2);
    assert_eq!(rep_full.matches[0].rounds.len(), 2);

    // Round 2 tracks 336126 (Gladiator's Medallion) in BOTH incremental and full import identically.
    let inc_has_med = rep_inc.matches[0].rounds[1]
        .cooldowns
        .iter()
        .any(|c| c.id == 336126);
    let full_has_med = rep_full.matches[0].rounds[1]
        .cooldowns
        .iter()
        .any(|c| c.id == 336126);
    assert!(
        inc_has_med,
        "resumed incremental import must inherit 336126 proof in R2"
    );
    assert_eq!(
        inc_has_med, full_has_med,
        "resumed incremental import and full reimport must match identically"
    );

    let _ = fs::remove_dir_all(&dir_inc);
    let _ = fs::remove_dir_all(&dir_full);
}
