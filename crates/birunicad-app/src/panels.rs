use crate::canvas::{
    draw_gerber_canvas, draw_pcb_canvas, draw_schematic_canvas, draw_studio_3d_canvas,
};
use crate::icons::{CadIcon, home_action_card, left_tool_tile, paint_cad_icon, toolbar_icon_btn};
use crate::state::{
    ActiveTool, BiruniAppState, PrimaryView, RightDockTab, SilkDisplayMode, SplitMode,
};
use crate::ui_theme::{to_color32, workstation_palette};
use biruni_checks::{ConstraintKind, Severity};
use biruni_engine::{Command, Transaction, command_registry};
use biruni_fab::{
    GerberAperture, export_all_gerbers, export_excellon_drill, export_interactive_bom_html,
    export_step_ap214, import_third_party_project,
};
use biruni_render::{Appearance, LayerPalette};
use egui::{Color32, CornerRadius, FontId, Rect, RichText, ScrollArea, Sense, Stroke, Ui, Vec2};
use egui_plot::{Legend, Line, Plot, PlotPoints};
use std::path::PathBuf;

pub fn draw_top_document_bar(ctx: &egui::Context, state: &mut BiruniAppState) {
    let wp = workstation_palette(state.appearance);

    // ROW 1: 30px Workstation Menu & Open Project Tabs Bar (Zero "Demos" menu!)
    egui::TopBottomPanel::top("biruni_menu_strip")
        .exact_height(30.0)
        .frame(
            egui::Frame::NONE
                .fill(wp.header_bg)
                .inner_margin(egui::Margin::symmetric(10, 3))
                .stroke(Stroke::new(1.0_f32, wp.border)),
        )
        .show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                let (logo_r, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                paint_cad_icon(ui.painter(), logo_r, CadIcon::PcbBoard, wp.text_primary, wp.accent);
                ui.label(
                    RichText::new(format!("BIRUNICAD {}", biruni_engine::version()))
                        .monospace()
                        .strong()
                        .size(12.0)
                        .color(wp.accent),
                );
                ui.separator();

                // Professional CAD Menu Bar
                ui.menu_button(RichText::new("File").size(12.2), |ui| {
                    if ui.button("New Project (.bircad)...  [Ctrl+N]").clicked() {
                        state.view = PrimaryView::Home;
                        state.split_mode = SplitMode::Single;
                        ui.close_menu();
                    }
                    if ui.button("Open Project (.bircad / .kicad_pro)...  [Ctrl+O]").clicked() {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter(
                                "BiruniCAD & KiCad Projects (.bircad, .kicad_pro)",
                                &["bircad", "kicad_pro", "kicad_pcb", "kicad_sch"],
                            )
                            .add_filter("BiruniCAD Project (.bircad)", &["bircad"])
                            .add_filter("KiCad 9/10 Project (.kicad_pro)", &["kicad_pro", "kicad_pcb", "kicad_sch"])
                            .pick_file()
                        {
                            if let Err(e) = state.open_project_file(&path) {
                                state.status_toast = e;
                            }
                        }
                        ui.close_menu();
                    }
                    if ui
                        .button("Import Third-Party CAD (Altium / Eagle / EasyEDA / Allegro / PADS / LTspice)...")
                        .clicked()
                    {
                        if let Some(path) = rfd::FileDialog::new().pick_file() {
                            match import_third_party_project(&path) {
                                Ok((eng, fmt)) => {
                                    state.status_toast = format!("Imported {} design", fmt.label());
                                    state.tabs.push(eng);
                                    state.active_tab = state.tabs.len() - 1;
                                    state.has_open_project = true;
                                    state.view = PrimaryView::Board;
                                    state.sch_cam.initialized = false;
                                    state.pcb_cam.initialized = false;
                                    state.refresh_checks();
                                }
                                Err(e) => state.status_toast = e,
                            }
                        }
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui.button("Save Project  [Ctrl+S]").clicked() {
                        state.save_current_project();
                        ui.close_menu();
                    }
                    if ui.button("Save As BiruniCAD Project (.bircad)...").clicked() {
                        if let Some(dest) = rfd::FileDialog::new()
                            .set_file_name(format!("{}.bircad", state.engine().project.name))
                            .add_filter("BiruniCAD Project (.bircad)", &["bircad"])
                            .save_file()
                        {
                            match state.engine_mut().save_as_bircad(&dest) {
                                Ok(saved) => {
                                    state.record_recent_project(&saved);
                                    state.status_toast = format!("Saved {}", saved.display());
                                }
                                Err(e) => state.status_toast = e,
                            }
                        }
                        ui.close_menu();
                    }
                    if ui.button("Export as KiCad 10 Project (.kicad_pro / .kicad_sch / .kicad_pcb)...").clicked() {
                        if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                            let name = state.engine().project.name.clone();
                            let pro_p = folder.join(format!("{}.kicad_pro", name));
                            let sch_p = folder.join(format!("{}.kicad_sch", name));
                            let pcb_p = folder.join(format!("{}.kicad_pcb", name));
                            let prev_bircad = state.engine().bircad_path.clone();
                            state.engine_mut().bircad_path = None;
                            state.engine_mut().project.pro_path = Some(pro_p.clone());
                            state.engine_mut().schematic.path = Some(sch_p);
                            state.engine_mut().pcb.path = Some(pcb_p);
                            match state.engine_mut().save() {
                                Ok(_) => state.status_toast = format!("Exported KiCad 10 project to {}", pro_p.display()),
                                Err(e) => state.status_toast = e,
                            }
                            state.engine_mut().bircad_path = prev_bircad;
                        }
                        ui.close_menu();
                    }
                    if ui.button("Export Gerber X2 + Excellon Drill + STEP AP214").clicked() {
                        let out = state.work_output_dir().join(&state.engine().project.name);
                        let _ = std::fs::create_dir_all(&out);
                        if let Ok(files) = export_all_gerbers(&state.engine().pcb, &out, &state.engine().project.name) {
                            let _ = std::fs::write(out.join("drill.drl"), export_excellon_drill(&state.engine().pcb));
                            let _ = std::fs::write(out.join("assembly.step"), export_step_ap214(&state.engine().pcb));
                            state.status_toast = format!("Exported {} files to {}", files.len() + 2, out.display());
                        }
                        ui.close_menu();
                    }
                });

                ui.menu_button(RichText::new("Edit").size(12.2), |ui| {
                    if ui.button("Undo  [Ctrl+Z]").clicked() {
                        if let Some(lbl) = state.engine_mut().undo() {
                            state.status_toast = format!("Undo: {}", lbl);
                            state.refresh_checks();
                        }
                        ui.close_menu();
                    }
                    if ui.button("Redo  [Ctrl+Y]").clicked() {
                        if let Some(lbl) = state.engine_mut().redo() {
                            state.status_toast = format!("Redo: {}", lbl);
                            state.refresh_checks();
                        }
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui.button("Command Search  [Ctrl+K]").clicked() {
                        state.palette_open = true;
                        ui.close_menu();
                    }
                });

                ui.menu_button(RichText::new("View").size(12.2), |ui| {
                    if ui.button("Project Hub / Welcome Screen").clicked() {
                        state.view = PrimaryView::Home;
                        state.split_mode = SplitMode::Single;
                        ui.close_menu();
                    }
                    ui.separator();
                    ui.checkbox(&mut state.left_dock_open, "Left Layer & Object Inspector");
                    ui.checkbox(&mut state.right_dock_open, "Right Engineering & DRC Dock");
                    ui.separator();
                    ui.checkbox(&mut state.focus_active_layer, "Focus Active Copper Layer [H]");
                    ui.checkbox(&mut state.show_zone_fills, "Filled Copper Zones");
                    ui.checkbox(&mut state.show_ratsnest, "Ratsnest Airwires");
                    ui.checkbox(&mut state.show_pad_nets, "Pad & Track Net Labels");
                    ui.checkbox(&mut state.show_hop_overs, "Schematic Wire Hop-Overs");
                    ui.separator();
                    if ui.button("Standard Clean PCB View (Hide Fab/Courtyard Clutter)").clicked() {
                        state.apply_layer_preset("standard");
                        ui.close_menu();
                    }
                    if ui.button("Fit Active Canvas to Extents").clicked() {
                        state.sch_cam.initialized = false;
                        state.pcb_cam.initialized = false;
                        state.gerber_cam.initialized = false;
                        ui.close_menu();
                    }
                });

                ui.menu_button(RichText::new("Route").size(12.2), |ui| {
                    if ui.button("Interactive 45° Walk-Around Copper Router  [X]").clicked() {
                        state.view = PrimaryView::Board;
                        state.tool = ActiveTool::RouteTrack;
                        state.pending_anchor = None;
                        ui.close_menu();
                    }
                    if ui.button("Coupled Differential Pair  [6]").clicked() {
                        state.view = PrimaryView::Board;
                        state.tool = ActiveTool::RouteDiffPair;
                        state.pending_anchor = None;
                        ui.close_menu();
                    }
                    if ui.button("Time-Domain Serpentine Delay Tuner  [7]").clicked() {
                        state.view = PrimaryView::Board;
                        state.tool = ActiveTool::TuneTrack;
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui.button("Rebuild & Fill All Copper Zones").clicked() {
                        state.run_fill_zones_action();
                        ui.close_menu();
                    }
                    if ui.button("Run Multi-Layer A* Autorouter").clicked() {
                        state.run_autorouter_action();
                        ui.close_menu();
                    }
                });

                ui.menu_button(RichText::new("Fabrication").size(12.2), |ui| {
                    if ui.button("Generate Ready-to-Order Fab ZIP (Gerber X2 + Drill + BOM + CPL)").clicked() {
                        state.trigger_plugin("plugin.fab_bundle");
                        ui.close_menu();
                    }
                    if ui.button("Export Interactive HTML iBOM").clicked() {
                        let rows = state.current_bom();
                        let dir = state.work_output_dir();
                        let _ = std::fs::create_dir_all(&dir);
                        let out = dir.join(format!("{}-ibom.html", state.engine().project.name));
                        if std::fs::write(&out, export_interactive_bom_html(&state.engine().project.name, &rows)).is_ok() {
                            state.status_toast = format!("Exported HTML iBOM to {}", out.display());
                        }
                        ui.close_menu();
                    }
                    if ui.button("Export 3D STEP AP214 + Blender Scene").clicked() {
                        state.trigger_plugin("plugin.open_in_blender");
                        ui.close_menu();
                    }
                });

                if state.has_open_project {
                    ui.separator();
                    let mut switch_tab = None;
                    for (idx, eng) in state.tabs.iter().enumerate() {
                        let fname = eng.display_filename();
                        let title = if eng.is_dirty() {
                            format!("{} *", fname)
                        } else {
                            fname
                        };
                        if ui
                            .selectable_label(
                                idx == state.active_tab && state.view != PrimaryView::Home,
                                RichText::new(title).monospace().size(11.5),
                            )
                            .clicked()
                        {
                            switch_tab = Some(idx);
                        }
                    }
                    if let Some(t) = switch_tab {
                        state.active_tab = t;
                        if state.view == PrimaryView::Home {
                            state.view = PrimaryView::Board;
                        }
                        state.sch_cam.initialized = false;
                        state.pcb_cam.initialized = false;
                        state.gerber_cam.initialized = false;
                        state.cached_gerbers.clear();
                        state.refresh_checks();
                    }
                }

                // Right-Aligned Theme, Command Search, Agent & DRC Status Badges
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let theme_lbl = match state.appearance {
                        Appearance::Cold => "LIGHT THEME",
                        Appearance::Porcelain => "DARK THEME",
                    };
                    if ui.button(RichText::new(theme_lbl).monospace().size(11.0)).clicked() {
                        state.appearance = match state.appearance {
                            Appearance::Cold => Appearance::Porcelain,
                            Appearance::Porcelain => Appearance::Cold,
                        };
                    }

                    let prop_n = state.engine().proposals.len();
                    let ag_lbl = if prop_n > 0 {
                        format!("AGENT ({}) [Ctrl+J]", prop_n)
                    } else {
                        "AGENT [Ctrl+J]".into()
                    };
                    if ui
                        .selectable_label(state.agent_bar_open, RichText::new(ag_lbl).monospace().size(11.0))
                        .clicked()
                    {
                        state.agent_bar_open = !state.agent_bar_open;
                    }

                    if ui
                        .selectable_label(state.palette_open, RichText::new("SEARCH [Ctrl+K]").monospace().size(11.0))
                        .clicked()
                    {
                        state.palette_open = !state.palette_open;
                    }

                    if state.has_open_project {
                        let errs = state.drc_report.violations.len();
                        let unconn = state.drc_report.unconnected_count;
                        let badge_col = if errs == 0 && unconn == 0 { wp.ok } else { wp.err };
                        if ui
                            .button(
                                RichText::new(format!("DRC: {} ERR · {} OPEN", errs, unconn))
                                    .monospace()
                                    .size(11.0)
                                    .color(badge_col),
                            )
                            .clicked()
                        {
                            if state.view == PrimaryView::Home {
                                state.view = PrimaryView::Board;
                            }
                            state.right_dock_open = true;
                            state.right_dock_tab = RightDockTab::Checks;
                            state.refresh_checks();
                        }
                    }
                });
            });
        });

    // ROW 2: Spacious 40px Vector-Icon Mode Switcher & Engineering Action Ribbon
    egui::TopBottomPanel::top("biruni_mode_ribbon")
        .exact_height(40.0)
        .frame(
            egui::Frame::NONE
                .fill(wp.ribbon_bg)
                .inner_margin(egui::Margin::symmetric(8, 4))
                .stroke(Stroke::new(1.0_f32, wp.border)),
        )
        .show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 3.5;

                // Home / Project Hub button
                if toolbar_icon_btn(ui, CadIcon::Home, "Home", state.view == PrimaryView::Home, &wp)
                    .on_hover_text("Project Hub — Create New .bircad or Open Existing Project")
                    .clicked()
                {
                    state.view = PrimaryView::Home;
                    state.split_mode = SplitMode::Single;
                }

                if toolbar_icon_btn(ui, CadIcon::Save, "Save", false, &wp)
                    .on_hover_text("Save Current Project [Ctrl+S]")
                    .clicked()
                {
                    state.save_current_project();
                }
                if state.view != PrimaryView::Home {
                    if toolbar_icon_btn(ui, CadIcon::Undo, "Undo", false, &wp)
                        .on_hover_text("Undo Last Transaction [Ctrl+Z]")
                        .clicked()
                    {
                        if let Some(lbl) = state.engine_mut().undo() {
                            state.status_toast = format!("Undo: {}", lbl);
                            state.refresh_checks();
                        }
                    }
                    if toolbar_icon_btn(ui, CadIcon::Redo, "Redo", false, &wp)
                        .on_hover_text("Redo Transaction [Ctrl+Y]")
                        .clicked()
                    {
                        if let Some(lbl) = state.engine_mut().redo() {
                            state.status_toast = format!("Redo: {}", lbl);
                            state.refresh_checks();
                        }
                    }
                }

                ui.separator();

                // 6 Enlarged Vector-Icon Workspace Tabs
                for v in PrimaryView::WORKSPACE_VIEWS {
                    let active = state.view == v && state.split_mode == SplitMode::Single;
                    if toolbar_icon_btn(ui, v.icon(), v.label(), active, &wp).clicked() {
                        state.has_open_project = true;
                        state.view = v;
                        state.split_mode = SplitMode::Single;
                        if v == PrimaryView::Gerber && state.cached_gerbers.is_empty() {
                            state.refresh_gerbers();
                        }
                    }
                }

                if state.view != PrimaryView::Home {
                    ui.separator();
                    let split_txt = match state.split_mode {
                        SplitMode::Single => "Split: Off",
                        SplitMode::SchAndBoard => "Sch+PCB",
                        SplitMode::BoardAnd3D => "PCB+3D",
                    };
                    if ui
                        .add_sized([72.0, 30.0], egui::Button::new(RichText::new(split_txt).size(11.4)))
                        .clicked()
                    {
                        state.split_mode = match state.split_mode {
                            SplitMode::Single => SplitMode::SchAndBoard,
                            SplitMode::SchAndBoard => SplitMode::BoardAnd3D,
                            SplitMode::BoardAnd3D => SplitMode::Single,
                        };
                    }
                }

                // Context-Sensitive Quick Controls for the Active View
                match state.view {
                    PrimaryView::Board => {
                        ui.separator();
                        for (short, lname, col) in [
                            ("F.Cu", "F.Cu", Color32::from_rgb(226, 74, 59)),
                            ("B.Cu", "B.Cu", Color32::from_rgb(59, 130, 246)),
                        ] {
                            let is_act = state.active_pcb_layer == lname;
                            if ui
                                .add_sized(
                                    [48.0, 30.0],
                                    egui::Button::new(
                                        RichText::new(short)
                                            .size(11.4)
                                            .strong()
                                            .color(if is_act { col } else { wp.text_primary }),
                                    )
                                    .selected(is_act),
                                )
                                .on_hover_text(format!("Activate {} on top [1 / 2]", lname))
                                .clicked()
                            {
                                state.active_pcb_layer = lname.into();
                                state.hidden_layers.remove(lname);
                            }
                        }

                        if toolbar_icon_btn(
                            ui,
                            CadIcon::FocusLayer,
                            "Focus",
                            state.focus_active_layer,
                            &wp,
                        )
                        .on_hover_text("Dim inactive copper & opposite-side silkscreen for crystal-clear single-layer editing [H]")
                        .clicked()
                        {
                            state.focus_active_layer = !state.focus_active_layer;
                        }

                        if ui
                            .add_sized(
                                [68.0, 30.0],
                                egui::Button::new(RichText::new(state.silk_mode.label()).size(11.2)),
                            )
                            .on_hover_text("Cycle Silkscreen Legend Visibility (Top Only / Both / Bottom Only / Off)")
                            .clicked()
                        {
                            state.silk_mode = state.silk_mode.cycle();
                            state.apply_silk_mode();
                        }

                        ui.add_sized(
                            [60.0, 28.0],
                            egui::DragValue::new(&mut state.route_width_mm)
                                .speed(0.02)
                                .range(0.08..=5.0)
                                .suffix("mm"),
                        );

                        if toolbar_icon_btn(ui, CadIcon::CopperZone, "Zones", false, &wp)
                            .on_hover_text("Recalculate & Fill All Copper Pours")
                            .clicked()
                        {
                            state.run_fill_zones_action();
                        }
                        if toolbar_icon_btn(ui, CadIcon::Autoroute, "RouteAll", false, &wp)
                            .on_hover_text("Run Multi-Layer A* Autorouter")
                            .clicked()
                        {
                            state.run_autorouter_action();
                        }
                    }
                    PrimaryView::Schematic => {
                        ui.separator();
                        if ui.add_sized([82.0, 30.0], egui::Button::new("Annotate")).clicked() {
                            let _ = state.engine_mut().apply(Transaction::human(
                                "Auto-annotate schematic",
                                vec![Command::SchAnnotate],
                            ));
                            state.refresh_checks();
                        }
                        if ui.add_sized([112.0, 30.0], egui::Button::new("Sync -> PCB [F8]")).clicked() {
                            let _ = state.engine_mut().apply(Transaction::human(
                                "Sync Schematic to PCB",
                                vec![Command::UpdatePcbFromSchematic],
                            ));
                            state.refresh_checks();
                        }
                        if ui.add_sized([108.0, 30.0], egui::Button::new("Run SPICE [F9]")).clicked() {
                            state.run_spice_action();
                        }
                    }
                    PrimaryView::Studio3D => {
                        ui.separator();
                        for (lbl, val) in [
                            ("Green", "Green"),
                            ("Black", "Matte Black"),
                            ("Blue", "Blue"),
                            ("Red", "Red"),
                            ("Purple", "Purple"),
                            ("White", "White"),
                        ] {
                            let active = state.engine().pcb.stackup.solder_mask_color == val;
                            if ui
                                .add_sized([54.0, 28.0], egui::Button::new(RichText::new(lbl).size(11.2)).selected(active))
                                .clicked()
                            {
                                state.engine_mut().pcb.stackup.solder_mask_color = val.into();
                            }
                        }
                    }
                    PrimaryView::Gerber => {
                        ui.separator();
                        if ui
                            .add_sized(
                                [140.0, 30.0],
                                egui::Button::new("Composite CAM Stack").selected(state.gerber_composite_mode),
                            )
                            .clicked()
                        {
                            state.gerber_composite_mode = true;
                        }
                        if ui
                            .add_sized(
                                [98.0, 30.0],
                                egui::Button::new("Solo Layer").selected(!state.gerber_composite_mode),
                            )
                            .clicked()
                        {
                            state.gerber_composite_mode = false;
                        }
                        if ui.add_sized([130.0, 30.0], egui::Button::new("Rebuild Gerber X2")).clicked() {
                            state.refresh_gerbers();
                        }
                        ui.checkbox(&mut state.show_gerber_source, "Raw G-Code");
                    }
                    _ => {}
                }
            });
        });
}

