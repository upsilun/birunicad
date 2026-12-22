use crate::rules::{ConstraintKind, RuleSet, Severity, wildcard_match};
use biruni_engine::command::Command;
use biruni_engine::geom::{V2, point_in_polygon, point_to_segment_dist, segment_to_segment_dist};
use biruni_engine::pcb::{PadKind, PadShape, PcbBoard};
use biruni_engine::project::KiCadProject;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckViolation {
    pub id: String,
    pub domain: String, // "DRC" or "ERC"
    pub rule: String,
    pub severity: Severity,
    pub message: String,
    pub measured: Option<String>,
    pub required: Option<String>,
    pub at: V2,
    pub layer: Option<String>,
    pub items: Vec<String>,
    pub suggested_fix: Option<Command>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DrcReport {
    pub violations: Vec<CheckViolation>,
    pub unconnected_count: usize,
    pub unconnected_items: Vec<CheckViolation>,
}

impl DrcReport {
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

    pub fn format_kicad_text(&self, board_title: &str) -> String {
        let mut out = format!("** Drc report for {} **\n", board_title);
        out.push_str(&format!("** Found {} DRC violations **\n", self.violations.len()));
        for v in &self.violations {
            out.push_str(&format!(
                "[{}]: {} ({})\n    @ ({:.3} mm, {:.3} mm){}\n",
                v.rule,
                v.message,
                v.severity.as_str(),
                v.at.x,
                v.at.y,
                v.measured
                    .as_ref()
                    .zip(v.required.as_ref())
                    .map(|(m, r)| format!(" [measured {}, required {}]", m, r))
                    .unwrap_or_default()
            ));
        }
        out.push_str(&format!(
            "\n** Found {} unconnected pads **\n",
            self.unconnected_count
        ));
        for u in &self.unconnected_items {
            out.push_str(&format!(
                "[unconnected_items]: {}\n    @ ({:.3} mm, {:.3} mm)\n",
                u.message, u.at.x, u.at.y
            ));
        }
        out.push_str("\n** End of Report **\n");
        out
    }

    pub fn to_kicad_json(&self, source: &str) -> serde_json::Value {
        serde_json::json!({
            "$schema": "https://schemas.kicad.org/drc.v1.json",
            "source": source,
            "kicad_version": "10.0.0-biruni",
            "coordinate_units": "mm",
            "violations": self.violations,
            "unconnected_items": self.unconnected_items,
        })
    }
}

pub fn run_drc(pcb: &PcbBoard, project: &KiCadProject, rules: &RuleSet) -> DrcReport {
    let mut violations = Vec::new();
    let mut seq = 1usize;

    // 1. Track width & zero-length checks
    for t in &pcb.tracks {
        let net_name = pcb.net_name(t.net_id);
        let min_w = rules.min_track_width_mm;
        if t.width + 1e-6 < min_w {
            violations.push(CheckViolation {
                id: format!("DRC-{:04}", seq),
                domain: "DRC".into(),
                rule: "track_width".into(),
                severity: Severity::Error,
                message: format!("Track on {} (net '{}') is narrower than minimum", t.layer, net_name),
                measured: Some(format!("{:.3} mm", t.width)),
                required: Some(format!("{:.3} mm", min_w)),
                at: (t.start + t.end) * 0.5,
                layer: Some(t.layer.clone()),
                items: vec![t.uuid.clone()],
                suggested_fix: Some(Command::PcbDeleteItem { uuid: t.uuid.clone() }),
            });
            seq += 1;
        }
    }

    // 2. Via drill & annular ring checks
    for v in &pcb.vias {
        if v.drill + 1e-6 < rules.min_via_drill_mm {
            violations.push(CheckViolation {
                id: format!("DRC-{:04}", seq),
                domain: "DRC".into(),
                rule: "drill_out_of_range".into(),
                severity: Severity::Error,
                message: "Via drill hole smaller than manufacturing limit".into(),
                measured: Some(format!("{:.3} mm", v.drill)),
                required: Some(format!("{:.3} mm", rules.min_via_drill_mm)),
                at: v.at,
                layer: Some(v.layers.0.clone()),
                items: vec![v.uuid.clone()],
                suggested_fix: None,
            });
            seq += 1;
        }
        let annular = (v.size - v.drill) * 0.5;
        if annular + 1e-6 < rules.min_annular_width_mm {
            violations.push(CheckViolation {
                id: format!("DRC-{:04}", seq),
                domain: "DRC".into(),
                rule: "annular_width".into(),
                severity: Severity::Error,
                message: "Via annular copper ring below minimum".into(),
                measured: Some(format!("{:.3} mm", annular)),
                required: Some(format!("{:.3} mm", rules.min_annular_width_mm)),
                at: v.at,
                layer: Some(v.layers.0.clone()),
                items: vec![v.uuid.clone()],
                suggested_fix: None,
            });
            seq += 1;
        }
    }

    // 3. Track-to-Track clearance on shared copper layers across different nets
    for i in 0..pcb.tracks.len() {
        let a = &pcb.tracks[i];
        let a_min_x = a.start.x.min(a.end.x) - a.width - 1.5;
        let a_max_x = a.start.x.max(a.end.x) + a.width + 1.5;
        let a_min_y = a.start.y.min(a.end.y) - a.width - 1.5;
        let a_max_y = a.start.y.max(a.end.y) + a.width + 1.5;

        for j in (i + 1)..pcb.tracks.len() {
            let b = &pcb.tracks[j];
            if a.layer != b.layer || a.net_id == b.net_id || a.net_id == 0 || b.net_id == 0 {
                continue;
            }
            if b.start.x.max(b.end.x) < a_min_x
                || b.start.x.min(b.end.x) > a_max_x
                || b.start.y.max(b.end.y) < a_min_y
                || b.start.y.min(b.end.y) > a_max_y
            {
                continue;
            }
            let center_dist = segment_to_segment_dist(a.start, a.end, b.start, b.end);
            let edge_clearance = center_dist - 0.5 * (a.width + b.width);
            let net_a = pcb.net_name(a.net_id);
            let net_b = pcb.net_name(b.net_id);
            let req = rules.required_clearance(&a.layer, net_a, net_b);
            if edge_clearance + 1e-4 < req {
                let is_short = edge_clearance <= 0.0;
                violations.push(CheckViolation {
                    id: format!("DRC-{:04}", seq),
                    domain: "DRC".into(),
                    rule: if is_short { "shorting_items" } else { "clearance" }.into(),
                    severity: Severity::Error,
                    message: format!(
                        "{} between track '{}' and track '{}' on {}",
                        if is_short { "Copper short" } else { "Clearance violation" },
                        net_a,
                        net_b,
                        a.layer
                    ),
                    measured: Some(format!("{:.3} mm", edge_clearance.max(0.0))),
                    required: Some(format!("{:.3} mm", req)),
                    at: (a.start + b.start) * 0.5,
                    layer: Some(a.layer.clone()),
                    items: vec![a.uuid.clone(), b.uuid.clone()],
                    suggested_fix: Some(Command::PcbDeleteItem { uuid: b.uuid.clone() }),
                });
                seq += 1;
            }
        }
    }

    // 4. Pad-to-Track clearance & thru-hole pad sanity
    for fp in &pcb.footprints {
        if fp.dnp {
            continue;
        }
        for pad in &fp.pads {
            let ppos = fp.pad_board_pos(pad);
            if pad.kind == PadKind::ThruHole && pad.drill.unwrap_or(0.0) <= 0.0 {
                violations.push(CheckViolation {
                    id: format!("DRC-{:04}", seq),
                    domain: "DRC".into(),
                    rule: "through_hole_pad_without_hole".into(),
                    severity: Severity::Error,
                    message: format!("Through-hole pad {}:{} has zero drill diameter", fp.reference, pad.number),
                    measured: Some("0.000 mm".into()),
                    required: Some("> 0.150 mm".into()),
                    at: ppos,
                    layer: Some(fp.layer.clone()),
                    items: vec![fp.reference.clone()],
                    suggested_fix: None,
                });
                seq += 1;
            }

            if pad.net_id == 0 {
                continue;
            }
            let pad_polys = if pad.shape == PadShape::Circle {
                Vec::new()
            } else {
                fp.pad_world_polygons(pad, 0.0)
            };
            let pad_radius = pad.size.x.max(pad.size.y) * 0.5;
            for t in &pcb.tracks {
                if t.net_id == 0 || t.net_id == pad.net_id {
                    continue;
                }
                if !pad.matches_copper_layer(&t.layer, fp.is_back()) {
                    continue;
                }
                if (t.start.x.min(t.end.x) - ppos.x) > 3.5
                    || (ppos.x - t.start.x.max(t.end.x)) > 3.5
                    || (t.start.y.min(t.end.y) - ppos.y) > 3.5
                    || (ppos.y - t.start.y.max(t.end.y)) > 3.5
                {
                    continue;
                }
                let d = if pad.shape == PadShape::Circle || pad_polys.is_empty() {
                    point_to_segment_dist(ppos, t.start, t.end) - pad_radius - 0.5 * t.width
                } else {
                    let mut min_poly_d = f64::INFINITY;
                    for poly in &pad_polys {
                        if poly.len() >= 3 && (point_in_polygon(t.start, poly) || point_in_polygon(t.end, poly)) {
                            min_poly_d = -0.5 * t.width;
                            break;
                        }
                        for k in 0..poly.len() {
                            let e0 = poly[k];
                            let e1 = poly[(k + 1) % poly.len()];
                            let ed = segment_to_segment_dist(e0, e1, t.start, t.end) - 0.5 * t.width;
                            if ed < min_poly_d {
                                min_poly_d = ed;
                            }
                        }
                    }
                    min_poly_d
                };
                let req = rules.required_clearance(&t.layer, &pad.net_name, pcb.net_name(t.net_id));
                if d + 1e-3 < req {
                    violations.push(CheckViolation {
                        id: format!("DRC-{:04}", seq),
                        domain: "DRC".into(),
                        rule: "clearance".into(),
                        severity: Severity::Error,
                        message: format!(
                            "Pad {}:{} ('{}') too close to track ('{}') on {}",
                            fp.reference,
                            pad.number,
                            pad.net_name,
                            pcb.net_name(t.net_id),
                            t.layer
                        ),
                        measured: Some(format!("{:.3} mm", d.max(0.0))),
                        required: Some(format!("{:.3} mm", req)),
                        at: ppos,
                        layer: Some(t.layer.clone()),
                        items: vec![fp.reference.clone(), t.uuid.clone()],
                        suggested_fix: Some(Command::PcbDeleteItem { uuid: t.uuid.clone() }),
                    });
                    seq += 1;
                }
            }
        }
    }

    // 5. Duplicate references & courtyard overlaps
    let mut ref_seen: BTreeMap<&str, V2> = BTreeMap::new();
    for fp in &pcb.footprints {
        if !fp.reference.is_empty() && fp.reference != "REF**" && !fp.reference.starts_with("LOGO") {
            if ref_seen.contains_key(fp.reference.as_str()) {
                violations.push(CheckViolation {
                    id: format!("DRC-{:04}", seq),
                    domain: "DRC".into(),
                    rule: "duplicate_footprints".into(),
                    severity: Severity::Warning,
                    message: format!("Duplicate footprint reference '{}'", fp.reference),
                    measured: None,
                    required: None,
                    at: fp.at,
                    layer: Some(fp.layer.clone()),
                    items: vec![fp.reference.clone()],
                    suggested_fix: None,
                });
                seq += 1;
            } else {
                ref_seen.insert(&fp.reference, fp.at);
            }
        }
    }

    for i in 0..pcb.footprints.len() {
        let fa = &pcb.footprints[i];
        let Some(ca) = fa.courtyard_bbox() else { continue };
        // Skip hollow socket frames (e.g. ZIF-40 sockets hosting internal decoupling capacitors)
        if ca.width() * ca.height() > 600.0 {
            continue;
        }
        for j in (i + 1)..pcb.footprints.len() {
            let fb = &pcb.footprints[j];
            if fa.layer != fb.layer || fa.dnp || fb.dnp {
                continue;
            }
            let Some(cb) = fb.courtyard_bbox() else { continue };
            if cb.width() * cb.height() > 600.0 {
                continue;
            }
            let shrunk = cb.expand(-0.05);
            if ca.intersects(&shrunk) {
                violations.push(CheckViolation {
                    id: format!("DRC-{:04}", seq),
                    domain: "DRC".into(),
                    rule: "courtyards_overlap".into(),
                    severity: Severity::Error,
                    message: format!(
                        "Courtyards overlap between {} and {} on {}",
                        fa.reference, fb.reference, fa.layer
                    ),
                    measured: None,
                    required: None,
                    at: (fa.at + fb.at) * 0.5,
                    layer: Some(fa.layer.clone()),
                    items: vec![fa.reference.clone(), fb.reference.clone()],
                    suggested_fix: None,
                });
                seq += 1;
            }
        }
    }

    // 6. KiCad 10 Time-Domain Delay & Length Tuning Profile Rules
    for profile in &project.tuning_profiles {
        if profile.net_filter.is_empty() {
            continue;
        }
        let mut group_delays: Vec<(String, f64, V2)> = Vec::new();
        for net in &pcb.nets {
            if net.id == 0 || !wildcard_match(&profile.net_filter, &net.name) {
                continue;
            }
            let (len_mm, delay_ps) = pcb.net_length_and_delay(net.id);
            if len_mm <= 0.01 {
                continue;
            }
            let sample_pos = pcb
                .tracks
                .iter()
                .find(|t| t.net_id == net.id)
                .map(|t| t.start)
                .unwrap_or(V2::ZERO);
            group_delays.push((net.name.clone(), delay_ps, sample_pos));

            if profile.use_time_domain {
                if (delay_ps - profile.target_delay_ps).abs() > profile.tolerance_ps {
                    violations.push(CheckViolation {
                        id: format!("DRC-{:04}", seq),
                        domain: "DRC".into(),
                        rule: "delay_out_of_range".into(),
                        severity: Severity::Warning,
                        message: format!(
                            "Net '{}' propagation delay outside KiCad 10 tuning profile '{}'",
                            net.name, profile.name
                        ),
                        measured: Some(format!("{:.2} ps ({:.2} mm)", delay_ps, len_mm)),
                        required: Some(format!(
                            "{:.2} ± {:.2} ps",
                            profile.target_delay_ps, profile.tolerance_ps
                        )),
                        at: sample_pos,
                        layer: None,
                        items: vec![net.name.clone()],
                        suggested_fix: None,
                    });
                    seq += 1;
                }
            } else if (len_mm - profile.target_length_mm).abs() > profile.tolerance_mm {
                violations.push(CheckViolation {
                    id: format!("DRC-{:04}", seq),
                    domain: "DRC".into(),
                    rule: "length_out_of_range".into(),
                    severity: Severity::Warning,
                    message: format!(
                        "Net '{}' length outside tuning profile '{}'",
                        net.name, profile.name
                    ),
                    measured: Some(format!("{:.3} mm", len_mm)),
                    required: Some(format!(
                        "{:.3} ± {:.3} mm",
                        profile.target_length_mm, profile.tolerance_mm
                    )),
                    at: sample_pos,
                    layer: None,
                    items: vec![net.name.clone()],
                    suggested_fix: None,
                });
                seq += 1;
            }
        }
        if group_delays.len() >= 2 {
            let min_d = group_delays.iter().map(|d| d.1).fold(f64::INFINITY, f64::min);
            let max_d = group_delays.iter().map(|d| d.1).fold(0.0_f64, f64::max);
            if max_d - min_d > profile.max_skew_ps {
                violations.push(CheckViolation {
                    id: format!("DRC-{:04}", seq),
                    domain: "DRC".into(),
                    rule: "skew_out_of_range".into(),
                    severity: Severity::Warning,
                    message: format!(
                        "Time-domain skew across '{}' exceeds limit",
                        profile.name
                    ),
                    measured: Some(format!("{:.2} ps", max_d - min_d)),
                    required: Some(format!("<= {:.2} ps", profile.max_skew_ps)),
                    at: group_delays[0].2,
                    layer: None,
                    items: group_delays.iter().map(|g| g.0.clone()).collect(),
                    suggested_fix: None,
                });
                seq += 1;
            }
        }
    }

    // Also evaluate custom Graphical Rules for DelayRangePs / LengthRangeMm
    for gr in &rules.graphical_rules {
        if !gr.enabled || gr.severity == Severity::Ignore {
            continue;
        }
        if matches!(gr.kind, ConstraintKind::DelayRangePs | ConstraintKind::LengthRangeMm) {
            for net in &pcb.nets {
                if net.id == 0 || !gr.matches_net(&net.name) {
                    continue;
                }
                let (len_mm, delay_ps) = pcb.net_length_and_delay(net.id);
                if len_mm <= 0.01 {
                    continue;
                }
                let val = if gr.kind == ConstraintKind::DelayRangePs { delay_ps } else { len_mm };
                let unit = if gr.kind == ConstraintKind::DelayRangePs { "ps" } else { "mm" };
                let too_low = gr.min_val.is_some_and(|m| val < m);
                let too_high = gr.max_val.is_some_and(|m| val > m);
                if too_low || too_high {
                    violations.push(CheckViolation {
                        id: format!("DRC-{:04}", seq),
                        domain: "DRC".into(),
                        rule: gr.name.clone(),
                        severity: gr.severity,
                        message: format!("Custom rule '{}' failed on net '{}'", gr.name, net.name),
                        measured: Some(format!("{:.2} {}", val, unit)),
                        required: Some(format!("{:?}..{:?} {}", gr.min_val, gr.max_val, unit)),
                        at: V2::ZERO,
                        layer: gr.layer_filter.clone(),
                        items: vec![net.name.clone()],
                        suggested_fix: None,
                    });
                    seq += 1;
                }
            }
        }
    }

    // 7. Unconnected ratsnest items
    let airwires = pcb.compute_ratsnest();
    let mut unconnected_items = Vec::new();
    for (idx, aw) in airwires.iter().enumerate() {
        unconnected_items.push(CheckViolation {
            id: format!("UNCONN-{:04}", idx + 1),
            domain: "DRC".into(),
            rule: "unconnected_items".into(),
            severity: Severity::Error,
            message: format!(
                "Unrouted connection on net '{}' between ({:.2}, {:.2}) and ({:.2}, {:.2})",
                aw.net_name, aw.from.x, aw.from.y, aw.to.x, aw.to.y
            ),
            measured: Some(format!("{:.2} mm gap", aw.from.dist(aw.to))),
            required: Some("Connected copper".into()),
            at: (aw.from + aw.to) * 0.5,
            layer: None,
            items: vec![aw.net_name.clone()],
            suggested_fix: None,
        });
    }

    DrcReport {
        violations,
        unconnected_count: unconnected_items.len(),
        unconnected_items,
    }
}
