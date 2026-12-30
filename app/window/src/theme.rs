//! Nem palette and fonts.
use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle,
};
use std::sync::Arc;

/// Nem Obsidian main canvas.
pub const BG: Color32 = Color32::from_rgb(0x0D, 0x0D, 0x0D);
pub const SURFACE: Color32 = Color32::from_rgb(0x16, 0x16, 0x16);
pub const SURFACE2: Color32 = Color32::from_rgb(0x1E, 0x1E, 0x1E);
/// Hover fill for buttons and selectable rows.
#[allow(dead_code)]
pub const SURFACE_HI: Color32 = Color32::from_rgb(0x26, 0x26, 0x26);
pub const WELL: Color32 = Color32::from_rgb(0x09, 0x09, 0x09);
/// Top bar and rails.
pub const RAIL: Color32 = Color32::from_rgb(0x11, 0x11, 0x11);
pub const BORDER: Color32 = Color32::from_rgb(0x2D, 0x2D, 0x2D);
pub const BORDER_HI: Color32 = Color32::from_rgb(0x42, 0x42, 0x42);
pub const ROW_LINE: Color32 = Color32::from_rgb(0x22, 0x22, 0x22);
pub const GRID: Color32 = Color32::from_rgb(0x26, 0x26, 0x26);
pub const INK: Color32 = Color32::from_rgb(0xF3, 0xF3, 0xF3);
pub const INK2: Color32 = Color32::from_rgb(0xC8, 0xC8, 0xC8);
/// Passes WCAG AA+ (>= 6.3:1) on BG, RAIL, SURFACE, and SURFACE2.
pub const MUTED: Color32 = Color32::from_rgb(0x9E, 0x9E, 0x9E);
/// Muted ink for small-sample rows.
pub const INK3: Color32 = Color32::from_rgb(0xB0, 0xB0, 0xB0);
/// Nem Blaze Orange: only the active focal point.
pub const ORANGE: Color32 = Color32::from_rgb(0xFF, 0x6A, 0x00);
pub const ORANGE_HI: Color32 = Color32::from_rgb(0xFF, 0x85, 0x33);
/// Secondary warm highlight / passive status sub-accent.
#[allow(dead_code)]
pub const BRONZE: Color32 = Color32::from_rgb(0xE0, 0x95, 0x48);
/// Orange at 12% over a card.
pub const ORANGE_BG: Color32 = Color32::from_rgb(0x26, 0x18, 0x10);
pub const GOLD: Color32 = Color32::from_rgb(0xF5, 0xB8, 0x41);
pub const INFO: Color32 = Color32::from_rgb(0x52, 0xD0, 0xF0);
pub const WIN: Color32 = Color32::from_rgb(0x38, 0xD3, 0x99);
pub const WIN_TXT: Color32 = Color32::from_rgb(0x38, 0xD3, 0x99);
pub const WIN_BG: Color32 = Color32::from_rgb(0x12, 0x2A, 0x22);
pub const WIN_BORDER: Color32 = Color32::from_rgb(0x23, 0x61, 0x4F);
pub const LOSS: Color32 = Color32::from_rgb(0xF2, 0x6B, 0x6B);
pub const LOSS_TXT: Color32 = Color32::from_rgb(0xF2, 0x6B, 0x6B);
pub const LOSS_BG: Color32 = Color32::from_rgb(0x2C, 0x16, 0x1A);
pub const LOSS_BORDER: Color32 = Color32::from_rgb(0x75, 0x39, 0x3F);
pub const NEUTRAL_BG: Color32 = Color32::from_rgb(0x1E, 0x1E, 0x1E);

