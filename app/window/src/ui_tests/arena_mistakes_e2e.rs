//! Ticket 07 end-to-end rendered UI suite (`arena_mistakes_e2e`):
//! - 29-row table covering every `COACH_RULES` slug through `engine::import` -> `App::new` ->
//!   `wait_db` -> rendered Review UI.
//! - ImpactFilter::CriticalHigh sync (Review feed, Timeline, Key Moment chips, `[`/`]` hotkeys),
//!   lethal-only Deaths tab (`Deaths 0`), Settings 7-group / 29-tile / 12 `"SYNTHETIC"` grid,
//!   legacy `v9` row `"Target: Unknown"` (`C6`) & fallback notice, BG/unverified build copy,
//!   and duplicate-import zero-duplicate rendering.
//! - Deterministic `#[ignore]` Visual QA fixture generator `write_visual_qa_fixture_logs`.

use super::{frame, press, wait_db, wait_frame_ready, wait_timeline};
use crate::{
    app::{App, Focus, Page, ReviewTab},
    model,
    paths::ImpactFilter,
};
use eframe::egui::{self, Key};
use engine::{COACH_RULES, DATA_REVISION, RuleGroup};
use std::{
    collections::BTreeSet,
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

const BUILD_1217: &str = "12.1.7";
static SEQ: AtomicU64 = AtomicU64::new(0);
type PlayerSpec<'a> = (&'a str, u32, u32, &'a [u32], &'a [u32]);

