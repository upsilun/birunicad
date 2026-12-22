use biruni_engine::Engine;
use biruni_engine::geom::{
    BBox, V2, cad_vector_text_segments, fp_local_to_board, sample_3pt_arc, triangulate_polygon,
    triangulate_zone_even_odd,
};
use biruni_engine::pcb::{Footprint, GraphicShape, Model3DRef};
use eframe::egui_glow;
use eframe::glow::{self, HasContext};
use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Ui, Vec2};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

/// Packed 3D GPU vertex: position (3), normal (3), base RGB (3), specular strength (1), roughness/shininess (1) = 11 floats.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GpuVertex3D {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub color: [f32; 3],
    pub specular: f32,
    pub shininess: f32,
}

#[derive(Clone, Copy, Debug)]
struct VrmlMaterial {
    diffuse: [f32; 3],
    specular: f32,
    shininess: f32,
}

impl Default for VrmlMaterial {
    fn default() -> Self {
        Self {
            diffuse: [0.24, 0.25, 0.27],
            specular: 0.28,
            shininess: 28.0,
        }
    }
}

#[derive(Clone, Debug)]
struct RawTri3D {
    verts: [[f32; 3]; 3],
    mat: VrmlMaterial,
}

static VRML_CACHE: OnceLock<Mutex<HashMap<PathBuf, Arc<Vec<RawTri3D>>>>> = OnceLock::new();

fn load_cached_vrml(path: &Path) -> Option<Arc<Vec<RawTri3D>>> {
    let cache = VRML_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock() {
        if let Some(found) = guard.get(path) {
            return Some(found.clone());
        }
    }
    let src = std::fs::read_to_string(path).ok()?;
    let tris = Arc::new(parse_vrml2_meshes(&src));
    if let Ok(mut guard) = cache.lock() {
        guard.insert(path.to_path_buf(), tris.clone());
    }
    Some(tris)
}

#[derive(Clone, Copy)]
struct Mat4([[f32; 4]; 4]);

impl Mat4 {
    const IDENTITY: Self = Self([
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]);

    fn mul(self, rhs: Self) -> Self {
        let mut out = [[0.0_f32; 4]; 4];
        for c in 0..4 {
            for r in 0..4 {
                out[c][r] = self.0[0][r] * rhs.0[c][0]
                    + self.0[1][r] * rhs.0[c][1]
                    + self.0[2][r] * rhs.0[c][2]
                    + self.0[3][r] * rhs.0[c][3];
            }
        }
        Self(out)
    }

    fn from_trs(t: [f32; 3], axis_angle: [f32; 4], s: [f32; 3]) -> Self {
        let len = (axis_angle[0] * axis_angle[0]
            + axis_angle[1] * axis_angle[1]
            + axis_angle[2] * axis_angle[2])
            .sqrt();
        let (ax, ay, az) = if len > 1e-6 {
            (axis_angle[0] / len, axis_angle[1] / len, axis_angle[2] / len)
        } else {
            (0.0, 0.0, 1.0)
        };
        let (sn, cs) = axis_angle[3].sin_cos();
        let omc = 1.0 - cs;

        let r00 = (cs + ax * ax * omc) * s[0];
        let r10 = (ax * ay * omc - az * sn) * s[1];
        let r20 = (ax * az * omc + ay * sn) * s[2];

        let r01 = (ay * ax * omc + az * sn) * s[0];
        let r11 = (cs + ay * ay * omc) * s[1];
        let r21 = (ay * az * omc - ax * sn) * s[2];

        let r02 = (az * ax * omc - ay * sn) * s[0];
        let r12 = (az * ay * omc + ax * sn) * s[1];
        let r22 = (cs + az * az * omc) * s[2];

        Self([
            [r00, r01, r02, 0.0],
            [r10, r11, r12, 0.0],
            [r20, r21, r22, 0.0],
            [t[0], t[1], t[2], 1.0],
        ])
    }

    fn transform_pt(&self, p: [f32; 3]) -> [f32; 3] {
        [
            self.0[0][0] * p[0] + self.0[1][0] * p[1] + self.0[2][0] * p[2] + self.0[3][0],
            self.0[0][1] * p[0] + self.0[1][1] * p[1] + self.0[2][1] * p[2] + self.0[3][1],
            self.0[0][2] * p[0] + self.0[1][2] * p[1] + self.0[2][2] * p[2] + self.0[3][2],
        ]
    }

    fn perspective(fov_y_rad: f32, aspect: f32, z_near: f32, z_far: f32) -> Self {
        let f = 1.0 / (0.5 * fov_y_rad).tan();
        let nf = 1.0 / (z_near - z_far);
        Self([
            [f / aspect.max(0.1), 0.0, 0.0, 0.0],
            [0.0, f, 0.0, 0.0],
            [0.0, 0.0, (z_far + z_near) * nf, -1.0],
            [0.0, 0.0, (2.0 * z_far * z_near) * nf, 0.0],
        ])
    }

    fn look_at(eye: [f32; 3], center: [f32; 3], up: [f32; 3]) -> Self {
        let f = normalize3([center[0] - eye[0], center[1] - eye[1], center[2] - eye[2]]);
        let s = normalize3(cross3(f, up));
        let u = cross3(s, f);
        Self([
            [s[0], u[0], -f[0], 0.0],
            [s[1], u[1], -f[1], 0.0],
            [s[2], u[2], -f[2], 0.0],
            [-dot3(s, eye), -dot3(u, eye), dot3(f, eye), 1.0],
        ])
    }
}

#[inline]
fn cross3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[inline]
fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
fn normalize3(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l > 1e-8 {
        [v[0] / l, v[1] / l, v[2] / l]
    } else {
        [0.0, 0.0, 1.0]
    }
}

#[inline]
fn tri_normal(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> [f32; 3] {
    normalize3(cross3(
        [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
        [c[0] - a[0], c[1] - a[1], c[2] - a[2]],
    ))
}

/// Fast zero-dependency VRML 2.0 (`#VRML V2.0 utf8`) parser tailored for KiCad `.3dshapes/*.wrl` libraries.
fn parse_vrml2_meshes(src: &str) -> Vec<RawTri3D> {
    let mut tokens: Vec<&str> = Vec::with_capacity(src.len() / 5);
    let bytes = src.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'#' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
        } else if b.is_ascii_whitespace() || b == b',' {
            i += 1;
        } else if matches!(b, b'{' | b'}' | b'[' | b']') {
            tokens.push(&src[i..i + 1]);
            i += 1;
        } else {
            let start = i;
            while i < bytes.len()
                && !bytes[i].is_ascii_whitespace()
                && !matches!(bytes[i], b',' | b'{' | b'}' | b'[' | b']' | b'#')
            {
                i += 1;
            }
            tokens.push(&src[start..i]);
        }
    }

    let mut materials: HashMap<String, VrmlMaterial> = HashMap::new();
    let mut out: Vec<RawTri3D> = Vec::new();
    let mut cursor = 0usize;
    while cursor < tokens.len() {
        parse_vrml_node(&tokens, &mut cursor, Mat4::IDENTITY, &mut materials, &mut out);
    }
    out
}

fn skip_vrml_block(tokens: &[&str], cur: &mut usize) {
    if *cur >= tokens.len() {
        return;
    }
    let open = tokens[*cur];
    if open == "{" || open == "[" {
        let close = if open == "{" { "}" } else { "]" };
        let mut depth = 1i32;
        *cur += 1;
        while *cur < tokens.len() && depth > 0 {
            if tokens[*cur] == open {
                depth += 1;
            } else if tokens[*cur] == close {
                depth -= 1;
            }
            *cur += 1;
        }
    } else {
        *cur += 1;
    }
}

fn parse_f32(tokens: &[&str], cur: &mut usize, default: f32) -> f32 {
    if *cur < tokens.len() {
        if let Ok(v) = tokens[*cur].parse::<f32>() {
            *cur += 1;
            return v;
        }
    }
    default
}

fn parse_vrml_node(
    tokens: &[&str],
    cur: &mut usize,
    parent_xform: Mat4,
    materials: &mut HashMap<String, VrmlMaterial>,
    out: &mut Vec<RawTri3D>,
) {
    if *cur >= tokens.len() {
        return;
    }
    let tok = tokens[*cur];
    if tok == "DEF" && *cur + 2 < tokens.len() {
        *cur += 2; // skip DEF <name>
        parse_vrml_node(tokens, cur, parent_xform, materials, out);
        return;
    }

    if tok == "Transform" || tok == "Group" {
        *cur += 1;
        if *cur >= tokens.len() || tokens[*cur] != "{" {
            return;
        }
        *cur += 1;
        let mut trans = [0.0_f32; 3];
        let mut rot = [0.0_f32, 0.0, 1.0, 0.0];
        let mut scale = [1.0_f32, 1.0, 1.0];

        while *cur < tokens.len() && tokens[*cur] != "}" {
            match tokens[*cur] {
                "translation" => {
                    *cur += 1;
                    trans = [
                        parse_f32(tokens, cur, 0.0),
                        parse_f32(tokens, cur, 0.0),
                        parse_f32(tokens, cur, 0.0),
                    ];
                }
                "rotation" => {
                    *cur += 1;
                    rot = [
                        parse_f32(tokens, cur, 0.0),
                        parse_f32(tokens, cur, 0.0),
                        parse_f32(tokens, cur, 1.0),
                        parse_f32(tokens, cur, 0.0),
                    ];
                }
                "scale" => {
                    *cur += 1;
                    scale = [
                        parse_f32(tokens, cur, 1.0),
                        parse_f32(tokens, cur, 1.0),
                        parse_f32(tokens, cur, 1.0),
                    ];
                }
                "children" => {
                    *cur += 1;
                    let child_xform = parent_xform.mul(Mat4::from_trs(trans, rot, scale));
                    if *cur < tokens.len() && tokens[*cur] == "[" {
                        *cur += 1;
                        while *cur < tokens.len() && tokens[*cur] != "]" {
                            parse_vrml_node(tokens, cur, child_xform, materials, out);
                        }
                        if *cur < tokens.len() && tokens[*cur] == "]" {
                            *cur += 1;
                        }
                    } else {
                        parse_vrml_node(tokens, cur, child_xform, materials, out);
                    }
                }
                _ => {
                    *cur += 1;
                    if *cur < tokens.len() && (tokens[*cur] == "{" || tokens[*cur] == "[") {
                        skip_vrml_block(tokens, cur);
                    }
                }
            }
        }
        if *cur < tokens.len() && tokens[*cur] == "}" {
            *cur += 1;
        }
        return;
    }

    if tok == "Shape" {
        *cur += 1;
        if *cur >= tokens.len() || tokens[*cur] != "{" {
            return;
        }
        *cur += 1;
        let mut mat = VrmlMaterial::default();
        let mut pts: Vec<[f32; 3]> = Vec::new();
        let mut indices: Vec<i32> = Vec::new();

        while *cur < tokens.len() && tokens[*cur] != "}" {
            match tokens[*cur] {
                "appearance" => {
                    *cur += 1;
                    mat = parse_vrml_appearance(tokens, cur, materials);
                }
                "geometry" => {
                    *cur += 1;
                    parse_vrml_geometry(tokens, cur, &mut pts, &mut indices);
                }
                _ => {
                    *cur += 1;
                    if *cur < tokens.len() && (tokens[*cur] == "{" || tokens[*cur] == "[") {
                        skip_vrml_block(tokens, cur);
                    }
                }
            }
        }
        if *cur < tokens.len() && tokens[*cur] == "}" {
            *cur += 1;
        }

        if !pts.is_empty() && !indices.is_empty() {
            let xpts: Vec<[f32; 3]> = pts.into_iter().map(|p| parent_xform.transform_pt(p)).collect();
            let mut face: Vec<usize> = Vec::with_capacity(8);
            for idx in indices {
                if idx < 0 {
                    if face.len() >= 3 {
                        let p0 = xpts[face[0]];
                        for k in 1..(face.len() - 1) {
                            let p1 = xpts[face[k]];
                            let p2 = xpts[face[k + 1]];
                            out.push(RawTri3D {
                                verts: [p0, p1, p2],
                                mat,
                            });
                        }
                    }
                    face.clear();
                } else if (idx as usize) < xpts.len() {
                    face.push(idx as usize);
                }
            }
            if face.len() >= 3 {
                let p0 = xpts[face[0]];
                for k in 1..(face.len() - 1) {
                    let p1 = xpts[face[k]];
                    let p2 = xpts[face[k + 1]];
                    out.push(RawTri3D {
                        verts: [p0, p1, p2],
                        mat,
                    });
                }
            }
        }
        return;
    }

    *cur += 1;
    if *cur < tokens.len() && (tokens[*cur] == "{" || tokens[*cur] == "[") {
        skip_vrml_block(tokens, cur);
    }
}

