//! Offline arena review. Times are milliseconds from ARENA_MATCH_START.
//! See ENGINE.md for confidence, import and scoring conventions.
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};
mod analyze;
mod classes;
pub mod cooldown;
mod death;
pub use death::{DeathFinding, DeathRule, Participant, Side};
mod history;
mod insights;
mod ledger;
pub mod local_replays;
mod parse;
pub mod replay;
mod slips;
mod timeline_data;
pub use history::*;
pub use insights::*;
pub use parse::{parse_start_fields, stamp};
pub use slips::slip_title;
pub use timeline_data::*;
pub const VERIFIED_BUILDS: &[&str] = &["12.1.7"];
#[cfg(test)]
const SUPPORTED_BUILD: &str = VERIFIED_BUILDS[0];

/// True when `build` is in the verified WoW build table for full coaching analysis.
pub fn is_verified_build(build: &str) -> bool {
    VERIFIED_BUILDS.contains(&build)
}

/// Return `(cast_spell_ids, include_pet_casts)` for a tracked spell ID (canonical ID + aliases).
pub fn spell_cast_matcher(spell_id: u32) -> (Vec<u32>, bool) {
    if let Some(d) = classes::find_spell_by_cast(spell_id) {
        let mut ids = Vec::with_capacity(1 + d.cast_aliases.len());
        ids.push(d.id);
        ids.extend_from_slice(d.cast_aliases);
        (ids, d.include_pet_casts)
    } else {
        (vec![spell_id], false)
    }
}
#[cfg(target_os = "macos")]
pub const DEFAULT_LOGS: &str = "/Applications/World of Warcraft/_retail_/Logs";
#[cfg(not(target_os = "macos"))]
pub const DEFAULT_LOGS: &str = r"C:\Program Files (x86)\World of Warcraft\_retail_\Logs";
pub const RULE_VERSION: i32 = 10;
/// Bump when spell data or stored finding rules change in a way that keeps stored rounds valid.
/// The window reads the logs it still has again; rounds whose logs are gone stay visible.
pub const DATA_REVISION: u32 = 5;
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
/// Canonical PvP bracket identity preserving exact legacy wire strings for SQLite compatibility,
/// with a tolerant `Other(String)` fallback for unknown or future stored bracket strings.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Bracket {
    Arena2v2,
    Arena3v3,
    Shuffle,
    Skirmish,
    Blitz,
    Rbg,
    UnratedBg,
    Other(String),
}

impl Default for Bracket {
    fn default() -> Self {
        Self::Other(String::new())
    }
}

impl Bracket {
    /// Parse a bracket wire string or human/log label into its canonical variant,
    /// keeping unrecognized strings verbatim in `Bracket::Other`.
    pub fn parse(s: &str) -> Self {
        match s {
            "2v2" | "2v2 Arena" => Self::Arena2v2,
            "3v3" | "3v3 Arena" => Self::Arena3v3,
            "Shuffle" | "Solo Shuffle" | "Rated Solo Shuffle" => Self::Shuffle,
            "Skirmish" | "Arena Skirmish" => Self::Skirmish,
            "Blitz" | "Battleground Blitz" | "Rated Battleground Blitz" => Self::Blitz,
            "RBG" | "Rated BG" | "Rated Battleground" | "Rated Battlegrounds" => Self::Rbg,
            "Unrated BG"
            | "Unrated Battleground"
            | "Unrated Battlegrounds"
            | "Battleground"
            | "Random Battleground"
            | "Epic Battleground"
            | "BG" => Self::UnratedBg,
            other => Self::Other(other.to_string()),
        }
    }

    /// Parse `ARENA_MATCH_START` bracket label and rated flag (`"0"` = Skirmish).
    /// Returns `None` for unrecognized start-line bracket labels.
    pub fn from_start_fields(label: &str, rated: Option<&str>) -> Option<Self> {
        match label {
            "Rated Solo Shuffle" | "Solo Shuffle" => Some(Self::Shuffle),
            "3v3" if rated != Some("0") => Some(Self::Arena3v3),
            "2v2" if rated != Some("0") => Some(Self::Arena2v2),
            "Skirmish" | "2v2" | "3v3" | "Arena Skirmish" => Some(Self::Skirmish),
            "Battleground Blitz" | "Rated Battleground Blitz" | "Blitz" => Some(Self::Blitz),
            "Rated Battleground" | "Rated Battlegrounds" | "Rated BG" | "RBG" => Some(Self::Rbg),
            "Unrated Battleground"
            | "Unrated Battlegrounds"
            | "Unrated BG"
            | "Battleground"
            | "Random Battleground"
            | "Epic Battleground"
            | "BG" => Some(Self::UnratedBg),
            _ => None,
        }
    }

