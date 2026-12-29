//! Modular 13-class / 40-spec registry for spell cooldowns, death saves (D1-D3),
//! crowd-control / immunity auras, I6 core controls, and class-specific mistake hooks.
//!
//! Each class lives in its own file (`warrior.rs`, `paladin.rs`, ...) so classes can be
//! authored and audited independently without touching shared engine files.

use crate::parse::{Event, EventKind, Player, Segment};
use crate::{Cooldown, DATA, DeathRule, Finding, Spec};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

pub mod death_knight;
pub mod demon_hunter;
pub mod druid;
pub mod evoker;
pub mod hunter;
pub mod mage;
pub mod monk;
pub mod paladin;
pub mod priest;
pub mod rogue;
pub mod shaman;
pub mod warlock;
pub mod warrior;

/// All 13 playable Retail World of Warcraft classes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ClassId {
    Warrior,
    Paladin,
    DeathKnight,
    DemonHunter,
    Mage,
    Warlock,
    Priest,
    Evoker,
    Druid,
    Shaman,
    Monk,
    Rogue,
    Hunter,
}

/// High-level PvP combat role of a specialization.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SpecRole {
    MeleeDps,
    RangedDps,
    Healer,
    Tank,
}

/// Specialization metadata registered by a class module.
#[derive(Clone, Copy, Debug)]
pub struct SpecDef {
    pub id: u32,
    #[allow(dead_code)]
    pub class: ClassId,
    pub class_name: &'static str,
    pub name: &'static str,
    #[allow(dead_code)]
    pub role: SpecRole,
    /// Optional whitelist of control spell names used for Insights I6 Tempo readiness.
    /// An empty slice includes every non-situational `SpellCategory::Control` spell for this spec.
    pub i6_core_controls: &'static [&'static str],
}

/// Cooldown category serialized onto `Cooldown.category` and consumed by the UI and Insights.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SpellCategory {
    Offense,
    Control,
    Defense,
    Mobility,
    Kick,
    Trinket,
}

impl SpellCategory {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Offense => "offense",
            Self::Control => "control",
            Self::Defense => "defense",
            Self::Mobility => "mobility",
            Self::Kick => "kick",
            Self::Trinket => "trinket",
        }
    }
}

/// How the engine proves a player actually had access to a spell (preventing false positives).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SpellRequires {
    /// Baseline for the listed specs (requires `SUPPORTED_BUILD`).
    Base,
    /// Requires at least one trait entry ID in `SpellDef.entries` (requires `SUPPORTED_BUILD`).
    Entry,
    /// Requires the spell's own ID (or a `pvp_also` ID) in `COMBATANT_INFO` PvP talents.
    Pvp,
    /// Requires at least one equipped item ID in `SpellDef.items` from `COMBATANT_INFO` gear.
    Gear,
    /// Only tracked if the player actually cast the spell during the round.
    CastOnly,
}

/// Talent or PvP-talent cooldown / charge modifier for a `SpellDef`.
#[derive(Clone, Copy, Debug)]
pub struct CooldownModifier {
    pub entries: &'static [u32],
    pub pvp: Option<u32>,
    pub delta_ms: i32,
    pub extra_charges: u32,
    /// Percentage multiplier applied after `delta_ms` (`100` = unchanged, `50` = half).
    pub percent: u32,
}

impl CooldownModifier {
    pub const DEFAULT: Self = Self {
        entries: &[],
        pvp: None,
        delta_ms: 0,
        extra_charges: 0,
        percent: 100,
    };
}

/// Tracked ability definition for cooldown readiness, kick discipline, trinket tempo, and unused findings.
#[derive(Clone, Copy, Debug)]
pub struct SpellDef {
    /// Specialization IDs this spell applies to. Empty slice means universal (all 40 specs).
    pub specs: &'static [u32],
    pub id: u32,
    pub name: &'static str,
    pub category: SpellCategory,
    pub cd_ms: u32,
    pub charges: u32,
    /// Yard range for `SpellCategory::Kick` possible-kick prompts (0 for non-kicks).
    pub range: u32,
    pub requires: SpellRequires,
    /// `COMBATANT_INFO` trait entry IDs granting this spell when `requires == SpellRequires::Entry`.
    pub entries: &'static [u32],
    pub pvp_verified: bool,
    pub modifiers: &'static [CooldownModifier],
    /// Conditional abilities (procs, stealth-only, execute-only) suppress `ready_unused_ms`.
    pub conditional: bool,
    /// Situational abilities (dispels, Flare, Sap, Shiv, Tricks) never emit unused-ability findings.
    pub situational: bool,
    /// Trait entry IDs that replace this spell (suppresses tracking when uncast).
    pub replaced_by: &'static [u32],
    /// PvP talent spell IDs that also grant this spell even when `requires` would otherwise hide it.
    pub pvp_also: &'static [u32],
    /// Item IDs that grant this spell when `requires == SpellRequires::Gear`.
    pub items: &'static [u32],
    /// Priority for unused-ability findings (`1` = highest, `2` = standard, `0` = never flagged).
    pub priority: u32,
    /// Alternate cast spell IDs that count as casts of this same ability (e.g. talent overrides / pet command IDs).
    pub cast_aliases: &'static [u32],
    /// Buff or debuff aura spell IDs associated with this ability when different from cast `id`.
    pub aura_ids: &'static [u32],
    /// If true, casts from pets/guardians owned by the player (`segment.owners[src] == me`) also count.
    pub include_pet_casts: bool,
    /// If true, duplicate `SPELL_CAST_SUCCESS` events within 250 ms are deduplicated even across
    /// distinct targets (e.g. Priest `Power Infusion` with Twins of the Sun Priestess).
    pub dedup_cross_target: bool,
}

