// SPDX-License-Identifier: MIT
//! Actual GPUI offscreen capture of the production Dock presentation and
//! render_strip. Geometry comes from the caller's production layout builder;
//! there is intentionally no second Dock layout in this test module.
use crate::dock_view::{Artwork, ArtworkCache, MaterialMode, Rect, VisualFrame, render_strip};
use gpui::{
    AppContext, Context, HeadlessAppContext, IntoElement, ParentElement, Render, Styled, Window,
    div, px, rgb, size,
};
use image::RgbaImage;
use lawn_toolkit::ui::theme::Theme;
use std::{
    collections::BTreeMap,
    error::Error,
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Left,
    Bottom,
    Right,
}

#[derive(Clone, Copy, Debug)]
pub struct Case {
    pub name: &'static str,
    pub edge: Edge,
    pub docked: bool,
    pub dark: bool,
    pub icon_size: i32,
    pub magnified_size: i32,
    pub opaque_backdrop: bool,
}

pub const CASES: [Case; 12] = [
    Case {
        name: "floating-bottom-light",
        edge: Edge::Bottom,
        docked: false,
        dark: false,
        icon_size: 54,
        magnified_size: 0,
        opaque_backdrop: false,
    },
    Case {
        name: "floating-bottom-dark",
        edge: Edge::Bottom,
        docked: false,
        dark: true,
        icon_size: 54,
        magnified_size: 0,
        opaque_backdrop: false,
    },
    Case {
        name: "docked-bottom-light",
        edge: Edge::Bottom,
        docked: true,
        dark: false,
        icon_size: 54,
        magnified_size: 0,
        opaque_backdrop: false,
    },
    Case {
        name: "docked-bottom-dark",
        edge: Edge::Bottom,
        docked: true,
        dark: true,
        icon_size: 54,
        magnified_size: 0,
        opaque_backdrop: false,
    },
    Case {
        name: "floating-left-light",
        edge: Edge::Left,
        docked: false,
        dark: false,
        icon_size: 54,
        magnified_size: 0,
        opaque_backdrop: false,
    },
    Case {
        name: "floating-right-dark",
        edge: Edge::Right,
        docked: false,
        dark: true,
        icon_size: 54,
        magnified_size: 0,
        opaque_backdrop: false,
    },
    Case {
        name: "docked-left-light",
        edge: Edge::Left,
        docked: true,
        dark: false,
        icon_size: 54,
        magnified_size: 0,
        opaque_backdrop: false,
    },
    Case {
        name: "docked-right-dark",
        edge: Edge::Right,
        docked: true,
        dark: true,
        icon_size: 54,
        magnified_size: 0,
        opaque_backdrop: false,
    },
    Case {
        name: "floating-bottom-opaque-light",
        edge: Edge::Bottom,
        docked: false,
        dark: false,
        icon_size: 54,
        magnified_size: 0,
        opaque_backdrop: true,
    },
    Case {
        name: "floating-bottom-opaque-dark",
        edge: Edge::Bottom,
        docked: false,
        dark: true,
        icon_size: 54,
        magnified_size: 0,
        opaque_backdrop: true,
    },
    Case {
        name: "floating-bottom-large",
        edge: Edge::Bottom,
        docked: false,
        dark: false,
        icon_size: 72,
        magnified_size: 0,
        opaque_backdrop: false,
    },
    Case {
        name: "floating-bottom-magnified",
        edge: Edge::Bottom,
        docked: false,
        dark: false,
        icon_size: 54,
        magnified_size: 96,
        opaque_backdrop: false,
    },
];

/// The production adapter supplies actual configured window bounds,
/// resting panel bounds, the actual production frame, and explicit mapping
/// from fixture identifiers to production item keys, never guessed boxes.
#[derive(Clone)]
pub struct Fixture {
    pub window_screen: Rect,
    pub panel_rest: Rect,
    pub frame: VisualFrame,
    /// e.g. "launchpad" -> native app key; exactly 4 canonical items.
    pub keys: BTreeMap<String, String>,
    /// Optional real material/request declarations from production owner.
    pub material: BTreeMap<String, f64>,
}

struct View {
    frame: VisualFrame,
    assets: ArtworkCache,
    backdrop: u32,
}
impl Render for View {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // GPUI readback is opaque. Two actual composites permit alpha/ink
        // comparison without making up a transparent screenshot.
        div()
            .relative()
            .size_full()
            .bg(rgb(self.backdrop))
            .child(render_strip(
                &self.frame,
                &mut self.assets,
                MaterialMode::TransparentFixture,
                window,
                cx,
            ))
    }
}

