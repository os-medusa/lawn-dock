// SPDX-License-Identifier: MIT
use super::*;
use gpui::{FocusHandle, TestApp, canvas, point};
use std::{cell::Cell, path::PathBuf};

fn p(x: f32, y: f32) -> Point<Pixels> {
    point(px(x), px(y))
}
fn frame(width: f32, height: f32) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            p(0., 0.),
            size(px(width), px(height)),
        ))),
        ..Default::default()
    }
}

// Exercise the real Dock menu renderer and the same clamped absolute
// wrapper used by the ordinary fallback, with/without Toolkit's exact
// deferred layer. This is GPUI's actual layout and input dispatch, not a
// claim about Wayland serials, native menus or native focus ownership.
struct Harness {
    deferred: bool,
    open: bool,
    position: Point<Pixels>,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    focus: FocusHandle,
    pressed: Option<u8>,
    released: Vec<u8>,
    outside: usize,
    through: usize,
}
impl Harness {
    fn new(cx: &mut Context<Self>) -> Self {
        Self {
            deferred: false,
            open: true,
            position: p(80.25, 90.75),
            bounds: Rc::new(Cell::new(Bounds::default())),
            focus: cx.focus_handle(),
            pressed: None,
            released: Vec::new(),
            outside: 0,
            through: 0,
        }
    }
    fn rows() -> [MenuRow<u8>; 3] {
        let mut disabled = MenuRow::item("disabled", "Disabled", 2);
        disabled.enabled = false;
        [
            MenuRow::item("one", "Open", 1),
            disabled,
            MenuRow::item("three", "Remove from Dock", 3),
        ]
    }
}
impl Render for Harness {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div()
            .relative()
            .size_full()
            .overflow_hidden()
            .rounded(px(18.))
            .track_focus(&self.focus)
            .child(
                div()
                    .absolute()
                    .size_full()
                    .on_mouse_down(MouseButton::Left, cx.listener(|s, _, _, _| s.through += 1)),
            );
        if !self.open {
            return root;
        }
        let rows = Self::rows();
        let extent = menu_size_for(&rows, Edge::None, w, cx);
        let origin = context_menu_origin(self.position, w.viewport_size(), extent);
        let measured = self.bounds.clone();
        // Real prepaint bounds of the identical old/new wrapper.
        let content = div()
            .absolute()
            .left(origin.x)
            .top(origin.y)
            .child(
                canvas(move |bounds, _, _| measured.set(bounds), |_, _, _, _| {})
                    .absolute()
                    .size_full(),
            )
            .child(crate::dock_menu::render_menu_guarded(
                &rows,
                Edge::None,
                0.,
                w,
                cx,
                |s, action, _, _| s.pressed = Some(action),
                |s, action, _, cx| {
                    if s.pressed.take() == Some(action) {
                        s.released.push(action);
                        s.open = false;
                        cx.notify();
                    }
                },
            ));
        let content = if self.deferred {
            deferred_exact_popup(content, cx)
        } else {
            content.into_any_element()
        };
        root.child(
            div()
                .id("harness-dismiss")
                .absolute()
                .size_full()
                .occlude()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|s, _, _, cx| {
                        s.open = false;
                        s.pressed = None;
                        s.outside += 1;
                        cx.stop_propagation();
                        cx.notify();
                    }),
                ),
        )
        .child(content)
    }
}

fn row_centre(bounds: Bounds<Pixels>, row: usize) -> Point<Pixels> {
    let margin = lawn_toolkit::ui::menu::CONTENT_MARGIN;
    let height = lawn_toolkit::ui::menu::ROW_HEIGHT;
    point(
        bounds.origin.x + px(margin + 20.),
        bounds.origin.y + px(margin + (row as f32 + 0.5) * height),
    )
}

#[test]
fn ordinary_exact_host_matches_inline_geometry_and_actual_clicks_at_three_scales() {
    let mut app = TestApp::new();
    app.update(lawn_toolkit::ui::init);
    let mut w = app.open_window_with_options(frame(512., 420.), |_, cx| Harness::new(cx));
    for scale in [1., 1.5, 2.] {
        w.simulate_scale_factor_change(scale);
        for position in [p(80.25, 90.75), p(0., 0.), p(510.5, 418.75)] {
            let mut inline = None;
            for deferred in [false, true] {
                w.update(|s, win, cx| {
                    s.open = true;
                    s.deferred = deferred;
                    s.position = position;
                    s.released.clear();
                    s.pressed = None;
                    s.focus.focus(win, cx);
                    cx.notify();
                });
                w.draw();
                let bounds = w.read(|s, _| s.bounds.get());
                assert!(bounds.size.width > px(0.) && bounds.size.height > px(0.));
                if deferred {
                    assert_eq!(inline, Some(bounds), "scale {scale}, point {position:?}");
                } else {
                    inline = Some(bounds);
                }
                let viewport = w.update(|_, win, _| win.viewport_size());
                assert!(bounds.origin.x >= px(0.) && bounds.origin.y >= px(0.));
                assert!(bounds.right() <= viewport.width && bounds.bottom() <= viewport.height);
                w.simulate_click(row_centre(bounds, 1), MouseButton::Left);
                assert!(w.read(|s, _| s.open && s.released.is_empty()));
                w.simulate_mouse_down(row_centre(bounds, 0), MouseButton::Left);
                assert_eq!(w.read(|s, _| s.pressed), Some(1));
                w.simulate_mouse_up(p(2., 2.), MouseButton::Left);
                assert!(w.read(|s, _| s.open && s.released.is_empty()));
                w.simulate_click(row_centre(bounds, 2), MouseButton::Left);
                assert_eq!(w.read(|s, _| s.released.clone()), vec![3]);
                assert!(!w.read(|s, _| s.open));
                assert_eq!(w.read(|s, _| s.through), 0);
                assert!(w.update(|s, win, _| s.focus.is_focused(win)));
            }
        }
    }
}