impl SpellDef {
    pub const DEFAULT: Self = Self {
        specs: &[],
        id: 0,
        name: "",
        category: SpellCategory::Offense,
        cd_ms: 0,
        charges: 1,
        range: 0,
        requires: SpellRequires::Base,
        entries: &[],
        pvp_verified: false,
        modifiers: &[],
        conditional: false,
        situational: false,
        replaced_by: &[],
        pvp_also: &[],
        items: &[],
        priority: 0,
        cast_aliases: &[],
        aura_ids: &[],
        include_pet_casts: false,
        dedup_cross_target: false,
    };

    pub fn applies_to_spec(&self, spec_id: u32) -> bool {
        self.specs.is_empty() || self.specs.contains(&spec_id)
    }

    pub fn matches_cast(&self, spell_id: u32) -> bool {
        self.id == spell_id || self.cast_aliases.contains(&spell_id)
    }

    #[allow(dead_code)]
    pub fn matches_aura(&self, spell_id: u32) -> bool {
        self.id == spell_id
            || self.cast_aliases.contains(&spell_id)
            || self.aura_ids.contains(&spell_id)
    }
}

/// Damage filter determining whether a `DeathSave` could have covered a lethal hit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DamageKind {
    #[default]
    Any,
    Magic,
    Physical,
    Direct,
    Melee,
    Redirect,
}

/// Defensive immunity (D1), personal mitigation (D2), or ally external / healer save (D3)
/// evaluated when a player dies.
#[derive(Clone, Copy, Debug)]
pub struct DeathSave {
    pub rule: DeathRule,
    pub specs: &'static [u32],
    pub id: u32,
    pub name: &'static str,
    pub cd_ms: u32,
    /// Required trait entry IDs (`&[]` means baseline unless `pvp == true`).
    pub entries: &'static [u32],
    pub kind: DamageKind,
    /// When true, requires `id` in `COMBATANT_INFO` PvP talents.
    pub pvp: bool,
    /// Trait entry ID that replaces/excludes this save (`0` = none).
    pub exclude: u32,
    /// Trait entry ID that changes `cd_ms` to `adjusted_ms` (`0` = none).
    pub modifier: u32,
    pub adjusted_ms: u32,
    /// Trait entry ID that adds a second charge (`0` = none).
    pub second: u32,
    /// Alternate cast spell IDs that share and consume this cooldown (e.g. `410358` for AMS, `471195` for LoH).
    pub shared_cast_ids: &'static [u32],
    /// Buff/debuff aura IDs on the target proving this save is already active (without counting as a cast ID).
    pub aura_ids: &'static [u32],
    /// Spell ID that resets this save's cooldown when cast (e.g. Cold Snap `235219`; `0` = none).
    pub reset: u32,
    /// Debuff aura ID on the victim locking out this save (e.g. Forbearance `25771`, Hypothermia `41425`; `0` = none).
    pub lock: u32,
    /// Whether this save can be pressed while stunned.
    pub stunned: bool,
    /// Whether this save can be pressed while feared or horrified.
    pub while_feared: bool,
    /// Whether this save can be pressed while incapacitated or disoriented.
    pub while_confused: bool,
    /// Whether disarm effects block this save.
    pub requires_weapon: bool,
    /// Whether this save can be pressed while silenced.
    pub while_silenced: bool,
    /// PvP talent spell ID that replaces this save.
    pub replaced_by_pvp: Option<u32>,
    /// Range in yards for D3 externals or Redirect saves (`0` = self / no range check).
    pub range: u32,
    /// Marks confidence as `"Low"` (absorbs, heals, pet-dependent, ground zones, or uncertain PvP CD).
    pub uncertain: bool,
    /// Percentage damage reduction (`0` = immunity/heal/absorb). When `> 0`, eligible damage in the
    /// 3 s pressure window times `reduction` must exceed `overkill * 100`.
    pub reduction: u64,
}

