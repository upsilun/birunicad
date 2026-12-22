use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct Rgba(pub [u8; 4]);

impl Rgba {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self([r, g, b, 255])
    }

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self([r, g, b, a])
    }

    pub fn with_alpha(self, alpha: f32) -> Self {
        Self([
            self.0[0],
            self.0[1],
            self.0[2],
            (alpha.clamp(0.0, 1.0) * 255.0).round() as u8,
        ])
    }

    pub fn darken(self, factor: f32) -> Self {
        let f = factor.clamp(0.0, 2.0);
        Self([
            (self.0[0] as f32 * f).clamp(0.0, 255.0) as u8,
            (self.0[1] as f32 * f).clamp(0.0, 255.0) as u8,
            (self.0[2] as f32 * f).clamp(0.0, 255.0) as u8,
            self.0[3],
        ])
    }
}

/// Exact OKLCH -> sRGB conversion matching Kelvin's `theme/colors.rs`.
pub fn oklch(l: f32, c: f32, h_deg: f32) -> Rgba {
    oklcha(l, c, h_deg, 1.0)
}

pub fn oklcha(l: f32, c: f32, h_deg: f32, alpha: f32) -> Rgba {
    let rad = h_deg.to_radians();
    let a = c * rad.cos();
    let b = c * rad.sin();

    let l_ = l + 0.396_337_78 * a + 0.215_803_76 * b;
    let m_ = l - 0.105_561_346 * a - 0.063_854_17 * b;
    let s_ = l - 0.089_484_18 * a - 1.291_485_5 * b;

    let lc = l_ * l_ * l_;
    let mc = m_ * m_ * m_;
    let sc = s_ * s_ * s_;

    let r_lin = 4.076_741_7 * lc - 3.307_711_6 * mc + 0.230_969_94 * sc;
    let g_lin = -1.268_438 * lc + 2.609_757_4 * mc - 0.341_319_38 * sc;
    let b_lin = -0.004_196_086_3 * lc - 0.703_418_6 * mc + 1.707_614_7 * sc;

    let to_srgb = |x: f32| -> u8 {
        let v = x.clamp(0.0, 1.0);
        let s = if v <= 0.003_130_8 {
            12.92 * v
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        };
        (s.clamp(0.0, 1.0) * 255.0).round() as u8
    };

    Rgba([
        to_srgb(r_lin),
        to_srgb(g_lin),
        to_srgb(b_lin),
        (alpha.clamp(0.0, 1.0) * 255.0).round() as u8,
    ])
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Appearance {
    #[default]
    Porcelain,
    Cold,
}

impl Appearance {
    pub fn name(self) -> &'static str {
        match self {
            Self::Porcelain => "Porcelain (Light)",
            Self::Cold => "Cold (Dark)",
        }
    }

    pub fn colors(self) -> ThemeColors {
        match self {
            Self::Porcelain => ThemeColors::porcelain(),
            Self::Cold => ThemeColors::cold(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum LayerPalette {
    #[default]
    Biruni,
    KiCad10,
    KiCadClassic,
}

impl LayerPalette {
    pub const ALL: [LayerPalette; 3] = [Self::Biruni, Self::KiCad10, Self::KiCadClassic];

    pub fn name(self) -> &'static str {
        match self {
            Self::Biruni => "Biruni",
            Self::KiCad10 => "KiCad 10",
            Self::KiCadClassic => "KiCad Classic",
        }
    }

    pub fn layer_color(self, layer: &str, appearance: Appearance) -> Rgba {
        match self {
            Self::Biruni => match layer {
                "F.Cu" => Rgba::rgb(226, 74, 59),     // Vibrant CAD Top Copper Red
                "B.Cu" => Rgba::rgb(59, 130, 246),    // Vibrant CAD Bottom Copper Blue
                "In1.Cu" => Rgba::rgb(217, 155, 38),
                "In2.Cu" => Rgba::rgb(34, 184, 148),
                "F.SilkS" => {
                    if appearance == Appearance::Porcelain {
                        Rgba::rgb(15, 118, 110)
                    } else {
                        Rgba::rgb(245, 234, 172) // Warm PCB Silkscreen Legend Ivory
                    }
                }
                "B.SilkS" => Rgba::rgb(212, 116, 236),
                "F.Mask" => Rgba::rgba(46, 125, 91, 160),
                "B.Mask" => Rgba::rgba(58, 102, 168, 160),
                "F.Paste" | "B.Paste" => Rgba::rgba(168, 168, 174, 180),
                "Edge.Cuts" => {
                    if appearance == Appearance::Porcelain {
                        Rgba::rgb(34, 32, 30)
                    } else {
                        Rgba::rgb(228, 206, 112)
                    }
                }
                "F.CrtYd" => Rgba::rgba(145, 140, 132, 170),
                "B.CrtYd" => Rgba::rgba(110, 138, 168, 170),
                "F.Fab" | "B.Fab" => Rgba::rgba(130, 126, 118, 180),
                _ => Rgba::rgb(128, 128, 128),
            },
            Self::KiCad10 => match layer {
                "F.Cu" => Rgba::rgb(200, 52, 52),
                "B.Cu" => Rgba::rgb(77, 127, 196),
                "In1.Cu" => Rgba::rgb(194, 162, 0),
                "In2.Cu" => Rgba::rgb(196, 0, 194),
                "F.SilkS" => Rgba::rgb(242, 237, 161),
                "B.SilkS" => Rgba::rgb(232, 178, 167),
                "Edge.Cuts" => Rgba::rgb(208, 210, 205),
                "F.CrtYd" => Rgba::rgb(255, 38, 226),
                _ => Rgba::rgb(150, 150, 150),
            },
            Self::KiCadClassic => match layer {
                "F.Cu" => Rgba::rgb(132, 0, 0),
                "B.Cu" => Rgba::rgb(0, 132, 0),
                "F.SilkS" => Rgba::rgb(0, 132, 132),
                "B.SilkS" => Rgba::rgb(132, 0, 132),
                "Edge.Cuts" => Rgba::rgb(194, 194, 0),
                _ => Rgba::rgb(132, 132, 132),
            },
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ThemeColors {
    pub appearance: Appearance,
    pub ground: Rgba,
    pub board_plate: Rgba,
    pub panel: Rgba,
    pub raised: Rgba,
    pub overlay: Rgba,
    pub well: Rgba,
    pub ink: Rgba,
    pub ink_muted: Rgba,
    pub edge: Rgba,
    pub rule: Rgba,
    pub hover: Rgba,
    pub active: Rgba,
    pub accent: Rgba,
    pub accent_wash: Rgba,
    pub primary_fill: Rgba,
    pub primary_ink: Rgba,
    pub error: Rgba,
    pub warning: Rgba,
    pub wire: Rgba,
    pub bus: Rgba,
    pub pad_gold: Rgba,
    pub hole: Rgba,
}

impl ThemeColors {
    pub fn porcelain() -> Self {
        let h = 85.0;
        let ground = oklch(0.972, 0.004, h);
        let ink = oklch(0.215, 0.006, h);
        Self {
            appearance: Appearance::Porcelain,
            ground,
            board_plate: Rgba::rgb(255, 255, 255),
            panel: oklch(0.985, 0.003, h),
            raised: oklch(0.995, 0.002, h),
            overlay: Rgba::rgb(255, 255, 255),
            well: oklch(0.948, 0.006, h),
            ink,
            ink_muted: oklch(0.52, 0.008, h),
            edge: ink.with_alpha(0.12),
            rule: ink.with_alpha(0.08),
            hover: ink.with_alpha(0.045),
            active: ink.with_alpha(0.075),
            accent: oklch(0.62, 0.135, 48.0), // Copper accent
            accent_wash: oklcha(0.62, 0.135, 48.0, 0.14),
            primary_fill: ink,
            primary_ink: ground,
            error: oklch(0.55, 0.19, 25.0),
            warning: oklch(0.62, 0.13, 70.0),
            wire: oklch(0.50, 0.12, 155.0),
            bus: oklch(0.50, 0.13, 262.0),
            pad_gold: Rgba::rgb(196, 150, 56),
            hole: ground,
        }
    }

    pub fn cold() -> Self {
        let h = 258.0;
        let ground = oklch(0.16, 0.013, h);
        let ink = oklch(0.935, 0.006, h);
        Self {
            appearance: Appearance::Cold,
            ground,
            board_plate: oklch(0.19, 0.012, h),
            panel: oklch(0.215, 0.014, h),
            raised: oklch(0.25, 0.015, h),
            overlay: oklch(0.29, 0.016, h),
            well: oklch(0.185, 0.013, h),
            ink,
            ink_muted: oklch(0.75, 0.014, h),
            edge: ink.with_alpha(0.14),
            rule: ink.with_alpha(0.07),
            hover: ink.with_alpha(0.055),
            active: ink.with_alpha(0.085),
            accent: oklch(0.74, 0.12, 48.0),
            accent_wash: oklcha(0.74, 0.12, 48.0, 0.16),
            primary_fill: ink,
            primary_ink: ground,
            error: oklch(0.70, 0.16, 22.0),
            warning: oklch(0.82, 0.13, 82.0),
            wire: oklch(0.78, 0.11, 160.0),
            bus: oklch(0.72, 0.11, 262.0),
            pad_gold: Rgba::rgb(214, 169, 72),
            hole: oklch(0.12, 0.01, h),
        }
    }
}
