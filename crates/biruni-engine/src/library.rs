use crate::geom::V2;
use crate::pcb::{Footprint, PcbBoard, make_default_footprint_for};
use crate::sym::{FillType, LibSymbol, PinElectricalType, SymbolGraphic, SymbolLibrary, SymbolPin};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DemoProjectInfo {
    pub name: String,
    pub pro_path: PathBuf,
    pub has_pcb: bool,
    pub has_sch: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryHit {
    pub kind: String, // "symbol" or "footprint"
    pub library: String,
    pub name: String,
    pub full_id: String,
    pub source_path: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct LibraryManager {
    pub stock_data_home: Option<PathBuf>,
    pub symbol_lib_files: BTreeMap<String, PathBuf>,
    pub footprint_lib_dirs: BTreeMap<String, PathBuf>,
    pub builtin_symbols: BTreeMap<String, LibSymbol>,
    pub cached_sym_libs: BTreeMap<String, Vec<LibSymbol>>,
    pub demos: Vec<DemoProjectInfo>,
}

impl Default for LibraryManager {
    fn default() -> Self {
        Self::discover()
    }
}

impl LibraryManager {
    pub fn discover() -> Self {
        let stock = discover_kicad_share_dir();
        let mut mgr = Self {
            stock_data_home: stock.clone(),
            symbol_lib_files: BTreeMap::new(),
            footprint_lib_dirs: BTreeMap::new(),
            builtin_symbols: create_builtin_symbols(),
            cached_sym_libs: BTreeMap::new(),
            demos: Vec::new(),
        };
        if let Some(share) = &stock {
            let sym_dir = share.join("symbols");
            if let Ok(entries) = std::fs::read_dir(&sym_dir) {
                for e in entries.flatten() {
                    let p = e.path();
                    if p.extension().and_then(|s| s.to_str()) == Some("kicad_sym") {
                        if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                            mgr.symbol_lib_files.insert(stem.to_string(), p);
                        }
                    }
                }
            }
            let fp_dir = share.join("footprints");
            if let Ok(entries) = std::fs::read_dir(&fp_dir) {
                for e in entries.flatten() {
                    let p = e.path();
                    if p.extension().and_then(|s| s.to_str()) == Some("pretty") {
                        if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                            mgr.footprint_lib_dirs.insert(stem.to_string(), p);
                        }
                    }
                }
            }
            let demos_dir = share.join("demos");
            mgr.scan_demos(&demos_dir);
        }
        mgr
    }

    fn scan_demos(&mut self, dir: &Path) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                if let Ok(sub) = std::fs::read_dir(&p) {
                    for f in sub.flatten() {
                        let fp = f.path();
                        if fp.extension().and_then(|s| s.to_str()) == Some("kicad_pro") {
                            let stem = fp.file_stem().and_then(|s| s.to_str()).unwrap_or("demo");
                            let has_pcb = fp.with_extension("kicad_pcb").exists();
                            let has_sch = fp.with_extension("kicad_sch").exists();
                            self.demos.push(DemoProjectInfo {
                                name: stem.to_string(),
                                pro_path: fp,
                                has_pcb,
                                has_sch,
                            });
                        }
                    }
                }
            }
        }
        self.demos.sort_by(|a, b| a.name.cmp(&b.name));
    }

    pub fn load_symbol_lib(&mut self, lib_name: &str) -> &[LibSymbol] {
        if !self.cached_sym_libs.contains_key(lib_name) {
            let syms = if let Some(path) = self.symbol_lib_files.get(lib_name) {
                std::fs::read_to_string(path)
                    .ok()
                    .and_then(|txt| SymbolLibrary::parse(&txt).ok())
                    .map(|mut lib| {
                        for s in &mut lib.symbols {
                            if !s.id.contains(':') {
                                s.id = format!("{}:{}", lib_name, s.id);
                            }
                        }
                        lib.symbols
                    })
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            self.cached_sym_libs.insert(lib_name.to_string(), syms);
        }
        self.cached_sym_libs.get(lib_name).map(|v| v.as_slice()).unwrap_or(&[])
    }

    pub fn get_symbol(&mut self, full_id: &str) -> Option<LibSymbol> {
        if let Some(b) = self.builtin_symbols.get(full_id) {
            return Some(b.clone());
        }
        if let Some((lib, name)) = full_id.split_once(':') {
            let syms = self.load_symbol_lib(lib);
            if let Some(found) = syms
                .iter()
                .find(|s| s.id == full_id || s.id.split(':').next_back() == Some(name))
            {
                return Some(found.clone());
            }
        }
        None
    }

    pub fn get_footprint(&self, full_id: &str, reference: &str, value: &str, at: V2) -> Footprint {
        if let Some((lib, name)) = full_id.split_once(':') {
            if let Some(dir) = self.footprint_lib_dirs.get(lib) {
                let mod_path = dir.join(format!("{}.kicad_mod", name));
                if let Ok(src) = std::fs::read_to_string(&mod_path) {
                    if let Ok(mut fp) = PcbBoard::parse_footprint_mod(&src) {
                        fp.lib_id = full_id.to_string();
                        fp.reference = reference.to_string();
                        fp.value = value.to_string();
                        fp.at = at;
                        fp.dirty = true;
                        fp.raw_sexpr = None;
                        return fp;
                    }
                }
            }
        }
        make_default_footprint_for(reference, value, full_id, at)
    }

    pub fn resolve_3d_model_path(&self, raw_path: &str, project_dir: Option<&Path>) -> Option<PathBuf> {
        let mut p = raw_path.to_string();
        if let Some(pdir) = project_dir {
            p = p.replace("${KIPRJMOD}", &pdir.to_string_lossy());
        }
        if let Some(share) = &self.stock_data_home {
            let m3d = share.join("3dmodels").to_string_lossy().to_string();
            for var in [
                "${KICAD10_3DMODEL_DIR}",
                "${KICAD9_3DMODEL_DIR}",
                "${KICAD8_3DMODEL_DIR}",
                "${KICAD7_3DMODEL_DIR}",
                "${KICAD6_3DMODEL_DIR}",
                "${KISYS3DMOD}",
            ] {
                p = p.replace(var, &m3d);
            }
        }
        let pb = PathBuf::from(&p);
        if pb.exists() {
            return Some(pb);
        }
        // KiCad 10 STEP-first fallback: if .wrl was referenced, check .step / .stp
        if pb.extension().and_then(|s| s.to_str()) == Some("wrl") {
            let step = pb.with_extension("step");
            if step.exists() {
                return Some(step);
            }
            let stp = pb.with_extension("stp");
            if stp.exists() {
                return Some(stp);
            }
        }
        None
    }

    pub fn search_footprints(&self, query: &str, limit: usize) -> Vec<LibraryHit> {
        let q = query.trim().to_ascii_lowercase();
        let mut hits = Vec::new();
        for (lib, dir) in &self.footprint_lib_dirs {
            if !q.is_empty() && !lib.to_ascii_lowercase().contains(&q) && hits.len() >= limit {
                continue;
            }
            if let Ok(entries) = std::fs::read_dir(dir) {
                for e in entries.flatten() {
                    let p = e.path();
                    if p.extension().and_then(|s| s.to_str()) == Some("kicad_mod") {
                        if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                            let full = format!("{}:{}", lib, stem);
                            if q.is_empty() || full.to_ascii_lowercase().contains(&q) {
                                hits.push(LibraryHit {
                                    kind: "footprint".to_string(),
                                    library: lib.clone(),
                                    name: stem.to_string(),
                                    full_id: full,
                                    source_path: Some(p),
                                });
                                if hits.len() >= limit {
                                    return hits;
                                }
                            }
                        }
                    }
                }
            }
        }
        hits
    }

    pub fn search_symbols(&mut self, query: &str, limit: usize) -> Vec<LibraryHit> {
        let q = query.trim().to_ascii_lowercase();
        let mut hits = Vec::new();
        for id in self.builtin_symbols.keys() {
            if q.is_empty() || id.to_ascii_lowercase().contains(&q) {
                let (lib, name) = id.split_once(':').unwrap_or(("Builtin", id));
                hits.push(LibraryHit {
                    kind: "symbol".to_string(),
                    library: lib.to_string(),
                    name: name.to_string(),
                    full_id: id.clone(),
                    source_path: None,
                });
                if hits.len() >= limit {
                    return hits;
                }
            }
        }
        let priority_libs = [
            "Device",
            "power",
            "Regulator_Linear",
            "Amplifier_Operational",
            "Connector_Generic",
            "MCU_Microchip_PIC16",
            "74xx",
            "Transistor_BJT",
            "Diode",
        ];
        let mut ordered_libs: Vec<String> = priority_libs
            .iter()
            .filter(|&&l| self.symbol_lib_files.contains_key(l))
            .map(|&l| l.to_string())
            .collect();
        for k in self.symbol_lib_files.keys() {
            if !ordered_libs.contains(k) && (q.is_empty() || k.to_ascii_lowercase().contains(&q) || ordered_libs.len() < 24) {
                ordered_libs.push(k.clone());
            }
        }
        for lib in ordered_libs {
            let path = self.symbol_lib_files.get(&lib).cloned();
            let syms = self.load_symbol_lib(&lib);
            for s in syms {
                if q.is_empty() || s.id.to_ascii_lowercase().contains(&q) {
                    let name = s.id.split(':').next_back().unwrap_or(&s.id).to_string();
                    hits.push(LibraryHit {
                        kind: "symbol".to_string(),
                        library: lib.clone(),
                        name,
                        full_id: s.id.clone(),
                        source_path: path.clone(),
                    });
                    if hits.len() >= limit {
                        return hits;
                    }
                }
            }
        }
        hits
    }
}

