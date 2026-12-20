pub mod stroke_font;
pub mod theme;

use biruni_checks::CheckViolation;
use biruni_engine::Engine;
use biruni_engine::geom::{BBox, V2, fp_local_to_board};
use biruni_engine::pcb::{GraphicShape, PadShape};
use biruni_engine::sym::{FillType, SymbolGraphic};
use biruni_fab::{GerberAperture, GerberDocument, GerberPrimitive, estimate_package_height};
use std::path::Path;
use tiny_skia::{
    FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Rect, Stroke, Transform,
};

pub use theme::{Appearance, LayerPalette, Rgba, ThemeColors, oklch, oklcha};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderTargetKind {
    Schematic,
    Board,
    Studio3D,
    Gerber,
}

#[derive(Debug, Clone)]
pub struct RenderOptions {
    pub width_px: u32,
    pub height_px: u32,
    pub appearance: Appearance,
    pub palette: LayerPalette,
    pub highlight_ref: Option<String>,
    pub highlight_net: Option<String>,
    pub show_ratsnest: bool,
    pub camera_yaw_deg: f64,
    pub camera_pitch_deg: f64,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            width_px: 1440,
            height_px: 900,
            appearance: Appearance::Porcelain,
            palette: LayerPalette::Biruni,
            highlight_ref: None,
            highlight_net: None,
            show_ratsnest: true,
            camera_yaw_deg: -34.0,
            camera_pitch_deg: 52.0,
        }
    }
}

struct ViewMapper {
    offset_x: f32,
    offset_y: f32,
    scale: f32,
}

impl ViewMapper {
    fn fit(bbox: BBox, w: u32, h: u32, pad_px: f32) -> Self {
        let bw = bbox.width().max(10.0) as f32;
        let bh = bbox.height().max(10.0) as f32;
        let avail_w = (w as f32 - 2.0 * pad_px).max(32.0);
        let avail_h = (h as f32 - 2.0 * pad_px).max(32.0);
        let scale = (avail_w / bw).min(avail_h / bh);
        let cx = bbox.center().x as f32;
        let cy = bbox.center().y as f32;
        Self {
            offset_x: (w as f32 * 0.5) - cx * scale,
            offset_y: (h as f32 * 0.5) - cy * scale,
            scale,
        }
    }

    fn pt(&self, p: V2) -> (f32, f32) {
        (
            self.offset_x + p.x as f32 * self.scale,
            self.offset_y + p.y as f32 * self.scale,
        )
    }

    fn len(&self, mm: f64) -> f32 {
        (mm as f32 * self.scale).max(1.0)
    }
}

fn skia_paint(c: Rgba) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8(c.0[0], c.0[1], c.0[2], c.0[3]);
    p.anti_alias = true;
    p
}

