# Native application metadata and grouped actions

Right-clicking a live application's icon shows window titles first, then its
own menu, then the Dock actions. The menu is supplied by the actual toplevel,
not the desktop file. The active window's menu wins, otherwise the first
window with a menu is used. Open a submenu to see its children; Back returns
to the parent. Clicks on removed, disabled, reparented or changed rows are
not retargeted. Dynamic native menus can update after the pop-up opens.
Nested menus currently use an in-place page, not a second hover cascade.

A zero badge is hidden, 1–99 are shown literally, and ≥100 is shown as 99+.
For multiple windows on one connection the Dock shows the largest reported
count rather than counting one application badge multiple times. Badge and
actions disappear on loss of task authority. No timer or polling is required.

Applications using Lawn Toolkit may use normal-window `dock_menu` / native
`MainMenuMirror::for_dock_menu`. On either main-menu or Dock-menu mirror,
`set_dock_badge` returns false if the compositor lacks the v2 extension.
Protocol clients attach menus and badges to their own surface using
`cutefish_main_menu_manager_v1.set_dock_menu` / v2 `set_dock_badge`.
The system does **not** infer badge ownership from a Unity LauncherEntry URI,
PID, process name or an arbitrary D-Bus destination. Legacy Unity-only
clients therefore need an authenticated bridge or a native publisher.

Grouped Quit submits the exact displayed set of 2–64 existing tasks. The
compositor validates all members, the current session and the same single-use
press it uses for ordinary task actions. Requests are graceful; applications
can prompt, delay or decline. Mixed Wayland connections, ambiguous desktop
aliases, oversized groups and older deployments keep individual close actions.
Names are presentation metadata, not proof of application identity. A
replaced/new window is not silently added to an in-flight Quit.

Limits: 32 visible app rows, four levels, 160 UTF-8 bytes per label, 3000 wire
bytes per task snapshot. App icons, bitmaps, markup, bus addresses and command
strings are not interpreted. v1-only task managers still expose the original
per-window actions; application metadata requires negotiated task manager v2.

Menu ordering, count cap and badge geometry are based on Cutefish compositor
b9331fe (Reion Wong, BSD-3-Clause; see LICENSES/Cutefish-BSD-3-Clause.txt).
