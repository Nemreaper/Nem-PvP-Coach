//! Shaman (Elemental 262, Enhancement 263, Restoration 264).
//!
//! Verified against Retail 12.1.5/12.1.7 talent trees (`shaman_*.json`), PvP talent builds,
//! `shaman.md`, `death-v1.json`, `Nem*Alerts`, and live 12.1.7 arena combat logs.
//! Note: `Earthen Wall Totem`, `Ancestral Protection Totem`, `Primordial Wave`, `Cloudburst Totem`,
//! and `Mana Tide Totem` were pruned in Midnight 12.0+ and are intentionally omitted;
//! `Feral Spirit` (469314) is passive in Midnight; `Wind Shear` (57994) is 12s CD for Ele/Enh and
//! 30s CD for Resto.

use super::{
    ClassAuras, ClassDef, ClassId, CooldownModifier, DeathSave, SpecDef, SpecRole, SpellCategory,
    SpellDef, SpellRequires,
};
use crate::DeathRule;

pub const SPECS: &[SpecDef] = &[
    SpecDef {
        id: 262,
        class: ClassId::Shaman,
        class_name: "Shaman",
        name: "Elemental",
        role: SpecRole::RangedDps,
        i6_core_controls: &[],
    },
    SpecDef {
        id: 263,
        class: ClassId::Shaman,
        class_name: "Shaman",
        name: "Enhancement",
        role: SpecRole::MeleeDps,
        i6_core_controls: &[],
    },
    SpecDef {
        id: 264,
        class: ClassId::Shaman,
        class_name: "Shaman",
        name: "Restoration",
        role: SpecRole::Healer,
        i6_core_controls: &[],
    },
];

