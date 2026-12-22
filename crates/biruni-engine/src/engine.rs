use crate::command::{AgentProposal, Applied, Author, Command, DiffSummary, Rejected, Transaction};
use crate::geom::V2;
use crate::library::LibraryManager;
use crate::pcb::{Footprint, GraphicShape, PcbBoard, PcbGroup, TrackSegment, Via, ViaKind, Zone};
use crate::project::{DesignVariant, KiCadProject, SimWorkbook, StackupConfig, VariantComponentOverride};
use crate::sch::{
    SchGroup, SchJunction, SchLabel, SchNoConnect, SchProperty, SchSymbol, SchWire, Schematic,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use uuid::Uuid;

#[derive(Debug, Clone)]
struct EngineSnapshot {
    label: String,
    author: Author,
    project: KiCadProject,
    schematic: Schematic,
    pcb: PcbBoard,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DesignDigest {
    pub project_name: String,
    pub project_path: Option<String>,
    pub active_variant: Option<String>,
    pub variants: Vec<String>,
    pub schematic_sheets: usize,
    pub schematic_symbols: usize,
    pub schematic_wires: usize,
    pub pcb_copper_layers: Vec<String>,
    pub pcb_footprints: usize,
    pub pcb_tracks: usize,
    pub pcb_vias: usize,
    pub pcb_zones: usize,
    pub pcb_nets: usize,
    pub unrouted_airwires: usize,
    pub pending_proposals: usize,
    pub dirty: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BircadBundle {
    pub format: String,
    pub format_version: String,
    pub generator: String,
    pub project_name: String,
    pub project_json: String,
    pub schematic_sexpr: String,
    pub pcb_sexpr: String,
    #[serde(default = "SimWorkbook::default_analyses")]
    pub workbook: SimWorkbook,
}

pub struct Engine {
    pub bircad_path: Option<PathBuf>,
    pub project: KiCadProject,
    pub schematic: Schematic,
    pub pcb: PcbBoard,
    pub workbook: SimWorkbook,
    pub libraries: LibraryManager,
    history: Vec<EngineSnapshot>,
    history_cursor: usize,
    next_tx_id: u64,
    pub proposals: Vec<AgentProposal>,
    next_proposal_id: u64,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new_starter_project("biruni_starter")
    }
}

impl Engine {
    pub fn new_empty(name: &str) -> Self {
        let mut project = KiCadProject::default();
        project.name = name.to_string();
        let mut schematic = Schematic::default();
        schematic.title = name.to_string();
        let mut pcb = PcbBoard::default();
        pcb.title = name.to_string();
        let libraries = LibraryManager::discover();
        for (id, sym) in &libraries.builtin_symbols {
            schematic.lib_symbols.insert(id.clone(), sym.clone());
        }
        let snap = EngineSnapshot {
            label: "Initial state".to_string(),
            author: Author::Human,
            project: project.clone(),
            schematic: schematic.clone(),
            pcb: pcb.clone(),
        };
        Self {
            bircad_path: None,
            project,
            schematic,
            pcb,
            workbook: SimWorkbook::default_analyses(),
            libraries,
            history: vec![snap],
            history_cursor: 0,
            next_tx_id: 1,
            proposals: Vec::new(),
            next_proposal_id: 1,
        }
    }

    /// Creates a clean project from a named workstation template (`blank_2layer`, `4layer_jlc7628`, `mcu_board`, `5v_regulator`).
    pub fn new_template(name: &str, template_id: &str) -> Self {
        match template_id {
            "5v_regulator" => Self::new_starter_project(name),
            "4layer_jlc7628" => {
                let mut eng = Self::new_empty(name);
                let _ = eng.apply(Transaction::human(
                    "Initialize 4-Layer JLC7628 Board",
                    vec![
                        Command::SetStackupPreset {
                            preset: "jlc7628".into(),
                        },
                        Command::PcbSetBoardOutlineRect {
                            min: V2::new(50.0, 50.0),
                            max: V2::new(150.0, 130.0),
                        },
                    ],
                ));
                eng.project.dirty = false;
                eng.schematic.dirty = false;
                eng.pcb.dirty = false;
                eng
            }
            "mcu_board" => {
                let mut eng = Self::new_empty(name);
                let _ = eng.apply(Transaction::human(
                    "Initialize Compact MCU Node Board",
                    vec![
                        Command::SetStackupPreset {
                            preset: "jlc7628".into(),
                        },
                        Command::PcbSetBoardOutlineRect {
                            min: V2::new(60.0, 60.0),
                            max: V2::new(120.0, 100.0),
                        },
                    ],
                ));
                eng.project.dirty = false;
                eng.schematic.dirty = false;
                eng.pcb.dirty = false;
                eng
            }
            _ => {
                let mut eng = Self::new_empty(name);
                let _ = eng.apply(Transaction::human(
                    "Initialize 2-Layer 100x80mm Board",
                    vec![Command::PcbSetBoardOutlineRect {
                        min: V2::new(50.0, 50.0),
                        max: V2::new(150.0, 130.0),
                    }],
                ));
                eng.project.dirty = false;
                eng.schematic.dirty = false;
                eng.pcb.dirty = false;
                eng
            }
        }
    }

    pub fn display_filename(&self) -> String {
        if let Some(bp) = &self.bircad_path {
            bp.file_name()
                .and_then(|s| s.to_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("{}.bircad", self.project.name))
        } else if let Some(pp) = &self.project.pro_path {
            pp.file_name()
                .and_then(|s| s.to_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("{}.kicad_pro", self.project.name))
        } else {
            format!("{}.bircad", self.project.name)
        }
    }

    /// Creates a rich ready-to-explore 5V L7805 regulator + LED indicator starter circuit if no file is passed.
    pub fn new_starter_project(name: &str) -> Self {
        let mut eng = Self::new_empty(name);
        let _ = eng.apply(Transaction::human(
            "Initialize 5V Regulator Starter Design",
            vec![
                Command::SchPlaceSymbol {
                    lib_id: "Regulator_Linear:L7805".into(),
                    reference: "U1".into(),
                    value: "L7805".into(),
                    footprint: "Package_TO_SOT_THT:TO-220-3_Vertical".into(),
                    at: V2::new(120.0, 90.0),
                    rotation_deg: 0.0,
                    unit: 1,
                    body_style: 1,
                    local_power: false,
                },
                Command::SchPlaceSymbol {
                    lib_id: "Device:C".into(),
                    reference: "C1".into(),
                    value: "10uF".into(),
                    footprint: "Capacitor_SMD:C_0805_2012Metric".into(),
                    at: V2::new(97.14, 96.35),
                    rotation_deg: 0.0,
                    unit: 1,
                    body_style: 1,
                    local_power: false,
                },
                Command::SchPlaceSymbol {
                    lib_id: "Device:C".into(),
                    reference: "C2".into(),
                    value: "100nF".into(),
                    footprint: "Capacitor_SMD:C_0603_1608Metric".into(),
                    at: V2::new(142.86, 96.35),
                    rotation_deg: 0.0,
                    unit: 1,
                    body_style: 1,
                    local_power: false,
                },
                Command::SchPlaceSymbol {
                    lib_id: "Device:R".into(),
                    reference: "R1".into(),
                    value: "330R".into(),
                    footprint: "Resistor_SMD:R_0603_1608Metric".into(),
                    at: V2::new(160.64, 92.54),
                    rotation_deg: 0.0,
                    unit: 1,
                    body_style: 1,
                    local_power: false,
                },
                Command::SchPlaceSymbol {
                    lib_id: "Device:LED".into(),
                    reference: "D1".into(),
                    value: "PWR_LED".into(),
                    footprint: "LED_SMD:LED_0603_1608Metric".into(),
                    at: V2::new(160.64, 105.24),
                    rotation_deg: 0.0,
                    unit: 1,
                    body_style: 1,
                    local_power: false,
                },
                Command::SchPlaceSymbol {
                    lib_id: "power:VCC".into(),
                    reference: "#PWR01".into(),
                    value: "VCC".into(),
                    footprint: "".into(),
                    at: V2::new(142.86, 82.0),
                    rotation_deg: 0.0,
                    unit: 1,
                    body_style: 1,
                    local_power: false,
                },
                Command::SchPlaceSymbol {
                    lib_id: "power:GND".into(),
                    reference: "#PWR02".into(),
                    value: "GND".into(),
                    footprint: "".into(),
                    at: V2::new(120.0, 112.0),
                    rotation_deg: 0.0,
                    unit: 1,
                    body_style: 1,
                    local_power: false,
                },
                // Wires connecting VIN, C1, U1, C2, R1, D1, VCC, GND
                Command::SchAddWire { start: V2::new(97.14, 88.73), end: V2::new(112.38, 88.73), is_bus: false },
                Command::SchAddWire { start: V2::new(97.14, 88.73), end: V2::new(97.14, 92.54), is_bus: false },
                Command::SchAddLabel { text: "VIN_12V".into(), kind: crate::sch::LabelKind::Local, at: V2::new(97.14, 88.73), angle_deg: 0.0 },
                Command::SchAddWire { start: V2::new(127.62, 88.73), end: V2::new(142.86, 88.73), is_bus: false },
                Command::SchAddWire { start: V2::new(142.86, 82.0), end: V2::new(142.86, 92.54), is_bus: false },
                Command::SchAddWire { start: V2::new(142.86, 88.73), end: V2::new(160.64, 88.73), is_bus: false },
                Command::SchAddJunction { at: V2::new(142.86, 88.73) },
                Command::SchAddWire { start: V2::new(160.64, 96.35), end: V2::new(160.64, 101.43), is_bus: false },
                Command::SchAddWire { start: V2::new(97.14, 100.16), end: V2::new(97.14, 112.0), is_bus: false },
                Command::SchAddWire { start: V2::new(120.0, 96.35), end: V2::new(120.0, 112.0), is_bus: false },
                Command::SchAddWire { start: V2::new(142.86, 100.16), end: V2::new(142.86, 112.0), is_bus: false },
                Command::SchAddWire { start: V2::new(160.64, 109.05), end: V2::new(160.64, 112.0), is_bus: false },
                Command::SchAddWire { start: V2::new(97.14, 112.0), end: V2::new(160.64, 112.0), is_bus: false },
                Command::SchAddJunction { at: V2::new(120.0, 112.0) },
                Command::SchAddJunction { at: V2::new(142.86, 112.0) },
                // Board outline + synchronized footprints
                Command::PcbSetBoardOutlineRect { min: V2::new(60.0, 50.0), max: V2::new(125.0, 95.0) },
                Command::UpdatePcbFromSchematic,
                Command::PcbMoveFootprint { reference: "C1".into(), to: V2::new(72.0, 72.0) },
                Command::PcbMoveFootprint { reference: "U1".into(), to: V2::new(88.0, 72.0) },
                Command::PcbMoveFootprint { reference: "C2".into(), to: V2::new(104.0, 72.0) },
                Command::PcbMoveFootprint { reference: "R1".into(), to: V2::new(115.0, 66.0) },
                Command::PcbMoveFootprint { reference: "D1".into(), to: V2::new(115.0, 78.0) },
            ],
        ));
        eng.reset_clean_history();
        eng
    }

    pub fn open(path: &Path) -> Result<Self, String> {
        // Check native `.bircad` project file (or directory containing one) first!
        if path.is_file()
            && path
                .extension()
                .and_then(|s| s.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("bircad"))
        {
            return Self::open_bircad(path);
        }
        if path.is_dir() {
            if let Ok(entries) = std::fs::read_dir(path) {
                for e in entries.flatten() {
                    let p = e.path();
                    if p.extension()
                        .and_then(|s| s.to_str())
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("bircad"))
                    {
                        return Self::open_bircad(&p);
                    }
                }
            }
        }

        let (pro_path, sch_path, pcb_path) = resolve_project_paths(path)?;
        let project = if let Some(pp) = &pro_path {
            if pp.exists() {
                KiCadProject::load(pp)?
            } else {
                KiCadProject::default()
            }
        } else {
            let mut p = KiCadProject::default();
            p.name = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("project")
                .to_string();
            p
        };

        let schematic = if let Some(sp) = &sch_path {
            if sp.exists() {
                Schematic::load(sp)?
            } else {
                Schematic::default()
            }
        } else {
            Schematic::default()
        };

        let pcb = if let Some(bp) = &pcb_path {
            if bp.exists() {
                PcbBoard::load(bp)?
            } else {
                PcbBoard::default()
            }
        } else {
            PcbBoard::default()
        };

        let libraries = LibraryManager::discover();
        let snap = EngineSnapshot {
            label: format!("Opened {}", project.name),
            author: Author::Human,
            project: project.clone(),
            schematic: schematic.clone(),
            pcb: pcb.clone(),
        };

        Ok(Self {
            bircad_path: None,
            project,
            schematic,
            pcb,
            workbook: SimWorkbook::default_analyses(),
            libraries,
            history: vec![snap],
            history_cursor: 0,
            next_tx_id: 1,
            proposals: Vec::new(),
            next_proposal_id: 1,
        })
    }

    pub fn open_bircad(path: &Path) -> Result<Self, String> {
        let raw = std::fs::read_to_string(path)
            .map_err(|e| format!("Failed to read {}: {}", path.display(), e))?;
        let bundle: BircadBundle = serde_json::from_str(&raw)
            .map_err(|e| format!("Invalid .bircad project file {}: {}", path.display(), e))?;
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(&bundle.project_name);
        let mut project = KiCadProject::from_json_str(stem, &bundle.project_json)?;
        project.name = stem.to_string();
        let mut schematic = Schematic::parse(&bundle.schematic_sexpr, path.parent())?;
        let mut pcb = PcbBoard::parse(&bundle.pcb_sexpr)?;
        let libraries = LibraryManager::discover();
        for (id, sym) in &libraries.builtin_symbols {
            schematic.lib_symbols.entry(id.clone()).or_insert_with(|| sym.clone());
        }
        project.dirty = false;
        schematic.dirty = false;
        pcb.dirty = false;

        let snap = EngineSnapshot {
            label: format!("Opened {}.bircad", project.name),
            author: Author::Human,
            project: project.clone(),
            schematic: schematic.clone(),
            pcb: pcb.clone(),
        };
        Ok(Self {
            bircad_path: Some(path.to_path_buf()),
            project,
            schematic,
            pcb,
            workbook: bundle.workbook,
            libraries,
            history: vec![snap],
            history_cursor: 0,
            next_tx_id: 1,
            proposals: Vec::new(),
            next_proposal_id: 1,
        })
    }

    /// Copies a read-only KiCad demo project into a writable folder and opens it cleanly.
    pub fn open_demo_copy(demo_pro_path: &Path, dest_root: &Path) -> Result<Self, String> {
        let src_dir = demo_pro_path
            .parent()
            .ok_or_else(|| "Invalid demo project path".to_string())?;
        let folder_name = src_dir
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("demo");
        let target_dir = dest_root.join(folder_name);
        copy_dir_recursive(src_dir, &target_dir)?;
        let fname = demo_pro_path
            .file_name()
            .ok_or_else(|| "Missing filename".to_string())?;
        Self::open(&target_dir.join(fname))
    }

    pub fn save(&mut self) -> Result<Vec<PathBuf>, String> {
        if let Some(bp) = self.bircad_path.clone() {
            let saved = self.save_as_bircad(&bp)?;
            return Ok(vec![saved]);
        }
        let mut written = Vec::new();
        if let Some(pp) = &self.project.pro_path {
            if self.project.dirty || !pp.exists() {
                let json = self.project.to_json_string()?;
                std::fs::write(pp, json)
                    .map_err(|e| format!("Failed saving {}: {}", pp.display(), e))?;
                self.project.dirty = false;
            }
            written.push(pp.clone());
        }
        if let Some(sp) = &self.schematic.path {
            let txt = self.schematic.to_sexpr_string();
            std::fs::write(sp, &txt)
                .map_err(|e| format!("Failed saving {}: {}", sp.display(), e))?;
            self.schematic.original_source = Some(txt);
            self.schematic.dirty = false;
            written.push(sp.clone());
        }
        if let Some(bp) = &self.pcb.path {
            let txt = self.pcb.to_sexpr_string();
            std::fs::write(bp, &txt)
                .map_err(|e| format!("Failed saving {}: {}", bp.display(), e))?;
            self.pcb.original_source = Some(txt);
            self.pcb.dirty = false;
            written.push(bp.clone());
        }
        Ok(written)
    }

    pub fn save_as_dir(&mut self, dir: &Path, name: &str) -> Result<Vec<PathBuf>, String> {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        self.bircad_path = None;
        self.project.name = name.to_string();
        self.project.pro_path = Some(dir.join(format!("{}.kicad_pro", name)));
        self.project.dirty = true;
        self.schematic.path = Some(dir.join(format!("{}.kicad_sch", name)));
        self.schematic.dirty = true;
        self.pcb.path = Some(dir.join(format!("{}.kicad_pcb", name)));
        self.pcb.dirty = true;
        self.save()
    }

    /// Saves the entire project (settings, variants, schematic, PCB, and SPICE workbook) into a single native `.bircad` file.
    pub fn save_as_bircad(&mut self, path: &Path) -> Result<PathBuf, String> {
        let mut target = path.to_path_buf();
        if target
            .extension()
            .and_then(|s| s.to_str())
            .is_none_or(|e| !e.eq_ignore_ascii_case("bircad"))
        {
            target.set_extension("bircad");
        }
        if let Some(parent) = target.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
        }
        if let Some(stem) = target.file_stem().and_then(|s| s.to_str()) {
            self.project.name = stem.to_string();
        }
        let bundle = BircadBundle {
            format: "BiruniCAD-Project".to_string(),
            format_version: "1.0".to_string(),
            generator: format!("BiruniCAD {}", crate::version()),
            project_name: self.project.name.clone(),
            project_json: self.project.to_json_string()?,
            schematic_sexpr: self.schematic.to_sexpr_string(),
            pcb_sexpr: self.pcb.to_sexpr_string(),
            workbook: self.workbook.clone(),
        };
        let encoded = serde_json::to_string_pretty(&bundle).map_err(|e| e.to_string())?;
        std::fs::write(&target, encoded)
            .map_err(|e| format!("Failed saving {}: {}", target.display(), e))?;

        self.bircad_path = Some(target.clone());
        self.project.dirty = false;
        self.schematic.dirty = false;
        self.pcb.dirty = false;
        Ok(target)
    }

    pub fn is_dirty(&self) -> bool {
        self.project.dirty || self.schematic.dirty || self.pcb.dirty
    }

    /// Monotonic design state signature for zero-cost O(1) UI geometry & VBO cache validation.
    pub fn revision(&self) -> u64 {
        (self.next_tx_id << 20) ^ (self.history_cursor as u64)
    }

    pub fn bump_revision(&mut self) {
        self.next_tx_id = self.next_tx_id.wrapping_add(1);
    }

    pub fn digest(&self) -> DesignDigest {
        DesignDigest {
            project_name: self.project.name.clone(),
            project_path: self
                .project
                .pro_path
                .as_ref()
                .or(self.pcb.path.as_ref())
                .or(self.schematic.path.as_ref())
                .map(|p| p.display().to_string()),
            active_variant: self.project.active_variant.clone(),
            variants: self.project.variants.iter().map(|v| v.name.clone()).collect(),
            schematic_sheets: 1 + self.schematic.sheets.len(),
            schematic_symbols: self.schematic.all_component_symbols().len(),
            schematic_wires: self.schematic.wires.len(),
            pcb_copper_layers: self.pcb.copper_layers(),
            pcb_footprints: self.pcb.footprints.len(),
            pcb_tracks: self.pcb.tracks.len(),
            pcb_vias: self.pcb.vias.len(),
            pcb_zones: self.pcb.zones.len(),
            pcb_nets: self.pcb.nets.len(),
            unrouted_airwires: self.pcb.compute_ratsnest().len(),
            pending_proposals: self.proposals.len(),
            dirty: self.is_dirty(),
        }
    }

    /// Queue an agent transaction as a visual review proposal (Kelvin Ctrl+J Review Mode).
    pub fn propose(&mut self, tx: Transaction) -> u64 {
        let id = self.next_proposal_id;
        self.next_proposal_id += 1;
        let summary = format!("{} ({} command(s))", tx.label, tx.commands.len());
        self.proposals.push(AgentProposal {
            id,
            transaction: tx,
            summary,
        });
        id
    }

    pub fn accept_proposal(&mut self, id: u64) -> Result<Applied, Rejected> {
        let Some(pos) = self.proposals.iter().position(|p| p.id == id) else {
            return Err(Rejected {
                command_index: 0,
                reason: format!("Proposal #{} not found", id),
            });
        };
        let prop = self.proposals.remove(pos);
        self.apply(prop.transaction)
    }

    pub fn reject_proposal(&mut self, id: u64) -> bool {
        if let Some(pos) = self.proposals.iter().position(|p| p.id == id) {
            self.proposals.remove(pos);
            true
        } else {
            false
        }
    }

    pub fn history_entries(&self) -> Vec<(usize, String, String, bool)> {
        self.history
            .iter()
            .enumerate()
            .map(|(idx, s)| {
                (
                    idx,
                    s.label.clone(),
                    s.author.display_name(),
                    idx == self.history_cursor,
                )
            })
            .collect()
    }

    pub fn history_cursor(&self) -> usize {
        self.history_cursor
    }

    pub fn history_len(&self) -> usize {
        self.history.len()
    }

    pub fn can_undo(&self) -> bool {
        self.history_cursor > 0
    }

    pub fn can_redo(&self) -> bool {
        self.history_cursor + 1 < self.history.len()
    }

    pub fn undo(&mut self) -> Option<String> {
        if !self.can_undo() {
            return None;
        }
        self.history_cursor -= 1;
        self.restore_from_cursor();
        Some(self.history[self.history_cursor].label.clone())
    }

    pub fn redo(&mut self) -> Option<String> {
        if !self.can_redo() {
            return None;
        }
        self.history_cursor += 1;
        self.restore_from_cursor();
        Some(self.history[self.history_cursor].label.clone())
    }

    /// Kelvin History Scrubber: jump directly to any point on the command timeline.
    pub fn scrub_to(&mut self, index: usize) -> bool {
        if index < self.history.len() && index != self.history_cursor {
            self.history_cursor = index;
            self.restore_from_cursor();
            true
        } else {
            false
        }
    }

    fn restore_from_cursor(&mut self) {
        let snap = &self.history[self.history_cursor];
        self.project = snap.project.clone();
        self.schematic = snap.schematic.clone();
        self.pcb = snap.pcb.clone();
    }

    fn reset_clean_history(&mut self) {
        self.project.dirty = false;
        self.schematic.dirty = false;
        self.pcb.dirty = false;
        let snap = EngineSnapshot {
            label: "Initial state".to_string(),
            author: Author::Human,
            project: self.project.clone(),
            schematic: self.schematic.clone(),
            pcb: self.pcb.clone(),
        };
        self.history = vec![snap];
        self.history_cursor = 0;
    }

    /// Atomic transactional mutation API shared by GUI, CLI, and MCP Server.
    pub fn apply(&mut self, tx: Transaction) -> Result<Applied, Rejected> {
        let backup_proj = self.project.clone();
        let backup_sch = self.schematic.clone();
        let backup_pcb = self.pcb.clone();
        let mut diff = DiffSummary::default();

        for (idx, cmd) in tx.commands.iter().enumerate() {
            if let Err(reason) = self.apply_one(cmd, &mut diff) {
                self.project = backup_proj;
                self.schematic = backup_sch;
                self.pcb = backup_pcb;
                return Err(Rejected {
                    command_index: idx,
                    reason,
                });
            }
        }

        self.history.truncate(self.history_cursor + 1);
        self.history.push(EngineSnapshot {
            label: tx.label.clone(),
            author: tx.author.clone(),
            project: self.project.clone(),
            schematic: self.schematic.clone(),
            pcb: self.pcb.clone(),
        });
        self.history_cursor = self.history.len() - 1;

        let tx_id = self.next_tx_id;
        self.next_tx_id += 1;
        Ok(Applied {
            tx_id,
            label: tx.label,
            author: tx.author,
            diff,
        })
    }

    fn apply_one(&mut self, cmd: &Command, diff: &mut DiffSummary) -> Result<(), String> {
        match cmd {
            Command::SchPlaceSymbol {
                lib_id,
                reference,
                value,
                footprint,
                at,
                rotation_deg,
                unit,
                body_style,
                local_power,
            } => {
                if !self.schematic.lib_symbols.contains_key(lib_id) {
                    if let Some(ls) = self.libraries.get_symbol(lib_id) {
                        self.schematic.lib_symbols.insert(lib_id.clone(), ls);
                    }
                }
                let uuid = Uuid::new_v4().to_string();
                let properties = vec![
                    SchProperty {
                        key: "Reference".into(),
                        value: reference.clone(),
                        at: V2::new(at.x + 2.0, at.y - 2.5),
                        angle_deg: 0.0,
                        size: 1.27,
                        hidden: reference.starts_with('#'),
                    },
                    SchProperty {
                        key: "Value".into(),
                        value: value.clone(),
                        at: V2::new(at.x + 2.0, at.y + 2.5),
                        angle_deg: 0.0,
                        size: 1.27,
                        hidden: false,
                    },
                    SchProperty {
                        key: "Footprint".into(),
                        value: footprint.clone(),
                        at: *at,
                        angle_deg: 0.0,
                        size: 1.27,
                        hidden: true,
                    },
                ];
                self.schematic.symbols.push(SchSymbol {
                    uuid,
                    lib_id: lib_id.clone(),
                    at: *at,
                    rotation_deg: *rotation_deg,
                    mirror_x: false,
                    mirror_y: false,
                    unit: (*unit).max(1),
                    body_style: (*body_style).max(1),
                    in_bom: true,
                    on_board: !reference.starts_with('#'),
                    dnp: false,
                    exclude_from_sim: false,
                    local_power: *local_power,
                    properties,
                    raw_sexpr: None,
                    dirty: true,
                });
                self.schematic.dirty = true;
                diff.added_items.push(format!("SchSymbol {}", reference));
                Ok(())
            }
            Command::SchMoveItem { uuid, to } => {
                if let Some(sym) = self
                    .schematic
                    .symbols
                    .iter_mut()
                    .find(|s| &s.uuid == uuid || s.reference() == uuid)
                {
                    let delta = *to - sym.at;
                    sym.at = *to;
                    for p in &mut sym.properties {
                        p.at = p.at + delta;
                    }
                    sym.dirty = true;
                    sym.raw_sexpr = None;
                    self.schematic.dirty = true;
                    diff.modified_items.push(format!("Moved {}", sym.reference()));
                    return Ok(());
                }
                if let Some(lbl) = self.schematic.labels.iter_mut().find(|l| &l.uuid == uuid) {
                    lbl.at = *to;
                    lbl.dirty = true;
                    lbl.raw_sexpr = None;
                    self.schematic.dirty = true;
                    diff.modified_items.push(format!("Moved label {}", lbl.text));
                    return Ok(());
                }
                Err(format!("Schematic item '{}' not found", uuid))
            }
            Command::SchRotateSymbol { uuid, delta_deg } => {
                let sym = self
                    .schematic
                    .symbols
                    .iter_mut()
                    .find(|s| &s.uuid == uuid || s.reference() == uuid)
                    .ok_or_else(|| format!("Symbol '{}' not found", uuid))?;
                sym.rotation_deg = (sym.rotation_deg + delta_deg).rem_euclid(360.0);
                sym.dirty = true;
                sym.raw_sexpr = None;
                self.schematic.dirty = true;
                diff.modified_items.push(format!("Rotated {}", sym.reference()));
                Ok(())
            }
            Command::SchMirrorSymbol { uuid, axis_x } => {
                let sym = self
                    .schematic
                    .symbols
                    .iter_mut()
                    .find(|s| &s.uuid == uuid || s.reference() == uuid)
                    .ok_or_else(|| format!("Symbol '{}' not found", uuid))?;
                if *axis_x {
                    sym.mirror_x = !sym.mirror_x;
                } else {
                    sym.mirror_y = !sym.mirror_y;
                }
                sym.dirty = true;
                sym.raw_sexpr = None;
                self.schematic.dirty = true;
                diff.modified_items.push(format!("Mirrored {}", sym.reference()));
                Ok(())
            }
            Command::SchDeleteItem { uuid } => {
                let before = self.schematic.symbols.len()
                    + self.schematic.wires.len()
                    + self.schematic.labels.len()
                    + self.schematic.junctions.len()
                    + self.schematic.no_connects.len();
                self.schematic
                    .symbols
                    .retain(|s| &s.uuid != uuid && s.reference() != uuid);
                self.schematic.wires.retain(|w| &w.uuid != uuid);
                self.schematic.labels.retain(|l| &l.uuid != uuid);
                self.schematic.junctions.retain(|j| &j.uuid != uuid);
                self.schematic.no_connects.retain(|n| &n.uuid != uuid);
                let after = self.schematic.symbols.len()
                    + self.schematic.wires.len()
                    + self.schematic.labels.len()
                    + self.schematic.junctions.len()
                    + self.schematic.no_connects.len();
                if after == before {
                    return Err(format!("Schematic item '{}' not found", uuid));
                }
                self.schematic.dirty = true;
                diff.deleted_items.push(uuid.clone());
                Ok(())
            }
            Command::SchSetSymbolProperty {
                reference_or_uuid,
                key,
                value,
            } => {
                let sym = self
                    .schematic
                    .symbols
                    .iter_mut()
                    .find(|s| &s.uuid == reference_or_uuid || s.reference() == reference_or_uuid)
                    .ok_or_else(|| format!("Symbol '{}' not found", reference_or_uuid))?;
                sym.set_prop(key, value.clone());
                self.schematic.dirty = true;
                diff.modified_items
                    .push(format!("{}.{} = {}", sym.reference(), key, value));
                Ok(())
            }
            Command::SchSetSymbolDnp {
                reference_or_uuid,
                dnp,
            } => {
                let sym = self
                    .schematic
                    .symbols
                    .iter_mut()
                    .find(|s| &s.uuid == reference_or_uuid || s.reference() == reference_or_uuid)
                    .ok_or_else(|| format!("Symbol '{}' not found", reference_or_uuid))?;
                let r = sym.reference().to_string();
                sym.dnp = *dnp;
                sym.dirty = true;
                sym.raw_sexpr = None;
                self.schematic.dirty = true;
                if let Some(fp) = self.pcb.footprints.iter_mut().find(|f| f.reference == r) {
                    fp.dnp = *dnp;
                    fp.dirty = true;
                    fp.raw_sexpr = None;
                    self.pcb.dirty = true;
                }
                diff.modified_items.push(format!("{}.dnp = {}", r, dnp));
                Ok(())
            }
            Command::SchToggleBodyStyle { reference_or_uuid } => {
                let sym = self
                    .schematic
                    .symbols
                    .iter_mut()
                    .find(|s| &s.uuid == reference_or_uuid || s.reference() == reference_or_uuid)
                    .ok_or_else(|| format!("Symbol '{}' not found", reference_or_uuid))?;
                sym.body_style = if sym.body_style == 1 { 2 } else { 1 };
                sym.dirty = true;
                sym.raw_sexpr = None;
                self.schematic.dirty = true;
                diff.modified_items
                    .push(format!("{}.body_style = {}", sym.reference(), sym.body_style));
                Ok(())
            }
            Command::SchSetLocalPower {
                reference_or_uuid,
                local,
            } => {
                let sym = self
                    .schematic
                    .symbols
                    .iter_mut()
                    .find(|s| &s.uuid == reference_or_uuid || s.reference() == reference_or_uuid)
                    .ok_or_else(|| format!("Symbol '{}' not found", reference_or_uuid))?;
                sym.local_power = *local;
                sym.dirty = true;
                sym.raw_sexpr = None;
                self.schematic.dirty = true;
                diff.modified_items
                    .push(format!("{}.local_power = {}", sym.reference(), local));
                Ok(())
            }
            Command::SchAddWire { start, end, is_bus } => {
                if start.dist(*end) < 1e-4 {
                    return Ok(());
                }
                let uid = Uuid::new_v4().to_string();
                self.schematic.wires.push(SchWire {
                    uuid: uid.clone(),
                    start: *start,
                    end: *end,
                    is_bus: *is_bus,
                    stroke_width: if *is_bus { 0.508 } else { 0.1524 },
                    raw_sexpr: None,
                    dirty: true,
                });
                self.schematic.dirty = true;
                diff.added_items.push(format!("Wire {}", uid));
                Ok(())
            }
            Command::SchAddJunction { at } => {
                self.schematic.junctions.push(SchJunction {
                    uuid: Uuid::new_v4().to_string(),
                    at: *at,
                    diameter: 0.9144,
                    raw_sexpr: None,
                });
                self.schematic.dirty = true;
                diff.added_items.push("Junction".into());
                Ok(())
            }
            Command::SchAddNoConnect { at } => {
                self.schematic.no_connects.push(SchNoConnect {
                    uuid: Uuid::new_v4().to_string(),
                    at: *at,
                    raw_sexpr: None,
                });
                self.schematic.dirty = true;
                diff.added_items.push("NoConnect".into());
                Ok(())
            }
            Command::SchAddLabel {
                text,
                kind,
                at,
                angle_deg,
            } => {
                self.schematic.labels.push(SchLabel {
                    uuid: Uuid::new_v4().to_string(),
                    text: text.clone(),
                    kind: *kind,
                    shape: "bidirectional".into(),
                    at: *at,
                    angle_deg: *angle_deg,
                    size: 1.27,
                    raw_sexpr: None,
                    dirty: true,
                });
                self.schematic.dirty = true;
                diff.added_items.push(format!("Label {}", text));
                Ok(())
            }
            Command::SchCreateGroup { name, members } => {
                self.schematic.groups.push(SchGroup {
                    uuid: Uuid::new_v4().to_string(),
                    name: name.clone(),
                    members: members.clone(),
                });
                self.schematic.dirty = true;
                diff.added_items.push(format!("SchGroup {}", name));
                Ok(())
            }
            Command::SchAnnotate => {
                let n = self.schematic.annotate_unnumbered();
                diff.modified_items.push(format!("Annotated {} symbols", n));
                Ok(())
            }
            Command::SchSwapUnits { ref_a, ref_b } => {
                let ia = self
                    .schematic
                    .symbols
                    .iter()
                    .position(|s| s.reference() == ref_a || &s.uuid == ref_a)
                    .ok_or_else(|| format!("Symbol '{}' not found", ref_a))?;
                let ib = self
                    .schematic
                    .symbols
                    .iter()
                    .position(|s| s.reference() == ref_b || &s.uuid == ref_b)
                    .ok_or_else(|| format!("Symbol '{}' not found", ref_b))?;
                let ua = self.schematic.symbols[ia].unit;
                let ub = self.schematic.symbols[ib].unit;
                self.schematic.symbols[ia].unit = ub;
                self.schematic.symbols[ia].dirty = true;
                self.schematic.symbols[ia].raw_sexpr = None;
                self.schematic.symbols[ib].unit = ua;
                self.schematic.symbols[ib].dirty = true;
                self.schematic.symbols[ib].raw_sexpr = None;
                self.schematic.dirty = true;
                diff.modified_items
                    .push(format!("Swapped units between {} and {}", ref_a, ref_b));
                Ok(())
            }
            Command::PcbPlaceFootprint {
                reference,
                value,
                lib_id,
                at,
                rotation_deg,
                layer,
            } => {
                let mut fp: Footprint = self.libraries.get_footprint(lib_id, reference, value, *at);
                fp.rotation_deg = *rotation_deg;
                fp.layer = layer.clone();
                self.pcb.footprints.push(fp);
                self.pcb.dirty = true;
                diff.added_items.push(format!("Footprint {}", reference));
                Ok(())
            }
            Command::PcbMoveFootprint { reference, to } => {
                let fp = self
                    .pcb
                    .footprints
                    .iter_mut()
                    .find(|f| &f.reference == reference || &f.uuid == reference)
                    .ok_or_else(|| format!("Footprint '{}' not found", reference))?;
                fp.at = *to;
                fp.dirty = true;
                fp.raw_sexpr = None;
                self.pcb.dirty = true;
                diff.modified_items.push(format!("Moved {}", fp.reference));
                Ok(())
            }
            Command::PcbRotateFootprint {
                reference,
                delta_deg,
            } => {
                let fp = self
                    .pcb
                    .footprints
                    .iter_mut()
                    .find(|f| &f.reference == reference || &f.uuid == reference)
                    .ok_or_else(|| format!("Footprint '{}' not found", reference))?;
                fp.rotation_deg = (fp.rotation_deg + delta_deg).rem_euclid(360.0);
                fp.dirty = true;
                fp.raw_sexpr = None;
                self.pcb.dirty = true;
                diff.modified_items.push(format!("Rotated {}", fp.reference));
                Ok(())
            }
            Command::PcbFlipFootprint { reference } => {
                let fp = self
                    .pcb
                    .footprints
                    .iter_mut()
                    .find(|f| &f.reference == reference || &f.uuid == reference)
                    .ok_or_else(|| format!("Footprint '{}' not found", reference))?;
                fp.layer = if fp.layer == "B.Cu" {
                    "F.Cu".into()
                } else {
                    "B.Cu".into()
                };
                for pad in &mut fp.pads {
                    for l in &mut pad.layers {
                        *l = crate::pcb::flip_layer_name(l);
                    }
                }
                fp.dirty = true;
                fp.raw_sexpr = None;
                self.pcb.dirty = true;
                diff.modified_items
                    .push(format!("Flipped {} to {}", fp.reference, fp.layer));
                Ok(())
            }
            Command::PcbSetFootprintDnp { reference, dnp } => {
                let fp = self
                    .pcb
                    .footprints
                    .iter_mut()
                    .find(|f| &f.reference == reference || &f.uuid == reference)
                    .ok_or_else(|| format!("Footprint '{}' not found", reference))?;
                let r = fp.reference.clone();
                fp.dnp = *dnp;
                fp.dirty = true;
                fp.raw_sexpr = None;
                self.pcb.dirty = true;
                if let Some(sym) = self.schematic.symbols.iter_mut().find(|s| s.reference() == r) {
                    sym.dnp = *dnp;
                    sym.dirty = true;
                    sym.raw_sexpr = None;
                    self.schematic.dirty = true;
                }
                diff.modified_items.push(format!("{}.dnp = {}", r, dnp));
                Ok(())
            }
            Command::PcbDeleteItem { uuid } => {
                let before = self.pcb.footprints.len()
                    + self.pcb.tracks.len()
                    + self.pcb.arcs.len()
                    + self.pcb.vias.len()
                    + self.pcb.zones.len()
                    + self.pcb.graphics.len();
                self.pcb
                    .footprints
                    .retain(|f| &f.uuid != uuid && &f.reference != uuid);
                self.pcb.tracks.retain(|t| &t.uuid != uuid);
                self.pcb.arcs.retain(|a| &a.uuid != uuid);
                self.pcb.vias.retain(|v| &v.uuid != uuid);
                self.pcb.zones.retain(|z| &z.uuid != uuid);
                self.pcb.graphics.retain(|g| match g {
                    GraphicShape::Line { uuid: u, .. }
                    | GraphicShape::Rect { uuid: u, .. }
                    | GraphicShape::Circle { uuid: u, .. }
                    | GraphicShape::Arc { uuid: u, .. }
                    | GraphicShape::Poly { uuid: u, .. }
                    | GraphicShape::Text { uuid: u, .. } => u != uuid,
                });
                let after = self.pcb.footprints.len()
                    + self.pcb.tracks.len()
                    + self.pcb.arcs.len()
                    + self.pcb.vias.len()
                    + self.pcb.zones.len()
                    + self.pcb.graphics.len();
                if after == before {
                    return Err(format!("PCB item '{}' not found", uuid));
                }
                self.pcb.dirty = true;
                diff.deleted_items.push(uuid.clone());
                Ok(())
            }
            Command::PcbAddTrack {
                start,
                end,
                width,
                layer,
                net_name,
            } => {
                if start.dist(*end) < 1e-4 {
                    return Ok(());
                }
                let net_id = self.pcb.find_or_create_net(net_name);
                let uid = Uuid::new_v4().to_string();
                self.pcb.tracks.push(TrackSegment {
                    uuid: uid.clone(),
                    start: *start,
                    end: *end,
                    width: *width,
                    layer: layer.clone(),
                    net_id,
                    raw_sexpr: None,
                    dirty: true,
                });
                self.pcb.dirty = true;
                diff.added_items.push(format!("Track {} on {}", uid, layer));
                Ok(())
            }
            Command::PcbAddTrackBatch {
                tracks,
                replace_net_ids,
            } => {
                if !replace_net_ids.is_empty() {
                    self.pcb
                        .tracks
                        .retain(|t| !replace_net_ids.contains(&t.net_id));
                }
                let count = tracks.len();
                self.pcb.tracks.extend(tracks.iter().cloned());
                self.pcb.dirty = true;
                diff.added_items.push(format!("{} routed track segments", count));
                Ok(())
            }
            Command::PcbAddVia {
                at,
                size,
                drill,
                layers,
                net_name,
            } => {
                let net_id = self.pcb.find_or_create_net(net_name);
                let uid = Uuid::new_v4().to_string();
                self.pcb.vias.push(Via {
                    uuid: uid.clone(),
                    kind: ViaKind::Through,
                    at: *at,
                    size: *size,
                    drill: *drill,
                    layers: layers.clone(),
                    net_id,
                    raw_sexpr: None,
                    dirty: true,
                });
                self.pcb.dirty = true;
                diff.added_items.push(format!("Via {}", uid));
                Ok(())
            }
            Command::PcbAddZone {
                net_name,
                layer,
                outline,
                clearance,
                priority,
            } => {
                if outline.len() < 3 {
                    return Err("Zone outline requires at least 3 vertices".into());
                }
                let net_id = self.pcb.find_or_create_net(net_name);
                let uid = Uuid::new_v4().to_string();
                self.pcb.zones.push(Zone {
                    uuid: uid.clone(),
                    net_id,
                    net_name: net_name.clone(),
                    layers: vec![layer.clone()],
                    priority: *priority,
                    clearance: *clearance,
                    min_thickness: 0.25,
                    thermal_gap: 0.5,
                    thermal_bridge_width: 0.5,
                    is_keepout: false,
                    outline: outline.clone(),
                    filled_polygons: Vec::new(),
                    raw_sexpr: None,
                    dirty: true,
                });
                self.pcb.dirty = true;
                diff.added_items.push(format!("Zone {} ({})", uid, net_name));
                Ok(())
            }
            Command::PcbSetZoneFills {
                zone_uuid,
                filled_polygons,
            } => {
                let z = self
                    .pcb
                    .zones
                    .iter_mut()
                    .find(|z| &z.uuid == zone_uuid)
                    .ok_or_else(|| format!("Zone '{}' not found", zone_uuid))?;
                z.filled_polygons = filled_polygons.clone();
                z.dirty = true;
                z.raw_sexpr = None;
                self.pcb.dirty = true;
                diff.modified_items
                    .push(format!("Filled zone {} ({} polys)", zone_uuid, filled_polygons.len()));
                Ok(())
            }
            Command::PcbSetBoardOutlineRect { min, max } => {
                self.pcb
                    .graphics
                    .retain(|g| g.layer() != "Edge.Cuts");
                self.pcb.graphics.push(GraphicShape::Rect {
                    start: *min,
                    end: *max,
                    width: 0.15,
                    fill: false,
                    layer: "Edge.Cuts".into(),
                    uuid: Uuid::new_v4().to_string(),
                });
                self.pcb.dirty = true;
                diff.modified_items.push("Updated Edge.Cuts board outline".into());
                Ok(())
            }
            Command::PcbAddGraphicLine {
                start,
                end,
                width,
                layer,
            } => {
                self.pcb.graphics.push(GraphicShape::Line {
                    start: *start,
                    end: *end,
                    width: *width,
                    layer: layer.clone(),
                    uuid: Uuid::new_v4().to_string(),
                });
                self.pcb.dirty = true;
                diff.added_items.push(format!("Graphic line on {}", layer));
                Ok(())
            }
            Command::PcbAddGraphicText {
                text,
                at,
                size,
                layer,
            } => {
                self.pcb.graphics.push(GraphicShape::Text {
                    text: text.clone(),
                    at: *at,
                    angle_deg: 0.0,
                    size: *size,
                    layer: layer.clone(),
                    hidden: false,
                    uuid: Uuid::new_v4().to_string(),
                });
                self.pcb.dirty = true;
                diff.added_items.push(format!("Text '{}' on {}", text, layer));
                Ok(())
            }
            Command::PcbCreateGroup { name, members } => {
                self.pcb.groups.push(PcbGroup {
                    uuid: Uuid::new_v4().to_string(),
                    name: name.clone(),
                    members: members.clone(),
                });
                self.pcb.dirty = true;
                diff.added_items.push(format!("PcbGroup {}", name));
                Ok(())
            }
            Command::PcbSwapPads {
                reference,
                pad_a,
                pad_b,
            } => {
                let fp = self
                    .pcb
                    .footprints
                    .iter_mut()
                    .find(|f| &f.reference == reference)
                    .ok_or_else(|| format!("Footprint '{}' not found", reference))?;
                let ia = fp
                    .pads
                    .iter()
                    .position(|p| &p.number == pad_a)
                    .ok_or_else(|| format!("Pad '{}' not found on {}", pad_a, reference))?;
                let ib = fp
                    .pads
                    .iter()
                    .position(|p| &p.number == pad_b)
                    .ok_or_else(|| format!("Pad '{}' not found on {}", pad_b, reference))?;
                let (na, nna) = (fp.pads[ia].net_id, fp.pads[ia].net_name.clone());
                let (nb, nnb) = (fp.pads[ib].net_id, fp.pads[ib].net_name.clone());
                fp.pads[ia].net_id = nb;
                fp.pads[ia].net_name = nnb;
                fp.pads[ib].net_id = na;
                fp.pads[ib].net_name = nna;
                fp.dirty = true;
                fp.raw_sexpr = None;
                self.pcb.dirty = true;
                diff.modified_items
                    .push(format!("Swapped pads {}:{} <-> {}:{}", reference, pad_a, reference, pad_b));
                Ok(())
            }
            Command::UpdatePcbFromSchematic => {
                let changed = self.pcb.sync_from_schematic(&self.schematic);
                diff.modified_items
                    .push(format!("Synced {} items from schematic to PCB", changed));
                Ok(())
            }
            Command::SetTitleBlock {
                title,
                rev,
                company,
                date,
            } => {
                if let Some(t) = title {
                    self.schematic.title = t.clone();
                    self.pcb.title = t.clone();
                }
                if let Some(r) = rev {
                    self.schematic.rev = r.clone();
                }
                if let Some(c) = company {
                    self.schematic.company = c.clone();
                }
                if let Some(d) = date {
                    self.schematic.date = d.clone();
                }
                self.schematic.dirty = true;
                self.pcb.dirty = true;
                diff.modified_items.push("Updated Title Block".into());
                Ok(())
            }
            Command::SetActiveVariant { variant_name } => {
                self.project.active_variant = variant_name.clone();
                self.project.dirty = true;
                diff.modified_items
                    .push(format!("Active variant = {:?}", variant_name));
                Ok(())
            }
            Command::SetVariantOverride {
                variant_name,
                reference,
                dnp,
                value,
                footprint,
            } => {
                let var = if let Some(v) = self
                    .project
                    .variants
                    .iter_mut()
                    .find(|v| &v.name == variant_name)
                {
                    v
                } else {
                    self.project
                        .variants
                        .push(DesignVariant::new(variant_name.clone(), "Custom variant"));
                    self.project.variants.last_mut().unwrap()
                };
                let entry = var
                    .overrides
                    .entry(reference.clone())
                    .or_insert_with(VariantComponentOverride::default);
                if let Some(d) = dnp {
                    entry.dnp = Some(*d);
                }
                if let Some(v) = value {
                    entry.value = Some(v.clone());
                }
                if let Some(fp) = footprint {
                    entry.footprint = Some(fp.clone());
                }
                self.project.dirty = true;
                diff.modified_items
                    .push(format!("Variant {} override on {}", variant_name, reference));
                Ok(())
            }
            Command::SetStackupPreset { preset } => {
                self.pcb.stackup = match preset.as_str() {
                    "4layer" | "jlc7628" => StackupConfig::four_layer_jlc7628(),
                    _ => StackupConfig::two_layer_fr4(),
                };
                if preset == "4layer" || preset == "jlc7628" {
                    if !self.pcb.layers.iter().any(|l| l.name == "In1.Cu") {
                        self.pcb.layers.insert(
                            1,
                            crate::pcb::BoardLayerDef {
                                id: 4,
                                name: "In1.Cu".into(),
                                layer_type: "signal".into(),
                                alias: None,
                            },
                        );
                        self.pcb.layers.insert(
                            2,
                            crate::pcb::BoardLayerDef {
                                id: 6,
                                name: "In2.Cu".into(),
                                layer_type: "signal".into(),
                                alias: None,
                            },
                        );
                    }
                }
                self.pcb.dirty = true;
                diff.modified_items
                    .push(format!("Applied stackup preset {}", self.pcb.stackup.preset_name));
                Ok(())
            }
            Command::UpsertTuningProfile { profile } => {
                if let Some(existing) = self
                    .project
                    .tuning_profiles
                    .iter_mut()
                    .find(|p| p.name == profile.name)
                {
                    *existing = profile.clone();
                } else {
                    self.project.tuning_profiles.push(profile.clone());
                }
                self.project.dirty = true;
                diff.modified_items
                    .push(format!("Tuning profile {}", profile.name));
                Ok(())
            }
        }
    }

    /// Compares two designs item-by-item (`biruni pcb diff` / `biruni sch diff` / Review Changes).
    pub fn diff_against(&self, other: &Engine) -> DiffSummary {
        let mut out = DiffSummary::default();
        let a_fps: BTreeMap<&str, &Footprint> = self
            .pcb
            .footprints
            .iter()
            .map(|f| (f.reference.as_str(), f))
            .collect();
        let b_fps: BTreeMap<&str, &Footprint> = other
            .pcb
            .footprints
            .iter()
            .map(|f| (f.reference.as_str(), f))
            .collect();

        for (r, fb) in &b_fps {
            match a_fps.get(r) {
                None => out.added_items.push(format!("Footprint {} ({})", r, fb.value)),
                Some(fa) => {
                    if fa.at.dist(fb.at) > 1e-4
                        || (fa.rotation_deg - fb.rotation_deg).abs() > 1e-3
                        || fa.value != fb.value
                        || fa.dnp != fb.dnp
                        || fa.layer != fb.layer
                    {
                        out.modified_items.push(format!(
                            "Footprint {}: ({:.2},{:.2}) {} -> ({:.2},{:.2}) {} (val '{}'->'{}', dnp {}->{})",
                            r, fa.at.x, fa.at.y, fa.layer, fb.at.x, fb.at.y, fb.layer, fa.value, fb.value, fa.dnp, fb.dnp
                        ));
                    }
                }
            }
        }
        for r in a_fps.keys() {
            if !b_fps.contains_key(r) {
                out.deleted_items.push(format!("Footprint {}", r));
            }
        }
        if self.pcb.tracks.len() != other.pcb.tracks.len() {
            out.modified_items.push(format!(
                "Track count: {} -> {}",
                self.pcb.tracks.len(),
                other.pcb.tracks.len()
            ));
        }
        if self.schematic.symbols.len() != other.schematic.symbols.len() {
            out.modified_items.push(format!(
                "Schematic symbols: {} -> {}",
                self.schematic.symbols.len(),
                other.schematic.symbols.len()
            ));
        }
        out
    }
}

