//! Aggregated coaching insights (I1–I6) computed from local combat-log rounds.
use super::*;
use std::borrow::Borrow;

const SEVEN_DAYS_MS: i64 = 7 * 24 * 60 * 60 * 1000;
const CLOCK_SKEW_MS: i64 = 24 * 60 * 60 * 1000;
fn is_i6_core_control(r: &Round, c: &Cooldown) -> bool {
    crate::classes::is_i6_core_control(r.own.id, &r.own.class, &r.own.name, c)
}

/// Time range filter for the Trends / Insights view.
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimeWindow {
    #[default]
    All,
    Last7Days,
}

/// Pointer to one round (and optional moment) for click-through review.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoundRef {
    pub match_id: String,
    pub round: usize,
    pub at_ms: Option<u32>,
}

/// Impact tier for owner actionable mistakes, ordered lowest to highest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum MistakeImpact {
    Opportunity,
    High,
    Critical,
}

impl MistakeImpact {
    pub fn weight(self) -> usize {
        match self {
            MistakeImpact::Opportunity => 1,
            MistakeImpact::High => 2,
            MistakeImpact::Critical => 3,
        }
    }
}

/// One owner actionable mistake extracted from a round, excluding non-mistake summaries.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionableMistake {
    pub at_ms: u32,
    pub kind: String,
    pub impact: MistakeImpact,
    pub example: String,
}

/// I1: Preventable and first deaths.
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct DeathInsight {
    pub scored_rounds: usize,
    pub own_deaths: usize,
    pub first_deaths: usize,
    /// Shown from 10 scored rounds.
    pub first_death_pct: Option<f64>,
    pub first_death_needs_rounds: usize,
    pub preventable_deaths: usize,
    /// Most frequent ready save missed on owner deaths (D1/D2).
    pub top_missed_save: Option<(String, usize)>,
    /// Most frequent top lethal enemy spec across owner deaths.
    pub top_lethal_spec: Option<(String, usize)>,
    pub latest_preventable: Option<RoundRef>,
    pub latest_death: Option<RoundRef>,
}

/// One repeating habit across scored rounds (I2 & Repeat Mistakes sub-tab).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HabitRow {
    pub title: String,
    pub impact: MistakeImpact,
    pub rounds: usize,
    pub occurrences: usize,
    pub matches: usize,
    /// Shown from 10 scored rounds.
    pub round_pct: Option<f64>,
    pub score: usize,
    pub latest_example: String,
    pub latest: RoundRef,
}

/// I2: Fix one thing (top repeat habit).
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct HabitInsight {
    pub scored_rounds: usize,
    #[serde(default)]
    pub unsupported_rounds: usize,
    #[serde(default)]
    pub older_rule_rounds: usize,
    pub distinct_matches: usize,
    /// Highest impact-weighted habit with >= 2 distinct matches and >= 2 occurrences.
    pub top: Option<HabitRow>,
    pub rows: Vec<HabitRow>,
    pub needs_matches: usize,
    pub needs_rounds_for_pct: usize,
}

/// I3 direction across two disjoint windows (>= 15% change).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TrendVerdict {
    Improving,
    Steady,
    Worsening,
}

/// I3: Actionable mistakes per scored round and trend verdict.
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct TrendInsight {
    pub scored_rounds: usize,
    #[serde(default)]
    pub unsupported_rounds: usize,
    #[serde(default)]
    pub older_rule_rounds: usize,
    pub total_mistakes: usize,
    /// Shown from 5 scored rounds.
    pub overall_rate: Option<f64>,
    pub needs_rounds_for_rate: usize,
    /// Shown from 20 scored rounds (two disjoint 10-round windows, or two 10+ round 7-day windows).
    pub verdict: Option<TrendVerdict>,
    pub recent_rate: Option<f64>,
    pub prior_rate: Option<f64>,
    pub recent_rounds: usize,
    pub prior_rounds: usize,
    pub needs_rounds_for_verdict: usize,
    pub window: TimeWindow,
}

/// One enemy spec matchup row (I4 & Matchups sub-tab).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MatchupRow {
    pub spec: String,
    pub class: String,
    pub score: Score,
    pub first_deaths: usize,
    pub needs_rounds_for_pct: usize,
}

/// I4: Toughest matchup by enemy spec.
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct MatchupInsight {
    /// Lowest win-rate enemy spec with >= 5 scored rounds.
    pub toughest: Option<MatchupRow>,
    pub by_spec: Vec<MatchupRow>,
    pub needs_rounds: usize,
}

/// I5: Interrupt discipline.
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct KickInsight {
    /// Uniform kick spell name (e.g. "Counter Shot") when all logged kicks share one.
    pub spell_name: Option<String>,
    pub attempts: usize,
    pub landed: usize,
    pub precog_misses: usize,
    pub rounds_with_kicks: usize,
    #[serde(default)]
    pub older_rule_rounds: usize,
    /// Shown from 5 kick attempts across at least 3 scored rounds.
    pub accuracy_pct: Option<f64>,
    pub needs_attempts: usize,
    pub needs_rounds: usize,
    /// Most frequently late-missed enemy cast (e.g. "Chaos Bolt").
    pub top_late_cast: Option<(String, usize)>,
    /// Low-confidence LoS-uncertain prompts kept strictly out of accuracy math.
    pub possible_count: usize,
    pub latest_miss: Option<RoundRef>,
}

/// I6: Control cooldown readiness and Medallion tempo.
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct TempoInsight {
    pub valid_rounds: usize,
    pub unsupported_rounds: usize,
    #[serde(default)]
    pub older_rule_rounds: usize,
    pub needs_rounds: usize,
    /// Average % of active combat time core control spells sit ready unused (from 5 valid 12.1.7 rounds).
    pub avg_control_ready_pct: Option<f64>,
    /// Single most-held core control spell and its average ready-unused %.
    pub most_held_spell: Option<(String, f64)>,
    pub medallion_uses: usize,
    /// Count of Medallion casts followed by new crowd control within 6 seconds.
    pub medallion_cc_within_6s: usize,
    pub latest_trinket_cc: Option<RoundRef>,
}

/// R24 (`shf.again`): same Tier 1 execution slip repeating across rounds of one Shuffle lobby.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShuffleRepeat {
    pub match_id: String,
    pub map: String,
    pub rule: String,
    pub title: String,
    pub rounds_hit: usize,
    pub total_rounds: usize,
    pub consecutive_end: bool,
    pub latest: RoundRef,
}

/// Full Insights summary for a filtered match set.
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct Insights {
    pub record: Score,
    pub scored_rounds: usize,
    pub matches_count: usize,
    pub deaths: DeathInsight,
    pub habits: HabitInsight,
    pub trend: TrendInsight,
    pub matchups: MatchupInsight,
    pub kicks: KickInsight,
    pub tempo: TempoInsight,
    #[serde(default)]
    pub shuffle_repeats: Vec<ShuffleRepeat>,
}

/// Parse a combat log timestamp string (`M/D/YYYY HH:MM:SS.fff-H`) into UTC epoch ms.
pub fn parse_timestamp_ms(date: &str) -> Option<i64> {
    parse::stamp(date)
}

/// Whether a round counts as a scored round (completed with a Win, Loss, or Draw).
pub fn is_scored_round(r: &Round) -> bool {
    r.complete && matches!(r.result, Outcome::Win | Outcome::Loss | Outcome::Draw)
}

/// Whether the local player was the first player to die in this round.
pub fn own_died_first(r: &Round) -> bool {
    let Some(death) = &r.death else {
        return false;
    };
    if r.bracket.is_shuffle() {
        return true;
    }
    if let Some(first) = death.first {
        return first;
    }
    !r.death_findings
        .iter()
        .any(|d| d.victim.side != Side::Owner && d.finding.at_ms < death.at_ms)
}

/// Filter matches by own spec, bracket, and time window. Returns original indices and refs.
/// Accepts owned slices (`&[Match]`) or borrowed reference slices (`&[&Match]`).
pub fn filter_matches<'a, M: Borrow<Match>>(
    matches: &'a [M],
    spec: Option<&str>,
    bracket: Option<&str>,
    window: TimeWindow,
    now_ms: i64,
) -> Vec<(usize, &'a Match)> {
    let cutoff = now_ms - SEVEN_DAYS_MS;
    let upper = now_ms + CLOCK_SKEW_MS;
    matches
        .iter()
        .enumerate()
        .filter_map(|(i, m)| {
            let m = m.borrow();
            let keep = spec.is_none_or(|s| m.own.label() == s)
                && bracket.is_none_or(|b| m.bracket == b)
                && match window {
                    TimeWindow::All => true,
                    TimeWindow::Last7Days => {
                        parse_timestamp_ms(&m.date).is_some_and(|ts| ts >= cutoff && ts <= upper)
                    }
                };
            keep.then_some((i, m))
        })
        .collect()
}

fn norm_confidence(c: &str) -> String {
    if c.trim().is_empty() {
        "Medium".into()
    } else {
        c.to_string()
    }
}

fn death_rule_slug(rule: DeathRule) -> &'static str {
    match rule {
        DeathRule::D1 => "death.d1",
        DeathRule::D2 => "death.d2",
        DeathRule::D3 => "death.d3",
    }
}

fn resolve_cooldown_category(
    r: &Round,
    spell_id: u32,
    spell_name: Option<&str>,
) -> MistakeCategory {
    if let Some(cd) = r.cooldowns.iter().find(|c| {
        (spell_id != 0 && c.id == spell_id) || spell_name.is_some_and(|name| c.spell == name)
    }) {
        return match cd.category.as_str() {
            "offense" => MistakeCategory::Pressure,
            "defense" => MistakeCategory::Survival,
            "trinket" => MistakeCategory::Trinket,
            "kick" => MistakeCategory::Interrupt,
            _ => MistakeCategory::Control,
        };
    }
    let def = if spell_id != 0 {
        classes::find_spell_by_cast(spell_id)
    } else {
        None
    }
    .or_else(|| spell_name.and_then(|name| classes::all_spells().iter().find(|d| d.name == name)));
    if let Some(def) = def {
        return match def.category {
            classes::SpellCategory::Offense => MistakeCategory::Pressure,
            classes::SpellCategory::Defense => MistakeCategory::Survival,
            classes::SpellCategory::Trinket => MistakeCategory::Trinket,
            classes::SpellCategory::Kick => MistakeCategory::Interrupt,
            classes::SpellCategory::Control | classes::SpellCategory::Mobility => {
                MistakeCategory::Control
            }
        };
    }
    MistakeCategory::Control
}

fn death_save_rank_key(
    d: &DeathFinding,
) -> (
    bool,
    DeathRule,
    std::cmp::Reverse<u64>,
    std::cmp::Reverse<u32>,
    u32,
) {
    let is_low = d.finding.confidence.eq_ignore_ascii_case("low");
    let (reduction, cd_ms) = classes::all_death_saves()
        .iter()
        .find(|s| s.id == d.spell_id && s.rule == d.rule)
        .map_or((0, 0), |s| (s.reduction, s.cd_ms));
    (
        is_low,
        d.rule,
        std::cmp::Reverse(reduction),
        std::cmp::Reverse(cd_ms),
        d.spell_id,
    )
}

fn calibration_key(rec: &CalibrationRecord) -> (&str, u32, &str, &str) {
    (&rec.round_id, rec.at_ms, &rec.rule, &rec.fact)
}

