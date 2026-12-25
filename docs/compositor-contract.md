# Compositor contract for a standalone Lawn Dock

The dock is an independent client. It owns launcher UI, pinned desktop IDs,
task grouping, appearance and input hit testing inside its surface. The
compositor owns output placement, focus, stacking, work areas, security,
window lifecycles and rendering effects. Neither process reads the other's
private memory or configuration.

## Actual state observed in Lawn Compositor

The following references are the source on the observed main branch, not
claims that these protocols are advertised in a complete session:

* [cutefish-shell-v1.xml](https://github.com/os-medusa/lawn-compositor/blob/262736ce064e4895c294ebdab6c2da26cb9fbe04/protocols/cutefish-shell-v1.xml)
  extends xdg-shell with only a **desktop** role. It requires a trusted
  session connection, and has a no-focus policy, logical output selection
  and work-area events. It cannot assign the dock role or reserve a dock strut.
* [protocols/mod.rs](https://github.com/os-medusa/lawn-compositor/blob/262736ce064e4895c294ebdab6c2da26cb9fbe04/src/wayland/protocols/mod.rs)
  lists registered adapters, including xdg activation, background effect,
  foreign toplevel list and shell metadata, but no layer shell or foreign
  toplevel management adapter.
* [foreign_toplevel_list.rs](https://github.com/os-medusa/lawn-compositor/blob/262736ce064e4895c294ebdab6c2da26cb9fbe04/src/wayland/protocols/foreign_toplevel_list.rs)
  implements restricted ext-foreign-toplevel-list; it provides identity,
  app ID, title, and done/closed lifecycle, not activate/minimize/restore.
  xdg-activation is not permission to activate arbitrary foreign surfaces.
* [port status](https://github.com/os-medusa/lawn-compositor/blob/262736ce064e4895c294ebdab6c2da26cb9fbe04/docs/port-status.md)
  stages 142–159 describe in-process dock geometry, presentation, settings,
  task grouping, action and minimized-window model. They are not a wire API.
  Native stage models must not become a second production dock when the
  standalone dock becomes authoritative.
* [README](https://github.com/os-medusa/lawn-compositor/blob/262736ce064e4895c294ebdab6c2da26cb9fbe04/README.md)
  describes an experimental no-DRM executable without a rendered desktop.

## Required architecture before production

1. **Surface and placement:** implement `zwlr_layer_shell_v1` for ecosystem
   interoperability; a top layer-surface anchored to the bottom output edge with
   a compositor-configured size, keyboard interactivity 'none', margins and
   explicit exclusive-zone reservation. Use output lifecycle and fractional
   scale/viewport protocols, never client-selected global xdg-toplevel
   coordinates. For floating docks, reserve only the intended resting band;
   input regions track the visible interactive area. Keep moving/magnified
   pixels independent from work-area changes. Fullscreen and auto-hide
   decisions are compositor policy, exposed as state/events if required.
2. **Event-based list and controls:** reuse ext-foreign-toplevel-list as the
   inventory, with batched metadata and stable per-session lifetime. Expose
   task state (active, minimized, workspace/output assignments) and controlled
   activate/minimize/restore/close. `zwlr_foreign_toplevel_management_v1`
   is a compatibility option; decide before implementation whether to use
   it or design a narrowly scoped native extension keyed to ext handles.
   Do not invent duplicate identities. Dock must not infer active windows
   from PIDs, titles or process ownership. A click may request activation,
   but only the compositor decides focus. Stale handles must be harmless.
3. **Visual effects:** use existing ext-background-effect support for the
   background blur region. Composer-managed occlusion and clipping, rounded
   input regions, proper fractional scaling and transient frame callbacks.
   Rich glass materials and minimize/restore targets may require a narrowly
   scoped versioned extension, not a screen capture by the dock. Expose
   logical target rectangles only if the compositor needs icon endpoints for
   its existing animation. Clear targets on destruction or output changes.
4. **Trust and lifetime:** session launches the dock and grants only required
   privileges, per actual client connection; do not grant authority by UID,
   comm name or claimed app ID. Extend current single trusted-session model
   into per-component capabilities (dock, panel, desktop etc.), revoke on
   disconnect/restart, and never let arbitrary apps enumerate sensitive
   windows or perform privileged control. No polling, global keyboard grab,
   D-Bus shell for raw commands, or copied compositor state.

## Client-side implementation

GPUI Fast 0.1.24 already provides `WindowKind::LayerShell(LayerShellOptions)`
with native Wayland configure/ack, anchors, exclusive zones and keyboard
interactivity. The dock uses this API, on the same event queue as its renderer;
there is no second connection or fake xdg position. It explicitly fails when
the compositor cannot create a layer surface. The ordinary preview remains
available separately. Production per-output lifecycle, adaptive extent,
blur region and autohide remain pending. No GPUI patch is needed for the
initial layer-surface.

The current launcher discovery and raster lookup are deliberately disposable
preview adapters, only until the shared private Toolkit can be linked.
Use `ApplicationRegistry::create` / `instance`, `applications`,
`installed_by_id`, `by_id`, `resolve_window` and its scan/change signals
from [application_registry.rs](https://github.com/os-medusa/lawn-toolkit/blob/6e6d8d84eb244cd2f2b67abc627f556a378a10b1/src/base/application_registry.rs);
this provides desktop/Bundle discovery, monitoring and window matching.
Use the shared [DesktopEntry](https://github.com/os-medusa/lawn-toolkit/blob/6e6d8d84eb244cd2f2b67abc627f556a378a10b1/src/base/desktop_entry.rs)
parser and [IconThemeLookup::resolve](https://github.com/os-medusa/lawn-toolkit/blob/6e6d8d84eb244cd2f2b67abc627f556a378a10b1/src/ui/icon_theme_lookup.rs)
for cached, size/scale-aware icon resolution. Replace the current discovery
adapter rather than maintain a second implementation. Integrate the shared
event loop with GPUI without blocking either queue. No new Toolkit API is
requested for these features; acquiring authenticated access to the pinned
private dependency is the blocker in this cloud workspace.

No modifications to Lawn Compositor or Toolkit were made by this project.
