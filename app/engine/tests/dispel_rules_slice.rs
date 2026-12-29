//! Ticket 04 vertical-slice tests: Dispel & Sanctuary Split with Curse Ledger (`clr.*`).
//!
//! NOTE (Honest Coverage — C4): All fixtures in this file are explicitly **synthetic-only**
//! because 0 local 12.1.7 owner-POV logs exist for healer-owner, DPS-decurser-owner, or
//! Retribution-Paladin-owner matches. Every `clr.*` rule carries `live_verified = false`
//! (`"SYNTHETIC"` indicator in Settings) until live owner-POV logs confirm positive detections.

use engine::{MistakeImpact, RoundMistake, import, round_mistakes};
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
    let dir = std::env::temp_dir().join(format!("nem-t04-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn import_mistakes(tag: &str, log: &str) -> Vec<RoundMistake> {
    let dir = temp_dir(tag);
    let log_path = dir.join("WoWCombatLog-t04.txt");
    let db = dir.join("coach.sqlite");
    fs::write(&log_path, log).unwrap();
    let rep = import(&log_path, &db).unwrap();
    assert_eq!(
        rep.matches.len(),
        1,
        "fixture {tag} must import 1 match; warnings={:?}",
        rep.warnings
    );
    let out = round_mistakes(&rep.matches[0].rounds[0], false);
    let _ = fs::remove_dir_all(&dir);
    out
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
        "12/28/2026 19:00:00.500-8  COMBATANT_INFO,{guid},{team},{}{spec},[{talent_str}],{pvp_str},[(270605,528,(),(),())],[]",
        "0,".repeat(22)
    )
}

