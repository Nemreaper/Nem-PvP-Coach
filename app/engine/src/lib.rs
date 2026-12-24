//! Offline arena review. Times are milliseconds from ARENA_MATCH_START.
//! See ENGINE.md for confidence, import and scoring conventions.
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};
mod analyze;
mod classes;
mod death;
pub use death::{DeathFinding, DeathRule, Participant, Side};
mod history;
mod insights;
mod ledger;
mod parse;
mod slips;
pub use history::*;
pub use insights::*;
pub use slips::slip_title;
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
pub const RULE_VERSION: i32 = 6;
/// Bump when spell data or stored finding rules change in a way that keeps stored rounds valid.
/// The window reads the logs it still has again; rounds whose logs are gone stay visible.
pub const DATA_REVISION: u32 = 5;
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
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
    pub bracket: String,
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
}
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct Match {
    pub id: String,
    pub date: String,
    pub bracket: String,
    pub map: String,
    pub own: Spec,
    pub duration_ms: u32,
    pub complete: bool,
    pub result: Outcome,
    pub reason: String,
    pub rounds: Vec<Round>,
    pub findings: Vec<Finding>,
}
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct Kick {
    pub at_ms: u32,
    pub spell: String,
    pub target: Spec,
    pub landed: bool,
    pub reason: String,
    pub precognition: bool,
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
    pub target: Option<Participant>,
    pub fact: String,
    pub tip: String,
}
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct Finding {
    pub round: usize,
    pub at_ms: u32,
    pub fact: String,
    pub confidence: String,
    pub tip: String,
}
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct Report {
    pub matches: Vec<Match>,
    pub records: Records,
    pub files: usize,
    pub warnings: Vec<String>,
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
