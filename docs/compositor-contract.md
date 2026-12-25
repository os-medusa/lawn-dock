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


## Stage 2 client implementation

The handwritten desktop-entry scanner and manual raster directory lookup
have been removed. The exact Toolkit revision
[05facb2](https://github.com/os-medusa/lawn-toolkit/tree/05facb22b33c24c1bb4f5f166d25b420b448a989)
owns registry, desktop entries, icon resolution and appearance; the exact
Framework revision
[65c0f0d](https://github.com/os-medusa/lawn-framework/tree/65c0f0d0b60c8a990d07ce1803e318060ead1ae1)
owns trash monitoring and file operations. Their non-Send Toolkit event-loop
state stays on one service thread; GPUI receives value snapshots via a wakeable
channel, no recurring UI poll. Shared watchers may retry failed watch
installation using their existing backoff.

Existing external CLI IDs still use .desktop; Toolkit's registry IDs omit that
suffix. Legacy .app bundle IDs are absolute paths and dispatch through the
installed handler from the registry. Independent .bundle format discovery
awaits a shared registry API. An explicit user-chosen regular .bundle file
can be pinned and opened through the host's registered MIME association.
No MIME aliases, package parser or direct payload execution were added.

Right-click commands are an actual in-surface action strip; no imitation of
xdg-popup or global coordinate control. Native extent remains fixed until
restart (scrolling bounded content, primary display only). For live per-output
dock windows, expose output geometry and layer configure events, allow
reserved extent changes independent of the animated visible area, and handle
output removal. No compositor patches in this repository.

Remaining compositor-owned behaviour corresponds to upstream
[DockWindow interaction](https://github.com/cutefishos/cutefish-compositor/blob/1140e1204f21f9ba75d1221a5c87db1da2d8cf66/src/shell/dock/dock_window_interaction.cpp),
[DockModel](https://github.com/cutefishos/cutefish-compositor/blob/1140e1204f21f9ba75d1221a5c87db1da2d8cf66/src/shell/dock/dock_model.cpp),
and [DockMagnifier](https://github.com/cutefishos/cutefish-compositor/blob/1140e1204f21f9ba75d1221a5c87db1da2d8cf66/src/shell/dock/dock_magnification.cpp):
window activation/cycling, running and pinned grouping, app-owned dock menus,
drag/minimize target rectangles, and magnification across neighbouring icons
which must not cause work-area changes. The client must use the real privileged
toplevel management extension, with lifecycle and action outcome events, to
implement this; no fallback based on PIDs, titles or a process list.

No modifications were made to the Compositor, Toolkit, or Framework repositories.