/// Far-Left Enlarged 66px CAD Tool Dock with 56x48 px Custom Vector Icon + Label Tiles!
pub fn draw_left_tool_strip(ctx: &egui::Context, state: &mut BiruniAppState) {
    if state.view == PrimaryView::Home {
        return;
    }
    let wp = workstation_palette(state.appearance);
    egui::SidePanel::left("biruni_cad_tool_strip")
        .exact_width(66.0)
        .resizable(false)
        .frame(
            egui::Frame::NONE
                .fill(wp.header_bg)
                .inner_margin(egui::Margin::symmetric(5, 6))
                .stroke(Stroke::new(1.0_f32, wp.border)),
        )
        .show(ctx, |ui| {
            ScrollArea::vertical().id_salt("left_tools_scroll").show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.spacing_mut().item_spacing.y = 5.0;

                    let tools: &[ActiveTool] = match state.view {
                        PrimaryView::Schematic => &[
                            ActiveTool::Select,
                            ActiveTool::Lasso,
                            ActiveTool::Measure,
                            ActiveTool::DrawWire,
                            ActiveTool::DrawBus,
                            ActiveTool::PlaceSymbol,
                            ActiveTool::PlaceLabel,
                            ActiveTool::PlaceNoConnect,
                        ],
                        _ => &[
                            ActiveTool::Select,
                            ActiveTool::Lasso,
                            ActiveTool::Measure,
                            ActiveTool::RouteTrack,
                            ActiveTool::RouteDiffPair,
                            ActiveTool::TuneTrack,
                            ActiveTool::PlaceVia,
                            ActiveTool::DrawZone,
                            ActiveTool::AddSilkText,
                        ],
                    };

                    for &t in tools {
                        let active = state.tool == t;
                        if left_tool_tile(ui, t.icon(), t.short_label(), t.tooltip(), active, &wp).clicked() {
                            state.tool = t;
                            state.pending_anchor = None;
                            if t == ActiveTool::Measure {
                                state.measure_start = None;
                                state.measure_end = None;
                            }
                        }
                    }

                    ui.separator();
                    if left_tool_tile(
                        ui,
                        CadIcon::ZoomFit,
                        "FitView",
                        "Fit Entire Design to Viewport",
                        false,
                        &wp,
                    )
                    .clicked()
                    {
                        state.sch_cam.initialized = false;
                        state.pcb_cam.initialized = false;
                        state.gerber_cam.initialized = false;
                        state.cam_3d_yaw = -28.0;
                        state.cam_3d_pitch = 48.0;
                        state.cam_3d_zoom = 1.15;
                        state.cam_3d_target = [0.0, 0.0, 0.8];
                    }
                });
            });
        });
}

