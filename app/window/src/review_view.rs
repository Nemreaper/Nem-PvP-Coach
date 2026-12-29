//! The Review tab: a slim match strip, the mistake feed on the left, and on the right
//! the timeline, the selected moment's verdict and what the log says about that second.
use crate::{
    app::{App, Page, ReviewTab},
    coordinators::{SourceAvailability, TimelineState},
    draw::*,
    model::{self, Mistake},
    paths::ReplayPlayerKind,
    replay_bridge,
    theme::*,
    util::*,
};
use eframe::egui::{
    self, Align2, Margin, Rect, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2,
};
use engine::{
    Match, Outcome, Round,
    local_replays::{MatchedReplay, RoundReplayCoverage},
    replay::{Readiness, Row, Verb},
};
use std::sync::Arc;

const STRIP_H: f32 = 50.0;
const REPLAY_STRIP_H: f32 = 34.0;

/// The second being inspected: the clicked one, else the first mistake, else the end.
pub fn moment(app: &App, r: &Round, mistakes: &[Mistake]) -> u32 {
    app.focus
        .as_ref()
        .filter(|f| f.round == app.round)
        .map(|f| f.at_ms)
        .or_else(|| mistakes.first().map(|m| m.at_ms))
        .unwrap_or(r.duration_ms)
}

pub fn show(app: &mut App, ui: &mut Ui, now: f64) {
    let full = ui.available_rect_before_wrap();
    let Some(m) = app.current().cloned() else {
        return;
    };
    app.round = app.round.min(m.rounds.len() - 1);
    let r = &m.rounds[app.round];
    let strip = Rect::from_min_size(full.min, vec2(full.width(), STRIP_H));
    context_strip(app, ui, strip, &m, r);
    let mut top = strip.bottom();
    if is_shuffle(&m) && !m.complete && app.strip_closed.as_ref() != Some(&m.id) {
        let info = Rect::from_min_size(pos2(full.left(), top), vec2(full.width(), 28.0));
        partial_strip(app, ui, info, &m);
        top = info.bottom();
    }
    let all_unmuted = app.cached_mistakes_with_dismissed(r);
    let active_unfiltered: Vec<Mistake> = all_unmuted
        .iter()
        .filter(|m| !m.dismissed)
        .cloned()
        .collect();
    let dismissed_count = all_unmuted
        .iter()
        .filter(|m| m.dismissed && m.who.is_none())
        .count();
    let hidden_by_impact = if app.review_impact_filter == crate::paths::ImpactFilter::CriticalHigh {
        active_unfiltered
            .iter()
            .filter(|m| m.impact == model::Impact::Opportunity)
            .count()
    } else {
        0
    };
    let dismissed_hidden_by_impact = if app.review_impact_filter
        == crate::paths::ImpactFilter::CriticalHigh
    {
        all_unmuted
            .iter()
            .filter(|m| m.dismissed && m.who.is_none() && m.impact == model::Impact::Opportunity)
            .count()
    } else {
        0
    };
    let visible_feed: Vec<Mistake> = all_unmuted
        .iter()
        .filter(|m| {
            (app.show_dismissed || !m.dismissed)
                && (app.review_impact_filter == crate::paths::ImpactFilter::All
                    || m.impact != model::Impact::Opportunity)
        })
        .cloned()
        .collect();
    let active_for_stage: Vec<Mistake> = active_unfiltered
        .iter()
        .filter(|m| {
            app.review_impact_filter == crate::paths::ImpactFilter::All
                || m.impact != model::Impact::Opportunity
        })
        .cloned()
        .collect();
    let default_list = if !visible_feed.is_empty() {
        &visible_feed
    } else {
        &active_for_stage
    };
    let at_ms = moment(app, r, default_list);
    if let Some(matched) = app.replays.matched_for(&m.id).cloned() {
        let rstrip =
            Rect::from_min_size(pos2(full.left(), top), vec2(full.width(), REPLAY_STRIP_H));
        replay_strip(app, ui, rstrip, &matched, at_ms, now);
        top = rstrip.bottom();
    }
    let left_w = if full.width() < 1300.0 { 304.0 } else { 356.0 };
    let left = Rect::from_min_max(
        pos2(full.left(), top),
        pos2(full.left() + left_w, full.bottom()),
    );
    let main = Rect::from_min_max(
        pos2(left.right() + 22.0, top + 16.0),
        pos2(full.right() - 22.0, full.bottom() - 16.0),
    );
    let pick = app
        .focus
        .as_ref()
        .filter(|f| f.round == app.round)
        .and_then(|f| f.pick.as_deref());
    let pick_identity = app
        .focus
        .as_ref()
        .filter(|f| f.round == app.round)
        .and_then(|f| f.pick_identity.as_ref());
    let selected =
        model::resolve_anchored_selection(&all_unmuted, &visible_feed, pick, pick_identity, at_ms)
            .cloned();
    let on = selected.as_ref().map(Mistake::key);
    feed(
        app,
        ui,
        left,
        r,
        &active_unfiltered,
        &visible_feed,
        dismissed_count,
        hidden_by_impact,
        dismissed_hidden_by_impact,
        on.as_deref(),
        now,
    );
    stage(
        app,
        ui,
        main,
        r,
        &active_for_stage,
        selected.as_ref(),
        on.as_deref(),
        at_ms,
        now,
    );
}