fn parse_vrml_appearance(
    tokens: &[&str],
    cur: &mut usize,
    materials: &mut HashMap<String, VrmlMaterial>,
) -> VrmlMaterial {
    let mut mat = VrmlMaterial::default();
    if *cur < tokens.len() && tokens[*cur] == "USE" {
        *cur += 1;
        if *cur < tokens.len() {
            if let Some(m) = materials.get(tokens[*cur]) {
                mat = *m;
            }
            *cur += 1;
        }
        return mat;
    }
    if *cur < tokens.len() && tokens[*cur] == "DEF" && *cur + 2 < tokens.len() {
        *cur += 2;
    }
    if *cur >= tokens.len() || tokens[*cur] != "Appearance" {
        skip_vrml_block(tokens, cur);
        return mat;
    }
    *cur += 1;
    if *cur >= tokens.len() || tokens[*cur] != "{" {
        return mat;
    }
    *cur += 1;

    while *cur < tokens.len() && tokens[*cur] != "}" {
        if tokens[*cur] == "material" {
            *cur += 1;
            if *cur < tokens.len() && tokens[*cur] == "USE" {
                *cur += 1;
                if *cur < tokens.len() {
                    if let Some(m) = materials.get(tokens[*cur]) {
                        mat = *m;
                    }
                    *cur += 1;
                }
            } else {
                let mut def_name: Option<String> = None;
                if *cur < tokens.len() && tokens[*cur] == "DEF" && *cur + 1 < tokens.len() {
                    def_name = Some(tokens[*cur + 1].to_string());
                    *cur += 2;
                }
                if *cur < tokens.len() && tokens[*cur] == "Material" {
                    *cur += 1;
                    if *cur < tokens.len() && tokens[*cur] == "{" {
                        *cur += 1;
                        while *cur < tokens.len() && tokens[*cur] != "}" {
                            match tokens[*cur] {
                                "diffuseColor" => {
                                    *cur += 1;
                                    let r = parse_f32(tokens, cur, 0.25);
                                    let g = parse_f32(tokens, cur, 0.25);
                                    let b = parse_f32(tokens, cur, 0.25);
                                    // Lift near-black VRML plastic/epoxy bodies to satin charcoal so every pin cavity & chamfer is crisp
                                    mat.diffuse = if r + g + b < 0.26 {
                                        [r.max(0.18), g.max(0.19), b.max(0.22)]
                                    } else {
                                        [r, g, b]
                                    };
                                }
                                "specularColor" => {
                                    *cur += 1;
                                    let sr = parse_f32(tokens, cur, 0.2);
                                    let sg = parse_f32(tokens, cur, 0.2);
                                    let sb = parse_f32(tokens, cur, 0.2);
                                    mat.specular = ((sr + sg + sb) / 3.0).clamp(0.08, 0.95);
                                }
                                "shininess" => {
                                    *cur += 1;
                                    let sh = parse_f32(tokens, cur, 0.25);
                                    mat.shininess = (sh * 96.0).clamp(8.0, 128.0);
                                }
                                _ => {
                                    *cur += 1;
                                }
                            }
                        }
                        if *cur < tokens.len() && tokens[*cur] == "}" {
                            *cur += 1;
                        }
                    }
                }
                if let Some(name) = def_name {
                    materials.insert(name, mat);
                }
            }
        } else {
            *cur += 1;
            if *cur < tokens.len() && (tokens[*cur] == "{" || tokens[*cur] == "[") {
                skip_vrml_block(tokens, cur);
            }
        }
    }
    if *cur < tokens.len() && tokens[*cur] == "}" {
        *cur += 1;
    }
    mat
}

fn parse_vrml_geometry(
    tokens: &[&str],
    cur: &mut usize,
    pts: &mut Vec<[f32; 3]>,
    indices: &mut Vec<i32>,
) {
    if *cur < tokens.len() && tokens[*cur] == "DEF" && *cur + 2 < tokens.len() {
        *cur += 2;
    }
    if *cur >= tokens.len() || tokens[*cur] != "IndexedFaceSet" {
        skip_vrml_block(tokens, cur);
        return;
    }
    *cur += 1;
    if *cur >= tokens.len() || tokens[*cur] != "{" {
        return;
    }
    *cur += 1;

    while *cur < tokens.len() && tokens[*cur] != "}" {
        match tokens[*cur] {
            "coord" => {
                *cur += 1;
                if *cur < tokens.len() && tokens[*cur] == "DEF" && *cur + 2 < tokens.len() {
                    *cur += 2;
                }
                if *cur < tokens.len() && tokens[*cur] == "Coordinate" {
                    *cur += 1;
                    if *cur < tokens.len() && tokens[*cur] == "{" {
                        *cur += 1;
                        while *cur < tokens.len() && tokens[*cur] != "}" {
                            if tokens[*cur] == "point" {
                                *cur += 1;
                                if *cur < tokens.len() && tokens[*cur] == "[" {
                                    *cur += 1;
                                    while *cur < tokens.len() && tokens[*cur] != "]" {
                                        if let Ok(x) = tokens[*cur].parse::<f32>() {
                                            *cur += 1;
                                            let y = parse_f32(tokens, cur, 0.0);
                                            let z = parse_f32(tokens, cur, 0.0);
                                            pts.push([x, y, z]);
                                        } else {
                                            *cur += 1;
                                        }
                                    }
                                    if *cur < tokens.len() && tokens[*cur] == "]" {
                                        *cur += 1;
                                    }
                                }
                            } else {
                                *cur += 1;
                            }
                        }
                        if *cur < tokens.len() && tokens[*cur] == "}" {
                            *cur += 1;
                        }
                    }
                } else {
                    skip_vrml_block(tokens, cur);
                }
            }
            "coordIndex" => {
                *cur += 1;
                if *cur < tokens.len() && tokens[*cur] == "[" {
                    *cur += 1;
                    while *cur < tokens.len() && tokens[*cur] != "]" {
                        if let Ok(idx) = tokens[*cur].parse::<i32>() {
                            indices.push(idx);
                        }
                        *cur += 1;
                    }
                    if *cur < tokens.len() && tokens[*cur] == "]" {
                        *cur += 1;
                    }
                }
            }
            _ => {
                *cur += 1;
                if *cur < tokens.len() && (tokens[*cur] == "{" || tokens[*cur] == "[") {
                    skip_vrml_block(tokens, cur);
                }
            }
        }
    }
    if *cur < tokens.len() && tokens[*cur] == "}" {
        *cur += 1;
    }
}

// ============================================================================
// Complete 3D PCB Assembly Mesh Builder (Real VRML 2.0 + Multi-Part Procedural + Multi-Layer Substrate)
// ============================================================================

