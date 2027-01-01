"""Tests for mouse.py. They need no camera and do not touch the real mouse. Run them with: python -m unittest"""
import importlib
import pathlib
import sys
import types
import unittest
from unittest import mock

import numpy as np

HANDS = pathlib.Path(__file__).parent / "rust" / "tests" / "data" / "hands.txt"
PEOPLE = range(1, 11)
SCREEN = (1920, 1080)


class FakeMouse(types.ModuleType):
    """Takes the place of PyAutoGUI and writes down what it is asked to do."""

    def __init__(self):
        super().__init__("pyautogui")
        self.actions = []

    def __getattr__(self, name):
        if name.startswith("__"):
            raise AttributeError(name)
        return lambda *args, **kwargs: self.actions.append((name, args, kwargs))


fake_mouse = FakeMouse()
sys.modules["pyautogui"] = fake_mouse  # The real one needs a screen
import mouse  # noqa: E402


def load_hands():
    """The points of real hands as {(shape, person): {landmark id: (x, y)}}."""
    hands = {}
    for line in HANDS.read_text().splitlines():
        if not line.startswith("#"):
            shape, person, *points = line.split()
            hands[shape, int(person)] = {i: tuple(map(int, p.split(","))) for i, p in enumerate(points)}
    return hands


REAL_HANDS = load_hands()


