//! The Matches tab: bracket rail, one filter row, and match rows grouped by day.
use crate::{
    app::{App, MatchListItem, MatchesCache, outcome},
    draw::*,
    theme::*,
    util::*,
};
use eframe::egui::{self, Align2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use engine::{Match, Outcome};

pub const RAIL_W: f32 = 216.0;
pub(crate) const ROW_H: f32 = 68.0;
pub(crate) const SHUFFLE_ROW_H: f32 = 96.0;

pub fn show(app: &mut App, ui: &mut Ui) {
    let cache = app.ensure_matches_cache();
    let full = ui.available_rect_before_wrap();
    let rail = Rect::from_min_size(full.min, vec2(RAIL_W, full.height()));
    ui.painter().rect_filled(rail, 0.0, RAIL);
    ui.painter()
        .vline(rail.right(), rail.y_range(), Stroke::new(1.0, BORDER));
    at(ui, rail, |ui| shelf(app, ui, &cache));
    let main = Rect::from_min_max(
        pos2(rail.right() + 32.0, full.top() + 18.0),
        pos2(full.right() - 30.0, full.bottom()),
    );
    at(ui, main, |ui| {
        filters(app, ui, &cache);
        ui.add_space(10.0);
        let stale = app.stale_rounds();
        if stale > 0 {
            wrapped(ui, &app.stale_text(stale), body(12.5), GOLD);
            ui.add_space(8.0);
        }
        list(app, ui, &cache);
    });
}

fn shelf(app: &mut App, ui: &mut Ui, cache: &MatchesCache) {
    let area = ui.max_rect();
    let p = ui.painter().clone();
    p.text(
        area.min + vec2(24.0, 27.0),
        Align2::LEFT_CENTER,
        "BRACKETS",
        semi(12.0),
        MUTED,
    );
    let mut y = area.top() + 44.0;
    for (i, (which, name, n)) in cache.shelf_items.iter().enumerate() {
        let r = Rect::from_min_size(pos2(area.left() + 14.0, y), vec2(area.width() - 29.0, 36.0));
        y += 40.0;
        let resp = ui
            .interact(r, ui.scope_id().with(("shelf", i)), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let on = &app.filters.shelf == which;
        if on || resp.hovered() {
            p.rect_filled(r, 6.0, SURFACE);
        }
        if on {
            p.rect_filled(
                Rect::from_min_size(r.min, vec2(3.0, r.height())),
                1.0,
                ORANGE,
            );
        }
        p.text(
            pos2(r.left() + 15.0, r.center().y),
            Align2::LEFT_CENTER,
            name,
            semi(13.5),
            if on { INK } else { INK2 },
        );
        p.text(
            pos2(r.right() - 12.0, r.center().y),
            Align2::RIGHT_CENTER,
            n.to_string(),
            monob(12.0),
            if on { ORANGE_HI } else { MUTED },
        );
        if resp.clicked() {
            app.filters.shelf = which.clone();
        }
    }
    let rec = &cache.spec_record;
    if rec.n == 0 {
        return;
    }
    let base = area.bottom() - 70.0;
    p.hline(
        area.left() + 14.0..=area.right() - 15.0,
        base,
        Stroke::new(1.0, BORDER),
    );
    p.text(
        pos2(area.left() + 22.0, base + 23.0),
        Align2::LEFT_CENTER,
        cache.spec_record_title.to_uppercase(),
        body(12.0),
        MUTED,
    );
    let r = p.text(
        pos2(area.left() + 22.0, base + 49.0),
        Align2::LEFT_CENTER,
        format!("{}–{}", rec.wins, rec.losses),
        monob(19.0),
        INK,
    );
    p.text(
        pos2(r.right() + 14.0, base + 51.0),
        Align2::LEFT_CENTER,
        format!("{} rounds", rec.n),
        mono(12.5),
        INK2,
    );
}

fn combo(ui: &mut Ui, id: &str, text: &str, add: impl FnOnce(&mut Ui)) {
    egui::ComboBox::from_id_salt(id)
        .selected_text(RichText::new(text).font(semi(13.0)).color(INK))
        .show_ui(ui, add);
}

fn filters(app: &mut App, ui: &mut Ui, cache: &MatchesCache) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.spacing_mut().interact_size.y = 32.0;
        ui.spacing_mut().button_padding = vec2(13.0, 6.0);
        let f = &mut app.filters;
        let label = f.spec.as_deref().map_or("All Specs".into(), spec_name);
        combo(ui, "spec", &label, |ui| {
            ui.selectable_value(&mut f.spec, None, "All Specs");
            for s in &cache.specs {
                ui.selectable_value(&mut f.spec, Some(s.clone()), spec_name(s));
            }
        });
        let label = f.map.clone().unwrap_or_else(|| "All Maps".into());
        combo(ui, "map", &label, |ui| {
            ui.selectable_value(&mut f.map, None, "All Maps");
            for m in &cache.maps {
                ui.selectable_value(&mut f.map, Some(m.clone()), m);
            }
        });
        let results = [
            (None, "Any Result"),
            (Some(Outcome::Win), "Wins"),
            (Some(Outcome::Loss), "Losses"),
        ];
        let label = results
            .iter()
            .find(|r| r.0 == f.result)
            .map_or("Any Result", |r| r.1);
        combo(ui, "result", label, |ui| {
            for (v, name) in results {
                ui.selectable_value(&mut f.result, v, name);
            }
        });
        if chip(ui, "Has Mistakes", f.mistakes_only) {
            f.mistakes_only = !f.mistakes_only;
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let label = if f.oldest_first {
                "Oldest first"
            } else {
                "Newest first"
            };
            combo(ui, "sort", label, |ui| {
                ui.selectable_value(&mut f.oldest_first, false, "Newest first");
                ui.selectable_value(&mut f.oldest_first, true, "Oldest first");
            });
        });
    });
}

