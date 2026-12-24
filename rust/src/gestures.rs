//! Turns hand landmarks into mouse actions.

use crate::tracker::{Landmarks, Point};
use anyhow::Result;
use std::collections::VecDeque;

// Tuning
/// Seconds the cursor takes to cover about two thirds of the way to the finger.
/// Higher is steadier but slower to follow.
const SMOOTHING_SECONDS: f32 = 0.14;
/// Height in the picture that reaches the bottom of the screen; lower down the hand gets cut off.
const SCREEN_BOTTOM: f32 = 0.7;
/// Fingertip gap that starts a pinch, as a fraction of palm length.
const PINCH_START: f32 = 0.25;
/// Larger gap that ends it, so a pinch does not flicker on and off.
const PINCH_END: f32 = 0.35;
/// How much more a pinching finger must be bent than the fingers next to it, see `stretch`.
const PINCH_BEND: f32 = 0.2;
/// With this difference a pinch counts at once.
const CLEAR_BEND: f32 = 0.5;
/// A less clear one must last this long, because a closing hand looks like it for a moment.
const PINCH_SECONDS: f32 = 0.08;
/// How long the way of the cursor is remembered, to click where it was before the hand closed.
const AIM_SECONDS: f32 = 0.8;
/// Longest time between two pinches for a double click.
const DOUBLE_CLICK_SECONDS: f32 = 0.5;
/// How long the hand can be out of sight before a drag is released.
const LOST_HAND_SECONDS: f32 = 0.3;
/// Seconds between scroll steps. Lower scrolls faster.
const SCROLL_SECONDS: f32 = 0.1;
/// How far the thumb must be above or below the wrist to scroll, in palm lengths.
const SCROLL_THUMB_OFFSET: f32 = 0.25;
/// How far the thumb must stick out from the index knuckle to scroll, in palm lengths.
const THUMB_OUT: f32 = 0.6;
/// A finger that stretches less than this is curled in, see `stretch`.
const CURLED: f32 = 1.2;

const WRIST: usize = 0;
const THUMB_TIP: usize = 4;
const INDEX_BASE: usize = 5;
const INDEX_TIP: usize = 8;
const MIDDLE_BASE: usize = 9;
const MIDDLE_TIP: usize = 12;
const RING_TIP: usize = 16;
const PINKY_TIP: usize = 20;

pub trait Mouse {
    fn move_to(&mut self, x: i32, y: i32) -> Result<()>;
    fn left_click(&mut self) -> Result<()>;
    fn right_click(&mut self) -> Result<()>;
    fn press_left(&mut self) -> Result<()>;
    fn release_left(&mut self) -> Result<()>;
    fn scroll_up(&mut self) -> Result<()>;
    fn scroll_down(&mut self) -> Result<()>;
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Pinch {
    Index,
    Middle,
    Ring,
}

impl Pinch {
    const ALL: [Pinch; 3] = [Pinch::Index, Pinch::Middle, Pinch::Ring];

    fn fingertip(self) -> usize {
        match self {
            Pinch::Index => INDEX_TIP,
            Pinch::Middle => MIDDLE_TIP,
            Pinch::Ring => RING_TIP,
        }
    }
}

/// One of the last moments, to look up where the cursor was.
struct Moment {
    age: f32,
    hand: Landmarks,
    cursor: Point,
}

pub struct GestureController<M: Mouse> {
    mouse: M,
    screen: (f32, f32),
    cursor: Point,
    /// From the fingertip to the cursor, while pinching.
    offset: Point,
    trail: VecDeque<Moment>,
    /// The pinch that counts now.
    pinch: Option<Pinch>,
    /// The pinch in the latest picture, which may be too short to count yet.
    seen: Option<Pinch>,
    seen_for: f32,
    /// Seconds left in which another pinch makes a double click, and where the first click was.
    double_click_left: f32,
    last_click: Point,
    /// Seconds until the next scroll step is allowed.
    scroll_wait: f32,
    hand_missing_for: f32,
}

impl<M: Mouse> GestureController<M> {
    pub fn new(mouse: M, screen: (i32, i32), cursor: (i32, i32)) -> Self {
        Self {
            mouse,
            screen: (screen.0 as f32, screen.1 as f32),
            cursor: (cursor.0 as f32, cursor.1 as f32),
            offset: (0.0, 0.0),
            trail: VecDeque::new(),
            pinch: None,
            seen: None,
            seen_for: 0.0,
            double_click_left: 0.0,
            last_click: (0.0, 0.0),
            scroll_wait: 0.0,
            hand_missing_for: 0.0,
        }
    }

