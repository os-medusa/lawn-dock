//! Registry discovery, native authority epochs, atomic protocol transactions,
//! and exact request correlation. The GPUI host owns all socket reads.
use super::*;
use foreign_handle::ExtForeignToplevelHandleV1 as ForeignHandle;
use foreign_list::ExtForeignToplevelListV1 as ForeignList;
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, event_created_child,
    protocol::{
        wl_callback::{self, WlCallback},
        wl_registry::{self, WlRegistry},
        wl_surface::WlSurface,
    },
};
use wayland_protocols::ext::foreign_toplevel_list::v1::client::{
    ext_foreign_toplevel_handle_v1 as foreign_handle, ext_foreign_toplevel_list_v1 as foreign_list,
};

#[allow(
    dead_code,
    non_upper_case_globals,
    non_camel_case_types,
    non_snake_case,
    unused_imports,
    unused_variables,
    unused_unsafe,
    missing_docs,
    clippy::all
)]
mod task_protocol {
    use wayland_client;
    use wayland_client::protocol::*;
    use wayland_protocols::ext::foreign_toplevel_list::v1::client::*;
    pub mod __interfaces {
        use wayland_client::protocol::__interfaces::*;
        use wayland_protocols::ext::foreign_toplevel_list::v1::client::__interfaces::*;
        wayland_scanner::generate_interfaces!("protocols/lawn-toplevel-task-v1.xml");
    }
    use self::__interfaces::*;
    wayland_scanner::generate_client_code!("protocols/lawn-toplevel-task-v1.xml");
}
#[allow(
    dead_code,
    non_upper_case_globals,
    non_camel_case_types,
    non_snake_case,
    unused_imports,
    unused_variables,
    unused_unsafe,
    missing_docs,
    clippy::all
)]
mod blur_protocol {
    use wayland_client;
    use wayland_client::protocol::*;
    pub mod __interfaces {
        use wayland_client::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!(
            "deps/lawn-toolkit/protocols/cutefish-surface-blur-v1.xml"
        );
    }
    use self::__interfaces::*;
    wayland_scanner::generate_client_code!(
        "deps/lawn-toolkit/protocols/cutefish-surface-blur-v1.xml"
    );
}
use blur_protocol::cutefish_surface_blur_v1::CutefishSurfaceBlurV1 as Blur;
use manager::LawnToplevelTaskManagerV1 as Manager;
use task::LawnToplevelTaskV1 as Task;
use task_protocol::{lawn_toplevel_task_manager_v1 as manager, lawn_toplevel_task_v1 as task};
#[path = "backdrop_wire.rs"]
mod backdrop_wire;
use backdrop_wire::{BackdropEdge, GlassEffects};

#[path = "dock_preview_wire.rs"]
mod dock_preview_wire;
#[path = "overview_wire.rs"]
mod overview_wire;

const MAX_WINDOWS: usize = 2048;
const MAX_TEXT: usize = 4096;
const MAX_PENDING: usize = 16;
const PRESS_AGE: Duration = Duration::from_secs(5);

