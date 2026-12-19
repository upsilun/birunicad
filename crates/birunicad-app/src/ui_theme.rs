use biruni_render::{Appearance, Rgba, ThemeColors};
use egui::{Color32, CornerRadius, FontFamily, FontId, Margin, Stroke, Style, TextStyle, Visuals};

pub fn to_color32(c: Rgba) -> Color32 {
    Color32::from_rgba_unmultiplied(c.0[0], c.0[1], c.0[2], c.0[3])
}

/// Applies Kelvin's Architectural Porcelain (Light) or Cold (Dark) OKLCH token discipline to `egui`.
pub fn apply_biruni_theme(ctx: &egui::Context, appearance: Appearance) {
    let tc: ThemeColors = appearance.colors();
    let mut style = Style::default();

    let mut visuals = match appearance {
        Appearance::Porcelain => Visuals::light(),
        Appearance::Cold => Visuals::dark(),
    };

    visuals.override_text_color = Some(to_color32(tc.ink));
    visuals.panel_fill = to_color32(tc.panel);
    visuals.window_fill = to_color32(tc.overlay);
    visuals.extreme_bg_color = to_color32(tc.well);
    visuals.faint_bg_color = to_color32(tc.hover);
    visuals.window_stroke = Stroke::new(1.0_f32, to_color32(tc.edge));
    visuals.window_corner_radius = CornerRadius::same(10);
    visuals.menu_corner_radius = CornerRadius::same(8);

    visuals.selection.bg_fill = to_color32(tc.accent_wash);
    visuals.selection.stroke = Stroke::new(1.5_f32, to_color32(tc.accent));

    let r_btn = CornerRadius::same(7);
    visuals.widgets.noninteractive.bg_fill = to_color32(tc.panel);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, to_color32(tc.rule));
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, to_color32(tc.ink_muted));
    visuals.widgets.noninteractive.corner_radius = r_btn;

    visuals.widgets.inactive.bg_fill = to_color32(tc.raised);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, to_color32(tc.edge));
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, to_color32(tc.ink));
    visuals.widgets.inactive.corner_radius = r_btn;

    visuals.widgets.hovered.bg_fill = to_color32(tc.hover);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, to_color32(tc.accent));
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, to_color32(tc.ink));
    visuals.widgets.hovered.corner_radius = r_btn;

    visuals.widgets.active.bg_fill = to_color32(tc.active);
    visuals.widgets.active.bg_stroke = Stroke::new(1.2_f32, to_color32(tc.accent));
    visuals.widgets.active.fg_stroke = Stroke::new(1.2_f32, to_color32(tc.ink));
    visuals.widgets.active.corner_radius = r_btn;

    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    style.spacing.window_margin = Margin::same(12);

    style.text_styles.insert(
        TextStyle::Heading,
        FontId::new(15.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Body,
        FontId::new(12.5, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Button,
        FontId::new(12.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Monospace,
        FontId::new(12.0, FontFamily::Monospace),
    );
    style.text_styles.insert(
        TextStyle::Small,
        FontId::new(11.0, FontFamily::Proportional),
    );

    ctx.set_style(style);
}
