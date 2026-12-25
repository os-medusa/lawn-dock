// SPDX-License-Identifier: MIT
//! Platform-independent dock model, with no dependency on the compositor.
use std::{
    collections::{BTreeMap, HashSet},
    env, fs, io,
    path::{Path, PathBuf},
    process::{Child, Command},
};

pub const APP_ID: &str = "ru.medusium.lawn.Dock";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Application {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub path: PathBuf,
}

/// Disposable discovery adapter: replace with Lawn Toolkit ApplicationRegistry.
#[derive(Default, Debug)]
pub struct Catalog {
    apps: BTreeMap<String, Application>,
}

fn absolute_env(name: &str) -> Option<PathBuf> {
    env::var_os(name)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

pub fn data_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(home) = absolute_env("XDG_DATA_HOME")
        .or_else(|| absolute_env("HOME").map(|p| p.join(".local/share")))
    {
        roots.push(home);
    }
    let system = env::var_os("XDG_DATA_DIRS")
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    roots.extend(env::split_paths(&system).filter(|p| p.is_absolute()));
    roots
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

fn locale_keys(locale: &str) -> Vec<String> {
    let (base, modifier) = locale.split_once('@').unwrap_or((locale, ""));
    let base = base.split('.').next().unwrap_or(base);
    let language = base.split('_').next().unwrap_or(base);
    let mut keys = Vec::new();
    for key in [
        (!modifier.is_empty()).then(|| format!("{base}@{modifier}")),
        Some(base.to_owned()),
        (!modifier.is_empty()).then(|| format!("{language}@{modifier}")),
        Some(language.to_owned()),
    ]
    .into_iter()
    .flatten()
    {
        if !key.is_empty() && !keys.contains(&key) {
            keys.push(key);
        }
    }
    keys
}

fn unescape(value: &str) -> String {
    let mut chars = value.chars();
    let mut result = String::new();
    while let Some(c) = chars.next() {
        if c != '\\' {
            result.push(c);
            continue;
        }
        match chars.next() {
            Some('s') => result.push(' '),
            Some('n') => result.push('\n'),
            Some('t') => result.push('\t'),
            Some('r') => result.push('\r'),
            Some('\\') => result.push('\\'),
            Some(c) => {
                result.push('\\');
                result.push(c);
            }
            None => result.push('\\'),
        }
    }
    result
}

fn parse_entry(
    text: &str,
    id: &str,
    path: PathBuf,
    locale: &str,
    desktop: &str,
) -> Option<Application> {
    let mut entries = BTreeMap::new();
    let mut main_group = false;
    for line in text.lines() {
        let line = line.trim_start();
        if line.starts_with('[') {
            main_group = line.trim_end() == "[Desktop Entry]";
        } else if main_group
            && !line.starts_with('#')
            && let Some((key, value)) = line.split_once('=')
        {
            entries.entry(key.trim_end()).or_insert(value.trim_end());
        }
    }
    let get = |k: &str| entries.get(k).copied();
    if get("Type") != Some("Application")
        || get("Hidden") == Some("true")
        || get("NoDisplay") == Some("true")
        || id == format!("{APP_ID}.desktop")
    {
        return None;
    }
    let in_list = |list: &str| {
        desktop
            .split(':')
            .filter(|v| !v.is_empty())
            .any(|d| list.split(';').any(|v| v == d))
    };
    if get("OnlyShowIn").is_some_and(|v| !in_list(v)) || get("NotShowIn").is_some_and(in_list) {
        return None;
    }
    if get("Exec").is_none_or(str::is_empty) && get("DBusActivatable") != Some("true") {
        return None;
    }
    if let Some(binary) = get("TryExec") {
        let binary = unescape(binary);
        let executable = |p: &Path| {
            use std::os::unix::fs::PermissionsExt;
            p.metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        };
        let path = Path::new(&binary);
        if if path.is_absolute() {
            !executable(path)
        } else if path.components().count() == 1 {
            !env::var_os("PATH")
                .is_some_and(|v| env::split_paths(&v).any(|dir| executable(&dir.join(path))))
        } else {
            true
        } {
            return None;
        }
    }
    let name = locale_keys(locale)
        .into_iter()
        .find_map(|l| get(&format!("Name[{l}]")))
        .or_else(|| get("Name"))?;
    if name.trim().is_empty() {
        return None;
    }
    Some(Application {
        id: id.to_owned(),
        name: unescape(name),
        icon: unescape(get("Icon").unwrap_or("")),
        path,
    })
}

fn collect_desktop_files(root: &Path, dir: &Path, out: &mut BTreeMap<String, PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.filter_map(Result::ok).collect();
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if kind.is_dir() {
            collect_desktop_files(root, &path, out);
        } else if path.extension().and_then(|s| s.to_str()) == Some("desktop") {
            // Symlink files may be used by package managers; never recurse into symlink directories.
            if let Ok(relative) = path.strip_prefix(root)
                && let Some(relative) = relative.to_str()
            {
                let id = relative.replace('/', "-");
                out.entry(id).or_insert(path);
            }
        }
    }
}

