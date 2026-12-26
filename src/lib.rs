// SPDX-License-Identifier: MIT
//! Dock model; no dependency on compositor process or state.
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::{Child, Command},
};
pub const APP_ID: &str = "ru.medusium.lawn.Dock";
pub mod catalog;
pub mod material;
pub mod preferences;
pub mod presentation;
pub use catalog::{Application, Catalog, application_id};
fn absolute_env(name: &str) -> Option<PathBuf> {
    env::var_os(name)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

pub fn config_path() -> io::Result<PathBuf> {
    absolute_env("XDG_CONFIG_HOME")
        .or_else(|| absolute_env("HOME").map(|p| p.join(".config")))
        .map(|p| p.join("lawn-dock/pins"))
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "No absolute XDG_CONFIG_HOME or HOME",
            )
        })
}

fn valid_id(id: &str) -> bool {
    if id.is_empty() || id.contains(['\n', '\r', '\0']) {
        return false;
    }
    let path = Path::new(id);
    if path.is_absolute() {
        return path
            .extension()
            .is_some_and(|v| v == "app" || v == "bundle")
            && path.components().all(|c| {
                matches!(
                    c,
                    std::path::Component::RootDir | std::path::Component::Normal(_)
                )
            });
    }
    id.ends_with(".desktop") && !id.contains(['/', '\\'])
}

