//! Exact public Cutefish backdrop material requests on the Dock guest queue.
//! The Toolkit's pinned XML is byte-identical to the compositor's v1 schema;
//! GPUI alone owns the actual layer surface, role and buffer submission.
use super::{BackdropRect, BackdropSpec, Blur, WireState};
use wayland_client::{
    Proxy, QueueHandle,
    protocol::{wl_registry::WlRegistry, wl_surface::WlSurface},
};

/// Clipping is performed by the actual compositor surface. A docked lens
/// can intentionally extend across its screen-facing edge only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BackdropEdge {
    None,
    Bottom,
    Left,
    Right,
}
impl BackdropRect {
    fn fits(&self, width: i32, height: i32, edge: BackdropEdge) -> bool {
        if self.width <= 0 || self.height <= 0 || width <= 0 || height <= 0 {
            return false;
        }
        let (x, y, w, h) = (
            i64::from(self.x),
            i64::from(self.y),
            i64::from(self.width),
            i64::from(self.height),
        );
        let (surface_w, surface_h) = (i64::from(width), i64::from(height));
        let (right, bottom) = (x + w, y + h);
        // Require a nonempty intersection and integer-safe region.
        if x >= surface_w
            || y >= surface_h
            || right <= 0
            || bottom <= 0
            || right > i64::from(i32::MAX)
            || bottom > i64::from(i32::MAX)
        {
            return false;
        }
        match edge {
            BackdropEdge::None => x >= 0 && y >= 0 && right <= surface_w && bottom <= surface_h,
            BackdropEdge::Bottom => {
                x >= 0 && y >= 0 && right <= surface_w && bottom <= surface_h + 128
            }
            BackdropEdge::Left => x >= -128 && y >= 0 && right <= surface_w && bottom <= surface_h,
            BackdropEdge::Right => {
                x >= 0 && y >= 0 && right <= surface_w + 128 && bottom <= surface_h
            }
        }
    }
}

fn fixed(value: f64) -> Option<f64> {
    // Match libwayland's wl_fixed_from_double round-to-even semantics and
    // reject values that cannot actually be encoded in signed 24.8 wire form.
    let raw = (value * 256.).round_ties_even();
    (raw.is_finite() && raw >= f64::from(i32::MIN) && raw <= f64::from(i32::MAX))
        .then_some(raw / 256.)
}
impl BackdropSpec {
    fn valid(&self, width: i32, height: i32, edge: BackdropEdge) -> bool {
        let m = self.material;
        let nonnegative = [
            m.blur_sigma,
            m.bevel,
            m.depth,
            m.profile,
            m.chroma,
            m.specular_intensity,
            m.shininess,
            m.sheen,
            m.ambient_occlusion,
            m.ambient_occlusion_radius,
            m.saturation,
            m.rim,
        ];
        let color = [m.tint_red, m.tint_green, m.tint_blue, m.tint_alpha];
        self.rect.fits(width, height, edge)
            && self.radius >= 0
            && nonnegative
                .iter()
                .all(|&value| value >= 0. && fixed(value).is_some())
            && color
                .iter()
                .all(|&value| (0.0..=1.0).contains(&value) && fixed(value).is_some())
            && m.ior >= 1.
            && fixed(m.ior).is_some()
            && fixed(m.displacement).is_some()
            && fixed(m.light_angle).is_some()
    }
}

