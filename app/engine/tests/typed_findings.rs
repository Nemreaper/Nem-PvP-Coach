use engine::{
    Death, DeathFinding, DeathRule, Finding, FindingKind, Kick, KickOutcome, MistakeCategory,
    MistakeImpact, Participant, ReportWarning, Round, Side, Slip, Spec, actionable_mistakes,
    round_mistakes,
};
use rusqlite::{Connection, params};
use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("nem-typed-{tag}-{}-{seq}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// Hand-authored legacy v5 SQLite `Stored` row JSON (pre-v6: omits `rules`, `all_findings`,
/// `slips`, `Kick.outcome`, and `Finding.kind`).
const LEGACY_V5_STORED_JSON: &str = r#"{
  "start": 1764550800000,
  "roster": 0,
  "round": {
    "id": "1764550800000-1505-3v3",
    "date": "12/1/2026 01:00:00.000-8",
    "bracket": "3v3",
    "map": "Nagrand Arena",
    "map_id": 1505,
    "duration_ms": 95000,
    "active_ms": 90000,
    "complete": true,
    "has_end": true,
    "result": "Loss",
    "reason": "Arena match end.",
    "own": {"id": 254, "class": "Hunter", "name": "Marksmanship"},
    "allies": [{"id": 254, "class": "Hunter", "name": "Marksmanship"}],
    "enemies": [{"id": 267, "class": "Warlock", "name": "Destruction"}],
    "team_mmr": [1900, 1920],
    "replay": {"file": "missing.txt", "start": 0, "end": 100, "build": "12.1.7"},
    "kicks": [
      {
        "at_ms": 15000,
        "spell": "Counter Shot",
        "target": {"id": 267, "class": "Warlock", "name": "Destruction"},
        "landed": true,
        "reason": "Interrupted Fear.",
        "precognition": false
      },
      {
        "at_ms": 42000,
        "spell": "Counter Shot",
        "target": {"id": 267, "class": "Warlock", "name": "Destruction"},
        "landed": false,
        "reason": "The kick was late by 63 ms after Chaos Bolt completed. The target gained Precognition.",
        "precognition": true
      }
    ],
    "possible": [],
    "cooldowns": [],
    "control": [],
    "control_ms": 0,
    "trinkets": [],
    "death": {
      "at_ms": 92000,
      "damage": {"Destruction Warlock · Chaos Bolt": 250000},
      "overkill": {},
      "control": [],
      "estimated_ready": []
    },
    "death_findings": [],
    "findings": [
      {
        "round": 1,
        "at_ms": 42000,
        "fact": "You used Counter Shot on Destruction Warlock. The kick was late by 63 ms after Chaos Bolt completed. The target gained Precognition.",
        "confidence": "Medium",
        "tip": "Press Counter Shot earlier on Chaos Bolt."
      },
      {
        "round": 1,
        "at_ms": 92000,
        "fact": "Destruction Warlock · Chaos Bolt dealt 250000 effective damage in the last five seconds. Absorbed damage and overkill are excluded.",
        "confidence": "Medium",
        "tip": ""
      },
      {
        "round": 1,
        "at_ms": 92000,
        "fact": "No Scatter Shot cast was logged in 90 s of combat.",
        "confidence": "High",
        "tip": "Review whether there was a safe opening for Scatter Shot during those 90 s."
      }
    ]
  }
}"#;

