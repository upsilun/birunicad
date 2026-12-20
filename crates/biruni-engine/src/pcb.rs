use crate::geom::{
    BBox, V2, fp_local_to_board, oval_capsule_local_pts, point_in_polygon, point_on_segment,
    rounded_rect_local_pts,
};
use crate::project::{StackupConfig, StackupLayer};
use crate::sch::Schematic;
use crate::sexpr::{self, SExpr};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BoardLayerDef {
    pub id: i32,
    pub name: String,
    pub layer_type: String,
    pub alias: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PcbNet {
    pub id: u32,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PadKind {
    ThruHole,
    Smd,
    Connect,
    NpThruHole,
}

impl PadKind {
    pub fn from_kicad(s: &str) -> Self {
        match s {
            "smd" => Self::Smd,
            "connect" => Self::Connect,
            "np_thru_hole" => Self::NpThruHole,
            _ => Self::ThruHole,
        }
    }

    pub fn as_kicad(self) -> &'static str {
        match self {
            Self::ThruHole => "thru_hole",
            Self::Smd => "smd",
            Self::Connect => "connect",
            Self::NpThruHole => "np_thru_hole",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PadShape {
    Circle,
    Rect,
    Oval,
    RoundRect,
    Trapezoid,
    Custom,
}

impl PadShape {
    pub fn from_kicad(s: &str) -> Self {
        match s {
            "circle" => Self::Circle,
            "rect" => Self::Rect,
            "oval" => Self::Oval,
            "roundrect" => Self::RoundRect,
            "trapezoid" => Self::Trapezoid,
            "custom" => Self::Custom,
            _ => Self::Oval,
        }
    }

    pub fn as_kicad(self) -> &'static str {
        match self {
            Self::Circle => "circle",
            Self::Rect => "rect",
            Self::Oval => "oval",
            Self::RoundRect => "roundrect",
            Self::Trapezoid => "trapezoid",
            Self::Custom => "custom",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Pad {
    pub number: String,
    pub kind: PadKind,
    pub shape: PadShape,
    pub at: V2,
    pub angle_deg: f64,
    pub size: V2,
    pub drill: Option<f64>,
    pub layers: Vec<String>,
    pub net_id: u32,
    pub net_name: String,
    pub roundrect_rratio: f64,
    /// KiCad 10 internal jumpered pad group
    pub jumper_group: Option<u32>,
    /// Exact custom polygon primitives in pad-local coordinates
    #[serde(default)]
    pub custom_polygons: Vec<Vec<V2>>,
    pub uuid: String,
}

impl Pad {
    pub fn matches_copper_layer(&self, layer: &str, _fp_on_back: bool) -> bool {
        for l in &self.layers {
            if l == "*.Cu" && layer.ends_with(".Cu") {
                return true;
            }
            if l == layer {
                return true;
            }
        }
        false
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum GraphicShape {
    Line {
        start: V2,
        end: V2,
        width: f64,
        layer: String,
        uuid: String,
    },
    Rect {
        start: V2,
        end: V2,
        width: f64,
        fill: bool,
        layer: String,
        uuid: String,
    },
    Circle {
        center: V2,
        end: V2,
        width: f64,
        fill: bool,
        layer: String,
        uuid: String,
    },
    Arc {
        start: V2,
        mid: V2,
        end: V2,
        width: f64,
        layer: String,
        uuid: String,
    },
    Poly {
        pts: Vec<V2>,
        width: f64,
        fill: bool,
        layer: String,
        uuid: String,
    },
    Text {
        text: String,
        at: V2,
        angle_deg: f64,
        size: f64,
        layer: String,
        hidden: bool,
        uuid: String,
    },
}

impl GraphicShape {
    pub fn layer(&self) -> &str {
        match self {
            Self::Line { layer, .. }
            | Self::Rect { layer, .. }
            | Self::Circle { layer, .. }
            | Self::Arc { layer, .. }
            | Self::Poly { layer, .. }
            | Self::Text { layer, .. } => layer.as_str(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Model3DRef {
    pub path: String,
    pub offset: [f64; 3],
    pub scale: [f64; 3],
    pub rotate: [f64; 3],
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Footprint {
    pub uuid: String,
    pub lib_id: String,
    pub layer: String,
    pub at: V2,
    pub rotation_deg: f64,
    pub reference: String,
    pub value: String,
    pub descr: String,
    pub tags: String,
    pub attr: Vec<String>,
    pub dnp: bool,
    pub exclude_from_bom: bool,
    pub properties: BTreeMap<String, String>,
    pub pads: Vec<Pad>,
    /// Supports KiCad 10 inner-layer objects in footprints (e.g. In1.Cu keepouts/shapes)
    pub graphics: Vec<GraphicShape>,
    pub models_3d: Vec<Model3DRef>,
    pub raw_sexpr: Option<SExpr>,
    pub dirty: bool,
}

impl Footprint {
    pub fn is_back(&self) -> bool {
        self.layer == "B.Cu"
    }

    pub fn pad_board_pos(&self, pad: &Pad) -> V2 {
        fp_local_to_board(pad.at, self.at, self.rotation_deg, self.is_back())
    }

    /// Computes exact board-space polygon contour(s) for `pad` (handling footprint + pad rotation,
    /// custom polygon primitives, rounded rectangles, stadium ovals, circles, and mask/paste margin `expand_mm`).
    pub fn pad_world_polygons(&self, pad: &Pad, expand_mm: f64) -> Vec<Vec<V2>> {
        let center = self.pad_board_pos(pad);
        // KiCad pad `angle_deg` is already absolute in board degrees in modern `.kicad_pcb` (or relative in `.kicad_mod`);
        // when `pad.angle_deg` equals `self.rotation_deg` or `0.0`, handle properly:
        let rel_pad_deg = if (pad.angle_deg - self.rotation_deg).abs() < 1e-3 {
            self.rotation_deg
        } else if pad.angle_deg.abs() < 1e-3 {
            self.rotation_deg
        } else {
            pad.angle_deg
        };
        let rad = (-rel_pad_deg).to_radians();
        let (sn, cs) = rad.sin_cos();
        let xform = |p: V2| -> V2 {
            let mut ly = p.y;
            if self.is_back() {
                ly = -ly;
            }
            V2::new(center.x + p.x * cs - ly * sn, center.y + p.x * sn + ly * cs)
        };

        if pad.shape == PadShape::Custom && !pad.custom_polygons.is_empty() {
            return pad
                .custom_polygons
                .iter()
                .map(|poly| poly.iter().map(|&pt| fp_local_to_board(pad.at + pt, self.at, self.rotation_deg, self.is_back())).collect())
                .collect();
        }

        let w = (pad.size.x + 2.0 * expand_mm).max(0.05);
        let h = (pad.size.y + 2.0 * expand_mm).max(0.05);
        let local = match pad.shape {
            PadShape::Circle => (0..20)
                .map(|i| {
                    let a = (i as f64 / 20.0) * std::f64::consts::TAU;
                    let r = 0.5 * w.max(h);
                    V2::new(r * a.cos(), r * a.sin())
                })
                .collect(),
            PadShape::Oval => oval_capsule_local_pts(w, h),
            PadShape::RoundRect => {
                let cr = (w.min(h) * pad.roundrect_rratio.clamp(0.05, 0.5)).max(0.02);
                rounded_rect_local_pts(w, h, cr)
            }
            PadShape::Rect | PadShape::Trapezoid | PadShape::Custom => rounded_rect_local_pts(w, h, 0.0),
        };
        vec![local.into_iter().map(xform).collect()]
    }

    pub fn board_bbox(&self) -> BBox {
        let mut bb = BBox::from_point(self.at);
        for p in &self.pads {
            let bp = self.pad_board_pos(p);
            let r = p.size.x.max(p.size.y) * 0.5;
            bb.include(V2::new(bp.x - r, bp.y - r));
            bb.include(V2::new(bp.x + r, bp.y + r));
        }
        for g in &self.graphics {
            match g {
                GraphicShape::Line { start, end, .. } | GraphicShape::Rect { start, end, .. } => {
                    bb.include(fp_local_to_board(*start, self.at, self.rotation_deg, self.is_back()));
                    bb.include(fp_local_to_board(*end, self.at, self.rotation_deg, self.is_back()));
                }
                GraphicShape::Circle { center, end, .. } => {
                    let c = fp_local_to_board(*center, self.at, self.rotation_deg, self.is_back());
                    let r = center.dist(*end);
                    bb.include(V2::new(c.x - r, c.y - r));
                    bb.include(V2::new(c.x + r, c.y + r));
                }
                GraphicShape::Arc { start, mid, end, .. } => {
                    for pt in [start, mid, end] {
                        bb.include(fp_local_to_board(*pt, self.at, self.rotation_deg, self.is_back()));
                    }
                }
                GraphicShape::Poly { pts, .. } => {
                    for pt in pts {
                        bb.include(fp_local_to_board(*pt, self.at, self.rotation_deg, self.is_back()));
                    }
                }
                GraphicShape::Text { .. } => {}
            }
        }
        bb
    }

    pub fn courtyard_bbox(&self) -> Option<BBox> {
        let mut bb = BBox::EMPTY;
        for g in &self.graphics {
            if !g.layer().contains("CrtYd") {
                continue;
            }
            match g {
                GraphicShape::Line { start, end, .. } | GraphicShape::Rect { start, end, .. } => {
                    bb.include(fp_local_to_board(*start, self.at, self.rotation_deg, self.is_back()));
                    bb.include(fp_local_to_board(*end, self.at, self.rotation_deg, self.is_back()));
                }
                GraphicShape::Poly { pts, .. } => {
                    for pt in pts {
                        bb.include(fp_local_to_board(*pt, self.at, self.rotation_deg, self.is_back()));
                    }
                }
                _ => {}
            }
        }
        bb.is_valid().then_some(bb)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackSegment {
    pub uuid: String,
    pub start: V2,
    pub end: V2,
    pub width: f64,
    pub layer: String,
    pub net_id: u32,
    pub raw_sexpr: Option<SExpr>,
    pub dirty: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackArc {
    pub uuid: String,
    pub start: V2,
    pub mid: V2,
    pub end: V2,
    pub width: f64,
    pub layer: String,
    pub net_id: u32,
    pub raw_sexpr: Option<SExpr>,
    pub dirty: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ViaKind {
    Through,
    BlindBuried,
    Micro,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Via {
    pub uuid: String,
    pub kind: ViaKind,
    pub at: V2,
    pub size: f64,
    pub drill: f64,
    pub layers: (String, String),
    pub net_id: u32,
    pub raw_sexpr: Option<SExpr>,
    pub dirty: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FilledZonePoly {
    pub layer: String,
    pub pts: Vec<V2>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Zone {
    pub uuid: String,
    pub net_id: u32,
    pub net_name: String,
    pub layers: Vec<String>,
    pub priority: u32,
    pub clearance: f64,
    pub min_thickness: f64,
    pub thermal_gap: f64,
    pub thermal_bridge_width: f64,
    pub is_keepout: bool,
    pub outline: Vec<V2>,
    pub filled_polygons: Vec<FilledZonePoly>,
    pub raw_sexpr: Option<SExpr>,
    pub dirty: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RatsnestLine {
    pub net_id: u32,
    pub net_name: String,
    pub from: V2,
    pub to: V2,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PcbGroup {
    pub uuid: String,
    pub name: String,
    pub members: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PcbBoard {
    pub path: Option<PathBuf>,
    pub version: u32,
    pub generator: String,
    pub title: String,
    pub paper: String,
    pub thickness_mm: f64,
    pub stackup: StackupConfig,
    pub layers: Vec<BoardLayerDef>,
    pub nets: Vec<PcbNet>,
    pub footprints: Vec<Footprint>,
    pub tracks: Vec<TrackSegment>,
    pub arcs: Vec<TrackArc>,
    pub vias: Vec<Via>,
    pub zones: Vec<Zone>,
    pub graphics: Vec<GraphicShape>,
    pub groups: Vec<PcbGroup>,
    pub passthrough_nodes: Vec<SExpr>,
    pub original_source: Option<String>,
    pub dirty: bool,
}

impl Default for PcbBoard {
    fn default() -> Self {
        Self {
            path: None,
            version: 20241229,
            generator: "birunicad".to_string(),
            title: "BiruniCAD PCB".to_string(),
            paper: "A4".to_string(),
            thickness_mm: 1.6,
            stackup: StackupConfig::two_layer_fr4(),
            layers: vec![
                BoardLayerDef { id: 0, name: "F.Cu".into(), layer_type: "signal".into(), alias: None },
                BoardLayerDef { id: 2, name: "B.Cu".into(), layer_type: "signal".into(), alias: None },
                BoardLayerDef { id: 5, name: "F.SilkS".into(), layer_type: "user".into(), alias: Some("F.Silkscreen".into()) },
                BoardLayerDef { id: 7, name: "B.SilkS".into(), layer_type: "user".into(), alias: Some("B.Silkscreen".into()) },
                BoardLayerDef { id: 1, name: "F.Mask".into(), layer_type: "user".into(), alias: None },
                BoardLayerDef { id: 3, name: "B.Mask".into(), layer_type: "user".into(), alias: None },
                BoardLayerDef { id: 13, name: "F.Paste".into(), layer_type: "user".into(), alias: None },
                BoardLayerDef { id: 15, name: "B.Paste".into(), layer_type: "user".into(), alias: None },
                BoardLayerDef { id: 25, name: "Edge.Cuts".into(), layer_type: "user".into(), alias: None },
                BoardLayerDef { id: 31, name: "F.CrtYd".into(), layer_type: "user".into(), alias: Some("F.Courtyard".into()) },
                BoardLayerDef { id: 29, name: "B.CrtYd".into(), layer_type: "user".into(), alias: Some("B.Courtyard".into()) },
                BoardLayerDef { id: 35, name: "F.Fab".into(), layer_type: "user".into(), alias: None },
                BoardLayerDef { id: 33, name: "B.Fab".into(), layer_type: "user".into(), alias: None },
            ],
            nets: vec![PcbNet { id: 0, name: String::new() }],
            footprints: Vec::new(),
            tracks: Vec::new(),
            arcs: Vec::new(),
            vias: Vec::new(),
            zones: Vec::new(),
            graphics: Vec::new(),
            groups: Vec::new(),
            passthrough_nodes: Vec::new(),
            original_source: None,
            dirty: false,
        }
    }
}

impl PcbBoard {
    pub fn load(path: &Path) -> Result<Self, String> {
        let src = std::fs::read_to_string(path)
            .map_err(|e| format!("Failed to read PCB {}: {}", path.display(), e))?;
        let mut pcb = Self::parse(&src)?;
        pcb.path = Some(path.to_path_buf());
        Ok(pcb)
    }

    pub fn parse_footprint_mod(src: &str) -> Result<Footprint, String> {
        let root = sexpr::parse_lossless(src).map_err(|e| e.to_string())?;
        parse_footprint(&root, &HashMap::new()).ok_or_else(|| "Invalid .kicad_mod footprint".to_string())
    }

    pub fn parse(src: &str) -> Result<Self, String> {
        let root = sexpr::parse_lossless(src).map_err(|e| e.to_string())?;
        if root.tag() != Some("kicad_pcb") {
            return Err("Expected (kicad_pcb ...) root".to_string());
        }
        let mut pcb = Self {
            original_source: Some(src.to_string()),
            dirty: false,
            nets: Vec::new(),
            layers: Vec::new(),
            ..Self::default()
        };

        let mut net_map: HashMap<u32, String> = HashMap::new();

        for item in root.as_list().unwrap_or(&[]).iter().skip(1) {
            match item.tag() {
                Some("version") => {
                    pcb.version = item.i64_at(1).unwrap_or(20241229) as u32;
                }
                Some("generator") => {
                    pcb.generator = item.str_at(1).unwrap_or("pcbnew").to_string();
                }
                Some("generator_version") => {}
                Some("general") => {
                    pcb.thickness_mm = item.child_f64("thickness").unwrap_or(1.6);
                    pcb.stackup.total_thickness_mm = pcb.thickness_mm;
                }
                Some("paper") => {
                    pcb.paper = item.str_at(1).unwrap_or("A4").to_string();
                }
                Some("title_block") => {
                    pcb.title = item.child_str("title").unwrap_or("").to_string();
                }
                Some("layers") => {
                    for l in item.as_list().unwrap_or(&[]).iter().skip(1) {
                        if let Some(list) = l.as_list() {
                            if list.len() >= 3 {
                                let id = list[0].as_i64().unwrap_or(0) as i32;
                                let name = list[1].as_str().unwrap_or("").to_string();
                                let lt = list[2].as_str().unwrap_or("user").to_string();
                                let alias = list.get(3).and_then(|a| a.as_str()).map(|s| s.to_string());
                                pcb.layers.push(BoardLayerDef { id, name, layer_type: lt, alias });
                            }
                        }
                    }
                }
                Some("setup") => {
                    if let Some(st) = item.child_named("stackup") {
                        let mut slayers = Vec::new();
                        for l in st.children_named("layer") {
                            let name = l.str_at(1).unwrap_or("").to_string();
                            let kind = l.child_str("type").unwrap_or("copper").to_string();
                            let thickness_mm = l.child_f64("thickness").unwrap_or(0.035);
                            let epsilon_r = l.child_f64("epsilon_r").unwrap_or(4.5);
                            let loss_tangent = l.child_f64("loss_tangent").unwrap_or(0.02);
                            let color = l.child_str("color").map(|s| s.to_string());
                            if kind.contains("Solder Mask") {
                                if let Some(c) = &color {
                                    pcb.stackup.solder_mask_color = c.clone();
                                }
                            }
                            slayers.push(StackupLayer {
                                name,
                                kind,
                                thickness_mm,
                                epsilon_r,
                                loss_tangent,
                                color,
                            });
                        }
                        if !slayers.is_empty() {
                            pcb.stackup.layers = slayers;
                        }
                    }
                    pcb.passthrough_nodes.push(item.clone());
                }
                Some("net") => {
                    let id = item.i64_at(1).unwrap_or(0) as u32;
                    let name = item.str_at(2).unwrap_or("").to_string();
                    net_map.insert(id, name.clone());
                    pcb.nets.push(PcbNet { id, name });
                }
                Some("footprint" | "module") => {
                    if let Some(fp) = parse_footprint(item, &net_map) {
                        pcb.footprints.push(fp);
                    }
                }
                Some("segment") => {
                    let (sx, sy) = item.child_xy("start").unwrap_or((0.0, 0.0));
                    let (ex, ey) = item.child_xy("end").unwrap_or((0.0, 0.0));
                    let width = item.child_f64("width").unwrap_or(0.25);
                    let layer = item.child_str("layer").unwrap_or("F.Cu").to_string();
                    let net_id = item
                        .child_named("net")
                        .and_then(|n| n.i64_at(1))
                        .unwrap_or(0) as u32;
                    let uuid = item
                        .child_str("uuid")
                        .or_else(|| item.child_str("tstamp"))
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| Uuid::new_v4().to_string());
                    pcb.tracks.push(TrackSegment {
                        uuid,
                        start: V2::new(sx, sy),
                        end: V2::new(ex, ey),
                        width,
                        layer,
                        net_id,
                        raw_sexpr: Some(item.clone()),
                        dirty: false,
                    });
                }
                Some("arc") => {
                    let (sx, sy) = item.child_xy("start").unwrap_or((0.0, 0.0));
                    let (mx, my) = item.child_xy("mid").unwrap_or((0.0, 0.0));
                    let (ex, ey) = item.child_xy("end").unwrap_or((0.0, 0.0));
                    let width = item.child_f64("width").unwrap_or(0.25);
                    let layer = item.child_str("layer").unwrap_or("F.Cu").to_string();
                    let net_id = item
                        .child_named("net")
                        .and_then(|n| n.i64_at(1))
                        .unwrap_or(0) as u32;
                    let uuid = item
                        .child_str("uuid")
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| Uuid::new_v4().to_string());
                    pcb.arcs.push(TrackArc {
                        uuid,
                        start: V2::new(sx, sy),
                        mid: V2::new(mx, my),
                        end: V2::new(ex, ey),
                        width,
                        layer,
                        net_id,
                        raw_sexpr: Some(item.clone()),
                        dirty: false,
                    });
                }
                Some("via") => {
                    let kind = if item.has_bare_atom("micro") {
                        ViaKind::Micro
                    } else if item.has_bare_atom("blind") {
                        ViaKind::BlindBuried
                    } else {
                        ViaKind::Through
                    };
                    let (x, y) = item.child_xy("at").unwrap_or((0.0, 0.0));
                    let size = item.child_f64("size").unwrap_or(0.6);
                    let drill = item.child_f64("drill").unwrap_or(0.3);
                    let layers = item
                        .child_named("layers")
                        .map(|ln| {
                            (
                                ln.str_at(1).unwrap_or("F.Cu").to_string(),
                                ln.str_at(2).unwrap_or("B.Cu").to_string(),
                            )
                        })
                        .unwrap_or_else(|| ("F.Cu".to_string(), "B.Cu".to_string()));
                    let net_id = item
                        .child_named("net")
                        .and_then(|n| n.i64_at(1))
                        .unwrap_or(0) as u32;
                    let uuid = item
                        .child_str("uuid")
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| Uuid::new_v4().to_string());
                    pcb.vias.push(Via {
                        uuid,
                        kind,
                        at: V2::new(x, y),
                        size,
                        drill,
                        layers,
                        net_id,
                        raw_sexpr: Some(item.clone()),
                        dirty: false,
                    });
                }
                Some("zone") => {
                    if let Some(z) = parse_zone(item, &net_map) {
                        pcb.zones.push(z);
                    }
                }
                Some("gr_line" | "gr_rect" | "gr_circle" | "gr_arc" | "gr_poly" | "gr_text") => {
                    if let Some(g) = parse_graphic(item) {
                        pcb.graphics.push(g);
                    } else {
                        pcb.passthrough_nodes.push(item.clone());
                    }
                }
                Some("group") => {
                    let name = item.str_at(1).unwrap_or("").to_string();
                    let uuid = item
                        .child_str("uuid")
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| Uuid::new_v4().to_string());
                    let members = item
                        .child_named("members")
                        .and_then(|m| m.as_list())
                        .unwrap_or(&[])
                        .iter()
                        .skip(1)
                        .filter_map(|n| n.as_str().map(|s| s.to_string()))
                        .collect();
                    pcb.groups.push(PcbGroup { uuid, name, members });
                }
                _ => {
                    pcb.passthrough_nodes.push(item.clone());
                }
            }
        }
        if pcb.nets.is_empty() {
            pcb.nets.push(PcbNet { id: 0, name: String::new() });
        }
        if pcb.layers.is_empty() {
            pcb.layers = Self::default().layers;
        }
        Ok(pcb)
    }

    pub fn to_sexpr_string(&self) -> String {
        if !self.dirty {
            if let Some(orig) = &self.original_source {
                return orig.clone();
            }
        }
        let mut items = vec![
            SExpr::tagged("version", vec![SExpr::atom(self.version.to_string())]),
            SExpr::tagged("generator", vec![SExpr::quoted("birunicad")]),
            SExpr::tagged("generator_version", vec![SExpr::quoted("10.0")]),
            SExpr::tagged(
                "general",
                vec![
                    SExpr::tagged("thickness", vec![SExpr::num(self.thickness_mm)]),
                    SExpr::tagged("legacy_teardrops", vec![SExpr::atom("no")]),
                ],
            ),
            SExpr::tagged("paper", vec![SExpr::quoted(&self.paper)]),
        ];
        if !self.title.is_empty() {
            items.push(SExpr::tagged(
                "title_block",
                vec![SExpr::tagged("title", vec![SExpr::quoted(&self.title)])],
            ));
        }

        let layer_nodes: Vec<SExpr> = self
            .layers
            .iter()
            .map(|l| {
                let mut v = vec![
                    SExpr::atom(l.id.to_string()),
                    SExpr::quoted(&l.name),
                    SExpr::atom(&l.layer_type),
                ];
                if let Some(al) = &l.alias {
                    v.push(SExpr::quoted(al));
                }
                SExpr::list(v)
            })
            .collect();
        items.push(SExpr::tagged("layers", layer_nodes));

        for node in &self.passthrough_nodes {
            if node.tag() == Some("setup") {
                items.push(node.clone());
            }
        }

        for n in &self.nets {
            items.push(SExpr::tagged(
                "net",
                vec![SExpr::atom(n.id.to_string()), SExpr::quoted(&n.name)],
            ));
        }

        for fp in &self.footprints {
            items.push(footprint_to_sexpr(fp));
        }

        for g in &self.graphics {
            items.push(graphic_to_sexpr(g, "gr_"));
        }

        for t in &self.tracks {
            if !t.dirty {
                if let Some(raw) = &t.raw_sexpr {
                    items.push(raw.clone());
                    continue;
                }
            }
            items.push(SExpr::tagged(
                "segment",
                vec![
                    SExpr::tagged("start", vec![SExpr::num(t.start.x), SExpr::num(t.start.y)]),
                    SExpr::tagged("end", vec![SExpr::num(t.end.x), SExpr::num(t.end.y)]),
                    SExpr::tagged("width", vec![SExpr::num(t.width)]),
                    SExpr::tagged("layer", vec![SExpr::quoted(&t.layer)]),
                    SExpr::tagged("net", vec![SExpr::atom(t.net_id.to_string())]),
                    SExpr::tagged("uuid", vec![SExpr::quoted(&t.uuid)]),
                ],
            ));
        }

        for a in &self.arcs {
            if !a.dirty {
                if let Some(raw) = &a.raw_sexpr {
                    items.push(raw.clone());
                    continue;
                }
            }
            items.push(SExpr::tagged(
                "arc",
                vec![
                    SExpr::tagged("start", vec![SExpr::num(a.start.x), SExpr::num(a.start.y)]),
                    SExpr::tagged("mid", vec![SExpr::num(a.mid.x), SExpr::num(a.mid.y)]),
                    SExpr::tagged("end", vec![SExpr::num(a.end.x), SExpr::num(a.end.y)]),
                    SExpr::tagged("width", vec![SExpr::num(a.width)]),
                    SExpr::tagged("layer", vec![SExpr::quoted(&a.layer)]),
                    SExpr::tagged("net", vec![SExpr::atom(a.net_id.to_string())]),
                    SExpr::tagged("uuid", vec![SExpr::quoted(&a.uuid)]),
                ],
            ));
        }

        for v in &self.vias {
            if !v.dirty {
                if let Some(raw) = &v.raw_sexpr {
                    items.push(raw.clone());
                    continue;
                }
            }
            let mut ch = Vec::new();
            match v.kind {
                ViaKind::Micro => ch.push(SExpr::atom("micro")),
                ViaKind::BlindBuried => ch.push(SExpr::atom("blind")),
                ViaKind::Through => {}
            }
            ch.extend([
                SExpr::tagged("at", vec![SExpr::num(v.at.x), SExpr::num(v.at.y)]),
                SExpr::tagged("size", vec![SExpr::num(v.size)]),
                SExpr::tagged("drill", vec![SExpr::num(v.drill)]),
                SExpr::tagged("layers", vec![SExpr::quoted(&v.layers.0), SExpr::quoted(&v.layers.1)]),
                SExpr::tagged("net", vec![SExpr::atom(v.net_id.to_string())]),
                SExpr::tagged("uuid", vec![SExpr::quoted(&v.uuid)]),
            ]);
            items.push(SExpr::tagged("via", ch));
        }

        for z in &self.zones {
            items.push(zone_to_sexpr(z));
        }

        for g in &self.groups {
            let members = g.members.iter().map(SExpr::quoted).collect();
            items.push(SExpr::tagged(
                "group",
                vec![
                    SExpr::quoted(&g.name),
                    SExpr::tagged("uuid", vec![SExpr::quoted(&g.uuid)]),
                    SExpr::tagged("members", members),
                ],
            ));
        }

        for node in &self.passthrough_nodes {
            if node.tag() != Some("setup") {
                items.push(node.clone());
            }
        }

        SExpr::tagged("kicad_pcb", items).to_pretty_string()
    }

    pub fn copper_layers(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .layers
            .iter()
            .filter(|l| l.name.ends_with(".Cu"))
            .map(|l| l.name.clone())
            .collect();
        if out.is_empty() {
            out = vec!["F.Cu".to_string(), "B.Cu".to_string()];
        }
        out
    }

    pub fn net_name(&self, net_id: u32) -> &str {
        self.nets
            .iter()
            .find(|n| n.id == net_id)
            .map(|n| n.name.as_str())
            .unwrap_or("")
    }

    pub fn find_or_create_net(&mut self, name: &str) -> u32 {
        if name.is_empty() {
            return 0;
        }
        if let Some(n) = self.nets.iter().find(|n| n.name == name) {
            return n.id;
        }
        let next_id = self.nets.iter().map(|n| n.id).max().unwrap_or(0) + 1;
        self.nets.push(PcbNet {
            id: next_id,
            name: name.to_string(),
        });
        self.dirty = true;
        next_id
    }

    pub fn outline_bbox(&self) -> BBox {
        let mut bb = BBox::EMPTY;
        for g in &self.graphics {
            if g.layer() == "Edge.Cuts" {
                include_graphic_in_bbox(g, &mut bb);
            }
        }
        if bb.is_valid() {
            return bb;
        }
        for fp in &self.footprints {
            bb = bb.union(fp.board_bbox());
        }
        for t in &self.tracks {
            bb.include(t.start);
            bb.include(t.end);
        }
        if !bb.is_valid() {
            BBox::from_points(V2::new(50.0, 50.0), V2::new(150.0, 130.0))
        } else {
            bb
        }
    }

    /// Computes net length (mm) and KiCad 10 time-domain propagation delay (ps) across all copper layers.
    pub fn net_length_and_delay(&self, net_id: u32) -> (f64, f64) {
        let mut total_mm = 0.0;
        let mut total_ps = 0.0;
        for t in &self.tracks {
            if t.net_id == net_id {
                let len = t.start.dist(t.end);
                let (_, ps_per_mm) = self.stackup.trace_impedance_and_delay(&t.layer, t.width);
                total_mm += len;
                total_ps += len * ps_per_mm;
            }
        }
        for a in &self.arcs {
            if a.net_id == net_id {
                let len = a.start.dist(a.mid) + a.mid.dist(a.end);
                let (_, ps_per_mm) = self.stackup.trace_impedance_and_delay(&a.layer, a.width);
                total_mm += len;
                total_ps += len * ps_per_mm;
            }
        }
        (total_mm, total_ps)
    }

    /// Computes live unrouted ratsnest airwires by clustering physically connected pads, tracks, arcs, vias, and filled zones per net.
    pub fn compute_ratsnest(&self) -> Vec<RatsnestLine> {
        let mut by_net: BTreeMap<u32, Vec<(V2, f64, Vec<String>)>> = BTreeMap::new();
        for fp in &self.footprints {
            if fp.dnp {
                continue;
            }
            for pad in &fp.pads {
                if pad.net_id == 0 || pad.net_name.starts_with("unconnected-") {
                    continue;
                }
                let pos = fp.pad_board_pos(pad);
                let rad = 0.5 * pad.size.x.max(pad.size.y);
                let mut layers = Vec::new();
                for cu in self.copper_layers() {
                    if pad.matches_copper_layer(&cu, fp.is_back()) {
                        layers.push(cu);
                    }
                }
                by_net.entry(pad.net_id).or_default().push((pos, rad, layers));
            }
        }

        let mut airwires = Vec::new();
        for (net_id, pads) in by_net {
            if pads.len() < 2 {
                continue;
            }
            let net_tracks: Vec<&TrackSegment> = self
                .tracks
                .iter()
                .filter(|t| t.net_id == net_id)
                .collect();
            let net_arcs: Vec<&TrackArc> = self
                .arcs
                .iter()
                .filter(|a| a.net_id == net_id)
                .collect();
            let net_vias: Vec<&Via> = self.vias.iter().filter(|v| v.net_id == net_id).collect();
            let net_zones: Vec<&Zone> = self
                .zones
                .iter()
                .filter(|z| z.net_id == net_id && !z.is_keepout)
                .collect();

            // Build node list: pads + track endpoints + via centers with physical copper radius
            let mut nodes: Vec<(V2, f64, Vec<String>)> = pads.clone();
            let pad_count = pads.len();
            for t in &net_tracks {
                let r = 0.5 * t.width;
                nodes.push((t.start, r, vec![t.layer.clone()]));
                nodes.push((t.end, r, vec![t.layer.clone()]));
            }
            for a in &net_arcs {
                let r = 0.5 * a.width;
                nodes.push((a.start, r, vec![a.layer.clone()]));
                nodes.push((a.end, r, vec![a.layer.clone()]));
            }
            let cu_all = self.copper_layers();
            for v in &net_vias {
                nodes.push((v.at, 0.5 * v.size, cu_all.clone()));
            }

            let m = nodes.len();
            let mut parent: Vec<usize> = (0..m).collect();
            fn find(p: &mut [usize], mut x: usize) -> usize {
                while p[x] != x {
                    p[x] = p[p[x]];
                    x = p[x];
                }
                x
            }
            let union = |a: usize, b: usize, p: &mut [usize]| {
                let ra = find(p, a);
                let rb = find(p, b);
                if ra != rb {
                    p[rb] = ra;
                }
            };

            let mut idx = pad_count;
            for t in &net_tracks {
                union(idx, idx + 1, &mut parent);
                for i in 0..m {
                    let tol = (nodes[i].1 + 0.5 * t.width + 0.08).max(0.25);
                    if nodes[i].2.iter().any(|l| l == &t.layer)
                        && point_on_segment(nodes[i].0, t.start, t.end, tol)
                    {
                        union(idx, i, &mut parent);
                    }
                }
                idx += 2;
            }
            for a in &net_arcs {
                union(idx, idx + 1, &mut parent);
                for i in 0..m {
                    let tol = (nodes[i].1 + 0.5 * a.width + 0.1).max(0.35);
                    if nodes[i].2.iter().any(|l| l == &a.layer)
                        && (nodes[i].0.dist(a.start) <= tol
                            || nodes[i].0.dist(a.mid) <= tol
                            || nodes[i].0.dist(a.end) <= tol)
                    {
                        union(idx, i, &mut parent);
                    }
                }
                idx += 2;
            }

            // Same-location / overlapping copper across pads, track ends & vias
            for i in 0..m {
                for j in (i + 1)..m {
                    let touch = (nodes[i].1 + nodes[j].1 + 0.05).max(0.25);
                    if nodes[i].0.dist(nodes[j].0) <= touch
                        && nodes[i].2.iter().any(|l| nodes[j].2.contains(l))
                    {
                        union(i, j, &mut parent);
                    }
                }
            }

            // Filled zone copper pour & thermal-relief spoke connectivity
            for z in &net_zones {
                for fp in &z.filled_polygons {
                    let mut inside_nodes = Vec::new();
                    for i in 0..m {
                        if !nodes[i].2.iter().any(|l| l == &fp.layer) {
                            continue;
                        }
                        let pos = nodes[i].0;
                        let spoke_reach = nodes[i].1 + 0.20;
                        let connected = point_in_polygon(pos, &fp.pts)
                            || fp.pts.iter().any(|v| v.dist(pos) <= spoke_reach);
                        if connected {
                            inside_nodes.push(i);
                        }
                    }
                    for win in inside_nodes.windows(2) {
                        union(win[0], win[1], &mut parent);
                    }
                }
            }

            // Group original pads by connected component and build MST airwires between components
            let mut comps: BTreeMap<usize, Vec<V2>> = BTreeMap::new();
            for i in 0..pad_count {
                let r = find(&mut parent, i);
                comps.entry(r).or_default().push(pads[i].0);
            }
            if comps.len() > 1 {
                let comp_vec: Vec<Vec<V2>> = comps.into_values().collect();
                let k = comp_vec.len();
                let mut visited = vec![false; k];
                visited[0] = true;
                let net_name = self.net_name(net_id).to_string();
                for _ in 1..k {
                    let mut best: Option<(f64, usize, V2, V2)> = None;
                    for ci in 0..k {
                        if !visited[ci] {
                            continue;
                        }
                        for cj in 0..k {
                            if visited[cj] {
                                continue;
                            }
                            for &pa in &comp_vec[ci] {
                                for &pb in &comp_vec[cj] {
                                    let d = pa.dist_sq(pb);
                                    if best.is_none_or(|(bd, _, _, _)| d < bd) {
                                        best = Some((d, cj, pa, pb));
                                    }
                                }
                            }
                        }
                    }
                    if let Some((_, next_c, from, to)) = best {
                        visited[next_c] = true;
                        airwires.push(RatsnestLine {
                            net_id,
                            net_name: net_name.clone(),
                            from,
                            to,
                        });
                    }
                }
            }
        }
        airwires
    }

    /// Forward-annotates schematic netlist & component changes onto the PCB ("Update PCB from Schematic").
    pub fn sync_from_schematic(&mut self, sch: &Schematic) -> usize {
        let nets = sch.extract_netlist();
        let mut updates = 0usize;

        for s in sch.all_component_symbols() {
            if !s.on_board {
                continue;
            }
            let r = s.reference();
            if let Some(fp) = self.footprints.iter_mut().find(|f| f.reference == r) {
                if fp.value != s.value() {
                    fp.value = s.value().to_string();
                    fp.dirty = true;
                    updates += 1;
                }
                if fp.dnp != s.dnp {
                    fp.dnp = s.dnp;
                    fp.dirty = true;
                    updates += 1;
                }
            } else if !s.footprint().is_empty() {
                let idx = self.footprints.len();
                let x = 70.0 + (idx % 6) as f64 * 14.0;
                let y = 60.0 + (idx / 6) as f64 * 14.0;
                self.footprints.push(make_default_footprint_for(
                    r,
                    s.value(),
                    s.footprint(),
                    V2::new(x, y),
                ));
                updates += 1;
            }
        }

        for net in &nets {
            let nid = self.find_or_create_net(&net.name);
            for pin in &net.pins {
                if let Some(fp) = self.footprints.iter_mut().find(|f| f.reference == pin.reference) {
                    for pad in &mut fp.pads {
                        if pad.number == pin.pin_number && pad.net_id != nid {
                            pad.net_id = nid;
                            pad.net_name = net.name.clone();
                            fp.dirty = true;
                            fp.raw_sexpr = None;
                            updates += 1;
                        }
                    }
                }
            }
        }
        if updates > 0 {
            self.dirty = true;
        }
        updates
    }
}

pub fn make_default_footprint_for(reference: &str, value: &str, lib_id: &str, at: V2) -> Footprint {
    let is_ic = reference.starts_with('U');
    let mut pads = Vec::new();
    if is_ic {
        for i in 0..4 {
            let y = -1.905 + i as f64 * 1.27;
            pads.push(Pad {
                number: (i + 1).to_string(),
                kind: PadKind::Smd,
                shape: PadShape::RoundRect,
                at: V2::new(-2.4, y),
                angle_deg: 0.0,
                size: V2::new(1.5, 0.6),
                drill: None,
                layers: vec!["F.Cu".into(), "F.Paste".into(), "F.Mask".into()],
                net_id: 0,
                net_name: String::new(),
                roundrect_rratio: 0.25,
                jumper_group: None,
                custom_polygons: Vec::new(),
                uuid: Uuid::new_v4().to_string(),
            });
            pads.push(Pad {
                number: (8 - i).to_string(),
                kind: PadKind::Smd,
                shape: PadShape::RoundRect,
                at: V2::new(2.4, y),
                angle_deg: 0.0,
                size: V2::new(1.5, 0.6),
                drill: None,
                layers: vec!["F.Cu".into(), "F.Paste".into(), "F.Mask".into()],
                net_id: 0,
                net_name: String::new(),
                roundrect_rratio: 0.25,
                jumper_group: None,
                custom_polygons: Vec::new(),
                uuid: Uuid::new_v4().to_string(),
            });
        }
    } else {
        for (num, x) in [("1", -0.8), ("2", 0.8)] {
            pads.push(Pad {
                number: num.to_string(),
                kind: PadKind::Smd,
                shape: PadShape::RoundRect,
                at: V2::new(x, 0.0),
                angle_deg: 0.0,
                size: V2::new(0.9, 0.95),
                drill: None,
                layers: vec!["F.Cu".into(), "F.Paste".into(), "F.Mask".into()],
                net_id: 0,
                net_name: String::new(),
                roundrect_rratio: 0.25,
                jumper_group: None,
                custom_polygons: Vec::new(),
                uuid: Uuid::new_v4().to_string(),
            });
        }
    }
    Footprint {
        uuid: Uuid::new_v4().to_string(),
        lib_id: lib_id.to_string(),
        layer: "F.Cu".to_string(),
        at,
        rotation_deg: 0.0,
        reference: reference.to_string(),
        value: value.to_string(),
        descr: String::new(),
        tags: String::new(),
        attr: vec!["smd".to_string()],
        dnp: false,
        exclude_from_bom: false,
        properties: BTreeMap::new(),
        pads,
        graphics: vec![GraphicShape::Rect {
            start: V2::new(-1.6, -1.0),
            end: V2::new(1.6, 1.0),
            width: 0.12,
            fill: false,
            layer: "F.SilkS".into(),
            uuid: Uuid::new_v4().to_string(),
        }],
        models_3d: Vec::new(),
        raw_sexpr: None,
        dirty: true,
    }
}

pub fn flip_layer_name(l: &str) -> String {
    if let Some(rest) = l.strip_prefix("F.") {
        format!("B.{}", rest)
    } else if let Some(rest) = l.strip_prefix("B.") {
        format!("F.{}", rest)
    } else {
        l.to_string()
    }
}

fn include_graphic_in_bbox(g: &GraphicShape, bb: &mut BBox) {
    match g {
        GraphicShape::Line { start, end, .. } | GraphicShape::Rect { start, end, .. } => {
            bb.include(*start);
            bb.include(*end);
        }
        GraphicShape::Circle { center, end, .. } => {
            let r = center.dist(*end);
            bb.include(V2::new(center.x - r, center.y - r));
            bb.include(V2::new(center.x + r, center.y + r));
        }
        GraphicShape::Arc { start, mid, end, .. } => {
            bb.include(*start);
            bb.include(*mid);
            bb.include(*end);
        }
        GraphicShape::Poly { pts, .. } => {
            for p in pts {
                bb.include(*p);
            }
        }
        GraphicShape::Text { at, .. } => bb.include(*at),
    }
}

fn parse_footprint(node: &SExpr, net_map: &HashMap<u32, String>) -> Option<Footprint> {
    let lib_id = node.str_at(1).unwrap_or("Footprint").to_string();
    let layer = node.child_str("layer").unwrap_or("F.Cu").to_string();
    let (x, y, rot) = node.child_xya("at").unwrap_or((0.0, 0.0, 0.0));
    let uuid = node
        .child_str("uuid")
        .or_else(|| node.child_str("tstamp"))
        .map(|s| s.to_string())
        .unwrap_or_else(|| Uuid::new_v4().to_string());
    let descr = node.child_str("descr").unwrap_or("").to_string();
    let tags = node.child_str("tags").unwrap_or("").to_string();

    let mut attr = Vec::new();
    let mut dnp = node.flag_enabled("dnp");
    let mut exclude_from_bom = false;
    if let Some(an) = node.child_named("attr") {
        for a in an.as_list().unwrap_or(&[]).iter().skip(1) {
            if let Some(s) = a.as_str() {
                if s == "dnp" {
                    dnp = true;
                }
                if s == "exclude_from_bom" {
                    exclude_from_bom = true;
                }
                attr.push(s.to_string());
            }
        }
    }

    let mut reference = String::from("REF**");
    let mut value = lib_id.split(':').next_back().unwrap_or(&lib_id).to_string();
    let mut properties = BTreeMap::new();
    let mut graphics = Vec::new();

    for p in node.children_named("property") {
        if let (Some(k), Some(v)) = (p.str_at(1), p.str_at(2)) {
            if k == "Reference" {
                reference = v.to_string();
            } else if k == "Value" {
                value = v.to_string();
            }
            properties.insert(k.to_string(), v.to_string());

            // Only emit physical board silkscreen/fab text if the `(property ...)` explicitly specifies a `(layer ...)`
            // and is not a `ki_*` library metadata filter (`ki_fp_filters`, `ki_keywords`, etc.)!
            if !k.starts_with("ki_") {
                if let Some(pl_str) = p.child_str("layer") {
                    let (px, py, pa) = p.child_xya("at").unwrap_or((0.0, 0.0, 0.0));
                    let hidden = p.flag_enabled("hide")
                        || p.child_named("effects").is_some_and(|e| e.flag_enabled("hide"));
                    let size = p
                        .child_named("effects")
                        .and_then(|e| e.child_named("font"))
                        .and_then(|f| f.child_xy("size"))
                        .map(|(w, _)| w)
                        .unwrap_or(1.0);
                    graphics.push(GraphicShape::Text {
                        text: v.to_string(),
                        at: V2::new(px, py),
                        angle_deg: pa,
                        size,
                        layer: pl_str.to_string(),
                        hidden,
                        uuid: p
                            .child_str("uuid")
                            .map(|s| s.to_string())
                            .unwrap_or_else(|| Uuid::new_v4().to_string()),
                    });
                }
            }
        }
    }

    // Legacy KiCad 6/7 `(fp_text reference "U1" ...)`
    for ft in node.children_named("fp_text") {
        let kind = ft.str_at(1).unwrap_or("user");
        let txt = ft.str_at(2).unwrap_or("").to_string();
        if kind == "reference" && reference == "REF**" && !txt.is_empty() {
            reference = txt.clone();
        } else if kind == "value" && !txt.is_empty() {
            value = txt.clone();
        }
        let (px, py, pa) = ft.child_xya("at").unwrap_or((0.0, 0.0, 0.0));
        let pl = ft.child_str("layer").unwrap_or("F.SilkS").to_string();
        let hidden = ft.flag_enabled("hide")
            || ft.child_named("effects").is_some_and(|e| e.flag_enabled("hide"));
        let resolved_txt = if txt == "${REFERENCE}" {
            reference.clone()
        } else {
            txt
        };
        graphics.push(GraphicShape::Text {
            text: resolved_txt,
            at: V2::new(px, py),
            angle_deg: pa,
            size: 1.0,
            layer: pl,
            hidden,
            uuid: Uuid::new_v4().to_string(),
        });
    }

    for item in node.as_list().unwrap_or(&[]).iter().skip(1) {
        if matches!(
            item.tag(),
            Some("fp_line" | "fp_rect" | "fp_circle" | "fp_arc" | "fp_poly")
        ) {
            if let Some(g) = parse_graphic(item) {
                graphics.push(g);
            }
        }
    }

    let mut pads = Vec::new();
    for pn in node.children_named("pad") {
        let number = pn.str_at(1).unwrap_or("").to_string();
        let kind = PadKind::from_kicad(pn.str_at(2).unwrap_or("thru_hole"));
        let shape = PadShape::from_kicad(pn.str_at(3).unwrap_or("oval"));
        let (px, py, pa) = pn.child_xya("at").unwrap_or((0.0, 0.0, 0.0));
        let (mut sx, mut sy) = pn.child_xy("size").unwrap_or((1.0, 1.0));
        let mut custom_polygons = Vec::new();
        if shape == PadShape::Custom {
            if let Some(prims) = pn.child_named("primitives") {
                let mut pbb = BBox::EMPTY;
                for poly in prims.children_named("gr_poly") {
                    if let Some(pts_n) = poly.child_named("pts") {
                        let mut cpoly = Vec::new();
                        for xy in pts_n.children_named("xy") {
                            if let (Some(x), Some(y)) = (xy.f64_at(1), xy.f64_at(2)) {
                                let pt = V2::new(x, y);
                                pbb.include(pt);
                                cpoly.push(pt);
                            }
                        }
                        if cpoly.len() >= 3 {
                            custom_polygons.push(cpoly);
                        }
                    }
                }
                if pbb.is_valid() {
                    sx = sx.max(pbb.width());
                    sy = sy.max(pbb.height());
                }
            }
        }
        let drill = pn.child_named("drill").and_then(|d| {
            d.f64_at(1)
                .or_else(|| d.f64_at(2))
                .or_else(|| d.child_f64("diameter"))
        });
        let layers: Vec<String> = pn
            .child_named("layers")
            .and_then(|l| l.as_list())
            .unwrap_or(&[])
            .iter()
            .skip(1)
            .filter_map(|a| a.as_str().map(|s| s.to_string()))
            .collect();
        let (net_id, net_name) = if let Some(nn) = pn.child_named("net") {
            let id = nn.i64_at(1).unwrap_or(0) as u32;
            let nm = nn
                .str_at(2)
                .map(|s| s.to_string())
                .or_else(|| net_map.get(&id).cloned())
                .unwrap_or_default();
            (id, nm)
        } else {
            (0, String::new())
        };
        let rratio = pn.child_f64("roundrect_rratio").unwrap_or(0.25);
        let jumper_group = pn
            .child_named("jumper_group")
            .and_then(|j| j.i64_at(1))
            .map(|v| v as u32);
        let puuid = pn
            .child_str("uuid")
            .map(|s| s.to_string())
            .unwrap_or_else(|| Uuid::new_v4().to_string());
        pads.push(Pad {
            number,
            kind,
            shape,
            at: V2::new(px, py),
            angle_deg: pa,
            size: V2::new(sx, sy),
            drill,
            layers,
            net_id,
            net_name,
            roundrect_rratio: rratio,
            jumper_group,
            custom_polygons,
            uuid: puuid,
        });
    }

    let mut models_3d = Vec::new();
    for mn in node.children_named("model") {
        if let Some(mpath) = mn.str_at(1) {
            let offset = parse_xyz(mn.child_named("offset").or_else(|| mn.child_named("at")), [0.0, 0.0, 0.0]);
            let scale = parse_xyz(mn.child_named("scale"), [1.0, 1.0, 1.0]);
            let rotate = parse_xyz(mn.child_named("rotate"), [0.0, 0.0, 0.0]);
            models_3d.push(Model3DRef {
                path: mpath.to_string(),
                offset,
                scale,
                rotate,
            });
        }
    }

    Some(Footprint {
        uuid,
        lib_id,
        layer,
        at: V2::new(x, y),
        rotation_deg: rot,
        reference,
        value,
        descr,
        tags,
        attr,
        dnp,
        exclude_from_bom,
        properties,
        pads,
        graphics,
        models_3d,
        raw_sexpr: Some(node.clone()),
        dirty: false,
    })
}

fn parse_xyz(node: Option<&SExpr>, default: [f64; 3]) -> [f64; 3] {
    let Some(n) = node else { return default };
    let inner = n.child_named("xyz").unwrap_or(n);
    [
        inner.f64_at(1).unwrap_or(default[0]),
        inner.f64_at(2).unwrap_or(default[1]),
        inner.f64_at(3).unwrap_or(default[2]),
    ]
}

fn parse_graphic(node: &SExpr) -> Option<GraphicShape> {
    let tag = node.tag()?;
    let width = node
        .child_named("stroke")
        .and_then(|s| s.child_f64("width"))
        .or_else(|| node.child_f64("width"))
        .unwrap_or(0.12);
    let layer = node.child_str("layer").unwrap_or("F.SilkS").to_string();
    let fill = node
        .child_named("fill")
        .and_then(|f| f.str_at(1))
        .is_some_and(|s| s == "solid" || s == "yes");
    let uuid = node
        .child_str("uuid")
        .map(|s| s.to_string())
        .unwrap_or_else(|| Uuid::new_v4().to_string());

    match tag {
        "gr_line" | "fp_line" => {
            let (sx, sy) = node.child_xy("start")?;
            let (ex, ey) = node.child_xy("end")?;
            Some(GraphicShape::Line {
                start: V2::new(sx, sy),
                end: V2::new(ex, ey),
                width,
                layer,
                uuid,
            })
        }
        "gr_rect" | "fp_rect" => {
            let (sx, sy) = node.child_xy("start")?;
            let (ex, ey) = node.child_xy("end")?;
            Some(GraphicShape::Rect {
                start: V2::new(sx, sy),
                end: V2::new(ex, ey),
                width,
                fill,
                layer,
                uuid,
            })
        }
        "gr_circle" | "fp_circle" => {
            let (cx, cy) = node.child_xy("center")?;
            let (ex, ey) = node.child_xy("end")?;
            Some(GraphicShape::Circle {
                center: V2::new(cx, cy),
                end: V2::new(ex, ey),
                width,
                fill,
                layer,
                uuid,
            })
        }
        "gr_arc" | "fp_arc" => {
            let (sx, sy) = node.child_xy("start")?;
            let (mx, my) = node.child_xy("mid")?;
            let (ex, ey) = node.child_xy("end")?;
            Some(GraphicShape::Arc {
                start: V2::new(sx, sy),
                mid: V2::new(mx, my),
                end: V2::new(ex, ey),
                width,
                layer,
                uuid,
            })
        }
        "gr_poly" | "fp_poly" => {
            let pts: Vec<V2> = node
                .child_named("pts")?
                .children_named("xy")
                .filter_map(|xy| Some(V2::new(xy.f64_at(1)?, xy.f64_at(2)?)))
                .collect();
            Some(GraphicShape::Poly {
                pts,
                width,
                fill,
                layer,
                uuid,
            })
        }
        "gr_text" => {
            let text = node.str_at(1).unwrap_or("").to_string();
            let (x, y, a) = node.child_xya("at").unwrap_or((0.0, 0.0, 0.0));
            let size = node
                .child_named("effects")
                .and_then(|e| e.child_named("font"))
                .and_then(|f| f.child_xy("size"))
                .map(|(w, _)| w)
                .unwrap_or(1.27);
            let hidden = node.flag_enabled("hide");
            Some(GraphicShape::Text {
                text,
                at: V2::new(x, y),
                angle_deg: a,
                size,
                layer,
                hidden,
                uuid,
            })
        }
        _ => None,
    }
}

fn parse_zone(node: &SExpr, net_map: &HashMap<u32, String>) -> Option<Zone> {
    let net_id = node
        .child_named("net")
        .and_then(|n| n.i64_at(1))
        .unwrap_or(0) as u32;
    let net_name = node
        .child_str("net_name")
        .map(|s| s.to_string())
        .or_else(|| net_map.get(&net_id).cloned())
        .unwrap_or_default();
    let mut layers = Vec::new();
    if let Some(l) = node.child_str("layer") {
        layers.push(l.to_string());
    }
    if let Some(ls) = node.child_named("layers") {
        for a in ls.as_list().unwrap_or(&[]).iter().skip(1) {
            if let Some(s) = a.as_str() {
                layers.push(s.to_string());
            }
        }
    }
    if layers.is_empty() {
        layers.push("F.Cu".to_string());
    }
    let priority = node
        .child_named("priority")
        .and_then(|p| p.i64_at(1))
        .unwrap_or(0) as u32;
    let min_thickness = node.child_f64("min_thickness").unwrap_or(0.25);
    let (clearance, thermal_gap, thermal_bridge_width) =
        if let Some(cp) = node.child_named("connect_pads") {
            (
                cp.child_f64("clearance").unwrap_or(0.5),
                node.child_f64("thermal_gap").unwrap_or(0.5),
                node.child_f64("thermal_bridge_width").unwrap_or(0.5),
            )
        } else {
            (0.5, 0.5, 0.5)
        };
    let is_keepout = node.child_named("keepout").is_some();
    let uuid = node
        .child_str("uuid")
        .map(|s| s.to_string())
        .unwrap_or_else(|| Uuid::new_v4().to_string());

    let mut outline = Vec::new();
    if let Some(poly) = node.child_named("polygon") {
        if let Some(pts) = poly.child_named("pts") {
            for xy in pts.children_named("xy") {
                if let (Some(x), Some(y)) = (xy.f64_at(1), xy.f64_at(2)) {
                    outline.push(V2::new(x, y));
                }
            }
        }
    }

    let mut filled_polygons = Vec::new();
    for fp in node.children_named("filled_polygon") {
        let flayer = fp
            .child_str("layer")
            .unwrap_or_else(|| layers.first().map(|s| s.as_str()).unwrap_or("F.Cu"))
            .to_string();
        if let Some(pts_node) = fp.child_named("pts") {
            let pts: Vec<V2> = pts_node
                .children_named("xy")
                .filter_map(|xy| Some(V2::new(xy.f64_at(1)?, xy.f64_at(2)?)))
                .collect();
            if pts.len() >= 3 {
                filled_polygons.push(FilledZonePoly { layer: flayer, pts });
            }
        }
    }

    Some(Zone {
        uuid,
        net_id,
        net_name,
        layers,
        priority,
        clearance,
        min_thickness,
        thermal_gap,
        thermal_bridge_width,
        is_keepout,
        outline,
        filled_polygons,
        raw_sexpr: Some(node.clone()),
        dirty: false,
    })
}

fn footprint_to_sexpr(fp: &Footprint) -> SExpr {
    if !fp.dirty {
        if let Some(raw) = &fp.raw_sexpr {
            return raw.clone();
        }
    }
    let mut ch = vec![
        SExpr::quoted(&fp.lib_id),
        SExpr::tagged("layer", vec![SExpr::quoted(&fp.layer)]),
        SExpr::tagged("uuid", vec![SExpr::quoted(&fp.uuid)]),
        SExpr::tagged(
            "at",
            vec![SExpr::num(fp.at.x), SExpr::num(fp.at.y), SExpr::num(fp.rotation_deg)],
        ),
        SExpr::tagged(
            "property",
            vec![
                SExpr::quoted("Reference"),
                SExpr::quoted(&fp.reference),
                SExpr::tagged("at", vec![SExpr::num(0.0), SExpr::num(-2.5), SExpr::num(0.0)]),
                SExpr::tagged("layer", vec![SExpr::quoted("F.SilkS")]),
            ],
        ),
        SExpr::tagged(
            "property",
            vec![
                SExpr::quoted("Value"),
                SExpr::quoted(&fp.value),
                SExpr::tagged("at", vec![SExpr::num(0.0), SExpr::num(2.5), SExpr::num(0.0)]),
                SExpr::tagged("layer", vec![SExpr::quoted("F.Fab")]),
            ],
        ),
    ];
    if fp.dnp {
        ch.push(SExpr::tagged("attr", vec![SExpr::atom("dnp")]));
    }
    for g in &fp.graphics {
        if !matches!(g, GraphicShape::Text { .. }) {
            ch.push(graphic_to_sexpr(g, "fp_"));
        }
    }
    for p in &fp.pads {
        let mut pch = vec![
            SExpr::quoted(&p.number),
            SExpr::atom(p.kind.as_kicad()),
            SExpr::atom(p.shape.as_kicad()),
            SExpr::tagged("at", vec![SExpr::num(p.at.x), SExpr::num(p.at.y), SExpr::num(p.angle_deg)]),
            SExpr::tagged("size", vec![SExpr::num(p.size.x), SExpr::num(p.size.y)]),
        ];
        if let Some(d) = p.drill {
            pch.push(SExpr::tagged("drill", vec![SExpr::num(d)]));
        }
        pch.push(SExpr::tagged(
            "layers",
            p.layers.iter().map(SExpr::quoted).collect(),
        ));
        if p.net_id > 0 {
            pch.push(SExpr::tagged(
                "net",
                vec![SExpr::atom(p.net_id.to_string()), SExpr::quoted(&p.net_name)],
            ));
        }
        if let Some(jg) = p.jumper_group {
            pch.push(SExpr::tagged("jumper_group", vec![SExpr::atom(jg.to_string())]));
        }
        pch.push(SExpr::tagged("uuid", vec![SExpr::quoted(&p.uuid)]));
        ch.push(SExpr::tagged("pad", pch));
    }
    for m in &fp.models_3d {
        ch.push(SExpr::tagged(
            "model",
            vec![
                SExpr::quoted(&m.path),
                SExpr::tagged(
                    "offset",
                    vec![SExpr::tagged(
                        "xyz",
                        vec![SExpr::num(m.offset[0]), SExpr::num(m.offset[1]), SExpr::num(m.offset[2])],
                    )],
                ),
                SExpr::tagged(
                    "scale",
                    vec![SExpr::tagged(
                        "xyz",
                        vec![SExpr::num(m.scale[0]), SExpr::num(m.scale[1]), SExpr::num(m.scale[2])],
                    )],
                ),
                SExpr::tagged(
                    "rotate",
                    vec![SExpr::tagged(
                        "xyz",
                        vec![SExpr::num(m.rotate[0]), SExpr::num(m.rotate[1]), SExpr::num(m.rotate[2])],
                    )],
                ),
            ],
        ));
    }
    SExpr::tagged("footprint", ch)
}

fn graphic_to_sexpr(g: &GraphicShape, prefix: &str) -> SExpr {
    match g {
        GraphicShape::Line { start, end, width, layer, uuid } => SExpr::tagged(
            &format!("{}line", prefix),
            vec![
                SExpr::tagged("start", vec![SExpr::num(start.x), SExpr::num(start.y)]),
                SExpr::tagged("end", vec![SExpr::num(end.x), SExpr::num(end.y)]),
                SExpr::tagged("stroke", vec![SExpr::tagged("width", vec![SExpr::num(*width)]), SExpr::tagged("type", vec![SExpr::atom("solid")])]),
                SExpr::tagged("layer", vec![SExpr::quoted(layer)]),
                SExpr::tagged("uuid", vec![SExpr::quoted(uuid)]),
            ],
        ),
        GraphicShape::Rect { start, end, width, fill, layer, uuid } => SExpr::tagged(
            &format!("{}rect", prefix),
            vec![
                SExpr::tagged("start", vec![SExpr::num(start.x), SExpr::num(start.y)]),
                SExpr::tagged("end", vec![SExpr::num(end.x), SExpr::num(end.y)]),
                SExpr::tagged("stroke", vec![SExpr::tagged("width", vec![SExpr::num(*width)]), SExpr::tagged("type", vec![SExpr::atom("solid")])]),
                SExpr::tagged("fill", vec![SExpr::atom(if *fill { "solid" } else { "none" })]),
                SExpr::tagged("layer", vec![SExpr::quoted(layer)]),
                SExpr::tagged("uuid", vec![SExpr::quoted(uuid)]),
            ],
        ),
        GraphicShape::Circle { center, end, width, fill, layer, uuid } => SExpr::tagged(
            &format!("{}circle", prefix),
            vec![
                SExpr::tagged("center", vec![SExpr::num(center.x), SExpr::num(center.y)]),
                SExpr::tagged("end", vec![SExpr::num(end.x), SExpr::num(end.y)]),
                SExpr::tagged("stroke", vec![SExpr::tagged("width", vec![SExpr::num(*width)]), SExpr::tagged("type", vec![SExpr::atom("solid")])]),
                SExpr::tagged("fill", vec![SExpr::atom(if *fill { "solid" } else { "none" })]),
                SExpr::tagged("layer", vec![SExpr::quoted(layer)]),
                SExpr::tagged("uuid", vec![SExpr::quoted(uuid)]),
            ],
        ),
        GraphicShape::Arc { start, mid, end, width, layer, uuid } => SExpr::tagged(
            &format!("{}arc", prefix),
            vec![
                SExpr::tagged("start", vec![SExpr::num(start.x), SExpr::num(start.y)]),
                SExpr::tagged("mid", vec![SExpr::num(mid.x), SExpr::num(mid.y)]),
                SExpr::tagged("end", vec![SExpr::num(end.x), SExpr::num(end.y)]),
                SExpr::tagged("stroke", vec![SExpr::tagged("width", vec![SExpr::num(*width)]), SExpr::tagged("type", vec![SExpr::atom("solid")])]),
                SExpr::tagged("layer", vec![SExpr::quoted(layer)]),
                SExpr::tagged("uuid", vec![SExpr::quoted(uuid)]),
            ],
        ),
        GraphicShape::Poly { pts, width, fill, layer, uuid } => SExpr::tagged(
            &format!("{}poly", prefix),
            vec![
                SExpr::tagged(
                    "pts",
                    pts.iter()
                        .map(|p| SExpr::tagged("xy", vec![SExpr::num(p.x), SExpr::num(p.y)]))
                        .collect(),
                ),
                SExpr::tagged("stroke", vec![SExpr::tagged("width", vec![SExpr::num(*width)]), SExpr::tagged("type", vec![SExpr::atom("solid")])]),
                SExpr::tagged("fill", vec![SExpr::atom(if *fill { "solid" } else { "none" })]),
                SExpr::tagged("layer", vec![SExpr::quoted(layer)]),
                SExpr::tagged("uuid", vec![SExpr::quoted(uuid)]),
            ],
        ),
        GraphicShape::Text { text, at, angle_deg, size, layer, uuid, .. } => SExpr::tagged(
            "gr_text",
            vec![
                SExpr::quoted(text),
                SExpr::tagged("at", vec![SExpr::num(at.x), SExpr::num(at.y), SExpr::num(*angle_deg)]),
                SExpr::tagged("layer", vec![SExpr::quoted(layer)]),
                SExpr::tagged(
                    "effects",
                    vec![SExpr::tagged(
                        "font",
                        vec![SExpr::tagged("size", vec![SExpr::num(*size), SExpr::num(*size)])],
                    )],
                ),
                SExpr::tagged("uuid", vec![SExpr::quoted(uuid)]),
            ],
        ),
    }
}

fn zone_to_sexpr(z: &Zone) -> SExpr {
    if !z.dirty {
        if let Some(raw) = &z.raw_sexpr {
            return raw.clone();
        }
    }
    let mut ch = vec![
        SExpr::tagged("net", vec![SExpr::atom(z.net_id.to_string())]),
        SExpr::tagged("net_name", vec![SExpr::quoted(&z.net_name)]),
    ];
    if z.layers.len() == 1 {
        ch.push(SExpr::tagged("layer", vec![SExpr::quoted(&z.layers[0])]));
    } else {
        ch.push(SExpr::tagged(
            "layers",
            z.layers.iter().map(SExpr::quoted).collect(),
        ));
    }
    ch.push(SExpr::tagged("uuid", vec![SExpr::quoted(&z.uuid)]));
    if z.priority > 0 {
        ch.push(SExpr::tagged("priority", vec![SExpr::atom(z.priority.to_string())]));
    }
    ch.push(SExpr::tagged(
        "connect_pads",
        vec![SExpr::tagged("clearance", vec![SExpr::num(z.clearance)])],
    ));
    ch.push(SExpr::tagged("min_thickness", vec![SExpr::num(z.min_thickness)]));
    ch.push(SExpr::tagged(
        "polygon",
        vec![SExpr::tagged(
            "pts",
            z.outline
                .iter()
                .map(|p| SExpr::tagged("xy", vec![SExpr::num(p.x), SExpr::num(p.y)]))
                .collect(),
        )],
    ));
    for fp in &z.filled_polygons {
        ch.push(SExpr::tagged(
            "filled_polygon",
            vec![
                SExpr::tagged("layer", vec![SExpr::quoted(&fp.layer)]),
                SExpr::tagged(
                    "pts",
                    fp.pts
                        .iter()
                        .map(|p| SExpr::tagged("xy", vec![SExpr::num(p.x), SExpr::num(p.y)]))
                        .collect(),
                ),
            ],
        ));
    }
    SExpr::tagged("zone", ch)
}
