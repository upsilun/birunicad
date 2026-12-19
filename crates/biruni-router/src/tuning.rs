use biruni_engine::pcb::{PcbBoard, TrackSegment};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TuningOutcome {
    pub net_name: String,
    pub original_length_mm: f64,
    pub final_length_mm: f64,
    pub original_delay_ps: f64,
    pub final_delay_ps: f64,
    pub replacement_tracks: Vec<TrackSegment>,
    pub net_id: u32,
}

/// KiCad 10 Time-Domain & Physical-Length Serpentine Track Tuner:
/// Tunes `net_name` to a target propagation delay (ps) OR target physical length (mm) by inserting
/// chamfered trombone serpentine meanders on its longest segment, accounting for per-layer stackup velocity!
pub fn tune_net(
    pcb: &PcbBoard,
    net_name: &str,
    use_time_domain: bool,
    target_value: f64, // ps if use_time_domain, else mm
    max_amplitude_mm: f64,
    pitch_mm: f64,
) -> Result<TuningOutcome, String> {
    let net = pcb
        .nets
        .iter()
        .find(|n| n.name == net_name)
        .ok_or_else(|| format!("Net '{}' not found on board", net_name))?;
    let net_id = net.id;

    let net_tracks: Vec<&TrackSegment> = pcb
        .tracks
        .iter()
        .filter(|t| t.net_id == net_id)
        .collect();
    if net_tracks.is_empty() {
        return Err(format!("Net '{}' has no routed tracks to tune", net_name));
    }

    let (orig_mm, orig_ps) = pcb.net_length_and_delay(net_id);
    let current = if use_time_domain { orig_ps } else { orig_mm };

    // Pick longest segment on this net to host the serpentine meander
    let (host_idx, host) = net_tracks
        .iter()
        .enumerate()
        .max_by(|(_, a), (_, b)| {
            a.start
                .dist(a.end)
                .partial_cmp(&b.start.dist(b.end))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .unwrap();

    let (_, host_ps_per_mm) = pcb.stackup.trace_impedance_and_delay(&host.layer, host.width);
    let needed_extra_mm = if target_value <= current {
        0.0
    } else if use_time_domain {
        (target_value - orig_ps) / host_ps_per_mm.max(1.0)
    } else {
        target_value - orig_mm
    };

    let mut replacement_tracks = Vec::new();
    for (idx, t) in net_tracks.iter().enumerate() {
        if idx != host_idx || needed_extra_mm <= 0.02 {
            replacement_tracks.push((*t).clone());
        } else {
            let meandered = synthesize_serpentine_segment(
                t,
                needed_extra_mm,
                max_amplitude_mm.max(0.5),
                pitch_mm.max(t.width * 2.5),
            );
            replacement_tracks.extend(meandered);
        }
    }

    let mut final_mm = 0.0;
    let mut final_ps = 0.0;
    for t in &replacement_tracks {
        let l = t.start.dist(t.end);
        let (_, vel) = pcb.stackup.trace_impedance_and_delay(&t.layer, t.width);
        final_mm += l;
        final_ps += l * vel;
    }

    Ok(TuningOutcome {
        net_name: net_name.to_string(),
        original_length_mm: orig_mm,
        final_length_mm: final_mm,
        original_delay_ps: orig_ps,
        final_delay_ps: final_ps,
        replacement_tracks,
        net_id,
    })
}

/// Whole-Bus Time-Domain Skew Matcher: matches every net matching `net_names` to the slowest net's delay (ps)!
pub fn tune_bus_to_zero_skew(
    pcb: &PcbBoard,
    net_names: &[String],
    max_amplitude_mm: f64,
    pitch_mm: f64,
) -> Result<Vec<TuningOutcome>, String> {
    let mut max_delay_ps = 0.0_f64;
    for name in net_names {
        if let Some(n) = pcb.nets.iter().find(|n| &n.name == name) {
            let (_, ps) = pcb.net_length_and_delay(n.id);
            max_delay_ps = max_delay_ps.max(ps);
        }
    }
    if max_delay_ps <= 0.0 {
        return Err("No routed bus nets found for skew matching".into());
    }
    let mut results = Vec::new();
    for name in net_names {
        if let Ok(outcome) = tune_net(pcb, name, true, max_delay_ps, max_amplitude_mm, pitch_mm) {
            results.push(outcome);
        }
    }
    Ok(results)
}

fn synthesize_serpentine_segment(
    seg: &TrackSegment,
    extra_mm: f64,
    max_amp: f64,
    pitch: f64,
) -> Vec<TrackSegment> {
    let total_span = seg.start.dist(seg.end);
    if total_span < pitch * 1.5 || extra_mm <= 0.01 {
        return vec![seg.clone()];
    }
    let dir = (seg.end - seg.start).normalized();
    let normal = dir.perp();

    let margin = (total_span * 0.1).min(1.0);
    let usable = (total_span - 2.0 * margin).max(pitch);
    let max_lobes = ((usable / pitch).floor() as usize).max(1);

    // Each lobe of amplitude A adds ~2*A of orthogonal path length
    let mut remaining = extra_mm;
    let mut pts = vec![seg.start];
    let mut cursor = seg.start + dir * margin;
    pts.push(cursor);

    let chamfer = (pitch * 0.2).min(0.25);

    for lobe in 0..max_lobes {
        if remaining <= 0.02 {
            break;
        }
        let amp = (remaining * 0.5).min(max_amp);
        let sign = if lobe % 2 == 0 { 1.0 } else { -1.0 };
        let n_off = normal * (sign * amp);

        // 45-degree chamfered trombone lobe
        let p_rise = cursor + dir * chamfer + n_off;
        let p_top = cursor + dir * (pitch - chamfer) + n_off;
        let p_fall = cursor + dir * pitch;

        pts.push(p_rise);
        pts.push(p_top);
        pts.push(p_fall);

        // Exact extra distance added by this chamfered lobe over straight `pitch`
        let lobe_len = cursor.dist(p_rise) + p_rise.dist(p_top) + p_top.dist(p_fall);
        remaining -= (lobe_len - pitch).max(0.0);
        cursor = p_fall;
    }

    pts.push(seg.end);

    let mut out = Vec::new();
    for pair in pts.windows(2) {
        if pair[0].dist(pair[1]) > 1e-4 {
            out.push(TrackSegment {
                uuid: Uuid::new_v4().to_string(),
                start: pair[0],
                end: pair[1],
                width: seg.width,
                layer: seg.layer.clone(),
                net_id: seg.net_id,
                raw_sexpr: None,
                dirty: true,
            });
        }
    }
    out
}
