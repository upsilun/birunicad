use crate::canvas::{
    draw_gerber_canvas, draw_pcb_canvas, draw_schematic_canvas, draw_studio_3d_canvas,
};
use crate::state::{ActiveTool, BiruniAppState, PrimaryView, RightDockTab, SplitMode};
use crate::ui_theme::to_color32;
use biruni_checks::{ConstraintKind, Severity};
use biruni_engine::{Command, Engine, Transaction, command_registry};
use biruni_fab::{
    export_all_gerbers, export_excellon_drill, export_interactive_bom_html, export_step_ap214,
    import_third_party_project,
};
use biruni_render::{Appearance, LayerPalette};
use egui::{Color32, RichText, ScrollArea, Stroke, Ui};
use egui_plot::{Legend, Line, Plot, PlotPoints};

pub fn draw_top_document_bar(ctx: &egui::Context, state: &mut BiruniAppState) {
    let tc = state.appearance.colors();
    egui::TopBottomPanel::top("biruni_top_bar")
        .exact_height(50.0)
        .show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                ui.label(
                    RichText::new("BiruniCAD")
                        .strong()
                        .size(15.0)
                        .color(to_color32(tc.ink)),
                );
                ui.separator();

                // Open Project Tabs
                let mut switch_tab = None;
                for (idx, eng) in state.tabs.iter().enumerate() {
                    let title = if eng.is_dirty() {
                        format!("{} •", eng.project.name)
                    } else {
                        eng.project.name.clone()
                    };
                    if ui.selectable_label(idx == state.active_tab, title).clicked() {
                        switch_tab = Some(idx);
                    }
                }
                if let Some(t) = switch_tab {
                    state.active_tab = t;
                    state.sch_cam.initialized = false;
                    state.pcb_cam.initialized = false;
                    state.cached_gerbers.clear();
                    state.refresh_checks();
                }

                // File & Demo Projects Menu
                ui.menu_button("File", |ui| {
                    if ui.button("New Starter Project").clicked() {
                        state.tabs.push(Engine::default());
                        state.active_tab = state.tabs.len() - 1;
                        state.sch_cam.initialized = false;
                        state.pcb_cam.initialized = false;
                        state.refresh_checks();
                        ui.close_menu();
                    }
                    if ui.button("Open KiCad Project...").clicked() {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("KiCad 9/10 Project", &["kicad_pro", "kicad_pcb", "kicad_sch"])
                            .pick_file()
                        {
                            match Engine::open(&path) {
                                Ok(eng) => {
                                    state.tabs.push(eng);
                                    state.active_tab = state.tabs.len() - 1;
                                    state.sch_cam.initialized = false;
                                    state.pcb_cam.initialized = false;
                                    state.cached_gerbers.clear();
                                    state.refresh_checks();
                                }
                                Err(e) => state.status_toast = e,
                            }
                        }
                        ui.close_menu();
                    }
                    if ui.button("Import CAD (Altium / Eagle / EasyEDA / Allegro / PADS / gEDA / LTspice)...").clicked() {
                        if let Some(path) = rfd::FileDialog::new().pick_file() {
                            match import_third_party_project(&path) {
                                Ok((eng, fmt)) => {
                                    state.status_toast = format!("Imported {} design", fmt.label());
                                    state.tabs.push(eng);
                                    state.active_tab = state.tabs.len() - 1;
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
                    if ui.button("Save (Ctrl+S)").clicked() {
                        match state.engine_mut().save() {
                            Ok(files) => {
                                state.status_toast = format!("Saved {} file(s)", files.len());
                            }
                            Err(e) => state.status_toast = e,
                        }
                        ui.close_menu();
                    }
                    if ui.button("Export Gerbers + Drill + STEP").clicked() {
                        let out = state.work_output_dir().join(&state.engine().project.name);
                        let _ = std::fs::create_dir_all(&out);
                        if let Ok(files) = export_all_gerbers(&state.engine().pcb, &out, &state.engine().project.name) {
                            let _ = std::fs::write(out.join("drill.drl"), export_excellon_drill(&state.engine().pcb));
                            let _ = std::fs::write(out.join("assembly.step"), export_step_ap214(&state.engine().pcb));
                            state.status_toast = format!("Exported {} Gerbers + Drill + STEP to {}", files.len(), out.display());
                        }
                        ui.close_menu();
                    }
                });

                let demos = state.engine().libraries.demos.clone();
                if !demos.is_empty() {
                    ui.menu_button("Demo Projects", |ui| {
                        for d in &demos {
                            if ui.button(&d.name).clicked() {
                                let dest = BiruniAppState::demo_copies_dir();
                                match Engine::open_demo_copy(&d.pro_path, &dest) {
                                    Ok(eng) => {
                                        state.status_toast = format!(
                                            "Opened writable copy of KiCad demo '{}'",
                                            d.name
                                        );
                                        state.tabs.push(eng);
                                        state.active_tab = state.tabs.len() - 1;
                                        state.active_subsheet = None;
                                        state.sch_cam.initialized = false;
                                        state.pcb_cam.initialized = false;
                                        state.cached_gerbers.clear();
                                        state.refresh_checks();
                                    }
                                    Err(e) => state.status_toast = e,
                                }
                                ui.close_menu();
                            }
                        }
                    });
                }

                ui.separator();

                // 6 Primary Views Switcher
                for v in PrimaryView::ALL {
                    if ui.selectable_label(state.view == v, v.label()).clicked() {
                        state.view = v;
                        if v == PrimaryView::Gerber {
                            state.refresh_gerbers();
                        }
                    }
                }

                ui.separator();

                // Split Cross-Probe View Toggle
                ui.menu_button(
                    match state.split_mode {
                        SplitMode::Single => "Split: Off",
                        SplitMode::SchAndBoard => "Split: Sch+PCB",
                        SplitMode::BoardAnd3D => "Split: PCB+3D",
                    },
                    |ui| {
                        if ui.button("Single View").clicked() {
                            state.split_mode = SplitMode::Single;
                            ui.close_menu();
                        }
                        if ui.button("Schematic + Board (Cross-Probe)").clicked() {
                            state.split_mode = SplitMode::SchAndBoard;
                            ui.close_menu();
                        }
                        if ui.button("Board + 3D Studio").clicked() {
                            state.split_mode = SplitMode::BoardAnd3D;
                            ui.close_menu();
                        }
                    },
                );

                // KiCad 10 Design Variants Dropdown
                let active_var_label = state
                    .engine()
                    .project
                    .active_variant
                    .clone()
                    .unwrap_or_else(|| "Default".into());
                let variants: Vec<String> = state
                    .engine()
                    .project
                    .variants
                    .iter()
                    .map(|v| v.name.clone())
                    .collect();
                ui.menu_button(format!("Variant: {}", active_var_label), |ui| {
                    if ui.button("Default (Base Schematic)").clicked() {
                        let _ = state.engine_mut().apply(Transaction::human(
                            "Select Default variant",
                            vec![Command::SetActiveVariant { variant_name: None }],
                        ));
                        ui.close_menu();
                    }
                    for vname in variants {
                        if ui.button(&vname).clicked() {
                            let _ = state.engine_mut().apply(Transaction::human(
                                format!("Select variant {}", vname),
                                vec![Command::SetActiveVariant {
                                    variant_name: Some(vname),
                                }],
                            ));
                            ui.close_menu();
                        }
                    }
                });

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let err_total = state.drc_report.error_count() + state.erc_report.error_count();
                    let chk_col = if err_total > 0 {
                        to_color32(tc.error)
                    } else {
                        to_color32(tc.wire)
                    };
                    if ui
                        .button(
                            RichText::new(format!(
                                "Checks: {} err · {} unconn",
                                err_total, state.drc_report.unconnected_count
                            ))
                            .color(chk_col),
                        )
                        .clicked()
                    {
                        state.right_dock_open = !state.right_dock_open;
                        state.right_dock_tab = RightDockTab::Checks;
                    }

                    if ui
                        .button(match state.appearance {
                            Appearance::Porcelain => "Dark",
                            Appearance::Cold => "Light",
                        })
                        .clicked()
                    {
                        state.appearance = match state.appearance {
                            Appearance::Porcelain => Appearance::Cold,
                            Appearance::Cold => Appearance::Porcelain,
                        };
                    }

                    let pending = state.engine().proposals.len();
                    let agent_lbl = if pending > 0 {
                        format!("Agent ({}) Ctrl+J", pending)
                    } else {
                        "Agent Ctrl+J".into()
                    };
                    if ui.button(agent_lbl).clicked() {
                        state.agent_bar_open = !state.agent_bar_open;
                    }

                    if ui.button("Search Ctrl+K").clicked() {
                        state.palette_open = !state.palette_open;
                    }
                });
            });
        });
}