pub fn discover_kicad_share_dir() -> Option<PathBuf> {
    if let Ok(env_dir) = std::env::var("KICAD_STOCK_DATA_HOME") {
        let p = PathBuf::from(env_dir);
        if p.exists() {
            return Some(p);
        }
    }
    let candidates = [
        r"K:\KiCAD\share\kicad",
        r"C:\Program Files\KiCad\10.0\share\kicad",
        r"C:\Program Files\KiCad\9.0\share\kicad",
        r"D:\KiCad\share\kicad",
        "/usr/share/kicad",
        "/Applications/KiCad/KiCad.app/Contents/SharedSupport",
    ];
    for c in candidates {
        let p = PathBuf::from(c);
        if p.exists() {
            return Some(p);
        }
    }
    None
}

fn create_builtin_symbols() -> BTreeMap<String, LibSymbol> {
    let mut map = BTreeMap::new();

    // Device:R
    let mut r = LibSymbol {
        id: "Device:R".to_string(),
        properties: BTreeMap::from([
            ("Reference".into(), "R".into()),
            ("Value".into(), "10k".into()),
            ("Footprint".into(), "Resistor_SMD:R_0603_1608Metric".into()),
        ]),
        graphics: vec![SymbolGraphic::Rectangle {
            start: V2::new(-1.016, 2.54),
            end: V2::new(1.016, -2.54),
            stroke_width: 0.254,
            fill: FillType::Background,
            unit: 0,
            body_style: 1,
        }],
        pins: vec![
            SymbolPin {
                number: "1".into(),
                name: "~".into(),
                elec_type: PinElectricalType::Passive,
                shape: "line".into(),
                at: V2::new(0.0, 3.81),
                angle_deg: 270.0,
                length: 1.27,
                unit: 1,
                body_style: 1,
                hidden: false,
                jumper_group: None,
            },
            SymbolPin {
                number: "2".into(),
                name: "~".into(),
                elec_type: PinElectricalType::Passive,
                shape: "line".into(),
                at: V2::new(0.0, -3.81),
                angle_deg: 90.0,
                length: 1.27,
                unit: 1,
                body_style: 1,
                hidden: false,
                jumper_group: None,
            },
        ],
        dirty: true,
        ..LibSymbol::default()
    };
    r.hide_pin_names = true;
    map.insert(r.id.clone(), r);

    // Device:C
    let mut c = LibSymbol {
        id: "Device:C".to_string(),
        hide_pin_names: true,
        properties: BTreeMap::from([
            ("Reference".into(), "C".into()),
            ("Value".into(), "100nF".into()),
            ("Footprint".into(), "Capacitor_SMD:C_0603_1608Metric".into()),
        ]),
        graphics: vec![
            SymbolGraphic::Polyline {
                pts: vec![V2::new(-2.032, 0.762), V2::new(2.032, 0.762)],
                stroke_width: 0.508,
                fill: FillType::None,
                unit: 0,
                body_style: 1,
            },
            SymbolGraphic::Polyline {
                pts: vec![V2::new(-2.032, -0.762), V2::new(2.032, -0.762)],
                stroke_width: 0.508,
                fill: FillType::None,
                unit: 0,
                body_style: 1,
            },
        ],
        pins: vec![
            SymbolPin {
                number: "1".into(),
                name: "~".into(),
                elec_type: PinElectricalType::Passive,
                shape: "line".into(),
                at: V2::new(0.0, 3.81),
                angle_deg: 270.0,
                length: 3.048,
                unit: 1,
                body_style: 1,
                hidden: false,
                jumper_group: None,
            },
            SymbolPin {
                number: "2".into(),
                name: "~".into(),
                elec_type: PinElectricalType::Passive,
                shape: "line".into(),
                at: V2::new(0.0, -3.81),
                angle_deg: 90.0,
                length: 3.048,
                unit: 1,
                body_style: 1,
                hidden: false,
                jumper_group: None,
            },
        ],
        dirty: true,
        ..LibSymbol::default()
    };
    map.insert(c.id.clone(), c.clone());
    c.id = "Device:LED".to_string();
    c.properties.insert("Reference".into(), "D".into());
    c.properties.insert("Value".into(), "LED".into());
    c.properties.insert("Footprint".into(), "LED_SMD:LED_0603_1608Metric".into());
    map.insert(c.id.clone(), c);

    // power:VCC & power:GND
    for (rail, y_dir) in [("VCC", 1.0), ("GND", -1.0)] {
        let pwr = LibSymbol {
            id: format!("power:{}", rail),
            is_power: true,
            in_bom: true,
            on_board: true,
            hide_pin_names: true,
            hide_pin_numbers: true,
            properties: BTreeMap::from([
                ("Reference".into(), "#PWR".into()),
                ("Value".into(), rail.into()),
            ]),
            graphics: vec![SymbolGraphic::Polyline {
                pts: vec![
                    V2::new(-1.27, 1.27 * y_dir),
                    V2::new(0.0, 2.54 * y_dir),
                    V2::new(1.27, 1.27 * y_dir),
                ],
                stroke_width: 0.254,
                fill: FillType::None,
                unit: 0,
                body_style: 1,
            }],
            pins: vec![SymbolPin {
                number: "1".into(),
                name: rail.into(),
                elec_type: PinElectricalType::PowerIn,
                shape: "line".into(),
                at: V2::new(0.0, 0.0),
                angle_deg: if y_dir > 0.0 { 90.0 } else { 270.0 },
                length: 1.27,
                unit: 1,
                body_style: 1,
                hidden: false,
                jumper_group: None,
            }],
            dirty: true,
            ..LibSymbol::default()
        };
        map.insert(pwr.id.clone(), pwr);
    }

    // Regulator_Linear:L7805
    let reg = LibSymbol {
        id: "Regulator_Linear:L7805".to_string(),
        properties: BTreeMap::from([
            ("Reference".into(), "U".into()),
            ("Value".into(), "L7805".into()),
            ("Footprint".into(), "Package_TO_SOT_THT:TO-220-3_Vertical".into()),
        ]),
        graphics: vec![SymbolGraphic::Rectangle {
            start: V2::new(-5.08, 3.81),
            end: V2::new(5.08, -3.81),
            stroke_width: 0.254,
            fill: FillType::Background,
            unit: 0,
            body_style: 1,
        }],
        pins: vec![
            SymbolPin {
                number: "1".into(),
                name: "IN".into(),
                elec_type: PinElectricalType::PowerIn,
                shape: "line".into(),
                at: V2::new(-7.62, 1.27),
                angle_deg: 0.0,
                length: 2.54,
                unit: 1,
                body_style: 1,
                hidden: false,
                jumper_group: None,
            },
            SymbolPin {
                number: "2".into(),
                name: "GND".into(),
                elec_type: PinElectricalType::PowerIn,
                shape: "line".into(),
                at: V2::new(0.0, -6.35),
                angle_deg: 90.0,
                length: 2.54,
                unit: 1,
                body_style: 1,
                hidden: false,
                jumper_group: None,
            },
            SymbolPin {
                number: "3".into(),
                name: "OUT".into(),
                elec_type: PinElectricalType::PowerOut,
                shape: "line".into(),
                at: V2::new(7.62, 1.27),
                angle_deg: 180.0,
                length: 2.54,
                unit: 1,
                body_style: 1,
                hidden: false,
                jumper_group: None,
            },
        ],
        dirty: true,
        ..LibSymbol::default()
    };
    map.insert(reg.id.clone(), reg);

    map
}
