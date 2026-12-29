//! Painter helpers: spaced headings, truncated text, chamfers, the hex mark.
use crate::theme::*;
use eframe::egui::{
    self, Align2, Color32, FontId, Galley, Painter, Pos2, Rect, Response, Sense, Shape, Stroke,
    StrokeKind, Ui, pos2, text::LayoutJob, vec2,
};
use std::sync::Arc;

pub fn job(text: &str, font: FontId, color: Color32, spacing: f32) -> LayoutJob {
    let mut j = LayoutJob::single_section(
        text.to_owned(),
        egui::TextFormat {
            font_id: font,
            color,
            extra_letter_spacing: spacing,
            ..Default::default()
        },
    );
    j.wrap.max_rows = 1;
    j
}

pub fn galley_fit(
    painter: &Painter,
    text: &str,
    font: FontId,
    color: Color32,
    max_w: f32,
) -> Arc<Galley> {
    let mut j = LayoutJob::single_section(
        text.to_owned(),
        egui::TextFormat {
            font_id: font,
            color,
            ..Default::default()
        },
    );
    j.wrap.max_width = max_w.max(8.0);
    j.wrap.max_rows = 1;
    j.wrap.break_anywhere = true;
    j.wrap.overflow_character = Some('…');
    painter.layout_job(j)
}

/// Single-line text clipped with an ellipsis. Returns the drawn rect.
#[allow(clippy::too_many_arguments)]
pub fn text_fit(
    painter: &Painter,
    pos: Pos2,
    align: Align2,
    text: &str,
    font: FontId,
    color: Color32,
    max_w: f32,
) -> Rect {
    let g = galley_fit(painter, text, font, color, max_w);
    let rect = align.anchor_size(pos, g.size());
    painter.galley(rect.min, g, color);
    rect
}

/// Wrapped text inside the current layout, sized to the available width.
pub fn wrapped(ui: &mut Ui, text: &str, font: FontId, color: Color32) -> Response {
    let j = LayoutJob::simple(text.to_owned(), font, color, ui.available_width());
    ui.label(j)
}

pub fn diamond(p: &Painter, c: Pos2, r: f32, fill: Color32, stroke: Stroke) {
    p.add(Shape::convex_polygon(
        vec![
            pos2(c.x, c.y - r),
            pos2(c.x + r, c.y),
            pos2(c.x, c.y + r),
            pos2(c.x - r, c.y),
        ],
        fill,
        stroke,
    ));
}

/// Small framed tag with text, used for timeline callouts and badges.
pub fn pill(
    p: &Painter,
    rect: Rect,
    text: &str,
    font: FontId,
    fg: Color32,
    bg: Color32,
    border: Color32,
) {
    p.rect_filled(rect, 4.0, bg);
    p.rect_stroke(rect, 4.0, Stroke::new(1.0, border), StrokeKind::Inside);
    p.text(rect.center(), Align2::CENTER_CENTER, text, font, fg);
}

/// The six-bar hex mark from L3, drawn with the painter. No game art.
pub fn hex_logo(p: &Painter, center: Pos2, size: f32) {
    let s = size / 64.0;
    let at = |x: f32, y: f32| pos2(center.x + (x - 32.0) * s, center.y + (y - 32.0) * s);
    p.add(Shape::convex_polygon(
        [
            (18., 6.),
            (46., 6.),
            (58., 32.),
            (46., 58.),
            (18., 58.),
            (6., 32.),
        ]
        .iter()
        .map(|&(x, y)| at(x, y))
        .collect(),
        WELL,
        Stroke::NONE,
    ));
    let bar = Stroke::new(5.5 * s, ORANGE);
    for (a, b) in [
        ((21., 8.), (43., 8.)),
        ((48., 12.), (57., 29.)),
        ((57., 35.), (48., 52.)),
        ((43., 56.), (21., 56.)),
        ((16., 52.), (7., 35.)),
        ((7., 29.), (16., 12.)),
    ] {
        p.line_segment([at(a.0, a.1), at(b.0, b.1)], bar);
    }
    // "N": two posts and a diagonal.
    p.rect_filled(Rect::from_two_pos(at(20., 20.), at(26., 44.)), 0.0, INK);
    p.rect_filled(Rect::from_two_pos(at(38., 20.), at(44., 44.)), 0.0, INK);
    p.line_segment([at(23., 21.), at(41., 43.)], Stroke::new(6.0 * s, INK));
    p.line_segment([at(25., 20.), at(39., 44.)], Stroke::new(2.5 * s, ORANGE));
}

/// A card: the primary surface with its hairline border.
pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(16, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical(add).inner
        })
        .inner
}

/// A card that fills a given rect with explicit `(x, y)` inner padding.
pub fn card_in_padded(
    ui: &mut Ui,
    rect: Rect,
    accent: bool,
    pad: egui::Vec2,
    add: impl FnOnce(&mut Ui),
) {
    let p = ui.painter();
    p.rect_filled(rect, 8.0, SURFACE);
    p.rect_stroke(rect, 8.0, Stroke::new(1.0, BORDER), StrokeKind::Inside);
    if accent {
        p.hline(
            rect.left() + 6.0..=rect.right() - 6.0,
            rect.top() + 1.0,
            Stroke::new(2.0, ORANGE),
        );
    }
    at(ui, rect.shrink2(pad), add);
}

/// Lay out inside a fixed rect, clipped to it.
pub fn at<R>(ui: &mut Ui, rect: Rect, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
        ui.set_clip_rect(rect.intersect(ui.clip_rect()));
        add(ui)
    })
    .inner
}

/// A quiet toggle chip. `on` draws it selected.
pub fn chip(ui: &mut Ui, text: &str, on: bool) -> bool {
    let (fg, bg, border) = if on {
        (INK, ORANGE_BG, ORANGE)
    } else {
        (INK2, SURFACE, BORDER)
    };
    let b = egui::Button::new(egui::RichText::new(text).font(semi(13.0)).color(fg))
        .fill(bg)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(5);
    ui.add(b)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

/// A small coloured label.
pub fn label_pill(ui: &mut Ui, text: &str, fg: Color32, bg: Color32, border: Color32) -> Response {
    let g = ui
        .painter()
        .layout_no_wrap(text.to_owned(), monob(12.5), fg);
    let (rect, resp) = ui.allocate_exact_size(g.size() + vec2(18.0, 8.0), Sense::hover());
    ui.painter().rect_filled(rect, 4.0, bg);
    ui.painter()
        .rect_stroke(rect, 4.0, Stroke::new(1.0, border), StrokeKind::Inside);
    ui.painter().galley(rect.center() - g.size() / 2.0, g, fg);
    resp
}

/// Result colours: text, background, border.
pub fn outcome_colors(o: engine::Outcome) -> (Color32, Color32, Color32) {
    match o {
        engine::Outcome::Win => (WIN_TXT, WIN_BG, WIN_BORDER),
        engine::Outcome::Loss => (LOSS_TXT, LOSS_BG, LOSS_BORDER),
        _ => (INK2, NEUTRAL_BG, BORDER_HI),
    }
}

pub fn outcome_word(o: engine::Outcome) -> &'static str {
    match o {
        engine::Outcome::Win => "WIN",
        engine::Outcome::Loss => "LOSS",
        engine::Outcome::Draw => "DRAW",
        engine::Outcome::Unknown => "NO RESULT",
    }
}
