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
    /// What to do next match. May be empty.
    pub tip: String,
    /// Short words for the timeline tag.
    pub tag: String,
    /// The ability the finding is about, when there is one.
    pub spell: Option<String>,
    /// Set for another player's mistake.
    pub who: Option<String>,
    /// Canonical Nem rule slug for calibration and grouping.
    pub rule: Option<String>,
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
}

/// The finding being looked at: the picked one, else the first at that moment.
pub fn selected<'a>(list: &'a [Mistake], pick: Option<&str>, at_ms: u32) -> Option<&'a Mistake> {
    list.iter()
        .find(|m| pick == Some(m.key().as_str()))
        .or_else(|| list.iter().find(|m| m.at_ms == at_ms))
}

/// One round's mistake feed projected directly from `engine::round_mistakes`.
pub fn mistakes(r: &Round, lobby: bool) -> Vec<Mistake> {
    engine::round_mistakes(r, lobby)
        .into_iter()
        .map(Mistake::from_engine)
        .collect()
}

/// The owner's mistakes over a whole match.
pub fn count(m: &Match) -> usize {
    m.rounds
        .iter()
        .map(|r| engine::round_mistakes(r, false).len())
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