impl Catalog {
    pub fn discover() -> Self {
        let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
            .into_iter()
            .find_map(|key| env::var(key).ok().filter(|s| !s.is_empty()))
            .unwrap_or_default();
        Self::from_roots(
            &data_roots(),
            &locale,
            &env::var("XDG_CURRENT_DESKTOP").unwrap_or_default(),
        )
    }
    pub fn from_roots(roots: &[PathBuf], locale: &str, desktop: &str) -> Self {
        let mut apps = BTreeMap::new();
        let mut seen = HashSet::new();
        for root in roots {
            let root = root.join("applications");
            let mut paths = BTreeMap::new();
            collect_desktop_files(&root, &root, &mut paths);
            for (id, path) in paths {
                // First entry masks later entries, including Hidden=true overrides.
                if seen.insert(id.clone())
                    && let Ok(contents) = fs::read_to_string(&path)
                    && let Some(app) = parse_entry(&contents, &id, path, locale, desktop)
                {
                    apps.insert(id, app);
                }
            }
        }
        Self { apps }
    }
    pub fn get(&self, id: &str) -> Option<&Application> {
        self.apps.get(id)
    }
    pub fn applications(&self) -> impl Iterator<Item = &Application> {
        self.apps.values()
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.ends_with(".desktop") && !id.contains(['/', '\\', '\n', '\r', '\0'])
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
    pub fn save(&self, path: &Path) -> io::Result<()> {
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
    if app_id.ends_with(".desktop") {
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
mod tests {
    use super::*;
    fn temp() -> PathBuf {
        let dir = env::temp_dir().join(format!(
            "lawn-dock-test-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }
    fn app(id: &str) -> String {
        format!("[Desktop Entry]\nType=Application\nName={id}\nExec=example %U\n")
    }
    #[test]
    fn masks_nested_ids_and_honors_desktop_visibility() {
        let dir = temp();
        let user = dir.join("user/applications");
        let system = dir.join("system/applications");
        fs::create_dir_all(user.join("sub")).unwrap();
        fs::create_dir_all(&system).unwrap();
        fs::write(system.join("masked.desktop"), app("system")).unwrap();
        fs::write(user.join("masked.desktop"), "[Desktop Entry]\nHidden=true").unwrap();
        fs::write(user.join("sub/app.desktop"), app("nested")).unwrap();
        fs::write(
            system.join("other.desktop"),
            format!("{}OnlyShowIn=Other;", app("other")),
        )
        .unwrap();
        let catalog = Catalog::from_roots(
            &[dir.join("user"), dir.join("system")],
            "ru_RU.UTF-8",
            "Lawn",
        );
        assert!(catalog.get("masked.desktop").is_none());
        assert_eq!(catalog.get("sub-app.desktop").unwrap().name, "nested");
        assert!(catalog.get("other.desktop").is_none());
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn localized_name_and_group_are_correct() {
        let text = format!(
            "{}Name[ru]=Пример\\sприложения\n[Desktop Action Open]\nName=wrong\n",
            app("Example")
        );
        let result = parse_entry(
            &text,
            "a.desktop",
            "/tmp/a.desktop".into(),
            "ru_RU.UTF-8",
            "Lawn",
        )
        .unwrap();
        assert_eq!(result.name, "Пример приложения");
    }
    #[test]
    fn visibility_and_executable() {
        assert!(
            parse_entry(
                &format!("{}NoDisplay=true", app("a")),
                "a.desktop",
                "a".into(),
                "",
                ""
            )
            .is_none()
        );
        assert!(
            parse_entry(
                &format!("{}TryExec=/missing/lawn-dock-executable", app("a")),
                "a.desktop",
                "a".into(),
                "",
                ""
            )
            .is_none()
        );
        assert!(
            parse_entry(
                &format!("{}NotShowIn=Lawn;", app("a")),
                "a.desktop",
                "a".into(),
                "",
                "KDE:Lawn"
            )
            .is_none()
        );
    }
    #[test]
    fn persistent_pins_preserve_order_and_reject_injection() {
        let dir = temp();
        let path = dir.join("pins");
        let mut pins = Pins::default();
        assert!(pins.pin("b.desktop"));
        assert!(pins.pin("a.desktop"));
        assert!(!pins.pin("a.desktop"));
        assert!(!pins.pin("../x.desktop"));
        assert!(!pins.pin("b\na.desktop"));
        pins.save(&path).unwrap();
        assert_eq!(Pins::load(&path).unwrap(), pins);
        assert!(pins.unpin("b.desktop"));
        pins.save(&path).unwrap();
        assert_eq!(Pins::load(&path).unwrap().ids(), ["a.desktop"]);
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn task_snapshots_group_pins_and_running_only_apps() {
        let mut pins = Pins::default();
        pins.pin("a.desktop");
        let w = |id: &str, app_id: &str| Window {
            id: id.into(),
            app_id: app_id.into(),
            active: false,
            minimized: false,
            title: String::new(),
        };
        let rows = dock_entries(
            &pins,
            &Tasks::Ready(vec![
                w("1", "a"),
                w("2", "a.desktop"),
                w("3", "b"),
                w("3", "b"),
                w("4", APP_ID),
            ]),
        );
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].windows.len(), 2);
        assert!(rows[0].pinned);
        assert_eq!(rows[1].windows.len(), 1);
        assert!(!rows[1].pinned);
        assert!(
            dock_entries(&pins, &Tasks::Unavailable)[0]
                .windows
                .is_empty()
        );
    }
}
