use crate::geom::{BBox, V2, point_on_segment, segments_properly_cross, sym_local_to_sheet};
use crate::project::KiCadProject;
use crate::sexpr::{self, SExpr};
use crate::sym::{LibSymbol, PinElectricalType, resolve_extends};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SchProperty {
    pub key: String,
    pub value: String,
    pub at: V2,
    pub angle_deg: f64,
    pub size: f64,
    pub hidden: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SchSymbol {
    pub uuid: String,
    pub lib_id: String,
    pub at: V2,
    pub rotation_deg: f64,
    pub mirror_x: bool,
    pub mirror_y: bool,
    pub unit: u32,
    /// KiCad 10 alternate body style (1 = standard, 2 = alternate/DeMorgan)
    pub body_style: u32,
    pub in_bom: bool,
    pub on_board: bool,
    pub dnp: bool,
    pub exclude_from_sim: bool,
    /// KiCad 10 local power symbol flag
    pub local_power: bool,
    pub properties: Vec<SchProperty>,
    pub raw_sexpr: Option<SExpr>,
    pub dirty: bool,
}

impl SchSymbol {
    pub fn reference(&self) -> &str {
        self.prop("Reference").unwrap_or("U?")
    }

    pub fn value(&self) -> &str {
        self.prop("Value").unwrap_or("")
    }

    pub fn footprint(&self) -> &str {
        self.prop("Footprint").unwrap_or("")
    }

    pub fn prop(&self, key: &str) -> Option<&str> {
        self.properties
            .iter()
            .find(|p| p.key == key)
            .map(|p| p.value.as_str())
    }

    pub fn set_prop(&mut self, key: &str, val: impl Into<String>) {
        let val = val.into();
        if let Some(p) = self.properties.iter_mut().find(|p| p.key == key) {
            p.value = val;
        } else {
            self.properties.push(SchProperty {
                key: key.to_string(),
                value: val,
                at: self.at,
                angle_deg: 0.0,
                size: 1.27,
                hidden: !matches!(key, "Reference" | "Value"),
            });
        }
        self.dirty = true;
        self.raw_sexpr = None;
    }

    pub fn effective_dnp(&self, proj: Option<&KiCadProject>) -> bool {
        if let Some(ov) = proj.and_then(|p| p.active_override(self.reference())) {
            if let Some(d) = ov.dnp {
                return d;
            }
        }
        self.dnp
    }

    pub fn effective_value<'a>(&'a self, proj: Option<&'a KiCadProject>) -> &'a str {
        if let Some(ov) = proj.and_then(|p| p.active_override(self.reference())) {
            if let Some(v) = &ov.value {
                return v.as_str();
            }
        }
        self.value()
    }

    pub fn effective_footprint<'a>(&'a self, proj: Option<&'a KiCadProject>) -> &'a str {
        if let Some(ov) = proj.and_then(|p| p.active_override(self.reference())) {
            if let Some(fp) = &ov.footprint {
                return fp.as_str();
            }
        }
        self.footprint()
    }

    pub fn pin_sheet_pos(&self, pin_at_local: V2) -> V2 {
        sym_local_to_sheet(
            pin_at_local,
            self.at,
            self.rotation_deg,
            self.mirror_x,
            self.mirror_y,
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SchWire {
    pub uuid: String,
    pub start: V2,
    pub end: V2,
    pub is_bus: bool,
    pub stroke_width: f64,
    pub raw_sexpr: Option<SExpr>,
    pub dirty: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SchBusEntry {
    pub uuid: String,
    pub at: V2,
    pub size: V2,
    pub raw_sexpr: Option<SExpr>,
    pub dirty: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SchJunction {
    pub uuid: String,
    pub at: V2,
    pub diameter: f64,
    pub raw_sexpr: Option<SExpr>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SchNoConnect {
    pub uuid: String,
    pub at: V2,
    pub raw_sexpr: Option<SExpr>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LabelKind {
    Local,
    Global,
    Hierarchical,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SchLabel {
    pub uuid: String,
    pub text: String,
    pub kind: LabelKind,
    pub shape: String,
    pub at: V2,
    pub angle_deg: f64,
    pub size: f64,
    pub raw_sexpr: Option<SExpr>,
    pub dirty: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SchSheetPin {
    pub uuid: String,
    pub name: String,
    pub dir: String,
    pub at: V2,
    pub angle_deg: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SchSheetInstance {
    pub uuid: String,
    pub name: String,
    pub file: String,
    pub at: V2,
    pub size: V2,
    pub pins: Vec<SchSheetPin>,
    pub sub_sheet: Option<Box<Schematic>>,
    pub raw_sexpr: Option<SExpr>,
    pub dirty: bool,
}

/// KiCad 10 Schematic Group
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SchGroup {
    pub uuid: String,
    pub name: String,
    pub members: Vec<String>,
}

/// KiCad 10 Reusable Schematic Design Block
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SchDesignBlock {
    pub name: String,
    pub description: String,
    pub symbols: Vec<SchSymbol>,
    pub wires: Vec<SchWire>,
    pub labels: Vec<SchLabel>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SchText {
    pub uuid: String,
    pub text: String,
    pub at: V2,
    pub angle_deg: f64,
    pub size: f64,
    pub raw_sexpr: Option<SExpr>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SchematicNetPin {
    pub sheet_name: String,
    pub reference: String,
    pub pin_number: String,
    pub pin_name: String,
    pub elec_type: PinElectricalType,
    pub pos: V2,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SchematicNet {
    pub name: String,
    pub is_local_power: bool,
    pub pins: Vec<SchematicNetPin>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Schematic {
    pub path: Option<PathBuf>,
    pub version: u32,
    pub generator: String,
    pub uuid: String,
    pub paper: String,
    pub title: String,
    pub date: String,
    pub rev: String,
    pub company: String,
    pub lib_symbols: BTreeMap<String, LibSymbol>,
    pub symbols: Vec<SchSymbol>,
    pub wires: Vec<SchWire>,
    pub bus_entries: Vec<SchBusEntry>,
    pub junctions: Vec<SchJunction>,
    pub no_connects: Vec<SchNoConnect>,
    pub labels: Vec<SchLabel>,
    pub sheets: Vec<SchSheetInstance>,
    pub groups: Vec<SchGroup>,
    pub texts: Vec<SchText>,
    pub bus_aliases: BTreeMap<String, Vec<String>>,
    pub passthrough_nodes: Vec<SExpr>,
    pub original_source: Option<String>,
    pub dirty: bool,
}

impl Default for Schematic {
    fn default() -> Self {
        Self {
            path: None,
            version: 20250114,
            generator: "birunicad".to_string(),
            uuid: Uuid::new_v4().to_string(),
            paper: "A4".to_string(),
            title: "BiruniCAD Schematic".to_string(),
            date: "2026-12-18".to_string(),
            rev: "1.0".to_string(),
            company: "".to_string(),
            lib_symbols: BTreeMap::new(),
            symbols: Vec::new(),
            wires: Vec::new(),
            bus_entries: Vec::new(),
            junctions: Vec::new(),
            no_connects: Vec::new(),
            labels: Vec::new(),
            sheets: Vec::new(),
            groups: Vec::new(),
            texts: Vec::new(),
            bus_aliases: BTreeMap::new(),
            passthrough_nodes: Vec::new(),
            original_source: None,
            dirty: false,
        }
    }
}

impl Schematic {
    pub fn load(path: &Path) -> Result<Self, String> {
        let src = std::fs::read_to_string(path)
            .map_err(|e| format!("Failed to read schematic {}: {}", path.display(), e))?;
        let mut sch = Self::parse(&src, path.parent())?;
        sch.path = Some(path.to_path_buf());
        Ok(sch)
    }

    pub fn parse(src: &str, base_dir: Option<&Path>) -> Result<Self, String> {
        let root = sexpr::parse_lossless(src).map_err(|e| e.to_string())?;
        if root.tag() != Some("kicad_sch") {
            return Err("Expected (kicad_sch ...) root".to_string());
        }
        let mut sch = Self {
            original_source: Some(src.to_string()),
            dirty: false,
            ..Self::default()
        };

        for item in root.as_list().unwrap_or(&[]).iter().skip(1) {
            match item.tag() {
                Some("version") => {
                    sch.version = item.i64_at(1).unwrap_or(20250114) as u32;
                }
                Some("generator") => {
                    sch.generator = item.str_at(1).unwrap_or("eeschema").to_string();
                }
                Some("generator_version") => {}
                Some("uuid") => {
                    sch.uuid = item.str_at(1).unwrap_or(&sch.uuid).to_string();
                }
                Some("paper") => {
                    sch.paper = item.str_at(1).unwrap_or("A4").to_string();
                }
                Some("title_block") => {
                    sch.title = item.child_str("title").unwrap_or("").to_string();
                    sch.date = item.child_str("date").unwrap_or("").to_string();
                    sch.rev = item.child_str("rev").unwrap_or("").to_string();
                    sch.company = item.child_str("company").unwrap_or("").to_string();
                }
                Some("lib_symbols") => {
                    let mut parsed: Vec<LibSymbol> = item
                        .children_named("symbol")
                        .filter_map(LibSymbol::from_sexpr)
                        .collect();
                    resolve_extends(&mut parsed);
                    for s in parsed {
                        sch.lib_symbols.insert(s.id.clone(), s);
                    }
                }
                Some("bus_alias") => {
                    if let Some(name) = item.str_at(1) {
                        if let Some(members_node) = item.child_named("members") {
                            let members = members_node
                                .as_list()
                                .unwrap_or(&[])
                                .iter()
                                .skip(1)
                                .filter_map(|m| m.as_str().map(|s| s.to_string()))
                                .collect();
                            sch.bus_aliases.insert(name.to_string(), members);
                        }
                    }
                }
                Some("symbol") => {
                    if let Some(sym) = parse_placed_symbol(item) {
                        sch.symbols.push(sym);
                    }
                }
                Some("wire" | "bus") => {
                    let is_bus = item.tag() == Some("bus");
                    if let Some(pts) = item.child_named("pts") {
                        let coords: Vec<V2> = pts
                            .children_named("xy")
                            .filter_map(|xy| Some(V2::new(xy.f64_at(1)?, xy.f64_at(2)?)))
                            .collect();
                        let sw = item
                            .child_named("stroke")
                            .and_then(|s| s.child_f64("width"))
                            .unwrap_or(if is_bus { 0.508 } else { 0.1524 });
                        let uid = item
                            .child_str("uuid")
                            .map(|s| s.to_string())
                            .unwrap_or_else(|| Uuid::new_v4().to_string());
                        for pair in coords.windows(2) {
                            sch.wires.push(SchWire {
                                uuid: uid.clone(),
                                start: pair[0],
                                end: pair[1],
                                is_bus,
                                stroke_width: sw,
                                raw_sexpr: (coords.len() == 2).then(|| item.clone()),
                                dirty: false,
                            });
                        }
                    }
                }
                Some("bus_entry") => {
                    let (ax, ay) = item.child_xy("at").unwrap_or((0.0, 0.0));
                    let (sx, sy) = item.child_xy("size").unwrap_or((2.54, 2.54));
                    sch.bus_entries.push(SchBusEntry {
                        uuid: item
                            .child_str("uuid")
                            .map(|s| s.to_string())
                            .unwrap_or_else(|| Uuid::new_v4().to_string()),
                        at: V2::new(ax, ay),
                        size: V2::new(sx, sy),
                        raw_sexpr: Some(item.clone()),
                        dirty: false,
                    });
                }
                Some("junction") => {
                    let (x, y) = item.child_xy("at").unwrap_or((0.0, 0.0));
                    let d = item.child_f64("diameter").unwrap_or(0.9144);
                    sch.junctions.push(SchJunction {
                        uuid: item
                            .child_str("uuid")
                            .map(|s| s.to_string())
                            .unwrap_or_else(|| Uuid::new_v4().to_string()),
                        at: V2::new(x, y),
                        diameter: d,
                        raw_sexpr: Some(item.clone()),
                    });
                }
                Some("no_connect") => {
                    let (x, y) = item.child_xy("at").unwrap_or((0.0, 0.0));
                    sch.no_connects.push(SchNoConnect {
                        uuid: item
                            .child_str("uuid")
                            .map(|s| s.to_string())
                            .unwrap_or_else(|| Uuid::new_v4().to_string()),
                        at: V2::new(x, y),
                        raw_sexpr: Some(item.clone()),
                    });
                }
                Some("label" | "global_label" | "hierarchical_label") => {
                    let kind = match item.tag() {
                        Some("global_label") => LabelKind::Global,
                        Some("hierarchical_label") => LabelKind::Hierarchical,
                        _ => LabelKind::Local,
                    };
                    let text = item.str_at(1).unwrap_or("").to_string();
                    let (x, y, a) = item.child_xya("at").unwrap_or((0.0, 0.0, 0.0));
                    let shape = item.child_str("shape").unwrap_or("input").to_string();
                    let size = extract_font_size(item).unwrap_or(1.27);
                    sch.labels.push(SchLabel {
                        uuid: item
                            .child_str("uuid")
                            .map(|s| s.to_string())
                            .unwrap_or_else(|| Uuid::new_v4().to_string()),
                        text,
                        kind,
                        shape,
                        at: V2::new(x, y),
                        angle_deg: a,
                        size,
                        raw_sexpr: Some(item.clone()),
                        dirty: false,
                    });
                }
                Some("sheet") => {
                    if let Some(sheet) = parse_sheet_instance(item, base_dir) {
                        sch.sheets.push(sheet);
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
                    sch.groups.push(SchGroup { uuid, name, members });
                }
                Some("text") => {
                    let text = item.str_at(1).unwrap_or("").to_string();
                    let (x, y, a) = item.child_xya("at").unwrap_or((0.0, 0.0, 0.0));
                    let size = extract_font_size(item).unwrap_or(1.27);
                    sch.texts.push(SchText {
                        uuid: item
                            .child_str("uuid")
                            .map(|s| s.to_string())
                            .unwrap_or_else(|| Uuid::new_v4().to_string()),
                        text,
                        at: V2::new(x, y),
                        angle_deg: a,
                        size,
                        raw_sexpr: Some(item.clone()),
                    });
                }
                _ => {
                    sch.passthrough_nodes.push(item.clone());
                }
            }
        }
        Ok(sch)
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
            SExpr::tagged("uuid", vec![SExpr::quoted(&self.uuid)]),
            SExpr::tagged("paper", vec![SExpr::quoted(&self.paper)]),
        ];
        if !self.title.is_empty() || !self.rev.is_empty() || !self.company.is_empty() {
            let mut tb = Vec::new();
            if !self.title.is_empty() {
                tb.push(SExpr::tagged("title", vec![SExpr::quoted(&self.title)]));
            }
            if !self.date.is_empty() {
                tb.push(SExpr::tagged("date", vec![SExpr::quoted(&self.date)]));
            }
            if !self.rev.is_empty() {
                tb.push(SExpr::tagged("rev", vec![SExpr::quoted(&self.rev)]));
            }
            if !self.company.is_empty() {
                tb.push(SExpr::tagged("company", vec![SExpr::quoted(&self.company)]));
            }
            items.push(SExpr::tagged("title_block", tb));
        }

        for (alias, members) in &self.bus_aliases {
            let m = members.iter().map(SExpr::quoted).collect();
            items.push(SExpr::tagged(
                "bus_alias",
                vec![SExpr::quoted(alias), SExpr::tagged("members", m)],
            ));
        }

        let lib_syms: Vec<SExpr> = self.lib_symbols.values().map(|s| s.to_sexpr()).collect();
        items.push(SExpr::tagged("lib_symbols", lib_syms));

        for j in &self.junctions {
            if let Some(raw) = &j.raw_sexpr {
                items.push(raw.clone());
            } else {
                items.push(SExpr::tagged(
                    "junction",
                    vec![
                        SExpr::tagged("at", vec![SExpr::num(j.at.x), SExpr::num(j.at.y)]),
                        SExpr::tagged("diameter", vec![SExpr::num(j.diameter)]),
                        SExpr::tagged("uuid", vec![SExpr::quoted(&j.uuid)]),
                    ],
                ));
            }
        }

        for nc in &self.no_connects {
            if let Some(raw) = &nc.raw_sexpr {
                items.push(raw.clone());
            } else {
                items.push(SExpr::tagged(
                    "no_connect",
                    vec![
                        SExpr::tagged("at", vec![SExpr::num(nc.at.x), SExpr::num(nc.at.y)]),
                        SExpr::tagged("uuid", vec![SExpr::quoted(&nc.uuid)]),
                    ],
                ));
            }
        }

        for be in &self.bus_entries {
            if !be.dirty {
                if let Some(raw) = &be.raw_sexpr {
                    items.push(raw.clone());
                    continue;
                }
            }
            items.push(SExpr::tagged(
                "bus_entry",
                vec![
                    SExpr::tagged("at", vec![SExpr::num(be.at.x), SExpr::num(be.at.y)]),
                    SExpr::tagged("size", vec![SExpr::num(be.size.x), SExpr::num(be.size.y)]),
                    SExpr::tagged("uuid", vec![SExpr::quoted(&be.uuid)]),
                ],
            ));
        }

        for w in &self.wires {
            if !w.dirty {
                if let Some(raw) = &w.raw_sexpr {
                    items.push(raw.clone());
                    continue;
                }
            }
            let tag = if w.is_bus { "bus" } else { "wire" };
            items.push(SExpr::tagged(
                tag,
                vec![
                    SExpr::tagged(
                        "pts",
                        vec![
                            SExpr::tagged("xy", vec![SExpr::num(w.start.x), SExpr::num(w.start.y)]),
                            SExpr::tagged("xy", vec![SExpr::num(w.end.x), SExpr::num(w.end.y)]),
                        ],
                    ),
                    SExpr::tagged(
                        "stroke",
                        vec![
                            SExpr::tagged("width", vec![SExpr::num(w.stroke_width)]),
                            SExpr::tagged("type", vec![SExpr::atom("default")]),
                        ],
                    ),
                    SExpr::tagged("uuid", vec![SExpr::quoted(&w.uuid)]),
                ],
            ));
        }

        for l in &self.labels {
            if !l.dirty {
                if let Some(raw) = &l.raw_sexpr {
                    items.push(raw.clone());
                    continue;
                }
            }
            let tag = match l.kind {
                LabelKind::Local => "label",
                LabelKind::Global => "global_label",
                LabelKind::Hierarchical => "hierarchical_label",
            };
            let mut ch = vec![SExpr::quoted(&l.text)];
            if l.kind != LabelKind::Local {
                ch.push(SExpr::tagged("shape", vec![SExpr::atom(&l.shape)]));
            }
            ch.push(SExpr::tagged(
                "at",
                vec![SExpr::num(l.at.x), SExpr::num(l.at.y), SExpr::num(l.angle_deg)],
            ));
            ch.push(SExpr::tagged(
                "effects",
                vec![SExpr::tagged(
                    "font",
                    vec![SExpr::tagged("size", vec![SExpr::num(l.size), SExpr::num(l.size)])],
                )],
            ));
            ch.push(SExpr::tagged("uuid", vec![SExpr::quoted(&l.uuid)]));
            items.push(SExpr::tagged(tag, ch));
        }

        for t in &self.texts {
            if let Some(raw) = &t.raw_sexpr {
                items.push(raw.clone());
            } else {
                items.push(SExpr::tagged(
                    "text",
                    vec![
                        SExpr::quoted(&t.text),
                        SExpr::tagged("at", vec![SExpr::num(t.at.x), SExpr::num(t.at.y), SExpr::num(t.angle_deg)]),
                        SExpr::tagged(
                            "effects",
                            vec![SExpr::tagged(
                                "font",
                                vec![SExpr::tagged("size", vec![SExpr::num(t.size), SExpr::num(t.size)])],
                            )],
                        ),
                        SExpr::tagged("uuid", vec![SExpr::quoted(&t.uuid)]),
                    ],
                ));
            }
        }

        for s in &self.symbols {
            if !s.dirty {
                if let Some(raw) = &s.raw_sexpr {
                    items.push(raw.clone());
                    continue;
                }
            }
            let mut ch = vec![
                SExpr::tagged("lib_id", vec![SExpr::quoted(&s.lib_id)]),
                SExpr::tagged(
                    "at",
                    vec![SExpr::num(s.at.x), SExpr::num(s.at.y), SExpr::num(s.rotation_deg)],
                ),
            ];
            if s.mirror_x {
                ch.push(SExpr::tagged("mirror", vec![SExpr::atom("x")]));
            } else if s.mirror_y {
                ch.push(SExpr::tagged("mirror", vec![SExpr::atom("y")]));
            }
            ch.push(SExpr::tagged("unit", vec![SExpr::atom(s.unit.to_string())]));
            if s.body_style > 1 {
                ch.push(SExpr::tagged("body_style", vec![SExpr::atom(s.body_style.to_string())]));
            }
            if s.local_power {
                ch.push(SExpr::tagged("local_power", vec![SExpr::atom("yes")]));
            }
            ch.push(SExpr::tagged(
                "exclude_from_sim",
                vec![SExpr::atom(if s.exclude_from_sim { "yes" } else { "no" })],
            ));
            ch.push(SExpr::tagged("in_bom", vec![SExpr::atom(if s.in_bom { "yes" } else { "no" })]));
            ch.push(SExpr::tagged(
                "on_board",
                vec![SExpr::atom(if s.on_board { "yes" } else { "no" })],
            ));
            ch.push(SExpr::tagged("dnp", vec![SExpr::atom(if s.dnp { "yes" } else { "no" })]));
            ch.push(SExpr::tagged("uuid", vec![SExpr::quoted(&s.uuid)]));
            for p in &s.properties {
                let mut eff = vec![SExpr::tagged(
                    "font",
                    vec![SExpr::tagged("size", vec![SExpr::num(p.size), SExpr::num(p.size)])],
                )];
                if p.hidden {
                    eff.push(SExpr::tagged("hide", vec![SExpr::atom("yes")]));
                }
                ch.push(SExpr::tagged(
                    "property",
                    vec![
                        SExpr::quoted(&p.key),
                        SExpr::quoted(&p.value),
                        SExpr::tagged(
                            "at",
                            vec![SExpr::num(p.at.x), SExpr::num(p.at.y), SExpr::num(p.angle_deg)],
                        ),
                        SExpr::tagged("effects", eff),
                    ],
                ));
            }
            items.push(SExpr::tagged("symbol", ch));
        }

        for sh in &self.sheets {
            if !sh.dirty {
                if let Some(raw) = &sh.raw_sexpr {
                    items.push(raw.clone());
                    continue;
                }
            }
            let mut ch = vec![
                SExpr::tagged("at", vec![SExpr::num(sh.at.x), SExpr::num(sh.at.y)]),
                SExpr::tagged("size", vec![SExpr::num(sh.size.x), SExpr::num(sh.size.y)]),
                SExpr::tagged("uuid", vec![SExpr::quoted(&sh.uuid)]),
                SExpr::tagged(
                    "property",
                    vec![
                        SExpr::quoted("Sheetname"),
                        SExpr::quoted(&sh.name),
                        SExpr::tagged("at", vec![SExpr::num(sh.at.x), SExpr::num(sh.at.y - 1.0), SExpr::num(0.0)]),
                    ],
                ),
                SExpr::tagged(
                    "property",
                    vec![
                        SExpr::quoted("Sheetfile"),
                        SExpr::quoted(&sh.file),
                        SExpr::tagged("at", vec![SExpr::num(sh.at.x), SExpr::num(sh.at.y + sh.size.y + 1.5), SExpr::num(0.0)]),
                    ],
                ),
            ];
            for p in &sh.pins {
                ch.push(SExpr::tagged(
                    "pin",
                    vec![
                        SExpr::quoted(&p.name),
                        SExpr::atom(&p.dir),
                        SExpr::tagged("at", vec![SExpr::num(p.at.x), SExpr::num(p.at.y), SExpr::num(p.angle_deg)]),
                        SExpr::tagged("uuid", vec![SExpr::quoted(&p.uuid)]),
                    ],
                ));
            }
            items.push(SExpr::tagged("sheet", ch));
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

        items.extend(self.passthrough_nodes.iter().cloned());
        SExpr::tagged("kicad_sch", items).to_pretty_string()
    }

    pub fn bounds(&self) -> BBox {
        let mut bb = BBox::EMPTY;
        for w in &self.wires {
            bb.include(w.start);
            bb.include(w.end);
        }
        for s in &self.symbols {
            bb.include(s.at);
            if let Some(ls) = self.resolve_lib_symbol(&s.lib_id) {
                let lbb = ls.local_bbox(s.unit, s.body_style);
                bb.include(s.pin_sheet_pos(lbb.min));
                bb.include(s.pin_sheet_pos(lbb.max));
            }
        }
        for sh in &self.sheets {
            bb.include(sh.at);
            bb.include(sh.at + sh.size);
        }
        for l in &self.labels {
            bb.include(l.at);
        }
        if !bb.is_valid() {
            BBox::from_points(V2::new(0.0, 0.0), V2::new(297.0, 210.0))
        } else {
            bb
        }
    }

    pub fn resolve_lib_symbol(&self, lib_id: &str) -> Option<&LibSymbol> {
        if let Some(s) = self.lib_symbols.get(lib_id) {
            return Some(s);
        }
        let short = lib_id.split(':').next_back().unwrap_or(lib_id);
        self.lib_symbols
            .values()
            .find(|s| s.id.split(':').next_back() == Some(short))
    }

    /// KiCad 10 Automatic Hop-Over Crossing Computation:
    /// Finds wire crossings that do NOT have an explicit junction dot, returning `(wire_index, crossing_point)`
    /// on the later/horizontal wire so the renderer draws a clean hop-over arc.
    pub fn compute_wire_hop_overs(&self) -> Vec<(usize, V2)> {
        let mut hops = Vec::new();
        for i in 0..self.wires.len() {
            for j in (i + 1)..self.wires.len() {
                let a = &self.wires[i];
                let b = &self.wires[j];
                if a.is_bus || b.is_bus {
                    continue;
                }
                if let Some(pt) = segments_properly_cross(a.start, a.end, b.start, b.end) {
                    let has_junc = self.junctions.iter().any(|jn| jn.at.dist(pt) < 0.25);
                    if !has_junc {
                        let a_horiz = (a.end.x - a.start.x).abs() >= (a.end.y - a.start.y).abs();
                        let target_idx = if a_horiz { i } else { j };
                        hops.push((target_idx, pt));
                    }
                }
            }
        }
        hops
    }

    /// Extracts full electrical netlist across root schematic and hierarchical sub-sheets,
    /// honoring KiCad 10 Local Power Symbols and Jumpered Pins.
    pub fn extract_netlist(&self) -> Vec<SchematicNet> {
        let mut all_nets: BTreeMap<String, SchematicNet> = BTreeMap::new();
        self.extract_sheet_nets("/", &mut all_nets);
        all_nets.into_values().collect()
    }

    fn extract_sheet_nets(&self, sheet_prefix: &str, out: &mut BTreeMap<String, SchematicNet>) {
        let tol = 0.05;
        let mut pts: Vec<V2> = Vec::new();
        let find_or_add_pt = |p: V2, pts: &mut Vec<V2>| -> usize {
            if let Some(idx) = pts.iter().position(|q| q.dist(p) <= tol) {
                idx
            } else {
                pts.push(p);
                pts.len() - 1
            }
        };

        for w in &self.wires {
            if !w.is_bus {
                find_or_add_pt(w.start, &mut pts);
                find_or_add_pt(w.end, &mut pts);
            }
        }
        for j in &self.junctions {
            find_or_add_pt(j.at, &mut pts);
        }
        for l in &self.labels {
            find_or_add_pt(l.at, &mut pts);
        }

        let mut sym_pins: Vec<(usize, SchematicNetPin, Option<(String, bool)>)> = Vec::new();
        for sym in &self.symbols {
            if let Some(ls) = self.resolve_lib_symbol(&sym.lib_id) {
                let is_pwr = ls.is_power || sym.reference().starts_with("#PWR");
                let is_local_pwr = sym.local_power || ls.is_local_power;
                let mut jumper_buckets: HashMap<u32, Vec<usize>> = HashMap::new();

                for pin in ls.pins_for_unit(sym.unit, sym.body_style) {
                    let pos = sym.pin_sheet_pos(pin.at);
                    let pidx = find_or_add_pt(pos, &mut pts);
                    if let Some(jg) = pin.jumper_group {
                        jumper_buckets.entry(jg).or_default().push(pidx);
                    }
                    let power_rail = if is_pwr {
                        Some((sym.value().to_string(), is_local_pwr))
                    } else {
                        None
                    };
                    sym_pins.push((
                        pidx,
                        SchematicNetPin {
                            sheet_name: sheet_prefix.to_string(),
                            reference: sym.reference().to_string(),
                            pin_number: pin.number.clone(),
                            pin_name: pin.name.clone(),
                            elec_type: pin.elec_type,
                            pos,
                        },
                        power_rail,
                    ));
                }
            }
        }

        let n = pts.len();
        let mut parent: Vec<usize> = (0..n).collect();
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

        for w in &self.wires {
            if w.is_bus {
                continue;
            }
            let ia = find_or_add_pt(w.start, &mut pts);
            let ib = find_or_add_pt(w.end, &mut pts);
            union(ia, ib, &mut parent);

            // Connect junctions, labels, or T-endpoints lying on this wire segment
            for (idx, &pt) in pts.iter().enumerate() {
                if idx != ia && idx != ib && point_on_segment(pt, w.start, w.end, tol) {
                    let is_valid_tap = self.junctions.iter().any(|j| j.at.dist(pt) <= tol)
                        || self.labels.iter().any(|l| l.at.dist(pt) <= tol)
                        || self
                            .wires
                            .iter()
                            .any(|ow| !ow.is_bus && (ow.start.dist(pt) <= tol || ow.end.dist(pt) <= tol));
                    if is_valid_tap {
                        union(ia, idx, &mut parent);
                    }
                }
            }
        }

        // Apply KiCad 10 internal jumpered pins
        for sym in &self.symbols {
            if let Some(ls) = self.resolve_lib_symbol(&sym.lib_id) {
                let mut groups: HashMap<u32, Vec<usize>> = HashMap::new();
                for pin in ls.pins_for_unit(sym.unit, sym.body_style) {
                    if let Some(g) = pin.jumper_group {
                        let pos = sym.pin_sheet_pos(pin.at);
                        if let Some(idx) = pts.iter().position(|q| q.dist(pos) <= tol) {
                            groups.entry(g).or_default().push(idx);
                        }
                    }
                }
                for indices in groups.values() {
                    for w in indices.windows(2) {
                        union(w[0], w[1], &mut parent);
                    }
                }
            }
        }

        let mut cluster_names: HashMap<usize, (String, bool)> = HashMap::new();
        for l in &self.labels {
            if let Some(idx) = pts.iter().position(|q| q.dist(l.at) <= tol) {
                let root = find(&mut parent, idx);
                let name = match l.kind {
                    LabelKind::Global => l.text.clone(),
                    LabelKind::Local | LabelKind::Hierarchical => {
                        if sheet_prefix == "/" {
                            format!("/{}", l.text)
                        } else {
                            format!("{}/{}", sheet_prefix.trim_end_matches('/'), l.text)
                        }
                    }
                };
                cluster_names.insert(root, (name, false));
            }
        }

        for (pidx, _, power_rail) in &sym_pins {
            if let Some((rail_name, is_local)) = power_rail {
                let root = find(&mut parent, *pidx);
                let net_name = if *is_local {
                    format!(
                        "{}{}__local",
                        sheet_prefix,
                        rail_name
                    )
                } else {
                    rail_name.clone()
                };
                cluster_names.entry(root).or_insert((net_name, *is_local));
            }
        }

        let mut cluster_pins: BTreeMap<usize, Vec<SchematicNetPin>> = BTreeMap::new();
        for (pidx, pin, power_rail) in sym_pins {
            if power_rail.is_some() {
                continue;
            }
            let root = find(&mut parent, pidx);
            cluster_pins.entry(root).or_default().push(pin);
        }

        for (root, pins) in cluster_pins {
            let (net_name, is_local_power) = cluster_names.get(&root).cloned().unwrap_or_else(|| {
                if pins.len() == 1 {
                    let p = &pins[0];
                    (format!("unconnected-({}-Pad{})", p.reference, p.pin_number), false)
                } else {
                    let p = &pins[0];
                    (format!("Net-({}-Pad{})", p.reference, p.pin_number), false)
                }
            });
            let entry = out.entry(net_name.clone()).or_insert_with(|| SchematicNet {
                name: net_name,
                is_local_power,
                pins: Vec::new(),
            });
            entry.pins.extend(pins);
        }

        for sh in &self.sheets {
            if let Some(sub) = &sh.sub_sheet {
                let sub_prefix = if sheet_prefix == "/" {
                    format!("/{}", sh.name)
                } else {
                    format!("{}/{}", sheet_prefix, sh.name)
                };
                sub.extract_sheet_nets(&sub_prefix, out);
            }
        }
    }

    pub fn annotate_unnumbered(&mut self) -> usize {
        let mut used: BTreeSet<String> = BTreeSet::new();
        for s in &self.symbols {
            let r = s.reference();
            if !r.contains('?') {
                used.insert(r.to_string());
            }
        }
        let mut count = 0;
        for s in &mut self.symbols {
            let r = s.reference().to_string();
            if let Some(prefix) = r.strip_suffix('?') {
                let mut n = 1u32;
                loop {
                    let cand = format!("{}{}", prefix, n);
                    if !used.contains(&cand) {
                        used.insert(cand.clone());
                        s.set_prop("Reference", cand);
                        count += 1;
                        break;
                    }
                    n += 1;
                }
            }
        }
        if count > 0 {
            self.dirty = true;
        }
        count
    }

    /// Collects all symbols across root and hierarchical sub-sheets (excluding #PWR/#FLG).
    pub fn all_component_symbols(&self) -> Vec<&SchSymbol> {
        let mut list = Vec::new();
        self.collect_syms(&mut list);
        list
    }

    fn collect_syms<'a>(&'a self, out: &mut Vec<&'a SchSymbol>) {
        for s in &self.symbols {
            if !s.reference().starts_with('#') {
                out.push(s);
            }
        }
        for sh in &self.sheets {
            if let Some(sub) = &sh.sub_sheet {
                sub.collect_syms(out);
            }
        }
    }
}

fn extract_font_size(node: &SExpr) -> Option<f64> {
    node.child_named("effects")?
        .child_named("font")?
        .child_xy("size")
        .map(|(w, _)| w)
}

fn parse_placed_symbol(node: &SExpr) -> Option<SchSymbol> {
    let lib_id = node.child_str("lib_id")?.to_string();
    let (x, y, rot) = node.child_xya("at").unwrap_or((0.0, 0.0, 0.0));
    let mirror = node.child_str("mirror");
    let mirror_x = mirror == Some("x");
    let mirror_y = mirror == Some("y");
    let unit = node
        .child_named("unit")
        .and_then(|u| u.i64_at(1))
        .unwrap_or(1) as u32;
    let body_style = node
        .child_named("body_style")
        .or_else(|| node.child_named("convert"))
        .and_then(|b| b.i64_at(1))
        .unwrap_or(1) as u32;
    let in_bom = node.child_str("in_bom").map_or(true, |v| v == "yes");
    let on_board = node.child_str("on_board").map_or(true, |v| v == "yes");
    let dnp = node.child_str("dnp").is_some_and(|v| v == "yes");
    let exclude_from_sim = node.child_str("exclude_from_sim").is_some_and(|v| v == "yes");
    let local_power = node.flag_enabled("local_power");
    let uuid = node
        .child_str("uuid")
        .map(|s| s.to_string())
        .unwrap_or_else(|| Uuid::new_v4().to_string());

    let mut properties = Vec::new();
    for p in node.children_named("property") {
        if let (Some(k), Some(v)) = (p.str_at(1), p.str_at(2)) {
            let (px, py, pa) = p.child_xya("at").unwrap_or((x, y, 0.0));
            let size = extract_font_size(p).unwrap_or(1.27);
            let hidden = p
                .child_named("effects")
                .is_some_and(|e| e.flag_enabled("hide"))
                || p.flag_enabled("hide");
            properties.push(SchProperty {
                key: k.to_string(),
                value: v.to_string(),
                at: V2::new(px, py),
                angle_deg: pa,
                size,
                hidden,
            });
        }
    }

    // Handle KiCad 9/10 `(instances (project "..." (path "..." (reference "U3") (unit 1))))`
    if let Some(inst) = node.child_named("instances") {
        for proj in inst.children_named("project") {
            for pnode in proj.children_named("path") {
                if let Some(inst_ref) = pnode.child_str("reference") {
                    if let Some(rp) = properties.iter_mut().find(|pr| pr.key == "Reference") {
                        rp.value = inst_ref.to_string();
                    }
                    break;
                }
            }
        }
    }

    Some(SchSymbol {
        uuid,
        lib_id,
        at: V2::new(x, y),
        rotation_deg: rot,
        mirror_x,
        mirror_y,
        unit,
        body_style,
        in_bom,
        on_board,
        dnp,
        exclude_from_sim,
        local_power,
        properties,
        raw_sexpr: Some(node.clone()),
        dirty: false,
    })
}

fn parse_sheet_instance(node: &SExpr, base_dir: Option<&Path>) -> Option<SchSheetInstance> {
    let (x, y) = node.child_xy("at")?;
    let (w, h) = node.child_xy("size").unwrap_or((30.0, 20.0));
    let uuid = node
        .child_str("uuid")
        .map(|s| s.to_string())
        .unwrap_or_else(|| Uuid::new_v4().to_string());
    let mut name = String::from("Subsheet");
    let mut file = String::new();
    for p in node.children_named("property") {
        match p.str_at(1) {
            Some("Sheetname" | "Sheet name") => {
                name = p.str_at(2).unwrap_or("Subsheet").to_string();
            }
            Some("Sheetfile" | "Sheet file") => {
                file = p.str_at(2).unwrap_or("").to_string();
            }
            _ => {}
        }
    }
    let mut pins = Vec::new();
    for pn in node.children_named("pin") {
        let pname = pn.str_at(1).unwrap_or("").to_string();
        let dir = pn.str_at(2).unwrap_or("bidirectional").to_string();
        let (px, py, pa) = pn.child_xya("at").unwrap_or((x, y, 0.0));
        let puuid = pn
            .child_str("uuid")
            .map(|s| s.to_string())
            .unwrap_or_else(|| Uuid::new_v4().to_string());
        pins.push(SchSheetPin {
            uuid: puuid,
            name: pname,
            dir,
            at: V2::new(px, py),
            angle_deg: pa,
        });
    }
    let sub_sheet = base_dir.and_then(|dir| {
        if file.is_empty() {
            return None;
        }
        let sub_path = dir.join(&file);
        if sub_path.exists() {
            Schematic::load(&sub_path).ok().map(Box::new)
        } else {
            None
        }
    });

    Some(SchSheetInstance {
        uuid,
        name,
        file,
        at: V2::new(x, y),
        size: V2::new(w, h),
        pins,
        sub_sheet,
        raw_sexpr: Some(node.clone()),
        dirty: false,
    })
}
