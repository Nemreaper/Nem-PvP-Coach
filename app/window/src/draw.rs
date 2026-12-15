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
    p.rect_filled(rect, 1.0, bg);
    p.rect_stroke(rect, 1.0, Stroke::new(1.0, border), StrokeKind::Inside);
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

/// Window icon rasterised from the same shapes.
pub fn icon() -> egui::IconData {
    let n = 64usize;
    let mut rgba = vec![0u8; n * n * 4];
    let hex = [
        (18., 6.),
        (46., 6.),
        (58., 32.),
        (46., 58.),
        (18., 58.),
        (6., 32.),
    ];
    let inside = |x: f32, y: f32| {
        let mut c = false;
        let mut j = hex.len() - 1;
        for i in 0..hex.len() {
            let (xi, yi) = hex[i];
            let (xj, yj) = hex[j];
            if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
                c = !c;
            }
            j = i;
        }
        c
    };
    let seg = |x: f32, y: f32, a: (f32, f32), b: (f32, f32)| {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let t = (((x - a.0) * dx + (y - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        ((x - a.0 - t * dx).powi(2) + (y - a.1 - t * dy).powi(2)).sqrt()
    };
    let bars = [
        ((21., 8.), (43., 8.)),
        ((48., 12.), (57., 29.)),
        ((57., 35.), (48., 52.)),
        ((43., 56.), (21., 56.)),
        ((16., 52.), (7., 35.)),
        ((7., 29.), (16., 12.)),
    ];
    for py in 0..n {
        for px in 0..n {
            let (x, y) = (px as f32 + 0.5, py as f32 + 0.5);
            let mut c: Option<Color32> = None;
            if inside(x, y) {
                c = Some(WELL);
            }
            if bars.iter().any(|&(a, b)| seg(x, y, a, b) <= 2.9) {
                c = Some(ORANGE);
            }
            let post = (20.0..26.0).contains(&x) || (38.0..44.0).contains(&x);
            if (post && (20.0..44.0).contains(&y)) || seg(x, y, (23., 21.), (41., 43.)) <= 3.0 {
                c = Some(INK);
            }
            if seg(x, y, (25., 20.), (39., 44.)) <= 1.3 {
                c = Some(ORANGE);
            }
            if let Some(c) = c {
                let i = (py * n + px) * 4;
                rgba[i..i + 4].copy_from_slice(&[c.r(), c.g(), c.b(), 255]);
            }
        }
    }
    egui::IconData {
        rgba,
        width: n as u32,
        height: n as u32,
    }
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

/// A card that fills a given rect exactly.
pub fn card_in(ui: &mut Ui, rect: Rect, accent: bool, add: impl FnOnce(&mut Ui)) {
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
    at(ui, rect.shrink2(vec2(16.0, 12.0)), add);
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
