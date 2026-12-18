//! Warrior (Arms 71, Fury 72, Protection 73).
//!
//! Verified against Retail 12.1.5 / 12.1.7 DBC spell tables, talent trees, PvP builds,
//! `death-v1.json` (SimC 12.1.7.71423), and live 12.1.7 arena combat logs.

use super::{
    ClassAuras, ClassDef, ClassId, CooldownModifier, DamageKind, DeathSave, SpecDef, SpecRole,
    SpellCategory, SpellDef, SpellRequires,
};
use crate::DeathRule;

pub const SPECS: &[SpecDef] = &[
    SpecDef {
        id: 71,
        class: ClassId::Warrior,
        class_name: "Warrior",
        name: "Arms",
        role: SpecRole::MeleeDps,
        i6_core_controls: &["Storm Bolt", "Intimidating Shout", "Shockwave", "Disarm"],
    },
    SpecDef {
        id: 72,
        class: ClassId::Warrior,
        class_name: "Warrior",
        name: "Fury",
        role: SpecRole::MeleeDps,
        i6_core_controls: &["Storm Bolt", "Intimidating Shout", "Shockwave", "Disarm"],
    },
    SpecDef {
        id: 73,
        class: ClassId::Warrior,
        class_name: "Warrior",
        name: "Protection",
        role: SpecRole::Tank,
        i6_core_controls: &[
            "Storm Bolt",
            "Intimidating Shout",
            "Shockwave",
            "Shield Charge",
            "Disarm",
        ],
    },
];

