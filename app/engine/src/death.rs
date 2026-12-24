//! Evidence for death review. No actor identifiers leave the current segment.
use super::*;
use classes::{DamageKind, DeathSave};
use parse::{Event, EventKind, Player, Segment, UnitId};

/// Highest severity first. D1 is immunity, D2 personal mitigation, D3 an ally save.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub enum DeathRule {
    D1,
    D2,
    D3,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub enum Side {
    Owner,
    Ally,
    Enemy,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Participant {
    pub side: Side,
    /// One-based index in Round.allies (owner included) or Round.enemies.
    pub slot: usize,
    pub spec: Spec,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeathFinding {
    pub rule: DeathRule,
    pub actor: Participant,
    pub victim: Participant,
    pub spell_id: u32,
    pub spell: String,
    pub lethal_source: String,
    /// Horizontal yards from the caster to the relevant target, if recently sampled.
    pub distance_yd: Option<f32>,
    pub finding: Finding,
}

const REACTION: u32 = 750;
const POSITION_AGE: u32 = 1500;

pub(crate) fn who(s: &Segment, id: UnitId) -> Participant {
    let p = &s.players[&id];
    let side = if id == s.me {
        Side::Owner
    } else if p.team == s.players[&s.me].team {
        Side::Ally
    } else {
        Side::Enemy
    };
    let my_guid = s.guids.resolve(id);
    let slot = 1 + s
        .players
        .iter()
        .filter(|&(&k, q)| q.team == p.team && s.guids.resolve(k) < my_guid)
        .count();
    Participant {
        side,
        slot,
        spec: spec(p.spec),
    }
}

fn ready(save: &DeathSave, p: &Player, events: &[Event], actor: UnitId, at: u32) -> bool {
    let cd = if save.modifier != 0 && p.entries.contains(&save.modifier) {
        save.adjusted_ms
    } else {
        save.cd_ms
    };
    let charges = if save.second != 0 && p.entries.contains(&save.second) {
        2
    } else {
        1
    };
    let mut recharges = std::collections::VecDeque::<u32>::new();
    for e in events.iter().filter(|e| e.src == actor && e.cast()) {
        if save.reset != 0 && e.id == save.reset {
            if e.at >= at.saturating_sub(REACTION) {
                return false;
            }
            recharges.clear();
        }
        if !save.matches_cast(e.id) {
            continue;
        }
        if e.at >= at.saturating_sub(REACTION) {
            return false;
        }
        recharges.retain(|t| *t > e.at);
        if recharges.len() == charges {
            recharges.pop_front();
        }
        recharges.push_back(recharges.back().copied().unwrap_or(e.at).saturating_add(cd));
    }
    recharges.len() < charges || recharges[0] <= at.saturating_sub(REACTION)
}

// Include effects removed during the last reaction interval. Death cleanup can
// erase a stun from the log just before UNIT_DIED.
fn effects(events: &[Event], at: u32) -> BTreeMap<UnitId, BTreeSet<u32>> {
    let mut active = BTreeSet::new();
    for e in events.iter().filter(|e| e.at <= at) {
        let key = (e.dst, e.src, e.id);
        if e.apply() {
            active.insert(key);
        }
        if e.remove() && at - e.at > REACTION {
            active.remove(&key);
        }
    }
    let mut result = BTreeMap::new();
    for (dst, _, id) in active {
        result.entry(dst).or_insert_with(BTreeSet::new).insert(id);
    }
    result
}
fn distance(events: &[Event], at: u32, actor: UnitId, target: UnitId) -> Option<f32> {
    let position = |id: UnitId| {
        events.iter().rev().find_map(|e| {
            let (x, y) = e.position?;
            (e.adv_unit == id
                && e.at <= at
                && at - e.at <= POSITION_AGE
                && x.is_finite()
                && y.is_finite())
                .then_some((x, y))
        })
    };
    let (a, b) = position(actor)?;
    let (x, y) = position(target)?;
    Some((a - x).hypot(b - y))
}

pub(crate) fn blocked(id: u32, save: &DeathSave) -> bool {
    if classes::is_disarm(id) {
        return save.requires_weapon;
    }
    if classes::is_silence(id) {
        return !save.while_silenced;
    }
    if classes::is_incapacitated(id) {
        return true;
    }
    if !classes::is_control_aura(id) || classes::is_movement_only(id) {
        return false;
    }
    if save.stunned && classes::is_stun(id) {
        return false;
    }
    if save.while_feared && classes::is_fear(id) {
        return false;
    }
    if save.while_confused && classes::is_confuse(id) {
        return false;
    }
    true
}

pub(super) fn is_supported_build(build: &str) -> bool {
    is_verified_build(build)
}

// Some losing teams stop taking actions before every death is recorded.
// Do not infer a concession from silence alone or from the first casualty.
fn cleanup(s: &Segment, death: &Event, dead: &BTreeSet<UnitId>, events: &[Event]) -> bool {
    if s.r.bracket == "Shuffle" {
        return false;
    }
    let team = s.players[&death.dst].team;
    // The victim is already in dead. An earlier teammate death provides
    // context only. A lone player may still be actively fighting.
    if !dead
        .iter()
        .any(|&id| id != death.dst && s.players[&id].team == team)
    {
        return false;
    }
    let losing = matches!(
        (s.r.result, team == s.players[&s.me].team),
        (Outcome::Loss, true) | (Outcome::Win, false)
    );
    losing
        && death.at >= 10000
        && s.r.duration_ms.saturating_sub(death.at) <= 5000
        && !events.iter().rev().any(|e| {
            e.src == death.dst
                && (e.cast() || e.kind == EventKind::SpellCastStart)
                && death.at.saturating_sub(e.at) < 10000
        })
}

pub(super) fn review(s: &Segment) -> Vec<DeathFinding> {
    if !is_supported_build(&s.r.replay.build) || !s.r.complete {
        return vec![];
    }
    let mut rows = vec![];
    let mut dead = BTreeSet::new();
    for (index, death) in s.events.iter().enumerate().filter(|(_, e)| e.player_death) {
        let victim = death.dst;
        if !dead.insert(victim) {
            continue;
        }
        if s.r.bracket == "Shuffle" && dead.len() > 1 {
            break;
        }
        let events = &s.events[..index];
        if cleanup(s, death, &dead, events) {
            continue;
        }
        let mut hits = events.iter().rev().filter(|e| {
            e.dst == victim
                && e.damage.is_some_and(|n| n > 0)
                && e.at <= death.at
                && death.at - e.at <= 1000
        });
        let Some(hit) = hits
            .clone()
            .find(|e| e.overkill > 0)
            .or_else(|| hits.next())
        else {
            continue;
        };
        let at = hit.at;
        // A single unexplained spike does not establish a chance to react.
        let pressure: Vec<_> = events
            .iter()
            .filter(|e| {
                e.dst == victim
                    && e.damage.is_some_and(|n| n > 0)
                    && e.at <= at
                    && at - e.at <= 3000
            })
            .collect();
        if !pressure.iter().any(|e| at - e.at >= REACTION) {
            continue;
        }
        let effects = effects(events, at);
        let empty = BTreeSet::new();
        let on_target = effects.get(&victim).unwrap_or(&empty);
        if on_target.iter().any(|id| classes::is_untargetable(*id)) {
            continue;
        }
        let protected = on_target.iter().any(|id| {
            classes::all_death_saves()
                .iter()
                .any(|d| d.rule == DeathRule::D3 && d.matches_aura(*id) && d.relevant(hit))
        });
        for (&actor, p) in &s.players {
            let external = actor != victim;
            if p.team != s.players[&victim].team
                || (external && (dead.contains(&actor) || protected))
            {
                continue;
            }
            let on_actor = effects.get(&actor).unwrap_or(&empty);
            for save in classes::all_death_saves() {
                let rule = save.rule;
                if (rule == DeathRule::D3) != external
                    || !save.known(p)
                    || !save.relevant(hit)
                    || (save.lock != 0 && on_target.contains(&save.lock))
                    || on_target.iter().any(|id| save.matches_aura(*id))
                    || on_actor.iter().any(|id| blocked(*id, save))
                    || !ready(save, p, events, actor, at)
                {
                    continue;
                }
                if save.reduction > 0 {
                    let incoming: u64 = pressure
                        .iter()
                        .filter(|e| save.relevant(e))
                        .map(|e| e.damage.unwrap())
                        .sum();
                    if incoming.saturating_mul(save.reduction) <= hit.overkill.saturating_mul(100) {
                        continue;
                    }
                }
                let target = if save.kind == DamageKind::Redirect {
                    hit.src
                } else {
                    victim
                };
                let distance_yd = if save.range > 0 {
                    distance(events, at, actor, target)
                } else {
                    None
                };
                if distance_yd.is_some_and(|d| d > save.range as f32) {
                    continue;
                }
                let actor = who(s, actor);
                let victim = who(s, victim);
                let subject = if actor.side == Side::Owner {
                    "you".to_string()
                } else {
                    actor.spec.label()
                };
                let patient = if victim.side == Side::Owner {
                    "you".to_string()
                } else if external {
                    victim.spec.label()
                } else {
                    "they".into()
                };
                let confidence = if save.uncertain
                    || external
                    || save.range > 0 && distance_yd.is_none()
                    || hit.overkill == 0
                {
                    "Low"
                } else {
                    "Medium"
                };
                let fact = format!(
                    "{} was estimated ready for {subject} when {patient} died after {}.",
                    save.name, hit.name
                );
                let tip = if external && distance_yd.is_none() {
                    format!(
                        "Review {} before the last hit. Range and line of sight are unknown.",
                        save.name
                    )
                } else if external {
                    format!(
                        "Review {} before the last hit. Line of sight is unknown.",
                        save.name
                    )
                } else {
                    format!(
                        "Check whether {} could have covered the final {} hit.",
                        save.name, hit.name
                    )
                };
                rows.push(DeathFinding {
                    rule,
                    actor,
                    victim,
                    spell_id: save.id,
                    spell: save.name.into(),
                    lethal_source: hit.name.clone(),
                    distance_yd,
                    finding: Finding {
                        round: 1,
                        at_ms: death.at,
                        fact,
                        tip,
                        confidence: confidence.into(),
                    },
                });
            }
        }
    }
    rows.sort_by_key(|f| (f.actor.side, f.rule, f.finding.at_ms, f.actor.slot));
    rows
}
