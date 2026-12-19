use crate::drc::CheckViolation;
use crate::rules::Severity;
use biruni_engine::command::Command;
use biruni_engine::sch::Schematic;
use biruni_engine::sym::PinElectricalType;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ErcReport {
    pub violations: Vec<CheckViolation>,
}

impl ErcReport {
    pub fn error_count(&self) -> usize {
        self.violations
            .iter()
            .filter(|v| v.severity == Severity::Error)
            .count()
    }

    pub fn warning_count(&self) -> usize {
        self.violations
            .iter()
            .filter(|v| v.severity == Severity::Warning)
            .count()
    }

    pub fn format_kicad_text(&self, title: &str) -> String {
        let mut out = format!("** ERC report for {} **\n", title);
        out.push_str(&format!("** Found {} ERC messages **\n", self.violations.len()));
        for v in &self.violations {
            out.push_str(&format!(
                "[{}]: {} ({})\n    @ ({:.3} mm, {:.3} mm)\n",
                v.rule,
                v.message,
                v.severity.as_str(),
                v.at.x,
                v.at.y
            ));
        }
        out.push_str("\n** End of Report **\n");
        out
    }

    pub fn to_kicad_json(&self, source: &str) -> serde_json::Value {
        serde_json::json!({
            "$schema": "https://schemas.kicad.org/erc.v1.json",
            "source": source,
            "kicad_version": "10.0.0-biruni",
            "violations": self.violations,
        })
    }
}

