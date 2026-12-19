use biruni_engine::geom::{V2, fp_local_to_board};
use biruni_engine::pcb::{GraphicShape, PcbBoard, TrackSegment};
use biruni_engine::sch::Schematic;
use biruni_engine::sym::SymbolGraphic;
use serde::{Deserialize, Serialize};
use std::path::Path;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Tri3D {
    pub verts: [[f64; 3]; 3],
    pub normal: [f64; 3],
    pub color_rgb: [u8; 3],
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Mesh3D {
    pub triangles: Vec<Tri3D>,
}

/// Exports PCB layout to clean vector SVG.
pub fn export_pcb_svg(pcb: &PcbBoard) -> String {
    let bb = pcb.outline_bbox().expand(4.0);
    let mut svg = format!(
        "<svg xmlns='http://www.w3.org/2000/svg' viewBox='{:.3} {:.3} {:.3} {:.3}' width='{:.1}mm' height='{:.1}mm' style='background:#f7f6f3'>\n",
        bb.min.x,
        bb.min.y,
        bb.width().max(10.0),
        bb.height().max(10.0),
        bb.width().max(10.0),
        bb.height().max(10.0)
    );

    for z in &pcb.zones {
        for fp in &z.filled_polygons {
            let color = if fp.layer == "F.Cu" { "#cb5343" } else { "#427cdb" };
            let pts: Vec<String> = fp.pts.iter().map(|p| format!("{:.3},{:.3}", p.x, p.y)).collect();
            svg.push_str(&format!(
                "<polygon points='{}' fill='{}' fill-opacity='0.28' stroke='none'/>\n",
                pts.join(" "),
                color
            ));
        }
    }

    for t in &pcb.tracks {
        let color = if t.layer == "F.Cu" { "#cb5343" } else { "#427cdb" };
        svg.push_str(&format!(
            "<line x1='{:.3}' y1='{:.3}' x2='{:.3}' y2='{:.3}' stroke='{}' stroke-width='{:.3}' stroke-linecap='round'/>\n",
            t.start.x, t.start.y, t.end.x, t.end.y, color, t.width
        ));
    }

    for fp in &pcb.footprints {
        for pad in &fp.pads {
            let pos = fp.pad_board_pos(pad);
            svg.push_str(&format!(
                "<rect x='{:.3}' y='{:.3}' width='{:.3}' height='{:.3}' rx='{:.3}' fill='#c6922c'/>\n",
                pos.x - pad.size.x * 0.5,
                pos.y - pad.size.y * 0.5,
                pad.size.x,
                pad.size.y,
                pad.size.x.min(pad.size.y) * 0.25
            ));
        }
    }

    for g in &pcb.graphics {
        if let GraphicShape::Line { start, end, width, layer, .. } = g {
            let col = if layer == "Edge.Cuts" { "#22201e" } else { "#555" };
            svg.push_str(&format!(
                "<line x1='{:.3}' y1='{:.3}' x2='{:.3}' y2='{:.3}' stroke='{}' stroke-width='{:.3}'/>\n",
                start.x, start.y, end.x, end.y, col, width.max(0.12)
            ));
        } else if let GraphicShape::Rect { start, end, width, .. } = g {
            svg.push_str(&format!(
                "<rect x='{:.3}' y='{:.3}' width='{:.3}' height='{:.3}' fill='none' stroke='#22201e' stroke-width='{:.3}'/>\n",
                start.x.min(end.x),
                start.y.min(end.y),
                (end.x - start.x).abs(),
                (end.y - start.y).abs(),
                width.max(0.15)
            ));
        }
    }
    svg.push_str("</svg>\n");
    svg
}

/// Exports Schematic sheet to clean vector SVG (including KiCad 10 wire hop-overs!).
pub fn export_schematic_svg(sch: &Schematic) -> String {
    let bb = sch.bounds().expand(10.0);
    let mut svg = format!(
        "<svg xmlns='http://www.w3.org/2000/svg' viewBox='{:.3} {:.3} {:.3} {:.3}' style='background:#f7f6f3'>\n",
        bb.min.x,
        bb.min.y,
        bb.width().max(50.0),
        bb.height().max(50.0)
    );

    for w in &sch.wires {
        let (col, sw) = if w.is_bus {
            ("#3a63b8", 0.55)
        } else {
            ("#287a4b", 0.25)
        };
        svg.push_str(&format!(
            "<line x1='{:.3}' y1='{:.3}' x2='{:.3}' y2='{:.3}' stroke='{}' stroke-width='{:.3}' stroke-linecap='round'/>\n",
            w.start.x, w.start.y, w.end.x, w.end.y, col, sw
        ));
    }

    for (_, pt) in sch.compute_wire_hop_overs() {
        svg.push_str(&format!(
            "<path d='M {:.3} {:.3} A 0.65 0.65 0 0 1 {:.3} {:.3}' fill='#f7f6f3' stroke='#287a4b' stroke-width='0.25'/>\n",
            pt.x - 0.65,
            pt.y,
            pt.x + 0.65,
            pt.y
        ));
    }

    for j in &sch.junctions {
        svg.push_str(&format!(
            "<circle cx='{:.3}' cy='{:.3}' r='0.48' fill='#287a4b'/>\n",
            j.at.x, j.at.y
        ));
    }

    for sym in &sch.symbols {
        if let Some(ls) = sch.resolve_lib_symbol(&sym.lib_id) {
            for g in ls.graphics_for_unit(sym.unit, sym.body_style) {
                match g {
                    SymbolGraphic::Rectangle { start, end, .. } => {
                        let a = sym.pin_sheet_pos(*start);
                        let b = sym.pin_sheet_pos(*end);
                        svg.push_str(&format!(
                            "<rect x='{:.3}' y='{:.3}' width='{:.3}' height='{:.3}' fill='#fffdf8' fill-opacity='0.8' stroke='#33302c' stroke-width='0.25'/>\n",
                            a.x.min(b.x),
                            a.y.min(b.y),
                            (b.x - a.x).abs(),
                            (b.y - a.y).abs()
                        ));
                    }
                    SymbolGraphic::Polyline { pts, .. } => {
                        let pstr: Vec<String> = pts
                            .iter()
                            .map(|p| {
                                let sp = sym.pin_sheet_pos(*p);
                                format!("{:.3},{:.3}", sp.x, sp.y)
                            })
                            .collect();
                        svg.push_str(&format!(
                            "<polyline points='{}' fill='none' stroke='#33302c' stroke-width='0.25'/>\n",
                            pstr.join(" ")
                        ));
                    }
                    SymbolGraphic::Circle { center, radius, .. } => {
                        let c = sym.pin_sheet_pos(*center);
                        svg.push_str(&format!(
                            "<circle cx='{:.3}' cy='{:.3}' r='{:.3}' fill='none' stroke='#33302c' stroke-width='0.25'/>\n",
                            c.x, c.y, radius
                        ));
                    }
                    _ => {}
                }
            }
        }
        svg.push_str(&format!(
            "<text x='{:.3}' y='{:.3}' font-family='monospace' font-size='1.6' fill='#222'>{}</text>\n",
            sym.at.x + 1.5,
            sym.at.y - 1.5,
            sym.reference()
        ));
    }
    svg.push_str("</svg>\n");
    svg
}

/// Minimal standalone PDF 1.4 vector plotter for PCB or Schematic lines.
pub fn export_pcb_pdf(pcb: &PcbBoard) -> Vec<u8> {
    let bb = pcb.outline_bbox().expand(5.0);
    let scale = 2.83465_f64; // 1 mm = 2.83465 pt
    let w_pt = bb.width().max(20.0) * scale;
    let h_pt = bb.height().max(20.0) * scale;

    let mut stream = String::from("0.8 w\n");
    // Tracks
    stream.push_str("0.79 0.32 0.26 RG\n");
    for t in &pcb.tracks {
        let x1 = (t.start.x - bb.min.x) * scale;
        let y1 = h_pt - (t.start.y - bb.min.y) * scale;
        let x2 = (t.end.x - bb.min.x) * scale;
        let y2 = h_pt - (t.end.y - bb.min.y) * scale;
        stream.push_str(&format!(
            "{:.2} w {:.2} {:.2} m {:.2} {:.2} l S\n",
            (t.width * scale).max(0.3),
            x1,
            y1,
            x2,
            y2
        ));
    }
    // Outline
    stream.push_str("0.12 0.12 0.12 RG 0.6 w\n");
    for g in &pcb.graphics {
        if let GraphicShape::Line { start, end, .. } = g {
            let x1 = (start.x - bb.min.x) * scale;
            let y1 = h_pt - (start.y - bb.min.y) * scale;
            let x2 = (end.x - bb.min.x) * scale;
            let y2 = h_pt - (end.y - bb.min.y) * scale;
            stream.push_str(&format!("{:.2} {:.2} m {:.2} {:.2} l S\n", x1, y1, x2, y2));
        } else if let GraphicShape::Rect { start, end, .. } = g {
            let x = (start.x.min(end.x) - bb.min.x) * scale;
            let y = h_pt - (start.y.max(end.y) - bb.min.y) * scale;
            let rw = (end.x - start.x).abs() * scale;
            let rh = (end.y - start.y).abs() * scale;
            stream.push_str(&format!("{:.2} {:.2} {:.2} {:.2} re S\n", x, y, rw, rh));
        }
    }

    build_single_page_pdf(w_pt, h_pt, &stream)
}

fn build_single_page_pdf(w_pt: f64, h_pt: f64, content: &str) -> Vec<u8> {
    let mut pdf = String::from("%PDF-1.4\n");
    let mut offsets = Vec::new();
    let objs = [
        "1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj\n".to_string(),
        "2 0 obj << /Type /Pages /Kids [3 0 R] /Count 1 >> endobj\n".to_string(),
        format!(
            "3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 {:.2} {:.2}] /Contents 4 0 R >> endobj\n",
            w_pt, h_pt
        ),
        format!(
            "4 0 obj << /Length {} >>\nstream\n{}endstream\nendobj\n",
            content.len(),
            content
        ),
    ];
    for o in &objs {
        offsets.push(pdf.len());
        pdf.push_str(o);
    }
    let xref_pos = pdf.len();
    pdf.push_str(&format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1));
    for off in offsets {
        pdf.push_str(&format!("{:010} 00000 n \n", off));
    }
    pdf.push_str(&format!(
        "trailer << /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n",
        objs.len() + 1,
        xref_pos
    ));
    pdf.into_bytes()
}

