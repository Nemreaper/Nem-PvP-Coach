//! Four-track interactive round timeline: Enemy Offensives, Your Defensives & Kicks,
//! CC / DR Windows, and Your HP %, with independent horizontal zoom/pan, disambiguated
//! ruler-scrub vs lane-pan interaction, legacy `timeline: None` fallbacks, view-time
//! `unused_warnings`, `OverlayPin` rendering, and shared `timeline_step_moments`.
use crate::{
    app::App,
    draw::*,
    model::{Cat, Mistake},
    theme::*,
    util::*,
};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, pos2,
    vec2,
};
use engine::{
    Outcome, Round, RoundMistake, Side, TimelineDefensiveKind, is_verified_build,
    replay::RoundSnapshot,
};

const LABEL_W: f32 = 148.0;
const RULER_H: f32 = 24.0;
const HEAD_H: f32 = 24.0;
const CHIP_ROW_H: f32 = 24.0;
const CHIP_ROW_GAP: f32 = 4.0;
/// Markers this close in time become one with a count.
const CLUSTER_MS: u32 = 4500;
const HEALER_CC_MIN_MS: u32 = 3_000;
const UNUSED_DEATH_WINDOW_MS: u32 = 5_000;
const UNUSED_CD_WINDOW_MS: u32 = 6_000;

const CC_OWNER_COLOR: Color32 = Color32::from_rgb(0x9E, 0x6B, 0xF5);
const CC_HEALER_COLOR: Color32 = Color32::from_rgb(0xC0, 0x84, 0xFC);

const TRACK_LABELS: [&str; 4] = [
    "Enemy Offensives",
    "Your Defensives & Kicks",
    "CC / DR Windows",
    "Your HP %",
];

/// Concrete seam for external round-level call pins (e.g. Wave 3B `CL4` Blitz call pins).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OverlayPin {
    pub at_ms: u32,
    pub label: String,
    pub text: String,
}

/// Classification for a step in `timeline_step_moments`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyMomentKind {
    GoodTrade,
    Mistake {
        cat: Cat,
        rule: String,
        text: String,
    },
    HealerCc,
    Death,
    OverlayPin,
}

impl KeyMomentKind {
    fn tag(&self) -> u8 {
        match self {
            Self::Mistake { .. } => 0,
            Self::GoodTrade => 1,
            Self::HealerCc => 2,
            Self::OverlayPin => 3,
            Self::Death => 4,
        }
    }
}

/// Stable identity for an active timeline step moment (`F1`), distinguishing
/// moments that share the exact same millisecond (including identical pins).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MomentIdentity {
    pub at_ms: u32,
    pub kind_tag: u8,
    pub label: String,
    pub ordinal: usize,
}

/// Compute per-index `MomentIdentity` values for a chronological `timeline_step_moments` slice.
fn moment_identities(moments: &[KeyMoment]) -> Vec<MomentIdentity> {
    let mut counts: std::collections::BTreeMap<(u32, u8, &str), usize> =
        std::collections::BTreeMap::new();
    moments
        .iter()
        .map(|km| {
            let tag = km.kind.tag();
            let entry = counts
                .entry((km.at_ms, tag, km.label.as_str()))
                .or_insert(0);
            let ordinal = *entry;
            *entry += 1;
            MomentIdentity {
                at_ms: km.at_ms,
                kind_tag: tag,
                label: km.label.clone(),
                ordinal,
            }
        })
        .collect()
}

/// One chronological Key Moment shared by the chip strip and `[` / `]` hotkeys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyMoment {
    pub at_ms: u32,
    pub label: String,
    pub tooltip: String,
    pub kind: KeyMomentKind,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Shape_ {
    Landed,
    Missed,
    Flag(Cat),
    Trinket,
    End(bool),
}

#[derive(Clone, Debug)]
pub struct Marker {
    pub at_ms: u32,
    pub shape: Shape_,
    /// Higher wins the shared marker: a mistake over a plain event.
    pub weight: u8,
    pub tip: String,
    /// The finding this marker stands for, for a mistake.
    pub pick: Option<String>,
}

/// Build the single chronological Key Moment list consumed by both the chip row and
/// `[` / `]` stepping hotkeys (`DN6`, `MT-F11`, `MT-N5`).
pub fn timeline_step_moments(
    r: &Round,
    mistakes: &[RoundMistake],
    extra_pins: &[OverlayPin],
) -> Vec<KeyMoment> {
    let mut out = Vec::new();

    if let Some(ts) = &r.timeline {
        for gt in &ts.good_trades {
            let enemies = if gt.enemy_spells.is_empty() {
                "enemy burst".to_string()
            } else {
                gt.enemy_spells.join(" + ")
            };
            let react = if gt.reaction_ms >= 0 {
                format!("+{} ms", gt.reaction_ms)
            } else {
                format!("{} ms", gt.reaction_ms)
            };
            out.push(KeyMoment {
                at_ms: gt.at_ms,
                label: format!("Good Trade · {}", gt.defensive_spell),
                tooltip: format!(
                    "{} Good Trade: {} into {} ({react})",
                    clock(gt.at_ms),
                    gt.defensive_spell,
                    enemies
                ),
                kind: KeyMomentKind::GoodTrade,
            });
        }

        for c in &ts.cc_windows {
            let dur = c.end_ms.saturating_sub(c.start_ms);
            if c.on_healer && dur >= HEALER_CC_MIN_MS {
                out.push(KeyMoment {
                    at_ms: c.start_ms,
                    label: format!("Healer CC · {}", c.spell_name),
                    tooltip: format!(
                        "{} Healer CC: {} ({}, {})",
                        clock(c.start_ms),
                        c.spell_name,
                        c.category,
                        secs1(dur)
                    ),
                    kind: KeyMomentKind::HealerCc,
                });
            }
        }
    }

    for m in mistakes {
        if m.dismissed {
            continue;
        }
        let cat: Cat = m.category.into();
        let label = if m.short_tag.is_empty() {
            cat.label().to_string()
        } else {
            m.short_tag.clone()
        };
        out.push(KeyMoment {
            at_ms: m.at_ms,
            label,
            tooltip: format!("{} {}", clock(m.at_ms), m.text),
            kind: KeyMomentKind::Mistake {
                cat,
                rule: m.rule_slug.clone(),
                text: m.text.clone(),
            },
        });
    }

    let deaths: Vec<u32> = r
        .timeline
        .as_ref()
        .filter(|ts| !ts.owner_deaths.is_empty())
        .map(|ts| ts.owner_deaths.clone())
        .unwrap_or_else(|| r.death.as_ref().map(|d| vec![d.at_ms]).unwrap_or_default());
    for death_ms in deaths {
        out.push(KeyMoment {
            at_ms: death_ms,
            label: "Death".to_string(),
            tooltip: format!("{} You died", clock(death_ms)),
            kind: KeyMomentKind::Death,
        });
    }

    for pin in extra_pins {
        let tooltip = if pin.text.is_empty() {
            format!("{} {}", clock(pin.at_ms), pin.label)
        } else {
            format!("{} {}: {}", clock(pin.at_ms), pin.label, pin.text)
        };
        out.push(KeyMoment {
            at_ms: pin.at_ms,
            label: pin.label.clone(),
            tooltip,
            kind: KeyMomentKind::OverlayPin,
        });
    }

    out.sort_by_key(|m| {
        let rank = match m.kind {
            KeyMomentKind::Mistake { .. } => 0u8,
            KeyMomentKind::GoodTrade => 1,
            KeyMomentKind::HealerCc => 2,
            KeyMomentKind::OverlayPin => 3,
            KeyMomentKind::Death => 4,
        };
        (m.at_ms, rank)
    });
    out
}

/// Jump playhead, center timeline pan if off-screen, and sync Inspector selection via
/// `app.pick_finding` matching `(at_ms, rule, text)` (`DN2`, `MT-N5`).
#[cfg(test)]
pub fn activate_key_moment(
    app: &mut App,
    r: &Round,
    ri: usize,
    moment: &KeyMoment,
    mistakes: &[Mistake],
    now: f64,
) {
    let fallback_id = MomentIdentity {
        at_ms: moment.at_ms,
        kind_tag: moment.kind.tag(),
        label: moment.label.clone(),
        ordinal: 0,
    };
    activate_key_moment_with_identity(app, r, ri, moment, fallback_id, mistakes, now);
}

fn activate_key_moment_with_identity(
    app: &mut App,
    r: &Round,
    ri: usize,
    moment: &KeyMoment,
    identity: MomentIdentity,
    mistakes: &[Mistake],
    now: f64,
) {
    let mut selected_time_kind = match &moment.kind {
        KeyMomentKind::Death => engine::local_replays::MistakeTimeKind::DeathWindow,
        _ => engine::local_replays::MistakeTimeKind::PointInTime,
    };
    if let KeyMomentKind::Mistake { rule, text, .. } = &moment.kind
        && let Some(m) = mistakes.iter().find(|m| {
            m.at_ms == moment.at_ms
                && m.rule.as_deref().unwrap_or("other") == rule.as_str()
                && m.text == *text
        })
    {
        selected_time_kind = m.time_kind();
        app.pick_finding(ri, m, now);
    } else {
        app.set_focus(ri, moment.at_ms, now);
    }
    if let Some(f) = &mut app.focus {
        f.moment_identity = Some(identity);
    }
    app.ensure_timeline_visible(&r.id, r.duration_ms, moment.at_ms);
    let apply_lead_in = matches!(
        moment.kind,
        KeyMomentKind::Mistake { .. } | KeyMomentKind::Death
    );
    app.inspect_replay_at(
        moment.at_ms,
        selected_time_kind,
        apply_lead_in,
        true,
        false,
        now,
    );
}

/// Step backward (`delta < 0`, `[`) or forward (`delta > 0`, `]`) through
/// `timeline_step_moments(r, engine_mistakes, extra_pins)` and activate the chosen moment (`DN3`, `F1`).
#[allow(clippy::too_many_arguments)]
pub fn step_moment(
    app: &mut App,
    r: &Round,
    ri: usize,
    engine_mistakes: &[RoundMistake],
    ui_mistakes: &[Mistake],
    extra_pins: &[OverlayPin],
    delta: isize,
    now: f64,
) -> Option<KeyMoment> {
    let moments = timeline_step_moments(r, engine_mistakes, extra_pins);
    if moments.is_empty() {
        return None;
    }
    let identities = moment_identities(&moments);
    let focus_for_round = app.focus.as_ref().filter(|f| f.round == ri);
    let cur_ms = focus_for_round
        .map(|f| f.at_ms)
        .or_else(|| ui_mistakes.first().map(|m| m.at_ms))
        .unwrap_or(r.duration_ms);
    let cur_moment_id = focus_for_round.and_then(|f| f.moment_identity.as_ref());
    let cur_identity = focus_for_round.and_then(|f| f.pick_identity.as_ref());

    // Priority: exact active MomentIdentity (`F1`) -> anchored Mistake pick_identity -> timestamp fallback.
    let exact_idx = cur_moment_id
        .and_then(|mid| identities.iter().position(|id| id == mid))
        .or_else(|| {
            cur_identity.and_then(|(id_at, id_rule, id_text)| {
                moments.iter().position(|km| {
                    matches!(
                        &km.kind,
                        KeyMomentKind::Mistake { rule, text, .. }
                            if km.at_ms == *id_at && rule == id_rule && text == id_text
                    )
                })
            })
        })
        .or_else(|| {
            if delta >= 0 {
                moments.iter().position(|km| km.at_ms == cur_ms)
            } else {
                moments.iter().rposition(|km| km.at_ms == cur_ms)
            }
        });

    let next_idx = if let Some(idx) = exact_idx {
        if delta >= 0 {
            (idx + 1).min(moments.len() - 1)
        } else {
            idx.saturating_sub(1)
        }
    } else if delta >= 0 {
        moments
            .iter()
            .position(|km| km.at_ms > cur_ms)
            .unwrap_or(moments.len() - 1)
    } else {
        moments
            .iter()
            .rposition(|km| km.at_ms < cur_ms)
            .unwrap_or(0)
    };

    let chosen = moments[next_idx].clone();
    let chosen_id = identities[next_idx].clone();
    activate_key_moment_with_identity(app, r, ri, &chosen, chosen_id, ui_mistakes, now);
    Some(chosen)
}

fn death_rule_slug(rule: engine::DeathRule) -> &'static str {
    match rule {
        engine::DeathRule::D1 => "death.d1",
        engine::DeathRule::D2 => "death.d2",
        engine::DeathRule::D3 => "death.d3",
    }
}

/// Derive Track 2 amber `unused_warnings` dynamically at view time (`MT-F6`, `DN5`, `F2`).
///
/// Honors active rule mutes and `Not fair` dismissals strictly per-save via `m.member_keys`
/// `(rule_slug, fact)`, filters `death_findings` to owner (`actor.side == Side::Owner &&
/// victim.side == Side::Owner`), and emits zero spans on Battlegrounds or unverified builds.
pub fn unused_warning_spans(r: &Round, active_mistakes: &[Mistake]) -> Vec<(u32, u32, String)> {
    if r.bracket.is_bg() || !is_verified_build(&r.replay.build) {
        return Vec::new();
    }

    let mut out: Vec<(u32, u32, String)> = Vec::new();
    for m in active_mistakes {
        if m.dismissed || m.who.is_some() {
            continue;
        }
        if m.rule.as_deref() == Some("cd.unused") {
            let start = m.at_ms.saturating_sub(UNUSED_CD_WINDOW_MS);
            let spell = m.spell.as_deref().unwrap_or(&m.tag);
            let label = format!("{spell} unused");
            out.push((start, m.at_ms, label));
        } else if m.cat == Cat::Survival {
            let has_owner_death_findings = r.death_findings.iter().any(|df| {
                df.actor.side == Side::Owner
                    && df.victim.side == Side::Owner
                    && df.finding.at_ms == m.at_ms
            });
            for df in &r.death_findings {
                if df.actor.side != Side::Owner
                    || df.victim.side != Side::Owner
                    || df.finding.at_ms != m.at_ms
                {
                    continue;
                }
                let slug = death_rule_slug(df.rule);
                let represented = if !m.member_keys.is_empty() {
                    m.member_keys
                        .iter()
                        .any(|(mr, mf)| mr == slug && mf == &df.finding.fact)
                } else {
                    m.rule.as_deref() == Some(slug) && m.text == df.finding.fact
                };
                if represented {
                    let start = m.at_ms.saturating_sub(UNUSED_DEATH_WINDOW_MS);
                    let label = format!("{} ready (unused before death)", df.spell);
                    out.push((start, m.at_ms, label));
                }
            }
            if !has_owner_death_findings
                && m.rule
                    .as_deref()
                    .is_some_and(|rule| rule.starts_with("death."))
                && let Some(d) = &r.death
                && d.at_ms == m.at_ms
                && !d.estimated_ready.is_empty()
            {
                let start = m.at_ms.saturating_sub(UNUSED_DEATH_WINDOW_MS);
                let label = format!(
                    "{} ready (unused before death)",
                    d.estimated_ready.join(", ")
                );
                out.push((start, m.at_ms, label));
            }
        }
    }

    out.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    out.dedup();
    out
}

