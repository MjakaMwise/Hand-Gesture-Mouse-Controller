//! Turns hand landmarks into mouse actions.

use crate::tracker::{Landmarks, Point};
use anyhow::Result;

// Tuning
/// Seconds the cursor takes to cover about two thirds of the way to the finger.
/// Higher is steadier but slower to follow.
const SMOOTHING_SECONDS: f32 = 0.14;
/// Fingertip gap that starts a pinch, as a fraction of palm length.
const PINCH_START: f32 = 0.25;
/// Larger gap that ends it, so a pinch does not flicker on and off.
const PINCH_END: f32 = 0.35;
/// Longest time between two pinches for a double click.
const DOUBLE_CLICK_SECONDS: f32 = 0.5;
/// How long the hand can be out of sight before a drag is released.
const LOST_HAND_SECONDS: f32 = 0.3;
/// Seconds between scroll steps. Lower scrolls faster.
const SCROLL_SECONDS: f32 = 0.1;
/// How far the thumb must be above or below the wrist to scroll, in palm lengths.
const SCROLL_THUMB_OFFSET: f32 = 0.25;
/// How far the thumb must stick out from the index knuckle to scroll, in palm lengths.
const THUMB_OUT: f32 = 0.5;
/// A fingertip closer to the wrist than this multiple of its knuckle's distance is curled in.
const CURLED: f32 = 1.1;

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