fn match_row_id(ui: &Ui, m: &Match, match_idx: usize) -> egui::Id {
    if m.id.is_empty() {
        ui.make_persistent_id(("match-row", "", match_idx))
    } else {
        ui.make_persistent_id(("match-row", m.id.as_str()))
    }
}

fn list(app: &mut App, ui: &mut Ui, cache: &MatchesCache) {
    let scroll = std::mem::take(&mut app.scroll_list);
    let mut open: Option<(usize, Option<usize>)> = None;
    let mut star = None;
    let mut export_idx: Option<usize> = None;
    egui::ScrollArea::vertical()
        .id_salt("matches")
        .auto_shrink([false, false])
        .show_viewport(ui, |ui, viewport| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if cache.visible.is_empty() {
                ui.add_space(24.0);
                wrapped(
                    ui,
                    "No match passes these filters. Pick another spec, map or bracket.",
                    body(15.0),
                    INK2,
                );
                return;
            }
            let w = (ui.available_width() - 8.0).max(0.0);
            let content_origin = ui.cursor().min;
            if scroll
                && let Some(sel_idx) = app.sel
                && let Some(MatchListItem::MatchRow { y, row_h, .. }) = cache.items.iter().find(
                    |it| matches!(it, MatchListItem::MatchRow { match_idx, .. } if *match_idx == sel_idx),
                )
            {
                let target = Rect::from_min_size(
                    pos2(content_origin.x, content_origin.y + *y),
                    vec2(w, *row_h),
                );
                ui.scroll_to_rect(target, None);
            }

            let first = cache
                .items
                .partition_point(|it| it.y() + it.height() < viewport.min.y);
            let last = cache
                .items
                .partition_point(|it| it.y() <= viewport.max.y)
                .max(first);

            let top_spacer = cache
                .items
                .get(first)
                .map_or(cache.total_height, |it| it.y());
            let bottom_start = if first < last {
                let last_it = &cache.items[last - 1];
                last_it.y() + last_it.height()
            } else {
                top_spacer
            };
            let bottom_spacer = (cache.total_height - bottom_start).max(0.0);

            if top_spacer > 0.0 {
                ui.allocate_exact_size(vec2(w, top_spacer), Sense::hover());
            }

            for item in &cache.items[first..last] {
                match item {
                    MatchListItem::DayHeader {
                        heading, summary, ..
                    } => {
                        let (head, _) = ui.allocate_exact_size(vec2(w, 36.0), Sense::hover());
                        let p = ui.painter();
                        let y = head.center().y + 3.0;
                        p.text(
                            pos2(head.left() + 4.0, y),
                            Align2::LEFT_CENTER,
                            heading,
                            semi(12.0),
                            MUTED,
                        );
                        p.text(
                            pos2(head.right() - 4.0, y),
                            Align2::RIGHT_CENTER,
                            summary,
                            mono(12.0),
                            MUTED,
                        );
                    }
                    MatchListItem::MatchRow {
                        row_h,
                        match_idx,
                        shuffle,
                        mistake_count,
                        ..
                    } => {
                        let i = *match_idx;
                        let m = &app.report.matches[i];
                        let row_id = match_row_id(ui, m, i);
                        let (rect, _) = ui.allocate_exact_size(vec2(w, *row_h), Sense::hover());
                        ui.add_space(9.0);
                        ui.push_id(row_id, |ui| {
                            let resp = ui.interact(rect, row_id, Sense::click());
                            let selected = app.sel == Some(i);
                            let starred = app.starred.contains(&m.id);
                            let top_y = if *shuffle {
                                rect.top() + 32.0
                            } else {
                                rect.center().y
                            };
                            let star_rect = Rect::from_center_size(
                                pos2(rect.right() - 82.0, top_y),
                                vec2(28.0, 28.0),
                            );
                            let star_resp =
                                ui.interact(star_rect, row_id.with("star"), Sense::click());
                            let seg_click = row(
                                ui,
                                rect,
                                m,
                                row_id,
                                *mistake_count,
                                selected,
                                resp.hovered() || star_resp.hovered(),
                                resp.has_focus(),
                            );
                            if starred || resp.hovered() || star_resp.hovered() {
                                draw_star(ui.painter(), star_rect.center(), starred);
                            }
                            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                            resp.context_menu(|ui| {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("Export match (.zip)")
                                                .font(body(13.0))
                                                .color(INK),
                                        )
                                        .frame(false),
                                    )
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .on_hover_text(
                                        "Contains raw combat logs with real character names, realm names, and player IDs — intended for private tickets only.",
                                    )
                                    .clicked()
                                {
                                    export_idx = Some(i);
                                    ui.close();
                                }
                                ui.label(
                                    RichText::new(
                                        "Raw logs include real character/realm names & IDs (private tickets only).",
                                    )
                                    .font(body(11.0))
                                    .color(MUTED),
                                );
                            });
                            if star_resp
                                .on_hover_text(if starred { "Unstar" } else { "Star this match" })
                                .clicked()
                            {
                                star = Some(m.id.clone());
                            } else if let Some(ri) = seg_click {
                                open = Some((i, Some(ri)));
                            } else if resp.clicked() {
                                open = Some((i, None));
                            }
                        });
                    }
                }
            }

            if bottom_spacer > 0.0 {
                ui.allocate_exact_size(vec2(w, bottom_spacer), Sense::hover());
            }
        });
    if let Some(id) = star {
        app.toggle_star(&id);
    }
    if let Some(i) = export_idx
        && let Some(m) = app.report.matches.get(i).cloned()
    {
        app.export_match(m, ui.ctx().clone());
    }
    if let Some((i, ri)) = open {
        app.review_list = None;
        match ri {
            Some(r) => app.open_round(i, r),
            None => app.open(i),
        }
    }
}

