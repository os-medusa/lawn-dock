# Native supervised Dock integration

The actual production `lawn-dock --dock` is built from the Dock source under
test. The fixture uses the exact public compositor commit
`66a015de5e97ff63e3577bf3b5e6884c57a27f86` and its original pinned Toolkit.
The checked/hash-pinned subprocess fixture is applied **only** inside its
disposable test checkout. Socket retirement and its four regression tests
are already upstream. The fixture adds no production authority or compositor
code publication.
Original compositor and Chromium BSD notices remain attached.

The hosted CPU lavapipe lane drops process capabilities and uses a private
inherited anonymous Wayland socket, private synthetic desktop/catalog pins,
and real mapped compositor SHM task windows. It tests the actual scoped task
manager, real Dock layer, input region, reserved work area, protected window
exclusion, fresh pointer activation/restore after actual target hover and pressed-buffer
commits with real headless frame callbacks completed, revoked/re-admitted task epochs,
a pre-revocation press/post-re-admission release that cannot launch or modify
pins, and cooperative actual terminal Wayland EOF/reaping. No fake serials,
real user desktop, physical KMS, login manager, or actual D-Bus services.
The independent original/native visual reference lane measures raster/style;
this subprocess fixture does not claim physical GPU or glass shader parity.
