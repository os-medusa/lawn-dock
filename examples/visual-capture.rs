// SPDX-License-Identifier: MIT
//! Explicit opt-in fixture. Reuses the actual production DockLayout,
//! StripState, artwork renderer and default material model.
// The shared production modules also contain live-input paths that this
// isolated capture-only executable deliberately never calls.
#[allow(dead_code)]
#[path = "../src/dock_layout.rs"]
mod dock_layout;
#[allow(dead_code)]
#[path = "../src/dock_view.rs"]
mod dock_view;
#[path = "../src/visual_capture.rs"]
mod visual_capture;

use dock_layout::{APPS_KEY, Item, StripState, TRASH_KEY, apps_item, trash_item};
use dock_view::{Artwork, Rect};
use lawn_dock::{
    material,
    presentation::{Direction, DockOptions, DockStyle, RectI},
};
use std::{collections::BTreeMap, error::Error, io};
use visual_capture::{Case, Edge, Fixture};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn rect(r: RectI) -> Rect {
    Rect::new(r.x as f32, r.y as f32, r.width as f32, r.height as f32)
}
fn fixture(case: Case, _capture_scale: f32) -> Result<Fixture> {
    let items = [
        apps_item(),
        Item {
            key: "files".into(),
            label: "Files".into(),
            artwork: Artwork::Theme {
                name: "folder".into(),
                fallback: "folder".into(),
            },
            running: false,
            pinned: true,
            interactive: true,
        },
        Item {
            key: "terminal".into(),
            label: "Terminal".into(),
            artwork: Artwork::Theme {
                name: "utilities-terminal".into(),
                fallback: "application-x-executable".into(),
            },
            running: true,
            pinned: true,
            interactive: true,
        },
    ];
    let options = DockOptions {
        direction: match case.edge {
            Edge::Left => Direction::Left,
            Edge::Bottom => Direction::Bottom,
            Edge::Right => Direction::Right,
        },
        style: if case.docked {
            DockStyle::Docked
        } else {
            DockStyle::Floating
        },
        icon_size: case.icon_size,
        magnified_icon_size: case.magnified_size,
        ..Default::default()
    };
    // Exact original fixture uses a 1440x960 logical output and 32px top
    // exclusive zone. It varies the actual Toolkit raster scale, not the
    // Shell::Output or ShellWindow layout scale; mirror that condition.
    // Native fractional-output geometry is separately covered by the
    // production presentation tests.
    let output = RectI::new(0, 0, 1440, 960);
    let work = RectI::new(0, 32, 1440, 928);
    let layout_scale = 1.;
    let mut strip = StripState::default();
    let bound = if options.direction == Direction::Bottom {
        output.width
    } else {
        work.height
    };
    strip.update(&items, trash_item(false), options, Some(bound), false);
    let window = strip
        .layout
        .window_rect(options, output, work, layout_scale)
        .ok_or_else(|| io::Error::other("production source Dock layout has no window"))?;
    let (initial, _) = strip
        .frame(options, window, layout_scale, None)
        .ok_or_else(|| io::Error::other("production source Dock layout has no frame"))?;
    if case.magnified_size > 0 {
        // The original real reference points at Files and advances its
        // actual DockMagnifier to settled 96px, without a mocked scale.
        let files = initial
            .items
            .iter()
            .find(|item| item.key == "files")
            .ok_or_else(|| io::Error::other("Files slot missing from real Dock presentation"))?;
        strip.magnifier.set_enabled(true);
        let focus = if options.direction == Direction::Bottom {
            files.icon.x + files.icon.w / 2.
        } else {
            files.icon.y + files.icon.h / 2.
        };
        strip.track(f64::from(focus));
        // Actual motion API caps frame delta; deterministic source frame
        // ticks, not a giant elapsed jump, reach the genuine settled state.
        for tick in 0..64 {
            strip.advance(f64::from(tick) * 16.);
            if !strip.moving() {
                break;
            }
        }
        if strip.moving() || (strip.magnifier.amount() - 1.).abs() > 1e-6 {
            return Err(io::Error::other("real Dock magnifier did not settle").into());
        }
    }
    let (frame, geometry) = strip
        .frame(options, window, layout_scale, None)
        .ok_or_else(|| io::Error::other("production Dock geometry missing"))?;
    let keys = [
        ("launchpad", APPS_KEY),
        ("files", "files"),
        ("terminal", "terminal"),
        ("trash", TRASH_KEY),
    ]
    .into_iter()
    .map(|(canonical, key)| (canonical.into(), key.into()))
    .collect();
    let mut declarations = BTreeMap::from([("edge_gap".into(), f64::from(options.edge_gap()))]);
    if !case.opaque_backdrop {
        // Source default native material calculation, not capture of glass
        // pixels nor a claim that a headless client sent a live request.
        let glass = material::glass(case.dark, 0.5);
        for (key, value) in [
            ("blur_sigma", glass.blur_sigma),
            ("bevel", glass.bevel),
            ("depth", glass.depth),
            ("ior", glass.ior),
            ("profile", glass.profile),
            ("displacement", glass.displacement),
            ("chroma", glass.chroma),
            ("rim", glass.rim),
            ("saturation", glass.saturation),
            ("tint_red", glass.tint_red),
            ("tint_green", glass.tint_green),
            ("tint_blue", glass.tint_blue),
            ("tint_alpha", glass.tint_alpha),
        ] {
            declarations.insert(key.to_owned(), value);
        }
    }
    // The actual opaque-backdrop compositor state is not yet exposed to
    // the standalone Dock. Do not invent a matching .7 material request.
    Ok(Fixture {
        window_screen: rect(window),
        panel_rest: rect(geometry.rest_panel),
        frame,
        keys,
        material: declarations,
    })
}

fn verify_fixture_theme() -> Result<()> {
    use lawn_toolkit::ui::icon::theme_icon_resolution;
    // Fail before rendering rather than quietly capturing the missing-app
    // glyph when the authenticated reference icon tree is not discoverable.
    let roots = std::env::var_os("XDG_DATA_DIRS")
        .ok_or("fixture XDG_DATA_DIRS must contain the reference icon tree")?;
    let roots: Vec<_> = std::env::split_paths(&roots)
        .filter_map(|root| root.join("icons").canonicalize().ok())
        .collect();
    if roots.is_empty() {
        return Err("reference icon tree is not available".into());
    }
    for logical in [54, 72, 96] {
        for scale in [1., 1.5, 2.] {
            for (name, fallback) in [
                ("folder", "folder"),
                ("utilities-terminal", "application-x-executable"),
                ("user-trash-empty", "user-trash"),
            ] {
                let icon = theme_icon_resolution("Cutefish", name, logical, scale)
                    .or_else(|| theme_icon_resolution("Cutefish", fallback, logical, scale))
                    .ok_or_else(|| {
                        io::Error::other(format!("reference theme icon {name} missing"))
                    })?;
                let path = icon.path.canonicalize()?;
                if !roots.iter().any(|root| path.starts_with(root)) {
                    return Err(io::Error::other(format!(
                        "reference theme icon {name} resolved outside fixture: {}",
                        path.display()
                    ))
                    .into());
                }
                println!(
                    "reference theme {name} {logical}@{scale}: {}",
                    path.display()
                );
            }
        }
    }
    Ok(())
}
fn main() -> Result<()> {
    verify_fixture_theme()?;
    let output = std::env::args_os()
        .nth(1)
        .ok_or("output evidence directory required")?;
    visual_capture::run(output.into(), fixture)
}
