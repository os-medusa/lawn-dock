// SPDX-License-Identifier: MIT
//! GPUI layer-shell launcher, or explicit ordinary toplevel pin manager.
use gpui::{
    App, AppContext, Bounds, Context, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, TitlebarOptions, Window, WindowBounds, WindowOptions, div,
    px, rgb, size,
};
use gpui::{
    WindowKind,
    layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions},
};
use lawn_dock::{APP_ID, Application, Catalog, Pins, Tasks, dock_entries, launch};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

pub fn run(catalog: Catalog, pins: Pins, path: PathBuf, native: bool) {
    let icons: BTreeMap<_, _> = catalog
        .applications()
        .filter_map(|app| icon_path(app).map(|path| (app.id.clone(), path)))
        .collect();
    gpui_platform::application().run(move |cx: &mut App| {
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let width = if native {
            (pins.ids().len() as f32 * 107. + 32.).clamp(260., 760.)
        } else {
            760.
        };
        let height = if native { 142. } else { 480. };
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(width), px(height)),
                cx,
            ))),
            kind: if native {
                WindowKind::LayerShell(LayerShellOptions {
                    namespace: APP_ID.to_owned(),
                    layer: Layer::Top,
                    anchor: Anchor::BOTTOM,
                    exclusive_zone: Some(px(height)),
                    keyboard_interactivity: KeyboardInteractivity::None,
                    ..Default::default()
                })
            } else {
                WindowKind::Normal
            },
            titlebar: if native {
                None
            } else {
                Some(TitlebarOptions {
                    title: Some("Lawn Dock — pin manager".into()),
                    ..Default::default()
                })
            },
            app_id: Some(APP_ID.to_owned()),
            ..Default::default()
        };
        let task = cx.open_window(options, move |_, cx| {
            cx.new(|_| Preview {
                catalog,
                pins,
                path,
                status: String::new(),
                native,
                icons,
            })
        });
        cx.spawn(async move |cx: &mut gpui::AsyncApp| {
            if let Err(error) = task.await {
                eprintln!("Cannot open dock window: {error}");
                let _ = cx.update(|cx| cx.quit());
                std::process::exit(1);
            }
        })
        .detach();
    });
}

struct Preview {
    catalog: Catalog,
    pins: Pins,
    path: PathBuf,
    status: String,
    native: bool,
    icons: BTreeMap<String, PathBuf>,
}
impl Preview {
    fn toggle(&mut self, id: &str, cx: &mut Context<Self>) {
        let mut updated = self.pins.clone();
        if !updated.unpin(id) {
            updated.pin(id);
        }
        match updated.save(&self.path) {
            Ok(()) => {
                self.pins = updated;
                self.status.clear();
            }
            Err(error) => self.status = format!("Cannot save pins: {error}"),
        }
        cx.notify();
    }
    fn open(&mut self, id: &str, cx: &mut Context<Self>) {
        self.status = match self.catalog.get(id) {
            Some(app) => match launch(app) {
                Ok(mut child) => {
                    // Reap only this short-lived GIO launcher, never poll applications.
                    std::thread::spawn(move || match child.wait() {
                        Ok(status) if status.success() => {}
                        Ok(status) => eprintln!("GIO launch failed: {status}"),
                        Err(error) => eprintln!("GIO launch failed: {error}"),
                    });
                    format!("Launch requested: {}", app.name)
                }
                Err(error) => format!("Cannot request launch: {error}"),
            },
            None => format!("Not installed: {id}"),
        };
        cx.notify();
    }
}