pub fn draw_left_navigator_and_inspector(ctx: &egui::Context, state: &mut BiruniAppState) {
    egui::SidePanel::left("biruni_left_nav")
        .default_width(248.0)
        .resizable(true)
        .show(ctx, |ui| {
            ScrollArea::vertical().id_salt("left_nav_scroll").show(ui, |ui| {
                match state.view {
                    PrimaryView::Schematic => {
                        ui.label(RichText::new("Sheets & Hierarchy").strong());
                        if ui
                            .selectable_label(state.active_subsheet.is_none(), "/ (Root Sheet)")
                            .clicked()
                        {
                            state.active_subsheet = None;
                            state.sch_cam.initialized = false;
                        }
                        let sub_names: Vec<(usize, String, bool)> = state
                            .engine()
                            .schematic
                            .sheets
                            .iter()
                            .enumerate()
                            .map(|(i, s)| (i, format!("  /{} ({})", s.name, s.file), s.sub_sheet.is_some()))
                            .collect();
                        for (idx, label, loaded) in sub_names {
                            if ui
                                .add_enabled(
                                    loaded,
                                    egui::Button::new(label)
                                        .selected(state.active_subsheet == Some(idx)),
                                )
                                .clicked()
                            {
                                state.active_subsheet = Some(idx);
                                state.sch_cam.initialized = false;
                            }
                        }

                        ui.separator();
                        ui.checkbox(&mut state.show_hop_overs, "KiCad 10 Wire Hop-Overs");
                        ui.checkbox(&mut state.place_local_power, "KiCad 10 Local Power Symbol");

                        ui.separator();
                        ui.label(RichText::new("Components").strong());
                        let refs: Vec<(String, String)> = state
                            .engine()
                            .schematic
                            .all_component_symbols()
                            .iter()
                            .map(|s| (s.reference().to_string(), s.value().to_string()))
                            .collect();
                        for (r, v) in refs.into_iter().take(60) {
                            let sel = state.selected_refs.contains(&r);
                            if ui.selectable_label(sel, format!("{} · {}", r, v)).clicked() {
                                state.select_and_cross_probe(&r, true);
                            }
                        }
                    }
                    PrimaryView::Board => {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Layers").strong());
                            egui::ComboBox::from_id_salt("palette_combo")
                                .selected_text(state.layer_palette.name())
                                .show_ui(ui, |ui| {
                                    for p in LayerPalette::ALL {
                                        ui.selectable_value(&mut state.layer_palette, p, p.name());
                                    }
                                });
                        });

                        let layers: Vec<String> = state
                            .engine()
                            .pcb
                            .layers
                            .iter()
                            .map(|l| l.name.clone())
                            .collect();
                        for lname in layers {
                            let col = to_color32(
                                state.layer_palette.layer_color(&lname, state.appearance),
                            );
                            let mut visible = !state.hidden_layers.contains(&lname);
                            ui.horizontal(|ui| {
                                if ui.checkbox(&mut visible, "").changed() {
                                    if visible {
                                        state.hidden_layers.remove(&lname);
                                    } else {
                                        state.hidden_layers.insert(lname.clone());
                                    }
                                }
                                let (swatch, _) = ui.allocate_exact_size(
                                    egui::vec2(10.0, 10.0),
                                    egui::Sense::hover(),
                                );
                                ui.painter().rect_filled(swatch, 2.0, col);
                                let is_active = state.active_pcb_layer == lname;
                                if ui.selectable_label(is_active, &lname).clicked() && lname.ends_with(".Cu") {
                                    state.active_pcb_layer = lname;
                                }
                            });
                        }

                        ui.separator();
                        ui.checkbox(&mut state.show_ratsnest, "Show Ratsnest Airwires");
                        ui.label(RichText::new("Impedance & Stackup").strong());
                        ui.label(
                            RichText::new(&state.engine().pcb.stackup.preset_name)
                                .small(),
                        );
                        ui.horizontal(|ui| {
                            if ui.small_button("2-Layer FR4").clicked() {
                                let _ = state.engine_mut().apply(Transaction::human(
                                    "2-Layer FR4 Stackup",
                                    vec![Command::SetStackupPreset { preset: "2layer".into() }],
                                ));
                            }
                            if ui.small_button("4-Layer JLC7628").clicked() {
                                let _ = state.engine_mut().apply(Transaction::human(
                                    "4-Layer JLC7628 Stackup",
                                    vec![Command::SetStackupPreset { preset: "jlc7628".into() }],
                                ));
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label("Target Z0 (Ω):");
                            ui.add(egui::DragValue::new(&mut state.target_z0_ohm).range(25.0..=150.0));
                            if ui.small_button("Use W").clicked() {
                                state.route_width_mm = state
                                    .engine()
                                    .pcb
                                    .stackup
                                    .width_for_target_impedance(&state.active_pcb_layer, state.target_z0_ohm);
                            }
                        });
                        let (z0, delay) = state
                            .engine()
                            .pcb
                            .stackup
                            .trace_impedance_and_delay(&state.active_pcb_layer, state.route_width_mm);
                        ui.label(
                            RichText::new(format!(
                                "W {:.3} mm -> {:.1} Ω · {:.2} ps/mm",
                                state.route_width_mm, z0, delay
                            ))
                            .monospace()
                            .small(),
                        );
                    }
                    PrimaryView::Studio3D => {
                        ui.label(RichText::new("3D Studio Look").strong());
                        for mask in ["Green", "Matte Black", "Blue", "Red", "Purple", "White"] {
                            let cur = state.engine().pcb.stackup.solder_mask_color == mask;
                            if ui.selectable_label(cur, format!("Mask: {}", mask)).clicked() {
                                state.engine_mut().pcb.stackup.solder_mask_color = mask.into();
                            }
                        }
                        ui.separator();
                        ui.label(RichText::new("Camera Presets").strong());
                        if ui.button("Isometric View").clicked() {
                            state.cam_3d_yaw = -34.0;
                            state.cam_3d_pitch = 52.0;
                            state.cam_3d_zoom = 1.0;
                        }
                        if ui.button("Top Orthographic").clicked() {
                            state.cam_3d_yaw = 0.0;
                            state.cam_3d_pitch = 0.0;
                        }
                        if ui.button("Front Edge Profile").clicked() {
                            state.cam_3d_yaw = 0.0;
                            state.cam_3d_pitch = 82.0;
                        }
                        ui.separator();
                        if ui.button("Open in Blender").clicked() {
                            state.trigger_plugin("plugin.open_in_blender");
                        }
                    }
                    PrimaryView::Gerber => {
                        ui.label(RichText::new("Gerber X2 Layers").strong());
                        if ui.button("Regenerate Live Gerbers").clicked() {
                            state.refresh_gerbers();
                        }
                        let keys: Vec<String> = state.cached_gerbers.keys().cloned().collect();
                        for k in keys {
                            if ui
                                .selectable_label(state.active_gerber_layer == k, &k)
                                .clicked()
                            {
                                state.active_gerber_layer = k;
                            }
                        }
                    }
                    PrimaryView::Libraries | PrimaryView::Assembly => {
                        ui.label(RichText::new("KiCad Stock Libraries").strong());
                        let share = state
                            .engine()
                            .libraries
                            .stock_data_home
                            .as_ref()
                            .map(|p| p.display().to_string())
                            .unwrap_or_else(|| "Built-in".into());
                        ui.label(RichText::new(share).small());
                        ui.label(format!(
                            "{} symbol libs · {} .pretty dirs",
                            state.engine().libraries.symbol_lib_files.len(),
                            state.engine().libraries.footprint_lib_dirs.len()
                        ));
                    }
                }

                // Inline Selection Inspector (Kelvin design-bar §2 & §8.5)
                if let Some(sel_ref) = state.selected_refs.iter().next().cloned() {
                    ui.separator();
                    ui.label(RichText::new(format!("Selection: {}", sel_ref)).strong());

                    let fp_snapshot = state
                        .engine()
                        .pcb
                        .footprints
                        .iter()
                        .find(|f| f.reference == sel_ref)
                        .cloned();
                    if let Some(fp) = fp_snapshot {
                        ui.label(RichText::new(format!("Footprint: {}", fp.lib_id)).small());
                        let mut x = fp.at.x;
                        let mut y = fp.at.y;
                        ui.horizontal(|ui| {
                            ui.label("X/Y:");
                            let cx = ui.add(egui::DragValue::new(&mut x).speed(0.25)).changed();
                            let cy = ui.add(egui::DragValue::new(&mut y).speed(0.25)).changed();
                            if cx || cy {
                                let _ = state.engine_mut().apply(Transaction::human(
                                    format!("Move {}", sel_ref),
                                    vec![Command::PcbMoveFootprint {
                                        reference: sel_ref.clone(),
                                        to: biruni_engine::V2::new(x, y),
                                    }],
                                ));
                                state.refresh_checks();
                            }
                        });
                        ui.horizontal(|ui| {
                            if ui.small_button("Rotate 90° (R)").clicked() {
                                let _ = state.engine_mut().apply(Transaction::human(
                                    format!("Rotate {}", sel_ref),
                                    vec![Command::PcbRotateFootprint {
                                        reference: sel_ref.clone(),
                                        delta_deg: 90.0,
                                    }],
                                ));
                                state.refresh_checks();
                            }
                            if ui.small_button("Flip Side (F)").clicked() {
                                let _ = state.engine_mut().apply(Transaction::human(
                                    format!("Flip {}", sel_ref),
                                    vec![Command::PcbFlipFootprint {
                                        reference: sel_ref.clone(),
                                    }],
                                ));
                                state.refresh_checks();
                            }
                        });
                        let mut dnp = fp.dnp;
                        if ui.checkbox(&mut dnp, "Do Not Populate (DNP)").changed() {
                            let _ = state.engine_mut().apply(Transaction::human(
                                format!("Toggle DNP on {}", sel_ref),
                                vec![Command::PcbSetFootprintDnp {
                                    reference: sel_ref.clone(),
                                    dnp,
                                }],
                            ));
                        }
                        if fp.pads.len() >= 2 && ui.small_button("KiCad 10 Swap Pads 1 <-> 2").clicked() {
                            let p0 = fp.pads[0].number.clone();
                            let p1 = fp.pads[1].number.clone();
                            let _ = state.engine_mut().apply(Transaction::human(
                                format!("Swap pads on {}", sel_ref),
                                vec![Command::PcbSwapPads {
                                    reference: sel_ref.clone(),
                                    pad_a: p0,
                                    pad_b: p1,
                                }],
                            ));
                            state.refresh_checks();
                        }
                    }

                    if ui.small_button("Toggle KiCad 10 Alternate Body Style").clicked() {
                        let _ = state.engine_mut().apply(Transaction::human(
                            format!("Toggle body style on {}", sel_ref),
                            vec![Command::SchToggleBodyStyle {
                                reference_or_uuid: sel_ref,
                            }],
                        ));
                    }
                }
            });
        });
}