impl DeathSave {
    pub const DEFAULT: Self = Self {
        rule: DeathRule::D2,
        specs: &[],
        id: 0,
        name: "",
        cd_ms: 0,
        entries: &[],
        kind: DamageKind::Any,
        pvp: false,
        exclude: 0,
        modifier: 0,
        adjusted_ms: 0,
        second: 0,
        shared_cast_ids: &[],
        aura_ids: &[],
        reset: 0,
        lock: 0,
        stunned: false,
        while_feared: false,
        while_confused: false,
        requires_weapon: false,
        while_silenced: false,
        replaced_by_pvp: None,
        range: 0,
        uncertain: false,
        reduction: 0,
    };

    pub fn known(&self, p: &Player) -> bool {
        self.specs.contains(&p.spec)
            && (self.exclude == 0 || !p.entries.contains(&self.exclude))
            && !self.replaced_by_pvp.is_some_and(|id| p.pvp.contains(&id))
            && if self.pvp {
                p.pvp.contains(&self.id)
            } else {
                self.entries.is_empty() || self.entries.iter().any(|e| p.entries.contains(e))
            }
    }

    /// True if `spell_id` is a cast that consumes this save's cooldown.
    pub fn matches_cast(&self, spell_id: u32) -> bool {
        self.id == spell_id || self.shared_cast_ids.contains(&spell_id)
    }

    /// True if `aura_id` on a target proves this save is already active.
    pub fn matches_aura(&self, aura_id: u32) -> bool {
        self.id == aura_id
            || self.shared_cast_ids.contains(&aura_id)
            || self.aura_ids.contains(&aura_id)
    }

    pub fn relevant(&self, hit: &Event) -> bool {
        match self.kind {
            DamageKind::Magic => hit.school & 126 != 0 && hit.school & 1 == 0,
            DamageKind::Physical => hit.school == 1,
            DamageKind::Melee => hit.kind == EventKind::SwingDamage,
            DamageKind::Direct => matches!(
                hit.kind,
                EventKind::SwingDamage | EventKind::RangeDamage | EventKind::SpellDamage
            ),
            DamageKind::Any | DamageKind::Redirect => true,
        }
    }
}

/// Optional class-contributed aura and cast IDs merged with baseline catalog / death tables.
#[derive(Clone, Copy, Debug)]
pub struct ClassAuras {
    pub control: &'static [u32],
    pub immune: &'static [u32],
    pub important_casts: &'static [u32],
    pub stuns: &'static [u32],
    pub fears: &'static [u32],
    pub confuses: &'static [u32],
    pub disarms: &'static [u32],
    pub silences: &'static [u32],
    pub movement_only: &'static [u32],
    pub incapacitated: &'static [u32],
    pub untargetable: &'static [u32],
}

impl ClassAuras {
    pub const EMPTY: Self = Self {
        control: &[],
        immune: &[],
        important_casts: &[],
        stuns: &[],
        fears: &[],
        confuses: &[],
        disarms: &[],
        silences: &[],
        movement_only: &[],
        incapacitated: &[],
        untargetable: &[],
    };
}

/// Read-only round context passed to an optional class-specific mistake hook.
#[allow(dead_code)]
pub struct ClassRoundContext<'a> {
    pub segment: &'a Segment,
    pub player: &'a Player,
    pub start_ms: u32,
    pub end_ms: u32,
    pub same_build: bool,
}