fn draw_star(p: &egui::Painter, c: egui::Pos2, on: bool) {
    let points: Vec<egui::Pos2> = (0..10)
        .map(|i| {
            let a = std::f32::consts::PI * (i as f32 / 5.0 - 0.5);
            let r = if i % 2 == 0 { 7.5 } else { 3.3 };
            c + vec2(a.cos(), a.sin()) * r
        })
        .collect();
    let color = if on { GOLD } else { MUTED };
    if on {
        // A star is concave: fill it as triangles around the centre.
        for i in 0..10 {
            p.add(egui::Shape::convex_polygon(
                vec![c, points[i], points[(i + 1) % 10]],
                color,
                Stroke::NONE,
            ));
        }
    } else {
        p.add(egui::Shape::closed_line(points, Stroke::new(1.0, color)));
    }
}

/// `WIN 4–2` for a full lobby, `WIN R1` for a partial one, `WIN` for an arena match.
pub fn badge(m: &Match) -> String {
    if !is_shuffle(m) {
        return outcome_word(m.result).into();
    }
    if m.complete {
        let (w, l) = round_counts(m);
        return format!("{} {w}–{l}", outcome_word(m.result));
    }
    match m.rounds.as_slice() {
        [only] if only.complete => format!("{} R1", outcome_word(only.result)),
        _ => {
            let (w, l) = round_counts(m);
            format!("RDS {w}–{l}")
        }
    }
}