pub fn draw_right_dock(ctx: &egui::Context, state: &mut BiruniAppState) {
    if !state.right_dock_open {
        return;
    }
    let tc = state.appearance.colors();
    egui::SidePanel::right("biruni_right_dock")
        .default_width(330.0)
        .resizable(true)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut state.right_dock_tab, RightDockTab::Checks, "Checks");
                ui.selectable_value(&mut state.right_dock_tab, RightDockTab::Rules, "Rules");
                ui.selectable_value(&mut state.right_dock_tab, RightDockTab::Simulator, "SPICE");
                ui.selectable_value(&mut state.right_dock_tab, RightDockTab::Plugins, "Plugins");
            });
            ui.separator();

            ScrollArea::vertical().id_salt("right_dock_scroll").show(ui, |ui| {
                match state.right_dock_tab {
                    RightDockTab::Checks => {
                        ui.horizontal(|ui| {
                            if ui.button("Run DRC & ERC (F5)").clicked() {
                                state.refresh_checks();
                            }
                            if ui.button("Sync Sch -> PCB (F8)").clicked() {
                                let _ = state.engine_mut().apply(Transaction::human(
                                    "Update PCB from Schematic",
                                    vec![Command::UpdatePcbFromSchematic],
                                ));
                                state.refresh_checks();
                            }
                        });
                        ui.label(format!(
                            "DRC: {} violations, {} unconnected · ERC: {} items",
                            state.drc_report.violations.len(),
                            state.drc_report.unconnected_count,
                            state.erc_report.violations.len()
                        ));
                        ui.separator();

                        let mut apply_fix_cmd: Option<Command> = None;
                        let mut fly_to_pcb = None;
                        let mut fly_to_sch = None;

                        for v in state
                            .drc_report
                            .violations
                            .iter()
                            .chain(state.drc_report.unconnected_items.iter().take(25))
                            .chain(state.erc_report.violations.iter())
                        {
                            let col = if v.severity == Severity::Error {
                                to_color32(tc.error)
                            } else {
                                to_color32(tc.warning)
                            };
                            egui::Frame::group(ui.style()).show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(format!("[{}]", v.domain)).color(col).strong());
                                    ui.label(RichText::new(&v.rule).monospace());
                                });
                                ui.label(&v.message);
                                if let (Some(m), Some(r)) = (&v.measured, &v.required) {
                                    ui.label(
                                        RichText::new(format!("Measured: {} · Required: {}", m, r))
                                            .small()
                                            .monospace(),
                                    );
                                }
                                ui.horizontal(|ui| {
                                    if ui.small_button("Locate").clicked() {
                                        if v.domain == "DRC" {
                                            fly_to_pcb = Some(v.at);
                                        } else {
                                            fly_to_sch = Some(v.at);
                                        }
                                    }
                                    if let Some(fix) = &v.suggested_fix {
                                        if ui.small_button("Apply Suggested Fix").clicked() {
                                            apply_fix_cmd = Some(fix.clone());
                                        }
                                    }
                                });
                            });
                        }

                        if let Some(pt) = fly_to_pcb {
                            state.view = PrimaryView::Board;
                            state.pcb_cam.center = pt;
                            state.pcb_cam.zoom_px_per_mm = state.pcb_cam.zoom_px_per_mm.max(12.0);
                        }
                        if let Some(pt) = fly_to_sch {
                            state.view = PrimaryView::Schematic;
                            state.sch_cam.center = pt;
                            state.sch_cam.zoom_px_per_mm = state.sch_cam.zoom_px_per_mm.max(10.0);
                        }
                        if let Some(cmd) = apply_fix_cmd {
                            let _ = state
                                .engine_mut()
                                .apply(Transaction::human("Apply violation fix", vec![cmd]));
                            state.refresh_checks();
                        }
                    }
                    RightDockTab::Rules => {
                        ui.label(RichText::new("KiCad 10 Graphical Rule Editor").strong());
                        ui.horizontal(|ui| {
                            ui.label("Default Clearance (mm):");
                            ui.add(
                                egui::DragValue::new(&mut state.rules.default_clearance_mm)
                                    .speed(0.02)
                                    .range(0.05..=2.0),
                            );
                        });
                        ui.horizontal(|ui| {
                            ui.label("Min Track Width (mm):");
                            ui.add(
                                egui::DragValue::new(&mut state.rules.min_track_width_mm)
                                    .speed(0.02)
                                    .range(0.05..=2.0),
                            );
                        });
                        ui.separator();
                        ui.label(RichText::new("Add Custom Rule (.kicad_dru)").strong());
                        ui.text_edit_singleline(&mut state.new_rule_draft.name);
                        egui::ComboBox::from_id_salt("rule_kind_cb")
                            .selected_text(state.new_rule_draft.kind.label())
                            .show_ui(ui, |ui| {
                                for k in ConstraintKind::ALL {
                                    ui.selectable_value(&mut state.new_rule_draft.kind, k, k.label());
                                }
                            });
                        let mut net_pat = state.new_rule_draft.net_pattern.clone().unwrap_or_default();
                        ui.horizontal(|ui| {
                            ui.label("Net filter:");
                            if ui.text_edit_singleline(&mut net_pat).changed() {
                                state.new_rule_draft.net_pattern = Some(net_pat);
                            }
                        });
                        let mut min_v = state.new_rule_draft.min_val.unwrap_or(0.3);
                        ui.horizontal(|ui| {
                            ui.label("Min value:");
                            if ui.add(egui::DragValue::new(&mut min_v).speed(0.05)).changed() {
                                state.new_rule_draft.min_val = Some(min_v);
                            }
                        });
                        if ui.button("Add Graphical Rule").clicked() {
                            state.rules.graphical_rules.push(state.new_rule_draft.clone());
                            state.refresh_checks();
                        }
                        ui.separator();
                        for r in &mut state.rules.graphical_rules {
                            ui.checkbox(&mut r.enabled, format!("{} ({})", r.name, r.kind.label()));
                        }
                        if !state.rules.graphical_rules.is_empty() {
                            ui.collapsing("Compiled .kicad_dru S-Expression", |ui| {
                                ui.code(state.rules.export_dru());
                            });
                        }
                    }
                    RightDockTab::Simulator => {
                        ui.label(RichText::new("Integrated SPICE Simulator").strong());
                        ui.horizontal(|ui| {
                            if ui.small_button("Transient").clicked() {
                                state.spice_command = ".tran 20u 10m".into();
                            }
                            if ui.small_button("AC Bode").clicked() {
                                state.spice_command = ".ac dec 20 10 1000000".into();
                            }
                            if ui.small_button("DC .op").clicked() {
                                state.spice_command = ".op".into();
                            }
                        });
                        ui.text_edit_singleline(&mut state.spice_command);
                        if ui.button("Run SPICE Simulation (F9)").clicked() {
                            state.run_spice_action();
                        }

                        if let Some(sim) = &state.last_sim_result {
                            ui.label(RichText::new(&sim.engine_used).small());
                            if !sim.traces.is_empty() {
                                let palette = [
                                    Color32::from_rgb(203, 83, 67),
                                    Color32::from_rgb(66, 124, 219),
                                    Color32::from_rgb(46, 138, 87),
                                    Color32::from_rgb(184, 134, 45),
                                ];
                                Plot::new("biruni_spice_plot")
                                    .height(220.0)
                                    .legend(Legend::default())
                                    .show(ui, |plot_ui| {
                                        for (idx, tr) in sim.traces.iter().enumerate() {
                                            let pts: PlotPoints = tr
                                                .x
                                                .iter()
                                                .zip(tr.y.iter())
                                                .map(|(&x, &y)| [x, y])
                                                .collect();
                                            plot_ui.line(
                                                Line::new(pts)
                                                    .name(&tr.name)
                                                    .color(palette[idx % palette.len()])
                                                    .width(1.8_f32),
                                            );
                                        }
                                    });
                            }
                            if !sim.dc_operating_point.is_empty() {
                                ui.collapsing("DC Node Voltages", |ui| {
                                    for (node, val) in &sim.dc_operating_point {
                                        ui.label(RichText::new(format!("{} = {:.4} V", node, val)).monospace());
                                    }
                                });
                            }
                            ui.collapsing("Generated SPICE Netlist", |ui| {
                                ui.code(&sim.netlist);
                            });
                        }
                    }
                    RightDockTab::Plugins => {
                        ui.label(RichText::new("Built-in Hardware Plugins").strong());

                        egui::Frame::group(ui.style()).show(ui, |ui| {
                            ui.label(RichText::new("Via Stitching").strong());
                            ui.horizontal(|ui| {
                                ui.label("Net:");
                                ui.text_edit_singleline(&mut state.stitch_net);
                            });
                            ui.horizontal(|ui| {
                                ui.label("Pitch (mm):");
                                ui.add(egui::DragValue::new(&mut state.stitch_pitch_mm).range(1.5..=20.0));
                            });
                            if ui.button("Run Via Stitching").clicked() {
                                state.trigger_plugin("plugin.via_stitching");
                            }
                        });

                        egui::Frame::group(ui.style()).show(ui, |ui| {
                            ui.label(RichText::new("Board Panelizer").strong());
                            ui.horizontal(|ui| {
                                ui.label("Cols × Rows:");
                                ui.add(egui::DragValue::new(&mut state.panel_cols).range(1..=6));
                                ui.add(egui::DragValue::new(&mut state.panel_rows).range(1..=6));
                            });
                            if ui.button("Panelize Board").clicked() {
                                state.trigger_plugin("plugin.panelizer");
                            }
                        });

                        egui::Frame::group(ui.style()).show(ui, |ui| {
                            ui.label(RichText::new("LCSC Part Importer").strong());
                            ui.horizontal(|ui| {
                                ui.label("LCSC #:");
                                ui.text_edit_singleline(&mut state.lcsc_code);
                            });
                            ui.horizontal(|ui| {
                                ui.label("Ref / Val:");
                                ui.text_edit_singleline(&mut state.lcsc_ref);
                                ui.text_edit_singleline(&mut state.lcsc_val);
                            });
                            if ui.button("Import Part").clicked() {
                                state.trigger_plugin("plugin.lcsc_import");
                            }
                        });

                        egui::Frame::group(ui.style()).show(ui, |ui| {
                            ui.label(RichText::new("Manufacturing & 3D").strong());
                            if ui.button("Export JLCPCB Fab Bundle (.zip)").clicked() {
                                state.trigger_plugin("plugin.fab_bundle");
                            }
                            if ui.button("Export Blender Studio Scene").clicked() {
                                state.trigger_plugin("plugin.open_in_blender");
                            }
                        });
                    }
                }
            });
        });
}