/// Hook returning additional class-specific owner findings for a round.
pub type ClassFindingsHook = fn(&ClassRoundContext<'_>) -> Vec<Finding>;

/// Complete per-class registration exported by each `classes/<class>.rs` module.
pub struct ClassDef {
    #[allow(dead_code)]
    pub id: ClassId,
    #[allow(dead_code)]
    pub name: &'static str,
    pub specs: &'static [SpecDef],
    pub spells: &'static [SpellDef],
    pub death_saves: &'static [DeathSave],
    pub auras: ClassAuras,
    pub extra_findings: Option<ClassFindingsHook>,
}

/// Verified active Gladiator's Medallion (spell 336126 — sole cast proof signal) item IDs.
/// Note: 365043 (Gladiator's Distinction) is a shared set bonus present on excluded items too.
/// Explicitly EXCLUDE:
///   Badges   (345228): 270602, 270559, 218421, 218713, 230638
///   Insignia (345229): 270603, 270558, 230639
///   Emblems  (345231): 230640, 255615
/// Unverified tiers (data dependency — add only after tooltip/DB2 verification):
///   Galactic Aspirant's, Midnight Crafted/Competitor's, Midnight Warmode/Bloody Token (if any),
///   Prized Gladiator's, Prized Aspirant's, Astral Aspirant's, and Algari Competitor's crafted
///   output item ID (recipe 225475).
pub const MEDALLION_ITEMS: &[u32] = &[
    270605, // Venomous Gladiator's Medallion (local 12.1.7 logs: 127 casts + Wowhead tooltip)
    270556, // Venomous Aspirant's Medallion (local 12.1.7 logs: 8 casts + Wowhead tooltip)
    255616, // Galactic Gladiator's Medallion (Wowhead tooltip)
    218422, // Forged Aspirant's Medallion (Wowhead tooltip; replaces Badge 218421)
    218716, // Forged Gladiator's Medallion (Wowhead tooltip; replaces Badge 218713)
    230641, // Astral Gladiator's Medallion (Wowhead tooltip; replaces Badge 230638)
];

/// Universal PvP trinkets and racials available across all 40 specializations.
pub const SHARED_SPELLS: &[SpellDef] = &[
    SpellDef {
        specs: &[],
        id: 345228,
        name: "Gladiator's Badge",
        category: SpellCategory::Offense,
        cd_ms: 60_000,
        requires: SpellRequires::Gear,
        items: &[270602],
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[],
        id: 58984,
        name: "Shadowmeld",
        category: SpellCategory::Defense,
        cd_ms: 120_000,
        requires: SpellRequires::CastOnly,
        ..SpellDef::DEFAULT
    },
    SpellDef {
        specs: &[],
        id: 336126,
        name: "Gladiator's Medallion",
        category: SpellCategory::Trinket,
        cd_ms: 120_000,
        requires: SpellRequires::Gear,
        items: MEDALLION_ITEMS,
        ..SpellDef::DEFAULT
    },
];

/// Canonical list of all 13 class modules. Phase B workers edit only their own `<class>.rs` file.
pub const CLASSES: &[&ClassDef] = &[
    &warrior::CLASS,
    &paladin::CLASS,
    &death_knight::CLASS,
    &demon_hunter::CLASS,
    &mage::CLASS,
    &warlock::CLASS,
    &priest::CLASS,
    &evoker::CLASS,
    &druid::CLASS,
    &shaman::CLASS,
    &monk::CLASS,
    &rogue::CLASS,
    &hunter::CLASS,
];

#[derive(Deserialize)]
struct DeathAuraTable {
    stuns: Vec<u32>,
    #[serde(default)]
    fears: Vec<u32>,
    #[serde(default)]
    confuses: Vec<u32>,
    disarms: Vec<u32>,
    silences: Vec<u32>,
    movement_only: Vec<u32>,
    incapacitated: Vec<u32>,
    untargetable: Vec<u32>,
}

struct AuraSets {
    control: BTreeSet<u32>,
    immune: BTreeSet<u32>,
    important_casts: BTreeSet<u32>,
    important_heals: BTreeSet<u32>,
    stuns: BTreeSet<u32>,
    fears: BTreeSet<u32>,
    confuses: BTreeSet<u32>,
    disarms: BTreeSet<u32>,
    silences: BTreeSet<u32>,
    movement_only: BTreeSet<u32>,
    incapacitated: BTreeSet<u32>,
    untargetable: BTreeSet<u32>,
}

static SPECS_BY_ID: LazyLock<BTreeMap<u32, &'static SpecDef>> = LazyLock::new(|| {
    let mut map = BTreeMap::new();
    for cls in CLASSES {
        for sp in cls.specs {
            map.insert(sp.id, sp);
        }
    }
    map
});

static ALL_SPELLS: LazyLock<Vec<SpellDef>> = LazyLock::new(|| {
    let mut out = Vec::new();
    for cls in CLASSES {
        out.extend_from_slice(cls.spells);
    }
    out.extend_from_slice(SHARED_SPELLS);
    out
});

static SPELL_BY_CAST: LazyLock<Vec<(u32, &'static SpellDef)>> = LazyLock::new(|| {
    let mut map: BTreeMap<u32, &'static SpellDef> = BTreeMap::new();
    for d in ALL_SPELLS.iter() {
        map.entry(d.id).or_insert(d);
        for &alias in d.cast_aliases {
            map.entry(alias).or_insert(d);
        }
    }
    map.into_iter().collect()
});

static ALL_DEATH_SAVES: LazyLock<Vec<DeathSave>> = LazyLock::new(|| {
    let mut out = Vec::new();
    for cls in CLASSES {
        out.extend_from_slice(cls.death_saves);
    }
    out
});

