import math
import sys
import time
from collections import deque

import cv2
import mediapipe as mp
import pyautogui

WINDOW = 'Virtual Mouse'

# Constants for drawing
CIRCLE_RADIUS = 5
CIRCLE_COLOR = (0, 235, 0)  # Green
CIRCLE_THICKNESS = -1  # Filled circle
LINE_COLOR = (0, 255, 0)  # Green
LINE_THICKNESS = 2

# Tuning
SMOOTHING_ALPHA = 0.5  # 0-1: lower is steadier but slower to follow, 1 disables smoothing
SCREEN_BOTTOM = 0.7  # Height in the picture that reaches the bottom of the screen; lower down the hand gets cut off
PROCESS_EVERY_N_FRAMES = 3
PINCH_START = 0.25  # Fingertip gap that starts a pinch, as a fraction of palm length
PINCH_END = 0.35  # Larger gap that ends it, so a pinch does not flicker on and off
PINCH_BEND = 0.2  # How much more a pinching finger must be bent than the fingers next to it, see stretch()
CLEAR_BEND = 0.5  # With this difference a pinch counts at once
PINCH_SECONDS = 0.08  # A less clear one must last this long, because a closing hand looks like it for a moment
AIM_SECONDS = 0.8  # How long the way of the cursor is remembered, to click where it was before the hand closed
DOUBLE_CLICK_SECONDS = 0.5  # Max time between two pinches for a double click
MAX_MISSED_DETECTIONS = 3  # Detections without a hand before a drag is released
# One scroll step, about ten of them a second. PyAutoGUI counts in 1/120 of a wheel click on Windows,
# in lines on a Mac and in whole wheel clicks on Linux. Increase the value to scroll faster.
SCROLL_AMOUNT = {"win32": 100, "darwin": 3}.get(sys.platform, 1)
SCROLL_THUMB_OFFSET = 0.25  # How far the thumb must be above or below the wrist to scroll, in palm lengths
THUMB_OUT = 0.6  # How far the thumb must stick out from the index knuckle to scroll, in palm lengths
CURLED = 1.2  # A finger that stretches less than this is curled in, see stretch()

# MediaPipe hand landmark ids
WRIST, THUMB_TIP, INDEX_BASE, INDEX_TIP, MIDDLE_BASE, MIDDLE_TIP, RING_TIP, PINKY_TIP = 0, 4, 5, 8, 9, 12, 16, 20

# PyAutoGUI sleeps 0.1s after every call by default, which stalls the video loop
pyautogui.PAUSE = 0

def init_webcam():
    cap = cv2.VideoCapture(0)
    cap.set(cv2.CAP_PROP_FRAME_WIDTH, 640)  # Reduce resolution for performance
    cap.set(cv2.CAP_PROP_FRAME_HEIGHT, 480)
    if not cap.isOpened():
        raise RuntimeError("Error: Could not open video device.")
    return cap

def process_frame(frame):
    frame = cv2.flip(frame, 1)  # Flip horizontally for a more intuitive user experience
    rgb_frame = cv2.cvtColor(frame, cv2.COLOR_BGR2RGB)
    return frame, rgb_frame

def draw_landmarks(frame, hands, drawing_utils):
    for hand in hands:
        drawing_utils.draw_landmarks(frame, hand)
        landmarks = hand.landmark
        for landmark in landmarks:
            x = int(landmark.x * frame.shape[1])
            y = int(landmark.y * frame.shape[0])
            cv2.circle(frame, (x, y), CIRCLE_RADIUS, CIRCLE_COLOR, CIRCLE_THICKNESS)
        for connection in mp.solutions.hands.HAND_CONNECTIONS:
            start_idx, end_idx = connection
            start_x = int(landmarks[start_idx].x * frame.shape[1])
            start_y = int(landmarks[start_idx].y * frame.shape[0])
            end_x = int(landmarks[end_idx].x * frame.shape[1])
            end_y = int(landmarks[end_idx].y * frame.shape[0])
            cv2.line(frame, (start_x, start_y), (end_x, end_y), LINE_COLOR, LINE_THICKNESS)
    return landmarks

def get_landmark_coordinates(landmarks, frame_width, frame_height):
    coords = {}
    for id, landmark in enumerate(landmarks):
        x = int(landmark.x * frame_width)
        y = int(landmark.y * frame_height)
        coords[id] = (x, y)
    return coords

def map_to_screen(coords, screen_width, screen_height, frame_width, frame_height):
    mapped_coords = {}
    for id, (x, y) in coords.items():
        mapped_x = screen_width * x / frame_width
        mapped_y = screen_height * y / (frame_height * SCREEN_BOTTOM)
        mapped_coords[id] = (mapped_x, mapped_y)
    return mapped_coords