/// Exports ISO-10303-21 STEP AP214 3D assembly file with FR4 board solid & component bounding solids.
pub fn export_step_ap214(pcb: &PcbBoard) -> String {
    let bb = pcb.outline_bbox();
    let mut step = String::new();
    step.push_str("ISO-10303-21;\nHEADER;\n");
    step.push_str("FILE_DESCRIPTION(('BiruniCAD PCB 3D STEP AP214 Assembly'),'2;1');\n");
    step.push_str(&format!(
        "FILE_NAME('{}.step','2026-12-18T21:45:00',('BiruniCAD'),('BiruniCAD'),'BiruniCAD 0.10.0','BiruniCAD','');\n",
        pcb.title
    ));
    step.push_str("FILE_SCHEMA(('AUTOMOTIVE_DESIGN { 1 0 10303 214 1 1 1 1 }'));\nENDSEC;\nDATA;\n");
    step.push_str("#1=APPLICATION_CONTEXT('automotive design');\n");
    step.push_str("#2=APPLICATION_PROTOCOL_DEFINITION('international standard','automotive_design',2000,#1);\n");
    step.push_str(&format!(
        "#3=PRODUCT('PCB_SUBSTRATE','{}','',(#4));\n#4=PRODUCT_CONTEXT('',#1,'mechanical');\n",
        pcb.title
    ));

    let mut id = 10usize;
    // Emit board corners + thickness cartesian points
    for &z in &[0.0, pcb.thickness_mm] {
        for &(x, y) in &[
            (bb.min.x, -bb.min.y),
            (bb.max.x, -bb.min.y),
            (bb.max.x, -bb.max.y),
            (bb.min.x, -bb.max.y),
        ] {
            step.push_str(&format!(
                "#{}=CARTESIAN_POINT('PCB_CORNER',({:.4},{:.4},{:.4}));\n",
                id, x, y, z
            ));
            id += 1;
        }
    }

    // Emit placed component 3D solids
    for fp in &pcb.footprints {
        if fp.dnp {
            continue;
        }
        let fbb = fp.board_bbox();
        let h = estimate_package_height(&fp.reference, &fp.lib_id);
        let z0 = if fp.is_back() { -h } else { pcb.thickness_mm };
        let z1 = if fp.is_back() { 0.0 } else { pcb.thickness_mm + h };
        step.push_str(&format!(
            "#{}=PRODUCT('{}','{}','{}',(#4));\n",
            id, fp.reference, fp.value, fp.lib_id
        ));
        id += 1;
        step.push_str(&format!(
            "#{}=CARTESIAN_POINT('{}_MIN',({:.4},{:.4},{:.4}));\n",
            id, fp.reference, fbb.min.x, -fbb.max.y, z0
        ));
        id += 1;
        step.push_str(&format!(
            "#{}=CARTESIAN_POINT('{}_MAX',({:.4},{:.4},{:.4}));\n",
            id, fp.reference, fbb.max.x, -fbb.min.y, z1
        ));
        id += 1;
    }

    step.push_str("ENDSEC;\nEND-ISO-10303-21;\n");
    step
}

