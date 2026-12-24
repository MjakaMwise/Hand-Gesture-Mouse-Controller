//! Print the hand landmarks found in image files, tracked as if they were video frames.
use hand_mouse::{frame::Frame, tracker::HandTracker};
use std::time::Instant;

fn main() -> anyhow::Result<()> {
    let mut tracker = HandTracker::new()?;
    for path in std::env::args().skip(1) {
        let image = image::open(&path)?.to_rgb8();
        let frame = Frame::new(image.width() as usize, image.height() as usize, image.into_raw());
        let start = Instant::now();
        let landmarks = tracker.track(&frame)?;
        eprintln!("{path}: {:.1} ms", start.elapsed().as_secs_f32() * 1000.0);
        match landmarks {
            Some(points) => println!("{}", points.map(|(x, y)| format!("{x:.2},{y:.2}")).join(" ")),
            None => println!("none"),
        }
    }
    Ok(())
}
