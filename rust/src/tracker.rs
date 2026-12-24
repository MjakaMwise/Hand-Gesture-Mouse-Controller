//! Single-hand landmark tracking: a Rust version of MediaPipe Hands' pipeline.
//!
//! 1. The palm model finds a hand in the whole frame. It is slower, so it only runs
//!    when no hand is being tracked.
//! 2. The landmark model finds 21 points in an upright crop around the hand.
//! 3. Those points give the crop for the next frame.
//!
//! Constants come from MediaPipe's palm_detection and hand_landmark graphs.

use crate::frame::{Frame, Outside};
use anyhow::{anyhow, Context, Result};
use rten::Model;
use rten_tensor::prelude::*;
use rten_tensor::NdTensor;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

const PALM_SIZE: usize = 192;
const PALM_VALUES: usize = 18; // Box centre and size, then 7 keypoints
const PALM_MIN_SCORE: f32 = 0.5;
const PALM_OVERLAP: f32 = 0.3;
const HAND_SIZE: usize = 224;
const HAND_MIN_PRESENCE: f32 = 0.5;

pub type Point = (f32, f32);
/// The 21 MediaPipe hand landmarks, in frame pixels.
pub type Landmarks = [Point; 21];

/// A rotated square in frame pixels. Rotation is clockwise on screen, in radians.
#[derive(Clone, Copy, Debug)]
struct Crop {
    cx: f32,
    cy: f32,
    size: f32,
    rotation: f32,
}

impl Crop {
    /// Enlarge a rotated box to a square, moving it `shift` box heights towards the fingers.
    fn around(centre: Point, width: f32, height: f32, rotation: f32, scale: f32, shift: f32) -> Self {
        let (sin, cos) = rotation.sin_cos();
        Self {
            cx: centre.0 + height * shift * sin,
            cy: centre.1 - height * shift * cos,
            size: width.max(height) * scale,
            rotation,
        }
    }

    /// Map crop coordinates (0-1) to frame pixels.
    fn to_frame(self, u: f32, v: f32) -> Point {
        let (sin, cos) = self.rotation.sin_cos();
        let (x, y) = ((u - 0.5) * self.size, (v - 0.5) * self.size);
        (self.cx + x * cos - y * sin, self.cy + x * sin + y * cos)
    }

    fn to_tensor(self, frame: &Frame, size: usize, outside: Outside) -> NdTensor<f32, 4> {
        let mut data = Vec::with_capacity(size * size * 3);
        for row in 0..size {
            for col in 0..size {
                let (x, y) = self.to_frame((col as f32 + 0.5) / size as f32, (row as f32 + 0.5) / size as f32);
                data.extend(frame.sample(x, y, outside));
            }
        }
        NdTensor::from_data([1, size, size, 3], data)
    }
}

/// The rotation that makes a hand upright, given two points along it.
fn hand_rotation(wrist: Point, knuckles: Point) -> f32 {
    let angle = FRAC_PI_2 - (wrist.1 - knuckles.1).atan2(knuckles.0 - wrist.0);
    (angle + PI).rem_euclid(TAU) - PI
}

pub struct HandTracker {
    palm_model: Model,
    hand_model: Model,
    anchors: Vec<Point>,
    crop: Option<Crop>,
}

impl HandTracker {
    pub fn new() -> Result<Self> {
        Ok(Self {
            palm_model: Model::load_static_slice(include_bytes!("../models/palm_detection_full.onnx"))
                .context("loading the palm model")?,
            hand_model: Model::load_static_slice(include_bytes!("../models/hand_landmark_full.onnx"))
                .context("loading the hand model")?,
            anchors: palm_anchors(),
            crop: None,
        })
    }

    /// Find the hand in the next video frame.
    pub fn track(&mut self, frame: &Frame) -> Result<Option<Landmarks>> {
        let crop = match self.crop.take() {
            Some(crop) => Some(crop),
            None => self.find_palm(frame)?,
        };
        let Some(crop) = crop else { return Ok(None) };
        let landmarks = self.find_landmarks(frame, crop)?;
        self.crop = landmarks.as_ref().map(crop_from_landmarks);
        Ok(landmarks)
    }

    fn find_palm(&self, frame: &Frame) -> Result<Option<Crop>> {
        // The whole frame, padded to a square
        let whole = Crop {
            cx: frame.width as f32 / 2.0,
            cy: frame.height as f32 / 2.0,
            size: frame.width.max(frame.height) as f32,
            rotation: 0.0,
        };
        let input = whole.to_tensor(frame, PALM_SIZE, Outside::Black);
        let [boxes, scores] = run(&self.palm_model, input, ["Identity", "Identity_1"])?;

        let Some(palm) = best_palm(&boxes, &scores, &self.anchors) else { return Ok(None) };
        let point = |i: usize| whole.to_frame(palm[i], palm[i + 1]);
        let wrist = point(4);
        let middle_knuckle = point(8);
        let (width, height) = (palm[2] * whole.size, palm[3] * whole.size);
        Ok(Some(Crop::around(point(0), width, height, hand_rotation(wrist, middle_knuckle), 2.6, 0.5)))
    }