static AURAS: LazyLock<AuraSets> = LazyLock::new(|| {
    let death_base: DeathAuraTable =
        serde_json::from_str(include_str!("../../death-v1.json")).unwrap();
    let mut sets = AuraSets {
        control: DATA.control.iter().copied().collect(),
        immune: DATA.immune.iter().copied().collect(),
        important_casts: DATA.important.iter().copied().collect(),
        important_heals: DATA.important_heals.iter().copied().collect(),
        stuns: death_base.stuns.into_iter().collect(),
        fears: death_base.fears.into_iter().collect(),
        confuses: death_base.confuses.into_iter().collect(),
        disarms: death_base.disarms.into_iter().collect(),
        silences: death_base.silences.into_iter().collect(),
        movement_only: death_base.movement_only.into_iter().collect(),
        incapacitated: death_base.incapacitated.into_iter().collect(),
        untargetable: death_base.untargetable.into_iter().collect(),
    };
    for cls in CLASSES {
        sets.control.extend(cls.auras.control.iter().copied());
        sets.immune.extend(cls.auras.immune.iter().copied());
        sets.important_casts
            .extend(cls.auras.important_casts.iter().copied());
        sets.stuns.extend(cls.auras.stuns.iter().copied());
        sets.fears.extend(cls.auras.fears.iter().copied());
        sets.confuses.extend(cls.auras.confuses.iter().copied());
        sets.disarms.extend(cls.auras.disarms.iter().copied());
        sets.silences.extend(cls.auras.silences.iter().copied());
        sets.movement_only
            .extend(cls.auras.movement_only.iter().copied());
        sets.incapacitated
            .extend(cls.auras.incapacitated.iter().copied());
        sets.untargetable
            .extend(cls.auras.untargetable.iter().copied());
    }
    sets
});

// ---------------------------------------------------------------------------
// Registry queries
// ---------------------------------------------------------------------------

pub(crate) fn spec_def(id: u32) -> Option<&'static SpecDef> {
    SPECS_BY_ID.get(&id).copied()
}

pub(crate) fn spec(id: u32) -> Spec {
    if let Some(def) = spec_def(id) {
        Spec {
            id,
            class: def.class_name.into(),
            name: def.name.into(),
        }
    } else {
        Spec {
            id,
            class: "Unknown".into(),
            name: format!("Spec {id}"),
        }
    }
}

pub(crate) fn class_for_spec(spec_id: u32) -> Option<&'static ClassDef> {
    CLASSES
        .iter()
        .copied()
        .find(|cls| cls.specs.iter().any(|s| s.id == spec_id))
}

pub(crate) fn is_healer_spec(spec_id: u32) -> bool {
    spec_def(spec_id).is_some_and(|s| s.role == SpecRole::Healer)
}

pub(crate) fn all_spells() -> &'static [SpellDef] {
    &ALL_SPELLS
}

pub(crate) fn spells_for_spec(spec_id: u32) -> impl Iterator<Item = &'static SpellDef> {
    ALL_SPELLS
        .iter()
        .filter(move |d| d.applies_to_spec(spec_id))
}

pub(crate) fn find_spell_by_cast(cast_id: u32) -> Option<&'static SpellDef> {
    let table = &*SPELL_BY_CAST;
    table
        .binary_search_by_key(&cast_id, |&(id, _)| id)
        .ok()
        .map(|idx| table[idx].1)
}

pub(crate) fn all_death_saves() -> &'static [DeathSave] {
    &ALL_DEATH_SAVES
}

pub(crate) fn is_i6_core_control(spec_id: u32, class: &str, spec_name: &str, c: &Cooldown) -> bool {
    if c.category != SpellCategory::Control.as_str() || c.situational {
        return false;
    }
    let def = spec_def(spec_id).or_else(|| {
        SPECS_BY_ID
            .values()
            .copied()
            .find(|s| s.class_name == class && s.name == spec_name)
    });
    match def {
        Some(s) if !s.i6_core_controls.is_empty() => s.i6_core_controls.contains(&c.spell.as_str()),
        _ => true,
    }
}

pub(crate) fn is_control_aura(id: u32) -> bool {
    AURAS.control.contains(&id)
}
pub(crate) fn is_immune_aura(id: u32) -> bool {
    AURAS.immune.contains(&id)
}
pub(crate) fn is_important_cast(id: u32) -> bool {
    AURAS.important_casts.contains(&id)
}
pub(crate) fn is_important_heal(id: u32) -> bool {
    AURAS.important_heals.contains(&id)
}
pub(crate) fn is_stun(id: u32) -> bool {
    AURAS.stuns.contains(&id)
}
pub(crate) fn is_fear(id: u32) -> bool {
    AURAS.fears.contains(&id)
}
pub(crate) fn is_confuse(id: u32) -> bool {
    AURAS.confuses.contains(&id)
}
pub(crate) fn is_disarm(id: u32) -> bool {
    AURAS.disarms.contains(&id)
}
pub(crate) fn is_silence(id: u32) -> bool {
    AURAS.silences.contains(&id)
}
pub(crate) fn is_movement_only(id: u32) -> bool {
    AURAS.movement_only.contains(&id)
}
pub(crate) fn is_incapacitated(id: u32) -> bool {
    AURAS.incapacitated.contains(&id)
}
pub(crate) fn is_untargetable(id: u32) -> bool {
    AURAS.untargetable.contains(&id)
}

// ---------------------------------------------------------------------------
// Shared talent / cooldown / eligibility helpers
// ---------------------------------------------------------------------------

#[allow(dead_code)]
pub(crate) fn player_has_entry(p: &Player, entry_id: u32) -> bool {
    p.entries.contains(&entry_id)
}