/// Parses `CARTESIAN_POINT` bounding cloud from a KiCad `.step` 3D model file in `K:\KiCAD\share\kicad\3dmodels`
/// to extract exact physical dimensions `(min_xyz, max_xyz)` for 3D Studio rendering!
pub fn inspect_step_bounds(step_path: &Path) -> Option<([f64; 3], [f64; 3])> {
    let bytes = std::fs::read(step_path).ok()?;
    let sample = String::from_utf8_lossy(&bytes[..bytes.len().min(350_000)]);
    let mut min_p = [f64::INFINITY; 3];
    let mut max_p = [f64::NEG_INFINITY; 3];
    let mut count = 0usize;

    for line in sample.lines() {
        if let Some(idx) = line.find("CARTESIAN_POINT(") {
            let after = &line[idx + 16..];
            if let Some(lp) = after.find('(') {
                let coords = &after[lp + 1..];
                if let Some(rp) = coords.find(')') {
                    let mut nums = coords[..rp]
                        .split(',')
                        .filter_map(|s| s.trim().parse::<f64>().ok());
                    if let (Some(x), Some(y), Some(z)) = (nums.next(), nums.next(), nums.next()) {
                        if x.abs() < 500.0 && y.abs() < 500.0 && z.abs() < 500.0 {
                            min_p[0] = min_p[0].min(x);
                            min_p[1] = min_p[1].min(y);
                            min_p[2] = min_p[2].min(z);
                            max_p[0] = max_p[0].max(x);
                            max_p[1] = max_p[1].max(y);
                            max_p[2] = max_p[2].max(z);
                            count += 1;
                        }
                    }
                }
            }
        }
    }
    (count >= 4).then_some((min_p, max_p))
}