    fn find_landmarks(&self, frame: &Frame, crop: Crop) -> Result<Option<Landmarks>> {
        let input = crop.to_tensor(frame, HAND_SIZE, Outside::NearestEdge);
        // Points are x, y, z per landmark, in crop pixels
        let [points, presence] = run(&self.hand_model, input, ["Identity", "Identity_1"])?;
        if presence[0] < HAND_MIN_PRESENCE {
            return Ok(None);
        }
        let size = HAND_SIZE as f32;
        Ok(Some(std::array::from_fn(|i| crop.to_frame(points[i * 3] / size, points[i * 3 + 1] / size))))
    }
}

/// Run a model on one input and return the named outputs, flattened.
fn run<const N: usize>(model: &Model, input: NdTensor<f32, 4>, outputs: [&str; N]) -> Result<[Vec<f32>; N]> {
    let input_id = *model.input_ids().first().context("model has no input")?;
    let mut ids = Vec::with_capacity(N);
    for name in outputs {
        ids.push(model.node_id(name)?);
    }
    let values = model.run(vec![(input_id, input.into())], &ids, None)?;
    let mut flat = Vec::with_capacity(N);
    for value in values {
        let tensor = value.into_tensor::<f32>().context("model output is not f32")?;
        flat.push(tensor.to_vec());
    }
    flat.try_into().map_err(|_| anyhow!("model returned the wrong number of outputs"))
}

/// Centres of the grid cells the palm model's predictions are relative to.
fn palm_anchors() -> Vec<Point> {
    let mut anchors = Vec::new();
    for (cells, per_cell) in [(24, 2), (12, 6)] {
        for y in 0..cells {
            for x in 0..cells {
                let centre = ((x as f32 + 0.5) / cells as f32, (y as f32 + 0.5) / cells as f32);
                anchors.extend(std::iter::repeat_n(centre, per_cell));
            }
        }
    }
    anchors
}

/// The most confident palm, averaged with the predictions that overlap it.
fn best_palm(boxes: &[f32], scores: &[f32], anchors: &[Point]) -> Option<[f32; PALM_VALUES]> {
    let palms: Vec<(f32, [f32; PALM_VALUES])> = boxes
        .chunks_exact(PALM_VALUES)
        .zip(scores)
        .zip(anchors)
        .filter_map(|((raw, &score), anchor)| {
            let score = 1.0 / (1.0 + (-score.clamp(-100.0, 100.0)).exp());
            (score >= PALM_MIN_SCORE).then(|| {
                let palm = std::array::from_fn(|i| {
                    let offset = match i {
                        2 | 3 => 0.0, // Width and height are not positions
                        _ if i % 2 == 0 => anchor.0,
                        _ => anchor.1,
                    };
                    raw[i] / PALM_SIZE as f32 + offset
                });
                (score, palm)
            })
        })
        .collect();

    let (_, best) = palms.iter().max_by(|a, b| a.0.total_cmp(&b.0))?;
    let mut total = 0.0;
    let mut average = [0.0; PALM_VALUES];
    for (score, palm) in palms.iter().filter(|(_, palm)| overlap(best, palm) > PALM_OVERLAP) {
        total += score;
        for (sum, value) in average.iter_mut().zip(palm) {
            *sum += value * score;
        }
    }
    // A degenerate box does not even overlap itself
    (total > 0.0).then(|| average.map(|sum| sum / total))
}

/// Intersection over union of two centre-and-size boxes.
fn overlap(a: &[f32; PALM_VALUES], b: &[f32; PALM_VALUES]) -> f32 {
    let side = |i: usize| {
        let low = (a[i] - a[i + 2] / 2.0).max(b[i] - b[i + 2] / 2.0);
        let high = (a[i] + a[i + 2] / 2.0).min(b[i] + b[i + 2] / 2.0);
        (high - low).max(0.0)
    };
    let shared = side(0) * side(1);
    shared / (a[2] * a[3] + b[2] * b[3] - shared)
}

/// Where to look for the hand in the next frame.
fn crop_from_landmarks(points: &Landmarks) -> Crop {
    // Fingertips move too much to give a steady crop, so use the palm and lower joints
    const STEADY: [usize; 12] = [0, 1, 2, 3, 5, 6, 9, 10, 13, 14, 17, 18];
    let mid = |a: Point, b: Point| ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
    let rotation = hand_rotation(points[0], mid(mid(points[5], points[13]), points[9]));

    // Bounding box along the hand's own axes
    let (sin, cos) = rotation.sin_cos();
    let (mut low, mut high) = ((f32::MAX, f32::MAX), (f32::MIN, f32::MIN));
    for (x, y) in STEADY.map(|i| points[i]) {
        let (u, v) = (x * cos + y * sin, y * cos - x * sin);
        low = (low.0.min(u), low.1.min(v));
        high = (high.0.max(u), high.1.max(v));
    }
    let (u, v) = mid(low, high);
    let centre = (u * cos - v * sin, u * sin + v * cos);
    Crop::around(centre, high.0 - low.0, high.1 - low.1, rotation, 2.0, 0.1)
}