class GestureTest(unittest.TestCase):
    def setUp(self):
        fake_mouse.actions.clear()
        self.now = 100.0
        clock = mock.patch.object(mouse.time, "monotonic", lambda: self.now)
        clock.start()
        self.addCleanup(clock.stop)
        self.gestures = mouse.GestureController((0, 0), SCREEN)

    def show(self, coords, seconds=0.1):
        """Show a hand to the program for some time, ten pictures a second."""
        for _ in range(max(1, round(seconds * 10))):
            self.now += 0.1
            self.gestures.update(coords, mouse.map_to_screen(coords, *SCREEN, 640, 480)[mouse.INDEX_TIP])

    def change(self, start, end, seconds, delays=(0, 0, 0, 0, 0)):
        """Move a hand from one shape to another. delays: seconds that each finger, thumb first, starts later."""
        begin = self.now
        while self.now - begin < seconds + max(delays):
            coords = {}
            for i in start:
                delay = delays[(i - 1) // 4] if i else 0
                share = min(max((self.now - begin - delay) / seconds, 0), 1)
                coords[i] = tuple(round(a + (b - a) * share) for a, b in zip(start[i], end[i]))
            self.show(coords)

    def buttons(self):
        """The clicks and button presses so far."""
        return [name for name, _, _ in fake_mouse.actions if name in ("click", "doubleClick", "rightClick", "mouseDown", "mouseUp")]


class PinchTest(GestureTest):
    def hands_that_do(self, shape, action):
        """How many of ten people get exactly this action when they pinch for two seconds."""
        count = 0
        for person in PEOPLE:
            self.setUp()
            self.show(REAL_HANDS["open", person], 0.5)
            self.show(REAL_HANDS[shape, person], 2)
            count += self.buttons() == [action]
        return count

    def test_real_pinches_act_once(self):
        self.assertGreaterEqual(self.hands_that_do("index_pinch", "click"), 9)
        self.assertGreaterEqual(self.hands_that_do("middle_pinch", "rightClick"), 9)
        self.assertGreaterEqual(self.hands_that_do("ring_pinch", "mouseDown"), 8)

    def test_a_held_pinch_may_loosen_a_little(self):
        for shape, tip in (("index_pinch", mouse.INDEX_TIP), ("middle_pinch", mouse.MIDDLE_TIP), ("ring_pinch", mouse.RING_TIP)):
            for person in PEOPLE:
                opened, pinched = REAL_HANDS["open", person], REAL_HANDS[shape, person]
                loose, share = pinched, 0
                while mouse.thumb_gap(loose, tip) < 0.3:
                    share += 0.01
                    loose = {i: tuple(round(a + (b - a) * share) for a, b in zip(pinched[i], opened[i])) for i in pinched}
                self.setUp()
                for coords in (opened, pinched, loose, pinched, loose, pinched):
                    self.show(coords, 0.5)
                self.assertLessEqual(len(self.buttons()), 1, (shape, person))

    def test_other_hand_shapes_do_nothing(self):
        for shape in ("open", "point", "two_fingers", "fist", "thumb_beside_fist"):
            for person in PEOPLE:
                self.setUp()
                self.show(REAL_HANDS[shape, person], 1)
                self.assertEqual(self.buttons(), [], (shape, person))

    def test_closing_the_hand_does_not_click(self):
        together, index_first, little_first, thumb_first = (
            (0, 0, 0, 0, 0), (0, 0, 0.03, 0.06, 0.09), (0.09, 0.09, 0.06, 0.03, 0), (0, 0.09, 0.09, 0.09, 0.09))
        for shape in ("fist", "thumb_beside_fist"):
            for person in PEOPLE:
                for seconds in (0.2, 0.4, 0.8):
                    for delays in (together, index_first, little_first, thumb_first):
                        self.setUp()
                        self.show(REAL_HANDS["open", person], 0.3)
                        self.change(REAL_HANDS["open", person], REAL_HANDS[shape, person], seconds, delays)
                        self.show(REAL_HANDS[shape, person], 1)
                        self.assertEqual(self.buttons(), [], (shape, person, seconds, delays))

    def test_pinch_works_at_any_distance_from_the_camera(self):
        for scale in (0.4, 2):
            self.setUp()
            for shape in ("open", "index_pinch"):
                self.show({i: (round(x * scale), round(y * scale)) for i, (x, y) in REAL_HANDS[shape, 1].items()}, 0.3)
            self.assertEqual(self.buttons(), ["click"])

    def test_two_quick_pinches_double_click(self):
        for pause, expected in ((0.2, ["click", "doubleClick"]), (1, ["click", "click"])):
            self.setUp()
            self.show(REAL_HANDS["index_pinch", 1], 0.2)
            self.show(REAL_HANDS["open", 1], pause)
            self.show(REAL_HANDS["index_pinch", 1], 0.2)
            self.assertEqual(self.buttons(), expected)

    def test_drag_ends_when_the_hand_leaves(self):
        self.show(REAL_HANDS["ring_pinch", 1], 0.5)
        self.gestures.hand_missing()  # One lost picture does not end it
        self.show(REAL_HANDS["ring_pinch", 1], 0.5)
        self.assertEqual(self.buttons(), ["mouseDown"])
        for _ in range(5):
            self.gestures.hand_missing()
        self.assertEqual(self.buttons(), ["mouseDown", "mouseUp"])


class CursorTest(GestureTest):
    def places(self, action):
        """Where the cursor was when this action was sent."""
        places, cursor = [], None
        for name, args, _ in fake_mouse.actions:
            if name in ("moveTo", "dragTo"):
                cursor = args
            elif name == action:
                places.append(cursor)
        return places

    def assertNear(self, place, other, message=None):
        self.assertLess(mouse.math.dist(place, other), 40, message)

    def test_a_click_lands_where_the_finger_pointed_before_the_pinch(self):
        for person in PEOPLE:
            for seconds in (0.2, 0.4, 0.6):
                self.setUp()
                self.show(REAL_HANDS["open", person], 1)
                aim = self.gestures.cursor
                self.change(REAL_HANDS["open", person], REAL_HANDS["index_pinch", person], seconds)
                self.show(REAL_HANDS["index_pinch", person], 0.3)
                self.assertNear(self.places("click")[0], aim, (person, seconds))

    def test_both_clicks_of_a_double_click_land_in_one_place(self):
        hand, pinch = REAL_HANDS["open", 1], REAL_HANDS["index_pinch", 1]
        self.show(hand, 1)
        for start, end in ((hand, pinch), (pinch, hand), (hand, pinch)):
            self.change(start, end, 0.1)
        self.assertEqual(self.places("click"), self.places("doubleClick"))

    def test_a_drag_starts_and_ends_where_the_finger_pointed(self):
        hand, pinch = REAL_HANDS["open", 1], REAL_HANDS["ring_pinch", 1]
        moved = {i: (x + 100, y) for i, (x, y) in pinch.items()}
        self.show(hand, 1)
        start = self.gestures.cursor
        self.change(hand, pinch, 0.4)
        self.change(pinch, moved, 0.5)
        self.show(moved, 1)
        end = self.gestures.cursor
        self.change(moved, hand, 0.4)
        self.assertNear(self.places("mouseDown")[0], start)
        self.assertNear(self.places("mouseUp")[0], end)
        self.assertNear(end, (start[0] + 300, start[1]))

    def test_moves_with_the_button_held_are_drags(self):
        self.show(REAL_HANDS["open", 1], 0.5)
        self.show(REAL_HANDS["ring_pinch", 1], 0.5)
        self.show(REAL_HANDS["open", 1], 0.5)
        names = [name for name, _, _ in fake_mouse.actions]
        held = fake_mouse.actions[names.index("mouseDown") + 1:names.index("mouseUp")]
        self.assertTrue(held)
        for name, _, options in held:
            self.assertEqual((name, options), ("dragTo", {"button": "left", "mouseDownUp": False}))
        self.assertNotIn("dragTo", names[:names.index("mouseDown")] + names[names.index("mouseUp"):])

    def test_the_bottom_of_the_screen_can_be_reached_with_the_hand_in_the_picture(self):
        for person in PEOPLE:
            # About 60 cm from the camera, with the wrist at the lower edge of the picture
            hand = {i: (x * 0.6, y * 0.6) for i, (x, y) in REAL_HANDS["point", person].items()}
            down = 480 - hand[mouse.WRIST][1]
            self.show({i: (round(x), round(y + down)) for i, (x, y) in hand.items()}, 2)
            self.assertGreater(self.gestures.cursor[1], 1000, person)

    def test_the_cursor_stays_out_of_the_corners(self):
        # PyAutoGUI stops the program when the cursor is in a corner
        for corner in ((-50, -50), (700, 700)):
            self.show({i: corner for i in range(21)}, 3)
            x, y = self.gestures.cursor
            self.assertTrue(0 < x < 1919 and 0 < y < 1079, (x, y))


class ScrollTest(GestureTest):
    def fist_with_thumb_at(self, x, y):
        """An upright fist of palm length 100 with its wrist at (300, 400)."""
        coords = {i: (300, 300) for i in range(21)}
        coords[mouse.WRIST] = (300, 400)
        for tip in (mouse.INDEX_TIP, mouse.MIDDLE_TIP, mouse.RING_TIP, mouse.PINKY_TIP):
            coords[tip] = (300, 320)
        coords[mouse.THUMB_TIP] = (x, y)
        return coords

    def scrolled(self):
        return [args[0] for name, args, _ in fake_mouse.actions if name == "scroll"]

    def test_thumb_direction_scrolls(self):
        self.show(self.fist_with_thumb_at(240, 230))
        self.assertGreater(self.scrolled()[0], 0)
        fake_mouse.actions.clear()
        self.show(self.fist_with_thumb_at(240, 470))
        self.assertLess(self.scrolled()[0], 0)

    def test_a_plain_fist_does_not_scroll(self):
        for shape in ("fist", "thumb_beside_fist"):
            for person in PEOPLE:
                self.show(REAL_HANDS[shape, person], 1)
                self.assertEqual(self.scrolled(), [], (shape, person))

    def test_a_step_is_small_on_every_system(self):
        # PyAutoGUI's own units: 1/120 wheel click, lines, wheel clicks
        for platform, most in (("win32", 120), ("darwin", 3), ("linux", 1)):
            with mock.patch.object(sys, "platform", platform):
                self.assertLessEqual(importlib.reload(mouse).SCROLL_AMOUNT, most)
        importlib.reload(mouse)


class WindowTest(unittest.TestCase):
    def test_instructions_fit_in_the_picture(self):
        for width, height in ((320, 240), (640, 480), (1280, 720)):
            frame = np.zeros((height, width, 3), np.uint8)
            mouse.add_user_instructions(frame)
            written = np.argwhere(frame.any(axis=2))
            self.assertLess(written[:, 1].max(), width - 5, width)
            self.assertLess(written[:, 0].max(), height * 0.6, height)


if __name__ == "__main__":
    unittest.main()