/// Bottom 26px Monospace Precision CAD Telemetry Bar (`X`, `Y`, `dX`, `dY`, `Dist`, `Grid`, `Units`, `Layer`, `FPS`).
pub fn draw_bottom_editing_palette_and_status(ctx: &egui::Context, state: &mut BiruniAppState) {
    let wp = workstation_palette(state.appearance);
    egui::TopBottomPanel::bottom("biruni_telemetry_bar")
        .exact_height(26.0)
        .frame(
            egui::Frame::NONE
                .fill(wp.header_bg)
                .inner_margin(egui::Margin::symmetric(10, 3))
                .stroke(Stroke::new(1.0_f32, wp.border)),
        )
        .show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                if state.view == PrimaryView::Home {
                    ui.label(
                        RichText::new("NATIVE FORMAT: .bircad   |   COMPATIBILITY: KiCad 9 & KiCad 10 (.kicad_pro / .kicad_sch / .kicad_pcb)")
                            .monospace()
                            .size(11.0)
                            .color(wp.text_primary),
                    );
                    ui.separator();
                    ui.label(RichText::new(&state.status_toast).monospace().size(11.0).color(wp.accent));
                    return;
                }

                let dx = state.cursor_world.x - state.relative_origin.x;
                let dy = state.cursor_world.y - state.relative_origin.y;
                let dist = (dx * dx + dy * dy).sqrt();

                let coord_str = if state.units_mm {
                    format!(
                        "X {:+8.3} mm   Y {:+8.3} mm  |  dX {:+7.3}   dY {:+7.3}   Dist {:7.3} mm",
                        state.cursor_world.x, state.cursor_world.y, dx, dy, dist
                    )
                } else {
                    format!(
                        "X {:+8.1} mil  Y {:+8.1} mil |  dX {:+7.1}   dY {:+7.1}   Dist {:7.1} mil",
                        state.cursor_world.x / 0.0254,
                        state.cursor_world.y / 0.0254,
                        dx / 0.0254,
                        dy / 0.0254,
                        dist / 0.0254
                    )
                };
                ui.label(RichText::new(coord_str).monospace().size(11.0).color(wp.text_primary));
                ui.separator();

                if ui
                    .button(RichText::new(if state.units_mm { "MM [U]" } else { "MIL [U]" }).monospace().size(10.5))
                    .clicked()
                {
                    state.units_mm = !state.units_mm;
                }

                ui.menu_button(
                    RichText::new(format!("GRID: {:.3} mm", state.grid_step_mm)).monospace().size(10.5),
                    |ui| {
                        for g in [0.1, 0.25, 0.5, 1.0, 1.27, 2.54] {
                            if ui.button(format!("{:.3} mm ({:.1} mil)", g, g / 0.0254)).clicked() {
                                state.grid_step_mm = g;
                                ui.close_menu();
                            }
                        }
                    },
                );

                ui.separator();
                ui.label(
                    RichText::new(&state.status_toast)
                        .monospace()
                        .size(10.8)
                        .color(wp.text_muted),
                );

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{:.0} FPS", state.fps_smoothed))
                            .monospace()
                            .size(10.8)
                            .color(wp.ok),
                    );
                    ui.separator();
                    ui.label(
                        RichText::new(format!(
                            "LAYER: {}  |  TOOL: {}",
                            state.active_pcb_layer,
                            state.tool.short_label()
                        ))
                        .monospace()
                        .size(10.8)
                        .color(wp.accent),
                    );
                });
            });
        });
}

