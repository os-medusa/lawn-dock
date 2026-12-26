// SPDX-License-Identifier: MIT
//! Native non-grabbing, pointer-transparent tooltip on the actual Dock layer.
//! Edge/geometry policy follows Cutefish dock_tooltip.cpp (b9331fe),
//! Copyright 2026 Reion Wong, BSD-3-Clause; see LICENSES/.
use super::*;
use gpui::{
    AnyWindowHandle, Bounds, Pixels, Rgba, Role, canvas, point,
    popup::{PopupAnchor, PopupConstraintAdjustment, PopupGravity},
};
use lawn_toolkit::ui::{geometry::PointF, label::Label, popup_host::native_popup_options};
use std::cell::RefCell;

#[derive(Default)]
struct Active {
    generation: u64,
    key: Option<(String, String, Direction)>,
    handle: Option<AnyWindowHandle>,
}
#[derive(Clone, Default)]
pub(super) struct PassiveTip(Rc<RefCell<Active>>);
impl PassiveTip {
    pub(super) fn hide(&self, cx: &mut App) {
        let mut current = self.0.borrow_mut();
        if current.key.take().is_none() {
            return;
        }
        current.generation = current.generation.wrapping_add(1);
        if let Some(old) = current.handle.take() {
            cx.defer(move |cx| {
                let _ = old.update(cx, |_, w, _| w.remove_window());
            });
        }
    }
    pub(super) fn sync(
        &self,
        frame: &dock_view::VisualFrame,
        hovered: Option<&str>,
        err: Option<&str>,
        dir: Direction,
        w: &Window,
        cx: &mut Context<NativeDock>,
    ) {
        let Some(item) = hovered.and_then(|k| {
            frame
                .items
                .iter()
                .find(|i| i.key == k && i.interactive && i.opacity > 0.)
        }) else {
            self.hide(cx);
            return;
        };
        let text = err.map_or_else(|| item.label.clone(), |e| format!("{} — {e}", item.label));
        if text.is_empty() {
            self.hide(cx);
            return;
        }
        let key = (item.key.clone(), text.clone(), dir);
        if self.0.borrow().key.as_ref() == Some(&key) {
            return;
        }
        self.hide(cx);
        let theme = Theme::current(cx);
        let mut shape = BubbleShape {
            radius: theme.medium_radius,
            arrow_edge: if dir == Direction::Bottom {
                Edge::Bottom
            } else {
                Edge::None
            },
            ..Default::default()
        };
        let label = Label::new(&text).size_hint(w, cx);
        let width = (label.width + theme.large_spacing * 1.5)
            .max(shape.minimum_edge_length())
            .ceil();
        let height = (label.height
            + theme.large_spacing
            + if dir == Direction::Bottom {
                shape.arrow_length
            } else {
                0.
            })
        .ceil();
        let available = w.display(cx).map(|d| d.visible_bounds().size);
        let width = width
            .min(available.map_or(1024., |s| s.width.as_f32() as f64))
            .clamp(1., 4096.);
        let height = height
            .min(available.map_or(256., |s| s.height.as_f32() as f64))
            .clamp(1., 512.);
        shape.width = width;
        shape.height = height;
        shape.arrow_position = width / 2.;
        let gap = theme.small_spacing as f32
            + if dir != Direction::Bottom {
                shape.arrow_length as f32
            } else {
                0.
            };
        let icon = item.icon;
        let panel = frame.panel;
        let (x, y, gravity, offset, slide) = match dir {
            Direction::Bottom => (
                icon.x + icon.w / 2.,
                icon.y.min(panel.y),
                PopupGravity::Top,
                point(px(0.), px(-gap)),
                PopupConstraintAdjustment::SLIDE_X,
            ),
            Direction::Left => (
                icon.right().max(panel.right()),
                icon.y + icon.h / 2.,
                PopupGravity::Right,
                point(px(gap), px(0.)),
                PopupConstraintAdjustment::SLIDE_Y,
            ),
            Direction::Right => (
                icon.x.min(panel.x),
                icon.y + icon.h / 2.,
                PopupGravity::Left,
                point(px(-gap), px(0.)),
                PopupConstraintAdjustment::SLIDE_Y,
            ),
        };
        // The positioner requires its anchor rectangle to fit within the real
        // parent's configured logical bounds. Let the compositor slide along the edge.
        let viewport = w.viewport_size();
        let local = |n: f32, limit: Pixels| px(n.round().clamp(0., (limit.as_f32() - 1.).max(0.)));
        let options = native_popup_options(
            w.window_handle(),
            Bounds {
                origin: point(local(x, viewport.width), local(y, viewport.height)),
                size: size(px(1.), px(1.)),
            },
            size(px(width as f32), px(height as f32)),
            PopupAnchor::Center,
            gravity,
            slide,
            offset,
            false,
            false,
        );
        let generation = {
            let mut state = self.0.borrow_mut();
            state.key = Some(key);
            state.generation
        };
        let state = self.0.clone();
        // Do not create/destroy windows reentrantly during the parent's render.
        cx.defer(move |cx| {
            if state.borrow().generation != generation || state.borrow().key.is_none() {
                return;
            }
            let opening = cx.open_window(options, move |w, cx| {
                w.set_input_region(Some(&[]));
                cx.new(|_| Bubble { text, shape })
            });
            cx.spawn(async move |cx: &mut gpui::AsyncApp| {
                if let Ok(handle) = opening.await {
                    let handle: AnyWindowHandle = handle.into();
                    cx.update(|cx| {
                        let mut active = state.borrow_mut();
                        if active.generation == generation && active.key.is_some() {
                            active.handle = Some(handle);
                        } else {
                            drop(active);
                            let _ = handle.update(cx, |_, w, _| w.remove_window());
                        }
                    });
                }
            })
            .detach();
        });
    }
}
struct Bubble {
    text: String,
    shape: BubbleShape,
}
impl Render for Bubble {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shape = self.shape;
        let bg = Rgba::from(Theme::current(cx).second_background);
        let body = shape.body_rect();
        // Passive: draw on a transparent child with empty input, without
        // taking a seat grab, changing exclusive zone or growing the Dock.
        div()
            .id("dock-passive-tooltip")
            .role(Role::Tooltip)
            .aria_label(self.text.clone())
            .size_full()
            .relative()
            .overflow_hidden()
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), w, _| {
                        let origin = PointF {
                            x: bounds.origin.x.into(),
                            y: bounds.origin.y.into(),
                        };
                        if let Ok(path) = shape.path().gpui_fill(origin) {
                            w.paint_path(path, bg);
                        }
                    },
                )
                .absolute()
                .size_full(),
            )
            .child(
                dock_view::absolute(Rect::new(
                    body.x as f32,
                    body.y as f32,
                    body.width as f32,
                    body.height as f32,
                ))
                .overflow_hidden()
                .flex()
                .justify_center()
                .items_center()
                .child(Label::new(&self.text).element(w, cx)),
            )
    }
}