pub fn build_pcb_3d_scene_vertices(engine: &Engine, selected_refs: &std::collections::BTreeSet<String>) -> Vec<GpuVertex3D> {
    let pcb = &engine.pcb;
    let bb = pcb.outline_bbox();
    let center = bb.center();
    let thick = pcb.thickness_mm.max(0.4) as f32;
    let mut verts: Vec<GpuVertex3D> = Vec::with_capacity(120_000);

    // Coordinate system for 3D Studio:
    // X = board_x - center.x (mm, right)
    // Y = -(board_y - center.y) (mm, up in board plane)
    // Z = height in mm (0.0 = bottom mask, `thick` = top mask)
    let to_3d_xy = |p: V2| -> (f32, f32) {
        ((p.x - center.x) as f32, -(p.y - center.y) as f32)
    };

    let (mask_rgb, mask_spec, mask_shine) = match pcb.stackup.solder_mask_color.to_ascii_lowercase().as_str() {
        s if s.contains("black") => ([0.08, 0.09, 0.10], 0.26, 28.0),
        s if s.contains("blue") => ([0.05, 0.20, 0.45], 0.46, 48.0),
        s if s.contains("red") => ([0.48, 0.07, 0.08], 0.46, 48.0),
        s if s.contains("purple") => ([0.22, 0.08, 0.39], 0.44, 44.0),
        s if s.contains("white") => ([0.86, 0.85, 0.82], 0.38, 40.0),
        _ => ([0.035, 0.24, 0.125], 0.46, 52.0), // Deep emerald solder mask over bare FR4 gap
    };
    let fr4_edge = [0.68, 0.57, 0.29];
    // Distinct lighter copper-under-soldermask relief so traces & copper pours read clearly in 3D
    let copper_masked = [
        (mask_rgb[0] * 0.78 + 0.11_f32).min(1.0),
        (mask_rgb[1] * 1.18 + 0.13_f32).min(1.0),
        (mask_rgb[2] * 0.92 + 0.08_f32).min(1.0),
    ];
    let trace_masked = [
        (copper_masked[0] + 0.045_f32).min(1.0),
        (copper_masked[1] + 0.065_f32).min(1.0),
        (copper_masked[2] + 0.035_f32).min(1.0),
    ];
    let contact_shadow_rgb = [
        mask_rgb[0] * 0.42,
        mask_rgb[1] * 0.42,
        mask_rgb[2] * 0.42,
    ];
    let pad_finish = if pcb.stackup.surface_finish.to_ascii_uppercase().contains("HASL") {
        ([0.80, 0.82, 0.85], 0.88, 82.0)
    } else {
        ([0.92, 0.76, 0.34], 0.90, 88.0) // Bright ENIG Gold
    };
    let silk_col = if pcb.stackup.solder_mask_color.to_ascii_lowercase().contains("white") {
        [0.12, 0.13, 0.15]
    } else {
        [0.96, 0.95, 0.90]
    };

    // 1. Subtle Studio Reference Grid Plane at Z = -2.8 mm
    let grid_half = (bb.width().max(bb.height()) as f32 * 0.85).max(40.0);
    let grid_step = 10.0_f32;
    let mut g = -grid_half;
    while g <= grid_half {
        push_flat_ribbon(&mut verts, [g, -grid_half], [g, grid_half], -2.8, 0.14, [0.22, 0.25, 0.30], 0.05, 8.0, true);
        push_flat_ribbon(&mut verts, [-grid_half, g], [grid_half, g], -2.8, 0.14, [0.22, 0.25, 0.30], 0.05, 8.0, true);
        g += grid_step;
    }

    // 2. Extruded PCB FR4 Core + Top & Bottom Solder Mask Skins
    let board_poly = extract_board_outline_polygon(pcb, bb);
    let board_tris = triangulate_polygon(&board_poly);
    for tri in &board_tris {
        let p0 = to_3d_xy(board_poly[tri[0] as usize]);
        let p1 = to_3d_xy(board_poly[tri[1] as usize]);
        let p2 = to_3d_xy(board_poly[tri[2] as usize]);
        // Top solder mask (+Z)
        push_tri(
            &mut verts,
            [p0.0, p0.1, thick],
            [p2.0, p2.1, thick],
            [p1.0, p1.1, thick],
            [0.0, 0.0, 1.0],
            mask_rgb,
            mask_spec,
            mask_shine,
        );
        // Bottom solder mask (-Z)
        push_tri(
            &mut verts,
            [p0.0, p0.1, 0.0],
            [p1.0, p1.1, 0.0],
            [p2.0, p2.1, 0.0],
            [0.0, 0.0, -1.0],
            mask_rgb,
            mask_spec,
            mask_shine,
        );
    }
    // FR4 milled perimeter edge walls
    for i in 0..board_poly.len() {
        let a = to_3d_xy(board_poly[i]);
        let b = to_3d_xy(board_poly[(i + 1) % board_poly.len()]);
        let dx = b.0 - a.0;
        let dy = b.1 - a.1;
        let n = normalize3([dy, -dx, 0.0]);
        push_quad(
            &mut verts,
            [a.0, a.1, 0.0],
            [b.0, b.1, 0.0],
            [b.0, b.1, thick],
            [a.0, a.1, thick],
            n,
            fr4_edge,
            0.15,
            16.0,
        );
    }

    // 3. Filled Copper Zones under Solder Mask (F.Cu & B.Cu) — overlap-free even-odd scanline mesh
    for z in &pcb.zones {
        if z.is_keepout {
            continue;
        }
        for fp in &z.filled_polygons {
            if fp.layer != "F.Cu" && fp.layer != "B.Cu" {
                continue;
            }
            let is_top = fp.layer == "F.Cu";
            let z_h = if is_top { thick + 0.012 } else { -0.012 };
            let n = if is_top { [0.0, 0.0, 1.0] } else { [0.0, 0.0, -1.0] };
            let (zpts, tris) = triangulate_zone_even_odd(&fp.pts);
            for tri in tris {
                let a = to_3d_xy(zpts[tri[0] as usize]);
                let b = to_3d_xy(zpts[tri[1] as usize]);
                let c = to_3d_xy(zpts[tri[2] as usize]);
                push_tri(&mut verts, [a.0, a.1, z_h], [c.0, c.1, z_h], [b.0, b.1, z_h], n, copper_masked, 0.50, 52.0);
            }
        }
    }

    // 4. Raised 3D Copper Tracks & Arcs (Top & Bottom) with beveled 3D thickness
    for t in &pcb.tracks {
        if t.layer != "F.Cu" && t.layer != "B.Cu" {
            continue;
        }
        let is_top = t.layer == "F.Cu";
        let z_h = if is_top { thick + 0.026 } else { -0.026 };
        let a = to_3d_xy(t.start);
        let b = to_3d_xy(t.end);
        push_extruded_ribbon(&mut verts, [a.0, a.1], [b.0, b.1], if is_top { thick } else { 0.0 }, z_h, t.width as f32, trace_masked, 0.56, 56.0);
    }
    for arc in &pcb.arcs {
        if arc.layer != "F.Cu" && arc.layer != "B.Cu" {
            continue;
        }
        let is_top = arc.layer == "F.Cu";
        let z_h = if is_top { thick + 0.026 } else { -0.026 };
        let pts = sample_3pt_arc(arc.start, arc.mid, arc.end, 16);
        for seg in pts.windows(2) {
            let a = to_3d_xy(seg[0]);
            let b = to_3d_xy(seg[1]);
            push_extruded_ribbon(&mut verts, [a.0, a.1], [b.0, b.1], if is_top { thick } else { 0.0 }, z_h, arc.width as f32, trace_masked, 0.56, 56.0);
        }
    }

    // 5. Vias with Plated Annular Rings & Drilled Barrels
    for v in &pcb.vias {
        let c = to_3d_xy(v.at);
        push_annular_pad_and_barrel(
            &mut verts,
            c,
            (v.size * 0.5) as f32,
            (v.drill * 0.5) as f32,
            thick,
            pad_finish.0,
            pad_finish.1,
            pad_finish.2,
        );
    }

    // 6. Footprint Pads, Drilled Holes, Silkscreen Graphics & Real 3D Models!
    let proj_dir = engine
        .project
        .pro_path
        .as_deref()
        .and_then(|p| p.parent())
        .or_else(|| pcb.path.as_deref().and_then(|p| p.parent()));

    for fp in &pcb.footprints {
        let is_sel = selected_refs.contains(&fp.reference);
        let pad_col = if is_sel {
            [0.25, 0.72, 1.0]
        } else {
            pad_finish.0
        };

        // Render exact rotated 3D extruded metallic pads (top cap + 3D perimeter side walls) + plated through-hole barrels
        for pad in &fp.pads {
            let on_top = pad.matches_copper_layer("F.Cu", fp.is_back());
            let on_bot = pad.matches_copper_layer("B.Cu", fp.is_back());
            let polys = fp.pad_world_polygons(pad, 0.0);
            for poly in &polys {
                let tris = triangulate_polygon(poly);
                for &is_top in &[true, false] {
                    if (is_top && !on_top) || (!is_top && !on_bot) {
                        continue;
                    }
                    let z0 = if is_top { thick } else { 0.0 };
                    let z_h = if is_top { thick + 0.052 } else { -0.052 };
                    let n = if is_top { [0.0, 0.0, 1.0] } else { [0.0, 0.0, -1.0] };
                    for tri in &tris {
                        let a = to_3d_xy(poly[tri[0] as usize]);
                        let b = to_3d_xy(poly[tri[1] as usize]);
                        let c = to_3d_xy(poly[tri[2] as usize]);
                        push_tri(
                            &mut verts,
                            [a.0, a.1, z_h],
                            [c.0, c.1, z_h],
                            [b.0, b.1, z_h],
                            n,
                            pad_col,
                            pad_finish.1,
                            pad_finish.2,
                        );
                    }
                    // Extruded 3D pad side walls for crisp metallic catchlights
                    for i in 0..poly.len() {
                        let a = to_3d_xy(poly[i]);
                        let b = to_3d_xy(poly[(i + 1) % poly.len()]);
                        let dx = b.0 - a.0;
                        let dy = b.1 - a.1;
                        if dx * dx + dy * dy < 1e-6 {
                            continue;
                        }
                        let sn = normalize3([dy, -dx, 0.0]);
                        let (zb, zt) = if z0 < z_h { (z0, z_h) } else { (z_h, z0) };
                        push_quad(
                            &mut verts,
                            [a.0, a.1, zb],
                            [b.0, b.1, zb],
                            [b.0, b.1, zt],
                            [a.0, a.1, zt],
                            sn,
                            pad_col,
                            pad_finish.1,
                            pad_finish.2,
                        );
                    }
                }
            }
            if let Some(d) = pad.drill {
                if d > 0.05 {
                    let c = to_3d_xy(fp.pad_board_pos(pad));
                    push_drill_barrel(&mut verts, c, (d * 0.5) as f32, thick, pad_col);
                }
            }
        }

        // Silkscreen graphics & reference designator on 3D PCB surface
        for g in &fp.graphics {
            if g.layer() != "F.SilkS" && g.layer() != "B.SilkS" {
                continue;
            }
            let is_top = g.layer() == "F.SilkS";
            let z_h = if is_top { thick + 0.040 } else { -0.040 };
            emit_3d_silkscreen_graphic(&mut verts, g, Some(fp), &to_3d_xy, z_h, is_top, silk_col);
        }

        if fp.dnp || fp.reference.starts_with("LOGO") {
            continue;
        }

        // Subtle ambient contact shadow under populated component body so parts look grounded on PCB
        let fbb = fp.board_bbox();
        if fbb.is_valid() && fbb.width() > 0.6 && fbb.height() > 0.6 && !fp.pads.is_empty() {
            let sc = to_3d_xy(fbb.center());
            let sw = (fbb.width() as f32 * 0.36).clamp(0.3, 18.0);
            let sh = (fbb.height() as f32 * 0.36).clamp(0.3, 18.0);
            let sz = if fp.is_back() { -0.016 } else { thick + 0.016 };
            let sn = if fp.is_back() { [0.0, 0.0, -1.0] } else { [0.0, 0.0, 1.0] };
            push_quad(
                &mut verts,
                [sc.0 - sw, sc.1 - sh, sz],
                [sc.0 + sw, sc.1 - sh, sz],
                [sc.0 + sw, sc.1 + sh, sz],
                [sc.0 - sw, sc.1 + sh, sz],
                sn,
                contact_shadow_rgb,
                0.05,
                8.0,
            );
        }

        // Try loading real KiCad `.wrl` VRML 2.0 3D model(s) first!
        let mut loaded_real_model = false;
        for mref in &fp.models_3d {
            let Some(resolved) = resolve_vrml_model_path(&engine.libraries, &mref.path, proj_dir) else {
                continue;
            };
            if let Some(raw_tris) = load_cached_vrml(&resolved) {
                if !raw_tris.is_empty() {
                    emit_transformed_vrml_model(
                        &mut verts,
                        &raw_tris,
                        mref,
                        fp,
                        center,
                        thick,
                        is_sel,
                    );
                    loaded_real_model = true;
                }
            }
        }

        // High-detail parametric multi-part 3D fallback if `.wrl` file is absent!
        if !loaded_real_model {
            emit_parametric_3d_package(&mut verts, fp, &to_3d_xy, thick, is_sel);
        }
    }

    // Board-level Silkscreen graphics & legends
    for g in &pcb.graphics {
        if g.layer() == "F.SilkS" || g.layer() == "B.SilkS" {
            let is_top = g.layer() == "F.SilkS";
            let z_h = if is_top { thick + 0.036 } else { -0.036 };
            emit_3d_silkscreen_graphic(&mut verts, g, None, &to_3d_xy, z_h, is_top, silk_col);
        }
    }

    verts
}

fn resolve_vrml_model_path(
    libs: &biruni_engine::library::LibraryManager,
    raw_path: &str,
    proj_dir: Option<&Path>,
) -> Option<PathBuf> {
    if let Some(p) = libs.resolve_3d_model_path(raw_path, proj_dir) {
        if p.extension().and_then(|s| s.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("wrl")) {
            return Some(p);
        }
        let wrl = p.with_extension("wrl");
        if wrl.exists() {
            return Some(wrl);
        }
    }
    None
}

