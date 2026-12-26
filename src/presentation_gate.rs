// SPDX-License-Identifier: MIT
//! Input and action eligibility follow the actual successfully submitted GPUI
//! frame, not a paint attempt. No timer/read watcher or self-triggered redraw.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Rect {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Scope<I> {
    identity: I,
    extent: (i32, i32),
    output: Option<String>,
}

#[derive(Clone, Debug)]
struct Stage<I, S> {
    scope: Scope<I>,
    required: u64,
    input: Vec<Rect>,
    // None means the caller did not supply a complete semantic identity.
    semantics: Option<S>,
}

impl<I: Eq> Scope<I> {
    fn compatible(&self, observed: &Self) -> bool {
        self.identity == observed.identity
            && self.extent == observed.extent
            // Before the first buffer there may be no wl_surface.enter.
            // The task authority owner independently insists on a unique output.
            && self.output.as_ref().is_none_or(|name| observed.output.as_ref() == Some(name))
    }
}
impl<I: Eq, S> Stage<I, S> {
    fn matches(&self, observed: &Scope<I>, generation: u64) -> bool {
        self.scope.compatible(observed) && generation >= self.required
    }
}

#[derive(Clone, Debug)]
struct Applied<I> {
    scope: Scope<I>,
    input: Vec<Rect>,
}

struct Ledger<I, S = ()> {
    staged: Option<Stage<I, S>>,
    applied: Option<Applied<I>>,
    last_scope: Option<Scope<I>>,
    // Only one wake while a compatible presentation awaits region promotion.
    notified: bool,
}

impl<I: Eq + Clone, S: PartialEq> Ledger<I, S> {
    fn new() -> Self {
        Self {
            staged: None,
            applied: None,
            last_scope: None,
            notified: false,
        }
    }
    // Observe live scope even without a paint. A departed output/extent
    // cannot silently revive an otherwise identical old hit tree on return.
    fn observe_scope(&mut self, current: Option<&Scope<I>>) {
        if self.staged.is_some()
            && current.is_none_or(|scope| {
                self.staged
                    .as_ref()
                    .is_some_and(|stage| !stage.scope.compatible(scope))
                    || self
                        .last_scope
                        .as_ref()
                        .is_some_and(|last| !last.compatible(scope))
            })
        {
            self.invalidate();
        }
        self.last_scope = current.cloned();
    }

    fn stage(&mut self, scope: Scope<I>, last_presented: u64, input: Vec<Rect>) -> bool {
        self.stage_inner(scope, last_presented, input, None)
    }

    fn stage_with_semantics(
        &mut self,
        scope: Scope<I>,
        last_presented: u64,
        input: Vec<Rect>,
        semantics: S,
    ) -> bool {
        self.stage_inner(scope, last_presented, input, Some(semantics))
    }

    fn stage_inner(
        &mut self,
        scope: Scope<I>,
        last_presented: u64,
        input: Vec<Rect>,
        semantics: Option<S>,
    ) -> bool {
        self.observe_scope(Some(&scope));
        let Some(required) = last_presented.checked_add(1) else {
            self.invalidate();
            return false;
        };
        // A visual-only paint may change hover/tint/shadow without changing
        // any hit target. Preserve exactly the preceding required generation
        // ONLY when scope, region and known semantic descriptor are identical.
        // A pending identical tree stays pending: this does not manufacture
        // a successful submission or prematurely promote its input region.
        if semantics.is_some()
            && self.staged.as_ref().is_some_and(|previous| {
                previous.scope == scope
                    && previous.input == input
                    && previous.semantics == semantics
                    && previous.required <= required
            })
        {
            return true;
        }
        self.staged = Some(Stage {
            scope,
            required,
            input,
            semantics,
        });
        self.notified = false;
        true
    }
    fn needs_apply(&self, observed: &Scope<I>, generation: u64) -> bool {
        self.staged.as_ref().is_some_and(|stage| {
            stage.matches(observed, generation)
                && self
                    .applied
                    .as_ref()
                    .is_none_or(|old| old.scope != *observed || old.input != stage.input)
        })
    }
    fn allow(&self, observed: &Scope<I>, generation: u64) -> bool {
        self.staged.as_ref().is_some_and(|stage| {
            stage.matches(observed, generation)
                && self
                    .applied
                    .as_ref()
                    .is_some_and(|old| old.scope == *observed && old.input == stage.input)
        })
    }
    fn take_apply(&mut self, observed: &Scope<I>, generation: u64) -> Option<Vec<Rect>> {
        self.notified = false;
        if !self.needs_apply(observed, generation) {
            return None;
        }
        let input = self.staged.as_ref()?.input.clone();
        self.applied = Some(Applied {
            scope: observed.clone(),
            input: input.clone(),
        });
        Some(input)
    }
    fn invalidate(&mut self) {
        self.staged = None;
        self.notified = false;
    }
    fn clear(&mut self, scope: Option<Scope<I>>) -> bool {
        self.invalidate();
        let already_empty = self
            .applied
            .as_ref()
            .is_some_and(|old| old.input.is_empty() && Some(&old.scope) == scope.as_ref());
        self.last_scope = scope.clone();
        self.applied = scope.map(|scope| Applied {
            scope,
            input: Vec::new(),
        });
        !already_empty
    }
}