/// Hand-authored legacy v6 SQLite `Stored` row JSON (version 6, DATA_REVISION 5, written
/// before typed `Kick.outcome` and `Finding.kind` existed — deliberately omits both fields).
const LEGACY_V6_STORED_JSON: &str = r#"{
  "start": 1764554400000,
  "roster": 0,
  "round": {
    "id": "1764554400000-1505-3v3",
    "date": "12/1/2026 02:00:00.000-8",
    "bracket": "3v3",
    "map": "Nagrand Arena",
    "map_id": 1505,
    "duration_ms": 100000,
    "active_ms": 95000,
    "complete": true,
    "has_end": true,
    "result": "Win",
    "reason": "Arena match end.",
    "own": {"id": 254, "class": "Hunter", "name": "Marksmanship"},
    "allies": [{"id": 254, "class": "Hunter", "name": "Marksmanship"}],
    "enemies": [{"id": 267, "class": "Warlock", "name": "Destruction"}],
    "team_mmr": [1910, 1925],
    "replay": {"file": "missing2.txt", "start": 0, "end": 100, "build": "12.1.7"},
    "kicks": [
      {
        "at_ms": 20000,
        "spell": "Counter Shot",
        "target": {"id": 267, "class": "Warlock", "name": "Destruction"},
        "landed": false,
        "reason": "Immune.",
        "precognition": false
      },
      {
        "at_ms": 50000,
        "spell": "Counter Shot",
        "target": {"id": 267, "class": "Warlock", "name": "Destruction"},
        "landed": false,
        "reason": "A teammate kicked first.",
        "precognition": false
      }
    ],
    "possible": [],
    "cooldowns": [],
    "control": [],
    "control_ms": 0,
    "trinkets": [{"at_ms": 30000, "removed": ["Kidney Shot"]}],
    "death": null,
    "death_findings": [],
    "slips": [],
    "rules": [6, 5],
    "findings": [
      {
        "round": 1,
        "at_ms": 20000,
        "fact": "0 of 2 kicks interrupted a cast.",
        "confidence": "High",
        "tip": "Rewatch the kick at 0:20 first."
      },
      {
        "round": 1,
        "at_ms": 30000,
        "fact": "Kidney Shot ended at Medallion use.",
        "confidence": "High",
        "tip": "Before pressing Medallion, check for their next control. Fear hit you 2.0 s after you broke Kidney Shot."
      }
    ],
    "all_findings": [
      {
        "round": 1,
        "at_ms": 20000,
        "fact": "0 of 2 kicks interrupted a cast.",
        "confidence": "High",
        "tip": "Rewatch the kick at 0:20 first."
      },
      {
        "round": 1,
        "at_ms": 30000,
        "fact": "Kidney Shot ended at Medallion use.",
        "confidence": "High",
        "tip": "Before pressing Medallion, check for their next control. Fear hit you 2.0 s after you broke Kidney Shot."
      }
    ]
  }
}"#;

