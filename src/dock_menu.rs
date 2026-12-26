// SPDX-License-Identifier: MIT
//! Same-layer Dock context menu. Source geometry and row order contract:
//! Cutefish compositor b9331feaf41b332672d4f0d4302056552a5a8323,
//! src/shell/dock/dock_window_interaction.cpp (Copyright 2026 Reion Wong,
//! BSD-3-Clause). The original menu primitives are reused from the pinned
//! Lawn Toolkit (BSD-3-Clause), not reimplemented as a second popup window.
//!
//! The Dock compositor capability requires a real pointer press on its
//! current mapped layer. This helper only dispatches a matched real left-button
//! press and release in that same layer; the owning Dock view must revalidate the
//! task identity/generation and take the actual native input serial. It
//! deliberately cannot launch, close, minimize or restore any object alone.
use gpui::{
    AnyElement, App, Context, InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels,
    Rgba, Role, SharedString, Size, StatefulInteractiveElement, Styled, Window, canvas, div, px,
    size,
};
use lawn_toolkit::ui::{
    bubble_shape::{BubbleShape, Edge},
    color_id::ColorId,
    color_provider::ColorProvider,
    geometry::{Color, PointF},
    icon::{Icon, theme_icon},
    label::Label,
    menu::{CONTENT_MARGIN, ROW_HEIGHT, SEPARATOR_HEIGHT},
    theme::Theme,
};
use std::rc::Rc;
const MIN_ROW_WIDTH: f32 = 158.;
const ROW_PADDING: f32 = 8.;
const CHECK_WIDTH: f32 = 19.;
const LABEL_PADDING: f32 = 4.;
const ICON_WIDTH: f32 = 22.;
const ICON_GAP: f32 = 10.;
const ARROW_WIDTH: f64 = 14.;
const ARROW_LENGTH: f64 = 8.;
/// The actual current row owned by the Dock view. Window title rows use
/// maximum_width=Some(320.) from the original menu. Missing actions are
/// always disabled, independently of the cosmetic `enabled` field.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuRow<A> {
    pub key: String,
    pub label: String,
    pub enabled: bool,
    pub checked: bool,
    pub separator: bool,
    pub icon: Option<String>,
    pub action: Option<A>,
    pub maximum_width: Option<f32>,
}
impl<A> MenuRow<A> {
    pub fn item(key: impl Into<String>, label: impl Into<String>, action: A) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            enabled: true,
            checked: false,
            separator: false,
            icon: None,
            action: Some(action),
            maximum_width: None,
        }
    }
    pub fn separator(key: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            label: String::new(),
            enabled: false,
            checked: false,
            separator: true,
            icon: None,
            action: None,
            maximum_width: None,
        }
    }
    fn selectable(&self) -> Option<&A> {
        if self.enabled && !self.separator {
            self.action.as_ref()
        } else {
            None
        }
    }
    fn height(&self) -> f32 {
        if self.separator {
            SEPARATOR_HEIGHT
        } else {
            ROW_HEIGHT
        }
    }
    fn icon_name(&self) -> Option<&str> {
        // Only theme names, never app-supplied arbitrary files or URIs.
        self.icon.as_deref().filter(|name| {
            !name.is_empty()
                && *name != "."
                && *name != ".."
                && name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
        })
    }
}
fn has_check<A>(rows: &[MenuRow<A>]) -> bool {
    rows.iter().any(|row| row.checked && !row.separator)
}
fn row_width<A>(row: &MenuRow<A>, check: bool, label_advance: f32) -> f32 {
    if row.separator {
        return 0.;
    }
    let lead = if check { CHECK_WIDTH } else { LABEL_PADDING };
    let icon = if row.icon_name().is_some() {
        ICON_WIDTH + ICON_GAP
    } else {
        0.
    };
    let width =
        ((lead + icon + label_advance.max(0.)).ceil() + 2. * ROW_PADDING).max(MIN_ROW_WIDTH);
    row.maximum_width
        .filter(|w| w.is_finite() && *w > 0.)
        .map_or(width, |maximum| width.min(maximum))
}
fn bubble(width: f32, height: f32, edge: Edge, arrow_position: f32, radius: f64) -> BubbleShape {
    BubbleShape {
        width: f64::from(width),
        height: f64::from(height),
        radius,
        continuous_corners: true,
        arrow_edge: edge,
        arrow_position: f64::from(if arrow_position.is_finite() {
            arrow_position
        } else {
            match edge {
                Edge::Left | Edge::Right => height / 2.,
                _ => width / 2.,
            }
        }),
        arrow_width: ARROW_WIDTH,
        arrow_length: ARROW_LENGTH,
        ..Default::default()
    }
}
fn body_size<A>(
    rows: &[MenuRow<A>],
    width: f32,
    edge: Edge,
    radius: f64,
    available: Option<f32>,
) -> (f32, f32) {
    if rows.iter().all(|row| row.separator) {
        return (0., 0.);
    }
    let across = matches!(edge, Edge::Left | Edge::Right);
    let along = matches!(edge, Edge::Bottom | Edge::Top);
    let minimum_edge = bubble(0., 0., edge, 0., radius).minimum_edge_length() as f32;
    let w = (width + 2. * CONTENT_MARGIN + if across { ARROW_LENGTH as f32 } else { 0. })
        .max(if along { minimum_edge } else { 0. })
        .ceil();
    let h = (rows.iter().map(MenuRow::height).sum::<f32>()
        + 2. * CONTENT_MARGIN
        + if along { ARROW_LENGTH as f32 } else { 0. })
    .max(if across { minimum_edge } else { 0. })
    .ceil();
    let h = available
        .filter(|height| height.is_finite() && *height > 0.)
        .map_or(h, |height| h.min((height - 12.).max(0.)));
    (w, h)
}
/// Original bottom Dock menu size, with the actual native Label shaper.
pub fn menu_size<A>(rows: &[MenuRow<A>], window: &Window, cx: &App) -> Size<Pixels> {
    menu_size_for(rows, Edge::Bottom, window, cx)
}
/// Source bottom/side continuous bubble dimensions, including the filleted
/// arrow. Position and actual work-area limits belong to the Dock view.
pub fn menu_size_for<A>(
    rows: &[MenuRow<A>],
    edge: Edge,
    window: &Window,
    cx: &App,
) -> Size<Pixels> {
    let check = has_check(rows);
    let width = rows
        .iter()
        .filter(|row| !row.separator)
        .map(|row| {
            row_width(
                row,
                check,
                Label::new(row.label.clone()).size_hint(window, cx).width as f32,
            )
        })
        .fold(0., f32::max);
    let available = window
        .display(cx)
        .map(|display| f32::from(display.bounds().size.height));
    let (width, height) = body_size(
        rows,
        width,
        edge,
        Theme::current(cx).window_radius,
        available,
    );
    size(px(width), px(height))
}
fn label(text: &str, ink: Color, window: &Window, cx: &App) -> gpui::Div {
    let mut native = Label::new(text);
    native.set_color(Some(ink.into()));
    native.set_vertically_centered(true);
    native.element(window, cx).size_full()
}
fn checkmark(ink: Color, cx: &App) -> AnyElement {
    let mut icon = Icon::new("check", 12.);
    icon.set_color(Some(ink.into()));
    icon.element(cx)
}
/// Render inside the already mapped Dock layer. No new native window,
/// focus grab, beyond-window popup, fake serial, or blur imitation.
/// arrow_position is local to the menu's actual origin, from the anchor.
pub fn render_menu<T: 'static, A: Clone + 'static>(
    rows: &[MenuRow<A>],
    edge: Edge,
    arrow_position: f32,
    window: &mut Window,
    cx: &mut Context<T>,
    on_release: impl Fn(&mut T, A, &mut Window, &mut Context<T>) + 'static,
) -> AnyElement {
    render_menu_impl(
        rows,
        edge,
        arrow_position,
        window,
        cx,
        None,
        Rc::new(on_release),
    )
}
/// Native task/confirmation menus must separately admit the actual press on
/// the successfully presented layer and consume that exact semantic action
/// and menu generation on release. A row key alone is not authority.
pub fn render_menu_guarded<T: 'static, A: Clone + 'static>(
    rows: &[MenuRow<A>],
    edge: Edge,
    arrow_position: f32,
    window: &mut Window,
    cx: &mut Context<T>,
    on_press: impl Fn(&mut T, A, &mut Window, &mut Context<T>) + 'static,
    on_release: impl Fn(&mut T, A, &mut Window, &mut Context<T>) + 'static,
) -> AnyElement {
    render_menu_impl(
        rows,
        edge,
        arrow_position,
        window,
        cx,
        Some(Rc::new(on_press)),
        Rc::new(on_release),
    )
}
type MenuCallback<T, A> = Rc<dyn Fn(&mut T, A, &mut Window, &mut Context<T>)>;
fn actual_left_click(event: &gpui::ClickEvent) -> bool {
    matches!(event,gpui::ClickEvent::Mouse(click) if click.down.button==MouseButton::Left && click.up.button==MouseButton::Left)
}
fn render_menu_impl<T: 'static, A: Clone + 'static>(
    rows: &[MenuRow<A>],
    edge: Edge,
    arrow_position: f32,
    window: &mut Window,
    cx: &mut Context<T>,
    press: Option<MenuCallback<T, A>>,
    dispatch: MenuCallback<T, A>,
) -> AnyElement {
    let extent = if edge == Edge::Bottom {
        menu_size(rows, window, cx)
    } else {
        menu_size_for(rows, edge, window, cx)
    };
    let width = f32::from(extent.width);
    let height = f32::from(extent.height);
    if width <= 0. || height <= 0. {
        return div().size(px(0.)).into_any_element();
    }
    let theme = Theme::current(cx).clone();
    let colors = ColorProvider::current(cx);
    let normal = colors.get(ColorId::Text);
    let disabled = colors.get(ColorId::MenuDisabledText);
    let selected = colors.get(ColorId::HighlightedText);
    let highlight = Rgba::from(colors.get(ColorId::MenuHighlight));
    let separator = Rgba::from(colors.get(ColorId::MenuSeparator));
    let shape = bubble(width, height, edge, arrow_position, theme.window_radius);
    let body = shape.body_rect();
    let surface_color = Rgba::from(theme.second_background);
    let checked = has_check(rows);
    let hairline = 1. / window.scale_factor().max(0.01);
    let mut list = div().w_full().flex().flex_col();
    for (index, data) in rows.iter().enumerate() {
        if data.separator {
            list = list.child(
                div()
                    .h(px(SEPARATOR_HEIGHT))
                    .flex_none()
                    .px(px(theme.large_spacing as f32))
                    .flex()
                    .flex_col()
                    .justify_center()
                    .child(div().h(px(hairline)).bg(separator)),
            );
            continue;
        }
        let action = data.selectable().cloned();
        let enabled = action.is_some();
        let ink = if enabled { normal } else { disabled };
        let group: SharedString = format!("dock-menu-row-{index}-{}", data.key).into();
        let mut row = div()
            .id(group.clone())
            .role(Role::MenuItem)
            .aria_disabled(!enabled)
            .aria_selected(data.checked)
            .aria_label(data.label.clone())
            .w_full()
            .h(px(ROW_HEIGHT))
            .flex_none()
            .flex()
            .items_center()
            .px(px(ROW_PADDING))
            .rounded(px((theme.window_radius as f32 - CONTENT_MARGIN).max(0.)));
        let mut lead = div()
            .relative()
            .w(px(if checked { CHECK_WIDTH } else { LABEL_PADDING }))
            .flex_none()
            .h_full()
            .flex()
            .items_center();
        if data.checked {
            let mut mark = div().child(checkmark(ink, cx));
            if enabled {
                mark = mark.group_hover(group.clone(), |style| style.opacity(0.));
                lead = lead.child(
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .h_full()
                        .flex()
                        .items_center()
                        .opacity(0.)
                        .group_hover(group.clone(), |style| style.opacity(1.))
                        .child(checkmark(selected, cx)),
                );
            }
            lead = lead.child(mark);
        }
        row = row.child(lead);
        if let Some(icon) = data.icon_name() {
            row = row.child(div().flex_none().mr(px(ICON_GAP)).child(theme_icon(
                icon,
                f64::from(ICON_WIDTH),
                window,
                cx,
            )));
        }
        let mut text = div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden();
        let mut foreground = label(&data.label, ink, window, cx);
        if enabled {
            foreground = foreground.group_hover(group.clone(), |style| style.opacity(0.));
            text = text.child(
                label(&data.label, selected, window, cx)
                    .absolute()
                    .left_0()
                    .top_0()
                    .opacity(0.)
                    .group_hover(group.clone(), |style| style.opacity(1.)),
            );
        }
        row = row.child(text.child(foreground));
        if let Some(action) = action {
            let callback = dispatch.clone();
            row = row
                .group(group)
                .cursor_pointer()
                .hover(move |style| style.bg(highlight));
            if let Some(press) = press.as_ref().cloned() {
                let action_on_press = action.clone();
                row = row.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |view, _, window, cx| {
                        // Let GPUI establish its own pending mouse-down
                        // state. Native owner records current presented
                        // semantic action/generation independently.
                        press(view, action_on_press.clone(), window, cx);
                    }),
                );
            }
            // GPUI's capture phase clears pending_mouse_down on every
            // release, including a release outside this row. on_click
            // then requires actual down/up on the same stateful element.
            row = row.on_click(
                cx.listener(move |view, event: &gpui::ClickEvent, window, cx| {
                    if actual_left_click(event) {
                        cx.stop_propagation();
                        callback(view, action.clone(), window, cx);
                    }
                }),
            );
        }
        list = list.child(row);
    }
    div()
        .id("dock-inline-menu")
        .role(Role::Menu)
        .relative()
        .occlude()
        .w(extent.width)
        .h(extent.height)
        .flex_none()
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, (), window, _| {
                    let origin = PointF {
                        x: bounds.origin.x.into(),
                        y: bounds.origin.y.into(),
                    };
                    if let Ok(path) = shape.path().gpui_fill(origin) {
                        window.paint_path(path, surface_color);
                    }
                },
            )
            .absolute()
            .left_0()
            .top_0()
            .w(extent.width)
            .h(extent.height),
        )
        .child(
            div()
                .id("dock-inline-menu-scroll")
                .absolute()
                .left(px(body.x as f32 + CONTENT_MARGIN))
                .top(px(body.y as f32 + CONTENT_MARGIN))
                .w(px((body.width as f32 - 2. * CONTENT_MARGIN).max(0.)))
                .h(px((body.height as f32 - 2. * CONTENT_MARGIN).max(0.)))
                .overflow_y_scroll()
                .child(list),
        )
        .into_any_element()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn source_minimum_rows_margins_and_arrow() {
        let rows = [
            MenuRow::item("one", "Window", 1),
            MenuRow::separator("sep"),
            MenuRow::item("two", "Keep in Dock", 2),
            MenuRow::item("three", "Quit", 3),
        ];
        let w = rows
            .iter()
            .map(|r| row_width(r, false, 32.))
            .fold(0., f32::max);
        assert_eq!(w, 158.);
        assert_eq!(body_size(&rows, w, Edge::Bottom, 14., None), (168., 108.));
        assert_eq!(body_size(&rows, w, Edge::Left, 14., None), (176., 100.));
        assert_eq!(body_size(&rows, w, Edge::Right, 14., None), (176., 100.));
        assert_eq!(body_size(&rows, w, Edge::None, 14., None), (168., 100.));
        assert_eq!(
            body_size(&rows, w, Edge::Bottom, 14., Some(90.)),
            (168., 78.)
        );
        let empty: [MenuRow<()>; 0] = [];
        assert_eq!(body_size(&empty, 0., Edge::Bottom, 14., None), (0., 0.));
    }
    #[test]
    fn source_title_cap_check_column_and_actual_theme_names() {
        let mut row = MenuRow::item("window-1", "A long actual title", 1);
        assert_eq!(row_width(&row, false, 150.), 170.);
        row.checked = true;
        assert!(has_check(&[row.clone()]));
        assert_eq!(row_width(&row, true, 150.), 185.);
        row.maximum_width = Some(320.);
        assert_eq!(row_width(&row, true, 1000.), 320.);
        assert_eq!(
            body_size(&[row.clone()], 320., Edge::Bottom, 14., None).0,
            330.
        );
        row.maximum_width = None;
        row.icon = Some("folder-symbolic".into());
        assert_eq!(row_width(&row, true, 150.), 217.);
        for invalid in [
            "/etc/passwd",
            "file:///tmp/icon.svg",
            "../icon",
            "..",
            ".",
            "",
        ] {
            row.icon = Some(invalid.into());
            assert_eq!(row.icon_name(), None);
            assert_eq!(row_width(&row, true, 150.), 185.);
        }
    }
    #[test]
    fn same_layer_menu_uses_source_continuous_filleted_arrow() {
        let shape = bubble(168., 108., Edge::Bottom, 84., 14.);
        assert!(shape.continuous_corners && shape.arrow_visible());
        assert_eq!(shape.body_rect().height, 100.);
        assert_eq!((shape.arrow_width, shape.arrow_length), (14., 8.));
        let path = shape.path();
        assert!(path.contains(PointF { x: 84., y: 105. }));
        assert!(!path.contains(PointF { x: 12., y: 105. }));
        assert!(!path.contains(PointF { x: 0., y: 0. }));
        let side = bubble(176., 100., Edge::Left, 50., 14.);
        assert!(side.arrow_visible());
        assert_eq!(side.body_rect().x, 8.);
        assert_eq!(side.body_rect().width, 168.);
        assert!(side.path().contains(PointF { x: 3., y: 50. }));
    }
    #[test]
    fn only_matching_actual_mouse_click_kind_is_admitted() {
        use gpui::{ClickEvent, MouseClickEvent, MouseDownEvent, MouseUpEvent};
        let event = |down, up| {
            ClickEvent::Mouse(MouseClickEvent {
                down: MouseDownEvent {
                    button: down,
                    position: Default::default(),
                    modifiers: Default::default(),
                    click_count: 1,
                    first_mouse: false,
                },
                up: MouseUpEvent {
                    button: up,
                    position: Default::default(),
                    modifiers: Default::default(),
                    click_count: 1,
                },
            })
        };
        assert!(actual_left_click(&event(
            MouseButton::Left,
            MouseButton::Left
        )));
        assert!(!actual_left_click(&event(
            MouseButton::Right,
            MouseButton::Right
        )));
        assert!(!actual_left_click(&event(
            MouseButton::Left,
            MouseButton::Right
        )));
        assert!(!actual_left_click(&ClickEvent::default()));
        assert!(!actual_left_click(&ClickEvent::Touch(Default::default())));
    }

    #[test]
    fn disabled_separator_and_missing_action_never_dispatch() {
        let mut row = MenuRow::item("task", "Close", 7);
        assert_eq!(row.selectable(), Some(&7));
        row.enabled = false;
        assert_eq!(row.selectable(), None);
        row.enabled = true;
        row.action = None;
        assert_eq!(row.selectable(), None);
        row.action = Some(9);
        row.separator = true;
        assert_eq!(row.selectable(), None);
    }
}
