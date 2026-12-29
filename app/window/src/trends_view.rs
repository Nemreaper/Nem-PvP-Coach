//! The Trends tab: six calm insight cards (I1–I6), clickable recent matches with Shuffle
//! round strips, and detailed sub-tabs hidden behind clicks.
use crate::{
    app::{App, ReviewTab, TrendTab, TrendsCache, outcome},
    draw::*,
    theme::*,
    util::*,
};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, Frame, Margin, Rect, RichText, Sense, Stroke, StrokeKind,
    Ui, pos2, vec2,
};
use engine::{
    HabitRow, Insights, Match, MatchupRow, MistakeImpact, Outcome, Score, ShuffleRepeat,
    TimeWindow, TrendVerdict,
};
use std::collections::BTreeMap;

const LOW: usize = 5;

fn rounds_need(n: usize) -> String {
    if n == 1 {
        "1 more round".into()
    } else {
        format!("{n} more rounds")
    }
}

fn matches_need(n: usize) -> String {
    if n == 1 {
        "1 more match".into()
    } else {
        format!("{n} more matches")
    }
}

fn kicks_need(n: usize) -> String {
    if n == 1 {
        "1 more kick".into()
    } else {
        format!("{n} more kicks")
    }
}

fn kick_accuracy_need(needs_rounds: usize, needs_attempts: usize) -> String {
    match (needs_rounds > 0, needs_attempts > 0) {
        (true, true) => format!(
            "Accuracy % needs {} and {}",
            rounds_need(needs_rounds),
            kicks_need(needs_attempts)
        ),
        (true, false) => format!("Accuracy % needs {}", rounds_need(needs_rounds)),
        (false, true) => format!("Accuracy % needs {}", kicks_need(needs_attempts)),
        (false, false) => String::new(),
    }
}

fn trend_sample_copy(t: &engine::TrendInsight) -> (String, String) {
    match t.overall_rate {
        Some(_) => match t.window {
            TimeWindow::Last7Days => (
                format!(
                    "{}/10 this week, {}/10 prior week",
                    t.recent_rounds, t.prior_rounds
                ),
                format!(
                    "{} actionable mistakes across {} scored rounds this week.\nWeekly trend verdict requires 10 scored rounds this week ({}/10) and 10 in the prior 7 days ({}/10).",
                    t.total_mistakes, t.scored_rounds, t.recent_rounds, t.prior_rounds
                ),
            ),
            TimeWindow::All => (
                format!("Trend needs {}", rounds_need(t.needs_rounds_for_verdict)),
                format!(
                    "{} actionable mistakes across {} scored rounds. Verdict unlocks at 20 scored rounds.",
                    t.total_mistakes, t.scored_rounds
                ),
            ),
        },
        None => match t.window {
            TimeWindow::Last7Days => (
                format!("Needs {}", rounds_need(t.needs_rounds_for_rate)),
                format!(
                    "Mistake rate starts at 5 scored rounds.\nWeekly trend verdict requires 10 scored rounds this week ({}/10) and 10 in the prior 7 days ({}/10).",
                    t.recent_rounds, t.prior_rounds
                ),
            ),
            TimeWindow::All => (
                format!("Needs {}", rounds_need(t.needs_rounds_for_rate)),
                "Mistake rate starts at 5 scored rounds; trend verdict at 20 scored rounds.".into(),
            ),
        },
    }
}

fn impact_color(impact: MistakeImpact) -> Color32 {
    match impact {
        MistakeImpact::Critical => LOSS,
        MistakeImpact::High => ORANGE_HI,
        MistakeImpact::Opportunity => INFO,
    }
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let now_ms = chrono::Utc::now().timestamp_millis();
    let cache = app.ensure_trends_cache(now_ms);
    let ins = &cache.insights;

    egui::ScrollArea::vertical()
        .id_salt("trends")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let outer = ui.available_width();
            let w = (outer - 80.0).min(1500.0);
            let (r, _) = ui.allocate_exact_size(vec2(outer, 0.0), Sense::hover());
            let col = Rect::from_min_size(
                pos2(r.left() + (outer - w) / 2.0, r.top() + 20.0),
                vec2(w, f32::INFINITY),
            );
            ui.scope_builder(egui::UiBuilder::new().max_rect(col), |ui| {
                ui.set_width(w);
                ui.spacing_mut().item_spacing.y = 6.0;
                head(app, ui, &cache);
                ui.add_space(8.0);
                if cache.filtered_indices.is_empty() {
                    card(ui, |ui| {
                        wrapped(
                            ui,
                            "No matches for this spec, bracket and window yet. Pick another filter above.",
                            body(15.0),
                            INK2,
                        );
                    });
                    return;
                }
                let nav_list: Vec<usize> =
                    cache.filtered_indices.iter().rev().copied().collect();
                row_executive(app, ui, ins, &nav_list);
                let excluded = ins
                    .trend
                    .unsupported_rounds
                    .max(ins.habits.unsupported_rounds);
                if excluded > 0 {
                    let word = if excluded == 1 { "round" } else { "rounds" };
                    ui.add_space(2.0);
                    Frame::new()
                        .fill(NEUTRAL_BG)
                        .stroke(Stroke::new(1.0, BORDER_HI))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(Margin::symmetric(12, 6))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            wrapped(
                                ui,
                                &format!(
                                    "{excluded} scored {word} from unsupported WoW builds excluded from Fix One Thing and Mistake Trend."
                                ),
                                body(12.5),
                                GOLD,
                            );
                        });
                }
                let excluded_rules = ins
                    .trend
                    .older_rule_rounds
                    .max(ins.habits.older_rule_rounds)
                    .max(ins.kicks.older_rule_rounds)
                    .max(ins.tempo.older_rule_rounds);
                if excluded_rules > 0 {
                    let word = if excluded_rules == 1 {
                        "round"
                    } else {
                        "rounds"
                    };
                    ui.add_space(2.0);
                    Frame::new()
                        .fill(NEUTRAL_BG)
                        .stroke(Stroke::new(1.0, BORDER_HI))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(Margin::symmetric(12, 6))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            wrapped(
                                ui,
                                &format!(
                                    "{excluded_rules} scored {word} from older coaching rules excluded from Fix One Thing, Mistake Trend, Interrupt Discipline, and Control & Trinket Tempo."
                                ),
                                body(12.5),
                                GOLD,
                            );
                        });
                }
                ui.add_space(6.0);
                row_execution(app, ui, ins, &nav_list);
                ui.add_space(6.0);
                recent(app, ui, &cache.filtered_indices, &nav_list);
                ui.add_space(8.0);
                tabs(app, ui, &cache, &nav_list);
                ui.add_space(20.0);
            });
        });
}