fn emit_transformed_vrml_model(
    verts: &mut Vec<GpuVertex3D>,
    raw_tris: &[RawTri3D],
    mref: &Model3DRef,
    fp: &Footprint,
    board_center: V2,
    thick: f32,
    is_sel: bool,
) {
    // KiCad VRML units: 1 unit = 2.54 mm; offset is in mm; rotate is degrees (Rx, Ry, Rz) applied as Rz(-rz)*Ry(-ry)*Rx(-rx)
    let (srx, crx) = (-mref.rotate[0] as f32).to_radians().sin_cos();
    let (sry, cry) = (-mref.rotate[1] as f32).to_radians().sin_cos();
    let (srz, crz) = (-mref.rotate[2] as f32).to_radians().sin_cos();

    let rot_model = |mut v: [f32; 3]| -> [f32; 3] {
        // Rx
        let y1 = v[1] * crx - v[2] * srx;
        let z1 = v[1] * srx + v[2] * crx;
        v[1] = y1;
        v[2] = z1;
        // Ry
        let x2 = v[0] * cry + v[2] * sry;
        let z2 = -v[0] * sry + v[2] * cry;
        v[0] = x2;
        v[2] = z2;
        // Rz
        let x3 = v[0] * crz - v[1] * srz;
        let y3 = v[0] * srz + v[1] * crz;
        [x3, y3, v[2]]
    };

    let is_back = fp.is_back();
    let map_point = |p: [f32; 3]| -> [f32; 3] {
        let scaled = [
            p[0] * 2.54 * mref.scale[0] as f32,
            p[1] * 2.54 * mref.scale[1] as f32,
            p[2] * 2.54 * mref.scale[2] as f32,
        ];
        let r = rot_model(scaled);
        let mx = r[0] + mref.offset[0] as f32;
        let my = r[1] + mref.offset[1] as f32;
        let mz = r[2] + mref.offset[2] as f32;

        // Convert right-handed model local (+Y up) to KiCad footprint local (+Y down)
        let local_pcb = V2::new(mx as f64, -(my as f64));
        let board_pt = fp_local_to_board(local_pcb, fp.at, fp.rotation_deg, is_back);
        let wx = (board_pt.x - board_center.x) as f32;
        let wy = -((board_pt.y - board_center.y) as f32);
        let wz = if is_back { -mz } else { thick + mz };
        [wx, wy, wz]
    };

    for tri in raw_tris {
        let a = map_point(tri.verts[0]);
        let b = map_point(tri.verts[1]);
        let c = map_point(tri.verts[2]);
        let n = tri_normal(a, b, c);
        let col = if is_sel {
            [
                (tri.mat.diffuse[0] * 0.45 + 0.25).min(1.0),
                (tri.mat.diffuse[1] * 0.45 + 0.50).min(1.0),
                (tri.mat.diffuse[2] * 0.45 + 0.75).min(1.0),
            ]
        } else {
            tri.mat.diffuse
        };
        push_tri(verts, a, b, c, n, col, tri.mat.specular, tri.mat.shininess);
    }
}