fn context_strip(app: &mut App, ui: &mut Ui, rect: Rect, m: &Arc<Match>, r: &Round) {
    let p = ui.painter().clone();
    p.hline(
        rect.x_range(),
        rect.bottom() - 0.5,
        Stroke::new(1.0, BORDER),
    );
    let y = rect.center().y;
    let back = Rect::from_min_size(pos2(rect.left() + 24.0, y - 14.0), vec2(92.0, 28.0));
    let resp = ui
        .interact(back, ui.scope_id().with("back"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    p.rect_filled(back, 5.0, if resp.hovered() { SURFACE2 } else { SURFACE });
    p.rect_stroke(
        back,
        5.0,
        Stroke::new(
            if resp.has_focus() { 1.5 } else { 1.0 },
            if resp.has_focus() { ORANGE_HI } else { BORDER },
        ),
        StrokeKind::Inside,
    );
    p.text(
        back.center(),
        Align2::CENTER_CENTER,
        "← Matches",
        body(13.0),
        INK,
    );
    if resp.clicked() {
        app.page = Page::Matches;
    }
    let shuffle = is_shuffle(m);
    let o = round_outcome(r);
    let (fg, bg, _) = outcome_colors(o);
    let text = if shuffle {
        format!("RD {} {}", app.round + 1, outcome_word(o))
    } else {
        outcome_word(o).into()
    };
    let w = p.layout_no_wrap(text.clone(), monob(12.5), fg).size().x + 20.0;
    let pill_r = Rect::from_min_size(pos2(back.right() + 14.0, y - 12.0), vec2(w, 24.0));
    pill(&p, pill_r, &text, monob(12.5), fg, bg, bg);

    // Export .zip button anchored at the far right of context_strip across all brackets.
    let export_w = 96.0;
    let export_h = 28.0;
    let export_rect = Rect::from_min_size(
        pos2(rect.right() - 24.0 - export_w, y - export_h / 2.0),
        vec2(export_w, export_h),
    );
    let source_avail = app.source_log_availability(m);
    let source_ok = source_avail == SourceAvailability::Available;
    let export_resp = ui
        .interact(
            export_rect,
            ui.scope_id().with("export_zip"),
            Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let export_fill = if source_ok && export_resp.hovered() {
        SURFACE2
    } else {
        SURFACE
    };
    let export_stroke = if export_resp.has_focus() {
        ORANGE_HI
    } else if source_ok && export_resp.hovered() {
        BORDER_HI
    } else {
        BORDER
    };
    p.rect_filled(export_rect, 5.0, export_fill);
    p.rect_stroke(
        export_rect,
        5.0,
        Stroke::new(
            if export_resp.has_focus() { 1.5 } else { 1.0 },
            export_stroke,
        ),
        StrokeKind::Inside,
    );
    p.text(
        export_rect.center(),
        Align2::CENTER_CENTER,
        "Export .zip",
        body(13.0),
        match source_avail {
            SourceAvailability::Available => INK,
            SourceAvailability::Checking => INK2,
            SourceAvailability::Missing => MUTED,
        },
    );
    let export_tip = match source_avail {
        SourceAvailability::Available => {
            "Export this match as a .zip (contains raw combat logs with real character names, realm names, and player IDs — intended for private tickets only)"
        }
        SourceAvailability::Checking => {
            "Checking whether the original combat log is still in your WoW Logs folder…"
        }
        SourceAvailability::Missing => {
            "Original combat log file is no longer in your WoW Logs folder"
        }
    };
    if export_resp.on_hover_text(export_tip).clicked() {
        app.export_match(Arc::clone(m), ui.ctx().clone());
    }

    // Round switcher on the right: six slots for a Shuffle, sitting 12px left of Export .zip.
    let mut right = rect.right() - 24.0 - (export_w + 12.0);
    if shuffle {
        let narrow = rect.width() < 1300.0;
        let (w, gap) = if narrow { (58.0, 4.0) } else { (66.0, 9.0) };
        right -= 6.0 * w + 5.0 * gap;
        for i in 0..6 {
            let slot =
                Rect::from_min_size(pos2(right + i as f32 * (w + gap), y - 13.0), vec2(w, 26.0));
            let Some(round) = m.rounds.get(i) else {
                p.rect_stroke(slot, 5.0, Stroke::new(1.0, BORDER), StrokeKind::Inside);
                p.text(
                    slot.center(),
                    Align2::CENTER_CENTER,
                    format!("R{} –", i + 1),
                    mono(11.5),
                    MUTED,
                );
                ui.interact(slot, ui.scope_id().with(("round", i)), Sense::hover())
                    .on_hover_text("Not recorded");
                continue;
            };
            let o = round_outcome(round);
            let (fg, bg, edge) = outcome_colors(o);
            let word = match o {
                Outcome::Win => "WIN",
                Outcome::Loss => "LOSS",
                Outcome::Draw => "DRAW",
                Outcome::Unknown => "?",
            };
            let on = app.round == i;
            pill(
                &p,
                slot,
                &format!("R{} {word}", i + 1),
                monob(12.0),
                fg,
                if on { ORANGE_BG } else { bg },
                if on { ORANGE_HI } else { edge },
            );
            if ui
                .interact(slot, ui.scope_id().with(("round", i)), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                app.set_round(i);
            }
        }
    }

    // Lobby score, then the map and when it was.
    let mut x = pill_r.right() + 14.0;
    if shuffle {
        let (w, l) = round_counts(m);
        let color = match m.result {
            Outcome::Win if m.complete => WIN,
            Outcome::Loss if m.complete => LOSS,
            _ => INK,
        };
        let g = text_fit(
            &p,
            pos2(x, y),
            Align2::LEFT_CENTER,
            &format!("{w}–{l}"),
            monob(16.0),
            color,
            80.0,
        );
        ui.interact(g, ui.scope_id().with("lobby"), Sense::hover())
            .on_hover_text(if m.complete {
                "Lobby result: rounds won and lost"
            } else {
                "Lobby so far: rounds won and lost in the rounds logged"
            });
        x = g.right() + 14.0;
    }
    let name = text_fit(
        &p,
        pos2(x, y),
        Align2::LEFT_CENTER,
        &m.map,
        semi(15.0),
        INK,
        right - x - 12.0,
    );
    let (day, _, time) = date_parts(&r.date);
    let meta = format!(
        "{} · {day} {time} · {}",
        bracket_name(&m.bracket),
        clock(r.duration_ms)
    );
    let room = right - name.right() - 26.0;
    if room > 80.0 {
        text_fit(
            &p,
            pos2(name.right() + 14.0, y),
            Align2::LEFT_CENTER,
            &meta,
            mono(12.0),
            INK2,
            room,
        );
    }
}

fn partial_strip(app: &mut App, ui: &mut Ui, rect: Rect, m: &Match) {
    let p = ui.painter().clone();
    p.rect_filled(rect, 0.0, SURFACE);
    p.hline(
        rect.x_range(),
        rect.bottom() - 0.5,
        Stroke::new(1.0, BORDER),
    );
    let close = Rect::from_min_size(
        pos2(rect.right() - 86.0, rect.top() + 3.0),
        vec2(62.0, 22.0),
    );
    let partial_msg = if shuffle_all_recorded(m) {
        let undecided = m
            .rounds
            .iter()
            .filter(|r| !matches!(r.result, Outcome::Win | Outcome::Loss))
            .count();
        let rword = if undecided == 1 { "round" } else { "rounds" };
        format!(
            "All 6 rounds recorded, but {undecided} {rword} ended without a death, so there is no lobby result."
        )
    } else if app.logger.status == crate::logger_addon::AddonStatus::NotInstalled {
        format!(
            "{} of 6 rounds logged, so there is no lobby result. Complete 6-round lobbies record automatically once NemPvPLogger is active.",
            m.rounds.len()
        )
    } else {
        format!(
            "{} of 6 rounds logged, so there is no lobby result. Check your combat logger or Settings if rounds were missed.",
            m.rounds.len()
        )
    };
    text_fit(
        &p,
        pos2(rect.left() + 24.0, rect.center().y),
        Align2::LEFT_CENTER,
        &partial_msg,
        body(12.5),
        GOLD,
        close.left() - rect.left() - 36.0,
    );
    let resp = ui
        .interact(close, ui.scope_id().with("dismiss"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.has_focus() {
        p.rect_stroke(close, 4.0, Stroke::new(1.5, ORANGE_HI), StrokeKind::Inside);
    }
    p.text(
        close.center(),
        Align2::CENTER_CENTER,
        "Dismiss",
        body(12.0),
        if resp.hovered() || resp.has_focus() {
            INK
        } else {
            INK2
        },
    );
    if resp.clicked() {
        app.strip_closed = Some(m.id.clone());
    }
}

// ---------------------------------------------------------------- left feed

#[allow(clippy::too_many_arguments)]
fn feed(
    app: &mut App,
    ui: &mut Ui,
    rect: Rect,
    r: &Round,
    active_mistakes: &[Mistake],
    visible_feed: &[Mistake],
    dismissed_count: usize,
    hidden_by_impact: usize,
    dismissed_hidden_by_impact: usize,
    on: Option<&str>,
    now: f64,
) {
    let p = ui.painter().clone();
    p.rect_filled(rect, 0.0, RAIL);
    p.vline(rect.right(), rect.y_range(), Stroke::new(1.0, BORDER));
    let own = active_mistakes.iter().filter(|m| m.who.is_none()).count();
    let deaths = usize::from(r.death.is_some());
    let tabs = [
        (ReviewTab::Mistakes, "Mistakes", Some(own)),
        (ReviewTab::Deaths, "Deaths", Some(deaths)),
        (ReviewTab::Cooldowns, "Cooldowns", None),
        (ReviewTab::Events, "Events", None),
    ];
    let mut x = rect.left() + 12.0;
    let gap = if rect.width() < 330.0 { 8.0 } else { 14.0 };
    for (i, (tab, name, n)) in tabs.into_iter().enumerate() {
        let on = app.tab == tab;
        let g = p.layout_no_wrap(name.into(), semi(13.0), if on { INK } else { MUTED });
        let badge = n.map(|n| {
            let color = match (tab, n) {
                (ReviewTab::Deaths, 1..) => LOSS,
                (ReviewTab::Mistakes, 1..) => ORANGE_HI,
                _ => MUTED,
            };
            p.layout_no_wrap(n.to_string(), monob(12.0), color)
        });
        let w = g.size().x + badge.as_ref().map_or(0.0, |b| b.size().x + 6.0) + 8.0;
        let r_tab = Rect::from_min_size(pos2(x, rect.top()), vec2(w, 42.0));
        let y = r_tab.center().y;
        let gw = g.size().x;
        p.galley(pos2(x + 4.0, y - g.size().y / 2.0), g, INK);
        if let Some(b) = badge {
            p.galley(pos2(x + gw + 10.0, y - b.size().y / 2.0), b, INK);
        }
        if on {
            p.rect_filled(
                Rect::from_min_size(pos2(x, r_tab.bottom() - 2.0), vec2(w, 2.0)),
                0.0,
                ORANGE,
            );
        }
        if ui
            .interact(r_tab, ui.scope_id().with(("feed-tab", i)), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
        {
            app.tab = tab;
        }
        x += w + gap;
    }
    p.hline(rect.x_range(), rect.top() + 42.0, Stroke::new(1.0, BORDER));

    // The note takes a third line in the narrow feed.
    let footer_h = if rect.width() < 330.0 { 74.0 } else { 58.0 };
    let foot = Rect::from_min_max(pos2(rect.left(), rect.bottom() - footer_h), rect.max);
    p.hline(rect.x_range(), foot.top(), Stroke::new(1.0, BORDER));
    at(ui, foot.shrink2(vec2(16.0, 9.0)), |ui| {
        wrapped(
            ui,
            "From your local combat log. Click a mistake or marker to inspect that second. Cooldown times are estimates.",
            body(12.0),
            MUTED,
        );
    });

    let area = Rect::from_min_max(
        pos2(rect.left() + 14.0, rect.top() + 52.0),
        pos2(rect.right() - 8.0, foot.top() - 4.0),
    );
    at(ui, area, |ui| {
        egui::ScrollArea::vertical()
            .id_salt(("feed", &r.id, app.tab as u8))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_width(area.width() - 8.0);
                ui.spacing_mut().item_spacing.y = 10.0;
                match app.tab {
                    ReviewTab::Mistakes => {
                        use crate::paths::ImpactFilter;
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 5.0;
                            ui.spacing_mut().item_spacing.y = 5.0;
                            if chip(ui, "All", app.review_impact_filter == ImpactFilter::All) {
                                app.set_review_impact_filter(ImpactFilter::All);
                            }
                            if chip(
                                ui,
                                "Critical + High",
                                app.review_impact_filter == ImpactFilter::CriticalHigh,
                            ) {
                                app.set_review_impact_filter(ImpactFilter::CriticalHigh);
                            }
                            lobby_toggle(app, ui, r);
                            if dismissed_count > 0
                                && chip(
                                    ui,
                                    &format!("Show dismissed ({dismissed_count})"),
                                    app.show_dismissed,
                                )
                            {
                                app.show_dismissed = !app.show_dismissed;
                                if app.show_dismissed && dismissed_hidden_by_impact > 0 {
                                    app.set_review_impact_filter(ImpactFilter::All);
                                }
                            }
                        });
                        if app.review_impact_filter == ImpactFilter::CriticalHigh
                            && hidden_by_impact > 0
                            && !visible_feed.is_empty()
                        {
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                ui.label(
                                    RichText::new(format!(
                                        "Showing Critical + High ({hidden_by_impact} Opportunity hidden ·"
                                    ))
                                    .font(body(12.0))
                                    .color(MUTED),
                                );
                                if ui
                                    .link(RichText::new("Show all").font(semi(12.0)).color(ORANGE_HI))
                                    .clicked()
                                {
                                    app.set_review_impact_filter(ImpactFilter::All);
                                }
                                ui.label(RichText::new(")").font(body(12.0)).color(MUTED));
                            });
                        }
                        if visible_feed.is_empty() {
                            if r.bracket.is_bg() {
                                wrapped(
                                    ui,
                                    "Battleground auto-log only. Arena coaching rules do not run on Battleground rounds.",
                                    body(13.5),
                                    INK2,
                                );
                            } else if let Some(build) = unverified_build(r) {
                                wrapped(
                                    ui,
                                    &format!(
                                        "Analysis unavailable for build {build}. Coaching pauses until this patch's spell tables are verified — check for an app update or export a match .zip for review."
                                    ),
                                    body(13.5),
                                    GOLD,
                                );
                            } else if hidden_by_impact > 0 {
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    ui.label(
                                        RichText::new(format!(
                                            "No Critical or High mistakes ({hidden_by_impact} Opportunity hidden ·"
                                        ))
                                        .font(body(13.5))
                                        .color(INK2),
                                    );
                                    if ui
                                        .link(
                                            RichText::new("Show all")
                                                .font(semi(13.5))
                                                .color(ORANGE_HI),
                                        )
                                        .clicked()
                                    {
                                        app.set_review_impact_filter(ImpactFilter::All);
                                    }
                                    ui.label(RichText::new(").").font(body(13.5)).color(INK2));
                                });
                            } else if dismissed_count > 0 {
                                if app.show_dismissed && dismissed_hidden_by_impact > 0 {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing.x = 4.0;
                                        ui.label(
                                            RichText::new(format!(
                                                "No Critical or High mistakes ({dismissed_hidden_by_impact} dismissed Opportunity hidden ·"
                                            ))
                                            .font(body(13.5))
                                            .color(INK2),
                                        );
                                        if ui
                                            .link(
                                                RichText::new("Show all")
                                                    .font(semi(13.5))
                                                    .color(ORANGE_HI),
                                            )
                                            .clicked()
                                        {
                                            app.set_review_impact_filter(ImpactFilter::All);
                                        }
                                        ui.label(RichText::new(").").font(body(13.5)).color(INK2));
                                    });
                                } else {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing.x = 4.0;
                                        ui.label(
                                            RichText::new(format!(
                                                "All mistakes in this round are dismissed ({dismissed_count} dismissed ·"
                                            ))
                                            .font(body(13.5))
                                            .color(INK2),
                                        );
                                        if ui
                                            .link(
                                                RichText::new("Show dismissed")
                                                    .font(semi(13.5))
                                                    .color(ORANGE_HI),
                                            )
                                            .clicked()
                                        {
                                            app.show_dismissed = true;
                                            if dismissed_hidden_by_impact > 0 {
                                                app.set_review_impact_filter(ImpactFilter::All);
                                            }
                                        }
                                        ui.label(RichText::new(").").font(body(13.5)).color(INK2));
                                    });
                                }
                            } else if !app.muted_rules.is_empty()
                                && !engine::round_mistakes(r, false).is_empty()
                            {
                                wrapped(
                                    ui,
                                    "No mistakes shown with your current Coaching rules settings.",
                                    body(13.5),
                                    INK2,
                                );
                            } else {
                                wrapped(ui, "Clean round. No mistakes flagged.", body(14.0), WIN);
                            }
                        }
                        for m in visible_feed {
                            card_for(app, ui, m, on, now);
                        }
                    }
                    ReviewTab::Deaths => deaths_tab(app, ui, r, active_mistakes, on, now),
                    ReviewTab::Cooldowns => cooldowns_tab(app, ui, r),
                    ReviewTab::Events => events_tab(app, ui, r, now),
                }
            });
    });
}

