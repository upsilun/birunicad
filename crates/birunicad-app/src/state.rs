use crate::icons::CadIcon;
use crate::studio3d::{GpuVertex3D, build_pcb_3d_scene_vertices};
use biruni_ax::{
    run_blender_bridge, run_fab_bundle_plugin, run_lcsc_import, run_panelizer, run_via_stitching,
};
use biruni_checks::{DrcReport, ErcReport, GraphicalRule, RuleSet, run_drc, run_erc};
use biruni_engine::geom::{BBox, V2, triangulate_zone_even_odd};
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
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrimaryView {
    Home,
    Schematic,
    Board,
    Studio3D,
    Gerber,
    Libraries,
    Assembly,
}

impl PrimaryView {
    pub const WORKSPACE_VIEWS: [PrimaryView; 6] = [
        Self::Schematic,
        Self::Board,
        Self::Studio3D,
        Self::Gerber,
        Self::Libraries,
        Self::Assembly,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Home => "Home",
            Self::Schematic => "Schematic",
            Self::Board => "PCB Layout",
            Self::Studio3D => "3D Viewer",
            Self::Gerber => "Gerber CAM",
            Self::Libraries => "Libraries",
            Self::Assembly => "BOM / Assembly",
        }
    }

    pub fn icon(self) -> CadIcon {
        match self {
            Self::Home => CadIcon::Home,
            Self::Schematic => CadIcon::Schematic,
            Self::Board => CadIcon::PcbBoard,
            Self::Studio3D => CadIcon::View3D,
            Self::Gerber => CadIcon::GerberCam,
            Self::Libraries => CadIcon::Libraries,
            Self::Assembly => CadIcon::BomAssembly,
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
pub enum SilkDisplayMode {
    TopOnly,
    BottomOnly,
    Both,
    Hidden,
}

impl SilkDisplayMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::TopOnly => "Silk: Top",
            Self::BottomOnly => "Silk: Bot",
            Self::Both => "Silk: Both",
            Self::Hidden => "Silk: Off",
        }
    }

    pub fn cycle(self) -> Self {
        match self {
            Self::TopOnly => Self::Both,
            Self::Both => Self::BottomOnly,
            Self::BottomOnly => Self::Hidden,
            Self::Hidden => Self::TopOnly,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveTool {
    Select,
    Lasso,
    Measure,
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
    AddSilkText,
}

impl ActiveTool {
    pub fn icon(self) -> CadIcon {
        match self {
            Self::Select => CadIcon::Select,
            Self::Lasso => CadIcon::Lasso,
            Self::Measure => CadIcon::Measure,
            Self::PlaceSymbol => CadIcon::PlaceSymbol,
            Self::DrawWire => CadIcon::DrawWire,
            Self::DrawBus => CadIcon::DrawBus,
            Self::PlaceLabel => CadIcon::NetLabel,
            Self::PlaceNoConnect => CadIcon::NoConnect,
            Self::RouteTrack => CadIcon::RouteTrack,
            Self::RouteDiffPair => CadIcon::DiffPair,
            Self::TuneTrack => CadIcon::TuneDelay,
            Self::PlaceVia => CadIcon::PlaceVia,
            Self::DrawZone => CadIcon::CopperZone,
            Self::AddSilkText => CadIcon::SilkText,
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Select => "Select",
            Self::Lasso => "Lasso",
            Self::Measure => "Ruler",
            Self::PlaceSymbol => "Symbol",
            Self::DrawWire => "Wire",
            Self::DrawBus => "Bus",
            Self::PlaceLabel => "Label",
            Self::PlaceNoConnect => "NoConn",
            Self::RouteTrack => "Route",
            Self::RouteDiffPair => "DiffPair",
            Self::TuneTrack => "Tune",
            Self::PlaceVia => "Via",
            Self::DrawZone => "Zone",
            Self::AddSilkText => "SilkTxt",
        }
    }

    pub fn tooltip(self) -> &'static str {
        match self {
            Self::Select => "Select & Move Footprints, Tracks, or Vias [Esc]",
            Self::Lasso => "Freeform Polygon Lasso Selection",
            Self::Measure => "Point-to-Point Distance & Angle Caliper [M]",
            Self::PlaceSymbol => "Place Schematic Component Symbol [A]",
            Self::DrawWire => "Draw Orthogonal Electrical Wire [W]",
            Self::DrawBus => "Draw Multi-Signal Bus [B]",
            Self::PlaceLabel => "Place Net / Global Label [L]",
            Self::PlaceNoConnect => "Place Unconnected Pin Flag [Q]",
            Self::RouteTrack => "Interactive 45° Walk-Around Copper Router [X] (Right-Click finishes trace, V switches layer)",
            Self::RouteDiffPair => "Coupled Differential Pair Router [6]",
            Self::TuneTrack => "Time-Domain (ps) Serpentine Delay Tuner [7]",
            Self::PlaceVia => "Place Plated Through-Hole Via [V]",
            Self::DrawZone => "Draw Filled Copper Zone Polygon",
            Self::AddSilkText => "Place Printed Silkscreen Legend Text [T]",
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
            center: V2::new(100.0, 90.0),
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecentProjectEntry {
    pub name: String,
    pub path: String,
    pub format: String,
}

pub struct BiruniAppState {
    pub tabs: Vec<Engine>,
    pub active_tab: usize,
    pub has_open_project: bool,
    pub view: PrimaryView,
    pub split_mode: SplitMode,
    pub tool: ActiveTool,
    pub appearance: Appearance,
    pub layer_palette: LayerPalette,

    // Welcome Home / New `.bircad` Project Wizard & Recent Projects
    pub recent_projects: Vec<RecentProjectEntry>,
    pub new_project_name: String,
    pub new_project_folder: String,
    pub new_project_template: String,

    pub sch_cam: Camera2D,
    pub pcb_cam: Camera2D,
    pub gerber_cam: Camera2D,
    pub cam_3d_yaw: f64,
    pub cam_3d_pitch: f64,
    pub cam_3d_zoom: f64,
    pub cam_3d_target: [f32; 3],

    pub active_subsheet: Option<usize>,

    pub active_pcb_layer: String,
    pub hidden_layers: BTreeSet<String>,
    pub focus_active_layer: bool,
    pub silk_mode: SilkDisplayMode,
    pub silk_draft_text: String,
    pub show_ratsnest: bool,
    pub show_hop_overs: bool,
    pub show_zone_fills: bool,
    pub show_pad_nets: bool,
    pub units_mm: bool,
    pub grid_step_mm: f64,
    pub route_width_mm: f64,
    pub route_posture_straight: bool,

    // Cross-probed selection (footprints, tracks, vias) & CAD relative origin
    pub selected_refs: BTreeSet<String>,
    pub selected_track_uuid: Option<String>,
    pub selected_via_uuid: Option<String>,
    pub selected_net: Option<String>,
    pub hovered_net: Option<String>,
    pub cursor_world: V2,
    pub relative_origin: V2,
    pub measure_start: Option<V2>,
    pub measure_end: Option<V2>,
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

    // Docks, Checks, Rules, Simulation
    pub left_dock_open: bool,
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
    pub fn new(initial_engine: Option<Engine>) -> Self {
        let has_open_project = initial_engine.is_some();
        let first_eng = initial_engine.unwrap_or_else(|| Engine::new_template("untitled_board", "blank_2layer"));

        let default_projects_dir = if Path::new("K:/birunicad-build").exists() {
            "K:\\birunicad-build\\projects".to_string()
        } else {
            std::env::var("USERPROFILE")
                .or_else(|_| std::env::var("HOME"))
                .map(|h| PathBuf::from(h).join("BiruniCAD_Projects").to_string_lossy().to_string())
                .unwrap_or_else(|_| ".".to_string())
        };

        let mut s = Self {
            tabs: vec![first_eng],
            active_tab: 0,
            has_open_project,
            view: if has_open_project { PrimaryView::Board } else { PrimaryView::Home },
            split_mode: SplitMode::Single,
            tool: ActiveTool::Select,
            appearance: Appearance::Cold,
            layer_palette: LayerPalette::Biruni,
            recent_projects: load_recent_projects(),
            new_project_name: "power_controller".into(),
            new_project_folder: default_projects_dir,
            new_project_template: "blank_2layer".into(),
            sch_cam: Camera2D::default(),
            pcb_cam: Camera2D::default(),
            gerber_cam: Camera2D::default(),
            cam_3d_yaw: -28.0,
            cam_3d_pitch: 48.0,
            cam_3d_zoom: 1.12,
            cam_3d_target: [0.0, 0.0, 0.8],
            active_subsheet: None,
            active_pcb_layer: "F.Cu".into(),
            hidden_layers: default_clutter_hidden_layers(),
            focus_active_layer: false,
            silk_mode: SilkDisplayMode::TopOnly,
            silk_draft_text: "REV 1.0".into(),
            show_ratsnest: true,
            show_hop_overs: true,
            show_zone_fills: true,
            show_pad_nets: true,
            units_mm: true,
            grid_step_mm: 0.5,
            route_width_mm: 0.25,
            route_posture_straight: true,
            selected_refs: BTreeSet::new(),
            selected_track_uuid: None,
            selected_via_uuid: None,
            selected_net: None,
            hovered_net: None,
            cursor_world: V2::ZERO,
            relative_origin: V2::ZERO,
            measure_start: None,
            measure_end: None,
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
        s.apply_silk_mode();
        if has_open_project {
            if let Some(p) = s.engine().bircad_path.clone().or_else(|| s.engine().project.pro_path.clone()) {
                s.record_recent_project(&p);
            }
        }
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

    pub fn apply_silk_mode(&mut self) {
        match self.silk_mode {
            SilkDisplayMode::TopOnly => {
                self.hidden_layers.remove("F.SilkS");
                self.hidden_layers.insert("B.SilkS".into());
            }
            SilkDisplayMode::BottomOnly => {
                self.hidden_layers.insert("F.SilkS".into());
                self.hidden_layers.remove("B.SilkS");
            }
            SilkDisplayMode::Both => {
                self.hidden_layers.remove("F.SilkS");
                self.hidden_layers.remove("B.SilkS");
            }
            SilkDisplayMode::Hidden => {
                self.hidden_layers.insert("F.SilkS".into());
                self.hidden_layers.insert("B.SilkS".into());
            }
        }
    }

    pub fn apply_layer_preset(&mut self, preset: &str) {
        match preset {
            "standard" => {
                self.hidden_layers = default_clutter_hidden_layers();
                self.silk_mode = SilkDisplayMode::TopOnly;
                self.apply_silk_mode();
            }
            "copper_only" => {
                for l in self.engine().pcb.layers.iter().map(|x| x.name.clone()).collect::<Vec<_>>() {
                    if l.ends_with(".Cu") || l == "Edge.Cuts" {
                        self.hidden_layers.remove(&l);
                    } else {
                        self.hidden_layers.insert(l);
                    }
                }
            }
            "top_side" => {
                self.hidden_layers = default_clutter_hidden_layers();
                self.hidden_layers.insert("B.Cu".into());
                self.active_pcb_layer = "F.Cu".into();
                self.silk_mode = SilkDisplayMode::TopOnly;
                self.apply_silk_mode();
            }
            "bottom_side" => {
                self.hidden_layers = default_clutter_hidden_layers();
                self.hidden_layers.insert("F.Cu".into());
                self.active_pcb_layer = "B.Cu".into();
                self.silk_mode = SilkDisplayMode::BottomOnly;
                self.apply_silk_mode();
            }
            "all" => {
                self.hidden_layers.clear();
                self.silk_mode = SilkDisplayMode::Both;
            }
            _ => {}
        }
    }

    pub fn open_project_file(&mut self, path: &Path) -> Result<(), String> {
        let eng = Engine::open(path)?;
        if !self.has_open_project && self.tabs.len() == 1 && !self.tabs[0].is_dirty() {
            self.tabs[0] = eng;
            self.active_tab = 0;
        } else {
            self.tabs.push(eng);
            self.active_tab = self.tabs.len() - 1;
        }
        self.has_open_project = true;
        self.view = PrimaryView::Board;
        self.active_subsheet = None;
        self.sch_cam.initialized = false;
        self.pcb_cam.initialized = false;
        self.gerber_cam.initialized = false;
        self.cam_3d_target = [0.0, 0.0, 0.8];
        self.cam_3d_zoom = 1.12;
        self.cached_gerbers.clear();
        self.record_recent_project(path);
        self.refresh_checks();
        self.status_toast = format!("Opened {}", path.display());
        Ok(())
    }

    pub fn create_new_bircad_project(&mut self) -> Result<PathBuf, String> {
        let clean_name: String = self
            .new_project_name
            .trim()
            .chars()
            .map(|c| if c.is_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
            .collect();
        let proj_name = if clean_name.is_empty() {
            "new_board".to_string()
        } else {
            clean_name
        };
        let proj_dir = PathBuf::from(&self.new_project_folder).join(&proj_name);
        std::fs::create_dir_all(&proj_dir).map_err(|e| e.to_string())?;
        let bircad_file = proj_dir.join(format!("{}.bircad", proj_name));

        let mut eng = Engine::new_template(&proj_name, &self.new_project_template);
        let saved = eng.save_as_bircad(&bircad_file)?;

        if !self.has_open_project && self.tabs.len() == 1 && !self.tabs[0].is_dirty() {
            self.tabs[0] = eng;
            self.active_tab = 0;
        } else {
            self.tabs.push(eng);
            self.active_tab = self.tabs.len() - 1;
        }
        self.has_open_project = true;
        self.view = PrimaryView::Board;
        self.sch_cam.initialized = false;
        self.pcb_cam.initialized = false;
        self.gerber_cam.initialized = false;
        self.cached_gerbers.clear();
        self.record_recent_project(&saved);
        self.refresh_checks();
        self.status_toast = format!("Created {}", saved.display());
        Ok(saved)
    }

    pub fn save_current_project(&mut self) {
        if self.engine().bircad_path.is_some() || self.engine().project.pro_path.is_some() {
            match self.engine_mut().save() {
                Ok(files) => {
                    if let Some(first) = files.first().cloned() {
                        self.record_recent_project(&first);
                        self.status_toast = format!("Saved {}", first.display());
                    }
                }
                Err(e) => self.status_toast = e,
            }
        } else if let Some(dest) = rfd::FileDialog::new()
            .set_file_name(format!("{}.bircad", self.engine().project.name))
            .add_filter("BiruniCAD Project (.bircad)", &["bircad"])
            .save_file()
        {
            match self.engine_mut().save_as_bircad(&dest) {
                Ok(saved) => {
                    self.record_recent_project(&saved);
                    self.status_toast = format!("Saved {}", saved.display());
                }
                Err(e) => self.status_toast = e,
            }
        }
    }

    pub fn record_recent_project(&mut self, path: &Path) {
        let p_str = path.to_string_lossy().to_string();
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Project")
            .to_string();
        let fmt = if path
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("bircad"))
        {
            ".bircad".to_string()
        } else {
            ".kicad_pro".to_string()
        };
        self.recent_projects.retain(|r| r.path != p_str);
        self.recent_projects.insert(
            0,
            RecentProjectEntry {
                name,
                path: p_str,
                format: fmt,
            },
        );
        self.recent_projects.truncate(12);
        save_recent_projects(&self.recent_projects);
    }

    /// Overlap-free Even-Odd Scanline Copper Zone Mesh Cache (ZERO diagonal streaks across pads/holes!).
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
                    let (verts, tris) = triangulate_zone_even_odd(&fp.pts);
                    if !tris.is_empty() {
                        meshes.push(CachedZoneMesh {
                            layer: fp.layer.clone(),
                            bbox: bb,
                            pts: verts,
                            tris,
                        });
                    }
                }
            }
        }
        self.cached_zone_meshes = meshes;
        self.cached_pcb_key = key;
    }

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

    pub fn work_output_dir(&self) -> PathBuf {
        if let Ok(env_dir) = std::env::var("BIRUNI_WORK_DIR") {
            return PathBuf::from(env_dir);
        }
        if let Some(bp) = &self.engine().bircad_path {
            if let Some(parent) = bp.parent() {
                return parent.join("exports");
            }
        }
        if let Some(p) = &self.engine().project.pro_path {
            if let Some(parent) = p.parent() {
                return parent.join("biruni-exports");
            }
        }
        if PathBuf::from("K:/birunicad-build").exists() {
            return PathBuf::from("K:/birunicad-build/exports");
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
        self.selected_track_uuid = None;
        self.selected_via_uuid = None;
        self.selected_refs.insert(reference.to_string());
        if fly_camera {
            let eng = &self.tabs[self.active_tab];
            if let Some(fp) = eng.pcb.footprints.iter().find(|f| f.reference == reference) {
                self.pcb_cam.center = fp.at;
                self.pcb_cam.initialized = true;
            }
            if let Some(sym) = eng.schematic.symbols.iter().find(|s| s.reference() == reference) {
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
                .find(|f| low.split_whitespace().any(|w| w.eq_ignore_ascii_case(&f.reference)))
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

/// Hides mechanical/fab/courtyard clutter by default so Copper + Silkscreen + Edge.Cuts are 100% legible.
fn default_clutter_hidden_layers() -> BTreeSet<String> {
    [
        "F.Adhes",
        "B.Adhes",
        "F.Paste",
        "B.Paste",
        "F.Mask",
        "B.Mask",
        "Dwgs.User",
        "Cmts.User",
        "Eco1.User",
        "Eco2.User",
        "Margin",
        "F.CrtYd",
        "B.CrtYd",
        "F.Fab",
        "B.Fab",
    ]
    .into_iter()
    .map(String::from)
    .collect()
}

fn recent_projects_file() -> PathBuf {
    if let Ok(appdata) = std::env::var("APPDATA") {
        PathBuf::from(appdata).join("BiruniCAD").join("recent_projects.json")
    } else if let Ok(home) = std::env::var("HOME") {
        PathBuf::from(home).join(".config").join("birunicad").join("recent_projects.json")
    } else {
        std::env::temp_dir().join("birunicad_recent_projects.json")
    }
}

fn load_recent_projects() -> Vec<RecentProjectEntry> {
    let p = recent_projects_file();
    if let Ok(txt) = std::fs::read_to_string(&p) {
        let clean = txt.trim_start_matches('\u{feff}');
        if let Ok(list) = serde_json::from_str::<Vec<RecentProjectEntry>>(clean) {
            return list.into_iter().filter(|e| Path::new(&e.path).exists()).collect();
        }
    }
    Vec::new()
}

fn save_recent_projects(list: &[RecentProjectEntry]) {
    let p = recent_projects_file();
    if let Some(parent) = p.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(list) {
        let _ = std::fs::write(p, json);
    }
}