pub struct GestureController<M: Mouse> {
    mouse: M,
    screen: (f32, f32),
    cursor: Point,
    pinch: Option<Pinch>,
    /// Seconds left in which another pinch makes a double click.
    double_click_left: f32,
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
            pinch: None,
            double_click_left: 0.0,
            scroll_wait: 0.0,
            hand_missing_for: 0.0,
        }
    }

    /// Act on the latest camera frame. `dt` is the seconds since the previous one.
    pub fn update(&mut self, hand: Option<&Landmarks>, frame_size: (usize, usize), dt: f32) -> Result<()> {
        self.double_click_left = (self.double_click_left - dt).max(0.0);
        self.scroll_wait = (self.scroll_wait - dt).max(0.0);

        let Some(hand) = hand else {
            // Tolerate brief tracking dropouts so they do not interrupt a drag
            self.hand_missing_for += dt;
            if self.hand_missing_for >= LOST_HAND_SECONDS {
                self.release()?;
            }
            return Ok(());
        };
        self.hand_missing_for = 0.0;

        self.move_cursor(hand[INDEX_TIP], frame_size, dt)?;

        let pinch = find_pinch(hand, self.pinch);
        if pinch != self.pinch {
            self.release()?;
            match pinch {
                Some(Pinch::Index) => self.left_click()?,
                Some(Pinch::Middle) => self.mouse.right_click()?,
                Some(Pinch::Ring) => self.mouse.press_left()?,
                None => {}
            }
            self.pinch = pinch;
        }
        if self.pinch.is_none() {
            self.scroll(hand)?;
        }
        Ok(())
    }

    /// End the current gesture, letting go of the mouse button if dragging.
    pub fn release(&mut self) -> Result<()> {
        if self.pinch.take() == Some(Pinch::Ring) {
            self.mouse.release_left()?;
        }
        Ok(())
    }

    fn move_cursor(&mut self, finger: Point, frame_size: (usize, usize), dt: f32) -> Result<()> {
        let (width, height) = self.screen;
        let target = (finger.0 / frame_size.0 as f32 * width, finger.1 / frame_size.1 as f32 * height);
        let step = 1.0 - (-dt / SMOOTHING_SECONDS).exp();
        self.cursor.0 = (self.cursor.0 + (target.0 - self.cursor.0) * step).clamp(0.0, width - 1.0);
        self.cursor.1 = (self.cursor.1 + (target.1 - self.cursor.1) * step).clamp(0.0, height - 1.0);
        self.mouse.move_to(self.cursor.0.round() as i32, self.cursor.1.round() as i32)
    }

    fn left_click(&mut self) -> Result<()> {
        self.mouse.left_click()?;
        if self.double_click_left > 0.0 {
            // The hand drifts between pinches, so send both clicks of the double click here
            self.mouse.left_click()?;
            self.double_click_left = 0.0;
        } else {
            self.double_click_left = DOUBLE_CLICK_SECONDS;
        }
        Ok(())
    }

    fn scroll(&mut self, hand: &Landmarks) -> Result<()> {
        let palm = palm_length(hand);
        let thumb_out = distance(hand[THUMB_TIP], hand[INDEX_BASE]) > palm * THUMB_OUT;
        let fist = thumb_out
            && [INDEX_TIP, MIDDLE_TIP, RING_TIP, PINKY_TIP].iter().all(|&tip| is_curled(hand, tip));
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

/// Whether a finger is folded into the palm, whichever way the hand is turned.
fn is_curled(hand: &Landmarks, tip: usize) -> bool {
    distance(hand[tip], hand[WRIST]) < distance(hand[tip - 3], hand[WRIST]) * CURLED
}

/// Which finger the thumb is pinching. Gaps are relative to palm length, so the result
/// does not depend on how far the hand is from the camera.
fn find_pinch(hand: &Landmarks, current: Option<Pinch>) -> Option<Pinch> {
    let palm = palm_length(hand);
    let gap = |pinch: Pinch| distance(hand[THUMB_TIP], hand[pinch.fingertip()]) / palm;

    // Keep the current pinch until it is released, even if another finger gets close
    if let Some(pinch) = current {
        if gap(pinch) < PINCH_END {
            return current;
        }
    }
    Pinch::ALL
        .into_iter()
        // A thumb resting on folded fingers is not a pinch
        .filter(|&pinch| !is_curled(hand, pinch.fingertip()))
        .min_by(|&a, &b| gap(a).total_cmp(&gap(b)))
        .filter(|&nearest| gap(nearest) < PINCH_START)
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
    const INDEX: Point = (272.0, 202.0);
    const MIDDLE: Point = (312.0, 202.0);
    const RING: Point = (352.0, 202.0);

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

    fn pinches(steps: &[(f32, Point)]) -> Vec<&'static str> {
        actions(&steps.iter().map(|&(dt, thumb)| (dt, Some(hand(thumb)))).collect::<Vec<_>>())
    }

    #[test]
    fn holding_a_pinch_acts_once() {
        assert_eq!(pinches(&[(0.03, INDEX); 60]), ["left"]);
        assert_eq!(pinches(&[(0.03, MIDDLE); 60]), ["right"]);
    }

    #[test]
    fn pinch_works_at_any_distance_from_the_camera() {
        for scale in [0.4, 2.0] {
            let scaled = |thumb| Some(hand(thumb).map(|(x, y)| (x * scale, y * scale)));
            assert_eq!(actions(&[(0.03, scaled(OPEN)), (0.03, scaled(INDEX))]), ["left"]);
        }
    }

    #[test]
    fn thumb_level_with_a_finger_but_far_away_is_not_a_pinch() {
        assert_eq!(pinches(&[(0.03, (150.0, 200.0)); 5]), [""; 0]);
    }

    #[test]
    fn only_quick_pinches_double_click() {
        assert_eq!(pinches(&[(0.1, INDEX), (0.1, OPEN), (0.1, INDEX)]), ["left", "left", "left"]);
        assert_eq!(pinches(&[(0.1, INDEX), (0.1, OPEN), (0.6, INDEX)]), ["left", "left"]);
    }

    #[test]
    fn drag_survives_a_dropout_but_ends_when_the_hand_is_lost() {
        let ring = Some(hand(RING));
        assert_eq!(actions(&[(0.1, ring), (0.1, None), (0.1, ring)]), ["press"]);
        assert_eq!(actions(&[(0.1, ring), (0.2, None), (0.2, None), (0.2, None)]), ["press", "release"]);
        assert_eq!(pinches(&[(0.1, RING), (0.1, OPEN)]), ["press", "release"]);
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
        assert_eq!(after(100, 0.1), (810, 450)); // Index tip (270, 200) scaled to the screen
    }
}
