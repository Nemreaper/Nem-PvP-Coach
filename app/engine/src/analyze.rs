use super::*;
use parse::{Event, Segment};
#[derive(Deserialize, Clone)]
struct Modifier {
    entries: Vec<u32>,
    pvp: Option<u32>,
    delta_ms: Option<i32>,
    extra_charges: Option<u32>,
    percent: Option<u32>,
}
#[derive(Deserialize, Clone)]
struct Spell {
    specs: Vec<u32>,
    id: u32,
    name: String,
    category: String,
    cd_ms: u32,
    charges: u32,
    #[serde(default)]
    range: u32,
    requires: String,
    entries: Vec<u32>,
    pvp_verified: bool,
    #[serde(default)]
    modifiers: Vec<Modifier>,
    #[serde(default)]
    conditional: bool,
    #[serde(default)]
    situational: bool,
    #[serde(default)]
    replaced_by: Vec<u32>,
    #[serde(default)]
    pvp_also: Vec<u32>,
    #[serde(default)]
    items: Vec<u32>,
    priority: u32,
}
static SPELLS: std::sync::LazyLock<Vec<Spell>> =
    std::sync::LazyLock::new(|| serde_json::from_str(include_str!("../spells-v1.json")).unwrap());
/// Apply the current situational marks to a stored round, which may predate them.
pub(crate) fn mark_situational(r: &mut crate::Round) {
    for c in &mut r.cooldowns {
        c.situational = SPELLS.iter().any(|d| d.id == c.id && d.situational);
    }
    r.findings.retain(|f| {
        !r.cooldowns
            .iter()
            .any(|c| c.situational && f.fact.starts_with(&format!("No {} cast", c.spell)))
    });
}
impl Event {
    pub(super) fn cast(&self) -> bool {
        self.kind == "SPELL_CAST_SUCCESS"
    }
    pub(super) fn apply(&self) -> bool {
        matches!(
            self.kind.as_str(),
            "SPELL_AURA_APPLIED" | "SPELL_AURA_REFRESH"
        )
    }
    pub(super) fn remove(&self) -> bool {
        matches!(
            self.kind.as_str(),
            "SPELL_AURA_REMOVED" | "SPELL_AURA_BROKEN" | "SPELL_AURA_BROKEN_SPELL"
        )
    }
}
fn actor(s: &Segment, id: &str) -> Spec {
    s.players
        .get(s.owners.get(id).map_or(id, String::as_str))
        .map(|p| spec(p.spec))
        .unwrap_or_else(|| spec(0))
}
fn control(s: &Segment) -> Vec<Control> {
    let mut open = BTreeMap::new();
    let mut rows = vec![];
    let mut close = |e: &Event, end: u32, clipped: bool| {
        let duration_ms = end.saturating_sub(e.at);
        rows.push(Control {
            spell: e.name.clone(),
            caster_class: actor(s, &e.src).class,
            at_ms: e.at,
            duration_ms,
            share_pct: 100. * duration_ms as f64 / s.r.duration_ms.max(1) as f64,
            clipped,
        });
    };
    for e in &s.events {
        if e.dst != s.me || !DATA.control.contains(&e.id) {
            continue;
        }
        let key = (&e.src, e.id);
        if e.apply() {
            open.entry(key).or_insert(e);
        }
        if e.remove()
            && let Some(start) = open.remove(&key)
        {
            close(start, e.at, false)
        }
    }
    for e in open.values() {
        close(e, s.r.duration_ms, true)
    }
    rows.sort_by_key(|c| c.at_ms);
    rows
}
// Model serial recharge. A use earlier than predicted is evidence of a reset
// or modifier, so consume it immediately instead of accumulating impossible debt.
fn idle(times: &[u32], start: u32, end: u32, spell: &Spell) -> (u32, bool) {
    let mut pending = std::collections::VecDeque::<u32>::new();
    let mut idle = 0;
    let mut last = 0;
    for &t in times
        .iter()
        .filter(|&&t| t <= end)
        .chain(std::iter::once(&end))
    {
        let ready = if pending.len() >= spell.charges as usize {
            pending[0]
        } else {
            last
        };
        idle += t.saturating_sub(start.max(last).max(ready));
        while pending.front().is_some_and(|&v| v <= t) {
            pending.pop_front();
        }
        if t == end {
            break;
        }
        if pending.len() >= spell.charges as usize {
            pending.pop_front();
        }
        pending.push_back(pending.back().copied().unwrap_or(t) + spell.cd_ms);
        last = t;
    }
    (idle, pending.len() < spell.charges as usize)
}
// Keep the tip alongside its evidence until we select a finding. The public
// Kick remains a record of observation, including attempts without a tip.
fn attempt(s: &Segment, k: &Event) -> (Kick, Option<String>) {
    let mut tip = None;
    let prior = || {
        s.events
            .iter()
            .take_while(|e| !std::ptr::eq(*e, k))
            .filter(|e| e.at <= k.at && k.at - e.at <= 8000)
    };
    let mut open = None;
    let mut completed: Option<&Event> = None;
    let mut cast_start = 0;
    // Keep the timing fact, but require a continuous actionable half-second
    // before asking for an earlier interrupt.
    let actionable = |start: u32, end: u32| {
        let Some(window) = end.checked_sub(500) else {
            return false;
        };
        if window < start
            || s.r.replay.build != SUPPORTED_BUILD
            || s.r
                .control
                .iter()
                .any(|c| c.at_ms <= end && c.at_ms.saturating_add(c.duration_ms) >= window)
        {
            return false;
        }
        let Some(spell) = SPELLS.iter().find(|d| d.id == k.id) else {
            return false;
        };
        !s.events
            .iter()
            .take_while(|e| !std::ptr::eq(*e, k))
            .any(|e| {
                e.src == s.me
                    && e.cast()
                    && e.id == k.id
                    && e.at.saturating_add(spell.cd_ms) > window
            })
    };
    for e in prior() {
        if e.src == k.dst {
            if e.kind == "SPELL_CAST_START" {
                // An instant proc can start and finish at the same timestamp as the prior cast.
                if completed.is_some_and(|c| e.at > c.at) {
                    completed = None;
                }
                open = Some(e);
            } else if (e.cast() || e.kind == "SPELL_CAST_FAILED")
                && let Some(start) = open
                && start.id == e.id
            {
                if e.cast() && e.at.saturating_sub(start.at) >= 100 && k.at - e.at <= 500 {
                    completed = Some(e);
                    cast_start = start.at;
                }
                open = None;
            }
        }
        if e.dst == k.dst && e.kind == "SPELL_INTERRUPT" {
            open = None;
        }
    }
    let penance = prior()
        .filter(|e| e.src == k.dst && e.cast() && e.name == "Penance" && k.at - e.at <= 2000)
        .last();

    let near = || s.events.iter().filter(|e| e.at.abs_diff(k.at) <= 500);
    let hit = near()
        .find(|e| e.kind == "SPELL_INTERRUPT" && e.src == s.me && e.dst == k.dst && e.id == k.id);
    let precognition =
        near().any(|e| e.dst == k.dst && e.id == 377362 && e.apply() && e.at.abs_diff(k.at) <= 100);
    let mut reason = if let Some(i) = hit {
        format!("Interrupted {}.", i.extra)
    } else if near().any(|e| {
        e.kind == "SPELL_MISSED"
            && e.src == s.me
            && e.dst == k.dst
            && e.id == k.id
            && e.extra == "IMMUNE"
    }) {
        "Immune.".into()
    } else if near().any(|e| {
        e.kind == "SPELL_INTERRUPT"
            && e.dst == k.dst
            && e.src != s.me
            && e.at <= k.at
            && s.players
                .get(&e.src)
                .is_some_and(|p| p.team == s.players[&s.me].team)
    }) {
        "A teammate kicked first.".into()
    } else if let Some(start) =
        open.filter(|e| k.at - e.at <= 3000 && penance.is_none_or(|p| p.at < e.at))
    {
        tip = Some(format!(
            "Check in game whether {} can be interrupted before spending {} on it again.",
            start.name, k.name
        ));
        format!(
            "{} started {} ms before the kick. No interrupt was logged.",
            start.name,
            k.at - start.at
        )
    } else if let Some(c) = completed {
        tip = Some(if actionable(cast_start, c.at) {
            format!(
                "Press {} earlier on {}. This one came {} ms after the cast finished.",
                k.name,
                c.name,
                k.at - c.at
            )
        } else {
            String::new()
        });
        format!(
            "The kick was late by {} ms after {} completed.",
            k.at - c.at,
            c.name
        )
    } else if let Some(c) = penance {
        tip = precognition.then(|| {
            if !actionable(c.at,k.at){return String::new();}
            format!(
                "Kick Penance sooner. Yours came {:.1} s after it started and the target gained Precognition.",
                (k.at - c.at) as f64 / 1000.
            )
        });
        "No interrupt logged after Penance began.".into()
    } else if precognition {
        tip = Some(format!(
            "Wait for a moving cast bar before {}. {} gained 4 s of kick and control immunity.",
            k.name,
            actor(s, &k.dst).label()
        ));
        "No interrupt logged.".into()
    } else if !s.events.iter().any(|e| {
        e.src == k.dst
            && e.at <= k.at
            && k.at - e.at < 5000
            && (e.kind == "SPELL_CAST_START" || e.cast())
    }) {
        "No cast recorded in the prior 5 s.".into()
    } else {
        "No interrupt logged. Cause unknown.".into()
    };
    if precognition {
        reason.push_str(" The target gained Precognition.")
    }
    (
        Kick {
            at_ms: k.at,
            spell: k.name.clone(),
            target: actor(s, &k.dst),
            landed: hit.is_some(),
            precognition,
            reason,
        },
        tip,
    )
}
fn possible(s: &Segment, k: &Spell) -> Vec<Prompt> {
    let mut out = vec![];
    let mut positions = BTreeMap::new();
    let mut starts = BTreeMap::new();
    let mut immune = BTreeSet::new();
    let mut ready = 0;
    for e in &s.events {
        if let Some((who, x, y)) = &e.position {
            positions.insert(who, (e.at, *x, *y));
        }
        if e.src == s.me && e.id == k.id && e.cast() {
            ready = e.at + k.cd_ms
        }
        if DATA.immune.contains(&e.id) {
            if e.apply() {
                immune.insert((&e.dst, e.id));
            }
            if e.remove() {
                immune.remove(&(&e.dst, e.id));
            }
        }
        if e.kind == "SPELL_INTERRUPT" {
            starts.retain(|(id, _), _| *id != &e.dst);
        }
        if !DATA.important.contains(&e.id)
            || s.players
                .get(&e.src)
                .is_none_or(|p| p.team == s.players[&s.me].team)
        {
            continue;
        }
        let key = (&e.src, e.id);
        if e.kind == "SPELL_CAST_START" {
            starts.insert(key, e.at);
            continue;
        }
        if e.kind == "SPELL_CAST_FAILED" {
            starts.remove(&key);
            continue;
        }
        if !e.cast() {
            continue;
        }
        let Some(start) = starts.remove(&key) else {
            continue;
        };
        if s.events.iter().any(|a| {
            a.src == s.me
                && a.dst == e.src
                && a.cast()
                && a.id == k.id
                && a.at >= e.at
                && a.at - e.at <= 500
        }) || s.own_death.is_some_and(|t| t <= e.at)
            || e.at.saturating_sub(start.max(ready)) < 500
            || e.at - start > 6000
            || immune.iter().any(|(id, _)| *id == &e.src)
            || s.r
                .control
                .iter()
                .any(|c| c.at_ms <= e.at && c.at_ms + c.duration_ms >= e.at - 500)
            || s.events.iter().any(|a| {
                a.kind == "SPELL_INTERRUPT" && a.dst == s.me && a.at <= e.at && e.at - a.at < 6000
            })
        {
            continue;
        }
        let (Some(&(a, x, y)), Some(&(b, u, v))) = (positions.get(&s.me), positions.get(&e.src))
        else {
            continue;
        };
        let distance_yd = (x - u).hypot(y - v);
        if !distance_yd.is_finite()
            || e.at.abs_diff(a) > 1500
            || e.at.abs_diff(b) > 1500
            || distance_yd > k.range as f32
            || distance_yd <= 0.
        {
            continue;
        }
        out.push(Prompt {
            at_ms: e.at,
            enemy: actor(s, &e.src),
            spell: e.name.clone(),
            distance_yd,
            confidence: "Low".into(),
            note: "Possible kick. Line of sight is unknown. Check intent and range.".into(),
        });
    }
    out
}
pub(super) fn run(s: &mut Segment) {
    let end = s.own_death.unwrap_or(s.r.duration_ms).min(s.r.duration_ms);
    let first_damage = s
        .events
        .iter()
        .find(|e| e.damage.is_some() && s.players.contains_key(&e.dst))
        .map(|e| e.at.min(end));
    let start = first_damage.unwrap_or(end);
    s.r.active_ms = end - start;
    s.r.control = control(s);
    let mut until = 0;
    for c in &s.r.control {
        let to = (c.at_ms + c.duration_ms).min(end);
        s.r.control_ms += to.saturating_sub(until.max(c.at_ms));
        until = until.max(to);
    }
    let me = &s.players[&s.me];
    let casts: Vec<_> = s
        .events
        .iter()
        .filter(|e| e.src == s.me && e.cast() && e.at <= end)
        .collect();

    let mut kick_tips = vec![];
    for spell in SPELLS.iter().filter(|d| d.specs.contains(&me.spec)) {
        let times: Vec<_> = casts
            .iter()
            .filter(|e| e.id == spell.id)
            .map(|e| e.at)
            .collect();
        let same_build = s.r.replay.build == SUPPORTED_BUILD;
        if times.is_empty()
            && spell
                .replaced_by
                .iter()
                .any(|entry| me.entries.contains(entry))
        {
            continue;
        }
        if times.is_empty()
            && !spell.pvp_also.iter().any(|p| me.pvp.contains(p))
            && !match spell.requires.as_str() {
                "base" => same_build,
                "gear" => spell.items.iter().any(|i| me.gear.contains(i)),
                "entry" => same_build && spell.entries.iter().any(|t| me.entries.contains(t)),
                "pvp" => me.pvp.contains(&spell.id),
                _ => false,
            }
        {
            continue;
        }
        let mut adjusted = spell.clone();
        if same_build {
            for m in &spell.modifiers {
                if m.entries.iter().any(|e| me.entries.contains(e))
                    || m.pvp.is_some_and(|p| me.pvp.contains(&p))
                {
                    adjusted.cd_ms = adjusted
                        .cd_ms
                        .saturating_add_signed(m.delta_ms.unwrap_or(0))
                        * m.percent.unwrap_or(100)
                        / 100;
                    adjusted.charges += m.extra_charges.unwrap_or(0);
                }
            }
        }
        let spell = &adjusted;
        if spell.category == "kick" {
            (s.r.kicks, kick_tips) = casts
                .iter()
                .filter(|e| e.id == spell.id)
                .map(|e| attempt(s, e))
                .unzip();
            if same_build {
                s.r.possible = possible(s, spell);
            }
        }
        if spell.category == "trinket" {
            for &at_ms in &times {
                let removed =
                    s.r.control
                        .iter()
                        .filter(|c| !c.clipped && (c.at_ms + c.duration_ms).abs_diff(at_ms) <= 100)
                        .map(|c| c.spell.clone())
                        .collect::<BTreeSet<_>>()
                        .into_iter()
                        .collect();
                s.r.trinkets.push(Trinket { at_ms, removed });
            }
        }
        let (unused, _) = idle(&times, start, end, spell);
        let mut prev = start;
        let mut longest = 0;
        for t in times.iter().chain(std::iter::once(&end)) {
            let t = (*t).clamp(start, end);
            longest = longest.max(t.saturating_sub(prev));
            prev = t
        }
        s.r.cooldowns.push(Cooldown {
            id: spell.id,
            spell: spell.name.clone(),
            category: spell.category.clone(),
            uses: times.len(),
            first_ms: times.first().copied(),
            longest_unused_ms: longest,
            ready_unused_ms: (first_damage.is_some()
                && same_build
                && spell.cd_ms > 0
                && !spell.conditional)
                .then_some(unused),
            confidence: if spell.pvp_verified && same_build {
                "Medium"
            } else {
                "Low"
            }
            .into(),
            cd_ms: spell.cd_ms,
            situational: spell.situational,
            charges: spell.charges,
        });
    }
    s.r.death_findings = death::review(s);
    if let Some(at) = &s.own_death {
        // A cooldown expiring does not establish that it could help or be pressed.
        let defensives =
            s.r.death_findings
                .iter()
                .filter(|d| {
                    d.actor.side == Side::Owner
                        && d.victim.side == Side::Owner
                        && d.finding.at_ms == *at
                })
                .map(|d| d.spell.clone())
                .collect();
        let mut damage = BTreeMap::new();
        let mut overkill = BTreeMap::new();
        for e in &s.events {
            if e.dst == s.me
                && e.at <= *at
                && at - e.at <= 5000
                && let Some(n) = e.damage
            {
                let source = format!("{} · {}", actor(s, &e.src).label(), e.name);
                if e.overkill > 0 {
                    *overkill.entry(source.clone()).or_default() += e.overkill;
                }
                *damage.entry(source).or_default() += n;
            }
        }
        let control =
            s.r.control
                .iter()
                .filter(|c| c.at_ms <= *at && c.at_ms + c.duration_ms >= at.saturating_sub(5000))
                .map(|c| c.spell.clone())
                .collect();
        s.r.death = Some(Death {
            at_ms: *at,
            damage,
            overkill,
            control,
            estimated_ready: defensives,
            first: Some(s.death.as_ref().is_some_and(|(_, dst, _)| dst == &s.me)),
        });
    }

    s.r.findings = findings(&s.r, &kick_tips);
    // Keep the existing three-card view owner-only. The complete list stays on Round.
    if let Some(lead) =
        s.r.death_findings
            .iter()
            .find(|f| f.actor.side == Side::Owner)
    {
        s.r.findings.insert(0, lead.finding.clone());
        s.r.findings.truncate(3);
    }
}
const MIN_UNUSED_MS: u32 = 60_000;
fn findings(r: &Round, tips: &[Option<String>]) -> Vec<Finding> {
    let mut rows = vec![];
    let mut add = |at_ms, fact, tip, confidence: &str| {
        rows.push(Finding {
            at_ms,
            fact,
            tip,
            confidence: confidence.into(),
            round: 1,
        })
    };
    if let Some((k, tip)) = r
        .kicks
        .iter()
        .zip(tips)
        .filter_map(|(k, t)| Some((k, t.as_ref()?)))
        .min_by_key(|(k, _)| {
            (
                !k.precognition,
                !k.reason.contains("late by"),
                !k.reason.contains("started"),
            )
        })
    {
        add(
            k.at_ms,
            format!("You used {} on {}. {}", k.spell, k.target.label(), k.reason),
            tip.clone(),
            "Medium",
        );
    }
    if let Some(d) = &r.death
        && let Some((source, n)) = d
            .damage
            .iter()
            .map(|(source, n)| {
                (
                    source,
                    n.saturating_sub(*d.overkill.get(source).unwrap_or(&0)),
                )
            })
            .filter(|(_, n)| *n > 0)
            .max_by_key(|(_, n)| *n)
    {
        let (who, spell) = source.split_once(" · ").unwrap_or(("the enemy", source));
        let class = r
            .enemies
            .iter()
            .find(|e| e.label() == who)
            .map_or(who, |e| e.class.as_str());
        let tip = if r.control.iter().any(|c| {
            c.at_ms <= d.at_ms
                && c.at_ms.saturating_add(c.duration_ms) >= d.at_ms.saturating_sub(750)
        }) {
            String::new()
        } else {
            format!("Check the timing of {spell} from the {class} against your last defensive.")
        };
        add(
            d.at_ms,
            format!(
                "{source} dealt {n} effective damage in the last five seconds. Absorbed damage and overkill are excluded."
            ),
            tip,
            "Medium",
        );
    }
    if r.complete
        && r.active_ms >= MIN_UNUSED_MS
        && r.replay.build == SUPPORTED_BUILD
        && let Some((_, c)) = r
            .cooldowns
            .iter()
            .filter(|c| c.uses == 0 && c.cd_ms > 0 && c.longest_unused_ms >= c.cd_ms)
            .filter_map(|c| {
                SPELLS
                    .iter()
                    .find(|d| d.id == c.id && d.priority > 0 && !d.situational)
                    .map(|d| (d.priority, c))
            })
            .min_by_key(|(priority, c)| (*priority, c.cd_ms))
    {
        let seconds = (c.longest_unused_ms + 500) / 1000;
        add(
            r.death.as_ref().map_or(r.duration_ms, |d| d.at_ms),
            format!("No {} cast was logged in {seconds} s of combat.", c.spell),
            format!(
                "Review whether there was a safe opening for {} during those {seconds} s.",
                c.spell
            ),
            "High",
        );
    }
    let landed = r.kicks.iter().filter(|k| k.landed).count();
    if let Some(hit) = r.kicks.iter().find(|k| k.landed) {
        let tip = if let Some(miss) = r.kicks.iter().find(|k| !k.landed) {
            let time = miss.at_ms / 1000;
            if r.kicks.len() - landed == 1 {
                format!(
                    "Rewatch the kick at {}:{:02} first. It was the only one that logged no interrupt.",
                    time / 60,
                    time % 60
                )
            } else {
                format!(
                    "Rewatch the kick at {}:{:02} first. It is one of {} that logged no interrupt.",
                    time / 60,
                    time % 60,
                    r.kicks.len() - landed
                )
            }
        } else {
            let spells = r
                .kicks
                .iter()
                .filter_map(|k| k.reason.strip_prefix("Interrupted ")?.split('.').next())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect::<Vec<_>>()
                .join(", ");
            if landed == 1 {
                format!("Keep kicking {spells}. Your only attempt interrupted the cast.")
            } else {
                format!("Keep kicking {spells}. All {landed} attempts interrupted.")
            }
        };
        add(
            hit.at_ms,
            format!("{landed} of {} kicks interrupted a cast.", r.kicks.len()),
            tip,
            "High",
        );
    }
    if let Some(t) = r.trinkets.iter().find(|t| !t.removed.is_empty()) {
        let removed = t.removed.join(", ");
        let tip=r.control.iter().find(|c|c.at_ms>t.at_ms).map_or_else(String::new,|c|format!("Before pressing Medallion, check for their next control. {} hit you {:.1} s after you broke {removed}.",c.spell,(c.at_ms-t.at_ms) as f64/1000.));
        add(
            t.at_ms,
            format!("{removed} ended at Medallion use."),
            tip,
            "High",
        );
    }
    rows.truncate(3);
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn serial_recharge_and_early_reset() {
        let mut d = SPELLS.iter().find(|d| d.id == 147362).unwrap().clone();
        d.cd_ms = 10000;
        d.charges = 2;
        assert_eq!(idle(&[1000, 3000], 0, 12000, &d), (4000, true));
        assert_eq!(idle(&[1000, 3000], 0, 6000, &d), (3000, false));
        d.charges = 1;
        assert_eq!(idle(&[1000, 3000], 0, 14000, &d), (2000, true));
    }
    #[test]
    fn prompt_requires_position_readiness_and_action() {
        let d = SPELLS.iter().find(|d| d.id == 147362).unwrap();
        let mut s = Segment::default();
        s.me.push('p');
        s.players.insert("p".into(), parse::Player::default());
        s.players.insert(
            "q".into(),
            parse::Player {
                team: 1,
                ..Default::default()
            },
        );
        let make = |at, kind: &str| Event {
            at,
            kind: kind.into(),
            src: "q".into(),
            id: 5782,
            name: "Fear".into(),
            ..Default::default()
        };
        s.events = vec![
            make(1000, "SPELL_CAST_START"),
            make(2000, "SPELL_CAST_SUCCESS"),
        ];
        assert!(possible(&s, d).is_empty());
        s.events[0].position = Some(("p".into(), 1., 1.));
        s.events[1].position = Some(("q".into(), 40., 1.));
        assert_eq!(possible(&s, d).len(), 1);
        s.r.control.push(Control {
            at_ms: 1600,
            duration_ms: 1000,
            ..Default::default()
        });
        assert!(possible(&s, d).is_empty());
        s.r.control.clear();
        s.events.insert(
            0,
            Event {
                at: 500,
                kind: "SPELL_CAST_SUCCESS".into(),
                src: "p".into(),
                id: d.id,
                ..Default::default()
            },
        );
        assert!(possible(&s, d).is_empty());
    }
}

