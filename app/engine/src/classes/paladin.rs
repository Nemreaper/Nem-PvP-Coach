//! Paladin (Holy 65, Protection 66, Retribution 70).
//!
//! Verified against Retail 12.1.5 / 12.1.7 DBC spell tables, talent trees, PvP builds,
//! `death-v1.json` (SimC 12.1.7.71423), `PaladinHoly.csv`, and live 12.1.7 arena combat logs.

use super::{
    ClassAuras, ClassDef, ClassId, CooldownModifier, DamageKind, DeathSave, SpecDef, SpecRole,
    SpellCategory, SpellDef, SpellRequires,
};
use crate::DeathRule;

pub const SPECS: &[SpecDef] = &[
    SpecDef {
        id: 65,
        class: ClassId::Paladin,
        class_name: "Paladin",
        name: "Holy",
        role: SpecRole::Healer,
        i6_core_controls: &["Hammer of Justice", "Blinding Light", "Searing Glare"],
    },
    SpecDef {
        id: 66,
        class: ClassId::Paladin,
        class_name: "Paladin",
        name: "Protection",
        role: SpecRole::Tank,
        i6_core_controls: &[
            "Hammer of Justice",
            "Blinding Light",
            "Searing Glare",
            "Shield of Virtue",
        ],
    },
    SpecDef {
        id: 70,
        class: ClassId::Paladin,
        class_name: "Paladin",
        name: "Retribution",
        role: SpecRole::MeleeDps,
        i6_core_controls: &[
            "Hammer of Justice",
            "Blinding Light",
            "Blessing of Sanctuary",
            "Searing Glare",
        ],
    },
];

