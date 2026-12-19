use biruni_engine::sexpr::{self, SExpr};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Severity {
    Error,
    Warning,
    Ignore,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Ignore => "ignore",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConstraintKind {
    ClearanceMm,
    TrackWidthMm,
    ViaDiameterMm,
    ViaDrillMm,
    AnnularWidthMm,
    EdgeClearanceMm,
    LengthRangeMm,
    DelayRangePs,
    MaxSkewPs,
}

impl ConstraintKind {
    pub const ALL: [ConstraintKind; 9] = [
        Self::ClearanceMm,
        Self::TrackWidthMm,
        Self::ViaDiameterMm,
        Self::ViaDrillMm,
        Self::AnnularWidthMm,
        Self::EdgeClearanceMm,
        Self::LengthRangeMm,
        Self::DelayRangePs,
        Self::MaxSkewPs,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::ClearanceMm => "Min Clearance (mm)",
            Self::TrackWidthMm => "Min Track Width (mm)",
            Self::ViaDiameterMm => "Min Via Diameter (mm)",
            Self::ViaDrillMm => "Min Via Drill (mm)",
            Self::AnnularWidthMm => "Min Annular Ring (mm)",
            Self::EdgeClearanceMm => "Copper-to-Edge Clearance (mm)",
            Self::LengthRangeMm => "Track Length Window (mm)",
            Self::DelayRangePs => "Time-Domain Delay Window (ps)",
            Self::MaxSkewPs => "Max Bus/Pair Skew (ps)",
        }
    }

    pub fn dru_keyword(self) -> &'static str {
        match self {
            Self::ClearanceMm => "clearance",
            Self::TrackWidthMm => "track_width",
            Self::ViaDiameterMm => "via_diameter",
            Self::ViaDrillMm => "hole_size",
            Self::AnnularWidthMm => "annular_width",
            Self::EdgeClearanceMm => "edge_clearance",
            Self::LengthRangeMm => "length",
            Self::DelayRangePs => "delay",
            Self::MaxSkewPs => "skew",
        }
    }
}

/// KiCad 10 Graphical Rule Editor entry (compiles bidirectionally to `.kicad_dru` S-expressions).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphicalRule {
    pub name: String,
    pub enabled: bool,
    pub severity: Severity,
    pub layer_filter: Option<String>, // e.g., "F.Cu", "outer", or None for all
    pub net_pattern: Option<String>,  // e.g., "VPP*", "*CLK*", "GND"
    pub kind: ConstraintKind,
    pub min_val: Option<f64>,
    pub opt_val: Option<f64>,
    pub max_val: Option<f64>,
}

impl Default for GraphicalRule {
    fn default() -> Self {
        Self {
            name: "HighVoltage_VPP_Clearance".to_string(),
            enabled: true,
            severity: Severity::Error,
            layer_filter: None,
            net_pattern: Some("VPP*".to_string()),
            kind: ConstraintKind::ClearanceMm,
            min_val: Some(0.35),
            opt_val: Some(0.5),
            max_val: None,
        }
    }
}

impl GraphicalRule {
    pub fn matches_net(&self, net_name: &str) -> bool {
        let Some(pat) = &self.net_pattern else {
            return true;
        };
        wildcard_match(pat, net_name)
    }

    pub fn matches_layer(&self, layer: &str) -> bool {
        match self.layer_filter.as_deref() {
            None | Some("") | Some("*") => true,
            Some("outer") => matches!(layer, "F.Cu" | "B.Cu"),
            Some("inner") => layer.starts_with("In") && layer.ends_with(".Cu"),
            Some(exact) => exact == layer,
        }
    }