#[derive(Default)]
pub(super) struct GlassEffects {
    binding: Option<(u32, Blur)>,
    // Only actual GPUI-owned layer proxies. A destroyed surface discards its
    // compositor state; prune expired local objects rather than retaining it.
    applied: Vec<(WlSurface, BackdropSpec)>,
}
impl GlassEffects {
    pub(super) fn available(&self) -> bool {
        self.binding.is_some()
    }
    pub(super) fn bind(
        &mut self,
        registry: &WlRegistry,
        name: u32,
        qh: &QueueHandle<WireState>,
    ) -> bool {
        if self.binding.is_some() {
            return false;
        }
        self.binding = Some((name, registry.bind(name, 1, qh, ())));
        true
    }
    pub(super) fn name(&self) -> Option<u32> {
        self.binding.as_ref().map(|(name, _)| *name)
    }
    fn clear(&mut self, surface: &WlSurface) {
        let Some(index) = self.applied.iter().position(|(old, _)| old == surface) else {
            return;
        };
        self.applied.swap_remove(index);
        if let Some((_, blur)) = &self.binding
            && surface.is_alive()
        {
            blur.unset_glass(surface);
            blur.unset(surface);
        }
    }
    pub(super) fn clear_all(&mut self) {
        if let Some((_, blur)) = &self.binding {
            for (surface, _) in self
                .applied
                .drain(..)
                .filter(|(surface, _)| surface.is_alive())
            {
                blur.unset_glass(&surface);
                blur.unset(&surface);
            }
        } else {
            self.applied.clear();
        }
    }
    pub(super) fn retire(&mut self) {
        self.clear_all();
        if let Some((_, blur)) = self.binding.take() {
            blur.destroy();
        }
    }
    /// Send pending material on an already validated typed native layer.
    /// Returns true only for a successfully issued/unchanged active glass spec;
    /// the caller flushes and paints opaque whenever this returns false.
    pub(super) fn apply(
        &mut self,
        surface: &WlSurface,
        width: i32,
        height: i32,
        transparent: bool,
        edge: BackdropEdge,
        spec: Option<BackdropSpec>,
    ) -> bool {
        self.applied.retain(|(surface, _)| surface.is_alive());
        let Some(spec) =
            spec.filter(|s| transparent && s.valid(width, height, edge) && surface.is_alive())
        else {
            self.clear(surface);
            return false;
        };
        let Some((_, blur)) = &self.binding else {
            return false;
        };
        let previous = self
            .applied
            .iter()
            .find(|(old, _)| old == surface)
            .map(|(_, value)| *value);
        if previous == Some(spec) {
            return true;
        }
        let r = spec.rect;
        let radius = spec.radius.min(r.width.min(r.height) / 2);
        let m = spec.material;
        let old = previous.map(|s| s.material);
        // Geometry and each material group are independent pending surface
        // state in surface_blur_v1. Resizing never resets enabled glass or
        // its material; only a new binding/surface needs the full setup.
        let f = |value| fixed(value).expect("validated wl_fixed material");
        if previous.is_none_or(|p| {
            p.rect != r || p.radius.min(p.rect.width.min(p.rect.height) / 2) != radius
        }) {
            blur.set(surface, r.x, r.y, r.width, r.height, radius);
        }
        if old.is_none_or(|p| {
            [
                p.blur_sigma,
                p.bevel,
                p.depth,
                p.ior,
                p.profile,
                p.displacement,
                p.chroma,
            ]
            .map(f)
                != [
                    m.blur_sigma,
                    m.bevel,
                    m.depth,
                    m.ior,
                    m.profile,
                    m.displacement,
                    m.chroma,
                ]
                .map(f)
        }) {
            blur.set_glass_material(
                surface,
                f(m.blur_sigma),
                f(m.bevel),
                f(m.depth),
                f(m.ior),
                f(m.profile),
                f(m.displacement),
                f(m.chroma),
            );
        }
        if old.is_none_or(|p| {
            [
                p.light_angle,
                p.specular_intensity,
                p.shininess,
                p.sheen,
                p.ambient_occlusion,
                p.ambient_occlusion_radius,
            ]
            .map(f)
                != [
                    m.light_angle,
                    m.specular_intensity,
                    m.shininess,
                    m.sheen,
                    m.ambient_occlusion,
                    m.ambient_occlusion_radius,
                ]
                .map(f)
        }) {
            blur.set_glass_lighting(
                surface,
                f(m.light_angle),
                f(m.specular_intensity),
                f(m.shininess),
                f(m.sheen),
                f(m.ambient_occlusion),
                f(m.ambient_occlusion_radius),
            );
        }
        if old.is_none_or(|p| {
            [p.tint_red, p.tint_green, p.tint_blue, p.tint_alpha].map(f)
                != [m.tint_red, m.tint_green, m.tint_blue, m.tint_alpha].map(f)
        }) {
            blur.set_glass_tint(
                surface,
                f(m.tint_red),
                f(m.tint_green),
                f(m.tint_blue),
                f(m.tint_alpha),
            );
        }
        if old.is_none_or(|p| f(p.saturation) != f(m.saturation)) {
            blur.set_glass_saturation(surface, f(m.saturation));
        }
        if old.is_none_or(|p| f(p.rim) != f(m.rim)) {
            blur.set_glass_rim(surface, f(m.rim));
        }
        if previous.is_none() {
            blur.set_glass(surface);
        }
        if let Some((_, old)) = self.applied.iter_mut().find(|(old, _)| old == surface) {
            *old = spec;
        } else {
            self.applied.push((surface.clone(), spec));
        }
        true
    }
}
