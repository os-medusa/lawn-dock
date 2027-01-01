# Lawn Dock

Independent Rust client for the Lawn desktop. Uses GPUI Fast's genuine native
Wayland layer-shell role, with keyboard interactivity **none**; a separate
pin manager uses an ordinary toplevel. It does not emulate windows or inspect
processes to guess running applications.

## Current functionality

- Cutefish-derived original Dock layout, floating/docked geometry, left/bottom/right
  anchors, light/dark glass material, icon magnification, keyed motion, launch
  bounce, running dots and source menu shape. Original assets and notices are
  retained in assets/ and LICENSES/.
- Shared Toolkit application registry, icon lookup, read-only appearance and
  native filesystem watchers; shared Framework trash operations. Ordered
  atomic pins and CLI edits remain compatible. Launches use real GIO requests;
  no shell interpretation of desktop Exec. Explicit regular .bundle pins
  delegate through the host MIME association, not a second package parser.
- Supervised native Lawn task inventory and activation/minimize/restore/close
  with actual opaque task identities and native one-use press authority.
  Ordinary unsupported sessions do not fabricate running windows.
- Actual same-layer task menus and input region; native compositor glass where
  authorized. Source rest reservation stays independent of animated geometry.
  The ordinary catalog fallback uses Toolkit's exact-position window-local
  deferred layer backed by gpui-base; it keeps its measured origin, original
  menu shape/dismissal and captured parent admission. Native task menus keep
  their inline layer, frame gate, semantic action token and real input serial.
- Independent Lawn Classic/FullScreen providers selected in Lawn Settings → Dock & Desktop.
  An ordinary catalog-backed fallback is used only when no preference was set
  and the default Classic provider is verifiably not installed. An explicit
  selection or a transport failure is never replaced by a different launcher. Trash uses actual service or URI
  handler, with explicit permanent deletion confirmation.
- Event-driven state and animation only while moving.

For current compositor-owned limitations (dynamic reveal, application menus,
minimized capture and workarea), see the compositor contract. The source
reference workflow compares real original C++ and Rust GPUI rendering at
1x/1.5x/2x; compositor glass pixels are not represented by a client-only capture.

## Build

The Toolkit and Framework source repositories are public.
`scripts/prepare-deps.sh` resolves Toolkit's public `main` branch once and
checks out that exact commit for local builds and CI. Set
`LAWN_DOCK_TOOLKIT_REV=<full commit SHA>` to reproduce a previously selected
Toolkit snapshot. Framework follows main as well; only its copied workspace
manifest's original Toolkit source is rewritten to the sibling checkout.
The disposable native integration fixture retains its independent compositor
and Toolkit pins. The pinned official GPUI Fast 0.1.24 Linux crate is prepared from its authenticated archive and narrow native Wayland patch; dependency source is not vendored.
Use Rust 1.101.0, native GPUI/Wayland, ICU and GIO dependencies. Toolkit and Framework default to main; package builds replay exact `LAWN_DOCK_TOOLKIT_REV` and `LAWN_DOCK_FRAMEWORK_REV` snapshots and preserve the generated lock.

```sh
bash scripts/prepare-deps.sh
cargo generate-lockfile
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
cargo test --locked --features popup-test-support
```
The opt-in popup tests exercise actual GPUI Fast layout and input dispatch in
its TestApp at logical scale 1, 1.5 and 2, not a native Wayland compositor.
They compare the previous inline and shared exact-position fallback, disabled
rows, release outside, dismissal, focus, and parent revocation. The source
native menu geometry and reservation are separately checked; these tests do
not fabricate native seat/configure/commit authority.

Native mode explicitly fails instead of opening a fake xdg-toplevel on a
compositor without layer shell. Lawn's native session must implement the
[compositor contract](docs/compositor-contract.md). GUI visual correctness,
actual physical monitor/seat behaviour and live desktop services require a
real Wayland session; isolated service and CLI tests do not establish them.

CI checks the resolved public dependency revisions, formatting, source tests and native compilation. No credentials are stored.

MIT. Shared dependencies keep their own licenses. Cutefish compositor dock
was reviewed for behaviour only; no original source copied. Repeated source
headers are preserved verbatim, with their file associations, in
[SOURCE-NOTICES.txt](SOURCE-NOTICES.txt). These historical
notices do not claim authorship of new Lawn Rust code.

The narrow GPUI Fast Linux patch modifies the upstream Wayland platform/host
extension files from the exact official 0.1.24 crate, retaining its source
headers. Its original Apache-2.0 license is in LICENSES/GPUI-Apache-2.0.txt.
Toolkit's new popup presentation uses gpui-base 1.1.0 (Apache-2.0, Longbridge,
LICENSES/GPUI-Base-Apache-2.0.txt). Do not enable its default GPUI backend or
gpui-component: Dock continues to use exactly one GPUI Fast 0.1.24 runtime.
The Dock retains its existing authenticated native Fast patch; the separate
Toolkit Scroller Wayland finger-phase patch is **not** combined with the Dock
transport by this migration. Native Scroller phase behavior is not qualified
here. A generic Popup/PopoverState/focus trap
would introduce different focus and positioning semantics, and a
beyond-window layer is not the compositor-admitted Dock task surface.

### Dock preferences

The Dock owns `$XDG_CONFIG_HOME/medusium/ru.medusium.lawn.Dock.toml`
(default `~/.config/medusium/ru.medusium.lawn.Dock.toml`). It no longer reads
`cutefish/shell.conf`. CLI and pointer edits share one lock and atomically
replace the file, preserving unrelated keys and comments.
On first start the former Lawn-only `lawn-dock/pins` list, including an empty
one, takes precedence over default installed apps. An explicit empty
`pinned = []` is never reseeded.

```toml
pinned = ["org.gnome.Nautilus.desktop", "org.mozilla.firefox.desktop"]

[dock]
direction = "bottom"       # bottom, left, right
style = "floating"         # floating, docked
visibility = "always-show" # always-show, always-hide, intellihide
overview = "keep-visible"  # keep-visible, hide; independent of visibility
icon_size = 54
magnified_icon_size = 0
edge_margins = 10
material = "glass"          # glass, frosted, solid
glass_tint = 0.5             # glass only
minimized_area = true
```

Right-click the Apps icon to select a material, or use
`lawn-dock --material frosted` (the change is picked up by the running Dock).
Solid removes the compositor backdrop; glass and frosted retain the opaque
fallback when the compositor cannot provide it.