/// View 4: Library Browser, Symbol & Footprint Editor, and KiCad 10 CSV Pin Table Import/Export.
pub fn draw_libraries_view(ui: &mut Ui, state: &mut BiruniAppState) {
    ui.columns(2, |cols| {
        cols[0].heading("Symbol Library & KiCad 10 CSV Pin Table");
        cols[0].horizontal(|ui| {
            ui.label("Search Symbols:");
            ui.text_edit_singleline(&mut state.lib_search_query);
        });
        let query = state.lib_search_query.clone();
        let sym_hits = state.engine_mut().libraries.search_symbols(&query, 40);
        ScrollArea::vertical()
            .id_salt("sym_lib_hits")
            .max_height(210.0)
            .show(&mut cols[0], |ui| {
                for hit in sym_hits {
                    let sel = state.selected_lib_symbol_id == hit.full_id;
                    if ui.selectable_label(sel, &hit.full_id).clicked() {
                        state.selected_lib_symbol_id = hit.full_id.clone();
                        state.place_lib_id = hit.full_id;
                        state.refresh_csv_buffer();
                    }
                }
            });

        cols[0].separator();
        cols[0].horizontal(|ui| {
            ui.label(
                RichText::new(format!("CSV Pin Table — {}", state.selected_lib_symbol_id)).strong(),
            );
            if ui.small_button("Place in Schematic").clicked() {
                state.place_lib_id = state.selected_lib_symbol_id.clone();
                state.view = PrimaryView::Schematic;
                state.tool = ActiveTool::PlaceSymbol;
            }
        });
        cols[0].add(
            egui::TextEdit::multiline(&mut state.csv_pin_buffer)
                .font(egui::TextStyle::Monospace)
                .desired_rows(10)
                .desired_width(f32::INFINITY),
        );
        cols[0].horizontal(|ui| {
            if ui.button("Apply CSV Pin Table to Project Symbol").clicked() {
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
                        state.status_toast = format!("Imported {} pins from CSV into {}", cnt, id);
                    }
                    Err(e) => state.status_toast = e,
                }
            }
            if ui.button("Save CSV...").clicked() {
                let dir = state.work_output_dir();
                let _ = std::fs::create_dir_all(&dir);
                let out = dir.join("symbol_pins.csv");
                if std::fs::write(&out, &state.csv_pin_buffer).is_ok() {
                    state.status_toast = format!("Saved CSV pin table to {}", out.display());
                }
            }
        });

        cols[1].heading("Footprint (.pretty) Browser");
        cols[1].horizontal(|ui| {
            ui.label("Search Footprints:");
            ui.text_edit_singleline(&mut state.lib_footprint_query);
        });
        let fp_hits = state
            .engine()
            .libraries
            .search_footprints(&state.lib_footprint_query, 60);
        ScrollArea::vertical()
            .id_salt("fp_lib_hits")
            .max_height(460.0)
            .show(&mut cols[1], |ui| {
                for hit in fp_hits {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&hit.full_id).monospace());
                        if ui.small_button("Place on PCB").clicked() {
                            let c = state.pcb_cam.center;
                            let n = state.engine().pcb.footprints.len() + 1;
                            let _ = state.engine_mut().apply(Transaction::human(
                                format!("Place {}", hit.name),
                                vec![Command::PcbPlaceFootprint {
                                    reference: format!("U{}", n),
                                    value: hit.name.clone(),
                                    lib_id: hit.full_id.clone(),
                                    at: c,
                                    rotation_deg: 0.0,
                                    layer: "F.Cu".into(),
                                }],
                            ));
                            state.view = PrimaryView::Board;
                            state.refresh_checks();
                        }
                    });
                }
            });
    });
}

