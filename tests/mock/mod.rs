//! Draws a stand-in for the customization screen with known values.

use std::collections::HashMap;
use std::sync::LazyLock;

use a2look::reader::{Rgb as Color, Value};
use ab_glyph::{FontVec, PxScale};
use image::{Rgb, RgbImage};
use imageproc::drawing::{draw_filled_circle_mut, draw_filled_rect_mut, draw_polygon_mut, draw_text_mut, text_size};
use imageproc::point::Point;
use imageproc::rect::Rect;

pub type Values = HashMap<&'static str, Value>;
type Section = (&'static str, &'static [&'static str]);

/// Names starting with # are 2D grids, with @ colors, and with % lists of pictures.
pub const PAGES: &[&[Section]] = &[
    &[
        ("Body", &["Height", "Build", "Width", "Vein Intensity"]),
        ("Head", &["Head Size", "Neck Thickness", "Neck Length"]),
    ],
    &[
        ("Arm Length", &["Upper Arm Length", "Lower Arm Length"]),
        (
            "Arm Thickness",
            &[
                "Overall Arm Thickness",
                "Bicep Thickness",
                "Tricep Thickness",
                "Forearm Thickness",
                "Arm Muscle Definition",
            ],
        ),
        ("Hands", &["Hand Size", "Finger Length", "Finger Thickness"]),
    ],
    &[
        ("Shoulder / Trapezius", &["Shoulder Size", "Trapezius Size"]),
        ("Chest / Rib Cage", &["Rib Cage Size", "Rib Cage Length", "Chest Size", "#Chest Position", "Back Muscles"]),
        ("Belly / Waist", &["Waist Circumference", "Waist Length", "Belly Protrusion", "Abdominal Definition"]),
    ],
    &[
        ("Hips", &["Hip Size", "@Hip Color", "Hip Height"]),
        (
            "Legs",
            &[
                "Leg Thickness",
                "Thigh Length",
                "Thigh Thickness",
                "Calf Length",
                "Calf Thickness",
                "Foot Width",
                "Leg Muscle Definition",
            ],
        ),
    ],
];

/// Pages of Style as they are in the game: the same block of settings again and again, with names
/// that are nearly the same. Each has its icon and small icon.
pub const MAKEUP: &[(usize, Option<usize>, &[Section])] = &[
    (1, Some(0), &[("Contour", &["%Contour Shape", "@Contour Color", "Contour Intensity", "Contour Gloss"])]),
    (
        1,
        Some(1),
        &[
            ("Highlighter", &["%Highlighter Shape", "@Highlighter Color", "Highlighter Intensity", "Highlighter Gloss"]),
            (
                "Blush",
                &[
                    "%Blush Shape",
                    "@Blush Color",
                    "Blush Intensity",
                    "Blush Gloss",
                    "#Blush Glitter Distribution",
                    "@Blush Glitter Color",
                    "Blush Glitter Particle Size",
                    "Blush Glitter Intensity",
                    "Blush Glitter Reflection",
                ],
            ),
        ],
    ),
    (
        2,
        Some(0),
        &[(
            "Eyeliner",
            &["%Eyeliner Shape", "@Eyeliner Color", "Eyeliner Intensity", "Eyeliner Gloss", "Eyeliner Reflection"],
        )],
    ),
    (
        2,
        Some(1),
        &[
            (
                "Base",
                &[
                    "%Eyeshadow Shape",
                    "@Eyeshadow Color",
                    "Eyeshadow Intensity",
                    "Eyeshadow Gloss",
                    "Eyeshadow Reflection",
                    "#Eyeshadow Glitter Distribution",
                    "@Eyeshadow Glitter Color",
                    "Eyeshadow Glitter Particle Size",
                    "Eyeshadow Glitter Opacity",
                    "Eyeshadow Glitter Reflection",
                ],
            ),
            (
                "Eyeshadow Detail",
                &[
                    "%Eyeshadow Detail Shape",
                    "@Eyeshadow Detail Color",
                    "Eyeshadow Detail Intensity",
                    "Eyeshadow Detail Gloss",
                    "Eyeshadow Detail Reflection",
                    "#Eyeshadow Detail Glitter Distribution",
                    "@Eyeshadow Detail Glitter Color",
                    "Eyeshadow Detail Glitter Particle Size",
                    "Eyeshadow Detail Glitter Opacity",
                    "Eyeshadow Detail Glitter Reflection",
                ],
            ),
        ],
    ),
    (
        3,
        None,
        &[
            (
                "Base",
                &[
                    "%Lip Shape",
                    "@Lip Color",
                    "Lip Intensity",
                    "Lip Gloss",
                    "Lip Reflection",
                    "#Lip Glitter Distribution",
                    "@Lip Glitter Color",
                    "Lip Glitter Particle Size",
                    "Lip Glitter Opacity",
                    "Lip Glitter Reflection",
                ],
            ),
            (
                "Detail",
                &["%Lip Detail Shape", "@Lip Detail Color", "Lip Detail Intensity", "Lip Detail Gloss", "Lip Detail Reflection"],
            ),
        ],
    ),
    (
        4,
        None,
        &[
            ("Mole", &["%Mole Shape", "@Mole Color", "Mole Intensity", "#Mole Position"]),
            ("Freckle", &["%Freckle Shape", "@Freckle Color", "Freckle Intensity"]),
        ],
    ),
    (
        5,
        Some(1),
        &[(
            "War Paint",
            &[
                "%War Paint Design",
                "@Base Color",
                "Base Texture Intensity",
                "Base Metallic",
                "Base Gloss",
                "@Accent Color",
                "Accent Texture Intensity",
                "Accent Metallic",
                "Accent Gloss",
            ],
        )],
    ),
];

/// The scrolling part, at 1080 high.
const TOP: i32 = 150;
const BOTTOM: i32 = 940;

static FONTS: LazyLock<[FontVec; 2]> = LazyLock::new(|| {
    ["C:/Windows/Fonts/segoeui.ttf", "C:/Windows/Fonts/segoeuib.ttf"]
        .map(|f| FontVec::try_from_vec(std::fs::read(f).expect("Segoe UI comes with Windows")).unwrap())
});

static GRID: LazyLock<RgbImage> = LazyLock::new(|| picture(include_bytes!("grid.png")));
static MARKER: LazyLock<RgbImage> = LazyLock::new(|| picture(include_bytes!("marker.png")));

fn picture(png: &[u8]) -> RgbImage {
    image::load_from_memory(png).unwrap().into_rgb8()
}

struct Canvas {
    img: RgbImage,
    k: f32,
}

impl Canvas {
    fn s(&self, v: f32) -> i32 {
        (v * self.k).round() as i32
    }

    fn rect(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, c: [u8; 3]) {
        let size = ((x1 - x0).max(1) as u32, (y1 - y0).max(1) as u32);
        draw_filled_rect_mut(&mut self.img, Rect::at(x0, y0).of_size(size.0, size.1), Rgb(c));
    }

    fn bar(&mut self, x0: i32, x1: i32, y: i32, thick: f32, c: [u8; 3]) {
        let t = self.s(thick).max(1);
        self.rect(x0, y - t / 2, x1, y - t / 2 + t, c);
    }

    fn shape(&mut self, points: &[(i32, i32)], c: [u8; 3]) {
        let points: Vec<_> = points.iter().map(|p| Point::new(p.0, p.1)).collect();
        draw_polygon_mut(&mut self.img, &points, Rgb(c));
    }

    fn diamond(&mut self, x: i32, y: i32, r: i32, fill: [u8; 3], edge: [u8; 3]) {
        for (r, c) in [(r, edge), (r - self.s(1.0).max(1), fill)] {
            self.shape(&[(x - r, y), (x, y - r), (x + r, y), (x, y + r)], c);
        }
    }

    /// `y` is the middle of the text; `x` its start, or its middle too.
    #[allow(clippy::too_many_arguments)]
    fn text(&mut self, x: i32, y: i32, text: &str, px: f32, bold: bool, centered: bool, c: [u8; 3]) {
        let scale = PxScale::from(px * self.k * 1.33);
        let font = &FONTS[bold as usize];
        let (w, _) = text_size(scale, font, text);
        let x = if centered { x - w as i32 / 2 } else { x };
        draw_text_mut(&mut self.img, Rgb(c), x, y - (scale.y * 0.53) as i32, scale, font, text);
    }

    fn slider(&mut self, x: f32, y: i32, v: i32) {
        const LENGTH: f32 = 289.0;
        let (a, b, at) = (self.s(x), self.s(x + LENGTH), self.s(x + LENGTH * v as f32 / 100.0));
        self.bar(a, b, y, 5.0, [38, 41, 50]);
        if v > 0 {
            self.bar(a, at, y, 5.0, [42, 160, 160]);
        }
        self.diamond(at, y, self.s(9.0), [24, 90, 84], [120, 200, 180]);
        let dot = self.s(2.0);
        draw_filled_circle_mut(&mut self.img, (at, y), dot, Rgb([230, 255, 245]));
        let r = self.s(6.0);
        for (x, way, on) in [(self.s(x - 17.0), -1, v > 0), (self.s(x + LENGTH + 58.0), 1, v < 100)] {
            let c = if on { [225; 3] } else { [90; 3] };
            self.shape(&[(x + way * r, y), (x - way * r, y - r), (x - way * r, y + r)], c);
        }
        self.text(self.s(x + LENGTH + 28.0), y, &v.to_string(), 15.0, false, true, [215, 215, 210]);
    }

    /// Measured from a screenshot: palette, rainbow strip, then the two codes.
    fn picker(&mut self, x: i32, y: i32, game: Color, web: Color) {
        let (w, tall) = (self.s(395.0), self.s(113.0));
        for dy in 0..tall {
            for dx in 0..w {
                let (light, white) = (1.0 - dy as f32 / tall as f32, 1.0 - dx as f32 / w as f32);
                let c = [255.0 * light, 255.0 * light * white, 255.0 * light * white].map(|c| c as u8);
                if let Some(p) = self.img.get_pixel_mut_checked((x + dx) as u32, (y + dy).max(0) as u32) {
                    *p = Rgb(c);
                }
            }
        }
        let top = y + self.s(134.0);
        for dx in 0..w {
            let hue = dx as f32 / w as f32 * 6.0;
            let part =
                |mid: f32| ((2.0 - (hue - mid).abs().min(6.0 - (hue - mid).abs())).clamp(0.0, 1.0) * 255.0) as u8;
            self.rect(x + dx, top, x + dx + 1, top + self.s(20.0), [part(0.0), part(2.0), part(4.0)]);
        }
        let at = top + self.s(45.0);
        for (from, code) in [(35.0, game), (224.0, web)] {
            let from = x + self.s(from);
            self.rect(from, at - self.s(12.0), from + self.s(139.0), at + self.s(12.0), [18, 18, 22]);
            self.text(from + self.s(69.0), at, &code.to_string(), 15.0, true, true, [235; 3]);
        }
        let n = game.hsb();
        let at_hsb = top + self.s(80.0);
        for (from, name, n) in [(0.0, "H", n.h), (70.0, "S", n.s), (140.0, "B", n.b)] {
            let from = x + self.s(from);
            self.text(from, at_hsb, name, 14.0, true, false, [235; 3]);
            self.rect(
                from + self.s(13.0),
                at_hsb - self.s(12.0),
                from + self.s(64.0),
                at_hsb + self.s(12.0),
                [20, 20, 22],
            );
            self.text(from + self.s(39.0), at_hsb, &n.to_string(), 15.0, true, true, [235; 3]);
        }
        self.rect(x + w - self.s(26.0), at + self.s(22.0), x + w, at + self.s(47.0), web.0);
    }

    /// Faces to pick from, all alike but for some paint. The first option is always "nothing",
    /// with a gray cross. The shapes of a detail are the same as those of the base.
    fn list(&mut self, x: f32, y: f32, name: &str, count: usize, pick: u32) {
        let mut paint = name.replace(" Detail", "").bytes().fold(7u64, |a, b| a.wrapping_mul(31).wrapping_add(b as u64));
        for i in 0..count {
            let (tx, ty) = (x + (i % 5) as f32 * 80.5, y + (i / 5) as f32 * 93.0);
            let at = |c: &Self, dx: f32, dy: f32| (c.s(tx + dx), c.s(ty + dy));
            let picked = i as u32 + 1 == pick;
            let light = |v: f32| [(if picked { v * 0.7 } else { v }) as u8; 3];
            let ((x0, y0), (x1, y1)) = (at(self, 0.0, 0.0), at(self, 74.0, 87.0));
            self.rect(x0, y0, x1, y1, if picked { [120, 215, 215] } else { [52; 3] });
            let ((x0, y0), (x1, y1)) = (at(self, 2.0, 2.0), at(self, 72.0, 85.0));
            self.rect(x0, y0, x1, y1, light(38.0));
            if i == 0 {
                for n in 0..=100 {
                    let (dx, dy) = (n as f32 * 0.69, n as f32 * 0.82);
                    for dy in [dy, 82.0 - dy] {
                        let ((x0, y0), (x1, y1)) = (at(self, 2.0 + dx, 2.0 + dy), at(self, 3.2 + dx, 3.2 + dy));
                        self.rect(x0, y0, x1, y1, light(150.0));
                    }
                }
                continue;
            }
            let ((x0, y0), (x1, y1)) = (at(self, 12.0, 4.0), at(self, 62.0, 83.0));
            self.rect(x0, y0, x1, y1, light(170.0));
            for _ in 0..3 {
                paint = paint.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                let (dx, dy) = ((paint >> 33) % 36, (paint >> 45) % 64);
                let ((x0, y0), (x1, y1)) = (at(self, 13.0 + dx as f32, 5.0 + dy as f32), at(self, 25.0 + dx as f32, 18.0 + dy as f32));
                self.rect(x0, y0, x1, y1, light(80.0 + (paint >> 55) as f32 / 8.0));
            }
        }
    }

    /// The real grid with the real marker on it, both cut from a 7680x2160 screenshot.
    fn grid(&mut self, cx: i32, cy: i32, x: i32, y: i32, see_through: bool) {
        let mut grid = GRID.clone();
        let place = |v: i32| (v as f32 / 100.0 * 204.0).round() as i32;
        let (mx, my) = (215 + place(x), 215 - place(y));
        for (px, py, p) in MARKER.enumerate_pixels() {
            let (dx, dy) = (px as i32 - 20, py as i32 - 20);
            let bright = p.0[0].max(p.0[1]).max(p.0[2]) as f32;
            // How much of the grid shows through the knot's gaps isn't known, so try both.
            let solid = if dx.abs() + dy.abs() > 18 {
                0.0
            } else if see_through {
                (bright / 90.0).min(1.0)
            } else {
                1.0
            };
            if let Some(to) = grid.get_pixel_mut_checked((mx + dx) as u32, (my + dy) as u32) {
                for c in 0..3 {
                    to.0[c] = (to.0[c] as f32 * (1.0 - solid) + p.0[c] as f32 * solid) as u8;
                }
            }
        }
        let side = (431.0 * self.k / 2.0).round() as u32;
        let grid = a2look::cv::resize(&grid, side, side);
        image::imageops::replace(&mut self.img, &grid, (cx - side as i32 / 2) as i64, (cy - side as i32 / 2) as i64);
    }
}

/// Just one grid on a black background.
pub fn draw_grid(x: i32, y: i32, h: u32, see_through: bool) -> RgbImage {
    let mut c = Canvas { img: RgbImage::new(h, h), k: h as f32 / 1080.0 };
    c.grid(c.s(500.0), c.s(500.0), x, y, see_through);
    c.img
}

/// The box with an icon's name, up and to the right of the mouse.
pub fn tooltip(img: &mut RgbImage, x: i32, y: i32, text: &str) {
    let mut c = Canvas { img: std::mem::take(img), k: 1.0 };
    let width = 24 + text.len() as i32 * 9;
    c.rect(x - 1, y - 1, x + width + 1, y + 42, [70, 80, 92]);
    c.rect(x, y, x + width, y + 41, [30, 36, 42]);
    c.text(x + 12, y + 20, text, 15.0, true, false, [240; 3]);
    *img = c.img;
}

/// The screen with the page scrolled down by `scroll`, and how far down it can go.
pub fn draw(values: &Values, page: &[Section], scroll: i32, w: u32, h: u32, jpeg: bool) -> (RgbImage, i32) {
    let k = h as f32 / 1080.0;
    let (cx, cy, reach) = (w as f32 / 2.0, h as f32 / 2.0, h as f32 * 0.7);
    let img = RgbImage::from_fn(w, h, |x, y| {
        let d = ((x as f32 - cx) / reach).powi(2) + ((y as f32 - cy) / reach).powi(2);
        let v = 14.0 + 34.0 * (-d).exp();
        Rgb([(v * 0.8) as u8, v as u8, (v * 1.5) as u8])
    });
    let mut c = Canvas { img, k };
    let mid = w as i32 / 2;
    // Somebody standing in the middle, head just under the tabs, with hair over them.
    let (rx, ry, my) = (c.s(170.0) as f32, c.s(590.0) as f32, c.s(710.0));
    for y in c.s(120.0)..h as i32 {
        let half = (rx * (1.0 - ((y - my) as f32 / ry).powi(2)).max(0.0).sqrt()) as i32;
        if half > 0 {
            c.rect(mid - half, y, mid + half, y + 1, [196, 160, 140]);
        }
    }
    for i in 0..60 {
        let x = mid + c.s((i * 83 % 440 - 220) as f32);
        c.rect(x, c.s(60.0), x + c.s(1.0).max(1), c.s(700.0), [150, 140, 125]);
    }
    for (i, tab) in ["Preset", "Face", "Hair", "Style", "Body Shape"].into_iter().enumerate() {
        let x = mid + c.s((i as f32 - 2.0) * 190.0);
        let open = i == 4;
        c.text(x, c.s(82.0), tab, 17.0, true, true, if open { [255; 3] } else { [150; 3] });
        if open {
            c.bar(x - c.s(70.0), x + c.s(70.0), c.s(106.0), 3.0, [170, 200, 255]);
        }
    }
    c.bar(c.s(60.0), w as i32 - c.s(60.0), c.s(107.0), 1.0, [45, 50, 62]);

    let left = w as f32 / k - 430.0; // the right panel's names start here
    let mut panel = Canvas { img: c.img.clone(), k };
    if page.iter().any(|s| s.1.iter().any(|n| n.starts_with('%'))) {
        // Like the real one, which is nearly black.
        panel.rect(panel.s(left - 40.0), 0, w as i32, h as i32, [3, 3, 5]);
    }
    let mut y = TOP + 18 - scroll;
    for (section, names) in page {
        let at = panel.s(y as f32);
        panel.text(panel.s(left - 18.0), at, "+", 13.0, false, false, [200; 3]);
        panel.text(panel.s(left), at, section, 18.0, true, false, [245; 3]);
        y += 40;
        for name in names.iter() {
            panel.text(
                panel.s(left),
                panel.s(y as f32),
                name.trim_start_matches(['#', '@', '%']),
                16.0,
                false,
                false,
                [140, 178, 182],
            );
            match values[name].clone() {
                Value::Choice(_) => unreachable!("ticks are tested with a real recording"),
                Value::Pick { pick } => {
                    panel.list(left, y as f32 + 18.0, name, 14, pick);
                    y += 148 + 2 * 93;
                }
                Value::Grid { x, y: up } => {
                    panel.grid(panel.s(left + 187.0), panel.s(y as f32 + 118.0), x, up, true);
                    y += 250;
                }
                Value::Color { game, web, .. } => {
                    panel.picker(panel.s(left), panel.s(y as f32 + 16.0), game, web);
                    y += 260;
                }
                Value::Number(v) => {
                    panel.slider(left + 22.0, panel.s(y as f32 + 29.0), v);
                    y += 70;
                }
            }
        }
        y += 16;
    }
    let (x0, y0) = (c.s(left - 40.0) as u32, c.s(TOP as f32) as u32);
    let part = image::imageops::crop_imm(&panel.img, x0, y0, w - x0, c.s(BOTTOM as f32) as u32 - y0).to_image();
    image::imageops::replace(&mut c.img, &part, x0 as i64, y0 as i64);
    let mut img = c.img;
    if jpeg {
        let mut bytes = std::io::Cursor::new(Vec::new());
        img.write_with_encoder(image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 85)).unwrap();
        img = image::load_from_memory(bytes.get_ref()).unwrap().into_rgb8();
    }
    (img, (y + scroll - BOTTOM + 20).max(0))
}