/// Multi-part detailed parametric 3D component generator when external `.wrl` is unavailable.
fn emit_parametric_3d_package(
    verts: &mut Vec<GpuVertex3D>,
    fp: &Footprint,
    to_3d_xy: &impl Fn(V2) -> (f32, f32),
    thick: f32,
    is_sel: bool,
) {
    if fp.pads.is_empty() {
        return;
    }
    let fbb = fp.board_bbox();
    if !fbb.is_valid() || fbb.width() < 0.3 || fbb.height() < 0.3 {
        return;
    }
    let lib_up = fp.lib_id.to_ascii_uppercase();
    if lib_up.contains("MOUNTINGHOLE")
        || lib_up.contains("FIDUCIAL")
        || lib_up.contains("TESTPOINT")
        || lib_up.contains("PCB_TRACES")
        || lib_up.contains("SOLDERJUMPER")
    {
        return;
    }

    let z_base = if fp.is_back() { -0.05 } else { thick + 0.05 };
    let z_dir = if fp.is_back() { -1.0_f32 } else { 1.0_f32 };
    let tint = |rgb: [f32; 3]| -> [f32; 3] {
        if is_sel {
            [
                (rgb[0] * 0.4 + 0.22).min(1.0),
                (rgb[1] * 0.4 + 0.52).min(1.0),
                (rgb[2] * 0.4 + 0.80).min(1.0),
            ]
        } else {
            rgb
        }
    };

    let c_xy = to_3d_xy(fbb.center());
    let w = (fbb.width() as f32 * 0.82).max(0.8);
    let h = (fbb.height() as f32 * 0.82).max(0.8);

    let is_conn_ref = fp.reference.starts_with('J') || fp.reference.starts_with('P');

    // Case 0A: Miniature JST / Shrouded SMD Wire-to-Board Connector (e.g. JST-SH 1.0mm / JST-PH 2.0mm)
    if lib_up.contains("JST") {
        let sx = (w * 0.86).clamp(2.5, 16.0);
        let sy = (h * 0.84).clamp(2.5, 10.0);
        let jst_h = 2.95_f32;
        let wall = 0.35_f32;
        let housing = tint([0.88, 0.85, 0.78]); // Classic natural ivory JST nylon housing
        let z0 = z_base;
        let z1 = z_base + z_dir * jst_h;
        let z_in0 = z0 + z_dir * wall;
        let z_in1 = z1 - z_dir * wall;
        push_box_3d(verts, [c_xy.0 - sx * 0.5, c_xy.1 - sy * 0.5, z0], [c_xy.0 + sx * 0.5, c_xy.1 + sy * 0.5, z_in0], housing, 0.30, 28.0);
        push_box_3d(verts, [c_xy.0 - sx * 0.5, c_xy.1 - sy * 0.5, z_in1], [c_xy.0 + sx * 0.5, c_xy.1 + sy * 0.5, z1], housing, 0.30, 28.0);
        push_box_3d(verts, [c_xy.0 - sx * 0.5, c_xy.1 - sy * 0.5, z_in0], [c_xy.0 - sx * 0.5 + wall, c_xy.1 + sy * 0.5, z_in1], housing, 0.30, 28.0);
        push_box_3d(verts, [c_xy.0 + sx * 0.5 - wall, c_xy.1 - sy * 0.5, z_in0], [c_xy.0 + sx * 0.5, c_xy.1 + sy * 0.5, z_in1], housing, 0.30, 28.0);
        for pad in &fp.pads {
            let p = to_3d_xy(fp.pad_board_pos(pad));
            let pr = (pad.size.x.min(pad.size.y) as f32 * 0.28).clamp(0.12, 0.35);
            push_box_3d(verts, [p.0 - pr, p.1 - pr, z_base], [p.0 + pr, p.1 + pr, z_base + z_dir * 1.3], [0.84, 0.86, 0.89], 0.86, 82.0);
        }
        return;
    }

    // Case 0B: Hollow Metallic USB-A / USB-C Port Receptacle (only actual J*/P* USB connector footprints!)
    if is_conn_ref && lib_up.contains("USB") {
        let sx = (w * 0.94).max(6.5);
        let sy = (h * 0.94).max(7.5);
        let port_h = if lib_up.contains("USB_C") || lib_up.contains("TYPE-C") { 3.2_f32 } else { 5.6_f32 };
        let wall = 0.42_f32;
        let shell = tint([0.76, 0.79, 0.83]);
        let z0 = z_base;
        let z1 = z_base + z_dir * port_h;
        let z_in0 = z0 + z_dir * wall;
        let z_in1 = z1 - z_dir * wall;
        // Non-overlapping Bottom & Top stainless shield plates (zero Z-fighting!)
        push_box_3d(verts, [c_xy.0 - sx * 0.5, c_xy.1 - sy * 0.5, z0], [c_xy.0 + sx * 0.5, c_xy.1 + sy * 0.5, z_in0], shell, 0.88, 92.0);
        push_box_3d(verts, [c_xy.0 - sx * 0.5, c_xy.1 - sy * 0.5, z_in1], [c_xy.0 + sx * 0.5, c_xy.1 + sy * 0.5, z1], shell, 0.88, 92.0);
        // Left & Right shield walls + back wall strictly between z_in0 and z_in1
        push_box_3d(verts, [c_xy.0 - sx * 0.5, c_xy.1 - sy * 0.5, z_in0], [c_xy.0 - sx * 0.5 + wall, c_xy.1 + sy * 0.5, z_in1], shell, 0.88, 92.0);
        push_box_3d(verts, [c_xy.0 + sx * 0.5 - wall, c_xy.1 - sy * 0.5, z_in0], [c_xy.0 + sx * 0.5, c_xy.1 + sy * 0.5, z_in1], shell, 0.88, 92.0);
        push_box_3d(verts, [c_xy.0 - sx * 0.5 + wall, c_xy.1 - sy * 0.5, z_in0], [c_xy.0 + sx * 0.5 - wall, c_xy.1 - sy * 0.5 + wall * 1.4, z_in1], [0.12, 0.13, 0.15], 0.2, 16.0);
        // USB 3.0 blue internal insulator tongue + 4 gold contact fingers
        let tz0 = z0 + z_dir * (port_h * 0.42);
        let tz1 = z0 + z_dir * (port_h * 0.58);
        push_box_3d(
            verts,
            [c_xy.0 - sx * 0.36, c_xy.1 - sy * 0.40, tz0],
            [c_xy.0 + sx * 0.36, c_xy.1 + sy * 0.38, tz1],
            tint([0.12, 0.38, 0.78]),
            0.35,
            32.0,
        );
        for k in 0..4 {
            let t = (k as f32 - 1.5) * (sx * 0.17);
            push_box_3d(
                verts,
                [c_xy.0 + t - sx * 0.045, c_xy.1 - sy * 0.35, tz1],
                [c_xy.0 + t + sx * 0.045, c_xy.1 + sy * 0.34, tz1 + z_dir * 0.14],
                [0.94, 0.78, 0.32],
                0.92,
                96.0,
            );
        }
        return;
    }

    // Case 1: TO-220 Regulator / Power Transistor (e.g. U3 L7805 with drilled heatsink tab!)
    if lib_up.contains("TO-220") {
        let horiz = lib_up.contains("HORIZONTAL");
        if horiz {
            push_box_3d(
                verts,
                [c_xy.0 - w * 0.46, c_xy.1 - h * 0.46, z_base],
                [c_xy.0 + w * 0.46, c_xy.1 + h * 0.46, z_base + z_dir * 1.25],
                tint([0.76, 0.79, 0.83]),
                0.88,
                88.0,
            );
            // Drilled 3.6mm mounting hole ring on TO-220 heatsink tab
            push_cylinder_z(
                verts,
                (c_xy.0, c_xy.1 + h * 0.28),
                1.65,
                z_base,
                z_base + z_dir * 1.30,
                [0.09, 0.11, 0.13],
                0.10,
                12.0,
                18,
            );
            push_box_3d(
                verts,
                [c_xy.0 - w * 0.42, c_xy.1 - h * 0.24, z_base + z_dir * 1.25],
                [c_xy.0 + w * 0.42, c_xy.1 + h * 0.16, z_base + z_dir * 4.5],
                tint([0.19, 0.20, 0.23]),
                0.34,
                36.0,
            );
        } else {
            push_box_3d(
                verts,
                [c_xy.0 - w * 0.45, c_xy.1 + h * 0.18, z_base],
                [c_xy.0 + w * 0.45, c_xy.1 + h * 0.34, z_base + z_dir * 14.2],
                tint([0.76, 0.79, 0.83]),
                0.88,
                88.0,
            );
            push_box_3d(
                verts,
                [c_xy.0 - w * 0.45, c_xy.1 - h * 0.32, z_base + z_dir * 2.0],
                [c_xy.0 + w * 0.45, c_xy.1 + h * 0.18, z_base + z_dir * 10.8],
                tint([0.19, 0.20, 0.23]),
                0.34,
                36.0,
            );
        }
        for pad in &fp.pads {
            let p = to_3d_xy(fp.pad_board_pos(pad));
            push_cylinder_z(verts, p, 0.34, z_base - z_dir * 1.8, z_base + z_dir * 2.3, tint([0.82, 0.84, 0.87]), 0.86, 80.0, 12);
        }
        return;
    }

    // Case 1B: Tactile Pushbutton Switch (`SW*`)
    if fp.reference.starts_with("SW") || lib_up.contains("SW_PUSH") || lib_up.contains("TACT") {
        let bw = (w * 0.76).clamp(3.0, 7.0);
        let bh = (h * 0.76).clamp(3.0, 7.0);
        push_box_3d(
            verts,
            [c_xy.0 - bw * 0.5, c_xy.1 - bh * 0.5, z_base],
            [c_xy.0 + bw * 0.5, c_xy.1 + bh * 0.5, z_base + z_dir * 2.4],
            tint([0.20, 0.21, 0.24]),
            0.30,
            28.0,
        );
        push_box_3d(
            verts,
            [c_xy.0 - bw * 0.46, c_xy.1 - bh * 0.46, z_base + z_dir * 2.4],
            [c_xy.0 + bw * 0.46, c_xy.1 + bh * 0.46, z_base + z_dir * 2.65],
            [0.78, 0.80, 0.84],
            0.88,
            84.0,
        );
        push_cylinder_z(
            verts,
            c_xy,
            (bw.min(bh) * 0.28).max(1.0),
            z_base + z_dir * 2.65,
            z_base + z_dir * 4.2,
            tint([0.85, 0.26, 0.20]),
            0.45,
            40.0,
            18,
        );
        return;
    }

    // Case 1C: Metallic Crystal / Oscillator Can (`Y*` / `X*` / `CRYSTAL`)
    if fp.reference.starts_with('Y') || fp.reference.starts_with('X') || lib_up.contains("CRYSTAL") {
        let cw = (w * 0.82).max(2.0);
        let ch = (h * 0.72).max(1.6);
        push_box_3d(
            verts,
            [c_xy.0 - cw * 0.5, c_xy.1 - ch * 0.5, z_base + z_dir * 0.2],
            [c_xy.0 + cw * 0.5, c_xy.1 + ch * 0.5, z_base + z_dir * 3.4],
            tint([0.80, 0.82, 0.86]),
            0.90,
            92.0,
        );
        return;
    }

    // Case 2: THT Domed LED (`LED` in footprint or `D` with 2 through-hole pins & compact circular footprint)
    if lib_up.contains("LED") && fp.pads.iter().any(|p| p.drill.is_some()) {
        let val_up = fp.value.to_ascii_uppercase();
        let led_col = if val_up.contains("GREEN") {
            [0.14, 0.76, 0.24]
        } else if val_up.contains("YELLOW") || val_up.contains("AMBER") {
            [0.92, 0.74, 0.08]
        } else if val_up.contains("BLUE") {
            [0.14, 0.42, 0.92]
        } else {
            [0.86, 0.14, 0.12]
        };
        let rad = (w.min(h) * 0.44).clamp(1.4, 2.6);
        push_cylinder_z(verts, c_xy, rad * 1.12, z_base + z_dir * 0.8, z_base + z_dir * 1.6, tint(led_col), 0.75, 88.0, 20);
        push_cylinder_z(verts, c_xy, rad, z_base + z_dir * 1.6, z_base + z_dir * 6.2, tint(led_col), 0.75, 88.0, 20);
        push_dome_z(verts, c_xy, rad, z_base + z_dir * 6.2, z_dir, tint(led_col), 0.82, 96.0);
        for pad in &fp.pads {
            let p = to_3d_xy(fp.pad_board_pos(pad));
            push_cylinder_z(verts, p, 0.25, z_base - z_dir * 1.6, z_base + z_dir * 1.2, [0.80, 0.82, 0.84], 0.8, 72.0, 8);
        }
        return;
    }

    // Case 3: Radial Cylindrical Electrolytic Capacitor or Vertical Inductor
    if (fp.reference.starts_with('C') || fp.reference.starts_with('L'))
        && (lib_up.contains("RADIAL") || lib_up.contains("DISC") || (w - h).abs() < 1.5 && fp.pads.iter().any(|p| p.drill.is_some()))
    {
        let rad = (w.min(h) * 0.46).clamp(1.2, 6.0);
        let cyl_h = (rad * 2.2).clamp(4.0, 13.0);
        let sleeve_col = if fp.reference.starts_with('L') {
            [0.20, 0.22, 0.25]
        } else {
            [0.12, 0.20, 0.38]
        };
        push_cylinder_z(verts, c_xy, rad, z_base + z_dir * 0.5, z_base + z_dir * cyl_h, tint(sleeve_col), 0.42, 42.0, 22);
        push_cylinder_z(verts, c_xy, rad * 0.84, z_base + z_dir * cyl_h, z_base + z_dir * (cyl_h + 0.15), [0.80, 0.82, 0.85], 0.88, 90.0, 22);
        for pad in &fp.pads {
            let p = to_3d_xy(fp.pad_board_pos(pad));
            push_cylinder_z(verts, p, 0.26, z_base - z_dir * 1.5, z_base + z_dir * 0.8, [0.80, 0.82, 0.84], 0.8, 72.0, 8);
        }
        return;
    }

    // Case 4: 2-Pad SMD Passive ( Ceramic body + Metallic silver wrap-around terminations )
    if fp.pads.len() == 2 && fp.pads.iter().all(|p| p.drill.is_none()) {
        let p1 = to_3d_xy(fp.pad_board_pos(&fp.pads[0]));
        let p2 = to_3d_xy(fp.pad_board_pos(&fp.pads[1]));
        let body_col = if fp.reference.starts_with('C') {
            [0.52, 0.36, 0.22] // MLCC ceramic tan-brown
        } else if fp.reference.starts_with('D') {
            [0.18, 0.20, 0.22]
        } else {
            [0.10, 0.11, 0.13] // Thick-film dark resistor glaze
        };
        let smd_h = 0.65_f32;
        push_box_3d(
            verts,
            [c_xy.0 - w * 0.30, c_xy.1 - h * 0.34, z_base],
            [c_xy.0 + w * 0.30, c_xy.1 + h * 0.34, z_base + z_dir * smd_h],
            tint(body_col),
            0.30,
            32.0,
        );
        for ep in [p1, p2] {
            let ew = (fp.pads[0].size.x as f32 * 0.38).clamp(0.2, 1.2);
            let eh = (fp.pads[0].size.y as f32 * 0.42).clamp(0.2, 1.2);
            push_box_3d(
                verts,
                [ep.0 - ew, ep.1 - eh, z_base],
                [ep.0 + ew, ep.1 + eh, z_base + z_dir * (smd_h + 0.03)],
                [0.82, 0.84, 0.86],
                0.85,
                80.0,
            );
        }
        return;
    }

    // Case 5: Multi-Pin IC / Connector / Socket (Chamfered epoxy body + Pin-1 notch/marker + Gull-wing / THT metallic pins!)
    let is_conn = fp.reference.starts_with('J') || fp.reference.starts_with('P');
    let pkg_h = if is_conn {
        6.2_f32
    } else if fp.pads.iter().any(|p| p.drill.is_some()) {
        3.8_f32
    } else {
        1.55_f32
    };
    let body_sx = (w * 0.74).max(1.0);
    let body_sy = (h * 0.84).max(1.0);
    push_box_3d(
        verts,
        [c_xy.0 - body_sx * 0.5, c_xy.1 - body_sy * 0.5, z_base + z_dir * 0.30],
        [c_xy.0 + body_sx * 0.5, c_xy.1 + body_sy * 0.5, z_base + z_dir * (pkg_h - 0.18)],
        tint([0.20, 0.21, 0.24]),
        0.32,
        34.0,
    );
    // Stepped top chamfer cap so IC top face has crisp 3D edge bevel catchlight
    push_box_3d(
        verts,
        [c_xy.0 - body_sx * 0.46, c_xy.1 - body_sy * 0.46, z_base + z_dir * (pkg_h - 0.18)],
        [c_xy.0 + body_sx * 0.46, c_xy.1 + body_sy * 0.46, z_base + z_dir * pkg_h],
        tint([0.23, 0.24, 0.28]),
        0.36,
        38.0,
    );
    // Formed metallic gull-wing / THT leads for every pad
    for (idx, pad) in fp.pads.iter().enumerate() {
        let p = to_3d_xy(fp.pad_board_pos(pad));
        let lead_r = (pad.size.x.min(pad.size.y) as f32 * 0.25).clamp(0.13, 0.36);
        let z0 = if pad.drill.is_some() {
            z_base - z_dir * 1.6
        } else {
            z_base
        };
        let shoulder_z = z_base + z_dir * (pkg_h * 0.56);
        // Vertical knee + solder foot
        push_box_3d(
            verts,
            [p.0 - lead_r, p.1 - lead_r, z0],
            [p.0 + lead_r, p.1 + lead_r, shoulder_z],
            [0.83, 0.85, 0.88],
            0.88,
            84.0,
        );
        // Horizontal shoulder bridge from package side into vertical knee
        let bx = c_xy.0 + (p.0 - c_xy.0) * 0.62;
        let by = c_xy.1 + (p.1 - c_xy.1) * 0.62;
        push_extruded_ribbon(
            verts,
            [bx, by],
            [p.0, p.1],
            shoulder_z - z_dir * 0.16,
            shoulder_z,
            lead_r * 1.7,
            [0.84, 0.86, 0.89],
            0.88,
            84.0,
        );
        if idx == 0 {
            // High-contrast laser-marked Pin 1 dot on top of IC
            let mx = c_xy.0 + (p.0 - c_xy.0) * 0.52;
            let my = c_xy.1 + (p.1 - c_xy.1) * 0.52;
            push_cylinder_z(
                verts,
                (mx, my),
                0.38,
                z_base + z_dir * pkg_h,
                z_base + z_dir * (pkg_h + 0.08),
                [0.86, 0.86, 0.82],
                0.35,
                24.0,
                14,
            );
        }
    }
}