/// Group markers that sit within `CLUSTER_MS` or `min_gap` of time of the first one.
pub fn cluster(mut markers: Vec<Marker>, min_gap: u32) -> Vec<Vec<Marker>> {
    markers.sort_by_key(|m| m.at_ms);
    let near = CLUSTER_MS.max(min_gap);
    let mut out: Vec<Vec<Marker>> = vec![];
    for m in markers {
        match out.last_mut() {
            Some(g) if m.at_ms - g[0].at_ms <= near => g.push(m),
            _ => out.push(vec![m]),
        }
    }
    out
}

/// The marker a shared one stands for.
fn lead(group: &[Marker]) -> &Marker {
    group
        .iter()
        .rev()
        .max_by_key(|m| m.weight)
        .expect("a cluster is never empty")
}

fn draw(p: &egui::Painter, c: Pos2, shape: Shape_, on: bool) {
    let ring = Stroke::new(1.5, if on { INK } else { WELL });
    match shape {
        Shape_::Landed => {
            p.circle(c, 4.5, WIN, Stroke::new(1.0, WELL));
        }
        Shape_::Missed => diamond(p, c, 6.5, ORANGE, ring),
        Shape_::Flag(cat) => {
            let color = if cat == Cat::Interrupt {
                ORANGE
            } else {
                cat.color()
            };
            diamond(p, c, 7.5, color, Stroke::new(1.5, INK));
        }
        Shape_::Trinket => diamond(p, c, 6.5, GOLD, ring),
        Shape_::End(won) => {
            p.rect_filled(
                Rect::from_center_size(c, vec2(3.0, 16.0)),
                1.0,
                if won { WIN } else { LOSS },
            );
        }
    }
}

/// Concise 5-second effective-damage summary for the owner's death marker tooltip.
/// Prefers structured `Death` damage (overkill removed), falling back to a recap finding.
fn death_summary(r: &Round, d: &engine::Death) -> Option<String> {
    if let Some((source, n)) = d
        .damage
        .iter()
        .map(|(source, n)| {
            (
                source.as_str(),
                n.saturating_sub(*d.overkill.get(source).unwrap_or(&0)),
            )
        })
        .filter(|(_, n)| *n > 0)
        .max_by_key(|(_, n)| *n)
    {
        return Some(format!(
            "{source} dealt {} in your last five seconds.",
            fmt_k(n)
        ));
    }
    r.findings.iter().find_map(|f| short_death_recap(&f.fact))
}

fn short_death_recap(fact: &str) -> Option<String> {
    let (head, _) = fact.split_once(" effective damage in the last five seconds.")?;
    let (source, n) = head.rsplit_once(" dealt ")?;
    let n: u64 = n.parse().ok().filter(|&n| n > 0)?;
    Some(format!(
        "{source} dealt {} in your last five seconds.",
        fmt_k(n)
    ))
}

/// Exact 4-track Marker-to-Lane mapping (`G1-D1`, `MT-F2`):
/// - Lane 0 (`Enemy Offensives`): `Flag(Pressure)`
/// - Lane 1 (`Your Defensives & Kicks`): `Trinket`, `Landed`, `Missed`, `Flag(Interrupt | Trinket)`
/// - Lane 2 (`CC / DR Windows`): `Flag(Control)`
/// - Lane 3 (`Your HP %`): `Flag(Survival)`, `End(bool)` (plus multi-death `owner_deaths` pins)
fn rows(r: &Round, mistakes: &[Mistake]) -> [Vec<Marker>; 4] {
    let mut offense_lane = vec![];
    let mut defense_kick_lane = vec![];
    let mut cc_lane = vec![];
    let mut hp_end_lane = vec![];

    for k in &r.kicks {
        // A missed kick that is also a mistake is drawn once, as the mistake.
        if mistakes
            .iter()
            .any(|m| m.cat == Cat::Interrupt && m.at_ms == k.at_ms)
        {
            continue;
        }
        let tip = if k.landed {
            format!(
                "{} interrupted {} ({})",
                clock(k.at_ms),
                kicked_spell(k),
                short_label(&k.target)
            )
        } else {
            format!("{} {}", clock(k.at_ms), kick_short(k))
        };
        defense_kick_lane.push(Marker {
            at_ms: k.at_ms,
            shape: if k.landed {
                Shape_::Landed
            } else {
                Shape_::Missed
            },
            weight: if k.landed { 0 } else { 1 },
            tip,
            pick: None,
        });
    }

    for t in &r.trinkets {
        defense_kick_lane.push(Marker {
            at_ms: t.at_ms,
            shape: Shape_::Trinket,
            weight: 1,
            tip: if t.removed.is_empty() {
                format!("{} Medallion used", clock(t.at_ms))
            } else {
                format!(
                    "{} Medallion cleared {}",
                    clock(t.at_ms),
                    t.removed.join(", ")
                )
            },
            pick: None,
        });
    }
    // Include post-death-1 BG trinket presses persisted in full-duration `TimelineSummary`.
    if let Some(ts) = &r.timeline {
        for d in &ts.player_defensives {
            if d.kind == TimelineDefensiveKind::Trinket
                && !r.trinkets.iter().any(|t| t.at_ms.abs_diff(d.at_ms) <= 250)
            {
                defense_kick_lane.push(Marker {
                    at_ms: d.at_ms,
                    shape: Shape_::Trinket,
                    weight: 1,
                    tip: format!("{} {} used", clock(d.at_ms), d.spell_name),
                    pick: None,
                });
            }
        }
    }

    let won = r.result == Outcome::Win;
    let multi_deaths = r
        .timeline
        .as_ref()
        .filter(|ts| !ts.owner_deaths.is_empty())
        .map(|ts| ts.owner_deaths.as_slice());

    if let Some(deaths) = multi_deaths {
        for &death_ms in deaths {
            let tip = if let Some(d) = r.death.as_ref().filter(|d| d.at_ms == death_ms) {
                match death_summary(r, d) {
                    Some(summary) => format!("{} You died\n{summary}", clock(death_ms)),
                    None => format!("{} You died", clock(death_ms)),
                }
            } else {
                format!("{} You died", clock(death_ms))
            };
            hp_end_lane.push(Marker {
                at_ms: death_ms,
                shape: Shape_::End(false),
                weight: 0,
                tip,
                pick: None,
            });
        }
    } else if let Some(d) = &r.death {
        let tip = match death_summary(r, d) {
            Some(summary) => format!("{} You died\n{summary}", clock(d.at_ms)),
            None => format!("{} You died", clock(d.at_ms)),
        };
        hp_end_lane.push(Marker {
            at_ms: d.at_ms,
            shape: Shape_::End(false),
            weight: 0,
            tip,
            pick: None,
        });
    } else if r.complete {
        hp_end_lane.push(Marker {
            at_ms: r.duration_ms,
            shape: Shape_::End(won),
            weight: 0,
            tip: format!(
                "{} Round {}",
                clock(r.duration_ms),
                if won { "won" } else { "over" }
            ),
            pick: None,
        });
    }

    for m in mistakes {
        let mk = Marker {
            at_ms: m.at_ms,
            shape: Shape_::Flag(m.cat),
            weight: 2,
            tip: format!("{} {}", clock(m.at_ms), m.text),
            pick: Some(m.key()),
        };
        match m.cat {
            Cat::Pressure => offense_lane.push(mk),
            Cat::Interrupt | Cat::Trinket => defense_kick_lane.push(mk),
            Cat::Control => cc_lane.push(mk),
            Cat::Survival => hp_end_lane.push(mk),
        }
    }

    [offense_lane, defense_kick_lane, cc_lane, hp_end_lane]
}

fn dr_step_label(step: u8) -> &'static str {
    match step {
        0 => "1/1",
        1 => "1/2",
        _ => "1/4",
    }
}

fn draw_hp_sparkline(
    p: &egui::Painter,
    lane_top: f32,
    lane_bottom: f32,
    left: f32,
    right: f32,
    points: &[(u32, f32)],
    x_of: impl Fn(u32) -> f32,
) {
    let pad_y = 3.0;
    let y_top = lane_top + pad_y;
    let y_bot = (lane_bottom - pad_y).max(y_top + 2.0);
    let y_mid = (y_top + y_bot) * 0.5;
    p.hline(left..=right, y_mid, Stroke::new(0.75, GRID));

    let screen_pts: Vec<Pos2> = points
        .iter()
        .map(|&(at_ms, pct)| {
            let frac = (pct / 100.0).clamp(0.0, 1.0);
            pos2(x_of(at_ms), y_bot - frac * (y_bot - y_top))
        })
        .collect();

    if screen_pts.len() >= 2 {
        p.add(Shape::line(screen_pts, Stroke::new(1.75, WIN)));
    } else if let Some(&pt) = screen_pts.first() {
        p.circle_filled(pt, 2.5, WIN);
    }
}

/// Apply cursor-anchored zoom to `app.timeline_zoom` and `app.timeline_pan_start_ms`.
fn apply_timeline_zoom(
    app: &mut App,
    dur: u32,
    new_zoom: f32,
    anchor_frac: f32,
    pan_start_ms: u32,
    visible_span_ms: u32,
) {
    let clamped = new_zoom.clamp(1.0, 8.0);
    let anchor_frac = anchor_frac.clamp(0.0, 1.0);
    let anchor_ms = pan_start_ms.saturating_add((visible_span_ms as f32 * anchor_frac) as u32);
    let new_span = ((dur as f32) / clamped).round().clamp(1.0, dur as f32) as u32;
    let max_start = dur.saturating_sub(new_span);
    app.timeline_zoom = clamped;
    app.timeline_pan_start_ms = anchor_ms
        .saturating_sub((new_span as f32 * anchor_frac) as u32)
        .min(max_start);
}

/// Compute a collision-safe ruler rect for the live cyan `VID MM:SS` playhead pill
/// so it never overlaps the orange inspection playhead pill (`r_tag`) when both are visible.
fn resolve_video_pill_rect(
    vx: f32,
    vid_size: egui::Vec2,
    ruler_center_y: f32,
    left: f32,
    right_limit: f32,
    inspect_tag: Option<Rect>,
) -> Rect {
    let min_cx = left + vid_size.x * 0.5;
    let max_cx = (right_limit - vid_size.x * 0.5).max(min_cx);
    let ideal_cx = vx.clamp(min_cx, max_cx);
    let ideal = Rect::from_center_size(pos2(ideal_cx, ruler_center_y), vid_size);

    let Some(orange) = inspect_tag else {
        return ideal;
    };
    const GAP: f32 = 4.0;
    if ideal.right() + GAP <= orange.left() || ideal.left() >= orange.right() + GAP {
        return ideal;
    }

    let right_cx = orange.right() + GAP + vid_size.x * 0.5;
    let left_cx = orange.left() - GAP - vid_size.x * 0.5;
    let right_fits = right_cx <= max_cx + 0.5;
    let left_fits = left_cx >= min_cx - 0.5;

    let chosen_cx = if vx >= orange.center().x {
        if right_fits {
            right_cx.min(max_cx)
        } else if left_fits {
            left_cx.max(min_cx)
        } else if (right_limit - orange.right()) >= (orange.left() - left) {
            max_cx
        } else {
            min_cx
        }
    } else if left_fits {
        left_cx.max(min_cx)
    } else if right_fits {
        right_cx.min(max_cx)
    } else if (orange.left() - left) >= (right_limit - orange.right()) {
        min_cx
    } else {
        max_cx
    };
    Rect::from_center_size(pos2(chosen_cx, ruler_center_y), vid_size)
}

