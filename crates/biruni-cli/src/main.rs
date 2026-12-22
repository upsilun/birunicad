use biruni_ax::{
    execute_unified_search, run_fab_bundle_plugin, run_mcp_stdio_server,
};
use biruni_checks::{RuleSet, run_drc, run_erc};
use biruni_engine::library::LibraryManager;
use biruni_engine::{Command, Engine, Transaction};
use biruni_fab::{
    FabPreset, build_bom, export_all_gerbers, export_bom_csv, export_excellon_drill,
    export_interactive_bom_html, export_pcb_pdf, export_pcb_svg, export_pick_and_place_csv,
    export_schematic_svg, export_specctra_dsn, export_step_ap214, import_third_party_project,
};
use biruni_render::{Appearance, RenderOptions, RenderTargetKind, save_snapshot_png};
use biruni_router::{AutorouteOptions, autoroute_board, fill_all_zones, tune_net};
use biruni_sim::{generate_spice_netlist, run_simulation};
use clap::{Parser, Subcommand};
use std::path::{Path, PathBuf};

#[derive(Parser)]
#[command(
    name = "biruni",
    version,
    about = "BiruniCAD CLI & MCP Server — Open-source Rust EDA (.bircad & KiCad 9/10 compatible)"
)]
struct Cli {
    #[command(subcommand)]
    command: TopCommand,
}

