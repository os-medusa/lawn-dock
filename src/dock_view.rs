// SPDX-License-Identifier: MIT
//! Production and visual fixture renderer of the actual source-shaped strip.
use gpui::{
    AnyElement, App, Bounds, Div, IntoElement, ParentElement, Pixels, Styled, Window, div, point,
    px, rgba, size,
};
use lawn_toolkit::ui::{
    icon::theme_icon_resolution, icon_loader, image_view::ImageView, theme::Theme,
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
#[derive(Default)]
pub struct ArtworkCache {
    embedded: BTreeMap<(u8, u32, bool), ImageView>,
}
impl ArtworkCache {
    fn embedded(&mut self, kind: u8, logical: i32, scale: f64, dimmed: bool) -> Option<ImageView> {
        let pixels = (f64::from(logical.max(1)) * scale.max(1.))
            .round()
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
            root = root.child(absolute(d.rect).bg(rgba((rgb << 8) | a)));
        }
    }
    for item in &frame.items {
        if item.icon.valid() && item.opacity > 0. {
            root = root.child(
                absolute(item.icon)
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
            root = root.child(
                absolute(dot)
                    .rounded(px(dot.w.min(dot.h) / 2.))
                    .bg(gpui::Rgba::from(theme.text)),
            );
        }
    }
    root
}
