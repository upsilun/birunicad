use biruni_engine::geom::{
    BBox, V2, cad_vector_text_segments, fp_local_to_board, sample_3pt_arc, triangulate_polygon,
};
use biruni_engine::pcb::{GraphicShape, PadKind, PadShape, PcbBoard};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum GerberAperture {
    Circle { diameter: f64 },
    Rect { width: f64, height: f64 },
    Oval { width: f64, height: f64 },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum GerberPrimitive {
    Flash {
        at: V2,
        aperture: u32,
    },
    Draw {
        start: V2,
        end: V2,
        width: f64,
    },
    Region {
        pts: Vec<V2>,
        /// Pre-triangulated non-convex indices for instant GPU CAM rendering
        #[serde(default)]
        triangles: Vec<[u32; 3]>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DrillHit {
    pub at: V2,
    pub diameter: f64,
    pub plated: bool,
    pub tool_code: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GerberDocument {
    pub name: String,
    pub file_function: String,
    pub raw_source: String,
    pub apertures: BTreeMap<u32, GerberAperture>,
    pub primitives: Vec<GerberPrimitive>,
    pub bbox: BBox,
}

pub fn collect_drill_hits(pcb: &PcbBoard) -> Vec<DrillHit> {
    let mut tool_map: BTreeMap<i64, u32> = BTreeMap::new();
    let mut next_tool = 1u32;
    let mut hits = Vec::new();

    for fp in &pcb.footprints {
        if fp.dnp {
            continue;
        }
        for pad in &fp.pads {
            if let Some(d) = pad.drill {
                if d > 0.02 {
                    let key = (d * 10000.0).round() as i64;
                    let t = *tool_map.entry(key).or_insert_with(|| {
                        let c = next_tool;
                        next_tool += 1;
                        c
                    });
                    hits.push(DrillHit {
                        at: fp.pad_board_pos(pad),
                        diameter: d,
                        plated: pad.kind != PadKind::NpThruHole,
                        tool_code: t,
                    });
                }
            }
        }
    }
    for v in &pcb.vias {
        if v.drill > 0.02 {
            let key = (v.drill * 10000.0).round() as i64;
            let t = *tool_map.entry(key).or_insert_with(|| {
                let c = next_tool;
                next_tool += 1;
                c
            });
            hits.push(DrillHit {
                at: v.at,
                diameter: v.drill,
                plated: true,
                tool_code: t,
            });
        }
    }
    hits
}

pub fn export_all_gerbers(pcb: &PcbBoard, out_dir: &Path, prefix: &str) -> Result<Vec<PathBuf>, String> {
    std::fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;
    let mut layers_to_plot = pcb.copper_layers();
    for extra in [
        "F.SilkS",
        "B.SilkS",
        "F.Mask",
        "B.Mask",
        "F.Paste",
        "B.Paste",
        "Edge.Cuts",
    ] {
        layers_to_plot.push(extra.to_string());
    }

    let mut written = Vec::new();
    let mut file_specs = Vec::new();
    for layer in &layers_to_plot {
        let gbr = export_layer_gerber_x2(pcb, layer);
        let safe_layer = layer.replace('.', "_");
        let file_name = format!("{}-{}.gbr", prefix, safe_layer);
        let file_path = out_dir.join(&file_name);
        std::fs::write(&file_path, gbr).map_err(|e| e.to_string())?;
        file_specs.push(serde_json::json!({
            "Path": file_name,
            "FileFunction": gerber_file_function(pcb, layer),
            "FilePolarity": if layer.ends_with(".Mask") { "Negative" } else { "Positive" }
        }));
        written.push(file_path);
    }

    let job_path = out_dir.join(format!("{}-job.gbrjob", prefix));
    let job_json = serde_json::json!({
        "Header": {
            "GenerationSoftware": {
                "Vendor": "BiruniCAD",
                "Application": "BiruniCAD",
                "Version": biruni_engine::version()
            },
            "CreationDate": "2026-12-19T23:00:00Z"
        },
        "GeneralSpecs": {
            "ProjectId": { "Name": prefix },
            "Size": {
                "X": pcb.outline_bbox().width(),
                "Y": pcb.outline_bbox().height()
            },
            "LayerNumber": pcb.copper_layers().len(),
            "BoardThickness": pcb.thickness_mm,
            "Finish": pcb.stackup.surface_finish
        },
        "FilesAttributes": file_specs
    });
    std::fs::write(
        &job_path,
        serde_json::to_string_pretty(&job_json).unwrap_or_default(),
    )
    .map_err(|e| e.to_string())?;
    written.push(job_path);
    Ok(written)
}

fn gerber_file_function(pcb: &PcbBoard, layer: &str) -> String {
    let cu = pcb.copper_layers();
    match layer {
        "F.Cu" => "Copper,L1,Top".to_string(),
        "B.Cu" => format!("Copper,L{},Bot", cu.len().max(2)),
        l if l.ends_with(".Cu") => {
            let idx = cu.iter().position(|x| x == l).map(|i| i + 1).unwrap_or(2);
            format!("Copper,L{},Inr", idx)
        }
        "F.SilkS" => "Legend,Top".to_string(),
        "B.SilkS" => "Legend,Bot".to_string(),
        "F.Mask" => "Soldermask,Top".to_string(),
        "B.Mask" => "Soldermask,Bot".to_string(),
        "F.Paste" => "Paste,Top".to_string(),
        "B.Paste" => "Paste,Bot".to_string(),
        "Edge.Cuts" => "Profile,NP".to_string(),
        _ => "Other,User".to_string(),
    }
}

/// Manufacturer-grade Ucamco Gerber X2 (RS-274X2) generator with X2 `%TF`/`%TA`/`%TO` attributes,
/// exact rotated oblong/roundrect/custom polygon pads, IPC solder-mask expansion, SMD-only paste,
/// 3-point arcs, copper pours, and vector stroke silkscreen legends.
pub fn export_layer_gerber_x2(pcb: &PcbBoard, layer: &str) -> String {
    let func = gerber_file_function(pcb, layer);
    let is_copper = layer.ends_with(".Cu");
    let is_mask = layer.ends_with(".Mask");
    let is_paste = layer.ends_with(".Paste");
    let is_back_layer = layer.starts_with("B.");

    let mut out = String::with_capacity(32768);
    out.push_str("G04 BiruniCAD Manufacturer-Compliant Gerber X2 Output*\n");
    out.push_str(&format!(
        "%TF.GenerationSoftware,BiruniCAD,BiruniCAD,{}*%\n",
        biruni_engine::version()
    ));
    out.push_str("%TF.SameCoordinates,Original*%\n");
    out.push_str(&format!("%TF.FileFunction,{}*%\n", func));
    out.push_str(&format!(
        "%TF.FilePolarity,{}*%\n",
        if is_mask { "Negative" } else { "Positive" }
    ));
    out.push_str("%FSLAX46Y46*%\n");
    out.push_str("%MOMM*%\n");
    out.push_str("G01*\n");
    out.push_str("G75*\n");
    out.push_str("%LPD*%\n");

    struct ApAllocator {
        next_code: u32,
        circles: BTreeMap<(i64, &'static str), u32>,
        rects: BTreeMap<(i64, i64, char, &'static str), u32>,
        defs: String,
    }
    impl ApAllocator {
        fn circle(&mut self, diam: f64, aper_fn: &'static str) -> u32 {
            let d = diam.max(0.05);
            let key = ((d * 10000.0).round() as i64, aper_fn);
            if let Some(&code) = self.circles.get(&key) {
                code
            } else {
                let code = self.next_code;
                self.next_code += 1;
                self.circles.insert(key, code);
                if !aper_fn.is_empty() {
                    self.defs.push_str(&format!("%TA.AperFunction,{}*%\n", aper_fn));
                }
                self.defs.push_str(&format!("%ADD{}C,{:.4}*%\n", code, d));
                if !aper_fn.is_empty() {
                    self.defs.push_str("%TD*%\n");
                }
                code
            }
        }
        fn rect_or_oval(&mut self, w: f64, h: f64, ch: char, aper_fn: &'static str) -> u32 {
            let key = (
                (w * 10000.0).round() as i64,
                (h * 10000.0).round() as i64,
                ch,
                aper_fn,
            );
            if let Some(&c) = self.rects.get(&key) {
                c
            } else {
                let c = self.next_code;
                self.next_code += 1;
                self.rects.insert(key, c);
                if !aper_fn.is_empty() {
                    self.defs.push_str(&format!("%TA.AperFunction,{}*%\n", aper_fn));
                }
                self.defs.push_str(&format!(
                    "%ADD{}{},{:.4}X{:.4}*%\n",
                    c,
                    ch,
                    w.max(0.05),
                    h.max(0.05)
                ));
                if !aper_fn.is_empty() {
                    self.defs.push_str("%TD*%\n");
                }
                c
            }
        }
    }

    let mut aps = ApAllocator {
        next_code: 10,
        circles: BTreeMap::new(),
        rects: BTreeMap::new(),
        defs: String::new(),
    };
    let mut body = String::with_capacity(32768);

    // 1. Filled Copper Zone Regions (G36* ... G37*)
    if is_copper {
        for z in &pcb.zones {
            if z.is_keepout {
                continue;
            }
            for fp in &z.filled_polygons {
                if fp.layer == layer && fp.pts.len() >= 3 {
                    if !z.net_name.is_empty() {
                        body.push_str(&format!("%TO.N,{}*%\n", sanitize_x2_attr(&z.net_name)));
                    }
                    emit_region_polygon(&fp.pts, &mut body);
                }
            }
        }
        body.push_str("%TD*%\n");
    }

    // 2. Footprint Pads & Footprint Graphics (including Silkscreen Reference text & arcs!)
    let pad_margin = if is_mask {
        0.05 // Standard +50 um per side IPC/JLCPCB solder mask opening expansion
    } else if is_paste {
        -0.025 // Standard -25 um stencil paste reduction
    } else {
        0.0
    };

    for fp in &pcb.footprints {
        if fp.dnp && is_paste {
            continue;
        }
        let clean_ref = sanitize_x2_attr(&fp.reference);

        for pad in &fp.pads {
            if is_paste && pad.kind != PadKind::Smd {
                continue; // Never deposit solder paste on through-hole pads
            }
            let on_layer = if is_copper {
                pad.matches_copper_layer(layer, fp.is_back())
            } else {
                pad.layers.iter().any(|l| {
                    l == layer || (l.starts_with("*.") && layer.ends_with(&l[1..]))
                })
            };
            if !on_layer {
                continue;
            }

            if is_copper {
                if !clean_ref.is_empty() {
                    body.push_str(&format!("%TO.C,{}*%\n", clean_ref));
                }
                if !pad.net_name.is_empty() {
                    body.push_str(&format!("%TO.N,{}*%\n", sanitize_x2_attr(&pad.net_name)));
                }
            }

            let aper_fn = if is_copper {
                match pad.kind {
                    PadKind::Smd => "SMDPad,CuDef",
                    PadKind::ThruHole => "ComponentPad",
                    _ => "Conductor",
                }
            } else if is_mask {
                "Material"
            } else if is_paste {
                "Material"
            } else {
                ""
            };

            let pos = fp.pad_board_pos(pad);
            let w = (pad.size.x + 2.0 * pad_margin).max(0.05);
            let h = (pad.size.y + 2.0 * pad_margin).max(0.05);
            let eff_deg = if (pad.angle_deg - fp.rotation_deg).abs() < 1e-3 || pad.angle_deg.abs() < 1e-3 {
                fp.rotation_deg
            } else {
                pad.angle_deg
            };
            let norm_deg = eff_deg.rem_euclid(360.0);

            match pad.shape {
                PadShape::Circle => {
                    let code = aps.circle(w.max(h), aper_fn);
                    body.push_str(&format!(
                        "D{}*\nX{}Y{}D03*\n",
                        code,
                        gbr_coord(pos.x),
                        gbr_coord(-pos.y)
                    ));
                }
                PadShape::Oval => {
                    // Exact rotated stadium/oblong pad at ANY angle via stroked circular aperture!
                    if (w - h).abs() < 1e-4 {
                        let code = aps.circle(w, aper_fn);
                        body.push_str(&format!(
                            "D{}*\nX{}Y{}D03*\n",
                            code,
                            gbr_coord(pos.x),
                            gbr_coord(-pos.y)
                        ));
                    } else {
                        let d = w.min(h);
                        let span = 0.5 * (w.max(h) - d);
                        let axis_local = if w > h {
                            V2::new(span, 0.0)
                        } else {
                            V2::new(0.0, span)
                        };
                        let rad = (-eff_deg).to_radians();
                        let (sn, cs) = rad.sin_cos();
                        let mut ly = axis_local.y;
                        if fp.is_back() {
                            ly = -ly;
                        }
                        let dv = V2::new(axis_local.x * cs - ly * sn, axis_local.x * sn + ly * cs);
                        let a = pos - dv;
                        let b = pos + dv;
                        let code = aps.circle(d, aper_fn);
                        body.push_str(&format!(
                            "D{}*\nX{}Y{}D02*\nX{}Y{}D01*\n",
                            code,
                            gbr_coord(a.x),
                            gbr_coord(-a.y),
                            gbr_coord(b.x),
                            gbr_coord(-b.y)
                        ));
                    }
                }
                PadShape::Rect
                    if (norm_deg - 0.0).abs() < 0.5
                        || (norm_deg - 180.0).abs() < 0.5
                        || (norm_deg - 360.0).abs() < 0.5 =>
                {
                    let code = aps.rect_or_oval(w, h, 'R', aper_fn);
                    body.push_str(&format!(
                        "D{}*\nX{}Y{}D03*\n",
                        code,
                        gbr_coord(pos.x),
                        gbr_coord(-pos.y)
                    ));
                }
                PadShape::Rect
                    if (norm_deg - 90.0).abs() < 0.5 || (norm_deg - 270.0).abs() < 0.5 =>
                {
                    let code = aps.rect_or_oval(h, w, 'R', aper_fn);
                    body.push_str(&format!(
                        "D{}*\nX{}Y{}D03*\n",
                        code,
                        gbr_coord(pos.x),
                        gbr_coord(-pos.y)
                    ));
                }
                _ => {
                    // RoundRect, arbitrary-angle rotated Rect, Trapezoid, or Custom Polygon Pad -> exact G36/G37 region!
                    for poly in fp.pad_world_polygons(pad, pad_margin) {
                        if poly.len() >= 3 {
                            emit_region_polygon(&poly, &mut body);
                        }
                    }
                }
            }
        }

        if is_copper {
            body.push_str("%TD*%\n");
        }

        for g in &fp.graphics {
            if g.layer() == layer {
                emit_graphic_gerber(
                    g,
                    Some((fp.at, fp.rotation_deg, fp.is_back())),
                    is_back_layer,
                    &mut |d| aps.circle(d, ""),
                    &mut body,
                );
            }
        }
    }

    // 3. Copper Tracks, Arcs & Vias
    if is_copper {
        for t in &pcb.tracks {
            if t.layer == layer {
                let net_nm = pcb.net_name(t.net_id);
                if !net_nm.is_empty() {
                    body.push_str(&format!("%TO.N,{}*%\n", sanitize_x2_attr(net_nm)));
                }
                let code = aps.circle(t.width, "Conductor");
                body.push_str(&format!(
                    "D{}*\nX{}Y{}D02*\nX{}Y{}D01*\n",
                    code,
                    gbr_coord(t.start.x),
                    gbr_coord(-t.start.y),
                    gbr_coord(t.end.x),
                    gbr_coord(-t.end.y)
                ));
            }
        }
        for arc in &pcb.arcs {
            if arc.layer == layer {
                let code = aps.circle(arc.width, "Conductor");
                let pts = sample_3pt_arc(arc.start, arc.mid, arc.end, 20);
                if let Some(&p0) = pts.first() {
                    body.push_str(&format!("D{}*\nX{}Y{}D02*\n", code, gbr_coord(p0.x), gbr_coord(-p0.y)));
                    for pt in pts.iter().skip(1) {
                        body.push_str(&format!("X{}Y{}D01*\n", gbr_coord(pt.x), gbr_coord(-pt.y)));
                    }
                }
            }
        }
        for v in &pcb.vias {
            let net_nm = pcb.net_name(v.net_id);
            if !net_nm.is_empty() {
                body.push_str(&format!("%TO.N,{}*%\n", sanitize_x2_attr(net_nm)));
            }
            let code = aps.circle(v.size, "ViaPad");
            body.push_str(&format!(
                "D{}*\nX{}Y{}D03*\n",
                code,
                gbr_coord(v.at.x),
                gbr_coord(-v.at.y)
            ));
        }
        body.push_str("%TD*%\n");
    }

    // 4. Board-Level Graphics (Edge.Cuts profile, Silkscreen titles, arcs, circles, vector text)
    let profile_fn = if layer == "Edge.Cuts" { "Profile" } else { "" };
    for g in &pcb.graphics {
        if g.layer() == layer {
            emit_graphic_gerber(
                g,
                None,
                is_back_layer,
                &mut |d| aps.circle(d, profile_fn),
                &mut body,
            );
        }
    }

    out.push_str(&aps.defs);
    out.push_str(&body);
    out.push_str("M02*\n");
    out
}

fn sanitize_x2_attr(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            ',' | '*' | '%' | '\n' | '\r' => '_',
            other => other,
        })
        .collect()
}

fn emit_region_polygon(pts: &[V2], body: &mut String) {
    if pts.len() < 3 {
        return;
    }
    body.push_str("G36*\n");
    let p0 = pts[0];
    body.push_str(&format!("X{}Y{}D02*\n", gbr_coord(p0.x), gbr_coord(-p0.y)));
    for pt in pts.iter().skip(1) {
        body.push_str(&format!("X{}Y{}D01*\n", gbr_coord(pt.x), gbr_coord(-pt.y)));
    }
    body.push_str(&format!("X{}Y{}D01*\nG37*\n", gbr_coord(p0.x), gbr_coord(-p0.y)));
}

fn emit_graphic_gerber(
    g: &GraphicShape,
    fp_xform: Option<(V2, f64, bool)>,
    mirror_text: bool,
    get_circle_ap: &mut impl FnMut(f64) -> u32,
    body: &mut String,
) {
    let map_pt = |p: V2| -> V2 {
        if let Some((at, rot, back)) = fp_xform {
            fp_local_to_board(p, at, rot, back)
        } else {
            p
        }
    };
    match g {
        GraphicShape::Line { start, end, width, .. } => {
            let a = map_pt(*start);
            let b = map_pt(*end);
            let code = get_circle_ap(width.max(0.10));
            body.push_str(&format!(
                "D{}*\nX{}Y{}D02*\nX{}Y{}D01*\n",
                code,
                gbr_coord(a.x),
                gbr_coord(-a.y),
                gbr_coord(b.x),
                gbr_coord(-b.y)
            ));
        }
        GraphicShape::Rect { start, end, width, fill, .. } => {
            let p1 = map_pt(*start);
            let p2 = map_pt(V2::new(end.x, start.y));
            let p3 = map_pt(*end);
            let p4 = map_pt(V2::new(start.x, end.y));
            if *fill {
                emit_region_polygon(&[p1, p2, p3, p4], body);
            } else {
                let code = get_circle_ap(width.max(0.10));
                body.push_str(&format!("D{}*\nX{}Y{}D02*\n", code, gbr_coord(p1.x), gbr_coord(-p1.y)));
                for pt in [p2, p3, p4, p1] {
                    body.push_str(&format!("X{}Y{}D01*\n", gbr_coord(pt.x), gbr_coord(-pt.y)));
                }
            }
        }
        GraphicShape::Circle { center, end, width, fill, .. } => {
            let c = map_pt(*center);
            let r = center.dist(*end);
            let ring: Vec<V2> = (0..=24)
                .map(|i| {
                    let a = (i as f64 / 24.0) * std::f64::consts::TAU;
                    V2::new(c.x + r * a.cos(), c.y + r * a.sin())
                })
                .collect();
            if *fill {
                emit_region_polygon(&ring[..24], body);
            } else {
                let code = get_circle_ap(width.max(0.10));
                let p0 = ring[0];
                body.push_str(&format!("D{}*\nX{}Y{}D02*\n", code, gbr_coord(p0.x), gbr_coord(-p0.y)));
                for pt in ring.iter().skip(1) {
                    body.push_str(&format!("X{}Y{}D01*\n", gbr_coord(pt.x), gbr_coord(-pt.y)));
                }
            }
        }
        GraphicShape::Arc { start, mid, end, width, .. } => {
            let pts = sample_3pt_arc(map_pt(*start), map_pt(*mid), map_pt(*end), 20);
            let code = get_circle_ap(width.max(0.10));
            if let Some(&p0) = pts.first() {
                body.push_str(&format!("D{}*\nX{}Y{}D02*\n", code, gbr_coord(p0.x), gbr_coord(-p0.y)));
                for pt in pts.iter().skip(1) {
                    body.push_str(&format!("X{}Y{}D01*\n", gbr_coord(pt.x), gbr_coord(-pt.y)));
                }
            }
        }
        GraphicShape::Poly { pts, width, fill, .. } => {
            if pts.len() < 2 {
                return;
            }
            let mapped: Vec<V2> = pts.iter().map(|&p| map_pt(p)).collect();
            if *fill && mapped.len() >= 3 {
                emit_region_polygon(&mapped, body);
            } else {
                let code = get_circle_ap(width.max(0.10));
                let p0 = mapped[0];
                body.push_str(&format!("D{}*\nX{}Y{}D02*\n", code, gbr_coord(p0.x), gbr_coord(-p0.y)));
                for pt in mapped.iter().skip(1) {
                    body.push_str(&format!("X{}Y{}D01*\n", gbr_coord(pt.x), gbr_coord(-pt.y)));
                }
            }
        }
        GraphicShape::Text { text, at, angle_deg, size, hidden, .. } => {
            if *hidden || text.trim().is_empty() || text == "REF**" {
                return;
            }
            let world_at = map_pt(*at);
            let stroke_w = (*size * 0.15).clamp(0.12, 0.35);
            let code = get_circle_ap(stroke_w);
            let centered = fp_xform.is_some();
            let segs = cad_vector_text_segments(
                text,
                world_at,
                size.clamp(0.6, 8.0),
                *angle_deg,
                mirror_text,
                centered,
            );
            if !segs.is_empty() {
                body.push_str(&format!("D{}*\n", code));
                for (a, b) in segs {
                    body.push_str(&format!(
                        "X{}Y{}D02*\nX{}Y{}D01*\n",
                        gbr_coord(a.x),
                        gbr_coord(-a.y),
                        gbr_coord(b.x),
                        gbr_coord(-b.y)
                    ));
                }
            }
        }
    }
}

fn gbr_coord(mm: f64) -> i64 {
    (mm * 1_000_000.0).round() as i64
}

/// Parses RS-274X / Gerber X2 back into a `GerberDocument` (including pre-triangulated non-convex `G36/G37` regions).
pub fn parse_gerber(name: &str, src: &str) -> GerberDocument {
    let mut doc = GerberDocument {
        name: name.to_string(),
        file_function: "Copper".to_string(),
        raw_source: src.to_string(),
        apertures: BTreeMap::new(),
        primitives: Vec::new(),
        bbox: BBox::EMPTY,
    };

    let mut cur_ap = 10u32;
    let mut cur_pos = V2::ZERO;
    let mut in_region = false;
    let mut region_pts: Vec<V2> = Vec::new();
    let mut dec_div = 1_000_000.0_f64;

    for raw_line in src.lines() {
        let line = raw_line.trim();
        if let Some(func) = line.strip_prefix("%TF.FileFunction,") {
            doc.file_function = func.trim_end_matches("*%").to_string();
            continue;
        }
        if line.starts_with("%FSLA") {
            if let Some(y_pos) = line.find('Y') {
                if let Some(dec_ch) = line.chars().nth(y_pos + 2) {
                    if let Some(d) = dec_ch.to_digit(10) {
                        dec_div = 10f64.powi(d as i32);
                    }
                }
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("%ADD") {
            let digits_end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(0);
            if let Ok(code) = rest[..digits_end].parse::<u32>() {
                let after = &rest[digits_end..];
                if let Some(params) = after.strip_prefix("C,") {
                    let d = params
                        .trim_end_matches("*%")
                        .split('X')
                        .next()
                        .and_then(|s| s.parse::<f64>().ok())
                        .unwrap_or(0.25);
                    doc.apertures.insert(code, GerberAperture::Circle { diameter: d });
                } else if let Some(params) = after.strip_prefix("R,").or_else(|| after.strip_prefix("O,")) {
                    let is_oval = after.starts_with("O,");
                    let mut parts = params.trim_end_matches("*%").split('X');
                    let w = parts.next().and_then(|s| s.parse::<f64>().ok()).unwrap_or(1.0);
                    let h = parts.next().and_then(|s| s.parse::<f64>().ok()).unwrap_or(w);
                    let ap = if is_oval {
                        GerberAperture::Oval { width: w, height: h }
                    } else {
                        GerberAperture::Rect { width: w, height: h }
                    };
                    doc.apertures.insert(code, ap);
                }
            }
            continue;
        }
        if line == "G36*" {
            in_region = true;
            region_pts.clear();
            continue;
        }
        if line == "G37*" {
            in_region = false;
            if region_pts.len() >= 3 {
                let pts = std::mem::take(&mut region_pts);
                for &p in &pts {
                    doc.bbox.include(p);
                }
                let triangles = triangulate_polygon(&pts);
                doc.primitives.push(GerberPrimitive::Region { pts, triangles });
            }
            continue;
        }
        if line.starts_with('D') && line.ends_with('*') && !line.contains('X') && !line.contains('Y') {
            if let Ok(c) = line[1..line.len() - 1].parse::<u32>() {
                if c >= 10 {
                    cur_ap = c;
                }
            }
            continue;
        }
        if (line.contains('X') || line.contains('Y')) && line.ends_with('*') {
            let mut nx = cur_pos.x;
            let mut ny = cur_pos.y;
            if let Some(val) = extract_axis(line, 'X') {
                nx = val as f64 / dec_div;
            }
            if let Some(val) = extract_axis(line, 'Y') {
                ny = -(val as f64 / dec_div);
            }
            let target = V2::new(nx, ny);
            if line.ends_with("D02*") {
                if in_region && !region_pts.is_empty() {
                    // Sub-contour break inside G36..G37: flush previous contour
                    let pts = std::mem::take(&mut region_pts);
                    if pts.len() >= 3 {
                        for &p in &pts {
                            doc.bbox.include(p);
                        }
                        let triangles = triangulate_polygon(&pts);
                        doc.primitives.push(GerberPrimitive::Region { pts, triangles });
                    }
                }
                cur_pos = target;
                if in_region {
                    region_pts.push(target);
                }
            } else if line.ends_with("D01*") {
                doc.bbox.include(cur_pos);
                doc.bbox.include(target);
                if in_region {
                    region_pts.push(target);
                } else {
                    let w = match doc.apertures.get(&cur_ap) {
                        Some(GerberAperture::Circle { diameter }) => *diameter,
                        Some(GerberAperture::Rect { width, height })
                        | Some(GerberAperture::Oval { width, height }) => width.min(*height),
                        None => 0.25,
                    };
                    doc.primitives.push(GerberPrimitive::Draw {
                        start: cur_pos,
                        end: target,
                        width: w,
                    });
                }
                cur_pos = target;
            } else if line.ends_with("D03*") {
                doc.bbox.include(target);
                doc.primitives.push(GerberPrimitive::Flash {
                    at: target,
                    aperture: cur_ap,
                });
                cur_pos = target;
            }
        }
    }
    doc
}

fn extract_axis(line: &str, axis: char) -> Option<i64> {
    let start = line.find(axis)? + 1;
    let rest = &line[start..];
    let end = rest
        .find(|c: char| !c.is_ascii_digit() && c != '-' && c != '+')
        .unwrap_or(rest.len());
    rest[..end].parse::<i64>().ok()
}