/// View 6: Interactive Workbench Assembly BOM View (click row to highlight pads on board, tick off soldered parts!).
pub fn draw_assembly_view(ui: &mut Ui, state: &mut BiruniAppState) {
    ui.columns(2, |cols| {
        let rows = state.current_bom();
        let total_parts: usize = rows.iter().filter(|r| !r.dnp).map(|r| r.quantity).sum();
        let done_parts = state.soldered_refs.len();

        cols[0].horizontal(|ui| {
            ui.heading("Interactive Workbench Assembly");
            if ui.button("Export HTML iBOM").clicked() {
                let dir = state.work_output_dir();
                let _ = std::fs::create_dir_all(&dir);
                let out = dir.join(format!("{}-ibom.html", state.engine().project.name));
                if std::fs::write(
                    &out,
                    export_interactive_bom_html(&state.engine().project.name, &rows),
                )
                .is_ok()
                {
                    state.status_toast = format!("Exported Interactive HTML BOM to {}", out.display());
                }
            }
        });
        cols[0].label(format!(
            "Progress: {} / {} populated components soldered · Active Variant: {}",
            done_parts,
            total_parts,
            state
                .engine()
                .project
                .active_variant
                .as_deref()
                .unwrap_or("Default")
        ));
        cols[0].horizontal(|ui| {
            for side in ["All", "Top", "Bottom"] {
                ui.selectable_value(&mut state.assembly_filter_side, side.into(), side);
            }
        });
        cols[0].separator();

        ScrollArea::vertical()
            .id_salt("assembly_bom_scroll")
            .show(&mut cols[0], |ui| {
                for row in rows {
                    if state.assembly_filter_side != "All" && row.side != state.assembly_filter_side {
                        continue;
                    }
                    let all_done = row
                        .references
                        .iter()
                        .all(|r| state.soldered_refs.contains(r));
                    let mut checked = all_done;
                    ui.horizontal(|ui| {
                        if ui.checkbox(&mut checked, "").changed() {
                            for r in &row.references {
                                if checked {
                                    state.soldered_refs.insert(r.clone());
                                } else {
                                    state.soldered_refs.remove(r);
                                }
                            }
                        }
                        let label = format!(
                            "{}× {}  [{}]  ({}){}",
                            row.quantity,
                            row.value,
                            row.references.join(", "),
                            row.side,
                            if row.dnp { "  DNP" } else { "" }
                        );
                        if ui.selectable_label(false, label).clicked() {
                            state.selected_refs.clear();
                            for r in &row.references {
                                state.selected_refs.insert(r.clone());
                            }
                            if let Some(first) = row.references.first() {
                                if let Some(fp) = state
                                    .engine()
                                    .pcb
                                    .footprints
                                    .iter()
                                    .find(|f| &f.reference == first)
                                {
                                    state.pcb_cam.center = fp.at;
                                }
                            }
                        }
                    });
                }
            });

        draw_pcb_canvas(&mut cols[1], state);
    });
}

