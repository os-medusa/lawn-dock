# Standalone Dock interactions

Reference: `os-medusa/cutefish-compositor` at
`b9331feaf41b332672d4f0d4302056552a5a8323`, especially
`src/shell/dock/{dock_window_interaction,dock_model,dock_tooltip}.cpp`.
This is a source comparison, **not a claim of runtime or pixel equivalence**.

| Interaction | Standalone contract |
| --- | --- |
| File-manager drag of installed .desktop files onto the application strip | Accept GPUI's real native file offer on a submitted release over a presented slot. Match its exact path to an installed, visible application registry entry. A same-basename external file, mixed batch or unknown entry is rejected. The whole bounded group moves atomically, preserving offered order. Neither parsing nor executing a dropped desktop file is permitted. |
| Ordinary file drop on an application | After the drop, resolve all offered MIME types off the UI thread; check the installed target's declared types, inheritance and wildcard. Recheck target identity and seat admission before calling GIO with the trusted installed desktop entry and individual absolute file arguments. |
| File drop on Trash | Forward the native drop to the existing session FileManager's moveToTrash method. If unavailable, report the failure; never permanently delete files and never retry a potentially accepted move via a second path. |
| Pin order | Slot positions are captured on the initiating real press, so previews do not move their own hit targets. Local pin edits can also promote a registered running application. Commit only on release against the current presentation and current persistent list. |
| Tear off | Relative to the rest panel, arm above 1.5 times the dock thickness and disarm below 1.25 times; applies to movable pins only. Only native surface-local pointer input during an implicit grab can arm and remove; an actual Wayland leave or secure-state change cancels. Does not start a global compositor drag. |
| Tooltip | An actual non-grabbing anchored popup, pointer-transparent with no keyboard focus or exclusive zone. Opens on hover; the prior item's 150 ms hide is cancelled by the next item. Bottom uses an arrow and side docks use arrowless bubbles; position constraints are handled by the compositor. |

## Differences retained

- GPUI Fast 0.1.24's native inbound path decoder accepts `text/uri-list`, not Cutefish's private `application/x-cutefish-desktop-id`, `application/x-cutefish-dock-app-id` or window-ID MIME payloads. No private payload, offer negotiation or serial is inferred from a path. Consequently an application exposing *only* a private MIME type is not equivalent to a file-manager drop.
- No outside-surface global drag image, animated return, cursor-attached Remove bubble, or drop-on-foreign-surface/seat target authority is assumed. Only local implicit-grab pin tear-off is implemented.
- For regular file drops, type compatibility is checked at commit, not previewed per incoming MIME type during hover. Delayed auto-raise of a background app during another client's drag requires dedicated compositor-authorized handling.
- Popup anchor is sampled at hover entry, within the real parent geometry. GPUI exposes opening a native popup but not live xdg-positioner reposition; bounce-follow and re-aiming the arrow after a constraint-slide differ. Tooltip opaque fill is used in lieu of claiming native glass without a popup-specific material binding.
- The two independent settings files are intentional: Dock shape/visibility/pins belong to Dock; provider selection belongs to the shared LauncherSelection contract, not Cutefish.