    /// Canonical wire string serialized to SQLite and CLI JSON.
    pub fn as_str(&self) -> &str {
        match self {
            Self::Arena2v2 => "2v2",
            Self::Arena3v3 => "3v3",
            Self::Shuffle => "Shuffle",
            Self::Skirmish => "Skirmish",
            Self::Blitz => "Blitz",
            Self::Rbg => "RBG",
            Self::UnratedBg => "Unrated BG",
            Self::Other(s) => s.as_str(),
        }
    }

    /// Display label for UI headers and shelves (`Solo Shuffle`, `3v3 Arena`, etc.).
    pub fn display_name(&self) -> String {
        match self {
            Self::Shuffle => "Solo Shuffle".into(),
            Self::Arena2v2 => "2v2 Arena".into(),
            Self::Arena3v3 => "3v3 Arena".into(),
            _ => self.as_str().to_string(),
        }
    }

    /// Human-readable bracket label for exported `match_meta.json`.
    pub fn export_meta_name(&self) -> String {
        match self {
            Self::Rbg => "Rated Battleground".into(),
            Self::Blitz => "Battleground Blitz".into(),
            Self::UnratedBg => "Unrated Battleground".into(),
            Self::Other(s) => {
                let t = s.trim();
                if t.is_empty() {
                    "Unknown".into()
                } else {
                    t.into()
                }
            }
            _ => self.as_str().to_string(),
        }
    }

    #[inline]
    pub const fn is_shuffle(&self) -> bool {
        matches!(self, Self::Shuffle)
    }

    #[inline]
    pub const fn is_rated_arena(&self) -> bool {
        matches!(self, Self::Arena2v2 | Self::Arena3v3)
    }

    #[inline]
    pub const fn is_bg(&self) -> bool {
        matches!(self, Self::Blitz | Self::Rbg | Self::UnratedBg)
    }
}

impl AsRef<str> for Bracket {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl std::fmt::Display for Bracket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl From<&str> for Bracket {
    fn from(s: &str) -> Self {
        Self::parse(s)
    }
}

impl From<String> for Bracket {
    fn from(s: String) -> Self {
        Self::parse(&s)
    }
}

impl PartialEq<str> for Bracket {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl PartialEq<&str> for Bracket {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

impl PartialEq<String> for Bracket {
    fn eq(&self, other: &String) -> bool {
        self.as_str() == other.as_str()
    }
}

impl Serialize for Bracket {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for Bracket {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Ok(Self::parse(&s))
    }
}

#[derive(Default, Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Outcome {
    Win,
    Loss,
    Draw,
    #[default]
    Unknown,
}
#[derive(Default, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spec {
    pub id: u32,
    pub class: String,
    pub name: String,
}
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct Replay {
    pub file: PathBuf,
    pub start: u64,
    pub end: u64,
    pub build: String,
}
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct Round {
    pub id: String,
    pub date: String,
    pub bracket: Bracket,
    pub map: String,
    pub map_id: u32,
    pub duration_ms: u32,
    pub active_ms: u32,
    pub complete: bool,
    pub has_end: bool,
    pub result: Outcome,
    pub reason: String,
    pub own: Spec,
    pub allies: Vec<Spec>,
    pub enemies: Vec<Spec>,
    pub team_mmr: Option<[u32; 2]>,
    pub replay: Replay,
    pub kicks: Vec<Kick>,
    pub possible: Vec<Prompt>,
    pub cooldowns: Vec<Cooldown>,
    pub control: Vec<Control>,
    pub control_ms: u32,
    pub trinkets: Vec<Trinket>,
    pub death: Option<Death>,
    /// Owner first, then allies and opponents. Slots identify duplicate specs within a round.
    #[serde(default)]
    pub death_findings: Vec<DeathFinding>,
    /// Structured owner execution slips (never truncated).
    #[serde(default)]
    pub slips: Vec<Slip>,
    /// Engine `(RULE_VERSION, DATA_REVISION)` that analyzed this round.
    #[serde(default)]
    pub rules: (i32, u32),
    /// Compact 3-card summary findings for card/CLI views.
    pub findings: Vec<Finding>,
    /// Untruncated owner findings persisted for Review counts and Trends insights.
    #[serde(default)]
    pub all_findings: Vec<Finding>,
    /// Compact persisted 4-track timeline summary (`RULE_VERSION >= 8`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeline: Option<TimelineSummary>,
}
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct Match {
    pub id: String,
    pub date: String,
    pub bracket: Bracket,
    pub map: String,
    pub own: Spec,
    pub duration_ms: u32,
    pub complete: bool,
    pub result: Outcome,
    pub reason: String,
    pub rounds: Vec<Round>,
    pub findings: Vec<Finding>,
}
/// Structured interrupt outcome for a `Kick` attempt.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum KickOutcome {
    Interrupted {
        spell: String,
    },
    Late {
        spell: String,
        late_ms: u32,
    },
    StoppedCast {
        spell: String,
        after_ms: Option<u32>,
    },
    CastActiveNoInterrupt {
        spell: String,
        after_ms: u32,
    },
    Immune,
    TeammateFirst,
    Penance,
    ChannelNoInterrupt {
        spell: String,
    },
    NoRecentCast,
    NoInterrupt,
    Unknown,
}