fn head(app: &mut App, ui: &mut Ui, cache: &TrendsCache) {
    let title = match &app.rec_spec {
        Some(s) => format!("{} Trends", spec_name(s)),
        None => "All Specs Trends".into(),
    };
    let rec = &cache.insights.record;
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(RichText::new(title).font(display(23.0)).color(INK));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if rec.n > 0 {
                    ui.label(RichText::new("RECORD").font(semi(11.5)).color(MUTED));
                    ui.label(
                        RichText::new(format!("{}–{}", rec.wins, rec.losses))
                            .font(monob(13.0))
                            .color(INK),
                    );
                    let tail = match rec.win_pct {
                        Some(p) => format!("· {} scored rounds · {p:.0}% won", rec.n),
                        None => format!(
                            "· {} scored rounds · win % needs {}",
                            rec.n,
                            rounds_need(10usize.saturating_sub(rec.n))
                        ),
                    };
                    ui.label(RichText::new(tail).font(body(12.5)).color(INK2));
                } else {
                    ui.label(
                        RichText::new("What repeats across your scored rounds.")
                            .font(body(12.5))
                            .color(INK2),
                    );
                }
            });
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            // Right to left: window toggle first, then brackets, then spec selector.
            for (win, name) in [(TimeWindow::Last7Days, "7 Days"), (TimeWindow::All, "All")] {
                if chip(ui, name, app.rec_window == win) {
                    app.rec_window = win;
                }
            }
            ui.add_space(6.0);
            for (key, name) in [
                (Some("2v2"), "2v2"),
                (Some("3v3"), "3v3"),
                (Some("Shuffle"), "Shuffle"),
                (None, "All Brackets"),
            ] {
                if chip(ui, name, app.rec_bracket.as_deref() == key) {
                    app.rec_bracket = key.map(String::from);
                }
            }
            let label = app
                .rec_spec
                .as_deref()
                .map_or("All Specs".into(), spec_name);
            egui::ComboBox::from_id_salt("trend-spec")
                .selected_text(RichText::new(label).font(semi(13.0)))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut app.rec_spec, None, "All Specs");
                    for s in &cache.specs {
                        ui.selectable_value(&mut app.rec_spec, Some(s.clone()), spec_name(s));
                    }
                });
        });
    });
}

#[allow(clippy::too_many_arguments)]
fn insight_card(
    ui: &mut Ui,
    id: &str,
    rect: Rect,
    title: &str,
    value: &str,
    value_color: Color32,
    note: &str,
    note_color: Color32,
    hover: Option<&str>,
    clickable: bool,
) -> bool {
    let sense = if clickable {
        Sense::click()
    } else {
        Sense::hover()
    };
    let mut resp = ui.interact(rect, ui.scope_id().with(id), sense);
    if clickable {
        resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    }
    if let Some(tip) = hover {
        resp = resp.on_hover_text(tip);
    }
    let p = ui.painter();
    let fill = if clickable && resp.hovered() {
        SURFACE2
    } else {
        SURFACE
    };
    let border = if clickable && resp.hovered() {
        BORDER_HI
    } else {
        BORDER
    };
    p.rect_filled(rect, 8.0, fill);
    p.rect_stroke(rect, 8.0, Stroke::new(1.0, border), StrokeKind::Inside);

    let x = rect.left() + 20.0;
    let w = rect.width() - 36.0;
    let h = rect.height();
    text_fit(
        p,
        pos2(x, rect.top() + 22.0),
        Align2::LEFT_CENTER,
        title,
        semi(11.5),
        MUTED,
        w,
    );
    let mut size = 25.0;
    while size > 15.0
        && p.layout_no_wrap(value.into(), display(size), value_color)
            .size()
            .x
            > w
    {
        size -= 1.5;
    }
    text_fit(
        p,
        pos2(x, rect.top() + h * 0.50),
        Align2::LEFT_CENTER,
        value,
        display(size),
        value_color,
        w,
    );
    text_fit(
        p,
        pos2(x, rect.bottom() - 20.0),
        Align2::LEFT_CENTER,
        note,
        body(12.0),
        note_color,
        w,
    );
    clickable && resp.clicked()
}

