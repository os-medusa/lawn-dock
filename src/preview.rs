// SPDX-License-Identifier: MIT
//! Independent GPUI layer-shell launcher and ordinary pin-manager window.
use crate::services::{Services, Update};
use gpui::{
    App, AppContext, Bounds, Context, InteractiveElement, IntoElement, MouseButton, ParentElement,
    Render, StatefulInteractiveElement, Styled, TitlebarOptions, Window, WindowBounds, WindowKind,
    WindowOptions, div,
    layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions},
    px, rgb, size,
};
use lawn_dock::{APP_ID, Catalog, Pins, launch};
use lawn_toolkit::{
    base::dbus::{Bus, Connection},
    ui::{
        appearance::AppearanceWatcher,
        controls::Button,
        geometry::Color,
        icon::{reload_theme_icons, theme_icon_resolution},
        icon_loader,
        theme::Theme,
    },
};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    process::{Child, Command},
    time::Instant,
};

pub fn run(pins: Pins, path: PathBuf, native: bool) {
    gpui_platform::application().run(move |cx: &mut App| {
        lawn_toolkit::ui::init(cx);
        // Read-only subscription. On failure use Toolkit's default palette, not a fake service.
        cx.spawn(async move |cx| {
            let result = async {
                let bus = Connection::open(Bus::Session).await?;
                AppearanceWatcher::new(&bus).await
            }
            .await;
            if let Ok(watcher) = result {
                cx.update(|cx| watcher.follow(cx)).await;
            }
        })
        .detach();
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let display = cx.primary_display();
        let area_width = display
            .as_ref()
            .map_or(760., |d| f32::from(d.bounds().size.width));
        let width = if native {
            (pins.ids().len() as f32 * 62. + 152.)
                .clamp(300., 760.)
                .min((area_width - 16.).max(1.))
        } else {
            760.
        };
        let height = if native { 106. } else { 500. };
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                display.as_ref().map(|d| d.id()),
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
            // Layer surface must not take focus; native keyboard interactivity is None.
            focus: !native,
            display_id: display.map(|d| d.id()),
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
            cx.new(|cx| {
                let services = Services::start(path.clone());
                let updates = services.updates.clone();
                cx.spawn(async move |entity, cx| {
                    while let Ok(update) = updates.recv().await {
                        if entity
                            .update(cx, |s: &mut Preview, cx| {
                                s.apply(update);
                                cx.notify();
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                })
                .detach();
                let theme = Theme::changed(cx, |cx| {
                    reload_theme_icons();
                    cx.refresh_windows();
                });
                Preview {
                    catalog: Catalog::default(),
                    pins,
                    path,
                    status: "Reading applications…".into(),
                    native,
                    selected: None,
                    confirm_empty: false,
                    trash_full: false,
                    trash_busy: false,
                    hover: BTreeMap::new(),
                    _services: services,
                    _theme: theme,
                }
            })
        });
        cx.spawn(async move |cx: &mut gpui::AsyncApp| {
            if let Err(error) = task.await {
                eprintln!("Cannot open dock window: {error}");
                cx.update(|cx| cx.quit());
                std::process::exit(1);
            }
        })
        .detach();
    });
}
#[derive(Clone)]
enum Selection {
    App(String),
    Trash,
}
struct Motion {
    from: f32,
    to: f32,
    start: Instant,
}
impl Motion {
    fn value(&self, now: Instant) -> (f32, bool) {
        let t = (now.saturating_duration_since(self.start).as_secs_f32() / 0.12).min(1.);
        let easing = 1. - (1. - t).powi(3);
        (self.from + (self.to - self.from) * easing, t < 1.)
    }
}
struct Preview {
    catalog: Catalog,
    pins: Pins,
    path: PathBuf,
    status: String,
    native: bool,
    selected: Option<Selection>,
    confirm_empty: bool,
    trash_full: bool,
    trash_busy: bool,
    hover: BTreeMap<String, Motion>,
    _services: Services,
    _theme: gpui::Subscription,
}
impl Preview {
    fn apply(&mut self, update: Update) {
        match update {
            Update::Catalog(catalog) => {
                self.catalog = catalog;
                reload_theme_icons();
                if self.status == "Reading applications…" {
                    self.status.clear();
                }
            }
            Update::Pins(pins) => {
                self.pins = pins;
                if let Some(Selection::App(id)) = &self.selected
                    && !self.pins.ids().contains(id)
                {
                    self.selected = None;
                }
            }
            Update::Trash(full) => self.trash_full = full,
            Update::Preferences(_) => {}
            Update::Error(err) => self.status = err,
        }
    }
    fn pin(&mut self, id: &str, pin: bool, cx: &mut Context<Self>) {
        if pin && self.catalog.get(id).is_none() {
            self.status = "Application no longer installed".into();
        } else {
            match Pins::edit(&self.path, |pins| {
                if pin {
                    pins.pin(id);
                } else {
                    pins.unpin(id);
                }
            }) {
                Ok(pins) => {
                    self.pins = pins;
                    if !pin {
                        self.selected = None;
                    }
                    self.status.clear();
                }
                Err(err) => self.status = format!("Cannot save pins: {err}"),
            }
        }
        cx.notify();
    }
    fn move_pin(&mut self, id: &str, delta: isize, cx: &mut Context<Self>) {
        match Pins::edit(&self.path, |pins| {
            pins.move_by(id, delta);
        }) {
            Ok(pins) => {
                self.pins = pins;
                self.status.clear();
            }
            Err(err) => self.status = format!("Cannot reorder pins: {err}"),
        }
        cx.notify();
    }
    fn select(&mut self, selection: Selection, cx: &mut Context<Self>) {
        self.selected = Some(selection);
        self.confirm_empty = false;
        cx.notify();
    }
    fn launch_result(
        &mut self,
        result: std::io::Result<Child>,
        name: String,
        cx: &mut Context<Self>,
    ) {
        self.selected = None;
        self.confirm_empty = false;
        match result {
            Ok(mut child) => {
                // Await only the child actually launched by this click. No inferred task state.
                let (out, rx) = async_channel::bounded(1);
                std::thread::spawn(move || {
                    let _ = out.send_blocking(child.wait());
                });
                let request = format!("Launch requested: {name}");
                self.status = request.clone();
                cx.spawn(async move |entity, cx| {
                    let Ok(status) = rx.recv().await else {
                        return;
                    };
                    let _ = entity.update(cx, |s, cx| {
                        if status.is_err() || status.as_ref().is_ok_and(|s| !s.success()) {
                            s.status = format!("Launch failed: {name}");
                        } else if s.status == request {
                            s.status.clear();
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            Err(err) => self.status = format!("Cannot request launch: {err}"),
        }
        cx.notify();
    }
    fn open(&mut self, id: &str, cx: &mut Context<Self>) {
        if lawn_dock::is_package_pin(id) {
            self.launch_result(lawn_dock::launch_package(id), package_name(id), cx);
        } else if let Some(app) = self.catalog.get(id) {
            let (result, name) = (launch(app), app.name.clone());
            self.launch_result(result, name, cx);
        } else {
            self.status = format!("Not installed: {id}");
            cx.notify();
        }
    }
    fn manager(&mut self, cx: &mut Context<Self>) {
        if !self.native {
            self.status = "Select + Pin beside an application below".into();
            self.selected = None;
            cx.notify();
            return;
        }
        let result = std::env::current_exe().and_then(|exe| {
            Command::new(exe)
                .arg("--preview")
                .env_remove("WAYLAND_SOCKET")
                .spawn()
        });
        self.launch_result(result, "Pin manager".into(), cx);
    }
    fn open_trash(&mut self, cx: &mut Context<Self>) {
        self.selected = None;
        self.status = "Opening Trash…".into();
        cx.spawn(async move |entity, cx| {
            // Cutefish's actual file-manager wire method. Fall back to GIO only
            // when no matching service or method exists, never after a timeout.
            let result = match Connection::open(Bus::Session).await {
                Ok(bus) => {
                    bus.proxy(
                        "org.cutefish.FileManager",
                        "/FileManager",
                        "org.cutefish.FileManager",
                    )
                    .call::<_, ()>("openFiles", &(vec!["trash:///".to_owned()],))
                    .await
                }
                Err(err) => Err(err),
            };
            let fallback = result.as_ref().is_err_and(|err| {
                matches!(
                    err.name.as_str(),
                    "org.freedesktop.DBus.Error.ServiceUnknown"
                        | "org.freedesktop.DBus.Error.NameHasNoOwner"
                        | "org.freedesktop.DBus.Error.UnknownMethod"
                        | "org.freedesktop.DBus.Error.UnknownObject"
                )
            });
            let _ = entity.update(cx, |s, cx| {
                if fallback {
                    let result = Command::new("gio")
                        .args(["open", "trash:///"])
                        .env_remove("WAYLAND_SOCKET")
                        .spawn();
                    s.launch_result(result, "Trash".into(), cx);
                } else {
                    s.status = match result {
                        Ok(()) => String::new(),
                        Err(err) => format!("Cannot open Trash: {err}"),
                    };
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }
    fn empty_trash(&mut self, cx: &mut Context<Self>) {
        // The first click only displays an explicit irreversible-action confirmation.
        if !self.confirm_empty || self.trash_busy {
            return;
        }
        self.confirm_empty = false;
        self.trash_busy = true;
        self.selected = None;
        self.status = "Emptying Trash…".into();
        let (out, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let result = lawn_files::trash::TrashStore::system()
                .empty(&mut lawn_files::operations::OperationContext::default());
            let _ = out.send_blocking(result);
        });
        cx.spawn(async move |entity, cx| {
            if let Ok(result) = rx.recv().await {
                let _ = entity.update(cx, |s, cx| {
                    s.trash_busy = false;
                    s.status = match result {
                        Ok(()) => "Trash emptied".into(),
                        Err(err) => format!("Cannot empty all Trash: {err}"),
                    };
                    // The shared TrashMonitor emits real filesystem changes independently.
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }
    fn hover(&mut self, id: &str, on: bool, cx: &mut Context<Self>) {
        let now = Instant::now();
        let from = self.hover.get(id).map_or(0., |motion| motion.value(now).0);
        self.hover.insert(
            id.into(),
            Motion {
                from,
                to: if on { 1. } else { 0. },
                start: now,
            },
        );
        cx.notify();
    }
}
fn package_name(id: &str) -> String {
    std::path::Path::new(id)
        .file_name()
        .map_or(id.to_owned(), |name| name.to_string_lossy().into_owned())
}
fn color(c: Color) -> gpui::Rgba {
    rgb(c.argb() & 0xffffff)
}
fn themed_icon(name: &str, fallback: &str, extent: f32, w: &Window, cx: &App) -> gpui::AnyElement {
    // Fixed lookup/raster size, independent of hover scale; avoids rerasterizing every frame.
    let theme = &Theme::current(cx).icon_theme;
    let scale = f64::from(w.scale_factor());
    let primary = theme_icon_resolution(theme, name, 48, scale);
    let secondary = theme_icon_resolution(theme, fallback, 48, scale);
    match icon_loader::provider_source(primary, secondary, (48. * scale).round().max(1.) as u32) {
        Some(source) => gpui::img(source).size(px(extent)).into_any_element(),
        None => div()
            .size(px(extent))
            .flex()
            .items_center()
            .justify_center()
            .child("◻")
            .into_any_element(),
    }
}
fn button(id: &str, label: impl Into<gpui::SharedString>, theme: &Theme) -> Button {
    let bg = color(theme.alternate_background);
    let label: gpui::SharedString = label.into();
    Button::new(id.to_owned())
        .accessibility_label(label.clone())
        .cursor_pointer()
        .rounded(px(6.))
        .px(px(7.))
        .py(px(4.))
        .text_size(px(12.))
        .hover(move |s| s.bg(bg))
        .child(label)
}
impl Render for Preview {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx).clone();
        let now = Instant::now();
        let reduce = cx.reduce_motion();
        self.hover
            .retain(|_, motion| motion.to != 0. || motion.value(now).1);
        if !reduce && self.hover.values().any(|m| m.value(now).1) {
            w.request_animation_frame();
        }
        let pinned = self
            .pins
            .ids()
            .iter()
            .map(|id| {
                let app = self.catalog.get(id);
                let label = app.map(|a| a.name.clone()).unwrap_or_else(|| {
                    if lawn_dock::is_package_pin(id) {
                        package_name(id)
                    } else {
                        id.clone()
                    }
                });
                let icon =
                    app.map(|a| a.icon.as_str())
                        .unwrap_or(if lawn_dock::is_package_pin(id) {
                            "application-vnd.bundle.package"
                        } else {
                            "application-x-executable"
                        });
                let amount = self
                    .hover
                    .get(id)
                    .map_or(0., |m| if reduce { m.to } else { m.value(now).0 });
                let (click, right, hover) = (id.clone(), id.clone(), id.clone());
                let mut row = div()
                    .id(format!("pin:{id}"))
                    .cursor_pointer()
                    .flex_shrink_0()
                    .w(px(60.))
                    .h(px(60.))
                    .rounded(px(10.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(|s| s.bg(color(theme.alternate_background)))
                    .child(themed_icon(
                        icon,
                        "application-x-executable",
                        42. + 8. * amount,
                        w,
                        cx,
                    ))
                    .tooltip({
                        let label = label.clone();
                        move |_, cx| {
                            cx.new(|_| {
                                lawn_toolkit::ui::tooltip::TooltipContent::new(label.clone())
                            })
                            .into()
                        }
                    })
                    .on_click(cx.listener(move |s, _, _, cx| s.open(&click, cx)))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |s, _, _, cx| s.select(Selection::App(right.clone()), cx)),
                    )
                    .on_hover(cx.listener(move |s, on: &bool, _, cx| s.hover(&hover, *on, cx)));
                if matches!(&self.selected, Some(Selection::App(selected)) if selected == id) {
                    row = row.bg(color(theme.alternate_background));
                }
                row
            })
            .collect::<Vec<_>>();
        let trash_icon = if self.trash_full {
            "user-trash-full"
        } else {
            "user-trash"
        };
        let mut strip = div()
            .id("pin-strip")
            .w_full()
            .h(px(64.))
            .flex()
            .items_center()
            .gap(px(4.))
            .overflow_x_scroll()
            .children(pinned);
        strip = strip.child(
            div()
                .id("manage")
                .flex_shrink_0()
                .size(px(56.))
                .rounded(px(10.))
                .cursor_pointer()
                .flex()
                .items_center()
                .justify_center()
                .hover(|s| s.bg(color(theme.alternate_background)))
                .child(themed_icon(
                    "list-add",
                    "application-x-executable",
                    34.,
                    w,
                    cx,
                ))
                .on_click(cx.listener(|s, _, _, cx| s.manager(cx))),
        );
        strip = strip.child(
            div()
                .id("trash")
                .flex_shrink_0()
                .size(px(56.))
                .rounded(px(10.))
                .cursor_pointer()
                .flex()
                .items_center()
                .justify_center()
                .hover(|s| s.bg(color(theme.alternate_background)))
                .child(themed_icon(trash_icon, "user-trash", 42., w, cx))
                .on_click(cx.listener(|s, _, _, cx| s.open_trash(cx)))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|s, _, _, cx| s.select(Selection::Trash, cx)),
                ),
        );
        let mut actions = div()
            .id("context-actions")
            .w_full()
            .h(px(30.))
            .flex()
            .items_center()
            .gap(px(3.))
            .overflow_x_scroll();
        match self.selected.clone() {
            Some(Selection::App(id)) => {
                let open = id.clone();
                let left = id.clone();
                let right = id.clone();
                let unpin = id.clone();
                actions = actions
                    .child(
                        button("ctx-open", "Open", &theme)
                            .on_click(cx.listener(move |s, _, _, cx| s.open(&open, cx))),
                    )
                    .child(
                        button("ctx-left", "←", &theme)
                            .accessibility_label("Move pin left")
                            .on_click(cx.listener(move |s, _, _, cx| s.move_pin(&left, -1, cx))),
                    )
                    .child(
                        button("ctx-right", "→", &theme)
                            .accessibility_label("Move pin right")
                            .on_click(cx.listener(move |s, _, _, cx| s.move_pin(&right, 1, cx))),
                    )
                    .child(
                        button("ctx-unpin", "Unpin", &theme)
                            .on_click(cx.listener(move |s, _, _, cx| s.pin(&unpin, false, cx))),
                    );
            }
            Some(Selection::Trash) if self.confirm_empty => {
                actions = actions.child(
                    button("ctx-confirm", "Permanently empty Trash", &theme)
                        .on_click(cx.listener(|s, _, _, cx| s.empty_trash(cx))),
                );
            }
            Some(Selection::Trash) => {
                actions = actions.child(
                    button("ctx-trash-open", "Open Trash", &theme)
                        .on_click(cx.listener(|s, _, _, cx| s.open_trash(cx))),
                );
                if self.trash_full && !self.trash_busy {
                    actions = actions.child(button("ctx-empty", "Empty Trash…", &theme).on_click(
                        cx.listener(|s, _, _, cx| {
                            s.confirm_empty = true;
                            cx.notify();
                        }),
                    ));
                }
            }
            None => {
                actions = actions.child(
                    div()
                        .text_size(px(12.))
                        .text_color(color(theme.disabled_text))
                        .child(if self.status.is_empty() {
                            "Right-click for actions · + to add apps".into()
                        } else {
                            self.status.clone()
                        }),
                );
            }
        }
        if self.selected.is_some() {
            actions = actions.child(button("ctx-close", "Cancel", &theme).on_click(cx.listener(
                |s, _, _, cx| {
                    s.selected = None;
                    s.confirm_empty = false;
                    cx.notify();
                },
            )));
        }
        let base = div()
            .size_full()
            .flex()
            .flex_col()
            .p(px(6.))
            .bg(color(theme.background))
            .text_color(color(theme.text))
            .child(actions)
            .child(strip);
        if self.native {
            return base.into_any_element();
        }
        let mut apps: Vec<_> = self.catalog.applications().collect();
        apps.sort_by_key(|(_, a)| a.name.to_lowercase());
        let available = apps
            .into_iter()
            .filter(|(id, _)| !self.pins.ids().iter().any(|s| s == id))
            .map(|(id, app)| {
                let open = id.to_owned();
                let pin = id.to_owned();
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(10.))
                    .py(px(4.))
                    .child(themed_icon(
                        &app.icon,
                        "application-x-executable",
                        28.,
                        w,
                        cx,
                    ))
                    .child(
                        div()
                            .id(format!("open:{id}"))
                            .flex_1()
                            .cursor_pointer()
                            .child(app.name.clone())
                            .on_click(cx.listener(move |s, _, _, cx| s.open(&open, cx))),
                    )
                    .child(
                        button(&format!("add:{id}"), "+ Pin", &theme)
                            .on_click(cx.listener(move |s, _, _, cx| s.pin(&pin, true, cx))),
                    )
            })
            .collect::<Vec<_>>();
        base.child(div().text_size(px(18.)).p(px(6.)).child("Applications"))
            .child(
                div()
                    .id("applications")
                    .flex_1()
                    .overflow_y_scroll()
                    .children(available),
            )
            .into_any_element()
    }
}