impl KickOutcome {
    /// Canonical `(short_tag, short_summary)` pair matching v0.9.3 display and calibration wording.
    pub fn short_parts(&self) -> (String, String) {
        match self {
            Self::Late { spell, late_ms } => (
                format!("LATE {late_ms}ms"),
                format!("Late {late_ms}ms after {spell}"),
            ),
            Self::Immune => ("IMMUNE".into(), "Target was immune".into()),
            Self::TeammateFirst => ("TEAMMATE FIRST".into(), "A teammate kicked first".into()),
            Self::CastActiveNoInterrupt { spell, .. } => {
                ("NO INTERRUPT".into(), format!("No interrupt on {spell}"))
            }
            Self::StoppedCast {
                spell,
                after_ms: Some(ms),
            } => (
                "NO INTERRUPT".into(),
                format!("No interrupt on a stopped {spell} cast ({ms} ms after start)."),
            ),
            Self::StoppedCast {
                spell,
                after_ms: None,
            } => (
                "NO INTERRUPT".into(),
                format!("No interrupt on a stopped {spell} cast."),
            ),
            Self::NoRecentCast => (
                "NO CAST".into(),
                "Target logged no cast in the prior 5 s".into(),
            ),
            Self::Interrupted { spell } => ("INTERRUPTED".into(), format!("Interrupted {spell}")),
            Self::Penance | Self::ChannelNoInterrupt { .. } | Self::NoInterrupt | Self::Unknown => {
                ("NO INTERRUPT".into(), "No interrupt logged".into())
            }
        }
    }
}

#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct Kick {
    pub at_ms: u32,
    pub spell: String,
    pub target: Spec,
    /// Structured participant target when the kick targeted a roster player.
    /// `None` for non-roster pet/NPC/missing destinations or legacy stored rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_participant: Option<Participant>,
    pub landed: bool,
    pub reason: String,
    pub precognition: bool,
    /// Structured interrupt outcome. Missing on legacy v5/v6 rows before typed outcomes;
    /// call `resolved_outcome()` to read with automatic missing-field fallback.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<KickOutcome>,
}

impl Kick {
    /// Return the typed interrupt outcome, falling back cleanly for legacy stored rows
    /// where `outcome` was absent.
    pub fn resolved_outcome(&self) -> KickOutcome {
        if let Some(o) = &self.outcome {
            return o.clone();
        }
        legacy_kick_outcome(self.landed, &self.reason)
    }

    /// Return the display/tooltip reason, suppressing retired legacy channel-naming strings
    /// (`Omit-ChKick`) even when rendering an un-normalized in-memory `Round`.
    pub fn display_reason(&self) -> &str {
        if analyze::is_deferred_channel_kick(self) {
            if self.precognition {
                "No interrupt logged. The target gained Precognition."
            } else {
                "No interrupt logged."
            }
        } else {
            &self.reason
        }
    }
}