/// Only offered when someone else in the lobby has an unmuted death finding.
fn lobby_toggle(app: &mut App, ui: &mut Ui, r: &Round) {
    let filter = app.mistake_filter();
    let others = engine::round_mistakes_filtered(r, true, &filter)
        .into_iter()
        .filter(|m| m.actor.is_some())
        .count();
    if others > 0 && chip(ui, &format!("Whole lobby ({others} more)"), app.lobby) {
        app.lobby = !app.lobby;
    }
}

fn card_for(app: &mut App, ui: &mut Ui, m: &Mistake, on_key: Option<&str>, now: f64) {
    let on = on_key == Some(m.key().as_str());
    let fill = if on {
        SURFACE2
    } else if m.dismissed {
        WELL
    } else {
        SURFACE
    };
    let text_color = if m.dismissed { MUTED } else { INK };
    let resp = egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, if on { ORANGE } else { BORDER }))
        .corner_radius(7)
        .inner_margin(Margin::symmetric(14, 11))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.horizontal(|ui| {
                let cat_color = if m.dismissed { MUTED } else { m.cat.color() };
                ui.label(
                    RichText::new(m.cat.label())
                        .font(semi(12.0))
                        .color(cat_color),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(clock(m.at_ms))
                            .font(monob(12.0))
                            .color(if m.dismissed { MUTED } else { INK2 }),
                    );
                });
            });
            ui.vertical(|ui| {
                if let Some(who) = &m.who {
                    ui.label(RichText::new(who).font(body(12.0)).color(MUTED));
                }
                if let Some(target) = &m.target {
                    ui.label(
                        RichText::new(format!("Target: {target}"))
                            .font(body(12.0))
                            .color(if m.dismissed { MUTED } else { INK2 }),
                    );
                }
                wrapped(ui, &m.text, semi(13.5), text_color);
            });
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                ui.spacing_mut().item_spacing.y = 4.0;
                let c = if m.dismissed { MUTED } else { m.impact.color() };
                label_pill(
                    ui,
                    m.impact.label(),
                    c,
                    c.gamma_multiply(0.14),
                    c.gamma_multiply(0.14),
                );
                if m.confidence.eq_ignore_ascii_case("low") {
                    label_pill(ui, "LOW CONFIDENCE", GOLD, NEUTRAL_BG, BORDER_HI);
                }
                if m.dismissed {
                    label_pill(ui, "DISMISSED", MUTED, NEUTRAL_BG, BORDER);
                }
            });
        })
        .response;
    let bar = Rect::from_min_size(
        pos2(resp.rect.left() + 1.0, resp.rect.top() + 5.0),
        vec2(3.0, (resp.rect.height() - 10.0).max(0.0)),
    );
    ui.painter().rect_filled(
        bar,
        1.5,
        if on {
            ORANGE
        } else if m.dismissed {
            BORDER_HI
        } else {
            m.cat.color().gamma_multiply(0.5)
        },
    );
    let click = ui.interact(
        resp.rect,
        ui.scope_id().with(("card", m.key())),
        Sense::click(),
    );
    if click.has_focus() {
        ui.painter().rect_stroke(
            resp.rect,
            7.0,
            Stroke::new(1.5, ORANGE_HI),
            StrokeKind::Inside,
        );
    }
    if click
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
    {
        app.pick_finding(app.round, m, now);
        if app.replays.is_mpv_connected() {
            app.launch_or_seek_replay_at(m.at_ms, true, false, now);
        }
    }
}

fn format_sync_offset(ms: i32) -> String {
    let s = f64::from(ms) / 1_000.0;
    if ms > 0 {
        format!("+{s:.1} s")
    } else if ms < 0 {
        format!("{s:.1} s")
    } else {
        "0.0 s".into()
    }
}

fn replay_strip(
    app: &mut App,
    ui: &mut Ui,
    rect: Rect,
    matched: &MatchedReplay,
    at_ms: u32,
    now: f64,
) {
    let p = ui.painter().clone();
    p.rect_filled(rect, 0.0, RAIL);
    p.hline(
        rect.x_range(),
        rect.bottom() - 0.5,
        Stroke::new(1.0, BORDER),
    );

    let coverage = matched
        .round_coverage
        .get(app.round)
        .copied()
        .unwrap_or(RoundReplayCoverage::OutsideRecording);
    let file_name = matched
        .replay
        .video_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| matched.replay.video_path.to_string_lossy().into_owned());
    let resolved = app.replays.cached_backend().cloned();
    let mpv_connected = app.replays.is_mpv_connected();
    let mpv_paused = app.replays.live_video_state().is_some_and(|s| s.paused);
    let is_os_default = matches!(
        resolved,
        Some(Ok(replay_bridge::ResolvedBackend::OsDefault))
    ) || app.replay_player == ReplayPlayerKind::OsDefault;
    let offset_ms = app.replay_offset_for_stem(&matched.replay.stem_key);
    let lead_in_secs = app.replay_lead_in_secs;

    let mut watch_clicked = false;
    let mut toggle_pause_clicked = false;
    let mut nudge_delta: Option<i32> = None;
    let mut copy_ms: Option<u64> = None;
    let mut open_folder_clicked = false;

    let inner = Rect::from_min_max(
        pos2(rect.left() + 24.0, rect.top() + 3.0),
        pos2(rect.right() - 24.0, rect.bottom() - 3.0),
    );
    at(ui, inner, |ui| {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 7.0;
            match coverage {
                RoundReplayCoverage::Covered { round_base_ms } => {
                    let target_ms = engine::local_replays::forward_seek_ms(
                        round_base_ms,
                        at_ms,
                        offset_ms,
                        lead_in_secs,
                        true,
                        matched.replay.duration_s,
                    );
                    let watch_btn = egui::Button::new(
                        RichText::new("Watch moment")
                            .font(semi(12.0))
                            .color(ORANGE_HI),
                    )
                    .fill(ORANGE_BG)
                    .stroke(Stroke::new(1.0, ORANGE.gamma_multiply(0.75)))
                    .corner_radius(4);
                    if ui
                        .add_sized(vec2(0.0, 24.0), watch_btn)
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text("Open or seek local replay at this moment (hotkey: V)")
                        .clicked()
                    {
                        watch_clicked = true;
                    }

                    if mpv_connected {
                        let pp_label = if mpv_paused { "Play" } else { "Pause" };
                        let pp_btn =
                            egui::Button::new(RichText::new(pp_label).font(semi(11.5)).color(INK))
                                .fill(SURFACE2)
                                .stroke(Stroke::new(1.0, INFO.gamma_multiply(0.6)))
                                .corner_radius(4);
                        if ui
                            .add_sized(vec2(0.0, 24.0), pp_btn)
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text("Toggle mpv playback (hotkey: Space)")
                            .clicked()
                        {
                            toggle_pause_clicked = true;
                        }
                    }

                    let ts = replay_bridge::format_mm_ss(target_ms);
                    ui.label(RichText::new(ts).font(monob(12.5)).color(INK));
                    if lead_in_secs > 0 {
                        ui.label(
                            RichText::new(format!("(-{lead_in_secs}s lead-in)"))
                                .font(body(11.0))
                                .color(MUTED),
                        );
                    }

                    ui.add_space(4.0);
                    let minus_btn =
                        egui::Button::new(RichText::new("−0.5 s").font(mono(11.0)).color(INK2))
                            .fill(SURFACE)
                            .stroke(Stroke::new(1.0, BORDER))
                            .corner_radius(4);
                    if ui
                        .add_sized(vec2(0.0, 22.0), minus_btn)
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text("Shift replay sync offset earlier by 0.5 s")
                        .clicked()
                    {
                        nudge_delta = Some(-500);
                    }
                    ui.label(
                        RichText::new(format_sync_offset(offset_ms))
                            .font(mono(11.5))
                            .color(if offset_ms != 0 { INFO } else { MUTED }),
                    )
                    .on_hover_text("Saved per-replay sync offset");
                    let plus_btn =
                        egui::Button::new(RichText::new("+0.5 s").font(mono(11.0)).color(INK2))
                            .fill(SURFACE)
                            .stroke(Stroke::new(1.0, BORDER))
                            .corner_radius(4);
                    if ui
                        .add_sized(vec2(0.0, 22.0), plus_btn)
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text("Shift replay sync offset later by 0.5 s")
                        .clicked()
                    {
                        nudge_delta = Some(500);
                    }

                    ui.add_space(4.0);
                    let copy_btn = egui::Button::new(
                        RichText::new("Copy time")
                            .font(semi(11.5))
                            .color(if is_os_default { INK } else { INK2 }),
                    )
                    .fill(if is_os_default { SURFACE2 } else { SURFACE })
                    .stroke(Stroke::new(
                        1.0,
                        if is_os_default { BORDER_HI } else { BORDER },
                    ))
                    .corner_radius(4);
                    if ui
                        .add_sized(vec2(0.0, 22.0), copy_btn)
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text("Copy target video timestamp to clipboard")
                        .clicked()
                    {
                        copy_ms = Some(target_ms);
                    }
                }
                RoundReplayCoverage::OutsideRecording => {
                    let disabled_watch = egui::Button::new(
                        RichText::new("Watch moment").font(semi(12.0)).color(MUTED),
                    )
                    .fill(WELL)
                    .stroke(Stroke::new(1.0, BORDER))
                    .corner_radius(4);
                    ui.add_enabled(false, disabled_watch);

                    let disabled_minus =
                        egui::Button::new(RichText::new("−0.5 s").font(mono(11.0)).color(MUTED))
                            .fill(WELL)
                            .stroke(Stroke::new(1.0, BORDER))
                            .corner_radius(4);
                    ui.add_enabled(false, disabled_minus);
                    let disabled_plus =
                        egui::Button::new(RichText::new("+0.5 s").font(mono(11.0)).color(MUTED))
                            .fill(WELL)
                            .stroke(Stroke::new(1.0, BORDER))
                            .corner_radius(4);
                    ui.add_enabled(false, disabled_plus);

                    ui.label(
                        RichText::new("Round outside recording")
                            .font(semi(12.0))
                            .color(GOLD),
                    )
                    .on_hover_text(format!(
                        "This round's wall-clock start falls outside {file_name}."
                    ));
                }
            }

            let folder_btn =
                egui::Button::new(RichText::new("Open folder").font(body(11.5)).color(INK2))
                    .fill(SURFACE)
                    .stroke(Stroke::new(1.0, BORDER))
                    .corner_radius(4);
            if ui
                .add_sized(vec2(0.0, 22.0), folder_btn)
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(format!("Open folder containing {file_name}"))
                .clicked()
            {
                open_folder_clicked = true;
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (pill_text, fg, bg, border) = match resolved.as_ref() {
                    Some(Ok(replay_bridge::ResolvedBackend::Mpv(_))) if mpv_connected => {
                        ("mpv · Sync", INFO, WELL, INFO.gamma_multiply(0.65))
                    }
                    Some(Ok(b)) => (b.pill_label(), INK2, SURFACE, BORDER_HI),
                    Some(Err(_)) => ("Player unavailable", GOLD, NEUTRAL_BG, BORDER_HI),
                    None => (app.replay_player.label(), MUTED, SURFACE, BORDER),
                };
                let g = ui
                    .painter()
                    .layout_no_wrap(pill_text.into(), semi(11.5), fg);
                let pw = g.size().x + 16.0;
                let (pr, presp) = ui.allocate_exact_size(vec2(pw, 22.0), Sense::hover());
                pill(ui.painter(), pr, pill_text, semi(11.5), fg, bg, border);
                presp.on_hover_text(format!("Matched replay: {file_name}"));
            });
        });
    });

    if watch_clicked {
        app.launch_or_seek_replay_at(at_ms, true, false, now);
    } else if toggle_pause_clicked {
        app.toggle_replay_pause();
    } else if let Some(delta) = nudge_delta {
        app.nudge_replay_offset(delta, now);
    } else if let Some(ms) = copy_ms {
        app.copy_replay_timestamp(ui.ctx(), ms, now);
    } else if open_folder_clicked && let Some(parent) = matched.replay.video_path.parent() {
        crate::paths::open_folder(parent);
    }
}

