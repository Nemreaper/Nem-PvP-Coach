use super::*;
use classes::{ClassRoundContext, SpellCategory, SpellDef};
use parse::{Event, Segment};

/// Apply the current situational marks to a stored round, which may predate them.
pub(crate) fn mark_situational(r: &mut crate::Round) {
    for c in &mut r.cooldowns {
        c.situational = classes::all_spells()
            .iter()
            .any(|d| d.id == c.id && d.situational);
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
        if e.dst != s.me || !classes::is_control_aura(e.id) {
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
fn idle(times: &[u32], start: u32, end: u32, cd_ms: u32, charges: u32) -> (u32, bool) {
    let mut pending = std::collections::VecDeque::<u32>::new();
    let mut idle = 0;
    let mut last = 0;
    for &t in times
        .iter()
        .filter(|&&t| t <= end)
        .chain(std::iter::once(&end))
    {
        let ready = if pending.len() >= charges as usize {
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
        if pending.len() >= charges as usize {
            pending.pop_front();
        }
        pending.push_back(pending.back().copied().unwrap_or(t).saturating_add(cd_ms));
        last = t;
    }
    (idle, pending.len() < charges as usize)
}
const CAST_DEDUP_WINDOW_MS: u32 = 250;

fn same_source_or_owner_pair(s: &Segment, include_pet_casts: bool, a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    if !include_pet_casts {
        return false;
    }
    s.owners.get(a).is_some_and(|o| o == b) || s.owners.get(b).is_some_and(|o| o == a)
}

fn is_duplicate_cast(s: &Segment, spell: &SpellDef, prev: &Event, curr: &Event) -> bool {
    let Some(dt) = curr.at.checked_sub(prev.at) else {
        return false;
    };
    dt <= CAST_DEDUP_WINDOW_MS
        && prev.dst == curr.dst
        && same_source_or_owner_pair(s, spell.include_pet_casts, &prev.src, &curr.src)
}

fn dedup_spell_casts<'a>(s: &Segment, spell: &SpellDef, casts: Vec<&'a Event>) -> Vec<&'a Event> {
    if !spell.include_pet_casts && spell.cast_aliases.is_empty() {
        return casts;
    }
    let mut deduped: Vec<&'a Event> = Vec::with_capacity(casts.len());
    for e in casts {
        if let Some(prev) = deduped.last_mut()
            && is_duplicate_cast(s, spell, prev, e)
        {
            if prev.id != spell.id && e.id == spell.id {
                *prev = e;
            }
            continue;
        }
        deduped.push(e);
    }
    deduped
}
fn is_actor_source(s: &Segment, src: &str, include_pet_casts: bool) -> bool {
    src == s.me
        || (include_pet_casts
            && s.owners
                .get(src)
                .is_some_and(|owner| owner == &s.me))
}

#[derive(Clone, Copy)]
enum KickResult<'a> {
    Interrupt(&'a Event),
    Immune,
}

/// Bind each deduplicated kick cast to at most one `SPELL_INTERRUPT` or `SPELL_MISSED`
/// (`IMMUNE`) event (1-to-1 consumption, closest timestamp match first).
fn match_kick_results<'a>(
    s: &'a Segment,
    spell: Option<&SpellDef>,
    casts: &[&'a Event],
    consumed: &mut BTreeSet<usize>,
) -> Vec<Option<KickResult<'a>>> {
    let mut matched: Vec<Option<KickResult<'a>>> = vec![None; casts.len()];
    let include_pet = spell.is_some_and(|d| d.include_pet_casts);
    let matches_pair = |cast: &Event, ev: &Event| {
        ev.at.abs_diff(cast.at) <= 500
            && ev.dst == cast.dst
            && same_source_or_owner_pair(s, include_pet, &cast.src, &ev.src)
            && (ev.id == cast.id || spell.is_some_and(|d| d.matches_cast(ev.id)))
    };

    let mut int_candidates: Vec<(u32, usize, usize)> = Vec::new();
    for (cast_idx, cast) in casts.iter().enumerate() {
        for (ev_idx, ev) in s.events.iter().enumerate() {
            if !consumed.contains(&ev_idx)
                && ev.kind == "SPELL_INTERRUPT"
                && matches_pair(cast, ev)
            {
                int_candidates.push((ev.at.abs_diff(cast.at), cast_idx, ev_idx));
            }
        }
    }
    int_candidates.sort_unstable();
    for (_, cast_idx, ev_idx) in int_candidates {
        if matched[cast_idx].is_none() && consumed.insert(ev_idx) {
            matched[cast_idx] = Some(KickResult::Interrupt(&s.events[ev_idx]));
        }
    }

    let mut immune_candidates: Vec<(u32, usize, usize)> = Vec::new();
    for (cast_idx, cast) in casts.iter().enumerate() {
        if matched[cast_idx].is_some() {
            continue;
        }
        for (ev_idx, ev) in s.events.iter().enumerate() {
            if !consumed.contains(&ev_idx)
                && ev.kind == "SPELL_MISSED"
                && ev.extra == "IMMUNE"
                && matches_pair(cast, ev)
            {
                immune_candidates.push((ev.at.abs_diff(cast.at), cast_idx, ev_idx));
            }
        }
    }
    immune_candidates.sort_unstable();
    for (_, cast_idx, ev_idx) in immune_candidates {
        if matched[cast_idx].is_none() && consumed.insert(ev_idx) {
            matched[cast_idx] = Some(KickResult::Immune);
        }
    }

    matched
}

// Keep the tip alongside its evidence until we select a finding. The public
// Kick remains a record of observation, including attempts without a tip.
#[cfg(test)]
fn attempt(s: &Segment, k: &Event) -> (Kick, Option<String>) {
    let spell = classes::find_spell_by_cast(k.id);
    let spell_casts = if let Some(d) = spell {
        dedup_spell_casts(
            s,
            d,
            s.events
                .iter()
                .filter(|e| {
                    e.cast()
                        && is_actor_source(s, &e.src, d.include_pet_casts)
                        && d.matches_cast(e.id)
                })
                .collect(),
        )
    } else {
        vec![k]
    };
    let mut consumed = BTreeSet::new();
    let results = match_kick_results(s, spell, &spell_casts, &mut consumed);
    let res = spell_casts
        .iter()
        .zip(results)
        .find(|(e, _)| std::ptr::eq(**e, k))
        .and_then(|(_, r)| r);
    attempt_for_spell(s, spell, k, &spell_casts, res)
}
fn attempt_for_spell<'a>(
    s: &'a Segment,
    spell: Option<&SpellDef>,
    k: &'a Event,
    spell_casts: &[&'a Event],
    result: Option<KickResult<'a>>,
) -> (Kick, Option<String>) {
    let spell = spell.or_else(|| classes::find_spell_by_cast(k.id));
    let mut tip = None;
    let prior = || {
        s.events
            .iter()
            .take_while(|e| !std::ptr::eq(*e, k))
            .filter(|e| e.at <= k.at && k.at - e.at <= 8000)
    };
    let mut open = None;
    let mut stopped: Option<&Event> = None;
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
        let Some(spell) = spell else {
            return false;
        };
        let cd_ms = s
            .players
            .get(&s.me)
            .map_or(spell.cd_ms, |p| classes::resolve_cooldown(spell, p, true).0);
        !spell_casts
            .iter()
            .take_while(|e| !std::ptr::eq(**e, k))
            .any(|e| e.at <= k.at && e.at.saturating_add(cd_ms) > window)
    };
    for e in prior() {
        if e.src == k.dst {
            if e.kind == "SPELL_CAST_START" {
                // An instant proc can start and finish at the same timestamp as the prior cast.
                if completed.is_some_and(|c| e.at > c.at) {
                    completed = None;
                }
                stopped = None;
                open = Some(e);
            } else if (e.cast() || e.kind == "SPELL_CAST_FAILED")
                && let Some(start) = open
                && start.id == e.id
            {
                if e.cast() && e.at.saturating_sub(start.at) >= 100 && k.at - e.at <= 500 {
                    completed = Some(e);
                    cast_start = start.at;
                } else if e.kind == "SPELL_CAST_FAILED" && k.at.saturating_sub(e.at) <= 500 {
                    stopped = Some(start);
                }
                open = None;
            }
        }
        if e.dst == k.dst && e.kind == "SPELL_INTERRUPT" {
            open = None;
            stopped = None;
        }
    }
    let penance = prior()
        .filter(|e| e.src == k.dst && e.cast() && e.name == "Penance" && k.at - e.at <= 2000)
        .last();

    let near = || s.events.iter().filter(|e| e.at.abs_diff(k.at) <= 500);
    let hit = match result {
        Some(KickResult::Interrupt(i)) => Some(i),
        _ => None,
    };
    let immune = matches!(result, Some(KickResult::Immune));
    let precognition =
        near().any(|e| e.dst == k.dst && e.id == 377362 && e.apply() && e.at.abs_diff(k.at) <= 100);
    let mut reason = if let Some(i) = hit {
        format!("Interrupted {}.", i.extra)
    } else if immune {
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
        let known_interruptible =
            classes::is_important_cast(start.id) || classes::is_important_heal(start.id);
        let never_finished = !s.events.iter().any(|e| {
            e.at >= start.at
                && e.at.saturating_sub(start.at) <= 3500
                && ((e.src == k.dst && e.cast() && e.id == start.id)
                    || (e.dst == k.dst && e.kind == "SPELL_INTERRUPT"))
        });
        if known_interruptible && k.at - start.at <= 500 && never_finished {
            tip = Some(format!(
                "Wait for a committed cast bar before pressing {}; a stopped cast may be movement or a fake.",
                k.name
            ));
            format!(
                "Kicked after a stopped {} cast ({} ms after start).",
                start.name,
                k.at - start.at
            )
        } else {
            tip = Some(format!(
                "Check in game whether {} can be interrupted before spending {} on it again.",
                start.name, k.name
            ));
            format!(
                "{} started {} ms before the kick. No interrupt was logged.",
                start.name,
                k.at - start.at
            )
        }
    } else if let Some(start) = stopped {
        tip = Some(format!(
            "Wait for a committed cast bar before pressing {}; a stopped cast may be movement or a fake.",
            k.name
        ));
        format!("Kicked after a stopped {} cast.", start.name)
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
fn possible(
    s: &Segment,
    ledger: &ledger::Ledger,
    k: &SpellDef,
    cd_ms: u32,
    spell_casts: &[&Event],
) -> Vec<Prompt> {
    let mut out = vec![];
    let mut positions = BTreeMap::new();
    let mut starts = BTreeMap::new();
    let mut immune = BTreeSet::new();
    let mut ready = 0u32;
    let mut cast_idx = 0usize;
    let owner_team = s.players.get(&s.me).map_or(0, |p| p.team);
    for e in &s.events {
        if let Some((who, x, y)) = &e.position {
            positions.insert(who, (e.at, *x, *y));
        }
        if cast_idx < spell_casts.len() && std::ptr::eq(spell_casts[cast_idx], e) {
            ready = ready.max(e.at.saturating_add(cd_ms));
            cast_idx += 1;
        }
        if classes::is_immune_aura(e.id) {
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
        let is_heal = classes::is_important_heal(e.id);
        if (!classes::is_important_cast(e.id) && !is_heal)
            || s.players
                .get(&e.src)
                .is_none_or(|p| p.team == owner_team)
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
        if is_heal {
            let enemy_low = s.players.iter().any(|(guid, p)| {
                p.team != owner_team
                    && ledger
                        .health_at(guid, e.at, 2_000)
                        .is_some_and(|(_, cur, max)| u64::from(cur) * 100 < u64::from(max) * 40)
            });
            if !enemy_low {
                continue;
            }
        }
        if spell_casts
            .iter()
            .any(|a| a.dst == e.src && a.at >= e.at && a.at - e.at <= 500)
            || s.own_death.is_some_and(|t| t <= e.at)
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
    s.r.rules = (RULE_VERSION, DATA_REVISION);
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
    let ledger = ledger::build(s);
    let me = &s.players[&s.me];
    let same_build = s.r.replay.build == SUPPORTED_BUILD;
    let casts: Vec<_> = s
        .events
        .iter()
        .filter(|e| e.cast() && e.at <= end && is_actor_source(s, &e.src, true))
        .collect();

    let mut kick_entries: Vec<(Kick, Option<String>)> = vec![];
    let mut consumed_kick_results = BTreeSet::new();
    for spell in classes::spells_for_spec(me.spec) {
        let spell_casts = dedup_spell_casts(
            s,
            spell,
            casts
                .iter()
                .copied()
                .filter(|e| {
                    is_actor_source(s, &e.src, spell.include_pet_casts)
                        && spell.matches_cast(e.id)
                })
                .collect(),
        );
        let times: Vec<_> = spell_casts.iter().map(|e| e.at).collect();
        if !classes::spell_eligible(spell, me, same_build, times.len()) {
            continue;
        }
        let (cd_ms, charges) = classes::resolve_cooldown(spell, me, same_build);
        if spell.category == SpellCategory::Kick {
            let results =
                match_kick_results(s, Some(spell), &spell_casts, &mut consumed_kick_results);
            kick_entries.extend(
                spell_casts
                    .iter()
                    .zip(results)
                    .map(|(e, res)| attempt_for_spell(s, Some(spell), e, &spell_casts, res)),
            );
            if same_build {
                s.r.possible
                    .extend(possible(s, &ledger, spell, cd_ms, &spell_casts));
            }
        }
        if spell.category == SpellCategory::Trinket {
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
        let (unused, _) = idle(&times, start, end, cd_ms, charges);
        let mut prev = start;
        let mut longest = 0;
        for t in times.iter().chain(std::iter::once(&end)) {
            let t = (*t).clamp(start, end);
            longest = longest.max(t.saturating_sub(prev));
            prev = t
        }
        s.r.cooldowns.push(Cooldown {
            id: spell.id,
            spell: spell.name.into(),
            category: spell.category.as_str().into(),
            uses: times.len(),
            first_ms: times.first().copied(),
            longest_unused_ms: longest,
            ready_unused_ms: (first_damage.is_some()
                && same_build
                && cd_ms > 0
                && !spell.conditional)
                .then_some(unused),
            confidence: if spell.pvp_verified && same_build {
                "Medium"
            } else {
                "Low"
            }
            .into(),
            cd_ms,
            situational: spell.situational,
            charges,
        });
    }
    kick_entries.sort_by_key(|(k, _)| k.at_ms);
    let (kicks, kick_tips): (Vec<_>, Vec<_>) = kick_entries.into_iter().unzip();
    s.r.kicks = kicks;
    s.r.possible.sort_by_key(|p| p.at_ms);
    s.r.death_findings = death::review(s);
    s.r.slips = slips::detect(s, &ledger, start, end, &s.r.death_findings);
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
    let extra = classes::run_extra_findings(&ClassRoundContext {
        segment: s,
        player: &s.players[&s.me],
        start_ms: start,
        end_ms: end,
        same_build,
    });
    if !extra.is_empty() {
        s.r.findings.extend(extra);
        s.r.findings.truncate(3);
    }
    if !s.r.slips.is_empty() {
        for sl in &s.r.slips {
            s.r.findings.push(Finding {
                round: 1,
                at_ms: sl.at_ms,
                fact: sl.fact.clone(),
                confidence: sl.confidence.clone(),
                tip: sl.tip.clone(),
            });
        }
        s.r.findings.truncate(3);
    }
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
pub(crate) const MEDALLION_FOLLOWUP_MS: u32 = 6_000;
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
                classes::all_spells()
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
    if let Some(anchor) = r.kicks.iter().find(|k| k.landed).or_else(|| r.kicks.first()) {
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
            anchor.at_ms,
            format!("{landed} of {} kicks interrupted a cast.", r.kicks.len()),
            tip,
            "High",
        );
    }
    if let Some(t) = r.trinkets.iter().find(|t| !t.removed.is_empty()) {
        let removed = t.removed.join(", ");
        let tip = r
            .control
            .iter()
            .find(|c| c.at_ms > t.at_ms && c.at_ms - t.at_ms <= MEDALLION_FOLLOWUP_MS)
            .map_or_else(String::new, |c| {
                format!(
                    "Before pressing Medallion, check for their next control. {} hit you {:.1} s after you broke {removed}.",
                    c.spell,
                    (c.at_ms - t.at_ms) as f64 / 1000.
                )
            });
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
        assert_eq!(idle(&[1000, 3000], 0, 12000, 10000, 2), (4000, true));
        assert_eq!(idle(&[1000, 3000], 0, 6000, 10000, 2), (3000, false));
        assert_eq!(idle(&[1000, 3000], 0, 14000, 10000, 1), (2000, true));
    }
    #[test]
    fn prompt_requires_position_readiness_and_action() {
        let d = classes::find_spell_by_cast(147362).unwrap();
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
        fn dedup_for<'a>(seg: &'a Segment, d: &SpellDef) -> Vec<&'a Event> {
            dedup_spell_casts(
                seg,
                d,
                seg.events
                    .iter()
                    .filter(|e| {
                        e.cast()
                            && is_actor_source(seg, &e.src, d.include_pet_casts)
                            && d.matches_cast(e.id)
                    })
                    .collect(),
            )
        }
        let l = ledger::build(&s);
        assert!(possible(&s, &l, d, d.cd_ms, &dedup_for(&s, d)).is_empty());
        s.events[0].position = Some(("p".into(), 1., 1.));
        s.events[1].position = Some(("q".into(), 40., 1.));
        assert_eq!(possible(&s, &l, d, d.cd_ms, &dedup_for(&s, d)).len(), 1);
        s.r.control.push(Control {
            at_ms: 1600,
            duration_ms: 1000,
            ..Default::default()
        });
        assert!(possible(&s, &l, d, d.cd_ms, &dedup_for(&s, d)).is_empty());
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
        assert!(possible(&s, &l, d, d.cd_ms, &dedup_for(&s, d)).is_empty());
    }

    #[test]
    fn f3_cross_target_pet_and_alias_casts_are_not_deduped() {
        let mut s = Segment::default();
        s.me = "Player-0".into();
        s.r.duration_ms = 20_000;
        s.r.replay.build = SUPPORTED_BUILD.into();
        s.players.insert(
            "Player-0".into(),
            parse::Player {
                team: 0,
                spec: 265, // Affliction Warlock (Spell Lock 19647, alias 119910, include_pet_casts)
                ..Default::default()
            },
        );
        s.players.insert(
            "Player-1".into(),
            parse::Player {
                team: 1,
                spec: 257,
                ..Default::default()
            },
        );
        s.players.insert(
            "Player-2".into(),
            parse::Player {
                team: 1,
                spec: 64,
                ..Default::default()
            },
        );
        s.owners
            .insert("Pet-0-Felhunter".into(), "Player-0".into());
        s.events = vec![
            Event {
                at: 3000,
                kind: "SPELL_CAST_START".into(),
                src: "Player-2".into(),
                dst: "Player-0".into(),
                id: 118,
                name: "Polymorph".into(),
                ..Default::default()
            },
            Event {
                at: 4000,
                kind: "SPELL_CAST_SUCCESS".into(),
                src: "Pet-0-Felhunter".into(),
                dst: "Player-1".into(),
                id: 19647,
                name: "Spell Lock".into(),
                ..Default::default()
            },
            Event {
                at: 4001,
                kind: "SPELL_MISSED".into(),
                src: "Pet-0-Felhunter".into(),
                dst: "Player-1".into(),
                id: 19647,
                name: "Spell Lock".into(),
                extra: "IMMUNE".into(),
                ..Default::default()
            },
            Event {
                at: 4100,
                kind: "SPELL_CAST_SUCCESS".into(),
                src: "Player-0".into(),
                dst: "Player-2".into(),
                id: 119910,
                name: "Spell Lock".into(),
                ..Default::default()
            },
            Event {
                at: 4102,
                kind: "SPELL_INTERRUPT".into(),
                src: "Player-0".into(),
                dst: "Player-2".into(),
                id: 119910,
                name: "Spell Lock".into(),
                extra: "Polymorph".into(),
                ..Default::default()
            },
        ];
        run(&mut s);
        assert_eq!(s.r.kicks.len(), 2);
        assert!(!s.r.kicks[0].landed);
        assert_eq!(s.r.kicks[0].reason, "Immune.");
        assert_eq!(s.r.kicks[0].target.id, 257);
        assert!(s.r.kicks[1].landed);
        assert_eq!(s.r.kicks[1].reason, "Interrupted Polymorph.");
        assert_eq!(s.r.kicks[1].target.id, 64);
        assert!(s.r.cooldowns.iter().any(|c| c.id == 19647 && c.uses == 2));
    }

    #[test]
    fn f3_out_of_order_timestamps_are_not_deduped() {
        let spell = classes::find_spell_by_cast(19647).unwrap();
        let mut s = Segment::default();
        s.me = "Player-0".into();
        s.owners
            .insert("Pet-0-Felhunter".into(), "Player-0".into());
        let events = [
            Event {
                at: 4100,
                kind: "SPELL_CAST_SUCCESS".into(),
                src: "Player-0".into(),
                dst: "Player-1".into(),
                id: 119910,
                name: "Spell Lock".into(),
                ..Default::default()
            },
            Event {
                at: 4000,
                kind: "SPELL_CAST_SUCCESS".into(),
                src: "Pet-0-Felhunter".into(),
                dst: "Player-1".into(),
                id: 19647,
                name: "Spell Lock".into(),
                ..Default::default()
            },
        ];
        let refs: Vec<&Event> = events.iter().collect();
        let deduped = dedup_spell_casts(&s, spell, refs);
        assert_eq!(deduped.len(), 2);
        assert_eq!(deduped[0].at, 4100);
        assert_eq!(deduped[1].at, 4000);
    }

    #[test]
    fn f3_single_interrupt_or_missed_cannot_be_consumed_twice() {
        // Case 1: One SPELL_INTERRUPT with two distinct casts 300 ms apart on same target.
        let mut s = Segment::default();
        s.me = "Player-0".into();
        s.r.duration_ms = 20_000;
        s.r.replay.build = SUPPORTED_BUILD.into();
        s.players.insert(
            "Player-0".into(),
            parse::Player {
                team: 0,
                spec: 265,
                ..Default::default()
            },
        );
        s.players.insert(
            "Player-1".into(),
            parse::Player {
                team: 1,
                spec: 257,
                ..Default::default()
            },
        );
        s.events = vec![
            Event {
                at: 3000,
                kind: "SPELL_CAST_START".into(),
                src: "Player-1".into(),
                dst: "Player-0".into(),
                id: 5782,
                name: "Fear".into(),
                ..Default::default()
            },
            Event {
                at: 4000,
                kind: "SPELL_CAST_SUCCESS".into(),
                src: "Player-0".into(),
                dst: "Player-1".into(),
                id: 19647,
                name: "Spell Lock".into(),
                ..Default::default()
            },
            Event {
                at: 4002,
                kind: "SPELL_INTERRUPT".into(),
                src: "Player-0".into(),
                dst: "Player-1".into(),
                id: 19647,
                name: "Spell Lock".into(),
                extra: "Fear".into(),
                ..Default::default()
            },
            Event {
                at: 4300,
                kind: "SPELL_CAST_SUCCESS".into(),
                src: "Player-0".into(),
                dst: "Player-1".into(),
                id: 19647,
                name: "Spell Lock".into(),
                ..Default::default()
            },
        ];
        run(&mut s);
        assert_eq!(s.r.kicks.len(), 2);
        assert_eq!(s.r.kicks.iter().filter(|k| k.landed).count(), 1);
        assert!(s.r.kicks[0].landed);
        assert!(!s.r.kicks[1].landed);

        // Case 2: One SPELL_MISSED (IMMUNE) with two distinct casts 300 ms apart on same target.
        let mut s2 = Segment::default();
        s2.me = "Player-0".into();
        s2.r.duration_ms = 20_000;
        s2.r.replay.build = SUPPORTED_BUILD.into();
        s2.players.insert(
            "Player-0".into(),
            parse::Player {
                team: 0,
                spec: 265,
                ..Default::default()
            },
        );
        s2.players.insert(
            "Player-1".into(),
            parse::Player {
                team: 1,
                spec: 257,
                ..Default::default()
            },
        );
        s2.events = vec![
            Event {
                at: 4000,
                kind: "SPELL_CAST_SUCCESS".into(),
                src: "Player-0".into(),
                dst: "Player-1".into(),
                id: 19647,
                name: "Spell Lock".into(),
                ..Default::default()
            },
            Event {
                at: 4001,
                kind: "SPELL_MISSED".into(),
                src: "Player-0".into(),
                dst: "Player-1".into(),
                id: 19647,
                name: "Spell Lock".into(),
                extra: "IMMUNE".into(),
                ..Default::default()
            },
            Event {
                at: 4300,
                kind: "SPELL_CAST_SUCCESS".into(),
                src: "Player-0".into(),
                dst: "Player-1".into(),
                id: 19647,
                name: "Spell Lock".into(),
                ..Default::default()
            },
        ];
        run(&mut s2);
        assert_eq!(s2.r.kicks.len(), 2);
        assert_eq!(
            s2.r.kicks.iter().filter(|k| k.reason == "Immune.").count(),
            1
        );
        assert_eq!(s2.r.kicks[0].reason, "Immune.");
        assert_ne!(s2.r.kicks[1].reason, "Immune.");
    }

    #[test]
    fn f3_possible_readiness_matches_deduped_cast_timeline() {
        let spell = classes::find_spell_by_cast(19647).unwrap();
        let mut s = Segment::default();
        s.me = "Player-0".into();
        s.r.duration_ms = 30_000;
        s.r.replay.build = SUPPORTED_BUILD.into();
        s.players.insert(
            "Player-0".into(),
            parse::Player {
                team: 0,
                spec: 265,
                ..Default::default()
            },
        );
        s.players.insert(
            "Player-1".into(),
            parse::Player {
                team: 1,
                spec: 257,
                ..Default::default()
            },
        );
        s.owners
            .insert("Pet-0-Felhunter".into(), "Player-0".into());
        // Canonical pet cast at t=1000 followed by duplicate Command Demon alias at t=1200.
        // Dedup keeps the canonical t=1000 cast, so cd_ms=24_000 is ready at t=25_000
        // (NOT t=25_200). An enemy cast finishing at t=25_550 has 550 ms >= 500 ms ready window.
        s.events = vec![
            Event {
                at: 1000,
                kind: "SPELL_CAST_SUCCESS".into(),
                src: "Pet-0-Felhunter".into(),
                dst: "Player-1".into(),
                id: 19647,
                name: "Spell Lock".into(),
                ..Default::default()
            },
            Event {
                at: 1200,
                kind: "SPELL_CAST_SUCCESS".into(),
                src: "Player-0".into(),
                dst: "Player-1".into(),
                id: 119910,
                name: "Spell Lock".into(),
                ..Default::default()
            },
            Event {
                at: 24_500,
                kind: "SPELL_CAST_START".into(),
                src: "Player-1".into(),
                dst: "Player-0".into(),
                id: 5782,
                name: "Fear".into(),
                position: Some(("Player-0".into(), 1.0, 1.0)),
                ..Default::default()
            },
            Event {
                at: 25_550,
                kind: "SPELL_CAST_SUCCESS".into(),
                src: "Player-1".into(),
                dst: "Player-0".into(),
                id: 5782,
                name: "Fear".into(),
                position: Some(("Player-1".into(), 20.0, 1.0)),
                ..Default::default()
            },
        ];
        run(&mut s);
        assert!(s.r.cooldowns.iter().any(|c| c.id == spell.id && c.uses == 1));
        assert_eq!(s.r.possible.len(), 1);
        assert_eq!(s.r.possible[0].at_ms, 25_550);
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
        for id in [1543, 5116, 5938, 6770, 19801, 57934] {
            assert!(
                classes::all_spells()
                    .iter()
                    .any(|d| d.id == id && d.situational),
                "spell {id} must be marked situational"
            );
        }
        assert!(
            classes::all_spells()
                .iter()
                .any(|d| d.id == 213691 && !d.situational)
        );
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
        assert!(
            !classes::all_spells()
                .iter()
                .any(|d| matches!(d.id, 236776 | 203155))
        );
        assert!(classes::all_spells().iter().any(|d| d.id == 269513
            && d.specs.contains(&259)
            && d.specs.contains(&261)
            && d.requires == classes::SpellRequires::Pvp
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

    #[test]
    fn p4_medallion_followup_uses_six_second_window() {
        let mut r_within = Round {
            trinkets: vec![Trinket {
                at_ms: 10_000,
                removed: vec!["Kidney Shot".into()],
            }],
            control: vec![Control {
                spell: "Blind".into(),
                at_ms: 13_000, // +3s
                ..Default::default()
            }],
            ..Default::default()
        };
        r_within.findings = findings(&r_within, &[]);
        assert!(
            r_within.findings[0]
                .tip
                .contains("Blind hit you 3.0 s after you broke Kidney Shot"),
            "control at +3s must populate Medallion tip: {:?}",
            r_within.findings
        );
        assert_eq!(
            crate::actionable_mistakes(&r_within)
                .iter()
                .filter(|m| m.kind == "Medallion, then new control")
                .count(),
            1
        );

        let mut r_far = Round {
            trinkets: vec![Trinket {
                at_ms: 10_000,
                removed: vec!["Kidney Shot".into()],
            }],
            control: vec![Control {
                spell: "Blind".into(),
                at_ms: 100_000, // +90s
                ..Default::default()
            }],
            ..Default::default()
        };
        r_far.findings = findings(&r_far, &[]);
        assert!(
            r_far.findings[0].tip.is_empty(),
            "control at +90s must NOT populate Medallion tip: {:?}",
            r_far.findings
        );
        assert_eq!(
            crate::actionable_mistakes(&r_far)
                .iter()
                .filter(|m| m.kind == "Medallion, then new control")
                .count(),
            0
        );

        // Exact boundary: +6.0s counts, +6.001s does not.
        r_far.control[0].at_ms = 16_000;
        assert!(!findings(&r_far, &[])[0].tip.is_empty());
        r_far.control[0].at_ms = 16_001;
        assert!(findings(&r_far, &[])[0].tip.is_empty());
    }

    #[test]
    fn p3_zero_of_four_kicks_and_truncated_findings_still_count_missed_kicks() {
        let mk_miss = |at_ms| Kick {
            at_ms,
            spell: "Counter Shot".into(),
            landed: false,
            reason: "No cast was interrupted.".into(),
            ..Default::default()
        };
        let mut r = Round {
            kicks: vec![mk_miss(1000), mk_miss(2000), mk_miss(3000), mk_miss(4000)],
            ..Default::default()
        };
        r.findings = findings(&r, &[]);
        assert!(
            r.findings
                .iter()
                .any(|f| f.fact == "0 of 4 kicks interrupted a cast."),
            "0 of 4 should produce summary finding: {:?}",
            r.findings
        );
        let mistakes = crate::actionable_mistakes(&r);
        assert_eq!(mistakes.len(), 4, "0 of 4 kicks must yield 4 mistakes");

        // Even with >3 findings pushing the kick summary out of `rows.truncate(3)`,
        // all missed kicks are still counted directly from `r.kicks`.
        let mut crowded = Round {
            complete: true,
            active_ms: 90_000,
            duration_ms: 90_000,
            replay: Replay {
                build: SUPPORTED_BUILD.into(),
                ..Default::default()
            },
            death: Some(Death {
                at_ms: 85_000,
                damage: BTreeMap::from([("Frost Mage · Glacial Spike".into(), 200_000)]),
                ..Default::default()
            }),
            cooldowns: vec![Cooldown {
                id: 213691,
                spell: "Scatter Shot".into(),
                cd_ms: 30_000,
                longest_unused_ms: 85_000,
                ..Default::default()
            }],
            trinkets: vec![Trinket {
                at_ms: 20_000,
                removed: vec!["Kidney Shot".into()],
            }],
            control: vec![Control {
                spell: "Blind".into(),
                at_ms: 22_000,
                ..Default::default()
            }],
            kicks: vec![
                Kick {
                    at_ms: 10_000,
                    spell: "Counter Shot".into(),
                    landed: false,
                    precognition: true,
                    reason: "The kick was late by 30 ms after Fear completed.".into(),
                    ..Default::default()
                },
                mk_miss(30_000),
                mk_miss(50_000),
                mk_miss(70_000),
            ],
            ..Default::default()
        };
        crowded.findings = findings(
            &crowded,
            &[Some("Check kick timing.".into()), None, None, None],
        );
        assert_eq!(crowded.findings.len(), 3, "engine caps findings at 3");
        assert!(
            !crowded
                .findings
                .iter()
                .any(|f| f.fact.contains("kicks interrupted a cast")),
            "kick summary was truncated out: {:?}",
            crowded.findings
        );
        let kick_mistakes: Vec<_> = crate::actionable_mistakes(&crowded)
            .into_iter()
            .filter(|m| m.kind.starts_with("Kick "))
            .collect();
        assert_eq!(
            kick_mistakes.len(),
            4,
            "all 4 missed kicks must still be counted when findings are truncated"
        );
    }

    #[test]
    fn r13_expanded_kick_catalog_heal_under_40pct_and_stopped_cast() {
        let d = classes::find_spell_by_cast(147362).unwrap();
        let mut s = Segment::default();
        s.me = "p".into();
        s.r.replay.build = SUPPORTED_BUILD.into();
        s.players.insert("p".into(), parse::Player { team: 0, spec: 254, ..Default::default() });
        s.players.insert("q".into(), parse::Player { team: 1, spec: 257, ..Default::default() });

        // 1. Expanded catalog includes Polymorph (118) without needing low enemy HP.
        s.events = vec![
            Event {
                at: 1000,
                kind: "SPELL_CAST_START".into(),
                src: "q".into(),
                id: 118,
                name: "Polymorph".into(),
                position: Some(("p".into(), 0.0, 0.0)),
                ..Default::default()
            },
            Event {
                at: 2500,
                kind: "SPELL_CAST_SUCCESS".into(),
                src: "q".into(),
                id: 118,
                name: "Polymorph".into(),
                position: Some(("q".into(), 20.0, 0.0)),
                ..Default::default()
            },
        ];
        let l = ledger::build(&s);
        let prompts = possible(&s, &l, d, d.cd_ms, &[]);
        assert_eq!(prompts.len(), 1);
        assert_eq!(prompts[0].spell, "Polymorph");

        // 2. Major heal (Flash Heal 2061) suppressed when enemy is healthy (80%), fires under 40%.
        s.events[0].id = 2061;
        s.events[0].name = "Flash Heal".into();
        s.events[0].health = Some(("q".into(), 800, 1000));
        s.events[1].id = 2061;
        s.events[1].name = "Flash Heal".into();
        let l_hi = ledger::build(&s);
        assert!(possible(&s, &l_hi, d, d.cd_ms, &[]).is_empty());

        s.events[0].health = Some(("q".into(), 350, 1000));
        let l_lo = ledger::build(&s);
        assert_eq!(possible(&s, &l_lo, d, d.cd_ms, &[]).len(), 1);

        // 3. Stopped known interruptible cast (Polymorph 118) kicked within 500 ms labels stopped cast cleanly.
        let mut s2 = Segment::default();
        s2.me = "p".into();
        s2.players.insert("p".into(), parse::Player { team: 0, spec: 254, ..Default::default() });
        s2.players.insert("q".into(), parse::Player { team: 1, spec: 64, ..Default::default() });
        s2.events = vec![
            Event {
                at: 5000,
                kind: "SPELL_CAST_START".into(),
                src: "q".into(),
                id: 118,
                name: "Polymorph".into(),
                ..Default::default()
            },
            Event {
                at: 5350,
                kind: "SPELL_CAST_SUCCESS".into(),
                src: "p".into(),
                dst: "q".into(),
                id: 147362,
                name: "Counter Shot".into(),
                ..Default::default()
            },
        ];
        let (k, tip) = attempt(&s2, &s2.events[1]);
        assert!(k.reason.contains("Kicked after a stopped Polymorph cast"), "got: {}", k.reason);
        assert!(tip.unwrap().contains("movement or a fake"));
    }
}
