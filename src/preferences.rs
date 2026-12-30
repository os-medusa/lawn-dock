// SPDX-License-Identifier: MIT
//! Dock-owned preferences and ordered pins. No Cutefish configuration dependency.
use crate::material::MaterialPreset;
use std::{fs, io, path::Path};
use toml_edit::{DocumentMut, Item};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Left,
    Bottom,
    Right,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Floating,
    Docked,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Visibility {
    AlwaysShow,
    AlwaysHide,
    IntellHide,
}
/// Requested presentation during the compositor's Overview. Independent of
/// the Dock's own always-show/autohide policy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OverviewBehavior {
    #[default]
    KeepVisible,
    Hide,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DockPrefs {
    pub icon_size: i32,
    pub direction: Direction,
    pub style: Style,
    pub visibility: Visibility,
    pub overview: OverviewBehavior,
    pub edge_margins: i32,
    pub material: MaterialPreset,
    pub glass_tint: f64,
    pub minimized_area: bool,
    pub magnified_icon_size: i32,
}
impl Default for DockPrefs {
    fn default() -> Self {
        Self {
            icon_size: 54,
            direction: Direction::Bottom,
            style: Style::Floating,
            visibility: Visibility::AlwaysShow,
            overview: OverviewBehavior::KeepVisible,
            edge_margins: 10,
            material: MaterialPreset::default(),
            glass_tint: 0.5,
            minimized_area: true,
            magnified_icon_size: 0,
        }
    }
}
pub(crate) fn document(path: &Path) -> io::Result<DocumentMut> {
    match fs::read_to_string(path) {
        Ok(data) => data
            .parse()
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(DocumentMut::new()),
        Err(e) => Err(e),
    }
}
/// All Dock-owned configuration writers share this stable lock.
pub(crate) fn lock(path: &Path) -> io::Result<fs::File> {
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
    Ok(lock)
}

pub(crate) fn write_document(path: &Path, doc: &DocumentMut) -> io::Result<()> {
    use std::{
        io::Write,
        os::unix::fs::OpenOptionsExt,
        sync::atomic::{AtomicU64, Ordering},
    };
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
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
        file.write_all(doc.to_string().as_bytes())?;
        file.sync_all()?;
        fs::rename(&temp, path)?;
        fs::File::open(parent)?.sync_all()
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

impl DockPrefs {
    pub fn load(path: &Path) -> io::Result<Self> {
        let doc = document(path)?;
        let mut p = Self::default();
        let Some(settings) = doc.get("dock") else {
            return Ok(p);
        };
        let settings = settings
            .as_table_like()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "dock must be a table"))?;
        let invalid =
            |name: &str| io::Error::new(io::ErrorKind::InvalidData, format!("invalid dock.{name}"));
        let int = |key: &str, low: i64, high: i64, default: i32| -> io::Result<i32> {
            settings.get(key).map_or(Ok(default), |v| {
                v.as_integer()
                    .filter(|n| (low..=high).contains(n))
                    .map(|n| n as i32)
                    .ok_or_else(|| invalid(key))
            })
        };
        p.icon_size = int("icon_size", 1, 128, p.icon_size)?;
        p.magnified_icon_size = int("magnified_icon_size", 0, 128, p.magnified_icon_size)?;
        p.edge_margins = int("edge_margins", 0, 128, p.edge_margins)?;
        if let Some(v) = settings.get("direction") {
            p.direction = match v.as_str() {
                Some("left") => Direction::Left,
                Some("bottom") => Direction::Bottom,
                Some("right") => Direction::Right,
                _ => return Err(invalid("direction")),
            };
        }
        if let Some(v) = settings.get("style") {
            p.style = match v.as_str() {
                Some("floating") => Style::Floating,
                Some("docked") => Style::Docked,
                _ => return Err(invalid("style")),
            };
        }
        if let Some(v) = settings.get("visibility") {
            p.visibility = match v.as_str() {
                Some("always-show") => Visibility::AlwaysShow,
                Some("always-hide") => Visibility::AlwaysHide,
                Some("intellihide") => Visibility::IntellHide,
                _ => return Err(invalid("visibility")),
            };
        }
        if let Some(v) = settings.get("overview") {
            p.overview = match v.as_str() {
                Some("keep-visible") => OverviewBehavior::KeepVisible,
                Some("hide") => OverviewBehavior::Hide,
                _ => return Err(invalid("overview")),
            };
        }
        if let Some(v) = settings.get("material") {
            p.material = v
                .as_str()
                .and_then(MaterialPreset::parse)
                .ok_or_else(|| invalid("material"))?;
        }
        if let Some(v) = settings.get("glass_tint") {
            p.glass_tint = v
                .as_float()
                .or_else(|| v.as_integer().map(|n| n as f64))
                .filter(|n| (0.0..=1.0).contains(n))
                .ok_or_else(|| invalid("glass_tint"))?;
        }
        if let Some(v) = settings.get("minimized_area") {
            p.minimized_area = Item::as_bool(v).ok_or_else(|| invalid("minimized_area"))?;
        }
        Ok(p)
    }
    pub fn set_material(path: &Path, material: MaterialPreset) -> io::Result<()> {
        let _lock = lock(path)?;
        let mut doc = document(path)?;
        if !doc.contains_key("dock") {
            doc["dock"] = Item::Table(toml_edit::Table::new());
        }
        let dock = doc["dock"]
            .as_table_like_mut()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "dock must be a table"))?;
        if dock.get("material").and_then(Item::as_str) == Some(material.name()) {
            return Ok(());
        }
        dock.insert("material", toml_edit::value(material.name()));
        write_document(path, &doc)
    }

    pub fn edge_gap(self) -> i32 {
        if self.style == Style::Docked {
            0
        } else {
            self.edge_margins / 2
        }
    }
}
const DEFAULT_PINS: &[&str] = &[
    "cutefish-overview",
    "cutefish-filemanager",
    "cutefish-terminal",
    "chromium",
    "cutefish-settings",
    "cutefish-clock",
    "cutefish-calendar",
    "cutefish-calculator",
    "cutefish-debinstaller",
    "cutefish-screenshot",
    "cutefish-videoplayer",
];
pub fn default_pins() -> impl Iterator<Item = String> {
    DEFAULT_PINS.iter().map(|id| format!("{id}.desktop"))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn source_defaults() {
        let p = Path::new("/nonexistent-lawn-dock-test/shell.conf");
        assert_eq!(DockPrefs::load(p).unwrap(), DockPrefs::default());
        assert_eq!(default_pins().next().unwrap(), "cutefish-overview.desktop");
        assert_eq!(DockPrefs::default().edge_gap(), 5);
    }
}
