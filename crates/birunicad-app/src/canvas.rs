use crate::state::{ActiveTool, BiruniAppState, Camera2D};
use crate::ui_theme::{to_color32, workstation_palette};
use biruni_engine::geom::{
    BBox, V2, fp_local_to_board, oval_capsule_local_pts, point_in_polygon, point_to_segment_dist,
    sample_3pt_arc, triangulate_polygon,
};
use biruni_engine::pcb::{GraphicShape, PadShape};
use biruni_engine::sch::LabelKind;
use biruni_engine::sym::{FillType, SymbolGraphic};
use biruni_engine::{Command, Transaction};
use biruni_fab::{GerberAperture, GerberPrimitive};
use biruni_render::Appearance;
use biruni_router::{
    find_magnetic_snap_target, preview_interactive_route, route_differential_pair, tune_net,
};
use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2};

const RULER_PX: f32 = 20.0;

fn world_to_screen(p: V2, cam: &Camera2D, rect: Rect) -> Pos2 {
    let c = rect.center();
    Pos2::new(
        c.x + ((p.x - cam.center.x) as f32) * cam.zoom_px_per_mm,
        c.y + ((p.y - cam.center.y) as f32) * cam.zoom_px_per_mm,
    )
}

fn screen_to_world(pos: Pos2, cam: &Camera2D, rect: Rect) -> V2 {
    let c = rect.center();
    V2::new(
        cam.center.x + ((pos.x - c.x) / cam.zoom_px_per_mm) as f64,
        cam.center.y + ((pos.y - c.y) / cam.zoom_px_per_mm) as f64,
    )
}

pub fn fit_camera_to_bbox(cam: &mut Camera2D, bb: BBox, rect: Rect) {
    if !bb.is_valid() || rect.width() < 40.0 || rect.height() < 40.0 {
        return;
    }
    cam.center = bb.center();
    let zx = (rect.width() - 80.0).max(32.0) / (bb.width().max(8.0) as f32);
    let zy = (rect.height() - 80.0).max(32.0) / (bb.height().max(8.0) as f32);
    cam.zoom_px_per_mm = zx.min(zy).clamp(0.6, 180.0);
    cam.initialized = true;
}

fn handle_pan_and_zoom(
    ui: &Ui,
    response: &egui::Response,
    cam: &mut Camera2D,
    rect: Rect,
) -> Option<V2> {
    if response.dragged_by(egui::PointerButton::Middle)
        || response.dragged_by(egui::PointerButton::Secondary)
    {
        let delta = response.drag_delta();
        cam.center.x -= (delta.x / cam.zoom_px_per_mm) as f64;
        cam.center.y -= (delta.y / cam.zoom_px_per_mm) as f64;
    }

    let hover_pos = response.hover_pos();
    if let Some(hp) = hover_pos {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll.abs() > 0.05 {
            let before = screen_to_world(hp, cam, rect);
            let factor = (scroll * 0.0024).exp();
            cam.zoom_px_per_mm = (cam.zoom_px_per_mm * factor).clamp(0.5, 280.0);
            let after = screen_to_world(hp, cam, rect);
            cam.center.x += before.x - after.x;
            cam.center.y += before.y - after.y;
        }
    }
    hover_pos.map(|hp| screen_to_world(hp, cam, rect))
}

/// Ultra-fast O(W+H) CAD hairline minor/major grid + top & left millimeter/mil precision ruler bars!
fn draw_cad_grid_and_rulers(
    painter: &Painter,
    full_rect: Rect,
    canvas_rect: Rect,
    cam: &Camera2D,
    base_grid_mm: f64,
    units_mm: bool,
    cursor_world: V2,
    appearance: Appearance,
) {
    let wp = workstation_palette(appearance);
    let mut minor_step = base_grid_mm.max(0.1);
    while (minor_step as f32) * cam.zoom_px_per_mm < 14.0 {
        minor_step *= 2.0;
    }
    let major_mult = 5i64;

    let tl = screen_to_world(canvas_rect.min, cam, canvas_rect);
    let br = screen_to_world(canvas_rect.max, cam, canvas_rect);

    let ix_min = (tl.x / minor_step).floor() as i64;
    let ix_max = (br.x / minor_step).ceil() as i64;
    let iy_min = (tl.y / minor_step).floor() as i64;
    let iy_max = (br.y / minor_step).ceil() as i64;

    // Hairline grid lines (at most ~160 lines total instead of 30,000 tessellated circles!)
    if (ix_max - ix_min) <= 260 {
        for ix in ix_min..=ix_max {
            let wx = ix as f64 * minor_step;
            let sx = world_to_screen(V2::new(wx, 0.0), cam, canvas_rect).x;
            if sx < canvas_rect.left() || sx > canvas_rect.right() {
                continue;
            }
            let is_major = ix % major_mult == 0;
            let col = if wx.abs() < 1e-6 {
                wp.accent.gamma_multiply(0.45)
            } else if is_major {
                wp.grid_major
            } else {
                wp.grid_minor
            };
            painter.line_segment(
                [Pos2::new(sx, canvas_rect.top()), Pos2::new(sx, canvas_rect.bottom())],
                Stroke::new(if is_major { 1.0_f32 } else { 0.6_f32 }, col),
            );
        }
    }
    if (iy_max - iy_min) <= 200 {
        for iy in iy_min..=iy_max {
            let wy = iy as f64 * minor_step;
            let sy = world_to_screen(V2::new(0.0, wy), cam, canvas_rect).y;
            if sy < canvas_rect.top() || sy > canvas_rect.bottom() {
                continue;
            }
            let is_major = iy % major_mult == 0;
            let col = if wy.abs() < 1e-6 {
                wp.accent.gamma_multiply(0.45)
            } else if is_major {
                wp.grid_major
            } else {
                wp.grid_minor
            };
            painter.line_segment(
                [Pos2::new(canvas_rect.left(), sy), Pos2::new(canvas_rect.right(), sy)],
                Stroke::new(if is_major { 1.0_f32 } else { 0.6_f32 }, col),
            );
        }
    }

    // Precision Top & Left CAD Ruler Strips
    let top_ruler = Rect::from_min_max(
        Pos2::new(full_rect.left() + RULER_PX, full_rect.top()),
        Pos2::new(full_rect.right(), full_rect.top() + RULER_PX),
    );
    let left_ruler = Rect::from_min_max(
        Pos2::new(full_rect.left(), full_rect.top() + RULER_PX),
        Pos2::new(full_rect.left() + RULER_PX, full_rect.bottom()),
    );
    let corner_box = Rect::from_min_size(full_rect.min, Vec2::splat(RULER_PX));

    painter.rect_filled(top_ruler, 0.0, wp.ruler_bg);
    painter.rect_filled(left_ruler, 0.0, wp.ruler_bg);
    painter.rect_filled(corner_box, 0.0, wp.header_bg);
    painter.text(
        corner_box.center(),
        Align2::CENTER_CENTER,
        if units_mm { "mm" } else { "mil" },
        FontId::monospace(8.5),
        wp.accent,
    );

    painter.line_segment(
        [top_ruler.left_bottom(), top_ruler.right_bottom()],
        Stroke::new(1.0_f32, wp.border),
    );
    painter.line_segment(
        [left_ruler.right_top(), left_ruler.right_bottom()],
        Stroke::new(1.0_f32, wp.border),
    );

    let major_step = minor_step * major_mult as f64;
    let mx_min = (tl.x / major_step).floor() as i64;
    let mx_max = (br.x / major_step).ceil() as i64;
    for mx in mx_min..=mx_max {
        let wx = mx as f64 * major_step;
        let sx = world_to_screen(V2::new(wx, 0.0), cam, canvas_rect).x;
        if sx >= top_ruler.left() + 4.0 && sx <= top_ruler.right() - 24.0 {
            painter.line_segment(
                [Pos2::new(sx, top_ruler.bottom() - 6.0), Pos2::new(sx, top_ruler.bottom())],
                Stroke::new(1.0_f32, wp.ruler_tick),
            );
            let label = if units_mm {
                format!("{:.0}", wx)
            } else {
                format!("{:.0}", wx / 0.0254)
            };
            painter.text(
                Pos2::new(sx + 3.0, top_ruler.top() + 2.0),
                Align2::LEFT_TOP,
                label,
                FontId::monospace(9.0),
                wp.ruler_tick,
            );
        }
    }

    let my_min = (tl.y / major_step).floor() as i64;
    let my_max = (br.y / major_step).ceil() as i64;
    for my in my_min..=my_max {
        let wy = my as f64 * major_step;
        let sy = world_to_screen(V2::new(0.0, wy), cam, canvas_rect).y;
        if sy >= left_ruler.top() + 8.0 && sy <= left_ruler.bottom() - 8.0 {
            painter.line_segment(
                [Pos2::new(left_ruler.right() - 6.0, sy), Pos2::new(left_ruler.right(), sy)],
                Stroke::new(1.0_f32, wp.ruler_tick),
            );
        }
    }

    // Live cursor tracking markers on both rulers
    let cur_scr = world_to_screen(cursor_world, cam, canvas_rect);
    if cur_scr.x >= top_ruler.left() && cur_scr.x <= top_ruler.right() {
        painter.line_segment(
            [Pos2::new(cur_scr.x, top_ruler.top()), Pos2::new(cur_scr.x, top_ruler.bottom())],
            Stroke::new(1.4_f32, wp.accent),
        );
    }
    if cur_scr.y >= left_ruler.top() && cur_scr.y <= left_ruler.bottom() {
        painter.line_segment(
            [Pos2::new(left_ruler.left(), cur_scr.y), Pos2::new(left_ruler.right(), cur_scr.y)],
            Stroke::new(1.4_f32, wp.accent),
        );
    }
}

fn fill_triangulated_polygon(
    painter: &Painter,
    pts: &[V2],
    tris: &[[u32; 3]],
    cam: &Camera2D,
    rect: Rect,
    color: Color32,
) {
    if pts.len() < 3 || tris.is_empty() {
        return;
    }
    let mut mesh = Mesh::default();
    mesh.vertices.reserve(pts.len());
    for &p in pts {
        mesh.vertices.push(Vertex {
            pos: world_to_screen(p, cam, rect),
            uv: WHITE_UV,
            color,
        });
    }
    mesh.indices.reserve(tris.len() * 3);
    for tri in tris {
        mesh.indices.extend_from_slice(tri);
    }
    painter.add(Shape::mesh(mesh));
}

fn clean_cad_str(s: &str) -> String {
    s.replace("Âµ", "µ").replace("{slash}", "/")
}

// ============================================================================
// VIEW 1: PRECISION SCHEMATIC CAPTURE CANVAS
// ============================================================================