/// Row 1: Executive summary — I4 Toughest Matchup, I2 Fix One Thing, I3 Mistake Trend.
fn row_executive(app: &mut App, ui: &mut Ui, ins: &Insights, nav_list: &[usize]) {
    let h = 108.0;
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    let w = (row.width() - 28.0) / 3.0;
    let at = |i: usize| {
        Rect::from_min_size(
            pos2(row.left() + i as f32 * (w + 14.0), row.top()),
            vec2(w, h),
        )
    };

    // I4: Toughest Matchup (by Enemy Spec)
    let (m_title, m_val, m_col, m_note, m_note_col, m_tip) = match &ins.matchups.toughest {
        Some(t) => {
            let winning = t.score.wins >= t.score.losses;
            let title = if t.score.win_pct.is_none() {
                "TOUGHEST MATCHUP · EARLY"
            } else {
                "TOUGHEST MATCHUP"
            };
            let val = match t.score.win_pct {
                Some(p) => format!("{} · {}–{} · {p:.0}%", t.spec, t.score.wins, t.score.losses),
                None => format!("{} · {}–{}", t.spec, t.score.wins, t.score.losses),
            };
            let note = match (t.score.win_pct.is_some(), winning) {
                (true, true) => format!(
                    "No losing spec yet · died first {} of {}",
                    t.first_deaths, t.score.n
                ),
                (true, false) => {
                    format!("You died first {} of {} rounds", t.first_deaths, t.score.n)
                }
                (false, true) => format!(
                    "No losing spec yet · died 1st {}/{} · % needs {}",
                    t.first_deaths,
                    t.score.n,
                    rounds_need(t.needs_rounds_for_pct)
                ),
                (false, false) => format!(
                    "Died first {} of {} · win % needs {}",
                    t.first_deaths,
                    t.score.n,
                    rounds_need(t.needs_rounds_for_pct)
                ),
            };
            let tip = format!(
                "{}: {}W–{}L across {} scored rounds (you died first {} times).{}\nClick to open Matchups by spec.",
                t.spec,
                t.score.wins,
                t.score.losses,
                t.score.n,
                t.first_deaths,
                if winning {
                    " Lowest win rate among specs with 5+ rounds (none are losing yet)."
                } else {
                    ""
                }
            );
            (title, val, class_color(&t.class), note, INK2, tip)
        }
        None => (
            "TOUGHEST MATCHUP",
            "–".into(),
            MUTED,
            format!(
                "Needs {} vs one spec",
                rounds_need(ins.matchups.needs_rounds)
            ),
            MUTED,
            "Requires 5 scored rounds against one enemy spec.\nClick to view Matchups.".into(),
        ),
    };
    if insight_card(
        ui,
        "i4-matchup",
        at(0),
        m_title,
        &m_val,
        m_col,
        &m_note,
        m_note_col,
        Some(&m_tip),
        true,
    ) {
        app.trend_tab = TrendTab::Matchups;
        app.matchup_by_spec = true;
    }

    // I2: Fix One Thing (Top Repeat Habit)
    let (h_title, h_val, h_col, h_note, h_note_col, h_tip) = match &ins.habits.top {
        Some(h) => {
            let title = match h.impact {
                MistakeImpact::Critical => "FIX ONE THING · CRITICAL",
                MistakeImpact::High => "FIX ONE THING · HIGH IMPACT",
                MistakeImpact::Opportunity => "FIX ONE THING",
            };
            let note = match h.round_pct {
                Some(p) => format!(
                    "{} of {} rounds ({p:.0}%) · {} matches",
                    h.rounds, ins.habits.scored_rounds, h.matches
                ),
                None => format!(
                    "{} of {} rounds · % needs {}",
                    h.rounds,
                    ins.habits.scored_rounds,
                    rounds_need(ins.habits.needs_rounds_for_pct)
                ),
            };
            let col = if h.impact == MistakeImpact::Critical {
                LOSS
            } else {
                ORANGE_HI
            };
            let tip = format!(
                "Ranked highest by impact.\nLatest: {}\nClick to inspect in Review.",
                h.latest_example
            );
            (title, h.title.clone(), col, note, INK2, tip)
        }
        None => {
            let builds = engine::VERIFIED_BUILDS.join(", ");
            let note = if ins.habits.scored_rounds == 0 && ins.habits.unsupported_rounds > 0 {
                format!("Requires build {builds} logs")
            } else if ins.habits.scored_rounds == 0 && ins.habits.older_rule_rounds > 0 {
                format!("Requires v{} coaching rules", engine::RULE_VERSION)
            } else if ins.habits.needs_matches > 0 {
                format!("Needs {}", matches_need(ins.habits.needs_matches))
            } else {
                "No repeat mistake in 2+ matches yet".into()
            };
            (
                "FIX ONE THING",
                "None yet".into(),
                MUTED,
                note,
                MUTED,
                "Requires the same mistake in at least 2 distinct matches.".into(),
            )
        }
    };
    if insight_card(
        ui,
        "i2-habit",
        at(1),
        h_title,
        &h_val,
        h_col,
        &h_note,
        h_note_col,
        Some(&h_tip),
        true,
    ) {
        if let Some(h) = &ins.habits.top {
            app.review_list = Some(nav_list.to_vec());
            app.open_ref(&h.latest, ReviewTab::Mistakes);
        } else {
            app.trend_tab = TrendTab::Repeats;
        }
    }

    // I3: Mistake Trend
    let t = &ins.trend;
    let (t_val, t_col, t_note, t_note_col, t_tip) = match t.verdict {
        Some(v) => {
            let (label, col) = match v {
                TrendVerdict::Improving => ("Improving", WIN),
                TrendVerdict::Steady => ("Steady", INK),
                TrendVerdict::Worsening => ("Worsening", LOSS),
            };
            let (r, p) = (t.recent_rate.unwrap_or(0.0), t.prior_rate.unwrap_or(0.0));
            let scope = if t.window == TimeWindow::Last7Days {
                "last 7d vs prior 7d"
            } else {
                "last 10 vs prior 10"
            };
            (
                label.into(),
                col,
                format!("{r:.1} vs {p:.1} / round · {scope}"),
                INK2,
                format!(
                    "{r:.2} mistakes/round recently vs {p:.2} previously.\nClick to open Repeat Mistakes."
                ),
            )
        }
        None => {
            let (mut note, mut tip) = trend_sample_copy(t);
            if t.overall_rate.is_none() && t.scored_rounds == 0 && t.unsupported_rounds > 0 {
                let builds = engine::VERIFIED_BUILDS.join(", ");
                note = format!("Requires build {builds} logs");
                tip = format!(
                    "{} scored rounds from unsupported WoW builds were excluded from Mistake Trend.",
                    t.unsupported_rounds
                );
            } else if t.overall_rate.is_none() && t.scored_rounds == 0 && t.older_rule_rounds > 0 {
                note = format!("Requires v{} coaching rules", engine::RULE_VERSION);
                tip = format!(
                    "{} scored rounds from older coaching rules were excluded from Mistake Trend.",
                    t.older_rule_rounds
                );
            } else {
                if t.unsupported_rounds > 0 {
                    tip.push_str(&format!(
                        "\n{} scored rounds from unsupported WoW builds excluded.",
                        t.unsupported_rounds
                    ));
                }
                if t.older_rule_rounds > 0 {
                    tip.push_str(&format!(
                        "\n{} scored rounds from older coaching rules excluded.",
                        t.older_rule_rounds
                    ));
                }
            }
            match t.overall_rate {
                Some(rate) => (format!("{rate:.1} / round"), INK, note, MUTED, tip),
                None => ("–".into(), MUTED, note, MUTED, tip),
            }
        }
    };
    if insight_card(
        ui,
        "i3-trend",
        at(2),
        "MISTAKE TREND",
        &t_val,
        t_col,
        &t_note,
        t_note_col,
        Some(&t_tip),
        true,
    ) {
        app.trend_tab = TrendTab::Repeats;
    }
}

