// SPDX-License-Identifier: MIT
//! Compositor-owned Overview presentation on the existing GPUI guest queue.
use super::*;
use crate::preferences::OverviewBehavior;
use wayland_client::backend::ObjectId;

#[allow(
    dead_code,
    non_camel_case_types,
    unused_unsafe,
    unused_variables,
    non_upper_case_globals,
    non_snake_case,
    unused_imports,
    missing_docs,
    clippy::all
)]
mod wire {
    use wayland_client;
    use wayland_client::protocol::*;
    pub mod __interfaces {
        use wayland_client::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("protocols/lawn-layer-overview-v1.xml");
    }
    use self::__interfaces::*;
    wayland_scanner::generate_client_code!("protocols/lawn-layer-overview-v1.xml");
}

pub(super) use protocol::LawnLayerOverviewManagerV1 as OverviewManager;
use wire::lawn_layer_overview_manager_v1 as protocol;

#[derive(Default)]
pub(super) struct OverviewState {
    pub(super) names: BTreeSet<u32>,
    pub(super) desired: OverviewBehavior,
    manager: Option<(u32, OverviewManager)>,
    applied: Option<(ObjectId, WlSurface, OverviewBehavior)>,
}
impl OverviewState {
    pub(super) fn reconcile(&mut self, reg: &WlRegistry, qh: &QueueHandle<WireState>) {
        let name = self
            .names
            .first()
            .copied()
            .filter(|_| self.names.len() == 1);
        if self.manager.as_ref().map(|(n, _)| *n) != name {
            self.retire();
            self.manager = name.map(|n| (n, reg.bind(n, 1, qh, ())));
        }
    }
    pub(super) fn retire(&mut self) {
        self.applied = None;
        if let Some((_, manager)) = self.manager.take()
            && manager.is_alive()
        {
            manager.destroy();
        }
    }

    // Role identity (rather than output name, task epoch or a frame counter)
    // changes only when its real protocol role does. Ordinary buffer remap
    // retains server policy; no polling, redraw or repeated requests.
    #[cfg(feature = "native-tasks")]
    pub(super) fn apply(
        &mut self,
        layer: Option<gpui_platform_linux::NativeWaylandLayerSurface>,
    ) -> bool {
        let Some(layer) = layer else {
            return false;
        };
        if !layer.role.is_alive() {
            return false;
        }
        self.apply_role(layer.role.id(), layer.surface)
    }

    #[cfg(any(test, feature = "native-tasks"))]
    pub(super) fn apply_role(&mut self, role: ObjectId, surface: WlSurface) -> bool {
        let Some((_, manager)) = &self.manager else {
            return false;
        };
        if !manager.is_alive() || !surface.is_alive() {
            return false;
        }
        let key = (role, surface, self.desired);
        if self.applied.as_ref() == Some(&key) {
            return false;
        }
        let behavior = match key.2 {
            OverviewBehavior::KeepVisible => protocol::Behavior::KeepVisible,
            OverviewBehavior::Hide => protocol::Behavior::Hide,
        };
        manager.set_behavior(&key.1, behavior);
        self.applied = Some(key);
        true
    }
}
impl Dispatch<OverviewManager, ()> for WireState {
    fn event(
        _: &mut Self,
        _: &OverviewManager,
        _: protocol::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
