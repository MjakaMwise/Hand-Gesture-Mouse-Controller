/// An RGB image, 3 bytes per pixel, rows top to bottom.
pub struct Frame {
    pub width: usize,
    pub height: usize,
    pub data: Vec<u8>,
}

impl Frame {
    pub fn new(width: usize, height: usize, data: Vec<u8>) -> Self {
        assert_eq!(data.len(), width * height * 3, "frame size mismatch");
        Self { width, height, data }
    }

    /// Flip left to right so moving your hand right moves the cursor right.
    pub fn mirror(&mut self) {
        for row in self.data.chunks_exact_mut(self.width * 3) {
            for x in 0..self.width / 2 {
                let other = self.width - 1 - x;
                for c in 0..3 {
                    row.swap(x * 3 + c, other * 3 + c);
                }
            }
        }
    }

    fn pixel(&self, x: i32, y: i32, outside: Outside) -> [f32; 3] {
        let (w, h) = (self.width as i32, self.height as i32);
        if matches!(outside, Outside::Black) && (x < 0 || y < 0 || x >= w || y >= h) {
            return [0.0; 3];
        }
        let i = (y.clamp(0, h - 1) * w + x.clamp(0, w - 1)) as usize * 3;
        [self.data[i] as f32, self.data[i + 1] as f32, self.data[i + 2] as f32]
    }

    /// Bilinear sample, where (0.5, 0.5) is the centre of the first pixel. Returns 0-1 RGB.
    pub fn sample(&self, x: f32, y: f32, outside: Outside) -> [f32; 3] {
        let (x, y) = (x - 0.5, y - 0.5);
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let (x0, y0) = (x0 as i32, y0 as i32);
        let p00 = self.pixel(x0, y0, outside);
        let p10 = self.pixel(x0 + 1, y0, outside);
        let p01 = self.pixel(x0, y0 + 1, outside);
        let p11 = self.pixel(x0 + 1, y0 + 1, outside);
        std::array::from_fn(|c| {
            let top = p00[c] + (p10[c] - p00[c]) * fx;
            let bottom = p01[c] + (p11[c] - p01[c]) * fx;
            (top + (bottom - top) * fy) / 255.0
        })
    }
}

/// What sampling returns beyond the image edge.
#[derive(Clone, Copy)]
pub enum Outside {
    Black,
    NearestEdge,
}
