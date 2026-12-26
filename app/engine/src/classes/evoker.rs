//! Evoker (Devastation 1467, Preservation 1468, Augmentation 1473).
//!
//! Retail Midnight 12.1.7 spells, talent entry gates, cooldown modifiers, D1/D2/D3 death saves,
//! and unit tests verified against 12.1.5/12.1.7 talent trees, DB2 tables, `death-v1.json`,
//! and archived 12.1.7 arena combat logs.

use super::{
    ClassAuras, ClassDef, ClassId, CooldownModifier, DeathSave, SpecDef, SpecRole, SpellCategory,
    SpellDef, SpellRequires,
};
use crate::DeathRule;

const ALL_EVOKER: &[u32] = &[1467, 1468, 1473];

pub const SPECS: &[SpecDef] = &[
    SpecDef {
        id: 1467,
        class: ClassId::Evoker,
        class_name: "Evoker",
        name: "Devastation",
        role: SpecRole::RangedDps,
        i6_core_controls: &["Sleep Walk", "Landslide", "Oppressing Roar"],
    },
    SpecDef {
        id: 1468,
        class: ClassId::Evoker,
        class_name: "Evoker",
        name: "Preservation",
        role: SpecRole::Healer,
        i6_core_controls: &["Sleep Walk", "Landslide", "Oppressing Roar"],
    },
    SpecDef {
        id: 1473,
        class: ClassId::Evoker,
        class_name: "Evoker",
        name: "Augmentation",
        role: SpecRole::RangedDps,
        i6_core_controls: &["Sleep Walk", "Landslide", "Oppressing Roar"],
    },
];

