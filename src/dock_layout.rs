// SPDX-License-Identifier: MIT
//! Production consumer of the exact source-derived pure layout/motion.
//! The normal Dock and opt-in visual fixture use the same frame builder.
use crate::dock_view::{Artwork, Divider, Rect, VisualFrame, VisualItem};
use lawn_dock::presentation::{
    Direction, DockGeometry, DockLayout, DockMagnifier, DockOptions, DockPresentation, DockStyle,
    FrameDelta, LaunchBounce, RectF, RectI, SlotGeometry,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub key: String,
    pub label: String,
    pub artwork: Artwork,
    pub running: bool,
    pub pinned: bool,
    pub interactive: bool,
}
pub const APPS_KEY: &str = "@apps";
pub const TRASH_KEY: &str = "@trash";
pub fn apps_item() -> Item {
    Item {
        key: APPS_KEY.into(),
        label: lawn_toolkit::base::i18n::tr("Apps"),
        artwork: Artwork::Launchpad,
        running: false,
        pinned: true,
        interactive: true,
    }
}
pub fn trash_item(full: bool) -> Item {
    Item {
        key: TRASH_KEY.into(),
        label: lawn_toolkit::base::i18n::tr("Trash"),
        artwork: Artwork::Theme {
            name: if full {
                "user-trash-full"
            } else {
                "user-trash-empty"
            }
            .into(),
            fallback: "user-trash".into(),
        },
        running: false,
        pinned: false,
        interactive: true,
    }
}
fn rect_i(r: RectI) -> Rect {
    Rect::new(r.x as f32, r.y as f32, r.width as f32, r.height as f32)
}
fn rect_f(r: RectF) -> Rect {
    Rect::new(r.x as f32, r.y as f32, r.width as f32, r.height as f32)
}

