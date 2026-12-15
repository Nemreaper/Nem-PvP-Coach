//! Evidence for death review. No actor identifiers leave the current segment.
use super::*;
use parse::{Event, Player, Segment};
use std::sync::LazyLock;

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
#[derive(Clone, Debug, Serialize, Deserialize)]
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

#[derive(Deserialize, Default, PartialEq)]
enum Kind {
    #[default]
    Any,
    Magic,
    Physical,
    Direct,
    Melee,
    Redirect,
}
#[derive(Deserialize)]
struct Save {
    rule: DeathRule,
    specs: Vec<u32>,
    id: u32,
    name: String,
    cd_ms: u32,
    entries: Vec<u32>,
    #[serde(default)]
    kind: Kind,
    #[serde(default)]
    pvp: bool,
    #[serde(default)]
    exclude: u32,
    #[serde(default)]
    modifier: u32,
    #[serde(default)]
    adjusted_ms: u32,
    #[serde(default)]
    second: u32,
    #[serde(default)]
    shared: Vec<u32>,
    #[serde(default)]
    reset: u32,
    #[serde(default)]
    lock: u32,
    #[serde(default)]
    stunned: bool,
    #[serde(default)]
    requires_weapon: bool,
    #[serde(default)]
    while_silenced: bool,
    #[serde(default)]
    replaced_by_pvp: Option<u32>,
    #[serde(default)]
    range: u32,
    #[serde(default)]
    uncertain: bool,
    #[serde(default)]
    reduction: u64,
}
#[derive(Deserialize)]
struct Table {
    build: String,
    stuns: Vec<u32>,
    disarms: Vec<u32>,
    silences: Vec<u32>,
    movement_only: Vec<u32>,
    incapacitated: Vec<u32>,
    untargetable: Vec<u32>,
    spells: Vec<Save>,
}
static TABLE: LazyLock<Table> =
    LazyLock::new(|| serde_json::from_str(include_str!("../death-v1.json")).unwrap());
const REACTION: u32 = 750;
const POSITION_AGE: u32 = 1500;

fn who(s: &Segment, id: &str) -> Participant {
    let p = &s.players[id];
    let side = if id == s.me {
        Side::Owner
    } else if p.team == s.players[&s.me].team {
        Side::Ally
    } else {
        Side::Enemy
    };
    let slot = 1 + s
        .players
        .iter()
        .take_while(|(k, _)| k.as_str() != id)
        .filter(|(_, q)| q.team == p.team)
        .count();
    Participant {
        side,
        slot,
        spec: spec(p.spec),
    }
}