fn draw_line(pix: &mut Pixmap, a: (f32, f32), b: (f32, f32), width: f32, color: Rgba) {
    let mut pb = PathBuilder::new();
    pb.move_to(a.0, a.1);
    pb.line_to(b.0, b.1);
    if let Some(path) = pb.finish() {
        let stroke = Stroke {
            width: width.max(1.0),
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        pix.stroke_path(&path, &skia_paint(color), &stroke, Transform::identity(), None);
    }
}

fn fill_poly(pix: &mut Pixmap, pts: &[(f32, f32)], color: Rgba) {
    if pts.len() < 3 {
        return;
    }
    let mut pb = PathBuilder::new();
    pb.move_to(pts[0].0, pts[0].1);
    for &(x, y) in pts.iter().skip(1) {
        pb.line_to(x, y);
    }
    pb.close();
    if let Some(path) = pb.finish() {
        pix.fill_path(
            &path,
            &skia_paint(color),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

fn stroke_poly(pix: &mut Pixmap, pts: &[(f32, f32)], closed: bool, width: f32, color: Rgba) {
    if pts.len() < 2 {
        return;
    }
    let mut pb = PathBuilder::new();
    pb.move_to(pts[0].0, pts[0].1);
    for &(x, y) in pts.iter().skip(1) {
        pb.line_to(x, y);
    }
    if closed {
        pb.close();
    }
    if let Some(path) = pb.finish() {
        let stroke = Stroke {
            width: width.max(1.0),
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        pix.stroke_path(&path, &skia_paint(color), &stroke, Transform::identity(), None);
    }
}

fn fill_circle(pix: &mut Pixmap, center: (f32, f32), radius: f32, color: Rgba) {
    if let Some(path) = PathBuilder::from_circle(center.0, center.1, radius.max(0.8)) {
        pix.fill_path(
            &path,
            &skia_paint(color),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

fn draw_vector_text(pix: &mut Pixmap, text: &str, x: f32, y: f32, height_px: f32, color: Rgba) {
    let h = height_px.clamp(6.0, 48.0);
    let w = h * 0.68;
    let adv = w * 1.22;
    let stroke_w = (h * 0.13).clamp(1.0, 3.0);
    for (idx, ch) in text.chars().take(48).enumerate() {
        let gx = x + idx as f32 * adv;
        for &(a, b) in stroke_font::glyph_strokes(ch) {
            draw_line(
                pix,
                (gx + a[0] * w, y + a[1] * h),
                (gx + b[0] * w, y + b[1] * h),
                stroke_w,
                color,
            );
        }
    }
}

/// Renders the PCB Board view to an anti-aliased `Pixmap` (used by `--snap`, CLI `pcb render`, and MCP `render`).
pub fn render_pcb_pixmap(
    engine: &Engine,
    violations: &[CheckViolation],
    opts: &RenderOptions,
) -> Result<Pixmap, String> {
    let mut pix = Pixmap::new(opts.width_px.max(64), opts.height_px.max(64))
        .ok_or_else(|| "Failed to allocate render pixmap".to_string())?;
    let colors = opts.appearance.colors();
    pix.fill(tiny_skia::Color::from_rgba8(
        colors.ground.0[0],
        colors.ground.0[1],
        colors.ground.0[2],
        255,
    ));

    let pcb = &engine.pcb;
    let bb = pcb.outline_bbox().expand(3.0);
    let vm = ViewMapper::fit(bb, opts.width_px, opts.height_px, 48.0);

    // Architectural Porcelain board plate under Edge.Cuts
    let obb = pcb.outline_bbox();
    if obb.is_valid() {
        let (x0, y0) = vm.pt(obb.min);
        let (x1, y1) = vm.pt(obb.max);
        if let Some(rect) = Rect::from_ltrb(x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)) {
            pix.fill_rect(rect, &skia_paint(colors.board_plate), Transform::identity(), None);
        }
    }

    // 1. Filled copper zones
    for z in &pcb.zones {
        for fp in &z.filled_polygons {
            let col = opts
                .palette
                .layer_color(&fp.layer, opts.appearance)
                .with_alpha(0.24);
            let pts: Vec<(f32, f32)> = fp.pts.iter().map(|&p| vm.pt(p)).collect();
            fill_poly(&mut pix, &pts, col);
        }
    }

    // 2. Bottom & inner copper tracks, then Top copper tracks
    let mut ordered_layers = pcb.copper_layers();
    ordered_layers.reverse();
    for layer in &ordered_layers {
        let base_col = opts.palette.layer_color(layer, opts.appearance);
        for t in &pcb.tracks {
            if &t.layer != layer {
                continue;
            }
            let net_name = pcb.net_name(t.net_id);
            let col = match &opts.highlight_net {
                Some(hn) if hn == net_name => colors.accent,
                Some(_) => base_col.with_alpha(0.28),
                None => base_col,
            };
            draw_line(&mut pix, vm.pt(t.start), vm.pt(t.end), vm.len(t.width), col);
        }
    }

    // 3. Vias
    for v in &pcb.vias {
        let c = vm.pt(v.at);
        fill_circle(&mut pix, c, vm.len(v.size * 0.5), colors.pad_gold);
        fill_circle(&mut pix, c, vm.len(v.drill * 0.5), colors.hole);
    }

    // 4. Footprints (pads, silkscreen, courtyards, reference designators)
    for fp in &pcb.footprints {
        let is_hi = opts
            .highlight_ref
            .as_deref()
            .is_some_and(|hr| hr.eq_ignore_ascii_case(&fp.reference));

        for g in &fp.graphics {
            if g.layer().contains("Silk") || g.layer() == "Edge.Cuts" {
                let gcol = if is_hi {
                    colors.accent
                } else {
                    opts.palette.layer_color(g.layer(), opts.appearance)
                };
                match g {
                    GraphicShape::Line { start, end, width, .. } => {
                        let a = fp_local_to_board(*start, fp.at, fp.rotation_deg, fp.is_back());
                        let b = fp_local_to_board(*end, fp.at, fp.rotation_deg, fp.is_back());
                        draw_line(&mut pix, vm.pt(a), vm.pt(b), vm.len(*width), gcol);
                    }
                    GraphicShape::Rect { start, end, width, .. } => {
                        let p1 = fp_local_to_board(*start, fp.at, fp.rotation_deg, fp.is_back());
                        let p3 = fp_local_to_board(*end, fp.at, fp.rotation_deg, fp.is_back());
                        let pts = [
                            vm.pt(p1),
                            vm.pt(V2::new(p3.x, p1.y)),
                            vm.pt(p3),
                            vm.pt(V2::new(p1.x, p3.y)),
                        ];
                        stroke_poly(&mut pix, &pts, true, vm.len(*width), gcol);
                    }
                    GraphicShape::Circle { center, end, width, .. } => {
                        let c = fp_local_to_board(*center, fp.at, fp.rotation_deg, fp.is_back());
                        let r = vm.len(center.dist(*end));
                        if let Some(path) = PathBuilder::from_circle(vm.pt(c).0, vm.pt(c).1, r) {
                            let st = Stroke { width: vm.len(*width), ..Stroke::default() };
                            pix.stroke_path(&path, &skia_paint(gcol), &st, Transform::identity(), None);
                        }
                    }
                    _ => {}
                }
            }
        }

        for pad in &fp.pads {
            let ppos = fp.pad_board_pos(pad);
            let center = vm.pt(ppos);
            let hw = vm.len(pad.size.x * 0.5);
            let hh = vm.len(pad.size.y * 0.5);
            let pcol = if is_hi
                || opts
                    .highlight_net
                    .as_deref()
                    .is_some_and(|hn| hn == pad.net_name)
            {
                colors.accent
            } else if pad.drill.is_some() {
                colors.pad_gold
            } else if fp.is_back() {
                opts.palette.layer_color("B.Cu", opts.appearance)
            } else {
                opts.palette.layer_color("F.Cu", opts.appearance)
            };

            if pad.shape == PadShape::Circle {
                fill_circle(&mut pix, center, hw.max(hh), pcol);
            } else if let Some(rect) =
                Rect::from_ltrb(center.0 - hw, center.1 - hh, center.0 + hw, center.1 + hh)
            {
                pix.fill_rect(rect, &skia_paint(pcol), Transform::identity(), None);
            }
            if let Some(d) = pad.drill {
                if d > 0.01 {
                    fill_circle(&mut pix, center, vm.len(d * 0.5), colors.hole);
                }
            }
        }

        if !fp.reference.is_empty() && fp.reference != "REF**" {
            let (rx, ry) = vm.pt(fp.at);
            draw_vector_text(
                &mut pix,
                &fp.reference,
                rx - 8.0,
                ry - 5.0,
                (vm.scale * 1.1).clamp(8.0, 15.0),
                if is_hi { colors.accent } else { colors.ink },
            );
        }

        if is_hi {
            let fbb = fp.board_bbox().expand(0.8);
            let (x0, y0) = vm.pt(fbb.min);
            let (x1, y1) = vm.pt(fbb.max);
            stroke_poly(
                &mut pix,
                &[(x0, y0), (x1, y0), (x1, y1), (x0, y1)],
                true,
                2.4,
                colors.accent,
            );
        }
    }

    // 5. Board graphics (Edge.Cuts, Silk, etc.)
    for g in &pcb.graphics {
        let col = opts.palette.layer_color(g.layer(), opts.appearance);
        match g {
            GraphicShape::Line { start, end, width, .. } => {
                draw_line(&mut pix, vm.pt(*start), vm.pt(*end), vm.len(*width).max(1.5), col);
            }
            GraphicShape::Rect { start, end, width, .. } => {
                let (x0, y0) = vm.pt(*start);
                let (x1, y1) = vm.pt(*end);
                stroke_poly(
                    &mut pix,
                    &[(x0, y0), (x1, y0), (x1, y1), (x0, y1)],
                    true,
                    vm.len(*width).max(1.6),
                    col,
                );
            }
            GraphicShape::Poly { pts, width, .. } => {
                let spts: Vec<(f32, f32)> = pts.iter().map(|&p| vm.pt(p)).collect();
                stroke_poly(&mut pix, &spts, true, vm.len(*width), col);
            }
            _ => {}
        }
    }

    // 6. Ratsnest airwires
    if opts.show_ratsnest {
        for aw in pcb.compute_ratsnest() {
            draw_line(
                &mut pix,
                vm.pt(aw.from),
                vm.pt(aw.to),
                1.1,
                colors.accent.with_alpha(0.65),
            );
        }
    }

    // 7. DRC Violation markers
    for v in violations {
        let c = vm.pt(v.at);
        fill_circle(&mut pix, c, 6.5, colors.error.with_alpha(0.35));
        draw_line(&mut pix, (c.0 - 4.0, c.1 - 4.0), (c.0 + 4.0, c.1 + 4.0), 1.8, colors.error);
        draw_line(&mut pix, (c.0 + 4.0, c.1 - 4.0), (c.0 - 4.0, c.1 + 4.0), 1.8, colors.error);
    }

    draw_vector_text(
        &mut pix,
        &format!("BIRUNICAD  PCB  {}", engine.project.name),
        18.0,
        16.0,
        12.0,
        colors.ink_muted,
    );

    Ok(pix)
}

/// Renders the Schematic sheet (including KiCad 10 wire hop-overs, symbols, labels, and hierarchy sheets) to a `Pixmap`.
pub fn render_schematic_pixmap(engine: &Engine, opts: &RenderOptions) -> Result<Pixmap, String> {
    let mut pix = Pixmap::new(opts.width_px.max(64), opts.height_px.max(64))
        .ok_or_else(|| "Failed to allocate schematic pixmap".to_string())?;
    let colors = opts.appearance.colors();
    pix.fill(tiny_skia::Color::from_rgba8(
        colors.ground.0[0],
        colors.ground.0[1],
        colors.ground.0[2],
        255,
    ));

    let sch = &engine.schematic;
    let bb = sch.bounds().expand(10.0);
    let vm = ViewMapper::fit(bb, opts.width_px, opts.height_px, 44.0);

    // Sheet card plate
    let sbb = sch.bounds().expand(5.0);
    let (sx0, sy0) = vm.pt(sbb.min);
    let (sx1, sy1) = vm.pt(sbb.max);
    if let Some(rect) = Rect::from_ltrb(sx0.min(sx1), sy0.min(sy1), sx0.max(sx1), sy0.max(sy1)) {
        pix.fill_rect(rect, &skia_paint(colors.panel), Transform::identity(), None);
        stroke_poly(
            &mut pix,
            &[(sx0, sy0), (sx1, sy0), (sx1, sy1), (sx0, sy1)],
            true,
            1.2,
            colors.edge,
        );
    }

    // Hierarchical sub-sheet blocks
    for sh in &sch.sheets {
        let (x0, y0) = vm.pt(sh.at);
        let (x1, y1) = vm.pt(sh.at + sh.size);
        fill_poly(
            &mut pix,
            &[(x0, y0), (x1, y0), (x1, y1), (x0, y1)],
            colors.accent_wash,
        );
        stroke_poly(
            &mut pix,
            &[(x0, y0), (x1, y0), (x1, y1), (x0, y1)],
            true,
            1.8,
            colors.accent,
        );
        draw_vector_text(&mut pix, &sh.name, x0 + 6.0, y0 - 14.0, 11.0, colors.ink);
        for pin in &sh.pins {
            let p = vm.pt(pin.at);
            fill_circle(&mut pix, p, 3.0, colors.accent);
            draw_vector_text(&mut pix, &pin.name, p.0 + 6.0, p.1 - 4.0, 9.0, colors.ink);
        }
    }

    // Symbols
    for sym in &sch.symbols {
        let is_hi = opts
            .highlight_ref
            .as_deref()
            .is_some_and(|hr| hr.eq_ignore_ascii_case(sym.reference()));
        let dnp = sym.effective_dnp(Some(&engine.project));
        let stroke_col = if is_hi {
            colors.accent
        } else if dnp {
            colors.ink_muted
        } else {
            colors.ink
        };

        if let Some(ls) = sch.resolve_lib_symbol(&sym.lib_id) {
            for g in ls.graphics_for_unit(sym.unit, sym.body_style) {
                match g {
                    SymbolGraphic::Rectangle { start, end, fill, .. } => {
                        let p1 = vm.pt(sym.pin_sheet_pos(*start));
                        let p3 = vm.pt(sym.pin_sheet_pos(*end));
                        let pts = [(p1.0, p1.1), (p3.0, p1.1), (p3.0, p3.1), (p1.0, p3.1)];
                        if *fill != FillType::None {
                            fill_poly(&mut pix, &pts, colors.well);
                        }
                        stroke_poly(&mut pix, &pts, true, 1.7, stroke_col);
                    }
                    SymbolGraphic::Polyline { pts, fill, .. } => {
                        let spts: Vec<(f32, f32)> =
                            pts.iter().map(|&p| vm.pt(sym.pin_sheet_pos(p))).collect();
                        if *fill != FillType::None && spts.len() >= 3 {
                            fill_poly(&mut pix, &spts, colors.well);
                        }
                        stroke_poly(&mut pix, &spts, false, 1.7, stroke_col);
                    }
                    SymbolGraphic::Circle { center, radius, .. } => {
                        let c = vm.pt(sym.pin_sheet_pos(*center));
                        let r = vm.len(*radius);
                        if let Some(path) = PathBuilder::from_circle(c.0, c.1, r) {
                            let st = Stroke { width: 1.6, ..Stroke::default() };
                            pix.stroke_path(&path, &skia_paint(stroke_col), &st, Transform::identity(), None);
                        }
                    }
                    _ => {}
                }
            }

            for pin in ls.pins_for_unit(sym.unit, sym.body_style) {
                if pin.hidden {
                    continue;
                }
                let p_tip = sym.pin_sheet_pos(pin.at);
                let dir = V2::new(pin.angle_deg.to_radians().cos(), pin.angle_deg.to_radians().sin());
                let p_body = sym.pin_sheet_pos(pin.at + dir * pin.length);
                draw_line(&mut pix, vm.pt(p_tip), vm.pt(p_body), 1.5, stroke_col);
                fill_circle(&mut pix, vm.pt(p_tip), 2.1, colors.accent.with_alpha(0.7));
            }
        }

        if !sym.reference().starts_with('#') {
            let c = vm.pt(sym.at);
            draw_vector_text(&mut pix, sym.reference(), c.0 + 5.0, c.1 - 14.0, 10.0, stroke_col);
            let val = sym.effective_value(Some(&engine.project));
            if !val.is_empty() {
                draw_vector_text(&mut pix, val, c.0 + 5.0, c.1 + 6.0, 9.0, colors.ink_muted);
            }
        } else {
            let c = vm.pt(sym.at);
            draw_vector_text(&mut pix, sym.value(), c.0 - 8.0, c.1 - 12.0, 8.5, colors.wire);
        }
    }

    // Wires & Buses
    for w in &sch.wires {
        let col = if w.is_bus { colors.bus } else { colors.wire };
        let width = if w.is_bus { 2.8 } else { 1.6 };
        draw_line(&mut pix, vm.pt(w.start), vm.pt(w.end), width, col);
    }

    // KiCad 10 Wire Hop-Overs (semi-circular bridge over non-junction crossings)
    for (_, pt) in sch.compute_wire_hop_overs() {
        let c = vm.pt(pt);
        let r = (vm.scale * 0.65).clamp(3.5, 8.0);
        fill_circle(&mut pix, c, r * 0.9, colors.panel);
        let mut arc_pts = Vec::new();
        for k in 0..=8 {
            let ang = std::f32::consts::PI * (k as f32 / 8.0);
            arc_pts.push((c.0 - r * ang.cos(), c.1 - r * ang.sin()));
        }
        stroke_poly(&mut pix, &arc_pts, false, 1.7, colors.wire);
    }

    // Junctions & No-Connects & Labels
    for j in &sch.junctions {
        fill_circle(&mut pix, vm.pt(j.at), (vm.scale * 0.45).clamp(2.5, 5.0), colors.wire);
    }
    for nc in &sch.no_connects {
        let c = vm.pt(nc.at);
        draw_line(&mut pix, (c.0 - 3.5, c.1 - 3.5), (c.0 + 3.5, c.1 + 3.5), 1.4, colors.error);
        draw_line(&mut pix, (c.0 + 3.5, c.1 - 3.5), (c.0 - 3.5, c.1 + 3.5), 1.4, colors.error);
    }
    for lbl in &sch.labels {
        let c = vm.pt(lbl.at);
        draw_vector_text(&mut pix, &lbl.text, c.0 + 3.0, c.1 - 11.0, 9.5, colors.ink);
    }

    draw_vector_text(
        &mut pix,
        &format!("BIRUNICAD  SCHEMATIC  {}", sch.title),
        18.0,
        16.0,
        12.0,
        colors.ink_muted,
    );

    Ok(pix)
}

/// Renders the 3D Studio PCB + Component Packages view to an anti-aliased `Pixmap` with depth-sorted shaded 3D boxes!
pub fn render_studio_3d_pixmap(engine: &Engine, opts: &RenderOptions) -> Result<Pixmap, String> {
    let mut pix = Pixmap::new(opts.width_px.max(64), opts.height_px.max(64))
        .ok_or_else(|| "Failed to allocate 3D studio pixmap".to_string())?;
    let colors = opts.appearance.colors();
    pix.fill(tiny_skia::Color::from_rgba8(
        colors.ground.0[0],
        colors.ground.0[1],
        colors.ground.0[2],
        255,
    ));

    let pcb = &engine.pcb;
    let bb = pcb.outline_bbox();
    let center_xy = bb.center();
    let span = bb.width().max(bb.height()).max(20.0);
    let scale = (opts.width_px.min(opts.height_px) as f64 * 0.68) / span;
    let cx_scr = opts.width_px as f32 * 0.5;
    let cy_scr = opts.height_px as f32 * 0.54;

    let yaw = opts.camera_yaw_deg.to_radians();
    let pitch = opts.camera_pitch_deg.to_radians();
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();

    let project = |x: f64, y: f64, z: f64| -> (f32, f32, f64) {
        let dx = x - center_xy.x;
        let dy = y - center_xy.y;
        let rx = dx * cy - dy * sy;
        let ry = dx * sy + dy * cy;
        let sx = cx_scr + (rx * scale) as f32;
        let sy_scr = cy_scr + ((ry * cp - z * sp) * scale) as f32;
        let depth = ry * sp + z * cp;
        (sx, sy_scr, depth)
    };

    let mask_col = match pcb.stackup.solder_mask_color.to_ascii_lowercase().as_str() {
        s if s.contains("black") => Rgba::rgb(34, 37, 40),
        s if s.contains("blue") => Rgba::rgb(28, 76, 142),
        s if s.contains("red") => Rgba::rgb(154, 36, 38),
        s if s.contains("purple") => Rgba::rgb(78, 38, 122),
        s if s.contains("white") => Rgba::rgb(232, 230, 224),
        _ => Rgba::rgb(28, 104, 64), // Classic solder-mask green
    };
    let fr4_edge = Rgba::rgb(168, 142, 82);

    // Draw 3D extruded PCB substrate slab
    draw_3d_box(
        &mut pix,
        &project,
        [bb.min.x, bb.min.y, 0.0],
        [bb.max.x, bb.max.y, pcb.thickness_mm],
        mask_col,
        fr4_edge,
    );

    // Top copper traces projected directly onto z = thickness + 0.04
    let z_top = pcb.thickness_mm + 0.04;
    let cu_trace = mask_col.darken(1.28);
    for t in &pcb.tracks {
        if t.layer == "F.Cu" {
            let a = project(t.start.x, t.start.y, z_top);
            let b = project(t.end.x, t.end.y, z_top);
            draw_line(
                &mut pix,
                (a.0, a.1),
                (b.0, b.1),
                (t.width * scale) as f32,
                cu_trace,
            );
        }
    }

    // Gold/HASL surface pads on z_top
    for fp in &pcb.footprints {
        if fp.is_back() {
            continue;
        }
        for pad in &fp.pads {
            let pos = fp.pad_board_pos(pad);
            let hx = pad.size.x * 0.5;
            let hy = pad.size.y * 0.5;
            let corners = [
                project(pos.x - hx, pos.y - hy, z_top),
                project(pos.x + hx, pos.y - hy, z_top),
                project(pos.x + hx, pos.y + hy, z_top),
                project(pos.x - hx, pos.y + hy, z_top),
            ];
            let pts: Vec<(f32, f32)> = corners.iter().map(|c| (c.0, c.1)).collect();
            fill_poly(&mut pix, &pts, colors.pad_gold);
            if let Some(d) = pad.drill {
                if d > 0.05 {
                    let c = project(pos.x, pos.y, z_top);
                    fill_circle(&mut pix, (c.0, c.1), (d * 0.45 * scale) as f32, Rgba::rgb(22, 22, 22));
                }
            }
        }
    }

    // Sort 3D component bodies back-to-front by camera depth
    let mut bodies: Vec<(f64, [f64; 3], [f64; 3], Rgba, String, bool)> = Vec::new();
    for fp in &pcb.footprints {
        if fp.dnp || fp.is_back() || fp.reference.starts_with("LOGO") {
            continue;
        }
        let fbb = fp.board_bbox().expand(-0.25);
        if !fbb.is_valid() || fbb.width() < 0.3 || fbb.height() < 0.3 {
            continue;
        }
        let h = estimate_package_height(&fp.reference, &fp.lib_id);
        if h <= 0.01 {
            continue;
        }
        let c = fbb.center();
        let (_, _, depth) = project(c.x, c.y, pcb.thickness_mm + h * 0.5);
        let is_hi = opts
            .highlight_ref
            .as_deref()
            .is_some_and(|hr| hr.eq_ignore_ascii_case(&fp.reference));
        let body_col = if is_hi {
            colors.accent
        } else if fp.reference.starts_with('U') || fp.reference.starts_with('Q') {
            Rgba::rgb(42, 43, 47) // Matte IC epoxy
        } else if fp.reference.starts_with('D') {
            Rgba::rgb(198, 56, 48) // LED / Diode translucent red
        } else if fp.reference.starts_with('C') {
            Rgba::rgb(172, 132, 86) // MLCC / Electrolytic tan/bronze
        } else if fp.reference.starts_with('J') || fp.reference.starts_with('P') {
            Rgba::rgb(64, 72, 82) // Connector housing
        } else {
            Rgba::rgb(52, 56, 62) // Resistor dark slate
        };
        bodies.push((
            depth,
            [fbb.min.x, fbb.min.y, pcb.thickness_mm + 0.05],
            [fbb.max.x, fbb.max.y, pcb.thickness_mm + h],
            body_col,
            fp.reference.clone(),
            is_hi,
        ));
    }
    bodies.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

    for (_, min_p, max_p, col, r, is_hi) in bodies {
        draw_3d_box(&mut pix, &project, min_p, max_p, col, col.darken(0.72));
        let top_c = project(
            0.5 * (min_p[0] + max_p[0]),
            0.5 * (min_p[1] + max_p[1]),
            max_p[2] + 0.05,
        );
        draw_vector_text(
            &mut pix,
            &r,
            top_c.0 - 6.0,
            top_c.1 - 4.0,
            9.0,
            if is_hi { Rgba::rgb(255, 255, 255) } else { Rgba::rgb(228, 226, 220) },
        );
    }

    draw_vector_text(
        &mut pix,
        &format!("BIRUNICAD  3D STUDIO  {}", engine.project.name),
        18.0,
        16.0,
        12.0,
        colors.ink_muted,
    );

    Ok(pix)
}

fn draw_3d_box(
    pix: &mut Pixmap,
    project: &impl Fn(f64, f64, f64) -> (f32, f32, f64),
    min_p: [f64; 3],
    max_p: [f64; 3],
    top_col: Rgba,
    side_col: Rgba,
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

    let faces = [
        ([(b00.0, b00.1), (b10.0, b10.1), (t10.0, t10.1), (t00.0, t00.1)], side_col.darken(0.85), (b00.2 + t10.2) * 0.5),
        ([(b10.0, b10.1), (b11.0, b11.1), (t11.0, t11.1), (t10.0, t10.1)], side_col.darken(0.95), (b10.2 + t11.2) * 0.5),
        ([(b11.0, b11.1), (b01.0, b01.1), (t01.0, t01.1), (t11.0, t11.1)], side_col, (b11.2 + t01.2) * 0.5),
        ([(b01.0, b01.1), (b00.0, b00.1), (t00.0, t00.1), (t01.0, t01.1)], side_col.darken(0.78), (b01.2 + t00.2) * 0.5),
    ];
    let mut sorted = faces;
    sorted.sort_by(|a, b| a.2.partial_cmp(&b.2).unwrap_or(std::cmp::Ordering::Equal));
    for (pts, col, _) in &sorted {
        fill_poly(pix, pts, *col);
    }
    let top_pts = [(t00.0, t00.1), (t10.0, t10.1), (t11.0, t11.1), (t01.0, t01.1)];
    fill_poly(pix, &top_pts, top_col);
    stroke_poly(pix, &top_pts, true, 1.0, top_col.darken(1.2));
}

/// Renders a parsed `GerberDocument` layer to a `Pixmap`.
pub fn render_gerber_pixmap(doc: &GerberDocument, opts: &RenderOptions) -> Result<Pixmap, String> {
    let mut pix = Pixmap::new(opts.width_px.max(64), opts.height_px.max(64))
        .ok_or_else(|| "Failed to allocate Gerber pixmap".to_string())?;
    let colors = opts.appearance.colors();
    pix.fill(tiny_skia::Color::from_rgba8(
        colors.ground.0[0],
        colors.ground.0[1],
        colors.ground.0[2],
        255,
    ));

    let bb = if doc.bbox.is_valid() {
        doc.bbox.expand(3.0)
    } else {
        BBox::from_points(V2::new(0.0, 0.0), V2::new(100.0, 80.0))
    };
    let vm = ViewMapper::fit(bb, opts.width_px, opts.height_px, 44.0);
    let col = colors.accent;

    for prim in &doc.primitives {
        match prim {
            GerberPrimitive::Region { pts, .. } => {
                let spts: Vec<(f32, f32)> = pts.iter().map(|&p| vm.pt(p)).collect();
                fill_poly(&mut pix, &spts, col.with_alpha(0.68));
            }
            GerberPrimitive::Draw { start, end, width } => {
                draw_line(&mut pix, vm.pt(*start), vm.pt(*end), vm.len(*width), col);
            }
            GerberPrimitive::Flash { at, aperture } => {
                let c = vm.pt(*at);
                match doc.apertures.get(aperture) {
                    Some(GerberAperture::Circle { diameter }) => {
                        fill_circle(&mut pix, c, vm.len(*diameter * 0.5), col);
                    }
                    Some(GerberAperture::Rect { width, height })
                    | Some(GerberAperture::Oval { width, height }) => {
                        let hw = vm.len(*width * 0.5);
                        let hh = vm.len(*height * 0.5);
                        if let Some(r) = Rect::from_ltrb(c.0 - hw, c.1 - hh, c.0 + hw, c.1 + hh) {
                            pix.fill_rect(r, &skia_paint(col), Transform::identity(), None);
                        }
                    }
                    None => fill_circle(&mut pix, c, 3.0, col),
                }
            }
        }
    }

    draw_vector_text(
        &mut pix,
        &format!("GERBER  {}  ({})", doc.name, doc.file_function),
        18.0,
        16.0,
        12.0,
        colors.ink_muted,
    );

    Ok(pix)
}

pub fn save_snapshot_png(
    engine: &Engine,
    kind: RenderTargetKind,
    violations: &[CheckViolation],
    opts: &RenderOptions,
    out_path: &Path,
) -> Result<(), String> {
    let pix = match kind {
        RenderTargetKind::Schematic => render_schematic_pixmap(engine, opts)?,
        RenderTargetKind::Board => render_pcb_pixmap(engine, violations, opts)?,
        RenderTargetKind::Studio3D => render_studio_3d_pixmap(engine, opts)?,
        RenderTargetKind::Gerber => {
            let gbr = biruni_fab::export_layer_gerber_x2(&engine.pcb, "F.Cu");
            let doc = biruni_fab::parse_gerber("F.Cu", &gbr);
            render_gerber_pixmap(&doc, opts)?
        }
    };
    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }
    pix.save_png(out_path).map_err(|e| e.to_string())
}

pub fn render_snapshot_png_bytes(
    engine: &Engine,
    kind: RenderTargetKind,
    violations: &[CheckViolation],
    opts: &RenderOptions,
) -> Result<Vec<u8>, String> {
    let pix = match kind {
        RenderTargetKind::Schematic => render_schematic_pixmap(engine, opts)?,
        RenderTargetKind::Board => render_pcb_pixmap(engine, violations, opts)?,
        RenderTargetKind::Studio3D => render_studio_3d_pixmap(engine, opts)?,
        RenderTargetKind::Gerber => {
            let gbr = biruni_fab::export_layer_gerber_x2(&engine.pcb, "F.Cu");
            let doc = biruni_fab::parse_gerber("F.Cu", &gbr);
            render_gerber_pixmap(&doc, opts)?
        }
    };
    pix.encode_png().map_err(|e| e.to_string())
}
