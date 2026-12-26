use super::*;
use classes::{ClassRoundContext, SpellCategory, SpellDef};
use parse::{Event, EventKind, Segment, UnitId};

/// Discipline Priest Penance & Dark Reprimand cast/channel spell IDs (locale-independent).
const PENANCE_CAST_IDS: &[u32] = &[47540, 400169, 373129, 47666, 47750];

pub(crate) const TRK_FOLLOWUP_TIP_PREFIX_V7: &str = "Enemy follow-up CC was still available -> wait for their next control before pressing Medallion. ";

/// Shared actionable tip generator for missed kicks used by both `analyze` and `insights`.
pub(crate) fn kick_tip(k: &Kick) -> String {
    match k.resolved_outcome() {
        KickOutcome::Late { spell, late_ms } => {
            let what = if spell.is_empty() {
                "the cast"
            } else {
                spell.as_str()
            };
            format!(
                "Cast finished {late_ms} ms before {} hit {what} -> track the cast bar earlier or hold {} once the cast finishes.",
                k.spell, k.spell
            )
        }
        KickOutcome::StoppedCast { spell, .. } => {
            let what = if spell.is_empty() {
                "cast"
            } else {
                spell.as_str()
            };
            format!(
                "Stopped {what} cast (movement or a fake) -> wait for a committed cast bar before pressing {}.",
                k.spell
            )
        }
        KickOutcome::CastActiveNoInterrupt { spell, .. } => {
            let what = if spell.is_empty() {
                "that spell"
            } else {
                spell.as_str()
            };
            format!(
                "No interrupt logged on {what} -> confirm whether {what} can be interrupted before spending {} on it.",
                k.spell
            )
        }
        KickOutcome::Penance => {
            format!(
                "Penance channel was not interrupted -> kick earlier in the channel or hold {} to avoid giving Precognition.",
                k.spell
            )
        }
        _ if k.precognition => {
            let who = k.target.label();
            let who = if who.trim().is_empty() || who.contains("Unknown") {
                "Target".to_string()
            } else {
                who
            };
            format!(
                "{who} gained 4 s of Precognition immunity -> wait for a moving cast bar before pressing {}.",
                k.spell
            )
        }
        _ => format!(
            "No interrupt logged for {} -> hold {} until an enemy commits to an interruptible cast.",
            k.spell, k.spell
        ),
    }
}

