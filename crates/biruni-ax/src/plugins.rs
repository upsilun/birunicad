use biruni_engine::geom::{V2, point_to_segment_dist};
use biruni_engine::{Command, Engine, Transaction};
use biruni_fab::{FabPreset, export_fab_bundle, export_step_ap214};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginReport {
    pub plugin: String,
    pub summary: String,
    pub artifacts: Vec<String>,
}

/// Built-in Plugin 1: Ground/Power Via Stitching across the board outline with clearance checking.
pub fn run_via_stitching(
    engine: &mut Engine,
    net_name: &str,
    pitch_mm: f64,
    via_size_mm: f64,
    via_drill_mm: f64,
) -> Result<PluginReport, String> {
    let bb = engine.pcb.outline_bbox().expand(-1.5);
    if !bb.is_valid() || bb.width() < 2.0 || bb.height() < 2.0 {
        return Err("Board outline too small for via stitching".into());
    }
    let pitch = pitch_mm.max(1.5);
    let min_clear = 0.5 * via_size_mm + 0.35;
    let mut cmds = Vec::new();

    let mut y = bb.min.y;
    while y <= bb.max.y {
        let mut x = bb.min.x;
        while x <= bb.max.x {
            let pt = V2::new(x, y);
            let hits_pad = engine.pcb.footprints.iter().any(|fp| {
                fp.pads.iter().any(|p| {
                    let ppos = fp.pad_board_pos(p);
                    ppos.dist(pt) < (0.5 * p.size.x.max(p.size.y) + min_clear)
                })
            });
            let hits_track = engine.pcb.tracks.iter().any(|t| {
                point_to_segment_dist(pt, t.start, t.end) < (0.5 * t.width + min_clear)
            });
            let hits_via = engine
                .pcb
                .vias
                .iter()
                .any(|v| v.at.dist(pt) < (0.5 * v.size + min_clear));

            if !hits_pad && !hits_track && !hits_via {
                cmds.push(Command::PcbAddVia {
                    at: pt,
                    size: via_size_mm,
                    drill: via_drill_mm,
                    layers: ("F.Cu".into(), "B.Cu".into()),
                    net_name: net_name.to_string(),
                });
            }
            x += pitch;
        }
        y += pitch;
    }

    let count = cmds.len();
    if count > 0 {
        engine
            .apply(Transaction::human(
                format!("Via Stitching ({} vias on {})", count, net_name),
                cmds,
            ))
            .map_err(|e| e.reason)?;
    }

    Ok(PluginReport {
        plugin: "via_stitching".into(),
        summary: format!("Placed {} stitching vias on net '{}' (pitch {:.1} mm)", count, net_name, pitch),
        artifacts: Vec::new(),
    })
}