#[allow(dead_code)]
pub(crate) fn player_has_any_entry(p: &Player, entries: &[u32]) -> bool {
    entries.iter().any(|e| p.entries.contains(e))
}

#[allow(dead_code)]
pub(crate) fn player_has_pvp(p: &Player, spell_id: u32) -> bool {
    p.pvp.contains(&spell_id)
}

#[allow(dead_code)]
pub(crate) fn player_has_gear(p: &Player, item_id: u32) -> bool {
    p.gear.contains(&item_id)
}

/// Determine whether a `SpellDef` should be tracked for `p` in a round.
/// Always returns `true` when the player actually cast the spell (`cast_count > 0`).
pub(crate) fn spell_eligible(
    spell: &SpellDef,
    p: &Player,
    same_build: bool,
    cast_count: usize,
) -> bool {
    if cast_count > 0 {
        return true;
    }
    if spell.id == 336126 {
        return p.medallion_proven_in_match || spell.items.iter().any(|item| p.gear.contains(item));
    }
    if spell
        .replaced_by
        .iter()
        .any(|entry| p.entries.contains(entry))
    {
        return false;
    }
    if spell.pvp_also.iter().any(|pvp| p.pvp.contains(pvp)) {
        return true;
    }
    match spell.requires {
        SpellRequires::Base => same_build,
        SpellRequires::Gear => spell.items.iter().any(|item| p.gear.contains(item)),
        SpellRequires::Entry => {
            same_build && spell.entries.iter().any(|entry| p.entries.contains(entry))
        }
        SpellRequires::Pvp => p.pvp.contains(&spell.id),
        SpellRequires::CastOnly => false,
    }
}

/// Compute effective `(cd_ms, charges)` for a `SpellDef` after applying all active talent modifiers.
pub(crate) fn resolve_cooldown(spell: &SpellDef, p: &Player, same_build: bool) -> (u32, u32) {
    let mut cd_ms = spell.cd_ms;
    let mut charges = spell.charges;
    if same_build {
        for m in spell.modifiers {
            if m.entries.iter().any(|e| p.entries.contains(e))
                || m.pvp.is_some_and(|id| p.pvp.contains(&id))
            {
                cd_ms = cd_ms.saturating_add_signed(m.delta_ms) * m.percent / 100;
                charges += m.extra_charges;
            }
        }
    }
    (cd_ms, charges)
}

/// Dispatch optional class-specific mistake hook for the local player's spec.
pub(crate) fn run_extra_findings(ctx: &ClassRoundContext<'_>) -> Vec<Finding> {
    class_for_spec(ctx.player.spec)
        .and_then(|cls| cls.extra_findings)
        .map_or_else(Vec::new, |hook| hook(ctx))
}

/// Emit class-specific dynamic cooldown reduction events (e.g. Holy Priest Guardian Angel
/// reducing Guardian Spirit's remaining cooldown to 60 s when GS expires without proccing).
pub(crate) fn extra_cooldown_events(
    spell_id: u32,
    player: &Player,
    events: &[Event],
    actor: crate::parse::UnitId,
) -> Vec<crate::cooldown::CooldownEvent> {
    match spell_id {
        47788 => priest::guardian_spirit_cdr_events(player, events, actor),
        _ => Vec::new(),
    }
}

// ---------------------------------------------------------------------------
// In-memory combat-log test helpers shared by all 13 class modules
// ---------------------------------------------------------------------------

#[cfg(test)]
#[allow(dead_code)]
pub(crate) mod test_helpers {
    use crate::{Round, SUPPORTED_BUILD, parse};

    pub const HEADER: &str = "COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,12.1.7";

    pub fn line(t_sec: u32, body: &str) -> String {
        format!(
            "12/1/2026 01:{:02}:{:02}.000-8  {body}\r\n",
            t_sec / 60,
            t_sec % 60
        )
    }

    pub fn at_ms(t_ms: u32, body: &str) -> String {
        line(t_ms / 1000, body).replacen(".000-8", &format!(".{:03}-8", t_ms % 1000), 1)
    }

    /// Build a 2v2 arena combat log header with four players:
    /// Player-0 (Owner, team 0), Player-1 (Enemy, team 1), Player-2 (Ally, team 0), Player-3 (Enemy, team 1).
    /// Each tuple is `(spec_id, talent_entries_csv, pvp_talents_csv)`.
    /// Example `talent_entries_csv`: `"(1,126488,1),(2,126470,1)"` or `""`.
    /// Example `pvp_talents_csv`: `"0,213691"` or `"0"`.
    pub fn arena(players: [(u32, &str, &str); 4]) -> String {
        let mut log = line(0, HEADER) + &line(0, "ARENA_MATCH_START,1505,42,2v2,1");
        for (i, (spec_id, entries, pvp)) in players.iter().enumerate() {
            let pvp_list = if pvp.is_empty() { "0" } else { pvp };
            log += &line(
                0,
                &format!(
                    "COMBATANT_INFO,Player-{i},{},{}{spec_id},[{entries}],({pvp_list}),[]",
                    i % 2,
                    "0,".repeat(22)
                ),
            );
        }
        log + &line(
            1,
            "SPELL_CAST_SUCCESS,Player-0,nil,0x511,0,Player-1,nil,0x548,0,99,\"Test\",1",
        )
    }

