// SPDX-License-Identifier: MIT
//! Read original shared shell settings without writing Cutefish's configuration.
use lawn_toolkit::base::{paths, settings::Settings};
use std::path::{Path, PathBuf};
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
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DockPrefs {
    pub icon_size: i32,
    pub direction: Direction,
    pub style: Style,
    pub visibility: Visibility,
    pub edge_margins: i32,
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
            edge_margins: 10,
            glass_tint: 0.5,
            minimized_area: true,
            magnified_icon_size: 0,
        }
    }
}
pub fn shell_config() -> PathBuf {
    paths::config_home().join("cutefish/shell.conf")
}
impl DockPrefs {
    pub fn read(path: &Path) -> Self {
        let settings = Settings::new(path);
        let tint = settings.double_value("Dock/GlassTint", 0.5);
        Self {
            icon_size: settings.int_value("Dock/IconSize", 54).clamp(1, 128) as i32,
            direction: match settings.int_value("Dock/Direction", 1) {
                0 => Direction::Left,
                2 => Direction::Right,
                _ => Direction::Bottom,
            },
            style: if settings.int_value("Dock/Style", 0) == 1 {
                Style::Docked
            } else {
                Style::Floating
            },
            visibility: match settings.int_value("Dock/Visibility", 0) {
                1 => Visibility::AlwaysHide,
                2 => Visibility::IntellHide,
                _ => Visibility::AlwaysShow,
            },
            edge_margins: settings.int_value("Dock/EdgeMargins", 10).clamp(0, 128) as i32,
            glass_tint: if tint.is_finite() {
                tint.clamp(0., 1.)
            } else {
                0.5
            },
            minimized_area: settings.bool_value("Dock/MinimizedArea", true),
            magnified_icon_size: settings
                .int_value("Dock/MagnifiedIconSize", 0)
                .clamp(0, 128) as i32,
        }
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
pub fn source_pins(path: &Path) -> Vec<String> {
    let settings = Settings::new(path);
    let defaults = DEFAULT_PINS
        .iter()
        .map(|id| (*id).to_owned())
        .collect::<Vec<_>>();
    settings
        .string_list_value("Dock/Pinned", &defaults)
        .into_iter()
        .map(|id| {
            if id.starts_with('/') || id.ends_with(".desktop") {
                id
            } else {
                format!("{id}.desktop")
            }
        })
        .collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn source_defaults() {
        let p = Path::new("/nonexistent-lawn-dock-test/shell.conf");
        assert_eq!(DockPrefs::read(p), DockPrefs::default());
        assert_eq!(source_pins(p)[0], "cutefish-overview.desktop");
        assert_eq!(DockPrefs::default().edge_gap(), 5);
    }
}
