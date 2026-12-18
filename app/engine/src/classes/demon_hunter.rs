//! Demon Hunter (Havoc 577, Vengeance 581, Devourer 1480).
//!
//! Verified against Retail 12.1.5 / 12.1.7 DBC spell tables, talent trees (including
//! `demon_hunter_devourer.json`), PvP builds, `death-v1.json` (SimC 12.1.7.71423),
//! `NemDpsAlerts`/`NemTankAlerts`, and live 12.1.7 Devourer arena combat logs.

use super::{
    ClassAuras, ClassDef, ClassId, CooldownModifier, DamageKind, DeathSave, SpecDef, SpecRole,
    SpellCategory, SpellDef, SpellRequires,
};
use crate::DeathRule;

pub const SPECS: &[SpecDef] = &[
    SpecDef {
        id: 577,
        class: ClassId::DemonHunter,
        class_name: "Demon Hunter",
        name: "Havoc",
        role: SpecRole::MeleeDps,
        i6_core_controls: &[
            "Chaos Nova",
            "Imprison",
            "Sigil of Misery",
            "Reverse Magic",
            "Illidan's Grasp",
        ],
    },
    SpecDef {
        id: 581,
        class: ClassId::DemonHunter,
        class_name: "Demon Hunter",
        name: "Vengeance",
        role: SpecRole::Tank,
        i6_core_controls: &[
            "Chaos Nova",
            "Imprison",
            "Sigil of Misery",
            "Sigil of Silence",
            "Sigil of Chains",
            "Reverse Magic",
            "Illidan's Grasp",
        ],
    },
    SpecDef {
        id: 1480,
        class: ClassId::DemonHunter,
        class_name: "Demon Hunter",
        name: "Devourer",
        role: SpecRole::RangedDps,
        i6_core_controls: &["Void Nova", "Imprison", "Sigil of Misery", "Reverse Magic"],
    },
];

