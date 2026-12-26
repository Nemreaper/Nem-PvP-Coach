//! Druid (Balance 102, Feral 103, Guardian 104, Restoration 105).
//!
//! Verified against Retail 12.1.5/12.1.7 talent trees (`druid_*.json`), PvP talent builds,
//! `death-v1.json`, `Nem*Alerts`, and live 12.1.7 arena combat logs.
//! Note: Active `Renewal` (108238) was replaced by passive `Aessina's Renewal` (474678) in Midnight;
//! `Overgrowth` (203651) is a passive augmenting `Nature's Swiftness` + `Regrowth`;
//! `Flourish` and `Grove Guardians` are passive/merged in Midnight.

use super::{
    ClassAuras, ClassDef, ClassId, CooldownModifier, DeathSave, SpecDef, SpecRole, SpellCategory,
    SpellDef, SpellRequires,
};
use crate::DeathRule;

pub const SPECS: &[SpecDef] = &[
    SpecDef {
        id: 102,
        class: ClassId::Druid,
        class_name: "Druid",
        name: "Balance",
        role: SpecRole::RangedDps,
        i6_core_controls: &[],
    },
    SpecDef {
        id: 103,
        class: ClassId::Druid,
        class_name: "Druid",
        name: "Feral",
        role: SpecRole::MeleeDps,
        i6_core_controls: &[],
    },
    SpecDef {
        id: 104,
        class: ClassId::Druid,
        class_name: "Druid",
        name: "Guardian",
        role: SpecRole::Tank,
        i6_core_controls: &[],
    },
    SpecDef {
        id: 105,
        class: ClassId::Druid,
        class_name: "Druid",
        name: "Restoration",
        role: SpecRole::Healer,
        i6_core_controls: &[],
    },
];

