//! Warlock (Affliction 265, Demonology 266, Destruction 267).
//!
//! Retail Midnight 12.1.7 spells, pet-cast interrupt/CC tracking (`include_pet_casts` + `cast_aliases`),
//! talent entry gates, cooldown modifiers, D2 death saves, and class-specific unit tests verified
//! against 12.1.5/12.1.7 talent trees, DB2 tables, `death-v1.json`, and archived 12.1.7 arena logs.

use super::{
    ClassAuras, ClassDef, ClassId, CooldownModifier, DeathSave, SpecDef, SpecRole, SpellCategory,
    SpellDef, SpellRequires,
};
use crate::DeathRule;

const ALL_WARLOCK: &[u32] = &[265, 266, 267];

pub const SPECS: &[SpecDef] = &[
    SpecDef {
        id: 265,
        class: ClassId::Warlock,
        class_name: "Warlock",
        name: "Affliction",
        role: SpecRole::RangedDps,
        i6_core_controls: &["Mortal Coil", "Shadowfury", "Howl of Terror"],
    },
    SpecDef {
        id: 266,
        class: ClassId::Warlock,
        class_name: "Warlock",
        name: "Demonology",
        role: SpecRole::RangedDps,
        i6_core_controls: &["Axe Toss", "Mortal Coil", "Shadowfury", "Howl of Terror"],
    },
    SpecDef {
        id: 267,
        class: ClassId::Warlock,
        class_name: "Warlock",
        name: "Destruction",
        role: SpecRole::RangedDps,
        i6_core_controls: &["Mortal Coil", "Shadowfury", "Howl of Terror"],
    },
];