pub fn estimate_package_height(reference: &str, lib_id: &str) -> f64 {
    let lid = lib_id.to_ascii_lowercase();
    if lid.contains("mountinghole")
        || lid.contains("1pin")
        || lid.contains("fiducial")
        || lid.contains("mire")
        || lid.contains("logo")
    {
        return 0.0;
    }
    if lid.contains("dsub") || lid.contains("conn") || reference.starts_with('J') || reference.starts_with('P') {
        8.5
    } else if lid.contains("cp_axial") || lid.contains("cp_radial") || lid.contains("elec") {
        7.0
    } else if lid.contains("to-220") {
        4.8
    } else if lid.contains("dip") {
        3.8
    } else if lid.contains("led_d") || lid.contains("tht") {
        4.5
    } else if reference.starts_with('U') {
        1.75
    } else {
        0.95
    }
}

/// Exports Specctra `.dsn` file for external autorouters (e.g. Freerouting).
pub fn export_specctra_dsn(pcb: &PcbBoard) -> String {
    let bb = pcb.outline_bbox();
    let mut dsn = format!(
        "(pcb \"{}\"\n  (parser (string_quote \") (space_in_quoted_tokens on) (host_cad \"BiruniCAD\") (host_version \"0.10.0\"))\n  (resolution um 10)\n  (unit mm)\n",
        pcb.title
    );
    dsn.push_str("  (structure\n");
    for (idx, l) in pcb.copper_layers().iter().enumerate() {
        dsn.push_str(&format!("    (layer \"{}\" (type signal) (property (index {})))\n", l, idx));
    }
    dsn.push_str(&format!(
        "    (boundary (path pcb 0 {:.4} {:.4} {:.4} {:.4} {:.4} {:.4} {:.4} {:.4} {:.4} {:.4}))\n",
        bb.min.x, -bb.min.y, bb.max.x, -bb.min.y, bb.max.x, -bb.max.y, bb.min.x, -bb.max.y, bb.min.x, -bb.min.y
    ));
    dsn.push_str("    (rule (width 0.25) (clear 0.2))\n  )\n");
    dsn.push_str("  (network\n");
    for net in &pcb.nets {
        if net.id == 0 || net.name.is_empty() {
            continue;
        }
        let mut pins = Vec::new();
        for fp in &pcb.footprints {
            for p in &fp.pads {
                if p.net_id == net.id {
                    pins.push(format!("\"{}\"-\"{}\"", fp.reference, p.number));
                }
            }
        }
        if !pins.is_empty() {
            dsn.push_str(&format!("    (net \"{}\" (pins {}))\n", net.name, pins.join(" ")));
        }
    }
    dsn.push_str("  )\n)\n");
    dsn
}

