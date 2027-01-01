//! Runs the gestures on the hand points of real people, see data/hands.txt.
use anyhow::Result;
use hand_mouse::gestures::{GestureController, Mouse};
use hand_mouse::tracker::Landmarks;
use std::cell::RefCell;

const PEOPLE: std::ops::RangeInclusive<u32> = 1..=10;
/// Seconds between two pictures of a usual webcam.
const DT: f32 = 1.0 / 30.0;
const INDEX_TIP: usize = 8;

fn real_hand(shape: &str, person: u32) -> Landmarks {
    let line = include_str!("data/hands.txt")
        .lines()
        .find_map(|line| line.strip_prefix(&format!("{shape} {person} ")))
        .unwrap_or_else(|| panic!("no {shape} of person {person}"));
    let mut points = [(0.0, 0.0); 21];
    for (point, text) in points.iter_mut().zip(line.split(' ')) {
        let (x, y) = text.split_once(',').unwrap();
        *point = (x.parse().unwrap(), y.parse().unwrap());
    }
    points
}

/// Every click or button change with the place of the cursor, and that place itself.
#[derive(Default)]
struct Log {
    actions: Vec<(&'static str, (i32, i32))>,
    cursor: (i32, i32),
}

struct Recorder<'a>(&'a RefCell<Log>);

impl Recorder<'_> {
    fn add(&self, action: &'static str) -> Result<()> {
        let mut log = self.0.borrow_mut();
        let cursor = log.cursor;
        log.actions.push((action, cursor));
        Ok(())
    }
}

impl Mouse for Recorder<'_> {
    fn move_to(&mut self, x: i32, y: i32) -> Result<()> {
        self.0.borrow_mut().cursor = (x, y);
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

struct Session<'a> {
    log: &'a RefCell<Log>,
    gestures: GestureController<Recorder<'a>>,
}

impl<'a> Session<'a> {
    fn new(log: &'a RefCell<Log>) -> Self {
        Self { log, gestures: GestureController::new(Recorder(log), (1920, 1080), (0, 0)) }
    }

    fn show(&mut self, hand: &Landmarks, seconds: f32) {
        for _ in 0..(seconds / DT).round() as usize {
            self.gestures.update(Some(hand), (640, 480), DT).unwrap();
        }
    }

    /// Move the hand from one shape to another. `delays`: seconds that each finger, thumb first, starts later.
    fn change(&mut self, start: &Landmarks, end: &Landmarks, seconds: f32, delays: [f32; 5]) {
        let mut time = 0.0;
        while time < seconds + 0.1 {
            let mut hand = *start;
            for (i, point) in hand.iter_mut().enumerate() {
                let delay = if i == 0 { 0.0 } else { delays[(i - 1) / 4] };
                let share = ((time - delay) / seconds).clamp(0.0, 1.0);
                point.0 += (end[i].0 - point.0) * share;
                point.1 += (end[i].1 - point.1) * share;
            }
            self.show(&hand, DT);
            time += DT;
        }
    }

    fn actions(&self) -> Vec<&'static str> {
        self.log.borrow().actions.iter().map(|&(action, _)| action).collect()
    }
}

/// How many of ten people get exactly this action when they pinch for two seconds.
fn people_who_get(action: &str, shape: &str) -> usize {
    PEOPLE
        .filter(|&person| {
            let log = RefCell::default();
            let mut session = Session::new(&log);
            session.show(&real_hand("open", person), 0.5);
            session.show(&real_hand(shape, person), 2.0);
            session.actions() == [action]
        })
        .count()
}

#[test]
fn real_pinches_act_once() {
    assert!(people_who_get("left", "index_pinch") >= 9);
    assert!(people_who_get("right", "middle_pinch") >= 9);
    assert!(people_who_get("press", "ring_pinch") >= 8);
}

#[test]
fn a_held_pinch_may_loosen_a_little() {
    let gap = |hand: &Landmarks, a: usize, b: usize| (hand[a].0 - hand[b].0).hypot(hand[a].1 - hand[b].1);
    for (shape, tip) in [("index_pinch", INDEX_TIP), ("middle_pinch", 12), ("ring_pinch", 16)] {
        for person in PEOPLE {
            let (open, pinched) = (real_hand("open", person), real_hand(shape, person));
            let mut loose = pinched;
            let mut share = 0.0;
            while gap(&loose, 4, tip) < 0.3 * gap(&loose, 0, 9) {
                share += 0.01;
                for (i, point) in loose.iter_mut().enumerate() {
                    point.0 = pinched[i].0 + (open[i].0 - pinched[i].0) * share;
                    point.1 = pinched[i].1 + (open[i].1 - pinched[i].1) * share;
                }
            }
            let log = RefCell::default();
            let mut session = Session::new(&log);
            for hand in [&open, &pinched, &loose, &pinched, &loose, &pinched] {
                session.show(hand, 0.5);
            }
            assert!(session.actions().len() <= 1, "{shape} of person {person}: {:?}", session.actions());
        }
    }
}

