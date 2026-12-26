//! Thin presentation styling mapper over `engine::round_mistakes`.
use crate::{theme::*, util::short_label};
use eframe::egui::Color32;
use engine::{Match, MistakeCategory, MistakeImpact, Round, RoundMistake, Side};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cat {
    Interrupt,
    Control,
    Survival,
    Trinket,
    Pressure,
}

impl From<MistakeCategory> for Cat {
    fn from(c: MistakeCategory) -> Self {
        match c {
            MistakeCategory::Interrupt => Self::Interrupt,
            MistakeCategory::Control => Self::Control,
            MistakeCategory::Survival => Self::Survival,
            MistakeCategory::Trinket => Self::Trinket,
            MistakeCategory::Pressure => Self::Pressure,
        }
    }
}

impl Cat {
    pub fn label(self) -> &'static str {
        match self {
            Cat::Interrupt => "INTERRUPT",
            Cat::Control => "CONTROL",
            Cat::Survival => "SURVIVAL",
            Cat::Trinket => "TRINKET",
            Cat::Pressure => "PRESSURE",
        }
    }
    pub fn color(self) -> Color32 {
        match self {
            Cat::Interrupt => ORANGE_HI,
            Cat::Control => INFO,
            Cat::Survival => LOSS,
            Cat::Trinket => GOLD,
            Cat::Pressure => INK2,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Impact {
    Critical,
    High,
    Opportunity,
}

impl From<MistakeImpact> for Impact {
    fn from(i: MistakeImpact) -> Self {
        match i {
            MistakeImpact::Critical => Self::Critical,
            MistakeImpact::High => Self::High,
            MistakeImpact::Opportunity => Self::Opportunity,
        }
    }
}

impl Impact {
    pub fn rank(self) -> u8 {
        match self {
            Impact::Critical => 0,
            Impact::High => 1,
            Impact::Opportunity => 2,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Impact::Critical => "CRITICAL",
            Impact::High => "HIGH IMPACT",
            Impact::Opportunity => "OPPORTUNITY",
        }
    }
    pub fn color(self) -> Color32 {
        match self {
            Impact::Critical => LOSS,
            Impact::High => ORANGE_HI,
            Impact::Opportunity => INFO,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Mistake {
    pub at_ms: u32,
    pub cat: Cat,
    pub impact: Impact,
    /// One factual sentence.
    pub text: String,
    /// What to do next match.
    pub tip: String,
    /// Short words for the timeline tag.
    pub tag: String,
    /// The ability the finding is about, when there is one.
    pub spell: Option<String>,
    /// Set for another player's mistake.
    pub who: Option<String>,
    /// Canonical Nem rule slug for calibration and grouping.
    pub rule: Option<String>,
    /// Confidence label (`"High"`, `"Medium"`, or `"Low"`).
    pub confidence: String,
    /// True when dismissed locally via `CalibrationVerdict::NotFair`.
    pub dismissed: bool,
    /// Owner-only pre-exclusion count sharing `(round_id, at_ms, rule)`.
    pub triple_count: u32,
    /// Individual unmuted `(rule_slug, fact)` member keys represented by a grouped owner death card.
    pub member_keys: Vec<(String, String)>,
    /// Regrouped card text for an all-individually-dismissed death group (`F1`).
    pub grouped_text: Option<String>,
}

impl Mistake {
    fn from_engine(m: RoundMistake) -> Self {
        let who = m.actor.map(|p| {
            let side = if p.side == Side::Ally {
                "Ally"
            } else {
                "Enemy"
            };
            format!("{side} {}", short_label(&p.spec))
        });
        Self {
            at_ms: m.at_ms,
            cat: m.category.into(),
            impact: m.impact.into(),
            text: m.text,
            tip: m.tip,
            tag: m.short_tag,
            spell: m.spell,
            who,
            rule: Some(m.rule_slug),
            confidence: m.confidence,
            dismissed: m.dismissed,
            triple_count: m.triple_count,
            member_keys: m.member_keys,
            grouped_text: m.grouped_text,
        }
    }

    /// Tells apart findings that share a second.
    pub fn key(&self) -> String {
        format!(
            "{}|{}|{}",
            self.at_ms,
            self.who.as_deref().unwrap_or(""),
            self.text
        )
    }

    /// Stable identity `(at_ms, rule, text)` for anchored verdict-strip resolution.
    pub fn identity(&self) -> (u32, String, String) {
        (
            self.at_ms,
            self.rule.clone().unwrap_or_else(|| "other".into()),
            self.text.clone(),
        )
    }
}

/// The finding being looked at: the picked one, else the first at that moment.
#[cfg(test)]
pub fn selected<'a>(list: &'a [Mistake], pick: Option<&str>, at_ms: u32) -> Option<&'a Mistake> {
    list.iter()
        .find(|m| pick == Some(m.key().as_str()))
        .or_else(|| list.iter().find(|m| m.at_ms == at_ms))
}

/// Resolve the anchored Review verdict-strip selection from the full unmuted list (`all_unmuted`)
/// by stable identity `(at_ms, rule, text)` so clicking `Not fair` keeps the strip anchored on
/// that exact row (never jumping to a sibling).
///
/// G1-D2: When dismissing the last active lower-ranked save in a partially dismissed legacy death
/// group causes the group to project the top-ranked save instead, fall back to matching the
/// dismissed row with matching `at_ms` whose `member_keys` contains `(selected.rule, selected.text)`.
pub fn resolve_anchored_selection<'a>(
    all_unmuted: &'a [Mistake],
    active_visible: &'a [Mistake],
    pick: Option<&str>,
    pick_identity: Option<&(u32, String, String)>,
    at_ms: u32,
) -> Option<&'a Mistake> {
    if let Some((id_at, id_rule, id_text)) = pick_identity {
        // 1. Direct exact identity `(at_ms, rule, text)` (prefer matching `pick` key if owner+lobby tie).
        let exact_matches = || {
            all_unmuted.iter().filter(|m| {
                m.at_ms == *id_at
                    && m.rule.as_deref().unwrap_or("other") == id_rule.as_str()
                    && m.text == *id_text
            })
        };
        if let Some(m) = exact_matches()
            .find(|m| pick == Some(m.key().as_str()))
            .or_else(|| exact_matches().next())
        {
            return Some(m);
        }
        // 2. G1-D2 fallback: dismissed row with matching `at_ms` whose `member_keys` contains `(rule, text)`.
        if let Some(m) = all_unmuted.iter().find(|m| {
            m.dismissed
                && m.at_ms == *id_at
                && m.member_keys
                    .iter()
                    .any(|(mr, mf)| mr == id_rule && mf == id_text)
        }) {
            return Some(m);
        }
        // 3. Post-restore continuity: re-grouped active row whose `member_keys` contains `(rule, text)`.
        if let Some(m) = all_unmuted.iter().find(|m| {
            m.at_ms == *id_at
                && m.member_keys
                    .iter()
                    .any(|(mr, mf)| mr == id_rule && mf == id_text)
        }) {
            return Some(m);
        }
    }
    if let Some(k) = pick
        && let Some(m) = all_unmuted.iter().find(|m| m.key() == k)
    {
        return Some(m);
    }
    active_visible
        .iter()
        .find(|m| m.at_ms == at_ms)
        .or_else(|| {
            all_unmuted
                .iter()
                .find(|m| !m.dismissed && m.at_ms == at_ms)
        })
}

fn sort_mistakes(list: &mut [Mistake]) {
    list.sort_by_key(|m| (m.impact.rank(), m.at_ms));
}

/// One round's unmuted mistake feed including locally dismissed owner rows (`dismissed = true`),
/// sorted deterministically by `(impact DESC [Critical -> High -> Opportunity], at_ms ASC)`.
pub fn mistakes_with_dismissed(
    r: &Round,
    lobby: bool,
    filter: &engine::MistakeFilter,
) -> Vec<Mistake> {
    let mut out: Vec<Mistake> = engine::round_mistakes_with_dismissed(r, lobby, filter)
        .into_iter()
        .map(Mistake::from_engine)
        .collect();
    sort_mistakes(&mut out);
    out
}

/// Active (unmuted, undismissed) mistake feed sorted by Impact then timestamp.
pub fn mistakes_filtered(r: &Round, lobby: bool, filter: &engine::MistakeFilter) -> Vec<Mistake> {
    let mut out: Vec<Mistake> = engine::round_mistakes_filtered(r, lobby, filter)
        .into_iter()
        .map(Mistake::from_engine)
        .collect();
    sort_mistakes(&mut out);
    out
}

/// One round's mistake feed projected directly from `engine::round_mistakes`.
#[cfg(test)]
pub fn mistakes(r: &Round, lobby: bool) -> Vec<Mistake> {
    mistakes_filtered(r, lobby, &engine::MistakeFilter::default())
}

/// Active owner mistake count over a whole match with `filter` applied.
pub fn count_filtered(m: &Match, filter: &engine::MistakeFilter) -> usize {
    m.rounds
        .iter()
        .map(|r| engine::round_mistakes_filtered(r, false, filter).len())
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::Finding;

    #[test]
    fn findings_in_the_same_second_are_told_apart() {
        let r = Round {
            findings: vec![
                Finding {
                    at_ms: 87_251,
                    fact: "No Scatter Shot cast was logged in 87 s of combat.".into(),
                    tip: "Tip.".into(),
                    ..Default::default()
                },
                Finding {
                    at_ms: 87_251,
                    fact: "Took 5 damage.".into(),
                    tip: "Tip.".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let list = mistakes(&r, false);
        let second = list[1].key();
        assert_ne!(list[0].key(), second);
        assert_eq!(
            selected(&list, Some(&second), 87_251).unwrap().key(),
            second
        );
        assert_eq!(selected(&list, None, 87_251).unwrap().key(), list[0].key());
        assert_eq!(
            selected(&list, Some("gone"), 87_251).unwrap().key(),
            list[0].key()
        );
    }
}