pub fn run_erc(sch: &Schematic) -> ErcReport {
    let mut violations = Vec::new();
    let mut seq = 1usize;

    // 1. Check unannotated or duplicate reference designators & missing footprints
    let mut seen_refs: BTreeMap<(String, u32), String> = BTreeMap::new();
    for sym in sch.all_component_symbols() {
        let r = sym.reference();
        if r.contains('?') {
            violations.push(CheckViolation {
                id: format!("ERC-{:04}", seq),
                domain: "ERC".into(),
                rule: "unannotated".into(),
                severity: Severity::Error,
                message: format!("Symbol '{}' ({}) is not annotated", r, sym.value()),
                measured: None,
                required: Some("Numbered reference".into()),
                at: sym.at,
                layer: None,
                items: vec![sym.uuid.clone()],
                suggested_fix: Some(Command::SchAnnotate),
            });
            seq += 1;
        } else if seen_refs
            .insert((r.to_string(), sym.unit), sym.uuid.clone())
            .is_some()
        {
            violations.push(CheckViolation {
                id: format!("ERC-{:04}", seq),
                domain: "ERC".into(),
                rule: "duplicate_reference".into(),
                severity: Severity::Error,
                message: format!("Duplicate symbol reference '{}' (unit {})", r, sym.unit),
                measured: None,
                required: None,
                at: sym.at,
                layer: None,
                items: vec![sym.uuid.clone()],
                suggested_fix: None,
            });
            seq += 1;
        }

        if sym.on_board && !sym.dnp && sym.footprint().trim().is_empty() {
            violations.push(CheckViolation {
                id: format!("ERC-{:04}", seq),
                domain: "ERC".into(),
                rule: "missing_footprint".into(),
                severity: Severity::Warning,
                message: format!("Component '{}' ({}) has no PCB footprint assigned", r, sym.value()),
                measured: None,
                required: Some("Library:Footprint".into()),
                at: sym.at,
                layer: None,
                items: vec![r.to_string()],
                suggested_fix: None,
            });
            seq += 1;
        }
    }

    // 2. Electrical pin matrix & unconnected pin checks
    let nets = sch.extract_netlist();
    let mut local_power_rails: BTreeSet<String> = BTreeSet::new();
    let mut global_power_rails: BTreeSet<String> = BTreeSet::new();

    for sym in &sch.symbols {
        if sym.reference().starts_with("#PWR") {
            if sym.local_power {
                local_power_rails.insert(sym.value().to_string());
            } else {
                global_power_rails.insert(sym.value().to_string());
            }
        }
    }

    // KiCad 10 Local vs Global Power Rail Ambiguity Check
    for rail in local_power_rails.intersection(&global_power_rails) {
        violations.push(CheckViolation {
            id: format!("ERC-{:04}", seq),
            domain: "ERC".into(),
            rule: "local_global_power_shadow".into(),
            severity: Severity::Warning,
            message: format!(
                "Power rail '{}' is used as both a KiCad 10 Local Power symbol and a Global Power symbol on the same sheet",
                rail
            ),
            measured: None,
            required: None,
            at: biruni_engine::V2::ZERO,
            layer: None,
            items: vec![rail.clone()],
            suggested_fix: None,
        });
        seq += 1;
    }

    for net in &nets {
        if net.name.starts_with("unconnected-") && net.pins.len() == 1 {
            let p = &net.pins[0];
            let has_nc = sch
                .no_connects
                .iter()
                .any(|nc| nc.at.dist(p.pos) <= 0.15)
                || p.elec_type == PinElectricalType::NoConnect;
            if !has_nc {
                violations.push(CheckViolation {
                    id: format!("ERC-{:04}", seq),
                    domain: "ERC".into(),
                    rule: "pin_not_connected".into(),
                    severity: Severity::Warning,
                    message: format!(
                        "Pin {}:{} ({}) is unconnected and has no No-Connect flag",
                        p.reference, p.pin_number, p.pin_name
                    ),
                    measured: None,
                    required: Some("Wire or No-Connect (Q)".into()),
                    at: p.pos,
                    layer: None,
                    items: vec![p.reference.clone()],
                    suggested_fix: Some(Command::SchAddNoConnect { at: p.pos }),
                });
                seq += 1;
            }
            continue;
        }

        // Check Output-to-Output or PowerOut-to-PowerOut conflicts on multi-pin nets
        let outputs: Vec<_> = net
            .pins
            .iter()
            .filter(|p| p.elec_type == PinElectricalType::Output)
            .collect();
        if outputs.len() >= 2 {
            violations.push(CheckViolation {
                id: format!("ERC-{:04}", seq),
                domain: "ERC".into(),
                rule: "pin_to_pin_conflict".into(),
                severity: Severity::Error,
                message: format!(
                    "Two output pins shorted together on net '{}': {}:{} and {}:{}",
                    net.name,
                    outputs[0].reference,
                    outputs[0].pin_number,
                    outputs[1].reference,
                    outputs[1].pin_number
                ),
                measured: None,
                required: None,
                at: outputs[0].pos,
                layer: None,
                items: vec![outputs[0].reference.clone(), outputs[1].reference.clone()],
                suggested_fix: None,
            });
            seq += 1;
        }

        let pwr_outs: Vec<_> = net
            .pins
            .iter()
            .filter(|p| p.elec_type == PinElectricalType::PowerOut)
            .collect();
        if pwr_outs.len() >= 2 {
            violations.push(CheckViolation {
                id: format!("ERC-{:04}", seq),
                domain: "ERC".into(),
                rule: "power_pin_conflict".into(),
                severity: Severity::Error,
                message: format!(
                    "Multiple Power Output pins driving net '{}': {}:{} and {}:{}",
                    net.name,
                    pwr_outs[0].reference,
                    pwr_outs[0].pin_number,
                    pwr_outs[1].reference,
                    pwr_outs[1].pin_number
                ),
                measured: None,
                required: None,
                at: pwr_outs[0].pos,
                layer: None,
                items: vec![pwr_outs[0].reference.clone(), pwr_outs[1].reference.clone()],
                suggested_fix: None,
            });
            seq += 1;
        }
    }

    // 3. Hierarchical sheet pin <-> sub-sheet hierarchical label consistency
    for sh in &sch.sheets {
        if let Some(sub) = &sh.sub_sheet {
            for pin in &sh.pins {
                let exists = sub.labels.iter().any(|l| {
                    l.kind == biruni_engine::sch::LabelKind::Hierarchical && l.text == pin.name
                });
                if !exists {
                    violations.push(CheckViolation {
                        id: format!("ERC-{:04}", seq),
                        domain: "ERC".into(),
                        rule: "hier_label_mismatch".into(),
                        severity: Severity::Warning,
                        message: format!(
                            "Sheet '{}' pin '{}' has no matching hierarchical label in '{}'",
                            sh.name, pin.name, sh.file
                        ),
                        measured: None,
                        required: None,
                        at: pin.at,
                        layer: None,
                        items: vec![sh.name.clone(), pin.name.clone()],
                        suggested_fix: None,
                    });
                    seq += 1;
                }
            }
        }
    }

    ErcReport { violations }
}
