//! Mage (Arcane 62, Fire 63, Frost 64).
//!
//! Retail Midnight 12.1.7 spells, talent entry gates, cooldown modifiers, D1/D2 death saves,
//! and class-specific unit tests verified against 12.1.5/12.1.7 talent trees, DB2 tables,
//! `death-v1.json`, and archived 12.1.7 arena combat logs.

use super::{
    ClassAuras, ClassDef, ClassId, CooldownModifier, DeathSave, SpecDef, SpecRole, SpellCategory,
    SpellDef, SpellRequires,
};
use crate::DeathRule;

const ALL_MAGE: &[u32] = &[62, 63, 64];

pub const SPECS: &[SpecDef] = &[
    SpecDef {
        id: 62,
        class: ClassId::Mage,
        class_name: "Mage",
        name: "Arcane",
        role: SpecRole::RangedDps,
        i6_core_controls: &["Dragon's Breath", "Ring of Frost", "Frost Nova"],
    },
    SpecDef {
        id: 63,
        class: ClassId::Mage,
        class_name: "Mage",
        name: "Fire",
        role: SpecRole::RangedDps,
        i6_core_controls: &["Dragon's Breath", "Ring of Frost", "Frost Nova"],
    },
    SpecDef {
        id: 64,
        class: ClassId::Mage,
        class_name: "Mage",
        name: "Frost",
        role: SpecRole::RangedDps,
        i6_core_controls: &["Dragon's Breath", "Ring of Frost", "Frost Nova"],
    },
];

