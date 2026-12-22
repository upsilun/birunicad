use biruni_engine::geom::{V2, point_to_segment_dist, segment_to_segment_dist};
use biruni_engine::pcb::{PcbBoard, TrackSegment};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoutePreview {
    pub segments: Vec<TrackSegment>,
    pub snapped_target: V2,
    pub snapped_to_object: bool,
    pub segment_length_mm: f64,
    pub total_net_length_mm: f64,
    pub impedance_ohm: f64,
    pub propagation_delay_ps: f64,
    pub clearance_ok: bool,
    /// Nearby foreign-net obstacles `(center, clearance_radius_mm)` for live CAD clearance halo rendering
    pub nearby_obstacles: Vec<(V2, f64)>,
}

/// Magnetic snap target finder on `pcb`: snaps cursor to nearby same-net or unrouted pads, vias, or track endpoints.
pub fn find_magnetic_snap_target(
    pcb: &PcbBoard,
    cursor: V2,
    layer: &str,
    net_id: u32,
    grid_step: f64,
) -> (V2, Option<(u32, String)>) {
    let mut best_dist = 1.4_f64;
    let mut best_pt: Option<V2> = None;
    let mut picked_net: Option<(u32, String)> = None;

    for fp in &pcb.footprints {
        if fp.dnp {
            continue;
        }
        for pad in &fp.pads {
            if !pad.matches_copper_layer(layer, fp.is_back()) {
                continue;
            }
            if net_id != 0 && pad.net_id != 0 && pad.net_id != net_id {
                continue;
            }
            let ppos = fp.pad_board_pos(pad);
            let d = ppos.dist(cursor);
            let snap_r = (0.65 * pad.size.x.max(pad.size.y)).max(0.85);
            if d <= snap_r && d < best_dist {
                best_dist = d;
                best_pt = Some(ppos);
                if pad.net_id != 0 {
                    picked_net = Some((pad.net_id, pad.net_name.clone()));
                }
            }
        }
    }

    for v in &pcb.vias {
        if net_id != 0 && v.net_id != 0 && v.net_id != net_id {
            continue;
        }
        let d = v.at.dist(cursor);
        if d <= 0.9 && d < best_dist {
            best_dist = d;
            best_pt = Some(v.at);
            if v.net_id != 0 {
                picked_net = Some((v.net_id, pcb.net_name(v.net_id).to_string()));
            }
        }
    }

    for t in &pcb.tracks {
        if t.layer != layer || (net_id != 0 && t.net_id != net_id) {
            continue;
        }
        for ep in [t.start, t.end] {
            let d = ep.dist(cursor);
            if d <= 0.75 && d < best_dist {
                best_dist = d;
                best_pt = Some(ep);
                if t.net_id != 0 {
                    picked_net = Some((t.net_id, pcb.net_name(t.net_id).to_string()));
                }
            }
        }
    }

    match best_pt {
        Some(pt) => (pt, picked_net),
        None => (cursor.snap_to_grid(grid_step), None),
    }
}