fn section(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(semi(12.0)).color(MUTED));
}

fn deaths_tab(
    app: &mut App,
    ui: &mut Ui,
    r: &Round,
    mistakes: &[Mistake],
    on: Option<&str>,
    now: f64,
) {
    lobby_toggle(app, ui, r);
    for m in mistakes.iter().filter(|m| {
        matches!(
            m.rule.as_deref(),
            Some("death.d1" | "death.d2" | "death.d3" | "trk.held")
        )
    }) {
        card_for(app, ui, m, on, now);
    }
    let Some(d) = &r.death else {
        wrapped(ui, "You did not die in this round.", body(14.0), INK2);
        return;
    };
    card(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        if ui
            .link(
                RichText::new(format!("You died at {}", clock(d.at_ms)))
                    .font(semi(14.0))
                    .color(LOSS),
            )
            .clicked()
        {
            app.set_focus(app.round, d.at_ms, now);
            if app.replays.is_mpv_connected() {
                app.launch_or_seek_replay_at(d.at_ms, true, false, now);
            }
        }
        ui.label(
            RichText::new("Damage in the last 5 s, overkill removed, absorbs excluded")
                .font(body(12.0))
                .color(MUTED),
        );
        let mut rows: Vec<(&String, u64)> = d
            .damage
            .iter()
            .map(|(k, v)| (k, v.saturating_sub(*d.overkill.get(k).unwrap_or(&0))))
            .collect();
        rows.sort_by_key(|x| std::cmp::Reverse(x.1));
        for (k, v) in rows.iter().take(8) {
            let (rect, resp) =
                ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
            let p = ui.painter();
            let n = p.text(
                pos2(rect.right(), rect.center().y),
                Align2::RIGHT_CENTER,
                fmt_k(*v),
                monob(12.5),
                INK,
            );
            text_fit(
                p,
                pos2(rect.left(), rect.center().y),
                Align2::LEFT_CENTER,
                k,
                body(12.5),
                class_color(&class_of_source(k)),
                n.left() - rect.left() - 8.0,
            );
            resp.on_hover_text(k.as_str());
        }
        if !d.control.is_empty() {
            wrapped(
                ui,
                &format!("Controlled by: {}", d.control.join(", ")),
                body(12.5),
                INK2,
            );
        }
        if !d.estimated_ready.is_empty() {
            wrapped(
                ui,
                &format!(
                    "Estimated ready and not used: {}. An estimate, not a counted mistake.",
                    d.estimated_ready.join(", ")
                ),
                body(12.5),
                GOLD,
            );
        }
    });
}

fn cooldowns_tab(app: &mut App, ui: &mut Ui, r: &Round) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        for (key, name) in [
            ("all", "All"),
            ("offense", "Offense"),
            ("control", "Control"),
            ("defense", "Defense"),
        ] {
            let n = r
                .cooldowns
                .iter()
                .filter(|c| key == "all" || c.category == key)
                .count();
            if chip(ui, &format!("{name} {n}"), app.cd_filter == key) {
                app.cd_filter = key;
            }
        }
    });
    let filter = app.mistake_filter();
    let unused_spells: std::collections::BTreeSet<String> =
        engine::round_mistakes_filtered(r, false, &filter)
            .into_iter()
            .filter(|m| m.rule_slug == "cd.unused")
            .filter_map(|m| m.spell)
            .collect();
    let flagged = |spell: &str| unused_spells.contains(spell);
    let mut rows: Vec<_> = r
        .cooldowns
        .iter()
        .filter(|c| app.cd_filter == "all" || c.category == app.cd_filter)
        .collect();
    let late = |c: &str| matches!(c, "defense" | "mobility" | "trinket");
    // Abilities that are normally fine to leave unused form their own group at the end.
    rows.sort_by_key(|c| {
        (
            c.situational,
            !flagged(&c.spell),
            late(&c.category),
            std::cmp::Reverse(c.ready_unused_ms.unwrap_or(0)),
            c.spell.clone(),
        )
    });
    ui.spacing_mut().item_spacing.y = 0.0;
    let line = |ui: &mut Ui, name: &str, uses: &str, ready: &str, color, tip: Option<String>| {
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
        let p = ui.painter();
        let y = rect.center().y;
        p.hline(
            rect.x_range(),
            rect.bottom() - 0.5,
            Stroke::new(1.0, ROW_LINE),
        );
        text_fit(
            p,
            pos2(rect.left() + 2.0, y),
            Align2::LEFT_CENTER,
            name,
            semi(13.0),
            color,
            rect.width() - 120.0,
        );
        p.text(
            pos2(rect.right() - 80.0, y),
            Align2::RIGHT_CENTER,
            uses,
            mono(12.0),
            color,
        );
        p.text(
            pos2(rect.right() - 4.0, y),
            Align2::RIGHT_CENTER,
            ready,
            mono(12.0),
            color,
        );
        if let Some(t) = tip {
            resp.on_hover_text(t);
        }
    };
    line(ui, "ABILITY", "USES", "UNUSED", MUTED, None);
    let first_situational = rows.iter().position(|c| c.situational);
    for (i, c) in rows.iter().enumerate() {
        if first_situational == Some(i) {
            ui.add_space(10.0);
            section(ui, "SITUATIONAL · fine to leave unused");
        }
        let color = if c.situational {
            INK2
        } else if flagged(&c.spell) {
            ORANGE_HI
        } else {
            INK
        };
        let ready = c.ready_unused_ms.map_or("–".into(), secs);
        let tip = format!(
            "{} · {}\nUses {}. Longest stretch without it {}.\nEstimated ready but unused: {ready} of {} ({} confidence).",
            c.spell,
            c.category,
            c.uses,
            secs(c.longest_unused_ms),
            secs(r.active_ms),
            c.confidence.to_lowercase()
        );
        line(ui, &c.spell, &c.uses.to_string(), &ready, color, Some(tip));
    }
    if rows.is_empty() {
        wrapped(
            ui,
            "No cooldowns of this kind for this spec.",
            body(13.5),
            INK2,
        );
    }
}

fn event_line(ui: &mut Ui, at_ms: u32, text: &str, color: egui::Color32, tip: &str) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(rect, 3.0, SURFACE2);
    }
    let y = rect.center().y;
    p.text(
        pos2(rect.left() + 4.0, y),
        Align2::LEFT_CENTER,
        clock(at_ms),
        monob(12.0),
        color,
    );
    text_fit(
        p,
        pos2(rect.left() + 46.0, y),
        Align2::LEFT_CENTER,
        text,
        body(12.5),
        INK,
        rect.width() - 50.0,
    );
    resp.on_hover_text(tip)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

fn events_tab(app: &mut App, ui: &mut Ui, r: &Round, now: f64) {
    ui.spacing_mut().item_spacing.y = 1.0;
    let mut go = None;
    let landed = r.kicks.iter().filter(|k| k.landed).count();
    section(ui, &format!("KICKS · {landed} of {} landed", r.kicks.len()));
    for k in &r.kicks {
        let (text, color) = if k.landed {
            (format!("Interrupted {}", kicked_spell(k)), WIN)
        } else {
            (kick_short(k), ORANGE_HI)
        };
        let tip = format!(
            "{} on {}\n{}",
            k.spell,
            short_label(&k.target),
            k.display_reason()
        );
        if event_line(ui, k.at_ms, &text, color, &tip) {
            go = Some(k.at_ms);
        }
    }
    ui.add_space(8.0);
    section(
        ui,
        &format!("CROWD CONTROL TAKEN · {}", secs1(r.control_ms)),
    );
    for c in &r.control {
        let text = format!(
            "{} · {} · {}",
            c.spell,
            c.caster_class,
            secs1(c.duration_ms)
        );
        if event_line(ui, c.at_ms, &text, class_color(&c.caster_class), &text) {
            go = Some(c.at_ms);
        }
    }
    ui.add_space(8.0);
    section(ui, "MEDALLION");
    if r.trinkets.is_empty() {
        wrapped(ui, "Not used.", body(12.5), INK2);
    }
    for t in &r.trinkets {
        let text = if t.removed.is_empty() {
            "Used".to_string()
        } else {
            format!("Cleared {}", t.removed.join(", "))
        };
        if event_line(ui, t.at_ms, &text, GOLD, &text) {
            go = Some(t.at_ms);
        }
    }
    if !r.possible.is_empty() {
        ui.add_space(8.0);
        section(ui, "POSSIBLE KICKS · line of sight unknown");
        for k in &r.possible {
            let text = format!("{} from {}", k.spell, short_label(&k.enemy));
            let tip = format!(
                "{} confidence, {:.0} yd. {}",
                k.confidence, k.distance_yd, k.note
            );
            if event_line(ui, k.at_ms, &text, MUTED, &tip) {
                go = Some(k.at_ms);
            }
        }
    }
    if let Some(at) = go {
        app.set_focus(app.round, at, now);
        if app.replays.is_mpv_connected() {
            app.launch_or_seek_replay_at(at, true, false, now);
        }
    }
}

// ---------------------------------------------------------------- right stage