#[test]
fn other_hand_shapes_do_nothing() {
    for shape in ["open", "point", "two_fingers", "fist", "thumb_beside_fist"] {
        for person in PEOPLE {
            let log = RefCell::default();
            let mut session = Session::new(&log);
            session.show(&real_hand(shape, person), 1.0);
            assert_eq!(session.actions(), [""; 0], "{shape} of person {person}");
        }
    }
}

#[test]
fn closing_the_hand_does_nothing() {
    let orders = [[0.0; 5], [0.0, 0.0, 0.03, 0.06, 0.09], [0.09, 0.09, 0.06, 0.03, 0.0], [0.0, 0.09, 0.09, 0.09, 0.09]];
    for shape in ["fist", "thumb_beside_fist"] {
        for person in PEOPLE {
            let (open, closed) = (real_hand("open", person), real_hand(shape, person));
            for seconds in [0.2, 0.4, 0.8] {
                for delays in orders {
                    let log = RefCell::default();
                    let mut session = Session::new(&log);
                    session.show(&open, 0.3);
                    session.change(&open, &closed, seconds, delays);
                    session.show(&closed, 1.0);
                    let clicks: Vec<_> = session.actions().into_iter().filter(|a| !["up", "down"].contains(a)).collect();
                    assert_eq!(clicks, [""; 0], "{shape} of person {person} in {seconds} s, {delays:?}");
                }
            }
        }
    }
}

fn distance(a: (i32, i32), b: (i32, i32)) -> f32 {
    ((a.0 - b.0) as f32).hypot((a.1 - b.1) as f32)
}

#[test]
fn a_click_lands_where_the_finger_pointed_before_the_pinch() {
    for person in PEOPLE {
        for seconds in [0.2, 0.4, 0.6] {
            let (open, pinch) = (real_hand("open", person), real_hand("index_pinch", person));
            let log = RefCell::default();
            let mut session = Session::new(&log);
            session.show(&open, 2.0);
            let aim = log.borrow().cursor;
            session.change(&open, &pinch, seconds, [0.0; 5]);
            session.show(&pinch, 0.3);
            let (action, place) = log.borrow().actions[0];
            assert_eq!(action, "left");
            assert!(distance(place, aim) < 40.0, "person {person} in {seconds} s: {place:?} instead of {aim:?}");
        }
    }
}

#[test]
fn a_drag_starts_and_ends_where_the_finger_pointed() {
    let (open, pinch) = (real_hand("open", 1), real_hand("ring_pinch", 1));
    let moved = pinch.map(|(x, y)| (x + 100.0, y));
    let log = RefCell::default();
    let mut session = Session::new(&log);
    session.show(&open, 2.0);
    let start = log.borrow().cursor;
    session.change(&open, &pinch, 0.4, [0.0; 5]);
    session.change(&pinch, &moved, 0.5, [0.0; 5]);
    session.show(&moved, 2.0);
    let end = log.borrow().cursor;
    session.change(&moved, &open, 0.4, [0.0; 5]);
    let log = log.borrow();
    assert_eq!(log.actions.iter().map(|&(action, _)| action).collect::<Vec<_>>(), ["press", "release"]);
    assert!(distance(log.actions[0].1, start) < 40.0);
    assert!(distance(log.actions[1].1, end) < 40.0);
    assert!(distance(end, (start.0 + 300, start.1)) < 40.0);
}

#[test]
fn the_bottom_of_the_screen_can_be_reached_with_the_hand_in_the_picture() {
    for person in PEOPLE {
        // About 60 cm from the camera, with the wrist at the lower edge of the picture
        let hand = real_hand("point", person).map(|(x, y)| (x * 0.6, y * 0.6));
        let down = 480.0 - hand[0].1;
        let log = RefCell::default();
        Session::new(&log).show(&hand.map(|(x, y)| (x, y + down)), 2.0);
        let y = log.borrow().cursor.1;
        assert!(y > 1000, "person {person} with the fingertip at {:?} only gets to {y}", hand[INDEX_TIP]);
    }
}
