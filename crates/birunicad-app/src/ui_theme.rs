use biruni_render::{Appearance, Rgba};
use egui::{
    Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Stroke, Style,
    TextStyle, Visuals,
};
use std::path::Path;
use std::sync::Arc;

pub fn to_color32(c: Rgba) -> Color32 {
    Color32::from_rgba_unmultiplied(c.0[0], c.0[1], c.0[2], c.0[3])
}

#[derive(Clone, Copy)]
pub struct WorkstationPalette {
    pub canvas_bg: Color32,
    pub panel_bg: Color32,
    pub header_bg: Color32,
    pub ribbon_bg: Color32,
    pub well_bg: Color32,
    pub widget_bg: Color32,
    pub widget_hover: Color32,
    pub widget_active: Color32,
    pub border: Color32,
    pub grid_minor: Color32,
    pub grid_major: Color32,
    pub ruler_bg: Color32,
    pub ruler_tick: Color32,
    pub text_primary: Color32,
    pub text_muted: Color32,
    pub accent: Color32,
    pub accent_fill: Color32,
    pub ok: Color32,
    pub warn: Color32,
    pub err: Color32,
}

pub fn workstation_palette(appearance: Appearance) -> WorkstationPalette {
    match appearance {
        Appearance::Cold => WorkstationPalette {
            canvas_bg: Color32::from_rgb(15, 18, 23),
            panel_bg: Color32::from_rgb(24, 28, 35),
            header_bg: Color32::from_rgb(18, 21, 27),
            ribbon_bg: Color32::from_rgb(28, 33, 41),
            well_bg: Color32::from_rgb(16, 19, 24),
            widget_bg: Color32::from_rgb(35, 41, 51),
            widget_hover: Color32::from_rgb(46, 54, 68),
            widget_active: Color32::from_rgb(25, 68, 118),
            border: Color32::from_rgb(45, 52, 64),
            grid_minor: Color32::from_rgba_unmultiplied(64, 74, 90, 48),
            grid_major: Color32::from_rgba_unmultiplied(88, 102, 124, 92),
            ruler_bg: Color32::from_rgb(20, 24, 30),
            ruler_tick: Color32::from_rgb(136, 148, 166),
            text_primary: Color32::from_rgb(230, 236, 243),
            text_muted: Color32::from_rgb(144, 156, 173),
            accent: Color32::from_rgb(56, 189, 248),
            accent_fill: Color32::from_rgba_unmultiplied(56, 189, 248, 42),
            ok: Color32::from_rgb(52, 211, 153),
            warn: Color32::from_rgb(251, 191, 36),
            err: Color32::from_rgb(248, 113, 113),
        },
        Appearance::Porcelain => WorkstationPalette {
            canvas_bg: Color32::from_rgb(246, 248, 250),
            panel_bg: Color32::from_rgb(236, 240, 245),
            header_bg: Color32::from_rgb(226, 231, 238),
            ribbon_bg: Color32::from_rgb(232, 236, 242),
            well_bg: Color32::from_rgb(255, 255, 255),
            widget_bg: Color32::from_rgb(244, 246, 249),
            widget_hover: Color32::from_rgb(226, 234, 246),
            widget_active: Color32::from_rgb(206, 224, 250),
            border: Color32::from_rgb(198, 206, 218),
            grid_minor: Color32::from_rgba_unmultiplied(160, 172, 188, 65),
            grid_major: Color32::from_rgba_unmultiplied(128, 142, 162, 115),
            ruler_bg: Color32::from_rgb(228, 233, 240),
            ruler_tick: Color32::from_rgb(84, 96, 112),
            text_primary: Color32::from_rgb(22, 27, 34),
            text_muted: Color32::from_rgb(92, 104, 120),
            accent: Color32::from_rgb(11, 99, 229),
            accent_fill: Color32::from_rgba_unmultiplied(11, 99, 229, 34),
            ok: Color32::from_rgb(18, 138, 84),
            warn: Color32::from_rgb(186, 116, 10),
            err: Color32::from_rgb(208, 42, 42),
        },
    }
}