def stretch(coords, tip):
    """How far a finger reaches from the wrist, compared with its knuckle.

    About 1.8 for a straight finger and below 1 for a folded one, whichever way the hand is turned.
    """
    knuckle = math.dist(coords[tip - 3], coords[WRIST])
    return math.dist(coords[tip], coords[WRIST]) / max(knuckle, 1)

def thumb_gap(coords, tip):
    """Distance from the thumb to another fingertip in palm lengths, so it does not depend on the distance to the camera."""
    palm_length = math.dist(coords[WRIST], coords[MIDDLE_BASE])
    return math.dist(coords[THUMB_TIP], coords[tip]) / max(palm_length, 1)

def find_pinched_finger(coords, current):
    """Return the fingertip id the thumb is pinching, or None."""
    # Keep the current pinch until it is released, even if another finger gets close
    if current is not None and thumb_gap(coords, current) < PINCH_END:
        return current
    # When the whole hand closes, or the thumb rests on folded fingers, all fingers bend and it is not a pinch
    fingers = [tip for tip in (INDEX_TIP, MIDDLE_TIP, RING_TIP) if extra_bend(coords, tip) > PINCH_BEND]
    nearest = min(fingers, key=lambda tip: thumb_gap(coords, tip), default=None)
    return nearest if nearest is not None and thumb_gap(coords, nearest) < PINCH_START else None

def extra_bend(coords, tip):
    """How much more a finger is bent than the fingers next to it, leaving out the thumb."""
    neighbours = [other for other in (tip - 4, tip + 4) if other >= INDEX_TIP]
    return min(stretch(coords, other) for other in neighbours) - stretch(coords, tip)

class GestureController:
    """Moves the cursor with the index finger and turns pinches into mouse actions.

    A pinch acts once, when it starts or ends.
    """

    def __init__(self, cursor, screen_size):
        self.cursor = cursor
        self.screen_width, self.screen_height = screen_size
        self.offset = (0, 0)  # From the fingertip to the cursor, while pinching
        self.trail = deque()  # The last moments, as (time, hand, cursor)
        self.pinched = None  # The pinch that counts now
        self.seen = None  # The pinch in the latest picture, which may be too short to count yet
        self.seen_since = None
        self.last_click = None  # (time, cursor) of the last single click
        self.missed_detections = 0

    def update(self, coords, finger):
        """coords are the points of the hand in the picture, finger is the index fingertip on the screen."""
        now = time.monotonic()
        self.missed_detections = 0
        self.follow(finger)
        self.trail.append((now, coords, self.cursor))
        while now - self.trail[0][0] > AIM_SECONDS:
            self.trail.popleft()

        seen = find_pinched_finger(coords, self.pinched)
        if seen != self.seen:
            self.seen, self.seen_since = seen, now
        if seen != self.pinched:
            if self.pinched == RING_TIP:
                self.move_cursor(*self.place_before(RING_TIP))
            self.release()
            if seen is not None and (extra_bend(coords, seen) > CLEAR_BEND or now - self.seen_since >= PINCH_SECONDS):
                self.pinch(seen, now)
                self.offset = (self.cursor[0] - finger[0], self.cursor[1] - finger[1])

        if seen is None:
            scroll(coords)

    def follow(self, finger):
        # Exponential smoothing for steadier movement
        x, y = (at + SMOOTHING_ALPHA * (tip + shift - at) for at, tip, shift in zip(self.cursor, finger, self.offset))
        self.move_cursor(x, y)

    def move_cursor(self, x, y):
        # Stay off the screen edge: PyAutoGUI's fail-safe raises an error in the corner
        self.cursor = (min(max(x, 1), self.screen_width - 2), min(max(y, 1), self.screen_height - 2))
        if self.pinched == RING_TIP:
            # A Mac only drags with this call; on other systems it is an ordinary move
            pyautogui.dragTo(*self.cursor, button="left", mouseDownUp=False)
        else:
            pyautogui.moveTo(*self.cursor)

    def place_before(self, finger):
        """Where the cursor was before the thumb and this finger began to close or open.

        That is the place the user aimed at: the movement itself carries the fingertip away from it.
        """
        gaps = [thumb_gap(coords, finger) for _, coords, _ in self.trail]
        now = gaps[-1]
        start = max(gaps, key=lambda gap: abs(gap - now))
        latest = max(i for i, gap in enumerate(gaps) if abs(gap - start) <= abs(now - start) * 0.1)
        return self.trail[latest][2]

    def pinch(self, finger, now):
        double = finger == INDEX_TIP and self.last_click is not None and now - self.last_click[0] < DOUBLE_CLICK_SECONDS
        self.move_cursor(*(self.last_click[1] if double else self.place_before(finger)))
        self.last_click = None
        self.pinched = finger
        if double:
            pyautogui.doubleClick()
        elif finger == INDEX_TIP:
            pyautogui.click()
            self.last_click = (now, self.cursor)
        elif finger == MIDDLE_TIP:
            pyautogui.rightClick()
        elif finger == RING_TIP:
            pyautogui.mouseDown()

    def hand_missing(self):
        # Tolerate brief tracking dropouts so they do not interrupt a drag
        self.missed_detections += 1
        if self.missed_detections >= MAX_MISSED_DETECTIONS:
            self.release()
            self.trail.clear()

    def release(self):
        """End the current pinch, letting go of the mouse button if dragging."""
        if self.pinched == RING_TIP:
            pyautogui.mouseUp()
        self.pinched = None
        self.offset = (0, 0)

