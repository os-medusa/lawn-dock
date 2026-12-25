# Lawn Dock

An independent Rust dock for Lawn and Medusa OS. The initial version is an
application launcher and pin manager, with an explicit GPUI Fast 0.1.24
pin-manager preview and native Wayland layer-shell launcher mode. It is not a replacement for Lawn's current dock yet: Lawn does not expose layer-shell or dock window controls.

The launcher resolves XDG desktop-entry IDs (including nested paths, user
overrides, visibility and localized names), persists ordered pins under
`$XDG_CONFIG_HOME/lawn-dock/pins` (normally `~/.config/lawn-dock/pins`),
and delegates desktop-entry execution to GIO without a shell. Pin changes are
written atomically. Browsing uses an explicit refresh by restarting the preview;
there is no periodic idle polling. Do not edit pins concurrently in multiple
instances in this initial version.

## Build and try

Install Rust, GPUI Linux build dependencies, Vulkan/Mesa runtime and
`gio` (from glib2). On a development machine with Wayland:

```sh
cargo build --locked
cargo run -- --preview
cargo run -- --list
cargo run -- --pin org.gnome.Nautilus.desktop # use an actual ID from --list
cargo run -- --pins
cargo run -- --unpin org.gnome.Nautilus.desktop
# On a compositor with zwlr_layer_shell_v1, start the pinned launcher:
cargo run -- --dock
```

Without GUI: `cargo test --no-default-features`, `cargo run --locked --no-default-features -- --list`.

The pin-manager preview is intentionally an ordinary xdg-toplevel and may appear alongside
the running shell. It has a pinned launcher strip, application list, pin/unpin,
and launch. Its task model groups supplied snapshots by app ID, but no live
protocol adapter is wired and running/active window marks are not displayed.
Icon lookup is a limited raster preview fallback, not full theme inheritance.

The native mode uses GPUI's actual layer-shell API for a bottom-anchored
launcher with exclusive zone and no keyboard interactivity (not a disguised
xdg-toplevel). It does not fall back to a normal window if the role is
unsupported. On Lawn, this will require the compositor contract. Close the
native mode before using the pin-manager preview to change pins, then restart.
The native strip has a fixed startup extent and can scroll when crowded.

Live task enumeration/control, adaptive per-output placement, animations,
auto-hide, minimized thumbnails, and shell effects are pending the
[compositor contract](docs/compositor-contract.md). The temporary desktop
entry / raster icon backend will be replaced by the shared Lawn Toolkit
ApplicationRegistry and IconThemeLookup; it is not a parallel production
foundation. No compositor or other project repository was changed.

MIT.