/// Loads native crisp OS fonts (`Segoe UI Semibold` / `Segoe UI` + `Cascadia Mono` / `Consolas`)
/// so UI labels, property tables, and CAD coordinate telemetry render razor-sharp instead of soft default fonts.
pub fn install_workstation_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();

    let ui_candidates = [
        r"C:\Windows\Fonts\seguisb.ttf",
        r"C:\Windows\Fonts\segoeui.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/System/Library/Fonts/SFNS.ttf",
    ];
    for p in ui_candidates {
        if Path::new(p).exists() {
            if let Ok(bytes) = std::fs::read(p) {
                fonts.font_data.insert(
                    "cad_ui".to_owned(),
                    Arc::new(FontData::from_owned(bytes)),
                );
                if let Some(fam) = fonts.families.get_mut(&FontFamily::Proportional) {
                    fam.insert(0, "cad_ui".to_owned());
                }
                break;
            }
        }
    }

    let mono_candidates = [
        r"C:\Windows\Fonts\CascadiaMono.ttf",
        r"C:\Windows\Fonts\consola.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
        "/System/Library/Fonts/Menlo.ttc",
    ];
    for p in mono_candidates {
        if Path::new(p).exists() {
            if let Ok(bytes) = std::fs::read(p) {
                fonts.font_data.insert(
                    "cad_mono".to_owned(),
                    Arc::new(FontData::from_owned(bytes)),
                );
                if let Some(fam) = fonts.families.get_mut(&FontFamily::Monospace) {
                    fam.insert(0, "cad_mono".to_owned());
                }
                break;
            }
        }
    }

    ctx.set_fonts(fonts);
}

/// Applies dense, sharp industrial CAD workstation styling (2px precision bevels, 1px technical borders, high-contrast slate tokens).
pub fn apply_biruni_theme(ctx: &egui::Context, appearance: Appearance) {
    let wp = workstation_palette(appearance);
    let mut style = Style::default();

    let mut visuals = match appearance {
        Appearance::Porcelain => Visuals::light(),
        Appearance::Cold => Visuals::dark(),
    };

    let r_cad = CornerRadius::same(2);
    visuals.override_text_color = Some(wp.text_primary);
    visuals.panel_fill = wp.panel_bg;
    visuals.window_fill = wp.panel_bg;
    visuals.extreme_bg_color = wp.well_bg;
    visuals.faint_bg_color = wp.ribbon_bg;
    visuals.window_stroke = Stroke::new(1.0_f32, wp.border);
    visuals.window_corner_radius = CornerRadius::same(3);
    visuals.menu_corner_radius = CornerRadius::same(2);

    visuals.selection.bg_fill = wp.accent_fill;
    visuals.selection.stroke = Stroke::new(1.2_f32, wp.accent);

    visuals.widgets.noninteractive.bg_fill = wp.panel_bg;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, wp.border);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, wp.text_muted);
    visuals.widgets.noninteractive.corner_radius = r_cad;

    visuals.widgets.inactive.bg_fill = wp.widget_bg;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, wp.border);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, wp.text_primary);
    visuals.widgets.inactive.corner_radius = r_cad;

    visuals.widgets.hovered.bg_fill = wp.widget_hover;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, wp.accent);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, wp.text_primary);
    visuals.widgets.hovered.corner_radius = r_cad;

    visuals.widgets.active.bg_fill = wp.widget_active;
    visuals.widgets.active.bg_stroke = Stroke::new(1.2_f32, wp.accent);
    visuals.widgets.active.fg_stroke = Stroke::new(1.2_f32, wp.text_primary);
    visuals.widgets.active.corner_radius = r_cad;

    visuals.widgets.open.bg_fill = wp.widget_hover;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, wp.accent);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, wp.text_primary);
    visuals.widgets.open.corner_radius = r_cad;

    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(5.0, 4.0);
    style.spacing.button_padding = egui::vec2(7.0, 3.0);
    style.spacing.window_margin = Margin::same(8);
    style.spacing.indent = 12.0;

    style.text_styles.insert(
        TextStyle::Heading,
        FontId::new(13.5, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Body,
        FontId::new(12.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Button,
        FontId::new(11.5, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Monospace,
        FontId::new(11.5, FontFamily::Monospace),
    );
    style.text_styles.insert(
        TextStyle::Small,
        FontId::new(10.5, FontFamily::Proportional),
    );

    ctx.set_style(style);
}
