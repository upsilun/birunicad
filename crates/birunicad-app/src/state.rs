use biruni_ax::{
    run_blender_bridge, run_fab_bundle_plugin, run_lcsc_import, run_panelizer, run_via_stitching,
};
use biruni_checks::{DrcReport, ErcReport, GraphicalRule, RuleSet, run_drc, run_erc};
use biruni_engine::sch::LabelKind;
use biruni_engine::{Command, Engine, Transaction, V2};
use biruni_fab::{
    BomRow, FabPreset, GerberDocument, build_bom, export_layer_gerber_x2, parse_gerber,
};
use biruni_render::{Appearance, LayerPalette};
use biruni_router::{AutorouteOptions, autoroute_board, fill_all_zones, tune_net};
use biruni_sim::{SimResult, run_simulation};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrimaryView {
    Schematic,
    Board,
    Studio3D,
    Libraries,
    Gerber,
    Assembly,
}

impl PrimaryView {
    pub const ALL: [PrimaryView; 6] = [
        Self::Schematic,
        Self::Board,
        Self::Studio3D,
        Self::Libraries,
        Self::Gerber,
        Self::Assembly,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Schematic => "Schematic",
            Self::Board => "Board",
            Self::Studio3D => "3D Studio",
            Self::Libraries => "Libraries",
            Self::Gerber => "Gerber",
            Self::Assembly => "Assembly",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitMode {
    Single,
    SchAndBoard,
    BoardAnd3D,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveTool {
    Select,
    Lasso,
    PlaceSymbol,
    DrawWire,
    DrawBus,
    PlaceLabel,
    PlaceNoConnect,
    RouteTrack,
    RouteDiffPair,
    TuneTrack,
    PlaceVia,
    DrawZone,
}

impl ActiveTool {
    pub fn label(self) -> &'static str {
        match self {
            Self::Select => "Select",
            Self::Lasso => "Lasso",
            Self::PlaceSymbol => "Symbol (A)",
            Self::DrawWire => "Wire (W)",
            Self::DrawBus => "Bus (B)",
            Self::PlaceLabel => "Label (L)",
            Self::PlaceNoConnect => "No-Conn (Q)",
            Self::RouteTrack => "Route (X)",
            Self::RouteDiffPair => "Diff Pair (6)",
            Self::TuneTrack => "Tune (7)",
            Self::PlaceVia => "Via (V)",
            Self::DrawZone => "Zone",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RightDockTab {
    Checks,
    Rules,
    Simulator,
    Plugins,
}

#[derive(Debug, Clone)]
pub struct Camera2D {
    pub center: V2,
    pub zoom_px_per_mm: f32,
    pub initialized: bool,
}

impl Default for Camera2D {
    fn default() -> Self {
        Self {
            center: V2::new(110.0, 90.0),
            zoom_px_per_mm: 7.0,
            initialized: false,
        }
    }
}

pub struct BiruniAppState {
    pub tabs: Vec<Engine>,
    pub active_tab: usize,
    pub view: PrimaryView,
    pub split_mode: SplitMode,
    pub tool: ActiveTool,
    pub appearance: Appearance,
    pub layer_palette: LayerPalette,

    pub sch_cam: Camera2D,
    pub pcb_cam: Camera2D,
    pub gerber_cam: Camera2D,
    pub cam_3d_yaw: f64,
    pub cam_3d_pitch: f64,
    pub cam_3d_zoom: f64,

    /// Currently viewed sub-sheet index (`None` = root schematic, `Some(i)` = `sheets[i]`)
    pub active_subsheet: Option<usize>,

    pub active_pcb_layer: String,
    pub hidden_layers: BTreeSet<String>,
    pub show_ratsnest: bool,
    pub show_hop_overs: bool,
    pub grid_step_mm: f64,
    pub route_width_mm: f64,
    pub route_posture_straight: bool,
    pub target_z0_ohm: f64,

    // Cross-probed selection
    pub selected_refs: BTreeSet<String>,
    pub selected_net: Option<String>,
    pub hovered_net: Option<String>,
    pub cursor_world: V2,

    // Interactive drawing in-progress state
    pub pending_anchor: Option<V2>,
    pub zone_draft_pts: Vec<V2>,
    pub lasso_trail: Vec<V2>,
    pub dragging_item: Option<String>,

    // Symbol / Label placement config
    pub place_lib_id: String,
    pub place_label_text: String,
    pub place_label_kind: LabelKind,
    pub place_local_power: bool,

    // Checks, Rules, Simulation
    pub right_dock_open: bool,
    pub right_dock_tab: RightDockTab,
    pub rules: RuleSet,
    pub new_rule_draft: GraphicalRule,
    pub drc_report: DrcReport,
    pub erc_report: ErcReport,

    pub spice_command: String,
    pub last_sim_result: Option<SimResult>,

    // Library Editor & CSV Pin Table state
    pub lib_search_query: String,
    pub selected_lib_symbol_id: String,
    pub csv_pin_buffer: String,
    pub lib_footprint_query: String,

    // Gerber Viewer state
    pub active_gerber_layer: String,
    pub cached_gerbers: BTreeMap<String, GerberDocument>,

    // Assembly Workbench state
    pub soldered_refs: BTreeSet<String>,
    pub assembly_filter_side: String,

    // Command Palette (Ctrl+K) & Agent Bar (Ctrl+J)
    pub palette_open: bool,
    pub palette_query: String,
    pub agent_bar_open: bool,
    pub agent_review_mode: bool,
    pub agent_prompt: String,

    // Plugin dialog inputs
    pub stitch_net: String,
    pub stitch_pitch_mm: f64,
    pub panel_cols: usize,
    pub panel_rows: usize,
    pub lcsc_code: String,
    pub lcsc_ref: String,
    pub lcsc_val: String,
    pub tune_target_ps: f64,
    pub tune_use_time_domain: bool,

    // Customizable toolbar visibility
    pub show_extended_toolbar: bool,
    pub status_toast: String,
}

impl BiruniAppState {
    pub fn new(initial_engine: Engine) -> Self {
        let mut s = Self {
            tabs: vec![initial_engine],
            active_tab: 0,
            view: PrimaryView::Board,
            split_mode: SplitMode::Single,
            tool: ActiveTool::Select,
            appearance: Appearance::Porcelain,
            layer_palette: LayerPalette::Biruni,
            sch_cam: Camera2D::default(),
            pcb_cam: Camera2D::default(),
            gerber_cam: Camera2D::default(),
            cam_3d_yaw: -34.0,
            cam_3d_pitch: 52.0,
            cam_3d_zoom: 1.0,
            active_subsheet: None,
            active_pcb_layer: "F.Cu".into(),
            hidden_layers: BTreeSet::new(),
            show_ratsnest: true,
            show_hop_overs: true,
            grid_step_mm: 0.5,
            route_width_mm: 0.25,
            route_posture_straight: true,
            target_z0_ohm: 50.0,
            selected_refs: BTreeSet::new(),
            selected_net: None,
            hovered_net: None,
            cursor_world: V2::ZERO,
            pending_anchor: None,
            zone_draft_pts: Vec::new(),
            lasso_trail: Vec::new(),
            dragging_item: None,
            place_lib_id: "Device:R".into(),
            place_label_text: "NET_CLK".into(),
            place_label_kind: LabelKind::Local,
            place_local_power: false,
            right_dock_open: true,
            right_dock_tab: RightDockTab::Checks,
            rules: RuleSet::default(),
            new_rule_draft: GraphicalRule::default(),
            drc_report: DrcReport::default(),
            erc_report: ErcReport::default(),
            spice_command: ".tran 20u 10m".into(),
            last_sim_result: None,
            lib_search_query: String::new(),
            selected_lib_symbol_id: "Regulator_Linear:L7805".into(),
            csv_pin_buffer: String::new(),
            lib_footprint_query: "0603".into(),
            active_gerber_layer: "F.Cu".into(),
            cached_gerbers: BTreeMap::new(),
            soldered_refs: BTreeSet::new(),
            assembly_filter_side: "All".into(),
            palette_open: false,
            palette_query: String::new(),
            agent_bar_open: false,
            agent_review_mode: true,
            agent_prompt: String::new(),
            stitch_net: "GND".into(),
            stitch_pitch_mm: 4.0,
            panel_cols: 2,
            panel_rows: 2,
            lcsc_code: "C25804".into(),
            lcsc_ref: "R10".into(),
            lcsc_val: "10k".into(),
            tune_target_ps: 180.0,
            tune_use_time_domain: true,
            show_extended_toolbar: true,
            status_toast: "Ready — Press Ctrl+K for Command Palette, Ctrl+J for Agent Review".into(),
        };
        s.refresh_checks();
        s.refresh_csv_buffer();
        s
    }

    pub fn engine(&self) -> &Engine {
        &self.tabs[self.active_tab]
    }

    pub fn engine_mut(&mut self) -> &mut Engine {
        &mut self.tabs[self.active_tab]
    }

    pub fn demo_copies_dir() -> PathBuf {
        if let Ok(env_dir) = std::env::var("BIRUNI_WORK_DIR") {
            return PathBuf::from(env_dir).join("demo-copies");
        }
        let k_build = PathBuf::from("K:/birunicad-build");
        if k_build.exists() {
            return k_build.join("demo-copies");
        }
        std::env::temp_dir().join("birunicad").join("demo-copies")
    }

    pub fn work_output_dir(&self) -> PathBuf {
        if let Ok(env_dir) = std::env::var("BIRUNI_WORK_DIR") {
            return PathBuf::from(env_dir);
        }
        if let Some(p) = &self.engine().project.pro_path {
            if let Some(parent) = p.parent() {
                return parent.join("biruni-exports");
            }
        }
        let k_build = PathBuf::from("K:/birunicad-build/exports");
        if PathBuf::from("K:/birunicad-build").exists() {
            return k_build;
        }
        std::env::temp_dir().join("birunicad").join("exports")
    }

    pub fn refresh_checks(&mut self) {
        let eng = &self.tabs[self.active_tab];
        let mut eff_rules = RuleSet::from_project(&eng.project);
        eff_rules.graphical_rules = self.rules.graphical_rules.clone();
        self.drc_report = run_drc(&eng.pcb, &eng.project, &eff_rules);
        self.erc_report = run_erc(&eng.schematic);
    }

    pub fn refresh_gerbers(&mut self) {
        self.cached_gerbers.clear();
        let eng = &self.tabs[self.active_tab];
        let mut layers = eng.pcb.copper_layers();
        for extra in ["F.SilkS", "B.SilkS", "F.Mask", "B.Mask", "Edge.Cuts"] {
            layers.push(extra.into());
        }
        for l in layers {
            let gbr = export_layer_gerber_x2(&eng.pcb, &l);
            self.cached_gerbers.insert(l.clone(), parse_gerber(&l, &gbr));
        }
    }

    pub fn refresh_csv_buffer(&mut self) {
        let id = self.selected_lib_symbol_id.clone();
        let sym_opt = self
            .engine()
            .schematic
            .resolve_lib_symbol(&id)
            .cloned()
            .or_else(|| self.engine_mut().libraries.get_symbol(&id));
        if let Some(sym) = sym_opt {
            self.csv_pin_buffer = sym.export_pins_csv();
        }
    }

    /// Selects a component reference and cross-probes cameras across Schematic and Board!
    pub fn select_and_cross_probe(&mut self, reference: &str, fly_camera: bool) {
        self.selected_refs.clear();
        self.selected_refs.insert(reference.to_string());
        if fly_camera {
            let eng = &self.tabs[self.active_tab];
            if let Some(fp) = eng.pcb.footprints.iter().find(|f| f.reference == reference) {
                self.pcb_cam.center = fp.at;
                self.pcb_cam.initialized = true;
            }
            if let Some(sym) = eng
                .schematic
                .symbols
                .iter()
                .find(|s| s.reference() == reference)
            {
                self.sch_cam.center = sym.at;
                self.sch_cam.initialized = true;
            }
        }
    }

    pub fn current_bom(&self) -> Vec<BomRow> {
        let eng = self.engine();
        build_bom(&eng.schematic, &eng.pcb, &eng.project)
    }

    pub fn run_autorouter_action(&mut self) {
        let res = autoroute_board(&self.engine().pcb, &AutorouteOptions::default());
        if res.added_tracks.is_empty() {
            self.status_toast = if res.failed_connections == 0 {
                "Board has 0 unrouted connections!".into()
            } else {
                format!("Autorouter could not route {} connections", res.failed_connections)
            };
            return;
        }
        let mut cmds = vec![Command::PcbAddTrackBatch {
            tracks: res.added_tracks,
            replace_net_ids: Vec::new(),
        }];
        for v in &res.added_vias {
            let net_name = self.engine().pcb.net_name(v.net_id).to_string();
            cmds.push(Command::PcbAddVia {
                at: v.at,
                size: v.size,
                drill: v.drill,
                layers: v.layers.clone(),
                net_name,
            });
        }
        let msg = format!(
            "Autorouted {} connections ({} open), {:.1} mm copper",
            res.routed_connections, res.failed_connections, res.total_routed_length_mm
        );
        let _ = self.engine_mut().apply(Transaction::human("Autoroute board", cmds));
        self.refresh_checks();
        self.status_toast = msg;
    }

    pub fn run_fill_zones_action(&mut self) {
        let stats = fill_all_zones(&mut self.engine_mut().pcb);
        self.refresh_checks();
        self.status_toast = format!(
            "Filled {} copper zones ({} polygons, {} isolated islands removed)",
            stats.zones_filled, stats.polygons_generated, stats.islands_removed
        );
    }

    pub fn run_spice_action(&mut self) {
        let cmd = self.spice_command.clone();
        match run_simulation(&self.engine().schematic, &cmd) {
            Ok(res) => {
                self.status_toast = format!(
                    "SPICE complete ({}) — {} waveforms",
                    res.engine_used,
                    res.traces.len()
                );
                self.last_sim_result = Some(res);
                self.right_dock_open = true;
                self.right_dock_tab = RightDockTab::Simulator;
            }
            Err(e) => {
                self.status_toast = format!("SPICE error: {}", e);
            }
        }
    }

    /// Executes or proposes a natural-language / structured prompt from the Ctrl+J Agent Bar!
    pub fn submit_agent_prompt(&mut self) {
        let prompt = self.agent_prompt.trim().to_string();
        if prompt.is_empty() {
            return;
        }
        let low = prompt.to_ascii_lowercase();
        let review = self.agent_review_mode;

        // Parse common hardware engineering agent intents directly into typed Engine transactions!
        if low.contains("dnp") {
            let target_ref = self
                .engine()
                .pcb
                .footprints
                .iter()
                .find(|f| {
                    low.split_whitespace()
                        .any(|w| w.eq_ignore_ascii_case(&f.reference))
                })
                .map(|f| f.reference.clone())
                .or_else(|| self.selected_refs.iter().next().cloned())
                .unwrap_or_else(|| "U1".into());
            let set_val = !low.contains("unset") && !low.contains("false") && !low.contains("no");
            let tx = Transaction::agent(
                "Biruni-Agent",
                format!("Set {}.dnp = {}", target_ref, set_val),
                vec![Command::PcbSetFootprintDnp {
                    reference: target_ref.clone(),
                    dnp: set_val,
                }],
            );
            self.dispatch_agent_tx(tx, review);
        } else if low.contains("autoroute") || low.contains("route all") {
            let res = autoroute_board(&self.engine().pcb, &AutorouteOptions::default());
            let tx = Transaction::agent(
                "Biruni-Agent",
                format!("Autoroute {} nets ({:.1} mm)", res.routed_connections, res.total_routed_length_mm),
                vec![Command::PcbAddTrackBatch {
                    tracks: res.added_tracks,
                    replace_net_ids: Vec::new(),
                }],
            );
            self.dispatch_agent_tx(tx, review);
        } else if low.contains("4-layer") || low.contains("4 layer") || low.contains("7628") {
            let tx = Transaction::agent(
                "Biruni-Agent",
                "Upgrade stackup to 4-Layer JLCPCB 7628 Impedance Controlled",
                vec![Command::SetStackupPreset {
                    preset: "jlc7628".into(),
                }],
            );
            self.dispatch_agent_tx(tx, review);
        } else if low.contains("stitch") {
            let pitch = self.stitch_pitch_mm;
            let net = self.stitch_net.clone();
            match run_via_stitching(self.engine_mut(), &net, pitch, 0.6, 0.3) {
                Ok(rep) => {
                    self.refresh_checks();
                    self.status_toast = rep.summary;
                }
                Err(e) => self.status_toast = e,
            }
        } else if low.contains("tune") {
            let net = self
                .selected_net
                .clone()
                .unwrap_or_else(|| "VCC".into());
            let target = self.tune_target_ps;
            let use_td = self.tune_use_time_domain;
            match tune_net(&self.engine().pcb, &net, use_td, target, 2.0, 0.8) {
                Ok(out) => {
                    let tx = Transaction::agent(
                        "Biruni-Agent",
                        format!(
                            "Tune '{}' -> {:.1} ps ({:.2} mm)",
                            net, out.final_delay_ps, out.final_length_mm
                        ),
                        vec![Command::PcbAddTrackBatch {
                            tracks: out.replacement_tracks,
                            replace_net_ids: vec![out.net_id],
                        }],
                    );
                    self.dispatch_agent_tx(tx, review);
                }
                Err(e) => self.status_toast = e,
            }
        } else if low.contains("annotate") {
            let tx = Transaction::agent(
                "Biruni-Agent",
                "Auto-annotate schematic symbols",
                vec![Command::SchAnnotate],
            );
            self.dispatch_agent_tx(tx, review);
        } else if low.contains("sync") || low.contains("update pcb") {
            let tx = Transaction::agent(
                "Biruni-Agent",
                "Forward-annotate Schematic to PCB",
                vec![Command::UpdatePcbFromSchematic],
            );
            self.dispatch_agent_tx(tx, review);
        } else {
            self.status_toast =
                "Agent supports: 'mark <REF> DNP', 'autoroute', '4-layer 7628 stackup', 'stitch vias', 'tune', 'annotate', 'sync pcb'".into();
        }
        self.agent_prompt.clear();
    }

    fn dispatch_agent_tx(&mut self, tx: Transaction, review_mode: bool) {
        if review_mode {
            let pid = self.engine_mut().propose(tx);
            self.status_toast = format!("Proposal #{} queued for Review — Accept or Reject in Agent Bar", pid);
        } else {
            match self.engine_mut().apply(tx) {
                Ok(ap) => {
                    self.refresh_checks();
                    self.status_toast = format!("Agent applied: {}", ap.label);
                }
                Err(e) => self.status_toast = format!("Agent transaction rejected: {}", e.reason),
            }
        }
    }

    pub fn trigger_plugin(&mut self, plugin_id: &str) {
        match plugin_id {
            "plugin.via_stitching" => {
                let net = self.stitch_net.clone();
                let pitch = self.stitch_pitch_mm;
                match run_via_stitching(self.engine_mut(), &net, pitch, 0.6, 0.3) {
                    Ok(r) => {
                        self.refresh_checks();
                        self.status_toast = r.summary;
                    }
                    Err(e) => self.status_toast = e,
                }
            }
            "plugin.panelizer" => {
                let (c, r) = (self.panel_cols, self.panel_rows);
                match run_panelizer(self.engine_mut(), c, r, 3.0) {
                    Ok(rep) => {
                        self.refresh_checks();
                        self.status_toast = rep.summary;
                    }
                    Err(e) => self.status_toast = e,
                }
            }
            "plugin.lcsc_import" => {
                let (code, r, val) = (
                    self.lcsc_code.clone(),
                    self.lcsc_ref.clone(),
                    self.lcsc_val.clone(),
                );
                let pos = self.sch_cam.center;
                match run_lcsc_import(self.engine_mut(), &code, &r, &val, "0603", pos) {
                    Ok(rep) => {
                        self.refresh_checks();
                        self.status_toast = rep.summary;
                    }
                    Err(e) => self.status_toast = e,
                }
            }
            "plugin.fab_bundle" => {
                let dir = self.work_output_dir();
                let _ = std::fs::create_dir_all(&dir);
                let out = dir.join(format!("{}_JLCPCB_Fab.zip", self.engine().project.name));
                match run_fab_bundle_plugin(self.engine(), FabPreset::Jlcpcb, &out) {
                    Ok(rep) => self.status_toast = rep.summary,
                    Err(e) => self.status_toast = e,
                }
            }
            "plugin.open_in_blender" => {
                let dir = self
                    .work_output_dir()
                    .join(format!("blender_{}", self.engine().project.name));
                match run_blender_bridge(self.engine(), &dir) {
                    Ok(rep) => self.status_toast = rep.summary,
                    Err(e) => self.status_toast = e,
                }
            }
            _ => {}
        }
    }
}