#[allow(clippy::too_many_arguments)]
pub fn show(
    app: &mut App,
    ui: &mut Ui,
    r: &Round,
    ri: usize,
    mistakes: &[Mistake],
    engine_mistakes: &[RoundMistake],
    on_key: Option<&str>,
    moment: u32,
    now: f64,
    snapshot: Option<&RoundSnapshot>,
    extra_pins: &[OverlayPin],
) {
    let area = ui.max_rect();
    let p = ui.painter().clone();
    let dur = r.duration_ms.max(1);
    let (mut pan_start_ms, mut pan_end_ms) = app.sync_timeline_pan(&r.id, dur);
    let mut visible_span_ms = pan_end_ms.saturating_sub(pan_start_ms).max(1);
    let moments = timeline_step_moments(r, engine_mistakes, extra_pins);
    let has_chips = !moments.is_empty();
    let live_connected = app
        .replays
        .live_video_state()
        .is_some_and(|live| live.connected);

    // Header row: title + compact inline track legend + quiet `?` tooltip + zoom/expand controls.
    let head_rect = Rect::from_min_size(area.min, vec2(area.width(), HEAD_H));
    let head_y = head_rect.center().y;
    let title = p.text(
        pos2(area.left(), head_y),
        Align2::LEFT_CENTER,
        format!("ROUND {} TIMELINE", ri + 1),
        semi(12.5),
        INK,
    );

    // Right-aligned compact controls (`?`, `-`, zoom readout, `+`, `Expand`/`Collapse`).
    let mut ctrl_right = area.right();
    let btn_h = 20.0;
    let btn_y = head_y - btn_h / 2.0;

    let expand_lbl = if app.timeline_expanded {
        "Collapse"
    } else {
        "Expand"
    };
    let expand_w = 64.0;
    let expand_r = Rect::from_min_size(pos2(ctrl_right - expand_w, btn_y), vec2(expand_w, btn_h));
    ctrl_right = expand_r.left() - 6.0;
    let expand_resp = ui
        .interact(expand_r, ui.scope_id().with("tl_expand"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    p.rect_filled(
        expand_r,
        CornerRadius::same(4),
        if expand_resp.hovered() {
            SURFACE2
        } else {
            WELL
        },
    );
    p.rect_stroke(
        expand_r,
        CornerRadius::same(4),
        Stroke::new(
            1.0,
            if app.timeline_expanded {
                ORANGE
            } else {
                BORDER
            },
        ),
        StrokeKind::Inside,
    );
    p.text(
        expand_r.center(),
        Align2::CENTER_CENTER,
        expand_lbl,
        semi(11.0),
        if app.timeline_expanded {
            ORANGE_HI
        } else {
            INK2
        },
    );
    if expand_resp.clicked() {
        app.timeline_expanded = !app.timeline_expanded;
    }

    // Zoom `+` button
    let zoom_btn_w = 22.0;
    let plus_r = Rect::from_min_size(
        pos2(ctrl_right - zoom_btn_w, btn_y),
        vec2(zoom_btn_w, btn_h),
    );
    ctrl_right = plus_r.left() - 3.0;
    let plus_resp = ui
        .interact(plus_r, ui.scope_id().with("tl_zoom_in"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    p.rect_filled(
        plus_r,
        CornerRadius::same(4),
        if plus_resp.hovered() { SURFACE2 } else { WELL },
    );
    p.rect_stroke(
        plus_r,
        CornerRadius::same(4),
        Stroke::new(1.0, BORDER),
        StrokeKind::Inside,
    );
    p.text(
        plus_r.center(),
        Align2::CENTER_CENTER,
        "+",
        monob(12.0),
        INK,
    );
    if plus_resp.clicked() {
        let next = (app.timeline_zoom * 2.0).clamp(1.0, 8.0);
        apply_timeline_zoom(app, dur, next, 0.5, pan_start_ms, visible_span_ms);
        (pan_start_ms, pan_end_ms) = app.sync_timeline_pan(&r.id, dur);
        visible_span_ms = pan_end_ms.saturating_sub(pan_start_ms).max(1);
    }

    // Zoom level pill (clicking resets to 1x when zoomed)
    let zoom_lbl = if (app.timeline_zoom - app.timeline_zoom.round()).abs() < 0.05 {
        format!("{:.0}x", app.timeline_zoom)
    } else {
        format!("{:.1}x", app.timeline_zoom)
    };
    let zoom_pill_w = 38.0;
    let zoom_pill_r = Rect::from_min_size(
        pos2(ctrl_right - zoom_pill_w, btn_y),
        vec2(zoom_pill_w, btn_h),
    );
    ctrl_right = zoom_pill_r.left() - 3.0;
    let reset_resp = ui
        .interact(
            zoom_pill_r,
            ui.scope_id().with("tl_zoom_reset"),
            Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Click to reset timeline zoom to 1x");
    p.rect_filled(zoom_pill_r, CornerRadius::same(4), WELL);
    p.rect_stroke(
        zoom_pill_r,
        CornerRadius::same(4),
        Stroke::new(
            1.0,
            if app.timeline_zoom > 1.01 {
                ORANGE
            } else {
                BORDER
            },
        ),
        StrokeKind::Inside,
    );
    p.text(
        zoom_pill_r.center(),
        Align2::CENTER_CENTER,
        zoom_lbl,
        mono(11.0),
        if app.timeline_zoom > 1.01 {
            ORANGE_HI
        } else {
            INK2
        },
    );
    if reset_resp.clicked() {
        app.timeline_zoom = 1.0;
        app.timeline_pan_start_ms = 0;
        (pan_start_ms, pan_end_ms) = app.sync_timeline_pan(&r.id, dur);
        visible_span_ms = pan_end_ms.saturating_sub(pan_start_ms).max(1);
    }

    // Zoom `-` button
    let minus_r = Rect::from_min_size(
        pos2(ctrl_right - zoom_btn_w, btn_y),
        vec2(zoom_btn_w, btn_h),
    );
    let minus_resp = ui
        .interact(minus_r, ui.scope_id().with("tl_zoom_out"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    p.rect_filled(
        minus_r,
        CornerRadius::same(4),
        if minus_resp.hovered() { SURFACE2 } else { WELL },
    );
    p.rect_stroke(
        minus_r,
        CornerRadius::same(4),
        Stroke::new(1.0, BORDER),
        StrokeKind::Inside,
    );
    p.text(
        minus_r.center(),
        Align2::CENTER_CENTER,
        "-",
        monob(12.0),
        INK,
    );
    if minus_resp.clicked() {
        let next = (app.timeline_zoom * 0.5).clamp(1.0, 8.0);
        apply_timeline_zoom(app, dur, next, 0.5, pan_start_ms, visible_span_ms);
        (pan_start_ms, pan_end_ms) = app.sync_timeline_pan(&r.id, dur);
        visible_span_ms = pan_end_ms.saturating_sub(pan_start_ms).max(1);
    }

    // Quiet `?` hover tooltip with interaction hints (replaces all-caps header text).
    let help_w = 18.0;
    let help_r = Rect::from_min_size(
        pos2(minus_r.left() - 6.0 - help_w, head_y - help_w / 2.0),
        vec2(help_w, help_w),
    );
    let help_resp = ui
        .interact(help_r, ui.scope_id().with("tl_help_tip"), Sense::hover())
        .on_hover_text(
            "Drag ruler to scrub · Click lanes to jump · Drag lanes to pan when zoomed · Ctrl+Wheel to zoom · [ / ] to step moments",
        );
    p.circle_filled(
        help_r.center(),
        8.5,
        if help_resp.hovered() { SURFACE2 } else { WELL },
    );
    p.circle_stroke(help_r.center(), 8.5, Stroke::new(1.0, BORDER));
    p.text(
        help_r.center(),
        Align2::CENTER_CENTER,
        "?",
        semi(10.5),
        if help_resp.hovered() { INK } else { MUTED },
    );

    // Compact inline track color legend (`Offense`, `Defense/Kick`, `CC/DR`, `Unused`, + `Video` when live).
    let mut legend_x = title.right() + 12.0;
    let legend_limit = help_r.left() - 8.0;
    let mut legend_items: Vec<(&str, Color32)> = vec![
        ("Offense", LOSS),
        ("Defense/Kick", WIN),
        ("CC/DR", CC_OWNER_COLOR),
        ("Unused", GOLD),
    ];
    if live_connected {
        legend_items.push(("Video", INFO));
    }
    for (label, dot_col) in legend_items {
        let g = p.layout_no_wrap(label.into(), body(10.5), INK2);
        let item_w = 6.0 + 4.0 + g.size().x;
        if legend_x + item_w > legend_limit {
            break;
        }
        p.circle_filled(pos2(legend_x + 3.0, head_y), 3.0, dot_col);
        p.galley(pos2(legend_x + 10.0, head_y - g.size().y * 0.5), g, INK2);
        legend_x += item_w + 10.0;
    }

    let well_bottom = if has_chips {
        (area.bottom() - CHIP_ROW_H - CHIP_ROW_GAP).max(area.top() + HEAD_H + RULER_H + 64.0)
    } else {
        area.bottom()
    };
    let well = Rect::from_min_max(
        pos2(area.left(), area.top() + HEAD_H),
        pos2(area.right(), well_bottom),
    );
    p.rect_filled(well, 6.0, WELL);
    p.rect_stroke(well, 6.0, Stroke::new(1.0, BORDER), StrokeKind::Inside);

    let label_w = if well.width() < 640.0 { 132.0 } else { LABEL_W };
    let (left, right) = (well.left() + label_w, well.right() - 16.0);
    let track_w = (right - left).max(1.0);
    let line_y = well.top() + RULER_H;

    // Ctrl+Wheel zoom via `input.zoom_delta()` anchored to cursor x (MT-N9).
    let pointer_pos = ui.input(|i| i.pointer.hover_pos());
    if let Some(pos) = pointer_pos
        && well.contains(pos)
    {
        let z_delta = ui.input(|i| i.zoom_delta());
        if (z_delta - 1.0).abs() > 0.001 {
            let anchor_frac = ((pos.x - left) / track_w).clamp(0.0, 1.0);
            apply_timeline_zoom(
                app,
                dur,
                app.timeline_zoom * z_delta,
                anchor_frac,
                pan_start_ms,
                visible_span_ms,
            );
            (pan_start_ms, pan_end_ms) = app.sync_timeline_pan(&r.id, dur);
            visible_span_ms = pan_end_ms.saturating_sub(pan_start_ms).max(1);
        }
    }

    let x_to_ms = |px: f32| -> u32 {
        let frac = ((px - left) / track_w).clamp(0.0, 1.0);
        pan_start_ms
            .saturating_add((visible_span_ms as f32 * frac).round() as u32)
            .min(dur)
    };

    // Disambiguated interactions (MT-F9):
    // 1. Drag OR click on ruler (`RULER_H`) scrubs playhead.
    let ruler_rect = Rect::from_min_max(pos2(left - 6.0, well.top()), pos2(right + 6.0, line_y));
    let ruler_resp = ui
        .interact(
            ruler_rect,
            ui.scope_id().with("tl_ruler"),
            Sense::click_and_drag(),
        )
        .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
    let mut picked: Option<(u32, Option<String>)> = None;
    let mut picked_from_ruler_drag = false;
    let mut picked_apply_lead_in = false;
    if ruler_resp.dragged()
        && let Some(pos) = ruler_resp.interact_pointer_pos()
    {
        picked = Some((x_to_ms(pos.x), None));
        picked_from_ruler_drag = true;
    } else if ruler_resp.clicked()
        && let Some(pos) = ruler_resp.interact_pointer_pos()
    {
        picked = Some((x_to_ms(pos.x), None));
    }
    let ruler_drag_stopped = ruler_resp.drag_stopped();

    // 2. Drag on track lanes pans when zoomed; click jumps playhead.
    let lanes_rect = Rect::from_min_max(pos2(left - 6.0, line_y), pos2(right + 6.0, well.bottom()));
    let lanes_resp = ui
        .interact(
            lanes_rect,
            ui.scope_id().with("tl_lanes"),
            Sense::click_and_drag(),
        )
        .on_hover_cursor(if app.timeline_zoom > 1.01 {
            egui::CursorIcon::Grab
        } else {
            egui::CursorIcon::Crosshair
        });
    if lanes_resp.dragged() && app.timeline_zoom > 1.01 {
        let dx = lanes_resp.drag_delta().x;
        if dx.abs() > 0.1 {
            let delta_ms =
                (-(dx as f64) / (track_w as f64) * (visible_span_ms as f64)).round() as i64;
            let max_start = dur.saturating_sub(visible_span_ms) as i64;
            let next_start = (pan_start_ms as i64 + delta_ms).clamp(0, max_start) as u32;
            app.timeline_pan_start_ms = next_start;
            (pan_start_ms, pan_end_ms) = app.sync_timeline_pan(&r.id, dur);
            visible_span_ms = pan_end_ms.saturating_sub(pan_start_ms).max(1);
        }
    } else if lanes_resp.clicked()
        && let Some(pos) = lanes_resp.interact_pointer_pos()
    {
        picked = Some((x_to_ms(pos.x), None));
    }

    // Rebind coordinate mapper after any pan update this frame.
    let x = |ms: u32| -> f32 {
        let rel = (ms as f64 - pan_start_ms as f64) / (visible_span_ms as f64);
        left + (track_w as f64 * rel) as f32
    };

    // Ruler ticks (adaptive 5s..300s over visible span).
    let step_s = [5u32, 10, 15, 30, 60, 120, 300]
        .into_iter()
        .find(|s| track_w * (*s as f32 * 1000.0) / visible_span_ms as f32 >= 58.0)
        .unwrap_or(600);
    let step_ms = step_s * 1000;

    // Playhead tag bounds + live video pill bounds so overlapping ruler ticks hide cleanly
    // and `VID MM:SS` never overlaps the orange inspection pill.
    let head_visible = moment >= pan_start_ms && moment <= pan_end_ms;
    let head = x(moment);
    let tag = mistakes
        .iter()
        .find(|m| on_key == Some(m.key().as_str()) && m.at_ms == moment && !m.tag.is_empty());
    let tag_text = match tag {
        Some(m) => format!("{} {}", clock(moment), m.tag),
        None => clock(moment),
    };
    let tag_g = p.layout_no_wrap(tag_text, monob(11.0), INK);
    let tag_size = tag_g.size() + vec2(12.0, 5.0);
    let tag_cx = head.clamp(left + tag_size.x / 2.0, right + 8.0 - tag_size.x / 2.0);
    let r_tag = Rect::from_center_size(pos2(tag_cx, well.top() + RULER_H / 2.0), tag_size);
    let tag_guard = r_tag.expand2(vec2(8.0, 2.0));

    let live_video_info = app.replays.live_video_state().and_then(|live| {
        if !live.connected {
            return None;
        }
        let (mapped_ri, mapped_at_ms) = live.mapped_round?;
        Some((
            live.video_path.clone(),
            mapped_ri,
            mapped_at_ms,
            live.pos_ms,
            live.paused,
        ))
    });
    let vid_pill: Option<(f32, Rect, std::sync::Arc<egui::Galley>, u64)> = live_video_info
        .as_ref()
        .and_then(|(_, mapped_ri, mapped_at_ms, video_pos_ms, _)| {
            if *mapped_ri != ri || *mapped_at_ms < pan_start_ms || *mapped_at_ms > pan_end_ms {
                return None;
            }
            let vx = x(*mapped_at_ms);
            let vid_text = format!("VID {}", crate::replay_bridge::format_mm_ss(*video_pos_ms));
            let vid_g = p.layout_no_wrap(vid_text, monob(10.5), INFO);
            let vid_size = vid_g.size() + vec2(10.0, 4.0);
            let vid_r = resolve_video_pill_rect(
                vx,
                vid_size,
                well.top() + RULER_H / 2.0,
                left,
                right + 8.0,
                head_visible.then_some(r_tag),
            );
            Some((vx, vid_r, vid_g, *video_pos_ms))
        });
    let vid_guard = vid_pill
        .as_ref()
        .map(|(_, r, _, _)| r.expand2(vec2(6.0, 2.0)));

    let first_tick_ms = if pan_start_ms == 0 {
        0
    } else {
        pan_start_ms.div_ceil(step_ms).saturating_mul(step_ms)
    };
    let mut tick_ms = first_tick_ms;
    while tick_ms <= pan_end_ms {
        let px = x(tick_ms);
        if right - px > 40.0 {
            let lbl = clock(tick_ms);
            let tick_w = p.layout_no_wrap(lbl.clone(), mono(11.0), MUTED).size().x;
            let tick_r =
                Rect::from_center_size(pos2(px, well.top() + RULER_H / 2.0), vec2(tick_w, RULER_H));
            let blocked_by_head = head_visible && tick_r.intersects(tag_guard);
            let blocked_by_vid = vid_guard.is_some_and(|vg| tick_r.intersects(vg));
            if !blocked_by_head && !blocked_by_vid {
                p.text(
                    pos2(px, well.top() + RULER_H / 2.0),
                    Align2::CENTER_CENTER,
                    lbl,
                    mono(11.0),
                    MUTED,
                );
            }
        }
        tick_ms = tick_ms.saturating_add(step_ms);
    }
    let end_lbl = clock(pan_end_ms);
    let end_w = p.layout_no_wrap(end_lbl.clone(), mono(11.0), INK2).size().x;
    let end_r = Rect::from_min_size(pos2(right + 8.0 - end_w, well.top()), vec2(end_w, RULER_H));
    let end_blocked = (head_visible && end_r.intersects(tag_guard))
        || vid_guard.is_some_and(|vg| end_r.intersects(vg));
    if !end_blocked {
        p.text(
            pos2(right + 8.0, well.top() + RULER_H / 2.0),
            Align2::RIGHT_CENTER,
            end_lbl,
            mono(11.0),
            INK2,
        );
    }

    // OverlayPin gold markers on the ruler (MT-F11).
    for (pi, pin) in extra_pins.iter().enumerate() {
        if pin.at_ms < pan_start_ms || pin.at_ms > pan_end_ms {
            continue;
        }
        let c = pos2(x(pin.at_ms), well.top() + RULER_H - 6.0);
        diamond(&p, c, 5.5, GOLD, Stroke::new(1.2, INK));
        let tip = if pin.text.is_empty() {
            format!("{} {}", clock(pin.at_ms), pin.label)
        } else {
            format!("{} {}: {}", clock(pin.at_ms), pin.label, pin.text)
        };
        let resp = ui
            .interact(
                Rect::from_center_size(c, vec2(14.0, 14.0)),
                ui.scope_id().with(("overlay_pin", pi)),
                Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if resp.on_hover_text(tip).clicked() {
            picked = Some((pin.at_ms, None));
        }
    }

    // 4-track layout geometry.
    let track_h = ((well.bottom() - line_y - 4.0) / 4.0).max(16.0);
    let lane_top = |i: usize| line_y + track_h * i as f32;
    let lane_bot = |i: usize| line_y + track_h * (i + 1) as f32;
    let mid = |i: usize| line_y + track_h * (i as f32 + 0.5);

    for (i, name) in TRACK_LABELS.into_iter().enumerate() {
        p.hline(
            left - 6.0..=right + 6.0,
            lane_top(i),
            Stroke::new(1.0, GRID),
        );
        p.text(
            pos2(well.left() + 10.0, mid(i)),
            Align2::LEFT_CENTER,
            name,
            semi(11.0),
            INK2,
        );
    }

    let track_clip = Rect::from_min_max(pos2(left, line_y), pos2(right, well.bottom() - 2.0));
    let cp = p.with_clip_rect(track_clip);
    let band_half = (track_h * 0.28).clamp(4.0, 8.0);

    // Track 1: Enemy Offensives (or legacy "Not recorded").
    if let Some(ts) = &r.timeline {
        for (i, b) in ts.enemy_offensives.iter().enumerate() {
            if b.end_ms < pan_start_ms || b.start_ms > pan_end_ms {
                continue;
            }
            let x0 = x(b.start_ms).max(left);
            let x1 = x(b.end_ms).max(x(b.start_ms) + 4.0).min(right);
            if x1 <= x0 {
                continue;
            }
            let bar =
                Rect::from_min_max(pos2(x0, mid(0) - band_half), pos2(x1, mid(0) + band_half));
            cp.rect_filled(bar, 2.0, LOSS.gamma_multiply(0.35));
            cp.rect_stroke(bar, 2.0, Stroke::new(1.0, LOSS), StrokeKind::Inside);
            let resp = ui.interact(bar, ui.scope_id().with(("offense", i)), Sense::click());
            if resp
                .on_hover_text(format!(
                    "{}–{} {} ({})",
                    clock(b.start_ms),
                    clock(b.end_ms),
                    b.spell_name,
                    b.caster_class
                ))
                .clicked()
            {
                picked = Some((b.start_ms, None));
            }
        }
    } else {
        cp.text(
            pos2(left + 8.0, mid(0)),
            Align2::LEFT_CENTER,
            "Not recorded",
            body(11.0),
            MUTED,
        );
    }

    // Track 2: View-time unused_warnings (amber) + player defensives (cyan) or legacy fallback.
    let unused_spans = unused_warning_spans(r, mistakes);
    for (i, (s_ms, e_ms, label)) in unused_spans.iter().enumerate() {
        if *e_ms < pan_start_ms || *s_ms > pan_end_ms {
            continue;
        }
        let x0 = x(*s_ms).max(left);
        let x1 = x(*e_ms).max(x(*s_ms) + 5.0).min(right);
        if x1 <= x0 {
            continue;
        }
        let bar = Rect::from_min_max(pos2(x0, mid(1) - band_half), pos2(x1, mid(1) + band_half));
        cp.rect_filled(bar, 2.0, GOLD.gamma_multiply(0.24));
        cp.rect_stroke(bar, 2.0, Stroke::new(1.0, GOLD), StrokeKind::Inside);
        let resp = ui.interact(bar, ui.scope_id().with(("unused_warn", i)), Sense::click());
        if resp
            .on_hover_text(format!("{} {label}", clock(*e_ms)))
            .clicked()
        {
            picked = Some((*e_ms, None));
        }
    }

    if let Some(ts) = &r.timeline {
        for (i, d) in ts.player_defensives.iter().enumerate() {
            if d.kind != TimelineDefensiveKind::Defense {
                continue;
            }
            let d_end = d.end_ms.unwrap_or(d.at_ms);
            if d_end < pan_start_ms || d.at_ms > pan_end_ms {
                continue;
            }
            let x0 = x(d.at_ms).max(left);
            let x1 = match d.end_ms {
                Some(end) => x(end).max(x(d.at_ms) + 4.0).min(right),
                None => (x0 + 4.0).min(right),
            };
            if x1 <= x0 {
                continue;
            }
            let bar =
                Rect::from_min_max(pos2(x0, mid(1) - band_half), pos2(x1, mid(1) + band_half));
            cp.rect_filled(bar, 2.0, INFO.gamma_multiply(0.35));
            cp.rect_stroke(bar, 2.0, Stroke::new(1.0, INFO), StrokeKind::Inside);
            let tip = match d.end_ms {
                Some(end) => format!(
                    "{}–{} {} ({})",
                    clock(d.at_ms),
                    clock(end),
                    d.spell_name,
                    secs1(end.saturating_sub(d.at_ms))
                ),
                None => format!("{} {} cast", clock(d.at_ms), d.spell_name),
            };
            let resp = ui.interact(bar, ui.scope_id().with(("pdef", i)), Sense::click());
            if resp.on_hover_text(tip).clicked() {
                picked = Some((d.at_ms, None));
            }
        }
    } else {
        // Legacy fallback: defensive cooldown cast pulses from `Round.cooldowns`.
        let mut pulse_idx = 0usize;
        for c in &r.cooldowns {
            if c.category != "defense" {
                continue;
            }
            let times: Vec<u32> = if !c.cast_times.is_empty() {
                c.cast_times.clone()
            } else {
                c.first_ms.into_iter().collect()
            };
            for at in times {
                if at < pan_start_ms || at > pan_end_ms {
                    continue;
                }
                let x0 = x(at).max(left);
                let bar = Rect::from_min_max(
                    pos2(x0, mid(1) - band_half),
                    pos2((x0 + 4.0).min(right), mid(1) + band_half),
                );
                cp.rect_filled(bar, 2.0, INFO.gamma_multiply(0.45));
                let resp = ui.interact(
                    bar,
                    ui.scope_id().with(("legacy_def", pulse_idx)),
                    Sense::click(),
                );
                if resp
                    .on_hover_text(format!("{} {} cast", clock(at), c.spell))
                    .clicked()
                {
                    picked = Some((at, None));
                }
                pulse_idx += 1;
            }
        }
    }

    // Track 3: CC / DR Windows (or legacy `Round.control`).
    if let Some(ts) = &r.timeline {
        for (i, c) in ts.cc_windows.iter().enumerate() {
            if c.end_ms < pan_start_ms || c.start_ms > pan_end_ms {
                continue;
            }
            let x0 = x(c.start_ms).max(left);
            let x1 = x(c.end_ms).max(x(c.start_ms) + 4.0).min(right);
            if x1 <= x0 {
                continue;
            }
            let bar =
                Rect::from_min_max(pos2(x0, mid(2) - band_half), pos2(x1, mid(2) + band_half));
            let fill = if c.on_healer {
                CC_HEALER_COLOR
            } else {
                CC_OWNER_COLOR
            };
            cp.rect_filled(
                bar,
                2.0,
                fill.gamma_multiply(if c.broken { 0.45 } else { 0.78 }),
            );
            if c.on_healer {
                cp.rect_stroke(bar, 2.0, Stroke::new(1.0, INK), StrokeKind::Inside);
            }
            let dur_ms = c.end_ms.saturating_sub(c.start_ms);
            let prefix = if c.on_healer { "[Healer] " } else { "" };
            let broken_note = if c.broken { " · broken" } else { "" };
            let tip = format!(
                "{} {}{} ({}, DR {}) · {}{}",
                clock(c.start_ms),
                prefix,
                c.spell_name,
                c.category,
                dr_step_label(c.dr_step),
                secs1(dur_ms),
                broken_note
            );
            let resp = ui.interact(bar, ui.scope_id().with(("cc_win", i)), Sense::click());
            if resp.on_hover_text(tip).clicked() {
                picked = Some((c.start_ms, None));
            }
        }
    } else {
        for (i, c) in r.control.iter().enumerate() {
            let c_end = c.at_ms.saturating_add(c.duration_ms);
            if c_end < pan_start_ms || c.at_ms > pan_end_ms {
                continue;
            }
            let x0 = x(c.at_ms).max(left);
            let x1 = x(c_end).max(x(c.at_ms) + 4.0).min(right);
            if x1 <= x0 {
                continue;
            }
            let bar =
                Rect::from_min_max(pos2(x0, mid(2) - band_half), pos2(x1, mid(2) + band_half));
            cp.rect_filled(bar, 2.0, class_color(&c.caster_class));
            let resp = ui.interact(bar, ui.scope_id().with(("cc", i)), Sense::click());
            if resp
                .on_hover_text(format!(
                    "{} {} from {} · {}",
                    clock(c.at_ms),
                    c.spell,
                    c.caster_class,
                    secs1(c.duration_ms)
                ))
                .clicked()
            {
                picked = Some((c.at_ms, None));
            }
        }
    }

    // Track 4: Your HP % sparkline (persisted `owner_hp_curve`, else `RoundSnapshot::owner_hp_curve`,
    // else muted "HP curve unavailable").
    let persisted_hp: Option<Vec<(u32, f32)>> = r
        .timeline
        .as_ref()
        .filter(|ts| !ts.owner_hp_curve.is_empty())
        .map(|ts| {
            ts.owner_hp_curve
                .iter()
                .map(|&(t, pct)| (t, f32::from(pct)))
                .collect()
        });
    let fallback_hp: Option<Vec<(u32, f32)>> = if persisted_hp.is_none() {
        snapshot.and_then(|s| s.owner_hp_curve()).map(|pts| {
            pts.iter()
                .map(|&(t, ratio)| (t, (ratio * 100.0).clamp(0.0, 100.0)))
                .collect()
        })
    } else {
        None
    };

    if let Some(points) = persisted_hp.as_deref().or(fallback_hp.as_deref()) {
        draw_hp_sparkline(&cp, lane_top(3), lane_bot(3), left, right, points, x);
    } else {
        cp.text(
            pos2(left + 8.0, mid(3)),
            Align2::LEFT_CENTER,
            "HP curve unavailable",
            body(11.0),
            MUTED,
        );
    }

    // Playhead vertical line across all four tracks (when within zoomed viewport).
    if head_visible {
        let pulse = app
            .focus
            .as_ref()
            .filter(|f| now - f.since < 1.5)
            .map_or(0.0, |f| (1.0 - (now - f.since) / 1.5) as f32);
        cp.vline(
            head,
            line_y..=well.bottom() - 4.0,
            Stroke::new(8.0 + 6.0 * pulse, ORANGE.gamma_multiply(0.22)),
        );
        cp.vline(head, line_y..=well.bottom() - 4.0, Stroke::new(2.0, ORANGE));
    }

    // Clustered discrete markers across all 4 lanes.
    // Widen horizontal marker clip by 8 px (`F6`) so edge markers at t = 0 or t = duration_ms
    // (such as round-end bars and boundary flags) are never clipped at lane borders.
    let marker_clip = Rect::from_min_max(
        pos2(left - 8.0, line_y),
        pos2(right + 8.0, well.bottom() - 2.0),
    );
    let cp_markers = p.with_clip_rect(marker_clip);
    let min_gap = (13.0 / track_w * visible_span_ms as f32) as u32;
    for (row, markers) in rows(r, mistakes).into_iter().enumerate() {
        let visible_markers: Vec<Marker> = markers
            .into_iter()
            .filter(|m| m.at_ms >= pan_start_ms && m.at_ms <= pan_end_ms)
            .collect();
        for (i, group) in cluster(visible_markers, min_gap).into_iter().enumerate() {
            let m = lead(&group);
            let c = pos2(x(m.at_ms), mid(row));
            let on = group.iter().any(|g| g.at_ms == moment);
            draw(&cp_markers, c, m.shape, on);
            if group.len() > 1 {
                let badge = c + vec2(8.0, -8.0);
                cp_markers.circle(badge, 6.5, SURFACE2, Stroke::new(1.0, BORDER_HI));
                cp_markers.text(
                    badge,
                    Align2::CENTER_CENTER,
                    group.len().to_string(),
                    monob(9.5),
                    INK,
                );
            }
            let tip = group
                .iter()
                .map(|g| g.tip.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            let resp = ui
                .interact(
                    Rect::from_center_size(c, vec2(16.0, 18.0)),
                    ui.scope_id().with(("marker", row, i)),
                    Sense::click(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if resp.on_hover_text(tip).clicked() {
                picked = Some((m.at_ms, m.pick.clone()));
                picked_apply_lead_in = m.pick.is_some();
            }
        }
    }

    // Secondary live video playhead indicator (cyan/teal, distinct from orange inspection head)
    // plus optional round auto-follow strictly on observed covered-round transitions (F5, R3).
    if !live_connected {
        app.last_observed_video_round = None;
    }
    if let Some((ref video_path, mapped_ri, mapped_at_ms, video_pos_ms, paused)) = live_video_info {
        let prev_observed = app.last_observed_video_round.clone();
        // F5: Always record the observed covered (video, round) on every live update.
        app.last_observed_video_round = Some((video_path.clone(), mapped_ri));
        let transitioned_round = prev_observed
            .as_ref()
            .is_some_and(|(prev_path, prev_ri)| prev_path == video_path && *prev_ri != mapped_ri);

        if mapped_ri == ri && mapped_at_ms >= pan_start_ms && mapped_at_ms <= pan_end_ms {
            let vx = x(mapped_at_ms);
            cp.vline(vx, line_y..=well.bottom() - 4.0, Stroke::new(1.75, INFO));
            let cap = pos2(vx, line_y + 4.0);
            diamond(&p, cap, 4.5, INFO, Stroke::new(1.0, WELL));
            let v_rect =
                Rect::from_min_max(pos2(vx - 5.0, line_y), pos2(vx + 5.0, well.bottom() - 4.0));
            ui.interact(v_rect, ui.scope_id().with("tl_video_head"), Sense::hover())
                .on_hover_text(format!(
                    "Video {}",
                    crate::replay_bridge::format_mm_ss(video_pos_ms)
                ));
        } else if app.replay_follow_video
            && !paused
            && !ruler_resp.dragged()
            && !lanes_resp.dragged()
            && picked.is_none()
            && transitioned_round
            && app.current().is_some_and(|m| mapped_ri < m.rounds.len())
        {
            app.set_round(mapped_ri);
        }
    }

    // Playhead callout pills inside ruler band: orange inspection pill + collision-safe cyan `VID MM:SS`.
    if let Some((vx, vid_r, vid_g, vid_pos_ms)) = vid_pill {
        // Subtle connector if collision avoidance shifted `VID MM:SS` off the vertical playhead line.
        if (vid_r.center().x - vx).abs() > 3.0 {
            p.line_segment(
                [pos2(vx, line_y), pos2(vid_r.center().x, vid_r.bottom())],
                Stroke::new(1.0, INFO.gamma_multiply(0.65)),
            );
        }
        p.rect_filled(vid_r, 3.0, WELL);
        p.rect_filled(vid_r, 3.0, INFO.gamma_multiply(0.16));
        p.rect_stroke(vid_r, 3.0, Stroke::new(1.0, INFO), StrokeKind::Inside);
        p.galley(vid_r.center() - vid_g.size() / 2.0, vid_g, INFO);
        ui.interact(vid_r, ui.scope_id().with("tl_vid_pill"), Sense::hover())
            .on_hover_text(format!(
                "Live video playback at {}",
                crate::replay_bridge::format_mm_ss(vid_pos_ms)
            ));
    }
    if head_visible {
        p.rect_filled(r_tag, 3.0, ORANGE_BG);
        p.rect_stroke(r_tag, 3.0, Stroke::new(1.0, ORANGE), StrokeKind::Inside);
        p.galley(r_tag.center() - tag_g.size() / 2.0, tag_g, INK);
    }
    p.add(Shape::Noop);

    if let Some((at, pick)) = picked {
        let mut time_kind = engine::local_replays::MistakeTimeKind::PointInTime;
        let mut loop_eligible = false;
        if let Some(ref pick_key) = pick
            && let Some(m) = mistakes.iter().find(|m| m.key() == *pick_key)
        {
            time_kind = m.time_kind();
            loop_eligible = true;
            app.pick_finding(ri, m, now);
        } else {
            if picked_apply_lead_in {
                loop_eligible = true;
            }
            app.set_focus(ri, at, now);
            if let Some(f) = &mut app.focus {
                f.pick = pick;
            }
        }
        app.inspect_replay_at(
            at,
            time_kind,
            picked_apply_lead_in,
            loop_eligible,
            picked_from_ruler_drag,
            now,
        );
    } else if ruler_drag_stopped && app.replays.is_mpv_connected() {
        let flush_at = app
            .focus
            .as_ref()
            .filter(|f| f.round == ri)
            .map(|f| f.at_ms)
            .unwrap_or(moment);
        app.inspect_replay_at(
            flush_at,
            engine::local_replays::MistakeTimeKind::PointInTime,
            false,
            false,
            false,
            now,
        );
    }

    // Clickable Key Moment chip strip beneath the 4-track well (MT-N4, MT-N5, MT-F11, Ticket 05).
    if has_chips {
        let chip_rect =
            Rect::from_min_max(pos2(area.left(), well.bottom() + CHIP_ROW_GAP), area.max);
        let identities = moment_identities(&moments);
        let focus_for_round = app.focus.as_ref().filter(|f| f.round == ri);
        let cur_moment_id = focus_for_round.and_then(|f| f.moment_identity.clone());
        let cur_identity = focus_for_round.and_then(|f| f.pick_identity.clone());
        let mut clicked_moment: Option<(KeyMoment, MomentIdentity)> = None;

        // Precompute active chip index so selection changes auto-scroll the active chip into view.
        let active_idx: Option<usize> =
            moments
                .iter()
                .zip(identities.iter())
                .position(|(km, km_id)| {
                    if let Some(ref active_mid) = cur_moment_id {
                        active_mid == km_id
                    } else {
                        match (&km.kind, cur_identity.as_ref()) {
                            (
                                KeyMomentKind::Mistake { rule, text, .. },
                                Some((id_at, id_rule, id_text)),
                            ) => km.at_ms == *id_at && rule == id_rule && text == id_text,
                            (KeyMomentKind::Mistake { .. }, None) => km.at_ms == moment,
                            (_, None) => km.at_ms == moment,
                            _ => false,
                        }
                    }
                });

        let active_mem_id = ui.make_persistent_id(("tl_moment_last_active", &r.id));
        let prev_active: Option<usize> = ui.data(|d| d.get_temp::<usize>(active_mem_id));
        let should_scroll_active = active_idx.is_some() && active_idx != prev_active;
        if let Some(a) = active_idx {
            ui.data_mut(|d| d.insert_temp(active_mem_id, a));
        }

        let lbl_g = p.layout_no_wrap("MOMENTS [ / ]".into(), semi(10.5), MUTED);
        let lbl_w = lbl_g.size().x;
        let lbl_y = chip_rect.center().y - lbl_g.size().y * 0.5;
        p.galley(pos2(chip_rect.left(), lbl_y), lbl_g, MUTED);
        let strip_left = chip_rect.left() + lbl_w + 8.0;

        // Compute per-chip layout widths once so overflow detection and active-chip auto-scroll
        // are exact on frame 1 (zero animation lag on `[` / `]` or card selection).
        let scroll_mem_id = ui.make_persistent_id(("tl_moment_scroll_metrics", &r.id));
        let (prev_content_w, prev_viewport_w, prev_offset_x): (f32, f32, f32) = ui
            .data(|d| d.get_temp(scroll_mem_id))
            .unwrap_or((0.0, 0.0, 0.0));
        let chip_pad_x = ui.spacing().button_padding.x * 2.0 + 4.0;
        let chip_widths: Vec<f32> = moments
            .iter()
            .map(|km| {
                let txt = format!("{} · {}", clock(km.at_ms), km.label);
                p.layout_no_wrap(txt, semi(11.0), INK).size().x + chip_pad_x
            })
            .collect();
        let est_chips_w: f32 =
            chip_widths.iter().sum::<f32>() + (moments.len().saturating_sub(1) as f32) * 6.0;
        let raw_avail_w = (chip_rect.right() - strip_left).max(1.0);
        let overflows = prev_content_w > prev_viewport_w + 2.0 || est_chips_w > raw_avail_w + 2.0;

        let mut explicit_scroll_offset: Option<f32> = None;
        let scroll_rect = if overflows && raw_avail_w >= 80.0 {
            let arrow_w = 18.0;
            let arrow_h = 20.0;
            let ay = chip_rect.center().y - arrow_h * 0.5;
            let left_r = Rect::from_min_size(pos2(strip_left, ay), vec2(arrow_w, arrow_h));
            let right_r = Rect::from_min_size(
                pos2(chip_rect.right() - arrow_w, ay),
                vec2(arrow_w, arrow_h),
            );
            let vp_w = (right_r.left() - left_r.right() - 8.0).max(1.0);
            let max_off = (prev_content_w.max(est_chips_w) - prev_viewport_w.max(vp_w)).max(0.0);
            let can_left = prev_offset_x > 1.0;
            let can_right = prev_offset_x + 1.0 < max_off;

            let left_resp = ui
                .interact(
                    left_r,
                    ui.scope_id().with("tl_moments_prev"),
                    if can_left {
                        Sense::click()
                    } else {
                        Sense::hover()
                    },
                )
                .on_hover_text("Scroll moments left");
            p.rect_filled(
                left_r,
                4.0,
                if can_left && left_resp.hovered() {
                    SURFACE2
                } else {
                    WELL
                },
            );
            p.rect_stroke(left_r, 4.0, Stroke::new(1.0, BORDER), StrokeKind::Inside);
            p.text(
                left_r.center(),
                Align2::CENTER_CENTER,
                "‹",
                semi(13.0),
                if can_left { INK } else { MUTED },
            );
            if can_left && left_resp.clicked() {
                explicit_scroll_offset = Some((prev_offset_x - 160.0).max(0.0));
            }

            let right_resp = ui
                .interact(
                    right_r,
                    ui.scope_id().with("tl_moments_next"),
                    if can_right {
                        Sense::click()
                    } else {
                        Sense::hover()
                    },
                )
                .on_hover_text("Scroll moments right");
            p.rect_filled(
                right_r,
                4.0,
                if can_right && right_resp.hovered() {
                    SURFACE2
                } else {
                    WELL
                },
            );
            p.rect_stroke(right_r, 4.0, Stroke::new(1.0, BORDER), StrokeKind::Inside);
            p.text(
                right_r.center(),
                Align2::CENTER_CENTER,
                "›",
                semi(13.0),
                if can_right { INK } else { MUTED },
            );
            if can_right && right_resp.clicked() {
                explicit_scroll_offset = Some((prev_offset_x + 160.0).min(max_off));
            }

            Rect::from_min_max(
                pos2(left_r.right() + 4.0, chip_rect.top()),
                pos2(right_r.left() - 4.0, chip_rect.bottom()),
            )
        } else {
            Rect::from_min_max(pos2(strip_left, chip_rect.top()), chip_rect.max)
        };

        if explicit_scroll_offset.is_none()
            && should_scroll_active
            && overflows
            && let Some(a) = active_idx
            && a < chip_widths.len()
        {
            let start_x: f32 = chip_widths[..a].iter().sum::<f32>() + (a as f32) * 6.0;
            let center_x = start_x + chip_widths[a] * 0.5;
            let vp_w = scroll_rect.width().max(1.0);
            let max_off = (prev_content_w.max(est_chips_w) - vp_w).max(0.0);
            explicit_scroll_offset = Some((center_x - vp_w * 0.5).clamp(0.0, max_off));
        }

        let mut next_metrics = (prev_content_w, prev_viewport_w, prev_offset_x);
        ui.scope_builder(egui::UiBuilder::new().max_rect(scroll_rect), |ui| {
            let mut sa = egui::ScrollArea::horizontal()
                .id_salt(("tl_moment_chips", &r.id))
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden);
            if let Some(off) = explicit_scroll_offset {
                sa = sa.horizontal_scroll_offset(off);
            }
            let out = sa.show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for (idx, (km, km_id)) in moments.iter().zip(identities.iter()).enumerate() {
                        let accent = match &km.kind {
                            KeyMomentKind::GoodTrade => WIN,
                            KeyMomentKind::Mistake { cat, .. } => cat.color(),
                            KeyMomentKind::HealerCc => CC_HEALER_COLOR,
                            KeyMomentKind::Death => LOSS,
                            KeyMomentKind::OverlayPin => GOLD,
                        };
                        let is_active = active_idx == Some(idx);
                        let chip_text = format!("{} · {}", clock(km.at_ms), km.label);
                        let fill = if is_active {
                            accent.gamma_multiply(0.24)
                        } else {
                            SURFACE2
                        };
                        let stroke_col = if is_active { accent } else { BORDER };
                        let btn = egui::Button::new(
                            egui::RichText::new(chip_text)
                                .font(semi(11.0))
                                .color(if is_active { INK } else { accent }),
                        )
                        .fill(fill)
                        .stroke(Stroke::new(1.0, stroke_col))
                        .corner_radius(CornerRadius::same(10));
                        let resp = ui
                            .add_sized(vec2(0.0, 20.0), btn)
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text(&km.tooltip);
                        if is_active && should_scroll_active {
                            ui.scroll_to_rect_animation(
                                resp.rect,
                                Some(egui::Align::Center),
                                egui::style::ScrollAnimation::none(),
                            );
                        }
                        if resp.clicked() {
                            clicked_moment = Some((km.clone(), km_id.clone()));
                        }
                    }
                });
            });
            next_metrics = (
                out.content_size.x,
                out.inner_rect.width(),
                out.state.clamped_offset().x,
            );
        });
        ui.data_mut(|d| d.insert_temp(scroll_mem_id, next_metrics));

        if let Some((km, km_id)) = clicked_moment {
            activate_key_moment_with_identity(app, r, ri, &km, km_id, mistakes, now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::{
        Bracket, GoodTrade, MistakeCategory, MistakeImpact, TimelineBand, TimelineCc,
        TimelineDefensive, TimelineSummary,
    };

    #[test]
    fn close_markers_share_one_and_the_mistake_leads() {
        let at = |at_ms, weight| Marker {
            at_ms,
            shape: Shape_::Landed,
            weight,
            tip: String::new(),
            pick: None,
        };
        let groups = cluster(
            vec![at(20_000, 0), at(1000, 0), at(4000, 2), at(5400, 0)],
            0,
        );
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].len(), 3);
        assert_eq!(lead(&groups[0]).at_ms, 4000);
        // A long round on a narrow track groups by pixels instead.
        assert_eq!(cluster(vec![at(0, 0), at(9000, 0)], 10_000).len(), 1);
    }

    #[test]
    fn a_kick_total_adds_no_marker_and_each_mistake_marker_keeps_its_finding() {
        let kick = |at_ms, landed| engine::Kick {
            at_ms,
            spell: "Counter Shot".into(),
            target: Default::default(),
            target_participant: None,
            landed,
            reason: "Interrupted Fear.".into(),
            precognition: false,
            outcome: if landed {
                Some(engine::KickOutcome::Interrupted {
                    spell: "Fear".into(),
                })
            } else {
                Some(engine::KickOutcome::StoppedCast {
                    spell: "Fear".into(),
                    after_ms: Some(300),
                })
            },
        };
        let r = Round {
            duration_ms: 90_000,
            kicks: vec![kick(35_000, true), kick(80_000, false)],
            findings: vec![engine::Finding {
                round: 1,
                at_ms: 35_000,
                fact: "1 of 2 kicks interrupted a cast.".into(),
                confidence: "High".into(),
                tip: String::new(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let list = crate::model::mistakes(&r, false);
        let [_, kicks, _, _] = rows(&r, &list);
        assert_eq!(kicks.len(), 2, "one marker per kick");
        assert_eq!((kicks[0].at_ms, kicks[0].shape), (35_000, Shape_::Landed));
        assert!(matches!(kicks[1].shape, Shape_::Flag(Cat::Interrupt)));
        assert_eq!(kicks[1].pick, Some(list[0].key()));
    }

    #[test]
    fn unpreventable_death_adds_only_death_marker_not_survival_mistake_flag() {
        let r = Round {
            duration_ms: 95_000,
            death: Some(engine::Death {
                at_ms: 92_000,
                damage: std::collections::BTreeMap::from([
                    ("Marksmanship Hunter · Aimed Shot".into(), 280_000),
                    ("Marksmanship Hunter · Rapid Fire".into(), 90_000),
                ]),
                overkill: std::collections::BTreeMap::from([(
                    "Marksmanship Hunter · Aimed Shot".into(),
                    30_000,
                )]),
                ..Default::default()
            }),
            findings: vec![engine::Finding {
                round: 1,
                at_ms: 92_000,
                fact: "Marksmanship Hunter · Aimed Shot dealt 250000 effective damage in the last five seconds. Absorbed damage and overkill are excluded.".into(),
                confidence: "Medium".into(),
                tip: String::new(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let list = crate::model::mistakes(&r, false);
        assert!(list.is_empty());
        assert!(engine::actionable_mistakes(&r).is_empty());
        let [_, _, _, end] = rows(&r, &list);
        assert_eq!(end.len(), 1);
        assert_eq!((end[0].at_ms, end[0].shape), (92_000, Shape_::End(false)));
        assert_eq!(end[0].pick, None);
        assert_eq!(
            end[0].tip,
            "1:32 You died\nMarksmanship Hunter · Aimed Shot dealt 250.0k in your last five seconds."
        );

        let finding_only = Round {
            death: Some(engine::Death {
                at_ms: 92_000,
                ..Default::default()
            }),
            ..r
        };
        let [_, _, _, end_fallback] = rows(&finding_only, &[]);
        assert_eq!(
            end_fallback[0].tip,
            "1:32 You died\nMarksmanship Hunter · Aimed Shot dealt 250.0k in your last five seconds."
        );
    }

    #[test]
    fn preventable_death_keeps_survival_flag_and_damage_summary_on_hover() {
        let owner = engine::Participant {
            side: engine::Side::Owner,
            slot: 1,
            spec: engine::Spec {
                id: 256,
                class: "Priest".into(),
                name: "Discipline".into(),
            },
        };
        let r = Round {
            duration_ms: 95_000,
            death: Some(engine::Death {
                at_ms: 92_000,
                damage: std::collections::BTreeMap::from([(
                    "Marksmanship Hunter · Aimed Shot".into(),
                    250_000,
                )]),
                ..Default::default()
            }),
            death_findings: vec![engine::DeathFinding {
                rule: engine::DeathRule::D2,
                actor: owner.clone(),
                victim: owner,
                spell_id: 33206,
                spell: "Pain Suppression".into(),
                lethal_source: "Aimed Shot".into(),
                distance_yd: None,
                finding: engine::Finding {
                    round: 1,
                    at_ms: 92_000,
                    fact: "Pain Suppression was estimated ready for you when you died after Aimed Shot.".into(),
                    tip: "Check whether Pain Suppression could have covered the final Aimed Shot hit.".into(),
                    confidence: "High".into(),
                    ..Default::default()
                },
            }],
            findings: vec![engine::Finding {
                round: 1,
                at_ms: 92_000,
                fact: "Marksmanship Hunter · Aimed Shot dealt 250000 effective damage in the last five seconds. Absorbed damage and overkill are excluded.".into(),
                confidence: "Medium".into(),
                tip: String::new(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let list = crate::model::mistakes(&r, false);
        assert_eq!(list.len(), 1);
        let [_, _, _, end] = rows(&r, &list);
        let groups = cluster(end, 0);
        assert_eq!(groups.len(), 1);
        let m = lead(&groups[0]);
        assert_eq!((m.at_ms, m.shape), (92_000, Shape_::Flag(Cat::Survival)));
        assert_eq!(m.pick, Some(list[0].key()));
        let hover_tip = groups[0]
            .iter()
            .map(|g| g.tip.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(hover_tip.contains("1:32 You died"), "{hover_tip}");
        assert!(
            hover_tip.contains(
                "Marksmanship Hunter · Aimed Shot dealt 250.0k in your last five seconds."
            ),
            "{hover_tip}"
        );
        assert!(
            hover_tip.contains(
                "Pain Suppression was estimated ready for you when you died after Aimed Shot."
            ),
            "{hover_tip}"
        );
    }

    #[test]
    fn exact_4_track_marker_to_lane_mapping_routes_all_five_cats() {
        let mk = |at_ms, cat| Mistake {
            at_ms,
            cat,
            impact: crate::model::Impact::High,
            text: format!("{cat:?}"),
            tip: "Tip".into(),
            tag: "TAG".into(),
            spell: None,
            who: None,
            target: None,
            rule: Some("test".into()),
            confidence: "High".into(),
            dismissed: false,
            triple_count: 1,
            member_keys: vec![],
            grouped_text: None,
        };
        let r = Round {
            duration_ms: 100_000,
            complete: true,
            result: Outcome::Win,
            trinkets: vec![engine::Trinket {
                at_ms: 22_000,
                removed: vec!["Stun".into()],
            }],
            ..Default::default()
        };
        let mistakes = vec![
            mk(10_000, Cat::Pressure),
            mk(20_000, Cat::Interrupt),
            mk(25_000, Cat::Trinket),
            mk(30_000, Cat::Control),
            mk(40_000, Cat::Survival),
        ];
        let [lane1, lane2, lane3, lane4] = rows(&r, &mistakes);
        assert!(lane1.iter().any(|m| m.shape == Shape_::Flag(Cat::Pressure)));
        assert!(lane2.iter().any(|m| m.shape == Shape_::Trinket));
        assert!(
            lane2
                .iter()
                .any(|m| m.shape == Shape_::Flag(Cat::Interrupt))
        );
        assert!(lane2.iter().any(|m| m.shape == Shape_::Flag(Cat::Trinket)));
        assert!(lane3.iter().any(|m| m.shape == Shape_::Flag(Cat::Control)));
        assert!(lane4.iter().any(|m| m.shape == Shape_::Flag(Cat::Survival)));
        assert!(lane4.iter().any(|m| m.shape == Shape_::End(true)));
    }

    #[test]
    fn unused_warning_spans_respect_mute_dismiss_bg_unverified_and_owner_filter() {
        let owner = engine::Participant {
            side: Side::Owner,
            slot: 1,
            spec: engine::Spec {
                id: 71,
                class: "Warrior".into(),
                name: "Arms".into(),
            },
        };
        let ally = engine::Participant {
            side: Side::Ally,
            slot: 2,
            spec: engine::Spec {
                id: 65,
                class: "Paladin".into(),
                name: "Holy".into(),
            },
        };
        let base_round = Round {
            duration_ms: 95_000,
            bracket: Bracket::Arena3v3,
            replay: engine::Replay {
                build: engine::VERIFIED_BUILDS[0].into(),
                ..Default::default()
            },
            death: Some(engine::Death {
                at_ms: 92_000,
                estimated_ready: vec!["Die by the Sword".into()],
                ..Default::default()
            }),
            death_findings: vec![
                engine::DeathFinding {
                    rule: engine::DeathRule::D2,
                    actor: owner.clone(),
                    victim: owner.clone(),
                    spell_id: 118038,
                    spell: "Die by the Sword".into(),
                    lethal_source: "Aimed Shot".into(),
                    distance_yd: None,
                    finding: engine::Finding {
                        round: 1,
                        at_ms: 92_000,
                        fact: "Die by the Sword was ready.".into(),
                        tip: "Use it.".into(),
                        confidence: "High".into(),
                        ..Default::default()
                    },
                },
                // Ally death finding must NEVER emit a Track 2 owner unused warning (DN5).
                engine::DeathFinding {
                    rule: engine::DeathRule::D2,
                    actor: ally.clone(),
                    victim: ally,
                    spell_id: 642,
                    spell: "Divine Shield".into(),
                    lethal_source: "Aimed Shot".into(),
                    distance_yd: None,
                    finding: engine::Finding {
                        round: 1,
                        at_ms: 92_000,
                        fact: "Divine Shield was ready for ally.".into(),
                        tip: "Use it.".into(),
                        confidence: "High".into(),
                        ..Default::default()
                    },
                },
            ],
            ..Default::default()
        };

        let active_owner = crate::model::mistakes(&base_round, false);
        let spans = unused_warning_spans(&base_round, &active_owner);
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].0, 87_000);
        assert_eq!(spans[0].1, 92_000);
        assert!(spans[0].2.contains("Die by the Sword"));

        // Muting death.d2 removes the mistake -> zero spans.
        let mut mute_filter = engine::MistakeFilter::default();
        mute_filter.muted_rules.insert("death.d2".into());
        let muted_list = crate::model::mistakes_filtered(&base_round, false, &mute_filter);
        assert!(unused_warning_spans(&base_round, &muted_list).is_empty());

        // Dismissed mistake -> zero spans.
        let mut dismissed_list = active_owner.clone();
        dismissed_list[0].dismissed = true;
        assert!(unused_warning_spans(&base_round, &dismissed_list).is_empty());

        // Battleground round -> zero spans.
        let mut bg = base_round.clone();
        bg.bracket = Bracket::Blitz;
        assert!(unused_warning_spans(&bg, &active_owner).is_empty());

        // Unverified build -> zero spans.
        let mut unverified = base_round;
        unverified.replay.build = "12.9.9".into();
        assert!(unused_warning_spans(&unverified, &active_owner).is_empty());
    }

    #[test]
    fn timeline_step_moments_merges_and_sorts_all_sources_including_overlay_pins() {
        let r = Round {
            duration_ms: 120_000,
            timeline: Some(TimelineSummary {
                owner_deaths: vec![95_000],
                cc_windows: vec![
                    TimelineCc {
                        start_ms: 15_000,
                        end_ms: 17_000, // 2s < 3s threshold -> excluded
                        spell_name: "Short CC".into(),
                        category: "stun".into(),
                        dr_step: 0,
                        on_healer: true,
                        broken: false,
                    },
                    TimelineCc {
                        start_ms: 40_000,
                        end_ms: 46_000, // 6s >= 3s on healer -> included
                        spell_name: "Polymorph".into(),
                        category: "incapacitate".into(),
                        dr_step: 0,
                        on_healer: true,
                        broken: false,
                    },
                ],
                good_trades: vec![GoodTrade {
                    at_ms: 25_000,
                    reaction_ms: 1_200,
                    defensive_spell: "Die by the Sword".into(),
                    enemy_spells: vec!["Avenging Wrath".into()],
                }],
                ..Default::default()
            }),
            ..Default::default()
        };
        let mistakes = vec![RoundMistake {
            at_ms: 55_000,
            category: MistakeCategory::Interrupt,
            impact: MistakeImpact::High,
            rule_slug: "kick.miss".into(),
            kind_title: "Missed kick".into(),
            text: "Missed kick.".into(),
            tip: "Wait.".into(),
            short_tag: "LATE 80ms".into(),
            example: "Missed kick.".into(),
            spell: Some("Pummel".into()),
            actor: None,
            target: None,
            confidence: "Medium".into(),
            dismissed: false,
            triple_count: 1,
            member_keys: vec![],
            grouped_text: None,
        }];
        let pins = vec![OverlayPin {
            at_ms: 10_000,
            label: "Call: Spin LM".into(),
            text: "Hold Lumber Mill".into(),
        }];

        let moments = timeline_step_moments(&r, &mistakes, &pins);
        let stamps: Vec<u32> = moments.iter().map(|m| m.at_ms).collect();
        assert_eq!(stamps, vec![10_000, 25_000, 40_000, 55_000, 95_000]);
        assert_eq!(moments[0].kind, KeyMomentKind::OverlayPin);
        assert_eq!(moments[1].kind, KeyMomentKind::GoodTrade);
        assert_eq!(moments[2].kind, KeyMomentKind::HealerCc);
        assert!(matches!(moments[3].kind, KeyMomentKind::Mistake { .. }));
        assert_eq!(moments[4].kind, KeyMomentKind::Death);
    }

    #[test]
    fn f1_step_moment_advances_and_rewinds_across_duplicate_timestamp_non_mistake_moments() {
        let dir = std::env::temp_dir().join(format!(
            "nem-pvp-coach-f1-dup-ts-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::create_dir_all(&dir);
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx);
        let args = crate::Args {
            data_dir: Some(dir.clone()),
            no_detect: true,
            ..Default::default()
        };
        let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());

        let r = Round {
            id: "round-dup-ts".into(),
            duration_ms: 100_000,
            timeline: Some(TimelineSummary {
                owner_deaths: vec![90_000],
                cc_windows: vec![TimelineCc {
                    start_ms: 50_000,
                    end_ms: 55_000,
                    spell_name: "Polymorph".into(),
                    category: "incapacitate".into(),
                    dr_step: 0,
                    on_healer: true,
                    broken: false,
                }],
                good_trades: vec![GoodTrade {
                    at_ms: 50_000,
                    reaction_ms: 500,
                    defensive_spell: "Die by the Sword".into(),
                    enemy_spells: vec!["Avenging Wrath".into()],
                }],
                ..Default::default()
            }),
            ..Default::default()
        };
        // Two identical-timestamp OverlayPins (even with the same label!) plus GoodTrade & HealerCc all at 50_000 ms.
        let pins = vec![
            OverlayPin {
                at_ms: 50_000,
                label: "Call: Swap".into(),
                text: "First call".into(),
            },
            OverlayPin {
                at_ms: 50_000,
                label: "Call: Swap".into(),
                text: "Second call".into(),
            },
        ];

        // Start at 50_000 ms (no moment_identity yet): 4 forward steps must pass through all 4 moments
        // at 50_000 ms and land cleanly on Death at 90_000 ms without dead-ending.
        app.set_focus(0, 50_000, 1.0);
        let m1 = step_moment(&mut app, &r, 0, &[], &[], &pins, 1, 2.0).unwrap();
        assert_eq!(
            (m1.at_ms, m1.kind.clone()),
            (50_000, KeyMomentKind::HealerCc)
        );
        let m2 = step_moment(&mut app, &r, 0, &[], &[], &pins, 1, 3.0).unwrap();
        assert_eq!(
            (m2.at_ms, m2.kind.clone()),
            (50_000, KeyMomentKind::OverlayPin)
        );
        assert!(m2.tooltip.contains("First call"));
        let m3 = step_moment(&mut app, &r, 0, &[], &[], &pins, 1, 4.0).unwrap();
        assert_eq!(
            (m3.at_ms, m3.kind.clone()),
            (50_000, KeyMomentKind::OverlayPin)
        );
        assert!(m3.tooltip.contains("Second call"));
        let m4 = step_moment(&mut app, &r, 0, &[], &[], &pins, 1, 5.0).unwrap();
        assert_eq!((m4.at_ms, m4.kind.clone()), (90_000, KeyMomentKind::Death));

        // Step backward all the way from Death (90_000) across every duplicate 50_000 ms moment back to GoodTrade.
        let b1 = step_moment(&mut app, &r, 0, &[], &[], &pins, -1, 6.0).unwrap();
        assert!(b1.tooltip.contains("Second call"));
        let b2 = step_moment(&mut app, &r, 0, &[], &[], &pins, -1, 7.0).unwrap();
        assert!(b2.tooltip.contains("First call"));
        let b3 = step_moment(&mut app, &r, 0, &[], &[], &pins, -1, 8.0).unwrap();
        assert_eq!(b3.kind, KeyMomentKind::HealerCc);
        let b4 = step_moment(&mut app, &r, 0, &[], &[], &pins, -1, 9.0).unwrap();
        assert_eq!(b4.kind, KeyMomentKind::GoodTrade);

        app.release_background_workers();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn f2_unused_warnings_exclude_muted_and_dismissed_saves_at_same_death_timestamp() {
        let owner = engine::Participant {
            side: Side::Owner,
            slot: 1,
            spec: engine::Spec {
                id: 70,
                class: "Paladin".into(),
                name: "Retribution".into(),
            },
        };
        let d1_fact = "Divine Shield was estimated ready for you when you died after Aimed Shot.";
        let d2_fact =
            "Shield of Vengeance was estimated ready for you when you died after Aimed Shot.";
        let round = Round {
            id: "r-f2-mixed-death".into(),
            duration_ms: 95_000,
            bracket: Bracket::Arena3v3,
            replay: engine::Replay {
                build: engine::VERIFIED_BUILDS[0].into(),
                ..Default::default()
            },
            death: Some(engine::Death {
                at_ms: 92_000,
                estimated_ready: vec!["Divine Shield".into(), "Shield of Vengeance".into()],
                ..Default::default()
            }),
            death_findings: vec![
                engine::DeathFinding {
                    rule: engine::DeathRule::D1,
                    actor: owner.clone(),
                    victim: owner.clone(),
                    spell_id: 642,
                    spell: "Divine Shield".into(),
                    lethal_source: "Aimed Shot".into(),
                    distance_yd: None,
                    finding: engine::Finding {
                        round: 1,
                        at_ms: 92_000,
                        fact: d1_fact.into(),
                        tip: "Press Divine Shield.".into(),
                        confidence: "High".into(),
                        ..Default::default()
                    },
                },
                engine::DeathFinding {
                    rule: engine::DeathRule::D2,
                    actor: owner.clone(),
                    victim: owner,
                    spell_id: 184662,
                    spell: "Shield of Vengeance".into(),
                    lethal_source: "Aimed Shot".into(),
                    distance_yd: None,
                    finding: engine::Finding {
                        round: 1,
                        at_ms: 92_000,
                        fact: d2_fact.into(),
                        tip: "Press Shield of Vengeance.".into(),
                        confidence: "High".into(),
                        ..Default::default()
                    },
                },
            ],
            ..Default::default()
        };

        // Baseline: both D1 and D2 active -> both emit amber spans.
        let both_active = crate::model::mistakes(&round, false);
        let spans_both = unused_warning_spans(&round, &both_active);
        assert_eq!(spans_both.len(), 2);

        // Mixed mute: mute `death.d1` while `death.d2` remains active at the same death timestamp.
        let mut mute_d1 = engine::MistakeFilter::default();
        mute_d1.muted_rules.insert("death.d1".into());
        let active_d2_only = crate::model::mistakes_filtered(&round, false, &mute_d1);
        let spans_muted = unused_warning_spans(&round, &active_d2_only);
        assert_eq!(
            spans_muted.len(),
            1,
            "only active D2 save must emit a span: {spans_muted:?}"
        );
        assert!(spans_muted[0].2.contains("Shield of Vengeance"));
        assert!(!spans_muted.iter().any(|s| s.2.contains("Divine Shield")));

        // Mixed dismissal (`Not fair`): dismiss D1 individually while D2 remains active at 92_000 ms.
        let mut dismiss_d1 = engine::MistakeFilter::default();
        dismiss_d1.calibration.push(engine::CalibrationRecord {
            round_id: round.id.clone(),
            at_ms: 92_000,
            rule: "death.d1".into(),
            fact: d1_fact.into(),
            verdict: engine::CalibrationVerdict::NotFair,
        });
        let active_after_dismiss = crate::model::mistakes_filtered(&round, false, &dismiss_d1);
        let spans_dismissed = unused_warning_spans(&round, &active_after_dismiss);
        assert_eq!(
            spans_dismissed.len(),
            1,
            "dismissed D1 save must NOT emit an amber bar while D2 is active: {spans_dismissed:?}"
        );
        assert!(spans_dismissed[0].2.contains("Shield of Vengeance"));
        assert!(
            !spans_dismissed
                .iter()
                .any(|s| s.2.contains("Divine Shield"))
        );
    }

    fn collect_shapes(
        clipped: &[egui::epaint::ClippedShape],
        texts: &mut Vec<(Pos2, String)>,
        rects: &mut Vec<(Rect, Color32)>,
        paths: &mut Vec<(bool, Color32, Color32, Vec<Pos2>)>,
    ) {
        fn walk(
            shape: &Shape,
            texts: &mut Vec<(Pos2, String)>,
            rects: &mut Vec<(Rect, Color32)>,
            paths: &mut Vec<(bool, Color32, Color32, Vec<Pos2>)>,
        ) {
            match shape {
                Shape::Vec(v) => v.iter().for_each(|s| walk(s, texts, rects, paths)),
                Shape::Text(t) => texts.push((t.pos, t.galley.text().to_string())),
                Shape::Rect(r) => rects.push((r.rect, r.fill)),
                Shape::Path(p) => {
                    let stroke_col = match p.stroke.color {
                        egui::epaint::ColorMode::Solid(c) => c,
                        _ => Color32::TRANSPARENT,
                    };
                    paths.push((p.closed, p.fill, stroke_col, p.points.clone()));
                }
                _ => {}
            }
        }
        for c in clipped {
            walk(&c.shape, texts, rects, paths);
        }
    }

    #[test]
    fn f3_paints_overlay_pin_legacy_fallbacks_snapshot_hp_curve_and_edge_markers() {
        let dir = std::env::temp_dir().join(format!(
            "nem-pvp-coach-f3-paint-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::create_dir_all(&dir);
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let args = crate::Args {
            data_dir: Some(dir.clone()),
            no_detect: true,
            timeline_zoom: Some(2.0),
            timeline_expanded: true,
            ..Default::default()
        };
        let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());
        // Verify independent timeline_zoom vs whole-UI App.zoom (MT-F1).
        assert_eq!(app.timeline_zoom, 2.0);
        assert!(app.zoom.is_none());
        assert!(app.timeline_expanded);

        // Verify round.id-keyed pan reset (MT-N6).
        app.timeline_pan_start_ms = 20_000;
        let (s1, _) = app.sync_timeline_pan("round-a", 120_000);
        assert_eq!(s1, 0, "first round binding resets pan to 0");
        app.timeline_pan_start_ms = 25_000;
        let (s2, _) = app.sync_timeline_pan("round-a", 120_000);
        assert_eq!(s2, 25_000, "same round preserves pan offset");
        let (s3, _) = app.sync_timeline_pan("round-b", 120_000);
        assert_eq!(s3, 0, "switching round.id resets pan to 0");
        app.timeline_zoom = 1.0;

        let r_rich = Round {
            id: "round-rich".into(),
            duration_ms: 120_000,
            complete: true,
            result: Outcome::Win,
            bracket: Bracket::Arena3v3,
            timeline: Some(TimelineSummary {
                owner_deaths: vec![],
                enemy_offensives: vec![TimelineBand {
                    start_ms: 10_000,
                    end_ms: 30_000,
                    spell_id: 31884,
                    spell_name: "Avenging Wrath".into(),
                    caster_class: "Paladin".into(),
                    caster_spec_id: 70,
                }],
                player_defensives: vec![TimelineDefensive {
                    at_ms: 12_000,
                    end_ms: Some(20_000),
                    spell_id: 118038,
                    spell_name: "Die by the Sword".into(),
                    kind: TimelineDefensiveKind::Defense,
                }],
                cc_windows: vec![TimelineCc {
                    start_ms: 40_000,
                    end_ms: 45_000,
                    spell_name: "Polymorph".into(),
                    category: "incapacitate".into(),
                    dr_step: 1,
                    on_healer: true,
                    broken: false,
                }],
                owner_hp_curve: vec![(0, 100), (50_000, 62), (120_000, 88)],
                good_trades: vec![],
            }),
            ..Default::default()
        };
        let pin = OverlayPin {
            at_ms: 15_000,
            label: "Swap Kill".into(),
            text: "Hard swap healer".into(),
        };

        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 320.0))),
            ..Default::default()
        };

        // 1. Render rich round WITH vs WITHOUT OverlayPin and prove gold diamond is painted on ruler.
        let mut out_no_pin = ctx.run_ui(raw.clone(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                show(
                    &mut app,
                    ui,
                    &r_rich,
                    0,
                    &[],
                    &[],
                    None,
                    15_000,
                    1.0,
                    None,
                    &[],
                );
            });
        });
        out_no_pin.textures_delta.clear();
        let (mut texts0, mut rects0, mut paths0) = (vec![], vec![], vec![]);
        collect_shapes(&out_no_pin.shapes, &mut texts0, &mut rects0, &mut paths0);
        let gold_diamonds_without = paths0
            .iter()
            .filter(|(closed, fill, _, pts)| *closed && *fill == GOLD && pts.len() == 4)
            .count();

        let mut out_with_pin = ctx.run_ui(raw.clone(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                show(
                    &mut app,
                    ui,
                    &r_rich,
                    0,
                    &[],
                    &[],
                    None,
                    15_000,
                    1.0,
                    None,
                    std::slice::from_ref(&pin),
                );
            });
        });
        out_with_pin.textures_delta.clear();
        let (mut texts1, mut rects1, mut paths1) = (vec![], vec![], vec![]);
        collect_shapes(&out_with_pin.shapes, &mut texts1, &mut rects1, &mut paths1);
        let gold_diamonds_with = paths1
            .iter()
            .filter(|(closed, fill, _, pts)| *closed && *fill == GOLD && pts.len() == 4)
            .count();
        assert_eq!(
            gold_diamonds_with,
            gold_diamonds_without + 1,
            "OverlayPin must paint a GOLD 4-point diamond on the ruler"
        );
        // Also confirm F6: round-end WIN marker at t = duration_ms is painted inside widened marker clip.
        assert!(
            rects1.iter().any(|(r, fill)| *fill == WIN
                && (r.width() - 3.0).abs() < 0.5
                && (r.height() - 16.0).abs() < 0.5),
            "round-end marker at t = duration_ms must be painted"
        );

        // 2. Legacy `timeline: None` WITHOUT snapshot: Lane 1 "Not recorded", Lane 2 defense pulse,
        //    Lane 3 `Round.control` bar, Lane 4 "HP curve unavailable".
        let r_legacy = Round {
            id: "round-legacy".into(),
            duration_ms: 90_000,
            timeline: None,
            cooldowns: vec![engine::Cooldown {
                id: 118038,
                spell: "Die by the Sword".into(),
                category: "defense".into(),
                cast_times: vec![30_000],
                ..Default::default()
            }],
            control: vec![engine::Control {
                spell: "Polymorph".into(),
                caster_class: "Mage".into(),
                at_ms: 40_000,
                duration_ms: 6_000,
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut out_legacy_no_snap = ctx.run_ui(raw.clone(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                show(
                    &mut app,
                    ui,
                    &r_legacy,
                    0,
                    &[],
                    &[],
                    None,
                    15_000,
                    1.0,
                    None,
                    &[],
                );
            });
        });
        out_legacy_no_snap.textures_delta.clear();
        let (mut leg_texts, mut leg_rects, mut leg_paths) = (vec![], vec![], vec![]);
        collect_shapes(
            &out_legacy_no_snap.shapes,
            &mut leg_texts,
            &mut leg_rects,
            &mut leg_paths,
        );
        assert!(
            leg_texts.iter().any(|(_, t)| t == "Not recorded"),
            "legacy Lane 1 must render 'Not recorded'"
        );
        assert!(
            leg_texts.iter().any(|(_, t)| t == "HP curve unavailable"),
            "legacy Lane 4 without snapshot must render 'HP curve unavailable'"
        );
        assert!(
            leg_rects
                .iter()
                .any(|(_, fill)| *fill == INFO.gamma_multiply(0.45)),
            "legacy Lane 2 must paint defensive cooldown pulse"
        );
        assert!(
            leg_rects
                .iter()
                .any(|(_, fill)| *fill == class_color("Mage")),
            "legacy Lane 3 must paint Round.control bar"
        );

        // 3. Legacy `timeline: None` WITH `RoundSnapshot::owner_hp_curve()` paints WIN polyline on Lane 4.
        let zeros = "0,".repeat(22);
        let log = format!(
            "12/26/2026 01:00:00.000-8  ARENA_MATCH_START,1505,42,3v3,1\r\n\
             12/26/2026 01:00:00.000-8  COMBATANT_INFO,Player-0,0,{zeros}71,[]\r\n\
             12/26/2026 01:00:00.000-8  COMBATANT_INFO,Player-1,1,{zeros}70,[]\r\n\
             12/26/2026 01:00:05.000-8  SPELL_CAST_SUCCESS,Player-0,\"P0\",0x511,0,Player-1,\"P1\",0x548,0,1,\"x\",1,Player-0,0000,100,100,0,0,0,0,0,0,0,0,0,0,1.0,1.0,1505,0,100\r\n\
             12/26/2026 01:00:35.000-8  SPELL_CAST_SUCCESS,Player-0,\"P0\",0x511,0,Player-1,\"P1\",0x548,0,1,\"x\",1,Player-0,0000,60,100,0,0,0,0,0,0,0,0,0,0,1.0,1.0,1505,0,100\r\n\
             12/26/2026 01:01:15.000-8  SPELL_CAST_SUCCESS,Player-0,\"P0\",0x511,0,Player-1,\"P1\",0x548,0,1,\"x\",1,Player-0,0000,25,100,0,0,0,0,0,0,0,0,0,0,1.0,1.0,1505,0,100\r\n"
        );
        let snap = RoundSnapshot::from_reader(std::io::Cursor::new(log.as_bytes())).unwrap();
        assert_eq!(snap.owner_hp_curve().map(|s| s.len()), Some(3));

        let mut out_legacy_snap = ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                show(
                    &mut app,
                    ui,
                    &r_legacy,
                    0,
                    &[],
                    &[],
                    None,
                    15_000,
                    1.0,
                    Some(&snap),
                    &[],
                );
            });
        });
        out_legacy_snap.textures_delta.clear();
        let (mut snap_texts, mut snap_rects, mut snap_paths) = (vec![], vec![], vec![]);
        collect_shapes(
            &out_legacy_snap.shapes,
            &mut snap_texts,
            &mut snap_rects,
            &mut snap_paths,
        );
        assert!(
            !snap_texts.iter().any(|(_, t)| t == "HP curve unavailable"),
            "legacy Lane 4 with RoundSnapshot HP samples must not show unavailable fallback"
        );
        assert!(
            snap_paths
                .iter()
                .any(|(closed, _, stroke, pts)| !*closed && *stroke == WIN && pts.len() == 3),
            "legacy Lane 4 must paint 3-vertex WIN sparkline from RoundSnapshot::owner_hp_curve()"
        );

        app.release_background_workers();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn f3_pointer_events_drive_click_jump_ruler_scrub_zoom_delta_and_lane_pan() {
        let dir = std::env::temp_dir().join(format!(
            "nem-pvp-coach-f3-pointer-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::create_dir_all(&dir);
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let args = crate::Args {
            data_dir: Some(dir.clone()),
            no_detect: true,
            ..Default::default()
        };
        let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());
        let r = Round {
            id: "round-ptr".into(),
            duration_ms: 120_000,
            timeline: Some(TimelineSummary {
                owner_hp_curve: vec![(0, 100), (120_000, 100)],
                ..Default::default()
            }),
            ..Default::default()
        };

        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 320.0));
        let run_frame = |app: &mut App, events: Vec<egui::Event>, time: f64| {
            let raw = egui::RawInput {
                screen_rect: Some(screen),
                time: Some(time),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ui, |ui| {
                        let m = app.focus.as_ref().map_or(0, |f| f.at_ms);
                        show(app, ui, &r, 0, &[], &[], None, m, time, None, &[]);
                    });
            });
            out.textures_delta.clear();
        };

        // Frame 0: prime layout. With Frame::NONE on 900x320:
        // well = [0..900, 24..320], left = 148.0, right = 884.0 (track_w = 736.0),
        // ruler y in [24..48] (mid = 36), lanes y in [48..320] (mid = 160).
        let left = LABEL_W;
        let track_w = 900.0 - 16.0 - LABEL_W;
        let x_frac = |f: f32| left + track_w * f;
        let ruler_y = HEAD_H + RULER_H * 0.5;
        let lane_y = HEAD_H + RULER_H + 80.0;

        run_frame(&mut app, vec![], 0.1);

        // 1. Click on track lane at 50% -> jumps playhead to ~60_000 ms.
        let p_mid = pos2(x_frac(0.5), lane_y);
        run_frame(
            &mut app,
            vec![
                egui::Event::PointerMoved(p_mid),
                egui::Event::PointerButton {
                    pos: p_mid,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            0.2,
        );
        run_frame(
            &mut app,
            vec![egui::Event::PointerButton {
                pos: p_mid,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            0.3,
        );
        let clicked_ms = app.focus.as_ref().expect("click sets focus").at_ms;
        assert!(
            clicked_ms.abs_diff(60_000) <= 1_000,
            "lane click at 50% must jump to ~60_000 ms, got {clicked_ms}"
        );

        // 2. Drag on ruler from 25% to 75% -> scrubs playhead to ~90_000 ms without panning.
        let r_start = pos2(x_frac(0.25), ruler_y);
        let r_end = pos2(x_frac(0.75), ruler_y);
        run_frame(
            &mut app,
            vec![
                egui::Event::PointerMoved(r_start),
                egui::Event::PointerButton {
                    pos: r_start,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            0.4,
        );
        run_frame(&mut app, vec![egui::Event::PointerMoved(r_end)], 0.5);
        run_frame(
            &mut app,
            vec![egui::Event::PointerButton {
                pos: r_end,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            0.6,
        );
        let scrubbed_ms = app.focus.as_ref().unwrap().at_ms;
        assert!(
            scrubbed_ms.abs_diff(90_000) <= 1_500,
            "ruler drag to 75% must scrub playhead to ~90_000 ms, got {scrubbed_ms}"
        );
        assert_eq!(app.timeline_pan_start_ms, 0);

        // 3. Zoom via `egui::Event::Zoom(2.0)` over track midpoint -> timeline_zoom becomes 2.0,
        //    pan anchors to ~30_000 ms, and whole-UI `app.zoom` remains untouched (None).
        run_frame(
            &mut app,
            vec![egui::Event::PointerMoved(p_mid), egui::Event::Zoom(2.0)],
            0.7,
        );
        assert!(
            (app.timeline_zoom - 2.0).abs() < 0.01,
            "zoom={}",
            app.timeline_zoom
        );
        assert!(
            app.timeline_pan_start_ms.abs_diff(30_000) <= 1_000,
            "cursor-anchored 2x zoom at 50% must pan to ~30_000 ms, got {}",
            app.timeline_pan_start_ms
        );
        assert!(
            app.zoom.is_none(),
            "whole-UI App.zoom must stay independent"
        );

        // 4. Drag on track lane while zoomed (left by 20% of track_w) -> pans forward by ~12_000 ms
        //    without changing playhead `at_ms`.
        let pan_before = app.timeline_pan_start_ms;
        let focus_before = app.focus.as_ref().unwrap().at_ms;
        let drag_start = pos2(x_frac(0.6), lane_y);
        let drag_end = pos2(x_frac(0.4), lane_y);
        run_frame(
            &mut app,
            vec![
                egui::Event::PointerMoved(drag_start),
                egui::Event::PointerButton {
                    pos: drag_start,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            0.8,
        );
        run_frame(&mut app, vec![egui::Event::PointerMoved(drag_end)], 0.9);
        run_frame(
            &mut app,
            vec![egui::Event::PointerButton {
                pos: drag_end,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            1.0,
        );
        let expected_pan = pan_before + 12_000;
        assert!(
            app.timeline_pan_start_ms.abs_diff(expected_pan) <= 1_500,
            "lane drag left by 20% at 2x zoom must pan from {pan_before} to ~{expected_pan}, got {}",
            app.timeline_pan_start_ms
        );
        assert_eq!(
            app.focus.as_ref().unwrap().at_ms,
            focus_before,
            "lane drag must pan without scrubbing playhead"
        );

        app.release_background_workers();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn f5_auto_follow_respects_manual_switch_and_follows_repeat_crossings() {
        let dir = std::env::temp_dir().join(format!("mc-tl-f5-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let args = crate::Args {
            no_detect: true,
            ..Default::default()
        };
        let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());
        app.replay_follow_video = true;

        let mk_round = |id: &str| Round {
            id: id.into(),
            bracket: Bracket::Shuffle,
            duration_ms: 90_000,
            replay: engine::Replay {
                build: engine::VERIFIED_BUILDS[0].into(),
                ..Default::default()
            },
            ..Default::default()
        };
        let m = engine::Match {
            id: "m-f5".into(),
            bracket: Bracket::Shuffle,
            rounds: vec![mk_round("r1"), mk_round("r2")],
            ..Default::default()
        };
        app.report.matches = vec![std::sync::Arc::new(m)];
        app.caches.bump_report();
        app.sel = Some(0);
        app.round = 0;

        let video = std::path::PathBuf::from("shuffle.mp4");
        let render_tl = |app: &mut App, now: f64| {
            let cur = app.current().cloned().unwrap();
            let ri = app.round;
            let r = cur.rounds[ri].clone();
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 240.0))),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    show(app, ui, &r, ri, &[], &[], None, 10_000, now, None, &[]);
                });
            });
            out.textures_delta.clear();
        };

        let set_live = |app: &mut App, mapped_round: Option<(usize, u32)>, pos_ms: u64| {
            app.set_live_video_state_for_test(Some(crate::replay_bridge::LiveVideoState {
                video_path: video.clone(),
                pos_ms,
                paused: false,
                connected: true,
                mapped_round,
                updated_at: std::time::Instant::now(),
            }));
        };

        // (a) Video playing in Round 1 (ri=0). User manually clicks Round 2 (ri=1).
        // Next live update still in Round 1 must NOT revert the manual switch!
        set_live(&mut app, Some((0, 10_000)), 10_000);
        render_tl(&mut app, 0.1);
        assert_eq!(app.round, 0);

        app.set_round(1);
        set_live(&mut app, Some((0, 12_000)), 12_000);
        render_tl(&mut app, 0.2);
        assert_eq!(
            app.round, 1,
            "F5(a): manual switch to Round 2 must NOT revert while video stays in Round 1"
        );

        // (b) Video crosses R1 -> R2 (follows R2), user switches back to R1 (stays R1),
        // video crosses back R2 -> R1 (observed updates to R1!), then crosses R1 -> R2 again
        // -> repeat crossing MUST follow into R2!
        app.set_round(0);
        set_live(&mut app, Some((0, 50_000)), 50_000);
        render_tl(&mut app, 0.3);
        assert_eq!(app.round, 0);

        // Transition R1 -> gap -> R2 follows cleanly.
        set_live(&mut app, None, 120_000);
        render_tl(&mut app, 0.4);
        set_live(&mut app, Some((1, 5_000)), 175_000);
        render_tl(&mut app, 0.5);
        assert_eq!(app.round, 1, "first R1 -> R2 transition must follow to R2");

        // User manually clicks back to R1 while video stays in R2 -> does NOT revert.
        app.set_round(0);
        set_live(&mut app, Some((1, 8_000)), 178_000);
        render_tl(&mut app, 0.6);
        assert_eq!(
            app.round, 0,
            "stay on manually selected R1 while video stays in R2"
        );

        // Video rewinds back into R1 (last_observed updates to R1!).
        set_live(&mut app, Some((0, 60_000)), 60_000);
        render_tl(&mut app, 0.7);
        assert_eq!(app.round, 0);

        // Video crosses into R2 a second time -> repeat crossing MUST follow!
        set_live(&mut app, Some((1, 10_000)), 180_000);
        render_tl(&mut app, 0.8);
        assert_eq!(
            app.round, 1,
            "F5(b): repeat crossing R1 -> R2 must follow cleanly"
        );
        assert!(
            app.recorded_ipc_commands_for_test().is_empty(),
            "auto-follow must never fire seek-back IPC commands"
        );

        app.release_background_workers();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn t05_video_pill_collision_avoidance_legend_ruler_clear_and_moments_overflow() {
        // 1. Direct collision-avoidance unit proof (guard-mutation: removing overlap shift fails).
        let inspect = Rect::from_center_size(pos2(300.0, 12.0), vec2(74.0, 16.0));
        let vid_same =
            resolve_video_pill_rect(302.0, vec2(62.0, 16.0), 12.0, 148.0, 760.0, Some(inspect));
        assert!(
            !vid_same.intersects(inspect),
            "VID pill must shift clear of orange inspection pill: vid={vid_same:?} inspect={inspect:?}"
        );
        assert!(
            vid_same.left() >= inspect.right() + 3.5,
            "when video is slightly right of inspection pill, VID pill should shift right"
        );
        let inspect_right_edge = Rect::from_center_size(pos2(720.0, 12.0), vec2(74.0, 16.0));
        let vid_near_edge = resolve_video_pill_rect(
            725.0,
            vec2(62.0, 16.0),
            12.0,
            148.0,
            760.0,
            Some(inspect_right_edge),
        );
        assert!(
            !vid_near_edge.intersects(inspect_right_edge),
            "near right edge, VID pill must shift left instead of overlapping inspection pill"
        );
        assert!(vid_near_edge.right() <= inspect_right_edge.left() - 3.5);
        let vid_far =
            resolve_video_pill_rect(520.0, vec2(62.0, 16.0), 12.0, 148.0, 760.0, Some(inspect));
        assert!((vid_far.center().x - 520.0).abs() < 0.5);

        // 2. Rendered Timeline check: inline legend replaces all-caps instruction banner,
        // `VID MM:SS` renders non-overlapping with orange inspection pill, free ruler click sends
        // `LoopAction::Clear` + `PlayMode::Preserve`, and overflowing `MOMENTS [ / ]` renders `‹`/`›`
        // arrows + auto-scrolls on active moment change.
        let dir = std::env::temp_dir().join(format!(
            "nem_pvp_t05_timeline_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = App::new(
            &cc,
            crate::Args {
                no_detect: true,
                ..Default::default()
            },
            dir.clone(),
            std::time::Instant::now(),
        );
        app.replay_loop_mistake = true;
        let round = Round {
            id: "t05-r1".into(),
            duration_ms: 120_000,
            bracket: Bracket::Shuffle,
            ..Default::default()
        };
        let mut pins = Vec::new();
        for idx in 0..14 {
            pins.push(OverlayPin {
                at_ms: (idx as u32 + 1) * 7_500,
                label: format!("Long Moment Chip #{idx}"),
                text: format!("Moment detail {idx}"),
            });
        }
        let video_path = dir.join("match.mp4");
        std::fs::write(&video_path, b"mp4").unwrap();
        app.set_live_video_state_for_test(Some(crate::replay_bridge::LiveVideoState {
            video_path: video_path.clone(),
            pos_ms: 42_000,
            paused: false,
            connected: true,
            mapped_round: Some((0, 30_000)),
            updated_at: std::time::Instant::now(),
        }));
        app.set_focus(0, 30_000, 1.0);

        let collect = |app: &mut App, events: Vec<egui::Event>| -> Vec<(String, Rect)> {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(780.0, 220.0))),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let rect = Rect::from_min_size(pos2(10.0, 10.0), vec2(740.0, 190.0));
                    at(ui, rect, |ui| {
                        show(
                            app,
                            ui,
                            &round,
                            0,
                            &[],
                            &[],
                            None,
                            app.focus.as_ref().map_or(30_000, |f| f.at_ms),
                            2.0,
                            None,
                            &pins,
                        );
                    });
                });
            });
            out.textures_delta.clear();
            let mut texts = Vec::new();
            fn walk(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
                match shape {
                    egui::Shape::Text(t) => out.push((
                        t.galley.text().to_owned(),
                        Rect::from_min_size(t.pos, t.galley.size()),
                    )),
                    egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                    _ => {}
                }
            }
            out.shapes.iter().for_each(|s| walk(&s.shape, &mut texts));
            texts
        };

        let _ = collect(&mut app, Vec::new());
        let texts = collect(&mut app, Vec::new());
        let joined: String = texts
            .iter()
            .map(|(s, _)| s.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            !joined.contains("DRAG RULER TO SCRUB"),
            "all-caps instructional banner must be retired"
        );
        for item in ["Offense", "Defense/Kick", "CC/DR", "Unused", "Video", "?"] {
            assert!(
                texts.iter().any(|(s, _)| s == item),
                "expected legend/help item `{item}` in timeline header: {joined}"
            );
        }
        let vid_rect = texts
            .iter()
            .find(|(s, _)| s == "VID 00:42")
            .map(|(_, r)| *r)
            .expect("VID 00:42 pill must render");
        let inspect_rect = texts
            .iter()
            .find(|(s, _)| s == "0:30")
            .map(|(_, r)| *r)
            .expect("inspection 0:30 pill must render");
        assert!(
            !vid_rect.intersects(inspect_rect),
            "rendered VID 00:42 and 0:30 pills must never overlap: vid={vid_rect:?} inspect={inspect_rect:?}"
        );
        assert!(
            texts.iter().any(|(s, _)| s == "‹") && texts.iter().any(|(s, _)| s == "›"),
            "overflowing MOMENTS strip must show ‹ and › navigation arrows"
        );

        // Step forward repeatedly to the end chip and verify active-chip auto-scroll brings
        // the final chip inside the visible viewport (`x < 750`).
        for _ in 0..14 {
            let _ = step_moment(&mut app, &round, 0, &[], &[], &pins, 1, 3.0);
        }
        let _ = collect(&mut app, Vec::new());
        let after_step = collect(&mut app, Vec::new());
        let last_chip_rect = after_step
            .iter()
            .find(|(s, _)| s.contains("Long Moment Chip #13"))
            .map(|(_, r)| *r)
            .unwrap_or_else(|| {
                let sample: Vec<&str> = after_step.iter().map(|(s, _)| s.as_str()).collect();
                panic!("last moment chip must render; got: {sample:?}");
            });
        assert!(
            last_chip_rect.left() < 740.0,
            "stepping to last chip must auto-scroll it into view: {last_chip_rect:?}"
        );

        app.release_background_workers();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