pub const SPELLS: &[SpellDef] = &[
    // --- Kick ---
    SpellDef {
        specs: ALL_MAGE,
        id: 2139,
        name: "Counterspell",
        category: SpellCategory::Kick,
        cd_ms: 25_000,
        range: 40,
        requires: SpellRequires::Base,
        modifiers: &[CooldownModifier {
            entries: &[80161], // Quick Witted (-5 s)
            delta_ms: -5_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    // --- Controls ---
    SpellDef {
        specs: ALL_MAGE,
        id: 118,
        name: "Polymorph",
        category: SpellCategory::Control,
        cd_ms: 0,
        requires: SpellRequires::Base,
        cast_aliases: &[
            28271, 28272, 61025, 61305, 61721, 61780, 126819, 161353, 161354, 161355, 161372,
            277787, 277792, 321395, 391622, 460392, 460396,
        ],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_MAGE,
        id: 31661,
        name: "Dragon's Breath",
        category: SpellCategory::Control,
        cd_ms: 45_000,
        requires: SpellRequires::Entry,
        entries: &[125819],
        priority: 2,
        modifiers: &[CooldownModifier {
            entries: &[80189], // Time Manipulation (-5 s)
            delta_ms: -5_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_MAGE,
        id: 113724,
        name: "Ring of Frost",
        category: SpellCategory::Control,
        cd_ms: 45_000,
        requires: SpellRequires::Entry,
        entries: &[80144],
        priority: 2,
        aura_ids: &[82691],
        modifiers: &[CooldownModifier {
            entries: &[80189], // Time Manipulation (-5 s)
            delta_ms: -5_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_MAGE,
        id: 122,
        name: "Frost Nova",
        category: SpellCategory::Control,
        cd_ms: 30_000,
        requires: SpellRequires::Base,
        priority: 2,
        modifiers: &[
            CooldownModifier {
                entries: &[136466], // Ice Ward (+1 charge)
                extra_charges: 1,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                entries: &[80189], // Time Manipulation (-5 s)
                delta_ms: -5_000,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_MAGE,
        id: 157997,
        name: "Ice Nova",
        category: SpellCategory::Control,
        cd_ms: 25_000,
        requires: SpellRequires::Entry,
        entries: &[134199],
        modifiers: &[CooldownModifier {
            entries: &[80189], // Time Manipulation (-5 s)
            delta_ms: -5_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_MAGE,
        id: 157980,
        name: "Supernova",
        category: SpellCategory::Control,
        cd_ms: 45_000,
        requires: SpellRequires::Entry,
        entries: &[125818],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_MAGE,
        id: 383121,
        name: "Mass Polymorph",
        category: SpellCategory::Control,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[134198],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_MAGE,
        id: 120,
        name: "Cone of Cold",
        category: SpellCategory::Control,
        cd_ms: 25_000,
        requires: SpellRequires::Base,
        situational: true,
        aura_ids: &[386770],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_MAGE,
        id: 353082,
        name: "Ring of Fire",
        category: SpellCategory::Control,
        cd_ms: 45_000,
        requires: SpellRequires::Pvp,
        priority: 2,
        aura_ids: &[353084],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[64],
        id: 389794,
        name: "Snowdrift",
        category: SpellCategory::Control,
        cd_ms: 45_000,
        requires: SpellRequires::Pvp,
        priority: 2,
        aura_ids: &[389831],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_MAGE,
        id: 352278,
        name: "Ice Wall",
        category: SpellCategory::Control,
        cd_ms: 90_000,
        requires: SpellRequires::Pvp,
        situational: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_MAGE,
        id: 30449,
        name: "Spellsteal",
        category: SpellCategory::Control,
        cd_ms: 0,
        requires: SpellRequires::Entry,
        entries: &[80140],
        pvp_also: &[198100], // Kleptomania
        situational: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_MAGE,
        id: 475,
        name: "Remove Curse",
        category: SpellCategory::Control,
        cd_ms: 8_000,
        requires: SpellRequires::Entry,
        entries: &[80175],
        situational: true,
        modifiers: &[CooldownModifier {
            entries: &[136576], // Improved Remove Curse (+20 s)
            delta_ms: 20_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    // --- Defensives ---
    SpellDef {
        specs: ALL_MAGE,
        id: 45438,
        name: "Ice Block",
        category: SpellCategory::Defense,
        cd_ms: 240_000,
        requires: SpellRequires::Entry,
        entries: &[80181],
        replaced_by: &[80141], // Ice Cold
        modifiers: &[
            CooldownModifier {
                entries: &[80142], // Permafrost Bauble (-30 s)
                delta_ms: -30_000,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                entries: &[80182], // Winter's Protection (-30 s)
                delta_ms: -30_000,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                entries: &[134180], // Glacial Bulwark (-30 s, +1 charge)
                delta_ms: -30_000,
                extra_charges: 1,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_MAGE,
        id: 414658,
        name: "Ice Cold",
        category: SpellCategory::Defense,
        cd_ms: 240_000,
        requires: SpellRequires::Entry,
        entries: &[80141],
        modifiers: &[
            CooldownModifier {
                entries: &[80142],
                delta_ms: -30_000,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                entries: &[80182],
                delta_ms: -30_000,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                entries: &[134180],
                delta_ms: -30_000,
                extra_charges: 1,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[64],
        id: 235219,
        name: "Cold Snap",
        category: SpellCategory::Defense,
        cd_ms: 300_000,
        requires: SpellRequires::Entry,
        entries: &[134181],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_MAGE,
        id: 342245,
        name: "Alter Time",
        category: SpellCategory::Defense,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[80174],
        aura_ids: &[342246],
        modifiers: &[
            CooldownModifier {
                entries: &[80159], // Master of Time (-5 s)
                delta_ms: -5_000,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                entries: &[135598], // Time Twist (-10 s)
                delta_ms: -10_000,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_MAGE,
        id: 110959,
        name: "Greater Invisibility",
        category: SpellCategory::Defense,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[115877],
        aura_ids: &[110960],
        modifiers: &[CooldownModifier {
            entries: &[134189], // Master of Escape (-60 s)
            delta_ms: -60_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_MAGE,
        id: 414664,
        name: "Mass Invisibility",
        category: SpellCategory::Defense,
        cd_ms: 300_000,
        requires: SpellRequires::Entry,
        entries: &[115878],
        situational: true,
        modifiers: &[CooldownModifier {
            pvp: Some(415945), // Improved Mass Invisibility (-180 s)
            delta_ms: -180_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_MAGE,
        id: 55342,
        name: "Mirror Image",
        category: SpellCategory::Defense,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[80183],
        modifiers: &[CooldownModifier {
            entries: &[134192], // Improved Conjuration (-30 s)
            delta_ms: -30_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[62],
        id: 235450,
        name: "Prismatic Barrier",
        category: SpellCategory::Defense,
        cd_ms: 25_000,
        requires: SpellRequires::Base,
        modifiers: &[CooldownModifier {
            entries: &[134194], // Improved Prismatic Barrier (+1 charge)
            extra_charges: 1,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[63],
        id: 235313,
        name: "Blazing Barrier",
        category: SpellCategory::Defense,
        cd_ms: 25_000,
        requires: SpellRequires::Base,
        modifiers: &[CooldownModifier {
            entries: &[134186], // Improved Blazing Barrier (+1 charge)
            extra_charges: 1,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[64],
        id: 11426,
        name: "Ice Barrier",
        category: SpellCategory::Defense,
        cd_ms: 25_000,
        requires: SpellRequires::Base,
        modifiers: &[CooldownModifier {
            entries: &[134185], // Improved Ice Barrier (+1 charge)
            extra_charges: 1,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    // --- Offense (Arcane 62) ---
    SpellDef {
        specs: &[62],
        id: 365350,
        name: "Arcane Surge",
        category: SpellCategory::Offense,
        cd_ms: 90_000,
        requires: SpellRequires::Entry,
        entries: &[126519],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[62],
        id: 321507,
        name: "Touch of the Magi",
        category: SpellCategory::Offense,
        cd_ms: 45_000,
        requires: SpellRequires::Entry,
        entries: &[126538],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[62],
        id: 153626,
        name: "Arcane Orb",
        category: SpellCategory::Offense,
        cd_ms: 20_000,
        requires: SpellRequires::Entry,
        entries: &[128689],
        modifiers: &[CooldownModifier {
            entries: &[126545], // Charged Orb (+1 charge)
            extra_charges: 1,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[62],
        id: 1241462,
        name: "Arcane Pulse",
        category: SpellCategory::Offense,
        cd_ms: 15_000,
        requires: SpellRequires::Entry,
        entries: &[126509],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[62],
        id: 205025,
        name: "Presence of Mind",
        category: SpellCategory::Offense,
        cd_ms: 45_000,
        requires: SpellRequires::Entry,
        entries: &[126530],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[62],
        id: 12051,
        name: "Evocation",
        category: SpellCategory::Offense,
        cd_ms: 45_000,
        requires: SpellRequires::Entry,
        entries: &[126524],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[62],
        id: 353128,
        name: "Arcanosphere",
        category: SpellCategory::Offense,
        cd_ms: 45_000,
        requires: SpellRequires::Pvp,
        ..SpellDef::DEFAULT
    },
    // --- Offense (Fire 63) ---
    SpellDef {
        specs: &[63],
        id: 190319,
        name: "Combustion",
        category: SpellCategory::Offense,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[124756],
        priority: 2,
        modifiers: &[CooldownModifier {
            entries: &[124789], // Kindling (-60 s)
            delta_ms: -60_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[63],
        id: 153561,
        name: "Meteor",
        category: SpellCategory::Offense,
        cd_ms: 45_000,
        requires: SpellRequires::Entry,
        entries: &[124786],
        priority: 2,
        modifiers: &[CooldownModifier {
            entries: &[135608], // Blast Zone (-15 s)
            delta_ms: -15_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[63],
        id: 108853,
        name: "Fire Blast",
        category: SpellCategory::Offense,
        cd_ms: 14_000,
        charges: 2,
        requires: SpellRequires::Entry,
        entries: &[124750],
        cast_aliases: &[319836],
        modifiers: &[
            CooldownModifier {
                entries: &[124771], // Flame On (-2 s, +1 charge)
                delta_ms: -2_000,
                extra_charges: 1,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                entries: &[124793], // Fervent Flickering (+1 charge)
                extra_charges: 1,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
    // --- Offense (Frost 64) ---
    SpellDef {
        specs: &[64],
        id: 84714,
        name: "Frozen Orb",
        category: SpellCategory::Offense,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[80242],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[64],
        id: 205021,
        name: "Ray of Frost",
        category: SpellCategory::Offense,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[80216],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[64],
        id: 1247777,
        name: "Comet Storm",
        category: SpellCategory::Offense,
        cd_ms: 30_000,
        requires: SpellRequires::Entry,
        entries: &[80251],
        conditional: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[64],
        id: 44614,
        name: "Flurry",
        category: SpellCategory::Offense,
        cd_ms: 30_000,
        charges: 2,
        requires: SpellRequires::Entry,
        entries: &[80243],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[64],
        id: 199786,
        name: "Glacial Spike",
        category: SpellCategory::Offense,
        cd_ms: 0,
        requires: SpellRequires::Entry,
        entries: &[136182], // Icicles
        conditional: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[64],
        id: 390612,
        name: "Frost Bomb",
        category: SpellCategory::Offense,
        cd_ms: 15_000,
        requires: SpellRequires::Pvp,
        ..SpellDef::DEFAULT
    },
    // --- Shared Situational Offense ---
    SpellDef {
        specs: ALL_MAGE,
        id: 80353,
        name: "Time Warp",
        category: SpellCategory::Offense,
        cd_ms: 300_000,
        requires: SpellRequires::Base,
        situational: true,
        ..SpellDef::DEFAULT
    },
    // --- Mobility ---
    SpellDef {
        specs: ALL_MAGE,
        id: 1953,
        name: "Blink",
        category: SpellCategory::Mobility,
        cd_ms: 15_000,
        requires: SpellRequires::Base,
        replaced_by: &[80163], // Shimmer
        modifiers: &[
            CooldownModifier {
                entries: &[80153], // Flow of Time (-3 s)
                delta_ms: -3_000,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                entries: &[134197], // Improved Blink (-2 s)
                delta_ms: -2_000,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                entries: &[126060], // Spatial Manipulation (+1 charge)
                extra_charges: 1,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_MAGE,
        id: 212653,
        name: "Shimmer",
        category: SpellCategory::Mobility,
        cd_ms: 25_000,
        charges: 2,
        requires: SpellRequires::Entry,
        entries: &[80163],
        modifiers: &[
            CooldownModifier {
                entries: &[80153], // Flow of Time (-3 s)
                delta_ms: -3_000,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                entries: &[134197], // Improved Blink (-2 s)
                delta_ms: -2_000,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
];

pub const DEATH_SAVES: &[DeathSave] = &[
    DeathSave {
        rule: DeathRule::D1,
        specs: ALL_MAGE,
        id: 45438,
        name: "Ice Block",
        cd_ms: 240_000,
        entries: &[80181],
        exclude: 80141,
        reset: 235219,
        lock: 41425,
        stunned: true,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D2,
        specs: ALL_MAGE,
        id: 414658,
        name: "Ice Cold",
        cd_ms: 240_000,
        entries: &[80141],
        reset: 235219,
        lock: 41425,
        reduction: 70,
        ..DeathSave::DEFAULT
    },
];

pub const CLASS: ClassDef = ClassDef {
    id: ClassId::Mage,
    name: "Mage",
    specs: SPECS,
    spells: SPELLS,
    death_saves: DEATH_SAVES,
    auras: ClassAuras::EMPTY,
    extra_findings: None,
};

#[cfg(test)]
mod tests {
    use super::super::test_helpers::*;
    use crate::DeathRule;

    #[test]
    fn ice_cold_replaces_ice_block_in_death_review_and_cooldowns() {
        let log = arena([
            (64, "(1,80181,1),(2,80141,1)", ""),
            (260, "", ""),
            (260, "", ""),
            (260, "", ""),
        ]);
        let r = run_round(&(log + &kill(0, 1)));
        assert!(
            r.death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D2 && d.spell_id == 414658)
        );
        assert!(r.death_findings.iter().all(|d| d.spell_id != 45438));
        assert!(r.cooldowns.iter().any(|c| c.id == 414658));
        assert!(r.cooldowns.iter().all(|c| c.id != 45438));
    }

    #[test]
    fn cold_snap_resets_ice_block_and_hypothermia_blocks_it() {
        let base = arena([
            (64, "(1,80181,1),(2,134181,1)", ""),
            (260, "", ""),
            (260, "", ""),
            (260, "", ""),
        ]);
        // Spent Ice Block without Cold Snap -> no D1 finding.
        let spent = run_round(&(base.clone() + &cast(2, 0, 45438) + &kill(0, 1)));
        assert!(spent.death_findings.iter().all(|d| d.spell_id != 45438));

        // Cold Snap resets Ice Block -> D1 finding fires again.
        let reset =
            run_round(&(base.clone() + &cast(2, 0, 45438) + &cast(4, 0, 235219) + &kill(0, 1)));
        assert!(
            reset
                .death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D1 && d.spell_id == 45438)
        );

        // Hypothermia lockout (41425) suppresses Ice Block even after Cold Snap.
        let locked = run_round(
            &(base
                + &cast(2, 0, 45438)
                + &cast(4, 0, 235219)
                + &aura_applied(5, 0, 0, 41425, "Hypothermia")
                + &kill(0, 1)),
        );
        assert!(locked.death_findings.iter().all(|d| d.spell_id != 45438));
    }

    #[test]
    fn counterspell_kick_landed_and_quick_witted_cooldown() {
        let log = arena([
            (63, "(1,80161,1)", ""),
            (267, "", ""),
            (256, "", ""),
            (257, "", ""),
        ]) + &cast_start(3, 1, 0, 5782, "Fear")
            + &cast_on(4, 0, 1, 2139, "Counterspell")
            + &interrupt(4, 0, 1, 2139, "Counterspell", 5782, "Fear");
        let r = run_round(&log);
        assert_eq!(r.kicks.len(), 1);
        assert!(r.kicks[0].landed);
        let cs = r.cooldowns.iter().find(|c| c.id == 2139).unwrap();
        assert_eq!(cs.cd_ms, 20_000);
        assert_eq!(cs.uses, 1);
    }

    #[test]
    fn unused_priority_control_flags_after_60s_and_situational_does_not() {
        // Arcane Mage with Dragon's Breath (125819) and Remove Curse (80175) in 75 s active combat.
        let log = arena([
            (62, "(1,125819,1),(2,80175,1)", ""),
            (260, "", ""),
            (260, "", ""),
            (260, "", ""),
        ]) + &hit(5, 1, 64)
            + &end_match(80, 0);
        let r = run_round(&log);
        assert!(
            r.findings
                .iter()
                .any(|f| f.fact.starts_with("No Frost Nova cast")
                    || f.fact.starts_with("No Dragon's Breath cast"))
        );
        assert!(
            r.findings
                .iter()
                .all(|f| !f.fact.contains("Remove Curse") && !f.fact.contains("Time Warp"))
        );
    }

    #[test]
    fn untalented_abilities_and_shimmer_replacing_blink_do_not_false_positive() {
        let log = arena([
            (62, "(1,80163,1)", ""), // Shimmer talented, Ice Block & Ring of Frost untalented
            (260, "", ""),
            (260, "", ""),
            (260, "", ""),
        ]) + &kill(0, 4);
        let r = run_round(&log);
        assert!(r.death_findings.is_empty());
        assert!(r.cooldowns.iter().any(|c| c.id == 212653 && c.charges == 2));
        assert!(r.cooldowns.iter().all(|c| c.id != 1953));
        assert!(r.cooldowns.iter().all(|c| c.id != 113724));
    }
}