fn icon_path(app: &Application) -> Option<PathBuf> {
    // Initial preview only: common raster theme locations, with text fallback.
    let name = Path::new(&app.icon);
    if name.is_absolute() && name.extension().is_some_and(|e| e == "png") && name.is_file() {
        return Some(name.to_owned());
    }
    if app.icon.is_empty() || name.components().count() != 1 || name.file_name().is_none() {
        return None;
    }
    let name = if app.icon.ends_with(".png") {
        app.icon.clone()
    } else {
        format!("{}.png", app.icon)
    };
    for root in lawn_dock::data_roots() {
        for theme in ["hicolor", "Adwaita", "breeze"] {
            for size in ["48x48", "64x64", "32x32", "128x128", "256x256"] {
                let candidate = root
                    .join("icons")
                    .join(theme)
                    .join(size)
                    .join("apps")
                    .join(&name);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
        let candidate = root.join("pixmaps").join(&name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

impl Render for Preview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dock = dock_entries(&self.pins, &Tasks::Unavailable);
        let pinned = dock
            .into_iter()
            .map(|row| {
                let app = self.catalog.get(&row.id);
                let label = app
                    .map(|a| a.name.clone())
                    .unwrap_or_else(|| row.id.clone());
                let open_id = row.id.clone();
                let remove_id = row.id.clone();
                let icon = self.icons.get(&row.id).cloned();
                let initials = label
                    .chars()
                    .filter(|c| c.is_alphanumeric())
                    .take(1)
                    .collect::<String>();
                div()
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(6.))
                    .w(px(100.))
                    .child(
                        div()
                            .id(format!("open:{}", row.id))
                            .cursor_pointer()
                            .rounded(px(12.))
                            .bg(rgb(0x354258))
                            .size(px(52.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(if let Some(path) = icon {
                                gpui::img(path).size(px(42.)).into_any_element()
                            } else {
                                div().text_size(px(24.)).child(initials).into_any_element()
                            })
                            .on_click(cx.listener(move |s, _, _, cx| s.open(&open_id, cx))),
                    )
                    .child(
                        div()
                            .w_full()
                            .overflow_hidden()
                            .text_size(px(12.))
                            .child(label),
                    )
                    .child(
                        div()
                            .id(format!("remove:{}", row.id))
                            .cursor_pointer()
                            .text_color(rgb(0xC5CBD7))
                            .text_size(px(11.))
                            .child("Unpin")
                            .on_click(cx.listener(move |s, _, _, cx| s.toggle(&remove_id, cx))),
                    )
            })
            .collect::<Vec<_>>();
        if self.native {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .p(px(8.))
                .gap(px(4.))
                .bg(rgb(0x242D3C))
                .text_color(rgb(0xF3F6FD))
                .child(
                    div()
                        .id("native-pins")
                        .flex_1()
                        .flex()
                        .gap(px(7.))
                        .overflow_x_scroll()
                        .children(pinned),
                )
                .child(div().text_size(px(11.)).text_color(rgb(0xAFC1D8)).child(
                    if self.pins.ids().is_empty() {
                        "No pins. Run lawn-dock --preview to add apps, then restart dock."
                            .to_owned()
                    } else if self.status.is_empty() {
                        "Launcher · task controls unavailable".to_owned()
                    } else {
                        self.status.clone()
                    },
                ))
                .into_any_element();
        }
        let mut apps: Vec<_> = self.catalog.applications().collect();
        apps.sort_by_key(|a| a.name.to_lowercase());
        let available = apps
            .into_iter()
            .filter(|a| !self.pins.ids().contains(&a.id))
            .map(|app| {
                let open_id = app.id.clone();
                let pin_id = app.id.clone();
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .px(px(8.))
                    .py(px(5.))
                    .child(
                        div()
                            .id(format!("launch:{}", app.id))
                            .cursor_pointer()
                            .flex_1()
                            .overflow_hidden()
                            .child(app.name.clone())
                            .on_click(cx.listener(move |s, _, _, cx| s.open(&open_id, cx))),
                    )
                    .child(
                        div()
                            .id(format!("pin:{}", app.id))
                            .cursor_pointer()
                            .text_color(rgb(0x7DC9F1))
                            .child("+ Pin")
                            .on_click(cx.listener(move |s, _, _, cx| s.toggle(&pin_id, cx))),
                    )
            })
            .collect::<Vec<_>>();
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(16.))
            .bg(rgb(0x161C26))
            .text_color(rgb(0xF3F6FD))
            .child(div().text_size(px(20.)).child("Lawn Dock"))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(0xAFC1D8))
                    .child("Preview • task tracking unavailable • no compositor dock role"),
            )
            .child(
                div()
                    .id("pinned")
                    .w_full()
                    .flex()
                    .gap(px(7.))
                    .p(px(12.))
                    .rounded(px(18.))
                    .bg(rgb(0x242D3C))
                    .overflow_x_scroll()
                    .children(pinned),
            )
            .child(div().child("Applications"))
            .child(
                div()
                    .id("apps")
                    .flex_1()
                    .w_full()
                    .overflow_y_scroll()
                    .children(available),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(0xAFC1D8))
                    .child(self.status.clone()),
            )
            .into_any_element()
    }
}
