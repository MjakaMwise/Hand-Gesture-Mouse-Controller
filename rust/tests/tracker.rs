//! Compares the tracker with landmarks produced by Python MediaPipe 0.10.20.
use anyhow::Result;
use hand_mouse::frame::Frame;
use hand_mouse::gestures::{GestureController, Mouse};
use hand_mouse::tracker::HandTracker;
use std::cell::RefCell;

fn load(name: &str) -> Frame {
    let image = image::open(format!("tests/data/{name}")).unwrap().to_rgb8();
    Frame::new(image.width() as usize, image.height() as usize, image.into_raw())
}

#[test]
fn matches_python_mediapipe() {
    let mut tracker = HandTracker::new().unwrap();
    let expected = include_str!("data/expected.txt");
    // The first frame uses palm detection, the second follows the first
    for (name, line) in ["hand_1.jpg", "hand_2.jpg"].iter().zip(expected.lines()) {
        let points = tracker.track(&load(name)).unwrap().expect("no hand found");
        for (i, (point, want)) in points.iter().zip(line.split(' ')).enumerate() {
            let (x, y) = want.split_once(',').unwrap();
            let error = (point.0 - x.parse::<f32>().unwrap()).hypot(point.1 - y.parse::<f32>().unwrap());
            assert!(error < 8.0, "{name} landmark {i} is {error:.1} px off");
        }
    }
}

#[test]
fn finds_the_hand_again_after_losing_it() {
    let mut tracker = HandTracker::new().unwrap();
    let blank = Frame::new(640, 480, vec![0; 640 * 480 * 3]);
    let hand = load("hand_1.jpg");
    assert!(tracker.track(&blank).unwrap().is_none());
    assert!(tracker.track(&hand).unwrap().is_some());
    assert!(tracker.track(&blank).unwrap().is_none());
    assert!(tracker.track(&hand).unwrap().is_some());
}

/// Records every action except cursor movement.
struct Recorder<'a>(&'a RefCell<Vec<&'static str>>);

impl Recorder<'_> {
    fn add(&self, action: &'static str) -> Result<()> {
        self.0.borrow_mut().push(action);
        Ok(())
    }
}

impl Mouse for Recorder<'_> {
    fn move_to(&mut self, _: i32, _: i32) -> Result<()> {
        Ok(())
    }
    fn left_click(&mut self) -> Result<()> {
        self.add("left")
    }
    fn right_click(&mut self) -> Result<()> {
        self.add("right")
    }
    fn press_left(&mut self) -> Result<()> {
        self.add("press")
    }
    fn release_left(&mut self) -> Result<()> {
        self.add("release")
    }
    fn scroll_up(&mut self) -> Result<()> {
        self.add("up")
    }
    fn scroll_down(&mut self) -> Result<()> {
        self.add("down")
    }
}

/// Actions for one second of holding the hand in a photo still.
fn actions_for(name: &str) -> Vec<&'static str> {
    let frame = load(name);
    let actions = RefCell::new(Vec::new());
    let mut tracker = HandTracker::new().unwrap();
    let mut gestures = GestureController::new(Recorder(&actions), (1920, 1080), (0, 0));
    for _ in 0..10 {
        let hand = tracker.track(&frame).unwrap();
        gestures.update(hand.as_ref(), (frame.width, frame.height), 0.11).unwrap();
    }
    actions.into_inner()
}

#[test]
fn real_hands_trigger_the_right_gestures() {
    assert_eq!(actions_for("thumb_up.jpg"), ["up"; 10]);
    // These rest the thumb on folded fingers, which must not click
    assert_eq!(actions_for("pointing_up.jpg"), [""; 0]);
    assert_eq!(actions_for("fist.jpg"), [""; 0]);
    assert_eq!(actions_for("hand_1.jpg"), [""; 0]);
}
