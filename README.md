# Lawn Dock

Independent Rust client for the Lawn desktop. Uses GPUI Fast's genuine native
Wayland layer-shell role, with keyboard interactivity **none**; a separate
pin manager uses an ordinary toplevel. It does not emulate windows or inspect
processes to guess running applications.

## Current functionality

- Shared Lawn Toolkit ApplicationRegistry and DesktopEntry discovery, including
  filesystem change notifications and XDG desktop visibility. The registry
  handles legacy Cutefish `.app` directories through their registered handler.
  Normal desktop launch requests use GIO without interpreting Exec in a shell.
- Ordered, atomic pins under `$XDG_CONFIG_HOME/lawn-dock/pins`; all writers lock
  the same separate file. A local file-change subscription applies edits from
  either window or CLI without restarting. Right-click a pin for open, unpin,
  move left/right; use the + icon for the pin manager.
- Shared Toolkit theme lookup and raster loader at output scale, Toolkit
  read-only AppearanceWatcher for system palette and icon theme, and hover
  motion which requests frames only during its short transition (respects
  GPUI reduced-motion preference).
- Shared Lawn Framework TrashMonitor reports nonempty trash from native
  filesystem watches; open via Cutefish FileManager D-Bus (or system URI handler if absent), empty via the real
  TrashStore only after an explicit permanent-delete confirmation. File
  work happens off the GPUI thread; no host trash is touched by tests.
- One bottom-anchored native strip on the selected primary display.
  Initial extent is clamped to available logical width; icons scroll when
  crowded. Context actions stay inside the reserved strip. Rich floating
  menus, monitor hotplug, auto-hide and dynamic exclusive zones require
  further compositor integration.

No live foreign task controls, active-window markers, minimized thumbnails
or production compositor integration are claimed. Modern Medusium
`.bundle` packages are distinct from the legacy `.app` directory format:
the selected shared Toolkit registry does not yet discover their format.
A user can explicitly pin a local regular package file with
`--pin-bundle /absolute/path/App.bundle`; clicking it delegates to the
system MIME association (`gio open`, intended handler application/vnd.bundle.package).
The dock does not register MIME types, guess a handler, or inspect a package.
Installed ordinary desktop entries, including an installed Bundle-provided
launcher, work through the same desktop-entry launch route. The dock never
executes a package payload directly or parses a second package format.

## Build

Requires authenticated read access to the private Toolkit and Framework
repositories. `scripts/prepare-deps.sh` checks out the same exact versions as
Lawn Panel and rewrites only the copied Framework workspace manifest's
Toolkit source to the sibling checkout. Private code is not vendored.
Use Rust 1.101.0, native GPUI/Wayland, ICU and GIO dependencies.

```sh
bash scripts/prepare-deps.sh
cargo build --locked
cargo run -- --preview
cargo run -- --list
cargo run -- --pin org.gnome.Nautilus.desktop  # use an ID listed on your host
cargo run -- --pins
cargo run -- --move-left org.gnome.Nautilus.desktop
cargo run -- --unpin org.gnome.Nautilus.desktop
cargo run -- --dock
cargo test --locked --no-default-features
cargo test --locked --no-default-features --features files
cargo test --locked
```

Native mode explicitly fails instead of opening a fake xdg-toplevel on a
compositor without layer shell. Lawn's native session must implement the
[compositor contract](docs/compositor-contract.md). GUI visual correctness,
actual physical monitor/seat behaviour and live desktop services require a
real Wayland session; isolated service and CLI tests do not establish them.

CI preflight verifies formatting; full compilation/testing needs the
`LAWN_DEPENDENCIES_READ_TOKEN` repository secret scoped to Contents: read
for both private dependencies. No credentials or private sources are stored.

MIT. Shared dependencies keep their own licenses. Cutefish compositor dock
was reviewed for behaviour only; no original source copied.
