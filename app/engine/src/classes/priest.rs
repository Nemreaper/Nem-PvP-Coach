//! Priest (Discipline 256, Holy 257, Shadow 258).
//!
//! Retail Midnight 12.1.7 spells, talent entry gates, cooldown modifiers, healer D3 external vs
//! personal D2 death saves (including Power Word: Barrier `aura_ids: &[81782]`), and unit tests
//! verified against 12.1.5/12.1.7 talent trees, DB2 tables, `death-v1.json`, and archived logs.

use super::{
    ClassAuras, ClassDef, ClassId, CooldownModifier, DeathSave, SpecDef, SpecRole, SpellCategory,
    SpellDef, SpellRequires,
};
use crate::DeathRule;

const ALL_PRIEST: &[u32] = &[256, 257, 258];

pub const SPECS: &[SpecDef] = &[
    SpecDef {
        id: 256,
        class: ClassId::Priest,
        class_name: "Priest",
        name: "Discipline",
        role: SpecRole::Healer,
        i6_core_controls: &["Psychic Scream"],
    },
    SpecDef {
        id: 257,
        class: ClassId::Priest,
        class_name: "Priest",
        name: "Holy",
        role: SpecRole::Healer,
        i6_core_controls: &["Psychic Scream", "Holy Word: Chastise"],
    },
    SpecDef {
        id: 258,
        class: ClassId::Priest,
        class_name: "Priest",
        name: "Shadow",
        role: SpecRole::RangedDps,
        i6_core_controls: &["Psychic Scream", "Psychic Horror"],
    },
];