#[derive(Clone, Default, PartialEq, Eq)]
struct Metadata {
    identifier: Option<String>,
    app_id: Option<String>,
    title: Option<String>,
}
impl Metadata {
    fn complete(&self) -> bool {
        self.identifier.is_some() && self.app_id.is_some() && self.title.is_some()
    }
}
#[derive(Clone, PartialEq, Eq)]
struct TaskState {
    flags: u32,
    desk: u32,
    output: String,
}
struct Entry {
    application: AppMetadata,
    handle: ForeignHandle,
    extension: Option<Task>,
    draft_meta: Metadata,
    metadata: Option<Metadata>,
    draft_state: Option<TaskState>,
    state: Option<TaskState>,
    published_at: Option<Instant>,
}
impl Entry {
    fn new(handle: ForeignHandle) -> Self {
        Self {
            handle,
            application: Default::default(),
            extension: None,
            draft_meta: Metadata::default(),
            metadata: None,
            draft_state: None,
            state: None,
            published_at: None,
        }
    }
    fn snapshot(&self, id: TaskId) -> Option<TaskWindow> {
        let meta = self.metadata.as_ref()?;
        let state = self.state.as_ref()?;
        let has = |bit| state.flags & bit != 0;
        Some(TaskWindow {
            id,
            application: self.application.clone(),
            identifier: meta.identifier.clone()?,
            app_id: meta.app_id.clone()?,
            title: meta.title.clone()?,
            active: has(1),
            minimized: has(2),
            hidden: has(4),
            other_workspace: has(8),
            all_workspaces: has(16),
            maximized: has(32),
            fullscreen: has(64),
            closeable: has(128),
            desk: state.desk,
            output: state.output.clone(),
        })
    }
    fn destroy(self) {
        if let Some(ext) = self.extension {
            ext.destroy();
        }
        self.handle.destroy();
    }
}
struct BoundManager {
    name: u32,
    proxy: Manager,
    admitted: Option<bool>,
}
struct BoundList {
    proxy: ForeignList,
    epoch: u64,
    stopping: bool,
    initial_sync: Option<WlCallback>,
    initial_done: bool,
}
#[derive(Clone, Copy)]
enum SyncKind {
    Registry,
    Initial(u64),
}
struct WireState {
    previews: dock_preview_wire::PreviewState,
    overview: overview_wire::OverviewState,
    session: u64,
    epoch: u64,
    epoch_started: Instant,
    next_sequence: u64,
    next_cookie: u32,
    last_press_at: Option<Instant>,
    registry_done: bool,
    manager_names: BTreeSet<u32>,
    edge_capable_names: BTreeSet<u32>,
    edge_sent: Option<(WlSurface, u32, u32, u32, u32)>,
    list_names: BTreeSet<u32>,
    blur_names: BTreeSet<u32>,
    manager: Option<BoundManager>,
    list_name: Option<u32>,
    list: Option<BoundList>,
    attempted_epoch: Option<u64>,
    blocked_epoch: Option<u64>,
    ever_private: bool,
    layer_output: Option<String>,
    ready: bool,
    disconnected: bool,
    dirty: bool,
    entries: BTreeMap<TaskId, Entry>,
    pending: BTreeMap<u32, (TaskId, Action)>,
    last_result: Option<ActionOutcome>,
    glass: GlassEffects,
}
impl WireState {
    fn new(session: u64) -> Self {
        Self {
            previews: Default::default(),
            overview: Default::default(),
            session,
            epoch: 1,
            epoch_started: Instant::now(),
            next_sequence: 0,
            next_cookie: 0,
            last_press_at: None,
            registry_done: false,
            manager_names: BTreeSet::new(),
            edge_capable_names: BTreeSet::new(),
            edge_sent: None,
            list_names: BTreeSet::new(),
            blur_names: BTreeSet::new(),
            manager: None,
            list_name: None,
            list: None,
            attempted_epoch: None,
            blocked_epoch: None,
            ever_private: false,
            layer_output: None,
            ready: false,
            disconnected: false,
            dirty: true,
            entries: BTreeMap::new(),
            pending: BTreeMap::new(),
            last_result: None,
            glass: GlassEffects::default(),
        }
    }
    fn active_scope(&self) -> bool {
        !self.disconnected
            && self.epoch < u64::MAX
            && self.blocked_epoch != Some(self.epoch)
            && self
                .manager
                .as_ref()
                .is_some_and(|m| m.admitted == Some(true))
            && self.layer_output.is_some()
            && self.list_name.is_some()
    }
    fn admission(&self) -> Admission {
        if self.disconnected {
            return Admission::Disconnected;
        }
        match self.manager.as_ref().map(|m| m.admitted) {
            None if self.ever_private => Admission::Inactive,
            None if self.registry_done && self.manager_names.is_empty() => Admission::Unsupported,
            None | Some(None) => Admission::Discovering,
            Some(Some(false)) => Admission::Inactive,
            Some(Some(true)) if self.active_scope() && self.ready => Admission::Ready,
            Some(Some(true)) => Admission::Loading,
        }
    }
    fn snapshot(&self) -> TaskSnapshot {
        let admission = self.admission();
        TaskSnapshot {
            admission,
            epoch: self.epoch,
            windows: if admission == Admission::Ready {
                self.entries
                    .iter()
                    .filter_map(|(id, entry)| entry.snapshot(*id))
                    .collect()
            } else {
                Vec::new()
            },
            last_result: self.last_result,
            backdrop_available: self.active_scope() && self.glass.available(),
        }
    }
    fn clear_entries(&mut self) {
        self.previews.clear();
        for (_, entry) in std::mem::take(&mut self.entries) {
            entry.destroy();
        }
        self.pending.clear();
        self.last_result = None;
        self.ready = false;
        self.dirty = true;
    }
    fn stop_list(&mut self) {
        self.clear_entries();
        if let Some(list) = &mut self.list
            && !list.stopping
        {
            list.stopping = true;
            list.proxy.stop();
        }
    }
    fn bump_epoch(&mut self) {
        self.edge_sent = None;
        self.epoch = self.epoch.saturating_add(1);
        self.epoch_started = Instant::now();
        self.glass.clear_all();
        self.stop_list();
    }
    fn fail_epoch(&mut self) {
        self.edge_sent = None;
        self.blocked_epoch = Some(self.epoch);
        self.glass.clear_all();
        self.stop_list();
    }
    fn set_output(&mut self, output: Option<String>) {
        if self.layer_output != output {
            self.layer_output = output;
            self.bump_epoch();
        }
    }
    fn remove_entry(&mut self, id: TaskId) {
        self.previews.remove(id);
        if let Some(entry) = self.entries.remove(&id) {
            entry.destroy();
            self.pending.retain(|_, (pending, _)| *pending != id);
            self.dirty = true;
        }
    }
    fn handle_id(&self, handle: &ForeignHandle) -> Option<TaskId> {
        self.entries
            .iter()
            .find_map(|(id, e)| (&e.handle == handle).then_some(*id))
    }
    fn task_id(&self, extension: &Task) -> Option<TaskId> {
        self.entries
            .iter()
            .find_map(|(id, e)| (e.extension.as_ref() == Some(extension)).then_some(*id))
    }
    fn update_ready(&mut self) {
        if !self.ready
            && self.active_scope()
            && self
                .list
                .as_ref()
                .is_some_and(|l| l.epoch == self.epoch && !l.stopping && l.initial_done)
            && self.entries.values().all(|e| e.published_at.is_some())
        {
            self.ready = true;
            self.dirty = true;
        }
    }
    fn reconcile(
        &mut self,
        registry: &WlRegistry,
        connection: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        self.previews.reconcile(registry, qh);
        self.overview.reconcile(registry, qh);
        let unique =
            |names: &BTreeSet<u32>| (names.len() == 1).then(|| *names.first().expect("one global"));
        let name = unique(&self.manager_names);
        if !self.manager_names.is_empty() {
            self.ever_private = true;
        }
        if self.manager.as_ref().map(|m| m.name) != name {
            self.bump_epoch();
            if let Some(old) = self.manager.take() {
                old.proxy.destroy();
            }
            if let Some(name) = name {
                self.manager = Some(BoundManager {
                    name,
                    proxy: registry.bind(
                        name,
                        if self.edge_capable_names.contains(&name) {
                            2
                        } else {
                            1
                        },
                        qh,
                        (),
                    ),
                    admitted: None,
                });
            }
        }
        let name = unique(&self.list_names);
        if self.list_name != name {
            self.list_name = name;
            self.bump_epoch();
        }
        let blur = unique(&self.blur_names);
        if self.glass.name() != blur {
            self.glass.retire();
            if let Some(name) = blur {
                self.glass.bind(registry, name, qh);
            }
            self.dirty = true;
        }
        if self.active_scope() && self.list.is_none() && self.attempted_epoch != Some(self.epoch) {
            self.attempted_epoch = Some(self.epoch);
            let proxy = registry.bind(self.list_name.expect("active scope"), 1, qh, ());
            let callback = connection.display().sync(qh, SyncKind::Initial(self.epoch));
            self.list = Some(BoundList {
                proxy,
                epoch: self.epoch,
                stopping: false,
                initial_sync: Some(callback),
                initial_done: false,
            });
            self.dirty = true;
        }
        self.update_ready();
    }
    fn retire(&mut self) {
        if self.disconnected {
            return;
        }
        self.disconnected = true;
        self.overview.retire();
        self.glass.retire();
        self.stop_list();
        if let Some(list) = self.list.take() {
            list.proxy.destroy();
        }
        if let Some(manager) = self.manager.take() {
            manager.proxy.destroy();
        }
        self.dirty = true;
    }
}