pub const SPELLS: &[SpellDef] = &[
    // --- Kicks (Pet-cast & Command Demon / Grimoire of Sacrifice aliases) ---
    SpellDef {
        specs: &[265, 267],
        id: 19647,
        name: "Spell Lock",
        category: SpellCategory::Kick,
        cd_ms: 24_000,
        range: 40,
        requires: SpellRequires::Base,
        cast_aliases: &[119910, 132409],
        include_pet_casts: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[266],
        id: 19647,
        name: "Spell Lock",
        category: SpellCategory::Kick,
        cd_ms: 24_000,
        range: 40,
        requires: SpellRequires::CastOnly,
        cast_aliases: &[119910, 132409],
        include_pet_casts: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[266],
        id: 89766,
        name: "Axe Toss",
        category: SpellCategory::Control,
        cd_ms: 30_000,
        requires: SpellRequires::Entry,
        entries: &[135319], // Summon Felguard
        priority: 2,
        cast_aliases: &[119914],
        include_pet_casts: true,
        ..SpellDef::DEFAULT
    },
    // --- Controls ---
    SpellDef {
        specs: ALL_WARLOCK,
        id: 6789,
        name: "Mortal Coil",
        category: SpellCategory::Control,
        cd_ms: 45_000,
        requires: SpellRequires::Entry,
        entries: &[91452],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_WARLOCK,
        id: 30283,
        name: "Shadowfury",
        category: SpellCategory::Control,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[91457],
        priority: 2,
        modifiers: &[CooldownModifier {
            entries: &[91451], // Oppressive Darkness (-15 s)
            delta_ms: -15_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_WARLOCK,
        id: 5484,
        name: "Howl of Terror",
        category: SpellCategory::Control,
        cd_ms: 40_000,
        requires: SpellRequires::Entry,
        entries: &[91458],
        priority: 2,
        modifiers: &[
            CooldownModifier {
                entries: &[91451], // Oppressive Darkness (-5 s)
                delta_ms: -5_000,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                entries: &[118837], // Annihilan's Bellow (-10 s)
                delta_ms: -10_000,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_WARLOCK,
        id: 5782,
        name: "Fear",
        category: SpellCategory::Control,
        cd_ms: 0,
        requires: SpellRequires::Base,
        aura_ids: &[118699, 130616],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_WARLOCK,
        id: 6358,
        name: "Seduction",
        category: SpellCategory::Control,
        cd_ms: 30_000,
        requires: SpellRequires::CastOnly,
        situational: true,
        cast_aliases: &[119909, 261589],
        include_pet_casts: true,
        modifiers: &[CooldownModifier {
            entries: &[91447], // Teachings of the Black Harvest (-10 s)
            delta_ms: -10_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_WARLOCK,
        id: 710,
        name: "Banish",
        category: SpellCategory::Control,
        cd_ms: 0,
        requires: SpellRequires::Entry,
        entries: &[91454],
        situational: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_WARLOCK,
        id: 334275,
        name: "Curse of Exhaustion",
        category: SpellCategory::Control,
        cd_ms: 0,
        requires: SpellRequires::Entry,
        entries: &[136107],
        situational: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_WARLOCK,
        id: 1714,
        name: "Curse of Tongues",
        category: SpellCategory::Control,
        cd_ms: 0,
        requires: SpellRequires::Entry,
        entries: &[136106],
        situational: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_WARLOCK,
        id: 702,
        name: "Curse of Weakness",
        category: SpellCategory::Control,
        cd_ms: 0,
        requires: SpellRequires::Base,
        situational: true,
        cast_aliases: &[442804], // Curse of the Satyr (Hellcaller)
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_WARLOCK,
        id: 1271802,
        name: "Blight of Tongues",
        category: SpellCategory::Control,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[136738],
        situational: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_WARLOCK,
        id: 1271748,
        name: "Blight of Weakness",
        category: SpellCategory::Control,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[136108],
        situational: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_WARLOCK,
        id: 353294,
        name: "Shadow Rift",
        category: SpellCategory::Control,
        cd_ms: 60_000,
        requires: SpellRequires::Pvp,
        situational: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_WARLOCK,
        id: 410598,
        name: "Soul Rip",
        category: SpellCategory::Control,
        cd_ms: 60_000,
        requires: SpellRequires::Pvp,
        priority: 2,
        ..SpellDef::DEFAULT
    },
    // --- Defensives ---
    SpellDef {
        specs: ALL_WARLOCK,
        id: 104773,
        name: "Unending Resolve",
        category: SpellCategory::Defense,
        cd_ms: 180_000,
        requires: SpellRequires::Base,
        modifiers: &[CooldownModifier {
            entries: &[91467], // Dark Accord (-45 s)
            delta_ms: -45_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_WARLOCK,
        id: 108416,
        name: "Dark Pact",
        category: SpellCategory::Defense,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[91444],
        modifiers: &[CooldownModifier {
            entries: &[91445], // Frequent Donor (-15 s)
            delta_ms: -15_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_WARLOCK,
        id: 212295,
        name: "Nether Ward",
        category: SpellCategory::Defense,
        cd_ms: 45_000,
        requires: SpellRequires::Pvp,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_WARLOCK,
        id: 385899,
        name: "Soulburn",
        category: SpellCategory::Defense,
        cd_ms: 6_000,
        requires: SpellRequires::Entry,
        entries: &[91469],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_WARLOCK,
        id: 452930,
        name: "Demonic Healthstone",
        category: SpellCategory::Defense,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[91434], // Pact of Gluttony
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_WARLOCK,
        id: 333889,
        name: "Fel Domination",
        category: SpellCategory::Defense,
        cd_ms: 180_000,
        requires: SpellRequires::Entry,
        entries: &[91439],
        modifiers: &[
            CooldownModifier {
                entries: &[91440], // Fel Pact (-60 s)
                delta_ms: -60_000,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                entries: &[117421], // Eternal Servitude (-90 s)
                delta_ms: -90_000,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
    // --- Mobility ---
    SpellDef {
        specs: ALL_WARLOCK,
        id: 48020,
        name: "Demonic Circle: Teleport",
        category: SpellCategory::Mobility,
        cd_ms: 30_000,
        requires: SpellRequires::Entry,
        entries: &[124694], // Demonic Circle
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_WARLOCK,
        id: 111771,
        name: "Demonic Gateway",
        category: SpellCategory::Mobility,
        cd_ms: 10_000,
        requires: SpellRequires::Entry,
        entries: &[91466],
        situational: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: ALL_WARLOCK,
        id: 111400,
        name: "Burning Rush",
        category: SpellCategory::Mobility,
        cd_ms: 0,
        requires: SpellRequires::Entry,
        entries: &[91460],
        situational: true,
        ..SpellDef::DEFAULT
    },
    // --- Offense (Affliction 265) ---
    SpellDef {
        specs: &[265],
        id: 205180,
        name: "Summon Darkglare",
        category: SpellCategory::Offense,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[91554],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[265],
        id: 1257052,
        name: "Dark Harvest",
        category: SpellCategory::Offense,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[136120],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[265],
        id: 48181,
        name: "Haunt",
        category: SpellCategory::Offense,
        cd_ms: 15_000,
        requires: SpellRequires::Entry,
        entries: &[91552],
        ..SpellDef::DEFAULT
    },
    // --- Offense (Hellcaller: Affliction 265, Destruction 267) ---
    SpellDef {
        specs: &[265, 267],
        id: 442726,
        name: "Malevolence",
        category: SpellCategory::Offense,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[117439],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    // --- Offense (Demonology 266) ---
    SpellDef {
        specs: &[266],
        id: 265187,
        name: "Summon Demonic Tyrant",
        category: SpellCategory::Offense,
        cd_ms: 60_000,
        requires: SpellRequires::Entry,
        entries: &[125850],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[266],
        id: 1276672,
        name: "Summon Doomguard",
        category: SpellCategory::Offense,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[125863],
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[266],
        id: 104316,
        name: "Call Dreadstalkers",
        category: SpellCategory::Offense,
        cd_ms: 20_000,
        requires: SpellRequires::Entry,
        entries: &[125837],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[266],
        id: 264130,
        name: "Power Siphon",
        category: SpellCategory::Offense,
        cd_ms: 30_000,
        requires: SpellRequires::Entry,
        entries: &[136731],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[266],
        id: 1276467,
        name: "Grimoire: Fel Ravager",
        category: SpellCategory::Offense,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[136725],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[266],
        id: 1276452,
        name: "Grimoire: Imp Lord",
        category: SpellCategory::Offense,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[136726],
        ..SpellDef::DEFAULT
    },
    // --- Offense (Destruction 267) ---
    SpellDef {
        specs: &[267],
        id: 1122,
        name: "Summon Infernal",
        category: SpellCategory::Offense,
        cd_ms: 120_000,
        requires: SpellRequires::Entry,
        entries: &[91502],
        priority: 2,
        modifiers: &[CooldownModifier {
            entries: &[91489], // Inferno (-30 s)
            delta_ms: -30_000,
            ..CooldownModifier::DEFAULT
        }],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[267],
        id: 80240,
        name: "Havoc",
        category: SpellCategory::Offense,
        cd_ms: 30_000,
        requires: SpellRequires::Entry,
        entries: &[91493],
        pvp_also: &[461917], // Bane of Havoc
        priority: 2,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[267],
        id: 152108,
        name: "Cataclysm",
        category: SpellCategory::Offense,
        cd_ms: 30_000,
        requires: SpellRequires::Entry,
        entries: &[91488],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[267],
        id: 6353,
        name: "Soul Fire",
        category: SpellCategory::Offense,
        cd_ms: 45_000,
        requires: SpellRequires::Entry,
        entries: &[134221],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[267],
        id: 196447,
        name: "Channel Demonfire",
        category: SpellCategory::Offense,
        cd_ms: 25_000,
        requires: SpellRequires::Entry,
        entries: &[128599],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[267],
        id: 17877,
        name: "Shadowburn",
        category: SpellCategory::Offense,
        cd_ms: 12_000,
        charges: 2,
        requires: SpellRequires::Entry,
        entries: &[91582],
        conditional: true,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[267],
        id: 17962,
        name: "Conflagrate",
        category: SpellCategory::Offense,
        cd_ms: 13_000,
        requires: SpellRequires::Entry,
        entries: &[91591],
        modifiers: &[
            CooldownModifier {
                entries: &[91587], // Improved Conflagrate (+1 charge)
                extra_charges: 1,
                ..CooldownModifier::DEFAULT
            },
            CooldownModifier {
                entries: &[91581], // Explosive Potential (-2 s)
                delta_ms: -2_000,
                ..CooldownModifier::DEFAULT
            },
        ],
        ..SpellDef::DEFAULT
    },
];

pub const DEATH_SAVES: &[DeathSave] = &[
    DeathSave {
        rule: DeathRule::D2,
        specs: ALL_WARLOCK,
        id: 104773,
        name: "Unending Resolve",
        cd_ms: 180_000,
        modifier: 91467, // Dark Accord (-45 s)
        adjusted_ms: 135_000,
        stunned: true,
        uncertain: true,
        reduction: 25,
        ..DeathSave::DEFAULT
    },
    DeathSave {
        rule: DeathRule::D2,
        specs: ALL_WARLOCK,
        id: 108416,
        name: "Dark Pact",
        cd_ms: 60_000,
        entries: &[91444],
        modifier: 91445, // Frequent Donor (-15 s)
        adjusted_ms: 45_000,
        stunned: true,
        uncertain: true,
        while_silenced: true,
        ..DeathSave::DEFAULT
    },
];

pub const CLASS: ClassDef = ClassDef {
    id: ClassId::Warlock,
    name: "Warlock",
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
    fn dark_pact_and_unending_resolve_usable_while_stunned() {
        let talented = arena([
            (267, "(1,91444,1)", ""),
            (260, "", ""),
            (260, "", ""),
            (260, "", ""),
        ]);
        let r = run_round(&(talented + &aura_applied(6, 1, 0, 408, "Kidney Shot") + &kill(0, 4)));
        assert!(
            r.death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D2 && d.spell_id == 108416)
        );
        assert!(r.death_findings.iter().any(|d| d.rule == DeathRule::D2
            && d.spell_id == 104773
            && d.finding.confidence == "Low"));

        let untalented = arena([(267, "", ""), (260, "", ""), (260, "", ""), (260, "", "")]);
        let r2 =
            run_round(&(untalented + &aura_applied(6, 1, 0, 408, "Kidney Shot") + &kill(0, 4)));
        assert!(r2.death_findings.iter().all(|d| d.spell_id != 108416));
        assert!(
            r2.death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D2 && d.spell_id == 104773)
        );
    }

    #[test]
    fn pet_cast_spell_lock_is_kick_and_demo_axe_toss_is_stun_control() {
        let aff = arena([(265, "", ""), (257, "", ""), (256, "", ""), (260, "", "")])
            + &line(
                2,
                "SPELL_SUMMON,Player-0,nil,0x511,0,Pet-0-Felhunter,nil,0x1111,0,691,\"Summon Felhunter\",32",
            )
            + &cast_start(3, 1, 0, 5782, "Fear")
            + &line(
                4,
                "SPELL_CAST_SUCCESS,Pet-0-Felhunter,nil,0x1111,0,Player-1,nil,0x548,0,19647,\"Spell Lock\",32",
            )
            + &line(
                4,
                "SPELL_INTERRUPT,Pet-0-Felhunter,nil,0x1111,0,Player-1,nil,0x548,0,19647,\"Spell Lock\",32,5782,\"Fear\",32",
            );
        let r = run_round(&aff);
        assert_eq!(r.kicks.len(), 1);
        assert!(r.kicks[0].landed);
        assert!(r.cooldowns.iter().any(|c| c.id == 19647 && c.uses == 1));

        let demo = arena([
            (266, "(1,135319,1)", ""),
            (257, "", ""),
            (256, "", ""),
            (260, "", ""),
        ]) + &line(
            2,
            "SPELL_SUMMON,Player-0,nil,0x511,0,Pet-0-Felguard,nil,0x1111,0,30146,\"Summon Felguard\",32",
        ) + &line(
            4,
            "SPELL_CAST_SUCCESS,Pet-0-Felguard,nil,0x1111,0,Player-1,nil,0x548,0,89766,\"Axe Toss\",1",
        ) + &line(
            4,
            "SPELL_AURA_APPLIED,Pet-0-Felguard,nil,0x1111,0,Player-1,nil,0x548,0,89766,\"Axe Toss\",1,DEBUFF",
        );
        let r2 = run_round(&demo);
        assert!(r2.kicks.is_empty(), "Axe Toss must not be scored as a kick");
        assert!(
            r2.cooldowns
                .iter()
                .any(|c| c.id == 89766 && c.category == "control" && c.uses == 1)
        );
        assert!(r2.cooldowns.iter().all(|c| c.id != 19647));

        // Victim stunned by Axe Toss (89766) gets no blame for a stun-blocked save (Aspect of the Turtle).
        let stunned_victim = arena([(254, "", ""), (266, "", ""), (260, "", ""), (260, "", "")])
            + &aura_applied(7, 1, 0, 89766, "Axe Toss")
            + &kill(0, 1);
        let r3 = run_round(&stunned_victim);
        assert!(
            r3.death_findings.iter().all(|d| d.spell_id != 186265),
            "Aspect of the Turtle must be blocked while stunned by Axe Toss: {:?}",
            r3.death_findings
        );
        assert!(r3.control_ms > 0, "Axe Toss must count toward control_ms");
    }

    #[test]
    fn nether_ward_pvp_gating_and_unending_resolve_spent_suppression() {
        let with_pvp = arena([
            (265, "(1,91467,1)", "0,212295"), // Dark Accord + Nether Ward PvP
            (260, "", ""),
            (260, "", ""),
            (260, "", ""),
        ]);
        // Unending Resolve fires when ready and resolves Dark Accord (-45 s) in cooldowns.
        let ready = run_round(&(with_pvp.clone() + &kill(0, 4)));
        assert!(
            ready
                .death_findings
                .iter()
                .any(|d| d.rule == DeathRule::D2 && d.spell_id == 104773)
        );
        assert!(
            ready
                .cooldowns
                .iter()
                .any(|c| c.id == 104773 && c.cd_ms == 135_000)
        );
        assert!(
            ready
                .cooldowns
                .iter()
                .any(|c| c.id == 212295 && c.cd_ms == 45_000)
        );

        // Spent Unending Resolve does not fire on death.
        let spent = run_round(&(with_pvp + &cast(2, 0, 104773) + &kill(0, 4)));
        assert!(spent.death_findings.iter().all(|d| d.spell_id != 104773));

        // Without PvP talent, Nether Ward is absent from cooldowns.
        let no_pvp = arena([(265, "", ""), (260, "", ""), (260, "", ""), (260, "", "")]);
        let r_no = run_round(&no_pvp);
        assert!(r_no.cooldowns.iter().all(|c| c.id != 212295));
    }

    #[test]
    fn unused_priority_control_flags_after_60s_and_situational_does_not() {
        let log = arena([
            (267, "(1,91452,1),(2,91454,1)", ""), // Mortal Coil + Banish
            (260, "", ""),
            (260, "", ""),
            (260, "", ""),
        ]) + &hit(5, 1, 4)
            + &end_match(80, 0);
        let r = run_round(&log);
        assert!(
            r.findings
                .iter()
                .any(|f| f.fact.starts_with("No Mortal Coil cast"))
        );
        assert!(
            r.findings
                .iter()
                .all(|f| !f.fact.contains("Banish") && !f.fact.contains("Curse"))
        );
    }

    #[test]
    fn spell_lock_command_demon_aliases_and_shadowfury_modifier_resolve() {
        let log = arena([
            (267, "(1,91457,1),(2,91451,1)", ""), // Shadowfury + Oppressive Darkness (-15 s)
            (257, "", ""),
            (256, "", ""),
            (260, "", ""),
        ]) + &cast_on(4, 0, 1, 132409, "Spell Lock");
        let r = run_round(&log);
        assert!(r.cooldowns.iter().any(|c| c.id == 19647 && c.uses == 1));
        assert!(
            r.cooldowns
                .iter()
                .any(|c| c.id == 30283 && c.cd_ms == 45_000)
        );
    }

    #[test]
    fn command_demon_same_ms_pet_and_player_casts_deduplicate_to_one_kick() {
        // Real 12.1.7 log pattern: Pet SPELL_CAST_SUCCESS 19647 + Player SPELL_CAST_SUCCESS 119910
        // at the exact same millisecond, followed by Pet SPELL_INTERRUPT 19647.
        let pet_first = arena([(265, "", ""), (257, "", ""), (256, "", ""), (260, "", "")])
            + &line(
                2,
                "SPELL_SUMMON,Player-0,nil,0x511,0,Pet-0-Felhunter,nil,0x1111,0,691,\"Summon Felhunter\",32",
            )
            + &cast_start(3, 1, 0, 118, "Polymorph")
            + &at_ms(
                4000,
                "SPELL_CAST_SUCCESS,Pet-0-Felhunter,nil,0x1111,0,Player-1,nil,0x548,0,19647,\"Spell Lock\",32",
            )
            + &at_ms(
                4000,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-1,nil,0x548,0,119910,\"Spell Lock\",1",
            )
            + &at_ms(
                4002,
                "SPELL_INTERRUPT,Pet-0-Felhunter,nil,0x1111,0,Player-1,nil,0x548,0,19647,\"Spell Lock\",32,118,\"Polymorph\",64",
            );
        let r = run_round(&pet_first);
        assert_eq!(r.kicks.len(), 1);
        assert!(r.kicks[0].landed);
        assert_eq!(r.kicks[0].reason, "Interrupted Polymorph.");
        assert!(r.cooldowns.iter().any(|c| c.id == 19647 && c.uses == 1));

        // Reverse order (Player 119910 first, Pet 19647 5 ms later) also collapses to 1 landed kick.
        let player_first = arena([(267, "", ""), (257, "", ""), (256, "", ""), (260, "", "")])
            + &line(
                2,
                "SPELL_SUMMON,Player-0,nil,0x511,0,Pet-0-Felhunter,nil,0x1111,0,691,\"Summon Felhunter\",32",
            )
            + &cast_start(3, 1, 0, 2948, "Scorch")
            + &at_ms(
                4000,
                "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-1,nil,0x548,0,119910,\"Spell Lock\",1",
            )
            + &at_ms(
                4005,
                "SPELL_CAST_SUCCESS,Pet-0-Felhunter,nil,0x1111,0,Player-1,nil,0x548,0,19647,\"Spell Lock\",32",
            )
            + &at_ms(
                4007,
                "SPELL_INTERRUPT,Pet-0-Felhunter,nil,0x1111,0,Player-1,nil,0x548,0,19647,\"Spell Lock\",32,2948,\"Scorch\",4",
            );
        let r2 = run_round(&player_first);
        assert_eq!(r2.kicks.len(), 1);
        assert!(r2.kicks[0].landed);
        assert_eq!(r2.kicks[0].reason, "Interrupted Scorch.");
        assert!(r2.cooldowns.iter().any(|c| c.id == 19647 && c.uses == 1));
    }
}