    /// Direct spell hit against `dst` from the opposing team.
    pub fn hit(t_sec: u32, dst: u32, school: u32) -> String {
        hit_dmg(t_sec, dst, school, 100, 0)
    }

    pub fn hit_dmg(t_sec: u32, dst: u32, school: u32, dmg: u64, overkill: u64) -> String {
        let ok = if overkill == 0 {
            "-1".to_string()
        } else {
            overkill.to_string()
        };
        line(
            t_sec,
            &format!(
                "SPELL_DAMAGE,Player-{},nil,0,0,Player-{dst},nil,0,0,123,\"Hit\",{school},{dmg},{dmg},{ok},{school}",
                1 - dst % 2
            ),
        )
    }

    pub fn melee(t_sec: u32, dst: u32) -> String {
        line(
            t_sec,
            &format!(
                "SWING_DAMAGE,Player-{},nil,0,0,Player-{dst},nil,0,0,100,100,-1,1",
                1 - dst % 2
            ),
        )
    }

    pub fn periodic_hit(t_sec: u32, dst: u32, school: u32) -> String {
        line(
            t_sec,
            &format!(
                "SPELL_PERIODIC_DAMAGE,Player-{},nil,0,0,Player-{dst},nil,0,0,123,\"Dot\",{school},100,100,-1,{school}",
                1 - dst % 2
            ),
        )
    }

    pub fn died(t_sec: u32, dst: u32) -> String {
        line(
            t_sec,
            &format!("UNIT_DIED,0,nil,0,0,Player-{dst},nil,0,0,0"),
        )
    }

    /// Standard lethal sequence with prior pressure (t=8, t=10) + death at t=10.
    pub fn kill(dst: u32, school: u32) -> String {
        hit(8, dst, school) + &hit(10, dst, school) + &died(10, dst)
    }

    pub fn cast(t_sec: u32, src: u32, id: u32) -> String {
        cast_on(t_sec, src, src, id, "Spell")
    }

    pub fn cast_on(t_sec: u32, src: u32, dst: u32, id: u32, name: &str) -> String {
        let src_flags = if src == 0 { "0x511" } else { "0x548" };
        line(
            t_sec,
            &format!(
                "SPELL_CAST_SUCCESS,Player-{src},nil,{src_flags},0,Player-{dst},nil,0,0,{id},\"{name}\",1"
            ),
        )
    }

    pub fn cast_start(t_sec: u32, src: u32, dst: u32, id: u32, name: &str) -> String {
        line(
            t_sec,
            &format!(
                "SPELL_CAST_START,Player-{src},nil,0,0,Player-{dst},nil,0,0,{id},\"{name}\",1"
            ),
        )
    }

    pub fn interrupt(
        t_sec: u32,
        src: u32,
        dst: u32,
        id: u32,
        name: &str,
        interrupted_id: u32,
        interrupted_name: &str,
    ) -> String {
        let src_flags = if src == 0 { "0x511" } else { "0x548" };
        line(
            t_sec,
            &format!(
                "SPELL_INTERRUPT,Player-{src},nil,{src_flags},0,Player-{dst},nil,0,0,{id},\"{name}\",1,{interrupted_id},\"{interrupted_name}\",1"
            ),
        )
    }

    pub fn aura_applied(t_sec: u32, src: u32, dst: u32, id: u32, name: &str) -> String {
        line(
            t_sec,
            &format!(
                "SPELL_AURA_APPLIED,Player-{src},nil,0,0,Player-{dst},nil,0,0,{id},\"{name}\",1,DEBUFF"
            ),
        )
    }

    pub fn aura_removed(t_sec: u32, src: u32, dst: u32, id: u32, name: &str) -> String {
        line(
            t_sec,
            &format!(
                "SPELL_AURA_REMOVED,Player-{src},nil,0,0,Player-{dst},nil,0,0,{id},\"{name}\",1,DEBUFF"
            ),
        )
    }

    pub fn pos(t_sec: u32, actor: u32, x: f32, y: f32) -> String {
        line(
            t_sec,
            &format!(
                "SPELL_CAST_SUCCESS,Player-{actor},nil,0,0,Player-{actor},nil,0,0,123,\"Sample\",1,Player-{actor},{}{x},{y}",
                "0,".repeat(13)
            ),
        )
    }

    pub fn end_match(t_sec: u32, winner_team: u32) -> String {
        line(t_sec, &format!("ARENA_MATCH_END,{winner_team},{t_sec},0,0"))
    }

