use crate::ui_theme::WorkstationPalette;
use egui::{Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, Ui, Vec2};

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CadIcon {
    Home,
    NewProject,
    OpenFolder,
    Save,
    ImportCad,
    Undo,
    Redo,
    Schematic,
    PcbBoard,
    View3D,
    GerberCam,
    Libraries,
    BomAssembly,
    Select,
    Lasso,
    Measure,
    RouteTrack,
    DiffPair,
    TuneDelay,
    PlaceVia,
    CopperZone,
    SilkText,
    DrawWire,
    DrawBus,
    PlaceSymbol,
    NetLabel,
    NoConnect,
    FocusLayer,
    DrcCheck,
    Autoroute,
    ZoomFit,
}

/// Renders a crisp, anti-aliased vector CAD icon inside `rect`.
pub fn paint_cad_icon(painter: &Painter, rect: Rect, icon: CadIcon, fg: Color32, accent: Color32) {
    let r = rect.shrink(1.5);
    let c = r.center();
    let w = r.width();
    let h = r.height();
    let pt = |nx: f32, ny: f32| -> Pos2 { Pos2::new(r.left() + nx * w, r.top() + ny * h) };
    let st = Stroke::new(1.65_f32, fg);
    let st_acc = Stroke::new(1.75_f32, accent);

    match icon {
        CadIcon::Home => {
            painter.add(Shape::line(vec![pt(0.10, 0.50), pt(0.50, 0.14), pt(0.90, 0.50)], st_acc));
            painter.add(Shape::line(
                vec![pt(0.22, 0.44), pt(0.22, 0.88), pt(0.78, 0.88), pt(0.78, 0.44)],
                st,
            ));
            painter.rect_stroke(
                Rect::from_two_pos(pt(0.42, 0.58), pt(0.58, 0.88)),
                0.0,
                st_acc,
                egui::StrokeKind::Inside,
            );
        }
        CadIcon::NewProject => {
            painter.add(Shape::closed_line(
                vec![pt(0.18, 0.10), pt(0.62, 0.10), pt(0.82, 0.30), pt(0.82, 0.90), pt(0.18, 0.90)],
                st,
            ));
            painter.line_segment([pt(0.50, 0.42), pt(0.50, 0.74)], st_acc);
            painter.line_segment([pt(0.34, 0.58), pt(0.66, 0.58)], st_acc);
        }
        CadIcon::OpenFolder => {
            painter.add(Shape::closed_line(
                vec![
                    pt(0.10, 0.24),
                    pt(0.38, 0.24),
                    pt(0.46, 0.34),
                    pt(0.88, 0.34),
                    pt(0.84, 0.84),
                    pt(0.14, 0.84),
                ],
                st_acc,
            ));
            painter.line_segment([pt(0.14, 0.46), pt(0.86, 0.46)], st);
        }
        CadIcon::Save => {
            painter.add(Shape::closed_line(
                vec![pt(0.14, 0.14), pt(0.74, 0.14), pt(0.86, 0.26), pt(0.86, 0.86), pt(0.14, 0.86)],
                st,
            ));
            painter.rect_filled(Rect::from_two_pos(pt(0.28, 0.14), pt(0.66, 0.38)), 1.0, accent);
            painter.rect_stroke(
                Rect::from_two_pos(pt(0.26, 0.54), pt(0.74, 0.86)),
                1.0,
                st,
                egui::StrokeKind::Inside,
            );
        }
        CadIcon::ImportCad => {
            painter.rect_stroke(
                Rect::from_two_pos(pt(0.20, 0.20), pt(0.84, 0.84)),
                2.0,
                st,
                egui::StrokeKind::Inside,
            );
            painter.line_segment([pt(0.08, 0.52), pt(0.60, 0.52)], st_acc);
            painter.add(Shape::line(vec![pt(0.44, 0.34), pt(0.62, 0.52), pt(0.44, 0.70)], st_acc));
        }
        CadIcon::Undo => {
            painter.add(Shape::line(vec![pt(0.40, 0.24), pt(0.18, 0.44), pt(0.40, 0.64)], st_acc));
            painter.add(Shape::line(
                vec![pt(0.20, 0.44), pt(0.66, 0.44), pt(0.80, 0.58), pt(0.80, 0.78), pt(0.54, 0.78)],
                st,
            ));
        }
        CadIcon::Redo => {
            painter.add(Shape::line(vec![pt(0.60, 0.24), pt(0.82, 0.44), pt(0.60, 0.64)], st_acc));
            painter.add(Shape::line(
                vec![pt(0.80, 0.44), pt(0.34, 0.44), pt(0.20, 0.58), pt(0.20, 0.78), pt(0.46, 0.78)],
                st,
            ));
        }
        CadIcon::Schematic => {
            // Op-amp triangle + input/output leads
            painter.add(Shape::closed_line(
                vec![pt(0.26, 0.18), pt(0.78, 0.50), pt(0.26, 0.82)],
                Stroke::new(1.7_f32, Color32::from_rgb(235, 110, 110)),
            ));
            let w_st = Stroke::new(1.6_f32, Color32::from_rgb(74, 222, 128));
            painter.line_segment([pt(0.08, 0.36), pt(0.26, 0.36)], w_st);
            painter.line_segment([pt(0.08, 0.64), pt(0.26, 0.64)], w_st);
            painter.line_segment([pt(0.78, 0.50), pt(0.94, 0.50)], w_st);
        }
        CadIcon::PcbBoard => {
            painter.rect_stroke(
                Rect::from_two_pos(pt(0.12, 0.14), pt(0.88, 0.86)),
                1.5,
                Stroke::new(1.4_f32, Color32::from_rgb(250, 204, 21)),
                egui::StrokeKind::Inside,
            );
            let tr_st = Stroke::new(2.0_f32, Color32::from_rgb(239, 68, 68));
            painter.add(Shape::line(vec![pt(0.26, 0.70), pt(0.46, 0.50), pt(0.72, 0.50)], tr_st));
            let gold = Color32::from_rgb(234, 179, 8);
            painter.circle_filled(pt(0.26, 0.70), w * 0.10, gold);
            painter.circle_filled(pt(0.72, 0.50), w * 0.10, gold);
            painter.circle_filled(pt(0.32, 0.32), w * 0.08, accent);
        }
        CadIcon::View3D => {
            // Isometric 3D cube
            let top = vec![pt(0.50, 0.12), pt(0.86, 0.30), pt(0.50, 0.48), pt(0.14, 0.30)];
            let left = vec![pt(0.14, 0.30), pt(0.50, 0.48), pt(0.50, 0.88), pt(0.14, 0.70)];
            let right = vec![pt(0.50, 0.48), pt(0.86, 0.30), pt(0.86, 0.70), pt(0.50, 0.88)];
            painter.add(Shape::convex_polygon(top.clone(), accent.gamma_multiply(0.35), st_acc));
            painter.add(Shape::convex_polygon(left, fg.gamma_multiply(0.18), st));
            painter.add(Shape::convex_polygon(right, fg.gamma_multiply(0.10), st));
        }
        CadIcon::GerberCam => {
            // Three stacked CAM layers
            for (dy, col) in [
                (0.22_f32, Color32::from_rgb(59, 130, 246)),
                (0.0_f32, Color32::from_rgb(34, 197, 94)),
                (-0.22_f32, Color32::from_rgb(239, 68, 68)),
            ] {
                let cy = 0.52 + dy;
                painter.add(Shape::closed_line(
                    vec![pt(0.50, cy - 0.18), pt(0.86, cy), pt(0.50, cy + 0.18), pt(0.14, cy)],
                    Stroke::new(1.55_f32, col),
                ));
            }
        }
        CadIcon::Libraries => {
            painter.rect_stroke(
                Rect::from_two_pos(pt(0.28, 0.18), pt(0.72, 0.82)),
                1.5,
                st_acc,
                egui::StrokeKind::Inside,
            );
            for y in [0.30_f32, 0.50, 0.70] {
                painter.line_segment([pt(0.12, y), pt(0.28, y)], st);
                painter.line_segment([pt(0.72, y), pt(0.88, y)], st);
            }
        }
        CadIcon::BomAssembly => {
            for (idx, y) in [0.26_f32, 0.50, 0.74].into_iter().enumerate() {
                painter.circle_filled(
                    pt(0.20, y),
                    w * 0.06,
                    if idx == 0 { Color32::from_rgb(52, 211, 153) } else { accent },
                );
                painter.line_segment([pt(0.36, y), pt(0.86, y)], st);
            }
        }
        CadIcon::Select => {
            let poly = vec![
                pt(0.24, 0.14),
                pt(0.24, 0.82),
                pt(0.44, 0.64),
                pt(0.58, 0.88),
                pt(0.68, 0.82),
                pt(0.54, 0.58),
                pt(0.78, 0.58),
            ];
            painter.add(Shape::convex_polygon(
                vec![pt(0.24, 0.14), pt(0.24, 0.76), pt(0.74, 0.56)],
                accent.gamma_multiply(0.30),
                Stroke::NONE,
            ));
            painter.add(Shape::closed_line(poly, st_acc));
        }
        CadIcon::Lasso => {
            painter.circle_stroke(Pos2::new(c.x, c.y - h * 0.04), w * 0.32, st_acc);
            painter.circle_filled(pt(0.68, 0.76), w * 0.08, accent);
            painter.line_segment([pt(0.68, 0.76), pt(0.86, 0.88)], st);
        }
        CadIcon::Measure => {
            painter.line_segment([pt(0.14, 0.74), pt(0.86, 0.26)], st_acc);
            painter.line_segment([pt(0.10, 0.62), pt(0.22, 0.84)], st);
            painter.line_segment([pt(0.78, 0.16), pt(0.90, 0.38)], st);
            painter.line_segment([pt(0.36, 0.54), pt(0.42, 0.64)], st);
            painter.line_segment([pt(0.58, 0.39), pt(0.64, 0.49)], st);
        }
        CadIcon::RouteTrack => {
            let tr = Stroke::new(2.3_f32, accent);
            painter.add(Shape::line(vec![pt(0.18, 0.78), pt(0.44, 0.52), pt(0.80, 0.52), pt(0.80, 0.22)], tr));
            let gold = Color32::from_rgb(234, 179, 8);
            painter.circle_filled(pt(0.18, 0.78), w * 0.11, gold);
            painter.circle_filled(pt(0.80, 0.22), w * 0.11, gold);
        }
        CadIcon::DiffPair => {
            let p1 = Stroke::new(1.8_f32, accent);
            let p2 = Stroke::new(1.8_f32, Color32::from_rgb(248, 113, 113));
            painter.add(Shape::line(vec![pt(0.14, 0.72), pt(0.42, 0.44), pt(0.84, 0.44)], p1));
            painter.add(Shape::line(vec![pt(0.22, 0.84), pt(0.50, 0.56), pt(0.84, 0.56)], p2));
        }
        CadIcon::TuneDelay => {
            painter.add(Shape::line(
                vec![
                    pt(0.10, 0.68),
                    pt(0.26, 0.68),
                    pt(0.26, 0.28),
                    pt(0.46, 0.28),
                    pt(0.46, 0.72),
                    pt(0.66, 0.72),
                    pt(0.66, 0.28),
                    pt(0.86, 0.28),
                    pt(0.86, 0.52),
                ],
                st_acc,
            ));
        }
        CadIcon::PlaceVia => {
            let gold = Color32::from_rgb(234, 179, 8);
            painter.circle_filled(c, w * 0.34, gold);
            painter.circle_filled(c, w * 0.15, Color32::from_rgb(18, 22, 28));
            painter.circle_stroke(c, w * 0.35, Stroke::new(1.2_f32, accent));
        }
        CadIcon::CopperZone => {
            let poly = vec![pt(0.14, 0.18), pt(0.84, 0.18), pt(0.84, 0.82), pt(0.44, 0.82), pt(0.14, 0.56)];
            painter.add(Shape::convex_polygon(
                poly.clone(),
                accent.gamma_multiply(0.28),
                st_acc,
            ));
            painter.circle_filled(pt(0.56, 0.48), w * 0.11, Color32::from_rgb(234, 179, 8));
        }
        CadIcon::SilkText => {
            painter.line_segment([pt(0.20, 0.22), pt(0.80, 0.22)], st_acc);
            painter.line_segment([pt(0.50, 0.22), pt(0.50, 0.84)], st_acc);
            painter.line_segment([pt(0.36, 0.84), pt(0.64, 0.84)], st);
        }
        CadIcon::DrawWire => {
            let ws = Stroke::new(2.1_f32, Color32::from_rgb(74, 222, 128));
            painter.add(Shape::line(vec![pt(0.16, 0.76), pt(0.16, 0.32), pt(0.84, 0.32)], ws));
            painter.circle_filled(pt(0.16, 0.76), w * 0.09, Color32::from_rgb(74, 222, 128));
            painter.circle_filled(pt(0.84, 0.32), w * 0.09, Color32::from_rgb(74, 222, 128));
        }
        CadIcon::DrawBus => {
            let bs = Stroke::new(3.0_f32, Color32::from_rgb(96, 165, 250));
            painter.add(Shape::line(vec![pt(0.16, 0.80), pt(0.16, 0.28), pt(0.84, 0.28)], bs));
            painter.line_segment([pt(0.50, 0.28), pt(0.66, 0.48)], st);
        }
        CadIcon::PlaceSymbol => {
            painter.add(Shape::closed_line(
                vec![pt(0.22, 0.18), pt(0.76, 0.50), pt(0.22, 0.82)],
                st_acc,
            ));
            painter.circle_stroke(pt(0.82, 0.50), w * 0.06, st);
        }
        CadIcon::NetLabel => {
            painter.add(Shape::closed_line(
                vec![pt(0.14, 0.50), pt(0.32, 0.26), pt(0.86, 0.26), pt(0.86, 0.74), pt(0.32, 0.74)],
                st_acc,
            ));
            painter.line_segment([pt(0.42, 0.50), pt(0.74, 0.50)], st);
        }
        CadIcon::NoConnect => {
            let err = Stroke::new(2.0_f32, Color32::from_rgb(248, 113, 113));
            painter.line_segment([pt(0.22, 0.22), pt(0.78, 0.78)], err);
            painter.line_segment([pt(0.78, 0.22), pt(0.22, 0.78)], err);
        }
        CadIcon::FocusLayer => {
            painter.circle_stroke(c, w * 0.30, st_acc);
            painter.circle_filled(c, w * 0.12, accent);
        }
        CadIcon::DrcCheck => {
            painter.circle_stroke(c, w * 0.36, st);
            painter.add(Shape::line(
                vec![pt(0.30, 0.52), pt(0.45, 0.68), pt(0.72, 0.34)],
                Stroke::new(2.0_f32, Color32::from_rgb(52, 211, 153)),
            ));
        }
        CadIcon::Autoroute => {
            painter.add(Shape::line(vec![pt(0.14, 0.30), pt(0.42, 0.30), pt(0.62, 0.50), pt(0.86, 0.50)], st_acc));
            painter.add(Shape::line(vec![pt(0.14, 0.70), pt(0.42, 0.70), pt(0.56, 0.56)], st));
            painter.circle_filled(pt(0.86, 0.50), w * 0.08, accent);
        }
        CadIcon::ZoomFit => {
            painter.add(Shape::line(vec![pt(0.14, 0.34), pt(0.14, 0.14), pt(0.34, 0.14)], st_acc));
            painter.add(Shape::line(vec![pt(0.66, 0.14), pt(0.86, 0.14), pt(0.86, 0.34)], st_acc));
            painter.add(Shape::line(vec![pt(0.14, 0.66), pt(0.14, 0.86), pt(0.34, 0.86)], st_acc));
            painter.add(Shape::line(vec![pt(0.66, 0.86), pt(0.86, 0.86), pt(0.86, 0.66)], st_acc));
        }
    }
}

