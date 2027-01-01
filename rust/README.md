# Hand Mouse (Rust)

A Rust version of `mouse.py`. It builds to a single program with the hand tracking
models included, so Python and MediaPipe are not needed.

## Build and run

Needs [Rust](https://rustup.rs) 1.94 or newer. On Linux, also install `libclang-dev`.

```bash
cargo run --release
```

To use another camera, add its number, e.g. `cargo run --release -- 1`.
Press `Esc` in the preview window to quit.

On macOS, allow Camera and Accessibility access when asked. On Linux, mouse control
uses X11. It also works under Wayland through XWayland (tested on Ubuntu 26.04 with
GNOME 50). If the desktop asks to allow remote control, accept it.

## Gestures

| Action | Gesture |
|---|---|
| Move cursor | Point with your index finger |
| Left click | Pinch thumb and index finger |
| Double click | Pinch thumb and index finger twice quickly |
| Right click | Pinch thumb and middle finger |
| Drag | Hold thumb and ring finger together |
| Scroll | Make a fist with your thumb up or down |

Keep the other fingers up while you pinch. When all fingers bend, the program takes it
for a closing hand and does not click. A click lands where the cursor was before you
started to pinch.

Sensitivity settings are at the top of `src/gestures.rs`.

## Code

- `src/tracker.rs` finds the 21 hand landmarks, following MediaPipe's pipeline
- `src/gestures.rs` turns landmarks into mouse actions
- `src/main.rs` connects the camera, mouse and preview window

Run the tests with `cargo test`. They need no camera and do not touch your mouse.

## Credits

This version follows `mouse.py` of this repository, which started from another project.
See [NOTICE.md](../NOTICE.md).
