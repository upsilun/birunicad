use crate::state::{ActiveTool, BiruniAppState, Camera2D};
use crate::ui_theme::to_color32;
use biruni_engine::geom::{BBox, V2, fp_local_to_board, point_in_polygon};
use biruni_engine::pcb::{GraphicShape, PadShape};
use biruni_engine::sym::{FillType, SymbolGraphic};
use biruni_engine::{Command, Transaction};
use biruni_fab::{GerberAperture, GerberPrimitive, estimate_package_height};
use biruni_router::{preview_interactive_route, route_differential_pair, tune_net};
use egui::{Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2};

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
    if !bb.is_valid() || rect.width() < 20.0 || rect.height() < 20.0 {
        return;
    }
    cam.center = bb.center();
    let zx = (rect.width() - 64.0).max(32.0) / (bb.width().max(10.0) as f32);
    let zy = (rect.height() - 64.0).max(32.0) / (bb.height().max(10.0) as f32);
    cam.zoom_px_per_mm = zx.min(zy).clamp(0.8, 120.0);
    cam.initialized = true;
}

fn handle_pan_and_zoom(ui: &Ui, response: &egui::Response, cam: &mut Camera2D, rect: Rect) -> Option<V2> {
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
        if scroll.abs() > 0.1 {
            // Direct cursor-anchored zoom (Kelvin design-bar §4)
            let before = screen_to_world(hp, cam, rect);
            let factor = (scroll * 0.0022).exp();
            cam.zoom_px_per_mm = (cam.zoom_px_per_mm * factor).clamp(0.6, 220.0);
            let after = screen_to_world(hp, cam, rect);
            cam.center.x += before.x - after.x;
            cam.center.y += before.y - after.y;
        }
    }
    hover_pos.map(|hp| screen_to_world(hp, cam, rect))
}

fn draw_grid(painter: &Painter, rect: Rect, cam: &Camera2D, grid_mm: f64, dot_col: Color32) {
    let mut step = grid_mm.max(0.1);
    while (step as f32) * cam.zoom_px_per_mm < 14.0 {
        step *= 2.0;
    }
    let tl = screen_to_world(rect.min, cam, rect);
    let br = screen_to_world(rect.max, cam, rect);
    let mut x = (tl.x / step).floor() * step;
    while x <= br.x {
        let mut y = (tl.y / step).floor() * step;
        while y <= br.y {
            let p = world_to_screen(V2::new(x, y), cam, rect);
            painter.circle_filled(p, 1.0, dot_col);
            y += step;
        }
        x += step;
    }
}