/// Private legacy fallback for stored v5/v6 `Kick` rows written before `Kick.outcome` existed.
fn legacy_kick_outcome(landed: bool, reason: &str) -> KickOutcome {
    if landed {
        let spell = reason
            .strip_prefix("Interrupted ")
            .unwrap_or(reason)
            .split('.')
            .next()
            .unwrap_or("")
            .trim()
            .to_string();
        return KickOutcome::Interrupted { spell };
    }
    if let Some(i) = reason.find("late by ") {
        let late_ms = reason[i + 8..]
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect::<String>()
            .parse::<u32>()
            .unwrap_or(0);
        let spell = reason
            .find("after ")
            .map(|j| {
                reason[j + 6..]
                    .split(" completed")
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_string()
            })
            .unwrap_or_default();
        return KickOutcome::Late { spell, late_ms };
    }
    if reason.starts_with("Immune") {
        return KickOutcome::Immune;
    }
    if reason.starts_with("A teammate") {
        return KickOutcome::TeammateFirst;
    }
    if let Some(rest) = reason.strip_prefix("Kicked after a stopped ") {
        if let Some((spell, tail)) = rest.split_once(" cast (") {
            let after_ms = tail
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect::<String>()
                .parse::<u32>()
                .ok();
            return KickOutcome::StoppedCast {
                spell: spell.to_string(),
                after_ms,
            };
        }
        let spell = rest.split(" cast").next().unwrap_or("").trim().to_string();
        return KickOutcome::StoppedCast {
            spell,
            after_ms: None,
        };
    }
    if let Some(j) = reason.find(" started ") {
        let after_ms = reason[j + 9..]
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect::<String>()
            .parse::<u32>()
            .unwrap_or(0);
        return KickOutcome::CastActiveNoInterrupt {
            spell: reason[..j].to_string(),
            after_ms,
        };
    }
    if reason.contains("unproven") {
        return KickOutcome::Unknown;
    }
    if reason.contains("after Penance began") {
        return KickOutcome::Penance;
    }
    if reason.starts_with("No cast recorded") {
        return KickOutcome::NoRecentCast;
    }
    if reason.starts_with("No interrupt logged. Cause unknown") {
        return KickOutcome::Unknown;
    }
    KickOutcome::NoInterrupt
}
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct Prompt {
    pub at_ms: u32,
    pub enemy: Spec,
    pub spell: String,
    pub distance_yd: f32,
    pub confidence: String,
    pub note: String,
}
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct Cooldown {
    pub id: u32,
    pub spell: String,
    pub category: String,
    pub uses: usize,
    pub first_ms: Option<u32>,
    pub longest_unused_ms: u32,
    pub ready_unused_ms: Option<u32>,
    pub confidence: String,
    pub cd_ms: u32,
    pub charges: u32,
    /// Leaving it unused is normally fine, so it is never a finding.
    #[serde(default)]
    pub situational: bool,
    /// Deduplicated cast timestamps (ms from round start) for Review readiness display.
    #[serde(default)]
    pub cast_times: Vec<u32>,
}
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct Control {
    pub spell: String,
    pub caster_class: String,
    pub at_ms: u32,
    pub duration_ms: u32,
    pub share_pct: f64,
    pub clipped: bool,
}
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct Trinket {
    pub at_ms: u32,
    pub removed: Vec<String>,
}
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct Death {
    pub at_ms: u32,
    pub damage: BTreeMap<String, u64>,
    pub overkill: BTreeMap<String, u64>,
    pub control: Vec<String>,
    pub estimated_ready: Vec<String>,
    /// Whether the owner was the first player death in the round. None on older stored rows.
    #[serde(default)]
    pub first: Option<bool>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Slip {
    pub rule: String,
    pub at_ms: u32,
    pub impact: MistakeImpact,
    pub confidence: String,
    pub spell_id: u32,
    #[serde(default)]
    pub spell_name: String,
    pub target: Option<Participant>,
    pub fact: String,
    pub tip: String,
}
/// Structured classification of a `Finding` stored on a `Round`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FindingKind {
    KickMiss {
        spell: String,
    },
    KickSummary {
        landed: usize,
        total: usize,
    },
    DeathRecap {
        source: String,
        damage: u64,
    },
    DeathSave {
        rule: DeathRule,
        spell: String,
    },
    UnusedCooldown {
        spell_id: u32,
        spell: String,
        seconds: u32,
    },
    TrinketUse {
        followup_cc: bool,
    },
    Slip {
        rule: String,
    },
    Other,
}

#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct Finding {
    pub round: usize,
    pub at_ms: u32,
    pub fact: String,
    pub confidence: String,
    pub tip: String,
    /// Structured finding kind. Missing on legacy v5/v6 rows before typed findings;
    /// resolved via `resolved_kind()` inside the engine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<FindingKind>,
}

impl Finding {
    /// Return the typed finding kind, falling back cleanly when `kind` is absent on legacy rows.
    pub(crate) fn resolved_kind(&self, r: &Round) -> FindingKind {
        if let Some(k) = &self.kind {
            return k.clone();
        }
        legacy_finding_kind(r, self)
    }
}

