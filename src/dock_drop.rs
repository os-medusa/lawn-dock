// SPDX-License-Identifier: MIT
//! Only GPUI platform offers for this actual Wayland surface are accepted.
//! Do not turn an arbitrary dropped .desktop file into an executable.
use super::*;
use std::path::{Component, Path, PathBuf};

fn admitted(paths: &[PathBuf]) -> bool {
    !paths.is_empty()
        && paths.len() <= 64
        && paths.iter().all(|p| {
            p.is_absolute()
                && p.file_name().is_some()
                && p.components()
                    .all(|c| matches!(c, Component::RootDir | Component::Normal(_)))
        })
}
impl NativeDock {
    pub(super) fn accept_paths(
        &mut self,
        offer: &gpui::ExternalPaths,
        target: &str,
        slot: Rect,
        direction: Direction,
        w: &Window,
        cx: &mut Context<Self>,
    ) {
        let paths = offer.paths();
        if !self.interactive(w) || self.menu.is_some() || !admitted(paths) {
            return;
        }
        if target == TRASH_KEY {
            // Match the original Shell -> FileManager contract: the request
            // is not permission to unlink anything ourselves or retry a
            // possibly accepted operation through another implementation.
            let Some(files) = paths
                .iter()
                .map(|p| p.to_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()
            else {
                return;
            };
            let guard = self.epoch_guard();
            cx.spawn(async move |weak, cx| {
                let bus = Connection::open(Bus::Session).await;
                if !guard() {
                    return;
                }
                let result = match bus {
                    Ok(bus) => {
                        bus.proxy(
                            "org.cutefish.FileManager",
                            "/FileManager",
                            "org.cutefish.FileManager",
                        )
                        .call::<_, ()>("moveToTrash", &(files,))
                        .await
                    }
                    Err(e) => Err(e),
                };
                if result.is_err() {
                    let _ = weak.update(cx, |s: &mut Self, cx| {
                        if guard() && s.live_allowed() {
                            s.error =
                                Some(tr("File manager could not move dropped files to Trash"));
                            cx.notify();
                        }
                    });
                }
            })
            .detach();
            return;
        }
        if paths
            .iter()
            .any(|p| p.extension().is_some_and(|e| e == "desktop"))
        {
            // Require an exact path from the live installed application registry.
            // Never use basename matching, canonicalize untrusted symlinks, read
            // dropped Exec lines, or partially apply a mixed/unrecognised batch.
            let Some(ids) = paths
                .iter()
                .map(|p| {
                    self.catalog.applications().find_map(|(id, app)| {
                        (!app.bundle
                            && p.extension().is_some_and(|e| e == "desktop")
                            && p == Path::new(&app.path))
                        .then(|| id.to_owned())
                    })
                })
                .collect::<Option<Vec<_>>>()
            else {
                return;
            };
            let pos = w.mouse_position();
            let after = match direction {
                Direction::Bottom => pos.x.as_f32() >= slot.x + slot.w / 2.,
                _ => pos.y.as_f32() >= slot.y + slot.h / 2.,
            };
            let anchor = if target == APPS_KEY {
                self.pins.ids().first().map(|id| (id.clone(), false))
            } else if self.pins.ids().iter().any(|id| id == target) {
                Some((target.to_owned(), after))
            } else if self.groups.contains_key(target) {
                None
            } else {
                return;
            };
            self.edit_pins(
                move |pins| {
                    pins.place(&ids, anchor.as_ref().map(|(s, after)| (s.as_str(), *after)));
                },
                cx,
            );
            return;
        }
        // A normal file drop opens only in the chosen registered handler, and
        // only if *every* file's MIME type is supported. No default-handler fallback.
        let Some(entry) = self
            .catalog
            .get(target)
            .filter(|a| !a.bundle && !a.exec.is_empty() && !a.mime_types.is_empty())
            .cloned()
        else {
            return;
        };
        let paths = paths.to_vec();
        let task = cx.background_executor().spawn(async move {
            let ok = paths.iter().all(|p| {
                let ty = lawn_files::mime::type_for_file(p);
                entry.mime_types.iter().any(|m| {
                    m == &ty
                        || m.strip_suffix('*')
                            .is_some_and(|part| part.ends_with('/') && ty.starts_with(part))
                        || lawn_files::mime::inherits(&ty, m)
                })
            });
            (ok, entry, paths)
        });
        let epoch = self.tasks.epoch;
        let id = target.to_owned();
        cx.spawn(async move |weak, cx| {
            let (ok, entry, files) = task.await;
            let _ = weak.update(cx, |s: &mut Self, cx| {
                if !s.live_allowed() || s.tasks.epoch != epoch || s.catalog.get(&id) != Some(&entry)
                {
                    return;
                }
                if !ok {
                    s.error = Some(tr("This application cannot open all dropped files"));
                    cx.notify();
                    return;
                }
                // Keep the installed desktop entry as the program and all file
                // names as distinct absolute arguments, never a shell command.
                match Command::new("gio")
                    .arg("launch")
                    .arg("--")
                    .arg(entry.path)
                    .args(files)
                    .env_remove("WAYLAND_SOCKET")
                    .spawn()
                {
                    Ok(mut child) => {
                        cx.background_executor()
                            .spawn(async move {
                                let _ = child.wait();
                            })
                            .detach();
                    }
                    Err(_) => {
                        s.error = Some(tr("Cannot open dropped files"));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }
}

// Source: Cutefish DockWindow::onDragMoved at b9331fe (BSD-3-Clause;
// Copyright 2026 Reion Wong). Distances are *parent-local* logical pixels.
// The client has no right to ask for global DnD motion. The Wayland implicit
// pointer grab may deliver real out-of-surface motion and a release; if it
// doesn't (actual Leave, seat revocation, invisible generation), fail closed.
pub(super) fn track_pin_grab(
    owner: gpui::WeakEntity<NativeDock>,
    panel: RectI,
    thickness: i32,
    direction: Direction,
    w: &mut Window,
) {
    use gpui::DispatchPhase;
    let distance = move |pos: gpui::Point<gpui::Pixels>| match direction {
        Direction::Bottom => panel.y as f32 - pos.y.as_f32(),
        Direction::Left => pos.x.as_f32() - (panel.x + panel.width) as f32,
        Direction::Right => panel.x as f32 - pos.x.as_f32(),
    };
    let moving = owner.clone();
    w.on_mouse_event(move |ev: &gpui::MouseMoveEvent, phase, w, cx| {
        if phase != DispatchPhase::Capture {
            return;
        }
        let _ = moving.update(cx, |s, cx| {
            let Some((key, start)) = s.drag_start.as_ref() else {
                return;
            };
            if ev.pressed_button != Some(MouseButton::Left)
                || !s.interactive(w)
                || cx.has_active_drag()
            {
                s.cancel_gesture();
                cx.notify();
                return;
            }
            let delta = ev.position - *start;
            if !s.pins.ids().contains(key) || delta.x.as_f32().hypot(delta.y.as_f32()) < 10. {
                return;
            }
            let away = distance(ev.position);
            let armed = if away > 1.5 * thickness as f32 {
                true
            } else if away < 1.25 * thickness as f32 {
                false
            } else {
                s.tear_off_armed
            };
            if armed != s.tear_off_armed {
                s.tear_off_armed = armed;
                s.drag_consumed = true;
                s.pressed = None;
                s.drag_preview = None;
                cx.notify();
            }
        });
    });
    let releasing = owner.clone();
    w.on_mouse_event(move |ev: &gpui::MouseUpEvent, phase, w, cx| {
        if ev.button != MouseButton::Left || phase != DispatchPhase::Capture {
            return;
        }
        let _ = releasing.update(cx, |s, cx| {
            if !s.tear_off_armed {
                return;
            }
            let pin = s.drag_start.as_ref().map(|(id, _)| id.clone());
            s.cancel_gesture();
            if !cx.has_active_drag()
                && s.interactive(w)
                && distance(ev.position) >= 1.25 * thickness as f32
                && let Some(id) = pin
                && s.pins.ids().contains(&id)
            {
                s.edit_pins(
                    |p| {
                        p.unpin(&id);
                    },
                    cx,
                );
            }
            cx.notify();
            cx.stop_propagation();
        });
    });
    w.on_mouse_event(move |_: &gpui::MouseExitEvent, phase, _, cx| {
        if phase == DispatchPhase::Capture {
            let _ = owner.update(cx, |s, cx| {
                if s.drag_start.is_some() {
                    s.cancel_gesture();
                    cx.notify();
                }
            });
        }
    });
}