/// Left Dockable CAD Manager (Clean Layer Manager, Silkscreen Controls, Sheet Tree, and Track/Via/Footprint Inspector).
pub fn draw_left_navigator_and_inspector(ctx: &egui::Context, state: &mut BiruniAppState) {
    if !state.left_dock_open || state.view == PrimaryView::Home {
        return;
    }
    let wp = workstation_palette(state.appearance);
    egui::SidePanel::left("biruni_left_manager")
        .default_width(256.0)
        .width_range(215.0..=360.0)
        .frame(
            egui::Frame::NONE
                .fill(wp.panel_bg)
                .inner_margin(egui::Margin::same(8))
                .stroke(Stroke::new(1.0_f32, wp.border)),
        )
        .show(ctx, |ui| {
            ScrollArea::vertical().id_salt("left_mgr_scroll").show(ui, |ui| {
                match state.view {
                    PrimaryView::Schematic => {
                        ui.label(RichText::new("SHEET HIERARCHY").monospace().strong().size(11.5).color(wp.accent));
                        let root_title = format!("/ {} (Root)", state.engine().project.name);
                        if ui.selectable_label(state.active_subsheet.is_none(), RichText::new(root_title).monospace().size(11.2)).clicked() {
                            state.active_subsheet = None;
                            state.sch_cam.initialized = false;
                        }
                        let sheets: Vec<(usize, String, String)> = state
                            .engine()
                            .schematic
                            .sheets
                            .iter()
                            .enumerate()
                            .map(|(i, s)| (i, s.name.clone(), s.file.clone()))
                            .collect();
                        for (idx, nm, file) in sheets {
                            if ui
                                .selectable_label(
                                    state.active_subsheet == Some(idx),
                                    RichText::new(format!("  ├─ {} ({})", nm, file)).monospace().size(10.8),
                                )
                                .clicked()
                            {
                                state.active_subsheet = Some(idx);
                                state.sch_cam.initialized = false;
                            }
                        }
                        ui.separator();
                        ui.label(RichText::new("QUICK SYMBOL PLACE").monospace().strong().size(11.5).color(wp.accent));
                        for (lbl, id) in [
                            ("Resistor (Device:R)", "Device:R"),
                            ("Capacitor (Device:C)", "Device:C"),
                            ("LED (Device:LED)", "Device:LED"),
                            ("L7805 5V Reg", "Regulator_Linear:L7805"),
                            ("VCC Rail", "power:VCC"),
                            ("GND Rail", "power:GND"),
                        ] {
                            if ui.selectable_label(state.place_lib_id == id, lbl).clicked() {
                                state.place_lib_id = id.into();
                                state.tool = ActiveTool::PlaceSymbol;
                            }
                        }
                    }
                    PrimaryView::Board => {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("COPPER & LAYERS").monospace().strong().size(11.5).color(wp.accent));
                            egui::ComboBox::from_id_salt("pal_mode")
                                .width(86.0)
                                .selected_text(state.layer_palette.name())
                                .show_ui(ui, |ui| {
                                    for p in LayerPalette::ALL {
                                        ui.selectable_value(&mut state.layer_palette, p, p.name());
                                    }
                                });
                        });

                        // 1-Click Layer View Presets
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                            for (lbl, code) in [
                                ("Standard", "standard"),
                                ("Copper Only", "copper_only"),
                                ("Top Side", "top_side"),
                                ("Bottom Side", "bottom_side"),
                                ("All", "all"),
                            ] {
                                if ui.button(RichText::new(lbl).size(11.0)).clicked() {
                                    state.apply_layer_preset(code);
                                }
                            }
                        });
                        ui.checkbox(&mut state.focus_active_layer, "Focus Active Copper Layer [H]");
                        ui.add_space(4.0);

                        let all_layers: Vec<String> = state.engine().pcb.layers.iter().map(|l| l.name.clone()).collect();
                        let primary_layers: Vec<String> = all_layers
                            .iter()
                            .filter(|l| l.ends_with(".Cu") || l.ends_with(".SilkS") || *l == "Edge.Cuts")
                            .cloned()
                            .collect();
                        let secondary_layers: Vec<String> = all_layers
                            .into_iter()
                            .filter(|l| !l.ends_with(".Cu") && !l.ends_with(".SilkS") && l != "Edge.Cuts")
                            .collect();

                        egui::Grid::new("pcb_primary_layer_grid")
                            .num_columns(3)
                            .spacing([8.0, 4.0])
                            .striped(true)
                            .show(ui, |ui| {
                                for lname in primary_layers {
                                    let mut vis = !state.hidden_layers.contains(&lname);
                                    if ui.checkbox(&mut vis, "").changed() {
                                        if vis {
                                            state.hidden_layers.remove(&lname);
                                        } else {
                                            state.hidden_layers.insert(lname.clone());
                                        }
                                    }
                                    let sw = to_color32(state.layer_palette.layer_color(&lname, state.appearance));
                                    let (r_sw, _) = ui.allocate_exact_size(Vec2::new(13.0, 13.0), Sense::hover());
                                    ui.painter().rect_filled(r_sw, 2.0, sw);

                                    let is_act = state.active_pcb_layer == lname;
                                    let friendly = match lname.as_str() {
                                        "F.Cu" => "F.Cu  (Top Copper)",
                                        "B.Cu" => "B.Cu  (Bottom Copper)",
                                        "F.SilkS" => "F.SilkS  (Top Legend)",
                                        "B.SilkS" => "B.SilkS  (Bot Legend)",
                                        "Edge.Cuts" => "Edge.Cuts  (Outline)",
                                        other => other,
                                    };
                                    if ui
                                        .selectable_label(is_act, RichText::new(friendly).monospace().size(11.0))
                                        .clicked()
                                    {
                                        state.active_pcb_layer = lname.clone();
                                        state.hidden_layers.remove(&lname);
                                    }
                                    ui.end_row();
                                }
                            });

                        ui.add_space(4.0);
                        ui.collapsing(RichText::new("Mask, Courtyard & Fab Layers").size(11.0), |ui| {
                            egui::Grid::new("pcb_sec_layer_grid")
                                .num_columns(3)
                                .spacing([6.0, 2.0])
                                .striped(true)
                                .show(ui, |ui| {
                                    for lname in secondary_layers {
                                        let mut vis = !state.hidden_layers.contains(&lname);
                                        if ui.checkbox(&mut vis, "").changed() {
                                            if vis {
                                                state.hidden_layers.remove(&lname);
                                            } else {
                                                state.hidden_layers.insert(lname.clone());
                                            }
                                        }
                                        let sw = to_color32(state.layer_palette.layer_color(&lname, state.appearance));
                                        let (r_sw, _) = ui.allocate_exact_size(Vec2::new(10.0, 10.0), Sense::hover());
                                        ui.painter().rect_filled(r_sw, 1.0, sw);
                                        let is_act = state.active_pcb_layer == lname;
                                        if ui
                                            .selectable_label(is_act, RichText::new(&lname).monospace().size(10.5))
                                            .clicked()
                                        {
                                            state.active_pcb_layer = lname;
                                        }
                                        ui.end_row();
                                    }
                                });
                        });

                        ui.separator();
                        ui.label(RichText::new("SILKSCREEN LEGEND").monospace().strong().size(11.2).color(wp.accent));
                        ui.horizontal(|ui| {
                            for (lbl, m) in [
                                ("Top", SilkDisplayMode::TopOnly),
                                ("Both", SilkDisplayMode::Both),
                                ("Bot", SilkDisplayMode::BottomOnly),
                                ("Off", SilkDisplayMode::Hidden),
                            ] {
                                if ui.selectable_label(state.silk_mode == m, lbl).clicked() {
                                    state.silk_mode = m;
                                    state.apply_silk_mode();
                                }
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.text_edit_singleline(&mut state.silk_draft_text);
                            if ui.button("Place [T]").clicked() {
                                state.tool = ActiveTool::AddSilkText;
                            }
                        });

                        ui.separator();
                        ui.label(RichText::new("STACKUP & IMPEDANCE").monospace().strong().size(11.2).color(wp.accent));
                        ui.horizontal(|ui| {
                            if ui.button("2-Layer 1.6mm").clicked() {
                                let _ = state.engine_mut().apply(Transaction::human(
                                    "Set 2-layer stackup",
                                    vec![Command::SetStackupPreset { preset: "2layer".into() }],
                                ));
                            }
                            if ui.button("4-Layer 7628").clicked() {
                                let _ = state.engine_mut().apply(Transaction::human(
                                    "Set 4-layer JLC7628 stackup",
                                    vec![Command::SetStackupPreset { preset: "jlc7628".into() }],
                                ));
                            }
                        });
                        ui.label(
                            RichText::new(&state.engine().pcb.stackup.preset_name)
                                .monospace()
                                .size(10.5)
                                .color(wp.text_muted),
                        );
                    }
                    PrimaryView::Studio3D => {
                        ui.label(RichText::new("3D CAMERA PRESETS").monospace().strong().size(11.5).color(wp.accent));
                        ui.horizontal_wrapped(|ui| {
                            for (lbl, y, p) in [
                                ("Isometric", -28.0, 48.0),
                                ("Top Face", 0.0, 88.5),
                                ("Bottom Face", 180.0, -88.5),
                                ("Front Edge", 0.0, 6.0),
                                ("Left Side", -90.0, 8.0),
                                ("Right Side", 90.0, 8.0),
                            ] {
                                if ui.button(lbl).clicked() {
                                    state.cam_3d_yaw = y;
                                    state.cam_3d_pitch = p;
                                    state.cam_3d_target = [0.0, 0.0, 0.8];
                                }
                            }
                        });
                        ui.separator();
                        ui.label(RichText::new("3D SUBSTRATE & FINISH").monospace().strong().size(11.5).color(wp.accent));
                        for mask in ["Green", "Matte Black", "Blue", "Red", "Purple", "White"] {
                            let cur = state.engine().pcb.stackup.solder_mask_color == mask;
                            if ui.selectable_label(cur, format!("Solder Mask: {}", mask)).clicked() {
                                state.engine_mut().pcb.stackup.solder_mask_color = mask.into();
                            }
                        }
                        ui.separator();
                        for fin in ["ENIG", "HASL"] {
                            let cur = state.engine().pcb.stackup.surface_finish == fin;
                            if ui.selectable_label(cur, format!("Surface Finish: {}", fin)).clicked() {
                                state.engine_mut().pcb.stackup.surface_finish = fin.into();
                            }
                        }
                        ui.separator();
                        if ui.button("Export STEP AP214 + Blender Scene").clicked() {
                            state.trigger_plugin("plugin.open_in_blender");
                        }
                    }
                    PrimaryView::Gerber => {
                        if state.cached_gerbers.is_empty() {
                            state.refresh_gerbers();
                        }
                        ui.label(RichText::new("GERBER X2 + DRILL STACK").monospace().strong().size(11.5).color(wp.accent));
                        let mut keys: Vec<String> = state.cached_gerbers.keys().cloned().collect();
                        keys.push("Drills.PTH".into());
                        keys.push("Drills.NPTH".into());

                        egui::Grid::new("gerber_cam_grid")
                            .num_columns(3)
                            .spacing([6.0, 3.0])
                            .striped(true)
                            .show(ui, |ui| {
                                for k in keys {
                                    let mut vis = state.gerber_visible_layers.contains(&k);
                                    if ui.checkbox(&mut vis, "").changed() {
                                        if vis {
                                            state.gerber_visible_layers.insert(k.clone());
                                        } else {
                                            state.gerber_visible_layers.remove(&k);
                                        }
                                    }
                                    let is_solo = !state.gerber_composite_mode && state.active_gerber_layer == k;
                                    if ui
                                        .selectable_label(is_solo, RichText::new(&k).monospace().size(10.8))
                                        .clicked()
                                    {
                                        if !k.starts_with("Drills.") {
                                            state.active_gerber_layer = k.clone();
                                            state.gerber_composite_mode = false;
                                        }
                                    }
                                    let count_txt = if k == "Drills.PTH" {
                                        format!("{} hits", state.cached_drill_hits.iter().filter(|h| h.plated).count())
                                    } else if k == "Drills.NPTH" {
                                        format!("{} hits", state.cached_drill_hits.iter().filter(|h| !h.plated).count())
                                    } else {
                                        let n = state.cached_gerbers.get(&k).map(|d| d.primitives.len()).unwrap_or(0);
                                        format!("{} obj", n)
                                    };
                                    ui.label(RichText::new(count_txt).monospace().size(10.0).color(wp.text_muted));
                                    ui.end_row();
                                }
                            });

                        ui.separator();
                        ui.label(
                            RichText::new(format!("APERTURES ({})", state.active_gerber_layer))
                                .monospace()
                                .strong()
                                .size(10.8)
                                .color(wp.accent),
                        );
                        if let Some(doc) = state.cached_gerbers.get(&state.active_gerber_layer) {
                            egui::Grid::new("gerber_ap_table")
                                .num_columns(2)
                                .striped(true)
                                .show(ui, |ui| {
                                    for (code, ap) in doc.apertures.iter().take(16) {
                                        ui.label(RichText::new(format!("D{}", code)).monospace().size(10.2));
                                        let desc = match ap {
                                            GerberAperture::Circle { diameter } => format!("Circle Ø{:.3} mm", diameter),
                                            GerberAperture::Rect { width, height } => format!("Rect {:.3}×{:.3}", width, height),
                                            GerberAperture::Oval { width, height } => format!("Obround {:.3}×{:.3}", width, height),
                                        };
                                        ui.label(RichText::new(desc).monospace().size(10.2).color(wp.text_muted));
                                        ui.end_row();
                                    }
                                });
                        }
                    }
                    _ => {
                        ui.label(RichText::new("COMPONENT LIBRARIES").monospace().strong().size(11.5).color(wp.accent));
                        ui.label(
                            RichText::new(format!(
                                "{} symbol libs · {} .pretty dirs",
                                state.engine().libraries.symbol_lib_files.len(),
                                state.engine().libraries.footprint_lib_dirs.len()
                            ))
                            .monospace()
                            .size(10.8)
                            .color(wp.text_muted),
                        );
                    }
                }

                // Striped Property Inspector for Active Selection (Track, Via, Footprint, or Net)
                ui.separator();
                ui.label(RichText::new("OBJECT INSPECTOR").monospace().strong().size(11.5).color(wp.accent));

                if let Some(tuuid) = state.selected_track_uuid.clone() {
                    let t_info = state
                        .engine()
                        .pcb
                        .tracks
                        .iter()
                        .find(|t| t.uuid == tuuid)
                        .map(|t| (t.layer.clone(), t.width, t.start.dist(t.end), state.engine().pcb.net_name(t.net_id).to_string()));

                    if let Some((mut t_layer, mut t_width, seg_len, net_nm)) = t_info {
                        let cu_opts = state.engine().pcb.copper_layers();
                        let mut changed = false;
                        egui::Grid::new("sel_track_grid").num_columns(2).striped(true).show(ui, |ui| {
                            ui.label("Type");
                            ui.label(RichText::new("Copper Track").monospace().strong());
                            ui.end_row();
                            ui.label("Net");
                            ui.label(RichText::new(if net_nm.is_empty() { "—" } else { &net_nm }).monospace());
                            ui.end_row();
                            ui.label("Length");
                            ui.label(RichText::new(format!("{:.3} mm", seg_len)).monospace());
                            ui.end_row();
                            ui.label("Layer");
                            egui::ComboBox::from_id_salt("trk_layer_cb")
                                .selected_text(&t_layer)
                                .show_ui(ui, |ui| {
                                    for cl in &cu_opts {
                                        if ui.selectable_value(&mut t_layer, cl.clone(), cl).changed() {
                                            changed = true;
                                        }
                                    }
                                });
                            ui.end_row();
                            ui.label("Width");
                            if ui
                                .add(egui::DragValue::new(&mut t_width).speed(0.02).range(0.08..=6.0).suffix(" mm"))
                                .changed()
                            {
                                changed = true;
                            }
                            ui.end_row();
                        });
                        if changed {
                            if let Some(t) = state.engine_mut().pcb.tracks.iter_mut().find(|t| t.uuid == tuuid) {
                                t.layer = t_layer;
                                t.width = t_width;
                                t.dirty = true;
                                t.raw_sexpr = None;
                            }
                            state.engine_mut().pcb.dirty = true;
                            state.engine_mut().bump_revision();
                            state.refresh_checks();
                        }
                        if ui.button(RichText::new("Rip Up Track [Del]").color(wp.err)).clicked() {
                            let _ = state.engine_mut().apply(Transaction::human(
                                "Delete track",
                                vec![Command::PcbDeleteItem { uuid: tuuid }],
                            ));
                            state.selected_track_uuid = None;
                            state.refresh_checks();
                        }
                    } else {
                        state.selected_track_uuid = None;
                    }
                } else if let Some(vuuid) = state.selected_via_uuid.clone() {
                    let v_info = state
                        .engine()
                        .pcb
                        .vias
                        .iter()
                        .find(|v| v.uuid == vuuid)
                        .map(|v| (v.at, v.size, v.drill, state.engine().pcb.net_name(v.net_id).to_string()));

                    if let Some((at, mut vsize, mut vdrill, net_nm)) = v_info {
                        let mut changed = false;
                        egui::Grid::new("sel_via_grid").num_columns(2).striped(true).show(ui, |ui| {
                            ui.label("Type");
                            ui.label(RichText::new("Plated Via").monospace().strong());
                            ui.end_row();
                            ui.label("Net");
                            ui.label(RichText::new(if net_nm.is_empty() { "—" } else { &net_nm }).monospace());
                            ui.end_row();
                            ui.label("Position");
                            ui.label(RichText::new(format!("{:.2}, {:.2} mm", at.x, at.y)).monospace());
                            ui.end_row();
                            ui.label("Diameter");
                            if ui.add(egui::DragValue::new(&mut vsize).speed(0.02).range(0.3..=3.0).suffix(" mm")).changed() {
                                changed = true;
                            }
                            ui.end_row();
                            ui.label("Drill");
                            if ui.add(egui::DragValue::new(&mut vdrill).speed(0.02).range(0.15..=2.0).suffix(" mm")).changed() {
                                changed = true;
                            }
                            ui.end_row();
                        });
                        if changed {
                            if let Some(v) = state.engine_mut().pcb.vias.iter_mut().find(|v| v.uuid == vuuid) {
                                v.size = vsize;
                                v.drill = vdrill.min(vsize - 0.1);
                                v.raw_sexpr = None;
                            }
                            state.engine_mut().pcb.dirty = true;
                            state.engine_mut().bump_revision();
                            state.refresh_checks();
                        }
                        if ui.button(RichText::new("Delete Via [Del]").color(wp.err)).clicked() {
                            let _ = state.engine_mut().apply(Transaction::human(
                                "Delete via",
                                vec![Command::PcbDeleteItem { uuid: vuuid }],
                            ));
                            state.selected_via_uuid = None;
                            state.refresh_checks();
                        }
                    } else {
                        state.selected_via_uuid = None;
                    }
                } else if let Some(sel_ref) = state.selected_refs.iter().next().cloned() {
                    let fp_info = state
                        .engine()
                        .pcb
                        .footprints
                        .iter()
                        .find(|f| f.reference == sel_ref)
                        .map(|f| (f.value.clone(), f.lib_id.clone(), f.layer.clone(), f.at, f.rotation_deg, f.pads.len(), f.dnp));

                    egui::Grid::new("inspector_prop_grid")
                        .num_columns(2)
                        .spacing([8.0, 3.0])
                        .striped(true)
                        .show(ui, |ui| {
                            ui.label(RichText::new("Reference").size(11.0).color(wp.text_muted));
                            ui.label(RichText::new(&sel_ref).monospace().strong().size(11.2));
                            ui.end_row();

                            if let Some((val, lib, layer, mut pos, rot, pad_n, mut dnp)) = fp_info {
                                ui.label(RichText::new("Value").size(11.0).color(wp.text_muted));
                                ui.label(RichText::new(val.replace("Âµ", "µ")).monospace().size(11.0));
                                ui.end_row();

                                ui.label(RichText::new("Footprint").size(11.0).color(wp.text_muted));
                                ui.label(RichText::new(lib.split(':').next_back().unwrap_or(&lib)).monospace().size(10.5));
                                ui.end_row();

                                ui.label(RichText::new("Side / Pads").size(11.0).color(wp.text_muted));
                                ui.label(RichText::new(format!("{} ({} pads)", layer, pad_n)).monospace().size(10.8));
                                ui.end_row();

                                ui.label(RichText::new("Pos X / Y").size(11.0).color(wp.text_muted));
                                ui.horizontal(|ui| {
                                    let cx = ui.add(egui::DragValue::new(&mut pos.x).speed(0.25)).changed();
                                    let cy = ui.add(egui::DragValue::new(&mut pos.y).speed(0.25)).changed();
                                    if cx || cy {
                                        let _ = state.engine_mut().apply(Transaction::human(
                                            format!("Move {}", sel_ref),
                                            vec![Command::PcbMoveFootprint { reference: sel_ref.clone(), to: pos }],
                                        ));
                                        state.refresh_checks();
                                    }
                                });
                                ui.end_row();

                                ui.label(RichText::new("Rotation").size(11.0).color(wp.text_muted));
                                ui.label(RichText::new(format!("{:.1}°", rot)).monospace().size(10.8));
                                ui.end_row();

                                ui.label(RichText::new("Populate").size(11.0).color(wp.text_muted));
                                if ui.checkbox(&mut dnp, "DNP").changed() {
                                    let _ = state.engine_mut().apply(Transaction::human(
                                        format!("Set {} DNP", sel_ref),
                                        vec![Command::PcbSetFootprintDnp { reference: sel_ref.clone(), dnp }],
                                    ));
                                    state.refresh_checks();
                                }
                                ui.end_row();
                            }
                        });

                    ui.horizontal(|ui| {
                        if ui.button("Rotate 90° [R]").clicked() {
                            let _ = state.engine_mut().apply(Transaction::human(
                                format!("Rotate {}", sel_ref),
                                vec![Command::PcbRotateFootprint { reference: sel_ref.clone(), delta_deg: 90.0 }],
                            ));
                            state.refresh_checks();
                        }
                        if ui.button("Flip F/B [F]").clicked() {
                            let _ = state.engine_mut().apply(Transaction::human(
                                format!("Flip {}", sel_ref),
                                vec![Command::PcbFlipFootprint { reference: sel_ref.clone() }],
                            ));
                            state.refresh_checks();
                        }
                    });
                } else if let Some(net) = state.selected_net.clone() {
                    let net_id = state.engine().pcb.nets.iter().find(|n| n.name == net).map(|n| n.id).unwrap_or(0);
                    let (len_mm, delay_ps) = state.engine().pcb.net_length_and_delay(net_id);
                    egui::Grid::new("net_prop_grid").num_columns(2).striped(true).show(ui, |ui| {
                        ui.label("Net");
                        ui.label(RichText::new(&net).monospace().strong());
                        ui.end_row();
                        ui.label("Routed Length");
                        ui.label(RichText::new(format!("{:.3} mm", len_mm)).monospace());
                        ui.end_row();
                        ui.label("Signal Delay");
                        ui.label(RichText::new(format!("{:.2} ps", delay_ps)).monospace().color(wp.accent));
                        ui.end_row();
                    });
                } else {
                    ui.label(
                        RichText::new("Click any Footprint, Track, or Via to inspect & edit.")
                            .size(11.0)
                            .color(wp.text_muted),
                    );
                }
            });
        });
}