/// Private legacy fallback for stored v5/v6 `Finding` rows written before `Finding.kind` existed.
fn legacy_finding_kind(r: &Round, f: &Finding) -> FindingKind {
    if let Some(d) = r.death_findings.iter().find(|d| d.finding.fact == f.fact) {
        return FindingKind::DeathSave {
            rule: d.rule,
            spell: d.spell.clone(),
        };
    }
    if let Some(sl) = r.slips.iter().find(|sl| sl.fact == f.fact) {
        return FindingKind::Slip {
            rule: sl.rule.clone(),
        };
    }
    if f.fact.contains(" kicks interrupted a cast") {
        let mut parts = f.fact.split_whitespace();
        let landed = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        let _of = parts.next();
        let total = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        return FindingKind::KickSummary { landed, total };
    }
    if let Some((head, _)) = f
        .fact
        .split_once(" effective damage in the last five seconds.")
    {
        let (source, dmg) = head
            .rsplit_once(" dealt ")
            .map(|(s, n)| (s.to_string(), n.parse::<u64>().unwrap_or(0)))
            .unwrap_or_else(|| (String::new(), 0));
        return FindingKind::DeathRecap {
            source,
            damage: dmg,
        };
    }
    if let Some((spell, rest)) = f
        .fact
        .strip_prefix("No ")
        .and_then(|s| s.split_once(" cast was logged in "))
    {
        let seconds = rest
            .split(' ')
            .next()
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(0);
        let spell_id = r
            .cooldowns
            .iter()
            .find(|c| c.spell == spell)
            .map_or(0, |c| c.id);
        return FindingKind::UnusedCooldown {
            spell_id,
            spell: spell.to_string(),
            seconds,
        };
    }
    if f.fact.contains("Medallion") {
        return FindingKind::TrinketUse {
            followup_cc: !f.tip.is_empty(),
        };
    }
    if let Some(k) = r
        .kicks
        .iter()
        .find(|k| !k.landed && k.at_ms == f.at_ms && f.fact.contains(&k.spell))
    {
        return FindingKind::KickMiss {
            spell: k.spell.clone(),
        };
    }
    FindingKind::Other
}

/// High-level mistake category shared by Review and Trends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MistakeCategory {
    Interrupt,
    Control,
    Survival,
    Trinket,
    Pressure,
}

/// Settings grouping for coachable rules. `Cooldowns` groups `cd.unused` and `cd.shelf`
/// cleanly regardless of each spell's per-ability `MistakeCategory`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RuleGroup {
    Survival,
    Interrupt,
    Control,
    Dispel,
    Cooldowns,
    Trinket,
    Pressure,
}

impl RuleGroup {
    pub const ALL: [Self; 7] = [
        Self::Survival,
        Self::Interrupt,
        Self::Control,
        Self::Dispel,
        Self::Cooldowns,
        Self::Trinket,
        Self::Pressure,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Survival => "Survival",
            Self::Interrupt => "Interrupt",
            Self::Control => "Control",
            Self::Dispel => "Dispel",
            Self::Cooldowns => "Cooldowns",
            Self::Trinket => "Trinket",
            Self::Pressure => "Pressure",
        }
    }
}

/// Descriptor for one user-facing coachable rule in `COACH_RULES`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RuleDescriptor {
    pub slug: &'static str,
    pub group: RuleGroup,
    pub label: &'static str,
    pub summary: &'static str,
    /// True when backed by at least one recorded positive detection in local 12.1.7 owner-POV logs.
    pub live_verified: bool,
}

/// Parent -> child rule splits for one-time mute inheritance and legacy `NotFair` fallback.
pub const RULE_SPLITS: &[(&str, &str)] = &[
    ("brst.evade", "brst.parry"),
    ("clr.linger", "clr.curse"),
    ("clr.slow", "clr.curse_slow"),
    ("clr.haven", "clr.haven_slow"),
];

/// Return the legacy parent slug for a split child rule, if any.
pub fn parent_split_slug(rule: &str) -> Option<&'static str> {
    RULE_SPLITS
        .iter()
        .find_map(|&(parent, child)| (child == rule).then_some(parent))
}