/// Apply the current situational marks to a stored round, which may predate them.
pub(crate) fn mark_situational(r: &mut crate::Round) {
    for c in &mut r.cooldowns {
        c.situational = classes::all_spells()
            .iter()
            .any(|d| d.id == c.id && d.situational);
    }
    let situational_ids: BTreeSet<u32> = r
        .cooldowns
        .iter()
        .filter(|c| c.situational)
        .map(|c| c.id)
        .collect();
    let situational_names: BTreeSet<String> = r
        .cooldowns
        .iter()
        .filter(|c| c.situational)
        .map(|c| c.spell.clone())
        .collect();
    let is_situational_unused = |f: &Finding| match f.resolved_kind(r) {
        FindingKind::UnusedCooldown {
            spell_id, spell, ..
        } => {
            (spell_id != 0 && situational_ids.contains(&spell_id))
                || situational_names.contains(&spell)
        }
        _ => false,
    };
    let keep_flags: Vec<bool> = r
        .findings
        .iter()
        .map(|f| !is_situational_unused(f))
        .collect();
    let keep_all_flags: Vec<bool> = r
        .all_findings
        .iter()
        .map(|f| !is_situational_unused(f))
        .collect();
    let mut keep_it = keep_flags.into_iter();
    r.findings.retain(|_| keep_it.next().unwrap_or(true));
    let mut keep_all_it = keep_all_flags.into_iter();
    r.all_findings
        .retain(|_| keep_all_it.next().unwrap_or(true));
}
impl Event {
    pub(super) fn cast(&self) -> bool {
        self.kind == EventKind::SpellCastSuccess
    }
    pub(super) fn apply(&self) -> bool {
        matches!(
            self.kind,
            EventKind::SpellAuraApplied | EventKind::SpellAuraRefresh
        )
    }
    pub(super) fn remove(&self) -> bool {
        matches!(
            self.kind,
            EventKind::SpellAuraRemoved
                | EventKind::SpellAuraBroken
                | EventKind::SpellAuraBrokenSpell
        )
    }
}
fn actor(s: &Segment, id: UnitId) -> Spec {
    let owner = ledger::resolve_owner(s, id);
    s.players
        .get(&owner)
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
            caster_class: actor(s, e.src).class,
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
        let key = (e.src, e.id);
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
// Model serial recharge via canonical `cooldown::CooldownTimeline`.
fn idle(times: &[u32], start: u32, end: u32, cd_ms: u32, charges: u32) -> (u32, bool) {
    cooldown::CooldownTimeline::from_uses(cd_ms, charges, times).idle_ms(start, end)
}
const CAST_DEDUP_WINDOW_MS: u32 = 250;

fn same_source_or_owner_pair(s: &Segment, include_pet_casts: bool, a: UnitId, b: UnitId) -> bool {
    if a == b {
        return true;
    }
    if !include_pet_casts {
        return false;
    }
    s.owners.get(&a).is_some_and(|&o| o == b) || s.owners.get(&b).is_some_and(|&o| o == a)
}

fn is_duplicate_cast(s: &Segment, spell: &SpellDef, prev: &Event, curr: &Event) -> bool {
    let Some(dt) = curr.at.checked_sub(prev.at) else {
        return false;
    };
    dt <= CAST_DEDUP_WINDOW_MS
        && prev.dst == curr.dst
        && same_source_or_owner_pair(s, spell.include_pet_casts, prev.src, curr.src)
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
fn is_actor_source(s: &Segment, src: UnitId, include_pet_casts: bool) -> bool {
    src == s.me || (include_pet_casts && s.owners.get(&src).is_some_and(|&owner| owner == s.me))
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
            && same_source_or_owner_pair(s, include_pet, cast.src, ev.src)
            && (ev.id == cast.id || spell.is_some_and(|d| d.matches_cast(ev.id)))
    };

    let mut int_candidates: Vec<(u32, usize, usize)> = Vec::new();
    for (cast_idx, cast) in casts.iter().enumerate() {
        for (ev_idx, ev) in s.events.iter().enumerate() {
            if !consumed.contains(&ev_idx)
                && ev.kind == EventKind::SpellInterrupt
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
                && ev.kind == EventKind::SpellMissed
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
                        && is_actor_source(s, e.src, d.include_pet_casts)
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
            || !is_verified_build(&s.r.replay.build)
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
            if e.kind == EventKind::SpellCastStart {
                // An instant proc can start and finish at the same timestamp as the prior cast.
                if completed.is_some_and(|c| e.at > c.at) {
                    completed = None;
                }
                stopped = None;
                open = Some(e);
            } else if (e.cast() || e.kind == EventKind::SpellCastFailed)
                && let Some(start) = open
                && start.id == e.id
            {
                if e.cast() && e.at.saturating_sub(start.at) >= 100 && k.at - e.at <= 500 {
                    completed = Some(e);
                    cast_start = start.at;
                } else if e.kind == EventKind::SpellCastFailed && k.at.saturating_sub(e.at) <= 500 {
                    stopped = Some(start);
                }
                open = None;
            }
        }
        if e.dst == k.dst && e.kind == EventKind::SpellInterrupt {
            open = None;
            stopped = None;
        }
    }
    let penance = prior()
        .filter(|e| {
            e.src == k.dst && e.cast() && PENANCE_CAST_IDS.contains(&e.id) && k.at - e.at <= 2000
        })
        .last();

    let near = || s.events.iter().filter(|e| e.at.abs_diff(k.at) <= 500);
    let hit = match result {
        Some(KickResult::Interrupt(i)) => Some(i),
        _ => None,
    };
    let immune = matches!(result, Some(KickResult::Immune));
    let precognition =
        near().any(|e| e.dst == k.dst && e.id == 377362 && e.apply() && e.at.abs_diff(k.at) <= 100);
    let target = actor(s, k.dst);
    let (mut reason, outcome, emit_tip) = if let Some(i) = hit {
        (
            format!("Interrupted {}.", i.extra),
            KickOutcome::Interrupted {
                spell: i.extra.clone(),
            },
            None,
        )
    } else if immune {
        ("Immune.".into(), KickOutcome::Immune, None)
    } else if near().any(|e| {
        if e.kind != EventKind::SpellInterrupt || e.dst != k.dst || e.at > k.at {
            return false;
        }
        let kicker = ledger::resolve_owner(s, e.src);
        kicker != s.me
            && s.players
                .get(&kicker)
                .is_some_and(|p| s.players.get(&s.me).is_some_and(|me| p.team == me.team))
    }) {
        (
            "A teammate kicked first.".into(),
            KickOutcome::TeammateFirst,
            None,
        )
    } else if let Some(start) =
        open.filter(|e| k.at - e.at <= 3000 && penance.is_none_or(|p| p.at < e.at))
    {
        let known_interruptible =
            classes::is_important_cast(start.id) || classes::is_important_heal(start.id);
        let never_finished = !s.events.iter().any(|e| {
            e.at >= start.at
                && e.at.saturating_sub(start.at) <= 3500
                && ((e.src == k.dst && e.cast() && e.id == start.id)
                    || (e.dst == k.dst && e.kind == EventKind::SpellInterrupt))
        });
        if known_interruptible && k.at - start.at <= 500 && never_finished {
            let after_ms = k.at - start.at;
            (
                format!(
                    "Kicked after a stopped {} cast ({after_ms} ms after start).",
                    start.name
                ),
                KickOutcome::StoppedCast {
                    spell: start.name.clone(),
                    after_ms: Some(after_ms),
                },
                Some(true),
            )
        } else {
            let after_ms = k.at - start.at;
            (
                format!(
                    "{} started {after_ms} ms before the kick. No interrupt was logged.",
                    start.name
                ),
                KickOutcome::CastActiveNoInterrupt {
                    spell: start.name.clone(),
                    after_ms,
                },
                Some(true),
            )
        }
    } else if let Some(start) = stopped {
        (
            format!("Kicked after a stopped {} cast.", start.name),
            KickOutcome::StoppedCast {
                spell: start.name.clone(),
                after_ms: None,
            },
            Some(true),
        )
    } else if let Some(c) = completed {
        let late_ms = k.at - c.at;
        (
            format!(
                "The kick was late by {late_ms} ms after {} completed.",
                c.name
            ),
            KickOutcome::Late {
                spell: c.name.clone(),
                late_ms,
            },
            Some(actionable(cast_start, c.at)),
        )
    } else if let Some(c) = penance {
        (
            "No interrupt logged after Penance began.".into(),
            KickOutcome::Penance,
            precognition.then(|| actionable(c.at, k.at)),
        )
    } else if precognition {
        (
            "No interrupt logged.".into(),
            KickOutcome::NoInterrupt,
            Some(true),
        )
    } else if !s.events.iter().any(|e| {
        e.src == k.dst
            && e.at <= k.at
            && k.at - e.at < 5000
            && (e.kind == EventKind::SpellCastStart || e.cast())
    }) {
        (
            "No cast recorded in the prior 5 s.".into(),
            KickOutcome::NoRecentCast,
            None,
        )
    } else {
        (
            "No interrupt logged. Cause unknown.".into(),
            KickOutcome::Unknown,
            None,
        )
    };
    if precognition {
        reason.push_str(" The target gained Precognition.")
    }
    let kick = Kick {
        at_ms: k.at,
        spell: k.name.clone(),
        target,
        landed: hit.is_some(),
        precognition,
        reason,
        outcome: Some(outcome),
    };
    let tip = emit_tip.map(|is_actionable| {
        if is_actionable {
            kick_tip(&kick)
        } else {
            String::new()
        }
    });
    (kick, tip)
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
        if let Some((x, y)) = e.position
            && e.adv_unit != parse::NO_UNIT
        {
            positions.insert(e.adv_unit, (e.at, x, y));
        }
        if cast_idx < spell_casts.len() && std::ptr::eq(spell_casts[cast_idx], e) {
            ready = ready.max(e.at.saturating_add(cd_ms));
            cast_idx += 1;
        }
        if classes::is_immune_aura(e.id) {
            if e.apply() {
                immune.insert((e.dst, e.id));
            }
            if e.remove() {
                immune.remove(&(e.dst, e.id));
            }
        }
        if e.kind == EventKind::SpellInterrupt {
            starts.retain(|&(id, _), _| id != e.dst);
        }
        let is_heal = classes::is_important_heal(e.id);
        if (!classes::is_important_cast(e.id) && !is_heal)
            || s.players.get(&e.src).is_none_or(|p| p.team == owner_team)
        {
            continue;
        }
        let key = (e.src, e.id);
        if e.kind == EventKind::SpellCastStart {
            starts.insert(key, e.at);
            continue;
        }
        if e.kind == EventKind::SpellCastFailed {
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
            let enemy_low = s.players.iter().any(|(&uid, p)| {
                p.team != owner_team
                    && ledger
                        .health_at(uid, e.at, 2_000)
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
            || immune.iter().any(|&(id, _)| id == e.src)
            || s.r
                .control
                .iter()
                .any(|c| c.at_ms <= e.at && c.at_ms + c.duration_ms >= e.at - 500)
            || s.events.iter().any(|a| {
                a.kind == EventKind::SpellInterrupt
                    && a.dst == s.me
                    && a.at <= e.at
                    && e.at - a.at < 6000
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
            enemy: actor(s, e.src),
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
    let same_build = is_verified_build(&s.r.replay.build);
    let casts: Vec<_> = s
        .events
        .iter()
        .filter(|e| e.cast() && e.at <= end && is_actor_source(s, e.src, true))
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
                    is_actor_source(s, e.src, spell.include_pet_casts) && spell.matches_cast(e.id)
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
            if same_build && !s.r.bracket.is_bg() {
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
            cast_times: times,
        });
    }
    kick_entries.sort_by_key(|(k, _)| k.at_ms);
    let (kicks, kick_tips): (Vec<_>, Vec<_>) = kick_entries.into_iter().unzip();
    s.r.kicks = kicks;
    s.r.possible.sort_by_key(|p| p.at_ms);
    s.r.death_findings = death::review(s, &ledger);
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
                let source = format!("{} · {}", actor(s, e.src).label(), e.name);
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
            first: Some(s.death.as_ref().is_some_and(|&(_, dst, _)| dst == s.me)),
        });
    }

    let mut all_findings = findings_untruncated(&s.r, &kick_tips);
    let extra = if s.r.bracket.is_bg() {
        Vec::new()
    } else {
        classes::run_extra_findings(&ClassRoundContext {
            segment: s,
            player: &s.players[&s.me],
            start_ms: start,
            end_ms: end,
            same_build,
        })
    };
    if !extra.is_empty() {
        all_findings.extend(extra.iter().cloned());
    }
    s.r.all_findings = all_findings;

    // Compact 3-card view stays capped at 3 while `all_findings` preserves everything.
    s.r.findings = findings(&s.r, &kick_tips);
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
                kind: Some(FindingKind::Slip {
                    rule: sl.rule.clone(),
                }),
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
fn findings_untruncated(r: &Round, tips: &[Option<String>]) -> Vec<Finding> {
    let mut rows = vec![];
    let mut add = |at_ms, fact, tip, confidence: &str, kind: FindingKind| {
        rows.push(Finding {
            at_ms,
            fact,
            tip,
            confidence: confidence.into(),
            round: 1,
            kind: Some(kind),
        })
    };
    if !r.bracket.is_bg()
        && let Some((k, tip)) = r
            .kicks
            .iter()
            .zip(tips)
            .filter_map(|(k, t)| Some((k, t.as_ref()?)))
            .filter(|(k, _)| {
                !matches!(
                    k.resolved_outcome(),
                    KickOutcome::Immune | KickOutcome::TeammateFirst
                )
            })
            .min_by_key(|(k, _)| {
                let outcome = k.resolved_outcome();
                (
                    !k.precognition,
                    !matches!(outcome, KickOutcome::Late { .. }),
                    !matches!(outcome, KickOutcome::CastActiveNoInterrupt { .. }),
                )
            })
    {
        add(
            k.at_ms,
            format!("You used {} on {}. {}", k.spell, k.target.label(), k.reason),
            tip.clone(),
            "Medium",
            FindingKind::KickMiss {
                spell: k.spell.clone(),
            },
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
            FindingKind::DeathRecap {
                source: source.clone(),
                damage: n,
            },
        );
    }
    if r.complete
        && !r.bracket.is_bg()
        && r.active_ms >= MIN_UNUSED_MS
        && is_verified_build(&r.replay.build)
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
                "{} was estimated ready with no casts in {seconds} s (dynamic CDR not modeled) -> look for an earlier opening to spend it.",
                c.spell
            ),
            "High",
            FindingKind::UnusedCooldown {
                spell_id: c.id,
                spell: c.spell.clone(),
                seconds,
            },
        );
    }
    let landed = r.kicks.iter().filter(|k| k.landed).count();
    if let Some(anchor) = r
        .kicks
        .iter()
        .find(|k| k.landed)
        .or_else(|| r.kicks.first())
    {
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
                .filter_map(|k| match k.resolved_outcome() {
                    KickOutcome::Interrupted { spell } if !spell.is_empty() => Some(spell),
                    _ => None,
                })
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
            FindingKind::KickSummary {
                landed,
                total: r.kicks.len(),
            },
        );
    }
    let removed_trinkets: Vec<&Trinket> = r
        .trinkets
        .iter()
        .filter(|t| !t.removed.is_empty())
        .collect();
    if !removed_trinkets.is_empty() {
        let verified_arena = is_verified_build(&r.replay.build) && !r.bracket.is_bg();
        let mut emitted_followup = false;
        if verified_arena {
            for t in &removed_trinkets {
                if let Some(c) = r
                    .control
                    .iter()
                    .find(|c| c.at_ms > t.at_ms && c.at_ms - t.at_ms <= MEDALLION_FOLLOWUP_MS)
                {
                    let removed = t.removed.join(", ");
                    let tip = format!(
                        "{TRK_FOLLOWUP_TIP_PREFIX_V7}{} hit you {:.1} s after you broke {removed}.",
                        c.spell,
                        (c.at_ms - t.at_ms) as f64 / 1000.
                    );
                    add(
                        t.at_ms,
                        format!("{removed} ended at Medallion use."),
                        tip,
                        "High",
                        FindingKind::TrinketUse { followup_cc: true },
                    );
                    emitted_followup = true;
                }
            }
        }
        if !emitted_followup {
            let t = removed_trinkets[0];
            let removed = t.removed.join(", ");
            add(
                t.at_ms,
                format!("{removed} ended at Medallion use."),
                String::new(),
                "High",
                FindingKind::TrinketUse { followup_cc: false },
            );
        }
    }
    rows
}