impl Save {
    fn known(&self, p: &Player) -> bool {
        self.specs.contains(&p.spec)
            && !p.entries.contains(&self.exclude)
            && !self.replaced_by_pvp.is_some_and(|id| p.pvp.contains(&id))
            && if self.pvp {
                p.pvp.contains(&self.id)
            } else {
                self.entries.is_empty() || self.entries.iter().any(|e| p.entries.contains(e))
            }
    }
    fn matches(&self, id: u32) -> bool {
        self.id == id || self.shared.contains(&id)
    }
    fn relevant(&self, hit: &Event) -> bool {
        match self.kind {
            Kind::Magic => hit.school & 126 != 0 && hit.school & 1 == 0,
            Kind::Physical => hit.school == 1,
            Kind::Melee => hit.kind == "SWING_DAMAGE",
            Kind::Direct => matches!(
                hit.kind.as_str(),
                "SWING_DAMAGE" | "RANGE_DAMAGE" | "SPELL_DAMAGE"
            ),
            _ => true,
        }
    }
    fn ready(&self, p: &Player, events: &[Event], actor: &str, at: u32) -> bool {
        let cd = if self.modifier != 0 && p.entries.contains(&self.modifier) {
            self.adjusted_ms
        } else {
            self.cd_ms
        };
        let charges = if self.second != 0 && p.entries.contains(&self.second) {
            2
        } else {
            1
        };
        let mut recharges = std::collections::VecDeque::<u32>::new();
        for e in events.iter().filter(|e| e.src == actor && e.cast()) {
            if self.reset != 0 && e.id == self.reset {
                if e.at >= at.saturating_sub(REACTION) {
                    return false;
                }
                recharges.clear();
            }
            if !self.matches(e.id) {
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
}

// Include effects removed during the last reaction interval. Death cleanup can
// erase a stun from the log just before UNIT_DIED.
fn effects(events: &[Event], at: u32) -> BTreeMap<&str, BTreeSet<u32>> {
    let mut active = BTreeSet::new();
    for e in events.iter().filter(|e| e.at <= at) {
        let key = (e.dst.as_str(), e.src.as_str(), e.id);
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
fn distance(events: &[Event], at: u32, actor: &str, target: &str) -> Option<f32> {
    let position = |id: &str| {
        events.iter().rev().find_map(|e| {
            let (who, x, y) = e.position.as_ref()?;
            (who == id && e.at <= at && at - e.at <= POSITION_AGE && x.is_finite() && y.is_finite())
                .then_some((*x, *y))
        })
    };
    let (a, b) = position(actor)?;
    let (x, y) = position(target)?;
    Some((a - x).hypot(b - y))
}

fn blocked(id: u32, save: &Save) -> bool {
    if TABLE.disarms.contains(&id) {
        return save.requires_weapon;
    }
    if TABLE.silences.contains(&id) {
        return !save.while_silenced;
    }
    TABLE.incapacitated.contains(&id)
        || (DATA.control.contains(&id)
            && !TABLE.movement_only.contains(&id)
            && !(save.stunned && TABLE.stuns.contains(&id)))
}

pub(super) fn supported_build() -> &'static str {
    &TABLE.build
}

// Some losing teams stop taking actions before every death is recorded.
// Do not infer a concession from silence alone or from the first casualty.
fn cleanup(s: &Segment, death: &Event, dead: &BTreeSet<&str>, events: &[Event]) -> bool {
    if s.r.bracket == "Shuffle" {
        return false;
    }
    let team = s.players[&death.dst].team;
    // The victim is already in dead. An earlier teammate death provides
    // context only. A lone player may still be actively fighting.
    if !dead
        .iter()
        .any(|&id| id != death.dst && s.players[id].team == team)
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
                && (e.cast() || e.kind == "SPELL_CAST_START")
                && death.at.saturating_sub(e.at) < 10000
        })
}

pub(super) fn review(s: &Segment) -> Vec<DeathFinding> {
    if s.r.replay.build != supported_build() || !s.r.complete {
        return vec![];
    }
    let mut rows = vec![];
    let mut dead = BTreeSet::new();
    for (index, death) in s.events.iter().enumerate().filter(|(_, e)| e.player_death) {
        let victim = death.dst.as_str();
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
        let on_target = effects.get(victim).unwrap_or(&empty);
        if on_target.iter().any(|id| TABLE.untargetable.contains(id)) {
            continue;
        }
        let protected = on_target.iter().any(|id| {
            TABLE
                .spells
                .iter()
                .any(|d| d.rule == DeathRule::D3 && d.matches(*id) && d.relevant(hit))
        });
        for (actor, p) in &s.players {
            let external = actor != victim;
            if p.team != s.players[victim].team
                || (external && (dead.contains(actor.as_str()) || protected))
            {
                continue;
            }
            let on_actor = effects.get(actor.as_str()).unwrap_or(&empty);
            for save in &TABLE.spells {
                let rule = save.rule;
                if (rule == DeathRule::D3) != external
                    || !save.known(p)
                    || !save.relevant(hit)
                    || on_target.contains(&save.lock)
                    || on_target.iter().any(|id| save.matches(*id))
                    || on_actor.iter().any(|id| blocked(*id, save))
                    || !save.ready(p, events, actor, at)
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
                let target = if save.kind == Kind::Redirect {
                    hit.src.as_str()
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
                    spell: save.name.clone(),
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
