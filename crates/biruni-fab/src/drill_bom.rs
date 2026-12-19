use crate::gerber::export_layer_gerber_x2;
use biruni_checks::{RuleSet, run_drc};
use biruni_engine::Engine;
use biruni_engine::pcb::{PadKind, PcbBoard};
use biruni_engine::project::KiCadProject;
use biruni_engine::sch::Schematic;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use zip::write::SimpleFileOptions;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FabPreset {
    Jlcpcb,
    PcbWay,
    OshPark,
}

impl FabPreset {
    pub fn name(self) -> &'static str {
        match self {
            Self::Jlcpcb => "JLCPCB",
            Self::PcbWay => "PCBWay",
            Self::OshPark => "OSH Park",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BomRow {
    pub references: Vec<String>,
    pub quantity: usize,
    pub value: String,
    pub footprint: String,
    pub dnp: bool,
    pub lcsc: String,
    pub side: String,
}

/// Variant-aware grouped Bill of Materials generator.
pub fn build_bom(sch: &Schematic, pcb: &PcbBoard, project: &KiCadProject) -> Vec<BomRow> {
    let mut groups: BTreeMap<(String, String, bool, String, String), Vec<String>> = BTreeMap::new();

    if !sch.symbols.is_empty() {
        for sym in sch.all_component_symbols() {
            if !sym.in_bom {
                continue;
            }
            let r = sym.reference().to_string();
            let val = sym.effective_value(Some(project)).to_string();
            let fp = sym.effective_footprint(Some(project)).to_string();
            let dnp = sym.effective_dnp(Some(project));
            let lcsc = sym
                .prop("LCSC")
                .or_else(|| sym.prop("LCSC Part"))
                .unwrap_or("")
                .to_string();
            let side = pcb
                .footprints
                .iter()
                .find(|f| f.reference == r)
                .map(|f| if f.is_back() { "Bottom" } else { "Top" })
                .unwrap_or("Top")
                .to_string();
            groups
                .entry((val, fp, dnp, lcsc, side))
                .or_default()
                .push(r);
        }
    } else {
        for fp in &pcb.footprints {
            if fp.exclude_from_bom || fp.reference.starts_with("LOGO") {
                continue;
            }
            let side = if fp.is_back() { "Bottom" } else { "Top" }.to_string();
            let lcsc = fp.properties.get("LCSC").cloned().unwrap_or_default();
            groups
                .entry((fp.value.clone(), fp.lib_id.clone(), fp.dnp, lcsc, side))
                .or_default()
                .push(fp.reference.clone());
        }
    }

    let mut rows: Vec<BomRow> = groups
        .into_iter()
        .map(|((value, footprint, dnp, lcsc, side), mut refs)| {
            refs.sort();
            BomRow {
                quantity: refs.len(),
                references: refs,
                value,
                footprint,
                dnp,
                lcsc,
                side,
            }
        })
        .collect();
    rows.sort_by(|a, b| a.references.first().cmp(&b.references.first()));
    rows
}

pub fn export_bom_csv(rows: &[BomRow]) -> String {
    let mut out = String::from("Comment,Designator,Footprint,Quantity,DNP,Side,LCSC Part #\n");
    for r in rows {
        out.push_str(&format!(
            "\"{}\",\"{}\",\"{}\",{},{},{},\"{}\"\n",
            r.value.replace('"', "\"\""),
            r.references.join(","),
            r.footprint.replace('"', "\"\""),
            r.quantity,
            if r.dnp { "DNP" } else { "" },
            r.side,
            r.lcsc
        ));
    }
    out
}

pub fn export_interactive_bom_html(title: &str, rows: &[BomRow]) -> String {
    let mut tr = String::new();
    for (idx, r) in rows.iter().enumerate() {
        tr.push_str(&format!(
            "<tr><td><input type='checkbox' id='c{idx}'></td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>\n",
            r.references.join(", "),
            r.value,
            r.footprint,
            r.quantity,
            r.side,
            if r.dnp { "DNP" } else { "Populate" }
        ));
    }
    format!(
        "<!doctype html><html><head><meta charset='utf-8'><title>{title} — BiruniCAD Interactive Assembly BOM</title>\
        <style>body{{font-family:system-ui,sans-serif;background:#f7f6f3;color:#252422;margin:24px}}table{{width:100%;border-collapse:collapse;background:#fff;border:1px solid #ddd}}th,td{{padding:8px 12px;border-bottom:1px solid #eee;text-align:left;font-size:13px}}th{{background:#f0eee9}}tr:hover{{background:#faf8f5}}</style></head>\
        <body><h2>{title} — Interactive Assembly BOM</h2><table><thead><tr><th>Done</th><th>References</th><th>Value</th><th>Footprint</th><th>Qty</th><th>Side</th><th>Status</th></tr></thead><tbody>{tr}</tbody></table></body></html>"
    )
}

/// Exports Excellon metric drill file (`.drl`) for all through-hole pads and vias.
pub fn export_excellon_drill(pcb: &PcbBoard) -> String {
    let mut tools: BTreeMap<i64, Vec<(f64, f64)>> = BTreeMap::new();
    for fp in &pcb.footprints {
        for pad in &fp.pads {
            if matches!(pad.kind, PadKind::ThruHole | PadKind::NpThruHole) {
                if let Some(d) = pad.drill {
                    if d > 0.01 {
                        let pos = fp.pad_board_pos(pad);
                        let key = (d * 10000.0).round() as i64;
                        tools.entry(key).or_default().push((pos.x, -pos.y));
                    }
                }
            }
        }
    }
    for v in &pcb.vias {
        if v.drill > 0.01 {
            let key = (v.drill * 10000.0).round() as i64;
            tools.entry(key).or_default().push((v.at.x, -v.at.y));
        }
    }

    let mut out = String::from("M48\n; DRILL file {BiruniCAD 0.10.0}\n; FORMAT={-:-/ absolute / metric / decimal}\nFMAT,2\nMETRIC,TZ\n");
    for (idx, (&diam_key, _)) in tools.iter().enumerate() {
        let diam = diam_key as f64 / 10000.0;
        out.push_str(&format!("T{}C{:.4}\n", idx + 1, diam));
    }
    out.push_str("%\nG90\nG05\n");
    for (idx, (_, pts)) in tools.iter().enumerate() {
        out.push_str(&format!("T{}\n", idx + 1));
        for &(x, y) in pts {
            out.push_str(&format!("X{:.4}Y{:.4}\n", x, y));
        }
    }
    out.push_str("T0\nM30\n");
    out
}

/// Exports Pick-and-Place / Component Placement List CSV (`.pos` / JLCPCB CPL compatible).
pub fn export_pick_and_place_csv(pcb: &PcbBoard, project: &KiCadProject) -> String {
    let mut out = String::from("Designator,Val,Package,Mid X,Mid Y,Rotation,Layer\n");
    for fp in &pcb.footprints {
        let dnp = project
            .active_override(&fp.reference)
            .and_then(|o| o.dnp)
            .unwrap_or(fp.dnp);
        if dnp || fp.reference.starts_with("LOGO") {
            continue;
        }
        let side = if fp.is_back() { "Bottom" } else { "Top" };
        out.push_str(&format!(
            "\"{}\",\"{}\",\"{}\",{:.4}mm,{:.4}mm,{:.2},{}\n",
            fp.reference,
            fp.value.replace('"', "\"\""),
            fp.lib_id.split(':').next_back().unwrap_or(&fp.lib_id),
            fp.at.x,
            -fp.at.y,
            fp.rotation_deg,
            side
        ));
    }
    out
}

/// Packages a complete ready-to-order manufacturing ZIP bundle for JLCPCB, PCBWay, or OSH Park, with a preflight sheet.
pub fn export_fab_bundle(
    engine: &Engine,
    preset: FabPreset,
    out_zip_path: &Path,
) -> Result<PathBuf, String> {
    if let Some(parent) = out_zip_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let file = std::fs::File::create(out_zip_path).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipWriter::new(file);
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);

    let name = &engine.project.name;
    let mut layers = engine.pcb.copper_layers();
    layers.extend(
        [
            "F.SilkS",
            "B.SilkS",
            "F.Mask",
            "B.Mask",
            "F.Paste",
            "B.Paste",
            "Edge.Cuts",
        ]
        .into_iter()
        .map(String::from),
    );

    for layer in &layers {
        let ext = match (preset, layer.as_str()) {
            (FabPreset::OshPark, "F.Cu") => "GTL",
            (FabPreset::OshPark, "B.Cu") => "GBL",
            (FabPreset::OshPark, "F.Mask") => "GTS",
            (FabPreset::OshPark, "B.Mask") => "GBS",
            (FabPreset::OshPark, "F.SilkS") => "GTO",
            (FabPreset::OshPark, "B.SilkS") => "GBO",
            (FabPreset::OshPark, "Edge.Cuts") => "GKO",
            _ => "gbr",
        };
        let fname = if ext == "gbr" {
            format!("{}-{}.gbr", name, layer.replace('.', "_"))
        } else {
            format!("{}.{}", name, ext)
        };
        zip.start_file(fname, opts).map_err(|e| e.to_string())?;
        let gbr = export_layer_gerber_x2(&engine.pcb, layer);
        zip.write_all(gbr.as_bytes()).map_err(|e| e.to_string())?;
    }

    zip.start_file(format!("{}.drl", name), opts)
        .map_err(|e| e.to_string())?;
    zip.write_all(export_excellon_drill(&engine.pcb).as_bytes())
        .map_err(|e| e.to_string())?;

    let bom_rows = build_bom(&engine.schematic, &engine.pcb, &engine.project);
    zip.start_file(format!("{}-BOM.csv", name), opts)
        .map_err(|e| e.to_string())?;
    zip.write_all(export_bom_csv(&bom_rows).as_bytes())
        .map_err(|e| e.to_string())?;

    zip.start_file(format!("{}-CPL.csv", name), opts)
        .map_err(|e| e.to_string())?;
    zip.write_all(export_pick_and_place_csv(&engine.pcb, &engine.project).as_bytes())
        .map_err(|e| e.to_string())?;

    zip.start_file(format!("{}-ibom.html", name), opts)
        .map_err(|e| e.to_string())?;
    zip.write_all(export_interactive_bom_html(name, &bom_rows).as_bytes())
        .map_err(|e| e.to_string())?;

    let drc = run_drc(&engine.pcb, &engine.project, &RuleSet::default());
    let bb = engine.pcb.outline_bbox();
    let preflight = format!(
        "# BiruniCAD Manufacturing Preflight Sheet\n\n\
        - **Vendor Preset**: {}\n\
        - **Project**: {}\n\
        - **Active Variant**: {}\n\
        - **Board Dimensions**: {:.2} mm × {:.2} mm × {:.2} mm\n\
        - **Copper Layers**: {} ({})\n\
        - **Solder Mask / Finish**: {} / {}\n\
        - **Unique BOM Lines**: {} ({} total placed parts)\n\
        - **DRC Errors**: {}\n\
        - **Unrouted Connections**: {}\n",
        preset.name(),
        name,
        engine.project.active_variant.as_deref().unwrap_or("Default"),
        bb.width(),
        bb.height(),
        engine.pcb.thickness_mm,
        engine.pcb.copper_layers().len(),
        engine.pcb.copper_layers().join(", "),
        engine.pcb.stackup.solder_mask_color,
        engine.pcb.stackup.surface_finish,
        bom_rows.len(),
        engine.pcb.footprints.len(),
        drc.error_count(),
        drc.unconnected_count
    );
    zip.start_file("PREFLIGHT.md", opts)
        .map_err(|e| e.to_string())?;
    zip.write_all(preflight.as_bytes())
        .map_err(|e| e.to_string())?;

    zip.finish().map_err(|e| e.to_string())?;
    Ok(out_zip_path.to_path_buf())
}
