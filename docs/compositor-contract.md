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

The current client cannot invent compositor-owned collision/fullscreen,
per-output workarea or edge-reveal authority. Until a real scoped contract is
available, AlwaysHide and intelligent hide use visible resting reservation;
changing edge requires restart. Multi-output lifecycle/reveal must handle
monitor removal and fractional logical geometry without duplicate struts.

Native minimized task previews/genie animation need explicit compositor
capture/target ownership, never screen scraping. Original app-provided DockMenu
and badges need actual scoped app-to-Dock state/events. A group-close operation
would need a server-validated group intent consuming a single real press;
per-window actions remain available. External desktop file drops/tear-off and
source tooltip placement need actual extension support, not guessed global
coordinates. Source opaque backdrop policy for maximized/fullscreen and
desktop appearance needs a real output-scoped feed. The native client does not
patch the compositor, Toolkit, or Framework.

See protocol source at the pinned compositor revision and the in-repository
XML for the task-management wire contract.
