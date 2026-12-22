//! Hunter (Beast Mastery 253, Marksmanship 254, Survival 255).
//!
//! Preserves existing Marksmanship (254) parity from `spells-v1.json` and `death-v1.json`,
//! and populates verified 12.1.5/12.1.7 Beast Mastery (253) and Survival (255) spells
//! (`hunter_*.json`, `Hunter_pvp_builds.json`, `NemDpsAlerts/Specs/Hunter*.lua`, and live 12.1.7 logs).
//! Note: `Counter Shot` (147362, 40yd) is BM + MM, while Survival uses `Muzzle` (187707, 5yd);
//! BM/Surv `Intimidation` uses spell ID 19577 (entries 126461/128412) vs MM 474421 (128413);
//! in Midnight, BM `Bloodshed`/`Dire Beast`/`Stampede!` are passive triggers and Survival's
//! major offensive CDs are `Takedown` (1250646) and `Boomstick` (1261193).

use super::{
    ClassAuras, ClassDef, ClassId, CooldownModifier, DamageKind, DeathSave, SpecDef, SpecRole,
    SpellCategory, SpellDef, SpellRequires,
};
use crate::DeathRule;

const HUNTER_I6_CONTROLS: &[&str] = &[
    "Scatter Shot",
    "Intimidation",
    "Freezing Trap",
    "Binding Shot",
];

pub const SPECS: &[SpecDef] = &[
    SpecDef {
        id: 253,
        class: ClassId::Hunter,
        class_name: "Hunter",
        name: "Beast Mastery",
        role: SpecRole::RangedDps,
        i6_core_controls: HUNTER_I6_CONTROLS,
    },
    SpecDef {
        id: 254,
        class: ClassId::Hunter,
        class_name: "Hunter",
        name: "Marksmanship",
        role: SpecRole::RangedDps,
        i6_core_controls: HUNTER_I6_CONTROLS,
    },
    SpecDef {
        id: 255,
        class: ClassId::Hunter,
        class_name: "Hunter",
        name: "Survival",
        role: SpecRole::MeleeDps,
        i6_core_controls: HUNTER_I6_CONTROLS,
    },
];

