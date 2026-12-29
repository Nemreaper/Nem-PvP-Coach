//! Single-pass combat ledger: control intervals, 20 s diminishing-returns tracking,
//! immunity/reflection windows, and latest valid unit health samples.
use super::*;
use parse::{EventKind, Segment, UnitId};
use std::collections::HashMap;
use std::sync::LazyLock;

pub(crate) const DR_RESET_MS: u32 = 20_000;
pub(crate) const SCHOOL_PHYSICAL: u32 = 0x01;
pub(crate) const SCHOOL_MAGIC: u32 = 0x7E;
pub(crate) const SCHOOL_ALL: u32 = 0x7F;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum DrCategory {
    Stun,
    Incapacitate,
    Disorient,
    Root,
    Silence,
    Disarm,
}

impl DrCategory {
    pub(crate) const fn singular(self) -> &'static str {
        match self {
            Self::Stun => "stun",
            Self::Incapacitate => "incapacitate",
            Self::Disorient => "disorient",
            Self::Root => "root",
            Self::Silence => "silence",
            Self::Disarm => "disarm",
        }
    }

    pub(crate) const fn plural(self) -> &'static str {
        match self {
            Self::Stun => "stuns",
            Self::Incapacitate => "incapacitates",
            Self::Disorient => "disorients",
            Self::Root => "roots",
            Self::Silence => "silences",
            Self::Disarm => "disarms",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum DispelType {
    #[default]
    None,
    Magic,
    Curse,
    Poison,
}

#[derive(Clone, Copy, Debug, Deserialize)]
pub(crate) struct DrMeta {
    pub dr: DrCategory,
    pub max_ms: u32,
    pub aoe: bool,
    pub breakable: bool,
    pub seen_1217: bool,
    #[serde(default)]
    pub dispel: DispelType,
}

pub(crate) fn dr_meta(spell_id: u32) -> Option<DrMeta> {
    DATA.dr_meta.get(&spell_id).copied()
}

/// Active player dispel spell metadata (whitelisted to exclude passive/non-dispel effects).
#[derive(Clone, Copy, Debug)]
pub(crate) struct DispelSpellDef {
    pub id: u32,
    pub removes_magic: bool,
    pub removes_curse: bool,
    pub removes_poison: bool,
    /// True for primary 8–12 s cleanse buttons that we evaluate for missed/slow dispels.
    pub proactive: bool,
}

impl DispelSpellDef {
    pub(crate) const fn removes(self, ty: DispelType) -> bool {
        match ty {
            DispelType::None => false,
            DispelType::Magic => self.removes_magic,
            DispelType::Curse => self.removes_curse,
            DispelType::Poison => self.removes_poison,
        }
    }
}

const DISPEL_SPELLS: &[DispelSpellDef] = &[
    // Healer primary dispels
    DispelSpellDef {
        id: 4987,
        removes_magic: true,
        removes_curse: false,
        removes_poison: true,
        proactive: true,
    }, // Cleanse (Holy Pal)
    DispelSpellDef {
        id: 527,
        removes_magic: true,
        removes_curse: false,
        removes_poison: false,
        proactive: true,
    }, // Purify (Disc/Holy Priest)
    DispelSpellDef {
        id: 88423,
        removes_magic: true,
        removes_curse: true,
        removes_poison: true,
        proactive: true,
    }, // Nature's Cure (Resto Druid)
    DispelSpellDef {
        id: 77130,
        removes_magic: true,
        removes_curse: true,
        removes_poison: false,
        proactive: true,
    }, // Purify Spirit (Resto Sham)
    DispelSpellDef {
        id: 115450,
        removes_magic: true,
        removes_curse: false,
        removes_poison: true,
        proactive: true,
    }, // Detox (MW Monk)
    DispelSpellDef {
        id: 360823,
        removes_magic: true,
        removes_curse: false,
        removes_poison: true,
        proactive: true,
    }, // Naturalize (Pres Evoker)
    // Non-healer utility dispels (proactive for curse/poison)
    DispelSpellDef {
        id: 475,
        removes_magic: false,
        removes_curse: true,
        removes_poison: false,
        proactive: true,
    }, // Remove Curse (Mage)
    DispelSpellDef {
        id: 2782,
        removes_magic: false,
        removes_curse: true,
        removes_poison: true,
        proactive: true,
    }, // Remove Corruption (Druid)
    DispelSpellDef {
        id: 51886,
        removes_magic: false,
        removes_curse: true,
        removes_poison: false,
        proactive: true,
    }, // Cleanse Spirit (Sham)
    DispelSpellDef {
        id: 213644,
        removes_magic: false,
        removes_curse: false,
        removes_poison: true,
        proactive: true,
    }, // Cleanse Toxins (Prot/Ret Pal)
    DispelSpellDef {
        id: 218164,
        removes_magic: false,
        removes_curse: false,
        removes_poison: true,
        proactive: true,
    }, // Detox (BrM/WW Monk)
    DispelSpellDef {
        id: 365585,
        removes_magic: false,
        removes_curse: false,
        removes_poison: true,
        proactive: true,
    }, // Expunge (Dev/Aug Evoker)
    // Long-cooldown / situational active dispels (recognized when cast, not nagged as 8 s missed cleanse)
    DispelSpellDef {
        id: 32375,
        removes_magic: true,
        removes_curse: false,
        removes_poison: false,
        proactive: false,
    }, // Mass Dispel
    DispelSpellDef {
        id: 205604,
        removes_magic: true,
        removes_curse: false,
        removes_poison: false,
        proactive: false,
    }, // Reverse Magic
    DispelSpellDef {
        id: 374251,
        removes_magic: false,
        removes_curse: true,
        removes_poison: true,
        proactive: false,
    }, // Cauterizing Flame
    DispelSpellDef {
        id: 115310,
        removes_magic: true,
        removes_curse: false,
        removes_poison: true,
        proactive: false,
    }, // Revival
    DispelSpellDef {
        id: 388615,
        removes_magic: true,
        removes_curse: false,
        removes_poison: true,
        proactive: false,
    }, // Restoral
];

static DISPEL_BY_ID: LazyLock<Vec<(u32, DispelSpellDef)>> = LazyLock::new(|| {
    let mut map: BTreeMap<u32, DispelSpellDef> = BTreeMap::new();
    for &d in DISPEL_SPELLS {
        map.entry(d.id).or_insert(d);
    }
    map.into_iter().collect()
});

pub(crate) fn find_dispel_spell(id: u32) -> Option<DispelSpellDef> {
    let table = &*DISPEL_BY_ID;
    table
        .binary_search_by_key(&id, |&(k, _)| k)
        .ok()
        .map(|idx| table[idx].1)
}

/// Debuffs that punish magic dispels (Unstable Affliction 12.1.7 `1259790` + legacy variants + Vampiric Touch).
#[inline]
fn is_dispel_punish(id: u32) -> bool {
    matches!(id, 1259790 | 316099 | 342938 | 233490 | 30108 | 34914)
}

/// Non-CC verified 12.1.7 hostile Curses plus all 9 Hex variants tracked in `Ledger.curse_intervals`.
pub(crate) fn curse_debuff_meta(spell_id: u32) -> Option<(&'static str, bool)> {
    match spell_id {
        1714 => Some(("Curse of Tongues", false)),
        702 => Some(("Curse of Weakness", false)),
        334275 => Some(("Curse of Exhaustion", false)),
        51514 | 210873 | 211004 | 211010 | 211015 | 269352 | 277778 | 277784 | 309328 => {
            Some(("Hex", true))
        }
        _ => None,
    }
}

fn is_major_dr_aura(id: u32) -> Option<&'static str> {
    match id {
        47585 => Some("Dispersion"),
        414658 => Some("Ice Cold"),
        61336 => Some("Survival Instincts"),
        86659 | 393108 => Some("Guardian of Ancient Kings"),
        33206 => Some("Pain Suppression"),
        108271 => Some("Astral Shift"),
        871 => Some("Shield Wall"),
        _ => None,
    }
}

fn is_avoidance_aura(id: u32) -> Option<&'static str> {
    match id {
        5277 => Some("Evasion"),
        118038 => Some("Die by the Sword"),
        _ => None,
    }
}

static SAVE_BY_AURA: LazyLock<Vec<(u32, &'static classes::DeathSave)>> = LazyLock::new(|| {
    let mut map: BTreeMap<u32, &'static classes::DeathSave> = BTreeMap::new();
    let mut consider = |aura_id: u32, save: &'static classes::DeathSave| {
        map.entry(aura_id)
            .and_modify(|prev| {
                if (save.rule, std::cmp::Reverse(save.cd_ms))
                    < (prev.rule, std::cmp::Reverse(prev.cd_ms))
                {
                    *prev = save;
                }
            })
            .or_insert(save);
    };
    for save in classes::all_death_saves() {
        consider(save.id, save);
        for &id in save.shared_cast_ids {
            consider(id, save);
        }
        for &id in save.aura_ids {
            consider(id, save);
        }
    }
    map.into_iter().collect()
});

fn find_save_by_aura(aura_id: u32) -> Option<&'static classes::DeathSave> {
    let table = &*SAVE_BY_AURA;
    table
        .binary_search_by_key(&aura_id, |&(id, _)| id)
        .ok()
        .map(|idx| table[idx].1)
}

#[derive(Clone, Copy, Debug)]
struct ProtectionDef {
    spell_id: u32,
    name: &'static str,
    /// Damage school mask blocked by this immunity (`0` if not a damage immunity).
    damage_school_mask: u32,
    /// Control school mask blocked by this aura (`0` if it does not block control).
    blocks_control_mask: u32,
    /// True for silence/interrupt-specific immunities (e.g. Sanctified Ground 289655).
    blocks_silence: bool,
    /// True for Spell Reflection / Nether Ward reflection auras.
    reflect: bool,
}