/// Interactive Schematic 2D Canvas (supports multi-sheet hierarchy, KiCad 10 wire hop-overs, Lasso select, wire/symbol placement).
pub fn draw_schematic_canvas(ui: &mut Ui, state: &mut BiruniAppState) {
    let (response, painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
    let rect = response.rect;
    let tc = state.appearance.colors();
    painter.rect_filled(rect, 0.0, to_color32(tc.ground));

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
        fit_camera_to_bbox(&mut state.sch_cam, sch_bounds.expand(8.0), rect);
    }

    if let Some(wpos) = handle_pan_and_zoom(ui, &response, &mut state.sch_cam, rect) {
        state.cursor_world = wpos.snap_to_grid(state.grid_step_mm);
    }
    let cam = state.sch_cam.clone();

    // Sheet background card
    let card_bb = sch_bounds.expand(6.0);
    let p_tl = world_to_screen(card_bb.min, &cam, rect);
    let p_br = world_to_screen(card_bb.max, &cam, rect);
    let sheet_rect = Rect::from_two_pos(p_tl, p_br);
    painter.rect_filled(sheet_rect, 4.0, to_color32(tc.panel));
    painter.rect_stroke(
        sheet_rect,
        4.0,
        Stroke::new(1.0_f32, to_color32(tc.edge)),
        egui::StrokeKind::Inside,
    );
    draw_grid(&painter, rect, &cam, state.grid_step_mm.max(1.27), to_color32(tc.rule));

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

    // Sub-sheets
    for sh in &active_sch.sheets {
        let r = Rect::from_two_pos(
            world_to_screen(sh.at, &cam, rect),
            world_to_screen(sh.at + sh.size, &cam, rect),
        );
        painter.rect_filled(r, 3.0, to_color32(tc.accent_wash));
        painter.rect_stroke(
            r,
            3.0,
            Stroke::new(1.6_f32, to_color32(tc.accent)),
            egui::StrokeKind::Inside,
        );
        painter.text(
            r.left_top() + Vec2::new(6.0, -14.0),
            Align2::LEFT_TOP,
            format!("Sheet: {} ({})", sh.name, sh.file),
            FontId::monospace(11.5),
            to_color32(tc.ink),
        );
        for pin in &sh.pins {
            let pp = world_to_screen(pin.at, &cam, rect);
            painter.circle_filled(pp, 3.2, to_color32(tc.accent));
            painter.text(
                pp + Vec2::new(6.0, 0.0),
                Align2::LEFT_CENTER,
                &pin.name,
                FontId::monospace(10.0),
                to_color32(tc.ink),
            );
        }
    }

    // Symbols
    let proj = &state.engine().project;
    for sym in &active_sch.symbols {
        let r_name = sym.reference();
        let is_sel = state.selected_refs.contains(r_name);
        let dnp = sym.effective_dnp(Some(proj));
        let col = if is_sel {
            to_color32(tc.accent)
        } else if dnp {
            to_color32(tc.ink_muted)
        } else {
            to_color32(tc.ink)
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
                            painter.rect_filled(sr, 1.5, to_color32(tc.well));
                        }
                        painter.rect_stroke(sr, 1.5, Stroke::new(1.6_f32, col), egui::StrokeKind::Inside);
                    }
                    SymbolGraphic::Polyline { pts, fill, .. } => {
                        let spts: Vec<Pos2> = pts
                            .iter()
                            .map(|p| world_to_screen(sym.pin_sheet_pos(*p), &cam, rect))
                            .collect();
                        if *fill != FillType::None && spts.len() >= 3 {
                            painter.add(Shape::convex_polygon(
                                spts.clone(),
                                to_color32(tc.well),
                                Stroke::NONE,
                            ));
                        }
                        painter.add(Shape::line(spts, Stroke::new(1.6_f32, col)));
                    }
                    SymbolGraphic::Circle { center, radius, .. } => {
                        let c = world_to_screen(sym.pin_sheet_pos(*center), &cam, rect);
                        painter.circle_stroke(c, (*radius as f32) * cam.zoom_px_per_mm, Stroke::new(1.6_f32, col));
                    }
                    _ => {}
                }
            }

            for pin in ls.pins_for_unit(sym.unit, sym.body_style) {
                if pin.hidden {
                    continue;
                }
                let tip = sym.pin_sheet_pos(pin.at);
                let dir = V2::new(pin.angle_deg.to_radians().cos(), pin.angle_deg.to_radians().sin());
                let body_pt = sym.pin_sheet_pos(pin.at + dir * pin.length);
                let p_tip = world_to_screen(tip, &cam, rect);
                let p_body = world_to_screen(body_pt, &cam, rect);
                painter.line_segment([p_tip, p_body], Stroke::new(1.5_f32, col));
                painter.circle_filled(p_tip, 2.2, to_color32(tc.accent));
            }
        }

        let sp = world_to_screen(sym.at, &cam, rect);
        if !r_name.starts_with('#') {
            let badge = if dnp {
                format!("{} [DNP]", r_name)
            } else if sym.body_style > 1 {
                format!("{} [Alt]", r_name)
            } else {
                r_name.to_string()
            };
            painter.text(
                sp + Vec2::new(5.0, -14.0),
                Align2::LEFT_BOTTOM,
                badge,
                FontId::monospace(11.0),
                col,
            );
            let val = sym.effective_value(Some(proj));
            if !val.is_empty() {
                painter.text(
                    sp + Vec2::new(5.0, 14.0),
                    Align2::LEFT_TOP,
                    val,
                    FontId::monospace(10.0),
                    to_color32(tc.ink_muted),
                );
            }
        } else {
            let pwr_lbl = if sym.local_power {
                format!("{} (local)", sym.value())
            } else {
                sym.value().to_string()
            };
            painter.text(
                sp + Vec2::new(0.0, -10.0),
                Align2::CENTER_BOTTOM,
                pwr_lbl,
                FontId::monospace(10.0),
                to_color32(tc.wire),
            );
        }
    }

    // Wires & Buses
    for w in &active_sch.wires {
        let p1 = world_to_screen(w.start, &cam, rect);
        let p2 = world_to_screen(w.end, &cam, rect);
        let stroke = if w.is_bus {
            Stroke::new(2.8_f32, to_color32(tc.bus))
        } else {
            Stroke::new(1.7_f32, to_color32(tc.wire))
        };
        painter.line_segment([p1, p2], stroke);
    }

    // KiCad 10 Automatic Wire Hop-Over Crossing Bridges
    if state.show_hop_overs {
        for (_, pt) in active_sch.compute_wire_hop_overs() {
            let c = world_to_screen(pt, &cam, rect);
            let r = (0.65 * cam.zoom_px_per_mm).clamp(3.5, 9.0);
            painter.circle_filled(c, r * 0.9, to_color32(tc.panel));
            let arc_pts: Vec<Pos2> = (0..=10)
                .map(|i| {
                    let a = std::f32::consts::PI * (i as f32 / 10.0);
                    Pos2::new(c.x - r * a.cos(), c.y - r * a.sin())
                })
                .collect();
            painter.add(Shape::line(arc_pts, Stroke::new(1.8_f32, to_color32(tc.wire))));
        }
    }

    // Junctions, No-Connects, Labels
    for j in &active_sch.junctions {
        painter.circle_filled(
            world_to_screen(j.at, &cam, rect),
            (0.45 * cam.zoom_px_per_mm).clamp(2.5, 5.5),
            to_color32(tc.wire),
        );
    }
    for nc in &active_sch.no_connects {
        let c = world_to_screen(nc.at, &cam, rect);
        let d = 4.0;
        let st = Stroke::new(1.5_f32, to_color32(tc.error));
        painter.line_segment([c + Vec2::new(-d, -d), c + Vec2::new(d, d)], st);
        painter.line_segment([c + Vec2::new(d, -d), c + Vec2::new(-d, d)], st);
    }
    for lbl in &active_sch.labels {
        let c = world_to_screen(lbl.at, &cam, rect);
        painter.text(
            c + Vec2::new(3.0, -3.0),
            Align2::LEFT_BOTTOM,
            &lbl.text,
            FontId::monospace(11.0),
            to_color32(tc.ink),
        );
    }

    // Live interactive previews (Wire/Bus anchor or Lasso trail)
    let cursor_scr = world_to_screen(state.cursor_world, &cam, rect);
    if matches!(state.tool, ActiveTool::DrawWire | ActiveTool::DrawBus) {
        painter.circle_stroke(cursor_scr, 4.5, Stroke::new(1.4_f32, to_color32(tc.accent)));
        if let Some(anc) = state.pending_anchor {
            let p_anc = world_to_screen(anc, &cam, rect);
            let knee = Pos2::new(cursor_scr.x, p_anc.y);
            let col = if state.tool == ActiveTool::DrawBus {
                to_color32(tc.bus)
            } else {
                to_color32(tc.wire)
            };
            painter.add(Shape::line(vec![p_anc, knee, cursor_scr], Stroke::new(1.8_f32, col)));
        }
    }
    if state.tool == ActiveTool::Lasso && state.lasso_trail.len() >= 2 {
        let pts: Vec<Pos2> = state
            .lasso_trail
            .iter()
            .map(|p| world_to_screen(*p, &cam, rect))
            .collect();
        painter.add(Shape::closed_line(pts, Stroke::new(1.6_f32, to_color32(tc.accent))));
    }

    // Pointer clicks & drags (only mutate on root sheet)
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
            state.status_toast = format!("Lasso selected {} symbol(s)", state.selected_refs.len());
            state.lasso_trail.clear();
        }
        return;
    }

    if state.tool == ActiveTool::Select {
        if response.drag_started_by(egui::PointerButton::Primary) {
            if let Some(pos) = response.interact_pointer_pos() {
                let w = screen_to_world(pos, cam, rect);
                if let Some(sym) = state
                    .engine()
                    .schematic
                    .symbols
                    .iter()
                    .find(|s| s.at.dist(w) < 4.5)
                {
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
                    vec![Command::SchMoveItem {
                        uuid: drag_ref,
                        to: target,
                    }],
                ));
                state.refresh_checks();
            }
        }
    }

    if response.clicked_by(egui::PointerButton::Primary) {
        let Some(pos) = response.interact_pointer_pos() else { return };
        let w = screen_to_world(pos, cam, rect);
        let snapped = w.snap_to_grid(state.grid_step_mm.max(1.27));

        match state.tool {
            ActiveTool::Select => {
                // Check sub-sheet click first
                if let Some(idx) = state
                    .engine()
                    .schematic
                    .sheets
                    .iter()
                    .position(|sh| {
                        w.x >= sh.at.x
                            && w.x <= sh.at.x + sh.size.x
                            && w.y >= sh.at.y
                            && w.y <= sh.at.y + sh.size.y
                    })
                {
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
                        reference: reference.clone(),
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
                    vec![Command::SchAddLabel {
                        text,
                        kind,
                        at: snapped,
                        angle_deg: 0.0,
                    }],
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

/// Interactive Multi-Layer PCB Board Canvas with live routing Z0/delay telemetry, Lasso select, DRC halos, and Agent Proposal ghost preview.
pub fn draw_pcb_canvas(ui: &mut Ui, state: &mut BiruniAppState) {
    let (response, painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
    let rect = response.rect;
    let tc = state.appearance.colors();
    painter.rect_filled(rect, 0.0, to_color32(tc.ground));

    let obb = state.engine().pcb.outline_bbox();
    if !state.pcb_cam.initialized {
        fit_camera_to_bbox(&mut state.pcb_cam, obb.expand(6.0), rect);
    }
    if let Some(wpos) = handle_pan_and_zoom(ui, &response, &mut state.pcb_cam, rect) {
        state.cursor_world = wpos.snap_to_grid(state.grid_step_mm);
    }
    let cam = state.pcb_cam.clone();

    // Board plate under Edge.Cuts
    let plate_rect = Rect::from_two_pos(
        world_to_screen(obb.min, &cam, rect),
        world_to_screen(obb.max, &cam, rect),
    );
    painter.rect_filled(plate_rect, 2.0, to_color32(tc.board_plate));
    draw_grid(&painter, rect, &cam, state.grid_step_mm.max(0.5), to_color32(tc.rule));

    let pcb = &state.engine().pcb;
    let hi_net = state.selected_net.as_deref().or(state.hovered_net.as_deref());

    // 1. Filled copper zones
    for z in &pcb.zones {
        for fp in &z.filled_polygons {
            if state.hidden_layers.contains(&fp.layer) {
                continue;
            }
            let c = state
                .layer_palette
                .layer_color(&fp.layer, state.appearance)
                .with_alpha(0.24);
            let pts: Vec<Pos2> = fp
                .pts
                .iter()
                .map(|p| world_to_screen(*p, &cam, rect))
                .collect();
            if pts.len() >= 3 && pts.len() <= 64 {
                painter.add(Shape::convex_polygon(pts, to_color32(c), Stroke::NONE));
            } else if pts.len() > 64 {
                painter.add(Shape::closed_line(pts, Stroke::new(1.2_f32, to_color32(c))));
            }
        }
    }

    // 2. Copper Tracks (back to front)
    let mut cu_layers = pcb.copper_layers();
    cu_layers.reverse();
    for layer in &cu_layers {
        if state.hidden_layers.contains(layer) {
            continue;
        }
        let base_c = state.layer_palette.layer_color(layer, state.appearance);
        for t in &pcb.tracks {
            if &t.layer != layer {
                continue;
            }
            let net_name = pcb.net_name(t.net_id);
            let col = match hi_net {
                Some(hn) if hn == net_name && !hn.is_empty() => to_color32(tc.accent),
                Some(_) => to_color32(base_c.with_alpha(0.28)),
                None => to_color32(base_c),
            };
            let w_px = ((t.width as f32) * cam.zoom_px_per_mm).max(1.2);
            painter.line_segment(
                [
                    world_to_screen(t.start, &cam, rect),
                    world_to_screen(t.end, &cam, rect),
                ],
                Stroke::new(w_px, col),
            );
        }
    }

    // 3. Vias
    for v in &pcb.vias {
        let c = world_to_screen(v.at, &cam, rect);
        painter.circle_filled(
            c,
            ((v.size * 0.5) as f32 * cam.zoom_px_per_mm).max(2.0),
            to_color32(tc.pad_gold),
        );
        painter.circle_filled(
            c,
            ((v.drill * 0.5) as f32 * cam.zoom_px_per_mm).max(1.0),
            to_color32(tc.hole),
        );
    }

    // 4. Footprints & Pads
    for fp in &pcb.footprints {
        let is_sel = state.selected_refs.contains(&fp.reference);

        for g in &fp.graphics {
            if state.hidden_layers.contains(g.layer()) {
                continue;
            }
            let gcol = if is_sel {
                to_color32(tc.accent)
            } else {
                to_color32(state.layer_palette.layer_color(g.layer(), state.appearance))
            };
            match g {
                GraphicShape::Line { start, end, width, .. } => {
                    let a = fp_local_to_board(*start, fp.at, fp.rotation_deg, fp.is_back());
                    let b = fp_local_to_board(*end, fp.at, fp.rotation_deg, fp.is_back());
                    painter.line_segment(
                        [world_to_screen(a, &cam, rect), world_to_screen(b, &cam, rect)],
                        Stroke::new(((width * cam.zoom_px_per_mm as f64) as f32).max(1.0), gcol),
                    );
                }
                GraphicShape::Rect { start, end, width, .. } => {
                    let a = fp_local_to_board(*start, fp.at, fp.rotation_deg, fp.is_back());
                    let b = fp_local_to_board(*end, fp.at, fp.rotation_deg, fp.is_back());
                    painter.rect_stroke(
                        Rect::from_two_pos(
                            world_to_screen(a, &cam, rect),
                            world_to_screen(b, &cam, rect),
                        ),
                        0.0,
                        Stroke::new(((width * cam.zoom_px_per_mm as f64) as f32).max(1.0), gcol),
                        egui::StrokeKind::Inside,
                    );
                }
                GraphicShape::Circle { center, end, width, .. } => {
                    let c = fp_local_to_board(*center, fp.at, fp.rotation_deg, fp.is_back());
                    let r = center.dist(*end) as f32 * cam.zoom_px_per_mm;
                    painter.circle_stroke(
                        world_to_screen(c, &cam, rect),
                        r,
                        Stroke::new(((width * cam.zoom_px_per_mm as f64) as f32).max(1.0), gcol),
                    );
                }
                _ => {}
            }
        }

        for pad in &fp.pads {
            let ppos = fp.pad_board_pos(pad);
            let sc = world_to_screen(ppos, &cam, rect);
            let hw = ((pad.size.x * 0.5) as f32 * cam.zoom_px_per_mm).max(1.5);
            let hh = ((pad.size.y * 0.5) as f32 * cam.zoom_px_per_mm).max(1.5);
            let pcol = if is_sel
                || hi_net.is_some_and(|hn| !hn.is_empty() && hn == pad.net_name)
            {
                to_color32(tc.accent)
            } else if pad.drill.is_some() {
                to_color32(tc.pad_gold)
            } else if fp.is_back() {
                to_color32(state.layer_palette.layer_color("B.Cu", state.appearance))
            } else {
                to_color32(state.layer_palette.layer_color("F.Cu", state.appearance))
            };

            if pad.shape == PadShape::Circle {
                painter.circle_filled(sc, hw.max(hh), pcol);
            } else {
                let prect = Rect::from_center_size(sc, Vec2::new(hw * 2.0, hh * 2.0));
                let cr = CornerRadius::same((hw.min(hh) * 0.35).min(8.0) as u8);
                painter.rect_filled(prect, cr, pcol);
            }
            if let Some(d) = pad.drill {
                if d > 0.01 {
                    painter.circle_filled(
                        sc,
                        ((d * 0.5) as f32 * cam.zoom_px_per_mm).max(0.9),
                        to_color32(tc.hole),
                    );
                }
            }
        }

        if !fp.reference.is_empty() && fp.reference != "REF**" && cam.zoom_px_per_mm >= 3.2 {
            let fc = world_to_screen(fp.at, &cam, rect);
            painter.text(
                fc,
                Align2::CENTER_CENTER,
                &fp.reference,
                FontId::monospace((cam.zoom_px_per_mm * 1.1).clamp(9.0, 14.0)),
                if is_sel { to_color32(tc.accent) } else { to_color32(tc.ink) },
            );
        }

        if is_sel {
            let bb = fp.board_bbox().expand(0.6);
            let sel_r = Rect::from_two_pos(
                world_to_screen(bb.min, &cam, rect),
                world_to_screen(bb.max, &cam, rect),
            );
            painter.rect_stroke(
                sel_r,
                3.0,
                Stroke::new(2.0_f32, to_color32(tc.accent)),
                egui::StrokeKind::Outside,
            );
        }
    }

    // 5. Board graphics (Edge.Cuts, Silkscreen)
    for g in &pcb.graphics {
        if state.hidden_layers.contains(g.layer()) {
            continue;
        }
        let col = to_color32(state.layer_palette.layer_color(g.layer(), state.appearance));
        match g {
            GraphicShape::Line { start, end, width, .. } => {
                painter.line_segment(
                    [
                        world_to_screen(*start, &cam, rect),
                        world_to_screen(*end, &cam, rect),
                    ],
                    Stroke::new(((width * cam.zoom_px_per_mm as f64) as f32).max(1.5), col),
                );
            }
            GraphicShape::Rect { start, end, width, .. } => {
                painter.rect_stroke(
                    Rect::from_two_pos(
                        world_to_screen(*start, &cam, rect),
                        world_to_screen(*end, &cam, rect),
                    ),
                    0.0,
                    Stroke::new(((width * cam.zoom_px_per_mm as f64) as f32).max(1.6), col),
                    egui::StrokeKind::Inside,
                );
            }
            GraphicShape::Poly { pts, width, .. } => {
                let spts: Vec<Pos2> = pts.iter().map(|p| world_to_screen(*p, &cam, rect)).collect();
                painter.add(Shape::closed_line(
                    spts,
                    Stroke::new(((width * cam.zoom_px_per_mm as f64) as f32).max(1.4), col),
                ));
            }
            GraphicShape::Text { text, at, .. } => {
                painter.text(
                    world_to_screen(*at, &cam, rect),
                    Align2::LEFT_CENTER,
                    text,
                    FontId::monospace(10.5),
                    col,
                );
            }
            _ => {}
        }
    }

    // 6. Ratsnest airwires
    if state.show_ratsnest {
        let air_col = to_color32(tc.accent.with_alpha(0.62));
        for aw in pcb.compute_ratsnest() {
            painter.line_segment(
                [
                    world_to_screen(aw.from, &cam, rect),
                    world_to_screen(aw.to, &cam, rect),
                ],
                Stroke::new(1.1_f32, air_col),
            );
        }
    }

    // 7. DRC Violation markers
    for v in &state.drc_report.violations {
        let c = world_to_screen(v.at, &cam, rect);
        painter.circle_filled(c, 7.0, to_color32(tc.error.with_alpha(0.28)));
        painter.circle_stroke(c, 7.0, Stroke::new(1.6_f32, to_color32(tc.error)));
    }

    // 8. Pending Agent Proposal Ghost Overlay (Kelvin Review Mode)
    for prop in &state.engine().proposals {
        for cmd in &prop.transaction.commands {
            if let Command::PcbAddTrackBatch { tracks, .. } = cmd {
                for t in tracks {
                    painter.line_segment(
                        [
                            world_to_screen(t.start, &cam, rect),
                            world_to_screen(t.end, &cam, rect),
                        ],
                        Stroke::new(
                            ((t.width as f32) * cam.zoom_px_per_mm).max(2.0),
                            to_color32(tc.accent.with_alpha(0.75)),
                        ),
                    );
                }
            } else if let Command::PcbSetFootprintDnp { reference, .. } = cmd {
                if let Some(fp) = pcb.footprints.iter().find(|f| &f.reference == reference) {
                    let bb = fp.board_bbox().expand(1.2);
                    painter.rect_stroke(
                        Rect::from_two_pos(
                            world_to_screen(bb.min, &cam, rect),
                            world_to_screen(bb.max, &cam, rect),
                        ),
                        4.0,
                        Stroke::new(2.5_f32, to_color32(tc.warning)),
                        egui::StrokeKind::Outside,
                    );
                }
            }
        }
    }

    // 9. Interactive 45° Route Preview + Live Length / Width / Z0 (Ω) / Delay (ps) HUD beside cursor!
    if state.tool == ActiveTool::RouteTrack {
        let cur_scr = world_to_screen(state.cursor_world, &cam, rect);
        painter.circle_stroke(cur_scr, 5.0, Stroke::new(1.5_f32, to_color32(tc.accent)));
        if let Some(anc) = state.pending_anchor {
            let net_id = state
                .selected_net
                .as_deref()
                .and_then(|nn| pcb.nets.iter().find(|n| n.name == nn).map(|n| n.id))
                .unwrap_or(0);
            let prev = preview_interactive_route(
                pcb,
                anc,
                state.cursor_world,
                &state.active_pcb_layer,
                state.route_width_mm,
                net_id,
                state.route_posture_straight,
            );
            let prev_col = if prev.clearance_ok {
                to_color32(tc.accent)
            } else {
                to_color32(tc.error)
            };
            let w_px = ((state.route_width_mm as f32) * cam.zoom_px_per_mm).max(2.0);
            for s in &prev.segments {
                painter.line_segment(
                    [
                        world_to_screen(s.start, &cam, rect),
                        world_to_screen(s.end, &cam, rect),
                    ],
                    Stroke::new(w_px, prev_col),
                );
            }

            let hud_text = format!(
                "{:.2} mm · W {:.2} mm · Net {:.2} mm · {:.1} Ω · {:.1} ps",
                prev.segment_length_mm,
                state.route_width_mm,
                prev.total_net_length_mm,
                prev.impedance_ohm,
                prev.propagation_delay_ps
            );
            let hud_rect = Rect::from_min_size(cur_scr + Vec2::new(14.0, -30.0), Vec2::new(330.0, 24.0));
            painter.rect_filled(hud_rect, 6.0, to_color32(tc.overlay));
            painter.rect_stroke(
                hud_rect,
                6.0,
                Stroke::new(1.0_f32, prev_col),
                egui::StrokeKind::Inside,
            );
            painter.text(
                hud_rect.left_center() + Vec2::new(8.0, 0.0),
                Align2::LEFT_CENTER,
                hud_text,
                FontId::monospace(11.0),
                to_color32(tc.ink),
            );
        }
    } else if state.tool == ActiveTool::Lasso && state.lasso_trail.len() >= 2 {
        let pts: Vec<Pos2> = state
            .lasso_trail
            .iter()
            .map(|p| world_to_screen(*p, &cam, rect))
            .collect();
        painter.add(Shape::closed_line(pts, Stroke::new(1.6_f32, to_color32(tc.accent))));
    } else if state.tool == ActiveTool::DrawZone && !state.zone_draft_pts.is_empty() {
        let mut pts: Vec<Pos2> = state
            .zone_draft_pts
            .iter()
            .map(|p| world_to_screen(*p, &cam, rect))
            .collect();
        pts.push(world_to_screen(state.cursor_world, &cam, rect));
        painter.add(Shape::closed_line(pts, Stroke::new(1.6_f32, to_color32(tc.accent))));
    }

    handle_pcb_interactions(&response, state, &cam, rect);
}

fn handle_pcb_interactions(
    response: &egui::Response,
    state: &mut BiruniAppState,
    cam: &Camera2D,
    rect: Rect,
) {
    // Hover net highlight
    if let Some(hp) = response.hover_pos() {
        let w = screen_to_world(hp, cam, rect);
        state.hovered_net = None;
        'outer: for fp in &state.engine().pcb.footprints {
            for pad in &fp.pads {
                if !pad.net_name.is_empty() && fp.pad_board_pos(pad).dist(w) <= pad.size.x.max(pad.size.y) * 0.6 {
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
            state.status_toast = format!("Lasso selected {} footprint(s)", state.selected_refs.len());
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
                    .find(|f| f.board_bbox().contains(w))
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
                    vec![Command::PcbMoveFootprint {
                        reference: drag_ref,
                        to: target,
                    }],
                ));
                state.refresh_checks();
            }
        }
    }

    if response.clicked_by(egui::PointerButton::Primary) {
        let Some(pos) = response.interact_pointer_pos() else { return };
        let w = screen_to_world(pos, cam, rect);
        let snapped = w.snap_to_grid(state.grid_step_mm);

        match state.tool {
            ActiveTool::Select => {
                if let Some(fp) = state
                    .engine()
                    .pcb
                    .footprints
                    .iter()
                    .filter(|f| f.board_bbox().contains(w))
                    .min_by(|a, b| a.at.dist(w).partial_cmp(&b.at.dist(w)).unwrap())
                {
                    let r = fp.reference.clone();
                    state.select_and_cross_probe(&r, true);
                } else {
                    state.selected_refs.clear();
                }
                state.selected_net = state.hovered_net.clone();
            }
            ActiveTool::RouteTrack => {
                if let Some(anc) = state.pending_anchor.take() {
                    let net_name = state.selected_net.clone().unwrap_or_default();
                    let net_id = state
                        .engine()
                        .pcb
                        .nets
                        .iter()
                        .find(|n| n.name == net_name)
                        .map(|n| n.id)
                        .unwrap_or(0);
                    let prev = preview_interactive_route(
                        &state.engine().pcb,
                        anc,
                        snapped,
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
                    state.pending_anchor = Some(snapped);
                } else {
                    // Pick pad center and net if starting on a pad
                    let mut anchor = snapped;
                    let mut picked_net: Option<String> = None;
                    for fp in &state.engine().pcb.footprints {
                        for pad in &fp.pads {
                            let ppos = fp.pad_board_pos(pad);
                            if ppos.dist(w) <= pad.size.x.max(pad.size.y) * 0.7 {
                                anchor = ppos;
                                if !pad.net_name.is_empty() {
                                    picked_net = Some(pad.net_name.clone());
                                }
                            }
                        }
                    }
                    if let Some(nn) = picked_net {
                        state.selected_net = Some(nn);
                    }
                    state.pending_anchor = Some(anchor);
                }
            }
            ActiveTool::RouteDiffPair => {
                if let Some(anc) = state.pending_anchor.take() {
                    let layer = state.active_pcb_layer.clone();
                    let width = state.route_width_mm;
                    let np = state.engine_mut().pcb.find_or_create_net("DIFF_P");
                    let nn = state.engine_mut().pcb.find_or_create_net("DIFF_N");
                    let dp = route_differential_pair(
                        &state.engine().pcb,
                        anc,
                        snapped,
                        &layer,
                        width,
                        0.2,
                        np,
                        nn,
                    );
                    let msg = format!(
                        "Routed differential pair (Zdiff {:.1} Ω, skew {:.2} ps)",
                        dp.diff_impedance_ohm, dp.skew_ps
                    );
                    let _ = state.engine_mut().apply(Transaction::human(
                        "Route differential pair",
                        vec![Command::PcbAddTrackBatch {
                            tracks: dp.tracks,
                            replace_net_ids: Vec::new(),
                        }],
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
                                out.net_name,
                                out.original_length_mm,
                                out.original_delay_ps,
                                out.final_length_mm,
                                out.final_delay_ps
                            );
                            let _ = state.engine_mut().apply(Transaction::human(
                                format!("Time-domain tune {}", net_name),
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
                    state.status_toast = "Click a pad or select a routed net to tune its length/delay".into();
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

/// Interactive 3D Studio Orbit Canvas (drag to orbit yaw/pitch, scroll to zoom, renders FR4 + Solder Mask + Copper + 3D Component Packages).
pub fn draw_studio_3d_canvas(ui: &mut Ui, state: &mut BiruniAppState) {
    let (response, painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
    let rect = response.rect;
    let tc = state.appearance.colors();
    painter.rect_filled(rect, 0.0, to_color32(tc.ground));

    if response.dragged_by(egui::PointerButton::Primary)
        || response.dragged_by(egui::PointerButton::Middle)
        || response.dragged_by(egui::PointerButton::Secondary)
    {
        let d = response.drag_delta();
        state.cam_3d_yaw += d.x as f64 * 0.45;
        state.cam_3d_pitch = (state.cam_3d_pitch - d.y as f64 * 0.45).clamp(-85.0, 85.0);
    }
    if response.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll.abs() > 0.1 {
            state.cam_3d_zoom = (state.cam_3d_zoom * (scroll as f64 * 0.002).exp()).clamp(0.3, 6.0);
        }
    }

    let pcb = &state.engine().pcb;
    let bb = pcb.outline_bbox();
    let center_xy = bb.center();
    let span = bb.width().max(bb.height()).max(20.0);
    let scale = (rect.width().min(rect.height()) as f64 * 0.66 * state.cam_3d_zoom) / span;
    let scr_c = rect.center();

    let (sy, cy) = state.cam_3d_yaw.to_radians().sin_cos();
    let (sp, cp) = state.cam_3d_pitch.to_radians().sin_cos();

    let project = |x: f64, y: f64, z: f64| -> (Pos2, f64) {
        let dx = x - center_xy.x;
        let dy = y - center_xy.y;
        let rx = dx * cy - dy * sy;
        let ry = dx * sy + dy * cy;
        let sx = scr_c.x + (rx * scale) as f32;
        let sy_scr = scr_c.y + ((ry * cp - z * sp) * scale) as f32;
        let depth = ry * sp + z * cp;
        (Pos2::new(sx, sy_scr), depth)
    };

    let mask_rgb = match pcb.stackup.solder_mask_color.to_ascii_lowercase().as_str() {
        s if s.contains("black") => [34, 37, 40],
        s if s.contains("blue") => [28, 76, 142],
        s if s.contains("red") => [154, 36, 38],
        s if s.contains("purple") => [78, 38, 122],
        s if s.contains("white") => [230, 228, 222],
        _ => [28, 104, 64],
    };
    let mask_col = Color32::from_rgb(mask_rgb[0], mask_rgb[1], mask_rgb[2]);
    let fr4_col = Color32::from_rgb(168, 142, 82);

    paint_3d_box(
        &painter,
        &project,
        [bb.min.x, bb.min.y, 0.0],
        [bb.max.x, bb.max.y, pcb.thickness_mm],
        mask_col,
        fr4_col,
    );

    let z_top = pcb.thickness_mm + 0.04;
    let trace_col = Color32::from_rgb(
        (mask_rgb[0] as u16 + 38).min(255) as u8,
        (mask_rgb[1] as u16 + 42).min(255) as u8,
        (mask_rgb[2] as u16 + 32).min(255) as u8,
    );
    for t in &pcb.tracks {
        if t.layer == "F.Cu" {
            let (p1, _) = project(t.start.x, t.start.y, z_top);
            let (p2, _) = project(t.end.x, t.end.y, z_top);
            painter.line_segment(
                [p1, p2],
                Stroke::new(((t.width * scale) as f32).max(1.0), trace_col),
            );
        }
    }

    let gold = to_color32(tc.pad_gold);
    for fp in &pcb.footprints {
        if fp.is_back() {
            continue;
        }
        for pad in &fp.pads {
            let pos = fp.pad_board_pos(pad);
            let hx = pad.size.x * 0.5;
            let hy = pad.size.y * 0.5;
            let pts = vec![
                project(pos.x - hx, pos.y - hy, z_top).0,
                project(pos.x + hx, pos.y - hy, z_top).0,
                project(pos.x + hx, pos.y + hy, z_top).0,
                project(pos.x - hx, pos.y + hy, z_top).0,
            ];
            painter.add(Shape::convex_polygon(pts, gold, Stroke::NONE));
            if let Some(d) = pad.drill {
                if d > 0.05 {
                    let (c, _) = project(pos.x, pos.y, z_top);
                    painter.circle_filled(c, ((d * 0.45 * scale) as f32).max(1.0), Color32::from_rgb(20, 20, 20));
                }
            }
        }
    }

    let mut bodies = Vec::new();
    for fp in &pcb.footprints {
        if fp.dnp || fp.is_back() || fp.reference.starts_with("LOGO") {
            continue;
        }
        let fbb = fp.board_bbox().expand(-0.2);
        if !fbb.is_valid() || fbb.width() < 0.3 || fbb.height() < 0.3 {
            continue;
        }
        let h = estimate_package_height(&fp.reference, &fp.lib_id);
        if h <= 0.01 {
            continue;
        }
        let (_, depth) = project(fbb.center().x, fbb.center().y, pcb.thickness_mm + h * 0.5);
        let is_sel = state.selected_refs.contains(&fp.reference);
        let top_c = if is_sel {
            to_color32(tc.accent)
        } else if fp.reference.starts_with('U') || fp.reference.starts_with('Q') {
            Color32::from_rgb(44, 46, 52)
        } else if fp.reference.starts_with('D') {
            Color32::from_rgb(198, 56, 48)
        } else if fp.reference.starts_with('C') {
            Color32::from_rgb(172, 132, 86)
        } else if fp.reference.starts_with('J') || fp.reference.starts_with('P') {
            Color32::from_rgb(66, 74, 86)
        } else {
            Color32::from_rgb(54, 58, 64)
        };
        let side_c = Color32::from_rgb(
            (top_c.r() as f32 * 0.72) as u8,
            (top_c.g() as f32 * 0.72) as u8,
            (top_c.b() as f32 * 0.72) as u8,
        );
        bodies.push((
            depth,
            [fbb.min.x, fbb.min.y, pcb.thickness_mm + 0.05],
            [fbb.max.x, fbb.max.y, pcb.thickness_mm + h],
            top_c,
            side_c,
            fp.reference.clone(),
        ));
    }
    bodies.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

    for (_, min_p, max_p, top_c, side_c, r) in bodies {
        paint_3d_box(&painter, &project, min_p, max_p, top_c, side_c);
        let (lbl_pos, _) = project(
            0.5 * (min_p[0] + max_p[0]),
            0.5 * (min_p[1] + max_p[1]),
            max_p[2] + 0.1,
        );
        painter.text(
            lbl_pos,
            Align2::CENTER_CENTER,
            r,
            FontId::monospace(9.5),
            Color32::from_rgb(236, 234, 228),
        );
    }

    painter.text(
        rect.left_bottom() + Vec2::new(14.0, -14.0),
        Align2::LEFT_BOTTOM,
        format!(
            "3D Studio · Drag to orbit (Yaw {:.0}°, Pitch {:.0}°) · Scroll to zoom ({:.0}%)",
            state.cam_3d_yaw,
            state.cam_3d_pitch,
            state.cam_3d_zoom * 100.0
        ),
        FontId::proportional(11.5),
        to_color32(tc.ink_muted),
    );
}

fn paint_3d_box(
    painter: &Painter,
    project: &impl Fn(f64, f64, f64) -> (Pos2, f64),
    min_p: [f64; 3],
    max_p: [f64; 3],
    top_col: Color32,
    side_col: Color32,
) {
    let [x0, y0, z0] = min_p;
    let [x1, y1, z1] = max_p;
    let b00 = project(x0, y0, z0);
    let b10 = project(x1, y0, z0);
    let b11 = project(x1, y1, z0);
    let b01 = project(x0, y1, z0);
    let t00 = project(x0, y0, z1);
    let t10 = project(x1, y0, z1);
    let t11 = project(x1, y1, z1);
    let t01 = project(x0, y1, z1);

    let mut faces = [
        (vec![b00.0, b10.0, t10.0, t00.0], (b00.1 + t10.1) * 0.5),
        (vec![b10.0, b11.0, t11.0, t10.0], (b10.1 + t11.1) * 0.5),
        (vec![b11.0, b01.0, t01.0, t11.0], (b11.1 + t01.1) * 0.5),
        (vec![b01.0, b00.0, t00.0, t01.0], (b01.1 + t00.1) * 0.5),
    ];
    faces.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    let edge_stroke = Stroke::new(0.8_f32, Color32::from_rgba_unmultiplied(0, 0, 0, 45));
    for (pts, _) in faces {
        painter.add(Shape::convex_polygon(pts, side_col, edge_stroke));
    }
    painter.add(Shape::convex_polygon(
        vec![t00.0, t10.0, t11.0, t01.0],
        top_col,
        edge_stroke,
    ));
}

/// Interactive Gerber X2 Layer Inspector Canvas (View 5).
pub fn draw_gerber_canvas(ui: &mut Ui, state: &mut BiruniAppState) {
    if state.cached_gerbers.is_empty() {
        state.refresh_gerbers();
    }
    let (response, painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
    let rect = response.rect;
    let tc = state.appearance.colors();
    painter.rect_filled(rect, 0.0, to_color32(tc.ground));

    let Some(doc) = state.cached_gerbers.get(&state.active_gerber_layer).cloned() else {
        return;
    };
    if !state.gerber_cam.initialized && doc.bbox.is_valid() {
        fit_camera_to_bbox(&mut state.gerber_cam, doc.bbox.expand(5.0), rect);
    }
    handle_pan_and_zoom(ui, &response, &mut state.gerber_cam, rect);
    let cam = state.gerber_cam.clone();

    let col = to_color32(state.layer_palette.layer_color(&state.active_gerber_layer, state.appearance));
    for prim in &doc.primitives {
        match prim {
            GerberPrimitive::Region { pts } => {
                let spts: Vec<Pos2> = pts.iter().map(|p| world_to_screen(*p, &cam, rect)).collect();
                if spts.len() >= 3 && spts.len() <= 64 {
                    painter.add(Shape::convex_polygon(
                        spts,
                        col.gamma_multiply(0.35),
                        Stroke::NONE,
                    ));
                } else if spts.len() > 64 {
                    painter.add(Shape::closed_line(spts, Stroke::new(1.2_f32, col)));
                }
            }
            GerberPrimitive::Draw { start, end, width } => {
                painter.line_segment(
                    [
                        world_to_screen(*start, &cam, rect),
                        world_to_screen(*end, &cam, rect),
                    ],
                    Stroke::new(((width * cam.zoom_px_per_mm as f64) as f32).max(1.2), col),
                );
            }
            GerberPrimitive::Flash { at, aperture } => {
                let c = world_to_screen(*at, &cam, rect);
                match doc.apertures.get(aperture) {
                    Some(GerberAperture::Circle { diameter }) => {
                        painter.circle_filled(
                            c,
                            ((*diameter * 0.5) as f32 * cam.zoom_px_per_mm).max(1.5),
                            col,
                        );
                    }
                    Some(GerberAperture::Rect { width, height })
                    | Some(GerberAperture::Oval { width, height }) => {
                        let w = (*width as f32 * cam.zoom_px_per_mm).max(2.0);
                        let h = (*height as f32 * cam.zoom_px_per_mm).max(2.0);
                        painter.rect_filled(Rect::from_center_size(c, Vec2::new(w, h)), 2.0, col);
                    }
                    None => {
                        painter.circle_filled(c, 2.5, col);
                    }
                }
            }
        }
    }
}
