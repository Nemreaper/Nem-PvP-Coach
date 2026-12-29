//! Owner execution slips (v6.0 Wave 1 + v6.1 Wave 2):
//! Wave 1 (Tier 1):
//! - `ctl.walled`  — single-target control cast into a DR-immune target
//! - `ctl.wakeup`  — owner broke a teammate's breakable non-root control early
//! - `brst.sealed` — major targeted offensive cooldown cast into an active immunity
//! - `brst.bounce` — whitelisted hard-cast spell reflected into an active reflection aura
//!
//! Wave 2 (Tier 2 + R4 overlap):
//! - `ctl.stacked` — control stacked onto an existing same-DR control (>= 1.5 s left, > 400 ms race guard)
//! - `trk.calm`    — Gladiator's Medallion used while team healthy, healer free, no burst active/incoming
//! - `clr.linger`  — teammate left in removable hard control (>= 3 s) while owner dispel was ready and free
//! - `clr.slow`    — owner cleansed teammate hard control after >= 2.5 s of actionable time
//! - `brst.evade`  — two or more whitelisted physical melee attacks avoided into Evasion / Die by the Sword
//! - `sav.redline` — owner stayed below 35% health for >= 1.5 s with a D2 save ready (suppressed on death)
//! - `ctl.empty`   — targeted single-target control logged no aura or miss event
//! - `clr.haven`   — Retribution Paladin Blessing of Sanctuary missed/late on a stunned teammate (stuns only)
//! - `sav.double`  — two major defensive saves (>= 90 s CD) overlapped >= 3 s above 40% health
//! - `cd.shelf`    — worst priority offense/control cooldown left continuously ready >= 60 s net of control
//! - `brst.solo`   — 3v3 major offensive cast into a free enemy healer with no partner burst or forced save (Low)
use super::*;
use classes::{DamageKind, SpellCategory};
use ledger::{DispelType, DrCategory, Ledger, dr_meta, find_dispel_spell, resolve_owner};
use parse::{EventKind, Segment, UnitId};

const BREAK_MIN_REMAINING_MS: u32 = 2_000;
const BREAK_REACTION_GRACE_MS: u32 = 250;
const BREAK_KILL_GRACE_MS: u32 = 3_000;
const BREAK_FOCUS_WINDOW_MS: u32 = 3_000;
const IMMUNITY_MIN_UP_MS: u32 = 750;
const REFLECT_MIN_UP_MS: u32 = 500;
const OFFENSE_MIN_CD_MS: u32 = 30_000;
const TAIL_SKIP_MS: u32 = 1_000;
const HEALTH_FRESH_MS: u32 = 2_000;
const POSITION_FRESH_MS: u32 = 1_500;
const RANGE_40_YD: f32 = 40.0;
const REDLINE_MIN_MS: u32 = 1_500;
const DOUBLE_SAVE_MIN_OVERLAP_MS: u32 = 3_000;
const DOUBLE_SAVE_MIN_CD_MS: u32 = 90_000;
const SHELF_MIN_ACTIVE_MS: u32 = 75_000;
const SHELF_MIN_IDLE_MS: u32 = 60_000;

/// Static spell-name lookup fallback for legacy v6–v9 slips persisted without `Slip.spell_name`.
pub(crate) fn known_spell_name(spell_id: u32) -> Option<&'static str> {
    match spell_id {
        // Common CC / targeted controls / dispels / physicals / nukes not always in SpellDef
        118 | 61305 | 28271 | 161354 | 161353 | 126819 | 277787 | 61721 | 28272 | 277792
        | 391622 | 460392 | 383121 | 61780 | 161355 | 161372 => Some("Polymorph"),
        51514 | 210873 | 211004 | 211010 | 211015 | 269352 | 277778 | 277784 | 309328 => {
            Some("Hex")
        }
        1833 => Some("Cheap Shot"),
        408 => Some("Kidney Shot"),
        6770 => Some("Sap"),
        1776 => Some("Gouge"),
        2094 => Some("Blind"),
        853 => Some("Hammer of Justice"),
        20066 => Some("Repentance"),
        115750 | 105421 => Some("Blinding Light"),
        210256 => Some("Blessing of Sanctuary"),
        5782 | 118699 => Some("Fear"),
        6789 => Some("Mortal Coil"),
        5484 => Some("Howl of Terror"),
        33786 => Some("Cyclone"),
        5211 => Some("Mighty Bash"),
        22570 | 203123 => Some("Maim"),
        99 => Some("Incapacitating Roar"),
        339 => Some("Entangling Roots"),
        8122 => Some("Psychic Scream"),
        88625 | 200196 | 200200 => Some("Holy Word: Chastise"),
        15487 => Some("Silence"),
        605 => Some("Mind Control"),
        119381 => Some("Leg Sweep"),
        115078 => Some("Paralysis"),
        179057 => Some("Chaos Nova"),
        217832 | 221527 => Some("Imprison"),
        213691 => Some("Scatter Shot"),
        19577 | 474421 | 24394 => Some("Intimidation"),
        107570 | 132169 => Some("Storm Bolt"),
        5246 => Some("Intimidating Shout"),
        46968 | 132168 => Some("Shockwave"),
        221562 => Some("Asphyxiate"),
        47476 => Some("Strangulate"),
        360806 => Some("Sleep Walk"),
        31661 => Some("Dragon's Breath"),
        305483 | 305485 => Some("Lightning Lasso"),
        336126 => Some("Gladiator's Medallion"),
        // Common dispels
        4987 => Some("Cleanse"),
        213644 => Some("Cleanse Toxins"),
        527 => Some("Purify"),
        213634 => Some("Purify Disease"),
        88423 => Some("Nature's Cure"),
        2782 => Some("Remove Corruption"),
        77130 => Some("Purify Spirit"),
        51886 => Some("Cleanse Spirit"),
        115450 => Some("Detox"),
        218164 => Some("Detox"),
        360823 => Some("Naturalize"),
        365585 => Some("Expunge"),
        475 => Some("Remove Curse"),
        // Common hardcasts / nukes / physicals
        116858 => Some("Chaos Bolt"),
        199786 | 228600 => Some("Glacial Spike"),
        11366 => Some("Pyroblast"),
        19434 => Some("Aimed Shot"),
        257044 | 257045 => Some("Rapid Fire"),
        466930 | 468572 => Some("Black Arrow"),
        212431 | 212680 => Some("Explosive Shot"),
        280719 | 280720 | 282449 => Some("Secret Technique"),
        196819 | 328082 => Some("Eviscerate"),
        12294 => Some("Mortal Strike"),
        167105 | 208086 => Some("Colossus Smash"),
        255937 | 403695 | 246807 => Some("Wake of Ashes"),
        357208 | 357209 => Some("Fire Breath"),
        473728 | 1213649 | 1214595 => Some("Void Ray"),
        1247227 => Some("Crimson Tempest"),
        1257052 | 1257065 => Some("Dark Harvest"),
        1246167 | 1246168 | 1246169 | 370970 => Some("The Hunt"),
        360194 => Some("Deathmark"),
        274837 | 274838 => Some("Feral Frenzy"),
        316099 | 1259790 => Some("Unstable Affliction"),
        _ => None,
    }
}

/// Canonical human-readable title for each structured Nem slip slug.
pub fn slip_title(rule: &str) -> Option<&'static str> {
    match rule {
        "ctl.walled" => Some("Control on a walled target"),
        "ctl.wakeup" => Some("Woke a partner's target"),
        "ctl.blocked" => Some("Control stopped or hit nobody"),
        "brst.whiff" => Some("Offensive cast hit nobody"),
        "brst.mitigated" => Some("Burst into major reduction"),
        "brst.sealed" => Some("Big button on a sealed target"),
        "brst.bounce" => Some("Your cast came back"),
        "ctl.stacked" => Some("Control on top of control"),
        "trk.calm" => Some("Medallion in a quiet moment"),
        "trk.held" => Some("Held Medallion through fatal CC"),
        "clr.linger" => Some("Partner left in removable control"),
        "clr.slow" => Some("Slow cleanse"),
        "clr.curse" => Some("Partner left in a curse"),
        "clr.curse_slow" => Some("Slow decurse"),
        "brst.evade" => Some("Attacks into Evasion"),
        "brst.parry" => Some("Melee hits into parry"),
        "sav.redline" => Some("Stayed low with a save in hand"),
        "sav.avoid_cc" => Some("Avoidable CC while ally low"),
        "ctl.empty" => Some("Control found nobody"),
        "clr.haven" => Some("Partner stunned with Sanctuary up"),
        "clr.haven_slow" => Some("Slow Blessing of Sanctuary"),
        "sav.double" => Some("Two big saves at once"),
        "cd.shelf" => Some("Button left on the shelf"),
        "brst.solo" => Some("Burst without setup or partner"),
        "shf.again" => Some("Same mistake, several rounds"),
        _ => None,
    }
}

/// Curated physical melee abilities eligible for `brst.evade` and `brst.parry`
/// (excludes pure magic & bare auto-attacks alone; includes verified 12.1.7 melee IDs).
const PHYSICAL_MELEE_WHITELIST: &[u32] = &[
    // Warrior
    12294, 163201, 5308, 281000, 167105, 7384, 23881, 85288, 184367, 23922, 107570, 436358,
    // Rogue (incl. 12.1.7 IDs: 328082, 1269209, 53, 282449, 441144)
    196819, 328082, 32645, 185438, 280719, 282449, 2098, 315341, 1329, 53, 1269209, 441144, 408,
    1833, // Paladin
    85256, 383328, 184575, 24275, 255937, 35395, // Death Knight
    49020, 55090, 49998, 49143, 85948, // Monk (incl. 12.1.7 Fists of Fury hit 117418)
    107428, 113656, 117418, 392983, 100784, // Feral Druid
    22568, 5221, 1822, 22570, // Demon Hunter
    162794, 201427, 188499, 210152, 258860, 370965, // Survival Hunter
    259387, 186270, 259489, 1250646, // Enhancement Shaman
    17364, 115356, 60103,
];

/// Physical ranged abilities dodged into Evasion (`brst.evade` only, excluded from `brst.parry`).
const PHYSICAL_RANGED_EVADE_WHITELIST: &[u32] = &[19434, 257045];

/// Curated 24 high-impact offensive nukes/finishers evaluated by `brst.mitigated` and `brst.sealed`.
const HIGH_IMPACT_NUKES: &[u32] = &[
    116858, 199786, 11366, 19434, 257044, 466930, 212431, 280719, 196819, 328082, 185438, 32645,
    12294, 163201, 167105, 383328, 255937, 49020, 22568, 107428, 113656, 117014, 51505, 282449,
];

/// Targeted Magic projectiles conservatively suppressed during enemy Grounding Totem windows (B3).
const WHIFF_GROUNDING_MAGIC_PROJECTILES: &[u32] = &[116858, 199786, 375901, 205021, 263165];

const WHIFF_CONTACT_DAMAGE: u8 = 1 << 0;
const WHIFF_CONTACT_PERIODIC: u8 = 1 << 1;
const WHIFF_CONTACT_ABSORBED: u8 = 1 << 2;
const WHIFF_CONTACT_MISSED: u8 = 1 << 3;
const WHIFF_CONTACT_AURA_APPLIED: u8 = 1 << 4;
const WHIFF_CONTACT_AURA_REFRESH: u8 = 1 << 5;

#[derive(Clone, Copy)]
struct WhiffOffensiveDef {
    cast_id: u32,
    name: &'static str,
    contact_ids: &'static [u32],
    contact_mask: u8,
    window_ms: u32,
    allow_nil_dst: bool,
}

/// Replay-verified 21-row `WHIFF_OFFENSIVES` table (15 targeted + 6 nil-target cones/PB-AoEs;
/// 0 false flags across 716 pre-ARENA_MATCH_END / 715 <= duration_ms real 12.1.7 casts).
/// Omitted intentionally (B2): Sundering (197214, Totemic self-buff/summon value), plus
/// 0-local-cast rows Execution Sentence (343527), Eye Beam (198013), Warbreaker (262161),
/// and legacy The Hunt (370965).
const WHIFF_OFFENSIVES: &[WhiffOffensiveDef] = &[
    // 15 Targeted rows (allow_nil_dst = false)
    WhiffOffensiveDef {
        cast_id: 280719,
        name: "Secret Technique",
        contact_ids: &[280719, 280720, 282449],
        contact_mask: WHIFF_CONTACT_DAMAGE | WHIFF_CONTACT_ABSORBED | WHIFF_CONTACT_MISSED,
        window_ms: 1_500,
        allow_nil_dst: false,
    },
    WhiffOffensiveDef {
        cast_id: 19434,
        name: "Aimed Shot",
        contact_ids: &[19434],
        contact_mask: WHIFF_CONTACT_DAMAGE | WHIFF_CONTACT_ABSORBED | WHIFF_CONTACT_MISSED,
        window_ms: 1_500,
        allow_nil_dst: false,
    },
    WhiffOffensiveDef {
        cast_id: 466930,
        name: "Black Arrow",
        contact_ids: &[466930, 468572],
        contact_mask: WHIFF_CONTACT_AURA_APPLIED
            | WHIFF_CONTACT_DAMAGE
            | WHIFF_CONTACT_PERIODIC
            | WHIFF_CONTACT_ABSORBED
            | WHIFF_CONTACT_MISSED,
        window_ms: 1_500,
        allow_nil_dst: false,
    },
    WhiffOffensiveDef {
        cast_id: 257044,
        name: "Rapid Fire",
        contact_ids: &[257044, 257045],
        contact_mask: WHIFF_CONTACT_AURA_APPLIED
            | WHIFF_CONTACT_DAMAGE
            | WHIFF_CONTACT_ABSORBED
            | WHIFF_CONTACT_MISSED,
        window_ms: 1_500,
        allow_nil_dst: false,
    },
    WhiffOffensiveDef {
        cast_id: 199786,
        name: "Glacial Spike",
        contact_ids: &[199786, 228600],
        contact_mask: WHIFF_CONTACT_DAMAGE | WHIFF_CONTACT_ABSORBED | WHIFF_CONTACT_MISSED,
        window_ms: 2_000,
        allow_nil_dst: false,
    },
    WhiffOffensiveDef {
        cast_id: 116858,
        name: "Chaos Bolt",
        contact_ids: &[116858],
        contact_mask: WHIFF_CONTACT_DAMAGE | WHIFF_CONTACT_ABSORBED | WHIFF_CONTACT_MISSED,
        window_ms: 2_200,
        allow_nil_dst: false,
    },
    WhiffOffensiveDef {
        cast_id: 322109,
        name: "Touch of Death",
        contact_ids: &[322109],
        contact_mask: WHIFF_CONTACT_DAMAGE | WHIFF_CONTACT_ABSORBED | WHIFF_CONTACT_MISSED,
        window_ms: 1_200,
        allow_nil_dst: false,
    },
    WhiffOffensiveDef {
        cast_id: 392983,
        name: "Strike of the Windlord",
        contact_ids: &[392983],
        contact_mask: WHIFF_CONTACT_AURA_APPLIED
            | WHIFF_CONTACT_DAMAGE
            | WHIFF_CONTACT_ABSORBED
            | WHIFF_CONTACT_MISSED,
        window_ms: 1_200,
        allow_nil_dst: false,
    },
    WhiffOffensiveDef {
        cast_id: 375901,
        name: "Mindgames",
        contact_ids: &[375901],
        contact_mask: WHIFF_CONTACT_AURA_APPLIED
            | WHIFF_CONTACT_DAMAGE
            | WHIFF_CONTACT_ABSORBED
            | WHIFF_CONTACT_MISSED,
        window_ms: 1_500,
        allow_nil_dst: false,
    },
    WhiffOffensiveDef {
        cast_id: 274837,
        name: "Feral Frenzy",
        contact_ids: &[274837, 274838],
        contact_mask: WHIFF_CONTACT_AURA_APPLIED
            | WHIFF_CONTACT_DAMAGE
            | WHIFF_CONTACT_ABSORBED
            | WHIFF_CONTACT_MISSED,
        window_ms: 1_500,
        allow_nil_dst: false,
    },
    WhiffOffensiveDef {
        cast_id: 263165,
        name: "Void Torrent",
        contact_ids: &[263165],
        contact_mask: WHIFF_CONTACT_AURA_APPLIED
            | WHIFF_CONTACT_DAMAGE
            | WHIFF_CONTACT_PERIODIC
            | WHIFF_CONTACT_ABSORBED
            | WHIFF_CONTACT_MISSED,
        window_ms: 1_500,
        allow_nil_dst: false,
    },
    WhiffOffensiveDef {
        cast_id: 205021,
        name: "Ray of Frost",
        contact_ids: &[205021],
        contact_mask: WHIFF_CONTACT_AURA_APPLIED
            | WHIFF_CONTACT_DAMAGE
            | WHIFF_CONTACT_PERIODIC
            | WHIFF_CONTACT_ABSORBED
            | WHIFF_CONTACT_MISSED,
        window_ms: 1_500,
        allow_nil_dst: false,
    },
    WhiffOffensiveDef {
        cast_id: 1246167,
        name: "The Hunt",
        contact_ids: &[1246167, 1246168, 1246169, 370970],
        contact_mask: WHIFF_CONTACT_AURA_APPLIED
            | WHIFF_CONTACT_DAMAGE
            | WHIFF_CONTACT_PERIODIC
            | WHIFF_CONTACT_ABSORBED
            | WHIFF_CONTACT_MISSED,
        window_ms: 2_000,
        allow_nil_dst: false,
    },
    WhiffOffensiveDef {
        cast_id: 360194,
        name: "Deathmark",
        contact_ids: &[360194],
        contact_mask: WHIFF_CONTACT_AURA_APPLIED
            | WHIFF_CONTACT_AURA_REFRESH
            | WHIFF_CONTACT_PERIODIC
            | WHIFF_CONTACT_ABSORBED
            | WHIFF_CONTACT_MISSED,
        window_ms: 2_500,
        allow_nil_dst: false,
    },
    WhiffOffensiveDef {
        cast_id: 212431,
        name: "Explosive Shot",
        contact_ids: &[212431, 212680],
        contact_mask: WHIFF_CONTACT_AURA_APPLIED
            | WHIFF_CONTACT_AURA_REFRESH
            | WHIFF_CONTACT_DAMAGE
            | WHIFF_CONTACT_PERIODIC
            | WHIFF_CONTACT_ABSORBED
            | WHIFF_CONTACT_MISSED,
        window_ms: 3_500,
        allow_nil_dst: false,
    },
    // 6 Nil-target cone / PB-AoE rows (allow_nil_dst = true, target = None)
    WhiffOffensiveDef {
        cast_id: 255937,
        name: "Wake of Ashes",
        contact_ids: &[255937, 403695, 246807],
        contact_mask: WHIFF_CONTACT_DAMAGE
            | WHIFF_CONTACT_ABSORBED
            | WHIFF_CONTACT_MISSED
            | WHIFF_CONTACT_AURA_APPLIED,
        window_ms: 1_200,
        allow_nil_dst: true,
    },
    WhiffOffensiveDef {
        cast_id: 167105,
        name: "Colossus Smash",
        contact_ids: &[167105, 208086],
        contact_mask: WHIFF_CONTACT_DAMAGE
            | WHIFF_CONTACT_ABSORBED
            | WHIFF_CONTACT_MISSED
            | WHIFF_CONTACT_AURA_APPLIED,
        window_ms: 1_200,
        allow_nil_dst: true,
    },
    WhiffOffensiveDef {
        cast_id: 357208,
        name: "Fire Breath",
        contact_ids: &[357208, 357209],
        contact_mask: WHIFF_CONTACT_DAMAGE
            | WHIFF_CONTACT_PERIODIC
            | WHIFF_CONTACT_ABSORBED
            | WHIFF_CONTACT_MISSED
            | WHIFF_CONTACT_AURA_APPLIED,
        window_ms: 1_500,
        allow_nil_dst: true,
    },
    WhiffOffensiveDef {
        cast_id: 473728,
        name: "Void Ray",
        contact_ids: &[473728, 1213649, 1214595],
        contact_mask: WHIFF_CONTACT_DAMAGE
            | WHIFF_CONTACT_ABSORBED
            | WHIFF_CONTACT_MISSED
            | WHIFF_CONTACT_AURA_APPLIED,
        window_ms: 1_500,
        allow_nil_dst: true,
    },
    WhiffOffensiveDef {
        cast_id: 1247227,
        name: "Crimson Tempest",
        contact_ids: &[1247227],
        contact_mask: WHIFF_CONTACT_DAMAGE
            | WHIFF_CONTACT_PERIODIC
            | WHIFF_CONTACT_ABSORBED
            | WHIFF_CONTACT_MISSED
            | WHIFF_CONTACT_AURA_APPLIED,
        window_ms: 1_200,
        allow_nil_dst: true,
    },
    WhiffOffensiveDef {
        cast_id: 1257052,
        name: "Dark Harvest",
        contact_ids: &[1257052, 1257065],
        contact_mask: WHIFF_CONTACT_DAMAGE
            | WHIFF_CONTACT_ABSORBED
            | WHIFF_CONTACT_MISSED
            | WHIFF_CONTACT_AURA_APPLIED,
        window_ms: 1_200,
        allow_nil_dst: true,
    },
];

/// Curated targeted single-target control casts mapped to expected aura IDs and outcome window (ms).
/// Ground/area controls (traps, rings, totems, AoE stuns/fears) are intentionally excluded.
/// Instant windows use 1,200 ms because 12.1.7 DR-immune `SPELL_MISSED` lines can arrive ~800 ms after cast.
const TARGETED_CONTROLS: &[(u32, &[u32], u32)] = &[
    // Stuns
    (408, &[408], 1_200),              // Kidney Shot
    (1833, &[1833], 1_200),            // Cheap Shot
    (853, &[853], 1_200),              // Hammer of Justice
    (5211, &[5211], 1_200),            // Mighty Bash
    (22570, &[203123], 1_200),         // Maim
    (107570, &[132169], 2_000),        // Storm Bolt
    (19577, &[24394], 2_000),          // Intimidation
    (474421, &[24394], 2_000),         // Intimidation (petless)
    (221562, &[221562], 1_200),        // Asphyxiate
    (89766, &[89766], 2_000),          // Axe Toss
    (305483, &[305485], 1_200),        // Lightning Lasso
    (88625, &[200196, 200200], 1_200), // Holy Word: Chastise
    // Incapacitates
    (118, &[118], 1_200), // Polymorph
    (61305, &[61305], 1_200),
    (28271, &[28271], 1_200),
    (161354, &[161354], 1_200),
    (161353, &[161353], 1_200),
    (126819, &[126819], 1_200),
    (277787, &[277787], 1_200),
    (61721, &[61721], 1_200),
    (28272, &[28272], 1_200),
    (277792, &[277792], 1_200),
    (391622, &[391622], 1_200),
    (460392, &[460392], 1_200),
    (61780, &[61780], 1_200),
    (161355, &[161355], 1_200),
    (161372, &[161372], 1_200),
    (51514, &[51514], 1_200), // Hex
    (210873, &[210873], 1_200),
    (211004, &[211004], 1_200),
    (211010, &[211010], 1_200),
    (211015, &[211015], 1_200),
    (269352, &[269352], 1_200),
    (277778, &[277778], 1_200),
    (277784, &[277784], 1_200),
    (309328, &[309328], 1_200),
    (213691, &[213691], 2_000),         // Scatter Shot
    (115078, &[115078], 1_200),         // Paralysis
    (1776, &[1776], 1_200),             // Gouge
    (6770, &[6770], 1_200),             // Sap
    (217832, &[217832, 221527], 1_200), // Imprison
    (6789, &[6789], 2_000),             // Mortal Coil
    (20066, &[20066], 1_200),           // Repentance
    // Disorients
    (33786, &[33786], 1_200),       // Cyclone
    (2094, &[2094], 1_200),         // Blind
    (5782, &[118699, 5782], 1_200), // Fear
    (360806, &[360806], 1_200),     // Sleep Walk
    // Silences
    (15487, &[15487], 1_200), // Silence
    (47476, &[47476], 1_200), // Strangulate
];

/// True when `id` is a curated single-target control cast or aura spell ID.
pub(crate) fn is_targeted_control_id(id: u32) -> bool {
    id != 0
        && TARGETED_CONTROLS
            .iter()
            .any(|&(cid, aids, _)| cid == id || aids.contains(&id))
}

const BLOCKED_PROACTIVE_UP_MS: u32 = 500;

/// Curated whitelist of intentional hard-cast spells eligible for `brst.bounce`.
/// Automatic procs, passive cleaves, DoT ticks, and pet auto-casts are excluded.
const REFLECT_HARDCASTS: &[u32] = &[
    // Warlock
    116858,  // Chaos Bolt
    6353,    // Soul Fire
    5782,    // Fear
    118699,  // Fear (aura/cast variant)
    48181,   // Haunt
    316099,  // Unstable Affliction
    1259790, // Unstable Affliction (12.1.7)
    // Mage (Polymorph + variants, hard-cast nukes)
    118, 61305, 28271, 161354, 161353, 126819, 277787, 61721, 28272, 277792, 391622, 460392, 383121,
    61780, 161355, 161372, 199786, // Glacial Spike
    11366,  // Pyroblast
    133,    // Fireball
    116,    // Frostbolt
    30451,  // Arcane Blast
    205021, // Ray of Frost
    // Druid
    33786,  // Cyclone
    339,    // Entangling Roots
    194153, // Starfire
    190984, // Wrath
    // Shaman (Hex + variants, hard-cast nukes)
    51514, 210873, 211004, 211010, 211015, 269352, 277778, 277784, 309328, 51505,  // Lava Burst
    117014, // Elemental Blast
    188196, // Lightning Bolt
    // Priest
    605,    // Mind Control
    8092,   // Mind Blast
    375901, // Mindgames
    34914,  // Vampiric Touch
    263165, // Void Torrent
    // Paladin
    20066, // Repentance
    10326, // Turn Evil
    // Evoker
    360806, // Sleep Walk
    361469, // Living Flame
    // Demon Hunter
    370965,  // The Hunt
    1246168, // The Hunt (12.1.7)
];

fn is_reflect_hardcast(spell_id: u32) -> bool {
    REFLECT_HARDCASTS.contains(&spell_id)
}

fn is_enemy_player(s: &Segment, unit: UnitId, owner_team: u32) -> bool {
    s.players.get(&unit).is_some_and(|p| p.team != owner_team)
}

pub(crate) fn detect(
    s: &Segment,
    ledger: &Ledger,
    start_ms: u32,
    end_ms: u32,
    death_findings: &[DeathFinding],
) -> Vec<Slip> {
    if !is_verified_build(&s.r.replay.build) || s.r.bracket.is_bg() {
        return Vec::new();
    }
    let Some(me) = s.players.get(&s.me) else {
        return Vec::new();
    };
    let owner_team = me.team;
    let mut slips = Vec::new();

    // Wave 1 (Tier 1)
    detect_walled(s, ledger, owner_team, &mut slips);
    detect_blocked_control(s, ledger, owner_team, &mut slips);
    detect_wakeup(s, ledger, owner_team, &mut slips);
    detect_whiff(s, ledger, owner_team, &mut slips);
    detect_mitigated(s, ledger, owner_team, &mut slips);
    detect_sealed(s, ledger, owner_team, &mut slips);
    detect_bounce(s, ledger, owner_team, &mut slips);

    // Wave 2 (Tier 2 + R4 overlap)
    detect_stacked(s, ledger, owner_team, &mut slips);
    detect_calm_trinket(s, ledger, owner_team, &mut slips);
    detect_held_trinket(s, ledger, me, owner_team, &mut slips);
    detect_dispels(s, ledger, me, owner_team, &mut slips);
    detect_curse_dispels(s, ledger, me, owner_team, &mut slips);
    detect_avoided_melee(s, ledger, owner_team, &mut slips);
    detect_low_hp_save_held(s, ledger, me, owner_team, death_findings, &mut slips);
    detect_avoid_cc(s, ledger, me, owner_team, &mut slips);
    detect_empty_control(s, ledger, owner_team, &mut slips);
    detect_sanctuary(s, ledger, me, owner_team, &mut slips);
    detect_double_saves(s, ledger, owner_team, &mut slips);
    detect_shelved_cd(s, ledger, me, start_ms, end_ms, &mut slips);
    detect_solo_burst(s, ledger, owner_team, &mut slips);

    slips.sort_by_key(|sl| (sl.at_ms, sl.spell_id));
    slips
}

fn in_tail(at_ms: u32, duration_ms: u32) -> bool {
    duration_ms.saturating_sub(at_ms) < TAIL_SKIP_MS
}

/// Serial-recharge intervals during which a cooldown has zero available charges.
fn cooldown_busy_windows(times: &[u32], cd_ms: u32, charges: u32) -> Vec<(u32, u32)> {
    crate::cooldown::CooldownTimeline::from_uses(cd_ms, charges, times).busy_windows()
}

/// Compute the longest single contiguous ready-unused gap inside `[start_ms, end_ms]`,
/// subtracting owner hard-control time inside each gap. Returns `(net_idle_ms, gap_end_ms)`.
fn longest_ready_gap(
    times: &[u32],
    start_ms: u32,
    end_ms: u32,
    cd_ms: u32,
    charges: u32,
    ledger: &Ledger,
    me: UnitId,
) -> Option<(u32, u32)> {
    crate::cooldown::CooldownTimeline::from_uses(cd_ms, charges, times).longest_ready_gap(
        start_ms,
        end_ms,
        |win_start, win_end| ledger.actionable_ms_in(me, win_start, win_end, &[]).0,
    )
}

fn disjoint_schools(a: DamageKind, b: DamageKind) -> bool {
    matches!(
        (a, b),
        (DamageKind::Magic, DamageKind::Physical | DamageKind::Melee)
            | (DamageKind::Physical | DamageKind::Melee, DamageKind::Magic)
    )
}

/// R4 (`ctl.walled`): owner cast a single-target control spell into a DR-immune enemy
/// when the `IMMUNE` miss event, the 20 s DR ledger, and the absence of immunity auras all agree.
fn detect_walled(s: &Segment, ledger: &Ledger, owner_team: u32, out: &mut Vec<Slip>) {
    let mut seen: BTreeSet<(u32, u32, UnitId)> = BTreeSet::new();
    for (ev_idx, e) in s.events.iter().enumerate() {
        if e.kind != EventKind::SpellMissed || e.extra != "IMMUNE" {
            continue;
        }
        if resolve_owner(s, e.src) != s.me || !is_enemy_player(s, e.dst, owner_team) {
            continue;
        }
        // Garrote - Silence (1330) is an automatic side effect of Assassination's rotational bleed.
        if e.id == 1330 {
            continue;
        }
        let Some(meta) = dr_meta(e.id) else {
            continue;
        };
        if !meta.seen_1217 || meta.aoe {
            continue;
        }
        let Some(&(step, contradicted)) = ledger.dr_at_immune.get(&ev_idx) else {
            continue;
        };
        if step < 2 || contradicted {
            continue;
        }
        if ledger.has_control_immunity(e.dst, e.at, e.school)
            || (meta.dr == DrCategory::Silence && ledger.has_silence_immunity(e.dst, e.at))
        {
            continue;
        }
        if !seen.insert((e.at / 250, e.id, e.dst)) {
            continue;
        }
        let target = death::who(s, e.dst);
        let target_label = target.spec.label();
        out.push(Slip {
            rule: "ctl.walled".into(),
            at_ms: e.at,
            impact: MistakeImpact::High,
            confidence: "High".into(),
            spell_id: e.id,
            spell_name: e.name.clone(),
            target: Some(target),
            fact: format!(
                "{} did nothing. {target_label} had already taken two {}.",
                e.name,
                meta.dr.plural()
            ),
            tip: format!(
                "{target_label} was DR-immune to {} -> wait for the 20 s {} reset before pressing {}.",
                meta.dr.plural(),
                meta.dr.singular(),
                e.name
            ),
        });
    }
}

