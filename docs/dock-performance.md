# Dock animation performance

Scope: the native Dock layer at `34de19fb2ebd624425cd6beec36a603be149350d`,
GPUI Fast 0.1.24 and Toolkit `85f7dcd1fc710a57471da3f6140fc446ff237be4`.
The following findings are source/fixture measurements, not a measurement of
physical GPU frame times.

* The native layer intentionally accepts no keyboard focus. GPUI's default
  inactive interval is 33.333 ms; it applies when sustained high-rate input
  is absent. Opt out for this layer, not for the framework globally. Retain
  the low-power and thermal intervals and the demand-driven frame scheduler.
* Magnification already integrates a critically damped spring analytically;
  use elapsed monotonic time for both spring and reveal progress rather than
  clamping each tick to 16.67 ms. In a deterministic sequence starting at
  time zero, the old 30 Hz motion settled after 266.7 ms; the corrected model
  settles after 133.3 ms at both 30 and 60 Hz (nominal 140 ms including the
  initial tick), and 125 ms at 120 Hz. Missed callbacks no longer extend the
  animation. No additional animation frames are requested at rest.
* Running-dot raster masks use a 16-phase physical-pixel grid. The maximum
  positional error is 1/32 physical pixel; integer and quarter-pixel phases
  preserve the original AA raster. The existing 64-entry bound is preserved,
  evicting the least recently used mask, not the entire cache. In a 90-frame
  synthetic sweep with 12 running icons, 1920 wide, 1.5 scale and 96px
  magnification, the exact-phase baseline had 523/1080 misses and 8 full
  invalidations; the quantized cache has 16/1080 misses and no eviction.
* The compositor's pending backdrop geometry and material are independent.
  On a geometry-only change send only the geometry request, not six
  unchanged material/lighting/tint/saturation/rim/enable requests. Emit each
  material group only when its encoded values change; on a new surface or
  after revocation send the full state. The actual Wayland wire fixture
  checks the request sequence, including removal and re-admission.

Production GPUI still presents the entire transparent layer surface on a
changed frame; this change does not claim incremental GPU damage or replace
its rendering backend. Actual frame pacing, GPU load and native blur cost
require a real Wayland session. For an A/B check compare identical pointer
sweeps on an idle desktop and at 60/120 Hz, then repeat with Solid and Glass
materials to isolate compositor blur cost.

Regression checks:

```
cargo test --locked --no-default-features --features compositor-protocols --lib
cargo test --locked --bin lawn-dock
cargo check --locked --all-targets
```
