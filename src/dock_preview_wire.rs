// SPDX-License-Identifier: MIT
//! Private, revocable minimized-slot subscriptions on GPUI's owned connection.
use super::*;
use std::{fs::File, os::unix::fs::FileExt, sync::Arc};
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
    use wayland_protocols::ext::foreign_toplevel_list::v1::client::*;
    pub mod __interfaces {
        use wayland_client::protocol::__interfaces::*;
        use wayland_protocols::ext::foreign_toplevel_list::v1::client::__interfaces::*;
        wayland_scanner::generate_interfaces!("protocols/lawn-dock-preview-v1.xml");
    }
    use self::__interfaces::*;
    wayland_scanner::generate_client_code!("protocols/lawn-dock-preview-v1.xml");
}
pub(super) use manager::LawnDockPreviewManagerV1 as PreviewManager;
use wire::{lawn_dock_preview_manager_v1 as manager, lawn_dock_preview_v1 as thumbnail};
type Preview = thumbnail::LawnDockPreviewV1;
#[derive(Default)]
pub(super) struct PreviewState {
    pub(super) names: BTreeSet<u32>,
    manager: Option<(u32, PreviewManager)>,
    slots: BTreeMap<TaskId, (Option<Preview>, Option<Arc<TaskPreview>>)>,
}
impl PreviewState {
    pub(super) fn reconcile(&mut self, reg: &WlRegistry, qh: &QueueHandle<WireState>) {
        let name = self
            .names
            .first()
            .copied()
            .filter(|_| self.names.len() == 1);
        if self.manager.as_ref().map(|(n, _)| *n) == name {
            return;
        }
        self.clear();
        if let Some((_, m)) = self.manager.take() {
            m.destroy();
        }
        self.manager = name.map(|n| (n, reg.bind(n, 1, qh, ())));
    }
    pub(super) fn remove(&mut self, id: TaskId) {
        if let Some((Some(p), _)) = self.slots.remove(&id) {
            p.destroy();
        }
    }
    pub(super) fn clear(&mut self) {
        for (_, (p, _)) in std::mem::take(&mut self.slots) {
            if let Some(p) = p {
                p.destroy();
            }
        }
    }
}
impl Dispatch<PreviewManager, ()> for WireState {
    fn event(
        _: &mut Self,
        _: &PreviewManager,
        _: manager::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
impl Dispatch<Preview, TaskId> for WireState {
    fn event(
        s: &mut Self,
        p: &Preview,
        event: thumbnail::Event,
        id: &TaskId,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if !s.active_scope() {
            return;
        }
        let Some((proxy, image)) = s
            .previews
            .slots
            .get_mut(id)
            .filter(|(proxy, _)| proxy.as_ref() == Some(p))
        else {
            return;
        };
        match event {
            thumbnail::Event::Withdrawn => {
                *image = None;
                s.dirty = true;
            }
            thumbnail::Event::Closed => {
                *image = None;
                if let Some(p) = proxy.take() {
                    p.destroy();
                }
                s.dirty = true;
            }
            thumbnail::Event::Image {
                pixels,
                width,
                height,
            } if image.is_none() && (1..=192).contains(&width) && (1..=192).contains(&height) => {
                let len = (width * height * 4) as usize;
                let f = File::from(pixels);
                use rustix::fs::{SealFlags, fcntl_get_seals};
                let required =
                    SealFlags::SEAL | SealFlags::WRITE | SealFlags::SHRINK | SealFlags::GROW;
                if !fcntl_get_seals(&f).is_ok_and(|flags| flags.contains(required)) {
                    return;
                }

                if !f
                    .metadata()
                    .is_ok_and(|m| m.is_file() && m.len() == len as u64)
                {
                    return;
                }
                let mut bytes = vec![0; len];
                if f.read_exact_at(&mut bytes, 0).is_err() {
                    return;
                }
                let argb = bytes
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|v| u32::from_be_bytes([v[3], v[0], v[1], v[2]]))
                    .collect();
                *image = Some(Arc::new(TaskPreview {
                    width,
                    height,
                    argb,
                }));
                s.dirty = true;
            }
            _ => {}
        }
    }
}
impl DockWire {
    pub(super) fn minimized_previews(
        &mut self,
        surface: &WlSurface,
        output: &str,
        requested: &[TaskId],
    ) -> BTreeMap<TaskId, Arc<TaskPreview>> {
        let st = &mut self.state;
        if st.admission() != Admission::Ready || st.layer_output.as_deref() != Some(output) {
            st.previews.clear();
            return Default::default();
        }
        let wanted = requested
            .iter()
            .copied()
            .filter(|id| {
                st.entries
                    .get(id)
                    .and_then(|e| e.snapshot(*id))
                    .is_some_and(|w| {
                        w.minimized && !w.hidden && !w.other_workspace && w.output == output
                    })
            })
            .take(32)
            .collect::<BTreeSet<_>>();
        let obsolete = st
            .previews
            .slots
            .keys()
            .filter(|id| !wanted.contains(id))
            .copied()
            .collect::<Vec<_>>();
        for id in obsolete {
            st.previews.remove(id);
        }
        if let Some((_, m)) = &st.previews.manager {
            for id in wanted {
                st.previews.slots.entry(id).or_insert_with(|| {
                    (
                        Some(m.show(&st.entries[&id].handle, surface, &self.queue.handle(), id)),
                        None,
                    )
                });
            }
        }
        let images = st
            .previews
            .slots
            .iter()
            .filter_map(|(id, (_, img))| img.as_ref().map(|v| (*id, v.clone())))
            .collect();
        if self.flush() {
            images
        } else {
            Default::default()
        }
    }
}
