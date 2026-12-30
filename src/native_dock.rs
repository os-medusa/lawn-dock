// SPDX-License-Identifier: MIT
//! Native layer-shell owner. Task authority and actual rendering remain in
//! compositor/GPUI; no second task connection, fake window state or global grab.
use crate::{
    dock_layout::{self, APPS_KEY, Item, StripState, TRASH_KEY},
    dock_menu::{self, MenuRow},
    dock_view::{self, Artwork, ArtworkCache, MaterialMode, Rect},
    presentation_gate::PresentationGate,
    services::{Services, Update},
};
use gpui::{
    App, AppContext, Context, InteractiveElement, IntoElement, MouseButton, ParentElement, Render,
    StatefulInteractiveElement, Styled, Subscription, Task, Window, div, layer_shell::Anchor, px,
    size,
};
use lawn_dock::{
    APP_ID, Catalog, Pins,
    compositor_tasks::{
        Action, Admission, BackdropRect, BackdropSpec, DockSession, TaskId, TaskSnapshot,
        TaskWindow,
    },
    launch,
    material::MaterialPreset,
    preferences::{self, DockPrefs},
    presentation::{self, Direction, DockMetrics, DockOptions, RectI, Reservation},
};
use lawn_toolkit::{
    base::{
        dbus::{Bus, Connection},
        i18n::tr,
    },
    ui::{
        bubble_shape::{BubbleShape, Edge},
        icon::reload_theme_icons,
        theme::Theme,
    },
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    process::{Child, Command},
    rc::Rc,
    time::{Duration, Instant},
};
#[path = "dock_drop.rs"]
mod dock_drop;
#[path = "dock_tip.rs"]
mod dock_tip;
const MENU_GAP: f32 = 6.;
const MAX_VISIBLE_ROWS: usize = 512;
#[derive(Clone, Debug)]
struct Group {
    key: String,
    label: String,
    artwork: Artwork,
    pinned: bool,
    launchable: bool,
    windows: Vec<TaskWindow>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
enum Choice {
    Task(TaskId, Action),
    CloseGroup(Vec<TaskId>),
    AppPage(TaskId, u32, i32),
    Open(String),
    Pin(String, bool),
    Material(MaterialPreset),
    TrashOpen,
    TrashEmpty,
    TrashConfirm,
    Cancel,
}
#[derive(Clone, Debug)]
struct Menu {
    app_page: Option<(TaskId, u32, i32)>,
    key: String,
    epoch: u64,
    token: u64,
    confirm: bool,
}

// Only actionable identities and destinations, not decorative hover, glow
// or pressed tint. Preserve the previously presented authority through a
// paint that cannot redirect a physical click to a different action.
#[derive(Clone, Debug, PartialEq)]
struct HitTree {
    direction: Direction,
    icons: Vec<(String, Rect)>,
    menu: Option<(u64, Rect, f32, Vec<MenuRow<Choice>>)>,
}
impl HitTree {
    fn new(
        direction: Direction,
        frame: &dock_view::VisualFrame,
        admitted: bool,
        menu: Option<(u64, Rect, f32, Vec<MenuRow<Choice>>)>,
    ) -> Self {
        Self {
            direction,
            icons: frame
                .items
                .iter()
                .filter(|i| admitted && i.interactive && i.opacity > 0.)
                .map(|i| (i.key.clone(), i.slot))
                .collect(),
            menu,
        }
    }
}

fn dock_options(prefs: DockPrefs) -> DockOptions {
    use lawn_dock::preferences::{Direction as PDirection, Style};
    DockOptions {
        direction: match prefs.direction {
            PDirection::Left => Direction::Left,
            PDirection::Bottom => Direction::Bottom,
            PDirection::Right => Direction::Right,
        },
        style: match prefs.style {
            Style::Floating => presentation::DockStyle::Floating,
            Style::Docked => presentation::DockStyle::Docked,
        },
        visibility: match prefs.visibility {
            preferences::Visibility::AlwaysShow => presentation::Visibility::AlwaysShow,
            preferences::Visibility::AlwaysHide => presentation::Visibility::AlwaysHide,
            preferences::Visibility::IntellHide => presentation::Visibility::IntellHide,
        },
        icon_size: prefs.icon_size,
        edge_margins: prefs.edge_margins,
        magnified_icon_size: prefs.magnified_icon_size,
        radius_fraction: None,
    }
}
fn requested(options: DockOptions, cross: i32) -> gpui::Size<gpui::Pixels> {
    match options.direction {
        Direction::Bottom => size(px(0.), px(cross as f32)),
        _ => size(px(cross as f32), px(0.)),
    }
}
fn anchor(d: Direction) -> Anchor {
    match d {
        Direction::Bottom => Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
        Direction::Left => Anchor::LEFT | Anchor::TOP | Anchor::BOTTOM,
        Direction::Right => Anchor::RIGHT | Anchor::TOP | Anchor::BOTTOM,
    }
}
fn cross_for(options: DockOptions, scale: f64) -> i32 {
    let layout = presentation::DockLayout::new(DockMetrics::for_icon_size(options.icon_size));
    layout.window_across(options, scale, layout.window_thickness(options))
}
fn reservation(options: DockOptions, metrics: DockMetrics) -> i32 {
    match options.reservation(metrics) {
        Reservation::Fixed(n) => n,
        // No unqualified yielding strut on a server without WM edge policy.
        Reservation::Dynamic(_) => 0,
    }
}
mod output_owner;
use output_owner::DockOutputOwner;
pub fn run(pins: Pins, path: PathBuf) {
    output_owner::run(pins, path)
}

struct NativeDock {
    output_owner: Rc<DockOutputOwner>,
    pins: Pins,
    path: PathBuf,
    catalog: Catalog,
    prefs: DockPrefs,
    strip: StripState,
    assets: ArtworkCache,
    groups: BTreeMap<String, Group>,
    running_order: Vec<String>,
    cycle: BTreeMap<String, TaskId>,
    tasks: TaskSnapshot,
    session: Option<Rc<DockSession>>,
    gate: Option<PresentationGate<HitTree>>,
    menu: Option<Menu>,
    menu_press: Option<(u64, Choice)>,
    pressed: Option<(String, MouseButton)>,
    hovered: Option<String>,
    tip_leave: Option<Task<()>>,
    tip: dock_tip::PassiveTip,
    trash_full: bool,
    trash_busy: bool,
    error: Option<String>,
    launchpad_pending: Option<u64>,
    next_request: u64,
    requested_cross: i32,
    zone: i32,
    clock: Instant,
    drag_start: Option<(String, gpui::Point<gpui::Pixels>)>,
    drag_consumed: bool,
    tear_off_armed: bool,
    drag_preview: Option<(String, Option<String>, bool)>,
    drag_slots: Option<Rc<Vec<(String, Rect)>>>,
    pointer_inside: bool,
    _services: Services,
    _updates: Task<()>,
    _wire: Option<Task<()>>,
    _gate_wake: Option<Task<()>>,
    _theme: Subscription,
    _release: Subscription,
}
impl NativeDock {
    fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        pins: Pins,
        path: PathBuf,
        prefs: DockPrefs,
        (cross, zone): (i32, i32),
        output_owner: Rc<DockOutputOwner>,
    ) -> Self {
        let services = Services::start(path.clone());
        let updates = services.updates.clone();
        let update_task = cx.spawn_in(window, async move |weak, cx| {
            while let Ok(update) = updates.recv().await {
                if weak
                    .update_in(cx, |s: &mut Self, w, cx| {
                        s.apply(update, w, cx);
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        let (session, wire_task) =
            if let Some((session, wake)) = DockSession::attach(window, prefs.overview) {
                let task = cx.spawn_in(window, async move |weak, cx| {
                    while wake.recv().await.is_ok() {
                        if weak
                            .update_in(cx, |s: &mut Self, w, cx| s.refresh_tasks(w, cx))
                            .is_err()
                        {
                            break;
                        }
                    }
                    let _ = weak.update_in(cx, |s: &mut Self, w, cx| s.refresh_tasks(w, cx));
                });
                (Some(Rc::new(session)), Some(task))
            } else {
                (None, None)
            };
        let (gate, gate_wake) = if let Some((gate, wake)) = PresentationGate::attach(window) {
            let task = cx.spawn_in(window, async move |weak, cx| {
                while wake.recv().await.is_ok() {
                    if weak
                        .update_in(cx, |s: &mut Self, w, _| {
                            if let Some(gate) = &s.gate {
                                gate.flush_if_presented(w);
                            }
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            });
            (Some(gate), Some(task))
        } else {
            (None, None)
        };
        if session.is_none() || gate.is_none() {
            eprintln!("Cannot attach native Dock protocol/presentation bridge");
            cx.defer_in(window, |_, _, cx| {
                cx.quit();
                std::process::exit(1);
            });
        }
        let tasks = session
            .as_ref()
            .map(|s| s.snapshot())
            .unwrap_or(TaskSnapshot {
                admission: Admission::Disconnected,
                ..Default::default()
            });
        let theme = Theme::changed(cx, |cx| {
            reload_theme_icons();
            cx.refresh_windows();
        });
        let tip = dock_tip::PassiveTip::default();
        let tip_on_release = tip.clone();
        let release = cx.on_release(move |_, cx| {
            tip_on_release.hide(cx);
            crate::launchpad::dismiss(cx);
        });
        let mut result = Self {
            output_owner,
            pins,
            path,
            catalog: Catalog::default(),
            prefs,
            strip: StripState::default(),
            assets: ArtworkCache::default(),
            groups: BTreeMap::new(),
            running_order: vec![],
            cycle: BTreeMap::new(),
            tasks,
            session,
            gate,
            menu: None,
            menu_press: None,
            pressed: None,
            hovered: None,
            tip_leave: None,
            tip,
            trash_full: false,
            trash_busy: false,
            error: None,
            launchpad_pending: None,
            next_request: 0,
            requested_cross: cross,
            zone,
            clock: Instant::now(),
            drag_start: None,
            drag_consumed: false,
            tear_off_armed: false,
            drag_preview: None,
            drag_slots: None,
            pointer_inside: false,
            _services: services,
            _updates: update_task,
            _wire: wire_task,
            _gate_wake: gate_wake,
            _theme: theme,
            _release: release,
        };
        result.rebuild();
        result
    }
    fn refresh_tasks(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = &self.session else { return };
        let next = session.snapshot();
        if next == self.tasks {
            // Preview readiness is visual-only, not a new actionable hit tree.
            cx.notify();
            return;
        }
        if let Some(gate) = &self.gate {
            gate.invalidate();
        }
        self.menu_press = None;
        if next.epoch != self.tasks.epoch
            || next.admission != self.tasks.admission
            || !allowed(next.admission)
        {
            if let Some(gate) = &self.gate {
                gate.clear(w);
            }
            self.menu = None;
            self.cancel_gesture();
            self.hovered = None;
            self.pointer_inside = false;
            self.strip = StripState::default();
            self.cycle.clear();
            self.error = None;
            self.launchpad_pending = None;
            crate::launchpad::dismiss(cx);
        }
        if next.last_result != self.tasks.last_result
            && let Some(r) = next.last_result
        {
            if !r.accepted {
                self.error = Some(tr("Window action denied"));
            } else if r.action == Action::Activate
                && let Some((key, _)) = self
                    .groups
                    .iter()
                    .find(|(_, g)| g.windows.iter().any(|w| w.id == r.id))
            {
                self.cycle.insert(key.clone(), r.id);
            }
        }
        let disconnected = next.admission == Admission::Disconnected;
        self.tasks = next;
        self.rebuild();
        if disconnected {
            // Losing the native role is not losing the socket. When the
            // compositor sends layer.closed, GPUI removes this one window;
            // let the owner wait for the next output on the original socket.
            let role_gone = gpui_platform_linux::native_wayland_window(w)
                .is_none_or(|native| !native.is_alive());
            if !role_gone || self.output_owner.socket_failed() {
                cx.quit();
            }
            return;
        }
        cx.notify();
    }
    fn apply(&mut self, update: Update, w: &mut Window, cx: &mut Context<Self>) {
        let model_changed = match &update {
            Update::Catalog(current) => current != &self.catalog,
            Update::Pins(current) => current != &self.pins,
            Update::Trash(full) => *full != self.trash_full,
            Update::Preferences(prefs) => prefs != &self.prefs,
            // Error paint changes the tooltip, not its actionable identity.
            Update::Error(_) => false,
        };
        if model_changed {
            if let Some(gate) = &self.gate {
                gate.invalidate();
            }
            self.menu_press = None;
        }
        match update {
            Update::Catalog(c) => {
                self.catalog = c;
                reload_theme_icons();
                self.rebuild();
                crate::launchpad::sync(&self.catalog, &self.pins, cx);
            }
            Update::Pins(p) => {
                self.pins = p;
                self.rebuild();
                crate::launchpad::sync(&self.catalog, &self.pins, cx);
            }
            Update::Trash(full) => self.trash_full = full,
            Update::Preferences(prefs) => {
                if prefs.direction != self.prefs.direction {
                    // GPUI 0.1.24 has no dynamic layer anchor. Recreate the
                    // permanent role instead of mutating only the painted edge.
                    if let Some(g) = &self.gate {
                        g.clear(w);
                    }
                    self.output_owner.retry.set(true);
                    w.remove_window();
                    return;
                }
                if prefs != self.prefs {
                    if prefs.overview != self.prefs.overview
                        && let Some(session) = &self.session
                    {
                        session.set_overview_behavior(prefs.overview);
                    }
                    self.prefs = prefs;
                    self.menu = None;
                    self.strip.reset_interaction_motion();
                    self.cancel_gesture();
                }
            }
            Update::Error(_) => self.error = Some(tr("Dock service unavailable")),
        }
    }
    fn live_allowed(&self) -> bool {
        self.session.as_ref().is_some_and(|s| {
            let actual = s.snapshot();
            actual == self.tasks && same_authority(&actual, self.tasks.epoch, self.tasks.admission)
        })
    }
    fn interactive(&self, w: &Window) -> bool {
        self.live_allowed() && self.gate.as_ref().is_some_and(|g| g.presented(w))
    }
    fn epoch_guard(&self) -> Rc<dyn Fn() -> bool> {
        let weak = self.session.as_ref().map(Rc::downgrade);
        let epoch = self.tasks.epoch;
        let admission = self.tasks.admission;
        Rc::new(move || {
            weak.as_ref()
                .and_then(|s| s.upgrade())
                .is_some_and(|s| same_authority(&s.snapshot(), epoch, admission))
        })
    }
    fn token(&mut self) -> Option<u64> {
        self.next_request = self.next_request.checked_add(1)?;
        Some(self.next_request)
    }
    fn rebuild(&mut self) {
        let mut groups = BTreeMap::new();
        for id in self.pins.ids().iter().take(MAX_VISIBLE_ROWS) {
            groups.insert(id.clone(), group_for(id, &self.catalog, true, None));
        }
        let mut seen = BTreeSet::new();
        if self.tasks.available() {
            for task in &self.tasks.windows {
                if task.app_id.is_empty()
                    || task.app_id == APP_ID
                    || task.app_id == format!("{APP_ID}.desktop")
                {
                    continue;
                }
                let key = task_key(&self.catalog, task);
                if key.is_empty() || !groups.contains_key(&key) && groups.len() >= MAX_VISIBLE_ROWS
                {
                    continue;
                }
                seen.insert(key.clone());
                let entry = groups
                    .entry(key.clone())
                    .or_insert_with(|| group_for(&key, &self.catalog, false, Some(task)));
                if !entry.windows.iter().any(|w| w.id == task.id) {
                    entry.windows.push(task.clone());
                }
                if !entry.pinned && !self.running_order.contains(&key) {
                    self.running_order.push(key);
                }
            }
        }
        self.running_order
            .retain(|id| seen.contains(id) && groups.get(id).is_some_and(|g| !g.pinned));
        self.cycle.retain(|key, id| {
            groups
                .get(key)
                .is_some_and(|g| g.windows.iter().any(|w| w.id == *id))
        });
        if self
            .menu
            .as_ref()
            .is_some_and(|m| m.key != TRASH_KEY && !groups.contains_key(&m.key))
        {
            self.menu = None;
            self.strip.held(false);
        }
        self.groups = groups;
    }
    fn minimized_tasks(&self) -> impl Iterator<Item = &TaskWindow> + '_ {
        let output = self.session.as_ref().and_then(|s| s.preview_output_name());
        self.tasks.windows.iter().filter(move |t| {
            self.prefs.minimized_area
                && t.minimized
                && !t.hidden
                && !t.other_workspace
                && output.as_ref() == Some(&t.output)
        })
    }
    fn minimized_key(id: TaskId) -> String {
        format!("@minimized/{id}")
    }
    fn minimized_items(&self) -> Vec<Item> {
        self.minimized_tasks()
            .take(MAX_VISIBLE_ROWS)
            .map(|t| {
                let art = self
                    .groups
                    .values()
                    .find(|g| g.windows.iter().any(|w| w.id == t.id))
                    .map(|g| g.artwork.clone())
                    .unwrap_or(Artwork::Missing);
                Item {
                    key: Self::minimized_key(t.id),
                    label: if t.title.is_empty() {
                        t.app_id.clone()
                    } else {
                        t.title.clone()
                    },
                    artwork: art,
                    running: false,
                    pinned: false,
                    interactive: true,
                }
            })
            .collect()
    }
    fn items(&self) -> Vec<Item> {
        let mut result = vec![dock_layout::apps_item()];
        let mut pins = self.pins.clone();
        if let Some((source, target, after)) = &self.drag_preview {
            pins.place(
                std::slice::from_ref(source),
                target.as_ref().map(|id| (id.as_str(), *after)),
            );
        }
        for id in pins
            .ids()
            .iter()
            .chain(
                self.running_order
                    .iter()
                    .filter(|id| !pins.ids().contains(id)),
            )
            .take(MAX_VISIBLE_ROWS)
        {
            if let Some(g) = self.groups.get(id) {
                result.push(Item {
                    key: g.key.clone(),
                    label: g.label.clone(),
                    artwork: g.artwork.clone(),
                    pinned: pins.ids().contains(id),
                    running: !g.windows.is_empty(),
                    interactive: allowed(self.tasks.admission),
                });
            }
        }
        result
    }
    fn cancel_gesture(&mut self) {
        self.menu_press = None;
        self.pressed = None;
        self.drag_start = None;
        self.drag_slots = None;
        self.tear_off_armed = false;
        self.drag_consumed = false;
        self.drag_preview = None;
    }
    fn finish_drag(&mut self, w: &Window, cx: &mut Context<Self>) -> bool {
        let consumed = std::mem::take(&mut self.drag_consumed);
        self.drag_start = None;
        self.drag_slots = None;
        self.tear_off_armed = false;
        let preview = self.drag_preview.take();
        if consumed {
            self.pressed = None;
            if self.interactive(w)
                && let Some((source, target, after)) = preview
                && (self.pins.ids().contains(&source) || self.catalog.get(&source).is_some())
            {
                self.edit_pins(
                    |pins| {
                        pins.place(
                            std::slice::from_ref(&source),
                            target.as_ref().map(|id| (id.as_str(), after)),
                        );
                    },
                    cx,
                );
            }
            cx.notify();
        }
        consumed
    }
    fn select(&mut self, key: String, w: &Window, cx: &mut Context<Self>) {
        if !self.interactive(w) {
            return;
        }
        if self.menu.as_ref().is_some_and(|m| m.key == key) {
            self.close_menu(cx);
            return;
        }
        let Some(token) = self.token() else { return };
        self.menu_press = None;
        if let Some(task) = self.groups.get(&key).and_then(app_menu_task) {
            // This physical right-click opens the menu, not an activation of
            // any item. A selection always needs a fresh matching press.
            if let Some(session) = &self.session {
                session.request(w, task.id, Action::PrepareMenu);
            }
        }
        self.menu = Some(Menu {
            app_page: None,
            key,
            epoch: self.tasks.epoch,
            token,
            confirm: false,
        });
        self.strip.held(true);
        self.pressed = None;
        cx.notify();
    }
    fn close_menu(&mut self, cx: &mut Context<Self>) {
        self.menu_press = None;
        self.menu = None;
        self.strip.held(false);
        cx.notify();
    }
    fn click(&mut self, key: String, w: &mut Window, cx: &mut Context<Self>) {
        if !self.interactive(w) {
            return;
        }
        if self.menu.as_ref().is_some_and(|m| m.key == key) {
            self.close_menu(cx);
            return;
        }
        self.close_menu(cx);
        self.error = None;
        let target = self
            .minimized_tasks()
            .find(|t| Self::minimized_key(t.id) == key)
            .map(|t| t.id);
        if let Some(id) = target {
            self.task_action(id, Action::Activate, w, cx);
            return;
        }
        match key.as_str() {
            APPS_KEY => self.apps(w, cx),
            TRASH_KEY => self.open_trash(cx),
            _ => {
                let Some(g) = self.groups.get(&key) else {
                    return;
                };
                if g.windows.is_empty() {
                    self.launch(&key, cx);
                    return;
                }
                let windows = &g.windows;
                let current = windows.iter().position(|w| w.active).or_else(|| {
                    self.cycle
                        .get(&key)
                        .and_then(|id| windows.iter().position(|w| w.id == *id))
                });
                let at = if windows.iter().any(|w| w.hidden) {
                    current.unwrap_or(0)
                } else if windows.len() > 1 {
                    current.map_or(0, |i| (i + 1) % windows.len())
                } else {
                    0
                };
                let target = windows[at].id;
                self.task_action(target, Action::Activate, w, cx);
            }
        }
    }
    fn task_action(&mut self, id: TaskId, action: Action, w: &Window, cx: &mut Context<Self>) {
        let sent = self.interactive(w)
            && self
                .session
                .as_ref()
                .and_then(|s| s.request(w, id, action))
                .is_some();
        if !sent {
            self.error = Some(tr("Window action unavailable"));
            cx.notify();
        }
    }
    fn request_launch(
        &mut self,
        key: Option<String>,
        result: std::io::Result<Child>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(mut child) => {
                let guard = self.epoch_guard();
                let (tx, rx) = async_channel::bounded(1);
                std::thread::spawn(move || {
                    let _ = tx.send_blocking(child.wait());
                });
                cx.spawn(async move |weak, cx| {
                    if let Ok(result) = rx.recv().await {
                        let success = result.is_ok_and(|s| s.success());
                        let _ = weak.update(cx, |s: &mut Self, cx| {
                            if !guard() {
                                return;
                            }
                            if !success {
                                s.error = Some(tr("Application launch failed"));
                                cx.notify();
                            } else if let Some(key) = key
                                && s.groups.contains_key(&key)
                                && !cx.reduce_motion()
                                && s.strip.bounce(&key)
                            {
                                cx.notify();
                            }
                        });
                    }
                })
                .detach();
            }
            Err(_) => self.error = Some(tr("Cannot launch application")),
        }
        cx.notify();
    }
    fn launch(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.live_allowed() {
            return;
        }
        let running = self.groups.get(id).is_some_and(|g| !g.windows.is_empty());
        let (result, bounce) = if lawn_dock::is_package_pin(id) {
            (lawn_dock::launch_package(id), Some(id.to_owned()))
        } else if let Some(app) = self.catalog.get(id) {
            (launch(app), app.startup_notify.then(|| id.to_owned()))
        } else {
            self.error = Some(tr("Application not installed"));
            cx.notify();
            return;
        };
        self.hide_launchpad(cx);
        self.request_launch(if running { None } else { bounce }, result, cx);
    }
    fn apps(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.launchpad_pending.is_some() || !self.live_allowed() {
            return;
        }
        let Some(token) = self.token() else { return };
        self.launchpad_pending = Some(token);
        let epoch = self.epoch_guard();
        let guard = crate::launcher_dispatch::begin(cx, epoch.clone());
        cx.spawn_in(w, async move |weak, cx| {
            use lawn_launcher_selection::{bus, read};
            // User preference reads are bounded regular-file I/O, off the UI thread.
            let selection = cx.background_executor().spawn(async { read() }).await;
            let result: Result<bus::Dispatch, String> = async {
                let selection = selection.map_err(|e| e.to_string())?;
                if !guard() {
                    return Err("session changed".into());
                }
                let conn = Connection::open(Bus::Session)
                    .await
                    .map_err(|e| e.to_string())?;
                bus::toggle(conn.native(), selection, || guard())
                    .await
                    .map_err(|e| e.to_string())
            }
            .await;
            let _ = weak.update_in(cx, |s: &mut Self, w, cx| {
                if s.launchpad_pending != Some(token) {
                    return;
                }
                s.launchpad_pending = None;
                if !guard() || !s.live_allowed() {
                    return;
                }
                if matches!(result, Ok(bus::Dispatch::UninstalledDefault)) {
                    crate::launchpad::open(
                        s.catalog.clone(),
                        s.pins.clone(),
                        s.path.clone(),
                        w,
                        epoch,
                        cx,
                    );
                } else if result.is_ok() {
                    crate::launchpad::dismiss(cx);
                } else {
                    eprintln!("lawn-dock: selected launcher: {}", result.unwrap_err());
                    s.error = Some(tr("Selected application launcher unavailable"));
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn hide_launchpad(&self, cx: &mut Context<Self>) {
        crate::launchpad::dismiss(cx);
        let guard = crate::launcher_dispatch::begin(cx, self.epoch_guard());
        cx.spawn(async move |_, _| {
            if let Ok(bus) = Connection::open(Bus::Session).await {
                let _ = lawn_launcher_selection::bus::hide_running(bus.native(), || guard()).await;
            }
        })
        .detach();
    }
    fn open_trash(&mut self, cx: &mut Context<Self>) {
        if !self.live_allowed() {
            return;
        }
        self.hide_launchpad(cx);
        let guard = self.epoch_guard();
        cx.spawn(async move |weak, cx| {
            let bus = Connection::open(Bus::Session).await;
            if !guard() {
                return;
            }
            let result = match bus {
                Ok(bus) => {
                    bus.proxy(
                        "org.cutefish.FileManager",
                        "/FileManager",
                        "org.cutefish.FileManager",
                    )
                    .call::<_, ()>("openFiles", &(vec!["trash:///".to_owned()],))
                    .await
                }
                Err(e) => Err(e),
            };
            let _ = weak.update(cx, |s: &mut Self, cx| {
                if !guard() || !s.live_allowed() {
                    return;
                }
                if result.as_ref().is_err_and(|e| missing_service(&e.name)) {
                    s.request_launch(
                        None,
                        Command::new("gio")
                            .args(["open", "trash:///"])
                            .env_remove("WAYLAND_SOCKET")
                            .spawn(),
                        cx,
                    );
                } else if result.is_err() {
                    s.error = Some(tr("Cannot open Trash"));
                    cx.notify();
                }
            });
        })
        .detach();
    }
    fn empty_trash(&mut self, w: &Window, cx: &mut Context<Self>) {
        if self.trash_busy
            || !self.trash_full
            || !self.interactive(w)
            || !self
                .menu
                .as_ref()
                .is_some_and(|m| m.confirm && m.key == TRASH_KEY && m.epoch == self.tasks.epoch)
        {
            return;
        }
        self.close_menu(cx);
        self.trash_busy = true;
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let r = lawn_files::trash::TrashStore::system()
                .empty(&mut lawn_files::operations::OperationContext::default());
            let _ = tx.send_blocking(r);
        });
        cx.spawn(async move |weak, cx| {
            if let Ok(result) = rx.recv().await {
                let _ = weak.update(cx, |s: &mut Self, cx| {
                    s.trash_busy = false;
                    if result.is_err() {
                        s.error = Some(tr("Cannot empty Trash"));
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }
    fn edit_pins(&mut self, edit: impl FnOnce(&mut Pins), cx: &mut Context<Self>) {
        if !self.live_allowed() {
            return;
        }
        match Pins::edit(&self.path, edit) {
            Ok(p) => {
                if let Some(gate) = &self.gate {
                    gate.invalidate();
                }
                self.menu_press = None;
                self.pins = p;
                self.rebuild();
                crate::launchpad::sync(&self.catalog, &self.pins, cx);
            }
            Err(_) => self.error = Some(tr("Cannot save Dock preferences")),
        }
        cx.notify();
    }
    fn menu_rows(&self) -> Vec<MenuRow<Choice>> {
        let Some(m) = &self.menu else { return vec![] };
        if m.epoch != self.tasks.epoch || !allowed(self.tasks.admission) {
            return vec![];
        }
        if let Some(t) = self
            .minimized_tasks()
            .find(|t| Self::minimized_key(t.id) == m.key)
        {
            let mut rows = vec![MenuRow::item(
                "restore",
                tr("Restore"),
                Choice::Task(t.id, Action::Activate),
            )];
            if t.closeable {
                rows.push(MenuRow::item(
                    "close",
                    tr("Close"),
                    Choice::Task(t.id, Action::Close),
                ));
            }
            return rows;
        }
        if m.key == APPS_KEY {
            return MaterialPreset::ALL
                .into_iter()
                .map(|preset| {
                    let label = match preset {
                        MaterialPreset::Glass => tr("Glass"),
                        MaterialPreset::Frosted => tr("Frosted glass"),
                        MaterialPreset::Solid => tr("Solid"),
                    };
                    let mut row = MenuRow::item(preset.name(), label, Choice::Material(preset));
                    row.checked = self.prefs.material == preset;
                    row
                })
                .collect();
        }
        if m.key == TRASH_KEY {
            if m.confirm {
                return vec![
                    MenuRow::item(
                        "confirm",
                        tr("Permanently empty Trash"),
                        Choice::TrashConfirm,
                    ),
                    MenuRow::item("cancel", tr("Cancel"), Choice::Cancel),
                ];
            }
            let mut rows = vec![MenuRow::item("open", tr("Open"), Choice::TrashOpen)];
            if self.trash_full && !self.trash_busy {
                rows.push(MenuRow::item(
                    "empty",
                    tr("Empty Trash"),
                    Choice::TrashEmpty,
                ));
            }
            return rows;
        }
        let Some(group) = self.groups.get(&m.key) else {
            return vec![];
        };
        let mut rows = vec![];
        let app_task = app_menu_task(group);
        if let (Some((id, rev, parent)), Some(task)) = (m.app_page, app_task)
            && task.id == id
            && task.application.revision == rev
            && let Some(current) = task
                .application
                .rows
                .iter()
                .find(|r| r.id == parent && r.submenu)
        {
            rows.push(MenuRow::item(
                "app-back",
                tr("Back"),
                Choice::AppPage(id, rev, current.parent),
            ));
            rows.extend(app_rows(task, parent));
            return rows;
        }
        for task in &group.windows {
            let mut row = MenuRow::item(
                format!("window-{}", task.id),
                if task.title.is_empty() {
                    group.label.clone()
                } else {
                    task.title.clone()
                },
                Choice::Task(task.id, Action::Activate),
            );
            row.checked = task.active;
            row.maximum_width = Some(320.);
            rows.push(row);
        }
        if !group.windows.is_empty() {
            rows.push(MenuRow::separator("window-separator"));
        }
        if let Some(task) = app_task {
            let app = app_rows(task, 0);
            if !app.is_empty() {
                rows.extend(app);
                rows.push(MenuRow::separator("application-separator"));
            }
        }
        if group.launchable || group.pinned {
            rows.push(MenuRow::item(
                "pin",
                if group.pinned {
                    tr("Remove from Dock")
                } else {
                    tr("Keep in Dock")
                },
                Choice::Pin(group.key.clone(), !group.pinned),
            ));
        }
        if group.windows.is_empty() && group.launchable {
            rows.push(MenuRow::item(
                "open",
                tr("Open"),
                Choice::Open(group.key.clone()),
            ));
        }
        if group.windows.len() == 1 {
            let t = &group.windows[0];
            rows.push(MenuRow::item(
                "minimize",
                if t.minimized {
                    tr("Restore")
                } else {
                    tr("Minimize")
                },
                Choice::Task(
                    t.id,
                    if t.minimized {
                        Action::Activate
                    } else {
                        Action::Minimize
                    },
                ),
            ));
            if t.closeable {
                rows.push(MenuRow::item(
                    "quit",
                    tr("Quit"),
                    Choice::Task(t.id, Action::Close),
                ));
            }
        } else if group.windows.len() > 1 {
            if group.windows.len() <= 64
                && same_owner(group)
                && group.windows.iter().all(|w| w.closeable)
            {
                rows.push(MenuRow::item(
                    "quit-group",
                    tr("Quit"),
                    Choice::CloseGroup(group.windows.iter().map(|w| w.id).collect()),
                ));
                return rows;
            }
            for t in &group.windows {
                if t.closeable {
                    let mut row = MenuRow::item(
                        format!("close-{}", t.id),
                        format!(
                            "{} {}",
                            tr("Close"),
                            if t.title.is_empty() {
                                &group.label
                            } else {
                                &t.title
                            }
                        ),
                        Choice::Task(t.id, Action::Close),
                    );
                    row.maximum_width = Some(320.);
                    rows.push(row);
                }
            }
        }
        rows
    }
    fn press_menu(&mut self, token: u64, choice: Choice, w: &Window) {
        self.menu_press = None;
        if self.interactive(w)
            && self
                .menu
                .as_ref()
                .is_some_and(|m| m.token == token && m.epoch == self.tasks.epoch)
        {
            self.menu_press = Some((token, choice));
        }
    }
    fn choose(&mut self, token: u64, choice: Choice, w: &mut Window, cx: &mut Context<Self>) {
        if !consume_menu_press(&mut self.menu_press, token, &choice)
            || !self.interactive(w)
            || !self
                .menu
                .as_ref()
                .is_some_and(|m| m.token == token && m.epoch == self.tasks.epoch)
        {
            return;
        }
        // Changed or removed rows cannot inherit a press from the old menu.
        if !self
            .menu_rows()
            .iter()
            .any(|r| r.enabled && r.action.as_ref() == Some(&choice))
        {
            return;
        }
        match choice {
            Choice::CloseGroup(members) => {
                if let Some(id) = members.first().copied()
                    && self
                        .session
                        .as_ref()
                        .and_then(|s| s.request_with_members(w, id, Action::CloseGroup, &members))
                        .is_none()
                {
                    self.error = Some(tr("Window action unavailable"));
                }
                self.close_menu(cx);
            }
            Choice::AppPage(task, rev, id) => {
                let Some(token) = self.token() else {
                    return;
                };
                if let Some(m) = self.menu.as_mut() {
                    m.app_page = (id != 0).then_some((task, rev, id));
                    m.token = token;
                }
                cx.notify();
            }
            Choice::Task(id, a) => {
                self.task_action(id, a, w, cx);
                self.close_menu(cx);
            }
            Choice::Open(id) => {
                self.close_menu(cx);
                self.launch(&id, cx);
            }
            Choice::Pin(id, pin) => {
                self.close_menu(cx);
                if !pin || self.catalog.get(&id).is_some() {
                    self.edit_pins(
                        |p| {
                            if pin {
                                p.pin(&id);
                            } else {
                                p.unpin(&id);
                            }
                        },
                        cx,
                    );
                }
            }
            Choice::Material(material) => {
                self.close_menu(cx);
                match DockPrefs::set_material(&self.path, material) {
                    Ok(()) => self.prefs.material = material,
                    Err(_) => self.error = Some(tr("Cannot save Dock preferences")),
                }
                cx.notify();
            }
            Choice::TrashOpen => {
                self.close_menu(cx);
                self.open_trash(cx);
            }
            Choice::TrashEmpty => {
                if let Some(new_token) = self.token()
                    && let Some(m) = &mut self.menu
                {
                    m.confirm = true;
                    m.token = new_token;
                    if let Some(gate) = &self.gate {
                        gate.invalidate();
                    }
                    cx.notify();
                }
            }
            Choice::TrashConfirm => self.empty_trash(w, cx),
            Choice::Cancel => self.close_menu(cx),
        }
    }
}
// An app ID is a display hint. Never merge metadata or a group close across
// different Wayland connections just because the desktop ID looks alike.
fn app_badge(count: u32, icon: Rect, opacity: f32, window: &Window, cx: &App) -> gpui::Div {
    use lawn_toolkit::ui::{geometry::Color, label::Label};
    let height = (icon.w * 0.34).round().max(14.);
    let mut label = Label::new(if count > 99 {
        "99+".to_string()
    } else {
        count.to_string()
    });
    label.set_font_size(f64::from((height * 0.6).round()));
    label.set_weight(600);
    label.set_font_features(vec![("tnum".into(), 1)]);
    label.set_color(Some(Color::rgb(0xffffff).into()));
    let measured = label.size_hint(window, cx);
    let width = height.max(measured.width as f32 + height * 0.30);
    let outset = (height * 0.2).round();
    div()
        .absolute()
        .left(px(icon.right() + outset - width))
        .top(px(icon.y - outset))
        .w(px(width))
        .h(px(height))
        .rounded(px(height * 0.5))
        .opacity(opacity)
        .bg(gpui::rgb(0xff3b30))
        .flex()
        .justify_center()
        .items_center()
        .child(label.element(window, cx))
}
fn same_owner(group: &Group) -> bool {
    group.windows.first().is_some_and(|first| {
        first.application.owner != 0
            && !first.app_id.is_empty()
            && group
                .windows
                .iter()
                .all(|w| w.application.owner == first.application.owner && w.app_id == first.app_id)
    })
}
fn app_menu_task(group: &Group) -> Option<&TaskWindow> {
    if !same_owner(group) {
        return None;
    }
    group
        .windows
        .iter()
        .find(|w| w.active && w.application.has_menu)
        .or_else(|| group.windows.iter().find(|w| w.application.has_menu))
}
fn app_rows(task: &TaskWindow, parent: i32) -> Vec<MenuRow<Choice>> {
    let mut rows = Vec::new();
    let mut separator = None;
    for r in task.application.rows.iter().filter(|r| r.parent == parent) {
        if r.separator {
            if !rows.is_empty() {
                separator = Some(r.id);
            }
            continue;
        }
        if let Some(line) = separator.take() {
            rows.push(MenuRow::separator(format!("app-sep-{line}")));
        }
        let choice = if r.submenu {
            Choice::AppPage(task.id, task.application.revision, r.id)
        } else {
            Choice::Task(
                task.id,
                Action::AppMenu {
                    revision: task.application.revision,
                    item: r.id,
                },
            )
        };
        let mut row = MenuRow::item(
            format!("app-{}-{}", task.id, r.id),
            if r.submenu {
                format!("{}  ›", r.label)
            } else {
                r.label.clone()
            },
            choice,
        );
        row.enabled = r.enabled;
        row.checked = r.checked;
        row.maximum_width = Some(320.);
        rows.push(row);
    }
    rows
}
fn consume_menu_press(press: &mut Option<(u64, Choice)>, token: u64, choice: &Choice) -> bool {
    press.take().is_some_and(|(pressed_token, pressed_choice)| {
        pressed_token == token && pressed_choice == *choice
    })
}
fn allowed(admission: Admission) -> bool {
    matches!(admission, Admission::Ready | Admission::Unsupported)
}
fn same_authority(s: &TaskSnapshot, epoch: u64, admission: Admission) -> bool {
    s.epoch == epoch && s.admission == admission && allowed(admission)
}
fn missing_service(name: &str) -> bool {
    matches!(
        name,
        "org.freedesktop.DBus.Error.ServiceUnknown"
            | "org.freedesktop.DBus.Error.NameHasNoOwner"
            | "org.freedesktop.DBus.Error.UnknownMethod"
            | "org.freedesktop.DBus.Error.UnknownObject"
    )
}
fn safe_theme_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 256
        && name != "."
        && name != ".."
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}
fn task_key(catalog: &Catalog, t: &TaskWindow) -> String {
    let raw = &t.app_id;
    let direct = if raw.starts_with('/') || raw.ends_with(".desktop") {
        raw.clone()
    } else {
        format!("{raw}.desktop")
    };
    if catalog.get(&direct).is_some() {
        return direct;
    }
    let mut matches = catalog.applications().filter(|(id, app)| {
        id.eq_ignore_ascii_case(&direct)
            || !app.startup_wm_class.is_empty() && app.startup_wm_class.eq_ignore_ascii_case(raw)
    });
    if let Some((id, _)) = matches.next()
        && matches.next().is_none()
    {
        return id.to_owned();
    }
    format!("@window-app:{raw}")
}
fn group_for(key: &str, catalog: &Catalog, pinned: bool, task: Option<&TaskWindow>) -> Group {
    let package = lawn_dock::is_package_pin(key);
    let app = catalog.get(key);
    let (label, artwork) = if let Some(a) = app {
        (
            a.name.clone(),
            Artwork::Theme {
                name: a.icon.clone(),
                fallback: "application-x-desktop".into(),
            },
        )
    } else if package {
        (
            std::path::Path::new(key)
                .file_stem()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|| tr("Application package")),
            Artwork::Theme {
                name: "application-vnd.bundle.package".into(),
                fallback: "application-x-desktop".into(),
            },
        )
    } else if let Some(t) = task {
        let icon = if safe_theme_name(&t.app_id) {
            t.app_id.to_lowercase()
        } else {
            "application-x-desktop".into()
        };
        (
            t.app_id.clone(),
            Artwork::Theme {
                name: icon,
                fallback: "application-x-desktop".into(),
            },
        )
    } else {
        (key.to_owned(), Artwork::Missing)
    };
    Group {
        key: key.into(),
        label,
        artwork,
        pinned,
        launchable: app.is_some() || package,
        windows: vec![],
    }
}
fn cross_of(d: Direction, r: Rect) -> f32 {
    if d == Direction::Bottom { r.h } else { r.w }
}
fn edge(d: Direction) -> Edge {
    match d {
        Direction::Bottom => Edge::Bottom,
        Direction::Left => Edge::Left,
        Direction::Right => Edge::Right,
    }
}
fn menu_position(
    d: Direction,
    panel: Rect,
    icon: Rect,
    mw: f32,
    mh: f32,
    v: Rect,
    min_edge: f32,
) -> (Rect, f32) {
    let clamp = |pos: f32, available: f32, extent: f32| {
        if available >= extent + 12. {
            pos.round().clamp(6., available - extent - 6.)
        } else {
            pos.round().clamp(0., (available - extent).max(0.))
        }
    };
    let (x, y, arrow) = match d {
        Direction::Bottom => {
            let c = icon.x + icon.w / 2.;
            let x = clamp(icon.x.min(c - min_edge / 2.), v.w, mw);
            (x, (panel.y.min(icon.y) - MENU_GAP - mh).max(0.), c - x)
        }
        Direction::Left => {
            let c = icon.y + icon.h / 2.;
            let y = clamp(icon.y.min(c - min_edge / 2.), v.h, mh);
            (
                (panel.right().max(icon.right()) + MENU_GAP).min((v.w - mw).max(0.)),
                y,
                c - y,
            )
        }
        Direction::Right => {
            let c = icon.y + icon.h / 2.;
            let y = clamp(icon.y.min(c - min_edge / 2.), v.h, mh);
            ((panel.x.min(icon.x) - MENU_GAP - mw).max(0.), y, c - y)
        }
    };
    (Rect::new(x, y, mw, mh), arrow)
}
impl Render for NativeDock {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.output_owner.observe_configure(w);
        let options = dock_options(self.prefs);
        let viewport = w.viewport_size();
        let width = viewport.width.as_f32();
        let height = viewport.height.as_f32();
        if width <= 0. || height <= 0. {
            self.tip.hide(cx);
            if let Some(session) = &self.session {
                let _ = session.minimized_previews(w, &[]);
            }
            self.assets.set_previews(Default::default());
            return div().size_full().into_any_element();
        }
        if matches!(
            self.tasks.admission,
            Admission::Inactive | Admission::Disconnected
        ) {
            if self.zone != 0 {
                w.set_exclusive_zone(px(0.));
                self.zone = 0;
            }
            self.tip.hide(cx);
            self.assets.set_previews(Default::default());
            if let Some(g) = &self.gate {
                g.clear(w);
            }
            if let Some(s) = &self.session {
                s.set_backdrop(w, None);
            }
            return div().size_full().into_any_element();
        }
        let native = Rect::new(0., 0., width, height);
        let scale = f64::from(w.scale_factor());
        let minimized = self.minimized_items();
        self.strip.set_minimized(minimized);
        let items = self.items();
        let bound = if options.direction == Direction::Bottom {
            width
        } else {
            height
        };
        self.strip.update(
            &items,
            dock_layout::trash_item(self.trash_full),
            options,
            Some(bound.round() as i32),
            !cx.reduce_motion(),
        );
        let delta = self
            .strip
            .advance(self.clock.elapsed().as_secs_f64() * 1000.);
        if delta.running || self.strip.moving() {
            w.request_animation_frame();
        }
        let dimmed = self
            .menu
            .as_ref()
            .map(|m| m.key.as_str())
            .or(self.pressed.as_ref().map(|(key, _)| key.as_str()));
        let Some((frame, g)) = self.strip.frame(
            options,
            RectI::new(0, 0, width.round() as i32, height.round() as i32),
            scale,
            dimmed,
        ) else {
            return div().size_full().into_any_element();
        };
        if let Some(session) = &self.session {
            let visible = frame
                .items
                .iter()
                .filter(|i| i.interactive && i.opacity > 0. && i.icon.clipped(native).is_some())
                .map(|i| i.key.as_str())
                .collect::<BTreeSet<_>>();
            let ids = self
                .minimized_tasks()
                .filter(|t| visible.contains(Self::minimized_key(t.id).as_str()))
                .map(|t| t.id)
                .take(32)
                .collect::<Vec<_>>();
            let images = session
                .minimized_previews(w, &ids)
                .into_iter()
                .map(|(id, v)| (Self::minimized_key(id), v))
                .collect();
            self.assets.set_previews(images);
        }
        self.tip.sync(
            &frame,
            self.hovered.as_deref().filter(|_| {
                self.menu.is_none()
                    && self.pressed.is_none()
                    && self.drag_start.is_none()
                    && !cx.has_active_drag()
                    && self.live_allowed()
            }),
            self.error.as_deref(),
            options.direction,
            w,
            cx,
        );
        let metrics = g.metrics();
        let reach = if options.magnification() {
            self.strip.layout.window_across(
                options,
                scale,
                self.strip.layout.rest_window_thickness(),
            )
        } else {
            0
        };
        let managed = self.session.as_ref().is_some_and(|s| {
            s.set_edge_policy(
                w,
                self.prefs.visibility,
                presentation::fixed_reservation(options, metrics),
                reach,
                self.menu.is_some() || self.drag_start.is_some(),
            )
        });
        // v2 supplies the effective reservation itself, so the normal layer
        // never owns an additional strut. Unsupported auto modes stay visible
        // and non-reserving; don't hide a layer with no authoritative revealer.
        let zone = if managed {
            0
        } else {
            reservation(options, metrics)
        };
        if zone != self.zone {
            self.zone = zone;
            w.set_exclusive_zone(px(zone as f32));
        }
        let rows = self.menu_rows();
        let e = edge(options.direction);
        let extent = dock_menu::menu_size_for(&rows, e, w, cx);
        let base = self.strip.layout.window_across(
            options,
            scale,
            self.strip.layout.window_thickness(options),
        );
        let extra = if rows.is_empty() {
            0.
        } else if options.direction == Direction::Bottom {
            extent.height.as_f32() + MENU_GAP
        } else {
            extent.width.as_f32() + MENU_GAP
        };
        let max_cross = w
            .display(cx)
            .map(|d| {
                if options.direction == Direction::Bottom {
                    d.bounds().size.height.as_f32()
                } else {
                    d.bounds().size.width.as_f32()
                }
            })
            .unwrap_or(base as f32 + extra);
        let step = presentation::device_step(scale);
        let wanted = (((base as f32 + extra).ceil() as i32).saturating_add(step - 1) / step * step)
            .min((max_cross.floor() as i32 / step * step).max(step))
            .max(1);
        if wanted != self.requested_cross {
            self.requested_cross = wanted;
            cx.defer_in(w, move |s, w, _| {
                if s.requested_cross == wanted {
                    w.resize(requested(options, wanted));
                }
            });
        }
        let menu = if !rows.is_empty() && cross_of(options.direction, native) + 1. >= wanted as f32
        {
            self.menu
                .as_ref()
                .and_then(|m| frame.items.iter().find(|i| i.key == m.key))
                .map(|i| {
                    let min_edge = BubbleShape {
                        continuous_corners: true,
                        radius: Theme::current(cx).window_radius,
                        arrow_width: 14.,
                        arrow_length: 8.,
                        ..Default::default()
                    }
                    .minimum_edge_length() as f32;
                    menu_position(
                        options.direction,
                        frame.panel,
                        i.icon,
                        extent.width.as_f32(),
                        extent.height.as_f32(),
                        native,
                        min_edge,
                    )
                })
        } else {
            None
        };
        let mut input = frame.input.clone();
        if let Some((r, _)) = menu {
            if let Some(r) = r.clipped(native) {
                input.push(r);
            }
            if let Some(m) = &self.menu
                && let Some(i) = frame.items.iter().find(|i| i.key == m.key)
            {
                let gap = match options.direction {
                    Direction::Bottom => Rect::new(
                        i.icon.x.min(r.x),
                        r.bottom(),
                        i.icon.right().max(r.right()) - i.icon.x.min(r.x),
                        (frame.panel.y - r.bottom()).max(0.),
                    ),
                    Direction::Left => Rect::new(
                        frame.panel.right(),
                        i.icon.y.min(r.y),
                        (r.x - frame.panel.right()).max(0.),
                        i.icon.bottom().max(r.bottom()) - i.icon.y.min(r.y),
                    ),
                    Direction::Right => Rect::new(
                        r.right(),
                        i.icon.y.min(r.y),
                        (frame.panel.x - r.right()).max(0.),
                        i.icon.bottom().max(r.bottom()) - i.icon.y.min(r.y),
                    ),
                };
                if let Some(gap) = gap.clipped(native) {
                    input.push(gap);
                }
            }
        }
        // Stage exact actionable layout, not merely the bounding input band.
        // A pressed/hover tint or icon-only paint cannot redirect an action;
        // any slot/order/menu/action change needs its own successful frame.
        let menu_hit = menu.and_then(|(r, arrow)| {
            self.menu
                .as_ref()
                .map(|m| (m.token, r, arrow, rows.clone()))
        });
        let hit_tree = HitTree::new(
            options.direction,
            &frame,
            allowed(self.tasks.admission),
            menu_hit,
        );
        if let Some(gate) = &self.gate {
            let bounds = input.iter().map(|r| r.bounds()).collect();
            if menu.is_some() {
                // The actual row scroll position is owned by GPUI. Do not
                // reuse admission across a potentially different scroll paint.
                gate.stage(w, bounds);
            } else {
                gate.stage_with_semantics(w, bounds, hit_tree);
            }
        }
        let spec = self
            .prefs
            .material
            .backdrop(Theme::current(cx).dark_mode, self.prefs.glass_tint)
            .map(|material| {
                let r = g.glass_rect(material.bevel);
                BackdropSpec {
                    rect: BackdropRect {
                        x: r.x,
                        y: r.y,
                        width: r.width,
                        height: r.height,
                    },
                    radius: g.corner_radius.round() as i32,
                    material,
                }
            });
        // Passing None explicitly removes any previous compositor glass.
        let glass = self
            .session
            .as_ref()
            .is_some_and(|s| s.set_backdrop(w, spec));
        let mode = if glass {
            MaterialMode::NativeGlass
        } else {
            MaterialMode::OpaqueFallback
        };
        let mut root =
            div()
                .id("native-dock-layer")
                .relative()
                .size_full()
                .child(dock_view::render_strip(
                    &frame,
                    &mut self.assets,
                    mode,
                    w,
                    cx,
                ));
        // Snapshot target slots once per actual button press, rather than
        // chasing the already-previewed order while icons animate underneath.
        let pin_slots: Rc<Vec<(String, Rect)>> = Rc::new(
            frame
                .items
                .iter()
                .filter(|i| {
                    i.interactive
                        && i.opacity > 0.
                        && (i.key == APPS_KEY || self.pins.ids().contains(&i.key))
                })
                .map(|i| (i.key.clone(), i.slot))
                .collect(),
        );
        // Draw badges beneath transparent hit targets and never give them an
        // independent input region. Their anchor follows the animated artwork.
        if self.tasks.available() {
            for i in &frame.items {
                if i.opacity <= 0. || !i.icon.valid() {
                    continue;
                }
                if let Some(g) = self.groups.get(&i.key).filter(|g| same_owner(g)) {
                    let count = g
                        .windows
                        .iter()
                        .map(|w| w.application.badge)
                        .max()
                        .unwrap_or(0);
                    if count > 0 {
                        root = root.child(app_badge(count, i.icon, i.opacity, w, cx));
                    }
                }
            }
        }
        for i in frame
            .items
            .iter()
            .filter(|i| i.interactive && i.opacity > 0. && allowed(self.tasks.admission))
        {
            let key = i.key.clone();
            let right = key.clone();
            let right_down = key.clone();
            let left_down = key.clone();
            let pin_slots = pin_slots.clone();
            let drop_target = key.clone();
            let slot = i.slot;
            let hover = key.clone();
            let hit = dock_view::absolute(i.slot)
                .id(format!("hit-{key}"))
                .cursor_pointer()
                .on_hover(cx.listener(move |s, on, _, cx| {
                    if *on {
                        s.tip_leave = None;
                        s.hovered = Some(hover.clone());
                        cx.notify();
                    } else if s.hovered.as_ref() == Some(&hover) {
                        let key = hover.clone();
                        s.tip_leave = Some(cx.spawn(async move |owner, cx| {
                            cx.background_executor()
                                .timer(Duration::from_millis(150))
                                .await;
                            let _ = owner.update(cx, |s, cx| {
                                if s.hovered.as_ref() == Some(&key) {
                                    s.hovered = None;
                                    cx.notify();
                                }
                            });
                        }));
                    }
                }))
                .on_drop(cx.listener(move |s, files: &gpui::ExternalPaths, w, cx| {
                    s.accept_paths(files, &drop_target, slot, options.direction, w, cx);
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |s, event: &gpui::MouseDownEvent, w, cx| {
                        if !s.interactive(w) {
                            s.cancel_gesture();
                            return;
                        }
                        s.pressed = Some((left_down.clone(), MouseButton::Left));
                        s.tear_off_armed = false;
                        s.drag_consumed = false;
                        s.drag_preview = None;
                        s.drag_slots = Some(pin_slots.clone());
                        s.drag_start = Some((left_down.clone(), event.position));
                        cx.notify();
                    }),
                )
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(move |s, _, w, cx| {
                        // GPUI also translates a real OS file drop into MouseUp.
                        // A submitted external offer is not an icon click.
                        if cx.has_active_drag() {
                            return;
                        }
                        if !s.interactive(w) {
                            s.cancel_gesture();
                            cx.notify();
                            return;
                        }
                        let activate = !s.finish_drag(w, cx)
                            && s.pressed
                                .as_ref()
                                .is_some_and(|(k, b)| k == &key && *b == MouseButton::Left);
                        s.pressed = None;
                        if activate {
                            s.click(key.clone(), w, cx);
                        } else {
                            cx.notify();
                        }
                        cx.stop_propagation();
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |s, _, w, cx| {
                        if s.interactive(w) {
                            s.pressed = Some((right_down.clone(), MouseButton::Right));
                            cx.notify();
                        }
                    }),
                )
                .on_mouse_up(
                    MouseButton::Right,
                    cx.listener(move |s, _, w, cx| {
                        if s.interactive(w)
                            && s.pressed
                                .take()
                                .is_some_and(|(k, b)| k == right && b == MouseButton::Right)
                        {
                            s.select(right.clone(), w, cx);
                        } else {
                            s.pressed = None;
                            cx.notify();
                        }
                        cx.stop_propagation();
                    }),
                );
            root = root.child(hit);
        }
        if let Some((r, arrow)) = menu
            && let Some(token) = self.menu.as_ref().map(|m| m.token)
        {
            root = root.child(dock_view::absolute(r).child(dock_menu::render_menu_guarded(
                &rows,
                e,
                arrow,
                w,
                cx,
                move |s, a, w, _| s.press_menu(token, a, w),
                move |s, a, w, cx| s.choose(token, a, w, cx),
            )));
        }
        let owner = cx.weak_entity();
        root = root.child(
            gpui::canvas(
                |_, _, _| (),
                move |_, _, w, _| {
                    dock_drop::track_pin_grab(
                        owner,
                        g.rest_panel,
                        g.metrics().thickness(),
                        options.direction,
                        w,
                    );
                },
            )
            .absolute()
            .size(px(1.)),
        );
        root.on_mouse_move(cx.listener(move |s, event: &gpui::MouseMoveEvent, w, cx| {
            if !s.interactive(w) {
                return;
            }
            let along = if options.direction == Direction::Bottom {
                event.position.x.as_f32()
            } else {
                event.position.y.as_f32()
            };
            let changed = s.menu.is_none() && s.strip.track(f64::from(along));
            if let Some((key, start)) = &s.drag_start {
                let dx = (event.position.x - start.x).as_f32();
                let dy = (event.position.y - start.y).as_f32();
                if dx * dx + dy * dy >= 100.
                    && !s.tear_off_armed
                    && (s.pins.ids().contains(key) || s.catalog.get(key).is_some())
                {
                    let pos = event.position;
                    let target = s.drag_slots.as_deref().and_then(|slots| {
                        slots
                            .iter()
                            .find(|(_, r)| r.contains(pos.x.as_f32(), pos.y.as_f32()))
                            .map(|(id, r)| {
                                if id == APPS_KEY {
                                    (s.pins.ids().first().cloned(), false)
                                } else {
                                    let after = if options.direction == Direction::Bottom {
                                        pos.x.as_f32() >= r.x + r.w / 2.
                                    } else {
                                        pos.y.as_f32() >= r.y + r.h / 2.
                                    };
                                    (Some(id.clone()), after)
                                }
                            })
                    });
                    let next = target.map(|(id, after)| (key.clone(), id, after));
                    if !s.drag_consumed || s.drag_preview != next {
                        s.drag_consumed = true;
                        s.drag_preview = next;
                        s.pressed = None;
                        cx.notify();
                    }
                }
            }
            if changed {
                cx.notify();
            }
        }))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|s, _, w, cx| {
                s.finish_drag(w, cx);
            }),
        )
        .on_hover(cx.listener(|s, on, _, cx| {
            s.pointer_inside = *on;
            if !*on {
                // Leaving this element during an implicit pointer grab does
                // not end the gesture. A real platform leave cancels it.
                if s.drag_start.is_none() {
                    s.cancel_gesture();
                }
                s.strip.leave();
                if let Some(token) = s.menu.as_ref().map(|m| m.token) {
                    cx.spawn(async move |weak, cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(200))
                            .await;
                        let _ = weak.update(cx, |s: &mut Self, cx| {
                            if !s.pointer_inside && s.menu.as_ref().map(|m| m.token) == Some(token)
                            {
                                s.close_menu(cx);
                            }
                        });
                    })
                    .detach();
                }
                cx.notify();
            }
        }))
        .into_any_element()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn visual_only_paint_is_not_a_new_actionable_hit_tree() {
        use crate::dock_view::{VisualFrame, VisualItem};
        let r = Rect::new(1., 2., 70., 70.);
        let mut frame = VisualFrame {
            items: vec![VisualItem {
                key: "first".into(),
                label: "First".into(),
                artwork: Artwork::Missing,
                icon: r,
                slot: r,
                dot: None,
                opacity: 1.,
                raster_logical: 54,
                dimmed: false,
                interactive: true,
            }],
            ..Default::default()
        };
        let original = HitTree::new(Direction::Bottom, &frame, true, None);
        frame.items[0].dimmed = true;
        frame.items[0].icon = Rect::new(3., 4., 60., 60.);
        assert_eq!(
            original,
            HitTree::new(Direction::Bottom, &frame, true, None)
        );
        frame.items[0].slot.x += 1.;
        assert_ne!(
            original,
            HitTree::new(Direction::Bottom, &frame, true, None)
        );
        frame.items[0].slot = r;
        assert_ne!(
            original,
            HitTree::new(Direction::Bottom, &frame, false, None)
        );
        let open = Some((
            1,
            r,
            0.,
            vec![MenuRow::item("row", "Open", Choice::TrashOpen)],
        ));
        let confirm = Some((
            1,
            r,
            0.,
            vec![MenuRow::item("row", "Confirm", Choice::TrashConfirm)],
        ));
        assert_ne!(
            HitTree::new(Direction::Bottom, &frame, true, open),
            HitTree::new(Direction::Bottom, &frame, true, confirm)
        );
    }
    #[test]
    fn existing_same_layer_menu_fits_expansion_without_growing_reservation() {
        // Run the existing production StripState and exact menu_position,
        // not an independent popup approximation. Geometry only: native
        // seat/serial and frame submission remain separately gated.
        for scale in [1., 1.5, 2.] {
            for direction in [Direction::Bottom, Direction::Left, Direction::Right] {
                let options = presentation::DockOptions {
                    direction,
                    ..Default::default()
                };
                let along = 1440;
                let mut strip = StripState::default();
                let rows = [
                    dock_layout::apps_item(),
                    Item {
                        key: "fixture.desktop".into(),
                        label: "Fixture".into(),
                        artwork: Artwork::Missing,
                        running: true,
                        pinned: true,
                        interactive: true,
                    },
                ];
                strip.update(
                    &rows,
                    dock_layout::trash_item(false),
                    options,
                    Some(along),
                    false,
                );
                let base = strip.layout.window_across(
                    options,
                    scale,
                    strip.layout.window_thickness(options),
                );
                let native = |cross| {
                    if direction == Direction::Bottom {
                        RectI::new(0, 0, along, cross)
                    } else {
                        RectI::new(0, 0, cross, along)
                    }
                };
                let (_, original) = strip.frame(options, native(base), scale, None).unwrap();
                let (mw, mh) = if direction == Direction::Bottom {
                    (168., 108.)
                } else {
                    (176., 100.)
                };
                let extra = if direction == Direction::Bottom {
                    mh
                } else {
                    mw
                } + MENU_GAP;
                let step = presentation::device_step(scale);
                let expanded = ((base as f32 + extra).ceil() as i32 + step - 1) / step * step;
                let geometry = native(expanded);
                let (frame, g) = strip.frame(options, geometry, scale, None).unwrap();
                assert_eq!(original.reservation, g.reservation);
                let icon = frame
                    .items
                    .iter()
                    .find(|i| i.key == "fixture.desktop")
                    .unwrap()
                    .icon;
                let viewport = Rect::new(0., 0., geometry.width as f32, geometry.height as f32);
                let min_edge = BubbleShape {
                    continuous_corners: true,
                    radius: 14.,
                    arrow_width: 14.,
                    arrow_length: 8.,
                    ..Default::default()
                }
                .minimum_edge_length() as f32;
                let (r, arrow) =
                    menu_position(direction, frame.panel, icon, mw, mh, viewport, min_edge);
                assert!(
                    r.x >= 0. && r.y >= 0. && r.right() <= viewport.w && r.bottom() <= viewport.h
                );
                match direction {
                    Direction::Bottom => {
                        assert!((r.x + arrow - (icon.x + icon.w / 2.)).abs() < 0.001);
                        assert!(r.bottom() <= frame.panel.y.min(icon.y) - MENU_GAP + 0.001);
                    }
                    Direction::Left => {
                        assert!((r.y + arrow - (icon.y + icon.h / 2.)).abs() < 0.001);
                        assert!(r.x >= frame.panel.right().max(icon.right()) + MENU_GAP - 0.001);
                    }
                    Direction::Right => {
                        assert!((r.y + arrow - (icon.y + icon.h / 2.)).abs() < 0.001);
                        assert!(r.right() <= frame.panel.x.min(icon.x) - MENU_GAP + 0.001);
                    }
                }
            }
        }
    }

    #[test]
    fn menu_requires_same_semantic_press_and_consumes_once() {
        let mut press = Some((1, Choice::TrashOpen));
        assert!(!consume_menu_press(&mut press, 2, &Choice::TrashConfirm));
        assert!(press.is_none());
        press = Some((2, Choice::TrashOpen));
        assert!(!consume_menu_press(&mut press, 2, &Choice::TrashConfirm));
        assert!(!consume_menu_press(&mut press, 2, &Choice::TrashConfirm));
        press = Some((2, Choice::TrashConfirm));
        assert!(consume_menu_press(&mut press, 2, &Choice::TrashConfirm));
        assert!(!consume_menu_press(&mut press, 2, &Choice::TrashConfirm));
    }
    #[test]
    fn old_async_epoch_cannot_inherit_new_admission() {
        let current = TaskSnapshot {
            admission: Admission::Ready,
            epoch: 5,
            ..Default::default()
        };
        assert!(same_authority(&current, 5, Admission::Ready));
        assert!(!same_authority(
            &TaskSnapshot {
                admission: Admission::Inactive,
                ..current.clone()
            },
            5,
            Admission::Ready
        ));
        assert!(!same_authority(
            &TaskSnapshot {
                epoch: 6,
                ..current.clone()
            },
            5,
            Admission::Ready
        ));
        assert!(!same_authority(&current, 5, Admission::Unsupported));
    }
}
