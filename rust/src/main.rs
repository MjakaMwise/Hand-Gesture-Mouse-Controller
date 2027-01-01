use anyhow::{bail, Context, Result};
use enigo::{Axis, Button, Coordinate, Direction, Enigo, Mouse as _, Settings};
use hand_mouse::frame::Frame;
use hand_mouse::gestures::{GestureController, Mouse};
use hand_mouse::tracker::{HandTracker, Landmarks, Point};
use minifb::{Key, Window, WindowOptions};
use nokhwa::pixel_format::RgbFormat;
use nokhwa::utils::{CameraFormat, CameraIndex, FrameFormat, RequestedFormat, RequestedFormatType, Resolution};
use nokhwa::Camera;
use std::time::Instant;

const INSTRUCTIONS: &str = "\
Hand Mouse
  Move cursor   point with your index finger
  Left click    pinch thumb and index finger (twice quickly to double click)
  Right click   pinch thumb and middle finger
  Drag          hold thumb and ring finger together
  Scroll        make a fist with your thumb up or down
Keep the other fingers up while you pinch.
Press Esc in the preview window to quit.";

const BONES: [(usize, usize); 21] = [
    (0, 1), (1, 2), (2, 3), (3, 4),
    (0, 5), (5, 6), (6, 7), (7, 8),
    (5, 9), (9, 10), (10, 11), (11, 12),
    (9, 13), (13, 14), (14, 15), (15, 16),
    (13, 17), (0, 17), (17, 18), (18, 19), (19, 20),
];
const GREEN: u32 = 0x00EB00;

struct SystemMouse(Enigo);

impl Mouse for SystemMouse {
    fn move_to(&mut self, x: i32, y: i32) -> Result<()> {
        Ok(self.0.move_mouse(x, y, Coordinate::Abs)?)
    }
    fn left_click(&mut self) -> Result<()> {
        Ok(self.0.button(Button::Left, Direction::Click)?)
    }
    fn right_click(&mut self) -> Result<()> {
        Ok(self.0.button(Button::Right, Direction::Click)?)
    }
    fn press_left(&mut self) -> Result<()> {
        Ok(self.0.button(Button::Left, Direction::Press)?)
    }
    fn release_left(&mut self) -> Result<()> {
        Ok(self.0.button(Button::Left, Direction::Release)?)
    }
    fn scroll_up(&mut self) -> Result<()> {
        Ok(self.0.scroll(-1, Axis::Vertical)?)
    }
    fn scroll_down(&mut self) -> Result<()> {
        Ok(self.0.scroll(1, Axis::Vertical)?)
    }
}

fn main() -> Result<()> {
    let camera_index = match std::env::args().nth(1) {
        Some(arg) => arg.parse().context("usage: hand-mouse [camera number]")?,
        None => 0,
    };

    // Use real pixels for cursor positions on scaled Windows displays
    #[cfg(target_os = "windows")]
    if enigo::set_dpi_awareness().is_err() {
        eprintln!("Warning: could not enable DPI awareness; the cursor may be offset.");
    }

    let enigo = Enigo::new(&Settings::default()).context("connecting to the mouse")?;
    let screen = enigo.main_display().context("reading the screen size")?;
    let cursor = enigo.location().context("reading the cursor position")?;
    let mut gestures = GestureController::new(SystemMouse(enigo), screen, cursor);
    let mut tracker = HandTracker::new()?;
    let mut camera = open_camera(camera_index)?;

    println!("{INSTRUCTIONS}");
    let result = run(&mut camera, &mut tracker, &mut gestures);
    // Never exit with the button held, even after an error
    let released = gestures.release();
    result.and(released)
}

fn open_camera(index: u32) -> Result<Camera> {
    #[cfg(target_os = "macos")]
    {
        let (sender, receiver) = std::sync::mpsc::channel();
        nokhwa::nokhwa_initialize(move |granted| {
            let _ = sender.send(granted);
        });
        if !receiver.recv()? {
            bail!("camera access was denied; allow it in System Settings > Privacy & Security");
        }
    }

    let vga = |format| RequestedFormatType::Closest(CameraFormat::new(Resolution::new(640, 480), format, 30));
    let requests = [
        vga(FrameFormat::MJPEG),
        vga(FrameFormat::YUYV),
        vga(FrameFormat::NV12),
        RequestedFormatType::None, // Whatever the camera offers first
    ];
    let mut last_error = None;
    for request in requests {
        let opened = Camera::new(CameraIndex::Index(index), RequestedFormat::new::<RgbFormat>(request))
            .and_then(|mut camera| camera.open_stream().map(|()| camera));
        match opened {
            Ok(camera) => return Ok(camera),
            Err(error) => last_error = Some(error),
        }
    }
    match last_error {
        Some(error) => Err(error).with_context(|| format!("could not open camera {index}")),
        None => bail!("could not open camera {index}"),
    }
}

fn run(camera: &mut Camera, tracker: &mut HandTracker, gestures: &mut GestureController<SystemMouse>) -> Result<()> {
    let mut window: Option<Window> = None;
    let mut last_frame = Instant::now();
    loop {
        let image = camera.frame().context("reading from the camera")?.decode_image::<RgbFormat>()?;
        let mut frame = Frame::new(image.width() as usize, image.height() as usize, image.into_raw());
        frame.mirror();

        let hand = tracker.track(&frame)?;
        let dt = last_frame.elapsed().as_secs_f32();
        last_frame = Instant::now();
        gestures.update(hand.as_ref(), (frame.width, frame.height), dt)?;

        let window = match &mut window {
            Some(window) => window,
            None => {
                let mut created = Window::new("Hand Mouse - Esc to quit", frame.width, frame.height, WindowOptions::default())?;
                created.set_target_fps(0); // The camera already sets the pace
                window.insert(created)
            }
        };
        window.update_with_buffer(&preview(&frame, hand.as_ref()), frame.width, frame.height)?;
        if !window.is_open() || window.is_key_down(Key::Escape) {
            return Ok(());
        }
    }
}

/// The camera image with the hand drawn on top, as 0RGB pixels.
fn preview(frame: &Frame, hand: Option<&Landmarks>) -> Vec<u32> {
    let mut pixels: Vec<u32> = frame
        .data
        .chunks_exact(3)
        .map(|p| u32::from_be_bytes([0, p[0], p[1], p[2]]))
        .collect();
    let mut dot = |(x, y): Point, radius: i32| {
        for py in y as i32 - radius..=y as i32 + radius {
            for px in x as i32 - radius..=x as i32 + radius {
                if (0..frame.width as i32).contains(&px) && (0..frame.height as i32).contains(&py) {
                    pixels[py as usize * frame.width + px as usize] = GREEN;
                }
            }
        }
    };
    if let Some(hand) = hand {
        for (start, end) in BONES.map(|(a, b)| (hand[a], hand[b])) {
            let (dx, dy) = (end.0 - start.0, end.1 - start.1);
            let steps = dx.abs().max(dy.abs()).ceil().max(1.0);
            for i in 0..=steps as usize {
                let t = i as f32 / steps;
                dot((start.0 + dx * t, start.1 + dy * t), 1);
            }
        }
        for &point in hand {
            dot(point, 3);
        }
    }
    pixels
}