pub fn class_color(class: &str) -> Color32 {
    match class {
        "Hunter" => Color32::from_rgb(0xAA, 0xD3, 0x72),
        "Rogue" => Color32::from_rgb(0xF5, 0xDC, 0x56),
        "Shaman" => Color32::from_rgb(0x4B, 0xA3, 0xFF),
        "Druid" => Color32::from_rgb(0xFF, 0x8C, 0x2A),
        "Warlock" => Color32::from_rgb(0xA4, 0xA5, 0xF9),
        "Mage" => Color32::from_rgb(0x52, 0xD0, 0xF0),
        "Monk" => Color32::from_rgb(0x2C, 0xF5, 0xA5),
        "Priest" => Color32::from_rgb(0xF3, 0xEF, 0xE6),
        "Paladin" => Color32::from_rgb(0xF4, 0x8C, 0xBA),
        "Warrior" => Color32::from_rgb(0xD2, 0xAC, 0x82),
        "Death Knight" => Color32::from_rgb(0xE6, 0x52, 0x6A),
        "Demon Hunter" => Color32::from_rgb(0xC7, 0x63, 0xEB),
        "Evoker" => Color32::from_rgb(0x4D, 0xB8, 0x9E),
        _ => INK3,
    }
}

pub fn body(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}
pub fn semi(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semi".into()))
}
pub fn display(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("display".into()))
}
pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}
pub fn monob(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("monob".into()))
}

/// A font that ships with Windows, read from the Windows folder. Nothing is bundled or
/// copied, so no licence file is needed for it.
#[cfg(windows)]
fn system_font(file: &str, weight: Option<f32>) -> Option<FontData> {
    let root = std::env::var_os("WINDIR")?;
    let bytes = std::fs::read(std::path::Path::new(&root).join("Fonts").join(file)).ok()?;
    let mut data = FontData::from_owned(bytes);
    if let Some(w) = weight {
        data.tweak.coords = egui::epaint::text::VariationCoords::new([(b"wght", w)]);
    }
    Some(data)
}

#[cfg(not(windows))]
fn system_font(_file: &str, _weight: Option<f32>) -> Option<FontData> {
    None
}

