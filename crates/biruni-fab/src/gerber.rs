use biruni_engine::geom::{BBox, V2, fp_local_to_board};
use biruni_engine::pcb::{GraphicShape, PadShape, PcbBoard};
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
    Flash { at: V2, aperture: u32 },
    Draw { start: V2, end: V2, width: f64 },
    Region { pts: Vec<V2> },
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GerberDocument {
    pub name: String,
    pub file_function: String,
    pub apertures: BTreeMap<u32, GerberAperture>,
    pub primitives: Vec<GerberPrimitive>,
    pub bbox: BBox,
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
    for layer in &layers_to_plot {
        let gbr = export_layer_gerber_x2(pcb, layer);
        let safe_layer = layer.replace('.', "_");
        let file_path = out_dir.join(format!("{}-{}.gbr", prefix, safe_layer));
        std::fs::write(&file_path, gbr).map_err(|e| e.to_string())?;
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
            "CreationDate": "2026-12-18T21:45:00Z"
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
        }
    });
    std::fs::write(
        &job_path,
        serde_json::to_string_pretty(&job_json).unwrap_or_default(),
    )
    .map_err(|e| e.to_string())?;
    written.push(job_path);
    Ok(written)
}

pub fn export_layer_gerber_x2(pcb: &PcbBoard, layer: &str) -> String {
    let func = match layer {
        "F.Cu" => "Copper,L1,Top",
        "B.Cu" => "Copper,L2,Bot",
        l if l.ends_with(".Cu") => "Copper,L2,Inr",
        "F.SilkS" => "Legend,Top",
        "B.SilkS" => "Legend,Bot",
        "F.Mask" => "Soldermask,Top",
        "B.Mask" => "Soldermask,Bot",
        "F.Paste" => "Paste,Top",
        "B.Paste" => "Paste,Bot",
        "Edge.Cuts" => "Profile,NP",
        _ => "Other,User",
    };

    let mut out = String::new();
    out.push_str("%TF.GenerationSoftware,BiruniCAD,Biruni,0.10.0*%\n");
    out.push_str(&format!("%TF.FileFunction,{}*%\n", func));
    out.push_str("%FSLAX46Y46*%\n");
    out.push_str("%MOMM*%\n");
    out.push_str("G75*\n");
    out.push_str("%LPD*%\n");

    struct ApAllocator {
        next_code: u32,
        circles: BTreeMap<i64, u32>,
        rects: BTreeMap<(i64, i64, char), u32>,
        defs: String,
    }
    impl ApAllocator {
        fn circle(&mut self, diam: f64) -> u32 {
            let d = diam.max(0.05);
            let key = (d * 10000.0).round() as i64;
            if let Some(&code) = self.circles.get(&key) {
                code
            } else {
                let code = self.next_code;
                self.next_code += 1;
                self.circles.insert(key, code);
                self.defs.push_str(&format!("%ADD{}C,{:.4}*%\n", code, d));
                code
            }
        }
        fn rect_or_oval(&mut self, w: f64, h: f64, ch: char) -> u32 {
            let key = ((w * 10000.0).round() as i64, (h * 10000.0).round() as i64, ch);
            if let Some(&c) = self.rects.get(&key) {
                c
            } else {
                let c = self.next_code;
                self.next_code += 1;
                self.rects.insert(key, c);
                self.defs.push_str(&format!(
                    "%ADD{}{},{:.4}X{:.4}*%\n",
                    c,
                    ch,
                    w.max(0.05),
                    h.max(0.05)
                ));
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
    let mut body = String::new();

    // 1. Filled Zone Regions (G36* ... G37*)
    if layer.ends_with(".Cu") {
        for z in &pcb.zones {
            for fp in &z.filled_polygons {
                if fp.layer == layer && fp.pts.len() >= 3 {
                    body.push_str("G36*\n");
                    let p0 = fp.pts[0];
                    body.push_str(&format!("X{}Y{}D02*\n", gbr_coord(p0.x), gbr_coord(-p0.y)));
                    for pt in fp.pts.iter().skip(1) {
                        body.push_str(&format!("X{}Y{}D01*\n", gbr_coord(pt.x), gbr_coord(-pt.y)));
                    }
                    body.push_str(&format!("X{}Y{}D01*\n", gbr_coord(p0.x), gbr_coord(-p0.y)));
                    body.push_str("G37*\n");
                }
            }
        }
    }

    // 2. Footprint Pads & Footprint Graphics
    for fp in &pcb.footprints {
        for pad in &fp.pads {
            let on_layer = if layer.ends_with(".Cu") {
                pad.matches_copper_layer(layer, fp.is_back())
            } else {
                pad.layers.iter().any(|l| l == layer || (l.starts_with("*.") && layer.ends_with(&l[1..])))
            };
            if !on_layer {
                continue;
            }
            let pos = fp.pad_board_pos(pad);
            let code = match pad.shape {
                PadShape::Circle => aps.circle(pad.size.x),
                shape => {
                    let ch = if shape == PadShape::Oval { 'O' } else { 'R' };
                    aps.rect_or_oval(pad.size.x, pad.size.y, ch)
                }
            };
            body.push_str(&format!(
                "D{}*\nX{}Y{}D03*\n",
                code,
                gbr_coord(pos.x),
                gbr_coord(-pos.y)
            ));
        }

        for g in &fp.graphics {
            if g.layer() == layer {
                emit_graphic_gerber(
                    g,
                    Some((fp.at, fp.rotation_deg, fp.is_back())),
                    &mut |d| aps.circle(d),
                    &mut body,
                );
            }
        }
    }

    // 3. Tracks & Vias
    if layer.ends_with(".Cu") {
        for t in &pcb.tracks {
            if t.layer == layer {
                let code = aps.circle(t.width);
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
        for v in &pcb.vias {
            let code = aps.circle(v.size);
            body.push_str(&format!(
                "D{}*\nX{}Y{}D03*\n",
                code,
                gbr_coord(v.at.x),
                gbr_coord(-v.at.y)
            ));
        }
    }

    // 4. Board Graphics (Edge.Cuts, SilkS, Fab, etc.)
    for g in &pcb.graphics {
        if g.layer() == layer {
            emit_graphic_gerber(g, None, &mut |d| aps.circle(d), &mut body);
        }
    }

    out.push_str(&aps.defs);
    out.push_str(&body);
    out.push_str("M02*\n");
    out
}

fn emit_graphic_gerber(
    g: &GraphicShape,
    fp_xform: Option<(V2, f64, bool)>,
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
            let code = get_circle_ap(*width);
            body.push_str(&format!(
                "D{}*\nX{}Y{}D02*\nX{}Y{}D01*\n",
                code,
                gbr_coord(a.x),
                gbr_coord(-a.y),
                gbr_coord(b.x),
                gbr_coord(-b.y)
            ));
        }
        GraphicShape::Rect { start, end, width, .. } => {
            let p1 = map_pt(*start);
            let p3 = map_pt(*end);
            let p2 = V2::new(p3.x, p1.y);
            let p4 = V2::new(p1.x, p3.y);
            let code = get_circle_ap(*width);
            body.push_str(&format!("D{}*\n", code));
            body.push_str(&format!("X{}Y{}D02*\n", gbr_coord(p1.x), gbr_coord(-p1.y)));
            for pt in [p2, p3, p4, p1] {
                body.push_str(&format!("X{}Y{}D01*\n", gbr_coord(pt.x), gbr_coord(-pt.y)));
            }
        }
        GraphicShape::Poly { pts, width, fill, .. } => {
            if pts.len() < 2 {
                return;
            }
            if *fill && pts.len() >= 3 {
                body.push_str("G36*\n");
                let p0 = map_pt(pts[0]);
                body.push_str(&format!("X{}Y{}D02*\n", gbr_coord(p0.x), gbr_coord(-p0.y)));
                for raw in pts.iter().skip(1) {
                    let pt = map_pt(*raw);
                    body.push_str(&format!("X{}Y{}D01*\n", gbr_coord(pt.x), gbr_coord(-pt.y)));
                }
                body.push_str(&format!("X{}Y{}D01*\nG37*\n", gbr_coord(p0.x), gbr_coord(-p0.y)));
            } else {
                let code = get_circle_ap(*width);
                let p0 = map_pt(pts[0]);
                body.push_str(&format!("D{}*\nX{}Y{}D02*\n", code, gbr_coord(p0.x), gbr_coord(-p0.y)));
                for raw in pts.iter().skip(1) {
                    let pt = map_pt(*raw);
                    body.push_str(&format!("X{}Y{}D01*\n", gbr_coord(pt.x), gbr_coord(-pt.y)));
                }
            }
        }
        _ => {}
    }
}

fn gbr_coord(mm: f64) -> i64 {
    (mm * 1_000_000.0).round() as i64
}

/// Parses RS-274X / Gerber X2 back into a `GerberDocument` for View 5 (Gerber Viewer).
pub fn parse_gerber(name: &str, src: &str) -> GerberDocument {
    let mut doc = GerberDocument {
        name: name.to_string(),
        file_function: "Copper".to_string(),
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
                doc.primitives.push(GerberPrimitive::Region {
                    pts: std::mem::take(&mut region_pts),
                });
            }
            continue;
        }
        if line.starts_with('D') && line.ends_with('*') && !line.contains('X') {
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