impl Dispatch<wl_registry::WlRegistry, ()> for WireState {
    fn event(
        s: &mut Self,
        _: &WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } if version >= 1 => {
                if interface == Manager::interface().name {
                    s.manager_names.insert(name);
                    if version >= 2 {
                        s.edge_capable_names.insert(name);
                    }
                    s.ever_private = true;
                } else if interface == ForeignList::interface().name {
                    s.list_names.insert(name);
                } else if interface == dock_preview_wire::PreviewManager::interface().name {
                    s.previews.names.insert(name);
                } else if interface == overview_wire::OverviewManager::interface().name {
                    // Overview changes only compositor presentation. No client
                    // notification or redraw is necessary when the global binds.
                    s.overview.names.insert(name);
                    return;
                } else if interface == Blur::interface().name {
                    s.blur_names.insert(name);
                }
                s.dirty = true;
            }
            wl_registry::Event::GlobalRemove { name } => {
                if s.overview.names.remove(&name) {
                    return;
                }
                s.manager_names.remove(&name);
                s.edge_capable_names.remove(&name);
                s.list_names.remove(&name);
                s.blur_names.remove(&name);
                s.previews.names.remove(&name);
                s.dirty = true;
            }
            _ => {}
        }
    }
}
impl Dispatch<WlCallback, SyncKind> for WireState {
    fn event(
        s: &mut Self,
        cb: &WlCallback,
        event: wl_callback::Event,
        kind: &SyncKind,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let wl_callback::Event::Done { .. } = event else {
            return;
        };
        match kind {
            SyncKind::Registry => {
                s.registry_done = true;
                s.dirty = true;
            }
            SyncKind::Initial(epoch) => {
                if let Some(list) = &mut s.list
                    && list.epoch == *epoch
                    && list.initial_sync.as_ref() == Some(cb)
                {
                    list.initial_sync = None;
                    list.initial_done = true;
                    s.dirty = true;
                }
            }
        }
    }
}
impl Dispatch<Manager, ()> for WireState {
    fn event(
        s: &mut Self,
        proxy: &Manager,
        event: manager::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let manager::Event::Available { available } = event;
        let Some(current) = s.manager.as_mut().filter(|m| &m.proxy == proxy) else {
            return;
        };
        if available > 1 {
            current.admitted = Some(false);
            s.bump_epoch();
            s.fail_epoch();
            return;
        }
        let admitted = Some(available == 1);
        if current.admitted != admitted {
            current.admitted = admitted;
            s.bump_epoch();
        }
    }
}
impl Dispatch<ForeignList, ()> for WireState {
    fn event(
        s: &mut Self,
        proxy: &ForeignList,
        event: foreign_list::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            foreign_list::Event::Toplevel { toplevel } => {
                if !s.active_scope()
                    || !s
                        .list
                        .as_ref()
                        .is_some_and(|l| &l.proxy == proxy && l.epoch == s.epoch && !l.stopping)
                {
                    toplevel.destroy();
                    return;
                }
                if s.entries.len() >= MAX_WINDOWS {
                    toplevel.destroy();
                    s.fail_epoch();
                    return;
                }
                let Some(seq) = s.next_sequence.checked_add(1) else {
                    toplevel.destroy();
                    s.fail_epoch();
                    return;
                };
                s.next_sequence = seq;
                let id = TaskId {
                    session: s.session,
                    epoch: s.epoch,
                    sequence: seq,
                };
                s.entries.insert(id, Entry::new(toplevel));
                s.dirty = true;
            }
            foreign_list::Event::Finished => {
                if s.list.as_ref().is_none_or(|l| &l.proxy != proxy) {
                    return;
                }
                let list = s.list.take().expect("matching list");
                if !list.stopping && list.epoch == s.epoch {
                    s.blocked_epoch = Some(s.epoch);
                    s.glass.clear_all();
                }
                s.clear_entries();
                list.proxy.destroy();
            }
            _ => {}
        }
    }
    event_created_child!(WireState, ForeignList, [
        foreign_list::EVT_TOPLEVEL_OPCODE => (ForeignHandle, ())
    ]);
}
impl Dispatch<ForeignHandle, ()> for WireState {
    fn event(
        s: &mut Self,
        proxy: &ForeignHandle,
        event: foreign_handle::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        let Some(id) = s.handle_id(proxy) else {
            return;
        };
        if let foreign_handle::Event::Closed = event {
            s.remove_entry(id);
            return;
        }
        if !s.active_scope() {
            return;
        }
        match event {
            foreign_handle::Event::Identifier { identifier } => {
                let valid = !identifier.is_empty()
                    && identifier.len() <= 32
                    && identifier.bytes().all(|b| (0x21..=0x7e).contains(&b));
                let duplicate = s.entries.iter().any(|(other, e)| {
                    *other != id && e.draft_meta.identifier.as_ref() == Some(&identifier)
                });
                let e = s.entries.get_mut(&id).expect("live handle");
                if !valid || duplicate || e.draft_meta.identifier.is_some() {
                    s.fail_epoch();
                } else {
                    e.draft_meta.identifier = Some(identifier);
                }
            }
            foreign_handle::Event::Title { title } => {
                if title.len() > MAX_TEXT {
                    s.fail_epoch();
                } else {
                    s.entries
                        .get_mut(&id)
                        .expect("live handle")
                        .draft_meta
                        .title = Some(title);
                }
            }
            foreign_handle::Event::AppId { app_id } => {
                if app_id.len() > MAX_TEXT {
                    s.fail_epoch();
                } else {
                    s.entries
                        .get_mut(&id)
                        .expect("live handle")
                        .draft_meta
                        .app_id = Some(app_id);
                }
            }
            foreign_handle::Event::Done => {
                let e = s.entries.get_mut(&id).expect("live handle");
                if !e.draft_meta.complete() {
                    s.fail_epoch();
                    return;
                }
                if e.metadata.as_ref() != Some(&e.draft_meta) {
                    e.metadata = Some(e.draft_meta.clone());
                    if e.state.is_some() {
                        e.published_at = Some(Instant::now());
                    }
                    s.dirty = true;
                }
                if e.extension.is_none() {
                    let manager = &s.manager.as_ref().expect("active scope").proxy;
                    e.extension = Some(manager.get_task(proxy, qh, ()));
                }
            }
            _ => {}
        }
    }
}
impl Dispatch<Task, ()> for WireState {
    fn event(
        s: &mut Self,
        proxy: &Task,
        event: task::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(id) = s.task_id(proxy) else {
            return;
        };
        if let task::Event::Closed = event {
            s.remove_entry(id);
            return;
        }
        if !s.active_scope() {
            return;
        }
        match event {
            task::Event::Application {
                owner_hi,
                owner_lo,
                badge,
                revision,
                has_menu,
                rows,
            } => {
                let Some(info) =
                    AppMetadata::decode(owner_hi, owner_lo, badge, revision, has_menu, &rows)
                else {
                    s.fail_epoch();
                    return;
                };
                let e = s.entries.get_mut(&id).expect("live task");
                if e.application != info {
                    e.application = info;
                    if e.state.is_some() && e.metadata.is_some() {
                        e.published_at = Some(Instant::now());
                    }
                    s.dirty = true;
                }
            }
            task::Event::State {
                flags,
                desk,
                output,
            } => {
                let WEnum::Value(flags) = flags else {
                    s.fail_epoch();
                    return;
                };
                if flags.bits() & !0xff != 0 || output.len() > MAX_TEXT {
                    s.fail_epoch();
                    return;
                }
                s.entries.get_mut(&id).expect("live task").draft_state = Some(TaskState {
                    flags: flags.bits(),
                    desk,
                    output,
                });
            }
            task::Event::Done => {
                let e = s.entries.get_mut(&id).expect("live task");
                let Some(state) = e.draft_state.take() else {
                    s.fail_epoch();
                    return;
                };
                if e.state.as_ref() != Some(&state) {
                    e.state = Some(state);
                    if e.metadata.is_some() {
                        e.published_at = Some(Instant::now());
                    }
                    s.dirty = true;
                }
            }
            task::Event::Result { cookie, result } => {
                let Some(&(expected, action)) = s.pending.get(&cookie) else {
                    return;
                };
                if id != expected {
                    return;
                }
                s.pending.remove(&cookie);
                let accepted = match result {
                    WEnum::Value(task::ActionResult::Accepted) => true,
                    WEnum::Value(task::ActionResult::Denied) => false,
                    _ => {
                        s.fail_epoch();
                        return;
                    }
                };
                s.last_result = Some(ActionOutcome {
                    id,
                    cookie,
                    action,
                    accepted,
                });
                s.dirty = true;
            }
            _ => {}
        }
    }
}
wayland_client::delegate_noop!(WireState: ignore Blur);

