//! Ticket 05 vertical-slice tests: Interrupt (`kick.miss`), Cooldown (`cd.shelf`),
//! Trinket (`trk.calm`), and Survival (`sav.redline`, `sav.avoid_cc`) refinements.
//!
//! Includes a sanitized real-log `NoRecentCast` fixture (`Archive-WoWCombatLog-120626_050237.txt`
//! start=`L678437`, ci=`L678438-L678443`, `Power Word: Radiance`=`L706464`, `Kick`=`L707229`,
//! `C2`/`C3`/`G2`) and explicitly marked synthetic-only fixtures for `cd.shelf`, `trk.calm`,
//! `sav.redline`, and healer-only `sav.avoid_cc`.

use engine::{
    Kick, KickOutcome, MistakeImpact, Round, RoundMistake, Side, Spec, import, round_mistakes,
};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

const BUILD_1217: &str = "12.1.7";
static SEQ: AtomicU64 = AtomicU64::new(0);
type PlayerSpec<'a> = (&'a str, u32, u32, &'a [u32], &'a [u32]);

fn temp_dir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("nem-t05-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn import_round(tag: &str, log: &str) -> Round {
    let dir = temp_dir(tag);
    let log_path = dir.join("WoWCombatLog-t05.txt");
    let db = dir.join("coach.sqlite");
    fs::write(&log_path, log).unwrap();
    let rep = import(&log_path, &db).unwrap();
    assert_eq!(
        rep.matches.len(),
        1,
        "fixture {tag} must import 1 match; warnings={:?}",
        rep.warnings
    );
    let r = rep.matches[0].rounds[0].clone();
    let _ = fs::remove_dir_all(&dir);
    r
}

fn ts(ms: u32) -> String {
    let total_secs = ms / 1000;
    let rem_ms = ms % 1000;
    format!(
        "12/28/2026 19:{:02}:{:02}.{:03}-8",
        total_secs / 60,
        total_secs % 60,
        rem_ms
    )
}

fn combatant(guid: &str, team: u32, spec: u32, entries: &[u32], pvp: &[u32]) -> String {
    let talent_str = entries
        .iter()
        .map(|id| format!("(1,{id},1)"))
        .collect::<Vec<_>>()
        .join(",");
    let pvp_str = if pvp.is_empty() {
        "(0,0,0,0)".to_string()
    } else {
        let mut padded = [0u32; 4];
        for (i, &id) in pvp.iter().take(4).enumerate() {
            padded[i] = id;
        }
        format!("({},{},{},{})", padded[0], padded[1], padded[2], padded[3])
    };
    format!(
        "12/28/2026 19:00:00.000-8  COMBATANT_INFO,{guid},{team},{}{spec},[{talent_str}],{pvp_str},[(270605,528,(),(),())],[]",
        "0,".repeat(22)
    )
}