// Use integer interior bounds. GPUI's native API casts pixel values to i32;
// pre-normalize so fractional or overflowing bounds cannot expand input.
fn clip_rect(rect: (f32, f32, f32, f32), extent: (i32, i32)) -> Option<Rect> {
    let (x, y, w, h) = rect;
    let (max_x, max_y) = extent;
    if max_x <= 0 || max_y <= 0 || ![x, y, w, h].iter().all(|v| v.is_finite()) || w <= 0. || h <= 0.
    {
        return None;
    }
    let (x, y, w, h) = (f64::from(x), f64::from(y), f64::from(w), f64::from(h));
    let left = x.ceil().clamp(0., f64::from(max_x)) as i32;
    let top = y.ceil().clamp(0., f64::from(max_y)) as i32;
    let right = (x + w).floor().clamp(0., f64::from(max_x)) as i32;
    let bottom = (y + h).floor().clamp(0., f64::from(max_y)) as i32;
    (right > left && bottom > top).then_some(Rect {
        x: left,
        y: top,
        width: right - left,
        height: bottom - top,
    })
}

#[cfg(feature = "native-tasks")]
mod native {
    use super::*;
    use gpui::{Bounds, Pixels, Window, point, px, size};
    use gpui_platform_linux::{NativeWaylandDispatch, NativeWaylandWindow, native_wayland_window};
    use std::{cell::RefCell, rc::Rc};
    use wayland_client::{Proxy, backend::ObjectId};

    type NativeScope = Scope<(ObjectId, ObjectId)>;
    type NativeLedger<S> = Ledger<(ObjectId, ObjectId), S>;

    fn configured(native: &NativeWaylandWindow) -> Option<(NativeScope, u64)> {
        if !native.is_alive() {
            return None;
        }
        let current = native.configured_layer_surface()?;
        if current.width <= 0 || current.height <= 0 {
            return None;
        }
        let previous = native.presented_layer().filter(|p| p.role == current.role);
        let generation = previous.as_ref().map_or(0, |p| p.presentation_generation);
        let output = previous.and_then(|p| p.output_name);
        Some((
            Scope {
                identity: (current.role.id(), current.surface.id()),
                extent: (current.width, current.height),
                output,
            },
            generation,
        ))
    }

    fn observed(native: &NativeWaylandWindow) -> Option<(NativeScope, u64)> {
        let (scope, _) = configured(native)?;
        let p = native.presented_layer()?;
        if scope.identity.0 != p.role.id() || scope.extent != (p.width, p.height) {
            return None;
        }
        Some((scope, p.presentation_generation))
    }