fn is_exact_not_fair(
    filter: &MistakeFilter,
    round_id: &str,
    at_ms: u32,
    rule: &str,
    fact: &str,
) -> bool {
    filter.calibration.iter().any(|rec| {
        rec.verdict == CalibrationVerdict::NotFair
            && calibration_key(rec) == (round_id, at_ms, rule, fact)
    })
}

fn is_dismissed_by_matcher(
    filter: &MistakeFilter,
    round_id: &str,
    at_ms: u32,
    rule: &str,
    text: &str,
    triple_count: usize,
) -> bool {
    match_calibration_index(
        &filter.calibration,
        round_id,
        at_ms,
        rule,
        text,
        triple_count,
        calibration_key,
        |rec| rec.verdict,
    )
    .is_some_and(|idx| filter.calibration[idx].verdict == CalibrationVerdict::NotFair)
}

fn missed_kick_round_mistake(k: &Kick, tip: String, confidence: &str) -> RoundMistake {
    let outcome = k.resolved_outcome();
    let (mut tag, short) = outcome.short_parts();
    if k.precognition {
        tag.push_str(" · PRECOG");
    }
    let kind_title = match &outcome {
        KickOutcome::Late { .. } => "Kick after the cast finished".to_string(),
        _ if k.precognition => "Kick that gave Precognition".to_string(),
        _ => "Kick that stopped nothing".to_string(),
    };
    let impact = if k.precognition {
        MistakeImpact::High
    } else {
        MistakeImpact::Opportunity
    };
    let (text, example) = match &outcome {
        KickOutcome::Late { spell, late_ms } => {
            let what = if spell.is_empty() {
                "the cast"
            } else {
                spell.as_str()
            };
            let precog = if k.precognition {
                ", giving Precognition"
            } else {
                ""
            };
            let s = format!(
                "{} hit {late_ms} ms after {what} finished{precog}.",
                k.spell
            );
            (s.clone(), s)
        }
        _ if k.precognition => (
            format!("{}: {short}, giving Precognition.", k.spell),
            format!("{} missed and gave Precognition.", k.spell),
        ),
        _ => (
            format!("{}: {short}.", k.spell),
            format!("{}: {}", k.spell, k.display_reason()),
        ),
    };
    let tip = if tip.trim().is_empty()
        || crate::analyze::has_deferred_channel_text(&tip)
        || (k.precognition
            && matches!(
                outcome,
                KickOutcome::Penance | KickOutcome::ChannelNoInterrupt { .. }
            )) {
        crate::analyze::kick_tip(k)
    } else {
        tip
    };
    RoundMistake {
        at_ms: k.at_ms,
        category: MistakeCategory::Interrupt,
        impact,
        rule_slug: "kick.miss".into(),
        spell: Some(k.spell.clone()),
        actor: None,
        target: k.target_participant.clone(),
        kind_title,
        text,
        tip,
        short_tag: tag,
        example,
        confidence: norm_confidence(confidence),
        dismissed: false,
        triple_count: 0,
        member_keys: Vec::new(),
        grouped_text: None,
    }
}

fn death_round_mistake(d: &DeathFinding, include_actor: bool) -> RoundMistake {
    let kind_title = if d.victim.side == Side::Owner {
        format!("Died with {} ready", d.spell)
    } else {
        format!("Ally died with {} ready", d.spell)
    };
    let tip = if d.finding.tip.trim().is_empty() {
        format!(
            "{} was estimated ready before {} -> trade {} earlier when enemy burst starts.",
            d.spell, d.lethal_source, d.spell
        )
    } else {
        d.finding.tip.clone()
    };
    RoundMistake {
        at_ms: d.finding.at_ms,
        category: MistakeCategory::Survival,
        impact: MistakeImpact::Critical,
        rule_slug: death_rule_slug(d.rule).into(),
        spell: Some(d.spell.clone()),
        actor: include_actor.then(|| d.actor.clone()),
        target: Some(d.victim.clone()),
        kind_title,
        text: d.finding.fact.clone(),
        tip,
        short_tag: format!("{} READY", d.spell.to_uppercase()),
        example: d.finding.fact.clone(),
        confidence: norm_confidence(&d.finding.confidence),
        dismissed: false,
        triple_count: 0,
        member_keys: Vec::new(),
        grouped_text: None,
    }
}

fn append_extra_ready_saves(m: &mut RoundMistake, primary: &DeathFinding, saves: &[&DeathFinding]) {
    if saves.len() < 2 {
        return;
    }
    let mut extra_names: Vec<&str> = Vec::new();
    for df in &saves[1..] {
        if df.spell != primary.spell && !extra_names.contains(&df.spell.as_str()) {
            extra_names.push(df.spell.as_str());
        }
    }
    if !extra_names.is_empty() {
        let suffix = format!(" (also estimated ready: {})", extra_names.join(", "));
        m.text.push_str(&suffix);
        m.example.push_str(&suffix);
    }
}

fn resolve_slip_spell_name(r: &Round, sl: &Slip) -> Option<String> {
    if !sl.spell_name.is_empty() {
        return Some(sl.spell_name.clone());
    }
    if sl.spell_id == 0 {
        return None;
    }
    if let Some(cd) = r.cooldowns.iter().find(|c| c.id == sl.spell_id) {
        return Some(cd.spell.clone());
    }
    if let Some(d) = classes::find_spell_by_cast(sl.spell_id) {
        return Some(d.name.to_string());
    }
    if let Some(d) = classes::all_death_saves()
        .iter()
        .find(|d| d.matches_cast(sl.spell_id) || d.matches_aura(sl.spell_id))
    {
        return Some(d.name.to_string());
    }
    if let Some(name) = slips::known_spell_name(sl.spell_id) {
        return Some(name.to_string());
    }
    None
}

fn slip_round_mistake(r: &Round, sl: &Slip) -> RoundMistake {
    let category = if sl.rule == "cd.shelf" {
        resolve_cooldown_category(r, sl.spell_id, None)
    } else if sl.rule.starts_with("ctl.") || sl.rule.starts_with("clr.") {
        MistakeCategory::Control
    } else if sl.rule.starts_with("trk.") {
        MistakeCategory::Trinket
    } else if sl.rule.starts_with("sav.") {
        MistakeCategory::Survival
    } else {
        MistakeCategory::Pressure
    };
    let short_tag = match sl.rule.as_str() {
        "ctl.walled" => "WALLED",
        "ctl.wakeup" => "WOKE CC",
        "ctl.stacked" => "STACKED",
        "ctl.blocked" => {
            if sl.impact == MistakeImpact::Opportunity && sl.confidence.eq_ignore_ascii_case("low")
            {
                "CC COUNTERED"
            } else {
                "CC BLOCKED"
            }
        }
        "ctl.empty" => "EMPTY CC",
        "trk.calm" => "CALM TRINKET",
        "trk.held" => "HELD TRINKET",
        "clr.linger" => "NO CLEANSE",
        "clr.slow" => "SLOW CLEANSE",
        "clr.curse" => "NO DECURSE",
        "clr.curse_slow" => "SLOW DECURSE",
        "clr.haven" => "SANCTUARY",
        "clr.haven_slow" => "LATE SANCTUARY",
        "sav.redline" => "LOW HP SAVE",
        "sav.double" => "DOUBLE SAVE",
        "sav.avoid_cc" => "AVOID CC",
        "cd.shelf" => "SHELVED CD",
        "brst.whiff" => "WHIFFED",
        "brst.mitigated" => "INTO DR",
        "brst.sealed" => "SEALED",
        "brst.bounce" => "REFLECTED",
        "brst.evade" => "DODGED",
        "brst.parry" => "PARRIED",
        "brst.solo" => "SOLO BURST",
        _ => "SLIP",
    };
    let kind_title = slip_title(&sl.rule)
        .map(str::to_string)
        .unwrap_or_else(|| sl.rule.clone());
    let tip = if sl.tip.trim().is_empty() {
        format!("{kind_title} -> review this exchange and adjust your next trade.")
    } else {
        sl.tip.clone()
    };
    RoundMistake {
        at_ms: sl.at_ms,
        category,
        impact: sl.impact,
        rule_slug: sl.rule.clone(),
        spell: resolve_slip_spell_name(r, sl),
        actor: None,
        target: sl.target.clone(),
        kind_title,
        text: sl.fact.clone(),
        tip,
        short_tag: short_tag.into(),
        example: sl.fact.clone(),
        confidence: norm_confidence(&sl.confidence),
        dismissed: false,
        triple_count: 0,
        member_keys: Vec::new(),
        grouped_text: None,
    }
}

type DeathGroupKey = (Side, usize, Side, usize, u32);

