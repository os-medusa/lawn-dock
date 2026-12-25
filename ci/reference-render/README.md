# Original Dock reference render

The source is exact public Cutefish compositor revision
`b9331feaf41b332672d4f0d4302056552a5a8323`; only the checked/hash-pinned
test-export patch applies inside the disposable clone. The test renders the
production C++ DockWindow, DockIcon, native layout/presentation, and signed
Cutefish icon theme, not a recreated image. The existing real source tests
also cover floating/docked geometry and hover magnification.

The signed public Cutefish SDK/dependency archive checks and pinned Debian
fixture fonts match the previously qualified original Panel reference lane.
The Arch build image uses pinned base image digest, signature-verifies exact
Cutefish package filenames and hashes, extracts only needed SDK/artwork,
and records installed Arch dependency versions. No host package install,
credentials, host display, real bus or hardware. Runtime is a network-none,
nonroot read-only container with private no-service session/system D-Bus.

Fixture: 1440×960 logical output; source Launchpad, pinned folder/terminal,
Trash, and one real fake-task-model running Terminal dot; explicit theme,
floating and docked 3 edges, 54 and 72 logical icon size, opaque-backdrop
material declarations, settled Files hover magnification to 96. Each case
renders at 1×, 1.5×, 2×. Window and raw content PNGs, measured geometry
(slot/base/drawn icon, panel, divider, blur) and material metrics are retained.

The client content is *transparent*: original compositor renders glass
behind it. The actual original alpha/color/geometry can be compared to
actual GPUI source output, but neither the client capture nor glass parameter
comparison establishes physical KMS or compositor glass pixel parity.