#[test]
fn ordinary_exact_host_remeasures_live_resize_while_menu_is_open() {
    let mut app = TestApp::new();
    app.update(lawn_toolkit::ui::init);
    let mut w = app.open_window_with_options(frame(512., 420.), |_, cx| {
        let mut s = Harness::new(cx);
        s.deferred = true;
        s.position = p(510.5, 418.75);
        s
    });
    w.simulate_scale_factor_change(1.5);
    w.draw();
    let before = w.read(|s, _| s.bounds.get());
    w.simulate_resize(size(px(390.), px(280.)));
    w.draw();
    let after = w.read(|s, _| s.bounds.get());
    let viewport = w.update(|_, win, _| win.viewport_size());
    assert_ne!(before.origin, after.origin);
    assert!(after.origin.x >= px(0.) && after.origin.y >= px(0.));
    assert!(after.right() <= viewport.width && after.bottom() <= viewport.height);
    assert!(w.read(|s, _| s.open));
    w.simulate_click(row_centre(after, 0), MouseButton::Left);
    assert_eq!(w.read(|s, _| s.released.clone()), vec![1]);
    assert!(!w.read(|s, _| s.open));
}

#[test]
fn ordinary_exact_host_dismisses_without_click_through_or_idle_frame_request() {
    let mut app = TestApp::new();
    app.update(lawn_toolkit::ui::init);
    let mut w = app.open_window_with_options(frame(512., 420.), |_, cx| {
        let mut s = Harness::new(cx);
        s.deferred = true;
        s
    });
    w.draw();
    w.update(|s, win, cx| s.focus.focus(win, cx));
    w.draw();
    // A closed/steady popup does not ask for repeated animation frames.
    // Drain any initial focus/first-frame work, then inspect fresh draws.
    for _ in 0..3 {
        w.update(|_, win, cx| {
            win.simulate_next_frame(cx);
        });
        w.draw();
    }
    assert_eq!(w.update(|_, win, cx| win.simulate_next_frame(cx)), 0);
    w.simulate_click(p(5., 5.), MouseButton::Left);
    assert!(!w.read(|s, _| s.open));
    assert_eq!(w.read(|s, _| (s.outside, s.through)), (1, 0));
    assert!(w.read(|s, _| s.released.is_empty()));
    w.draw();
    assert_eq!(w.update(|_, win, cx| win.simulate_next_frame(cx)), 0);
    w.update(|s, _, cx| {
        s.open = true;
        cx.notify();
    });
    w.draw();
    assert!(w.read(|s, _| s.open));
}

struct Parent {
    // Match NativeDock's actual owner lifecycle (native_dock.rs:322).
    // A manually created bare parent would not notify a cached child root.
    _release: Subscription,
}
impl Parent {
    fn new(cx: &mut Context<Self>) -> Self {
        Self {
            _release: cx.on_release(|_, cx| dismiss(cx)),
        }
    }
}
impl Render for Parent {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full()
    }
}