/// `ctl.blocked` (`cc-002`, Director D1, B3):
/// 1. Verified targeted CC hitting observed `SPELL_MISSED IMMUNE` against a non-DR protection aura
///    (`>= 500 ms` proactive `High`/`High`, `< 500 ms` reactive D1 non-blaming `Opportunity`/`Low`).
/// 2. Magic targeted CC hitting an exact opposing `GroundingTotem` summoned creature GUID (NPC `5925`)
///    with a uniquely tied same-caster/same-spell `SPELL_MISSED` failure and zero enemy player aura
///    (`>= 500 ms` proactive `High`/`High`, `< 500 ms` reactive D1 `Opportunity`/`Low`).
///
/// All PB-AoE `ctl.blocked` coaching (full immunity, partial immunity, and zero-contact spacing)
/// is deferred for this delivery; raw AoE events, Replay, Arena State, and cooldowns remain intact.
fn detect_blocked_control(s: &Segment, ledger: &Ledger, owner_team: u32, out: &mut Vec<Slip>) {
    let enemy_team = 1 - owner_team;
    let mut seen_imm: BTreeSet<(u32, u32, UnitId)> = BTreeSet::new();

    // Arm 1: Observed SPELL_MISSED IMMUNE for targeted CC against non-DR protection aura.
    for e in &s.events {
        if e.kind != EventKind::SpellMissed || e.extra != "IMMUNE" {
            continue;
        }
        if resolve_owner(s, e.src) != s.me
            || !is_enemy_player(s, e.dst, owner_team)
            || in_tail(e.at, s.r.duration_ms)
        {
            continue;
        }
        if !is_targeted_control_id(e.id) {
            continue;
        }
        let is_silence = dr_meta(e.id).is_some_and(|m| m.dr == DrCategory::Silence);
        let Some(prot) = ledger.active_control_immunity(e.dst, e.at, e.school, is_silence) else {
            continue;
        };
        let target = death::who(s, e.dst);
        let target_label = target.spec.label();
        let spell_name = if !e.name.is_empty() {
            e.name.clone()
        } else {
            known_spell_name(e.id).unwrap_or("Control").to_string()
        };

        if !seen_imm.insert((e.at / 250, e.id, e.dst)) {
            continue;
        }
        let up_ms = e.at.saturating_sub(prot.start_ms);
        if up_ms >= BLOCKED_PROACTIVE_UP_MS {
            out.push(Slip {
                rule: "ctl.blocked".into(),
                at_ms: e.at,
                impact: MistakeImpact::High,
                confidence: "High".into(),
                spell_id: e.id,
                spell_name: spell_name.clone(),
                target: Some(target),
                fact: format!(
                    "{spell_name} hit {} on {target_label} ({} was active for {:.1} s).",
                    prot.name,
                    prot.name,
                    f64::from(up_ms) / 1000.0
                ),
                tip: format!(
                    "{} was active on {target_label} -> hold {spell_name} until {} ends or swap targets.",
                    prot.name, prot.name
                ),
            });
        } else {
            out.push(Slip {
                rule: "ctl.blocked".into(),
                at_ms: e.at,
                impact: MistakeImpact::Opportunity,
                confidence: "Low".into(),
                spell_id: e.id,
                spell_name: spell_name.clone(),
                target: Some(target),
                fact: format!("{spell_name} on {target_label} was countered by {}.", prot.name),
                tip: format!(
                    "{target_label} countered {spell_name} with {} (low confidence) -> bait {} first or track its cooldown.",
                    prot.name, prot.name
                ),
            });
        }
    }

    // Arm 2: Grounding Totem tied failure (B3 + Guardrail D2).
    // Bind each Grounding miss uniquely (1-to-1) to its cast and active exact opposing summon.
    let mut consumed_grounding_misses: BTreeSet<usize> = BTreeSet::new();
    for cast in &s.events {
        if !cast.cast() || resolve_owner(s, cast.src) != s.me || in_tail(cast.at, s.r.duration_ms) {
            continue;
        }
        let Some(&(_, aura_ids, _)) = TARGETED_CONTROLS.iter().find(|(id, _, _)| *id == cast.id)
        else {
            continue;
        };
        // Magic CC only (physical CCs cannot be grounded).
        let is_magic = cast.school == 0 || (cast.school & ledger::SCHOOL_MAGIC) != 0;
        if !is_magic {
            continue;
        }
        // Proof 3: zero SPELL_AURA_APPLIED / REFRESH for this cast's CC on any opposing player.
        let landed_on_player = s.events.iter().any(|ev| {
            ev.apply()
                && resolve_owner(s, ev.src) == s.me
                && is_enemy_player(s, ev.dst, owner_team)
                && (ev.id == cast.id || aura_ids.contains(&ev.id))
                && ev.at >= cast.at.saturating_sub(50)
                && ev.at <= cast.at.saturating_add(1_500)
        });
        if landed_on_player {
            continue;
        }
        // Proofs 1 & 2: exact active opposing summoned NPC 5925 totem + uniquely tied failure miss.
        let mut matched: Option<(usize, &ledger::GroundingTotem, u32)> = None;
        for (ev_idx, miss) in s.events.iter().enumerate() {
            if consumed_grounding_misses.contains(&ev_idx)
                || miss.kind != EventKind::SpellMissed
                || miss.src != cast.src
                || miss.id != cast.id
                || miss.at < cast.at.saturating_sub(50)
                || miss.at > cast.at.saturating_add(1_500)
            {
                continue;
            }
            if let Some(gt) = ledger.grounding_totems.iter().find(|gt| {
                gt.team == enemy_team
                    && gt.totem_uid == miss.dst
                    && miss.at >= gt.summon_ms
                    && miss.at <= gt.end_ms
            }) {
                let dt = miss.at.abs_diff(cast.at);
                if matched.is_none_or(|(_, _, best_dt)| dt < best_dt) {
                    matched = Some((ev_idx, gt, dt));
                }
            }
        }
        let Some((miss_idx, gt, _)) = matched else {
            continue;
        };
        consumed_grounding_misses.insert(miss_idx);
        let shaman = death::who_opt(s, gt.owner_uid);
        let shaman_label = shaman
            .as_ref()
            .map_or_else(|| "Enemy Shaman".to_string(), |p| p.spec.label());
        let summon_age = cast.at.saturating_sub(gt.summon_ms);
        let spell_name = if !cast.name.is_empty() {
            cast.name.clone()
        } else {
            known_spell_name(cast.id).unwrap_or("Control").to_string()
        };
        if summon_age >= BLOCKED_PROACTIVE_UP_MS {
            out.push(Slip {
                rule: "ctl.blocked".into(),
                at_ms: cast.at,
                impact: MistakeImpact::High,
                confidence: "High".into(),
                spell_id: cast.id,
                spell_name: spell_name.clone(),
                target: shaman,
                fact: format!(
                    "{spell_name} was grounded by {shaman_label}'s Grounding Totem (active {:.1} s; intended target not logged).",
                    f64::from(summon_age) / 1000.0
                ),
                tip: format!(
                    "Grounding Totem was active on {shaman_label} -> hold {spell_name} until Grounding Totem ends or swap targets."
                ),
            });
        } else {
            out.push(Slip {
                rule: "ctl.blocked".into(),
                at_ms: cast.at,
                impact: MistakeImpact::Opportunity,
                confidence: "Low".into(),
                spell_id: cast.id,
                spell_name: spell_name.clone(),
                target: shaman,
                fact: format!(
                    "{spell_name} on {shaman_label} was countered by Grounding Totem (intended target not logged)."
                ),
                tip: format!(
                    "{shaman_label} countered {spell_name} with Grounding Totem (low confidence) -> bait Grounding Totem first or track its cooldown."
                ),
            });
        }
    }
}

/// R5 (`ctl.wakeup`): owner broke a friendly (teammate or self) breakable non-root control with >= 2 s left,
/// on a non-focus target that did not die within 3 s.
/// - Direct active cast/swing >= 250 ms after CC start -> `High`/`High` (live-verified).
/// - Active cleave/splash `SPELL_AURA_BROKEN_SPELL` (non-DoT, owner cast in `[cc_start + 250, at]`)
///   -> `Opportunity`/`Low` (synthetic-only sub-branch).
fn detect_wakeup(s: &Segment, ledger: &Ledger, owner_team: u32, out: &mut Vec<Slip>) {
    let mut seen: BTreeSet<(u32, u32, UnitId)> = BTreeSet::new();
    for b in &ledger.breaks {
        if b.breaker_owner != s.me || !is_enemy_player(s, b.target, owner_team) {
            continue;
        }
        // Allow both teammate breaks and owner self-breaks (friendly CC caster).
        if s.players
            .get(&b.cc_caster)
            .is_none_or(|p| p.team != owner_team)
        {
            continue;
        }
        let Some(meta) = dr_meta(b.cc_spell_id) else {
            continue;
        };
        if !meta.seen_1217 || !meta.breakable || meta.dr == DrCategory::Root {
            continue;
        }
        let remaining_ms = b.cc_expected_end_ms.saturating_sub(b.at_ms);
        if remaining_ms < BREAK_MIN_REMAINING_MS {
            continue;
        }
        // Grace window for human reaction time and already-in-flight damage right after CC lands.
        if b.at_ms.saturating_sub(b.cc_start_ms) < BREAK_REACTION_GRACE_MS {
            continue;
        }
        // Suppress if the target died within 3 s of the break (securing a kill).
        let killed_soon = s.events.iter().any(|e| {
            e.player_death
                && e.dst == b.target
                && e.at >= b.at_ms
                && e.at.saturating_sub(b.at_ms) <= BREAK_KILL_GRACE_MS
        });
        if killed_soon {
            continue;
        }
        // Suppress periodic damage ticks (DoTs) or pre-existing DoTs applied before the control landed.
        let is_periodic_tick = s.events.iter().any(|e| {
            e.kind == EventKind::SpellPeriodicDamage
                && resolve_owner(s, e.src) == s.me
                && e.dst == b.target
                && e.id == b.breaker_spell_id
                && e.at.abs_diff(b.at_ms) <= 50
        });
        if is_periodic_tick {
            continue;
        }
        let pre_cc_dot = b.breaker_spell_id != 0
            && s.events.iter().any(|e| {
                e.apply()
                    && resolve_owner(s, e.src) == s.me
                    && e.dst == b.target
                    && e.id == b.breaker_spell_id
                    && e.at < b.cc_start_ms
            });
        if pre_cc_dot {
            continue;
        }
        // Require the breaking spell itself (or melee swing) to have been actively cast/swung
        // after the reaction grace window for the Direct branch, or an active owner cast inside
        // `[cc_start + 250 ms, at_ms]` for the Cleave/Splash branch.
        let actionable_after = b.cc_start_ms.saturating_add(BREAK_REACTION_GRACE_MS);
        let direct_cast_after = if b.breaker_spell_id == 0 {
            s.events.iter().any(|e| {
                e.kind == EventKind::SwingDamage
                    && resolve_owner(s, e.src) == s.me
                    && e.dst == b.target
                    && e.at >= actionable_after
                    && e.at <= b.at_ms
            })
        } else {
            s.events.iter().any(|e| {
                e.cast()
                    && resolve_owner(s, e.src) == s.me
                    && (e.id == b.breaker_spell_id
                        || (!b.breaker_spell_name.is_empty() && e.name == b.breaker_spell_name))
                    && e.at >= actionable_after
                    && e.at <= b.at_ms
            })
        };
        let active_cleave_break = !direct_cast_after
            && b.breaker_spell_id != 0
            && s.events.iter().any(|e| {
                e.cast()
                    && resolve_owner(s, e.src) == s.me
                    && e.at >= actionable_after
                    && e.at <= b.at_ms
            });
        if !direct_cast_after && !active_cleave_break {
            continue;
        }
        // Suppress if the target was already the team's main damage focus in the prior 3 s.
        let focus_start = b.at_ms.saturating_sub(BREAK_FOCUS_WINDOW_MS);
        let mut dmg_by_enemy: BTreeMap<UnitId, u64> = BTreeMap::new();
        for e in &s.events {
            if e.at < focus_start || e.at >= b.at_ms {
                continue;
            }
            let Some(dmg) = e.damage else { continue };
            if dmg == 0 || !is_enemy_player(s, e.dst, owner_team) {
                continue;
            }
            let src_owner = resolve_owner(s, e.src);
            if s.players
                .get(&src_owner)
                .is_some_and(|p| p.team == owner_team)
            {
                *dmg_by_enemy.entry(e.dst).or_default() += dmg;
            }
        }
        let target_dmg = dmg_by_enemy.get(&b.target).copied().unwrap_or(0);
        let max_enemy_dmg = dmg_by_enemy.values().copied().max().unwrap_or(0);
        if target_dmg > 0 && target_dmg == max_enemy_dmg {
            continue;
        }
        if !seen.insert((b.cc_start_ms, b.cc_spell_id, b.target)) {
            continue;
        }
        let target = death::who(s, b.target);
        let target_label = target.spec.label();
        let breaker = if b.breaker_spell_name.is_empty() {
            "attack"
        } else {
            b.breaker_spell_name.as_str()
        };
        let owner_phrase = if b.cc_caster == s.me {
            "your"
        } else {
            "teammate's"
        };
        if direct_cast_after {
            out.push(Slip {
                rule: "ctl.wakeup".into(),
                at_ms: b.at_ms,
                impact: MistakeImpact::High,
                confidence: "High".into(),
                spell_id: b.breaker_spell_id,
                spell_name: if b.breaker_spell_name.is_empty() {
                    "Melee".into()
                } else {
                    b.breaker_spell_name.clone()
                },
                target: Some(target),
                fact: format!(
                    "Your {breaker} ended {} on {target_label} with {:.1} s left.",
                    b.cc_spell_name,
                    f64::from(remaining_ms) / 1000.0
                ),
                tip: format!(
                    "Direct hit broke {owner_phrase} {} on {target_label} -> swap off controlled targets until {} ends.",
                    b.cc_spell_name, b.cc_spell_name
                ),
            });
        } else {
            out.push(Slip {
                rule: "ctl.wakeup".into(),
                at_ms: b.at_ms,
                impact: MistakeImpact::Opportunity,
                confidence: "Low".into(),
                spell_id: b.breaker_spell_id,
                spell_name: b.breaker_spell_name.clone(),
                target: Some(target),
                fact: format!(
                    "Your splash/cleave hit ({breaker}) ended {} on {target_label} with {:.1} s left.",
                    b.cc_spell_name,
                    f64::from(remaining_ms) / 1000.0
                ),
                tip: format!(
                    "Splash/cleave hit ({breaker}) broke {owner_phrase} {} on {target_label} -> reposition or hold AoE spells until {} ends.",
                    b.cc_spell_name, b.cc_spell_name
                ),
            });
        }
    }
}

/// `brst.whiff` (`offensive-001`, B2, B3): curated 21-row offensive whiff detector with
/// fail-closed overlapping same-key suppression, hostile-only contact across all 21 rows,
/// non-overlapping 1-to-1 matching + prior-active-DoT periodic guard, and conservative
/// consumption of `Ledger.grounding_totems` for targeted Magic projectiles.
fn detect_whiff(s: &Segment, ledger: &Ledger, owner_team: u32, out: &mut Vec<Slip>) {
    let enemy_team = 1 - owner_team;

    struct WhiffCast<'a> {
        ev: &'a parse::Event,
        def: &'static WhiffOffensiveDef,
        key: (UnitId, u32, UnitId),
        suppressed_overlap: bool,
    }

    // Collect eligible owner casts (direct owner `src == s.me`, never pet casts).
    let mut casts: Vec<WhiffCast<'_>> = Vec::new();
    for e in &s.events {
        if !e.cast() || e.src != s.me {
            continue;
        }
        let Some(def) = WHIFF_OFFENSIVES.iter().find(|d| d.cast_id == e.id) else {
            continue;
        };
        if !def.allow_nil_dst && !is_enemy_player(s, e.dst, owner_team) {
            continue;
        }
        let key_dst = if def.allow_nil_dst {
            parse::NO_UNIT
        } else {
            e.dst
        };
        casts.push(WhiffCast {
            ev: e,
            def,
            key: (e.src, e.id, key_dst),
            suppressed_overlap: false,
        });
    }
    if casts.is_empty() {
        return;
    }

    // B2: Fail-closed suppression for EVERY cast in an overlapping same-key cluster
    // (`cast_b.at.saturating_sub(50) <= cast_a.at.saturating_add(window_ms)`).
    let mut by_key: BTreeMap<(UnitId, u32, UnitId), Vec<usize>> = BTreeMap::new();
    for (idx, c) in casts.iter().enumerate() {
        by_key.entry(c.key).or_default().push(idx);
    }
    for indices in by_key.values() {
        for pair in indices.windows(2) {
            let a = pair[0];
            let b = pair[1];
            let a_end = casts[a].ev.at.saturating_add(casts[a].def.window_ms);
            let b_start = casts[b].ev.at.saturating_sub(50);
            if b_start <= a_end {
                casts[a].suppressed_overlap = true;
                casts[b].suppressed_overlap = true;
            }
        }
    }

    // Helper: check whether owner already had an open hostile aura `(dst, spell_id)` strictly
    // before `before_ms` so bare `SPELL_PERIODIC_DAMAGE` ticks from an older DoT cannot mask a whiff.
    let prior_aura_active = |dst: UnitId, spell_id: u32, before_ms: u32| -> bool {
        let mut active = false;
        for ev in &s.events {
            if ev.at >= before_ms {
                break;
            }
            if resolve_owner(s, ev.src) == s.me && ev.dst == dst && ev.id == spell_id {
                if ev.apply() {
                    active = true;
                } else if ev.kind == EventKind::SpellAuraRemoved {
                    active = false;
                }
            }
        }
        active
    };

    let contact_bit = |kind: EventKind| -> u8 {
        match kind {
            EventKind::SpellDamage | EventKind::RangeDamage => WHIFF_CONTACT_DAMAGE,
            EventKind::SpellPeriodicDamage => WHIFF_CONTACT_PERIODIC,
            EventKind::SpellAbsorbed => WHIFF_CONTACT_ABSORBED,
            EventKind::SpellMissed | EventKind::RangeMissed | EventKind::SpellPeriodicMissed => {
                WHIFF_CONTACT_MISSED
            }
            EventKind::SpellAuraApplied => WHIFF_CONTACT_AURA_APPLIED,
            EventKind::SpellAuraRefresh => WHIFF_CONTACT_AURA_REFRESH,
            _ => 0,
        }
    };

    let mut consumed_contacts: BTreeSet<usize> = BTreeSet::new();
    let mut seen: BTreeSet<(u32, u32, UnitId)> = BTreeSet::new();

    for c in &casts {
        if c.suppressed_overlap {
            continue;
        }
        let e = c.ev;
        let def = c.def;
        let end_win = e.at.saturating_add(def.window_ms);
        // Tail guard: full contact window must finish before round end.
        if end_win >= s.r.duration_ms {
            continue;
        }
        let pre_start = e.at.saturating_sub(50);
        let guard_start = e.at.saturating_sub(250);
        let avoid_end = e.at.saturating_add(500);

        // Suppress if matching SPELL_CAST_FAILED occurred just prior.
        if ledger.has_failed_cast_matching(|id| id == e.id, guard_start, e.at) {
            continue;
        }

        if def.allow_nil_dst {
            // Suppress if any enemy died or used an avoid/phase cast in the window.
            let any_enemy_died = s.players.iter().any(|(&uid, p)| {
                p.team == enemy_team
                    && ledger
                        .player_deaths
                        .get(&uid)
                        .is_some_and(|&d| d >= e.at && d <= end_win)
            });
            let any_enemy_avoid = s.players.iter().any(|(&uid, p)| {
                p.team == enemy_team && ledger.has_avoid_cast(uid, guard_start, avoid_end)
            });
            if any_enemy_died || any_enemy_avoid {
                continue;
            }
        } else {
            // Targeted row suppressions: target death, avoid/phase cast, immunity/reflect, Grounding Totem.
            if ledger
                .player_deaths
                .get(&e.dst)
                .is_some_and(|&d| d >= e.at && d <= end_win)
                || ledger.has_avoid_cast(e.dst, guard_start, avoid_end)
                || ledger
                    .active_damage_immunity(e.dst, e.at, e.school)
                    .is_some()
                || ledger
                    .active_damage_immunity(e.dst, end_win, e.school)
                    .is_some()
                || ledger.active_or_recent_reflect(e.dst, e.at).is_some()
            {
                continue;
            }
            if WHIFF_GROUNDING_MAGIC_PROJECTILES.contains(&e.id)
                && ledger.grounding_totems.iter().any(|gt| {
                    gt.team == enemy_team && gt.summon_ms <= end_win && gt.end_ms >= guard_start
                })
            {
                continue;
            }
        }

        // B2: Non-overlapping 1-to-1 hostile-only contact matching inside [ts - 50, ts + window_ms].
        let mut matched_idx: Option<usize> = None;
        for (ev_idx, ev) in s.events.iter().enumerate() {
            if ev.at < pre_start {
                continue;
            }
            if ev.at > end_win {
                break;
            }
            if consumed_contacts.contains(&ev_idx) {
                continue;
            }
            let bit = contact_bit(ev.kind);
            if bit == 0 || (def.contact_mask & bit) == 0 {
                continue;
            }
            if !def.contact_ids.contains(&ev.id) || resolve_owner(s, ev.src) != s.me {
                continue;
            }
            // Hostile-only contact across ALL 21 rows (never self, never ally).
            if !is_enemy_player(s, ev.dst, owner_team) {
                continue;
            }
            if !def.allow_nil_dst && ev.dst != e.dst {
                continue;
            }
            // Prior-DoT periodic guard: ignore bare SPELL_PERIODIC_DAMAGE ticks from a hostile DoT
            // that was already active before `ts - 50 ms`.
            if ev.kind == EventKind::SpellPeriodicDamage
                && prior_aura_active(ev.dst, ev.id, pre_start)
            {
                continue;
            }
            matched_idx = Some(ev_idx);
            break;
        }
        if let Some(ev_idx) = matched_idx {
            consumed_contacts.insert(ev_idx);
            continue;
        }

        let key_dst = if def.allow_nil_dst {
            parse::NO_UNIT
        } else {
            e.dst
        };
        if !seen.insert((e.at / 250, e.id, key_dst)) {
            continue;
        }
        let spell_name = if !e.name.is_empty() {
            e.name.clone()
        } else {
            def.name.to_string()
        };
        let (target, fact) = if def.allow_nil_dst {
            (
                None,
                format!("{spell_name} logged no hit, absorb, or miss on any enemy."),
            )
        } else {
            let t = death::who(s, e.dst);
            let tl = t.spec.label();
            (
                Some(t),
                format!("{spell_name} on {tl} logged no hit, absorb, or miss inside its window."),
            )
        };
        out.push(Slip {
            rule: "brst.whiff".into(),
            at_ms: e.at,
            impact: MistakeImpact::Opportunity,
            confidence: "Medium".into(),
            spell_id: e.id,
            spell_name: spell_name.clone(),
            target,
            fact,
            tip: format!(
                "{spell_name} logged no contact inside its window -> confirm range, facing, and active escapes before committing {spell_name}."
            ),
        });
    }
}

/// Canonical parent cast ID for offensive burst deduplication so multi-hit / child-spell
/// events from a single cast (e.g. Secret Technique `280719`/`280720`/`282449`, Rapid Fire
/// `257044`/`257045`, Eviscerate `196819`/`328082`) never produce duplicate cards (F6).
fn canonical_burst_spell_id(spell_id: u32) -> u32 {
    match spell_id {
        280719 | 280720 | 282449 => 280719,
        257044 | 257045 => 257044,
        199786 | 228600 => 199786,
        466930 | 468572 => 466930,
        212431 | 212680 => 212431,
        196819 | 328082 => 196819,
        1246167 | 1246168 | 1246169 | 370970 => 1246167,
        274837 | 274838 => 274837,
        316099 | 1259790 => 316099,
        other => classes::find_spell_by_cast(other).map_or(other, |sp| sp.id),
    }
}

/// Sliding same-cast deduplication (`<= 400 ms` or identical recorded `SPELL_CAST_START`)
/// ensuring one cast never emits duplicate cards across 250 ms boundaries or child hits (F6).
fn is_same_cast_dup(
    seen: &mut BTreeMap<(u32, UnitId), (u32, u32)>,
    canonical_id: u32,
    dst: UnitId,
    at_ms: u32,
    cast_at: u32,
) -> bool {
    const SAME_CAST_DEDUP_MS: u32 = 400;
    if let Some(&(prev_at, prev_cast_at)) = seen.get(&(canonical_id, dst))
        && (at_ms.saturating_sub(prev_at) <= SAME_CAST_DEDUP_MS
            || (cast_at < at_ms && cast_at == prev_cast_at))
    {
        return true;
    }
    seen.insert((canonical_id, dst), (at_ms, cast_at));
    false
}

/// `brst.mitigated` (`offensive-002`): high-impact offensive cast started >= 750 ms into a
/// Major Damage Reduction aura (>= 40% reduction) with fresh-HP (< 20% within 2 s) execute
/// suppression, kill-in-3s suppression, and lone-survivor suppression.
fn detect_mitigated(s: &Segment, ledger: &Ledger, owner_team: u32, out: &mut Vec<Slip>) {
    let enemy_team = 1 - owner_team;
    let mut seen: BTreeMap<(u32, UnitId), (u32, u32)> = BTreeMap::new();
    for e in &s.events {
        if !e.cast() || resolve_owner(s, e.src) != s.me || !is_enemy_player(s, e.dst, owner_team) {
            continue;
        }
        if in_tail(e.at, s.r.duration_ms) {
            continue;
        }
        let is_high_nuke = HIGH_IMPACT_NUKES.contains(&e.id);
        let is_major_offense = classes::find_spell_by_cast(e.id).is_some_and(|sp| {
            sp.category == SpellCategory::Offense
                && sp.cd_ms >= OFFENSE_MIN_CD_MS
                && !sp.situational
        });
        if !is_high_nuke && !is_major_offense {
            continue;
        }
        let cast_at = ledger.cast_start_for(e.src, e.id, e.at);
        let Some(dr) = ledger.active_major_dr(e.dst, cast_at) else {
            continue;
        };
        let up_ms = cast_at.saturating_sub(dr.start_ms);
        if up_ms < IMMUNITY_MIN_UP_MS {
            continue;
        }
        // Suppress if target died within 3 s (securing kill).
        let killed_soon = s.events.iter().any(|ev| {
            ev.player_death
                && ev.dst == e.dst
                && ev.at >= e.at
                && ev.at.saturating_sub(e.at) <= BREAK_KILL_GRACE_MS
        });
        if killed_soon {
            continue;
        }
        // Suppress in 1v1 / lone-survivor state (<= 1 living enemy).
        let living_enemies = s
            .players
            .iter()
            .filter(|&(&uid, p)| p.team == enemy_team && ledger.alive_at(uid, e.at))
            .count();
        if living_enemies <= 1 {
            continue;
        }
        // Freshness guard: suppress execute-range finishes ONLY when fresh HP (<= 2 s) is < 20%.
        let execute_range = ledger
            .health_at(e.dst, e.at, HEALTH_FRESH_MS)
            .is_some_and(|(_, cur, max)| max > 0 && u64::from(cur) * 100 < u64::from(max) * 20);
        if execute_range {
            continue;
        }
        let canonical_id = canonical_burst_spell_id(e.id);
        if is_same_cast_dup(&mut seen, canonical_id, e.dst, e.at, cast_at) {
            continue;
        }
        let target = death::who(s, e.dst);
        let target_label = target.spec.label();
        let spell_name = if !e.name.is_empty() {
            e.name.clone()
        } else {
            classes::find_spell_by_cast(e.id)
                .map(|sp| sp.name.to_string())
                .or_else(|| known_spell_name(e.id).map(str::to_string))
                .unwrap_or_else(|| "Offensive cast".into())
        };
        out.push(Slip {
            rule: "brst.mitigated".into(),
            at_ms: e.at,
            impact: MistakeImpact::High,
            confidence: "Medium".into(),
            spell_id: e.id,
            spell_name: spell_name.clone(),
            target: Some(target),
            fact: format!(
                "{spell_name} hit {} on {target_label} ({} was active for {:.1} s).",
                dr.name,
                dr.name,
                f64::from(up_ms) / 1000.0
            ),
            tip: format!(
                "{} was already active on {target_label} -> hold {spell_name} until {} ends or swap pressure.",
                dr.name, dr.name
            ),
        });
    }
}

/// R9 (`brst.sealed`): owner cast a targeted offensive cooldown (>= 30 s) or high-impact nuke
/// into a target protected by a school-matching damage immunity that had been up for >= 750 ms
/// at cast start.
fn detect_sealed(s: &Segment, ledger: &Ledger, owner_team: u32, out: &mut Vec<Slip>) {
    let mut seen: BTreeMap<(u32, UnitId), (u32, u32)> = BTreeMap::new();
    for e in &s.events {
        if !e.cast() || resolve_owner(s, e.src) != s.me {
            continue;
        }
        if !is_enemy_player(s, e.dst, owner_team) {
            continue;
        }
        let spell_opt = classes::find_spell_by_cast(e.id)
            .filter(|sp| sp.category == SpellCategory::Offense && sp.cd_ms >= OFFENSE_MIN_CD_MS);
        let is_high_nuke = HIGH_IMPACT_NUKES.contains(&e.id);
        if spell_opt.is_none() && !is_high_nuke {
            continue;
        }
        let Some(imm) = ledger.active_damage_immunity(e.dst, e.at, e.school) else {
            continue;
        };
        let cast_at = ledger.cast_start_for(e.src, e.id, e.at);
        if cast_at < imm.start_ms.saturating_add(IMMUNITY_MIN_UP_MS) {
            continue;
        }
        let up_ms = cast_at.saturating_sub(imm.start_ms);
        let spell_id = spell_opt.map_or(e.id, |sp| sp.id);
        let spell_name = spell_opt
            .map(|sp| sp.name.to_string())
            .or_else(|| (!e.name.is_empty()).then(|| e.name.clone()))
            .or_else(|| known_spell_name(e.id).map(str::to_string))
            .unwrap_or_else(|| "Attack".into());
        let canonical_id = canonical_burst_spell_id(spell_id);
        if is_same_cast_dup(&mut seen, canonical_id, e.dst, e.at, cast_at) {
            continue;
        }
        let target = death::who(s, e.dst);
        let target_label = target.spec.label();
        out.push(Slip {
            rule: "brst.sealed".into(),
            at_ms: e.at,
            impact: MistakeImpact::High,
            confidence: "High".into(),
            spell_id,
            spell_name: spell_name.clone(),
            target: Some(target),
            fact: format!(
                "{spell_name} hit {} on {target_label}. The target had been in {} for {:.1} s.",
                imm.name,
                imm.name,
                f64::from(up_ms) / 1000.0
            ),
            tip: format!(
                "{} was already active on {target_label} -> hold {spell_name} until {} ends or swap targets.",
                imm.name, imm.name
            ),
        });
    }
}

/// R10 (`brst.bounce`): owner's whitelisted hard-cast spell was reflected by a reflection aura
/// that had already been active for >= 500 ms at cast start.
fn detect_bounce(s: &Segment, ledger: &Ledger, owner_team: u32, out: &mut Vec<Slip>) {
    let mut seen: BTreeMap<(u32, UnitId), (u32, u32)> = BTreeMap::new();
    for e in &s.events {
        if !matches!(e.kind, EventKind::SpellMissed | EventKind::RangeMissed)
            || e.extra != "REFLECT"
        {
            continue;
        }
        if resolve_owner(s, e.src) != s.me || !is_enemy_player(s, e.dst, owner_team) {
            continue;
        }
        if !is_reflect_hardcast(e.id) {
            continue;
        }
        let Some(refl) = ledger.active_or_recent_reflect(e.dst, e.at) else {
            continue;
        };
        let cast_at = ledger.cast_start_for(e.src, e.id, e.at);
        if cast_at < refl.start_ms.saturating_add(REFLECT_MIN_UP_MS) {
            continue;
        }
        let up_ms = cast_at.saturating_sub(refl.start_ms);
        let canonical_id = canonical_burst_spell_id(e.id);
        if is_same_cast_dup(&mut seen, canonical_id, e.dst, e.at, cast_at) {
            continue;
        }
        let target = death::who(s, e.dst);
        let target_label = target.spec.label();
        out.push(Slip {
            rule: "brst.bounce".into(),
            at_ms: e.at,
            impact: MistakeImpact::High,
            confidence: "High".into(),
            spell_id: e.id,
            spell_name: e.name.clone(),
            target: Some(target),
            fact: format!(
                "{} was up {:.1} s before {} landed on {target_label}.",
                refl.name,
                f64::from(up_ms) / 1000.0,
                e.name
            ),
            tip: format!(
                "{} was already active on {target_label} -> cancel or hold {} until {} fades or is cleared.",
                refl.name, e.name, refl.name
            ),
        });
    }
}