pub const SPELLS: &[SpellDef] = &[
    // --- Kicks ---
    SpellDef {
        specs: &[262, 263],
        id: 57994,
        name: "Wind Shear",
        category: SpellCategory::Kick,
        cd_ms: 12_000,
        range: 30,
        requires: SpellRequires::Entry,
        entries: &[127892],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[264],
        id: 57994,
        name: "Wind Shear",
        category: SpellCategory::Kick,
        cd_ms: 30_000,
        range: 30,
        requires: SpellRequires::Entry,
        entries: &[127892],
        ..SpellDef::DEFAULT
    },
    // --- Controls ---
    SpellDef {
        specs: &[262, 263, 264],
        id: 192058,
        name: "Capacitor Totem",
        category: SpellCategory::Control,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[127851],
        modifiers: &[
            CooldownModifier {
                entries: &[127896],
                delta_ms: -10_000,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                entries: &[135592],
                delta_ms: -5_000,
                ..CooldownModifier::DEFAULT
            },
        ],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[262, 263, 264],
        id: 51514,
        name: "Hex",
        category: SpellCategory::Control,
        cd_ms: 30_000,
        requires: SpellRequires::Entry,
        entries: &[127903],
        modifiers: &[CooldownModifier {
            entries: &[127875],
            delta_ms: -15_000,
            ..CooldownModifier::DEFAULT
        }],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[262, 263, 264],
        id: 305483,
        name: "Lightning Lasso",
        category: SpellCategory::Control,
        cd_ms: 45_000,
        requires: SpellRequires::Pvp,
        pvp_verified: true,
        aura_ids: &[305485],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[262],
        id: 51490,
        name: "Thunderstorm",
        category: SpellCategory::Control,
        cd_ms: 30_000,
        requires: SpellRequires::Base,
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[263, 264],
        id: 51490,
        name: "Thunderstorm",
        category: SpellCategory::Control,
        cd_ms: 30_000,
        requires: SpellRequires::CastOnly,
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[262, 263, 264],
        id: 355580,
        name: "Static Field Totem",
        category: SpellCategory::Control,
        cd_ms: 60_000,
        requires: SpellRequires::Pvp,
        pvp_verified: true,
        modifiers: &[CooldownModifier {
            entries: &[135592],
            delta_ms: -5_000,
            ..CooldownModifier::DEFAULT
        }],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[262, 263, 264],
        id: 204336,
        name: "Grounding Totem",
        category: SpellCategory::Control,
        cd_ms: 30_000,
        requires: SpellRequires::Pvp,
        pvp_verified: true,
        modifiers: &[CooldownModifier {
            entries: &[135592],
            delta_ms: -5_000,
            ..CooldownModifier::DEFAULT
        }],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[262, 263, 264],
        id: 51485,
        name: "Earthgrab Totem",
        category: SpellCategory::Control,
        cd_ms: 30_000,
        requires: SpellRequires::Entry,
        entries: &[127902],
        modifiers: &[CooldownModifier {
            entries: &[135592],
            delta_ms: -5_000,
            ..CooldownModifier::DEFAULT
        }],
        aura_ids: &[64695],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[262, 263, 264],
        id: 2484,
        name: "Earthbind Totem",
        category: SpellCategory::Control,
        cd_ms: 30_000,
        requires: SpellRequires::Base,
        replaced_by: &[127902],
        situational: true,
        modifiers: &[CooldownModifier {
            entries: &[135592],
            delta_ms: -5_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[262, 263, 264],
        id: 8143,
        name: "Tremor Totem",
        category: SpellCategory::Control,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[127874],
        situational: true,
        modifiers: &[CooldownModifier {
            entries: &[135592],
            delta_ms: -5_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[262, 263, 264],
        id: 370,
        name: "Purge",
        category: SpellCategory::Control,
        cd_ms: 0,
        requires: SpellRequires::Entry,
        entries: &[127905],
        replaced_by: &[127904],
        situational: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[262, 263, 264],
        id: 378773,
        name: "Greater Purge",
        category: SpellCategory::Control,
        cd_ms: 12_000,
        requires: SpellRequires::Entry,
        entries: &[127904],
        situational: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[264],
        id: 77130,
        name: "Purify Spirit",
        category: SpellCategory::Control,
        cd_ms: 8_000,
        requires: SpellRequires::Base,
        situational: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[262, 263],
        id: 51886,
        name: "Cleanse Spirit",
        category: SpellCategory::Control,
        cd_ms: 8_000,
        requires: SpellRequires::Entry,
        entries: &[127884],
        situational: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[262, 263, 264],
        id: 383013,
        name: "Poison Cleansing Totem",
        category: SpellCategory::Control,
        cd_ms: 45_000,
        requires: SpellRequires::Entry,
        entries: &[136567],
        situational: true,
        ..SpellDef::DEFAULT
    },
    // --- Defense ---
    SpellDef {
        specs: &[262, 263, 264],
        id: 108271,
        name: "Astral Shift",
        category: SpellCategory::Defense,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[127893],
        modifiers: &[CooldownModifier {
            entries: &[127888],
            delta_ms: -30_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[262, 263, 264],
        id: 409293,
        name: "Burrow",
        category: SpellCategory::Defense,
        cd_ms: 120_000,
        requires: SpellRequires::Pvp,
        pvp_verified: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[264],
        id: 98008,
        name: "Spirit Link Totem",
        category: SpellCategory::Defense,
        cd_ms: 180_000,
        requires: SpellRequires::Entry,
        entries: &[101924],
        aura_ids: &[98007, 325174],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[264],
        id: 108280,
        name: "Healing Tide Totem",
        category: SpellCategory::Defense,
        cd_ms: 180_000,
        requires: SpellRequires::Entry,
        entries: &[135486],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[264],
        id: 114052,
        name: "Ascendance",
        category: SpellCategory::Defense,
        cd_ms: 180_000,
        requires: SpellRequires::Entry,
        entries: &[101912],
        modifiers: &[CooldownModifier {
            entries: &[101913],
            delta_ms: -60_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[262, 263, 264],
        id: 198103,
        name: "Earth Elemental",
        category: SpellCategory::Defense,
        cd_ms: 300_000,
        requires: SpellRequires::Entry,
        entries: &[127858],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[262, 263, 264],
        id: 204331,
        name: "Counterstrike Totem",
        category: SpellCategory::Defense,
        cd_ms: 45_000,
        requires: SpellRequires::Pvp,
        pvp_verified: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[262, 263, 264],
        id: 378081,
        name: "Nature's Swiftness",
        category: SpellCategory::Defense,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[127899],
        replaced_by: &[117491],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[262, 264],
        id: 443454,
        name: "Ancestral Swiftness",
        category: SpellCategory::Defense,
        cd_ms: 30_000,
        requires: SpellRequires::Entry,
        entries: &[117491],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[262, 263, 264],
        id: 5394,
        name: "Healing Stream Totem",
        category: SpellCategory::Defense,
        cd_ms: 30_000,
        requires: SpellRequires::Entry,
        entries: &[127863, 101900],
        modifiers: &[CooldownModifier {
            entries: &[101899],
            delta_ms: -5_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[264],
        id: 73685,
        name: "Unleash Life",
        category: SpellCategory::Defense,
        cd_ms: 20_000,
        requires: SpellRequires::Entry,
        entries: &[114811],
        ..SpellDef::DEFAULT
    },
    // --- Offense ---
    SpellDef {
        specs: &[262],
        id: 114050,
        name: "Ascendance",
        category: SpellCategory::Offense,
        cd_ms: 180_000,
        requires: SpellRequires::Entry,
        entries: &[101860],
        modifiers: &[CooldownModifier {
            entries: &[127921],
            delta_ms: -60_000,
            ..CooldownModifier::DEFAULT
        }],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[263],
        id: 114051,
        name: "Ascendance",
        category: SpellCategory::Offense,
        cd_ms: 180_000,
        requires: SpellRequires::Entry,
        entries: &[114291],
        modifiers: &[CooldownModifier {
            entries: &[101813],
            delta_ms: -60_000,
            ..CooldownModifier::DEFAULT
        }],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[262],
        id: 191634,
        name: "Stormkeeper",
        category: SpellCategory::Offense,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[101859],
        modifiers: &[
            CooldownModifier {
                entries: &[128223],
                delta_ms: -15_000,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                entries: &[117486],
                delta_ms: -15_000,
                ..CooldownModifier::DEFAULT
            },
        ],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[263],
        id: 384352,
        name: "Doom Winds",
        category: SpellCategory::Offense,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[101824],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[263],
        id: 197214,
        name: "Sundering",
        category: SpellCategory::Offense,
        cd_ms: 40_000,
        requires: SpellRequires::Entry,
        entries: &[101841],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[263],
        id: 1218047,
        name: "Primordial Storm",
        category: SpellCategory::Offense,
        cd_ms: 0,
        requires: SpellRequires::Entry,
        entries: &[101828],
        conditional: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[262, 263],
        id: 470057,
        name: "Voltaic Blaze",
        category: SpellCategory::Offense,
        cd_ms: 15_000,
        requires: SpellRequires::Entry,
        entries: &[101883, 101819],
        modifiers: &[CooldownModifier {
            entries: &[127914],
            delta_ms: -3_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[263, 264],
        id: 444995,
        name: "Surging Totem",
        category: SpellCategory::Offense,
        cd_ms: 25_000,
        requires: SpellRequires::Entry,
        entries: &[117474],
        ..SpellDef::DEFAULT
    },
    // --- Mobility ---
    SpellDef {
        specs: &[262, 263, 264],
        id: 79206,
        name: "Spiritwalker's Grace",
        category: SpellCategory::Mobility,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[127857],
        modifiers: &[CooldownModifier {
            entries: &[127908],
            delta_ms: -30_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[262, 263, 264],
        id: 192063,
        name: "Gust of Wind",
        category: SpellCategory::Mobility,
        cd_ms: 20_000,
        requires: SpellRequires::Entry,
        entries: &[127864],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[262, 263, 264],
        id: 58875,
        name: "Spirit Walk",
        category: SpellCategory::Mobility,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[127865],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[262, 263, 264],
        id: 192077,
        name: "Wind Rush Totem",
        category: SpellCategory::Mobility,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[127909],
        modifiers: &[CooldownModifier {
            entries: &[127883],
            delta_ms: -30_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
];

pub const DEATH_SAVES: &[DeathSave] = &[
    DeathSave {
        rule: DeathRule::D1,
        specs: &[262, 263, 264],
        id: 409293,
        name: "Burrow",
        cd_ms: 120_000,
        pvp: true,
        uncertain: true,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D2,
        specs: &[262, 263, 264],
        id: 108271,
        name: "Astral Shift",
        cd_ms: 120_000,
        entries: &[127893],
        modifier: 127888,
        adjusted_ms: 90_000,
        reduction: 40,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D3,
        specs: &[264],
        id: 98008,
        name: "Spirit Link Totem",
        cd_ms: 180_000,
        entries: &[101924],
        aura_ids: &[98007, 325174],
        range: 40,
        uncertain: true,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D3,
        specs: &[264],
        id: 108280,
        name: "Healing Tide Totem",
        cd_ms: 180_000,
        entries: &[135486],
        range: 40,
        uncertain: true,
        ..DeathSave::DEFAULT
    },
];

pub const CLASS: ClassDef = ClassDef {
    id: ClassId::Shaman,
    name: "Shaman",
    specs: SPECS,
    spells: SPELLS,
    death_saves: DEATH_SAVES,
    auras: ClassAuras {
        untargetable: &[409293],
        ..ClassAuras::EMPTY
    },
    extra_findings: None,
};

#[cfg(test)]
mod tests {
    use super::super::test_helpers::*;
    use crate::DeathRule;

    #[test]
    fn spirit_link_totem_d3_requires_talent_range_and_respects_active_auras() {
        let base = arena([
            (264, "(1,101924,1)", ""),
            (260, "", ""),
            (254, "", ""),
            (260, "", ""),
        ]);
        let in_range = run_round(
            &(base.clone()
                + &hit(8, 2, 4)
                + &pos(9, 0, 1.0, 1.0)
                + &pos(9, 2, 30.0, 1.0)
                + &hit(10, 2, 4)
                + &died(10, 2)),
        );
        assert!(
            in_range
                .death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D3 && d.spell_id == 98008)
        );
        let out_of_range = run_round(
            &(base.clone()
                + &hit(8, 2, 4)
                + &pos(9, 0, 1.0, 1.0)
                + &pos(9, 2, 50.0, 1.0)
                + &hit(10, 2, 4)
                + &died(10, 2)),
        );
        assert!(
            out_of_range
                .death_findings
                .iter()
                .all(|d| d.spell_id != 98008)
        );
        // Active Spirit Link Totem aura (98007 or 325174) on ally suppresses D3 finding
        for aura_id in [98007, 325174] {
            let active = run_round(
                &(base.clone()
                    + &aura_applied(7, 0, 2, aura_id, "Spirit Link Totem")
                    + &hit(8, 2, 4)
                    + &hit(10, 2, 4)
                    + &died(10, 2)),
            );
            assert!(
                active.death_findings.iter().all(|d| d.spell_id != 98008),
                "aura {aura_id} must suppress SLT D3"
            );
        }
        // Untalented Resto Shaman must not false-positive
        let untalented = arena([(264, "", ""), (260, "", ""), (254, "", ""), (260, "", "")]);
        let r0 = run_round(&(untalented + &kill(2, 4)));
        assert!(r0.death_findings.iter().all(|d| d.spell_id != 98008));
    }

    #[test]
    fn burrow_d1_pvp_and_astral_shift_d2_respect_talent_cc_and_spend() {
        let base = arena([
            (262, "(1,127893,1)", "0,409293"),
            (260, "", ""),
            (260, "", ""),
            (260, "", ""),
        ]);
        let r = run_round(&(base.clone() + &kill(0, 4)));
        assert!(
            r.death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D1 && d.spell_id == 409293)
        );
        assert!(
            r.death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D2 && d.spell_id == 108271)
        );
        // Stun suppresses both Burrow and Astral Shift
        let stunned =
            run_round(&(base.clone() + &aura_applied(6, 1, 0, 408, "Kidney Shot") + &kill(0, 4)));
        assert!(stunned.death_findings.is_empty());
        // Spent CDs do not fire
        let spent = run_round(&(base + &cast(2, 0, 409293) + &cast(3, 0, 108271) + &kill(0, 4)));
        assert!(spent.death_findings.is_empty());
    }

    #[test]
    fn wind_shear_kick_tracked_and_spec_cooldowns_differ() {
        let ele = arena([
            (262, "(1,127892,1)", ""),
            (258, "", ""),
            (260, "", ""),
            (260, "", ""),
        ]) + &cast_start(4, 1, 0, 5782, "Fear")
            + &cast_on(5, 0, 1, 57994, "Wind Shear")
            + &interrupt(5, 0, 1, 57994, "Wind Shear", 5782, "Fear");
        let re = run_round(&ele);
        assert_eq!(re.kicks.len(), 1);
        assert!(re.kicks[0].landed);
        assert_eq!(
            re.cooldowns.iter().find(|c| c.id == 57994).unwrap().cd_ms,
            12_000
        );

        let resto = arena([
            (264, "(1,127892,1)", ""),
            (258, "", ""),
            (260, "", ""),
            (260, "", ""),
        ]);
        let rr = run_round(&resto);
        assert_eq!(
            rr.cooldowns.iter().find(|c| c.id == 57994).unwrap().cd_ms,
            30_000
        );
    }

    #[test]
    fn unused_capacitor_flags_but_situational_tremor_and_replaced_earthbind_do_not() {
        let log = arena([
            (
                262,
                "(1,127851,1),(2,127874,1),(3,127902,1),(4,127899,1),(5,117491,1)",
                "",
            ),
            (260, "", ""),
            (260, "", ""),
            (260, "", ""),
        ]) + &hit(2, 1, 8)
            + &hit(65, 1, 8)
            + &end_match(70, 0);
        let r = run_round(&log);
        assert!(
            r.findings.iter().any(
                |f| f.fact.contains("No Capacitor Totem") || f.fact.contains("No Thunderstorm")
            )
        );
        assert!(r.findings.iter().all(|f| !f.fact.contains("Tremor Totem")));
        // Earthbind Totem (2484) replaced by Earthgrab Totem (127902)
        assert!(r.cooldowns.iter().all(|c| c.id != 2484));
        assert!(r.cooldowns.iter().any(|c| c.id == 51485));
        // Nature's Swiftness (378081) replaced by Ancestral Swiftness (117491)
        assert!(r.cooldowns.iter().all(|c| c.id != 378081));
        assert!(r.cooldowns.iter().any(|c| c.id == 443454));
    }
}
