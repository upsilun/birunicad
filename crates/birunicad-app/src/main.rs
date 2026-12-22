mod canvas;
mod icons;
mod panels;
mod state;
mod studio3d;
mod ui_theme;

use crate::panels::{
    draw_bottom_editing_palette_and_status, draw_central_workspace,
    draw_left_navigator_and_inspector, draw_left_tool_strip, draw_overlays, draw_right_dock,
    draw_top_document_bar,
};
use crate::state::{ActiveTool, BiruniAppState, PrimaryView, SplitMode};
use crate::ui_theme::{apply_biruni_theme, install_workstation_fonts};
use biruni_checks::{RuleSet, run_drc};
use biruni_engine::{Command, Engine, Transaction};
use biruni_render::{Appearance, RenderOptions, RenderTargetKind, save_snapshot_png};
use egui::Key;
use std::path::PathBuf;

struct BiruniDesktopApp {
    state: BiruniAppState,
    fonts_installed: bool,
    last_title: String,
    gui_snap_out: Option<PathBuf>,
    frame_counter: u32,
    snap_requested: bool,
}

impl eframe::App for BiruniDesktopApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if !self.fonts_installed {
            install_workstation_fonts(ctx);
            self.fonts_installed = true;
        }
        apply_biruni_theme(ctx, self.state.appearance);

        let dt = ctx.input(|i| i.unstable_dt).clamp(0.001, 0.25);
        let inst_fps = (1.0 / dt).clamp(10.0, 240.0);
        self.state.fps_smoothed = self.state.fps_smoothed * 0.88 + inst_fps * 0.12;

        let desired_title = if self.state.view == PrimaryView::Home && !self.state.has_open_project {
            format!("BiruniCAD {} — Project Hub (.bircad)", biruni_engine::version())
        } else {
            let dirty_mark = if self.state.engine().is_dirty() { " *" } else { "" };
            format!(
                "BiruniCAD {} — {}{} [{}]",
                biruni_engine::version(),
                self.state.engine().display_filename(),
                dirty_mark,
                self.state.view.label()
            )
        };
        if desired_title != self.last_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(desired_title.clone()));
            self.last_title = desired_title;
        }

        handle_global_hotkeys(ctx, &mut self.state);

        if let Some(out_path) = &self.gui_snap_out {
            let mut captured: Option<std::sync::Arc<egui::ColorImage>> = None;
            ctx.input(|i| {
                for ev in &i.raw.events {
                    if let egui::Event::Screenshot { image, .. } = ev {
                        captured = Some(image.clone());
                    }
                }
            });
            if let Some(img) = captured {
                if let Err(e) = save_color_image_png(&img, out_path) {
                    eprintln!("Failed to write GUI screenshot {}: {}", out_path.display(), e);
                } else {
                    println!(
                        "Saved live GUI screenshot ({}x{}) to {}",
                        img.width(),
                        img.height(),
                        out_path.display()
                    );
                }
                self.gui_snap_out = None;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
        }

        draw_top_document_bar(ctx, &mut self.state);
        draw_bottom_editing_palette_and_status(ctx, &mut self.state);
        draw_left_tool_strip(ctx, &mut self.state);
        draw_left_navigator_and_inspector(ctx, &mut self.state);
        draw_right_dock(ctx, &mut self.state);
        draw_central_workspace(ctx, &mut self.state);
        draw_overlays(ctx, &mut self.state);

        if self.gui_snap_out.is_some() {
            self.frame_counter += 1;
            if self.frame_counter < 6 {
                ctx.request_repaint();
            } else if !self.snap_requested {
                self.snap_requested = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
                ctx.request_repaint();
            }
        }
    }
}