    pub fn to_dru_sexpr(&self) -> SExpr {
        let mut ch = vec![SExpr::quoted(&self.name)];
        if let Some(layer) = &self.layer_filter {
            if !layer.is_empty() {
                ch.push(SExpr::tagged("layer", vec![SExpr::quoted(layer)]));
            }
        }
        if let Some(pat) = &self.net_pattern {
            if !pat.is_empty() {
                ch.push(SExpr::tagged(
                    "condition",
                    vec![SExpr::quoted(format!("A.NetName.akiMatches('{}')", pat))],
                ));
            }
        }
        let mut cargs = vec![SExpr::atom(self.kind.dru_keyword())];
        let unit_suffix = match self.kind {
            ConstraintKind::DelayRangePs | ConstraintKind::MaxSkewPs => "ps",
            _ => "mm",
        };
        if let Some(min) = self.min_val {
            cargs.push(SExpr::tagged("min", vec![SExpr::atom(format!("{}{}", min, unit_suffix))]));
        }
        if let Some(opt) = self.opt_val {
            cargs.push(SExpr::tagged("opt", vec![SExpr::atom(format!("{}{}", opt, unit_suffix))]));
        }
        if let Some(max) = self.max_val {
            cargs.push(SExpr::tagged("max", vec![SExpr::atom(format!("{}{}", max, unit_suffix))]));
        }
        ch.push(SExpr::tagged("constraint", cargs));
        if self.severity != Severity::Error {
            ch.push(SExpr::tagged("severity", vec![SExpr::atom(self.severity.as_str())]));
        }
        SExpr::tagged("rule", ch)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleSet {
    pub default_clearance_mm: f64,
    pub min_track_width_mm: f64,
    pub min_via_diameter_mm: f64,
    pub min_via_drill_mm: f64,
    pub min_annular_width_mm: f64,
    pub copper_to_edge_mm: f64,
    pub graphical_rules: Vec<GraphicalRule>,
}

impl Default for RuleSet {
    fn default() -> Self {
        Self {
            default_clearance_mm: 0.125,
            min_track_width_mm: 0.125,
            min_via_diameter_mm: 0.4,
            min_via_drill_mm: 0.15,
            min_annular_width_mm: 0.05,
            copper_to_edge_mm: 0.15,
            graphical_rules: Vec::new(),
        }
    }
}

impl RuleSet {
    pub fn from_project(proj: &biruni_engine::project::KiCadProject) -> Self {
        let mut rs = Self::default();
        if let Some(nc) = proj.netclasses.first() {
            rs.default_clearance_mm = nc.clearance_mm.min(0.2);
        }
        if let Some(r) = proj.raw_json.pointer("/board/design_settings/rules") {
            if let Some(v) = r.get("min_clearance").and_then(|v| v.as_f64()) {
                if v > 0.0 {
                    rs.default_clearance_mm = v;
                }
            }
            if let Some(v) = r.get("min_track_width").and_then(|v| v.as_f64()) {
                if v > 0.0 {
                    rs.min_track_width_mm = v;
                }
            }
            if let Some(v) = r
                .get("min_via_annulus")
                .or_else(|| r.get("min_via_annular_width"))
                .and_then(|v| v.as_f64())
            {
                if v > 0.0 {
                    rs.min_annular_width_mm = v;
                }
            }
        }
        rs
    }
    pub fn export_dru(&self) -> String {
        let mut out = String::from("(version 1)\n");
        for r in &self.graphical_rules {
            if r.enabled {
                out.push_str(&r.to_dru_sexpr().to_pretty_string());
            }
        }
        out
    }

    pub fn parse_dru(src: &str) -> Result<Vec<GraphicalRule>, String> {
        let nodes = sexpr::parse_all(src).map_err(|e| e.to_string())?;
        let mut rules = Vec::new();
        for node in nodes {
            if node.tag() != Some("rule") {
                continue;
            }
            let name = node.str_at(1).unwrap_or("CustomRule").to_string();
            let layer_filter = node.child_str("layer").map(|s| s.to_string());
            let net_pattern = node.child_str("condition").and_then(extract_quoted_literal);
            let severity = match node.child_str("severity") {
                Some("warning") => Severity::Warning,
                Some("ignore") => Severity::Ignore,
                _ => Severity::Error,
            };
            if let Some(c) = node.child_named("constraint") {
                let kind = match c.str_at(1).unwrap_or("clearance") {
                    "track_width" => ConstraintKind::TrackWidthMm,
                    "via_diameter" => ConstraintKind::ViaDiameterMm,
                    "hole_size" => ConstraintKind::ViaDrillMm,
                    "annular_width" => ConstraintKind::AnnularWidthMm,
                    "edge_clearance" => ConstraintKind::EdgeClearanceMm,
                    "length" => ConstraintKind::LengthRangeMm,
                    "delay" => ConstraintKind::DelayRangePs,
                    "skew" => ConstraintKind::MaxSkewPs,
                    _ => ConstraintKind::ClearanceMm,
                };
                let min_val = c.child_str("min").and_then(parse_unit_number);
                let opt_val = c.child_str("opt").and_then(parse_unit_number);
                let max_val = c.child_str("max").and_then(parse_unit_number);
                rules.push(GraphicalRule {
                    name,
                    enabled: true,
                    severity,
                    layer_filter,
                    net_pattern,
                    kind,
                    min_val,
                    opt_val,
                    max_val,
                });
            }
        }
        Ok(rules)
    }

    pub fn required_clearance(&self, layer: &str, net_a: &str, net_b: &str) -> f64 {
        let mut req = self.default_clearance_mm;
        for r in &self.graphical_rules {
            if r.enabled
                && r.severity != Severity::Ignore
                && r.kind == ConstraintKind::ClearanceMm
                && r.matches_layer(layer)
                && (r.matches_net(net_a) || r.matches_net(net_b))
            {
                if let Some(m) = r.min_val {
                    req = req.max(m);
                }
            }
        }
        req
    }
}

pub fn wildcard_match(pattern: &str, text: &str) -> bool {
    if pattern == "*" || pattern.is_empty() {
        return true;
    }
    let pat = pattern.to_ascii_lowercase();
    let txt = text.to_ascii_lowercase();
    let parts: Vec<&str> = pat.split('*').collect();
    if parts.len() == 1 {
        return pat == txt;
    }
    let mut pos = 0usize;
    for (i, part) in parts.iter().enumerate() {
        if part.is_empty() {
            continue;
        }
        if let Some(found) = txt[pos..].find(part) {
            if i == 0 && found != 0 {
                return false;
            }
            pos += found + part.len();
        } else {
            return false;
        }
    }
    if let Some(last) = parts.last() {
        if !last.is_empty() && !txt.ends_with(last) {
            return false;
        }
    }
    true
}

fn parse_unit_number(s: &str) -> Option<f64> {
    let trimmed = s
        .trim()
        .trim_end_matches("mm")
        .trim_end_matches("ps")
        .trim_end_matches("ns");
    let v = trimmed.parse::<f64>().ok()?;
    if s.ends_with("ns") {
        Some(v * 1000.0)
    } else {
        Some(v)
    }
}

fn extract_quoted_literal(cond: &str) -> Option<String> {
    let start = cond.find('\'')?;
    let rest = &cond[start + 1..];
    let end = rest.find('\'')?;
    Some(rest[..end].to_string())
}