/// Row 2: Execution cards — I1 Preventable & First Deaths, I5 Counter Shot Discipline, I6 Control & Trinket Tempo.
fn row_execution(app: &mut App, ui: &mut Ui, ins: &Insights, nav_list: &[usize]) {
    let h = 102.0;
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    let w = (row.width() - 28.0) / 3.0;
    let at = |i: usize| {
        Rect::from_min_size(
            pos2(row.left() + i as f32 * (w + 14.0), row.top()),
            vec2(w, h),
        )
    };

    // I1: Preventable & First Deaths
    let d = &ins.deaths;
    let (d_val, d_col, d_note, d_note_col) = if d.preventable_deaths > 0 {
        let save = d
            .top_missed_save
            .as_ref()
            .map(|(s, _)| s.as_str())
            .unwrap_or("save");
        let note = match d.first_death_pct {
            Some(p) => format!("Top missed: {save} · First death {p:.0}%"),
            None => format!(
                "Top missed: {save} · first death % needs {}",
                rounds_need(d.first_death_needs_rounds)
            ),
        };
        (
            format!("{} with save ready", d.preventable_deaths),
            LOSS,
            note,
            INK2,
        )
    } else if d.own_deaths > 0 {
        match d.first_death_pct {
            Some(p) => {
                let col = if p < 25.0 {
                    WIN
                } else if p < 40.0 {
                    GOLD
                } else {
                    LOSS
                };
                (
                    format!("{p:.0}% first death"),
                    col,
                    format!(
                        "0 of {} with save ready · {} of {} rounds",
                        d.own_deaths, d.first_deaths, d.scored_rounds
                    ),
                    INK2,
                )
            }
            None => (
                format!("0 of {} with save ready", d.own_deaths),
                WIN,
                format!(
                    "First death % needs {}",
                    rounds_need(d.first_death_needs_rounds)
                ),
                MUTED,
            ),
        }
    } else {
        match d.first_death_pct {
            Some(p) => (
                format!("{p:.0}% first death"),
                WIN,
                format!("0 deaths across {} scored rounds", d.scored_rounds),
                INK2,
            ),
            None => (
                "–".into(),
                MUTED,
                format!(
                    "0 deaths · needs {}",
                    rounds_need(d.first_death_needs_rounds)
                ),
                MUTED,
            ),
        }
    };
    let d_target = d.latest_preventable.as_ref().or(d.latest_death.as_ref());
    let mut d_tip = format!(
        "{} own deaths ({} with a matching save ready). First death in {} of {} scored rounds.",
        d.own_deaths, d.preventable_deaths, d.first_deaths, d.scored_rounds
    );
    if let Some((spec, n)) = &d.top_lethal_spec {
        d_tip.push_str(&format!("\nTop lethal enemy spec: {spec} ({n})."));
    }
    if d_target.is_some() {
        d_tip.push_str("\nClick to open the latest death in Review.");
    }
    if insight_card(
        ui,
        "i1-deaths",
        at(0),
        "PREVENTABLE & FIRST DEATHS",
        &d_val,
        d_col,
        &d_note,
        d_note_col,
        Some(&d_tip),
        d_target.is_some(),
    ) && let Some(target) = d_target
    {
        app.review_list = Some(nav_list.to_vec());
        app.open_ref(target, ReviewTab::Deaths);
    }

    // I5: Counter Shot / Interrupt Discipline
    let k = &ins.kicks;
    let k_title = match &k.spell_name {
        Some(s) => format!("{} DISCIPLINE", s.to_uppercase()),
        None => "INTERRUPT DISCIPLINE".into(),
    };
    let (k_val, k_col, k_note, k_note_col) = match k.accuracy_pct {
        Some(p) => {
            let col = if p >= 75.0 {
                WIN
            } else if p >= 60.0 {
                GOLD
            } else {
                LOSS
            };
            let mut note = format!(
                "{}/{} landed · {} Precog",
                k.landed, k.attempts, k.precog_misses
            );
            if let Some((cast, _)) = &k.top_late_cast {
                note.push_str(&format!(" · Late: {cast}"));
            }
            (format!("{p:.0}%"), col, note, INK2)
        }
        None if k.attempts > 0 => (
            format!("{}/{} landed", k.landed, k.attempts),
            INK,
            kick_accuracy_need(k.needs_rounds, k.needs_attempts),
            MUTED,
        ),
        None if k.attempts == 0 && k.older_rule_rounds > 0 => (
            "–".into(),
            MUTED,
            format!("Requires v{} coaching rules", engine::RULE_VERSION),
            MUTED,
        ),
        None => (
            "–".into(),
            MUTED,
            format!("Needs {} with kicks", rounds_need(k.needs_rounds)),
            MUTED,
        ),
    };
    let mut k_tip = format!(
        "{} of {} kicks interrupted a cast across {} rounds ({} gave Precognition).",
        k.landed, k.attempts, k.rounds_with_kicks, k.precog_misses
    );
    if k.older_rule_rounds > 0 {
        k_tip.push_str(&format!(
            "\n{} scored rounds from older coaching rules excluded.",
            k.older_rule_rounds
        ));
    }
    if k.possible_count > 0 {
        k_tip.push_str(&format!(
            "\n{} line-of-sight uncertain prompts kept out of accuracy.",
            k.possible_count
        ));
    }
    if k.latest_miss.is_some() {
        k_tip.push_str("\nClick to open the latest missed kick in Review.");
    }
    if insight_card(
        ui,
        "i5-kicks",
        at(1),
        &k_title,
        &k_val,
        k_col,
        &k_note,
        k_note_col,
        Some(&k_tip),
        k.latest_miss.is_some(),
    ) && let Some(target) = &k.latest_miss
    {
        app.review_list = Some(nav_list.to_vec());
        app.open_ref(target, ReviewTab::Mistakes);
    }

    // I6: Control & Trinket Tempo
    let tp = &ins.tempo;
    let (tp_val, tp_col, tp_note, tp_note_col) = match tp.avg_control_ready_pct {
        Some(p) => {
            let col = if p < 40.0 {
                WIN
            } else if p < 60.0 {
                GOLD
            } else {
                ORANGE_HI
            };
            let held = tp
                .most_held_spell
                .as_ref()
                .map(|(s, _)| s.as_str())
                .unwrap_or("–");
            (
                format!("{p:.0}% CC ready"),
                col,
                format!(
                    "Most held: {held} · {} Medallion→CC (<6s)",
                    tp.medallion_cc_within_6s
                ),
                INK2,
            )
        }
        None if tp.valid_rounds == 0 && tp.unsupported_rounds > 0 => (
            "–".into(),
            MUTED,
            format!(
                "Requires build {} readiness logs",
                engine::VERIFIED_BUILDS.join(", ")
            ),
            MUTED,
        ),
        None if tp.valid_rounds == 0 && tp.older_rule_rounds > 0 => (
            "–".into(),
            MUTED,
            format!("Requires v{} coaching rules", engine::RULE_VERSION),
            MUTED,
        ),
        None => (
            "–".into(),
            MUTED,
            format!("Needs {}", rounds_need(tp.needs_rounds)),
            MUTED,
        ),
    };
    let mut tp_tip = match &tp.most_held_spell {
        Some((spell, sp)) => format!(
            "Core control spells sat ready unused for {:.0}% of active combat ({} valid rounds).\nMost held: {spell} ({sp:.0}%). {} of {} Medallions met new control within 6 s.\nClick to open Cooldown & CC Charts.",
            tp.avg_control_ready_pct.unwrap_or(0.0),
            tp.valid_rounds,
            tp.medallion_cc_within_6s,
            tp.medallion_uses
        ),
        None => format!(
            "Requires 5 scored rounds on build {} with control cooldown estimates.",
            engine::VERIFIED_BUILDS.join(", ")
        ),
    };
    if tp.older_rule_rounds > 0 {
        tp_tip.push_str(&format!(
            "\n{} scored rounds from older coaching rules excluded.",
            tp.older_rule_rounds
        ));
    }
    if insight_card(
        ui,
        "i6-tempo",
        at(2),
        "CONTROL & TRINKET TEMPO",
        &tp_val,
        tp_col,
        &tp_note,
        tp_note_col,
        Some(&tp_tip),
        true,
    ) {
        app.trend_tab = TrendTab::Charts;
    }
}

const PIP_W: f32 = 15.0;
const PIP_GAP: f32 = 2.0;
const SHUFFLE_W: f32 = 6.0 * PIP_W + 5.0 * PIP_GAP + 8.0; // 108px