pub const SPELLS: &[SpellDef] = &[
    // --- Kick (Protection & Retribution only; Holy has no Rebuke in Midnight 12.x) ---
    SpellDef {
        specs: &[66, 70],
        id: 96231,
        name: "Rebuke",
        category: SpellCategory::Kick,
        cd_ms: 15_000,
        range: 5,
        requires: SpellRequires::Entry,
        entries: &[102591, 136594],
        ..SpellDef::DEFAULT
    },
    // --- Controls ---
    SpellDef {
        specs: &[65, 66, 70],
        id: 853,
        name: "Hammer of Justice",
        category: SpellCategory::Control,
        cd_ms: 45_000,
        requires: SpellRequires::Base,
        priority: 2,
        modifiers: &[CooldownModifier {
            // Fist of Justice (-15 s)
            entries: &[136487],
            delta_ms: -15_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[65, 66, 70],
        id: 115750,
        name: "Blinding Light",
        category: SpellCategory::Control,
        cd_ms: 90_000,
        requires: SpellRequires::Entry,
        entries: &[102584],
        priority: 2,
        aura_ids: &[105421],
        modifiers: &[CooldownModifier {
            // Light's Countenance (-15 s)
            entries: &[128247],
            delta_ms: -15_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[65, 66, 70],
        id: 410126,
        name: "Searing Glare",
        category: SpellCategory::Control,
        cd_ms: 60_000,
        requires: SpellRequires::Pvp,
        priority: 2,
        aura_ids: &[410201],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[70],
        id: 210256,
        name: "Blessing of Sanctuary",
        category: SpellCategory::Control,
        cd_ms: 60_000,
        requires: SpellRequires::Pvp,
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[66],
        id: 215652,
        name: "Shield of Virtue",
        category: SpellCategory::Control,
        cd_ms: 45_000,
        requires: SpellRequires::Pvp,
        priority: 2,
        aura_ids: &[217824],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[65, 66, 70],
        id: 10326,
        name: "Turn Evil",
        category: SpellCategory::Control,
        cd_ms: 15_000,
        requires: SpellRequires::Entry,
        entries: &[102623],
        situational: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[65],
        id: 4987,
        name: "Cleanse",
        category: SpellCategory::Control,
        cd_ms: 8_000,
        requires: SpellRequires::Base,
        situational: true,
        modifiers: &[CooldownModifier {
            // PvP: Cleanse the Weak (+4 s)
            pvp: Some(199330),
            delta_ms: 4_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[66, 70],
        id: 213644,
        name: "Cleanse Toxins",
        category: SpellCategory::Control,
        cd_ms: 8_000,
        requires: SpellRequires::Entry,
        entries: &[102476],
        situational: true,
        ..SpellDef::DEFAULT
    },
    // --- Defensives ---
    SpellDef {
        specs: &[65, 66, 70],
        id: 642,
        name: "Divine Shield",
        category: SpellCategory::Defense,
        cd_ms: 300_000,
        requires: SpellRequires::Base,
        modifiers: &[
            CooldownModifier {
                // Unbreakable Spirit (-30%)
                entries: &[102603],
                percent: 70,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                // Protection: Uther's Counsel (-15%)
                entries: &[137857],
                percent: 85,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[65, 66, 70],
        id: 1022,
        name: "Blessing of Protection",
        category: SpellCategory::Defense,
        cd_ms: 300_000,
        requires: SpellRequires::Entry,
        entries: &[102604],
        modifiers: &[
            CooldownModifier {
                // Improved Blessing of Protection (-60 s)
                entries: &[102606],
                delta_ms: -60_000,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                // Protection: Uther's Counsel (-15%)
                entries: &[137857],
                percent: 85,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                // Protection PvP: Sacred Duty (-33%)
                pvp: Some(216853),
                percent: 67,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[66],
        id: 204018,
        name: "Blessing of Spellwarding",
        category: SpellCategory::Defense,
        cd_ms: 300_000,
        requires: SpellRequires::Entry,
        entries: &[111886],
        modifiers: &[CooldownModifier {
            entries: &[102606],
            delta_ms: -60_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[65, 70],
        id: 204018,
        name: "Blessing of Spellwarding",
        category: SpellCategory::Defense,
        cd_ms: 300_000,
        requires: SpellRequires::Pvp,
        modifiers: &[CooldownModifier {
            entries: &[102606],
            delta_ms: -60_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[65, 66, 70],
        id: 633,
        name: "Lay on Hands",
        category: SpellCategory::Defense,
        cd_ms: 600_000,
        requires: SpellRequires::Entry,
        entries: &[102583],
        cast_aliases: &[471195],
        modifiers: &[
            CooldownModifier {
                // Unbreakable Spirit (-30%)
                entries: &[102603],
                percent: 70,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                // Holy: Tirion's Devotion (-40%)
                entries: &[102556],
                percent: 60,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                // Protection: Uther's Counsel (-15%)
                entries: &[137857],
                percent: 85,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[65],
        id: 6940,
        name: "Blessing of Sacrifice",
        category: SpellCategory::Defense,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[102602],
        cast_aliases: &[199448],
        modifiers: &[CooldownModifier {
            // Holy: Sacrifice of the Just (-15 s)
            entries: &[102595],
            delta_ms: -15_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[66, 70],
        id: 6940,
        name: "Blessing of Sacrifice",
        category: SpellCategory::Defense,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[102602],
        modifiers: &[
            CooldownModifier {
                // Prot/Ret: Sacrifice of the Just (-60 s)
                entries: &[102595],
                delta_ms: -60_000,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                // Protection PvP: Sacred Duty (-33%)
                pvp: Some(216853),
                percent: 67,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[65, 70],
        id: 498,
        name: "Divine Protection",
        category: SpellCategory::Defense,
        cd_ms: 60_000,
        requires: SpellRequires::Base,
        cast_aliases: &[403876],
        modifiers: &[CooldownModifier {
            entries: &[102603],
            percent: 70,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[66],
        id: 31850,
        name: "Ardent Defender",
        category: SpellCategory::Defense,
        cd_ms: 90_000,
        requires: SpellRequires::Entry,
        entries: &[102445],
        modifiers: &[CooldownModifier {
            entries: &[102603],
            percent: 70,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[66],
        id: 86659,
        name: "Guardian of Ancient Kings",
        category: SpellCategory::Defense,
        cd_ms: 180_000,
        requires: SpellRequires::Entry,
        entries: &[102456],
        aura_ids: &[393108],
        modifiers: &[CooldownModifier {
            // Empyrean Authority (+1 charge)
            entries: &[128278],
            extra_charges: 1,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[66],
        id: 228049,
        name: "Guardian of the Forgotten Queen",
        category: SpellCategory::Defense,
        cd_ms: 240_000,
        requires: SpellRequires::Pvp,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[65],
        id: 31821,
        name: "Aura Mastery",
        category: SpellCategory::Defense,
        cd_ms: 180_000,
        requires: SpellRequires::Entry,
        entries: &[102548],
        modifiers: &[
            CooldownModifier {
                // Unwavering Spirit (-30 s)
                entries: &[102547],
                delta_ms: -30_000,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                // PvP: Divine Vision (-30 s)
                pvp: Some(199324),
                delta_ms: -30_000,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[65, 66],
        id: 432459,
        name: "Holy Armaments",
        category: SpellCategory::Defense,
        cd_ms: 60_000,
        charges: 2,
        requires: SpellRequires::Entry,
        entries: &[136795, 117882],
        cast_aliases: &[432472],
        aura_ids: &[432496, 432502],
        modifiers: &[CooldownModifier {
            // Lightsmith: Forewarning (-20%)
            entries: &[117876],
            percent: 80,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    // --- Offense / Major Throughput ---
    SpellDef {
        specs: &[65],
        id: 31884,
        name: "Avenging Wrath",
        category: SpellCategory::Offense,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[102569],
        priority: 2,
        modifiers: &[CooldownModifier {
            // Call of the Righteous (-15 s)
            entries: &[102572],
            delta_ms: -15_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[66],
        id: 31884,
        name: "Avenging Wrath",
        category: SpellCategory::Offense,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[102448],
        replaced_by: &[102466],
        priority: 2,
        modifiers: &[CooldownModifier {
            // Righteous Protector (-50%)
            entries: &[102440],
            percent: 50,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[70],
        id: 31884,
        name: "Avenging Wrath",
        category: SpellCategory::Offense,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[102519],
        replaced_by: &[102525],
        priority: 2,
        cast_aliases: &[454351],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[65],
        id: 216331,
        name: "Avenging Crusader",
        category: SpellCategory::Offense,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[102568],
        priority: 2,
        modifiers: &[CooldownModifier {
            // Call of the Righteous (-7.5 s)
            entries: &[102572],
            delta_ms: -7_500,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[66],
        id: 389539,
        name: "Sentinel",
        category: SpellCategory::Offense,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[102466],
        priority: 2,
        modifiers: &[CooldownModifier {
            // Righteous Protector (-50%)
            entries: &[102440],
            percent: 50,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[65],
        id: 375576,
        name: "Divine Toll",
        category: SpellCategory::Offense,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[102465],
        priority: 2,
        modifiers: &[CooldownModifier {
            // Quickened Invocation (-15 s)
            entries: &[115465],
            delta_ms: -15_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[66],
        id: 375576,
        name: "Divine Toll",
        category: SpellCategory::Offense,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[136496],
        priority: 2,
        modifiers: &[CooldownModifier {
            // Quickened Invocation (-15 s)
            entries: &[115168],
            delta_ms: -15_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[70],
        id: 375576,
        name: "Divine Toll",
        category: SpellCategory::Offense,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[135564],
        priority: 2,
        modifiers: &[CooldownModifier {
            // Quickened Invocation (-30 s)
            entries: &[115467],
            delta_ms: -30_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[65],
        id: 114165,
        name: "Holy Prism",
        category: SpellCategory::Offense,
        cd_ms: 45_000,
        requires: SpellRequires::Entry,
        entries: &[133480],
        priority: 2,
        modifiers: &[CooldownModifier {
            // Quickened Invocation (-15 s)
            entries: &[115465],
            delta_ms: -15_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[70],
        id: 255937,
        name: "Wake of Ashes",
        category: SpellCategory::Offense,
        cd_ms: 30_000,
        requires: SpellRequires::Entry,
        entries: &[102497],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[70],
        id: 343527,
        name: "Execution Sentence",
        category: SpellCategory::Offense,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[115435],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[66],
        id: 31935,
        name: "Avenger's Shield",
        category: SpellCategory::Offense,
        cd_ms: 15_000,
        requires: SpellRequires::Entry,
        entries: &[102471],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[66, 70],
        id: 427453,
        name: "Hammer of Light",
        category: SpellCategory::Offense,
        cd_ms: 0,
        requires: SpellRequires::Entry,
        entries: &[117813],
        conditional: true,
        ..SpellDef::DEFAULT
    },
    // --- Mobility ---
    SpellDef {
        specs: &[65, 66, 70],
        id: 1044,
        name: "Blessing of Freedom",
        category: SpellCategory::Mobility,
        cd_ms: 25_000,
        requires: SpellRequires::Entry,
        entries: &[128251],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[65, 66, 70],
        id: 190784,
        name: "Divine Steed",
        category: SpellCategory::Mobility,
        cd_ms: 45_000,
        requires: SpellRequires::Entry,
        entries: &[102625],
        aura_ids: &[221883, 276111, 276112, 221886],
        modifiers: &[
            CooldownModifier {
                // Cavalier (+1 charge)
                entries: &[102592],
                extra_charges: 1,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                // Divine Spurs (-20%)
                entries: &[128253],
                percent: 80,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
];

pub const DEATH_SAVES: &[DeathSave] = &[
    DeathSave {
        rule: DeathRule::D1,
        specs: &[65, 66, 70],
        id: 642,
        name: "Divine Shield",
        cd_ms: 300_000,
        lock: 25771,
        modifier: 102603,
        adjusted_ms: 210_000,
        stunned: true,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D1,
        specs: &[65, 66, 70],
        id: 1022,
        name: "Blessing of Protection",
        cd_ms: 300_000,
        entries: &[102604],
        kind: DamageKind::Physical,
        lock: 25771,
        modifier: 102606,
        adjusted_ms: 240_000,
        shared_cast_ids: &[204018],
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D1,
        specs: &[66],
        id: 204018,
        name: "Blessing of Spellwarding",
        cd_ms: 300_000,
        entries: &[111886],
        kind: DamageKind::Magic,
        lock: 25771,
        modifier: 102606,
        adjusted_ms: 240_000,
        shared_cast_ids: &[1022],
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D1,
        specs: &[65, 70],
        id: 204018,
        name: "Blessing of Spellwarding",
        cd_ms: 300_000,
        pvp: true,
        kind: DamageKind::Magic,
        lock: 25771,
        modifier: 102606,
        adjusted_ms: 240_000,
        shared_cast_ids: &[1022],
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D2,
        specs: &[65, 66, 70],
        id: 633,
        name: "Lay on Hands",
        cd_ms: 600_000,
        entries: &[102583],
        modifier: 102603,
        adjusted_ms: 420_000,
        lock: 25771,
        uncertain: true,
        shared_cast_ids: &[471195],
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D2,
        specs: &[65, 70],
        id: 498,
        name: "Divine Protection",
        cd_ms: 60_000,
        shared_cast_ids: &[403876],
        modifier: 102603,
        adjusted_ms: 42_000,
        stunned: true,
        reduction: 20,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D2,
        specs: &[66],
        id: 31850,
        name: "Ardent Defender",
        cd_ms: 90_000,
        entries: &[102445],
        modifier: 102603,
        adjusted_ms: 63_000,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D2,
        specs: &[66],
        id: 86659,
        name: "Guardian of Ancient Kings",
        cd_ms: 180_000,
        entries: &[102456],
        second: 128278,
        aura_ids: &[393108],
        reduction: 50,
        replaced_by_pvp: Some(228049),
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D3,
        specs: &[65, 66, 70],
        id: 1022,
        name: "Blessing of Protection",
        cd_ms: 300_000,
        entries: &[102604],
        kind: DamageKind::Physical,
        lock: 25771,
        modifier: 102606,
        adjusted_ms: 240_000,
        shared_cast_ids: &[204018],
        range: 40,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D3,
        specs: &[66],
        id: 204018,
        name: "Blessing of Spellwarding",
        cd_ms: 300_000,
        entries: &[111886],
        kind: DamageKind::Magic,
        lock: 25771,
        modifier: 102606,
        adjusted_ms: 240_000,
        shared_cast_ids: &[1022],
        range: 40,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D3,
        specs: &[65, 70],
        id: 204018,
        name: "Blessing of Spellwarding",
        cd_ms: 300_000,
        pvp: true,
        kind: DamageKind::Magic,
        lock: 25771,
        modifier: 102606,
        adjusted_ms: 240_000,
        shared_cast_ids: &[1022],
        range: 40,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D3,
        specs: &[65, 66, 70],
        id: 633,
        name: "Lay on Hands",
        cd_ms: 600_000,
        entries: &[102583],
        modifier: 102603,
        adjusted_ms: 420_000,
        lock: 25771,
        uncertain: true,
        range: 40,
        shared_cast_ids: &[471195],
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D3,
        specs: &[65, 66, 70],
        id: 6940,
        name: "Blessing of Sacrifice",
        cd_ms: 120_000,
        entries: &[102602],
        shared_cast_ids: &[199448],
        range: 40,
        modifier: 102595,
        adjusted_ms: 60_000,
        reduction: 30,
        uncertain: true,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D3,
        specs: &[66],
        id: 228049,
        name: "Guardian of the Forgotten Queen",
        cd_ms: 240_000,
        pvp: true,
        range: 40,
        shared_cast_ids: &[86659],
        uncertain: true,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D3,
        specs: &[65],
        id: 31821,
        name: "Aura Mastery",
        cd_ms: 180_000,
        entries: &[102548],
        modifier: 102547,
        adjusted_ms: 150_000,
        range: 40,
        uncertain: true,
        ..DeathSave::DEFAULT
    },
];

pub const CLASS: ClassDef = ClassDef {
    id: ClassId::Paladin,
    name: "Paladin",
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
    fn divine_shield_respects_forbearance_lockout_and_spent_cd() {
        let log = arena([(70, "", ""), (260, "", ""), (260, "", ""), (260, "", "")]);
        let r = run_round(&(log.clone() + &kill(0, 1)));
        assert!(
            r.death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D1 && d.spell_id == 642)
        );
        let locked = run_round(
            &(log.clone() + &aura_applied(5, 0, 0, 25771, "Forbearance") + &kill(0, 1)),
        );
        assert!(locked.death_findings.iter().all(|d| d.spell_id != 642));

        let spent = run_round(&(log + &cast(2, 0, 642) + &kill(0, 1)));
        assert!(spent.death_findings.iter().all(|d| d.spell_id != 642));
    }

    #[test]
    fn holy_aura_mastery_d3_and_pvp_spellwarding_gates() {
        // Holy Paladin with Aura Mastery (102548) and PvP Blessing of Spellwarding (204018).
        let holy = arena([
            (65, "(1,102548,1)", "0,204018"),
            (267, "", ""),
            (254, "", ""),
            (260, "", ""),
        ]);
        // Magic kill on ally within 40 yd fires D3 Spellwarding and D3 Aura Mastery.
        let r = run_round(
            &(holy.clone()
                + &pos(9, 0, 0.0, 0.0)
                + &pos(9, 2, 20.0, 0.0)
                + &kill(2, 4)),
        );
        assert!(
            r.death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D3 && d.spell_id == 204018)
        );
        assert!(
            r.death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D3 && d.spell_id == 31821)
        );
        // Physical kill does NOT fire Spellwarding (wrong school).
        let phys = run_round(
            &(holy.clone()
                + &pos(9, 0, 0.0, 0.0)
                + &pos(9, 2, 20.0, 0.0)
                + &kill(2, 1)),
        );
        assert!(phys.death_findings.iter().all(|d| d.spell_id != 204018));

        // Out of 40 yd range suppresses both D3 externals.
        let far = run_round(
            &(holy.clone()
                + &pos(9, 0, 0.0, 0.0)
                + &pos(9, 2, 55.0, 0.0)
                + &kill(2, 4)),
        );
        assert!(far.death_findings.iter().all(|d| d.rule != DeathRule::D3));

        // Silenced healer (Strangulate 47476) cannot cast Spellwarding or Aura Mastery.
        let silenced = run_round(
            &(holy
                + &pos(9, 0, 0.0, 0.0)
                + &pos(9, 2, 20.0, 0.0)
                + &aura_applied(7, 1, 0, 47476, "Strangulate")
                + &kill(2, 4)),
        );
        assert!(
            silenced
                .death_findings
                .iter()
                .all(|d| d.rule != DeathRule::D3)
        );
    }

    #[test]
    fn rebuke_kick_retribution_only_modifiers_unused_and_radiant_glory_replacement() {
        // Retribution with Rebuke (136594), Fist of Justice (136487), Avenging Wrath (102519),
        // Radiant Glory (102525 replaces AW), Divine Toll (135564), Quickened Invocation (115467),
        // Cleanse Toxins (102476).
        let log = arena([
            (
                70,
                "(1,136594,1),(2,136487,1),(3,102519,1),(4,102525,1),(5,135564,1),(6,115467,1),(7,102476,1)",
                "",
            ),
            (267, "", ""),
            (256, "", ""),
            (260, "", ""),
        ]) + &hit(5, 1, 1)
            + &cast_start(10, 1, 0, 5782, "Fear")
            + &cast_on(11, 0, 1, 96231, "Rebuke")
            + &interrupt(11, 0, 1, 96231, "Rebuke", 5782, "Fear")
            + &end_match(80, 0);
        let r = run_round(&log);

        assert_eq!(r.kicks.len(), 1);
        assert!(r.kicks[0].landed);

        // Hammer of Justice CD modified by Fist of Justice (-15 s -> 30 s) and flagged unused.
        let hoj = r.cooldowns.iter().find(|c| c.id == 853).unwrap();
        assert_eq!(hoj.cd_ms, 30_000);
        assert!(
            r.findings
                .iter()
                .any(|f| f.fact.contains("No Hammer of Justice cast"))
        );

        // Divine Toll CD modified by Quickened Invocation (-30 s -> 30 s).
        let dt = r.cooldowns.iter().find(|c| c.id == 375576).unwrap();
        assert_eq!(dt.cd_ms, 30_000);

        // Radiant Glory (102525) replaces active Avenging Wrath when uncast.
        assert!(r.cooldowns.iter().all(|c| c.id != 31884));

        // Situational Cleanse Toxins never emits an unused finding.
        assert!(
            r.findings
                .iter()
                .all(|f| !f.fact.contains("Cleanse Toxins"))
        );

        // Holy Paladin (65) does NOT have Rebuke in its tracked spells.
        let holy = run_round(&arena([(65, "", ""), (267, "", ""), (254, "", ""), (260, "", "")]));
        assert!(holy.cooldowns.iter().all(|c| c.id != 96231));
    }
}
