use biruni_engine::geom::{BBox, V2, point_in_polygon, point_to_segment_dist, polygon_area};
use biruni_engine::pcb::{FilledZonePoly, PcbBoard, Zone};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ZoneFillStats {
    pub zones_filled: usize,
    pub polygons_generated: usize,
    pub islands_removed: usize,
}

/// Refills all non-keepout zones on the PCB, carving foreign-net clearances and removing isolated copper islands.
pub fn fill_all_zones(pcb: &mut PcbBoard) -> ZoneFillStats {
    let mut stats = ZoneFillStats {
        zones_filled: 0,
        polygons_generated: 0,
        islands_removed: 0,
    };
    let zones_snapshot = pcb.zones.clone();
    let mut updated_fills: Vec<Vec<FilledZonePoly>> = Vec::with_capacity(zones_snapshot.len());

    for z in &zones_snapshot {
        if z.is_keepout || z.outline.len() < 3 {
            updated_fills.push(z.filled_polygons.clone());
            continue;
        }
        let (polys, removed) = compute_zone_fill(pcb, z);
        stats.zones_filled += 1;
        stats.polygons_generated += polys.len();
        stats.islands_removed += removed;
        updated_fills.push(polys);
    }

    for (z, polys) in pcb.zones.iter_mut().zip(updated_fills) {
        if !z.is_keepout && z.outline.len() >= 3 {
            z.filled_polygons = polys;
            z.dirty = true;
            z.raw_sexpr = None;
            pcb.dirty = true;
        }
    }
    stats
}

