// Copyright 2026 Reion Wong <reionwong@gmail.com>
// SPDX-License-Identifier: BSD-3-Clause
//! Bounded ordinary Launchpad fallback after a verified absent native service.
//! Adapted source geometry/categories/navigation glyphs from Cutefish
//! b9331feaf41b332672d4f0d4302056552a5a8323, shell/launchpad/{launchpad_metrics,
//! launchpad_navigation,launchpad_category,launchpad_view}. No second
//! ApplicationRegistry, D-Bus name, compositor shell role, task/snapshot,
//! wallpaper sampling, or duplicate Favorites/folder persistence.
//! Used only when no preference is set and activation confirms that Classic
//! is not installed. An explicitly selected provider is never substituted.
//! Caller supplies the exact
//! weak parent/session epoch predicate; dismiss on real endpoint or revocation.
use crate::dock_menu::{MenuRow, menu_size_for, render_menu};
use gpui::{
    AnyElement, AnyWindowHandle, App, AppContext, Bounds, Context, Entity, Global,
    InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels, Point, Render, Rgba, Role,
    StatefulInteractiveElement, Styled, Subscription, Task, TitlebarOptions, Window, WindowBounds,
    WindowHandle, WindowKind, WindowOptions, div, px, size,
};
use lawn_dock::{APP_ID, Application, Catalog, Pins, launch};
use lawn_toolkit::{
    base::i18n::tr,
    ui::{
        bubble_shape::Edge,
        color_id::ColorId,
        color_mixer::ColorRecipe,
        geometry::Color,
        icon::{Icon, theme_icon_resolution},
        icon_loader,
        label::{Label, TextAlignment},
        popup_host::deferred_exact_popup,
        search_field::SearchField,
        text_field_view::{TextFieldEvent, TextFieldView},
        theme::Theme,
    },
};
use std::{path::PathBuf, rc::Rc, sync::Once};

