//! Rogue (Assassination 259, Outlaw 260, Subtlety 261).
//!
//! Preserves existing Assassination (259) and Subtlety (261) parity from `spells-v1.json` and
//! `death-v1.json`, and populates verified 12.1.5/12.1.7 Outlaw (260) spells (`rogue_outlaw.json`,
//! `Rogue_pvp_builds.json`, `NemDpsAlerts/Specs/RogueOutlaw.lua`, and live 12.1.7 logs).
//! Note: `Ghostly Strike` is absent from Midnight Outlaw trees; `Cheat Death` (31230) is passive.

use super::{
    ClassAuras, ClassDef, ClassId, CooldownModifier, DamageKind, DeathSave, SpecDef, SpecRole,
    SpellCategory, SpellDef, SpellRequires,
};
use crate::DeathRule;

pub const SPECS: &[SpecDef] = &[
    SpecDef {
        id: 259,
        class: ClassId::Rogue,
        class_name: "Rogue",
        name: "Assassination",
        role: SpecRole::MeleeDps,
        i6_core_controls: &[],
    },
    SpecDef {
        id: 260,
        class: ClassId::Rogue,
        class_name: "Rogue",
        name: "Outlaw",
        role: SpecRole::MeleeDps,
        i6_core_controls: &[],
    },
    SpecDef {
        id: 261,
        class: ClassId::Rogue,
        class_name: "Rogue",
        name: "Subtlety",
        role: SpecRole::MeleeDps,
        i6_core_controls: &[],
    },
];