fn build_arena_round(
    build: &str,
    bracket: &str,
    players: &[PlayerSpec<'_>],
    body: &[String],
    end_sec: u32,
) -> String {
    let mut lines = vec![
        format!(
            "12/28/2026 19:00:00.000-8  COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,{build},PROJECT_ID,1"
        ),
        format!("12/28/2026 19:00:00.100-8  ARENA_MATCH_START,2563,33,{bracket},1"),
    ];
    for &(guid, team, spec, entries, pvp) in players {
        lines.push(combatant(guid, team, spec, entries, pvp));
    }
    // Establish Player-0 as local POV (0x511) cleanly at t=1.0s.
    lines.push(format!(
        "{}  SPELL_CAST_SUCCESS,Player-0,\"Owner\",0x511,0x0,Player-0,\"Owner\",0x511,0x0,17,\"Power Word: Shield\",0x2",
        ts(1_000)
    ));
    lines.extend(body.iter().cloned());
    lines.push(format!(
        "{}  ARENA_MATCH_END,0,{end_sec},2000,2000",
        ts(end_sec * 1_000)
    ));
    lines.join("\r\n")
}

#[allow(clippy::too_many_arguments)]
fn hp_pos_event(
    at_ms: u32,
    src: &str,
    src_name: &str,
    dst: &str,
    dst_name: &str,
    cur_hp: u32,
    max_hp: u32,
    x: f32,
    y: f32,
) -> String {
    format!(
        "{}  SPELL_DAMAGE,{src},\"{src_name}\",0x548,0x0,{dst},\"{dst_name}\",0x514,0x0,116,\"Frostbolt\",0x10,{dst},0000000000000000,{cur_hp},{max_hp},0,0,0,0,0,0,0,0,0,0,{x:.2},{y:.2},2563,0.0,100,1000,-1,16,0,0,0,nil,nil,nil",
        ts(at_ms)
    )
}

fn aura_applied(at_ms: u32, src: &str, dst: &str, id: u32, name: &str, school: &str) -> String {
    format!(
        "{}  SPELL_AURA_APPLIED,{src},\"Src\",0x548,0x0,{dst},\"Dst\",0x514,0x0,{id},\"{name}\",{school},DEBUFF",
        ts(at_ms)
    )
}

fn aura_removed(at_ms: u32, src: &str, dst: &str, id: u32, name: &str, school: &str) -> String {
    format!(
        "{}  SPELL_AURA_REMOVED,{src},\"Src\",0x548,0x0,{dst},\"Dst\",0x514,0x0,{id},\"{name}\",{school},DEBUFF",
        ts(at_ms)
    )
}

fn cast_success(at_ms: u32, src: &str, dst: &str, id: u32, name: &str, school: &str) -> String {
    format!(
        "{}  SPELL_CAST_SUCCESS,{src},\"Src\",0x511,0x0,{dst},\"Dst\",0x514,0x0,{id},\"{name}\",{school},{src},0000000000000000,100000,100000,0,0,0,0,0,0,0,0.00,0.00,2563,0.0,100",
        ts(at_ms)
    )
}

fn spell_dispel(
    at_ms: u32,
    src: &str,
    dst: &str,
    dispel_id: u32,
    dispel_name: &str,
    removed_id: u32,
    removed_name: &str,
) -> String {
    format!(
        "{}  SPELL_DISPEL,{src},\"Src\",0x511,0x0,{dst},\"Dst\",0x514,0x0,{dispel_id},\"{dispel_name}\",0x2,{removed_id},\"{removed_name}\",0x8,DEBUFF",
        ts(at_ms)
    )
}

fn cast_failed(at_ms: u32, src: &str, id: u32, name: &str, reason: &str) -> String {
    format!(
        "{}  SPELL_CAST_FAILED,{src},\"Src\",0x511,0x0,0000000000000000,nil,0x80000000,0x80000000,{id},\"{name}\",0x2,\"{reason}\"",
        ts(at_ms)
    )
}

#[test]
fn t04_synthetic_healer_magic_dispels_and_hex_zero_double_fire() {
    // Synthetic Resto Druid owner (spec 105, Nature's Cure 88423 = Magic+Curse+Poison)
    // Ally: Frost Mage (64). Enemies: Elem Shaman (262), Affliction Warlock (265).
    let players: &[PlayerSpec<'_>] = &[
        ("Player-0", 0, 105, &[], &[]),
        ("Player-1", 0, 64, &[], &[]),
        ("Player-2", 1, 262, &[], &[]),
        ("Player-3", 1, 265, &[], &[]),
    ];

    // 1. Hex (51514) missed -> ONLY clr.curse (zero clr.linger double-fire!)
    let log_hex_miss = build_arena_round(
        BUILD_1217,
        "2v2",
        players,
        &[
            hp_pos_event(
                10_000, "Player-2", "Sham", "Player-1", "Mage", 60_000, 100_000, 10.0, 10.0,
            ),
            hp_pos_event(
                10_000, "Player-2", "Sham", "Player-0", "Rd", 95_000, 100_000, 12.0, 10.0,
            ),
            aura_applied(10_500, "Player-2", "Player-1", 51514, "Hex", "0x8"),
            aura_removed(15_500, "Player-2", "Player-1", 51514, "Hex", "0x8"),
        ],
        45,
    );
    let m_hex_miss = import_mistakes("hex-miss", &log_hex_miss);
    let clr_curse: Vec<_> = m_hex_miss
        .iter()
        .filter(|m| m.rule_slug == "clr.curse")
        .collect();
    assert_eq!(
        clr_curse.len(),
        1,
        "expected 1 clr.curse on Hex: {m_hex_miss:?}"
    );
    assert!(
        !m_hex_miss
            .iter()
            .any(|m| m.rule_slug == "clr.linger" || m.rule_slug == "clr.slow"),
        "Hex must never double-fire clr.linger/clr.slow: {m_hex_miss:?}"
    );
    assert_eq!(clr_curse[0].short_tag, "NO DECURSE");
    assert_eq!(clr_curse[0].spell.as_deref(), Some("Nature's Cure"));
    assert!(clr_curse[0].target.is_some());
    assert!(
        clr_curse[0]
            .tip
            .contains("decurse sooner when safe and in range."),
        "unexpected clr.curse tip: {}",
        clr_curse[0].tip
    );

    // 2. Hex variant (210873) slow decurse at +3.0 s -> ONLY clr.curse_slow (zero clr.slow!)
    let log_hex_slow = build_arena_round(
        BUILD_1217,
        "2v2",
        players,
        &[
            hp_pos_event(
                10_000, "Player-2", "Sham", "Player-1", "Mage", 80_000, 100_000, 10.0, 10.0,
            ),
            hp_pos_event(
                10_000, "Player-2", "Sham", "Player-0", "Rd", 95_000, 100_000, 12.0, 10.0,
            ),
            aura_applied(10_500, "Player-2", "Player-1", 210873, "Hex", "0x8"),
            cast_success(
                13_500,
                "Player-0",
                "Player-1",
                88423,
                "Nature's Cure",
                "0x8",
            ),
            aura_removed(13_500, "Player-2", "Player-1", 210873, "Hex", "0x8"),
            spell_dispel(
                13_500,
                "Player-0",
                "Player-1",
                88423,
                "Nature's Cure",
                210873,
                "Hex",
            ),
        ],
        45,
    );
    let m_hex_slow = import_mistakes("hex-slow", &log_hex_slow);
    let slow_curse: Vec<_> = m_hex_slow
        .iter()
        .filter(|m| m.rule_slug == "clr.curse_slow")
        .collect();
    assert_eq!(
        slow_curse.len(),
        1,
        "expected 1 clr.curse_slow: {m_hex_slow:?}"
    );
    assert!(!m_hex_slow.iter().any(|m| m.rule_slug == "clr.slow"));
    assert_eq!(slow_curse[0].short_tag, "SLOW DECURSE");
    assert!(
        slow_curse[0]
            .tip
            .contains("press Nature's Cure sooner once safe and in range.")
    );

    // 3. Magic+Curse dispel (Nature's Cure 88423) MUST suppress when ally has Unstable Affliction (316099)
    let log_ua_blocks_healer = build_arena_round(
        BUILD_1217,
        "2v2",
        players,
        &[
            aura_applied(
                9_000,
                "Player-3",
                "Player-1",
                316099,
                "Unstable Affliction",
                "0x20",
            ),
            aura_applied(10_500, "Player-2", "Player-1", 51514, "Hex", "0x8"),
            aura_removed(15_500, "Player-2", "Player-1", 51514, "Hex", "0x8"),
            aura_removed(
                20_000,
                "Player-3",
                "Player-1",
                316099,
                "Unstable Affliction",
                "0x20",
            ),
        ],
        45,
    );
    let m_ua = import_mistakes("ua-blocks-healer", &log_ua_blocks_healer);
    assert!(
        !m_ua.iter().any(|m| m.rule_slug.starts_with("clr.")),
        "Nature's Cure removes Magic so UA must suppress clr.curse: {m_ua:?}"
    );

    // 4. Healer suppresses non-CC Curse of Tongues (1714) when ally has active Magic CC (Polymorph 118)
    let log_healer_prio = build_arena_round(
        BUILD_1217,
        "2v2",
        players,
        &[
            aura_applied(
                10_000,
                "Player-3",
                "Player-1",
                1714,
                "Curse of Tongues",
                "0x20",
            ),
            aura_applied(10_500, "Player-2", "Player-1", 118, "Polymorph", "0x40"),
            aura_removed(15_500, "Player-2", "Player-1", 118, "Polymorph", "0x40"),
            aura_removed(
                16_000,
                "Player-3",
                "Player-1",
                1714,
                "Curse of Tongues",
                "0x20",
            ),
        ],
        45,
    );
    let m_prio = import_mistakes("healer-prio", &log_healer_prio);
    assert!(
        !m_prio.iter().any(|m| m.rule_slug == "clr.curse"),
        "healer must suppress non-CC curse while ally has Magic CC: {m_prio:?}"
    );
    assert!(
        m_prio.iter().any(|m| m.rule_slug == "clr.linger"),
        "Magic CC itself still triggers clr.linger: {m_prio:?}"
    );

    // 5. Disc Priest owner (Purify 527) calm Magic CC hold -> Opportunity/Low,
    // and slow Purify at +3.1 s -> clr.slow.
    let priest_players: &[PlayerSpec<'_>] = &[
        ("Player-0", 0, 256, &[], &[]),
        ("Player-1", 0, 71, &[], &[]),
        ("Player-2", 1, 64, &[], &[]),
        ("Player-3", 1, 265, &[], &[]),
    ];
    let log_calm = build_arena_round(
        BUILD_1217,
        "2v2",
        priest_players,
        &[
            hp_pos_event(
                10_000, "Player-2", "Mage", "Player-1", "War", 92_000, 100_000, 10.0, 10.0,
            ),
            hp_pos_event(
                10_000, "Player-2", "Mage", "Player-0", "Disc", 98_000, 100_000, 12.0, 10.0,
            ),
            aura_applied(10_500, "Player-2", "Player-1", 118, "Polymorph", "0x40"),
            aura_removed(15_000, "Player-2", "Player-1", 118, "Polymorph", "0x40"),
        ],
        45,
    );
    let m_calm = import_mistakes("disc-calm", &log_calm);
    let linger = m_calm
        .iter()
        .find(|m| m.rule_slug == "clr.linger")
        .expect("clr.linger");
    assert_eq!(linger.impact, MistakeImpact::Opportunity);
    assert_eq!(linger.confidence, "Low");

    let log_slow_magic = build_arena_round(
        BUILD_1217,
        "2v2",
        priest_players,
        &[
            hp_pos_event(
                10_000, "Player-2", "Mage", "Player-1", "War", 70_000, 100_000, 10.0, 10.0,
            ),
            hp_pos_event(
                10_000, "Player-2", "Mage", "Player-0", "Disc", 95_000, 100_000, 12.0, 10.0,
            ),
            aura_applied(10_500, "Player-2", "Player-1", 118, "Polymorph", "0x40"),
            cast_success(13_600, "Player-0", "Player-1", 527, "Purify", "0x2"),
            aura_removed(13_600, "Player-2", "Player-1", 118, "Polymorph", "0x40"),
            spell_dispel(
                13_600,
                "Player-0",
                "Player-1",
                527,
                "Purify",
                118,
                "Polymorph",
            ),
        ],
        45,
    );
    let m_slow_magic = import_mistakes("disc-slow", &log_slow_magic);
    assert!(
        m_slow_magic
            .iter()
            .any(|m| m.rule_slug == "clr.slow" && m.spell.as_deref() == Some("Purify")),
        "expected clr.slow with Purify: {m_slow_magic:?}"
    );
}

#[test]
fn t04_synthetic_dps_decurser_ua_immunity_and_role_relevance() {
    // Synthetic Frost Mage owner (spec 64, Remove Curse 475 via entry 80175) +
    // Allies: Disc Priest (256, caster/healer), Arms Warrior (71, physical).
    // Enemies: Affliction Warlock (265), Resto Shaman (264), MM Hunter (254).
    let mage_players: &[PlayerSpec<'_>] = &[
        ("Player-0", 0, 64, &[80175], &[]),
        ("Player-1", 0, 256, &[], &[]),
        ("Player-2", 0, 71, &[], &[]),
        ("Player-3", 1, 265, &[], &[]),
        ("Player-4", 1, 264, &[], &[]),
        ("Player-5", 1, 254, &[], &[]),
    ];

    // 1. Curse-only Remove Curse (475) is NEVER blocked by UA (316099) on ally Disc Priest.
    //    Curse of Tongues (1714) on Disc Priest -> FIRES clr.curse.
    //    Curse of Tongues (1714) on Arms Warrior -> SUPPRESSED (not a caster).
    //    Curse of Weakness (702) on Disc Priest -> SUPPRESSED (not physical).
    //    Curse of Weakness (702) on Arms Warrior -> FIRES clr.curse.
    let log_roles = build_arena_round(
        BUILD_1217,
        "3v3",
        mage_players,
        &[
            aura_applied(
                9_000,
                "Player-3",
                "Player-1",
                316099,
                "Unstable Affliction",
                "0x20",
            ),
            aura_applied(
                10_000,
                "Player-3",
                "Player-1",
                1714,
                "Curse of Tongues",
                "0x20",
            ),
            aura_removed(
                16_000,
                "Player-3",
                "Player-1",
                1714,
                "Curse of Tongues",
                "0x20",
            ),
            aura_applied(
                10_000,
                "Player-3",
                "Player-2",
                1714,
                "Curse of Tongues",
                "0x20",
            ),
            aura_removed(
                16_000,
                "Player-3",
                "Player-2",
                1714,
                "Curse of Tongues",
                "0x20",
            ),
            aura_applied(
                20_000,
                "Player-3",
                "Player-1",
                702,
                "Curse of Weakness",
                "0x20",
            ),
            aura_removed(
                26_000,
                "Player-3",
                "Player-1",
                702,
                "Curse of Weakness",
                "0x20",
            ),
            aura_applied(
                20_000,
                "Player-3",
                "Player-2",
                702,
                "Curse of Weakness",
                "0x20",
            ),
            aura_removed(
                26_000,
                "Player-3",
                "Player-2",
                702,
                "Curse of Weakness",
                "0x20",
            ),
            aura_removed(
                30_000,
                "Player-3",
                "Player-1",
                316099,
                "Unstable Affliction",
                "0x20",
            ),
        ],
        50,
    );
    let m_roles = import_mistakes("dps-roles", &log_roles);
    let curses: Vec<_> = m_roles
        .iter()
        .filter(|m| m.rule_slug == "clr.curse")
        .collect();
    assert_eq!(
        curses.len(),
        2,
        "expected exactly 2 role-relevant curses: {curses:?}"
    );
    assert!(
        curses
            .iter()
            .any(|m| m.text.contains("Curse of Tongues") && m.text.contains("Discipline Priest"))
    );
    assert!(
        curses
            .iter()
            .any(|m| m.text.contains("Curse of Weakness") && m.text.contains("Arms Warrior"))
    );

    // 2. Balance Druid owner (Remove Corruption 2782 via entry 103320):
    //    Slow decurse on Curse of Exhaustion (334275) at +4.5 s fires clr.curse_slow even with UA;
    //    near-miss at +3.5 s does NOT fire; >40 yd range and LoS failure suppress.
    let boomie_players: &[PlayerSpec<'_>] = &[
        ("Player-0", 0, 102, &[103320], &[]),
        ("Player-1", 0, 71, &[], &[]),
        ("Player-2", 1, 265, &[], &[]),
        ("Player-3", 1, 264, &[], &[]),
    ];
    let log_slow_vs_fast = build_arena_round(
        BUILD_1217,
        "2v2",
        boomie_players,
        &[
            aura_applied(
                9_000,
                "Player-2",
                "Player-1",
                1259790,
                "Unstable Affliction",
                "0x20",
            ),
            // Fast decurse (+3.5 s < 4.0 s threshold) -> suppressed
            aura_applied(
                10_000,
                "Player-2",
                "Player-1",
                334275,
                "Curse of Exhaustion",
                "0x20",
            ),
            cast_success(
                13_500,
                "Player-0",
                "Player-1",
                2782,
                "Remove Corruption",
                "0x8",
            ),
            aura_removed(
                13_500,
                "Player-2",
                "Player-1",
                334275,
                "Curse of Exhaustion",
                "0x20",
            ),
            spell_dispel(
                13_500,
                "Player-0",
                "Player-1",
                2782,
                "Remove Corruption",
                334275,
                "Curse of Exhaustion",
            ),
            // Slow decurse (+4.5 s >= 4.0 s threshold) -> fires clr.curse_slow
            aura_applied(
                25_000,
                "Player-2",
                "Player-1",
                334275,
                "Curse of Exhaustion",
                "0x20",
            ),
            cast_success(
                29_500,
                "Player-0",
                "Player-1",
                2782,
                "Remove Corruption",
                "0x8",
            ),
            aura_removed(
                29_500,
                "Player-2",
                "Player-1",
                334275,
                "Curse of Exhaustion",
                "0x20",
            ),
            spell_dispel(
                29_500,
                "Player-0",
                "Player-1",
                2782,
                "Remove Corruption",
                334275,
                "Curse of Exhaustion",
            ),
            // Out of range (> 40 yd) -> suppressed
            hp_pos_event(
                40_000, "Player-2", "Lock", "Player-0", "Boom", 95_000, 100_000, 0.0, 0.0,
            ),
            hp_pos_event(
                40_000, "Player-2", "Lock", "Player-1", "War", 95_000, 100_000, 55.0, 0.0,
            ),
            aura_applied(
                40_200,
                "Player-2",
                "Player-1",
                334275,
                "Curse of Exhaustion",
                "0x20",
            ),
            aura_removed(
                46_000,
                "Player-2",
                "Player-1",
                334275,
                "Curse of Exhaustion",
                "0x20",
            ),
            // LoS / failed cast -> suppressed
            hp_pos_event(
                55_000, "Player-2", "Lock", "Player-1", "War", 95_000, 100_000, 5.0, 0.0,
            ),
            aura_applied(
                55_200,
                "Player-2",
                "Player-1",
                334275,
                "Curse of Exhaustion",
                "0x20",
            ),
            cast_failed(
                56_500,
                "Player-0",
                2782,
                "Remove Corruption",
                "Target not in line of sight",
            ),
            aura_removed(
                61_000,
                "Player-2",
                "Player-1",
                334275,
                "Curse of Exhaustion",
                "0x20",
            ),
        ],
        80,
    );
    let m_boomie = import_mistakes("boomie-decurse", &log_slow_vs_fast);
    let slow_hits: Vec<_> = m_boomie
        .iter()
        .filter(|m| m.rule_slug == "clr.curse_slow")
        .collect();
    assert_eq!(
        slow_hits.len(),
        1,
        "expected exactly 1 clr.curse_slow: {m_boomie:?}"
    );
    assert_eq!(slow_hits[0].at_ms, 29_400);
    assert!(
        !m_boomie.iter().any(|m| m.rule_slug == "clr.curse"),
        "out-of-range and LoS must suppress clr.curse: {m_boomie:?}"
    );
}

#[test]
fn t04_synthetic_ret_sanctuary_split_and_strict_q3_stun_guard() {
    // Synthetic Retribution Paladin owner (spec 70, PvP talent 210256 Blessing of Sanctuary).
    // Ally: Disc Priest (256). Enemies: Sub Rogue (261), Shadow Priest (258).
    let ret_players: &[PlayerSpec<'_>] = &[
        ("Player-0", 0, 70, &[], &[210256]),
        ("Player-1", 0, 256, &[], &[]),
        ("Player-2", 1, 261, &[], &[]),
        ("Player-3", 1, 258, &[], &[]),
    ];

    // 1. Missed Stun (Kidney Shot 408) >= 2.0 s while ally < 60% HP -> clr.haven (Critical).
    //    Non-stun Fear (8122) & Silence (15487) -> STRICT Q3 suppression (zero clr.haven*).
    let log_missed = build_arena_round(
        BUILD_1217,
        "2v2",
        ret_players,
        &[
            hp_pos_event(
                10_000, "Player-2", "Rog", "Player-1", "Disc", 50_000, 100_000, 10.0, 10.0,
            ),
            hp_pos_event(
                10_000, "Player-2", "Rog", "Player-0", "Ret", 95_000, 100_000, 14.0, 10.0,
            ),
            aura_applied(10_200, "Player-2", "Player-1", 408, "Kidney Shot", "0x1"),
            aura_removed(14_200, "Player-2", "Player-1", 408, "Kidney Shot", "0x1"),
            // Q3 guard: Fear and Silence must NOT trigger clr.haven
            aura_applied(
                20_000,
                "Player-3",
                "Player-1",
                8122,
                "Psychic Scream",
                "0x20",
            ),
            aura_removed(
                25_000,
                "Player-3",
                "Player-1",
                8122,
                "Psychic Scream",
                "0x20",
            ),
            aura_applied(28_000, "Player-3", "Player-1", 15487, "Silence", "0x20"),
            aura_removed(32_000, "Player-3", "Player-1", 15487, "Silence", "0x20"),
        ],
        55,
    );
    let m_missed = import_mistakes("ret-missed", &log_missed);
    let haven: Vec<_> = m_missed
        .iter()
        .filter(|m| m.rule_slug == "clr.haven")
        .collect();
    assert_eq!(
        haven.len(),
        1,
        "expected 1 clr.haven on Stun only: {m_missed:?}"
    );
    assert_eq!(haven[0].impact, MistakeImpact::Critical);
    assert_eq!(haven[0].spell.as_deref(), Some("Blessing of Sanctuary"));
    assert!(haven[0].target.is_some());
    assert!(
        haven[0]
            .tip
            .contains("press it immediately on teammate stuns in range."),
        "unexpected clr.haven tip: {}",
        haven[0].tip
    );

    // 2. Slow Sanctuary (cast at +2.3 s actionable) -> clr.haven_slow; fast Sanctuary (+1.5 s) -> 0.
    let log_slow_vs_fast = build_arena_round(
        BUILD_1217,
        "2v2",
        ret_players,
        &[
            // Fast Sanctuary (+1.5 s) -> clean
            aura_applied(10_000, "Player-2", "Player-1", 408, "Kidney Shot", "0x1"),
            cast_success(
                11_500,
                "Player-0",
                "Player-1",
                210256,
                "Blessing of Sanctuary",
                "0x2",
            ),
            aura_removed(11_500, "Player-2", "Player-1", 408, "Kidney Shot", "0x1"),
            // Slow Sanctuary (+2.3 s, after 60 s CD ready) -> clr.haven_slow
            aura_applied(80_000, "Player-2", "Player-1", 408, "Kidney Shot", "0x1"),
            cast_success(
                82_300,
                "Player-0",
                "Player-1",
                210256,
                "Blessing of Sanctuary",
                "0x2",
            ),
            aura_removed(82_300, "Player-2", "Player-1", 408, "Kidney Shot", "0x1"),
        ],
        105,
    );
    let m_slow = import_mistakes("ret-slow", &log_slow_vs_fast);
    let haven_slow: Vec<_> = m_slow
        .iter()
        .filter(|m| m.rule_slug == "clr.haven_slow")
        .collect();
    assert_eq!(haven_slow.len(), 1, "expected 1 clr.haven_slow: {m_slow:?}");
    assert!(!m_slow.iter().any(|m| m.rule_slug == "clr.haven"));
    assert_eq!(haven_slow[0].short_tag, "LATE SANCTUARY");
    assert!(
        haven_slow[0]
            .tip
            .contains("cleared Kidney Shot on Discipline Priest late -> press it earlier on teammate stuns in range."),
        "unexpected clr.haven_slow tip: {}",
        haven_slow[0].tip
    );

    // 3. Unverified build (12.1.6) suppresses all clr.* rules.
    let log_old_build = build_arena_round(
        "12.1.6",
        "2v2",
        ret_players,
        &[
            aura_applied(10_200, "Player-2", "Player-1", 408, "Kidney Shot", "0x1"),
            aura_removed(14_200, "Player-2", "Player-1", 408, "Kidney Shot", "0x1"),
        ],
        45,
    );
    assert!(
        import_mistakes("ret-old-build", &log_old_build)
            .iter()
            .all(|m| !m.rule_slug.starts_with("clr.")),
        "unverified build must suppress clr.*"
    );
}
