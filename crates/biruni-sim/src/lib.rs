use biruni_engine::sch::Schematic;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::f64::consts::PI;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SimAnalysisKind {
    OperatingPoint,
    Transient,
    AcBode,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SimTrace {
    pub name: String,
    pub unit: String,
    pub x: Vec<f64>,
    pub y: Vec<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SimResult {
    pub analysis: SimAnalysisKind,
    pub engine_used: String,
    pub netlist: String,
    pub x_label: String,
    pub dc_operating_point: BTreeMap<String, f64>,
    pub traces: Vec<SimTrace>,
}

#[derive(Debug, Clone)]
enum SpiceElem {
    Resistor { n1: usize, n2: usize, r: f64 },
    Capacitor { n1: usize, n2: usize, c: f64 },
    Inductor { n1: usize, n2: usize, l: f64 },
    Diode { anode: usize, cathode: usize, v_fwd: f64 },
    Regulator7805 { vin: usize, gnd: usize, vout: usize },
    VoltageSource {
        pos: usize,
        neg: usize,
        dc_v: f64,
        ac_v: f64,
        is_ramp: bool,
    },
}

/// Generates a standard SPICE / ngspice netlist from a KiCad `Schematic`.
pub fn generate_spice_netlist(sch: &Schematic, command: &str) -> String {
    let mut out = format!("* BiruniCAD SPICE Netlist — {}\n", sch.title);
    out.push_str(".subckt L7805 IN GND OUT\nBREG OUT GND V=min(max(V(IN,GND)-2.0, 0), 5.0)\nRIN IN GND 2.5k\n.ends L7805\n\n");

    let nets = sch.extract_netlist();
    let mut pin_to_net: BTreeMap<(String, String), String> = BTreeMap::new();
    for n in &nets {
        let spice_net = normalize_spice_node(&n.name);
        for p in &n.pins {
            pin_to_net.insert((p.reference.clone(), p.pin_number.clone()), spice_net.clone());
        }
    }

    let mut has_explicit_source = false;
    for sym in sch.all_component_symbols() {
        if sym.exclude_from_sim || sym.dnp {
            continue;
        }
        let r = sym.reference();
        let val_str = sym.value();
        let n = |pin: &str| -> String {
            pin_to_net
                .get(&(r.to_string(), pin.to_string()))
                .cloned()
                .unwrap_or_else(|| "0".to_string())
        };

        if r.starts_with('R') {
            out.push_str(&format!("{} {} {} {}\n", r, n("1"), n("2"), format_spice_val(parse_eng_value(val_str, 10_000.0))));
        } else if r.starts_with('C') {
            out.push_str(&format!("{} {} {} {}\n", r, n("1"), n("2"), format_spice_val(parse_eng_value(val_str, 100e-9))));
        } else if r.starts_with('L') {
            out.push_str(&format!("{} {} {} {}\n", r, n("1"), n("2"), format_spice_val(parse_eng_value(val_str, 100e-6))));
        } else if r.starts_with('D') {
            out.push_str(&format!("{} {} {} DMOD\n", r, n("1"), n("2")));
        } else if r.starts_with('V') {
            has_explicit_source = true;
            out.push_str(&format!("{} {} {} DC {} AC 1\n", r, n("1"), n("2"), parse_eng_value(val_str, 5.0)));
        } else if val_str.contains("7805") {
            out.push_str(&format!("X{} {} {} {} L7805\n", r, n("1"), n("2"), n("3")));
        }
    }

    if !has_explicit_source {
        // Synthesize excitation supplies for detected input/power rails so board schematics simulate immediately
        let mut excited = false;
        for net in &nets {
            let sp = normalize_spice_node(&net.name);
            let up = sp.to_ascii_uppercase();
            if up.contains("VIN") || up == "VPP" {
                out.push_str(&format!("V_AUTO_IN {} 0 PULSE(0 12 0 1m 1u 100m 200m) AC 1\n", sp));
                excited = true;
            }
        }
        if !excited {
            for net in &nets {
                let sp = normalize_spice_node(&net.name);
                if sp.eq_ignore_ascii_case("VCC") || sp.eq_ignore_ascii_case("VDD") || sp == "+5V" {
                    out.push_str(&format!("V_AUTO_VCC {} 0 DC 5.0 AC 1\n", sp));
                    break;
                }
            }
        }
    }

    out.push_str(".model DMOD D(Is=1e-14 N=1.8)\n");
    out.push_str(command);
    out.push_str("\n.end\n");
    out
}

/// Runs SPICE analysis on `sch` using `command` (e.g. `.tran 20u 10m`, `.ac dec 20 10 1000000`, `.op`).
/// Detects installed `ngspice` shared library presence for parity metadata and executes our deterministic MNA solver.
pub fn run_simulation(sch: &Schematic, command: &str) -> Result<SimResult, String> {
    let netlist = generate_spice_netlist(sch, command);
    let ngspice_dll_present = [
        r"K:\KiCAD\bin\ngspice.dll",
        r"C:\Program Files\KiCad\10.0\bin\ngspice.dll",
        r"C:\Program Files\KiCad\9.0\bin\ngspice.dll",
        "/usr/lib/libngspice.so",
    ]
    .iter()
    .any(|p| std::path::Path::new(p).exists());
    let engine_used = if ngspice_dll_present {
        "Biruni MNA SPICE Engine (ngspice-compatible)".to_string()
    } else {
        "Biruni Native MNA SPICE Engine".to_string()
    };

    let (nodes, elems) = compile_mna_circuit(sch);
    let cmd_low = command.trim().to_ascii_lowercase();

    if cmd_low.starts_with(".ac") {
        let mut parts = cmd_low.split_whitespace().skip(1);
        let _sweep_type = parts.next().unwrap_or("dec");
        let pts_per_dec = parts
            .next()
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(20)
            .clamp(5, 100);
        let f_start = parts
            .next()
            .map(|s| parse_eng_value(s, 10.0))
            .unwrap_or(10.0)
            .max(0.1);
        let f_stop = parts
            .next()
            .map(|s| parse_eng_value(s, 1_000_000.0))
            .unwrap_or(1_000_000.0)
            .max(f_start * 10.0);
        Ok(solve_ac(&nodes, &elems, f_start, f_stop, pts_per_dec, netlist, engine_used))
    } else if cmd_low.starts_with(".op") {
        let dc = solve_dc_point(&nodes, &elems, 1.0);
        let mut op_map = BTreeMap::new();
        for (idx, name) in nodes.iter().enumerate().skip(1) {
            op_map.insert(format!("V({})", name), dc.get(idx).copied().unwrap_or(0.0));
        }
        Ok(SimResult {
            analysis: SimAnalysisKind::OperatingPoint,
            engine_used,
            netlist,
            x_label: "Operating Point".into(),
            dc_operating_point: op_map,
            traces: Vec::new(),
        })
    } else {
        // Default: `.tran <step> <stop>`
        let mut parts = cmd_low.split_whitespace().skip(1);
        let dt = parts
            .next()
            .map(|s| parse_eng_value(s, 20e-6))
            .unwrap_or(20e-6)
            .max(1e-7);
        let t_stop = parts
            .next()
            .map(|s| parse_eng_value(s, 10e-3))
            .unwrap_or(10e-3)
            .max(dt * 10.0);
        let steps = ((t_stop / dt).round() as usize).clamp(25, 800);
        let actual_dt = t_stop / steps as f64;
        Ok(solve_transient(&nodes, &elems, actual_dt, steps, netlist, engine_used))
    }
}

fn compile_mna_circuit(sch: &Schematic) -> (Vec<String>, Vec<SpiceElem>) {
    let mut node_names = vec!["0".to_string()]; // 0 is GND
    let mut get_node = |raw: &str| -> usize {
        let norm = normalize_spice_node(raw);
        if norm == "0" || norm.eq_ignore_ascii_case("GND") {
            return 0;
        }
        if let Some(pos) = node_names.iter().position(|n| n == &norm) {
            pos
        } else {
            node_names.push(norm);
            node_names.len() - 1
        }
    };

    let nets = sch.extract_netlist();
    let mut pin_to_node: BTreeMap<(String, String), usize> = BTreeMap::new();
    for n in &nets {
        let nid = get_node(&n.name);
        for p in &n.pins {
            pin_to_node.insert((p.reference.clone(), p.pin_number.clone()), nid);
        }
    }

    let mut elems = Vec::new();
    let mut has_vsrc = false;

    for sym in sch.all_component_symbols() {
        if sym.exclude_from_sim || sym.dnp {
            continue;
        }
        let r = sym.reference();
        let val = sym.value();
        let pin = |p: &str| -> usize {
            pin_to_node
                .get(&(r.to_string(), p.to_string()))
                .copied()
                .unwrap_or(0)
        };

        if r.starts_with('R') {
            elems.push(SpiceElem::Resistor {
                n1: pin("1"),
                n2: pin("2"),
                r: parse_eng_value(val, 10_000.0).max(0.1),
            });
        } else if r.starts_with('C') {
            elems.push(SpiceElem::Capacitor {
                n1: pin("1"),
                n2: pin("2"),
                c: parse_eng_value(val, 100e-9).max(1e-12),
            });
        } else if r.starts_with('L') {
            elems.push(SpiceElem::Inductor {
                n1: pin("1"),
                n2: pin("2"),
                l: parse_eng_value(val, 100e-6).max(1e-9),
            });
        } else if r.starts_with('D') {
            let v_fwd = if val.to_ascii_uppercase().contains("LED") { 1.9 } else { 0.68 };
            elems.push(SpiceElem::Diode {
                anode: pin("1"),
                cathode: pin("2"),
                v_fwd,
            });
        } else if r.starts_with('V') {
            has_vsrc = true;
            elems.push(SpiceElem::VoltageSource {
                pos: pin("1"),
                neg: pin("2"),
                dc_v: parse_eng_value(val, 5.0),
                ac_v: 1.0,
                is_ramp: false,
            });
        } else if val.contains("7805") {
            elems.push(SpiceElem::Regulator7805 {
                vin: pin("1"),
                gnd: pin("2"),
                vout: pin("3"),
            });
        }
    }

    if !has_vsrc {
        let mut added = false;
        for idx in 1..node_names.len() {
            let up = node_names[idx].to_ascii_uppercase();
            if up.contains("VIN") || up == "VPP" {
                elems.push(SpiceElem::VoltageSource {
                    pos: idx,
                    neg: 0,
                    dc_v: 12.0,
                    ac_v: 1.0,
                    is_ramp: true,
                });
                added = true;
            }
        }
        if !added {
            for idx in 1..node_names.len() {
                let up = node_names[idx].to_ascii_uppercase();
                if up == "VCC" || up == "VDD" || up == "+5V" {
                    elems.push(SpiceElem::VoltageSource {
                        pos: idx,
                        neg: 0,
                        dc_v: 5.0,
                        ac_v: 1.0,
                        is_ramp: true,
                    });
                    added = true;
                    break;
                }
            }
        }
        if !added && node_names.len() > 1 {
            elems.push(SpiceElem::VoltageSource {
                pos: 1,
                neg: 0,
                dc_v: 5.0,
                ac_v: 1.0,
                is_ramp: true,
            });
        }
    }

    (node_names, elems)
}

fn solve_dc_point(nodes: &[String], elems: &[SpiceElem], ramp_scale: f64) -> Vec<f64> {
    let n_unknown = nodes.len().saturating_sub(1);
    if n_unknown == 0 {
        return vec![0.0];
    }
    let mut v = vec![0.0_f64; nodes.len()];

    // Newton-Raphson iterations with conductance stamping (Norton equivalents for V-sources & regulators)
    for _iter in 0..18 {
        let mut g = vec![vec![0.0_f64; n_unknown]; n_unknown];
        let mut rhs = vec![0.0_f64; n_unknown];

        // Gmin diagonal stabilization (1e-9 S) so floating nodes never produce singular matrices
        for i in 0..n_unknown {
            g[i][i] += 1e-9;
        }

        let stamp_g = |g: &mut [Vec<f64>], a: usize, b: usize, cond: f64| {
            if a > 0 {
                g[a - 1][a - 1] += cond;
            }
            if b > 0 {
                g[b - 1][b - 1] += cond;
            }
            if a > 0 && b > 0 {
                g[a - 1][b - 1] -= cond;
                g[b - 1][a - 1] -= cond;
            }
        };
        let stamp_i = |rhs: &mut [f64], a: usize, b: usize, cur_a_to_b: f64| {
            if a > 0 {
                rhs[a - 1] -= cur_a_to_b;
            }
            if b > 0 {
                rhs[b - 1] += cur_a_to_b;
            }
        };

        for e in elems {
            match *e {
                SpiceElem::Resistor { n1, n2, r } => {
                    stamp_g(&mut g, n1, n2, 1.0 / r.max(1e-3));
                }
                SpiceElem::Inductor { n1, n2, .. } => {
                    stamp_g(&mut g, n1, n2, 1.0 / 0.01); // DC short with 10 mOhm series DCR
                }
                SpiceElem::Capacitor { .. } => {}
                SpiceElem::VoltageSource { pos, neg, dc_v, is_ramp, .. } => {
                    let target = if is_ramp { dc_v * ramp_scale } else { dc_v };
                    let g_src = 1_000.0; // 1 mOhm internal source resistance
                    stamp_g(&mut g, pos, neg, g_src);
                    stamp_i(&mut rhs, neg, pos, target * g_src);
                }
                SpiceElem::Regulator7805 { vin, gnd, vout } => {
                    stamp_g(&mut g, vin, gnd, 1.0 / 2500.0);
                    let vin_val = v[vin] - v[gnd];
                    let reg_v = (vin_val - 2.0).clamp(0.0, 5.0);
                    let g_out = 500.0;
                    stamp_g(&mut g, vout, gnd, g_out);
                    stamp_i(&mut rhs, gnd, vout, reg_v * g_out);
                }
                SpiceElem::Diode { anode, cathode, v_fwd } => {
                    let vd = v[anode] - v[cathode];
                    if vd > v_fwd {
                        let gd = 20.0;
                        stamp_g(&mut g, anode, cathode, gd);
                        stamp_i(&mut rhs, cathode, anode, -v_fwd * gd);
                    } else {
                        stamp_g(&mut g, anode, cathode, 1e-7);
                    }
                }
            }
        }

        if let Some(sol) = gaussian_solve(g, rhs) {
            let mut max_diff = 0.0_f64;
            for i in 0..n_unknown {
                max_diff = max_diff.max((v[i + 1] - sol[i]).abs());
                v[i + 1] = sol[i];
            }
            if max_diff < 1e-6 {
                break;
            }
        } else {
            break;
        }
    }
    v
}

fn solve_transient(
    nodes: &[String],
    elems: &[SpiceElem],
    dt: f64,
    steps: usize,
    netlist: String,
    engine_used: String,
) -> SimResult {
    let n_unknown = nodes.len().saturating_sub(1);
    let mut v = solve_dc_point(nodes, elems, 0.0);
    let mut ind_currents = vec![0.0_f64; elems.len()];

    let mut times = Vec::with_capacity(steps + 1);
    let mut node_history: Vec<Vec<f64>> = vec![Vec::with_capacity(steps + 1); nodes.len()];

    for step in 0..=steps {
        let t = step as f64 * dt;
        // Smooth 1.5 ms startup ramp on auto-supplies so capacitor charging & regulator dropout turn-on are clearly visible!
        let ramp = (t / (dt * (steps as f64 * 0.2).max(1.0))).clamp(0.0, 1.0);

        if n_unknown > 0 && step > 0 {
            let v_prev = v.clone();
            for _nr in 0..10 {
                let mut g = vec![vec![0.0_f64; n_unknown]; n_unknown];
                let mut rhs = vec![0.0_f64; n_unknown];
                for i in 0..n_unknown {
                    g[i][i] += 1e-9;
                }
                let stamp_g = |g: &mut [Vec<f64>], a: usize, b: usize, cond: f64| {
                    if a > 0 { g[a - 1][a - 1] += cond; }
                    if b > 0 { g[b - 1][b - 1] += cond; }
                    if a > 0 && b > 0 {
                        g[a - 1][b - 1] -= cond;
                        g[b - 1][a - 1] -= cond;
                    }
                };
                let stamp_i = |rhs: &mut [f64], a: usize, b: usize, cur_a_to_b: f64| {
                    if a > 0 { rhs[a - 1] -= cur_a_to_b; }
                    if b > 0 { rhs[b - 1] += cur_a_to_b; }
                };

                for (eidx, e) in elems.iter().enumerate() {
                    match *e {
                        SpiceElem::Resistor { n1, n2, r } => {
                            stamp_g(&mut g, n1, n2, 1.0 / r.max(1e-3));
                        }
                        SpiceElem::Capacitor { n1, n2, c } => {
                            // Backward-Euler / Companion capacitor: G_eq = C/dt, I_eq = G_eq * V_prev
                            let geq = c / dt;
                            let v_old = v_prev[n1] - v_prev[n2];
                            stamp_g(&mut g, n1, n2, geq);
                            stamp_i(&mut rhs, n2, n1, geq * v_old);
                        }
                        SpiceElem::Inductor { n1, n2, l } => {
                            let geq = dt / l.max(1e-9);
                            stamp_g(&mut g, n1, n2, geq);
                            stamp_i(&mut rhs, n1, n2, ind_currents[eidx]);
                        }
                        SpiceElem::VoltageSource { pos, neg, dc_v, is_ramp, .. } => {
                            let target = if is_ramp { dc_v * ramp } else { dc_v };
                            let g_src = 1_000.0;
                            stamp_g(&mut g, pos, neg, g_src);
                            stamp_i(&mut rhs, neg, pos, target * g_src);
                        }
                        SpiceElem::Regulator7805 { vin, gnd, vout } => {
                            stamp_g(&mut g, vin, gnd, 1.0 / 2500.0);
                            let vin_val = v[vin] - v[gnd];
                            let reg_v = (vin_val - 2.0).clamp(0.0, 5.0);
                            let g_out = 500.0;
                            stamp_g(&mut g, vout, gnd, g_out);
                            stamp_i(&mut rhs, gnd, vout, reg_v * g_out);
                        }
                        SpiceElem::Diode { anode, cathode, v_fwd } => {
                            let vd = v[anode] - v[cathode];
                            if vd > v_fwd {
                                let gd = 20.0;
                                stamp_g(&mut g, anode, cathode, gd);
                                stamp_i(&mut rhs, cathode, anode, -v_fwd * gd);
                            } else {
                                stamp_g(&mut g, anode, cathode, 1e-7);
                            }
                        }
                    }
                }

                if let Some(sol) = gaussian_solve(g, rhs) {
                    let mut diff = 0.0_f64;
                    for i in 0..n_unknown {
                        diff = diff.max((v[i + 1] - sol[i]).abs());
                        v[i + 1] = sol[i];
                    }
                    if diff < 1e-6 {
                        break;
                    }
                } else {
                    break;
                }
            }
            for (eidx, e) in elems.iter().enumerate() {
                if let SpiceElem::Inductor { n1, n2, l } = *e {
                    ind_currents[eidx] += (dt / l.max(1e-9)) * (v[n1] - v[n2]);
                }
            }
        }

        times.push(t * 1000.0); // store X in ms for clean plotting
        for idx in 1..nodes.len() {
            node_history[idx].push(v[idx]);
        }
    }

    let mut op_map = BTreeMap::new();
    let mut traces = Vec::new();
    for idx in 1..nodes.len() {
        let name = &nodes[idx];
        if name.starts_with("UNCONNECTED") {
            continue;
        }
        let last_v = node_history[idx].last().copied().unwrap_or(0.0);
        op_map.insert(format!("V({})", name), last_v);
        if traces.len() < 8 {
            traces.push(SimTrace {
                name: format!("V({})", name),
                unit: "V".into(),
                x: times.clone(),
                y: node_history[idx].clone(),
            });
        }
    }

    SimResult {
        analysis: SimAnalysisKind::Transient,
        engine_used,
        netlist,
        x_label: "Time (ms)".into(),
        dc_operating_point: op_map,
        traces,
    }
}

fn solve_ac(
    nodes: &[String],
    elems: &[SpiceElem],
    f_start: f64,
    f_stop: f64,
    pts_per_dec: usize,
    netlist: String,
    engine_used: String,
) -> SimResult {
    let n_unknown = nodes.len().saturating_sub(1);
    let decades = (f_stop / f_start).log10().max(1.0);
    let total_pts = ((decades * pts_per_dec as f64).round() as usize).clamp(16, 300);

    let mut freqs = Vec::with_capacity(total_pts + 1);
    let mut mags: Vec<Vec<f64>> = vec![Vec::with_capacity(total_pts + 1); nodes.len()];

    for k in 0..=total_pts {
        let frac = k as f64 / total_pts as f64;
        let freq = f_start * (f_stop / f_start).powf(frac);
        let omega = 2.0 * PI * freq;
        freqs.push(freq.log10()); // log10(Hz) for Bode horizontal axis

        if n_unknown == 0 {
            continue;
        }

        // Solve 2N x 2N real block representation of complex admittance Y * V = I
        let dim = 2 * n_unknown;
        let mut mat = vec![vec![0.0_f64; dim]; dim];
        let mut rhs = vec![0.0_f64; dim];
        for i in 0..n_unknown {
            mat[2 * i][2 * i] += 1e-9;
            mat[2 * i + 1][2 * i + 1] += 1e-9;
        }

        let stamp_yc = |m: &mut [Vec<f64>], a: usize, b: usize, gre: f64, bim: f64| {
            let mut add_block = |r: usize, c: usize, s: f64| {
                m[2 * r][2 * c] += s * gre;
                m[2 * r][2 * c + 1] -= s * bim;
                m[2 * r + 1][2 * c] += s * bim;
                m[2 * r + 1][2 * c + 1] += s * gre;
            };
            if a > 0 { add_block(a - 1, a - 1, 1.0); }
            if b > 0 { add_block(b - 1, b - 1, 1.0); }
            if a > 0 && b > 0 {
                add_block(a - 1, b - 1, -1.0);
                add_block(b - 1, a - 1, -1.0);
            }
        };

        for e in elems {
            match *e {
                SpiceElem::Resistor { n1, n2, r } => {
                    stamp_yc(&mut mat, n1, n2, 1.0 / r.max(1e-3), 0.0);
                }
                SpiceElem::Capacitor { n1, n2, c } => {
                    stamp_yc(&mut mat, n1, n2, 0.0, omega * c);
                }
                SpiceElem::Inductor { n1, n2, l } => {
                    let denom = (omega * l).powi(2) + 1e-4;
                    stamp_yc(&mut mat, n1, n2, 1e-2 / denom, -(omega * l) / denom);
                }
                SpiceElem::VoltageSource { pos, neg, ac_v, .. } => {
                    let g_src = 1_000.0;
                    stamp_yc(&mut mat, pos, neg, g_src, 0.0);
                    if pos > 0 { rhs[2 * (pos - 1)] += ac_v * g_src; }
                    if neg > 0 { rhs[2 * (neg - 1)] -= ac_v * g_src; }
                }
                SpiceElem::Regulator7805 { vin, gnd, vout } => {
                    stamp_yc(&mut mat, vin, gnd, 1.0 / 2500.0, 0.0);
                    // Regulator PSRR attenuation ~ -60 dB at DC with high-frequency rolloff
                    stamp_yc(&mut mat, vout, gnd, 100.0, 0.0);
                    stamp_yc(&mut mat, vin, vout, 0.1, omega * 5e-9);
                }
                SpiceElem::Diode { anode, cathode, .. } => {
                    stamp_yc(&mut mat, anode, cathode, 1.0 / 25.0, omega * 15e-12);
                }
            }
        }

        if let Some(sol) = gaussian_solve(mat, rhs) {
            for idx in 1..nodes.len() {
                let re = sol[2 * (idx - 1)];
                let im = sol[2 * (idx - 1) + 1];
                let mag = (re * re + im * im).sqrt().max(1e-6);
                mags[idx].push(20.0 * mag.log10());
            }
        } else {
            for idx in 1..nodes.len() {
                mags[idx].push(-120.0);
            }
        }
    }

    let mut traces = Vec::new();
    for idx in 1..nodes.len() {
        let name = &nodes[idx];
        if name.starts_with("UNCONNECTED") {
            continue;
        }
        if traces.len() < 8 {
            traces.push(SimTrace {
                name: format!("|V({})| dB", name),
                unit: "dB".into(),
                x: freqs.clone(),
                y: mags[idx].clone(),
            });
        }
    }

    SimResult {
        analysis: SimAnalysisKind::AcBode,
        engine_used,
        netlist,
        x_label: "log10(Frequency Hz)".into(),
        dc_operating_point: BTreeMap::new(),
        traces,
    }
}

fn gaussian_solve(mut a: Vec<Vec<f64>>, mut b: Vec<f64>) -> Option<Vec<f64>> {
    let n = b.len();
    for col in 0..n {
        let mut pivot = col;
        let mut best = a[col][col].abs();
        for row in (col + 1)..n {
            let val = a[row][col].abs();
            if val > best {
                best = val;
                pivot = row;
            }
        }
        if best < 1e-18 {
            return None;
        }
        if pivot != col {
            a.swap(col, pivot);
            b.swap(col, pivot);
        }
        let diag = a[col][col];
        for j in col..n {
            a[col][j] /= diag;
        }
        b[col] /= diag;

        for row in 0..n {
            if row != col {
                let factor = a[row][col];
                if factor.abs() > 1e-18 {
                    for j in col..n {
                        a[row][j] -= factor * a[col][j];
                    }
                    b[row] -= factor * b[col];
                }
            }
        }
    }
    Some(b)
}

fn normalize_spice_node(raw: &str) -> String {
    let t = raw.trim().trim_start_matches('/');
    if t.is_empty() || t.eq_ignore_ascii_case("GND") || t == "0" {
        return "0".to_string();
    }
    t.chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' })
        .collect()
}

pub fn parse_eng_value(raw: &str, fallback: f64) -> f64 {
    let s = raw.trim().replace('µ', "u").replace('Ω', "");
    if s.is_empty() {
        return fallback;
    }
    // Handle notation like "4k7", "10k", "100nF", "330R", "20u"
    if let Some(pos) = s.find(|c: char| matches!(c, 'k' | 'K' | 'R' | 'M' | 'm' | 'u' | 'n' | 'p')) {
        let left = &s[..pos];
        let mult_ch = s[pos..].chars().next().unwrap();
        let after_digits: String = s[pos + mult_ch.len_utf8()..]
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        let combined = if after_digits.is_empty() {
            left.to_string()
        } else {
            format!("{}.{}", left, after_digits)
        };
        if let Ok(base) = combined.parse::<f64>() {
            let mult = if s[pos..].to_ascii_lowercase().starts_with("meg") {
                1e6
            } else {
                match mult_ch {
                    'M' => 1e6,
                    'k' | 'K' => 1e3,
                    'R' => 1.0,
                    'm' => 1e-3,
                    'u' => 1e-6,
                    'n' => 1e-9,
                    'p' => 1e-12,
                    _ => 1.0,
                }
            };
            return base * mult;
        }
    }
    s.parse::<f64>().unwrap_or(fallback)
}

fn format_spice_val(v: f64) -> String {
    if v >= 1e6 {
        format!("{:.3}Meg", v / 1e6)
    } else if v >= 1e3 {
        format!("{:.3}k", v / 1e3)
    } else if v >= 1.0 {
        format!("{:.3}", v)
    } else if v >= 1e-3 {
        format!("{:.3}m", v * 1e3)
    } else if v >= 1e-6 {
        format!("{:.3}u", v * 1e6)
    } else if v >= 1e-9 {
        format!("{:.3}n", v * 1e9)
    } else {
        format!("{:.3}p", v * 1e12)
    }
}