#[derive(Default)]
pub struct StripState {
    pub layout: DockLayout,
    pub apps: DockPresentation,
    pub minimized: DockPresentation,
    pub magnifier: DockMagnifier,
    items: BTreeMap<String, Item>,
    old_slots: BTreeMap<String, SlotGeometry>,
    bounces: BTreeMap<String, LaunchBounce>,
    minimized_items: BTreeMap<String, Item>,
    trash: Option<Item>,
    initialized: bool,
}
impl StripState {
    pub fn set_minimized(&mut self, items: Vec<Item>) {
        // Disappearing private content is removed immediately. Don't retain
        // a texture or stale restore target for an outgoing presentation.
        self.minimized.set_animations_enabled(false);
        self.minimized
            .set_keys(&items.iter().map(|i| i.key.clone()).collect::<Vec<_>>());
        self.minimized_items = items.into_iter().map(|i| (i.key.clone(), i)).collect();
    }
    pub fn update(
        &mut self,
        items: &[Item],
        trash: Item,
        options: DockOptions,
        bound: Option<i32>,
        animate: bool,
    ) {
        // First authoritative model snaps into place. This is not the same as
        // disabling magnification/reduced motion for the presentation.
        let keys = items.iter().map(|i| i.key.clone()).collect::<Vec<_>>();
        if keys.iter().any(String::is_empty)
            || keys.iter().collect::<BTreeSet<_>>().len() != keys.len()
            || keys.iter().any(|k| k == TRASH_KEY)
        {
            return;
        }
        let allow_motion = animate;
        let animate = allow_motion && self.initialized;
        self.apps.set_animations_enabled(animate);
        self.minimized.set_animations_enabled(false);
        self.apps.set_opens_for_new_icons(animate);
        for item in items {
            if self.items.get(&item.key) != Some(item) {
                self.items.insert(item.key.clone(), item.clone());
            }
        }
        let keys_changed = self.apps.set_keys(&keys);
        let pinned = items.iter().take_while(|i| i.pinned).count();
        self.layout.update_metrics(
            options,
            bound,
            pinned,
            false,
            &mut self.apps,
            &mut self.minimized,
            animate,
        );
        self.magnifier
            .set_enabled(options.magnification() && allow_motion);
        // A reduced-motion change must cancel a currently active bounce as
        // well as prevent subsequent bounces.
        if !allow_motion {
            self.bounces.clear();
        }
        if keys_changed || !allow_motion {
            self.prune_retired();
        }
        self.trash = Some(trash);
        self.initialized = true;
    }
    fn prune_retired(&mut self) {
        let retained = self
            .apps
            .entries()
            .iter()
            .map(|e| e.key.as_str())
            .collect::<BTreeSet<_>>();
        self.items.retain(|key, _| retained.contains(key.as_str()));
        self.old_slots
            .retain(|key, _| retained.contains(key.as_str()));
        self.bounces
            .retain(|key, _| retained.contains(key.as_str()));
    }
    pub fn advance(&mut self, time_ms: f64) -> FrameDelta {
        if !self.moving() {
            return FrameDelta::default();
        }
        let before = self.apps.entries().len();
        let a = self.apps.advance(time_ms);
        let m = self.minimized.advance(time_ms);
        let g = self.magnifier.advance(time_ms);
        let mut delta = FrameDelta {
            changed: a.changed || m.changed || g.changed,
            running: a.running || m.running || g.running,
        };
        self.bounces.retain(|_, bounce| {
            let step = bounce.advance(time_ms);
            delta.changed |= step.changed;
            delta.running |= step.running;
            step.running
        });
        if self.apps.entries().len() != before {
            self.prune_retired()
        }
        delta
    }
    pub fn moving(&self) -> bool {
        self.apps.is_running()
            || self.minimized.is_running()
            || self.magnifier.is_moving()
            || self.bounces.values().any(LaunchBounce::is_running)
    }
    pub fn bounce(&mut self, key: &str) -> bool {
        if self
            .apps
            .entries()
            .iter()
            .any(|e| !e.leaving && e.key == key)
        {
            self.bounces.entry(key.to_owned()).or_default().start()
        } else {
            false
        }
    }
    pub fn track(&mut self, along: f64) -> bool {
        self.magnifier.track(along)
    }
    pub fn leave(&mut self) -> bool {
        self.magnifier.leave()
    }
    pub fn held(&mut self, held: bool) -> bool {
        self.magnifier.set_held(held)
    }
    pub fn reset_interaction_motion(&mut self) -> bool {
        let changed = self.magnifier.set_enabled(false) || !self.bounces.is_empty();
        self.bounces.clear();
        self.apps.end_drag() || changed
    }
    pub fn frame(
        &mut self,
        options: DockOptions,
        window: RectI,
        scale: f64,
        dimmed: Option<&str>,
    ) -> Option<(VisualFrame, DockGeometry)> {
        let g = self.layout.geometry(
            options,
            window,
            scale,
            &self.apps,
            &self.minimized,
            &self.magnifier,
        )?;
        let mut frame = VisualFrame {
            panel: rect_i(g.drawn_panel),
            radius: g.corner_radius as f32,
            docked_edge: (options.style == DockStyle::Docked).then_some(options.direction),
            items: vec![],
            dividers: vec![],
            input: g
                .input_band(self.magnifier.is_tracking() || self.magnifier.is_held())
                .into_iter()
                .map(rect_i)
                .collect(),
        };
        if let Some(r) = g.divider {
            frame.dividers.push(Divider {
                rect: rect_f(r),
                opacity: 0.8,
            })
        }
        if let Some((r, o)) = g.trailing_divider {
            frame.dividers.push(Divider {
                rect: rect_f(r),
                opacity: o as f32,
            })
        }
        let staying = self
            .apps
            .entries()
            .iter()
            .filter(|e| !e.leaving)
            .map(|e| e.key.as_str())
            .collect::<BTreeSet<_>>();
        for e in self.apps.entries() {
            // Cutefish retains one icon per key. A reintroduced entry owns
            // that icon and the old exit cannot draw it a second time.
            if e.leaving && staying.contains(e.key.as_str()) {
                continue;
            }
            let Some(item) = self.items.get(&e.key) else {
                continue;
            };
            let slot = if e.leaving {
                self.old_slots.get(&e.key).copied()
            } else {
                let slot = g.application_slot(&self.apps, e);
                if let Some(slot) = slot {
                    self.old_slots.insert(e.key.clone(), slot);
                }
                slot
            };
            let Some(slot) = slot else { continue };
            let lift = self.bounces.get(&e.key).map_or(0., LaunchBounce::lift);
            let opacity = self.apps.appearance(e);
            frame.items.push(visual(
                item,
                slot,
                options.direction,
                scale,
                self.apps.icon_scale(e),
                opacity,
                lift,
                dimmed == Some(&e.key),
                !e.leaving,
            ));
        }
        for e in self.minimized.entries() {
            if let Some(item) = self.minimized_items.get(&e.key)
                && let Some(slot) = g.minimized_slot(&self.minimized, e)
            {
                frame.items.push(visual(
                    item,
                    slot,
                    options.direction,
                    scale,
                    1.,
                    1.,
                    0.,
                    dimmed == Some(&e.key),
                    true,
                ));
            }
        }
        if let Some(trash) = &self.trash {
            frame.items.push(visual(
                trash,
                g.trash_slot(),
                options.direction,
                scale,
                1.,
                1.,
                0.,
                dimmed == Some(&trash.key),
                true,
            ));
        }
        Some((frame, g))
    }
}