#[test]
fn hand_authored_legacy_v5_and_v6_sqlite_rows_resolve_typed_kicks_mistakes_and_warnings() {
    let dir = temp_dir("legacy-v5-v6");
    let db = dir.join("coach.sqlite");
    let c = Connection::open(&db).unwrap();
    c.execute_batch(
        "CREATE TABLE rounds(id TEXT,version INTEGER,quality INTEGER,data TEXT,PRIMARY KEY(id,version))",
    )
    .unwrap();
    c.execute(
        "INSERT INTO rounds VALUES(?1,?2,?3,?4)",
        params!["1764550800000-1505-3v3", 5, 100, LEGACY_V5_STORED_JSON],
    )
    .unwrap();
    c.execute(
        "INSERT INTO rounds VALUES(?1,?2,?3,?4)",
        params!["1764554400000-1505-3v3", 6, 100, LEGACY_V6_STORED_JSON],
    )
    .unwrap();
    // Add an ancient v2 row so `older_hidden_rounds` and `OlderRulesHidden` are also exercised.
    c.execute(
        "INSERT INTO rounds VALUES(?1,?2,?3,?4)",
        params!["1764500000000-1505-3v3", 2, 100, LEGACY_V5_STORED_JSON],
    )
    .unwrap();
    drop(c);

    let report = engine::load(&db).unwrap();
    assert_eq!(report.matches.len(), 2);
    // Under RULE_VERSION = 7, both v5 and v6 fallback rows are shown as older rules.
    assert_eq!(report.older_shown_rounds, 2);
    assert_eq!(report.older_hidden_rounds, 1);
    assert!(
        report
            .typed_warnings
            .contains(&ReportWarning::OlderRulesShown { count: 2 })
    );
    assert!(
        report
            .typed_warnings
            .contains(&ReportWarning::OlderRulesHidden { count: 1 })
    );
    // Additive: legacy CLI string warnings remain intact.
    assert!(
        report
            .warnings
            .iter()
            .any(|w| w.contains("2 older rounds are shown with older rules"))
    );
    assert!(
        report
            .warnings
            .iter()
            .any(|w| w.contains("1 older rounds need source logs to recompute."))
    );

    // Legacy v5 round (missing `outcome` and `kind` fields) resolves through missing-field fallback.
    let r_v5 = &report.matches[0].rounds[0];
    assert_eq!(r_v5.rules, (5, 0));
    assert_eq!(r_v5.kicks[0].outcome, None);
    assert_eq!(
        r_v5.kicks[0].resolved_outcome(),
        KickOutcome::Interrupted {
            spell: "Fear".into()
        }
    );
    assert_eq!(
        r_v5.kicks[1].resolved_outcome(),
        KickOutcome::Late {
            spell: "Chaos Bolt".into(),
            late_ms: 63,
        }
    );
    let m_v5 = round_mistakes(r_v5, false);
    assert_eq!(
        m_v5.len(),
        2,
        "death recap excluded; late kick + unused stay"
    );
    assert_eq!(m_v5[0].category, MistakeCategory::Interrupt);
    assert_eq!(m_v5[0].impact, MistakeImpact::High);
    assert_eq!(m_v5[0].rule_slug, "kick.miss");
    assert_eq!(m_v5[0].short_tag, "LATE 63ms · PRECOG");
    assert_eq!(
        m_v5[0].text,
        "Counter Shot hit 63 ms after Chaos Bolt finished, giving Precognition."
    );
    assert_eq!(m_v5[1].category, MistakeCategory::Control);
    assert_eq!(m_v5[1].rule_slug, "cd.unused");
    assert_eq!(m_v5[1].spell.as_deref(), Some("Scatter Shot"));
    assert_eq!(m_v5[1].short_tag, "SCATTER SHOT UNUSED");
    assert_eq!(m_v5.len(), actionable_mistakes(r_v5).len());

    // Legacy v6 round (version=6, rules=[6,5], missing `outcome` and `kind`) falls back cleanly
    // and automatically drops Immune/TeammateFirst cards under v7 projection.
    let r_v6 = &report.matches[1].rounds[0];
    assert_eq!(r_v6.rules, (6, 5));
    assert_eq!(r_v6.kicks[0].outcome, None);
    assert_eq!(r_v6.kicks[0].resolved_outcome(), KickOutcome::Immune);
    assert_eq!(r_v6.kicks[1].resolved_outcome(), KickOutcome::TeammateFirst);
    let m_v6 = round_mistakes(r_v6, false);
    assert_eq!(
        m_v6.len(),
        1,
        "v7 projection keeps trinket follow-up and drops Immune + TeammateFirst cards"
    );
    assert_eq!(m_v6[0].category, MistakeCategory::Trinket);
    assert_eq!(m_v6[0].rule_slug, "trk.followup");
    assert_eq!(m_v6.len(), actionable_mistakes(r_v6).len());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn typed_round_mistakes_uses_structured_kinds_even_when_prose_wording_changes() {
    let owner = Participant {
        side: Side::Owner,
        slot: 1,
        spec: Spec {
            id: 256,
            class: "Priest".into(),
            name: "Discipline".into(),
        },
    };
    let ally = Participant {
        side: Side::Ally,
        slot: 2,
        spec: Spec {
            id: 254,
            class: "Hunter".into(),
            name: "Marksmanship".into(),
        },
    };
    let r = Round {
        complete: true,
        active_ms: 95_000,
        duration_ms: 95_000,
        kicks: vec![Kick {
            at_ms: 12_000,
            spell: "Counter Shot".into(),
            target: Spec {
                id: 267,
                class: "Warlock".into(),
                name: "Destruction".into(),
            },
            landed: false,
            // Deliberately non-legacy prose wording: typed `outcome` must drive everything.
            reason: "Completely custom wording with no magic tokens.".into(),
            precognition: true,
            outcome: Some(KickOutcome::Late {
                spell: "Chaos Bolt".into(),
                late_ms: 45,
            }),
        }],
        death: Some(Death {
            at_ms: 90_000,
            damage: BTreeMap::from([("Destruction Warlock · Chaos Bolt".into(), 200_000)]),
            ..Default::default()
        }),
        death_findings: vec![
            DeathFinding {
                rule: DeathRule::D2,
                actor: owner.clone(),
                victim: owner.clone(),
                spell_id: 33206,
                spell: "Pain Suppression".into(),
                lethal_source: "Chaos Bolt".into(),
                distance_yd: None,
                finding: Finding {
                    round: 1,
                    at_ms: 90_000,
                    fact: "Custom owner death sentence.".into(),
                    tip: "Use Pain Suppression.".into(),
                    confidence: "High".into(),
                    kind: Some(FindingKind::DeathSave {
                        rule: DeathRule::D2,
                        spell: "Pain Suppression".into(),
                    }),
                },
            },
            DeathFinding {
                rule: DeathRule::D1,
                actor: ally.clone(),
                victim: ally,
                spell_id: 186265,
                spell: "Aspect of the Turtle".into(),
                lethal_source: "Chaos Bolt".into(),
                distance_yd: None,
                finding: Finding {
                    round: 1,
                    at_ms: 88_000,
                    fact: "Custom ally death sentence.".into(),
                    tip: "Check Turtle.".into(),
                    confidence: "Medium".into(),
                    kind: Some(FindingKind::DeathSave {
                        rule: DeathRule::D1,
                        spell: "Aspect of the Turtle".into(),
                    }),
                },
            },
        ],
        slips: vec![Slip {
            rule: "ctl.walled".into(),
            at_ms: 30_000,
            impact: MistakeImpact::High,
            confidence: "High".into(),
            spell_id: 1833,
            target: None,
            fact: "Stunned into immunity.".into(),
            tip: "Wait for DR reset.".into(),
        }],
        all_findings: vec![
            Finding {
                round: 1,
                at_ms: 12_000,
                fact: "Custom kick total wording.".into(),
                confidence: "High".into(),
                tip: String::new(),
                kind: Some(FindingKind::KickSummary {
                    landed: 0,
                    total: 1,
                }),
            },
            Finding {
                round: 1,
                at_ms: 90_000,
                fact: "Custom recap wording.".into(),
                confidence: "Medium".into(),
                tip: String::new(),
                kind: Some(FindingKind::DeathRecap {
                    source: "Chaos Bolt".into(),
                    damage: 200_000,
                }),
            },
            Finding {
                round: 1,
                at_ms: 40_000,
                fact: "Custom unused wording.".into(),
                confidence: "High".into(),
                tip: "Press Scatter Shot.".into(),
                kind: Some(FindingKind::UnusedCooldown {
                    spell_id: 213691,
                    spell: "Scatter Shot".into(),
                    seconds: 95,
                }),
            },
            Finding {
                round: 1,
                at_ms: 50_000,
                fact: "Custom bare medallion wording.".into(),
                confidence: "High".into(),
                tip: String::new(),
                kind: Some(FindingKind::TrinketUse { followup_cc: false }),
            },
            Finding {
                round: 1,
                at_ms: 60_000,
                fact: "Custom followed medallion wording.".into(),
                confidence: "High".into(),
                tip: "Check next CC.".into(),
                kind: Some(FindingKind::TrinketUse { followup_cc: true }),
            },
        ],
        ..Default::default()
    };

    let owner_only = round_mistakes(&r, false);
    assert_eq!(owner_only.len(), 5);
    assert_eq!(owner_only.len(), actionable_mistakes(&r).len());
    assert_eq!(owner_only[0].rule_slug, "death.d2");
    assert_eq!(owner_only[0].actor, None);
    assert_eq!(owner_only[1].rule_slug, "cd.unused");
    assert_eq!(owner_only[1].spell.as_deref(), Some("Scatter Shot"));
    assert_eq!(owner_only[2].rule_slug, "trk.followup");
    assert_eq!(owner_only[3].rule_slug, "kick.miss");
    assert_eq!(owner_only[3].short_tag, "LATE 45ms · PRECOG");
    assert_eq!(owner_only[4].rule_slug, "ctl.walled");
    assert_eq!(owner_only[4].short_tag, "WALLED");

    let with_lobby = round_mistakes(&r, true);
    assert_eq!(with_lobby.len(), 6);
    assert_eq!(with_lobby[5].rule_slug, "death.d1");
    assert_eq!(
        with_lobby[5].actor.as_ref().map(|p| p.side),
        Some(Side::Ally)
    );
}

#[test]
fn stopped_cast_kick_wording_matches_v093_for_calibration_compatibility() {
    // Regression test for F3: saved Fair / Not fair verdicts in calibration.json match on exact
    // `fact` (`RoundMistake.text`), so stopped-cast kick wording must match v0.9.3 character for
    // character across both typed (`outcome: Some`) and legacy (`outcome: None`) rows.
    let mk_round = |k: Kick| Round {
        id: "r-stopped".into(),
        kicks: vec![k],
        ..Default::default()
    };

    // 1. Timed stopped cast without Precognition (typed and legacy fallback).
    let timed_reason = "Kicked after a stopped Fear cast (400 ms after start).";
    for outcome in [
        Some(KickOutcome::StoppedCast {
            spell: "Fear".into(),
            after_ms: Some(400),
        }),
        None,
    ] {
        let k = Kick {
            at_ms: 12_000,
            spell: "Counter Shot".into(),
            landed: false,
            reason: timed_reason.into(),
            precognition: false,
            outcome,
            ..Default::default()
        };
        assert_eq!(
            k.resolved_outcome().short_parts(),
            (
                "NO INTERRUPT".into(),
                "No interrupt on a stopped Fear cast (400 ms after start).".into(),
            )
        );
        let mistakes = round_mistakes(&mk_round(k), false);
        assert_eq!(mistakes.len(), 1);
        assert_eq!(
            mistakes[0].text,
            "Counter Shot: No interrupt on a stopped Fear cast (400 ms after start).."
        );
        assert_eq!(mistakes[0].short_tag, "NO INTERRUPT");
    }

    // 2. Untimed stopped cast with Precognition (typed and legacy fallback).
    let plain_reason = "Kicked after a stopped Fear cast.";
    for outcome in [
        Some(KickOutcome::StoppedCast {
            spell: "Fear".into(),
            after_ms: None,
        }),
        None,
    ] {
        let k = Kick {
            at_ms: 15_000,
            spell: "Counter Shot".into(),
            landed: false,
            reason: plain_reason.into(),
            precognition: true,
            outcome,
            ..Default::default()
        };
        assert_eq!(
            k.resolved_outcome().short_parts(),
            (
                "NO INTERRUPT".into(),
                "No interrupt on a stopped Fear cast.".into(),
            )
        );
        let mistakes = round_mistakes(&mk_round(k), false);
        assert_eq!(mistakes.len(), 1);
        assert_eq!(
            mistakes[0].text,
            "Counter Shot: No interrupt on a stopped Fear cast., giving Precognition."
        );
        assert_eq!(mistakes[0].short_tag, "NO INTERRUPT · PRECOG");
    }
}
