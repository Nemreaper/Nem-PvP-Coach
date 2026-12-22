//! Death Knight (Blood 250, Frost 251, Unholy 252).
//!
//! Verified against Retail 12.1.5 / 12.1.7 DBC spell tables, talent trees, PvP builds,
//! `death-v1.json` (SimC 12.1.7.71423), `NemDpsAlerts`/`NemTankAlerts`, and live 12.1.7 logs.

use super::{
    ClassAuras, ClassDef, ClassId, CooldownModifier, DamageKind, DeathSave, SpecDef, SpecRole,
    SpellCategory, SpellDef, SpellRequires,
};
use crate::DeathRule;

pub const SPECS: &[SpecDef] = &[
    SpecDef {
        id: 250,
        class: ClassId::DeathKnight,
        class_name: "Death Knight",
        name: "Blood",
        role: SpecRole::Tank,
        i6_core_controls: &[
            "Asphyxiate",
            "Blinding Sleet",
            "Death Grip",
            "Gorefiend's Grasp",
            "Strangulate",
            "Dark Simulacrum",
        ],
    },
    SpecDef {
        id: 251,
        class: ClassId::DeathKnight,
        class_name: "Death Knight",
        name: "Frost",
        role: SpecRole::MeleeDps,
        i6_core_controls: &[
            "Asphyxiate",
            "Blinding Sleet",
            "Death Grip",
            "Strangulate",
            "Dark Simulacrum",
        ],
    },
    SpecDef {
        id: 252,
        class: ClassId::DeathKnight,
        class_name: "Death Knight",
        name: "Unholy",
        role: SpecRole::MeleeDps,
        i6_core_controls: &[
            "Asphyxiate",
            "Blinding Sleet",
            "Death Grip",
            "Strangulate",
            "Dark Simulacrum",
        ],
    },
];