pub fn compute_zone_fill(pcb: &PcbBoard, zone: &Zone) -> (Vec<FilledZonePoly>, usize) {
    let mut bb = BBox::EMPTY;
    for &p in &zone.outline {
        bb.include(p);
    }
    if !bb.is_valid() || bb.width() < 0.5 || bb.height() < 0.5 {
        return (Vec::new(), 0);
    }

    let mut out_polys = Vec::new();
    let mut islands_removed = 0usize;

    // Adaptive scanline strip tessellation with obstacle clearance & island filtering
    let step_y = (zone.min_thickness.max(0.4)).min(1.0);
    let step_x = (zone.min_thickness.max(0.35)).min(0.8);
    let clearance = zone.clearance.max(0.2);

    for layer in &zone.layers {
        let mut obstacles: Vec<(V2, V2, f64)> = Vec::new();
        let mut same_net_anchors: Vec<V2> = Vec::new();

        for fp in &pcb.footprints {
            if fp.dnp {
                continue;
            }
            for pad in &fp.pads {
                if !pad.matches_copper_layer(layer, fp.is_back()) {
                    continue;
                }
                let pos = fp.pad_board_pos(pad);
                if !bb.expand(2.0).contains(pos) {
                    continue;
                }
                if pad.net_id == zone.net_id && zone.net_id != 0 {
                    same_net_anchors.push(pos);
                } else {
                    let r = 0.5 * pad.size.x.max(pad.size.y) + clearance;
                    obstacles.push((pos, pos, r));
                }
            }
        }

        for t in &pcb.tracks {
            if &t.layer != layer {
                continue;
            }
            if t.net_id == zone.net_id && zone.net_id != 0 {
                same_net_anchors.push(t.start);
                same_net_anchors.push(t.end);
            } else {
                obstacles.push((t.start, t.end, 0.5 * t.width + clearance));
            }
        }

        for v in &pcb.vias {
            if v.net_id == zone.net_id && zone.net_id != 0 {
                same_net_anchors.push(v.at);
            } else {
                obstacles.push((v.at, v.at, 0.5 * v.size + clearance));
            }
        }

        // If no foreign obstacles lie inside the zone on this layer, emit clean inset polygon directly!
        if obstacles.is_empty() {
            let inset = inset_polygon(&zone.outline, zone.min_thickness * 0.5);
            if polygon_area(&inset) >= 0.5 {
                out_polys.push(FilledZonePoly {
                    layer: layer.clone(),
                    pts: inset,
                });
            }
            continue;
        }

        // Grid occupancy + connected-component island removal
        let nx = ((bb.width() / step_x).ceil() as usize).clamp(4, 240);
        let ny = ((bb.height() / step_y).ceil() as usize).clamp(4, 240);
        let dx = bb.width() / nx as f64;
        let dy = bb.height() / ny as f64;

        let mut grid = vec![false; nx * ny];
        for iy in 0..ny {
            let y = bb.min.y + (iy as f64 + 0.5) * dy;
            for ix in 0..nx {
                let x = bb.min.x + (ix as f64 + 0.5) * dx;
                let pt = V2::new(x, y);
                if !point_in_polygon(pt, &zone.outline) {
                    continue;
                }
                let blocked = obstacles
                    .iter()
                    .any(|&(a, b, rad)| point_to_segment_dist(pt, a, b) < rad);
                if !blocked {
                    grid[iy * nx + ix] = true;
                }
            }
        }

        // Flood-fill 4-connected components for copper island removal
        let mut comp_id = vec![0u32; nx * ny];
        let mut next_cid = 1u32;
        let mut valid_cids = std::collections::HashSet::new();

        for start_idx in 0..(nx * ny) {
            if !grid[start_idx] || comp_id[start_idx] != 0 {
                continue;
            }
            let cid = next_cid;
            next_cid += 1;
            let mut stack = vec![start_idx];
            comp_id[start_idx] = cid;
            let mut cells = 0usize;
            let mut touches_same_net = same_net_anchors.is_empty();

            while let Some(cur) = stack.pop() {
                cells += 1;
                let cx = cur % nx;
                let cy = cur / nx;
                if !touches_same_net {
                    let p = V2::new(
                        bb.min.x + (cx as f64 + 0.5) * dx,
                        bb.min.y + (cy as f64 + 0.5) * dy,
                    );
                    if same_net_anchors.iter().any(|a| a.dist(p) <= dx.max(dy) * 1.8) {
                        touches_same_net = true;
                    }
                }
                for (ox, oy) in [(-1i32, 0), (1, 0), (0, -1i32), (0, 1)] {
                    let nx_i = cx as i32 + ox;
                    let ny_i = cy as i32 + oy;
                    if nx_i >= 0 && ny_i >= 0 && (nx_i as usize) < nx && (ny_i as usize) < ny {
                        let nidx = ny_i as usize * nx + nx_i as usize;
                        if grid[nidx] && comp_id[nidx] == 0 {
                            comp_id[nidx] = cid;
                            stack.push(nidx);
                        }
                    }
                }
            }
            let area_mm2 = cells as f64 * dx * dy;
            if touches_same_net && area_mm2 >= 1.0 {
                valid_cids.insert(cid);
            } else {
                islands_removed += 1;
            }
        }

        // Convert valid horizontal runs into merged rectangular strip polygons
        for iy in 0..ny {
            let y0 = bb.min.y + iy as f64 * dy;
            let y1 = y0 + dy;
            let mut ix = 0;
            while ix < nx {
                let cid = comp_id[iy * nx + ix];
                if cid != 0 && valid_cids.contains(&cid) {
                    let start_x = ix;
                    while ix < nx && comp_id[iy * nx + ix] == cid {
                        ix += 1;
                    }
                    let x0 = bb.min.x + start_x as f64 * dx;
                    let x1 = bb.min.x + ix as f64 * dx;
                    out_polys.push(FilledZonePoly {
                        layer: layer.clone(),
                        pts: vec![
                            V2::new(x0, y0),
                            V2::new(x1, y0),
                            V2::new(x1, y1),
                            V2::new(x0, y1),
                        ],
                    });
                } else {
                    ix += 1;
                }
            }
        }
    }

    (out_polys, islands_removed)
}

fn inset_polygon(pts: &[V2], inset: f64) -> Vec<V2> {
    if pts.len() < 3 || inset <= 1e-6 {
        return pts.to_vec();
    }
    let mut cx = 0.0;
    let mut cy = 0.0;
    for p in pts {
        cx += p.x;
        cy += p.y;
    }
    let center = V2::new(cx / pts.len() as f64, cy / pts.len() as f64);
    pts.iter()
        .map(|&p| {
            let dir = (center - p).normalized();
            p + dir * inset
        })
        .collect()
}