pub const SPELLS: &[SpellDef] = &[
    // --- Kicks ---
    SpellDef {
        specs: &[103, 104],
        id: 106839,
        name: "Skull Bash",
        category: SpellCategory::Kick,
        cd_ms: 15_000,
        range: 13,
        requires: SpellRequires::Entry,
        entries: &[103322],
        cast_aliases: &[93985],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[102],
        id: 78675,
        name: "Solar Beam",
        category: SpellCategory::Kick,
        cd_ms: 60_000,
        range: 40,
        requires: SpellRequires::Entry,
        entries: &[109867],
        cast_aliases: &[97547],
        aura_ids: &[81261],
        ..SpellDef::DEFAULT
    },
    // --- Controls ---
    SpellDef {
        specs: &[102, 103, 104, 105],
        id: 33786,
        name: "Cyclone",
        category: SpellCategory::Control,
        cd_ms: 0,
        requires: SpellRequires::Entry,
        entries: &[128587],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[102, 103, 104, 105],
        id: 5211,
        name: "Mighty Bash",
        category: SpellCategory::Control,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[103315],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[102, 103, 104, 105],
        id: 22570,
        name: "Maim",
        category: SpellCategory::Control,
        cd_ms: 20_000,
        requires: SpellRequires::Entry,
        entries: &[103299],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[102, 103, 104, 105],
        id: 99,
        name: "Incapacitating Roar",
        category: SpellCategory::Control,
        cd_ms: 30_000,
        requires: SpellRequires::Entry,
        entries: &[103316],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[102, 103, 104, 105],
        id: 132469,
        name: "Typhoon",
        category: SpellCategory::Control,
        cd_ms: 30_000,
        requires: SpellRequires::Entry,
        entries: &[103287],
        cast_aliases: &[61391],
        modifiers: &[CooldownModifier {
            entries: &[128582],
            delta_ms: -5_000,
            ..CooldownModifier::DEFAULT
        }],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[102, 103, 104, 105],
        id: 102793,
        name: "Ursol's Vortex",
        category: SpellCategory::Control,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[128589],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[102, 103, 104, 105],
        id: 102359,
        name: "Mass Entanglement",
        category: SpellCategory::Control,
        cd_ms: 30_000,
        requires: SpellRequires::Entry,
        entries: &[103285],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[102],
        id: 209749,
        name: "Faerie Swarm",
        category: SpellCategory::Control,
        cd_ms: 30_000,
        requires: SpellRequires::Pvp,
        pvp_verified: true,
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[104],
        id: 202246,
        name: "Overrun",
        category: SpellCategory::Control,
        cd_ms: 25_000,
        requires: SpellRequires::Pvp,
        pvp_verified: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[102, 103, 104, 105],
        id: 339,
        name: "Entangling Roots",
        category: SpellCategory::Control,
        cd_ms: 0,
        requires: SpellRequires::Base,
        situational: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[102, 103, 104, 105],
        id: 2637,
        name: "Hibernate",
        category: SpellCategory::Control,
        cd_ms: 0,
        requires: SpellRequires::Entry,
        entries: &[103289],
        situational: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[102, 103, 104, 105],
        id: 2908,
        name: "Soothe",
        category: SpellCategory::Control,
        cd_ms: 10_000,
        requires: SpellRequires::Entry,
        entries: &[103307],
        situational: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[102, 103, 104],
        id: 2782,
        name: "Remove Corruption",
        category: SpellCategory::Control,
        cd_ms: 8_000,
        requires: SpellRequires::Entry,
        entries: &[103320],
        situational: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[105],
        id: 88423,
        name: "Nature's Cure",
        category: SpellCategory::Control,
        cd_ms: 8_000,
        requires: SpellRequires::Base,
        situational: true,
        ..SpellDef::DEFAULT
    },
    // --- Defense ---
    SpellDef {
        specs: &[102, 103, 104, 105],
        id: 22812,
        name: "Barkskin",
        category: SpellCategory::Defense,
        cd_ms: 60_000,
        requires: SpellRequires::Base,
        modifiers: &[CooldownModifier {
            entries: &[103210],
            percent: 88,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[103, 104],
        id: 61336,
        name: "Survival Instincts",
        category: SpellCategory::Defense,
        cd_ms: 180_000,
        requires: SpellRequires::Entry,
        entries: &[103180, 103193],
        modifiers: &[CooldownModifier {
            entries: &[103210],
            percent: 88,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[105],
        id: 102342,
        name: "Ironbark",
        category: SpellCategory::Defense,
        cd_ms: 90_000,
        requires: SpellRequires::Entry,
        entries: &[103141],
        modifiers: &[CooldownModifier {
            entries: &[103139],
            delta_ms: -20_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[102, 103, 104, 105],
        id: 22842,
        name: "Frenzied Regeneration",
        category: SpellCategory::Defense,
        cd_ms: 36_000,
        requires: SpellRequires::Entry,
        entries: &[103298],
        modifiers: &[CooldownModifier {
            entries: &[103229],
            extra_charges: 1,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[105],
        id: 740,
        name: "Tranquility",
        category: SpellCategory::Defense,
        cd_ms: 150_000,
        requires: SpellRequires::Entry,
        entries: &[103108],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[105],
        id: 132158,
        name: "Nature's Swiftness",
        category: SpellCategory::Defense,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[103101],
        modifiers: &[
            CooldownModifier {
                entries: &[103102],
                delta_ms: -15_000,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                pvp: Some(1246126),
                delta_ms: 60_000,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[105],
        id: 33891,
        name: "Incarnation: Tree of Life",
        category: SpellCategory::Defense,
        cd_ms: 180_000,
        requires: SpellRequires::Entry,
        entries: &[103120],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[105],
        id: 473909,
        name: "Ancient of Lore",
        category: SpellCategory::Defense,
        cd_ms: 90_000,
        requires: SpellRequires::Pvp,
        pvp_verified: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[102, 103, 104, 105],
        id: 29166,
        name: "Innervate",
        category: SpellCategory::Defense,
        cd_ms: 180_000,
        requires: SpellRequires::Entry,
        entries: &[103324],
        situational: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[102, 103, 104, 105],
        id: 1261867,
        name: "Heart of the Wild",
        category: SpellCategory::Defense,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[103309],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[104],
        id: 354654,
        name: "Grove Protection",
        category: SpellCategory::Defense,
        cd_ms: 60_000,
        requires: SpellRequires::Pvp,
        pvp_verified: true,
        ..SpellDef::DEFAULT
    },
    // --- Offense ---
    SpellDef {
        specs: &[102],
        id: 194223,
        name: "Celestial Alignment",
        category: SpellCategory::Offense,
        cd_ms: 180_000,
        requires: SpellRequires::Entry,
        entries: &[109849],
        replaced_by: &[109839],
        modifiers: &[
            CooldownModifier {
                entries: &[109855],
                delta_ms: -60_000,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                entries: &[109856],
                delta_ms: -60_000,
                extra_charges: 1,
                ..CooldownModifier::DEFAULT
            },
        ],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[102],
        id: 102560,
        name: "Incarnation: Chosen of Elune",
        category: SpellCategory::Offense,
        cd_ms: 180_000,
        requires: SpellRequires::Entry,
        entries: &[109839],
        modifiers: &[
            CooldownModifier {
                entries: &[109855],
                delta_ms: -60_000,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                entries: &[109856],
                delta_ms: -60_000,
                extra_charges: 1,
                ..CooldownModifier::DEFAULT
            },
        ],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[102],
        id: 202770,
        name: "Fury of Elune",
        category: SpellCategory::Offense,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[109859],
        modifiers: &[CooldownModifier {
            entries: &[109847],
            delta_ms: -15_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[102],
        id: 205636,
        name: "Force of Nature",
        category: SpellCategory::Offense,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[109844],
        modifiers: &[CooldownModifier {
            entries: &[117895],
            delta_ms: -15_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[102, 103, 104, 105],
        id: 391528,
        name: "Convoke the Spirits",
        category: SpellCategory::Offense,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[109838, 103177, 103200, 103119],
        modifiers: &[CooldownModifier {
            entries: &[109864, 103176, 103199, 103118],
            delta_ms: -60_000,
            ..CooldownModifier::DEFAULT
        }],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[103],
        id: 106951,
        name: "Berserk",
        category: SpellCategory::Offense,
        cd_ms: 180_000,
        requires: SpellRequires::Entry,
        entries: &[103162],
        replaced_by: &[103178],
        modifiers: &[CooldownModifier {
            entries: &[103161],
            delta_ms: -60_000,
            ..CooldownModifier::DEFAULT
        }],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[103],
        id: 102543,
        name: "Incarnation: Avatar of Ashamane",
        category: SpellCategory::Offense,
        cd_ms: 180_000,
        requires: SpellRequires::Entry,
        entries: &[103178],
        modifiers: &[
            CooldownModifier {
                entries: &[103161],
                delta_ms: -60_000,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                entries: &[103176],
                delta_ms: -30_000,
                ..CooldownModifier::DEFAULT
            },
        ],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[103],
        id: 274837,
        name: "Feral Frenzy",
        category: SpellCategory::Offense,
        cd_ms: 45_000,
        requires: SpellRequires::Entry,
        entries: &[103175],
        modifiers: &[CooldownModifier {
            entries: &[103174],
            delta_ms: -15_000,
            ..CooldownModifier::DEFAULT
        }],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[103],
        id: 5217,
        name: "Tiger's Fury",
        category: SpellCategory::Offense,
        cd_ms: 30_000,
        requires: SpellRequires::Entry,
        entries: &[103188],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[104],
        id: 50334,
        name: "Berserk",
        category: SpellCategory::Offense,
        cd_ms: 180_000,
        requires: SpellRequires::Entry,
        entries: &[103216],
        replaced_by: &[103201],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[104],
        id: 102558,
        name: "Incarnation: Guardian of Ursoc",
        category: SpellCategory::Offense,
        cd_ms: 180_000,
        requires: SpellRequires::Entry,
        entries: &[103201],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[104],
        id: 204066,
        name: "Lunar Beam",
        category: SpellCategory::Offense,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[114700],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[104],
        id: 1253799,
        name: "Sundering Roar",
        category: SpellCategory::Offense,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[114701],
        ..SpellDef::DEFAULT
    },
    // --- Mobility ---
    SpellDef {
        specs: &[102, 103, 104, 105],
        id: 102401,
        name: "Wild Charge",
        category: SpellCategory::Mobility,
        cd_ms: 15_000,
        requires: SpellRequires::Entry,
        entries: &[103276],
        cast_aliases: &[16979, 49376, 102383, 102416, 102417],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[102, 103, 104, 105],
        id: 1850,
        name: "Dash",
        category: SpellCategory::Mobility,
        cd_ms: 120_000,
        requires: SpellRequires::Base,
        replaced_by: &[103275],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[102, 103, 104, 105],
        id: 252216,
        name: "Tiger Dash",
        category: SpellCategory::Mobility,
        cd_ms: 45_000,
        requires: SpellRequires::Entry,
        entries: &[103275],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[102, 103, 104, 105],
        id: 106898,
        name: "Stampeding Roar",
        category: SpellCategory::Mobility,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[103312],
        cast_aliases: &[77764, 77761],
        modifiers: &[CooldownModifier {
            entries: &[103308],
            delta_ms: -60_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
];

pub const DEATH_SAVES: &[DeathSave] = &[
    DeathSave {
        rule: DeathRule::D2,
        specs: &[102, 103, 104, 105],
        id: 22812,
        name: "Barkskin",
        cd_ms: 60_000,
        stunned: true,
        while_feared: true,
        while_confused: true,
        reduction: 20,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D2,
        specs: &[103, 104],
        id: 61336,
        name: "Survival Instincts",
        cd_ms: 180_000,
        entries: &[103180, 103193],
        reduction: 50,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D3,
        specs: &[105],
        id: 102342,
        name: "Ironbark",
        cd_ms: 90_000,
        entries: &[103141],
        modifier: 103139,
        adjusted_ms: 70_000,
        range: 40,
        reduction: 20,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D2,
        specs: &[105],
        id: 102342,
        name: "Ironbark",
        cd_ms: 90_000,
        entries: &[103141],
        modifier: 103139,
        adjusted_ms: 70_000,
        reduction: 20,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D2,
        specs: &[102, 103, 104, 105],
        id: 22842,
        name: "Frenzied Regeneration",
        cd_ms: 36_000,
        entries: &[103298],
        second: 103229,
        uncertain: true,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D3,
        specs: &[105],
        id: 740,
        name: "Tranquility",
        cd_ms: 150_000,
        entries: &[103108],
        range: 40,
        uncertain: true,
        ..DeathSave::DEFAULT
    },
];

pub const CLASS: ClassDef = ClassDef {
    id: ClassId::Druid,
    name: "Druid",
    specs: SPECS,
    spells: SPELLS,
    death_saves: DEATH_SAVES,
    auras: ClassAuras {
        disarms: &[209749],
        ..ClassAuras::EMPTY
    },
    extra_findings: None,
};

#[cfg(test)]
mod tests {
    use super::super::test_helpers::*;
    use crate::DeathRule;

    #[test]
    fn barkskin_fires_even_when_stunned_and_not_when_spent() {
        let base = arena([(105, "", ""), (260, "", ""), (260, "", ""), (260, "", "")]);
        let r =
            run_round(&(base.clone() + &aura_applied(6, 1, 0, 408, "Kidney Shot") + &kill(0, 1)));
        assert!(
            r.death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D2 && d.spell_id == 22812)
        );
        let spent = run_round(&(base + &cast(2, 0, 22812) + &kill(0, 1)));
        assert!(spent.death_findings.iter().all(|d| d.spell_id != 22812));
    }

    #[test]
    fn ironbark_d3_external_vs_d2_personal_and_range_aura_suppression() {
        let base = arena([
            (105, "(1,103141,1)", ""),
            (260, "", ""),
            (254, "", ""),
            (260, "", ""),
        ]);
        // D3 ally external in range
        let d3 = run_round(
            &(base.clone()
                + &hit(8, 2, 1)
                + &pos(9, 0, 1.0, 1.0)
                + &pos(9, 2, 35.0, 1.0)
                + &hit(10, 2, 1)
                + &died(10, 2)),
        );
        assert!(
            d3.death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D3 && d.spell_id == 102342)
        );
        // D3 suppressed when out of 40yd range
        let oor = run_round(
            &(base.clone()
                + &hit(8, 2, 1)
                + &pos(9, 0, 1.0, 1.0)
                + &pos(9, 2, 50.0, 1.0)
                + &hit(10, 2, 1)
                + &died(10, 2)),
        );
        assert!(oor.death_findings.iter().all(|d| d.spell_id != 102342));
        // D3 suppressed when Ironbark aura already active on ally
        let active = run_round(
            &(base.clone()
                + &aura_applied(5, 0, 2, 102342, "Ironbark")
                + &hit(8, 2, 1)
                + &hit(10, 2, 1)
                + &died(10, 2)),
        );
        assert!(active.death_findings.iter().all(|d| d.spell_id != 102342));
        // D2 personal save when Resto Druid dies
        let d2 = run_round(&(base + &cast(2, 0, 22812) + &kill(0, 1)));
        assert!(
            d2.death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D2 && d.spell_id == 102342)
        );
    }

    #[test]
    fn survival_instincts_requires_talent_and_blocks_while_silenced_or_stunned() {
        let untalented = arena([(103, "", ""), (260, "", ""), (260, "", ""), (260, "", "")]);
        let r0 = run_round(&(untalented + &cast(2, 0, 22812) + &kill(0, 1)));
        assert!(r0.death_findings.iter().all(|d| d.spell_id != 61336));

        let talented = arena([
            (103, "(1,103180,1)", ""),
            (260, "", ""),
            (260, "", ""),
            (260, "", ""),
        ]);
        let r1 = run_round(&(talented.clone() + &cast(2, 0, 22812) + &kill(0, 1)));
        assert!(
            r1.death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D2 && d.spell_id == 61336)
        );
        let stunned = run_round(
            &(talented
                + &cast(2, 0, 22812)
                + &aura_applied(6, 1, 0, 408, "Kidney Shot")
                + &kill(0, 1)),
        );
        assert!(stunned.death_findings.iter().all(|d| d.spell_id != 61336));
    }

    #[test]
    fn skull_bash_and_solar_beam_kicks_tracked_for_proper_specs() {
        // Feral Skull Bash (106839)
        let feral = arena([
            (103, "(1,103322,1)", ""),
            (258, "", ""),
            (260, "", ""),
            (260, "", ""),
        ]) + &cast_start(4, 1, 0, 5782, "Fear")
            + &cast_on(5, 0, 1, 106839, "Skull Bash")
            + &interrupt(5, 0, 1, 106839, "Skull Bash", 5782, "Fear");
        let rf = run_round(&feral);
        assert_eq!(rf.kicks.len(), 1);
        assert!(rf.kicks[0].landed);

        // Balance Solar Beam (78675) with real-log interrupt alias (97547)
        let balance = arena([
            (102, "(1,109867,1)", ""),
            (258, "", ""),
            (260, "", ""),
            (260, "", ""),
        ]) + &cast_start(4, 1, 0, 5782, "Fear")
            + &cast_on(5, 0, 1, 78675, "Solar Beam")
            + &interrupt(5, 0, 1, 97547, "Solar Beam", 5782, "Fear");
        let rb = run_round(&balance);
        assert_eq!(rb.kicks.len(), 1);
        assert!(rb.kicks[0].landed);
        assert_eq!(rb.kicks[0].reason, "Interrupted Fear.");
    }

    #[test]
    fn skull_bash_interrupt_alias_93985_lands_and_deduplicates_dual_casts() {
        // Feral: cast 106839 followed by SPELL_INTERRUPT 93985 counts as landed kick.
        let feral = arena([
            (103, "(1,103322,1)", ""),
            (258, "", ""),
            (260, "", ""),
            (260, "", ""),
        ]) + &cast_start(4, 1, 0, 5782, "Fear")
            + &cast_on(5, 0, 1, 106839, "Skull Bash")
            + &interrupt(5, 0, 1, 93985, "Skull Bash", 5782, "Fear");
        let rf = run_round(&feral);
        assert_eq!(rf.kicks.len(), 1);
        assert!(rf.kicks[0].landed);
        assert_eq!(rf.kicks[0].reason, "Interrupted Fear.");
        assert!(rf.cooldowns.iter().any(|c| c.id == 106839 && c.uses == 1));

        // Guardian: real-log dual SPELL_CAST_SUCCESS (93985 + 106839 same ms) + SPELL_INTERRUPT 93985.
        let guardian = arena([
            (104, "(1,103322,1)", ""),
            (258, "", ""),
            (260, "", ""),
            (260, "", ""),
        ]) + &cast_start(4, 1, 0, 51505, "Lava Burst")
            + &cast_on(5, 0, 1, 93985, "Skull Bash")
            + &cast_on(5, 0, 1, 106839, "Skull Bash")
            + &interrupt(5, 0, 1, 93985, "Skull Bash", 51505, "Lava Burst");
        let rg = run_round(&guardian);
        assert_eq!(rg.kicks.len(), 1);
        assert!(rg.kicks[0].landed);
        assert_eq!(rg.kicks[0].reason, "Interrupted Lava Burst.");
        assert!(rg.cooldowns.iter().any(|c| c.id == 106839 && c.uses == 1));
    }

    #[test]
    fn unused_mighty_bash_flags_after_60s_but_situational_and_replaced_do_not() {
        // Talented Mighty Bash (103315) + Soothe (103307) + Tiger Dash (103275 replaces Dash 1850)
        let log = arena([
            (
                102,
                "(1,103315,1),(2,103307,1),(3,103275,1),(4,109839,1)",
                "",
            ),
            (260, "", ""),
            (260, "", ""),
            (260, "", ""),
        ]) + &hit(2, 1, 8)
            + &hit(65, 1, 8)
            + &end_match(70, 0);
        let r = run_round(&log);
        assert!(r.findings.iter().any(|f| f.fact.contains("No Mighty Bash")));
        assert!(r.findings.iter().all(|f| !f.fact.contains("Soothe")));
        assert!(
            r.findings
                .iter()
                .all(|f| !f.fact.contains("Entangling Roots"))
        );
        // Dash (1850) replaced by Tiger Dash (103275) must not appear uncast
        assert!(r.cooldowns.iter().all(|c| c.id != 1850));
        assert!(r.cooldowns.iter().any(|c| c.id == 252216));
        // Celestial Alignment (194223) replaced by Incarnation (109839) must not appear uncast
        assert!(r.cooldowns.iter().all(|c| c.id != 194223));
        assert!(r.cooldowns.iter().any(|c| c.id == 102560));
    }

    #[test]
    fn r17_frenzied_regeneration_d2_fires_uncertain_with_second_charge_talent() {
        let one_charge = arena([
            (102, "(1,103298,1)", ""),
            (260, "", ""),
            (260, "", ""),
            (260, "", ""),
        ]);
        let r = run_round(&(one_charge.clone() + &cast(2, 0, 22812) + &kill(0, 1)));
        let fr = r
            .death_findings
            .iter()
            .find(|d| d.rule == DeathRule::D2 && d.spell_id == 22842)
            .expect("talented Frenzied Regeneration must fire as D2");
        assert_eq!(fr.finding.confidence, "Low");

        // Second charge talent (103229) keeps 1 charge ready after 1 cast.
        let two_charges = arena([
            (102, "(1,103298,1),(2,103229,1)", ""),
            (260, "", ""),
            (260, "", ""),
            (260, "", ""),
        ]);
        let r2 = run_round(&(two_charges + &cast(2, 0, 22812) + &cast(3, 0, 22842) + &kill(0, 1)));
        assert!(
            r2.death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D2 && d.spell_id == 22842)
        );
    }
}
