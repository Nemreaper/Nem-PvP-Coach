//! The Matches tab: bracket rail, one filter row, and match rows grouped by day.
use crate::{
    app::{App, Shelf, outcome},
    draw::*,
    model,
    theme::*,
    util::*,
};
use eframe::egui::{self, Align2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use engine::{Match, Outcome};

pub const RAIL_W: f32 = 216.0;
const ROW_H: f32 = 68.0;
const SHUFFLE_ROW_H: f32 = 96.0;

pub fn show(app: &mut App, ui: &mut Ui) {
    let full = ui.available_rect_before_wrap();
    let rail = Rect::from_min_size(full.min, vec2(RAIL_W, full.height()));
    ui.painter().rect_filled(rail, 0.0, RAIL);
    ui.painter()
        .vline(rail.right(), rail.y_range(), Stroke::new(1.0, BORDER));
    at(ui, rail, |ui| shelf(app, ui));
    let main = Rect::from_min_max(
        pos2(rail.right() + 32.0, full.top() + 18.0),
        pos2(full.right() - 30.0, full.bottom()),
    );
    at(ui, main, |ui| {
        filters(app, ui);
        ui.add_space(10.0);
        let stale = app.stale_rounds();
        if stale > 0 {
            wrapped(ui, &app.stale_text(stale), body(12.5), GOLD);
            ui.add_space(8.0);
        }
        list(app, ui);
    });
}

fn shelf(app: &mut App, ui: &mut Ui) {
    // The counts follow the spec filter, so they agree with the list beside them.
    let all: Vec<&engine::Match> = app
        .report
        .matches
        .iter()
        .filter(|m| {
            app.log_modes.allows_bracket(&m.bracket)
                && app
                    .filters
                    .spec
                    .as_ref()
                    .is_none_or(|s| &m.own.label() == s)
        })
        .collect();
    let count = |b: &str| all.iter().filter(|m| m.bracket == b).count();
    let mut items = vec![(Shelf::All, "All Matches".to_string(), all.len())];
    for b in ["Shuffle", "3v3", "2v2"] {
        items.push((Shelf::Bracket(b.into()), bracket_name(b), count(b)));
    }
    let mut rest: Vec<&str> = all
        .iter()
        .map(|m| m.bracket.as_str())
        .filter(|b| !["Shuffle", "3v3", "2v2"].contains(b))
        .collect();
    rest.sort_unstable();
    rest.dedup();
    for b in rest {
        items.push((Shelf::Bracket(b.into()), bracket_name(b), count(b)));
    }
    let starred = all.iter().filter(|m| app.starred.contains(&m.id)).count();
    items.push((Shelf::Starred, "Starred".into(), starred));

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
    for (i, (which, name, n)) in items.into_iter().enumerate() {
        let r = Rect::from_min_size(pos2(area.left() + 14.0, y), vec2(area.width() - 29.0, 36.0));
        y += 40.0;
        let resp = ui
            .interact(r, ui.scope_id().with(("shelf", i)), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let on = app.filters.shelf == which;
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
            app.filters.shelf = which;
        }
    }
    // The one record: the filtered spec, counted as the engine scores it.
    let spec = app.filters.spec.clone();
    let mine: Vec<Match> = app
        .report
        .matches
        .iter()
        .filter(|m| {
            app.log_modes.allows_bracket(&m.bracket)
                && spec.as_ref().is_none_or(|s| &m.own.label() == s)
        })
        .cloned()
        .collect();
    let rec = engine::records(&mine).overall;
    if rec.n == 0 {
        return;
    }
    let title = match mine.first() {
        Some(m) if spec.is_some() => format!("{} RECORD", short_label(&m.own)),
        _ => "RECORD".into(),
    };
    let base = area.bottom() - 70.0;
    p.hline(
        area.left() + 14.0..=area.right() - 15.0,
        base,
        Stroke::new(1.0, BORDER),
    );
    p.text(
        pos2(area.left() + 22.0, base + 23.0),
        Align2::LEFT_CENTER,
        title.to_uppercase(),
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
        pos2(r.right() + 16.0, base + 51.0),
        Align2::LEFT_CENTER,
        format!("{} scored", rec.n),
        mono(12.5),
        INK2,
    );
}

fn combo(ui: &mut Ui, id: &str, text: &str, add: impl FnOnce(&mut Ui)) {
    egui::ComboBox::from_id_salt(id)
        .selected_text(RichText::new(text).font(semi(13.0)).color(INK))
        .show_ui(ui, add);
}

fn filters(app: &mut App, ui: &mut Ui) {
    let mut specs: Vec<String> = app.report.records.own_spec.keys().cloned().collect();
    specs.sort();
    let mut maps: Vec<String> = app
        .report
        .matches
        .iter()
        .filter(|m| app.log_modes.allows_bracket(&m.bracket))
        .map(|m| m.map.clone())
        .collect();
    maps.sort();
    maps.dedup();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.spacing_mut().interact_size.y = 32.0;
        ui.spacing_mut().button_padding = vec2(13.0, 6.0);
        let f = &mut app.filters;
        let label = f.spec.as_deref().map_or("All Specs".into(), spec_name);
        combo(ui, "spec", &label, |ui| {
            ui.selectable_value(&mut f.spec, None, "All Specs");
            for s in &specs {
                ui.selectable_value(&mut f.spec, Some(s.clone()), spec_name(s));
            }
        });
        let label = f.map.clone().unwrap_or_else(|| "All Maps".into());
        combo(ui, "map", &label, |ui| {
            ui.selectable_value(&mut f.map, None, "All Maps");
            for m in &maps {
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

fn list(app: &mut App, ui: &mut Ui) {
    let shown = app.visible();
    // Matches and scored rounds per day, for the day headings.
    let day = |m: &Match| m.date.split(' ').next().unwrap_or("").to_string();
    let scroll = std::mem::take(&mut app.scroll_list);
    egui::ScrollArea::vertical()
        .id_salt("matches")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if shown.is_empty() {
                ui.add_space(24.0);
                wrapped(
                    ui,
                    "No match passes these filters. Pick another spec, map or bracket.",
                    body(15.0),
                    INK2,
                );
                return;
            }
            let mut last = String::new();
            let mut open: Option<(usize, Option<usize>)> = None;
            let mut star = None;
            let mut export_idx: Option<usize> = None;
            for &i in &shown {
                let m = &app.report.matches[i];
                let d = day(m);
                if d != last {
                    let same: Vec<Match> = shown
                        .iter()
                        .map(|&j| &app.report.matches[j])
                        .filter(|x| day(x) == d)
                        .cloned()
                        .collect();
                    let rec = engine::records(&same).overall;
                    let s = if same.len() == 1 { "match" } else { "matches" };
                    let (head, _) = ui.allocate_exact_size(
                        vec2(ui.available_width() - 8.0, 36.0),
                        Sense::hover(),
                    );
                    let p = ui.painter();
                    let y = head.center().y + 3.0;
                    p.text(
                        pos2(head.left() + 4.0, y),
                        Align2::LEFT_CENTER,
                        day_heading(&m.date),
                        semi(12.0),
                        MUTED,
                    );
                    p.text(
                        pos2(head.right() - 4.0, y),
                        Align2::RIGHT_CENTER,
                        format!("{} {s} · {}–{}", same.len(), rec.wins, rec.losses),
                        mono(12.0),
                        MUTED,
                    );
                    last = d;
                }
                let shuffle = is_shuffle(m);
                let row_h = if shuffle {
                    SHUFFLE_ROW_H - 2.0
                } else {
                    ROW_H - 2.0
                };
                let (rect, resp) = ui.allocate_exact_size(
                    vec2(ui.available_width() - 8.0, row_h),
                    Sense::click(),
                );
                ui.add_space(9.0);
                let selected = app.sel == Some(i);
                if selected && scroll {
                    resp.scroll_to_me(None);
                }
                let starred = app.starred.contains(&m.id);
                let top_y = if shuffle {
                    rect.top() + 32.0
                } else {
                    rect.center().y
                };
                let star_rect = Rect::from_center_size(
                    pos2(rect.right() - 82.0, top_y),
                    vec2(28.0, 28.0),
                );
                let star_resp =
                    ui.interact(star_rect, ui.scope_id().with(("star", i)), Sense::click());
                let seg_click = row(
                    ui,
                    rect,
                    m,
                    i,
                    selected,
                    resp.hovered() || star_resp.hovered(),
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
                        .clicked()
                    {
                        export_idx = Some(i);
                        ui.close();
                    }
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
            }
            if let Some(id) = star {
                app.toggle_star(&id);
            }
            if let Some(i) = export_idx
                && let Some(m) = app.report.matches.get(i).cloned()
            {
                app.export_match(m, ui.ctx().clone());
            }
            if let Some((i, ri)) = open {
                match ri {
                    Some(r) => app.open_round(i, r),
                    None => app.open(i),
                }
            }
        });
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

/// Text in a small framed box. Returns the x position after it.
fn boxed(p: &egui::Painter, x: f32, y: f32, text: &str, color: egui::Color32) -> f32 {
    let g = p.layout_no_wrap(text.to_owned(), semi(12.0), color);
    let r = Rect::from_min_size(pos2(x, y - 12.0), vec2(g.size().x + 17.0, 24.0));
    p.rect_filled(r, 4.0, WELL);
    p.rect_stroke(r, 4.0, Stroke::new(1.0, BORDER), StrokeKind::Inside);
    p.galley(pos2(x + 8.5, y - g.size().y / 2.0), g, color);
    r.right() + 8.0
}

fn row(
    ui: &mut Ui,
    rect: Rect,
    m: &Match,
    match_idx: usize,
    selected: bool,
    hovered: bool,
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
    p.rect_filled(
        Rect::from_min_size(rect.min, vec2(10.0, rect.height())),
        7.0,
        match o {
            Outcome::Win => WIN,
            Outcome::Loss => LOSS,
            _ => edge,
        },
    );
    p.rect_filled(
        Rect::from_min_max(
            pos2(rect.left() + 4.0, rect.top()),
            pos2(rect.left() + 12.0, rect.bottom()),
        ),
        0.0,
        fill,
    );
    let border = if selected { ORANGE_HI } else { BORDER };
    p.rect_stroke(rect, 7.0, Stroke::new(1.0, border), StrokeKind::Inside);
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

    let pill_r = Rect::from_min_size(pos2(x + 22.0, y - 13.0), vec2(96.0, 26.0));
    pill(&p, pill_r, &badge(m), monob(12.5), fg, bg, bg);

    // Columns shrink together on a narrow window.
    let name_x = x + 150.0;
    let specs_x = x + (w * 0.325).max(330.0);
    text_fit(
        &p,
        pos2(name_x, y - 10.0),
        Align2::LEFT_CENTER,
        &m.map,
        semi(14.5),
        INK,
        specs_x - name_x - 8.0,
    );
    let logged = if shuffle {
        format!(
            "{} · {} of 6 logged",
            bracket_name(&m.bracket),
            m.rounds.len()
        )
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
        specs_x - name_x - 8.0,
    );

    let own = short_label(&m.own);
    let mut sx = boxed(
        &p,
        specs_x,
        y,
        &format!("   {own}"),
        class_color(&m.own.class),
    );
    p.rect_filled(
        Rect::from_center_size(pos2(specs_x + 12.0, y), vec2(7.0, 7.0)),
        1.0,
        class_color(&m.own.class),
    );
    p.text(
        pos2(sx + 2.0, y),
        Align2::LEFT_CENTER,
        "VS",
        semi(12.0),
        MUTED,
    );
    sx += 25.0;
    let coach_x = rect.right() - 268.0;
    if let Some(r) = m.rounds.first() {
        for e in &r.enemies {
            if sx + 80.0 > coach_x {
                break;
            }
            sx = boxed(&p, sx, y, &short_label(e), class_color(&e.class));
        }
    }

    let n = model::count(m);
    let (text, fg, bg, bd) = match n {
        0 => ("Clean match".to_string(), WIN, WIN_BG, WIN_BORDER),
        1 => (
            "1 finding".to_string(),
            ORANGE_HI,
            ORANGE_BG,
            ORANGE.gamma_multiply(0.45),
        ),
        _ => (
            format!("{n} findings"),
            ORANGE_HI,
            ORANGE_BG,
            ORANGE.gamma_multiply(0.45),
        ),
    };
    let pill_r = Rect::from_min_size(pos2(coach_x, y - 13.0), vec2(122.0, 26.0));
    pill(&p, pill_r, &text, semi(12.0), fg, bg, bd);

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
            ui.interact(seg, ui.scope_id().with(("rseg", match_idx, ri)), Sense::hover())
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
            .interact(seg, ui.scope_id().with(("rseg", match_idx, ri)), Sense::click())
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