#[allow(clippy::too_many_arguments)]
fn stage(
    app: &mut App,
    ui: &mut Ui,
    main: Rect,
    r: &Round,
    active_mistakes: &[Mistake],
    selected: Option<&Mistake>,
    on: Option<&str>,
    at_ms: u32,
    now: f64,
) {
    let compact = main.height() < 560.0;
    let gap = if compact { 10.0 } else { 12.0 };
    // Preserve >= 260 px for verdict_strip + arena_card + casts_card at 1180x720 (DN4 / MT-N4).
    let max_timeline_h = (main.height() - 260.0 - gap).max(150.0);
    let timeline_h = if app.timeline_expanded {
        (main.height() * 0.46)
            .clamp(260.0, 340.0)
            .min(max_timeline_h)
    } else {
        (main.height() * 0.30)
            .clamp(168.0, 224.0)
            .min(max_timeline_h)
    };
    let timeline = Rect::from_min_size(main.min, vec2(main.width(), timeline_h));
    let t = app.timelines(r);
    let snapshot = match &t {
        TimelineState::Ready(Ok(snap)) => Some(snap.as_ref()),
        _ => None,
    };
    let ri = app.round;
    let filter = app.mistake_filter();
    let engine_mistakes: Vec<engine::RoundMistake> =
        engine::round_mistakes_filtered(r, app.lobby, &filter)
            .into_iter()
            .filter(|m| {
                app.review_impact_filter == crate::paths::ImpactFilter::All
                    || m.impact != engine::MistakeImpact::Opportunity
            })
            .collect();
    card_in(ui, timeline, true, |ui| {
        crate::timeline::show(
            app,
            ui,
            r,
            ri,
            active_mistakes,
            &engine_mistakes,
            on,
            at_ms,
            now,
            snapshot,
            &[],
        );
    });
    let has_target = selected.and_then(|m| m.target.as_deref()).is_some();
    let long_tip = selected.is_some_and(|m| m.tip.len() > 95);
    let verdict_h = match (compact, has_target, long_tip) {
        (_, true, true) => 124.0,
        (_, true, false) => 106.0,
        (true, false, true) => 104.0,
        (true, false, false) => 84.0,
        (false, false, true) => 108.0,
        (false, false, false) => 88.0,
    };
    let verdict = Rect::from_min_size(
        pos2(main.left(), timeline.bottom() + gap),
        vec2(main.width(), verdict_h),
    );
    verdict_strip(app, ui, verdict, &r.id, selected, at_ms, now);
    let top = verdict.bottom() + gap;
    let half = (main.width() - 16.0) / 2.0;
    let left = Rect::from_min_max(
        pos2(main.left(), top),
        pos2(main.left() + half, main.bottom()),
    );
    let right = Rect::from_min_max(pos2(left.right() + 16.0, top), main.max);
    card_in(ui, left, false, |ui| arena_card(ui, &t, at_ms));
    card_in(ui, right, false, |ui| {
        casts_card(app, ui, &t, r, selected, at_ms)
    });
}

fn verdict_strip(
    app: &mut App,
    ui: &mut Ui,
    rect: Rect,
    round_id: &str,
    selected: Option<&Mistake>,
    at_ms: u32,
    now: f64,
) {
    let p = ui.painter().clone();
    p.rect_filled(rect, 7.0, SURFACE);
    p.rect_stroke(rect, 7.0, Stroke::new(1.0, BORDER), StrokeKind::Inside);
    p.rect_filled(
        Rect::from_min_size(
            pos2(rect.left() + 1.0, rect.top() + 5.0),
            vec2(3.5, (rect.height() - 10.0).max(0.0)),
        ),
        1.5,
        ORANGE,
    );
    let clock_box = Rect::from_min_size(
        pos2(rect.right() - 100.0, rect.center().y - 22.0),
        vec2(80.0, 44.0),
    );
    p.rect_filled(clock_box, 6.0, WELL);
    p.rect_stroke(
        clock_box,
        6.0,
        Stroke::new(1.0, BORDER_HI),
        StrokeKind::Inside,
    );
    p.text(
        clock_box.center(),
        Align2::CENTER_CENTER,
        clock(at_ms),
        monob(20.0),
        INK,
    );

    // R27: Fair / Not fair calibration controls for owner findings.
    let mut text_right = clock_box.left() - 16.0;
    if let Some(m) = selected
        && m.who.is_none()
        && rect.width() >= 480.0
    {
        use crate::paths::CalibrationVerdict;
        let current = app.calibration.verdict_for_mistake(round_id, m);
        let btn_h = 24.0;
        let not_fair_w = 66.0;
        let fair_w = 46.0;
        let gap = 6.0;
        let not_fair_rect = Rect::from_min_size(
            pos2(
                clock_box.left() - 14.0 - not_fair_w,
                rect.center().y - btn_h / 2.0,
            ),
            vec2(not_fair_w, btn_h),
        );
        let fair_rect = Rect::from_min_size(
            pos2(
                not_fair_rect.left() - gap - fair_w,
                rect.center().y - btn_h / 2.0,
            ),
            vec2(fair_w, btn_h),
        );
        text_right = fair_rect.left() - 14.0;

        let draw_btn = |ui: &mut Ui,
                        r: Rect,
                        id_salt: &str,
                        label: &str,
                        active: bool,
                        fg_on: egui::Color32,
                        bg_on: egui::Color32,
                        bd_on: egui::Color32,
                        tip: &str|
         -> bool {
            let resp = ui
                .interact(
                    r,
                    ui.scope_id().with((id_salt, round_id, m.at_ms, &m.text)),
                    Sense::click(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(tip);
            let fill = if active {
                bg_on
            } else if resp.hovered() {
                SURFACE2
            } else {
                WELL
            };
            let stroke = if active {
                bd_on
            } else if resp.hovered() {
                BORDER_HI
            } else {
                BORDER
            };
            let fg = if active { fg_on } else { INK2 };
            p.rect_filled(r, 4.0, fill);
            p.rect_stroke(r, 4.0, Stroke::new(1.0, stroke), StrokeKind::Inside);
            p.text(r.center(), Align2::CENTER_CENTER, label, semi(11.5), fg);
            resp.clicked()
        };

        if draw_btn(
            ui,
            fair_rect,
            "cal-fair",
            "Fair",
            current == Some(CalibrationVerdict::Fair),
            WIN,
            WIN_BG,
            WIN_BORDER,
            "Mark this mistake as fair for local rule calibration",
        ) {
            app.toggle_calibration(round_id, m, CalibrationVerdict::Fair, now);
        }
        if draw_btn(
            ui,
            not_fair_rect,
            "cal-not-fair",
            "Not fair",
            current == Some(CalibrationVerdict::NotFair),
            LOSS,
            LOSS_BG,
            LOSS_BORDER,
            "Mark this mistake as not fair to dismiss it locally",
        ) {
            app.toggle_calibration(round_id, m, CalibrationVerdict::NotFair, now);
        }
    }

    let inner = Rect::from_min_max(
        pos2(rect.left() + 24.0, rect.top() + 4.0),
        pos2(text_right.max(rect.left() + 80.0), rect.bottom() - 4.0),
    );
    let text = selected.map_or("No mistake at this second.".to_string(), |m| m.text.clone());
    let target_line = selected
        .and_then(|m| m.target.as_deref())
        .map(|t| format!("Target: {t}"));
    let tip = selected.map(|m| m.tip.clone()).filter(|t| !t.is_empty());
    let is_dismissed = selected.is_some_and(|m| m.dismissed);
    let mut head = egui::text::LayoutJob::simple(text.clone(), display(16.0), INK, inner.width());
    head.wrap.max_rows = 2;
    let head = p.layout_job(head);
    let target_galley = target_line.as_ref().map(|tl| {
        let mut j = egui::text::LayoutJob::simple(tl.clone(), semi(12.0), INK2, inner.width());
        j.wrap.max_rows = 1;
        p.layout_job(j)
    });
    let next = if is_dismissed {
        let mut j = egui::text::LayoutJob::default();
        j.append(
            "DISMISSED  ",
            0.0,
            egui::TextFormat::simple(semi(12.5), GOLD),
        );
        j.append(
            "Dismissed locally — click Not fair again to restore",
            0.0,
            egui::TextFormat::simple(body(13.0), INK2),
        );
        j.wrap.max_width = inner.width();
        j.wrap.max_rows = 2;
        Some(p.layout_job(j))
    } else {
        tip.as_ref().map(|t| {
            let mut j = egui::text::LayoutJob::default();
            j.append(
                "NEXT MATCH  ",
                0.0,
                egui::TextFormat::simple(semi(12.5), ORANGE_HI),
            );
            j.append(t, 0.0, egui::TextFormat::simple(body(13.0), INK2));
            j.wrap.max_width = inner.width();
            j.wrap.max_rows = 3;
            p.layout_job(j)
        })
    };
    let h = head.size().y
        + target_galley.as_ref().map_or(0.0, |g| g.size().y + 3.0)
        + next.as_ref().map_or(0.0, |n| n.size().y + 4.0);
    let mut y = (rect.center().y - h / 2.0).max(rect.top() + 2.0);
    let clip = p.with_clip_rect(rect);
    let head_h = head.size().y;
    clip.galley(pos2(inner.left(), y), head, INK);
    y += head_h;
    if let Some(tg) = target_galley {
        y += 3.0;
        let tg_h = tg.size().y;
        clip.galley(pos2(inner.left(), y), tg, INK2);
        y += tg_h;
    }
    if let Some(n) = next {
        y += 4.0;
        clip.galley(pos2(inner.left(), y), n, INK2);
    }
    let all = match (&target_line, &tip) {
        (Some(tl), Some(t)) => format!("{text}\n{tl}\n\nNext match: {t}"),
        (Some(tl), None) => format!("{text}\n{tl}"),
        (None, Some(t)) => format!("{text}\n\nNext match: {t}"),
        (None, None) => text,
    };
    ui.interact(inner, ui.scope_id().with("verdict"), Sense::hover())
        .on_hover_text(all);
}

fn card_title(ui: &mut Ui, title: &str, note: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
    let p = ui.painter();
    let t = p.text(r.left_center(), Align2::LEFT_CENTER, title, semi(13.0), INK);
    if r.right() - t.right() > 90.0 {
        text_fit(
            p,
            r.right_center(),
            Align2::RIGHT_CENTER,
            note,
            body(12.0),
            MUTED,
            r.right() - t.right() - 12.0,
        );
    }
    p.hline(r.x_range(), r.bottom(), Stroke::new(1.0, BORDER));
    ui.add_space(5.0);
}

fn arena_card(ui: &mut Ui, t: &TimelineState, at_ms: u32) {
    ui.spacing_mut().item_spacing.y = 0.0;
    card_title(
        ui,
        &format!("ARENA STATE AT {}", clock(at_ms)),
        "Health and control from the log",
    );
    let units = match t {
        TimelineState::Loading => {
            wrapped(ui, "Loading round snapshot…", body(13.0), INK2);
            return;
        }
        TimelineState::Ready(Ok(t)) if !t.is_empty() => t.units(at_ms),
        TimelineState::Ready(Ok(_)) => {
            wrapped(
                ui,
                "This round has no player details in the log. Turn on Advanced Combat Logging.",
                body(13.0),
                INK2,
            );
            return;
        }
        TimelineState::Ready(Err(e)) => {
            wrapped(ui, e, body(13.0), INK2);
            return;
        }
    };
    let allies = units.iter().filter(|u| u.ally).count();
    let teams = usize::from(allies > 0) + usize::from(allies < units.len());
    let avail_h = ui.available_height();
    let tall = avail_h > 300.0;
    let header_h = if avail_h < 185.0 { 16.0 } else { 20.0 };
    let team_gap = if tall && teams > 1 { 10.0 } else { 0.0 };
    let max_row_h = if tall { 34.0 } else { 27.0 };
    let units_avail = (avail_h - teams as f32 * header_h - team_gap - 4.0).max(0.0);
    let row_h = (units_avail / units.len().max(1) as f32).clamp(18.0, max_row_h);
    let needed_h = teams as f32 * header_h + team_gap + units.len() as f32 * row_h;
    let half_box = (row_h * 0.42).clamp(7.5, 10.0);
    let draw_units = |ui: &mut Ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for (i, u) in units.iter().enumerate() {
            if i == allies && team_gap > 0.0 {
                ui.add_space(team_gap);
            }
            if i == 0 || i == allies {
                let (r, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), header_h), Sense::hover());
                ui.painter().text(
                    r.left_center(),
                    Align2::LEFT_CENTER,
                    if u.ally { "ALLY TEAM" } else { "ENEMY TEAM" },
                    semi(11.5),
                    MUTED,
                );
            }
            let (r, resp) =
                ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::hover());
            let p = ui.painter();
            let y = r.center().y;
            let color = class_color(&u.spec.class);
            let name_w = (r.width() * 0.34).clamp(104.0, 150.0);
            let you = if u.you { " (You)" } else { "" };
            text_fit(
                p,
                pos2(r.left(), y),
                Align2::LEFT_CENTER,
                &format!("{}{you}", short_label(&u.spec)),
                semi(12.5),
                color,
                name_w - 6.0,
            );
            let aura_w = (r.width() * 0.27).clamp(84.0, 112.0);
            let pct_x = r.right() - aura_w - 10.0;
            let bar = Rect::from_min_max(
                pos2(r.left() + name_w, y - 3.5),
                pos2((pct_x - 40.0).max(r.left() + name_w + 20.0), y + 3.5),
            );
            p.rect_filled(bar, 3.5, WELL);
            p.rect_stroke(bar, 3.5, Stroke::new(1.0, BORDER), StrokeKind::Outside);
            if let Some(h) = u.health.filter(|h| *h > 0.0) {
                p.rect_filled(
                    Rect::from_min_size(bar.min, vec2(bar.width() * h, bar.height())),
                    3.5,
                    color,
                );
            }
            let pct = u
                .health
                .map_or("–".to_string(), |h| format!("{:.0}%", h * 100.0));
            p.text(pos2(pct_x, y), Align2::RIGHT_CENTER, pct, monob(12.0), INK2);
            let box_r = Rect::from_min_max(
                pos2(r.right() - aura_w, y - half_box),
                pos2(r.right(), y + half_box),
            );
            let mut tip = None;
            if u.dead {
                pill(p, box_r, "Dead", semi(11.5), LOSS, LOSS_BG, LOSS_BORDER);
            } else if let Some((name, left, is_immune)) = &u.aura {
                let text = match left {
                    Some(ms) => format!("{name} · {}", secs1(*ms)),
                    None => name.clone(),
                };
                let (bg, bd, fg) = if *is_immune {
                    (INFO.gamma_multiply(0.14), INFO.gamma_multiply(0.55), INFO)
                } else {
                    (ORANGE_BG, ORANGE.gamma_multiply(0.5), ORANGE_HI)
                };
                p.rect_filled(box_r, 3.0, bg);
                p.rect_stroke(box_r, 3.0, Stroke::new(1.0, bd), StrokeKind::Inside);
                text_fit(
                    p,
                    box_r.center(),
                    Align2::CENTER_CENTER,
                    &text,
                    semi(11.5),
                    fg,
                    box_r.width() - 6.0,
                );
                tip = Some(if *is_immune {
                    format!("{text} (CC immunity)")
                } else {
                    text
                });
            } else {
                p.text(
                    box_r.center(),
                    Align2::CENTER_CENTER,
                    "Free",
                    body(11.5),
                    MUTED,
                );
            }
            if let Some(t) = tip {
                resp.on_hover_text(t);
            }
        }
    };
    if needed_h > avail_h + 1.0 {
        egui::ScrollArea::vertical()
            .id_salt(("arena-units", at_ms))
            .auto_shrink([false, false])
            .show(ui, draw_units);
    } else {
        draw_units(ui);
    }
}