/// Canonical catalog of coachable rule slugs, aligned 1-to-1
/// with `RoundMistake.rule_slug` and `CalibrationEntry.rule`.
pub const COACH_RULES: &[RuleDescriptor] = &[
    // Survival (6)
    RuleDescriptor {
        slug: "death.d1",
        group: RuleGroup::Survival,
        label: "Died with immunity ready",
        summary: "Major immunity was estimated ready when you died.",
        live_verified: true,
    },
    RuleDescriptor {
        slug: "death.d2",
        group: RuleGroup::Survival,
        label: "Died with personal save ready",
        summary: "Personal defensive was estimated ready when you died.",
        live_verified: true,
    },
    RuleDescriptor {
        slug: "death.d3",
        group: RuleGroup::Survival,
        label: "Ally died with external ready",
        summary: "External save was estimated ready when an ally died.",
        live_verified: true,
    },
    RuleDescriptor {
        slug: "sav.redline",
        group: RuleGroup::Survival,
        label: "Stayed low with a save ready",
        summary: "Stayed under 35% health while free with a save estimated ready.",
        live_verified: false,
    },
    RuleDescriptor {
        slug: "sav.double",
        group: RuleGroup::Survival,
        label: "Overlapped two major saves",
        summary: "Two major defensive cooldowns overlapped while healthy.",
        live_verified: true,
    },
    RuleDescriptor {
        slug: "sav.avoid_cc",
        group: RuleGroup::Survival,
        label: "Healer missed self-cast CC stop",
        summary: "Full casted CC landed with ally below 75% HP and avoidance ready.",
        live_verified: false,
    },
    // Interrupt (1)
    RuleDescriptor {
        slug: "kick.miss",
        group: RuleGroup::Interrupt,
        label: "Kick locked nobody out",
        summary: "Kick landed late, gave Precognition, or hit no interruptible cast on target.",
        live_verified: true,
    },
    // Control (5)
    RuleDescriptor {
        slug: "ctl.walled",
        group: RuleGroup::Control,
        label: "Control into DR immunity",
        summary: "Single-target control cast into a DR-immune enemy.",
        live_verified: true,
    },
    RuleDescriptor {
        slug: "ctl.wakeup",
        group: RuleGroup::Control,
        label: "Broke teammate control early",
        summary: "Direct hit ended a teammate's breakable control early.",
        live_verified: true,
    },
    RuleDescriptor {
        slug: "ctl.stacked",
        group: RuleGroup::Control,
        label: "Stacked same-DR control",
        summary: "Control overlapped an active same-DR control too early.",
        live_verified: false,
    },
    RuleDescriptor {
        slug: "ctl.blocked",
        group: RuleGroup::Control,
        label: "Control countered or whiffed",
        summary: "Control hit immunity or Grounding, or point-blank AoE hit nobody.",
        live_verified: true,
    },
    RuleDescriptor {
        slug: "ctl.empty",
        group: RuleGroup::Control,
        label: "Control found no target aura",
        summary: "Targeted control logged no aura or miss event (low confidence).",
        live_verified: true,
    },
    // Dispel (6)
    RuleDescriptor {
        slug: "clr.slow",
        group: RuleGroup::Dispel,
        label: "Slow cleanse on teammate",
        summary: "Removable control was dispelled after 2.5 s+ while free.",
        live_verified: false,
    },
    RuleDescriptor {
        slug: "clr.linger",
        group: RuleGroup::Dispel,
        label: "Teammate left in dispelable CC",
        summary: "Teammate sat in removable control with dispel estimated ready.",
        live_verified: false,
    },
    RuleDescriptor {
        slug: "clr.curse",
        group: RuleGroup::Dispel,
        label: "Skipped decurse",
        summary: "Teammate kept Hex or a relevant curse with decurse ready.",
        live_verified: false,
    },
    RuleDescriptor {
        slug: "clr.curse_slow",
        group: RuleGroup::Dispel,
        label: "Slow decurse",
        summary: "Curse removed after avoidable free delay.",
        live_verified: false,
    },
    RuleDescriptor {
        slug: "clr.haven",
        group: RuleGroup::Dispel,
        label: "Missed Blessing of Sanctuary",
        summary: "Stunned teammate received no Blessing of Sanctuary while ready.",
        live_verified: false,
    },
    RuleDescriptor {
        slug: "clr.haven_slow",
        group: RuleGroup::Dispel,
        label: "Slow Sanctuary",
        summary: "Stunned teammate cleared after 2 s+ free delay.",
        live_verified: false,
    },
    // Cooldowns (2)
    RuleDescriptor {
        slug: "cd.unused",
        group: RuleGroup::Cooldowns,
        label: "Priority cooldown unused",
        summary: "Priority ability was never cast while estimated ready all round.",
        live_verified: true,
    },
    RuleDescriptor {
        slug: "cd.shelf",
        group: RuleGroup::Cooldowns,
        label: "Cooldown left on the shelf",
        summary: "Used ability sat estimated ready for 60 s+ net of control.",
        live_verified: true,
    },
    // Trinket (2)
    RuleDescriptor {
        slug: "trk.calm",
        group: RuleGroup::Trinket,
        label: "Medallion in a quiet moment",
        summary: "Medallion spent while team was healthy with no burst active.",
        live_verified: true,
    },
    RuleDescriptor {
        slug: "trk.held",
        group: RuleGroup::Trinket,
        label: "Held Medallion through fatal CC",
        summary: "Died (or ally died while healing) in hard CC with Medallion and a save ready.",
        live_verified: false,
    },
    // Pressure (7)
    RuleDescriptor {
        slug: "brst.whiff",
        group: RuleGroup::Pressure,
        label: "Offensive ability missed everyone",
        summary: "Targeted or cone offensive cast logged no hit, absorb, or miss.",
        live_verified: false,
    },
    RuleDescriptor {
        slug: "brst.mitigated",
        group: RuleGroup::Pressure,
        label: "Offensive cast into major DR",
        summary: "High-impact attack started into 40%+ damage reduction.",
        live_verified: true,
    },
    RuleDescriptor {
        slug: "brst.sealed",
        group: RuleGroup::Pressure,
        label: "Offensive cooldown into immunity",
        summary: "Major offensive cast into an active damage immunity.",
        live_verified: true,
    },
    RuleDescriptor {
        slug: "brst.bounce",
        group: RuleGroup::Pressure,
        label: "Hard cast reflected",
        summary: "Hard-cast spell reflected into Spell Reflection or Nether Ward.",
        live_verified: false,
    },
    RuleDescriptor {
        slug: "brst.evade",
        group: RuleGroup::Pressure,
        label: "Attacks dodged into Evasion",
        summary: "Physical attacks dodged into Evasion.",
        live_verified: true,
    },
    RuleDescriptor {
        slug: "brst.parry",
        group: RuleGroup::Pressure,
        label: "Melee hits into parry",
        summary: "Melee attacks parried into Die by the Sword.",
        live_verified: true,
    },
    RuleDescriptor {
        slug: "brst.solo",
        group: RuleGroup::Pressure,
        label: "Solo burst into free healer",
        summary: "3v3 major offensive into a free enemy healer with no follow-up.",
        live_verified: true,
    },
];