pub fn draw_bottom_editing_palette_and_status(ctx: &egui::Context, state: &mut BiruniAppState) {
    egui::TopBottomPanel::bottom("biruni_bottom_bar")
        .exact_height(42.0)
        .show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                // Context editing tool strip (Kelvin design-bar §8.2 #3)
                let tools: &[ActiveTool] = match state.view {
                    PrimaryView::Schematic => &[
                        ActiveTool::Select,
                        ActiveTool::Lasso,
                        ActiveTool::PlaceSymbol,
                        ActiveTool::DrawWire,
                        ActiveTool::DrawBus,
                        ActiveTool::PlaceLabel,
                        ActiveTool::PlaceNoConnect,
                    ],
                    _ => &[
                        ActiveTool::Select,
                        ActiveTool::Lasso,
                        ActiveTool::RouteTrack,
                        ActiveTool::RouteDiffPair,
                        ActiveTool::TuneTrack,
                        ActiveTool::PlaceVia,
                        ActiveTool::DrawZone,
                    ],
                };
                for &t in tools {
                    if ui.selectable_label(state.tool == t, t.label()).clicked() {
                        state.tool = t;
                        state.pending_anchor = None;
                        state.zone_draft_pts.clear();
                        state.lasso_trail.clear();
                    }
                }

                if state.view == PrimaryView::Board && state.show_extended_toolbar {
                    ui.separator();
                    if ui.button("Fill Zones (B)").clicked() {
                        state.run_fill_zones_action();
                    }
                    if ui.button("Autoroute").clicked() {
                        state.run_autorouter_action();
                    }
                }

                ui.separator();
                // History Timeline Scrubber
                let len = state.engine().history_len();
                if len > 1 {
                    let mut cur = state.engine().history_cursor();
                    ui.label("History:");
                    if ui
                        .add(egui::Slider::new(&mut cur, 0..=(len - 1)).show_value(true))
                        .changed()
                    {
                        state.engine_mut().scrub_to(cur);
                        state.refresh_checks();
                    }
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Fit").clicked() {
                        state.sch_cam.initialized = false;
                        state.pcb_cam.initialized = false;
                        state.gerber_cam.initialized = false;
                    }
                    egui::ComboBox::from_id_salt("grid_combo")
                        .selected_text(format!("Grid {:.2}mm", state.grid_step_mm))
                        .show_ui(ui, |ui| {
                            for g in [0.1, 0.25, 0.5, 1.27, 2.54] {
                                ui.selectable_value(
                                    &mut state.grid_step_mm,
                                    g,
                                    format!("{:.2} mm", g),
                                );
                            }
                        });
                    ui.label(
                        RichText::new(format!(
                            "({:.2}, {:.2}) mm",
                            state.cursor_world.x, state.cursor_world.y
                        ))
                        .monospace()
                        .small(),
                    );
                    ui.label(RichText::new(&state.status_toast).small());
                });
            });
        });
}