pub const SPELLS: &[SpellDef] = &[
    SpellDef {
        specs: &[259, 260, 261],
        id: 57934,
        name: "Tricks of the Trade",
        category: SpellCategory::Offense,
        cd_ms: 30_000,
        requires: SpellRequires::Entry,
        entries: &[112574],
        situational: true,
        pvp_also: &[221622],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[259, 260, 261],
        id: 2094,
        name: "Blind",
        category: SpellCategory::Control,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[112572],
        priority: 2,
        modifiers: &[
            CooldownModifier {
                entries: &[117740],
                delta_ms: -60_000,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                entries: &[135733],
                percent: 75,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[259, 260, 261],
        id: 408,
        name: "Kidney Shot",
        category: SpellCategory::Control,
        cd_ms: 30_000,
        requires: SpellRequires::Base,
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[259, 260, 261],
        id: 207777,
        name: "Dismantle",
        category: SpellCategory::Control,
        cd_ms: 45_000,
        requires: SpellRequires::Pvp,
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[259, 260, 261],
        id: 1776,
        name: "Gouge",
        category: SpellCategory::Control,
        cd_ms: 25_000,
        requires: SpellRequires::Entry,
        entries: &[112631],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[259, 260, 261],
        id: 212182,
        name: "Smoke Bomb",
        category: SpellCategory::Control,
        cd_ms: 180_000,
        requires: SpellRequires::Pvp,
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[259, 260, 261],
        id: 6770,
        name: "Sap",
        category: SpellCategory::Control,
        cd_ms: 0,
        requires: SpellRequires::Base,
        conditional: true,
        situational: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[259, 260, 261],
        id: 1833,
        name: "Cheap Shot",
        category: SpellCategory::Control,
        cd_ms: 12_000,
        requires: SpellRequires::Base,
        conditional: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[259, 260, 261],
        id: 5277,
        name: "Evasion",
        category: SpellCategory::Defense,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[112654],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[259, 260, 261],
        id: 1856,
        name: "Vanish",
        category: SpellCategory::Defense,
        cd_ms: 120_000,
        requires: SpellRequires::Base,
        modifiers: &[CooldownModifier {
            entries: &[125614],
            extra_charges: 1,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[259, 260, 261],
        id: 31224,
        name: "Cloak of Shadows",
        category: SpellCategory::Defense,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[112585],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[259, 260, 261],
        id: 1966,
        name: "Feint",
        category: SpellCategory::Defense,
        cd_ms: 15_000,
        requires: SpellRequires::Base,
        modifiers: &[CooldownModifier {
            entries: &[112646],
            extra_charges: 1,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[259, 260, 261],
        id: 185311,
        name: "Crimson Vial",
        category: SpellCategory::Defense,
        cd_ms: 30_000,
        requires: SpellRequires::Base,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[259, 260, 261],
        id: 2983,
        name: "Sprint",
        category: SpellCategory::Mobility,
        cd_ms: 120_000,
        requires: SpellRequires::Base,
        modifiers: &[CooldownModifier {
            entries: &[112575],
            delta_ms: -60_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[259, 260, 261],
        id: 36554,
        name: "Shadowstep",
        category: SpellCategory::Mobility,
        cd_ms: 30_000,
        requires: SpellRequires::Base,
        modifiers: &[
            CooldownModifier {
                entries: &[112583],
                extra_charges: 1,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                entries: &[112616],
                delta_ms: -6_000,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[259, 260, 261],
        id: 1766,
        name: "Kick",
        category: SpellCategory::Kick,
        cd_ms: 15_000,
        range: 5,
        requires: SpellRequires::Base,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[259],
        id: 703,
        name: "Garrote",
        category: SpellCategory::Offense,
        cd_ms: 6_000,
        requires: SpellRequires::Base,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[259],
        id: 360194,
        name: "Deathmark",
        category: SpellCategory::Offense,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[112662],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[259],
        id: 385627,
        name: "Kingsbane",
        category: SpellCategory::Offense,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[112663],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[259],
        id: 1247227,
        name: "Crimson Tempest",
        category: SpellCategory::Offense,
        cd_ms: 0,
        requires: SpellRequires::Entry,
        entries: &[117139],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[259, 260, 261],
        id: 5938,
        name: "Shiv",
        category: SpellCategory::Offense,
        cd_ms: 30_000,
        requires: SpellRequires::Entry,
        entries: &[112630],
        situational: true,
        ..SpellDef::DEFAULT
    },
    // --- Outlaw (260) ---
    SpellDef {
        specs: &[260],
        id: 315341,
        name: "Between the Eyes",
        category: SpellCategory::Offense,
        cd_ms: 45_000,
        requires: SpellRequires::Base,
        modifiers: &[CooldownModifier {
            entries: &[112530],
            delta_ms: -8_000,
            ..CooldownModifier::DEFAULT
        }],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[260],
        id: 13750,
        name: "Adrenaline Rush",
        category: SpellCategory::Offense,
        cd_ms: 180_000,
        requires: SpellRequires::Entry,
        entries: &[112545],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[260],
        id: 13877,
        name: "Blade Flurry",
        category: SpellCategory::Offense,
        cd_ms: 30_000,
        requires: SpellRequires::Base,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[260],
        id: 1214909,
        name: "Roll the Bones",
        category: SpellCategory::Offense,
        cd_ms: 45_000,
        requires: SpellRequires::Base,
        cast_aliases: &[315508],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[260],
        id: 195457,
        name: "Grappling Hook",
        category: SpellCategory::Mobility,
        cd_ms: 45_000,
        requires: SpellRequires::Base,
        modifiers: &[CooldownModifier {
            entries: &[112560],
            delta_ms: -15_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[260],
        id: 271877,
        name: "Blade Rush",
        category: SpellCategory::Offense,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[112535],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[260],
        id: 51690,
        name: "Killing Spree",
        category: SpellCategory::Offense,
        cd_ms: 90_000,
        requires: SpellRequires::Entry,
        entries: &[117148],
        modifiers: &[CooldownModifier {
            entries: &[117715],
            percent: 90,
            ..CooldownModifier::DEFAULT
        }],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[260],
        id: 381989,
        name: "Keep It Rolling",
        category: SpellCategory::Offense,
        cd_ms: 180_000,
        requires: SpellRequires::Entry,
        entries: &[112538],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[260],
        id: 1277933,
        name: "Preparation",
        category: SpellCategory::Offense,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[112552],
        ..SpellDef::DEFAULT
    },
    // --- Subtlety (261) ---
    SpellDef {
        specs: &[261],
        id: 121471,
        name: "Shadow Blades",
        category: SpellCategory::Offense,
        cd_ms: 90_000,
        requires: SpellRequires::Entry,
        entries: &[112614],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[261],
        id: 185313,
        name: "Shadow Dance",
        category: SpellCategory::Offense,
        cd_ms: 20_000,
        requires: SpellRequires::Base,
        modifiers: &[CooldownModifier {
            entries: &[125619],
            extra_charges: 1,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[261],
        id: 426591,
        name: "Goremaw's Bite",
        category: SpellCategory::Offense,
        cd_ms: 45_000,
        requires: SpellRequires::Entry,
        entries: &[112612],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[261],
        id: 280719,
        name: "Secret Technique",
        category: SpellCategory::Offense,
        cd_ms: 25_000,
        requires: SpellRequires::Base,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[261],
        id: 441776,
        name: "Coup de Grace",
        category: SpellCategory::Offense,
        cd_ms: 0,
        requires: SpellRequires::Entry,
        entries: &[117712],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[259, 260, 261],
        id: 1298826,
        name: "Thistle Tea",
        category: SpellCategory::Offense,
        cd_ms: 60_000,
        charges: 3,
        requires: SpellRequires::Entry,
        entries: &[137464],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[259, 260, 261],
        id: 269513,
        name: "Death from Above",
        category: SpellCategory::Offense,
        cd_ms: 30_000,
        requires: SpellRequires::Pvp,
        ..SpellDef::DEFAULT
    },
];

pub const DEATH_SAVES: &[DeathSave] = &[
    DeathSave {
        rule: DeathRule::D1,
        specs: &[259, 260, 261],
        id: 31224,
        name: "Cloak of Shadows",
        cd_ms: 120_000,
        entries: &[112585],
        kind: DamageKind::Magic,
        while_silenced: true,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D2,
        specs: &[259, 260, 261],
        id: 5277,
        name: "Evasion",
        cd_ms: 120_000,
        entries: &[112654],
        kind: DamageKind::Melee,
        uncertain: true,
        while_silenced: true,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D2,
        specs: &[259, 260, 261],
        id: 185311,
        name: "Crimson Vial",
        cd_ms: 30_000,
        uncertain: true,
        while_silenced: true,
        ..DeathSave::DEFAULT
    },
];

pub const CLASS: ClassDef = ClassDef {
    id: ClassId::Rogue,
    name: "Rogue",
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
    fn cloak_fires_on_magic_death_and_not_on_physical_or_untalented() {
        let talented = arena([
            (261, "(1,112585,1)", ""),
            (260, "", ""),
            (260, "", ""),
            (260, "", ""),
        ]);
        let r_magic = run_round(&(talented.clone() + &kill(0, 4)));
        assert!(
            r_magic
                .death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D1 && d.spell_id == 31224)
        );
        let r_phys = run_round(&(talented + &kill(0, 1)));
        assert!(r_phys.death_findings.iter().all(|d| d.spell_id != 31224));

        let untalented = arena([(261, "", ""), (260, "", ""), (260, "", ""), (260, "", "")]);
        let r_none = run_round(&(untalented + &kill(0, 4)));
        assert!(r_none.death_findings.iter().all(|d| d.spell_id != 31224));
    }

    #[test]
    fn outlaw_evasion_d2_fires_on_melee_and_suppresses_when_spent_or_stunned() {
        let talented = arena([
            (260, "(1,112654,1)", ""),
            (71, "", ""),
            (260, "", ""),
            (260, "", ""),
        ]);
        let melee_death =
            run_round(&(talented.clone() + &melee(8, 0) + &melee(10, 0) + &died(10, 0)));
        assert!(
            melee_death
                .death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D2 && d.spell_id == 5277)
        );
        // Magic spell hit does not trigger melee-only Evasion
        let spell_death = run_round(&(talented.clone() + &kill(0, 4)));
        assert!(
            spell_death
                .death_findings
                .iter()
                .all(|d| d.spell_id != 5277)
        );
        // Spent Evasion does not fire
        let spent = run_round(
            &(talented.clone() + &cast(2, 0, 5277) + &melee(8, 0) + &melee(10, 0) + &died(10, 0)),
        );
        assert!(spent.death_findings.iter().all(|d| d.spell_id != 5277));
        // Stun suppresses Evasion
        let stunned = run_round(
            &(talented
                + &aura_applied(6, 1, 0, 408, "Kidney Shot")
                + &melee(8, 0)
                + &melee(10, 0)
                + &died(10, 0)),
        );
        assert!(stunned.death_findings.iter().all(|d| d.spell_id != 5277));
    }

    #[test]
    fn outlaw_kick_and_spec_cooldowns_with_modifiers_track_accurately() {
        // Outlaw (260) with Adrenaline Rush (112545), Fast Action (112530 -8s BtE), Retractable Hook (112560 -15s Hook),
        // Blinding Powder (135733 75% Blind), Blind (112572), Shiv (112630)
        let log = arena([
            (
                260,
                "(1,112545,1),(2,112530,1),(3,112560,1),(4,112572,1),(5,135733,1),(6,112630,1)",
                "",
            ),
            (258, "", ""),
            (260, "", ""),
            (260, "", ""),
        ]) + &hit(2, 1, 1)
            + &cast_start(4, 1, 0, 5782, "Fear")
            + &cast_on(5, 0, 1, 1766, "Kick")
            + &interrupt(5, 0, 1, 1766, "Kick", 5782, "Fear")
            + &cast(6, 0, 13750)
            + &cast(7, 0, 315341)
            + &cast(8, 0, 1214909)
            + &hit(65, 1, 1)
            + &end_match(70, 0);
        let r = run_round(&log);
        assert_eq!(r.kicks.len(), 1);
        assert!(r.kicks[0].landed);
        assert_eq!(
            r.cooldowns.iter().find(|c| c.id == 315341).unwrap().cd_ms,
            37_000
        );
        assert_eq!(
            r.cooldowns.iter().find(|c| c.id == 195457).unwrap().cd_ms,
            30_000
        );
        assert_eq!(
            r.cooldowns.iter().find(|c| c.id == 2094).unwrap().cd_ms,
            90_000
        );
        assert_eq!(
            r.cooldowns.iter().find(|c| c.id == 1214909).unwrap().uses,
            1
        );
        // Untalented Killing Spree (51690) must not appear
        assert!(r.cooldowns.iter().all(|c| c.id != 51690));
        // Unused baseline Kidney Shot flags after >= 60s combat; situational Shiv/Sap do not
        assert!(r.findings.iter().any(|f| f.fact.contains("No Kidney Shot")));
        assert!(r.findings.iter().all(|f| !f.fact.contains("Shiv")));
        assert!(r.findings.iter().all(|f| !f.fact.contains("Sap")));
    }

    #[test]
    fn r17_crimson_vial_d2_fires_uncertain_when_ready_and_not_when_spent() {
        let base = arena([(259, "", ""), (260, "", ""), (260, "", ""), (260, "", "")]);
        let r = run_round(&(base.clone() + &kill(0, 1)));
        let cv = r
            .death_findings
            .iter()
            .find(|d| d.rule == DeathRule::D2 && d.spell_id == 185311)
            .expect("baseline Crimson Vial must fire as D2");
        assert_eq!(cv.finding.confidence, "Low");

        let spent = run_round(&(base + &cast(2, 0, 185311) + &kill(0, 1)));
        assert!(spent.death_findings.iter().all(|d| d.spell_id != 185311));
    }
}