/// User calibration verdict on a single coaching mistake.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CalibrationVerdict {
    #[default]
    Fair,
    NotFair,
}

/// Calibration record shared between engine mistake filtering and UI `CalibrationStore`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CalibrationRecord {
    pub round_id: String,
    pub at_ms: u32,
    pub rule: String,
    /// Always compares against `RoundMistake.text` / `model::Mistake.text`.
    pub fact: String,
    pub verdict: CalibrationVerdict,
}

/// Local coaching filter controlling muted rules and `NotFair` dismissals across Review and Trends.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MistakeFilter {
    pub muted_rules: BTreeSet<String>,
    /// Full calibration set containing BOTH `Fair` and `NotFair` entries so `stored_triple_count`
    /// matches `CalibrationStore` identically on both sides.
    pub calibration: Vec<CalibrationRecord>,
}

/// Single shared matcher used by both engine filtering and `CalibrationStore` / Review verdict strip.
///
/// Rule 1 (Primary): Exact 4-tuple equality `(round_id, at_ms, rule, text)` always matches.
/// Rule 2 (Fallback): Fires if and only if `stored_triple_count == 1 && current_triple_count == 1`
/// for `(round_id, at_ms, rule)`, where `current_triple_count` is the owner-only pre-exclusion count.
/// Rule 3 (Legacy Split Fallback, C8): If no exact or triple match exists for a split child rule,
/// count ALL stored entries matching `(round_id, at_ms, parent)` before checking the verdict, and
/// inherit only when `current_triple_count == 1`, that parent count is exactly `1`, and that single
/// matching entry has verdict `CalibrationVerdict::NotFair`.
#[allow(clippy::too_many_arguments)]
pub fn match_calibration_index<T>(
    entries: &[T],
    round_id: &str,
    at_ms: u32,
    rule: &str,
    text: &str,
    current_triple_count: usize,
    key_of: impl Fn(&T) -> (&str, u32, &str, &str),
    verdict_of: impl Fn(&T) -> CalibrationVerdict,
) -> Option<usize> {
    if let Some(idx) = entries
        .iter()
        .position(|e| key_of(e) == (round_id, at_ms, rule, text))
    {
        return Some(idx);
    }
    if current_triple_count != 1 {
        return None;
    }
    let mut found: Option<usize> = None;
    let mut same_rule_count = 0usize;
    for (idx, e) in entries.iter().enumerate() {
        let (e_round, e_at, e_rule, _) = key_of(e);
        if e_round == round_id && e_at == at_ms && e_rule == rule {
            same_rule_count += 1;
            found = Some(idx);
        }
    }
    if same_rule_count == 1 {
        return found;
    }
    if same_rule_count > 1 {
        return None;
    }
    if let Some(parent) = parent_split_slug(rule) {
        let mut parent_count = 0usize;
        let mut parent_idx: Option<usize> = None;
        for (idx, e) in entries.iter().enumerate() {
            let (e_round, e_at, e_rule, _) = key_of(e);
            if e_round == round_id && e_at == at_ms && e_rule == parent {
                parent_count += 1;
                parent_idx = Some(idx);
            }
        }
        if parent_count == 1
            && let Some(idx) = parent_idx
            && verdict_of(&entries[idx]) == CalibrationVerdict::NotFair
        {
            return Some(idx);
        }
    }
    None
}