fn extract_board_outline_polygon(pcb: &biruni_engine::pcb::PcbBoard, fallback_bb: BBox) -> Vec<V2> {
    let mut segs: Vec<(V2, V2)> = Vec::new();
    for g in &pcb.graphics {
        if g.layer() != "Edge.Cuts" {
            continue;
        }
        match g {
            GraphicShape::Rect { start, end, .. } => {
                return vec![
                    *start,
                    V2::new(end.x, start.y),
                    *end,
                    V2::new(start.x, end.y),
                ];
            }
            GraphicShape::Poly { pts, .. } if pts.len() >= 3 => {
                return pts.clone();
            }
            GraphicShape::Line { start, end, .. } => {
                segs.push((*start, *end));
            }
            GraphicShape::Arc { start, mid, end, .. } => {
                let pts = sample_3pt_arc(*start, *mid, *end, 12);
                for w in pts.windows(2) {
                    segs.push((w[0], w[1]));
                }
            }
            _ => {}
        }
    }
    if segs.len() >= 3 {
        let mut chain = vec![segs[0].0, segs[0].1];
        let mut used = vec![false; segs.len()];
        used[0] = true;
        for _ in 1..segs.len() {
            let tail = *chain.last().unwrap();
            let mut found = None;
            for (idx, &(a, b)) in segs.iter().enumerate() {
                if used[idx] {
                    continue;
                }
                if tail.dist(a) < 0.15 {
                    found = Some((idx, b));
                    break;
                } else if tail.dist(b) < 0.15 {
                    found = Some((idx, a));
                    break;
                }
            }
            if let Some((idx, next_pt)) = found {
                used[idx] = true;
                if next_pt.dist(chain[0]) > 0.10 {
                    chain.push(next_pt);
                }
            } else {
                break;
            }
        }
        if chain.len() >= 3 {
            return chain;
        }
    }
    vec![
        fallback_bb.min,
        V2::new(fallback_bb.max.x, fallback_bb.min.y),
        fallback_bb.max,
        V2::new(fallback_bb.min.x, fallback_bb.max.y),
    ]
}

fn emit_3d_silkscreen_graphic(
    verts: &mut Vec<GpuVertex3D>,
    g: &GraphicShape,
    fp: Option<&Footprint>,
    to_3d_xy: &impl Fn(V2) -> (f32, f32),
    z_h: f32,
    is_top: bool,
    col: [f32; 3],
) {
    let map = |p: V2| -> V2 {
        if let Some(f) = fp {
            fp_local_to_board(p, f.at, f.rotation_deg, f.is_back())
        } else {
            p
        }
    };
    match g {
        GraphicShape::Line { start, end, width, .. } => {
            let a = to_3d_xy(map(*start));
            let b = to_3d_xy(map(*end));
            push_flat_ribbon(verts, [a.0, a.1], [b.0, b.1], z_h, (*width as f32).max(0.12), col, 0.15, 16.0, is_top);
        }
        GraphicShape::Rect { start, end, width, .. } => {
            let c1 = map(*start);
            let c2 = map(V2::new(end.x, start.y));
            let c3 = map(*end);
            let c4 = map(V2::new(start.x, end.y));
            for (p, q) in [(c1, c2), (c2, c3), (c3, c4), (c4, c1)] {
                let a = to_3d_xy(p);
                let b = to_3d_xy(q);
                push_flat_ribbon(verts, [a.0, a.1], [b.0, b.1], z_h, (*width as f32).max(0.12), col, 0.15, 16.0, is_top);
            }
        }
        GraphicShape::Circle { center, end, width, .. } => {
            let c = map(*center);
            let r = center.dist(*end);
            for i in 0..18 {
                let a0 = (i as f64 / 18.0) * std::f64::consts::TAU;
                let a1 = ((i + 1) as f64 / 18.0) * std::f64::consts::TAU;
                let p0 = to_3d_xy(V2::new(c.x + r * a0.cos(), c.y + r * a0.sin()));
                let p1 = to_3d_xy(V2::new(c.x + r * a1.cos(), c.y + r * a1.sin()));
                push_flat_ribbon(verts, [p0.0, p0.1], [p1.0, p1.1], z_h, (*width as f32).max(0.12), col, 0.15, 16.0, is_top);
            }
        }
        GraphicShape::Arc { start, mid, end, width, .. } => {
            let pts = sample_3pt_arc(map(*start), map(*mid), map(*end), 14);
            for seg in pts.windows(2) {
                let a = to_3d_xy(seg[0]);
                let b = to_3d_xy(seg[1]);
                push_flat_ribbon(verts, [a.0, a.1], [b.0, b.1], z_h, (*width as f32).max(0.12), col, 0.15, 16.0, is_top);
            }
        }
        GraphicShape::Text { text, at, angle_deg, size, hidden, .. } => {
            if *hidden || text.trim().is_empty() || text == "REF**" {
                return;
            }
            let world_at = map(*at);
            let segs = cad_vector_text_segments(text, world_at, size.clamp(0.6, 5.0), *angle_deg, !is_top, fp.is_some());
            let w = (*size as f32 * 0.15).clamp(0.12, 0.30);
            for (p, q) in segs {
                let a = to_3d_xy(p);
                let b = to_3d_xy(q);
                push_flat_ribbon(verts, [a.0, a.1], [b.0, b.1], z_h, w, col, 0.15, 16.0, is_top);
            }
        }
        _ => {}
    }
}

#[inline]
fn push_tri(
    verts: &mut Vec<GpuVertex3D>,
    a: [f32; 3],
    b: [f32; 3],
    c: [f32; 3],
    normal: [f32; 3],
    color: [f32; 3],
    specular: f32,
    shininess: f32,
) {
    for pos in [a, b, c] {
        verts.push(GpuVertex3D {
            pos,
            normal,
            color,
            specular,
            shininess,
        });
    }
}

#[inline]
fn push_quad(
    verts: &mut Vec<GpuVertex3D>,
    a: [f32; 3],
    b: [f32; 3],
    c: [f32; 3],
    d: [f32; 3],
    normal: [f32; 3],
    color: [f32; 3],
    specular: f32,
    shininess: f32,
) {
    push_tri(verts, a, b, c, normal, color, specular, shininess);
    push_tri(verts, a, c, d, normal, color, specular, shininess);
}

fn push_flat_ribbon(
    verts: &mut Vec<GpuVertex3D>,
    a: [f32; 2],
    b: [f32; 2],
    z: f32,
    width: f32,
    color: [f32; 3],
    specular: f32,
    shininess: f32,
    up_normal: bool,
) {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let len = (dx * dx + dy * dy).sqrt();
    if len < 1e-5 {
        return;
    }
    let hw = 0.5 * width;
    let nx = -dy / len * hw;
    let ny = dx / len * hw;
    let n = if up_normal { [0.0, 0.0, 1.0] } else { [0.0, 0.0, -1.0] };
    push_quad(
        verts,
        [a[0] - nx, a[1] - ny, z],
        [b[0] - nx, b[1] - ny, z],
        [b[0] + nx, b[1] + ny, z],
        [a[0] + nx, a[1] + ny, z],
        n,
        color,
        specular,
        shininess,
    );
}

fn push_extruded_ribbon(
    verts: &mut Vec<GpuVertex3D>,
    a: [f32; 2],
    b: [f32; 2],
    z_a: f32,
    z_b: f32,
    width: f32,
    color: [f32; 3],
    specular: f32,
    shininess: f32,
) {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let len = (dx * dx + dy * dy).sqrt();
    if len < 1e-5 {
        return;
    }
    let z0 = z_a.min(z_b);
    let z1 = z_a.max(z_b);
    let is_top = z_b >= z_a;
    let hw = 0.5 * width;
    let nx = -dy / len * hw;
    let ny = dx / len * hw;
    let side_n = [-dy / len, dx / len, 0.0];
    let neg_side_n = [dy / len, -dx / len, 0.0];

    let p0 = [a[0] - nx, a[1] - ny];
    let p1 = [b[0] - nx, b[1] - ny];
    let p2 = [b[0] + nx, b[1] + ny];
    let p3 = [a[0] + nx, a[1] + ny];

    if is_top {
        push_quad(verts, [p0[0], p0[1], z1], [p1[0], p1[1], z1], [p2[0], p2[1], z1], [p3[0], p3[1], z1], [0.0, 0.0, 1.0], color, specular, shininess);
    } else {
        push_quad(verts, [p3[0], p3[1], z0], [p2[0], p2[1], z0], [p1[0], p1[1], z0], [p0[0], p0[1], z0], [0.0, 0.0, -1.0], color, specular, shininess);
    }
    // Left & right 3D ribbon bevel walls
    push_quad(verts, [p0[0], p0[1], z0], [p1[0], p1[1], z0], [p1[0], p1[1], z1], [p0[0], p0[1], z1], neg_side_n, color, specular, shininess);
    push_quad(verts, [p2[0], p2[1], z0], [p3[0], p3[1], z0], [p3[0], p3[1], z1], [p2[0], p2[1], z1], side_n, color, specular, shininess);
}

fn push_box_3d(
    verts: &mut Vec<GpuVertex3D>,
    min_p: [f32; 3],
    max_p: [f32; 3],
    color: [f32; 3],
    specular: f32,
    shininess: f32,
) {
    let x0 = min_p[0].min(max_p[0]);
    let x1 = min_p[0].max(max_p[0]);
    let y0 = min_p[1].min(max_p[1]);
    let y1 = min_p[1].max(max_p[1]);
    let z0 = min_p[2].min(max_p[2]);
    let z1 = min_p[2].max(max_p[2]);

    push_quad(verts, [x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1], [0.0, 0.0, 1.0], color, specular, shininess);
    push_quad(verts, [x0, y1, z0], [x1, y1, z0], [x1, y0, z0], [x0, y0, z0], [0.0, 0.0, -1.0], color, specular, shininess);
    push_quad(verts, [x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1], [0.0, -1.0, 0.0], color, specular, shininess);
    push_quad(verts, [x1, y1, z0], [x0, y1, z0], [x0, y1, z1], [x1, y1, z1], [0.0, 1.0, 0.0], color, specular, shininess);
    push_quad(verts, [x0, y1, z0], [x0, y0, z0], [x0, y0, z1], [x0, y1, z1], [-1.0, 0.0, 0.0], color, specular, shininess);
    push_quad(verts, [x1, y0, z0], [x1, y1, z0], [x1, y1, z1], [x1, y0, z1], [1.0, 0.0, 0.0], color, specular, shininess);
}

fn push_cylinder_z(
    verts: &mut Vec<GpuVertex3D>,
    center: (f32, f32),
    radius: f32,
    z_a: f32,
    z_b: f32,
    color: [f32; 3],
    specular: f32,
    shininess: f32,
    sides: usize,
) {
    let z0 = z_a.min(z_b);
    let z1 = z_a.max(z_b);
    let sides = sides.max(8);
    for i in 0..sides {
        let a0 = (i as f32 / sides as f32) * std::f32::consts::TAU;
        let a1 = ((i + 1) as f32 / sides as f32) * std::f32::consts::TAU;
        let (s0, c0) = a0.sin_cos();
        let (s1, c1) = a1.sin_cos();
        let p0 = [center.0 + radius * c0, center.1 + radius * s0];
        let p1 = [center.0 + radius * c1, center.1 + radius * s1];
        let n = normalize3([c0 + c1, s0 + s1, 0.0]);
        push_quad(
            verts,
            [p0[0], p0[1], z0],
            [p1[0], p1[1], z0],
            [p1[0], p1[1], z1],
            [p0[0], p0[1], z1],
            n,
            color,
            specular,
            shininess,
        );
        push_tri(
            verts,
            [center.0, center.1, z1],
            [p0[0], p0[1], z1],
            [p1[0], p1[1], z1],
            [0.0, 0.0, 1.0],
            color,
            specular,
            shininess,
        );
    }
}