fn shuffle_group_pips(
    ui: &mut Ui,
    p: &egui::Painter,
    grp: Rect,
    i: usize,
    orig: usize,
    m: &Match,
    grp_tip: &str,
) -> Option<(usize, Option<usize>)> {
    p.rect_filled(grp, 4.0, WELL);
    p.rect_stroke(grp, 4.0, Stroke::new(1.0, BORDER), StrokeKind::Inside);

    // Register the full-group fallback hit area first so the individual logged
    // round pips registered afterward take click priority in egui's hit test.
    let grp_resp = ui
        .interact(grp, ui.scope_id().with(("rec-grp", i)), Sense::click())
        .on_hover_text(grp_tip)
        .on_hover_cursor(egui::CursorIcon::PointingHand);

    let mut pip_clicked = None;
    for ri in 0..6 {
        let pr = Rect::from_min_size(
            pos2(
                grp.left() + 4.0 + ri as f32 * (PIP_W + PIP_GAP),
                grp.top() + 3.0,
            ),
            vec2(PIP_W, 20.0),
        );
        if let Some(round) = m.rounds.get(ri) {
            let ro = round_outcome(round);
            let (fg, bg, edge) = outcome_colors(ro);
            let letter = match ro {
                Outcome::Win => "W",
                Outcome::Loss => "L",
                Outcome::Draw => "D",
                Outcome::Unknown => "?",
            };
            let pr_resp = ui
                .interact(pr, ui.scope_id().with(("rec-pip", i, ri)), Sense::click())
                .on_hover_text(format!("{grp_tip} (R{} {})", ri + 1, outcome_word(ro)))
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let bd = if pr_resp.hovered() { ORANGE_HI } else { edge };
            p.rect_filled(pr, 2.0, bg);
            p.rect_stroke(pr, 2.0, Stroke::new(1.0, bd), StrokeKind::Inside);
            p.text(pr.center(), Align2::CENTER_CENTER, letter, monob(10.5), fg);
            if pr_resp.clicked() {
                pip_clicked = Some(ri);
            }
        } else {
            p.rect_filled(pr, 2.0, SURFACE);
            p.rect_stroke(pr, 2.0, Stroke::new(1.0, ROW_LINE), StrokeKind::Inside);
            p.text(pr.center(), Align2::CENTER_CENTER, "·", mono(10.5), MUTED);
        }
    }

    if let Some(ri) = pip_clicked {
        Some((orig, Some(ri)))
    } else if grp_resp.clicked() {
        Some((orig, None))
    } else {
        None
    }
}

/// Oldest to newest: single W/L pills for 3v3/2v2, compact 6-pip grouped strips for Shuffle.
/// Left-aligned tiles immediately beside the header summary keep the horizontal gap `<= 160 px`
/// at `1440x900` (Ticket 06, Variant A).
fn recent(app: &mut App, ui: &mut Ui, indices: &[usize], nav_list: &[usize]) {
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 64.0), Sense::hover());
    let p = ui.painter().clone();
    p.rect_filled(row, 8.0, SURFACE);
    p.rect_stroke(row, 8.0, Stroke::new(1.0, BORDER), StrokeKind::Inside);

    const ARENA_W: f32 = 34.0;
    const ITEM_GAP: f32 = 8.0;
    let left_x = row.left() + 18.0;
    let tiles_left = row.left() + 296.0;
    let tiles_right = row.right() - 18.0;
    let budget = (tiles_right - tiles_left).max(120.0);

    let item_w = |m: &Match| if is_shuffle(m) { SHUFFLE_W } else { ARENA_W };
    let mut take = 0usize;
    let mut used = 0.0f32;
    for &orig in indices.iter().rev() {
        let m = &app.report.matches[orig];
        let w = item_w(m);
        let add = if take == 0 { w } else { w + ITEM_GAP };
        if take > 0 && used + add > budget {
            break;
        }
        used += add;
        take += 1;
    }
    let skip = indices.len().saturating_sub(take);
    let shown = &indices[skip..];

    let mut recent_w = 0usize;
    let mut recent_l = 0usize;
    let mut linked_count = 0usize;
    for &orig in shown {
        let m = &app.report.matches[orig];
        if app.replays.matched_for(&m.id).is_some() {
            linked_count += 1;
        }
        if is_shuffle(m) {
            let (w, l) = round_counts(m);
            recent_w += w;
            recent_l += l;
        } else {
            match outcome(m) {
                Outcome::Win => recent_w += 1,
                Outcome::Loss => recent_l += 1,
                _ => {}
            }
        }
    }

    p.text(
        pos2(left_x, row.top() + 22.0),
        Align2::LEFT_CENTER,
        "RECENT MATCHES (OLDEST → NEWEST)",
        semi(11.5),
        MUTED,
    );
    let sub_text = if linked_count > 0 {
        format!(
            "{recent_w}W–{recent_l}L recent · {linked_count}/{} replay linked",
            shown.len()
        )
    } else {
        "Click a match or Shuffle round pip to inspect".to_string()
    };
    text_fit(
        &p,
        pos2(left_x, row.top() + 43.0),
        Align2::LEFT_CENTER,
        &sub_text,
        body(12.0),
        INK2,
        (tiles_left - left_x - 16.0).max(120.0),
    );
    p.vline(
        tiles_left - 12.0,
        (row.top() + 12.0)..=(row.bottom() - 12.0),
        Stroke::new(1.0, ROW_LINE),
    );

    let mut x = tiles_left;
    let mut open: Option<(usize, Option<usize>)> = None;

    for (i, &orig) in shown.iter().enumerate() {
        let m = &app.report.matches[orig];
        let (day, _, time) = date_parts(&m.date);
        let has_replay = app.replays.matched_for(&m.id).is_some();
        let replay_note = if has_replay { " · Local replay" } else { "" };
        if is_shuffle(m) {
            let grp = Rect::from_min_size(pos2(x, row.center().y - 13.0), vec2(SHUFFLE_W, 26.0));
            let (w, l) = round_counts(m);
            let span = if m.rounds.len() == 6 {
                "R1–R6".to_string()
            } else {
                format!("{} of 6 logged", m.rounds.len())
            };
            let grp_tip = format!("{} · {w}–{l} · {span} · {day} {time}{replay_note}", m.map);
            if let Some(hit) = shuffle_group_pips(ui, &p, grp, i, orig, m, &grp_tip) {
                open = Some(hit);
            }
            if has_replay {
                p.circle_filled(pos2(grp.right() - 2.0, grp.top() + 2.0), 3.0, INFO);
            }
            x += SHUFFLE_W + ITEM_GAP;
        } else {
            let r = Rect::from_min_size(pos2(x, row.center().y - 11.0), vec2(ARENA_W, 22.0));
            let o = outcome(m);
            let (fg, bg, edge) = outcome_colors(o);
            let letter = match o {
                Outcome::Win => "W",
                Outcome::Loss => "L",
                Outcome::Draw => "D",
                Outcome::Unknown => "?",
            };
            pill(&p, r, letter, monob(11.5), fg, bg, edge);
            if has_replay {
                p.circle_filled(pos2(r.right() - 2.0, r.top() + 2.0), 3.0, INFO);
            }
            if ui
                .interact(r, ui.scope_id().with(("recent", i)), Sense::click())
                .on_hover_text(format!("{} · {day} {time}{replay_note}", m.map))
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                open = Some((orig, None));
            }
            x += ARENA_W + ITEM_GAP;
        }
    }
    if let Some((i, ri)) = open {
        app.review_list = Some(nav_list.to_vec());
        match ri {
            Some(r) => app.open_round(i, r),
            None => app.open(i),
        }
    }
}

