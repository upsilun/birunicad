use crate::sexpr::{self, SExpr};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetClass {
    pub name: String,
    pub clearance_mm: f64,
    pub track_width_mm: f64,
    pub via_diameter_mm: f64,
    pub via_drill_mm: f64,
    pub diff_pair_width_mm: f64,
    pub diff_pair_gap_mm: f64,
    pub target_impedance_ohm: Option<f64>,
    pub max_delay_ps: Option<f64>,
}

impl Default for NetClass {
    fn default() -> Self {
        Self {
            name: "Default".to_string(),
            clearance_mm: 0.2,
            track_width_mm: 0.25,
            via_diameter_mm: 0.6,
            via_drill_mm: 0.3,
            diff_pair_width_mm: 0.2,
            diff_pair_gap_mm: 0.2,
            target_impedance_ohm: None,
            max_delay_ps: None,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VariantComponentOverride {
    pub dnp: Option<bool>,
    pub value: Option<String>,
    pub footprint: Option<String>,
    pub fields: BTreeMap<String, String>,
}

/// KiCad 10 Design Variant definition
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DesignVariant {
    pub name: String,
    pub description: String,
    pub overrides: BTreeMap<String, VariantComponentOverride>,
}

impl DesignVariant {
    pub fn new(name: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            overrides: BTreeMap::new(),
        }
    }
}

/// KiCad 10 Time-Domain & Length Track Tuning Profile
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TuningProfile {
    pub name: String,
    pub use_time_domain: bool,
    pub target_length_mm: f64,
    pub tolerance_mm: f64,
    pub target_delay_ps: f64,
    pub tolerance_ps: f64,
    pub max_skew_ps: f64,
    pub max_amplitude_mm: f64,
    pub min_spacing_mm: f64,
    pub net_filter: String,
}

impl Default for TuningProfile {
    fn default() -> Self {
        Self {
            name: "HighSpeed_DDR_Clk".to_string(),
            use_time_domain: true,
            target_length_mm: 25.0,
            tolerance_mm: 0.5,
            target_delay_ps: 165.0,
            tolerance_ps: 3.0,
            max_skew_ps: 2.0,
            max_amplitude_mm: 2.0,
            min_spacing_mm: 0.6,
            net_filter: "*CLK*".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StackupLayer {
    pub name: String,
    pub kind: String, // "copper", "core", "prepreg", "Top Solder Mask", etc.
    pub thickness_mm: f64,
    pub epsilon_r: f64,
    pub loss_tangent: f64,
    pub color: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StackupConfig {
    pub preset_name: String,
    pub total_thickness_mm: f64,
    pub solder_mask_color: String,
    pub silkscreen_color: String,
    pub surface_finish: String,
    pub layers: Vec<StackupLayer>,
}

impl Default for StackupConfig {
    fn default() -> Self {
        Self::two_layer_fr4()
    }
}

impl StackupConfig {
    pub fn two_layer_fr4() -> Self {
        Self {
            preset_name: "2-Layer Standard FR4 (1.6 mm)".to_string(),
            total_thickness_mm: 1.6,
            solder_mask_color: "Green".to_string(),
            silkscreen_color: "White".to_string(),
            surface_finish: "HASL / ENIG".to_string(),
            layers: vec![
                StackupLayer {
                    name: "F.Mask".to_string(),
                    kind: "Top Solder Mask".to_string(),
                    thickness_mm: 0.01,
                    epsilon_r: 3.3,
                    loss_tangent: 0.02,
                    color: Some("Green".to_string()),
                },
                StackupLayer {
                    name: "F.Cu".to_string(),
                    kind: "copper".to_string(),
                    thickness_mm: 0.035,
                    epsilon_r: 1.0,
                    loss_tangent: 0.0,
                    color: None,
                },
                StackupLayer {
                    name: "dielectric 1".to_string(),
                    kind: "core".to_string(),
                    thickness_mm: 1.51,
                    epsilon_r: 4.5,
                    loss_tangent: 0.02,
                    color: None,
                },
                StackupLayer {
                    name: "B.Cu".to_string(),
                    kind: "copper".to_string(),
                    thickness_mm: 0.035,
                    epsilon_r: 1.0,
                    loss_tangent: 0.0,
                    color: None,
                },
                StackupLayer {
                    name: "B.Mask".to_string(),
                    kind: "Bottom Solder Mask".to_string(),
                    thickness_mm: 0.01,
                    epsilon_r: 3.3,
                    loss_tangent: 0.02,
                    color: Some("Green".to_string()),
                },
            ],
        }
    }

    pub fn four_layer_jlc7628() -> Self {
        Self {
            preset_name: "4-Layer JLCPCB JLC04161H-7628 (Impedance)".to_string(),
            total_thickness_mm: 1.6,
            solder_mask_color: "Matte Black".to_string(),
            silkscreen_color: "White".to_string(),
            surface_finish: "ENIG".to_string(),
            layers: vec![
                StackupLayer {
                    name: "F.Cu".to_string(),
                    kind: "copper".to_string(),
                    thickness_mm: 0.035,
                    epsilon_r: 1.0,
                    loss_tangent: 0.0,
                    color: None,
                },
                StackupLayer {
                    name: "prepreg 7628".to_string(),
                    kind: "prepreg".to_string(),
                    thickness_mm: 0.2104,
                    epsilon_r: 4.4,
                    loss_tangent: 0.02,
                    color: None,
                },
                StackupLayer {
                    name: "In1.Cu".to_string(),
                    kind: "copper".to_string(),
                    thickness_mm: 0.0175,
                    epsilon_r: 1.0,
                    loss_tangent: 0.0,
                    color: None,
                },
                StackupLayer {
                    name: "core".to_string(),
                    kind: "core".to_string(),
                    thickness_mm: 1.065,
                    epsilon_r: 4.6,
                    loss_tangent: 0.02,
                    color: None,
                },
                StackupLayer {
                    name: "In2.Cu".to_string(),
                    kind: "copper".to_string(),
                    thickness_mm: 0.0175,
                    epsilon_r: 1.0,
                    loss_tangent: 0.0,
                    color: None,
                },
                StackupLayer {
                    name: "prepreg 7628 2".to_string(),
                    kind: "prepreg".to_string(),
                    thickness_mm: 0.2104,
                    epsilon_r: 4.4,
                    loss_tangent: 0.02,
                    color: None,
                },
                StackupLayer {
                    name: "B.Cu".to_string(),
                    kind: "copper".to_string(),
                    thickness_mm: 0.035,
                    epsilon_r: 1.0,
                    loss_tangent: 0.0,
                    color: None,
                },
            ],
        }
    }

    /// Computes characteristic impedance Z0 (Ohms) and propagation delay (ps/mm) for a trace on `layer`.
    pub fn trace_impedance_and_delay(&self, layer: &str, width_mm: f64) -> (f64, f64) {
        let w = width_mm.max(0.05);
        let is_outer = matches!(layer, "F.Cu" | "B.Cu");
        let (h, er, t) = self.nearest_dielectric_for(layer);
        if is_outer {
            // Hammerstad-Jensen / IPC-2141 microstrip approximation
            let ratio = w / h;
            let eff_er = (er + 1.0) * 0.5
                + (er - 1.0) * 0.5 / (1.0 + 12.0 / ratio.max(0.02)).sqrt();
            let z0 = (87.0 / (er + 1.41).sqrt()) * (5.98 * h / (0.8 * w + t)).ln().max(0.15);
            // Speed of light c = 299.792458 mm/ns => 1000 / 299.792458 = 3.33564 ps/mm in vacuum
            let delay_ps_per_mm = 3.33564 * eff_er.sqrt();
            (z0.clamp(10.0, 220.0), delay_ps_per_mm)
        } else {
            // Stripline between two planes: full dielectric immersion (eff_er = er)
            let b = (2.0 * h + t).max(0.1);
            let z0 = (60.0 / er.sqrt()) * (1.9 * b / (0.8 * w + t)).ln().max(0.15);
            let delay_ps_per_mm = 3.33564 * er.sqrt();
            (z0.clamp(10.0, 200.0), delay_ps_per_mm)
        }
    }

    pub fn width_for_target_impedance(&self, layer: &str, target_z0: f64) -> f64 {
        let mut lo = 0.05_f64;
        let mut hi = 4.0_f64;
        for _ in 0..32 {
            let mid = 0.5 * (lo + hi);
            let (z, _) = self.trace_impedance_and_delay(layer, mid);
            if z > target_z0 {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        ((0.5 * (lo + hi)) * 1000.0).round() / 1000.0
    }

    fn nearest_dielectric_for(&self, layer: &str) -> (f64, f64, f64) {
        let mut cu_t = 0.035;
        let mut best_h: Option<(f64, f64)> = None;
        for (idx, l) in self.layers.iter().enumerate() {
            if l.name == layer {
                cu_t = l.thickness_mm.max(0.005);
                let prev = idx
                    .checked_sub(1)
                    .and_then(|i| self.layers.get(i))
                    .filter(|d| matches!(d.kind.as_str(), "core" | "prepreg"));
                let next = self
                    .layers
                    .get(idx + 1)
                    .filter(|d| matches!(d.kind.as_str(), "core" | "prepreg"));
                best_h = match (prev, next) {
                    (Some(a), Some(b)) => {
                        if a.thickness_mm <= b.thickness_mm {
                            Some((a.thickness_mm, a.epsilon_r))
                        } else {
                            Some((b.thickness_mm, b.epsilon_r))
                        }
                    }
                    (Some(a), None) => Some((a.thickness_mm, a.epsilon_r)),
                    (None, Some(b)) => Some((b.thickness_mm, b.epsilon_r)),
                    (None, None) => None,
                };
                break;
            }
        }
        let (h, er) = best_h.unwrap_or((0.21, 4.5));
        (h.max(0.05), er.max(1.0), cu_t)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KiCadProject {
    pub name: String,
    pub pro_path: Option<PathBuf>,
    pub netclasses: Vec<NetClass>,
    pub netclass_assignments: BTreeMap<String, String>,
    pub rule_severities: BTreeMap<String, String>,
    pub drc_exclusions: Vec<String>,
    pub text_variables: BTreeMap<String, String>,
    pub variants: Vec<DesignVariant>,
    pub active_variant: Option<String>,
    pub tuning_profiles: Vec<TuningProfile>,
    pub raw_json: Value,
    pub dirty: bool,
}

impl Default for KiCadProject {
    fn default() -> Self {
        Self {
            name: "untitled".to_string(),
            pro_path: None,
            netclasses: vec![NetClass::default()],
            netclass_assignments: BTreeMap::new(),
            rule_severities: BTreeMap::new(),
            drc_exclusions: Vec::new(),
            text_variables: BTreeMap::new(),
            variants: vec![
                DesignVariant::new("Production", "Default full production BOM"),
                DesignVariant::new("Prototype_Minimal", "Minimal bring-up variant"),
            ],
            active_variant: None,
            tuning_profiles: vec![TuningProfile::default()],
            raw_json: Value::Object(Map::new()),
            dirty: false,
        }
    }
}

impl KiCadProject {
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("Failed to read {}: {}", path.display(), e))?;
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("project")
            .to_string();
        let mut proj = Self::from_json_str(&name, &text)?;
        proj.pro_path = Some(path.to_path_buf());
        Ok(proj)
    }

    pub fn from_json_str(name: &str, text: &str) -> Result<Self, String> {
        let val: Value = serde_json::from_str(text)
            .map_err(|e| format!("Invalid project JSON in {}: {}", name, e))?;

        let mut proj = Self {
            name: name.to_string(),
            pro_path: None,
            raw_json: val.clone(),
            dirty: false,
            ..Self::default()
        };

        if let Some(sev) = val
            .pointer("/board/design_settings/rule_severities")
            .and_then(|v| v.as_object())
        {
            for (k, v) in sev {
                if let Some(s) = v.as_str() {
                    proj.rule_severities.insert(k.clone(), s.to_string());
                }
            }
        }
        if let Some(excl) = val
            .pointer("/board/design_settings/drc_exclusions")
            .and_then(|v| v.as_array())
        {
            proj.drc_exclusions = excl
                .iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect();
        }
        if let Some(classes) = val
            .pointer("/net_settings/classes")
            .and_then(|v| v.as_array())
        {
            let mut parsed = Vec::new();
            for c in classes {
                parsed.push(NetClass {
                    name: c
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Default")
                        .to_string(),
                    clearance_mm: c.get("clearance").and_then(|v| v.as_f64()).unwrap_or(0.2),
                    track_width_mm: c.get("track_width").and_then(|v| v.as_f64()).unwrap_or(0.25),
                    via_diameter_mm: c.get("via_diameter").and_then(|v| v.as_f64()).unwrap_or(0.6),
                    via_drill_mm: c.get("via_drill").and_then(|v| v.as_f64()).unwrap_or(0.3),
                    diff_pair_width_mm: c
                        .get("diff_pair_width")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(0.2),
                    diff_pair_gap_mm: c
                        .get("diff_pair_gap")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(0.2),
                    target_impedance_ohm: c.get("target_impedance").and_then(|v| v.as_f64()),
                    max_delay_ps: c.get("max_delay_ps").and_then(|v| v.as_f64()),
                });
            }
            if !parsed.is_empty() {
                proj.netclasses = parsed;
            }
        }
        if let Some(vars) = val.get("text_variables").and_then(|v| v.as_object()) {
            for (k, v) in vars {
                if let Some(s) = v.as_str() {
                    proj.text_variables.insert(k.clone(), s.to_string());
                }
            }
        }
        if let Some(variants) = val.get("variants").and_then(|v| v.as_array()) {
            if let Ok(parsed) = serde_json::from_value::<Vec<DesignVariant>>(Value::Array(variants.clone())) {
                if !parsed.is_empty() {
                    proj.variants = parsed;
                }
            }
        }
        if let Some(active) = val.get("active_variant").and_then(|v| v.as_str()) {
            proj.active_variant = Some(active.to_string());
        }
        if let Some(profiles) = val
            .pointer("/board/design_settings/tuning_profiles")
            .and_then(|v| v.as_array())
        {
            if let Ok(parsed) = serde_json::from_value::<Vec<TuningProfile>>(Value::Array(profiles.clone())) {
                if !parsed.is_empty() {
                    proj.tuning_profiles = parsed;
                }
            }
        }
        Ok(proj)
    }

    pub fn to_json_string(&self) -> Result<String, String> {
        let mut root = if self.raw_json.is_object() {
            self.raw_json.clone()
        } else {
            serde_json::json!({
                "meta": { "filename": format!("{}.kicad_pro", self.name), "version": 3 }
            })
        };
        if let Some(obj) = root.as_object_mut() {
            obj.insert(
                "variants".to_string(),
                serde_json::to_value(&self.variants).unwrap_or(Value::Null),
            );
            if let Some(av) = &self.active_variant {
                obj.insert("active_variant".to_string(), Value::String(av.clone()));
            }
            let tv: Map<String, Value> = self
                .text_variables
                .iter()
                .map(|(k, v)| (k.clone(), Value::String(v.clone())))
                .collect();
            obj.insert("text_variables".to_string(), Value::Object(tv));

            let board = obj
                .entry("board".to_string())
                .or_insert_with(|| serde_json::json!({}));
            if let Some(bobj) = board.as_object_mut() {
                let ds = bobj
                    .entry("design_settings".to_string())
                    .or_insert_with(|| serde_json::json!({}));
                if let Some(dsobj) = ds.as_object_mut() {
                    dsobj.insert(
                        "tuning_profiles".to_string(),
                        serde_json::to_value(&self.tuning_profiles).unwrap_or(Value::Null),
                    );
                }
            }
        }
        serde_json::to_string_pretty(&root).map_err(|e| e.to_string())
    }

    pub fn active_override(&self, reference: &str) -> Option<&VariantComponentOverride> {
        let vname = self.active_variant.as_deref()?;
        let var = self.variants.iter().find(|v| v.name == vname)?;
        var.overrides.get(reference)
    }

    pub fn netclass_for(&self, net_name: &str) -> &NetClass {
        if let Some(cname) = self.netclass_assignments.get(net_name) {
            if let Some(nc) = self.netclasses.iter().find(|c| &c.name == cname) {
                return nc;
            }
        }
        self.netclasses.first().expect("at least Default netclass exists")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibTableEntry {
    pub name: String,
    pub lib_type: String,
    pub uri: String,
    pub options: String,
    pub descr: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LibTable {
    pub kind: String, // "sym_lib_table" or "fp_lib_table"
    pub entries: Vec<LibTableEntry>,
}

impl LibTable {
    pub fn parse(src: &str) -> Result<Self, String> {
        let expr = sexpr::parse(src).map_err(|e| e.to_string())?;
        let kind = expr.tag().unwrap_or("sym_lib_table").to_string();
        let mut entries = Vec::new();
        for lib in expr.children_named("lib") {
            entries.push(LibTableEntry {
                name: lib.child_str("name").unwrap_or("").to_string(),
                lib_type: lib.child_str("type").unwrap_or("KiCad").to_string(),
                uri: lib.child_str("uri").unwrap_or("").to_string(),
                options: lib.child_str("options").unwrap_or("").to_string(),
                descr: lib.child_str("descr").unwrap_or("").to_string(),
            });
        }
        Ok(Self { kind, entries })
    }

    pub fn resolve_uri(&self, uri: &str, project_dir: Option<&Path>, stock_share: Option<&Path>) -> PathBuf {
        let mut out = uri.to_string();
        if let Some(pdir) = project_dir {
            out = out.replace("${KIPRJMOD}", &pdir.to_string_lossy());
        }
        if let Some(share) = stock_share {
            let sym = share.join("symbols").to_string_lossy().to_string();
            let fp = share.join("footprints").to_string_lossy().to_string();
            let m3d = share.join("3dmodels").to_string_lossy().to_string();
            for var in [
                "${KICAD10_SYMBOL_DIR}",
                "${KICAD9_SYMBOL_DIR}",
                "${KICAD8_SYMBOL_DIR}",
                "${KICAD7_SYMBOL_DIR}",
                "${KICAD6_SYMBOL_DIR}",
                "${KICAD_SYMBOL_DIR}",
            ] {
                out = out.replace(var, &sym);
            }
            for var in [
                "${KICAD10_FOOTPRINT_DIR}",
                "${KICAD9_FOOTPRINT_DIR}",
                "${KICAD8_FOOTPRINT_DIR}",
                "${KICAD7_FOOTPRINT_DIR}",
                "${KICAD6_FOOTPRINT_DIR}",
                "${KISYSMOD}",
            ] {
                out = out.replace(var, &fp);
            }
            for var in [
                "${KICAD10_3DMODEL_DIR}",
                "${KICAD9_3DMODEL_DIR}",
                "${KICAD8_3DMODEL_DIR}",
                "${KISYS3DMOD}",
            ] {
                out = out.replace(var, &m3d);
            }
        }
        PathBuf::from(out)
    }

    pub fn to_sexpr_string(&self) -> String {
        let mut items = Vec::new();
        items.push(SExpr::tagged("version", vec![SExpr::atom("7")]));
        for e in &self.entries {
            items.push(SExpr::tagged(
                "lib",
                vec![
                    SExpr::tagged("name", vec![SExpr::quoted(&e.name)]),
                    SExpr::tagged("type", vec![SExpr::quoted(&e.lib_type)]),
                    SExpr::tagged("uri", vec![SExpr::quoted(&e.uri)]),
                    SExpr::tagged("options", vec![SExpr::quoted(&e.options)]),
                    SExpr::tagged("descr", vec![SExpr::quoted(&e.descr)]),
                ],
            ));
        }
        SExpr::tagged(&self.kind, items).to_pretty_string()
    }
}

/// KiCad 10 Simulation Workbook (.wbk)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SimWorkbookTab {
    pub name: String,
    pub command: String, // e.g. ".tran 10u 5m", ".ac dec 20 10 1Meg", ".op"
    pub signals: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SimWorkbook {
    pub version: u32,
    pub active_tab: usize,
    pub tabs: Vec<SimWorkbookTab>,
}

impl SimWorkbook {
    pub fn default_analyses() -> Self {
        Self {
            version: 2,
            active_tab: 0,
            tabs: vec![
                SimWorkbookTab {
                    name: "Transient".to_string(),
                    command: ".tran 20u 10m".to_string(),
                    signals: vec!["V(VCC)".to_string(), "V(VPP)".to_string()],
                },
                SimWorkbookTab {
                    name: "AC Bode".to_string(),
                    command: ".ac dec 20 10 1000000".to_string(),
                    signals: vec!["V(VCC)".to_string()],
                },
                SimWorkbookTab {
                    name: "DC Operating Point".to_string(),
                    command: ".op".to_string(),
                    signals: Vec::new(),
                },
            ],
        }
    }
}