/// Right Engineering Dock: DRC/ERC Table, Rules Editor, SPICE Waveform Simulator, Plugins, or Raw Gerber X2 G-Code.
pub fn draw_right_dock(ctx: &egui::Context, state: &mut BiruniAppState) {
    if !state.right_dock_open || state.view == PrimaryView::Home {
        return;
    }
    let wp = workstation_palette(state.appearance);
    egui::SidePanel::right("biruni_right_dock")
        .default_width(305.0)
        .width_range(245.0..=450.0)
        .frame(
            egui::Frame::NONE
                .fill(wp.panel_bg)
                .inner_margin(egui::Margin::same(8))
                .stroke(Stroke::new(1.0_f32, wp.border)),
        )
        .show(ctx, |ui| {
            if state.view == PrimaryView::Gerber && state.show_gerber_source {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("GERBER X2 SOURCE: {}", state.active_gerber_layer))
                            .monospace()
                            .strong()
                            .size(11.2)
                            .color(wp.accent),
                    );
                    if ui.small_button("Close").clicked() {
                        state.show_gerber_source = false;
                    }
                });
                ui.separator();
                if let Some(doc) = state.cached_gerbers.get(&state.active_gerber_layer) {
                    let preview: String = doc.raw_source.lines().take(220).collect::<Vec<_>>().join("\n");
                    ScrollArea::vertical().id_salt("gbr_raw_src").show(ui, |ui| {
                        ui.label(RichText::new(preview).monospace().size(10.2));
                    });
                }
                return;
            }

            ui.horizontal(|ui| {
                for (tab, lbl) in [
                    (RightDockTab::Checks, "DRC / ERC"),
                    (RightDockTab::Rules, "RULES"),
                    (RightDockTab::Simulator, "SPICE"),
                    (RightDockTab::Plugins, "TOOLS"),
                ] {
                    let act = state.right_dock_tab == tab;
                    if ui
                        .selectable_label(act, RichText::new(lbl).monospace().strong().size(11.2))
                        .clicked()
                    {
                        state.right_dock_tab = tab;
                    }
                }
            });
            ui.separator();

            match state.right_dock_tab {
                RightDockTab::Checks => {
                    ui.horizontal(|ui| {
                        if ui.button("Run DRC + ERC [F5]").clicked() {
                            state.refresh_checks();
                        }
                        if ui.button("Sync Sch -> PCB [F8]").clicked() {
                            let _ = state.engine_mut().apply(Transaction::human(
                                "Sync Schematic to PCB",
                                vec![Command::UpdatePcbFromSchematic],
                            ));
                            state.refresh_checks();
                        }
                    });
                    let drc_n = state.drc_report.violations.len();
                    let unc_n = state.drc_report.unconnected_count;
                    let erc_n = state.erc_report.violations.len();
                    ui.label(
                        RichText::new(format!("PCB DRC: {} violations · {} unrouted  |  ERC: {}", drc_n, unc_n, erc_n))
                            .monospace()
                            .size(10.8)
                            .color(if drc_n == 0 && unc_n == 0 { wp.ok } else { wp.warn }),
                    );
                    ui.separator();

                    ScrollArea::vertical().id_salt("checks_list").show(ui, |ui| {
                        let mut fix_to_run: Option<Command> = None;
                        let mut jump_pos: Option<(String, biruni_engine::V2)> = None;

                        for v in state
                            .drc_report
                            .violations
                            .iter()
                            .chain(state.erc_report.violations.iter())
                        {
                            let sev_col = match v.severity {
                                Severity::Error => wp.err,
                                Severity::Warning => wp.warn,
                                Severity::Ignore => wp.text_muted,
                            };
                            egui::Frame::NONE
                                .fill(wp.well_bg)
                                .inner_margin(egui::Margin::same(6))
                                .stroke(Stroke::new(1.0_f32, wp.border))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(format!("[{}]", v.domain)).monospace().size(10.2).color(sev_col));
                                        ui.label(RichText::new(&v.rule).monospace().strong().size(10.8));
                                    });
                                    ui.label(RichText::new(&v.message).size(11.2));
                                    ui.horizontal(|ui| {
                                        if ui.small_button("Locate").clicked() {
                                            jump_pos = Some((v.domain.clone(), v.at));
                                        }
                                        if let Some(cmd) = &v.suggested_fix {
                                            if ui.small_button("Auto-Fix").clicked() {
                                                fix_to_run = Some(cmd.clone());
                                            }
                                        }
                                    });
                                });
                            ui.add_space(4.0);
                        }

                        if let Some((dom, pos)) = jump_pos {
                            if dom == "ERC" {
                                state.view = PrimaryView::Schematic;
                                state.sch_cam.center = pos;
                            } else {
                                state.view = PrimaryView::Board;
                                state.pcb_cam.center = pos;
                            }
                        }
                        if let Some(cmd) = fix_to_run {
                            let _ = state.engine_mut().apply(Transaction::human("Apply DRC/ERC fix", vec![cmd]));
                            state.refresh_checks();
                        }
                    });
                }
                RightDockTab::Rules => {
                    ui.label(RichText::new("BOARD DESIGN CONSTRAINTS").monospace().strong().size(11.2).color(wp.accent));
                    let mut changed = false;
                    egui::Grid::new("drc_limits_grid").num_columns(2).striped(true).show(ui, |ui| {
                        ui.label("Min Clearance");
                        changed |= ui.add(egui::DragValue::new(&mut state.rules.default_clearance_mm).speed(0.01).suffix(" mm")).changed();
                        ui.end_row();
                        ui.label("Min Track Width");
                        changed |= ui.add(egui::DragValue::new(&mut state.rules.min_track_width_mm).speed(0.01).suffix(" mm")).changed();
                        ui.end_row();
                        ui.label("Min Via Annulus");
                        changed |= ui.add(egui::DragValue::new(&mut state.rules.min_annular_width_mm).speed(0.01).suffix(" mm")).changed();
                        ui.end_row();
                        ui.label("Min Drill Hole");
                        changed |= ui.add(egui::DragValue::new(&mut state.rules.min_via_drill_mm).speed(0.01).suffix(" mm")).changed();
                        ui.end_row();
                    });
                    if changed {
                        state.refresh_checks();
                    }

                    ui.separator();
                    ui.label(RichText::new("GRAPHICAL CUSTOM RULE").monospace().strong().size(11.2).color(wp.accent));
                    ui.text_edit_singleline(&mut state.new_rule_draft.name);
                    egui::ComboBox::from_id_salt("grule_kind")
                        .selected_text(state.new_rule_draft.kind.label())
                        .show_ui(ui, |ui| {
                            for k in ConstraintKind::ALL {
                                ui.selectable_value(&mut state.new_rule_draft.kind, k, k.label());
                            }
                        });
                    let mut min_v = state.new_rule_draft.min_val.unwrap_or(0.25);
                    if ui.add(egui::DragValue::new(&mut min_v).speed(0.02).suffix(" mm")).changed() {
                        state.new_rule_draft.min_val = Some(min_v);
                    }
                    if ui.button("Add Custom Rule").clicked() {
                        state.rules.graphical_rules.push(state.new_rule_draft.clone());
                        state.refresh_checks();
                    }
                }
                RightDockTab::Simulator => {
                    ui.label(RichText::new("MNA SPICE CIRCUIT SIMULATOR").monospace().strong().size(11.2).color(wp.accent));
                    ui.horizontal(|ui| {
                        if ui.small_button("Transient").clicked() {
                            state.spice_command = ".tran 20u 10m".into();
                            state.run_spice_action();
                        }
                        if ui.small_button("AC Bode").clicked() {
                            state.spice_command = ".ac dec 20 10 1000000".into();
                            state.run_spice_action();
                        }
                        if ui.small_button("DC .op").clicked() {
                            state.spice_command = ".op".into();
                            state.run_spice_action();
                        }
                    });
                    ui.text_edit_singleline(&mut state.spice_command);
                    if ui.button("Run Simulation [F9]").clicked() {
                        state.run_spice_action();
                    }

                    if let Some(sim) = &state.last_sim_result {
                        ui.label(RichText::new(&sim.engine_used).monospace().size(10.2).color(wp.text_muted));
                        if !sim.traces.is_empty() {
                            Plot::new("spice_wave_plot")
                                .height(240.0)
                                .legend(Legend::default())
                                .show(ui, |plot_ui| {
                                    for tr in &sim.traces {
                                        let pts: PlotPoints = tr
                                            .x
                                            .iter()
                                            .zip(tr.y.iter())
                                            .map(|(&x, &y)| [x * 1000.0, y])
                                            .collect();
                                        plot_ui.line(Line::new(pts).name(&tr.name));
                                    }
                                });
                        }
                        ui.collapsing("DC Node Operating Point", |ui| {
                            egui::Grid::new("spice_dc_grid").num_columns(2).striped(true).show(ui, |ui| {
                                for (k, val) in &sim.dc_operating_point {
                                    ui.label(RichText::new(k).monospace().size(10.5));
                                    ui.label(RichText::new(format!("{:+.4} V", val)).monospace().size(10.5));
                                    ui.end_row();
                                }
                            });
                        });
                    }
                }
                RightDockTab::Plugins => {
                    ui.label(RichText::new("VIA STITCHING").monospace().strong().size(11.2).color(wp.accent));
                    ui.horizontal(|ui| {
                        ui.label("Net:");
                        ui.text_edit_singleline(&mut state.stitch_net);
                    });
                    ui.add(egui::DragValue::new(&mut state.stitch_pitch_mm).range(1.5..=20.0).suffix(" mm pitch"));
                    if ui.button("Stitch Ground/Power Vias").clicked() {
                        state.trigger_plugin("plugin.via_stitching");
                    }

                    ui.separator();
                    ui.label(RichText::new("PANELIZER").monospace().strong().size(11.2).color(wp.accent));
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(&mut state.panel_cols).range(1..=6).prefix("Cols: "));
                        ui.add(egui::DragValue::new(&mut state.panel_rows).range(1..=6).prefix("Rows: "));
                    });
                    if ui.button("Panelize Array").clicked() {
                        state.trigger_plugin("plugin.panelizer");
                    }

                    ui.separator();
                    ui.label(RichText::new("LCSC PART IMPORTER").monospace().strong().size(11.2).color(wp.accent));
                    ui.horizontal(|ui| {
                        ui.label("LCSC #:");
                        ui.text_edit_singleline(&mut state.lcsc_code);
                    });
                    if ui.button("Import Symbol + Footprint").clicked() {
                        state.trigger_plugin("plugin.lcsc_import");
                    }

                    ui.separator();
                    ui.label(RichText::new("TIME-DOMAIN DELAY TUNER").monospace().strong().size(11.2).color(wp.accent));
                    ui.checkbox(&mut state.tune_use_time_domain, "Target Delay in ps");
                    ui.add(egui::DragValue::new(&mut state.tune_target_ps).speed(5.0).suffix(" ps"));
                }
            }
        });
}