struct DockWire {
    connection: Connection,
    queue: EventQueue<WireState>,
    registry: WlRegistry,
    state: WireState,
}
impl DockWire {
    fn new(connection: Connection, session: u64) -> Self {
        let queue = connection.new_event_queue();
        let qh = queue.handle();
        let registry = connection.display().get_registry(&qh, ());
        connection.display().sync(&qh, SyncKind::Registry);
        Self {
            connection,
            queue,
            registry,
            state: WireState::new(session),
        }
    }
    fn is_alive(&self) -> bool {
        !self.state.disconnected && self.connection.backend().last_error().is_none()
    }
    fn flush(&mut self) -> bool {
        let okay = match self.connection.flush() {
            Ok(()) => true,
            Err(wayland_client::backend::WaylandError::Io(error))
                if error.kind() == std::io::ErrorKind::WouldBlock =>
            {
                true
            }
            Err(_) => false,
        };
        if !okay {
            self.state.retire();
        }
        okay
    }
    fn dispatch(&mut self, output: Option<String>) -> bool {
        if !self.is_alive() || self.queue.dispatch_pending(&mut self.state).is_err() {
            self.state.retire();
            return false;
        }
        self.state.set_output(output);
        self.state
            .reconcile(&self.registry, &self.connection, &self.queue.handle());
        self.flush()
    }
    fn request_action(
        &mut self,
        id: TaskId,
        action: Action,
        serial: u32,
        pressed: Instant,
    ) -> Option<u32> {
        self.request_action_with_members(id, action, serial, pressed, &[])
    }
    fn request_action_with_members(
        &mut self,
        id: TaskId,
        action: Action,
        serial: u32,
        pressed: Instant,
        members: &[TaskId],
    ) -> Option<u32> {
        let s = &mut self.state;
        if s.last_press_at.is_some_and(|last| pressed <= last) {
            return None;
        }
        s.last_press_at = Some(pressed);
        if s.admission() != Admission::Ready
            || id.session != s.session
            || id.epoch != s.epoch
            || pressed < s.epoch_started
            || Instant::now()
                .checked_duration_since(pressed)
                .is_none_or(|age| age > PRESS_AGE)
            || s.pending.len() >= MAX_PENDING
        {
            return None;
        }
        let e = s.entries.get(&id)?;
        if e.published_at.is_none_or(|at| at > pressed) {
            return None;
        }
        let snapshot = e.snapshot(id)?;
        let ext = e.extension.as_ref()?;
        let mut group_ids = Vec::new();
        if action == Action::CloseGroup {
            if !(2..=64).contains(&members.len())
                || !members.contains(&id)
                || snapshot.application.owner == 0
            {
                return None;
            }
            let mut seen = BTreeSet::new();
            for member in members {
                if !seen.insert(*member) {
                    return None;
                }
                let entry = s.entries.get(member)?;
                let window = entry.snapshot(*member)?;
                if !window.closeable
                    || window.application.owner != snapshot.application.owner
                    || window.app_id != snapshot.app_id
                    || entry.published_at.is_none_or(|at| at > pressed)
                {
                    return None;
                }
                group_ids.extend(entry.extension.as_ref()?.id().protocol_id().to_le_bytes());
            }
        }
        let allowed = match action {
            Action::Activate => true,
            Action::Minimize => !snapshot.minimized,
            Action::Restore => snapshot.minimized,
            Action::Close => snapshot.closeable,
            Action::CloseGroup => ext.version() >= 2,
            Action::PrepareMenu => ext.version() >= 2 && snapshot.application.has_menu,
            Action::AppMenu { revision, item } => {
                ext.version() >= 2
                    && snapshot.application.revision == revision
                    && snapshot
                        .application
                        .rows
                        .iter()
                        .any(|r| r.id == item && r.enabled && !r.separator && !r.submenu)
            }
        };
        if !allowed {
            return None;
        }
        let cookie = s.next_cookie.checked_add(1)?;
        s.next_cookie = cookie;
        match action {
            Action::Activate => ext.activate(serial, cookie),
            Action::Minimize => ext.minimize(serial, cookie),
            Action::Restore => ext.restore(serial, cookie),
            Action::Close => ext.close(serial, cookie),
            Action::CloseGroup => ext.close_group(serial, cookie, group_ids),
            Action::PrepareMenu => ext.prepare_menu(serial, cookie),
            Action::AppMenu { revision, item } => ext.activate_menu(serial, cookie, revision, item),
        }
        s.pending.insert(cookie, (id, action));
        self.flush().then_some(cookie)
    }
    fn set_backdrop(
        &mut self,
        surface: &WlSurface,
        extent: (i32, i32),
        transparent: bool,
        edge: BackdropEdge,
        spec: Option<BackdropSpec>,
    ) -> bool {
        let spec = spec.filter(|_| self.state.active_scope());
        let applied = self
            .state
            .glass
            .apply(surface, extent.0, extent.1, transparent, edge, spec);
        self.flush() && applied
    }
}
impl Drop for DockWire {
    fn drop(&mut self) {
        self.state.retire();
        let _ = self
            .connection
            .backend()
            .destroy_object(&self.registry.id());
        let _ = self.connection.flush();
    }
}

#[cfg(feature = "native-tasks")]
mod native {
    use super::*;
    use gpui_platform_linux::{NativeWaylandDispatch, NativeWaylandWindow, native_wayland_window};
    use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
    use std::{
        cell::{Cell, RefCell},
        rc::{Rc, Weak},
        sync::atomic::{AtomicU64, Ordering},
    };
    use wayland_client::backend::ObjectId;

    type Guard = (ObjectId, Weak<Cell<bool>>);
    thread_local! { static OWNERS: RefCell<Vec<Guard>> = const { RefCell::new(Vec::new()) }; }
    static NEXT_SESSION: AtomicU64 = AtomicU64::new(0);

    pub struct DockSession {
        native: Rc<NativeWaylandWindow>,
        wire: Rc<RefCell<Option<DockWire>>>,
        active: Rc<Cell<bool>>,
        _dispatch: NativeWaylandDispatch,
    }
    impl DockSession {
        pub fn attach(
            window: &(impl HasWindowHandle + HasDisplayHandle + ?Sized),
            overview: crate::preferences::OverviewBehavior,
        ) -> Option<(Self, async_channel::Receiver<()>)> {
            let native = Rc::new(native_wayland_window(window)?);
            if !native.is_layer() || !native.is_alive() {
                return None;
            }
            let connection = native.connection()?;
            let display = connection.display().id();
            let active = Rc::new(Cell::new(true));
            if !OWNERS.with(|owners| {
                let mut owners = owners.borrow_mut();
                owners.retain(|(_, weak)| weak.upgrade().is_some_and(|a| a.get()));
                if owners.iter().any(|(id, _)| id == &display) {
                    return false;
                }
                owners.push((display, Rc::downgrade(&active)));
                true
            }) {
                return None;
            }
            let session = NEXT_SESSION
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
                .ok()?
                .checked_add(1)?;
            let mut initial_wire = DockWire::new(connection, session);
            initial_wire.state.overview.desired = overview;
            let wire = Rc::new(RefCell::new(Some(initial_wire)));
            let (wake, receiver) = async_channel::bounded(1);
            let dispatch = {
                let weak_native = Rc::downgrade(&native);
                let weak_wire = Rc::downgrade(&wire);
                let dispatch_wake = wake.clone();
                let disconnect_wire = weak_wire.clone();
                let disconnect_active = active.clone();
                native.register_dispatch(
                    move || {
                        let (Some(native), Some(wire)) =
                            (weak_native.upgrade(), weak_wire.upgrade())
                        else {
                            return false;
                        };
                        let Ok(mut slot) = wire.try_borrow_mut() else {
                            return false;
                        };
                        let Some(wire) = slot.as_mut() else {
                            return false;
                        };
                        if !native.is_alive() {
                            return false;
                        }
                        let output = native.presented_layer().and_then(|l| l.output_name);
                        let mut alive = wire.dispatch(output);
                        if alive && wire.state.overview.apply(native.configured_layer_surface()) {
                            alive = wire.flush();
                        }
                        if std::mem::take(&mut wire.state.dirty) {
                            let _ = dispatch_wake.try_send(());
                        }
                        alive
                    },
                    move || {
                        disconnect_active.set(false);
                        if let Some(wire) = disconnect_wire.upgrade() {
                            wire.borrow_mut().take();
                        }
                        let _ = wake.try_send(());
                    },
                )?
            };
            Some((
                Self {
                    native,
                    wire,
                    active,
                    _dispatch: dispatch,
                },
                receiver,
            ))
        }
        pub fn is_alive(&self) -> bool {
            self.active.get()
                && self.native.is_alive()
                && self
                    .wire
                    .try_borrow()
                    .ok()
                    .is_some_and(|w| w.as_ref().is_some_and(DockWire::is_alive))
        }
        /// Update the declarative preference through the same actual,
        /// configured native layer. Registry/configure events retry only
        /// if the manager or role was not yet available.
        pub fn set_overview_behavior(&self, behavior: crate::preferences::OverviewBehavior) {
            if !self.is_alive() {
                return;
            }
            let Ok(mut slot) = self.wire.try_borrow_mut() else {
                return;
            };
            let Some(wire) = slot.as_mut() else {
                return;
            };
            wire.state.overview.desired = behavior;
            if wire
                .state
                .overview
                .apply(self.native.configured_layer_surface())
            {
                wire.flush();
            }
        }