/// Canonical mistake projection produced by `engine::round_mistakes` for both Trends and Review.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoundMistake {
    pub at_ms: u32,
    pub category: MistakeCategory,
    pub impact: MistakeImpact,
    pub rule_slug: String,
    pub spell: Option<String>,
    /// `None` for the owner's own mistakes; `Some(participant)` for lobby teammate/enemy death findings.
    pub actor: Option<Participant>,
    /// Target participant of the mistake when applicable (slips, kicks, and deaths).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<Participant>,
    /// Repeat-habit title used by Trends I2.
    pub kind_title: String,
    /// One factual sentence for Review cards and timeline tooltips.
    pub text: String,
    /// Actionable tip for next match.
    pub tip: String,
    /// Short uppercase tag for the timeline playhead pill.
    pub short_tag: String,
    /// Concise example line used by Trends I2.
    pub example: String,
    /// Confidence label (`"High"`, `"Medium"`, or `"Low"`).
    #[serde(default)]
    pub confidence: String,
    /// True when dismissed locally via `CalibrationVerdict::NotFair`.
    #[serde(default)]
    pub dismissed: bool,
    /// Pre-exclusion, pre-grouping owner-only count of unmuted mistakes sharing `(round_id, at_ms, rule_slug)`.
    /// Always `0` for lobby (`actor.is_some()`) rows.
    #[serde(default)]
    pub triple_count: u32,
    /// Individual unmuted `(rule_slug, fact)` member keys represented by a grouped owner death card.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub member_keys: Vec<(String, String)>,
    /// Regrouped card text for an all-individually-dismissed death group so flipping `Fair`
    /// stores the exact text the re-projected active group will carry (`F1`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grouped_text: Option<String>,
}

/// Structured warning emitted when assembling a `Report` (built at load time, additive to `warnings`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReportWarning {
    SkippedRows {
        count: usize,
    },
    MissingCombatantInfo {
        date: String,
        map: String,
    },
    UnsupportedBuild {
        date: String,
        map: String,
        build: String,
    },
    OlderRulesShown {
        count: usize,
    },
    OlderRulesHidden {
        count: usize,
    },
    SourceError {
        message: String,
    },
}

#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct Report {
    pub matches: Vec<Match>,
    pub records: Records,
    pub files: usize,
    pub warnings: Vec<String>,
    /// Structured warnings built at load alongside `warnings` (additive for CLI JSON output).
    #[serde(default)]
    pub typed_warnings: Vec<ReportWarning>,
    /// Saved rounds currently displayed under an older `RULE_VERSION`.
    #[serde(default)]
    pub older_shown_rounds: usize,
    /// Saved rounds hidden because their `RULE_VERSION` is below `MIN_FALLBACK_VERSION`.
    #[serde(default)]
    pub older_hidden_rounds: usize,
}
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct Records {
    pub overall: Score,
    pub bracket: BTreeMap<String, Score>,
    pub map: BTreeMap<String, Score>,
    pub own_spec: BTreeMap<String, Score>,
    pub enemy_class: BTreeMap<String, Score>,
    pub enemy_spec: BTreeMap<String, Score>,
    pub progress: Vec<Point>,
}
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct Score {
    pub wins: usize,
    pub losses: usize,
    pub draws: usize,
    pub unknown: usize,
    pub n: usize,
    pub win_pct: Option<f64>,
    pub small_sample: bool,
}
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct Point {
    pub id: String,
    pub landed: usize,
    pub attempts: usize,
    pub ready_unused_ms: Option<u64>,
    pub control_ms: u32,
    pub duration_ms: u32,
}
impl Spec {
    pub fn label(&self) -> String {
        format!("{} {}", self.name, self.class)
    }
}
#[derive(Deserialize)]
struct Catalog {
    maps: BTreeMap<u32, String>,
    #[cfg(test)]
    specs: BTreeMap<u32, [String; 2]>,
    control: Vec<u32>,
    #[serde(default)]
    dr_meta: BTreeMap<u32, ledger::DrMeta>,
    immune: Vec<u32>,
    important: Vec<u32>,
    #[serde(default)]
    important_heals: Vec<u32>,
}
static DATA: std::sync::LazyLock<Catalog> =
    std::sync::LazyLock::new(|| serde_json::from_str(include_str!("../catalog-v1.json")).unwrap());
fn spec(id: u32) -> Spec {
    classes::spec(id)
}