/// Computes an interactive 45-degree mitered route preview with full pad/via/track obstacle walk-around (local octilinear A*) and live Z0/delay telemetry.
pub fn preview_interactive_route(
    pcb: &PcbBoard,
    start: V2,
    raw_target: V2,
    layer: &str,
    width: f64,
    net_id: u32,
    posture_straight_first: bool,
) -> RoutePreview {
    let (target, _) = find_magnetic_snap_target(pcb, raw_target, layer, net_id, 0.0);
    let snapped_to_object = pcb
        .footprints
        .iter()
        .filter(|f| !f.dnp)
        .flat_map(|f| {
            let is_back = f.is_back();
            f.pads.iter().filter_map(move |p| {
                if p.matches_copper_layer(layer, is_back)
                    && (net_id == 0 || p.net_id == 0 || p.net_id == net_id)
                {
                    Some(f.pad_board_pos(p))
                } else {
                    None
                }
            })
        })
        .chain(
            pcb.vias
                .iter()
                .filter(|v| net_id == 0 || v.net_id == 0 || v.net_id == net_id)
                .map(|v| v.at),
        )
        .any(|pt| pt.dist(target) < 0.025 && pt.dist(start) > 0.05);
    let min_clear = 0.20;

    let pts_primary = build_45_path(start, target, posture_straight_first);
    let ok_primary = path_is_clear(pcb, &pts_primary, layer, width, net_id, min_clear);

    let chosen_pts = if ok_primary {
        pts_primary
    } else {
        let pts_alt = build_45_path(start, target, !posture_straight_first);
        if path_is_clear(pcb, &pts_alt, layer, width, net_id, min_clear) {
            pts_alt
        } else {
            octilinear_walk_around(pcb, start, target, layer, width, net_id, min_clear)
                .unwrap_or(pts_primary)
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

    // Collect nearby foreign obstacles around the active routing corridor for live CAD clearance halos
    let mut nearby_obstacles = Vec::new();
    let mid = (start + target) * 0.5;
    let corridor_r = start.dist(target) * 0.65 + 6.0;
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
            if ppos.dist(mid) <= corridor_r && nearby_obstacles.len() < 48 {
                let r = 0.5 * pad.size.x.max(pad.size.y) + 0.5 * width + min_clear;
                nearby_obstacles.push((ppos, r));
            }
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
        snapped_target: target,
        snapped_to_object,
        segment_length_mm: seg_len,
        total_net_length_mm: existing_len + seg_len,
        impedance_ohm: z0,
        propagation_delay_ps: existing_ps + seg_len * ps_per_mm,
        clearance_ok,
        nearby_obstacles,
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

#[derive(Clone, Copy)]
struct AStarNode {
    gx: i32,
    gy: i32,
    dir: usize,
    f_cost: i64,
}
impl PartialEq for AStarNode {
    fn eq(&self, other: &Self) -> bool {
        self.f_cost == other.f_cost
    }
}
impl Eq for AStarNode {}
impl Ord for AStarNode {
    fn cmp(&self, other: &Self) -> Ordering {
        other.f_cost.cmp(&self.f_cost)
    }
}
impl PartialOrd for AStarNode {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Fast local octilinear (45°/90°) A* walk-around solver bounded to the active routing window (< 0.4 ms).
fn octilinear_walk_around(
    pcb: &PcbBoard,
    start: V2,
    target: V2,
    layer: &str,
    width: f64,
    net_id: u32,
    clearance: f64,
) -> Option<Vec<V2>> {
    let dist = start.dist(target);
    if dist < 0.2 || dist > 120.0 {
        return None;
    }
    let step = if dist > 45.0 { 1.0 } else { 0.5 };
    let margin = 8.0;
    let min_x = start.x.min(target.x) - margin;
    let max_x = start.x.max(target.x) + margin;
    let min_y = start.y.min(target.y) - margin;
    let max_y = start.y.max(target.y) + margin;

    let to_grid = |p: V2| -> (i32, i32) {
        (
            ((p.x - min_x) / step).round() as i32,
            ((p.y - min_y) / step).round() as i32,
        )
    };
    let to_world = |gx: i32, gy: i32| -> V2 {
        V2::new(min_x + gx as f64 * step, min_y + gy as f64 * step)
    };

    let max_gx = ((max_x - min_x) / step).ceil() as i32;
    let max_gy = ((max_y - min_y) / step).ceil() as i32;
    let (sx, sy) = to_grid(start);
    let (tx, ty) = to_grid(target);

    const DIRS: [(i32, i32, i64); 8] = [
        (1, 0, 1000),
        (-1, 0, 1000),
        (0, 1, 1000),
        (0, -1, 1000),
        (1, 1, 1414),
        (1, -1, 1414),
        (-1, 1, 1414),
        (-1, -1, 1414),
    ];

    let octile_h = |x: i32, y: i32| -> i64 {
        let dx = (x - tx).abs() as i64;
        let dy = (y - ty).abs() as i64;
        let diag = dx.min(dy);
        diag * 1414 + (dx.max(dy) - diag) * 1000
    };

    let mut open = BinaryHeap::new();
    let mut g_score: HashMap<(i32, i32), i64> = HashMap::new();
    let mut came_from: HashMap<(i32, i32), (i32, i32)> = HashMap::new();

    g_score.insert((sx, sy), 0);
    open.push(AStarNode {
        gx: sx,
        gy: sy,
        dir: 8,
        f_cost: octile_h(sx, sy),
    });

    let mut expansions = 0usize;
    let mut reached = None;

    while let Some(curr) = open.pop() {
        if (curr.gx - tx).abs() <= 1 && (curr.gy - ty).abs() <= 1 {
            reached = Some((curr.gx, curr.gy));
            break;
        }
        expansions += 1;
        if expansions > 1600 {
            break;
        }
        let cur_g = *g_score.get(&(curr.gx, curr.gy)).unwrap_or(&i64::MAX);
        let p_curr = if (curr.gx, curr.gy) == (sx, sy) {
            start
        } else {
            to_world(curr.gx, curr.gy)
        };

        for (d_idx, &(dx, dy, step_cost)) in DIRS.iter().enumerate() {
            let nx = curr.gx + dx;
            let ny = curr.gy + dy;
            if nx < 0 || ny < 0 || nx > max_gx || ny > max_gy {
                continue;
            }
            let p_next = if (nx, ny) == (tx, ty) {
                target
            } else {
                to_world(nx, ny)
            };
            if !segment_is_clear(pcb, p_curr, p_next, layer, width, net_id, clearance) {
                continue;
            }
            let bend_penalty = if curr.dir < 8 && curr.dir != d_idx { 180 } else { 0 };
            let ng = cur_g + step_cost + bend_penalty;
            if ng < *g_score.get(&(nx, ny)).unwrap_or(&i64::MAX) {
                g_score.insert((nx, ny), ng);
                came_from.insert((nx, ny), (curr.gx, curr.gy));
                open.push(AStarNode {
                    gx: nx,
                    gy: ny,
                    dir: d_idx,
                    f_cost: ng + octile_h(nx, ny),
                });
            }
        }
    }

    let end_cell = reached?;
    let mut grid_pts = vec![end_cell];
    let mut c = end_cell;
    while let Some(&prev) = came_from.get(&c) {
        grid_pts.push(prev);
        if prev == (sx, sy) {
            break;
        }
        c = prev;
    }
    grid_pts.reverse();

    let mut world_pts: Vec<V2> = Vec::with_capacity(grid_pts.len() + 1);
    world_pts.push(start);
    for &(gx, gy) in grid_pts.iter().skip(1) {
        world_pts.push(to_world(gx, gy));
    }
    if world_pts.last().is_none_or(|l| l.dist(target) > 1e-4) {
        let last = *world_pts.last().unwrap();
        let tail = build_45_path(last, target, true);
        world_pts.extend(tail.into_iter().skip(1));
    }

    // Collinear segment simplification so straight 45°/90° runs merge into single clean CAD segments
    let mut simplified = vec![world_pts[0]];
    for pt in world_pts.into_iter().skip(1) {
        if simplified.len() >= 2 {
            let a = simplified[simplified.len() - 2];
            let b = simplified[simplified.len() - 1];
            let d1 = (b - a).normalized();
            let d2 = (pt - b).normalized();
            if d1.dot(d2) > 0.9995 {
                *simplified.last_mut().unwrap() = pt;
                continue;
            }
        }
        if simplified.last().unwrap().dist(pt) > 1e-4 {
            simplified.push(pt);
        }
    }
    Some(simplified)
}

fn path_is_clear(
    pcb: &PcbBoard,
    pts: &[V2],
    layer: &str,
    width: f64,
    net_id: u32,
    clearance: f64,
) -> bool {
    for seg in pts.windows(2) {
        if !segment_is_clear(pcb, seg[0], seg[1], layer, width, net_id, clearance) {
            return false;
        }
    }
    true
}

fn segment_is_clear(
    pcb: &PcbBoard,
    a: V2,
    b: V2,
    layer: &str,
    width: f64,
    net_id: u32,
    clearance: f64,
) -> bool {
    let half_w = 0.5 * width + clearance;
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
            let min_d = 0.5 * pad.size.x.max(pad.size.y) + half_w;
            if point_to_segment_dist(ppos, a, b) < min_d {
                return false;
            }
        }
    }
    for v in &pcb.vias {
        if v.net_id == net_id && net_id != 0 {
            continue;
        }
        if point_to_segment_dist(v.at, a, b) < (0.5 * v.size + half_w) {
            return false;
        }
    }
    for t in &pcb.tracks {
        if t.layer != layer || (t.net_id == net_id && net_id != 0) {
            continue;
        }
        if segment_to_segment_dist(a, b, t.start, t.end) < (0.5 * t.width + half_w) {
            return false;
        }
    }
    true
}
