# HarfFlip for Mac

**Why:** the same problem exists on Macs: text typed with the keyboard in the wrong language.

**Goal:** same behaviour as on Windows. The shortcut flips what was just typed, or the selected text, then switches the keyboard language. Pressing again flips typed text back.

**Shortcut:** fn + Space. Every MacBook has the fn key, bottom left; newer ones also print 🌐 on it. Control + Option + Command + Space does the same, for keyboards without fn (most not made by Apple). Known clash: Wispr Flow uses fn + Space.

**Not now:** a shortcut picker, a paid Apple certificate, the App Store, automatic updates.

**Approaches:** sharing the Rust flipping logic with new Mac code around it (chosen), or a separate Swift app (every fix would be made twice).

**How it fits together**
- `src/convert.rs`, `src/typed.rs`: shared flipping logic. `src/windows/`, `src/mac/`: everything that talks to the system.
- Layouts come from macOS itself, because Apple's Arabic layouts differ from the Windows ones.
- macOS autocorrects while typing, so the text before the cursor is read back through Accessibility before erasing. Apps that don't answer get the plain letter count, as on Windows.
- Selected text is replaced through Accessibility where the app allows it, otherwise by copy and paste with the clipboard restored.
- Keys are only listened to while the Accessibility permission is granted.

**Done when:** the checks in `examples/mac_check.rs` pass on GitHub's Mac, and a person has tried a real keyboard in Word, WhatsApp, Chrome and Notes. Nothing is released before that.