/// R4b (`ctl.stacked`): owner stacked a same-DR control onto an unbroken non-root control
/// with >= 1.5 s expected time left, guarding against <= 400 ms teammate timing races.
fn detect_stacked(s: &Segment, ledger: &Ledger, owner_team: u32, out: &mut Vec<Slip>) {
    let mut seen: BTreeSet<(u32, u32, UnitId)> = BTreeSet::new();
    for ov in &ledger.overlaps {
        if ov.new_caster != s.me || !is_enemy_player(s, ov.target, owner_team) {
            continue;
        }
        if ov.new_spell_id == 1330 || in_tail(ov.at_ms, s.r.duration_ms) {
            continue;
        }
        // Suppress AoE control if the same cast cleanly controlled another enemy without overlap.
        if ov.new_aoe {
            let hit_clean_other = ledger.control_intervals.iter().any(|iv| {
                iv.caster == s.me
                    && iv.spell_id == ov.new_spell_id
                    && iv.target != ov.target
                    && is_enemy_player(s, iv.target, owner_team)
                    && iv.start_ms.abs_diff(ov.at_ms) <= 250
                    && !ledger.overlaps.iter().any(|o2| {
                        o2.target == iv.target
                            && o2.new_spell_id == ov.new_spell_id
                            && o2.at_ms.abs_diff(ov.at_ms) <= 250
                    })
            });
            if hit_clean_other {
                continue;
            }
        }
        // Reconcile against actual aura removal when observed (excluding same-DR overwrite
        // removals within <= 50 ms of `ov.at_ms` from counting as a natural early end).
        let actual_natural_end = ledger
            .control_intervals
            .iter()
            .find(|iv| {
                iv.target == ov.target
                    && iv.caster == ov.existing_caster
                    && iv.spell_id == ov.existing_spell_id
                    && iv.start_ms == ov.existing_start_ms
            })
            .filter(|iv| !iv.capped && iv.end_ms.abs_diff(ov.at_ms) > 50)
            .map(|iv| iv.end_ms);

        let remaining_ms = if let Some(natural_end) = actual_natural_end {
            let rem = natural_end.saturating_sub(ov.at_ms);
            if rem <= 1_500 {
                continue;
            }
            rem
        } else {
            // Unconfirmed prior aura: suppress variable combo-point stuns (Kidney Shot 408,
            // Maim aura 203123) once >= 2,000 ms have elapsed, and apply an 0.80 CC-reduction
            // safety margin before testing remaining > 1,500 ms.
            if matches!(ov.existing_spell_id, 408 | 203123)
                && ov.at_ms.saturating_sub(ov.existing_start_ms) >= 2_000
            {
                continue;
            }
            let dr_div = match ov.existing_dr_step {
                0 => 1u32,
                1 => 2,
                _ => 4,
            };
            let max_ms = dr_meta(ov.existing_spell_id).map_or(0, |m| m.max_ms);
            let effective_max = (max_ms / dr_div) * 4 / 5;
            let effective_end = ov.existing_start_ms.saturating_add(effective_max);
            let rem = effective_end.saturating_sub(ov.at_ms);
            if rem <= 1_500 {
                continue;
            }
            rem
        };

        if !seen.insert((ov.at_ms / 250, ov.new_spell_id, ov.target)) {
            continue;
        }
        let target = death::who(s, ov.target);
        let target_label = target.spec.label();
        let impact = if s.r.bracket.is_shuffle() {
            MistakeImpact::Opportunity
        } else {
            MistakeImpact::High
        };
        out.push(Slip {
            rule: "ctl.stacked".into(),
            at_ms: ov.at_ms,
            impact,
            confidence: "High".into(),
            spell_id: ov.new_spell_id,
            spell_name: ov.new_spell_name.clone(),
            target: Some(target),
            fact: format!(
                "{} overlapped {} on {target_label} with {:.1} s left.",
                ov.new_spell_name,
                ov.existing_spell_name,
                f64::from(remaining_ms) / 1000.0
            ),
            tip: format!(
                "{} still had {:.1} s left on {target_label} -> wait until {} is about to fade before pressing {}.",
                ov.existing_spell_name,
                f64::from(remaining_ms) / 1000.0,
                ov.existing_spell_name,
                ov.new_spell_name
            ),
        });
    }
}

/// R7 (`trk.calm`): owner pressed Gladiator's Medallion (336126) to break control when every
/// living teammate had a fresh health sample >= 80%, the team's healer was free, no enemy or
/// allied burst was active, and nobody dropped below 50% within the next 4 s.
fn detect_calm_trinket(s: &Segment, ledger: &Ledger, owner_team: u32, out: &mut Vec<Slip>) {
    let enemy_team = 1 - owner_team;
    for e in &s.events {
        if !e.cast() || e.id != 336126 || e.src != s.me || in_tail(e.at, s.r.duration_ms) {
            continue;
        }
        // Removed control is logged before the Medallion cast in live logs: look back 100 ms.
        let removed = ledger
            .control_intervals
            .iter()
            .filter(|c| {
                c.target == s.me
                    && !matches!(c.category, DrCategory::Root | DrCategory::Disarm)
                    && c.end_ms <= e.at.saturating_add(50)
                    && e.at.saturating_sub(c.end_ms) <= 100
            })
            .max_by_key(|c| c.end_ms);
        let Some(removed) = removed else {
            continue;
        };

        let living_allies: Vec<(UnitId, &parse::Player)> = s
            .players
            .iter()
            .filter(|&(&uid, p)| p.team == owner_team && ledger.alive_at(uid, e.at))
            .map(|(&uid, p)| (uid, p))
            .collect();
        if living_allies.is_empty() {
            continue;
        }

        // Fail-closed: every living teammate must have a fresh (<= 2 s) health sample >= 80%.
        let mut min_hp_pct = 100u32;
        let all_healthy_and_fresh = living_allies.iter().all(|&(uid, _)| {
            ledger
                .health_at(uid, e.at, HEALTH_FRESH_MS)
                .is_some_and(|(_, cur, max)| {
                    if max == 0 {
                        return false;
                    }
                    let pct = ((u64::from(cur) * 100) / u64::from(max)).min(100) as u32;
                    min_hp_pct = min_hp_pct.min(pct);
                    pct >= 80
                })
        });
        if !all_healthy_and_fresh {
            continue;
        }

        // Suppress intentional offensive/tempo trinkets when an enemy is already below 60% HP.
        let enemy_pressured = s.players.iter().any(|(&uid, p)| {
            p.team == enemy_team
                && ledger.alive_at(uid, e.at)
                && ledger
                    .health_at(uid, e.at, HEALTH_FRESH_MS)
                    .is_some_and(|(_, cur, max)| {
                        max > 0 && u64::from(cur) * 100 < u64::from(max) * 60
                    })
        });
        if enemy_pressured {
            continue;
        }

        // Require any other friendly healer to be free at the trinket moment.
        let other_healer_cced = living_allies.iter().any(|&(uid, p)| {
            uid != s.me && classes::is_healer_spec(p.spec) && ledger.is_hard_controlled(uid, e.at)
        });
        if other_healer_cced {
            continue;
        }

        // Suppress if enemy major burst is active or starts within +1.5 s, or own team is bursting.
        let enemy_burst = ledger.team_burst_active(enemy_team, e.at, OFFENSE_MIN_CD_MS)
            || ledger.offense_windows.iter().any(|w| {
                w.team == enemy_team
                    && w.cd_ms >= OFFENSE_MIN_CD_MS
                    && w.start_ms >= e.at
                    && w.start_ms <= e.at.saturating_add(1_500)
            });
        if enemy_burst {
            continue;
        }
        let own_burst = ledger.team_burst_active(owner_team, e.at, OFFENSE_MIN_CD_MS)
            || ledger.offense_windows.iter().any(|w| {
                w.team == owner_team
                    && w.cd_ms >= OFFENSE_MIN_CD_MS
                    && w.start_ms >= e.at
                    && w.start_ms <= e.at.saturating_add(3_000)
            });
        if own_burst {
            continue;
        }

        // Suppress if any teammate drops below 50% within 4 s after the trinket.
        let drop_soon = living_allies.iter().any(|&(uid, _)| {
            ledger
                .min_health_pct_in(uid, e.at, e.at.saturating_add(4_000))
                .is_some_and(|pct| pct < 50)
        });
        if drop_soon {
            continue;
        }

        out.push(Slip {
            rule: "trk.calm".into(),
            at_ms: e.at,
            impact: MistakeImpact::High,
            confidence: "Medium".into(),
            spell_id: 336126,
            spell_name: "Gladiator's Medallion".into(),
            target: None,
            fact: format!(
                "Medallion cleared {} while the team was healthy (lowest ally {min_hp_pct}% HP, no enemy burst active, and nobody dropped below 50% in the next 4 s).",
                removed.spell_name
            ),
            tip: format!(
                "Holding Medallion was safe here (all allies >= {min_hp_pct}% HP, no enemy burst active, and no <50% drop in the next 4 s) -> save Medallion for lethal pressure or enemy cooldowns."
            ),
        });
    }
}

const HELD_TRINKET_REACTION_MS: u32 = 750;
const HELD_TRINKET_HEALER_MIN_CC_MS: u32 = 2_500;
const HELD_TRINKET_CHAIN_GAP_MS: u32 = 400;

fn is_medallion_clearable_cc(cat: DrCategory) -> bool {
    matches!(
        cat,
        DrCategory::Stun | DrCategory::Incapacitate | DrCategory::Disorient
    )
}

/// Major healer throughput/external CDs (beyond `DeathRule::D3`) that can save a dying ally
/// once the healer breaks CC with Gladiator's Medallion.
fn is_healer_ally_save_cd(spell_id: u32) -> bool {
    matches!(
        spell_id,
        // Holy Priest: Spirit of Redemption, Apotheosis, Divine Hymn, Holy Word: Serenity
        215769 | 200183 | 64843 | 2050
        // Discipline Priest: Ultimate Penitence, Evangelism
        | 421453 | 472433
        // Holy Paladin: Aura Mastery, Avenging Wrath
        | 31821 | 31884
        // Restoration Druid: Tranquility, Incarnation: Tree of Life, Convoke, Overgrowth, Nature's Swiftness
        | 740 | 33891 | 391528 | 203651 | 132158
        // Restoration Shaman: Healing Tide Totem, Ascendance, Ancestral Protection Totem
        | 108280 | 114052 | 207399
        // Mistweaver Monk: Revival, Restoral
        | 115310 | 388615
        // Preservation Evoker: Rewind, Emerald Communion, Stasis
        | 363534 | 370960 | 370537
    )
}

fn save_is_ready_with_reaction(
    save: &classes::DeathSave,
    p: &parse::Player,
    events: &[parse::Event],
    actor: UnitId,
    at_ms: u32,
) -> bool {
    let cd = if save.modifier != 0 && p.entries.contains(&save.modifier) {
        save.adjusted_ms
    } else {
        save.cd_ms
    };
    let charges = if save.second != 0 && p.entries.contains(&save.second) {
        2
    } else {
        1
    };
    let mut timeline_events = Vec::new();
    for e in events
        .iter()
        .filter(|e| e.at <= at_ms && e.src == actor && e.cast())
    {
        if save.reset != 0 && e.id == save.reset {
            timeline_events.push(crate::cooldown::CooldownEvent::Reset(e.at));
            continue;
        }
        if save.matches_cast(e.id) {
            timeline_events.push(crate::cooldown::CooldownEvent::Use(e.at));
        }
    }
    timeline_events.extend(classes::extra_cooldown_events(save.id, p, events, actor));
    crate::cooldown::CooldownTimeline::from_events(cd, charges, timeline_events)
        .is_ready_with_reaction(at_ms, HELD_TRINKET_REACTION_MS)
}

/// Option B (`trk.held`): primary trinket coaching rule replacing `trk.followup`.
/// Fires in two high-signal lethal cases:
/// 1. Personal death in CC: owner died while hard-CC'd with Gladiator's Medallion (336126) AND
///    a CC-blocked life-saving D1/D2 defensive ready.
/// 2. Healer ally-death in CC: owner is a healer and an ally died while owner sat >= 2.5 s of
///    blocking CC during lethal pressure with Gladiator's Medallion AND a major external/healing CD ready.
fn detect_held_trinket(
    s: &Segment,
    ledger: &Ledger,
    me: &parse::Player,
    owner_team: u32,
    out: &mut Vec<Slip>,
) {
    if !s.r.complete {
        return;
    }
    let Some(medallion) = classes::find_spell_by_cast(336126) else {
        return;
    };
    let medallion_times: Vec<u32> = s
        .events
        .iter()
        .filter(|e| e.cast() && e.src == s.me && medallion.matches_cast(e.id))
        .map(|e| e.at)
        .collect();
    if !classes::spell_eligible(medallion, me, true, medallion_times.len()) {
        return;
    }
    let (medallion_cd, _) = classes::resolve_cooldown(medallion, me, true);
    let medallion_tl =
        crate::cooldown::CooldownTimeline::from_uses(medallion_cd, 1, &medallion_times);
    let owner_is_healer = classes::is_healer_spec(me.spec);

    let mut dead = BTreeSet::new();
    for (index, death) in s.events.iter().enumerate().filter(|(_, e)| e.player_death) {
        let victim = death.dst;
        if !dead.insert(victim) {
            continue;
        }
        if s.r.bracket.is_shuffle() && dead.len() > 1 {
            break;
        }
        if s.players.get(&victim).is_none_or(|p| p.team != owner_team) {
            continue;
        }
        if victim != s.me && !owner_is_healer {
            continue;
        }

        let prior_events = &s.events[..index];
        let mut hits = prior_events.iter().rev().filter(|e| {
            e.dst == victim
                && e.damage.is_some_and(|n| n > 0)
                && e.at <= death.at
                && death.at.saturating_sub(e.at) <= 1_000
        });
        let Some(hit) = hits
            .clone()
            .find(|e| e.overkill > 0)
            .or_else(|| hits.next())
        else {
            continue;
        };
        let at = hit.at;
        let pressure: Vec<&parse::Event> = prior_events
            .iter()
            .filter(|e| {
                e.dst == victim
                    && e.damage.is_some_and(|n| n > 0)
                    && e.at <= at
                    && at.saturating_sub(e.at) <= 3_000
            })
            .collect();
        if !pressure
            .iter()
            .any(|e| at.saturating_sub(e.at) >= HELD_TRINKET_REACTION_MS)
        {
            continue;
        }
        if !medallion_tl.is_ready_with_reaction(at, HELD_TRINKET_REACTION_MS) {
            continue;
        }

        // Active/just-ended auras on victim for untargetable, lock, and already-active checks.
        let victim_auras = unit_aura_intervals(prior_events, victim, at);
        let victim_has_aura = |pred: &dyn Fn(u32) -> bool| {
            victim_auras.iter().any(|&(id, start, end)| {
                pred(id) && start <= at && end >= at.saturating_sub(HELD_TRINKET_REACTION_MS)
            })
        };
        if victim_has_aura(&classes::is_untargetable) {
            continue;
        }

        if victim == s.me {
            // Case 1: Personal death while hard-CC'd with Medallion + CC-blocked D1/D2 save ready.
            // Merge contiguous Medallion-clearable CC intervals covering `at` (or ending within
            // reaction window) and require the CC chain to have started >= HELD_TRINKET_REACTION_MS
            // (750 ms) before the lethal hit so players are never blamed for late stuns landing
            // 0-749 ms before death.
            let mut own_ccs: Vec<&ledger::ControlInterval> = ledger
                .control_intervals
                .iter()
                .filter(|c| {
                    c.target == s.me && is_medallion_clearable_cc(c.category) && c.start_ms <= at
                })
                .collect();
            own_ccs.sort_by_key(|c| (c.start_ms, c.end_ms));
            let mut chains: Vec<(u32, u32, Vec<&ledger::ControlInterval>)> = Vec::new();
            for c in own_ccs {
                let c_end = c.end_ms.min(at);
                if let Some(prev) = chains.last_mut()
                    && c.start_ms <= prev.1.saturating_add(HELD_TRINKET_CHAIN_GAP_MS)
                {
                    prev.1 = prev.1.max(c_end);
                    prev.2.push(c);
                } else {
                    chains.push((c.start_ms, c_end, vec![c]));
                }
            }
            let Some((chain_start, _, chain_ccs)) = chains
                .into_iter()
                .rev()
                .find(|&(_, end, _)| end >= at.saturating_sub(HELD_TRINKET_REACTION_MS))
            else {
                continue;
            };
            if at.saturating_sub(chain_start) < HELD_TRINKET_REACTION_MS {
                continue;
            }
            let active_ccs: Vec<&ledger::ControlInterval> = chain_ccs
                .into_iter()
                .filter(|c| c.end_ms >= at.saturating_sub(HELD_TRINKET_REACTION_MS))
                .collect();
            if active_ccs.is_empty() {
                continue;
            }
            let mut ready_saves: Vec<&classes::DeathSave> = classes::all_death_saves()
                .iter()
                .filter(|save| {
                    matches!(save.rule, DeathRule::D1 | DeathRule::D2)
                        && save.known(me)
                        && save.relevant(hit)
                        && (save.lock == 0 || !victim_has_aura(&|id| id == save.lock))
                        && !victim_has_aura(&|id| save.matches_aura(id))
                        && active_ccs.iter().any(|c| death::blocked(c.spell_id, save))
                        && save_is_ready_with_reaction(save, me, prior_events, s.me, at)
                })
                .filter(|save| {
                    if save.reduction == 0 {
                        return true;
                    }
                    let incoming: u64 = pressure
                        .iter()
                        .filter(|e| save.relevant(e))
                        .map(|e| e.damage.unwrap_or(0))
                        .sum();
                    incoming.saturating_mul(save.reduction) > hit.overkill.saturating_mul(100)
                })
                .collect();
            if ready_saves.is_empty() {
                continue;
            }
            ready_saves.sort_by_key(|sv| {
                (
                    sv.uncertain,
                    sv.rule,
                    std::cmp::Reverse(sv.reduction),
                    std::cmp::Reverse(sv.cd_ms),
                    sv.id,
                )
            });
            let mut cc_names: Vec<&str> = Vec::new();
            for c in &active_ccs {
                if !c.spell_name.is_empty() && !cc_names.contains(&c.spell_name.as_str()) {
                    cc_names.push(c.spell_name.as_str());
                }
            }
            let cc_label = if cc_names.is_empty() {
                "crowd control".to_string()
            } else {
                cc_names.join(" / ")
            };
            let mut save_names: Vec<&str> = Vec::new();
            for sv in &ready_saves {
                if !save_names.contains(&sv.name) {
                    save_names.push(sv.name);
                }
                if save_names.len() == 2 {
                    break;
                }
            }
            let primary_save = ready_saves[0];
            let saves_label = save_names.join(" / ");
            let confidence = if !primary_save.uncertain && hit.overkill > 0 {
                "High"
            } else {
                "Medium"
            };
            out.push(Slip {
                rule: "trk.held".into(),
                at_ms: death.at,
                impact: MistakeImpact::Critical,
                confidence: confidence.into(),
                spell_id: 336126,
                spell_name: "Gladiator's Medallion".into(),
                target: None,
                fact: format!(
                    "You died in {cc_label} with Gladiator's Medallion and {saves_label} ready."
                ),
                tip: format!(
                    "You were held in {cc_label} during lethal {} pressure with Gladiator's Medallion and {saves_label} ready -> trinket and press {} before lethal damage lands.",
                    hit.name, primary_save.name
                ),
            });
        } else {
            // Case 2: Healer ally-death while healer sat >= 2.5 s of blocking CC with Medallion + major save ready.
            if dead.contains(&s.me) || !ledger.alive_at(s.me, death.at) {
                continue;
            }
            // Respect 40 yd healing range when known (using pre-CC position fallback during long CC chains).
            if ledger
                .distance_at_with_cc_fallback(s.me, victim, at, POSITION_FRESH_MS)
                .is_some_and(|d| d > RANGE_40_YD)
            {
                continue;
            }
            // Merge contiguous Medallion-clearable CC intervals on the healer up to `at`.
            let mut owner_ccs: Vec<&ledger::ControlInterval> = ledger
                .control_intervals
                .iter()
                .filter(|c| {
                    c.target == s.me && is_medallion_clearable_cc(c.category) && c.start_ms <= at
                })
                .collect();
            if owner_ccs.is_empty() {
                continue;
            }
            owner_ccs.sort_by_key(|c| (c.start_ms, c.end_ms));

            struct CcChain<'a> {
                start_ms: u32,
                end_ms: u32,
                items: Vec<&'a ledger::ControlInterval>,
            }
            let mut chains: Vec<CcChain<'_>> = Vec::new();
            for c in owner_ccs {
                let c_end = c.end_ms.min(at);
                if let Some(prev) = chains.last_mut()
                    && c.start_ms <= prev.end_ms.saturating_add(HELD_TRINKET_CHAIN_GAP_MS)
                {
                    prev.end_ms = prev.end_ms.max(c_end);
                    prev.items.push(c);
                } else {
                    chains.push(CcChain {
                        start_ms: c.start_ms,
                        end_ms: c_end,
                        items: vec![c],
                    });
                }
            }
            let Some(chain) = chains
                .into_iter()
                .rev()
                .find(|ch| ch.end_ms >= at.saturating_sub(1_000))
            else {
                continue;
            };
            let chain_dur_ms = chain.end_ms.saturating_sub(chain.start_ms);
            if chain_dur_ms < HELD_TRINKET_HEALER_MIN_CC_MS {
                continue;
            }

            // Collect ready major external (D3) and healer throughput saves blocked by this CC chain.
            // Tuple: (tier_rank, Reverse(cd_ms), spell_id, name) where tier 0 = D3 external, 1 = healer CD.
            let mut ready_saves: Vec<(u8, std::cmp::Reverse<u32>, u32, &'static str)> = Vec::new();
            for save in classes::all_death_saves() {
                if save.rule != DeathRule::D3
                    || !save.known(me)
                    || !save.relevant(hit)
                    || (save.lock != 0 && victim_has_aura(&|id| id == save.lock))
                    || victim_has_aura(&|id| save.matches_aura(id))
                    || !chain.items.iter().any(|c| death::blocked(c.spell_id, save))
                    || !save_is_ready_with_reaction(save, me, prior_events, s.me, at)
                {
                    continue;
                }
                if save.reduction > 0 {
                    let incoming: u64 = pressure
                        .iter()
                        .filter(|e| save.relevant(e))
                        .map(|e| e.damage.unwrap_or(0))
                        .sum();
                    if incoming.saturating_mul(save.reduction) <= hit.overkill.saturating_mul(100) {
                        continue;
                    }
                }
                ready_saves.push((0, std::cmp::Reverse(save.cd_ms), save.id, save.name));
            }
            for spell in classes::spells_for_spec(me.spec) {
                if !is_healer_ally_save_cd(spell.id) {
                    continue;
                }
                let times: Vec<u32> = prior_events
                    .iter()
                    .filter(|e| e.cast() && e.src == s.me && spell.matches_cast(e.id))
                    .map(|e| e.at)
                    .collect();
                if !classes::spell_eligible(spell, me, true, times.len()) {
                    continue;
                }
                let (cd_ms, charges) = classes::resolve_cooldown(spell, me, true);
                let mut evs: Vec<crate::cooldown::CooldownEvent> = times
                    .into_iter()
                    .map(crate::cooldown::CooldownEvent::Use)
                    .collect();
                evs.extend(classes::extra_cooldown_events(
                    spell.id,
                    me,
                    prior_events,
                    s.me,
                ));
                if crate::cooldown::CooldownTimeline::from_events(cd_ms, charges, evs)
                    .is_ready_with_reaction(at, HELD_TRINKET_REACTION_MS)
                {
                    ready_saves.push((1, std::cmp::Reverse(cd_ms), spell.id, spell.name));
                }
            }
            if ready_saves.is_empty() {
                continue;
            }
            ready_saves.sort_unstable();
            let mut save_names: Vec<&str> = Vec::new();
            for &(_, _, _, name) in &ready_saves {
                if !save_names.contains(&name) {
                    save_names.push(name);
                }
                if save_names.len() == 2 {
                    break;
                }
            }
            let primary_save = save_names[0];
            let saves_label = save_names.join(" / ");
            let mut chain_names: Vec<&str> = Vec::new();
            for c in &chain.items {
                if !c.spell_name.is_empty()
                    && chain_names.last().copied() != Some(c.spell_name.as_str())
                {
                    chain_names.push(c.spell_name.as_str());
                }
            }
            let cc_label = if chain_names.is_empty() {
                "crowd control".to_string()
            } else {
                chain_names.join(" -> ")
            };
            let victim_p = death::who(s, victim);
            let victim_label = victim_p.spec.label();
            let cc_secs = f64::from(chain_dur_ms) / 1000.0;
            let confidence = if hit.overkill > 0 { "High" } else { "Medium" };
            out.push(Slip {
                rule: "trk.held".into(),
                at_ms: death.at,
                impact: MistakeImpact::Critical,
                confidence: confidence.into(),
                spell_id: 336126,
                spell_name: "Gladiator's Medallion".into(),
                target: Some(victim_p),
                fact: format!(
                    "Ally {victim_label} died while you sat {cc_secs:.1} s of CC ({cc_label}) with Gladiator's Medallion and {saves_label} ready."
                ),
                tip: format!(
                    "You sat {cc_secs:.1} s of CC ({cc_label}) while {victim_label} died to {} with Gladiator's Medallion and {saves_label} ready -> trinket earlier and commit {primary_save} before lethal pressure lands.",
                    hit.name
                ),
            });
        }
    }
}

/// R8 (`clr.linger`, `clr.slow`): missed (>= 3 s undispelled) or late (>= 2.5 s actionable)
/// cleanse of removable hard control on a teammate, using whitelisted dispel spells, dispel-type
/// matching, 40 yd range check, and Unstable Affliction / Vampiric Touch suppression.
fn detect_dispels(
    s: &Segment,
    ledger: &Ledger,
    me: &parse::Player,
    owner_team: u32,
    out: &mut Vec<Slip>,
) {
    struct OwnerDispel {
        spell: &'static classes::SpellDef,
        ddef: ledger::DispelSpellDef,
        cast_times: Vec<u32>,
        busy: Vec<(u32, u32)>,
    }
    let same_build = is_verified_build(&s.r.replay.build);
    let mut owner_dispels: Vec<OwnerDispel> = Vec::new();
    for spell in classes::spells_for_spec(me.spec) {
        let Some(ddef) = find_dispel_spell(spell.id) else {
            continue;
        };
        if !ddef.proactive {
            continue;
        }
        let times: Vec<u32> = s
            .events
            .iter()
            .filter(|e| e.cast() && e.src == s.me && spell.matches_cast(e.id))
            .map(|e| e.at)
            .collect();
        if !classes::spell_eligible(spell, me, same_build, times.len()) {
            continue;
        }
        let (cd_ms, charges) = classes::resolve_cooldown(spell, me, same_build);
        let busy = cooldown_busy_windows(&times, cd_ms, charges);
        owner_dispels.push(OwnerDispel {
            spell,
            ddef,
            cast_times: times,
            busy,
        });
    }
    if owner_dispels.is_empty() {
        return;
    }

    let is_healer = classes::is_healer_spec(me.spec);
    let impact = if is_healer {
        MistakeImpact::High
    } else {
        MistakeImpact::Opportunity
    };
    let mut seen: BTreeSet<(u32, u32, UnitId)> = BTreeSet::new();

    for iv in &ledger.control_intervals {
        if iv.target == s.me
            || s.players
                .get(&iv.target)
                .is_none_or(|p| p.team != owner_team)
            || in_tail(iv.start_ms, s.r.duration_ms)
        {
            continue;
        }
        let Some(meta) = dr_meta(iv.spell_id) else {
            continue;
        };
        if !meta.seen_1217
            || matches!(meta.dr, DrCategory::Root | DrCategory::Disarm)
            || !matches!(meta.dispel, DispelType::Magic | DispelType::Poison)
        {
            continue;
        }
        let Some(OwnerDispel {
            spell,
            ddef,
            cast_times,
            busy,
        }) = owner_dispels.iter().find(|od| od.ddef.removes(meta.dispel))
        else {
            continue;
        };
        // Suppress if the dispel removes magic and target has Unstable Affliction or Vampiric Touch.
        if (meta.dispel == DispelType::Magic || ddef.removes_magic)
            && ledger.has_dispel_punish(iv.target, iv.start_ms, iv.end_ms)
        {
            continue;
        }
        // Suppress if owner logged a line-of-sight failure or attempted this dispel spell (any locale).
        if ledger.has_los_failure(iv.start_ms, iv.end_ms)
            || ledger.has_failed_cast_matching(|id| spell.matches_cast(id), iv.start_ms, iv.end_ms)
        {
            continue;
        }
        let mid = iv.start_ms + (iv.end_ms.saturating_sub(iv.start_ms)) / 2;
        if ledger
            .distance_at(s.me, iv.target, mid, POSITION_FRESH_MS)
            .or_else(|| ledger.distance_at(s.me, iv.target, iv.start_ms, POSITION_FRESH_MS))
            .is_some_and(|d| d > RANGE_40_YD)
        {
            continue;
        }

        // Pair to a whitelisted SPELL_DISPEL (REMOVED precedes DISPEL in 39 of 40 live cases).
        let matched_dispel = ledger.dispels.iter().find(|d| {
            d.target == iv.target
                && d.removed_spell_id == iv.spell_id
                && d.at_ms >= iv.start_ms
                && d.at_ms <= iv.end_ms.saturating_add(200)
        });

        if let Some(disp) = matched_dispel {
            if disp.caster != s.me {
                continue;
            }
            if ledger
                .distance_at(s.me, iv.target, disp.at_ms, POSITION_FRESH_MS)
                .is_some_and(|d| d > RANGE_40_YD)
            {
                continue;
            }
            let (cd_ms, charges) = classes::resolve_cooldown(spell, me, same_build);
            let prior_times: Vec<u32> = cast_times
                .iter()
                .copied()
                .filter(|&t| t.saturating_add(150) < disp.at_ms)
                .collect();
            let prior_busy = cooldown_busy_windows(&prior_times, cd_ms, charges);
            let (actionable, _) =
                ledger.actionable_ms_in(s.me, iv.start_ms, disp.at_ms, &prior_busy);
            if actionable < 2_500 {
                continue;
            }
            if !seen.insert((iv.start_ms / 250, iv.spell_id, iv.target)) {
                continue;
            }
            let target = death::who(s, iv.target);
            let target_label = target.spec.label();
            out.push(Slip {
                rule: "clr.slow".into(),
                at_ms: disp.at_ms,
                impact,
                confidence: "Medium".into(),
                spell_id: disp.dispel_spell_id,
                spell_name: disp.dispel_spell_name.clone(),
                target: Some(target),
                fact: format!(
                    "{} cleared {} on {target_label} after {:.1} s while you were free.",
                    disp.dispel_spell_name,
                    iv.spell_name,
                    f64::from(actionable) / 1000.0
                ),
                tip: format!(
                    "{} sat on {target_label} while you were free -> press {} sooner once safe and in range.",
                    iv.spell_name, disp.dispel_spell_name
                ),
            });
        } else {
            let dur_ms = iv.end_ms.saturating_sub(iv.start_ms);
            if dur_ms < 3_000 {
                continue;
            }
            // Suppress if owner spent a whitelisted dispel on another teammate during this window.
            let dispelled_other = ledger.dispels.iter().any(|d| {
                d.caster == s.me
                    && d.target != iv.target
                    && d.at_ms >= iv.start_ms
                    && d.at_ms <= iv.end_ms
            });
            if dispelled_other {
                continue;
            }
            let (actionable_ms, max_contig) =
                ledger.actionable_ms_in(s.me, iv.start_ms, iv.end_ms, busy);
            if max_contig < 1_500 {
                continue;
            }
            if !seen.insert((iv.start_ms / 250, iv.spell_id, iv.target)) {
                continue;
            }
            let enemy_team = 1 - owner_team;
            let enemy_burst = ledger.team_burst_active(enemy_team, iv.start_ms, OFFENSE_MIN_CD_MS)
                || ledger.team_burst_active(enemy_team, mid, OFFENSE_MIN_CD_MS)
                || ledger.team_burst_active(enemy_team, iv.end_ms, OFFENSE_MIN_CD_MS);
            let ally_under_75 = s.players.iter().any(|(&uid, p)| {
                p.team == owner_team
                    && ledger.alive_at(uid, iv.start_ms)
                    && ledger
                        .min_health_pct_in(uid, iv.start_ms, iv.end_ms)
                        .is_some_and(|pct| pct < 75)
            });
            let pressured = enemy_burst || ally_under_75;
            let (linger_impact, linger_conf) = if pressured {
                (impact, "Medium")
            } else {
                (MistakeImpact::Opportunity, "Low")
            };
            let target = death::who(s, iv.target);
            let target_label = target.spec.label();
            out.push(Slip {
                rule: "clr.linger".into(),
                at_ms: iv.start_ms,
                impact: linger_impact,
                confidence: linger_conf.into(),
                spell_id: spell.id,
                spell_name: spell.name.into(),
                target: Some(target),
                fact: format!(
                    "{target_label} sat in {} for {:.1} s while you were free with {} ready.",
                    iv.spell_name,
                    f64::from(actionable_ms) / 1000.0,
                    spell.name
                ),
                tip: format!(
                    "{} was estimated ready while {target_label} sat in {} -> dispel sooner when pressure is active, safe, and in range.",
                    spell.name, iv.spell_name
                ),
            });
        }
    }
}