/// Imports routed wire paths from a Specctra `.ses` session file.
pub fn import_specctra_ses(pcb: &mut PcbBoard, ses_src: &str) -> Result<usize, String> {
    let root = biruni_engine::sexpr::parse(ses_src).map_err(|e| e.to_string())?;
    let mut added = 0usize;
    if let Some(routes) = root.child_named("routes") {
        if let Some(net_out) = routes.child_named("network_out") {
            for net_node in net_out.children_named("net") {
                let net_name = net_node.str_at(1).unwrap_or("");
                let net_id = pcb.find_or_create_net(net_name);
                for wire in net_node.children_named("wire") {
                    if let Some(path) = wire.child_named("path") {
                        let layer = path.str_at(1).unwrap_or("F.Cu").to_string();
                        let width = (path.f64_at(2).unwrap_or(250.0) / 1000.0).max(0.15);
                        let list = path.as_list().unwrap_or(&[]);
                        let mut pts = Vec::new();
                        let mut i = 3;
                        while i + 1 < list.len() {
                            if let (Some(x), Some(y)) = (list[i].as_f64(), list[i + 1].as_f64()) {
                                pts.push(V2::new(x / 1000.0, -y / 1000.0));
                            }
                            i += 2;
                        }
                        for pair in pts.windows(2) {
                            pcb.tracks.push(TrackSegment {
                                uuid: Uuid::new_v4().to_string(),
                                start: pair[0],
                                end: pair[1],
                                width,
                                layer: layer.clone(),
                                net_id,
                                raw_sexpr: None,
                                dirty: true,
                            });
                            added += 1;
                        }
                    }
                }
            }
        }
    }
    if added > 0 {
        pcb.dirty = true;
    }
    Ok(added)
}

#[allow(dead_code)]
fn _keep_fp_local(p: V2) -> V2 {
    fp_local_to_board(p, V2::ZERO, 0.0, false)
}
