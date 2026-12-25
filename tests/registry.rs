// SPDX-License-Identifier: MIT
use lawn_dock::{Catalog, Pins, launch};
use lawn_toolkit::base::{
    application_registry::ApplicationRegistry, event_loop::EventLoop, timer::Timer,
};
use std::{cell::Cell, fs, path::PathBuf, rc::Rc, time::Duration};

struct Fixture(PathBuf);
impl Fixture {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("lawn-dock-{name}-{}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn native_registry_discovery_event_and_bundle_launch() {
    let fixture = Fixture::new("registry");
    let user = fixture.0.join("user");
    let system = fixture.0.join("system");
    let bundles = fixture.0.join("Applications");
    fs::create_dir_all(user.join("nested")).unwrap();
    fs::create_dir_all(&system).unwrap();
    let bundle = bundles.join("Demo.app");
    fs::create_dir_all(bundle.join("Contents")).unwrap();
    fs::write(
        bundle.join("Contents/Info.plist"),
        r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict><key>CFBundleName</key><string>Demo Bundle</string></dict></plist>"#,
    )
    .unwrap();
    let marker = fixture.0.join("launched");
    fs::write(system.join("bundle-handler.desktop"), format!(
        "[Desktop Entry]\nType=Application\nName=Bundle handler\nNoDisplay=true\nExec=/usr/bin/touch {} %f\nMimeType=application/x-apple-app;\n", marker.display()
    )).unwrap();
    let app =
        |name| format!("[Desktop Entry]\nType=Application\nName={name}\nExec=/usr/bin/true\n");
    fs::write(user.join("nested/app.desktop"), app("Nested")).unwrap();
    fs::write(system.join("masked.desktop"), app("Wrong")).unwrap();
    fs::write(
        user.join("masked.desktop"),
        "[Desktop Entry]\nType=Application\nHidden=true\n",
    )
    .unwrap();
    fs::write(
        system.join("hidden.desktop"),
        format!("{}NoDisplay=true\n", app("Hidden")),
    )
    .unwrap();

    let ev = EventLoop::new().unwrap();
    let reg = ApplicationRegistry::create(&ev, vec![user.clone(), system], vec![bundles]);
    let changes = Rc::new(Cell::new(0));
    let _sub = reg.changed.connect({
        let ev = Rc::downgrade(&ev);
        let reg = Rc::downgrade(&reg);
        let changes = changes.clone();
        move |()| {
            let Some(reg) = reg.upgrade() else {
                return;
            };
            let catalog = Catalog::from_registry(&reg);
            if changes.get() == 0 {
                assert_eq!(catalog.get("nested-app.desktop").unwrap().name, "Nested");
                assert!(catalog.get("masked.desktop").is_none());
                assert!(catalog.get("hidden.desktop").is_none());
                let b = catalog
                    .get(bundle.to_str().unwrap())
                    .expect("shared Toolkit Bundle");
                assert!(b.bundle);
                assert_eq!(b.name, "Demo Bundle");
                assert!(launch(b).unwrap().wait().unwrap().success());
                assert!(marker.is_file());
                changes.set(1);
                // Real filesystem change after watch installation, no polling scan.
                fs::write(user.join("new.desktop"), app("New")).unwrap();
            } else if catalog.get("new.desktop").is_some() {
                changes.set(2);
                ev.upgrade().unwrap().quit(0);
            }
        }
    });
    let timeout = Timer::new(&ev);
    timeout.set_single_shot(true);
    let weak = Rc::downgrade(&ev);
    timeout.on_timeout(move |_| weak.upgrade().unwrap().quit(1));
    timeout.start_with(Duration::from_secs(5)).unwrap();
    assert_eq!(ev.run().unwrap(), 0);
    assert_eq!(changes.get(), 2);
}
#[test]
fn competing_writers_keep_both_pins_and_reorder() {
    let fixture = Fixture::new("pins-lock");
    let path = fixture.0.join("pins");
    let a = path.clone();
    let b = path.clone();
    let first = std::thread::spawn(move || {
        Pins::edit(&a, |p| {
            assert!(p.pin("a.desktop"));
        })
        .unwrap()
    });
    let second = std::thread::spawn(move || {
        Pins::edit(&b, |p| {
            assert!(p.pin("b.desktop"));
        })
        .unwrap()
    });
    first.join().unwrap();
    second.join().unwrap();
    let pins = Pins::load(&path).unwrap();
    assert_eq!(pins.ids().len(), 2);
    let pins = Pins::edit(&path, |p| {
        p.move_by("a.desktop", -1);
        assert!(p.pin("/Applications/My App.app"));
        assert!(!p.pin("../bad.desktop"));
        assert!(!p.pin("/tmp/../bad.app"));
        assert!(!p.pin("injected\nx.desktop"));
    })
    .unwrap();
    assert_eq!(
        pins.ids(),
        ["a.desktop", "b.desktop", "/Applications/My App.app"]
    );
    assert_eq!(Pins::load(&path).unwrap(), pins);
}
#[cfg(feature = "files")]
#[test]
fn shared_trash_monitor_and_safely_empty_fixture() {
    use lawn_files::{
        Url, operations::OperationContext, trash::TrashStore, trash_monitor::TrashMonitor,
    };
    let fixture = Fixture::new("trash");
    let mounts = fixture.0.join("mountinfo");
    fs::write(&mounts, "").unwrap();
    let store = TrashStore::new(fixture.0.join("Trash"), mounts);
    let file = fixture.0.join("discard");
    fs::write(&file, "test fixture only").unwrap();
    let url = Url::from_local_file(&file);
    store.trash(&url, &mut OperationContext::default()).unwrap();
    let ev = EventLoop::new().unwrap();
    let monitor = TrashMonitor::with_store(&ev, store.clone());
    let completed = Rc::new(Cell::new(false));
    let _sub = monitor.empty_changed.connect({
        let monitor = Rc::downgrade(&monitor);
        let ev = Rc::downgrade(&ev);
        let completed = completed.clone();
        move |()| {
            if let Some(monitor) = monitor.upgrade() {
                if !monitor.is_empty() {
                    store.empty(&mut OperationContext::default()).unwrap();
                } else {
                    completed.set(true);
                    ev.upgrade().unwrap().quit(0);
                }
            }
        }
    });
    let timeout = Timer::new(&ev);
    timeout.set_single_shot(true);
    let weak = Rc::downgrade(&ev);
    timeout.on_timeout(move |_| weak.upgrade().unwrap().quit(1));
    timeout.start_with(Duration::from_secs(5)).unwrap();
    assert_eq!(ev.run().unwrap(), 0);
    assert!(completed.get());
}

#[test]
fn task_snapshot_never_invents_windows_without_protocol() {
    use lawn_dock::{Tasks, Window, dock_entries};
    let mut pins = Pins::default();
    pins.pin("terminal.desktop");
    pins.pin("/Applications/Demo.app");
    let window = |id: &str, app: &str| Window {
        id: id.into(),
        app_id: app.into(),
        title: String::new(),
        active: false,
        minimized: false,
    };
    let unavailable = dock_entries(&pins, &Tasks::Unavailable);
    assert!(unavailable.iter().all(|r| r.pinned && r.windows.is_empty()));
    let available = dock_entries(
        &pins,
        &Tasks::Ready(vec![
            window("1", "terminal"),
            window("2", "/Applications/Demo.app"),
            window("3", "unknown"),
            window("3", "unknown"),
        ]),
    );
    assert_eq!(available.len(), 3);
    assert_eq!(available[0].windows.len(), 1);
    assert_eq!(available[1].windows.len(), 1);
    assert!(!available[2].pinned);
    assert_eq!(available[2].windows.len(), 1);
}