fn is_caster_or_healer_spec(spec_id: u32) -> bool {
    classes::spec_def(spec_id).is_some_and(|sd| {
        matches!(sd.role, classes::SpecRole::Healer)
            || (sd.role == classes::SpecRole::RangedDps && sd.class != classes::ClassId::Hunter)
    })
}

fn is_physical_spec(spec_id: u32) -> bool {
    classes::spec_def(spec_id).is_some_and(|sd| {
        matches!(
            sd.role,
            classes::SpecRole::MeleeDps | classes::SpecRole::Tank
        ) || sd.class == classes::ClassId::Hunter
    })
}

fn curse_relevant_for_spec(spell_id: u32, is_hex: bool, spec_id: u32) -> bool {
    if is_hex {
        return true;
    }
    match spell_id {
        1714 => is_caster_or_healer_spec(spec_id), // Curse of Tongues: casters/healers only
        702 => is_physical_spec(spec_id),          // Curse of Weakness: physical specs only
        334275 => true,                            // Curse of Exhaustion: all specs
        _ => false,
    }
}

/// R8 split (`clr.curse`, `clr.curse_slow`): skipped or slow decurse of `Hex` or role-relevant
/// non-CC curses (`1714`, `702`, `334275`) on a teammate. Curse-only dispels (`475`, `2782`,
/// `51886`) are never blocked by Unstable Affliction / Vampiric Touch.
fn detect_curse_dispels(
    s: &Segment,
    ledger: &Ledger,
    me: &parse::Player,
    owner_team: u32,
    out: &mut Vec<Slip>,
) {
    struct OwnerDecurse {
        spell: &'static classes::SpellDef,
        ddef: ledger::DispelSpellDef,
        cast_times: Vec<u32>,
        busy: Vec<(u32, u32)>,
    }
    let same_build = is_verified_build(&s.r.replay.build);
    let mut owner_dispels: Vec<OwnerDecurse> = Vec::new();
    for spell in classes::spells_for_spec(me.spec) {
        let Some(ddef) = find_dispel_spell(spell.id) else {
            continue;
        };
        if !ddef.proactive || !ddef.removes_curse {
            continue;
        }
        let times: Vec<u32> = s
            .events
            .iter()
            .filter(|e| e.cast() && e.src == s.me && spell.matches_cast(e.id))
            .map(|e| e.at)
            .collect();
        if !classes::spell_eligible(spell, me, same_build, times.len()) {
            continue;
        }
        let (cd_ms, charges) = classes::resolve_cooldown(spell, me, same_build);
        let busy = cooldown_busy_windows(&times, cd_ms, charges);
        owner_dispels.push(OwnerDecurse {
            spell,
            ddef,
            cast_times: times,
            busy,
        });
    }
    if owner_dispels.is_empty() {
        return;
    }
    // Prefer a curse-only dispel if multiple exist so UA/VT never unnecessarily suppresses.
    owner_dispels.sort_by_key(|od| od.ddef.removes_magic);

    let is_healer = classes::is_healer_spec(me.spec);
    let hex_impact = if is_healer {
        MistakeImpact::High
    } else {
        MistakeImpact::Opportunity
    };
    let mut seen: BTreeSet<(u32, u32, UnitId)> = BTreeSet::new();

    for ci in &ledger.curse_intervals {
        if ci.target == s.me || in_tail(ci.start_ms, s.r.duration_ms) {
            continue;
        }
        let Some(target_player) = s.players.get(&ci.target) else {
            continue;
        };
        if target_player.team != owner_team {
            continue;
        }
        if !curse_relevant_for_spec(ci.spell_id, ci.is_hex, target_player.spec) {
            continue;
        }
        // Healers prioritize active Magic CC on allies over non-CC curses.
        if is_healer && !ci.is_hex {
            let ally_in_magic_cc = ledger.control_intervals.iter().any(|iv| {
                iv.target != s.me
                    && s.players
                        .get(&iv.target)
                        .is_some_and(|p| p.team == owner_team)
                    && iv.start_ms < ci.end_ms
                    && iv.end_ms > ci.start_ms
                    && dr_meta(iv.spell_id).is_some_and(|m| {
                        m.seen_1217
                            && m.dispel == DispelType::Magic
                            && !matches!(m.dr, DrCategory::Root | DrCategory::Disarm)
                    })
            });
            if ally_in_magic_cc {
                continue;
            }
        }
        let Some(OwnerDecurse {
            spell,
            ddef,
            cast_times,
            busy,
        }) = owner_dispels.first()
        else {
            continue;
        };
        // Curse-only dispels (475, 2782, 51886) are never blocked by UA/VT;
        // magic+curse dispels (88423, 77130) apply the UA/VT guard.
        if ddef.removes_magic && ledger.has_dispel_punish(ci.target, ci.start_ms, ci.end_ms) {
            continue;
        }
        if ledger.has_los_failure(ci.start_ms, ci.end_ms)
            || ledger.has_failed_cast_matching(|id| spell.matches_cast(id), ci.start_ms, ci.end_ms)
        {
            continue;
        }
        let mid = ci.start_ms + (ci.end_ms.saturating_sub(ci.start_ms)) / 2;
        if ledger
            .distance_at(s.me, ci.target, mid, POSITION_FRESH_MS)
            .or_else(|| ledger.distance_at(s.me, ci.target, ci.start_ms, POSITION_FRESH_MS))
            .is_some_and(|d| d > RANGE_40_YD)
        {
            continue;
        }

        let matched_dispel = ledger.dispels.iter().find(|d| {
            d.target == ci.target
                && d.removed_spell_id == ci.spell_id
                && d.at_ms >= ci.start_ms
                && d.at_ms <= ci.end_ms.saturating_add(200)
        });

        if let Some(disp) = matched_dispel {
            if disp.caster != s.me {
                continue;
            }
            if ledger
                .distance_at(s.me, ci.target, disp.at_ms, POSITION_FRESH_MS)
                .is_some_and(|d| d > RANGE_40_YD)
            {
                continue;
            }
            let (cd_ms, charges) = classes::resolve_cooldown(spell, me, same_build);
            let prior_times: Vec<u32> = cast_times
                .iter()
                .copied()
                .filter(|&t| t.saturating_add(150) < disp.at_ms)
                .collect();
            let prior_busy = cooldown_busy_windows(&prior_times, cd_ms, charges);
            let (actionable, _) =
                ledger.actionable_ms_in(s.me, ci.start_ms, disp.at_ms, &prior_busy);
            let slow_threshold_ms = if ci.is_hex { 2_500 } else { 4_000 };
            if actionable < slow_threshold_ms {
                continue;
            }
            if !seen.insert((ci.start_ms / 250, ci.spell_id, ci.target)) {
                continue;
            }
            let target = death::who(s, ci.target);
            let target_label = target.spec.label();
            let slip_impact = if ci.is_hex {
                hex_impact
            } else {
                MistakeImpact::Opportunity
            };
            out.push(Slip {
                rule: "clr.curse_slow".into(),
                at_ms: disp.at_ms,
                impact: slip_impact,
                confidence: "Medium".into(),
                spell_id: disp.dispel_spell_id,
                spell_name: disp.dispel_spell_name.clone(),
                target: Some(target),
                fact: format!(
                    "{} cleared {} on {target_label} after {:.1} s while you were free.",
                    disp.dispel_spell_name,
                    ci.spell_name,
                    f64::from(actionable) / 1000.0
                ),
                tip: format!(
                    "{} sat on {target_label} while you were free -> press {} sooner once safe and in range.",
                    ci.spell_name, disp.dispel_spell_name
                ),
            });
        } else {
            let dur_ms = ci.end_ms.saturating_sub(ci.start_ms);
            let min_dur_ms = if ci.is_hex { 3_000 } else { 4_000 };
            if dur_ms < min_dur_ms {
                continue;
            }
            let dispelled_other = ledger.dispels.iter().any(|d| {
                d.caster == s.me
                    && d.target != ci.target
                    && d.at_ms >= ci.start_ms
                    && d.at_ms <= ci.end_ms
            });
            if dispelled_other {
                continue;
            }
            let (actionable_ms, max_contig) =
                ledger.actionable_ms_in(s.me, ci.start_ms, ci.end_ms, busy);
            if max_contig < 1_500 {
                continue;
            }
            if !seen.insert((ci.start_ms / 250, ci.spell_id, ci.target)) {
                continue;
            }
            let (slip_impact, slip_conf) = if ci.is_hex {
                let enemy_team = 1 - owner_team;
                let enemy_burst =
                    ledger.team_burst_active(enemy_team, ci.start_ms, OFFENSE_MIN_CD_MS)
                        || ledger.team_burst_active(enemy_team, mid, OFFENSE_MIN_CD_MS)
                        || ledger.team_burst_active(enemy_team, ci.end_ms, OFFENSE_MIN_CD_MS);
                let ally_under_75 = s.players.iter().any(|(&uid, p)| {
                    p.team == owner_team
                        && ledger.alive_at(uid, ci.start_ms)
                        && ledger
                            .min_health_pct_in(uid, ci.start_ms, ci.end_ms)
                            .is_some_and(|pct| pct < 75)
                });
                if enemy_burst || ally_under_75 {
                    (hex_impact, "Medium")
                } else {
                    (MistakeImpact::Opportunity, "Low")
                }
            } else {
                (MistakeImpact::Opportunity, "Medium")
            };
            let target = death::who(s, ci.target);
            let target_label = target.spec.label();
            out.push(Slip {
                rule: "clr.curse".into(),
                at_ms: ci.start_ms,
                impact: slip_impact,
                confidence: slip_conf.into(),
                spell_id: spell.id,
                spell_name: spell.name.into(),
                target: Some(target),
                fact: format!(
                    "{target_label} kept {} for {:.1} s while you were free with {} ready.",
                    ci.spell_name,
                    f64::from(actionable_ms) / 1000.0,
                    spell.name
                ),
                tip: format!(
                    "{} was estimated ready while {target_label} had {} -> decurse sooner when safe and in range.",
                    spell.name, ci.spell_name
                ),
            });
        }
    }
}

/// R11 split (`brst.evade` + `brst.parry`):
/// - `brst.evade`: `DODGE` into `Evasion` (5277) active >= 750 ms (>= 2 hits or >= 1 hit >= 30 s CD),
///   accepting `PHYSICAL_MELEE_WHITELIST` plus physical ranged `19434`/`257045`.
/// - `brst.parry`: `PARRY` into `Die by the Sword` (118038) active >= 750 ms (>= 2 hits or >= 1 hit
///   >= 30 s CD), accepting `PHYSICAL_MELEE_WHITELIST` only (no ranged shots, zero ambient passive parries).
fn detect_avoided_melee(s: &Segment, ledger: &Ledger, owner_team: u32, out: &mut Vec<Slip>) {
    // Group by (target, aura_start_ms, is_parry) -> (first_at_ms, first_spell_id, first_name, count, has_major_cd, aura_name)
    type AvoidHitEntry<'a> = (u32, u32, String, usize, bool, &'a str);
    let mut hits: BTreeMap<(UnitId, u32, bool), AvoidHitEntry<'_>> = BTreeMap::new();
    for e in &s.events {
        if resolve_owner(s, e.src) != s.me
            || !is_enemy_player(s, e.dst, owner_team)
            || in_tail(e.at, s.r.duration_ms)
        {
            continue;
        }
        let is_major_cd =
            classes::find_spell_by_cast(e.id).is_some_and(|sp| sp.cd_ms >= OFFENSE_MIN_CD_MS);

        if matches!(e.kind, EventKind::SpellMissed | EventKind::RangeMissed)
            && e.extra == "DODGE"
            && (PHYSICAL_MELEE_WHITELIST.contains(&e.id)
                || PHYSICAL_RANGED_EVADE_WHITELIST.contains(&e.id))
            && let Some(av) = ledger.active_avoidance_by_id(e.dst, e.at, 5277)
            && e.at.saturating_sub(av.start_ms) >= IMMUNITY_MIN_UP_MS
        {
            let entry = hits
                .entry((e.dst, av.start_ms, false))
                .or_insert_with(|| (e.at, e.id, e.name.clone(), 0, false, av.name.as_str()));
            entry.3 += 1;
            entry.4 |= is_major_cd;
        } else if e.kind == EventKind::SpellMissed
            && e.extra == "PARRY"
            && PHYSICAL_MELEE_WHITELIST.contains(&e.id)
            && let Some(av) = ledger.active_avoidance_by_id(e.dst, e.at, 118038)
            && e.at.saturating_sub(av.start_ms) >= IMMUNITY_MIN_UP_MS
        {
            let entry = hits
                .entry((e.dst, av.start_ms, true))
                .or_insert_with(|| (e.at, e.id, e.name.clone(), 0, false, av.name.as_str()));
            entry.3 += 1;
            entry.4 |= is_major_cd;
        }
    }

    let impact = if s.r.bracket == Bracket::Arena2v2 {
        MistakeImpact::High
    } else {
        MistakeImpact::Opportunity
    };
    for ((dst, _, is_parry), (at_ms, spell_id, spell_name, count, has_major_cd, av_name)) in hits {
        if count < 2 && !has_major_cd {
            continue;
        }
        let target = death::who(s, dst);
        let target_label = target.spec.label();
        let display_spell = if !spell_name.is_empty() {
            spell_name.clone()
        } else {
            known_spell_name(spell_id).unwrap_or("pressure").to_string()
        };
        if is_parry {
            out.push(Slip {
                rule: "brst.parry".into(),
                at_ms,
                impact,
                confidence: "Medium".into(),
                spell_id,
                spell_name: display_spell,
                target: Some(target),
                fact: format!(
                    "{count} melee attack{} parried into {av_name} on {target_label}.",
                    if count == 1 { " was" } else { "s were" }
                ),
                tip: format!(
                    "{av_name} was active on {target_label} -> reposition behind {target_label}, swap targets, or wait out {av_name}."
                ),
            });
        } else {
            out.push(Slip {
                rule: "brst.evade".into(),
                at_ms,
                impact,
                confidence: "Medium".into(),
                spell_id,
                spell_name: display_spell.clone(),
                target: Some(target),
                fact: format!(
                    "{count} physical attack{} dodged into {av_name} on {target_label}.",
                    if count == 1 { " was" } else { "s were" }
                ),
                tip: format!(
                    "Evasion was active on {target_label} -> swap targets or wait out Evasion before spending {display_spell}."
                ),
            });
        }
    }
}

/// Compute all intervals during `[0, until_ms]` when `save` has zero charges available.
fn save_cd_busy_windows(
    save: &classes::DeathSave,
    p: &parse::Player,
    events: &[parse::Event],
    actor: UnitId,
    until_ms: u32,
) -> Vec<(u32, u32)> {
    let cd = if save.modifier != 0 && p.entries.contains(&save.modifier) {
        save.adjusted_ms
    } else {
        save.cd_ms
    };
    let charges = if save.second != 0 && p.entries.contains(&save.second) {
        2
    } else {
        1
    };
    let mut timeline_events = Vec::new();
    for e in events
        .iter()
        .filter(|e| e.at <= until_ms && e.src == actor && e.cast())
    {
        if save.reset != 0 && e.id == save.reset {
            timeline_events.push(crate::cooldown::CooldownEvent::Reset(e.at));
            continue;
        }
        if save.matches_cast(e.id) {
            timeline_events.push(crate::cooldown::CooldownEvent::Use(e.at));
        }
    }
    timeline_events.extend(classes::extra_cooldown_events(save.id, p, events, actor));
    crate::cooldown::CooldownTimeline::from_events(cd, charges, timeline_events).busy_windows()
}

/// Build aura intervals `(spell_id, start_ms, end_ms)` on `unit` up to `until_ms`.
/// Closes on `SPELL_AURA_REMOVED` only (consistent with ledger K2).
fn unit_aura_intervals(
    events: &[parse::Event],
    unit: UnitId,
    until_ms: u32,
) -> Vec<(u32, u32, u32)> {
    let mut open: BTreeMap<(UnitId, u32), u32> = BTreeMap::new();
    let mut out = Vec::new();
    for e in events.iter().filter(|e| e.at <= until_ms && e.dst == unit) {
        let key = (e.src, e.id);
        if e.apply() {
            open.entry(key).or_insert(e.at);
        } else if e.kind == EventKind::SpellAuraRemoved
            && let Some(start) = open.remove(&key)
        {
            out.push((e.id, start, e.at));
        }
    }
    for ((_, id), start) in open {
        out.push((id, start, until_ms));
    }
    out
}

/// Return `(max_len_ms, gap_start_ms)` for the longest continuous unblocked stretch inside `[start_ms, end_ms]`.
fn longest_unblocked_stretch(start_ms: u32, end_ms: u32, blocked: &[(u32, u32)]) -> (u32, u32) {
    if end_ms <= start_ms {
        return (0, start_ms);
    }
    let mut spans: Vec<(u32, u32)> = blocked
        .iter()
        .filter(|&&(bs, be)| bs < end_ms && be > start_ms)
        .map(|&(bs, be)| (bs.max(start_ms), be.min(end_ms)))
        .collect();
    spans.sort_unstable();
    let mut cur = start_ms;
    let mut best_len = 0u32;
    let mut best_start = start_ms;
    for (bs, be) in spans {
        if bs > cur {
            let len = bs - cur;
            if len > best_len {
                best_len = len;
                best_start = cur;
            }
        }
        cur = cur.max(be);
    }
    if end_ms > cur {
        let len = end_ms - cur;
        if len > best_len {
            best_len = len;
            best_start = cur;
        }
    }
    (best_len, best_start)
}

/// Explicit verified minor defensive barriers evaluated by `sav.redline` via `SpellDef`
/// eligibility/cooldown + `owner_auras` + CC-block gates (Exhilaration 109304 and Rallying Cry
/// 97462 are already D2 `DeathSave`s; Alter Time 342245, Holy Word: Serenity 2050, and
/// resource-gated saves like Impending Victory/Feint/Mending Bandage are intentionally excluded).
const REDLINE_MINOR_SAVES: &[(u32, u32)] = &[
    (11426, 11426),   // Ice Barrier (Frost Mage)
    (235313, 235313), // Blazing Barrier (Fire Mage)
    (235450, 235450), // Prismatic Barrier (Arcane Mage)
];

/// R12 (`sav.redline`): owner stayed under 35% health while continuously free AND with a D2
/// personal save or verified `REDLINE_MINOR_SAVES` Mage Barrier ready for >= 1.5 s across >= 2
/// samples under enemy damage. Max 1 per round; suppressed if owner dies shortly after or already
/// has an owner D1/D2 death finding.
fn detect_low_hp_save_held(
    s: &Segment,
    ledger: &Ledger,
    me: &parse::Player,
    owner_team: u32,
    death_findings: &[DeathFinding],
    out: &mut Vec<Slip>,
) {
    let Some(samples) = ledger.health_samples.get(&s.me) else {
        return;
    };
    if samples.len() < 2 {
        return;
    }
    let has_own_death_finding = death_findings
        .iter()
        .any(|d| d.actor.side == Side::Owner && d.victim.side == Side::Owner);

    // Collect contiguous < 35% HP episodes (adjacent sample gap <= 2 s).
    let mut episodes: Vec<(u32, u32, u32)> = Vec::new(); // (start_ms, end_ms, max_hp)
    let mut cur_ep: Option<(u32, u32, usize, u32)> = None;
    for &(t, cur, max) in samples {
        let low = max > 0 && u64::from(cur) * 100 < u64::from(max) * 35;
        if low {
            match cur_ep {
                Some((start, prev_t, cnt, m)) if t.saturating_sub(prev_t) <= HEALTH_FRESH_MS => {
                    cur_ep = Some((start, t, cnt + 1, m.max(max)));
                }
                Some((start, prev_t, cnt, m)) => {
                    if cnt >= 2 && prev_t.saturating_sub(start) >= REDLINE_MIN_MS {
                        episodes.push((start, prev_t, m));
                    }
                    cur_ep = Some((t, t, 1, max));
                }
                None => cur_ep = Some((t, t, 1, max)),
            }
        } else if let Some((start, prev_t, cnt, m)) = cur_ep.take()
            && cnt >= 2
            && prev_t.saturating_sub(start) >= REDLINE_MIN_MS
        {
            episodes.push((start, prev_t, m));
        }
    }
    if let Some((start, prev_t, cnt, m)) = cur_ep
        && cnt >= 2
        && prev_t.saturating_sub(start) >= REDLINE_MIN_MS
    {
        episodes.push((start, prev_t, m));
    }

    for (ep_start, ep_end, max_hp) in episodes {
        if in_tail(ep_end, s.r.duration_ms) {
            continue;
        }
        // Suppress if a death follows (leaves only the death finding).
        if has_own_death_finding
            || s.own_death
                .is_some_and(|d| d >= ep_start && d.saturating_sub(ep_end) <= 10_000)
        {
            continue;
        }
        // Suppress if an immunity, external save, or personal save aura is already active.
        if ledger.has_any_save_aura(s.me, ep_start, ep_end) {
            continue;
        }
        // Require real incoming enemy damage (>= 5% max HP/s) so self-damage dips stay silent.
        let pressure_start = ep_start.saturating_sub(3_000);
        let enemy_hits: Vec<&parse::Event> = s
            .events
            .iter()
            .filter(|e| {
                e.dst == s.me
                    && e.at >= pressure_start
                    && e.at <= ep_end
                    && e.damage.is_some_and(|n| n > 0)
                    && is_enemy_player(s, resolve_owner(s, e.src), owner_team)
            })
            .collect();
        let Some(latest_hit) = enemy_hits.last().copied() else {
            continue;
        };
        let total_dmg: u64 = enemy_hits.iter().filter_map(|e| e.damage).sum();
        let span_s = f64::from(ep_end.saturating_sub(pressure_start).max(1_000)) / 1000.0;
        if (total_dmg as f64) < f64::from(max_hp) * 0.05 * span_s {
            continue;
        }
        // Suppress if owner pressed any personal D1/D2 save or minor barrier during the episode or within 2 s after.
        let save_pressed = s.events.iter().any(|e| {
            e.cast()
                && e.src == s.me
                && e.at >= ep_start
                && e.at <= ep_end.saturating_add(2_000)
                && (classes::all_death_saves().iter().any(|sv| {
                    matches!(sv.rule, DeathRule::D1 | DeathRule::D2) && sv.matches_cast(e.id)
                }) || REDLINE_MINOR_SAVES.iter().any(|&(sid, _)| sid == e.id))
        });
        if save_pressed {
            continue;
        }

        // Reuse all D2 gates across the entire `[ep_start, ep_end]` window: require >= 1,500 ms
        // of continuous time where the candidate save is ready AND the owner is not blocked by CC/lockout.
        let prior_events_len = s.events.partition_point(|e| e.at <= ep_end);
        let prior_events = &s.events[..prior_events_len];
        let owner_auras = unit_aura_intervals(prior_events, s.me, ep_end);

        let ready_d2 = classes::all_death_saves()
            .iter()
            .filter(|save| {
                save.rule == DeathRule::D2 && save.known(me) && save.relevant(latest_hit)
            })
            .filter_map(|save| {
                let mut blocked = save_cd_busy_windows(save, me, prior_events, s.me, ep_end);
                for &(aura_id, a_start, a_end) in &owner_auras {
                    if classes::is_untargetable(aura_id)
                        || (save.lock != 0 && aura_id == save.lock)
                        || save.matches_aura(aura_id)
                        || death::blocked(aura_id, save)
                    {
                        blocked.push((a_start, a_end));
                    }
                }
                let (free_ready_ms, free_start_ms) =
                    longest_unblocked_stretch(ep_start, ep_end, &blocked);
                (free_ready_ms >= REDLINE_MIN_MS).then_some((
                    save.id,
                    save.name,
                    if save.uncertain { "Low" } else { "Medium" },
                    free_ready_ms,
                    free_start_ms,
                    save.uncertain,
                    save.reduction,
                ))
            })
            .min_by_key(|&(id, _, _, free_ready_ms, _, uncertain, reduction)| {
                (
                    uncertain,
                    std::cmp::Reverse(free_ready_ms),
                    std::cmp::Reverse(reduction),
                    id,
                )
            })
            .map(|(id, name, conf, free_ms, start_ms, _, _)| (id, name, conf, free_ms, start_ms));

        let ready_candidate = ready_d2.or_else(|| {
            let same_build = is_verified_build(&s.r.replay.build);
            let mut best_minor: Option<(u32, &'static str, &'static str, u32, u32)> = None;
            for &(spell_id, aura_id) in REDLINE_MINOR_SAVES {
                let Some(spell) = classes::spells_for_spec(me.spec).find(|sp| sp.id == spell_id)
                else {
                    continue;
                };
                let times: Vec<u32> = prior_events
                    .iter()
                    .filter(|e| e.cast() && e.src == s.me && spell.matches_cast(e.id))
                    .map(|e| e.at)
                    .collect();
                if !classes::spell_eligible(spell, me, same_build, times.len()) {
                    continue;
                }
                let (cd_ms, charges) = classes::resolve_cooldown(spell, me, same_build);
                let mut blocked = cooldown_busy_windows(&times, cd_ms, charges);
                for &(aid, a_start, a_end) in &owner_auras {
                    if classes::is_untargetable(aid) || aid == aura_id {
                        blocked.push((a_start, a_end));
                    }
                }
                for iv in &ledger.control_intervals {
                    if iv.target == s.me
                        && !matches!(iv.category, DrCategory::Root | DrCategory::Disarm)
                        && iv.start_ms < ep_end
                        && iv.end_ms > ep_start
                    {
                        blocked.push((iv.start_ms, iv.end_ms));
                    }
                }
                let (free_ready_ms, free_start_ms) =
                    longest_unblocked_stretch(ep_start, ep_end, &blocked);
                if free_ready_ms >= REDLINE_MIN_MS && best_minor.is_none_or(|b| free_ready_ms > b.3)
                {
                    best_minor =
                        Some((spell.id, spell.name, "Medium", free_ready_ms, free_start_ms));
                }
            }
            best_minor
        });

        let Some((save_id, save_name, save_conf, free_ready_ms, free_start_ms)) = ready_candidate
        else {
            continue;
        };

        out.push(Slip {
            rule: "sav.redline".into(),
            at_ms: free_start_ms,
            impact: MistakeImpact::Opportunity,
            confidence: save_conf.into(),
            spell_id: save_id,
            spell_name: save_name.into(),
            target: None,
            fact: format!(
                "You stayed under 35% health for {:.1} s while free with {save_name} ready.",
                f64::from(free_ready_ms) / 1000.0,
            ),
            tip: format!(
                "{save_name} was estimated ready while you stayed under 35% health -> trade {save_name} earlier before dropping into lethal range.",
            ),
        });
        // Guard: at most one low-health slip per round.
        break;
    }
}