#[derive(Clone)]
struct Input {
    catalog: Catalog,
    pins: Pins,
    pin_path: PathBuf,
    parent: AnyWindowHandle,
    authority: Rc<dyn Fn() -> bool>,
}
impl Input {
    fn admitted(&self, cx: &App) -> bool {
        (self.authority)()
            && cx
                .windows()
                .iter()
                .any(|w| w.window_id() == self.parent.window_id())
    }
}
#[derive(Default)]
struct Owner {
    generation: u64,
    pending: Option<Task<()>>,
    window: Option<WindowHandle<Launchpad>>,
    latest: Option<Input>,
}
impl Global for Owner {}
fn ensure_owner(cx: &mut App) {
    if cx.try_global::<Owner>().is_none() {
        cx.set_global(Owner::default());
    }
}
/// Toggle the one ordinary fallback using the Dock's existing actual catalog.
/// The predicate must capture the exact live parent session/epoch, not merely
/// native mode or an application ID.
pub fn open(
    catalog: Catalog,
    pins: Pins,
    pin_path: PathBuf,
    parent: &Window,
    authority: Rc<dyn Fn() -> bool>,
    cx: &mut App,
) {
    ensure_owner(cx);
    if !authority() {
        dismiss(cx);
        return;
    }
    if cx.global::<Owner>().pending.is_some()
        || cx
            .global::<Owner>()
            .window
            .is_some_and(|handle| handle.read(cx).is_ok())
    {
        dismiss(cx);
        return;
    }
    let input = Input {
        catalog,
        pins,
        pin_path,
        parent: parent.window_handle(),
        authority,
    };
    let completion_input = input.clone();
    let generation = {
        let owner = cx.global_mut::<Owner>();
        owner.generation = owner.generation.wrapping_add(1);
        owner.window = None;
        owner.latest = Some(input.clone());
        owner.generation
    };
    let display = parent.display(cx);
    let extent = display.as_ref().map(|d| d.bounds().size);
    let (width, height) = extent.map_or((800., 500.), |e| {
        (
            (f32::from(e.width) - 24.).clamp(1., 800.),
            (f32::from(e.height) - 24.).clamp(1., 500.),
        )
    });
    // Ordinary xdg-toplevel placement belongs to the WM, not the source
    // embedded shell's privileged workarea. No fake fullscreen.
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            display.as_ref().map(|d| d.id()),
            size(px(width), px(height)),
            cx,
        ))),
        kind: WindowKind::Normal,
        focus: true,
        display_id: display.map(|d| d.id()),
        titlebar: Some(TitlebarOptions {
            title: Some(tr("Applications").into()),
            ..Default::default()
        }),
        app_id: Some(APP_ID.to_owned()),
        ..Default::default()
    };
    let window_task = cx.open_window(options, move |window, cx| {
        let latest = cx
            .try_global::<Owner>()
            .filter(|o| o.generation == generation)
            .and_then(|o| o.latest.clone())
            .unwrap_or(input);
        cx.new(|cx| Launchpad::new(latest, generation, window, cx))
    });
    let pending = cx.spawn(async move |cx| {
        let result = window_task.await;
        cx.update(|cx| {
            if cx
                .try_global::<Owner>()
                .is_none_or(|o| o.generation != generation)
            {
                if let Ok(handle) = result {
                    let _ = handle.update(cx, |_, window, _| window.remove_window());
                }
                return;
            }
            {
                let owner = cx.global_mut::<Owner>();
                if let Some(task) = owner.pending.take() {
                    task.detach();
                }
                owner.latest = None;
            }
            if !completion_input.admitted(cx) {
                if let Ok(handle) = result {
                    let _ = handle.update(cx, |_, window, _| window.remove_window());
                }
                return;
            }
            match result {
                Ok(handle) => cx.global_mut::<Owner>().window = Some(handle),
                Err(e) => eprintln!("Cannot open application launcher: {e}"),
            }
        });
    });
    cx.global_mut::<Owner>().pending = Some(pending);
}
/// Refresh only from the already existing registry and file watcher.
pub fn sync(catalog: &Catalog, pins: &Pins, cx: &mut App) {
    let Some(owner) = cx.try_global::<Owner>() else {
        return;
    };
    let handle = owner.window;
    if owner
        .latest
        .as_ref()
        .is_some_and(|input| !input.admitted(cx))
        || handle.is_some_and(|handle| handle.read(cx).is_ok_and(|view| !view.allowed(cx)))
    {
        dismiss(cx);
        return;
    }
    if owner.pending.is_some()
        && let Some(input) = cx.global_mut::<Owner>().latest.as_mut()
    {
        input.catalog = catalog.clone();
        input.pins = pins.clone();
    }
    if let Some(handle) = handle
        && handle
            .update(cx, |view, _, cx| {
                view.refresh(catalog.clone(), pins.clone());
                cx.notify();
            })
            .is_err()
    {
        cx.global_mut::<Owner>().window = None;
    }
}
/// Withdraw the local fallback on native owner, secure/session/parent loss.
pub fn dismiss(cx: &mut App) {
    let Some(_) = cx.try_global::<Owner>() else {
        return;
    };
    let (pending, window) = {
        let owner = cx.global_mut::<Owner>();
        owner.generation = owner.generation.wrapping_add(1);
        owner.latest = None;
        (owner.pending.take(), owner.window.take())
    };
    // A native window may already have been created before result delivery.
    // Keep the waiter so its stale-generation branch closes any late handle.
    if let Some(task) = pending {
        task.detach();
    }
    if let Some(handle) = window {
        let _ = handle.update(cx, |_, window, _| window.remove_window());
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Category {
    id: &'static str,
    label: &'static str,
    drawing: &'static str,
}
const IN_DOCK: Category = Category {
    id: "InDock",
    label: "In Dock",
    drawing: r#"<path d="m12 3 2.7 5.5 6.1.9-4.4 4.3 1 6.1-5.4-2.9-5.4 2.9 1-6.1-4.4-4.3 6.1-.9z"/>"#,
};
const ALL: Category = Category {
    id: "All",
    label: "All applications",
    drawing: r#"<path d="M4 4h6v6H4zM14 4h6v6h-6zM4 14h6v6H4zM14 14h6v6h-6z"/>"#,
};
const GROUPS: &[Category] = &[
    Category {
        id: "AudioVideo",
        label: "Multimedia",
        drawing: r#"<path d="M9 17V6l10-2v11M9 8l10-2"/><ellipse cx="6.5" cy="17" rx="2.5" ry="2"/><ellipse cx="16.5" cy="15" rx="2.5" ry="2"/>"#,
    },
    Category {
        id: "Development",
        label: "Development",
        drawing: r#"<path d="m7.5 7-5 5 5 5m9-10 5 5-5 5m-3-13-3 16"/>"#,
    },
    Category {
        id: "Education",
        label: "Education",
        drawing: r#"<path d="m2 9 10-5 10 5-10 5zM6 11v5q6 5 12 0v-5m3-1v7"/>"#,
    },
    Category {
        id: "Game",
        label: "Games",
        drawing: r#"<path d="M8 7h8q3 0 4 4l1 5q1 5-3 3l-4-3h-4l-4 3q-4 2-3-3l1-5q1-4 4-4zM6 11.5h4m-2-2v4m7-2h.15m2.5 2h.15"/>"#,
    },
    Category {
        id: "Graphics",
        label: "Graphics",
        drawing: r#"<rect x="3" y="4" width="18" height="16" rx="2"/><path d="m4 18 6-7 4 4 2-2 4 4"/><circle cx="16" cy="9" r="1"/>"#,
    },
    Category {
        id: "Network",
        label: "Internet",
        drawing: r#"<circle cx="12" cy="12" r="9"/><ellipse cx="12" cy="12" rx="4" ry="9"/><path d="M3 12h18"/>"#,
    },
    Category {
        id: "Office",
        label: "Office",
        drawing: r#"<path d="M6 3h8l4 4v14H6zM14 3v5h4M9 12h6m-6 4h6"/>"#,
    },
    Category {
        id: "Science",
        label: "Science",
        drawing: r#"<path d="M9 3h6m-5 0v6L4.2 18q-1.3 3 1.5 3h12.6q2.8 0 1.5-3L14 9V3M7 15h10"/>"#,
    },
    Category {
        id: "HealthFitness",
        label: "Health and fitness",
        drawing: r#"<path d="M12 20 4 12q-4-5 0-8 4-3 8 2 4-5 8-2 4 3 0 8zM7 11h3l1-2 2 5 1-3h3"/>"#,
    },
    Category {
        id: "Settings",
        label: "Settings",
        drawing: r#"<path d="M4 7h5m5 0h6M4 17h9m5 0h2"/><circle cx="11.5" cy="7" r="2.5"/><circle cx="15.5" cy="17" r="2.5"/>"#,
    },
    Category {
        id: "System",
        label: "System",
        drawing: r#"<rect x="3" y="4" width="18" height="13" rx="2"/><path d="M8 21h8m-4-4v4m-7-10h4l2-3 2.5 6 2-3h3.5"/>"#,
    },
    Category {
        id: "Utility",
        label: "Utilities",
        drawing: r#"<path d="M20 4a5 5 0 0 1-6.4 6.6l-7.9 8q-2.6 2.5-4.1-.1-1-1.5.8-3.3l8.1-7.4A5 5 0 0 1 17 2.5l-3 3 2.7 2.1z"/>"#,
    },
    Category {
        id: "Other",
        label: "Other",
        drawing: r#"<rect x="3" y="5" width="18" height="14" rx="3"/><path d="M7.5 12h.2m4.2 0h.2m4.2 0h.2"/>"#,
    },
];
fn glyph_name(category: Category) -> String {
    format!("lawn-dock-launchpad-nav-{}", category.id)
}
fn register_glyphs() {
    static REGISTERED: Once = Once::new();
    REGISTERED.call_once(||for c in [IN_DOCK,ALL].into_iter().chain(GROUPS.iter().copied()){let svg=format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><g fill="none" stroke="black" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">{}</g></svg>"#,c.drawing);Icon::register_glyph(glyph_name(c),svg.into_bytes());});
}
fn real_group(app: &Application, group: &str) -> bool {
    app.categories.iter().any(|tag| {
        tag == group || (group == "AudioVideo" && matches!(tag.as_str(), "Audio" | "Video"))
    })
}
fn category_matches(app: &Application, category: Category) -> bool {
    if category.id == "Other" {
        !GROUPS
            .iter()
            .any(|g| g.id != "Other" && real_group(app, g.id))
    } else {
        real_group(app, category.id)
    }
}
fn categories(catalog: &Catalog) -> Vec<Category> {
    [IN_DOCK, ALL]
        .into_iter()
        .chain(GROUPS.iter().copied().filter(|g| {
            catalog
                .applications()
                .any(|(_, app)| category_matches(app, *g))
        }))
        .collect()
}
fn matches_query(id: &str, app: &Application, query: &str) -> bool {
    [
        app.name.as_str(),
        app.generic_name.as_str(),
        app.comment.as_str(),
        id,
    ]
    .into_iter()
    .any(|s| s.to_lowercase().contains(query))
}
fn filtered(catalog: &Catalog, pins: &Pins, category: Category, query: &str) -> Vec<String> {
    let q = query.trim().to_lowercase();
    if q.is_empty() && category == IN_DOCK {
        return pins
            .ids()
            .iter()
            .filter(|id| catalog.get(id).is_some())
            .cloned()
            .collect();
    }
    let mut entries = catalog
        .applications()
        .filter(|(id, app)| {
            if !q.is_empty() {
                matches_query(id, app, &q)
            } else {
                category == ALL || category_matches(app, category)
            }
        })
        .collect::<Vec<_>>();
    entries.sort_by(|(a_id, a), (b_id, b)| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then(a_id.cmp(b_id))
    });
    entries.into_iter().map(|(id, _)| id.to_owned()).collect()
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Metrics {
    left: i32,
    top: i32,
    cw: i32,
    header: i32,
    search_y: i32,
    search_h: i32,
    sidebar: i32,
    sidebar_h: i32,
    grid_x: i32,
    grid_y: i32,
    grid_w: i32,
    grid_h: i32,
    indicator_y: i32,
    indicator_h: i32,
    columns: i32,
    rows: i32,
    cell_w: i32,
    cell_h: i32,
    icon: i32,
    padding_v: i32,
}
impl Metrics {
    // Exact logical formulas in source launchpad_metrics.cpp.
    fn compute(w: i32, h: i32) -> Self {
        let w = w.max(1);
        let h = h.max(1);
        let left = 18.min(w / 16);
        let top = 14.min(h / 18);
        let cw = (w - 2 * left).max(0);
        let ch = (h - 2 * top).max(0);
        let header = 32.min(ch / 7);
        let search_h = 38.min(ch / 5);
        let search_y = top + ch - search_h;
        let sidebar = if cw >= 624 && ch >= 200 {
            (cw / 4).clamp(155, 190)
        } else {
            0
        };
        let inset = if sidebar > 0 { sidebar + 16 } else { 0 };
        let grid_x = left + inset;
        let grid_y = top + header;
        let grid_w = (cw - inset).max(0);
        let indicator_y = search_y - 24.min(ch / 9);
        let indicator_h = 20.min(ch / 12);
        let grid_h = (indicator_y - grid_y).max(0);
        let columns = (grid_w / 88).clamp(1, 6);
        let rows = (grid_h / 84).clamp(1, 4);
        let cell_w = (grid_w / columns).max(1);
        let cell_h = (grid_h / rows).max(1);
        let icon = 46.min(cell_w - 8).min(cell_h - 28).max(1);
        let padding_v = ((cell_h - icon - 5 - 32) / 2).max(0);
        Self {
            left,
            top,
            cw,
            header,
            search_y,
            search_h,
            sidebar,
            sidebar_h: (search_y - top - 12).max(0),
            grid_x,
            grid_y,
            grid_w,
            grid_h,
            indicator_y,
            indicator_h,
            columns,
            rows,
            cell_w,
            cell_h,
            icon,
            padding_v,
        }
    }
    fn per_page(self) -> usize {
        (self.columns * self.rows) as usize
    }
    fn page_count(self, total: usize) -> usize {
        total.div_ceil(self.per_page()).max(1)
    }
    fn cell(self, i: usize) -> (i32, i32) {
        (
            self.grid_x
                + (self.grid_w - self.cell_w * self.columns + 1) / 2
                + (i as i32 % self.columns) * self.cell_w,
            self.grid_y
                + (self.grid_h - self.cell_h * self.rows + 1) / 2
                + (i as i32 / self.columns) * self.cell_h,
        )
    }
}
#[derive(Clone)]
enum MenuAction {
    Open(String),
    Pin(String, bool),
    Category(Category),
}
#[derive(Clone)]
enum MenuTarget {
    App(String),
    Categories,
}
#[derive(Clone)]
struct ContextMenu {
    target: MenuTarget,
    position: Point<Pixels>,
}
struct Launchpad {
    input: Input,
    generation: u64,
    category: Category,
    query: String,
    page: usize,
    search: Entity<TextFieldView>,
    menu: Option<ContextMenu>,
    status: Option<String>,
    _field: Subscription,
    _release: Subscription,
}
impl Launchpad {
    fn new(input: Input, generation: u64, window: &mut Window, cx: &mut Context<Self>) -> Self {
        register_glyphs();
        let search = cx.new(|cx| {
            let mut field = SearchField::new(tr("Search all applications"));
            field.field.font_size = 12.;
            field.style.inset = 12.;
            field.style.gap = 6.;
            field.style.fill = Some(ColorRecipe::new(|provider| {
                provider.get(ColorId::Text).with_alpha(0.083)
            }));
            field.into_view(window, cx)
        });
        let field = cx.subscribe_in(
            &search,
            window,
            |view, field, event: &TextFieldEvent, window, cx| {
                if !view.allowed(cx) {
                    window.remove_window();
                    return;
                }
                match event {
                    TextFieldEvent::Changed => {
                        view.query = field.read(cx).field.text().to_owned();
                        view.page = 0;
                        view.menu = None;
                        cx.notify();
                    }
                    TextFieldEvent::Accepted => {
                        if let Some(id) = view.results().into_iter().next() {
                            view.launch_app(&id, window, cx);
                        }
                    }
                    _ => {}
                }
            },
        );
        let release = cx.on_release(move |_, cx| {
            if cx
                .try_global::<Owner>()
                .is_some_and(|o| o.generation == generation)
            {
                let owner = cx.global_mut::<Owner>();
                owner.window = None;
                owner.latest = None;
            }
        });
        Self {
            input,
            generation,
            category: ALL,
            query: String::new(),
            page: 0,
            search,
            menu: None,
            status: None,
            _field: field,
            _release: release,
        }
    }
    // Revalidate exact fallback generation, live parent and captured native
    // session predicate before every external action, even an already painted row.
    fn allowed(&self, cx: &App) -> bool {
        cx.try_global::<Owner>()
            .is_some_and(|o| o.generation == self.generation)
            && self.input.admitted(cx)
    }
    fn refresh(&mut self, catalog: Catalog, pins: Pins) {
        self.input.catalog = catalog;
        self.input.pins = pins;
        self.menu = None;
        if !categories(&self.input.catalog).contains(&self.category) {
            self.category = ALL;
            self.page = 0;
        }
    }
    fn results(&self) -> Vec<String> {
        filtered(
            &self.input.catalog,
            &self.input.pins,
            self.category,
            &self.query,
        )
    }
    fn select(&mut self, category: Category, window: &mut Window, cx: &mut Context<Self>) {
        if !self.allowed(cx) {
            window.remove_window();
            return;
        }
        if !categories(&self.input.catalog).contains(&category) {
            return;
        }
        self.category = category;
        self.query.clear();
        self.page = 0;
        self.menu = None;
        self.search
            .update(cx, |field, cx| field.set_text("", window, cx));
        cx.notify();
    }
    fn launch_app(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !self.allowed(cx) {
            window.remove_window();
            return;
        }
        let Some(app) = self.input.catalog.get(id) else {
            self.status = Some(tr("Application no longer installed"));
            cx.notify();
            return;
        };
        self.menu = None;
        match launch(app) {
            Ok(mut child) => {
                std::thread::spawn(move || match child.wait() {
                    Ok(status) if status.success() => {}
                    Ok(status) => eprintln!("Application launch request exited: {status}"),
                    Err(error) => eprintln!("Cannot reap application launcher: {error}"),
                });
                window.remove_window();
            }
            Err(error) => {
                self.status = Some(format!("{}: {error}", tr("Cannot request launch")));
                cx.notify();
            }
        }
    }
    fn pin(&mut self, id: &str, pin: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.allowed(cx) {
            window.remove_window();
            return;
        }
        self.menu = None;
        if self.input.catalog.get(id).is_none() {
            self.status = Some(tr("Application no longer installed"));
            cx.notify();
            return;
        }
        match Pins::edit(&self.input.pin_path, |pins| {
            if pin {
                pins.pin(id);
            } else {
                pins.unpin(id);
            }
        }) {
            Ok(pins) => {
                self.input.pins = pins;
                self.status = None;
            }
            Err(error) => self.status = Some(format!("{}: {error}", tr("Cannot save pins"))),
        }
        cx.notify();
    }
    fn category_row(
        &self,
        category: Category,
        height: i32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::current(cx).clone();
        let selected = if self.query.trim().is_empty() {
            self.category == category
        } else {
            category == ALL
        };
        let mut icon = Icon::new(glyph_name(category), 20.);
        if selected {
            let text = theme.text;
            let accent = theme.highlight;
            let mix = |a: u8, b: u8| ((u16::from(a) * 3 + u16::from(b) * 2) / 5) as u8;
            icon.set_color(Some(
                Color {
                    r: mix(text.r, accent.r),
                    g: mix(text.g, accent.g),
                    b: mix(text.b, accent.b),
                    a: 255,
                }
                .into(),
            ));
        }
        let mut label = Label::new(tr(category.label));
        label.set_font_size(13.);
        label.set_weight(if selected { 600 } else { 400 });
        label.set_vertically_centered(true);
        let mut row = div()
            .id(format!("launchpad-category-{}", category.id))
            .role(Role::Button)
            .aria_selected(selected)
            .relative()
            .h(px(height as f32))
            .w_full()
            .flex_none()
            .flex()
            .items_center()
            .rounded(px(7.))
            .cursor_pointer()
            .hover(move |s| s.bg(Rgba::from(theme.highlight.with_alpha(0.11))))
            .child(
                div()
                    .absolute()
                    .left(px(10.))
                    .top(px((height - 20) as f32 / 2.))
                    .child(icon.element(cx)),
            )
            .child(
                div()
                    .absolute()
                    .left(px(39.))
                    .right(px(7.))
                    .top_0()
                    .h_full()
                    .child(label.element(window, cx).size_full()),
            )
            .on_click(cx.listener(move |view, _, window, cx| view.select(category, window, cx)));
        if selected {
            row = row.bg(Rgba::from(theme.highlight.with_alpha(0.20))).child(
                div()
                    .absolute()
                    .left(px(2.))
                    .top(px((height - 14) as f32 / 2.))
                    .w(px(3.))
                    .h(px(14.))
                    .rounded(px(1.5))
                    .bg(Rgba::from(theme.highlight)),
            );
        }
        row.into_any_element()
    }
    fn cell(
        &self,
        id: String,
        app: &Application,
        m: Metrics,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (x, y) = m.cell(index);
        let icon_size = m.icon as f32;
        let scale = window.scale_factor();
        let theme = Theme::current(cx).clone();
        let primary = theme_icon_resolution(&theme.icon_theme, &app.icon, m.icon, f64::from(scale));
        let fallback = theme_icon_resolution(
            &theme.icon_theme,
            "application-x-executable",
            m.icon,
            f64::from(scale),
        );
        let icon = match icon_loader::provider_source(
            primary,
            fallback,
            (icon_size * scale).round().max(1.) as u32,
        ) {
            Some(source) => gpui::img(source).size(px(icon_size)).into_any_element(),
            None => div().size(px(icon_size)).into_any_element(),
        };
        let mut text = Label::new(app.name.clone());
        text.set_font_size(12.);
        text.set_fixed_line_height(16.);
        text.set_wrap(true);
        text.set_maximum_line_count(2);
        text.set_text_alignment(TextAlignment::Center);
        let menu_id = id.clone();
        let launch_id = id.clone();
        div()
            .id(format!("launchpad-app-{id}"))
            .role(Role::Button)
            .aria_label(app.name.clone())
            .absolute()
            .left(px(x as f32 + 2.))
            .top(px(y as f32))
            .w(px((m.cell_w - 4).max(1) as f32))
            .h(px(m.cell_h as f32))
            .rounded(px((m.icon as f32 * 0.2).round()))
            .cursor_pointer()
            .hover(move |s| s.bg(Rgba::from(theme.text.with_alpha(0.10))))
            .flex()
            .flex_col()
            .items_center()
            .pt(px(m.padding_v as f32))
            .gap(px(5.))
            .child(icon)
            .child(
                text.element(window, cx)
                    .w(px((m.cell_w - 9).max(1) as f32))
                    .h(px(32.))
                    .overflow_hidden(),
            )
            .on_click(
                cx.listener(move |view, _, window, cx| view.launch_app(&launch_id, window, cx)),
            )
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(move |view, e: &gpui::MouseUpEvent, window, cx| {
                    cx.stop_propagation();
                    if !view.allowed(cx) {
                        window.remove_window();
                        return;
                    }
                    view.menu = Some(ContextMenu {
                        target: MenuTarget::App(menu_id.clone()),
                        position: e.position,
                    });
                    cx.notify();
                }),
            )
            .into_any_element()
    }
    fn context_rows(&self, target: &MenuTarget) -> Vec<MenuRow<MenuAction>> {
        match target {
            MenuTarget::App(id) if self.input.catalog.get(id).is_some() => {
                let pinned = self.input.pins.ids().contains(id);
                vec![
                    MenuRow::item(
                        format!("open-{id}"),
                        tr("Open"),
                        MenuAction::Open(id.clone()),
                    ),
                    MenuRow::item(
                        format!("pin-{id}-{}", !pinned),
                        tr(if pinned {
                            "Remove from Dock"
                        } else {
                            "Send to Dock"
                        }),
                        MenuAction::Pin(id.clone(), !pinned),
                    ),
                ]
            }
            MenuTarget::Categories => categories(&self.input.catalog)
                .into_iter()
                .map(|category| {
                    let mut row = MenuRow::item(
                        category.id,
                        tr(category.label),
                        MenuAction::Category(category),
                    );
                    row.checked = self.category == category;
                    row
                })
                .collect(),
            _ => vec![],
        }
    }
}
fn label(text: impl Into<String>, font: f64, weight: i32, window: &Window, cx: &App) -> gpui::Div {
    let mut label = Label::new(text);
    label.set_font_size(font);
    label.set_weight(weight);
    label.set_vertically_centered(true);
    label.element(window, cx)
}
/// Preserve the fallback's measured point and original asymmetric margins.
/// Unlike a generic Positioner, do not add client-decoration insets or round
/// fractional logical input coordinates.
fn context_menu_origin(
    position: Point<Pixels>,
    viewport: gpui::Size<Pixels>,
    extent: gpui::Size<Pixels>,
) -> Point<Pixels> {
    gpui::point(
        position
            .x
            .min(viewport.width - extent.width - px(7.))
            .max(px(6.)),
        position
            .y
            .min(viewport.height - extent.height - px(7.))
            .max(px(6.)),
    )
}

impl Render for Launchpad {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.allowed(cx) {
            self.menu = None;
            window.remove_window();
            return div().id("lawn-launchpad-revoked").size_full();
        }
        let viewport = window.viewport_size();
        let m = Metrics::compute(
            f32::from(viewport.width).round() as i32,
            f32::from(viewport.height).round() as i32,
        );
        let theme = Theme::current(cx).clone();
        let results = self.results();
        let page_count = m.page_count(results.len());
        self.page = self.page.min(page_count - 1);
        let mut root = div()
            .id("lawn-launchpad-fallback")
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(Rgba::from(theme.second_background))
            .rounded(px(18.))
            .on_key_down(cx.listener(|view, e: &gpui::KeyDownEvent, window, cx| {
                if e.keystroke.key == "escape" {
                    cx.stop_propagation();
                    if view.menu.take().is_some() {
                        cx.notify();
                    } else {
                        window.remove_window();
                    }
                }
            }));
        let searching = !self.query.trim().is_empty();
        let title = if searching {
            tr("Search results")
        } else if self.category == ALL {
            tr("My apps")
        } else {
            tr(self.category.label)
        };
        if m.sidebar > 0 {
            root = root.child(
                div()
                    .absolute()
                    .left(px(m.left as f32))
                    .top(px(m.top as f32))
                    .w(px(m.sidebar as f32))
                    .h(px(m.sidebar_h as f32))
                    .flex()
                    .flex_col()
                    .child(self.category_row(IN_DOCK, 35, window, cx))
                    .child(div().h(px(13.)).flex_none())
                    .child(
                        label(tr("Categories"), 15., 600, window, cx)
                            .h(px(m.header as f32))
                            .pl(px(4.))
                            .flex_none(),
                    )
                    .child(
                        div()
                            .id("launchpad-categories")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .children(
                                categories(&self.input.catalog)
                                    .into_iter()
                                    .filter(|c| *c != IN_DOCK)
                                    .map(|c| self.category_row(c, 34, window, cx)),
                            ),
                    ),
            );
            root = root.child(
                label(title, 15., 600, window, cx)
                    .absolute()
                    .left(px(m.grid_x as f32))
                    .top(px(m.top as f32))
                    .w(px(m.grid_w as f32))
                    .h(px(m.header as f32)),
            );
        } else {
            let category = if searching { ALL } else { self.category };
            let width = 190.min(m.grid_w);
            let mut icon = Icon::new(glyph_name(category), 18.);
            icon.set_color(Some(theme.text.into()));
            root = root.child(
                div()
                    .id("launchpad-compact-category")
                    .absolute()
                    .left(px(m.grid_x as f32))
                    .top(px(m.top as f32))
                    .w(px(width as f32))
                    .h(px(m.header as f32))
                    .rounded(px(7.))
                    .bg(Rgba::from(theme.text.with_alpha(0.07)))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .px(px(7.))
                    .child(icon.element(cx))
                    .child(label(tr(category.label), 13., 400, window, cx).flex_1())
                    .child(Icon::new("chevron-down", 12.).element(cx))
                    .cursor_pointer()
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(move |view, e: &gpui::MouseUpEvent, window, cx| {
                            cx.stop_propagation();
                            if !view.allowed(cx) {
                                window.remove_window();
                                return;
                            }
                            view.menu = Some(ContextMenu {
                                target: MenuTarget::Categories,
                                position: e.position,
                            });
                            cx.notify();
                        }),
                    ),
            );
        }
        if results.is_empty() {
            let message = if searching {
                tr("Not found")
            } else if self.category == IN_DOCK {
                tr("No pinned applications")
            } else {
                tr("No applications")
            };
            let mut empty = Label::new(message);
            empty.set_font_size(16.);
            empty.set_text_alignment(TextAlignment::Center);
            empty.set_vertically_centered(true);
            root = root.child(
                empty
                    .element(window, cx)
                    .absolute()
                    .left(px(m.grid_x as f32))
                    .top(px(m.grid_y as f32))
                    .w(px(m.grid_w as f32))
                    .h(px(m.grid_h as f32)),
            );
        } else {
            for (i, id) in results
                .into_iter()
                .skip(self.page * m.per_page())
                .take(m.per_page())
                .enumerate()
            {
                if let Some(app) = self.input.catalog.get(&id) {
                    root = root.child(self.cell(id, app, m, i, window, cx));
                }
            }
        }
        if page_count > 1 {
            let mut row = div()
                .absolute()
                .left(px(m.grid_x as f32))
                .top(px(m.indicator_y as f32))
                .w(px(m.grid_w as f32))
                .h(px(m.indicator_h as f32))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(9.));
            let first = self
                .page
                .saturating_sub(4)
                .min(page_count.saturating_sub(9));
            if self.page > 0 {
                row = row.child(
                    div()
                        .id("launchpad-prev")
                        .cursor_pointer()
                        .child(Icon::new("angle-left", 15.).element(cx))
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.page = view.page.saturating_sub(1);
                            view.menu = None;
                            cx.notify();
                        })),
                );
            }
            for page in first..(first + 9).min(page_count) {
                row = row.child(
                    div()
                        .id(("launchpad-page", page))
                        .role(Role::Button)
                        .aria_label(format!("{} {}", tr("Page"), page + 1))
                        .aria_selected(page == self.page)
                        .cursor_pointer()
                        .w(px(12.))
                        .h(px(16.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(div().size(px(7.)).rounded(px(3.5)).bg(
                            Rgba::from(theme.text.with_alpha(if page == self.page {
                                0.85
                            } else {
                                0.28
                            })),
                        ))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.page = page;
                            view.menu = None;
                            cx.notify();
                        })),
                );
            }
            if self.page + 1 < page_count {
                row = row.child(
                    div()
                        .id("launchpad-next")
                        .cursor_pointer()
                        .child(Icon::new("angle-right", 15.).element(cx))
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.page = view.page.saturating_add(1);
                            view.menu = None;
                            cx.notify();
                        })),
                );
            }
            root = root.child(row);
        }
        // Pinned Toolkit SearchFieldView has a fixed real 200x35 drawable:
        // center it, don't paint a non-interactive larger simulated pill.
        root = root.child(
            div()
                .absolute()
                .left(px(m.left as f32))
                .top(px(m.search_y as f32))
                .w(px(m.cw as f32))
                .h(px(m.search_h as f32))
                .flex()
                .items_center()
                .justify_center()
                .child(self.search.clone()),
        );
        if let Some(status) = &self.status {
            root = root.child(
                div()
                    .absolute()
                    .left(px(m.grid_x as f32))
                    .right(px(m.left as f32))
                    .top(px(m.top as f32 + 25.))
                    .rounded(px(7.))
                    .bg(Rgba::from(theme.second_background))
                    .px(px(8.))
                    .py(px(4.))
                    .child(status.clone()),
            );
        }
        if let Some(menu) = self.menu.clone() {
            let rows = self.context_rows(&menu.target);
            if !rows.is_empty() {
                let s = menu_size_for(&rows, Edge::None, window, cx);
                let origin = context_menu_origin(menu.position, viewport, s);
                let content = div()
                    .absolute()
                    .left(origin.x)
                    .top(origin.y)
                    .child(render_menu(
                        &rows,
                        Edge::None,
                        0.,
                        window,
                        cx,
                        |view, action, window, cx| match action {
                            MenuAction::Open(id) => view.launch_app(&id, window, cx),
                            MenuAction::Pin(id, pin) => view.pin(&id, pin, window, cx),
                            MenuAction::Category(category) => view.select(category, window, cx),
                        },
                    ));
                root = root
                    .child(
                        div()
                            .id("launchpad-menu-dismiss")
                            .absolute()
                            .size_full()
                            .occlude()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|view, _, _, cx| {
                                    view.menu = None;
                                    cx.stop_propagation();
                                    cx.notify();
                                }),
                            ),
                    )
                    // Ordinary fallback only. The already measured rectangle
                    // stays in this window; Toolkit shares deferred layer order
                    // without moving it or claiming focus/native popup authority.
                    .child(deferred_exact_popup(content, cx));
            }
        }
        root
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn context_menu_origin_keeps_original_asymmetric_margins_and_fractional_point() {
        let viewport = size(px(512.), px(420.));
        let extent = size(px(168.), px(88.));
        let point = gpui::point(px(80.25), px(90.75));
        assert_eq!(context_menu_origin(point, viewport, extent), point);
        assert_eq!(
            context_menu_origin(gpui::point(px(0.), px(0.)), viewport, extent),
            gpui::point(px(6.), px(6.)),
        );
        assert_eq!(
            context_menu_origin(gpui::point(px(511.), px(419.)), viewport, extent),
            gpui::point(px(337.), px(325.)),
        );
    }

    #[test]
    fn source_800x500_grid_and_compact_metrics() {
        let m = Metrics::compute(800, 500);
        assert_eq!((m.left, m.top, m.cw, m.sidebar), (18, 14, 764, 190));
        assert_eq!(
            (m.grid_x, m.grid_y, m.grid_w, m.grid_h),
            (224, 46, 558, 378)
        );
        assert_eq!((m.columns, m.rows, m.per_page(), m.icon), (6, 4, 24, 46));
        assert_eq!(m.page_count(25), 2);
        assert_eq!(m.cell(23).0, m.cell(0).0 + 5 * m.cell_w);
        let tiny = Metrics::compute(500, 340);
        assert_eq!(tiny.sidebar, 0);
        assert!(tiny.per_page() > 0);
    }
    #[test]
    fn actual_xdg_grouping_and_global_search() {
        let app = Application {
            name: "Example Music".into(),
            generic_name: "Player".into(),
            comment: "Audio tool".into(),
            categories: vec!["Audio".into(), "Vendor".into()],
            ..Default::default()
        };
        assert!(category_matches(&app, GROUPS[0]));
        assert!(!category_matches(&app, *GROUPS.last().unwrap()));
        let unknown = Application {
            categories: vec!["Vendor".into()],
            ..Default::default()
        };
        assert!(category_matches(&unknown, *GROUPS.last().unwrap()));
        assert!(matches_query("example.desktop", &app, "music"));
        assert!(matches_query("example.desktop", &app, "player"));
        assert!(!matches_query("example.desktop", &app, "unrelated"));
        let empty = Catalog::default();
        assert_eq!(categories(&empty), vec![IN_DOCK, ALL]);
        assert!(filtered(&empty, &Pins::default(), IN_DOCK, "").is_empty());
    }
}

#[cfg(all(test, feature = "popup-test-support"))]
mod popup_host_tests;