pub const SPELLS: &[SpellDef] = &[
    // --- Kick (Shadow 258 only; Discipline and Holy have no interrupt in Midnight) ---
    SpellDef {
        specs: &[258],
        id: 15487,
        name: "Silence",
        category: SpellCategory::Kick,
        cd_ms: 30_000,
        range: 30,
        requires: SpellRequires::Base,
        cast_aliases: &[220543],
        ..SpellDef::DEFAULT
    },
    // --- Controls ---
    SpellDef {
        specs: &[256, 257],
        id: 8122,
        name: "Psychic Scream",
        category: SpellCategory::Control,
        cd_ms: 40_000,
        requires: SpellRequires::Entry,
        entries: &[103851],
        priority: 2,
        modifiers: &[CooldownModifier {
            entries: &[103860], // Psychic Voice (-10 s)
            delta_ms: -10_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[258],
        id: 8122,
        name: "Psychic Scream",
        category: SpellCategory::Control,
        cd_ms: 40_000,
        requires: SpellRequires::Base,
        priority: 2,
        modifiers: &[CooldownModifier {
            entries: &[103860], // Psychic Voice (-10 s)
            delta_ms: -10_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[257],
        id: 88625,
        name: "Holy Word: Chastise",
        category: SpellCategory::Control,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[103776],
        priority: 2,
        aura_ids: &[200196, 200200],
        modifiers: &[CooldownModifier {
            entries: &[103733], // Holy Celerity (-15 s)
            delta_ms: -15_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[258],
        id: 64044,
        name: "Psychic Horror",
        category: SpellCategory::Control,
        cd_ms: 45_000,
        requires: SpellRequires::CastOnly, // No active 12.1.5/12.1.7 tree entry; track only if cast.
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_PRIEST,
        id: 605,
        name: "Mind Control",
        category: SpellCategory::Control,
        cd_ms: 0,
        requires: SpellRequires::Entry,
        entries: &[103862],
        situational: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_PRIEST,
        id: 205364,
        name: "Dominate Mind",
        category: SpellCategory::Control,
        cd_ms: 30_000,
        requires: SpellRequires::Entry,
        entries: &[103678],
        situational: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_PRIEST,
        id: 32375,
        name: "Mass Dispel",
        category: SpellCategory::Control,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[136157],
        situational: true,
        modifiers: &[CooldownModifier {
            pvp: Some(426438), // Improved Mass Dispel (-75 s)
            delta_ms: -75_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[256, 257],
        id: 527,
        name: "Purify",
        category: SpellCategory::Control,
        cd_ms: 8_000,
        requires: SpellRequires::Base,
        situational: true,
        modifiers: &[CooldownModifier {
            pvp: Some(196439), // Purification (+1 charge)
            extra_charges: 1,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[258],
        id: 213634,
        name: "Purify Disease",
        category: SpellCategory::Control,
        cd_ms: 8_000,
        requires: SpellRequires::Entry,
        entries: &[103854],
        situational: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_PRIEST,
        id: 528,
        name: "Dispel Magic",
        category: SpellCategory::Control,
        cd_ms: 0,
        requires: SpellRequires::Entry,
        entries: &[103677],
        situational: true,
        ..SpellDef::DEFAULT
    },
    // --- Defensives ---
    SpellDef {
        specs: ALL_PRIEST,
        id: 19236,
        name: "Desperate Prayer",
        category: SpellCategory::Defense,
        cd_ms: 90_000,
        requires: SpellRequires::Entry,
        entries: &[134846],
        modifiers: &[CooldownModifier {
            entries: &[103828, 103831], // Angel's Mercy (-20 s)
            delta_ms: -20_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_PRIEST,
        id: 586,
        name: "Fade",
        category: SpellCategory::Defense,
        cd_ms: 30_000,
        requires: SpellRequires::Entry,
        entries: &[134849],
        aura_ids: &[408558], // Phase Shift PvP aura
        modifiers: &[CooldownModifier {
            entries: &[103836], // Improved Fade (-5 s)
            delta_ms: -5_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[258],
        id: 47585,
        name: "Dispersion",
        category: SpellCategory::Defense,
        cd_ms: 120_000,
        requires: SpellRequires::Base,
        modifiers: &[CooldownModifier {
            entries: &[134850], // Intangibility (-30 s)
            delta_ms: -30_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[258],
        id: 15286,
        name: "Vampiric Embrace",
        category: SpellCategory::Defense,
        cd_ms: 120_000,
        requires: SpellRequires::Base,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[256],
        id: 33206,
        name: "Pain Suppression",
        category: SpellCategory::Defense,
        cd_ms: 180_000,
        requires: SpellRequires::Entry,
        entries: &[103713],
        modifiers: &[CooldownModifier {
            entries: &[103714], // Protector of the Frail (+1 charge)
            extra_charges: 1,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[256],
        id: 62618,
        name: "Power Word: Barrier",
        category: SpellCategory::Defense,
        cd_ms: 180_000,
        requires: SpellRequires::Entry,
        entries: &[103687],
        aura_ids: &[81782],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[256],
        id: 421453,
        name: "Ultimate Penitence",
        category: SpellCategory::Defense,
        cd_ms: 240_000,
        requires: SpellRequires::Entry,
        entries: &[116182],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[256],
        id: 472433,
        name: "Evangelism",
        category: SpellCategory::Defense,
        cd_ms: 90_000,
        requires: SpellRequires::Entry,
        entries: &[103702],
        modifiers: &[CooldownModifier {
            pvp: Some(236499), // Ultimate Radiance (-45 s)
            delta_ms: -45_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[256],
        id: 194509,
        name: "Power Word: Radiance",
        category: SpellCategory::Defense,
        cd_ms: 20_000,
        requires: SpellRequires::Entry,
        entries: &[103722],
        modifiers: &[
            CooldownModifier {
                entries: &[103720], // Bright Pupil (-3 s)
                delta_ms: -3_000,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                entries: &[103721], // Light's Promise (+1 charge)
                extra_charges: 1,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[257],
        id: 47788,
        name: "Guardian Spirit",
        category: SpellCategory::Defense,
        cd_ms: 180_000,
        requires: SpellRequires::Entry,
        entries: &[103774],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[257],
        id: 200183,
        name: "Apotheosis",
        category: SpellCategory::Defense,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[103748],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[257],
        id: 64843,
        name: "Divine Hymn",
        category: SpellCategory::Defense,
        cd_ms: 180_000,
        requires: SpellRequires::Entry,
        entries: &[103755],
        aura_ids: &[64844],
        modifiers: &[CooldownModifier {
            entries: &[103747], // Seraphic Crescendo (-60 s)
            delta_ms: -60_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[257],
        id: 2050,
        name: "Holy Word: Serenity",
        category: SpellCategory::Defense,
        cd_ms: 45_000,
        requires: SpellRequires::Entry,
        entries: &[103775],
        modifiers: &[
            CooldownModifier {
                entries: &[103733], // Holy Celerity (-15 s)
                delta_ms: -15_000,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                entries: &[103743], // Miracle Worker (+1 charge)
                extra_charges: 1,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[257],
        id: 34861,
        name: "Holy Word: Sanctify",
        category: SpellCategory::Defense,
        cd_ms: 45_000,
        requires: SpellRequires::Entry,
        entries: &[103766],
        modifiers: &[
            CooldownModifier {
                entries: &[103733], // Holy Celerity (-15 s)
                delta_ms: -15_000,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                entries: &[103743], // Miracle Worker (+1 charge)
                extra_charges: 1,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[257],
        id: 215769,
        name: "Spirit of Redemption",
        category: SpellCategory::Defense,
        cd_ms: 120_000,
        requires: SpellRequires::Pvp,
        pvp_also: &[215982], // Spirit of the Redeemer PvP talent -> casts 215769
        ..SpellDef::DEFAULT
    },
    // Legacy/pruned Priest saves tracked strictly CastOnly if ever logged (zero false positives).
    SpellDef {
        specs: ALL_PRIEST,
        id: 108968,
        name: "Void Shift",
        category: SpellCategory::Defense,
        cd_ms: 300_000,
        requires: SpellRequires::CastOnly,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[257],
        id: 197268,
        name: "Ray of Hope",
        category: SpellCategory::Defense,
        cd_ms: 90_000,
        requires: SpellRequires::CastOnly,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_PRIEST,
        id: 328530,
        name: "Divine Ascension",
        category: SpellCategory::Defense,
        cd_ms: 60_000,
        requires: SpellRequires::CastOnly,
        ..SpellDef::DEFAULT
    },
    // --- Offense ---
    SpellDef {
        specs: ALL_PRIEST,
        id: 10060,
        name: "Power Infusion",
        category: SpellCategory::Offense,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[103834],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_PRIEST,
        id: 32379,
        name: "Shadow Word: Death",
        category: SpellCategory::Offense,
        cd_ms: 10_000,
        requires: SpellRequires::Entry,
        entries: &[103864],
        conditional: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[256, 258],
        id: 375901,
        name: "Mindgames",
        category: SpellCategory::Offense,
        cd_ms: 45_000,
        requires: SpellRequires::Pvp,
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[257],
        id: 120517,
        name: "Halo",
        category: SpellCategory::Offense,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[134273],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[258],
        id: 228260,
        name: "Voidform",
        category: SpellCategory::Offense,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[103674],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[258],
        id: 263165,
        name: "Void Torrent",
        category: SpellCategory::Offense,
        cd_ms: 30_000,
        requires: SpellRequires::Entry,
        entries: &[117287],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[258],
        id: 1227280,
        name: "Tentacle Slam",
        category: SpellCategory::Offense,
        cd_ms: 15_000,
        requires: SpellRequires::Entry,
        entries: &[115448],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[258],
        id: 120644,
        name: "Halo",
        category: SpellCategory::Offense,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[117300],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[258],
        id: 211522,
        name: "Psyfiend",
        category: SpellCategory::Offense,
        cd_ms: 45_000,
        requires: SpellRequires::Pvp,
        priority: 2,
        ..SpellDef::DEFAULT
    },
    // --- Mobility ---
    SpellDef {
        specs: ALL_PRIEST,
        id: 73325,
        name: "Leap of Faith",
        category: SpellCategory::Mobility,
        cd_ms: 90_000,
        requires: SpellRequires::Entry,
        entries: &[103867],
        modifiers: &[CooldownModifier {
            entries: &[103849], // Move with Grace (-30 s)
            delta_ms: -30_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_PRIEST,
        id: 121536,
        name: "Angelic Feather",
        category: SpellCategory::Mobility,
        cd_ms: 20_000,
        charges: 3,
        requires: SpellRequires::Entry,
        entries: &[103853],
        ..SpellDef::DEFAULT
    },
];

pub const DEATH_SAVES: &[DeathSave] = &[
    DeathSave {
        rule: DeathRule::D2,
        specs: ALL_PRIEST,
        id: 19236,
        name: "Desperate Prayer",
        cd_ms: 90_000,
        entries: &[134846],
        uncertain: true,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D2,
        specs: &[258],
        id: 47585,
        name: "Dispersion",
        cd_ms: 120_000,
        modifier: 134850, // Intangibility (-30 s)
        adjusted_ms: 90_000,
        stunned: true,
        while_feared: true,
        reduction: 75,
        while_silenced: true,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D3,
        specs: &[256],
        id: 33206,
        name: "Pain Suppression",
        cd_ms: 180_000,
        entries: &[103713],
        range: 40,
        second: 103714,
        stunned: true,
        reduction: 40,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D3,
        specs: &[257],
        id: 47788,
        name: "Guardian Spirit",
        cd_ms: 180_000,
        entries: &[103774],
        range: 40,
        stunned: true,
        uncertain: true,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D3,
        specs: &[256],
        id: 62618,
        name: "Power Word: Barrier",
        cd_ms: 180_000,
        entries: &[103687],
        aura_ids: &[81782],
        range: 40,
        reduction: 20,
        uncertain: true,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D2,
        specs: &[256],
        id: 33206,
        name: "Pain Suppression",
        cd_ms: 180_000,
        entries: &[103713],
        second: 103714,
        stunned: true,
        reduction: 40,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D2,
        specs: &[257],
        id: 47788,
        name: "Guardian Spirit",
        cd_ms: 180_000,
        entries: &[103774],
        stunned: true,
        uncertain: true,
        ..DeathSave::DEFAULT
    },
];

pub const CLASS: ClassDef = ClassDef {
    id: ClassId::Priest,
    name: "Priest",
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
    fn pain_suppression_d3_usable_while_stunned_but_blocked_by_silence() {
        let base = arena([
            (256, "(1,103713,1)", ""),
            (260, "", ""),
            (254, "", ""),
            (260, "", ""),
        ]);
        let stunned = run_round(
            &(base.clone() + &aura_applied(6, 1, 0, 408, "Kidney Shot") + &kill(2, 1)),
        );
        assert!(
            stunned
                .death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D3 && d.spell_id == 33206)
        );
        let silenced = run_round(
            &(base + &aura_applied(6, 1, 0, 15487, "Silence") + &kill(2, 1)),
        );
        assert!(
            silenced
                .death_findings
                .iter()
                .all(|d| d.spell_id != 33206)
        );
    }

    #[test]
    fn power_word_barrier_aura_81782_suppresses_duplicate_d3_finding() {
        let base = arena([
            (256, "(1,103687,1)", ""),
            (260, "", ""),
            (254, "", ""),
            (260, "", ""),
        ]);
        let unprotected = run_round(&(base.clone() + &kill(2, 1)));
        assert!(
            unprotected
                .death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D3 && d.spell_id == 62618)
        );
        let under_barrier = run_round(
            &(base + &aura_applied(6, 0, 2, 81782, "Power Word: Barrier") + &kill(2, 1)),
        );
        assert!(
            under_barrier
                .death_findings
                .iter()
                .all(|d| d.spell_id != 62618)
        );
    }

    #[test]
    fn healer_personal_d2_vs_external_d3_and_range_check() {
        let holy = arena([
            (257, "(1,103774,1)", ""),
            (260, "", ""),
            (254, "", ""),
            (260, "", ""),
        ]);
        // Personal death -> D2 Guardian Spirit.
        let self_death = run_round(&(holy.clone() + &kill(0, 1)));
        assert!(
            self_death
                .death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D2 && d.spell_id == 47788)
        );
        // Ally death out of 40 yd range -> D3 suppressed.
        let out_of_range = run_round(
            &(holy
                + &hit(8, 2, 1)
                + &pos(9, 0, 0.0, 0.0)
                + &pos(9, 2, 48.0, 0.0)
                + &hit(10, 2, 1)
                + &died(10, 2)),
        );
        assert!(
            out_of_range
                .death_findings
                .iter()
                .all(|d| d.spell_id != 47788)
        );
    }

    #[test]
    fn shadow_dispersion_works_while_silenced_and_silence_kick_tracks() {
        let shadow = arena([
            (258, "(1,103674,1)", ""),
            (267, "", ""),
            (256, "", ""),
            (260, "", ""),
        ]);
        let r = run_round(
            &(shadow.clone()
                + &cast_start(3, 1, 0, 5782, "Fear")
                + &cast_on(4, 0, 1, 15487, "Silence")
                + &interrupt(4, 0, 1, 15487, "Silence", 5782, "Fear")
                + &aura_applied(6, 1, 0, 15487, "Silence")
                + &kill(0, 4)),
        );
        assert_eq!(r.kicks.len(), 1);
        assert!(r.kicks[0].landed);
        assert!(
            r.death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D2 && d.spell_id == 47585)
        );
        // Untalented Disc Priest does not emit Guardian Spirit or Dispersion findings.
        let disc = arena([(256, "", ""), (260, "", ""), (254, "", ""), (260, "", "")]);
        let r2 = run_round(&(disc + &kill(0, 4)));
        assert!(r2.death_findings.is_empty());
    }

    #[test]
    fn unused_priority_spell_flags_after_60s_and_situational_dispels_do_not() {
        let log = arena([
            (257, "(1,103776,1),(2,136157,1)", ""), // Holy Word: Chastise + Mass Dispel
            (260, "", ""),
            (254, "", ""),
            (260, "", ""),
        ]) + &hit(5, 1, 2)
            + &end_match(80, 0);
        let r = run_round(&log);
        assert!(
            r.findings
                .iter()
                .any(|f| f.fact.starts_with("No Holy Word: Chastise cast"))
        );
        assert!(
            r.findings
                .iter()
                .all(|f| !f.fact.contains("Purify") && !f.fact.contains("Mass Dispel"))
        );
    }

    #[test]
    fn pain_suppression_second_charge_talent_handles_spent_vs_remaining_charge() {
        let one = arena([
            (256, "(1,103713,1)", ""),
            (260, "", ""),
            (254, "", ""),
            (260, "", ""),
        ]) + &cast(2, 0, 33206)
            + &kill(2, 1);
        assert!(run_round(&one).death_findings.iter().all(|d| d.spell_id != 33206));

        let two = arena([
            (256, "(1,103713,1),(2,103714,1)", ""),
            (260, "", ""),
            (254, "", ""),
            (260, "", ""),
        ]) + &cast(2, 0, 33206)
            + &kill(2, 1);
        let r2 = run_round(&two);
        assert!(
            r2.death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D3 && d.spell_id == 33206)
        );
        assert!(r2.cooldowns.iter().any(|c| c.id == 33206 && c.charges == 2));
    }

    #[test]
    fn shadow_silence_cast_15487_matches_interrupt_alias_220543() {
        let shadow = arena([
            (258, "", ""),
            (267, "", ""),
            (256, "", ""),
            (260, "", ""),
        ]) + &cast_start(3, 1, 0, 5782, "Fear")
            + &cast_on(4, 0, 1, 15487, "Silence")
            + &interrupt(4, 0, 1, 220543, "Silence", 5782, "Fear");
        let r = run_round(&shadow);
        assert_eq!(r.kicks.len(), 1);
        assert!(r.kicks[0].landed);
        assert_eq!(r.kicks[0].reason, "Interrupted Fear.");
        assert!(r.cooldowns.iter().any(|c| c.id == 15487 && c.uses == 1));
    }
}
