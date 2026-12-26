//! The round timeline: interrupts, crowd control, trinket and end, with the mistakes
//! marked and a playhead on the selected moment. Markers a few seconds apart share one.
use crate::{
    app::App,
    draw::*,
    model::{Cat, Mistake},
    theme::*,
    util::*,
};
use eframe::egui::{self, Align2, Color32, Rect, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};
use engine::{Outcome, Round};

const LABEL_W: f32 = 124.0;
const RULER_H: f32 = 30.0;
/// Markers this close in time become one with a count.
const CLUSTER_MS: u32 = 4500;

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

fn draw(p: &egui::Painter, c: egui::Pos2, shape: Shape_, on: bool) {
    let ring = Stroke::new(1.5, if on { INK } else { WELL });
    match shape {
        Shape_::Landed => {
            p.circle(c, 5.0, WIN, Stroke::new(1.0, WELL));
        }
        Shape_::Missed => diamond(p, c, 7.0, ORANGE, ring),
        Shape_::Flag(cat) => {
            let color = if cat == Cat::Interrupt {
                ORANGE
            } else {
                cat.color()
            };
            diamond(p, c, 8.0, color, Stroke::new(1.5, INK));
        }
        Shape_::Trinket => diamond(p, c, 7.0, GOLD, ring),
        Shape_::End(won) => {
            p.rect_filled(
                Rect::from_center_size(c, vec2(3.0, 18.0)),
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

fn rows(r: &Round, mistakes: &[Mistake]) -> [Vec<Marker>; 3] {
    let mut kicks = vec![];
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
        kicks.push(Marker {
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
    let mut cc = vec![];
    let mut end: Vec<Marker> = r
        .trinkets
        .iter()
        .map(|t| Marker {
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
        })
        .collect();
    let won = r.result == Outcome::Win;
    if let Some(d) = &r.death {
        let tip = match death_summary(r, d) {
            Some(summary) => format!("{} You died\n{summary}", clock(d.at_ms)),
            None => format!("{} You died", clock(d.at_ms)),
        };
        end.push(Marker {
            at_ms: d.at_ms,
            shape: Shape_::End(false),
            weight: 0,
            tip,
            pick: None,
        });
    } else if r.complete {
        end.push(Marker {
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
            Cat::Interrupt | Cat::Pressure => kicks.push(mk),
            Cat::Control => cc.push(mk),
            Cat::Survival | Cat::Trinket => end.push(mk),
        }
    }
    [kicks, cc, end]
}

fn legend(p: &egui::Painter, right: f32, y: f32, items: &[(Option<Shape_>, Color32, String)]) {
    let mut x = right;
    for (shape, color, text) in items.iter().rev() {
        let g = p.layout_no_wrap(text.clone(), body(12.5), INK2);
        x -= g.size().x;
        p.galley(pos2(x, y - g.size().y / 2.0), g, INK2);
        x -= if matches!(shape, Some(Shape_::Flag(_))) {
            13.0
        } else {
            10.0
        };
        match shape {
            Some(s) => draw(p, pos2(x, y), *s, false),
            None => {
                // Multi-color 3-segment swatch signals that CC bars are color-coded by caster class.
                let segs = [
                    class_color("Mage"),
                    class_color("Warlock"),
                    class_color("Druid"),
                ];
                let left = x - 8.0;
                for (si, seg_col) in segs.into_iter().enumerate() {
                    p.rect_filled(
                        Rect::from_min_size(pos2(left + si as f32 * 4.5, y - 3.5), vec2(3.8, 7.0)),
                        1.0,
                        seg_col,
                    );
                }
                let _ = color;
            }
        }
        x -= 22.0;
    }
}

#[allow(clippy::too_many_arguments)]
pub fn show(
    app: &mut App,
    ui: &mut Ui,
    r: &Round,
    ri: usize,
    mistakes: &[Mistake],
    on_key: Option<&str>,
    moment: u32,
    now: f64,
) {
    let area = ui.max_rect();
    let p = ui.painter().clone();
    let head_y = area.top() + 10.0;
    let title = p.text(
        pos2(area.left(), head_y),
        Align2::LEFT_CENTER,
        format!("ROUND {} TIMELINE", ri + 1),
        semi(13.0),
        INK,
    );
    let landed = r.kicks.iter().filter(|k| k.landed).count();
    let missed = r.kicks.len() - landed;
    let mut items = vec![
        (Some(Shape_::Landed), WIN, format!("Kick landed ({landed})")),
        (Some(Shape_::Missed), ORANGE, format!("Missed ({missed})")),
        (
            None,
            class_color("Druid"),
            format!("CC taken ({})", secs1(r.control_ms)),
        ),
        (
            Some(Shape_::Trinket),
            GOLD,
            format!("Trinket ({})", r.trinkets.len()),
        ),
    ];
    let other_flags = mistakes
        .iter()
        .filter(|m| !matches!(m.cat, Cat::Interrupt))
        .count();
    if other_flags > 0 && area.width() >= 680.0 {
        items.push((
            Some(Shape_::Flag(Cat::Control)),
            INFO,
            format!("Mistake ({other_flags})"),
        ));
    }
    // The hint gives way to the legend on a narrow window.
    if area.width() > 860.0 || (other_flags == 0 && area.width() > 760.0) {
        p.text(
            pos2(title.right() + 14.0, head_y),
            Align2::LEFT_CENTER,
            "CLICK ANY MARKER TO JUMP",
            body(12.0),
            MUTED,
        );
    }
    legend(&p, area.right(), head_y, &items);

    let well = Rect::from_min_max(pos2(area.left(), area.top() + 28.0), area.max);
    p.rect_filled(well, 6.0, WELL);
    p.rect_stroke(well, 6.0, Stroke::new(1.0, BORDER), StrokeKind::Inside);
    let dur = r.duration_ms.max(1);
    let (left, right) = (well.left() + LABEL_W, well.right() - 16.0);
    let x = |ms: u32| left + (right - left) * ms.min(dur) as f32 / dur as f32;

    let step = [10u32, 15, 30, 60, 120, 300]
        .into_iter()
        .find(|s| (right - left) * (*s as f32 * 1000.0) / dur as f32 >= 60.0)
        .unwrap_or(600);
    let line_y = well.top() + RULER_H;
    // Compute playhead tag bounds first so overlapping ruler ticks are cleanly suppressed.
    let head = x(moment);
    let tag = mistakes
        .iter()
        .find(|m| on_key == Some(m.key().as_str()) && m.at_ms == moment && !m.tag.is_empty());
    let tag_text = match tag {
        Some(m) => format!("{} {}", clock(moment), m.tag),
        None => clock(moment),
    };
    let tag_g = p.layout_no_wrap(tag_text, monob(11.5), INK);
    let tag_size = tag_g.size() + vec2(14.0, 6.0);
    let tag_cx = head.clamp(left + tag_size.x / 2.0, right + 8.0 - tag_size.x / 2.0);
    let r_tag = Rect::from_center_size(pos2(tag_cx, well.top() + RULER_H / 2.0), tag_size);
    let tag_guard = r_tag.expand2(vec2(8.0, 2.0));

    let mut t = 0;
    while t * 1000 <= dur {
        let px = x(t * 1000);
        // The last tick gives way to the round's end label; ticks under the playhead tag hide cleanly.
        if right - px > 40.0 {
            let lbl = clock(t * 1000);
            let tick_w = p.layout_no_wrap(lbl.clone(), mono(11.5), MUTED).size().x;
            let tick_r =
                Rect::from_center_size(pos2(px, well.top() + RULER_H / 2.0), vec2(tick_w, RULER_H));
            if !tick_r.intersects(tag_guard) {
                p.text(
                    pos2(px, well.top() + RULER_H / 2.0),
                    Align2::CENTER_CENTER,
                    lbl,
                    mono(11.5),
                    MUTED,
                );
            }
        }
        t += step;
    }
    let end_lbl = clock(dur);
    let end_w = p.layout_no_wrap(end_lbl.clone(), mono(11.5), INK2).size().x;
    let end_r = Rect::from_min_size(pos2(right + 8.0 - end_w, well.top()), vec2(end_w, RULER_H));
    if !end_r.intersects(tag_guard) {
        p.text(
            pos2(right + 8.0, well.top() + RULER_H / 2.0),
            Align2::RIGHT_CENTER,
            end_lbl,
            mono(11.5),
            INK2,
        );
    }

    // A click on empty track selects that second. Markers are added after it, on top.
    let back = ui
        .interact(
            Rect::from_min_max(pos2(left - 6.0, line_y), pos2(right + 6.0, well.bottom())),
            ui.scope_id().with("track"),
            Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::Crosshair);
    let mut picked = back
        .clicked()
        .then(|| back.interact_pointer_pos())
        .flatten()
        .map(|at| (((at.x - left) / (right - left)).clamp(0.0, 1.0) * dur as f32) as u32)
        .map(|at| (at, None::<String>));

    let track_h = (well.bottom() - line_y - 4.0) / 3.0;
    let min_gap = (13.0 / (right - left) * dur as f32) as u32;
    let mid = |i: usize| line_y + track_h * (i as f32 + 0.5);
    for (i, name) in ["Interrupts", "Crowd Control", "Trinket & End"]
        .into_iter()
        .enumerate()
    {
        p.hline(
            left - 6.0..=right + 6.0,
            line_y + track_h * i as f32,
            Stroke::new(1.0, GRID),
        );
        p.text(
            pos2(well.left() + 16.0, mid(i)),
            Align2::LEFT_CENTER,
            name,
            semi(12.0),
            INK2,
        );
    }
    for (i, c) in r.control.iter().enumerate() {
        let bar = Rect::from_min_max(
            pos2(x(c.at_ms), mid(1) - 6.0),
            pos2(
                x(c.at_ms.saturating_add(c.duration_ms)).max(x(c.at_ms) + 4.0),
                mid(1) + 6.0,
            ),
        );
        p.rect_filled(bar, 2.0, class_color(&c.caster_class));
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

    // The playhead runs cleanly from the ruler band down through all three tracks.
    let pulse = app
        .focus
        .as_ref()
        .filter(|f| now - f.since < 1.5)
        .map_or(0.0, |f| (1.0 - (now - f.since) / 1.5) as f32);
    p.vline(
        head,
        line_y..=well.bottom() - 4.0,
        Stroke::new(8.0 + 6.0 * pulse, ORANGE.gamma_multiply(0.22)),
    );
    p.vline(head, line_y..=well.bottom() - 4.0, Stroke::new(2.0, ORANGE));

    for (row, markers) in rows(r, mistakes).into_iter().enumerate() {
        for (i, group) in cluster(markers, min_gap).into_iter().enumerate() {
            let m = lead(&group);
            let c = pos2(x(m.at_ms), mid(row));
            let on = group.iter().any(|g| g.at_ms == moment);
            draw(&p, c, m.shape, on);
            if group.len() > 1 {
                let badge = c + vec2(9.0, -9.0);
                p.circle(badge, 7.0, SURFACE2, Stroke::new(1.0, BORDER_HI));
                p.text(
                    badge,
                    Align2::CENTER_CENTER,
                    group.len().to_string(),
                    monob(10.0),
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
                    Rect::from_center_size(c, vec2(18.0, 22.0)),
                    ui.scope_id().with(("marker", row, i)),
                    Sense::click(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if resp.on_hover_text(tip).clicked() {
                picked = Some((m.at_ms, m.pick.clone()));
            }
        }
    }

    // Playhead callout sits inside the ruler band so it never collides with Interrupts markers.
    p.rect_filled(r_tag, 3.0, ORANGE_BG);
    p.rect_stroke(r_tag, 3.0, Stroke::new(1.0, ORANGE), StrokeKind::Inside);
    p.galley(r_tag.center() - tag_g.size() / 2.0, tag_g, INK);
    p.add(Shape::Noop);

    if let Some((at, pick)) = picked {
        app.set_focus(ri, at, now);
        if let Some(f) = &mut app.focus {
            f.pick = pick;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let [kicks, ..] = rows(&r, &list);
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
        let [_, _, end] = rows(&r, &list);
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
        let [_, _, end_fallback] = rows(&finding_only, &[]);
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
        let [_, _, end] = rows(&r, &list);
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
}
