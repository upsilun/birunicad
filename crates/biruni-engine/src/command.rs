use crate::geom::V2;
use crate::pcb::{FilledZonePoly, TrackSegment};
use crate::project::TuningProfile;
use crate::sch::LabelKind;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Author {
    Human,
    Agent { name: String },
}

impl Author {
    pub fn display_name(&self) -> String {
        match self {
            Author::Human => "Human".to_string(),
            Author::Agent { name } => format!("Agent ({})", name),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Transaction {
    pub label: String,
    pub author: Author,
    pub commands: Vec<Command>,
}

impl Transaction {
    pub fn human(label: impl Into<String>, commands: Vec<Command>) -> Self {
        Self {
            label: label.into(),
            author: Author::Human,
            commands,
        }
    }

    pub fn agent(agent_name: impl Into<String>, label: impl Into<String>, commands: Vec<Command>) -> Self {
        Self {
            label: label.into(),
            author: Author::Agent {
                name: agent_name.into(),
            },
            commands,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Command {
    // Schematic commands
    SchPlaceSymbol {
        lib_id: String,
        reference: String,
        value: String,
        footprint: String,
        at: V2,
        rotation_deg: f64,
        unit: u32,
        body_style: u32,
        local_power: bool,
    },
    SchMoveItem {
        uuid: String,
        to: V2,
    },
    SchRotateSymbol {
        uuid: String,
        delta_deg: f64,
    },
    SchMirrorSymbol {
        uuid: String,
        axis_x: bool,
    },
    SchDeleteItem {
        uuid: String,
    },
    SchSetSymbolProperty {
        reference_or_uuid: String,
        key: String,
        value: String,
    },
    SchSetSymbolDnp {
        reference_or_uuid: String,
        dnp: bool,
    },
    SchToggleBodyStyle {
        reference_or_uuid: String,
    },
    SchSetLocalPower {
        reference_or_uuid: String,
        local: bool,
    },
    SchAddWire {
        start: V2,
        end: V2,
        is_bus: bool,
    },
    SchAddJunction {
        at: V2,
    },
    SchAddNoConnect {
        at: V2,
    },
    SchAddLabel {
        text: String,
        kind: LabelKind,
        at: V2,
        angle_deg: f64,
    },
    SchCreateGroup {
        name: String,
        members: Vec<String>,
    },
    SchAnnotate,
    SchSwapUnits {
        ref_a: String,
        ref_b: String,
    },

    // PCB commands
    PcbPlaceFootprint {
        reference: String,
        value: String,
        lib_id: String,
        at: V2,
        rotation_deg: f64,
        layer: String,
    },
    PcbMoveFootprint {
        reference: String,
        to: V2,
    },
    PcbRotateFootprint {
        reference: String,
        delta_deg: f64,
    },
    PcbFlipFootprint {
        reference: String,
    },
    PcbSetFootprintDnp {
        reference: String,
        dnp: bool,
    },
    PcbDeleteItem {
        uuid: String,
    },
    PcbAddTrack {
        start: V2,
        end: V2,
        width: f64,
        layer: String,
        net_name: String,
    },
    PcbAddTrackBatch {
        tracks: Vec<TrackSegment>,
        replace_net_ids: Vec<u32>,
    },
    PcbAddVia {
        at: V2,
        size: f64,
        drill: f64,
        layers: (String, String),
        net_name: String,
    },
    PcbAddZone {
        net_name: String,
        layer: String,
        outline: Vec<V2>,
        clearance: f64,
        priority: u32,
    },
    PcbSetZoneFills {
        zone_uuid: String,
        filled_polygons: Vec<FilledZonePoly>,
    },
    PcbSetBoardOutlineRect {
        min: V2,
        max: V2,
    },
    PcbAddGraphicLine {
        start: V2,
        end: V2,
        width: f64,
        layer: String,
    },
    PcbAddGraphicText {
        text: String,
        at: V2,
        size: f64,
        layer: String,
    },
    PcbCreateGroup {
        name: String,
        members: Vec<String>,
    },
    PcbSwapPads {
        reference: String,
        pad_a: String,
        pad_b: String,
    },

    // Cross-editor & Project commands
    UpdatePcbFromSchematic,
    SetTitleBlock {
        title: Option<String>,
        rev: Option<String>,
        company: Option<String>,
        date: Option<String>,
    },
    SetActiveVariant {
        variant_name: Option<String>,
    },
    SetVariantOverride {
        variant_name: String,
        reference: String,
        dnp: Option<bool>,
        value: Option<String>,
        footprint: Option<String>,
    },
    SetStackupPreset {
        preset: String,
    },
    UpsertTuningProfile {
        profile: TuningProfile,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommandSpec {
    pub name: &'static str,
    pub category: &'static str,
    pub summary: &'static str,
    pub hotkey: Option<&'static str>,
}

pub fn command_registry() -> &'static [CommandSpec] {
    &[
        CommandSpec { name: "sch.place_symbol", category: "Schematic", summary: "Place a symbol from library onto sheet", hotkey: Some("A") },
        CommandSpec { name: "sch.add_wire", category: "Schematic", summary: "Draw an electrical wire segment", hotkey: Some("W") },
        CommandSpec { name: "sch.add_bus", category: "Schematic", summary: "Draw a multi-signal bus segment", hotkey: Some("B") },
        CommandSpec { name: "sch.add_label", category: "Schematic", summary: "Place a local, global, or hierarchical net label", hotkey: Some("L") },
        CommandSpec { name: "sch.add_no_connect", category: "Schematic", summary: "Place a no-connect (X) flag on an unused pin", hotkey: Some("Q") },
        CommandSpec { name: "sch.toggle_body_style", category: "Schematic", summary: "Toggle KiCad 10 alternate / DeMorgan symbol body style", hotkey: None },
        CommandSpec { name: "sch.set_local_power", category: "Schematic", summary: "Toggle KiCad 10 sheet-local power symbol isolation", hotkey: None },
        CommandSpec { name: "sch.create_group", category: "Schematic", summary: "Group selected schematic items (KiCad 10)", hotkey: Some("Ctrl+G") },
        CommandSpec { name: "sch.annotate", category: "Schematic", summary: "Auto-annotate unnumbered schematic references", hotkey: None },
        CommandSpec { name: "pcb.route_track", category: "Board", summary: "Interactive 45-degree track routing with live Z0 & delay readout", hotkey: Some("X") },
        CommandSpec { name: "pcb.route_diff_pair", category: "Board", summary: "Route coupled differential pair traces", hotkey: Some("6") },
        CommandSpec { name: "pcb.tune_time_domain", category: "Board", summary: "KiCad 10 Time-Domain & Length serpentine track tuning", hotkey: Some("7") },
        CommandSpec { name: "pcb.add_via", category: "Board", summary: "Place a through-hole, blind/buried, or micro via", hotkey: Some("V") },
        CommandSpec { name: "pcb.fill_zones", category: "Board", summary: "Refill all copper pour zones with thermal reliefs & island removal", hotkey: Some("B") },
        CommandSpec { name: "pcb.autoroute", category: "Board", summary: "Run batch A* multi-layer autorouter on unrouted ratsnest", hotkey: Some("Ctrl+Shift+A") },
        CommandSpec { name: "pcb.swap_pads", category: "Board", summary: "KiCad 10 pin/pad swapping with net update", hotkey: Some("S") },
        CommandSpec { name: "pcb.update_from_sch", category: "Sync", summary: "Forward-annotate schematic netlist & footprints to PCB", hotkey: Some("F8") },
        CommandSpec { name: "checks.run_all", category: "Checks", summary: "Run full DRC and ERC checks with suggested fixes", hotkey: Some("F5") },
        CommandSpec { name: "sim.run_spice", category: "Simulation", summary: "Run SPICE simulation (ngspice / built-in MNA solver)", hotkey: Some("F9") },
        CommandSpec { name: "project.set_variant", category: "Variants", summary: "Switch active KiCad 10 Design Variant", hotkey: None },
        CommandSpec { name: "plugin.via_stitching", category: "Plugin", summary: "Stitch ground copper zones with a clearance-checked via grid", hotkey: None },
        CommandSpec { name: "plugin.panelizer", category: "Plugin", summary: "Panelize PCB into N×M manufacturing array with mouse-bites & fiducials", hotkey: None },
        CommandSpec { name: "plugin.lcsc_import", category: "Plugin", summary: "Import component symbol & footprint by LCSC part number", hotkey: None },
        CommandSpec { name: "plugin.fab_bundle", category: "Plugin", summary: "Export ready-to-order JLCPCB / PCBWay / OSH Park ZIP fab bundle", hotkey: None },
        CommandSpec { name: "plugin.open_in_blender", category: "Plugin", summary: "Export 3D STEP + studio script for Blender", hotkey: None },
    ]
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DiffSummary {
    pub added_items: Vec<String>,
    pub modified_items: Vec<String>,
    pub deleted_items: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Applied {
    pub tx_id: u64,
    pub label: String,
    pub author: Author,
    pub diff: DiffSummary,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Rejected {
    pub command_index: usize,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentProposal {
    pub id: u64,
    pub transaction: Transaction,
    pub summary: String,
}
