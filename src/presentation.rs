//! Source-derived Dock metrics, presentation and motion from the exact
//! Cutefish compositor b9331fe (dock_metrics.h, dock_presentation.{h,cpp},
//! dock_magnification.{h,cpp}, dock_window{,_layout}.cpp, dock_icon.cpp,
//! wm/dock_layout_manager.cpp). No platform, task or visibility authority.
use std::collections::BTreeSet;

const FRAME_MS: f64 = 1000.0 / 60.0;
const DURATION_MS: f64 = 260.0;
const REVEAL_DELAY_MS: f64 = 75.0;
const REVEAL_DURATION_MS: f64 = 200.0;
const MAX_MAGNIFIED: i32 = 128;
fn fuzzy(a: f64, b: f64) -> bool {
    ((1. + a) - (1. + b)).abs() * 1e12 <= (1. + a).abs().min((1. + b).abs())
}
fn out_quint(t: f64) -> f64 {
    let t = t - 1.;
    t * t * t * t * t + 1.
}
fn in_out_cubic(t: f64) -> f64 {
    if t < 0.5 {
        4. * t * t * t
    } else {
        1. - (-2. * t + 2.).powi(3) / 2.
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameDelta {
    pub changed: bool,
    pub running: bool,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tween {
    pub value: f64,
    pub from: f64,
    pub to: f64,
    start_ms: f64,
    active: bool,
    pending: bool,
    pub revealing: bool,
    opening: bool,
    duration_ms: f64,
    ease_in_out: bool,
}
impl Tween {
    fn snap(&mut self, target: f64) {
        self.value = target;
        self.from = target;
        self.to = target;
        self.active = false;
        self.pending = false;
        self.revealing = false;
        self.opening = false;
    }
    fn retarget(&mut self, target: f64) -> bool {
        if fuzzy(self.to, target) {
            return false;
        }
        self.from = self.value;
        self.to = target;
        self.active = true;
        self.revealing = false;
        true
    }
    fn begin(&mut self, duration: f64) {
        self.duration_ms = duration;
        self.ease_in_out = duration > 0.;
        self.pending = true;
    }
    fn apply(&mut self, target: f64, animate: bool, duration: f64) {
        if !animate {
            self.snap(target)
        } else if self.retarget(target) {
            self.begin(duration)
        }
    }
    fn tick(&mut self, now: f64, opening: bool) -> bool {
        if self.pending {
            self.pending = false;
            self.start_ms = now - FRAME_MS;
            self.opening = opening
        }
        if !self.active {
            return false;
        }
        let duration = if self.duration_ms > 0. {
            self.duration_ms
        } else if self.revealing {
            REVEAL_DURATION_MS
        } else {
            DURATION_MS
        };
        let delay = if self.revealing { REVEAL_DELAY_MS } else { 0. };
        let p = ((now - self.start_ms - delay) / duration).clamp(0., 1.);
        let eased = if self.ease_in_out {
            in_out_cubic(p)
        } else if self.opening && !self.revealing {
            p * (2. - p)
        } else {
            out_quint(p)
        };
        let next = if p >= 1. {
            self.to
        } else {
            self.from + (self.to - self.from) * eased
        };
        let changed = next != self.value;
        self.value = next;
        self.active = p < 1.;
        changed
    }
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub key: String,
    pub row: i32,
    pub cells: Tween,
    pub gaps: Tween,
    pub appearance: Tween,
    pub leaving: bool,
    pub dropped: bool,
}
#[derive(Clone, Debug)]
pub struct DockPresentation {
    entries: Vec<Entry>,
    pitch: f64,
    from_pitch: f64,
    item_size: f64,
    section_extent: f64,
    from_section_extent: f64,
    section_row: i32,
    row_count: i32,
    length_cells: Tween,
    length_gaps: Tween,
    section_cells: Tween,
    trailing: Tween,
    resize: Tween,
    animations_enabled: bool,
    next_change_ms: f64,
    keys: Vec<String>,
    opens_for_new_icons: bool,
    opening: bool,
    drag_key: Option<String>,
    dragging: bool,
    remove_drag_source: bool,
    placeholder: i32,
    placeholder_pinned: bool,
}
impl Default for DockPresentation {
    fn default() -> Self {
        let mut resize = Tween::default();
        resize.snap(1.);
        Self {
            entries: vec![],
            pitch: 70.,
            from_pitch: 70.,
            item_size: 54.,
            section_extent: 0.,
            from_section_extent: 0.,
            section_row: -1,
            row_count: 0,
            length_cells: Tween::default(),
            length_gaps: Tween::default(),
            section_cells: Tween::default(),
            trailing: Tween::default(),
            resize,
            animations_enabled: false,
            next_change_ms: 0.,
            keys: vec![],
            opens_for_new_icons: false,
            opening: false,
            drag_key: None,
            dragging: false,
            remove_drag_source: false,
            placeholder: -1,
            placeholder_pinned: true,
        }
    }
}
impl DockPresentation {
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }
    pub fn set_keys(&mut self, keys: &[String]) -> bool {
        if keys.iter().any(String::is_empty)
            || keys.iter().collect::<BTreeSet<_>>().len() != keys.len()
            || keys.len() > i32::MAX as usize
        {
            return false;
        }
        if self.keys == keys {
            return false;
        }
        self.keys = keys.to_vec();
        for e in &mut self.entries {
            e.row = if e.leaving {
                -1
            } else {
                keys.iter()
                    .position(|k| k == &e.key)
                    .map_or(-1, |r| r as i32)
            };
        }
        self.row_count = keys.len() as i32;
        if !self.dragging {
            self.placeholder = -1
        }
        let mut known = vec![false; keys.len()];
        for e in &self.entries {
            if e.row >= 0 {
                known[e.row as usize] = true
            }
        }
        for row in 0..self.row_count {
            if known[row as usize] {
                continue;
            }
            let mut first = row;
            while first > 0 && !known[(first - 1) as usize] {
                first -= 1
            }
            let dropped = self.dragging
                && self.placeholder >= 0
                && self.removed_row() < 0
                && row == self.placeholder;
            let mut e = Entry {
                key: keys[row as usize].clone(),
                row,
                dropped,
                ..Default::default()
            };
            e.cells.snap(self.slot_index(first));
            e.gaps.snap(self.slot_gaps(row));
            e.appearance
                .snap(if self.animations_enabled { 0. } else { 1. });
            self.opening |= self.opens_for_new_icons && self.animations_enabled && !dropped;
            self.entries.push(e);
        }
        self.retarget();
        self.next_change_ms = 0.;
        true
    }
    pub fn set_next_change(&mut self, ms: f64) {
        self.next_change_ms = if ms.is_finite() { ms.max(0.) } else { 0. }
    }
    pub fn set_animations_enabled(&mut self, enabled: bool) {
        if self.animations_enabled != enabled {
            self.animations_enabled = enabled;
            if !enabled {
                self.retarget();
                self.opening = false;
            }
        }
    }
    pub fn animations_enabled(&self) -> bool {
        self.animations_enabled
    }
    pub fn set_opens_for_new_icons(&mut self, enabled: bool) {
        self.opens_for_new_icons = enabled
    }
    pub fn set_item_size(&mut self, size: f64) {
        if size.is_finite() && size > 0. {
            self.item_size = size
        }
    }
    fn current_pitch(&self) -> f64 {
        self.from_pitch + (self.pitch - self.from_pitch) * self.resize.value
    }
    fn current_extent(&self) -> f64 {
        self.from_section_extent
            + (self.section_extent - self.from_section_extent) * self.resize.value
    }
    pub fn set_pitch(&mut self, pitch: f64, animate: bool) -> bool {
        if !pitch.is_finite() || pitch <= 0. || fuzzy(self.pitch, pitch) {
            return false;
        }
        self.begin_resize(animate);
        self.pitch = pitch;
        true
    }
    pub fn set_section(&mut self, row: i32, extent: f64, animate: bool) -> bool {
        if row < -1 || !extent.is_finite() || extent < 0. {
            return false;
        }
        let row_changed = self.section_row != row;
        let extent_changed = !fuzzy(self.section_extent, extent);
        if !row_changed && !extent_changed {
            return false;
        }
        self.section_row = row;
        if extent_changed {
            self.begin_resize(animate);
            self.section_extent = extent;
        }
        if row_changed {
            self.retarget()
        }
        true
    }
    fn begin_resize(&mut self, animate: bool) {
        self.from_pitch = self.current_pitch();
        self.from_section_extent = self.current_extent();
        if !animate || !self.animations_enabled {
            self.resize.snap(1.);
            return;
        }
        self.resize.snap(0.);
        self.resize.retarget(1.);
        self.resize.begin(self.next_change_ms);
    }
    pub fn dragged_row(&self) -> i32 {
        if !self.dragging {
            return -1;
        }
        self.drag_key
            .as_ref()
            .and_then(|key| self.entries.iter().find(|e| &e.key == key && e.row >= 0))
            .map_or(-1, |e| e.row)
    }
    pub fn removed_row(&self) -> i32 {
        if self.remove_drag_source {
            self.dragged_row()
        } else {
            -1
        }
    }
    pub fn is_dragging(&self) -> bool {
        self.dragging
    }
    pub fn placeholder(&self) -> i32 {
        self.placeholder
    }
    pub fn placeholder_pinned(&self) -> bool {
        self.placeholder_pinned
    }
    pub fn begin_drag(&mut self, row: i32, remove_source: bool) -> bool {
        if row < -1
            || row >= self.row_count
            || (self.dragging
                && row == self.dragged_row()
                && remove_source == self.remove_drag_source)
        {
            return false;
        }
        self.dragging = true;
        self.remove_drag_source = remove_source;
        self.drag_key = self
            .entries
            .iter()
            .find(|e| e.row == row && row >= 0)
            .map(|e| e.key.clone());
        self.placeholder = if remove_source { row } else { -1 };
        self.placeholder_pinned = self.section_row < 0 || row < self.section_row;
        self.retarget();
        true
    }
    pub fn end_drag(&mut self) -> bool {
        if !self.dragging && self.placeholder < 0 {
            return false;
        }
        let source = self.drag_key.take();
        let removed = self.remove_drag_source;
        let gap = self.placeholder as f64;
        let gap_gaps = f64::from(!self.placeholder_pinned && self.section_row >= 0);
        self.dragging = false;
        self.remove_drag_source = false;
        self.placeholder = -1;
        for i in 0..self.entries.len() {
            let e = &self.entries[i];
            if e.row < 0 {
                continue;
            }
            let landed = e.dropped || (removed && source.as_ref() == Some(&e.key));
            let snap = landed || e.appearance.value == 0.;
            if snap {
                let slot = self.slot_index(e.row);
                let gaps = self.slot_gaps(e.row);
                self.entries[i].cells.snap(slot);
                self.entries[i].gaps.snap(gaps);
                if landed {
                    let settled = gap >= 0.
                        && slot == gap
                        && gaps == gap_gaps
                        && self.settled_for_drop(&self.entries[i].key);
                    self.entries[i]
                        .appearance
                        .snap(if settled { 1. } else { 0. });
                    self.entries[i].dropped = false;
                }
            }
        }
        self.retarget();
        true
    }
    pub fn set_drop_slot(&mut self, row: i32, pinned: bool) -> bool {
        let row = row.clamp(-1, self.row_count - i32::from(self.removed_row() >= 0));
        if row == self.placeholder && pinned == self.placeholder_pinned {
            return false;
        }
        self.placeholder = row;
        self.placeholder_pinned = pinned;
        self.retarget();
        true
    }
    pub fn source_row_for_slot(&self, slot: i32) -> i32 {
        let removed = self.removed_row();
        slot + i32::from(removed >= 0 && slot >= removed)
    }
    fn slot_index(&self, row: i32) -> f64 {
        slot_index(row, self.removed_row(), self.placeholder)
    }
    fn slot_gaps(&self, row: i32) -> f64 {
        f64::from(self.section_row >= 0 && row >= self.section_row)
    }
    fn settled_for_drop(&self, landing: &str) -> bool {
        let clear = (self.current_pitch() - self.item_size) / 2.;
        let near = |v: f64, t: f64| (v - t).abs() <= clear;
        if self.section_row >= 0
            && !near(
                self.section_position(),
                f64::from(self.section_row) * self.current_pitch(),
            )
        {
            return false;
        }
        if !near(
            self.length(),
            f64::from(self.row_count) * self.current_pitch()
                + if self.section_row >= 0 {
                    self.current_extent()
                } else {
                    0.
                },
        ) {
            return false;
        }
        self.entries.iter().all(|e| {
            e.row < 0
                || e.leaving
                || e.appearance.value == 0.
                || e.dropped
                || e.key == landing
                || near(
                    self.position(e),
                    self.slot_index(e.row) * self.current_pitch()
                        + self.slot_gaps(e.row) * self.current_extent(),
                )
        })
    }
    pub fn position(&self, e: &Entry) -> f64 {
        e.cells.value * self.current_pitch() + e.gaps.value * self.current_extent()
    }
    pub fn target_position(&self, e: &Entry) -> f64 {
        e.cells.to * self.pitch + e.gaps.to * self.section_extent
    }
    pub fn appearance(&self, e: &Entry) -> f64 {
        if self.remove_drag_source && e.row >= 0 && self.drag_key.as_ref() == Some(&e.key) {
            0.
        } else {
            e.appearance.value
        }
    }
    pub fn icon_scale(&self, e: &Entry) -> f64 {
        if e.appearance.revealing {
            e.appearance.value
        } else {
            1.
        }
    }
    pub fn length(&self) -> f64 {
        self.length_cells.value * self.current_pitch()
            + self.length_gaps.value * self.current_extent()
    }
    pub fn target_length(&self) -> f64 {
        self.length_cells.to * self.pitch + self.length_gaps.to * self.section_extent
    }
    pub fn section_position(&self) -> f64 {
        self.section_cells.value * self.current_pitch()
    }
    pub fn target_section_position(&self) -> f64 {
        self.section_cells.to * self.pitch
    }
    pub fn trailing_extent(&self) -> f64 {
        self.trailing.value * self.current_extent()
    }
    pub fn target_trailing_extent(&self) -> f64 {
        self.trailing.to * self.section_extent
    }
    pub fn resize_progress(&self) -> f64 {
        self.resize.value
    }
    fn retarget(&mut self) {
        let animate = self.animations_enabled;
        let duration = self.next_change_ms;
        let removed = self.removed_row();
        let removed_pinned = removed >= 0 && removed < self.section_row;
        let placeholder = self.placeholder >= 0;
        self.section_cells.apply(
            f64::from(
                self.section_row - i32::from(removed_pinned)
                    + i32::from(placeholder && self.placeholder_pinned),
            ),
            animate,
            duration,
        );
        self.length_cells.apply(
            f64::from(self.row_count - i32::from(removed >= 0) + i32::from(placeholder)),
            animate,
            duration,
        );
        self.length_gaps
            .apply(f64::from(self.section_row >= 0), animate, duration);
        self.trailing.apply(
            f64::from(self.section_row >= 0 && self.row_count > self.section_row),
            animate,
            duration,
        );
        for e in &mut self.entries {
            if e.row < 0 {
                if !e.leaving {
                    e.cells.snap(e.cells.value);
                    e.gaps.snap(e.gaps.value);
                }
                e.leaving = true;
                e.dropped = false;
                e.appearance.apply(0., animate, duration);
                continue;
            }
            e.cells.apply(
                slot_index(e.row, removed, self.placeholder),
                animate,
                duration,
            );
            e.gaps.apply(
                f64::from(self.section_row >= 0 && e.row >= self.section_row),
                animate,
                duration,
            );
            if !animate {
                e.appearance.snap(1.)
            } else if e.appearance.retarget(1.) {
                e.appearance.revealing = e.appearance.from == 0.;
                e.appearance.begin(duration);
            } else if e.appearance.revealing && e.appearance.value == 0. {
                e.appearance.begin(duration)
            }
        }
        if !animate {
            self.resize.snap(1.);
            self.entries.retain(|e| !e.leaving)
        }
    }
    pub fn is_running(&self) -> bool {
        [
            &self.resize,
            &self.length_cells,
            &self.length_gaps,
            &self.section_cells,
            &self.trailing,
        ]
        .into_iter()
        .any(|t| t.active)
            || self
                .entries
                .iter()
                .any(|e| e.cells.active || e.gaps.active || e.appearance.active)
    }
    pub fn advance(&mut self, now_ms: f64) -> FrameDelta {
        if !now_ms.is_finite() || !self.is_running() {
            return FrameDelta {
                changed: false,
                running: self.is_running(),
            };
        }
        let opening = std::mem::take(&mut self.opening);
        let mut changed = false;
        for t in [
            &mut self.resize,
            &mut self.length_cells,
            &mut self.length_gaps,
            &mut self.section_cells,
            &mut self.trailing,
        ] {
            changed |= t.tick(now_ms, opening)
        }
        for e in &mut self.entries {
            for t in [&mut e.cells, &mut e.gaps, &mut e.appearance] {
                changed |= t.tick(now_ms, opening)
            }
        }
        let before = self.entries.len();
        self.entries.retain(|e| !e.leaving || e.appearance.active);
        changed |= before != self.entries.len();
        FrameDelta {
            changed,
            running: self.is_running(),
        }
    }
}
fn slot_index(mut row: i32, removed: i32, placeholder: i32) -> f64 {
    if removed >= 0 && row > removed {
        row -= 1
    }
    if placeholder >= 0 && row >= placeholder {
        row += 1
    }
    f64::from(row)
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DockMagnification {
    focus: f64,
    radius: f64,
    height: f64,
}
impl DockMagnification {
    pub fn new(focus: f64, amount: f64, peak: f64, slot: f64) -> Self {
        if ![focus, amount, peak, slot].iter().all(|v| v.is_finite())
            || amount <= 0.
            || peak <= 1.
            || slot <= 0.
        {
            return Self::default();
        }
        let radius = 3.5 * slot;
        let half = std::f64::consts::PI * slot / (2. * radius);
        let average = (1. + half.sin() / half) / 2.;
        Self {
            focus,
            radius,
            height: amount.min(1.) * (peak - 1.) / average,
        }
    }
    pub fn is_identity(self) -> bool {
        self.height == 0.
    }
    pub fn expansion(self) -> f64 {
        self.height * self.radius
    }
    pub fn map(self, p: f64) -> f64 {
        if self.is_identity() {
            return p;
        }
        let offset = p - self.focus;
        let r = self.radius;
        let displacement = if offset >= r {
            self.height * r / 2.
        } else if offset <= -r {
            -self.height * r / 2.
        } else {
            self.height
                * (offset / 2.
                    + r / (2. * std::f64::consts::PI) * (std::f64::consts::PI * offset / r).sin())
        };
        p + displacement
    }
}
#[derive(Clone, Debug)]
pub struct DockMagnifier {
    enabled: bool,
    tracking: bool,
    held: bool,
    suppressed: bool,
    pointer: f64,
    offset: f64,
    velocity: f64,
    held_focus: f64,
    progress: f64,
    target: f64,
    last_ms: Option<f64>,
}
impl Default for DockMagnifier {
    fn default() -> Self {
        Self {
            enabled: false,
            tracking: false,
            held: false,
            suppressed: false,
            pointer: 0.,
            offset: 0.,
            velocity: 0.,
            held_focus: 0.,
            progress: 0.,
            target: 0.,
            last_ms: None,
        }
    }
}
impl DockMagnifier {
    pub fn set_enabled(&mut self, enabled: bool) -> bool {
        if self.enabled == enabled {
            return false;
        }
        self.enabled = enabled;
        if !enabled {
            self.tracking = false;
            self.held = false;
            self.suppressed = false;
            self.offset = 0.;
            self.velocity = 0.;
            self.progress = 0.;
            self.target = 0.;
            self.last_ms = None;
        }
        true
    }
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }
    pub fn is_tracking(&self) -> bool {
        self.tracking
    }
    pub fn is_held(&self) -> bool {
        self.held
    }
    pub fn is_suppressed(&self) -> bool {
        self.suppressed
    }
    pub fn amount(&self) -> f64 {
        self.progress * self.progress * (3. - 2. * self.progress)
    }
    pub fn focus(&self) -> f64 {
        if self.held {
            self.held_focus
        } else {
            self.pointer + self.offset
        }
    }
    pub fn track(&mut self, along: f64) -> bool {
        if !along.is_finite()
            || !self.enabled
            || self.held
            || self.suppressed
            || (self.tracking && along == self.pointer)
        {
            return false;
        }
        let was_moving = self.is_moving();
        if !self.tracking {
            self.offset = if self.amount() > 0. {
                self.focus() - along
            } else {
                0.
            };
            self.velocity = 0.;
            self.tracking = true
        }
        self.pointer = along;
        self.update_target();
        self.rebase_clock_at_rest_boundary(was_moving);
        true
    }
    pub fn leave(&mut self) -> bool {
        if !self.tracking || self.held || self.suppressed {
            return false;
        }
        let was_moving = self.is_moving();
        self.tracking = false;
        self.freeze_focus();
        self.update_target();
        self.rebase_clock_at_rest_boundary(was_moving);
        true
    }
    pub fn set_held(&mut self, held: bool) -> bool {
        if held == self.held || !self.enabled {
            return false;
        }
        let was_moving = self.is_moving();
        if held {
            self.held_focus = self.focus();
            self.held = true;
            self.rebase_clock_at_rest_boundary(was_moving);
            return true;
        }
        self.held = false;
        self.tracking = false;
        self.pointer = self.held_focus;
        self.offset = 0.;
        self.velocity = 0.;
        self.update_target();
        self.rebase_clock_at_rest_boundary(was_moving);
        true
    }
    pub fn set_suppressed(&mut self, suppressed: bool) -> bool {
        if suppressed == self.suppressed || !self.enabled {
            return false;
        }
        let was_moving = self.is_moving();
        self.suppressed = suppressed;
        if suppressed {
            self.tracking = false;
            self.freeze_focus()
        }
        self.update_target();
        self.rebase_clock_at_rest_boundary(was_moving);
        true
    }
    fn rebase_clock_at_rest_boundary(&mut self, was_moving: bool) {
        // A held or suppressed transition can park the frame source before
        // advance() gets a chance to reset the clock. Never charge that idle
        // wall time to the next motion; a continuously moving spring keeps
        // its real elapsed time.
        if !was_moving || !self.is_moving() {
            self.stop();
        }
    }
    fn freeze_focus(&mut self) {
        self.pointer = self.focus();
        self.offset = 0.;
        self.velocity = 0.
    }
    fn update_target(&mut self) {
        if !self.held {
            self.target = f64::from(self.enabled && self.tracking && !self.suppressed)
        }
    }
    pub fn is_moving(&self) -> bool {
        self.progress != self.target || (!self.held && (self.offset != 0. || self.velocity != 0.))
    }
    pub fn stop(&mut self) {
        self.last_ms = None;
    }
    pub fn advance(&mut self, now_ms: f64) -> FrameDelta {
        if !now_ms.is_finite() {
            return FrameDelta {
                changed: false,
                running: self.is_moving(),
            };
        }
        if !self.is_moving() {
            self.stop();
            return FrameDelta::default();
        }
        let now_ms = self.last_ms.map_or(now_ms, |last| last.max(now_ms));
        let old = (self.progress, self.focus());
        // The progress ramp and critically damped spring are evaluated in
        // real time. Clamping elapsed to a 60-Hz frame stretches the motion
        // on slower displays and whenever the compositor misses a callback.
        let elapsed = self
            .last_ms
            .map_or(FRAME_MS, |last| (now_ms - last).max(0.));
        self.last_ms = Some(now_ms);
        let step = elapsed / 140.;
        self.progress = if self.target > self.progress {
            self.target.min(self.progress + step)
        } else {
            self.target.max(self.progress - step)
        };
        if !self.held {
            let rate = 6.64 / 0.12;
            let seconds = elapsed / 1000.;
            let error = self.offset;
            let drive = self.velocity + rate * error;
            let decay = (-rate * seconds).exp();
            self.offset = (error + drive * seconds) * decay;
            self.velocity = (self.velocity - rate * drive * seconds) * decay;
            if self.offset.abs() < 0.01 && self.velocity.abs() < 0.01 * rate {
                self.offset = 0.;
                self.velocity = 0.;
            }
        }
        let running = self.is_moving();
        if !running {
            self.stop()
        }
        FrameDelta {
            changed: old != (self.progress, self.focus()),
            running,
        }
    }
}
#[derive(Clone, Debug, Default)]
pub struct LaunchBounce {
    start: Option<f64>,
    running: bool,
    lift: f64,
}
fn bezier(x: f64) -> f64 {
    let at = |p1: f64, p2: f64, t: f64| {
        let u = 1. - t;
        3. * u * u * t * p1 + 3. * u * t * t * p2 + t * t * t
    };
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..40 {
        let mid = (lo + hi) / 2.;
        if at(0.5, 0.3, mid) < x {
            lo = mid
        } else {
            hi = mid
        }
    }
    at(0., 1., (lo + hi) / 2.)
}
impl LaunchBounce {
    pub fn start(&mut self) -> bool {
        if self.running {
            return false;
        }
        self.start = None;
        self.running = true;
        true
    }
    pub fn is_running(&self) -> bool {
        self.running
    }
    pub fn lift(&self) -> f64 {
        self.lift
    }
    pub fn advance(&mut self, now_ms: f64) -> FrameDelta {
        if !self.running || !now_ms.is_finite() {
            return FrameDelta {
                changed: false,
                running: self.running,
            };
        }
        let start = *self.start.get_or_insert(now_ms - FRAME_MS);
        let t = (now_ms - start).max(0.);
        let old = self.lift;
        self.lift = if t < 300. {
            1. - (1. - t / 300.).powi(3)
        } else if t < 670. {
            1. - bezier((t - 300.) / 370.)
        } else {
            self.running = false;
            0.
        };
        FrameDelta {
            changed: old != self.lift,
            running: self.running,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Direction {
    Left,
    #[default]
    Bottom,
    Right,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DockStyle {
    #[default]
    Floating,
    Docked,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Visibility {
    #[default]
    AlwaysShow,
    AlwaysHide,
    IntellHide,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DockOptions {
    pub direction: Direction,
    pub style: DockStyle,
    pub visibility: Visibility,
    pub icon_size: i32,
    pub edge_margins: i32,
    pub magnified_icon_size: i32,
    pub radius_fraction: Option<f64>,
}
impl Default for DockOptions {
    fn default() -> Self {
        Self {
            direction: Direction::Bottom,
            style: DockStyle::Floating,
            visibility: Visibility::AlwaysShow,
            icon_size: 54,
            edge_margins: 10,
            magnified_icon_size: 0,
            radius_fraction: None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reservation {
    Fixed(i32),
    Dynamic(i32),
}
impl DockOptions {
    pub fn edge_gap(self) -> i32 {
        if self.style == DockStyle::Docked {
            0
        } else {
            self.edge_margins.max(0) / 2
        }
    }
    pub fn magnification(self) -> bool {
        self.magnified_icon_size > 0
    }
    pub fn reservation(self, m: DockMetrics) -> Reservation {
        let thickness = m.thickness() + self.edge_gap() + 1;
        match self.visibility {
            Visibility::AlwaysShow => Reservation::Fixed(thickness),
            Visibility::AlwaysHide => Reservation::Fixed(0),
            Visibility::IntellHide => Reservation::Dynamic(thickness),
        }
    }
}
/// Unmagnified thickness supplied to the compositor. Independent of menus,
/// temporary magnification and visibility policy.
pub fn fixed_reservation(options: DockOptions, metrics: DockMetrics) -> i32 {
    metrics.thickness() + options.edge_gap() + 1
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DockMetrics {
    pub icon_size: i32,
    pub icon_gap: i32,
    pub length_padding: i32,
    pub outer_padding: i32,
    pub dot_gap: i32,
    pub dot_size: i32,
    pub edge_padding: i32,
}
impl Default for DockMetrics {
    fn default() -> Self {
        Self::for_icon_size(54)
    }
}
impl DockMetrics {
    pub const BASE_ICON_SIZE: i32 = 54;
    pub fn for_icon_size(size: i32) -> Self {
        let size = size.clamp(1, 1_000_000);
        let scaled = |v: i32| ((f64::from(v) * f64::from(size) / 54. + 0.5).floor() as i32).max(1);
        Self {
            icon_size: size,
            icon_gap: scaled(16),
            length_padding: scaled(16),
            outer_padding: scaled(16),
            dot_gap: scaled(8),
            dot_size: scaled(4),
            edge_padding: scaled(4),
        }
    }
    pub fn thickness(self) -> i32 {
        self.edge_padding + self.dot_size + self.dot_gap + self.icon_size + self.outer_padding
    }
    pub fn section_extent(self) -> i32 {
        (f64::from(self.icon_gap) * 1.5 + 0.5).floor() as i32
    }
    pub fn pitch(self) -> i32 {
        self.icon_size + self.icon_gap
    }
    pub fn dot_area_size(self) -> i32 {
        self.edge_padding + self.dot_size + self.dot_gap
    }
    pub fn bounce_height(self) -> i32 {
        (f64::from(self.icon_size) * 0.35 + 0.5).floor() as i32
    }
    pub fn bounce_room(self) -> i32 {
        (self.bounce_height() - self.outer_padding).max(0)
    }
    pub fn end_room(self) -> i32 {
        (f64::from(self.pitch()) * 0.8).ceil() as i32
    }
    pub fn length(self, count: i32) -> i32 {
        (i64::from(self.length_padding) * 2
            + i64::from(count.max(0)) * i64::from(self.icon_size)
            + i64::from((count - 1).max(0)) * i64::from(self.icon_gap))
        .min(i64::from(i32::MAX)) as i32
    }
    pub fn fit(requested: i32, bound: Option<i32>, count: i32, separators: i32, gap: i32) -> Self {
        let Some(bound) = bound else {
            return Self::for_icon_size(requested);
        };
        let mut size = requested.clamp(1, bound.max(1));
        // Monotonic nearest rounding of all source metric terms permits
        // binary search, avoiding unbounded work for corrupt settings.
        let fit = |s: i32| {
            let m = Self::for_icon_size(s);
            let room = gap.max(m.end_room());
            i64::from(m.length(count)) + i64::from(separators) * i64::from(m.section_extent())
                <= i64::from(bound) - 2 * i64::from(room)
        };
        let mut lo = 1;
        let mut hi = size;
        while lo < hi {
            let mid = lo + (hi - lo + 1) / 2;
            if fit(mid) { lo = mid } else { hi = mid - 1 }
        }
        size = lo;
        Self::for_icon_size(size)
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
struct DrawnMetrics {
    icon_size: f64,
    icon_gap: f64,
    length_padding: f64,
    outer_padding: f64,
    dot_gap: f64,
    dot_size: f64,
    edge_padding: f64,
    separator_extent: f64,
    thickness: f64,
}
impl From<DockMetrics> for DrawnMetrics {
    fn from(m: DockMetrics) -> Self {
        Self {
            icon_size: f64::from(m.icon_size),
            icon_gap: f64::from(m.icon_gap),
            length_padding: f64::from(m.length_padding),
            outer_padding: f64::from(m.outer_padding),
            dot_gap: f64::from(m.dot_gap),
            dot_size: f64::from(m.dot_size),
            edge_padding: f64::from(m.edge_padding),
            separator_extent: f64::from(m.section_extent()),
            thickness: f64::from(m.thickness()),
        }
    }
}
impl DrawnMetrics {
    fn blend(self, to: Self, t: f64) -> Self {
        let mix = |a: f64, b: f64| a + (b - a) * t;
        Self {
            icon_size: mix(self.icon_size, to.icon_size),
            icon_gap: mix(self.icon_gap, to.icon_gap),
            length_padding: mix(self.length_padding, to.length_padding),
            outer_padding: mix(self.outer_padding, to.outer_padding),
            dot_gap: mix(self.dot_gap, to.dot_gap),
            dot_size: mix(self.dot_size, to.dot_size),
            edge_padding: mix(self.edge_padding, to.edge_padding),
            separator_extent: mix(self.separator_extent, to.separator_extent),
            thickness: mix(self.thickness, to.thickness),
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RectI {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}
impl RectI {
    pub const fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
    pub fn right(self) -> i32 {
        self.x.saturating_add(self.width)
    }
    pub fn bottom(self) -> i32 {
        self.y.saturating_add(self.height)
    }
    pub fn valid(self) -> bool {
        self.width > 0 && self.height > 0
    }
    pub fn contains(self, x: i32, y: i32) -> bool {
        self.valid() && x >= self.x && y >= self.y && x < self.right() && y < self.bottom()
    }
    fn intersect(self, o: Self) -> Option<Self> {
        let x = self.x.max(o.x);
        let y = self.y.max(o.y);
        let r = Self::new(
            x,
            y,
            self.right().min(o.right()) - x,
            self.bottom().min(o.bottom()) - y,
        );
        r.valid().then_some(r)
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RectF {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}
impl RectF {
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
    pub fn right(self) -> f64 {
        self.x + self.width
    }
    pub fn bottom(self) -> f64 {
        self.y + self.height
    }
    pub fn valid(self) -> bool {
        [self.x, self.y, self.width, self.height]
            .iter()
            .all(|v| v.is_finite())
            && self.width > 0.
            && self.height > 0.
    }
}
impl From<RectI> for RectF {
    fn from(r: RectI) -> Self {
        Self::new(
            f64::from(r.x),
            f64::from(r.y),
            f64::from(r.width),
            f64::from(r.height),
        )
    }
}
pub fn device_step(scale: f64) -> i32 {
    if !scale.is_finite() || scale <= 0. {
        return 1;
    }
    (1..=8)
        .find(|&step| {
            let px = f64::from(step) * scale;
            (px - px.round()).abs() < 1e-6
        })
        .unwrap_or(1)
}
pub fn place(position: f64, rest: f64, scale: f64) -> f64 {
    let ratio = if scale.is_finite() && scale > 0. {
        scale
    } else {
        1.
    };
    rest + ((position - rest) * ratio).round() / ratio
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SlotGeometry {
    pub slot: RectF,
    pub base_icon: RectF,
    pub icon: RectF,
    pub dot: RectF,
    pub magnification: f64,
    pub raster_size: i32,
    pub base_size: i32,
    pub presentation_scale: f64,
}
impl SlotGeometry {
    /// Artwork scales around the magnified icon's own center, without
    /// shifting the base-position dot. Bounce offsets snap in device pixels.
    pub fn artwork(self, direction: Direction, reveal: f64, lift: f64, scale: f64) -> RectF {
        let s = reveal.clamp(0., 2.) * self.presentation_scale;
        let cx = self.icon.x + self.icon.width / 2.;
        let cy = self.icon.y + self.icon.height / 2.;
        let w = self.icon.width * s;
        let h = self.icon.height * s;
        let mut r = RectF::new(cx - w / 2., cy - h / 2., w, h);
        let lift = place(
            lift * f64::from(DockMetrics::for_icon_size(self.base_size).bounce_height()),
            0.,
            scale,
        );
        match direction {
            Direction::Left => r.x += lift,
            Direction::Right => r.x -= lift,
            Direction::Bottom => r.y -= lift,
        }
        r
    }
}
#[derive(Clone, Debug)]
pub struct DockGeometry {
    pub window: RectI,
    pub rest_panel: RectI,
    pub drawn_panel: RectI,
    pub corner_radius: f64,
    pub divider: Option<RectF>,
    pub trailing_divider: Option<(RectF, f64)>,
    pub field: DockMagnification,
    pub reservation: Reservation,
    pub trash: SlotGeometry,
    options: DockOptions,
    metrics: DockMetrics,
    drawn: DrawnMetrics,
    scale: f64,
    start: f64,
    settled_start: f64,
    minimized_start: f64,
    settled_minimized_start: f64,
}
impl DockGeometry {
    pub fn metrics(&self) -> DockMetrics {
        self.metrics
    }
    pub fn glass_rect(&self, bevel: f64) -> RectI {
        let mut r = self.drawn_panel;
        if self.options.style == DockStyle::Docked {
            let radius = self
                .corner_radius
                .min(f64::from(r.width.min(r.height)) / 2.);
            let extend = radius
                .max(if bevel.is_finite() { bevel.max(0.) } else { 0. })
                .ceil() as i32;
            match self.options.direction {
                Direction::Left => {
                    r.x -= extend;
                    r.width += extend
                }
                Direction::Right => r.width += extend,
                Direction::Bottom => r.height += extend,
            }
        }
        r
    }
    pub fn input_band(&self, tracking: bool) -> Vec<RectI> {
        let mut r = self.rest_panel;
        let reach = if tracking && self.options.magnification() {
            (self.options.magnified_icon_size - self.metrics.icon_size).max(0)
        } else {
            0
        };
        let gap = match self.options.direction {
            Direction::Bottom => RectI::new(
                r.x,
                r.y + r.height / 2,
                r.width,
                self.window.height - r.y - r.height / 2,
            ),
            Direction::Left => RectI::new(0, r.y, r.x + r.width / 2, r.height),
            Direction::Right => RectI::new(
                r.x + r.width / 2,
                r.y,
                self.window.width - r.x - r.width / 2,
                r.height,
            ),
        };
        match self.options.direction {
            Direction::Bottom => {
                r.y -= reach;
                r.height += reach
            }
            Direction::Left => r.width += reach,
            Direction::Right => {
                r.x -= reach;
                r.width += reach
            }
        }
        let radius = self
            .corner_radius
            .min(f64::from(r.width.min(r.height)) / 2.)
            .max(0.);
        let mut result = Vec::<RectI>::new();
        let surface = RectI::new(0, 0, self.window.width, self.window.height);
        for row in 0..r.height.max(0) {
            let centre = f64::from(row) + 0.5;
            let dy = if centre < radius {
                radius - centre
            } else if centre > f64::from(r.height) - radius {
                centre - (f64::from(r.height) - radius)
            } else {
                0.
            };
            let inset = if dy > 0. {
                (radius - (radius * radius - dy * dy).max(0.).sqrt()).round() as i32
            } else {
                0
            };
            if let Some(row) =
                RectI::new(r.x + inset, r.y + row, r.width - 2 * inset, 1).intersect(surface)
            {
                if let Some(last) = result.last_mut()
                    && last.x == row.x
                    && last.width == row.width
                    && last.bottom() == row.y
                {
                    last.height += 1;
                } else {
                    result.push(row);
                }
            }
        }
        if let Some(gap) = gap.intersect(surface) {
            result.push(gap)
        }
        result
    }
    fn along(&self, position: f64, target: f64) -> f64 {
        let layout_origin = self.start + self.drawn.length_padding;
        let settled = self.settled_start + f64::from(self.metrics.length_padding);
        place(layout_origin + position, settled + target, self.scale) - layout_origin
    }
    fn item(&self, position: f64, target: f64) -> SlotGeometry {
        let m = self.metrics;
        let d = self.drawn;
        let gap = f64::from(self.options.edge_gap());
        let base = f64::from(m.icon_size);
        let item_growth = (d.icon_size - base) / 2.;
        let pos = self.along(position, target) + item_growth;
        let start = self.start + d.length_padding + pos - d.icon_gap / 2.;
        let pitch = base + d.icon_gap;
        let across = if self.options.direction == Direction::Left {
            gap + d.edge_padding + d.dot_size + d.dot_gap
        } else {
            d.outer_padding + d.thickness.round() - d.thickness
        };
        let along0 = self.field.map(start);
        let along1 = self.field.map(start + pitch);
        let length = along1 - along0;
        let mut mag = (length - d.icon_gap) / base;
        if (mag - 1.).abs() < 1e-9 {
            mag = 1.
        }
        let centre = (along0 + along1) / 2.;
        let reach = if self.options.magnification() {
            f64::from((MAX_MAGNIFIED - m.icon_size).max(0))
        } else {
            0.
        };
        let thickness = d.thickness.round();
        let rest = RectF::from(self.rest_panel);
        let (slot, base_icon) = match self.options.direction {
            Direction::Bottom => (
                RectF::new(along0, rest.y - reach, length, thickness + gap + reach),
                RectF::new(centre - base / 2., rest.y + across, base, base),
            ),
            Direction::Left => (
                RectF::new(rest.x - gap, along0, thickness + gap + reach, length),
                RectF::new(rest.x - gap + across, centre - base / 2., base, base),
            ),
            Direction::Right => (
                RectF::new(rest.x - reach, along0, thickness + gap + reach, length),
                RectF::new(rest.x + across, centre - base / 2., base, base),
            ),
        };
        let size = base * mag;
        let icon = match self.options.direction {
            Direction::Bottom => {
                RectF::new(centre - size / 2., base_icon.bottom() - size, size, size)
            }
            Direction::Left => RectF::new(base_icon.x, centre - size / 2., size, size),
            Direction::Right => {
                RectF::new(base_icon.right() - size, centre - size / 2., size, size)
            }
        };
        let dot = f64::from(m.dot_size);
        let dg = f64::from(m.dot_gap);
        let dot = match self.options.direction {
            Direction::Bottom => RectF::new(centre - dot / 2., base_icon.bottom() + dg, dot, dot),
            Direction::Left => RectF::new(base_icon.x - dg - dot, centre - dot / 2., dot, dot),
            Direction::Right => RectF::new(base_icon.right() + dg, centre - dot / 2., dot, dot),
        };
        SlotGeometry {
            slot,
            base_icon,
            icon,
            dot,
            magnification: mag,
            raster_size: if mag > 1. {
                self.options.magnified_icon_size.max(m.icon_size)
            } else {
                m.icon_size
            },
            base_size: m.icon_size,
            presentation_scale: d.icon_size / f64::from(m.icon_size),
        }
    }
    pub fn application_slot(&self, apps: &DockPresentation, e: &Entry) -> Option<SlotGeometry> {
        (!e.leaving && e.row >= 0).then(|| self.item(apps.position(e), apps.target_position(e)))
    }
    pub fn minimized_slot(&self, min: &DockPresentation, e: &Entry) -> Option<SlotGeometry> {
        (!e.leaving && e.row >= 0).then(|| {
            self.item(
                self.minimized_start + min.position(e),
                self.settled_minimized_start + min.target_position(e),
            )
        })
    }
    pub fn trash_slot(&self) -> SlotGeometry {
        self.trash
    }
}
#[derive(Clone, Debug)]
pub struct DockLayout {
    pub metrics: DockMetrics,
    drawn: DrawnMetrics,
    from_metrics: DrawnMetrics,
    from_ends: Option<f64>,
    resting_length: Option<f64>,
    resting_surface: f64,
    from_length: f64,
    bias: f64,
    from_bias: f64,
    to_bias: f64,
}
impl Default for DockLayout {
    fn default() -> Self {
        let metrics = DockMetrics::default();
        let drawn = metrics.into();
        Self {
            metrics,
            drawn,
            from_metrics: drawn,
            from_ends: None,
            resting_length: None,
            resting_surface: 0.,
            from_length: 0.,
            bias: 0.,
            from_bias: 0.,
            to_bias: 0.,
        }
    }
}
impl DockLayout {
    pub fn new(metrics: DockMetrics) -> Self {
        let drawn = metrics.into();
        Self {
            metrics,
            drawn,
            from_metrics: drawn,
            ..Self::default()
        }
    }
    #[allow(clippy::too_many_arguments)] // Mirrors the two source presentations and explicit animation policy.
    pub fn update_metrics(
        &mut self,
        options: DockOptions,
        bound: Option<i32>,
        pinned: usize,
        drop_gap: bool,
        apps: &mut DockPresentation,
        min: &mut DockPresentation,
        animate: bool,
    ) -> bool {
        let count = apps
            .keys
            .len()
            .saturating_add(min.keys.len())
            .saturating_add(1)
            .saturating_add(usize::from(drop_gap))
            .min(i32::MAX as usize) as i32;
        let separators = if apps.keys.len() > pinned { 2 } else { 1 };
        let m = DockMetrics::fit(
            options.icon_size,
            bound,
            count,
            separators,
            options.edge_gap(),
        );
        let animate = animate && apps.animations_enabled();
        let changed = m != self.metrics;
        if changed {
            self.from_ends = animate
                .then(|| f64::from(self.metrics.icon_size + 2 * self.metrics.length_padding));
            self.from_metrics = if animate { self.drawn } else { m.into() };
            self.metrics = m;
            apps.set_pitch(f64::from(m.pitch()), animate);
            min.set_pitch(f64::from(m.pitch()), animate);
            apps.set_item_size(f64::from(m.icon_size));
            min.set_item_size(f64::from(m.icon_size));
        } else if !animate {
            self.from_ends = None;
            self.from_metrics = m.into();
        }
        let section_changed = apps.set_section(
            pinned.min(apps.keys.len()) as i32,
            f64::from(m.section_extent()),
            animate,
        );
        changed || section_changed
    }
    pub fn rest_window_thickness(&self) -> i32 {
        let m = DockMetrics::for_icon_size(
            self.metrics
                .icon_size
                .max(self.from_metrics.icon_size.ceil() as i32),
        );
        m.thickness() + m.bounce_room()
    }
    pub fn window_thickness(&self, options: DockOptions) -> i32 {
        if !options.magnification() {
            return self.rest_window_thickness();
        }
        let m = DockMetrics::for_icon_size(
            self.metrics
                .icon_size
                .max(self.from_metrics.icon_size.ceil() as i32),
        );
        self.rest_window_thickness().max(
            m.dot_area_size()
                + m.icon_size.max(MAX_MAGNIFIED)
                + m.outer_padding.max(m.bounce_height()),
        )
    }
    pub fn window_across(&self, options: DockOptions, scale: f64, thickness: i32) -> i32 {
        let step = device_step(scale);
        (thickness + options.edge_gap() + step - 1) / step * step
    }
    pub fn window_rect(
        &self,
        options: DockOptions,
        screen: RectI,
        work: RectI,
        scale: f64,
    ) -> Option<RectI> {
        if !screen.valid() || !work.valid() {
            return None;
        }
        let step = device_step(scale);
        let margins = if options.magnification() {
            0
        } else {
            options.edge_gap() / step * step
        };
        let length = if options.direction == Direction::Bottom {
            screen.width
        } else {
            work.height
        } - 2 * margins;
        let across = self.window_across(options, scale, self.window_thickness(options));
        let r = match options.direction {
            Direction::Bottom => RectI::new(
                screen.x + (screen.width - length) / 2,
                screen.bottom() - across,
                length,
                across,
            ),
            Direction::Left => RectI::new(
                screen.x,
                work.y + (work.height - length) / 2,
                across,
                length,
            ),
            Direction::Right => RectI::new(
                screen.right() - across,
                work.y + (work.height - length) / 2,
                across,
                length,
            ),
        };
        r.valid().then_some(r)
    }
    pub fn geometry(
        &mut self,
        options: DockOptions,
        window: RectI,
        scale: f64,
        apps: &DockPresentation,
        min: &DockPresentation,
        magnifier: &DockMagnifier,
    ) -> Option<DockGeometry> {
        if !window.valid() {
            return None;
        }
        let m = self.metrics;
        let bottom = options.direction == Direction::Bottom;
        let surface = f64::from(if bottom { window.width } else { window.height });
        let resize = apps.resize_progress();
        let end_target = f64::from(m.icon_size + 2 * m.length_padding);
        let ends = self
            .from_ends
            .map_or(end_target, |from| from + (end_target - from) * resize);
        let minimized_start = apps.length() + apps.trailing_extent();
        let settled_minimized_start = apps.target_length() + apps.target_trailing_extent();
        let length = minimized_start + min.length() + ends;
        let resting = settled_minimized_start + min.target_length() + end_target;
        if resting <= 0. || length <= 0. {
            return None;
        }
        let settled_start = ((surface - resting) / 2.).floor();
        let to_bias = settled_start - (surface - resting) / 2.;
        if self.resting_length != Some(resting) || self.resting_surface != surface {
            self.from_length = length;
            self.from_bias = if self.resting_length.is_none() {
                to_bias
            } else {
                self.bias
            };
            self.to_bias = to_bias;
            self.resting_length = Some(resting);
            self.resting_surface = surface;
        }
        let distance = resting - self.from_length;
        let progress = if resize < 1. {
            resize
        } else if distance.abs() < 1e-9 {
            1.
        } else {
            ((length - self.from_length) / distance).clamp(0., 1.)
        };
        self.bias = self.from_bias + (self.to_bias - self.from_bias) * progress;
        let start = (surface - length) / 2. + self.bias;
        if resize >= 1. {
            self.from_ends = None;
        }
        self.drawn = self.from_metrics.blend(m.into(), resize);
        if resize >= 1. {
            self.from_metrics = m.into();
        }
        let d = self.drawn;
        let thick = d.thickness.round() as i32;
        let start_i = (start + 0.5).floor() as i32;
        let end_i = (start + length + 0.5).floor() as i32;
        let gap = options.edge_gap();
        let far_side = if bottom { window.height } else { window.width } - gap;
        let panel = if bottom {
            RectI::new(start_i, far_side - thick, end_i - start_i, thick)
        } else {
            RectI::new(
                if options.direction == Direction::Left {
                    gap
                } else {
                    far_side - thick
                },
                start_i,
                thick,
                end_i - start_i,
            )
        };
        let slots_start = start + d.length_padding - d.icon_gap / 2.;
        let slots_end = start + length - d.length_padding + d.icon_gap / 2.;
        let field = if magnifier.amount() > 0. && d.icon_size > 0. && slots_end > slots_start {
            let peak = d.icon_size.max(f64::from(options.magnified_icon_size)) / d.icon_size;
            let slot_peak = (peak * f64::from(m.icon_size) + d.icon_gap)
                / (f64::from(m.icon_size) + d.icon_gap);
            DockMagnification::new(
                magnifier.focus().clamp(slots_start, slots_end),
                magnifier.amount(),
                slot_peak,
                f64::from(m.icon_size) + d.icon_gap,
            )
        } else {
            DockMagnification::default()
        };
        let mut drawn_panel = panel;
        if !field.is_identity() {
            let l = (field.map(slots_start) - (slots_start - f64::from(start_i))).round() as i32;
            let r = (field.map(slots_end) + (f64::from(end_i) - slots_end)).round() as i32;
            if bottom {
                drawn_panel.x = l;
                drawn_panel.width = r - l
            } else {
                drawn_panel.y = l;
                drawn_panel.height = r - l
            }
        }
        let across = f64::from(thick);
        let docked = options.style == DockStyle::Docked;
        let corner_radius = match options
            .radius_fraction
            .filter(|v| v.is_finite() && *v >= 0.)
        {
            Some(r) => across * r * if docked { 20.0 / 28.0 } else { 1.0 },
            None => across * if docked { 20.0 } else { 28.0 } / 86.0,
        };
        let placeholder = SlotGeometry {
            slot: RectF::default(),
            base_icon: RectF::default(),
            icon: RectF::default(),
            dot: RectF::default(),
            magnification: 1.,
            raster_size: m.icon_size,
            base_size: m.icon_size,
            presentation_scale: d.icon_size / f64::from(m.icon_size),
        };
        let mut g = DockGeometry {
            window,
            rest_panel: panel,
            drawn_panel,
            corner_radius,
            divider: None,
            trailing_divider: None,
            field,
            reservation: options.reservation(m),
            trash: placeholder,
            options,
            metrics: m,
            drawn: d,
            scale: if scale.is_finite() && scale > 0. {
                scale
            } else {
                1.
            },
            start,
            settled_start,
            minimized_start,
            settled_minimized_start,
        };
        g.trash = g.item(
            minimized_start + min.length(),
            settled_minimized_start + min.target_length(),
        );
        let line_length = (f64::from(thick) * 48. / 86.).round();
        let line_across = ((f64::from(thick) - line_length) / 2.).round();
        let middle = (d.separator_extent - d.icon_gap) / 2. - 0.5;
        let line = |position: f64, target: f64| {
            let pos = g
                .field
                .map(g.start + g.drawn.length_padding + g.along(position, target));
            if bottom {
                RectF::new(pos, f64::from(panel.y) + line_across, 1., line_length)
            } else {
                RectF::new(f64::from(panel.x) + line_across, pos, line_length, 1.)
            }
        };
        let divider = line(
            apps.section_position() + middle,
            apps.target_section_position() + middle,
        );
        let extent = apps.trailing_extent();
        let opacity = if d.separator_extent > 2. {
            0.8 * ((extent - 2.) / (d.separator_extent - 2.)).clamp(0., 1.)
        } else {
            0.
        };
        let trailing = (opacity > 0.).then(|| {
            (
                line(
                    apps.length() + middle * extent / d.separator_extent,
                    apps.target_length()
                        + middle * apps.target_trailing_extent() / f64::from(m.section_extent()),
                ),
                opacity,
            )
        });
        g.divider = Some(divider);
        g.trailing_divider = trailing;
        Some(g)
    }
}

/// Pure source slide, only when the platform owner has supplied an explicit
/// target offset. The Dock cannot infer or authorize fullscreen/auto-hide.
#[derive(Clone, Debug, Default)]
pub struct VisibilitySlide {
    value: f64,
    from: f64,
    to: f64,
    start: Option<f64>,
    running: bool,
}
impl VisibilitySlide {
    pub fn offset(&self) -> f64 {
        self.value
    }
    pub fn is_running(&self) -> bool {
        self.running
    }
    pub fn retarget(&mut self, offset: f64, animate: bool) -> bool {
        if !offset.is_finite() || offset == self.to {
            return false;
        }
        self.from = self.value;
        self.to = offset;
        self.start = None;
        self.running = animate && self.value != offset;
        if !self.running {
            self.value = offset
        }
        true
    }
    pub fn advance(&mut self, now: f64) -> FrameDelta {
        if !self.running || !now.is_finite() {
            return FrameDelta {
                changed: false,
                running: self.running,
            };
        }
        let start = *self.start.get_or_insert(now);
        let t = ((now - start) / 200.).clamp(0., 1.);
        let v = self.from + ((self.to - self.from) * (1. - (1. - t).powi(3))).round();
        let changed = self.value != v;
        self.value = v;
        self.running = t < 1.;
        FrameDelta {
            changed,
            running: self.running,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn keys(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| (*s).to_owned()).collect()
    }
    fn settle(p: &mut DockPresentation, now: f64) {
        for i in 0..60 {
            if !p.is_running() {
                return;
            }
            p.advance(now + 16. * f64::from(i));
        }
        assert!(!p.is_running());
    }
    fn model() -> DockPresentation {
        let mut p = DockPresentation::default();
        p.set_keys(&keys(&["a", "b", "c"]));
        p.set_section(2, 24., false);
        p
    }
    #[test]
    fn source_metrics_and_device_steps() {
        let m = DockMetrics::default();
        assert_eq!(
            (
                m.pitch(),
                m.thickness(),
                m.dot_area_size(),
                m.section_extent(),
                m.bounce_height(),
                m.bounce_room(),
                m.end_room()
            ),
            (70, 86, 16, 24, 19, 3, 56)
        );
        assert_eq!(
            [
                device_step(1.),
                device_step(1.25),
                device_step(1.5),
                device_step(2.)
            ],
            [1, 4, 2, 1]
        );
        assert_eq!(DockMetrics::for_icon_size(72).thickness(), 114);
        let fitted = DockMetrics::fit(54, Some(280), 4, 1, 5);
        assert!(fitted.icon_size < 54 && fitted.icon_size >= 1);
    }
    #[test]
    fn rest_geometry_reservation_and_magnified_transparent_room() {
        let mut p = model();
        let mut min = DockPresentation::default();
        let mut layout = DockLayout::default();
        let output = RectI::new(0, 0, 1440, 960);
        let work = RectI::new(0, 32, 1440, 928);
        for (scale, across) in [(1., 94), (1.25, 96), (1.5, 94), (2., 94)] {
            let o = DockOptions::default();
            layout.update_metrics(o, Some(1440), 3, false, &mut p, &mut min, false);
            let w = layout.window_rect(o, output, work, scale).unwrap();
            assert_eq!(w.height, across);
            let g = layout
                .geometry(o, w, scale, &p, &min, &DockMagnifier::default())
                .unwrap();
            assert_eq!(g.rest_panel, g.drawn_panel);
            assert_eq!(g.rest_panel.width, 320);
            assert_eq!(g.reservation, Reservation::Fixed(92));
            let o = DockOptions {
                magnified_icon_size: 96,
                ..o
            };
            let w = layout.window_rect(o, output, work, scale).unwrap();
            assert_eq!(w.height, 168);
            let g = layout
                .geometry(o, w, scale, &p, &min, &DockMagnifier::default())
                .unwrap();
            assert_eq!(g.reservation, Reservation::Fixed(92));
            assert_eq!(g.rest_panel.width, 320);
            assert!(
                g.input_band(false)
                    .iter()
                    .any(|r| r.contains(w.width / 2, w.height - 1))
            );
            assert!(!g.input_band(false).iter().any(|r| r.contains(0, 0)));
        }
    }
    #[test]
    fn docked_square_corners_and_clipped_input() {
        for direction in [Direction::Left, Direction::Bottom, Direction::Right] {
            let o = DockOptions {
                direction,
                style: DockStyle::Docked,
                ..Default::default()
            };
            let mut p = model();
            let mut min = DockPresentation::default();
            let mut l = DockLayout::default();
            l.update_metrics(o, Some(928), 3, false, &mut p, &mut min, false);
            let w = l
                .window_rect(
                    o,
                    RectI::new(0, 0, 1440, 960),
                    RectI::new(0, 32, 1440, 928),
                    1.,
                )
                .unwrap();
            let g = l
                .geometry(o, w, 1., &p, &min, &DockMagnifier::default())
                .unwrap();
            let b = g.glass_rect(14.);
            assert_eq!(g.corner_radius, 20.);
            match direction {
                Direction::Left => assert_eq!(b.x, -20),
                Direction::Bottom => assert_eq!(b.bottom(), w.height + 20),
                Direction::Right => assert_eq!(b.right(), w.width + 20),
            }
            assert!(
                g.input_band(false).iter().all(|r| r.x >= 0
                    && r.y >= 0
                    && r.right() <= w.width
                    && r.bottom() <= w.height)
            );
        }
    }
    #[test]
    fn keyed_open_reveal_and_unchanged_snapshots() {
        let mut p = model();
        p.set_animations_enabled(true);
        p.set_opens_for_new_icons(true);
        assert!(p.set_keys(&keys(&["a", "b", "c", "d"])));
        let d = p.entries().iter().find(|e| e.key == "d").unwrap();
        assert_eq!(p.appearance(d), 0.);
        p.advance(100.);
        let first_length = p.length();
        assert!(p.is_running());
        assert!(!p.set_keys(&keys(&["a", "b", "c", "d"])));
        assert_eq!(p.length(), first_length);
        p.advance(180.);
        assert!(p.appearance(p.entries().iter().find(|e| e.key == "d").unwrap()) > 0.);
        settle(&mut p, 200.);
        assert_eq!(p.length(), p.target_length());
        assert_eq!(p.advance(60_000.), FrameDelta::default());
    }
    #[test]
    fn retarget_positions_remain_continuous() {
        let mut p = model();
        p.set_animations_enabled(true);
        p.set_keys(&keys(&["c", "a", "b"]));
        p.advance(16.);
        p.advance(64.);
        let a = p.position(p.entries().iter().find(|e| e.key == "a").unwrap());
        p.set_next_change(300.);
        p.set_keys(&keys(&["b", "c", "a"]));
        assert_eq!(
            p.position(p.entries().iter().find(|e| e.key == "a").unwrap()),
            a
        );
        settle(&mut p, 80.);
        for e in p.entries() {
            assert_eq!(p.position(e), p.target_position(e))
        }
    }
    #[test]
    fn removal_reintroduction_and_reduced_motion() {
        let mut p = model();
        p.set_animations_enabled(true);
        p.set_keys(&keys(&["a", "c"]));
        p.advance(16.);
        assert!(p.entries().iter().any(|e| e.key == "b" && e.leaving));
        p.set_keys(&keys(&["a", "b", "c"]));
        assert_eq!(p.entries().iter().filter(|e| e.key == "b").count(), 2);
        settle(&mut p, 32.);
        assert_eq!(p.entries().iter().filter(|e| e.key == "b").count(), 1);
        p.set_keys(&keys(&["a"]));
        p.set_animations_enabled(false);
        assert_eq!(p.entries().len(), 1);
        assert!(!p.is_running());
    }
    #[test]
    fn drag_placeholder_tracks_key_not_position() {
        let mut p = model();
        p.set_animations_enabled(true);
        assert!(p.begin_drag(1, true));
        assert_eq!(p.removed_row(), 1);
        assert_eq!(p.source_row_for_slot(1), 2);
        assert!(p.set_drop_slot(0, true));
        p.set_keys(&keys(&["b", "a", "c"]));
        assert_eq!(p.dragged_row(), 0);
        assert!(p.end_drag());
        settle(&mut p, 16.);
        assert_eq!(p.placeholder(), -1);
        assert_eq!(p.removed_row(), -1);
        assert!(!p.end_drag());
    }
    #[test]
    fn integrated_magnification_exact_peak_and_monotonic_field() {
        let f = DockMagnification::new(350., 1., (96. + 16.) / (54. + 16.), 70.);
        assert!((f.map(385.) - f.map(315.) - 112.).abs() < 1e-10);
        assert!((f.map(1e3) - f.map(-1e3) - 2e3 - f.expansion()).abs() < 1e-10);
        for i in -10..10 {
            assert!(f.map(f64::from(i)) < f.map(f64::from(i + 1)))
        }
    }
    #[test]
    fn magnifier_hold_leave_and_no_idle_motion() {
        let mut m = DockMagnifier::default();
        assert!(!m.track(100.));
        assert!(m.set_enabled(true));
        assert!(m.track(100.));
        assert!(!m.track(100.));
        for i in 0..20 {
            m.advance(f64::from(i) * 16.);
        }
        assert_eq!(m.amount(), 1.);
        assert!(!m.is_moving());
        assert!(m.set_held(true));
        assert!(!m.track(200.));
        assert!(!m.leave());
        assert!(m.set_held(false));
        for i in 0..20 {
            m.advance(400. + f64::from(i) * 16.);
        }
        assert_eq!(m.amount(), 0.);
        assert_eq!(m.advance(60_000.), FrameDelta::default());
    }
    #[test]
    fn magnifier_uses_monotonic_elapsed_time_at_any_frame_rate() {
        // Vary callback cadence, including a missed frame; the nominal
        // opening/closing progress is a wall-clock duration, not a frame count.
        for cadence in [1000. / 30., 1000. / 60., 1000. / 120., 100.0] {
            let mut m = DockMagnifier::default();
            m.set_enabled(true);
            m.track(100.);
            m.advance(0.);
            let mut now = cadence;
            while now < 140. {
                m.advance(now);
                now += cadence;
            }
            m.advance(140.);
            assert_eq!(m.amount(), 1., "open at {cadence}ms cadence");
            assert!(!m.is_moving());
            assert_eq!(m.advance(500.), FrameDelta::default());
            m.leave();
            m.advance(600.);
            let mut now = 600. + cadence;
            while now < 740. {
                m.advance(now);
                now += cadence;
            }
            m.advance(740.);
            assert_eq!(m.amount(), 0., "close at {cadence}ms cadence");
            assert!(!m.is_moving());
            assert_eq!(m.advance(60_000.), FrameDelta::default());
        }
    }
    #[test]
    fn magnifier_reenter_spring_catches_up_after_missed_frames() {
        let mut m = DockMagnifier::default();
        m.set_enabled(true);
        m.track(100.);
        m.advance(0.);
        m.advance(140.);
        m.leave();
        m.advance(150.);
        m.track(180.);
        // The offset spring is integrated analytically, so a long delayed
        // callback should settle the spring without a fake sequence of frames.
        m.advance(700.);
        assert_eq!(m.focus(), 180.);
        assert!(!m.is_moving());
    }
    #[test]
    fn magnifier_hold_does_not_charge_idle_time_to_release_animation() {
        let mut m = DockMagnifier::default();
        m.set_enabled(true);
        m.track(100.);
        m.advance(0.);
        m.advance(140.);
        m.leave();
        m.advance(150.);
        m.track(180.);
        // Restore progress to 1 while focus is still damping.
        m.advance(170.);
        assert_eq!(m.amount(), 1.);
        assert!(m.is_moving());
        assert!(m.set_held(true));
        assert!(!m.is_moving());
        // No render is requested during the long held idle interval.
        assert!(m.set_held(false));
        m.advance(2_000.);
        assert!(m.amount() > 0. && m.amount() < 1.);
        assert!(m.is_moving());
        m.advance(2_140.);
        assert_eq!(m.amount(), 0.);
        assert!(!m.is_moving());
    }
    #[test]
    fn bounce_finishes_at_rest_without_repeat() {
        let mut b = LaunchBounce::default();
        assert!(b.start());
        assert!(!b.start());
        assert!(b.advance(10.).running);
        assert!(b.lift() > 0.);
        b.advance(300.);
        assert!(b.lift() > 0.9);
        assert!(b.advance(900.).changed);
        assert_eq!(b.lift(), 0.);
        assert_eq!(b.advance(60_000.), FrameDelta::default());
        assert!(b.start());
    }
    #[test]
    fn source_visibility_slide_needs_authoritative_target() {
        let mut s = VisibilitySlide::default();
        assert_eq!(s.advance(10.), FrameDelta::default());
        assert!(s.retarget(89., true));
        s.advance(100.);
        let p = s.advance(200.);
        assert!(p.running && s.offset() > 70. && s.offset() < 89.);
        assert!(s.retarget(0., true));
        s.advance(250.);
        s.advance(450.);
        assert_eq!(s.offset(), 0.);
        assert!(!s.is_running());
        let o = DockOptions {
            visibility: Visibility::IntellHide,
            ..Default::default()
        };
        assert_eq!(
            o.reservation(DockMetrics::default()),
            Reservation::Dynamic(92)
        );
        assert_eq!(fixed_reservation(o, DockMetrics::default()), 92);
    }
}