/// Segoe UI, Bahnschrift and Cascadia Mono where Windows has them. Barlow and IBM Plex
/// Mono (both SIL OFL 1.1, licences beside the exe) are the fallback.
pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let bundled: [(&str, &'static [u8]); 5] = [
        (
            "barlow",
            include_bytes!("../assets/fonts/Barlow-Medium.ttf"),
        ),
        (
            "barlow-semi",
            include_bytes!("../assets/fonts/Barlow-SemiBold.ttf"),
        ),
        (
            "barlow-bold",
            include_bytes!("../assets/fonts/BarlowSemiCondensed-Bold.ttf"),
        ),
        (
            "plex",
            include_bytes!("../assets/fonts/IBMPlexMono-Regular.ttf"),
        ),
        (
            "plex-bold",
            include_bytes!("../assets/fonts/IBMPlexMono-SemiBold.ttf"),
        ),
    ];
    for (name, bytes) in bundled {
        fonts
            .font_data
            .insert(name.into(), Arc::new(FontData::from_static(bytes)));
    }
    let families = [
        (
            FontFamily::Proportional,
            "segoeui.ttf",
            None,
            "barlow",
            "plex",
        ),
        (
            FontFamily::Name("semi".into()),
            "seguisb.ttf",
            None,
            "barlow-semi",
            "plex",
        ),
        (
            FontFamily::Name("display".into()),
            "bahnschrift.ttf",
            Some(700.0),
            "barlow-bold",
            "plex",
        ),
        (
            FontFamily::Monospace,
            "CascadiaMono.ttf",
            Some(400.0),
            "plex",
            "barlow",
        ),
        (
            FontFamily::Name("monob".into()),
            "CascadiaMono.ttf",
            Some(700.0),
            "plex-bold",
            "barlow",
        ),
    ];
    // Symbol fallback font(s) so UI glyphs (`▶`, `⏸`, `▾`, `‹`, `›`, `−`) never render as missing boxes
    // in Proportional/semi/display families on Windows.
    let mut symbol_fallbacks: Vec<String> = Vec::new();
    for (name, file) in [
        ("system-sym-mono", "CascadiaMono.ttf"),
        ("system-sym-ui", "seguisym.ttf"),
    ] {
        if let Some(data) = system_font(file, None) {
            fonts.font_data.insert(name.into(), Arc::new(data));
            symbol_fallbacks.push(name.into());
        }
    }
    for (i, (family, file, weight, fallback, last)) in families.into_iter().enumerate() {
        let mut chain = vec![fallback.to_string(), last.to_string()];
        if let Some(data) = system_font(file, weight) {
            let name = format!("system-{i}");
            fonts.font_data.insert(name.clone(), Arc::new(data));
            chain.insert(0, name);
        }
        for sym in &symbol_fallbacks {
            if !chain.contains(sym) {
                chain.push(sym.clone());
            }
        }
        fonts.families.insert(family, chain);
    }
    ctx.set_fonts(fonts);

    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BG;
    visuals.window_fill = SURFACE2;
    visuals.window_stroke = Stroke::new(1.0, BORDER_HI);
    visuals.extreme_bg_color = WELL;
    visuals.override_text_color = Some(INK);
    visuals.hyperlink_color = ORANGE_HI;
    visuals.selection.bg_fill = ORANGE;
    visuals.selection.stroke = Stroke::new(1.0, BG);
    for w in [
        &mut visuals.widgets.noninteractive,
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        w.corner_radius = CornerRadius::same(5);
    }
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, INK2);
    visuals.widgets.inactive.bg_fill = WELL;
    visuals.widgets.inactive.weak_bg_fill = WELL;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, INK2);
    visuals.widgets.hovered.bg_fill = SURFACE_HI;
    visuals.widgets.hovered.weak_bg_fill = SURFACE_HI;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, BORDER_HI);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, INK);
    visuals.widgets.active.bg_fill = ORANGE;
    visuals.widgets.active.weak_bg_fill = ORANGE;
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, BG);
    visuals.widgets.open.bg_fill = SURFACE2;
    visuals.widgets.open.weak_bg_fill = SURFACE2;
    ctx.set_visuals(visuals);
    ctx.global_style_mut(|s| {
        s.text_styles.insert(TextStyle::Body, body(14.5));
        s.text_styles.insert(TextStyle::Button, semi(14.0));
        s.text_styles.insert(TextStyle::Small, body(13.0));
        s.text_styles.insert(TextStyle::Monospace, mono(13.5));
        s.text_styles.insert(TextStyle::Heading, display(20.0));
        s.spacing.item_spacing = egui::vec2(6.0, 4.0);
        s.spacing.button_padding = egui::vec2(9.0, 3.0);
        s.spacing.scroll.bar_width = 6.0;
        s.spacing.scroll.floating = false;
        s.interaction.tooltip_delay = 0.0;
        s.interaction.show_tooltips_only_when_still = false;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rel_lum(c: Color32) -> f64 {
        let chan = |v: u8| {
            let s = f64::from(v) / 255.0;
            if s <= 0.03928 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * chan(c.r()) + 0.7152 * chan(c.g()) + 0.0722 * chan(c.b())
    }

    fn contrast(a: Color32, b: Color32) -> f64 {
        let (l1, l2) = (rel_lum(a), rel_lum(b));
        let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn nem_obsidian_neutral_ladder_has_zero_cool_blue_drift() {
        let neutrals = [
            ("WELL", WELL, (0x09, 0x09, 0x09)),
            ("BG", BG, (0x0D, 0x0D, 0x0D)),
            ("RAIL", RAIL, (0x11, 0x11, 0x11)),
            ("SURFACE", SURFACE, (0x16, 0x16, 0x16)),
            ("SURFACE2", SURFACE2, (0x1E, 0x1E, 0x1E)),
            ("SURFACE_HI", SURFACE_HI, (0x26, 0x26, 0x26)),
            ("ROW_LINE", ROW_LINE, (0x22, 0x22, 0x22)),
            ("GRID", GRID, (0x26, 0x26, 0x26)),
            ("BORDER", BORDER, (0x2D, 0x2D, 0x2D)),
            ("BORDER_HI", BORDER_HI, (0x42, 0x42, 0x42)),
            ("NEUTRAL_BG", NEUTRAL_BG, (0x1E, 0x1E, 0x1E)),
            ("INK", INK, (0xF3, 0xF3, 0xF3)),
            ("INK2", INK2, (0xC8, 0xC8, 0xC8)),
            ("MUTED", MUTED, (0x9E, 0x9E, 0x9E)),
            ("INK3", INK3, (0xB0, 0xB0, 0xB0)),
        ];
        for (name, actual, (r, g, b)) in neutrals {
            assert_eq!(
                actual,
                Color32::from_rgb(r, g, b),
                "neutral token {name} drifted from canonical Nem-Obsidian"
            );
            assert!(
                actual.r() == actual.g() && actual.g() == actual.b(),
                "neutral token {name} must be pure neutral (r==g==b), got {actual:?}"
            );
        }
        assert!(contrast(INK, SURFACE) >= 15.5, "INK on SURFACE contrast");
        assert!(contrast(INK2, SURFACE) >= 10.5, "INK2 on SURFACE contrast");
        assert!(contrast(MUTED, SURFACE) >= 6.3, "MUTED on SURFACE contrast");
    }

    #[test]
    fn brand_and_protected_semantic_colors_remain_intact() {
        assert_eq!(ORANGE, Color32::from_rgb(0xFF, 0x6A, 0x00));
        assert_eq!(BRONZE, Color32::from_rgb(0xE0, 0x95, 0x48));
        assert_eq!(ORANGE_BG, Color32::from_rgb(0x26, 0x18, 0x10));
        assert_eq!(WIN, Color32::from_rgb(0x38, 0xD3, 0x99));
        assert_eq!(WIN_BG, Color32::from_rgb(0x12, 0x2A, 0x22));
        assert_eq!(WIN_BORDER, Color32::from_rgb(0x23, 0x61, 0x4F));
        assert_eq!(LOSS, Color32::from_rgb(0xF2, 0x6B, 0x6B));
        assert_eq!(LOSS_BG, Color32::from_rgb(0x2C, 0x16, 0x1A));
        assert_eq!(LOSS_BORDER, Color32::from_rgb(0x75, 0x39, 0x3F));
        assert_eq!(GOLD, Color32::from_rgb(0xF5, 0xB8, 0x41));
        assert_eq!(INFO, Color32::from_rgb(0x52, 0xD0, 0xF0));

        for (class, expected) in [
            ("Hunter", Color32::from_rgb(0xAA, 0xD3, 0x72)),
            ("Rogue", Color32::from_rgb(0xF5, 0xDC, 0x56)),
            ("Shaman", Color32::from_rgb(0x4B, 0xA3, 0xFF)),
            ("Druid", Color32::from_rgb(0xFF, 0x8C, 0x2A)),
            ("Warlock", Color32::from_rgb(0xA4, 0xA5, 0xF9)),
            ("Mage", Color32::from_rgb(0x52, 0xD0, 0xF0)),
            ("Monk", Color32::from_rgb(0x2C, 0xF5, 0xA5)),
            ("Priest", Color32::from_rgb(0xF3, 0xEF, 0xE6)),
            ("Paladin", Color32::from_rgb(0xF4, 0x8C, 0xBA)),
            ("Warrior", Color32::from_rgb(0xD2, 0xAC, 0x82)),
            ("Death Knight", Color32::from_rgb(0xE6, 0x52, 0x6A)),
            ("Demon Hunter", Color32::from_rgb(0xC7, 0x63, 0xEB)),
            ("Evoker", Color32::from_rgb(0x4D, 0xB8, 0x9E)),
        ] {
            assert_eq!(
                class_color(class),
                expected,
                "WoW class color for {class} changed"
            );
            assert!(
                contrast(expected, SURFACE) >= 4.5,
                "WoW class color for {class} must remain readable on #161616 SURFACE"
            );
        }
    }
}