pub fn draw_schematic_canvas(ui: &mut Ui, state: &mut BiruniAppState) {
    state.ensure_sch_caches();

    let (response, full_painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
    let full_rect = response.rect;
    let rect = Rect::from_min_max(
        full_rect.min + Vec2::splat(RULER_PX),
        full_rect.max,
    );
    let wp = workstation_palette(state.appearance);
    full_painter.rect_filled(full_rect, 0.0, wp.canvas_bg);
    let painter = full_painter.with_clip_rect(rect);

    let sch_bounds = match state.active_subsheet {
        Some(idx) => state
            .engine()
            .schematic
            .sheets
            .get(idx)
            .and_then(|sh| sh.sub_sheet.as_ref().map(|s| s.bounds()))
            .unwrap_or_else(|| state.engine().schematic.bounds()),
        None => state.engine().schematic.bounds(),
    };
    if !state.sch_cam.initialized {
        fit_camera_to_bbox(&mut state.sch_cam, sch_bounds.expand(12.0), rect);
    }

    if let Some(wpos) = handle_pan_and_zoom(ui, &response, &mut state.sch_cam, rect) {
        state.cursor_world = wpos.snap_to_grid(state.grid_step_mm.max(0.635));
    }
    let cam = state.sch_cam.clone();
    let view_bb = BBox::from_points(
        screen_to_world(rect.min, &cam, rect),
        screen_to_world(rect.max, &cam, rect),
    )
    .expand(12.0);

    // Authentic CAD Schematic Drafting Sheet Frame + Engineering Title Block
    let is_dark = state.appearance == Appearance::Cold;
    let sheet_fill = if is_dark {
        Color32::from_rgb(19, 23, 29)
    } else {
        Color32::from_rgb(255, 255, 255)
    };
    let sym_body_fill = if is_dark {
        Color32::from_rgb(30, 37, 48)
    } else {
        Color32::from_rgb(255, 251, 230) // Classic KiCad schematic cream IC body
    };
    let sym_outline = if is_dark {
        Color32::from_rgb(228, 104, 104)
    } else {
        Color32::from_rgb(132, 0, 0) // Classic KiCad maroon symbol stroke
    };
    let wire_col = if is_dark {
        Color32::from_rgb(74, 222, 128)
    } else {
        Color32::from_rgb(0, 132, 60)
    };
    let bus_col = if is_dark {
        Color32::from_rgb(96, 165, 250)
    } else {
        Color32::from_rgb(11, 87, 208)
    };
    let ref_col = if is_dark {
        Color32::from_rgb(125, 211, 252)
    } else {
        Color32::from_rgb(0, 92, 158)
    };
    let val_col = if is_dark {
        Color32::from_rgb(186, 198, 214)
    } else {
        Color32::from_rgb(48, 58, 70)
    };

    let card_bb = BBox::from_points(
        V2::new(sch_bounds.min.x.min(10.0) - 10.0, sch_bounds.min.y.min(10.0) - 10.0),
        V2::new(sch_bounds.max.x.max(287.0) + 10.0, sch_bounds.max.y.max(200.0) + 10.0),
    );
    let sheet_rect = Rect::from_two_pos(
        world_to_screen(card_bb.min, &cam, rect),
        world_to_screen(card_bb.max, &cam, rect),
    );
    painter.rect_filled(sheet_rect, 0.0, sheet_fill);
    painter.rect_stroke(
        sheet_rect,
        0.0,
        Stroke::new(1.4_f32, wp.border),
        egui::StrokeKind::Inside,
    );
    let inner_frame = sheet_rect.shrink((3.5 * cam.zoom_px_per_mm).clamp(4.0, 16.0));
    if inner_frame.width() > 40.0 && inner_frame.height() > 40.0 {
        painter.rect_stroke(
            inner_frame,
            0.0,
            Stroke::new(0.8_f32, wp.border),
            egui::StrokeKind::Inside,
        );
        // Bottom-right CAD Drafting Title Block
        let tb_w = (92.0 * cam.zoom_px_per_mm).clamp(150.0, 340.0);
        let tb_h = (22.0 * cam.zoom_px_per_mm).clamp(38.0, 82.0);
        if inner_frame.width() > tb_w * 1.5 && cam.zoom_px_per_mm >= 1.5 {
            let tb = Rect::from_min_max(
                Pos2::new(inner_frame.right() - tb_w, inner_frame.bottom() - tb_h),
                inner_frame.right_bottom(),
            );
            painter.rect_filled(tb, 0.0, wp.panel_bg.gamma_multiply(0.55));
            painter.rect_stroke(tb, 0.0, Stroke::new(1.0_f32, wp.border), egui::StrokeKind::Inside);
            let fs = (tb_h * 0.22).clamp(8.5, 12.5);
            painter.text(
                tb.left_top() + Vec2::new(6.0, 4.0),
                Align2::LEFT_TOP,
                format!("PROJECT: {}", state.engine().project.name),
                FontId::monospace(fs),
                wp.text_primary,
            );
            painter.text(
                tb.left_bottom() + Vec2::new(6.0, -4.0),
                Align2::LEFT_BOTTOM,
                format!(
                    "BIRUNICAD {}  |  PAPER {}  |  REV {}",
                    biruni_engine::version(),
                    state.engine().schematic.paper,
                    state.engine().schematic.rev
                ),
                FontId::monospace((fs * 0.84).max(7.5)),
                wp.text_muted,
            );
        }
    }

    draw_cad_grid_and_rulers(
        &full_painter,
        full_rect,
        rect,
        &cam,
        state.grid_step_mm.max(1.27),
        state.units_mm,
        state.cursor_world,
        state.appearance,
    );

    let active_sch = match state.active_subsheet {
        Some(idx) => state
            .engine()
            .schematic
            .sheets
            .get(idx)
            .and_then(|sh| sh.sub_sheet.as_deref())
            .unwrap_or(&state.engine().schematic),
        None => &state.engine().schematic,
    };

    // 1. Hierarchical Sub-sheets
    for sh in &active_sch.sheets {
        let r = Rect::from_two_pos(
            world_to_screen(sh.at, &cam, rect),
            world_to_screen(sh.at + sh.size, &cam, rect),
        );
        painter.rect_filled(r, 1.0, wp.accent_fill);
        painter.rect_stroke(r, 1.0, Stroke::new(1.6_f32, wp.accent), egui::StrokeKind::Inside);
        let title_fs = (1.4 * cam.zoom_px_per_mm).clamp(9.0, 14.0);
        painter.text(
            r.left_top() + Vec2::new(4.0, -3.0),
            Align2::LEFT_BOTTOM,
            format!("{} ({})", sh.name, sh.file),
            FontId::monospace(title_fs),
            wp.accent,
        );
        for pin in &sh.pins {
            let pp = world_to_screen(pin.at, &cam, rect);
            painter.rect_filled(Rect::from_center_size(pp, Vec2::splat(5.0)), 0.0, wp.accent);
            if cam.zoom_px_per_mm >= 3.0 {
                painter.text(
                    pp + Vec2::new(6.0, 0.0),
                    Align2::LEFT_CENTER,
                    clean_cad_str(&pin.name),
                    FontId::monospace((1.15 * cam.zoom_px_per_mm).clamp(8.0, 12.5)),
                    wp.text_primary,
                );
            }
        }
    }

    // 2. Symbols (Graphics, Pins, Pin Numbers/Names, and Properly Scaled Non-Overlapping Properties!)
    let proj = &state.engine().project;
    let stroke_px = (0.24 * cam.zoom_px_per_mm).clamp(1.3, 2.8);

    for sym in &active_sch.symbols {
        if !view_bb.contains(sym.at) {
            continue;
        }
        let r_name = sym.reference();
        let is_sel = state.selected_refs.contains(r_name);
        let dnp = sym.effective_dnp(Some(proj));
        let outline_c = if is_sel {
            wp.accent
        } else if dnp {
            wp.text_muted
        } else {
            sym_outline
        };

        if let Some(ls) = active_sch.resolve_lib_symbol(&sym.lib_id) {
            for g in ls.graphics_for_unit(sym.unit, sym.body_style) {
                match g {
                    SymbolGraphic::Rectangle { start, end, fill, .. } => {
                        let sr = Rect::from_two_pos(
                            world_to_screen(sym.pin_sheet_pos(*start), &cam, rect),
                            world_to_screen(sym.pin_sheet_pos(*end), &cam, rect),
                        );
                        if *fill != FillType::None {
                            let fc = if *fill == FillType::Outline { outline_c } else { sym_body_fill };
                            painter.rect_filled(sr, 0.0, fc);
                        }
                        painter.rect_stroke(sr, 0.0, Stroke::new(stroke_px, outline_c), egui::StrokeKind::Inside);
                    }
                    SymbolGraphic::Polyline { pts, fill, .. } => {
                        if pts.len() >= 2 {
                            let spts: Vec<Pos2> = pts
                                .iter()
                                .map(|p| world_to_screen(sym.pin_sheet_pos(*p), &cam, rect))
                                .collect();
                            if *fill != FillType::None && pts.len() >= 3 {
                                let wpts: Vec<V2> = pts.iter().map(|p| sym.pin_sheet_pos(*p)).collect();
                                let tris = triangulate_polygon(&wpts);
                                let fc = if *fill == FillType::Outline { outline_c } else { sym_body_fill };
                                fill_triangulated_polygon(&painter, &wpts, &tris, &cam, rect, fc);
                            }
                            painter.add(Shape::line(spts, Stroke::new(stroke_px, outline_c)));
                        }
                    }
                    SymbolGraphic::Circle { center, radius, fill, .. } => {
                        let c = world_to_screen(sym.pin_sheet_pos(*center), &cam, rect);
                        let r_px = (*radius as f32) * cam.zoom_px_per_mm;
                        if *fill != FillType::None {
                            painter.circle_filled(c, r_px, sym_body_fill);
                        }
                        painter.circle_stroke(c, r_px, Stroke::new(stroke_px, outline_c));
                    }
                    SymbolGraphic::Arc { start, mid, end, .. } => {
                        let pts = sample_3pt_arc(
                            sym.pin_sheet_pos(*start),
                            sym.pin_sheet_pos(*mid),
                            sym.pin_sheet_pos(*end),
                            16,
                        );
                        let spts: Vec<Pos2> = pts.into_iter().map(|p| world_to_screen(p, &cam, rect)).collect();
                        painter.add(Shape::line(spts, Stroke::new(stroke_px, outline_c)));
                    }
                    SymbolGraphic::Text { text, at, size, .. } => {
                        let fs = (*size as f32 * cam.zoom_px_per_mm).clamp(0.0, 18.0);
                        if fs >= 7.0 {
                            painter.text(
                                world_to_screen(sym.pin_sheet_pos(*at), &cam, rect),
                                Align2::CENTER_CENTER,
                                clean_cad_str(text),
                                FontId::monospace(fs),
                                outline_c,
                            );
                        }
                    }
                }
            }

            // Pins + Pin Numbers & Pin Names (LOD-gated for razor-clean legibility!)
            let pin_fs = (0.95 * cam.zoom_px_per_mm).clamp(0.0, 11.5);
            for pin in ls.pins_for_unit(sym.unit, sym.body_style) {
                if pin.hidden {
                    continue;
                }
                let tip = sym.pin_sheet_pos(pin.at);
                let dir = V2::new(pin.angle_deg.to_radians().cos(), pin.angle_deg.to_radians().sin());
                let body_pt = sym.pin_sheet_pos(pin.at + dir * pin.length);
                let p_tip = world_to_screen(tip, &cam, rect);
                let p_body = world_to_screen(body_pt, &cam, rect);

                painter.line_segment([p_tip, p_body], Stroke::new(stroke_px * 0.92, outline_c));

                if pin.shape.contains("inverted") {
                    let bub_r = (0.35 * cam.zoom_px_per_mm).clamp(2.0, 5.0);
                    let dir_scr = (p_tip - p_body).normalized();
                    let bub_c = p_body + dir_scr * bub_r;
                    painter.circle_filled(bub_c, bub_r, sheet_fill);
                    painter.circle_stroke(bub_c, bub_r, Stroke::new(1.2_f32, outline_c));
                }
                painter.circle_stroke(
                    p_tip,
                    (0.22 * cam.zoom_px_per_mm).clamp(1.4, 3.0),
                    Stroke::new(1.0_f32, wire_col.gamma_multiply(0.75)),
                );

                // Pin number on stem & Pin name inside IC body when zoomed in
                if pin_fs >= 7.2 {
                    if !ls.hide_pin_numbers && !pin.number.is_empty() && pin.number != "~" && !ls.is_power {
                        let mid = Pos2::new((p_tip.x + p_body.x) * 0.5, (p_tip.y + p_body.y) * 0.5 - 2.0);
                        painter.text(
                            mid,
                            Align2::CENTER_BOTTOM,
                            &pin.number,
                            FontId::monospace(pin_fs * 0.92),
                            wp.text_muted,
                        );
                    }
                    if !ls.hide_pin_names && !pin.name.is_empty() && pin.name != "~" && !ls.is_power {
                        let inward = (p_body - p_tip).normalized();
                        let nm_pos = p_body + inward * (pin_fs * 0.6 + 3.0);
                        let align = if inward.x > 0.4 {
                            Align2::LEFT_CENTER
                        } else if inward.x < -0.4 {
                            Align2::RIGHT_CENTER
                        } else {
                            Align2::CENTER_CENTER
                        };
                        painter.text(
                            nm_pos,
                            align,
                            clean_cad_str(&pin.name),
                            FontId::monospace(pin_fs),
                            val_col,
                        );
                    }
                }
            }
        }

        // Render visible Symbol Properties (`Reference`, `Value`) at their EXACT `.kicad_sch` `p.at` coordinates!
        for prop in &sym.properties {
            if prop.hidden || prop.value.is_empty() {
                continue;
            }
            if prop.key != "Reference" && prop.key != "Value" {
                continue;
            }
            if prop.key == "Reference" && prop.value.starts_with('#') {
                continue;
            }
            if prop.key == "Reference" && cam.zoom_px_per_mm < 2.1 {
                continue;
            }
            if prop.key == "Value" && cam.zoom_px_per_mm < 3.6 {
                continue;
            }
            let fs = (prop.size.max(1.0) as f32 * cam.zoom_px_per_mm * 1.45).clamp(7.5, 14.5);
            let mut txt = clean_cad_str(if prop.key == "Value" {
                sym.effective_value(Some(proj))
            } else {
                &prop.value
            });
            if prop.key == "Reference" && dnp {
                txt.push_str(" [DNP]");
            }
            let p_scr = world_to_screen(prop.at, &cam, rect);
            let tc_prop = if is_sel {
                wp.accent
            } else if prop.key == "Reference" {
                ref_col
            } else {
                val_col
            };
            painter.text(
                p_scr,
                Align2::CENTER_CENTER,
                txt,
                FontId::monospace(fs),
                tc_prop,
            );
        }
    }

    // 3. Wires, Buses & 45° Bus Entries
    let wire_w = (0.20 * cam.zoom_px_per_mm).clamp(1.5, 3.0);
    let bus_w = (0.45 * cam.zoom_px_per_mm).clamp(2.6, 5.0);
    for w in &active_sch.wires {
        let p1 = world_to_screen(w.start, &cam, rect);
        let p2 = world_to_screen(w.end, &cam, rect);
        let stroke = if w.is_bus {
            Stroke::new(bus_w, bus_col)
        } else {
            Stroke::new(wire_w, wire_col)
        };
        painter.line_segment([p1, p2], stroke);
    }
    for be in &active_sch.bus_entries {
        painter.line_segment(
            [
                world_to_screen(be.at, &cam, rect),
                world_to_screen(be.at + be.size, &cam, rect),
            ],
            Stroke::new(wire_w, wire_col),
        );
    }

    // 4. Cached KiCad 10 Wire Hop-Over Crossing Bridges (Zero O(N²) per-frame cost!)
    if state.show_hop_overs {
        for &(_, pt) in &state.cached_hop_overs {
            if !view_bb.contains(pt) {
                continue;
            }
            let c = world_to_screen(pt, &cam, rect);
            let r = (0.65 * cam.zoom_px_per_mm).clamp(3.2, 8.5);
            painter.circle_filled(c, r * 0.92, sheet_fill);
            let arc_pts: Vec<Pos2> = (0..=10)
                .map(|i| {
                    let a = std::f32::consts::PI * (i as f32 / 10.0);
                    Pos2::new(c.x - r * a.cos(), c.y - r * a.sin())
                })
                .collect();
            painter.add(Shape::line(arc_pts, Stroke::new(wire_w, wire_col)));
        }
    }

    // 5. Junctions, No-Connects & CAD Pentagon/Flag Labels
    for j in &active_sch.junctions {
        painter.circle_filled(
            world_to_screen(j.at, &cam, rect),
            (0.46 * cam.zoom_px_per_mm).clamp(2.4, 5.5),
            wire_col,
        );
    }
    for nc in &active_sch.no_connects {
        let c = world_to_screen(nc.at, &cam, rect);
        let d = (0.6 * cam.zoom_px_per_mm).clamp(3.2, 6.5);
        let st = Stroke::new(1.5_f32, wp.err);
        painter.line_segment([c + Vec2::new(-d, -d), c + Vec2::new(d, d)], st);
        painter.line_segment([c + Vec2::new(d, -d), c + Vec2::new(-d, d)], st);
    }
    for lbl in &active_sch.labels {
        let fs = (lbl.size.max(1.27) as f32 * cam.zoom_px_per_mm * 0.9).clamp(0.0, 14.5);
        if fs < 6.2 {
            continue;
        }
        let c = world_to_screen(lbl.at, &cam, rect);
        let txt = clean_cad_str(&lbl.text);
        if matches!(lbl.kind, LabelKind::Global | LabelKind::Hierarchical) {
            let bw = (txt.len() as f32 * fs * 0.62) + 14.0;
            let bh = fs + 6.0;
            let tag_pts = vec![
                c,
                Pos2::new(c.x + 7.0, c.y - bh * 0.5),
                Pos2::new(c.x + bw, c.y - bh * 0.5),
                Pos2::new(c.x + bw, c.y + bh * 0.5),
                Pos2::new(c.x + 7.0, c.y + bh * 0.5),
            ];
            painter.add(Shape::convex_polygon(tag_pts.clone(), sym_body_fill, Stroke::NONE));
            painter.add(Shape::closed_line(tag_pts, Stroke::new(1.3_f32, sym_outline)));
            painter.text(
                Pos2::new(c.x + 9.0, c.y),
                Align2::LEFT_CENTER,
                txt,
                FontId::monospace(fs),
                wp.text_primary,
            );
        } else {
            painter.text(
                c + Vec2::new(2.0, -2.0),
                Align2::LEFT_BOTTOM,
                txt,
                FontId::monospace(fs),
                wp.text_primary,
            );
        }
    }

    // 6. Precision CAD Crosshair & Tool Previews
    let cursor_scr = world_to_screen(state.cursor_world, &cam, rect);
    if response.hovered() {
        let ch_col = wp.accent.gamma_multiply(0.30);
        painter.line_segment([Pos2::new(rect.left(), cursor_scr.y), Pos2::new(rect.right(), cursor_scr.y)], Stroke::new(0.8_f32, ch_col));
        painter.line_segment([Pos2::new(cursor_scr.x, rect.top()), Pos2::new(cursor_scr.x, rect.bottom())], Stroke::new(0.8_f32, ch_col));
    }
    if matches!(state.tool, ActiveTool::DrawWire | ActiveTool::DrawBus) {
        painter.circle_stroke(cursor_scr, 4.5, Stroke::new(1.4_f32, wp.accent));
        if let Some(anc) = state.pending_anchor {
            let p_anc = world_to_screen(anc, &cam, rect);
            let knee = Pos2::new(cursor_scr.x, p_anc.y);
            let col = if state.tool == ActiveTool::DrawBus { bus_col } else { wire_col };
            painter.add(Shape::line(vec![p_anc, knee, cursor_scr], Stroke::new(2.0_f32, col)));
        }
    } else if state.tool == ActiveTool::Lasso && state.lasso_trail.len() >= 2 {
        let pts: Vec<Pos2> = state.lasso_trail.iter().map(|p| world_to_screen(*p, &cam, rect)).collect();
        painter.add(Shape::closed_line(pts, Stroke::new(1.6_f32, wp.accent)));
    }

    if state.active_subsheet.is_none() {
        handle_schematic_interactions(&response, state, &cam, rect);
    }
}

fn handle_schematic_interactions(
    response: &egui::Response,
    state: &mut BiruniAppState,
    cam: &Camera2D,
    rect: Rect,
) {
    if state.tool == ActiveTool::Lasso {
        if response.dragged_by(egui::PointerButton::Primary) {
            if let Some(pos) = response.interact_pointer_pos() {
                let w = screen_to_world(pos, cam, rect);
                if state.lasso_trail.last().is_none_or(|last| last.dist(w) > 0.4) {
                    state.lasso_trail.push(w);
                }
            }
        } else if response.drag_stopped_by(egui::PointerButton::Primary) && state.lasso_trail.len() >= 3 {
            state.selected_refs.clear();
            let poly = state.lasso_trail.clone();
            let hits: Vec<String> = state
                .engine()
                .schematic
                .symbols
                .iter()
                .filter(|s| !s.reference().starts_with('#') && point_in_polygon(s.at, &poly))
                .map(|s| s.reference().to_string())
                .collect();
            for r in hits {
                state.selected_refs.insert(r);
            }
            state.status_toast = format!("Selected {} symbol(s)", state.selected_refs.len());
            state.lasso_trail.clear();
        }
        return;
    }

    if state.tool == ActiveTool::Select {
        if response.drag_started_by(egui::PointerButton::Primary) {
            if let Some(pos) = response.interact_pointer_pos() {
                let w = screen_to_world(pos, cam, rect);
                if let Some(sym) = state.engine().schematic.symbols.iter().find(|s| s.at.dist(w) < 4.5) {
                    let r = sym.reference().to_string();
                    state.dragging_item = Some(r.clone());
                    state.select_and_cross_probe(&r, false);
                }
            }
        } else if response.drag_stopped_by(egui::PointerButton::Primary) {
            if let Some(drag_ref) = state.dragging_item.take() {
                let target = state.cursor_world;
                let _ = state.engine_mut().apply(Transaction::human(
                    format!("Move {}", drag_ref),
                    vec![Command::SchMoveItem { uuid: drag_ref, to: target }],
                ));
                state.refresh_checks();
            }
        }
    }

    if response.clicked_by(egui::PointerButton::Secondary) && state.pending_anchor.is_some() {
        state.pending_anchor = None;
        return;
    }

    if response.clicked_by(egui::PointerButton::Primary) {
        let Some(pos) = response.interact_pointer_pos() else { return };
        let w = screen_to_world(pos, cam, rect);
        let snapped = w.snap_to_grid(state.grid_step_mm.max(1.27));

        match state.tool {
            ActiveTool::Select => {
                if let Some(idx) = state.engine().schematic.sheets.iter().position(|sh| {
                    w.x >= sh.at.x && w.x <= sh.at.x + sh.size.x && w.y >= sh.at.y && w.y <= sh.at.y + sh.size.y
                }) {
                    if state.engine().schematic.sheets[idx].sub_sheet.is_some() {
                        state.active_subsheet = Some(idx);
                        state.sch_cam.initialized = false;
                        return;
                    }
                }
                if let Some(sym) = state
                    .engine()
                    .schematic
                    .symbols
                    .iter()
                    .min_by(|a, b| a.at.dist(w).partial_cmp(&b.at.dist(w)).unwrap())
                    .filter(|s| s.at.dist(w) < 6.0)
                {
                    let r = sym.reference().to_string();
                    state.select_and_cross_probe(&r, true);
                } else {
                    state.selected_refs.clear();
                }
            }
            ActiveTool::DrawWire | ActiveTool::DrawBus => {
                let is_bus = state.tool == ActiveTool::DrawBus;
                if let Some(anc) = state.pending_anchor.take() {
                    let knee = V2::new(snapped.x, anc.y);
                    let mut cmds = Vec::new();
                    if anc.dist(knee) > 1e-4 {
                        cmds.push(Command::SchAddWire { start: anc, end: knee, is_bus });
                    }
                    if knee.dist(snapped) > 1e-4 {
                        cmds.push(Command::SchAddWire { start: knee, end: snapped, is_bus });
                    }
                    if !cmds.is_empty() {
                        let _ = state.engine_mut().apply(Transaction::human("Draw wire", cmds));
                        state.refresh_checks();
                    }
                } else {
                    state.pending_anchor = Some(snapped);
                }
            }
            ActiveTool::PlaceSymbol => {
                let lib_id = state.place_lib_id.clone();
                let is_pwr = lib_id.starts_with("power:");
                let prefix = if is_pwr {
                    "#PWR"
                } else if lib_id.ends_with(":R") {
                    "R"
                } else if lib_id.ends_with(":C") {
                    "C"
                } else if lib_id.contains("LED") || lib_id.ends_with(":D") {
                    "D"
                } else {
                    "U"
                };
                let n = state.engine().schematic.symbols.len() + 1;
                let reference = format!("{}{}", prefix, n);
                let value = lib_id.split(':').next_back().unwrap_or("Part").to_string();
                let fp = if prefix == "R" {
                    "Resistor_SMD:R_0603_1608Metric"
                } else if prefix == "C" {
                    "Capacitor_SMD:C_0603_1608Metric"
                } else if is_pwr {
                    ""
                } else {
                    "Package_SO:SOIC-8_3.9x4.9mm_P1.27mm"
                };
                let local_pwr = state.place_local_power && is_pwr;
                let _ = state.engine_mut().apply(Transaction::human(
                    format!("Place {}", reference),
                    vec![Command::SchPlaceSymbol {
                        lib_id,
                        reference,
                        value,
                        footprint: fp.into(),
                        at: snapped,
                        rotation_deg: 0.0,
                        unit: 1,
                        body_style: 1,
                        local_power: local_pwr,
                    }],
                ));
                state.refresh_checks();
            }
            ActiveTool::PlaceLabel => {
                let text = state.place_label_text.clone();
                let kind = state.place_label_kind;
                let _ = state.engine_mut().apply(Transaction::human(
                    format!("Place label {}", text),
                    vec![Command::SchAddLabel { text, kind, at: snapped, angle_deg: 0.0 }],
                ));
                state.refresh_checks();
            }
            ActiveTool::PlaceNoConnect => {
                let _ = state.engine_mut().apply(Transaction::human(
                    "Add No-Connect",
                    vec![Command::SchAddNoConnect { at: snapped }],
                ));
                state.refresh_checks();
            }
            _ => {}
        }
    }
}

// ============================================================================
// VIEW 2: HIGH-SPEED MULTI-LAYER PCB LAYOUT WORKSTATION CANVAS
// ============================================================================

pub fn draw_pcb_canvas(ui: &mut Ui, state: &mut BiruniAppState) {
    state.ensure_pcb_caches();

    let (response, full_painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
    let full_rect = response.rect;
    let rect = Rect::from_min_max(full_rect.min + Vec2::splat(RULER_PX), full_rect.max);
    let wp = workstation_palette(state.appearance);
    let tc = state.appearance.colors();
    full_painter.rect_filled(full_rect, 0.0, wp.canvas_bg);
    let painter = full_painter.with_clip_rect(rect);

    let obb = state.engine().pcb.outline_bbox();
    if !state.pcb_cam.initialized {
        fit_camera_to_bbox(&mut state.pcb_cam, obb.expand(6.0), rect);
    }
    if let Some(wpos) = handle_pan_and_zoom(ui, &response, &mut state.pcb_cam, rect) {
        state.cursor_world = wpos.snap_to_grid(state.grid_step_mm);
    }
    let cam = state.pcb_cam.clone();
    let view_bb = BBox::from_points(
        screen_to_world(rect.min, &cam, rect),
        screen_to_world(rect.max, &cam, rect),
    )
    .expand(5.0);

    // Dark PCB substrate body plate inside Edge.Cuts
    let board_bg = if state.appearance == Appearance::Cold {
        Color32::from_rgb(10, 14, 19)
    } else {
        Color32::from_rgb(238, 241, 245)
    };
    let plate_rect = Rect::from_two_pos(
        world_to_screen(obb.min, &cam, rect),
        world_to_screen(obb.max, &cam, rect),
    );
    painter.rect_filled(plate_rect, 1.0, board_bg);

    draw_cad_grid_and_rulers(
        &full_painter,
        full_rect,
        rect,
        &cam,
        state.grid_step_mm.max(0.25),
        state.units_mm,
        state.cursor_world,
        state.appearance,
    );

    let pcb = &state.engine().pcb;
    let hi_net = state.selected_net.as_deref().or(state.hovered_net.as_deref());

    // Dynamic Copper Layer Z-Order: Inactive layers draw bottom-to-top, and `active_pcb_layer` ALWAYS draws ON TOP!
    let mut cu_layers = pcb.copper_layers();
    cu_layers.reverse();
    if let Some(pos) = cu_layers.iter().position(|l| l == &state.active_pcb_layer) {
        let active_l = cu_layers.remove(pos);
        cu_layers.push(active_l);
    }
    let active_is_copper = state.active_pcb_layer.ends_with(".Cu");

    // 1. Overlap-Free Even-Odd Scanline Copper Zone Pours (ordered back-to-front with Active Layer Focus!)
    if state.show_zone_fills {
        for layer in &cu_layers {
            if state.hidden_layers.contains(layer) {
                continue;
            }
            let is_active_l = layer == &state.active_pcb_layer;
            let alpha = if state.focus_active_layer && active_is_copper && !is_active_l {
                0.06
            } else if is_active_l {
                if state.appearance == Appearance::Cold { 0.30 } else { 0.24 }
            } else if state.appearance == Appearance::Cold {
                0.20
            } else {
                0.16
            };
            let base = state.layer_palette.layer_color(layer, state.appearance);
            let fill_c = to_color32(base.with_alpha(alpha));
            for zm in &state.cached_zone_meshes {
                if &zm.layer != layer || !view_bb.intersects(&zm.bbox) {
                    continue;
                }
                fill_triangulated_polygon(&painter, &zm.pts, &zm.tris, &cam, rect, fill_c);
            }
        }
    }

    // 2. Copper Tracks & 3-Point Arcs (Active Copper Layer guaranteed on top, with Selected Track Glow!)
    for layer in &cu_layers {
        if state.hidden_layers.contains(layer) {
            continue;
        }
        let is_active_l = layer == &state.active_pcb_layer;
        let dim_inactive = state.focus_active_layer && active_is_copper && !is_active_l;
        let base_c = state.layer_palette.layer_color(layer, state.appearance);
        for t in &pcb.tracks {
            if &t.layer != layer {
                continue;
            }
            let seg_bb = BBox::from_points(t.start, t.end);
            if !view_bb.intersects(&seg_bb) {
                continue;
            }
            let is_sel_track = state.selected_track_uuid.as_deref() == Some(t.uuid.as_str());
            let net_name = pcb.net_name(t.net_id);
            let col = if is_sel_track {
                Color32::from_rgb(56, 224, 255)
            } else if dim_inactive {
                to_color32(base_c.with_alpha(0.18))
            } else {
                match hi_net {
                    Some(hn) if hn == net_name && !hn.is_empty() => wp.accent,
                    Some(_) => to_color32(base_c.with_alpha(0.28)),
                    None => to_color32(base_c),
                }
            };
            let w_px = ((t.width as f32) * cam.zoom_px_per_mm).max(1.35);
            let p1 = world_to_screen(t.start, &cam, rect);
            let p2 = world_to_screen(t.end, &cam, rect);
            if is_sel_track {
                painter.line_segment(
                    [p1, p2],
                    Stroke::new(w_px + 4.0, wp.accent.gamma_multiply(0.42)),
                );
            }
            painter.line_segment([p1, p2], Stroke::new(w_px, col));
            if w_px >= 3.0 {
                painter.circle_filled(p1, w_px * 0.5, col);
                painter.circle_filled(p2, w_px * 0.5, col);
            }
            // High-zoom Net-Name Overlay directly inside horizontal/vertical copper tracks
            if !dim_inactive && state.show_pad_nets && w_px >= 13.0 && !net_name.is_empty() {
                let seg_px = p1.distance(p2);
                if seg_px >= 54.0 && (p1.y - p2.y).abs() < 2.0 {
                    painter.text(
                        Pos2::new((p1.x + p2.x) * 0.5, (p1.y + p2.y) * 0.5),
                        Align2::CENTER_CENTER,
                        clean_cad_str(net_name),
                        FontId::monospace((w_px * 0.56).clamp(8.5, 13.0)),
                        Color32::from_rgba_unmultiplied(255, 255, 255, 220),
                    );
                }
            }
        }
        for arc in &pcb.arcs {
            if &arc.layer != layer {
                continue;
            }
            let pts = sample_3pt_arc(arc.start, arc.mid, arc.end, 16);
            let spts: Vec<Pos2> = pts.into_iter().map(|p| world_to_screen(p, &cam, rect)).collect();
            let w_px = ((arc.width as f32) * cam.zoom_px_per_mm).max(1.35);
            let arc_col = if dim_inactive {
                to_color32(base_c.with_alpha(0.18))
            } else {
                to_color32(base_c)
            };
            painter.add(Shape::line(spts, Stroke::new(w_px, arc_col)));
        }
    }

    // 3. Plated Vias (with Outer Copper Ring, Inner Annulus & Selected Via Halo)
    let via_ring_col = Color32::from_rgb(218, 184, 94);
    let hole_col = if state.appearance == Appearance::Cold {
        Color32::from_rgb(14, 17, 22)
    } else {
        Color32::from_rgb(38, 44, 52)
    };
    for v in &pcb.vias {
        if !view_bb.contains(v.at) {
            continue;
        }
        let is_sel_via = state.selected_via_uuid.as_deref() == Some(v.uuid.as_str());
        let c = world_to_screen(v.at, &cam, rect);
        let r_out = ((v.size * 0.5) as f32 * cam.zoom_px_per_mm).max(2.4);
        let r_in = ((v.drill * 0.5) as f32 * cam.zoom_px_per_mm).max(1.0);
        if is_sel_via {
            painter.circle_stroke(c, r_out + 3.5, Stroke::new(2.0_f32, Color32::from_rgb(56, 224, 255)));
        }
        painter.circle_filled(c, r_out, if is_sel_via { wp.accent } else { via_ring_col });
        painter.circle_filled(c, r_in, hole_col);
    }

    // 4. Footprints: Clean Silkscreen Graphics & Exact Rotated Pads (Respecting Active Layer Focus!)
    for fp in &pcb.footprints {
        let fp_bb = fp.board_bbox();
        if !view_bb.intersects(&fp_bb) {
            continue;
        }
        let is_sel = state.selected_refs.contains(&fp.reference);

        // 4a. Footprint Graphics (SilkS, Fab, CrtYd)
        for g in &fp.graphics {
            if state.hidden_layers.contains(g.layer()) {
                continue;
            }
            if g.layer().ends_with(".Fab") && cam.zoom_px_per_mm < 11.0 {
                continue;
            }
            let opposite_side_silk = state.focus_active_layer
                && ((state.active_pcb_layer == "B.Cu" && g.layer() == "F.SilkS")
                    || (state.active_pcb_layer == "F.Cu" && g.layer() == "B.SilkS"));
            let mut gcol = if is_sel {
                wp.accent
            } else {
                to_color32(state.layer_palette.layer_color(g.layer(), state.appearance))
            };
            if opposite_side_silk && !is_sel {
                gcol = gcol.gamma_multiply(0.22);
            }
            draw_board_graphic(
                &painter,
                g,
                Some((fp.at, fp.rotation_deg, fp.is_back())),
                &cam,
                rect,
                gcol,
            );
        }

        // 4b. Exact Rotated & Custom Polygon Pads + Plated Drill Holes + Pad Number & Net Name Overlays
        for pad in &fp.pads {
            let ppos = fp.pad_board_pos(pad);
            if !view_bb.contains(ppos) {
                continue;
            }
            let sc = world_to_screen(ppos, &cam, rect);
            let on_active_cu = !active_is_copper
                || pad.drill.is_some()
                || pad.matches_copper_layer(&state.active_pcb_layer, fp.is_back());

            let mut pcol = if is_sel || hi_net.is_some_and(|hn| !hn.is_empty() && hn == pad.net_name) {
                wp.accent
            } else if pad.drill.is_some() {
                Color32::from_rgb(222, 182, 82) // Plated through-hole ENIG gold
            } else if fp.is_back() || (pad.layers.iter().any(|l| l == "B.Cu") && !pad.layers.iter().any(|l| l == "F.Cu")) {
                to_color32(state.layer_palette.layer_color("B.Cu", state.appearance))
            } else {
                to_color32(state.layer_palette.layer_color("F.Cu", state.appearance))
            };
            if state.focus_active_layer && !on_active_cu && !is_sel {
                pcol = pcol.gamma_multiply(0.22);
            }

            if pad.shape == PadShape::Circle {
                let r_px = ((pad.size.x.max(pad.size.y) * 0.5) as f32 * cam.zoom_px_per_mm).max(1.5);
                painter.circle_filled(sc, r_px, pcol);
            } else {
                for poly in fp.pad_world_polygons(pad, 0.0) {
                    if poly.len() >= 3 {
                        if pad.shape == PadShape::Custom {
                            let tris = triangulate_polygon(&poly);
                            fill_triangulated_polygon(&painter, &poly, &tris, &cam, rect, pcol);
                        } else {
                            let spts: Vec<Pos2> = poly.into_iter().map(|p| world_to_screen(p, &cam, rect)).collect();
                            painter.add(Shape::convex_polygon(spts, pcol, Stroke::NONE));
                        }
                    }
                }
            }

            if let Some(d) = pad.drill {
                if d > 0.01 {
                    let dr = ((d * 0.5) as f32 * cam.zoom_px_per_mm).max(0.9);
                    painter.circle_filled(sc, dr, hole_col);
                    if dr >= 4.0 {
                        painter.circle_stroke(sc, dr, Stroke::new(0.9_f32, Color32::from_rgb(235, 205, 120)));
                    }
                }
            }

            // High-zoom Pad Number & Net-Name Overlay inside pad!
            let min_dim_px = (pad.size.x.min(pad.size.y) as f32) * cam.zoom_px_per_mm;
            if state.show_pad_nets && min_dim_px >= 16.0 {
                let fs = (min_dim_px * 0.34).clamp(7.5, 11.5);
                let txt_col = Color32::from_rgba_unmultiplied(255, 255, 255, 230);
                if pad.drill.is_none() {
                    if !pad.net_name.is_empty() && min_dim_px >= 24.0 {
                        let short_net = pad.net_name.rsplit('/').next().unwrap_or(&pad.net_name);
                        painter.text(sc - Vec2::new(0.0, fs * 0.45), Align2::CENTER_CENTER, &pad.number, FontId::monospace(fs), txt_col);
                        painter.text(sc + Vec2::new(0.0, fs * 0.52), Align2::CENTER_CENTER, clean_cad_str(short_net), FontId::monospace((fs * 0.78).max(6.8)), txt_col);
                    } else if !pad.number.is_empty() {
                        painter.text(sc, Align2::CENTER_CENTER, &pad.number, FontId::monospace(fs), txt_col);
                    }
                } else if !pad.number.is_empty() && min_dim_px >= 22.0 {
                    painter.text(
                        sc - Vec2::new(0.0, min_dim_px * 0.34),
                        Align2::CENTER_CENTER,
                        &pad.number,
                        FontId::monospace((fs * 0.85).max(7.2)),
                        txt_col,
                    );
                }
            }
        }

        if is_sel {
            let bb = fp_bb.expand(0.5);
            let sel_r = Rect::from_two_pos(
                world_to_screen(bb.min, &cam, rect),
                world_to_screen(bb.max, &cam, rect),
            );
            painter.rect_stroke(sel_r, 1.0, Stroke::new(1.6_f32, wp.accent), egui::StrokeKind::Outside);
        }
    }

    // 5. Board-Level Graphics (Edge.Cuts Outline, Silkscreen Titles, Arcs, Circles, Polygons)
    for g in &pcb.graphics {
        if state.hidden_layers.contains(g.layer()) {
            continue;
        }
        let col = to_color32(state.layer_palette.layer_color(g.layer(), state.appearance));
        draw_board_graphic(&painter, g, None, &cam, rect, col);
    }

    // 6. Cached Ratsnest Airwires (O(1) per frame!)
    if state.show_ratsnest {
        let air_col = wp.accent.gamma_multiply(0.65);
        for aw in &state.cached_ratsnest {
            painter.line_segment(
                [world_to_screen(aw.from, &cam, rect), world_to_screen(aw.to, &cam, rect)],
                Stroke::new(1.0_f32, air_col),
            );
        }
    }

    // 7. DRC Violation Markers
    for v in &state.drc_report.violations {
        if view_bb.contains(v.at) {
            let c = world_to_screen(v.at, &cam, rect);
            painter.circle_filled(c, 6.0, wp.err.gamma_multiply(0.24));
            painter.circle_stroke(c, 6.0, Stroke::new(1.5_f32, wp.err));
        }
    }

    // 8. Pending Agent Proposal Ghost Overlay
    for prop in &state.engine().proposals {
        for cmd in &prop.transaction.commands {
            if let Command::PcbAddTrackBatch { tracks, .. } = cmd {
                for t in tracks {
                    painter.line_segment(
                        [world_to_screen(t.start, &cam, rect), world_to_screen(t.end, &cam, rect)],
                        Stroke::new(((t.width as f32) * cam.zoom_px_per_mm).max(2.0), wp.accent.gamma_multiply(0.8)),
                    );
                }
            }
        }
    }

    // 9. Relative Origin Marker (`Space` zero point) + Fullscreen CAD Crosshair
    let orig_scr = world_to_screen(state.relative_origin, &cam, rect);
    painter.circle_stroke(orig_scr, 4.5, Stroke::new(1.0_f32, wp.warn.gamma_multiply(0.75)));
    painter.line_segment([orig_scr - Vec2::new(7.0, 0.0), orig_scr + Vec2::new(7.0, 0.0)], Stroke::new(1.0_f32, wp.warn.gamma_multiply(0.75)));
    painter.line_segment([orig_scr - Vec2::new(0.0, 7.0), orig_scr + Vec2::new(0.0, 7.0)], Stroke::new(1.0_f32, wp.warn.gamma_multiply(0.75)));

    let cur_scr = world_to_screen(state.cursor_world, &cam, rect);
    if response.hovered() {
        let ch = wp.accent.gamma_multiply(0.28);
        painter.line_segment([Pos2::new(rect.left(), cur_scr.y), Pos2::new(rect.right(), cur_scr.y)], Stroke::new(0.8_f32, ch));
        painter.line_segment([Pos2::new(cursor_x_clamped(cur_scr.x, rect), rect.top()), Pos2::new(cursor_x_clamped(cur_scr.x, rect), rect.bottom())], Stroke::new(0.8_f32, ch));
    }

    // 10. Upgraded Interactive 45° Walk-Around Router, Target Pad Guides, Caliper Ruler & Silkscreen Text Preview
    if state.tool == ActiveTool::RouteTrack {
        let cur_net_id = state
            .selected_net
            .as_deref()
            .and_then(|nn| pcb.nets.iter().find(|n| n.name == nn).map(|n| n.id))
            .unwrap_or(0);
        // When starting a new route (`pending_anchor.is_none()`), pass `0` so ANY pad on the board snaps magnetically!
        let snap_filter_net = if state.pending_anchor.is_some() { cur_net_id } else { 0 };
        let (mag_pt, hover_picked) = find_magnetic_snap_target(
            pcb,
            state.cursor_world,
            &state.active_pcb_layer,
            snap_filter_net,
            state.grid_step_mm,
        );
        let preview_net_id = if state.pending_anchor.is_some() {
            cur_net_id
        } else {
            hover_picked.as_ref().map(|(id, _)| *id).unwrap_or(0)
        };

        // Highlight all same-net target pads & draw dynamic guide line to nearest target pad!
        if preview_net_id > 0 {
            let mut nearest_target: Option<(V2, f64)> = None;
            for fp in &pcb.footprints {
                if fp.dnp {
                    continue;
                }
                for pad in &fp.pads {
                    if pad.net_id == preview_net_id {
                        let ppos = fp.pad_board_pos(pad);
                        let p_scr = world_to_screen(ppos, &cam, rect);
                        let r_px = ((pad.size.x.max(pad.size.y) * 0.58) as f32 * cam.zoom_px_per_mm).max(5.5);
                        painter.circle_stroke(p_scr, r_px, Stroke::new(1.7_f32, wp.ok));
                        if let Some(anc) = state.pending_anchor {
                            if ppos.dist(anc) > 0.25 {
                                let d = ppos.dist(mag_pt);
                                if nearest_target.is_none_or(|(_, best)| d < best) {
                                    nearest_target = Some((ppos, d));
                                }
                            }
                        }
                    }
                }
            }
            if let Some((tgt_pt, d)) = nearest_target {
                if d > 0.05 {
                    painter.line_segment(
                        [world_to_screen(mag_pt, &cam, rect), world_to_screen(tgt_pt, &cam, rect)],
                        Stroke::new(1.2_f32, wp.ok.gamma_multiply(0.65)),
                    );
                }
            }
        }

        let mag_scr = world_to_screen(mag_pt, &cam, rect);
        painter.circle_stroke(mag_scr, 6.5, Stroke::new(1.8_f32, wp.ok));

        if let Some(anc) = state.pending_anchor {
            let prev = preview_interactive_route(
                pcb,
                anc,
                mag_pt,
                &state.active_pcb_layer,
                state.route_width_mm,
                cur_net_id,
                state.route_posture_straight,
            );
            let halo_col = wp.warn.gamma_multiply(0.32);
            for &(obs_pt, obs_r) in &prev.nearby_obstacles {
                painter.circle_stroke(
                    world_to_screen(obs_pt, &cam, rect),
                    (obs_r as f32 * cam.zoom_px_per_mm).max(2.0),
                    Stroke::new(0.9_f32, halo_col),
                );
            }

            let prev_col = if prev.clearance_ok { wp.ok } else { wp.err };
            let w_px = ((state.route_width_mm as f32) * cam.zoom_px_per_mm).max(2.2);
            for s in &prev.segments {
                let a = world_to_screen(s.start, &cam, rect);
                let b = world_to_screen(s.end, &cam, rect);
                painter.line_segment([a, b], Stroke::new(w_px, prev_col));
                painter.circle_filled(b, w_px * 0.5, prev_col);
            }

            let net_lbl = state.selected_net.as_deref().unwrap_or("UNNETTED");
            let hud_text = format!(
                "[{} · {}]  dL {:.2} mm  |  W {:.3} mm  |  Z0 {:.1} Ω  |  RMB: Finish · V: Via/Layer · /: Posture",
                state.active_pcb_layer,
                net_lbl,
                prev.segment_length_mm,
                state.route_width_mm,
                prev.impedance_ohm
            );
            let hud_rect = Rect::from_min_size(mag_scr + Vec2::new(14.0, -32.0), Vec2::new(530.0, 24.0));
            painter.rect_filled(hud_rect, 3.0, wp.header_bg.gamma_multiply(0.95));
            painter.rect_stroke(hud_rect, 3.0, Stroke::new(1.1_f32, prev_col), egui::StrokeKind::Inside);
            painter.text(
                hud_rect.left_center() + Vec2::new(8.0, 0.0),
                Align2::LEFT_CENTER,
                hud_text,
                FontId::monospace(10.5),
                wp.text_primary,
            );
        } else if let Some((_, ref nn)) = hover_picked {
            let badge = Rect::from_min_size(mag_scr + Vec2::new(12.0, -26.0), Vec2::new(220.0, 22.0));
            painter.rect_filled(badge, 3.0, wp.header_bg.gamma_multiply(0.94));
            painter.rect_stroke(badge, 3.0, Stroke::new(1.0_f32, wp.ok), egui::StrokeKind::Inside);
            painter.text(
                badge.left_center() + Vec2::new(8.0, 0.0),
                Align2::LEFT_CENTER,
                format!("Click to route net '{}'", nn),
                FontId::monospace(10.5),
                wp.ok,
            );
        }
    } else if state.tool == ActiveTool::Measure || state.measure_start.is_some() {
        if let Some(m_start) = state.measure_start {
            let m_end = state.measure_end.unwrap_or(state.cursor_world);
            let p_a = world_to_screen(m_start, &cam, rect);
            let p_b = world_to_screen(m_end, &cam, rect);
            let corner = Pos2::new(p_b.x, p_a.y);
            let cal_col = Color32::from_rgb(250, 204, 21);
            painter.line_segment([p_a, corner], Stroke::new(1.0_f32, cal_col.gamma_multiply(0.45)));
            painter.line_segment([corner, p_b], Stroke::new(1.0_f32, cal_col.gamma_multiply(0.45)));
            painter.line_segment([p_a, p_b], Stroke::new(2.0_f32, cal_col));
            painter.circle_filled(p_a, 4.0, cal_col);
            painter.circle_filled(p_b, 4.0, cal_col);

            let dx = m_end.x - m_start.x;
            let dy = m_end.y - m_start.y;
            let dist = m_start.dist(m_end);
            let angle = dy.atan2(dx).to_degrees();
            let mid = Pos2::new((p_a.x + p_b.x) * 0.5, (p_a.y + p_b.y) * 0.5 - 18.0);
            let txt = format!(
                "{:.3} mm ({:.1} mil)  |  dX {:+.3}  dY {:+.3}  |  {:.1}°",
                dist,
                dist / 0.0254,
                dx,
                dy,
                angle
            );
            let m_rect = Rect::from_center_size(mid, Vec2::new(390.0, 24.0));
            painter.rect_filled(m_rect, 4.0, Color32::from_rgba_unmultiplied(15, 19, 26, 238));
            painter.rect_stroke(m_rect, 4.0, Stroke::new(1.2_f32, cal_col), egui::StrokeKind::Inside);
            painter.text(m_rect.center(), Align2::CENTER_CENTER, txt, FontId::monospace(10.8), cal_col);
        }
    } else if state.tool == ActiveTool::AddSilkText {
        let silk_layer = if state.active_pcb_layer.starts_with("B.") {
            "B.SilkS"
        } else {
            "F.SilkS"
        };
        let scol = to_color32(state.layer_palette.layer_color(silk_layer, state.appearance));
        let fs = (1.2_f32 * cam.zoom_px_per_mm * 0.92).clamp(9.0, 20.0);
        painter.text(
            cur_scr,
            Align2::LEFT_CENTER,
            &state.silk_draft_text,
            FontId::monospace(fs),
            scol,
        );
    } else if state.tool == ActiveTool::Lasso && state.lasso_trail.len() >= 2 {
        let pts: Vec<Pos2> = state.lasso_trail.iter().map(|p| world_to_screen(*p, &cam, rect)).collect();
        painter.add(Shape::closed_line(pts, Stroke::new(1.6_f32, to_color32(tc.accent))));
    } else if state.tool == ActiveTool::DrawZone && !state.zone_draft_pts.is_empty() {
        let mut pts: Vec<Pos2> = state.zone_draft_pts.iter().map(|p| world_to_screen(*p, &cam, rect)).collect();
        pts.push(cur_scr);
        painter.add(Shape::closed_line(pts, Stroke::new(1.6_f32, wp.accent)));
    }

    handle_pcb_interactions(&response, state, &cam, rect);
}

#[inline]
fn cursor_x_clamped(x: f32, rect: Rect) -> f32 {
    x.clamp(rect.left(), rect.right())
}

fn draw_board_graphic(
    painter: &Painter,
    g: &GraphicShape,
    fp_xform: Option<(V2, f64, bool)>,
    cam: &Camera2D,
    rect: Rect,
    col: Color32,
) {
    let map = |p: V2| -> V2 {
        if let Some((at, rot, back)) = fp_xform {
            fp_local_to_board(p, at, rot, back)
        } else {
            p
        }
    };
    match g {
        GraphicShape::Line { start, end, width, .. } => {
            let a = world_to_screen(map(*start), cam, rect);
            let b = world_to_screen(map(*end), cam, rect);
            let w = ((*width as f32) * cam.zoom_px_per_mm).max(1.0);
            painter.line_segment([a, b], Stroke::new(w, col));
        }
        GraphicShape::Rect { start, end, width, fill, .. } => {
            let p1 = world_to_screen(map(*start), cam, rect);
            let p2 = world_to_screen(map(V2::new(end.x, start.y)), cam, rect);
            let p3 = world_to_screen(map(*end), cam, rect);
            let p4 = world_to_screen(map(V2::new(start.x, end.y)), cam, rect);
            let w = ((*width as f32) * cam.zoom_px_per_mm).max(1.0);
            if *fill {
                painter.add(Shape::convex_polygon(vec![p1, p2, p3, p4], col, Stroke::NONE));
            } else {
                painter.add(Shape::closed_line(vec![p1, p2, p3, p4], Stroke::new(w, col)));
            }
        }
        GraphicShape::Circle { center, end, width, fill, .. } => {
            let c = world_to_screen(map(*center), cam, rect);
            let r = (center.dist(*end) as f32) * cam.zoom_px_per_mm;
            let w = ((*width as f32) * cam.zoom_px_per_mm).max(1.0);
            if *fill {
                painter.circle_filled(c, r, col);
            } else {
                painter.circle_stroke(c, r, Stroke::new(w, col));
            }
        }
        GraphicShape::Arc { start, mid, end, width, .. } => {
            let pts = sample_3pt_arc(map(*start), map(*mid), map(*end), 18);
            let spts: Vec<Pos2> = pts.into_iter().map(|p| world_to_screen(p, cam, rect)).collect();
            let w = ((*width as f32) * cam.zoom_px_per_mm).max(1.0);
            painter.add(Shape::line(spts, Stroke::new(w, col)));
        }
        GraphicShape::Poly { pts, width, fill, .. } => {
            if pts.len() < 2 {
                return;
            }
            let wpts: Vec<V2> = pts.iter().map(|&p| map(p)).collect();
            if *fill && wpts.len() >= 3 {
                let tris = triangulate_polygon(&wpts);
                fill_triangulated_polygon(painter, &wpts, &tris, cam, rect, col);
            } else {
                let spts: Vec<Pos2> = wpts.into_iter().map(|p| world_to_screen(p, cam, rect)).collect();
                let w = ((*width as f32) * cam.zoom_px_per_mm).max(1.0);
                painter.add(Shape::closed_line(spts, Stroke::new(w, col)));
            }
        }
        GraphicShape::Text { text, at, size, hidden, .. } => {
            if *hidden || text.trim().is_empty() || text == "REF**" {
                return;
            }
            let fs = (*size as f32 * cam.zoom_px_per_mm * 0.92).clamp(0.0, 16.0);
            if fs < 5.8 {
                return;
            }
            let pos = world_to_screen(map(*at), cam, rect);
            let align = if fp_xform.is_some() {
                Align2::CENTER_CENTER
            } else {
                Align2::LEFT_CENTER
            };
            painter.text(pos, align, clean_cad_str(text), FontId::monospace(fs), col);
        }
    }
}

fn handle_pcb_interactions(
    response: &egui::Response,
    state: &mut BiruniAppState,
    cam: &Camera2D,
    rect: Rect,
) {
    if let Some(hp) = response.hover_pos() {
        let w = screen_to_world(hp, cam, rect);
        state.hovered_net = None;
        'outer: for fp in &state.engine().pcb.footprints {
            if !fp.board_bbox().expand(1.0).contains(w) {
                continue;
            }
            for pad in &fp.pads {
                if !pad.net_name.is_empty()
                    && fp.pad_board_pos(pad).dist(w) <= pad.size.x.max(pad.size.y) * 0.6
                {
                    state.hovered_net = Some(pad.net_name.clone());
                    break 'outer;
                }
            }
        }
    }

    if state.tool == ActiveTool::Lasso {
        if response.dragged_by(egui::PointerButton::Primary) {
            if let Some(pos) = response.interact_pointer_pos() {
                let w = screen_to_world(pos, cam, rect);
                if state.lasso_trail.last().is_none_or(|last| last.dist(w) > 0.35) {
                    state.lasso_trail.push(w);
                }
            }
        } else if response.drag_stopped_by(egui::PointerButton::Primary) && state.lasso_trail.len() >= 3 {
            state.selected_refs.clear();
            let poly = state.lasso_trail.clone();
            let hits: Vec<String> = state
                .engine()
                .pcb
                .footprints
                .iter()
                .filter(|f| point_in_polygon(f.at, &poly))
                .map(|f| f.reference.clone())
                .collect();
            for r in hits {
                state.selected_refs.insert(r);
            }
            state.status_toast = format!("Selected {} footprint(s)", state.selected_refs.len());
            state.lasso_trail.clear();
        }
        return;
    }

    if state.tool == ActiveTool::Select {
        if response.drag_started_by(egui::PointerButton::Primary) {
            if let Some(pos) = response.interact_pointer_pos() {
                let w = screen_to_world(pos, cam, rect);
                if let Some(fp) = state
                    .engine()
                    .pcb
                    .footprints
                    .iter()
                    .filter(|f| f.board_bbox().contains(w))
                    .min_by(|a, b| a.at.dist(w).partial_cmp(&b.at.dist(w)).unwrap())
                {
                    let r = fp.reference.clone();
                    state.dragging_item = Some(r.clone());
                    state.select_and_cross_probe(&r, false);
                }
            }
        } else if response.drag_stopped_by(egui::PointerButton::Primary) {
            if let Some(drag_ref) = state.dragging_item.take() {
                let target = state.cursor_world;
                let _ = state.engine_mut().apply(Transaction::human(
                    format!("Move {}", drag_ref),
                    vec![Command::PcbMoveFootprint { reference: drag_ref, to: target }],
                ));
                state.refresh_checks();
            }
        }
    }

    // Right-click finishes active trace / zone / measurement cleanly without leaving active tool
    if response.clicked_by(egui::PointerButton::Secondary) {
        if state.pending_anchor.is_some() {
            state.pending_anchor = None;
            state.status_toast = "Finished trace — click any pad to start next route".into();
            return;
        }
        if !state.zone_draft_pts.is_empty() {
            state.zone_draft_pts.clear();
            return;
        }
        if state.measure_start.is_some() {
            state.measure_start = None;
            state.measure_end = None;
            return;
        }
    }

    if response.clicked_by(egui::PointerButton::Secondary) && state.pending_anchor.is_some() {
        state.pending_anchor = None;
        return;
    }

    if response.clicked_by(egui::PointerButton::Primary) {
        let Some(pos) = response.interact_pointer_pos() else { return };
        let w = screen_to_world(pos, cam, rect);
        let snapped = w.snap_to_grid(state.grid_step_mm);

        match state.tool {
            ActiveTool::Select => {
                // 1) Hit-test Plated Vias first (small targets)
                if let Some(v) = state
                    .engine()
                    .pcb
                    .vias
                    .iter()
                    .find(|v| v.at.dist(w) <= (v.size * 0.65).max(0.45))
                    .cloned()
                {
                    let nn = state.engine().pcb.net_name(v.net_id).to_string();
                    state.selected_refs.clear();
                    state.selected_track_uuid = None;
                    state.selected_via_uuid = Some(v.uuid);
                    state.selected_net = if nn.is_empty() { None } else { Some(nn.clone()) };
                    state.status_toast = format!(
                        "Selected Via (Ø{:.2}/{:.2} mm{}) — press Delete to rip up",
                        v.size,
                        v.drill,
                        if nn.is_empty() { String::new() } else { format!(", net '{}'", nn) }
                    );
                }
                // 2) Hit-test Copper Tracks (preferring active copper layer first!)
                else if let Some(trk) = state
                    .engine()
                    .pcb
                    .tracks
                    .iter()
                    .filter(|t| {
                        !state.hidden_layers.contains(&t.layer)
                            && point_to_segment_dist(w, t.start, t.end) <= (t.width * 0.65 + 0.35)
                    })
                    .min_by(|a, b| {
                        let pa = if a.layer == state.active_pcb_layer { 0 } else { 1 };
                        let pb = if b.layer == state.active_pcb_layer { 0 } else { 1 };
                        pa.cmp(&pb).then_with(|| {
                            point_to_segment_dist(w, a.start, a.end)
                                .partial_cmp(&point_to_segment_dist(w, b.start, b.end))
                                .unwrap_or(std::cmp::Ordering::Equal)
                        })
                    })
                    .cloned()
                {
                    let nn = state.engine().pcb.net_name(trk.net_id).to_string();
                    state.selected_refs.clear();
                    state.selected_via_uuid = None;
                    state.selected_track_uuid = Some(trk.uuid);
                    state.selected_net = if nn.is_empty() { None } else { Some(nn.clone()) };
                    state.status_toast = format!(
                        "Selected Track ({}, W {:.3} mm{}) — press Delete to rip up",
                        trk.layer,
                        trk.width,
                        if nn.is_empty() { String::new() } else { format!(", net '{}'", nn) }
                    );
                }
                // 3) Hit-test Footprints
                else if let Some(fp) = state
                    .engine()
                    .pcb
                    .footprints
                    .iter()
                    .filter(|f| f.board_bbox().contains(w))
                    .min_by(|a, b| a.at.dist(w).partial_cmp(&b.at.dist(w)).unwrap())
                {
                    let r = fp.reference.clone();
                    state.select_and_cross_probe(&r, false);
                    if let Some(hn) = state.hovered_net.clone() {
                        state.selected_net = Some(hn);
                    }
                } else {
                    state.selected_refs.clear();
                    state.selected_track_uuid = None;
                    state.selected_via_uuid = None;
                    state.selected_net = state.hovered_net.clone();
                }
            }
            ActiveTool::Measure => {
                if state.measure_start.is_none() || state.measure_end.is_some() {
                    state.measure_start = Some(snapped);
                    state.measure_end = None;
                    state.status_toast = "Measure start set — click target point (Right-click clears)".into();
                } else {
                    state.measure_end = Some(snapped);
                    if let Some(s) = state.measure_start {
                        let d = s.dist(snapped);
                        state.status_toast = format!("Measured {:.3} mm ({:.1} mil)", d, d / 0.0254);
                    }
                }
            }
            ActiveTool::AddSilkText => {
                let txt = state.silk_draft_text.trim().to_string();
                if !txt.is_empty() {
                    let layer = if state.active_pcb_layer.starts_with("B.") {
                        "B.SilkS".to_string()
                    } else {
                        "F.SilkS".to_string()
                    };
                    state.hidden_layers.remove(&layer);
                    let _ = state.engine_mut().apply(Transaction::human(
                        format!("Add silkscreen '{}'", txt),
                        vec![Command::PcbAddGraphicText {
                            text: txt.clone(),
                            at: snapped,
                            size: 1.2,
                            layer: layer.clone(),
                        }],
                    ));
                    state.refresh_checks();
                    state.status_toast = format!("Placed '{}' on {}", txt, layer);
                }
            }
            ActiveTool::RouteTrack => {
                let cur_net_id = state
                    .selected_net
                    .as_deref()
                    .and_then(|nn| state.engine().pcb.nets.iter().find(|n| n.name == nn).map(|n| n.id))
                    .unwrap_or(0);
                // When starting a brand-new trace, pass `0` so clicking ANY pad snaps to it and picks up its net!
                let snap_net_filter = if state.pending_anchor.is_some() { cur_net_id } else { 0 };
                let (mag_pt, picked_net) = find_magnetic_snap_target(
                    &state.engine().pcb,
                    w,
                    &state.active_pcb_layer,
                    snap_net_filter,
                    state.grid_step_mm,
                );
                if let Some(anc) = state.pending_anchor.take() {
                    let net_id = cur_net_id.max(picked_net.as_ref().map(|(id, _)| *id).unwrap_or(0));
                    let prev = preview_interactive_route(
                        &state.engine().pcb,
                        anc,
                        mag_pt,
                        &state.active_pcb_layer,
                        state.route_width_mm,
                        net_id,
                        state.route_posture_straight,
                    );
                    if !prev.segments.is_empty() {
                        let _ = state.engine_mut().apply(Transaction::human(
                            "Route track",
                            vec![Command::PcbAddTrackBatch {
                                tracks: prev.segments,
                                replace_net_ids: Vec::new(),
                            }],
                        ));
                        state.refresh_checks();
                    }
                    if prev.snapped_to_object {
                        state.status_toast = format!(
                            "Connected '{}' — click any pad to start next route",
                            state.selected_net.as_deref().unwrap_or("trace")
                        );
                    } else {
                        state.pending_anchor = Some(prev.snapped_target);
                    }
                } else {
                    if let Some((_, nn)) = picked_net {
                        state.selected_net = if nn.is_empty() { None } else { Some(nn) };
                    } else {
                        state.selected_net = None;
                    }
                    state.pending_anchor = Some(mag_pt);
                }
            }
            ActiveTool::RouteDiffPair => {
                if let Some(anc) = state.pending_anchor.take() {
                    let layer = state.active_pcb_layer.clone();
                    let width = state.route_width_mm;
                    let np = state.engine_mut().pcb.find_or_create_net("DIFF_P");
                    let nn = state.engine_mut().pcb.find_or_create_net("DIFF_N");
                    let dp = route_differential_pair(&state.engine().pcb, anc, snapped, &layer, width, 0.2, np, nn);
                    let msg = format!(
                        "Routed diff pair (Zdiff {:.1} Ω, skew {:.2} ps)",
                        dp.diff_impedance_ohm, dp.skew_ps
                    );
                    let _ = state.engine_mut().apply(Transaction::human(
                        "Route differential pair",
                        vec![Command::PcbAddTrackBatch { tracks: dp.tracks, replace_net_ids: Vec::new() }],
                    ));
                    state.refresh_checks();
                    state.status_toast = msg;
                } else {
                    state.pending_anchor = Some(snapped);
                }
            }
            ActiveTool::TuneTrack => {
                if let Some(net_name) = state.hovered_net.clone().or_else(|| state.selected_net.clone()) {
                    let use_td = state.tune_use_time_domain;
                    let target = state.tune_target_ps;
                    match tune_net(&state.engine().pcb, &net_name, use_td, target, 2.0, 0.8) {
                        Ok(out) => {
                            let msg = format!(
                                "Tuned '{}': {:.2} mm ({:.1} ps) -> {:.2} mm ({:.1} ps)",
                                out.net_name, out.original_length_mm, out.original_delay_ps, out.final_length_mm, out.final_delay_ps
                            );
                            let _ = state.engine_mut().apply(Transaction::human(
                                format!("Delay tune {}", net_name),
                                vec![Command::PcbAddTrackBatch {
                                    tracks: out.replacement_tracks,
                                    replace_net_ids: vec![out.net_id],
                                }],
                            ));
                            state.refresh_checks();
                            state.status_toast = msg;
                        }
                        Err(e) => state.status_toast = e,
                    }
                } else {
                    state.status_toast = "Click a pad or routed net to tune propagation delay".into();
                }
            }
            ActiveTool::PlaceVia => {
                let net = state.selected_net.clone().unwrap_or_else(|| "GND".into());
                let _ = state.engine_mut().apply(Transaction::human(
                    "Place via",
                    vec![Command::PcbAddVia {
                        at: snapped,
                        size: 0.6,
                        drill: 0.3,
                        layers: ("F.Cu".into(), "B.Cu".into()),
                        net_name: net,
                    }],
                ));
                state.refresh_checks();
            }
            ActiveTool::DrawZone => {
                if state
                    .zone_draft_pts
                    .first()
                    .is_some_and(|first| first.dist(snapped) < 1.5 && state.zone_draft_pts.len() >= 3)
                {
                    let pts = std::mem::take(&mut state.zone_draft_pts);
                    let net = state.selected_net.clone().unwrap_or_else(|| "GND".into());
                    let layer = state.active_pcb_layer.clone();
                    let _ = state.engine_mut().apply(Transaction::human(
                        "Add copper zone",
                        vec![Command::PcbAddZone {
                            net_name: net,
                            layer,
                            outline: pts,
                            clearance: 0.4,
                            priority: 0,
                        }],
                    ));
                    state.run_fill_zones_action();
                } else {
                    state.zone_draft_pts.push(snapped);
                }
            }
            _ => {}
        }
    }
}

// ============================================================================
// VIEW 3: HARDWARE OPENGL 3.3 DEPTH-BUFFERED 3D VIEWER
// ============================================================================

pub fn draw_studio_3d_canvas(ui: &mut Ui, state: &mut BiruniAppState) {
    crate::studio3d::draw_hardware_3d_studio(ui, state);
}

// ============================================================================
// VIEW 4: MANUFACTURER-GRADE MULTI-LAYER GERBER X2 & EXCELLON CAM VIEWER
// ============================================================================

fn cam_layer_color(layer: &str) -> Color32 {
    match layer {
        "F.Cu" => Color32::from_rgba_unmultiplied(232, 62, 52, 210),
        "B.Cu" => Color32::from_rgba_unmultiplied(46, 128, 242, 195),
        "F.Mask" => Color32::from_rgba_unmultiplied(38, 186, 122, 105),
        "B.Mask" => Color32::from_rgba_unmultiplied(72, 134, 198, 95),
        "F.Paste" => Color32::from_rgba_unmultiplied(192, 202, 216, 180),
        "B.Paste" => Color32::from_rgba_unmultiplied(148, 164, 184, 170),
        "F.SilkS" => Color32::from_rgba_unmultiplied(245, 245, 220, 235),
        "B.SilkS" => Color32::from_rgba_unmultiplied(214, 118, 242, 220),
        "Edge.Cuts" => Color32::from_rgba_unmultiplied(250, 204, 21, 245),
        _ => Color32::from_rgba_unmultiplied(56, 189, 248, 210),
    }
}

pub fn draw_gerber_canvas(ui: &mut Ui, state: &mut BiruniAppState) {
    if state.cached_gerbers.is_empty() {
        state.refresh_gerbers();
    }
    let (response, full_painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
    let full_rect = response.rect;
    let rect = Rect::from_min_max(full_rect.min + Vec2::splat(RULER_PX), full_rect.max);
    // CAM viewers always use high-contrast pitch-dark optical inspection ground
    full_painter.rect_filled(full_rect, 0.0, Color32::from_rgb(10, 12, 16));
    let painter = full_painter.with_clip_rect(rect);

    let mut union_bb = state.engine().pcb.outline_bbox();
    for d in state.cached_gerbers.values() {
        union_bb = union_bb.union(d.bbox);
    }
    if !state.gerber_cam.initialized && union_bb.is_valid() {
        fit_camera_to_bbox(&mut state.gerber_cam, union_bb.expand(6.0), rect);
    }
    if let Some(wpos) = handle_pan_and_zoom(ui, &response, &mut state.gerber_cam, rect) {
        state.cursor_world = wpos.snap_to_grid(state.grid_step_mm);
    }
    let cam = state.gerber_cam.clone();

    draw_cad_grid_and_rulers(
        &full_painter,
        full_rect,
        rect,
        &cam,
        state.grid_step_mm.max(0.5),
        state.units_mm,
        state.cursor_world,
        Appearance::Cold,
    );

    let render_order = [
        "B.Cu",
        "B.Mask",
        "B.Paste",
        "B.SilkS",
        "F.Cu",
        "F.Mask",
        "F.Paste",
        "F.SilkS",
        "Edge.Cuts",
    ];

    let layers_to_draw: Vec<String> = if state.gerber_composite_mode {
        render_order
            .iter()
            .filter(|&&l| state.gerber_visible_layers.contains(l))
            .map(|&l| l.to_string())
            .collect()
    } else {
        vec![state.active_gerber_layer.clone()]
    };

    for layer_name in &layers_to_draw {
        let Some(doc) = state.cached_gerbers.get(layer_name) else {
            continue;
        };
        let col = cam_layer_color(layer_name);
        let region_col = if layer_name.ends_with(".Cu") {
            Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), if state.gerber_composite_mode { 115 } else { 185 })
        } else {
            col
        };

        for prim in &doc.primitives {
            match prim {
                GerberPrimitive::Region { pts, triangles } => {
                    fill_triangulated_polygon(&painter, pts, triangles, &cam, rect, region_col);
                }
                GerberPrimitive::Draw { start, end, width } => {
                    let p1 = world_to_screen(*start, &cam, rect);
                    let p2 = world_to_screen(*end, &cam, rect);
                    let w_px = ((*width as f32) * cam.zoom_px_per_mm).max(1.1);
                    painter.line_segment([p1, p2], Stroke::new(w_px, col));
                    if w_px >= 2.6 {
                        painter.circle_filled(p1, w_px * 0.5, col);
                        painter.circle_filled(p2, w_px * 0.5, col);
                    }
                }
                GerberPrimitive::Flash { at, aperture } => {
                    let c = world_to_screen(*at, &cam, rect);
                    match doc.apertures.get(aperture) {
                        Some(GerberAperture::Circle { diameter }) => {
                            painter.circle_filled(
                                c,
                                ((*diameter * 0.5) as f32 * cam.zoom_px_per_mm).max(1.4),
                                col,
                            );
                        }
                        Some(GerberAperture::Rect { width, height }) => {
                            let w = (*width as f32 * cam.zoom_px_per_mm).max(1.8);
                            let h = (*height as f32 * cam.zoom_px_per_mm).max(1.8);
                            painter.rect_filled(Rect::from_center_size(c, Vec2::new(w, h)), 0.0, col);
                        }
                        Some(GerberAperture::Oval { width, height }) => {
                            let pts: Vec<Pos2> = oval_capsule_local_pts(*width, *height)
                                .into_iter()
                                .map(|lp| world_to_screen(*at + lp, &cam, rect))
                                .collect();
                            painter.add(Shape::convex_polygon(pts, col, Stroke::NONE));
                        }
                        None => {
                            painter.circle_filled(c, 2.2, col);
                        }
                    }
                }
            }
        }
    }

    // Excellon2 Plated (`PTH`) & Non-Plated (`NPTH`) Drill Hit Inspection Overlay!
    let draw_pth = !state.gerber_composite_mode || state.gerber_visible_layers.contains("Drills.PTH");
    let draw_npth = !state.gerber_composite_mode || state.gerber_visible_layers.contains("Drills.NPTH");
    for hit in &state.cached_drill_hits {
        if (hit.plated && !draw_pth) || (!hit.plated && !draw_npth) {
            continue;
        }
        let c = world_to_screen(hit.at, &cam, rect);
        let r = ((hit.diameter * 0.5) as f32 * cam.zoom_px_per_mm).max(1.3);
        painter.circle_filled(c, r, Color32::from_rgb(12, 14, 18));
        let ring_col = if hit.plated {
            Color32::from_rgb(56, 189, 248) // Cyan PTH drill target
        } else {
            Color32::from_rgb(251, 146, 60) // Orange NPTH mechanical hole
        };
        painter.circle_stroke(c, r, Stroke::new(1.1_f32, ring_col));
        if r >= 3.5 {
            painter.line_segment([c - Vec2::new(r * 0.65, 0.0), c + Vec2::new(r * 0.65, 0.0)], Stroke::new(0.8_f32, ring_col));
            painter.line_segment([c - Vec2::new(0.0, r * 0.65), c + Vec2::new(0.0, r * 0.65)], Stroke::new(0.8_f32, ring_col));
        }
    }

    // CAM Inspection HUD Banner
    let hud = Rect::from_min_size(
        Pos2::new(rect.left() + 8.0, rect.bottom() - 28.0),
        Vec2::new(560.0, 20.0),
    );
    painter.rect_filled(hud, 2.0, Color32::from_rgba_unmultiplied(18, 22, 28, 220));
    let mode_txt = if state.gerber_composite_mode {
        format!(
            "UCAMCO GERBER X2 + EXCELLON2 COMPOSITE CAM  |  {} LAYERS + {} DRILL HITS",
            layers_to_draw.len(),
            state.cached_drill_hits.len()
        )
    } else {
        let ap_cnt = state.cached_gerbers.get(&state.active_gerber_layer).map(|d| d.apertures.len()).unwrap_or(0);
        let pr_cnt = state.cached_gerbers.get(&state.active_gerber_layer).map(|d| d.primitives.len()).unwrap_or(0);
        format!(
            "SOLO LAYER: {}  |  {} D-CODE APERTURES  |  {} X2 PRIMITIVES",
            state.active_gerber_layer, ap_cnt, pr_cnt
        )
    };
    painter.text(
        hud.left_center() + Vec2::new(8.0, 0.0),
        Align2::LEFT_CENTER,
        mode_txt,
        FontId::monospace(10.0),
        Color32::from_rgb(196, 208, 224),
    );
}
