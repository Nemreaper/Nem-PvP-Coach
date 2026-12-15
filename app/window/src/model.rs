//! The mistake feed: the engine's findings, shortened to one sentence each and sorted
//! into categories. The owner's come first. Other players' death findings are added only
//! when the whole lobby is asked for.
use crate::{theme::*, util::*};
use eframe::egui::Color32;
use engine::{DeathFinding, Finding, Kick, Match, Round, Side};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Cat {
    Interrupt,
    Control,
    Survival,
    Trinket,
    Pressure,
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

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Impact {
    Critical,
    High,
    Opportunity,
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
}

impl Mistake {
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

/// `X` and `N` from `No X cast was logged in N s of combat.`
pub fn unused(fact: &str) -> Option<(&str, &str)> {
    let (spell, rest) = fact
        .strip_prefix("No ")?
        .split_once(" cast was logged in ")?;
    Some((spell, rest.split(' ').next().unwrap_or("")))
}

/// Summaries that mostly praise are not mistakes: `4 of 5 kicks interrupted a cast.`
fn filler(fact: &str) -> bool {
    let Some((n, rest)) = fact.split_once(" of ") else {
        return false;
    };
    let m = rest.split(' ').next().and_then(|v| v.parse::<u32>().ok());
    match (n.trim().parse::<u32>(), m) {
        (Ok(n), Some(m)) if rest.contains("kicks interrupted") => n * 4 >= m * 3,
        _ => false,
    }
}

/// A round total: `2 of 3 kicks interrupted a cast.` The engine dates it at a kick that
/// worked, so it is never shown as a moment.
fn summary(fact: &str) -> bool {
    fact.contains(" kicks interrupted a cast")
}

/// One kick that interrupted nothing.
fn missed(k: &Kick, tip: String) -> Mistake {
    let short = kick_short(&k.reason, false);
    let text = if let Some(rest) = short.strip_prefix("Late ") {
        let (ms, what) = rest.split_once("ms after ").unwrap_or((rest, "the cast"));
        let precog = if k.precognition {
            ", giving Precognition"
        } else {
            ""
        };
        format!("{} hit {ms} ms after {what} finished{precog}.", k.spell)
    } else if k.precognition {
        format!("{}: {short}, giving Precognition.", k.spell)
    } else {
        format!("{}: {short}.", k.spell)
    };
    Mistake {
        at_ms: k.at_ms,
        cat: Cat::Interrupt,
        impact: if k.precognition {
            Impact::High
        } else {
            Impact::Opportunity
        },
        text,
        tip,
        tag: kick_tag(&k.reason, k.precognition),
        spell: Some(k.spell.clone()),
        who: None,
    }
}

fn mistake(r: &Round, f: &Finding, death: Option<&DeathFinding>) -> Mistake {
    let mut out = Mistake {
        at_ms: f.at_ms,
        cat: Cat::Pressure,
        impact: Impact::Opportunity,
        text: f.fact.clone(),
        tip: f.tip.clone(),
        tag: String::new(),
        spell: None,
        who: None,
    };
    if let Some(d) = death {
        out.cat = Cat::Survival;
        out.impact = Impact::Critical;
        out.tag = format!("{} READY", d.spell.to_uppercase());
        out.spell = Some(d.spell.clone());
        return out;
    }
    if let Some((spell, n)) = unused(&f.fact) {
        out.cat = Cat::Control;
        out.text = format!("{spell} was never cast in {n} s of combat.");
        out.tag = format!("{} UNUSED", spell.to_uppercase());
        out.spell = Some(spell.into());
    } else if let Some(k) = r
        .kicks
        .iter()
        .find(|k| !k.landed && k.at_ms == f.at_ms && f.fact.contains(&k.spell))
    {
        out = missed(k, f.tip.clone());
    } else if f.fact.contains("damage") {
        out.cat = Cat::Survival;
        out.impact = Impact::Critical;
        out.tag = "DEATH".into();
        out.text = short_death(&f.fact);
    } else if f.fact.contains("Medallion") {
        out.cat = Cat::Trinket;
        out.tag = "TRINKET".into();
    }
    out
}

/// One round's feed, in the order the engine ranked it: the owner's death rules first,
/// then the other findings. `lobby` appends everyone else's death findings.
pub fn mistakes(r: &Round, lobby: bool) -> Vec<Mistake> {
    let mut out: Vec<Mistake> = r
        .death_findings
        .iter()
        .filter(|d| d.actor.side == Side::Owner)
        .map(|d| mistake(r, &d.finding, Some(d)))
        .collect();
    for f in &r.findings {
        let listed = r.death_findings.iter().any(|d| d.finding.fact == f.fact);
        // Medallion findings without a tip only state that it was used.
        let bare = f.fact.contains("Medallion") && f.tip.is_empty();
        if summary(&f.fact) {
            // Flag each miss the engine gave no finding of its own, once.
            if !filler(&f.fact) {
                for k in r.kicks.iter().filter(|k| !k.landed) {
                    let own = r.findings.iter().any(|f| {
                        !summary(&f.fact) && f.at_ms == k.at_ms && f.fact.contains(&k.spell)
                    });
                    if !own {
                        out.push(missed(k, String::new()));
                    }
                }
            }
        } else if !listed && !bare {
            out.push(mistake(r, f, None));
        }
    }
    if lobby {
        for d in r
            .death_findings
            .iter()
            .filter(|d| d.actor.side != Side::Owner)
        {
            let mut m = mistake(r, &d.finding, Some(d));
            let side = if d.actor.side == Side::Ally {
                "Ally"
            } else {
                "Enemy"
            };
            m.who = Some(format!("{side} {}", short_label(&d.actor.spec)));
            out.push(m);
        }
    }
    out
}

/// The owner's mistakes over a whole match.
pub fn count(m: &Match) -> usize {
    m.rounds.iter().map(|r| mistakes(r, false).len()).sum()
}

/// A name under which the same mistake in two matches is one repeat.
#[cfg(test)]
pub fn kind(m: &Mistake) -> String {
    match (m.cat, &m.spell) {
        (Cat::Control, Some(s)) => format!("{s} unused"),
        (Cat::Interrupt, _) if m.tag.starts_with("LATE") => "Kick after the cast finished".into(),
        (Cat::Interrupt, _) if m.tag.contains("PRECOG") => "Kick that gave Precognition".into(),
        (Cat::Interrupt, _) => "Kick that stopped nothing".into(),
        (Cat::Survival, Some(s)) => format!("Died with {s} ready"),
        (Cat::Survival, None) => "Died to a burst".into(),
        (Cat::Trinket, _) => "Medallion, then new control".into(),
        _ => "Other".into(),
    }
}

/// The engine's death sentence with a short number. How damage is counted is explained
/// once, on the Deaths tab. Any other wording is left as it is.
fn short_death(fact: &str) -> String {
    let parts = fact
        .split_once(" effective damage in the last five seconds.")
        .and_then(|(head, _)| head.rsplit_once(" dealt "));
    match parts.and_then(|(source, n)| Some((source, n.parse().ok()?))) {
        Some((source, n)) => format!("{source} dealt {} in your last five seconds.", fmt_k(n)),
        None => fact.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_death_sentence_is_shortened() {
        assert_eq!(
            short_death(
                "Frost Mage · Shatter dealt 162857 effective damage in the last five seconds. Absorbed damage and overkill are excluded."
            ),
            "Frost Mage · Shatter dealt 162.9k in your last five seconds."
        );
        assert_eq!(short_death("Took damage."), "Took damage.");
    }

    fn finding(at_ms: u32, fact: &str) -> Finding {
        Finding {
            at_ms,
            fact: fact.into(),
            tip: "Tip.".into(),
            ..Default::default()
        }
    }

    #[test]
    fn findings_become_short_actionable_cards() {
        let r = Round {
            kicks: vec![Kick {
                at_ms: 100,
                spell: "Counter Shot".into(),
                reason: "The kick was late by 63 ms after Chaos Bolt completed.".into(),
                precognition: true,
                ..Default::default()
            }],
            findings: vec![
                finding(
                    100,
                    "You used Counter Shot on Destruction Warlock. The kick was late by 63 ms after Chaos Bolt completed.",
                ),
                finding(200, "No Scatter Shot cast was logged in 201 s of combat."),
                finding(10, "4 of 5 kicks interrupted a cast."),
                finding(20, "1 of 4 kicks interrupted a cast."),
            ],
            ..Default::default()
        };
        let m = mistakes(&r, false);
        assert_eq!(m.len(), 2, "kick totals are not cards of their own");
        assert_eq!(
            m[0].text,
            "Counter Shot hit 63 ms after Chaos Bolt finished, giving Precognition."
        );
        assert_eq!((m[0].cat, m[0].impact), (Cat::Interrupt, Impact::High));
        assert_eq!(m[1].text, "Scatter Shot was never cast in 201 s of combat.");
        assert_eq!(kind(&m[1]), "Scatter Shot unused");
    }

    fn kick(at_ms: u32, landed: bool) -> Kick {
        Kick {
            at_ms,
            spell: "Counter Shot".into(),
            target: Default::default(),
            landed,
            reason: if landed {
                "Interrupted Unstable Affliction.".into()
            } else {
                "No cast was interrupted.".into()
            },
            precognition: false,
        }
    }

    #[test]
    fn a_kick_total_flags_the_misses_and_never_the_success() {
        let mut r = Round {
            kicks: vec![kick(35_571, true), kick(60_000, true), kick(87_000, false)],
            findings: vec![finding(35_571, "2 of 3 kicks interrupted a cast.")],
            ..Default::default()
        };
        let found = mistakes(&r, false);
        assert_eq!(found.iter().map(|m| m.at_ms).collect::<Vec<_>>(), [87_000]);
        assert_eq!(found[0].cat, Cat::Interrupt);
        // A miss that already has a finding of its own is not flagged twice.
        r.findings
            .push(finding(87_000, "You used Counter Shot on Monk."));
        assert_eq!(mistakes(&r, false).len(), 1);
        // One landed kick out of four: three misses, the success stays unflagged.
        r.kicks = vec![
            kick(1000, true),
            kick(2000, false),
            kick(3000, false),
            kick(4000, false),
        ];
        r.findings = vec![finding(1000, "1 of 4 kicks interrupted a cast.")];
        let found = mistakes(&r, false);
        assert_eq!(
            found.iter().map(|m| m.at_ms).collect::<Vec<_>>(),
            [2000, 3000, 4000]
        );
    }

    #[test]
    fn findings_in_the_same_second_are_told_apart() {
        let r = Round {
            findings: vec![
                finding(87_251, "No Scatter Shot cast was logged in 87 s of combat."),
                finding(87_251, "Took 5 damage."),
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
        // A jump to a time alone takes the first one there, and a vanished pick does too.
        assert_eq!(selected(&list, None, 87_251).unwrap().key(), list[0].key());
        assert_eq!(
            selected(&list, Some("gone"), 87_251).unwrap().key(),
            list[0].key()
        );
    }
}