/// `sav.avoid_cc` (`defensive-001`, synthetic-only, `Opportunity` / `"Low"`):
/// Healer-owner only. Fires when full-duration (`dr_step == 0`, `>= 3.0 s`, unbroken, untrinketed)
/// enemy hard-cast CC lands while healer was free throughout the cast window, at least one living
/// ally has fresh (`<= 2.0 s`) health strictly `< 75%` HP (zero `"or enemy burst"` clause), and a
/// ready self-cast counterplay matches the 4-row table (`Phase Shift`, `Grounding Totem`,
/// `Holy Ward`, `Nullifying Shroud`). Zero LOS/pillar/facing blame.
fn detect_avoid_cc(
    s: &Segment,
    ledger: &Ledger,
    me: &parse::Player,
    owner_team: u32,
    out: &mut Vec<Slip>,
) {
    if !classes::is_healer_spec(me.spec) {
        return;
    }
    let same_build = is_verified_build(&s.r.replay.build);
    let mut seen: BTreeSet<(u32, u32)> = BTreeSet::new();

    for iv in &ledger.control_intervals {
        if iv.target != s.me
            || in_tail(iv.start_ms, s.r.duration_ms)
            || iv.dr_step_applied != 0
            || iv.broken_at.is_some()
            || matches!(iv.category, DrCategory::Root | DrCategory::Disarm)
            || iv.end_ms.saturating_sub(iv.start_ms) < 3_000
        {
            continue;
        }
        // Skip if healer trinketed this CC.
        let trinketed = s.events.iter().any(|e| {
            e.cast()
                && e.src == s.me
                && e.id == 336126
                && e.at >= iv.start_ms
                && e.at <= iv.end_ms.saturating_add(100)
        });
        if trinketed {
            continue;
        }
        // Match an actual enemy SPELL_CAST_START before landing.
        let Some(cast_start_ms) = ledger
            .cast_starts
            .iter()
            .rev()
            .find(|&&(src, sid, at)| {
                (src == iv.caster || src == iv.raw_src)
                    && sid == iv.spell_id
                    && at < iv.start_ms
                    && iv.start_ms.saturating_sub(at) <= 4_500
            })
            .map(|&(_, _, at)| at)
        else {
            continue;
        };
        if cast_start_ms >= iv.start_ms {
            continue;
        }
        let cast_window_ms = iv.start_ms - cast_start_ms;
        // Healer must be free throughout [cast_start_ms, iv.start_ms - 1].
        if !ledger.is_free_for_range(s.me, cast_start_ms, iv.start_ms.saturating_sub(1)) {
            continue;
        }
        // Require fresh (<= 2 s) ally HP strictly < 75% (zero "or enemy burst" clause).
        let low_ally = s
            .players
            .iter()
            .filter(|&(&uid, p)| {
                uid != s.me && p.team == owner_team && ledger.alive_at(uid, iv.start_ms)
            })
            .filter_map(|(&uid, _)| {
                let (_, cur, max) = ledger.health_at(uid, iv.start_ms, HEALTH_FRESH_MS)?;
                if max == 0 || u64::from(cur) * 100 >= u64::from(max) * 75 {
                    return None;
                }
                let pct = ((u64::from(cur) * 100) / u64::from(max)) as u32;
                Some((pct, uid))
            })
            .min_by_key(|&(pct, uid)| (pct, uid));
        let Some((_, ally_uid)) = low_ally else {
            continue;
        };

        let is_magic_cc = s
            .events
            .iter()
            .find(|e| {
                e.id == iv.spell_id
                    && (e.at == cast_start_ms || e.at == iv.start_ms)
                    && e.school != 0
            })
            .map_or_else(
                || dr_meta(iv.spell_id).is_some_and(|m| m.dispel == DispelType::Magic),
                |e| ledger::school_matches(ledger::SCHOOL_MAGIC, e.school),
            );

        let prior_events_len = s.events.partition_point(|e| e.at <= iv.start_ms);
        let prior_events = &s.events[..prior_events_len];
        let owner_auras = unit_aura_intervals(prior_events, s.me, iv.start_ms);
        let has_aura_at = |aura_id: u32, at: u32| {
            owner_auras
                .iter()
                .any(|&(aid, a_start, a_end)| aid == aura_id && a_start <= at && at <= a_end)
        };

        // Evaluate the exact 4-row healer self-cast counterplay table:
        // 1. Phase Shift (Fade): PvP 408557 + cast 586, CD 30 s, cast >= 1.0 s (any school)
        // 2. Grounding Totem: spell 204336, CD 30 s, cast >= 1.0 s (Magic only)
        // 3. Holy Ward: PvP 213610, CD 45 s, cast >= 1.0 s (any school), aura 213610 not active
        // 4. Nullifying Shroud: PvP 378464, CD 90 s, cast >= 1.5 s (any school), aura 378464 not
        //    active and ready >= 2.0 s prior.
        let mut ready_counter: Option<(u32, &'static str)> = None;

        // Row 1: Phase Shift (Fade)
        if me.pvp.contains(&408557) && cast_window_ms >= 1_000 {
            let times: Vec<u32> = prior_events
                .iter()
                .filter(|e| e.cast() && e.src == s.me && e.id == 586)
                .map(|e| e.at)
                .collect();
            let (cd_ms, charges) = classes::find_spell_by_cast(586).map_or((30_000, 1), |sp| {
                classes::resolve_cooldown(sp, me, same_build)
            });
            let busy = cooldown_busy_windows(&times, cd_ms, charges);
            let is_busy = busy
                .iter()
                .any(|&(b_start, b_end)| b_start <= iv.start_ms && iv.start_ms < b_end);
            if !is_busy {
                ready_counter = Some((586, "Phase Shift"));
            }
        }

        // Row 2: Grounding Totem (Magic CC only)
        if ready_counter.is_none() && is_magic_cc && cast_window_ms >= 1_000 {
            let times: Vec<u32> = prior_events
                .iter()
                .filter(|e| e.cast() && e.src == s.me && e.id == 204336)
                .map(|e| e.at)
                .collect();
            let eligible = me.pvp.contains(&204336) || !times.is_empty();
            if eligible {
                let (cd_ms, charges) = classes::find_spell_by_cast(204336)
                    .map_or((30_000, 1), |sp| {
                        classes::resolve_cooldown(sp, me, same_build)
                    });
                let busy = cooldown_busy_windows(&times, cd_ms, charges);
                let is_busy = busy
                    .iter()
                    .any(|&(b_start, b_end)| b_start <= iv.start_ms && iv.start_ms < b_end);
                if !is_busy {
                    ready_counter = Some((204336, "Grounding Totem"));
                }
            }
        }

        // Row 3: Holy Ward
        if ready_counter.is_none()
            && me.pvp.contains(&213610)
            && cast_window_ms >= 1_000
            && !has_aura_at(213610, iv.start_ms)
        {
            let times: Vec<u32> = prior_events
                .iter()
                .filter(|e| e.cast() && e.src == s.me && e.id == 213610)
                .map(|e| e.at)
                .collect();
            let busy = cooldown_busy_windows(&times, 45_000, 1);
            let is_busy = busy
                .iter()
                .any(|&(b_start, b_end)| b_start <= iv.start_ms && iv.start_ms < b_end);
            if !is_busy {
                ready_counter = Some((213610, "Holy Ward"));
            }
        }

        // Row 4: Nullifying Shroud (min cast >= 1.5 s, ready >= 2.0 s prior, aura not active)
        if ready_counter.is_none()
            && me.pvp.contains(&378464)
            && cast_window_ms >= 1_500
            && iv.start_ms >= 2_000
            && !has_aura_at(378464, iv.start_ms)
        {
            let times: Vec<u32> = prior_events
                .iter()
                .filter(|e| e.cast() && e.src == s.me && e.id == 378464)
                .map(|e| e.at)
                .collect();
            let busy = cooldown_busy_windows(&times, 90_000, 1);
            let ready_from = iv.start_ms.saturating_sub(2_000);
            let is_busy = busy
                .iter()
                .any(|&(b_start, b_end)| b_start <= iv.start_ms && b_end > ready_from);
            if !is_busy {
                ready_counter = Some((378464, "Nullifying Shroud"));
            }
        }

        let Some((counter_id, counter_name)) = ready_counter else {
            continue;
        };
        if !seen.insert((iv.start_ms / 250, iv.spell_id)) {
            continue;
        }
        let ally_label = death::who(s, ally_uid).spec.label();
        out.push(Slip {
            rule: "sav.avoid_cc".into(),
            at_ms: iv.start_ms,
            impact: MistakeImpact::Opportunity,
            confidence: "Low".into(),
            spell_id: counter_id,
            spell_name: counter_name.into(),
            target: None,
            fact: format!(
                "{} finished on you while {ally_label} was below 75% HP with {counter_name} ready.",
                iv.spell_name
            ),
            tip: format!(
                "{} finished on you while {ally_label} was below 75% HP -> press {counter_name} late in the cast window before {} lands.",
                iv.spell_name, iv.spell_name
            ),
        });
    }
}

/// R14 (`ctl.empty`): targeted single-target control cast by the owner produced no matching aura
/// and no miss event within its travel window (excluding AoE/ground controls, Grounding Totem,
/// target death, and active immunities).
fn detect_empty_control(s: &Segment, ledger: &Ledger, owner_team: u32, out: &mut Vec<Slip>) {
    let enemy_team = 1 - owner_team;
    let mut seen: BTreeSet<(u32, u32, UnitId)> = BTreeSet::new();
    for e in &s.events {
        if !e.cast() || resolve_owner(s, e.src) != s.me || !is_enemy_player(s, e.dst, owner_team) {
            continue;
        }
        let Some(&(_, aura_ids, window_ms)) =
            TARGETED_CONTROLS.iter().find(|(id, _, _)| *id == e.id)
        else {
            continue;
        };
        let end_win = e.at.saturating_add(window_ms);
        if end_win >= s.r.duration_ms {
            continue;
        }
        // Suppress if target died during the travel window.
        if ledger
            .player_deaths
            .get(&e.dst)
            .is_some_and(|&d| d >= e.at && d <= end_win)
        {
            continue;
        }
        // Suppress if enemy Grounding Totem was active or target had a control immunity / reflect.
        let is_silence = dr_meta(e.id).is_some_and(|m| m.dr == DrCategory::Silence);
        if ledger.has_grounding(enemy_team, e.at)
            || ledger.has_grounding(enemy_team, end_win)
            || ledger.has_control_immunity(e.dst, e.at, e.school)
            || ledger.has_control_immunity(e.dst, end_win, e.school)
            || (is_silence
                && (ledger.has_silence_immunity(e.dst, e.at)
                    || ledger.has_silence_immunity(e.dst, end_win)))
            || ledger.active_or_recent_reflect(e.dst, e.at).is_some()
        {
            continue;
        }
        let start_win = e.at.saturating_sub(250);
        // Suppress if the same spell failed just prior to success `[e.at - 250, e.at]` (ending at
        // SPELL_CAST_SUCCESS so post-success button mashing never hides a real finding) or if the
        // target cast a drop-target / phase-avoid ability inside `[e.at - 250, end_win]`.
        if ledger.has_failed_cast_matching(|id| id == e.id, start_win, e.at)
            || ledger.has_avoid_cast(e.dst, start_win, end_win)
        {
            continue;
        }
        let landed_or_missed = s.events.iter().any(|ev| {
            let matching_id = ev.id == e.id || aura_ids.contains(&ev.id);
            if !matching_id || resolve_owner(s, ev.src) != s.me {
                return false;
            }
            if ev.at >= start_win
                && ev.at <= end_win
                && matches!(
                    ev.kind,
                    EventKind::SpellAuraApplied
                        | EventKind::SpellAuraRefresh
                        | EventKind::SpellMissed
                        | EventKind::RangeMissed
                )
            {
                return true;
            }
            // If the aura later removed from this target, it definitely landed even if APPLIED was reordered/omitted.
            ev.kind == EventKind::SpellAuraRemoved
                && ev.dst == e.dst
                && ev.at >= e.at
                && ev.at <= e.at.saturating_add(7_000)
        });
        if landed_or_missed {
            continue;
        }
        if !seen.insert((e.at / 250, e.id, e.dst)) {
            continue;
        }
        let target = death::who(s, e.dst);
        let target_label = target.spec.label();
        out.push(Slip {
            rule: "ctl.empty".into(),
            at_ms: e.at,
            impact: MistakeImpact::Opportunity,
            confidence: "Low".into(),
            spell_id: e.id,
            spell_name: e.name.clone(),
            target: Some(target),
            fact: format!(
                "{} on {target_label} logged no control aura or miss event.",
                e.name
            ),
            tip: format!(
                "{} logged no aura or miss on {target_label} (low confidence) -> check for vanish, phase, blink, or line of sight before casting.",
                e.name
            ),
        });
    }
}

/// R15 (`clr.haven`): Retribution Paladin Blessing of Sanctuary (210256) missed or late on a
/// stunned teammate. Restricted strictly to `DrCategory::Stun` until Q3 live capture closes.
fn detect_sanctuary(
    s: &Segment,
    ledger: &Ledger,
    me: &parse::Player,
    owner_team: u32,
    out: &mut Vec<Slip>,
) {
    if me.spec != 70 || !me.pvp.contains(&210256) {
        return;
    }
    let sanc_casts: Vec<(u32, UnitId)> = s
        .events
        .iter()
        .filter(|e| e.cast() && e.src == s.me && e.id == 210256)
        .map(|e| (e.at, e.dst))
        .collect();
    let cast_times: Vec<u32> = sanc_casts.iter().map(|&(t, _)| t).collect();
    let busy = cooldown_busy_windows(&cast_times, 60_000, 1);
    let mut seen: BTreeSet<(u32, u32, UnitId)> = BTreeSet::new();

    for iv in &ledger.control_intervals {
        if iv.target == s.me
            || s.players
                .get(&iv.target)
                .is_none_or(|p| p.team != owner_team)
            || in_tail(iv.start_ms, s.r.duration_ms)
        {
            continue;
        }
        // Strict Q3 guard: stuns ONLY until silence/fear/horror removal is verified in live logs.
        if iv.category != DrCategory::Stun {
            continue;
        }
        if dr_meta(iv.spell_id).is_none_or(|m| !m.seen_1217) {
            continue;
        }
        if ledger.has_los_failure(iv.start_ms, iv.end_ms)
            || ledger.has_failed_cast_matching(|id| id == 210256, iv.start_ms, iv.end_ms)
        {
            continue;
        }
        let mid = iv.start_ms + (iv.end_ms.saturating_sub(iv.start_ms)) / 2;
        if ledger
            .distance_at(s.me, iv.target, mid, POSITION_FRESH_MS)
            .or_else(|| ledger.distance_at(s.me, iv.target, iv.start_ms, POSITION_FRESH_MS))
            .is_some_and(|d| d > RANGE_40_YD)
        {
            continue;
        }

        let target = death::who(s, iv.target);
        let target_label = target.spec.label();
        let target_is_healer = classes::is_healer_spec(target.spec.id);
        let any_ally_under_60 = s.players.iter().any(|(&uid, p)| {
            p.team == owner_team
                && ledger
                    .health_at(uid, iv.start_ms, HEALTH_FRESH_MS)
                    .is_some_and(|(_, cur, max)| u64::from(cur) * 100 < u64::from(max) * 60)
        });
        let impact = if target_is_healer && any_ally_under_60 {
            MistakeImpact::Critical
        } else {
            MistakeImpact::High
        };

        let used_on_target = sanc_casts.iter().find(|&&(t, dst)| {
            dst == iv.target && t >= iv.start_ms && t <= iv.end_ms.saturating_add(200)
        });

        if let Some(&(cast_ms, _)) = used_on_target {
            let prior_times: Vec<u32> = cast_times
                .iter()
                .copied()
                .filter(|&t| t.saturating_add(150) < cast_ms)
                .collect();
            let prior_busy = cooldown_busy_windows(&prior_times, 60_000, 1);
            let (actionable, _) = ledger.actionable_ms_in(s.me, iv.start_ms, cast_ms, &prior_busy);
            if actionable < 2_000 {
                continue;
            }
            if !seen.insert((iv.start_ms / 250, iv.spell_id, iv.target)) {
                continue;
            }
            out.push(Slip {
                rule: "clr.haven_slow".into(),
                at_ms: cast_ms,
                impact,
                confidence: "Medium".into(),
                spell_id: 210256,
                spell_name: "Blessing of Sanctuary".into(),
                target: Some(target),
                fact: format!(
                    "Blessing of Sanctuary cleared {} on {target_label} after {:.1} s while you were free.",
                    iv.spell_name,
                    f64::from(actionable) / 1000.0
                ),
                tip: format!(
                    "Blessing of Sanctuary cleared {} on {target_label} late -> press it earlier on teammate stuns in range.",
                    iv.spell_name
                ),
            });
        } else {
            let dur_ms = iv.end_ms.saturating_sub(iv.start_ms);
            if dur_ms < 2_000 {
                continue;
            }
            let (actionable_ms, max_contig) =
                ledger.actionable_ms_in(s.me, iv.start_ms, iv.end_ms, &busy);
            if max_contig < 1_500 {
                continue;
            }
            if !seen.insert((iv.start_ms / 250, iv.spell_id, iv.target)) {
                continue;
            }
            out.push(Slip {
                rule: "clr.haven".into(),
                at_ms: iv.start_ms,
                impact,
                confidence: "Medium".into(),
                spell_id: 210256,
                spell_name: "Blessing of Sanctuary".into(),
                target: Some(target),
                fact: format!(
                    "{target_label} sat in {} for {:.1} s while you were free with Blessing of Sanctuary ready.",
                    iv.spell_name,
                    f64::from(actionable_ms) / 1000.0
                ),
                tip: format!(
                    "Blessing of Sanctuary was estimated ready while {target_label} sat in {} -> press it immediately on teammate stuns in range.",
                    iv.spell_name
                ),
            });
        }
    }
}

/// R19 (`sav.double`): two major defensive saves (>= 90 s CD) overlapped on one friendly target
/// for >= 3 s while the target was above 40% health and no enemy major burst was active.
/// In Shuffle, only flags when the same player (owner) cast both saves.
fn detect_double_saves(s: &Segment, ledger: &Ledger, owner_team: u32, out: &mut Vec<Slip>) {
    let enemy_team = 1 - owner_team;
    let shuffle = s.r.bracket.is_shuffle();
    let major: Vec<&ledger::SaveAuraWindow> = ledger
        .save_auras
        .iter()
        .filter(|w| {
            w.cd_ms >= DOUBLE_SAVE_MIN_CD_MS
                && s.players
                    .get(&w.target)
                    .is_some_and(|p| p.team == owner_team)
        })
        .collect();

    let mut seen: BTreeSet<(u32, u32, UnitId)> = BTreeSet::new();
    for (i, first) in major.iter().enumerate() {
        for second in major.iter().skip(i + 1) {
            if second.target != first.target || second.save_id == first.save_id {
                continue;
            }
            if in_tail(second.start_ms, s.r.duration_ms) {
                continue;
            }
            // Same-cast / simultaneous reaction guard (> 250 ms).
            if second.start_ms.saturating_sub(first.start_ms) <= 250 {
                continue;
            }
            if first.end_ms.saturating_sub(second.start_ms) < DOUBLE_SAVE_MIN_OVERLAP_MS {
                continue;
            }
            let overlap_ms = first
                .end_ms
                .min(second.end_ms)
                .saturating_sub(second.start_ms);
            if overlap_ms < DOUBLE_SAVE_MIN_OVERLAP_MS {
                continue;
            }
            // Shuffle: same caster (owner) only; 3v3/2v2: owner cast the overlapping second save.
            if shuffle {
                if first.caster != s.me || second.caster != s.me {
                    continue;
                }
            } else if second.caster != s.me {
                continue;
            }
            // Skip disjoint damage schools (e.g. Cloak Magic + Evasion Melee).
            if disjoint_schools(first.kind, second.kind) {
                continue;
            }
            // Skip if enemy major burst is active.
            if ledger.team_burst_active(enemy_team, second.start_ms, 60_000) {
                continue;
            }
            // Fail-closed health guard: require fresh sample >= 40% HP at second save start.
            let healthy = ledger
                .health_at(second.target, second.start_ms, HEALTH_FRESH_MS)
                .is_some_and(|(_, cur, max)| u64::from(cur) * 100 >= u64::from(max) * 40);
            if !healthy {
                continue;
            }
            // Skip if the second save is a D1 immunity clearing control right as it landed.
            if second.rule == DeathRule::D1 {
                let cleared_cc = ledger.control_intervals.iter().any(|c| {
                    c.target == second.target
                        && !matches!(c.category, DrCategory::Root | DrCategory::Disarm)
                        && c.end_ms <= second.start_ms.saturating_add(50)
                        && second.start_ms.saturating_sub(c.end_ms) <= 100
                });
                if cleared_cc {
                    continue;
                }
            }
            if !seen.insert((second.start_ms / 250, second.save_id, second.target)) {
                continue;
            }
            let target = death::who(s, second.target);
            let target_label = if second.target == s.me {
                "you".to_string()
            } else {
                target.spec.label()
            };
            let impact = if s.r.bracket == Bracket::Arena3v3 {
                MistakeImpact::High
            } else {
                MistakeImpact::Opportunity
            };
            out.push(Slip {
                rule: "sav.double".into(),
                at_ms: second.start_ms,
                impact,
                confidence: "Medium".into(),
                spell_id: second.save_id,
                spell_name: second.name.clone(),
                target: (second.target != s.me).then_some(target),
                fact: format!(
                    "{} overlapped {} on {target_label} for {:.1} s above 40% health.",
                    second.name,
                    first.name,
                    f64::from(overlap_ms) / 1000.0
                ),
                tip: format!(
                    "{} was already covering {target_label} above 40% health -> stagger {} and {} instead of overlapping both major saves.",
                    first.name, first.name, second.name
                ),
            });
        }
    }
}

/// R20 (`cd.shelf`, Director D2): worst priority Offense and Control cooldowns that sat
/// continuously ready for >= 60 s net of owner control (round >= 75 s active, complete).
/// Control pins to `net_ms >= 60_000 ms` from usable availability (no `net_ms < cd_ms` barrier),
/// evaluates independently of Offense (up to 1 Control + 1 Offense per round), and surfaces
/// zero-use Control spells only when not already emitted as `cd.unused`. Healer owners suppress
/// holds when an ally dropped below 50% HP during the idle gap.
fn detect_shelved_cd(
    s: &Segment,
    ledger: &Ledger,
    me: &parse::Player,
    start_ms: u32,
    end_ms: u32,
    out: &mut Vec<Slip>,
) {
    if !s.r.complete || s.r.active_ms < SHELF_MIN_ACTIVE_MS {
        return;
    }
    let owner_team = me.team;
    let owner_is_healer = classes::is_healer_spec(me.spec);

    // Mirror `analyze::findings_untruncated`'s exact `cd.unused` selection so a zero-use Control
    // spell never duplicates `cd.unused`.
    let unused_spell_id: Option<u32> = if s.r.active_ms >= 60_000 {
        s.r.cooldowns
            .iter()
            .filter(|c| c.uses == 0 && c.cd_ms > 0 && c.longest_unused_ms >= c.cd_ms)
            .filter_map(|c| {
                classes::all_spells()
                    .iter()
                    .find(|d| d.id == c.id && d.priority > 0 && !d.situational)
                    .map(|d| (d.priority, c.cd_ms, c.id))
            })
            .min_by_key(|&(priority, cd_ms, _)| (priority, cd_ms))
            .map(|(_, _, id)| id)
    } else {
        None
    };

    type ShelfCand = (u32, u32, u32, &'static classes::SpellDef, u32, usize, u32);
    let mut best_control: Option<ShelfCand> = None;
    let mut best_offense: Option<ShelfCand> = None;

    for spell in classes::spells_for_spec(me.spec) {
        if !matches!(
            spell.category,
            SpellCategory::Control | SpellCategory::Offense
        ) || spell.situational
            || spell.conditional
            || spell.priority == 0
            || spell.cd_ms == 0
            || spell.id == 210256
        {
            continue;
        }
        let raw_times: Vec<u32> = s
            .events
            .iter()
            .filter(|e| {
                e.cast()
                    && e.at <= end_ms
                    && (e.src == s.me
                        || (spell.include_pet_casts && resolve_owner(s, e.src) == s.me))
                    && spell.matches_cast(e.id)
            })
            .map(|e| e.at)
            .collect();
        let dedup_needed =
            spell.dedup_cross_target || spell.include_pet_casts || !spell.cast_aliases.is_empty();
        let mut times: Vec<u32> = Vec::with_capacity(raw_times.len());
        for t in raw_times {
            if dedup_needed
                && times
                    .last()
                    .is_some_and(|&prev| t.saturating_sub(prev) <= 250)
            {
                continue;
            }
            times.push(t);
        }
        if !classes::spell_eligible(spell, me, true, times.len()) {
            continue;
        }
        let is_control = spell.category == SpellCategory::Control;
        if times.is_empty() && (!is_control || unused_spell_id == Some(spell.id)) {
            continue;
        }
        let (cd_ms, charges) = classes::resolve_cooldown(spell, me, true);
        if cd_ms == 0 {
            continue;
        }
        let Some((net_ms, at_ms)) =
            longest_ready_gap(&times, start_ms, end_ms, cd_ms, charges, ledger, s.me)
        else {
            continue;
        };
        if net_ms < SHELF_MIN_IDLE_MS || (!is_control && net_ms < cd_ms) {
            continue;
        }
        if owner_is_healer {
            let gap_start = at_ms.saturating_sub(net_ms);
            let ally_under_50 = s.players.iter().any(|(&uid, p)| {
                uid != s.me
                    && p.team == owner_team
                    && ledger.alive_at(uid, gap_start)
                    && ledger
                        .min_health_pct_in(uid, gap_start, at_ms)
                        .is_some_and(|pct| pct < 50)
            });
            if ally_under_50 {
                continue;
            }
        }
        let first_use = times.first().copied().unwrap_or(u32::MAX);
        let cand = (
            net_ms,
            u32::MAX - spell.priority,
            cd_ms,
            spell,
            at_ms,
            times.len(),
            first_use,
        );
        let slot = if is_control {
            &mut best_control
        } else {
            &mut best_offense
        };
        if slot
            .as_ref()
            .is_none_or(|b| (cand.0, cand.1, cand.2) > (b.0, b.1, b.2))
        {
            *slot = Some(cand);
        }
    }

    for best in [best_control, best_offense].into_iter().flatten() {
        let (net_ms, _, _, spell, at_ms, uses, first_use) = best;
        let secs = (net_ms + 500) / 1000;
        let gap_phrase = if uses == 0 {
            "without being cast"
        } else if uses == 1 {
            if at_ms == first_use {
                "before first use"
            } else {
                "after first use"
            }
        } else if at_ms == first_use {
            "before first use"
        } else {
            "between uses"
        };
        let press_phrase = if uses == 0 || at_ms == first_use {
            "press it"
        } else {
            "press it again"
        };
        out.push(Slip {
            rule: "cd.shelf".into(),
            at_ms,
            impact: MistakeImpact::Opportunity,
            confidence: "Medium".into(),
            spell_id: spell.id,
            spell_name: spell.name.into(),
            target: None,
            fact: format!(
                "{} sat ready for {secs} s {gap_phrase} (excluding time controlled).",
                spell.name
            ),
            tip: format!(
                "{} was estimated ready for {secs} s (dynamic CDR not modeled) -> look for an earlier setup window to {press_phrase}.",
                spell.name
            ),
        });
    }
}

/// R21 (`brst.solo`): 3v3-only Low-confidence context slip when owner launches a >= 60 s major
/// offensive into a free, in-range enemy healer with no teammate burst, no forced trinket/save,
/// and no enemy dropping below 50% health (with fresh health samples).
fn detect_solo_burst(s: &Segment, ledger: &Ledger, owner_team: u32, out: &mut Vec<Slip>) {
    if s.r.bracket != Bracket::Arena3v3 {
        return;
    }
    let enemy_team = 1 - owner_team;
    let enemy_healers: Vec<UnitId> = s
        .players
        .iter()
        .filter(|(_, p)| p.team == enemy_team && classes::is_healer_spec(p.spec))
        .map(|(&g, _)| g)
        .collect();
    if enemy_healers.is_empty() {
        return;
    }
    let mut last_emitted: Option<u32> = None;
    for e in &s.events {
        if !e.cast() || e.src != s.me || e.at.saturating_add(5_000) >= s.r.duration_ms {
            continue;
        }
        let Some(spell) = classes::find_spell_by_cast(e.id) else {
            continue;
        };
        if spell.category != SpellCategory::Offense
            || spell.cd_ms < 60_000
            || spell.situational
            || spell.id == 345228
        {
            continue;
        }
        if last_emitted.is_some_and(|prev| e.at.saturating_sub(prev) < 10_000) {
            continue;
        }
        let win_end = e.at.saturating_add(5_000);
        // Require at least one living enemy healer free for the whole 5 s window and not > 40 yd out of position.
        let free_healer = enemy_healers.iter().any(|&h| {
            if !ledger.is_free_for_range(h, e.at, win_end) {
                return false;
            }
            let out_of_pos = s.players.iter().any(|(&other, p)| {
                p.team == enemy_team
                    && other != h
                    && ledger
                        .distance_at(h, other, e.at, POSITION_FRESH_MS)
                        .is_some_and(|d| d > RANGE_40_YD)
            });
            !out_of_pos
        });
        if !free_healer {
            continue;
        }
        // Suppress if any teammate started a major offensive within ±5 s.
        let partner_burst = ledger.offense_windows.iter().any(|w| {
            w.team == owner_team
                && w.caster != s.me
                && w.cd_ms >= 45_000
                && w.start_ms >= e.at.saturating_sub(5_000)
                && w.start_ms <= win_end
        });
        if partner_burst {
            continue;
        }
        // Suppress if the burst forced an enemy Medallion or major defensive (>= 60 s CD).
        let forced_cd = s.events.iter().any(|ev| {
            ev.cast()
                && ev.at >= e.at
                && ev.at <= win_end
                && is_enemy_player(s, resolve_owner(s, ev.src), owner_team)
                && (ev.id == 336126
                    || classes::all_death_saves()
                        .iter()
                        .any(|sv| sv.cd_ms >= 60_000 && sv.matches_cast(ev.id)))
        });
        if forced_cd {
            continue;
        }
        // Fail-closed: require fresh enemy health samples in [e.at, win_end] and none below 50%.
        let mut saw_sample = false;
        let mut enemy_low = false;
        for (&uid, p) in &s.players {
            if p.team != enemy_team {
                continue;
            }
            if let Some(min_pct) = ledger.min_health_pct_in(uid, e.at, win_end) {
                saw_sample = true;
                if min_pct < 50 {
                    enemy_low = true;
                }
            }
        }
        if !saw_sample || enemy_low {
            continue;
        }
        last_emitted = Some(e.at);
        out.push(Slip {
            rule: "brst.solo".into(),
            at_ms: e.at,
            impact: MistakeImpact::Opportunity,
            confidence: "Low".into(),
            spell_id: spell.id,
            spell_name: spell.name.into(),
            target: None,
            fact: format!(
                "{} ran into a free enemy healer with no partner offensive or forced defensive.",
                spell.name
            ),
            tip: format!(
                "Enemy healer was free with no partner cooldowns -> pair {} with teammate burst or crowd control on the healer.",
                spell.name
            ),
        });
    }
}

#[cfg(test)]
mod tests {
    use crate::classes::test_helpers::*;
    use crate::{MistakeCategory, MistakeImpact, Side, actionable_mistakes, parse};

    fn missed(
        t_ms: u32,
        src: u32,
        dst: u32,
        id: u32,
        name: &str,
        school: u32,
        miss: &str,
    ) -> String {
        at_ms(
            t_ms,
            &format!(
                "SPELL_MISSED,Player-{src},nil,0,0,Player-{dst},nil,0,0,{id},\"{name}\",{school},{miss}"
            ),
        )
    }

    fn broken_spell(
        t_ms: u32,
        breaker: u32,
        victim: u32,
        cc_id: u32,
        cc_name: &str,
        break_id: u32,
        break_name: &str,
    ) -> String {
        at_ms(
            t_ms,
            &format!(
                "SPELL_AURA_BROKEN_SPELL,Player-{breaker},nil,0,0,Player-{victim},nil,0,0,{cc_id},\"{cc_name}\",64,{break_id},\"{break_name}\",1,DEBUFF"
            ),
        )
    }

    #[test]
    fn ctl_walled_fires_on_third_stun_and_respects_immunities_aoe_and_reset() {
        let base = arena([(261, "", ""), (257, "", ""), (64, "", ""), (71, "", "")]);
        // Two stuns landed (Kidney + Cheap Shot), then 3rd single-target stun IMMUNE -> fires.
        let third_stun = base.clone()
            + &at_ms(
                2000,
                "SPELL_AURA_APPLIED,Player-0,nil,0,0,Player-1,nil,0,0,408,\"Kidney Shot\",1,DEBUFF",
            )
            + &at_ms(
                7000,
                "SPELL_AURA_REMOVED,Player-0,nil,0,0,Player-1,nil,0,0,408,\"Kidney Shot\",1,DEBUFF",
            )
            + &at_ms(
                8000,
                "SPELL_AURA_APPLIED,Player-0,nil,0,0,Player-1,nil,0,0,1833,\"Cheap Shot\",1,DEBUFF",
            )
            + &at_ms(
                10000,
                "SPELL_AURA_REMOVED,Player-0,nil,0,0,Player-1,nil,0,0,1833,\"Cheap Shot\",1,DEBUFF",
            )
            + &missed(12000, 0, 1, 1833, "Cheap Shot", 1, "IMMUNE")
            + &end_match(20, 0);
        let r = run_round(&third_stun);
        assert_eq!(r.slips.len(), 1);
        assert_eq!(r.slips[0].rule, "ctl.walled");
        assert!(r.slips[0].fact.contains("Cheap Shot did nothing"));

        // Silent when target has Precognition (377362) or Phase Shift (408558).
        for imm_id in [377362u32, 408558] {
            let log = base.clone()
                + &at_ms(
                    2000,
                    "SPELL_AURA_APPLIED,Player-0,nil,0,0,Player-1,nil,0,0,408,\"Kidney Shot\",1,DEBUFF",
                )
                + &at_ms(
                    7000,
                    "SPELL_AURA_REMOVED,Player-0,nil,0,0,Player-1,nil,0,0,408,\"Kidney Shot\",1,DEBUFF",
                )
                + &at_ms(
                    8000,
                    "SPELL_AURA_APPLIED,Player-0,nil,0,0,Player-1,nil,0,0,1833,\"Cheap Shot\",1,DEBUFF",
                )
                + &at_ms(
                    10000,
                    "SPELL_AURA_REMOVED,Player-0,nil,0,0,Player-1,nil,0,0,1833,\"Cheap Shot\",1,DEBUFF",
                )
                + &at_ms(
                    11500,
                    &format!(
                        "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-1,nil,0,0,{imm_id},\"Imm\",1,BUFF"
                    ),
                )
                + &missed(12000, 0, 1, 1833, "Cheap Shot", 1, "IMMUNE")
                + &end_match(20, 0);
            assert!(
                run_round(&log)
                    .slips
                    .iter()
                    .all(|sl| sl.rule != "ctl.walled"),
                "immunity {imm_id} must suppress ctl.walled"
            );
        }

        // Silent on AoE stun (Leg Sweep 119381).
        let aoe = base.clone()
            + &at_ms(
                2000,
                "SPELL_AURA_APPLIED,Player-0,nil,0,0,Player-1,nil,0,0,408,\"Kidney Shot\",1,DEBUFF",
            )
            + &at_ms(
                7000,
                "SPELL_AURA_REMOVED,Player-0,nil,0,0,Player-1,nil,0,0,408,\"Kidney Shot\",1,DEBUFF",
            )
            + &at_ms(
                8000,
                "SPELL_AURA_APPLIED,Player-0,nil,0,0,Player-1,nil,0,0,1833,\"Cheap Shot\",1,DEBUFF",
            )
            + &at_ms(
                10000,
                "SPELL_AURA_REMOVED,Player-0,nil,0,0,Player-1,nil,0,0,1833,\"Cheap Shot\",1,DEBUFF",
            )
            + &missed(12000, 0, 1, 119381, "Leg Sweep", 1, "IMMUNE")
            + &end_match(20, 0);
        assert!(run_round(&aoe).slips.is_empty());

        // Silent when ledger is NOT immune (only 1 stun landed).
        let not_immune =
            base + &at_ms(
                2000,
                "SPELL_AURA_APPLIED,Player-0,nil,0,0,Player-1,nil,0,0,408,\"Kidney Shot\",1,DEBUFF",
            ) + &at_ms(
                7000,
                "SPELL_AURA_REMOVED,Player-0,nil,0,0,Player-1,nil,0,0,408,\"Kidney Shot\",1,DEBUFF",
            ) + &missed(8000, 0, 1, 1833, "Cheap Shot", 1, "IMMUNE")
                + &end_match(20, 0);
        assert!(run_round(&not_immune).slips.is_empty());
    }

    #[test]
    fn ctl_wakeup_fires_strictly_on_teammate_breakable_non_root_non_focus_direct_hit() {
        let base = arena([(261, "", ""), (257, "", ""), (64, "", ""), (71, "", "")]);
        // Teammate (Player-2) Polymorphs Player-1 at 4s (6s max -> ends 10s).
        // Owner (Player-0) casts Eviscerate at 6.8s and breaks it with 3.2s left -> fires.
        let valid = base.clone()
            + &at_ms(
                4000,
                "SPELL_AURA_APPLIED,Player-2,nil,0,0,Player-1,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &at_ms(
                6800,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-1,nil,0,0,196819,\"Eviscerate\",1",
            )
            + &broken_spell(6800, 0, 1, 118, "Polymorph", 196819, "Eviscerate")
            + &at_ms(
                6805,
                "SPELL_AURA_REMOVED,Player-2,nil,0,0,Player-1,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &end_match(20, 0);
        let r = run_round(&valid);
        assert_eq!(r.slips.len(), 1);
        assert_eq!(r.slips[0].rule, "ctl.wakeup");
        assert!(r.slips[0].fact.contains("Eviscerate ended Polymorph"));
        assert!(r.slips[0].fact.contains("3.2 s left"));

        // RV=10: owner breaking their own breakable control fires ctl.wakeup (cc-001).
        let own_cc = base.clone()
            + &at_ms(
                4000,
                "SPELL_AURA_APPLIED,Player-0,nil,0,0,Player-1,nil,0,0,2094,\"Blind\",1,DEBUFF",
            )
            + &at_ms(
                5000,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-1,nil,0,0,196819,\"Eviscerate\",1",
            )
            + &broken_spell(5000, 0, 1, 2094, "Blind", 196819, "Eviscerate")
            + &at_ms(
                5005,
                "SPELL_AURA_REMOVED,Player-0,nil,0,0,Player-1,nil,0,0,2094,\"Blind\",1,DEBUFF",
            )
            + &end_match(20, 0);
        assert_eq!(
            run_round(&own_cc)
                .slips
                .iter()
                .filter(|sl| sl.rule == "ctl.wakeup")
                .count(),
            1
        );

        // Silent for earlier DoT tick (cast before CC landed + periodic damage).
        let dot = base.clone()
            + &at_ms(
                2000,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-1,nil,0,0,1943,\"Rupture\",1",
            )
            + &at_ms(
                4000,
                "SPELL_AURA_APPLIED,Player-2,nil,0,0,Player-1,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &at_ms(
                5000,
                "SPELL_PERIODIC_DAMAGE,Player-0,nil,0x511,0,Player-1,nil,0,0,1943,\"Rupture\",1,500,500,-1,1",
            )
            + &broken_spell(5000, 0, 1, 118, "Polymorph", 1943, "Rupture")
            + &at_ms(
                5005,
                "SPELL_AURA_REMOVED,Player-2,nil,0,0,Player-1,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &end_match(20, 0);
        assert!(run_round(&dot).slips.is_empty());

        // Silent for roots (Frost Nova 122).
        let root = base.clone()
            + &at_ms(
                4000,
                "SPELL_AURA_APPLIED,Player-2,nil,0,0,Player-1,nil,0,0,122,\"Frost Nova\",16,DEBUFF",
            )
            + &at_ms(
                5000,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-1,nil,0,0,196819,\"Eviscerate\",1",
            )
            + &broken_spell(5000, 0, 1, 122, "Frost Nova", 196819, "Eviscerate")
            + &at_ms(
                5005,
                "SPELL_AURA_REMOVED,Player-2,nil,0,0,Player-1,nil,0,0,122,\"Frost Nova\",16,DEBUFF",
            )
            + &end_match(20, 0);
        assert!(run_round(&root).slips.is_empty());

        // Silent for enemy breaker (Player-3 breaks Polymorph).
        let enemy_breaker = base.clone()
            + &at_ms(
                4000,
                "SPELL_AURA_APPLIED,Player-2,nil,0,0,Player-1,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &broken_spell(5000, 3, 1, 118, "Polymorph", 12294, "Mortal Strike")
            + &at_ms(
                5005,
                "SPELL_AURA_REMOVED,Player-2,nil,0,0,Player-1,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &end_match(20, 0);
        assert!(run_round(&enemy_breaker).slips.is_empty());

        // Silent when target was the team's focus damage target in the prior 3 s.
        let focus = base
            + &at_ms(
                3000,
                "SPELL_DAMAGE,Player-0,nil,0x511,0,Player-1,nil,0,0,196819,\"Eviscerate\",1,50000,50000,-1,1",
            )
            + &at_ms(
                4000,
                "SPELL_AURA_APPLIED,Player-2,nil,0,0,Player-1,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &at_ms(
                5000,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-1,nil,0,0,196819,\"Eviscerate\",1",
            )
            + &broken_spell(5000, 0, 1, 118, "Polymorph", 196819, "Eviscerate")
            + &at_ms(
                5005,
                "SPELL_AURA_REMOVED,Player-2,nil,0,0,Player-1,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &end_match(20, 0);
        assert!(run_round(&focus).slips.is_empty());
    }

    #[test]
    fn ctl_wakeup_respects_250ms_reaction_grace_window() {
        let base = arena([(261, "", ""), (257, "", ""), (64, "", ""), (71, "", "")]);
        // Break at +150 ms (inside 250 ms reaction grace) must be ignored.
        let in_flight = base.clone()
            + &at_ms(
                4000,
                "SPELL_AURA_APPLIED,Player-2,nil,0,0,Player-1,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &at_ms(
                4150,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-1,nil,0,0,196819,\"Eviscerate\",1",
            )
            + &broken_spell(4150, 0, 1, 118, "Polymorph", 196819, "Eviscerate")
            + &at_ms(
                4155,
                "SPELL_AURA_REMOVED,Player-2,nil,0,0,Player-1,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &end_match(20, 0);
        assert!(
            run_round(&in_flight).slips.is_empty(),
            "break at +0.15 s must be suppressed by 250 ms reaction grace"
        );

        // Break at +700 ms (well past 250 ms reaction grace) must be flagged as ctl.wakeup.
        let late_break = base
            + &at_ms(
                4000,
                "SPELL_AURA_APPLIED,Player-2,nil,0,0,Player-1,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &at_ms(
                4700,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-1,nil,0,0,196819,\"Eviscerate\",1",
            )
            + &broken_spell(4700, 0, 1, 118, "Polymorph", 196819, "Eviscerate")
            + &at_ms(
                4705,
                "SPELL_AURA_REMOVED,Player-2,nil,0,0,Player-1,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &end_match(20, 0);
        let r = run_round(&late_break);
        assert_eq!(r.slips.len(), 1);
        assert_eq!(r.slips[0].rule, "ctl.wakeup");
        assert!(r.slips[0].fact.contains("Eviscerate ended Polymorph"));
    }

    #[test]
    fn brst_sealed_fires_at_750ms_silent_at_749ms_and_checks_school() {
        // Owner: Assassination Rogue (259) casting Deathmark (360194, 120 s CD, physical school 1)
        // or Destruction Warlock (267) casting Soul Fire (6353, 45 s CD, fire school 4).
        let rogue = arena([(259, "", ""), (64, "", ""), (256, "", ""), (261, "", "")]);
        let fire_750 = rogue.clone()
            + &at_ms(
                5000,
                "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-1,nil,0,0,45438,\"Ice Block\",16,BUFF",
            )
            + &at_ms(
                5750,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-1,nil,0,0,360194,\"Deathmark\",1",
            )
            + &at_ms(
                10000,
                "SPELL_AURA_REMOVED,Player-1,nil,0,0,Player-1,nil,0,0,45438,\"Ice Block\",16,BUFF",
            )
            + &end_match(20, 0);
        let r = run_round(&fire_750);
        assert_eq!(r.slips.len(), 1);
        assert_eq!(r.slips[0].rule, "brst.sealed");
        assert!(r.slips[0].fact.contains("Ice Block"));

        // Silent at 749 ms.
        let silent_749 = rogue.clone()
            + &at_ms(
                5000,
                "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-1,nil,0,0,45438,\"Ice Block\",16,BUFF",
            )
            + &at_ms(
                5749,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-1,nil,0,0,360194,\"Deathmark\",1",
            )
            + &at_ms(
                10000,
                "SPELL_AURA_REMOVED,Player-1,nil,0,0,Player-1,nil,0,0,45438,\"Ice Block\",16,BUFF",
            )
            + &end_match(20, 0);
        assert!(run_round(&silent_749).slips.is_empty());

        // Physical offensive cooldown (school 1) into Cloak of Shadows (31224, magic-only) is silent.
        let phys_into_cloak = rogue
            + &at_ms(
                5000,
                "SPELL_AURA_APPLIED,Player-3,nil,0,0,Player-3,nil,0,0,31224,\"Cloak of Shadows\",32,BUFF",
            )
            + &at_ms(
                6000,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-3,nil,0,0,360194,\"Deathmark\",1",
            )
            + &at_ms(
                10000,
                "SPELL_AURA_REMOVED,Player-3,nil,0,0,Player-3,nil,0,0,31224,\"Cloak of Shadows\",32,BUFF",
            )
            + &end_match(20, 0);
        assert!(
            run_round(&phys_into_cloak)
                .slips
                .iter()
                .all(|sl| sl.rule != "brst.sealed")
        );
    }

    #[test]
    fn brst_bounce_fires_for_hardcast_and_ignores_automatic_effects() {
        let base = arena([(267, "", ""), (71, "", ""), (256, "", ""), (260, "", "")]);
        // Spell Reflection up for 900 ms (and removed 10 ms before REFLECT line, as in live logs).
        let reflected = base.clone()
            + &at_ms(
                5000,
                "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-1,nil,0,0,23920,\"Spell Reflection\",1,BUFF",
            )
            + &at_ms(
                5890,
                "SPELL_AURA_REMOVED,Player-1,nil,0,0,Player-1,nil,0,0,23920,\"Spell Reflection\",1,BUFF",
            )
            + &missed(5900, 0, 1, 116858, "Chaos Bolt", 4, "REFLECT")
            + &end_match(20, 0);
        let r = run_round(&reflected);
        assert_eq!(r.slips.len(), 1);
        assert_eq!(r.slips[0].rule, "brst.bounce");
        assert!(
            r.slips[0]
                .fact
                .contains("Spell Reflection was up 0.9 s before Chaos Bolt landed")
        );

        // Automatic effect (Pestilence 327093, Chilled 205708) stays silent.
        let auto_effect = base.clone()
            + &at_ms(
                5000,
                "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-1,nil,0,0,23920,\"Spell Reflection\",1,BUFF",
            )
            + &missed(6000, 0, 1, 327093, "Pestilence", 32, "REFLECT")
            + &missed(6100, 0, 1, 205708, "Chilled", 16, "REFLECT")
            + &at_ms(
                7000,
                "SPELL_AURA_REMOVED,Player-1,nil,0,0,Player-1,nil,0,0,23920,\"Spell Reflection\",1,BUFF",
            )
            + &end_match(20, 0);
        assert!(run_round(&auto_effect).slips.is_empty());

        // Reflect up < 500 ms stays silent.
        let too_fast = base
            + &at_ms(
                5000,
                "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-1,nil,0,0,23920,\"Spell Reflection\",1,BUFF",
            )
            + &missed(5499, 0, 1, 116858, "Chaos Bolt", 4, "REFLECT")
            + &end_match(20, 0);
        assert!(run_round(&too_fast).slips.is_empty());
    }

    #[test]
    fn more_than_three_slips_are_all_counted_while_cards_cap_at_three() {
        let mut log = arena([(261, "", ""), (257, "", ""), (64, "", ""), (71, "", "")])
            + &at_ms(
                2000,
                "SPELL_AURA_APPLIED,Player-0,nil,0,0,Player-1,nil,0,0,408,\"Kidney Shot\",1,DEBUFF",
            )
            + &at_ms(
                7000,
                "SPELL_AURA_REMOVED,Player-0,nil,0,0,Player-1,nil,0,0,408,\"Kidney Shot\",1,DEBUFF",
            )
            + &at_ms(
                8000,
                "SPELL_AURA_APPLIED,Player-0,nil,0,0,Player-1,nil,0,0,1833,\"Cheap Shot\",1,DEBUFF",
            )
            + &at_ms(
                10000,
                "SPELL_AURA_REMOVED,Player-0,nil,0,0,Player-1,nil,0,0,1833,\"Cheap Shot\",1,DEBUFF",
            );
        for i in 0..4u32 {
            log += &missed(11000 + i * 1000, 0, 1, 1833, "Cheap Shot", 1, "IMMUNE");
        }
        log += &end_match(20, 0);
        let r = run_round(&log);
        assert_eq!(r.slips.len(), 4, "slips must never be truncated");
        assert!(r.findings.len() <= 3, "finding cards stay capped at 3");
        assert_eq!(
            actionable_mistakes(&r).len(),
            4,
            "all 4 slips must enter actionable_mistakes without double-counting"
        );
    }

    #[test]
    fn new_shuffle_round_resets_dr_ledger_cleanly() {
        let mut log = line(0, HEADER);
        // Round 1: two stuns on Player-1 -> immune.
        log += &line(0, "ARENA_MATCH_START,1505,42,Rated Solo Shuffle,1");
        for i in 0..4 {
            log += &line(
                0,
                &format!(
                    "COMBATANT_INFO,Player-{i},{},{}261,[],(0),[]",
                    i % 2,
                    "0,".repeat(22)
                ),
            );
        }
        log += &line(
            1,
            "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-1,nil,0x548,0,99,\"Test\",1",
        );
        log += &at_ms(
            2000,
            "SPELL_AURA_APPLIED,Player-0,nil,0,0,Player-1,nil,0,0,408,\"Kidney Shot\",1,DEBUFF",
        );
        log += &at_ms(
            7000,
            "SPELL_AURA_REMOVED,Player-0,nil,0,0,Player-1,nil,0,0,408,\"Kidney Shot\",1,DEBUFF",
        );
        log += &at_ms(
            8000,
            "SPELL_AURA_APPLIED,Player-0,nil,0,0,Player-1,nil,0,0,1833,\"Cheap Shot\",1,DEBUFF",
        );
        log += &at_ms(
            10000,
            "SPELL_AURA_REMOVED,Player-0,nil,0,0,Player-1,nil,0,0,1833,\"Cheap Shot\",1,DEBUFF",
        );
        log += &line(11, "UNIT_DIED,0,nil,0,0,Player-1,nil,0x548,0,0");

        // Round 2 starts 1 second later: DR ledger must start empty (IMMUNE without prior stuns stays silent).
        log += &line(12, "ARENA_MATCH_START,1505,42,Rated Solo Shuffle,1");
        for i in 0..4 {
            log += &line(
                12,
                &format!(
                    "COMBATANT_INFO,Player-{i},{},{}261,[],(0),[]",
                    i % 2,
                    "0,".repeat(22)
                ),
            );
        }
        log += &line(
            13,
            "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-1,nil,0x548,0,99,\"Test\",1",
        );
        log += &missed(14000, 0, 1, 1833, "Cheap Shot", 1, "IMMUNE");
        log += &line(16, "UNIT_DIED,0,nil,0,0,Player-1,nil,0x548,0,0");

        let rounds = parse::parse_str(&log);
        assert_eq!(rounds.len(), 2);
        assert!(
            rounds[1].round.slips.is_empty(),
            "new Shuffle round must start with empty DR state"
        );
    }

    fn hp_sample(t_ms: u32, unit: u32, cur: u32, max: u32) -> String {
        at_ms(
            t_ms,
            &format!(
                "SPELL_CAST_SUCCESS,Player-{unit},nil,0,0,Player-{unit},nil,0,0,99,\"Tick\",1,Player-{unit},0000000000000000,{cur},{max},0,0,0,0,0,0,0,0,0,0,0.0,0.0,0,0.0,340"
            ),
        )
    }

    fn pos_ms(t_ms: u32, unit: u32, x: f32, y: f32) -> String {
        at_ms(
            t_ms,
            &format!(
                "SPELL_CAST_SUCCESS,Player-{unit},nil,0,0,Player-{unit},nil,0,0,99,\"Pos\",1,Player-{unit},0000000000000000,100,100,0,0,0,0,0,0,0,0,0,0,{x},{y},0,0.0,340"
            ),
        )
    }

    fn dispel_ev(
        t_ms: u32,
        caster: u32,
        target: u32,
        dispel_id: u32,
        dispel_name: &str,
        removed_id: u32,
        removed_name: &str,
    ) -> String {
        at_ms(
            t_ms,
            &format!(
                "SPELL_DISPEL,Player-{caster},nil,0,0,Player-{target},nil,0,0,{dispel_id},\"{dispel_name}\",2,{removed_id},\"{removed_name}\",64,DEBUFF"
            ),
        )
    }

    #[test]
    fn ctl_stacked_fires_over_1500ms_and_suppresses_400ms_race_and_roots() {
        let base = arena([(261, "", ""), (257, "", ""), (65, "", ""), (71, "", "")]);
        // Teammate HoJ (5s) at 4,000 ms; owner Cheap Shot at 5,500 ms (3.5s left, 1.5s after start) -> fires.
        let stacked = base.clone()
            + &at_ms(
                4000,
                "SPELL_AURA_APPLIED,Player-2,nil,0,0,Player-1,nil,0,0,853,\"Hammer of Justice\",2,DEBUFF",
            )
            + &at_ms(
                5500,
                "SPELL_AURA_APPLIED,Player-0,nil,0,0,Player-1,nil,0,0,1833,\"Cheap Shot\",1,DEBUFF",
            )
            + &at_ms(
                9000,
                "SPELL_AURA_REMOVED,Player-2,nil,0,0,Player-1,nil,0,0,853,\"Hammer of Justice\",2,DEBUFF",
            )
            + &at_ms(
                9500,
                "SPELL_AURA_REMOVED,Player-0,nil,0,0,Player-1,nil,0,0,1833,\"Cheap Shot\",1,DEBUFF",
            )
            + &end_match(20, 0);
        let r = run_round(&stacked);
        assert!(r.slips.iter().any(|s| s.rule == "ctl.stacked"));

        // Wave 2 test #4: 400 ms teammate timing race must be suppressed.
        let race = base.clone()
            + &at_ms(
                4000,
                "SPELL_AURA_APPLIED,Player-2,nil,0,0,Player-1,nil,0,0,853,\"Hammer of Justice\",2,DEBUFF",
            )
            + &at_ms(
                4400,
                "SPELL_AURA_APPLIED,Player-0,nil,0,0,Player-1,nil,0,0,1833,\"Cheap Shot\",1,DEBUFF",
            )
            + &at_ms(
                9000,
                "SPELL_AURA_REMOVED,Player-2,nil,0,0,Player-1,nil,0,0,853,\"Hammer of Justice\",2,DEBUFF",
            )
            + &at_ms(
                9500,
                "SPELL_AURA_REMOVED,Player-0,nil,0,0,Player-1,nil,0,0,1833,\"Cheap Shot\",1,DEBUFF",
            )
            + &end_match(20, 0);
        assert!(
            run_round(&race)
                .slips
                .iter()
                .all(|s| s.rule != "ctl.stacked"),
            "400 ms teammate race must be suppressed"
        );

        // Roots overlapping roots must stay silent.
        let roots = base
            + &at_ms(
                4000,
                "SPELL_AURA_APPLIED,Player-2,nil,0,0,Player-1,nil,0,0,339,\"Entangling Roots\",8,DEBUFF",
            )
            + &at_ms(
                5500,
                "SPELL_AURA_APPLIED,Player-0,nil,0,0,Player-1,nil,0,0,122,\"Frost Nova\",16,DEBUFF",
            )
            + &at_ms(
                9000,
                "SPELL_AURA_REMOVED,Player-2,nil,0,0,Player-1,nil,0,0,339,\"Entangling Roots\",8,DEBUFF",
            )
            + &at_ms(
                9500,
                "SPELL_AURA_REMOVED,Player-0,nil,0,0,Player-1,nil,0,0,122,\"Frost Nova\",16,DEBUFF",
            )
            + &end_match(20, 0);
        assert!(
            run_round(&roots)
                .slips
                .iter()
                .all(|s| s.rule != "ctl.stacked")
        );
    }

    #[test]
    fn trk_calm_each_guard_and_stale_health_suppresses() {
        // Owner: MM Hunter (254), Ally: Disc Priest (256), Enemies: Destro Warlock (267), Arms Warrior (71).
        let base = arena([(254, "", ""), (267, "", ""), (256, "", ""), (71, "", "")]);
        // REMOVED precedes Medallion cast by 20 ms; both teammates >= 80% HP fresh (<= 2 s), no burst, no drop -> fires.
        let calm = base.clone()
            + &hp_sample(9000, 0, 900, 1000)
            + &hp_sample(9000, 2, 950, 1000)
            + &at_ms(
                8000,
                "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-0,nil,0,0,118699,\"Fear\",32,DEBUFF",
            )
            + &at_ms(
                9980,
                "SPELL_AURA_REMOVED,Player-1,nil,0,0,Player-0,nil,0,0,118699,\"Fear\",32,DEBUFF",
            )
            + &at_ms(
                10000,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-0,nil,0,0,336126,\"Gladiator's Medallion\",1",
            )
            + &hp_sample(12000, 0, 850, 1000)
            + &end_match(20, 0);
        let r = run_round(&calm);
        assert!(
            r.slips.iter().any(|s| s.rule == "trk.calm"),
            "expected trk.calm: {:?}",
            r.slips
        );

        // Guard 1: stale health (> 2 s old) suppresses.
        let stale = base.clone()
            + &hp_sample(7000, 0, 900, 1000)
            + &hp_sample(9000, 2, 950, 1000)
            + &at_ms(
                8000,
                "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-0,nil,0,0,118699,\"Fear\",32,DEBUFF",
            )
            + &at_ms(
                9980,
                "SPELL_AURA_REMOVED,Player-1,nil,0,0,Player-0,nil,0,0,118699,\"Fear\",32,DEBUFF",
            )
            + &at_ms(
                10000,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-0,nil,0,0,336126,\"Gladiator's Medallion\",1",
            )
            + &end_match(20, 0);
        assert!(run_round(&stale).slips.iter().all(|s| s.rule != "trk.calm"));

        // Guard 2: teammate < 80% HP suppresses.
        let low_ally = base.clone()
            + &hp_sample(9000, 0, 900, 1000)
            + &hp_sample(9000, 2, 750, 1000)
            + &at_ms(
                8000,
                "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-0,nil,0,0,118699,\"Fear\",32,DEBUFF",
            )
            + &at_ms(
                9980,
                "SPELL_AURA_REMOVED,Player-1,nil,0,0,Player-0,nil,0,0,118699,\"Fear\",32,DEBUFF",
            )
            + &at_ms(
                10000,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-0,nil,0,0,336126,\"Gladiator's Medallion\",1",
            )
            + &end_match(20, 0);
        assert!(
            run_round(&low_ally)
                .slips
                .iter()
                .all(|s| s.rule != "trk.calm")
        );

        // Guard 3: allied healer in hard CC suppresses.
        let healer_cc = base.clone()
            + &hp_sample(9000, 0, 900, 1000)
            + &hp_sample(9000, 2, 950, 1000)
            + &at_ms(
                8000,
                "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-0,nil,0,0,118699,\"Fear\",32,DEBUFF",
            )
            + &at_ms(
                8500,
                "SPELL_AURA_APPLIED,Player-3,nil,0,0,Player-2,nil,0,0,132169,\"Storm Bolt\",1,DEBUFF",
            )
            + &at_ms(
                9980,
                "SPELL_AURA_REMOVED,Player-1,nil,0,0,Player-0,nil,0,0,118699,\"Fear\",32,DEBUFF",
            )
            + &at_ms(
                10000,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-0,nil,0,0,336126,\"Gladiator's Medallion\",1",
            )
            + &at_ms(
                12500,
                "SPELL_AURA_REMOVED,Player-3,nil,0,0,Player-2,nil,0,0,132169,\"Storm Bolt\",1,DEBUFF",
            )
            + &end_match(20, 0);
        assert!(
            run_round(&healer_cc)
                .slips
                .iter()
                .all(|s| s.rule != "trk.calm")
        );

        // Guard 4: enemy burst (Avatar 107574) active suppresses.
        let enemy_burst = base.clone()
            + &hp_sample(9000, 0, 900, 1000)
            + &hp_sample(9000, 2, 950, 1000)
            + &at_ms(
                9000,
                "SPELL_CAST_SUCCESS,Player-3,nil,0,0,Player-3,nil,0,0,107574,\"Avatar\",1",
            )
            + &at_ms(
                8000,
                "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-0,nil,0,0,118699,\"Fear\",32,DEBUFF",
            )
            + &at_ms(
                9980,
                "SPELL_AURA_REMOVED,Player-1,nil,0,0,Player-0,nil,0,0,118699,\"Fear\",32,DEBUFF",
            )
            + &at_ms(
                10000,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-0,nil,0,0,336126,\"Gladiator's Medallion\",1",
            )
            + &end_match(20, 0);
        assert!(
            run_round(&enemy_burst)
                .slips
                .iter()
                .all(|s| s.rule != "trk.calm")
        );

        // Guard 5: own-team burst (Trueshot 288613) active suppresses offensive trinket.
        let own_burst = base.clone()
            + &hp_sample(9000, 0, 900, 1000)
            + &hp_sample(9000, 2, 950, 1000)
            + &at_ms(
                8000,
                "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-0,nil,0,0,118699,\"Fear\",32,DEBUFF",
            )
            + &at_ms(
                9980,
                "SPELL_AURA_REMOVED,Player-1,nil,0,0,Player-0,nil,0,0,118699,\"Fear\",32,DEBUFF",
            )
            + &at_ms(
                10000,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-0,nil,0,0,336126,\"Gladiator's Medallion\",1",
            )
            + &at_ms(
                10500,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-0,nil,0,0,288613,\"Trueshot\",1",
            )
            + &end_match(20, 0);
        assert!(
            run_round(&own_burst)
                .slips
                .iter()
                .all(|s| s.rule != "trk.calm")
        );

        // Guard 6: teammate drops < 50% within 4 s suppresses.
        let drop_soon = base
            + &hp_sample(9000, 0, 900, 1000)
            + &hp_sample(9000, 2, 950, 1000)
            + &at_ms(
                8000,
                "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-0,nil,0,0,118699,\"Fear\",32,DEBUFF",
            )
            + &at_ms(
                9980,
                "SPELL_AURA_REMOVED,Player-1,nil,0,0,Player-0,nil,0,0,118699,\"Fear\",32,DEBUFF",
            )
            + &at_ms(
                10000,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-0,nil,0,0,336126,\"Gladiator's Medallion\",1",
            )
            + &hp_sample(13500, 2, 450, 1000)
            + &end_match(20, 0);
        assert!(
            run_round(&drop_soon)
                .slips
                .iter()
                .all(|s| s.rule != "trk.calm")
        );
    }

    #[test]
    fn clr_linger_and_clr_slow_enforce_whitelist_removed_order_cc_cd_range_and_ua() {
        // Owner: Discipline Priest (256, Purify 527 baseline), Ally: Arms Warrior (71), Enemies: Frost Mage (64), Affliction Warlock (265).
        let base = arena([(256, "", ""), (64, "", ""), (71, "", ""), (265, "", "")]);

        // 1. Undispelled 4 s Polymorph with healer free, in range, Purify ready -> clr.linger fires.
        let missed_poly = base.clone()
            + &pos_ms(4000, 0, 0.0, 0.0)
            + &pos_ms(4000, 2, 20.0, 0.0)
            + &at_ms(
                4000,
                "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-2,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &at_ms(
                8000,
                "SPELL_AURA_REMOVED,Player-1,nil,0,0,Player-2,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &end_match(20, 0);
        assert!(
            run_round(&missed_poly)
                .slips
                .iter()
                .any(|s| s.rule == "clr.linger")
        );

        // 2. Passive/non-whitelisted SPELL_DISPEL (e.g. Disentanglement 389999) is ignored (still counts as undispelled).
        let passive = base.clone()
            + &at_ms(
                4000,
                "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-2,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &at_ms(
                8000,
                "SPELL_AURA_REMOVED,Player-1,nil,0,0,Player-2,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &dispel_ev(
                8010,
                2,
                2,
                389999,
                "Disentanglement Effect",
                118,
                "Polymorph",
            )
            + &end_match(20, 0);
        let r_pass = run_round(&passive);
        assert!(r_pass.slips.iter().any(|s| s.rule == "clr.linger"));
        assert!(r_pass.slips.iter().all(|s| s.rule != "clr.slow"));

        // 3. REMOVED precedes DISPEL by 15 ms after 3.2 s -> paired cleanly to clr.slow (not clr.linger).
        let slow = base.clone()
            + &at_ms(
                4000,
                "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-2,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &at_ms(
                7200,
                "SPELL_AURA_REMOVED,Player-1,nil,0,0,Player-2,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &at_ms(
                7215,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-2,nil,0,0,527,\"Purify\",2",
            )
            + &dispel_ev(7215, 0, 2, 527, "Purify", 118, "Polymorph")
            + &end_match(20, 0);
        let r_slow = run_round(&slow);
        assert!(r_slow.slips.iter().any(|s| s.rule == "clr.slow"));
        assert!(r_slow.slips.iter().all(|s| s.rule != "clr.linger"));

        // 4. Healer controlled for the whole Polymorph suppresses clr.linger.
        let cc_healer = base.clone()
            + &at_ms(
                3500,
                "SPELL_AURA_APPLIED,Player-3,nil,0,0,Player-0,nil,0,0,118699,\"Fear\",32,DEBUFF",
            )
            + &at_ms(
                4000,
                "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-2,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &at_ms(
                8000,
                "SPELL_AURA_REMOVED,Player-1,nil,0,0,Player-2,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &at_ms(
                8500,
                "SPELL_AURA_REMOVED,Player-3,nil,0,0,Player-0,nil,0,0,118699,\"Fear\",32,DEBUFF",
            )
            + &end_match(20, 0);
        assert!(
            run_round(&cc_healer)
                .slips
                .iter()
                .all(|s| !s.rule.starts_with("clr."))
        );

        // 5. Purify on 8 s cooldown suppresses clr.linger.
        let on_cd = base.clone()
            + &at_ms(
                2000,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-2,nil,0,0,527,\"Purify\",2",
            )
            + &at_ms(
                4000,
                "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-2,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &at_ms(
                8000,
                "SPELL_AURA_REMOVED,Player-1,nil,0,0,Player-2,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &end_match(20, 0);
        assert!(
            run_round(&on_cd)
                .slips
                .iter()
                .all(|s| !s.rule.starts_with("clr."))
        );

        // 6. Over 40 yd range suppresses clr.linger.
        let oor = base.clone()
            + &pos_ms(4000, 0, 0.0, 0.0)
            + &pos_ms(4000, 2, 48.0, 0.0)
            + &at_ms(
                4000,
                "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-2,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &at_ms(
                8000,
                "SPELL_AURA_REMOVED,Player-1,nil,0,0,Player-2,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &end_match(20, 0);
        assert!(
            run_round(&oor)
                .slips
                .iter()
                .all(|s| !s.rule.starts_with("clr."))
        );

        // 7. Unstable Affliction (316099) on teammate suppresses magic dispel finding.
        let with_ua = base
            + &at_ms(
                3000,
                "SPELL_AURA_APPLIED,Player-3,nil,0,0,Player-2,nil,0,0,316099,\"Unstable Affliction\",32,DEBUFF",
            )
            + &at_ms(
                4000,
                "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-2,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &at_ms(
                8000,
                "SPELL_AURA_REMOVED,Player-1,nil,0,0,Player-2,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &at_ms(
                12000,
                "SPELL_AURA_REMOVED,Player-3,nil,0,0,Player-2,nil,0,0,316099,\"Unstable Affliction\",32,DEBUFF",
            )
            + &end_match(20, 0);
        assert!(
            run_round(&with_ua)
                .slips
                .iter()
                .all(|s| !s.rule.starts_with("clr."))
        );
    }

    #[test]
    fn brst_evade_requires_two_whitelisted_physical_hits_after_750ms() {
        let base = arena([(71, "", ""), (261, "", ""), (256, "", ""), (257, "", "")]);
        // Only 1 dodged Mortal Strike -> silent.
        let one = base.clone()
            + &at_ms(
                5000,
                "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-1,nil,0,0,5277,\"Evasion\",1,BUFF",
            )
            + &missed(6000, 0, 1, 12294, "Mortal Strike", 1, "DODGE")
            + &at_ms(
                10000,
                "SPELL_AURA_REMOVED,Player-1,nil,0,0,Player-1,nil,0,0,5277,\"Evasion\",1,BUFF",
            )
            + &end_match(20, 0);
        assert!(run_round(&one).slips.iter().all(|s| s.rule != "brst.evade"));

        // 2 dodged whitelisted physical abilities after 750 ms -> fires.
        let two =
            base + &at_ms(
                5000,
                "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-1,nil,0,0,5277,\"Evasion\",1,BUFF",
            ) + &missed(6000, 0, 1, 12294, "Mortal Strike", 1, "DODGE")
                + &missed(7200, 0, 1, 7384, "Overpower", 1, "DODGE")
                + &at_ms(
                    10000,
                    "SPELL_AURA_REMOVED,Player-1,nil,0,0,Player-1,nil,0,0,5277,\"Evasion\",1,BUFF",
                )
                + &end_match(20, 0);
        assert!(run_round(&two).slips.iter().any(|s| s.rule == "brst.evade"));
    }

    #[test]
    fn sav_redline_respects_1499ms_vs_1500ms_and_death_suppression() {
        // Owner: MM Hunter (254) with Survival of the Fittest (entry 126488).
        let base = arena([
            (254, "(1,126488,1)", ""),
            (267, "", ""),
            (256, "", ""),
            (71, "", ""),
        ]);
        let dmg_line = |t_ms: u32| {
            at_ms(
                t_ms,
                "SPELL_DAMAGE,Player-1,nil,0,0,Player-0,nil,0,0,116858,\"Chaos Bolt\",4,250,250,-1,4",
            )
        };
        // Wave 2 test #3a: 1,499 ms under 35% -> silent.
        let under = base.clone()
            + &dmg_line(4500)
            + &hp_sample(5000, 0, 250, 1000)
            + &dmg_line(6000)
            + &hp_sample(6499, 0, 250, 1000)
            + &hp_sample(7000, 0, 600, 1000)
            + &end_match(20, 0);
        assert!(
            run_round(&under)
                .slips
                .iter()
                .all(|s| s.rule != "sav.redline"),
            "1,499 ms under 35% must stay silent"
        );

        // Wave 2 test #3b: 1,500 ms under 35% with SotF ready -> fires once.
        let exact = base.clone()
            + &dmg_line(4500)
            + &hp_sample(5000, 0, 250, 1000)
            + &dmg_line(6000)
            + &hp_sample(6500, 0, 250, 1000)
            + &hp_sample(9000, 0, 600, 1000)
            + &end_match(20, 0);
        let r_exact = run_round(&exact);
        assert_eq!(
            r_exact
                .slips
                .iter()
                .filter(|s| s.rule == "sav.redline")
                .count(),
            1,
            "1,500 ms under 35% must fire sav.redline"
        );

        // Wave 2 test #3c: following death leaves ONLY the death finding (suppresses sav.redline).
        let then_died = base
            + &dmg_line(4500)
            + &hp_sample(5000, 0, 250, 1000)
            + &dmg_line(6000)
            + &hp_sample(6500, 0, 250, 1000)
            + &dmg_line(7500)
            + &at_ms(7500, "UNIT_DIED,0,nil,0,0,Player-0,nil,0,0,0")
            + &end_match(20, 1);
        let r_dead = run_round(&then_died);
        assert!(
            r_dead.slips.iter().all(|s| s.rule != "sav.redline"),
            "following death must suppress sav.redline"
        );
        assert!(
            r_dead
                .death_findings
                .iter()
                .any(|d| d.actor.side == Side::Owner),
            "death finding must still be present"
        );
    }

    #[test]
    fn ctl_empty_fires_for_targeted_control_and_suppresses_grounding_and_aoe() {
        let base = arena([(70, "", ""), (264, "", ""), (256, "", ""), (71, "", "")]);
        // Targeted Hammer of Justice (853) with no aura or miss within 1.2 s -> fires.
        let empty = base.clone()
            + &at_ms(
                5000,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-1,nil,0,0,853,\"Hammer of Justice\",2",
            )
            + &end_match(20, 0);
        assert!(
            run_round(&empty)
                .slips
                .iter()
                .any(|s| s.rule == "ctl.empty")
        );

        // Suppressed when enemy Shaman dropped Grounding Totem (204336).
        let grounded = base.clone()
            + &at_ms(
                4500,
                "SPELL_CAST_SUCCESS,Player-1,nil,0,0,Player-1,nil,0,0,204336,\"Grounding Totem\",8",
            )
            + &at_ms(
                5000,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-1,nil,0,0,853,\"Hammer of Justice\",2",
            )
            + &end_match(20, 0);
        assert!(
            run_round(&grounded)
                .slips
                .iter()
                .all(|s| s.rule != "ctl.empty")
        );

        // Suppressed when SPELL_MISSED IMMUNE arrives 800 ms later (DR-immune melee timing).
        let late_immune = base.clone()
            + &at_ms(
                5000,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-1,nil,0,0,853,\"Hammer of Justice\",2",
            )
            + &missed(5800, 0, 1, 853, "Hammer of Justice", 2, "IMMUNE")
            + &end_match(20, 0);
        assert!(
            run_round(&late_immune)
                .slips
                .iter()
                .all(|s| s.rule != "ctl.empty")
        );

        // AoE Blinding Light (115750) is excluded by design.
        let aoe = base
            + &at_ms(
                5000,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-1,nil,0,0,115750,\"Blinding Light\",2",
            )
            + &end_match(20, 0);
        assert!(run_round(&aoe).slips.iter().all(|s| s.rule != "ctl.empty"));
    }

    #[test]
    fn clr_haven_fires_for_stuns_only_and_stays_silent_for_fear() {
        // Owner: Retribution Paladin (70) with PvP talent Blessing of Sanctuary (210256).
        let ret = arena([
            (70, "", "0,210256"),
            (261, "", ""),
            (256, "", ""),
            (267, "", ""),
        ]);
        // Teammate healer stunned 4 s with Sanctuary ready -> fires clr.haven.
        let stunned = ret.clone()
            + &at_ms(
                4000,
                "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-2,nil,0,0,408,\"Kidney Shot\",1,DEBUFF",
            )
            + &at_ms(
                8000,
                "SPELL_AURA_REMOVED,Player-1,nil,0,0,Player-2,nil,0,0,408,\"Kidney Shot\",1,DEBUFF",
            )
            + &end_match(20, 0);
        assert!(
            run_round(&stunned)
                .slips
                .iter()
                .any(|s| s.rule == "clr.haven")
        );

        // Wave 2 test #5: silent for Fear (118699) until Q3 closes.
        let feared = ret.clone()
            + &at_ms(
                4000,
                "SPELL_AURA_APPLIED,Player-3,nil,0,0,Player-2,nil,0,0,118699,\"Fear\",32,DEBUFF",
            )
            + &at_ms(
                9000,
                "SPELL_AURA_REMOVED,Player-3,nil,0,0,Player-2,nil,0,0,118699,\"Fear\",32,DEBUFF",
            )
            + &end_match(20, 0);
        assert!(
            run_round(&feared)
                .slips
                .iter()
                .all(|s| s.rule != "clr.haven"),
            "Sanctuary must remain silent for Fear until Q3 live capture closes"
        );

        // Silent without PvP talent 210256 selected.
        let no_pvp = arena([(70, "", ""), (261, "", ""), (256, "", ""), (267, "", "")])
            + &at_ms(
                4000,
                "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-2,nil,0,0,408,\"Kidney Shot\",1,DEBUFF",
            )
            + &at_ms(
                8000,
                "SPELL_AURA_REMOVED,Player-1,nil,0,0,Player-2,nil,0,0,408,\"Kidney Shot\",1,DEBUFF",
            )
            + &end_match(20, 0);
        assert!(
            run_round(&no_pvp)
                .slips
                .iter()
                .all(|s| s.rule != "clr.haven")
        );
    }

    #[test]
    fn sav_double_enforces_shuffle_same_caster_health_and_enemy_burst() {
        // Owner: MM Hunter (254) overlaps Roar of Sacrifice (120s) + Survival of the Fittest (90s) on self for 4 s above 40% HP.
        let base = arena([(254, "", ""), (71, "", ""), (256, "", ""), (267, "", "")]);
        let overlap = base.clone()
            + &hp_sample(5500, 0, 750, 1000)
            + &at_ms(
                4000,
                "SPELL_AURA_APPLIED,Player-0,nil,0,0,Player-0,nil,0,0,53480,\"Roar of Sacrifice\",1,BUFF",
            )
            + &at_ms(
                6000,
                "SPELL_AURA_APPLIED,Player-0,nil,0,0,Player-0,nil,0,0,264735,\"Survival of the Fittest\",1,BUFF",
            )
            + &at_ms(
                12000,
                "SPELL_AURA_REMOVED,Player-0,nil,0,0,Player-0,nil,0,0,53480,\"Roar of Sacrifice\",1,BUFF",
            )
            + &at_ms(
                12000,
                "SPELL_AURA_REMOVED,Player-0,nil,0,0,Player-0,nil,0,0,264735,\"Survival of the Fittest\",1,BUFF",
            )
            + &end_match(20, 0);
        assert!(
            run_round(&overlap)
                .slips
                .iter()
                .any(|s| s.rule == "sav.double")
        );

        // Below 40% health -> suppressed.
        let low_hp = base.clone()
            + &hp_sample(5500, 0, 300, 1000)
            + &at_ms(
                4000,
                "SPELL_AURA_APPLIED,Player-0,nil,0,0,Player-0,nil,0,0,53480,\"Roar of Sacrifice\",1,BUFF",
            )
            + &at_ms(
                6000,
                "SPELL_AURA_APPLIED,Player-0,nil,0,0,Player-0,nil,0,0,264735,\"Survival of the Fittest\",1,BUFF",
            )
            + &at_ms(
                12000,
                "SPELL_AURA_REMOVED,Player-0,nil,0,0,Player-0,nil,0,0,53480,\"Roar of Sacrifice\",1,BUFF",
            )
            + &at_ms(
                12000,
                "SPELL_AURA_REMOVED,Player-0,nil,0,0,Player-0,nil,0,0,264735,\"Survival of the Fittest\",1,BUFF",
            )
            + &end_match(20, 0);
        assert!(
            run_round(&low_hp)
                .slips
                .iter()
                .all(|s| s.rule != "sav.double")
        );

        // Shuffle cross-caster (Ally Pain Suppression + Owner SotF) -> suppressed.
        let shuf_cross = base.replace("2v2", "Rated Solo Shuffle")
            + &hp_sample(5500, 0, 800, 1000)
            + &at_ms(
                4000,
                "SPELL_AURA_APPLIED,Player-2,nil,0,0,Player-0,nil,0,0,33206,\"Pain Suppression\",2,BUFF",
            )
            + &at_ms(
                6000,
                "SPELL_AURA_APPLIED,Player-0,nil,0,0,Player-0,nil,0,0,264735,\"Survival of the Fittest\",1,BUFF",
            )
            + &at_ms(
                12000,
                "SPELL_AURA_REMOVED,Player-2,nil,0,0,Player-0,nil,0,0,33206,\"Pain Suppression\",2,BUFF",
            )
            + &at_ms(
                12000,
                "SPELL_AURA_REMOVED,Player-0,nil,0,0,Player-0,nil,0,0,264735,\"Survival of the Fittest\",1,BUFF",
            )
            + &at_ms(15000, "UNIT_DIED,0,nil,0,0,Player-1,nil,0,0,0");
        assert!(
            run_round(&shuf_cross)
                .slips
                .iter()
                .all(|s| s.rule != "sav.double")
        );
    }

    #[test]
    fn cd_shelf_subtracts_control_and_reports_worst_used_spell_only() {
        // Owner: Assassination Rogue (259), Kidney Shot (408, 30 s CD, baseline, priority 2).
        // First damage at 2 s, Kidney Shot cast at 5 s -> ready at 35 s -> round ends at 100 s (65 s gap).
        let base = arena([(259, "", ""), (257, "", ""), (256, "", ""), (71, "", "")])
            + &hit(2, 1, 1)
            + &at_ms(
                5000,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-1,nil,0,0,408,\"Kidney Shot\",1",
            );
        let fired = run_round(&(base.clone() + &end_match(100, 0)));
        let shelf: Vec<_> = fired
            .slips
            .iter()
            .filter(|s| s.rule == "cd.shelf")
            .collect();
        assert_eq!(shelf.len(), 1);
        assert_eq!(shelf[0].spell_id, 408);

        // If owner spent 6 s in Polymorph during [35s, 100s], net idle = 59 s < 60 s -> suppressed!
        let cced = run_round(
            &(base
                + &at_ms(
                    50000,
                    "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-0,nil,0,0,118,\"Polymorph\",64,DEBUFF",
                )
                + &at_ms(
                    56000,
                    "SPELL_AURA_REMOVED,Player-1,nil,0,0,Player-0,nil,0,0,118,\"Polymorph\",64,DEBUFF",
                )
                + &end_match(100, 0)),
        );
        assert!(
            cced.slips.iter().all(|s| s.rule != "cd.shelf"),
            "subtracting 6 s control drops net idle below 60 s"
        );
    }

    #[test]
    fn brst_solo_is_3v3_only_low_confidence_and_respects_partner_and_healer_guards() {
        // Owner: Sub Rogue (261, Shadow Blades 121471 90s), Ally: Arms Warrior (71), Enemy Healer: Disc Priest (256).
        let base_3v3 =
            arena([(261, "", ""), (256, "", ""), (71, "", ""), (64, "", "")]).replace("2v2", "3v3");
        let solo = base_3v3.clone()
            + &at_ms(
                10000,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-0,nil,0,0,121471,\"Shadow Blades\",32",
            )
            + &hp_sample(12000, 3, 800, 1000)
            + &end_match(25, 0);
        let r = run_round(&solo);
        let s_solo = r
            .slips
            .iter()
            .find(|s| s.rule == "brst.solo")
            .expect("3v3 solo burst should fire");
        assert_eq!(s_solo.confidence, "Low");

        // 2v2 -> suppressed by bracket guard.
        let in_2v2 = arena([(261, "", ""), (256, "", ""), (71, "", ""), (64, "", "")])
            + &at_ms(
                10000,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-0,nil,0,0,121471,\"Shadow Blades\",32",
            )
            + &hp_sample(12000, 3, 800, 1000)
            + &end_match(25, 0);
        assert!(
            run_round(&in_2v2)
                .slips
                .iter()
                .all(|s| s.rule != "brst.solo")
        );

        // Teammate Avatar (107574) within 5 s -> suppressed.
        let synced = base_3v3
            + &at_ms(
                10000,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-0,nil,0,0,121471,\"Shadow Blades\",32",
            )
            + &at_ms(
                11000,
                "SPELL_CAST_SUCCESS,Player-2,nil,0,0,Player-2,nil,0,0,107574,\"Avatar\",1",
            )
            + &hp_sample(12000, 3, 800, 1000)
            + &end_match(25, 0);
        assert!(
            run_round(&synced)
                .slips
                .iter()
                .all(|s| s.rule != "brst.solo")
        );
    }

    #[test]
    fn f1_live_ua_1259790_suppresses_clr_linger_and_clr_slow() {
        // Owner: Discipline Priest (256, Purify 527), Ally: Arms Warrior (71),
        // Enemies: Frost Mage (64), Affliction Warlock (265).
        let base = arena([(256, "", ""), (64, "", ""), (71, "", ""), (265, "", "")]);

        // Live 12.1.7 Unstable Affliction (1259790) on teammate suppresses clr.linger.
        let linger_ua = base.clone()
            + &at_ms(
                3000,
                "SPELL_AURA_APPLIED,Player-3,nil,0,0,Player-2,nil,0,0,1259790,\"Unstable Affliction\",32,DEBUFF",
            )
            + &at_ms(
                4000,
                "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-2,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &at_ms(
                8000,
                "SPELL_AURA_REMOVED,Player-1,nil,0,0,Player-2,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &at_ms(
                12000,
                "SPELL_AURA_REMOVED,Player-3,nil,0,0,Player-2,nil,0,0,1259790,\"Unstable Affliction\",32,DEBUFF",
            )
            + &end_match(20, 0);
        assert!(
            run_round(&linger_ua)
                .slips
                .iter()
                .all(|s| s.rule != "clr.linger"),
            "UA 1259790 must suppress clr.linger"
        );

        // Live 12.1.7 Unstable Affliction (1259790) on teammate suppresses clr.slow too.
        let slow_ua = base
            + &at_ms(
                3000,
                "SPELL_AURA_APPLIED,Player-3,nil,0,0,Player-2,nil,0,0,1259790,\"Unstable Affliction\",32,DEBUFF",
            )
            + &at_ms(
                4000,
                "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-2,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &at_ms(
                7200,
                "SPELL_AURA_REMOVED,Player-1,nil,0,0,Player-2,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &at_ms(
                7215,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-2,nil,0,0,527,\"Purify\",2",
            )
            + &dispel_ev(7215, 0, 2, 527, "Purify", 118, "Polymorph")
            + &at_ms(
                12000,
                "SPELL_AURA_REMOVED,Player-3,nil,0,0,Player-2,nil,0,0,1259790,\"Unstable Affliction\",32,DEBUFF",
            )
            + &end_match(20, 0);
        assert!(
            run_round(&slow_ua)
                .slips
                .iter()
                .all(|s| s.rule != "clr.slow"),
            "UA 1259790 must suppress clr.slow"
        );
    }

    #[test]
    fn f2_sav_redline_requires_continuous_1500ms_free_and_ready() {
        // Owner: Subtlety Rogue (261) with baseline Crimson Vial (185311, 30 s CD, blocked by stun).
        let rogue = arena([(261, "", ""), (267, "", ""), (256, "", ""), (71, "", "")]);
        let dmg_line = |t_ms: u32| {
            at_ms(
                t_ms,
                "SPELL_DAMAGE,Player-1,nil,0,0,Player-0,nil,0,0,116858,\"Chaos Bolt\",4,250,250,-1,4",
            )
        };

        // (a) Mid-episode stun splits a 3.4 s low-HP episode (5,000..8,400) into two 1.2 s
        //     free stretches (5,000..6,200 and 7,200..8,400) — neither reaches 1.5 s -> suppressed.
        let split_stun = rogue.clone()
            + &dmg_line(4500)
            + &hp_sample(5000, 0, 250, 1000)
            + &at_ms(
                6200,
                "SPELL_AURA_APPLIED,Player-3,nil,0,0,Player-0,nil,0,0,132169,\"Storm Bolt\",1,DEBUFF",
            )
            + &hp_sample(6700, 0, 220, 1000)
            + &at_ms(
                7200,
                "SPELL_AURA_REMOVED,Player-3,nil,0,0,Player-0,nil,0,0,132169,\"Storm Bolt\",1,DEBUFF",
            )
            + &dmg_line(7500)
            + &hp_sample(8400, 0, 260, 1000)
            + &hp_sample(9500, 0, 700, 1000)
            + &end_match(20, 0);
        assert!(
            run_round(&split_stun)
                .slips
                .iter()
                .all(|s| s.rule != "sav.redline"),
            "mid-episode stun leaving only 1.2 s continuous free stretches must suppress sav.redline"
        );

        // (b) Stun covers first 2.0 s of a 4.0 s episode (5,000..9,000), leaving 2.0 s continuous
        //     free+ready (7,000..9,000) -> fires and reports 2.0 s (not 4.0 s) at 7,000 ms.
        let partial_stun = rogue.clone()
            + &dmg_line(4500)
            + &hp_sample(5000, 0, 250, 1000)
            + &at_ms(
                5000,
                "SPELL_AURA_APPLIED,Player-3,nil,0,0,Player-0,nil,0,0,132169,\"Storm Bolt\",1,DEBUFF",
            )
            + &hp_sample(6500, 0, 230, 1000)
            + &at_ms(
                7000,
                "SPELL_AURA_REMOVED,Player-3,nil,0,0,Player-0,nil,0,0,132169,\"Storm Bolt\",1,DEBUFF",
            )
            + &dmg_line(7500)
            + &hp_sample(8200, 0, 240, 1000)
            + &hp_sample(9000, 0, 250, 1000)
            + &hp_sample(10000, 0, 700, 1000)
            + &end_match(20, 0);
        let r_partial = run_round(&partial_stun);
        let s_partial = r_partial
            .slips
            .iter()
            .find(|s| s.rule == "sav.redline")
            .expect("2.0 s continuous free+ready stretch should fire sav.redline");
        assert_eq!(s_partial.at_ms, 7000);
        assert!(
            s_partial.fact.contains("2.0 s") && !s_partial.fact.contains("4.0 s"),
            "fact must quote actual continuous free+ready duration (2.0 s), got: {}",
            s_partial.fact
        );

        // (c) Late-ready cooldown: Crimson Vial (30 s CD) cast at 10,000 ms comes off CD at
        //     40,000 ms. Low-HP episode 38,000..41,400 leaves only 1.4 s ready -> suppressed.
        let late_cd_short = rogue.clone()
            + &at_ms(
                10000,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-0,nil,0,0,185311,\"Crimson Vial\",8",
            )
            + &dmg_line(37500)
            + &hp_sample(38000, 0, 250, 1000)
            + &dmg_line(39500)
            + &hp_sample(39800, 0, 240, 1000)
            + &hp_sample(41400, 0, 250, 1000)
            + &hp_sample(42500, 0, 700, 1000)
            + &end_match(50, 0);
        assert!(
            run_round(&late_cd_short)
                .slips
                .iter()
                .all(|s| s.rule != "sav.redline"),
            "late-ready cooldown leaving < 1.5 s ready must suppress sav.redline"
        );

        // (d) Late-ready cooldown leaving 1.6 s ready (40,000..41,600) -> fires and quotes 1.6 s at 40,000 ms.
        let late_cd_ok = rogue
            + &at_ms(
                10000,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-0,nil,0,0,185311,\"Crimson Vial\",8",
            )
            + &dmg_line(37500)
            + &hp_sample(38000, 0, 250, 1000)
            + &dmg_line(39500)
            + &hp_sample(39800, 0, 240, 1000)
            + &hp_sample(41600, 0, 250, 1000)
            + &hp_sample(42500, 0, 700, 1000)
            + &end_match(50, 0);
        let r_late = run_round(&late_cd_ok);
        let s_late = r_late
            .slips
            .iter()
            .find(|s| s.rule == "sav.redline")
            .expect("1.6 s continuous ready stretch should fire sav.redline");
        assert_eq!(s_late.at_ms, 40000);
        assert!(
            s_late.fact.contains("1.6 s") && !s_late.fact.contains("3.6 s"),
            "fact must quote actual ready duration (1.6 s), got: {}",
            s_late.fact
        );
    }

    #[test]
    fn n3_clr_linger_and_clr_haven_quote_actual_free_ready_duration() {
        // 1. clr.linger with owner CCd for first 2.5 s of a 5.0 s Polymorph -> quotes 2.5 s.
        let disc = arena([(256, "", ""), (64, "", ""), (71, "", ""), (265, "", "")]);
        let linger_cc = disc.clone()
            + &at_ms(
                4000,
                "SPELL_AURA_APPLIED,Player-3,nil,0,0,Player-0,nil,0,0,118699,\"Fear\",32,DEBUFF",
            )
            + &at_ms(
                4000,
                "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-2,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &at_ms(
                6500,
                "SPELL_AURA_REMOVED,Player-3,nil,0,0,Player-0,nil,0,0,118699,\"Fear\",32,DEBUFF",
            )
            + &at_ms(
                9000,
                "SPELL_AURA_REMOVED,Player-1,nil,0,0,Player-2,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &end_match(20, 0);
        let r_cc = run_round(&linger_cc);
        let s_cc = r_cc
            .slips
            .iter()
            .find(|s| s.rule == "clr.linger")
            .expect("clr.linger should fire with 2.5 s free+ready");
        assert!(
            s_cc.fact.contains("2.5 s") && !s_cc.fact.contains("5.0 s"),
            "clr.linger must quote actual free+ready duration (2.5 s), got: {}",
            s_cc.fact
        );

        // 2. clr.linger with Purify (8 s CD) on cooldown for first 2.0 s of a 4.0 s Polymorph -> quotes 2.0 s.
        let linger_cd =
            disc + &at_ms(
                1000,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-2,nil,0,0,527,\"Purify\",2",
            ) + &at_ms(
                7000,
                "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-2,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            ) + &at_ms(
                11000,
                "SPELL_AURA_REMOVED,Player-1,nil,0,0,Player-2,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            ) + &end_match(20, 0);
        let r_cd = run_round(&linger_cd);
        let s_cd = r_cd
            .slips
            .iter()
            .find(|s| s.rule == "clr.linger")
            .expect("clr.linger should fire with 2.0 s ready");
        assert!(
            s_cd.fact.contains("2.0 s") && !s_cd.fact.contains("4.0 s"),
            "clr.linger must quote actual ready duration (2.0 s), got: {}",
            s_cd.fact
        );

        // 3. clr.haven with Ret Paladin Feared for first 2.0 s of a 4.5 s Kidney Shot -> quotes 2.5 s.
        let ret = arena([
            (70, "", "0,210256"),
            (261, "", ""),
            (256, "", ""),
            (267, "", ""),
        ]);
        let haven_cc =
            ret + &at_ms(
                4000,
                "SPELL_AURA_APPLIED,Player-3,nil,0,0,Player-0,nil,0,0,118699,\"Fear\",32,DEBUFF",
            ) + &at_ms(
                4000,
                "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-2,nil,0,0,408,\"Kidney Shot\",1,DEBUFF",
            ) + &at_ms(
                6000,
                "SPELL_AURA_REMOVED,Player-3,nil,0,0,Player-0,nil,0,0,118699,\"Fear\",32,DEBUFF",
            ) + &at_ms(
                8500,
                "SPELL_AURA_REMOVED,Player-1,nil,0,0,Player-2,nil,0,0,408,\"Kidney Shot\",1,DEBUFF",
            ) + &end_match(20, 0);
        let r_haven = run_round(&haven_cc);
        let s_haven = r_haven
            .slips
            .iter()
            .find(|s| s.rule == "clr.haven")
            .expect("clr.haven should fire with 2.5 s free+ready");
        assert!(
            s_haven.fact.contains("2.5 s") && !s_haven.fact.contains("4.5 s"),
            "clr.haven must quote actual free+ready duration (2.5 s), got: {}",
            s_haven.fact
        );
    }

    #[test]
    fn p1_10_non_english_dispel_and_sanctuary_cast_failed_suppress_slips() {
        // 1. German client Purify (527) SPELL_CAST_FAILED with non-English LoS text suppresses clr.linger.
        let disc = arena([(256, "", ""), (64, "", ""), (71, "", ""), (265, "", "")]);
        let german_dispel_fail = disc
            + &at_ms(
                4000,
                "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-2,nil,0,0,118,\"Verwandlung\",64,DEBUFF",
            )
            + &at_ms(
                5500,
                "SPELL_CAST_FAILED,Player-0,nil,0x511,0,0000,nil,0,0,527,\"Läutern\",2,\"Ziel nicht im Sichtfeld\"",
            )
            + &at_ms(
                9000,
                "SPELL_AURA_REMOVED,Player-1,nil,0,0,Player-2,nil,0,0,118,\"Verwandlung\",64,DEBUFF",
            )
            + &end_match(20, 0);
        let r_dispel = run_round(&german_dispel_fail);
        assert!(
            !r_dispel.slips.iter().any(|s| s.rule == "clr.linger"),
            "non-English SPELL_CAST_FAILED of dispel spell ID must suppress clr.linger: {:?}",
            r_dispel.slips
        );

        // 2. French client Blessing of Sanctuary (210256) SPELL_CAST_FAILED suppresses clr.haven.
        let ret = arena([
            (70, "", "0,210256"),
            (261, "", ""),
            (256, "", ""),
            (267, "", ""),
        ]);
        let french_haven_fail = ret
            + &at_ms(
                4000,
                "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-2,nil,0,0,408,\"Aiguillon perfide\",1,DEBUFF",
            )
            + &at_ms(
                5000,
                "SPELL_CAST_FAILED,Player-0,nil,0x511,0,0000,nil,0,0,210256,\"Bénédiction de sanctuaire\",2,\"La cible n'est pas dans le champ de vision\"",
            )
            + &at_ms(
                8500,
                "SPELL_AURA_REMOVED,Player-1,nil,0,0,Player-2,nil,0,0,408,\"Aiguillon perfide\",1,DEBUFF",
            )
            + &end_match(20, 0);
        let r_haven = run_round(&french_haven_fail);
        assert!(
            !r_haven.slips.iter().any(|s| s.rule == "clr.haven"),
            "non-English SPELL_CAST_FAILED of Sanctuary spell ID must suppress clr.haven: {:?}",
            r_haven.slips
        );
    }

    #[test]
    fn t02_ctl_empty_failed_cast_window_avoid_casts_grounding_4500_and_low_opportunity() {
        let base = arena([(70, "", ""), (264, "", ""), (256, "", ""), (71, "", "")]);

        // 1. Plain ctl.empty emits Opportunity + Low confidence + non-empty tip.
        let plain = base.clone()
            + &at_ms(
                5000,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-1,nil,0,0,853,\"Hammer of Justice\",2",
            )
            + &end_match(20, 0);
        let r_plain = run_round(&plain);
        let sl = r_plain
            .slips
            .iter()
            .find(|s| s.rule == "ctl.empty")
            .unwrap();
        assert_eq!(sl.impact, crate::MistakeImpact::Opportunity);
        assert_eq!(sl.confidence, "Low");
        assert!(!sl.tip.trim().is_empty());

        // 2. Same-spell SPELL_CAST_FAILED inside [e.at - 250, e.at] suppresses (locale-independent).
        let prior_fail = base.clone()
            + &at_ms(
                4800,
                "SPELL_CAST_FAILED,Player-0,nil,0x511,0,0000,nil,0,0,853,\"Hammer der Gerechtigkeit\",2,\"Ziel nicht im Sichtfeld\"",
            )
            + &at_ms(
                5000,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-1,nil,0,0,853,\"Hammer of Justice\",2",
            )
            + &end_match(20, 0);
        assert!(
            run_round(&prior_fail)
                .slips
                .iter()
                .all(|s| s.rule != "ctl.empty"),
            "failed cast inside [e.at - 250, e.at] must suppress ctl.empty"
        );

        // 3. Post-success SPELL_CAST_FAILED (button mash at e.at + 50) must NOT suppress (MN-N1).
        let post_fail = base.clone()
            + &at_ms(
                5000,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-1,nil,0,0,853,\"Hammer of Justice\",2",
            )
            + &at_ms(
                5050,
                "SPELL_CAST_FAILED,Player-0,nil,0x511,0,0000,nil,0,0,853,\"Hammer of Justice\",2,\"Not yet recovered\"",
            )
            + &end_match(20, 0);
        assert!(
            run_round(&post_fail)
                .slips
                .iter()
                .any(|s| s.rule == "ctl.empty"),
            "post-success SPELL_CAST_FAILED must NOT suppress ctl.empty"
        );

        // 4. All 6 drop-target/phase-avoid enemy casts suppress ctl.empty.
        for (avoid_id, name) in [
            (1856u32, "Vanish"),
            (58984, "Shadowmeld"),
            (5384, "Feign Death"),
            (586, "Fade"),
            (1953, "Blink"),
            (212653, "Shimmer"),
        ] {
            let avoid = base.clone()
                + &at_ms(
                    5000,
                    "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-1,nil,0,0,853,\"Hammer of Justice\",2",
                )
                + &at_ms(
                    5100,
                    &format!(
                        "SPELL_CAST_SUCCESS,Player-1,nil,0,0,Player-1,nil,0,0,{avoid_id},\"{name}\",1"
                    ),
                )
                + &end_match(20, 0);
            assert!(
                run_round(&avoid)
                    .slips
                    .iter()
                    .all(|s| s.rule != "ctl.empty"),
                "{name} ({avoid_id}) must suppress ctl.empty"
            );
        }

        // 5. Grounding Totem 4,500 ms window suppresses at +4,400 ms and fires at +5,000 ms.
        let grounded_4400 = base.clone()
            + &at_ms(
                1000,
                "SPELL_CAST_SUCCESS,Player-1,nil,0,0,Player-1,nil,0,0,204336,\"Grounding Totem\",8",
            )
            + &at_ms(
                5400,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-1,nil,0,0,853,\"Hammer of Justice\",2",
            )
            + &end_match(20, 0);
        assert!(
            run_round(&grounded_4400)
                .slips
                .iter()
                .all(|s| s.rule != "ctl.empty")
        );
        let grounded_6000 = base
            + &at_ms(
                1000,
                "SPELL_CAST_SUCCESS,Player-1,nil,0,0,Player-1,nil,0,0,204336,\"Grounding Totem\",8",
            )
            + &at_ms(
                6000,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-1,nil,0,0,853,\"Hammer of Justice\",2",
            )
            + &end_match(20, 0);
        assert!(
            run_round(&grounded_6000)
                .slips
                .iter()
                .any(|s| s.rule == "ctl.empty")
        );
    }

    #[test]
    fn t02_clr_linger_pressure_gate_downgrades_calm_and_missing_hp_holds() {
        let base = arena([(256, "", ""), (64, "", ""), (71, "", ""), (265, "", "")]);

        // 1. Missing HP and no enemy burst -> Opportunity + Low confidence.
        let calm_missing_hp = base.clone()
            + &at_ms(
                4000,
                "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-2,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &at_ms(
                8000,
                "SPELL_AURA_REMOVED,Player-1,nil,0,0,Player-2,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &end_match(20, 0);
        let r_calm = run_round(&calm_missing_hp);
        let s_calm = r_calm
            .slips
            .iter()
            .find(|s| s.rule == "clr.linger")
            .unwrap();
        assert_eq!(s_calm.impact, crate::MistakeImpact::Opportunity);
        assert_eq!(s_calm.confidence, "Low");
        assert!(s_calm.tip.contains("estimated ready"));

        // 2. All living allies >= 75% HP and no enemy burst -> Opportunity + Low confidence.
        let calm_high_hp = base.clone()
            + &hp_sample(5000, 0, 900, 1000)
            + &hp_sample(5000, 2, 850, 1000)
            + &at_ms(
                4000,
                "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-2,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &at_ms(
                8000,
                "SPELL_AURA_REMOVED,Player-1,nil,0,0,Player-2,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &end_match(20, 0);
        let r_high = run_round(&calm_high_hp);
        let s_high = r_high
            .slips
            .iter()
            .find(|s| s.rule == "clr.linger")
            .unwrap();
        assert_eq!(s_high.impact, crate::MistakeImpact::Opportunity);
        assert_eq!(s_high.confidence, "Low");

        // 3. Living ally drops below 75% HP during CC -> keeps High + Medium confidence for healer.
        let low_hp = base
            + &hp_sample(5500, 2, 600, 1000)
            + &at_ms(
                4000,
                "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-2,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &at_ms(
                8000,
                "SPELL_AURA_REMOVED,Player-1,nil,0,0,Player-2,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &end_match(20, 0);
        let r_low = run_round(&low_hp);
        let s_low = r_low.slips.iter().find(|s| s.rule == "clr.linger").unwrap();
        assert_eq!(s_low.impact, crate::MistakeImpact::High);
        assert_eq!(s_low.confidence, "Medium");
    }

    #[test]
    fn t02_ctl_stacked_reconciliation_overwrite_exclusion_cc_margin_and_cp_stuns() {
        let base = arena([(261, "", ""), (257, "", ""), (65, "", ""), (71, "", "")]);

        // 1. Natural early removal (< 1,500 ms after overlap, > 50 ms from overlap) suppresses.
        let natural_early = base.clone()
            + &at_ms(
                4000,
                "SPELL_AURA_APPLIED,Player-2,nil,0,0,Player-1,nil,0,0,853,\"Hammer of Justice\",2,DEBUFF",
            )
            + &at_ms(
                5500,
                "SPELL_AURA_APPLIED,Player-0,nil,0,0,Player-1,nil,0,0,1833,\"Cheap Shot\",1,DEBUFF",
            )
            + &at_ms(
                6800,
                "SPELL_AURA_REMOVED,Player-2,nil,0,0,Player-1,nil,0,0,853,\"Hammer of Justice\",2,DEBUFF",
            )
            + &at_ms(
                9500,
                "SPELL_AURA_REMOVED,Player-0,nil,0,0,Player-1,nil,0,0,1833,\"Cheap Shot\",1,DEBUFF",
            )
            + &end_match(20, 0);
        assert!(
            run_round(&natural_early)
                .slips
                .iter()
                .all(|s| s.rule != "ctl.stacked"),
            "natural removal 1.3s after overlap must suppress"
        );

        // 2. Overwrite-instant removal (<= 50 ms of ov.at_ms) is excluded from natural early end
        // so an unconfirmed 5 s HoJ overlapped at +1.5 s (effective 4.0 s -> 2.5 s left) still fires (MN-N2).
        let overwrite_instant = base.clone()
            + &at_ms(
                4000,
                "SPELL_AURA_APPLIED,Player-2,nil,0,0,Player-1,nil,0,0,853,\"Hammer of Justice\",2,DEBUFF",
            )
            + &at_ms(
                5500,
                "SPELL_AURA_APPLIED,Player-0,nil,0,0,Player-1,nil,0,0,1833,\"Cheap Shot\",1,DEBUFF",
            )
            + &at_ms(
                5520,
                "SPELL_AURA_REMOVED,Player-2,nil,0,0,Player-1,nil,0,0,853,\"Hammer of Justice\",2,DEBUFF",
            )
            + &at_ms(
                9500,
                "SPELL_AURA_REMOVED,Player-0,nil,0,0,Player-1,nil,0,0,1833,\"Cheap Shot\",1,DEBUFF",
            )
            + &end_match(20, 0);
        assert!(
            run_round(&overwrite_instant)
                .slips
                .iter()
                .any(|s| s.rule == "ctl.stacked"),
            "overwrite-instant removal (<= 50 ms) must not falsely suppress ctl.stacked"
        );

        // 3. Unconfirmed 0.80 CC-reduction safety margin: HoJ (max 5000 -> effective 4000 -> end 8000)
        // overlapped at 6600 (raw 2400 left, effective 1400 < 1500) -> suppressed!
        let cc_margin = base.clone()
            + &at_ms(
                4000,
                "SPELL_AURA_APPLIED,Player-2,nil,0,0,Player-1,nil,0,0,853,\"Hammer of Justice\",2,DEBUFF",
            )
            + &at_ms(
                6600,
                "SPELL_AURA_APPLIED,Player-0,nil,0,0,Player-1,nil,0,0,1833,\"Cheap Shot\",1,DEBUFF",
            )
            + &at_ms(
                6610,
                "SPELL_AURA_REMOVED,Player-2,nil,0,0,Player-1,nil,0,0,853,\"Hammer of Justice\",2,DEBUFF",
            )
            + &at_ms(
                9500,
                "SPELL_AURA_REMOVED,Player-0,nil,0,0,Player-1,nil,0,0,1833,\"Cheap Shot\",1,DEBUFF",
            )
            + &end_match(20, 0);
        assert!(
            run_round(&cc_margin)
                .slips
                .iter()
                .all(|s| s.rule != "ctl.stacked"),
            "0.80 CC-reduction margin must suppress unconfirmed overlap with 1.4 s effective left"
        );

        // 4. Unconfirmed variable combo-point Kidney Shot (408) overlapped at >= 2,000 ms elapsed -> suppressed.
        let cp_kidney = base.clone()
            + &at_ms(
                4000,
                "SPELL_AURA_APPLIED,Player-2,nil,0,0,Player-1,nil,0,0,408,\"Kidney Shot\",1,DEBUFF",
            )
            + &at_ms(
                6000,
                "SPELL_AURA_APPLIED,Player-0,nil,0,0,Player-1,nil,0,0,1833,\"Cheap Shot\",1,DEBUFF",
            )
            + &at_ms(
                6010,
                "SPELL_AURA_REMOVED,Player-2,nil,0,0,Player-1,nil,0,0,408,\"Kidney Shot\",1,DEBUFF",
            )
            + &at_ms(
                9500,
                "SPELL_AURA_REMOVED,Player-0,nil,0,0,Player-1,nil,0,0,1833,\"Cheap Shot\",1,DEBUFF",
            )
            + &end_match(20, 0);
        assert!(
            run_round(&cp_kidney)
                .slips
                .iter()
                .all(|s| s.rule != "ctl.stacked"),
            "unconfirmed Kidney Shot overlapped at >= 2s elapsed must be suppressed"
        );

        // 5. Unconfirmed Maim (203123) overlapped at >= 2,000 ms elapsed -> suppressed.
        let cp_maim =
            base + &at_ms(
                4000,
                "SPELL_AURA_APPLIED,Player-2,nil,0,0,Player-1,nil,0,0,203123,\"Maim\",1,DEBUFF",
            ) + &at_ms(
                6000,
                "SPELL_AURA_APPLIED,Player-0,nil,0,0,Player-1,nil,0,0,1833,\"Cheap Shot\",1,DEBUFF",
            ) + &at_ms(
                6010,
                "SPELL_AURA_REMOVED,Player-2,nil,0,0,Player-1,nil,0,0,203123,\"Maim\",1,DEBUFF",
            ) + &at_ms(
                9500,
                "SPELL_AURA_REMOVED,Player-0,nil,0,0,Player-1,nil,0,0,1833,\"Cheap Shot\",1,DEBUFF",
            ) + &end_match(20, 0);
        assert!(
            run_round(&cp_maim)
                .slips
                .iter()
                .all(|s| s.rule != "ctl.stacked"),
            "unconfirmed Maim overlapped at >= 2s elapsed must be suppressed"
        );
    }

    #[test]
    fn f2_option_b_held_trinket_personal_healer_and_gated_calm_trinket() {
        let arena_with_medallion = |players: [(u32, &str, &str); 4]| -> String {
            let mut log = line(0, HEADER) + &line(0, "ARENA_MATCH_START,1505,42,2v2,1");
            for (i, (spec_id, entries, pvp)) in players.iter().enumerate() {
                let pvp_list = if pvp.is_empty() { "0" } else { pvp };
                let gear = if i == 0 { "[(270605,639,())]" } else { "[]" };
                log += &line(
                    0,
                    &format!(
                        "COMBATANT_INFO,Player-{i},{},{}{spec_id},[{entries}],({pvp_list}),{gear}",
                        i % 2,
                        "0,".repeat(22)
                    ),
                );
            }
            log + &line(
                1,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,0000000000000000,nil,0x80000000,0x80000000,99,\"Test\",1",
            )
        };

        // 1. Personal death in stun (Kidney Shot) with Medallion + Aspect of the Turtle ready -> emits trk.held.
        let hunter_base = arena_with_medallion([
            (253, "", ""), // BM Hunter (baseline Aspect of the Turtle 186265, blocked by stun)
            (261, "", ""), // Sub Rogue
            (257, "", ""),
            (64, "", ""),
        ]);
        let died_in_stun = hunter_base.clone()
            + &at_ms(
                8_000,
                "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-0,nil,0,0,408,\"Kidney Shot\",1,DEBUFF",
            )
            + &hit(8, 0, 1)
            + &hit_dmg(10, 0, 1, 120_000, 10_000)
            + &died(10, 0)
            + &end_match(12, 1);
        let r_personal = run_round(&died_in_stun);
        let held = r_personal
            .slips
            .iter()
            .find(|s| s.rule == "trk.held")
            .expect(
                "expected trk.held when Hunter dies in Kidney Shot with Medallion + Turtle ready",
            );
        assert_eq!(held.impact, MistakeImpact::Critical);
        assert!(held.fact.contains("Kidney Shot"), "fact: {}", held.fact);
        assert!(
            held.fact.contains("Aspect of the Turtle"),
            "fact: {}",
            held.fact
        );

        // 2a. Personal death while NOT CC'd -> does NOT emit trk.held.
        let died_free = hunter_base.clone()
            + &hit(8, 0, 1)
            + &hit_dmg(10, 0, 1, 120_000, 10_000)
            + &died(10, 0)
            + &end_match(12, 1);
        assert!(
            run_round(&died_free)
                .slips
                .iter()
                .all(|s| s.rule != "trk.held"),
            "personal death while free must NOT emit trk.held"
        );

        // 2b. Personal death in stun with Medallion on CD -> does NOT emit trk.held.
        let medallion_on_cd = hunter_base
            + &at_ms(
                3_000,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,0000000000000000,nil,0x80000000,0x80000000,336126,\"Gladiator's Medallion\",1",
            )
            + &at_ms(
                8_000,
                "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-0,nil,0,0,408,\"Kidney Shot\",1,DEBUFF",
            )
            + &hit(8, 0, 1)
            + &hit_dmg(10, 0, 1, 120_000, 10_000)
            + &died(10, 0)
            + &end_match(12, 1);
        assert!(
            run_round(&medallion_on_cd)
                .slips
                .iter()
                .all(|s| s.rule != "trk.held"),
            "personal death with Medallion on CD must NOT emit trk.held"
        );

        // 3. Healer ally-death after >= 2.5 s blocking CC chain with Medallion + Guardian Spirit / Spirit of Redemption ready -> emits trk.held.
        let healer_base = arena_with_medallion([
            (257, "(1,103774,1),(2,103748,1)", "215982"), // Holy Priest w/ GS, Apotheosis, Spirit of the Redeemer
            (270, "", ""),                                // Enemy MW Monk
            (269, "", ""),                                // Ally WW Monk
            (62, "", ""),                                 // Enemy Arcane Mage
        ]);
        let ally_died_in_cc = healer_base.clone()
            + &at_ms(
                8_385,
                "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-0,nil,0,0,115078,\"Paralysis\",1,DEBUFF",
            )
            + &at_ms(
                10_973,
                "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-0,nil,0,0,198909,\"Song of Chi-Ji\",8,DEBUFF",
            )
            + &at_ms(
                11_486,
                "SPELL_AURA_REMOVED,Player-1,nil,0,0,Player-0,nil,0,0,115078,\"Paralysis\",1,DEBUFF",
            )
            + &at_ms(
                16_692,
                "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-0,nil,0,0,119381,\"Leg Sweep\",1,DEBUFF",
            )
            + &at_ms(
                17_009,
                "SPELL_AURA_REMOVED,Player-1,nil,0,0,Player-0,nil,0,0,198909,\"Song of Chi-Ji\",8,DEBUFF",
            )
            + &at_ms(
                17_008,
                "SPELL_DAMAGE,Player-1,nil,0,0,Player-2,nil,0,0,123,\"Crackling Jade Lightning\",8,80000,80000,-1,8",
            )
            + &at_ms(
                19_475,
                "SPELL_DAMAGE,Player-1,nil,0,0,Player-2,nil,0,0,123,\"Aspect of Harmony\",8,90000,90000,1446,8",
            )
            + &at_ms(
                19_475,
                "UNIT_DIED,0000000000000000,nil,0x80000000,0x80000000,Player-2,nil,0x512,0,0",
            )
            + &end_match(20, 1);
        let r_healer = run_round(&ally_died_in_cc);
        let h_held = r_healer
            .slips
            .iter()
            .find(|s| s.rule == "trk.held")
            .expect("expected trk.held on healer ally-death after 11.1 s CC chain");
        assert_eq!(h_held.impact, MistakeImpact::Critical);
        assert!(
            h_held
                .fact
                .contains("Paralysis -> Song of Chi-Ji -> Leg Sweep"),
            "fact: {}",
            h_held.fact
        );
        assert!(
            h_held.fact.contains("Guardian Spirit")
                && (h_held.fact.contains("Apotheosis")
                    || h_held.fact.contains("Spirit of Redemption")),
            "fact: {}",
            h_held.fact
        );

        // 4. Justified healer Medallion save during enemy burst + low ally HP, followed by CC 2 s later -> ZERO trinket mistakes!
        let justified_save = healer_base.clone()
            + &at_ms(
                19_000,
                "SPELL_CAST_SUCCESS,Player-3,nil,0,0,0000000000000000,nil,0x80000000,0x80000000,365350,\"Arcane Surge\",64",
            )
            + &at_ms(
                20_000,
                "SPELL_AURA_APPLIED,Player-3,nil,0,0,Player-0,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &hp_sample(20_500, 0, 95, 100)
            + &hp_sample(20_500, 2, 42, 100)
            + &at_ms(
                21_000,
                "SPELL_AURA_REMOVED,Player-3,nil,0,0,Player-0,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &at_ms(
                21_010,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,0000000000000000,nil,0x80000000,0x80000000,336126,\"Gladiator's Medallion\",1",
            )
            + &at_ms(
                23_000,
                "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-0,nil,0,0,115078,\"Paralysis\",1,DEBUFF",
            )
            + &at_ms(
                24_500,
                "SPELL_AURA_REMOVED,Player-1,nil,0,0,Player-0,nil,0,0,115078,\"Paralysis\",1,DEBUFF",
            )
            + &end_match(40, 0);
        let r_just = run_round(&justified_save);
        let just_mistakes = crate::round_mistakes(&r_just, false);
        assert!(
            just_mistakes
                .iter()
                .all(|m| m.category != MistakeCategory::Trinket),
            "justified healer Medallion save during burst/low ally HP must emit ZERO trinket mistakes: {just_mistakes:?}"
        );

        // 5. Gated trk.calm fires ONLY on genuine calm/safe trinket wastes with explicit WHY copy.
        let calm_waste = healer_base
            + &at_ms(
                20_000,
                "SPELL_AURA_APPLIED,Player-3,nil,0,0,Player-0,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &hp_sample(20_500, 0, 96, 100)
            + &hp_sample(20_500, 2, 92, 100)
            + &hp_sample(20_500, 1, 95, 100)
            + &hp_sample(20_500, 3, 98, 100)
            + &at_ms(
                21_000,
                "SPELL_AURA_REMOVED,Player-3,nil,0,0,Player-0,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &at_ms(
                21_010,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,0000000000000000,nil,0x80000000,0x80000000,336126,\"Gladiator's Medallion\",1",
            )
            + &hp_sample(23_000, 0, 94, 100)
            + &hp_sample(23_000, 2, 90, 100)
            + &end_match(40, 0);
        let r_calm = run_round(&calm_waste);
        let calm = r_calm
            .slips
            .iter()
            .find(|s| s.rule == "trk.calm")
            .expect("genuine calm trinket waste must emit trk.calm");
        assert!(
            calm.fact.contains("lowest ally 92% HP")
                && calm.fact.contains("no enemy burst active")
                && calm.fact.contains("below 50%"),
            "trk.calm fact must explain WHY holding was safe: {}",
            calm.fact
        );
        assert!(
            calm.tip.contains("Holding Medallion was safe here"),
            "trk.calm tip must explain WHY holding was safe: {}",
            calm.tip
        );
    }

    #[test]
    fn f6_cd_shelf_says_before_first_use_when_used_once_late() {
        let log = arena([
            (257, "(1,103851,1),(2,103860,1)", ""), // Psychic Scream 30 s CD
            (260, "", ""),
            (254, "", ""),
            (260, "", ""),
        ]) + &hit(5, 1, 2)
            + &at_ms(
                85_000,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,0000000000000000,nil,0x80000000,0x80000000,8122,\"Psychic Scream\",32",
            )
            + &end_match(95, 0);
        let r = run_round(&log);
        let shelf = r
            .slips
            .iter()
            .find(|s| s.rule == "cd.shelf")
            .expect("expected cd.shelf for late first Psychic Scream");
        assert!(
            shelf.fact.contains("before first use"),
            "uses == 1 late cast must say 'before first use': {}",
            shelf.fact
        );
        assert!(
            !shelf.fact.contains("between uses"),
            "uses == 1 must NOT say 'between uses': {}",
            shelf.fact
        );
    }

    #[test]
    fn f2_f6_trk_held_boundaries_non_healer_calm_enemy_hp_and_silence_immunity() {
        let arena_with_medallion = |players: [(u32, &str, &str); 4]| -> String {
            let mut log = line(0, HEADER) + &line(0, "ARENA_MATCH_START,1505,42,2v2,1");
            for (i, (spec_id, entries, pvp)) in players.iter().enumerate() {
                let pvp_list = if pvp.is_empty() { "0" } else { pvp };
                let gear = if i == 0 { "[(270605,639,())]" } else { "[]" };
                log += &line(
                    0,
                    &format!(
                        "COMBATANT_INFO,Player-{i},{},{}{spec_id},[{entries}],({pvp_list}),{gear}",
                        i % 2,
                        "0,".repeat(22)
                    ),
                );
            }
            log + &line(
                1,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,0000000000000000,nil,0x80000000,0x80000000,99,\"Test\",1",
            )
        };

        // --- F2: Personal death CC reaction boundary (749 ms -> NO trk.held; 750 ms -> EMITS trk.held) ---
        let hunter = arena_with_medallion([
            (253, "", ""), // BM Hunter (Turtle blocked by stun)
            (261, "", ""),
            (257, "", ""),
            (64, "", ""),
        ]);
        let personal_with_stun_at = |stun_at_ms: u32| {
            hunter.clone()
                + &hit(8, 0, 1) // establishes >= 750 ms pressure before 10_000 ms lethal hit
                + &at_ms(
                    stun_at_ms,
                    "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-0,nil,0,0,408,\"Kidney Shot\",1,DEBUFF",
                )
                + &hit_dmg(10, 0, 1, 120_000, 10_000)
                + &died(10, 0)
                + &end_match(12, 1)
        };
        assert!(
            run_round(&personal_with_stun_at(9_251))
                .slips
                .iter()
                .all(|s| s.rule != "trk.held"),
            "F2: stun landing 749 ms before lethal hit must NOT emit trk.held"
        );
        assert!(
            run_round(&personal_with_stun_at(9_250))
                .slips
                .iter()
                .any(|s| s.rule == "trk.held"),
            "F2: stun landing 750 ms before lethal hit MUST emit trk.held"
        );

        // --- F6 #2: Healer ally-death CC chain threshold (2499 ms -> NO trk.held; 2500 ms -> EMITS trk.held) ---
        let holy = arena_with_medallion([
            (257, "(1,103774,1),(2,103748,1)", "215982"),
            (270, "", ""),
            (269, "", ""),
            (62, "", ""),
        ]);
        let healer_with_cc_at = |cc_start_ms: u32| {
            holy.clone()
                + &at_ms(
                    cc_start_ms,
                    "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-0,nil,0,0,115078,\"Paralysis\",1,DEBUFF",
                )
                + &at_ms(
                    8_000,
                    "SPELL_DAMAGE,Player-1,nil,0,0,Player-2,nil,0,0,123,\"Kick\",1,80000,80000,-1,1",
                )
                + &at_ms(
                    10_000,
                    "SPELL_DAMAGE,Player-1,nil,0,0,Player-2,nil,0,0,123,\"Strike\",1,90000,90000,5000,1",
                )
                + &at_ms(
                    10_000,
                    "UNIT_DIED,0000000000000000,nil,0x80000000,0x80000000,Player-2,nil,0x512,0,0",
                )
                + &end_match(12, 1)
        };
        assert!(
            run_round(&healer_with_cc_at(7_501))
                .slips
                .iter()
                .all(|s| s.rule != "trk.held"),
            "F6 #2: 2499 ms blocking CC on healer must NOT emit trk.held"
        );
        assert!(
            run_round(&healer_with_cc_at(7_500))
                .slips
                .iter()
                .any(|s| s.rule == "trk.held"),
            "F6 #2: 2500 ms blocking CC on healer MUST emit trk.held"
        );

        // --- F6 #3: Non-healer (Ret Paladin with D3 BoP + Medallion) sitting 4 s CC when ally dies -> NO trk.held ---
        let ret = arena_with_medallion([
            (70, "(1,102604,1)", ""), // Ret Paladin with Blessing of Protection (D3)
            (270, "", ""),
            (269, "", ""),
            (62, "", ""),
        ]);
        let ret_ally_death = ret
            + &at_ms(
                6_000,
                "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-0,nil,0,0,115078,\"Paralysis\",1,DEBUFF",
            )
            + &at_ms(
                8_000,
                "SPELL_DAMAGE,Player-1,nil,0,0,Player-2,nil,0,0,123,\"Kick\",1,80000,80000,-1,1",
            )
            + &at_ms(
                10_000,
                "SPELL_DAMAGE,Player-1,nil,0,0,Player-2,nil,0,0,123,\"Strike\",1,90000,90000,5000,1",
            )
            + &at_ms(
                10_000,
                "UNIT_DIED,0000000000000000,nil,0x80000000,0x80000000,Player-2,nil,0x512,0,0",
            )
            + &end_match(12, 1);
        assert!(
            run_round(&ret_ally_death)
                .slips
                .iter()
                .all(|s| s.rule != "trk.held"),
            "F6 #3: non-healer sitting CC during ally death must NOT emit trk.held"
        );

        // --- F6 #4: trk.calm enemy < 60% HP boundary (59% -> suppressed; 60% -> emits trk.calm) ---
        let calm_with_enemy_hp = |enemy_hp: u32| {
            holy.clone()
                + &at_ms(
                    20_000,
                    "SPELL_AURA_APPLIED,Player-3,nil,0,0,Player-0,nil,0,0,118,\"Polymorph\",64,DEBUFF",
                )
                + &hp_sample(20_500, 0, 96, 100)
                + &hp_sample(20_500, 2, 92, 100)
                + &hp_sample(20_500, 1, enemy_hp, 100)
                + &hp_sample(20_500, 3, 98, 100)
                + &at_ms(
                    21_000,
                    "SPELL_AURA_REMOVED,Player-3,nil,0,0,Player-0,nil,0,0,118,\"Polymorph\",64,DEBUFF",
                )
                + &at_ms(
                    21_010,
                    "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,0000000000000000,nil,0x80000000,0x80000000,336126,\"Gladiator's Medallion\",1",
                )
                + &hp_sample(23_000, 0, 94, 100)
                + &hp_sample(23_000, 2, 90, 100)
                + &end_match(40, 0)
        };
        assert!(
            run_round(&calm_with_enemy_hp(59))
                .slips
                .iter()
                .all(|s| s.rule != "trk.calm"),
            "F6 #4: enemy at 59% HP (< 60%) must suppress trk.calm as offensive/tempo trinket"
        );
        assert!(
            run_round(&calm_with_enemy_hp(60))
                .slips
                .iter()
                .any(|s| s.rule == "trk.calm"),
            "F6 #4: enemy at 60% HP (>= 60%) must emit trk.calm"
        );

        // --- F6 #8 (end-to-end slip): Sanctified Ground (289655) suppresses Silence ctl.walled
        //     without suppressing Polymorph ctl.walled ---
        let spriest = arena([(258, "", ""), (257, "", ""), (64, "", ""), (70, "", "")]);
        let walled_silence_into_sg = spriest.clone()
            + &at_ms(
                2_000,
                "SPELL_AURA_APPLIED,Player-0,nil,0,0,Player-1,nil,0,0,15487,\"Silence\",32,DEBUFF",
            )
            + &at_ms(
                6_000,
                "SPELL_AURA_REMOVED,Player-0,nil,0,0,Player-1,nil,0,0,15487,\"Silence\",32,DEBUFF",
            )
            + &at_ms(
                7_000,
                "SPELL_AURA_APPLIED,Player-0,nil,0,0,Player-1,nil,0,0,15487,\"Silence\",32,DEBUFF",
            )
            + &at_ms(
                9_000,
                "SPELL_AURA_REMOVED,Player-0,nil,0,0,Player-1,nil,0,0,15487,\"Silence\",32,DEBUFF",
            )
            + &at_ms(
                10_000,
                "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-1,nil,0,0,289655,\"Sanctified Ground\",2,BUFF",
            )
            + &missed(11_000, 0, 1, 15487, "Silence", 32, "IMMUNE")
            + &end_match(20, 0);
        assert!(
            run_round(&walled_silence_into_sg)
                .slips
                .iter()
                .all(|s| s.rule != "ctl.walled"),
            "F6 #8: Sanctified Ground (289655) must suppress ctl.walled on Silence"
        );

        let mage = arena([(64, "", ""), (257, "", ""), (258, "", ""), (70, "", "")]);
        let walled_poly_into_sg = mage
            + &at_ms(
                2_000,
                "SPELL_AURA_APPLIED,Player-0,nil,0,0,Player-1,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &at_ms(
                8_000,
                "SPELL_AURA_REMOVED,Player-0,nil,0,0,Player-1,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &at_ms(
                9_000,
                "SPELL_AURA_APPLIED,Player-0,nil,0,0,Player-1,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &at_ms(
                12_000,
                "SPELL_AURA_REMOVED,Player-0,nil,0,0,Player-1,nil,0,0,118,\"Polymorph\",64,DEBUFF",
            )
            + &at_ms(
                12_500,
                "SPELL_AURA_APPLIED,Player-1,nil,0,0,Player-1,nil,0,0,289655,\"Sanctified Ground\",2,BUFF",
            )
            + &missed(13_000, 0, 1, 118, "Polymorph", 64, "IMMUNE")
            + &end_match(20, 0);
        assert!(
            run_round(&walled_poly_into_sg)
                .slips
                .iter()
                .any(|s| s.rule == "ctl.walled"),
            "F6 #8: Sanctified Ground (289655) must NOT suppress ctl.walled on Polymorph"
        );
    }
}