const PROTECTIONS: &[ProtectionDef] = &[
    ProtectionDef {
        spell_id: 642,
        name: "Divine Shield",
        damage_school_mask: SCHOOL_ALL,
        blocks_control_mask: SCHOOL_ALL,
        blocks_silence: false,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 45438,
        name: "Ice Block",
        damage_school_mask: SCHOOL_ALL,
        blocks_control_mask: SCHOOL_ALL,
        blocks_silence: false,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 186265,
        name: "Aspect of the Turtle",
        damage_school_mask: SCHOOL_ALL,
        blocks_control_mask: SCHOOL_ALL,
        blocks_silence: false,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 31224,
        name: "Cloak of Shadows",
        damage_school_mask: SCHOOL_MAGIC,
        blocks_control_mask: SCHOOL_MAGIC,
        blocks_silence: false,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 196555,
        name: "Netherwalk",
        damage_school_mask: SCHOOL_ALL,
        blocks_control_mask: SCHOOL_ALL,
        blocks_silence: false,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 378441,
        name: "Time Stop",
        damage_school_mask: SCHOOL_ALL,
        blocks_control_mask: SCHOOL_ALL,
        blocks_silence: false,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 1022,
        name: "Blessing of Protection",
        damage_school_mask: SCHOOL_PHYSICAL,
        blocks_control_mask: SCHOOL_PHYSICAL,
        blocks_silence: false,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 204018,
        name: "Blessing of Spellwarding",
        damage_school_mask: SCHOOL_MAGIC,
        blocks_control_mask: SCHOOL_MAGIC,
        blocks_silence: false,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 377362,
        name: "Precognition",
        damage_school_mask: 0,
        blocks_control_mask: SCHOOL_ALL,
        blocks_silence: false,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 408558,
        name: "Phase Shift",
        damage_school_mask: SCHOOL_ALL,
        blocks_control_mask: SCHOOL_ALL,
        blocks_silence: false,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 33786,
        name: "Cyclone",
        damage_school_mask: SCHOOL_ALL,
        blocks_control_mask: SCHOOL_ALL,
        blocks_silence: false,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 228049,
        name: "Guardian of the Forgotten Queen",
        damage_school_mask: SCHOOL_ALL,
        blocks_control_mask: SCHOOL_ALL,
        blocks_silence: false,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 228050,
        name: "Guardian of the Forgotten Queen",
        damage_school_mask: SCHOOL_ALL,
        blocks_control_mask: SCHOOL_ALL,
        blocks_silence: false,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 203337,
        name: "Diamond Ice",
        damage_school_mask: SCHOOL_ALL,
        blocks_control_mask: SCHOOL_ALL,
        blocks_silence: false,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 23920,
        name: "Spell Reflection",
        damage_school_mask: 0,
        blocks_control_mask: SCHOOL_MAGIC,
        blocks_silence: false,
        reflect: true,
    },
    ProtectionDef {
        spell_id: 213915,
        name: "Mass Spell Reflection",
        damage_school_mask: 0,
        blocks_control_mask: SCHOOL_MAGIC,
        blocks_silence: false,
        reflect: true,
    },
    ProtectionDef {
        spell_id: 353084,
        name: "Spell Reflection",
        damage_school_mask: 0,
        blocks_control_mask: SCHOOL_MAGIC,
        blocks_silence: false,
        reflect: true,
    },
    ProtectionDef {
        spell_id: 212295,
        name: "Nether Ward",
        damage_school_mask: 0,
        blocks_control_mask: SCHOOL_MAGIC,
        blocks_silence: false,
        reflect: true,
    },
    // Control-only immunities (suppress DR-immune false positives, not damage immunities).
    ProtectionDef {
        spell_id: 227847,
        name: "Bladestorm",
        damage_school_mask: 0,
        blocks_control_mask: SCHOOL_ALL,
        blocks_silence: false,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 46924,
        name: "Bladestorm",
        damage_school_mask: 0,
        blocks_control_mask: SCHOOL_ALL,
        blocks_silence: false,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 48707,
        name: "Anti-Magic Shell",
        damage_school_mask: 0,
        blocks_control_mask: SCHOOL_MAGIC,
        blocks_silence: false,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 410358,
        name: "Anti-Magic Shell",
        damage_school_mask: 0,
        blocks_control_mask: SCHOOL_MAGIC,
        blocks_silence: false,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 213610,
        name: "Holy Ward",
        damage_school_mask: 0,
        blocks_control_mask: SCHOOL_ALL,
        blocks_silence: false,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 378464,
        name: "Nullifying Shroud",
        damage_school_mask: 0,
        blocks_control_mask: SCHOOL_ALL,
        blocks_silence: false,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 49039,
        name: "Lichborne",
        damage_school_mask: 0,
        blocks_control_mask: SCHOOL_MAGIC,
        blocks_silence: false,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 18499,
        name: "Berserker Rage",
        damage_school_mask: 0,
        blocks_control_mask: SCHOOL_ALL,
        blocks_silence: false,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 1044,
        name: "Blessing of Freedom",
        damage_school_mask: 0,
        blocks_control_mask: SCHOOL_ALL,
        blocks_silence: false,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 289655,
        name: "Sanctified Ground",
        damage_school_mask: 0,
        blocks_control_mask: 0,
        blocks_silence: true,
        reflect: false,
    },
    ProtectionDef {
        spell_id: 215769,
        name: "Spirit of Redemption",
        damage_school_mask: SCHOOL_ALL,
        blocks_control_mask: SCHOOL_ALL,
        blocks_silence: true,
        reflect: false,
    },
];

static PROTECTION_BY_ID: LazyLock<Vec<(u32, ProtectionDef)>> = LazyLock::new(|| {
    let mut map: BTreeMap<u32, ProtectionDef> = BTreeMap::new();
    for &p in PROTECTIONS {
        map.entry(p.spell_id).or_insert(p);
    }
    map.into_iter().collect()
});

fn find_protection(spell_id: u32) -> Option<ProtectionDef> {
    let table = &*PROTECTION_BY_ID;
    table
        .binary_search_by_key(&spell_id, |&(id, _)| id)
        .ok()
        .map(|idx| table[idx].1)
}

#[inline]
fn contains_ascii_icase(haystack: &str, needle_lower: &[u8]) -> bool {
    let h = haystack.as_bytes();
    if needle_lower.len() > h.len() {
        return false;
    }
    h.windows(needle_lower.len())
        .any(|w| w.eq_ignore_ascii_case(needle_lower))
}