pub const SPELLS: &[SpellDef] = &[
    // --- Kick ---
    SpellDef {
        specs: &[250, 251, 252],
        id: 47528,
        name: "Mind Freeze",
        category: SpellCategory::Kick,
        cd_ms: 15_000,
        range: 15,
        requires: SpellRequires::Entry,
        entries: &[96213],
        ..SpellDef::DEFAULT
    },
    // --- Controls ---
    SpellDef {
        specs: &[250, 251, 252],
        id: 221562,
        name: "Asphyxiate",
        category: SpellCategory::Control,
        cd_ms: 45_000,
        requires: SpellRequires::Entry,
        entries: &[96193],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[250, 251, 252],
        id: 47476,
        name: "Strangulate",
        category: SpellCategory::Control,
        cd_ms: 45_000,
        requires: SpellRequires::Pvp,
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[250, 251, 252],
        id: 207167,
        name: "Blinding Sleet",
        category: SpellCategory::Control,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[96172],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[250, 251, 252],
        id: 49576,
        name: "Death Grip",
        category: SpellCategory::Control,
        cd_ms: 25_000,
        requires: SpellRequires::Base,
        priority: 2,
        aura_ids: &[51399],
        modifiers: &[CooldownModifier {
            // Death's Echo (+1 charge)
            entries: &[126015],
            extra_charges: 1,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[250],
        id: 108199,
        name: "Gorefiend's Grasp",
        category: SpellCategory::Control,
        cd_ms: 90_000,
        requires: SpellRequires::Entry,
        entries: &[96170],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[250],
        id: 1263569,
        name: "Abomination Limb",
        category: SpellCategory::Control,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[136213],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[250, 251, 252],
        id: 77606,
        name: "Dark Simulacrum",
        category: SpellCategory::Control,
        cd_ms: 15_000,
        requires: SpellRequires::Pvp,
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[250, 251, 252],
        id: 45524,
        name: "Chains of Ice",
        category: SpellCategory::Control,
        cd_ms: 0,
        requires: SpellRequires::Base,
        situational: true,
        modifiers: &[CooldownModifier {
            // Ice Prison (12 s CD root)
            entries: &[96215],
            delta_ms: 12_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[250, 251, 252],
        id: 111673,
        name: "Control Undead",
        category: SpellCategory::Control,
        cd_ms: 0,
        requires: SpellRequires::Entry,
        entries: &[96188],
        situational: true,
        ..SpellDef::DEFAULT
    },
    // --- Defensives ---
    SpellDef {
        specs: &[250, 251, 252],
        id: 48707,
        name: "Anti-Magic Shell",
        category: SpellCategory::Defense,
        cd_ms: 60_000,
        requires: SpellRequires::Base,
        cast_aliases: &[410358],
        aura_ids: &[410358],
        modifiers: &[
            CooldownModifier {
                // Anti-Magic Barrier (-20 s)
                entries: &[96174],
                delta_ms: -20_000,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                // Unyielding Will (+20 s)
                entries: &[96178],
                delta_ms: 20_000,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                // PvP: Spellwarden (-10 s)
                pvp: Some(410320),
                delta_ms: -10_000,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[250, 251, 252],
        id: 48792,
        name: "Icebound Fortitude",
        category: SpellCategory::Defense,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[96210],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[250, 251, 252],
        id: 51052,
        name: "Anti-Magic Zone",
        category: SpellCategory::Defense,
        cd_ms: 240_000,
        requires: SpellRequires::Entry,
        entries: &[96194],
        aura_ids: &[145629],
        modifiers: &[CooldownModifier {
            // Assimilation (-60 s)
            entries: &[96176],
            delta_ms: -60_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[250, 251, 252],
        id: 49039,
        name: "Lichborne",
        category: SpellCategory::Defense,
        cd_ms: 120_000,
        requires: SpellRequires::Base,
        modifiers: &[
            CooldownModifier {
                // Unholy Endurance (-30 s)
                entries: &[96187],
                delta_ms: -30_000,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                // Deathbringer: Death's Messenger (-30 s)
                entries: &[117646],
                delta_ms: -30_000,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[250, 251, 252],
        id: 48743,
        name: "Death Pact",
        category: SpellCategory::Defense,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[96204],
        modifiers: &[CooldownModifier {
            // Death Defiance (-30 s)
            entries: &[136525],
            delta_ms: -30_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[250],
        id: 55233,
        name: "Vampiric Blood",
        category: SpellCategory::Defense,
        cd_ms: 90_000,
        requires: SpellRequires::Entry,
        entries: &[96308],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[250],
        id: 49028,
        name: "Dancing Rune Weapon",
        category: SpellCategory::Defense,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[96269],
        aura_ids: &[81256],
        modifiers: &[
            CooldownModifier {
                // Insatiable Blade (-30 s)
                entries: &[96260],
                delta_ms: -30_000,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                // PvP: Last Dance (-50%)
                pvp: Some(233412),
                percent: 50,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
    // --- Offense ---
    SpellDef {
        specs: &[250, 251],
        id: 439843,
        name: "Reaper's Mark",
        category: SpellCategory::Offense,
        cd_ms: 45_000,
        requires: SpellRequires::Entry,
        entries: &[117659],
        priority: 2,
        modifiers: &[CooldownModifier {
            // Deathbringer: Reaper's Onslaught (-15 s)
            entries: &[128266],
            delta_ms: -15_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[250],
        id: 1263824,
        name: "Consumption",
        category: SpellCategory::Offense,
        cd_ms: 45_000,
        requires: SpellRequires::Entry,
        entries: &[126300],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[250],
        id: 203173,
        name: "Death Chain",
        category: SpellCategory::Offense,
        cd_ms: 30_000,
        requires: SpellRequires::Pvp,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[251],
        id: 51271,
        name: "Pillar of Frost",
        category: SpellCategory::Offense,
        cd_ms: 45_000,
        requires: SpellRequires::Entry,
        entries: &[125874],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[251],
        id: 1249658,
        name: "Breath of Sindragosa",
        category: SpellCategory::Offense,
        cd_ms: 90_000,
        requires: SpellRequires::Entry,
        entries: &[96222],
        priority: 2,
        cast_aliases: &[152279],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[251],
        id: 279302,
        name: "Frostwyrm's Fury",
        category: SpellCategory::Offense,
        cd_ms: 90_000,
        requires: SpellRequires::Entry,
        entries: &[96236],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[251],
        id: 47568,
        name: "Empower Rune Weapon",
        category: SpellCategory::Offense,
        cd_ms: 30_000,
        charges: 2,
        requires: SpellRequires::Entry,
        entries: &[96225],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[251],
        id: 196770,
        name: "Remorseless Winter",
        category: SpellCategory::Offense,
        cd_ms: 20_000,
        requires: SpellRequires::Base,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[252],
        id: 1233448,
        name: "Dark Transformation",
        category: SpellCategory::Offense,
        cd_ms: 45_000,
        requires: SpellRequires::Entry,
        entries: &[96322],
        priority: 2,
        cast_aliases: &[63560],
        aura_ids: &[1235391],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[252],
        id: 42650,
        name: "Army of the Dead",
        category: SpellCategory::Offense,
        cd_ms: 90_000,
        requires: SpellRequires::Entry,
        entries: &[96333],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[252],
        id: 1247378,
        name: "Putrefy",
        category: SpellCategory::Offense,
        cd_ms: 30_000,
        requires: SpellRequires::Entry,
        entries: &[133522],
        modifiers: &[CooldownModifier {
            // Putrid Echoes (+2 charges)
            entries: &[133546],
            extra_charges: 2,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[252],
        id: 343294,
        name: "Soul Reaper",
        category: SpellCategory::Offense,
        cd_ms: 15_000,
        requires: SpellRequires::Entry,
        entries: &[96314],
        conditional: true,
        aura_ids: &[1241521],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[250, 251],
        id: 46585,
        name: "Raise Dead",
        category: SpellCategory::Offense,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[96201],
        modifiers: &[CooldownModifier {
            // Deathbringer: Death's Messenger (-30 s)
            entries: &[117646],
            delta_ms: -30_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    // --- Mobility ---
    SpellDef {
        specs: &[250, 251, 252],
        id: 48265,
        name: "Death's Advance",
        category: SpellCategory::Mobility,
        cd_ms: 45_000,
        requires: SpellRequires::Base,
        replaced_by: &[123412],
        modifiers: &[CooldownModifier {
            entries: &[126015],
            extra_charges: 1,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[251, 252],
        id: 444347,
        name: "Death Charge",
        category: SpellCategory::Mobility,
        cd_ms: 45_000,
        requires: SpellRequires::Entry,
        entries: &[123412],
        modifiers: &[CooldownModifier {
            entries: &[126015],
            extra_charges: 1,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[250, 251, 252],
        id: 212552,
        name: "Wraith Walk",
        category: SpellCategory::Mobility,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[133518],
        ..SpellDef::DEFAULT
    },
];

pub const DEATH_SAVES: &[DeathSave] = &[
    DeathSave {
        rule: DeathRule::D2,
        specs: &[250, 251, 252],
        id: 48792,
        name: "Icebound Fortitude",
        cd_ms: 120_000,
        entries: &[96210],
        stunned: true,
        reduction: 30,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D2,
        specs: &[250, 251, 252],
        id: 48707,
        name: "Anti-Magic Shell",
        cd_ms: 60_000,
        modifier: 96174,
        adjusted_ms: 40_000,
        kind: DamageKind::Magic,
        uncertain: true,
        shared_cast_ids: &[410358],
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D2,
        specs: &[250, 251, 252],
        id: 51052,
        name: "Anti-Magic Zone",
        cd_ms: 240_000,
        entries: &[96194],
        modifier: 96176,
        adjusted_ms: 180_000,
        kind: DamageKind::Magic,
        aura_ids: &[145629],
        uncertain: true,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D2,
        specs: &[250],
        id: 55233,
        name: "Vampiric Blood",
        cd_ms: 90_000,
        entries: &[96308],
        uncertain: true,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D2,
        specs: &[250],
        id: 49028,
        name: "Dancing Rune Weapon",
        cd_ms: 120_000,
        entries: &[96269],
        modifier: 96260,
        adjusted_ms: 90_000,
        aura_ids: &[81256],
        kind: DamageKind::Melee,
        uncertain: true,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D2,
        specs: &[250, 251, 252],
        id: 48743,
        name: "Death Pact",
        cd_ms: 120_000,
        entries: &[96204],
        modifier: 136525,
        adjusted_ms: 90_000,
        uncertain: true,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D3,
        specs: &[250, 251, 252],
        id: 51052,
        name: "Anti-Magic Zone",
        cd_ms: 240_000,
        entries: &[96194],
        modifier: 96176,
        adjusted_ms: 180_000,
        range: 30,
        kind: DamageKind::Magic,
        aura_ids: &[145629],
        uncertain: true,
        ..DeathSave::DEFAULT
    },
];

pub const CLASS: ClassDef = ClassDef {
    id: ClassId::DeathKnight,
    name: "Death Knight",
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
    fn ams_shared_cast_id_consumes_cooldown_and_ignores_physical() {
        let log = arena([(252, "", ""), (260, "", ""), (260, "", ""), (260, "", "")]);
        let ready = run_round(&(log.clone() + &kill(0, 4)));
        assert!(ready.death_findings.iter().any(|d| d.spell_id == 48707));

        // Shared Spellwarden cast ID 410358 consumes AMS cooldown.
        let spent = run_round(&(log.clone() + &cast(3, 0, 410358) + &kill(0, 4)));
        assert!(spent.death_findings.iter().all(|d| d.spell_id != 48707));

        // Wrong school (Physical = 1) does NOT trigger AMS.
        let phys = run_round(&(log + &kill(0, 1)));
        assert!(phys.death_findings.iter().all(|d| d.spell_id != 48707));
    }

    #[test]
    fn icebound_fortitude_usable_while_stunned_and_amz_aura_suppresses_d3() {
        let dk = arena([
            (251, "(1,96210,1),(2,96194,1)", ""),
            (267, "", ""),
            (256, "", ""),
            (260, "", ""),
        ]);
        // Positive: IBF fires even while stunned (Kidney Shot 408).
        let stunned = run_round(
            &(dk.clone() + &aura_applied(6, 1, 0, 408, "Kidney Shot") + &kill(0, 1)),
        );
        assert!(
            stunned
                .death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D2 && d.spell_id == 48792)
        );

        // Positive: AMZ D3 fires on ally magic death within 30 yd.
        let amz_ready = run_round(
            &(dk.clone()
                + &pos(9, 0, 0.0, 0.0)
                + &pos(9, 2, 15.0, 0.0)
                + &kill(2, 4)),
        );
        assert!(
            amz_ready
                .death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D3 && d.spell_id == 51052)
        );

        // Negative: AMZ buff aura 145629 already active on ally suppresses AMZ D3.
        let amz_active = run_round(
            &(dk + &pos(9, 0, 0.0, 0.0)
                + &pos(9, 2, 15.0, 0.0)
                + &aura_applied(7, 0, 2, 145629, "Anti-Magic Zone")
                + &kill(2, 4)),
        );
        assert!(amz_active.death_findings.iter().all(|d| d.spell_id != 51052));
    }

    #[test]
    fn mind_freeze_kick_modifiers_unused_finding_and_death_charge_replacement() {
        // Unholy with Mind Freeze (96213), Death's Echo (126015), Dark Transformation (96322),
        // Anti-Magic Barrier (96174), Death Charge (123412 replaces Death's Advance),
        // PvP Spellwarden (410320) & Strangulate (47476).
        let log = arena([
            (
                252,
                "(1,96213,1),(2,126015,1),(3,96322,1),(4,96174,1),(5,123412,1)",
                "0,410320,47476",
            ),
            (267, "", ""),
            (256, "", ""),
            (260, "", ""),
        ]) + &hit(5, 1, 1)
            + &cast_start(10, 1, 0, 5782, "Fear")
            + &cast_on(11, 0, 1, 47528, "Mind Freeze")
            + &interrupt(11, 0, 1, 47528, "Mind Freeze", 5782, "Fear")
            + &end_match(80, 0);
        let r = run_round(&log);

        // Mind Freeze landed kick tracked.
        assert_eq!(r.kicks.len(), 1);
        assert!(r.kicks[0].landed);

        // AMS CD: 60s - 20s (Anti-Magic Barrier) - 10s (Spellwarden) = 30s.
        let ams = r.cooldowns.iter().find(|c| c.id == 48707).unwrap();
        assert_eq!(ams.cd_ms, 30_000);

        // Death Grip has 2 charges from Death's Echo.
        let grip = r.cooldowns.iter().find(|c| c.id == 49576).unwrap();
        assert_eq!(grip.charges, 2);

        // Death Charge (123412) replaces Death's Advance (48265) when uncast.
        assert!(r.cooldowns.iter().any(|c| c.id == 444347));
        assert!(r.cooldowns.iter().all(|c| c.id != 48265));

        // Priority-2 unused spell flagged after >= 60 s active combat.
        assert!(
            r.findings
                .iter()
                .any(|f| f.fact.contains("No Strangulate cast")
                    || f.fact.contains("No Death Grip cast")
                    || f.fact.contains("No Dark Transformation cast"))
        );

        // Situational Chains of Ice never emits unused finding.
        assert!(
            r.findings
                .iter()
                .all(|f| !f.fact.contains("Chains of Ice"))
        );

        // Untalented Asphyxiate does not false-positive in cooldowns.
        assert!(r.cooldowns.iter().all(|c| c.id != 221562));
    }

    #[test]
    fn r17_death_pact_d2_fires_uncertain_when_talented_and_free() {
        let talented = arena([
            (251, "(1,96204,1)", ""),
            (260, "", ""),
            (260, "", ""),
            (260, "", ""),
        ]);
        let r = run_round(&(talented.clone() + &kill(0, 1)));
        let dp = r
            .death_findings
            .iter()
            .find(|d| d.rule == DeathRule::D2 && d.spell_id == 48743)
            .expect("talented Death Pact must fire as D2");
        assert_eq!(dp.finding.confidence, "Low");

        // Untalented stays silent.
        let untalented = arena([(251, "", ""), (260, "", ""), (260, "", ""), (260, "", "")]);
        assert!(
            run_round(&(untalented + &kill(0, 1)))
                .death_findings
                .iter()
                .all(|d| d.spell_id != 48743)
        );
    }
}