    pub struct PresentationGate<S: PartialEq + 'static = ()> {
        native: Rc<NativeWaylandWindow>,
        model: Rc<RefCell<NativeLedger<S>>>,
        _dispatch: NativeWaylandDispatch,
    }
    impl<S: PartialEq + 'static> PresentationGate<S> {
        /// Subscribe on the real GPUI host dispatch loop. Wake only when a
        /// successful matching presentation has region work to promote.
        pub fn attach(window: &Window) -> Option<(Self, async_channel::Receiver<()>)> {
            let native = Rc::new(native_wayland_window(window)?);
            if !native.is_alive() || !native.is_layer() {
                return None;
            }
            // Don't let the first successful buffer expose whole-window input
            // while its exact region hasn't yet been admitted.
            window.set_input_region(Some(&[]));
            let model = Rc::new(RefCell::new(NativeLedger::<S>::new()));
            let (wake, receiver) = async_channel::bounded(1);
            let dispatch = {
                let weak_native = Rc::downgrade(&native);
                let weak_model = Rc::downgrade(&model);
                let drop_model = weak_model.clone();
                native.register_dispatch(
                    move || {
                        let (Some(native), Some(model)) =
                            (weak_native.upgrade(), weak_model.upgrade())
                        else {
                            return false;
                        };
                        if !native.is_alive() {
                            return false;
                        }
                        let Ok(mut ledger) = model.try_borrow_mut() else {
                            return true;
                        };
                        let current = configured(&native).map(|(scope, _)| scope);
                        ledger.observe_scope(current.as_ref());
                        let Some((scope, generation)) = observed(&native) else {
                            return true;
                        };
                        if !ledger.notified && ledger.needs_apply(&scope, generation) {
                            // A bounded channel may already contain a wake from a
                            // prior stage. That wake observes the latest stage.
                            let _ = wake.try_send(());
                            ledger.notified = true;
                        }
                        true
                    },
                    move || {
                        if let Some(model) = drop_model.upgrade() {
                            model.borrow_mut().clear(None);
                        }
                    },
                )?
            };
            Some((
                Self {
                    native,
                    model,
                    _dispatch: dispatch,
                },
                receiver,
            ))
        }

        fn same_window(&self, window: &Window) -> bool {
            let Some(supplied) = native_wayland_window(window) else {
                return false;
            };
            let (Some(root), Some(actual)) = (
                self.native.configured_layer_surface(),
                supplied.configured_layer_surface(),
            ) else {
                return false;
            };
            root.role == actual.role && root.surface == actual.surface
        }

        fn prepare_stage(
            &self,
            window: &Window,
            input: Vec<Bounds<Pixels>>,
        ) -> Option<(NativeScope, u64, Vec<Rect>)> {
            if !self.same_window(window) {
                self.model.borrow_mut().clear(None);
                return None;
            }
            let Some((scope, generation)) = configured(&self.native) else {
                self.model.borrow_mut().observe_scope(None);
                return None;
            };
            let rects = input
                .into_iter()
                .filter_map(|r| {
                    clip_rect(
                        (
                            f32::from(r.origin.x),
                            f32::from(r.origin.y),
                            f32::from(r.size.width),
                            f32::from(r.size.height),
                        ),
                        scope.extent,
                    )
                })
                .collect();
            Some((scope, generation, rects))
        }

        /// A scrollable menu's rendered row positions are owned by GPUI's
        /// scroll container. Without its exact offset, conservatively require
        /// a fresh successfully presented hit tree on every menu render.
        pub fn stage(&self, window: &Window, input: Vec<Bounds<Pixels>>) -> bool {
            let Some((scope, generation, rects)) = self.prepare_stage(window, input) else {
                return false;
            };
            self.model.borrow_mut().stage(scope, generation, rects)
        }

        /// A complete typed semantic descriptor permits a visual-only repaint
        /// to retain an already admitted hit tree. The owner MUST include
        /// every actionable key, geometry, semantic choice and relevant menu
        /// identity, and invalidate before changes in the interpreting model.
        /// Exact equality of scope, normalized region and descriptor is
        /// required; a pending identical scene does not become admitted.
        pub fn stage_with_semantics(
            &self,
            window: &Window,
            input: Vec<Bounds<Pixels>>,
            semantics: S,
        ) -> bool {
            let Some((scope, generation, rects)) = self.prepare_stage(window, input) else {
                return false;
            };
            self.model
                .borrow_mut()
                .stage_with_semantics(scope, generation, rects, semantics)
        }

        /// Check before every actionable press/release, menu choice or drag
        /// commit in the current hit-tree. Never synthesize success on resize.
        pub fn presented(&self, window: &Window) -> bool {
            if !self.same_window(window) {
                return false;
            }
            let mut model = self.model.borrow_mut();
            let current = configured(&self.native).map(|(scope, _)| scope);
            model.observe_scope(current.as_ref());
            observed(&self.native)
                .is_some_and(|(scope, generation)| model.allow(&scope, generation))
        }

        /// Run in the actual window update after a native wake. No view notify
        /// or subsequent draw is needed: the previous successful buffer owns
        /// this input geometry already.
        pub fn flush_if_presented(&self, window: &Window) -> bool {
            if !self.same_window(window) {
                return false;
            }
            let input = {
                let mut model = self.model.borrow_mut();
                let current = configured(&self.native).map(|(scope, _)| scope);
                model.observe_scope(current.as_ref());
                let Some((scope, generation)) = observed(&self.native) else {
                    return false;
                };
                let Some(input) = model.take_apply(&scope, generation) else {
                    return false;
                };
                input
            };
            let bounds: Vec<_> = input
                .into_iter()
                .map(|r| Bounds {
                    origin: point(px(r.x as f32), px(r.y as f32)),
                    size: size(px(r.width as f32), px(r.height as f32)),
                })
                .collect();
            window.set_input_region(Some(&bounds));
            true
        }

        /// Invalidate the previous hit tree before changing its interpreting
        /// model. Keep the input region of the visible buffer until a new
        /// buffer actually submits; no old action can observe the new model.
        pub fn invalidate(&self) {
            self.model.borrow_mut().invalidate();
        }

        /// Secure/terminal-state withdrawal is immediate, not contingent on
        /// successfully rendering a replacement (possibly transparent) buffer.
        pub fn clear(&self, window: &Window) {
            let scope = configured(&self.native).map(|(s, _)| s);
            let changed = self.model.borrow_mut().clear(scope);
            if changed && self.same_window(window) {
                window.set_input_region(Some(&[]));
            }
        }
    }
}
#[cfg(feature = "native-tasks")]
pub use native::PresentationGate;