def scroll(coords):
    palm_length = math.dist(coords[WRIST], coords[MIDDLE_BASE])
    thumb_out = math.dist(coords[THUMB_TIP], coords[INDEX_BASE]) > palm_length * THUMB_OUT
    fist = all(stretch(coords, tip) < CURLED for tip in (INDEX_TIP, MIDDLE_TIP, RING_TIP, PINKY_TIP))

    if fist and thumb_out:  # Only thumb is extended
        thumb_height = coords[WRIST][1] - coords[THUMB_TIP][1]

        if thumb_height > palm_length * SCROLL_THUMB_OFFSET:  # Thumbs up gesture
            pyautogui.scroll(SCROLL_AMOUNT)
        elif thumb_height < -palm_length * SCROLL_THUMB_OFFSET:  # Thumbs down gesture
            pyautogui.scroll(-SCROLL_AMOUNT)

def add_user_instructions(frame):
    instructions = [
        "Virtual Mouse Instructions:",
        "1. Move cursor: Use Index Finger",
        "2. Left Click: Bring Thumb close to Index Finger",
        "3. Right Click: Bring Thumb close to Middle Finger",
        "4. Drag: Hold Thumb close to Ring Finger",
        "5. Scroll: Thumbs Up or Thumbs Down",
        "Keep the other fingers up while you pinch"
    ]
    # Shrink the text when the camera picture is too narrow for the longest line
    longest = max(cv2.getTextSize(line, cv2.FONT_HERSHEY_SIMPLEX, 1, 2)[0][0] for line in instructions)
    scale = min(0.7, (frame.shape[1] - 20) / longest)
    y0, dy = 20, 30 * scale / 0.7
    for i, line in enumerate(instructions):
        y = int(y0 + i * dy)
        cv2.putText(frame, line, (10, y), cv2.FONT_HERSHEY_SIMPLEX, scale, (0, 255, 0), 2, cv2.LINE_AA)

def main():
    cap = init_webcam()
    hand_detector = mp.solutions.hands.Hands(max_num_hands=1)  # Track only one hand
    drawing_utils = mp.solutions.drawing_utils
    screen_width, screen_height = pyautogui.size()
    gestures = GestureController(pyautogui.position(), (screen_width, screen_height))
    frame_count = 0
    window_was_open = False

    try:
        while True:
            ret, frame = cap.read()
            if not ret:
                print("Error: Failed to capture image.")
                break

            # Only show processed frames; raw ones are not mirrored and would flicker
            if frame_count % PROCESS_EVERY_N_FRAMES == 0:
                frame, rgb_frame = process_frame(frame)
                frame_height, frame_width, _ = frame.shape
                output = hand_detector.process(rgb_frame)
                hands = output.multi_hand_landmarks

                if hands:
                    landmarks = draw_landmarks(frame, hands, drawing_utils)
                    coords = get_landmark_coordinates(landmarks, frame_width, frame_height)
                    mapped_coords = map_to_screen(coords, screen_width, screen_height, frame_width, frame_height)
                    gestures.update(coords, mapped_coords[INDEX_TIP])
                else:
                    gestures.hand_missing()

                add_user_instructions(frame)
                cv2.imshow(WINDOW, frame)

            frame_count += 1

            if cv2.waitKey(1) & 0xFF == 27:  # Press 'Esc' to exit
                break
            window_is_open = cv2.getWindowProperty(WINDOW, cv2.WND_PROP_VISIBLE) >= 1
            if window_was_open and not window_is_open:  # The window was closed with the mouse
                break
            window_was_open = window_is_open
    finally:
        # Never exit with the button held, even if the fail-safe stopped the program
        pyautogui.FAILSAFE = False
        gestures.release()
        cap.release()
        cv2.destroyAllWindows()

if __name__ == "__main__":
    main()