/// Project unmuted owner death groups (with active saves per group) and non-death owner mistakes
/// using pre-exclusion, pre-grouping owner-only `triple_count`.
fn project_owner_mistakes<'a>(
    r: &'a Round,
    filter: &MistakeFilter,
) -> (
    Vec<(RoundMistake, Vec<&'a DeathFinding>)>,
    Vec<RoundMistake>,
) {
    if r.bracket.is_bg() {
        return (Vec::new(), Vec::new());
    }

    // 1. Collect unmuted owner death findings (pre-exclusion, pre-grouping).
    let unmuted_owner_deaths: Vec<&'a DeathFinding> = r
        .death_findings
        .iter()
        .filter(|d| {
            d.actor.side == Side::Owner && !filter.muted_rules.contains(death_rule_slug(d.rule))
        })
        .collect();

    // 2. Collect unmuted non-death owner mistake candidates (pre-dismissal).
    let mut non_death: Vec<RoundMistake> = Vec::new();
    let mut emitted_kicks = vec![false; r.kicks.len()];
    let findings_src = if !r.all_findings.is_empty() {
        &r.all_findings
    } else {
        &r.findings
    };
    for f in findings_src {
        match f.resolved_kind(r) {
            FindingKind::DeathSave { .. }
            | FindingKind::Slip { .. }
            | FindingKind::KickSummary { .. }
            | FindingKind::DeathRecap { .. }
            | FindingKind::TrinketUse { .. } => continue,
            FindingKind::UnusedCooldown {
                spell_id,
                spell,
                seconds,
            } => {
                if filter.muted_rules.contains("cd.unused") {
                    continue;
                }
                let text = format!("{spell} was never cast in {seconds} s of combat.");
                let category = resolve_cooldown_category(r, spell_id, Some(&spell));
                let tip = if f.tip.trim().is_empty() {
                    format!(
                        "{spell} was estimated ready with no casts in {seconds} s (dynamic CDR not modeled) -> look for an earlier opening to spend it."
                    )
                } else {
                    f.tip.clone()
                };
                non_death.push(RoundMistake {
                    at_ms: f.at_ms,
                    category,
                    impact: MistakeImpact::Opportunity,
                    rule_slug: "cd.unused".into(),
                    spell: Some(spell.clone()),
                    actor: None,
                    target: None,
                    kind_title: format!("{spell} unused"),
                    text: text.clone(),
                    tip,
                    short_tag: format!("{} UNUSED", spell.to_uppercase()),
                    example: text,
                    confidence: norm_confidence(&f.confidence),
                    dismissed: false,
                    triple_count: 0,
                    member_keys: Vec::new(),
                    grouped_text: None,
                });
            }
            FindingKind::KickMiss { spell } => {
                if let Some((ki, k)) = r.kicks.iter().enumerate().find(|(ki, k)| {
                    !emitted_kicks[*ki] && !k.landed && k.at_ms == f.at_ms && k.spell == spell
                }) {
                    emitted_kicks[ki] = true;
                    if filter.muted_rules.contains("kick.miss") {
                        continue;
                    }
                    let outcome = k.resolved_outcome();
                    if matches!(
                        outcome,
                        KickOutcome::Immune | KickOutcome::TeammateFirst | KickOutcome::Unknown
                    ) {
                        continue;
                    }
                    let deferred_channel = crate::analyze::is_deferred_channel_kick(k)
                        || crate::analyze::has_deferred_channel_text(&f.tip)
                        || crate::analyze::has_deferred_channel_text(&f.fact);
                    if deferred_channel {
                        if !k.precognition {
                            continue;
                        }
                        let mut nk = k.clone();
                        nk.outcome = Some(KickOutcome::NoInterrupt);
                        nk.reason = "No interrupt logged. The target gained Precognition.".into();
                        non_death.push(missed_kick_round_mistake(
                            &nk,
                            String::new(),
                            &f.confidence,
                        ));
                        continue;
                    }
                    let conf = if matches!(outcome, KickOutcome::CastActiveNoInterrupt { .. }) {
                        "Low"
                    } else {
                        &f.confidence
                    };
                    non_death.push(missed_kick_round_mistake(k, f.tip.clone(), conf));
                }
            }
            FindingKind::Other => {
                if filter.muted_rules.contains("other")
                    || crate::analyze::is_retired_untyped_finding(f)
                {
                    continue;
                }
                let tip = if f.tip.trim().is_empty() {
                    "Review this moment on the timeline -> adjust your positioning or cooldown trade next round."
                        .into()
                } else {
                    f.tip.clone()
                };
                non_death.push(RoundMistake {
                    at_ms: f.at_ms,
                    category: MistakeCategory::Pressure,
                    impact: MistakeImpact::Opportunity,
                    rule_slug: "other".into(),
                    spell: None,
                    actor: None,
                    target: None,
                    kind_title: "Other".into(),
                    text: f.fact.clone(),
                    tip,
                    short_tag: String::new(),
                    example: f.fact.clone(),
                    confidence: norm_confidence(&f.confidence),
                    dismissed: false,
                    triple_count: 0,
                    member_keys: Vec::new(),
                    grouped_text: None,
                });
            }
        }
    }
    if !filter.muted_rules.contains("kick.miss") {
        // Director D3: promote every provable no-lockout kick regardless of overall kick accuracy.
        // Keep Unknown, Immune, and TeammateFirst strictly excluded, and r.possible separate.
        for (ki, k) in r.kicks.iter().enumerate() {
            if k.landed || emitted_kicks[ki] {
                continue;
            }
            let outcome = k.resolved_outcome();
            if matches!(
                outcome,
                KickOutcome::Immune | KickOutcome::TeammateFirst | KickOutcome::Unknown
            ) {
                continue;
            }
            if crate::analyze::is_deferred_channel_kick(k) {
                if k.precognition {
                    let mut nk = k.clone();
                    nk.outcome = Some(KickOutcome::NoInterrupt);
                    nk.reason = "No interrupt logged. The target gained Precognition.".into();
                    non_death.push(missed_kick_round_mistake(&nk, String::new(), "Medium"));
                }
                continue;
            }
            let promote = matches!(
                outcome,
                KickOutcome::Late { .. }
                    | KickOutcome::StoppedCast { .. }
                    | KickOutcome::CastActiveNoInterrupt { .. }
                    | KickOutcome::NoRecentCast
            ) || (matches!(outcome, KickOutcome::NoInterrupt) && k.precognition);
            if promote {
                let conf = if matches!(outcome, KickOutcome::CastActiveNoInterrupt { .. }) {
                    "Low"
                } else {
                    "Medium"
                };
                non_death.push(missed_kick_round_mistake(k, String::new(), conf));
            }
        }
    }
    for sl in &r.slips {
        if filter.muted_rules.contains(&sl.rule)
            || !crate::analyze::is_supported_blocked_control_slip(sl)
        {
            continue;
        }
        non_death.push(slip_round_mistake(r, sl));
    }

    // 3. Compute owner-only pre-exclusion, pre-grouping, pre-merge triple_count per (at_ms, rule_slug).
    let mut triple_counts: BTreeMap<(u32, String), u32> = BTreeMap::new();
    for d in &unmuted_owner_deaths {
        *triple_counts
            .entry((d.finding.at_ms, death_rule_slug(d.rule).to_string()))
            .or_default() += 1;
    }
    for m in &non_death {
        *triple_counts
            .entry((m.at_ms, m.rule_slug.clone()))
            .or_default() += 1;
    }

    // 4. Group unmuted owner death findings per (actor.side, actor.slot, victim.side, victim.slot, at_ms).
    let mut death_groups_map: BTreeMap<DeathGroupKey, Vec<&'a DeathFinding>> = BTreeMap::new();
    let mut group_order: Vec<DeathGroupKey> = Vec::new();
    for d in unmuted_owner_deaths {
        let key = (
            d.actor.side,
            d.actor.slot,
            d.victim.side,
            d.victim.slot,
            d.finding.at_ms,
        );
        if !death_groups_map.contains_key(&key) {
            group_order.push(key);
        }
        death_groups_map.entry(key).or_default().push(d);
    }

    let mut death_groups: Vec<(RoundMistake, Vec<&'a DeathFinding>)> =
        Vec::with_capacity(group_order.len());
    for key in group_order {
        let mut saves = death_groups_map.remove(&key).unwrap_or_default();
        saves.sort_by_key(|d| death_save_rank_key(d));
        let active_saves: Vec<&'a DeathFinding> = saves
            .iter()
            .copied()
            .filter(|d| {
                !is_exact_not_fair(
                    filter,
                    &r.id,
                    d.finding.at_ms,
                    death_rule_slug(d.rule),
                    &d.finding.fact,
                )
            })
            .collect();
        if active_saves.is_empty() {
            // All unmuted saves in the group were individually dismissed: project single top-ranked card
            // with `dismissed = true`, pre-exclusion `triple_count`, all member_keys for 1-click restore,
            // and `grouped_text` carrying the regrouped text for an accurate `Fair` flip (`F1`).
            let primary = saves[0];
            let mut m = death_round_mistake(primary, false);
            let mut restored_preview = m.clone();
            append_extra_ready_saves(&mut restored_preview, primary, &saves);
            m.grouped_text = Some(restored_preview.text);
            m.dismissed = true;
            m.triple_count = *triple_counts
                .get(&(m.at_ms, m.rule_slug.clone()))
                .unwrap_or(&0);
            m.member_keys = saves
                .iter()
                .map(|d| (death_rule_slug(d.rule).to_string(), d.finding.fact.clone()))
                .collect();
            death_groups.push((m, Vec::new()));
        } else {
            let primary = active_saves[0];
            let mut m = death_round_mistake(primary, false);
            append_extra_ready_saves(&mut m, primary, &active_saves);
            m.triple_count = *triple_counts
                .get(&(m.at_ms, m.rule_slug.clone()))
                .unwrap_or(&0);
            m.member_keys = active_saves
                .iter()
                .map(|d| (death_rule_slug(d.rule).to_string(), d.finding.fact.clone()))
                .collect();
            m.dismissed = is_dismissed_by_matcher(
                filter,
                &r.id,
                m.at_ms,
                &m.rule_slug,
                &m.text,
                m.triple_count as usize,
            );
            let live = if m.dismissed {
                Vec::new()
            } else {
                active_saves
            };
            death_groups.push((m, live));
        }
    }

    // 5. Populate triple_count & dismissed independently on all non-death owner candidates.
    for m in &mut non_death {
        m.triple_count = *triple_counts
            .get(&(m.at_ms, m.rule_slug.clone()))
            .unwrap_or(&0);
        m.dismissed = is_dismissed_by_matcher(
            filter,
            &r.id,
            m.at_ms,
            &m.rule_slug,
            &m.text,
            m.triple_count as usize,
        );
    }

    (death_groups, non_death)
}

/// Canonical mistake projection for one round including locally dismissed owner rows
/// (`dismissed = true`), with `filter.muted_rules` excluded and post-mute death grouping.
pub fn round_mistakes_with_dismissed(
    r: &Round,
    include_lobby: bool,
    filter: &MistakeFilter,
) -> Vec<RoundMistake> {
    if r.bracket.is_bg() {
        return Vec::new();
    }
    let (death_groups, non_death) = project_owner_mistakes(r, filter);
    let mut out: Vec<RoundMistake> = death_groups.into_iter().map(|(m, _)| m).collect();
    out.extend(non_death);

    if include_lobby {
        let mut lobby_map: BTreeMap<DeathGroupKey, Vec<&DeathFinding>> = BTreeMap::new();
        let mut lobby_order: Vec<DeathGroupKey> = Vec::new();
        for d in r.death_findings.iter().filter(|d| {
            d.actor.side != Side::Owner && !filter.muted_rules.contains(death_rule_slug(d.rule))
        }) {
            let key = (
                d.actor.side,
                d.actor.slot,
                d.victim.side,
                d.victim.slot,
                d.finding.at_ms,
            );
            if !lobby_map.contains_key(&key) {
                lobby_order.push(key);
            }
            lobby_map.entry(key).or_default().push(d);
        }
        for key in lobby_order {
            let mut saves = lobby_map.remove(&key).unwrap_or_default();
            saves.sort_by_key(|d| death_save_rank_key(d));
            let primary = saves[0];
            let mut m = death_round_mistake(primary, true);
            append_extra_ready_saves(&mut m, primary, &saves);
            m.triple_count = 0;
            m.dismissed = false;
            out.push(m);
        }
    }
    out
}

/// Active (unmuted, undismissed) mistake projection for one round.
pub fn round_mistakes_filtered(
    r: &Round,
    include_lobby: bool,
    filter: &MistakeFilter,
) -> Vec<RoundMistake> {
    round_mistakes_with_dismissed(r, include_lobby, filter)
        .into_iter()
        .filter(|m| !m.dismissed)
        .collect()
}

/// Canonical mistake projection for one round, used identically by both Trends and Review.
/// Owner death findings come first, followed by other owner findings, missed kicks, and
/// execution slips. When `include_lobby` is true, teammate and enemy death findings are appended.
pub fn round_mistakes(r: &Round, include_lobby: bool) -> Vec<RoundMistake> {
    round_mistakes_filtered(r, include_lobby, &MistakeFilter::default())
}

/// Extract owner actionable mistakes for one round, backed directly by `round_mistakes(r, false)`.
pub fn actionable_mistakes(r: &Round) -> Vec<ActionableMistake> {
    round_mistakes(r, false)
        .into_iter()
        .map(|m| ActionableMistake {
            at_ms: m.at_ms,
            kind: m.kind_title,
            impact: m.impact,
            example: m.example,
        })
        .collect()
}

/// Whether a round was analyzed with the current `(RULE_VERSION, DATA_REVISION)`
/// (or is an unstamped synthetic test round with `(0, 0)`).
pub fn is_current_rules(r: &Round) -> bool {
    r.rules == (0, 0) || r.rules == (RULE_VERSION, DATA_REVISION)
}

fn has_current_rules(r: &Round) -> bool {
    is_current_rules(r)
}

fn is_tier1_slip(rule: &str) -> bool {
    matches!(
        rule,
        "ctl.walled" | "ctl.wakeup" | "brst.sealed" | "brst.bounce"
    )
}

fn lethal_enemy_spec(r: &Round, d: &Death) -> Option<(String, u64)> {
    let mut best: Option<(String, u64)> = None;
    for (source, &raw) in &d.damage {
        let eff = raw.saturating_sub(*d.overkill.get(source).unwrap_or(&0));
        if eff == 0 {
            continue;
        }
        let who = source.split(" · ").next().unwrap_or(source).trim();
        if who.is_empty() || who.ends_with(" Unknown") {
            continue;
        }
        // Prefer confirmed enemy specs when present.
        let is_enemy = r.enemies.is_empty() || r.enemies.iter().any(|e| e.label() == who);
        if !is_enemy {
            continue;
        }
        if best.as_ref().is_none_or(|(_, b)| eff > *b) {
            best = Some((who.to_string(), eff));
        }
    }
    best
}

fn compute_verdict(recent_rate: f64, prior_rate: f64) -> TrendVerdict {
    if prior_rate == 0.0 {
        if recent_rate == 0.0 {
            TrendVerdict::Steady
        } else {
            TrendVerdict::Worsening
        }
    } else {
        let change = (recent_rate - prior_rate) / prior_rate;
        if change <= -0.15 {
            TrendVerdict::Improving
        } else if change >= 0.15 {
            TrendVerdict::Worsening
        } else {
            TrendVerdict::Steady
        }
    }
}

/// Compute all six coaching insights (I1–I6) over the report's matches with the active filters.
/// Passing the full match slice lets `Last7Days` compare against the prior 7-day window for I3.
/// Accepts owned slices (`&[Match]`) or borrowed reference slices (`&[&Match]`).
pub fn insights<M: Borrow<Match>>(
    all_matches: &[M],
    spec: Option<&str>,
    bracket: Option<&str>,
    window: TimeWindow,
    now_ms: i64,
) -> Insights {
    insights_filtered(
        all_matches,
        spec,
        bracket,
        window,
        now_ms,
        &MistakeFilter::default(),
    )
}

/// Compute all six coaching insights (I1–I6) with local rule muting and `NotFair` dismissals applied.
/// Excludes Battleground brackets (`ADR-0002`), muted rules, and dismissed owner mistakes from I1
/// preventable/top_missed_save, I2, I3, and `shf.again`, while keeping I4, I5, I6, and raw `own_deaths` intact.
pub fn insights_filtered<M: Borrow<Match>>(
    all_matches: &[M],
    spec: Option<&str>,
    bracket: Option<&str>,
    window: TimeWindow,
    now_ms: i64,
    filter: &MistakeFilter,
) -> Insights {
    let filtered: Vec<(usize, &Match)> = filter_matches(all_matches, spec, bracket, window, now_ms)
        .into_iter()
        .filter(|(_, m)| !m.bracket.is_bg())
        .collect();
    let filtered_refs: Vec<&Match> = filtered.iter().map(|(_, m)| *m).collect();
    let rec = records(&filtered_refs);

    let mut out = Insights {
        record: rec.overall.clone(),
        scored_rounds: rec.overall.n,
        matches_count: filtered.len(),
        ..Default::default()
    };

    // --- I1: Preventable & First Deaths ---
    let mut missed_saves: BTreeMap<String, (usize, u8)> = BTreeMap::new();
    let mut lethal_specs: BTreeMap<String, (usize, u64)> = BTreeMap::new();
    let mut deaths = DeathInsight {
        scored_rounds: out.scored_rounds,
        first_death_needs_rounds: 10usize.saturating_sub(out.scored_rounds),
        ..Default::default()
    };

    // --- I2: Fix One Thing ---
    struct HabitAcc {
        impact: MistakeImpact,
        rounds: usize,
        occurrences: usize,
        matches: BTreeSet<String>,
        score: usize,
        latest_example: String,
        latest: RoundRef,
    }
    let mut habit_map: BTreeMap<String, HabitAcc> = BTreeMap::new();
    let mut matches_with_scored: BTreeSet<String> = BTreeSet::new();
    let mut supported_scored_rounds = 0usize;
    let mut unsupported_habit_rounds = 0usize;
    let mut older_rule_habit_rounds = 0usize;

    // --- I3: Mistake Trend ---
    let mut scored_mistake_counts: Vec<usize> = Vec::new();
    let mut unsupported_trend_rounds = 0usize;
    let mut older_rule_trend_rounds = 0usize;

    // --- I4: Toughest Matchup (by Enemy Spec) ---
    struct SpecAcc {
        class: String,
        score: Score,
        first_deaths: usize,
    }
    let mut spec_map: BTreeMap<String, SpecAcc> = BTreeMap::new();

    // --- I5: Counter Shot / Interrupt Discipline ---
    let mut kicks = KickInsight::default();
    let mut kick_spells: BTreeSet<String> = BTreeSet::new();
    let mut late_casts: BTreeMap<String, (usize, usize, usize)> = BTreeMap::new();
    let mut kick_ord = 0usize;

    // --- I6: Control & Trinket Tempo ---
    let mut tempo = TempoInsight::default();
    let mut round_cc_share_sum = 0.0f64;
    let mut spell_cc_shares: BTreeMap<String, (f64, usize)> = BTreeMap::new();

    // --- R24 (`shf.again`): Tier 1 slip repetition within a Shuffle lobby (>= 4 complete rounds) ---
    let mut shuffle_repeats: Vec<ShuffleRepeat> = Vec::new();

    for &(_, m) in &filtered {
        let mut shf_eligible_rounds: Vec<usize> = Vec::new();
        let mut shf_rule_rounds: BTreeMap<String, (BTreeSet<usize>, usize, u32)> = BTreeMap::new();
        for (ri, r) in m.rounds.iter().enumerate() {
            if r.bracket.is_bg() {
                continue;
            }
            let scored = is_scored_round(r);
            let (owner_death_groups, owner_non_death) = project_owner_mistakes(r, filter);

            // I1: deaths (own_deaths / preventable counted across all logged deaths; first_deaths across scored rounds)
            if let Some(d) = &r.death {
                deaths.own_deaths += 1;
                deaths.latest_death = Some(RoundRef {
                    match_id: m.id.clone(),
                    round: ri,
                    at_ms: Some(d.at_ms),
                });
                let mut had_active_preventable = false;
                for (dm, active_saves) in &owner_death_groups {
                    if dm.dismissed {
                        continue;
                    }
                    for df in active_saves {
                        if df.actor.side == Side::Owner
                            && df.victim.side == Side::Owner
                            && matches!(df.rule, DeathRule::D1 | DeathRule::D2)
                        {
                            had_active_preventable = true;
                            let e = missed_saves
                                .entry(df.spell.clone())
                                .or_insert((0, df.rule as u8));
                            e.0 += 1;
                            e.1 = e.1.min(df.rule as u8);
                        }
                    }
                }
                if had_active_preventable {
                    deaths.preventable_deaths += 1;
                    deaths.latest_preventable = Some(RoundRef {
                        match_id: m.id.clone(),
                        round: ri,
                        at_ms: Some(d.at_ms),
                    });
                }
                if let Some((spec_label, dmg)) = lethal_enemy_spec(r, d) {
                    let e = lethal_specs.entry(spec_label).or_insert((0, 0));
                    e.0 += 1;
                    e.1 += dmg;
                }
            }

            // I4: accumulate enemy spec scores & first deaths
            let o = if r.complete {
                r.result
            } else {
                Outcome::Unknown
            };
            let died_first = scored && own_died_first(r);
            if died_first {
                deaths.first_deaths += 1;
            }
            let mut seen_specs: BTreeMap<String, String> = BTreeMap::new();
            for e in &r.enemies {
                if e.class == "Unknown" || e.id == 0 {
                    continue;
                }
                seen_specs
                    .entry(e.label())
                    .or_insert_with(|| e.class.clone());
            }
            for (label, class) in seen_specs {
                let entry = spec_map.entry(label).or_insert_with(|| SpecAcc {
                    class,
                    score: Score::default(),
                    first_deaths: 0,
                });
                entry.score.add(o);
                if died_first {
                    entry.first_deaths += 1;
                }
            }

            if !scored {
                continue;
            }

            // I2 & I3: actionable mistakes per scored round (verified build + current rules only
            // so unverified builds or legacy rule versions cannot distort habits or trend verdicts).
            if !is_verified_build(&r.replay.build) {
                unsupported_habit_rounds += 1;
                unsupported_trend_rounds += 1;
            } else if !has_current_rules(r) {
                older_rule_habit_rounds += 1;
                older_rule_trend_rounds += 1;
            } else {
                supported_scored_rounds += 1;
                matches_with_scored.insert(m.id.clone());
                let active_mistakes: Vec<RoundMistake> = owner_death_groups
                    .into_iter()
                    .map(|(dm, _)| dm)
                    .chain(owner_non_death)
                    .filter(|rm| !rm.dismissed)
                    .collect();
                scored_mistake_counts.push(active_mistakes.len());
                let mut round_kinds: BTreeMap<String, (MistakeImpact, usize, String, u32)> =
                    BTreeMap::new();
                for x in &active_mistakes {
                    let e = round_kinds.entry(x.kind_title.clone()).or_insert((
                        x.impact,
                        0,
                        x.example.clone(),
                        x.at_ms,
                    ));
                    if x.impact > e.0 {
                        e.0 = x.impact;
                    }
                    e.1 += 1;
                    e.2 = x.example.clone();
                    e.3 = x.at_ms;
                }
                for (title, (impact, occ, example, at_ms)) in round_kinds {
                    let acc = habit_map.entry(title).or_insert_with(|| HabitAcc {
                        impact,
                        rounds: 0,
                        occurrences: 0,
                        matches: BTreeSet::new(),
                        score: 0,
                        latest_example: String::new(),
                        latest: RoundRef {
                            match_id: m.id.clone(),
                            round: ri,
                            at_ms: Some(at_ms),
                        },
                    });
                    if impact > acc.impact {
                        acc.impact = impact;
                    }
                    acc.rounds += 1;
                    acc.occurrences += occ;
                    acc.matches.insert(m.id.clone());
                    acc.score += impact.weight();
                    acc.latest_example = example;
                    acc.latest = RoundRef {
                        match_id: m.id.clone(),
                        round: ri,
                        at_ms: Some(at_ms),
                    };
                }
                if m.bracket.is_shuffle() {
                    let shf_pos = shf_eligible_rounds.len();
                    shf_eligible_rounds.push(ri);
                    for rm in &active_mistakes {
                        if !is_tier1_slip(&rm.rule_slug) {
                            continue;
                        }
                        let entry = shf_rule_rounds
                            .entry(rm.rule_slug.clone())
                            .or_insert_with(|| (BTreeSet::new(), ri, rm.at_ms));
                        entry.0.insert(shf_pos);
                        entry.1 = ri;
                        entry.2 = rm.at_ms;
                    }
                }
            }

            // I5: kicks on scored rounds (current rules only so v5 Axe Toss changes never blend;
            // r.possible excluded from accuracy math)
            if !has_current_rules(r) {
                kicks.older_rule_rounds += 1;
            } else {
                kicks.possible_count += r.possible.len();
                if !r.kicks.is_empty() {
                    kicks.rounds_with_kicks += 1;
                }
                for k in &r.kicks {
                    kick_ord += 1;
                    kick_spells.insert(k.spell.clone());
                    kicks.attempts += 1;
                    if k.landed {
                        kicks.landed += 1;
                    } else {
                        if k.precognition {
                            kicks.precog_misses += 1;
                        }
                        kicks.latest_miss = Some(RoundRef {
                            match_id: m.id.clone(),
                            round: ri,
                            at_ms: Some(k.at_ms),
                        });
                        if let KickOutcome::Late { spell, .. } = k.resolved_outcome()
                            && !spell.is_empty()
                        {
                            let e = late_casts.entry(spell).or_insert((0, 0, 0));
                            e.0 += 1;
                            if k.precognition {
                                e.1 += 1;
                            }
                            e.2 = kick_ord;
                        }
                    }
                }
            }

            // I6: control readiness (verified build + current rules only) & Medallion -> CC within 6 s
            if !is_verified_build(&r.replay.build) {
                tempo.unsupported_rounds += 1;
            } else if !has_current_rules(r) {
                tempo.older_rule_rounds += 1;
            } else {
                for t in &r.trinkets {
                    tempo.medallion_uses += 1;
                    if r.control.iter().any(|c| {
                        c.at_ms > t.at_ms
                            && c.at_ms - t.at_ms <= crate::analyze::MEDALLION_FOLLOWUP_MS
                    }) {
                        tempo.medallion_cc_within_6s += 1;
                        tempo.latest_trinket_cc = Some(RoundRef {
                            match_id: m.id.clone(),
                            round: ri,
                            at_ms: Some(t.at_ms),
                        });
                    }
                }
                if r.active_ms > 0 {
                    let core: Vec<(&str, f64)> = r
                        .cooldowns
                        .iter()
                        .filter(|c| is_i6_core_control(r, c))
                        .filter_map(|c| {
                            let ru = c.ready_unused_ms?;
                            let share = 100.0 * (f64::from(ru) / f64::from(r.active_ms)).min(1.0);
                            Some((c.spell.as_str(), share))
                        })
                        .collect();
                    if !core.is_empty() {
                        tempo.valid_rounds += 1;
                        let round_avg =
                            core.iter().map(|(_, s)| *s).sum::<f64>() / core.len() as f64;
                        round_cc_share_sum += round_avg;
                        for (spell, share) in core {
                            let e = spell_cc_shares.entry(spell.to_string()).or_insert((0.0, 0));
                            e.0 += share;
                            e.1 += 1;
                        }
                    }
                }
            }
        }
        // Finalize R24 for this Shuffle match when >= 4 complete current-rule rounds exist.
        if m.bracket.is_shuffle() && shf_eligible_rounds.len() >= 4 {
            let total = shf_eligible_rounds.len();
            for (rule, (positions, latest_ri, latest_at)) in shf_rule_rounds {
                let rounds_hit = positions.len();
                let consecutive_end =
                    positions.contains(&(total - 1)) && positions.contains(&(total - 2));
                if rounds_hit >= 3 || consecutive_end {
                    let title = slip_title(&rule)
                        .map(str::to_string)
                        .unwrap_or_else(|| rule.clone());
                    shuffle_repeats.push(ShuffleRepeat {
                        match_id: m.id.clone(),
                        map: m.map.clone(),
                        rule,
                        title,
                        rounds_hit,
                        total_rounds: total,
                        consecutive_end,
                        latest: RoundRef {
                            match_id: m.id.clone(),
                            round: latest_ri,
                            at_ms: Some(latest_at),
                        },
                    });
                }
            }
        }
    }

    // Finalize I1
    deaths.first_death_pct = (deaths.scored_rounds >= 10)
        .then(|| 100.0 * deaths.first_deaths as f64 / deaths.scored_rounds as f64);
    deaths.top_missed_save = missed_saves
        .into_iter()
        .min_by(|(ka, (ca, ra)), (kb, (cb, rb))| cb.cmp(ca).then(ra.cmp(rb)).then(ka.cmp(kb)))
        .map(|(k, (c, _))| (k, c));
    deaths.top_lethal_spec = lethal_specs
        .into_iter()
        .min_by(|(ka, (ca, da)), (kb, (cb, db))| cb.cmp(ca).then(db.cmp(da)).then(ka.cmp(kb)))
        .map(|(k, (c, _))| (k, c));
    out.deaths = deaths;

    // Finalize I2
    let mut habit_rows: Vec<HabitRow> = habit_map
        .into_iter()
        .filter(|(_, a)| a.matches.len() >= 2 && a.occurrences >= 2)
        .map(|(title, a)| HabitRow {
            title,
            impact: a.impact,
            rounds: a.rounds,
            occurrences: a.occurrences,
            matches: a.matches.len(),
            round_pct: (supported_scored_rounds >= 10)
                .then(|| 100.0 * a.rounds as f64 / supported_scored_rounds as f64),
            score: a.score,
            latest_example: a.latest_example,
            latest: a.latest,
        })
        .collect();
    habit_rows.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then(b.impact.cmp(&a.impact))
            .then(b.rounds.cmp(&a.rounds))
            .then(b.matches.cmp(&a.matches))
            .then(a.title.cmp(&b.title))
    });
    let top_habit = habit_rows.first().cloned();
    let distinct_matches = matches_with_scored.len();
    out.habits = HabitInsight {
        scored_rounds: supported_scored_rounds,
        unsupported_rounds: unsupported_habit_rounds,
        older_rule_rounds: older_rule_habit_rounds,
        distinct_matches,
        needs_matches: if top_habit.is_some() {
            0
        } else {
            2usize.saturating_sub(distinct_matches)
        },
        needs_rounds_for_pct: 10usize.saturating_sub(supported_scored_rounds),
        top: top_habit,
        rows: habit_rows,
    };

    // Finalize I3
    let total_mistakes: usize = scored_mistake_counts.iter().sum();
    let overall_rate = (scored_mistake_counts.len() >= 5)
        .then(|| total_mistakes as f64 / scored_mistake_counts.len() as f64);
    let mut trend = TrendInsight {
        scored_rounds: scored_mistake_counts.len(),
        unsupported_rounds: unsupported_trend_rounds,
        older_rule_rounds: older_rule_trend_rounds,
        total_mistakes,
        overall_rate,
        needs_rounds_for_rate: 5usize.saturating_sub(scored_mistake_counts.len()),
        window,
        ..Default::default()
    };
    match window {
        TimeWindow::All => {
            if scored_mistake_counts.len() >= 20 {
                let n = scored_mistake_counts.len();
                let recent_sum: usize = scored_mistake_counts[n - 10..].iter().sum();
                let prior_sum: usize = scored_mistake_counts[n - 20..n - 10].iter().sum();
                let recent_rate = recent_sum as f64 / 10.0;
                let prior_rate = prior_sum as f64 / 10.0;
                trend.recent_rounds = 10;
                trend.prior_rounds = 10;
                trend.recent_rate = Some(recent_rate);
                trend.prior_rate = Some(prior_rate);
                trend.verdict = Some(compute_verdict(recent_rate, prior_rate));
                trend.needs_rounds_for_verdict = 0;
            } else {
                trend.recent_rounds = scored_mistake_counts.len().min(10);
                trend.prior_rounds = scored_mistake_counts.len().saturating_sub(10);
                trend.needs_rounds_for_verdict = 20 - scored_mistake_counts.len();
            }
        }
        TimeWindow::Last7Days => {
            let prior_start = now_ms - 2 * SEVEN_DAYS_MS;
            let prior_end = now_ms - SEVEN_DAYS_MS;
            let mut prior_counts: Vec<usize> = Vec::new();
            for m in all_matches {
                let m = m.borrow();
                if m.bracket.is_bg()
                    || spec.is_some_and(|s| m.own.label() != s)
                    || bracket.is_some_and(|b| m.bracket != b)
                {
                    continue;
                }
                if parse_timestamp_ms(&m.date).is_some_and(|ts| ts >= prior_start && ts < prior_end)
                {
                    for r in &m.rounds {
                        if r.bracket.is_bg() {
                            continue;
                        }
                        if is_scored_round(r) {
                            if !is_verified_build(&r.replay.build) {
                                trend.unsupported_rounds += 1;
                            } else if !has_current_rules(r) {
                                trend.older_rule_rounds += 1;
                            } else {
                                prior_counts.push(round_mistakes_filtered(r, false, filter).len());
                            }
                        }
                    }
                }
            }
            trend.recent_rounds = scored_mistake_counts.len();
            trend.prior_rounds = prior_counts.len();
            if scored_mistake_counts.len() >= 10 && prior_counts.len() >= 10 {
                let recent_rate = total_mistakes as f64 / scored_mistake_counts.len() as f64;
                let prior_sum: usize = prior_counts.iter().sum();
                let prior_rate = prior_sum as f64 / prior_counts.len() as f64;
                trend.recent_rate = Some(recent_rate);
                trend.prior_rate = Some(prior_rate);
                trend.verdict = Some(compute_verdict(recent_rate, prior_rate));
                trend.needs_rounds_for_verdict = 0;
            } else {
                trend.needs_rounds_for_verdict = 10usize
                    .saturating_sub(scored_mistake_counts.len())
                    + 10usize.saturating_sub(prior_counts.len());
            }
        }
    }
    out.trend = trend;

    // Finalize I4
    let mut by_spec: Vec<MatchupRow> = spec_map
        .into_iter()
        .map(|(spec, acc)| {
            let needs_rounds_for_pct = 10usize.saturating_sub(acc.score.n);
            MatchupRow {
                spec,
                class: acc.class,
                score: acc.score,
                first_deaths: acc.first_deaths,
                needs_rounds_for_pct,
            }
        })
        .collect();
    let toughest = by_spec
        .iter()
        .filter(|r| r.score.n >= 5)
        .min_by(|a, b| {
            (a.score.wins * b.score.n)
                .cmp(&(b.score.wins * a.score.n))
                .then(b.score.n.cmp(&a.score.n))
                .then((b.first_deaths * a.score.n).cmp(&(a.first_deaths * b.score.n)))
                .then(a.spec.cmp(&b.spec))
        })
        .cloned();
    let best_sample = by_spec.iter().map(|r| r.score.n).max().unwrap_or(0);
    by_spec.sort_by(|a, b| {
        b.score
            .n
            .cmp(&a.score.n)
            .then((a.score.wins * b.score.n).cmp(&(b.score.wins * a.score.n)))
            .then(a.spec.cmp(&b.spec))
    });
    out.matchups = MatchupInsight {
        needs_rounds: if toughest.is_some() {
            0
        } else {
            5usize.saturating_sub(best_sample)
        },
        toughest,
        by_spec,
    };

    // Finalize I5
    if kick_spells.len() == 1 {
        kicks.spell_name = kick_spells.into_iter().next();
    }
    kicks.needs_attempts = 5usize.saturating_sub(kicks.attempts);
    kicks.needs_rounds = 3usize.saturating_sub(kicks.rounds_with_kicks);
    kicks.accuracy_pct = (kicks.attempts >= 5 && kicks.rounds_with_kicks >= 3)
        .then(|| 100.0 * kicks.landed as f64 / kicks.attempts as f64);
    kicks.top_late_cast = late_casts
        .into_iter()
        .max_by(|(ka, (ca, pa, oa)), (kb, (cb, pb, ob))| {
            ca.cmp(cb)
                .then(pa.cmp(pb))
                .then(oa.cmp(ob))
                .then(kb.cmp(ka))
        })
        .map(|(k, (c, _, _))| (k, c));
    out.kicks = kicks;

    // Finalize I6
    tempo.needs_rounds = 5usize.saturating_sub(tempo.valid_rounds);
    if tempo.valid_rounds >= 5 {
        tempo.avg_control_ready_pct = Some(round_cc_share_sum / tempo.valid_rounds as f64);
        tempo.most_held_spell = spell_cc_shares
            .into_iter()
            .map(|(spell, (sum, n))| (spell, sum / n as f64, n))
            .max_by(|a, b| a.1.total_cmp(&b.1).then(a.2.cmp(&b.2)).then(b.0.cmp(&a.0)))
            .map(|(spell, avg, _)| (spell, avg));
    }
    out.tempo = tempo;
    shuffle_repeats.reverse();
    out.shuffle_repeats = shuffle_repeats;

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_spec(id: u32, class: &str, name: &str) -> Spec {
        Spec {
            id,
            class: class.into(),
            name: name.into(),
        }
    }

    fn mk_round(date: &str, bracket: &str, result: Outcome, enemies: Vec<Spec>) -> Round {
        Round {
            id: format!("{date}-{bracket}"),
            date: date.into(),
            bracket: bracket.into(),
            map: "Nagrand Arena".into(),
            duration_ms: 120_000,
            active_ms: 100_000,
            complete: true,
            has_end: true,
            result,
            own: mk_spec(254, "Hunter", "Marksmanship"),
            enemies,
            replay: Replay {
                build: SUPPORTED_BUILD.into(),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn mk_match(id: &str, date: &str, bracket: &str, rounds: Vec<Round>) -> Match {
        Match {
            id: id.into(),
            date: date.into(),
            bracket: bracket.into(),
            map: "Nagrand Arena".into(),
            own: mk_spec(254, "Hunter", "Marksmanship"),
            complete: true,
            result: rounds.first().map_or(Outcome::Unknown, |r| r.result),
            rounds,
            ..Default::default()
        }
    }

    fn ref_now_ms() -> i64 {
        parse_timestamp_ms("12/14/2026 23:59:59.000-8").unwrap()
    }

    #[test]
    fn i1_deaths_gates_preventable_and_first_blood() {
        // 1 logged death with D1 ready -> preventable count shown immediately, first-blood % gated until 10 rounds.
        let mut r = mk_round(
            "12/14/2026 12:00:00.000-8",
            "Shuffle",
            Outcome::Loss,
            vec![mk_spec(259, "Rogue", "Assassination")],
        );
        let mut dmg = BTreeMap::new();
        dmg.insert("Assassination Rogue · Envenom".into(), 180_000);
        r.death = Some(Death {
            at_ms: 55_000,
            damage: dmg,
            first: Some(true),
            ..Default::default()
        });
        r.death_findings.push(DeathFinding {
            rule: DeathRule::D1,
            actor: Participant {
                side: Side::Owner,
                slot: 1,
                spec: r.own.clone(),
            },
            victim: Participant {
                side: Side::Owner,
                slot: 1,
                spec: r.own.clone(),
            },
            spell_id: 186265,
            spell: "Aspect of the Turtle".into(),
            lethal_source: "Envenom".into(),
            distance_yd: None,
            finding: Finding {
                round: 1,
                at_ms: 55_000,
                fact:
                    "Aspect of the Turtle was estimated ready for you when you died after Envenom."
                        .into(),
                confidence: "Medium".into(),
                tip: "Check Turtle.".into(),
                ..Default::default()
            },
        });
        let m1 = mk_match(
            "m1",
            "12/14/2026 12:00:00.000-8",
            "Shuffle",
            vec![r.clone()],
        );
        let ins = insights(
            std::slice::from_ref(&m1),
            None,
            None,
            TimeWindow::All,
            ref_now_ms(),
        );
        assert_eq!(ins.deaths.own_deaths, 1);
        assert_eq!(ins.deaths.preventable_deaths, 1);
        assert_eq!(
            ins.deaths.top_missed_save,
            Some(("Aspect of the Turtle".into(), 1))
        );
        assert_eq!(
            ins.deaths.top_lethal_spec,
            Some(("Assassination Rogue".into(), 1))
        );
        assert!(ins.deaths.first_death_pct.is_none());
        assert_eq!(ins.deaths.first_death_needs_rounds, 9);
        assert_eq!(
            ins.deaths.latest_preventable,
            Some(RoundRef {
                match_id: "m1".into(),
                round: 0,
                at_ms: Some(55_000)
            })
        );

        // Add 9 more rounds including a 3v3 round where owner died SECOND (first = Some(false)).
        let mut all = vec![m1];
        for i in 1..10 {
            let mut r2 = mk_round(
                "12/14/2026 13:00:00.000-8",
                "3v3",
                Outcome::Loss,
                vec![mk_spec(64, "Mage", "Frost")],
            );
            if i == 1 {
                r2.death = Some(Death {
                    at_ms: 90_000,
                    first: Some(false),
                    ..Default::default()
                });
            }
            all.push(mk_match(
                &format!("m{i}"),
                "12/14/2026 13:00:00.000-8",
                "3v3",
                vec![r2],
            ));
        }
        let ins10 = insights(&all, None, None, TimeWindow::All, ref_now_ms());
        assert_eq!(ins10.deaths.own_deaths, 2);
        assert_eq!(
            ins10.deaths.first_deaths, 1,
            "second death in 3v3 is not first-blood"
        );
        assert_eq!(ins10.deaths.first_death_needs_rounds, 0);
        assert!((ins10.deaths.first_death_pct.unwrap() - 10.0).abs() < 1e-6);
    }

    #[test]
    fn i2_habits_requires_two_matches_and_weights_by_impact() {
        let scatter = Finding {
            round: 1,
            at_ms: 90_000,
            fact: "No Scatter Shot cast was logged in 90 s of combat.".into(),
            confidence: "High".into(),
            tip: "Review Scatter.".into(),
            ..Default::default()
        };
        // Two rounds in ONE match do not qualify as a repeat habit.
        let mut r1 = mk_round("12/14/2026 12:00:00.000-8", "Shuffle", Outcome::Win, vec![]);
        r1.findings.push(scatter.clone());
        let m1 = mk_match(
            "m1",
            "12/14/2026 12:00:00.000-8",
            "Shuffle",
            vec![r1.clone(), r1.clone()],
        );
        let one_match = insights(
            std::slice::from_ref(&m1),
            None,
            None,
            TimeWindow::All,
            ref_now_ms(),
        );
        assert!(one_match.habits.top.is_none());
        assert_eq!(one_match.habits.needs_matches, 1);

        // Second match with Scatter AND a Critical death finding in both matches -> Critical outranks Opportunity.
        let mut d_round = mk_round(
            "12/14/2026 13:00:00.000-8",
            "Shuffle",
            Outcome::Loss,
            vec![],
        );
        d_round.findings.push(scatter.clone());
        d_round.death_findings.push(DeathFinding {
            rule: DeathRule::D1,
            actor: Participant {
                side: Side::Owner,
                slot: 1,
                spec: d_round.own.clone(),
            },
            victim: Participant {
                side: Side::Owner,
                slot: 1,
                spec: d_round.own.clone(),
            },
            spell_id: 186265,
            spell: "Aspect of the Turtle".into(),
            lethal_source: "Chaos Bolt".into(),
            distance_yd: None,
            finding: Finding {
                round: 1,
                at_ms: 40_000,
                fact: "Aspect of the Turtle was estimated ready.".into(),
                confidence: "Medium".into(),
                tip: "Use Turtle.".into(),
                ..Default::default()
            },
        });
        let mut m1_with_d = m1;
        m1_with_d.rounds[0]
            .death_findings
            .push(d_round.death_findings[0].clone());
        let m2 = mk_match("m2", "12/14/2026 13:00:00.000-8", "Shuffle", vec![d_round]);
        let two = insights(&[m1_with_d, m2], None, None, TimeWindow::All, ref_now_ms());
        let top = two.habits.top.as_ref().unwrap();
        assert_eq!(top.title, "Died with Aspect of the Turtle ready");
        assert_eq!(top.impact, MistakeImpact::Critical);
        assert_eq!(top.rounds, 2);
        assert_eq!(top.matches, 2);
        assert!(top.round_pct.is_none(), "< 10 scored rounds hides %");
        assert_eq!(two.habits.needs_rounds_for_pct, 7);
    }

    #[test]
    fn i3_trend_gates_and_verdicts() {
        let unused = |t: u32| Finding {
            round: 1,
            at_ms: t,
            fact: "No Scatter Shot cast was logged in 90 s of combat.".into(),
            confidence: "High".into(),
            tip: "Review.".into(),
            ..Default::default()
        };
        let make_n = |mistakes_per_round: &[usize]| -> Vec<Match> {
            mistakes_per_round
                .iter()
                .enumerate()
                .map(|(i, &k)| {
                    let mut r = mk_round("12/14/2026 12:00:00.000-8", "3v3", Outcome::Win, vec![]);
                    for j in 0..k {
                        r.findings.push(unused(10_000 + j as u32 * 1000));
                    }
                    mk_match(
                        &format!("m{i}"),
                        "12/14/2026 12:00:00.000-8",
                        "3v3",
                        vec![r],
                    )
                })
                .collect()
        };

        // 4 rounds: below both gates
        let ins4 = insights(
            &make_n(&[1, 1, 1, 1]),
            None,
            None,
            TimeWindow::All,
            ref_now_ms(),
        );
        assert!(ins4.trend.overall_rate.is_none());
        assert_eq!(ins4.trend.needs_rounds_for_rate, 1);
        assert!(ins4.trend.verdict.is_none());
        assert_eq!(ins4.trend.needs_rounds_for_verdict, 16);

        // 10 rounds: rate shown, verdict gated
        let ins10 = insights(&make_n(&[1; 10]), None, None, TimeWindow::All, ref_now_ms());
        assert!((ins10.trend.overall_rate.unwrap() - 1.0).abs() < 1e-6);
        assert!(ins10.trend.verdict.is_none());
        assert_eq!(ins10.trend.needs_rounds_for_verdict, 10);

        // 20 rounds: prior 10 = 2.0/rd, recent 10 = 1.0/rd -> Improving (-50%)
        let mut improving = vec![2; 10];
        improving.extend([1; 10]);
        let ins_imp = insights(
            &make_n(&improving),
            None,
            None,
            TimeWindow::All,
            ref_now_ms(),
        );
        assert_eq!(ins_imp.trend.verdict, Some(TrendVerdict::Improving));
        assert!((ins_imp.trend.recent_rate.unwrap() - 1.0).abs() < 1e-6);
        assert!((ins_imp.trend.prior_rate.unwrap() - 2.0).abs() < 1e-6);

        // 20 rounds: prior 10 = 1.0/rd, recent 10 = 1.1/rd -> Steady (+10% < 15%)
        let mut steady = vec![1; 10];
        steady.extend([1, 1, 1, 1, 1, 1, 1, 1, 1, 2]);
        let ins_st = insights(&make_n(&steady), None, None, TimeWindow::All, ref_now_ms());
        assert_eq!(ins_st.trend.verdict, Some(TrendVerdict::Steady));

        // 20 rounds: prior 10 = 1.0/rd, recent 10 = 1.2/rd -> Worsening (+20% >= 15%)
        let mut worse = vec![1; 10];
        worse.extend([1, 1, 1, 1, 1, 1, 1, 1, 2, 2]);
        let ins_w = insights(&make_n(&worse), None, None, TimeWindow::All, ref_now_ms());
        assert_eq!(ins_w.trend.verdict, Some(TrendVerdict::Worsening));
    }

    #[test]
    fn i4_toughest_matchup_gates_and_tie_breakers() {
        let mage = mk_spec(64, "Mage", "Frost");
        let rogue = mk_spec(259, "Rogue", "Assassination");
        // 4 rounds vs Mage: below 5-round minimum.
        let mut ms = Vec::new();
        for i in 0..4 {
            let r = mk_round(
                "12/14/2026 12:00:00.000-8",
                "3v3",
                Outcome::Loss,
                vec![mage.clone()],
            );
            ms.push(mk_match(
                &format!("m{i}"),
                "12/14/2026 12:00:00.000-8",
                "3v3",
                vec![r],
            ));
        }
        let ins4 = insights(&ms, None, None, TimeWindow::All, ref_now_ms());
        assert!(ins4.matchups.toughest.is_none());
        assert_eq!(ins4.matchups.needs_rounds, 1);

        // 5th round vs Mage (now 0-5), plus 5 rounds vs Rogue (0-5) with 2 first deaths -> Rogue wins tie-break on death rate.
        let r5 = mk_round(
            "12/14/2026 12:00:00.000-8",
            "3v3",
            Outcome::Loss,
            vec![mage.clone()],
        );
        ms.push(mk_match("m4", "12/14/2026 12:00:00.000-8", "3v3", vec![r5]));
        for i in 0..5 {
            let mut r = mk_round(
                "12/14/2026 12:00:00.000-8",
                "Shuffle",
                Outcome::Loss,
                vec![rogue.clone()],
            );
            if i < 2 {
                r.death = Some(Death {
                    at_ms: 40_000,
                    first: Some(true),
                    ..Default::default()
                });
            }
            ms.push(mk_match(
                &format!("r{i}"),
                "12/14/2026 12:00:00.000-8",
                "Shuffle",
                vec![r],
            ));
        }
        let ins = insights(&ms, None, None, TimeWindow::All, ref_now_ms());
        let t = ins.matchups.toughest.as_ref().unwrap();
        assert_eq!(t.spec, "Assassination Rogue");
        assert_eq!(t.score.n, 5);
        assert!(
            t.score.win_pct.is_none(),
            "win_pct stays None below 10 rounds"
        );
        assert_eq!(t.first_deaths, 2);
    }

    #[test]
    fn i5_kick_discipline_gates_and_excludes_possible() {
        let hit = |at_ms| Kick {
            at_ms,
            spell: "Counter Shot".into(),
            landed: true,
            reason: "Interrupted Fear.".into(),
            ..Default::default()
        };
        let miss = |at_ms| {
            Kick {
            at_ms,
            spell: "Counter Shot".into(),
            landed: false,
            precognition: true,
            reason: "The kick was late by 40 ms after Chaos Bolt completed. The target gained Precognition.".into(),
            ..Default::default()
        }
        };
        // 5 kicks in only 2 rounds -> counts shown, accuracy % still gated (needs 1 more round).
        let mut r1 = mk_round("12/14/2026 12:00:00.000-8", "3v3", Outcome::Win, vec![]);
        r1.kicks = vec![hit(1000), hit(2000), miss(3000)];
        r1.possible = vec![Prompt {
            at_ms: 5000,
            spell: "Fear".into(),
            ..Default::default()
        }];
        let mut r2 = mk_round("12/14/2026 12:05:00.000-8", "3v3", Outcome::Win, vec![]);
        r2.kicks = vec![hit(1000), hit(2000)];
        let m1 = mk_match("m1", "12/14/2026 12:00:00.000-8", "3v3", vec![r1]);
        let m2 = mk_match("m2", "12/14/2026 12:05:00.000-8", "3v3", vec![r2]);
        let ins2 = insights(
            &[m1.clone(), m2.clone()],
            None,
            None,
            TimeWindow::All,
            ref_now_ms(),
        );
        assert_eq!((ins2.kicks.landed, ins2.kicks.attempts), (4, 5));
        assert!(ins2.kicks.accuracy_pct.is_none());
        assert_eq!(ins2.kicks.needs_rounds, 1);
        assert_eq!(ins2.kicks.possible_count, 1);

        // 3rd round with a kick unlocks accuracy % (5/6 = 83.33%), still excluding `possible`.
        let mut r3 = mk_round("12/14/2026 12:10:00.000-8", "3v3", Outcome::Win, vec![]);
        r3.kicks = vec![hit(1000)];
        let m3 = mk_match("m3", "12/14/2026 12:10:00.000-8", "3v3", vec![r3]);
        let ins3 = insights(&[m1, m2, m3], None, None, TimeWindow::All, ref_now_ms());
        assert!((ins3.kicks.accuracy_pct.unwrap() - (500.0 / 6.0)).abs() < 1e-6);
        assert_eq!(ins3.kicks.precog_misses, 1);
        assert_eq!(ins3.kicks.top_late_cast, Some(("Chaos Bolt".into(), 1)));
    }

    #[test]
    fn i6_tempo_gates_build_suppression_and_medallion_6s() {
        let cc_cd = |spell: &str, ready_unused_ms: u32, situational: bool| Cooldown {
            spell: spell.into(),
            category: "control".into(),
            ready_unused_ms: Some(ready_unused_ms),
            cd_ms: 30_000,
            situational,
            ..Default::default()
        };
        // Unsupported build suppresses cleanly.
        let mut bad = mk_round("12/14/2026 12:00:00.000-8", "3v3", Outcome::Win, vec![]);
        bad.replay.build = "12.1.8".into();
        bad.cooldowns.push(cc_cd("Scatter Shot", 80_000, false));
        let ins_bad = insights(
            &[mk_match("b", "12/14/2026 12:00:00.000-8", "3v3", vec![bad])],
            None,
            None,
            TimeWindow::All,
            ref_now_ms(),
        );
        assert_eq!(ins_bad.tempo.valid_rounds, 0);
        assert_eq!(ins_bad.tempo.unsupported_rounds, 1);
        assert!(ins_bad.tempo.avg_control_ready_pct.is_none());

        // 5 valid 12.1.7 rounds: Flare (situational) excluded; Scatter 80%, Trap 20% -> avg 50%.
        // Medallion followed by CC at +3s counts; +9s does not.
        let mut ms = Vec::new();
        for i in 0..5 {
            let mut r = mk_round("12/14/2026 12:00:00.000-8", "3v3", Outcome::Win, vec![]);
            r.cooldowns = vec![
                cc_cd("Scatter Shot", 80_000, false),
                cc_cd("Freezing Trap", 20_000, false),
                cc_cd("Flare", 100_000, true),
            ];
            r.trinkets = vec![Trinket {
                at_ms: 20_000,
                removed: vec!["Kidney Shot".into()],
            }];
            r.control = vec![Control {
                spell: "Cheap Shot".into(),
                at_ms: if i < 2 { 23_000 } else { 29_000 },
                duration_ms: 3000,
                ..Default::default()
            }];
            ms.push(mk_match(
                &format!("t{i}"),
                "12/14/2026 12:00:00.000-8",
                "3v3",
                vec![r],
            ));
        }
        let ins4 = insights(&ms[..4], None, None, TimeWindow::All, ref_now_ms());
        assert!(ins4.tempo.avg_control_ready_pct.is_none());
        assert_eq!(ins4.tempo.needs_rounds, 1);

        let ins5 = insights(&ms, None, None, TimeWindow::All, ref_now_ms());
        assert!((ins5.tempo.avg_control_ready_pct.unwrap() - 50.0).abs() < 1e-6);
        let (spell, pct) = ins5.tempo.most_held_spell.as_ref().unwrap();
        assert_eq!(spell, "Scatter Shot");
        assert!((*pct - 80.0).abs() < 1e-6);
        assert_eq!(ins5.tempo.medallion_uses, 5);
        assert_eq!(ins5.tempo.medallion_cc_within_6s, 2);
    }

    #[test]
    fn i6_tempo_excludes_chimaeral_sting_and_other_non_core_mm_controls() {
        let cc_cd = |spell: &str, ready_unused_ms: u32| Cooldown {
            spell: spell.into(),
            category: "control".into(),
            ready_unused_ms: Some(ready_unused_ms),
            cd_ms: 60_000,
            situational: false,
            ..Default::default()
        };
        let mut ms = Vec::new();
        for i in 0..5 {
            let mut r = mk_round("12/14/2026 12:00:00.000-8", "Shuffle", Outcome::Win, vec![]);
            r.cooldowns = vec![
                cc_cd("Scatter Shot", 80_000),
                cc_cd("Intimidation", 60_000),
                cc_cd("Freezing Trap", 40_000),
                cc_cd("Binding Shot", 20_000),
                // Non-core controls must not inflate the I6 mean or take over most_held_spell.
                cc_cd("Chimaeral Sting", 100_000),
                cc_cd("Tar Trap", 100_000),
                cc_cd("Bursting Shot", 100_000),
            ];
            ms.push(mk_match(
                &format!("s{i}"),
                "12/14/2026 12:00:00.000-8",
                "Shuffle",
                vec![r],
            ));
        }
        let ins = insights(&ms, None, None, TimeWindow::All, ref_now_ms());
        assert_eq!(ins.tempo.valid_rounds, 5);
        // Mean of (80 + 60 + 40 + 20) / 4 = 50%, not inflated by 100% Chimaeral Sting / Tar Trap / Bursting Shot.
        assert!((ins.tempo.avg_control_ready_pct.unwrap() - 50.0).abs() < 1e-6);
        let (spell, pct) = ins.tempo.most_held_spell.as_ref().unwrap();
        assert_eq!(spell, "Scatter Shot");
        assert!((*pct - 80.0).abs() < 1e-6);
    }

    #[test]
    fn p5_unsupported_build_rounds_excluded_from_i2_and_i3_and_never_false_improve() {
        let unused = Finding {
            round: 1,
            at_ms: 90_000,
            fact: "No Scatter Shot cast was logged in 90 s of combat.".into(),
            confidence: "High".into(),
            tip: "Review Scatter.".into(),
            ..Default::default()
        };
        let mut all = Vec::new();
        // 10 supported 12.1.7 rounds with 2 mistakes each.
        for i in 0..10 {
            let mut r = mk_round("12/14/2026 12:00:00.000-8", "3v3", Outcome::Loss, vec![]);
            r.findings.push(unused.clone());
            r.findings.push(Finding {
                round: 1,
                at_ms: 40_000,
                fact: "No Binding Shot cast was logged in 90 s of combat.".into(),
                confidence: "High".into(),
                tip: "Review Binding.".into(),
                ..Default::default()
            });
            all.push(mk_match(
                &format!("old-{i}"),
                "12/14/2026 12:00:00.000-8",
                "3v3",
                vec![r],
            ));
        }
        // Followed by 10 identical-play 12.2.0 rounds where death/unused rules were disabled (0 mistakes).
        for i in 0..10 {
            let mut r = mk_round("12/14/2026 13:00:00.000-8", "3v3", Outcome::Loss, vec![]);
            r.replay.build = "12.2.0".into();
            all.push(mk_match(
                &format!("new-{i}"),
                "12/14/2026 13:00:00.000-8",
                "3v3",
                vec![r],
            ));
        }

        let ins = insights(&all, None, None, TimeWindow::All, ref_now_ms());
        assert_eq!(
            ins.scored_rounds, 20,
            "overall record still counts all 20 rounds"
        );
        assert_eq!(ins.habits.scored_rounds, 10);
        assert_eq!(ins.habits.unsupported_rounds, 10);
        assert_eq!(ins.trend.scored_rounds, 10);
        assert_eq!(ins.trend.unsupported_rounds, 10);
        assert_ne!(
            ins.trend.verdict,
            Some(TrendVerdict::Improving),
            "unsupported 12.2.0 rounds must not produce a false Improving verdict"
        );
        assert!(
            ins.trend.verdict.is_none(),
            "only 10 supported rounds should keep trend verdict gated: {:?}",
            ins.trend
        );
        assert_eq!(ins.trend.needs_rounds_for_verdict, 10);
        assert!((ins.trend.overall_rate.unwrap() - 2.0).abs() < 1e-6);

        // Borrowed slice &[&Match] yields identical results without cloning.
        let refs: Vec<&Match> = all.iter().collect();
        let ins_borrowed = insights(&refs, None, None, TimeWindow::All, ref_now_ms());
        assert_eq!(ins_borrowed.scored_rounds, ins.scored_rounds);
        assert_eq!(ins_borrowed.trend.scored_rounds, ins.trend.scored_rounds);
        assert_eq!(
            ins_borrowed.trend.unsupported_rounds,
            ins.trend.unsupported_rounds
        );
        assert_eq!(ins_borrowed.trend.verdict, ins.trend.verdict);
        let rec_owned = records(&all);
        let rec_borrowed = records(&refs);
        assert_eq!(rec_owned.overall.n, rec_borrowed.overall.n);
        assert_eq!(rec_owned.overall.wins, rec_borrowed.overall.wins);
    }

    #[test]
    fn v6_migration_separates_v5_and_v6_trends_and_habits() {
        let mut all = Vec::new();
        // 10 v5 rounds (0 mistakes each) followed by 10 v6 rounds (2 slips each).
        // Without rule-version separation, I3 would falsely report Worsening across the v5->v6 upgrade!
        for i in 0..10 {
            let mut r = mk_round(
                "12/14/2026 11:00:00.000-8",
                "3v3",
                Outcome::Win,
                vec![mk_spec(64, "Mage", "Frost")],
            );
            r.rules = (5, 0);
            all.push(mk_match(
                &format!("v5-{i}"),
                "12/14/2026 11:00:00.000-8",
                "3v3",
                vec![r],
            ));
        }
        for i in 0..10 {
            let mut r = mk_round(
                "12/14/2026 12:00:00.000-8",
                "3v3",
                Outcome::Loss,
                vec![mk_spec(64, "Mage", "Frost")],
            );
            r.rules = (RULE_VERSION, DATA_REVISION);
            r.slips.push(Slip {
                rule: "ctl.walled".into(),
                at_ms: 20_000,
                impact: MistakeImpact::High,
                confidence: "High".into(),
                spell_id: 1833,
                spell_name: "Cheap Shot".into(),
                target: None,
                fact: "Cheap Shot did nothing. Frost Mage had already taken two stuns.".into(),
                tip: "Wait for stun reset.".into(),
            });
            r.slips.push(Slip {
                rule: "brst.sealed".into(),
                at_ms: 40_000,
                impact: MistakeImpact::High,
                confidence: "High".into(),
                spell_id: 360194,
                spell_name: "Deathmark".into(),
                target: None,
                fact: "Deathmark hit Ice Block on Frost Mage. The target had been in Ice Block for 1.2 s.".into(),
                tip: "Hold Deathmark.".into(),
            });
            all.push(mk_match(
                &format!("v6-{i}"),
                "12/14/2026 12:00:00.000-8",
                "3v3",
                vec![r],
            ));
        }

        let ins = insights(&all, None, None, TimeWindow::All, ref_now_ms());
        assert_eq!(
            ins.scored_rounds, 20,
            "record counts all 20 rounds (v5 + v6)"
        );
        assert_eq!((ins.record.wins, ins.record.losses), (10, 10));
        assert_eq!(
            ins.matchups.by_spec[0].score.n, 20,
            "matchups include v5 + v6"
        );
        assert_eq!(ins.habits.scored_rounds, 10, "habits count v6 rounds only");
        assert_eq!(ins.habits.older_rule_rounds, 10);
        assert_eq!(ins.trend.scored_rounds, 10, "trend counts v6 rounds only");
        assert_eq!(ins.trend.older_rule_rounds, 10);
        assert!(
            ins.trend.verdict.is_none(),
            "10 v5 + 10 v6 rounds must NOT combine to emit a false Worsening verdict"
        );
        assert!((ins.trend.overall_rate.unwrap() - 2.0).abs() < 1e-6);
        assert_eq!(
            ins.habits.top.as_ref().unwrap().title,
            "Big button on a sealed target"
        );
        assert!(
            ins.habits
                .rows
                .iter()
                .any(|h| h.title == "Control on a walled target" && h.rounds == 10)
        );
    }

    #[test]
    fn n5_separates_v5_and_wave1_kicks_tempo_and_trends_from_current_rules() {
        // Wave 2 test #6 + N5: v5 (5,0) and Wave 1 (6,3) rounds must never mix into
        // Wave 2 (6,4) habits, trends, kicks (I5), or tempo (I6).
        let mk_kick_round = |id: &str, rules: (i32, u32), landed: bool, ready_ms: u32| {
            let mut r = mk_round(
                "12/14/2026 12:00:00.000-8",
                "3v3",
                Outcome::Win,
                vec![mk_spec(64, "Mage", "Frost")],
            );
            r.id = id.into();
            r.rules = rules;
            r.kicks = vec![Kick {
                at_ms: 10_000,
                spell: if rules.0 == 5 {
                    "Axe Toss"
                } else {
                    "Counter Shot"
                }
                .into(),
                landed,
                ..Default::default()
            }];
            r.cooldowns = vec![Cooldown {
                spell: "Scatter Shot".into(),
                category: "control".into(),
                ready_unused_ms: Some(ready_ms),
                cd_ms: 30_000,
                ..Default::default()
            }];
            r.trinkets = vec![Trinket {
                at_ms: 20_000,
                removed: vec!["Kidney Shot".into()],
            }];
            mk_match(id, "12/14/2026 12:00:00.000-8", "3v3", vec![r])
        };

        let mut all = Vec::new();
        for i in 0..5 {
            all.push(mk_kick_round(&format!("v5-{i}"), (5, 0), false, 90_000));
        }
        for i in 0..5 {
            all.push(mk_kick_round(
                &format!("w1-{i}"),
                (RULE_VERSION, DATA_REVISION - 1),
                false,
                80_000,
            ));
        }
        for i in 0..5 {
            all.push(mk_kick_round(
                &format!("w2-{i}"),
                (RULE_VERSION, DATA_REVISION),
                true,
                20_000,
            ));
        }

        let ins = insights(&all, None, None, TimeWindow::All, ref_now_ms());
        assert_eq!(ins.scored_rounds, 15, "overall record counts all 15 rounds");
        assert_eq!(
            ins.kicks.older_rule_rounds, 10,
            "5 v5 + 5 Wave 1 rounds excluded from I5"
        );
        assert_eq!((ins.kicks.landed, ins.kicks.attempts), (5, 5));
        assert_eq!(ins.kicks.spell_name.as_deref(), Some("Counter Shot"));
        assert!((ins.kicks.accuracy_pct.unwrap() - 100.0).abs() < 1e-6);

        assert_eq!(
            ins.tempo.older_rule_rounds, 10,
            "5 v5 + 5 Wave 1 rounds excluded from I6"
        );
        assert_eq!(ins.tempo.valid_rounds, 5);
        assert_eq!(ins.tempo.medallion_uses, 5);
        assert!((ins.tempo.avg_control_ready_pct.unwrap() - 20.0).abs() < 1e-6);

        assert_eq!(ins.trend.older_rule_rounds, 10);
        assert_eq!(ins.trend.scored_rounds, 5);
        assert!(ins.trend.verdict.is_none());
    }

    #[test]
    fn r24_shuffle_repeats_counts_tier1_slips_only_with_four_plus_rounds() {
        let mk_slip = |rule: &str| Slip {
            rule: rule.into(),
            at_ms: 15_000,
            impact: MistakeImpact::High,
            confidence: "High".into(),
            spell_id: 1833,
            spell_name: "Cheap Shot".into(),
            target: None,
            fact: "Slip fact.".into(),
            tip: "Slip tip.".into(),
        };
        let mk_shuf_round = |slips: Vec<Slip>| {
            let mut r = mk_round(
                "12/14/2026 12:00:00.000-8",
                "Shuffle",
                Outcome::Loss,
                vec![],
            );
            r.rules = (RULE_VERSION, DATA_REVISION);
            r.slips = slips;
            r
        };

        // 1. Only 3 complete rounds -> suppressed even if Tier 1 repeats in all 3.
        let m3 = mk_match(
            "shuf-3",
            "12/14/2026 12:00:00.000-8",
            "Shuffle",
            vec![
                mk_shuf_round(vec![mk_slip("ctl.walled")]),
                mk_shuf_round(vec![mk_slip("ctl.walled")]),
                mk_shuf_round(vec![mk_slip("ctl.walled")]),
            ],
        );
        assert!(
            insights(&[m3], None, None, TimeWindow::All, ref_now_ms())
                .shuffle_repeats
                .is_empty()
        );

        // 2. 6 complete rounds: Tier 1 `ctl.walled` in 3 rounds fires; Tier 2 `cd.shelf` in all 6 is ignored!
        let m6 = mk_match(
            "shuf-6",
            "12/14/2026 12:00:00.000-8",
            "Shuffle",
            vec![
                mk_shuf_round(vec![mk_slip("ctl.walled"), mk_slip("cd.shelf")]),
                mk_shuf_round(vec![mk_slip("cd.shelf")]),
                mk_shuf_round(vec![mk_slip("ctl.walled"), mk_slip("cd.shelf")]),
                mk_shuf_round(vec![mk_slip("cd.shelf")]),
                mk_shuf_round(vec![mk_slip("ctl.wakeup"), mk_slip("cd.shelf")]),
                mk_shuf_round(vec![
                    mk_slip("ctl.walled"),
                    mk_slip("ctl.wakeup"),
                    mk_slip("cd.shelf"),
                ]),
            ],
        );
        let ins = insights(&[m6], None, None, TimeWindow::All, ref_now_ms());
        assert_eq!(ins.shuffle_repeats.len(), 2);
        assert!(
            ins.shuffle_repeats
                .iter()
                .any(|s| s.rule == "ctl.walled" && s.rounds_hit == 3 && s.total_rounds == 6)
        );
        assert!(
            ins.shuffle_repeats
                .iter()
                .any(|s| s.rule == "ctl.wakeup" && s.rounds_hit == 2 && s.consecutive_end)
        );
        assert!(ins.shuffle_repeats.iter().all(|s| s.rule != "cd.shelf"));
    }
}