    /// Act on the latest camera frame. `dt` is the seconds since the previous one.
    pub fn update(&mut self, hand: Option<&Landmarks>, frame_size: (usize, usize), dt: f32) -> Result<()> {
        self.double_click_left = (self.double_click_left - dt).max(0.0);
        self.scroll_wait = (self.scroll_wait - dt).max(0.0);
        for moment in &mut self.trail {
            moment.age += dt;
        }

        let Some(hand) = hand else {
            // Tolerate brief tracking dropouts so they do not interrupt a drag
            self.hand_missing_for += dt;
            if self.hand_missing_for >= LOST_HAND_SECONDS {
                self.release()?;
                self.trail.clear();
            }
            return Ok(());
        };
        self.hand_missing_for = 0.0;

        let finger = (
            hand[INDEX_TIP].0 / frame_size.0 as f32 * self.screen.0,
            hand[INDEX_TIP].1 / (frame_size.1 as f32 * SCREEN_BOTTOM) * self.screen.1,
        );
        self.follow(finger, dt)?;
        while self.trail.front().is_some_and(|oldest| oldest.age > AIM_SECONDS) {
            self.trail.pop_front();
        }
        self.trail.push_back(Moment { age: 0.0, hand: *hand, cursor: self.cursor });

        let seen = find_pinch(hand, self.pinch);
        self.seen_for = if seen == self.seen { self.seen_for + dt } else { 0.0 };
        self.seen = seen;
        if seen != self.pinch {
            if self.pinch == Some(Pinch::Ring) {
                self.move_cursor(self.place_before(Pinch::Ring))?;
            }
            self.release()?;
            if let Some(pinch) = seen {
                if extra_bend(hand, pinch) > CLEAR_BEND || self.seen_for >= PINCH_SECONDS {
                    self.start(pinch)?;
                    self.offset = (self.cursor.0 - finger.0, self.cursor.1 - finger.1);
                }
            }
        }
        if seen.is_none() {
            self.scroll(hand)?;
        }
        Ok(())
    }

    /// End the current gesture, letting go of the mouse button if dragging.
    pub fn release(&mut self) -> Result<()> {
        self.offset = (0.0, 0.0);
        if self.pinch.take() == Some(Pinch::Ring) {
            self.mouse.release_left()?;
        }
        Ok(())
    }

    fn follow(&mut self, finger: Point, dt: f32) -> Result<()> {
        let step = 1.0 - (-dt / SMOOTHING_SECONDS).exp();
        self.move_cursor((
            self.cursor.0 + (finger.0 + self.offset.0 - self.cursor.0) * step,
            self.cursor.1 + (finger.1 + self.offset.1 - self.cursor.1) * step,
        ))
    }

    fn move_cursor(&mut self, place: Point) -> Result<()> {
        self.cursor = (place.0.clamp(0.0, self.screen.0 - 1.0), place.1.clamp(0.0, self.screen.1 - 1.0));
        self.mouse.move_to(self.cursor.0.round() as i32, self.cursor.1.round() as i32)
    }

    /// Where the cursor was before the thumb and this finger began to close or open. That is
    /// the place the user aimed at: the movement itself carries the fingertip away from it.
    fn place_before(&self, pinch: Pinch) -> Point {
        let gaps = || self.trail.iter().map(|moment| thumb_gap(&moment.hand, pinch));
        let now = gaps().last().unwrap_or_default();
        let change = gaps().map(|gap| (gap - now).abs()).fold(0.0, f32::max);
        let nearly_all = |gap: f32| (gap - now).abs() >= change * 0.9;
        gaps()
            .zip(&self.trail)
            .filter(|&(gap, _)| nearly_all(gap))
            .last()
            .map_or(self.cursor, |(_, moment)| moment.cursor)
    }

    fn start(&mut self, pinch: Pinch) -> Result<()> {
        let double = pinch == Pinch::Index && self.double_click_left > 0.0;
        self.move_cursor(if double { self.last_click } else { self.place_before(pinch) })?;
        self.pinch = Some(pinch);
        self.double_click_left = 0.0;
        match pinch {
            Pinch::Index => {
                self.mouse.left_click()?;
                if double {
                    // The first click may be too long ago, so send both clicks of the double click here
                    self.mouse.left_click()?;
                } else {
                    self.double_click_left = DOUBLE_CLICK_SECONDS;
                    self.last_click = self.cursor;
                }
            }
            Pinch::Middle => self.mouse.right_click()?,
            Pinch::Ring => self.mouse.press_left()?,
        }
        Ok(())
    }