fn save_color_image_png(img: &egui::ColorImage, out_path: &std::path::Path) -> Result<(), String> {
    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }
    let file = std::fs::File::create(out_path).map_err(|e| e.to_string())?;
    let w = std::io::BufWriter::new(file);
    let mut enc = png::Encoder::new(w, img.width() as u32, img.height() as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().map_err(|e| e.to_string())?;
    let mut rgba = Vec::with_capacity(img.pixels.len() * 4);
    for c in &img.pixels {
        rgba.extend_from_slice(&[c.r(), c.g(), c.b(), c.a()]);
    }
    writer.write_image_data(&rgba).map_err(|e| e.to_string())
}

fn handle_global_hotkeys(ctx: &egui::Context, state: &mut BiruniAppState) {
    let wants_kb = ctx.wants_keyboard_input();

    ctx.input(|i| {
        if i.modifiers.command && i.key_pressed(Key::K) {
            state.palette_open = !state.palette_open;
        }
        if i.modifiers.command && i.key_pressed(Key::J) {
            state.agent_bar_open = !state.agent_bar_open;
        }
        if i.modifiers.command && i.key_pressed(Key::N) {
            state.view = PrimaryView::Home;
            state.split_mode = SplitMode::Single;
        }
        if i.modifiers.command && i.key_pressed(Key::O) {
            if let Some(path) = rfd::FileDialog::new()
                .add_filter(
                    "BiruniCAD & KiCad Projects (.bircad, .kicad_pro)",
                    &["bircad", "kicad_pro", "kicad_pcb", "kicad_sch"],
                )
                .pick_file()
            {
                if let Err(e) = state.open_project_file(&path) {
                    state.status_toast = e;
                }
            }
        }
        if i.modifiers.command && i.key_pressed(Key::Z) {
            if i.modifiers.shift {
                if let Some(lbl) = state.engine_mut().redo() {
                    state.status_toast = format!("Redo: {}", lbl);
                    state.refresh_checks();
                }
            } else if let Some(lbl) = state.engine_mut().undo() {
                state.status_toast = format!("Undo: {}", lbl);
                state.refresh_checks();
            }
        }
        if i.modifiers.command && i.key_pressed(Key::Y) {
            if let Some(lbl) = state.engine_mut().redo() {
                state.status_toast = format!("Redo: {}", lbl);
                state.refresh_checks();
            }
        }
        if i.modifiers.command && i.key_pressed(Key::S) {
            state.save_current_project();
        }
        if i.key_pressed(Key::Escape) {
            state.palette_open = false;
            if state.pending_anchor.is_some() {
                state.pending_anchor = None;
                state.status_toast = "Finished trace".into();
            } else {
                state.zone_draft_pts.clear();
                state.lasso_trail.clear();
                state.measure_start = None;
                state.measure_end = None;
                state.tool = ActiveTool::Select;
            }
        }
        if i.key_pressed(Key::F5) {
            state.refresh_checks();
        }
        if i.key_pressed(Key::F8) {
            let _ = state.engine_mut().apply(Transaction::human(
                "Sync Schematic to PCB",
                vec![Command::UpdatePcbFromSchematic],
            ));
            state.refresh_checks();
        }
        if i.key_pressed(Key::F9) {
            state.run_spice_action();
        }

        if !wants_kb && state.view != PrimaryView::Home {
            if i.key_pressed(Key::Space) {
                state.relative_origin = state.cursor_world;
                state.status_toast = "Zeroed relative dX/dY origin".into();
            }
            if i.key_pressed(Key::U) {
                state.units_mm = !state.units_mm;
            }
            if i.key_pressed(Key::H) {
                state.focus_active_layer = !state.focus_active_layer;
                state.status_toast = if state.focus_active_layer {
                    format!("Focused active layer {}", state.active_pcb_layer)
                } else {
                    "Exited layer focus mode".into()
                };
            }
            if i.key_pressed(Key::M) {
                state.tool = ActiveTool::Measure;
                state.measure_start = None;
                state.measure_end = None;
            }
            if i.key_pressed(Key::T) && state.view == PrimaryView::Board {
                state.tool = ActiveTool::AddSilkText;
            }
            if i.key_pressed(Key::Num1) || i.key_pressed(Key::PageUp) {
                state.active_pcb_layer = "F.Cu".into();
                state.hidden_layers.remove("F.Cu");
                state.status_toast = "Active layer: F.Cu (Top Copper)".into();
            }
            if i.key_pressed(Key::Num2) || i.key_pressed(Key::PageDown) {
                state.active_pcb_layer = "B.Cu".into();
                state.hidden_layers.remove("B.Cu");
                state.status_toast = "Active layer: B.Cu (Bottom Copper)".into();
            }
            if i.key_pressed(Key::X) {
                state.view = PrimaryView::Board;
                state.tool = ActiveTool::RouteTrack;
                state.pending_anchor = None;
            }
            if i.key_pressed(Key::W) {
                state.view = PrimaryView::Schematic;
                state.tool = ActiveTool::DrawWire;
                state.pending_anchor = None;
            }
            if i.key_pressed(Key::V) {
                // Mid-route via drop + copper layer flip (`F.Cu <-> B.Cu`)!
                if state.tool == ActiveTool::RouteTrack && state.pending_anchor.is_some() {
                    let net = state.selected_net.clone().unwrap_or_default();
                    let pt = state.cursor_world;
                    let _ = state.engine_mut().apply(Transaction::human(
                        "Drop via & switch layer",
                        vec![Command::PcbAddVia {
                            at: pt,
                            size: 0.6,
                            drill: 0.3,
                            layers: ("F.Cu".into(), "B.Cu".into()),
                            net_name: net,
                        }],
                    ));
                    state.active_pcb_layer = if state.active_pcb_layer == "F.Cu" {
                        "B.Cu".into()
                    } else {
                        "F.Cu".into()
                    };
                    state.hidden_layers.remove(&state.active_pcb_layer);
                    state.pending_anchor = Some(pt);
                    state.refresh_checks();
                } else {
                    state.view = PrimaryView::Board;
                    state.tool = ActiveTool::PlaceVia;
                }
            }
            if i.key_pressed(Key::Slash) {
                state.route_posture_straight = !state.route_posture_straight;
            }
            if i.key_pressed(Key::R) {
                if let Some(sel) = state.selected_refs.iter().next().cloned() {
                    let cmd = if state.view == PrimaryView::Schematic {
                        Command::SchRotateSymbol {
                            uuid: sel.clone(),
                            delta_deg: 90.0,
                        }
                    } else {
                        Command::PcbRotateFootprint {
                            reference: sel.clone(),
                            delta_deg: 90.0,
                        }
                    };
                    let _ = state.engine_mut().apply(Transaction::human(
                        format!("Rotate {}", sel),
                        vec![cmd],
                    ));
                    state.refresh_checks();
                }
            }
            if i.key_pressed(Key::F) && state.view == PrimaryView::Board {
                if let Some(sel) = state.selected_refs.iter().next().cloned() {
                    let _ = state.engine_mut().apply(Transaction::human(
                        format!("Flip {}", sel),
                        vec![Command::PcbFlipFootprint { reference: sel }],
                    ));
                    state.refresh_checks();
                }
            }
            if i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace) {
                if let Some(tuuid) = state.selected_track_uuid.take() {
                    let _ = state.engine_mut().apply(Transaction::human(
                        "Delete track",
                        vec![Command::PcbDeleteItem { uuid: tuuid }],
                    ));
                    state.refresh_checks();
                    state.status_toast = "Deleted copper track".into();
                } else if let Some(vuuid) = state.selected_via_uuid.take() {
                    let _ = state.engine_mut().apply(Transaction::human(
                        "Delete via",
                        vec![Command::PcbDeleteItem { uuid: vuuid }],
                    ));
                    state.refresh_checks();
                    state.status_toast = "Deleted via".into();
                } else {
                    let refs: Vec<String> = state.selected_refs.iter().cloned().collect();
                    if !refs.is_empty() {
                        let cmds: Vec<Command> = refs
                            .into_iter()
                            .map(|r| {
                                if state.view == PrimaryView::Schematic {
                                    Command::SchDeleteItem { uuid: r }
                                } else {
                                    Command::PcbDeleteItem { uuid: r }
                                }
                            })
                            .collect();
                        let _ = state
                            .engine_mut()
                            .apply(Transaction::human("Delete selected items", cmds));
                        state.selected_refs.clear();
                        state.refresh_checks();
                    }
                }
            }
        }
    });
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();

    let mut snap_out: Option<PathBuf> = None;
    let mut gui_snap_out: Option<PathBuf> = None;
    let mut view_str: Option<String> = None;
    let mut split_str: Option<String> = None;
    let mut theme_str = String::from("cold");
    let mut size = (1540u32, 940u32);
    let mut highlight: Option<String> = None;
    let mut active_layer_override: Option<String> = None;
    let mut focus_layer_flag = false;
    let mut run_spice = false;
    let mut open_palette = false;
    let mut palette_query = String::new();
    let mut open_agent = false;
    let mut zoom_override: Option<f32> = None;
    let mut project_path: Option<PathBuf> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--snap" if i + 1 < args.len() => {
                snap_out = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--gui-snap" if i + 1 < args.len() => {
                gui_snap_out = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--view" | "--scene" if i + 1 < args.len() => {
                view_str = Some(args[i + 1].clone());
                i += 2;
            }
            "--split" if i + 1 < args.len() => {
                split_str = Some(args[i + 1].clone());
                i += 2;
            }
            "--theme" if i + 1 < args.len() => {
                theme_str = args[i + 1].clone();
                i += 2;
            }
            "--layer" if i + 1 < args.len() => {
                active_layer_override = Some(args[i + 1].clone());
                i += 2;
            }
            "--focus-layer" => {
                focus_layer_flag = true;
                i += 1;
            }
            "--size" if i + 1 < args.len() => {
                if let Some((w, h)) = args[i + 1].split_once('x') {
                    size = (w.parse().unwrap_or(1540), h.parse().unwrap_or(940));
                }
                i += 2;
            }
            "--zoom" if i + 1 < args.len() => {
                zoom_override = args[i + 1].parse::<f32>().ok();
                i += 2;
            }
            "--highlight" if i + 1 < args.len() => {
                highlight = Some(args[i + 1].clone());
                i += 2;
            }
            "--run-spice" => {
                run_spice = true;
                i += 1;
            }
            "--open-palette" => {
                open_palette = true;
                i += 1;
            }
            "--palette-query" if i + 1 < args.len() => {
                open_palette = true;
                palette_query = args[i + 1].clone();
                i += 2;
            }
            "--open-agent" => {
                open_agent = true;
                i += 1;
            }
            "--version" | "-V" => {
                println!("BiruniCAD {}", biruni_engine::version());
                return;
            }
            other if !other.starts_with('-') => {
                project_path = Some(PathBuf::from(other));
                i += 1;
            }
            _ => {
                i += 1;
            }
        }
    }

    let opened_engine: Option<Engine> = match project_path {
        Some(p) => match Engine::open(&p) {
            Ok(e) => Some(e),
            Err(err) => {
                eprintln!("Failed to open {}: {}", p.display(), err);
                std::process::exit(1);
            }
        },
        None => None,
    };

    let appearance = if theme_str == "porcelain" || theme_str == "light" {
        Appearance::Porcelain
    } else {
        Appearance::Cold
    };

    if let Some(out) = snap_out {
        let engine = opened_engine.unwrap_or_default();
        let kind = match view_str.as_deref().unwrap_or("board") {
            "schematic" | "sch" => RenderTargetKind::Schematic,
            "3d" | "studio" => RenderTargetKind::Studio3D,
            "gerber" => RenderTargetKind::Gerber,
            _ => RenderTargetKind::Board,
        };
        let opts = RenderOptions {
            width_px: size.0,
            height_px: size.1,
            appearance,
            highlight_ref: highlight,
            ..RenderOptions::default()
        };
        let drc = run_drc(&engine.pcb, &engine.project, &RuleSet::from_project(&engine.project));
        if let Err(e) = save_snapshot_png(&engine, kind, &drc.violations, &opts, &out) {
            eprintln!("Snapshot render failed: {}", e);
            std::process::exit(1);
        }
        println!("Saved BiruniCAD {:?} snapshot to {}", kind, out.display());
        return;
    }

    let initial_title = match &opened_engine {
        Some(eng) => format!("BiruniCAD {} — {}", biruni_engine::version(), eng.display_filename()),
        None => format!("BiruniCAD {} — Project Hub (.bircad)", biruni_engine::version()),
    };
    let native_options = eframe::NativeOptions {
        depth_buffer: 24,
        multisampling: 4,
        viewport: egui::ViewportBuilder::default()
            .with_title(&initial_title)
            .with_inner_size([size.0 as f32, size.1 as f32])
            .with_min_inner_size([1024.0, 640.0]),
        ..Default::default()
    };

    let mut state = BiruniAppState::new(opened_engine);
    state.appearance = appearance;

    if let Some(vs) = view_str.as_deref() {
        state.view = match vs {
            "home" | "welcome" => PrimaryView::Home,
            "schematic" | "sch" => {
                state.has_open_project = true;
                PrimaryView::Schematic
            }
            "3d" | "studio" => {
                state.has_open_project = true;
                PrimaryView::Studio3D
            }
            "libraries" | "lib" => {
                state.has_open_project = true;
                PrimaryView::Libraries
            }
            "gerber" => {
                state.has_open_project = true;
                state.refresh_gerbers();
                PrimaryView::Gerber
            }
            "assembly" | "bom" => {
                state.has_open_project = true;
                PrimaryView::Assembly
            }
            _ => {
                state.has_open_project = true;
                PrimaryView::Board
            }
        };
    }

    if let Some(sp) = split_str.as_deref() {
        state.has_open_project = true;
        if state.view == PrimaryView::Home {
            state.view = PrimaryView::Board;
        }
        state.split_mode = match sp {
            "sch-board" | "sch+pcb" => SplitMode::SchAndBoard,
            "board-3d" | "pcb+3d" => SplitMode::BoardAnd3D,
            _ => SplitMode::Single,
        };
    }
    if let Some(l) = active_layer_override {
        state.active_pcb_layer = l.clone();
        state.hidden_layers.remove(&l);
    }
    if focus_layer_flag {
        state.focus_active_layer = true;
    }
    if let Some(ref_name) = highlight.as_deref() {
        state.select_and_cross_probe(ref_name, zoom_override.is_some());
    }
    if let Some(z) = zoom_override {
        state.pcb_cam.zoom_px_per_mm = z;
        state.pcb_cam.initialized = true;
        state.sch_cam.zoom_px_per_mm = z;
        state.sch_cam.initialized = true;
    }
    if run_spice {
        state.run_spice_action();
    }
    if open_palette {
        state.palette_open = true;
        state.palette_query = palette_query;
    }
    if open_agent {
        state.agent_bar_open = true;
        state.agent_prompt = "Set stackup to 4-layer JLCPCB 7628".into();
        state.submit_agent_prompt();
    }

    if let Err(err) = eframe::run_native(
        "BiruniCAD",
        native_options,
        Box::new(move |_cc| {
            Ok(Box::new(BiruniDesktopApp {
                state,
                fonts_installed: false,
                last_title: initial_title,
                gui_snap_out,
                frame_counter: 0,
                snap_requested: false,
            }))
        }),
    ) {
        eprintln!("BiruniCAD GUI error: {}", err);
        std::process::exit(1);
    }
}
