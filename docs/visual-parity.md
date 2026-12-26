# Dock source parity and validation

Reference source: Cutefish compositor
[b9331feaf41b332672d4f0d4302056552a5a8323](https://github.com/os-medusa/cutefish-compositor/tree/b9331feaf41b332672d4f0d4302056552a5a8323).
Its original DockWindow and FakeTaskWindows test produce the reference PNGs
from the actual C++ view, not an imitation. The workflow applies only a
test exporter, verifies the exact original source tree and uses an isolated
signed Arch dependency image. The native capture uses the actual production
StripState, DockLayout and render_strip through GPUI/WGPU at 1, 1.5 and 2
physical raster scales. The same authenticated original icons and Noto fonts
are prepared independently; visual fixture preflight rejects a missing icon
or any icon resolved outside the supplied reference theme.

## Source comparison

The 36 cases cover floating/docked orientation, light/dark, ordinary and
large icons and settled magnification. The logical reference output stays
fixed at its original fixture's scale; physical raster scale varies with the
actual Toolkit capture. Native fractional-output layout is tested separately.
Geometry and state comparisons are mandatory; RGB/alpha comparisons expose
remaining raster differences rather than asserting pixel identity across
different rendering engines. Client-only captures cannot see compositor glass
pixels. The material declarations are compared where actually available;
the original authoritative opaque-backdrop state is not fabricated.

The final actual native/source comparison passed all 36 geometry/state cases
with no differences; common material declarations also had no differences.
All 36 divider crops are byte-identical in black and white composition; all
36 running-dot support boxes/masks match, maximum residual RGB error 2/255.
The comparator uses the original transformed Window::grab premultiplied
output, not the flat View::grab (which omits magnification transforms).
105/108 non-trash icon comparisons pass the existing diagnostic pixel gate;
36 Trash crops and 3 transformed icon crops retain raster/sampling residuals.
No comparison threshold was relaxed, and no production HiDPI degradation was
introduced to imitate the original flat capture.

The independently measured original source C++ versus Rust pure presentation
oracle covered 36 logical cases / 2,448 scalar fields (maximum floating-point
delta 1.14e-13) and 1,595 motion state rows / 11,579 scalar fields (maximum
delta 6.94e-18). The restored source stage's full native source suite passes
51 tests, including real Wayland socketpair protocol state/authority,
presentation generation, matching actual press/release, native menu metrics,
catalog and actual private trash fixture. Headless models and CLI were
validated separately. Test count is for this source stage, not hardware.

## Current limits

The compositor owns desktop-wide glass, opaque-backdrop policy, dynamic edge
reveal/fullscreen collision, actual work area and minimized capture. A native
layer reserves the visible resting source strip and accepts only correctly
presented actual hit-test regions. It does not guess compositor state or
synthesize task authority. Launchpad's ordinary fallback exposes actual
catalog, search and pins but cannot impersonate a compositor-owned shell
panel or the separate original favorites database. Further contract details:
[compositor-contract.md](compositor-contract.md).

The native supervised subprocess fixture also exercises actual real input
activation, minimized restore, secure empty/withdrawal and re-admission,
stale held press rejection, fresh restore and normal EOF cleanup of layer,
tasks, authority and resting reservation. This is a real isolated headless
compositor session, not a physical desktop.

This does not claim physical monitor/GPU/seat measurements or complete
pixel equality. Automated visual tests use lavapipe and explicit private
fixture state. Source code tests and hosted runtime fixtures remain
independent of package publication.
