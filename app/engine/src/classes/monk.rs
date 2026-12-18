//! Monk (Brewmaster 268, Windwalker 269, Mistweaver 270).
//!
//! Verified against Retail 12.1.5/12.1.7 talent trees (`monk_*.json`), PvP talent builds,
//! `monk.md`, `death-v1.json`, `Nem*Alerts`, and live 12.1.7 arena combat logs.
//! Note: In Midnight 12.x, `Diffuse Magic` (1243287, entry 134029) is a passive augmenting
//! `Fortifying Brew` (cast 115203, buff aura 120954), `Storm, Earth, and Fire` was replaced by
//! `Zenith` (1249625), Mistweaver no longer has `Spear Hand Strike`, and `Dampen Harm`,
//! `Zen Meditation`, and `Clash` were pruned.

use super::{
    ClassAuras, ClassDef, ClassId, CooldownModifier, DamageKind, DeathSave, SpecDef, SpecRole,
    SpellCategory, SpellDef, SpellRequires,
};
use crate::DeathRule;

pub const SPECS: &[SpecDef] = &[
    SpecDef {
        id: 268,
        class: ClassId::Monk,
        class_name: "Monk",
        name: "Brewmaster",
        role: SpecRole::Tank,
        i6_core_controls: &[],
    },
    SpecDef {
        id: 269,
        class: ClassId::Monk,
        class_name: "Monk",
        name: "Windwalker",
        role: SpecRole::MeleeDps,
        i6_core_controls: &[],
    },
    SpecDef {
        id: 270,
        class: ClassId::Monk,
        class_name: "Monk",
        name: "Mistweaver",
        role: SpecRole::Healer,
        i6_core_controls: &[],
    },
];