fn capture(
    fixture: &Fixture,
    case: Case,
    scale: f32,
    backdrop: u32,
    path: &Path,
) -> Result<RgbaImage> {
    let bounds = fixture.window_screen;
    if !bounds.valid() || bounds.w > 4096. || bounds.h > 2160. {
        return Err(io::Error::other("production Dock window size invalid").into());
    }
    let expected = (
        (bounds.w * scale).round() as u32,
        (bounds.h * scale).round() as u32,
    );
    let mut theme = if case.dark {
        Theme::dark()
    } else {
        Theme::light()
    };
    theme.font_family = "Noto Sans".to_owned();
    theme.icon_theme = "Cutefish".to_owned();
    let mut app = HeadlessAppContext::with_platform(
        gpui_platform::current_text_system(),
        Arc::new(()),
        gpui_platform::current_headless_renderer,
    );
    app.update(|app| {
        lawn_toolkit::ui::init(app);
        Theme::set_current(theme, app);
    });
    let frame = fixture.frame.clone();
    let window = app.open_window(size(px(bounds.w), px(bounds.h)), move |_, app| {
        app.new(|_| View {
            frame,
            assets: ArtworkCache::default(),
            backdrop,
        })
    })?;
    // Explicitly set DPI; TestWindow defaults to 2x.
    app.simulate_window_scale_factor_change(window.into(), scale);
    app.run_until_parked();
    // Render real production ImageView/icon-provider elements and let
    // their deferred decode complete before the measured second paint.
    for _ in 0..2 {
        app.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))?;
        app.run_until_parked();
    }
    let rgba = app.capture_screenshot(window.into())?;
    rgba.save(path)?;
    if rgba.dimensions() != expected {
        return Err(io::Error::other(format!(
            "actual captured {:?}, expected {:?}",
            rgba.dimensions(),
            expected
        ))
        .into());
    }
    Ok(rgba)
}

fn alpha_at(black: &RgbaImage, white: &RgbaImage, x: u32, y: u32) -> u8 {
    let b = black.get_pixel(x, y).0;
    let w = white.get_pixel(x, y).0;
    let mut diff = [0i16; 3];
    for i in 0..3 {
        diff[i] = (i16::from(w[i]) - i16::from(b[i])).clamp(0, 255);
    }
    diff.sort_unstable();
    (255 - diff[1]) as u8
}

fn ink_bounds(
    black: &RgbaImage,
    white: &RgbaImage,
    rect: Rect,
    scale: f32,
) -> Option<(u32, u32, u32, u32)> {
    let (w, h) = black.dimensions();
    let left = (rect.x * scale).floor().max(0.) as u32;
    let top = (rect.y * scale).floor().max(0.) as u32;
    let right = (rect.right() * scale).ceil().max(0.) as u32;
    let bottom = (rect.bottom() * scale).ceil().max(0.) as u32;
    let mut bbox: Option<(u32, u32, u32, u32)> = None;
    for y in top.min(h)..bottom.min(h) {
        for x in left.min(w)..right.min(w) {
            if alpha_at(black, white, x, y) <= 8 {
                continue;
            }
            bbox = Some(match bbox {
                None => (x, y, x + 1, y + 1),
                Some((l, t, r, b)) => (l.min(x), t.min(y), r.max(x + 1), b.max(y + 1)),
            });
        }
    }
    bbox.map(|(l, t, r, b)| (l, t, r - l, b - t))
}

fn record(out: &mut String, name: &str, r: Rect, scale: f32, running: bool, asset: &str) {
    let left = (r.x * scale).floor() as i32;
    let top = (r.y * scale).floor() as i32;
    let right = (r.right() * scale).ceil() as i32;
    let bottom = (r.bottom() * scale).ceil() as i32;
    use std::fmt::Write as _;
    writeln!(
        out,
        "{name}\t{}\t{}\t{}\t{}\t{left}\t{top}\t{}\t{}\t{}\t{asset}",
        r.x,
        r.y,
        r.w,
        r.h,
        right - left,
        bottom - top,
        u8::from(running)
    )
    .unwrap();
}