fn tabs(app: &mut App, ui: &mut Ui, cache: &TrendsCache, nav_list: &[usize]) {
    let ins = &cache.insights;
    let rec = &cache.records;
    card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for (tab, name) in [
                (TrendTab::Repeats, "Repeat Mistakes"),
                (TrendTab::Matchups, "Matchups"),
                (TrendTab::Maps, "Maps"),
                (TrendTab::Charts, "Cooldown & CC Charts"),
            ] {
                if chip(ui, name, app.trend_tab == tab) {
                    app.trend_tab = tab;
                }
            }
            if app.trend_tab == TrendTab::Matchups {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if chip(ui, "By Class", !app.matchup_by_spec) {
                        app.matchup_by_spec = false;
                    }
                    if chip(ui, "By Spec", app.matchup_by_spec) {
                        app.matchup_by_spec = true;
                    }
                });
            }
        });
        ui.add_space(8.0);
        match app.trend_tab {
            TrendTab::Repeats => repeat_list(
                app,
                ui,
                ins.habits.scored_rounds,
                &ins.habits.rows,
                &ins.shuffle_repeats,
                nav_list,
            ),
            TrendTab::Matchups => {
                if app.matchup_by_spec {
                    spec_table(app, ui, &ins.matchups.by_spec);
                } else {
                    table(app, ui, "Enemy class", &rec.enemy_class);
                }
            }
            TrendTab::Maps => table(app, ui, "Map", &rec.map),
            TrendTab::Charts => charts(app, ui, &cache.unused_points, &cache.cc_points, nav_list),
        }
    });
}

fn repeat_list(
    app: &mut App,
    ui: &mut Ui,
    scored_rounds: usize,
    rows: &[HabitRow],
    shuffle_repeats: &[ShuffleRepeat],
    nav_list: &[usize],
) {
    if rows.is_empty() && shuffle_repeats.is_empty() {
        wrapped(
            ui,
            "Nothing has repeated across two or more matches yet.",
            body(14.0),
            INK2,
        );
        return;
    }
    let mut open: Option<engine::RoundRef> = None;
    for (i, r) in rows.iter().enumerate() {
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 64.0), Sense::click());
        ui.add_space(6.0);
        let p = ui.painter();
        let color = if i == 0 && r.impact != MistakeImpact::Critical {
            ORANGE_HI
        } else {
            impact_color(r.impact)
        };
        p.rect_filled(rect, 6.0, if resp.hovered() { SURFACE2 } else { WELL });
        p.rect_filled(
            Rect::from_min_size(
                pos2(rect.left() + 1.0, rect.top() + 5.0),
                vec2(3.0, (rect.height() - 10.0).max(0.0)),
            ),
            1.5,
            color,
        );
        let count = p.text(
            pos2(rect.right() - 20.0, rect.center().y - 10.0),
            Align2::RIGHT_CENTER,
            format!("{} of {scored_rounds} rounds", r.rounds),
            monob(13.5),
            color,
        );
        let sub = match r.round_pct {
            Some(pct) => format!("{pct:.0}% of rounds · {} matches", r.matches),
            None => format!("{} matches · % from 10 rounds", r.matches),
        };
        p.text(
            pos2(rect.right() - 20.0, rect.center().y + 12.0),
            Align2::RIGHT_CENTER,
            sub,
            mono(11.5),
            MUTED,
        );
        let room = count.left() - rect.left() - 36.0;
        let impact_label = match r.impact {
            MistakeImpact::Critical => "CRITICAL",
            MistakeImpact::High => "HIGH IMPACT",
            MistakeImpact::Opportunity => "OPPORTUNITY",
        };
        let badge_g = p.layout_no_wrap(impact_label.into(), monob(10.5), color);
        let badge_w = badge_g.size().x + 12.0;
        let title_r = text_fit(
            p,
            pos2(rect.left() + 20.0, rect.center().y - 10.0),
            Align2::LEFT_CENTER,
            &r.title,
            semi(14.5),
            INK,
            (room - badge_w - 10.0).max(80.0),
        );
        let badge_r = Rect::from_min_size(
            pos2(title_r.right() + 10.0, title_r.center().y - 9.0),
            vec2(badge_w, 18.0),
        );
        let mut right_after_badge = title_r.right();
        if badge_r.right() <= count.left() - 12.0 {
            p.rect_filled(badge_r, 3.0, color.gamma_multiply(0.14));
            p.galley(badge_r.center() - badge_g.size() / 2.0, badge_g, color);
            right_after_badge = badge_r.right();
        }
        let has_replay = app.replays.matched_for(&r.latest.match_id).is_some();
        if has_replay {
            let rg = p.layout_no_wrap("▶ Replay".into(), semi(10.5), INFO);
            let rw = rg.size().x + 12.0;
            let rr = Rect::from_min_size(
                pos2(right_after_badge + 8.0, title_r.center().y - 9.0),
                vec2(rw, 18.0),
            );
            if rr.right() <= count.left() - 12.0 {
                pill(
                    p,
                    rr,
                    "▶ Replay",
                    semi(10.5),
                    INFO,
                    INFO.gamma_multiply(0.12),
                    INFO.gamma_multiply(0.45),
                );
            }
        }
        text_fit(
            p,
            pos2(rect.left() + 20.0, rect.center().y + 12.0),
            Align2::LEFT_CENTER,
            &format!("Latest: {}", r.latest_example),
            body(12.5),
            INK2,
            room,
        );
        if resp
            .on_hover_text("Open the latest round with this mistake")
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
        {
            open = Some(r.latest.clone());
        }
    }
    if !shuffle_repeats.is_empty() {
        ui.add_space(6.0);
        ui.label(
            RichText::new("SAME MISTAKE ACROSS SHUFFLE ROUNDS")
                .font(semi(11.5))
                .color(MUTED),
        );
        ui.add_space(4.0);
        for sr in shuffle_repeats {
            let (rect, resp) =
                ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::click());
            ui.add_space(5.0);
            let p = ui.painter();
            p.rect_filled(rect, 6.0, if resp.hovered() { SURFACE2 } else { WELL });
            p.rect_filled(
                Rect::from_min_size(
                    pos2(rect.left() + 1.0, rect.top() + 5.0),
                    vec2(3.0, (rect.height() - 10.0).max(0.0)),
                ),
                1.5,
                ORANGE_HI,
            );
            let right_text = format!("{} of {} rounds", sr.rounds_hit, sr.total_rounds);
            let count = p.text(
                pos2(rect.right() - 20.0, rect.center().y),
                Align2::RIGHT_CENTER,
                right_text,
                monob(13.0),
                ORANGE_HI,
            );
            let room = count.left() - rect.left() - 36.0;
            let sr_has_replay = app.replays.matched_for(&sr.latest.match_id).is_some();
            let title_r = text_fit(
                p,
                pos2(rect.left() + 20.0, rect.center().y - 9.0),
                Align2::LEFT_CENTER,
                &sr.title,
                semi(13.5),
                INK,
                if sr_has_replay {
                    (room - 72.0).max(80.0)
                } else {
                    room
                },
            );
            if sr_has_replay {
                let rg = p.layout_no_wrap("▶ Replay".into(), semi(10.5), INFO);
                let rw = rg.size().x + 12.0;
                let rr = Rect::from_min_size(
                    pos2(title_r.right() + 8.0, title_r.center().y - 9.0),
                    vec2(rw, 18.0),
                );
                if rr.right() <= count.left() - 12.0 {
                    pill(
                        p,
                        rr,
                        "▶ Replay",
                        semi(10.5),
                        INFO,
                        INFO.gamma_multiply(0.12),
                        INFO.gamma_multiply(0.45),
                    );
                }
            }
            let sub = if sr.consecutive_end {
                format!("{} · happened in both final rounds", sr.map)
            } else {
                format!("{} · repeated across one Shuffle lobby", sr.map)
            };
            text_fit(
                p,
                pos2(rect.left() + 20.0, rect.center().y + 10.0),
                Align2::LEFT_CENTER,
                &sub,
                body(12.0),
                INK2,
                room,
            );
            if resp
                .on_hover_text("Open the latest round of this Shuffle repeat")
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                open = Some(sr.latest.clone());
            }
        }
    }
    if let Some(target) = open {
        app.review_list = Some(nav_list.to_vec());
        app.open_ref(&target, ReviewTab::Mistakes);
    }
}

