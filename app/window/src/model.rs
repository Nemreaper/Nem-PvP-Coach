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
    /// Formatted target label (`"Enemy <ShortSpec>"`, `"Ally <ShortSpec>"`, `"You"`, or `"Unknown"`
    /// on legacy/non-roster targeted rows). `None` for inherently non-targeted rules.
    pub target: Option<String>,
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

fn format_participant(p: &engine::Participant) -> String {
    match p.side {
        Side::Owner => "You".into(),
        Side::Ally => format!("Ally {}", short_label(&p.spec)),
        Side::Enemy => format!("Enemy {}", short_label(&p.spec)),
    }
}

fn is_always_targeted_rule(slug: &str) -> bool {
    matches!(
        slug,
        "ctl.walled"
            | "ctl.wakeup"
            | "ctl.stacked"
            | "ctl.empty"
            | "clr.linger"
            | "clr.slow"
            | "clr.curse"
            | "clr.curse_slow"
            | "clr.haven"
            | "clr.haven_slow"
            | "brst.sealed"
            | "brst.bounce"
            | "brst.evade"
            | "brst.parry"
            | "brst.mitigated"
            | "death.d3"
            | "kick.miss"
    )
}

fn is_never_targeted_rule(slug: &str) -> bool {
    matches!(
        slug,
        "death.d1"
            | "death.d2"
            | "trk.calm"
            | "sav.redline"
            | "sav.avoid_cc"
            | "cd.unused"
            | "cd.shelf"
            | "brst.solo"
    )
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
        let target = if is_never_targeted_rule(&m.rule_slug) {
            None
        } else if let Some(p) = &m.target {
            Some(format_participant(p))
        } else if is_always_targeted_rule(&m.rule_slug) {
            Some("Unknown".into())
        } else {
            None
        };
        Self {
            at_ms: m.at_ms,
            cat: m.category.into(),
            impact: m.impact.into(),
            text: m.text,
            tip: m.tip,
            tag: m.short_tag,
            spell: m.spell,
            who,
            target,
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

    /// Canonical `MistakeTimeKind` mapping for video anchor & lead-in resolution (`G9`, `G10`).
    pub fn time_kind(&self) -> engine::local_replays::MistakeTimeKind {
        use engine::local_replays::MistakeTimeKind;
        match self.rule.as_deref() {
            Some("cd.unused") => MistakeTimeKind::RoundSpan,
            Some("cd.shelf") => MistakeTimeKind::WindowEnd,
            Some("death.d1" | "death.d2" | "death.d3" | "trk.held") => MistakeTimeKind::DeathWindow,
            _ if !self.member_keys.is_empty()
                && self
                    .member_keys
                    .iter()
                    .any(|(slug, _)| slug.starts_with("death.")) =>
            {
                MistakeTimeKind::DeathWindow
            }
            _ => MistakeTimeKind::PointInTime,
        }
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

    #[test]
    fn t01_target_formatting_legacy_unknown_and_non_targeted_omission() {
        let enemy_mage = engine::Participant {
            side: Side::Enemy,
            slot: 1,
            spec: engine::Spec {
                id: 64,
                class: "Mage".into(),
                name: "Frost".into(),
            },
        };
        let owner_p = engine::Participant {
            side: Side::Owner,
            slot: 1,
            spec: engine::Spec {
                id: 254,
                class: "Hunter".into(),
                name: "Marksmanship".into(),
            },
        };
        let r = Round {
            id: "r-target-fmt".into(),
            kicks: vec![
                // Legacy/non-roster kick without target_participant -> "Unknown" (C6, B4)
                engine::Kick {
                    at_ms: 10_000,
                    spell: "Counter Shot".into(),
                    target: enemy_mage.spec.clone(),
                    target_participant: None,
                    landed: false,
                    reason: "The kick was late by 40 ms after Polymorph completed.".into(),
                    precognition: false,
                    outcome: Some(engine::KickOutcome::Late {
                        spell: "Polymorph".into(),
                        late_ms: 40,
                    }),
                },
                // Roster kick with target_participant -> "Enemy Frost Mage"
                engine::Kick {
                    at_ms: 20_000,
                    spell: "Counter Shot".into(),
                    target: enemy_mage.spec.clone(),
                    target_participant: Some(enemy_mage.clone()),
                    landed: false,
                    reason: "The kick was late by 40 ms after Polymorph completed.".into(),
                    precognition: false,
                    outcome: Some(engine::KickOutcome::Late {
                        spell: "Polymorph".into(),
                        late_ms: 40,
                    }),
                },
            ],
            death_findings: vec![engine::DeathFinding {
                rule: engine::DeathRule::D2,
                actor: owner_p.clone(),
                victim: owner_p,
                spell_id: 186265,
                spell: "Aspect of the Turtle".into(),
                lethal_source: "Chaos Bolt".into(),
                distance_yd: None,
                finding: Finding {
                    round: 1,
                    at_ms: 40_000,
                    fact: "Turtle ready when you died.".into(),
                    tip: "Use Turtle.".into(),
                    confidence: "High".into(),
                    ..Default::default()
                },
            }],
            slips: vec![engine::Slip {
                rule: "sav.redline".into(),
                at_ms: 30_000,
                impact: MistakeImpact::Opportunity,
                confidence: "Medium".into(),
                spell_id: 109304,
                spell_name: "Exhilaration".into(),
                target: None,
                fact: "Stayed under 35%.".into(),
                tip: "Use Exhilaration.".into(),
            }],
            ..Default::default()
        };
        let list = mistakes(&r, false);
        let legacy_kick = list.iter().find(|m| m.at_ms == 10_000).unwrap();
        assert_eq!(
            legacy_kick.target.as_deref(),
            Some("Unknown"),
            "C6/B4: legacy/non-roster Kick must render Unknown, never '(slot unknown)'"
        );
        let roster_kick = list.iter().find(|m| m.at_ms == 20_000).unwrap();
        assert_eq!(roster_kick.target.as_deref(), Some("Enemy Frost Mage"));
        let death_d2 = list
            .iter()
            .find(|m| m.rule.as_deref() == Some("death.d2"))
            .unwrap();
        assert_eq!(death_d2.target, None, "death.d2 is non-targeted");
        let redline = list
            .iter()
            .find(|m| m.rule.as_deref() == Some("sav.redline"))
            .unwrap();
        assert_eq!(redline.target, None, "sav.redline is non-targeted");
    }

    #[test]
    fn t01_mistake_time_kind_canonical_rule_and_grouped_death_mapping() {
        use engine::local_replays::MistakeTimeKind;

        let make = |rule: Option<&str>, member_keys: Vec<(&str, &str)>| Mistake {
            at_ms: 42_000,
            cat: Cat::Survival,
            impact: Impact::Critical,
            text: "Fact.".into(),
            tip: "Tip.".into(),
            tag: "TAG".into(),
            spell: None,
            who: None,
            target: None,
            rule: rule.map(ToOwned::to_owned),
            confidence: "High".into(),
            dismissed: false,
            triple_count: 1,
            member_keys: member_keys
                .into_iter()
                .map(|(r, f)| (r.into(), f.into()))
                .collect(),
            grouped_text: None,
        };

        assert_eq!(
            make(Some("cd.unused"), vec![]).time_kind(),
            MistakeTimeKind::RoundSpan
        );
        assert_eq!(
            make(Some("cd.shelf"), vec![]).time_kind(),
            MistakeTimeKind::WindowEnd
        );
        for slug in ["death.d1", "death.d2", "death.d3", "trk.held"] {
            assert_eq!(
                make(Some(slug), vec![]).time_kind(),
                MistakeTimeKind::DeathWindow,
                "{slug} must map to DeathWindow"
            );
        }
        // Grouped owner death card with non-death top slug or generic rule still maps to DeathWindow
        assert_eq!(
            make(
                Some("other"),
                vec![("death.d2", "Turtle ready."), ("trk.held", "Trinket held.")]
            )
            .time_kind(),
            MistakeTimeKind::DeathWindow
        );
        // Non-death grouped/single rules and None map to PointInTime
        assert_eq!(
            make(Some("kick.miss"), vec![]).time_kind(),
            MistakeTimeKind::PointInTime
        );
        assert_eq!(
            make(Some("ctl.walled"), vec![("ctl.walled", "Walled.")]).time_kind(),
            MistakeTimeKind::PointInTime
        );
        assert_eq!(make(None, vec![]).time_kind(), MistakeTimeKind::PointInTime);
    }
}