/// Overlays: `Ctrl+K` Command Palette & `Ctrl+J` Agent Proposal Review Bar.
pub fn draw_overlays(ctx: &egui::Context, state: &mut BiruniAppState) {
    let tc = state.appearance.colors();

    if state.palette_open {
        egui::Window::new("Command & Design Search (Ctrl+K)")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 68.0))
            .fixed_size(egui::vec2(520.0, 340.0))
            .show(ctx, |ui| {
                let resp = ui.text_edit_singleline(&mut state.palette_query);
                resp.request_focus();
                let q = state.palette_query.trim().to_ascii_lowercase();
                ui.separator();

                ScrollArea::vertical().id_salt("cmd_palette_list").show(ui, |ui| {
                    // 1. Placed Parts
                    let part_hits: Vec<(String, String)> = state
                        .engine()
                        .pcb
                        .footprints
                        .iter()
                        .filter(|f| {
                            q.is_empty()
                                || f.reference.to_ascii_lowercase().contains(&q)
                                || f.value.to_ascii_lowercase().contains(&q)
                        })
                        .take(12)
                        .map(|f| (f.reference.clone(), f.value.clone()))
                        .collect();
                    for (r, v) in part_hits {
                        if ui
                            .button(format!("[Part] {} — {} (Jump & Cross-Probe)", r, v))
                            .clicked()
                        {
                            state.select_and_cross_probe(&r, true);
                            state.palette_open = false;
                        }
                    }

                    // 2. Nets
                    let net_hits: Vec<String> = state
                        .engine()
                        .pcb
                        .nets
                        .iter()
                        .filter(|n| n.id > 0 && !q.is_empty() && n.name.to_ascii_lowercase().contains(&q))
                        .take(10)
                        .map(|n| n.name.clone())
                        .collect();
                    for nn in net_hits {
                        if ui.button(format!("[Net] {} (Highlight on Board)", nn)).clicked() {
                            state.selected_net = Some(nn);
                            state.view = PrimaryView::Board;
                            state.palette_open = false;
                        }
                    }

                    // 3. Commands & Built-in Plugins
                    for spec in command_registry() {
                        if q.is_empty()
                            || spec.name.to_ascii_lowercase().contains(&q)
                            || spec.summary.to_ascii_lowercase().contains(&q)
                        {
                            let hk = spec.hotkey.map(|k| format!("  [{}]", k)).unwrap_or_default();
                            if ui
                                .button(format!("[{}] {}{}", spec.category, spec.summary, hk))
                                .clicked()
                            {
                                execute_palette_command(state, spec.name);
                                state.palette_open = false;
                            }
                        }
                    }
                });
            });
    }

    if state.agent_bar_open || !state.engine().proposals.is_empty() {
        egui::Window::new("Biruni Agent & Proposal Review (Ctrl+J)")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -54.0))
            .fixed_size(egui::vec2(620.0, 170.0))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.checkbox(&mut state.agent_review_mode, "Review Mode (Require Approval)");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Close").clicked() {
                            state.agent_bar_open = false;
                        }
                    });
                });

                ui.horizontal(|ui| {
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut state.agent_prompt)
                            .hint_text("Ask agent: e.g. 'mark U1 DNP', 'autoroute', '4-layer 7628 stackup', 'stitch vias', 'tune'")
                            .desired_width(510.0),
                    );
                    let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if ui.button("Send").clicked() || enter {
                        state.submit_agent_prompt();
                    }
                });

                let proposals = state.engine().proposals.clone();
                if !proposals.is_empty() {
                    ui.separator();
                    for p in proposals {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("Proposal #{}: {}", p.id, p.summary))
                                    .color(to_color32(tc.accent))
                                    .strong(),
                            );
                            if ui.button("Accept").clicked() {
                                if let Ok(ap) = state.engine_mut().accept_proposal(p.id) {
                                    state.refresh_checks();
                                    state.status_toast = format!("Accepted proposal: {}", ap.label);
                                }
                            }
                            if ui
                                .button(RichText::new("Reject").color(to_color32(tc.error)))
                                .clicked()
                            {
                                state.engine_mut().reject_proposal(p.id);
                                state.status_toast = format!("Rejected proposal #{}", p.id);
                            }
                        });
                    }
                }
            });
    }
}

