use crate::geom::{BBox, V2};
use crate::sexpr::{self, SExpr};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PinElectricalType {
    Input,
    Output,
    Bidirectional,
    TriState,
    Passive,
    Free,
    Unspecified,
    PowerIn,
    PowerOut,
    OpenCollector,
    OpenEmitter,
    NoConnect,
}

impl PinElectricalType {
    pub fn from_kicad(s: &str) -> Self {
        match s {
            "input" => Self::Input,
            "output" => Self::Output,
            "bidirectional" => Self::Bidirectional,
            "tri_state" => Self::TriState,
            "passive" => Self::Passive,
            "free" => Self::Free,
            "power_in" => Self::PowerIn,
            "power_out" => Self::PowerOut,
            "open_collector" => Self::OpenCollector,
            "open_emitter" => Self::OpenEmitter,
            "no_connect" => Self::NoConnect,
            _ => Self::Unspecified,
        }
    }

    pub fn as_kicad(self) -> &'static str {
        match self {
            Self::Input => "input",
            Self::Output => "output",
            Self::Bidirectional => "bidirectional",
            Self::TriState => "tri_state",
            Self::Passive => "passive",
            Self::Free => "free",
            Self::Unspecified => "unspecified",
            Self::PowerIn => "power_in",
            Self::PowerOut => "power_out",
            Self::OpenCollector => "open_collector",
            Self::OpenEmitter => "open_emitter",
            Self::NoConnect => "no_connect",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FillType {
    None,
    Outline,
    Background,
}

impl FillType {
    pub fn from_sexpr(node: Option<&SExpr>) -> Self {
        match node.and_then(|n| n.child_str("type")) {
            Some("outline") => Self::Outline,
            Some("background" | "color") => Self::Background,
            _ => Self::None,
        }
    }

    pub fn to_sexpr(self) -> SExpr {
        let s = match self {
            Self::None => "none",
            Self::Outline => "outline",
            Self::Background => "background",
        };
        SExpr::tagged("fill", vec![SExpr::tagged("type", vec![SExpr::atom(s)])])
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SymbolPin {
    pub number: String,
    pub name: String,
    pub elec_type: PinElectricalType,
    pub shape: String,
    pub at: V2,
    pub angle_deg: f64,
    pub length: f64,
    pub unit: u32,
    pub body_style: u32,
    pub hidden: bool,
    /// KiCad 10 jumpered internal pin group ID (pins sharing group > 0 are internally shorted).
    pub jumper_group: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum SymbolGraphic {
    Rectangle {
        start: V2,
        end: V2,
        stroke_width: f64,
        fill: FillType,
        unit: u32,
        body_style: u32,
    },
    Polyline {
        pts: Vec<V2>,
        stroke_width: f64,
        fill: FillType,
        unit: u32,
        body_style: u32,
    },
    Circle {
        center: V2,
        radius: f64,
        stroke_width: f64,
        fill: FillType,
        unit: u32,
        body_style: u32,
    },
    Arc {
        start: V2,
        mid: V2,
        end: V2,
        stroke_width: f64,
        fill: FillType,
        unit: u32,
        body_style: u32,
    },
    Text {
        text: String,
        at: V2,
        angle_deg: f64,
        size: f64,
        unit: u32,
        body_style: u32,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibSymbol {
    pub id: String,
    pub extends: Option<String>,
    pub is_power: bool,
    /// KiCad 10 local power symbol option: keeps power rail local to the current sheet.
    pub is_local_power: bool,
    pub pin_names_offset: f64,
    pub hide_pin_names: bool,
    pub hide_pin_numbers: bool,
    pub in_bom: bool,
    pub on_board: bool,
    pub properties: BTreeMap<String, String>,
    pub pins: Vec<SymbolPin>,
    pub graphics: Vec<SymbolGraphic>,
    /// KiCad 10 jumpered pin sets: e.g. [["1", "2"], ["3", "4"]]
    pub jumpered_pin_sets: Vec<Vec<String>>,
    pub raw_sexpr: Option<SExpr>,
    pub dirty: bool,
}

impl Default for LibSymbol {
    fn default() -> Self {
        Self {
            id: "Device:R".to_string(),
            extends: None,
            is_power: false,
            is_local_power: false,
            pin_names_offset: 0.508,
            hide_pin_names: false,
            hide_pin_numbers: false,
            in_bom: true,
            on_board: true,
            properties: BTreeMap::new(),
            pins: Vec::new(),
            graphics: Vec::new(),
            jumpered_pin_sets: Vec::new(),
            raw_sexpr: None,
            dirty: false,
        }
    }
}

impl LibSymbol {
    pub fn from_sexpr(node: &SExpr) -> Option<Self> {
        if node.tag() != Some("symbol") {
            return None;
        }
        let id = node.str_at(1)?.to_string();
        let extends = node.child_str("extends").map(|s| s.to_string());
        let is_power = node.child_named("power").is_some();
        let is_local_power = node
            .child_named("power")
            .is_some_and(|p| p.has_bare_atom("local") || p.flag_enabled("local"));
        let hide_pin_numbers = node
            .child_named("pin_numbers")
            .is_some_and(|p| p.flag_enabled("hide"));
        let (pin_names_offset, hide_pin_names) = if let Some(pn) = node.child_named("pin_names") {
            (
                pn.child_f64("offset").unwrap_or(0.508),
                pn.flag_enabled("hide"),
            )
        } else {
            (0.508, false)
        };
        let in_bom = node
            .child_str("in_bom")
            .map_or(true, |v| v == "yes" || v == "true");
        let on_board = node
            .child_str("on_board")
            .map_or(true, |v| v == "yes" || v == "true");

        let mut properties = BTreeMap::new();
        for prop in node.children_named("property") {
            if let (Some(k), Some(v)) = (prop.str_at(1), prop.str_at(2)) {
                properties.insert(k.to_string(), v.to_string());
            }
        }

        let mut jumpered_pin_sets: Vec<Vec<String>> = Vec::new();
        if let Some(jp) = node.child_named("jumpered_pins").or_else(|| node.child_named("pin_jumpers")) {
            for grp in jp.as_list().unwrap_or(&[]).iter().skip(1) {
                let set: Vec<String> = grp
                    .as_list()
                    .unwrap_or(&[])
                    .iter()
                    .filter_map(|a| a.as_str().map(|s| s.to_string()))
                    .filter(|s| s != "group" && s != "jumper")
                    .collect();
                if set.len() >= 2 {
                    jumpered_pin_sets.push(set);
                }
            }
        }

        let mut pins = Vec::new();
        let mut graphics = Vec::new();

        parse_symbol_elements(node, 0, 0, &mut pins, &mut graphics);
        for sub in node.children_named("symbol") {
            let sub_name = sub.str_at(1).unwrap_or("");
            let (unit, style) = parse_unit_and_style(sub_name);
            parse_symbol_elements(sub, unit, style, &mut pins, &mut graphics);
        }

        for (gidx, set) in jumpered_pin_sets.iter().enumerate() {
            for p in &mut pins {
                if set.contains(&p.number) {
                    p.jumper_group = Some((gidx + 1) as u32);
                }
            }
        }

        Some(Self {
            id,
            extends,
            is_power,
            is_local_power,
            pin_names_offset,
            hide_pin_names,
            hide_pin_numbers,
            in_bom,
            on_board,
            properties,
            pins,
            graphics,
            jumpered_pin_sets,
            raw_sexpr: Some(node.clone()),
            dirty: false,
        })
    }

    pub fn unit_count(&self) -> u32 {
        let max_p = self.pins.iter().map(|p| p.unit).max().unwrap_or(1);
        max_p.max(1)
    }

    pub fn has_alternate_body_style(&self) -> bool {
        self.pins.iter().any(|p| p.body_style >= 2)
            || self.graphics.iter().any(|g| match g {
                SymbolGraphic::Rectangle { body_style, .. }
                | SymbolGraphic::Polyline { body_style, .. }
                | SymbolGraphic::Circle { body_style, .. }
                | SymbolGraphic::Arc { body_style, .. }
                | SymbolGraphic::Text { body_style, .. } => *body_style >= 2,
            })
    }

    pub fn pins_for_unit(&self, unit: u32, body_style: u32) -> impl Iterator<Item = &SymbolPin> {
        let style = body_style.max(1);
        self.pins.iter().filter(move |p| {
            (p.unit == 0 || p.unit == unit) && (p.body_style == 0 || p.body_style == style)
        })
    }

    pub fn graphics_for_unit(&self, unit: u32, body_style: u32) -> impl Iterator<Item = &SymbolGraphic> {
        let style = body_style.max(1);
        self.graphics.iter().filter(move |g| {
            let (gu, gs) = match g {
                SymbolGraphic::Rectangle { unit, body_style, .. }
                | SymbolGraphic::Polyline { unit, body_style, .. }
                | SymbolGraphic::Circle { unit, body_style, .. }
                | SymbolGraphic::Arc { unit, body_style, .. }
                | SymbolGraphic::Text { unit, body_style, .. } => (*unit, *body_style),
            };
            (gu == 0 || gu == unit) && (gs == 0 || gs == style)
        })
    }

    pub fn local_bbox(&self, unit: u32, body_style: u32) -> BBox {
        let mut bb = BBox::EMPTY;
        for g in self.graphics_for_unit(unit, body_style) {
            match g {
                SymbolGraphic::Rectangle { start, end, .. } => {
                    bb.include(*start);
                    bb.include(*end);
                }
                SymbolGraphic::Polyline { pts, .. } => {
                    for p in pts {
                        bb.include(*p);
                    }
                }
                SymbolGraphic::Circle { center, radius, .. } => {
                    bb.include(V2::new(center.x - *radius, center.y - *radius));
                    bb.include(V2::new(center.x + *radius, center.y + *radius));
                }
                SymbolGraphic::Arc { start, mid, end, .. } => {
                    bb.include(*start);
                    bb.include(*mid);
                    bb.include(*end);
                }
                SymbolGraphic::Text { at, .. } => bb.include(*at),
            }
        }
        for p in self.pins_for_unit(unit, body_style) {
            bb.include(p.at);
        }
        if !bb.is_valid() {
            BBox::from_points(V2::new(-2.54, -2.54), V2::new(2.54, 2.54))
        } else {
            bb
        }
    }

    /// KiCad 10 CSV Pin Table Export
    pub fn export_pins_csv(&self) -> String {
        let mut out = String::from("Number,Name,ElectricalType,Shape,X_mm,Y_mm,Angle_deg,Length_mm,Unit,BodyStyle,Hidden,JumperGroup\n");
        for p in &self.pins {
            out.push_str(&format!(
                "{},{},{},{},{:.4},{:.4},{:.1},{:.4},{},{},{},{}\n",
                csv_escape(&p.number),
                csv_escape(&p.name),
                p.elec_type.as_kicad(),
                p.shape,
                p.at.x,
                p.at.y,
                p.angle_deg,
                p.length,
                p.unit,
                p.body_style,
                p.hidden,
                p.jumper_group.map_or(String::new(), |g| g.to_string())
            ));
        }
        out
    }

    /// KiCad 10 CSV Pin Table Import
    pub fn import_pins_csv(&mut self, csv_text: &str) -> Result<usize, String> {
        let mut imported = Vec::new();
        for (line_no, raw_line) in csv_text.lines().enumerate() {
            let line = raw_line.trim();
            if line.is_empty() || (line_no == 0 && line.to_ascii_lowercase().starts_with("number,")) {
                continue;
            }
            let cols = split_csv_row(line);
            if cols.len() < 7 {
                return Err(format!("CSV line {} has fewer than 7 columns", line_no + 1));
            }
            let x = cols[4].parse::<f64>().unwrap_or(0.0);
            let y = cols[5].parse::<f64>().unwrap_or(0.0);
            let angle = cols[6].parse::<f64>().unwrap_or(0.0);
            let length = cols.get(7).and_then(|s| s.parse::<f64>().ok()).unwrap_or(2.54);
            let unit = cols.get(8).and_then(|s| s.parse::<u32>().ok()).unwrap_or(1);
            let body_style = cols.get(9).and_then(|s| s.parse::<u32>().ok()).unwrap_or(1);
            let hidden = cols.get(10).is_some_and(|s| s == "true" || s == "yes" || s == "1");
            let jumper_group = cols.get(11).and_then(|s| s.parse::<u32>().ok()).filter(|&g| g > 0);

            imported.push(SymbolPin {
                number: cols[0].clone(),
                name: cols[1].clone(),
                elec_type: PinElectricalType::from_kicad(&cols[2]),
                shape: if cols[3].is_empty() { "line".to_string() } else { cols[3].clone() },
                at: V2::new(x, y),
                angle_deg: angle,
                length,
                unit,
                body_style,
                hidden,
                jumper_group,
            });
        }
        let count = imported.len();
        self.pins = imported;
        self.rebuild_jumper_sets_from_pins();
        self.dirty = true;
        self.raw_sexpr = None;
        Ok(count)
    }

    pub fn rebuild_jumper_sets_from_pins(&mut self) {
        let mut groups: BTreeMap<u32, Vec<String>> = BTreeMap::new();
        for p in &self.pins {
            if let Some(g) = p.jumper_group {
                if g > 0 {
                    groups.entry(g).or_default().push(p.number.clone());
                }
            }
        }
        self.jumpered_pin_sets = groups
            .into_values()
            .filter(|v| v.len() >= 2)
            .collect();
    }

    pub fn to_sexpr(&self) -> SExpr {
        if !self.dirty {
            if let Some(raw) = &self.raw_sexpr {
                return raw.clone();
            }
        }
        let mut items = vec![SExpr::quoted(&self.id)];
        if self.is_power {
            let mut p_args = Vec::new();
            if self.is_local_power {
                p_args.push(SExpr::atom("local"));
            }
            items.push(SExpr::tagged("power", p_args));
        }
        if self.hide_pin_numbers {
            items.push(SExpr::tagged("pin_numbers", vec![SExpr::tagged("hide", vec![SExpr::atom("yes")])]));
        }
        let mut pn = vec![SExpr::tagged("offset", vec![SExpr::num(self.pin_names_offset)])];
        if self.hide_pin_names {
            pn.push(SExpr::tagged("hide", vec![SExpr::atom("yes")]));
        }
        items.push(SExpr::tagged("pin_names", pn));
        items.push(SExpr::tagged("in_bom", vec![SExpr::atom(if self.in_bom { "yes" } else { "no" })]));
        items.push(SExpr::tagged("on_board", vec![SExpr::atom(if self.on_board { "yes" } else { "no" })]));

        if !self.jumpered_pin_sets.is_empty() {
            let groups = self
                .jumpered_pin_sets
                .iter()
                .map(|set| {
                    SExpr::tagged(
                        "group",
                        set.iter().map(|p| SExpr::quoted(p)).collect(),
                    )
                })
                .collect();
            items.push(SExpr::tagged("jumpered_pins", groups));
        }

        for (k, v) in &self.properties {
            items.push(SExpr::tagged(
                "property",
                vec![
                    SExpr::quoted(k),
                    SExpr::quoted(v),
                    SExpr::tagged("at", vec![SExpr::num(0.0), SExpr::num(0.0), SExpr::num(0.0)]),
                    SExpr::tagged(
                        "effects",
                        vec![SExpr::tagged(
                            "font",
                            vec![SExpr::tagged("size", vec![SExpr::num(1.27), SExpr::num(1.27)])],
                        )],
                    ),
                ],
            ));
        }

        let short_name = self.id.split(':').next_back().unwrap_or(&self.id);
        let mut sub_gfx = Vec::new();
        for g in &self.graphics {
            match g {
                SymbolGraphic::Rectangle { start, end, stroke_width, fill, .. } => {
                    sub_gfx.push(SExpr::tagged(
                        "rectangle",
                        vec![
                            SExpr::tagged("start", vec![SExpr::num(start.x), SExpr::num(start.y)]),
                            SExpr::tagged("end", vec![SExpr::num(end.x), SExpr::num(end.y)]),
                            SExpr::tagged("stroke", vec![SExpr::tagged("width", vec![SExpr::num(*stroke_width)]), SExpr::tagged("type", vec![SExpr::atom("default")])]),
                            fill.to_sexpr(),
                        ],
                    ));
                }
                SymbolGraphic::Polyline { pts, stroke_width, fill, .. } => {
                    let xy = pts
                        .iter()
                        .map(|p| SExpr::tagged("xy", vec![SExpr::num(p.x), SExpr::num(p.y)]))
                        .collect();
                    sub_gfx.push(SExpr::tagged(
                        "polyline",
                        vec![
                            SExpr::tagged("pts", xy),
                            SExpr::tagged("stroke", vec![SExpr::tagged("width", vec![SExpr::num(*stroke_width)]), SExpr::tagged("type", vec![SExpr::atom("default")])]),
                            fill.to_sexpr(),
                        ],
                    ));
                }
                SymbolGraphic::Circle { center, radius, stroke_width, fill, .. } => {
                    sub_gfx.push(SExpr::tagged(
                        "circle",
                        vec![
                            SExpr::tagged("center", vec![SExpr::num(center.x), SExpr::num(center.y)]),
                            SExpr::tagged("radius", vec![SExpr::num(*radius)]),
                            SExpr::tagged("stroke", vec![SExpr::tagged("width", vec![SExpr::num(*stroke_width)]), SExpr::tagged("type", vec![SExpr::atom("default")])]),
                            fill.to_sexpr(),
                        ],
                    ));
                }
                SymbolGraphic::Arc { start, mid, end, stroke_width, fill, .. } => {
                    sub_gfx.push(SExpr::tagged(
                        "arc",
                        vec![
                            SExpr::tagged("start", vec![SExpr::num(start.x), SExpr::num(start.y)]),
                            SExpr::tagged("mid", vec![SExpr::num(mid.x), SExpr::num(mid.y)]),
                            SExpr::tagged("end", vec![SExpr::num(end.x), SExpr::num(end.y)]),
                            SExpr::tagged("stroke", vec![SExpr::tagged("width", vec![SExpr::num(*stroke_width)]), SExpr::tagged("type", vec![SExpr::atom("default")])]),
                            fill.to_sexpr(),
                        ],
                    ));
                }
                SymbolGraphic::Text { text, at, angle_deg, size, .. } => {
                    sub_gfx.push(SExpr::tagged(
                        "text",
                        vec![
                            SExpr::quoted(text),
                            SExpr::tagged("at", vec![SExpr::num(at.x), SExpr::num(at.y), SExpr::num(*angle_deg)]),
                            SExpr::tagged("effects", vec![SExpr::tagged("font", vec![SExpr::tagged("size", vec![SExpr::num(*size), SExpr::num(*size)])])]),
                        ],
                    ));
                }
            }
        }
        if !sub_gfx.is_empty() {
            let mut g_items = vec![SExpr::quoted(format!("{}_0_1", short_name))];
            g_items.extend(sub_gfx);
            items.push(SExpr::tagged("symbol", g_items));
        }

        if !self.pins.is_empty() {
            let mut p_items = vec![SExpr::quoted(format!("{}_1_1", short_name))];
            for p in &self.pins {
                let mut pin_children = vec![
                    SExpr::atom(p.elec_type.as_kicad()),
                    SExpr::atom(&p.shape),
                    SExpr::tagged("at", vec![SExpr::num(p.at.x), SExpr::num(p.at.y), SExpr::num(p.angle_deg)]),
                    SExpr::tagged("length", vec![SExpr::num(p.length)]),
                    SExpr::tagged(
                        "name",
                        vec![
                            SExpr::quoted(&p.name),
                            SExpr::tagged("effects", vec![SExpr::tagged("font", vec![SExpr::tagged("size", vec![SExpr::num(1.27), SExpr::num(1.27)])])]),
                        ],
                    ),
                    SExpr::tagged(
                        "number",
                        vec![
                            SExpr::quoted(&p.number),
                            SExpr::tagged("effects", vec![SExpr::tagged("font", vec![SExpr::tagged("size", vec![SExpr::num(1.27), SExpr::num(1.27)])])]),
                        ],
                    ),
                ];
                if p.hidden {
                    pin_children.push(SExpr::tagged("hide", vec![SExpr::atom("yes")]));
                }
                p_items.push(SExpr::tagged("pin", pin_children));
            }
            items.push(SExpr::tagged("symbol", p_items));
        }

        SExpr::tagged("symbol", items)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SymbolLibrary {
    pub version: u32,
    pub generator: String,
    pub symbols: Vec<LibSymbol>,
}

impl SymbolLibrary {
    pub fn parse(src: &str) -> Result<Self, String> {
        let root = sexpr::parse_lossless(src).map_err(|e| e.to_string())?;
        if root.tag() != Some("kicad_symbol_lib") {
            return Err("Expected (kicad_symbol_lib ...)".to_string());
        }
        let version = root
            .child_named("version")
            .and_then(|n| n.i64_at(1))
            .unwrap_or(20241209) as u32;
        let generator = root
            .child_str("generator")
            .unwrap_or("birunicad")
            .to_string();
        let mut symbols: Vec<LibSymbol> = root
            .children_named("symbol")
            .filter_map(LibSymbol::from_sexpr)
            .collect();
        resolve_extends(&mut symbols);
        Ok(Self {
            version,
            generator,
            symbols,
        })
    }

    pub fn to_sexpr_string(&self) -> String {
        let mut items = vec![
            SExpr::tagged("version", vec![SExpr::atom(self.version.to_string())]),
            SExpr::tagged("generator", vec![SExpr::quoted("birunicad")]),
            SExpr::tagged("generator_version", vec![SExpr::quoted("10.0")]),
        ];
        for s in &self.symbols {
            items.push(s.to_sexpr());
        }
        SExpr::tagged("kicad_symbol_lib", items).to_pretty_string()
    }
}

pub fn resolve_extends(symbols: &mut [LibSymbol]) {
    let by_short: BTreeMap<String, (Vec<SymbolPin>, Vec<SymbolGraphic>, bool)> = symbols
        .iter()
        .map(|s| {
            let short = s.id.split(':').next_back().unwrap_or(&s.id).to_string();
            (short, (s.pins.clone(), s.graphics.clone(), s.is_power))
        })
        .collect();
    for sym in symbols.iter_mut() {
        if let Some(parent) = sym.extends.clone() {
            let pshort = parent.split(':').next_back().unwrap_or(&parent);
            if let Some((ppins, pgfx, ppower)) = by_short.get(pshort) {
                if sym.pins.is_empty() {
                    sym.pins = ppins.clone();
                }
                if sym.graphics.is_empty() {
                    sym.graphics = pgfx.clone();
                }
                if *ppower {
                    sym.is_power = true;
                }
            }
        }
    }
}

fn parse_unit_and_style(sub_name: &str) -> (u32, u32) {
    let mut rsplit = sub_name.rsplitn(3, '_');
    let style = rsplit.next().and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
    let unit = rsplit.next().and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
    (unit, style)
}

fn parse_symbol_elements(
    node: &SExpr,
    unit: u32,
    body_style: u32,
    pins: &mut Vec<SymbolPin>,
    graphics: &mut Vec<SymbolGraphic>,
) {
    for item in node.as_list().unwrap_or(&[]).iter().skip(1) {
        match item.tag() {
            Some("pin") => {
                let elec = item.str_at(1).unwrap_or("unspecified");
                let shape = item.str_at(2).unwrap_or("line").to_string();
                let (x, y, a) = item.child_xya("at").unwrap_or((0.0, 0.0, 0.0));
                let length = item.child_f64("length").unwrap_or(2.54);
                let name = item.child_str("name").unwrap_or("").to_string();
                let number = item.child_str("number").unwrap_or("").to_string();
                let hidden = item.flag_enabled("hide");
                pins.push(SymbolPin {
                    number,
                    name,
                    elec_type: PinElectricalType::from_kicad(elec),
                    shape,
                    at: V2::new(x, y),
                    angle_deg: a,
                    length,
                    unit,
                    body_style,
                    hidden,
                    jumper_group: None,
                });
            }
            Some("rectangle") => {
                let (sx, sy) = item.child_xy("start").unwrap_or((0.0, 0.0));
                let (ex, ey) = item.child_xy("end").unwrap_or((0.0, 0.0));
                let sw = item
                    .child_named("stroke")
                    .and_then(|s| s.child_f64("width"))
                    .unwrap_or(0.254);
                let fill = FillType::from_sexpr(item.child_named("fill"));
                graphics.push(SymbolGraphic::Rectangle {
                    start: V2::new(sx, sy),
                    end: V2::new(ex, ey),
                    stroke_width: sw,
                    fill,
                    unit,
                    body_style,
                });
            }
            Some("polyline") => {
                let mut pts = Vec::new();
                if let Some(pts_node) = item.child_named("pts") {
                    for xy in pts_node.children_named("xy") {
                        if let (Some(x), Some(y)) = (xy.f64_at(1), xy.f64_at(2)) {
                            pts.push(V2::new(x, y));
                        }
                    }
                }
                let sw = item
                    .child_named("stroke")
                    .and_then(|s| s.child_f64("width"))
                    .unwrap_or(0.254);
                let fill = FillType::from_sexpr(item.child_named("fill"));
                if !pts.is_empty() {
                    graphics.push(SymbolGraphic::Polyline {
                        pts,
                        stroke_width: sw,
                        fill,
                        unit,
                        body_style,
                    });
                }
            }
            Some("circle") => {
                let (cx, cy) = item.child_xy("center").unwrap_or((0.0, 0.0));
                let r = item.child_f64("radius").unwrap_or(1.0);
                let sw = item
                    .child_named("stroke")
                    .and_then(|s| s.child_f64("width"))
                    .unwrap_or(0.254);
                let fill = FillType::from_sexpr(item.child_named("fill"));
                graphics.push(SymbolGraphic::Circle {
                    center: V2::new(cx, cy),
                    radius: r,
                    stroke_width: sw,
                    fill,
                    unit,
                    body_style,
                });
            }
            Some("arc") => {
                let (sx, sy) = item.child_xy("start").unwrap_or((0.0, 0.0));
                let (mx, my) = item.child_xy("mid").unwrap_or((0.0, 0.0));
                let (ex, ey) = item.child_xy("end").unwrap_or((0.0, 0.0));
                let sw = item
                    .child_named("stroke")
                    .and_then(|s| s.child_f64("width"))
                    .unwrap_or(0.254);
                let fill = FillType::from_sexpr(item.child_named("fill"));
                graphics.push(SymbolGraphic::Arc {
                    start: V2::new(sx, sy),
                    mid: V2::new(mx, my),
                    end: V2::new(ex, ey),
                    stroke_width: sw,
                    fill,
                    unit,
                    body_style,
                });
            }
            Some("text") => {
                let text = item.str_at(1).unwrap_or("").to_string();
                let (x, y, a) = item.child_xya("at").unwrap_or((0.0, 0.0, 0.0));
                let size = item
                    .child_named("effects")
                    .and_then(|e| e.child_named("font"))
                    .and_then(|f| f.child_xy("size"))
                    .map(|(w, _)| w)
                    .unwrap_or(1.27);
                graphics.push(SymbolGraphic::Text {
                    text,
                    at: V2::new(x, y),
                    angle_deg: a,
                    size,
                    unit,
                    body_style,
                });
            }
            _ => {}
        }
    }
}

fn csv_escape(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

fn split_csv_row(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    cur.push('"');
                    chars.next();
                } else {
                    in_quotes = false;
                }
            } else {
                cur.push(c);
            }
        } else if c == '"' {
            in_quotes = true;
        } else if c == ',' {
            out.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
    }
    out.push(cur);
    out
}