/// Independent Medusium package reference: a deliberately explicit, user-selected
/// file, not a discovered Toolkit desktop entry or its legacy .app format.
pub fn is_package_pin(id: &str) -> bool {
    valid_id(id)
        && Path::new(id).is_absolute()
        && Path::new(id).extension().is_some_and(|ext| ext == "bundle")
}
pub fn package_pin(path: &str) -> io::Result<String> {
    if !is_package_pin(path) || !fs::symlink_metadata(path)?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Expected an absolute .bundle regular file",
        ));
    }
    Ok(path.to_owned())
}
/// The registered system MIME handler (normally Bundle Portal) verifies the
/// package. Dock neither parses the contents nor runs an extracted payload.
pub fn launch_package(id: &str) -> io::Result<Child> {
    let path = package_pin(id)?;
    Command::new("gio")
        .args(["open", "--", &path])
        .env_remove("WAYLAND_SOCKET")
        .spawn()
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Pins(Vec<String>);
impl Pins {
    pub fn load(path: &Path) -> io::Result<Self> {
        let data = match fs::read_to_string(path) {
            Ok(s) => s,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e),
        };
        let mut pins = Self::default();
        for line in data.lines() {
            pins.pin(line);
        }
        Ok(pins)
    }
    pub fn ids(&self) -> &[String] {
        &self.0
    }
    pub fn pin(&mut self, id: &str) -> bool {
        if !valid_id(id) || self.0.iter().any(|value| value == id) {
            return false;
        }
        self.0.push(id.to_owned());
        true
    }
    pub fn unpin(&mut self, id: &str) -> bool {
        let len = self.0.len();
        self.0.retain(|value| value != id);
        self.0.len() != len
    }
    /// Move within pinned icons, clamping at either end.
    pub fn move_by(&mut self, id: &str, delta: isize) -> bool {
        let Some(index) = self.0.iter().position(|v| v == id) else {
            return false;
        };
        let target = index.saturating_add_signed(delta).min(self.0.len() - 1);
        if target == index {
            return false;
        }
        let value = self.0.remove(index);
        self.0.insert(target, value);
        true
    }
    /// All writers use one stable lock (the data file itself is replaced).
    pub fn edit(path: &Path, edit: impl FnOnce(&mut Self)) -> io::Result<Self> {
        use std::os::unix::fs::OpenOptionsExt;
        let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
        fs::create_dir_all(parent)?;
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .mode(0o600)
            .open(parent.join("pins.lock"))?;
        lock.lock()?;
        let mut pins = Self::load(path)?;
        edit(&mut pins);
        pins.save(path)?;
        Ok(pins)
    }
    /// First-start import under the same stable lock as CLI edits. An existing
    /// file (even an explicitly empty file) is authoritative and never reseeded.
    pub fn seed_if_absent(path: &Path, seed: impl IntoIterator<Item = String>) -> io::Result<Self> {
        use std::os::unix::fs::OpenOptionsExt;
        let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
        fs::create_dir_all(parent)?;
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .mode(0o600)
            .open(parent.join("pins.lock"))?;
        lock.lock()?;
        match fs::symlink_metadata(path) {
            Ok(_) => Self::load(path),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let mut pins = Self::default();
                for id in seed {
                    pins.pin(&id);
                }
                pins.save(path)?;
                Ok(pins)
            }
            Err(e) => Err(e),
        }
    }
    fn save(&self, path: &Path) -> io::Result<()> {
        use std::{
            io::Write,
            os::unix::fs::OpenOptionsExt,
            sync::atomic::{AtomicU64, Ordering},
        };
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
        fs::create_dir_all(parent)?;
        let temp = parent.join(format!(
            ".pins-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp)?;
        let result = (|| {
            for id in &self.0 {
                writeln!(file, "{id}")?;
            }
            file.sync_all()?;
            fs::rename(&temp, path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temp);
        }
        result
    }
}

/// The freedesktop desktop-entry launch is delegated to GIO, not a shell nor a homemade Exec expander.
pub fn launch(app: &Application) -> io::Result<Child> {
    if app.bundle {
        // The Toolkit Registry supplies the installed Bundle handler command.
        // Never enter an extracted payload or bypass Bundle Portal permissions.
        let command = app.command();
        let Some((program, args)) = command.split_first() else {
            return Err(io::Error::other("Bundle handler unavailable"));
        };
        return Command::new(program)
            .args(args)
            .env_remove("WAYLAND_SOCKET")
            .spawn();
    }
    Command::new("gio")
        .arg("launch")
        .arg(&app.path)
        .env_remove("WAYLAND_SOCKET")
        .spawn()
}

/// The view receives complete snapshots only from a protocol adapter, not process guesses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Window {
    pub id: String,
    pub app_id: String,
    pub title: String,
    pub active: bool,
    pub minimized: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tasks {
    Unavailable,
    Ready(Vec<Window>),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DockEntry {
    pub id: String,
    pub pinned: bool,
    pub windows: Vec<Window>,
}
fn desktop_id(app_id: &str) -> String {
    if app_id.starts_with('/') || app_id.ends_with(".desktop") {
        app_id.to_owned()
    } else {
        format!("{app_id}.desktop")
    }
}
pub fn dock_entries(pins: &Pins, tasks: &Tasks) -> Vec<DockEntry> {
    let mut rows: Vec<_> = pins
        .ids()
        .iter()
        .map(|id| DockEntry {
            id: id.clone(),
            pinned: true,
            windows: vec![],
        })
        .collect();
    if let Tasks::Ready(windows) = tasks {
        for window in windows {
            if window.app_id.is_empty() || window.app_id == APP_ID {
                continue;
            }
            let id = desktop_id(&window.app_id);
            if let Some(row) = rows.iter_mut().find(|row| row.id == id) {
                if !row.windows.iter().any(|w| w.id == window.id) {
                    row.windows.push(window.clone());
                }
            } else {
                rows.push(DockEntry {
                    id,
                    pinned: false,
                    windows: vec![window.clone()],
                });
            }
        }
    }
    rows
}

#[cfg(test)]
mod seed_tests {
    use super::*;
    #[test]
    fn seed_preserves_empty_and_existing() {
        let dir = std::env::temp_dir().join(format!("lawn-dock-seed-{}", std::process::id()));
        let p = dir.join("pins");
        let first = Pins::seed_if_absent(&p, ["a.desktop".into(), "b.desktop".into()]).unwrap();
        assert_eq!(first.ids(), &["a.desktop", "b.desktop"]);
        assert_eq!(
            Pins::seed_if_absent(&p, ["c.desktop".into()]).unwrap(),
            first
        );
        Pins::edit(&p, |pins| {
            pins.unpin("a.desktop");
            pins.unpin("b.desktop");
        })
        .unwrap();
        assert!(
            Pins::seed_if_absent(&p, ["c.desktop".into()])
                .unwrap()
                .ids()
                .is_empty()
        );
        fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(feature = "compositor-protocols")]
pub mod compositor_tasks;