/// Central Workspace Multiplexer (Welcome Home Hub + 6 Engineering Views + Split Cross-Probe Modes).
pub fn draw_central_workspace(ctx: &egui::Context, state: &mut BiruniAppState) {
    let wp = workstation_palette(state.appearance);
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE.fill(wp.canvas_bg))
        .show(ctx, |ui| {
            if state.view == PrimaryView::Home {
                draw_home_view(ui, state);
                return;
            }
            match state.split_mode {
                SplitMode::SchAndBoard => {
                    ui.columns(2, |cols| {
                        draw_schematic_canvas(&mut cols[0], state);
                        draw_pcb_canvas(&mut cols[1], state);
                    });
                }
                SplitMode::BoardAnd3D => {
                    ui.columns(2, |cols| {
                        draw_pcb_canvas(&mut cols[0], state);
                        draw_studio_3d_canvas(&mut cols[1], state);
                    });
                }
                SplitMode::Single => match state.view {
                    PrimaryView::Home => draw_home_view(ui, state),
                    PrimaryView::Schematic => draw_schematic_canvas(ui, state),
                    PrimaryView::Board => draw_pcb_canvas(ui, state),
                    PrimaryView::Studio3D => draw_studio_3d_canvas(ui, state),
                    PrimaryView::Gerber => draw_gerber_canvas(ui, state),
                    PrimaryView::Libraries => draw_libraries_view(ui, state),
                    PrimaryView::Assembly => draw_assembly_view(ui, state),
                },
            }
        });
}

