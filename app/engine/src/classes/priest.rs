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
        dedup_cross_target: true, // Twins of the Sun Priestess logs ally + self casts 16-50 ms apart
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

/// DB2 `TraitNodeEntry.ID` for Holy Priest talent Guardian Angel (SpellID `200209`, 12.1.7.71586).
pub(crate) const GUARDIAN_ANGEL_ENTRY: u32 = 128315;

/// Guardian Angel (Holy Priest, entry `128315`): when Guardian Spirit (`47788`) expires
/// naturally without proccing its cheat-death (`48153`), remaining cooldown is reduced to
/// 60 s (`60_000 ms`). Requires Guardian Angel talented in `player.entries`; any `48153`
/// proc heal across `applied_at..=remove_at + 500` or target death within `500 ms` of removal
/// suppresses the reduction so Guardian Spirit stays on its full 180 s cooldown.
pub(crate) fn guardian_spirit_cdr_events(
    player: &crate::parse::Player,
    events: &[crate::parse::Event],
    actor: crate::parse::UnitId,
) -> Vec<crate::cooldown::CooldownEvent> {
    use crate::parse::{EventKind, UnitId};
    use std::collections::HashMap;

    const GS_FULL_DURATION_MIN_MS: u32 = 9_500;
    const GUARDIAN_ANGEL_REMAINING_MS: u32 = 60_000;

    if !player.entries.contains(&GUARDIAN_ANGEL_ENTRY) {
        return Vec::new();
    }

    let mut open: HashMap<UnitId, u32> = HashMap::new();
    let mut out = Vec::new();
    for e in events {
        if e.id != 47788 || e.src != actor {
            continue;
        }
        if e.apply() {
            open.insert(e.dst, e.at);
        } else if e.kind == EventKind::SpellAuraRemoved
            && let Some(applied_at) = open.remove(&e.dst)
            && e.at.saturating_sub(applied_at) >= GS_FULL_DURATION_MIN_MS
        {
            let proc_end = e.at.saturating_add(500);
            let target_died_or_procced = events.iter().any(|ev| {
                ev.dst == e.dst
                    && ((ev.id == 48153
                        && matches!(ev.kind, EventKind::SpellHeal | EventKind::SpellCastSuccess)
                        && ev.at >= applied_at
                        && ev.at <= proc_end)
                        || (ev.player_death && ev.at.abs_diff(e.at) <= 500))
            });
            if !target_died_or_procced {
                out.push(crate::cooldown::CooldownEvent::ReduceTo {
                    at_ms: e.at,
                    remaining_ms: GUARDIAN_ANGEL_REMAINING_MS,
                });
            }
        }
    }
    out
}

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
        let stunned =
            run_round(&(base.clone() + &aura_applied(6, 1, 0, 408, "Kidney Shot") + &kill(2, 1)));
        assert!(
            stunned
                .death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D3 && d.spell_id == 33206)
        );
        let silenced = run_round(&(base + &aura_applied(6, 1, 0, 15487, "Silence") + &kill(2, 1)));
        assert!(silenced.death_findings.iter().all(|d| d.spell_id != 33206));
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
        let under_barrier =
            run_round(&(base + &aura_applied(6, 0, 2, 81782, "Power Word: Barrier") + &kill(2, 1)));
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
        assert!(
            run_round(&one)
                .death_findings
                .iter()
                .all(|d| d.spell_id != 33206)
        );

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
        let shadow = arena([(258, "", ""), (267, "", ""), (256, "", ""), (260, "", "")])
            + &cast_start(3, 1, 0, 5782, "Fear")
            + &cast_on(4, 0, 1, 15487, "Silence")
            + &interrupt(4, 0, 1, 220543, "Silence", 5782, "Fear");
        let r = run_round(&shadow);
        assert_eq!(r.kicks.len(), 1);
        assert!(r.kicks[0].landed);
        assert_eq!(r.kicks[0].reason, "Interrupted Fear.");
        assert!(r.cooldowns.iter().any(|c| c.id == 15487 && c.uses == 1));
    }

    #[test]
    fn f6_power_infusion_twins_double_cast_dedups_to_one_use() {
        let log = arena([
            (257, "(1,103834,1)", ""),
            (260, "", ""),
            (254, "", ""),
            (260, "", ""),
        ]) + &at_ms(
            16_749,
            "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-2,nil,0x512,0,10060,\"Power Infusion\",0x2",
        ) + &at_ms(
            16_799,
            "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-0,nil,0x511,0,10060,\"Power Infusion\",0x2",
        ) + &end_match(60, 0);
        let r = run_round(&log);
        let pi = r
            .cooldowns
            .iter()
            .find(|c| c.id == 10060)
            .expect("Power Infusion tracked");
        assert_eq!(
            pi.uses, 1,
            "Twins of the Sun Priestess ally+self cast 50 ms apart must dedup to 1 use"
        );
        assert_eq!(pi.cast_times, vec![16_749]);
    }

    #[test]
    fn f6_guardian_spirit_guardian_angel_60s_cdr_when_expiring_without_proc() {
        let talented = arena([
            (257, "(1,103774,1),(2,128315,1)", ""), // Guardian Spirit + Guardian Angel (128315)
            (260, "", ""),
            (254, "", ""),
            (260, "", ""),
        ]);
        let untalented = arena([
            (257, "(1,103774,1)", ""), // Guardian Spirit only — NO Guardian Angel (128315)
            (260, "", ""),
            (254, "", ""),
            (260, "", ""),
        ]);
        let gs_heal_proc = |t_ms: u32, dst: u32| {
            at_ms(
                t_ms,
                &format!(
                    "SPELL_HEAL,Player-0,nil,0x511,0,Player-{dst},nil,0x512,0,48153,\"Guardian Spirit\",0x2,0000000000000000,0000000000000000,0,0,0,0,0,0,0,0,0,0,0,0,0.0,0.0,0,0,0,250000,250000,0,0,nil"
                ),
            )
        };

        // 1. Talented + natural expiration at 22 s (12 s, no proc) -> ready at 82 s -> D3 fires at 90 s.
        let natural_expire = talented.clone()
            + &cast_on(10, 0, 2, 47788, "Guardian Spirit")
            + &aura_applied(10, 0, 2, 47788, "Guardian Spirit")
            + &aura_removed(22, 0, 2, 47788, "Guardian Spirit")
            + &hit(88, 2, 1)
            + &hit_dmg(90, 2, 1, 100, 50)
            + &died(90, 2)
            + &end_match(92, 1);
        let r_nat = run_round(&natural_expire);
        assert!(
            r_nat
                .death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D3 && d.spell_id == 47788),
            "Guardian Spirit with Guardian Angel (128315) should be ready after 60 s CDR on natural expiration"
        );

        // 2. Untalented Holy Priest (no Guardian Angel 128315) -> GS stays on full 180 s CD -> NO D3 at 90 s.
        let untalented_log = untalented
            + &cast_on(10, 0, 2, 47788, "Guardian Spirit")
            + &aura_applied(10, 0, 2, 47788, "Guardian Spirit")
            + &aura_removed(22, 0, 2, 47788, "Guardian Spirit")
            + &hit(88, 2, 1)
            + &hit_dmg(90, 2, 1, 100, 50)
            + &died(90, 2)
            + &end_match(92, 1);
        assert!(
            run_round(&untalented_log)
                .death_findings
                .iter()
                .all(|d| d.spell_id != 47788),
            "Untalented Holy Priest (missing Guardian Angel 128315) must keep full 180 s GS cooldown"
        );

        // 3. Talented + mid-aura SPELL_HEAL 48153 proc (at 15 s during 10..22 s aura) -> full 180 s CD!
        let mid_aura_proc = talented.clone()
            + &cast_on(10, 0, 2, 47788, "Guardian Spirit")
            + &aura_applied(10, 0, 2, 47788, "Guardian Spirit")
            + &gs_heal_proc(15_000, 2)
            + &aura_removed(22, 0, 2, 47788, "Guardian Spirit")
            + &hit(88, 2, 1)
            + &hit_dmg(90, 2, 1, 100, 50)
            + &died(90, 2)
            + &end_match(92, 1);
        assert!(
            run_round(&mid_aura_proc)
                .death_findings
                .iter()
                .all(|d| d.spell_id != 47788),
            "Mid-aura 48153 cheat-death proc must keep Guardian Spirit on full 180 s cooldown"
        );

        // 4. Talented + SPELL_HEAL 48153 proc right at removal (22 s) -> full 180 s CD!
        let removal_proc = talented.clone()
            + &cast_on(10, 0, 2, 47788, "Guardian Spirit")
            + &aura_applied(10, 0, 2, 47788, "Guardian Spirit")
            + &gs_heal_proc(22_000, 2)
            + &aura_removed(22, 0, 2, 47788, "Guardian Spirit")
            + &hit(88, 2, 1)
            + &hit_dmg(90, 2, 1, 100, 50)
            + &died(90, 2)
            + &end_match(92, 1);
        assert!(
            run_round(&removal_proc)
                .death_findings
                .iter()
                .all(|d| d.spell_id != 47788),
            "Removal-time 48153 cheat-death proc must keep Guardian Spirit on full 180 s cooldown"
        );

        // 5. Talented + consumed early at 14 s (4 s duration) -> full 180 s CD!
        let procced_early = talented
            + &cast_on(10, 0, 2, 47788, "Guardian Spirit")
            + &aura_applied(10, 0, 2, 47788, "Guardian Spirit")
            + &aura_removed(14, 0, 2, 47788, "Guardian Spirit")
            + &hit(88, 2, 1)
            + &hit_dmg(90, 2, 1, 100, 50)
            + &died(90, 2)
            + &end_match(92, 1);
        assert!(
            run_round(&procced_early)
                .death_findings
                .iter()
                .all(|d| d.spell_id != 47788),
            "Guardian Spirit consumed early (cheat-death proc) must keep full 180 s cooldown"
        );

        // 6. Talented + target dies right as GS removes at 22 s (3v3: Ally-2 dies at 22 s,
        //    Ally-4 dies at 90 s) -> target death suppresses CDR so GS stays on 180 s CD!
        let mut log_3v3 = line(0, HEADER) + &line(0, "ARENA_MATCH_START,1505,42,3v3,1");
        for (i, team, spec_id, entries) in [
            (0, 0, 257, "(1,103774,1),(2,128315,1)"),
            (1, 1, 260, ""),
            (2, 0, 254, ""),
            (3, 1, 260, ""),
            (4, 0, 70, ""),
            (5, 1, 64, ""),
        ] {
            log_3v3 += &line(
                0,
                &format!(
                    "COMBATANT_INFO,Player-{i},{team},{}{spec_id},[{entries}],(0),[]",
                    "0,".repeat(22)
                ),
            );
        }
        log_3v3 += &line(
            1,
            "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-1,nil,0x548,0,99,\"Test\",1",
        );
        log_3v3 += &(cast_on(10, 0, 2, 47788, "Guardian Spirit")
            + &aura_applied(10, 0, 2, 47788, "Guardian Spirit")
            + &aura_removed(22, 0, 2, 47788, "Guardian Spirit")
            + &died(22, 2)
            + &cast_on(87, 4, 1, 35395, "Crusader Strike")
            + &hit(88, 4, 1)
            + &hit_dmg(90, 4, 1, 100, 50)
            + &died(90, 4)
            + &end_match(92, 1));
        let r_died_at_rem = run_round(&log_3v3);
        assert!(
            r_died_at_rem
                .death_findings
                .iter()
                .all(|d| d.spell_id != 47788),
            "Target dying at GS removal must suppress Guardian Angel 60 s CDR"
        );
    }

    #[test]
    fn f6_sanctified_ground_spirit_of_redemption_and_benediction_catalog_entries() {
        assert!(crate::classes::is_immune_aura(289655));
        assert!(crate::classes::is_immune_aura(215769));
        assert!(crate::classes::is_untargetable(215769));
        assert!(crate::classes::is_important_heal(1262763));
    }
}
