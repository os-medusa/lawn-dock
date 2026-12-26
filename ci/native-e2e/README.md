# Native supervised Dock integration

The actual production `lawn-dock --dock` is built from the Dock source under
test. The fixture uses the exact public compositor commit
`ea549f9b44c1774728876da82c3249c24222059e` and its original pinned Toolkit.
The checked/hash-pinned patches are applied **only** inside its disposable
test checkout. The small existing socket-retirement compatibility prerequisite
was independently verified by the Panel lane; the new Dock test adds no
production authority, headless privilege bypass, or compositor code publication.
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
