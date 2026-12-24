import math
import time

import cv2
import mediapipe as mp
import pyautogui

# Constants for drawing
CIRCLE_RADIUS = 5
CIRCLE_COLOR = (0, 235, 0)  # Green
CIRCLE_THICKNESS = -1  # Filled circle
LINE_COLOR = (0, 255, 0)  # Green
LINE_THICKNESS = 2

# Tuning
SMOOTHING_ALPHA = 0.5  # 0-1: lower is steadier but slower to follow, 1 disables smoothing
PROCESS_EVERY_N_FRAMES = 3
PINCH_START = 0.25  # Fingertip gap that starts a pinch, as a fraction of palm length
PINCH_END = 0.35  # Larger gap that ends it, so a pinch does not flicker on and off
DOUBLE_CLICK_SECONDS = 0.5  # Max time between two pinches for a double click
MAX_MISSED_DETECTIONS = 3  # Detections without a hand before a drag is released
SCROLL_AMOUNT = 100  # Increase this value to scroll faster

# MediaPipe hand landmark ids
WRIST, THUMB_TIP, INDEX_TIP, MIDDLE_BASE, MIDDLE_TIP, RING_TIP = 0, 4, 8, 9, 12, 16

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
        mapped_y = screen_height * y / frame_height
        mapped_coords[id] = (mapped_x, mapped_y)
    return mapped_coords

def move_cursor(index_coords, plocx, plocy, screen_width, screen_height):
    index_x, index_y = index_coords

    # Exponential smoothing for steadier movement
    clocx = plocx + SMOOTHING_ALPHA * (index_x - plocx)
    clocy = plocy + SMOOTHING_ALPHA * (index_y - plocy)

    # Stay off the screen edge: PyAutoGUI's fail-safe raises an error in the corner
    clocx = min(max(clocx, 1), screen_width - 2)
    clocy = min(max(clocy, 1), screen_height - 2)

    pyautogui.moveTo(clocx, clocy)
    return clocx, clocy

def find_pinched_finger(coords, current):
    """Return the fingertip id the thumb is pinching, or None.

    coords are camera pixels; distances are relative to palm length so the
    result does not depend on how far the hand is from the camera.
    """
    palm_length = math.dist(coords[WRIST], coords[MIDDLE_BASE])
    if palm_length == 0:
        return None

    def gap(finger):
        return math.dist(coords[THUMB_TIP], coords[finger]) / palm_length

    # Keep the current pinch until it is released, even if another finger gets close
    if current is not None and gap(current) < PINCH_END:
        return current
    nearest = min((INDEX_TIP, MIDDLE_TIP, RING_TIP), key=gap)
    return nearest if gap(nearest) < PINCH_START else None

class GestureController:
    """Turns pinches into mouse actions, acting once when a pinch starts or ends."""

    def __init__(self):
        self.pinched = None
        self.last_click_time = None
        self.missed_detections = 0

    def update(self, frame_coords, screen_coords):
        self.missed_detections = 0
        pinched = find_pinched_finger(frame_coords, self.pinched)
        if pinched != self.pinched:
            self.release()
            self.pinched = pinched
            if pinched == INDEX_TIP:
                self.left_click()
            elif pinched == MIDDLE_TIP:
                pyautogui.rightClick()
            elif pinched == RING_TIP:
                pyautogui.mouseDown()

        if self.pinched is None:
            scroll(screen_coords)

    def left_click(self):
        now = time.monotonic()
        if self.last_click_time is not None and now - self.last_click_time < DOUBLE_CLICK_SECONDS:
            pyautogui.doubleClick()
            self.last_click_time = None
        else:
            pyautogui.click()
            self.last_click_time = now

    def hand_missing(self):
        # Tolerate brief tracking dropouts so they do not interrupt a drag
        self.missed_detections += 1
        if self.missed_detections >= MAX_MISSED_DETECTIONS:
            self.release()

    def release(self):
        """End the current pinch, letting go of the mouse button if dragging."""
        if self.pinched == RING_TIP:
            pyautogui.mouseUp()
        self.pinched = None

def scroll(coords):
    extended_fingers = [id for id in [8, 12, 16, 20] if coords[id][1] < coords[id - 2][1]]

    if len(extended_fingers) == 0:  # Only thumb is extended
        thumb_tip_y = coords[THUMB_TIP][1]
        wrist_y = coords[WRIST][1]

        if thumb_tip_y < wrist_y - 40:  # Thumbs up gesture
            pyautogui.scroll(SCROLL_AMOUNT)
        elif thumb_tip_y > wrist_y + 40:  # Thumbs down gesture
            pyautogui.scroll(-SCROLL_AMOUNT)

def add_user_instructions(frame):
    instructions = [
        "Virtual Mouse Instructions:",
        "1. Move cursor: Use Index Finger",
        "2. Left Click: Bring Thumb close to Index Finger",
        "3. Right Click: Bring Thumb close to Middle Finger",
        "4. Drag: Hold Thumb close to Ring Finger",
        "5. Scroll: Thumbs Up to Scroll Up, Thumbs Down to Scroll Down"
    ]
    y0, dy = 20, 30
    for i, line in enumerate(instructions):
        y = y0 + i * dy
        cv2.putText(frame, line, (10, y), cv2.FONT_HERSHEY_SIMPLEX, 0.7, (0, 255, 0), 2, cv2.LINE_AA)

def main():
    cap = init_webcam()
    hand_detector = mp.solutions.hands.Hands(max_num_hands=1)  # Track only one hand
    drawing_utils = mp.solutions.drawing_utils
    screen_width, screen_height = pyautogui.size()
    plocx, plocy = pyautogui.position()
    gestures = GestureController()
    frame_count = 0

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
                    plocx, plocy = move_cursor(mapped_coords[INDEX_TIP], plocx, plocy, screen_width, screen_height)
                    gestures.update(coords, mapped_coords)
                else:
                    gestures.hand_missing()

                add_user_instructions(frame)
                cv2.imshow('Virtual Mouse', frame)

            frame_count += 1

            if cv2.waitKey(1) & 0xFF == 27:  # Press 'Esc' to exit
                break
    finally:
        # Never exit with the button held, even if the fail-safe stopped the program
        pyautogui.FAILSAFE = False
        gestures.release()
        cap.release()
        cv2.destroyAllWindows()

if __name__ == "__main__":
    main()
