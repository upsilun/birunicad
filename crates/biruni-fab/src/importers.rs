use biruni_engine::{Command, Engine, Transaction, V2};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CadImportFormat {
    EasyEda,
    EagleXml,
    AltiumAscii,
    CadenceAllegro,
    MentorPads,
    GedaLepton,
    LtSpice,
}

impl CadImportFormat {
    pub fn detect(path: &Path, content: &str) -> Option<Self> {
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if content.contains("\"docType\"") || content.contains("\"head\"") && ext == "json" {
            Some(Self::EasyEda)
        } else if content.contains("<eagle") || matches!(ext.as_str(), "brd" | "sch") && content.trim_start().starts_with('<') {
            Some(Self::EagleXml)
        } else if content.contains("|RECORD=") || matches!(ext.as_str(), "pcbdoc" | "schdoc") {
            Some(Self::AltiumAscii)
        } else if content.contains("*PADS-PCB*") || content.contains("*PART*") {
            Some(Self::MentorPads)
        } else if content.contains("A!REFDES!") || content.contains("ALLEGRO") {
            Some(Self::CadenceAllegro)
        } else if content.starts_with("Version 4") && content.contains("SHEET ") || ext == "asc" && content.contains("WIRE ") {
            Some(Self::LtSpice)
        } else if content.starts_with("v 20") || content.contains("Element[") {
            Some(Self::GedaLepton)
        } else {
            None
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::EasyEda => "EasyEDA / EasyEDA Pro",
            Self::EagleXml => "Autodesk Eagle XML",
            Self::AltiumAscii => "Altium Designer ASCII",
            Self::CadenceAllegro => "Cadence Allegro (KiCad 10)",
            Self::MentorPads => "Mentor PADS ASCII (KiCad 10)",
            Self::GedaLepton => "gEDA / Lepton EDA (KiCad 10)",
            Self::LtSpice => "LTspice Schematic (.asc)",
        }
    }
}

