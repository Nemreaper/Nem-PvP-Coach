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
    // Under RULE_VERSION = 8, both v5 and v6 fallback rows are shown as older rules.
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
    assert!(
        m_v6.is_empty(),
        "v9 projection retires trk.followup and drops Immune + TeammateFirst cards"
    );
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
            target_participant: None,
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
            spell_name: "Cheap Shot".into(),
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
    assert_eq!(owner_only.len(), 4);
    assert_eq!(owner_only.len(), actionable_mistakes(&r).len());
    assert_eq!(owner_only[0].rule_slug, "death.d2");
    assert_eq!(owner_only[0].actor, None);
    assert_eq!(owner_only[1].rule_slug, "cd.unused");
    assert_eq!(owner_only[1].spell.as_deref(), Some("Scatter Shot"));
    assert_eq!(owner_only[2].rule_slug, "kick.miss");
    assert_eq!(owner_only[2].short_tag, "LATE 45ms · PRECOG");
    assert_eq!(owner_only[3].rule_slug, "ctl.walled");
    assert_eq!(owner_only[3].short_tag, "WALLED");

    let with_lobby = round_mistakes(&r, true);
    assert_eq!(with_lobby.len(), 5);
    assert_eq!(with_lobby[4].rule_slug, "death.d1");
    assert_eq!(
        with_lobby[4].actor.as_ref().map(|p| p.side),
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

/// Build a 14-slot COMBATANT_INFO gear array placing `t1` in slot 12 and `t2` in slot 13.
fn gear_with_trinkets(t1: u32, t2: u32) -> String {
    let mut slots = Vec::with_capacity(14);
    for _ in 0..12 {
        slots.push("(0,0,(),(),())".to_string());
    }
    slots.push(format!("({t1},344,(),(),())"));
    slots.push(format!("({t2},344,(),(),())"));
    format!("[{}]", slots.join(","))
}

fn shuffle_round_block(
    start_ts: &str,
    map_id: u32,
    players: &[(&str, u32, u32, &str)], // (guid, team, spec, gear_str)
    owner_guid: &str,
    extra_events: &str,
    end_line: Option<&str>,
) -> String {
    let mut s = format!("{start_ts}  ARENA_MATCH_START,{map_id},42,Rated Solo Shuffle,0\r\n");
    for (guid, team, spec_id, gear) in players {
        s.push_str(&format!(
            "{start_ts}  COMBATANT_INFO,{guid},{team},{}{spec_id},[],(0),{gear}\r\n",
            "0,".repeat(22)
        ));
    }
    // Establish owner POV on the opening line so `s.me` resolves deterministically.
    let enemy_guid = players
        .iter()
        .find(|(g, _, _, _)| *g != owner_guid)
        .map_or("Player-1", |(g, _, _, _)| *g);
    s.push_str(&format!(
        "{start_ts}  SPELL_CAST_SUCCESS,{owner_guid},\"Owner\",0x511,0,{enemy_guid},\"Enemy\",0x548,0,99,\"Opener\",1\r\n"
    ));
    s.push_str(extra_events);
    if let Some(el) = end_line {
        s.push_str(el);
        if !el.ends_with('\n') {
            s.push_str("\r\n");
        }
    }
    s
}

#[test]
fn t01_rule_version_10_kick_non_roster_survival_mirror_specs_and_slip_spell_fallback() {
    assert_eq!(engine::RULE_VERSION, 10);
    assert_eq!(engine::DATA_REVISION, 5);
    assert!(
        engine::COACH_RULES
            .iter()
            .any(|r| r.slug == "kick.miss" && r.label == "Kick locked nobody out"),
        "P3: kick.miss label must be renamed to 'Kick locked nobody out'"
    );

    // B4: Non-roster pet/creature kick destination must survive without panicking or dropping the round,
    // yielding `target_participant == None`, while mirror-spec enemy players disambiguate cleanly.
    let dir = temp_dir("b4-kicks");
    let log_path = dir.join("WoWCombatLog-b4.txt");
    let db = dir.join("coach.sqlite");
    let log = concat!(
        "12/26/2026 06:00:00.000-8  COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7,PROJECT_ID,1\r\n",
        "12/26/2026 06:00:01.000-8  ARENA_MATCH_START,1505,42,3v3,1\r\n",
        "12/26/2026 06:00:01.000-8  COMBATANT_INFO,Player-0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,254,[],(0),[]\r\n",
        "12/26/2026 06:00:01.000-8  COMBATANT_INFO,Player-1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,256,[],(0),[]\r\n",
        "12/26/2026 06:00:01.000-8  COMBATANT_INFO,Player-2,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,261,[],(0),[]\r\n",
        // Two mirror Frost Mages on enemy team (Player-3 slot 1, Player-4 slot 2)
        "12/26/2026 06:00:01.000-8  COMBATANT_INFO,Player-3,1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,64,[],(0),[]\r\n",
        "12/26/2026 06:00:01.000-8  COMBATANT_INFO,Player-4,1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,64,[],(0),[]\r\n",
        "12/26/2026 06:00:01.000-8  COMBATANT_INFO,Player-5,1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,256,[],(0),[]\r\n",
        // Kick 1: non-roster Creature/Pet destination -> must NOT panic or discard round!
        "12/26/2026 06:00:10.000-8  SPELL_CAST_SUCCESS,Player-0,\"Owner\",0x511,0,Creature-0-0-0-0-5925-00000001,\"Grounding Totem\",0xa28,0,147362,\"Counter Shot\",1\r\n",
        // Kick 2: late kick on mirror Mage #2 (Player-4, slot 2)
        "12/26/2026 06:00:30.000-8  SPELL_CAST_START,Player-4,\"EnemyMageB\",0x548,0,0000000000000000,nil,0x80000000,0,118,\"Polymorph\",64\r\n",
        "12/26/2026 06:00:31.500-8  SPELL_CAST_SUCCESS,Player-4,\"EnemyMageB\",0x548,0,Player-1,\"AllyPriest\",0x512,0,118,\"Polymorph\",64\r\n",
        "12/26/2026 06:00:31.650-8  SPELL_CAST_SUCCESS,Player-0,\"Owner\",0x511,0,Player-4,\"EnemyMageB\",0x548,0,147362,\"Counter Shot\",1\r\n",
        // Kick 3: late kick on mirror Mage #1 (Player-3, slot 1)
        "12/26/2026 06:00:50.000-8  SPELL_CAST_START,Player-3,\"EnemyMageA\",0x548,0,0000000000000000,nil,0x80000000,0,118,\"Polymorph\",64\r\n",
        "12/26/2026 06:00:51.500-8  SPELL_CAST_SUCCESS,Player-3,\"EnemyMageA\",0x548,0,Player-1,\"AllyPriest\",0x512,0,118,\"Polymorph\",64\r\n",
        "12/26/2026 06:00:51.620-8  SPELL_CAST_SUCCESS,Player-0,\"Owner\",0x511,0,Player-3,\"EnemyMageA\",0x548,0,147362,\"Counter Shot\",1\r\n",
        "12/26/2026 06:01:10.000-8  ARENA_MATCH_END,0,69,1850,1840\r\n",
    );
    fs::write(&log_path, log).unwrap();
    let rep = engine::import(&log_path, &db).unwrap();
    assert_eq!(
        rep.matches.len(),
        1,
        "B4: arena round with non-roster pet/NPC kick must survive intact; warnings={:?}",
        rep.warnings
    );
    assert!(rep.warnings.is_empty(), "warnings={:?}", rep.warnings);
    let r = &rep.matches[0].rounds[0];
    assert_eq!(r.kicks.len(), 3);
    assert_eq!(
        r.kicks[0].target_participant, None,
        "B4: non-roster Creature kick destination must yield target_participant == None"
    );
    let tp1 = r.kicks[1]
        .target_participant
        .as_ref()
        .expect("mirror Mage #2 must resolve target_participant");
    let tp2 = r.kicks[2]
        .target_participant
        .as_ref()
        .expect("mirror Mage #1 must resolve target_participant");
    assert_eq!(tp1.side, Side::Enemy);
    assert_eq!(tp2.side, Side::Enemy);
    assert_ne!(
        tp1.slot, tp2.slot,
        "mirror specs must disambiguate by distinct participant slots"
    );

    // RoundMistake.spell fallback for legacy v6-v9 slips lacking `spell_name`.
    let legacy_slip_round = Round {
        id: "r-legacy-slip".into(),
        slips: vec![Slip {
            rule: "ctl.walled".into(),
            at_ms: 15_000,
            impact: MistakeImpact::High,
            confidence: "High".into(),
            spell_id: 1833,
            spell_name: String::new(), // legacy row without spell_name
            target: Some(tp2.clone()),
            fact: "Cheap Shot did nothing.".into(),
            tip: "Wait for stun DR.".into(),
        }],
        ..Default::default()
    };
    let ms = round_mistakes(&legacy_slip_round, false);
    assert_eq!(ms.len(), 1);
    assert_eq!(ms[0].spell.as_deref(), Some("Cheap Shot"));
    assert_eq!(ms[0].target.as_ref(), Some(tp2));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn t01_real_log_honor_medallion_270556_and_verified_item_allowlist_vs_exclusions() {
    // Sanitized real-log fixture from WoWCombatLog-122626_063028.txt:
    // start=L81143 (1911 Rated Solo Shuffle), ci=L81144-L81149, event=L82669 (+25_567 ms).
    // Assign POV (0x511) to the L81148/L82669 Arcane Mage (spec 62, team 1) equipping
    // Honor/Aspirant Medallion 270556 (slot 12) + Aspirant Insignia 270558 (slot 13) per G1.
    let dir = temp_dir("real-270556");
    let log_path = dir.join("WoWCombatLog-270556.txt");
    let db = dir.join("coach.sqlite");
    let g_conq = gear_with_trinkets(270603, 270605);
    let g_honor = gear_with_trinkets(270556, 270558);
    let players = [
        ("Player-0", 0, 261, g_conq.as_str()),
        ("Player-1", 0, 1480, g_conq.as_str()),
        ("Player-2", 0, 270, g_conq.as_str()),
        ("Player-3", 1, 256, g_conq.as_str()),
        ("Player-4", 1, 62, g_honor.as_str()), // L81148 Arcane Mage wearing 270556 + 270558
        ("Player-5", 1, 263, g_conq.as_str()),
    ];
    let mut log = String::from(
        "12/26/2026 06:30:28.990-8  COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7,PROJECT_ID,1\r\n",
    );
    // Round 1: exact L82669 cast of 336126 by Arcane Mage POV.
    let r1_events = concat!(
        "12/26/2026 06:50:05.510-8  SPELL_AURA_REMOVED,Player-0,\"EnemyRogue\",0x548,0,Player-4,\"OwnerMage\",0x511,0,1833,\"Cheap Shot\",0x1,DEBUFF\r\n",
        "12/26/2026 06:50:05.510-8  SPELL_CAST_SUCCESS,Player-4,\"OwnerMage\",0x511,0,0000000000000000,nil,0x80000000,0,336126,\"Gladiator's Medallion\",0x1\r\n",
        "12/26/2026 06:50:30.000-8  UNIT_DIED,0,nil,0,0,Player-0,\"EnemyRogue\",0x548,0,0\r\n",
    );
    log.push_str(&shuffle_round_block(
        "12/26/2026 06:49:39.943-8",
        1911,
        &players,
        "Player-4",
        r1_events,
        None,
    ));
    // Round 2: same Arcane Mage does NOT cast 336126 (tests static 270556 allowlist without cast).
    log.push_str(&shuffle_round_block(
        "12/26/2026 06:51:10.000-8",
        1911,
        &players,
        "Player-4",
        "12/26/2026 06:51:40.000-8  UNIT_DIED,0,nil,0,0,Player-0,\"EnemyRogue\",0x548,0,0\r\n",
        Some("12/26/2026 06:51:41.000-8  ARENA_MATCH_END,1,31,0,0\r\n"),
    ));
    fs::write(&log_path, log).unwrap();
    let rep = engine::import(&log_path, &db).unwrap();
    assert_eq!(rep.matches.len(), 1);
    assert_eq!(rep.matches[0].rounds.len(), 2);
    let r1 = &rep.matches[0].rounds[0];
    assert_eq!(r1.own.id, 62);
    assert_eq!(
        r1.trinkets.len(),
        1,
        "real-log 336126 cast must be recorded"
    );
    assert!(
        r1.cooldowns.iter().any(|c| c.id == 336126 && c.uses == 1),
        "Honor Medallion 270556 cast must track 336126 cooldown"
    );
    let r2 = &rep.matches[0].rounds[1];
    assert!(
        r2.cooldowns.iter().any(|c| c.id == 336126 && c.uses == 0),
        "Honor Medallion 270556 must remain eligible even when uncast"
    );

    // Synthetic allowlist vs 10 verified exclusions (Badges 345228, Insignias 345229, Emblems 345231).
    let verified_medallions = [270605u32, 270556, 255616, 218422, 218716, 230641];
    let excluded_trinkets = [
        270602u32, 270559, 218421, 218713, 230638, // Badges (345228)
        270603, 270558, 230639, // Insignias (345229)
        230640, 255615, // Emblems (345231)
    ];
    for item_id in verified_medallions {
        let g = gear_with_trinkets(item_id, 270603);
        let log = format!(
            "12/26/2026 07:00:00.000-8  COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7,PROJECT_ID,1\r\n\
             12/26/2026 07:00:01.000-8  ARENA_MATCH_START,1505,42,2v2,1\r\n\
             12/26/2026 07:00:01.000-8  COMBATANT_INFO,Player-0,0,{}{},[],(0),{g}\r\n\
             12/26/2026 07:00:01.000-8  COMBATANT_INFO,Player-1,1,{}{},[],(0),[]\r\n\
             12/26/2026 07:00:05.000-8  SPELL_CAST_SUCCESS,Player-0,\"Owner\",0x511,0,Player-1,\"Enemy\",0x548,0,99,\"Opener\",1\r\n\
             12/26/2026 07:00:40.000-8  ARENA_MATCH_END,0,39,1800,1800\r\n",
            "0,".repeat(22),
            254,
            "0,".repeat(22),
            256
        );
        let p = dir.join(format!("WoWCombatLog-ok-{item_id}.txt"));
        let d = dir.join(format!("ok-{item_id}.sqlite"));
        fs::write(&p, log).unwrap();
        let r = engine::import(&p, &d).unwrap();
        assert!(
            r.matches[0].rounds[0]
                .cooldowns
                .iter()
                .any(|c| c.id == 336126),
            "verified Medallion item {item_id} must mark 336126 eligible"
        );
    }
    for item_id in excluded_trinkets {
        let g = gear_with_trinkets(item_id, 0);
        let log = format!(
            "12/26/2026 07:00:00.000-8  COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7,PROJECT_ID,1\r\n\
             12/26/2026 07:00:01.000-8  ARENA_MATCH_START,1505,42,2v2,1\r\n\
             12/26/2026 07:00:01.000-8  COMBATANT_INFO,Player-0,0,{}{},[],(0),{g}\r\n\
             12/26/2026 07:00:01.000-8  COMBATANT_INFO,Player-1,1,{}{},[],(0),[]\r\n\
             12/26/2026 07:00:05.000-8  SPELL_CAST_SUCCESS,Player-0,\"Owner\",0x511,0,Player-1,\"Enemy\",0x548,0,99,\"Opener\",1\r\n\
             12/26/2026 07:00:40.000-8  ARENA_MATCH_END,0,39,1800,1800\r\n",
            "0,".repeat(22),
            254,
            "0,".repeat(22),
            256
        );
        let p = dir.join(format!("WoWCombatLog-ex-{item_id}.txt"));
        let d = dir.join(format!("ex-{item_id}.sqlite"));
        fs::write(&p, log).unwrap();
        let r = engine::import(&p, &d).unwrap();
        assert!(
            r.matches[0].rounds[0]
                .cooldowns
                .iter()
                .all(|c| c.id != 336126),
            "excluded Badge/Insignia/Emblem {item_id} must NOT unlock uncast 336126"
        );
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn t01_forward_only_shuffle_medallion_propagation_boundaries_and_resumed_open_round_parity() {
    // Synthetic-only boundary tests for C1 / G2 forward-only 336126 Medallion propagation.
    let dir = temp_dir("medallion-prop");
    let unlisted_a = gear_with_trinkets(999101, 999102);
    let swapped_b = gear_with_trinkets(999101, 999103);
    let incomplete = gear_with_trinkets(999101, 0);
    fn players_for(owner_gear: &str) -> [(&'static str, u32, u32, &str); 6] {
        [
            ("Player-0", 0u32, 254u32, owner_gear),
            ("Player-1", 0, 261, "[]"),
            ("Player-2", 0, 256, "[]"),
            ("Player-3", 1, 64, "[]"),
            ("Player-4", 1, 267, "[]"),
            ("Player-5", 1, 270, "[]"),
        ]
    }

    // 1. Forward-only (R1 uncast -> false; R2 casts 336126 -> true; R3 uncast -> true)
    //    AND resumed open-round incremental import parity with full batch reimport!
    let header = "12/26/2026 08:00:00.000-8  COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7,PROJECT_ID,1\r\n";
    let p_a = players_for(&unlisted_a);
    let r1 = shuffle_round_block(
        "12/26/2026 08:00:01.000-8",
        1911,
        &p_a,
        "Player-0",
        "12/26/2026 08:00:21.000-8  UNIT_DIED,0,nil,0,0,Player-3,\"E1\",0x548,0,0\r\n",
        None,
    );
    let r2 = shuffle_round_block(
        "12/26/2026 08:00:40.000-8",
        1911,
        &p_a,
        "Player-0",
        concat!(
            "12/26/2026 08:00:50.000-8  SPELL_CAST_SUCCESS,Player-0,\"Owner\",0x511,0,0000000000000000,nil,0x80000000,0,336126,\"Gladiator's Medallion\",1\r\n",
            "12/26/2026 08:01:00.000-8  UNIT_DIED,0,nil,0,0,Player-3,\"E1\",0x548,0,0\r\n",
        ),
        None,
    );
    let r3_open = shuffle_round_block(
        "12/26/2026 08:01:20.000-8",
        1911,
        &p_a,
        "Player-0",
        "",
        None,
    );
    let r3_tail = "12/26/2026 08:01:40.000-8  UNIT_DIED,0,nil,0,0,Player-3,\"E1\",0x548,0,0\r\n12/26/2026 08:01:41.000-8  ARENA_MATCH_END,0,21,0,0\r\n";

    // Full batch import of R1 + R2 + complete R3.
    let full_log = dir.join("WoWCombatLog-full.txt");
    let full_db = dir.join("full.sqlite");
    fs::write(&full_log, format!("{header}{r1}{r2}{r3_open}{r3_tail}")).unwrap();
    let full_rep = engine::import(&full_log, &full_db).unwrap();
    assert_eq!(full_rep.matches.len(), 1);
    assert_eq!(full_rep.matches[0].rounds.len(), 3);
    let has_med = |r: &Round| r.cooldowns.iter().any(|c| c.id == 336126);
    assert!(
        !has_med(&full_rep.matches[0].rounds[0]),
        "forward-only: R1 before cast must NOT be retroactively proven"
    );
    assert!(has_med(&full_rep.matches[0].rounds[1]), "R2 cast 336126");
    assert!(
        has_med(&full_rep.matches[0].rounds[2]),
        "R3 must inherit same-match proof from R2"
    );

    // Incremental import pausing mid-R3 (open round) and then resuming on R3!
    let inc_log = dir.join("WoWCombatLog-inc.txt");
    let inc_db = dir.join("inc.sqlite");
    fs::write(&inc_log, format!("{header}{r1}{r2}{r3_open}")).unwrap();
    let mut cache = engine::HistoryCache::load(&inc_db).unwrap();
    let step1 = cache.import_file(&inc_db, &inc_log, 0, "").unwrap();
    // Append R3 completion and resume from open-round offset.
    fs::write(&inc_log, format!("{header}{r1}{r2}{r3_open}{r3_tail}")).unwrap();
    let _step2 = cache
        .import_file(&inc_db, &inc_log, step1.resume_offset, &step1.resume_build)
        .unwrap();
    let inc_rep = cache.build_report(1, &[]);
    assert_eq!(inc_rep.matches.len(), 1);
    assert_eq!(inc_rep.matches[0].rounds.len(), 3);
    assert_eq!(
        inc_rep.matches[0]
            .rounds
            .iter()
            .map(has_med)
            .collect::<Vec<_>>(),
        full_rep.matches[0]
            .rounds
            .iter()
            .map(has_med)
            .collect::<Vec<_>>(),
        "G2: resumed open-round incremental import must match full batch reimport identically"
    );

    // 2. Non-leakage boundaries: has_end resets repeated identical lobby, 299_999 vs 300_000 ms,
    //    6-round cap, uncertain 5-player membership, incomplete [0, x] loadout, and swapped trinket.
    let mut boundary_log = String::from(header);
    // Lobby A: R1 casts 336126, ends via ARENA_MATCH_END.
    boundary_log.push_str(&shuffle_round_block(
        "12/26/2026 09:00:00.000-8",
        1911,
        &p_a,
        "Player-0",
        concat!(
            "12/26/2026 09:00:05.000-8  SPELL_CAST_SUCCESS,Player-0,\"Owner\",0x511,0,0000000000000000,nil,0x80000000,0,336126,\"Gladiator's Medallion\",1\r\n",
            "12/26/2026 09:00:10.000-8  UNIT_DIED,0,nil,0,0,Player-3,\"E1\",0x548,0,0\r\n",
        ),
        Some("12/26/2026 09:00:11.000-8  ARENA_MATCH_END,0,11,0,0\r\n"),
    ));
    // Lobby B (identical roster, 20 s later, after Lobby A's has_end): must NOT inherit!
    boundary_log.push_str(&shuffle_round_block(
        "12/26/2026 09:00:30.000-8",
        1911,
        &p_a,
        "Player-0",
        "12/26/2026 09:00:40.000-8  UNIT_DIED,0,nil,0,0,Player-3,\"E1\",0x548,0,0\r\n",
        None,
    ));
    // Lobby C: R1 casts 336126 (ends at 09:10:10.000), R2 starts at +299_999 ms (09:15:09.999 -> JOINS!),
    // R3 swaps trinket -> NO inherit, R4 incomplete [0, x] -> NO inherit, R5 starts +300_000 ms later -> NO join!
    boundary_log.push_str(&shuffle_round_block(
        "12/26/2026 09:10:00.000-8",
        1911,
        &p_a,
        "Player-0",
        concat!(
            "12/26/2026 09:10:05.000-8  SPELL_CAST_SUCCESS,Player-0,\"Owner\",0x511,0,0000000000000000,nil,0x80000000,0,336126,\"Gladiator's Medallion\",1\r\n",
            "12/26/2026 09:10:10.000-8  UNIT_DIED,0,nil,0,0,Player-3,\"E1\",0x548,0,0\r\n",
        ),
        None,
    ));
    boundary_log.push_str(&shuffle_round_block(
        "12/26/2026 09:15:09.999-8", // exact 299_999 ms after 09:10:10.000 -> joins!
        1911,
        &p_a,
        "Player-0",
        "12/26/2026 09:15:19.999-8  UNIT_DIED,0,nil,0,0,Player-3,\"E1\",0x548,0,0\r\n",
        None,
    ));
    let p_swapped = players_for(&swapped_b);
    boundary_log.push_str(&shuffle_round_block(
        "12/26/2026 09:15:30.000-8",
        1911,
        &p_swapped,
        "Player-0",
        "12/26/2026 09:15:40.000-8  UNIT_DIED,0,nil,0,0,Player-3,\"E1\",0x548,0,0\r\n",
        None,
    ));
    let p_inc = players_for(&incomplete);
    boundary_log.push_str(&shuffle_round_block(
        "12/26/2026 09:15:50.000-8",
        1911,
        &p_inc,
        "Player-0",
        "12/26/2026 09:16:00.000-8  UNIT_DIED,0,nil,0,0,Player-3,\"E1\",0x548,0,0\r\n",
        None,
    ));
    // Exact 300_000 ms after 09:16:00.000 -> 09:21:00.000 -> MUST NOT join!
    boundary_log.push_str(&shuffle_round_block(
        "12/26/2026 09:21:00.000-8",
        1911,
        &p_a,
        "Player-0",
        "12/26/2026 09:21:10.000-8  UNIT_DIED,0,nil,0,0,Player-3,\"E1\",0x548,0,0\r\n",
        None,
    ));
    // Lobby D: 6-round cap (R1 casts, R2..R6 inherit, R7 must NOT inherit).
    for i in 0..7u32 {
        let min = 30 + i;
        let start = format!("12/26/2026 09:{min:02}:00.000-8");
        let extra = if i == 0 {
            format!(
                "12/26/2026 09:{min:02}:05.000-8  SPELL_CAST_SUCCESS,Player-0,\"Owner\",0x511,0,0000000000000000,nil,0x80000000,0,336126,\"Gladiator's Medallion\",1\r\n\
                 12/26/2026 09:{min:02}:10.000-8  UNIT_DIED,0,nil,0,0,Player-3,\"E1\",0x548,0,0\r\n"
            )
        } else {
            format!(
                "12/26/2026 09:{min:02}:10.000-8  UNIT_DIED,0,nil,0,0,Player-3,\"E1\",0x548,0,0\r\n"
            )
        };
        boundary_log.push_str(&shuffle_round_block(
            &start, 1911, &p_a, "Player-0", &extra, None,
        ));
    }
    // Lobby E: R1 casts, R2 has only 5 players (uncertain membership, roster == 0) -> no inherit!
    boundary_log.push_str(&shuffle_round_block(
        "12/26/2026 09:50:00.000-8",
        1911,
        &p_a,
        "Player-0",
        concat!(
            "12/26/2026 09:50:05.000-8  SPELL_CAST_SUCCESS,Player-0,\"Owner\",0x511,0,0000000000000000,nil,0x80000000,0,336126,\"Gladiator's Medallion\",1\r\n",
            "12/26/2026 09:50:10.000-8  UNIT_DIED,0,nil,0,0,Player-3,\"E1\",0x548,0,0\r\n",
        ),
        None,
    ));
    boundary_log.push_str(&shuffle_round_block(
        "12/26/2026 09:50:30.000-8",
        1911,
        &p_a[..5], // only 5 players -> roster == 0
        "Player-0",
        "12/26/2026 09:50:40.000-8  UNIT_DIED,0,nil,0,0,Player-3,\"E1\",0x548,0,0\r\n",
        None,
    ));

    let b_log = dir.join("WoWCombatLog-bounds.txt");
    let b_db = dir.join("bounds.sqlite");
    fs::write(&b_log, boundary_log).unwrap();
    let b_rep = engine::import(&b_log, &b_db).unwrap();
    let all_rounds: Vec<&Round> = b_rep.matches.iter().flat_map(|m| m.rounds.iter()).collect();
    // Order: [A1, B1, C1, C2(299_999), C3(swapped), C4(incomplete), C5(300_000), D1..D7, E1, E2(5p)]
    assert_eq!(all_rounds.len(), 16);
    assert!(has_med(all_rounds[0]), "A1 cast 336126");
    assert!(!has_med(all_rounds[1]), "B1 after has_end must NOT inherit");
    assert!(has_med(all_rounds[2]), "C1 cast 336126");
    assert!(has_med(all_rounds[3]), "C2 at +299_999 ms must inherit");
    assert!(
        !has_med(all_rounds[4]),
        "C3 swapped trinket must NOT inherit"
    );
    assert!(
        !has_med(all_rounds[5]),
        "C4 incomplete [0, x] must NOT inherit"
    );
    assert!(
        !has_med(all_rounds[6]),
        "C5 at +300_000 ms must NOT inherit"
    );
    for (offset, round) in all_rounds[7..13].iter().enumerate() {
        assert!(has_med(round), "D{} (1..=6) must have proof", offset + 1);
    }
    assert!(
        !has_med(all_rounds[13]),
        "D7 past 6-round cap must NOT inherit"
    );
    assert!(has_med(all_rounds[14]), "E1 cast 336126");
    assert!(
        !has_med(all_rounds[15]),
        "E2 with 5 players (uncertain membership) must NOT inherit"
    );

    // F4 targeted Medallion guard regressions:
    // 1. Complete-pair guard: BOTH R1 and R2 wear the EXACT SAME incomplete pair [0, 999001]
    //    (slot 12 empty, slot 13 unlisted), so pair equality passes and ONLY completeness rejects!
    let mut f4_log = String::from(
        "12/26/2026 10:00:00.000-8  COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7,PROJECT_ID,1\r\n",
    );
    let incomplete_first_empty = gear_with_trinkets(0, 999001);
    let p_incomplete = players_for(&incomplete_first_empty);
    f4_log.push_str(&shuffle_round_block(
        "12/26/2026 10:00:00.000-8",
        1911,
        &p_incomplete,
        "Player-0",
        concat!(
            "12/26/2026 10:00:05.000-8  SPELL_CAST_SUCCESS,Player-0,\"Owner\",0x511,0,0000000000000000,nil,0x80000000,0,336126,\"Gladiator's Medallion\",1\r\n",
            "12/26/2026 10:00:10.000-8  UNIT_DIED,0,nil,0,0,Player-3,\"E1\",0x548,0,0\r\n",
        ),
        None,
    ));
    f4_log.push_str(&shuffle_round_block(
        "12/26/2026 10:00:40.000-8",
        1911,
        &p_incomplete,
        "Player-0",
        "12/26/2026 10:00:50.000-8  UNIT_DIED,0,nil,0,0,Player-3,\"E1\",0x548,0,0\r\n",
        Some("12/26/2026 10:00:52.000-8  ARENA_MATCH_END,0,52,1900,1900\r\n"),
    ));

    // 2. Spell ID 336126 guard: R1 casts Badge (345228), NOT 336126, with complete pair -> R2 must NOT inherit!
    f4_log.push_str(&shuffle_round_block(
        "12/26/2026 10:10:00.000-8",
        1911,
        &p_a,
        "Player-0",
        concat!(
            "12/26/2026 10:10:05.000-8  SPELL_CAST_SUCCESS,Player-0,\"Owner\",0x511,0,0000000000000000,nil,0x80000000,0,345228,\"Gladiator's Badge\",1\r\n",
            "12/26/2026 10:10:10.000-8  UNIT_DIED,0,nil,0,0,Player-3,\"E1\",0x548,0,0\r\n",
        ),
        None,
    ));
    f4_log.push_str(&shuffle_round_block(
        "12/26/2026 10:10:40.000-8",
        1911,
        &p_a,
        "Player-0",
        "12/26/2026 10:10:50.000-8  UNIT_DIED,0,nil,0,0,Player-3,\"E1\",0x548,0,0\r\n",
        Some("12/26/2026 10:10:52.000-8  ARENA_MATCH_END,0,52,1900,1900\r\n"),
    ));

    // 3. Map ID guard: R1 on map 1911 casts 336126, R2 on DIFFERENT map 1505 (same roster/pair/<300s/!has_end) -> R2 must NOT inherit!
    f4_log.push_str(&shuffle_round_block(
        "12/26/2026 10:20:00.000-8",
        1911,
        &p_a,
        "Player-0",
        concat!(
            "12/26/2026 10:20:05.000-8  SPELL_CAST_SUCCESS,Player-0,\"Owner\",0x511,0,0000000000000000,nil,0x80000000,0,336126,\"Gladiator's Medallion\",1\r\n",
            "12/26/2026 10:20:10.000-8  UNIT_DIED,0,nil,0,0,Player-3,\"E1\",0x548,0,0\r\n",
        ),
        None,
    ));
    f4_log.push_str(&shuffle_round_block(
        "12/26/2026 10:20:40.000-8",
        1505, // different map_id!
        &p_a,
        "Player-0",
        "12/26/2026 10:20:50.000-8  UNIT_DIED,0,nil,0,0,Player-3,\"E1\",0x548,0,0\r\n",
        Some("12/26/2026 10:20:52.000-8  ARENA_MATCH_END,0,52,1900,1900\r\n"),
    ));

    let f4_path = dir.join("WoWCombatLog-f4-med.txt");
    let f4_db = dir.join("f4-med.sqlite");
    fs::write(&f4_path, f4_log).unwrap();
    let f4_rep = engine::import(&f4_path, &f4_db).unwrap();
    let f4_rounds: Vec<&Round> = f4_rep
        .matches
        .iter()
        .flat_map(|m| m.rounds.iter())
        .collect();
    assert_eq!(f4_rounds.len(), 6);
    assert!(has_med(f4_rounds[0]), "F4 complete-pair R1 cast 336126");
    assert!(
        !has_med(f4_rounds[1]),
        "F4 complete-pair guard must block identical incomplete [0, 999001] pair in R2"
    );
    assert!(
        !has_med(f4_rounds[2]),
        "F4 Badge 345228 cast is not Medallion"
    );
    assert!(
        !has_med(f4_rounds[3]),
        "F4 spell ID 336126 guard must not propagate Badge 345228 to R2"
    );
    assert!(
        has_med(f4_rounds[4]),
        "F4 map-guard R1 cast 336126 on map 1911"
    );
    assert!(
        !has_med(f4_rounds[5]),
        "F4 map_id guard must block propagation onto different map 1505"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn rework5_f1_legacy_v9_precog_penance_and_channel_reasons_normalized() {
    let dir = temp_dir("rework5-f1");
    let db = dir.join("coach.sqlite");

    // Exact Audit F1 legacy v9 row:
    // - Kick 0: Penance at 10,000 -> Kick at 10,682 -> Precognition at 10,683 -> bolt at 10,900
    //   stored with KickOutcome::Penance, channel-naming reason, and old Penance Finding.tip.
    // - Kick 1: Legacy Penance without Precognition (channel-naming reason + Finding).
    // - Kick 2: Legacy Void Torrent without Precognition (channel-naming reason + Finding).
    // - Kick 3: Positive control — confirmed Interrupted Penance.
    // - Kick 4: Positive control — Late Polymorph 120ms.
    let mut round = Round {
        id: "rework5-f1-v9-round".into(),
        date: "12/28/2026 10:00:00.000-8".into(),
        bracket: "3v3".into(),
        map: "Nagrand Arena".into(),
        map_id: 1505,
        duration_ms: 65_000,
        active_ms: 60_000,
        complete: true,
        has_end: true,
        result: engine::Outcome::Loss,
        reason: "Arena match end.".into(),
        own: Spec {
            id: 261,
            class: "Rogue".into(),
            name: "Subtlety".into(),
        },
        enemies: vec![
            Spec {
                id: 256,
                class: "Priest".into(),
                name: "Discipline".into(),
            },
            Spec {
                id: 258,
                class: "Priest".into(),
                name: "Shadow".into(),
            },
            Spec {
                id: 64,
                class: "Mage".into(),
                name: "Frost".into(),
            },
        ],
        rules: (9, 5),
        kicks: vec![
            Kick {
                at_ms: 10_682,
                spell: "Kick".into(),
                target: Spec {
                    id: 256,
                    class: "Priest".into(),
                    name: "Discipline".into(),
                },
                target_participant: Some(Participant {
                    side: Side::Enemy,
                    slot: 0,
                    spec: Spec {
                        id: 256,
                        class: "Priest".into(),
                        name: "Discipline".into(),
                    },
                }),
                landed: false,
                reason: "No interrupt logged after Penance began. The target gained Precognition."
                    .into(),
                precognition: true,
                outcome: Some(KickOutcome::Penance),
            },
            Kick {
                at_ms: 25_000,
                spell: "Kick".into(),
                target: Spec {
                    id: 256,
                    class: "Priest".into(),
                    name: "Discipline".into(),
                },
                target_participant: None,
                landed: false,
                reason: "No interrupt logged after Penance began.".into(),
                precognition: false,
                outcome: Some(KickOutcome::Penance),
            },
            Kick {
                at_ms: 35_000,
                spell: "Kick".into(),
                target: Spec {
                    id: 258,
                    class: "Priest".into(),
                    name: "Shadow".into(),
                },
                target_participant: None,
                landed: false,
                reason: "No interrupt logged after Void Torrent began.".into(),
                precognition: false,
                outcome: Some(KickOutcome::ChannelNoInterrupt {
                    spell: "Void Torrent".into(),
                }),
            },
            Kick {
                at_ms: 40_000,
                spell: "Kick".into(),
                target: Spec {
                    id: 256,
                    class: "Priest".into(),
                    name: "Discipline".into(),
                },
                target_participant: None,
                landed: true,
                reason: "Interrupted Penance.".into(),
                precognition: false,
                outcome: Some(KickOutcome::Interrupted {
                    spell: "Penance".into(),
                }),
            },
            Kick {
                at_ms: 50_000,
                spell: "Kick".into(),
                target: Spec {
                    id: 64,
                    class: "Mage".into(),
                    name: "Frost".into(),
                },
                target_participant: None,
                landed: false,
                reason: "The kick was late by 120 ms after Polymorph completed.".into(),
                precognition: false,
                outcome: Some(KickOutcome::Late {
                    spell: "Polymorph".into(),
                    late_ms: 120,
                }),
            },
        ],
        ..Default::default()
    };
    let legacy_findings = vec![
        Finding {
            round: 1,
            at_ms: 10_682,
            fact: "You used Kick on Discipline Priest. No interrupt logged after Penance began. The target gained Precognition.".into(),
            confidence: "Medium".into(),
            tip: "Penance channel was not interrupted -> kick earlier or hold Kick if you cannot stop it.".into(),
            kind: Some(FindingKind::KickMiss { spell: "Kick".into() }),
        },
        Finding {
            round: 1,
            at_ms: 25_000,
            fact: "You used Kick on Discipline Priest. No interrupt logged after Penance began.".into(),
            confidence: "Medium".into(),
            tip: "Penance channel was not interrupted -> kick earlier or hold Kick if you cannot stop it.".into(),
            kind: Some(FindingKind::KickMiss { spell: "Kick".into() }),
        },
        Finding {
            round: 1,
            at_ms: 35_000,
            fact: "You used Kick on Shadow Priest. No interrupt logged after Void Torrent began.".into(),
            confidence: "Medium".into(),
            tip: "Void Torrent channel was not interrupted -> kick earlier or hold Kick if you cannot stop it.".into(),
            kind: Some(FindingKind::KickMiss { spell: "Kick".into() }),
        },
        Finding {
            round: 1,
            at_ms: 50_000,
            fact: "You used Kick on Frost Mage. The kick was late by 120 ms after Polymorph completed.".into(),
            confidence: "Medium".into(),
            tip: "Cast finished 120 ms before Kick hit Polymorph -> track the cast bar earlier or hold Kick once the cast finishes.".into(),
            kind: Some(FindingKind::KickMiss { spell: "Kick".into() }),
        },
    ];
    round.findings = legacy_findings.clone();
    round.all_findings = legacy_findings;

    // 1. Direct un-normalized in-memory projection check (without SQLite load).
    assert_eq!(
        round.kicks[0].display_reason(),
        "No interrupt logged. The target gained Precognition."
    );
    assert_eq!(round.kicks[1].display_reason(), "No interrupt logged.");
    assert_eq!(round.kicks[2].display_reason(), "No interrupt logged.");
    assert_eq!(round.kicks[3].display_reason(), "Interrupted Penance.");
    let direct_ms = round_mistakes(&round, false);
    assert_eq!(
        direct_ms.len(),
        2,
        "Only Precognition + Late Polymorph should project: {direct_ms:?}"
    );
    let direct_precog = direct_ms.iter().find(|m| m.at_ms == 10_682).unwrap();
    assert!(direct_precog.tip.contains("Precognition"));
    assert!(!direct_precog.tip.contains("Penance"));
    assert!(!direct_precog.tip.contains("channel was not interrupted"));
    assert!(!direct_precog.tip.contains("kick earlier"));

    // 2. Serialized SQLite v9 fallback row load check.
    let stored_json = serde_json::json!({
        "start": 1766944800000_i64,
        "roster": 0_u64,
        "round": round,
    })
    .to_string();
    let conn = Connection::open(&db).unwrap();
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS rounds(id TEXT,version INTEGER,quality INTEGER,data TEXT,PRIMARY KEY(id,version))",
    )
    .unwrap();
    conn.execute(
        "INSERT INTO rounds VALUES(?1,?2,?3,?4)",
        params!["rework5-f1-v9-round", 9_i32, 1_000_i64, stored_json],
    )
    .unwrap();
    drop(conn);

    let report = engine::load(&db).unwrap();
    let loaded_m = &report.matches[0];
    let loaded_r = &loaded_m.rounds[0];

    // Normalized kicks on loaded Round (covers Events row + hover tooltip + CLI JSON).
    assert_eq!(
        loaded_r.kicks[0].resolved_outcome(),
        KickOutcome::NoInterrupt
    );
    assert!(loaded_r.kicks[0].precognition);
    assert_eq!(
        loaded_r.kicks[0].reason,
        "No interrupt logged. The target gained Precognition."
    );
    assert_eq!(loaded_r.kicks[1].resolved_outcome(), KickOutcome::Unknown);
    assert_eq!(loaded_r.kicks[1].reason, "No interrupt logged.");
    assert_eq!(loaded_r.kicks[2].resolved_outcome(), KickOutcome::Unknown);
    assert_eq!(loaded_r.kicks[2].reason, "No interrupt logged.");
    assert!(loaded_r.kicks[3].landed);
    assert_eq!(loaded_r.kicks[3].reason, "Interrupted Penance.");
    assert_eq!(
        loaded_r.kicks[4].resolved_outcome(),
        KickOutcome::Late {
            spell: "Polymorph".into(),
            late_ms: 120
        }
    );

    // Loaded findings + match findings + round_mistakes all agree with zero legacy Penance tip leak.
    for f in loaded_r
        .findings
        .iter()
        .chain(&loaded_r.all_findings)
        .chain(&loaded_m.findings)
    {
        assert!(!f.tip.contains("Penance"), "Finding tip leaked: {}", f.tip);
        assert!(
            !f.tip.contains("Void Torrent"),
            "Finding tip leaked: {}",
            f.tip
        );
        assert!(
            !f.fact.contains("after Penance began") && !f.fact.contains("after Void Torrent began"),
            "Finding fact leaked: {}",
            f.fact
        );
    }
    assert_eq!(loaded_r.all_findings.len(), 2);
    let loaded_ms = round_mistakes(loaded_r, false);
    assert_eq!(loaded_ms.len(), 2);
    let loaded_precog = loaded_ms.iter().find(|m| m.at_ms == 10_682).unwrap();
    assert_eq!(loaded_precog.impact, MistakeImpact::High);
    assert!(loaded_precog.tip.contains("Precognition"));
    assert!(!loaded_precog.tip.contains("Penance"));
    assert!(!loaded_precog.tip.contains("channel was not interrupted"));
    assert!(!loaded_precog.tip.contains("kick earlier"));
    assert!(
        loaded_ms
            .iter()
            .any(|m| m.at_ms == 50_000 && m.text.contains("Polymorph")),
        "Supported Late Polymorph kick must remain: {loaded_ms:?}"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn rework5_f2_legacy_v9_partial_aoe_slips_suppressed_structurally_and_by_indicator() {
    let dir = temp_dir("rework5-f2");
    let logs = dir.join("Logs");
    fs::create_dir_all(&logs).unwrap();
    let db = dir.join("coach.sqlite");

    // Part A: Exact Audit F2 R3 combat log on disk (Leg Sweep cast 10,000, immune 10,001,
    // stun on third enemy 10,399, immune 10,402). Import first to obtain valid replay offsets,
    // then rewrite as a legacy v9 row containing BOTH:
    //  1. Retired partial-AoE Opportunity/Low slip with cached partial-block text
    //  2. Renamed/generic High/High slip (proves structural replay suppression does NOT rely on labels!)
    let r3_log = concat!(
        "12/28/2026 07:00:00.000-8  COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7,PROJECT_ID,1\r\n",
        "12/28/2026 07:00:00.000-8  ARENA_MATCH_START,2167,40,3v3,1\r\n",
        "12/28/2026 07:00:00.000-8  COMBATANT_INFO,Player-0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,269,(),(),(),(),(),(),(),(),(),(),(),(),()\r\n",
        "12/28/2026 07:00:00.000-8  COMBATANT_INFO,Player-1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,64,(),(),(),(),(),(),(),(),(),(),(),(),()\r\n",
        "12/28/2026 07:00:00.000-8  COMBATANT_INFO,Player-2,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,256,(),(),(),(),(),(),(),(),(),(),(),(),()\r\n",
        "12/28/2026 07:00:00.000-8  COMBATANT_INFO,Player-3,1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,70,(),(),(),(),(),(),(),(),(),(),(),(),()\r\n",
        "12/28/2026 07:00:00.000-8  COMBATANT_INFO,Player-4,1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,64,(),(),(),(),(),(),(),(),(),(),(),(),()\r\n",
        "12/28/2026 07:00:00.000-8  COMBATANT_INFO,Player-5,1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,256,(),(),(),(),(),(),(),(),(),(),(),(),()\r\n",
        "12/28/2026 07:00:05.000-8  SPELL_CAST_SUCCESS,Player-0,\"Monk\",0x511,0,Player-5,\"Priest\",0x548,0,100780,\"Tiger Palm\",1\r\n",
        "12/28/2026 07:00:08.000-8  SPELL_AURA_APPLIED,Player-3,\"Pal\",0x548,0,Player-3,\"Pal\",0x548,0,642,\"Divine Shield\",2,BUFF\r\n",
        "12/28/2026 07:00:08.000-8  SPELL_AURA_APPLIED,Player-4,\"Mage\",0x548,0,Player-4,\"Mage\",0x548,0,45438,\"Ice Block\",16,BUFF\r\n",
        "12/28/2026 07:00:10.000-8  SPELL_CAST_SUCCESS,Player-0,\"Monk\",0x511,0,0000000000000000,nil,0x80000000,0,119381,\"Leg Sweep\",1\r\n",
        "12/28/2026 07:00:10.001-8  SPELL_MISSED,Player-0,\"Monk\",0x511,0,Player-3,\"Pal\",0x548,0,119381,\"Leg Sweep\",1,IMMUNE,nil,ST\r\n",
        "12/28/2026 07:00:10.399-8  SPELL_AURA_APPLIED,Player-0,\"Monk\",0x511,0,Player-5,\"Priest\",0x548,0,119381,\"Leg Sweep\",1,DEBUFF\r\n",
        "12/28/2026 07:00:10.402-8  SPELL_MISSED,Player-0,\"Monk\",0x511,0,Player-4,\"Mage\",0x548,0,119381,\"Leg Sweep\",1,IMMUNE,nil,ST\r\n",
        "12/28/2026 07:00:13.399-8  SPELL_AURA_REMOVED,Player-0,\"Monk\",0x511,0,Player-5,\"Priest\",0x548,0,119381,\"Leg Sweep\",1,DEBUFF\r\n",
        "12/28/2026 07:00:45.000-8  ARENA_MATCH_END,0,45,1900,1900\r\n",
    );
    fs::write(logs.join("WoWCombatLog-rework5-f2.txt"), r3_log).unwrap();
    let _ = engine::import(&logs, &db).unwrap();

    // Rewrite stored row as legacy v9 containing both cached partial-block and renamed High/High slips.
    let conn = Connection::open(&db).unwrap();
    let (id, qual, raw_data): (String, i64, String) = conn
        .query_row("SELECT id, quality, data FROM rounds LIMIT 1", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .unwrap();
    let mut stored_val: serde_json::Value = serde_json::from_str(&raw_data).unwrap();
    let slip_cached = Slip {
        rule: "ctl.blocked".into(),
        at_ms: 10_001,
        impact: MistakeImpact::Opportunity,
        confidence: "Low".into(),
        spell_id: 119381,
        spell_name: "Leg Sweep".into(),
        target: Some(Participant {
            side: Side::Enemy,
            slot: 0,
            spec: Spec {
                id: 70,
                class: "Paladin".into(),
                name: "Retribution".into(),
            },
        }),
        fact: "Leg Sweep landed on another target while Divine Shield blocked Retribution Paladin (Divine Shield was active for 2.0 s).".into(),
        tip: "Leg Sweep landed on another target while Divine Shield blocked Retribution Paladin (low confidence) -> track Divine Shield if you specifically need Retribution Paladin controlled.".into(),
    };
    let slip_renamed_high = Slip {
        rule: "ctl.blocked".into(),
        at_ms: 10_402,
        impact: MistakeImpact::High,
        confidence: "High".into(),
        spell_id: 119381,
        spell_name: "Leg Sweep".into(),
        target: Some(Participant {
            side: Side::Enemy,
            slot: 1,
            spec: Spec {
                id: 64,
                class: "Mage".into(),
                name: "Frost".into(),
            },
        }),
        fact: "Leg Sweep hit Ice Block on Frost Mage (Ice Block was active for 2.4 s).".into(),
        tip: "Ice Block was active on Frost Mage -> hold Leg Sweep until Ice Block ends or swap targets.".into(),
    };
    let f1 = Finding {
        round: 1,
        at_ms: slip_cached.at_ms,
        fact: slip_cached.fact.clone(),
        confidence: slip_cached.confidence.clone(),
        tip: slip_cached.tip.clone(),
        kind: Some(FindingKind::Slip {
            rule: "ctl.blocked".into(),
        }),
    };
    let f2 = Finding {
        round: 1,
        at_ms: slip_renamed_high.at_ms,
        fact: slip_renamed_high.fact.clone(),
        confidence: slip_renamed_high.confidence.clone(),
        tip: slip_renamed_high.tip.clone(),
        kind: Some(FindingKind::Slip {
            rule: "ctl.blocked".into(),
        }),
    };
    let round_obj = stored_val
        .get_mut("round")
        .unwrap()
        .as_object_mut()
        .unwrap();
    round_obj.insert("rules".into(), serde_json::json!([9, 5]));
    round_obj.insert(
        "slips".into(),
        serde_json::to_value(vec![&slip_cached, &slip_renamed_high]).unwrap(),
    );
    round_obj.insert(
        "findings".into(),
        serde_json::to_value(vec![&f1, &f2]).unwrap(),
    );
    round_obj.insert(
        "all_findings".into(),
        serde_json::to_value(vec![&f1, &f2]).unwrap(),
    );

    // Direct in-memory projection check (un-normalized Round struct).
    let raw_round: Round = serde_json::from_value(stored_val["round"].clone()).unwrap();
    assert!(
        round_mistakes(&raw_round, false).is_empty(),
        "Direct round_mistakes must suppress both retired partial-AoE slips structurally"
    );

    // SQLite v9 load check.
    conn.execute("DELETE FROM rounds", []).unwrap();
    conn.execute(
        "INSERT INTO rounds VALUES(?1,?2,?3,?4)",
        params![id, 9_i32, qual, stored_val.to_string()],
    )
    .unwrap();
    drop(conn);

    let rep = engine::load(&db).unwrap();
    let loaded_m = &rep.matches[0];
    let loaded_r = &loaded_m.rounds[0];
    assert!(loaded_r.slips.is_empty(), "Loaded v9 slips must be empty");
    assert!(loaded_r.findings.is_empty());
    assert!(loaded_r.all_findings.is_empty());
    assert!(loaded_m.findings.is_empty());
    assert!(round_mistakes(loaded_r, false).is_empty());
    assert!(
        engine::replay::RoundSnapshot::open(loaded_r).is_ok(),
        "Raw replay snapshot / Arena State must remain intact"
    );

    // Part B: Without replay file on disk (missing log), verify fail-closed allowlist:
    // - ALL cached PB-AoE slips (partial, immunity, AND zero-contact) are suppressed!
    // - Verified targeted CC immunity (Paralysis into Divine Shield) is preserved!
    let mut no_replay_round = raw_round.clone();
    no_replay_round.replay.file = PathBuf::from("deleted-missing.txt");
    no_replay_round.cooldowns.clear();
    let slip_generic_low_aoe = Slip {
        rule: "ctl.blocked".into(),
        at_ms: 12_000,
        impact: MistakeImpact::Opportunity,
        confidence: "Low".into(),
        spell_id: 119381,
        spell_name: "Leg Sweep".into(),
        target: slip_cached.target.clone(),
        fact: "Leg Sweep missed on Retribution Paladin.".into(),
        tip: "Track Divine Shield.".into(),
    };
    let slip_reactive_full_aoe = Slip {
        rule: "ctl.blocked".into(),
        at_ms: 20_000,
        impact: MistakeImpact::Opportunity,
        confidence: "Low".into(),
        spell_id: 119381,
        spell_name: "Leg Sweep".into(),
        target: slip_cached.target.clone(),
        fact: "Leg Sweep on Retribution Paladin was countered by Divine Shield.".into(),
        tip: "Retribution Paladin countered Leg Sweep with Divine Shield (low confidence) -> bait Divine Shield first or track its cooldown.".into(),
    };
    let slip_targeted_cc = Slip {
        rule: "ctl.blocked".into(),
        at_ms: 25_000,
        impact: MistakeImpact::High,
        confidence: "High".into(),
        spell_id: 115078,
        spell_name: "Paralysis".into(),
        target: slip_cached.target.clone(),
        fact: "Paralysis hit Divine Shield on Retribution Paladin (Divine Shield was active for 2.0 s).".into(),
        tip: "Divine Shield was active on Retribution Paladin -> hold Paralysis until Divine Shield ends or swap targets.".into(),
    };
    let slip_zero_contact_aoe = Slip {
        rule: "ctl.blocked".into(),
        at_ms: 30_000,
        impact: MistakeImpact::Opportunity,
        confidence: "Medium".into(),
        spell_id: 119381,
        spell_name: "Leg Sweep".into(),
        target: None,
        fact: "Leg Sweep landed on no enemies.".into(),
        tip: "Leg Sweep landed on no enemies -> verify enemy distance and spacing before committing Leg Sweep.".into(),
    };
    no_replay_round.slips = vec![
        slip_cached,
        slip_generic_low_aoe,
        slip_reactive_full_aoe,
        slip_targeted_cc,
        slip_zero_contact_aoe,
    ];
    let kept_times: Vec<u32> = round_mistakes(&no_replay_round, false)
        .into_iter()
        .map(|m| m.at_ms)
        .collect();
    assert_eq!(
        kept_times,
        vec![25_000],
        "Fail-closed ctl.blocked allowlist: all PB-AoE immunity/partial/zero-contact suppressed; verified targeted CC immunity preserved"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn rework7_pb_aoe_immunity_deferred_saved_mismatches_and_surviving_positives() {
    let dir = temp_dir("rework7-pb-aoe-deferred");

    // Genuine PB-AoE immunity log: Leg Sweep cast at 10,000 ms, IMMUNE against Divine Shield
    // Retribution Paladin at 10,249 ms (0 other enemies hit).
    let genuine_pb_aoe_log = concat!(
        "12/28/2026 07:00:00.000-8  COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7,PROJECT_ID,1\r\n",
        "12/28/2026 07:00:00.000-8  ARENA_MATCH_START,2167,40,3v3,1\r\n",
        "12/28/2026 07:00:00.000-8  COMBATANT_INFO,Player-0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,269,(),(),(),(),(),(),(),(),(),(),(),(),()\r\n",
        "12/28/2026 07:00:00.000-8  COMBATANT_INFO,Player-1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,64,(),(),(),(),(),(),(),(),(),(),(),(),()\r\n",
        "12/28/2026 07:00:00.000-8  COMBATANT_INFO,Player-2,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,256,(),(),(),(),(),(),(),(),(),(),(),(),()\r\n",
        "12/28/2026 07:00:00.000-8  COMBATANT_INFO,Player-3,1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,70,(),(),(),(),(),(),(),(),(),(),(),(),()\r\n",
        "12/28/2026 07:00:00.000-8  COMBATANT_INFO,Player-4,1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,64,(),(),(),(),(),(),(),(),(),(),(),(),()\r\n",
        "12/28/2026 07:00:00.000-8  COMBATANT_INFO,Player-5,1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,256,(),(),(),(),(),(),(),(),(),(),(),(),()\r\n",
        "12/28/2026 07:00:05.000-8  SPELL_CAST_SUCCESS,Player-0,\"Monk\",0x511,0,Player-5,\"Priest\",0x548,0,100780,\"Tiger Palm\",1\r\n",
        "12/28/2026 07:00:08.000-8  SPELL_AURA_APPLIED,Player-3,\"Pal\",0x548,0,Player-3,\"Pal\",0x548,0,642,\"Divine Shield\",2,BUFF\r\n",
        "12/28/2026 07:00:10.000-8  SPELL_CAST_SUCCESS,Player-0,\"Monk\",0x511,0,0000000000000000,nil,0x80000000,0,119381,\"Leg Sweep\",1\r\n",
        "12/28/2026 07:00:10.249-8  SPELL_MISSED,Player-0,\"Monk\",0x511,0,Player-3,\"Pal\",0x548,0,119381,\"Leg Sweep\",1,IMMUNE,nil,ST\r\n",
        "12/28/2026 07:00:16.000-8  SPELL_AURA_REMOVED,Player-3,\"Pal\",0x548,0,Player-3,\"Pal\",0x548,0,642,\"Divine Shield\",2,BUFF\r\n",
        "12/28/2026 07:00:45.000-8  ARENA_MATCH_END,0,45,1900,1900\r\n",
    );

    // Cached High/High Divine Shield Paladin slip as previously persisted by older builds.
    let cached_pb_slip = Slip {
        rule: "ctl.blocked".into(),
        at_ms: 10_249,
        impact: MistakeImpact::High,
        confidence: "High".into(),
        spell_id: 119381,
        spell_name: "Leg Sweep".into(),
        target: Some(Participant {
            side: Side::Enemy,
            slot: 0,
            spec: Spec {
                id: 70,
                class: "Paladin".into(),
                name: "Retribution".into(),
            },
        }),
        fact: "Leg Sweep hit Divine Shield on Retribution Paladin (Divine Shield was active for 2.2 s).".into(),
        tip: "Divine Shield was active on Retribution Paladin -> hold Leg Sweep until Divine Shield ends or swap targets.".into(),
    };
    let cached_pb_finding = Finding {
        round: 1,
        at_ms: cached_pb_slip.at_ms,
        fact: cached_pb_slip.fact.clone(),
        confidence: "High".into(),
        tip: cached_pb_slip.tip.clone(),
        kind: Some(FindingKind::Slip {
            rule: "ctl.blocked".into(),
        }),
    };

    // Helper: import `log_text` to get real replay offsets, then inject the historical cached
    // Divine Shield Paladin slip + finding into `coach.sqlite` at `version` (9 or 10).
    let seed_cached_pb_row =
        |tag: &str, version: i32, log_text: &str, missing_replay: bool| -> PathBuf {
            let sub = dir.join(tag);
            let logs = sub.join("Logs");
            fs::create_dir_all(&logs).unwrap();
            let log_path = logs.join("WoWCombatLog.txt");
            fs::write(&log_path, log_text).unwrap();
            let db = sub.join("coach.sqlite");
            let fresh = engine::import(&logs, &db).unwrap();
            // Fresh import itself must emit 0 ctl.blocked cards for any PB-AoE immunity variant!
            assert!(
                fresh.matches[0].rounds[0].slips.is_empty() && fresh.matches[0].findings.is_empty(),
                "Fresh import of {tag} must emit 0 ctl.blocked cards"
            );

            let conn = Connection::open(&db).unwrap();
            let (id, qual, raw): (String, i64, String) = conn
                .query_row("SELECT id, quality, data FROM rounds LIMIT 1", [], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })
                .unwrap();
            let mut stored: serde_json::Value = serde_json::from_str(&raw).unwrap();
            let round_obj = stored.get_mut("round").unwrap().as_object_mut().unwrap();
            round_obj.insert("rules".into(), serde_json::json!([version, 5]));
            round_obj.insert(
                "slips".into(),
                serde_json::to_value(vec![&cached_pb_slip]).unwrap(),
            );
            round_obj.insert(
                "findings".into(),
                serde_json::to_value(vec![&cached_pb_finding]).unwrap(),
            );
            round_obj.insert(
                "all_findings".into(),
                serde_json::to_value(vec![&cached_pb_finding]).unwrap(),
            );
            if missing_replay {
                round_obj["replay"]["file"] =
                    serde_json::json!(sub.join("deleted-missing.txt").to_string_lossy());
            }
            conn.execute("DELETE FROM rounds", []).unwrap();
            conn.execute(
                "INSERT INTO rounds VALUES(?1,?2,?3,?4)",
                params![id, version, qual, stored.to_string()],
            )
            .unwrap();
            db
        };

    let assert_zero_cards_everywhere = |db: &PathBuf, expect_scored_rounds: usize, label: &str| {
        let rep = engine::load(db).unwrap();
        let m = &rep.matches[0];
        let r = &m.rounds[0];
        assert!(r.slips.is_empty(), "{label}: r.slips must be empty");
        assert!(r.findings.is_empty(), "{label}: r.findings must be empty");
        assert!(
            r.all_findings.is_empty(),
            "{label}: r.all_findings must be empty"
        );
        assert!(m.findings.is_empty(), "{label}: m.findings must be empty");
        assert!(
            round_mistakes(r, false).is_empty(),
            "{label}: Review mistakes must be empty"
        );
        let ins = engine::insights(&rep.matches, None, None, engine::TimeWindow::All, 0);
        assert_eq!(ins.trend.scored_rounds, expect_scored_rounds, "{label}");
        assert_eq!(ins.trend.total_mistakes, 0, "{label}");
        assert!(ins.habits.rows.is_empty(), "{label}");
        rep
    };

    // 1. Audit mismatch 1: Corrupted outcome row + Paladin immunity aura removed from replay.
    let corrupt_outcome_log = genuine_pb_aoe_log
        .replace("642,\"Divine Shield\"", "999999,\"Other Buff\"")
        .replace(
            "SPELL_MISSED,Player-0,\"Monk\",0x511,0,Player-3,\"Pal\",0x548,0,119381,\"Leg Sweep\",1,IMMUNE,nil,ST",
            "CORRUPT_EVENT,Player-0,\"Monk\",0x511,0,Player-3,\"Pal\",0x548,0,119381,\"Leg Sweep\",1,NONE,nil,ST",
        );
    let db_m1 = seed_cached_pb_row("mismatch-corrupt-outcome", 10, &corrupt_outcome_log, false);
    assert_zero_cards_everywhere(&db_m1, 1, "Audit mismatch 1 (corrupt outcome + no aura)");

    // 2. Audit mismatch 2: SPELL_MISSED RESIST on Paladin.
    let resist_log = genuine_pb_aoe_log.replace(",IMMUNE,nil,ST", ",RESIST,nil,ST");
    let db_m2 = seed_cached_pb_row("mismatch-resist", 10, &resist_log, false);
    assert_zero_cards_everywhere(&db_m2, 1, "Audit mismatch 2 (RESIST)");

    // 3. Audit mismatch 3: SPELL_MISSED IMMUNE on Frost Mage in Ice Block (while saved row names Paladin Divine Shield).
    let ice_block_log = genuine_pb_aoe_log
        .replace(
            "Player-3,\"Pal\",0x548,0,Player-3,\"Pal\",0x548,0,642,\"Divine Shield\",2,BUFF",
            "Player-4,\"Mage\",0x548,0,Player-4,\"Mage\",0x548,0,45438,\"Ice Block\",16,BUFF",
        )
        .replace(
            "Player-3,\"Pal\",0x548,0,119381,\"Leg Sweep\",1,IMMUNE,nil,ST",
            "Player-4,\"Mage\",0x548,0,119381,\"Leg Sweep\",1,IMMUNE,nil,ST",
        );
    let db_m3 = seed_cached_pb_row("mismatch-iceblock-mage", 10, &ice_block_log, false);
    assert_zero_cards_everywhere(
        &db_m3,
        1,
        "Audit mismatch 3 (Ice Block Mage vs Divine Shield Paladin)",
    );

    // 4. Genuine PB-AoE immunity saved row (v10 with replay, v10 missing replay, v9 missing replay):
    //    0 cards across CLI, Review, Trends, AND raw replay preserves Leg Sweep cast + Divine Shield!
    let db_gen_v10 = seed_cached_pb_row("genuine-v10-with-replay", 10, genuine_pb_aoe_log, false);
    let rep_gen = assert_zero_cards_everywhere(&db_gen_v10, 1, "Genuine PB-AoE v10 with replay");
    let snap = engine::replay::RoundSnapshot::open(&rep_gen.matches[0].rounds[0]).unwrap();
    assert!(
        snap.units(10_249).iter().any(|u| {
            !u.ally
                && u.spec.name == "Retribution"
                && u.aura.as_ref().is_some_and(|a| a.0 == "Divine Shield")
        }),
        "Raw Arena State must still preserve Divine Shield on Retribution Paladin"
    );
    let db_gen_v10_miss = seed_cached_pb_row("genuine-v10-missing", 10, genuine_pb_aoe_log, true);
    assert_zero_cards_everywhere(&db_gen_v10_miss, 1, "Genuine PB-AoE v10 missing replay");
    let db_gen_v9_miss = seed_cached_pb_row("genuine-v9-missing", 9, genuine_pb_aoe_log, true);
    assert_zero_cards_everywhere(&db_gen_v9_miss, 0, "Genuine PB-AoE v9 missing replay");

    // 4b. Corrupt header, physically truncated replay, and insufficient-window slice -> all 0 cards.
    let db_corrupt_hdr = seed_cached_pb_row("corrupt-header", 10, genuine_pb_aoe_log, false);
    fs::write(
        dir.join("corrupt-header")
            .join("Logs")
            .join("WoWCombatLog.txt"),
        "NOT_A_COMBAT_LOG_HEADER\r\n",
    )
    .unwrap();
    assert_zero_cards_everywhere(&db_corrupt_hdr, 1, "Corrupt header replay");

    let db_trunc = seed_cached_pb_row("physically-truncated", 10, genuine_pb_aoe_log, false);
    let cut = genuine_pb_aoe_log.find("07:00:10.249").unwrap();
    fs::write(
        dir.join("physically-truncated")
            .join("Logs")
            .join("WoWCombatLog.txt"),
        &genuine_pb_aoe_log[..cut],
    )
    .unwrap();
    assert_zero_cards_everywhere(&db_trunc, 1, "Physically truncated replay");

    let db_short_win = seed_cached_pb_row("insufficient-window", 10, genuine_pb_aoe_log, false);
    {
        let conn = Connection::open(&db_short_win).unwrap();
        let (id, qual, raw): (String, i64, String) = conn
            .query_row("SELECT id, quality, data FROM rounds LIMIT 1", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .unwrap();
        let mut stored: serde_json::Value = serde_json::from_str(&raw).unwrap();
        stored["round"]["replay"]["end"] = serde_json::json!(cut as u64);
        conn.execute(
            "UPDATE rounds SET data = ?1 WHERE id = ?2 AND version = 10",
            params![stored.to_string(), id],
        )
        .unwrap();
        let _ = qual;
    }
    assert_zero_cards_everywhere(&db_short_win, 1, "Insufficient-window slice");

    // 5. Saved legacy PB-AoE zero-contact/spacing rows (with or without replay, including altered
    //    wording) AND unidentifiable legacy ctl.blocked records -> ALL suppressed (0 cards in CLI, Review, Trends)!
    let sub_unid = dir.join("saved-zero-contact-and-unidentifiable");
    fs::create_dir_all(&sub_unid).unwrap();
    let db_unid = sub_unid.join("coach.sqlite");
    let target_pal_u = Participant {
        side: Side::Enemy,
        slot: 0,
        spec: Spec {
            id: 70,
            class: "Paladin".into(),
            name: "Retribution".into(),
        },
    };
    let retired_slips = vec![
        // Saved legacy PB-AoE zero-contact / spacing slip (exact Rework 7 30,601 ms shape)
        Slip {
            rule: "ctl.blocked".into(),
            at_ms: 30_000,
            impact: MistakeImpact::Opportunity,
            confidence: "Medium".into(),
            spell_id: 119381,
            spell_name: "Leg Sweep".into(),
            target: None,
            fact: "Leg Sweep landed on no enemies.".into(),
            tip: "Leg Sweep landed on no enemies -> verify enemy distance and spacing before committing Leg Sweep.".into(),
        },
        // Saved PB-AoE slip with altered/stale wording
        Slip {
            rule: "ctl.blocked".into(),
            at_ms: 32_000,
            impact: MistakeImpact::Opportunity,
            confidence: "Medium".into(),
            spell_id: 119381,
            spell_name: "Leg Sweep".into(),
            target: Some(target_pal_u.clone()),
            fact: "Leg Sweep missed spacing check on target.".into(),
            tip: "Check spacing next round.".into(),
        },
        // Unidentifiable legacy ctl.blocked: unknown spell_id 0
        Slip {
            rule: "ctl.blocked".into(),
            at_ms: 34_000,
            impact: MistakeImpact::High,
            confidence: "High".into(),
            spell_id: 0,
            spell_name: String::new(),
            target: Some(target_pal_u.clone()),
            fact: "Control was blocked.".into(),
            tip: "Hold control.".into(),
        },
        // Unidentifiable legacy ctl.blocked: targeted spell_id but target=None and no Grounding proof
        Slip {
            rule: "ctl.blocked".into(),
            at_ms: 36_000,
            impact: MistakeImpact::High,
            confidence: "High".into(),
            spell_id: 115078,
            spell_name: "Paralysis".into(),
            target: None,
            fact: "Paralysis missed.".into(),
            tip: "Check target.".into(),
        },
        // Unidentifiable legacy ctl.blocked: targeted spell_id + target but generic non-immunity text
        Slip {
            rule: "ctl.blocked".into(),
            at_ms: 38_000,
            impact: MistakeImpact::High,
            confidence: "High".into(),
            spell_id: 115078,
            spell_name: "Paralysis".into(),
            target: Some(target_pal_u),
            fact: "Paralysis did not connect.".into(),
            tip: "Review positioning.".into(),
        },
    ];
    let retired_findings: Vec<Finding> = retired_slips
        .iter()
        .map(|sl| Finding {
            round: 1,
            at_ms: sl.at_ms,
            fact: sl.fact.clone(),
            confidence: sl.confidence.clone(),
            tip: sl.tip.clone(),
            kind: Some(FindingKind::Slip {
                rule: "ctl.blocked".into(),
            }),
        })
        .collect();
    let r_unid = Round {
        id: "rework8-zero-contact-and-unidentifiable".into(),
        date: "12/28/2026 07:05:00.000-8".into(),
        bracket: "3v3".into(),
        map: "Nagrand Arena".into(),
        map_id: 1505,
        duration_ms: 50_000,
        active_ms: 45_000,
        complete: true,
        has_end: true,
        result: engine::Outcome::Win,
        reason: "Arena match end.".into(),
        own: Spec {
            id: 269,
            class: "Monk".into(),
            name: "Windwalker".into(),
        },
        replay: engine::Replay {
            file: sub_unid.join("missing.txt"),
            start: 0,
            end: 100,
            build: "12.1.7".into(),
        },
        rules: (10, 5),
        slips: retired_slips,
        findings: retired_findings.clone(),
        all_findings: retired_findings,
        ..Default::default()
    };
    let stored_unid = serde_json::json!({
        "start": 1766934300000_i64,
        "roster": 0_u64,
        "round": r_unid,
    })
    .to_string();
    let conn_u = Connection::open(&db_unid).unwrap();
    conn_u
        .execute_batch(
            "CREATE TABLE IF NOT EXISTS rounds(id TEXT,version INTEGER,quality INTEGER,data TEXT,PRIMARY KEY(id,version))",
        )
        .unwrap();
    conn_u
        .execute(
            "INSERT INTO rounds VALUES(?1,?2,?3,?4)",
            params![
                "rework8-zero-contact-and-unidentifiable",
                10_i32,
                1_000_i64,
                stored_unid
            ],
        )
        .unwrap();
    drop(conn_u);
    assert_zero_cards_everywhere(
        &db_unid,
        1,
        "Saved PB-AoE zero-contact, stale spacing, and unidentifiable ctl.blocked records",
    );

    // 6. Surviving positive controls on saved load WITH replay unavailable:
    //    Verified targeted CC immunity (proactive + reactive) + Exact Grounding Totem (proactive + reactive)!
    let sub_surv = dir.join("surviving-positives-no-replay");
    fs::create_dir_all(&sub_surv).unwrap();
    let db_surv = sub_surv.join("coach.sqlite");
    let target_pal = Participant {
        side: Side::Enemy,
        slot: 0,
        spec: Spec {
            id: 70,
            class: "Paladin".into(),
            name: "Retribution".into(),
        },
    };
    let target_sham = Participant {
        side: Side::Enemy,
        slot: 1,
        spec: Spec {
            id: 264,
            class: "Shaman".into(),
            name: "Restoration".into(),
        },
    };
    let s_targeted_pro = Slip {
        rule: "ctl.blocked".into(),
        at_ms: 10_000,
        impact: MistakeImpact::High,
        confidence: "High".into(),
        spell_id: 115078,
        spell_name: "Paralysis".into(),
        target: Some(target_pal.clone()),
        fact: "Paralysis hit Divine Shield on Retribution Paladin (Divine Shield was active for 2.0 s).".into(),
        tip: "Divine Shield was active on Retribution Paladin -> hold Paralysis until Divine Shield ends or swap targets.".into(),
    };
    let s_targeted_react = Slip {
        rule: "ctl.blocked".into(),
        at_ms: 15_000,
        impact: MistakeImpact::Opportunity,
        confidence: "Low".into(),
        spell_id: 1833,
        spell_name: "Cheap Shot".into(),
        target: Some(target_pal),
        fact: "Cheap Shot on Retribution Paladin was countered by Phase Shift.".into(),
        tip: "Retribution Paladin countered Cheap Shot with Phase Shift (low confidence) -> bait Phase Shift first or track its cooldown.".into(),
    };
    let s_grounding_pro = Slip {
        rule: "ctl.blocked".into(),
        at_ms: 20_000,
        impact: MistakeImpact::High,
        confidence: "High".into(),
        spell_id: 118,
        spell_name: "Polymorph".into(),
        target: Some(target_sham.clone()),
        fact: "Polymorph was grounded by Restoration Shaman's Grounding Totem (active 1.5 s; intended target not logged).".into(),
        tip: "Grounding Totem was active on Restoration Shaman -> hold Polymorph until Grounding Totem ends or swap targets.".into(),
    };
    let s_grounding_react = Slip {
        rule: "ctl.blocked".into(),
        at_ms: 30_000,
        impact: MistakeImpact::Opportunity,
        confidence: "Low".into(),
        spell_id: 118,
        spell_name: "Polymorph".into(),
        target: Some(target_sham),
        fact: "Polymorph on Restoration Shaman was countered by Grounding Totem (intended target not logged).".into(),
        tip: "Restoration Shaman countered Polymorph with Grounding Totem (low confidence) -> bait Grounding Totem first or track its cooldown.".into(),
    };
    let mk_f = |sl: &Slip| Finding {
        round: 1,
        at_ms: sl.at_ms,
        fact: sl.fact.clone(),
        confidence: sl.confidence.clone(),
        tip: sl.tip.clone(),
        kind: Some(FindingKind::Slip {
            rule: "ctl.blocked".into(),
        }),
    };
    let f_list = vec![
        mk_f(&s_targeted_pro),
        mk_f(&s_targeted_react),
        mk_f(&s_grounding_pro),
        mk_f(&s_grounding_react),
    ];
    let r_surv = Round {
        id: "rework8-surviving-controls".into(),
        date: "12/28/2026 07:10:00.000-8".into(),
        bracket: "3v3".into(),
        map: "Nagrand Arena".into(),
        map_id: 1505,
        duration_ms: 45_000,
        active_ms: 40_000,
        complete: true,
        has_end: true,
        result: engine::Outcome::Win,
        reason: "Arena match end.".into(),
        own: Spec {
            id: 63,
            class: "Mage".into(),
            name: "Fire".into(),
        },
        replay: engine::Replay {
            file: sub_surv.join("missing.txt"),
            start: 0,
            end: 100,
            build: "12.1.7".into(),
        },
        rules: (10, 5),
        slips: vec![
            s_targeted_pro,
            s_targeted_react,
            s_grounding_pro,
            s_grounding_react,
        ],
        findings: f_list.clone(),
        all_findings: f_list,
        ..Default::default()
    };
    let stored_surv = serde_json::json!({
        "start": 1766934600000_i64,
        "roster": 0_u64,
        "round": r_surv,
    })
    .to_string();
    let conn = Connection::open(&db_surv).unwrap();
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS rounds(id TEXT,version INTEGER,quality INTEGER,data TEXT,PRIMARY KEY(id,version))",
    )
    .unwrap();
    conn.execute(
        "INSERT INTO rounds VALUES(?1,?2,?3,?4)",
        params!["rework8-surviving-controls", 10_i32, 1_000_i64, stored_surv],
    )
    .unwrap();
    drop(conn);

    let rep_surv = engine::load(&db_surv).unwrap();
    assert_eq!(rep_surv.matches[0].rounds[0].slips.len(), 4);
    assert_eq!(rep_surv.matches[0].findings.len(), 3); // m.findings caps at 3
    assert_eq!(rep_surv.matches[0].rounds[0].all_findings.len(), 4);
    assert_eq!(
        round_mistakes(&rep_surv.matches[0].rounds[0], false).len(),
        4
    );
    let ins_surv = engine::insights(&rep_surv.matches, None, None, engine::TimeWindow::All, 0);
    assert_eq!(ins_surv.trend.scored_rounds, 1);
    assert_eq!(ins_surv.trend.total_mistakes, 4);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn rework9_untyped_orphan_retired_findings_suppressed_and_valid_other_preserved() {
    let dir = temp_dir("rework9-untyped-orphan");

    let spacing_fact = "Leg Sweep landed on no enemies.";
    let spacing_tip = "Leg Sweep landed on no enemies -> verify enemy distance and spacing before committing Leg Sweep.";

    let make_spacing_slip = || Slip {
        rule: "ctl.blocked".into(),
        at_ms: 30_000,
        impact: MistakeImpact::Opportunity,
        confidence: "Medium".into(),
        spell_id: 119381,
        spell_name: "Leg Sweep".into(),
        target: None,
        fact: spacing_fact.into(),
        tip: spacing_tip.into(),
    };

    let write_db = |tag: &str,
                    version: i32,
                    slips: Vec<Slip>,
                    findings: Vec<Finding>,
                    omit_slips_field: bool|
     -> (PathBuf, Round, String) {
        let sub = dir.join(tag);
        fs::create_dir_all(&sub).unwrap();
        let db = sub.join("coach.sqlite");
        let round = Round {
            id: format!("rework9-{tag}"),
            date: "12/29/2026 00:15:00.000-8".into(),
            bracket: "3v3".into(),
            map: "Nokhudon Proving Grounds".into(),
            map_id: 2167,
            duration_ms: 50_000,
            active_ms: 45_000,
            complete: true,
            has_end: true,
            result: engine::Outcome::Win,
            reason: "Arena match end.".into(),
            own: Spec {
                id: 269,
                class: "Monk".into(),
                name: "Windwalker".into(),
            },
            replay: engine::Replay {
                file: sub.join("unavailable-replay.txt"),
                start: 0,
                end: 100,
                build: "12.1.7".into(),
            },
            rules: (version, 5),
            slips,
            findings: findings.clone(),
            all_findings: if version >= 10 { findings } else { Vec::new() },
            ..Default::default()
        };
        let mut stored_val = serde_json::json!({
            "start": 1766996100000_i64,
            "roster": 0_u64,
            "round": &round,
        });
        if omit_slips_field {
            stored_val["round"].as_object_mut().unwrap().remove("slips");
        }
        let raw_json = stored_val.to_string();
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS rounds(id TEXT,version INTEGER,quality INTEGER,data TEXT,PRIMARY KEY(id,version))",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO rounds VALUES(?1,?2,?3,?4)",
            params![round.id, version, 1_000_i64, raw_json],
        )
        .unwrap();
        (db, round, raw_json)
    };

    let assert_zero = |tag: &str,
                       version: i32,
                       slips: Vec<Slip>,
                       findings: Vec<Finding>,
                       omit_slips_field: bool| {
        let (db, raw_round, orig_json) = write_db(tag, version, slips, findings, omit_slips_field);
        // Direct un-normalized in-memory projection check
        assert!(
            round_mistakes(&raw_round, false).is_empty(),
            "{tag}: direct un-normalized round_mistakes must be empty"
        );
        // SQLite load check (CLI, Review, Trends)
        let rep = engine::load(&db).unwrap();
        let m = &rep.matches[0];
        let r = &m.rounds[0];
        assert!(r.slips.is_empty(), "{tag}: r.slips must be empty");
        assert!(r.findings.is_empty(), "{tag}: r.findings must be empty");
        assert!(
            r.all_findings.is_empty(),
            "{tag}: r.all_findings must be empty"
        );
        assert!(m.findings.is_empty(), "{tag}: m.findings must be empty");
        assert!(
            round_mistakes(r, false).is_empty(),
            "{tag}: loaded Review mistakes must be empty"
        );
        let ins = engine::insights(&rep.matches, None, None, engine::TimeWindow::All, 0);
        if version >= 10 {
            assert_eq!(ins.trend.scored_rounds, 1, "{tag}");
            assert_eq!(ins.trend.older_rule_rounds, 0, "{tag}");
        } else {
            assert_eq!(ins.trend.scored_rounds, 0, "{tag}");
            assert_eq!(ins.trend.older_rule_rounds, 1, "{tag}");
        }
        assert_eq!(ins.trend.total_mistakes, 0, "{tag}");
        assert!(ins.habits.rows.is_empty(), "{tag}");

        // Confirm saved SQLite row was NOT rewritten or deleted
        let conn = Connection::open(&db).unwrap();
        let after_json: String = conn
            .query_row("SELECT data FROM rounds LIMIT 1", [], |row| row.get(0))
            .unwrap();
        assert_eq!(
            after_json, orig_json,
            "{tag}: SQLite row must not be mutated"
        );
    };

    let untyped_spacing = Finding {
        round: 1,
        at_ms: 30_000,
        fact: spacing_fact.into(),
        confidence: "Medium".into(),
        tip: spacing_tip.into(),
        kind: None,
    };
    let typed_spacing = Finding {
        kind: Some(FindingKind::Slip {
            rule: "ctl.blocked".into(),
        }),
        ..untyped_spacing.clone()
    };

    // 1. Untyped orphan spacing (Finding.kind = None AND companion slip absent) at v6, v9, AND v10.
    assert_zero(
        "untyped-orphan-v6",
        6,
        vec![],
        vec![untyped_spacing.clone()],
        true,
    );
    assert_zero(
        "untyped-orphan-v9",
        9,
        vec![],
        vec![untyped_spacing.clone()],
        true,
    );
    assert_zero(
        "untyped-orphan-v10",
        10,
        vec![],
        vec![untyped_spacing.clone()],
        true,
    );

    // 2. Intact prior row control (v10 typed + matching slip) & untyped matched-slip control (v6).
    assert_zero(
        "intact-v10-typed-with-slip",
        10,
        vec![make_spacing_slip()],
        vec![typed_spacing.clone()],
        false,
    );
    assert_zero(
        "untyped-v6-with-matching-slip",
        6,
        vec![make_spacing_slip()],
        vec![untyped_spacing],
        false,
    );

    // 3. Typed-orphan control (v10 typed ctl.blocked finding with companion slip absent).
    assert_zero("typed-orphan-v10", 10, vec![], vec![typed_spacing], true);

    // 4. Untyped orphan retired PB-AoE immunity, partial-AoE, and non-Precog channel-blame findings.
    let retired_untyped_orphans = vec![
        Finding {
            round: 1,
            at_ms: 10_249,
            fact: "Leg Sweep hit Divine Shield on Retribution Paladin (Divine Shield was active for 2.2 s).".into(),
            confidence: "High".into(),
            tip: "Divine Shield was active on Retribution Paladin -> hold Leg Sweep until Divine Shield ends or swap targets.".into(),
            kind: None,
        },
        Finding {
            round: 1,
            at_ms: 15_000,
            fact: "Chaos Nova on Retribution Paladin was countered by Divine Shield.".into(),
            confidence: "Low".into(),
            tip: "Retribution Paladin countered Chaos Nova with Divine Shield (low confidence) -> bait Divine Shield first or track its cooldown.".into(),
            kind: None,
        },
        Finding {
            round: 1,
            at_ms: 20_000,
            fact: "Leg Sweep landed on another target while Divine Shield blocked Retribution Paladin (Divine Shield was active for 2.0 s).".into(),
            confidence: "Low".into(),
            tip: "Leg Sweep landed on another target while Divine Shield blocked Retribution Paladin (low confidence) -> track Divine Shield if you specifically need Retribution Paladin controlled.".into(),
            kind: None,
        },
        Finding {
            round: 1,
            at_ms: 25_000,
            fact: "You used Kick on Discipline Priest. No interrupt logged after Penance began.".into(),
            confidence: "Medium".into(),
            tip: "Penance channel was not interrupted -> kick earlier in the channel or hold Kick to avoid giving Precognition.".into(),
            kind: None,
        },
    ];
    assert_zero(
        "untyped-orphan-all-retired-branches-v10",
        10,
        vec![],
        retired_untyped_orphans,
        true,
    );

    // 5. Valid unrelated genuine legacy `Other` finding at v10 AND v9 -> MUST BE PRESERVED!
    let valid_other = Finding {
        round: 1,
        at_ms: 18_000,
        fact: "Stood in melee cleave during enemy offensive cooldowns.".into(),
        confidence: "Medium".into(),
        tip: "Reposition behind a pillar when enemy melee pops cooldowns.".into(),
        kind: None,
    };
    let (db_other_v10, raw_other_v10, _) = write_db(
        "valid-other-v10",
        10,
        vec![],
        vec![valid_other.clone()],
        true,
    );
    assert_eq!(round_mistakes(&raw_other_v10, false).len(), 1);
    let rep_other_v10 = engine::load(&db_other_v10).unwrap();
    assert_eq!(rep_other_v10.matches[0].findings.len(), 1);
    assert_eq!(rep_other_v10.matches[0].rounds[0].findings.len(), 1);
    let ms_other_v10 = round_mistakes(&rep_other_v10.matches[0].rounds[0], false);
    assert_eq!(ms_other_v10.len(), 1);
    assert_eq!(ms_other_v10[0].rule_slug, "other");
    assert_eq!(
        ms_other_v10[0].text,
        "Stood in melee cleave during enemy offensive cooldowns."
    );
    let ins_other_v10 = engine::insights(
        &rep_other_v10.matches,
        None,
        None,
        engine::TimeWindow::All,
        0,
    );
    assert_eq!(ins_other_v10.trend.scored_rounds, 1);
    assert_eq!(ins_other_v10.trend.total_mistakes, 1);

    let (db_other_v9, _, _) = write_db("valid-other-v9", 9, vec![], vec![valid_other], true);
    let rep_other_v9 = engine::load(&db_other_v9).unwrap();
    assert_eq!(rep_other_v9.matches[0].findings.len(), 1);
    assert_eq!(
        round_mistakes(&rep_other_v9.matches[0].rounds[0], false).len(),
        1
    );
    let ins_other_v9 = engine::insights(
        &rep_other_v9.matches,
        None,
        None,
        engine::TimeWindow::All,
        0,
    );
    assert_eq!(ins_other_v9.trend.scored_rounds, 0);
    assert_eq!(ins_other_v9.trend.older_rule_rounds, 1);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn rework10_historical_channel_orphan_suppressed_and_precognition_controls_preserved() {
    let dir = temp_dir("rework10-channel-orphan");

    let write_stored_db = |tag: &str,
                           version: i32,
                           kicks: Vec<Kick>,
                           findings: Vec<Finding>,
                           omit_slips_field: bool|
     -> (PathBuf, Round, Vec<u8>, String) {
        let sub = dir.join(tag);
        let _ = fs::remove_dir_all(&sub);
        fs::create_dir_all(&sub).unwrap();
        let db = sub.join("coach.sqlite");
        let priest = Spec {
            id: 256,
            class: "Priest".into(),
            name: "Discipline".into(),
        };
        let round = Round {
            id: format!("rework10-{tag}"),
            date: "12/29/2026 00:40:00.000-8".into(),
            bracket: "3v3".into(),
            map: "Nokhudon Proving Grounds".into(),
            map_id: 2167,
            duration_ms: 50_000,
            active_ms: 45_000,
            complete: true,
            has_end: true,
            result: engine::Outcome::Loss,
            reason: "Arena match end.".into(),
            own: Spec {
                id: 261,
                class: "Rogue".into(),
                name: "Subtlety".into(),
            },
            enemies: vec![priest],
            replay: engine::Replay {
                file: sub.join("unavailable-replay.txt"),
                start: 0,
                end: 100,
                build: "12.1.7".into(),
            },
            rules: (version, 5),
            kicks,
            findings: findings.clone(),
            all_findings: if version >= 10 { findings } else { Vec::new() },
            ..Default::default()
        };
        let mut stored_val = serde_json::json!({
            "start": 1766997600000_i64,
            "roster": 0_u64,
            "round": &round,
        });
        if omit_slips_field {
            stored_val["round"].as_object_mut().unwrap().remove("slips");
        }
        let raw_json = stored_val.to_string();
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS rounds(id TEXT,version INTEGER,quality INTEGER,data TEXT,PRIMARY KEY(id,version))",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO rounds VALUES(?1,?2,?3,?4)",
            params![round.id, version, 1_000_i64, raw_json],
        )
        .unwrap();
        drop(conn);
        let raw_bytes = fs::read(&db).unwrap();
        (db, round, raw_bytes, raw_json)
    };

    let assert_sqlite_unchanged = |tag: &str, db: &PathBuf, orig_bytes: &[u8], orig_json: &str| {
        let after_bytes = fs::read(db).unwrap();
        assert_eq!(
            after_bytes, orig_bytes,
            "{tag}: SQLite file bytes must remain byte-identical after engine::load"
        );
        let conn = Connection::open(db).unwrap();
        let after_json: String = conn
            .query_row("SELECT data FROM rounds LIMIT 1", [], |row| row.get(0))
            .unwrap();
        assert_eq!(
            after_json, orig_json,
            "{tag}: SQLite row JSON must remain byte-identical after engine::load"
        );
    };

    // 1. Verbatim historical Penance AND Void Torrent untyped orphans with `"to avoid giving Precognition"`
    // across v6, v9, AND v10 -> 0 Review cards, 0 CLI findings, 0 Trends mistakes, byte-identical SQLite.
    let verbatim_penance = Finding {
        round: 1,
        at_ms: 10_682,
        fact: "You used Kick on Discipline Priest. No interrupt logged after Penance began.".into(),
        confidence: "Medium".into(),
        tip: "Penance channel was not interrupted -> kick earlier in the channel or hold Kick to avoid giving Precognition.".into(),
        kind: None,
    };
    let verbatim_void_torrent = Finding {
        round: 1,
        at_ms: 14_200,
        fact: "You used Kick on Shadow Priest. No interrupt logged after Void Torrent began.".into(),
        confidence: "Medium".into(),
        tip: "Void Torrent channel was not interrupted -> kick earlier in the channel or hold Kick to avoid giving Precognition.".into(),
        kind: None,
    };

    for (label, finding) in [
        ("penance", &verbatim_penance),
        ("void-torrent", &verbatim_void_torrent),
    ] {
        for version in [6, 9, 10] {
            let tag = format!("verbatim-{label}-orphan-v{version}");
            let (db, raw_round, orig_bytes, orig_json) =
                write_stored_db(&tag, version, vec![], vec![finding.clone()], true);

            // Direct un-normalized in-memory projection check
            assert!(
                round_mistakes(&raw_round, false).is_empty(),
                "{tag}: direct un-normalized round_mistakes must be empty"
            );

            // Loaded CLI + Review + Trends check
            let rep = engine::load(&db).unwrap();
            let m = &rep.matches[0];
            let r = &m.rounds[0];
            assert!(r.findings.is_empty(), "{tag}: r.findings must be empty");
            assert!(
                r.all_findings.is_empty(),
                "{tag}: r.all_findings must be empty"
            );
            assert!(m.findings.is_empty(), "{tag}: m.findings must be empty");
            assert!(
                round_mistakes(r, false).is_empty(),
                "{tag}: loaded Review mistakes must be empty"
            );

            let ins = engine::insights(&rep.matches, None, None, engine::TimeWindow::All, 0);
            if version >= 10 {
                assert_eq!(ins.trend.scored_rounds, 1, "{tag}");
                assert_eq!(ins.trend.older_rule_rounds, 0, "{tag}");
            } else {
                assert_eq!(ins.trend.scored_rounds, 0, "{tag}");
                assert_eq!(ins.trend.older_rule_rounds, 1, "{tag}");
            }
            assert_eq!(ins.trend.total_mistakes, 0, "{tag}");
            assert!(ins.habits.rows.is_empty(), "{tag}");

            assert_sqlite_unchanged(&tag, &db, &orig_bytes, &orig_json);
        }
    }

    // 2. Stored v9 & v10 rounds with structured `Kick { precognition: true }` even when legacy
    // saved finding used old Penance wording -> retains 1 factual Precognition card with canonical copy.
    for version in [9, 10] {
        for (kind_tag, kind) in [
            ("untyped", None),
            (
                "typed",
                Some(FindingKind::KickMiss {
                    spell: "Kick".into(),
                }),
            ),
        ] {
            let tag = format!("structured-precog-{kind_tag}-v{version}");
            let kick = Kick {
                at_ms: 10_682,
                spell: "Kick".into(),
                target: Spec {
                    id: 256,
                    class: "Priest".into(),
                    name: "Discipline".into(),
                },
                target_participant: None,
                landed: false,
                reason: "No interrupt logged after Penance began. The target gained Precognition."
                    .into(),
                precognition: true,
                outcome: Some(KickOutcome::Penance),
            };
            let finding = Finding {
                round: 1,
                at_ms: 10_682,
                fact: "You used Kick on Discipline Priest. No interrupt logged after Penance began. The target gained Precognition.".into(),
                confidence: "Medium".into(),
                tip: "Penance channel was not interrupted -> kick earlier in the channel or hold Kick to avoid giving Precognition.".into(),
                kind,
            };
            let (db, _, orig_bytes, orig_json) =
                write_stored_db(&tag, version, vec![kick], vec![finding], true);

            let rep = engine::load(&db).unwrap();
            let m = &rep.matches[0];
            let r = &m.rounds[0];
            assert_eq!(
                r.findings.len(),
                1,
                "{tag}: r.findings must retain 1 precog finding"
            );
            assert_eq!(
                m.findings.len(),
                1,
                "{tag}: m.findings must retain 1 precog finding"
            );
            assert_eq!(
                r.findings[0].fact,
                "You used Kick on Discipline Priest. No interrupt logged. The target gained Precognition.",
                "{tag}: normalized fact must use factual canonical Precognition wording"
            );
            assert_eq!(
                r.findings[0].tip,
                "Discipline Priest gained 4 s of Precognition immunity -> wait for a moving cast bar before pressing Kick.",
                "{tag}: normalized tip must use factual canonical Precognition wording"
            );
            assert!(
                !r.findings[0].fact.contains("Penance") && !r.findings[0].tip.contains("Penance"),
                "{tag}: channel-blame wording must be absent"
            );

            let ms = round_mistakes(r, false);
            assert_eq!(
                ms.len(),
                1,
                "{tag}: Review must show 1 factual Precognition card"
            );
            assert_eq!(ms[0].rule_slug, "kick.miss", "{tag}");
            assert!(
                ms[0]
                    .text
                    .contains("No interrupt logged, giving Precognition.")
                    && ms[0].tip.contains("gained 4 s of Precognition immunity")
                    && !ms[0].text.contains("Penance")
                    && !ms[0].tip.contains("Penance"),
                "{tag}: rendered card must carry factual canonical Precognition copy: {:?}",
                ms[0]
            );

            let ins = engine::insights(&rep.matches, None, None, engine::TimeWindow::All, 0);
            if version >= 10 {
                assert_eq!(ins.trend.scored_rounds, 1, "{tag}");
                assert_eq!(ins.trend.total_mistakes, 1, "{tag}");
            } else {
                assert_eq!(ins.trend.scored_rounds, 0, "{tag}");
                assert_eq!(ins.trend.older_rule_rounds, 1, "{tag}");
            }

            assert_sqlite_unchanged(&tag, &db, &orig_bytes, &orig_json);
        }
    }

    // 3. Fresh observed Precognition from raw 12.1.7 combat log -> 1 factual Precognition card.
    let fresh_dir = dir.join("fresh-precog");
    fs::create_dir_all(&fresh_dir).unwrap();
    let fresh_log = fresh_dir.join("WoWCombatLog-precog.txt");
    let fresh_db = fresh_dir.join("coach.sqlite");
    let log_text = concat!(
        "12/29/2026 00:40:00.000-8  COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7,PROJECT_ID,1\r\n",
        "12/29/2026 00:40:01.000-8  ARENA_MATCH_START,1505,42,2v2,1\r\n",
        "12/29/2026 00:40:01.000-8  COMBATANT_INFO,Player-0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,261,[],(0),[]\r\n",
        "12/29/2026 00:40:01.000-8  COMBATANT_INFO,Player-1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,256,[],(0),[]\r\n",
        "12/29/2026 00:40:01.000-8  COMBATANT_INFO,Player-2,1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,256,[],(0),[]\r\n",
        "12/29/2026 00:40:01.000-8  COMBATANT_INFO,Player-3,1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,71,[],(0),[]\r\n",
        "12/29/2026 00:40:10.000-8  SPELL_CAST_SUCCESS,Player-2,\"EnemyPriest\",0x548,0,Player-3,\"EnemyWar\",0x548,0,47540,\"Penance\",2\r\n",
        "12/29/2026 00:40:10.682-8  SPELL_CAST_SUCCESS,Player-0,\"Owner\",0x511,0,Player-2,\"EnemyPriest\",0x548,0,1766,\"Kick\",1\r\n",
        "12/29/2026 00:40:10.700-8  SPELL_AURA_APPLIED,Player-2,\"EnemyPriest\",0x548,0,Player-2,\"EnemyPriest\",0x548,0,377362,\"Precognition\",1,BUFF\r\n",
        "12/29/2026 00:40:45.000-8  ARENA_MATCH_END,1,44,1850,1850\r\n",
    );
    fs::write(&fresh_log, log_text).unwrap();
    let fresh_rep = engine::import(&fresh_log, &fresh_db).unwrap();
    let fresh_r = &fresh_rep.matches[0].rounds[0];
    let fresh_kicks: Vec<_> = round_mistakes(fresh_r, false)
        .into_iter()
        .filter(|m| m.rule_slug == "kick.miss")
        .collect();
    assert_eq!(
        fresh_kicks.len(),
        1,
        "fresh observed Precognition must emit 1 kick.miss card"
    );
    assert!(
        fresh_kicks[0]
            .text
            .contains("No interrupt logged, giving Precognition.")
            && fresh_kicks[0]
                .tip
                .contains("gained 4 s of Precognition immunity")
            && !fresh_kicks[0].text.contains("Penance")
            && !fresh_kicks[0].tip.contains("Penance"),
        "fresh Precognition card must use factual canonical wording without channel blame: {:?}",
        fresh_kicks[0]
    );

    // 4. Genuine unrelated legacy `Other` finding -> still preserved (1 card in Review, CLI, v10 Trends).
    let valid_other = Finding {
        round: 1,
        at_ms: 18_000,
        fact: "Stood in melee cleave during enemy offensive cooldowns.".into(),
        confidence: "Medium".into(),
        tip: "Reposition behind a pillar when enemy melee pops cooldowns.".into(),
        kind: None,
    };
    let (db_other, _, orig_bytes_other, orig_json_other) =
        write_stored_db("genuine-other-v10", 10, vec![], vec![valid_other], true);
    let rep_other = engine::load(&db_other).unwrap();
    assert_eq!(rep_other.matches[0].findings.len(), 1);
    assert_eq!(rep_other.matches[0].rounds[0].findings.len(), 1);
    let ms_other = round_mistakes(&rep_other.matches[0].rounds[0], false);
    assert_eq!(ms_other.len(), 1);
    assert_eq!(ms_other[0].rule_slug, "other");
    let ins_other = engine::insights(&rep_other.matches, None, None, engine::TimeWindow::All, 0);
    assert_eq!(ins_other.trend.scored_rounds, 1);
    assert_eq!(ins_other.trend.total_mistakes, 1);
    assert_sqlite_unchanged(
        "genuine-other-v10",
        &db_other,
        &orig_bytes_other,
        &orig_json_other,
    );

    let _ = fs::remove_dir_all(&dir);
}
