# Hand Gesture Mouse Controller

Control your computer's mouse with one hand in front of a webcam: move the cursor, click, drag and scroll. The program finds your hand in the camera picture with MediaPipe Hands. Everything happens on your own computer; no picture is saved or sent anywhere.

A Rust version is in [`rust/`](rust/README.md). It does the same and does not need Python.

## What you need

- A webcam
- Python 3.9, 3.10, 3.11 or 3.12 (64-bit). Newer Python versions do not work, because the MediaPipe version used here was not made for them.
- Windows, macOS 11 or newer, or Linux on an Intel or AMD computer

## Installation

1. Download the project and open a terminal in its folder:

   ```bash
   git clone https://github.com/MjakaMwise/Hand-Gesture-Mouse-Controller.git
   cd Hand-Gesture-Mouse-Controller
   ```

2. Make a virtual environment and switch it on:

   ```bash
   python -m venv venv
   venv\Scripts\activate        # Windows
   source venv/bin/activate     # macOS and Linux
   ```

   If you have several Python versions, name the right one, for example `py -3.12 -m venv venv` on Windows or `python3.12 -m venv venv` on macOS and Linux.

3. Install the libraries:

   ```bash
   pip install -r requirements.txt
   ```

   Use this file as it is. The newest MediaPipe no longer contains the hand tracking that this program uses.

On Linux you also need the package `python3-tk` (`sudo apt install python3-tk` on Ubuntu and Debian) and a session with X11; under Wayland the mouse may not move. On macOS, allow your terminal to use the Camera and Accessibility in System Settings > Privacy & Security.

## How to use

Start the program:

```bash
python mouse.py
```

A window shows your camera picture with your hand drawn in green. Sit so that your whole hand is in the picture.

| Action | Gesture |
|---|---|
| Move the cursor | Move your index finger |
| Left click | Touch your thumb with your index finger |
| Double click | Touch it twice quickly |
| Right click | Touch your thumb with your middle finger |
| Drag | Hold thumb and ring finger together, move, and open them to let go |
| Scroll | Make a fist with your thumb up or down |

Keep the other fingers up while you pinch. When all fingers bend, the program takes it for a closing hand and does not click. A click lands where the cursor was before you started to pinch.

Press `Esc` in the camera window, or close the window, to stop. If the cursor does something you do not want, push your real mouse into a corner of the screen: that stops the program too.

## Tips

- Good light and a calm background help.
- Move your hand slowly for a steadier cursor.
- Only one hand is tracked at a time.
- The settings for speed, pinching and scrolling are at the top of `mouse.py`, each with a short explanation.

## Tests

```bash
python -m unittest
```

The tests need no camera and do not touch your mouse. They use the positions of real hands, measured on photos of the ASL-HG data set (source and licence in `rust/tests/data/hands.txt`).

## Credits and licence

This project started from [Virtual-Mouse](https://github.com/whitehatboy005/Virtual-Mouse) by Harishkumar, published under the MIT License. The original copyright notice is in [NOTICE.md](NOTICE.md). This project is published under the GNU General Public License version 3, see [LICENSE.md](LICENSE.md).
