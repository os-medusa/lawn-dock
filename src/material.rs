// SPDX-FileCopyrightText: 2026 Reion Wong <reionwong@gmail.com>
// SPDX-License-Identifier: BSD-3-Clause
//! Original b9331fe DockWindow::glass default FishUI material numerical curves.
//! Uses Toolkit's actual GlassMaterial, not a client blur/capture renderer.
use lawn_toolkit::ui::glass_material::GlassMaterial;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MaterialPreset {
    #[default]
    Glass,
    Frosted,
    Solid,
}
impl MaterialPreset {
    pub const ALL: [Self; 3] = [Self::Glass, Self::Frosted, Self::Solid];

    pub fn name(self) -> &'static str {
        match self {
            Self::Glass => "glass",
            Self::Frosted => "frosted",
            Self::Solid => "solid",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|preset| preset.name() == name)
    }

    /// Solid has no compositor backdrop. Glass preserves the original tint
    /// curve; frosted uses its soft, non-refracting end of the material range.
    pub fn backdrop(self, dark: bool, tint: f64) -> Option<GlassMaterial> {
        match self {
            Self::Glass => Some(glass(dark, tint)),
            Self::Frosted => Some(glass(dark, 1.)),
            Self::Solid => None,
        }
    }
}

const PACE: [f64; 21] = [
    0., 0.048, 0.116, 0.174, 0.249, 0.314, 0.361, 0.398, 0.435, 0.469, 0.5, 0.587, 0.63, 0.666,
    0.701, 0.739, 0.781, 0.827, 0.879, 0.931, 1.,
];
fn amount(t: f64) -> f64 {
    let t = if t.is_finite() { t.clamp(0., 1.) } else { 0.5 };
    let x = t * (PACE.len() - 1) as f64;
    let i = (x.floor() as usize).min(PACE.len() - 2);
    PACE[i] + (x - i as f64) * (PACE[i + 1] - PACE[i])
}
fn blend(a: f64, clear: f64, mid: f64, tinted: f64) -> f64 {
    let d0 = 2. * (mid - clear);
    let d1 = 2. * (tinted - mid);
    let m = if d0 * d1 > 0. {
        2. * d0 * d1 / (d0 + d1)
    } else {
        0.
    };
    let upper = a > 0.5;
    let t = if upper { 2. * a - 1. } else { 2. * a };
    let (y0, y1, m0, m1) = if upper {
        (mid, tinted, m * 0.5, d1 * 0.5)
    } else {
        (clear, mid, d0 * 0.5, m * 0.5)
    };
    let t2 = t * t;
    let t3 = t2 * t;
    (2. * t3 - 3. * t2 + 1.) * y0
        + (t3 - 2. * t2 + t) * m0
        + (3. * t2 - 2. * t3) * y1
        + (t3 - t2) * m1
}
fn fixed(x: f64) -> f64 {
    (x * 256.).round() / 256.
}
fn component(x: f64) -> f64 {
    fixed((x.clamp(0., 1.) * 65535.).round() / 65535.)
}
pub fn glass(dark: bool, tint: f64) -> GlassMaterial {
    let a = amount(tint);
    let b = |x, y, z| blend(a, x, y, z);
    let alpha = if dark {
        b(0.12, 0.29, 0.50)
    } else {
        b(0.16, 0.25, 0.53)
    };
    let premultiplied = if dark {
        b(0.046, 0.110, 0.190)
    } else {
        b(0.060, 0.150, 0.530)
    };
    let grey = component(premultiplied / alpha);
    GlassMaterial {
        blur_sigma: fixed(b(0.6, 1., 8.)),
        bevel: 14.,
        depth: 16.,
        ior: fixed(1.7),
        profile: 2.5,
        displacement: fixed(b(36., 36., 0.)),
        chroma: 0.,
        light_angle: 50.,
        specular_intensity: 0.,
        shininess: 42.,
        sheen: 0.,
        ambient_occlusion: 0.,
        ambient_occlusion_radius: 4.,
        saturation: fixed(b(1.4, 1.3, 1.)),
        rim: 1.,
        tint_red: grey,
        tint_green: grey,
        tint_blue: grey,
        tint_alpha: component(alpha),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preset_materials_keep_the_original_default_and_distinct_rendering() {
        for dark in [false, true] {
            for tint in [0., 0.5, 1.] {
                assert_eq!(
                    MaterialPreset::default().backdrop(dark, tint),
                    Some(glass(dark, tint))
                );
                let frost = MaterialPreset::Frosted.backdrop(dark, tint).unwrap();
                assert_eq!(
                    (frost.blur_sigma, frost.displacement, frost.chroma),
                    (8., 0., 0.)
                );
                assert_eq!(MaterialPreset::Solid.backdrop(dark, tint), None);
            }
        }
        assert_ne!(
            MaterialPreset::Frosted.backdrop(true, 0.5),
            MaterialPreset::Frosted.backdrop(false, 0.5)
        );
        for preset in MaterialPreset::ALL {
            assert_eq!(MaterialPreset::parse(preset.name()), Some(preset));
        }
        assert_eq!(MaterialPreset::parse("unknown"), None);
    }

    #[test]
    fn source_default_ramps() {
        let dark = glass(true, 0.5);
        let light = glass(false, 0.5);
        assert_eq!(dark.blur_sigma, 1.);
        assert_eq!(dark.displacement, 36.);
        assert_eq!(dark.tint_alpha, 0.2890625);
        assert_eq!(light.tint_alpha, 0.25);
        assert_eq!(glass(true, 1.).blur_sigma, 8.);
        assert_eq!(glass(false, 1.).displacement, 0.);
        assert_eq!(glass(false, f64::NAN), light);
    }
}