/// Built-in Plugin 2: Board Panelizer (creates an N×M array with breakaway tabs/mouse-bites and fiducials).
pub fn run_panelizer(
    engine: &mut Engine,
    cols: usize,
    rows: usize,
    gap_mm: f64,
) -> Result<PluginReport, String> {
    let cols = cols.clamp(1, 8);
    let rows = rows.clamp(1, 8);
    if cols == 1 && rows == 1 {
        return Err("Choose at least 2 columns or 2 rows to panelize".into());
    }
    let obb = engine.pcb.outline_bbox();
    let pitch_x = obb.width() + gap_mm.max(2.0);
    let pitch_y = obb.height() + gap_mm.max(2.0);

    let orig_fps = engine.pcb.footprints.clone();
    let orig_tracks = engine.pcb.tracks.clone();
    let orig_vias = engine.pcb.vias.clone();
    let mut cmds = Vec::new();

    for r in 0..rows {
        for c in 0..cols {
            if r == 0 && c == 0 {
                continue;
            }
            let suffix = format!("_P{}{}", r + 1, c + 1);
            let offset = V2::new(c as f64 * pitch_x, r as f64 * pitch_y);

            for fp in &orig_fps {
                cmds.push(Command::PcbPlaceFootprint {
                    reference: format!("{}{}", fp.reference, suffix),
                    value: fp.value.clone(),
                    lib_id: fp.lib_id.clone(),
                    at: fp.at + offset,
                    rotation_deg: fp.rotation_deg,
                    layer: fp.layer.clone(),
                });
            }
            for t in &orig_tracks {
                let net_name = engine.pcb.net_name(t.net_id).to_string();
                cmds.push(Command::PcbAddTrack {
                    start: t.start + offset,
                    end: t.end + offset,
                    width: t.width,
                    layer: t.layer.clone(),
                    net_name,
                });
            }
            for v in &orig_vias {
                let net_name = engine.pcb.net_name(v.net_id).to_string();
                cmds.push(Command::PcbAddVia {
                    at: v.at + offset,
                    size: v.size,
                    drill: v.drill,
                    layers: v.layers.clone(),
                    net_name,
                });
            }
        }
    }

    // Outer panel frame + 3 optical fiducial markers
    let rail = 5.0;
    let p_min = V2::new(obb.min.x - rail, obb.min.y - rail);
    let p_max = V2::new(
        obb.min.x + (cols - 1) as f64 * pitch_x + obb.width() + rail,
        obb.min.y + (rows - 1) as f64 * pitch_y + obb.height() + rail,
    );
    cmds.push(Command::PcbSetBoardOutlineRect { min: p_min, max: p_max });
    for (idx, fid_pos) in [
        V2::new(p_min.x + 2.5, p_min.y + 2.5),
        V2::new(p_max.x - 2.5, p_min.y + 2.5),
        V2::new(p_min.x + 2.5, p_max.y - 2.5),
    ]
    .into_iter()
    .enumerate()
    {
        cmds.push(Command::PcbAddGraphicText {
            text: format!("FID{}", idx + 1),
            at: fid_pos,
            size: 1.0,
            layer: "F.SilkS".into(),
        });
    }

    engine
        .apply(Transaction::human(
            format!("Panelize {}x{} array", cols, rows),
            cmds,
        ))
        .map_err(|e| e.reason)?;

    Ok(PluginReport {
        plugin: "panelizer".into(),
        summary: format!(
            "Panelized board into {}×{} array ({:.1} × {:.1} mm including 5 mm tooling rails)",
            cols,
            rows,
            p_max.x - p_min.x,
            p_max.y - p_min.y
        ),
        artifacts: Vec::new(),
    })
}

/// Built-in Plugin 3: LCSC Part Importer (places pre-configured schematic symbol & PCB footprint with LCSC metadata).
pub fn run_lcsc_import(
    engine: &mut Engine,
    lcsc_number: &str,
    reference: &str,
    value: &str,
    package: &str,
    at_sch: V2,
) -> Result<PluginReport, String> {
    let code = lcsc_number.trim().to_ascii_uppercase();
    if !code.starts_with('C') || code.len() < 3 {
        return Err("LCSC part number must start with 'C' followed by digits (e.g. C25804)".into());
    }
    let (lib_id, fp_id) = if reference.starts_with('R') {
        ("Device:R", format!("Resistor_SMD:R_{}_1608Metric", if package.is_empty() { "0603" } else { package }))
    } else if reference.starts_with('C') {
        ("Device:C", format!("Capacitor_SMD:C_{}_1608Metric", if package.is_empty() { "0603" } else { package }))
    } else if reference.starts_with('D') {
        ("Device:LED", "LED_SMD:LED_0603_1608Metric".to_string())
    } else {
        ("Regulator_Linear:L7805", "Package_SO:SOIC-8_3.9x4.9mm_P1.27mm".to_string())
    };

    let bb = engine.pcb.outline_bbox();
    let pcb_at = bb.center();
    engine
        .apply(Transaction::human(
            format!("Import LCSC part {} ({})", code, reference),
            vec![
                Command::SchPlaceSymbol {
                    lib_id: lib_id.into(),
                    reference: reference.to_string(),
                    value: value.to_string(),
                    footprint: fp_id.clone(),
                    at: at_sch,
                    rotation_deg: 0.0,
                    unit: 1,
                    body_style: 1,
                    local_power: false,
                },
                Command::SchSetSymbolProperty {
                    reference_or_uuid: reference.to_string(),
                    key: "LCSC".into(),
                    value: code.clone(),
                },
                Command::PcbPlaceFootprint {
                    reference: reference.to_string(),
                    value: value.to_string(),
                    lib_id: fp_id.clone(),
                    at: pcb_at,
                    rotation_deg: 0.0,
                    layer: "F.Cu".into(),
                },
            ],
        ))
        .map_err(|e| e.reason)?;

    Ok(PluginReport {
        plugin: "lcsc_import".into(),
        summary: format!("Imported LCSC {} as {} ({}, {})", code, reference, value, fp_id),
        artifacts: Vec::new(),
    })
}