    /// Parse and analyze a single round completely in memory.
    /// Automatically appends `ARENA_MATCH_END` at t=15 s if none is present.
    pub fn run_round(log: &str) -> Round {
        let full = if log.contains("ARENA_MATCH_END") {
            log.to_string()
        } else {
            format!("{log}{}", end_match(15, 0))
        };
        let mut stored = parse::parse_str(&full);
        assert!(
            !stored.is_empty(),
            "expected at least one parsed round for build {SUPPORTED_BUILD}"
        );
        stored.remove(0).round
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_13_classes_and_40_specs_registered_and_match_catalog() {
        assert_eq!(CLASSES.len(), 13);
        let class_ids: BTreeSet<ClassId> = CLASSES.iter().map(|c| c.id).collect();
        assert_eq!(class_ids.len(), 13, "duplicate ClassId in CLASSES");

        let mut seen_specs = BTreeSet::new();
        for cls in CLASSES {
            assert!(!cls.specs.is_empty(), "{} has no specs", cls.name);
            for sp in cls.specs {
                assert_eq!(sp.class, cls.id);
                assert_eq!(sp.class_name, cls.name);
                assert!(
                    seen_specs.insert(sp.id),
                    "duplicate spec id {} ({} {})",
                    sp.id,
                    sp.name,
                    sp.class_name
                );
            }
        }
        assert_eq!(seen_specs.len(), 40, "Retail Midnight must have 40 specs");
        // Explicitly verify Demon Hunter Devourer (1480).
        let dev = spec_def(1480).expect("Demon Hunter Devourer (1480) must be registered");
        assert_eq!((dev.class_name, dev.name), ("Demon Hunter", "Devourer"));

        // Every spec in catalog-v1.json must match the Rust registry exactly.
        assert_eq!(DATA.specs.len(), 40);
        for (&id, [cat_class, cat_name]) in &DATA.specs {
            let s = spec(id);
            assert_eq!(s.class, *cat_class, "class mismatch for spec {id}");
            assert_eq!(s.name, *cat_name, "name mismatch for spec {id}");
        }
    }

    #[test]
    fn spell_and_death_save_invariants_hold() {
        let mut seen_spell_per_spec: BTreeSet<(u32, u32)> = BTreeSet::new();
        for d in all_spells() {
            assert!(d.id > 0, "spell {} has zero id", d.name);
            assert!(!d.name.is_empty(), "spell {} has empty name", d.id);
            if d.category == SpellCategory::Kick {
                assert!(d.range > 0, "kick {} ({}) must set range > 0", d.name, d.id);
            }
            if d.requires == SpellRequires::Entry {
                assert!(
                    !d.entries.is_empty(),
                    "entry-gated spell {} ({}) must list entries",
                    d.name,
                    d.id
                );
            }
            if d.requires == SpellRequires::Gear {
                assert!(
                    !d.items.is_empty(),
                    "gear-gated spell {} ({}) must list items",
                    d.name,
                    d.id
                );
            }
            for &sp in d.specs {
                assert!(
                    spec_def(sp).is_some(),
                    "spell {} ({}) references unknown spec {sp}",
                    d.name,
                    d.id
                );
                assert!(
                    seen_spell_per_spec.insert((sp, d.id)),
                    "duplicate spell id {} for spec {sp}",
                    d.id
                );
            }
        }

        let mut seen_save_per_spec: BTreeSet<(DeathRule, u32, u32)> = BTreeSet::new();
        for s in all_death_saves() {
            assert!(s.id > 0, "death save {} has zero id", s.name);
            assert!(!s.name.is_empty(), "death save {} has empty name", s.id);
            assert!(!s.specs.is_empty(), "death save {} has no specs", s.name);
            if s.rule == DeathRule::D3 {
                assert!(
                    s.range > 0,
                    "D3 external {} ({}) must set range > 0",
                    s.name,
                    s.id
                );
            }
            for &sp in s.specs {
                assert!(
                    spec_def(sp).is_some(),
                    "death save {} ({}) references unknown spec {sp}",
                    s.name,
                    s.id
                );
                assert!(
                    seen_save_per_spec.insert((s.rule, sp, s.id)),
                    "duplicate death save ({:?}, spec {sp}, spell {})",
                    s.rule,
                    s.id
                );
            }
        }
    }

    #[test]
    fn shared_trinkets_and_shadowmeld_apply_to_all_specs() {
        for sp in [
            71, 65, 252, 1480, 64, 267, 256, 1468, 105, 264, 270, 259, 254,
        ] {
            let ids: Vec<u32> = spells_for_spec(sp).map(|d| d.id).collect();
            assert!(ids.contains(&336126), "Medallion missing for spec {sp}");
            assert!(ids.contains(&345228), "Badge missing for spec {sp}");
            assert!(ids.contains(&58984), "Shadowmeld missing for spec {sp}");
        }
    }
}