/// Enemy spec matchups with first-death counts. Groups under five rounds stay collapsed.
fn spec_table(app: &mut App, ui: &mut Ui, rows: &[MatchupRow]) {
    let low = rows.iter().filter(|r| r.score.n < LOW).count();
    let line = |ui: &mut Ui,
                name: &str,
                record: &str,
                pct: &str,
                deaths: &str,
                color: Color32,
                tip: Option<String>| {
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
            pos2(rect.left() + 4.0, y),
            Align2::LEFT_CENTER,
            name,
            semi(13.5),
            color,
            rect.width() - 320.0,
        );
        p.text(
            pos2(rect.right() - 210.0, y),
            Align2::RIGHT_CENTER,
            record,
            monob(13.0),
            color,
        );
        p.text(
            pos2(rect.right() - 120.0, y),
            Align2::RIGHT_CENTER,
            pct,
            mono(12.5),
            INK2,
        );
        p.text(
            pos2(rect.right() - 8.0, y),
            Align2::RIGHT_CENTER,
            deaths,
            mono(12.5),
            MUTED,
        );
        if let Some(t) = tip {
            resp.on_hover_text(t);
        }
    };
    ui.spacing_mut().item_spacing.y = 0.0;
    line(ui, "ENEMY SPEC", "W–L", "WON", "FIRST DEATH", MUTED, None);
    let shown: Vec<&MatchupRow> = rows
        .iter()
        .filter(|r| app.show_low || r.score.n >= LOW)
        .collect();
    let mut any_withheld = false;
    if shown.is_empty() {
        ui.add_space(6.0);
        wrapped(
            ui,
            "No enemy spec has 5 scored rounds yet.",
            body(13.5),
            INK2,
        );
    } else {
        for r in shown {
            let pct = r.score.win_pct.map_or("–".into(), |p| format!("{p:.0}%"));
            let tip = r.score.win_pct.is_none().then(|| {
                any_withheld = true;
                format!(
                    "Win % unlocks at 10 scored rounds ({} more needed).",
                    rounds_need(10usize.saturating_sub(r.score.n))
                )
            });
            line(
                ui,
                &r.spec,
                &format!("{}–{}", r.score.wins, r.score.losses),
                &pct,
                &format!("{}/{}", r.first_deaths, r.score.n),
                class_color(&r.class),
                tip,
            );
        }
    }
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        if low > 0 {
            let text = if app.show_low {
                "Hide low-sample rows".to_string()
            } else {
                format!("Show low-sample ({low} under {LOW} rounds)")
            };
            if chip(ui, &text, app.show_low) {
                app.show_low = !app.show_low;
            }
        }
        if any_withheld {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new("Win % unlocks at 10 scored rounds.")
                        .font(body(12.0))
                        .color(MUTED),
                );
            });
        }
    });
}

/// Wins and losses per group. Groups under five rounds stay hidden until asked for.
fn table(app: &mut App, ui: &mut Ui, what: &str, rows: &BTreeMap<String, Score>) {
    let mut list: Vec<(&String, &Score)> = rows.iter().collect();
    list.sort_by_key(|(_, s)| std::cmp::Reverse(s.n));
    let low = list.iter().filter(|(_, s)| s.n < LOW).count();
    let line = |ui: &mut Ui, name: &str, record: &str, pct: &str, color, tip: Option<String>| {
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
            pos2(rect.left() + 4.0, y),
            Align2::LEFT_CENTER,
            name,
            semi(13.5),
            color,
            rect.width() - 220.0,
        );
        p.text(
            pos2(rect.right() - 110.0, y),
            Align2::RIGHT_CENTER,
            record,
            monob(13.0),
            color,
        );
        p.text(
            pos2(rect.right() - 8.0, y),
            Align2::RIGHT_CENTER,
            pct,
            mono(12.5),
            INK2,
        );
        if let Some(t) = tip {
            resp.on_hover_text(t);
        }
    };
    ui.spacing_mut().item_spacing.y = 0.0;
    line(ui, &what.to_uppercase(), "W–L", "WON", MUTED, None);
    let mut any_withheld = false;
    for (name, s) in list.iter().filter(|(_, s)| app.show_low || s.n >= LOW) {
        let color = if what == "Enemy class" {
            class_color(name)
        } else {
            INK
        };
        let pct = s.win_pct.map_or("–".into(), |p| format!("{p:.0}%"));
        let tip = s.win_pct.is_none().then(|| {
            any_withheld = true;
            format!(
                "Win % unlocks at 10 scored rounds ({} more needed).",
                rounds_need(10usize.saturating_sub(s.n))
            )
        });
        line(
            ui,
            name,
            &format!("{}–{}", s.wins, s.losses),
            &pct,
            color,
            tip,
        );
    }
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        if low > 0 {
            let text = if app.show_low {
                "Hide low-sample rows".to_string()
            } else {
                format!("Show low-sample ({low} under {LOW} rounds)")
            };
            if chip(ui, &text, app.show_low) {
                app.show_low = !app.show_low;
            }
        }
        if any_withheld {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new("Win % unlocks at 10 scored rounds.")
                        .font(body(12.0))
                        .color(MUTED),
                );
            });
        }
    });
}

/// One dot per match, oldest to newest.
fn chart(ui: &mut Ui, title: &str, hint: &str, points: &[(usize, f64, String)]) -> Option<usize> {
    ui.label(RichText::new(title).font(semi(13.5)).color(INK));
    ui.label(RichText::new(hint).font(body(12.0)).color(MUTED));
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 110.0), Sense::hover());
    let p = ui.painter().clone();
    p.rect_filled(rect, 4.0, WELL);
    let top = points.iter().map(|x| x.1).fold(1.0, f64::max);
    let plot = rect.shrink2(vec2(36.0, 12.0));
    p.text(
        pos2(rect.left() + 6.0, plot.top()),
        Align2::LEFT_CENTER,
        format!("{top:.0}%"),
        mono(10.5),
        MUTED,
    );
    p.text(
        pos2(rect.left() + 6.0, plot.bottom()),
        Align2::LEFT_CENTER,
        "0%",
        mono(10.5),
        MUTED,
    );
    let mut open = None;
    let step = plot.width() / points.len().max(1) as f32;
    let mut last = None;
    for (i, (index, value, tip)) in points.iter().enumerate() {
        let c = pos2(
            plot.left() + step * (i as f32 + 0.5),
            plot.bottom() - plot.height() * (*value / top) as f32,
        );
        if let Some(l) = last {
            p.line_segment([l, c], Stroke::new(1.0, BORDER_HI));
        }
        last = Some(c);
        p.circle_filled(c, 4.0, GOLD);
        if ui
            .interact(
                Rect::from_center_size(c, vec2(14.0, 14.0)),
                ui.scope_id().with((title, i)),
                Sense::click(),
            )
            .on_hover_text(tip)
            .clicked()
        {
            open = Some(*index);
        }
    }
    open
}