fn push_dome_z(
    verts: &mut Vec<GpuVertex3D>,
    center: (f32, f32),
    radius: f32,
    z_base: f32,
    z_dir: f32,
    color: [f32; 3],
    specular: f32,
    shininess: f32,
) {
    let rings = 5usize;
    let sides = 16usize;
    for r in 0..rings {
        let p0 = (r as f32 / rings as f32) * std::f32::consts::FRAC_PI_2;
        let p1 = ((r + 1) as f32 / rings as f32) * std::f32::consts::FRAC_PI_2;
        let (sp0, cp0) = p0.sin_cos();
        let (sp1, cp1) = p1.sin_cos();
        for i in 0..sides {
            let a0 = (i as f32 / sides as f32) * std::f32::consts::TAU;
            let a1 = ((i + 1) as f32 / sides as f32) * std::f32::consts::TAU;
            let (sa0, ca0) = a0.sin_cos();
            let (sa1, ca1) = a1.sin_cos();
            let v00 = [center.0 + radius * cp0 * ca0, center.1 + radius * cp0 * sa0, z_base + z_dir * radius * sp0];
            let v10 = [center.0 + radius * cp0 * ca1, center.1 + radius * cp0 * sa1, z_base + z_dir * radius * sp0];
            let v11 = [center.0 + radius * cp1 * ca1, center.1 + radius * cp1 * sa1, z_base + z_dir * radius * sp1];
            let v01 = [center.0 + radius * cp1 * ca0, center.1 + radius * cp1 * sa0, z_base + z_dir * radius * sp1];
            let n = normalize3([cp0 * ca0, cp0 * sa0, z_dir * sp0.max(0.2)]);
            push_quad(verts, v00, v10, v11, v01, n, color, specular, shininess);
        }
    }
}

fn push_annular_pad_and_barrel(
    verts: &mut Vec<GpuVertex3D>,
    center: (f32, f32),
    outer_r: f32,
    inner_r: f32,
    thick: f32,
    col: [f32; 3],
    spec: f32,
    shine: f32,
) {
    let sides = 16usize;
    let r_in = inner_r.min(outer_r * 0.85).max(0.05);
    for &is_top in &[true, false] {
        let z = if is_top { thick + 0.030 } else { -0.030 };
        let n = if is_top { [0.0, 0.0, 1.0] } else { [0.0, 0.0, -1.0] };
        for i in 0..sides {
            let a0 = (i as f32 / sides as f32) * std::f32::consts::TAU;
            let a1 = ((i + 1) as f32 / sides as f32) * std::f32::consts::TAU;
            let (s0, c0) = a0.sin_cos();
            let (s1, c1) = a1.sin_cos();
            push_quad(
                verts,
                [center.0 + r_in * c0, center.1 + r_in * s0, z],
                [center.0 + outer_r * c0, center.1 + outer_r * s0, z],
                [center.0 + outer_r * c1, center.1 + outer_r * s1, z],
                [center.0 + r_in * c1, center.1 + r_in * s1, z],
                n,
                col,
                spec,
                shine,
            );
        }
    }
    push_drill_barrel(verts, center, r_in, thick, col);
}

fn push_drill_barrel(
    verts: &mut Vec<GpuVertex3D>,
    center: (f32, f32),
    radius: f32,
    thick: f32,
    barrel_col: [f32; 3],
) {
    let sides = 12usize;
    let dark_barrel = [barrel_col[0] * 0.42, barrel_col[1] * 0.35, barrel_col[2] * 0.20];
    let hole_cap = [0.05, 0.06, 0.07];
    for i in 0..sides {
        let a0 = (i as f32 / sides as f32) * std::f32::consts::TAU;
        let a1 = ((i + 1) as f32 / sides as f32) * std::f32::consts::TAU;
        let (s0, c0) = a0.sin_cos();
        let (s1, c1) = a1.sin_cos();
        let p0 = [center.0 + radius * c0, center.1 + radius * s0];
        let p1 = [center.0 + radius * c1, center.1 + radius * s1];
        push_quad(
            verts,
            [p0[0], p0[1], -0.03],
            [p1[0], p1[1], -0.03],
            [p1[0], p1[1], thick + 0.03],
            [p0[0], p0[1], thick + 0.03],
            normalize3([-c0, -s0, 0.0]),
            dark_barrel,
            0.35,
            32.0,
        );
        // Dark shadow plug inside hole so solder mask never bleeds through drilled holes!
        push_tri(
            verts,
            [center.0, center.1, thick + 0.035],
            [p0[0], p0[1], thick + 0.035],
            [p1[0], p1[1], thick + 0.035],
            [0.0, 0.0, 1.0],
            hole_cap,
            0.02,
            4.0,
        );
        push_tri(
            verts,
            [center.0, center.1, -0.035],
            [p1[0], p1[1], -0.035],
            [p0[0], p0[1], -0.035],
            [0.0, 0.0, -1.0],
            hole_cap,
            0.02,
            4.0,
        );
    }
}

// ============================================================================
// Persistent OpenGL 3.3 GPU Pipeline + VBO Cache inside `egui_glow::CallbackFn`
// ============================================================================

struct GlStudioResources {
    program: glow::Program,
    vao: glow::VertexArray,
    vbo: glow::Buffer,
    uploaded_scene_key: u64,
    vertex_count: i32,
}

static GL_STUDIO: OnceLock<Mutex<Option<GlStudioResources>>> = OnceLock::new();

const VERT_SRC: &str = r#"#version 330 core
layout (location = 0) in vec3 a_pos;
layout (location = 1) in vec3 a_normal;
layout (location = 2) in vec3 a_color;
layout (location = 3) in vec2 a_mat;

uniform mat4 u_mvp;

out vec3 v_pos;
out vec3 v_normal;
out vec3 v_color;
out vec2 v_mat;

void main() {
    v_pos = a_pos;
    v_normal = a_normal;
    v_color = a_color;
    v_mat = a_mat;
    gl_Position = u_mvp * vec4(a_pos, 1.0);
}
"#;

const FRAG_SRC: &str = r#"#version 330 core
in vec3 v_pos;
in vec3 v_normal;
in vec3 v_color;
in vec2 v_mat;

uniform vec3 u_eye;
uniform vec3 u_cam_right;
uniform vec3 u_cam_up;

out vec4 out_color;

void main() {
    vec3 V = normalize(u_eye - v_pos);
    vec3 N = normalize(v_normal);
    if (dot(N, V) < 0.0) {
        N = -N;
    }

    // Camera-anchored 3-Point CAD Studio Rig (illuminates Top, Bottom, and Side inspections equally crisply!)
    vec3 L_key  = normalize(V * 0.42 + u_cam_right * 0.54 + u_cam_up * 0.72);
    vec3 L_fill = normalize(V * 0.36 - u_cam_right * 0.72 + u_cam_up * 0.14);
    vec3 L_rim  = normalize(-V * 0.22 - u_cam_up * 0.76 + u_cam_right * 0.28);

    float diff_key  = max(dot(N, L_key), 0.0);
    float diff_fill = max(dot(N, L_fill), 0.0);
    float diff_rim  = max(dot(N, L_rim), 0.0);

    // Subtle screen-space geometric crease / bevel relief so every pin cavity, IC slot & pad edge pops
    vec3 dNdx = dFdx(N);
    vec3 dNdy = dFdy(N);
    float crease = clamp((length(dNdx) + length(dNdy)) * 0.55, 0.0, 1.0);

    // Studio hemisphere ambient
    float hemi = 0.5 + 0.5 * dot(N, u_cam_up);
    vec3 ambient = mix(vec3(0.18, 0.19, 0.23), vec3(0.34, 0.36, 0.41), hemi);

    vec3 H_key = normalize(L_key + V);
    vec3 H_fill = normalize(L_fill + V);
    float spec_strength = v_mat.x;
    float shininess = max(v_mat.y, 6.0);
    float spec = pow(max(dot(N, H_key), 0.0), shininess) * spec_strength
               + pow(max(dot(N, H_fill), 0.0), shininess * 0.65) * (spec_strength * 0.38);

    // Grazing Fresnel sheen + micro-bevel catchlight on sharp 3D edges
    float fresnel = pow(1.0 - max(dot(N, V), 0.0), 4.0) * spec_strength * 0.24;
    float bevel_highlight = crease * (0.09 + 0.16 * spec_strength);

    vec3 lit = v_color * (ambient + diff_key * vec3(0.96, 0.94, 0.90) + diff_fill * vec3(0.38, 0.42, 0.50) + diff_rim * 0.20)
             + vec3(1.0, 0.98, 0.95) * (spec + fresnel + bevel_highlight);

    // Soft filmic shoulder to prevent specular blowout
    lit = lit / (vec3(1.0) + lit * 0.20);
    out_color = vec4(clamp(lit, 0.0, 1.0), 1.0);
}
"#;

unsafe fn ensure_gl_studio(gl: &glow::Context) -> Result<std::sync::MutexGuard<'static, Option<GlStudioResources>>, String> {
    let lock = GL_STUDIO.get_or_init(|| Mutex::new(None));
    let mut guard = lock.lock().map_err(|_| "GL mutex poisoned".to_string())?;
    if guard.is_none() {
        unsafe {
            let program = gl.create_program().map_err(|e| e.to_string())?;
            let vs = gl.create_shader(glow::VERTEX_SHADER).map_err(|e| e.to_string())?;
            gl.shader_source(vs, VERT_SRC);
            gl.compile_shader(vs);
            if !gl.get_shader_compile_status(vs) {
                return Err(gl.get_shader_info_log(vs));
            }
            let fs = gl.create_shader(glow::FRAGMENT_SHADER).map_err(|e| e.to_string())?;
            gl.shader_source(fs, FRAG_SRC);
            gl.compile_shader(fs);
            if !gl.get_shader_compile_status(fs) {
                return Err(gl.get_shader_info_log(fs));
            }
            gl.attach_shader(program, vs);
            gl.attach_shader(program, fs);
            gl.link_program(program);
            if !gl.get_program_link_status(program) {
                return Err(gl.get_program_info_log(program));
            }
            gl.delete_shader(vs);
            gl.delete_shader(fs);

            let vao = gl.create_vertex_array().map_err(|e| e.to_string())?;
            let vbo = gl.create_buffer().map_err(|e| e.to_string())?;

            gl.bind_vertex_array(Some(vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
            let stride = std::mem::size_of::<GpuVertex3D>() as i32;
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 3, glow::FLOAT, false, stride, 0);
            gl.enable_vertex_attrib_array(1);
            gl.vertex_attrib_pointer_f32(1, 3, glow::FLOAT, false, stride, 12);
            gl.enable_vertex_attrib_array(2);
            gl.vertex_attrib_pointer_f32(2, 3, glow::FLOAT, false, stride, 24);
            gl.enable_vertex_attrib_array(3);
            gl.vertex_attrib_pointer_f32(3, 2, glow::FLOAT, false, stride, 36);
            gl.bind_vertex_array(None);

            *guard = Some(GlStudioResources {
                program,
                vao,
                vbo,
                uploaded_scene_key: 0,
                vertex_count: 0,
            });
        }
    }
    Ok(guard)
}