    fn scroll(&mut self, hand: &Landmarks) -> Result<()> {
        let palm = palm_length(hand);
        let thumb_out = distance(hand[THUMB_TIP], hand[INDEX_BASE]) > palm * THUMB_OUT;
        let fist = thumb_out
            && [INDEX_TIP, MIDDLE_TIP, RING_TIP, PINKY_TIP].iter().all(|&tip| stretch(hand, tip) < CURLED);
        if !fist || self.scroll_wait > 0.0 {
            return Ok(());
        }
        let thumb_height = hand[WRIST].1 - hand[THUMB_TIP].1;
        let needed = palm * SCROLL_THUMB_OFFSET;
        if thumb_height > needed {
            self.mouse.scroll_up()?;
        } else if thumb_height < -needed {
            self.mouse.scroll_down()?;
        } else {
            return Ok(());
        }
        self.scroll_wait = SCROLL_SECONDS;
        Ok(())
    }
}

fn distance(a: Point, b: Point) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

fn palm_length(hand: &Landmarks) -> f32 {
    distance(hand[WRIST], hand[MIDDLE_BASE])
}

/// Distance from the thumb to another fingertip in palm lengths, so it does not depend on
/// how far the hand is from the camera.
fn thumb_gap(hand: &Landmarks, pinch: Pinch) -> f32 {
    distance(hand[THUMB_TIP], hand[pinch.fingertip()]) / palm_length(hand).max(1.0)
}

/// How far a finger reaches from the wrist, compared with its knuckle. About 1.8 for a straight
/// finger and below 1 for a folded one, whichever way the hand is turned.
fn stretch(hand: &Landmarks, tip: usize) -> f32 {
    distance(hand[tip], hand[WRIST]) / distance(hand[tip - 3], hand[WRIST]).max(1.0)
}

/// How much more a finger is bent than the fingers next to it, leaving out the thumb.
fn extra_bend(hand: &Landmarks, pinch: Pinch) -> f32 {
    let tip = pinch.fingertip();
    let neighbours = [tip - 4, tip + 4].into_iter().filter(|&other| other >= INDEX_TIP);
    neighbours.map(|other| stretch(hand, other)).fold(f32::INFINITY, f32::min) - stretch(hand, tip)
}

/// Which finger the thumb is pinching.
fn find_pinch(hand: &Landmarks, current: Option<Pinch>) -> Option<Pinch> {
    // Keep the current pinch until it is released, even if another finger gets close
    if let Some(pinch) = current {
        if thumb_gap(hand, pinch) < PINCH_END {
            return current;
        }
    }
    Pinch::ALL
        .into_iter()
        // When the whole hand closes, or the thumb rests on folded fingers, all fingers bend and it is not a pinch
        .filter(|&pinch| extra_bend(hand, pinch) > PINCH_BEND)
        .min_by(|&a, &b| thumb_gap(hand, a).total_cmp(&thumb_gap(hand, b)))
        .filter(|&nearest| thumb_gap(hand, nearest) < PINCH_START)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Recorder {
        actions: Vec<&'static str>,
        position: (i32, i32),
    }

    impl Mouse for Recorder {
        fn move_to(&mut self, x: i32, y: i32) -> Result<()> {
            self.position = (x, y);
            Ok(())
        }
        fn left_click(&mut self) -> Result<()> {
            self.actions.push("left");
            Ok(())
        }
        fn right_click(&mut self) -> Result<()> {
            self.actions.push("right");
            Ok(())
        }
        fn press_left(&mut self) -> Result<()> {
            self.actions.push("press");
            Ok(())
        }
        fn release_left(&mut self) -> Result<()> {
            self.actions.push("release");
            Ok(())
        }
        fn scroll_up(&mut self) -> Result<()> {
            self.actions.push("up");
            Ok(())
        }
        fn scroll_down(&mut self) -> Result<()> {
            self.actions.push("down");
            Ok(())
        }
    }

    const FRAME: (usize, usize) = (640, 480);
    const OPEN: Point = (200.0, 300.0);

    /// An upright hand with straight fingers and the thumb tip at `thumb`. Palm length is 100.
    fn hand(thumb: Point) -> Landmarks {
        let mut points = [(300.0, 300.0); 21];
        points[WRIST] = (300.0, 400.0);
        points[THUMB_TIP] = thumb;
        for (tip, x) in [(INDEX_TIP, 270.0), (MIDDLE_TIP, 310.0), (RING_TIP, 350.0), (PINKY_TIP, 390.0)] {
            points[tip] = (x, 200.0);
            points[tip - 2] = (x, 240.0);
            points[tip - 3] = (x, 300.0);
        }
        points
    }

    /// The same hand with one finger bent to the thumb.
    fn pinch(tip: usize) -> Landmarks {
        let mut points = hand(OPEN);
        points[tip].1 = 290.0;
        points[THUMB_TIP] = points[tip];
        points
    }

    fn fist(thumb: Point) -> Landmarks {
        let mut points = hand(thumb);
        for tip in [INDEX_TIP, MIDDLE_TIP, RING_TIP, PINKY_TIP] {
            points[tip].1 = 320.0;
        }
        points
    }

    fn actions(steps: &[(f32, Option<Landmarks>)]) -> Vec<&'static str> {
        let mut controller = GestureController::new(Recorder::default(), (1920, 1080), (0, 0));
        for (dt, hand) in steps {
            controller.update(hand.as_ref(), FRAME, *dt).unwrap();
        }
        controller.mouse.actions
    }