pub const SPELLS: &[SpellDef] = &[
    // --- Kick (all 3 specs, including Devourer 1480; base melee 5 yd, extended via Improved Disrupt / Guile) ---
    SpellDef {
        specs: &[577, 581, 1480],
        id: 183752,
        name: "Disrupt",
        category: SpellCategory::Kick,
        cd_ms: 15_000,
        range: 5,
        requires: SpellRequires::Base,
        ..SpellDef::DEFAULT
    },
    // --- Controls ---
    SpellDef {
        specs: &[577, 581],
        id: 179057,
        name: "Chaos Nova",
        category: SpellCategory::Control,
        cd_ms: 45_000,
        requires: SpellRequires::Entry,
        entries: &[112911, 134282],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[1480],
        id: 1234195,
        name: "Void Nova",
        category: SpellCategory::Control,
        cd_ms: 45_000,
        requires: SpellRequires::Entry,
        entries: &[132289],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[577, 581, 1480],
        id: 217832,
        name: "Imprison",
        category: SpellCategory::Control,
        cd_ms: 45_000,
        requires: SpellRequires::Entry,
        entries: &[112927],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[577, 1480],
        id: 207684,
        name: "Sigil of Misery",
        category: SpellCategory::Control,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[112859],
        priority: 2,
        aura_ids: &[207685],
        modifiers: &[
            CooldownModifier {
                // Improved Sigil of Misery (-30 s for Havoc / Devourer)
                entries: &[112858],
                delta_ms: -30_000,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                // PvP: Sigil Mastery (-25%)
                pvp: Some(211489),
                percent: 75,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[581],
        id: 207684,
        name: "Sigil of Misery",
        category: SpellCategory::Control,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[112859],
        priority: 2,
        aura_ids: &[207685],
        modifiers: &[
            CooldownModifier {
                // Improved Sigil of Misery (-15 s for Vengeance)
                entries: &[112858],
                delta_ms: -15_000,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                // Cycle of Binding (-15%)
                entries: &[112878],
                percent: 85,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                // PvP: Sigil Mastery (-25%)
                pvp: Some(211489),
                percent: 75,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                // PvP: Lay In Wait (+1 charge)
                pvp: Some(1235091),
                extra_charges: 1,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[581],
        id: 202137,
        name: "Sigil of Silence",
        category: SpellCategory::Control,
        cd_ms: 90_000,
        requires: SpellRequires::Entry,
        entries: &[112881],
        priority: 2,
        aura_ids: &[204490],
        modifiers: &[
            CooldownModifier {
                entries: &[112878],
                percent: 85,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                pvp: Some(211489),
                percent: 75,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[581],
        id: 202138,
        name: "Sigil of Chains",
        category: SpellCategory::Control,
        cd_ms: 60_000,
        requires: SpellRequires::Base,
        priority: 2,
        modifiers: &[
            CooldownModifier {
                entries: &[112878],
                percent: 85,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                pvp: Some(211489),
                percent: 75,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[577, 581, 1480],
        id: 205604,
        name: "Reverse Magic",
        category: SpellCategory::Control,
        cd_ms: 60_000,
        requires: SpellRequires::Pvp,
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[577, 581],
        id: 205630,
        name: "Illidan's Grasp",
        category: SpellCategory::Control,
        cd_ms: 60_000,
        requires: SpellRequires::Pvp,
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[577, 581, 1480],
        id: 278326,
        name: "Consume Magic",
        category: SpellCategory::Control,
        cd_ms: 10_000,
        requires: SpellRequires::Entry,
        entries: &[112926],
        situational: true,
        ..SpellDef::DEFAULT
    },
    // --- Defensives ---
    SpellDef {
        specs: &[577, 1480],
        id: 198589,
        name: "Blur",
        category: SpellCategory::Defense,
        cd_ms: 60_000,
        requires: SpellRequires::Base,
        aura_ids: &[212800],
        modifiers: &[CooldownModifier {
            // Demonic Resilience (+1 charge)
            entries: &[117755],
            extra_charges: 1,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[577, 581, 1480],
        id: 196555,
        name: "Netherwalk",
        category: SpellCategory::Defense,
        cd_ms: 60_000,
        requires: SpellRequires::Pvp,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[577, 581, 1480],
        id: 196718,
        name: "Darkness",
        category: SpellCategory::Defense,
        cd_ms: 300_000,
        requires: SpellRequires::Entry,
        entries: &[112921],
        aura_ids: &[209426],
        modifiers: &[CooldownModifier {
            // Pitch Black (-120 s)
            entries: &[112919],
            delta_ms: -120_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[581],
        id: 204021,
        name: "Fiery Brand",
        category: SpellCategory::Defense,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[112864],
        modifiers: &[CooldownModifier {
            // Down in Flames (-12 s, +1 charge)
            entries: &[112876],
            delta_ms: -12_000,
            extra_charges: 1,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[581],
        id: 203720,
        name: "Demon Spikes",
        category: SpellCategory::Defense,
        cd_ms: 20_000,
        requires: SpellRequires::Base,
        modifiers: &[CooldownModifier {
            // Demonic Resilience (+1 charge)
            entries: &[117755],
            extra_charges: 1,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[581],
        id: 187827,
        name: "Metamorphosis",
        category: SpellCategory::Defense,
        cd_ms: 120_000,
        requires: SpellRequires::Base,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[577, 581],
        id: 206803,
        name: "Rain from Above",
        category: SpellCategory::Defense,
        cd_ms: 90_000,
        requires: SpellRequires::Pvp,
        ..SpellDef::DEFAULT
    },
    // --- Offense ---
    SpellDef {
        specs: &[577],
        id: 191427,
        name: "Metamorphosis",
        category: SpellCategory::Offense,
        cd_ms: 120_000,
        requires: SpellRequires::Base,
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[577],
        id: 370965,
        name: "The Hunt",
        category: SpellCategory::Offense,
        cd_ms: 90_000,
        requires: SpellRequires::Entry,
        entries: &[112830],
        priority: 2,
        modifiers: &[CooldownModifier {
            // Havoc Apex (-15 s)
            entries: &[137048],
            delta_ms: -15_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[577],
        id: 258860,
        name: "Essence Break",
        category: SpellCategory::Offense,
        cd_ms: 40_000,
        requires: SpellRequires::Entry,
        entries: &[112956],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[577],
        id: 198013,
        name: "Eye Beam",
        category: SpellCategory::Offense,
        cd_ms: 30_000,
        requires: SpellRequires::Entry,
        entries: &[112939],
        priority: 2,
        cast_aliases: &[452497],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[577, 581],
        id: 258920,
        name: "Immolation Aura",
        category: SpellCategory::Offense,
        cd_ms: 30_000,
        requires: SpellRequires::Base,
        cast_aliases: &[452487],
        modifiers: &[CooldownModifier {
            // Havoc: A Fire Inside (-6 s, +1 charge)
            entries: &[117741],
            delta_ms: -6_000,
            extra_charges: 1,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[581],
        id: 212084,
        name: "Fel Devastation",
        category: SpellCategory::Offense,
        cd_ms: 40_000,
        requires: SpellRequires::Entry,
        entries: &[112908],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[581],
        id: 390163,
        name: "Sigil of Spite",
        category: SpellCategory::Offense,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[112894],
        priority: 2,
        modifiers: &[
            CooldownModifier {
                entries: &[112878],
                percent: 85,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                pvp: Some(211489),
                percent: 75,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[581],
        id: 207407,
        name: "Soul Carver",
        category: SpellCategory::Offense,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[112898],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[581],
        id: 247454,
        name: "Spirit Bomb",
        category: SpellCategory::Offense,
        cd_ms: 25_000,
        requires: SpellRequires::Entry,
        entries: &[112907],
        ..SpellDef::DEFAULT
    },
    // --- Devourer (1480) Signature Offense ---
    SpellDef {
        specs: &[1480],
        id: 1217605,
        name: "Void Metamorphosis",
        category: SpellCategory::Offense,
        cd_ms: 0,
        requires: SpellRequires::Base,
        conditional: true,
        cast_aliases: &[471306],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[1480],
        id: 1246167,
        name: "The Hunt",
        category: SpellCategory::Offense,
        cd_ms: 90_000,
        requires: SpellRequires::Entry,
        entries: &[135736],
        priority: 2,
        cast_aliases: &[1246169],
        aura_ids: &[370970, 1246168],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[1480],
        id: 1241937,
        name: "Soul Immolation",
        category: SpellCategory::Offense,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[132286],
        priority: 2,
        modifiers: &[CooldownModifier {
            // Tempered Soul (-30 s, +1 charge)
            entries: &[134280],
            delta_ms: -30_000,
            extra_charges: 1,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[1480],
        id: 473728,
        name: "Void Ray",
        category: SpellCategory::Offense,
        cd_ms: 0,
        requires: SpellRequires::Entry,
        entries: &[132278],
        conditional: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[1480],
        id: 1221150,
        name: "Collapsing Star",
        category: SpellCategory::Offense,
        cd_ms: 0,
        requires: SpellRequires::Entry,
        entries: &[132281],
        conditional: true,
        cast_aliases: &[1221167],
        aura_ids: &[1227702],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[1480],
        id: 1245412,
        name: "Voidblade",
        category: SpellCategory::Offense,
        cd_ms: 30_000,
        requires: SpellRequires::Entry,
        entries: &[134272],
        cast_aliases: &[1245414, 1245483],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[1480],
        id: 1239123,
        name: "Hungering Slash",
        category: SpellCategory::Offense,
        cd_ms: 0,
        requires: SpellRequires::Entry,
        entries: &[133531],
        conditional: true,
        cast_aliases: &[1239519],
        aura_ids: &[1239525],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[1480],
        id: 1226019,
        name: "Reap",
        category: SpellCategory::Offense,
        cd_ms: 8_000,
        requires: SpellRequires::Base,
        cast_aliases: &[1225826, 1245453, 1245470],
        modifiers: &[CooldownModifier {
            // Second Helping (+1 charge)
            entries: &[136499],
            extra_charges: 1,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    // --- Mobility ---
    SpellDef {
        specs: &[577, 581, 1480],
        id: 198793,
        name: "Vengeful Retreat",
        category: SpellCategory::Mobility,
        cd_ms: 25_000,
        requires: SpellRequires::Entry,
        entries: &[112853],
        aura_ids: &[198813],
        modifiers: &[CooldownModifier {
            // Havoc: Tactical Retreat (-5 s)
            entries: &[112944],
            delta_ms: -5_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[577],
        id: 195072,
        name: "Fel Rush",
        category: SpellCategory::Mobility,
        cd_ms: 10_000,
        requires: SpellRequires::Base,
        cast_aliases: &[344865],
        modifiers: &[
            CooldownModifier {
                // Blazing Path (+1 charge)
                entries: &[117759],
                extra_charges: 1,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                // Erratic Felheart (-1 s)
                entries: &[112914],
                delta_ms: -1_000,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[581],
        id: 189110,
        name: "Infernal Strike",
        category: SpellCategory::Mobility,
        cd_ms: 15_000,
        requires: SpellRequires::Base,
        modifiers: &[
            CooldownModifier {
                entries: &[117759],
                extra_charges: 1,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                entries: &[112914],
                delta_ms: -1_000,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[1480],
        id: 1234796,
        name: "Shift",
        category: SpellCategory::Mobility,
        cd_ms: 20_000,
        requires: SpellRequires::Base,
        modifiers: &[
            CooldownModifier {
                // Blazing Path (+1 charge)
                entries: &[117759],
                extra_charges: 1,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                // Annihilator: State of Matter (+1 charge)
                entries: &[135659],
                extra_charges: 1,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                // Erratic Felheart (-1 s)
                entries: &[112914],
                delta_ms: -1_000,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[577, 581],
        id: 232893,
        name: "Felblade",
        category: SpellCategory::Mobility,
        cd_ms: 12_000,
        requires: SpellRequires::Entry,
        entries: &[112928, 134271],
        ..SpellDef::DEFAULT
    },
];

pub const DEATH_SAVES: &[DeathSave] = &[
    DeathSave {
        rule: DeathRule::D1,
        specs: &[577, 581, 1480],
        id: 196555,
        name: "Netherwalk",
        cd_ms: 60_000,
        pvp: true,
        shared_cast_ids: &[198589, 212800],
        uncertain: true,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D2,
        specs: &[577, 1480],
        id: 198589,
        name: "Blur",
        cd_ms: 60_000,
        second: 117755,
        shared_cast_ids: &[212800, 196555],
        aura_ids: &[212800],
        reduction: 25,
        uncertain: true,
        while_silenced: true,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D2,
        specs: &[581],
        id: 204021,
        name: "Fiery Brand",
        cd_ms: 60_000,
        entries: &[112864],
        modifier: 112876,
        adjusted_ms: 48_000,
        second: 112876,
        kind: DamageKind::Redirect,
        range: 30,
        uncertain: true,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D2,
        specs: &[581],
        id: 187827,
        name: "Metamorphosis",
        cd_ms: 120_000,
        uncertain: true,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D2,
        specs: &[577, 581, 1480],
        id: 196718,
        name: "Darkness",
        cd_ms: 300_000,
        entries: &[112921],
        modifier: 112919,
        adjusted_ms: 180_000,
        aura_ids: &[209426],
        uncertain: true,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D3,
        specs: &[577, 581, 1480],
        id: 196718,
        name: "Darkness",
        cd_ms: 300_000,
        entries: &[112921],
        modifier: 112919,
        adjusted_ms: 180_000,
        range: 8,
        aura_ids: &[209426],
        uncertain: true,
        ..DeathSave::DEFAULT
    },
];

pub const CLASS: ClassDef = ClassDef {
    id: ClassId::DemonHunter,
    name: "Demon Hunter",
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
    fn devourer_blur_d2_fires_and_already_active_aura_or_spent_cd_suppresses() {
        let log = arena([(1480, "", ""), (260, "", ""), (260, "", ""), (260, "", "")]);
        let r = run_round(&(log.clone() + &kill(0, 4)));
        assert_eq!(r.own.name, "Devourer");
        assert!(
            r.death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D2 && d.spell_id == 198589)
        );
        // Netherwalk requires explicit PvP talent.
        assert!(r.death_findings.iter().all(|d| d.spell_id != 196555));

        // Negative: Blur buff aura (212800) already active suppresses Blur D2.
        let active = run_round(
            &(log.clone() + &aura_applied(7, 0, 0, 212800, "Blur") + &kill(0, 4)),
        );
        assert!(active.death_findings.iter().all(|d| d.spell_id != 198589));

        // Negative: spent Blur suppresses Blur D2 (when Demonic Resilience not taken).
        let spent = run_round(&(log + &cast(2, 0, 198589) + &kill(0, 4)));
        assert!(spent.death_findings.iter().all(|d| d.spell_id != 198589));
    }

    #[test]
    fn darkness_aura_209426_suppresses_d2_and_d3_and_respects_8yd_range() {
        let dh = arena([
            (577, "(1,112921,1)", ""),
            (267, "", ""),
            (256, "", ""),
            (260, "", ""),
        ]);
        // Positive: Darkness D3 fires on ally death within 8 yd.
        let near = run_round(
            &(dh.clone()
                + &pos(9, 0, 0.0, 0.0)
                + &pos(9, 2, 5.0, 0.0)
                + &kill(2, 4)),
        );
        assert!(
            near.death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D3 && d.spell_id == 196718)
        );
        // Negative: Darkness aura 209426 already active on ally suppresses D3.
        let covered = run_round(
            &(dh.clone()
                + &pos(9, 0, 0.0, 0.0)
                + &pos(9, 2, 5.0, 0.0)
                + &aura_applied(7, 0, 2, 209426, "Darkness")
                + &kill(2, 4)),
        );
        assert!(covered.death_findings.iter().all(|d| d.spell_id != 196718));

        // Negative: ally at 15 yd (> 8 yd) suppresses Darkness D3.
        let far = run_round(
            &(dh + &pos(9, 0, 0.0, 0.0) + &pos(9, 2, 15.0, 0.0) + &kill(2, 4)),
        );
        assert!(far.death_findings.iter().all(|d| d.spell_id != 196718));
    }

    #[test]
    fn devourer_1480_disrupt_kick_signature_spells_modifiers_and_unused_findings() {
        // Devourer 1480 with Void Nova (132289), Soul Immolation (132286), Tempered Soul (134280),
        // The Hunt (135736), Darkness (112921), Pitch Black (112919), Blazing Path (117759),
        // State of Matter (135659), Erratic Felheart (112914), Consume Magic (112926).
        let log = arena([
            (
                1480,
                "(1,132289,1),(2,132286,1),(3,134280,1),(4,135736,1),(5,112921,1),(6,112919,1),(7,117759,1),(8,135659,1),(9,112914,1),(10,112926,1)",
                "0,205604",
            ),
            (267, "", ""),
            (256, "", ""),
            (260, "", ""),
        ]) + &hit(5, 1, 1)
            + &cast_start(10, 1, 0, 5782, "Fear")
            + &cast_on(11, 0, 1, 183752, "Disrupt")
            + &interrupt(11, 0, 1, 183752, "Disrupt", 5782, "Fear")
            + &cast(15, 0, 1246169) // Devourer The Hunt cast alias
            + &cast(20, 0, 1217605) // Void Metamorphosis
            + &end_match(80, 0);
        let r = run_round(&log);

        // Disrupt kick tracked for Devourer.
        assert_eq!(r.kicks.len(), 1);
        assert!(r.kicks[0].landed);

        // Tempered Soul reduces Soul Immolation from 60s -> 30s and adds +1 charge.
        let si = r.cooldowns.iter().find(|c| c.id == 1241937).unwrap();
        assert_eq!((si.cd_ms, si.charges), (30_000, 2));

        // Pitch Black reduces Darkness from 300s -> 180s.
        let dark = r.cooldowns.iter().find(|c| c.id == 196718).unwrap();
        assert_eq!(dark.cd_ms, 180_000);

        // Shift (1234796): 20s - 1s (Erratic Felheart) = 19s, 1 + 2 charges (Blazing Path + State of Matter) = 3.
        let shift = r.cooldowns.iter().find(|c| c.id == 1234796).unwrap();
        assert_eq!((shift.cd_ms, shift.charges), (19_000, 3));

        // Devourer The Hunt cast alias (1246169) counted on 1246167.
        let hunt = r.cooldowns.iter().find(|c| c.id == 1246167).unwrap();
        assert_eq!(hunt.uses, 1);

        // Void Metamorphosis tracked on Devourer without emitting bogus ready_unused (conditional).
        let vm = r.cooldowns.iter().find(|c| c.id == 1217605).unwrap();
        assert_eq!(vm.uses, 1);
        assert!(vm.ready_unused_ms.is_none());

        // Priority-2 unused spell (Void Nova / Soul Immolation / Reverse Magic) flagged after >= 60 s.
        assert!(
            r.findings
                .iter()
                .any(|f| f.fact.contains("No Void Nova cast")
                    || f.fact.contains("No Soul Immolation cast")
                    || f.fact.contains("No Reverse Magic cast"))
        );

        // Situational Consume Magic never emits an unused finding.
        assert!(
            r.findings
                .iter()
                .all(|f| !f.fact.contains("Consume Magic"))
        );

        // Havoc-only Chaos Nova (179057) does NOT appear on Devourer.
        assert!(r.cooldowns.iter().all(|c| c.id != 179057));
    }

    #[test]
    fn vengeance_fiery_brand_redirect_range_and_down_in_flames_second_charge() {
        let veng = arena([
            (581, "(1,112864,1),(2,112876,1)", ""),
            (260, "", ""),
            (256, "", ""),
            (260, "", ""),
        ]);
        // Positive: Fiery Brand with Down in Flames (2 charges) still fires after 1 cast when enemy within 30 yd.
        let in_range = run_round(
            &(veng.clone()
                + &cast_on(2, 0, 1, 204021, "Fiery Brand")
                + &pos(9, 0, 0.0, 0.0)
                + &pos(9, 1, 20.0, 0.0)
                + &kill(0, 1)),
        );
        assert!(
            in_range
                .death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D2 && d.spell_id == 204021)
        );
        // Negative: enemy out of 30 yd suppresses Fiery Brand Redirect save.
        let far = run_round(
            &(veng
                + &pos(9, 0, 0.0, 0.0)
                + &pos(9, 1, 45.0, 0.0)
                + &kill(0, 1)),
        );
        assert!(far.death_findings.iter().all(|d| d.spell_id != 204021));
    }
}
