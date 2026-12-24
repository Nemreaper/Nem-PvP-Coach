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
    /// Canonical Nem rule slug for calibration and grouping.
    pub rule: Option<String>,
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

/// A round total: `2 of 3 kicks interrupted a cast.` The engine dates it at a kick that
/// worked, so it is never shown as a moment.
fn summary(fact: &str) -> bool {
    fact.contains(" kicks interrupted a cast")
}

/// Plain 5-second killing-blow damage recaps are summaries shown in Deaths, not mistakes.
fn death_recap(fact: &str) -> bool {
    fact.contains(" effective damage in the last five seconds.")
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
        rule: Some("kick.miss".into()),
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
        rule: Some("other".into()),
    };
    if let Some(d) = death {
        out.cat = Cat::Survival;
        out.impact = Impact::Critical;
        out.tag = format!("{} READY", d.spell.to_uppercase());
        out.spell = Some(d.spell.clone());
        out.rule = Some(match d.rule {
            engine::DeathRule::D1 => "death.d1".into(),
            engine::DeathRule::D2 => "death.d2".into(),
            engine::DeathRule::D3 => "death.d3".into(),
        });
        return out;
    }
    if let Some((spell, n)) = unused(&f.fact) {
        out.cat = Cat::Control;
        out.text = format!("{spell} was never cast in {n} s of combat.");
        out.tag = format!("{} UNUSED", spell.to_uppercase());
        out.spell = Some(spell.into());
        out.rule = Some("cd.unused".into());
    } else if let Some(k) = r
        .kicks
        .iter()
        .find(|k| !k.landed && k.at_ms == f.at_ms && f.fact.contains(&k.spell))
    {
        out = missed(k, f.tip.clone());
    } else if f.fact.contains("Medallion") {
        out.cat = Cat::Trinket;
        out.tag = "TRINKET".into();
        out.rule = Some("trk.followup".into());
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
    let mut emitted_kicks = vec![false; r.kicks.len()];
    let findings_src = if !r.all_findings.is_empty() {
        &r.all_findings
    } else {
        &r.findings
    };
    for f in findings_src {
        let listed = r.death_findings.iter().any(|d| d.finding.fact == f.fact)
            || r.slips.iter().any(|sl| sl.fact == f.fact);
        // Medallion findings without a tip only state that it was used.
        let bare = f.fact.contains("Medallion") && f.tip.is_empty();
        // Plain death damage recaps are summaries, not preventable mistakes.
        let recap = death_recap(&f.fact);
        if summary(&f.fact) || listed || bare || recap {
            continue;
        }
        if let Some((ki, k)) = r.kicks.iter().enumerate().find(|(ki, k)| {
            !emitted_kicks[*ki] && !k.landed && k.at_ms == f.at_ms && f.fact.contains(&k.spell)
        }) {
            emitted_kicks[ki] = true;
            out.push(missed(k, f.tip.clone()));
        } else {
            out.push(mistake(r, f, None));
        }
    }
    let total_kicks = r.kicks.len();
    let landed_kicks = r.kicks.iter().filter(|k| k.landed).count();
    let low_kick_accuracy = total_kicks > 0 && landed_kicks * 4 < total_kicks * 3;
    for (ki, k) in r.kicks.iter().enumerate() {
        if k.landed || emitted_kicks[ki] {
            continue;
        }
        if low_kick_accuracy || k.precognition || k.reason.contains("late by ") {
            out.push(missed(k, String::new()));
        }
    }
    for sl in &r.slips {
        let cat = if sl.rule.starts_with("ctl.") || sl.rule.starts_with("clr.") || sl.rule.starts_with("cd.") {
            Cat::Control
        } else if sl.rule.starts_with("trk.") {
            Cat::Trinket
        } else if sl.rule.starts_with("sav.") {
            Cat::Survival
        } else {
            Cat::Pressure
        };
        let impact = match sl.impact {
            engine::MistakeImpact::Critical => Impact::Critical,
            engine::MistakeImpact::High => Impact::High,
            engine::MistakeImpact::Opportunity => Impact::Opportunity,
        };
        let tag = match sl.rule.as_str() {
            "ctl.walled" => "WALLED",
            "ctl.wakeup" => "WOKE CC",
            "ctl.stacked" => "STACKED",
            "ctl.empty" => "EMPTY CC",
            "trk.calm" => "CALM TRINKET",
            "clr.linger" => "NO CLEANSE",
            "clr.slow" => "SLOW CLEANSE",
            "clr.haven" => "SANCTUARY",
            "sav.redline" => "LOW HP SAVE",
            "sav.double" => "DOUBLE SAVE",
            "cd.shelf" => "SHELVED CD",
            "brst.sealed" => "SEALED",
            "brst.bounce" => "REFLECTED",
            "brst.evade" => "AVOIDED",
            "brst.solo" => "SOLO BURST",
            _ => "SLIP",
        };
        out.push(Mistake {
            at_ms: sl.at_ms,
            cat,
            impact,
            text: sl.fact.clone(),
            tip: sl.tip.clone(),
            tag: tag.into(),
            spell: None,
            who: None,
            rule: Some(sl.rule.clone()),
        });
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

#[cfg(test)]
mod tests {
    use super::*;
    use engine::{Death, DeathRule, Participant, Spec};
    use std::collections::BTreeMap;

    #[test]
    fn unpreventable_death_is_not_a_mistake() {
        let r = Round {
            death: Some(Death {
                at_ms: 92_000,
                damage: BTreeMap::from([("Marksmanship Hunter · Aimed Shot".into(), 250_000)]),
                ..Default::default()
            }),
            findings: vec![finding(
                92_000,
                "Marksmanship Hunter · Aimed Shot dealt 250000 effective damage in the last five seconds. Absorbed damage and overkill are excluded.",
            )],
            ..Default::default()
        };
        assert!(
            mistakes(&r, false).is_empty(),
            "plain 5s killing-blow recap must not appear in Mistakes"
        );
        assert_eq!(
            mistakes(&r, false).len(),
            engine::actionable_mistakes(&r).len(),
            "window mistakes must match engine::actionable_mistakes (0)"
        );
        let m = Match {
            rounds: vec![r],
            ..Default::default()
        };
        assert_eq!(count(&m), 0, "unpreventable death must not trip Has Mistakes");
    }

    #[test]
    fn preventable_death_stays_critical_survival_mistake() {
        let owner = Participant {
            side: Side::Owner,
            slot: 1,
            spec: Spec {
                id: 256,
                class: "Priest".into(),
                name: "Discipline".into(),
            },
        };
        let death_finding = DeathFinding {
            rule: DeathRule::D2,
            actor: owner.clone(),
            victim: owner,
            spell_id: 33206,
            spell: "Pain Suppression".into(),
            lethal_source: "Aimed Shot".into(),
            distance_yd: None,
            finding: Finding {
                round: 1,
                at_ms: 92_000,
                fact: "Pain Suppression was estimated ready for you when you died after Aimed Shot."
                    .into(),
                tip: "Check whether Pain Suppression could have covered the final Aimed Shot hit."
                    .into(),
                confidence: "High".into(),
            },
        };
        let r = Round {
            death: Some(Death {
                at_ms: 92_000,
                damage: BTreeMap::from([("Marksmanship Hunter · Aimed Shot".into(), 250_000)]),
                ..Default::default()
            }),
            death_findings: vec![death_finding],
            findings: vec![finding(
                92_000,
                "Marksmanship Hunter · Aimed Shot dealt 250000 effective damage in the last five seconds. Absorbed damage and overkill are excluded.",
            )],
            ..Default::default()
        };
        let list = mistakes(&r, false);
        assert_eq!(list.len(), 1);
        assert_eq!((list[0].cat, list[0].impact), (Cat::Survival, Impact::Critical));
        assert_eq!(list[0].spell.as_deref(), Some("Pain Suppression"));
        assert_eq!(list[0].tag, "PAIN SUPPRESSION READY");
        assert_eq!(list.len(), engine::actionable_mistakes(&r).len());
        let m = Match {
            rounds: vec![r],
            ..Default::default()
        };
        assert_eq!(count(&m), 1);
    }

    #[test]
    fn more_than_three_slips_all_render_and_match_actionable_mistakes() {
        let mut r = Round::default();
        for i in 0..4u32 {
            let fact = format!("Cheap Shot did nothing (#{i}). Target had already taken two stuns.");
            let tip = "Wait for stun reset.".to_string();
            r.slips.push(engine::Slip {
                rule: "ctl.walled".into(),
                at_ms: 10_000 + i * 1000,
                impact: engine::MistakeImpact::High,
                confidence: "High".into(),
                spell_id: 1833,
                target: None,
                fact: fact.clone(),
                tip: tip.clone(),
            });
            if i < 3 {
                r.findings.push(Finding {
                    round: 1,
                    at_ms: 10_000 + i * 1000,
                    fact,
                    confidence: "High".into(),
                    tip,
                });
            }
        }
        let list = mistakes(&r, false);
        assert_eq!(list.len(), 4, "all 4 slips must appear without double-counting");
        assert_eq!(
            list.len(),
            engine::actionable_mistakes(&r).len(),
            "window model must match engine::actionable_mistakes"
        );
        assert!(list.iter().all(|m| m.cat == Cat::Control && m.tag == "WALLED"));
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
    fn p3_zero_of_four_and_truncated_findings_derive_missed_kicks_from_r_kicks() {
        // 0 of 4 kicks with NO summary finding at all still yields 4 missed-kick mistakes.
        let r_zero = Round {
            kicks: vec![
                kick(1000, false),
                kick(2000, false),
                kick(3000, false),
                kick(4000, false),
            ],
            findings: vec![],
            ..Default::default()
        };
        let found = mistakes(&r_zero, false);
        assert_eq!(found.len(), 4);
        assert_eq!(found.len(), engine::actionable_mistakes(&r_zero).len());
        assert_eq!(
            found.iter().map(|m| m.at_ms).collect::<Vec<_>>(),
            [1000, 2000, 3000, 4000]
        );

        // Round with 3 unrelated findings (simulating rows.truncate(3) dropping kick summary)
        // still counts all missed kicks accurately.
        let r_crowded = Round {
            kicks: vec![
                kick(10_000, true),
                kick(20_000, false),
                kick(30_000, false),
                kick(40_000, false),
            ],
            findings: vec![
                finding(15_000, "No Scatter Shot cast was logged in 90 s of combat."),
                finding(25_000, "Kidney Shot ended at Medallion use."),
                finding(35_000, "No Binding Shot cast was logged in 90 s of combat."),
            ],
            ..Default::default()
        };
        let found_crowded = mistakes(&r_crowded, false);
        let kick_times: Vec<u32> = found_crowded
            .iter()
            .filter(|m| m.cat == Cat::Interrupt)
            .map(|m| m.at_ms)
            .collect();
        assert_eq!(kick_times, [20_000, 30_000, 40_000]);
        assert_eq!(
            found_crowded.len(),
            engine::actionable_mistakes(&r_crowded).len()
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

    #[test]
    fn p1_2_all_findings_untruncated_counts_all_mistakes_while_cards_cap_at_three() {
        let mut r = Round {
            complete: true,
            active_ms: 90_000,
            duration_ms: 90_000,
            ..Default::default()
        };
        let f1 = finding(10_000, "No Scatter Shot cast was logged in 90 s of combat.");
        let f2 = finding(20_000, "No Binding Shot cast was logged in 90 s of combat.");
        let f3 = finding(30_000, "Kidney Shot ended at Medallion use.");
        let f4 = finding(40_000, "No Freezing Trap cast was logged in 90 s of combat.");
        r.findings = vec![f1.clone(), f2.clone(), f3.clone()];
        r.all_findings = vec![f1, f2, f3, f4];

        assert_eq!(r.findings.len(), 3, "card summary stays capped at 3");
        let list = mistakes(&r, false);
        assert_eq!(list.len(), 4, "Review feed must reflect all >3 mistakes");
        assert_eq!(
            list.len(),
            engine::actionable_mistakes(&r).len(),
            "Review feed count must match Trends actionable_mistakes"
        );
        let m = Match {
            rounds: vec![r],
            ..Default::default()
        };
        assert_eq!(count(&m), 4);
    }
}