fn resolve_project_paths(
    path: &Path,
) -> Result<(Option<PathBuf>, Option<PathBuf>, Option<PathBuf>), String> {
    if !path.exists() {
        return Err(format!("Path does not exist: {}", path.display()));
    }
    if path.is_dir() {
        if let Ok(entries) = std::fs::read_dir(path) {
            for e in entries.flatten() {
                let p = e.path();
                if p.extension().and_then(|s| s.to_str()) == Some("kicad_pro") {
                    return resolve_project_paths(&p);
                }
            }
            for e in std::fs::read_dir(path).map_err(|e| e.to_string())?.flatten() {
                let p = e.path();
                if matches!(
                    p.extension().and_then(|s| s.to_str()),
                    Some("kicad_pcb" | "kicad_sch")
                ) {
                    return resolve_project_paths(&p);
                }
            }
        }
        return Err(format!("No KiCad project files found in {}", path.display()));
    }

    let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("");
    match ext {
        "kicad_pro" => {
            let sch = path.with_extension("kicad_sch");
            let pcb = path.with_extension("kicad_pcb");
            Ok((
                Some(path.to_path_buf()),
                sch.exists().then_some(sch),
                pcb.exists().then_some(pcb),
            ))
        }
        "kicad_pcb" => {
            let pro = path.with_extension("kicad_pro");
            let sch = path.with_extension("kicad_sch");
            Ok((
                pro.exists().then_some(pro),
                sch.exists().then_some(sch),
                Some(path.to_path_buf()),
            ))
        }
        "kicad_sch" => {
            let pro = path.with_extension("kicad_pro");
            let pcb = path.with_extension("kicad_pcb");
            Ok((
                pro.exists().then_some(pro),
                Some(path.to_path_buf()),
                pcb.exists().then_some(pcb),
            ))
        }
        _ => Err(format!("Unsupported KiCad file extension: {}", path.display())),
    }
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dst).map_err(|e| e.to_string())?;
    for entry in std::fs::read_dir(src).map_err(|e| e.to_string())?.flatten() {
        let p = entry.path();
        let target = dst.join(entry.file_name());
        if p.is_dir() {
            copy_dir_recursive(&p, &target)?;
        } else {
            std::fs::copy(&p, &target).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}