#[cfg(test)]
mod review_tests {
    use super::*;
    fn event(at: u32, id: u32, name: &str, kind: &str) -> Event {
        Event {
            src: "q".into(),
            at,
            id,
            name: name.into(),
            kind: kind.into(),
            ..Default::default()
        }
    }
    #[test]
    fn r1_new_cast_overrides_late_even_when_it_stops() {
        let mut s = Segment::default();
        s.me.push('p');
        s.events = vec![
            event(100, 1, "Devour", "SPELL_CAST_START"),
            event(1100, 1, "Devour", "SPELL_CAST_SUCCESS"),
            event(1101, 2, "Collapsing Star", "SPELL_CAST_START"),
            Event {
                src: "p".into(),
                dst: "q".into(),
                ..event(1364, 1766, "Kick", "SPELL_CAST_SUCCESS")
            },
        ];
        let (k, t) = attempt(&s, &s.events[3]);
        assert!(k.reason.contains("Collapsing Star started 263 ms"));
        assert!(!k.reason.contains("late"));
        assert!(t.unwrap().contains("whether Collapsing Star"));
        s.events
            .insert(3, event(1200, 2, "Collapsing Star", "SPELL_CAST_FAILED"));
        assert!(!attempt(&s, &s.events[4]).0.reason.contains("late"));
    }
    #[test]
    fn r3_effective_damage_wins() {
        let mut d = Death::default();
        d.damage.insert("Monk · Touch of Death".into(), 734894);
        d.overkill.insert("Monk · Touch of Death".into(), 645679);
        d.damage.insert("Hunter · Black Arrow".into(), 268751);
        d.estimated_ready.push("Cloak of Shadows".into());
        let rows = findings(
            &Round {
                death: Some(d),
                ..Default::default()
            },
            &[],
        );
        assert!(rows[0].fact.contains("Black Arrow dealt 268751"));
        assert!(rows[0].fact.contains("Absorbed damage"));
        assert!(rows[0].tip.contains("Black Arrow"));
    }
    #[test]
    fn r7_inferences_are_medium_and_counts_high() {
        let r = Round {
            kicks: vec![
                Kick {
                    precognition: true,
                    ..Default::default()
                },
                Kick {
                    landed: true,
                    reason: "Interrupted Fear.".into(),
                    ..Default::default()
                },
            ],
            death: Some(Death {
                damage: BTreeMap::from([("Source".into(), 100)]),
                ..Default::default()
            }),
            ..Default::default()
        };
        let rows = findings(&r, &[Some("Check timing.".into()), None]);
        assert_eq!(
            rows.iter()
                .map(|f| f.confidence.as_str())
                .collect::<Vec<_>>(),
            ["Medium", "Medium", "High"]
        );
    }
    #[test]
    fn r8_minimum_length_priority_and_no_filler() {
        let mut r = Round {
            complete: true,
            active_ms: 59999,
            replay: Replay {
                build: SUPPORTED_BUILD.into(),
                ..Default::default()
            },
            ..Default::default()
        };
        r.cooldowns.push(Cooldown {
            id: 213691,
            spell: "Scatter Shot".into(),
            cd_ms: 30000,
            longest_unused_ms: 59999,
            ..Default::default()
        });
        assert!(findings(&r, &[]).is_empty());
        r.active_ms = 60000;
        r.cooldowns[0].longest_unused_ms = 60000;
        assert_eq!(findings(&r, &[]).len(), 1);
        r.cooldowns[0].id = 1776;
        assert!(findings(&r, &[]).is_empty());
    }
    #[test]
    fn situational_abilities_are_marked_and_never_a_finding() {
        let mut ids: Vec<u32> = SPELLS
            .iter()
            .filter(|d| d.situational)
            .map(|d| d.id)
            .collect();
        ids.sort();
        assert_eq!(ids, [1543, 5116, 5938, 6770, 19801, 57934]);
        assert!(SPELLS.iter().any(|d| d.id == 213691 && !d.situational));
        // A finding stored before the mark existed is dropped when the round is read.
        let mut r = Round::default();
        for (id, spell) in [(19801, "Tranquilizing Shot"), (213691, "Scatter Shot")] {
            r.cooldowns.push(Cooldown {
                id,
                spell: spell.into(),
                ..Default::default()
            });
            r.findings.push(Finding {
                fact: format!("No {spell} cast was logged in 70 s of combat."),
                ..Default::default()
            });
        }
        mark_situational(&mut r);
        assert!(r.cooldowns[0].situational && !r.cooldowns[1].situational);
        assert_eq!(r.findings.len(), 1);
        assert!(r.findings[0].fact.contains("Scatter Shot"));
    }
    #[test]
    fn corrected_pvp_catalog() {
        assert!(!SPELLS.iter().any(|d| matches!(d.id, 236776 | 203155)));
        assert!(SPELLS.iter().any(|d| d.id == 269513
            && d.specs == [259, 261]
            && d.requires == "pvp"
            && d.cd_ms == 30000));
    }
    #[test]
    fn medallion_tip_only_when_control_follows() {
        let mut r = Round {
            trinkets: vec![Trinket {
                at_ms: 1000,
                removed: vec!["Maim".into()],
            }],
            ..Default::default()
        };
        assert!(findings(&r, &[])[0].tip.is_empty());
        r.control.push(Control {
            spell: "Mortal Coil".into(),
            at_ms: 1102,
            ..Default::default()
        });
        assert!(
            findings(&r, &[])[0]
                .tip
                .contains("Mortal Coil hit you 0.1 s after you broke Maim")
        );
    }
}