pub fn execute_palette_command(state: &mut BiruniAppState, name: &str) {
    match name {
        "sch.place_symbol" => {
            state.view = PrimaryView::Schematic;
            state.tool = ActiveTool::PlaceSymbol;
        }
        "sch.add_wire" => {
            state.view = PrimaryView::Schematic;
            state.tool = ActiveTool::DrawWire;
        }
        "sch.add_bus" => {
            state.view = PrimaryView::Schematic;
            state.tool = ActiveTool::DrawBus;
        }
        "sch.add_label" => {
            state.view = PrimaryView::Schematic;
            state.tool = ActiveTool::PlaceLabel;
        }
        "sch.add_no_connect" => {
            state.view = PrimaryView::Schematic;
            state.tool = ActiveTool::PlaceNoConnect;
        }
        "sch.annotate" => {
            let _ = state
                .engine_mut()
                .apply(Transaction::human("Annotate schematic", vec![Command::SchAnnotate]));
            state.refresh_checks();
        }
        "sch.create_group" => {
            let members: Vec<String> = state.selected_refs.iter().cloned().collect();
            if !members.is_empty() {
                let _ = state.engine_mut().apply(Transaction::human(
                    "Group schematic items",
                    vec![Command::SchCreateGroup {
                        name: "Group_1".into(),
                        members,
                    }],
                ));
            }
        }
        "pcb.route_track" => {
            state.view = PrimaryView::Board;
            state.tool = ActiveTool::RouteTrack;
        }
        "pcb.route_diff_pair" => {
            state.view = PrimaryView::Board;
            state.tool = ActiveTool::RouteDiffPair;
        }
        "pcb.tune_time_domain" => {
            state.view = PrimaryView::Board;
            state.tool = ActiveTool::TuneTrack;
        }
        "pcb.add_via" => {
            state.view = PrimaryView::Board;
            state.tool = ActiveTool::PlaceVia;
        }
        "pcb.fill_zones" => state.run_fill_zones_action(),
        "pcb.autoroute" => state.run_autorouter_action(),
        "pcb.update_from_sch" => {
            let _ = state.engine_mut().apply(Transaction::human(
                "Update PCB from Schematic",
                vec![Command::UpdatePcbFromSchematic],
            ));
            state.refresh_checks();
        }
        "checks.run_all" => {
            state.refresh_checks();
            state.right_dock_open = true;
            state.right_dock_tab = RightDockTab::Checks;
        }
        "sim.run_spice" => state.run_spice_action(),
        other if other.starts_with("plugin.") => state.trigger_plugin(other),
        _ => {}
    }
}

pub fn draw_central_workspace(ctx: &egui::Context, state: &mut BiruniAppState) {
    let tc = state.appearance.colors();
    egui::CentralPanel::default()
        .frame(
            egui::Frame::NONE
                .fill(to_color32(tc.ground))
                .stroke(Stroke::NONE),
        )
        .show(ctx, |ui| match state.view {
            PrimaryView::Libraries => {
                egui::Frame::central_panel(ui.style()).show(ui, |ui| {
                    draw_libraries_view(ui, state);
                });
            }
            PrimaryView::Assembly => {
                egui::Frame::central_panel(ui.style()).show(ui, |ui| {
                    draw_assembly_view(ui, state);
                });
            }
            PrimaryView::Gerber => draw_gerber_canvas(ui, state),
            PrimaryView::Schematic | PrimaryView::Board | PrimaryView::Studio3D => {
                match state.split_mode {
                    SplitMode::Single => match state.view {
                        PrimaryView::Schematic => draw_schematic_canvas(ui, state),
                        PrimaryView::Board => draw_pcb_canvas(ui, state),
                        PrimaryView::Studio3D => draw_studio_3d_canvas(ui, state),
                        _ => {}
                    },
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
                }
            }
        });
}
