// SPDX-License-Identifier: MIT
//! One request generation across all Dock outputs. Superseding a slow Hide or
//! revoking the owning Wayland session prevents its remaining D-Bus sends.
use gpui::{App, Global};
use std::{cell::Cell, rc::Rc};
struct Sequence(Rc<Cell<u64>>);
impl Global for Sequence {}

pub(crate) fn begin(cx: &mut App, epoch: Rc<dyn Fn() -> bool>) -> Rc<dyn Fn() -> bool> {
    if cx.try_global::<Sequence>().is_none() {
        cx.set_global(Sequence(Rc::new(Cell::new(0))));
    }
    let sequence = cx.global::<Sequence>().0.clone();
    let request = sequence.get().wrapping_add(1);
    sequence.set(request);
    Rc::new(move || sequence.get() == request && epoch())
}