#[allow(clippy::too_many_arguments)]
fn visual(
    item: &Item,
    slot: SlotGeometry,
    direction: Direction,
    scale: f64,
    reveal: f64,
    opacity: f64,
    lift: f64,
    dimmed: bool,
    staying: bool,
) -> VisualItem {
    VisualItem {
        key: item.key.clone(),
        label: item.label.clone(),
        artwork: item.artwork.clone(),
        icon: rect_f(slot.artwork(direction, reveal, lift, scale)),
        slot: rect_f(slot.slot),
        dot: (item.running && staying && opacity == 1.).then(|| rect_f(slot.dot)),
        opacity: opacity as f32,
        raster_logical: slot.raster_size,
        dimmed,
        interactive: staying && item.interactive && opacity > 0.,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(key: &str, running: bool) -> Item {
        Item {
            key: key.into(),
            label: key.into(),
            artwork: Artwork::Launchpad,
            running,
            pinned: true,
            interactive: true,
        }
    }
    fn options() -> DockOptions {
        DockOptions {
            magnified_icon_size: 96,
            ..Default::default()
        }
    }
    fn window() -> RectI {
        RectI::new(0, 0, 1440, 168)
    }
    fn settle(s: &mut StripState, mut now: f64) {
        for _ in 0..100 {
            if !s.moving() {
                return;
            }
            s.advance(now);
            now += 16.
        }
        assert!(!s.moving())
    }
    #[test]
    fn first_snapshot_magnifies_and_idle_stays_idle() {
        let mut s = StripState::default();
        let rows = [row("a", false), row("b", true), row("c", false)];
        s.update(&rows, trash_item(false), options(), Some(1440), true);
        assert!(s.magnifier.is_enabled());
        assert!(!s.moving());
        let base = s.frame(options(), window(), 1., None).unwrap().0;
        let b = &base.items[1];
        assert!(s.track(f64::from(b.icon.x + b.icon.w / 2.)));
        assert!(!s.track(f64::from(b.icon.x + b.icon.w / 2.)));
        settle(&mut s, 0.);
        let mag = s.frame(options(), window(), 1., None).unwrap().0;
        assert!((mag.items[1].icon.w - 96.).abs() < 1e-3);
        assert!(s.leave());
        settle(&mut s, 1000.);
        assert_eq!(s.frame(options(), window(), 1., None).unwrap().0, base);
        assert_eq!(s.advance(60000.), FrameDelta::default());
    }
    #[test]
    fn no_duplicate_reintroduced_key_or_exiting_running_dot() {
        let mut s = StripState::default();
        let rows = [row("a", false), row("b", true), row("c", false)];
        s.update(&rows, trash_item(false), options(), Some(1440), true);
        let _ = s.frame(options(), window(), 1., None);
        s.update(
            &[rows[0].clone(), rows[2].clone()],
            trash_item(false),
            options(),
            Some(1440),
            true,
        );
        let leaving = s.frame(options(), window(), 1., None).unwrap().0;
        let b = leaving.items.iter().find(|it| it.key == "b").unwrap();
        assert!(b.dot.is_none() && !b.interactive);
        s.advance(16.);
        s.update(&rows, trash_item(false), options(), Some(1440), true);
        let frame = s.frame(options(), window(), 1., None).unwrap().0;
        assert_eq!(frame.items.iter().filter(|item| item.key == "b").count(), 1);
        settle(&mut s, 32.);
        let final_frame = s.frame(options(), window(), 1., None).unwrap().0;
        assert!(
            final_frame
                .items
                .iter()
                .find(|item| item.key == "b")
                .unwrap()
                .dot
                .is_some()
        );
    }
    #[test]
    fn reduced_motion_and_invalid_rows_do_not_leak_motion() {
        let mut s = StripState::default();
        let rows = [row("a", true), row("b", false)];
        s.update(&rows, trash_item(false), options(), Some(1440), true);
        assert!(s.bounce("a"));
        s.advance(16.);
        s.update(&rows, trash_item(false), options(), Some(1440), false);
        assert!(!s.moving() && !s.magnifier.is_enabled());
        let rest = s.frame(options(), window(), 1., None).unwrap().0;
        s.update(
            &[row("a", false), row("a", true)],
            trash_item(false),
            options(),
            Some(1440),
            true,
        );
        assert_eq!(s.frame(options(), window(), 1., None).unwrap().0, rest);
    }
}