pub(crate) fn school_matches(mask: u32, school: u32) -> bool {
    if mask == 0 {
        return false;
    }
    if mask == SCHOOL_ALL {
        return true;
    }
    if mask == SCHOOL_MAGIC {
        return school & SCHOOL_MAGIC != 0 && school & SCHOOL_PHYSICAL == 0;
    }
    if mask == SCHOOL_PHYSICAL {
        return school == SCHOOL_PHYSICAL;
    }
    mask & school != 0
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub(crate) struct ControlInterval {
    pub target: UnitId,
    pub caster: UnitId,
    pub raw_src: UnitId,
    pub spell_id: u32,
    pub spell_name: String,
    pub category: DrCategory,
    pub start_ms: u32,
    pub end_ms: u32,
    pub expected_end_ms: u32,
    pub dr_step_applied: u8,
    pub capped: bool,
    pub broken_at: Option<u32>,
    pub breaker_src: Option<UnitId>,
    pub breaker_spell_id: Option<u32>,
    pub breaker_spell_name: Option<String>,
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub(crate) struct ProtectionWindow {
    pub target: UnitId,
    pub spell_id: u32,
    pub name: String,
    pub start_ms: u32,
    pub end_ms: u32,
    pub damage_school_mask: u32,
    pub blocks_control_mask: u32,
    pub blocks_silence: bool,
    pub reflect: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct BreakRecord {
    pub at_ms: u32,
    pub target: UnitId,
    pub cc_caster: UnitId,
    pub cc_spell_id: u32,
    pub cc_spell_name: String,
    pub cc_start_ms: u32,
    pub cc_expected_end_ms: u32,
    pub breaker_owner: UnitId,
    pub breaker_spell_id: u32,
    pub breaker_spell_name: String,
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub(crate) struct DispelRecord {
    pub at_ms: u32,
    pub caster: UnitId,
    pub target: UnitId,
    pub dispel_spell_id: u32,
    pub dispel_spell_name: String,
    pub removed_spell_id: u32,
    pub removed_spell_name: String,
}

#[derive(Clone, Debug)]
pub(crate) struct AvoidanceWindow {
    pub target: UnitId,
    pub spell_id: u32,
    pub name: String,
    pub start_ms: u32,
    pub end_ms: u32,
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub(crate) struct MajorDrWindow {
    pub target: UnitId,
    pub spell_id: u32,
    pub name: String,
    pub start_ms: u32,
    pub end_ms: u32,
}

#[derive(Clone, Debug)]
pub(crate) struct CurseInterval {
    pub target: UnitId,
    pub spell_id: u32,
    pub spell_name: String,
    pub is_hex: bool,
    pub start_ms: u32,
    pub end_ms: u32,
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub(crate) struct SaveAuraWindow {
    pub target: UnitId,
    pub caster: UnitId,
    pub save_id: u32,
    pub aura_id: u32,
    pub name: String,
    pub cd_ms: u32,
    pub rule: DeathRule,
    pub kind: classes::DamageKind,
    pub start_ms: u32,
    pub end_ms: u32,
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub(crate) struct OffenseWindow {
    pub team: u32,
    pub caster: UnitId,
    pub spell_id: u32,
    pub cd_ms: u32,
    pub start_ms: u32,
    pub end_ms: u32,
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub(crate) struct OverlapRecord {
    pub at_ms: u32,
    pub target: UnitId,
    pub new_caster: UnitId,
    pub new_spell_id: u32,
    pub new_spell_name: String,
    pub new_aoe: bool,
    pub existing_caster: UnitId,
    pub existing_spell_id: u32,
    pub existing_spell_name: String,
    pub existing_start_ms: u32,
    pub existing_remaining_ms: u32,
    pub existing_dr_step: u8,
    pub category: DrCategory,
}

#[derive(Clone, Copy, Debug, Default)]
struct DrTracker {
    step: u8,
    last_end_ms: u32,
    active_count: u32,
    contradicted: bool,
}

#[derive(Clone, Debug)]
struct OpenControl {
    target: UnitId,
    caster: UnitId,
    raw_src: UnitId,
    spell_id: u32,
    spell_name: String,
    category: DrCategory,
    start_ms: u32,
    expected_end_ms: u32,
    max_end_ms: u32,
    dr_step_applied: u8,
    broken_at: Option<u32>,
    breaker_src: Option<UnitId>,
    breaker_spell_id: Option<u32>,
    breaker_spell_name: Option<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct GroundingTotem {
    pub totem_uid: UnitId,
    pub owner_uid: UnitId,
    pub team: u32,
    pub summon_ms: u32,
    pub end_ms: u32,
}

#[derive(Default, Debug)]
pub(crate) struct Ledger {
    pub control_intervals: Vec<ControlInterval>,
    pub protections: Vec<ProtectionWindow>,
    pub health: HashMap<UnitId, (u32, u32, u32)>,
    pub health_samples: HashMap<UnitId, Vec<(u32, u32, u32)>>,
    pub positions: HashMap<UnitId, Vec<(u32, f32, f32)>>,
    /// Event index -> `(dr_step_at_time, contradicted)` for `SPELL_MISSED` (`IMMUNE`) on control spells.
    pub dr_at_immune: BTreeMap<usize, (u8, bool)>,
    pub breaks: Vec<BreakRecord>,
    pub dispels: Vec<DispelRecord>,
    pub curse_intervals: Vec<CurseInterval>,
    pub punish_debuffs: Vec<(UnitId, u32, u32, u32)>,
    pub avoidance: Vec<AvoidanceWindow>,
    pub major_dr_windows: Vec<MajorDrWindow>,
    pub save_auras: Vec<SaveAuraWindow>,
    pub offense_windows: Vec<OffenseWindow>,
    pub overlaps: Vec<OverlapRecord>,
    pub player_deaths: HashMap<UnitId, u32>,
    pub grounding_windows: Vec<(u32, u32, u32)>,
    /// Exact parser-retained Grounding Totem (`SPELL_SUMMON 204336`, NPC `5925`) lifetimes (B3).
    pub grounding_totems: Vec<GroundingTotem>,
    /// Player `SPELL_CAST_START` `(src, spell_id, at_ms)` for cast-start timing checks.
    pub cast_starts: Vec<(UnitId, u32, u32)>,
    pub los_failures: Vec<u32>,
    /// All owner `SPELL_CAST_FAILED` `(at_ms, spell_id)` events (locale-independent).
    pub failed_casts: Vec<(u32, u32)>,
    /// Player drop-target / phase-avoid casts `(caster, at_ms, spell_id)` for `ctl.empty` suppression.
    pub avoid_casts: Vec<(UnitId, u32, u32)>,
    dr_final: BTreeMap<(UnitId, DrCategory), DrTracker>,
}

#[inline]
pub(crate) fn resolve_owner(s: &Segment, unit: UnitId) -> UnitId {
    s.owners.get(&unit).copied().unwrap_or(unit)
}

fn expire_open(
    open: &mut Vec<OpenControl>,
    closed: &mut Vec<ControlInterval>,
    dr: &mut BTreeMap<(UnitId, DrCategory), DrTracker>,
    at: u32,
) {
    let mut i = 0;
    while i < open.len() {
        if open[i].max_end_ms <= at {
            let item = open.remove(i);
            let end_ms = item.max_end_ms;
            if let Some(st) = dr.get_mut(&(item.target, item.category)) {
                st.active_count = st.active_count.saturating_sub(1);
                st.last_end_ms = st.last_end_ms.max(end_ms);
            }
            closed.push(ControlInterval {
                target: item.target,
                caster: item.caster,
                raw_src: item.raw_src,
                spell_id: item.spell_id,
                spell_name: item.spell_name,
                category: item.category,
                start_ms: item.start_ms,
                end_ms,
                expected_end_ms: item.expected_end_ms,
                dr_step_applied: item.dr_step_applied,
                capped: true,
                broken_at: item.broken_at,
                breaker_src: item.breaker_src,
                breaker_spell_id: item.breaker_spell_id,
                breaker_spell_name: item.breaker_spell_name,
            });
        } else {
            i += 1;
        }
    }
}

fn refresh_reset(st: &mut DrTracker, at: u32) {
    if st.active_count == 0 && st.step > 0 && at.saturating_sub(st.last_end_ms) > DR_RESET_MS {
        st.step = 0;
        st.contradicted = false;
    }
}

pub(crate) fn build(s: &Segment) -> Ledger {
    let mut ledger = Ledger::default();
    let mut open_controls: Vec<OpenControl> = Vec::new();
    let mut dr: BTreeMap<(UnitId, DrCategory), DrTracker> = BTreeMap::new();
    let mut open_protections: BTreeMap<(UnitId, u32), (u32, ProtectionDef, String)> =
        BTreeMap::new();
    let mut open_punish: BTreeMap<(UnitId, u32), u32> = BTreeMap::new();
    let mut open_avoidance: BTreeMap<(UnitId, u32), (u32, String)> = BTreeMap::new();
    let mut open_major_dr: BTreeMap<(UnitId, u32), (u32, String)> = BTreeMap::new();
    let mut open_curses: BTreeMap<(UnitId, u32), (u32, String, bool)> = BTreeMap::new();
    let mut open_saves: BTreeMap<(UnitId, u32), (u32, UnitId, u32, &'static classes::DeathSave)> =
        BTreeMap::new();
    let mut open_offense: BTreeMap<(UnitId, u32), (u32, u32, u32)> = BTreeMap::new();

    for (ev_idx, e) in s.events.iter().enumerate() {
        if !open_controls.is_empty() {
            expire_open(
                &mut open_controls,
                &mut ledger.control_intervals,
                &mut dr,
                e.at,
            );
        }

        if e.adv_unit != parse::NO_UNIT && s.players.contains_key(&e.adv_unit) {
            if let Some((cur, max)) = e.health {
                ledger.health.insert(e.adv_unit, (e.at, cur, max));
                ledger
                    .health_samples
                    .entry(e.adv_unit)
                    .or_default()
                    .push((e.at, cur, max));
            }
            if let Some((x, y)) = e.position
                && x.is_finite()
                && y.is_finite()
            {
                ledger
                    .positions
                    .entry(e.adv_unit)
                    .or_default()
                    .push((e.at, x, y));
            }
        }

        if e.kind == EventKind::None {
            continue;
        }

        let kind = e.kind;

        // All owner `SPELL_CAST_FAILED` `(at_ms, spell_id)` events (locale-independent)
        // plus English LoS failure timestamps for dispel/Sanctuary suppression.
        if kind == EventKind::SpellCastFailed && resolve_owner(s, e.src) == s.me {
            if contains_ascii_icase(&e.extra, b"line of sight") {
                ledger.los_failures.push(e.at);
            }
            ledger.failed_casts.push((e.at, e.id));
        }

        // Player `SPELL_CAST_START` timing for cast-start aura checks (`brst.mitigated`, `brst.sealed`, `brst.bounce`).
        if kind == EventKind::SpellCastStart && s.players.contains_key(&e.src) {
            ledger.cast_starts.push((e.src, e.id, e.at));
        }

        // Drop-target / phase-avoid casts (Vanish 1856, Shadowmeld 58984, Feign Death 5384,
        // Fade 586, Blink 1953, Shimmer 212653, Invisibility / Greater Invisibility 110959/110960/66).
        if kind == EventKind::SpellCastSuccess
            && matches!(
                e.id,
                1856 | 58984 | 5384 | 586 | 1953 | 212653 | 110959 | 110960 | 66
            )
            && s.players.contains_key(&e.src)
        {
            ledger.avoid_casts.push((e.src, e.at, e.id));
        }

        // Grounding Totem window (4.5 s suppression covering totem + Blink/Shimmer timing).
        if (kind == EventKind::SpellCastSuccess && e.id == 204336)
            || (kind == EventKind::SpellAuraApplied && e.id == 8178)
        {
            let owner = resolve_owner(s, e.src);
            if let Some(p) = s.players.get(&owner) {
                ledger
                    .grounding_windows
                    .push((p.team, e.at, e.at.saturating_add(4_500)));
            }
        }

        // Exact parser-retained Grounding Totem (`SPELL_SUMMON 204336`, NPC `5925`) lifetime (B3).
        if kind == EventKind::SpellSummon
            && e.id == 204336
            && e.dst != parse::NO_UNIT
            && parse::is_grounding_totem_guid(s.guids.resolve(e.dst))
            && let Some(p) = s.players.get(&e.src)
        {
            ledger.grounding_totems.push(GroundingTotem {
                totem_uid: e.dst,
                owner_uid: e.src,
                team: p.team,
                summon_ms: e.at,
                end_ms: e.at.saturating_add(3_500),
            });
        }
        // Close Grounding Totem lifetime early on exact totem UNIT_DIED or owner 8178 aura removal.
        if kind == EventKind::UnitDied && e.dst != parse::NO_UNIT {
            for gt in &mut ledger.grounding_totems {
                if gt.totem_uid == e.dst && e.at >= gt.summon_ms {
                    gt.end_ms = gt.end_ms.min(e.at);
                }
            }
        }
        if kind == EventKind::SpellAuraRemoved && e.id == 8178 {
            let owner = resolve_owner(s, e.dst);
            for gt in &mut ledger.grounding_totems {
                if gt.owner_uid == owner && e.at >= gt.summon_ms && e.at <= gt.end_ms {
                    gt.end_ms = gt.end_ms.min(e.at);
                }
            }
        }

        let dst_is_player = s.players.contains_key(&e.dst);

        // Player death: record first death and clear open controls & DR state.
        if e.player_death && dst_is_player {
            ledger.player_deaths.entry(e.dst).or_insert(e.at);
            let mut i = 0;
            while i < open_controls.len() {
                if open_controls[i].target == e.dst {
                    let item = open_controls.remove(i);
                    let end_ms = e.at.min(item.max_end_ms);
                    ledger.control_intervals.push(ControlInterval {
                        target: item.target,
                        caster: item.caster,
                        raw_src: item.raw_src,
                        spell_id: item.spell_id,
                        spell_name: item.spell_name,
                        category: item.category,
                        start_ms: item.start_ms,
                        end_ms,
                        expected_end_ms: item.expected_end_ms,
                        dr_step_applied: item.dr_step_applied,
                        capped: false,
                        broken_at: item.broken_at,
                        breaker_src: item.breaker_src,
                        breaker_spell_id: item.breaker_spell_id,
                        breaker_spell_name: item.breaker_spell_name,
                    });
                } else {
                    i += 1;
                }
            }
            dr.retain(|&(t, _), _| t != e.dst);
            // Close any open hostile curses on the dead player.
            let dead_keys: Vec<(UnitId, u32)> = open_curses
                .keys()
                .copied()
                .filter(|&(t, _)| t == e.dst)
                .collect();
            for key in dead_keys {
                if let Some((start_ms, spell_name, is_hex)) = open_curses.remove(&key) {
                    ledger.curse_intervals.push(CurseInterval {
                        target: key.0,
                        spell_id: key.1,
                        spell_name,
                        is_hex,
                        start_ms,
                        end_ms: e.at,
                    });
                }
            }
        }

        // Active whitelisted dispel events on players.
        if kind == EventKind::SpellDispel && dst_is_player && find_dispel_spell(e.id).is_some() {
            ledger.dispels.push(DispelRecord {
                at_ms: e.at,
                caster: resolve_owner(s, e.src),
                target: e.dst,
                dispel_spell_id: e.id,
                dispel_spell_name: e.name.clone(),
                removed_spell_id: e.extra_id,
                removed_spell_name: e.extra.clone(),
            });
        }

        // Major offensive windows (auras + casts >= 30 s CD).
        let is_aura_applied_or_removed = matches!(
            kind,
            EventKind::SpellAuraApplied | EventKind::SpellAuraRemoved
        );
        if is_aura_applied_or_removed || kind == EventKind::SpellCastSuccess {
            let src_owner = resolve_owner(s, e.src);
            if (kind == EventKind::SpellCastSuccess || e.dst == src_owner)
                && let Some(caster_p) = s.players.get(&src_owner)
                && let Some(spell) = classes::find_spell_by_cast(e.id)
                && spell.category == classes::SpellCategory::Offense
                && spell.cd_ms >= 30_000
                && !spell.situational
            {
                if kind == EventKind::SpellAuraApplied {
                    let key = (src_owner, spell.id);
                    open_offense
                        .entry(key)
                        .or_insert((e.at, caster_p.team, spell.cd_ms));
                } else if kind == EventKind::SpellAuraRemoved {
                    let key = (src_owner, spell.id);
                    if let Some((start_ms, team, cd_ms)) = open_offense.remove(&key) {
                        ledger.offense_windows.push(OffenseWindow {
                            team,
                            caster: src_owner,
                            spell_id: spell.id,
                            cd_ms,
                            start_ms,
                            end_ms: e.at,
                        });
                    }
                } else {
                    ledger.offense_windows.push(OffenseWindow {
                        team: caster_p.team,
                        caster: src_owner,
                        spell_id: spell.id,
                        cd_ms: spell.cd_ms,
                        start_ms: e.at,
                        end_ms: e.at.saturating_add(10_000),
                    });
                }
            }
        }

        if !dst_is_player {
            continue;
        }

        // Immunity / reflection / avoidance / dispel-punish / major save windows on players.
        if is_aura_applied_or_removed {
            if let Some(pdef) = find_protection(e.id) {
                let key = (e.dst, e.id);
                if kind == EventKind::SpellAuraApplied {
                    open_protections.entry(key).or_insert_with(|| {
                        let name = if e.name.is_empty() {
                            pdef.name.to_string()
                        } else {
                            e.name.clone()
                        };
                        (e.at, pdef, name)
                    });
                } else if let Some((start_ms, def, name)) = open_protections.remove(&key) {
                    ledger.protections.push(ProtectionWindow {
                        target: e.dst,
                        spell_id: def.spell_id,
                        name,
                        start_ms,
                        end_ms: e.at,
                        damage_school_mask: def.damage_school_mask,
                        blocks_control_mask: def.blocks_control_mask,
                        blocks_silence: def.blocks_silence,
                        reflect: def.reflect,
                    });
                }
            }

            if let Some(av_name) = is_avoidance_aura(e.id) {
                let key = (e.dst, e.id);
                if kind == EventKind::SpellAuraApplied {
                    open_avoidance.entry(key).or_insert_with(|| {
                        let name = if e.name.is_empty() {
                            av_name.to_string()
                        } else {
                            e.name.clone()
                        };
                        (e.at, name)
                    });
                } else if let Some((start_ms, name)) = open_avoidance.remove(&key) {
                    ledger.avoidance.push(AvoidanceWindow {
                        target: e.dst,
                        spell_id: e.id,
                        name,
                        start_ms,
                        end_ms: e.at,
                    });
                }
            }

            if let Some(dr_name) = is_major_dr_aura(e.id) {
                let key = (e.dst, e.id);
                if kind == EventKind::SpellAuraApplied {
                    open_major_dr.entry(key).or_insert_with(|| {
                        let name = if e.name.is_empty() {
                            dr_name.to_string()
                        } else {
                            e.name.clone()
                        };
                        (e.at, name)
                    });
                } else if let Some((start_ms, name)) = open_major_dr.remove(&key) {
                    ledger.major_dr_windows.push(MajorDrWindow {
                        target: e.dst,
                        spell_id: e.id,
                        name,
                        start_ms,
                        end_ms: e.at,
                    });
                }
            }

            if let Some(save) = find_save_by_aura(e.id) {
                let key = (e.dst, save.id);
                if kind == EventKind::SpellAuraApplied {
                    open_saves
                        .entry(key)
                        .or_insert_with(|| (e.at, resolve_owner(s, e.src), e.id, save));
                } else if let Some((start_ms, caster, aura_id, sv)) = open_saves.remove(&key) {
                    ledger.save_auras.push(SaveAuraWindow {
                        target: e.dst,
                        caster,
                        save_id: sv.id,
                        aura_id,
                        name: sv.name.to_string(),
                        cd_ms: sv.cd_ms,
                        rule: sv.rule,
                        kind: sv.kind,
                        start_ms,
                        end_ms: e.at,
                    });
                }
            }
        }

        if (is_aura_applied_or_removed || kind == EventKind::SpellAuraRefresh)
            && is_dispel_punish(e.id)
        {
            let key = (e.dst, e.id);
            if kind != EventKind::SpellAuraRemoved {
                open_punish.entry(key).or_insert(e.at);
            } else if let Some(start_ms) = open_punish.remove(&key) {
                ledger.punish_debuffs.push((e.dst, e.id, start_ms, e.at));
            }
        }

        // Verified 12.1.7 hostile Curse Debuffs (1714, 702, 334275) + Hex variants (`dispel-001/005`).
        if (is_aura_applied_or_removed || kind == EventKind::SpellAuraRefresh)
            && let Some((default_name, is_hex)) = curse_debuff_meta(e.id)
        {
            let src_owner = resolve_owner(s, e.src);
            let hostile = s
                .players
                .get(&src_owner)
                .zip(s.players.get(&e.dst))
                .is_none_or(|(sp, dp)| sp.team != dp.team);
            let key = (e.dst, e.id);
            if kind == EventKind::SpellAuraRemoved {
                if let Some((start_ms, spell_name, hex)) = open_curses.remove(&key) {
                    ledger.curse_intervals.push(CurseInterval {
                        target: e.dst,
                        spell_id: e.id,
                        spell_name,
                        is_hex: hex,
                        start_ms,
                        end_ms: e.at,
                    });
                }
            } else if hostile {
                open_curses.entry(key).or_insert_with(|| {
                    let name = if e.name.is_empty() {
                        default_name.to_string()
                    } else {
                        e.name.clone()
                    };
                    (e.at, name, is_hex)
                });
            }
        }

        if !(is_aura_applied_or_removed
            || matches!(
                kind,
                EventKind::SpellAuraRefresh
                    | EventKind::SpellAuraBrokenSpell
                    | EventKind::SpellAuraBroken
            )
            || (kind == EventKind::SpellMissed && e.extra == "IMMUNE"))
        {
            continue;
        }
        let Some(meta) = dr_meta(e.id) else {
            continue;
        };

        match kind {
            EventKind::SpellMissed if e.extra == "IMMUNE" => {
                let st = dr.entry((e.dst, meta.dr)).or_default();
                refresh_reset(st, e.at);
                ledger
                    .dr_at_immune
                    .insert(ev_idx, (st.step, st.contradicted));
            }
            EventKind::SpellAuraApplied => {
                // R4b: check for same-DR overlap on an active unbroken non-root control
                // active >= 1,500 ms AND strictly > 1,500 ms expected remaining (`cc-004`).
                if meta.seen_1217 && meta.dr != DrCategory::Root {
                    let new_caster = resolve_owner(s, e.src);
                    if let Some(existing) = open_controls
                        .iter()
                        .filter(|c| {
                            c.target == e.dst
                                && c.category == meta.dr
                                && c.broken_at.is_none()
                                && c.expected_end_ms.saturating_sub(e.at) > 1_500
                                && e.at.saturating_sub(c.start_ms) >= 1_500
                        })
                        .max_by_key(|c| c.expected_end_ms.saturating_sub(e.at))
                    {
                        ledger.overlaps.push(OverlapRecord {
                            at_ms: e.at,
                            target: e.dst,
                            new_caster,
                            new_spell_id: e.id,
                            new_spell_name: e.name.clone(),
                            new_aoe: meta.aoe,
                            existing_caster: existing.caster,
                            existing_spell_id: existing.spell_id,
                            existing_spell_name: existing.spell_name.clone(),
                            existing_start_ms: existing.start_ms,
                            existing_remaining_ms: existing.expected_end_ms.saturating_sub(e.at),
                            existing_dr_step: existing.dr_step_applied,
                            category: meta.dr,
                        });
                    }
                }
                let st = dr.entry((e.dst, meta.dr)).or_default();
                refresh_reset(st, e.at);
                let step_before = st.step;
                if step_before >= 2 {
                    // Contradiction: a control aura landed while the ledger expected immunity.
                    st.contradicted = true;
                } else {
                    st.step = (step_before + 1).min(2);
                }
                st.active_count += 1;
                let expected_dur = match step_before {
                    0 => meta.max_ms,
                    1 => meta.max_ms / 2,
                    _ => meta.max_ms / 4,
                };
                open_controls.push(OpenControl {
                    target: e.dst,
                    caster: resolve_owner(s, e.src),
                    raw_src: e.src,
                    spell_id: e.id,
                    spell_name: e.name.clone(),
                    category: meta.dr,
                    start_ms: e.at,
                    expected_end_ms: e.at.saturating_add(expected_dur),
                    max_end_ms: e.at.saturating_add(meta.max_ms),
                    dr_step_applied: step_before,
                    broken_at: None,
                    breaker_src: None,
                    breaker_spell_id: None,
                    breaker_spell_name: None,
                });
            }
            EventKind::SpellAuraRefresh => {
                let st = dr.entry((e.dst, meta.dr)).or_default();
                refresh_reset(st, e.at);
                let step_before = st.step;
                if step_before >= 2 {
                    st.contradicted = true;
                } else {
                    st.step = (step_before + 1).min(2);
                }
                let expected_dur = match step_before {
                    0 => meta.max_ms,
                    1 => meta.max_ms / 2,
                    _ => meta.max_ms / 4,
                };
                if let Some(existing) = open_controls
                    .iter_mut()
                    .rev()
                    .find(|c| c.target == e.dst && c.spell_id == e.id)
                {
                    existing.expected_end_ms = e.at.saturating_add(expected_dur);
                    existing.max_end_ms = e.at.saturating_add(meta.max_ms);
                } else {
                    st.active_count += 1;
                    open_controls.push(OpenControl {
                        target: e.dst,
                        caster: resolve_owner(s, e.src),
                        raw_src: e.src,
                        spell_id: e.id,
                        spell_name: e.name.clone(),
                        category: meta.dr,
                        start_ms: e.at,
                        expected_end_ms: e.at.saturating_add(expected_dur),
                        max_end_ms: e.at.saturating_add(meta.max_ms),
                        dr_step_applied: step_before,
                        broken_at: None,
                        breaker_src: None,
                        breaker_spell_id: None,
                        breaker_spell_name: None,
                    });
                }
            }
            EventKind::SpellAuraBrokenSpell | EventKind::SpellAuraBroken => {
                // Close on SPELL_AURA_REMOVED only; record break metadata on the open interval.
                if let Some(item) = open_controls
                    .iter_mut()
                    .rev()
                    .find(|c| c.target == e.dst && c.spell_id == e.id)
                {
                    let breaker_owner = resolve_owner(s, e.src);
                    if item.broken_at.is_none() {
                        item.broken_at = Some(e.at);
                        item.breaker_src = Some(breaker_owner);
                        if e.kind == EventKind::SpellAuraBrokenSpell {
                            item.breaker_spell_id = Some(e.extra_id);
                            item.breaker_spell_name = Some(e.extra.clone());
                        }
                    }
                    if e.kind == EventKind::SpellAuraBrokenSpell {
                        ledger.breaks.push(BreakRecord {
                            at_ms: e.at,
                            target: e.dst,
                            cc_caster: item.caster,
                            cc_spell_id: item.spell_id,
                            cc_spell_name: item.spell_name.clone(),
                            cc_start_ms: item.start_ms,
                            cc_expected_end_ms: item.expected_end_ms,
                            breaker_owner,
                            breaker_spell_id: e.extra_id,
                            breaker_spell_name: e.extra.clone(),
                        });
                    }
                }
            }
            EventKind::SpellAuraRemoved => {
                let pos = open_controls
                    .iter()
                    .rposition(|c| c.target == e.dst && c.raw_src == e.src && c.spell_id == e.id)
                    .or_else(|| {
                        open_controls
                            .iter()
                            .rposition(|c| c.target == e.dst && c.spell_id == e.id)
                    });
                if let Some(idx) = pos {
                    let item = open_controls.remove(idx);
                    let capped = e.at > item.max_end_ms;
                    let end_ms = e.at.min(item.max_end_ms);
                    if let Some(st) = dr.get_mut(&(item.target, item.category)) {
                        st.active_count = st.active_count.saturating_sub(1);
                        st.last_end_ms = st.last_end_ms.max(end_ms);
                    }
                    ledger.control_intervals.push(ControlInterval {
                        target: item.target,
                        caster: item.caster,
                        raw_src: item.raw_src,
                        spell_id: item.spell_id,
                        spell_name: item.spell_name,
                        category: item.category,
                        start_ms: item.start_ms,
                        end_ms,
                        expected_end_ms: item.expected_end_ms,
                        dr_step_applied: item.dr_step_applied,
                        capped,
                        broken_at: item.broken_at,
                        breaker_src: item.breaker_src,
                        breaker_spell_id: item.breaker_spell_id,
                        breaker_spell_name: item.breaker_spell_name,
                    });
                }
            }
            _ => {}
        }
    }

    // Cap any control intervals still open at round end.
    for item in open_controls {
        let end_ms = item.max_end_ms.min(s.r.duration_ms);
        if let Some(st) = dr.get_mut(&(item.target, item.category)) {
            st.active_count = st.active_count.saturating_sub(1);
            st.last_end_ms = st.last_end_ms.max(end_ms);
        }
        ledger.control_intervals.push(ControlInterval {
            target: item.target,
            caster: item.caster,
            raw_src: item.raw_src,
            spell_id: item.spell_id,
            spell_name: item.spell_name,
            category: item.category,
            start_ms: item.start_ms,
            end_ms,
            expected_end_ms: item.expected_end_ms,
            dr_step_applied: item.dr_step_applied,
            capped: true,
            broken_at: item.broken_at,
            breaker_src: item.breaker_src,
            breaker_spell_id: item.breaker_spell_id,
            breaker_spell_name: item.breaker_spell_name,
        });
    }

    // Close any protection, punish, avoidance, save, and offense windows still open at round end.
    for ((target, _), (start_ms, def, name)) in open_protections {
        ledger.protections.push(ProtectionWindow {
            target,
            spell_id: def.spell_id,
            name,
            start_ms,
            end_ms: s.r.duration_ms,
            damage_school_mask: def.damage_school_mask,
            blocks_control_mask: def.blocks_control_mask,
            blocks_silence: def.blocks_silence,
            reflect: def.reflect,
        });
    }
    for ((target, spell_id), start_ms) in open_punish {
        ledger
            .punish_debuffs
            .push((target, spell_id, start_ms, s.r.duration_ms));
    }
    for ((target, spell_id), (start_ms, name)) in open_avoidance {
        ledger.avoidance.push(AvoidanceWindow {
            target,
            spell_id,
            name,
            start_ms,
            end_ms: s.r.duration_ms,
        });
    }
    for ((target, spell_id), (start_ms, name)) in open_major_dr {
        ledger.major_dr_windows.push(MajorDrWindow {
            target,
            spell_id,
            name,
            start_ms,
            end_ms: s.r.duration_ms,
        });
    }
    for ((target, _), (start_ms, caster, aura_id, sv)) in open_saves {
        ledger.save_auras.push(SaveAuraWindow {
            target,
            caster,
            save_id: sv.id,
            aura_id,
            name: sv.name.to_string(),
            cd_ms: sv.cd_ms,
            rule: sv.rule,
            kind: sv.kind,
            start_ms,
            end_ms: s.r.duration_ms,
        });
    }
    for ((caster, spell_id), (start_ms, team, cd_ms)) in open_offense {
        ledger.offense_windows.push(OffenseWindow {
            team,
            caster,
            spell_id,
            cd_ms,
            start_ms,
            end_ms: s.r.duration_ms,
        });
    }

    for ((target, spell_id), (start_ms, spell_name, is_hex)) in open_curses {
        ledger.curse_intervals.push(CurseInterval {
            target,
            spell_id,
            spell_name,
            is_hex,
            start_ms,
            end_ms: s.r.duration_ms,
        });
    }

    ledger.control_intervals.sort_by_key(|c| c.start_ms);
    ledger.curse_intervals.sort_by_key(|c| c.start_ms);
    ledger.protections.sort_by_key(|p| p.start_ms);
    ledger.save_auras.sort_by_key(|w| w.start_ms);
    ledger.avoidance.sort_by_key(|w| w.start_ms);
    ledger.major_dr_windows.sort_by_key(|w| w.start_ms);
    ledger.offense_windows.sort_by_key(|w| w.start_ms);
    ledger.dr_final = dr;
    ledger
}

impl Ledger {
    /// Return the timestamp when `src` started casting `spell_id` within `[at_ms - 5_000, at_ms]`,
    /// falling back to `at_ms` for instant spells.
    pub(crate) fn cast_start_for(&self, src: UnitId, spell_id: u32, at_ms: u32) -> u32 {
        self.cast_starts
            .iter()
            .rev()
            .find(|&&(s, id, t)| s == src && id == spell_id && t <= at_ms && at_ms - t <= 5_000)
            .map_or(at_ms, |&(_, _, t)| t)
    }

    /// Return the earliest-started Major DR aura (>= 40% reduction) active on `target` at `at_ms`.
    pub(crate) fn active_major_dr(&self, target: UnitId, at_ms: u32) -> Option<&MajorDrWindow> {
        self.major_dr_windows
            .iter()
            .filter(|w| w.target == target && w.start_ms <= at_ms && at_ms <= w.end_ms)
            .min_by_key(|w| w.start_ms)
    }

    /// Return the active avoidance aura matching `spell_id` on `target` at `at_ms`.
    pub(crate) fn active_avoidance_by_id(
        &self,
        target: UnitId,
        at_ms: u32,
        spell_id: u32,
    ) -> Option<&AvoidanceWindow> {
        self.avoidance
            .iter()
            .filter(|w| {
                w.target == target
                    && w.spell_id == spell_id
                    && w.start_ms <= at_ms
                    && at_ms <= w.end_ms
            })
            .min_by_key(|w| w.start_ms)
    }

    /// Return the active non-reflect protection aura blocking control (or silence) at `at_ms`.
    pub(crate) fn active_control_immunity(
        &self,
        target: UnitId,
        at_ms: u32,
        school: u32,
        is_silence: bool,
    ) -> Option<&ProtectionWindow> {
        self.protections
            .iter()
            .filter(|p| {
                p.target == target
                    && !p.reflect
                    && p.start_ms <= at_ms
                    && at_ms <= p.end_ms
                    && ((p.blocks_control_mask != 0
                        && (school == 0 || (p.blocks_control_mask & school) != 0))
                        || (is_silence && p.blocks_silence))
            })
            .min_by_key(|p| p.start_ms)
    }

    /// True if `target` had any active aura at `at_ms` that blocks control of `school`.
    pub(crate) fn has_control_immunity(&self, target: UnitId, at_ms: u32, school: u32) -> bool {
        self.protections.iter().any(|p| {
            p.target == target
                && p.start_ms <= at_ms
                && at_ms <= p.end_ms
                && school_matches(p.blocks_control_mask, school)
        })
    }

    /// True if `target` had an active silence/interrupt immunity (e.g. Sanctified Ground) at `at_ms`.
    pub(crate) fn has_silence_immunity(&self, target: UnitId, at_ms: u32) -> bool {
        self.protections.iter().any(|p| {
            p.target == target
                && p.start_ms <= at_ms
                && at_ms <= p.end_ms
                && (p.blocks_silence || p.blocks_control_mask == SCHOOL_ALL)
        })
    }

    /// Return the longest-active damage immunity on `target` at `at_ms` whose school blocks `school`.
    pub(crate) fn active_damage_immunity(
        &self,
        target: UnitId,
        at_ms: u32,
        school: u32,
    ) -> Option<&ProtectionWindow> {
        self.protections
            .iter()
            .filter(|p| {
                p.target == target
                    && p.start_ms <= at_ms
                    && at_ms <= p.end_ms
                    && school_matches(p.damage_school_mask, school)
            })
            .min_by_key(|p| p.start_ms)
    }

    /// Return an active or just-consumed (<= 100 ms) reflection aura on `target` at `at_ms`.
    pub(crate) fn active_or_recent_reflect(
        &self,
        target: UnitId,
        at_ms: u32,
    ) -> Option<&ProtectionWindow> {
        self.protections
            .iter()
            .filter(|p| {
                p.reflect
                    && p.target == target
                    && p.start_ms <= at_ms
                    && (at_ms <= p.end_ms || at_ms.saturating_sub(p.end_ms) <= 100)
            })
            .min_by_key(|p| p.start_ms)
    }

    /// Latest valid health sample `(sample_ms, cur, max)` for `unit` at or before `at_ms`,
    /// returning `None` if no sample exists within `max_age_ms`.
    pub(crate) fn health_at(
        &self,
        unit: UnitId,
        at_ms: u32,
        max_age_ms: u32,
    ) -> Option<(u32, u32, u32)> {
        let samples = self.health_samples.get(&unit)?;
        let idx = samples.partition_point(|&(t, _, _)| t <= at_ms);
        let &(t, cur, max) = samples.get(idx.checked_sub(1)?)?;
        (at_ms.saturating_sub(t) <= max_age_ms).then_some((t, cur, max))
    }

    /// Minimum health percentage `[0..=100]` observed for `unit` during `[start_ms, end_ms]`.
    pub(crate) fn min_health_pct_in(
        &self,
        unit: UnitId,
        start_ms: u32,
        end_ms: u32,
    ) -> Option<u32> {
        let samples = self.health_samples.get(&unit)?;
        let lo = samples.partition_point(|&(t, _, _)| t < start_ms);
        let hi = samples.partition_point(|&(t, _, _)| t <= end_ms);
        samples[lo..hi]
            .iter()
            .filter(|&&(_, _, max)| max > 0)
            .map(|&(_, cur, max)| ((u64::from(cur) * 100) / u64::from(max)) as u32)
            .min()
    }

    /// Horizontal yard distance between `a` and `b` using positions at or before `at_ms`
    /// within `max_age_ms`.
    pub(crate) fn distance_at(
        &self,
        a: UnitId,
        b: UnitId,
        at_ms: u32,
        max_age_ms: u32,
    ) -> Option<f32> {
        let pos = |unit: UnitId| {
            let pts = self.positions.get(&unit)?;
            let idx = pts.partition_point(|&(t, _, _)| t <= at_ms);
            let &(t, x, y) = pts.get(idx.checked_sub(1)?)?;
            (at_ms.saturating_sub(t) <= max_age_ms).then_some((x, y))
        };
        let (ax, ay) = pos(a)?;
        let (bx, by) = pos(b)?;
        Some((ax - bx).hypot(ay - by))
    }

    /// Find the start of a continuous non-fear, non-Sleep-Walk immobilizing CC chain on `unit`
    /// covering `at_ms` (merging consecutive CC intervals with gaps `<= 500 ms` and ending within
    /// `<= 500 ms` of `at_ms`). Excludes fears and Sleep Walk (`360806`), which walk/displace the unit.
    pub(crate) fn continuous_immobile_cc_start(&self, unit: UnitId, at_ms: u32) -> Option<u32> {
        let mut spans: Vec<(u32, u32)> = self
            .control_intervals
            .iter()
            .filter(|c| {
                c.target == unit
                    && c.start_ms <= at_ms
                    && !matches!(c.category, DrCategory::Silence | DrCategory::Disarm)
                    && !classes::is_fear(c.spell_id)
                    && c.spell_id != 360806
            })
            .map(|c| (c.start_ms, c.end_ms.min(at_ms)))
            .collect();
        if spans.is_empty() {
            return None;
        }
        spans.sort_unstable();
        let mut merged: Vec<(u32, u32)> = Vec::with_capacity(spans.len());
        for (s, e) in spans {
            if let Some(prev) = merged.last_mut()
                && s <= prev.1.saturating_add(500)
            {
                prev.1 = prev.1.max(e);
            } else {
                merged.push((s, e));
            }
        }
        merged
            .into_iter()
            .rev()
            .find(|&(_, end)| at_ms.saturating_sub(end) <= 500)
            .map(|(start, _)| start)
    }

    /// Horizontal yard distance between `a` and `b` at `at_ms`, falling back to the last
    /// pre-CC position (up to `3_000 ms` before the CC chain began) when an actor has been
    /// continuously immobile/CC'd across a `> 1.5 s` CC chain and therefore emitted no
    /// fresh advanced-log position updates.
    pub(crate) fn distance_at_with_cc_fallback(
        &self,
        a: UnitId,
        b: UnitId,
        at_ms: u32,
        max_age_ms: u32,
    ) -> Option<f32> {
        const PRE_CC_POS_AGE_MS: u32 = 3_000;
        let pos = |unit: UnitId| {
            let pts = self.positions.get(&unit)?;
            let idx = pts.partition_point(|&(t, _, _)| t <= at_ms);
            let &(t, x, y) = pts.get(idx.checked_sub(1)?)?;
            if at_ms.saturating_sub(t) <= max_age_ms {
                return Some((x, y));
            }
            if let Some(cc_start) = self.continuous_immobile_cc_start(unit, at_ms)
                && t <= at_ms
                && cc_start.saturating_sub(t) <= PRE_CC_POS_AGE_MS
            {
                return Some((x, y));
            }
            None
        };
        let (ax, ay) = pos(a)?;
        let (bx, by) = pos(b)?;
        Some((ax - bx).hypot(ay - by))
    }

    pub(crate) fn alive_at(&self, unit: UnitId, at_ms: u32) -> bool {
        self.player_deaths.get(&unit).is_none_or(|&d| d > at_ms)
    }

    pub(crate) fn is_hard_controlled(&self, unit: UnitId, at_ms: u32) -> bool {
        self.control_intervals.iter().any(|c| {
            c.target == unit
                && !matches!(c.category, DrCategory::Root | DrCategory::Disarm)
                && c.start_ms <= at_ms
                && at_ms < c.end_ms
        })
    }

    /// True if `unit` has no hard control (stun, incapacitate, disorient, silence) overlapping `[start_ms, end_ms]`.
    pub(crate) fn is_free_for_range(&self, unit: UnitId, start_ms: u32, end_ms: u32) -> bool {
        self.alive_at(unit, end_ms)
            && !self.control_intervals.iter().any(|c| {
                c.target == unit
                    && !matches!(c.category, DrCategory::Root | DrCategory::Disarm)
                    && c.start_ms < end_ms
                    && c.end_ms > start_ms
            })
    }

    /// Compute `(total_actionable_ms, max_contiguous_actionable_ms)` for `unit` inside
    /// `[start_ms, end_ms]`, subtracting hard control, death, and caller-supplied `busy` ranges.
    pub(crate) fn actionable_ms_in(
        &self,
        unit: UnitId,
        start_ms: u32,
        end_ms: u32,
        busy: &[(u32, u32)],
    ) -> (u32, u32) {
        if end_ms <= start_ms {
            return (0, 0);
        }
        let end_clamped = self
            .player_deaths
            .get(&unit)
            .map_or(end_ms, |&d| end_ms.min(d));
        if end_clamped <= start_ms {
            return (0, 0);
        }
        let mut blocked: Vec<(u32, u32)> = Vec::new();
        for c in &self.control_intervals {
            if c.target == unit
                && !matches!(c.category, DrCategory::Root | DrCategory::Disarm)
                && c.start_ms < end_clamped
                && c.end_ms > start_ms
            {
                blocked.push((c.start_ms.max(start_ms), c.end_ms.min(end_clamped)));
            }
        }
        for &(bs, be) in busy {
            if bs < end_clamped && be > start_ms {
                blocked.push((bs.max(start_ms), be.min(end_clamped)));
            }
        }
        blocked.sort_unstable();
        let mut cur = start_ms;
        let mut total = 0u32;
        let mut max_gap = 0u32;
        for (bs, be) in blocked {
            if bs > cur {
                let gap = bs - cur;
                total += gap;
                max_gap = max_gap.max(gap);
            }
            cur = cur.max(be);
        }
        if end_clamped > cur {
            let gap = end_clamped - cur;
            total += gap;
            max_gap = max_gap.max(gap);
        }
        (total, max_gap)
    }

    pub(crate) fn has_dispel_punish(&self, target: UnitId, start_ms: u32, end_ms: u32) -> bool {
        self.punish_debuffs
            .iter()
            .any(|&(t, _, s, e)| t == target && s <= end_ms && e >= start_ms)
    }

    #[allow(dead_code)]
    pub(crate) fn active_avoidance(&self, target: UnitId, at_ms: u32) -> Option<&AvoidanceWindow> {
        self.avoidance
            .iter()
            .filter(|w| w.target == target && w.start_ms <= at_ms && at_ms <= w.end_ms)
            .min_by_key(|w| w.start_ms)
    }

    pub(crate) fn team_burst_active(&self, team: u32, at_ms: u32, min_cd_ms: u32) -> bool {
        self.offense_windows.iter().any(|w| {
            w.team == team && w.cd_ms >= min_cd_ms && w.start_ms <= at_ms && at_ms <= w.end_ms
        })
    }

    pub(crate) fn has_any_save_aura(&self, target: UnitId, start_ms: u32, end_ms: u32) -> bool {
        self.save_auras
            .iter()
            .any(|w| w.target == target && w.start_ms <= end_ms && w.end_ms >= start_ms)
    }

    pub(crate) fn has_grounding(&self, team: u32, at_ms: u32) -> bool {
        self.grounding_windows
            .iter()
            .any(|&(t, s, e)| t == team && s <= at_ms && at_ms <= e)
    }

    pub(crate) fn has_los_failure(&self, start_ms: u32, end_ms: u32) -> bool {
        self.los_failures
            .iter()
            .any(|&t| t >= start_ms && t <= end_ms)
    }

    pub(crate) fn has_failed_cast_matching(
        &self,
        mut pred: impl FnMut(u32) -> bool,
        start_ms: u32,
        end_ms: u32,
    ) -> bool {
        self.failed_casts
            .iter()
            .any(|&(t, id)| t >= start_ms && t <= end_ms && pred(id))
    }

    pub(crate) fn has_avoid_cast(&self, target: UnitId, start_ms: u32, end_ms: u32) -> bool {
        self.avoid_casts
            .iter()
            .any(|&(u, t, _)| u == target && t >= start_ms && t <= end_ms)
    }

    #[cfg(test)]
    pub(crate) fn dr_step_at(&self, target: UnitId, cat: DrCategory, at_ms: u32) -> u8 {
        let Some(&st) = self.dr_final.get(&(target, cat)) else {
            return 0;
        };
        if st.active_count == 0 && st.step > 0 && at_ms.saturating_sub(st.last_end_ms) > DR_RESET_MS
        {
            0
        } else {
            st.step
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::Event;

    fn make_segment(duration_ms: u32, events: Vec<Event>) -> (Segment, UnitId, UnitId) {
        let mut s = Segment::default();
        s.r.duration_ms = duration_ms;
        let p0 = s.guids.intern("Player-0");
        let p1 = s.guids.intern("Player-1");
        s.me = p0;
        s.players.insert(
            p0,
            parse::Player {
                team: 0,
                spec: 261,
                ..Default::default()
            },
        );
        s.players.insert(
            p1,
            parse::Player {
                team: 1,
                spec: 257,
                ..Default::default()
            },
        );
        s.events = events;
        (s, p0, p1)
    }

    fn ev(at: u32, kind: EventKind, src: UnitId, dst: UnitId, id: u32, name: &str) -> Event {
        Event {
            at,
            kind,
            src,
            dst,
            id,
            name: name.into(),
            school: 1,
            ..Default::default()
        }
    }

    #[test]
    fn dr_full_half_immune_and_20s_reset_boundary() {
        let (mut s, p0, p1) = make_segment(40_000, vec![]);
        let mut immune_ev = ev(11_000, EventKind::SpellMissed, p0, p1, 1833, "Cheap Shot");
        immune_ev.extra = "IMMUNE".into();
        s.events = vec![
            ev(
                1_000,
                EventKind::SpellAuraApplied,
                p0,
                p1,
                408,
                "Kidney Shot",
            ),
            ev(
                6_000,
                EventKind::SpellAuraRemoved,
                p0,
                p1,
                408,
                "Kidney Shot",
            ),
            ev(
                7_000,
                EventKind::SpellAuraApplied,
                p0,
                p1,
                1833,
                "Cheap Shot",
            ),
            ev(
                9_000,
                EventKind::SpellAuraRemoved,
                p0,
                p1,
                1833,
                "Cheap Shot",
            ),
            immune_ev,
        ];
        let l = build(&s);
        assert_eq!(l.control_intervals.len(), 2);
        assert_eq!(l.control_intervals[0].dr_step_applied, 0);
        assert_eq!(l.control_intervals[1].dr_step_applied, 1);
        assert_eq!(l.dr_at_immune.get(&4), Some(&(2, false)));
        // Last stun ended at 9,000 ms: still immune at +19,999 ms (28,999), resets at +20,001 ms (29,001).
        assert_eq!(l.dr_step_at(p1, DrCategory::Stun, 28_999), 2);
        assert_eq!(l.dr_step_at(p1, DrCategory::Stun, 29_000), 2);
        assert_eq!(l.dr_step_at(p1, DrCategory::Stun, 29_001), 0);
    }

    #[test]
    fn missing_removal_is_capped_and_root_break_does_not_close_interval() {
        let (mut s, p0, p1) = make_segment(20_000, vec![]);
        let mut root_break = ev(
            2_500,
            EventKind::SpellAuraBrokenSpell,
            p0,
            p1,
            122,
            "Frost Nova",
        );
        root_break.extra_id = 19434;
        root_break.extra = "Aimed Shot".into();
        s.events = vec![
            // Frost Nova (max 6000 ms) breaks at 2,500 ms but stays up until REMOVED at 4,000 ms.
            ev(
                2_000,
                EventKind::SpellAuraApplied,
                p0,
                p1,
                122,
                "Frost Nova",
            ),
            root_break,
            ev(
                4_000,
                EventKind::SpellAuraRemoved,
                p0,
                p1,
                122,
                "Frost Nova",
            ),
            // Kidney Shot (max 5000 ms) never gets a REMOVED line; must cap at 15,000 ms.
            ev(
                10_000,
                EventKind::SpellAuraApplied,
                p0,
                p1,
                408,
                "Kidney Shot",
            ),
        ];
        let l = build(&s);
        let root = l
            .control_intervals
            .iter()
            .find(|c| c.spell_id == 122)
            .unwrap();
        assert_eq!(root.start_ms, 2_000);
        assert_eq!(root.broken_at, Some(2_500));
        assert_eq!(
            root.end_ms, 4_000,
            "BROKEN_SPELL must not close the control interval before REMOVED"
        );
        assert!(!root.capped);

        let ks = l
            .control_intervals
            .iter()
            .find(|c| c.spell_id == 408)
            .unwrap();
        assert_eq!(ks.start_ms, 10_000);
        assert_eq!(ks.end_ms, 15_000, "missing REMOVED must cap at max_ms");
        assert!(ks.capped);
    }

    #[test]
    fn indexed_lookups_match_linear_scans_and_priority_rules() {
        // 1. Death-save aura index must match linear priority scan across every registered ID/alias/aura.
        let mut save_ids = BTreeSet::new();
        for save in classes::all_death_saves() {
            save_ids.insert(save.id);
            save_ids.extend(save.shared_cast_ids.iter().copied());
            save_ids.extend(save.aura_ids.iter().copied());
        }
        save_ids.extend([0, 1, 999_999]);
        for id in save_ids {
            let mut linear: Option<&'static classes::DeathSave> = None;
            for save in classes::all_death_saves() {
                if save.matches_aura(id) {
                    linear = match linear {
                        None => Some(save),
                        Some(prev)
                            if (save.rule, std::cmp::Reverse(save.cd_ms))
                                < (prev.rule, std::cmp::Reverse(prev.cd_ms)) =>
                        {
                            Some(save)
                        }
                        Some(prev) => Some(prev),
                    };
                }
            }
            let indexed = find_save_by_aura(id);
            assert_eq!(
                indexed.map(|s| (s.id, s.rule, s.cd_ms, s.name)),
                linear.map(|s| (s.id, s.rule, s.cd_ms, s.name)),
                "find_save_by_aura diverged for aura_id {id}"
            );
        }

        // 2. Protection index must match linear first-match scan.
        let mut prot_ids: BTreeSet<u32> = PROTECTIONS.iter().map(|p| p.spell_id).collect();
        prot_ids.extend([0, 1, 999_999]);
        for id in prot_ids {
            let linear = PROTECTIONS.iter().copied().find(|p| p.spell_id == id);
            let indexed = find_protection(id);
            assert_eq!(
                indexed.map(|p| (
                    p.spell_id,
                    p.name,
                    p.damage_school_mask,
                    p.blocks_control_mask,
                    p.reflect
                )),
                linear.map(|p| (
                    p.spell_id,
                    p.name,
                    p.damage_school_mask,
                    p.blocks_control_mask,
                    p.reflect
                )),
                "find_protection diverged for spell_id {id}"
            );
        }

        // 3. Dispel spell index must match linear first-match scan.
        let mut dispel_ids: BTreeSet<u32> = DISPEL_SPELLS.iter().map(|d| d.id).collect();
        dispel_ids.extend([0, 1, 999_999]);
        for id in dispel_ids {
            let linear = DISPEL_SPELLS.iter().copied().find(|d| d.id == id);
            let indexed = find_dispel_spell(id);
            assert_eq!(
                indexed.map(|d| (
                    d.id,
                    d.removes_magic,
                    d.removes_curse,
                    d.removes_poison,
                    d.proactive
                )),
                linear.map(|d| (
                    d.id,
                    d.removes_magic,
                    d.removes_curse,
                    d.removes_poison,
                    d.proactive
                )),
                "find_dispel_spell diverged for id {id}"
            );
        }

        // 4. Spell-by-cast index must match linear ALL_SPELLS first-match scan across all IDs + aliases.
        let mut cast_ids = BTreeSet::new();
        for spell in classes::all_spells() {
            cast_ids.insert(spell.id);
            cast_ids.extend(spell.cast_aliases.iter().copied());
        }
        cast_ids.extend([0, 1, 999_999]);
        for id in cast_ids {
            let linear = classes::all_spells().iter().find(|d| d.matches_cast(id));
            let indexed = classes::find_spell_by_cast(id);
            assert_eq!(
                indexed.map(|s| (s.id, s.name, s.category, s.cd_ms)),
                linear.map(|s| (s.id, s.name, s.category, s.cd_ms)),
                "find_spell_by_cast diverged for cast_id {id}"
            );
        }
    }

    #[test]
    fn dr_contradiction_refresh_and_death_reset_transitions() {
        let (mut s, p0, p1) = make_segment(35_000, vec![]);
        let mut immune_after_contradiction =
            ev(12_500, EventKind::SpellMissed, p0, p1, 408, "Kidney Shot");
        immune_after_contradiction.extra = "IMMUNE".into();
        let mut death_ev = ev(16_000, EventKind::UnitDied, 0, p1, 0, "");
        death_ev.player_death = true;

        s.events = vec![
            // Step 0 -> 1
            ev(
                1_000,
                EventKind::SpellAuraApplied,
                p0,
                p1,
                408,
                "Kidney Shot",
            ),
            ev(
                4_000,
                EventKind::SpellAuraRemoved,
                p0,
                p1,
                408,
                "Kidney Shot",
            ),
            // Step 1 -> 2 via refresh with no existing open aura (opens a fresh control).
            ev(
                5_000,
                EventKind::SpellAuraRefresh,
                p0,
                p1,
                1833,
                "Cheap Shot",
            ),
            ev(
                7_000,
                EventKind::SpellAuraRemoved,
                p0,
                p1,
                1833,
                "Cheap Shot",
            ),
            // Step already 2 -> 3rd stun landing marks DR as contradicted.
            ev(
                8_000,
                EventKind::SpellAuraApplied,
                p0,
                p1,
                408,
                "Kidney Shot",
            ),
            // Refresh on open control extends expected/max end without opening a duplicate.
            ev(
                9_000,
                EventKind::SpellAuraRefresh,
                p0,
                p1,
                408,
                "Kidney Shot",
            ),
            ev(
                10_000,
                EventKind::SpellAuraRemoved,
                p0,
                p1,
                408,
                "Kidney Shot",
            ),
            immune_after_contradiction,
            // Open stun interrupted by player death at 16,000 ms (before max_end 20,000 ms).
            ev(
                15_000,
                EventKind::SpellAuraApplied,
                p0,
                p1,
                408,
                "Kidney Shot",
            ),
            death_ev,
        ];

        let l = build(&s);
        assert_eq!(l.dr_at_immune.get(&7), Some(&(2, true)));
        assert_eq!(l.player_deaths.get(&p1), Some(&16_000));
        assert!(l.alive_at(p1, 15_999));
        assert!(!l.alive_at(p1, 16_000));
        assert_eq!(
            l.dr_step_at(p1, DrCategory::Stun, 16_500),
            0,
            "player death must clear DR state"
        );
        let death_closed = l
            .control_intervals
            .iter()
            .find(|c| c.start_ms == 15_000)
            .expect("open control closed on death");
        assert_eq!(death_closed.end_ms, 16_000);
        assert!(!death_closed.capped);
    }

    #[test]
    fn same_dr_overlap_enforces_400ms_start_1500ms_remaining_and_non_root() {
        let (mut s, p0, p1) = make_segment(25_000, vec![]);
        s.events = vec![
            // Kidney Shot (max 5000 ms) at 1,000 -> expected_end 6,000.
            ev(
                1_000,
                EventKind::SpellAuraApplied,
                p0,
                p1,
                408,
                "Kidney Shot",
            ),
            // Exactly 400 ms after start: must NOT record overlap (requires > 400 ms).
            ev(
                1_400,
                EventKind::SpellAuraApplied,
                p0,
                p1,
                1833,
                "Cheap Shot",
            ),
            ev(
                1_450,
                EventKind::SpellAuraRemoved,
                p0,
                p1,
                1833,
                "Cheap Shot",
            ),
            // RV=10: 1,500 ms after start with 3,500 ms remaining (> 1,500 ms): MUST record overlap.
            ev(
                2_500,
                EventKind::SpellAuraApplied,
                p0,
                p1,
                1833,
                "Cheap Shot",
            ),
            ev(
                3_000,
                EventKind::SpellAuraRemoved,
                p0,
                p1,
                1833,
                "Cheap Shot",
            ),
            // At 4,500 ms exactly 1,500 ms remain on Kidney Shot (not strictly > 1,500 ms): must NOT record overlap.
            ev(
                4_500,
                EventKind::SpellAuraApplied,
                p0,
                p1,
                853,
                "Hammer of Justice",
            ),
            ev(
                5_000,
                EventKind::SpellAuraRemoved,
                p0,
                p1,
                853,
                "Hammer of Justice",
            ),
            ev(
                6_000,
                EventKind::SpellAuraRemoved,
                p0,
                p1,
                408,
                "Kidney Shot",
            ),
            // Overlapping roots (Frost Nova 122 + Entangling Roots 339) must NOT record overlap.
            ev(
                10_000,
                EventKind::SpellAuraApplied,
                p0,
                p1,
                122,
                "Frost Nova",
            ),
            ev(
                11_000,
                EventKind::SpellAuraApplied,
                p0,
                p1,
                339,
                "Entangling Roots",
            ),
        ];

        let l = build(&s);
        assert_eq!(l.overlaps.len(), 1);
        assert_eq!(l.overlaps[0].at_ms, 2_500);
        assert_eq!(l.overlaps[0].existing_spell_id, 408);
        assert_eq!(l.overlaps[0].new_spell_id, 1833);
        assert_eq!(l.overlaps[0].existing_remaining_ms, 3_500);
        assert_eq!(l.overlaps[0].category, DrCategory::Stun);
    }

    #[test]
    fn protections_reflect_grace_avoidance_punish_grounding_and_round_end_closure() {
        assert!(!school_matches(0, SCHOOL_ALL));
        assert!(school_matches(SCHOOL_ALL, SCHOOL_PHYSICAL));
        assert!(school_matches(SCHOOL_PHYSICAL, SCHOOL_PHYSICAL));
        assert!(!school_matches(SCHOOL_PHYSICAL, 0x04));
        assert!(school_matches(SCHOOL_MAGIC, 0x10));
        assert!(!school_matches(SCHOOL_MAGIC, SCHOOL_PHYSICAL | 0x10));
        assert!(school_matches(0x04, 0x04));
        assert!(!school_matches(0x04, 0x08));

        let (mut s, p0, p1) = make_segment(20_000, vec![]);
        s.events = vec![
            // Cloak of Shadows (31224): magic immunity only [1000, 6000].
            ev(1_000, EventKind::SpellAuraApplied, p0, p0, 31224, ""),
            ev(6_000, EventKind::SpellAuraRemoved, p0, p0, 31224, ""),
            // Spell Reflection (23920): reflect [2000, 5000] (+100 ms grace to 5100).
            ev(2_000, EventKind::SpellAuraApplied, p1, p1, 23920, ""),
            ev(5_000, EventKind::SpellAuraRemoved, p1, p1, 23920, ""),
            // Precognition (377362): control immunity only (no damage immunity) [7000, 11000].
            ev(7_000, EventKind::SpellAuraApplied, p1, p1, 377362, ""),
            ev(11_000, EventKind::SpellAuraRemoved, p1, p1, 377362, ""),
            // Evasion (5277) left open until round end (20,000).
            ev(8_000, EventKind::SpellAuraApplied, p0, p0, 5277, ""),
            // Unstable Affliction (1259790) applied and refreshed, left open until round end.
            ev(9_000, EventKind::SpellAuraApplied, p1, p0, 1259790, "UA"),
            ev(12_000, EventKind::SpellAuraRefresh, p1, p0, 1259790, "UA"),
            // Grounding Totem cast (204336) at 10,000 -> active [10_000, 13_500].
            ev(
                10_000,
                EventKind::SpellCastSuccess,
                p1,
                0,
                204336,
                "Grounding Totem",
            ),
            // Pain Suppression (33206) save aura left open until round end.
            ev(
                13_000,
                EventKind::SpellAuraApplied,
                p1,
                p1,
                33206,
                "Pain Suppression",
            ),
        ];

        let l = build(&s);
        // Cloak blocks magic at boundary, not physical, not outside [1000, 6000].
        assert!(l.has_control_immunity(p0, 1_000, 0x10));
        assert!(l.has_control_immunity(p0, 6_000, 0x10));
        assert!(!l.has_control_immunity(p0, 999, 0x10));
        assert!(!l.has_control_immunity(p0, 6_001, 0x10));
        assert!(!l.has_control_immunity(p0, 3_000, SCHOOL_PHYSICAL));
        assert_eq!(
            l.active_damage_immunity(p0, 3_000, 0x10)
                .map(|w| w.name.as_str()),
            Some("Cloak of Shadows")
        );
        assert!(
            l.active_damage_immunity(p0, 3_000, SCHOOL_PHYSICAL)
                .is_none()
        );

        // Precognition blocks control but is not a damage immunity.
        assert!(l.has_control_immunity(p1, 9_000, SCHOOL_ALL));
        assert!(l.active_damage_immunity(p1, 9_000, SCHOOL_ALL).is_none());

        // Reflect active + 100 ms grace boundary.
        assert!(l.active_or_recent_reflect(p1, 5_000).is_some());
        assert!(l.active_or_recent_reflect(p1, 5_100).is_some());
        assert!(l.active_or_recent_reflect(p1, 5_101).is_none());

        // Avoidance, dispel-punish, save aura closed at duration_ms (20,000).
        assert_eq!(
            l.active_avoidance(p0, 20_000).map(|a| a.name.as_str()),
            Some("Evasion")
        );
        assert!(l.has_dispel_punish(p0, 19_500, 20_500));
        assert!(!l.has_dispel_punish(p0, 1_000, 8_999));
        assert!(l.has_any_save_aura(p1, 13_000, 20_000));
        assert!(!l.has_any_save_aura(p1, 0, 12_999));

        // Grounding team 1 window [10_000, 14_500].
        assert!(l.has_grounding(1, 10_000));
        assert!(l.has_grounding(1, 14_500));
        assert!(!l.has_grounding(1, 14_501));
        assert!(!l.has_grounding(0, 11_000));
    }

    #[test]
    fn health_distance_actionable_los_and_pet_dispel_boundaries() {
        let (mut s, p0, p1) = make_segment(20_000, vec![]);
        let pet = s.guids.intern("Pet-0");
        s.owners.insert(pet, p0);

        let mut h_p0_1 = ev(1_000, EventKind::None, 0, 0, 0, "");
        h_p0_1.adv_unit = p0;
        h_p0_1.health = Some((80, 100));
        h_p0_1.position = Some((0.0, 0.0));

        let mut h_p0_2 = ev(3_000, EventKind::None, 0, 0, 0, "");
        h_p0_2.adv_unit = p0;
        h_p0_2.health = Some((25, 100));
        h_p0_2.position = Some((f32::NAN, 10.0)); // non-finite ignored

        let mut h_p0_zero_max = ev(4_000, EventKind::None, 0, 0, 0, "");
        h_p0_zero_max.adv_unit = p0;
        h_p0_zero_max.health = Some((0, 0));

        let mut h_p1 = ev(1_200, EventKind::None, 0, 0, 0, "");
        h_p1.adv_unit = p1;
        h_p1.position = Some((3.0, 4.0));

        let mut los_fail = ev(2_500, EventKind::SpellCastFailed, p0, 0, 527, "Purify");
        los_fail.extra = "Target not in LINE OF SIGHT".into();
        let mut enemy_los_fail = ev(2_600, EventKind::SpellCastFailed, p1, 0, 527, "Purify");
        enemy_los_fail.extra = "Target not in line of sight".into();

        let mut pet_dispel = ev(6_000, EventKind::SpellDispel, pet, p0, 527, "Purify");
        pet_dispel.extra_id = 118;
        pet_dispel.extra = "Polymorph".into();
        let non_whitelisted_dispel = ev(6_100, EventKind::SpellDispel, p0, p0, 999_999, "Passive");

        let mut death_p0 = ev(12_000, EventKind::UnitDied, 0, p0, 0, "");
        death_p0.player_death = true;

        s.events = vec![
            h_p0_1,
            h_p1,
            los_fail,
            enemy_los_fail,
            h_p0_2,
            h_p0_zero_max,
            // Root [2000, 4000] does NOT count as hard control.
            ev(
                2_000,
                EventKind::SpellAuraApplied,
                p1,
                p0,
                122,
                "Frost Nova",
            ),
            ev(
                4_000,
                EventKind::SpellAuraRemoved,
                p1,
                p0,
                122,
                "Frost Nova",
            ),
            // Stun [5000, 7000] counts as hard control (half-open [5000, 7000)).
            ev(
                5_000,
                EventKind::SpellAuraApplied,
                p1,
                p0,
                408,
                "Kidney Shot",
            ),
            pet_dispel,
            non_whitelisted_dispel,
            ev(
                7_000,
                EventKind::SpellAuraRemoved,
                p1,
                p0,
                408,
                "Kidney Shot",
            ),
            death_p0,
        ];

        let l = build(&s);
        // Health lookup + max_age_ms + min_health_pct_in ignoring max == 0.
        assert_eq!(l.health_at(p0, 999, 500), None);
        assert_eq!(l.health_at(p0, 1_500, 500), Some((1_000, 80, 100)));
        assert_eq!(l.health_at(p0, 1_501, 500), None);
        assert_eq!(l.min_health_pct_in(p0, 1_000, 5_000), Some(25));

        // 3-4-5 yard distance; NaN sample at 3,000 was ignored so p0 still uses (0,0) at 1,000.
        let dist = l.distance_at(p0, p1, 2_000, 1_000).expect("distance");
        assert!((dist - 5.0).abs() < 1e-4, "expected 5.0 yd, got {dist}");
        assert_eq!(l.distance_at(p0, p1, 2_001, 1_000), None);

        // Hard control excludes Root and is half-open [5000, 7000).
        assert!(!l.is_hard_controlled(p0, 3_000));
        assert!(l.is_hard_controlled(p0, 5_000));
        assert!(l.is_hard_controlled(p0, 6_999));
        assert!(!l.is_hard_controlled(p0, 7_000));
        assert!(l.is_free_for_range(p0, 2_000, 4_500));
        assert!(!l.is_free_for_range(p0, 4_500, 5_500));

        // actionable_ms_in merges stun [5000, 7000] + busy [6500, 8000] and clamps at death 12_000:
        // free gaps inside [3000, 15000] -> [3000, 5000] (2000 ms) and [8000, 12000] (4000 ms).
        assert_eq!(l.actionable_ms_in(p0, 5_000, 5_000, &[]), (0, 0));
        assert_eq!(
            l.actionable_ms_in(p0, 3_000, 15_000, &[(6_500, 8_000)]),
            (6_000, 4_000)
        );
        assert_eq!(l.actionable_ms_in(p0, 12_000, 15_000, &[]), (0, 0));

        // Owner-only LoS & dispel failed casts; pet dispel attributed to owner, non-whitelisted ignored.
        assert!(l.has_los_failure(2_500, 2_500));
        assert!(!l.has_los_failure(2_600, 3_000));
        assert!(l.has_failed_cast_matching(|id| id == 527, 2_000, 3_000));
        assert!(!l.has_failed_cast_matching(|id| id == 210256, 2_000, 3_000));
        assert_eq!(l.dispels.len(), 1);
        assert_eq!(l.dispels[0].caster, p0);
        assert_eq!(l.dispels[0].removed_spell_id, 118);
    }

    #[test]
    fn f3_f6_sleep_walk_excluded_from_immobile_fallback_and_sanctified_ground_silence_immunity() {
        let mut s = Segment::default();
        s.r.duration_ms = 30_000;
        let p0 = s.guids.intern("Player-0");
        let p1 = s.guids.intern("Player-1");
        let p2 = s.guids.intern("Player-2");
        s.me = p0;
        s.players.insert(
            p0,
            parse::Player {
                team: 0,
                spec: 257,
                ..Default::default()
            },
        );
        s.players.insert(
            p1,
            parse::Player {
                team: 1,
                spec: 1467,
                ..Default::default()
            },
        );
        s.players.insert(
            p2,
            parse::Player {
                team: 0,
                spec: 269,
                ..Default::default()
            },
        );
        let pos = |at: u32, unit: UnitId, x: f32, y: f32| parse::Event {
            at,
            kind: EventKind::None,
            adv_unit: unit,
            position: Some((x, y)),
            ..Default::default()
        };
        let ev = |at: u32, kind: EventKind, src: UnitId, dst: UnitId, id: u32, name: &str| {
            parse::Event {
                at,
                kind,
                src,
                dst,
                id,
                name: name.into(),
                ..Default::default()
            }
        };
        s.events = vec![
            // Pre-CC position at 5_000 ms (20 yd from ally at 10_000 ms).
            pos(5_000, p0, 0.0, 0.0),
            // Sleep Walk (360806) from 6_000..10_000 ms displaces the caster -> must NOT qualify as immobile.
            ev(
                6_000,
                EventKind::SpellAuraApplied,
                p1,
                p0,
                360806,
                "Sleep Walk",
            ),
            pos(10_000, p2, 20.0, 0.0),
            ev(
                10_000,
                EventKind::SpellAuraRemoved,
                p1,
                p0,
                360806,
                "Sleep Walk",
            ),
            // Song of Chi-Ji (198909) from 16_000..20_000 ms immobilizes -> MUST qualify as immobile.
            pos(15_000, p0, 0.0, 0.0),
            ev(
                16_000,
                EventKind::SpellAuraApplied,
                p1,
                p0,
                198909,
                "Song of Chi-Ji",
            ),
            pos(20_000, p2, 20.0, 0.0),
            ev(
                20_000,
                EventKind::SpellAuraRemoved,
                p1,
                p0,
                198909,
                "Song of Chi-Ji",
            ),
            // Sanctified Ground (289655) active on p0 from 22_000..27_000 ms.
            ev(
                22_000,
                EventKind::SpellAuraApplied,
                p0,
                p0,
                289655,
                "Sanctified Ground",
            ),
            ev(
                27_000,
                EventKind::SpellAuraRemoved,
                p0,
                p0,
                289655,
                "Sanctified Ground",
            ),
        ];

        let l = build(&s);
        // F3: Sleep Walk (360806) excluded from continuous_immobile_cc_start & pre-CC fallback.
        assert_eq!(l.continuous_immobile_cc_start(p0, 10_000), None);
        assert_eq!(l.distance_at_with_cc_fallback(p0, p2, 10_000, 1_500), None);

        // Song of Chi-Ji (198909) still qualifies for immobile pre-CC fallback.
        assert_eq!(l.continuous_immobile_cc_start(p0, 20_000), Some(16_000));
        let d = l
            .distance_at_with_cc_fallback(p0, p2, 20_000, 1_500)
            .expect("Song of Chi-Ji pre-CC distance");
        assert!((d - 20.0).abs() < 1e-4);

        // F6 #8: Sanctified Ground (289655) grants silence immunity inside [22_000, 27_000] ONLY,
        // and does NOT falsely claim general magic CC immunity.
        assert!(!l.has_silence_immunity(p0, 21_999));
        assert!(l.has_silence_immunity(p0, 22_000));
        assert!(l.has_silence_immunity(p0, 25_000));
        assert!(l.has_silence_immunity(p0, 27_000));
        assert!(!l.has_silence_immunity(p0, 27_001));
        assert!(!l.has_control_immunity(p0, 25_000, SCHOOL_MAGIC));
    }
}