#[cfg(test)]
mod tests {
    use super::*;
    fn scope(id: u32, extent: (i32, i32)) -> Scope<u32> {
        Scope {
            identity: id,
            extent,
            output: Some("DP-1".into()),
        }
    }
    fn rect(x: i32) -> Rect {
        Rect {
            x,
            y: 0,
            width: 20,
            height: 20,
        }
    }

    #[test]
    fn failed_draw_never_admits_unseen_hit_tree_even_when_geometry_equal() {
        let a = scope(1, (100, 100));
        let mut ledger = Ledger::<_, ()>::new();
        assert!(ledger.stage(a.clone(), 0, vec![rect(0)]));
        assert!(!ledger.allow(&a, 0) && !ledger.needs_apply(&a, 0));
        assert_eq!(ledger.take_apply(&a, 1), Some(vec![rect(0)]));
        assert!(ledger.allow(&a, 1));
        // The new tree has the same region, but it may contain a new callback.
        ledger.stage(a.clone(), 1, vec![rect(0)]);
        assert!(!ledger.allow(&a, 1));
        assert!(!ledger.needs_apply(&a, 1));
        // Once a real buffer submits, no redundant region update is needed.
        assert!(ledger.allow(&a, 2));
        assert!(!ledger.needs_apply(&a, 2));
    }
    #[test]
    fn stale_extent_role_output_and_epoch_clear_do_not_promote() {
        let a = scope(1, (100, 100));
        let mut ledger = Ledger::<_, ()>::new();
        ledger.stage(a.clone(), 4, vec![rect(0)]);
        assert!(!ledger.needs_apply(&scope(1, (100, 200)), 5));
        assert!(!ledger.needs_apply(&scope(2, (100, 100)), 5));
        let mut other = a.clone();
        other.output = Some("DP-2".into());
        assert!(!ledger.needs_apply(&other, 5));
        assert!(ledger.clear(Some(a.clone())));
        assert!(!ledger.allow(&a, 5));
        assert!(!ledger.needs_apply(&a, 5));
        assert!(!ledger.clear(Some(a.clone())));
        ledger.stage(a.clone(), 5, vec![rect(20)]);
        assert!(!ledger.allow(&a, 5));
        assert_eq!(ledger.take_apply(&a, 6), Some(vec![rect(20)]));
        assert!(ledger.allow(&a, 6));
    }
    #[test]
    fn same_extent_failed_resize_stage_replaced_and_wake_coalesced() {
        let a = scope(1, (100, 100));
        let mut ledger = Ledger::<_, ()>::new();
        ledger.stage(a.clone(), 10, vec![rect(0)]);
        ledger.notified = true;
        ledger.stage(a.clone(), 10, vec![rect(40)]);
        assert!(!ledger.notified);
        assert!(!ledger.allow(&a, 10));
        assert_eq!(ledger.take_apply(&a, 11), Some(vec![rect(40)]));
        assert!(ledger.allow(&a, 11));
        assert_eq!(ledger.take_apply(&a, 11), None);
        assert!(!ledger.stage(a.clone(), u64::MAX, vec![rect(0)]));
        assert!(!ledger.allow(&a, u64::MAX));
    }
    #[test]
    fn model_change_between_render_and_action_invalidates_old_hit_tree() {
        let a = scope(1, (100, 100));
        let mut ledger = Ledger::<_, ()>::new();
        ledger.stage(a.clone(), 1, vec![rect(0)]);
        assert_eq!(ledger.take_apply(&a, 2), Some(vec![rect(0)]));
        assert!(ledger.allow(&a, 2));
        ledger.invalidate();
        assert!(!ledger.allow(&a, 2));
        assert!(!ledger.needs_apply(&a, 2));
        assert_eq!(ledger.applied.as_ref().unwrap().input, vec![rect(0)]);
        ledger.stage(a.clone(), 2, vec![rect(0)]);
        assert!(!ledger.allow(&a, 2));
        assert!(ledger.allow(&a, 3));
        assert!(!ledger.needs_apply(&a, 3));
    }
    type TestSlot = (&'static str, (f32, f32, f32, f32));
    #[derive(Clone, Debug, PartialEq)]
    struct HitTree {
        slots: Vec<TestSlot>,
        menu: Option<(u64, &'static str)>,
    }
    fn hit(choice: Option<(u64, &'static str)>) -> HitTree {
        HitTree {
            slots: vec![("app", (0., 0., 20., 20.))],
            menu: choice,
        }
    }

    #[test]
    fn identical_visual_paint_preserves_admission_but_identical_pending_does_not() {
        let a = scope(1, (100, 100));
        let mut ledger = Ledger::<_, HitTree>::new();
        assert!(ledger.stage_with_semantics(a.clone(), 0, vec![rect(0)], hit(None)));
        assert!(ledger.stage_with_semantics(a.clone(), 0, vec![rect(0)], hit(None)));
        assert!(!ledger.allow(&a, 0));
        assert!(!ledger.needs_apply(&a, 0));
        assert_eq!(ledger.take_apply(&a, 1), Some(vec![rect(0)]));
        assert!(ledger.allow(&a, 1));
        assert!(ledger.stage_with_semantics(a.clone(), 1, vec![rect(0)], hit(None)));
        // A visual-only paint attempt fails; the actual visible semantic
        // scene, native region, role, extent, output remain exactly the same.
        assert!(ledger.allow(&a, 1));
        assert!(!ledger.needs_apply(&a, 1));
        // Another actual successful buffer should not queue redundant region work.
        assert!(ledger.stage_with_semantics(a.clone(), 2, vec![rect(0)], hit(None)));
        assert!(ledger.allow(&a, 2));
    }

    #[test]
    fn changed_choice_key_or_subpixel_geometry_requires_real_submission() {
        let a = scope(1, (100, 100));
        let mut ledger = Ledger::<_, HitTree>::new();
        ledger.stage_with_semantics(a.clone(), 0, vec![rect(0)], hit(Some((1, "Open"))));
        assert_eq!(ledger.take_apply(&a, 1), Some(vec![rect(0)]));
        assert!(ledger.allow(&a, 1));
        // Same region and menu token, different semantic action.
        ledger.stage_with_semantics(a.clone(), 1, vec![rect(0)], hit(Some((1, "Close"))));
        assert!(!ledger.allow(&a, 1));
        ledger.stage_with_semantics(a.clone(), 1, vec![rect(0)], hit(Some((1, "Close"))));
        assert!(!ledger.allow(&a, 1)); // repeated failed semantic paint stays pending
        assert!(ledger.allow(&a, 2));
        let mut changed = hit(Some((1, "Close")));
        changed.slots[0].1.0 = 0.25; // same normalized input, distinct actual hit box
        ledger.stage_with_semantics(a.clone(), 2, vec![rect(0)], changed.clone());
        assert!(!ledger.allow(&a, 2));
        assert!(ledger.allow(&a, 3));
        changed.slots[0].0 = "new-app";
        ledger.stage_with_semantics(a.clone(), 3, vec![rect(0)], changed.clone());
        assert!(!ledger.allow(&a, 3));
        assert!(ledger.allow(&a, 4));
        changed.menu = Some((2, "Close")); // replaced menu, same row semantics
        ledger.stage_with_semantics(a.clone(), 4, vec![rect(0)], changed);
        assert!(!ledger.allow(&a, 4));
        assert!(ledger.allow(&a, 5));
    }

    #[test]
    fn real_input_region_reentry_and_explicit_revocation_cannot_reuse_old_gate() {
        let a = scope(1, (100, 100));
        let mut ledger = Ledger::<_, HitTree>::new();
        ledger.stage_with_semantics(a.clone(), 0, vec![rect(0)], hit(None));
        ledger.take_apply(&a, 1).unwrap();
        ledger.stage_with_semantics(a.clone(), 1, vec![rect(10)], hit(None));
        assert!(!ledger.allow(&a, 1));
        assert!(!ledger.allow(&a, 2)); // new region still not promoted
        assert_eq!(ledger.take_apply(&a, 2), Some(vec![rect(10)]));
        assert!(ledger.allow(&a, 2));
        let mut b = a.clone();
        b.output = Some("DP-2".into());
        ledger.observe_scope(Some(&b));
        assert!(!ledger.allow(&a, 2)); // reentry without a new render stays closed
        ledger.observe_scope(Some(&a));
        assert!(!ledger.allow(&a, 2));
        ledger.stage_with_semantics(a.clone(), 2, vec![rect(10)], hit(None));
        assert!(!ledger.allow(&a, 2));
        assert!(ledger.allow(&a, 3));
        ledger.observe_scope(Some(&scope(1, (100, 200))));
        assert!(!ledger.allow(&a, 3));
        ledger.stage_with_semantics(a.clone(), 3, vec![rect(10)], hit(None));
        assert!(ledger.allow(&a, 4));
        ledger.invalidate();
        ledger.stage_with_semantics(a.clone(), 4, vec![rect(10)], hit(None));
        assert!(!ledger.allow(&a, 4));
        assert!(ledger.allow(&a, 5));
        ledger.clear(Some(a.clone()));
        ledger.stage_with_semantics(a.clone(), 5, vec![rect(10)], hit(None));
        assert!(!ledger.allow(&a, 5) && !ledger.allow(&a, 6));
        assert_eq!(ledger.take_apply(&a, 6), Some(vec![rect(10)]));
        assert!(ledger.allow(&a, 6));
        ledger.observe_scope(Some(&scope(2, (100, 100))));
        assert!(!ledger.allow(&a, 6));
    }

    #[test]
    fn initial_output_discovery_is_compatible_but_known_output_withdrawal_is_not() {
        let a = scope(1, (100, 100));
        let mut initial = a.clone();
        initial.output = None;
        let mut ledger = Ledger::<_, HitTree>::new();
        ledger.stage_with_semantics(initial.clone(), 0, vec![rect(0)], hit(None));
        ledger.observe_scope(Some(&a));
        assert_eq!(ledger.take_apply(&a, 1), Some(vec![rect(0)]));
        assert!(ledger.allow(&a, 1));
        ledger.observe_scope(Some(&initial));
        ledger.observe_scope(Some(&a));
        assert!(!ledger.allow(&a, 1));
    }

    #[test]
    fn integer_input_clips_without_expanding_fractional_area() {
        assert_eq!(
            clip_rect((-2.7, 0.2, 8., 21.9), (100, 20)),
            Some(Rect {
                x: 0,
                y: 1,
                width: 5,
                height: 19
            })
        );
        assert_eq!(clip_rect((f32::NAN, 0., 4., 4.), (10, 10)), None);
        assert_eq!(clip_rect((8., 0., -5., 5.), (10, 10)), None);
        assert_eq!(clip_rect((10., 0., 4., 4.), (10, 10)), None);
    }
}