/// Large 56x48 px Left Vertical CAD Tool Tile with custom vector icon + clear label + left active accent bar.
pub fn left_tool_tile(
    ui: &mut Ui,
    icon: CadIcon,
    label: &str,
    tooltip: &str,
    active: bool,
    wp: &WorkstationPalette,
) -> Response {
    let size = Vec2::new(56.0, 48.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let hovered = resp.hovered();

    let bg = if active {
        wp.widget_active
    } else if hovered {
        wp.widget_hover
    } else {
        wp.widget_bg
    };
    let border_col = if active || hovered { wp.accent } else { wp.border };
    ui.painter().rect_filled(rect, CornerRadius::same(4), bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(if active { 1.4_f32 } else { 1.0_f32 }, border_col),
        egui::StrokeKind::Inside,
    );

    if active {
        let bar = Rect::from_min_max(
            Pos2::new(rect.left(), rect.top() + 5.0),
            Pos2::new(rect.left() + 3.5, rect.bottom() - 5.0),
        );
        ui.painter().rect_filled(bar, CornerRadius::same(2), wp.accent);
    }

    let icon_rect = Rect::from_center_size(
        Pos2::new(rect.center().x, rect.top() + 16.5),
        Vec2::splat(22.0),
    );
    let fg = if active { wp.accent } else { wp.text_primary };
    paint_cad_icon(ui.painter(), icon_rect, icon, fg, wp.accent);

    ui.painter().text(
        Pos2::new(rect.center().x, rect.bottom() - 7.5),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(10.8),
        if active { wp.accent } else { wp.text_primary },
    );

    resp.on_hover_text(tooltip)
}

/// Generous 32px tall Top Toolbar Button with vector CAD icon + readable label.
pub fn toolbar_icon_btn(
    ui: &mut Ui,
    icon: CadIcon,
    label: &str,
    active: bool,
    wp: &WorkstationPalette,
) -> Response {
    let char_w = 7.15_f32;
    let width = (36.0 + label.chars().count() as f32 * char_w).max(62.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 30.0), Sense::click());
    let hovered = resp.hovered();

    let bg = if active {
        wp.widget_active
    } else if hovered {
        wp.widget_hover
    } else {
        wp.widget_bg
    };
    let stroke_col = if active || hovered { wp.accent } else { wp.border };
    ui.painter().rect_filled(rect, CornerRadius::same(4), bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(if active { 1.4_f32 } else { 1.0_f32 }, stroke_col),
        egui::StrokeKind::Inside,
    );

    let icon_rect = Rect::from_center_size(
        Pos2::new(rect.left() + 14.0, rect.center().y),
        Vec2::splat(17.5),
    );
    let fg = if active { wp.accent } else { wp.text_primary };
    paint_cad_icon(ui.painter(), icon_rect, icon, fg, wp.accent);

    ui.painter().text(
        Pos2::new(rect.left() + 27.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(12.2),
        if active { wp.accent } else { wp.text_primary },
    );

    resp
}

/// Large interactive card for the Startup Home / Project Hub screen.
pub fn home_action_card(
    ui: &mut Ui,
    icon: CadIcon,
    title: &str,
    subtitle: &str,
    wp: &WorkstationPalette,
) -> Response {
    let desired = Vec2::new(ui.available_width(), 74.0);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());
    let hovered = resp.hovered();

    let bg = if hovered { wp.widget_hover } else { wp.widget_bg };
    let border = if hovered { wp.accent } else { wp.border };
    ui.painter().rect_filled(rect, CornerRadius::same(6), bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(if hovered { 1.6_f32 } else { 1.0_f32 }, border),
        egui::StrokeKind::Inside,
    );

    let badge = Rect::from_center_size(
        Pos2::new(rect.left() + 34.0, rect.center().y),
        Vec2::splat(42.0),
    );
    ui.painter().rect_filled(badge, CornerRadius::same(6), wp.accent_fill);
    paint_cad_icon(ui.painter(), badge.shrink(6.0), icon, wp.text_primary, wp.accent);

    ui.painter().text(
        Pos2::new(rect.left() + 68.0, rect.top() + 24.0),
        Align2::LEFT_CENTER,
        title,
        FontId::proportional(14.5),
        wp.text_primary,
    );
    ui.painter().text(
        Pos2::new(rect.left() + 68.0, rect.top() + 49.0),
        Align2::LEFT_CENTER,
        subtitle,
        FontId::proportional(11.8),
        wp.text_muted,
    );

    resp
}
