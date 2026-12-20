use crate::studio3d::{GpuVertex3D, build_pcb_3d_scene_vertices};
use biruni_ax::{
    run_blender_bridge, run_fab_bundle_plugin, run_lcsc_import, run_panelizer, run_via_stitching,
};
use biruni_checks::{DrcReport, ErcReport, GraphicalRule, RuleSet, run_drc, run_erc};
use biruni_engine::geom::{BBox, V2, triangulate_polygon};
use biruni_engine::library::LibraryHit;
use biruni_engine::pcb::RatsnestLine;
use biruni_engine::sch::LabelKind;
use biruni_engine::{Command, Engine, Transaction};
use biruni_fab::{
    BomRow, DrillHit, FabPreset, GerberDocument, build_bom, collect_drill_hits,
    export_layer_gerber_x2, parse_gerber,
};
use biruni_render::{Appearance, LayerPalette};
use biruni_router::{AutorouteOptions, autoroute_board, fill_all_zones, tune_net};
use biruni_sim::{SimResult, run_simulation};
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrimaryView {
    Schematic,
    Board,
    Studio3D,
    Gerber,
    Libraries,
    Assembly,
}

impl PrimaryView {
    pub const ALL: [PrimaryView; 6] = [
        Self::Schematic,
        Self::Board,
        Self::Studio3D,
        Self::Gerber,
        Self::Libraries,
        Self::Assembly,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Schematic => "SCHEMATIC",
            Self::Board => "PCB LAYOUT",
            Self::Studio3D => "3D VIEWER",
            Self::Gerber => "GERBER CAM",
            Self::Libraries => "LIBRARIES",
            Self::Assembly => "BOM / ASSEMBLY",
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
    pub fn short_code(self) -> &'static str {
        match self {
            Self::Select => "SEL",
            Self::Lasso => "LAS",
            Self::PlaceSymbol => "SYM",
            Self::DrawWire => "WIR",
            Self::DrawBus => "BUS",
            Self::PlaceLabel => "LBL",
            Self::PlaceNoConnect => "N/C",
            Self::RouteTrack => "TRK",
            Self::RouteDiffPair => "DIF",
            Self::TuneTrack => "TUN",
            Self::PlaceVia => "VIA",
            Self::DrawZone => "ZON",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Select => "Select [Esc]",
            Self::Lasso => "Freeform Lasso",
            Self::PlaceSymbol => "Place Symbol [A]",
            Self::DrawWire => "Draw Wire [W]",
            Self::DrawBus => "Draw Bus [B]",
            Self::PlaceLabel => "Net Label [L]",
            Self::PlaceNoConnect => "No-Connect [Q]",
            Self::RouteTrack => "Route 45° Track [X]",
            Self::RouteDiffPair => "Route Diff Pair [6]",
            Self::TuneTrack => "Delay Tune [7]",
            Self::PlaceVia => "Place Via [V]",
            Self::DrawZone => "Copper Zone",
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

#[derive(Debug, Clone)]
pub struct CachedZoneMesh {
    pub layer: String,
    pub bbox: BBox,
    pub pts: Vec<V2>,
    pub tris: Vec<[u32; 3]>,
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
    pub cam_3d_pan: V2,

    pub active_subsheet: Option<usize>,

    pub active_pcb_layer: String,
    pub hidden_layers: BTreeSet<String>,
    pub show_ratsnest: bool,
    pub show_hop_overs: bool,
    pub show_zone_fills: bool,
    pub show_pad_nets: bool,
    pub units_mm: bool,
    pub grid_step_mm: f64,
    pub route_width_mm: f64,
    pub route_posture_straight: bool,

    // Cross-probed selection & CAD relative origin (`Space` key)
    pub selected_refs: BTreeSet<String>,
    pub selected_net: Option<String>,
    pub hovered_net: Option<String>,
    pub cursor_world: V2,
    pub relative_origin: V2,
    pub fps_smoothed: f32,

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
    pub left_dock_open: bool,
    pub right_dock_open: bool,
    pub right_dock_tab: RightDockTab,
    pub rules: RuleSet,
    pub new_rule_draft: GraphicalRule,
    pub drc_report: DrcReport,
    pub erc_report: ErcReport,

    pub spice_command: String,
    pub last_sim_result: Option<SimResult>,

    // Library Editor & CSV Pin Table state (with zero-disk-stall caches!)
    pub lib_search_query: String,
    pub selected_lib_symbol_id: String,
    pub csv_pin_buffer: String,
    pub lib_footprint_query: String,
    pub cached_sym_query: Option<String>,
    pub cached_sym_hits: Vec<LibraryHit>,
    pub cached_fp_query: Option<String>,
    pub cached_fp_hits: Vec<LibraryHit>,

    // Gerber X2 Multi-Layer CAM Viewer state
    pub active_gerber_layer: String,
    pub gerber_composite_mode: bool,
    pub gerber_visible_layers: BTreeSet<String>,
    pub show_gerber_source: bool,
    pub cached_gerbers: BTreeMap<String, GerberDocument>,
    pub cached_drill_hits: Vec<DrillHit>,

    // Zero-Lag 2D & 3D Geometry Caches
    pub cached_pcb_key: (usize, u64),
    pub cached_ratsnest: Vec<RatsnestLine>,
    pub cached_zone_meshes: Vec<CachedZoneMesh>,
    pub cached_sch_key: (usize, u64, Option<usize>),
    pub cached_hop_overs: Vec<(usize, V2)>,
    pub cached_3d_key: u64,
    pub cached_3d_vertices: Arc<Vec<GpuVertex3D>>,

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
            appearance: Appearance::Cold, // Industrial Dark Slate CAD Workstation default
            layer_palette: LayerPalette::Biruni,
            sch_cam: Camera2D::default(),
            pcb_cam: Camera2D::default(),
            gerber_cam: Camera2D::default(),
            cam_3d_yaw: -32.0,
            cam_3d_pitch: 46.0,
            cam_3d_zoom: 1.08,
            cam_3d_pan: V2::ZERO,
            active_subsheet: None,
            active_pcb_layer: "F.Cu".into(),
            hidden_layers: BTreeSet::new(),
            show_ratsnest: true,
            show_hop_overs: true,
            show_zone_fills: true,
            show_pad_nets: true,
            units_mm: true,
            grid_step_mm: 0.5,
            route_width_mm: 0.25,
            route_posture_straight: true,
            selected_refs: BTreeSet::new(),
            selected_net: None,
            hovered_net: None,
            cursor_world: V2::ZERO,
            relative_origin: V2::ZERO,
            fps_smoothed: 144.0,
            pending_anchor: None,
            zone_draft_pts: Vec::new(),
            lasso_trail: Vec::new(),
            dragging_item: None,
            place_lib_id: "Device:R".into(),
            place_label_text: "NET_CLK".into(),
            place_label_kind: LabelKind::Local,
            place_local_power: false,
            left_dock_open: true,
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
            cached_sym_query: None,
            cached_sym_hits: Vec::new(),
            cached_fp_query: None,
            cached_fp_hits: Vec::new(),
            active_gerber_layer: "F.Cu".into(),
            gerber_composite_mode: true,
            gerber_visible_layers: BTreeSet::new(),
            show_gerber_source: false,
            cached_gerbers: BTreeMap::new(),
            cached_drill_hits: Vec::new(),
            cached_pcb_key: (usize::MAX, 0),
            cached_ratsnest: Vec::new(),
            cached_zone_meshes: Vec::new(),
            cached_sch_key: (usize::MAX, 0, None),
            cached_hop_overs: Vec::new(),
            cached_3d_key: 0,
            cached_3d_vertices: Arc::new(Vec::new()),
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
            status_toast: "Ready".into(),
        };
        s.refresh_checks();
        s.refresh_csv_buffer();
        s.ensure_pcb_caches();
        s
    }

    pub fn engine(&self) -> &Engine {
        &self.tabs[self.active_tab]
    }

    pub fn engine_mut(&mut self) -> &mut Engine {
        &mut self.tabs[self.active_tab]
    }

    /// Ensures ratsnest airwires and non-convex copper zone triangulations are computed ONLY once per PCB revision!
    pub fn ensure_pcb_caches(&mut self) {
        let key = (self.active_tab, self.engine().revision());
        if self.cached_pcb_key == key {
            return;
        }
        let pcb = &self.tabs[self.active_tab].pcb;
        self.cached_ratsnest = pcb.compute_ratsnest();
        let mut meshes = Vec::new();
        for z in &pcb.zones {
            if z.is_keepout {
                continue;
            }
            for fp in &z.filled_polygons {
                if fp.pts.len() >= 3 {
                    let mut bb = BBox::EMPTY;
                    for &p in &fp.pts {
                        bb.include(p);
                    }
                    let tris = triangulate_polygon(&fp.pts);
                    if !tris.is_empty() {
                        meshes.push(CachedZoneMesh {
                            layer: fp.layer.clone(),
                            bbox: bb,
                            pts: fp.pts.clone(),
                            tris,
                        });
                    }
                }
            }
        }
        self.cached_zone_meshes = meshes;
        self.cached_pcb_key = key;
    }

    /// Ensures schematic wire hop-over intersections are computed ONLY once per schematic revision/subsheet!
    pub fn ensure_sch_caches(&mut self) {
        let key = (self.active_tab, self.engine().revision(), self.active_subsheet);
        if self.cached_sch_key == key {
            return;
        }
        let active_sch = match self.active_subsheet {
            Some(idx) => self.tabs[self.active_tab]
                .schematic
                .sheets
                .get(idx)
                .and_then(|sh| sh.sub_sheet.as_deref())
                .unwrap_or(&self.tabs[self.active_tab].schematic),
            None => &self.tabs[self.active_tab].schematic,
        };
        self.cached_hop_overs = active_sch.compute_wire_hop_overs();
        self.cached_sch_key = key;
    }

    /// Ensures 3D VRML + PCB triangle vertex buffer is built ONLY when board revision, mask finish, or selection changes!
    pub fn ensure_3d_mesh_cache(&mut self) {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.active_tab.hash(&mut hasher);
        self.engine().revision().hash(&mut hasher);
        self.engine().pcb.stackup.solder_mask_color.hash(&mut hasher);
        self.engine().pcb.stackup.surface_finish.hash(&mut hasher);
        for r in &self.selected_refs {
            r.hash(&mut hasher);
        }
        let key = hasher.finish().max(1);
        if self.cached_3d_key == key {
            return;
        }
        let verts = build_pcb_3d_scene_vertices(&self.tabs[self.active_tab], &self.selected_refs);
        self.cached_3d_vertices = Arc::new(verts);
        self.cached_3d_key = key;
    }

    pub fn ensure_lib_caches(&mut self) {
        if self.cached_sym_query.as_deref() != Some(self.lib_search_query.as_str()) {
            let q = self.lib_search_query.clone();
            self.cached_sym_hits = self.engine_mut().libraries.search_symbols(&q, 100);
            self.cached_sym_query = Some(q);
        }
        if self.cached_fp_query.as_deref() != Some(self.lib_footprint_query.as_str()) {
            let q = self.lib_footprint_query.clone();
            self.cached_fp_hits = self.engine().libraries.search_footprints(&q, 100);
            self.cached_fp_query = Some(q);
        }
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
        self.ensure_pcb_caches();
    }

    pub fn refresh_gerbers(&mut self) {
        self.cached_gerbers.clear();
        let eng = &self.tabs[self.active_tab];
        let mut layers = eng.pcb.copper_layers();
        for extra in [
            "F.SilkS",
            "B.SilkS",
            "F.Mask",
            "B.Mask",
            "F.Paste",
            "B.Paste",
            "Edge.Cuts",
        ] {
            layers.push(extra.into());
        }
        for l in &layers {
            let gbr = export_layer_gerber_x2(&eng.pcb, l);
            self.cached_gerbers.insert(l.clone(), parse_gerber(l, &gbr));
        }
        self.cached_drill_hits = collect_drill_hits(&eng.pcb);
        if self.gerber_visible_layers.is_empty() {
            for l in ["B.Cu", "F.Cu", "F.Mask", "F.SilkS", "Edge.Cuts", "Drills.PTH", "Drills.NPTH"] {
                self.gerber_visible_layers.insert(l.to_string());
            }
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
                "0 unrouted connections remaining".into()
            } else {
                format!("Autorouter left {} connections unrouted", res.failed_connections)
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
            "Autorouted {} nets ({} open), {:.1} mm copper",
            res.routed_connections, res.failed_connections, res.total_routed_length_mm
        );
        let _ = self.engine_mut().apply(Transaction::human("Autoroute board", cmds));
        self.refresh_checks();
        self.status_toast = msg;
    }

    pub fn run_fill_zones_action(&mut self) {
        let stats = fill_all_zones(&mut self.engine_mut().pcb);
        self.engine_mut().bump_revision();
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

    pub fn submit_agent_prompt(&mut self) {
        let prompt = self.agent_prompt.trim().to_string();
        if prompt.is_empty() {
            return;
        }
        let low = prompt.to_ascii_lowercase();
        let review = self.agent_review_mode;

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
                    reference: target_ref,
                    dnp: set_val,
                }],
            );
            self.dispatch_agent_tx(tx, review);
        } else if low.contains("autoroute") || low.contains("route all") {
            let res = autoroute_board(&self.engine().pcb, &AutorouteOptions::default());
            let tx = Transaction::agent(
                "Biruni-Agent",
                format!(
                    "Autoroute {} nets ({:.1} mm)",
                    res.routed_connections, res.total_routed_length_mm
                ),
                vec![Command::PcbAddTrackBatch {
                    tracks: res.added_tracks,
                    replace_net_ids: Vec::new(),
                }],
            );
            self.dispatch_agent_tx(tx, review);
        } else if low.contains("4-layer") || low.contains("4 layer") || low.contains("7628") {
            let tx = Transaction::agent(
                "Biruni-Agent",
                "Set stackup to 4-Layer JLCPCB 7628 Impedance Controlled",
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
            let net = self.selected_net.clone().unwrap_or_else(|| "VCC".into());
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
                "Commands: 'mark <REF> DNP', 'autoroute', '4-layer 7628 stackup', 'stitch vias', 'tune', 'annotate', 'sync pcb'".into();
        }
        self.agent_prompt.clear();
    }

    fn dispatch_agent_tx(&mut self, tx: Transaction, review_mode: bool) {
        if review_mode {
            let pid = self.engine_mut().propose(tx);
            self.status_toast = format!("Queued Proposal #{} for approval", pid);
        } else {
            match self.engine_mut().apply(tx) {
                Ok(ap) => {
                    self.refresh_checks();
                    self.status_toast = format!("Applied: {}", ap.label);
                }
                Err(e) => self.status_toast = format!("Rejected: {}", e.reason),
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