/// Dedicated Startup Welcome & Native `.bircad` Project Hub Screen (`PrimaryView::Home`).
pub fn draw_home_view(ui: &mut Ui, state: &mut BiruniAppState) {
    let wp = workstation_palette(state.appearance);
    ScrollArea::vertical().id_salt("home_hub_scroll").show(ui, |ui| {
        let avail_w = ui.available_width();
        let content_w = avail_w.min(1140.0);
        let side_pad = ((avail_w - content_w) * 0.5).max(20.0);

        ui.add_space(26.0);
        ui.horizontal(|ui| {
            ui.add_space(side_pad);
            ui.vertical(|ui| {
                ui.set_max_width(content_w);

                // Top Brand Header Banner
                egui::Frame::NONE
                    .fill(wp.panel_bg)
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::symmetric(22, 18))
                    .stroke(Stroke::new(1.0_f32, wp.border))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (badge_r, _) = ui.allocate_exact_size(Vec2::splat(52.0), Sense::hover());
                            ui.painter().rect_filled(badge_r, CornerRadius::same(8), wp.accent_fill);
                            paint_cad_icon(ui.painter(), badge_r.shrink(8.0), CadIcon::PcbBoard, wp.text_primary, wp.accent);
                            ui.add_space(10.0);
                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new(format!("BiruniCAD {} — Electronic Design Workstation", biruni_engine::version()))
                                        .strong()
                                        .size(21.0)
                                        .color(wp.text_primary),
                                );
                                ui.add_space(2.0);
                                ui.label(
                                    RichText::new("Native .bircad Single-File Project Architecture  ·  Full Bidirectional KiCad 9 & 10 (.kicad_pro / .kicad_sch / .kicad_pcb) Support")
                                        .size(12.5)
                                        .color(wp.text_muted),
                                );
                            });
                            if state.has_open_project {
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui
                                        .add_sized(
                                            [190.0, 36.0],
                                            egui::Button::new(
                                                RichText::new(format!("Return to {}", state.engine().display_filename()))
                                                    .strong()
                                                    .size(12.5),
                                            ),
                                        )
                                        .clicked()
                                    {
                                        state.view = PrimaryView::Board;
                                    }
                                });
                            }
                        });
                    });

                ui.add_space(18.0);

                // Main 2-Column Project Hub: Left = Create New `.bircad` Project, Right = Open & Recent Projects
                ui.columns(2, |cols| {
                    // LEFT COLUMN: Create New `.bircad` Project
                    egui::Frame::NONE
                        .fill(wp.panel_bg)
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(egui::Margin::same(20))
                        .stroke(Stroke::new(1.0_f32, wp.border))
                        .show(&mut cols[0], |ui| {
                            ui.horizontal(|ui| {
                                let (ir, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
                                paint_cad_icon(ui.painter(), ir, CadIcon::NewProject, wp.text_primary, wp.accent);
                                ui.label(
                                    RichText::new("CREATE NEW PROJECT (.bircad)")
                                        .monospace()
                                        .strong()
                                        .size(13.5)
                                        .color(wp.accent),
                                );
                            });
                            ui.add_space(10.0);

                            ui.label(RichText::new("Project Name").strong().size(12.2));
                            ui.add_sized(
                                [ui.available_width(), 30.0],
                                egui::TextEdit::singleline(&mut state.new_project_name)
                                    .font(FontId::monospace(13.0))
                                    .hint_text("e.g. motor_driver_v2"),
                            );
                            ui.add_space(8.0);

                            ui.label(RichText::new("Project Directory").strong().size(12.2));
                            ui.horizontal(|ui| {
                                let w = (ui.available_width() - 96.0).max(120.0);
                                ui.add_sized(
                                    [w, 30.0],
                                    egui::TextEdit::singleline(&mut state.new_project_folder)
                                        .font(FontId::monospace(11.8)),
                                );
                                if ui.add_sized([88.0, 30.0], egui::Button::new("Browse...")).clicked() {
                                    if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                                        state.new_project_folder = dir.to_string_lossy().to_string();
                                    }
                                }
                            });

                            let clean_preview: String = state
                                .new_project_name
                                .trim()
                                .chars()
                                .map(|c| if c.is_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
                                .collect();
                            let p_name = if clean_preview.is_empty() { "new_board" } else { &clean_preview };
                            let target_preview = PathBuf::from(&state.new_project_folder)
                                .join(p_name)
                                .join(format!("{}.bircad", p_name));
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(format!("File: {}", target_preview.display()))
                                    .monospace()
                                    .size(11.0)
                                    .color(wp.text_muted),
                            );

                            ui.add_space(12.0);
                            ui.label(RichText::new("Board Architecture & Stackup Template").strong().size(12.2));
                            ui.add_space(4.0);

                            for (tpl_id, title, desc) in [
                                (
                                    "blank_2layer",
                                    "2-Layer Standard PCB (100 × 80 mm)",
                                    "1.6 mm FR4 · Top & Bottom Copper · ENIG Finish · Clean Blank Outline",
                                ),
                                (
                                    "4layer_jlc7628",
                                    "4-Layer Impedance-Controlled (JLC7628)",
                                    "F.Cu / In1.Cu (GND) / In2.Cu (PWR) / B.Cu · 50 Ω RF & High-Speed Ready",
                                ),
                                (
                                    "mcu_board",
                                    "Compact Embedded Module (60 × 45 mm)",
                                    "2-Layer Compact Form Factor · Ready for MCU, USB & Sensor Placement",
                                ),
                                (
                                    "5v_regulator",
                                    "5V Regulated Power Supply Starter",
                                    "Pre-populated Schematic + Synchronized PCB with L7805, Caps & Status LED",
                                ),
                            ] {
                                let selected = state.new_project_template == tpl_id;
                                let (rect, resp) = ui.allocate_exact_size(
                                    Vec2::new(ui.available_width(), 52.0),
                                    Sense::click(),
                                );
                                let bg = if selected {
                                    wp.widget_active
                                } else if resp.hovered() {
                                    wp.widget_hover
                                } else {
                                    wp.widget_bg
                                };
                                let border = if selected { wp.accent } else { wp.border };
                                ui.painter().rect_filled(rect, CornerRadius::same(5), bg);
                                ui.painter().rect_stroke(
                                    rect,
                                    CornerRadius::same(5),
                                    Stroke::new(if selected { 1.6_f32 } else { 1.0_f32 }, border),
                                    egui::StrokeKind::Inside,
                                );
                                ui.painter().text(
                                    rect.left_top() + Vec2::new(12.0, 10.0),
                                    egui::Align2::LEFT_TOP,
                                    title,
                                    FontId::proportional(13.0),
                                    if selected { wp.accent } else { wp.text_primary },
                                );
                                ui.painter().text(
                                    rect.left_top() + Vec2::new(12.0, 30.0),
                                    egui::Align2::LEFT_TOP,
                                    desc,
                                    FontId::proportional(11.0),
                                    wp.text_muted,
                                );
                                if resp.clicked() {
                                    state.new_project_template = tpl_id.into();
                                }
                                ui.add_space(5.0);
                            }

                            ui.add_space(8.0);
                            let create_btn = egui::Button::new(
                                RichText::new(format!("Create {}.bircad Project", p_name))
                                    .strong()
                                    .size(14.0)
                                    .color(Color32::WHITE),
                            )
                            .fill(Color32::from_rgb(206, 92, 40));
                            if ui
                                .add_sized([ui.available_width(), 42.0], create_btn)
                                .clicked()
                            {
                                if let Err(e) = state.create_new_bircad_project() {
                                    state.status_toast = e;
                                }
                            }
                        });

                    // RIGHT COLUMN: Open Existing Project, Import CAD & Recent Projects
                    egui::Frame::NONE
                        .fill(wp.panel_bg)
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(egui::Margin::same(20))
                        .stroke(Stroke::new(1.0_f32, wp.border))
                        .show(&mut cols[1], |ui| {
                            ui.label(
                                RichText::new("OPEN EXISTING PROJECT")
                                    .monospace()
                                    .strong()
                                    .size(13.5)
                                    .color(wp.accent),
                            );
                            ui.add_space(10.0);

                            if home_action_card(
                                ui,
                                CadIcon::OpenFolder,
                                "Open Project (.bircad / .kicad_pro)",
                                "Open a native BiruniCAD .bircad file or KiCad 9 / 10 project",
                                &wp,
                            )
                            .clicked()
                            {
                                if let Some(path) = rfd::FileDialog::new()
                                    .add_filter(
                                        "BiruniCAD & KiCad Projects (.bircad, .kicad_pro)",
                                        &["bircad", "kicad_pro", "kicad_pcb", "kicad_sch"],
                                    )
                                    .add_filter("BiruniCAD Project (.bircad)", &["bircad"])
                                    .add_filter("KiCad Project (.kicad_pro)", &["kicad_pro", "kicad_pcb", "kicad_sch"])
                                    .pick_file()
                                {
                                    if let Err(e) = state.open_project_file(&path) {
                                        state.status_toast = e;
                                    }
                                }
                            }
                            ui.add_space(8.0);

                            if home_action_card(
                                ui,
                                CadIcon::ImportCad,
                                "Import Third-Party CAD Design",
                                "Altium · Eagle · EasyEDA · Allegro · OrCAD · PADS · LTspice",
                                &wp,
                            )
                            .clicked()
                            {
                                if let Some(path) = rfd::FileDialog::new().pick_file() {
                                    match import_third_party_project(&path) {
                                        Ok((eng, fmt)) => {
                                            state.status_toast = format!("Imported {} design", fmt.label());
                                            state.tabs.push(eng);
                                            state.active_tab = state.tabs.len() - 1;
                                            state.has_open_project = true;
                                            state.view = PrimaryView::Board;
                                            state.sch_cam.initialized = false;
                                            state.pcb_cam.initialized = false;
                                            state.refresh_checks();
                                        }
                                        Err(e) => state.status_toast = e,
                                    }
                                }
                            }

                            ui.add_space(18.0);
                            ui.separator();
                            ui.add_space(8.0);
                            ui.label(
                                RichText::new("RECENT PROJECTS")
                                    .monospace()
                                    .strong()
                                    .size(13.0)
                                    .color(wp.accent),
                            );
                            ui.add_space(6.0);

                            let recents = state.recent_projects.clone();
                            if recents.is_empty() {
                                ui.label(
                                    RichText::new("No recent projects yet. Create a new .bircad project on the left or open an existing project above.")
                                        .size(12.0)
                                        .color(wp.text_muted),
                                );
                            } else {
                                let mut to_open: Option<PathBuf> = None;
                                for entry in recents {
                                    let (r_card, r_resp) = ui.allocate_exact_size(
                                        Vec2::new(ui.available_width(), 50.0),
                                        Sense::click(),
                                    );
                                    let bg = if r_resp.hovered() { wp.widget_hover } else { wp.widget_bg };
                                    let brd = if r_resp.hovered() { wp.accent } else { wp.border };
                                    ui.painter().rect_filled(r_card, CornerRadius::same(5), bg);
                                    ui.painter().rect_stroke(
                                        r_card,
                                        CornerRadius::same(5),
                                        Stroke::new(1.0_f32, brd),
                                        egui::StrokeKind::Inside,
                                    );

                                    let is_bircad = entry.format == ".bircad";
                                    let pill_col = if is_bircad {
                                        Color32::from_rgb(206, 92, 40)
                                    } else {
                                        Color32::from_rgb(37, 99, 235)
                                    };
                                    let pill_rect = Rect::from_min_size(
                                        r_card.left_top() + Vec2::new(10.0, 9.0),
                                        Vec2::new(66.0, 18.0),
                                    );
                                    ui.painter().rect_filled(pill_rect, CornerRadius::same(3), pill_col);
                                    ui.painter().text(
                                        pill_rect.center(),
                                        egui::Align2::CENTER_CENTER,
                                        &entry.format,
                                        FontId::monospace(10.2),
                                        Color32::WHITE,
                                    );

                                    ui.painter().text(
                                        r_card.left_top() + Vec2::new(84.0, 9.0),
                                        egui::Align2::LEFT_TOP,
                                        &entry.name,
                                        FontId::proportional(13.2),
                                        wp.text_primary,
                                    );
                                    ui.painter().text(
                                        r_card.left_top() + Vec2::new(12.0, 31.0),
                                        egui::Align2::LEFT_TOP,
                                        &entry.path,
                                        FontId::monospace(10.4),
                                        wp.text_muted,
                                    );

                                    if r_resp.clicked() {
                                        to_open = Some(PathBuf::from(&entry.path));
                                    }
                                    ui.add_space(5.0);
                                }
                                if let Some(p) = to_open {
                                    if let Err(e) = state.open_project_file(&p) {
                                        state.status_toast = e;
                                    }
                                }
                            }
                        });
                });
            });
        });
        ui.add_space(24.0);
    });
}

/// View 5: Cached Zero-Stutter Stock Symbol & Footprint Library Browser + KiCad 10 CSV Pin Table Editor.
pub fn draw_libraries_view(ui: &mut Ui, state: &mut BiruniAppState) {
    state.ensure_lib_caches();
    let wp = workstation_palette(state.appearance);

    egui::Frame::NONE
        .fill(wp.panel_bg)
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.columns(2, |cols| {
                cols[0].label(
                    RichText::new("SYMBOL LIBRARIES & KICAD 10 CSV PIN TABLE")
                        .monospace()
                        .strong()
                        .size(12.0)
                        .color(wp.accent),
                );
                cols[0].horizontal(|ui| {
                    ui.label("Filter Symbols:");
                    ui.text_edit_singleline(&mut state.lib_search_query);
                });

                let sym_hits = state.cached_sym_hits.clone();
                let mut picked = None;
                ScrollArea::vertical()
                    .id_salt("sym_hits_table")
                    .max_height(210.0)
                    .show(&mut cols[0], |ui| {
                        egui::Grid::new("sym_grid")
                            .num_columns(2)
                            .striped(true)
                            .min_col_width(140.0)
                            .show(ui, |ui| {
                                for h in &sym_hits {
                                    let sel = state.selected_lib_symbol_id == h.full_id;
                                    if ui
                                        .selectable_label(sel, RichText::new(&h.full_id).monospace().size(11.0))
                                        .clicked()
                                    {
                                        picked = Some(h.full_id.clone());
                                    }
                                    ui.label(RichText::new(&h.library).size(10.5).color(wp.text_muted));
                                    ui.end_row();
                                }
                            });
                    });
                if let Some(id) = picked {
                    state.selected_lib_symbol_id = id;
                    state.refresh_csv_buffer();
                }

                cols[0].separator();
                cols[0].horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("PIN TABLE (CSV) — {}", state.selected_lib_symbol_id))
                            .monospace()
                            .strong()
                            .size(11.0),
                    );
                    if ui.small_button("Place in Schematic").clicked() {
                        state.place_lib_id = state.selected_lib_symbol_id.clone();
                        state.view = PrimaryView::Schematic;
                        state.tool = ActiveTool::PlaceSymbol;
                    }
                });
                cols[0].add(
                    egui::TextEdit::multiline(&mut state.csv_pin_buffer)
                        .font(FontId::monospace(11.0))
                        .desired_rows(9)
                        .desired_width(f32::INFINITY),
                );
                cols[0].horizontal(|ui| {
                    if ui.button("Apply CSV Pin Table to Project").clicked() {
                        let id = state.selected_lib_symbol_id.clone();
                        let mut sym = state
                            .engine()
                            .schematic
                            .resolve_lib_symbol(&id)
                            .cloned()
                            .or_else(|| state.engine_mut().libraries.get_symbol(&id))
                            .unwrap_or_default();
                        sym.id = id.clone();
                        match sym.import_pins_csv(&state.csv_pin_buffer) {
                            Ok(cnt) => {
                                state.engine_mut().schematic.lib_symbols.insert(id.clone(), sym);
                                state.status_toast = format!("Imported {} pins into {}", cnt, id);
                            }
                            Err(e) => state.status_toast = e,
                        }
                    }
                    if ui.button("Export CSV").clicked() {
                        let dir = state.work_output_dir();
                        let _ = std::fs::create_dir_all(&dir);
                        let out = dir.join("symbol_pins.csv");
                        if std::fs::write(&out, &state.csv_pin_buffer).is_ok() {
                            state.status_toast = format!("Saved {}", out.display());
                        }
                    }
                });

                cols[1].label(
                    RichText::new("FOOTPRINT (.PRETTY) LIBRARY BROWSER")
                        .monospace()
                        .strong()
                        .size(12.0)
                        .color(wp.accent),
                );
                cols[1].horizontal(|ui| {
                    ui.label("Filter Footprints:");
                    ui.text_edit_singleline(&mut state.lib_footprint_query);
                });
                let fp_hits = state.cached_fp_hits.clone();
                let mut place_fp: Option<(String, String)> = None;
                ScrollArea::vertical()
                    .id_salt("fp_hits_table")
                    .max_height(520.0)
                    .show(&mut cols[1], |ui| {
                        egui::Grid::new("fp_lib_grid")
                            .num_columns(2)
                            .striped(true)
                            .show(ui, |ui| {
                                for hit in &fp_hits {
                                    ui.label(RichText::new(&hit.full_id).monospace().size(11.0));
                                    if ui.small_button("Place on PCB").clicked() {
                                        place_fp = Some((hit.name.clone(), hit.full_id.clone()));
                                    }
                                    ui.end_row();
                                }
                            });
                    });
                if let Some((nm, full_id)) = place_fp {
                    let c = state.pcb_cam.center;
                    let n = state.engine().pcb.footprints.len() + 1;
                    let _ = state.engine_mut().apply(Transaction::human(
                        format!("Place {}", nm),
                        vec![Command::PcbPlaceFootprint {
                            reference: format!("U{}", n),
                            value: nm,
                            lib_id: full_id,
                            at: c,
                            rotation_deg: 0.0,
                            layer: "F.Cu".into(),
                        }],
                    ));
                    state.view = PrimaryView::Board;
                    state.refresh_checks();
                }
            });
        });
}