pub const SPELLS: &[SpellDef] = &[
    // --- Kick (Devastation 1467 & Augmentation 1473 only; removed from Preservation in 12.0) ---
    SpellDef {
        specs: &[1467, 1473],
        id: 351338,
        name: "Quell",
        category: SpellCategory::Kick,
        cd_ms: 20_000,
        range: 25,
        requires: SpellRequires::Entry,
        entries: &[115645, 115690],
        ..SpellDef::DEFAULT
    },
    // --- Controls ---
    SpellDef {
        specs: ALL_EVOKER,
        id: 360806,
        name: "Sleep Walk",
        category: SpellCategory::Control,
        cd_ms: 15_000,
        requires: SpellRequires::Entry,
        entries: &[115601],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[1467, 1473],
        id: 358385,
        name: "Landslide",
        category: SpellCategory::Control,
        cd_ms: 90_000,
        requires: SpellRequires::Base,
        priority: 2,
        aura_ids: &[355689, 408544],
        modifiers: &[
            CooldownModifier {
                entries: &[115576], // Forger of Mountains (-30 s)
                delta_ms: -30_000,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                pvp: Some(408543), // Seismic Slam (-15 s)
                delta_ms: -15_000,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[1468],
        id: 358385,
        name: "Landslide",
        category: SpellCategory::Control,
        cd_ms: 90_000,
        requires: SpellRequires::Entry,
        entries: &[115614],
        priority: 2,
        aura_ids: &[355689],
        modifiers: &[CooldownModifier {
            entries: &[115576], // Forger of Mountains (-30 s)
            delta_ms: -30_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_EVOKER,
        id: 372048,
        name: "Oppressing Roar",
        category: SpellCategory::Control,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[115607],
        priority: 2,
        modifiers: &[CooldownModifier {
            entries: &[115606], // Overawe (-30 s)
            delta_ms: -30_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_EVOKER,
        id: 357214,
        name: "Wing Buffet",
        category: SpellCategory::Control,
        cd_ms: 180_000,
        requires: SpellRequires::Base,
        modifiers: &[CooldownModifier {
            entries: &[128216], // Heavy Wingbeats (-120 s)
            delta_ms: -120_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_EVOKER,
        id: 368970,
        name: "Tail Swipe",
        category: SpellCategory::Control,
        cd_ms: 180_000,
        requires: SpellRequires::Base,
        modifiers: &[CooldownModifier {
            entries: &[128217], // Clobbering Sweep (-120 s)
            delta_ms: -120_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_EVOKER,
        id: 357210,
        name: "Deep Breath",
        category: SpellCategory::Control,
        cd_ms: 120_000,
        requires: SpellRequires::Base,
        replaced_by: &[115536], // Breath of Eons (Augmentation)
        aura_ids: &[372245],    // Terror of the Skies stun
        modifiers: &[CooldownModifier {
            entries: &[115639], // Onyx Legacy (-60 s)
            delta_ms: -60_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_EVOKER,
        id: 383005,
        name: "Chrono Loop",
        category: SpellCategory::Control,
        cd_ms: 45_000,
        requires: SpellRequires::Pvp,
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[1467, 1473],
        id: 365585,
        name: "Expunge",
        category: SpellCategory::Control,
        cd_ms: 8_000,
        requires: SpellRequires::Entry,
        entries: &[115615],
        situational: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[1468],
        id: 360823,
        name: "Naturalize",
        category: SpellCategory::Control,
        cd_ms: 8_000,
        requires: SpellRequires::Base,
        situational: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_EVOKER,
        id: 374251,
        name: "Cauterizing Flame",
        category: SpellCategory::Control,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[115602],
        situational: true,
        ..SpellDef::DEFAULT
    },
    // --- Defensives ---
    // Note: Renewing Blaze (374348, entry 115669) and Nullifying Shroud (1241352, PvP) are passive
    // riders on Obsidian Scales and Verdant Embrace in Midnight 12.1.5/12.1.7, not active casts.
    SpellDef {
        specs: &[1467, 1468],
        id: 363916,
        name: "Obsidian Scales",
        category: SpellCategory::Defense,
        cd_ms: 90_000,
        requires: SpellRequires::Entry,
        entries: &[115613],
        modifiers: &[CooldownModifier {
            entries: &[115597], // Obsidian Bulwark (+1 charge)
            extra_charges: 1,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[1473],
        id: 363916,
        name: "Obsidian Scales",
        category: SpellCategory::Defense,
        cd_ms: 90_000,
        requires: SpellRequires::Base,
        modifiers: &[CooldownModifier {
            entries: &[115597], // Obsidian Bulwark (+1 charge)
            extra_charges: 1,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_EVOKER,
        id: 378441,
        name: "Time Stop",
        category: SpellCategory::Defense,
        cd_ms: 45_000,
        requires: SpellRequires::Pvp,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_EVOKER,
        id: 374227,
        name: "Zephyr",
        category: SpellCategory::Defense,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[115661],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[1468],
        id: 357170,
        name: "Time Dilation",
        category: SpellCategory::Defense,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[115650],
        modifiers: &[CooldownModifier {
            entries: &[115648], // Just in Time (-10 s, +1 charge)
            delta_ms: -10_000,
            extra_charges: 1,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[1468],
        id: 363534,
        name: "Rewind",
        category: SpellCategory::Defense,
        cd_ms: 240_000,
        requires: SpellRequires::Entry,
        entries: &[115651],
        modifiers: &[CooldownModifier {
            entries: &[115570], // Temporal Artificer (-60 s)
            delta_ms: -60_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[1468],
        id: 370960,
        name: "Emerald Communion",
        category: SpellCategory::Defense,
        cd_ms: 180_000,
        requires: SpellRequires::Pvp,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[1468],
        id: 370537,
        name: "Stasis",
        category: SpellCategory::Defense,
        cd_ms: 90_000,
        requires: SpellRequires::Entry,
        entries: &[133527],
        aura_ids: &[370562],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[1468],
        id: 359816,
        name: "Dream Flight",
        category: SpellCategory::Defense,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[115573],
        aura_ids: &[363502],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[1468],
        id: 355936,
        name: "Dream Breath",
        category: SpellCategory::Defense,
        cd_ms: 30_000,
        requires: SpellRequires::Entry,
        entries: &[115542],
        aura_ids: &[355941],
        modifiers: &[CooldownModifier {
            entries: &[115544], // Spiritual Clarity (-6 s)
            delta_ms: -6_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[1468],
        id: 373861,
        name: "Temporal Anomaly",
        category: SpellCategory::Defense,
        cd_ms: 15_000,
        requires: SpellRequires::Entry,
        entries: &[115561],
        modifiers: &[CooldownModifier {
            entries: &[117544], // Nozdormu Adept (-4 s)
            delta_ms: -4_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[1473],
        id: 360827,
        name: "Blistering Scales",
        category: SpellCategory::Defense,
        cd_ms: 30_000,
        requires: SpellRequires::Entry,
        entries: &[115508],
        ..SpellDef::DEFAULT
    },
    // --- Offense ---
    SpellDef {
        specs: ALL_EVOKER,
        id: 370553,
        name: "Tip the Scales",
        category: SpellCategory::Offense,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[115665],
        priority: 2,
        modifiers: &[CooldownModifier {
            entries: &[135743], // Chronoboon (-30 s)
            delta_ms: -30_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_EVOKER,
        id: 357208,
        name: "Fire Breath",
        category: SpellCategory::Offense,
        cd_ms: 30_000,
        requires: SpellRequires::Base,
        cast_aliases: &[382266], // Font of Magic variant
        modifiers: &[
            CooldownModifier {
                entries: &[123416], // Ashes in Motion (-5 s)
                delta_ms: -5_000,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                entries: &[117547], // Legacy of the Lifebinder (+1 charge)
                extra_charges: 1,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[1467],
        id: 375087,
        name: "Dragonrage",
        category: SpellCategory::Offense,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[115643],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[1467],
        id: 359073,
        name: "Eternity Surge",
        category: SpellCategory::Offense,
        cd_ms: 30_000,
        requires: SpellRequires::Entry,
        entries: &[115581],
        cast_aliases: &[382411], // Font of Magic variant
        modifiers: &[CooldownModifier {
            entries: &[115629], // Event Horizon (-3 s)
            delta_ms: -3_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[1473],
        id: 403631,
        name: "Breath of Eons",
        category: SpellCategory::Offense,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[115536],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[1473],
        id: 395152,
        name: "Ebon Might",
        category: SpellCategory::Offense,
        cd_ms: 30_000,
        requires: SpellRequires::Entry,
        entries: &[115496],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[1473],
        id: 409311,
        name: "Prescience",
        category: SpellCategory::Offense,
        cd_ms: 12_000,
        charges: 2,
        requires: SpellRequires::Entry,
        entries: &[115675],
        aura_ids: &[410089],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[1473],
        id: 396286,
        name: "Upheaval",
        category: SpellCategory::Offense,
        cd_ms: 40_000,
        requires: SpellRequires::Entry,
        entries: &[115502],
        cast_aliases: &[408092], // Font of Magic variant
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[1473],
        id: 404977,
        name: "Time Skip",
        category: SpellCategory::Offense,
        cd_ms: 180_000,
        requires: SpellRequires::Entry,
        entries: &[115533],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_EVOKER,
        id: 406732,
        name: "Spatial Paradox",
        category: SpellCategory::Offense,
        cd_ms: 180_000,
        requires: SpellRequires::Entry,
        entries: &[125610],
        situational: true,
        ..SpellDef::DEFAULT
    },
    // --- Mobility ---
    SpellDef {
        specs: ALL_EVOKER,
        id: 358267,
        name: "Hover",
        category: SpellCategory::Mobility,
        cd_ms: 35_000,
        requires: SpellRequires::Base,
        modifiers: &[
            CooldownModifier {
                entries: &[115667], // Aerial Mastery (+1 charge)
                extra_charges: 1,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                entries: &[117545], // Warp (-5 s)
                delta_ms: -5_000,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_EVOKER,
        id: 370665,
        name: "Rescue",
        category: SpellCategory::Mobility,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[115596],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[1467, 1473],
        id: 360995,
        name: "Verdant Embrace",
        category: SpellCategory::Mobility,
        cd_ms: 18_000,
        requires: SpellRequires::Entry,
        entries: &[115655],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[1468],
        id: 360995,
        name: "Verdant Embrace",
        category: SpellCategory::Mobility,
        cd_ms: 18_000,
        requires: SpellRequires::Base,
        modifiers: &[CooldownModifier {
            entries: &[133503], // Wings of Liberty (+1 charge)
            extra_charges: 1,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_EVOKER,
        id: 374968,
        name: "Time Spiral",
        category: SpellCategory::Mobility,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[115666],
        situational: true,
        ..SpellDef::DEFAULT
    },
];

pub const DEATH_SAVES: &[DeathSave] = &[
    DeathSave {
        rule: DeathRule::D1,
        specs: ALL_EVOKER,
        id: 378441,
        name: "Time Stop",
        cd_ms: 45_000,
        pvp: true,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D2,
        specs: ALL_EVOKER,
        id: 363916,
        name: "Obsidian Scales",
        cd_ms: 90_000,
        entries: &[115613],
        second: 115597,
        reduction: 30,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D3,
        specs: ALL_EVOKER,
        id: 378441,
        name: "Time Stop",
        cd_ms: 45_000,
        pvp: true,
        range: 25,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D3,
        specs: &[1468],
        id: 357170,
        name: "Time Dilation",
        cd_ms: 60_000,
        entries: &[115650],
        modifier: 115648, // Just in Time (-10 s, +1 charge)
        adjusted_ms: 50_000,
        second: 115648,
        range: 30,
        uncertain: true,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D2,
        specs: &[1468],
        id: 357170,
        name: "Time Dilation",
        cd_ms: 60_000,
        entries: &[115650],
        modifier: 115648,
        adjusted_ms: 50_000,
        second: 115648,
        uncertain: true,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D3,
        specs: &[1468],
        id: 363534,
        name: "Rewind",
        cd_ms: 240_000,
        entries: &[115651],
        modifier: 115570, // Temporal Artificer (-60 s)
        adjusted_ms: 180_000,
        range: 40,
        uncertain: true,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D2,
        specs: &[1468],
        id: 370960,
        name: "Emerald Communion",
        cd_ms: 180_000,
        pvp: true,
        stunned: true,
        while_silenced: true,
        uncertain: true,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D3,
        specs: &[1468],
        id: 370960,
        name: "Emerald Communion",
        cd_ms: 180_000,
        pvp: true,
        range: 40,
        stunned: true,
        while_silenced: true,
        uncertain: true,
        ..DeathSave::DEFAULT
    },
];

pub const CLASS: ClassDef = ClassDef {
    id: ClassId::Evoker,
    name: "Evoker",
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
    fn obsidian_scales_second_charge_talent_works() {
        let one_charge = arena([
            (1467, "(1,115613,1)", ""),
            (260, "", ""),
            (260, "", ""),
            (260, "", ""),
        ]);
        let r1 = run_round(&(one_charge + &cast(2, 0, 363916) + &kill(0, 4)));
        assert!(r1.death_findings.iter().all(|d| d.spell_id != 363916));

        let two_charges = arena([
            (1467, "(1,115613,1),(2,115597,1)", ""),
            (260, "", ""),
            (260, "", ""),
            (260, "", ""),
        ]);
        let r2 = run_round(&(two_charges + &cast(2, 0, 363916) + &kill(0, 4)));
        assert!(
            r2.death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D2 && d.spell_id == 363916)
        );
    }

    #[test]
    fn quell_kick_tracks_for_devastation_and_not_preservation() {
        let dev = arena([
            (1467, "(1,115645,1)", ""),
            (267, "", ""),
            (256, "", ""),
            (260, "", ""),
        ]) + &cast_start(3, 1, 0, 5782, "Fear")
            + &cast_on(4, 0, 1, 351338, "Quell")
            + &interrupt(4, 0, 1, 351338, "Quell", 5782, "Fear");
        let r = run_round(&dev);
        assert_eq!(r.kicks.len(), 1);
        assert!(r.kicks[0].landed);
        assert!(
            r.cooldowns
                .iter()
                .any(|c| c.id == 351338 && c.cd_ms == 20_000)
        );

        let pres = arena([(1468, "", ""), (267, "", ""), (254, "", ""), (260, "", "")]);
        let r2 = run_round(&pres);
        assert!(r2.cooldowns.iter().all(|c| c.id != 351338));
    }

    #[test]
    fn time_dilation_personal_d2_and_ally_d3_respect_range_and_active_aura() {
        let pres = arena([
            (1468, "(1,115650,1)", ""),
            (260, "", ""),
            (254, "", ""),
            (260, "", ""),
        ]);
        // Ally within 30 yd -> D3 Time Dilation fires.
        let in_range = run_round(
            &(pres.clone()
                + &hit(8, 2, 1)
                + &pos(9, 0, 0.0, 0.0)
                + &pos(9, 2, 20.0, 0.0)
                + &hit(10, 2, 1)
                + &died(10, 2)),
        );
        assert!(
            in_range
                .death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D3 && d.spell_id == 357170)
        );
        // Ally beyond 30 yd -> D3 Time Dilation suppressed.
        let far = run_round(
            &(pres.clone()
                + &hit(8, 2, 1)
                + &pos(9, 0, 0.0, 0.0)
                + &pos(9, 2, 35.0, 0.0)
                + &hit(10, 2, 1)
                + &died(10, 2)),
        );
        assert!(far.death_findings.iter().all(|d| d.spell_id != 357170));

        // Active Time Dilation aura on victim suppresses duplicate D3 finding.
        let active =
            run_round(&(pres + &aura_applied(6, 0, 2, 357170, "Time Dilation") + &kill(2, 1)));
        assert!(active.death_findings.iter().all(|d| d.spell_id != 357170));
    }

    #[test]
    fn breath_of_eons_replaces_deep_breath_and_unused_sleep_walk_flags() {
        let aug = arena([
            (1473, "(1,115536,1),(2,115601,1),(3,115602,1)", ""), // Breath of Eons + Sleep Walk + Cauterizing Flame
            (260, "", ""),
            (256, "", ""),
            (260, "", ""),
        ]) + &hit(5, 1, 4)
            + &end_match(80, 0);
        let r = run_round(&aug);
        assert!(r.cooldowns.iter().any(|c| c.id == 403631));
        assert!(r.cooldowns.iter().all(|c| c.id != 357210));
        assert!(
            r.findings
                .iter()
                .any(|f| f.fact.starts_with("No Sleep Walk cast"))
        );
        assert!(
            r.findings
                .iter()
                .all(|f| !f.fact.contains("Cauterizing Flame") && !f.fact.contains("Expunge"))
        );
    }

    #[test]
    fn untalented_time_stop_and_emerald_communion_do_not_false_positive() {
        let base = arena([(1468, "", ""), (260, "", ""), (254, "", ""), (260, "", "")]);
        let r = run_round(&(base + &kill(0, 4)));
        assert!(r.death_findings.is_empty());
    }

    #[test]
    fn pvp_time_stop_d1_and_emerald_communion_stunned_d2_fire_when_selected() {
        let pvp = arena([
            (1468, "", "0,378441,370960"),
            (260, "", ""),
            (254, "", ""),
            (260, "", ""),
        ]);
        let r_free = run_round(&(pvp.clone() + &kill(0, 4)));
        assert!(
            r_free
                .death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D1 && d.spell_id == 378441)
        );
        // While stunned and silenced, Time Stop is blocked but Emerald Communion still fires.
        let r_cc = run_round(
            &(pvp
                + &aura_applied(6, 1, 0, 408, "Kidney Shot")
                + &aura_applied(6, 1, 0, 15487, "Silence")
                + &kill(0, 4)),
        );
        assert!(r_cc.death_findings.iter().all(|d| d.spell_id != 378441));
        assert!(
            r_cc.death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D2 && d.spell_id == 370960)
        );
    }
}