pub const SPELLS: &[SpellDef] = &[
    // --- Kicks ---
    SpellDef {
        specs: &[71, 72, 73],
        id: 6552,
        name: "Pummel",
        category: SpellCategory::Kick,
        cd_ms: 15_000,
        range: 5,
        requires: SpellRequires::Base,
        modifiers: &[CooldownModifier {
            // Honed Reflexes (-10%)
            entries: &[118850],
            percent: 90,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[73],
        id: 386071,
        name: "Disrupting Shout",
        category: SpellCategory::Kick,
        cd_ms: 90_000,
        range: 14,
        requires: SpellRequires::Entry,
        entries: &[132886],
        ..SpellDef::DEFAULT
    },
    // --- Controls ---
    SpellDef {
        specs: &[71, 72, 73],
        id: 107570,
        name: "Storm Bolt",
        category: SpellCategory::Control,
        cd_ms: 30_000,
        requires: SpellRequires::Entry,
        entries: &[112198],
        priority: 2,
        aura_ids: &[132169],
        modifiers: &[
            CooldownModifier {
                // Mountain Thane: Storm Bolts (+10 s)
                entries: &[117414],
                delta_ms: 10_000,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                // Honed Reflexes (-10%)
                entries: &[118850],
                percent: 90,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[71, 72, 73],
        id: 5246,
        name: "Intimidating Shout",
        category: SpellCategory::Control,
        cd_ms: 90_000,
        requires: SpellRequires::Entry,
        entries: &[134254],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[71, 72, 73],
        id: 46968,
        name: "Shockwave",
        category: SpellCategory::Control,
        cd_ms: 40_000,
        requires: SpellRequires::Entry,
        entries: &[112242],
        priority: 2,
        aura_ids: &[132168],
        modifiers: &[CooldownModifier {
            // Colossus: Earthquaker (-5 s)
            entries: &[119858],
            delta_ms: -5_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[71, 72, 73],
        id: 236077,
        name: "Disarm",
        category: SpellCategory::Control,
        cd_ms: 45_000,
        requires: SpellRequires::Pvp,
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[73],
        id: 385952,
        name: "Shield Charge",
        category: SpellCategory::Control,
        cd_ms: 45_000,
        requires: SpellRequires::Entry,
        entries: &[112173],
        priority: 2,
        aura_ids: &[385954],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[71, 72, 73],
        id: 12323,
        name: "Piercing Howl",
        category: SpellCategory::Control,
        cd_ms: 90_000,
        requires: SpellRequires::Entry,
        entries: &[136627],
        situational: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[71, 72, 73],
        id: 1715,
        name: "Hamstring",
        category: SpellCategory::Control,
        cd_ms: 0,
        requires: SpellRequires::Base,
        situational: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[71, 72, 73],
        id: 64382,
        name: "Shattering Throw",
        category: SpellCategory::Control,
        cd_ms: 180_000,
        requires: SpellRequires::Entry,
        entries: &[112214],
        situational: true,
        modifiers: &[CooldownModifier {
            // PvP: Demolition (-50%)
            pvp: Some(329033),
            percent: 50,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[71, 72, 73],
        id: 384110,
        name: "Wrecking Throw",
        category: SpellCategory::Control,
        cd_ms: 45_000,
        requires: SpellRequires::Entry,
        entries: &[112215],
        situational: true,
        modifiers: &[CooldownModifier {
            // PvP: Demolition (-50%)
            pvp: Some(329033),
            percent: 50,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[72, 73],
        id: 206572,
        name: "Dragon Charge",
        category: SpellCategory::Control,
        cd_ms: 45_000,
        requires: SpellRequires::Pvp,
        situational: true,
        ..SpellDef::DEFAULT
    },
    // --- Defensives ---
    SpellDef {
        specs: &[71],
        id: 118038,
        name: "Die by the Sword",
        category: SpellCategory::Defense,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[112121],
        modifiers: &[CooldownModifier {
            entries: &[118850],
            percent: 90,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[72],
        id: 184364,
        name: "Enraged Regeneration",
        category: SpellCategory::Defense,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[112264],
        modifiers: &[CooldownModifier {
            entries: &[118850],
            percent: 90,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[73],
        id: 871,
        name: "Shield Wall",
        category: SpellCategory::Defense,
        cd_ms: 180_000,
        requires: SpellRequires::Entry,
        entries: &[112156],
        modifiers: &[
            CooldownModifier {
                // Defender's Aegis (-60 s, +1 charge)
                entries: &[112174],
                delta_ms: -60_000,
                extra_charges: 1,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                entries: &[118850],
                percent: 90,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[71, 72, 73],
        id: 97462,
        name: "Rallying Cry",
        category: SpellCategory::Defense,
        cd_ms: 180_000,
        requires: SpellRequires::Entry,
        entries: &[112188],
        aura_ids: &[97463],
        modifiers: &[CooldownModifier {
            // PvP: Master and Commander (-120 s)
            pvp: Some(235941),
            delta_ms: -120_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[71, 72, 73],
        id: 23920,
        name: "Spell Reflection",
        category: SpellCategory::Defense,
        cd_ms: 25_000,
        requires: SpellRequires::Entry,
        entries: &[112253],
        aura_ids: &[385391],
        modifiers: &[
            CooldownModifier {
                // PvP: Rebound (+10 s)
                pvp: Some(213915),
                delta_ms: 10_000,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                entries: &[118850],
                percent: 90,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[71, 72, 73],
        id: 202168,
        name: "Impending Victory",
        category: SpellCategory::Defense,
        cd_ms: 25_000,
        requires: SpellRequires::Entry,
        entries: &[112183],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[71, 72, 73],
        id: 18499,
        name: "Berserker Rage",
        category: SpellCategory::Defense,
        cd_ms: 60_000,
        requires: SpellRequires::Base,
        replaced_by: &[112211],
        modifiers: &[CooldownModifier {
            // Fearless (-50%)
            entries: &[112210],
            percent: 50,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[71, 72, 73],
        id: 384100,
        name: "Berserker Shout",
        category: SpellCategory::Defense,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[112211],
        aura_ids: &[384102],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[71, 72, 73],
        id: 386208,
        name: "Defensive Stance",
        category: SpellCategory::Defense,
        cd_ms: 3_000,
        requires: SpellRequires::Base,
        situational: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[71],
        id: 1277297,
        name: "Ignore Pain",
        category: SpellCategory::Defense,
        cd_ms: 0,
        requires: SpellRequires::Entry,
        entries: &[136701],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[73],
        id: 190456,
        name: "Ignore Pain",
        category: SpellCategory::Defense,
        cd_ms: 1_000,
        requires: SpellRequires::Entry,
        entries: &[112149],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[73],
        id: 1160,
        name: "Demoralizing Shout",
        category: SpellCategory::Defense,
        cd_ms: 45_000,
        requires: SpellRequires::Entry,
        entries: &[112159],
        modifiers: &[CooldownModifier {
            // PvP: Morale Killer (-15 s)
            pvp: Some(199023),
            delta_ms: -15_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[73],
        id: 2565,
        name: "Shield Block",
        category: SpellCategory::Defense,
        cd_ms: 16_000,
        requires: SpellRequires::Base,
        aura_ids: &[132404],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[71, 72],
        id: 1244088,
        name: "Interpose",
        category: SpellCategory::Defense,
        cd_ms: 30_000,
        requires: SpellRequires::Entry,
        entries: &[134213, 134216],
        modifiers: &[CooldownModifier {
            entries: &[118850],
            percent: 90,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    // --- Offense ---
    SpellDef {
        specs: &[71, 72, 73],
        id: 107574,
        name: "Avatar",
        category: SpellCategory::Offense,
        cd_ms: 90_000,
        requires: SpellRequires::Entry,
        entries: &[136703, 112285, 112305],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[71],
        id: 167105,
        name: "Colossus Smash",
        category: SpellCategory::Offense,
        cd_ms: 45_000,
        requires: SpellRequires::Entry,
        entries: &[112144],
        priority: 2,
        aura_ids: &[208086],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[71],
        id: 260708,
        name: "Sweeping Strikes",
        category: SpellCategory::Offense,
        cd_ms: 30_000,
        requires: SpellRequires::Base,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[71, 72],
        id: 227847,
        name: "Bladestorm",
        category: SpellCategory::Offense,
        cd_ms: 90_000,
        requires: SpellRequires::Entry,
        entries: &[112314, 112284],
        priority: 2,
        cast_aliases: &[446035],
        aura_ids: &[446035],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[71, 73],
        id: 228920,
        name: "Ravager",
        category: SpellCategory::Offense,
        cd_ms: 90_000,
        requires: SpellRequires::Entry,
        entries: &[136702, 132880],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[71, 73],
        id: 436358,
        name: "Demolish",
        category: SpellCategory::Offense,
        cd_ms: 30_000,
        requires: SpellRequires::Entry,
        entries: &[117415],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[72],
        id: 1719,
        name: "Recklessness",
        category: SpellCategory::Offense,
        cd_ms: 90_000,
        requires: SpellRequires::Entry,
        entries: &[112281],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[72],
        id: 385059,
        name: "Odyn's Fury",
        category: SpellCategory::Offense,
        cd_ms: 45_000,
        requires: SpellRequires::Entry,
        entries: &[136735],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[71, 72, 73],
        id: 376079,
        name: "Champion's Spear",
        category: SpellCategory::Offense,
        cd_ms: 90_000,
        requires: SpellRequires::Entry,
        entries: &[112247],
        priority: 2,
        cast_aliases: &[1271980],
        aura_ids: &[376080],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[72],
        id: 199261,
        name: "Death Wish",
        category: SpellCategory::Offense,
        cd_ms: 4_000,
        requires: SpellRequires::Pvp,
        ..SpellDef::DEFAULT
    },
    // --- Mobility ---
    SpellDef {
        specs: &[71, 72, 73],
        id: 100,
        name: "Charge",
        category: SpellCategory::Mobility,
        cd_ms: 20_000,
        requires: SpellRequires::Base,
        modifiers: &[CooldownModifier {
            // Double Time (+1 charge, -3 s)
            entries: &[112249],
            delta_ms: -3_000,
            extra_charges: 1,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[71, 72, 73],
        id: 6544,
        name: "Heroic Leap",
        category: SpellCategory::Mobility,
        cd_ms: 45_000,
        requires: SpellRequires::Entry,
        entries: &[112208],
        cast_aliases: &[52174],
        modifiers: &[CooldownModifier {
            // Bounding Stride (-15 s)
            entries: &[112219],
            delta_ms: -15_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[71, 72, 73],
        id: 3411,
        name: "Intervene",
        category: SpellCategory::Mobility,
        cd_ms: 30_000,
        requires: SpellRequires::Entry,
        entries: &[112186, 134214, 134217],
        modifiers: &[
            CooldownModifier {
                // PvP: Safeguard (+1 charge, +10 s)
                pvp: Some(424654),
                delta_ms: 10_000,
                extra_charges: 1,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                entries: &[118850],
                percent: 90,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
];

pub const DEATH_SAVES: &[DeathSave] = &[
    DeathSave {
        rule: DeathRule::D2,
        specs: &[71],
        id: 118038,
        name: "Die by the Sword",
        cd_ms: 120_000,
        entries: &[112121],
        modifier: 118850,
        adjusted_ms: 108_000,
        reduction: 30,
        requires_weapon: true,
        while_silenced: true,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D2,
        specs: &[72],
        id: 184364,
        name: "Enraged Regeneration",
        cd_ms: 120_000,
        entries: &[112264],
        modifier: 118850,
        adjusted_ms: 108_000,
        stunned: true,
        reduction: 30,
        while_silenced: true,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D2,
        specs: &[73],
        id: 871,
        name: "Shield Wall",
        cd_ms: 180_000,
        entries: &[112156],
        modifier: 112174,
        adjusted_ms: 120_000,
        second: 112174,
        reduction: 40,
        requires_weapon: true,
        while_silenced: true,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D2,
        specs: &[71, 72, 73],
        id: 97462,
        name: "Rallying Cry",
        cd_ms: 180_000,
        entries: &[112188],
        aura_ids: &[97463],
        uncertain: true,
        while_silenced: true,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D3,
        specs: &[71, 72, 73],
        id: 97462,
        name: "Rallying Cry",
        cd_ms: 180_000,
        entries: &[112188],
        aura_ids: &[97463],
        range: 40,
        uncertain: true,
        while_silenced: true,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D3,
        specs: &[71, 72, 73],
        id: 3411,
        name: "Intervene",
        cd_ms: 30_000,
        entries: &[112186, 134214, 134217],
        range: 25,
        kind: DamageKind::Melee,
        uncertain: true,
        while_silenced: true,
        ..DeathSave::DEFAULT
    },
];

pub const CLASS: ClassDef = ClassDef {
    id: ClassId::Warrior,
    name: "Warrior",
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
    fn die_by_the_sword_requires_talent_and_is_blocked_by_disarm() {
        let arms = arena([
            (71, "(1,112121,1)", ""),
            (260, "", ""),
            (260, "", ""),
            (260, "", ""),
        ]);
        let r = run_round(&(arms.clone() + &kill(0, 1)));
        assert!(
            r.death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D2 && d.spell_id == 118038)
        );
        let disarmed = run_round(
            &(arms + &aura_applied(6, 1, 0, 236077, "Disarm") + &kill(0, 1)),
        );
        assert!(disarmed.death_findings.is_empty());

        // Negative: untalented Arms warrior does NOT false-positive.
        let untalented = arena([(71, "", ""), (260, "", ""), (260, "", ""), (260, "", "")]);
        let r_un = run_round(&(untalented + &kill(0, 1)));
        assert!(r_un.death_findings.is_empty());
    }

    #[test]
    fn enraged_regeneration_fires_while_stunned_and_not_when_spent() {
        let fury = arena([
            (72, "(1,112264,1)", ""),
            (260, "", ""),
            (260, "", ""),
            (260, "", ""),
        ]);
        // Positive: usable while stunned (Kidney Shot 408).
        let stunned = run_round(
            &(fury.clone() + &aura_applied(6, 1, 0, 408, "Kidney Shot") + &kill(0, 1)),
        );
        assert!(
            stunned
                .death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D2 && d.spell_id == 184364)
        );
        // Negative: spent CD suppresses finding.
        let spent = run_round(&(fury + &cast(2, 0, 184364) + &kill(0, 1)));
        assert!(spent.death_findings.is_empty());
    }

    #[test]
    fn shield_wall_defenders_aegis_second_charge_and_intervene_d3_range() {
        // Protection with Shield Wall (112156) + Defender's Aegis (112174) has 2 charges.
        let prot = arena([
            (73, "(1,112156,1),(2,112174,1)", ""),
            (260, "", ""),
            (260, "", ""),
            (260, "", ""),
        ]);
        // Casting once still leaves a second charge ready.
        let one_used = run_round(&(prot + &cast(2, 0, 871) + &kill(0, 1)));
        assert!(
            one_used
                .death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D2 && d.spell_id == 871)
        );

        // Intervene D3 on ally melee death within 25 yd vs out of range.
        let with_intervene = arena([
            (71, "(1,134217,1)", ""),
            (260, "", ""),
            (256, "", ""),
            (260, "", ""),
        ]);
        let in_range = run_round(
            &(with_intervene.clone()
                + &pos(9, 0, 0.0, 0.0)
                + &pos(9, 2, 15.0, 0.0)
                + &melee(8, 2)
                + &melee(10, 2)
                + &died(10, 2)),
        );
        assert!(
            in_range
                .death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D3 && d.spell_id == 3411)
        );
        let out_of_range = run_round(
            &(with_intervene
                + &pos(9, 0, 0.0, 0.0)
                + &pos(9, 2, 40.0, 0.0)
                + &melee(8, 2)
                + &melee(10, 2)
                + &died(10, 2)),
        );
        assert!(
            out_of_range
                .death_findings
                .iter()
                .all(|d| d.spell_id != 3411)
        );
    }

    #[test]
    fn pummel_kick_tracking_modifiers_unused_finding_and_situational_suppression() {
        // Arms with Storm Bolt (112198), Honed Reflexes (118850), Berserker Shout (112211),
        // Double Time (112249), Bounding Stride (112219), Heroic Leap (112208).
        let log = arena([
            (
                71,
                "(1,112198,1),(2,118850,1),(3,112211,1),(4,112249,1),(5,112219,1),(6,112208,1)",
                "",
            ),
            (267, "", ""),
            (256, "", ""),
            (260, "", ""),
        ]) + &hit(5, 1, 1)
            + &cast_start(10, 1, 0, 5782, "Fear")
            + &cast_on(11, 0, 1, 6552, "Pummel")
            + &interrupt(11, 0, 1, 6552, "Pummel", 5782, "Fear")
            + &cast(20, 0, 52174) // Heroic Leap cast alias
            + &end_match(80, 0);
        let r = run_round(&log);

        // Kick landed tracked.
        assert_eq!(r.kicks.len(), 1);
        assert!(r.kicks[0].landed);

        // Talent modifiers resolved accurately.
        let pummel = r.cooldowns.iter().find(|c| c.id == 6552).unwrap();
        assert_eq!(pummel.cd_ms, 13_500);
        let charge = r.cooldowns.iter().find(|c| c.id == 100).unwrap();
        assert_eq!((charge.cd_ms, charge.charges), (17_000, 2));
        let leap = r.cooldowns.iter().find(|c| c.id == 6544).unwrap();
        assert_eq!((leap.cd_ms, leap.uses), (30_000, 1));

        // Berserker Shout (112211) suppresses replaced Berserker Rage (18499).
        assert!(r.cooldowns.iter().any(|c| c.id == 384100));
        assert!(r.cooldowns.iter().all(|c| c.id != 18499));

        // Priority-2 Storm Bolt unused for >= 60 s active combat emits unused finding.
        assert!(
            r.findings
                .iter()
                .any(|f| f.fact.contains("No Storm Bolt cast"))
        );

        // Situational Hamstring never emits unused finding.
        assert!(r.findings.iter().all(|f| !f.fact.contains("Hamstring")));

        // Untalented Avatar does not appear in cooldowns.
        assert!(r.cooldowns.iter().all(|c| c.id != 107574));
    }

    #[test]
    fn rallying_cry_d2_d3_respects_aura_97463_range_and_pummel_precog() {
        let log = arena([
            (71, "(1,112188,1)", ""),
            (267, "", ""),
            (256, "", ""),
            (260, "", ""),
        ]);
        // Positive: Rallying Cry D3 fires on ally death within 40 yd.
        let near = run_round(
            &(log.clone()
                + &pos(9, 0, 0.0, 0.0)
                + &pos(9, 2, 20.0, 0.0)
                + &kill(2, 1)),
        );
        assert!(
            near.death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D3 && d.spell_id == 97462)
        );
        // Negative: active Rallying Cry buff aura 97463 suppresses D3.
        let active = run_round(
            &(log.clone()
                + &pos(9, 0, 0.0, 0.0)
                + &pos(9, 2, 20.0, 0.0)
                + &aura_applied(7, 0, 2, 97463, "Rallying Cry")
                + &kill(2, 1)),
        );
        assert!(active.death_findings.iter().all(|d| d.spell_id != 97462));

        // Negative: ally out of 40 yd suppresses Rallying Cry D3.
        let far = run_round(
            &(log.clone()
                + &pos(9, 0, 0.0, 0.0)
                + &pos(9, 2, 55.0, 0.0)
                + &kill(2, 1)),
        );
        assert!(far.death_findings.iter().all(|d| d.spell_id != 97462));

        // Positive: missed Pummel into Precognition (377362) is tracked.
        let precog = run_round(
            &(log
                + &cast_on(10, 0, 1, 6552, "Pummel")
                + &aura_applied(10, 1, 1, 377362, "Precognition")),
        );
        assert_eq!(precog.kicks.len(), 1);
        assert!(!precog.kicks[0].landed);
        assert!(precog.kicks[0].precognition);
    }
}