/// View 6: Striped BOM & Interactive Workbench Assembly View.
pub fn draw_assembly_view(ui: &mut Ui, state: &mut BiruniAppState) {
    let wp = workstation_palette(state.appearance);
    ui.columns(2, |cols| {
        egui::Frame::NONE
            .fill(wp.panel_bg)
            .inner_margin(egui::Margin::same(10))
            .show(&mut cols[0], |ui| {
                let rows = state.current_bom();
                let total_parts: usize = rows.iter().filter(|r| !r.dnp).map(|r| r.quantity).sum();
                let done_parts = state.soldered_refs.len();

                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("BILL OF MATERIALS & ASSEMBLY")
                            .monospace()
                            .strong()
                            .size(12.0)
                            .color(wp.accent),
                    );
                    if ui.button("Export HTML iBOM").clicked() {
                        let dir = state.work_output_dir();
                        let _ = std::fs::create_dir_all(&dir);
                        let out = dir.join(format!("{}-ibom.html", state.engine().project.name));
                        if std::fs::write(&out, export_interactive_bom_html(&state.engine().project.name, &rows)).is_ok() {
                            state.status_toast = format!("Saved {}", out.display());
                        }
                    }
                });
                ui.label(
                    RichText::new(format!(
                        "Populated: {} / {} soldered  |  Variant: {}",
                        done_parts,
                        total_parts,
                        state.engine().project.active_variant.as_deref().unwrap_or("Default")
                    ))
                    .monospace()
                    .size(10.8)
                    .color(wp.text_muted),
                );
                ui.horizontal(|ui| {
                    for side in ["All", "Top", "Bottom"] {
                        if ui.selectable_label(state.assembly_filter_side == side, side).clicked() {
                            state.assembly_filter_side = side.into();
                        }
                    }
                });
                ui.separator();

                ScrollArea::vertical().id_salt("bom_table_scroll").show(ui, |ui| {
                    egui::Grid::new("bom_striped_table")
                        .num_columns(5)
                        .striped(true)
                        .spacing([10.0, 4.0])
                        .show(ui, |ui| {
                            ui.label(RichText::new("DONE").monospace().strong().size(10.2));
                            ui.label(RichText::new("QTY").monospace().strong().size(10.2));
                            ui.label(RichText::new("VALUE").monospace().strong().size(10.2));
                            ui.label(RichText::new("SIDE").monospace().strong().size(10.2));
                            ui.label(RichText::new("REFERENCES").monospace().strong().size(10.2));
                            ui.end_row();

                            for row in rows {
                                if state.assembly_filter_side != "All" && row.side != state.assembly_filter_side {
                                    continue;
                                }
                                let mut all_done = row.references.iter().all(|r| state.soldered_refs.contains(r));
                                if ui.checkbox(&mut all_done, "").changed() {
                                    for r in &row.references {
                                        if all_done {
                                            state.soldered_refs.insert(r.clone());
                                        } else {
                                            state.soldered_refs.remove(r);
                                        }
                                    }
                                }
                                ui.label(RichText::new(row.quantity.to_string()).monospace().size(10.8));
                                ui.label(RichText::new(row.value.replace("Âµ", "µ")).monospace().size(10.8));
                                ui.label(RichText::new(&row.side).monospace().size(10.5).color(wp.text_muted));
                                let refs_txt = if row.dnp {
                                    format!("{} [DNP]", row.references.join(", "))
                                } else {
                                    row.references.join(", ")
                                };
                                if ui
                                    .selectable_label(false, RichText::new(refs_txt).monospace().size(10.5))
                                    .clicked()
                                {
                                    state.selected_refs.clear();
                                    for r in &row.references {
                                        state.selected_refs.insert(r.clone());
                                    }
                                }
                                ui.end_row();
                            }
                        });
                });
            });
        draw_pcb_canvas(&mut cols[1], state);
    });
}

/// Floating Command Palette (`Ctrl+K`) & Agent Proposal Bar (`Ctrl+J`).
pub fn draw_overlays(ctx: &egui::Context, state: &mut BiruniAppState) {
    let wp = workstation_palette(state.appearance);

    if state.palette_open {
        egui::Window::new("COMMAND & DESIGN SEARCH [Ctrl+K]")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_TOP, [0.0, 74.0])
            .fixed_size([560.0, 320.0])
            .show(ctx, |ui| {
                let resp = ui.text_edit_singleline(&mut state.palette_query);
                resp.request_focus();
                ui.separator();

                let q = state.palette_query.trim().to_ascii_lowercase();
                let mut jump_ref: Option<String> = None;
                let mut run_cmd: Option<&'static str> = None;

                ScrollArea::vertical().max_height(245.0).show(ui, |ui| {
                    for spec in command_registry() {
                        if q.is_empty()
                            || spec.name.to_ascii_lowercase().contains(&q)
                            || spec.summary.to_ascii_lowercase().contains(&q)
                        {
                            let hk = spec.hotkey.map(|k| format!(" [{}]", k)).unwrap_or_default();
                            let lbl = format!("[{}] {}{}", spec.category, spec.summary, hk);
                            if ui.button(RichText::new(lbl).monospace().size(11.0)).clicked() {
                                run_cmd = Some(spec.name);
                            }
                        }
                    }
                    if !q.is_empty() {
                        for fp in &state.engine().pcb.footprints {
                            if fp.reference.to_ascii_lowercase().contains(&q)
                                || fp.value.to_ascii_lowercase().contains(&q)
                            {
                                let lbl = format!("[Part] {} — {} ({})", fp.reference, fp.value.replace("Âµ", "µ"), fp.lib_id);
                                if ui.button(RichText::new(lbl).monospace().size(11.0)).clicked() {
                                    jump_ref = Some(fp.reference.clone());
                                }
                            }
                        }
                    }
                });

                if let Some(r) = jump_ref {
                    if state.view == PrimaryView::Home {
                        state.view = PrimaryView::Board;
                    }
                    state.select_and_cross_probe(&r, true);
                    state.palette_open = false;
                }
                if let Some(cname) = run_cmd {
                    execute_palette_command(state, cname);
                    state.palette_open = false;
                }
            });
    }

    if state.agent_bar_open {
        egui::Window::new("AGENT TRANSACTION & PROPOSAL REVIEW [Ctrl+J]")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_BOTTOM, [0.0, -34.0])
            .fixed_size([660.0, 145.0])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.checkbox(&mut state.agent_review_mode, "Require Human Approval");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Close").clicked() {
                            state.agent_bar_open = false;
                        }
                    });
                });
                ui.horizontal(|ui| {
                    let te = egui::TextEdit::singleline(&mut state.agent_prompt)
                        .hint_text("e.g. 'mark U1 DNP', 'autoroute', '4-layer 7628 stackup', 'stitch vias', 'tune'")
                        .desired_width(555.0);
                    let r = ui.add(te);
                    if ui.button("Queue").clicked()
                        || (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                    {
                        state.submit_agent_prompt();
                    }
                });

                let props = state.engine().proposals.clone();
                if !props.is_empty() {
                    ui.separator();
                    for p in props {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "PROPOSAL #{}: {} ({} cmd)",
                                    p.id,
                                    p.transaction.label,
                                    p.transaction.commands.len()
                                ))
                                .monospace()
                                .size(11.0)
                                .color(wp.warn),
                            );
                            if ui.button(RichText::new("ACCEPT").monospace().color(wp.ok)).clicked() {
                                if let Ok(ap) = state.engine_mut().accept_proposal(p.id) {
                                    state.refresh_checks();
                                    state.status_toast = format!("Accepted: {}", ap.label);
                                }
                            }
                            if ui.button(RichText::new("REJECT").monospace().color(wp.err)).clicked() {
                                let _ = state.engine_mut().reject_proposal(p.id);
                                state.status_toast = format!("Rejected Proposal #{}", p.id);
                            }
                        });
                    }
                }
            });
    }
}

fn execute_palette_command(state: &mut BiruniAppState, name: &str) {
    match name {
        "sch.place_symbol" => {
            state.view = PrimaryView::Schematic;
            state.tool = ActiveTool::PlaceSymbol;
        }
        "sch.draw_wire" | "sch.add_wire" => {
            state.view = PrimaryView::Schematic;
            state.tool = ActiveTool::DrawWire;
        }
        "sch.draw_bus" | "sch.add_bus" => {
            state.view = PrimaryView::Schematic;
            state.tool = ActiveTool::DrawBus;
        }
        "sch.add_label" => {
            state.view = PrimaryView::Schematic;
            state.tool = ActiveTool::PlaceLabel;
        }
        "sch.annotate" => {
            let _ = state.engine_mut().apply(Transaction::human("Annotate", vec![Command::SchAnnotate]));
            state.refresh_checks();
        }
        "pcb.route_track" => {
            state.view = PrimaryView::Board;
            state.tool = ActiveTool::RouteTrack;
        }
        "pcb.route_diff_pair" => {
            state.view = PrimaryView::Board;
            state.tool = ActiveTool::RouteDiffPair;
        }
        "pcb.tune_length_or_delay" => {
            state.view = PrimaryView::Board;
            state.tool = ActiveTool::TuneTrack;
        }
        "pcb.autoroute" => state.run_autorouter_action(),
        "pcb.fill_zones" => state.run_fill_zones_action(),
        "pcb.place_via" => {
            state.view = PrimaryView::Board;
            state.tool = ActiveTool::PlaceVia;
        }
        "pcb.update_from_sch" => {
            let _ = state.engine_mut().apply(Transaction::human("Sync Sch->PCB", vec![Command::UpdatePcbFromSchematic]));
            state.refresh_checks();
        }
        "checks.run_all" => state.refresh_checks(),
        "sim.run_spice" => state.run_spice_action(),
        other if other.starts_with("plugin.") => state.trigger_plugin(other),
        _ => {}
    }
}
