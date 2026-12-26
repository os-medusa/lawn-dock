# Native Dock boundary

The standalone Dock is the sole owner of its launcher, pins, task grouping,
local presentation and input hit tree. The compositor is the sole owner of
window state, seat/session authority, output topology, work areas and glass.

Native source contract reviewed at Lawn Compositor
[ea549f9](https://github.com/os-medusa/lawn-compositor/tree/ea549f9b44c1774728876da82c3249c24222059e);
original behavior is pinned to
[b9331fe](https://github.com/os-medusa/cutefish-compositor/tree/b9331feaf41b332672d4f0d4302056552a5a8323).

## Implemented contract

- Real wlr layer shell: bottom/left/right anchored, keyboard interactivity
  none. Logical configured extent drives the source-derived geometry. The
  resting exclusive zone is independent of magnification and menus.
- Cutefish creates one DockWindow and places it on the primary logical
  output, **not** one per monitor. Lawn keeps one process/connection and at
  most one Dock layer. A null output asks Lawn Compositor to pick the primary
  for its supervised Dock; on another compositor placement is its policy.
  If the primary changes, the old role closes and releases its input/zone
  before a new role maps. With no displays the process waits for a real
  display event. Bottom/left/right changes recreate the role the same way.
  The configured logical extent and per-window fractional scale drive the
  rendered geometry. No global pointer coordinates or screen polling.
- The supervised Dock binds lawn-toplevel-task-v1 on the existing GPUI Wayland
  connection. The compositor owns admission, epoch, state and opaque task
  identities. Metadata waits for initial list/task done; unavailable/secure
  state never guesses running tasks from process names. No second round trip.
- Each task operation requires a real, recent one-use press on the mapped
  Dock layer. Accepted/denied events are authoritative, never optimistic focus.
  Per-window menu actions are possible on the same layer; group Quit cannot
  manufacture many serials from one physical press.
- Input region and actionable hit tree are gated on successful matching role,
  extent and presentation generation. A failed rendered frame cannot expose
  a new invisible destructive action; secure withdrawal clears input. The
  exact typed strip layout may retain an already-presented admission during
  decorative-only repaint; every visible scrollable menu paint conservatively
  requires a fresh successful frame because GPUI owns the row scroll offset.
- Private cutefish-surface-blur-v1 carries exact Toolkit glass material on
  the same layer, with bounded off-edge geometry for source Docked shape.
  Ordinary unsupported compositor receives an opaque fallback, not simulated
  compositor glass.
- External Launchpad uses the existing service when present; otherwise one
  ordinary catalog-backed local window, with real search and pins. Requests
  are generation-scoped; no desktop-wide focus/placement claim.
- All animation advances only during actual motion. Native guest callbacks
  and Toolkit watchers deliver updates, not recurring polling.

## Required future compositor work

The optional v2 task manager accepts `set_edge_policy` on the supervised
Dock's own mapped top layer and compositor-assigned output. The WM uses
the same edge strip (5 logical pixels), delay and slide (200 ms), fullscreen
pointer constraints and maximized-window policy as its internal Dock. There
is no global pointer feed or second seat. AlwaysHide reserves zero;
intelligent hide yields the unmagnified reservation on maximized/fullscreen
outputs, and a temporary reveal never changes that reservation. A secure
withdrawal, unmap or replacement releases the capability. On older servers
auto modes stay visible and reserve zero; AlwaysShow keeps its ordinary
layer-shell reservation.

Minimized slots request optional single-window thumbnails through
`lawn_dock_preview_manager_v1`, never an output-capture manager. A slot
uses its application icon if the compositor cannot prove the window cache
is an isolated, current SDR repaint, including missing readback on the
active backend. No live capture, screen crop or Genie animation is needed.
Each current minimized window gets its own restore target on the Dock's
output. A hidden, other-workspace, vanished or revoked window cannot keep
an image. The compositor withdraws imagery when it hides the Dock itself.

Original app-provided DockMenu
and badges need actual scoped app-to-Dock state/events. A group-close operation
would need a server-validated group intent consuming a single real press;
per-window actions remain available. The Dock handles real inbound URI-list offers, registry-backed desktop
pins, MIME-checked file-to-app drops and a FileManager trash request. Internal
pin tear-off works only while a real implicit pointer grab supplies motion
and release. Passive labels are native parent-anchored, non-grabbing popups.
See [scope and remaining gaps](dock-interaction.md); none requires guessed
global coordinates. Source opaque backdrop policy for maximized/fullscreen and
desktop appearance needs a real output-scoped feed.

See protocol source at the pinned compositor revision and the in-repository
XML for the task-management wire contract.