/// `+0.06s`, `−1.9s`, `0.00s`.
pub fn offset_text(ms: i64) -> String {
    let sign = match ms.signum() {
        1 => "+",
        -1 => "−",
        _ => "",
    };
    format!("{sign}{:.2}s", ms.unsigned_abs() as f64 / 1000.0)
}

fn row_job(row: &Row, own_buff: bool) -> egui::text::LayoutJob {
    let mut j = egui::text::LayoutJob::default();
    let mut add = |text: &str, font, color| {
        j.append(text, 0.0, egui::TextFormat::simple(font, color));
    };
    if row.you {
        add("You", semi(12.5), class_color(&row.who.class));
    } else {
        if row.mirror {
            add(if row.ally { "ally " } else { "enemy " }, body(12.0), INK2);
        }
        add(
            &short_label(&row.who),
            semi(12.5),
            class_color(&row.who.class),
        );
    }
    let verb = match row.verb {
        Verb::Started => " started ",
        Verb::Finished => " finished ",
        Verb::Cast => " cast ",
        Verb::Kicked => " interrupted ",
        Verb::Landed => " landed ",
    };
    add(verb, body(12.5), INK2);
    add(&row.spell, semi(12.5), INK);
    if let Some((spec, ally, is_you)) = row.target.as_ref().filter(|_| !own_buff) {
        if *is_you {
            add(" on you", body(12.5), INK2);
        } else {
            let who = format!(
                " on {} {}",
                if *ally { "ally" } else { "enemy" },
                short_label(spec)
            );
            add(&who, body(12.5), INK2);
        }
    }
    j
}

fn casts_card(
    app: &mut App,
    ui: &mut Ui,
    t: &TimelineState,
    r: &Round,
    selected: Option<&Mistake>,
    at_ms: u32,
) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let t = match t {
        TimelineState::Loading => {
            card_title(
                ui,
                &format!("CASTS AROUND {}", clock(at_ms)),
                "3 seconds either side",
            );
            wrapped(ui, "Loading round snapshot…", body(13.0), INK2);
            return;
        }
        TimelineState::Ready(Ok(t)) if !t.is_empty() => t,
        _ => {
            card_title(
                ui,
                &format!("CASTS AROUND {}", clock(at_ms)),
                "3 seconds either side",
            );
            wrapped(
                ui,
                "Casts and cooldowns need the round's log lines.",
                body(13.0),
                INK2,
            );
            return;
        }
    };
    let spell = selected
        .filter(|m| m.who.is_none())
        .and_then(|m| m.spell.as_deref());
    let focus_text = selected.map(|m| m.text.as_str());
    let curated_cap = 12usize;
    let limit = if app.all_casts {
        usize::MAX
    } else {
        curated_cap
    };
    let (rows, total_near) = t.casts_around(at_ms, limit, spell, focus_text);

    // Header row with clickable "Key / All" toggle whenever ±3s has more casts than the key subset.
    let (hdr, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
    let p = ui.painter().clone();
    let title_r = p.text(
        hdr.left_center(),
        Align2::LEFT_CENTER,
        format!("CASTS AROUND {}", clock(at_ms)),
        semi(13.0),
        INK,
    );
    if total_near > curated_cap {
        let toggle_text = if app.all_casts {
            format!("All {total_near} · Key only")
        } else {
            format!("Key {} of {total_near} · Show all", rows.len())
        };
        let tg = p.layout_no_wrap(toggle_text, semi(11.5), ORANGE_HI);
        let tr = Rect::from_min_size(
            pos2(hdr.right() - tg.size().x - 10.0, hdr.center().y - 10.0),
            vec2(tg.size().x + 10.0, 20.0),
        );
        if tr.left() > title_r.right() + 8.0 {
            let resp = ui
                .interact(tr, ui.scope_id().with("casts-toggle"), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(if app.all_casts {
                    "Switch back to the prioritized key casts around this moment"
                } else {
                    "Show every cast logged within ±3 seconds (scrollable)"
                });
            if resp.hovered() {
                p.rect_filled(tr, 4.0, ORANGE_BG);
            }
            if resp.has_focus() {
                p.rect_stroke(tr, 4.0, Stroke::new(1.5, ORANGE_HI), StrokeKind::Inside);
            }
            p.galley(tr.center() - tg.size() / 2.0, tg, ORANGE_HI);
            if resp.clicked() {
                app.all_casts = !app.all_casts;
            }
        }
    } else if hdr.right() - title_r.right() > 90.0 {
        text_fit(
            &p,
            hdr.right_center(),
            Align2::RIGHT_CENTER,
            "3 seconds either side",
            body(12.0),
            MUTED,
            hdr.right() - title_r.right() - 12.0,
        );
    }
    p.hline(hdr.x_range(), hdr.bottom(), Stroke::new(1.0, BORDER));
    ui.add_space(5.0);

    let area = ui.available_rect_before_wrap();
    let grid_h = 84.0_f32.min((area.height() * 0.46).max(74.0));
    let raw_list_h = (area.height() - grid_h - 6.0).max(29.0);
    let visible_rows = (raw_list_h / 29.0).floor().max(1.0) as usize;
    let list_h = (visible_rows as f32 * 29.0).min(raw_list_h);
    let list_rect = Rect::from_min_size(area.min, vec2(area.width(), list_h));
    let scroll_key = (r.id.clone(), at_ms, app.all_casts);
    let mut should_align = app.casts_scroll_key.as_ref() != Some(&scroll_key);
    let center_idx = rows
        .iter()
        .position(|row| row.you && spell == Some(row.spell.as_str()) && row.offset.abs() <= 250)
        .or_else(|| rows.iter().position(|row| row.offset >= 0))
        .unwrap_or(0);
    let before = (visible_rows / 2).max(1);
    let anchor_idx = center_idx
        .saturating_sub(before)
        .min(rows.len().saturating_sub(visible_rows));

    at(ui, list_rect, |ui| {
        if rows.is_empty() {
            wrapped(ui, "No casts logged in these seconds.", body(13.0), INK2);
            return;
        }
        let needs_scroll = rows.len() > visible_rows;
        let mut draw_rows = |ui: &mut Ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let row_w = (ui.available_width() - if needs_scroll { 8.0 } else { 0.0 }).max(40.0);
            for (idx, row) in rows.iter().enumerate() {
                let (rect, resp) = ui.allocate_exact_size(vec2(row_w, 26.0), Sense::hover());
                if needs_scroll && should_align && idx == anchor_idx {
                    resp.scroll_to_me(Some(egui::Align::TOP));
                    should_align = false;
                }
                ui.add_space(3.0);
                let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                let hot = row.you && spell == Some(row.spell.as_str()) && row.offset.abs() <= 250;
                let causal = !hot
                    && !row.spell.is_empty()
                    && focus_text.is_some_and(|ft| ft.contains(row.spell.as_str()))
                    && row.offset.abs() <= 1500;
                p.rect_filled(
                    rect,
                    4.0,
                    if hot {
                        ORANGE_BG
                    } else if causal {
                        SURFACE2
                    } else {
                        WELL
                    },
                );
                if hot {
                    p.rect_stroke(rect, 4.0, Stroke::new(1.0, ORANGE), StrokeKind::Inside);
                } else if causal {
                    p.rect_stroke(rect, 4.0, Stroke::new(1.0, BORDER_HI), StrokeKind::Inside);
                }
                let y = rect.center().y;
                p.text(
                    pos2(rect.left() + 7.0, y),
                    Align2::LEFT_CENTER,
                    offset_text(row.offset),
                    monob(11.5),
                    if hot {
                        ORANGE_HI
                    } else if causal {
                        INK2
                    } else {
                        MUTED
                    },
                );
                // The log names your current target on a self-cast defensive. That is noise.
                let own_buff = row.you
                    && r.cooldowns.iter().any(|c| {
                        c.id == row.id && matches!(c.category.as_str(), "defense" | "trinket")
                    });
                let mut job = row_job(row, own_buff);
                job.wrap.max_width = (rect.width() - 62.0).max(24.0);
                job.wrap.max_rows = 1;
                job.wrap.break_anywhere = true;
                let text = job.text.clone();
                let g = p.layout_job(job);
                p.galley(pos2(rect.left() + 58.0, y - g.size().y / 2.0), g, INK);
                resp.on_hover_text(format!("{text} (spell {})", row.id));
            }
        };
        if needs_scroll {
            egui::ScrollArea::vertical()
                .id_salt(("casts-scroll", &r.id, at_ms, app.all_casts))
                .auto_shrink([false, false])
                .show(ui, draw_rows);
        } else {
            draw_rows(ui);
        }
    });
    if !rows.is_empty() {
        app.casts_scroll_key = Some(scroll_key);
    }

    // Key cooldowns, pinned to the bottom of the card with readable cell height.
    let grid = Rect::from_min_max(pos2(area.left(), area.bottom() - grid_h), area.max);
    let p = ui.painter().clone();
    p.hline(grid.x_range(), grid.top(), Stroke::new(1.0, BORDER));
    p.text(
        pos2(grid.left(), grid.top() + 12.0),
        Align2::LEFT_CENTER,
        format!("YOUR KEY COOLDOWNS AT {}", clock(at_ms)),
        semi(11.5),
        MUTED,
    );
    let cell_w = (grid.width() - 8.0) / 2.0;
    let cell_h = ((grid_h - 24.0) / 2.0 - 3.0).clamp(21.0, 26.0);
    for (i, c) in key_cooldowns(r, spell).iter().enumerate() {
        let cell = Rect::from_min_size(
            pos2(
                grid.left() + (i % 2) as f32 * (cell_w + 8.0),
                grid.top() + 23.0 + (i / 2) as f32 * (cell_h + 4.0),
            ),
            vec2(cell_w, cell_h),
        );
        p.rect_filled(cell, 4.0, WELL);
        p.rect_stroke(cell, 4.0, Stroke::new(1.0, BORDER), StrokeKind::Inside);
        let (state, color) = match t.cooldown_readiness(at_ms, c) {
            Readiness::Ready if spell == Some(c.spell.as_str()) => {
                ("READY (HELD)".to_string(), ORANGE_HI)
            }
            Readiness::Ready => ("READY".to_string(), WIN),
            Readiness::Wait(ms) => (format!("{} CD", secs(ms)), MUTED),
        };
        let s = p.text(
            pos2(cell.right() - 8.0, cell.center().y),
            Align2::RIGHT_CENTER,
            state,
            monob(11.0),
            color,
        );
        text_fit(
            &p,
            pos2(cell.left() + 8.0, cell.center().y),
            Align2::LEFT_CENTER,
            &c.spell,
            semi(12.0),
            INK,
            s.left() - cell.left() - 14.0,
        );
    }
}

