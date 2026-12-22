use biruni_ax::{execute_unified_search, run_via_stitching};
use biruni_checks::{RuleSet, run_drc};
use biruni_engine::library::discover_kicad_share_dir;
use biruni_engine::pcb::PcbBoard;
use biruni_engine::{Command, Engine, Transaction, V2};
use biruni_fab::{build_bom, export_layer_gerber_x2, parse_gerber};
use biruni_router::tune_net;
use biruni_sim::run_simulation;

#[test]
fn lossless_sexpr_roundtrip_self_contained() {
    let sample_pcb = "(kicad_pcb\n\t(version 20240108)\n\t(generator \"pcbnew\")\n\t(general\n\t\t(thickness 1.6)\n\t)\n\t(layers\n\t\t(0 \"F.Cu\" signal)\n\t\t(31 \"B.Cu\" signal)\n\t\t(44 \"Edge.Cuts\" user)\n\t)\n\t(net 0 \"\")\n\t(net 1 \"GND\")\n\t(segment\n\t\t(start 100 100)\n\t\t(end 120 100)\n\t\t(width 0.25)\n\t\t(layer \"F.Cu\")\n\t\t(net 1)\n\t\t(uuid \"00000000-0000-0000-0000-000000000001\")\n\t)\n)\n";
    let parsed = PcbBoard::parse(sample_pcb).expect("parses sample kicad_pcb");
    assert_eq!(parsed.to_sexpr_string(), sample_pcb);
}

#[test]
fn lossless_roundtrip_and_zero_drc_on_pic_programmer() {
    let Some(share) = discover_kicad_share_dir() else {
        return;
    };
    let demo_pcb = share.join("demos").join("pic_programmer").join("pic_programmer.kicad_pcb");
    let demo_pro = share.join("demos").join("pic_programmer").join("pic_programmer.kicad_pro");
    if !demo_pcb.exists() {
        return;
    }
    let original_pcb_bytes = std::fs::read_to_string(&demo_pcb).unwrap();
    let eng = Engine::open(&demo_pro).expect("opens pic_programmer project");

    // 1. Unmodified re-save must be 100% byte-identical (Kelvin Gate 1)
    assert_eq!(eng.pcb.to_sexpr_string(), original_pcb_bytes);

    // 2. Unmodified pic_programmer must report 0 DRC violations and 0 unconnected items!
    let rules = RuleSet::from_project(&eng.project);
    let drc = run_drc(&eng.pcb, &eng.project, &rules);
    assert_eq!(
        drc.violations.len(),
        0,
        "Expected 0 DRC violations on unmodified pic_programmer, got: {:?}",
        drc.violations
    );
    assert_eq!(
        drc.unconnected_count, 0,
        "Expected 0 unconnected items on unmodified pic_programmer, got: {:?}",
        drc.unconnected_items
    );
}

#[test]
fn kicad10_variants_csv_pins_time_domain_tuning_and_spice() {
    let mut eng = Engine::new_starter_project("test_5v_reg");

    // 1. SPICE simulation of L7805 12V -> 5.0V regulator
    let sim = run_simulation(&eng.schematic, ".tran 50u 10m").expect("SPICE transient runs");
    let vcc = *sim.dc_operating_point.get("V(VCC)").expect("V(VCC) solved");
    assert!(
        (vcc - 5.0).abs() < 0.15,
        "Expected L7805 regulated output ~5.0V, got {}V",
        vcc
    );

    // 2. KiCad 10 Design Variants override BOM DNP & value
    eng.apply(Transaction::human(
        "Configure Minimal Variant",
        vec![
            Command::SetVariantOverride {
                variant_name: "Prototype_Minimal".into(),
                reference: "D1".into(),
                dnp: Some(true),
                value: Some("DNP_LED".into()),
                footprint: None,
            },
            Command::SetActiveVariant {
                variant_name: Some("Prototype_Minimal".into()),
            },
        ],
    ))
    .unwrap();
    let bom = build_bom(&eng.schematic, &eng.pcb, &eng.project);
    let led_row = bom
        .iter()
        .find(|r| r.references.contains(&"D1".to_string()))
        .unwrap();
    assert!(led_row.dnp);
    assert_eq!(led_row.value, "DNP_LED");

    // 3. KiCad 10 CSV Pin Table round-trip
    let mut sym = eng.schematic.resolve_lib_symbol("Regulator_Linear:L7805").unwrap().clone();
    let csv = sym.export_pins_csv();
    let count = sym.import_pins_csv(&csv).unwrap();
    assert_eq!(count, 3);

    // 4. Route a net and run KiCad 10 Time-Domain Track Tuning (target 180 ps)
    eng.apply(Transaction::human(
        "Route VCC trace",
        vec![Command::PcbAddTrack {
            start: V2::new(72.0, 72.0),
            end: V2::new(92.0, 72.0),
            width: 0.25,
            layer: "F.Cu".into(),
            net_name: "VCC".into(),
        }],
    ))
    .unwrap();
    let tuned = tune_net(&eng.pcb, "VCC", true, 180.0, 2.5, 0.8).expect("tunes VCC to 180 ps");
    assert!(
        tuned.final_delay_ps > tuned.original_delay_ps + 30.0,
        "Expected serpentine meander to increase propagation delay: {} -> {} ps",
        tuned.original_delay_ps,
        tuned.final_delay_ps
    );

    // 5. Gerber X2 export -> parse round-trip + Via Stitching + Unified Search + Undo
    let gbr = export_layer_gerber_x2(&eng.pcb, "F.Cu");
    let doc = parse_gerber("F.Cu", &gbr);
    assert!(!doc.primitives.is_empty());

    let rep = run_via_stitching(&mut eng, "GND", 8.0, 0.6, 0.3).unwrap();
    assert!(rep.summary.contains("vias"));

    let search = execute_unified_search(&mut eng, "U1", "parts");
    assert_eq!(search["parts"].as_array().unwrap().len(), 1);

    // 6. Native `.bircad` single-file project round-trip
    let tmp_bircad = std::env::temp_dir().join("biruni_test_roundtrip.bircad");
    let saved_path = eng.save_as_bircad(&tmp_bircad).expect("saves .bircad project");
    let reopened = Engine::open(&saved_path).expect("reopens .bircad project");
    assert_eq!(reopened.display_filename(), "biruni_test_roundtrip.bircad");
    assert_eq!(reopened.schematic.symbols.len(), eng.schematic.symbols.len());
    assert_eq!(reopened.pcb.footprints.len(), eng.pcb.footprints.len());
    let _ = std::fs::remove_file(&saved_path);

    assert!(eng.undo().is_some());
}