pub fn draw_hardware_3d_studio(
    ui: &mut Ui,
    state: &mut crate::state::BiruniAppState,
) {
    let (response, painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
    let rect = response.rect;

    // Rich Dark CAD Studio backdrop
    painter.rect_filled(rect, 0.0, Color32::from_rgb(18, 22, 28));

    // Reserve top-right region for the interactive 3D Camera Navigation Bar so clicks there don't orbit
    let nav_rect = Rect::from_min_size(
        Pos2::new((rect.right() - 574.0).max(rect.left() + 8.0), rect.top() + 10.0),
        Vec2::new(564.0, 34.0),
    );
    let pointer_in_nav = ui
        .input(|i| i.pointer.interact_pos())
        .is_some_and(|p| nav_rect.contains(p));

    let bb = state.engine().pcb.outline_bbox();
    let board_span = bb.width().max(bb.height()).max(30.0) as f32;
    let cur_dist = (board_span * 1.18) / (state.cam_3d_zoom as f32).max(0.18);

    // Compute current 3D camera basis for exact 1:1 screen-locked panning
    let compute_basis = |yaw_deg: f64, pitch_deg: f64, dist: f32, target: [f32; 3]| -> ([f32; 3], [f32; 3], [f32; 3], [f32; 3]) {
        let yr = (yaw_deg as f32).to_radians();
        let pr = (pitch_deg as f32).to_radians();
        let horiz = dist * pr.cos();
        let eye = [
            target[0] + horiz * yr.sin(),
            target[1] - horiz * yr.cos(),
            target[2] + dist * pr.sin(),
        ];
        let world_up = if pr.cos() >= 0.0 { [0.0, 0.0, 1.0] } else { [0.0, 0.0, -1.0] };
        let f = normalize3([target[0] - eye[0], target[1] - eye[1], target[2] - eye[2]]);
        let right = normalize3(cross3(f, world_up));
        let up = normalize3(cross3(right, f));
        (eye, right, up, world_up)
    };

    if !pointer_in_nav {
        let shift_held = ui.input(|i| i.modifiers.shift);
        let pan_drag = response.dragged_by(egui::PointerButton::Secondary)
            || response.dragged_by(egui::PointerButton::Middle)
            || (shift_held && response.dragged_by(egui::PointerButton::Primary));

        if pan_drag {
            // Exact 1:1 screen-space panning along camera Right & Up 3D basis vectors
            let d = response.drag_delta();
            let (_, cam_right, cam_up, _) =
                compute_basis(state.cam_3d_yaw, state.cam_3d_pitch, cur_dist, state.cam_3d_target);
            let mm_per_px = (2.0 * cur_dist * 19.0_f32.to_radians().tan()) / rect.height().max(1.0);
            for k in 0..3 {
                state.cam_3d_target[k] += (-d.x * cam_right[k] + d.y * cam_up[k]) * mm_per_px;
            }
        } else if response.dragged_by(egui::PointerButton::Primary) {
            // Natural non-inverted turntable orbit: dragging right rotates front of board right!
            let d = response.drag_delta();
            state.cam_3d_yaw -= d.x as f64 * 0.42;
            state.cam_3d_pitch = (state.cam_3d_pitch + d.y as f64 * 0.38).clamp(-88.5, 88.5);
        }

        if response.double_clicked() {
            state.cam_3d_yaw = -28.0;
            state.cam_3d_pitch = 48.0;
            state.cam_3d_zoom = 1.15;
            state.cam_3d_target = [0.0, 0.0, 0.8];
        }
    }

    if response.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll.abs() > 0.1 {
            state.cam_3d_zoom = (state.cam_3d_zoom * (scroll as f64 * 0.0024).exp()).clamp(0.22, 10.0);
        }
    }

    // Ensure cached CPU vertex buffer is built ONLY when design revision, tab, mask color, or selection changes!
    state.ensure_3d_mesh_cache();
    let scene_key = state.cached_3d_key;
    let mesh_arc = state.cached_3d_vertices.clone();
    let tri_count = mesh_arc.len() / 3;

    let dist = (board_span * 1.18) / (state.cam_3d_zoom as f32).max(0.18);
    let target = state.cam_3d_target;
    let (eye, cam_right, cam_up, world_up) =
        compute_basis(state.cam_3d_yaw, state.cam_3d_pitch, dist, target);

    let aspect = (rect.width() / rect.height().max(1.0)).max(0.2);
    let proj = Mat4::perspective(38.0_f32.to_radians(), aspect, 0.8, board_span * 14.0 + 600.0);
    let view = Mat4::look_at(eye, target, world_up);
    let mvp = proj.mul(view);

    let cb = egui_glow::CallbackFn::new(move |info, glow_painter| {
        let gl = glow_painter.gl();
        unsafe {
            let Ok(mut guard) = ensure_gl_studio(gl) else {
                return;
            };
            let Some(res) = guard.as_mut() else {
                return;
            };

            if res.uploaded_scene_key != scene_key {
                gl.bind_buffer(glow::ARRAY_BUFFER, Some(res.vbo));
                let byte_slice = std::slice::from_raw_parts(
                    mesh_arc.as_ptr() as *const u8,
                    mesh_arc.len() * std::mem::size_of::<GpuVertex3D>(),
                );
                gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, byte_slice, glow::STATIC_DRAW);
                res.uploaded_scene_key = scene_key;
                res.vertex_count = mesh_arc.len() as i32;
            }

            if res.vertex_count <= 0 {
                return;
            }

            let vp = info.viewport_in_pixels();
            let clip = info.clip_rect_in_pixels();
            gl.viewport(vp.left_px, vp.from_bottom_px, vp.width_px, vp.height_px);
            gl.scissor(clip.left_px, clip.from_bottom_px, clip.width_px, clip.height_px);

            gl.enable(glow::SCISSOR_TEST);
            gl.enable(glow::DEPTH_TEST);
            gl.depth_func(glow::LESS);
            gl.depth_mask(true);
            gl.clear_depth_f32(1.0);
            gl.clear(glow::DEPTH_BUFFER_BIT);

            gl.use_program(Some(res.program));
            if let Some(loc_mvp) = gl.get_uniform_location(res.program, "u_mvp") {
                let flat: [f32; 16] = std::mem::transmute(mvp.0);
                gl.uniform_matrix_4_f32_slice(Some(&loc_mvp), false, &flat);
            }
            if let Some(loc_eye) = gl.get_uniform_location(res.program, "u_eye") {
                gl.uniform_3_f32_slice(Some(&loc_eye), &eye);
            }
            if let Some(loc_r) = gl.get_uniform_location(res.program, "u_cam_right") {
                gl.uniform_3_f32_slice(Some(&loc_r), &cam_right);
            }
            if let Some(loc_u) = gl.get_uniform_location(res.program, "u_cam_up") {
                gl.uniform_3_f32_slice(Some(&loc_u), &cam_up);
            }

            gl.bind_vertex_array(Some(res.vao));
            gl.draw_arrays(glow::TRIANGLES, 0, res.vertex_count);

            gl.bind_vertex_array(None);
            gl.use_program(None);
            gl.disable(glow::DEPTH_TEST);
        }
    });

    painter.add(egui::PaintCallback {
        rect,
        callback: Arc::new(cb),
    });

    // Effortless On-Screen 3D Camera Navigation Bar (1-click Presets, Flip, Zoom, Fit)
    painter.rect_filled(
        nav_rect,
        6.0,
        Color32::from_rgba_unmultiplied(15, 19, 26, 232),
    );
    painter.rect_stroke(
        nav_rect,
        6.0,
        egui::Stroke::new(1.0_f32, Color32::from_rgb(56, 68, 86)),
        egui::StrokeKind::Inside,
    );
    let mut nav_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(nav_rect.shrink2(Vec2::new(8.0, 4.0)))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    nav_ui.spacing_mut().item_spacing = Vec2::new(4.0, 0.0);
    let cam_btn = |ui: &mut Ui, label: &str| -> bool {
        ui.add_sized(
            [48.0, 24.0],
            egui::Button::new(
                egui::RichText::new(label)
                    .size(11.0)
                    .strong()
                    .color(Color32::from_rgb(226, 234, 244)),
            )
            .fill(Color32::from_rgb(31, 38, 49)),
        )
        .clicked()
    };
    if cam_btn(&mut nav_ui, "ISO") {
        state.cam_3d_yaw = -28.0;
        state.cam_3d_pitch = 48.0;
        state.cam_3d_target = [0.0, 0.0, 0.8];
    }
    if cam_btn(&mut nav_ui, "TOP") {
        state.cam_3d_yaw = 0.0;
        state.cam_3d_pitch = 88.5;
        state.cam_3d_target = [0.0, 0.0, 0.8];
    }
    if cam_btn(&mut nav_ui, "BOT") {
        state.cam_3d_yaw = 180.0;
        state.cam_3d_pitch = -88.5;
        state.cam_3d_target = [0.0, 0.0, 0.8];
    }
    if cam_btn(&mut nav_ui, "FRONT") {
        state.cam_3d_yaw = 0.0;
        state.cam_3d_pitch = 6.0;
    }
    if cam_btn(&mut nav_ui, "LEFT") {
        state.cam_3d_yaw = -90.0;
        state.cam_3d_pitch = 8.0;
    }
    if cam_btn(&mut nav_ui, "RIGHT") {
        state.cam_3d_yaw = 90.0;
        state.cam_3d_pitch = 8.0;
    }
    if cam_btn(&mut nav_ui, "FLIP") {
        state.cam_3d_pitch = -state.cam_3d_pitch;
        state.cam_3d_yaw = (state.cam_3d_yaw + 180.0).rem_euclid(360.0) - 180.0;
    }
    if nav_ui
        .add_sized([30.0, 24.0], egui::Button::new(egui::RichText::new("+").size(13.0).strong()))
        .on_hover_text("Zoom In")
        .clicked()
    {
        state.cam_3d_zoom = (state.cam_3d_zoom * 1.25).min(10.0);
    }
    if nav_ui
        .add_sized([30.0, 24.0], egui::Button::new(egui::RichText::new("-").size(13.0).strong()))
        .on_hover_text("Zoom Out")
        .clicked()
    {
        state.cam_3d_zoom = (state.cam_3d_zoom / 1.25).max(0.22);
    }
    if cam_btn(&mut nav_ui, "FIT") {
        state.cam_3d_yaw = -28.0;
        state.cam_3d_pitch = 48.0;
        state.cam_3d_zoom = 1.15;
        state.cam_3d_target = [0.0, 0.0, 0.8];
    }

    // Crisp HUD overlay inside 3D viewport bottom-left corner
    let hud_bg = Rect::from_min_size(
        Pos2::new(rect.left() + 10.0, rect.bottom() - 32.0),
        Vec2::new(630.0, 24.0),
    );
    painter.rect_filled(hud_bg, 4.0, Color32::from_rgba_unmultiplied(15, 18, 23, 218));
    painter.text(
        hud_bg.left_center() + Vec2::new(10.0, 0.0),
        Align2::LEFT_CENTER,
        format!(
            "3D HARDWARE VIEWPORT  |  {} TRIANGLES  |  YAW {:+.0}°  PITCH {:+.0}°  ZOOM {:.0}%  |  Left-Drag: Orbit · Right-Drag: Pan · Scroll: Zoom",
            tri_count,
            state.cam_3d_yaw,
            state.cam_3d_pitch,
            state.cam_3d_zoom * 100.0
        ),
        FontId::monospace(10.5),
        Color32::from_rgb(196, 208, 224),
    );
}