        pub fn snapshot(&self) -> TaskSnapshot {
            if !self.is_alive() {
                return TaskSnapshot::disconnected();
            }
            self.wire
                .borrow()
                .as_ref()
                .map_or_else(TaskSnapshot::disconnected, |w| w.state.snapshot())
        }
        pub fn request(
            &self,
            window: &(impl HasWindowHandle + HasDisplayHandle + ?Sized),
            id: TaskId,
            action: Action,
        ) -> Option<u32> {
            self.request_with_members(window, id, action, &[])
        }
        pub fn request_with_members(
            &self,
            window: &(impl HasWindowHandle + HasDisplayHandle + ?Sized),
            id: TaskId,
            action: Action,
            members: &[TaskId],
        ) -> Option<u32> {
            if !self.is_alive() {
                return None;
            }
            let supplied = native_wayland_window(window)?;
            let root = self.native.presented_layer()?;
            let actual = supplied.presented_layer()?;
            if root.role != actual.role
                || root.output_name.is_none()
                || root.output_name != actual.output_name
            {
                return None;
            }
            let mut slot = self.wire.try_borrow_mut().ok()?;
            let wire = slot.as_mut()?;
            if wire.state.layer_output != actual.output_name {
                return None;
            }
            let press = supplied.take_pointer_press()?;
            if members.is_empty() {
                wire.request_action(id, action, press.serial(), press.received_at())
            } else {
                wire.request_action_with_members(
                    id,
                    action,
                    press.serial(),
                    press.received_at(),
                    members,
                )
            }
        }
        /// Delegate to the WM on this configured, presented Dock layer. No
        /// new connection, pointer tracking or client-derived window overlap.
        pub fn set_edge_policy(
            &self,
            window: &(impl HasWindowHandle + HasDisplayHandle + ?Sized),
            mode: crate::preferences::Visibility,
            thickness: i32,
            reach: i32,
            hold: bool,
        ) -> bool {
            if !self.is_alive() || !(1..=4096).contains(&thickness) || !(0..=4096).contains(&reach)
            {
                return false;
            }
            let Some(supplied) = native_wayland_window(window) else {
                return false;
            };
            let (Some(root), Some(actual)) = (
                self.native.configured_layer_surface(),
                supplied.configured_layer_surface(),
            ) else {
                return false;
            };
            if root.surface != actual.surface || root.role != actual.role {
                return false;
            }
            let Some(output) = supplied.presented_layer().and_then(|l| l.output_name) else {
                return false;
            };
            let Ok(mut slot) = self.wire.try_borrow_mut() else {
                return false;
            };
            let Some(wire) = slot.as_mut() else {
                return false;
            };
            if !wire.state.active_scope() || wire.state.layer_output.as_ref() != Some(&output) {
                return false;
            }
            let Some(manager) = wire
                .state
                .manager
                .as_ref()
                .filter(|m| m.proxy.version() >= 2)
            else {
                return false;
            };
            let mode = match mode {
                crate::preferences::Visibility::AlwaysShow => 0,
                crate::preferences::Visibility::AlwaysHide => 1,
                crate::preferences::Visibility::IntellHide => 2,
            };
            let key = (
                actual.surface,
                mode,
                thickness as u32,
                reach as u32,
                u32::from(hold),
            );
            if wire.state.edge_sent.as_ref() == Some(&key) {
                return true;
            }
            manager
                .proxy
                .set_edge_policy(&key.0, key.1, key.2, key.3, key.4);
            wire.state.edge_sent = Some(key);
            wire.flush()
        }
        pub fn preview_output_name(&self) -> Option<String> {
            self.native.presented_layer()?.output_name
        }
        pub fn minimized_previews(
            &self,
            window: &(impl HasWindowHandle + HasDisplayHandle + ?Sized),
            requested: &[TaskId],
        ) -> BTreeMap<TaskId, std::sync::Arc<TaskPreview>> {
            let empty = BTreeMap::new();
            let Some(mut slot) = self.wire.try_borrow_mut().ok() else {
                return empty;
            };
            let Some(wire) = slot.as_mut() else {
                return empty;
            };
            let pair = native_wayland_window(window)
                .and_then(|w| w.configured_layer_surface())
                .zip(self.native.configured_layer_surface());
            if self.active.get()
                && let Some((a, b)) = pair
                && a.surface == b.surface
                && a.role == b.role
                && let Some(output) = self.preview_output_name()
            {
                return wire.minimized_previews(&a.surface, &output, requested);
            }
            wire.state.previews.clear();
            let _ = wire.flush();
            empty
        }
        pub fn set_backdrop(
            &self,
            window: &(impl HasWindowHandle + HasDisplayHandle + ?Sized),
            spec: Option<BackdropSpec>,
        ) -> bool {
            if !self.is_alive() {
                return false;
            }
            let Some(supplied) = native_wayland_window(window) else {
                return false;
            };
            let (Some(root), Some(actual)) = (
                self.native.configured_layer_surface(),
                supplied.configured_layer_surface(),
            ) else {
                return false;
            };
            if root.role != actual.role || root.surface != actual.surface {
                return false;
            }
            let Some(output) = supplied.presented_layer().and_then(|l| l.output_name) else {
                return false;
            };
            let Ok(mut slot) = self.wire.try_borrow_mut() else {
                return false;
            };
            let Some(wire) = slot.as_mut() else {
                return false;
            };
            if wire.state.layer_output.as_ref() != Some(&output) {
                return false;
            }
            use gpui::layer_shell::Anchor;
            let anchor = actual.anchor;
            let edge = if anchor == Anchor::BOTTOM
                || anchor == Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT
            {
                BackdropEdge::Bottom
            } else if anchor == Anchor::LEFT
                || anchor == Anchor::LEFT | Anchor::TOP | Anchor::BOTTOM
            {
                BackdropEdge::Left
            } else if anchor == Anchor::RIGHT
                || anchor == Anchor::RIGHT | Anchor::TOP | Anchor::BOTTOM
            {
                BackdropEdge::Right
            } else {
                BackdropEdge::None
            };
            wire.set_backdrop(
                &actual.surface,
                (actual.width, actual.height),
                actual.transparent,
                edge,
                spec,
            )
        }
    }
    impl Drop for DockSession {
        fn drop(&mut self) {
            self.active.set(false);
            self.wire.borrow_mut().take();
        }
    }
}
#[cfg(feature = "native-tasks")]
pub use native::DockSession;

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Read, Write},
        net::Shutdown,
        os::unix::net::UnixStream,
    };
    use wayland_client::protocol::{wl_compositor, wl_surface};
    wayland_client::delegate_noop!(WireState: ignore wl_compositor::WlCompositor);
    wayland_client::delegate_noop!(WireState: ignore wl_surface::WlSurface);

    fn words(values: &[u32]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_ne_bytes()).collect()
    }
    fn text(s: &str) -> Vec<u8> {
        let mut result = words(&[s.len() as u32 + 1]);
        result.extend_from_slice(s.as_bytes());
        result.push(0);
        result.resize(result.len().next_multiple_of(4), 0);
        result
    }
    fn event(object: u32, opcode: u16, args: &[u8]) -> Vec<u8> {
        let mut data = words(&[object, ((args.len() + 8) as u32) << 16 | u32::from(opcode)]);
        data.extend_from_slice(args);
        data
    }
    fn global(registry: u32, name: u32, interface: &str) -> Vec<u8> {
        event(
            registry,
            0,
            &[words(&[name]), text(interface), words(&[1])].concat(),
        )
    }
    fn ack(sync: u32) -> [Vec<u8>; 2] {
        [event(sync, 0, &words(&[0])), event(1, 1, &words(&[sync]))]
    }
    fn at(bytes: &[u8], offset: usize) -> u32 {
        u32::from_ne_bytes(bytes[offset..offset + 4].try_into().unwrap())
    }
    #[derive(Debug)]
    struct Request {
        object: u32,
        opcode: u16,
        args: Vec<u8>,
    }
    impl Request {
        fn arg(&self, n: usize) -> u32 {
            at(&self.args, n * 4)
        }
        fn new_id(&self) -> u32 {
            at(&self.args, self.args.len() - 4)
        }
    }
    struct Fixture {
        wire: DockWire,
        peer: UnixStream,
        registry: u32,
        manager: Option<u32>,
        blur: u32,
        list: Option<u32>,
        initial: Option<u32>,
        output: Option<String>,
    }
    impl Fixture {
        fn read_peer(peer: &mut UnixStream) -> Request {
            let mut header = [0; 8];
            peer.read_exact(&mut header).unwrap();
            let object = at(&header, 0);
            let size = at(&header, 4);
            let mut args = vec![0; (size >> 16) as usize - 8];
            peer.read_exact(&mut args).unwrap();
            Request {
                object,
                opcode: size as u16,
                args,
            }
        }
        fn request(&mut self) -> Request {
            Self::read_peer(&mut self.peer)
        }
        fn no_requests(&mut self) {
            self.peer.set_nonblocking(true).unwrap();
            let mut byte = [0];
            assert_eq!(
                self.peer.read(&mut byte).unwrap_err().kind(),
                std::io::ErrorKind::WouldBlock
            );
            self.peer.set_nonblocking(false).unwrap();
        }
        fn send(&mut self, events: &[Vec<u8>]) {
            self.peer.write_all(&events.concat()).unwrap();
            self.wire.connection.prepare_read().unwrap().read().unwrap();
            assert!(self.wire.dispatch(self.output.clone()));
        }
        fn req(&mut self, object: u32, opcode: u16) -> Request {
            let r = self.request();
            assert_eq!((r.object, r.opcode), (object, opcode), "{r:?}");
            r
        }
        fn bind(&mut self, name: u32) -> u32 {
            let r = self.req(self.registry, 0);
            assert_eq!(r.arg(0), name);
            r.new_id()
        }
        fn new(private: bool) -> Self {
            let (client, mut peer) = UnixStream::pair().unwrap();
            peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let mut wire = DockWire::new(Connection::from_socket(client).unwrap(), 17);
            assert!(wire.flush());
            let get = Self::read_peer(&mut peer);
            assert_eq!((get.object, get.opcode), (1, 1));
            let registry = get.arg(0);
            let sync = Self::read_peer(&mut peer);
            assert_eq!((sync.object, sync.opcode), (1, 0));
            let mut events = vec![
                global(registry, 11, ForeignList::interface().name),
                global(registry, 12, Blur::interface().name),
                global(registry, 13, wl_compositor::WlCompositor::interface().name),
            ];
            if private {
                events.push(global(registry, 10, Manager::interface().name));
            }
            events.extend(ack(sync.arg(0)));
            let mut f = Self {
                wire,
                peer,
                registry,
                manager: None,
                blur: 0,
                list: None,
                initial: None,
                output: Some("DP-1".into()),
            };
            f.send(&events);
            if private {
                f.manager = Some(f.bind(10));
            }
            f.blur = f.bind(12);
            f.no_requests();
            f
        }
        fn admit(&mut self) {
            self.send(&[event(self.manager.unwrap(), 0, &words(&[1]))]);
            self.read_list();
        }
        fn read_list(&mut self) {
            self.list = Some(self.bind(11));
            self.initial = Some(self.req(1, 0).arg(0));
        }
        fn announce(&mut self, handle: u32, identifier: &str, app: &str, title: &str) -> u32 {
            self.send(&[
                event(self.list.unwrap(), 0, &words(&[handle])),
                event(handle, 4, &text(identifier)),
                event(handle, 3, &text(app)),
                event(handle, 2, &text(title)),
                event(handle, 1, &[]),
            ]);
            let r = self.req(self.manager.unwrap(), 1);
            assert_eq!(r.arg(1), handle);
            r.arg(0)
        }
        fn initial_done(&mut self) {
            let sync = self.initial.take().unwrap();
            self.send(&ack(sync));
        }
        fn task_state(&mut self, task: u32, flags: u32, done: bool) {
            let mut events = vec![event(task, 0, &[words(&[flags, 1]), text("DP-1")].concat())];
            if done {
                events.push(event(task, 1, &[]));
            }
            self.send(&events);
        }
        fn ready(&mut self, handle: u32, flags: u32) -> (u32, TaskId) {
            self.admit();
            let task = self.announce(handle, "cutefish-7", "app", "title");
            self.initial_done();
            self.task_state(task, flags, true);
            let snapshot = self.wire.state.snapshot();
            assert_eq!(snapshot.admission, Admission::Ready);
            (task, snapshot.windows[0].id)
        }
        fn surface(&mut self) -> WlSurface {
            let qh = self.wire.queue.handle();
            let compositor: wl_compositor::WlCompositor = self.wire.registry.bind(13, 1, &qh, ());
            let surface = compositor.create_surface(&qh, ());
            assert!(self.wire.flush());
            let c = self.bind(13);
            let r = self.req(c, 0);
            assert_eq!(r.arg(0), surface.id().protocol_id());
            surface
        }
        fn retire_requests(&mut self, task: u32, handle: u32) {
            self.req(task, 0);
            self.req(handle, 0);
            self.req(self.list.unwrap(), 0);
        }
    }

    #[test]
    fn overview_declares_once_per_role_preference_and_unique_manager() {
        use crate::preferences::OverviewBehavior;
        let mut f = Fixture::new(false);
        let surface = f.surface();
        let next_surface = f.surface();
        // The fixture uses real wire object identities; GPUI's configured
        // layer-role admission is exercised separately by its native adapter.
        let role = surface.id();
        assert!(
            !f.wire
                .state
                .overview
                .apply_role(role.clone(), surface.clone())
        );
        f.send(&[global(
            f.registry,
            14,
            overview_wire::OverviewManager::interface().name,
        )]);
        let manager = f.bind(14);
        assert!(
            f.wire
                .state
                .overview
                .apply_role(role.clone(), surface.clone())
        );
        assert!(
            !f.wire
                .state
                .overview
                .apply_role(role.clone(), surface.clone())
        );
        assert!(f.wire.flush());
        let r = f.req(manager, 1);
        assert_eq!((r.arg(0), r.arg(1)), (surface.id().protocol_id(), 0));
        f.no_requests();

        f.wire.state.overview.desired = OverviewBehavior::Hide;
        assert!(
            f.wire
                .state
                .overview
                .apply_role(role.clone(), surface.clone())
        );
        assert!(f.wire.flush());
        let r = f.req(manager, 1);
        assert_eq!((r.arg(0), r.arg(1)), (surface.id().protocol_id(), 1));

        // A replacement role gets the same preference, even with the same
        // surface identity. No changes to task inventory are implied.
        let replacement_role = next_surface.id();
        assert!(
            f.wire
                .state
                .overview
                .apply_role(replacement_role.clone(), surface.clone())
        );
        assert!(f.wire.flush());
        let r = f.req(manager, 1);
        assert_eq!((r.arg(0), r.arg(1)), (surface.id().protocol_id(), 1));

        // Ambiguous manager globals retire the prior declaration rather than
        // picking an arbitrary one. Reappearance reapplies the desired value.
        f.send(&[global(
            f.registry,
            15,
            overview_wire::OverviewManager::interface().name,
        )]);
        f.req(manager, 0);
        assert!(
            !f.wire
                .state
                .overview
                .apply_role(replacement_role.clone(), surface.clone())
        );
        f.send(&[event(f.registry, 1, &words(&[14]))]);
        let replacement_manager = f.bind(15);
        assert!(
            f.wire
                .state
                .overview
                .apply_role(replacement_role, surface.clone())
        );
        assert!(f.wire.flush());
        let r = f.req(replacement_manager, 1);
        assert_eq!((r.arg(0), r.arg(1)), (surface.id().protocol_id(), 1));
        assert_eq!(f.wire.state.snapshot().admission, Admission::Unsupported);
        f.no_requests();
    }

    #[test]
    fn ordinary_connection_never_enumerates_foreign_handles_without_private_manager() {
        let mut f = Fixture::new(false);
        assert_eq!(f.wire.state.snapshot().admission, Admission::Unsupported);
        assert!(f.wire.state.snapshot().windows.is_empty());
        f.no_requests();
    }

    #[test]
    fn initial_inventory_barrier_and_atomic_metadata_state_results() {
        let mut f = Fixture::new(true);
        assert_eq!(f.wire.state.snapshot().admission, Admission::Discovering);
        f.admit();
        let handle = 0xff000000;
        let task = f.announce(handle, "cutefish-7", "app", "before");
        f.initial_done();
        assert_eq!(f.wire.state.snapshot().admission, Admission::Loading);
        f.task_state(task, 2 | 128, false);
        assert!(f.wire.state.snapshot().windows.is_empty());
        f.send(&[event(task, 1, &[])]);
        let s = f.wire.state.snapshot();
        assert_eq!(s.admission, Admission::Ready);
        let id = s.windows[0].id;
        assert!(s.windows[0].minimized && s.windows[0].closeable);
        let pressed = Instant::now();
        let cookie = f
            .wire
            .request_action(id, Action::Activate, 0x1234, pressed)
            .unwrap();
        let req = f.req(task, 1);
        assert_eq!((req.arg(0), req.arg(1)), (0x1234, cookie));
        assert!(
            f.wire
                .request_action(id, Action::Close, 0x1234, pressed)
                .is_none()
        );
        f.no_requests();
        f.send(&[event(task, 2, &words(&[cookie, 0]))]);
        assert_eq!(
            f.wire.state.snapshot().last_result,
            Some(ActionOutcome {
                id,
                cookie,
                action: Action::Activate,
                accepted: true
            })
        );
        assert!(f.wire.state.snapshot().windows[0].minimized);
        f.send(&[event(handle, 2, &text("after"))]);
        assert_eq!(f.wire.state.snapshot().windows[0].title, "before");
        f.send(&[event(handle, 1, &[])]);
        assert_eq!(f.wire.state.snapshot().windows[0].title, "after");
        f.task_state(task, 1 | 128, false);
        assert!(f.wire.state.snapshot().windows[0].minimized);
        f.send(&[event(task, 1, &[])]);
        assert!(f.wire.state.snapshot().windows[0].active);
        assert!(
            f.wire
                .request_action(id, Action::Close, 99, pressed)
                .is_none()
        );
        let cookie = f
            .wire
            .request_action(id, Action::Close, 99, Instant::now())
            .unwrap();
        f.req(task, 4);
        f.send(&[event(task, 2, &words(&[cookie, 1]))]);
        assert!(!f.wire.state.snapshot().last_result.unwrap().accepted);
        assert_eq!(f.wire.state.snapshot().windows.len(), 1);
        f.send(&[event(task, 3, &[])]);
        f.req(task, 0);
        f.req(handle, 0);
        assert!(f.wire.state.snapshot().windows.is_empty());
    }

    #[test]
    fn revoke_rebind_and_retire_old_task_before_foreign_handle() {
        let mut f = Fixture::new(true);
        let handle = 0xff000000;
        let (task, id) = f.ready(handle, 128);
        let before = Instant::now();
        f.send(&[event(f.manager.unwrap(), 0, &words(&[0]))]);
        assert_eq!(f.wire.state.snapshot().admission, Admission::Inactive);
        f.retire_requests(task, handle);
        let old_list = f.list.unwrap();
        assert!(
            f.wire
                .request_action(id, Action::Close, 1, Instant::now())
                .is_none()
        );
        f.send(&[event(f.manager.unwrap(), 0, &words(&[1]))]);
        f.no_requests();
        f.send(&[event(old_list, 1, &[])]);
        f.req(old_list, 1);
        f.read_list();
        let task2 = f.announce(0xff000001, "cutefish-7", "app", "title");
        f.initial_done();
        f.task_state(task2, 128, true);
        let id2 = f.wire.state.snapshot().windows[0].id;
        assert_ne!(id, id2);
        assert!(
            f.wire
                .request_action(id2, Action::Close, 2, before)
                .is_none()
        );
        assert!(
            f.wire
                .request_action(id, Action::Activate, 3, Instant::now())
                .is_none()
        );
        f.no_requests();
    }

    #[test]
    fn output_withdrawal_and_unexpected_finished_never_reuse_old_handles() {
        let mut f = Fixture::new(true);
        let handle = 0xff000000;
        let (task, id) = f.ready(handle, 128);
        let old_list = f.list.unwrap();
        f.output = None;
        assert!(f.wire.dispatch(None));
        f.retire_requests(task, handle);
        assert_eq!(f.wire.state.snapshot().admission, Admission::Loading);
        f.output = Some("DP-2".into());
        assert!(f.wire.dispatch(f.output.clone()));
        f.no_requests();
        f.send(&[event(old_list, 1, &[])]);
        f.req(old_list, 1);
        f.read_list();
        f.initial_done();
        assert!(f.wire.state.snapshot().available());
        let list = f.list.unwrap();
        f.send(&[event(list, 1, &[])]);
        f.req(list, 1);
        assert_eq!(f.wire.state.snapshot().admission, Admission::Loading);
        assert!(
            f.wire
                .request_action(id, Action::Activate, 1, Instant::now())
                .is_none()
        );
        f.no_requests();
    }

    #[test]
    fn exact_backdrop_geometry_material_dedup_and_revocation() {
        let mut f = Fixture::new(true);
        f.admit();
        f.initial_done();
        let surface = f.surface();
        let spec = BackdropSpec {
            rect: BackdropRect {
                x: 20,
                y: 10,
                width: 500,
                height: 86,
            },
            radius: 28,
            material: GlassMaterial {
                blur_sigma: 6.,
                tint_alpha: 0.5,
                ..GlassMaterial::default()
            },
        };
        assert!(f.wire.set_backdrop(
            &surface,
            (1000, 100),
            true,
            BackdropEdge::Bottom,
            Some(spec)
        ));
        let r = f.req(f.blur, 1);
        assert_eq!(
            (r.arg(0), r.arg(1), r.arg(2), r.arg(3), r.arg(4), r.arg(5)),
            (surface.id().protocol_id(), 20, 10, 500, 86, 28)
        );
        assert_eq!(f.req(f.blur, 5).arg(1), 1536);
        f.req(f.blur, 6);
        assert_eq!(f.req(f.blur, 7).arg(4), 128);
        for opcode in [10, 11, 3] {
            f.req(f.blur, opcode);
        }
        assert!(f.wire.set_backdrop(
            &surface,
            (1000, 100),
            true,
            BackdropEdge::Bottom,
            Some(spec)
        ));
        f.no_requests();
        // Resizing the lens during magnification must not resend material,
        // lighting, tint, rim, saturation or enable state.
        let mut resized = spec;
        resized.rect.width += 10;
        assert!(f.wire.set_backdrop(
            &surface,
            (1000, 100),
            true,
            BackdropEdge::Bottom,
            Some(resized)
        ));
        let r = f.req(f.blur, 1);
        assert_eq!(r.arg(3), 510);
        f.no_requests();
        // A tint-only edit is just its own protocol request.
        let mut tinted = resized;
        tinted.material.tint_alpha = 0.75;
        assert!(f.wire.set_backdrop(
            &surface,
            (1000, 100),
            true,
            BackdropEdge::Bottom,
            Some(tinted)
        ));
        assert_eq!(f.req(f.blur, 7).arg(4), 192);
        f.no_requests();
        let mut invalid = spec;
        invalid.rect.width = i32::MAX;
        assert!(!f.wire.set_backdrop(
            &surface,
            (1000, 100),
            true,
            BackdropEdge::Bottom,
            Some(invalid)
        ));
        for opcode in [4, 2] {
            f.req(f.blur, opcode);
        }
        assert!(!f.wire.set_backdrop(
            &surface,
            (1000, 100),
            false,
            BackdropEdge::Bottom,
            Some(spec)
        ));
        f.no_requests();
        assert!(f.wire.set_backdrop(
            &surface,
            (1000, 100),
            true,
            BackdropEdge::Bottom,
            Some(spec)
        ));
        for opcode in [1, 5, 6, 7, 10, 11, 3] {
            f.req(f.blur, opcode);
        }
        f.send(&[event(f.manager.unwrap(), 0, &words(&[0]))]);
        for opcode in [4, 2] {
            f.req(f.blur, opcode);
        }
        f.req(f.list.unwrap(), 0);
        f.no_requests();
    }

    #[test]
    fn material_presets_replace_and_clear_the_same_backdrop() {
        use crate::material::MaterialPreset;
        let mut f = Fixture::new(true);
        f.admit();
        f.initial_done();
        let surface = f.surface();
        let spec = |preset: MaterialPreset| {
            preset.backdrop(true, 0.5).map(|material| BackdropSpec {
                rect: BackdropRect {
                    x: 20,
                    y: 10,
                    width: 500,
                    height: 86,
                },
                radius: 28,
                material,
            })
        };
        for (preset, blur, displacement) in [
            (MaterialPreset::Glass, 256, 36 * 256),
            (MaterialPreset::Frosted, 8 * 256, 0),
        ] {
            assert!(f.wire.set_backdrop(
                &surface,
                (1000, 100),
                true,
                BackdropEdge::Bottom,
                spec(preset)
            ));
            if preset == MaterialPreset::Glass {
                f.req(f.blur, 1);
            }
            let material = f.req(f.blur, 5);
            assert_eq!((material.arg(1), material.arg(6)), (blur, displacement));
            let opcodes: &[u16] = if preset == MaterialPreset::Glass {
                &[6, 7, 10, 11, 3]
            } else {
                // The preset changes tint and saturation, but not the
                // geometry, lighting, rim, or enabled state.
                &[7, 10]
            };
            for &opcode in opcodes {
                f.req(f.blur, opcode);
            }
            f.no_requests();
        }
        assert!(!f.wire.set_backdrop(
            &surface,
            (1000, 100),
            true,
            BackdropEdge::Bottom,
            spec(MaterialPreset::Solid)
        ));
        for opcode in [4, 2] {
            f.req(f.blur, opcode);
        }
        assert!(!f.wire.set_backdrop(
            &surface,
            (1000, 100),
            true,
            BackdropEdge::Bottom,
            spec(MaterialPreset::Solid)
        ));
        f.no_requests();
        assert!(f.wire.set_backdrop(
            &surface,
            (1000, 100),
            true,
            BackdropEdge::Bottom,
            spec(MaterialPreset::Glass)
        ));
        for opcode in [1, 5, 6, 7, 10, 11, 3] {
            f.req(f.blur, opcode);
        }
        f.no_requests();
    }

    #[test]
    fn docked_backdrop_extends_only_across_actual_screen_edge() {
        let mut f = Fixture::new(true);
        f.admit();
        f.initial_done();
        let surface = f.surface();
        let inside = BackdropSpec {
            rect: BackdropRect {
                x: 0,
                y: 0,
                width: 20,
                height: 20,
            },
            radius: 4,
            material: GlassMaterial::default(),
        };
        assert!(
            f.wire
                .set_backdrop(&surface, (100, 100), true, BackdropEdge::None, Some(inside))
        );
        for opcode in [1, 5, 6, 7, 10, 11, 3] {
            f.req(f.blur, opcode);
        }
        let mut spec = BackdropSpec {
            rect: BackdropRect {
                x: 0,
                y: 0,
                width: 30,
                height: 128,
            },
            radius: 12,
            material: GlassMaterial::default(),
        };
        assert!(
            f.wire
                .set_backdrop(&surface, (100, 100), true, BackdropEdge::Bottom, Some(spec))
        );
        let r = f.req(f.blur, 1);
        assert_eq!((r.arg(3), r.arg(4), r.arg(5)), (30, 128, 12));
        f.no_requests();
        assert!(
            !f.wire
                .set_backdrop(&surface, (100, 100), true, BackdropEdge::Right, Some(spec))
        );
        for opcode in [4, 2] {
            f.req(f.blur, opcode);
        }
        spec.rect.height = 229;
        assert!(
            !f.wire
                .set_backdrop(&surface, (100, 100), true, BackdropEdge::Bottom, Some(spec))
        );
        spec.rect = BackdropRect {
            x: -28,
            y: 0,
            width: 60,
            height: 100,
        };
        assert!(
            f.wire
                .set_backdrop(&surface, (100, 100), true, BackdropEdge::Left, Some(spec))
        );
        assert_eq!(f.req(f.blur, 1).arg(1), (-28i32) as u32);
        for opcode in [5, 6, 7, 10, 11, 3] {
            f.req(f.blur, opcode);
        }
        spec.rect.y = -2;
        assert!(
            !f.wire
                .set_backdrop(&surface, (100, 100), true, BackdropEdge::Left, Some(spec))
        );
        for opcode in [4, 2] {
            f.req(f.blur, opcode);
        }
        f.no_requests();
    }

    #[test]
    fn duplicate_foreign_identity_fails_closed_instead_of_partial_inventory() {
        let mut f = Fixture::new(true);
        f.admit();
        let first = 0xff000000;
        let task = f.announce(first, "cutefish-7", "app", "title");
        let second = 0xff000001;
        f.send(&[
            event(f.list.unwrap(), 0, &words(&[second])),
            event(second, 4, &text("cutefish-7")),
        ]);
        f.req(task, 0);
        f.req(first, 0);
        f.req(second, 0);
        f.req(f.list.unwrap(), 0);
        assert_eq!(f.wire.state.snapshot().admission, Admission::Loading);
        assert!(f.wire.state.snapshot().windows.is_empty());
        f.no_requests();
    }

    #[test]
    fn actual_idle_eof_retires_tasks_and_backdrop() {
        let mut f = Fixture::new(true);
        f.ready(0xff000000, 128);
        assert!(f.wire.state.snapshot().backdrop_available);
        f.peer.shutdown(Shutdown::Both).unwrap();
        assert!(f.wire.connection.prepare_read().unwrap().read().is_err());
        assert!(!f.wire.dispatch(f.output.clone()));
        let snapshot = f.wire.state.snapshot();
        assert_eq!(snapshot.admission, Admission::Disconnected);
        assert!(snapshot.windows.is_empty());
        assert!(!snapshot.backdrop_available);
    }
}