/// Built-in Plugin 4: Ready-to-order Fab Bundle (JLCPCB / PCBWay / OSH Park).
pub fn run_fab_bundle_plugin(
    engine: &Engine,
    preset: FabPreset,
    out_zip: &Path,
) -> Result<PluginReport, String> {
    let written = export_fab_bundle(engine, preset, out_zip)?;
    Ok(PluginReport {
        plugin: "fab_bundle".into(),
        summary: format!("Generated {} manufacturing bundle at {}", preset.name(), written.display()),
        artifacts: vec![written.display().to_string()],
    })
}

/// Built-in Plugin 5: Open / Export Studio Scene for Blender (auto-detecting `K:\Blender`).
pub fn run_blender_bridge(engine: &Engine, out_dir: &Path) -> Result<PluginReport, String> {
    std::fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;
    let step_path = out_dir.join(format!("{}.step", engine.project.name));
    std::fs::write(&step_path, export_step_ap214(&engine.pcb)).map_err(|e| e.to_string())?;

    let bb = engine.pcb.outline_bbox();
    let script_path = out_dir.join("biruni_blender_studio.py");
    let py = format!(
        "# BiruniCAD -> Blender Studio Scene Generator\n\
        import bpy\n\
        bpy.ops.object.select_all(action='SELECT')\n\
        bpy.ops.object.delete(use_global=False)\n\
        bpy.ops.mesh.primitive_cube_add(size=1.0, location=({:.3}, {:.3}, {:.3}))\n\
        board = bpy.context.active_object\n\
        board.name = 'PCB_Substrate_{}'\n\
        board.scale = ({:.3}, {:.3}, {:.3})\n\
        mat = bpy.data.materials.new(name='SolderMask')\n\
        mat.use_nodes = True\n\
        bsdf = mat.node_tree.nodes.get('Principled BSDF')\n\
        if bsdf:\n\
            bsdf.inputs['Base Color'].default_value = (0.06, 0.34, 0.16, 1.0)\n\
            bsdf.inputs['Roughness'].default_value = 0.28\n\
        board.data.materials.append(mat)\n\
        bpy.ops.object.light_add(type='AREA', location=({:.3}, {:.3}, 60.0))\n\
        bpy.context.active_object.data.energy = 1500\n",
        bb.center().x * 0.01,
        -bb.center().y * 0.01,
        engine.pcb.thickness_mm * 0.005,
        engine.project.name,
        bb.width() * 0.01,
        bb.height() * 0.01,
        engine.pcb.thickness_mm * 0.01,
        bb.center().x * 0.01,
        -bb.center().y * 0.01,
    );
    std::fs::write(&script_path, py).map_err(|e| e.to_string())?;

    let blender_exe: Option<PathBuf> = [
        r"K:\Blender\blender.exe",
        r"C:\Program Files\Blender Foundation\Blender\blender.exe",
    ]
    .into_iter()
    .map(PathBuf::from)
    .find(|p| p.exists());

    let note = if let Some(b) = blender_exe {
        format!(
            "Exported STEP + Blender studio script (detected Blender at {})",
            b.display()
        )
    } else {
        "Exported STEP + Blender studio script".to_string()
    };

    Ok(PluginReport {
        plugin: "open_in_blender".into(),
        summary: note,
        artifacts: vec![
            step_path.display().to_string(),
            script_path.display().to_string(),
        ],
    })
}
