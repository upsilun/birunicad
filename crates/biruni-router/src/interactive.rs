use biruni_engine::geom::{V2, point_to_segment_dist};
use biruni_engine::pcb::{PcbBoard, TrackSegment};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoutePreview {
    pub segments: Vec<TrackSegment>,
    pub segment_length_mm: f64,
    pub total_net_length_mm: f64,
    pub impedance_ohm: f64,
    pub propagation_delay_ps: f64,
    pub clearance_ok: bool,
}

/// Computes an interactive 45-degree mitered route preview with obstacle walk-around and live Z0/delay telemetry.
pub fn preview_interactive_route(
    pcb: &PcbBoard,
    start: V2,
    target: V2,
    layer: &str,
    width: f64,
    net_id: u32,
    posture_straight_first: bool,
) -> RoutePreview {
    let pts_primary = build_45_path(start, target, posture_straight_first);
    let ok_primary = path_is_clear(pcb, &pts_primary, layer, width, net_id, 0.2);

    let chosen_pts = if ok_primary {
        pts_primary
    } else {
        let pts_alt = build_45_path(start, target, !posture_straight_first);
        if path_is_clear(pcb, &pts_alt, layer, width, net_id, 0.2) {
            pts_alt
        } else {
            walk_around_obstacle(pcb, start, target, layer, width, net_id).unwrap_or(pts_primary)
        }
    };

    let clearance_ok = path_is_clear(pcb, &chosen_pts, layer, width, net_id, 0.15);
    let mut segments = Vec::new();
    let mut seg_len = 0.0;
    for pair in chosen_pts.windows(2) {
        if pair[0].dist(pair[1]) > 1e-4 {
            seg_len += pair[0].dist(pair[1]);
            segments.push(TrackSegment {
                uuid: Uuid::new_v4().to_string(),
                start: pair[0],
                end: pair[1],
                width,
                layer: layer.to_string(),
                net_id,
                raw_sexpr: None,
                dirty: true,
            });
        }
    }

    let (existing_len, existing_ps) = if net_id > 0 {
        pcb.net_length_and_delay(net_id)
    } else {
        (0.0, 0.0)
    };
    let (z0, ps_per_mm) = pcb.stackup.trace_impedance_and_delay(layer, width);

    RoutePreview {
        segments,
        segment_length_mm: seg_len,
        total_net_length_mm: existing_len + seg_len,
        impedance_ohm: z0,
        propagation_delay_ps: existing_ps + seg_len * ps_per_mm,
        clearance_ok,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiffPairResult {
    pub tracks: Vec<TrackSegment>,
    pub pos_length_mm: f64,
    pub neg_length_mm: f64,
    pub skew_ps: f64,
    pub diff_impedance_ohm: f64,
}

/// Routes a coupled 45-degree differential pair (`net_p`, `net_n`) with matched parallel spacing.
pub fn route_differential_pair(
    pcb: &PcbBoard,
    start_center: V2,
    end_center: V2,
    layer: &str,
    width: f64,
    gap: f64,
    net_p: u32,
    net_n: u32,
) -> DiffPairResult {
    let center_pts = build_45_path(start_center, end_center, true);
    let offset = 0.5 * (width + gap);
    let mut tracks = Vec::new();
    let mut pos_len = 0.0;
    let mut neg_len = 0.0;

    for pair in center_pts.windows(2) {
        let a = pair[0];
        let b = pair[1];
        let d = b - a;
        if d.len() < 1e-4 {
            continue;
        }
        let n = d.normalized().perp() * offset;
        let p_a = a + n;
        let p_b = b + n;
        let n_a = a - n;
        let n_b = b - n;
        pos_len += p_a.dist(p_b);
        neg_len += n_a.dist(n_b);

        tracks.push(TrackSegment {
            uuid: Uuid::new_v4().to_string(),
            start: p_a,
            end: p_b,
            width,
            layer: layer.to_string(),
            net_id: net_p,
            raw_sexpr: None,
            dirty: true,
        });
        tracks.push(TrackSegment {
            uuid: Uuid::new_v4().to_string(),
            start: n_a,
            end: n_b,
            width,
            layer: layer.to_string(),
            net_id: net_n,
            raw_sexpr: None,
            dirty: true,
        });
    }

    let (z0, ps_per_mm) = pcb.stackup.trace_impedance_and_delay(layer, width);
    // Edge-coupled microstrip differential impedance approximation
    let coupling = (-2.0 * gap / (width + 0.2)).exp();
    let z_diff = 2.0 * z0 * (1.0 - 0.35 * coupling);
    let skew_ps = (pos_len - neg_len).abs() * ps_per_mm;

    DiffPairResult {
        tracks,
        pos_length_mm: pos_len,
        neg_length_mm: neg_len,
        skew_ps,
        diff_impedance_ohm: z_diff,
    }
}

pub fn build_45_path(start: V2, target: V2, straight_first: bool) -> Vec<V2> {
    let dx = target.x - start.x;
    let dy = target.y - start.y;
    let adx = dx.abs();
    let ady = dy.abs();
    if adx < 1e-4 || ady < 1e-4 || (adx - ady).abs() < 1e-4 {
        return vec![start, target];
    }
    let diag = adx.min(ady);
    let sx = dx.signum();
    let sy = dy.signum();

    let knee = if straight_first {
        if adx > ady {
            V2::new(start.x + sx * (adx - diag), start.y)
        } else {
            V2::new(start.x, start.y + sy * (ady - diag))
        }
    } else {
        V2::new(start.x + sx * diag, start.y + sy * diag)
    };
    vec![start, knee, target]
}

fn walk_around_obstacle(
    pcb: &PcbBoard,
    start: V2,
    target: V2,
    layer: &str,
    width: f64,
    net_id: u32,
) -> Option<Vec<V2>> {
    let mid = (start + target) * 0.5;
    let perp = (target - start).normalized().perp();
    for step in [1.2, -1.2, 2.4, -2.4, 4.0, -4.0] {
        let wp = mid + perp * step;
        let mut p1 = build_45_path(start, wp, true);
        let p2 = build_45_path(wp, target, false);
        p1.extend(p2.into_iter().skip(1));
        if path_is_clear(pcb, &p1, layer, width, net_id, 0.18) {
            return Some(p1);
        }
    }
    None
}

fn path_is_clear(
    pcb: &PcbBoard,
    pts: &[V2],
    layer: &str,
    width: f64,
    net_id: u32,
    clearance: f64,
) -> bool {
    for fp in &pcb.footprints {
        if fp.dnp {
            continue;
        }
        for pad in &fp.pads {
            if (pad.net_id == net_id && net_id != 0)
                || !pad.matches_copper_layer(layer, fp.is_back())
            {
                continue;
            }
            let ppos = fp.pad_board_pos(pad);
            let min_d = 0.5 * pad.size.x.max(pad.size.y) + 0.5 * width + clearance;
            for seg in pts.windows(2) {
                if point_to_segment_dist(ppos, seg[0], seg[1]) < min_d {
                    return false;
                }
            }
        }
    }
    true
}