pub const SPELLS: &[SpellDef] = &[
    // --- Marksmanship (254) Offense ---
    SpellDef {
        specs: &[254],
        id: 288613,
        name: "Trueshot",
        category: SpellCategory::Offense,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[128367],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[254],
        id: 19434,
        name: "Aimed Shot",
        category: SpellCategory::Offense,
        cd_ms: 15_000,
        charges: 2,
        requires: SpellRequires::Entry,
        entries: &[128404],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[254],
        id: 257044,
        name: "Rapid Fire",
        category: SpellCategory::Offense,
        cd_ms: 16_000,
        requires: SpellRequires::Entry,
        entries: &[128383],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[254],
        id: 260243,
        name: "Volley",
        category: SpellCategory::Offense,
        cd_ms: 45_000,
        requires: SpellRequires::Entry,
        entries: &[128376],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[254],
        id: 212431,
        name: "Explosive Shot",
        category: SpellCategory::Offense,
        cd_ms: 30_000,
        requires: SpellRequires::Entry,
        entries: &[137378],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[253, 254],
        id: 466930,
        name: "Black Arrow",
        category: SpellCategory::Offense,
        cd_ms: 10_000,
        requires: SpellRequires::Entry,
        entries: &[117584, 136446],
        conditional: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[253, 254],
        id: 392060,
        name: "Wailing Arrow",
        category: SpellCategory::Offense,
        cd_ms: 0,
        requires: SpellRequires::Entry,
        entries: &[136058],
        ..SpellDef::DEFAULT
    },
    // --- Beast Mastery (253) Offense ---
    SpellDef {
        specs: &[253],
        id: 19574,
        name: "Bestial Wrath",
        category: SpellCategory::Offense,
        cd_ms: 90_000,
        requires: SpellRequires::Entry,
        entries: &[126402],
        modifiers: &[CooldownModifier {
            entries: &[126436],
            delta_ms: -60_000,
            ..CooldownModifier::DEFAULT
        }],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[253],
        id: 217200,
        name: "Barbed Shot",
        category: SpellCategory::Offense,
        cd_ms: 18_000,
        charges: 2,
        requires: SpellRequires::Entry,
        entries: &[126440],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[253],
        id: 34026,
        name: "Kill Command",
        category: SpellCategory::Offense,
        cd_ms: 7_500,
        requires: SpellRequires::Entry,
        entries: &[126408],
        modifiers: &[CooldownModifier {
            entries: &[126431],
            extra_charges: 1,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    // --- Survival (255) Offense ---
    SpellDef {
        specs: &[255],
        id: 1250646,
        name: "Takedown",
        category: SpellCategory::Offense,
        cd_ms: 90_000,
        requires: SpellRequires::Entry,
        entries: &[135514],
        modifiers: &[CooldownModifier {
            entries: &[135511],
            delta_ms: -15_000,
            ..CooldownModifier::DEFAULT
        }],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[255],
        id: 1261193,
        name: "Boomstick",
        category: SpellCategory::Offense,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[135515],
        modifiers: &[CooldownModifier {
            entries: &[136683],
            delta_ms: -15_000,
            ..CooldownModifier::DEFAULT
        }],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[255],
        id: 259495,
        name: "Wildfire Bomb",
        category: SpellCategory::Offense,
        cd_ms: 18_000,
        requires: SpellRequires::Entry,
        entries: &[126324],
        modifiers: &[CooldownModifier {
            entries: &[126345],
            extra_charges: 1,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[255],
        id: 259489,
        name: "Kill Command",
        category: SpellCategory::Offense,
        cd_ms: 5_000,
        requires: SpellRequires::Entry,
        entries: &[126314],
        ..SpellDef::DEFAULT
    },
    // --- Controls ---
    SpellDef {
        specs: &[253, 254, 255],
        id: 1543,
        name: "Flare",
        category: SpellCategory::Control,
        cd_ms: 20_000,
        requires: SpellRequires::Base,
        situational: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[254],
        id: 474421,
        name: "Intimidation",
        category: SpellCategory::Control,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[128413],
        priority: 2,
        modifiers: &[CooldownModifier {
            entries: &[126458],
            delta_ms: -20_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[253, 255],
        id: 19577,
        name: "Intimidation",
        category: SpellCategory::Control,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[126461, 128412],
        aura_ids: &[24394],
        priority: 2,
        modifiers: &[CooldownModifier {
            entries: &[126458],
            delta_ms: -20_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[253, 254, 255],
        id: 109248,
        name: "Binding Shot",
        category: SpellCategory::Control,
        cd_ms: 45_000,
        requires: SpellRequires::Entry,
        entries: &[135711],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[253, 254, 255],
        id: 187650,
        name: "Freezing Trap",
        category: SpellCategory::Control,
        cd_ms: 30_000,
        requires: SpellRequires::Base,
        aura_ids: &[3355, 203337],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[253, 254, 255],
        id: 213691,
        name: "Scatter Shot",
        category: SpellCategory::Control,
        cd_ms: 30_000,
        requires: SpellRequires::Pvp,
        priority: 1,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[253, 254, 255],
        id: 356719,
        name: "Chimaeral Sting",
        category: SpellCategory::Control,
        cd_ms: 60_000,
        requires: SpellRequires::Pvp,
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[253, 254, 255],
        id: 187698,
        name: "Tar Trap",
        category: SpellCategory::Control,
        cd_ms: 30_000,
        requires: SpellRequires::Entry,
        entries: &[126457],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[254],
        id: 186387,
        name: "Bursting Shot",
        category: SpellCategory::Control,
        cd_ms: 45_000,
        requires: SpellRequires::CastOnly,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[255],
        id: 212638,
        name: "Tracker's Net",
        category: SpellCategory::Control,
        cd_ms: 25_000,
        requires: SpellRequires::Pvp,
        pvp_verified: true,
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[255],
        id: 407028,
        name: "Sticky Tar Bomb",
        category: SpellCategory::Control,
        cd_ms: 45_000,
        requires: SpellRequires::Pvp,
        pvp_verified: true,
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[253, 254, 255],
        id: 1513,
        name: "Scare Beast",
        category: SpellCategory::Control,
        cd_ms: 0,
        requires: SpellRequires::Entry,
        entries: &[135707],
        situational: true,
        ..SpellDef::DEFAULT
    },
    // --- Defense ---
    SpellDef {
        specs: &[253, 254, 255],
        id: 199483,
        name: "Camouflage",
        category: SpellCategory::Defense,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[136676],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[253, 254, 255],
        id: 53480,
        name: "Roar of Sacrifice",
        category: SpellCategory::Defense,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[136686],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[253, 254, 255],
        id: 264735,
        name: "Survival of the Fittest",
        category: SpellCategory::Defense,
        cd_ms: 90_000,
        requires: SpellRequires::Entry,
        entries: &[126488],
        aura_ids: &[281195],
        modifiers: &[CooldownModifier {
            entries: &[126470],
            extra_charges: 1,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[253, 254, 255],
        id: 109304,
        name: "Exhilaration",
        category: SpellCategory::Defense,
        cd_ms: 120_000,
        requires: SpellRequires::Base,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[253, 254, 255],
        id: 186265,
        name: "Aspect of the Turtle",
        category: SpellCategory::Defense,
        cd_ms: 180_000,
        requires: SpellRequires::Base,
        modifiers: &[CooldownModifier {
            entries: &[126490],
            delta_ms: -30_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[253, 254, 255],
        id: 5384,
        name: "Feign Death",
        category: SpellCategory::Defense,
        cd_ms: 30_000,
        requires: SpellRequires::Base,
        modifiers: &[CooldownModifier {
            entries: &[135706],
            delta_ms: -5_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[255],
        id: 212640,
        name: "Mending Bandage",
        category: SpellCategory::Defense,
        cd_ms: 25_000,
        requires: SpellRequires::Pvp,
        pvp_verified: true,
        ..SpellDef::DEFAULT
    },
    // --- Mobility ---
    SpellDef {
        specs: &[253, 254, 255],
        id: 186257,
        name: "Aspect of the Cheetah",
        category: SpellCategory::Mobility,
        cd_ms: 180_000,
        requires: SpellRequires::Base,
        modifiers: &[
            CooldownModifier {
                entries: &[135708],
                delta_ms: -30_000,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                pvp: Some(203235),
                percent: 50,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[253, 254, 255],
        id: 781,
        name: "Disengage",
        category: SpellCategory::Mobility,
        cd_ms: 20_000,
        requires: SpellRequires::Base,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[253, 254, 255],
        id: 1241871,
        name: "Master's Call",
        category: SpellCategory::Mobility,
        cd_ms: 45_000,
        requires: SpellRequires::Base,
        cast_aliases: &[272682, 53271],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[255],
        id: 190925,
        name: "Harpoon",
        category: SpellCategory::Mobility,
        cd_ms: 30_000,
        requires: SpellRequires::CastOnly,
        ..SpellDef::DEFAULT
    },
    // --- Kicks ---
    SpellDef {
        specs: &[253, 254],
        id: 147362,
        name: "Counter Shot",
        category: SpellCategory::Kick,
        cd_ms: 24_000,
        range: 40,
        requires: SpellRequires::Entry,
        entries: &[126352, 126466],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[255],
        id: 187707,
        name: "Muzzle",
        category: SpellCategory::Kick,
        cd_ms: 15_000,
        range: 5,
        requires: SpellRequires::Entry,
        entries: &[100543],
        ..SpellDef::DEFAULT
    },
    // --- Situational Utility / Execute ---
    SpellDef {
        specs: &[253, 254, 255],
        id: 5116,
        name: "Concussive Shot",
        category: SpellCategory::Control,
        cd_ms: 5_000,
        requires: SpellRequires::Entry,
        entries: &[126471],
        situational: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[253, 254, 255],
        id: 19801,
        name: "Tranquilizing Shot",
        category: SpellCategory::Control,
        cd_ms: 10_000,
        requires: SpellRequires::Entry,
        entries: &[135712],
        situational: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[253, 254, 255],
        id: 34477,
        name: "Misdirection",
        category: SpellCategory::Defense,
        cd_ms: 30_000,
        requires: SpellRequires::Entry,
        entries: &[126484],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[254],
        id: 53351,
        name: "Kill Shot",
        category: SpellCategory::Offense,
        cd_ms: 10_000,
        requires: SpellRequires::Entry,
        entries: &[135713],
        replaced_by: &[117584],
        conditional: true,
        ..SpellDef::DEFAULT
    },
];

pub const DEATH_SAVES: &[DeathSave] = &[
    DeathSave {
        rule: DeathRule::D1,
        specs: &[253, 254, 255],
        id: 186265,
        name: "Aspect of the Turtle",
        cd_ms: 180_000,
        kind: DamageKind::Direct,
        modifier: 126490,
        adjusted_ms: 150_000,
        while_silenced: true,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D2,
        specs: &[253, 254, 255],
        id: 264735,
        name: "Survival of the Fittest",
        cd_ms: 90_000,
        entries: &[126488],
        second: 126470,
        aura_ids: &[281195],
        reduction: 25,
        while_silenced: true,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D3,
        specs: &[253, 254, 255],
        id: 53480,
        name: "Roar of Sacrifice",
        cd_ms: 120_000,
        entries: &[136686],
        range: 40,
        reduction: 25,
        stunned: true,
        while_feared: true,
        while_confused: true,
        uncertain: true,
        while_silenced: true,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D2,
        specs: &[253, 254, 255],
        id: 109304,
        name: "Exhilaration",
        cd_ms: 120_000,
        uncertain: true,
        while_silenced: true,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D2,
        specs: &[253, 254, 255],
        id: 53480,
        name: "Roar of Sacrifice",
        cd_ms: 120_000,
        entries: &[136686],
        reduction: 25,
        stunned: true,
        while_feared: true,
        while_confused: true,
        uncertain: true,
        while_silenced: true,
        ..DeathSave::DEFAULT
    },
];

pub const CLASS: ClassDef = ClassDef {
    id: ClassId::Hunter,
    name: "Hunter",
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
    fn turtle_d1_fires_on_direct_hit_and_not_when_spent() {
        let base = arena([(254, "", ""), (260, "", ""), (260, "", ""), (260, "", "")]);
        let r = run_round(&(base.clone() + &kill(0, 1)));
        assert!(
            r.death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D1 && d.spell_id == 186265)
        );
        let spent = run_round(&(base + &cast(2, 0, 186265) + &kill(0, 1)));
        assert!(
            spent
                .death_findings
                .iter()
                .all(|d| d.spell_id != 186265)
        );
    }

    #[test]
    fn untalented_sotf_and_active_aura_281195_suppress_d2() {
        let untalented = arena([(253, "", ""), (260, "", ""), (260, "", ""), (260, "", "")])
            + &cast(2, 0, 186265)
            + &kill(0, 4);
        let r0 = run_round(&untalented);
        assert!(r0.death_findings.iter().all(|d| d.spell_id != 264735));

        let talented = arena([
            (253, "(1,126488,1)", ""),
            (260, "", ""),
            (260, "", ""),
            (260, "", ""),
        ]);
        let r1 = run_round(&(talented.clone() + &cast(2, 0, 186265) + &kill(0, 4)));
        assert!(
            r1.death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D2 && d.spell_id == 264735)
        );
        // Active SotF buff aura 281195 suppresses D2
        let active = run_round(
            &(talented
                + &cast(2, 0, 186265)
                + &aura_applied(7, 0, 0, 281195, "Survival of the Fittest")
                + &kill(0, 4)),
        );
        assert!(active.death_findings.iter().all(|d| d.spell_id != 264735));
    }

    #[test]
    fn bm_counter_shot_and_spec_cooldowns_with_modifiers() {
        // BM (253) with Counter Shot (126352), Bestial Wrath (126402) + The Beast Within (126436 -60s),
        // Kill Command (126408) + Alpha Predator (126431 +1 charge), Intimidation (126461) + Territorial Instincts (126458 -20s)
        let log = arena([
            (
                253,
                "(1,126352,1),(2,126402,1),(3,126436,1),(4,126408,1),(5,126431,1),(6,126461,1),(7,126458,1),(8,135712,1)",
                "",
            ),
            (258, "", ""),
            (260, "", ""),
            (260, "", ""),
        ]) + &hit(2, 1, 1)
            + &cast_start(4, 1, 0, 5782, "Fear")
            + &cast_on(5, 0, 1, 147362, "Counter Shot")
            + &interrupt(5, 0, 1, 147362, "Counter Shot", 5782, "Fear")
            + &cast(6, 0, 272682) // BM pet Master's Call cast alias
            + &hit(65, 1, 1)
            + &end_match(70, 0);
        let r = run_round(&log);
        assert_eq!(r.kicks.len(), 1);
        assert!(r.kicks[0].landed);
        assert_eq!(
            r.cooldowns.iter().find(|c| c.id == 19574).unwrap().cd_ms,
            30_000
        );
        assert_eq!(
            r.cooldowns.iter().find(|c| c.id == 34026).unwrap().charges,
            2
        );
        assert_eq!(
            r.cooldowns.iter().find(|c| c.id == 19577).unwrap().cd_ms,
            40_000
        );
        // Master's Call alias 272682 counted as 1 use of 1241871
        assert_eq!(
            r.cooldowns.iter().find(|c| c.id == 1241871).unwrap().uses,
            1
        );
        // Unused Bestial Wrath / Freezing Trap flags after >= 60s; situational Tranquilizing Shot / Flare never do
        assert!(
            r.findings
                .iter()
                .any(|f| f.fact.contains("No Bestial Wrath") || f.fact.contains("No Freezing Trap"))
        );
        assert!(
            r.findings
                .iter()
                .all(|f| !f.fact.contains("Tranquilizing Shot") && !f.fact.contains("Flare"))
        );
    }

    #[test]
    fn survival_muzzle_5yd_kick_and_spec_kit_with_pvp_talents() {
        // Survival (255) with Muzzle (100543), Takedown (135514) + Savagery (135511 -15s),
        // Boomstick (135515) + Quick Reload (136683 -15s), Wildfire Bomb (126324) + Guerrilla Tactics (126345 +1 charge),
        // PvP Tracker's Net (212638) & Mending Bandage (212640)
        let log = arena([
            (
                255,
                "(1,100543,1),(2,135514,1),(3,135511,1),(4,135515,1),(5,136683,1),(6,126324,1),(7,126345,1)",
                "0,212638,212640",
            ),
            (258, "", ""),
            (260, "", ""),
            (260, "", ""),
        ]) + &cast_start(4, 1, 0, 5782, "Fear")
            + &cast_on(5, 0, 1, 187707, "Muzzle")
            + &interrupt(5, 0, 1, 187707, "Muzzle", 5782, "Fear")
            + &cast(6, 0, 190925) // CastOnly Harpoon tracked when cast
            + &end_match(20, 0);
        let r = run_round(&log);
        assert_eq!(r.kicks.len(), 1);
        assert!(r.kicks[0].landed);
        assert_eq!(r.kicks[0].spell, "Muzzle");
        assert_eq!(
            r.cooldowns.iter().find(|c| c.id == 1250646).unwrap().cd_ms,
            75_000
        );
        assert_eq!(
            r.cooldowns.iter().find(|c| c.id == 1261193).unwrap().cd_ms,
            45_000
        );
        assert_eq!(
            r.cooldowns.iter().find(|c| c.id == 259495).unwrap().charges,
            2
        );
        assert!(r.cooldowns.iter().any(|c| c.id == 212638));
        assert!(r.cooldowns.iter().any(|c| c.id == 212640));
        assert_eq!(
            r.cooldowns.iter().find(|c| c.id == 190925).unwrap().uses,
            1
        );
        // Counter Shot (147362) must NOT appear for Survival
        assert!(r.cooldowns.iter().all(|c| c.id != 147362));
        // Unselected PvP Sticky Tar Bomb (407028) must NOT appear
        assert!(r.cooldowns.iter().all(|c| c.id != 407028));
    }

    #[test]
    fn mm_kill_shot_suppressed_when_replaced_by_black_arrow() {
        let log = arena([
            (254, "(1,135713,1),(2,117584,1)", ""),
            (260, "", ""),
            (260, "", ""),
            (260, "", ""),
        ]);
        let r = run_round(&log);
        assert!(r.cooldowns.iter().all(|c| c.id != 53351));
        assert!(r.cooldowns.iter().any(|c| c.id == 466930));
    }
}