fn findings(r: &Round, tips: &[Option<String>]) -> Vec<Finding> {
    let mut rows = findings_untruncated(r, tips);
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
        let p = s.guids.intern("p");
        let q = s.guids.intern("q");
        s.me = p;
        s.players.insert(p, parse::Player::default());
        s.players.insert(
            q,
            parse::Player {
                team: 1,
                ..Default::default()
            },
        );
        let make = |at, kind: EventKind| Event {
            at,
            kind,
            src: q,
            id: 5782,
            name: "Fear".into(),
            ..Default::default()
        };
        s.events = vec![
            make(1000, EventKind::SpellCastStart),
            make(2000, EventKind::SpellCastSuccess),
        ];
        fn dedup_for<'a>(seg: &'a Segment, d: &SpellDef) -> Vec<&'a Event> {
            dedup_spell_casts(
                seg,
                d,
                seg.events
                    .iter()
                    .filter(|e| {
                        e.cast()
                            && is_actor_source(seg, e.src, d.include_pet_casts)
                            && d.matches_cast(e.id)
                    })
                    .collect(),
            )
        }
        let l = ledger::build(&s);
        assert!(possible(&s, &l, d, d.cd_ms, &dedup_for(&s, d)).is_empty());
        s.events[0].adv_unit = p;
        s.events[0].position = Some((1., 1.));
        s.events[1].adv_unit = q;
        s.events[1].position = Some((40., 1.));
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
                kind: EventKind::SpellCastSuccess,
                src: p,
                id: d.id,
                ..Default::default()
            },
        );
        assert!(possible(&s, &l, d, d.cd_ms, &dedup_for(&s, d)).is_empty());
    }

    #[test]
    fn f3_cross_target_pet_and_alias_casts_are_not_deduped() {
        let mut s = Segment::default();
        let p0 = s.guids.intern("Player-0");
        let p1 = s.guids.intern("Player-1");
        let p2 = s.guids.intern("Player-2");
        let pet = s.guids.intern("Pet-0-Felhunter");
        s.me = p0;
        s.r.duration_ms = 20_000;
        s.r.replay.build = SUPPORTED_BUILD.into();
        s.players.insert(
            p0,
            parse::Player {
                team: 0,
                spec: 265, // Affliction Warlock (Spell Lock 19647, alias 119910, include_pet_casts)
                ..Default::default()
            },
        );
        s.players.insert(
            p1,
            parse::Player {
                team: 1,
                spec: 257,
                ..Default::default()
            },
        );
        s.players.insert(
            p2,
            parse::Player {
                team: 1,
                spec: 64,
                ..Default::default()
            },
        );
        s.owners.insert(pet, p0);
        s.events = vec![
            Event {
                at: 3000,
                kind: EventKind::SpellCastStart,
                src: p2,
                dst: p0,
                id: 118,
                name: "Polymorph".into(),
                ..Default::default()
            },
            Event {
                at: 4000,
                kind: EventKind::SpellCastSuccess,
                src: pet,
                dst: p1,
                id: 19647,
                name: "Spell Lock".into(),
                ..Default::default()
            },
            Event {
                at: 4001,
                kind: EventKind::SpellMissed,
                src: pet,
                dst: p1,
                id: 19647,
                name: "Spell Lock".into(),
                extra: "IMMUNE".into(),
                ..Default::default()
            },
            Event {
                at: 4100,
                kind: EventKind::SpellCastSuccess,
                src: p0,
                dst: p2,
                id: 119910,
                name: "Spell Lock".into(),
                ..Default::default()
            },
            Event {
                at: 4102,
                kind: EventKind::SpellInterrupt,
                src: p0,
                dst: p2,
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
        assert!(
            s.r.cooldowns
                .iter()
                .any(|c| c.id == 19647 && c.uses == 2 && c.cast_times == vec![4000, 4100])
        );
    }

    #[test]
    fn f3_out_of_order_timestamps_are_not_deduped() {
        let spell = classes::find_spell_by_cast(19647).unwrap();
        let mut s = Segment::default();
        let p0 = s.guids.intern("Player-0");
        let p1 = s.guids.intern("Player-1");
        let pet = s.guids.intern("Pet-0-Felhunter");
        s.me = p0;
        s.owners.insert(pet, p0);
        let events = [
            Event {
                at: 4100,
                kind: EventKind::SpellCastSuccess,
                src: p0,
                dst: p1,
                id: 119910,
                name: "Spell Lock".into(),
                ..Default::default()
            },
            Event {
                at: 4000,
                kind: EventKind::SpellCastSuccess,
                src: pet,
                dst: p1,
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
        let p0 = s.guids.intern("Player-0");
        let p1 = s.guids.intern("Player-1");
        s.me = p0;
        s.r.duration_ms = 20_000;
        s.r.replay.build = SUPPORTED_BUILD.into();
        s.players.insert(
            p0,
            parse::Player {
                team: 0,
                spec: 265,
                ..Default::default()
            },
        );
        s.players.insert(
            p1,
            parse::Player {
                team: 1,
                spec: 257,
                ..Default::default()
            },
        );
        s.events = vec![
            Event {
                at: 3000,
                kind: EventKind::SpellCastStart,
                src: p1,
                dst: p0,
                id: 5782,
                name: "Fear".into(),
                ..Default::default()
            },
            Event {
                at: 4000,
                kind: EventKind::SpellCastSuccess,
                src: p0,
                dst: p1,
                id: 19647,
                name: "Spell Lock".into(),
                ..Default::default()
            },
            Event {
                at: 4002,
                kind: EventKind::SpellInterrupt,
                src: p0,
                dst: p1,
                id: 19647,
                name: "Spell Lock".into(),
                extra: "Fear".into(),
                ..Default::default()
            },
            Event {
                at: 4300,
                kind: EventKind::SpellCastSuccess,
                src: p0,
                dst: p1,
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
        let p0 = s2.guids.intern("Player-0");
        let p1 = s2.guids.intern("Player-1");
        s2.me = p0;
        s2.r.duration_ms = 20_000;
        s2.r.replay.build = SUPPORTED_BUILD.into();
        s2.players.insert(
            p0,
            parse::Player {
                team: 0,
                spec: 265,
                ..Default::default()
            },
        );
        s2.players.insert(
            p1,
            parse::Player {
                team: 1,
                spec: 257,
                ..Default::default()
            },
        );
        s2.events = vec![
            Event {
                at: 4000,
                kind: EventKind::SpellCastSuccess,
                src: p0,
                dst: p1,
                id: 19647,
                name: "Spell Lock".into(),
                ..Default::default()
            },
            Event {
                at: 4001,
                kind: EventKind::SpellMissed,
                src: p0,
                dst: p1,
                id: 19647,
                name: "Spell Lock".into(),
                extra: "IMMUNE".into(),
                ..Default::default()
            },
            Event {
                at: 4300,
                kind: EventKind::SpellCastSuccess,
                src: p0,
                dst: p1,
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
        let p0 = s.guids.intern("Player-0");
        let p1 = s.guids.intern("Player-1");
        let pet = s.guids.intern("Pet-0-Felhunter");
        s.me = p0;
        s.r.duration_ms = 30_000;
        s.r.replay.build = SUPPORTED_BUILD.into();
        s.players.insert(
            p0,
            parse::Player {
                team: 0,
                spec: 265,
                ..Default::default()
            },
        );
        s.players.insert(
            p1,
            parse::Player {
                team: 1,
                spec: 257,
                ..Default::default()
            },
        );
        s.owners.insert(pet, p0);
        // Canonical pet cast at t=1000 followed by duplicate Command Demon alias at t=1200.
        // Dedup keeps the canonical t=1000 cast, so cd_ms=24_000 is ready at t=25_000
        // (NOT t=25_200). An enemy cast finishing at t=25_550 has 550 ms >= 500 ms ready window.
        s.events = vec![
            Event {
                at: 1000,
                kind: EventKind::SpellCastSuccess,
                src: pet,
                dst: p1,
                id: 19647,
                name: "Spell Lock".into(),
                ..Default::default()
            },
            Event {
                at: 1200,
                kind: EventKind::SpellCastSuccess,
                src: p0,
                dst: p1,
                id: 119910,
                name: "Spell Lock".into(),
                ..Default::default()
            },
            Event {
                at: 24_500,
                kind: EventKind::SpellCastStart,
                src: p1,
                dst: p0,
                id: 5782,
                name: "Fear".into(),
                adv_unit: p0,
                position: Some((1.0, 1.0)),
                ..Default::default()
            },
            Event {
                at: 25_550,
                kind: EventKind::SpellCastSuccess,
                src: p1,
                dst: p0,
                id: 5782,
                name: "Fear".into(),
                adv_unit: p1,
                position: Some((20.0, 1.0)),
                ..Default::default()
            },
        ];
        run(&mut s);
        assert!(
            s.r.cooldowns
                .iter()
                .any(|c| c.id == spell.id && c.uses == 1 && c.cast_times == vec![1000])
        );
        assert_eq!(s.r.possible.len(), 1);
        assert_eq!(s.r.possible[0].at_ms, 25_550);
    }

    #[test]
    fn p1_3_teammate_pet_interrupt_is_attributed_to_teammate() {
        let mut s = Segment::default();
        let me = s.guids.intern("Player-0");
        let ally = s.guids.intern("Player-1");
        let ally_pet = s.guids.intern("Pet-1-Felhunter");
        let enemy = s.guids.intern("Player-2");
        s.me = me;
        s.r.duration_ms = 20_000;
        s.r.replay.build = SUPPORTED_BUILD.into();
        s.players.insert(
            me,
            parse::Player {
                team: 0,
                spec: 254,
                ..Default::default()
            },
        );
        s.players.insert(
            ally,
            parse::Player {
                team: 0,
                spec: 265,
                ..Default::default()
            },
        );
        s.players.insert(
            enemy,
            parse::Player {
                team: 1,
                spec: 256,
                ..Default::default()
            },
        );
        s.owners.insert(ally_pet, ally);
        s.events = vec![
            Event {
                at: 3000,
                kind: EventKind::SpellCastStart,
                src: enemy,
                dst: me,
                id: 118,
                name: "Polymorph".into(),
                ..Default::default()
            },
            Event {
                at: 3500,
                kind: EventKind::SpellInterrupt,
                src: ally_pet,
                dst: enemy,
                id: 19647,
                name: "Spell Lock".into(),
                extra: "Polymorph".into(),
                ..Default::default()
            },
            Event {
                at: 3600,
                kind: EventKind::SpellCastSuccess,
                src: me,
                dst: enemy,
                id: 147362,
                name: "Counter Shot".into(),
                ..Default::default()
            },
        ];
        let (k, _) = attempt(&s, &s.events[2]);
        assert!(!k.landed);
        assert_eq!(k.reason, "A teammate kicked first.");
    }

    #[test]
    fn p1_10_localized_penance_matched_by_spell_id() {
        let mut s = Segment::default();
        let me = s.guids.intern("Player-0");
        let enemy = s.guids.intern("Player-1");
        s.me = me;
        s.r.duration_ms = 20_000;
        s.r.replay.build = SUPPORTED_BUILD.into();
        s.players.insert(
            me,
            parse::Player {
                team: 0,
                spec: 254,
                ..Default::default()
            },
        );
        s.players.insert(
            enemy,
            parse::Player {
                team: 1,
                spec: 256,
                ..Default::default()
            },
        );
        s.events = vec![
            Event {
                at: 5000,
                kind: EventKind::SpellCastSuccess,
                src: enemy,
                dst: me,
                id: 47540,
                name: "Sühne".into(), // German client localized name for Penance
                ..Default::default()
            },
            Event {
                at: 6200,
                kind: EventKind::SpellCastSuccess,
                src: me,
                dst: enemy,
                id: 147362,
                name: "Gegenschuss".into(),
                ..Default::default()
            },
        ];
        let (k, _) = attempt(&s, &s.events[1]);
        assert_eq!(k.reason, "No interrupt logged after Penance began.");
    }
}

#[cfg(test)]
mod review_tests {
    use super::*;
    fn event(src: UnitId, at: u32, id: u32, name: &str, kind: EventKind) -> Event {
        Event {
            src,
            at,
            id,
            name: name.into(),
            kind,
            ..Default::default()
        }
    }
    #[test]
    fn r1_new_cast_overrides_late_even_when_it_stops() {
        let mut s = Segment::default();
        let p = s.guids.intern("p");
        let q = s.guids.intern("q");
        s.me = p;
        s.events = vec![
            event(q, 100, 1, "Devour", EventKind::SpellCastStart),
            event(q, 1100, 1, "Devour", EventKind::SpellCastSuccess),
            event(q, 1101, 2, "Collapsing Star", EventKind::SpellCastStart),
            Event {
                src: p,
                dst: q,
                ..event(q, 1364, 1766, "Kick", EventKind::SpellCastSuccess)
            },
        ];
        let (k, t) = attempt(&s, &s.events[3]);
        assert!(k.reason.contains("Collapsing Star started 263 ms"));
        assert!(!k.reason.contains("late"));
        assert!(t.unwrap().contains("whether Collapsing Star"));
        s.events.insert(
            3,
            event(q, 1200, 2, "Collapsing Star", EventKind::SpellCastFailed),
        );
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
            replay: Replay {
                build: SUPPORTED_BUILD.into(),
                ..Default::default()
            },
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
        // Unverified build gates `trk.followup` mistake emission (ADR-0001).
        r.replay.build = "12.9.9".into();
        let unverified = findings(&r, &[]);
        assert!(unverified[0].tip.is_empty());
        assert_eq!(
            unverified[0].kind,
            Some(FindingKind::TrinketUse { followup_cc: false })
        );
    }

    #[test]
    fn p4_medallion_followup_uses_six_second_window() {
        let mut r_within = Round {
            replay: Replay {
                build: SUPPORTED_BUILD.into(),
                ..Default::default()
            },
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
            replay: Replay {
                build: SUPPORTED_BUILD.into(),
                ..Default::default()
            },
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

        // Second Medallion use in a long round is also checked for follow-up control.
        let mut r_two = Round {
            replay: Replay {
                build: SUPPORTED_BUILD.into(),
                ..Default::default()
            },
            trinkets: vec![
                Trinket {
                    at_ms: 10_000,
                    removed: vec!["Kidney Shot".into()],
                },
                Trinket {
                    at_ms: 140_000,
                    removed: vec!["Polymorph".into()],
                },
            ],
            control: vec![Control {
                spell: "Fear".into(),
                at_ms: 143_000,
                ..Default::default()
            }],
            ..Default::default()
        };
        r_two.all_findings = findings_untruncated(&r_two, &[]);
        let ms = crate::round_mistakes(&r_two, false);
        assert_eq!(ms.len(), 1);
        assert_eq!(ms[0].rule_slug, "trk.followup");
        assert_eq!(ms[0].at_ms, 140_000);
    }

    #[test]
    fn p3_zero_of_four_kicks_and_truncated_findings_still_count_missed_kicks() {
        let mk_stopped = |at_ms| Kick {
            at_ms,
            spell: "Counter Shot".into(),
            landed: false,
            reason: "Kicked after a stopped Fear cast (300 ms after start).".into(),
            outcome: Some(KickOutcome::StoppedCast {
                spell: "Fear".into(),
                after_ms: Some(300),
            }),
            ..Default::default()
        };
        let mk_unexplained = |at_ms| Kick {
            at_ms,
            spell: "Counter Shot".into(),
            landed: false,
            reason: "No cast recorded in the prior 5 s.".into(),
            outcome: Some(KickOutcome::NoRecentCast),
            ..Default::default()
        };
        // v7: 0/4 unexplained/immune/teammate kicks do NOT flood Mistakes; actionable
        // StoppedCast / CastActiveNoInterrupt / Late / Precog kicks still promote cleanly.
        let mut r_noise = Round {
            kicks: vec![
                mk_unexplained(1000),
                Kick {
                    at_ms: 2000,
                    spell: "Counter Shot".into(),
                    landed: false,
                    reason: "Immune.".into(),
                    outcome: Some(KickOutcome::Immune),
                    ..Default::default()
                },
                Kick {
                    at_ms: 3000,
                    spell: "Counter Shot".into(),
                    landed: false,
                    reason: "A teammate kicked first.".into(),
                    outcome: Some(KickOutcome::TeammateFirst),
                    ..Default::default()
                },
                Kick {
                    at_ms: 4000,
                    spell: "Counter Shot".into(),
                    landed: false,
                    reason: "No interrupt logged. Cause unknown.".into(),
                    outcome: Some(KickOutcome::Unknown),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        r_noise.findings = findings(&r_noise, &[]);
        assert!(
            r_noise
                .findings
                .iter()
                .any(|f| f.fact == "0 of 4 kicks interrupted a cast."),
            "0 of 4 should produce summary finding: {:?}",
            r_noise.findings
        );
        assert!(
            crate::actionable_mistakes(&r_noise).is_empty(),
            "v7 must not promote Immune/TeammateFirst/NoRecentCast/Unknown on low accuracy alone"
        );

        let mut r = Round {
            kicks: vec![
                mk_stopped(1000),
                mk_stopped(2000),
                mk_stopped(3000),
                mk_stopped(4000),
            ],
            ..Default::default()
        };
        r.findings = findings(&r, &[]);
        let mistakes = crate::actionable_mistakes(&r);
        assert_eq!(
            mistakes.len(),
            4,
            "0 of 4 StoppedCast kicks must yield 4 mistakes"
        );

        // Even with >3 findings pushing the kick summary out of `rows.truncate(3)`,
        // all actionable missed kicks are still counted directly from `r.kicks`.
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
                mk_stopped(30_000),
                mk_stopped(50_000),
                mk_stopped(70_000),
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
            "all 4 actionable missed kicks must still be counted when findings are truncated"
        );
    }

    #[test]
    fn r13_expanded_kick_catalog_heal_under_40pct_and_stopped_cast() {
        let d = classes::find_spell_by_cast(147362).unwrap();
        let mut s = Segment::default();
        let p = s.guids.intern("p");
        let q = s.guids.intern("q");
        s.me = p;
        s.r.replay.build = SUPPORTED_BUILD.into();
        s.players.insert(
            p,
            parse::Player {
                team: 0,
                spec: 254,
                ..Default::default()
            },
        );
        s.players.insert(
            q,
            parse::Player {
                team: 1,
                spec: 257,
                ..Default::default()
            },
        );

        // 1. Expanded catalog includes Polymorph (118) without needing low enemy HP.
        s.events = vec![
            Event {
                at: 1000,
                kind: EventKind::SpellCastStart,
                src: q,
                id: 118,
                name: "Polymorph".into(),
                adv_unit: p,
                position: Some((0.0, 0.0)),
                ..Default::default()
            },
            Event {
                at: 2500,
                kind: EventKind::SpellCastSuccess,
                src: q,
                id: 118,
                name: "Polymorph".into(),
                adv_unit: q,
                position: Some((20.0, 0.0)),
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
        s.events[0].adv_unit = q;
        s.events[0].health = Some((800, 1000));
        s.events[1].id = 2061;
        s.events[1].name = "Flash Heal".into();
        s.events.insert(
            0,
            Event {
                at: 1000,
                adv_unit: p,
                position: Some((0.0, 0.0)),
                ..Default::default()
            },
        );
        let l_hi = ledger::build(&s);
        assert!(possible(&s, &l_hi, d, d.cd_ms, &[]).is_empty());

        s.events[1].health = Some((350, 1000));
        let l_lo = ledger::build(&s);
        assert_eq!(possible(&s, &l_lo, d, d.cd_ms, &[]).len(), 1);

        // 3. Stopped known interruptible cast (Polymorph 118) kicked within 500 ms labels stopped cast cleanly.
        let mut s2 = Segment::default();
        let p2 = s2.guids.intern("p");
        let q2 = s2.guids.intern("q");
        s2.me = p2;
        s2.players.insert(
            p2,
            parse::Player {
                team: 0,
                spec: 254,
                ..Default::default()
            },
        );
        s2.players.insert(
            q2,
            parse::Player {
                team: 1,
                spec: 64,
                ..Default::default()
            },
        );
        s2.events = vec![
            Event {
                at: 5000,
                kind: EventKind::SpellCastStart,
                src: q2,
                id: 118,
                name: "Polymorph".into(),
                ..Default::default()
            },
            Event {
                at: 5350,
                kind: EventKind::SpellCastSuccess,
                src: p2,
                dst: q2,
                id: 147362,
                name: "Counter Shot".into(),
                ..Default::default()
            },
        ];
        let (k, tip) = attempt(&s2, &s2.events[1]);
        assert!(
            k.reason.contains("Kicked after a stopped Polymorph cast"),
            "got: {}",
            k.reason
        );
        assert!(tip.unwrap().contains("movement or a fake"));
    }

    #[test]
    fn p1_2_all_findings_preserves_mistakes_beyond_three_card_cap() {
        // Round with 1 owner death finding + 1 death recap + 1 late missed kick +
        // 1 unused priority cooldown + 1 Medallion-then-CC -> >3 findings total.
        let mut s = Segment::default();
        let me = s.guids.intern("Player-0");
        let enemy = s.guids.intern("Player-1");
        s.me = me;
        s.r.complete = true;
        s.r.duration_ms = 90_000;
        s.r.replay.build = SUPPORTED_BUILD.into();
        s.players.insert(
            me,
            parse::Player {
                team: 0,
                spec: 254, // MM Hunter (Counter Shot 147362, Scatter Shot 213691, Turtle 186265)
                entries: vec![],
                pvp: vec![213691],
                gear: vec![270605],
            },
        );
        s.players.insert(
            enemy,
            parse::Player {
                team: 1,
                spec: 267,
                ..Default::default()
            },
        );
        s.own_death = Some(85_000);
        s.death = Some((85_000, me, 0));
        s.events = vec![
            // First damage at 1s so active_ms >= 60s
            Event {
                at: 1_000,
                kind: EventKind::SpellDamage,
                src: enemy,
                dst: me,
                id: 116858,
                name: "Chaos Bolt".into(),
                damage: Some(10_000),
                school: 4,
                ..Default::default()
            },
            // Late Counter Shot after Chaos Bolt
            Event {
                at: 10_000,
                kind: EventKind::SpellCastStart,
                src: enemy,
                dst: me,
                id: 116858,
                name: "Chaos Bolt".into(),
                ..Default::default()
            },
            Event {
                at: 11_500,
                kind: EventKind::SpellCastSuccess,
                src: enemy,
                dst: me,
                id: 116858,
                name: "Chaos Bolt".into(),
                ..Default::default()
            },
            Event {
                at: 11_600,
                kind: EventKind::SpellCastSuccess,
                src: me,
                dst: enemy,
                id: 147362,
                name: "Counter Shot".into(),
                ..Default::default()
            },
            // Medallion clearing Kidney Shot, followed 2s later by Fear
            Event {
                at: 20_000,
                kind: EventKind::SpellAuraApplied,
                src: enemy,
                dst: me,
                id: 408,
                name: "Kidney Shot".into(),
                ..Default::default()
            },
            Event {
                at: 21_000,
                kind: EventKind::SpellAuraRemoved,
                src: enemy,
                dst: me,
                id: 408,
                name: "Kidney Shot".into(),
                ..Default::default()
            },
            Event {
                at: 21_020,
                kind: EventKind::SpellCastSuccess,
                src: me,
                dst: me,
                id: 336126,
                name: "Gladiator's Medallion".into(),
                ..Default::default()
            },
            Event {
                at: 23_000,
                kind: EventKind::SpellAuraApplied,
                src: enemy,
                dst: me,
                id: 118699,
                name: "Fear".into(),
                ..Default::default()
            },
            Event {
                at: 26_000,
                kind: EventKind::SpellAuraRemoved,
                src: enemy,
                dst: me,
                id: 118699,
                name: "Fear".into(),
                ..Default::default()
            },
            // Lethal burst at 83s..85s with Turtle ready (D1)
            Event {
                at: 83_000,
                kind: EventKind::SpellDamage,
                src: enemy,
                dst: me,
                id: 116858,
                name: "Chaos Bolt".into(),
                damage: Some(150_000),
                school: 4,
                ..Default::default()
            },
            Event {
                at: 84_800,
                kind: EventKind::SpellDamage,
                src: enemy,
                dst: me,
                id: 116858,
                name: "Chaos Bolt".into(),
                damage: Some(200_000),
                overkill: 50_000,
                school: 4,
                ..Default::default()
            },
            Event {
                at: 85_000,
                kind: EventKind::UnitDied,
                src: 0,
                dst: me,
                player_death: true,
                ..Default::default()
            },
        ];
        run(&mut s);

        // Card summary view stays capped at 3.
        assert_eq!(s.r.findings.len(), 3);
        // Untruncated all_findings preserves unused cooldown AND Medallion follow-up.
        assert!(
            s.r.all_findings.len() > 3,
            "all_findings must keep untruncated rows: {:?}",
            s.r.all_findings
        );
        let mistakes = crate::actionable_mistakes(&s.r);
        assert!(
            mistakes.len() >= 4,
            "all actionable mistakes (>3) must be counted in Trends/Review: {mistakes:?}"
        );
        assert!(mistakes.iter().any(|m| m.kind.contains("Died with")));
        assert!(
            mistakes
                .iter()
                .any(|m| m.kind == "Kick after the cast finished")
        );
        assert!(
            mistakes
                .iter()
                .any(|m| m.kind == "Medallion, then new control")
        );
        assert!(mistakes.iter().any(|m| m.kind.ends_with(" unused")));
    }
}