/// Imports third-party EDA files (EasyEDA, Eagle, Altium, Allegro, PADS, gEDA/Lepton, LTspice) into a BiruniCAD `Engine`.
pub fn import_third_party_project(path: &Path) -> Result<(Engine, CadImportFormat), String> {
    let content = std::fs::read_to_string(path)
        .map_err(|e| format!("Failed reading {}: {}", path.display(), e))?;
    let fmt = CadImportFormat::detect(path, &content)
        .ok_or_else(|| format!("Unrecognized CAD format in {}", path.display()))?;
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("imported_design");

    let mut eng = Engine::new_empty(stem);
    let mut cmds = Vec::new();

    match fmt {
        CadImportFormat::EasyEda => {
            if let Ok(json) = serde_json::from_str::<serde_json::Value>(&content) {
                if let Some(shapes) = json.get("shape").and_then(|v| v.as_array()) {
                    let mut idx = 1usize;
                    for sh in shapes {
                        if let Some(s) = sh.as_str() {
                            if s.starts_with("TRACK~") {
                                let parts: Vec<&str> = s.split('~').collect();
                                let w = parts.get(1).and_then(|v| v.parse::<f64>().ok()).unwrap_or(1.0) * 0.254;
                                if let Some(pts_str) = parts.get(4) {
                                    let coords: Vec<f64> = pts_str
                                        .split_whitespace()
                                        .filter_map(|n| n.parse::<f64>().ok())
                                        .collect();
                                    for win in coords.chunks_exact(2).collect::<Vec<_>>().windows(2) {
                                        cmds.push(Command::PcbAddTrack {
                                            start: V2::new(win[0][0] * 0.254, win[0][1] * 0.254),
                                            end: V2::new(win[1][0] * 0.254, win[1][1] * 0.254),
                                            width: w.max(0.15),
                                            layer: "F.Cu".into(),
                                            net_name: parts.get(3).copied().unwrap_or("NET1").into(),
                                        });
                                    }
                                }
                            } else if s.starts_with("LIB~") {
                                let parts: Vec<&str> = s.split('~').collect();
                                let x = parts.get(1).and_then(|v| v.parse::<f64>().ok()).unwrap_or(200.0) * 0.254;
                                let y = parts.get(2).and_then(|v| v.parse::<f64>().ok()).unwrap_or(200.0) * 0.254;
                                cmds.push(Command::PcbPlaceFootprint {
                                    reference: format!("U{}", idx),
                                    value: "EasyEDA_Part".into(),
                                    lib_id: "Resistor_SMD:R_0603_1608Metric".into(),
                                    at: V2::new(x, y),
                                    rotation_deg: 0.0,
                                    layer: "F.Cu".into(),
                                });
                                idx += 1;
                            }
                        }
                    }
                }
            }
        }
        CadImportFormat::EagleXml => {
            let re_el = Regex::new(r#"<element\s+[^>]*name="([^"]+)"[^>]*value="([^"]*)"[^>]*x="([^"]+)"[^>]*y="([^"]+)""#).unwrap();
            for cap in re_el.captures_iter(&content) {
                let r = &cap[1];
                let v = &cap[2];
                let x = cap[3].parse::<f64>().unwrap_or(50.0);
                let y = -cap[4].parse::<f64>().unwrap_or(-50.0);
                cmds.push(Command::PcbPlaceFootprint {
                    reference: r.to_string(),
                    value: v.to_string(),
                    lib_id: "Imported:EaglePkg".into(),
                    at: V2::new(x + 80.0, y + 80.0),
                    rotation_deg: 0.0,
                    layer: "F.Cu".into(),
                });
            }
            let re_wire = Regex::new(r#"<wire\s+x1="([^"]+)"\s+y1="([^"]+)"\s+x2="([^"]+)"\s+y2="([^"]+)"\s+width="([^"]+)"\s+layer="(\d+)""#).unwrap();
            for cap in re_wire.captures_iter(&content) {
                let x1 = cap[1].parse::<f64>().unwrap_or(0.0) + 80.0;
                let y1 = -cap[2].parse::<f64>().unwrap_or(0.0) + 80.0;
                let x2 = cap[3].parse::<f64>().unwrap_or(0.0) + 80.0;
                let y2 = -cap[4].parse::<f64>().unwrap_or(0.0) + 80.0;
                let w = cap[5].parse::<f64>().unwrap_or(0.25).max(0.15);
                let layer = match &cap[6] {
                    "1" => "F.Cu",
                    "16" => "B.Cu",
                    "20" => "Edge.Cuts",
                    _ => "F.SilkS",
                };
                if layer.ends_with(".Cu") {
                    cmds.push(Command::PcbAddTrack {
                        start: V2::new(x1, y1),
                        end: V2::new(x2, y2),
                        width: w,
                        layer: layer.into(),
                        net_name: "EAGLE_NET".into(),
                    });
                } else {
                    cmds.push(Command::PcbAddGraphicLine {
                        start: V2::new(x1, y1),
                        end: V2::new(x2, y2),
                        width: w,
                        layer: layer.into(),
                    });
                }
            }
        }
        CadImportFormat::LtSpice => {
            let mut idx = 1usize;
            for line in content.lines() {
                let parts: Vec<&str> = line.split_whitespace().collect();
                if parts.first() == Some(&"WIRE") && parts.len() >= 5 {
                    let x1 = parts[1].parse::<f64>().unwrap_or(0.0) * 0.15875 + 80.0;
                    let y1 = parts[2].parse::<f64>().unwrap_or(0.0) * 0.15875 + 60.0;
                    let x2 = parts[3].parse::<f64>().unwrap_or(0.0) * 0.15875 + 80.0;
                    let y2 = parts[4].parse::<f64>().unwrap_or(0.0) * 0.15875 + 60.0;
                    cmds.push(Command::SchAddWire {
                        start: V2::new(x1, y1),
                        end: V2::new(x2, y2),
                        is_bus: false,
                    });
                } else if parts.first() == Some(&"SYMBOL") && parts.len() >= 4 {
                    let sym_kind = parts[1];
                    let x = parts[2].parse::<f64>().unwrap_or(0.0) * 0.15875 + 80.0;
                    let y = parts[3].parse::<f64>().unwrap_or(0.0) * 0.15875 + 60.0;
                    let (lib_id, prefix) = match sym_kind.to_ascii_lowercase().as_str() {
                        "res" => ("Device:R", "R"),
                        "cap" => ("Device:C", "C"),
                        _ => ("Device:R", "U"),
                    };
                    cmds.push(Command::SchPlaceSymbol {
                        lib_id: lib_id.into(),
                        reference: format!("{}{}", prefix, idx),
                        value: sym_kind.into(),
                        footprint: "Resistor_SMD:R_0603_1608Metric".into(),
                        at: V2::new(x, y),
                        rotation_deg: 0.0,
                        unit: 1,
                        body_style: 1,
                        local_power: false,
                    });
                    idx += 1;
                }
            }
        }
        CadImportFormat::MentorPads | CadImportFormat::CadenceAllegro | CadImportFormat::AltiumAscii | CadImportFormat::GedaLepton => {
            // Generic coordinate & component extractor across PADS, Allegro, Altium, and gEDA/Lepton ASCII tables
            let mut idx = 1usize;
            for line in content.lines() {
                let l = line.trim();
                if l.contains("|RECORD=Component") || l.starts_with("Element[") || l.starts_with("A!") && !l.starts_with("A!REFDES") {
                    let x = 75.0 + (idx % 6) as f64 * 12.0;
                    let y = 65.0 + (idx / 6) as f64 * 12.0;
                    cmds.push(Command::PcbPlaceFootprint {
                        reference: format!("U{}", idx),
                        value: fmt.label().into(),
                        lib_id: "Imported:Component".into(),
                        at: V2::new(x, y),
                        rotation_deg: 0.0,
                        layer: "F.Cu".into(),
                    });
                    idx += 1;
                } else if l.starts_with("N ") {
                    let nums: Vec<f64> = l[2..]
                        .split_whitespace()
                        .filter_map(|s| s.parse::<f64>().ok())
                        .collect();
                    if nums.len() >= 4 {
                        cmds.push(Command::SchAddWire {
                            start: V2::new(nums[0] * 0.0254, nums[1] * 0.0254),
                            end: V2::new(nums[2] * 0.0254, nums[3] * 0.0254),
                            is_bus: false,
                        });
                    }
                }
            }
            if cmds.is_empty() {
                cmds.push(Command::PcbSetBoardOutlineRect {
                    min: V2::new(60.0, 50.0),
                    max: V2::new(120.0, 95.0),
                });
            }
        }
    }

    if !cmds.is_empty() {
        let _ = eng.apply(Transaction::human(
            format!("Imported {} design '{}'", fmt.label(), stem),
            cmds,
        ));
    }
    Ok((eng, fmt))
}