/// Four abilities worth knowing at a moment: the one at issue, the kick, the longest
/// defensive, the Medallion, then the longest control.
pub fn key_cooldowns<'a>(r: &'a Round, spell: Option<&str>) -> Vec<&'a engine::Cooldown> {
    let longest = |cat: &str| {
        r.cooldowns
            .iter()
            .filter(|c| c.category == cat && c.cd_ms > 0 && !c.situational)
            .max_by_key(|c| c.cd_ms)
    };
    let mut out: Vec<&engine::Cooldown> = vec![];
    let picks = [
        r.cooldowns
            .iter()
            .find(|c| Some(c.spell.as_str()) == spell && c.cd_ms > 0),
        longest("kick"),
        longest("defense"),
        longest("trinket"),
        longest("control"),
        longest("offense"),
    ];
    for c in picks.into_iter().flatten() {
        if out.len() < 4 && !out.iter().any(|o| o.id == c.id) {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        app::{App, Focus, Page, ReviewTab},
        logger_addon::AddonStatus,
    };
    use engine::{
        Control, Cooldown, Death, DeathFinding, DeathRule, Finding, Kick, Match, MistakeImpact,
        Outcome, Participant, Prompt, Round, Side, Slip, Spec, Trinket,
    };
    use std::collections::BTreeMap;

    fn render_with(
        ctx: &egui::Context,
        size: egui::Vec2,
        mut body_fn: impl FnMut(&mut Ui),
    ) -> String {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(Default::default(), size)),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(BG))
                .show(ui, |ui| body_fn(ui));
        });
        out.textures_delta.clear();
        fn walk(shape: &egui::Shape, buf: &mut String) {
            match shape {
                egui::Shape::Text(t) => {
                    buf.push_str(t.galley.text());
                    buf.push('\n');
                }
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, buf)),
                _ => {}
            }
        }
        let mut text = String::new();
        out.shapes.iter().for_each(|s| walk(&s.shape, &mut text));
        text
    }

    fn make_test_app(slug: &str) -> (App, egui::Context, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("mc-review-{slug}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let args = crate::Args {
            no_detect: true,
            ..Default::default()
        };
        let mut app = App::new(&cc, args, dir.clone(), std::time::Instant::now());
        app.page = Page::Review;
        (app, ctx, dir)
    }

    #[test]
    fn offset_text_moment_and_key_cooldowns_helpers() {
        assert_eq!(offset_text(0), "0.00s");
        assert_eq!(offset_text(60), "+0.06s");
        assert_eq!(offset_text(-1_900), "−1.90s");
        assert_eq!(offset_text(12_345), "+12.35s");

        let (mut app, _ctx, dir) = make_test_app("helpers");
        let cd = |id, spell: &str, category: &str, cd_ms, situational| Cooldown {
            id,
            spell: spell.into(),
            category: category.into(),
            cd_ms,
            situational,
            ..Default::default()
        };
        let round = Round {
            duration_ms: 85_000,
            cooldowns: vec![
                cd(1, "Kick", "kick", 15_000, false),
                cd(2, "Short Def", "defense", 60_000, false),
                cd(3, "Long Def", "defense", 180_000, false),
                cd(4, "Medallion", "trinket", 120_000, false),
                cd(5, "Situational", "control", 90_000, true),
                cd(6, "Stun", "control", 45_000, false),
                cd(7, "ZeroCd", "offense", 0, false),
                cd(8, "FocusBurst", "offense", 120_000, false),
            ],
            ..Default::default()
        };

        // Focused spell first, then kick, longest non-situational defense, trinket (capped at 4).
        let picks = key_cooldowns(&round, Some("FocusBurst"));
        let names: Vec<&str> = picks.iter().map(|c| c.spell.as_str()).collect();
        assert_eq!(names, vec!["FocusBurst", "Kick", "Long Def", "Medallion"]);

        // Without focused spell, control fills slot 4; situational & 0-cd entries excluded.
        let picks_no_spell = key_cooldowns(&round, None);
        let names_no_spell: Vec<&str> = picks_no_spell.iter().map(|c| c.spell.as_str()).collect();
        assert_eq!(
            names_no_spell,
            vec!["Kick", "Long Def", "Medallion", "Stun"]
        );

        // moment(): falls back to duration_ms when no focus and no mistakes.
        assert_eq!(moment(&app, &round, &[]), 85_000);
        let m = Mistake {
            at_ms: 32_000,
            cat: model::Cat::Control,
            impact: model::Impact::High,
            text: "Overlapped stun.".into(),
            tip: "Wait.".into(),
            tag: "Stun".into(),
            spell: Some("Stun".into()),
            who: None,
            target: None,
            rule: Some("ctl.stacked".into()),
            confidence: "High".into(),
            dismissed: false,
            triple_count: 1,
            member_keys: Vec::new(),
            grouped_text: None,
        };
        assert_eq!(moment(&app, &round, std::slice::from_ref(&m)), 32_000);
        // Focus on a different round is ignored; focus on current round wins.
        app.round = 1;
        app.focus = Some(Focus {
            round: 0,
            at_ms: 12_000,
            pick: None,
            pick_identity: None,
            moment_identity: None,
            since: 0.0,
        });
        assert_eq!(moment(&app, &round, std::slice::from_ref(&m)), 32_000);
        app.focus.as_mut().unwrap().round = 1;
        assert_eq!(moment(&app, &round, std::slice::from_ref(&m)), 12_000);

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn review_view_handles_empty_populated_all_tabs_and_timeline_error_states() {
        let (mut app, ctx, dir) = make_test_app("states");
        let size = egui::vec2(1280.0, 820.0);

        // 1. Empty state (`sel == None`): zero panics, draws nothing.
        app.sel = None;
        let empty_txt = render_with(&ctx, size, |ui| show(&mut app, ui, 0.0));
        assert!(empty_txt.is_empty(), "expected empty output: {empty_txt}");

        // 2. Populated partial Shuffle match with mistakes, death recap, whole-lobby finding,
        // cooldowns across categories, kicks, control, trinket, and possible kick.
        let rogue = Spec {
            id: 261,
            class: "Rogue".into(),
            name: "Subtlety".into(),
        };
        let priest = Spec {
            id: 256,
            class: "Priest".into(),
            name: "Discipline".into(),
        };
        let owner_p = Participant {
            side: Side::Owner,
            slot: 1,
            spec: rogue.clone(),
        };
        let ally_p = Participant {
            side: Side::Ally,
            slot: 2,
            spec: priest,
        };
        let round = Round {
            id: "rv-r1".into(),
            date: "12/20/2026 15:00:00.000-8".into(),
            bracket: "Shuffle".into(),
            map: "Mugambala".into(),
            duration_ms: 90_000,
            active_ms: 85_000,
            complete: true,
            has_end: true,
            result: Outcome::Loss,
            own: rogue.clone(),
            rules: (engine::RULE_VERSION, engine::DATA_REVISION),
            replay: engine::Replay {
                build: "12.1.7".into(),
                ..Default::default()
            },
            death: Some(Death {
                at_ms: 88_000,
                damage: BTreeMap::from([("Frost Mage · Glacial Spike".into(), 180_000)]),
                overkill: BTreeMap::from([("Frost Mage · Glacial Spike".into(), 20_000)]),
                control: vec!["Kidney Shot".into()],
                estimated_ready: vec!["Cloak of Shadows".into()],
                ..Default::default()
            }),
            death_findings: vec![
                DeathFinding {
                    rule: DeathRule::D1,
                    actor: owner_p.clone(),
                    victim: owner_p.clone(),
                    spell_id: 31224,
                    spell: "Cloak of Shadows".into(),
                    lethal_source: "Glacial Spike".into(),
                    distance_yd: None,
                    finding: Finding {
                        round: 1,
                        at_ms: 88_000,
                        fact: "Cloak of Shadows was estimated ready for you when you died after Glacial Spike.".into(),
                        tip: "Check whether Cloak of Shadows could have covered Glacial Spike.".into(),
                        confidence: "Medium".into(),
                        ..Default::default()
                    },
                },
                DeathFinding {
                    rule: DeathRule::D3,
                    actor: ally_p,
                    victim: owner_p,
                    spell_id: 33206,
                    spell: "Pain Suppression".into(),
                    lethal_source: "Glacial Spike".into(),
                    distance_yd: Some(22.0),
                    finding: Finding {
                        round: 1,
                        at_ms: 88_000,
                        fact: "Pain Suppression was estimated ready for Discipline Priest when you died.".into(),
                        tip: "Review Pain Suppression before the last hit.".into(),
                        confidence: "Low".into(),
                        ..Default::default()
                    },
                },
            ],
            slips: vec![Slip {
                rule: "ctl.stacked".into(),
                at_ms: 20_000,
                impact: MistakeImpact::High,
                confidence: "High".into(),
                spell_id: 1833,
                spell_name: "Cheap Shot".into(),
                target: None,
                fact: "Cheap Shot overlapped Kidney Shot.".into(),
                tip: "Wait until Kidney Shot fades.".into(),
            }],
            cooldowns: vec![
                Cooldown {
                    id: 1766,
                    spell: "Kick".into(),
                    category: "kick".into(),
                    uses: 2,
                    cd_ms: 15_000,
                    ready_unused_ms: Some(10_000),
                    confidence: "High".into(),
                    ..Default::default()
                },
                Cooldown {
                    id: 31224,
                    spell: "Cloak of Shadows".into(),
                    category: "defense".into(),
                    uses: 0,
                    cd_ms: 120_000,
                    ready_unused_ms: Some(85_000),
                    confidence: "Medium".into(),
                    ..Default::default()
                },
                Cooldown {
                    id: 6770,
                    spell: "Sap".into(),
                    category: "control".into(),
                    uses: 0,
                    cd_ms: 0,
                    situational: true,
                    confidence: "High".into(),
                    ..Default::default()
                },
            ],
            kicks: vec![
                Kick {
                    at_ms: 12_000,
                    spell: "Kick".into(),
                    target: Spec {
                        id: 64,
                        class: "Mage".into(),
                        name: "Frost".into(),
                    },
                    landed: true,
                    reason: "Interrupted Polymorph.".into(),
                    ..Default::default()
                },
                Kick {
                    at_ms: 40_000,
                    spell: "Kick".into(),
                    target: Spec {
                        id: 64,
                        class: "Mage".into(),
                        name: "Frost".into(),
                    },
                    landed: false,
                    reason: "No cast in progress.".into(),
                    ..Default::default()
                },
            ],
            control: vec![Control {
                at_ms: 50_000,
                duration_ms: 4_000,
                spell: "Kidney Shot".into(),
                caster_class: "Rogue".into(),
                ..Default::default()
            }],
            trinkets: vec![Trinket {
                at_ms: 51_000,
                removed: vec!["Kidney Shot".into()],
            }],
            possible: vec![Prompt {
                at_ms: 60_000,
                spell: "Polymorph".into(),
                enemy: Spec {
                    id: 64,
                    class: "Mage".into(),
                    name: "Frost".into(),
                },
                distance_yd: 4.0,
                confidence: "Medium".into(),
                note: "Kick was ready.".into(),
            }],
            ..Default::default()
        };

        app.report.matches = vec![
            Match {
                id: "rv-m1".into(),
                date: "12/20/2026 15:00:00.000-8".into(),
                bracket: "Shuffle".into(),
                map: "Mugambala".into(),
                own: rogue,
                duration_ms: 90_000,
                complete: false,
                result: Outcome::Unknown,
                rounds: vec![round.clone()],
                ..Default::default()
            }
            .into(),
        ];
        app.caches.bump_report();
        app.logger.status = AddonStatus::NotInstalled;
        app.open(0);

        // Mistakes tab with whole-lobby toggle enabled.
        app.tab = ReviewTab::Mistakes;
        app.lobby = true;
        render_with(&ctx, size, |ui| show(&mut app, ui, 1.0));
        let mistakes_txt = render_with(&ctx, size, |ui| show(&mut app, ui, 1.1));
        for expected in [
            "1 of 6 rounds logged",
            "Whole lobby (1 more)",
            "Cheap Shot overlapped Kidney Shot.",
            "Pain Suppression was estimated ready",
        ] {
            assert!(
                mistakes_txt.contains(expected),
                "missing {expected:?} in Mistakes:\n{mistakes_txt}"
            );
        }

        // Deaths tab shows recap damage (overkill removed: 180k - 20k = 160.0k), control, and ready hint.
        app.tab = ReviewTab::Deaths;
        let deaths_txt = render_with(&ctx, size, |ui| show(&mut app, ui, 1.2));
        for expected in [
            "You died at",
            "Frost Mage · Glacial Spike",
            "160.0k",
            "Controlled by: Kidney Shot",
            "Estimated ready and not used: Cloak of Shadows",
        ] {
            assert!(
                deaths_txt.contains(expected),
                "missing {expected:?} in Deaths:\n{deaths_txt}"
            );
        }

        // Cooldowns tab across all filters including empty offense filter.
        app.tab = ReviewTab::Cooldowns;
        app.cd_filter = "all";
        let cd_all = render_with(&ctx, size, |ui| show(&mut app, ui, 1.3));
        assert!(cd_all.contains("Cloak of Shadows"), "{cd_all}");
        assert!(cd_all.contains("SITUATIONAL"), "{cd_all}");
        app.cd_filter = "offense";
        let cd_empty = render_with(&ctx, size, |ui| show(&mut app, ui, 1.4));
        assert!(
            cd_empty.contains("No cooldowns of this kind for this spec."),
            "{cd_empty}"
        );

        // Events tab shows kicks, CC, medallion, and possible kicks.
        app.tab = ReviewTab::Events;
        let ev_txt = render_with(&ctx, size, |ui| show(&mut app, ui, 1.5));
        for expected in [
            "KICKS · 1 of 2 landed",
            "CROWD CONTROL TAKEN",
            "MEDALLION",
            "Cleared Kidney Shot",
            "POSSIBLE KICKS",
        ] {
            assert!(
                ev_txt.contains(expected),
                "missing {expected:?} in Events:\n{ev_txt}"
            );
        }

        // 3. Error & Loading states in arena_card and casts_card.
        let loading_txt = render_with(&ctx, size, |ui| {
            arena_card(ui, &TimelineState::Loading, 20_000);
            casts_card(&mut app, ui, &TimelineState::Loading, &round, None, 20_000);
        });
        assert!(
            loading_txt.contains("Loading round snapshot…"),
            "{loading_txt}"
        );

        let err_state = TimelineState::Ready(Err("Source log file missing.".into()));
        let err_txt = render_with(&ctx, size, |ui| {
            arena_card(ui, &err_state, 20_000);
            casts_card(&mut app, ui, &err_state, &round, None, 20_000);
        });
        assert!(err_txt.contains("Source log file missing."), "{err_txt}");
        assert!(
            err_txt.contains("Casts and cooldowns need the round's log lines."),
            "{err_txt}"
        );

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn t01_review_renders_target_lethal_only_deaths_and_critical_high_timeline_sync() {
        let (mut app, ctx, dir) = make_test_app("t01-sync");
        let size = egui::vec2(1440.0, 900.0);
        let hunter = Spec {
            id: 254,
            class: "Hunter".into(),
            name: "Marksmanship".into(),
        };
        let enemy_mage = Participant {
            side: Side::Enemy,
            slot: 1,
            spec: Spec {
                id: 64,
                class: "Mage".into(),
                name: "Frost".into(),
            },
        };
        let round = Round {
            id: "r-t01-ui".into(),
            date: "12/26/2026 10:00:00.000-8".into(),
            bracket: "3v3".into(),
            map: "Nagrand Arena".into(),
            duration_ms: 80_000,
            active_ms: 75_000,
            complete: true,
            has_end: true,
            result: Outcome::Win,
            own: hunter.clone(),
            rules: (engine::RULE_VERSION, engine::DATA_REVISION),
            replay: engine::Replay {
                build: "12.1.7".into(),
                ..Default::default()
            },
            slips: vec![
                Slip {
                    rule: "ctl.walled".into(),
                    at_ms: 15_000,
                    impact: MistakeImpact::High,
                    confidence: "High".into(),
                    spell_id: 213691,
                    spell_name: "Scatter Shot".into(),
                    target: Some(enemy_mage),
                    fact:
                        "Scatter Shot did nothing. Frost Mage had already taken two incapacitates."
                            .into(),
                    tip: "Wait for incapacitate DR reset.".into(),
                },
                Slip {
                    rule: "sav.redline".into(),
                    at_ms: 35_000,
                    impact: MistakeImpact::Opportunity,
                    confidence: "Medium".into(),
                    spell_id: 109304,
                    spell_name: "Exhilaration".into(),
                    target: None,
                    fact:
                        "You stayed under 35% health for 2.0 s while free with Exhilaration ready."
                            .into(),
                    tip: "Press Exhilaration earlier.".into(),
                },
            ],
            ..Default::default()
        };
        app.report.matches = vec![
            Match {
                id: "m-t01-ui".into(),
                date: "12/26/2026 10:00:00.000-8".into(),
                bracket: "3v3".into(),
                map: "Nagrand Arena".into(),
                own: hunter,
                duration_ms: 80_000,
                complete: true,
                result: Outcome::Win,
                rounds: vec![round],
                ..Default::default()
            }
            .into(),
        ];
        app.caches.bump_report();
        app.open(0);

        // 1. Target rendering in Mistakes tab (both card_for and verdict_strip).
        app.tab = ReviewTab::Mistakes;
        app.set_review_impact_filter(crate::paths::ImpactFilter::All);
        render_with(&ctx, size, |ui| show(&mut app, ui, 1.0));
        let txt_all = render_with(&ctx, size, |ui| show(&mut app, ui, 1.1));
        assert!(
            txt_all.contains("Target: Enemy Frost Mage"),
            "targeted slip must render Target line:\n{txt_all}"
        );
        assert!(
            txt_all.contains("LOW HP SAVE"),
            "Opportunity chip visible under All"
        );

        // 2. ImpactFilter::CriticalHigh hides Opportunity from BOTH feed AND timeline chips.
        app.set_review_impact_filter(crate::paths::ImpactFilter::CriticalHigh);
        let txt_ch = render_with(&ctx, size, |ui| show(&mut app, ui, 1.2));
        assert!(
            !txt_ch.contains("LOW HP SAVE"),
            "Opportunity chip must be hidden under CriticalHigh:\n{txt_ch}"
        );
        assert!(
            !txt_ch.contains("You stayed under 35% health"),
            "Opportunity feed card must be hidden under CriticalHigh"
        );

        // 3. Deaths tab with 0 deaths omits non-lethal sav.redline card.
        app.tab = ReviewTab::Deaths;
        let txt_deaths = render_with(&ctx, size, |ui| show(&mut app, ui, 1.3));
        assert!(txt_deaths.contains("You did not die in this round."));
        assert!(
            !txt_deaths.contains("You stayed under 35% health"),
            "Deaths tab must exclude non-lethal sav.redline"
        );

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