#[derive(Subcommand)]
enum TopCommand {
    /// Print BiruniCAD version
    Version,
    /// Create a new native BiruniCAD (.bircad) project from a board template
    New {
        output: PathBuf,
        #[arg(long, default_value = "blank_2layer")]
        template: String,
    },
    /// Convert between KiCad (.kicad_pro) and native BiruniCAD (.bircad) project formats
    Convert {
        input: PathBuf,
        output: PathBuf,
    },
    /// PCB checks, routing, zone fill, tuning, rendering, diff, and manufacturing exports
    Pcb {
        #[command(subcommand)]
        cmd: PcbCmd,
    },
    /// Schematic ERC, netlist, BOM, SPICE simulation, rendering, and diff
    Sch {
        #[command(subcommand)]
        cmd: SchCmd,
    },
    /// Symbol library search and KiCad 10 CSV pin table import/export
    Sym {
        #[command(subcommand)]
        cmd: SymCmd,
    },
    /// Footprint library search and inspection
    Fp {
        #[command(subcommand)]
        cmd: FpCmd,
    },
    /// Import third-party CAD files (EasyEDA, Eagle, Altium, Allegro, PADS, gEDA/Lepton, LTspice)
    Import {
        input: PathBuf,
        #[arg(short, long)]
        output_dir: PathBuf,
    },
    /// Read-only Agent eXperience (AX) inspection & unified search
    Ax {
        #[command(subcommand)]
        cmd: AxCmd,
    },
    /// Run MCP 2025-06-18 JSON-RPC 2.0 server over stdio
    Mcp {
        #[arg(long)]
        full_tools: bool,
        #[arg(long)]
        project: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum PcbCmd {
    /// Run Design Rule Check (KiCad 10 compatible text or JSON output)
    Drc {
        input: PathBuf,
        #[arg(short, long)]
        output: Option<PathBuf>,
        #[arg(long, default_value = "text")]
        format: String,
    },
    /// Export Gerber X2, Drill, Pick-and-Place, STEP, SVG, PDF, or Specctra DSN
    Export {
        #[command(subcommand)]
        kind: PcbExportCmd,
    },
    /// Render PCB, 3D Studio, or Gerber view to PNG
    Render {
        input: PathBuf,
        #[arg(short, long, default_value = "board.png")]
        output: PathBuf,
        #[arg(long, default_value = "board")]
        view: String,
        #[arg(long, default_value = "porcelain")]
        theme: String,
        #[arg(long)]
        highlight: Option<String>,
    },
    /// Run multi-layer A* batch autorouter
    Autoroute {
        input: PathBuf,
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    /// Refill all copper zones on the PCB
    FillZones {
        input: PathBuf,
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    /// KiCad 10 Time-Domain (ps) or Length (mm) serpentine track tuning
    Tune {
        input: PathBuf,
        #[arg(long)]
        net: String,
        #[arg(long)]
        delay_ps: Option<f64>,
        #[arg(long)]
        length_mm: Option<f64>,
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    /// Package a ready-to-order JLCPCB, PCBWay, or OSH Park manufacturing ZIP bundle
    Fab {
        input: PathBuf,
        #[arg(long, default_value = "jlcpcb")]
        preset: String,
        #[arg(short, long, default_value = "fab_bundle.zip")]
        output: PathBuf,
    },
    /// Compare two PCB versions item-by-item
    Diff {
        board_a: PathBuf,
        board_b: PathBuf,
    },
}

#[derive(Subcommand)]
enum PcbExportCmd {
    Gerbers {
        input: PathBuf,
        #[arg(short, long, default_value = "gerbers")]
        output: PathBuf,
    },
    Drill {
        input: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
    },
    Pos {
        input: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
    },
    Step {
        input: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
    },
    Svg {
        input: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
    },
    Pdf {
        input: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
    },
    Dsn {
        input: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
    },
}

#[derive(Subcommand)]
enum SchCmd {
    /// Run Electrical Rules Check (ERC)
    Erc {
        input: PathBuf,
        #[arg(short, long)]
        output: Option<PathBuf>,
        #[arg(long, default_value = "text")]
        format: String,
    },
    /// Export SPICE netlist, BOM, or SVG
    Export {
        #[command(subcommand)]
        kind: SchExportCmd,
    },
    /// Render Schematic sheet (with KiCad 10 wire hop-overs) to PNG
    Render {
        input: PathBuf,
        #[arg(short, long, default_value = "schematic.png")]
        output: PathBuf,
        #[arg(long, default_value = "porcelain")]
        theme: String,
        #[arg(long)]
        highlight: Option<String>,
    },
    /// Run SPICE simulation (.tran, .ac, .op)
    Sim {
        input: PathBuf,
        #[arg(long, default_value = ".tran 20u 10m")]
        cmd: String,
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    /// Compare two schematic files
    Diff {
        sch_a: PathBuf,
        sch_b: PathBuf,
    },
}

#[derive(Subcommand)]
enum SchExportCmd {
    Netlist {
        input: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
    },
    Bom {
        input: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
        #[arg(long)]
        variant: Option<String>,
        #[arg(long)]
        html: bool,
    },
    Svg {
        input: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
    },
}

#[derive(Subcommand)]
enum SymCmd {
    /// Search installed KiCad & built-in symbol libraries
    Search {
        query: String,
        #[arg(long, default_value_t = 25)]
        limit: usize,
    },
    /// Export KiCad 10 CSV Pin Table for a library symbol (e.g. Regulator_Linear:L7805)
    ExportPinsCsv {
        symbol_id: String,
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum FpCmd {
    /// Search installed KiCad footprint (.pretty) libraries
    Search {
        query: String,
        #[arg(long, default_value_t = 25)]
        limit: usize,
    },
}

#[derive(Subcommand)]
enum AxCmd {
    /// Print structured JSON digest of a KiCad project
    Summary { input: PathBuf },
    /// Unified search across project parts, nets, libraries, and commands
    Search {
        query: String,
        #[arg(long)]
        project: Option<PathBuf>,
    },
    /// List discovered stock KiCad demo projects and library counts
    Env,
}

fn main() {
    if let Err(err) = run() {
        eprintln!("Error: {}", err);
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let cli = Cli::parse();

    match cli.command {
        TopCommand::Version => {
            println!("{}", biruni_engine::version());
        }
        TopCommand::New { output, template } => {
            let stem = output
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("new_board")
                .to_string();
            let mut eng = Engine::new_template(&stem, &template);
            let saved = eng.save_as_bircad(&output)?;
            println!("Created BiruniCAD project {}", saved.display());
        }
        TopCommand::Convert { input, output } => {
            let mut eng = Engine::open(&input)?;
            if output
                .extension()
                .and_then(|s| s.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("bircad"))
            {
                let saved = eng.save_as_bircad(&output)?;
                println!("Saved native .bircad bundle to {}", saved.display());
            } else {
                let dir = if output.extension().is_some() {
                    output.parent().unwrap_or(Path::new(".")).to_path_buf()
                } else {
                    output.clone()
                };
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                let name = eng.project.name.clone();
                eng.bircad_path = None;
                eng.project.pro_path = Some(dir.join(format!("{}.kicad_pro", name)));
                eng.schematic.path = Some(dir.join(format!("{}.kicad_sch", name)));
                eng.pcb.path = Some(dir.join(format!("{}.kicad_pcb", name)));
                let files = eng.save()?;
                println!("Exported {} KiCad 10 files to {}", files.len(), dir.display());
            }
        }
        TopCommand::Mcp { full_tools, project } => {
            run_mcp_stdio_server(project, full_tools)?;
        }
        TopCommand::Pcb { cmd } => match cmd {
            PcbCmd::Drc { input, output, format } => {
                let eng = Engine::open(&input)?;
                let proj_rules = RuleSet::from_project(&eng.project);
                let rep = run_drc(&eng.pcb, &eng.project, &proj_rules);
                println!("Found {} violations", rep.violations.len());
                println!("Found {} unconnected items", rep.unconnected_count);
                let body = if format == "json" {
                    serde_json::to_string_pretty(&rep.to_kicad_json(&input.display().to_string()))
                        .unwrap_or_default()
                } else {
                    rep.format_kicad_text(&eng.project.name)
                };
                if let Some(out) = output {
                    std::fs::write(&out, body).map_err(|e| e.to_string())?;
                    println!("Saved DRC Report to {}", out.display());
                }
            }
            PcbCmd::Export { kind } => match kind {
                PcbExportCmd::Gerbers { input, output } => {
                    let eng = Engine::open(&input)?;
                    let files = export_all_gerbers(&eng.pcb, &output, &eng.project.name)?;
                    println!("Exported {} Gerber/Job files to {}", files.len(), output.display());
                }
                PcbExportCmd::Drill { input, output } => {
                    let eng = Engine::open(&input)?;
                    std::fs::write(&output, export_excellon_drill(&eng.pcb)).map_err(|e| e.to_string())?;
                    println!("Saved Excellon drill file to {}", output.display());
                }
                PcbExportCmd::Pos { input, output } => {
                    let eng = Engine::open(&input)?;
                    std::fs::write(&output, export_pick_and_place_csv(&eng.pcb, &eng.project))
                        .map_err(|e| e.to_string())?;
                    println!("Saved component position CSV to {}", output.display());
                }
                PcbExportCmd::Step { input, output } => {
                    let eng = Engine::open(&input)?;
                    std::fs::write(&output, export_step_ap214(&eng.pcb)).map_err(|e| e.to_string())?;
                    println!("Saved 3D STEP AP214 assembly to {}", output.display());
                }
                PcbExportCmd::Svg { input, output } => {
                    let eng = Engine::open(&input)?;
                    std::fs::write(&output, export_pcb_svg(&eng.pcb)).map_err(|e| e.to_string())?;
                    println!("Saved PCB SVG to {}", output.display());
                }
                PcbExportCmd::Pdf { input, output } => {
                    let eng = Engine::open(&input)?;
                    std::fs::write(&output, export_pcb_pdf(&eng.pcb)).map_err(|e| e.to_string())?;
                    println!("Saved PCB PDF to {}", output.display());
                }
                PcbExportCmd::Dsn { input, output } => {
                    let eng = Engine::open(&input)?;
                    std::fs::write(&output, export_specctra_dsn(&eng.pcb)).map_err(|e| e.to_string())?;
                    println!("Saved Specctra DSN to {}", output.display());
                }
            },
            PcbCmd::Render {
                input,
                output,
                view,
                theme,
                highlight,
            } => {
                let eng = Engine::open(&input)?;
                let kind = match view.as_str() {
                    "3d" | "studio" => RenderTargetKind::Studio3D,
                    "gerber" => RenderTargetKind::Gerber,
                    _ => RenderTargetKind::Board,
                };
                let appearance = if theme == "cold" || theme == "dark" {
                    Appearance::Cold
                } else {
                    Appearance::Porcelain
                };
                let opts = RenderOptions {
                    appearance,
                    highlight_ref: highlight,
                    ..RenderOptions::default()
                };
                let proj_rules = RuleSet::from_project(&eng.project);
                let drc = run_drc(&eng.pcb, &eng.project, &proj_rules);
                save_snapshot_png(&eng, kind, &drc.violations, &opts, &output)?;
                println!("Rendered {:?} snapshot to {}", kind, output.display());
            }
            PcbCmd::Autoroute { input, output } => {
                let mut eng = Engine::open(&input)?;
                let res = autoroute_board(&eng.pcb, &AutorouteOptions::default());
                println!(
                    "Autorouted {} connections ({} open), total {:.2} mm",
                    res.routed_connections, res.failed_connections, res.total_routed_length_mm
                );
                if !res.added_tracks.is_empty() {
                    let _ = eng.apply(Transaction::human(
                        "CLI Autoroute",
                        vec![Command::PcbAddTrackBatch {
                            tracks: res.added_tracks,
                            replace_net_ids: Vec::new(),
                        }],
                    ));
                    if let Some(out) = output {
                        std::fs::write(&out, eng.pcb.to_sexpr_string()).map_err(|e| e.to_string())?;
                        println!("Saved routed PCB to {}", out.display());
                    }
                }
            }
            PcbCmd::FillZones { input, output } => {
                let mut eng = Engine::open(&input)?;
                let stats = fill_all_zones(&mut eng.pcb);
                println!(
                    "Filled {} zones ({} polygons, {} isolated islands removed)",
                    stats.zones_filled, stats.polygons_generated, stats.islands_removed
                );
                if let Some(out) = output {
                    std::fs::write(&out, eng.pcb.to_sexpr_string()).map_err(|e| e.to_string())?;
                    println!("Saved PCB to {}", out.display());
                }
            }
            PcbCmd::Tune {
                input,
                net,
                delay_ps,
                length_mm,
                output,
            } => {
                let mut eng = Engine::open(&input)?;
                let (use_td, target) = if let Some(ps) = delay_ps {
                    (true, ps)
                } else {
                    (false, length_mm.unwrap_or(25.0))
                };
                let outcome = tune_net(&eng.pcb, &net, use_td, target, 2.0, 0.8)?;
                println!(
                    "Tuned '{}': {:.2} mm ({:.2} ps) -> {:.2} mm ({:.2} ps)",
                    outcome.net_name,
                    outcome.original_length_mm,
                    outcome.original_delay_ps,
                    outcome.final_length_mm,
                    outcome.final_delay_ps
                );
                let _ = eng.apply(Transaction::human(
                    "CLI Track Tune",
                    vec![Command::PcbAddTrackBatch {
                        tracks: outcome.replacement_tracks,
                        replace_net_ids: vec![outcome.net_id],
                    }],
                ));
                if let Some(out) = output {
                    std::fs::write(&out, eng.pcb.to_sexpr_string()).map_err(|e| e.to_string())?;
                    println!("Saved tuned PCB to {}", out.display());
                }
            }
            PcbCmd::Fab { input, preset, output } => {
                let eng = Engine::open(&input)?;
                let p = match preset.to_ascii_lowercase().as_str() {
                    "pcbway" => FabPreset::PcbWay,
                    "oshpark" => FabPreset::OshPark,
                    _ => FabPreset::Jlcpcb,
                };
                let rep = run_fab_bundle_plugin(&eng, p, &output)?;
                println!("{}", rep.summary);
            }
            PcbCmd::Diff { board_a, board_b } => {
                let ea = Engine::open(&board_a)?;
                let eb = Engine::open(&board_b)?;
                println!(
                    "{}",
                    serde_json::to_string_pretty(&ea.diff_against(&eb)).unwrap_or_default()
                );
            }
        },
        TopCommand::Sch { cmd } => match cmd {
            SchCmd::Erc { input, output, format } => {
                let eng = Engine::open(&input)?;
                let rep = run_erc(&eng.schematic);
                println!("Found {} ERC messages ({} errors, {} warnings)", rep.violations.len(), rep.error_count(), rep.warning_count());
                let body = if format == "json" {
                    serde_json::to_string_pretty(&rep.to_kicad_json(&input.display().to_string()))
                        .unwrap_or_default()
                } else {
                    rep.format_kicad_text(&eng.schematic.title)
                };
                if let Some(out) = output {
                    std::fs::write(&out, body).map_err(|e| e.to_string())?;
                    println!("Saved ERC Report to {}", out.display());
                }
            }
            SchCmd::Export { kind } => match kind {
                SchExportCmd::Netlist { input, output } => {
                    let eng = Engine::open(&input)?;
                    std::fs::write(&output, generate_spice_netlist(&eng.schematic, ".op"))
                        .map_err(|e| e.to_string())?;
                    println!("Saved SPICE netlist to {}", output.display());
                }
                SchExportCmd::Bom {
                    input,
                    output,
                    variant,
                    html,
                } => {
                    let mut eng = Engine::open(&input)?;
                    if variant.is_some() {
                        eng.project.active_variant = variant;
                    }
                    let rows = build_bom(&eng.schematic, &eng.pcb, &eng.project);
                    let content = if html {
                        export_interactive_bom_html(&eng.project.name, &rows)
                    } else {
                        export_bom_csv(&rows)
                    };
                    std::fs::write(&output, content).map_err(|e| e.to_string())?;
                    println!("Exported {} BOM lines to {}", rows.len(), output.display());
                }
                SchExportCmd::Svg { input, output } => {
                    let eng = Engine::open(&input)?;
                    std::fs::write(&output, export_schematic_svg(&eng.schematic))
                        .map_err(|e| e.to_string())?;
                    println!("Saved Schematic SVG to {}", output.display());
                }
            },
            SchCmd::Render {
                input,
                output,
                theme,
                highlight,
            } => {
                let eng = Engine::open(&input)?;
                let appearance = if theme == "cold" || theme == "dark" {
                    Appearance::Cold
                } else {
                    Appearance::Porcelain
                };
                let opts = RenderOptions {
                    appearance,
                    highlight_ref: highlight,
                    ..RenderOptions::default()
                };
                save_snapshot_png(&eng, RenderTargetKind::Schematic, &[], &opts, &output)?;
                println!("Rendered Schematic snapshot to {}", output.display());
            }
            SchCmd::Sim { input, cmd, output } => {
                let eng = Engine::open(&input)?;
                let res = run_simulation(&eng.schematic, &cmd)?;
                println!(
                    "SPICE Simulation ({}) completed: {} traces, {} DC nodes",
                    res.engine_used,
                    res.traces.len(),
                    res.dc_operating_point.len()
                );
                for (k, v) in &res.dc_operating_point {
                    println!("  {} = {:.4} V", k, v);
                }
                if let Some(out) = output {
                    std::fs::write(
                        &out,
                        serde_json::to_string_pretty(&res).unwrap_or_default(),
                    )
                    .map_err(|e| e.to_string())?;
                    println!("Saved waveform data to {}", out.display());
                }
            }
            SchCmd::Diff { sch_a, sch_b } => {
                let ea = Engine::open(&sch_a)?;
                let eb = Engine::open(&sch_b)?;
                println!(
                    "{}",
                    serde_json::to_string_pretty(&ea.diff_against(&eb)).unwrap_or_default()
                );
            }
        },
        TopCommand::Sym { cmd } => match cmd {
            SymCmd::Search { query, limit } => {
                let mut mgr = LibraryManager::discover();
                for hit in mgr.search_symbols(&query, limit) {
                    println!("{}", hit.full_id);
                }
            }
            SymCmd::ExportPinsCsv { symbol_id, output } => {
                let mut mgr = LibraryManager::discover();
                let sym = mgr
                    .get_symbol(&symbol_id)
                    .ok_or_else(|| format!("Symbol '{}' not found", symbol_id))?;
                let csv = sym.export_pins_csv();
                if let Some(out) = output {
                    std::fs::write(&out, csv).map_err(|e| e.to_string())?;
                    println!("Exported CSV pin table to {}", out.display());
                } else {
                    print!("{}", csv);
                }
            }
        },
        TopCommand::Fp { cmd } => match cmd {
            FpCmd::Search { query, limit } => {
                let mgr = LibraryManager::discover();
                for hit in mgr.search_footprints(&query, limit) {
                    println!("{}", hit.full_id);
                }
            }
        },
        TopCommand::Import { input, output_dir } => {
            let (mut eng, fmt) = import_third_party_project(&input)?;
            let name = eng.project.name.clone();
            let files = eng.save_as_dir(&output_dir, &name)?;
            println!(
                "Imported {} project into {} ({} files written)",
                fmt.label(),
                output_dir.display(),
                files.len()
            );
        }
        TopCommand::Ax { cmd } => match cmd {
            AxCmd::Summary { input } => {
                let eng = Engine::open(&input)?;
                println!(
                    "{}",
                    serde_json::to_string_pretty(&eng.digest()).unwrap_or_default()
                );
            }
            AxCmd::Search { query, project } => {
                let mut eng = match project {
                    Some(p) => Engine::open(&p)?,
                    None => Engine::default(),
                };
                println!(
                    "{}",
                    serde_json::to_string_pretty(&execute_unified_search(&mut eng, &query, "all"))
                        .unwrap_or_default()
                );
            }
            AxCmd::Env => {
                let mgr = LibraryManager::discover();
                println!(
                    "KiCad Stock Data: {}",
                    mgr.stock_data_home
                        .as_ref()
                        .map(|p: &PathBuf| p.display().to_string())
                        .unwrap_or_else(|| "Not found (using built-in libraries)".into())
                );
                println!("Symbol Libraries: {}", mgr.symbol_lib_files.len());
                println!("Footprint Libraries (.pretty): {}", mgr.footprint_lib_dirs.len());
                println!("Demo Projects: {}", mgr.demos.len());
                for d in mgr.demos.iter().take(12) {
                    println!("  - {} ({})", d.name, d.pro_path.display());
                }
            }
        },
    }
    Ok(())
}

#[allow(dead_code)]
fn _is_file(p: &Path) -> bool {
    p.is_file()
}
