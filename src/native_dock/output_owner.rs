//! One primary Dock layer, regardless of how many monitors appear or disappear.
use super::{NativeDock, anchor, cross_for, dock_options, requested, reservation};
use gpui::{
    App, AppContext, Bounds, Window, WindowBackgroundAppearance, WindowBounds, WindowKind,
    WindowOptions,
    layer_shell::{KeyboardInteractivity, Layer, LayerShellOptions},
    px,
};
use lawn_dock::{APP_ID, Pins, preferences::DockPrefs, presentation::DockMetrics};
use lawn_toolkit::{
    base::dbus::{Bus, Connection},
    ui::appearance::AppearanceWatcher,
};
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
};
pub(super) fn run(pins: Pins, path: PathBuf) {
    gpui_platform::application()
        .with_quit_mode(gpui::QuitMode::Explicit)
        .run(move |cx: &mut App| {
            lawn_toolkit::ui::init(cx);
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
            // A layer role may be closed while the Wayland connection and the
            // supervised process are still healthy (e.g. the primary was unplugged).
            // Observe the registry; do not respawn the process or poll for monitors.
            let owner = Rc::new(DockOutputOwner {
                pins,
                path,
                opening: Cell::new(false),
                live: Cell::new(None),
                retry: Cell::new(true),
                connection: Default::default(),
            });
            let changed = owner.clone();
            cx.observe_displays(move |_, cx| {
                changed.retry.set(true);
                changed.reconcile(cx);
            })
            .detach();
            let closed = owner.clone();
            cx.on_window_closed(move |cx, id| {
                if closed.live.get() != Some(id) {
                    return;
                }
                closed.live.set(None);
                let closed = closed.clone();
                // The previous role, input region, guests and task owner are dropped
                // before the replacement is created. A locally opened Launchpad
                // is not a Dock role and never triggers this path.
                cx.defer(move |cx| closed.reconcile(cx));
            })
            .detach();
            owner.reconcile(cx);
        });
}

fn window_options(
    options: lawn_dock::presentation::DockOptions,
    cross: i32,
    zone: i32,
) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: Default::default(), // ignored by layer-shell; anchors own placement
            size: requested(options, cross),
        })),
        kind: WindowKind::LayerShell(LayerShellOptions {
            namespace: APP_ID.into(),
            layer: Layer::Top,
            anchor: anchor(options.direction),
            exclusive_zone: Some(px(zone as f32)),
            keyboard_interactivity: KeyboardInteractivity::None,
            ..Default::default()
        }),
        titlebar: None,
        display_id: None,
        window_background: WindowBackgroundAppearance::Transparent,
        focus: false,
        // A non-keyboard-interactive layer is always inactive from
        // GPUI's point of view. Its pointer-driven animations still need
        // the compositor's native refresh cadence, not the default
        // 30-fps inactive-window cap. Idle frame demand remains parked;
        // keep GPUI's independent low-power and thermal policies.
        inactive_frame_interval: None,
        is_resizable: false,
        is_minimizable: false,
        app_id: Some(APP_ID.into()),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_focusable_dock_tracks_display_refresh_without_disabling_power_policy() {
        let opts = window_options(Default::default(), 168, 92);
        assert!(!opts.focus);
        assert_eq!(opts.inactive_frame_interval, None);
        let WindowKind::LayerShell(layer) = opts.kind else {
            panic!("Dock is not a layer")
        };
        assert_eq!(layer.keyboard_interactivity, KeyboardInteractivity::None);
        assert_eq!(
            opts.low_power_frame_interval,
            WindowOptions::default().low_power_frame_interval
        );
        assert_eq!(
            opts.thermal_frame_interval,
            WindowOptions::default().thermal_frame_interval
        );
    }
}

pub(super) struct DockOutputOwner {
    pins: Pins,
    path: PathBuf,
    opening: Cell<bool>,
    live: Cell<Option<gpui::WindowId>>,
    // One attempt per display event, explicitly requested orientation change,
    // or established native configure. An immediately rejected role cannot
    // cause a busy reopen loop.
    pub(super) retry: Cell<bool>,
    connection: RefCell<Option<wayland_client::Connection>>,
}
impl DockOutputOwner {
    pub(super) fn socket_failed(&self) -> bool {
        self.connection
            .borrow()
            .as_ref()
            .is_none_or(|c| c.backend().last_error().is_some())
    }
    // Latch once for the lifetime of the role; no extra wake/frame is requested.
    pub(super) fn observe_configure(&self, w: &Window) {
        if !self.retry.get()
            && gpui_platform_linux::native_wayland_window(w)
                .and_then(|native| native.configured_layer_surface())
                .is_some()
        {
            self.retry.set(true);
        }
    }

    fn reconcile(self: &Rc<Self>, cx: &mut App) {
        if self
            .connection
            .borrow()
            .as_ref()
            .is_some_and(|c| c.backend().last_error().is_some())
        {
            cx.quit();
            return;
        }
        if self.live.get().is_some()
            || self.opening.get()
            || cx.displays().is_empty()
            || !self.retry.replace(false)
        {
            return;
        }
        self.opening.set(true);
        let path = self.path.clone();
        let pins = Pins::load(&path).unwrap_or_else(|_| self.pins.clone());
        let prefs = DockPrefs::load(&path).unwrap_or_default();
        let options = dock_options(prefs);
        let cross = cross_for(options, 1.);
        let zone = reservation(options, DockMetrics::for_icon_size(options.icon_size));
        // A null wl_output lets the compositor select its configured primary.
        // Do not pick the first element of GPUI's unordered display list.

        let opts = window_options(options, cross, zone);
        let view_owner = self.clone();
        let task = cx.open_window(opts, move |window, cx| {
            view_owner
                .live
                .set(Some(window.window_handle().window_id()));
            *view_owner.connection.borrow_mut() =
                gpui_platform_linux::native_wayland_window(window).and_then(|w| w.connection());
            cx.new(|cx| NativeDock::new(window, cx, pins, path, prefs, (cross, zone), view_owner))
        });
        let owner = self.clone();
        cx.spawn(async move |cx: &mut gpui::AsyncApp| {
            let result = task.await;
            owner.opening.set(false);
            if let Err(error) = result {
                eprintln!("Cannot open native Dock: {error}");
                // Do not spin if the compositor rejects the role. If there
                // are no outputs, keep waiting for an actual hotplug event.
                cx.update(|cx| {
                    if !cx.displays().is_empty() {
                        cx.quit()
                    }
                });
            } else {
                cx.update(|cx| owner.reconcile(cx));
            }
        })
        .detach();
    }
}
