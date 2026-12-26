// SPDX-License-Identifier: MIT
//! Task identities and state come only from the compositor's actual supervised
//! Dock capability on GPUI's existing connection. No process-list fallback.
use std::fmt;
#[path = "task_application.rs"]
mod application;
pub use application::{AppMenuRow, AppMetadata};

pub use lawn_toolkit::ui::glass_material::GlassMaterial;

/// Pixels for one revocable minimized slot, never a persistent thumbnail cache.
pub struct TaskPreview {
    pub width: u32,
    pub height: u32,
    pub argb: Vec<u32>,
}

/// An opaque identity for one live protocol task, never a compositor object ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TaskId {
    session: u64,
    epoch: u64,
    sequence: u64,
}
impl fmt::Display for TaskId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}:{}", self.session, self.epoch, self.sequence)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskWindow {
    pub id: TaskId,
    pub application: AppMetadata,
    pub identifier: String,
    pub app_id: String,
    pub title: String,
    pub active: bool,
    pub minimized: bool,
    pub hidden: bool,
    pub other_workspace: bool,
    pub all_workspaces: bool,
    pub maximized: bool,
    pub fullscreen: bool,
    pub closeable: bool,
    pub desk: u32,
    pub output: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Activate,
    Minimize,
    Restore,
    Close,
    CloseGroup,
    PrepareMenu,
    AppMenu { revision: u32, item: i32 },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActionOutcome {
    pub id: TaskId,
    pub cookie: u32,
    pub action: Action,
    pub accepted: bool,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Admission {
    #[default]
    Discovering,
    Unsupported,
    Inactive,
    Loading,
    Ready,
    Disconnected,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskSnapshot {
    pub admission: Admission,
    pub epoch: u64,
    pub windows: Vec<TaskWindow>,
    pub last_result: Option<ActionOutcome>,
    pub backdrop_available: bool,
}
impl TaskSnapshot {
    pub fn available(&self) -> bool {
        self.admission == Admission::Ready
    }
    pub fn authorized(&self) -> bool {
        matches!(
            self.admission,
            Admission::Inactive | Admission::Loading | Admission::Ready
        )
    }
    #[cfg(feature = "native-tasks")]
    fn disconnected() -> Self {
        Self {
            admission: Admission::Disconnected,
            ..Self::default()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BackdropRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BackdropSpec {
    pub rect: BackdropRect,
    pub radius: i32,
    pub material: GlassMaterial,
}

#[cfg(any(feature = "native-tasks", test))]
#[path = "task_wire.rs"]
mod wire;
#[cfg(feature = "native-tasks")]
pub use wire::DockSession;