fn build_arena_round(
    bracket: &str,
    players: &[PlayerSpec<'_>],
    body: &[String],
    end_ms: u32,
) -> String {
    let mut lines = vec![
        format!(
            "12/28/2026 19:00:00.000-8  COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,{BUILD_1217},PROJECT_ID,1"
        ),
        format!("12/28/2026 19:00:00.000-8  ARENA_MATCH_START,2563,33,{bracket},1"),
    ];
    for &(guid, team, spec, entries, pvp) in players {
        lines.push(combatant(guid, team, spec, entries, pvp));
    }
    lines.push(format!(
        "{}  SPELL_CAST_SUCCESS,Player-0,\"Owner\",0x511,0x0,Player-0,\"Owner\",0x511,0x0,17,\"Power Word: Shield\",0x2",
        ts(500)
    ));
    lines.extend(body.iter().cloned());
    lines.push(format!(
        "{}  ARENA_MATCH_END,0,{},2000,2000",
        ts(end_ms),
        end_ms / 1000
    ));
    let mut out = lines.join("\r\n");
    out.push_str("\r\n");
    out
}

#[allow(clippy::too_many_arguments)]
fn dmg_hp_pos(
    at_ms: u32,
    src: &str,
    src_flags: &str,
    dst: &str,
    dst_flags: &str,
    cur_hp: u32,
    max_hp: u32,
    dmg: u32,
) -> String {
    format!(
        "{}  SPELL_DAMAGE,{src},\"Src\",{src_flags},0x0,{dst},\"Dst\",{dst_flags},0x0,116,\"Frostbolt\",0x10,{dst},0000000000000000,{cur_hp},{max_hp},0,0,0,0,0,0,0,0,0,0,10.00,10.00,2563,0.0,100,{dmg},-1,16,0,0,0,nil,nil,nil,ST",
        ts(at_ms)
    )
}

#[allow(clippy::too_many_arguments)]
fn spell_damage(
    at_ms: u32,
    src: &str,
    src_flags: &str,
    dst: &str,
    dst_flags: &str,
    spell_id: u32,
    spell_name: &str,
    school: &str,
    cur_hp: u32,
    max_hp: u32,
    x: f32,
    y: f32,
    amount: u32,
) -> String {
    format!(
        "{}  SPELL_DAMAGE,{src},\"Src\",{src_flags},0x0,{dst},\"Dst\",{dst_flags},0x0,{spell_id},\"{spell_name}\",{school},{dst},0000000000000000,{cur_hp},{max_hp},0,0,0,0,0,0,0,0,0,0,{x:.2},{y:.2},2563,0.0,100,{amount},{amount},-1,16,0,0,0,nil,nil,nil,ST",
        ts(at_ms)
    )
}

fn cast_start(at_ms: u32, src: &str, flags: &str, id: u32, name: &str, school: &str) -> String {
    format!(
        "{}  SPELL_CAST_START,{src},\"Src\",{flags},0x0,0000000000000000,nil,0x80000000,0x80000000,{id},\"{name}\",{school}",
        ts(at_ms)
    )
}

#[allow(clippy::too_many_arguments)]
fn cast_success(
    at_ms: u32,
    src: &str,
    src_flags: &str,
    dst: &str,
    dst_flags: &str,
    id: u32,
    name: &str,
    school: &str,
) -> String {
    format!(
        "{}  SPELL_CAST_SUCCESS,{src},\"Src\",{src_flags},0x0,{dst},\"Dst\",{dst_flags},0x0,{id},\"{name}\",{school}",
        ts(at_ms)
    )
}

#[allow(clippy::too_many_arguments)]
fn aura_applied(
    at_ms: u32,
    src: &str,
    src_flags: &str,
    dst: &str,
    dst_flags: &str,
    id: u32,
    name: &str,
    school: &str,
    aura_ty: &str,
) -> String {
    format!(
        "{}  SPELL_AURA_APPLIED,{src},\"Src\",{src_flags},0x0,{dst},\"Dst\",{dst_flags},0x0,{id},\"{name}\",{school},{aura_ty}",
        ts(at_ms)
    )
}

#[allow(clippy::too_many_arguments)]
fn aura_removed(
    at_ms: u32,
    src: &str,
    src_flags: &str,
    dst: &str,
    dst_flags: &str,
    id: u32,
    name: &str,
    school: &str,
    aura_ty: &str,
) -> String {
    format!(
        "{}  SPELL_AURA_REMOVED,{src},\"Src\",{src_flags},0x0,{dst},\"Dst\",{dst_flags},0x0,{id},\"{name}\",{school},{aura_ty}",
        ts(at_ms)
    )
}

#[test]
fn t05_real_log_no_recent_cast_target_scoped_tip_and_short_parts() {
    // Sanitized real-log fixture from Archive-WoWCombatLog-120626_050237.txt:
    // start=L678437 (1505 3v3), ci=L678438-L678443,
    // enemy Disc Priest casts Power Word: Radiance (194509) at L706464 (+177_913 ms),
    // owner Sub Rogue presses Kick (1766) on enemy Arms Warrior at L707229 (+182_325 ms).
    // Arms Warrior logged no cast in prior 5 s even though enemy Disc Priest did.
    let players: &[PlayerSpec<'_>] = &[
        ("Player-0", 0, 261, &[], &[]), // Owner Sub Rogue
        ("Player-1", 0, 105, &[], &[]), // Ally Resto Druid
        ("Player-2", 0, 64, &[], &[]),  // Ally Frost Mage
        ("Player-3", 1, 71, &[], &[]),  // Enemy Arms Warrior (kick target)
        ("Player-4", 1, 256, &[], &[]), // Enemy Disc Priest (cast Radiance)
        ("Player-5", 1, 252, &[], &[]), // Enemy Unholy DK
    ];
    let log = build_arena_round(
        "3v3",
        players,
        &[
            cast_start(
                177_913,
                "Player-4",
                "0x548",
                194509,
                "Power Word: Radiance",
                "0x6",
            ),
            cast_success(
                177_913,
                "Player-4",
                "0x548",
                "Player-5",
                "0x548",
                194509,
                "Power Word: Radiance",
                "0x6",
            ),
            cast_success(
                182_325, "Player-0", "0x511", "Player-3", "0x548", 1766, "Kick", "0x1",
            ),
        ],
        210_000,
    );
    let r = import_round("real-no-recent-cast", &log);
    assert_eq!(r.kicks.len(), 1);
    let k = &r.kicks[0];
    assert_eq!(k.resolved_outcome(), KickOutcome::NoRecentCast);
    // G2: verify shared KickOutcome::short_parts (used by both Review and Events)
    assert_eq!(
        k.resolved_outcome().short_parts(),
        (
            "NO CAST".to_string(),
            "Target logged no cast in the prior 5 s".to_string()
        )
    );
    let tgt = k
        .target_participant
        .as_ref()
        .expect("target_participant populated");
    assert_eq!(tgt.side, Side::Enemy);
    assert_eq!(tgt.spec.id, 71);

    let mistakes = round_mistakes(&r, false);
    let km: Vec<&RoundMistake> = mistakes
        .iter()
        .filter(|m| m.rule_slug == "kick.miss")
        .collect();
    assert_eq!(
        km.len(),
        1,
        "Director D3 must promote NoRecentCast: {mistakes:?}"
    );
    assert_eq!(km[0].short_tag, "NO CAST");
    assert!(
        km[0]
            .text
            .contains("Target logged no cast in the prior 5 s"),
        "shared short_parts must flow into Review text: {}",
        km[0].text
    );
    assert_eq!(
        km[0].tip,
        "Arms Warrior logged no cast in the prior 5 s -> confirm a committed cast bar on Arms Warrior before pressing Kick."
    );
}

#[test]
fn t05_all_11_kick_outcome_variants_director_d3_and_channel_id_list() {
    // 1. Direct verification of all 11 KickOutcome variants under high kick accuracy (>= 75%):
    //    4 landed Interrupted kicks + 10 missed variants -> promotes ONLY the 7 provable miss variants
    //    and strictly excludes Immune, TeammateFirst, Unknown, and non-precog NoInterrupt.
    let target_spec = Spec {
        id: 256,
        class: "Priest".into(),
        name: "Discipline".into(),
    };
    let mk = |at_ms: u32, landed: bool, precognition: bool, outcome: KickOutcome| Kick {
        at_ms,
        spell: "Kick".into(),
        target: target_spec.clone(),
        target_participant: None,
        landed,
        reason: String::new(),
        precognition,
        outcome: Some(outcome),
    };
    let r = Round {
        kicks: vec![
            // High kick accuracy (20 landed kicks -> > 75%) proves `< 75%` gate is removed.
            mk(
                1_000,
                true,
                false,
                KickOutcome::Interrupted {
                    spell: "Flash Heal".into(),
                },
            ),
            mk(
                2_000,
                true,
                false,
                KickOutcome::Interrupted {
                    spell: "Flash Heal".into(),
                },
            ),
            mk(
                3_000,
                true,
                false,
                KickOutcome::Interrupted {
                    spell: "Flash Heal".into(),
                },
            ),
            mk(
                4_000,
                true,
                false,
                KickOutcome::Interrupted {
                    spell: "Flash Heal".into(),
                },
            ),
            mk(
                5_000,
                true,
                false,
                KickOutcome::Interrupted {
                    spell: "Flash Heal".into(),
                },
            ),
            mk(
                6_000,
                true,
                false,
                KickOutcome::Interrupted {
                    spell: "Flash Heal".into(),
                },
            ),
            mk(
                7_000,
                true,
                false,
                KickOutcome::Interrupted {
                    spell: "Flash Heal".into(),
                },
            ),
            mk(
                8_000,
                true,
                false,
                KickOutcome::Interrupted {
                    spell: "Flash Heal".into(),
                },
            ),
            mk(
                9_000,
                true,
                false,
                KickOutcome::Interrupted {
                    spell: "Flash Heal".into(),
                },
            ),
            mk(
                10_000,
                true,
                false,
                KickOutcome::Interrupted {
                    spell: "Flash Heal".into(),
                },
            ),
            mk(
                11_000,
                true,
                false,
                KickOutcome::Interrupted {
                    spell: "Flash Heal".into(),
                },
            ),
            mk(
                12_000,
                true,
                false,
                KickOutcome::Interrupted {
                    spell: "Flash Heal".into(),
                },
            ),
            mk(
                13_000,
                true,
                false,
                KickOutcome::Interrupted {
                    spell: "Flash Heal".into(),
                },
            ),
            mk(
                14_000,
                true,
                false,
                KickOutcome::Interrupted {
                    spell: "Flash Heal".into(),
                },
            ),
            mk(
                15_000,
                true,
                false,
                KickOutcome::Interrupted {
                    spell: "Flash Heal".into(),
                },
            ),
            mk(
                16_000,
                true,
                false,
                KickOutcome::Interrupted {
                    spell: "Flash Heal".into(),
                },
            ),
            mk(
                17_000,
                true,
                false,
                KickOutcome::Interrupted {
                    spell: "Flash Heal".into(),
                },
            ),
            mk(
                18_000,
                true,
                false,
                KickOutcome::Interrupted {
                    spell: "Flash Heal".into(),
                },
            ),
            mk(
                19_000,
                true,
                false,
                KickOutcome::Interrupted {
                    spell: "Flash Heal".into(),
                },
            ),
            mk(
                20_000,
                true,
                false,
                KickOutcome::Interrupted {
                    spell: "Flash Heal".into(),
                },
            ),
            // Promoted (7):
            mk(
                30_000,
                false,
                false,
                KickOutcome::Late {
                    spell: "Fear".into(),
                    late_ms: 120,
                },
            ),
            mk(
                31_000,
                false,
                false,
                KickOutcome::StoppedCast {
                    spell: "Fear".into(),
                    after_ms: Some(250),
                },
            ),
            mk(
                32_000,
                false,
                false,
                KickOutcome::CastActiveNoInterrupt {
                    spell: "Shadowfury".into(),
                    after_ms: 400,
                },
            ),
            mk(33_000, false, false, KickOutcome::Penance),
            mk(
                34_000,
                false,
                false,
                KickOutcome::ChannelNoInterrupt {
                    spell: "Soothing Mist".into(),
                },
            ),
            mk(35_000, false, false, KickOutcome::NoRecentCast),
            mk(36_000, false, true, KickOutcome::NoInterrupt),
            // Excluded (4):
            mk(40_000, false, false, KickOutcome::Immune),
            mk(41_000, false, false, KickOutcome::TeammateFirst),
            mk(42_000, false, false, KickOutcome::Unknown),
            mk(43_000, false, false, KickOutcome::NoInterrupt),
        ],
        ..Default::default()
    };
    let km: Vec<RoundMistake> = round_mistakes(&r, false)
        .into_iter()
        .filter(|m| m.rule_slug == "kick.miss")
        .collect();
    let times: Vec<u32> = km.iter().map(|m| m.at_ms).collect();
    // Omit-ChKick: channel-specific Penance (33_000) & ChannelNoInterrupt (34_000) without
    // Precognition are deferred; independently supported outcomes (5) promote.
    assert_eq!(
        times,
        vec![30_000, 31_000, 32_000, 35_000, 36_000],
        "expected the 5 independently supported kick.miss outcomes, got: {km:?}"
    );
    // Confidence check: CastActiveNoInterrupt is Low, others Medium
    assert_eq!(km[2].confidence, "Low");
    assert_eq!(km[1].confidence, "Medium");
    // Verbatim StoppedCast wording
    assert_eq!(
        km[1].tip,
        "Stopped Fear cast (movement or a fake) -> wait for a committed cast bar before pressing Kick."
    );
    // Factual Precognition copy on NoInterrupt + precognition
    assert!(km[4].tip.contains("Precognition"));

    // 2. Parser/analyzer channel deferral: Soothing Mist (115175), Fists of Fury (113656),
    //    and Rapid Fire (257044) all classify as neutral Unknown (0 kick.miss, never NoRecentCast).
    let players: &[PlayerSpec<'_>] = &[
        ("Player-0", 0, 261, &[], &[]),
        ("Player-1", 0, 256, &[], &[]),
        ("Player-2", 1, 270, &[], &[]), // MW Monk (Soothing Mist 115175)
        ("Player-3", 1, 269, &[], &[]), // WW Monk (Fists of Fury 113656)
        ("Player-4", 1, 254, &[], &[]), // MM Hunter (Rapid Fire 257044)
        ("Player-5", 0, 71, &[], &[]),
    ];
    let log_channels = build_arena_round(
        "3v3",
        players,
        &[
            cast_success(
                10_000,
                "Player-2",
                "0x548",
                "Player-3",
                "0x548",
                115175,
                "Soothing Mist",
                "0x8",
            ),
            cast_success(
                10_500, "Player-0", "0x511", "Player-2", "0x548", 1766, "Kick", "0x1",
            ),
            cast_success(
                30_000,
                "Player-3",
                "0x548",
                "Player-0",
                "0x511",
                113656,
                "Fists of Fury",
                "0x1",
            ),
            cast_success(
                30_500, "Player-0", "0x511", "Player-3", "0x548", 1766, "Kick", "0x1",
            ),
            cast_success(
                50_000,
                "Player-4",
                "0x548",
                "Player-0",
                "0x511",
                257044,
                "Rapid Fire",
                "0x1",
            ),
            cast_success(
                50_500, "Player-0", "0x511", "Player-4", "0x548", 1766, "Kick", "0x1",
            ),
        ],
        75_000,
    );
    let r_ch = import_round("channel-ids", &log_channels);
    assert_eq!(r_ch.kicks.len(), 3);
    for (idx, k) in r_ch.kicks.iter().enumerate() {
        assert_eq!(
            k.resolved_outcome(),
            KickOutcome::Unknown,
            "Deferred channel kick #{idx} must classify as Unknown"
        );
        assert_eq!(k.reason, "No interrupt logged.");
    }
    assert!(
        round_mistakes(&r_ch, false)
            .iter()
            .all(|m| m.rule_slug != "kick.miss"),
        "Omit-ChKick: deferred channel kicks must emit 0 kick.miss cards"
    );
}

#[test]
fn t05_synthetic_cd_shelf_director_d2_60s_boundaries_and_non_shadowing() {
    // Explicitly synthetic-only: Blinding Light (115750, 90 s CD, entry 102584) on Ret Paladin (70).
    let ret_players: &[PlayerSpec<'_>] = &[
        ("Player-0", 0, 70, &[102584], &[]),
        ("Player-1", 0, 256, &[], &[]),
        ("Player-2", 1, 64, &[], &[]),
        ("Player-3", 1, 105, &[], &[]),
    ];

    // 1. Blinding Light held 59_999 ms (first damage at 10_000, cast at 69_999, end at 100_000) -> 0 cd.shelf for Blinding Light.
    let log_59999 = build_arena_round(
        "2v2",
        ret_players,
        &[
            dmg_hp_pos(
                10_000, "Player-0", "0x511", "Player-2", "0x548", 90_000, 100_000, 10_000,
            ),
            cast_success(
                69_999,
                "Player-0",
                "0x511",
                "Player-2",
                "0x548",
                115750,
                "Blinding Light",
                "0x2",
            ),
            dmg_hp_pos(
                99_000, "Player-0", "0x511", "Player-2", "0x548", 80_000, 100_000, 10_000,
            ),
        ],
        100_000,
    );
    let m_59999 = round_mistakes(&import_round("shelf-59999", &log_59999), false);
    assert!(
        !m_59999
            .iter()
            .any(|m| m.rule_slug == "cd.shelf" && m.spell.as_deref() == Some("Blinding Light")),
        "59_999 ms must NOT trigger cd.shelf on Blinding Light: {m_59999:?}"
    );

    // 2. Blinding Light held 60_000 ms (cast at 70_000 after combat start 10_000) -> FIRES cd.shelf
    //    even though Blinding Light has a 90 s CD (Director D2 removes net_ms < cd_ms barrier for Control).
    let log_60000 = build_arena_round(
        "2v2",
        ret_players,
        &[
            dmg_hp_pos(
                10_000, "Player-0", "0x511", "Player-2", "0x548", 90_000, 100_000, 10_000,
            ),
            cast_success(
                70_000,
                "Player-0",
                "0x511",
                "Player-2",
                "0x548",
                115750,
                "Blinding Light",
                "0x2",
            ),
            dmg_hp_pos(
                99_000, "Player-0", "0x511", "Player-2", "0x548", 80_000, 100_000, 10_000,
            ),
        ],
        100_000,
    );
    let r_60000 = import_round("shelf-60000", &log_60000);
    let m_60000 = round_mistakes(&r_60000, false);
    assert!(
        m_60000.iter().any(|m| m.rule_slug == "cd.shelf"
            && m.spell.as_deref() == Some("Blinding Light")
            && m.tip.contains("estimated ready")),
        "60_000 ms must trigger cd.shelf on Blinding Light (90 s CD): mistakes={m_60000:?}, complete={}, active_ms={}, duration_ms={}, own={:?}, cds={:?}, slips={:?}",
        r_60000.complete,
        r_60000.active_ms,
        r_60000.duration_ms,
        r_60000.own,
        r_60000.cooldowns,
        r_60000.slips
    );

    // 3. Mortal Coil (6789, 45 s CD, entry 91452) on Affliction Warlock (265) alongside an Offense
    //    hold (Summon Darkglare 205180, 120 s CD): BOTH Control and Offense surface independently
    //    (Offense never shadows Control).
    let lock_players: &[PlayerSpec<'_>] = &[
        ("Player-0", 0, 265, &[91452], &[]),
        ("Player-1", 0, 105, &[], &[]),
        ("Player-2", 1, 71, &[], &[]),
        ("Player-3", 1, 256, &[], &[]),
    ];
    let log_both = build_arena_round(
        "2v2",
        lock_players,
        &[
            dmg_hp_pos(
                10_000, "Player-0", "0x511", "Player-2", "0x548", 90_000, 100_000, 10_000,
            ),
            // Mortal Coil cast at 70_000 (60_000 ms net idle)
            cast_success(
                70_000,
                "Player-0",
                "0x511",
                "Player-2",
                "0x548",
                6789,
                "Mortal Coil",
                "0x20",
            ),
            // Summon Darkglare (120 s CD) cast at 140_000 (130_000 ms idle >= 120 s CD)
            cast_success(
                140_000,
                "Player-0",
                "0x511",
                "Player-2",
                "0x548",
                205180,
                "Summon Darkglare",
                "0x20",
            ),
            dmg_hp_pos(
                150_000, "Player-0", "0x511", "Player-2", "0x548", 80_000, 100_000, 10_000,
            ),
        ],
        155_000,
    );
    let m_both = round_mistakes(&import_round("shelf-both", &log_both), false);
    let shelf_spells: Vec<Option<&str>> = m_both
        .iter()
        .filter(|m| m.rule_slug == "cd.shelf")
        .map(|m| m.spell.as_deref())
        .collect();
    assert!(
        shelf_spells.contains(&Some("Mortal Coil")),
        "Control hold Mortal Coil must not be shadowed by Offense hold: {shelf_spells:?}"
    );
    assert!(
        shelf_spells.contains(&Some("Summon Darkglare")),
        "Offense hold Summon Darkglare must also emit independently: {shelf_spells:?}"
    );
}

#[test]
fn t05_synthetic_trk_calm_burst_lookahead_and_root_guard() {
    // Explicitly synthetic-only: Sub Rogue owner (261) + Disc Priest ally (256) vs Arms War (71) + Resto Druid (105).
    let players: &[PlayerSpec<'_>] = &[
        ("Player-0", 0, 261, &[], &[]),
        ("Player-1", 0, 256, &[], &[]),
        ("Player-2", 1, 71, &[], &[]),
        ("Player-3", 1, 105, &[], &[]),
    ];

    // 0. Baseline positive control: without enemy burst, Medallion on Storm Bolt (132169) FIRES trk.calm.
    let log_calm_pos = build_arena_round(
        "2v2",
        players,
        &[
            dmg_hp_pos(
                10_000, "Player-2", "0x548", "Player-0", "0x511", 95_000, 100_000, 1_000,
            ),
            dmg_hp_pos(
                10_000, "Player-2", "0x548", "Player-1", "0x514", 95_000, 100_000, 1_000,
            ),
            aura_applied(
                10_200,
                "Player-2",
                "0x548",
                "Player-0",
                "0x511",
                132169,
                "Storm Bolt",
                "0x1",
                "DEBUFF",
            ),
            aura_removed(
                10_500,
                "Player-2",
                "0x548",
                "Player-0",
                "0x511",
                132169,
                "Storm Bolt",
                "0x1",
                "DEBUFF",
            ),
            cast_success(
                10_500,
                "Player-0",
                "0x511",
                "Player-0",
                "0x511",
                336126,
                "Gladiator's Medallion",
                "0x1",
            ),
        ],
        45_000,
    );
    assert!(
        round_mistakes(&import_round("trk-calm-pos", &log_calm_pos), false)
            .iter()
            .any(|m| m.rule_slug == "trk.calm"),
        "baseline calm trinket on Storm Bolt (132169) must fire trk.calm"
    );

    // 1. Enemy major burst (Avatar 107574) starts at +1_200 ms after Medallion -> SUPPRESSED by +1.5 s lookahead.
    let log_lookahead = build_arena_round(
        "2v2",
        players,
        &[
            dmg_hp_pos(
                10_000, "Player-2", "0x548", "Player-0", "0x511", 95_000, 100_000, 1_000,
            ),
            dmg_hp_pos(
                10_000, "Player-2", "0x548", "Player-1", "0x514", 95_000, 100_000, 1_000,
            ),
            aura_applied(
                10_200,
                "Player-2",
                "0x548",
                "Player-0",
                "0x511",
                132169,
                "Storm Bolt",
                "0x1",
                "DEBUFF",
            ),
            aura_removed(
                10_500,
                "Player-2",
                "0x548",
                "Player-0",
                "0x511",
                132169,
                "Storm Bolt",
                "0x1",
                "DEBUFF",
            ),
            cast_success(
                10_500,
                "Player-0",
                "0x511",
                "Player-0",
                "0x511",
                336126,
                "Gladiator's Medallion",
                "0x1",
            ),
            // Enemy Avatar (90 s CD offense) starts 1_200 ms later -> within +1_500 ms lookahead
            cast_success(
                11_700, "Player-2", "0x548", "Player-2", "0x548", 107574, "Avatar", "0x1",
            ),
            aura_applied(
                11_700, "Player-2", "0x548", "Player-2", "0x548", 107574, "Avatar", "0x1", "BUFF",
            ),
        ],
        45_000,
    );
    let m_look = round_mistakes(&import_round("trk-lookahead", &log_lookahead), false);
    assert!(
        !m_look.iter().any(|m| m.rule_slug == "trk.calm"),
        "+1.5 s incoming enemy major burst must suppress trk.calm: {m_look:?}"
    );

    // 2. Bare Root (Entangling Roots 339) removal -> SUPPRESSED (0 trk.calm).
    let log_root = build_arena_round(
        "2v2",
        players,
        &[
            dmg_hp_pos(
                10_000, "Player-2", "0x548", "Player-0", "0x511", 95_000, 100_000, 1_000,
            ),
            dmg_hp_pos(
                10_000, "Player-2", "0x548", "Player-1", "0x514", 95_000, 100_000, 1_000,
            ),
            aura_applied(
                10_200,
                "Player-3",
                "0x548",
                "Player-0",
                "0x511",
                339,
                "Entangling Roots",
                "0x8",
                "DEBUFF",
            ),
            aura_removed(
                10_500,
                "Player-3",
                "0x548",
                "Player-0",
                "0x511",
                339,
                "Entangling Roots",
                "0x8",
                "DEBUFF",
            ),
            cast_success(
                10_500,
                "Player-0",
                "0x511",
                "Player-0",
                "0x511",
                336126,
                "Gladiator's Medallion",
                "0x1",
            ),
        ],
        45_000,
    );
    assert!(
        !round_mistakes(&import_round("trk-root", &log_root), false)
            .iter()
            .any(|m| m.rule_slug == "trk.calm"),
        "bare Root removal must not trigger trk.calm"
    );
}

#[test]
fn t05_synthetic_sav_redline_three_mage_barriers_exhilaration_rally_and_exclusions() {
    // Explicitly synthetic-only: test all 3 Mage Barriers (trigger + near-miss when on CD/active),
    // Exhilaration (109304) & Rallying Cry (97462) D2 regressions, and Alter Time / Serenity exclusions.
    let run_redline = |tag: &str, owner_spec: u32, extra_events: &[String]| -> Vec<RoundMistake> {
        let players: &[PlayerSpec<'_>] = &[
            ("Player-0", 0, owner_spec, &[], &[]),
            ("Player-1", 0, 256, &[], &[]),
            ("Player-2", 1, 71, &[], &[]),
            ("Player-3", 1, 105, &[], &[]),
        ];
        let mut body = vec![
            dmg_hp_pos(
                10_000, "Player-2", "0x548", "Player-0", "0x511", 30_000, 100_000, 20_000,
            ),
            dmg_hp_pos(
                11_000, "Player-2", "0x548", "Player-0", "0x511", 28_000, 100_000, 15_000,
            ),
            dmg_hp_pos(
                12_000, "Player-2", "0x548", "Player-0", "0x511", 26_000, 100_000, 15_000,
            ),
            dmg_hp_pos(
                13_500, "Player-2", "0x548", "Player-0", "0x511", 80_000, 100_000, 1_000,
            ),
        ];
        body.extend(extra_events.iter().cloned());
        body.sort(); // keep chronological if extra events are earlier
        let log = build_arena_round("2v2", players, &body, 45_000);
        round_mistakes(&import_round(tag, &log), false)
            .into_iter()
            .filter(|m| m.rule_slug == "sav.redline")
            .collect()
    };

    // Put major D2 save (Mirror Image 55342) on CD before t=10_000 so each spec's Barrier is evaluated.
    let mirror_on_cd = cast_success(
        2_000,
        "Player-0",
        "0x511",
        "Player-0",
        "0x511",
        55342,
        "Mirror Image",
        "0x40",
    );
    let greater_invis_on_cd = cast_success(
        2_100,
        "Player-0",
        "0x511",
        "Player-0",
        "0x511",
        110959,
        "Greater Invisibility",
        "0x40",
    );

    for (spec_id, barrier_id, barrier_name) in [
        (64u32, 11426u32, "Ice Barrier"),
        (63u32, 235313u32, "Blazing Barrier"),
        (62u32, 235450u32, "Prismatic Barrier"),
    ] {
        // Trigger when Barrier is ready
        let m = run_redline(
            &format!("redline-mage-{spec_id}"),
            spec_id,
            &[mirror_on_cd.clone(), greater_invis_on_cd.clone()],
        );
        assert_eq!(
            m.len(),
            1,
            "expected 1 sav.redline for {barrier_name}: {m:?}"
        );
        assert_eq!(m[0].spell.as_deref(), Some(barrier_name));
        assert_eq!(m[0].confidence, "Medium");

        // Near-miss: Barrier cast at t=5_000 (on 25 s CD) -> Alter Time (342245) must NOT trigger sav.redline!
        let barrier_on_cd = cast_success(
            5_000,
            "Player-0",
            "0x511",
            "Player-0",
            "0x511",
            barrier_id,
            barrier_name,
            "0x10",
        );
        let m_cd = run_redline(
            &format!("redline-mage-cd-{spec_id}"),
            spec_id,
            &[
                mirror_on_cd.clone(),
                greater_invis_on_cd.clone(),
                barrier_on_cd,
            ],
        );
        assert!(
            m_cd.is_empty(),
            "{barrier_name} on CD must suppress sav.redline (Alter Time 342245 excluded): {m_cd:?}"
        );
    }

    // D2 regressions: Hunter Exhilaration (109304) and Warrior Rallying Cry (97462).
    // Survival/MM Hunter (254) with Survival of the Fittest (264735) on CD -> Exhilaration ready.
    let m_hunt = run_redline(
        "redline-exhilaration",
        254,
        &[cast_success(
            2_000,
            "Player-0",
            "0x511",
            "Player-0",
            "0x511",
            264735,
            "Survival of the Fittest",
            "0x1",
        )],
    );
    assert!(
        m_hunt
            .iter()
            .any(|m| m.spell.as_deref() == Some("Exhilaration")),
        "Exhilaration D2 regression failed: {m_hunt:?}"
    );

    // Arms Warrior (71) with Rallying Cry talent entry 112188 and Die by the Sword (118038) on CD -> Rallying Cry ready.
    let war_players: &[PlayerSpec<'_>] = &[
        ("Player-0", 0, 71, &[112188], &[]),
        ("Player-1", 0, 256, &[], &[]),
        ("Player-2", 1, 71, &[], &[]),
        ("Player-3", 1, 105, &[], &[]),
    ];
    let log_war = build_arena_round(
        "2v2",
        war_players,
        &[
            cast_success(
                2_000,
                "Player-0",
                "0x511",
                "Player-0",
                "0x511",
                118038,
                "Die by the Sword",
                "0x1",
            ),
            dmg_hp_pos(
                10_000, "Player-2", "0x548", "Player-0", "0x511", 30_000, 100_000, 20_000,
            ),
            dmg_hp_pos(
                11_000, "Player-2", "0x548", "Player-0", "0x511", 28_000, 100_000, 15_000,
            ),
            dmg_hp_pos(
                12_000, "Player-2", "0x548", "Player-0", "0x511", 26_000, 100_000, 15_000,
            ),
            dmg_hp_pos(
                13_500, "Player-2", "0x548", "Player-0", "0x511", 80_000, 100_000, 1_000,
            ),
        ],
        45_000,
    );
    let m_war: Vec<_> = round_mistakes(&import_round("redline-rally", &log_war), false)
        .into_iter()
        .filter(|m| m.rule_slug == "sav.redline")
        .collect();
    assert!(
        m_war
            .iter()
            .any(|m| m.spell.as_deref() == Some("Rallying Cry")),
        "Rallying Cry D2 regression failed: {m_war:?}"
    );

    // Holy Priest (257) with Desperate Prayer (19236) & Guardian Spirit (47788) on CD ->
    // Holy Word: Serenity (2050) is explicitly EXCLUDED from sav.redline.
    let m_hpriest = run_redline(
        "redline-serenity-excluded",
        257,
        &[
            cast_success(
                2_000,
                "Player-0",
                "0x511",
                "Player-0",
                "0x511",
                19236,
                "Desperate Prayer",
                "0x2",
            ),
            cast_success(
                2_100,
                "Player-0",
                "0x511",
                "Player-0",
                "0x511",
                47788,
                "Guardian Spirit",
                "0x2",
            ),
        ],
    );
    assert!(
        !m_hpriest
            .iter()
            .any(|m| m.spell.as_deref() == Some("Holy Word: Serenity")),
        "Holy Word: Serenity (2050) must be excluded from sav.redline: {m_hpriest:?}"
    );
}

#[test]
fn t05_synthetic_sav_avoid_cc_four_counterplays_stale_hp_and_zero_burst_clause() {
    // Explicitly synthetic-only healer-owner fixtures for all 4 counterplays.
    // 1. Phase Shift (Disc Priest 256, PvP 408557 + Fade 586) on Polymorph (1.5 s cast) while ally at 65% HP.
    let disc_players: &[PlayerSpec<'_>] = &[
        ("Player-0", 0, 256, &[], &[408557]),
        ("Player-1", 0, 71, &[], &[]),
        ("Player-2", 1, 64, &[], &[]),
        ("Player-3", 1, 105, &[], &[]),
    ];
    let log_phase = build_arena_round(
        "2v2",
        disc_players,
        &[
            dmg_hp_pos(
                11_000, "Player-2", "0x548", "Player-1", "0x514", 65_000, 100_000, 10_000,
            ),
            cast_start(10_000, "Player-2", "0x548", 118, "Polymorph", "0x40"),
            aura_applied(
                11_500,
                "Player-2",
                "0x548",
                "Player-0",
                "0x511",
                118,
                "Polymorph",
                "0x40",
                "DEBUFF",
            ),
            aura_removed(
                17_500,
                "Player-2",
                "0x548",
                "Player-0",
                "0x511",
                118,
                "Polymorph",
                "0x40",
                "DEBUFF",
            ),
        ],
        45_000,
    );
    let m_phase: Vec<_> = round_mistakes(&import_round("avoid-phase", &log_phase), false)
        .into_iter()
        .filter(|m| m.rule_slug == "sav.avoid_cc")
        .collect();
    assert_eq!(
        m_phase.len(),
        1,
        "expected 1 sav.avoid_cc for Phase Shift: {m_phase:?}"
    );
    assert_eq!(m_phase[0].impact, MistakeImpact::Opportunity);
    assert_eq!(m_phase[0].confidence, "Low");
    assert_eq!(m_phase[0].short_tag, "AVOID CC");
    assert_eq!(m_phase[0].spell.as_deref(), Some("Phase Shift"));
    assert!(m_phase[0].target.is_none());
    assert_eq!(
        m_phase[0].tip,
        "Polymorph finished on you while Arms Warrior was below 75% HP -> press Phase Shift late in the cast window before Polymorph lands."
    );

    // 2. Zero trigger on enemy burst alone when ally HP is >= 75% (85% HP + enemy Avatar active)!
    let log_burst_only = build_arena_round(
        "2v2",
        disc_players,
        &[
            cast_success(
                9_500,
                "Player-2",
                "0x548",
                "Player-2",
                "0x548",
                190319,
                "Combustion",
                "0x4",
            ),
            dmg_hp_pos(
                11_000, "Player-2", "0x548", "Player-1", "0x514", 85_000, 100_000, 5_000,
            ),
            cast_start(10_000, "Player-2", "0x548", 118, "Polymorph", "0x40"),
            aura_applied(
                11_500,
                "Player-2",
                "0x548",
                "Player-0",
                "0x511",
                118,
                "Polymorph",
                "0x40",
                "DEBUFF",
            ),
            aura_removed(
                17_500,
                "Player-2",
                "0x548",
                "Player-0",
                "0x511",
                118,
                "Polymorph",
                "0x40",
                "DEBUFF",
            ),
        ],
        45_000,
    );
    assert!(
        !round_mistakes(&import_round("avoid-burst-only", &log_burst_only), false)
            .iter()
            .any(|m| m.rule_slug == "sav.avoid_cc"),
        "sav.avoid_cc must NOT fire on enemy burst alone when ally >= 75% HP"
    );

    // 3. Stale ally HP (> 2_000 ms old: sample at 8_000, CC lands at 11_500) -> fails closed (0).
    let log_stale_hp = build_arena_round(
        "2v2",
        disc_players,
        &[
            dmg_hp_pos(
                8_000, "Player-2", "0x548", "Player-1", "0x514", 50_000, 100_000, 10_000,
            ),
            cast_start(10_000, "Player-2", "0x548", 118, "Polymorph", "0x40"),
            aura_applied(
                11_500,
                "Player-2",
                "0x548",
                "Player-0",
                "0x511",
                118,
                "Polymorph",
                "0x40",
                "DEBUFF",
            ),
            aura_removed(
                17_500,
                "Player-2",
                "0x548",
                "Player-0",
                "0x511",
                118,
                "Polymorph",
                "0x40",
                "DEBUFF",
            ),
        ],
        45_000,
    );
    assert!(
        !round_mistakes(&import_round("avoid-stale-hp", &log_stale_hp), false)
            .iter()
            .any(|m| m.rule_slug == "sav.avoid_cc"),
        "stale ally HP (> 2_000 ms) must fail closed"
    );

    // 4. Grounding Totem (Resto Shaman 264, PvP 204336) on Magic CC (Polymorph) -> fires!
    let rsham_players: &[PlayerSpec<'_>] = &[
        ("Player-0", 0, 264, &[], &[204336]),
        ("Player-1", 0, 71, &[], &[]),
        ("Player-2", 1, 64, &[], &[]),
        ("Player-3", 1, 105, &[], &[]),
    ];
    let log_grounding = build_arena_round(
        "2v2",
        rsham_players,
        &[
            dmg_hp_pos(
                11_000, "Player-2", "0x548", "Player-1", "0x514", 60_000, 100_000, 10_000,
            ),
            cast_start(10_000, "Player-2", "0x548", 118, "Polymorph", "0x40"),
            aura_applied(
                11_500,
                "Player-2",
                "0x548",
                "Player-0",
                "0x511",
                118,
                "Polymorph",
                "0x40",
                "DEBUFF",
            ),
            aura_removed(
                17_500,
                "Player-2",
                "0x548",
                "Player-0",
                "0x511",
                118,
                "Polymorph",
                "0x40",
                "DEBUFF",
            ),
        ],
        45_000,
    );
    assert!(
        round_mistakes(&import_round("avoid-grounding", &log_grounding), false)
            .iter()
            .any(|m| m.rule_slug == "sav.avoid_cc" && m.spell.as_deref() == Some("Grounding Totem")),
        "expected Grounding Totem sav.avoid_cc"
    );

    // 5. Holy Ward (Holy Priest 257, PvP 213610) -> fires when aura not active, suppressed when active.
    let hpriest_players: &[PlayerSpec<'_>] = &[
        ("Player-0", 0, 257, &[], &[213610]),
        ("Player-1", 0, 71, &[], &[]),
        ("Player-2", 1, 64, &[], &[]),
        ("Player-3", 1, 105, &[], &[]),
    ];
    let log_hward = build_arena_round(
        "2v2",
        hpriest_players,
        &[
            dmg_hp_pos(
                11_000, "Player-2", "0x548", "Player-1", "0x514", 60_000, 100_000, 10_000,
            ),
            cast_start(10_000, "Player-2", "0x548", 118, "Polymorph", "0x40"),
            aura_applied(
                11_500,
                "Player-2",
                "0x548",
                "Player-0",
                "0x511",
                118,
                "Polymorph",
                "0x40",
                "DEBUFF",
            ),
            aura_removed(
                17_500,
                "Player-2",
                "0x548",
                "Player-0",
                "0x511",
                118,
                "Polymorph",
                "0x40",
                "DEBUFF",
            ),
        ],
        45_000,
    );
    assert!(
        round_mistakes(&import_round("avoid-hward", &log_hward), false)
            .iter()
            .any(|m| m.rule_slug == "sav.avoid_cc" && m.spell.as_deref() == Some("Holy Ward")),
        "expected Holy Ward sav.avoid_cc"
    );

    // 6. Nullifying Shroud (Preservation Evoker 1468, PvP 378464): requires cast >= 1_500 ms AND ready >= 2_000 ms prior.
    let pevoker_players: &[PlayerSpec<'_>] = &[
        ("Player-0", 0, 1468, &[], &[378464]),
        ("Player-1", 0, 71, &[], &[]),
        ("Player-2", 1, 64, &[], &[]),
        ("Player-3", 1, 105, &[], &[]),
    ];
    // Cast window 1_400 ms (< 1_500 ms) -> suppressed
    let log_shroud_short = build_arena_round(
        "2v2",
        pevoker_players,
        &[
            dmg_hp_pos(
                11_000, "Player-2", "0x548", "Player-1", "0x514", 60_000, 100_000, 10_000,
            ),
            cast_start(10_100, "Player-2", "0x548", 118, "Polymorph", "0x40"),
            aura_applied(
                11_500,
                "Player-2",
                "0x548",
                "Player-0",
                "0x511",
                118,
                "Polymorph",
                "0x40",
                "DEBUFF",
            ),
            aura_removed(
                17_500,
                "Player-2",
                "0x548",
                "Player-0",
                "0x511",
                118,
                "Polymorph",
                "0x40",
                "DEBUFF",
            ),
        ],
        45_000,
    );
    assert!(
        !round_mistakes(
            &import_round("avoid-shroud-short", &log_shroud_short),
            false
        )
        .iter()
        .any(|m| m.rule_slug == "sav.avoid_cc"),
        "Nullifying Shroud must require >= 1_500 ms cast window"
    );
    // Cast window 1_500 ms -> fires
    let log_shroud_ok = build_arena_round(
        "2v2",
        pevoker_players,
        &[
            dmg_hp_pos(
                11_000, "Player-2", "0x548", "Player-1", "0x514", 60_000, 100_000, 10_000,
            ),
            cast_start(10_000, "Player-2", "0x548", 118, "Polymorph", "0x40"),
            aura_applied(
                11_500,
                "Player-2",
                "0x548",
                "Player-0",
                "0x511",
                118,
                "Polymorph",
                "0x40",
                "DEBUFF",
            ),
            aura_removed(
                17_500,
                "Player-2",
                "0x548",
                "Player-0",
                "0x511",
                118,
                "Polymorph",
                "0x40",
                "DEBUFF",
            ),
        ],
        45_000,
    );
    assert!(
        round_mistakes(&import_round("avoid-shroud-ok", &log_shroud_ok), false)
            .iter()
            .any(|m| m.rule_slug == "sav.avoid_cc"
                && m.spell.as_deref() == Some("Nullifying Shroud")),
        "expected Nullifying Shroud sav.avoid_cc on 1_500 ms cast"
    );

    // F4: Healer-only guard: Shadow Priest (DPS spec 258, NOT a healer) with PvP 408557 -> 0 sav.avoid_cc!
    let spriest_players: &[PlayerSpec<'_>] = &[
        ("Player-0", 0, 258, &[], &[408557]),
        ("Player-1", 0, 71, &[], &[]),
        ("Player-2", 1, 64, &[], &[]),
        ("Player-3", 1, 105, &[], &[]),
    ];
    let log_non_healer = build_arena_round(
        "2v2",
        spriest_players,
        &[
            dmg_hp_pos(
                11_000, "Player-2", "0x548", "Player-1", "0x514", 55_000, 100_000, 10_000,
            ),
            cast_start(10_000, "Player-2", "0x548", 118, "Polymorph", "0x40"),
            aura_applied(
                11_500,
                "Player-2",
                "0x548",
                "Player-0",
                "0x511",
                118,
                "Polymorph",
                "0x40",
                "DEBUFF",
            ),
            aura_removed(
                17_500,
                "Player-2",
                "0x548",
                "Player-0",
                "0x511",
                118,
                "Polymorph",
                "0x40",
                "DEBUFF",
            ),
        ],
        45_000,
    );
    assert!(
        !round_mistakes(&import_round("f4-avoid-non-healer", &log_non_healer), false)
            .iter()
            .any(|m| m.rule_slug == "sav.avoid_cc"),
        "F4: sav.avoid_cc healer-only guard must suppress DPS Shadow Priest"
    );

    // F4: Exact 75% boundary: ally at exactly 75_000 / 100_000 (75%) -> 0; at 74_999 / 100_000 -> 1.
    let log_75_exact = build_arena_round(
        "2v2",
        disc_players,
        &[
            dmg_hp_pos(
                11_000, "Player-2", "0x548", "Player-1", "0x514", 75_000, 100_000, 5_000,
            ),
            cast_start(10_000, "Player-2", "0x548", 118, "Polymorph", "0x40"),
            aura_applied(
                11_500,
                "Player-2",
                "0x548",
                "Player-0",
                "0x511",
                118,
                "Polymorph",
                "0x40",
                "DEBUFF",
            ),
            aura_removed(
                17_500,
                "Player-2",
                "0x548",
                "Player-0",
                "0x511",
                118,
                "Polymorph",
                "0x40",
                "DEBUFF",
            ),
        ],
        45_000,
    );
    assert!(
        !round_mistakes(&import_round("f4-avoid-75-exact", &log_75_exact), false)
            .iter()
            .any(|m| m.rule_slug == "sav.avoid_cc"),
        "F4: ally at exactly 75% HP must NOT fire sav.avoid_cc (strictly < 75%)"
    );
    let log_74999 = build_arena_round(
        "2v2",
        disc_players,
        &[
            dmg_hp_pos(
                11_000, "Player-2", "0x548", "Player-1", "0x514", 74_999, 100_000, 5_000,
            ),
            cast_start(10_000, "Player-2", "0x548", 118, "Polymorph", "0x40"),
            aura_applied(
                11_500,
                "Player-2",
                "0x548",
                "Player-0",
                "0x511",
                118,
                "Polymorph",
                "0x40",
                "DEBUFF",
            ),
            aura_removed(
                17_500,
                "Player-2",
                "0x548",
                "Player-0",
                "0x511",
                118,
                "Polymorph",
                "0x40",
                "DEBUFF",
            ),
        ],
        45_000,
    );
    assert!(
        round_mistakes(&import_round("f4-avoid-74999", &log_74999), false)
            .iter()
            .any(|m| m.rule_slug == "sav.avoid_cc"),
        "F4: ally at 74_999/100_000 (< 75% HP) MUST fire sav.avoid_cc"
    );
}

#[test]
fn r4_deferred_channel_kicks_same_ms_recast_cc_precognition_and_supported_kicks() {
    let players: &[PlayerSpec<'_>] = &[
        ("Player-0", 0, 261, &[], &[]), // Owner Sub Rogue
        ("Player-1", 0, 71, &[], &[]),  // Ally Arms Warrior
        ("Player-2", 0, 105, &[], &[]), // Ally Resto Druid
        ("Player-3", 1, 256, &[], &[]), // Enemy Disc Priest (Penance 47540)
        ("Player-4", 1, 258, &[], &[]), // Enemy Shadow Priest (Void Torrent 263165)
        ("Player-5", 1, 63, &[], &[]),  // Enemy Fire Mage
    ];

    // 1. Audit exact R1 same-ms recast: Penance at 10_000, Kick at 10_682, same-source Penance
    //    recast at 10_682, bolt 47666 at 10_900 -> Unknown, neutral reason, 0 kick.miss!
    let log_recast = build_arena_round(
        "3v3",
        players,
        &[
            cast_success(
                10_000, "Player-3", "0x548", "Player-5", "0x548", 47540, "Penance", "0x2",
            ),
            cast_success(
                10_682, "Player-0", "0x511", "Player-3", "0x548", 1766, "Kick", "0x1",
            ),
            cast_success(
                10_682, "Player-3", "0x548", "Player-5", "0x548", 47540, "Penance", "0x2",
            ),
            spell_damage(
                10_900, "Player-3", "0x548", "Player-0", "0x511", 47666, "Penance", "0x2", 90_000,
                100_000, 10.0, 10.0, 5_000,
            ),
        ],
        45_000,
    );
    let r_rec = import_round("r4-same-ms-recast", &log_recast);
    assert_eq!(r_rec.kicks.len(), 1);
    assert_eq!(r_rec.kicks[0].resolved_outcome(), KickOutcome::Unknown);
    assert_eq!(r_rec.kicks[0].reason, "No interrupt logged.");
    assert!(
        round_mistakes(&r_rec, false)
            .iter()
            .all(|m| m.rule_slug != "kick.miss"),
        "Audit R1 same-ms recast must emit 0 kick.miss cards"
    );

    // 2. Audit exact R1 same-ms Storm Bolt CC: Penance at 10_000, Kick at 10_682, Storm Bolt aura
    //    at 10_682, bolt 47666 at 10_900 -> Unknown, neutral reason, 0 kick.miss!
    let log_cc = build_arena_round(
        "3v3",
        players,
        &[
            cast_success(
                10_000, "Player-3", "0x548", "Player-5", "0x548", 47540, "Penance", "0x2",
            ),
            cast_success(
                10_682, "Player-0", "0x511", "Player-3", "0x548", 1766, "Kick", "0x1",
            ),
            aura_applied(
                10_682,
                "Player-1",
                "0x512",
                "Player-3",
                "0x548",
                132169,
                "Storm Bolt",
                "0x1",
                "DEBUFF",
            ),
            spell_damage(
                10_900, "Player-3", "0x548", "Player-0", "0x511", 47666, "Penance", "0x2", 90_000,
                100_000, 10.0, 10.0, 5_000,
            ),
        ],
        45_000,
    );
    let r_cc = import_round("r4-same-ms-cc", &log_cc);
    assert_eq!(r_cc.kicks.len(), 1);
    assert_eq!(r_cc.kicks[0].resolved_outcome(), KickOutcome::Unknown);
    assert_eq!(r_cc.kicks[0].reason, "No interrupt logged.");
    assert!(
        round_mistakes(&r_cc, false)
            .iter()
            .all(|m| m.rule_slug != "kick.miss"),
        "Audit R1 same-ms Storm Bolt must emit 0 kick.miss cards"
    );

    // 3. Deferred channel coaching: both unproven and post-kick-bolt Penance & Void Torrent emit
    //    0 kick.miss cards (never falling through to NoRecentCast), with neutral observational text.
    let log_deferred = build_arena_round(
        "3v3",
        players,
        &[
            // Unproven Penance
            cast_success(
                10_000, "Player-3", "0x548", "Player-5", "0x548", 47540, "Penance", "0x2",
            ),
            cast_success(
                10_800, "Player-0", "0x511", "Player-3", "0x548", 1766, "Kick", "0x1",
            ),
            // Post-kick-bolt Penance
            cast_success(
                25_000, "Player-3", "0x548", "Player-5", "0x548", 47540, "Penance", "0x2",
            ),
            cast_success(
                25_800, "Player-0", "0x511", "Player-3", "0x548", 1766, "Kick", "0x1",
            ),
            spell_damage(
                26_050, "Player-3", "0x548", "Player-0", "0x511", 47666, "Penance", "0x2", 85_000,
                100_000, 10.0, 10.0, 5_000,
            ),
            // Post-kick-tick Void Torrent
            cast_success(
                40_000,
                "Player-4",
                "0x548",
                "Player-0",
                "0x511",
                263165,
                "Void Torrent",
                "0x20",
            ),
            cast_success(
                40_800, "Player-0", "0x511", "Player-4", "0x548", 1766, "Kick", "0x1",
            ),
            format!(
                "{}  SPELL_PERIODIC_DAMAGE,Player-4,\"SP\",0x548,0x0,Player-0,\"Rog\",0x511,0x0,263165,\"Void Torrent\",0x20,Player-0,0000000000000000,80000,100000,0,0,0,0,0,0,0,0,0,0,10.0,10.0,2167,0.0,100,4000,4000,-1,32,0,0,0,nil,nil,nil,ST",
                ts(41_050)
            ),
        ],
        65_000,
    );
    let r_def = import_round("r4-deferred-channels", &log_deferred);
    assert_eq!(r_def.kicks.len(), 3);
    for (idx, k) in r_def.kicks.iter().enumerate() {
        assert_eq!(k.resolved_outcome(), KickOutcome::Unknown, "kick #{idx}");
        assert_eq!(k.reason, "No interrupt logged.");
    }
    assert!(
        round_mistakes(&r_def, false)
            .iter()
            .all(|m| m.rule_slug != "kick.miss")
    );

    // 4. Factual Precognition on a channel -> KickOutcome::NoInterrupt + precognition=true,
    //    factual Precognition tip only, zero channel claim!
    let log_preco = build_arena_round(
        "3v3",
        players,
        &[
            cast_success(
                10_000, "Player-3", "0x548", "Player-5", "0x548", 47540, "Penance", "0x2",
            ),
            cast_success(
                10_800, "Player-0", "0x511", "Player-3", "0x548", 1766, "Kick", "0x1",
            ),
            aura_applied(
                10_805,
                "Player-3",
                "0x548",
                "Player-3",
                "0x548",
                377362,
                "Precognition",
                "0x1",
                "BUFF",
            ),
        ],
        45_000,
    );
    let r_preco = import_round("r4-channel-precognition", &log_preco);
    assert_eq!(
        r_preco.kicks[0].resolved_outcome(),
        KickOutcome::NoInterrupt
    );
    assert!(r_preco.kicks[0].precognition);
    let preco_km: Vec<_> = round_mistakes(&r_preco, false)
        .into_iter()
        .filter(|m| m.rule_slug == "kick.miss")
        .collect();
    assert_eq!(preco_km.len(), 1);
    assert!(preco_km[0].tip.contains("Precognition"));
    assert!(!preco_km[0].tip.contains("Penance"));

    // 5. Supported positive controls preserved: confirmed SPELL_INTERRUPT, TeammateFirst,
    //    Late hard-cast kick, StoppedCast, CastActiveNoInterrupt, and NoRecentCast.
    let log_supported = build_arena_round(
        "3v3",
        players,
        &[
            // Confirmed interrupt on Penance -> Interrupted (landed=true, 0 mistake)
            cast_success(
                8_000, "Player-3", "0x548", "Player-5", "0x548", 47540, "Penance", "0x2",
            ),
            cast_success(
                8_400, "Player-0", "0x511", "Player-3", "0x548", 1766, "Kick", "0x1",
            ),
            format!(
                "{}  SPELL_INTERRUPT,Player-0,\"Rog\",0x511,0x0,Player-3,\"Disc\",0x548,0x0,1766,\"Kick\",0x1,47540,\"Penance\",0x2",
                ts(8_400)
            ),
            // TeammateFirst -> excluded from kick.miss
            cast_start(15_000, "Player-5", "0x548", 118, "Polymorph", "0x40"),
            format!(
                "{}  SPELL_INTERRUPT,Player-1,\"War\",0x512,0x0,Player-5,\"Mage\",0x548,0x0,6552,\"Pummel\",0x1,118,\"Polymorph\",0x40",
                ts(15_800)
            ),
            cast_success(
                16_000, "Player-0", "0x511", "Player-5", "0x548", 1766, "Kick", "0x1",
            ),
            // Late hard-cast -> promoted kick.miss
            cast_start(35_000, "Player-5", "0x548", 118, "Polymorph", "0x40"),
            cast_success(
                36_500,
                "Player-5",
                "0x548",
                "Player-1",
                "0x512",
                118,
                "Polymorph",
                "0x40",
            ),
            cast_success(
                36_650, "Player-0", "0x511", "Player-5", "0x548", 1766, "Kick", "0x1",
            ),
            // NoRecentCast on Player-4 (no cast in prior 5 s) -> promoted kick.miss
            cast_success(
                52_000, "Player-0", "0x511", "Player-4", "0x548", 1766, "Kick", "0x1",
            ),
        ],
        65_000,
    );
    let r_sup = import_round("r4-supported-kicks", &log_supported);
    assert_eq!(r_sup.kicks.len(), 4);
    assert!(r_sup.kicks[0].landed);
    assert_eq!(
        r_sup.kicks[0].resolved_outcome(),
        KickOutcome::Interrupted {
            spell: "Penance".into()
        }
    );
    assert_eq!(
        r_sup.kicks[1].resolved_outcome(),
        KickOutcome::TeammateFirst
    );
    assert_eq!(
        r_sup.kicks[2].resolved_outcome(),
        KickOutcome::Late {
            spell: "Polymorph".into(),
            late_ms: 150
        }
    );
    assert_eq!(r_sup.kicks[3].resolved_outcome(), KickOutcome::NoRecentCast);
    let sup_km: Vec<_> = round_mistakes(&r_sup, false)
        .into_iter()
        .filter(|m| m.rule_slug == "kick.miss")
        .collect();
    assert_eq!(
        sup_km.len(),
        2,
        "Only Late + NoRecentCast promote: {sup_km:?}"
    );
}
