// SPDX-License-Identifier: MIT
//! A snapshot of Toolkit's authoritative application registry; no desktop parser here.
use crate::{APP_ID, absolute_env};
use lawn_toolkit::base::{
    application_bundle, application_registry::ApplicationRegistry, desktop_entry::DesktopEntry,
    event_loop::EventLoop, timer::Timer,
};
use std::{collections::BTreeMap, env, io, path::PathBuf, rc::Rc, time::Duration};

pub type Application = DesktopEntry;

#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct Catalog {
    apps: BTreeMap<String, Application>,
}
/// Preserve the old command-line desktop IDs, and Toolkit's actual Bundle IDs.
/// Never manufacture a .desktop suffix for a Bundle path.
pub fn application_id(app: &Application) -> String {
    if app.bundle {
        app.id.clone()
    } else {
        format!("{}.desktop", app.id)
    }
}

pub fn desktop_paths() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(home) = absolute_env("XDG_DATA_HOME")
        .or_else(|| absolute_env("HOME").map(|p| p.join(".local/share")))
    {
        roots.push(home.join("applications"));
        if env::var_os("XDG_DATA_DIRS").is_none_or(|v| v.is_empty()) {
            roots.push(home.join("flatpak/exports/share/applications"));
        }
    }
    if let Some(dirs) = env::var_os("XDG_DATA_DIRS").filter(|v| !v.is_empty()) {
        roots.extend(
            env::split_paths(&dirs)
                .filter(|p| p.is_absolute())
                .map(|p| p.join("applications")),
        );
    } else {
        for path in [
            "/var/lib/flatpak/exports/share/applications",
            "/usr/local/share/applications",
            "/usr/share/applications",
            "/var/lib/snapd/desktop/applications",
        ] {
            roots.push(path.into());
        }
    }
    roots
}
pub fn registry(ev: &Rc<EventLoop>) -> Rc<ApplicationRegistry> {
    ApplicationRegistry::create(
        ev,
        desktop_paths(),
        application_bundle::applications_directories(),
    )
}
fn desktops() -> Vec<String> {
    env::var("XDG_CURRENT_DESKTOP")
        .ok()
        .filter(|v| !v.is_empty())
        .map(|s| {
            s.split(':')
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_else(|| vec!["Lawn".into(), "Cutefish".into()])
}
impl Catalog {
    pub fn from_registry(registry: &ApplicationRegistry) -> Self {
        let desktops = desktops();
        let apps = registry
            .entries()
            .into_iter()
            .filter(|app| app.should_show_in(&desktops) && app.id != APP_ID)
            .filter_map(|app| {
                let id = application_id(&app);
                crate::valid_id(&id).then(|| (id, (*app).clone()))
            })
            .collect();
        Self { apps }
    }
    /// For CLI commands only. The GUI receives change notifications instead.
    pub fn discover() -> io::Result<Self> {
        let ev = EventLoop::new()?;
        let registry = registry(&ev);
        let weak = Rc::downgrade(&ev);
        let _sub = registry.changed.connect(move |()| {
            if let Some(ev) = weak.upgrade() {
                ev.quit(0);
            }
        });
        let timeout = Timer::new(&ev);
        timeout.set_single_shot(true);
        let weak = Rc::downgrade(&ev);
        timeout.on_timeout(move |_| {
            if let Some(ev) = weak.upgrade() {
                ev.quit(1);
            }
        });
        timeout.start_with(Duration::from_secs(15))?;
        if ev.run()? != 0 {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Application registry scan timed out",
            ));
        }
        Ok(Self::from_registry(&registry))
    }
    pub fn get(&self, id: &str) -> Option<&Application> {
        self.apps.get(id)
    }
    pub fn applications(&self) -> impl Iterator<Item = (&str, &Application)> {
        self.apps.iter().map(|(id, app)| (id.as_str(), app))
    }
}