/// Measure the width of a framed spec box.
fn boxed_width(p: &egui::Painter, text: &str, pad: f32) -> f32 {
    p.layout_no_wrap(text.to_owned(), semi(12.0), INK).size().x + pad
}

/// Text in a small framed box. Returns `(drawn_rect, next_x)`.
fn boxed(
    p: &egui::Painter,
    x: f32,
    y: f32,
    text: &str,
    color: egui::Color32,
    pad: f32,
    gap: f32,
) -> (Rect, f32) {
    let g = p.layout_no_wrap(text.to_owned(), semi(12.0), color);
    let r = Rect::from_min_size(pos2(x, y - 12.0), vec2(g.size().x + pad, 24.0));
    p.rect_filled(r, 4.0, WELL);
    p.rect_stroke(r, 4.0, Stroke::new(1.0, BORDER), StrokeKind::Inside);
    p.galley(pos2(x + pad * 0.5, y - g.size().y / 2.0), g, color);
    (r, r.right() + gap)
}

#[allow(clippy::too_many_arguments)]
fn row(
    ui: &mut Ui,
    rect: Rect,
    m: &Match,
    row_id: egui::Id,
    mistake_count: usize,
    selected: bool,
    hovered: bool,
    focused: bool,
) -> Option<usize> {
    let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let o = outcome(m);
    let (fg, bg, edge) = outcome_colors(o);
    let fill = if selected || hovered {
        SURFACE2
    } else {
        SURFACE
    };
    p.rect_filled(rect, 7.0, fill);
    let border = if selected || focused {
        ORANGE_HI
    } else {
        BORDER
    };
    p.rect_stroke(
        rect,
        7.0,
        Stroke::new(if focused { 1.5 } else { 1.0 }, border),
        StrokeKind::Inside,
    );
    // Outcome accent bar inset cleanly inside the rounded left edge so selection border never collides.
    p.rect_filled(
        Rect::from_min_size(
            pos2(rect.left() + 1.0, rect.top() + 5.0),
            vec2(3.0, (rect.height() - 10.0).max(0.0)),
        ),
        1.5,
        match o {
            Outcome::Win => WIN,
            Outcome::Loss => LOSS,
            _ => edge,
        },
    );
    let shuffle = is_shuffle(m);
    let (x, y, w) = (
        rect.left(),
        if shuffle {
            rect.top() + 32.0
        } else {
            rect.center().y
        },
        rect.width(),
    );
    let narrow = w < 1040.0;

    let pill_r = Rect::from_min_size(pos2(x + 18.0, y - 13.0), vec2(96.0, 26.0));
    pill(&p, pill_r, &badge(m), monob(12.5), fg, bg, bg);

    // Columns adapt cleanly on 1180x720 so enemy comps stay legible.
    let name_x = x + if narrow { 128.0 } else { 146.0 };
    let specs_x = x + if narrow {
        (w * 0.295).clamp(268.0, 310.0)
    } else {
        (w * 0.32).max(326.0)
    };
    text_fit(
        &p,
        pos2(name_x, y - 10.0),
        Align2::LEFT_CENTER,
        &m.map,
        semi(14.5),
        INK,
        specs_x - name_x - 10.0,
    );
    let logged = if shuffle {
        if specs_x - name_x < 165.0 {
            format!("{} · {}/6 logged", bracket_name(&m.bracket), m.rounds.len())
        } else {
            format!(
                "{} · {} of 6 logged",
                bracket_name(&m.bracket),
                m.rounds.len()
            )
        }
    } else {
        bracket_name(&m.bracket)
    };
    text_fit(
        &p,
        pos2(name_x, y + 11.0),
        Align2::LEFT_CENTER,
        &logged,
        body(12.0),
        INK2,
        specs_x - name_x - 10.0,
    );

    let box_pad = if narrow { 13.0 } else { 17.0 };
    let box_gap = if narrow { 6.0 } else { 8.0 };
    let own = short_label(&m.own);
    let (_, mut sx) = boxed(
        &p,
        specs_x,
        y,
        &format!("   {own}"),
        class_color(&m.own.class),
        box_pad,
        box_gap,
    );
    p.rect_filled(
        Rect::from_center_size(pos2(specs_x + box_pad * 0.5 + 4.0, y), vec2(7.0, 7.0)),
        1.0,
        class_color(&m.own.class),
    );
    let vs_label = if shuffle && m.rounds.len() > 1 {
        "R1 VS"
    } else {
        "VS"
    };
    let vs_rect = p.text(
        pos2(sx + 1.0, y),
        Align2::LEFT_CENTER,
        vs_label,
        semi(11.5),
        MUTED,
    );
    if shuffle {
        ui.interact(vs_rect, row_id.with("vs-tip"), Sense::hover())
            .on_hover_text("Round 1 opponents (Solo Shuffle teams rotate each round)");
    }
    sx = vs_rect.right() + if narrow { 7.0 } else { 10.0 };

    let coach_w = if narrow { 112.0 } else { 124.0 };
    let coach_x = rect.right() - if narrow { 222.0 } else { 268.0 };
    let enemies_limit = coach_x - 10.0;
    if let Some(r) = m.rounds.first() {
        let total_enemies = r.enemies.len();
        let mut shown_enemies = 0usize;
        for (ei, e) in r.enemies.iter().enumerate() {
            let label = short_label(e);
            let pill_w = boxed_width(&p, &label, box_pad);
            let remaining_after = total_enemies.saturating_sub(ei + 1);
            let reserve = if remaining_after > 0 { 36.0 } else { 0.0 };
            if sx + pill_w + reserve > enemies_limit && shown_enemies > 0 {
                break;
            }
            if sx + pill_w > enemies_limit {
                break;
            }
            let (_, next_x) = boxed(&p, sx, y, &label, class_color(&e.class), box_pad, box_gap);
            sx = next_x;
            shown_enemies += 1;
        }
        let hidden = total_enemies.saturating_sub(shown_enemies);
        if hidden > 0 {
            let badge_text = format!("+{hidden}");
            let (badge_rect, _) = boxed(&p, sx, y, &badge_text, INK2, 12.0, 0.0);
            let all_names = r
                .enemies
                .iter()
                .map(short_label)
                .collect::<Vec<_>>()
                .join(", ");
            let prefix = if shuffle {
                "Round 1 enemies (Shuffle teams rotate): "
            } else {
                "Enemies: "
            };
            ui.interact(badge_rect, row_id.with("enemy-more"), Sense::hover())
                .on_hover_text(format!("{prefix}{all_names}"));
        }
    }

    let n = mistake_count;
    let is_bg = m.bracket.is_bg();
    let unverified_match_build =
        if !is_bg && !m.rounds.is_empty() && m.rounds.iter().all(|r| unverified_build(r).is_some())
        {
            unverified_build(&m.rounds[0])
        } else {
            None
        };
    let partial_clean = !is_bg && n == 0 && shuffle && !m.complete;
    let (text, fg, bg, bd) = if is_bg {
        ("Auto-log only".to_string(), INK2, NEUTRAL_BG, BORDER_HI)
    } else {
        match n {
            0 if unverified_match_build.is_some() => {
                ("Unverified build".to_string(), GOLD, NEUTRAL_BG, BORDER_HI)
            }
            0 if partial_clean => ("No mistakes".to_string(), INK2, NEUTRAL_BG, BORDER_HI),
            0 => ("Clean match".to_string(), WIN, WIN_BG, WIN_BORDER),
            1 => (
                "1 mistake".to_string(),
                ORANGE_HI,
                ORANGE_BG,
                ORANGE.gamma_multiply(0.45),
            ),
            _ => (
                format!("{n} mistakes"),
                ORANGE_HI,
                ORANGE_BG,
                ORANGE.gamma_multiply(0.45),
            ),
        }
    };
    let pill_r = Rect::from_min_size(pos2(coach_x, y - 13.0), vec2(coach_w, 26.0));
    pill(&p, pill_r, &text, semi(12.0), fg, bg, bd);
    if is_bg {
        ui.interact(pill_r, row_id.with("bg-autolog"), Sense::hover())
            .on_hover_text(
                "Battleground auto-log only. Arena coaching rules do not run on Battleground rounds.",
            );
    } else if let Some(build) = unverified_match_build {
        ui.interact(pill_r, row_id.with("unverified-build"), Sense::hover())
            .on_hover_text(format!(
                "Analysis unavailable for build {build}. Coaching pauses until this patch's spell tables are verified — check for an app update or export a match .zip for review."
            ));
    } else if partial_clean {
        ui.interact(pill_r, row_id.with("partial-clean"), Sense::hover())
            .on_hover_text(format!(
                "No mistakes flagged in {} of 6 logged rounds",
                m.rounds.len()
            ));
    }

    let time = date_parts(&m.date).2;
    p.text(
        pos2(rect.right() - 18.0, y - 10.0),
        Align2::RIGHT_CENTER,
        clock(m.duration_ms),
        monob(14.0),
        INK,
    );
    p.text(
        pos2(rect.right() - 18.0, y + 11.0),
        Align2::RIGHT_CENTER,
        time,
        mono(12.0),
        MUTED,
    );

    if !shuffle {
        return None;
    }

    // Slim 6-segment per-round win/loss strip tucked along the bottom edge of Shuffle rows.
    let bar_top = rect.bottom() - 25.0;
    p.hline(
        rect.left() + 14.0..=rect.right() - 14.0,
        bar_top - 4.0,
        Stroke::new(1.0, ROW_LINE),
    );
    let strip = Rect::from_min_max(
        pos2(rect.left() + 22.0, bar_top),
        pos2(rect.right() - 18.0, rect.bottom() - 5.0),
    );
    let gap = 5.0;
    let seg_w = (strip.width() - 5.0 * gap) / 6.0;
    let mut clicked = None;
    for ri in 0..6 {
        let seg = Rect::from_min_size(
            pos2(strip.left() + ri as f32 * (seg_w + gap), strip.top()),
            vec2(seg_w, strip.height()),
        );
        let Some(round) = m.rounds.get(ri) else {
            p.rect_filled(seg, 3.0, WELL);
            p.rect_stroke(seg, 3.0, Stroke::new(1.0, ROW_LINE), StrokeKind::Inside);
            p.text(
                seg.center(),
                Align2::CENTER_CENTER,
                format!("R{} –", ri + 1),
                mono(11.0),
                MUTED,
            );
            ui.interact(seg, row_id.with(("rseg", ri)), Sense::hover())
                .on_hover_text(format!("Round {} not logged", ri + 1));
            continue;
        };
        let ro = round_outcome(round);
        let (rfg, rbg, redge) = outcome_colors(ro);
        let letter = match ro {
            Outcome::Win => "W",
            Outcome::Loss => "L",
            Outcome::Draw => "D",
            Outcome::Unknown => "?",
        };
        let seg_resp = ui
            .interact(seg, row_id.with(("rseg", ri)), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(format!(
                "Round {} · {} · {} — click to inspect",
                ri + 1,
                outcome_word(ro),
                clock(round.duration_ms)
            ));
        let seg_border = if seg_resp.hovered() { ORANGE_HI } else { redge };
        p.rect_filled(seg, 3.0, rbg);
        p.rect_stroke(seg, 3.0, Stroke::new(1.0, seg_border), StrokeKind::Inside);
        p.text(
            seg.center(),
            Align2::CENTER_CENTER,
            format!("R{} {letter}", ri + 1),
            monob(11.0),
            rfg,
        );
        if seg_resp.clicked() {
            clicked = Some(ri);
        }
    }
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_match(id: &str) -> Match {
        Match {
            id: id.into(),
            date: "12/14/2026 12:00:00.000-8".into(),
            bracket: "3v3".into(),
            map: "Nagrand Arena".into(),
            complete: true,
            result: Outcome::Win,
            ..Default::default()
        }
    }

    #[test]
    fn n2_virtualized_row_ids_and_context_menu_stay_bound_to_match_across_scroll() {
        let matches: Vec<Match> = (0..12).map(|i| mk_match(&format!("m-{i}"))).collect();
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 400.0));

        struct SliceFrame {
            rows: Vec<(String, egui::Id, Rect)>,
            open_menus: Vec<String>,
        }

        // Render a virtualized slice starting at `first` (with optional top spacer) and
        // record each row's persistent egui ID plus which match's context menu is open.
        let render_slice = |first: usize, count: usize, events: Vec<egui::Event>| -> SliceFrame {
            let mut rows = Vec::new();
            let mut open_menus = Vec::new();
            let raw = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                if first > 0 {
                    ui.allocate_exact_size(vec2(600.0, first as f32 * 40.0), Sense::hover());
                }
                for (offset, m) in matches[first..first + count].iter().enumerate() {
                    let i = first + offset;
                    let row_id = match_row_id(ui, m, i);
                    let (rect, _) = ui.allocate_exact_size(vec2(600.0, 40.0), Sense::hover());
                    ui.push_id(row_id, |ui| {
                        let resp = ui.interact(rect, row_id, Sense::click());
                        rows.push((m.id.clone(), resp.id, rect));
                        resp.context_menu(|ui| {
                            open_menus.push(m.id.clone());
                            let _ = ui.button("Export match (.zip)");
                        });
                    });
                }
            });
            out.textures_delta.clear();
            SliceFrame { rows, open_menus }
        };

        // Frame 1: viewport starts at first=0, showing m-0..m-5.
        let f0 = render_slice(0, 6, vec![]);
        let id_m2_at_first0 = f0.rows.iter().find(|(id, _, _)| id == "m-2").unwrap().1;
        let rect_m2 = f0.rows.iter().find(|(id, _, _)| id == "m-2").unwrap().2;

        // Right-click m-2 to open its context menu.
        let click_pos = rect_m2.center();
        let _ = render_slice(
            0,
            6,
            vec![
                egui::Event::PointerMoved(click_pos),
                egui::Event::PointerButton {
                    pos: click_pos,
                    button: egui::PointerButton::Secondary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let f0_open = render_slice(
            0,
            6,
            vec![
                egui::Event::PointerMoved(click_pos),
                egui::Event::PointerButton {
                    pos: click_pos,
                    button: egui::PointerButton::Secondary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        assert_eq!(f0_open.open_menus, vec!["m-2".to_string()]);

        // Scroll viewport so first=2 (m-2 shifts from slice position 2 -> slice position 0,
        // and a top spacer appears above it). Its ID and open context menu MUST stay on m-2.
        let f2 = render_slice(2, 6, vec![]);
        let id_m2_at_first2 = f2.rows.iter().find(|(id, _, _)| id == "m-2").unwrap().1;
        assert_eq!(
            id_m2_at_first0, id_m2_at_first2,
            "match row egui::Id must not change when viewport slice shifts"
        );
        assert_eq!(
            f2.open_menus,
            vec!["m-2".to_string()],
            "open context menu must stay attached to m-2 after viewport scroll"
        );

        // Scroll further so m-2 leaves the viewport (first=5, showing m-5..m-11).
        // m-5 (now at slice position 0) must NOT inherit m-2's open context menu!
        let f5 = render_slice(5, 6, vec![]);
        let id_m5 = f5.rows[0].1;
        assert_ne!(id_m5, id_m2_at_first0);
        assert!(
            f5.open_menus.is_empty(),
            "scrolling m-2 off-screen must never attach its menu to m-5: {:?}",
            f5.open_menus
        );
    }
}
