//! The few picture operations the reader needs.

use image::{Rgb, RgbImage};

/// An 8-bit gray picture.
#[derive(Clone)]
pub struct Gray {
    pub w: usize,
    pub h: usize,
    pub data: Vec<u8>,
}

impl Gray {
    pub fn from_rgb(img: &RgbImage) -> Self {
        let data = img
            .as_raw()
            .as_chunks::<3>()
            .0
            .iter()
            .map(|p| ((p[0] as u32 * 4899 + p[1] as u32 * 9617 + p[2] as u32 * 1868 + 8192) >> 14) as u8)
            .collect();
        Self { w: img.width() as usize, h: img.height() as usize, data }
    }

    pub fn at(&self, x: usize, y: usize) -> i32 {
        self.data[y * self.w + x] as i32
    }

    pub fn row(&self, y: usize) -> &[u8] {
        &self.data[y * self.w..(y + 1) * self.w]
    }

    pub fn transposed(&self) -> Self {
        let mut data = vec![0; self.data.len()];
        const B: usize = 32; // in blocks, to stay in the cache
        for by in (0..self.h).step_by(B) {
            for bx in (0..self.w).step_by(B) {
                for y in by..(by + B).min(self.h) {
                    for x in bx..(bx + B).min(self.w) {
                        data[x * self.h + y] = self.data[y * self.w + x];
                    }
                }
            }
        }
        Self { w: self.h, h: self.w, data }
    }

    /// The pixels of a box, clipped to the picture.
    pub fn values(&self, x0: i32, y0: i32, x1: i32, y1: i32) -> Vec<f32> {
        let (x0, x1) = (x0.clamp(0, self.w as i32) as usize, x1.clamp(0, self.w as i32) as usize);
        let (y0, y1) = (y0.clamp(0, self.h as i32) as usize, y1.clamp(0, self.h as i32) as usize);
        let mut out = Vec::new();
        for y in y0..y1 {
            out.extend(self.row(y)[x0..x1.max(x0)].iter().map(|&v| v as f32));
        }
        out
    }
}

/// Percentile with linear interpolation between neighbors.
pub fn percentile(v: &[f32], p: f32) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    let mut v = v.to_vec();
    let at = (v.len() - 1) as f32 * p / 100.0;
    let i = at.floor() as usize;
    let (_, &mut lo, above) = v.select_nth_unstable_by(i, f32::total_cmp);
    let hi = above.iter().copied().min_by(f32::total_cmp).unwrap_or(lo);
    lo + (hi - lo) * (at - i as f32)
}

pub fn median(v: &[f32]) -> f32 {
    percentile(v, 50.0)
}

/// Resizes by averaging when shrinking and with a cubic curve when growing.
pub fn resize(img: &RgbImage, w: u32, h: u32) -> RgbImage {
    let (sw, sh) = img.dimensions();
    if (sw, sh) == (w, h) {
        return img.clone();
    }
    let xs = weights(sw as usize, w as usize);
    let ys = weights(sh as usize, h as usize);
    let src = img.as_raw();
    let stride = sw as usize * 3;
    let mut out = vec![0u8; (w * h * 3) as usize];
    let many = w as usize * h as usize > 50_000;
    let threads = if many { std::thread::available_parallelism().map_or(1, |n| n.get().min(8)) } else { 1 };
    let rows = (h as usize).div_ceil(threads);
    std::thread::scope(|s| {
        for (part, chunk) in out.chunks_mut(rows * w as usize * 3).enumerate() {
            let (xs, ys) = (&xs, &ys);
            s.spawn(move || {
                let mut line = vec![0f32; stride];
                for (i, dst) in chunk.chunks_mut(w as usize * 3).enumerate() {
                    line.fill(0.0);
                    for &(y, k) in &ys[part * rows + i] {
                        for (l, &p) in line.iter_mut().zip(&src[y * stride..(y + 1) * stride]) {
                            *l += p as f32 * k;
                        }
                    }
                    for (px, ws) in dst.as_chunks_mut::<3>().0.iter_mut().zip(xs) {
                        let mut sum = [0f32; 3];
                        for &(x, k) in ws {
                            for (c, s) in sum.iter_mut().enumerate() {
                                *s += line[x * 3 + c] * k;
                            }
                        }
                        for (d, s) in px.iter_mut().zip(sum) {
                            *d = s.round().clamp(0.0, 255.0) as u8;
                        }
                    }
                }
            });
        }
    });
    RgbImage::from_raw(w, h, out).expect("the buffer has the picture's size")
}

/// For every target pixel, the source pixels it's made of and their shares.
fn weights(from: usize, to: usize) -> Vec<Vec<(usize, f32)>> {
    let scale = from as f64 / to as f64;
    let cubic = |d: f64| {
        const A: f64 = -0.75;
        let d = d.abs();
        if d <= 1.0 {
            (A + 2.0) * d.powi(3) - (A + 3.0) * d.powi(2) + 1.0
        } else if d < 2.0 {
            A * d.powi(3) - 5.0 * A * d.powi(2) + 8.0 * A * d - 4.0 * A
        } else {
            0.0
        }
    };
    (0..to)
        .map(|i| {
            if scale > 1.0 {
                let (a, b) = (i as f64 * scale, ((i + 1) as f64 * scale).min(from as f64));
                (a.floor() as usize..(b.ceil() as usize).min(from))
                    .map(|x| (x, (((x + 1) as f64).min(b) - (x as f64).max(a)) / (b - a)))
                    .filter(|w| w.1 > 1e-6)
                    .map(|(x, k)| (x, k as f32))
                    .collect()
            } else {
                let at = (i as f64 + 0.5) * scale - 0.5;
                let first = at.floor() as i64 - 1;
                (first..first + 4)
                    .map(|x| (x.clamp(0, from as i64 - 1) as usize, cubic(at - x as f64) as f32))
                    .collect()
            }
        })
        .collect()
}

/// A box cut out of the picture, clipped to it. None when nothing is left.
pub fn crop(img: &RgbImage, x0: i32, y0: i32, x1: i32, y1: i32) -> Option<RgbImage> {
    let (w, h) = (img.width() as i32, img.height() as i32);
    let (x0, y0, x1, y1) = (x0.clamp(0, w), y0.clamp(0, h), x1.clamp(0, w), y1.clamp(0, h));
    (x1 > x0 && y1 > y0)
        .then(|| image::imageops::crop_imm(img, x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32).to_image())
}

/// Adds a margin that repeats the edge pixels.
pub fn pad(img: &RgbImage, by: u32) -> RgbImage {
    let (w, h) = img.dimensions();
    RgbImage::from_fn(w + 2 * by, h + 2 * by, |x, y| -> Rgb<u8> {
        *img.get_pixel(x.saturating_sub(by).min(w - 1), y.saturating_sub(by).min(h - 1))
    })
}