fn charts(
    app: &mut App,
    ui: &mut Ui,
    unused: &[(usize, f64, String)],
    cc: &[(usize, f64, String)],
    nav_list: &[usize],
) {
    let a = chart(
        ui,
        "Major cooldowns left ready",
        "Offense and control of 30 s or longer. Lower is better.",
        unused,
    );
    ui.add_space(10.0);
    let b = chart(
        ui,
        "Time in crowd control",
        "Share of each match. Lower is better.",
        cc,
    );
    if let Some(i) = a.or(b) {
        app.review_list = Some(nav_list.to_vec());
        app.open(i);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::{Round, TrendInsight};

    #[test]
    fn kick_accuracy_need_shows_single_and_both_requirements() {
        // Both requirements positive (e.g. Assassination Rogue 0/1: 2 rounds and 4 kicks missing).
        assert_eq!(
            kick_accuracy_need(2, 4),
            "Accuracy % needs 2 more rounds and 4 more kicks"
        );
        assert_eq!(
            kick_accuracy_need(1, 1),
            "Accuracy % needs 1 more round and 1 more kick"
        );
        // Single missing requirement.
        assert_eq!(kick_accuracy_need(1, 0), "Accuracy % needs 1 more round");
        assert_eq!(kick_accuracy_need(0, 2), "Accuracy % needs 2 more kicks");
        assert_eq!(kick_accuracy_need(0, 0), "");
    }

    #[test]
    fn trend_sample_copy_distinguishes_7d_weekly_samples_from_all() {
        let t_7d = TrendInsight {
            scored_rounds: 9,
            total_mistakes: 10,
            overall_rate: Some(10.0 / 9.0),
            needs_rounds_for_rate: 0,
            verdict: None,
            recent_rounds: 9,
            prior_rounds: 2,
            needs_rounds_for_verdict: 9,
            window: TimeWindow::Last7Days,
            ..Default::default()
        };
        let (note_7d, tip_7d) = trend_sample_copy(&t_7d);
        assert_eq!(note_7d, "9/10 this week, 2/10 prior week");
        assert!(tip_7d.contains("9/10"));
        assert!(tip_7d.contains("2/10"));
        assert!(
            !tip_7d.contains("20 scored rounds"),
            "7d tooltip must not promise a verdict at 20 total rounds: {tip_7d}"
        );

        let t_all = TrendInsight {
            scored_rounds: 11,
            total_mistakes: 13,
            overall_rate: Some(13.0 / 11.0),
            needs_rounds_for_rate: 0,
            verdict: None,
            recent_rounds: 10,
            prior_rounds: 1,
            needs_rounds_for_verdict: 9,
            window: TimeWindow::All,
            ..Default::default()
        };
        let (note_all, tip_all) = trend_sample_copy(&t_all);
        assert_eq!(note_all, "Trend needs 9 more rounds");
        assert!(tip_all.contains("20 scored rounds"));

        // Below 5-round rate gate in 7 Days also clarifies weekly requirements.
        let t_7d_low = TrendInsight {
            scored_rounds: 4,
            total_mistakes: 3,
            overall_rate: None,
            needs_rounds_for_rate: 1,
            verdict: None,
            recent_rounds: 4,
            prior_rounds: 2,
            needs_rounds_for_verdict: 14,
            window: TimeWindow::Last7Days,
            ..Default::default()
        };
        let (note_low, tip_low) = trend_sample_copy(&t_7d_low);
        assert_eq!(note_low, "Needs 1 more round");
        assert!(tip_low.contains("4/10") && tip_low.contains("2/10"));
        assert!(!tip_low.contains("20 scored rounds"));
    }

    #[test]
    fn recent_shuffle_pips_route_clicks_to_exact_round() {
        let mk_round = |result| Round {
            complete: true,
            result,
            ..Default::default()
        };
        let m = Match {
            id: "shuf-1".into(),
            bracket: "Shuffle".into(),
            map: "Mugambala".into(),
            rounds: vec![
                mk_round(Outcome::Loss),
                mk_round(Outcome::Loss),
                mk_round(Outcome::Win),
                mk_round(Outcome::Win),
                mk_round(Outcome::Win),
                mk_round(Outcome::Win),
            ],
            ..Default::default()
        };
        let grp = Rect::from_min_size(pos2(20.0, 20.0), vec2(SHUFFLE_W, 26.0));
        let pip_center = |ri: usize| {
            pos2(
                grp.left() + 4.0 + ri as f32 * (PIP_W + PIP_GAP) + PIP_W * 0.5,
                grp.top() + 3.0 + 10.0,
            )
        };

        let click_at = |target: egui::Pos2, match_ref: &Match| -> Option<(usize, Option<usize>)> {
            let ctx = egui::Context::default();
            let mut result = None;
            let run_frame = |events: Vec<egui::Event>, out: &mut Option<(usize, Option<usize>)>| {
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 200.0))),
                    events,
                    ..Default::default()
                };
                let mut full = ctx.run_ui(raw, |ui| {
                    let p = ui.painter().clone();
                    if let Some(hit) =
                        shuffle_group_pips(ui, &p, grp, 0, 7, match_ref, "Mugambala · 4–2")
                    {
                        *out = Some(hit);
                    }
                });
                full.textures_delta.clear();
            };
            // Frame 1: register hit regions.
            run_frame(vec![egui::Event::PointerMoved(target)], &mut result);
            // Frame 2: press at target.
            run_frame(
                vec![
                    egui::Event::PointerMoved(target),
                    egui::Event::PointerButton {
                        pos: target,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                &mut result,
            );
            // Frame 3: release at target (triggers clicked()).
            run_frame(
                vec![
                    egui::Event::PointerMoved(target),
                    egui::Event::PointerButton {
                        pos: target,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                &mut result,
            );
            result
        };

        // Clicking R2 (index 1) and R3 (index 2) routes to those exact rounds, not None (match default).
        assert_eq!(click_at(pip_center(1), &m), Some((7, Some(1))));
        assert_eq!(click_at(pip_center(2), &m), Some((7, Some(2))));

        // Clicking an unlogged pip slot on a partial lobby falls back to opening the match (None).
        let mut partial = m.clone();
        partial.rounds.truncate(2);
        assert_eq!(click_at(pip_center(4), &partial), Some((7, None)));
    }
}
