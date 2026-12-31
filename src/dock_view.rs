// Running-dot AA strip geometry adapted from Cutefish Toolkit
// 75e3245d src/ui/smooth_rectangle.cpp, BSD-3-Clause.
// See LICENSES/Cutefish-BSD-3-Clause.txt.
//! Production and visual fixture renderer of the actual source-shaped strip.
use gpui::{
    AnyElement, App, Bounds, Div, IntoElement, ParentElement, Pixels, Styled, Window, div, point,
    px, rgba, size,
};
use lawn_toolkit::ui::{
    geometry::{Color, RectF},
    icon::theme_icon_resolution,
    icon_loader,
    image::Image,
    image_view::ImageView,
    painter::PainterState,
    theme::Theme,
};
use std::collections::BTreeMap;
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn bounds(self) -> Bounds<Pixels> {
        Bounds {
            origin: point(px(self.x), px(self.y)),
            size: size(px(self.w.max(0.)), px(self.h.max(0.))),
        }
    }
    pub fn valid(self) -> bool {
        [self.x, self.y, self.w, self.h]
            .iter()
            .all(|v| v.is_finite())
            && self.w > 0.
            && self.h > 0.
    }
    pub fn right(self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(self) -> f32 {
        self.y + self.h
    }
    pub fn contains(self, x: f32, y: f32) -> bool {
        self.valid() && x >= self.x && y >= self.y && x < self.right() && y < self.bottom()
    }
    pub fn clipped(self, b: Self) -> Option<Self> {
        let r = Self::new(
            self.x.max(b.x),
            self.y.max(b.y),
            self.right().min(b.right()) - self.x.max(b.x),
            self.bottom().min(b.bottom()) - self.y.max(b.y),
        );
        r.valid().then_some(r)
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Artwork {
    Launchpad,
    Missing,
    Theme { name: String, fallback: String },
}
#[derive(Clone, Debug, PartialEq)]
pub struct VisualItem {
    pub key: String,
    pub label: String,
    pub artwork: Artwork,
    pub icon: Rect,
    pub slot: Rect,
    pub dot: Option<Rect>,
    pub opacity: f32,
    pub raster_logical: i32,
    pub dimmed: bool,
    pub interactive: bool,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Divider {
    pub rect: Rect,
    pub opacity: f32,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VisualFrame {
    pub panel: Rect,
    pub radius: f32,
    pub docked_edge: Option<lawn_dock::presentation::Direction>,
    pub items: Vec<VisualItem>,
    pub dividers: Vec<Divider>,
    pub input: Vec<Rect>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaterialMode {
    NativeGlass,
    OpaqueFallback,
    #[allow(dead_code)]
    TransparentFixture,
}
/// Original toolkit rectangles snap towards whole device pixels; a 1 logical
/// divider becomes one full device column at 1.5x, not a blended 1.5px line.
fn snapped_rect(rect: Rect, scale: f64) -> Rect {
    snapped_rect_f64(
        RectF {
            x: f64::from(rect.x),
            y: f64::from(rect.y),
            width: f64::from(rect.w),
            height: f64::from(rect.h),
        },
        scale,
    )
}
fn snapped_rect_f64(rect: RectF, scale: f64) -> Rect {
    let painter = PainterState::new(scale, rect);
    let q = painter.logical_device_rect(painter.snapped_rect(rect));
    Rect::new(q.x as f32, q.y as f32, q.width as f32, q.height as f32)
}
// Source ThemeIcon::paint iconRect() and DockIcon::SvgFace::paint. Keep
// actual logical geometry and hit testing untouched. At rest (or the exact
// peak raster) the original paints a square on integral device pixels.
// During transformed/revealing neighbors, preserve the interpolated bounds.
fn artwork_paint_rect(item: &VisualItem, scale: f64) -> Rect {
    let rect = item.icon;
    let raster = f64::from(item.raster_logical);
    if !rect.valid()
        || !scale.is_finite()
        || scale <= 0.
        || (f64::from(rect.w) - raster).abs() > 1e-4
        || (f64::from(rect.h) - raster).abs() > 1e-4
    {
        return rect;
    }
    match item.artwork {
        Artwork::Launchpad | Artwork::Missing => snapped_rect(rect, scale),
        Artwork::Theme { .. } => {
            let extent = (raster * scale).round().max(1.) / scale;
            snapped_rect_f64(
                RectF {
                    x: f64::from(rect.x) + (f64::from(rect.w) - extent) / 2.,
                    y: f64::from(rect.y) + (f64::from(rect.h) - extent) / 2.,
                    width: extent,
                    height: extent,
                },
                scale,
            )
        }
    }
}

// Source DotIcon::paint calls drawSmoothRectangle; the explicit,
// premultiplied source AA strip differs from a generic GPUI rounded quad
// (notably one extra antialias pixel around a 4px disc). Raster only this
// tiny, immutable alpha mask through the existing Toolkit ImageView path.
// Cache by geometry/color/physical subpixel phase, never task identity.
// Quantize moving positions to 1/16 of a physical pixel (at most 1/32
// pixel error) so continuous pointer motion reuses masks. Integer/quarter
// pixel positions are exact and the source strip rasterizer is unchanged.
const DOT_PHASE_STEPS: f64 = 16.;
const DOT_CACHE_CAPACITY: usize = 64;
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct DotKey {
    scale: u64,
    phase_x: u64,
    phase_y: u64,
    w: u32,
    h: u32,
    color: u32,
    pixels: (u32, u32),
}
#[derive(Clone, Copy)]
struct DotPlacement {
    rect: Rect,
    key: DotKey,
    phase_x: f64,
    phase_y: f64,
    pixels: (u32, u32),
}
fn dot_placement(dot: Rect, scale: f64, color: Color) -> Option<DotPlacement> {
    if !dot.valid() || !scale.is_finite() || !(0.25..=8.).contains(&scale) {
        return None;
    }
    let phase_locked = |coordinate: f32| {
        (f64::from(coordinate) * scale * DOT_PHASE_STEPS).round() / DOT_PHASE_STEPS
    };
    let x = phase_locked(dot.x);
    let y = phase_locked(dot.y);
    let w = f64::from(dot.w) * scale;
    let h = f64::from(dot.h) * scale;
    // The source shader moves vertices by at most one physical pixel.
    // Two pixels of padding ensure its transparent AA fringe never clips.
    let left = x.floor() - 2.;
    let top = y.floor() - 2.;
    let width = (x + w).ceil() + 2. - left;
    let height = (y + h).ceil() + 2. - top;
    if !(1. ..=128.).contains(&width) || !(1. ..=128.).contains(&height) {
        return None;
    }
    let phase_x = x - left;
    let phase_y = y - top;
    let key = DotKey {
        scale: scale.to_bits(),
        phase_x: phase_x.to_bits(),
        phase_y: phase_y.to_bits(),
        w: dot.w.to_bits(),
        h: dot.h.to_bits(),
        color: color.argb(),
        pixels: (width as u32, height as u32),
    };
    Some(DotPlacement {
        rect: Rect::new(
            (left / scale) as f32,
            (top / scale) as f32,
            (width / scale) as f32,
            (height / scale) as f32,
        ),
        key,
        phase_x,
        phase_y,
        pixels: (width as u32, height as u32),
    })
}

#[derive(Clone, Copy)]
struct AaVertex {
    x: f32,
    y: f32,
    alpha: f64,
}
fn shader_offset(offset: f32, scale: f64) -> f32 {
    if offset == 0. {
        return 0.;
    }
    let d = f64::from(offset.abs()) * scale;
    let numerator = (d - 0.5) * 0.5;
    let factor = if numerator < 0. {
        1.
    } else if d == 0.5 {
        0.
    } else {
        (numerator / ((d - 0.5) * (d - 0.5))).min(1.)
    };
    (d * factor).copysign(f64::from(offset)) as f32
}
fn strip_alpha(strip: &[AaVertex], x: f64, y: f64) -> f64 {
    // The source raster uses two untextured triangle strips and samples
    // the interpolated alpha at device pixel centres.
    let mut result: f64 = 0.;
    for tri in strip.windows(3) {
        let [a, b, c] = [tri[0], tri[1], tri[2]];
        let (ax, ay, bx, by, cx, cy) = (
            f64::from(a.x),
            f64::from(a.y),
            f64::from(b.x),
            f64::from(b.y),
            f64::from(c.x),
            f64::from(c.y),
        );
        let denom = (by - cy) * (ax - cx) + (cx - bx) * (ay - cy);
        if denom.abs() <= 1e-9 {
            continue;
        }
        let u = ((by - cy) * (x - cx) + (cx - bx) * (y - cy)) / denom;
        let v = ((cy - ay) * (x - cx) + (ax - cx) * (y - cy)) / denom;
        let w = 1. - u - v;
        if u.min(v).min(w) >= -1e-8 {
            result = result.max(u * a.alpha + v * b.alpha + w * c.alpha);
        }
    }
    result.clamp(0., 255.)
}
fn source_dot_mask(dot: Rect, scale: f64, color: Color, placement: DotPlacement) -> Image {
    let width = dot.w;
    let height = dot.h;
    // Match the original C++ float geometry and double angle/screen scale.
    let radius = (width.min(height) * 0.4999).min(width / 2.);
    let delta = width.min(height) * 0.5;
    let segments = (f64::from(radius) * std::f64::consts::PI / 6.)
        .ceil()
        .clamp(3., 18.) as usize;
    let vertex = |x: f32, y: f32, dx: f32, dy: f32, alpha: f64| AaVertex {
        x: (placement.phase_x + f64::from(x) * scale) as f32 + shader_offset(dx, scale),
        y: (placement.phase_y + f64::from(y) * scale) as f32 + shader_offset(dy, scale),
        alpha,
    };
    let mut rows = Vec::with_capacity(2 * (segments + 1));
    for part in 0..2 {
        let cy = if part == 0 { radius } else { height - radius };
        let left = radius;
        let right = width - radius;
        for i in 0..=segments {
            let angle = (part as f64 + i as f64 / segments as f64) * std::f64::consts::PI / 2.;
            let cos = angle.cos() as f32;
            let sin = angle.sin() as f32;
            let y = cy - radius * cos;
            let xl = left - radius * sin;
            let xr = right + radius * sin;
            let dp = if part == 0 {
                (delta - y).max(0.)
            } else {
                (height - y - delta).min(0.)
            };
            let edge = if part == 0 { -delta } else { delta };
            let alpha = f64::from(color.a);
            rows.push([
                vertex(xr, y, width - xr - delta, dp, alpha),
                vertex(xl, y, delta - xl, dp, alpha),
                vertex(xr, y, delta, edge, 0.),
                vertex(xl, y, -delta, edge, 0.),
            ]);
        }
    }
    let mut fill = Vec::with_capacity(rows.len() * 2);
    let mut ring = Vec::with_capacity(rows.len() * 4 + 2);
    for row in &rows {
        fill.extend([row[0], row[1]]);
    }
    let last = rows[rows.len() - 1];
    ring.extend([last[1], last[3]]);
    for row in rows.iter().rev() {
        ring.extend([row[0], row[2]]);
    }
    for row in &rows {
        ring.extend([row[1], row[3]]);
    }
    let (w, h) = placement.pixels;
    let mut image = Image::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let (px, py) = (f64::from(x) + 0.5, f64::from(y) + 0.5);
            let a = strip_alpha(&fill, px, py);
            let b = strip_alpha(&ring, px, py);
            // The original drawStrip passes use SourceOver.
            let alpha = (a + b * (1. - a / 255.)).round().clamp(0., 255.) as u8;
            image.set_pixel(x, y, Color { a: alpha, ..color });
        }
    }
    image
}
struct CachedDot {
    view: ImageView,
    last_used: u64,
}

#[derive(Default)]
pub struct ArtworkCache {
    #[cfg(feature = "native-tasks")]
    thumbnails: BTreeMap<
        String,
        (
            std::sync::Arc<lawn_dock::compositor_tasks::TaskPreview>,
            ImageView,
        ),
    >,
    embedded: BTreeMap<(u8, u32, bool), ImageView>,
    running_dots: BTreeMap<DotKey, CachedDot>,
    dot_cache_clock: u64,
}
impl ArtworkCache {
    #[cfg(feature = "native-tasks")]
    pub fn set_previews(
        &mut self,
        images: BTreeMap<String, std::sync::Arc<lawn_dock::compositor_tasks::TaskPreview>>,
    ) {
        self.thumbnails.retain(|key, _| images.contains_key(key));
        for (key, data) in images {
            if self
                .thumbnails
                .get(&key)
                .is_some_and(|(d, _)| std::sync::Arc::ptr_eq(d, &data))
            {
                continue;
            }
            let view = ImageView::new("");
            view.set_pixels(
                data.width,
                data.height,
                &data.argb,
                data.width as usize * 4,
                true,
                1.,
            );
            self.thumbnails.insert(key, (data, view));
        }
    }
    #[cfg(feature = "native-tasks")]
    fn preview(&mut self, i: &VisualItem, w: &Window, cx: &App) -> Option<Div> {
        let (data, view) = self.thumbnails.get(&i.key)?;
        let (iw, ih) = (data.width as f32, data.height as f32);
        let r = i.icon;
        let fit = (r.w / iw).min(r.h / ih);
        let x = ((r.w - iw * fit) / 2.).floor().max(0.);
        let y = ((r.h - ih * fit) / 2.).floor().max(0.);
        let fw = ((r.w + iw * fit) / 2.).ceil().min(r.w) - x;
        let fh = ((r.h + ih * fit) / 2.).ceil().min(r.h) - y;
        let thumb = absolute(Rect::new(x, y, fw, fh))
            .rounded(px((r.w * 2. / 54.).max(2.)))
            .overflow_hidden()
            .child(view.element(format!("minimized-preview-{}", i.key)));
        let side = (r.w * 0.42).round();
        let badge = absolute(Rect::new(r.w - side, r.h - side, side, side)).child(self.art(
            &i.artwork,
            &i.key,
            side.max(1.) as i32,
            false,
            w,
            cx,
        ));
        Some(
            absolute(r)
                .opacity(if i.dimmed { 0.65 } else { 1. })
                .child(thumb)
                .child(badge),
        )
    }
    fn dot(&mut self, dot: Rect, color: Color, scale: f64) -> Option<(Rect, ImageView)> {
        let p = dot_placement(dot, scale, color)?;
        self.dot_cache_clock = self.dot_cache_clock.saturating_add(1);
        if let Some(cached) = self.running_dots.get_mut(&p.key) {
            cached.last_used = self.dot_cache_clock;
            return Some((p.rect, cached.view.clone()));
        }
        let image = source_dot_mask(dot, scale, color, p);
        let view = ImageView::new("");
        view.set_image(&image, scale);
        // Keep the hard memory bound but discard just the least recently
        // used phase rather than invalidating every still-hot texture.
        if self.running_dots.len() >= DOT_CACHE_CAPACITY {
            let oldest = self
                .running_dots
                .iter()
                .min_by_key(|(_, cached)| cached.last_used)
                .map(|(key, _)| *key);
            if let Some(key) = oldest {
                self.running_dots.remove(&key);
            }
        }
        self.running_dots.insert(
            p.key,
            CachedDot {
                view: view.clone(),
                last_used: self.dot_cache_clock,
            },
        );
        Some((p.rect, view))
    }
    fn embedded(&mut self, kind: u8, logical: i32, scale: f64, dimmed: bool) -> Option<ImageView> {
        // SvgFace uses the source Painter::snappedRect extent (floor),
        // unlike ThemeIcon's explicitly rounded raster side.
        let pixels = (f64::from(logical.max(1)) * scale + 1e-4)
            .floor()
            .clamp(1., 1024.) as u32;
        let key = (kind, pixels, dimmed);
        if let Some(v) = self.embedded.get(&key) {
            return Some(v.clone());
        }
        let bytes = if kind == 0 {
            include_bytes!("../assets/launchpad.svg").as_slice()
        } else {
            include_bytes!("../assets/application-missing.svg").as_slice()
        };
        let mut image = icon_loader::render_svg_data(bytes, pixels, pixels)?;
        if dimmed {
            for pixel in image.bits_mut() {
                *pixel &= 0xff000000;
            }
        }
        let view = ImageView::new("");
        view.set_image(&image, scale);
        if self.embedded.len() >= 32 {
            self.embedded.clear();
        }
        self.embedded.insert(key, view.clone());
        Some(view)
    }
    fn art(
        &mut self,
        art: &Artwork,
        key: &str,
        logical: i32,
        dimmed: bool,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        let scale = f64::from(window.scale_factor());
        match art {
            Artwork::Launchpad | Artwork::Missing => {
                let kind = if matches!(art, Artwork::Launchpad) {
                    0
                } else {
                    1
                };
                let Some(view) = self.embedded(kind, logical, scale, false) else {
                    return div().size_full().into_any_element();
                };
                let mut element = div()
                    .relative()
                    .size_full()
                    .child(view.element(format!("embedded-{key}")));
                if dimmed && let Some(mask) = self.embedded(kind, logical, scale, true) {
                    element = element.child(
                        div()
                            .absolute()
                            .top(px(0.))
                            .left(px(0.))
                            .size_full()
                            .opacity(0.4)
                            .child(mask.element(format!("embedded-mask-{key}"))),
                    );
                }
                element.into_any_element()
            }
            Artwork::Theme { name, fallback } => {
                let theme = &Theme::current(cx).icon_theme;
                let pixels = (f64::from(logical.max(1)) * scale).round().clamp(1., 1024.) as u32;
                let first = theme_icon_resolution(theme, name, logical, scale);
                let second = theme_icon_resolution(theme, fallback, logical, scale);
                let mut el = div().relative().size_full();
                if let Some(src) =
                    icon_loader::provider_source(first.clone(), second.clone(), pixels)
                {
                    el = el.child(gpui::img(src).size_full());
                    if dimmed && let Some(res) = first.or(second) {
                        let mask = icon_loader::source_for(
                            res,
                            logical,
                            pixels,
                            Some(lawn_toolkit::ui::geometry::Color::rgb(0)),
                            true,
                        );
                        el = el.child(
                            div()
                                .absolute()
                                .top(px(0.))
                                .left(px(0.))
                                .size_full()
                                .opacity(0.4)
                                .child(gpui::img(mask).size_full()),
                        );
                    }
                } else if let Some(view) = self.embedded(1, logical, scale, false) {
                    el = el.child(view.element(format!("missing-{key}")));
                }
                el.into_any_element()
            }
        }
    }
}
pub fn absolute(r: Rect) -> Div {
    div()
        .absolute()
        .left(px(r.x))
        .top(px(r.y))
        .w(px(r.w.max(0.)))
        .h(px(r.h.max(0.)))
}
pub fn render_strip(
    frame: &VisualFrame,
    assets: &mut ArtworkCache,
    mode: MaterialMode,
    window: &mut Window,
    cx: &App,
) -> Div {
    let theme = Theme::current(cx);
    let mut root = div().relative().size_full();
    if frame.panel.valid() && mode == MaterialMode::OpaqueFallback {
        root = root.child(
            absolute(frame.panel)
                .rounded(px(frame.radius))
                .bg(gpui::Rgba::from(theme.second_background)),
        );
        if let Some(edge) = frame.docked_edge {
            use lawn_dock::presentation::Direction;
            let r = frame.panel;
            let patch = match edge {
                Direction::Bottom => Rect::new(r.x, r.bottom() - frame.radius, r.w, frame.radius),
                Direction::Left => Rect::new(r.x, r.y, frame.radius, r.h),
                Direction::Right => Rect::new(r.right() - frame.radius, r.y, frame.radius, r.h),
            };
            if patch.valid() {
                root = root.child(absolute(patch).bg(gpui::Rgba::from(theme.second_background)));
            }
        }
    }
    for d in &frame.dividers {
        if d.rect.valid() && d.opacity > 0. {
            let rgb = if theme.dark_mode { 0xffffff } else { 0 };
            let a = (d.opacity.clamp(0., 1.) * 255.).round() as u32;
            root = root.child(
                absolute(snapped_rect(d.rect, f64::from(window.scale_factor())))
                    .bg(rgba((rgb << 8) | a)),
            );
        }
    }
    for item in &frame.items {
        if item.icon.valid() && item.opacity > 0. {
            #[cfg(feature = "native-tasks")]
            if let Some(preview) = assets.preview(item, window, cx) {
                root = root.child(preview);
                continue;
            }
            root = root.child(
                absolute(artwork_paint_rect(item, f64::from(window.scale_factor())))
                    .opacity(item.opacity.clamp(0., 1.))
                    .child(assets.art(
                        &item.artwork,
                        &item.key,
                        item.raster_logical,
                        item.dimmed,
                        window,
                        cx,
                    )),
            );
        }
        if item.opacity >= 1.
            && let Some(dot) = item.dot.filter(|r| r.valid())
        {
            if let Some((rect, view)) =
                assets.dot(dot, theme.text, f64::from(window.scale_factor()))
            {
                root = root.child(absolute(rect).child(view.element(format!("dot-{}", item.key))));
            } else {
                // Defensive fallback for invalid/extreme display sizes only.
                root = root.child(
                    absolute(dot)
                        .rounded(px(dot.w.min(dot.h) / 2.))
                        .bg(gpui::Rgba::from(theme.text)),
                );
            }
        }
    }
    root
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn running_dot_subpixel_phase_has_a_bounded_moving_cache() {
        let scale = 1.5;
        let color = Color::rgb(0x323238);
        let mut keys = std::collections::BTreeSet::new();
        for i in 0..1024 {
            let x = 100. + i as f32 / 137.;
            let p = dot_placement(Rect::new(x, 81., 4., 4.), scale, color).unwrap();
            keys.insert(p.key);
            let original_x = f64::from(x) * scale;
            let raster_x = f64::from(p.rect.x) * scale + p.phase_x;
            assert!((raster_x - original_x).abs() <= 1. / 32. + 1e-4);
        }
        // A moving horizontal strip must not rasterize a new texture for
        // every floating point pointer coordinate.
        assert!(keys.len() <= 16, "{} phases", keys.len());
    }
    #[test]
    fn moving_dock_reuses_running_dot_masks() {
        use lawn_dock::presentation::*;
        let options = DockOptions {
            magnified_icon_size: 96,
            ..Default::default()
        };
        let mut apps = DockPresentation::default();
        let mut minimized = DockPresentation::default();
        let mut layout = DockLayout::new(DockMetrics::for_icon_size(options.icon_size));
        let keys = (0..12).map(|i| format!("app-{i}")).collect::<Vec<_>>();
        apps.set_keys(&keys);
        layout.update_metrics(
            options,
            Some(1920),
            keys.len(),
            false,
            &mut apps,
            &mut minimized,
            false,
        );
        let scale = 1.5;
        let window = RectI::new(
            0,
            0,
            1920,
            layout.window_across(options, scale, layout.window_thickness(options)),
        );
        let mut magnifier = DockMagnifier::default();
        magnifier.set_enabled(true);
        let mut cache = ArtworkCache::default();
        let color = Color::rgb(0x323238);
        let mut misses = 0;
        for frame in 0..90 {
            if frame < 67 {
                magnifier.track(560. + 800. * f64::from(frame) / 67.);
            } else if frame == 67 {
                magnifier.leave();
            }
            magnifier.advance(f64::from(frame) * 1000. / 60.);
            let g = layout
                .geometry(options, window, scale, &apps, &minimized, &magnifier)
                .unwrap();
            for entry in apps.entries() {
                let d = g.application_slot(&apps, entry).unwrap().dot;
                let dot = Rect::new(d.x as f32, d.y as f32, d.width as f32, d.height as f32);
                let key = dot_placement(dot, scale, color).unwrap().key;
                misses += usize::from(!cache.running_dots.contains_key(&key));
                assert!(cache.dot(dot, color, scale).is_some());
            }
        }
        assert_eq!(misses, 16);
        assert_eq!(cache.running_dots.len(), 16);
        assert!(!magnifier.is_moving());
    }
    #[test]
    fn running_dot_cache_retains_hot_entries_at_capacity() {
        let mut cache = ArtworkCache::default();
        let dot = Rect::new(100., 81., 4., 4.);
        let hot = Color::rgb(0x000000);
        let hot_key = dot_placement(dot, 1., hot).unwrap().key;
        for i in 0..DOT_CACHE_CAPACITY {
            assert!(cache.dot(dot, Color::rgb(i as u32), 1.).is_some());
        }
        assert_eq!(cache.running_dots.len(), DOT_CACHE_CAPACITY);
        assert!(cache.dot(dot, hot, 1.).is_some());
        let cold_key = dot_placement(dot, 1., Color::rgb(1)).unwrap().key;
        assert!(cache.dot(dot, Color::rgb(0xffffff), 1.).is_some());
        assert_eq!(cache.running_dots.len(), DOT_CACHE_CAPACITY);
        assert!(cache.running_dots.contains_key(&hot_key));
        assert!(!cache.running_dots.contains_key(&cold_key));
    }
    #[test]
    fn source_divider_and_icon_device_snapping() {
        let r = snapped_rect(Rect::new(784.5, 22., 1., 48.), 1.);
        assert_eq!(r, Rect::new(785., 22., 1., 48.));
        let r = snapped_rect(Rect::new(784.5, 22., 1., 48.), 1.5);
        assert!((r.x * 1.5 - 1177.).abs() < 1e-3);
        assert!((r.w * 1.5 - 1.).abs() < 1e-3);
        let mut item = VisualItem {
            key: "a".into(),
            label: "a".into(),
            artwork: Artwork::Launchpad,
            icon: Rect::new(571., 19., 54., 54.),
            slot: Rect::default(),
            dot: None,
            opacity: 1.,
            raster_logical: 54,
            dimmed: false,
            interactive: true,
        };
        let svg = artwork_paint_rect(&item, 1.25);
        assert!((svg.w * 1.25 - 67.).abs() < 1e-3);
        item.artwork = Artwork::Theme {
            name: "folder".into(),
            fallback: "folder".into(),
        };
        let themed = artwork_paint_rect(&item, 1.25);
        assert!((themed.w * 1.25 - 68.).abs() < 1e-3);
        let themed = artwork_paint_rect(&item, 1.5);
        assert!((themed.y * 1.5 - 29.).abs() < 1e-3);
        assert_eq!(item.icon, Rect::new(571., 19., 54., 54.));
        item.raster_logical = 96;
        item.icon = Rect::new(520.77, 58.77, 88.23, 88.23);
        assert_eq!(artwork_paint_rect(&item, 1.5), item.icon);
    }
    #[test]
    fn source_running_dot_alpha_and_phase_cache_key() {
        // Actual original reference floating-bottom-light@1x-content.png
        // ROI x734..742,y79..87; source 4px dot with its AA fringe.
        let alpha: [[u8; 8]; 8] = [
            [0, 0, 0, 0, 0, 0, 0, 0],
            [0, 0, 0, 32, 32, 0, 0, 0],
            [0, 0, 90, 170, 179, 90, 0, 0],
            [0, 32, 179, 255, 255, 170, 32, 0],
            [0, 32, 170, 255, 255, 179, 32, 0],
            [0, 0, 90, 179, 170, 90, 0, 0],
            [0, 0, 0, 32, 32, 0, 0, 0],
            [0, 0, 0, 0, 0, 0, 0, 0],
        ];
        let dot = Rect::new(736., 81., 4., 4.);
        let color = Color::rgb(0x323238);
        let p = dot_placement(dot, 1., color).unwrap();
        assert_eq!(p.pixels, (8, 8));
        let mask = source_dot_mask(dot, 1., color, p);
        for (y, row) in alpha.iter().enumerate() {
            for (x, wanted) in row.iter().enumerate() {
                let c = mask.pixel(x as u32, y as u32);
                assert_eq!(c.a, *wanted, "source alpha at {x},{y}");
            }
        }
        let a = dot_placement(dot, 1.5, color).unwrap().key;
        let b = dot_placement(Rect::new(806., 81., 4., 4.), 1.5, color)
            .unwrap()
            .key;
        assert_eq!(a, b);
        assert_ne!(
            a,
            dot_placement(Rect::new(806.25, 81., 4., 4.), 1.5, color)
                .unwrap()
                .key
        );
        assert_ne!(
            a,
            dot_placement(dot, 1.5, Color::rgb(0xffffff)).unwrap().key
        );
    }
}