    #[test]
    fn holding_a_pinch_acts_once() {
        assert_eq!(actions(&[(0.03, Some(pinch(INDEX_TIP))); 60]), ["left"]);
        assert_eq!(actions(&[(0.03, Some(pinch(MIDDLE_TIP))); 60]), ["right"]);
    }

    #[test]
    fn pinch_works_at_any_distance_from_the_camera() {
        for scale in [0.4, 2.0] {
            let scaled = |hand: Landmarks| Some(hand.map(|(x, y)| (x * scale, y * scale)));
            assert_eq!(actions(&[(0.03, scaled(hand(OPEN))), (0.03, scaled(pinch(INDEX_TIP)))]), ["left"]);
        }
    }

    #[test]
    fn thumb_level_with_a_finger_but_far_away_is_not_a_pinch() {
        let mut far = pinch(INDEX_TIP);
        far[THUMB_TIP].0 -= 120.0;
        assert_eq!(actions(&[(0.03, Some(far)); 5]), [""; 0]);
    }

    #[test]
    fn only_quick_pinches_double_click() {
        let (open, index) = (Some(hand(OPEN)), Some(pinch(INDEX_TIP)));
        assert_eq!(actions(&[(0.1, index), (0.1, open), (0.1, index)]), ["left", "left", "left"]);
        assert_eq!(actions(&[(0.1, index), (0.1, open), (0.6, index)]), ["left", "left"]);
    }

    #[test]
    fn drag_survives_a_dropout_but_ends_when_the_hand_is_lost() {
        let (open, ring) = (Some(hand(OPEN)), Some(pinch(RING_TIP)));
        assert_eq!(actions(&[(0.1, ring), (0.1, None), (0.1, ring)]), ["press"]);
        assert_eq!(actions(&[(0.1, ring), (0.2, None), (0.2, None), (0.2, None)]), ["press", "release"]);
        assert_eq!(actions(&[(0.1, ring), (0.1, open)]), ["press", "release"]);
    }

    #[test]
    fn thumb_direction_scrolls_at_a_steady_rate() {
        let up = Some(fist((200.0, 200.0)));
        let down = Some(fist((200.0, 500.0)));
        assert_eq!(actions(&[(0.05, up); 5]), ["up"; 3]);
        assert_eq!(actions(&[(0.05, down)]), ["down"]);
    }

    #[test]
    fn closed_hands_do_nothing() {
        assert_eq!(actions(&[(0.1, Some(fist((290.0, 310.0)))); 5]), [""; 0]);
    }

    #[test]
    fn cursor_follows_smoothly_at_any_frame_rate() {
        let after = |frames: usize, dt: f32| {
            let mut controller = GestureController::new(Recorder::default(), (1920, 1080), (0, 0));
            for _ in 0..frames {
                controller.update(Some(&hand(OPEN)), FRAME, dt).unwrap();
            }
            controller.mouse.position
        };
        let (slow, fast) = (after(1, 0.1), after(10, 0.01));
        assert!((slow.0 - fast.0).abs() <= 1 && (slow.1 - fast.1).abs() <= 1, "{slow:?} {fast:?}");
        assert!(slow.0 > 0 && slow.0 < 810);
        assert_eq!(after(100, 0.1), (810, 643)); // Index tip (270, 200) scaled to the screen
    }
}
