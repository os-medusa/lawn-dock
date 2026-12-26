// SPDX-License-Identifier: MIT
//! Toolkit's native loop waits on inotify, timers and completion descriptors.
//! Its non-Send service objects stay on that thread; GPUI receives snapshots.
use async_channel::{Receiver, Sender};
use lawn_dock::{
    Catalog, Pins, catalog,
    preferences::{self, DockPrefs},
};
use lawn_files::trash_monitor::TrashMonitor;
use lawn_toolkit::base::{
    event_loop::{EventLoop, LoopHandle},
    file_watcher::FileWatch,
};
use std::{
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

pub enum Update {
    Catalog(Catalog),
    Pins(Pins),
    Trash(bool),
    Preferences(DockPrefs),
    Error(String),
}
fn report(out: &Sender<Update>, event: Update) {
    let _ = out.try_send(event);
}

pub struct Services {
    pub updates: Receiver<Update>,
    shutdown: Arc<AtomicBool>,
    handle: Arc<Mutex<Option<LoopHandle>>>,
}
impl Services {
    pub fn start(path: PathBuf) -> Self {
        let (out, updates) = async_channel::unbounded();
        let shutdown = Arc::new(AtomicBool::new(false));
        let handle = Arc::new(Mutex::new(None));
        let stop = shutdown.clone();
        let loop_handle = handle.clone();
        let error = out.clone();
        if let Err(err) = std::thread::Builder::new()
            .name("lawn-dock-services".into())
            .spawn(move || {
                let ev = match EventLoop::new() {
                    Ok(ev) => ev,
                    Err(err) => {
                        report(&out, Update::Error(err.to_string()));
                        return;
                    }
                };
                *loop_handle.lock().unwrap() = Some(ev.handle());
                if stop.load(Ordering::Acquire) {
                    return;
                }
                let registry = catalog::registry(&ev);
                let _catalog = registry.changed.connect({
                    let reg = Rc::downgrade(&registry);
                    let out = out.clone();
                    let path = path.clone();
                    let seeded = std::cell::Cell::new(false);
                    move |()| {
                        if let Some(reg) = reg.upgrade() {
                            let catalog = Catalog::from_registry(&reg);
                            if !seeded.replace(true) {
                                let defaults =
                                    preferences::source_pins(&preferences::shell_config())
                                        .into_iter()
                                        .filter(|id| {
                                            catalog.get(id).is_some()
                                                || lawn_dock::is_package_pin(id)
                                                    && std::path::Path::new(id).is_file()
                                        });
                                match Pins::seed_if_absent(&path, defaults) {
                                    Ok(pins) => report(&out, Update::Pins(pins)),
                                    Err(err) => {
                                        report(&out, Update::Error(format!("Initial pins: {err}")))
                                    }
                                }
                            }
                            report(&out, Update::Catalog(catalog));
                        }
                    }
                });
                let load_pins = {
                    let out = out.clone();
                    let path = path.clone();
                    move || match Pins::load(&path) {
                        Ok(pins) => report(&out, Update::Pins(pins)),
                        Err(err) => report(&out, Update::Error(format!("Pins: {err}"))),
                    }
                };
                let setup = path
                    .parent()
                    .ok_or(std::io::ErrorKind::InvalidInput.into())
                    .and_then(std::fs::create_dir_all);
                let _watch =
                    match setup.and_then(|()| FileWatch::file(&ev, &path, load_pins.clone())) {
                        Ok(watch) => Some(watch),
                        Err(err) => {
                            report(&out, Update::Error(format!("Pin file watch: {err}")));
                            None
                        }
                    };
                // Watch installed before reading the initial value, so no update is lost.
                load_pins();
                let shell_path = preferences::shell_config();
                let load_prefs = {
                    let out = out.clone();
                    let shell_path = shell_path.clone();
                    move || report(&out, Update::Preferences(DockPrefs::read(&shell_path)))
                };
                let _prefs_watch = FileWatch::file(&ev, &shell_path, load_prefs.clone()).ok();
                load_prefs();
                let monitor = TrashMonitor::new(&ev);
                let _trash = monitor.empty_changed.connect({
                    let monitor = Rc::downgrade(&monitor);
                    let out = out.clone();
                    move |()| {
                        if let Some(monitor) = monitor.upgrade() {
                            report(&out, Update::Trash(!monitor.is_empty()));
                        }
                    }
                });
                if !stop.load(Ordering::Acquire)
                    && let Err(err) = ev.run()
                {
                    report(&out, Update::Error(format!("Service loop: {err}")));
                }
                *loop_handle.lock().unwrap() = None;
            })
        {
            report(&error, Update::Error(format!("Service thread: {err}")));
        }
        Self {
            updates,
            shutdown,
            handle,
        }
    }
}
impl Drop for Services {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        if let Some(handle) = self.handle.lock().unwrap().as_ref() {
            // post() wakes an idle event loop immediately.
            handle.post(|ev| ev.quit(0));
        }
    }
}