fn temp_dir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("nem-t07-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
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

fn build_round(
    build: &str,
    bracket: &str,
    players: &[PlayerSpec<'_>],
    body: &[String],
    end_ms: u32,
) -> String {
    let mut lines = vec![
        format!(
            "12/28/2026 19:00:00.000-8  COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,{build},PROJECT_ID,1"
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
fn dmg(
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
    overkill: i32,
) -> String {
    format!(
        "{}  SPELL_DAMAGE,{src},\"Src\",{src_flags},0x0,{dst},\"Dst\",{dst_flags},0x0,{spell_id},\"{spell_name}\",{school},{dst},0000000000000000,{cur_hp},{max_hp},0,0,0,0,0,0,0,0,0,0,{x:.2},{y:.2},2563,0.0,100,{amount},{amount},{overkill},16,0,0,0,nil,nil,nil,ST",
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
fn cast_ok(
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
fn aura_on(
    at_ms: u32,
    src: &str,
    src_flags: &str,
    dst: &str,
    dst_flags: &str,
    id: u32,
    name: &str,
    school: &str,
    ty: &str,
) -> String {
    format!(
        "{}  SPELL_AURA_APPLIED,{src},\"Src\",{src_flags},0x0,{dst},\"Dst\",{dst_flags},0x0,{id},\"{name}\",{school},{ty}",
        ts(at_ms)
    )
}

#[allow(clippy::too_many_arguments)]
fn aura_off(
    at_ms: u32,
    src: &str,
    src_flags: &str,
    dst: &str,
    dst_flags: &str,
    id: u32,
    name: &str,
    school: &str,
    ty: &str,
) -> String {
    format!(
        "{}  SPELL_AURA_REMOVED,{src},\"Src\",{src_flags},0x0,{dst},\"Dst\",{dst_flags},0x0,{id},\"{name}\",{school},{ty}",
        ts(at_ms)
    )
}

#[allow(clippy::too_many_arguments)]
fn missed(
    at_ms: u32,
    src: &str,
    src_flags: &str,
    dst: &str,
    dst_flags: &str,
    id: u32,
    name: &str,
    school: &str,
    miss_ty: &str,
) -> String {
    format!(
        "{}  SPELL_MISSED,{src},\"Src\",{src_flags},0x0,{dst},\"Dst\",{dst_flags},0x0,{id},\"{name}\",{school},{miss_ty},nil,ST",
        ts(at_ms)
    )
}

fn died(at_ms: u32, dst: &str, dst_flags: &str) -> String {
    format!(
        "{}  UNIT_DIED,0000000000000000,nil,0x80000000,0x80000000,{dst},\"Dst\",{dst_flags},0x0,0",
        ts(at_ms)
    )
}

fn broken_spell(
    at_ms: u32,
    src: &str,
    dst: &str,
    cc_id: u32,
    cc_name: &str,
    brk_id: u32,
    brk_name: &str,
) -> String {
    format!(
        "{}  SPELL_AURA_BROKEN_SPELL,{src},\"Src\",0x511,0x0,{dst},\"Dst\",0x548,0x0,{cc_id},\"{cc_name}\",0x40,{brk_id},\"{brk_name}\",0x1,DEBUFF",
        ts(at_ms)
    )
}

fn dispel(
    at_ms: u32,
    src: &str,
    dst: &str,
    dispel_id: u32,
    dispel_name: &str,
    rem_id: u32,
    rem_name: &str,
) -> String {
    format!(
        "{}  SPELL_DISPEL,{src},\"Src\",0x511,0x0,{dst},\"Dst\",0x514,0x0,{dispel_id},\"{dispel_name}\",0x2,{rem_id},\"{rem_name}\",0x8,DEBUFF",
        ts(at_ms)
    )
}

struct SlugCase {
    slug: &'static str,
    log: String,
    expected_spell: &'static str,
    expected_target: Option<&'static str>,
    expect_low_confidence: bool,
}

fn build_29_slug_cases() -> Vec<SlugCase> {
    let p_mage_2v2: &[PlayerSpec<'_>] = &[
        ("Player-0", 0, 64, &[], &[]),
        ("Player-1", 0, 256, &[], &[]),
        ("Player-2", 1, 71, &[], &[]),
        ("Player-3", 1, 105, &[], &[]),
    ];
    let p_rogue_2v2: &[PlayerSpec<'_>] = &[
        ("Player-0", 0, 261, &[], &[]),
        ("Player-1", 0, 64, &[], &[]),
        ("Player-2", 1, 71, &[], &[]),
        ("Player-3", 1, 261, &[], &[]),
    ];
    let p_lock_2v2: &[PlayerSpec<'_>] = &[
        ("Player-0", 0, 267, &[], &[]),
        ("Player-1", 0, 105, &[], &[]),
        ("Player-2", 1, 258, &[], &[]),
        ("Player-3", 1, 64, &[], &[]),
    ];
    let p_disc_2v2: &[PlayerSpec<'_>] = &[
        ("Player-0", 0, 256, &[], &[408557]),
        ("Player-1", 0, 71, &[], &[]),
        ("Player-2", 1, 64, &[], &[]),
        ("Player-3", 1, 105, &[], &[]),
    ];
    let p_rdruid_2v2: &[PlayerSpec<'_>] = &[
        ("Player-0", 0, 105, &[103141], &[]),
        ("Player-1", 0, 71, &[], &[]),
        ("Player-2", 1, 262, &[], &[]),
        ("Player-3", 1, 265, &[], &[]),
    ];
    let p_ret_2v2: &[PlayerSpec<'_>] = &[
        ("Player-0", 0, 70, &[102584], &[210256]),
        ("Player-1", 0, 256, &[], &[]),
        ("Player-2", 1, 261, &[], &[]),
        ("Player-3", 1, 258, &[], &[]),
    ];

    vec![
        // 1. death.d1 (Frost Mage with Ice Block entry 80181 dies with Ice Block ready)
        SlugCase {
            slug: "death.d1",
            log: build_round(
                BUILD_1217,
                "2v2",
                &[
                    ("Player-0", 0, 64, &[80181], &[]),
                    ("Player-1", 0, 256, &[], &[]),
                    ("Player-2", 1, 71, &[], &[]),
                    ("Player-3", 1, 105, &[], &[]),
                ],
                &[
                    cast_ok(
                        8_000,
                        "Player-0",
                        "0x511",
                        "Player-2",
                        "0x548",
                        116,
                        "Frostbolt",
                        "0x10",
                    ),
                    dmg(
                        10_000,
                        "Player-2",
                        "0x548",
                        "Player-0",
                        "0x511",
                        12294,
                        "Mortal Strike",
                        "0x1",
                        40_000,
                        100_000,
                        10.0,
                        10.0,
                        60_000,
                        -1,
                    ),
                    dmg(
                        11_500,
                        "Player-2",
                        "0x548",
                        "Player-0",
                        "0x511",
                        12294,
                        "Mortal Strike",
                        "0x1",
                        0,
                        100_000,
                        10.0,
                        10.0,
                        50_000,
                        10_000,
                    ),
                    died(11_600, "Player-0", "0x511"),
                ],
                30_000,
            ),
            expected_spell: "Ice Block",
            expected_target: None,
            expect_low_confidence: false,
        },
        // 2. death.d2 (MM Hunter dies with Survival of the Fittest ready, Turtle on CD)
        SlugCase {
            slug: "death.d2",
            log: build_round(
                BUILD_1217,
                "2v2",
                &[
                    ("Player-0", 0, 254, &[], &[]),
                    ("Player-1", 0, 256, &[], &[]),
                    ("Player-2", 1, 71, &[], &[]),
                    ("Player-3", 1, 105, &[], &[]),
                ],
                &[
                    cast_ok(
                        1_000,
                        "Player-0",
                        "0x511",
                        "Player-0",
                        "0x511",
                        186265,
                        "Aspect of the Turtle",
                        "0x1",
                    ),
                    cast_ok(
                        8_000,
                        "Player-0",
                        "0x511",
                        "Player-2",
                        "0x548",
                        19434,
                        "Aimed Shot",
                        "0x1",
                    ),
                    dmg(
                        10_000,
                        "Player-2",
                        "0x548",
                        "Player-0",
                        "0x511",
                        12294,
                        "Mortal Strike",
                        "0x1",
                        50_000,
                        100_000,
                        10.0,
                        10.0,
                        50_000,
                        -1,
                    ),
                    dmg(
                        11_500,
                        "Player-2",
                        "0x548",
                        "Player-0",
                        "0x511",
                        12294,
                        "Mortal Strike",
                        "0x1",
                        0,
                        100_000,
                        10.0,
                        10.0,
                        52_000,
                        2_000,
                    ),
                    died(11_600, "Player-0", "0x511"),
                ],
                30_000,
            ),
            expected_spell: "Exhilaration",
            expected_target: None,
            expect_low_confidence: true,
        },
        // 3. death.d3 (Resto Druid ally dies with Ironbark ready in range)
        SlugCase {
            slug: "death.d3",
            log: build_round(
                BUILD_1217,
                "2v2",
                p_rdruid_2v2,
                &[
                    cast_ok(
                        8_000,
                        "Player-0",
                        "0x511",
                        "Player-1",
                        "0x514",
                        774,
                        "Rejuvenation",
                        "0x8",
                    ),
                    dmg(
                        10_000,
                        "Player-2",
                        "0x548",
                        "Player-0",
                        "0x511",
                        188196,
                        "Lightning Bolt",
                        "0x8",
                        95_000,
                        100_000,
                        10.0,
                        10.0,
                        5_000,
                        -1,
                    ),
                    dmg(
                        10_000,
                        "Player-2",
                        "0x548",
                        "Player-1",
                        "0x514",
                        188196,
                        "Lightning Bolt",
                        "0x8",
                        50_000,
                        100_000,
                        15.0,
                        10.0,
                        50_000,
                        -1,
                    ),
                    dmg(
                        11_500,
                        "Player-2",
                        "0x548",
                        "Player-1",
                        "0x514",
                        188196,
                        "Lightning Bolt",
                        "0x8",
                        0,
                        100_000,
                        15.0,
                        10.0,
                        52_000,
                        2_000,
                    ),
                    died(11_600, "Player-1", "0x514"),
                ],
                30_000,
            ),
            expected_spell: "Ironbark",
            expected_target: Some("Ally Arms Warrior"),
            expect_low_confidence: true,
        },
        // 4. sav.redline (Frost Mage Ice Barrier ready under 35% HP)
        SlugCase {
            slug: "sav.redline",
            log: build_round(
                BUILD_1217,
                "2v2",
                p_mage_2v2,
                &[
                    cast_ok(
                        2_000,
                        "Player-0",
                        "0x511",
                        "Player-0",
                        "0x511",
                        55342,
                        "Mirror Image",
                        "0x40",
                    ),
                    cast_ok(
                        2_100,
                        "Player-0",
                        "0x511",
                        "Player-0",
                        "0x511",
                        110959,
                        "Greater Invisibility",
                        "0x40",
                    ),
                    dmg(
                        10_000,
                        "Player-2",
                        "0x548",
                        "Player-0",
                        "0x511",
                        12294,
                        "Mortal Strike",
                        "0x1",
                        30_000,
                        100_000,
                        10.0,
                        10.0,
                        20_000,
                        -1,
                    ),
                    dmg(
                        11_000,
                        "Player-2",
                        "0x548",
                        "Player-0",
                        "0x511",
                        12294,
                        "Mortal Strike",
                        "0x1",
                        28_000,
                        100_000,
                        10.0,
                        10.0,
                        15_000,
                        -1,
                    ),
                    dmg(
                        12_000,
                        "Player-2",
                        "0x548",
                        "Player-0",
                        "0x511",
                        12294,
                        "Mortal Strike",
                        "0x1",
                        26_000,
                        100_000,
                        10.0,
                        10.0,
                        15_000,
                        -1,
                    ),
                    dmg(
                        13_500,
                        "Player-2",
                        "0x548",
                        "Player-0",
                        "0x511",
                        12294,
                        "Mortal Strike",
                        "0x1",
                        80_000,
                        100_000,
                        10.0,
                        10.0,
                        1_000,
                        -1,
                    ),
                ],
                45_000,
            ),
            expected_spell: "Ice Barrier",
            expected_target: None,
            expect_low_confidence: false,
        },
        // 5. sav.double (Disc Priest overlaps Pain Suppression on ally Warrior's Die by the Sword > 40% HP)
        SlugCase {
            slug: "sav.double",
            log: build_round(
                BUILD_1217,
                "2v2",
                p_disc_2v2,
                &[
                    dmg(
                        9_500,
                        "Player-2",
                        "0x548",
                        "Player-1",
                        "0x514",
                        116,
                        "Frostbolt",
                        "0x10",
                        85_000,
                        100_000,
                        10.0,
                        10.0,
                        2_000,
                        -1,
                    ),
                    aura_on(
                        10_000,
                        "Player-1",
                        "0x514",
                        "Player-1",
                        "0x514",
                        118038,
                        "Die by the Sword",
                        "0x1",
                        "BUFF",
                    ),
                    cast_ok(
                        10_500,
                        "Player-0",
                        "0x511",
                        "Player-1",
                        "0x514",
                        33206,
                        "Pain Suppression",
                        "0x2",
                    ),
                    aura_on(
                        10_500,
                        "Player-0",
                        "0x511",
                        "Player-1",
                        "0x514",
                        33206,
                        "Pain Suppression",
                        "0x2",
                        "BUFF",
                    ),
                    aura_off(
                        16_000,
                        "Player-1",
                        "0x514",
                        "Player-1",
                        "0x514",
                        118038,
                        "Die by the Sword",
                        "0x1",
                        "BUFF",
                    ),
                    aura_off(
                        18_500,
                        "Player-0",
                        "0x511",
                        "Player-1",
                        "0x514",
                        33206,
                        "Pain Suppression",
                        "0x2",
                        "BUFF",
                    ),
                ],
                45_000,
            ),
            expected_spell: "Pain Suppression",
            expected_target: Some("Ally Arms Warrior"),
            expect_low_confidence: false,
        },
        // 6. sav.avoid_cc (Disc Priest PvP 408557 takes full Poly while ally < 75% HP)
        SlugCase {
            slug: "sav.avoid_cc",
            log: build_round(
                BUILD_1217,
                "2v2",
                p_disc_2v2,
                &[
                    dmg(
                        11_000,
                        "Player-2",
                        "0x548",
                        "Player-1",
                        "0x514",
                        116,
                        "Frostbolt",
                        "0x10",
                        65_000,
                        100_000,
                        10.0,
                        10.0,
                        10_000,
                        -1,
                    ),
                    cast_start(10_000, "Player-2", "0x548", 118, "Polymorph", "0x40"),
                    aura_on(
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
                    aura_off(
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
            ),
            expected_spell: "Phase Shift",
            expected_target: None,
            expect_low_confidence: true,
        },
        // 7. kick.miss (Sub Rogue Kick NoRecentCast on Enemy Arms Warrior)
        SlugCase {
            slug: "kick.miss",
            log: build_round(
                BUILD_1217,
                "2v2",
                p_rogue_2v2,
                &[cast_ok(
                    10_000, "Player-0", "0x511", "Player-2", "0x548", 1766, "Kick", "0x1",
                )],
                45_000,
            ),
            expected_spell: "Kick",
            expected_target: Some("Enemy Arms Warrior"),
            expect_low_confidence: false,
        },
        // 8. ctl.walled (3rd stun DR IMMUNE)
        SlugCase {
            slug: "ctl.walled",
            log: build_round(
                BUILD_1217,
                "2v2",
                p_rogue_2v2,
                &[
                    aura_on(
                        4_000,
                        "Player-0",
                        "0x511",
                        "Player-2",
                        "0x548",
                        408,
                        "Kidney Shot",
                        "0x1",
                        "DEBUFF",
                    ),
                    aura_off(
                        7_000,
                        "Player-0",
                        "0x511",
                        "Player-2",
                        "0x548",
                        408,
                        "Kidney Shot",
                        "0x1",
                        "DEBUFF",
                    ),
                    aura_on(
                        8_000,
                        "Player-0",
                        "0x511",
                        "Player-2",
                        "0x548",
                        1833,
                        "Cheap Shot",
                        "0x1",
                        "DEBUFF",
                    ),
                    aura_off(
                        10_000,
                        "Player-0",
                        "0x511",
                        "Player-2",
                        "0x548",
                        1833,
                        "Cheap Shot",
                        "0x1",
                        "DEBUFF",
                    ),
                    missed(
                        12_000,
                        "Player-0",
                        "0x511",
                        "Player-2",
                        "0x548",
                        1833,
                        "Cheap Shot",
                        "0x1",
                        "IMMUNE",
                    ),
                ],
                45_000,
            ),
            expected_spell: "Cheap Shot",
            expected_target: Some("Enemy Arms Warrior"),
            expect_low_confidence: false,
        },
        // 9. ctl.wakeup (Sub Rogue breaks ally Polymorph on Enemy Arms Warrior)
        SlugCase {
            slug: "ctl.wakeup",
            log: build_round(
                BUILD_1217,
                "2v2",
                p_rogue_2v2,
                &[
                    aura_on(
                        10_000,
                        "Player-1",
                        "0x514",
                        "Player-2",
                        "0x548",
                        118,
                        "Polymorph",
                        "0x40",
                        "DEBUFF",
                    ),
                    cast_ok(
                        12_000,
                        "Player-0",
                        "0x511",
                        "Player-2",
                        "0x548",
                        196819,
                        "Eviscerate",
                        "0x1",
                    ),
                    broken_spell(
                        12_000,
                        "Player-0",
                        "Player-2",
                        118,
                        "Polymorph",
                        196819,
                        "Eviscerate",
                    ),
                    aura_off(
                        12_005,
                        "Player-1",
                        "0x514",
                        "Player-2",
                        "0x548",
                        118,
                        "Polymorph",
                        "0x40",
                        "DEBUFF",
                    ),
                ],
                45_000,
            ),
            expected_spell: "Eviscerate",
            expected_target: Some("Enemy Arms Warrior"),
            expect_low_confidence: false,
        },
        // 10. ctl.stacked (Cheap Shot at +2.0 s into Hammer of Justice with 3.0 s left)
        SlugCase {
            slug: "ctl.stacked",
            log: build_round(
                BUILD_1217,
                "2v2",
                p_rogue_2v2,
                &[
                    aura_on(
                        10_000,
                        "Player-1",
                        "0x514",
                        "Player-2",
                        "0x548",
                        853,
                        "Hammer of Justice",
                        "0x2",
                        "DEBUFF",
                    ),
                    aura_on(
                        12_000,
                        "Player-0",
                        "0x511",
                        "Player-2",
                        "0x548",
                        1833,
                        "Cheap Shot",
                        "0x1",
                        "DEBUFF",
                    ),
                    aura_off(
                        14_000,
                        "Player-0",
                        "0x511",
                        "Player-2",
                        "0x548",
                        1833,
                        "Cheap Shot",
                        "0x1",
                        "DEBUFF",
                    ),
                    aura_off(
                        15_000,
                        "Player-1",
                        "0x514",
                        "Player-2",
                        "0x548",
                        853,
                        "Hammer of Justice",
                        "0x2",
                        "DEBUFF",
                    ),
                ],
                45_000,
            ),
            expected_spell: "Cheap Shot",
            expected_target: Some("Enemy Arms Warrior"),
            expect_low_confidence: false,
        },
        // 11. ctl.blocked (Polymorph into proactive enemy Grounding Totem NPC 5925)
        SlugCase {
            slug: "ctl.blocked",
            log: build_round(
                BUILD_1217,
                "2v2",
                &[
                    ("Player-0", 0, 63, &[], &[]),
                    ("Player-1", 0, 105, &[], &[]),
                    ("Player-2", 1, 264, &[], &[]),
                    ("Player-3", 1, 71, &[], &[]),
                ],
                &[
                    cast_ok(
                        10_000,
                        "Player-2",
                        "0x548",
                        "0000000000000000",
                        "0x80000000",
                        204336,
                        "Grounding Totem",
                        "0x8",
                    ),
                    format!(
                        "{}  SPELL_SUMMON,Player-2,\"Sham\",0x548,0x0,Creature-0-4216-2563-14034-5925-00001428E8,\"Grounding Totem\",0xa28,0x0,204336,\"Grounding Totem\",0x8",
                        ts(10_000)
                    ),
                    cast_ok(
                        11_500,
                        "Player-0",
                        "0x511",
                        "Creature-0-4216-2563-14034-5925-00001428E8",
                        "0x12148",
                        118,
                        "Polymorph",
                        "0x40",
                    ),
                    missed(
                        11_500,
                        "Player-0",
                        "0x511",
                        "Creature-0-4216-2563-14034-5925-00001428E8",
                        "0x12148",
                        118,
                        "Polymorph",
                        "0x40",
                        "IMMUNE",
                    ),
                ],
                45_000,
            ),
            expected_spell: "Polymorph",
            expected_target: Some("Enemy Resto Shaman"),
            expect_low_confidence: false,
        },
        // 12. ctl.empty (Targeted Blind logs no aura/miss)
        SlugCase {
            slug: "ctl.empty",
            log: build_round(
                BUILD_1217,
                "2v2",
                p_rogue_2v2,
                &[cast_ok(
                    10_000, "Player-0", "0x511", "Player-2", "0x548", 2094, "Blind", "0x1",
                )],
                45_000,
            ),
            expected_spell: "Blind",
            expected_target: Some("Enemy Arms Warrior"),
            expect_low_confidence: true,
        },
        // 13. clr.linger (Disc Priest leaves ally in Polymorph while pressured)
        SlugCase {
            slug: "clr.linger",
            log: build_round(
                BUILD_1217,
                "2v2",
                p_disc_2v2,
                &[
                    dmg(
                        10_000,
                        "Player-2",
                        "0x548",
                        "Player-1",
                        "0x514",
                        116,
                        "Frostbolt",
                        "0x10",
                        60_000,
                        100_000,
                        10.0,
                        10.0,
                        5_000,
                        -1,
                    ),
                    dmg(
                        10_000,
                        "Player-2",
                        "0x548",
                        "Player-0",
                        "0x511",
                        116,
                        "Frostbolt",
                        "0x10",
                        95_000,
                        100_000,
                        12.0,
                        10.0,
                        1_000,
                        -1,
                    ),
                    aura_on(
                        10_500,
                        "Player-2",
                        "0x548",
                        "Player-1",
                        "0x514",
                        118,
                        "Polymorph",
                        "0x40",
                        "DEBUFF",
                    ),
                    aura_off(
                        15_000,
                        "Player-2",
                        "0x548",
                        "Player-1",
                        "0x514",
                        118,
                        "Polymorph",
                        "0x40",
                        "DEBUFF",
                    ),
                ],
                45_000,
            ),
            expected_spell: "Purify",
            expected_target: Some("Ally Arms Warrior"),
            expect_low_confidence: true,
        },
        // 14. clr.slow (Disc Priest slow Purify at +3.1 s)
        SlugCase {
            slug: "clr.slow",
            log: build_round(
                BUILD_1217,
                "2v2",
                p_disc_2v2,
                &[
                    aura_on(
                        10_500,
                        "Player-2",
                        "0x548",
                        "Player-1",
                        "0x514",
                        118,
                        "Polymorph",
                        "0x40",
                        "DEBUFF",
                    ),
                    cast_ok(
                        13_600, "Player-0", "0x511", "Player-1", "0x514", 527, "Purify", "0x2",
                    ),
                    aura_off(
                        13_600,
                        "Player-2",
                        "0x548",
                        "Player-1",
                        "0x514",
                        118,
                        "Polymorph",
                        "0x40",
                        "DEBUFF",
                    ),
                    dispel(
                        13_600,
                        "Player-0",
                        "Player-1",
                        527,
                        "Purify",
                        118,
                        "Polymorph",
                    ),
                ],
                45_000,
            ),
            expected_spell: "Purify",
            expected_target: Some("Ally Arms Warrior"),
            expect_low_confidence: false,
        },
        // 15. clr.curse (Resto Druid leaves ally in Hex)
        SlugCase {
            slug: "clr.curse",
            log: build_round(
                BUILD_1217,
                "2v2",
                p_rdruid_2v2,
                &[
                    dmg(
                        10_000,
                        "Player-2",
                        "0x548",
                        "Player-1",
                        "0x514",
                        188196,
                        "Lightning Bolt",
                        "0x8",
                        60_000,
                        100_000,
                        10.0,
                        10.0,
                        5_000,
                        -1,
                    ),
                    aura_on(
                        10_500, "Player-2", "0x548", "Player-1", "0x514", 51514, "Hex", "0x8",
                        "DEBUFF",
                    ),
                    aura_off(
                        15_500, "Player-2", "0x548", "Player-1", "0x514", 51514, "Hex", "0x8",
                        "DEBUFF",
                    ),
                ],
                45_000,
            ),
            expected_spell: "Nature's Cure",
            expected_target: Some("Ally Arms Warrior"),
            expect_low_confidence: true,
        },
        // 16. clr.curse_slow (Resto Druid slow Nature's Cure on Hex at +3.0 s)
        SlugCase {
            slug: "clr.curse_slow",
            log: build_round(
                BUILD_1217,
                "2v2",
                p_rdruid_2v2,
                &[
                    aura_on(
                        10_500, "Player-2", "0x548", "Player-1", "0x514", 51514, "Hex", "0x8",
                        "DEBUFF",
                    ),
                    cast_ok(
                        13_500,
                        "Player-0",
                        "0x511",
                        "Player-1",
                        "0x514",
                        88423,
                        "Nature's Cure",
                        "0x8",
                    ),
                    aura_off(
                        13_500, "Player-2", "0x548", "Player-1", "0x514", 51514, "Hex", "0x8",
                        "DEBUFF",
                    ),
                    dispel(
                        13_500,
                        "Player-0",
                        "Player-1",
                        88423,
                        "Nature's Cure",
                        51514,
                        "Hex",
                    ),
                ],
                45_000,
            ),
            expected_spell: "Nature's Cure",
            expected_target: Some("Ally Arms Warrior"),
            expect_low_confidence: false,
        },
        // 17. clr.haven (Ret Paladin misses Blessing of Sanctuary on ally stun)
        SlugCase {
            slug: "clr.haven",
            log: build_round(
                BUILD_1217,
                "2v2",
                p_ret_2v2,
                &[
                    dmg(
                        10_000,
                        "Player-2",
                        "0x548",
                        "Player-1",
                        "0x514",
                        196819,
                        "Eviscerate",
                        "0x1",
                        50_000,
                        100_000,
                        10.0,
                        10.0,
                        5_000,
                        -1,
                    ),
                    aura_on(
                        10_200,
                        "Player-2",
                        "0x548",
                        "Player-1",
                        "0x514",
                        408,
                        "Kidney Shot",
                        "0x1",
                        "DEBUFF",
                    ),
                    aura_off(
                        14_200,
                        "Player-2",
                        "0x548",
                        "Player-1",
                        "0x514",
                        408,
                        "Kidney Shot",
                        "0x1",
                        "DEBUFF",
                    ),
                ],
                45_000,
            ),
            expected_spell: "Blessing of Sanctuary",
            expected_target: Some("Ally Disc Priest"),
            expect_low_confidence: false,
        },
        // 18. clr.haven_slow (Ret Paladin slow Blessing of Sanctuary at +2.3 s)
        SlugCase {
            slug: "clr.haven_slow",
            log: build_round(
                BUILD_1217,
                "2v2",
                p_ret_2v2,
                &[
                    aura_on(
                        10_000,
                        "Player-2",
                        "0x548",
                        "Player-1",
                        "0x514",
                        408,
                        "Kidney Shot",
                        "0x1",
                        "DEBUFF",
                    ),
                    cast_ok(
                        12_300,
                        "Player-0",
                        "0x511",
                        "Player-1",
                        "0x514",
                        210256,
                        "Blessing of Sanctuary",
                        "0x2",
                    ),
                    aura_off(
                        12_300,
                        "Player-2",
                        "0x548",
                        "Player-1",
                        "0x514",
                        408,
                        "Kidney Shot",
                        "0x1",
                        "DEBUFF",
                    ),
                ],
                45_000,
            ),
            expected_spell: "Blessing of Sanctuary",
            expected_target: Some("Ally Disc Priest"),
            expect_low_confidence: false,
        },
        // 19. cd.unused (Ret Paladin never uses Hammer of Justice in 90 s active round)
        SlugCase {
            slug: "cd.unused",
            log: build_round(
                BUILD_1217,
                "2v2",
                p_ret_2v2,
                &[
                    dmg(
                        10_000,
                        "Player-0",
                        "0x511",
                        "Player-2",
                        "0x548",
                        184575,
                        "Blade of Justice",
                        "0x1",
                        90_000,
                        100_000,
                        10.0,
                        10.0,
                        10_000,
                        -1,
                    ),
                    dmg(
                        99_000,
                        "Player-0",
                        "0x511",
                        "Player-2",
                        "0x548",
                        184575,
                        "Blade of Justice",
                        "0x1",
                        80_000,
                        100_000,
                        10.0,
                        10.0,
                        10_000,
                        -1,
                    ),
                ],
                100_000,
            ),
            expected_spell: "Hammer of Justice",
            expected_target: None,
            expect_low_confidence: false,
        },
        // 20. cd.shelf (Ret Paladin holds Blinding Light 60.0 s net idle)
        SlugCase {
            slug: "cd.shelf",
            log: build_round(
                BUILD_1217,
                "2v2",
                p_ret_2v2,
                &[
                    dmg(
                        10_000,
                        "Player-0",
                        "0x511",
                        "Player-2",
                        "0x548",
                        184575,
                        "Blade of Justice",
                        "0x1",
                        90_000,
                        100_000,
                        10.0,
                        10.0,
                        10_000,
                        -1,
                    ),
                    cast_ok(
                        70_000,
                        "Player-0",
                        "0x511",
                        "Player-2",
                        "0x548",
                        115750,
                        "Blinding Light",
                        "0x2",
                    ),
                    dmg(
                        99_000,
                        "Player-0",
                        "0x511",
                        "Player-2",
                        "0x548",
                        184575,
                        "Blade of Justice",
                        "0x1",
                        80_000,
                        100_000,
                        10.0,
                        10.0,
                        10_000,
                        -1,
                    ),
                ],
                100_000,
            ),
            expected_spell: "Blinding Light",
            expected_target: None,
            expect_low_confidence: false,
        },
        // 21. trk.calm (Sub Rogue trinkets Kidney Shot 408 while team >= 95% HP and no burst)
        SlugCase {
            slug: "trk.calm",
            log: build_round(
                BUILD_1217,
                "2v2",
                p_rogue_2v2,
                &[
                    dmg(
                        10_000,
                        "Player-2",
                        "0x548",
                        "Player-0",
                        "0x511",
                        12294,
                        "Mortal Strike",
                        "0x1",
                        95_000,
                        100_000,
                        10.0,
                        10.0,
                        1_000,
                        -1,
                    ),
                    dmg(
                        10_000,
                        "Player-2",
                        "0x548",
                        "Player-1",
                        "0x514",
                        12294,
                        "Mortal Strike",
                        "0x1",
                        95_000,
                        100_000,
                        12.0,
                        10.0,
                        1_000,
                        -1,
                    ),
                    aura_on(
                        10_200,
                        "Player-3",
                        "0x548",
                        "Player-0",
                        "0x511",
                        408,
                        "Kidney Shot",
                        "0x1",
                        "DEBUFF",
                    ),
                    aura_off(
                        10_500,
                        "Player-3",
                        "0x548",
                        "Player-0",
                        "0x511",
                        408,
                        "Kidney Shot",
                        "0x1",
                        "DEBUFF",
                    ),
                    cast_ok(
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
            ),
            expected_spell: "Gladiator's Medallion",
            expected_target: None,
            expect_low_confidence: false,
        },
        // 22. trk.held (MM Hunter dies in Kidney Shot with Medallion 270605 + Turtle ready)
        SlugCase {
            slug: "trk.held",
            log: build_round(
                BUILD_1217,
                "2v2",
                &[
                    ("Player-0", 0, 254, &[], &[]),
                    ("Player-1", 0, 256, &[], &[]),
                    ("Player-2", 1, 261, &[], &[]),
                    ("Player-3", 1, 105, &[], &[]),
                ],
                &[
                    cast_ok(
                        8_000,
                        "Player-0",
                        "0x511",
                        "Player-2",
                        "0x548",
                        19434,
                        "Aimed Shot",
                        "0x1",
                    ),
                    aura_on(
                        9_000,
                        "Player-2",
                        "0x548",
                        "Player-0",
                        "0x511",
                        408,
                        "Kidney Shot",
                        "0x1",
                        "DEBUFF",
                    ),
                    dmg(
                        10_000,
                        "Player-2",
                        "0x548",
                        "Player-0",
                        "0x511",
                        196819,
                        "Eviscerate",
                        "0x1",
                        50_000,
                        100_000,
                        10.0,
                        10.0,
                        50_000,
                        -1,
                    ),
                    dmg(
                        11_500,
                        "Player-2",
                        "0x548",
                        "Player-0",
                        "0x511",
                        196819,
                        "Eviscerate",
                        "0x1",
                        0,
                        100_000,
                        10.0,
                        10.0,
                        55_000,
                        5_000,
                    ),
                    died(11_600, "Player-0", "0x511"),
                ],
                30_000,
            ),
            expected_spell: "Gladiator's Medallion",
            expected_target: None,
            expect_low_confidence: false,
        },
        // 23. brst.whiff (Sub Rogue Secret Technique hits nobody)
        SlugCase {
            slug: "brst.whiff",
            log: build_round(
                BUILD_1217,
                "2v2",
                p_rogue_2v2,
                &[cast_ok(
                    10_000,
                    "Player-0",
                    "0x511",
                    "Player-2",
                    "0x548",
                    280719,
                    "Secret Technique",
                    "0x1",
                )],
                45_000,
            ),
            expected_spell: "Secret Technique",
            expected_target: Some("Enemy Arms Warrior"),
            expect_low_confidence: false,
        },
        // 24. brst.mitigated (Destro Lock Chaos Bolt into active Dispersion >= 750 ms)
        SlugCase {
            slug: "brst.mitigated",
            log: build_round(
                BUILD_1217,
                "2v2",
                p_lock_2v2,
                &[
                    aura_on(
                        10_000,
                        "Player-2",
                        "0x548",
                        "Player-2",
                        "0x548",
                        47585,
                        "Dispersion",
                        "0x20",
                        "BUFF",
                    ),
                    cast_start(11_000, "Player-0", "0x511", 116858, "Chaos Bolt", "0x7c"),
                    cast_ok(
                        12_500,
                        "Player-0",
                        "0x511",
                        "Player-2",
                        "0x548",
                        116858,
                        "Chaos Bolt",
                        "0x7c",
                    ),
                    dmg(
                        12_600,
                        "Player-0",
                        "0x511",
                        "Player-2",
                        "0x548",
                        116858,
                        "Chaos Bolt",
                        "0x7c",
                        70_000,
                        100_000,
                        10.0,
                        10.0,
                        5_000,
                        -1,
                    ),
                    aura_off(
                        16_000,
                        "Player-2",
                        "0x548",
                        "Player-2",
                        "0x548",
                        47585,
                        "Dispersion",
                        "0x20",
                        "BUFF",
                    ),
                ],
                45_000,
            ),
            expected_spell: "Chaos Bolt",
            expected_target: Some("Enemy Shadow Priest"),
            expect_low_confidence: false,
        },
        // 25. brst.sealed (Destro Lock Chaos Bolt into active Ice Block >= 750 ms)
        SlugCase {
            slug: "brst.sealed",
            log: build_round(
                BUILD_1217,
                "2v2",
                p_lock_2v2,
                &[
                    aura_on(
                        10_000,
                        "Player-3",
                        "0x548",
                        "Player-3",
                        "0x548",
                        45438,
                        "Ice Block",
                        "0x10",
                        "BUFF",
                    ),
                    cast_start(11_000, "Player-0", "0x511", 116858, "Chaos Bolt", "0x7c"),
                    cast_ok(
                        12_500,
                        "Player-0",
                        "0x511",
                        "Player-3",
                        "0x548",
                        116858,
                        "Chaos Bolt",
                        "0x7c",
                    ),
                    missed(
                        12_600,
                        "Player-0",
                        "0x511",
                        "Player-3",
                        "0x548",
                        116858,
                        "Chaos Bolt",
                        "0x7c",
                        "IMMUNE",
                    ),
                    aura_off(
                        16_000,
                        "Player-3",
                        "0x548",
                        "Player-3",
                        "0x548",
                        45438,
                        "Ice Block",
                        "0x10",
                        "BUFF",
                    ),
                ],
                45_000,
            ),
            expected_spell: "Chaos Bolt",
            expected_target: Some("Enemy Frost Mage"),
            expect_low_confidence: false,
        },
        // 26. brst.bounce (Destro Lock Chaos Bolt reflected by Spell Reflection >= 500 ms)
        SlugCase {
            slug: "brst.bounce",
            log: build_round(
                BUILD_1217,
                "2v2",
                &[
                    ("Player-0", 0, 267, &[], &[]),
                    ("Player-1", 0, 105, &[], &[]),
                    ("Player-2", 1, 71, &[], &[]),
                    ("Player-3", 1, 256, &[], &[]),
                ],
                &[
                    aura_on(
                        10_000,
                        "Player-2",
                        "0x548",
                        "Player-2",
                        "0x548",
                        23920,
                        "Spell Reflection",
                        "0x1",
                        "BUFF",
                    ),
                    cast_start(11_000, "Player-0", "0x511", 116858, "Chaos Bolt", "0x7c"),
                    cast_ok(
                        12_500,
                        "Player-0",
                        "0x511",
                        "Player-2",
                        "0x548",
                        116858,
                        "Chaos Bolt",
                        "0x7c",
                    ),
                    missed(
                        12_600,
                        "Player-0",
                        "0x511",
                        "Player-2",
                        "0x548",
                        116858,
                        "Chaos Bolt",
                        "0x7c",
                        "REFLECT",
                    ),
                    aura_off(
                        15_000,
                        "Player-2",
                        "0x548",
                        "Player-2",
                        "0x548",
                        23920,
                        "Spell Reflection",
                        "0x1",
                        "BUFF",
                    ),
                ],
                45_000,
            ),
            expected_spell: "Chaos Bolt",
            expected_target: Some("Enemy Arms Warrior"),
            expect_low_confidence: false,
        },
        // 27. brst.evade (2 DODGE hits into Evasion >= 750 ms)
        SlugCase {
            slug: "brst.evade",
            log: build_round(
                BUILD_1217,
                "2v2",
                p_rogue_2v2,
                &[
                    aura_on(
                        10_000, "Player-3", "0x548", "Player-3", "0x548", 5277, "Evasion", "0x1",
                        "BUFF",
                    ),
                    missed(
                        11_000,
                        "Player-0",
                        "0x511",
                        "Player-3",
                        "0x548",
                        196819,
                        "Eviscerate",
                        "0x1",
                        "DODGE",
                    ),
                    missed(
                        11_500,
                        "Player-0",
                        "0x511",
                        "Player-3",
                        "0x548",
                        185438,
                        "Shadowstrike",
                        "0x1",
                        "DODGE",
                    ),
                    aura_off(
                        15_000, "Player-3", "0x548", "Player-3", "0x548", 5277, "Evasion", "0x1",
                        "BUFF",
                    ),
                ],
                45_000,
            ),
            expected_spell: "Eviscerate",
            expected_target: Some("Enemy Sub Rogue"),
            expect_low_confidence: false,
        },
        // 28. brst.parry (2 PARRY hits into Die by the Sword >= 750 ms)
        SlugCase {
            slug: "brst.parry",
            log: build_round(
                BUILD_1217,
                "2v2",
                p_rogue_2v2,
                &[
                    aura_on(
                        10_000,
                        "Player-2",
                        "0x548",
                        "Player-2",
                        "0x548",
                        118038,
                        "Die by the Sword",
                        "0x1",
                        "BUFF",
                    ),
                    cast_ok(
                        11_000,
                        "Player-0",
                        "0x511",
                        "Player-2",
                        "0x548",
                        196819,
                        "Eviscerate",
                        "0x1",
                    ),
                    missed(
                        11_000,
                        "Player-0",
                        "0x511",
                        "Player-2",
                        "0x548",
                        196819,
                        "Eviscerate",
                        "0x1",
                        "PARRY",
                    ),
                    cast_ok(
                        11_500,
                        "Player-0",
                        "0x511",
                        "Player-2",
                        "0x548",
                        185438,
                        "Shadowstrike",
                        "0x1",
                    ),
                    missed(
                        11_500,
                        "Player-0",
                        "0x511",
                        "Player-2",
                        "0x548",
                        185438,
                        "Shadowstrike",
                        "0x1",
                        "PARRY",
                    ),
                    aura_off(
                        15_000,
                        "Player-2",
                        "0x548",
                        "Player-2",
                        "0x548",
                        118038,
                        "Die by the Sword",
                        "0x1",
                        "BUFF",
                    ),
                ],
                45_000,
            ),
            expected_spell: "Eviscerate",
            expected_target: Some("Enemy Arms Warrior"),
            expect_low_confidence: false,
        },
        // 29. brst.solo (3v3 Arms Warrior pops Avatar into free in-range enemy healer with all enemies healthy)
        SlugCase {
            slug: "brst.solo",
            log: build_round(
                BUILD_1217,
                "3v3",
                &[
                    ("Player-0", 0, 71, &[], &[]),
                    ("Player-1", 0, 64, &[], &[]),
                    ("Player-2", 0, 256, &[], &[]),
                    ("Player-3", 1, 261, &[], &[]),
                    ("Player-4", 1, 265, &[], &[]),
                    ("Player-5", 1, 105, &[], &[]),
                ],
                &[
                    dmg(
                        9_500,
                        "Player-0",
                        "0x511",
                        "Player-3",
                        "0x548",
                        12294,
                        "Mortal Strike",
                        "0x1",
                        90_000,
                        100_000,
                        10.0,
                        10.0,
                        1_000,
                        -1,
                    ),
                    dmg(
                        9_500,
                        "Player-0",
                        "0x511",
                        "Player-4",
                        "0x548",
                        12294,
                        "Mortal Strike",
                        "0x1",
                        90_000,
                        100_000,
                        12.0,
                        10.0,
                        1_000,
                        -1,
                    ),
                    dmg(
                        9_500,
                        "Player-0",
                        "0x511",
                        "Player-5",
                        "0x548",
                        12294,
                        "Mortal Strike",
                        "0x1",
                        95_000,
                        100_000,
                        15.0,
                        10.0,
                        1_000,
                        -1,
                    ),
                    cast_ok(
                        10_000, "Player-0", "0x511", "Player-0", "0x511", 107574, "Avatar", "0x1",
                    ),
                    dmg(
                        14_000,
                        "Player-0",
                        "0x511",
                        "Player-3",
                        "0x548",
                        12294,
                        "Mortal Strike",
                        "0x1",
                        85_000,
                        100_000,
                        10.0,
                        10.0,
                        1_000,
                        -1,
                    ),
                ],
                45_000,
            ),
            expected_spell: "Avatar",
            expected_target: None,
            expect_low_confidence: true,
        },
    ]
}

#[test]
fn t07_all_29_rule_slugs_import_to_rendered_review() {
    let cases = build_29_slug_cases();
    assert_eq!(cases.len(), 29, "must have exactly 29 E2E rows");
    let expected_slugs: BTreeSet<&str> = COACH_RULES.iter().map(|r| r.slug).collect();
    let covered_slugs: BTreeSet<&str> = cases.iter().map(|c| c.slug).collect();
    assert_eq!(
        covered_slugs, expected_slugs,
        "29-row E2E table must match COACH_RULES 1-to-1"
    );

    let size = egui::vec2(1440.0, 900.0);
    for case in &cases {
        let dir = temp_dir(&case.slug.replace('.', "-"));
        let logs = dir.join("Logs");
        fs::create_dir_all(&logs).unwrap();
        fs::write(logs.join("WoWCombatLog-e2e.txt"), &case.log).unwrap();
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
        assert_eq!(
            app.report.matches.len(),
            1,
            "slug {} must import 1 match",
            case.slug
        );

        app.page = Page::Review;
        app.set_round(0);
        // Find the emitted mistake matching this row's slug and focus it.
        let r0 = &app.report.matches[0].rounds[0];
        let ui_mistakes = model::mistakes(r0, false);
        let m_idx = ui_mistakes
            .iter()
            .position(|m| m.rule.as_deref() == Some(case.slug))
            .unwrap_or_else(|| {
                panic!(
                    "slug `{}` did not emit via normal import path; emitted={:?}",
                    case.slug,
                    ui_mistakes
                        .iter()
                        .map(|m| (&m.rule, &m.text))
                        .collect::<Vec<_>>()
                )
            });
        let mist = ui_mistakes[m_idx].clone();
        app.focus = Some(Focus {
            round: 0,
            at_ms: mist.at_ms,
            pick: Some(mist.key()),
            pick_identity: Some((
                mist.at_ms,
                mist.rule.clone().unwrap_or_default(),
                mist.text.clone(),
            )),
            moment_identity: None,
            since: 0.0,
        });

        let _ = frame(&mut app, &ctx, size);
        let txt = wait_frame_ready(&mut app, &ctx, size);

        // Verify mandatory rendered Review fields per F5:
        // round, timestamp, category, actor (when present), target, spell, severity,
        // confidence, evidence, rendered tip, and cast highlight / cooldown pin state.
        let clock_str = crate::util::clock(mist.at_ms);
        assert!(
            txt.contains("ROUND 1"),
            "slug {} missing ROUND 1",
            case.slug
        );
        assert!(
            txt.contains(&clock_str),
            "slug {} missing timestamp `{clock_str}` in rendered UI:\n{txt}",
            case.slug
        );
        assert!(
            txt.contains(mist.cat.label()),
            "slug {} missing category `{}` in rendered UI:\n{txt}",
            case.slug,
            mist.cat.label()
        );
        assert!(
            txt.contains(mist.impact.label()),
            "slug {} missing severity `{}` in rendered UI:\n{txt}",
            case.slug,
            mist.impact.label()
        );
        if let Some(who) = &mist.who {
            assert!(
                txt.contains(who),
                "slug {} missing actor `{who}` in rendered UI:\n{txt}",
                case.slug
            );
        }
        assert!(
            txt.contains(&mist.text),
            "slug {} missing evidence `{}` in rendered UI:\n{txt}",
            case.slug,
            mist.text
        );
        assert!(
            txt.contains("NEXT MATCH"),
            "slug {} missing NEXT MATCH tip",
            case.slug
        );
        assert!(
            !mist.tip.trim().is_empty() && txt.contains(&mist.tip),
            "slug {} missing full tip `{}` in rendered UI:\n{txt}",
            case.slug,
            mist.tip
        );
        assert!(
            txt.contains(&format!("CASTS AROUND {clock_str}")),
            "slug {} missing CASTS AROUND {clock_str} panel",
            case.slug
        );
        assert!(
            txt.contains(&format!("YOUR KEY COOLDOWNS AT {clock_str}")),
            "slug {} missing YOUR KEY COOLDOWNS AT {clock_str} panel",
            case.slug
        );
        assert_eq!(
            mist.spell.as_deref(),
            Some(case.expected_spell),
            "slug {} must carry structured spell `{}`",
            case.slug,
            case.expected_spell
        );
        assert!(
            txt.contains(case.expected_spell),
            "slug {} missing expected spell `{}` in rendered UI:\n{txt}",
            case.slug,
            case.expected_spell
        );
        if let Some(tgt) = case.expected_target {
            assert_eq!(
                mist.target.as_deref(),
                Some(tgt),
                "slug {} structured target mismatch",
                case.slug
            );
            let line = format!("Target: {tgt}");
            assert!(
                txt.contains(&line),
                "slug {} missing `{line}` in rendered UI:\n{txt}",
                case.slug
            );
        } else {
            assert!(
                mist.target.is_none(),
                "non-targeted slug {} must have target=None, got {:?}",
                case.slug,
                mist.target
            );
        }
        if case.expect_low_confidence {
            assert!(
                mist.confidence.eq_ignore_ascii_case("low"),
                "slug {} expected low confidence model, got `{}`",
                case.slug,
                mist.confidence
            );
            assert!(
                txt.contains("LOW CONFIDENCE"),
                "slug {} missing LOW CONFIDENCE badge:\n{txt}",
                case.slug
            );
        } else {
            assert!(
                !mist.confidence.eq_ignore_ascii_case("low"),
                "slug {} unexpectedly marked low confidence",
                case.slug
            );
        }

        // Verify cast highlight & cooldown pin state where applicable.
        let r0 = app.report.matches[0].rounds[0].clone();
        if r0
            .cooldowns
            .iter()
            .any(|c| c.spell == case.expected_spell && c.cd_ms > 0)
        {
            let pinned = crate::review_view::key_cooldowns(&r0, Some(case.expected_spell));
            assert!(
                pinned.iter().any(|c| c.spell == case.expected_spell),
                "slug {} expected `{}` pinned in YOUR KEY COOLDOWNS grid",
                case.slug,
                case.expected_spell
            );
        }
        if let Ok(snap) = wait_timeline(&mut app, &r0) {
            let (rows, _) =
                snap.casts_around(mist.at_ms, 12, Some(case.expected_spell), Some(&mist.text));
            let expect_cast_highlight = matches!(
                case.slug,
                "kick.miss"
                    | "ctl.wakeup"
                    | "ctl.blocked"
                    | "ctl.empty"
                    | "clr.slow"
                    | "clr.curse_slow"
                    | "clr.haven_slow"
                    | "cd.shelf"
                    | "trk.calm"
                    | "brst.whiff"
                    | "brst.mitigated"
                    | "brst.sealed"
                    | "brst.bounce"
                    | "brst.solo"
            );
            if expect_cast_highlight {
                assert!(
                    rows.iter().any(|row| {
                        row.you && row.spell == case.expected_spell && row.offset.abs() <= 250
                    }),
                    "slug {} expected highlighted owner cast `{}` within +-250 ms in CASTS AROUND; rows={:?}",
                    case.slug,
                    case.expected_spell,
                    rows.iter()
                        .map(|r| (r.you, r.offset, &r.spell))
                        .collect::<Vec<_>>()
                );
            }
        }

        drop(app);
        let _ = fs::remove_dir_all(&dir);
    }
}

#[test]
fn t07_review_sync_deaths_tab_settings_grid_legacy_target_and_boundaries() {
    let dir = temp_dir("sync-and-bounds");
    let logs = dir.join("Logs");
    fs::create_dir_all(&logs).unwrap();

    // Rich round with High (`ctl.blocked`), Opportunity (`brst.whiff`), and non-lethal Survival (`sav.redline`)
    let players: &[PlayerSpec<'_>] = &[
        ("Player-0", 0, 64, &[], &[]),
        ("Player-1", 0, 256, &[], &[]),
        ("Player-2", 1, 264, &[], &[]),
        ("Player-3", 1, 71, &[], &[]),
    ];
    let log = build_round(
        BUILD_1217,
        "2v2",
        players,
        &[
            cast_ok(
                2_000,
                "Player-0",
                "0x511",
                "Player-0",
                "0x511",
                55342,
                "Mirror Image",
                "0x40",
            ),
            cast_ok(
                2_100,
                "Player-0",
                "0x511",
                "Player-0",
                "0x511",
                110959,
                "Greater Invisibility",
                "0x40",
            ),
            // 1. High severity: proactive Grounding Totem ctl.blocked at 11.5 s
            cast_ok(
                10_000,
                "Player-2",
                "0x548",
                "0000000000000000",
                "0x80000000",
                204336,
                "Grounding Totem",
                "0x8",
            ),
            format!(
                "{}  SPELL_SUMMON,Player-2,\"Sham\",0x548,0x0,Creature-0-4216-2563-14034-5925-00001428E8,\"Grounding Totem\",0xa28,0x0,204336,\"Grounding Totem\",0x8",
                ts(10_000)
            ),
            cast_ok(
                11_500,
                "Player-0",
                "0x511",
                "Creature-0-4216-2563-14034-5925-00001428E8",
                "0x12148",
                118,
                "Polymorph",
                "0x40",
            ),
            missed(
                11_500,
                "Player-0",
                "0x511",
                "Creature-0-4216-2563-14034-5925-00001428E8",
                "0x12148",
                118,
                "Polymorph",
                "0x40",
                "IMMUNE",
            ),
            // 2. Second High severity: ctl.walled Polymorph into full sheep DR at 13.5..15.0 s
            aura_on(
                13_000,
                "Player-3",
                "0x548",
                "Player-3",
                "0x548",
                118,
                "Polymorph",
                "0x40",
                "DEBUFF",
            ),
            aura_off(
                13_400,
                "Player-3",
                "0x548",
                "Player-3",
                "0x548",
                118,
                "Polymorph",
                "0x40",
                "DEBUFF",
            ),
            aura_on(
                13_800,
                "Player-3",
                "0x548",
                "Player-3",
                "0x548",
                118,
                "Polymorph",
                "0x40",
                "DEBUFF",
            ),
            aura_off(
                14_200,
                "Player-3",
                "0x548",
                "Player-3",
                "0x548",
                118,
                "Polymorph",
                "0x40",
                "DEBUFF",
            ),
            missed(
                14_600,
                "Player-0",
                "0x511",
                "Player-3",
                "0x548",
                118,
                "Polymorph",
                "0x40",
                "IMMUNE",
            ),
            // 3. Opportunity severity: brst.whiff Glacial Spike at 16.0 s
            cast_ok(
                16_000,
                "Player-0",
                "0x511",
                "Player-3",
                "0x548",
                199786,
                "Glacial Spike",
                "0x10",
            ),
            // 3. Non-lethal Survival: sav.redline Ice Barrier at 22.0..24.0 s
            dmg(
                22_000,
                "Player-3",
                "0x548",
                "Player-0",
                "0x511",
                12294,
                "Mortal Strike",
                "0x1",
                30_000,
                100_000,
                10.0,
                10.0,
                20_000,
                -1,
            ),
            dmg(
                23_000,
                "Player-3",
                "0x548",
                "Player-0",
                "0x511",
                12294,
                "Mortal Strike",
                "0x1",
                28_000,
                100_000,
                10.0,
                10.0,
                15_000,
                -1,
            ),
            dmg(
                24_000,
                "Player-3",
                "0x548",
                "Player-0",
                "0x511",
                12294,
                "Mortal Strike",
                "0x1",
                26_000,
                100_000,
                10.0,
                10.0,
                15_000,
                -1,
            ),
            dmg(
                25_500,
                "Player-3",
                "0x548",
                "Player-0",
                "0x511",
                12294,
                "Mortal Strike",
                "0x1",
                80_000,
                100_000,
                10.0,
                10.0,
                1_000,
                -1,
            ),
        ],
        45_000,
    );
    let log_file = logs.join("WoWCombatLog-sync.txt");
    fs::write(&log_file, &log).unwrap();
    // Duplicate import must produce zero duplicate matches/rounds/mistakes.
    engine::import(&logs, dir.join("coach.sqlite")).unwrap();
    engine::import(&logs, dir.join("coach.sqlite")).unwrap();

    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let args = crate::Args {
        no_detect: true,
        logs: Some(logs.clone()),
        ..Default::default()
    };
    let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());
    wait_db(&mut app);
    assert_eq!(
        app.report.matches.len(),
        1,
        "duplicate import must not duplicate matches"
    );
    assert_eq!(app.report.matches[0].rounds.len(), 1);

    // 1. Check Review at both 1180x720 and 1440x900
    app.page = Page::Review;
    app.set_round(0);
    for size in [egui::vec2(1180.0, 720.0), egui::vec2(1440.0, 900.0)] {
        let _ = frame(&mut app, &ctx, size);
        let txt = wait_frame_ready(&mut app, &ctx, size);
        assert!(txt.contains("Target: Enemy Resto Shaman"), "{txt}");
        assert!(txt.contains("Glacial Spike"), "{txt}");
        assert!(txt.contains("0:22 · LOW HP SAVE"), "{txt}");
        if size.y >= 900.0 {
            assert!(txt.contains("Ice Barrier"), "{txt}");
        }
    }

    // 2. ImpactFilter::CriticalHigh syncs Review feed + Timeline + `[`/`]` stepping
    app.review_impact_filter = ImpactFilter::CriticalHigh;
    let txt_hi = wait_frame_ready(&mut app, &ctx, egui::vec2(1440.0, 900.0));
    assert!(
        txt_hi.contains("Polymorph"),
        "High ctl.blocked / ctl.walled must remain visible"
    );
    assert!(
        !txt_hi.contains("Ice Barrier was estimated ready"),
        "Opportunity sav.redline must be filtered out under Critical+High"
    );
    // Strict non-vacuous `[` and `]` stepping: focus MUST be Some, MUST move between
    // Critical+High mistakes, and MUST never land on Opportunity mistakes.
    let ui_ms = model::mistakes(&app.report.matches[0].rounds[0], false);
    let crit_hi_keys: Vec<String> = ui_ms
        .iter()
        .filter(|m| matches!(m.impact, model::Impact::Critical | model::Impact::High))
        .map(|m| m.key())
        .collect();
    assert!(
        crit_hi_keys.len() >= 2,
        "sync fixture must have >= 2 Critical/High mistakes to verify non-vacuous stepping, got {:?}",
        crit_hi_keys
    );
    app.focus = Some(Focus {
        round: 0,
        at_ms: ui_ms
            .iter()
            .find(|m| m.key() == crit_hi_keys[0])
            .unwrap()
            .at_ms,
        pick: Some(crit_hi_keys[0].clone()),
        pick_identity: None,
        moment_identity: None,
        since: 0.0,
    });
    press(&mut app, &ctx, Key::CloseBracket);
    let after_next = app
        .focus
        .as_ref()
        .and_then(|f| f.pick.clone())
        .expect("`]` must keep an active focused mistake");
    assert_ne!(
        after_next, crit_hi_keys[0],
        "`]` must advance focus to the next Critical/High mistake"
    );
    assert!(
        crit_hi_keys.contains(&after_next),
        "`]` landed outside Critical/High mistakes: {after_next}"
    );
    press(&mut app, &ctx, Key::OpenBracket);
    let after_prev = app
        .focus
        .as_ref()
        .and_then(|f| f.pick.clone())
        .expect("`[` must keep an active focused mistake");
    assert_eq!(
        after_prev, crit_hi_keys[0],
        "`[` must step focus back to the first Critical/High mistake"
    );

    // 3. Deaths tab with 0 deaths omits non-lethal sav.redline
    app.review_impact_filter = ImpactFilter::All;
    app.tab = ReviewTab::Deaths;
    let txt_deaths = wait_frame_ready(&mut app, &ctx, egui::vec2(1440.0, 900.0));
    assert!(txt_deaths.contains("You did not die in this round."));
    assert!(!txt_deaths.contains("Ice Barrier was estimated ready"));

    // 4. Settings -> Coaching Rules sub-tab exposes all 7 groups, 29 labels (incl. P3 renames), and 12 SYNTHETIC badges
    app.page = Page::Settings;
    app.settings_tab = crate::app::SettingsTab::Rules;
    let _ = frame(&mut app, &ctx, egui::vec2(1440.0, 2400.0));
    let txt_settings = frame(&mut app, &ctx, egui::vec2(1440.0, 2400.0));
    for g in RuleGroup::ALL {
        assert!(
            txt_settings.contains(&g.label().to_uppercase()),
            "Settings missing group header {}: {txt_settings}",
            g.label()
        );
    }
    for r in COACH_RULES {
        assert!(
            txt_settings.contains(r.label),
            "Settings missing rule label `{}` ({})",
            r.label,
            r.slug
        );
    }
    assert!(txt_settings.contains("Kick locked nobody out"));
    assert!(txt_settings.contains("Slow decurse"));
    assert!(txt_settings.contains("Slow Sanctuary"));
    let synth_count = txt_settings
        .lines()
        .filter(|line| line.trim() == "SYNTHETIC")
        .count();
    assert_eq!(
        synth_count, 12,
        "Settings must render exactly 12 SYNTHETIC indicators, got {synth_count}"
    );

    // 5. Legacy v9 Kick row with target_participant=None renders "Target: Unknown" in actual Review UI (C6/F5)
    let mut legacy_round = engine::Round {
        id: "legacy-v9-kick".into(),
        rules: (9, DATA_REVISION),
        duration_ms: 45_000,
        active_ms: 40_000,
        complete: true,
        kicks: vec![engine::Kick {
            at_ms: 10_000,
            spell: "Kick".into(),
            target: engine::Spec {
                id: 71,
                class: "Warrior".into(),
                name: "Arms".into(),
            },
            target_participant: None,
            landed: false,
            reason: "Target logged no cast in the prior 5 s.".into(),
            precognition: false,
            outcome: Some(engine::KickOutcome::NoRecentCast),
        }],
        ..Default::default()
    };
    legacy_round.replay.build = BUILD_1217.into();
    let legacy_mistakes = model::mistakes(&legacy_round, false);
    assert_eq!(
        legacy_mistakes[0].target.as_deref(),
        Some("Unknown"),
        "C6: legacy Kick without target_participant must resolve Target: Unknown"
    );
    app.report.matches.push(std::sync::Arc::new(engine::Match {
        id: "legacy-v9-match".into(),
        date: "2026-12-28 19:00".into(),
        map: "Nagrand Arena".into(),
        bracket: engine::Bracket::Arena2v2,
        own: engine::Spec {
            id: 261,
            class: "Rogue".into(),
            name: "Subtlety".into(),
        },
        result: engine::Outcome::Loss,
        duration_ms: 45_000,
        reason: String::new(),
        complete: true,
        findings: Vec::new(),
        rounds: vec![legacy_round],
    }));
    app.sel = Some(app.report.matches.len() - 1);
    app.round = 0;
    app.focus = None;
    app.page = Page::Review;
    app.tab = ReviewTab::Mistakes;
    app.review_impact_filter = ImpactFilter::All;
    let _ = frame(&mut app, &ctx, egui::vec2(1440.0, 900.0));
    let txt_legacy = wait_frame_ready(&mut app, &ctx, egui::vec2(1440.0, 900.0));
    assert!(
        txt_legacy.contains("Target: Unknown"),
        "F5: legacy v9 row must actually render `Target: Unknown` in desktop Review UI:\n{txt_legacy}"
    );
    assert!(
        txt_legacy.contains("Kick"),
        "F5: legacy v9 row must render spell `Kick` in Review UI:\n{txt_legacy}"
    );

    // 6. Unverified build (12.1.8) shows exact pause notice copy (F5)
    let unv_log = build_round(
        "12.1.8",
        "2v2",
        players,
        &[cast_ok(
            10_000,
            "Player-0",
            "0x511",
            "Player-3",
            "0x548",
            199786,
            "Glacial Spike",
            "0x10",
        )],
        45_000,
    );
    let dir2 = temp_dir("unverified-bg");
    let logs2 = dir2.join("Logs");
    fs::create_dir_all(&logs2).unwrap();
    fs::write(logs2.join("WoWCombatLog-unv.txt"), unv_log).unwrap();
    engine::import(&logs2, dir2.join("coach.sqlite")).unwrap();
    let mut app2 = App::new(
        &cc,
        crate::Args {
            no_detect: true,
            logs: Some(logs2),
            ..Default::default()
        },
        dir2.clone(),
        std::time::Instant::now(),
    );
    wait_db(&mut app2);
    app2.page = Page::Review;
    app2.set_round(0);
    let _ = frame(&mut app2, &ctx, egui::vec2(1440.0, 900.0));
    let txt_unv = wait_frame_ready(&mut app2, &ctx, egui::vec2(1440.0, 900.0));
    assert!(
        txt_unv.contains("Analysis unavailable for build 12.1.8. Coaching pauses until this patch's spell tables are verified"),
        "F5: unverified build must render exact pause copy:\n{txt_unv}"
    );

    drop(app2);
    drop(app);
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&dir2);
}

#[test]
fn t07_f2_f3_and_f8_rework_review_ui_checks() {
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());

    // 1. F2 rendered Review check: K1 teammate-interrupted Penance + late kick 258 ms after Power Word: Radiance
    // Must emit ZERO false "Penance channel was not interrupted" cards on screen.
    let f2_dir = temp_dir("f2-k1-review");
    let f2_logs = f2_dir.join("Logs");
    fs::create_dir_all(&f2_logs).unwrap();
    let f2_players: &[PlayerSpec<'_>] = &[
        ("Player-0", 0, 261, &[], &[]),
        ("Player-1", 0, 71, &[], &[]),
        ("Player-2", 1, 256, &[], &[]),
        ("Player-3", 1, 64, &[], &[]),
    ];
    let f2_log = build_round(
        BUILD_1217,
        "2v2",
        f2_players,
        &[
            // K1: Penance at 10.0s, teammate Pummel interrupts at 10.4s, owner kicks at 11.2s
            cast_ok(
                10_000, "Player-2", "0x548", "Player-3", "0x548", 47540, "Penance", "0x2",
            ),
            format!(
                "{}  SPELL_INTERRUPT,Player-1,\"Ally\",0x514,0x0,Player-2,\"Priest\",0x548,0x0,6552,\"Pummel\",0x1,47540,\"Penance\",2",
                ts(10_400)
            ),
            cast_ok(
                11_200, "Player-0", "0x511", "Player-2", "0x548", 1766, "Kick", "0x1",
            ),
            // Real-log Radiance-258ms pattern: Penance at 20.0s, Radiance at 20.4s, owner kicks at 20.658s
            cast_ok(
                20_000, "Player-2", "0x548", "Player-3", "0x548", 47540, "Penance", "0x2",
            ),
            cast_ok(
                20_400,
                "Player-2",
                "0x548",
                "Player-3",
                "0x548",
                194509,
                "Power Word: Radiance",
                "0x2",
            ),
            cast_ok(
                20_658, "Player-0", "0x511", "Player-2", "0x548", 1766, "Kick", "0x1",
            ),
        ],
        45_000,
    );
    fs::write(f2_logs.join("WoWCombatLog-f2.txt"), f2_log).unwrap();
    engine::import(&f2_logs, f2_dir.join("coach.sqlite")).unwrap();
    let mut app_f2 = App::new(
        &cc,
        crate::Args {
            no_detect: true,
            logs: Some(f2_logs),
            ..Default::default()
        },
        f2_dir.clone(),
        std::time::Instant::now(),
    );
    wait_db(&mut app_f2);
    app_f2.page = Page::Review;
    app_f2.set_round(0);
    let _ = frame(&mut app_f2, &ctx, egui::vec2(1440.0, 900.0));
    let txt_f2 = wait_frame_ready(&mut app_f2, &ctx, egui::vec2(1440.0, 900.0));
    assert!(
        !txt_f2.contains("Penance channel was not interrupted"),
        "F2: teammate-interrupted Penance and late kick after Radiance must never emit stale Penance card:\n{txt_f2}"
    );
    drop(app_f2);
    let _ = fs::remove_dir_all(&f2_dir);

    // 2. Omit-PartialAoE rendered Review check: B1 Leg Sweep stuns two enemies while a third has Divine Shield.
    // Partial-AoE-block coaching is deferred -> MUST render clean Review (0 ctl.blocked cards, never High full miss).
    let f3_dir = temp_dir("f3-b1-review");
    let f3_logs = f3_dir.join("Logs");
    fs::create_dir_all(&f3_logs).unwrap();
    let f3_players: &[PlayerSpec<'_>] = &[
        ("Player-0", 0, 269, &[], &[]), // Owner Windwalker Monk
        ("Player-1", 0, 64, &[], &[]),  // Ally Frost Mage
        ("Player-2", 0, 256, &[], &[]), // Ally Disc Priest
        ("Player-3", 1, 70, &[], &[]),  // Enemy Ret Paladin (Divine Shield)
        ("Player-4", 1, 256, &[], &[]), // Enemy Disc Priest (stunned)
        ("Player-5", 1, 64, &[], &[]),  // Enemy Frost Mage (stunned)
    ];
    let f3_log = build_round(
        BUILD_1217,
        "3v3",
        f3_players,
        &[
            aura_on(
                10_000,
                "Player-3",
                "0x548",
                "Player-3",
                "0x548",
                642,
                "Divine Shield",
                "0x2",
                "BUFF",
            ),
            cast_ok(
                12_000,
                "Player-0",
                "0x511",
                "0000000000000000",
                "0x80000000",
                119381,
                "Leg Sweep",
                "0x1",
            ),
            aura_on(
                12_010,
                "Player-0",
                "0x511",
                "Player-4",
                "0x548",
                119381,
                "Leg Sweep",
                "0x1",
                "DEBUFF",
            ),
            aura_on(
                12_015,
                "Player-0",
                "0x511",
                "Player-5",
                "0x548",
                119381,
                "Leg Sweep",
                "0x1",
                "DEBUFF",
            ),
            missed(
                12_020,
                "Player-0",
                "0x511",
                "Player-3",
                "0x548",
                119381,
                "Leg Sweep",
                "0x1",
                "IMMUNE",
            ),
            aura_off(
                15_000,
                "Player-0",
                "0x511",
                "Player-4",
                "0x548",
                119381,
                "Leg Sweep",
                "0x1",
                "DEBUFF",
            ),
            aura_off(
                15_000,
                "Player-0",
                "0x511",
                "Player-5",
                "0x548",
                119381,
                "Leg Sweep",
                "0x1",
                "DEBUFF",
            ),
            aura_off(
                18_000,
                "Player-3",
                "0x548",
                "Player-3",
                "0x548",
                642,
                "Divine Shield",
                "0x2",
                "BUFF",
            ),
        ],
        45_000,
    );
    fs::write(f3_logs.join("WoWCombatLog-f3.txt"), f3_log).unwrap();
    engine::import(&f3_logs, f3_dir.join("coach.sqlite")).unwrap();
    let mut app_f3 = App::new(
        &cc,
        crate::Args {
            no_detect: true,
            logs: Some(f3_logs),
            ..Default::default()
        },
        f3_dir.clone(),
        std::time::Instant::now(),
    );
    wait_db(&mut app_f3);
    app_f3.page = Page::Review;
    app_f3.set_round(0);
    let r_f3 = &app_f3.report.matches[0].rounds[0];
    assert!(
        engine::round_mistakes(r_f3, false).is_empty(),
        "Omit-PartialAoE: B1 partial Leg Sweep must emit 0 mistakes"
    );
    let _ = frame(&mut app_f3, &ctx, egui::vec2(1440.0, 900.0));
    let txt_f3 = wait_frame_ready(&mut app_f3, &ctx, egui::vec2(1440.0, 900.0));
    assert!(
        txt_f3.contains("Clean round. No mistakes flagged."),
        "Omit-PartialAoE: B1 partial Leg Sweep must render clean Review:\n{txt_f3}"
    );
    assert!(
        !txt_f3.contains("HIGH IMPACT")
            && !txt_f3.contains("hold Leg Sweep until Divine Shield ends"),
        "Omit-PartialAoE: B1 must never render High-impact full CC miss:\n{txt_f3}"
    );
    drop(app_f3);
    let _ = fs::remove_dir_all(&f3_dir);

    // 3. F8 1180x720 check: full trk.held next-match tip must render WITHOUT elision or clip at 1180x720.
    let cases = build_29_slug_cases();
    let trk_held = cases.iter().find(|c| c.slug == "trk.held").unwrap();
    let f8_dir = temp_dir("f8-trk-held-1180x720");
    let f8_logs = f8_dir.join("Logs");
    fs::create_dir_all(&f8_logs).unwrap();
    fs::write(f8_logs.join("WoWCombatLog-f8.txt"), &trk_held.log).unwrap();
    engine::import(&f8_logs, f8_dir.join("coach.sqlite")).unwrap();
    let mut app_f8 = App::new(
        &cc,
        crate::Args {
            no_detect: true,
            logs: Some(f8_logs),
            ..Default::default()
        },
        f8_dir.clone(),
        std::time::Instant::now(),
    );
    wait_db(&mut app_f8);
    app_f8.page = Page::Review;
    app_f8.set_round(0);
    let mist_f8 = model::mistakes(&app_f8.report.matches[0].rounds[0], false)
        .into_iter()
        .find(|m| m.rule.as_deref() == Some("trk.held"))
        .expect("trk.held must emit");
    let size_720 = egui::vec2(1180.0, 720.0);
    let _ = wait_frame_ready(&mut app_f8, &ctx, size_720);
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(Default::default(), size_720)),
        ..Default::default()
    };
    let mut host = eframe::Frame::_new_kittest();
    let mut out = ctx.run_ui(input, |ui| eframe::App::ui(&mut app_f8, ui, &mut host));
    out.textures_delta.clear();
    let mut found_next_match = false;
    fn inspect_next_match(shape: &egui::Shape, clip: egui::Rect, tip: &str, found: &mut bool) {
        match shape {
            egui::Shape::Text(t) if t.galley.text().starts_with("NEXT MATCH") => {
                *found = true;
                assert!(
                    t.galley.text().contains(tip),
                    "F8: NEXT MATCH galley missing full tip: `{}`",
                    t.galley.text()
                );
                assert!(
                    !t.galley.elided,
                    "F8: NEXT MATCH tip was elided/truncated at 1180x720: `{}`",
                    t.galley.text()
                );
                let bottom = t.pos.y + t.galley.size().y;
                assert!(
                    bottom <= clip.bottom() + 1.0,
                    "F8: NEXT MATCH tip clipped vertically at 1180x720 (bottom={bottom}, clip={})",
                    clip.bottom()
                );
            }
            egui::Shape::Vec(v) => v
                .iter()
                .for_each(|s| inspect_next_match(s, clip, tip, found)),
            _ => {}
        }
    }
    for cs in &out.shapes {
        inspect_next_match(&cs.shape, cs.clip_rect, &mist_f8.tip, &mut found_next_match);
    }
    assert!(
        found_next_match,
        "F8: did not find rendered NEXT MATCH galley for trk.held at 1180x720"
    );
    drop(app_f8);
    let _ = fs::remove_dir_all(&f8_dir);
}

/// Deterministic Visual QA fixture generator for Ticket 07 desktop `--shot` inspection.
/// Writes sanitized synthetic 12.1.7 logs to `$env:TEMP\nem-qa-logs`.
#[test]
#[ignore]
fn write_visual_qa_fixture_logs() {
    let logs_dir = std::env::temp_dir().join("nem-qa-logs");
    let _ = fs::remove_dir_all(&logs_dir);
    fs::create_dir_all(&logs_dir).unwrap();

    // Rich 3v3 round with targeted mistakes (brst.whiff Secret Technique, kick.miss NoRecentCast,
    // ctl.blocked proactive Grounding Totem), non-lethal sav.redline (0 deaths so Shot 3 verifies
    // `Deaths 0` omits non-lethal survival cards), and casts around focus timestamps so Shot 2
    // visually shows `CASTS AROUND` highlight + `YOUR KEY COOLDOWNS AT` pin.
    let players: &[PlayerSpec<'_>] = &[
        ("Player-0", 0, 261, &[], &[]), // Owner Sub Rogue
        ("Player-1", 0, 64, &[], &[]),  // Ally Frost Mage
        ("Player-2", 0, 256, &[], &[]), // Ally Disc Priest
        ("Player-3", 1, 71, &[], &[]),  // Enemy Arms Warrior
        ("Player-4", 1, 264, &[], &[]), // Enemy Resto Shaman
        ("Player-5", 1, 265, &[], &[]), // Enemy Affliction Warlock
    ];
    let log = build_round(
        BUILD_1217,
        "3v3",
        players,
        &[
            // Early engagement + enemy casts
            dmg(
                5_000,
                "Player-0",
                "0x511",
                "Player-3",
                "0x548",
                185438,
                "Shadowstrike",
                "0x1",
                92_000,
                100_000,
                10.0,
                10.0,
                8_000,
                -1,
            ),
            cast_ok(
                8_500,
                "Player-0",
                "0x511",
                "Player-3",
                "0x548",
                185313,
                "Shadow Dance",
                "0x1",
            ),
            // Focus #1 (at 10.0 s): brst.whiff Secret Technique on Enemy Arms Warrior
            cast_ok(
                10_000,
                "Player-0",
                "0x511",
                "Player-3",
                "0x548",
                280719,
                "Secret Technique",
                "0x1",
            ),
            cast_start(11_000, "Player-5", "0x548", 5782, "Fear", "0x20"),
            // Focus #2 (at 14.0 s): kick.miss NoRecentCast on Enemy Arms Warrior
            cast_ok(
                14_000, "Player-0", "0x511", "Player-3", "0x548", 1766, "Kick", "0x1",
            ),
            // Focus #3 (at 18.0 s): brst.parry into Die by the Sword on Enemy Arms Warrior
            aura_on(
                17_000,
                "Player-3",
                "0x548",
                "Player-3",
                "0x548",
                118038,
                "Die by the Sword",
                "0x1",
                "BUFF",
            ),
            missed(
                18_000,
                "Player-0",
                "0x511",
                "Player-3",
                "0x548",
                196819,
                "Eviscerate",
                "0x1",
                "PARRY",
            ),
            missed(
                18_500,
                "Player-0",
                "0x511",
                "Player-3",
                "0x548",
                185438,
                "Shadowstrike",
                "0x1",
                "PARRY",
            ),
            aura_off(
                22_000,
                "Player-3",
                "0x548",
                "Player-3",
                "0x548",
                118038,
                "Die by the Sword",
                "0x1",
                "BUFF",
            ),
            // Focus #4 (at 26.0 s): non-lethal sav.redline (0 deaths in round!)
            dmg(
                26_000,
                "Player-3",
                "0x548",
                "Player-0",
                "0x511",
                12294,
                "Mortal Strike",
                "0x1",
                30_000,
                100_000,
                10.0,
                10.0,
                20_000,
                -1,
            ),
            dmg(
                27_000,
                "Player-3",
                "0x548",
                "Player-0",
                "0x511",
                12294,
                "Mortal Strike",
                "0x1",
                28_000,
                100_000,
                10.0,
                10.0,
                15_000,
                -1,
            ),
            dmg(
                28_000,
                "Player-3",
                "0x548",
                "Player-0",
                "0x511",
                12294,
                "Mortal Strike",
                "0x1",
                26_000,
                100_000,
                10.0,
                10.0,
                15_000,
                -1,
            ),
            dmg(
                29_500,
                "Player-3",
                "0x548",
                "Player-0",
                "0x511",
                12294,
                "Mortal Strike",
                "0x1",
                85_000,
                100_000,
                10.0,
                10.0,
                1_000,
                -1,
            ),
        ],
        55_000,
    );
    let out_file = logs_dir.join("WoWCombatLog-122826_190000.txt");
    fs::write(&out_file, log).unwrap();
    println!("Wrote Visual QA fixture log to {}", out_file.display());
}

/// Deterministic Rework 1 Visual QA fixture generator for Gate 2/3 rework desktop `--shot` capture.
/// Writes sanitized synthetic 12.1.7 logs into `$env:TEMP\nem-rework1-qa\`.
#[test]
#[ignore]
fn write_rework1_visual_qa_fixtures() {
    let root = std::env::temp_dir().join("nem-rework1-qa");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();

    // 1. F2 K1 + Radiance-258ms case (zero false "Penance channel was not interrupted" cards)
    let f2_dir = root.join("f2_k1").join("Logs");
    fs::create_dir_all(&f2_dir).unwrap();
    let f2_players: &[PlayerSpec<'_>] = &[
        ("Player-0", 0, 261, &[], &[]),
        ("Player-1", 0, 71, &[], &[]),
        ("Player-2", 1, 256, &[], &[]),
        ("Player-3", 1, 64, &[], &[]),
    ];
    let f2_log = build_round(
        BUILD_1217,
        "2v2",
        f2_players,
        &[
            cast_ok(
                10_000, "Player-2", "0x548", "Player-3", "0x548", 47540, "Penance", "0x2",
            ),
            format!(
                "{}  SPELL_INTERRUPT,Player-1,\"Ally\",0x514,0x0,Player-2,\"Priest\",0x548,0x0,6552,\"Pummel\",0x1,47540,\"Penance\",2",
                ts(10_400)
            ),
            cast_ok(
                11_200, "Player-0", "0x511", "Player-2", "0x548", 1766, "Kick", "0x1",
            ),
            cast_ok(
                20_000, "Player-2", "0x548", "Player-3", "0x548", 47540, "Penance", "0x2",
            ),
            cast_ok(
                20_400,
                "Player-2",
                "0x548",
                "Player-3",
                "0x548",
                194509,
                "Power Word: Radiance",
                "0x2",
            ),
            cast_ok(
                20_658, "Player-0", "0x511", "Player-2", "0x548", 1766, "Kick", "0x1",
            ),
        ],
        45_000,
    );
    fs::write(f2_dir.join("WoWCombatLog-122826_190100.txt"), f2_log).unwrap();

    // 2. F3 B1 partial AoE CC (Leg Sweep hits 2 enemies while Divine Shield blocks Enemy Ret Paladin)
    let f3_dir = root.join("f3_b1").join("Logs");
    fs::create_dir_all(&f3_dir).unwrap();
    let f3_players: &[PlayerSpec<'_>] = &[
        ("Player-0", 0, 269, &[], &[]),
        ("Player-1", 0, 64, &[], &[]),
        ("Player-2", 0, 256, &[], &[]),
        ("Player-3", 1, 70, &[], &[]),
        ("Player-4", 1, 256, &[], &[]),
        ("Player-5", 1, 64, &[], &[]),
    ];
    let f3_log = build_round(
        BUILD_1217,
        "3v3",
        f3_players,
        &[
            aura_on(
                10_000,
                "Player-3",
                "0x548",
                "Player-3",
                "0x548",
                642,
                "Divine Shield",
                "0x2",
                "BUFF",
            ),
            cast_ok(
                12_000,
                "Player-0",
                "0x511",
                "0000000000000000",
                "0x80000000",
                119381,
                "Leg Sweep",
                "0x1",
            ),
            aura_on(
                12_010,
                "Player-0",
                "0x511",
                "Player-4",
                "0x548",
                119381,
                "Leg Sweep",
                "0x1",
                "DEBUFF",
            ),
            aura_on(
                12_015,
                "Player-0",
                "0x511",
                "Player-5",
                "0x548",
                119381,
                "Leg Sweep",
                "0x1",
                "DEBUFF",
            ),
            missed(
                12_020,
                "Player-0",
                "0x511",
                "Player-3",
                "0x548",
                119381,
                "Leg Sweep",
                "0x1",
                "IMMUNE",
            ),
            aura_off(
                15_000,
                "Player-0",
                "0x511",
                "Player-4",
                "0x548",
                119381,
                "Leg Sweep",
                "0x1",
                "DEBUFF",
            ),
            aura_off(
                15_000,
                "Player-0",
                "0x511",
                "Player-5",
                "0x548",
                119381,
                "Leg Sweep",
                "0x1",
                "DEBUFF",
            ),
            aura_off(
                18_000,
                "Player-3",
                "0x548",
                "Player-3",
                "0x548",
                642,
                "Divine Shield",
                "0x2",
                "BUFF",
            ),
        ],
        45_000,
    );
    fs::write(f3_dir.join("WoWCombatLog-122826_190200.txt"), f3_log).unwrap();

    // 3. Legacy v9 Target: Unknown (import a sanitized kick.miss round into legacy_v9/Logs;
    //    capture script downgrades the stored SQLite row to version=9 with target_participant=null)
    let leg_dir = root.join("legacy_v9").join("Logs");
    fs::create_dir_all(&leg_dir).unwrap();
    let leg_players: &[PlayerSpec<'_>] = &[
        ("Player-0", 0, 261, &[], &[]),
        ("Player-1", 0, 256, &[], &[]),
        ("Player-2", 1, 71, &[], &[]),
        ("Player-3", 1, 105, &[], &[]),
    ];
    let leg_log = build_round(
        BUILD_1217,
        "2v2",
        leg_players,
        &[cast_ok(
            10_000, "Player-0", "0x511", "Player-2", "0x548", 1766, "Kick", "0x1",
        )],
        45_000,
    );
    fs::write(leg_dir.join("WoWCombatLog-122826_190300.txt"), leg_log).unwrap();

    // 4. F8 1180x720 trk.held long next-match tip
    let f8_dir = root.join("f8_trk_held").join("Logs");
    fs::create_dir_all(&f8_dir).unwrap();
    let cases = build_29_slug_cases();
    let trk_held = cases.iter().find(|c| c.slug == "trk.held").unwrap();
    fs::write(f8_dir.join("WoWCombatLog-122826_190400.txt"), &trk_held.log).unwrap();

    println!("Wrote Rework 1 Visual QA fixtures to {}", root.display());
}

#[test]
fn t07_rework4_deferred_channel_and_partial_aoe_regressions_and_supported_positives() {
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let players: &[PlayerSpec<'_>] = &[
        ("Player-0", 0, 261, &[], &[]), // Owner Sub Rogue
        ("Player-1", 0, 71, &[], &[]),  // Ally Arms Warrior
        ("Player-2", 0, 105, &[], &[]), // Ally Resto Druid
        ("Player-3", 1, 256, &[], &[]), // Enemy Disc Priest
        ("Player-4", 1, 258, &[], &[]), // Enemy Shadow Priest
        ("Player-5", 1, 63, &[], &[]),  // Enemy Fire Mage
    ];

    // 1. Audit exact R1 same-ms recast: Penance at 10_000, owner Kick at 10_682, same-source
    //    Penance recast in next log entry at 10_682, bolt 47666 at 10_900 -> 0 kick.miss,
    //    clean Mistakes tab, neutral Events tab (zero definitive channel wording).
    let r1_recast_dir = temp_dir("r4-same-ms-recast");
    let r1_recast_logs = r1_recast_dir.join("Logs");
    fs::create_dir_all(&r1_recast_logs).unwrap();
    let r1_recast_log = build_round(
        BUILD_1217,
        "3v3",
        players,
        &[
            cast_ok(
                10_000, "Player-3", "0x548", "Player-5", "0x548", 47540, "Penance", "0x2",
            ),
            cast_ok(
                10_682, "Player-0", "0x511", "Player-3", "0x548", 1766, "Kick", "0x1",
            ),
            cast_ok(
                10_682, "Player-3", "0x548", "Player-5", "0x548", 47540, "Penance", "0x2",
            ),
            dmg(
                10_900, "Player-3", "0x548", "Player-0", "0x511", 47666, "Penance", "0x2", 90_000,
                100_000, 10.0, 10.0, 5_000, -1,
            ),
        ],
        45_000,
    );
    fs::write(
        r1_recast_logs.join("WoWCombatLog-recast.txt"),
        r1_recast_log,
    )
    .unwrap();
    engine::import(&r1_recast_logs, r1_recast_dir.join("coach.sqlite")).unwrap();
    let mut app_rec = App::new(
        &cc,
        crate::Args {
            no_detect: true,
            logs: Some(r1_recast_logs),
            ..Default::default()
        },
        r1_recast_dir.clone(),
        std::time::Instant::now(),
    );
    wait_db(&mut app_rec);
    app_rec.page = Page::Review;
    app_rec.set_round(0);
    let _ = frame(&mut app_rec, &ctx, egui::vec2(1440.0, 900.0));
    let txt_rec = wait_frame_ready(&mut app_rec, &ctx, egui::vec2(1440.0, 900.0));
    assert!(
        txt_rec.contains("Clean round. No mistakes flagged."),
        "Audit R1 same-ms recast must render clean Review:\n{txt_rec}"
    );
    assert!(
        !txt_rec.contains("was not interrupted")
            && !txt_rec.contains("No interrupt on Penance")
            && !txt_rec.contains("logged no cast in the prior 5 s"),
        "Audit R1 same-ms recast must show no channel blame or substitute blame:\n{txt_rec}"
    );
    app_rec.tab = ReviewTab::Events;
    let txt_rec_ev = wait_frame_ready(&mut app_rec, &ctx, egui::vec2(1440.0, 900.0));
    assert!(
        txt_rec_ev.contains("KICKS · 0 of 1 landed")
            && txt_rec_ev.contains("No interrupt logged")
            && !txt_rec_ev.contains("was not interrupted")
            && !txt_rec_ev.contains("No interrupt on Penance"),
        "Events tab must use neutral factual wording:\n{txt_rec_ev}"
    );
    drop(app_rec);
    let _ = fs::remove_dir_all(&r1_recast_dir);

    // 2. Audit exact R1 same-ms Storm Bolt CC: Penance at 10_000, Kick at 10_682, Storm Bolt aura
    //    at 10_682, bolt 47666 at 10_900 -> 0 kick.miss, clean Review, neutral Events.
    let r1_cc_dir = temp_dir("r4-same-ms-cc");
    let r1_cc_logs = r1_cc_dir.join("Logs");
    fs::create_dir_all(&r1_cc_logs).unwrap();
    let r1_cc_log = build_round(
        BUILD_1217,
        "3v3",
        players,
        &[
            cast_ok(
                10_000, "Player-3", "0x548", "Player-5", "0x548", 47540, "Penance", "0x2",
            ),
            cast_ok(
                10_682, "Player-0", "0x511", "Player-3", "0x548", 1766, "Kick", "0x1",
            ),
            aura_on(
                10_682,
                "Player-1",
                "0x514",
                "Player-3",
                "0x548",
                132169,
                "Storm Bolt",
                "0x1",
                "DEBUFF",
            ),
            dmg(
                10_900, "Player-3", "0x548", "Player-0", "0x511", 47666, "Penance", "0x2", 90_000,
                100_000, 10.0, 10.0, 5_000, -1,
            ),
        ],
        45_000,
    );
    fs::write(r1_cc_logs.join("WoWCombatLog-cc.txt"), r1_cc_log).unwrap();
    engine::import(&r1_cc_logs, r1_cc_dir.join("coach.sqlite")).unwrap();
    let mut app_cc = App::new(
        &cc,
        crate::Args {
            no_detect: true,
            logs: Some(r1_cc_logs),
            ..Default::default()
        },
        r1_cc_dir.clone(),
        std::time::Instant::now(),
    );
    wait_db(&mut app_cc);
    app_cc.page = Page::Review;
    app_cc.set_round(0);
    let _ = frame(&mut app_cc, &ctx, egui::vec2(1440.0, 900.0));
    let txt_cc = wait_frame_ready(&mut app_cc, &ctx, egui::vec2(1440.0, 900.0));
    assert!(
        txt_cc.contains("Clean round. No mistakes flagged."),
        "{txt_cc}"
    );
    drop(app_cc);
    let _ = fs::remove_dir_all(&r1_cc_dir);

    // 3. Audit exact R3 (10_000 cast, 10_001 immune, 10_399 stun, 10_402 immune) AND
    //    Audit exact R3a (10_000 & 10_020 competing casts, 10_300 stun, 10_399 & 10_421 immunes)
    //    -> BOTH render Clean round (0 ctl.blocked cards).
    let aoe_players: &[PlayerSpec<'_>] = &[
        ("Player-0", 0, 269, &[], &[]),
        ("Player-1", 0, 64, &[], &[]),
        ("Player-2", 0, 256, &[], &[]),
        ("Player-3", 1, 70, &[], &[]),
        ("Player-4", 1, 64, &[], &[]),
        ("Player-5", 1, 256, &[], &[]),
    ];
    for (tag, body) in [
        (
            "r4-aoe-r3",
            vec![
                aura_on(
                    8_000,
                    "Player-3",
                    "0x548",
                    "Player-3",
                    "0x548",
                    642,
                    "Divine Shield",
                    "0x2",
                    "BUFF",
                ),
                aura_on(
                    8_000,
                    "Player-4",
                    "0x548",
                    "Player-4",
                    "0x548",
                    45438,
                    "Ice Block",
                    "0x10",
                    "BUFF",
                ),
                cast_ok(
                    10_000,
                    "Player-0",
                    "0x511",
                    "0000000000000000",
                    "0x80000000",
                    119381,
                    "Leg Sweep",
                    "0x1",
                ),
                missed(
                    10_001,
                    "Player-0",
                    "0x511",
                    "Player-3",
                    "0x548",
                    119381,
                    "Leg Sweep",
                    "0x1",
                    "IMMUNE",
                ),
                aura_on(
                    10_399,
                    "Player-0",
                    "0x511",
                    "Player-5",
                    "0x548",
                    119381,
                    "Leg Sweep",
                    "0x1",
                    "DEBUFF",
                ),
                missed(
                    10_402,
                    "Player-0",
                    "0x511",
                    "Player-4",
                    "0x548",
                    119381,
                    "Leg Sweep",
                    "0x1",
                    "IMMUNE",
                ),
                aura_off(
                    13_399,
                    "Player-0",
                    "0x511",
                    "Player-5",
                    "0x548",
                    119381,
                    "Leg Sweep",
                    "0x1",
                    "DEBUFF",
                ),
            ],
        ),
        (
            "r4-aoe-r3a",
            vec![
                aura_on(
                    8_000,
                    "Player-3",
                    "0x548",
                    "Player-3",
                    "0x548",
                    642,
                    "Divine Shield",
                    "0x2",
                    "BUFF",
                ),
                aura_on(
                    8_000,
                    "Player-4",
                    "0x548",
                    "Player-4",
                    "0x548",
                    45438,
                    "Ice Block",
                    "0x10",
                    "BUFF",
                ),
                cast_ok(
                    10_000,
                    "Player-0",
                    "0x511",
                    "0000000000000000",
                    "0x80000000",
                    119381,
                    "Leg Sweep",
                    "0x1",
                ),
                cast_ok(
                    10_020,
                    "Player-0",
                    "0x511",
                    "0000000000000000",
                    "0x80000000",
                    119381,
                    "Leg Sweep",
                    "0x1",
                ),
                aura_on(
                    10_300,
                    "Player-0",
                    "0x511",
                    "Player-5",
                    "0x548",
                    119381,
                    "Leg Sweep",
                    "0x1",
                    "DEBUFF",
                ),
                missed(
                    10_399,
                    "Player-0",
                    "0x511",
                    "Player-3",
                    "0x548",
                    119381,
                    "Leg Sweep",
                    "0x1",
                    "IMMUNE",
                ),
                missed(
                    10_421,
                    "Player-0",
                    "0x511",
                    "Player-4",
                    "0x548",
                    119381,
                    "Leg Sweep",
                    "0x1",
                    "IMMUNE",
                ),
                aura_off(
                    13_300,
                    "Player-0",
                    "0x511",
                    "Player-5",
                    "0x548",
                    119381,
                    "Leg Sweep",
                    "0x1",
                    "DEBUFF",
                ),
            ],
        ),
    ] {
        let dir = temp_dir(tag);
        let logs = dir.join("Logs");
        fs::create_dir_all(&logs).unwrap();
        let log = build_round(BUILD_1217, "3v3", aoe_players, &body, 45_000);
        fs::write(logs.join("WoWCombatLog-aoe.txt"), log).unwrap();
        engine::import(&logs, dir.join("coach.sqlite")).unwrap();
        let mut app_aoe = App::new(
            &cc,
            crate::Args {
                no_detect: true,
                logs: Some(logs),
                ..Default::default()
            },
            dir.clone(),
            std::time::Instant::now(),
        );
        wait_db(&mut app_aoe);
        app_aoe.page = Page::Review;
        app_aoe.set_round(0);
        assert!(
            engine::round_mistakes(&app_aoe.report.matches[0].rounds[0], false).is_empty(),
            "{tag} must emit 0 mistakes"
        );
        let _ = frame(&mut app_aoe, &ctx, egui::vec2(1440.0, 900.0));
        let txt = wait_frame_ready(&mut app_aoe, &ctx, egui::vec2(1440.0, 900.0));
        assert!(
            txt.contains("Clean round. No mistakes flagged."),
            "{tag} must render clean Review:\n{txt}"
        );
        drop(app_aoe);
        let _ = fs::remove_dir_all(&dir);
    }

    // 4. Positive supported controls: full-miss AoE CC (0 enemies controlled, Divine Shield blocks
    //    Ret Paladin) + supported Late kick + Precognition on a channel -> render accurately!
    let pos_dir = temp_dir("r4-positive-controls");
    let pos_logs = pos_dir.join("Logs");
    fs::create_dir_all(&pos_logs).unwrap();
    let pos_log = build_round(
        BUILD_1217,
        "3v3",
        aoe_players,
        &[
            // Targeted Paralysis into Divine Shield -> High ctl.blocked
            aura_on(
                8_000,
                "Player-3",
                "0x548",
                "Player-3",
                "0x548",
                642,
                "Divine Shield",
                "0x2",
                "BUFF",
            ),
            cast_ok(
                10_000,
                "Player-0",
                "0x511",
                "Player-3",
                "0x548",
                115078,
                "Paralysis",
                "0x1",
            ),
            missed(
                10_010,
                "Player-0",
                "0x511",
                "Player-3",
                "0x548",
                115078,
                "Paralysis",
                "0x1",
                "IMMUNE",
            ),
            aura_off(
                16_000,
                "Player-3",
                "0x548",
                "Player-3",
                "0x548",
                642,
                "Divine Shield",
                "0x2",
                "BUFF",
            ),
            // Supported Late kick on Polymorph -> kick.miss
            cast_start(20_000, "Player-4", "0x548", 118, "Polymorph", "0x40"),
            cast_ok(
                21_500,
                "Player-4",
                "0x548",
                "Player-1",
                "0x514",
                118,
                "Polymorph",
                "0x40",
            ),
            cast_ok(
                21_620,
                "Player-0",
                "0x511",
                "Player-4",
                "0x548",
                116705,
                "Spear Hand Strike",
                "0x1",
            ),
        ],
        45_000,
    );
    fs::write(pos_logs.join("WoWCombatLog-pos.txt"), pos_log).unwrap();
    engine::import(&pos_logs, pos_dir.join("coach.sqlite")).unwrap();
    let mut app_pos = App::new(
        &cc,
        crate::Args {
            no_detect: true,
            logs: Some(pos_logs),
            ..Default::default()
        },
        pos_dir.clone(),
        std::time::Instant::now(),
    );
    wait_db(&mut app_pos);
    app_pos.page = Page::Review;
    app_pos.set_round(0);
    let _ = frame(&mut app_pos, &ctx, egui::vec2(1440.0, 900.0));
    let txt_pos = wait_frame_ready(&mut app_pos, &ctx, egui::vec2(1440.0, 900.0));
    assert!(
        txt_pos.contains("Paralysis")
            && txt_pos.contains("HIGH IMPACT")
            && txt_pos.contains("Target: Enemy Ret Paladin")
            && txt_pos.contains("Spear Hand Strike hit 120 ms after Polymorph finished.")
            && txt_pos.contains("0:21 · LATE 120ms"),
        "Positive targeted CC immunity and supported Late kick must render cleanly:\n{txt_pos}"
    );
    drop(app_pos);
    let _ = fs::remove_dir_all(&pos_dir);
}

/// Deterministic Rework 4 Visual QA fixture generator for desktop `--shot` inspection.
#[test]
#[ignore]
fn write_rework4_visual_qa_fixtures() {
    let root = std::env::temp_dir().join("nem-rework4-qa");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();

    let players: &[PlayerSpec<'_>] = &[
        ("Player-0", 0, 261, &[], &[]),
        ("Player-1", 0, 71, &[], &[]),
        ("Player-2", 0, 105, &[], &[]),
        ("Player-3", 1, 256, &[], &[]),
        ("Player-4", 1, 258, &[], &[]),
        ("Player-5", 1, 63, &[], &[]),
    ];

    // 1 & 2. R1 same-ms recast (Mistakes 0 + Events tab neutral wording)
    let r1_dir = root.join("r1_same_ms_recast").join("Logs");
    fs::create_dir_all(&r1_dir).unwrap();
    let r1_log = build_round(
        BUILD_1217,
        "3v3",
        players,
        &[
            cast_ok(
                10_000, "Player-3", "0x548", "Player-5", "0x548", 47540, "Penance", "0x2",
            ),
            cast_ok(
                10_682, "Player-0", "0x511", "Player-3", "0x548", 1766, "Kick", "0x1",
            ),
            cast_ok(
                10_682, "Player-3", "0x548", "Player-5", "0x548", 47540, "Penance", "0x2",
            ),
            dmg(
                10_900, "Player-3", "0x548", "Player-0", "0x511", 47666, "Penance", "0x2", 90_000,
                100_000, 10.0, 10.0, 5_000, -1,
            ),
        ],
        45_000,
    );
    fs::write(r1_dir.join("WoWCombatLog-122826_224100.txt"), r1_log).unwrap();

    let aoe_players: &[PlayerSpec<'_>] = &[
        ("Player-0", 0, 269, &[], &[]),
        ("Player-1", 0, 64, &[], &[]),
        ("Player-2", 0, 256, &[], &[]),
        ("Player-3", 1, 70, &[], &[]),
        ("Player-4", 1, 64, &[], &[]),
        ("Player-5", 1, 256, &[], &[]),
    ];

    // 3. R3 exact AoE (10_000 -> 10_001 immune / 10_399 stun / 10_402 immune -> Mistakes 0)
    let r3_dir = root.join("r3_aoe").join("Logs");
    fs::create_dir_all(&r3_dir).unwrap();
    let r3_log = build_round(
        BUILD_1217,
        "3v3",
        aoe_players,
        &[
            aura_on(
                8_000,
                "Player-3",
                "0x548",
                "Player-3",
                "0x548",
                642,
                "Divine Shield",
                "0x2",
                "BUFF",
            ),
            aura_on(
                8_000,
                "Player-4",
                "0x548",
                "Player-4",
                "0x548",
                45438,
                "Ice Block",
                "0x10",
                "BUFF",
            ),
            cast_ok(
                10_000,
                "Player-0",
                "0x511",
                "0000000000000000",
                "0x80000000",
                119381,
                "Leg Sweep",
                "0x1",
            ),
            missed(
                10_001,
                "Player-0",
                "0x511",
                "Player-3",
                "0x548",
                119381,
                "Leg Sweep",
                "0x1",
                "IMMUNE",
            ),
            aura_on(
                10_399,
                "Player-0",
                "0x511",
                "Player-5",
                "0x548",
                119381,
                "Leg Sweep",
                "0x1",
                "DEBUFF",
            ),
            missed(
                10_402,
                "Player-0",
                "0x511",
                "Player-4",
                "0x548",
                119381,
                "Leg Sweep",
                "0x1",
                "IMMUNE",
            ),
            aura_off(
                13_399,
                "Player-0",
                "0x511",
                "Player-5",
                "0x548",
                119381,
                "Leg Sweep",
                "0x1",
                "DEBUFF",
            ),
        ],
        45_000,
    );
    fs::write(r3_dir.join("WoWCombatLog-122826_224200.txt"), r3_log).unwrap();

    // 4. R3a exact ambiguous competing casts + late fallback -> Mistakes 0
    let r3a_dir = root.join("r3a_ambiguous").join("Logs");
    fs::create_dir_all(&r3a_dir).unwrap();
    let r3a_log = build_round(
        BUILD_1217,
        "3v3",
        aoe_players,
        &[
            aura_on(
                8_000,
                "Player-3",
                "0x548",
                "Player-3",
                "0x548",
                642,
                "Divine Shield",
                "0x2",
                "BUFF",
            ),
            aura_on(
                8_000,
                "Player-4",
                "0x548",
                "Player-4",
                "0x548",
                45438,
                "Ice Block",
                "0x10",
                "BUFF",
            ),
            cast_ok(
                10_000,
                "Player-0",
                "0x511",
                "0000000000000000",
                "0x80000000",
                119381,
                "Leg Sweep",
                "0x1",
            ),
            cast_ok(
                10_020,
                "Player-0",
                "0x511",
                "0000000000000000",
                "0x80000000",
                119381,
                "Leg Sweep",
                "0x1",
            ),
            aura_on(
                10_300,
                "Player-0",
                "0x511",
                "Player-5",
                "0x548",
                119381,
                "Leg Sweep",
                "0x1",
                "DEBUFF",
            ),
            missed(
                10_399,
                "Player-0",
                "0x511",
                "Player-3",
                "0x548",
                119381,
                "Leg Sweep",
                "0x1",
                "IMMUNE",
            ),
            missed(
                10_421,
                "Player-0",
                "0x511",
                "Player-4",
                "0x548",
                119381,
                "Leg Sweep",
                "0x1",
                "IMMUNE",
            ),
            aura_off(
                13_300,
                "Player-0",
                "0x511",
                "Player-5",
                "0x548",
                119381,
                "Leg Sweep",
                "0x1",
                "DEBUFF",
            ),
        ],
        45_000,
    );
    fs::write(r3a_dir.join("WoWCombatLog-122826_224300.txt"), r3a_log).unwrap();

    // 5. Positive supported full CC miss + supported Late kick
    let pos_dir = root.join("positive_supported").join("Logs");
    fs::create_dir_all(&pos_dir).unwrap();
    let pos_log = build_round(
        BUILD_1217,
        "3v3",
        aoe_players,
        &[
            aura_on(
                8_000,
                "Player-3",
                "0x548",
                "Player-3",
                "0x548",
                642,
                "Divine Shield",
                "0x2",
                "BUFF",
            ),
            cast_ok(
                10_000,
                "Player-0",
                "0x511",
                "0000000000000000",
                "0x80000000",
                119381,
                "Leg Sweep",
                "0x1",
            ),
            missed(
                10_010,
                "Player-0",
                "0x511",
                "Player-3",
                "0x548",
                119381,
                "Leg Sweep",
                "0x1",
                "IMMUNE",
            ),
            aura_off(
                16_000,
                "Player-3",
                "0x548",
                "Player-3",
                "0x548",
                642,
                "Divine Shield",
                "0x2",
                "BUFF",
            ),
            cast_start(20_000, "Player-4", "0x548", 118, "Polymorph", "0x40"),
            cast_ok(
                21_500,
                "Player-4",
                "0x548",
                "Player-1",
                "0x514",
                118,
                "Polymorph",
                "0x40",
            ),
            cast_ok(
                21_620,
                "Player-0",
                "0x511",
                "Player-4",
                "0x548",
                116705,
                "Spear Hand Strike",
                "0x1",
            ),
        ],
        45_000,
    );
    fs::write(pos_dir.join("WoWCombatLog-122826_224400.txt"), pos_log).unwrap();

    println!("Wrote Rework 4 Visual QA fixtures to {}", root.display());
}

/// Helper: build exact Audit F1 legacy v9 SQLite DB (Penance 10,000 -> Kick 10,682 ->
/// Precognition 10,683 -> bolt 10,900 stored with legacy Penance tip, plus legacy non-Precog
/// Penance & Void Torrent kicks carrying old channel-naming reasons).
fn write_rework5_f1_legacy_v9_db(data_dir: &std::path::Path) {
    let logs = data_dir.join("SeedLogs");
    fs::create_dir_all(&logs).unwrap();
    let players: &[PlayerSpec<'_>] = &[
        ("Player-0", 0, 261, &[], &[]),
        ("Player-1", 0, 71, &[], &[]),
        ("Player-2", 0, 105, &[], &[]),
        ("Player-3", 1, 256, &[], &[]),
        ("Player-4", 1, 258, &[], &[]),
        ("Player-5", 1, 63, &[], &[]),
    ];
    let log = build_round(
        BUILD_1217,
        "3v3",
        players,
        &[
            cast_ok(
                10_000, "Player-3", "0x548", "Player-5", "0x548", 47540, "Penance", "0x2",
            ),
            cast_ok(
                10_682, "Player-0", "0x511", "Player-3", "0x548", 1766, "Kick", "0x1",
            ),
            aura_on(
                10_683,
                "Player-3",
                "0x548",
                "Player-3",
                "0x548",
                377362,
                "Precognition",
                "0x1",
                "BUFF",
            ),
            dmg(
                10_900, "Player-3", "0x548", "Player-0", "0x511", 47666, "Penance", "0x2", 90_000,
                100_000, 10.0, 10.0, 5_000, -1,
            ),
            cast_ok(
                25_000, "Player-3", "0x548", "Player-5", "0x548", 47540, "Penance", "0x2",
            ),
            cast_ok(
                25_500, "Player-0", "0x511", "Player-3", "0x548", 1766, "Kick", "0x1",
            ),
            cast_ok(
                35_000,
                "Player-4",
                "0x548",
                "Player-0",
                "0x511",
                263165,
                "Void Torrent",
                "0x20",
            ),
            cast_ok(
                35_500, "Player-0", "0x511", "Player-4", "0x548", 1766, "Kick", "0x1",
            ),
        ],
        45_000,
    );
    fs::write(logs.join("WoWCombatLog-122826_230100.txt"), log).unwrap();
    let db = data_dir.join("coach.sqlite");
    let _ = engine::import(&logs, &db).unwrap();

    let conn = rusqlite::Connection::open(&db).unwrap();
    let (id, qual, raw): (String, i64, String) = conn
        .query_row("SELECT id, quality, data FROM rounds LIMIT 1", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .unwrap();
    let mut stored: serde_json::Value = serde_json::from_str(&raw).unwrap();
    let round_obj = stored.get_mut("round").unwrap().as_object_mut().unwrap();
    round_obj.insert("rules".into(), serde_json::json!([9, 5]));
    if let Some(kicks) = round_obj.get_mut("kicks").and_then(|v| v.as_array_mut()) {
        if let Some(k0) = kicks.get_mut(0).and_then(|v| v.as_object_mut()) {
            k0.insert(
                "outcome".into(),
                serde_json::to_value(engine::KickOutcome::Penance).unwrap(),
            );
            k0.insert(
                "reason".into(),
                serde_json::json!(
                    "No interrupt logged after Penance began. The target gained Precognition."
                ),
            );
        }
        if let Some(k1) = kicks.get_mut(1).and_then(|v| v.as_object_mut()) {
            k1.insert(
                "outcome".into(),
                serde_json::to_value(engine::KickOutcome::Penance).unwrap(),
            );
            k1.insert(
                "reason".into(),
                serde_json::json!("No interrupt logged after Penance began."),
            );
        }
        if let Some(k2) = kicks.get_mut(2).and_then(|v| v.as_object_mut()) {
            k2.insert(
                "outcome".into(),
                serde_json::to_value(engine::KickOutcome::ChannelNoInterrupt {
                    spell: "Void Torrent".into(),
                })
                .unwrap(),
            );
            k2.insert(
                "reason".into(),
                serde_json::json!("No interrupt logged after Void Torrent began."),
            );
        }
    }
    let legacy_findings = vec![
        engine::Finding {
            round: 1,
            at_ms: 10_682,
            fact: "You used Kick on Discipline Priest. No interrupt logged after Penance began. The target gained Precognition.".into(),
            confidence: "Medium".into(),
            tip: "Penance channel was not interrupted -> kick earlier or hold Kick if you cannot stop it.".into(),
            kind: Some(engine::FindingKind::KickMiss {
                spell: "Kick".into(),
            }),
        },
        engine::Finding {
            round: 1,
            at_ms: 25_500,
            fact: "You used Kick on Discipline Priest. No interrupt logged after Penance began.".into(),
            confidence: "Medium".into(),
            tip: "Penance channel was not interrupted -> kick earlier or hold Kick if you cannot stop it.".into(),
            kind: Some(engine::FindingKind::KickMiss {
                spell: "Kick".into(),
            }),
        },
        engine::Finding {
            round: 1,
            at_ms: 35_500,
            fact: "You used Kick on Shadow Priest. No interrupt logged after Void Torrent began.".into(),
            confidence: "Medium".into(),
            tip: "Void Torrent channel was not interrupted -> kick earlier or hold Kick if you cannot stop it.".into(),
            kind: Some(engine::FindingKind::KickMiss {
                spell: "Kick".into(),
            }),
        },
    ];
    round_obj.insert(
        "findings".into(),
        serde_json::to_value(&legacy_findings).unwrap(),
    );
    round_obj.insert(
        "all_findings".into(),
        serde_json::to_value(&legacy_findings).unwrap(),
    );
    conn.execute("DELETE FROM rounds", []).unwrap();
    conn.execute(
        "INSERT INTO rounds VALUES(?1,?2,?3,?4)",
        rusqlite::params![id, 9_i32, qual, stored.to_string()],
    )
    .unwrap();
}

/// Helper: build exact Audit F2 legacy v9 SQLite DB (R3 log on disk + two retired partial-AoE
/// slips: cached partial-block Opportunity/Low + renamed generic High/High).
fn write_rework5_f2_legacy_v9_db(data_dir: &std::path::Path) {
    let logs = data_dir.join("SeedLogs");
    fs::create_dir_all(&logs).unwrap();
    let aoe_players: &[PlayerSpec<'_>] = &[
        ("Player-0", 0, 269, &[], &[]),
        ("Player-1", 0, 64, &[], &[]),
        ("Player-2", 0, 256, &[], &[]),
        ("Player-3", 1, 70, &[], &[]),
        ("Player-4", 1, 64, &[], &[]),
        ("Player-5", 1, 256, &[], &[]),
    ];
    let r3_log = build_round(
        BUILD_1217,
        "3v3",
        aoe_players,
        &[
            aura_on(
                8_000,
                "Player-3",
                "0x548",
                "Player-3",
                "0x548",
                642,
                "Divine Shield",
                "0x2",
                "BUFF",
            ),
            aura_on(
                8_000,
                "Player-4",
                "0x548",
                "Player-4",
                "0x548",
                45438,
                "Ice Block",
                "0x10",
                "BUFF",
            ),
            cast_ok(
                10_000,
                "Player-0",
                "0x511",
                "0000000000000000",
                "0x80000000",
                119381,
                "Leg Sweep",
                "0x1",
            ),
            missed(
                10_001,
                "Player-0",
                "0x511",
                "Player-3",
                "0x548",
                119381,
                "Leg Sweep",
                "0x1",
                "IMMUNE",
            ),
            aura_on(
                10_399,
                "Player-0",
                "0x511",
                "Player-5",
                "0x548",
                119381,
                "Leg Sweep",
                "0x1",
                "DEBUFF",
            ),
            missed(
                10_402,
                "Player-0",
                "0x511",
                "Player-4",
                "0x548",
                119381,
                "Leg Sweep",
                "0x1",
                "IMMUNE",
            ),
            aura_off(
                13_399,
                "Player-0",
                "0x511",
                "Player-5",
                "0x548",
                119381,
                "Leg Sweep",
                "0x1",
                "DEBUFF",
            ),
        ],
        45_000,
    );
    fs::write(logs.join("WoWCombatLog-122826_230200.txt"), r3_log).unwrap();
    let db = data_dir.join("coach.sqlite");
    let _ = engine::import(&logs, &db).unwrap();

    let conn = rusqlite::Connection::open(&db).unwrap();
    let (id, qual, raw): (String, i64, String) = conn
        .query_row("SELECT id, quality, data FROM rounds LIMIT 1", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .unwrap();
    let mut stored: serde_json::Value = serde_json::from_str(&raw).unwrap();
    let slip_cached = engine::Slip {
        rule: "ctl.blocked".into(),
        at_ms: 10_001,
        impact: engine::MistakeImpact::Opportunity,
        confidence: "Low".into(),
        spell_id: 119381,
        spell_name: "Leg Sweep".into(),
        target: Some(engine::Participant {
            side: engine::Side::Enemy,
            slot: 0,
            spec: engine::Spec {
                id: 70,
                class: "Paladin".into(),
                name: "Retribution".into(),
            },
        }),
        fact: "Leg Sweep landed on another target while Divine Shield blocked Retribution Paladin (Divine Shield was active for 2.0 s).".into(),
        tip: "Leg Sweep landed on another target while Divine Shield blocked Retribution Paladin (low confidence) -> track Divine Shield if you specifically need Retribution Paladin controlled.".into(),
    };
    let slip_renamed = engine::Slip {
        rule: "ctl.blocked".into(),
        at_ms: 10_402,
        impact: engine::MistakeImpact::High,
        confidence: "High".into(),
        spell_id: 119381,
        spell_name: "Leg Sweep".into(),
        target: Some(engine::Participant {
            side: engine::Side::Enemy,
            slot: 1,
            spec: engine::Spec {
                id: 64,
                class: "Mage".into(),
                name: "Frost".into(),
            },
        }),
        fact: "Leg Sweep hit Ice Block on Frost Mage (Ice Block was active for 2.4 s).".into(),
        tip: "Ice Block was active on Frost Mage -> hold Leg Sweep until Ice Block ends or swap targets.".into(),
    };
    let legacy_findings = vec![
        engine::Finding {
            round: 1,
            at_ms: slip_cached.at_ms,
            fact: slip_cached.fact.clone(),
            confidence: slip_cached.confidence.clone(),
            tip: slip_cached.tip.clone(),
            kind: Some(engine::FindingKind::Slip {
                rule: "ctl.blocked".into(),
            }),
        },
        engine::Finding {
            round: 1,
            at_ms: slip_renamed.at_ms,
            fact: slip_renamed.fact.clone(),
            confidence: slip_renamed.confidence.clone(),
            tip: slip_renamed.tip.clone(),
            kind: Some(engine::FindingKind::Slip {
                rule: "ctl.blocked".into(),
            }),
        },
    ];
    let round_obj = stored.get_mut("round").unwrap().as_object_mut().unwrap();
    round_obj.insert("rules".into(), serde_json::json!([9, 5]));
    round_obj.insert(
        "slips".into(),
        serde_json::to_value(vec![&slip_cached, &slip_renamed]).unwrap(),
    );
    round_obj.insert(
        "findings".into(),
        serde_json::to_value(&legacy_findings).unwrap(),
    );
    round_obj.insert(
        "all_findings".into(),
        serde_json::to_value(&legacy_findings).unwrap(),
    );
    conn.execute("DELETE FROM rounds", []).unwrap();
    conn.execute(
        "INSERT INTO rounds VALUES(?1,?2,?3,?4)",
        rusqlite::params![id, 9_i32, qual, stored.to_string()],
    )
    .unwrap();
}

#[test]
fn t07_rework5_legacy_v9_f1_f2_and_fresh_f3_no_cast_rendered_review() {
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());

    // 1. F1: Serialized legacy v9 row (Precognition + old Penance tip, plus legacy non-Precog
    //    Penance & Void Torrent kicks) loaded without re-import -> Review Mistakes + Events!
    let f1_dir = temp_dir("rework5-f1-ui");
    write_rework5_f1_legacy_v9_db(&f1_dir);
    let mut app_f1 = App::new(
        &cc,
        crate::Args {
            logs: None,
            no_detect: true,
            ..Default::default()
        },
        f1_dir.clone(),
        std::time::Instant::now(),
    );
    wait_db(&mut app_f1);
    app_f1.page = Page::Review;
    app_f1.set_round(0);
    let _ = frame(&mut app_f1, &ctx, egui::vec2(1440.0, 900.0));
    let txt_f1 = wait_frame_ready(&mut app_f1, &ctx, egui::vec2(1440.0, 900.0));
    assert!(
        txt_f1.contains("Kick: No interrupt logged, giving Precognition.")
            && txt_f1.contains(
                "NEXT MATCH  Discipline Priest gained 4 s of Precognition immunity -> wait for a moving cast bar before pressing Kick."
            )
            && txt_f1.contains("Mistakes\n1"),
        "F1 legacy v9 Precognition card + factual Next Match tip must render:\n{txt_f1}"
    );
    assert!(
        !txt_f1.contains("Penance channel")
            && !txt_f1.contains("Void Torrent")
            && !txt_f1.contains("channel was not interrupted")
            && !txt_f1.contains("kick earlier")
            && !txt_f1.contains("after Penance began"),
        "F1 legacy v9 Mistakes view must NOT leak Penance/Void Torrent/channel blame wording:\n{txt_f1}"
    );
    // Events tab check + hover tooltip reason check
    app_f1.tab = ReviewTab::Events;
    let txt_f1_ev = wait_frame_ready(&mut app_f1, &ctx, egui::vec2(1440.0, 900.0));
    let kicks_section = txt_f1_ev
        .split("KICKS · 0 of 3 landed")
        .nth(1)
        .and_then(|s| s.split("CROWD CONTROL TAKEN").next())
        .expect("Events KICKS section must render");
    assert!(
        kicks_section.contains("No interrupt logged → Precognition")
            && kicks_section.contains("0:25\nNo interrupt logged")
            && kicks_section.contains("0:35\nNo interrupt logged")
            && !kicks_section.contains("Penance")
            && !kicks_section.contains("Void Torrent")
            && !kicks_section.contains("began"),
        "F1 Events KICKS section must show neutral wording without channel names:\n{kicks_section}"
    );
    for k in &app_f1.report.matches[0].rounds[0].kicks {
        assert!(
            !k.reason.contains("Penance")
                && !k.reason.contains("Void Torrent")
                && !k.display_reason().contains("Penance")
                && !k.display_reason().contains("Void Torrent"),
            "F1 Events tooltip reason must be normalized: {k:?}"
        );
    }
    drop(app_f1);
    let _ = fs::remove_dir_all(&f1_dir);

    // 2. F2: Serialized legacy v9 R3 partial-AoE row (cached partial-block + renamed High/High)
    //    loaded without re-import -> 0 mistakes, clean round, Arena State preserved!
    let f2_dir = temp_dir("rework5-f2-ui");
    write_rework5_f2_legacy_v9_db(&f2_dir);
    let mut app_f2 = App::new(
        &cc,
        crate::Args {
            logs: None,
            no_detect: true,
            ..Default::default()
        },
        f2_dir.clone(),
        std::time::Instant::now(),
    );
    wait_db(&mut app_f2);
    app_f2.page = Page::Review;
    app_f2.set_round(0);
    let _ = frame(&mut app_f2, &ctx, egui::vec2(1440.0, 900.0));
    let txt_f2 = wait_frame_ready(&mut app_f2, &ctx, egui::vec2(1440.0, 900.0));
    assert!(
        txt_f2.contains("Clean round. No mistakes flagged.")
            && !txt_f2.contains("CC COUNTERED")
            && !txt_f2.contains("CC BLOCKED")
            && !txt_f2.contains("PARTIAL BLOCK")
            && !txt_f2.contains("landed on another target"),
        "F2 legacy v9 partial-AoE row must render 0 mistakes cleanly:\n{txt_f2}"
    );
    drop(app_f2);
    let _ = fs::remove_dir_all(&f2_dir);

    // 3. F3: Fresh no-cast Leg Sweep IMMUNE at 10,249 ms -> 0 mistakes in rendered Review;
    //    identical log WITH originating cast at 10,000 ms -> 1 High/High CC BLOCKED card!
    let aoe_players: &[PlayerSpec<'_>] = &[
        ("Player-0", 0, 269, &[], &[]),
        ("Player-1", 0, 64, &[], &[]),
        ("Player-2", 0, 256, &[], &[]),
        ("Player-3", 1, 70, &[], &[]),
        ("Player-4", 1, 64, &[], &[]),
        ("Player-5", 1, 256, &[], &[]),
    ];
    let f3_neg_dir = temp_dir("rework5-f3-neg");
    let f3_neg_logs = f3_neg_dir.join("Logs");
    fs::create_dir_all(&f3_neg_logs).unwrap();
    let f3_neg_log = build_round(
        BUILD_1217,
        "3v3",
        aoe_players,
        &[
            aura_on(
                8_000,
                "Player-3",
                "0x548",
                "Player-3",
                "0x548",
                642,
                "Divine Shield",
                "0x2",
                "BUFF",
            ),
            missed(
                10_249,
                "Player-0",
                "0x511",
                "Player-3",
                "0x548",
                119381,
                "Leg Sweep",
                "0x1",
                "IMMUNE",
            ),
            aura_off(
                16_000,
                "Player-3",
                "0x548",
                "Player-3",
                "0x548",
                642,
                "Divine Shield",
                "0x2",
                "BUFF",
            ),
        ],
        45_000,
    );
    fs::write(f3_neg_logs.join("WoWCombatLog.txt"), f3_neg_log).unwrap();
    engine::import(&f3_neg_logs, f3_neg_dir.join("coach.sqlite")).unwrap();
    let mut app_f3_neg = App::new(
        &cc,
        crate::Args {
            logs: Some(f3_neg_logs),
            no_detect: true,
            ..Default::default()
        },
        f3_neg_dir.clone(),
        std::time::Instant::now(),
    );
    wait_db(&mut app_f3_neg);
    app_f3_neg.page = Page::Review;
    app_f3_neg.set_round(0);
    let _ = frame(&mut app_f3_neg, &ctx, egui::vec2(1440.0, 900.0));
    let txt_f3_neg = wait_frame_ready(&mut app_f3_neg, &ctx, egui::vec2(1440.0, 900.0));
    assert!(
        txt_f3_neg.contains("Clean round. No mistakes flagged.")
            && !txt_f3_neg.contains("CC BLOCKED"),
        "F3 no-cast AoE immunity must render 0 mistakes cleanly:\n{txt_f3_neg}"
    );
    drop(app_f3_neg);
    let _ = fs::remove_dir_all(&f3_neg_dir);

    let f3_pos_dir = temp_dir("rework5-f3-pos");
    let f3_pos_logs = f3_pos_dir.join("Logs");
    fs::create_dir_all(&f3_pos_logs).unwrap();
    let f3_pos_log = build_round(
        BUILD_1217,
        "3v3",
        aoe_players,
        &[
            aura_on(
                8_000,
                "Player-3",
                "0x548",
                "Player-3",
                "0x548",
                642,
                "Divine Shield",
                "0x2",
                "BUFF",
            ),
            cast_ok(
                10_000,
                "Player-0",
                "0x511",
                "Player-3",
                "0x548",
                115078,
                "Paralysis",
                "0x1",
            ),
            missed(
                10_249,
                "Player-0",
                "0x511",
                "Player-3",
                "0x548",
                115078,
                "Paralysis",
                "0x1",
                "IMMUNE",
            ),
            aura_off(
                16_000,
                "Player-3",
                "0x548",
                "Player-3",
                "0x548",
                642,
                "Divine Shield",
                "0x2",
                "BUFF",
            ),
        ],
        45_000,
    );
    fs::write(f3_pos_logs.join("WoWCombatLog.txt"), f3_pos_log).unwrap();
    engine::import(&f3_pos_logs, f3_pos_dir.join("coach.sqlite")).unwrap();
    let mut app_f3_pos = App::new(
        &cc,
        crate::Args {
            logs: Some(f3_pos_logs),
            no_detect: true,
            ..Default::default()
        },
        f3_pos_dir.clone(),
        std::time::Instant::now(),
    );
    wait_db(&mut app_f3_pos);
    app_f3_pos.page = Page::Review;
    app_f3_pos.set_round(0);
    let _ = frame(&mut app_f3_pos, &ctx, egui::vec2(1440.0, 900.0));
    let txt_f3_pos = wait_frame_ready(&mut app_f3_pos, &ctx, egui::vec2(1440.0, 900.0));
    assert!(
        txt_f3_pos.contains("Mistakes\n1")
            && txt_f3_pos.contains("HIGH IMPACT")
            && txt_f3_pos.contains("CC BLOCKED")
            && txt_f3_pos.contains("Paralysis hit Divine Shield"),
        "Positive targeted CC immunity must render 1 High CC BLOCKED card:\n{txt_f3_pos}"
    );
    drop(app_f3_pos);
    let _ = fs::remove_dir_all(&f3_pos_dir);
}

/// Deterministic Rework 5 Visual QA fixture generator for desktop `--shot` inspection.
#[test]
#[ignore]
fn write_rework5_visual_qa_fixtures() {
    let root = std::env::temp_dir().join("nem-rework5-qa");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();

    // 1. F1 legacy v9 Precognition + old Penance tip DB (loaded directly via --data-dir --no-detect)
    let f1_data = root.join("f1_legacy_precog_penance");
    write_rework5_f1_legacy_v9_db(&f1_data);

    // 2. F2 legacy v9 R3 partial-AoE DB (loaded directly via --data-dir --no-detect)
    let f2_data = root.join("f2_legacy_partial_aoe");
    write_rework5_f2_legacy_v9_db(&f2_data);

    let aoe_players: &[PlayerSpec<'_>] = &[
        ("Player-0", 0, 269, &[], &[]),
        ("Player-1", 0, 64, &[], &[]),
        ("Player-2", 0, 256, &[], &[]),
        ("Player-3", 1, 70, &[], &[]),
        ("Player-4", 1, 64, &[], &[]),
        ("Player-5", 1, 256, &[], &[]),
    ];

    // 3. F3 fresh no-cast AoE immunity (10,249 ms without originating cast -> Mistakes 0)
    let f3_logs = root.join("f3_no_cast_aoe").join("Logs");
    fs::create_dir_all(&f3_logs).unwrap();
    let f3_log = build_round(
        BUILD_1217,
        "3v3",
        aoe_players,
        &[
            aura_on(
                8_000,
                "Player-3",
                "0x548",
                "Player-3",
                "0x548",
                642,
                "Divine Shield",
                "0x2",
                "BUFF",
            ),
            missed(
                10_249,
                "Player-0",
                "0x511",
                "Player-3",
                "0x548",
                119381,
                "Leg Sweep",
                "0x1",
                "IMMUNE",
            ),
            aura_off(
                16_000,
                "Player-3",
                "0x548",
                "Player-3",
                "0x548",
                642,
                "Divine Shield",
                "0x2",
                "BUFF",
            ),
        ],
        45_000,
    );
    fs::write(f3_logs.join("WoWCombatLog-122826_230300.txt"), f3_log).unwrap();

    // 4. Positive control: full AoE with proven originating cast at 10,000 ms -> Mistakes 1
    let f4_logs = root.join("f4_positive_full_aoe_with_cast").join("Logs");
    fs::create_dir_all(&f4_logs).unwrap();
    let f4_log = build_round(
        BUILD_1217,
        "3v3",
        aoe_players,
        &[
            aura_on(
                8_000,
                "Player-3",
                "0x548",
                "Player-3",
                "0x548",
                642,
                "Divine Shield",
                "0x2",
                "BUFF",
            ),
            cast_ok(
                10_000,
                "Player-0",
                "0x511",
                "0000000000000000",
                "0x80000000",
                119381,
                "Leg Sweep",
                "0x1",
            ),
            missed(
                10_249,
                "Player-0",
                "0x511",
                "Player-3",
                "0x548",
                119381,
                "Leg Sweep",
                "0x1",
                "IMMUNE",
            ),
            aura_off(
                16_000,
                "Player-3",
                "0x548",
                "Player-3",
                "0x548",
                642,
                "Divine Shield",
                "0x2",
                "BUFF",
            ),
        ],
        45_000,
    );
    fs::write(f4_logs.join("WoWCombatLog-122826_230400.txt"), f4_log).unwrap();

    println!("Wrote Rework 5 Visual QA fixtures to {}", root.display());
}

/// Helper: seed a saved `coach.sqlite` row carrying a historical cached High/High Leg Sweep
/// Divine Shield Paladin slip alongside either the genuine Divine Shield log or Audit's
/// mismatched Ice Block Frost Mage log.
fn write_rework7_saved_pb_aoe_db(data_dir: &std::path::Path, ice_block_mismatch: bool) {
    let logs = data_dir.join("SeedLogs");
    fs::create_dir_all(&logs).unwrap();
    let aoe_players: &[PlayerSpec<'_>] = &[
        ("Player-0", 0, 269, &[], &[]),
        ("Player-1", 0, 64, &[], &[]),
        ("Player-2", 0, 256, &[], &[]),
        ("Player-3", 1, 70, &[], &[]),
        ("Player-4", 1, 64, &[], &[]),
        ("Player-5", 1, 256, &[], &[]),
    ];
    let log = if ice_block_mismatch {
        build_round(
            BUILD_1217,
            "3v3",
            aoe_players,
            &[
                aura_on(
                    8_000,
                    "Player-4",
                    "0x548",
                    "Player-4",
                    "0x548",
                    45438,
                    "Ice Block",
                    "0x10",
                    "BUFF",
                ),
                cast_ok(
                    10_000,
                    "Player-0",
                    "0x511",
                    "0000000000000000",
                    "0x80000000",
                    119381,
                    "Leg Sweep",
                    "0x1",
                ),
                missed(
                    10_249,
                    "Player-0",
                    "0x511",
                    "Player-4",
                    "0x548",
                    119381,
                    "Leg Sweep",
                    "0x1",
                    "IMMUNE",
                ),
                aura_off(
                    16_000,
                    "Player-4",
                    "0x548",
                    "Player-4",
                    "0x548",
                    45438,
                    "Ice Block",
                    "0x10",
                    "BUFF",
                ),
            ],
            45_000,
        )
    } else {
        build_round(
            BUILD_1217,
            "3v3",
            aoe_players,
            &[
                aura_on(
                    8_000,
                    "Player-3",
                    "0x548",
                    "Player-3",
                    "0x548",
                    642,
                    "Divine Shield",
                    "0x2",
                    "BUFF",
                ),
                cast_ok(
                    10_000,
                    "Player-0",
                    "0x511",
                    "0000000000000000",
                    "0x80000000",
                    119381,
                    "Leg Sweep",
                    "0x1",
                ),
                missed(
                    10_249,
                    "Player-0",
                    "0x511",
                    "Player-3",
                    "0x548",
                    119381,
                    "Leg Sweep",
                    "0x1",
                    "IMMUNE",
                ),
                aura_off(
                    16_000,
                    "Player-3",
                    "0x548",
                    "Player-3",
                    "0x548",
                    642,
                    "Divine Shield",
                    "0x2",
                    "BUFF",
                ),
            ],
            45_000,
        )
    };
    fs::write(logs.join("WoWCombatLog-122826_235000.txt"), log).unwrap();
    let db = data_dir.join("coach.sqlite");
    let _ = engine::import(&logs, &db).unwrap();

    // Inject historical cached Divine Shield Paladin slip + finding into the saved v10 row.
    let conn = rusqlite::Connection::open(&db).unwrap();
    let (id, qual, raw): (String, i64, String) = conn
        .query_row("SELECT id, quality, data FROM rounds LIMIT 1", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .unwrap();
    let mut stored: serde_json::Value = serde_json::from_str(&raw).unwrap();
    let cached_slip = engine::Slip {
        rule: "ctl.blocked".into(),
        at_ms: 10_249,
        impact: engine::MistakeImpact::High,
        confidence: "High".into(),
        spell_id: 119381,
        spell_name: "Leg Sweep".into(),
        target: Some(engine::Participant {
            side: engine::Side::Enemy,
            slot: 0,
            spec: engine::Spec {
                id: 70,
                class: "Paladin".into(),
                name: "Retribution".into(),
            },
        }),
        fact: "Leg Sweep hit Divine Shield on Retribution Paladin (Divine Shield was active for 2.2 s).".into(),
        tip: "Divine Shield was active on Retribution Paladin -> hold Leg Sweep until Divine Shield ends or swap targets.".into(),
    };
    let cached_finding = engine::Finding {
        round: 1,
        at_ms: cached_slip.at_ms,
        fact: cached_slip.fact.clone(),
        confidence: "High".into(),
        tip: cached_slip.tip.clone(),
        kind: Some(engine::FindingKind::Slip {
            rule: "ctl.blocked".into(),
        }),
    };
    let round_obj = stored.get_mut("round").unwrap().as_object_mut().unwrap();
    round_obj.insert(
        "slips".into(),
        serde_json::to_value(vec![&cached_slip]).unwrap(),
    );
    round_obj.insert(
        "findings".into(),
        serde_json::to_value(vec![&cached_finding]).unwrap(),
    );
    round_obj.insert(
        "all_findings".into(),
        serde_json::to_value(vec![&cached_finding]).unwrap(),
    );
    conn.execute("DELETE FROM rounds", []).unwrap();
    conn.execute(
        "INSERT INTO rounds VALUES(?1,?2,?3,?4)",
        rusqlite::params![id, 10_i32, qual, stored.to_string()],
    )
    .unwrap();
}

/// Helper: build exact Audit Rework 8 boundary log (30,000 ms Leg Sweep + fresh nearby enemy +
/// Divine Shield Paladin + SPELL_MISSED IMMUNE at 30,601 ms).
fn write_rework8_boundary_30601_log(logs_dir: &std::path::Path) {
    fs::create_dir_all(logs_dir).unwrap();
    let players: &[PlayerSpec<'_>] = &[
        ("Player-0", 0, 269, &[], &[]),
        ("Player-1", 0, 64, &[], &[]),
        ("Player-2", 0, 256, &[], &[]),
        ("Player-3", 1, 70, &[], &[]),
        ("Player-4", 1, 64, &[], &[]),
        ("Player-5", 1, 256, &[], &[]),
    ];
    let log = build_round(
        BUILD_1217,
        "3v3",
        players,
        &[
            aura_on(
                28_000,
                "Player-3",
                "0x548",
                "Player-3",
                "0x548",
                642,
                "Divine Shield",
                "0x2",
                "BUFF",
            ),
            dmg(
                29_500,
                "Player-0",
                "0x511",
                "Player-3",
                "0x548",
                100780,
                "Tiger Palm",
                "0x1",
                90_000,
                100_000,
                10.0,
                10.0,
                2_000,
                -1,
            ),
            dmg(
                29_500,
                "Player-3",
                "0x548",
                "Player-0",
                "0x511",
                35395,
                "Crusader Strike",
                "0x1",
                90_000,
                100_000,
                14.0,
                10.0,
                2_000,
                -1,
            ),
            cast_ok(
                30_000,
                "Player-0",
                "0x511",
                "0000000000000000",
                "0x80000000",
                119381,
                "Leg Sweep",
                "0x1",
            ),
            missed(
                30_601,
                "Player-0",
                "0x511",
                "Player-3",
                "0x548",
                119381,
                "Leg Sweep",
                "0x1",
                "IMMUNE",
            ),
            aura_off(
                36_000,
                "Player-3",
                "0x548",
                "Player-3",
                "0x548",
                642,
                "Divine Shield",
                "0x2",
                "BUFF",
            ),
        ],
        50_000,
    );
    fs::write(logs_dir.join("WoWCombatLog-122926_001000.txt"), log).unwrap();
}

/// Helper: seed a saved `coach.sqlite` row carrying a legacy PB-AoE zero-contact / spacing slip
/// and an unidentifiable legacy `ctl.blocked` slip (replay unavailable).
fn write_rework8_saved_zero_contact_db(data_dir: &std::path::Path) {
    let logs = data_dir.join("SeedLogs");
    write_rework8_boundary_30601_log(&logs);
    let db = data_dir.join("coach.sqlite");
    let _ = engine::import(&logs, &db).unwrap();

    let conn = rusqlite::Connection::open(&db).unwrap();
    let (id, qual, raw): (String, i64, String) = conn
        .query_row("SELECT id, quality, data FROM rounds LIMIT 1", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .unwrap();
    let mut stored: serde_json::Value = serde_json::from_str(&raw).unwrap();
    let zc_slip = engine::Slip {
        rule: "ctl.blocked".into(),
        at_ms: 30_000,
        impact: engine::MistakeImpact::Opportunity,
        confidence: "Medium".into(),
        spell_id: 119381,
        spell_name: "Leg Sweep".into(),
        target: None,
        fact: "Leg Sweep landed on no enemies.".into(),
        tip: "Leg Sweep landed on no enemies -> verify enemy distance and spacing before committing Leg Sweep.".into(),
    };
    let unid_slip = engine::Slip {
        rule: "ctl.blocked".into(),
        at_ms: 34_000,
        impact: engine::MistakeImpact::High,
        confidence: "High".into(),
        spell_id: 0,
        spell_name: String::new(),
        target: None,
        fact: "Control was blocked.".into(),
        tip: "Hold control.".into(),
    };
    let f_list: Vec<engine::Finding> = [&zc_slip, &unid_slip]
        .iter()
        .map(|sl| engine::Finding {
            round: 1,
            at_ms: sl.at_ms,
            fact: sl.fact.clone(),
            confidence: sl.confidence.clone(),
            tip: sl.tip.clone(),
            kind: Some(engine::FindingKind::Slip {
                rule: "ctl.blocked".into(),
            }),
        })
        .collect();
    let round_obj = stored.get_mut("round").unwrap().as_object_mut().unwrap();
    round_obj.insert(
        "slips".into(),
        serde_json::to_value(vec![&zc_slip, &unid_slip]).unwrap(),
    );
    round_obj.insert("findings".into(), serde_json::to_value(&f_list).unwrap());
    round_obj.insert(
        "all_findings".into(),
        serde_json::to_value(&f_list).unwrap(),
    );
    conn.execute("DELETE FROM rounds", []).unwrap();
    conn.execute(
        "INSERT INTO rounds VALUES(?1,?2,?3,?4)",
        rusqlite::params![id, 10_i32, qual, stored.to_string()],
    )
    .unwrap();
}

/// Helper: build a fresh-import combat log exercising the TWO surviving `ctl.blocked` arms:
/// verified targeted CC immunity (Polymorph into Divine Shield) + exact Grounding Totem (NPC 5925).
fn write_rework8_surviving_positives_log(logs_dir: &std::path::Path) {
    fs::create_dir_all(logs_dir).unwrap();
    let players: &[PlayerSpec<'_>] = &[
        ("Player-0", 0, 63, &[], &[]),
        ("Player-1", 0, 105, &[], &[]),
        ("Player-2", 0, 261, &[], &[]),
        ("Player-3", 1, 70, &[], &[]),
        ("Player-4", 1, 264, &[], &[]),
        ("Player-5", 1, 256, &[], &[]),
    ];
    let log = build_round(
        BUILD_1217,
        "3v3",
        players,
        &[
            // 1. Verified targeted CC immunity: Polymorph into proactive Divine Shield -> High CC BLOCKED
            aura_on(
                8_000,
                "Player-3",
                "0x548",
                "Player-3",
                "0x548",
                642,
                "Divine Shield",
                "0x2",
                "BUFF",
            ),
            cast_ok(
                10_000,
                "Player-0",
                "0x511",
                "Player-3",
                "0x548",
                118,
                "Polymorph",
                "0x40",
            ),
            missed(
                10_050,
                "Player-0",
                "0x511",
                "Player-3",
                "0x548",
                118,
                "Polymorph",
                "0x40",
                "IMMUNE",
            ),
            aura_off(
                16_000,
                "Player-3",
                "0x548",
                "Player-3",
                "0x548",
                642,
                "Divine Shield",
                "0x2",
                "BUFF",
            ),
            // 2. Exact Grounding Totem (NPC 5925, SPELL_SUMMON 204336) -> High CC BLOCKED
            format!(
                "{}  SPELL_SUMMON,Player-4,\"Sham\",0x548,0x0,Creature-0-4216-2563-14034-5925-00001428CC,\"Grounding Totem\",0xa28,0x0,204336,\"Grounding Totem\",0x8",
                ts(22_000)
            ),
            cast_ok(
                23_500,
                "Player-0",
                "0x511",
                "Creature-0-4216-2563-14034-5925-00001428CC",
                "0x12148",
                118,
                "Polymorph",
                "0x40",
            ),
            missed(
                23_500,
                "Player-0",
                "0x511",
                "Creature-0-4216-2563-14034-5925-00001428CC",
                "0x12148",
                118,
                "Polymorph",
                "0x40",
                "IMMUNE",
            ),
        ],
        45_000,
    );
    fs::write(logs_dir.join("WoWCombatLog-122926_001100.txt"), log).unwrap();
}

#[test]
fn t07_rework8_ctl_blocked_allowlist_boundary_zero_contact_and_positives_ui() {
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());

    // 1. Exact Audit 30,000 ms Leg Sweep + 30,601 ms IMMUNE (fresh import):
    //    Review renders Mistakes 0 cleanly, Trends = 0 mistakes in 1 scored round.
    let b_dir = temp_dir("rework8-boundary-30601");
    let b_logs = b_dir.join("Logs");
    write_rework8_boundary_30601_log(&b_logs);
    engine::import(&b_logs, b_dir.join("coach.sqlite")).unwrap();
    let mut app_b = App::new(
        &cc,
        crate::Args {
            logs: Some(b_logs),
            no_detect: true,
            ..Default::default()
        },
        b_dir.clone(),
        std::time::Instant::now(),
    );
    wait_db(&mut app_b);
    app_b.page = Page::Review;
    app_b.set_round(0);
    let _ = frame(&mut app_b, &ctx, egui::vec2(1440.0, 900.0));
    let txt_b = wait_frame_ready(&mut app_b, &ctx, egui::vec2(1440.0, 900.0));
    assert!(
        txt_b.contains("Mistakes\n0")
            && txt_b.contains("Clean round. No mistakes flagged.")
            && !txt_b.contains("CC BLOCKED"),
        "Rework 8 30,601 ms boundary must render 0 mistakes cleanly:\n{txt_b}"
    );
    let ins_b = engine::insights(
        &app_b.report.matches,
        None,
        None,
        engine::TimeWindow::All,
        0,
    );
    assert_eq!(ins_b.trend.scored_rounds, 1);
    assert_eq!(ins_b.trend.total_mistakes, 0);
    drop(app_b);
    let _ = fs::remove_dir_all(&b_dir);

    // 2. Saved legacy PB-AoE zero-contact & unidentifiable ctl.blocked rows -> 0 mistakes in Review & Trends.
    let zc_dir = temp_dir("rework8-saved-zero-contact");
    write_rework8_saved_zero_contact_db(&zc_dir);
    let mut app_zc = App::new(
        &cc,
        crate::Args {
            logs: None,
            no_detect: true,
            ..Default::default()
        },
        zc_dir.clone(),
        std::time::Instant::now(),
    );
    wait_db(&mut app_zc);
    app_zc.page = Page::Review;
    app_zc.set_round(0);
    let _ = frame(&mut app_zc, &ctx, egui::vec2(1440.0, 900.0));
    let txt_zc = wait_frame_ready(&mut app_zc, &ctx, egui::vec2(1440.0, 900.0));
    assert!(
        txt_zc.contains("Mistakes\n0")
            && txt_zc.contains("Clean round. No mistakes flagged.")
            && !txt_zc.contains("CC BLOCKED")
            && !txt_zc.contains("landed on no enemies"),
        "Rework 8 saved legacy PB-AoE zero-contact & unidentifiable row must render 0 mistakes:\n{txt_zc}"
    );
    let ins_zc = engine::insights(
        &app_zc.report.matches,
        None,
        None,
        engine::TimeWindow::All,
        0,
    );
    assert_eq!(ins_zc.trend.scored_rounds, 1);
    assert_eq!(ins_zc.trend.total_mistakes, 0);
    drop(app_zc);
    let _ = fs::remove_dir_all(&zc_dir);

    // 2b. Saved mismatched Divine Shield Paladin row backed by Ice Block Mage replay -> 0 mistakes.
    let mis_dir = temp_dir("rework8-iceblock-mismatch");
    write_rework7_saved_pb_aoe_db(&mis_dir, true);
    let mut app_mis = App::new(
        &cc,
        crate::Args {
            logs: None,
            no_detect: true,
            ..Default::default()
        },
        mis_dir.clone(),
        std::time::Instant::now(),
    );
    wait_db(&mut app_mis);
    app_mis.page = Page::Review;
    app_mis.set_round(0);
    let _ = frame(&mut app_mis, &ctx, egui::vec2(1440.0, 900.0));
    let txt_mis = wait_frame_ready(&mut app_mis, &ctx, egui::vec2(1440.0, 900.0));
    assert!(
        txt_mis.contains("Mistakes\n0")
            && txt_mis.contains("Clean round. No mistakes flagged.")
            && !txt_mis.contains("CC BLOCKED"),
        "Rework 8 saved mismatched Ice Block row must render 0 mistakes:\n{txt_mis}"
    );
    drop(app_mis);
    let _ = fs::remove_dir_all(&mis_dir);

    // 3. Surviving positive controls: verified targeted CC immunity + exact Grounding Totem (NPC 5925)
    //    both render cleanly in Review and count in Trends.
    let pos_dir = temp_dir("rework8-surviving-positives");
    let pos_logs = pos_dir.join("Logs");
    write_rework8_surviving_positives_log(&pos_logs);
    engine::import(&pos_logs, pos_dir.join("coach.sqlite")).unwrap();
    let mut app_pos = App::new(
        &cc,
        crate::Args {
            logs: Some(pos_logs),
            no_detect: true,
            ..Default::default()
        },
        pos_dir.clone(),
        std::time::Instant::now(),
    );
    wait_db(&mut app_pos);
    app_pos.page = Page::Review;
    app_pos.set_round(0);
    let _ = frame(&mut app_pos, &ctx, egui::vec2(1440.0, 900.0));
    let txt_pos = wait_frame_ready(&mut app_pos, &ctx, egui::vec2(1440.0, 900.0));
    assert!(
        txt_pos.contains("Mistakes\n2")
            && txt_pos.contains("Polymorph hit Divine Shield")
            && txt_pos.contains("Polymorph was grounded by Restoration Shaman's Grounding Totem")
            && txt_pos.contains("HIGH IMPACT"),
        "Surviving targeted CC immunity and exact Grounding Totem must render cleanly:\n{txt_pos}"
    );
    let ins_pos = engine::insights(
        &app_pos.report.matches,
        None,
        None,
        engine::TimeWindow::All,
        0,
    );
    assert_eq!(ins_pos.trend.scored_rounds, 1);
    assert_eq!(ins_pos.trend.total_mistakes, 2);
    drop(app_pos);
    let _ = fs::remove_dir_all(&pos_dir);
}

/// Deterministic Rework 8 Visual QA fixture generator for desktop `--shot` inspection.
#[test]
#[ignore]
fn write_rework8_visual_qa_fixtures() {
    let root = std::env::temp_dir().join("nem-rework8-qa");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();

    // 1. Exact 30,000 ms Leg Sweep + 30,601 ms IMMUNE (Mistakes 0, raw Divine Shield & Leg Sweep intact)
    write_rework8_boundary_30601_log(&root.join("legsweep_30601_deferred").join("Logs"));
    // 2. Saved legacy PB-AoE zero-contact row suppressed cleanly (Mistakes 0)
    write_rework8_saved_zero_contact_db(&root.join("saved_zero_contact_suppressed"));
    // 3. Surviving positives: verified targeted CC immunity + exact Grounding Totem (NPC 5925)
    write_rework8_surviving_positives_log(
        &root.join("positive_targeted_and_grounding").join("Logs"),
    );

    println!("Wrote Rework 8 Visual QA fixtures to {}", root.display());
}

/// Helper: seed an isolated `coach.sqlite` DB with an untyped finding (`Finding.kind` omitted,
/// `Round.slips` omitted, replay unavailable) for Rework 9 compatibility regressions & Visual QA.
fn write_rework9_untyped_orphan_db(
    data_dir: &std::path::Path,
    version: i32,
    fact: &str,
    tip: &str,
) {
    fs::create_dir_all(data_dir).unwrap();
    let db = data_dir.join("coach.sqlite");
    let finding = engine::Finding {
        round: 1,
        at_ms: 30_000,
        fact: fact.into(),
        confidence: "Medium".into(),
        tip: tip.into(),
        kind: None,
    };
    let round = engine::Round {
        id: format!("rework9-v{version}-orphan"),
        date: "12/29/2026 00:20:00.000-8".into(),
        bracket: "3v3".into(),
        map: "Nokhudon Proving Grounds".into(),
        map_id: 2167,
        duration_ms: 50_000,
        active_ms: 45_000,
        complete: true,
        has_end: true,
        result: engine::Outcome::Win,
        reason: "Arena match end.".into(),
        own: engine::Spec {
            id: 269,
            class: "Monk".into(),
            name: "Windwalker".into(),
        },
        replay: engine::Replay {
            file: data_dir.join("unavailable-replay.txt"),
            start: 0,
            end: 100,
            build: "12.1.7".into(),
        },
        rules: (version, 5),
        findings: vec![finding.clone()],
        all_findings: if version >= 10 {
            vec![finding]
        } else {
            Vec::new()
        },
        ..Default::default()
    };
    let mut stored = serde_json::json!({
        "start": 1766996400000_i64,
        "roster": 0_u64,
        "round": &round,
    });
    stored["round"].as_object_mut().unwrap().remove("slips");
    let conn = rusqlite::Connection::open(&db).unwrap();
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS rounds(id TEXT,version INTEGER,quality INTEGER,data TEXT,PRIMARY KEY(id,version))",
    )
    .unwrap();
    conn.execute(
        "INSERT INTO rounds VALUES(?1,?2,?3,?4)",
        rusqlite::params![round.id, version, 1_000_i64, stored.to_string()],
    )
    .unwrap();
}

#[test]
fn t07_rework9_untyped_orphan_spacing_suppressed_and_valid_other_preserved_ui() {
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());

    let spacing_fact = "Leg Sweep landed on no enemies.";
    let spacing_tip = "Leg Sweep landed on no enemies -> verify enemy distance and spacing before committing Leg Sweep.";

    // 1. v10 untyped orphan spacing row -> Mistakes 0 in Review, 0 mistakes in 1 scored round in Trends.
    let v10_dir = temp_dir("rework9-v10-orphan");
    write_rework9_untyped_orphan_db(&v10_dir, 10, spacing_fact, spacing_tip);
    let mut app_v10 = App::new(
        &cc,
        crate::Args {
            logs: None,
            no_detect: true,
            ..Default::default()
        },
        v10_dir.clone(),
        std::time::Instant::now(),
    );
    wait_db(&mut app_v10);
    app_v10.page = Page::Review;
    app_v10.set_round(0);
    let _ = frame(&mut app_v10, &ctx, egui::vec2(1440.0, 900.0));
    let txt_v10 = wait_frame_ready(&mut app_v10, &ctx, egui::vec2(1440.0, 900.0));
    assert!(
        txt_v10.contains("Mistakes\n0")
            && txt_v10.contains("Clean round. No mistakes flagged.")
            && !txt_v10.contains("landed on no enemies")
            && !txt_v10.contains("distance and spacing"),
        "Rework 9 v10 untyped orphan spacing must render 0 mistakes:\n{txt_v10}"
    );
    let ins_v10 = engine::insights(
        &app_v10.report.matches,
        None,
        None,
        engine::TimeWindow::All,
        0,
    );
    assert_eq!(ins_v10.trend.scored_rounds, 1);
    assert_eq!(ins_v10.trend.total_mistakes, 0);
    drop(app_v10);
    let _ = fs::remove_dir_all(&v10_dir);

    // 2. v6 untyped orphan spacing row -> Mistakes 0 in Review, older rule excluded from Trends.
    let v6_dir = temp_dir("rework9-v6-orphan");
    write_rework9_untyped_orphan_db(&v6_dir, 6, spacing_fact, spacing_tip);
    let mut app_v6 = App::new(
        &cc,
        crate::Args {
            logs: None,
            no_detect: true,
            ..Default::default()
        },
        v6_dir.clone(),
        std::time::Instant::now(),
    );
    wait_db(&mut app_v6);
    app_v6.page = Page::Review;
    app_v6.set_round(0);
    let _ = frame(&mut app_v6, &ctx, egui::vec2(1440.0, 900.0));
    let txt_v6 = wait_frame_ready(&mut app_v6, &ctx, egui::vec2(1440.0, 900.0));
    assert!(
        txt_v6.contains("Mistakes\n0")
            && txt_v6.contains("Clean round. No mistakes flagged.")
            && !txt_v6.contains("landed on no enemies"),
        "Rework 9 v6 untyped orphan spacing must render 0 mistakes:\n{txt_v6}"
    );
    let ins_v6 = engine::insights(
        &app_v6.report.matches,
        None,
        None,
        engine::TimeWindow::All,
        0,
    );
    assert_eq!(ins_v6.trend.scored_rounds, 0);
    assert_eq!(ins_v6.trend.older_rule_rounds, 1);
    assert_eq!(ins_v6.trend.total_mistakes, 0);
    drop(app_v6);
    let _ = fs::remove_dir_all(&v6_dir);

    // 3. Valid unrelated genuine legacy `Other` finding -> PRESERVED (Mistakes 1 in Review & Trends).
    let other_dir = temp_dir("rework9-valid-other");
    write_rework9_untyped_orphan_db(
        &other_dir,
        10,
        "Stood in melee cleave during enemy offensive cooldowns.",
        "Reposition behind a pillar when enemy melee pops cooldowns.",
    );
    let mut app_other = App::new(
        &cc,
        crate::Args {
            logs: None,
            no_detect: true,
            ..Default::default()
        },
        other_dir.clone(),
        std::time::Instant::now(),
    );
    wait_db(&mut app_other);
    app_other.page = Page::Review;
    app_other.set_round(0);
    let _ = frame(&mut app_other, &ctx, egui::vec2(1440.0, 900.0));
    let txt_other = wait_frame_ready(&mut app_other, &ctx, egui::vec2(1440.0, 900.0));
    assert!(
        txt_other.contains("Mistakes\n1")
            && txt_other.contains("Stood in melee cleave during enemy offensive cooldowns.")
            && txt_other.contains("Reposition behind a pillar when enemy melee pops cooldowns."),
        "Rework 9 valid unrelated legacy Other finding must remain preserved:\n{txt_other}"
    );
    let ins_other = engine::insights(
        &app_other.report.matches,
        None,
        None,
        engine::TimeWindow::All,
        0,
    );
    assert_eq!(ins_other.trend.scored_rounds, 1);
    assert_eq!(ins_other.trend.total_mistakes, 1);
    drop(app_other);
    let _ = fs::remove_dir_all(&other_dir);
}

/// Deterministic Rework 9 Visual QA fixture generator for desktop `--shot` inspection.
#[test]
#[ignore]
fn write_rework9_visual_qa_fixtures() {
    let root = std::env::temp_dir().join("nem-rework9-qa");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();

    let spacing_fact = "Leg Sweep landed on no enemies.";
    let spacing_tip = "Leg Sweep landed on no enemies -> verify enemy distance and spacing before committing Leg Sweep.";

    write_rework9_untyped_orphan_db(
        &root.join("untyped_orphan_spacing_v10"),
        10,
        spacing_fact,
        spacing_tip,
    );
    write_rework9_untyped_orphan_db(
        &root.join("untyped_orphan_spacing_v6"),
        6,
        spacing_fact,
        spacing_tip,
    );
    write_rework9_untyped_orphan_db(
        &root.join("valid_unrelated_other_v10"),
        10,
        "Stood in melee cleave during enemy offensive cooldowns.",
        "Reposition behind a pillar when enemy melee pops cooldowns.",
    );

    println!("Wrote Rework 9 Visual QA fixtures to {}", root.display());
}

/// Helper: seed an isolated `coach.sqlite` DB with a structured `precognition: true` kick
/// whose legacy saved finding used old Penance wording (proving factual Precognition survives
/// with canonical copy while channel-blame is stripped).
fn write_rework10_structured_precog_db(data_dir: &std::path::Path, version: i32) {
    fs::create_dir_all(data_dir).unwrap();
    let db = data_dir.join("coach.sqlite");
    let priest = engine::Spec {
        id: 256,
        class: "Priest".into(),
        name: "Discipline".into(),
    };
    let kick = engine::Kick {
        at_ms: 10_682,
        spell: "Kick".into(),
        target: priest.clone(),
        target_participant: None,
        landed: false,
        reason: "No interrupt logged after Penance began. The target gained Precognition.".into(),
        precognition: true,
        outcome: Some(engine::KickOutcome::Penance),
    };
    let finding = engine::Finding {
        round: 1,
        at_ms: 10_682,
        fact: "You used Kick on Discipline Priest. No interrupt logged after Penance began. The target gained Precognition.".into(),
        confidence: "Medium".into(),
        tip: "Penance channel was not interrupted -> kick earlier in the channel or hold Kick to avoid giving Precognition.".into(),
        kind: None,
    };
    let round = engine::Round {
        id: format!("rework10-v{version}-precog"),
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
        own: engine::Spec {
            id: 261,
            class: "Rogue".into(),
            name: "Subtlety".into(),
        },
        enemies: vec![priest],
        replay: engine::Replay {
            file: data_dir.join("unavailable-replay.txt"),
            start: 0,
            end: 100,
            build: "12.1.7".into(),
        },
        rules: (version, 5),
        kicks: vec![kick],
        findings: vec![finding.clone()],
        all_findings: if version >= 10 {
            vec![finding]
        } else {
            Vec::new()
        },
        ..Default::default()
    };
    let stored = serde_json::json!({
        "start": 1766997600000_i64,
        "roster": 0_u64,
        "round": &round,
    });
    let conn = rusqlite::Connection::open(&db).unwrap();
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS rounds(id TEXT,version INTEGER,quality INTEGER,data TEXT,PRIMARY KEY(id,version))",
    )
    .unwrap();
    conn.execute(
        "INSERT INTO rounds VALUES(?1,?2,?3,?4)",
        rusqlite::params![round.id, version, 1_000_i64, stored.to_string()],
    )
    .unwrap();
}

#[test]
fn t07_rework10_historical_penance_orphan_suppressed_and_precog_preserved_ui() {
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());

    let penance_fact =
        "You used Kick on Discipline Priest. No interrupt logged after Penance began.";
    let penance_tip = "Penance channel was not interrupted -> kick earlier in the channel or hold Kick to avoid giving Precognition.";

    // 1. Verbatim historical Penance untyped orphan at v10 -> Mistakes 0 in Review, 0 in Trends.
    let v10_dir = temp_dir("rework10-penance-v10");
    write_rework9_untyped_orphan_db(&v10_dir, 10, penance_fact, penance_tip);
    let mut app_v10 = App::new(
        &cc,
        crate::Args {
            logs: None,
            no_detect: true,
            ..Default::default()
        },
        v10_dir.clone(),
        std::time::Instant::now(),
    );
    wait_db(&mut app_v10);
    app_v10.page = Page::Review;
    app_v10.set_round(0);
    let _ = frame(&mut app_v10, &ctx, egui::vec2(1440.0, 900.0));
    let txt_v10 = wait_frame_ready(&mut app_v10, &ctx, egui::vec2(1440.0, 900.0));
    assert!(
        txt_v10.contains("Mistakes\n0")
            && txt_v10.contains("Clean round. No mistakes flagged.")
            && !txt_v10.contains("Penance channel was not interrupted")
            && !txt_v10.contains("after Penance began"),
        "Rework 10 v10 verbatim Penance orphan must render 0 mistakes:\n{txt_v10}"
    );
    let ins_v10 = engine::insights(
        &app_v10.report.matches,
        None,
        None,
        engine::TimeWindow::All,
        0,
    );
    assert_eq!(ins_v10.trend.scored_rounds, 1);
    assert_eq!(ins_v10.trend.total_mistakes, 0);
    drop(app_v10);
    let _ = fs::remove_dir_all(&v10_dir);

    // 2. Verbatim historical Penance untyped orphan at v6 -> Mistakes 0 in Review, older rule in Trends.
    let v6_dir = temp_dir("rework10-penance-v6");
    write_rework9_untyped_orphan_db(&v6_dir, 6, penance_fact, penance_tip);
    let mut app_v6 = App::new(
        &cc,
        crate::Args {
            logs: None,
            no_detect: true,
            ..Default::default()
        },
        v6_dir.clone(),
        std::time::Instant::now(),
    );
    wait_db(&mut app_v6);
    app_v6.page = Page::Review;
    app_v6.set_round(0);
    let _ = frame(&mut app_v6, &ctx, egui::vec2(1440.0, 900.0));
    let txt_v6 = wait_frame_ready(&mut app_v6, &ctx, egui::vec2(1440.0, 900.0));
    assert!(
        txt_v6.contains("Mistakes\n0")
            && txt_v6.contains("Clean round. No mistakes flagged.")
            && !txt_v6.contains("Penance channel was not interrupted"),
        "Rework 10 v6 verbatim Penance orphan must render 0 mistakes:\n{txt_v6}"
    );
    let ins_v6 = engine::insights(
        &app_v6.report.matches,
        None,
        None,
        engine::TimeWindow::All,
        0,
    );
    assert_eq!(ins_v6.trend.scored_rounds, 0);
    assert_eq!(ins_v6.trend.older_rule_rounds, 1);
    assert_eq!(ins_v6.trend.total_mistakes, 0);
    drop(app_v6);
    let _ = fs::remove_dir_all(&v6_dir);

    // 3. Structured `precognition: true` kick -> Mistakes 1 with factual canonical Precognition copy.
    let precog_dir = temp_dir("rework10-precog-v10");
    write_rework10_structured_precog_db(&precog_dir, 10);
    let mut app_precog = App::new(
        &cc,
        crate::Args {
            logs: None,
            no_detect: true,
            ..Default::default()
        },
        precog_dir.clone(),
        std::time::Instant::now(),
    );
    wait_db(&mut app_precog);
    app_precog.page = Page::Review;
    app_precog.set_round(0);
    let _ = frame(&mut app_precog, &ctx, egui::vec2(1440.0, 900.0));
    let txt_precog = wait_frame_ready(&mut app_precog, &ctx, egui::vec2(1440.0, 900.0));
    assert!(
        txt_precog.contains("Mistakes\n1")
            && txt_precog.contains("No interrupt logged, giving Precognition.")
            && txt_precog.contains("gained 4 s of Precognition immunity")
            && !txt_precog.contains("Penance channel was not interrupted")
            && !txt_precog.contains("after Penance began"),
        "Rework 10 structured Precognition kick must retain factual canonical card:\n{txt_precog}"
    );
    let ins_precog = engine::insights(
        &app_precog.report.matches,
        None,
        None,
        engine::TimeWindow::All,
        0,
    );
    assert_eq!(ins_precog.trend.scored_rounds, 1);
    assert_eq!(ins_precog.trend.total_mistakes, 1);
    drop(app_precog);
    let _ = fs::remove_dir_all(&precog_dir);
}

/// Deterministic Rework 10 Visual QA fixture generator for desktop `--shot` inspection.
#[test]
#[ignore]
fn write_rework10_visual_qa_fixtures() {
    let root = std::env::temp_dir().join("nem-rework10-qa");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();

    let penance_fact =
        "You used Kick on Discipline Priest. No interrupt logged after Penance began.";
    let penance_tip = "Penance channel was not interrupted -> kick earlier in the channel or hold Kick to avoid giving Precognition.";

    write_rework9_untyped_orphan_db(
        &root.join("historical_penance_orphan_v10"),
        10,
        penance_fact,
        penance_tip,
    );
    write_rework9_untyped_orphan_db(
        &root.join("historical_penance_orphan_v6"),
        6,
        penance_fact,
        penance_tip,
    );
    write_rework10_structured_precog_db(&root.join("structured_precog_factual_v10"), 10);

    println!("Wrote Rework 10 Visual QA fixtures to {}", root.display());
}