#[test]
fn real_fallback_category_popup_closes_and_search_update_is_not_reentrant() {
    let mut app = TestApp::new();
    app.update(|cx| {
        lawn_toolkit::ui::init(cx);
        ensure_owner(cx);
        cx.global_mut::<Owner>().generation = 1;
    });
    let parent = app.open_window_with_options(frame(500., 340.), |_, cx| Parent::new(cx));
    let input = Input {
        catalog: Catalog::default(),
        pins: Pins::default(),
        pin_path: PathBuf::new(), // category-only fixture, no pin operations
        parent: parent.handle().into(),
        authority: Rc::new(|| true),
    };
    let mut w = app.open_window_with_options(frame(500., 340.), |window, cx| {
        Launchpad::new(input, 1, window, cx)
    });
    // open() normally records its completed window handle. Install that
    // same owner association in this deterministic TestApp fixture.
    app.update(|cx| cx.global_mut::<Owner>().window = Some(w.handle()));
    w.update(|s, win, cx| {
        s.search
            .update(cx, |search, cx| search.set_text("query", win, cx));
    });
    w.draw();
    assert_eq!(w.read(|s, _| s.query.clone()), "query");
    let metric = Metrics::compute(500, 340);
    let pick = p(metric.grid_x as f32 + 8., metric.top as f32 + 10.);
    let search = p(250., (metric.search_y + metric.search_h / 2) as f32);
    // The actual retained Toolkit editing menu is a separate, higher
    // deferred layer. Verify its real dismissal and reopening first.
    w.simulate_click(search, MouseButton::Right);
    w.draw();
    assert!(w.read(|s, cx| s.search.read(cx).context_menu().is_some()));
    w.simulate_keystroke("escape");
    w.draw();
    assert!(w.read(|s, cx| s.search.read(cx).context_menu().is_none()));
    assert_eq!(w.read(|s, _| s.query.clone()), "query");
    w.simulate_click(search, MouseButton::Right);
    w.draw();
    let select_all = w.read(|s, cx| {
        use lawn_toolkit::ui::menu::{CONTENT_MARGIN, ROW_HEIGHT, SEPARATOR_HEIGHT};
        let field = s.search.read(cx);
        let menu = field.context_menu().unwrap().read(cx);
        let bounds = menu.surface_bounds().unwrap();
        let body = menu.surface_shape(cx).unwrap().body_rect();
        // Select All is the last visible item in this retained editing menu.
        let index = menu
            .items()
            .iter()
            .rposition(|item| item.visible && !item.separator)
            .unwrap();
        assert!(menu.items()[index].enabled);
        let preceding: f32 = menu.items()[..index]
            .iter()
            .filter(|item| item.visible)
            .map(|item| {
                if item.separator {
                    SEPARATOR_HEIGHT
                } else {
                    ROW_HEIGHT
                }
            })
            .sum();
        point(
            bounds.origin.x + px(body.x as f32 + CONTENT_MARGIN + 20.),
            bounds.origin.y + px(body.y as f32 + CONTENT_MARGIN + preceding + ROW_HEIGHT / 2.),
        )
    });
    // Force coexistence of the two *real* retained menus at an overlapping
    // point, even if ordinary user input normally closes the first. The
    // Toolkit editing menu was deferred above the old inline fallback and
    // must stay above the new exact-position common layer.
    w.update(|s, _, cx| {
        s.menu = Some(ContextMenu {
            target: MenuTarget::Categories,
            position: select_all - p(26., 20.),
        });
        cx.notify();
    });
    w.draw();
    assert!(w.update(|s, win, cx| {
        let menu = s.menu.as_ref().unwrap();
        let extent = menu_size_for(&s.context_rows(&menu.target), Edge::None, win, cx);
        let origin = context_menu_origin(menu.position, win.viewport_size(), extent);
        Bounds::new(origin, extent).contains(&select_all)
    }));
    w.simulate_mouse_move(select_all);
    w.draw();
    w.simulate_click(select_all, MouseButton::Left);
    w.draw();
    assert_eq!(
        w.read(|s, cx| {
            let field = s.search.read(cx);
            (
                field.context_menu().is_none(),
                field.field.selected_text().to_owned(),
            )
        }),
        (true, "query".to_owned()),
        "higher retained editing Menu must receive the overlap click"
    );
    assert_eq!(w.read(|s, _| s.query.clone()), "query");
    assert!(w.read(|s, _| s.category == ALL));
    // Dismiss the custom layer, then exercise its actual trigger/row dispatch.
    w.simulate_click(p(2., 2.), MouseButton::Left);
    w.draw();
    w.simulate_click(pick, MouseButton::Left);
    w.draw();
    assert!(w.read(|s, _| s.menu.is_some()));
    let position = w.update(|s, win, cx| {
        let menu = s.menu.as_ref().unwrap();
        let rows = s.context_rows(&menu.target);
        let extent = menu_size_for(&rows, Edge::None, win, cx);
        let origin = context_menu_origin(menu.position, win.viewport_size(), extent);
        row_centre(Bounds::new(origin, extent), 0)
    });
    // This goes through actual GPUI row dispatch -> parent select() ->
    // TextFieldView update -> Changed subscription to the same parent.
    w.simulate_click(position, MouseButton::Left);
    w.draw();
    assert!(w.read(|s, _| s.menu.is_none()));
    assert!(w.read(|s, _| s.category == IN_DOCK));
    assert!(w.read(|s, _| s.query.is_empty()));

    // Actual parent window destruction revokes the ordinary fallback,
    // including an open custom menu.
    w.simulate_click(pick, MouseButton::Left);
    w.draw();
    assert!(w.read(|s, _| s.menu.is_some()));
    let parent_id = parent.handle().window_id();
    let child_id = w.handle().window_id();
    let mut parent = parent;
    parent.update(|_, win, _| win.remove_window());
    assert!(!app.read(|cx| cx.windows().iter().any(|win| win.window_id() == parent_id)));
    app.run_until_parked();
    assert!(!app.read(|cx| cx.windows().iter().any(|win| win.window_id() == child_id)));
}