/// The adapter must exercise the same layout/motion path used by the real
/// production Dock, with synthetic fixed input model and no user services.
pub fn run(output: PathBuf, layout: impl Fn(Case, f32) -> Result<Fixture>) -> Result<()> {
    fs::create_dir_all(&output)?;
    if fs::read_dir(&output)?.next().is_some() {
        return Err(io::Error::other("visual evidence directory must be empty").into());
    }
    let mut index = String::from("case\tscale\tpixel_width\tpixel_height\tblack\twhite\n");
    for case in CASES {
        for (scale, suffix) in [(1., "1"), (1.5, "1.5"), (2., "2")] {
            let fixture = layout(case, scale)?;
            if fixture.keys.len() != 4 || fixture.frame.items.len() != 4 {
                return Err(io::Error::other(format!(
                    "{} production fixture item count",
                    case.name
                ))
                .into());
            }
            let prefix = format!("{}@{suffix}x", case.name);
            let black_name = format!("{prefix}-black.png");
            let white_name = format!("{prefix}-white.png");
            let black = capture(&fixture, case, scale, 0, &output.join(&black_name))?;
            let white = capture(&fixture, case, scale, 0xffffff, &output.join(&white_name))?;
            assert_eq!(black.dimensions(), white.dimensions());
            use std::fmt::Write as _;
            writeln!(
                &mut index,
                "{}\t{}\t{}\t{}\t{}\t{}",
                case.name,
                suffix,
                black.width(),
                black.height(),
                black_name,
                white_name
            )?;
            let mut regions = String::from(
                "component\tx\ty\twidth\theight\tpixel_x\tpixel_y\tpixel_width\tpixel_height\trunning\ticon\n",
            );
            record(
                &mut regions,
                "window_screen",
                fixture.window_screen,
                scale,
                false,
                "",
            );
            record(
                &mut regions,
                "panel_rest",
                fixture.panel_rest,
                scale,
                false,
                "",
            );
            record(
                &mut regions,
                "panel_drawn",
                fixture.frame.panel,
                scale,
                false,
                "",
            );
            for (i, divider) in fixture.frame.dividers.iter().enumerate() {
                record(
                    &mut regions,
                    if i == 0 {
                        "divider"
                    } else {
                        "trailing_divider"
                    },
                    divider.rect,
                    scale,
                    false,
                    "",
                );
            }
            let mut ink = String::from("component\tx\ty\twidth\theight\n");
            for canonical in ["launchpad", "files", "terminal", "trash"] {
                let key = fixture
                    .keys
                    .get(canonical)
                    .ok_or_else(|| io::Error::other("missing canonical fixture key"))?;
                let item = fixture
                    .frame
                    .items
                    .iter()
                    .find(|item| &item.key == key)
                    .ok_or_else(|| io::Error::other("production frame missing item"))?;
                let running = item.dot.is_some();
                if running != (canonical == "terminal") {
                    return Err(io::Error::other(format!(
                        "{} incorrect running-dot state for {canonical}",
                        case.name
                    ))
                    .into());
                }
                let art = match &item.artwork {
                    Artwork::Launchpad => "launchpad.svg",
                    Artwork::Missing => "application-missing.svg",
                    Artwork::Theme { name, .. } => name,
                };
                record(
                    &mut regions,
                    &format!("slot_{canonical}"),
                    item.slot,
                    scale,
                    false,
                    "",
                );
                record(
                    &mut regions,
                    &format!("icon_{canonical}"),
                    item.icon,
                    scale,
                    running,
                    art,
                );
                let (x, y, w, h) =
                    ink_bounds(&black, &white, item.icon, scale).ok_or_else(|| {
                        io::Error::other(format!(
                            "{} @{scale}x has no actual {canonical} icon pixels",
                            case.name
                        ))
                    })?;
                writeln!(&mut ink, "icon_{canonical}\t{x}\t{y}\t{w}\t{h}")?;
                if let Some(dot) = item.dot {
                    record(&mut regions, "dot_terminal", dot, scale, true, "");
                    let (x, y, w, h) = ink_bounds(&black, &white, dot, scale).ok_or_else(|| {
                        io::Error::other(format!("{} @{scale}x actual dot invisible", case.name))
                    })?;
                    writeln!(&mut ink, "dot_terminal\t{x}\t{y}\t{w}\t{h}")?;
                }
            }
            fs::write(output.join(format!("{prefix}.regions.tsv")), regions)?;
            fs::write(output.join(format!("{prefix}.ink.tsv")), ink)?;
            let mut material = String::from("property\tvalue\n");
            writeln!(&mut material, "corner_radius\t{}", fixture.frame.radius)?;
            for (key, value) in &fixture.material {
                if !value.is_finite() || key.contains(['\t', '\n']) {
                    return Err(io::Error::other("invalid material declaration").into());
                }
                writeln!(&mut material, "{key}\t{value}")?;
            }
            fs::write(output.join(format!("{prefix}.material.tsv")), material)?;
            println!(
                "actual production Dock {prefix}: {}×{} black/white render + measured source frame",
                black.width(),
                black.height()
            );
        }
    }
    fs::write(output.join("cases.tsv"), index)?;
    fs::write(
        output.join("fixture.txt"),
        "Actual GPUI production Dock view; fixed synthetic task model; no live display/service; 36 pairs of black/white WGPU renders for alpha inference, no claimed compositor glass pixels.\n",
    )?;
    Ok(())
}