pub const SPELLS: &[SpellDef] = &[
    // --- Kicks ---
    SpellDef {
        specs: &[268, 269],
        id: 116705,
        name: "Spear Hand Strike",
        category: SpellCategory::Kick,
        cd_ms: 15_000,
        range: 5,
        requires: SpellRequires::Entry,
        entries: &[124943, 136599],
        ..SpellDef::DEFAULT
    },
    // --- Controls ---
    SpellDef {
        specs: &[268, 269, 270],
        id: 119381,
        name: "Leg Sweep",
        category: SpellCategory::Control,
        cd_ms: 60_000,
        requires: SpellRequires::Base,
        modifiers: &[CooldownModifier {
            entries: &[124983],
            delta_ms: -5_000,
            ..CooldownModifier::DEFAULT
        }],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[268, 269, 270],
        id: 115078,
        name: "Paralysis",
        category: SpellCategory::Control,
        cd_ms: 45_000,
        requires: SpellRequires::Entry,
        entries: &[124932],
        modifiers: &[CooldownModifier {
            entries: &[124983],
            delta_ms: -8_000,
            ..CooldownModifier::DEFAULT
        }],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[268, 269, 270],
        id: 116844,
        name: "Ring of Peace",
        category: SpellCategory::Control,
        cd_ms: 45_000,
        requires: SpellRequires::Entry,
        entries: &[124926],
        modifiers: &[CooldownModifier {
            entries: &[124957],
            delta_ms: -5_000,
            ..CooldownModifier::DEFAULT
        }],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[268, 269, 270],
        id: 198898,
        name: "Song of Chi-Ji",
        category: SpellCategory::Control,
        cd_ms: 30_000,
        requires: SpellRequires::Entry,
        entries: &[124925],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[269],
        id: 233759,
        name: "Grapple Weapon",
        category: SpellCategory::Control,
        cd_ms: 45_000,
        requires: SpellRequires::Pvp,
        pvp_verified: true,
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[268],
        id: 202370,
        name: "Mighty Ox Kick",
        category: SpellCategory::Control,
        cd_ms: 30_000,
        requires: SpellRequires::Pvp,
        pvp_verified: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[268, 269, 270],
        id: 116095,
        name: "Disable",
        category: SpellCategory::Control,
        cd_ms: 0,
        requires: SpellRequires::Entry,
        entries: &[124939],
        situational: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[268, 269],
        id: 218164,
        name: "Detox",
        category: SpellCategory::Control,
        cd_ms: 8_000,
        requires: SpellRequires::Entry,
        entries: &[124867, 124941],
        situational: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[270],
        id: 115450,
        name: "Detox",
        category: SpellCategory::Control,
        cd_ms: 8_000,
        requires: SpellRequires::Base,
        situational: true,
        ..SpellDef::DEFAULT
    },
    // --- Defense ---
    SpellDef {
        specs: &[268, 269, 270],
        id: 115203,
        name: "Fortifying Brew",
        category: SpellCategory::Defense,
        cd_ms: 360_000,
        requires: SpellRequires::Entry,
        entries: &[124968],
        cast_aliases: &[388917],
        aura_ids: &[120954],
        modifiers: &[
            CooldownModifier {
                entries: &[124969],
                delta_ms: -120_000,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                pvp: Some(202107),
                percent: 50,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[269],
        id: 122470,
        name: "Touch of Karma",
        category: SpellCategory::Defense,
        cd_ms: 90_000,
        requires: SpellRequires::Base,
        aura_ids: &[125174],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[270],
        id: 116849,
        name: "Life Cocoon",
        category: SpellCategory::Defense,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[124875],
        modifiers: &[CooldownModifier {
            entries: &[124878],
            delta_ms: -45_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[270],
        id: 115310,
        name: "Revival",
        category: SpellCategory::Defense,
        cd_ms: 180_000,
        requires: SpellRequires::Entry,
        entries: &[124919],
        modifiers: &[
            CooldownModifier {
                entries: &[124869],
                delta_ms: -30_000,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                pvp: Some(353313),
                percent: 84,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[270],
        id: 388615,
        name: "Restoral",
        category: SpellCategory::Defense,
        cd_ms: 180_000,
        requires: SpellRequires::Entry,
        entries: &[124918],
        modifiers: &[
            CooldownModifier {
                entries: &[124869],
                delta_ms: -30_000,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                pvp: Some(353313),
                percent: 84,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[270],
        id: 116680,
        name: "Thunder Focus Tea",
        category: SpellCategory::Defense,
        cd_ms: 30_000,
        requires: SpellRequires::Entry,
        entries: &[124921],
        modifiers: &[CooldownModifier {
            entries: &[125036],
            extra_charges: 1,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[270],
        id: 322118,
        name: "Invoke Yu'lon, the Jade Serpent",
        category: SpellCategory::Defense,
        cd_ms: 180_000,
        requires: SpellRequires::Entry,
        entries: &[124915],
        modifiers: &[CooldownModifier {
            entries: &[124894],
            delta_ms: -60_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[270],
        id: 325197,
        name: "Invoke Chi-Ji, the Red Crane",
        category: SpellCategory::Defense,
        cd_ms: 180_000,
        requires: SpellRequires::Entry,
        entries: &[124914],
        modifiers: &[CooldownModifier {
            entries: &[124894],
            delta_ms: -60_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[270],
        id: 443028,
        name: "Celestial Conduit",
        category: SpellCategory::Defense,
        cd_ms: 90_000,
        requires: SpellRequires::Entry,
        entries: &[136562],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[268],
        id: 322507,
        name: "Celestial Brew",
        category: SpellCategory::Defense,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[124841],
        modifiers: &[
            CooldownModifier {
                entries: &[124858],
                percent: 80,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                entries: &[125036],
                extra_charges: 1,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[268],
        id: 1241059,
        name: "Celestial Infusion",
        category: SpellCategory::Defense,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[136146],
        modifiers: &[
            CooldownModifier {
                entries: &[124858],
                percent: 80,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                entries: &[125036],
                extra_charges: 1,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[268],
        id: 119582,
        name: "Purifying Brew",
        category: SpellCategory::Defense,
        cd_ms: 20_000,
        charges: 2,
        requires: SpellRequires::Entry,
        entries: &[124838],
        modifiers: &[CooldownModifier {
            entries: &[124858],
            percent: 80,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[268],
        id: 115399,
        name: "Black Ox Brew",
        category: SpellCategory::Defense,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[124991],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[268],
        id: 202162,
        name: "Avert Harm",
        category: SpellCategory::Defense,
        cd_ms: 45_000,
        requires: SpellRequires::Pvp,
        pvp_verified: true,
        ..SpellDef::DEFAULT
    },
    // --- Offense ---
    SpellDef {
        specs: &[269],
        id: 1249625,
        name: "Zenith",
        category: SpellCategory::Offense,
        cd_ms: 90_000,
        requires: SpellRequires::Entry,
        entries: &[124826],
        modifiers: &[CooldownModifier {
            entries: &[124824],
            delta_ms: -20_000,
            ..CooldownModifier::DEFAULT
        }],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[269],
        id: 123904,
        name: "Invoke Xuen, the White Tiger",
        category: SpellCategory::Offense,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[125062],
        modifiers: &[CooldownModifier {
            entries: &[136744],
            delta_ms: -30_000,
            ..CooldownModifier::DEFAULT
        }],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[269],
        id: 1248989,
        name: "Celestial Conduit",
        category: SpellCategory::Offense,
        cd_ms: 90_000,
        requires: SpellRequires::Entry,
        entries: &[136745],
        conditional: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[269],
        id: 392983,
        name: "Strike of the Windlord",
        category: SpellCategory::Offense,
        cd_ms: 35_000,
        requires: SpellRequires::Entry,
        entries: &[125014],
        modifiers: &[CooldownModifier {
            entries: &[124812],
            delta_ms: -5_000,
            ..CooldownModifier::DEFAULT
        }],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[269],
        id: 152175,
        name: "Whirling Dragon Punch",
        category: SpellCategory::Offense,
        cd_ms: 35_000,
        requires: SpellRequires::Entry,
        entries: &[134452],
        modifiers: &[CooldownModifier {
            entries: &[124812],
            delta_ms: -5_000,
            ..CooldownModifier::DEFAULT
        }],
        conditional: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[269],
        id: 113656,
        name: "Fists of Fury",
        category: SpellCategory::Offense,
        cd_ms: 24_000,
        requires: SpellRequires::Entry,
        entries: &[125026],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[268],
        id: 132578,
        name: "Invoke Niuzao, the Black Ox",
        category: SpellCategory::Offense,
        cd_ms: 180_000,
        requires: SpellRequires::Entry,
        entries: &[124849],
        modifiers: &[CooldownModifier {
            entries: &[125072],
            delta_ms: -25_000,
            ..CooldownModifier::DEFAULT
        }],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[268],
        id: 325153,
        name: "Exploding Keg",
        category: SpellCategory::Offense,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[125001],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[268, 269, 270],
        id: 322109,
        name: "Touch of Death",
        category: SpellCategory::Offense,
        cd_ms: 180_000,
        requires: SpellRequires::Base,
        conditional: true,
        modifiers: &[
            CooldownModifier {
                entries: &[124975],
                delta_ms: -90_000,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                entries: &[124835],
                delta_ms: -45_000,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
    // --- Mobility ---
    SpellDef {
        specs: &[268, 269, 270],
        id: 109132,
        name: "Roll",
        category: SpellCategory::Mobility,
        cd_ms: 20_000,
        charges: 2,
        requires: SpellRequires::Base,
        replaced_by: &[124981],
        modifiers: &[
            CooldownModifier {
                entries: &[124982],
                delta_ms: -5_000,
                extra_charges: 1,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                entries: &[124963],
                delta_ms: 2_000,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                entries: &[125076],
                percent: 90,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[268, 269, 270],
        id: 115008,
        name: "Chi Torpedo",
        category: SpellCategory::Mobility,
        cd_ms: 20_000,
        charges: 2,
        requires: SpellRequires::Entry,
        entries: &[124981],
        modifiers: &[CooldownModifier {
            entries: &[124982],
            delta_ms: -5_000,
            extra_charges: 1,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[268, 269, 270],
        id: 119996,
        name: "Transcendence: Transfer",
        category: SpellCategory::Mobility,
        cd_ms: 45_000,
        requires: SpellRequires::Entry,
        entries: &[124962],
        modifiers: &[CooldownModifier {
            pvp: Some(353584),
            delta_ms: -15_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[268, 269, 270],
        id: 116841,
        name: "Tiger's Lust",
        category: SpellCategory::Mobility,
        cd_ms: 30_000,
        requires: SpellRequires::Entry,
        entries: &[124937],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[269],
        id: 101545,
        name: "Flying Serpent Kick",
        category: SpellCategory::Mobility,
        cd_ms: 25_000,
        requires: SpellRequires::Base,
        ..SpellDef::DEFAULT
    },
];

pub const DEATH_SAVES: &[DeathSave] = &[
    DeathSave {
        rule: DeathRule::D2,
        specs: &[268, 269, 270],
        id: 115203,
        name: "Fortifying Brew",
        cd_ms: 360_000,
        entries: &[124968],
        modifier: 124969,
        adjusted_ms: 240_000,
        shared_cast_ids: &[388917],
        aura_ids: &[120954],
        uncertain: true,
        while_silenced: true,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D2,
        specs: &[269],
        id: 122470,
        name: "Touch of Karma",
        cd_ms: 90_000,
        kind: DamageKind::Redirect,
        range: 20,
        aura_ids: &[125174],
        uncertain: true,
        while_silenced: true,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D3,
        specs: &[270],
        id: 116849,
        name: "Life Cocoon",
        cd_ms: 120_000,
        entries: &[124875],
        modifier: 124878,
        adjusted_ms: 75_000,
        range: 40,
        uncertain: true,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D2,
        specs: &[270],
        id: 116849,
        name: "Life Cocoon",
        cd_ms: 120_000,
        entries: &[124875],
        modifier: 124878,
        adjusted_ms: 75_000,
        uncertain: true,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D3,
        specs: &[270],
        id: 115310,
        name: "Revival",
        cd_ms: 180_000,
        entries: &[124919],
        modifier: 124869,
        adjusted_ms: 150_000,
        range: 40,
        uncertain: true,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D3,
        specs: &[270],
        id: 388615,
        name: "Restoral",
        cd_ms: 180_000,
        entries: &[124918],
        modifier: 124869,
        adjusted_ms: 150_000,
        range: 40,
        stunned: true,
        uncertain: true,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D2,
        specs: &[268],
        id: 322507,
        name: "Celestial Brew",
        cd_ms: 60_000,
        entries: &[124841],
        second: 125036,
        uncertain: true,
        while_silenced: true,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D2,
        specs: &[268],
        id: 1241059,
        name: "Celestial Infusion",
        cd_ms: 60_000,
        entries: &[136146],
        second: 125036,
        uncertain: true,
        while_silenced: true,
        ..DeathSave::DEFAULT
    },
];

pub const CLASS: ClassDef = ClassDef {
    id: ClassId::Monk,
    name: "Monk",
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
    fn touch_of_karma_respects_20yd_redirect_range_and_active_aura() {
        let base = arena([(269, "", ""), (260, "", ""), (260, "", ""), (260, "", "")]);
        let close = run_round(
            &(base.clone()
                + &hit(8, 0, 1)
                + &pos(9, 0, 1.0, 1.0)
                + &pos(9, 1, 15.0, 1.0)
                + &hit(10, 0, 1)
                + &died(10, 0)),
        );
        assert!(
            close
                .death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D2 && d.spell_id == 122470)
        );
        let far = run_round(
            &(base.clone()
                + &hit(8, 0, 1)
                + &pos(9, 0, 1.0, 1.0)
                + &pos(9, 1, 35.0, 1.0)
                + &hit(10, 0, 1)
                + &died(10, 0)),
        );
        assert!(far.death_findings.iter().all(|d| d.spell_id != 122470));
        // Active ToK shield buff aura (125174) suppresses D2
        let active = run_round(
            &(base + &aura_applied(7, 0, 0, 125174, "Touch of Karma") + &kill(0, 1)),
        );
        assert!(active.death_findings.iter().all(|d| d.spell_id != 122470));
    }

    #[test]
    fn fortifying_brew_respects_talent_shared_cast_and_buff_aura_120954() {
        let untalented = arena([(268, "", ""), (260, "", ""), (260, "", ""), (260, "", "")]);
        let r0 = run_round(&(untalented + &kill(0, 1)));
        assert!(r0.death_findings.iter().all(|d| d.spell_id != 115203));

        let talented = arena([
            (268, "(1,124968,1)", ""),
            (260, "", ""),
            (260, "", ""),
            (260, "", ""),
        ]);
        let r1 = run_round(&(talented.clone() + &kill(0, 1)));
        assert!(
            r1.death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D2 && d.spell_id == 115203)
        );
        // Active Fortifying Brew buff aura 120954 suppresses D2
        let active = run_round(
            &(talented.clone() + &aura_applied(7, 0, 0, 120954, "Fortifying Brew") + &kill(0, 1)),
        );
        assert!(active.death_findings.iter().all(|d| d.spell_id != 115203));
        // Shared cast ID 388917 consumes cooldown
        let spent = run_round(&(talented + &cast(2, 0, 388917) + &kill(0, 1)));
        assert!(spent.death_findings.iter().all(|d| d.spell_id != 115203));
    }

    #[test]
    fn life_cocoon_d2_vs_d3_and_restoral_works_while_stunned() {
        let base = arena([
            (270, "(1,124875,1),(2,124918,1)", ""),
            (260, "", ""),
            (254, "", ""),
            (260, "", ""),
        ]);
        // D3 ally external (Life Cocoon + Restoral)
        let d3 = run_round(
            &(base.clone()
                + &hit(8, 2, 1)
                + &pos(9, 0, 1.0, 1.0)
                + &pos(9, 2, 30.0, 1.0)
                + &hit(10, 2, 1)
                + &died(10, 2)),
        );
        assert!(
            d3.death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D3 && d.spell_id == 116849)
        );
        assert!(
            d3.death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D3 && d.spell_id == 388615)
        );
        // When Mistweaver is stunned, Life Cocoon is blocked but Restoral (stunned=true) still fires
        let stunned = run_round(
            &(base.clone()
                + &aura_applied(6, 1, 0, 408, "Kidney Shot")
                + &hit(8, 2, 1)
                + &pos(9, 0, 1.0, 1.0)
                + &pos(9, 2, 30.0, 1.0)
                + &hit(10, 2, 1)
                + &died(10, 2)),
        );
        assert!(stunned.death_findings.iter().all(|d| d.spell_id != 116849));
        assert!(
            stunned
                .death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D3 && d.spell_id == 388615)
        );
        // Personal death triggers Life Cocoon D2
        let d2 = run_round(&(base + &kill(0, 1)));
        assert!(
            d2.death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D2 && d.spell_id == 116849)
        );
    }

    #[test]
    fn spear_hand_strike_tracked_for_ww_and_replaced_roll_suppressed() {
        let ww = arena([
            (269, "(1,136599,1),(2,124981,1),(3,124941,1)", ""),
            (258, "", ""),
            (260, "", ""),
            (260, "", ""),
        ]) + &hit(2, 1, 1)
            + &cast_start(4, 1, 0, 5782, "Fear")
            + &cast_on(5, 0, 1, 116705, "Spear Hand Strike")
            + &interrupt(5, 0, 1, 116705, "Spear Hand Strike", 5782, "Fear")
            + &hit(65, 1, 1)
            + &end_match(70, 0);
        let r = run_round(&ww);
        assert_eq!(r.kicks.len(), 1);
        assert!(r.kicks[0].landed);
        // Unused baseline Leg Sweep (priority 2) flags after >= 60s combat
        assert!(r.findings.iter().any(|f| f.fact.contains("No Leg Sweep")));
        // Situational Detox never emits unused finding
        assert!(r.findings.iter().all(|f| !f.fact.contains("Detox")));
        // Roll (109132) replaced by Chi Torpedo (124981)
        assert!(r.cooldowns.iter().all(|c| c.id != 109132));
        assert!(r.cooldowns.iter().any(|c| c.id == 115008));
    }
}
