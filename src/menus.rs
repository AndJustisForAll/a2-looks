//! The two menus beside a tab's settings: a column of icons left of the panel, and on some
//! pages a row of smaller icons on top of it. Sizes are for a picture 1080 high.
//!
//! Their names only show while the mouse is on them.

use image::RgbImage;

use crate::cv::{self, Gray, median, percentile};
use crate::lists::{PANEL, lit};

/// The column of icons, measured from the right edge of the screen.
const COLUMN: i32 = 526;
const TILE: i32 = 64;
const FIRST: i32 = 154;
const STEP: i32 = 65;
/// How wide the panel is.
pub const SPAN: i32 = 396;
/// The bright line under the open small icon. The settings scroll below it.
const STREAK: i32 = 203;

/// A name in a little box, and where the mouse is.
#[derive(Clone, Debug)]
pub struct Tip {
    pub mouse: (i32, i32),
    pub name: String,
}

#[derive(Clone, Debug)]
pub struct Menu {
    pub open: Option<usize>,
    /// What each icon looks like, from the top down or left to right.
    pub icons: Vec<RgbImage>,
    /// The name that shows because the mouse is on this icon.
    pub tip: Option<(usize, String)>,
}

/// The column of icons.
pub fn column(img: &RgbImage, gray: &Gray, tips: &[Tip]) -> Option<Menu> {
    let (w, h) = (gray.w as i32, gray.h as i32);
    let x = w - COLUMN;
    if x < 20 || h < 916 {
        return None;
    }
    let beside = median(&gray.values(x - 9, 160, x - 4, 900));
    let top = |n: usize| FIRST + n as i32 * STEP;
    let there = |&n: &usize| median(&gray.values(x + 6, top(n) + 3, x + 58, top(n) + 8)) - beside > 8.0;
    let n = (0..11).take_while(there).count();
    if n < 2 {
        return None;
    }
    // A name can cover its right side, but never the left.
    let left = |&n: &usize| lit(img, x - 1..x + 4, top(n) + 6, top(n) + TILE - 6) > 0.8;
    Some(Menu {
        open: (0..n).find(left),
        icons: (0..n).filter_map(|n| cv::crop(img, x + 4, top(n) + 4, x + TILE - 4, top(n) + TILE - 4)).collect(),
        tip: tips.iter().find_map(|t| {
            let i = (t.mouse.1 - FIRST).div_euclid(STEP);
            let on = (x..x + TILE).contains(&t.mouse.0) && (0..n as i32).contains(&i);
            on.then(|| (i as usize, t.name.clone()))
        }),
    })
}

/// The row of smaller icons. They share the panel's width evenly.
pub fn row(img: &RgbImage, gray: &Gray, tips: &[Tip]) -> Option<Menu> {
    let (w, h) = (gray.w as i32, gray.h as i32);
    let left = w - PANEL;
    if left < 20 || h < 916 {
        return None;
    }
    // Mostly black, unlike a list of pictures.
    let strip = gray.values(left, 152, left + SPAN, 198);
    if percentile(&strip, 60.0) > 14.0 {
        return None;
    }
    let bright = |x: f32, by: i32| percentile(&gray.values(x as i32 - by, 156, x as i32 + by, 197), 95.0);
    let middle = |n: usize, i: usize| left as f32 + SPAN as f32 / n as f32 * (i as f32 + 0.5);
    let fits = |&n: &usize| {
        let between = |i: usize| bright(left as f32 + SPAN as f32 / n as f32 * i as f32, 5);
        (0..n).all(|i| bright(middle(n, i), 18) > 55.0) && (1..n).all(|i| between(i) < 55.0)
    };
    let n = (2..=7).rev().find(fits)?;
    // Only looks up from the line: right below it may be something just as bright.
    let line = |i: usize| {
        let x = middle(n, i) as i32;
        let level = |y: i32| median(&gray.values(x - 22, y, x + 22, y + 1));
        (STREAK - 3..=STREAK + 1).map(|y| level(y) - level(y - 5)).fold(0.0, f32::max)
    };
    let open = (0..n).max_by(|&a, &b| line(a).total_cmp(&line(b))).filter(|&i| line(i) > 60.0)?;
    let icon = |i: usize| {
        let x = middle(n, i) as i32;
        cv::crop(img, x - 24, 150, x + 24, 198)
    };
    Some(Menu {
        open: Some(open),
        icons: (0..n).filter_map(icon).collect(),
        tip: tips.iter().find_map(|t| {
            let i = ((t.mouse.0 - left) * n as i32).div_euclid(SPAN);
            let on = (0..n as i32).contains(&i) && (146..STREAK).contains(&t.mouse.1);
            // Against the edge of the screen it may have been moved away from the mouse.
            let near = on && (t.mouse.0 as f32 - middle(n, i as usize)).abs() < 45.0;
            near.then(|| (i as usize, t.name.clone()))
        }),
    })
}

/// Where the settings start to scroll.
pub fn scroll_top(row: Option<&Menu>) -> Option<i32> {
    row.map(|_| STREAK + 2)
}

/// The boxes with a name, as (left, top, width). They're always the same blue-gray and 41 high,
/// with a thin border. The mouse pointer sparkles over the bottom left corner.
pub fn name_boxes(img: &RgbImage) -> Vec<(i32, i32, i32)> {
    let (w, h) = (img.width() as i32, img.height() as i32);
    let mut out: Vec<(i32, i32, i32)> = Vec::new();
    if w < 2 * COLUMN || h < 916 {
        return out;
    }
    let fill = |x: i32, y: i32| {
        let [r, g, b] = img.get_pixel(x as u32, y as u32).0.map(|c| c as i32);
        (r - 30).abs() <= 7 && (g - 36).abs() <= 7 && (b - 42).abs() <= 7 && (8..=17).contains(&(b - r))
    };
    let share = |xs: std::ops::Range<i32>, ys: std::ops::Range<i32>| {
        let all = xs.len() * ys.len();
        ys.flat_map(|y| xs.clone().map(move |x| (x, y))).filter(|&(x, y)| fill(x, y)).count() as f32 / all as f32
    };
    for y in 105..890 {
        for x in w - COLUMN - 4..w - 60 {
            let corner = fill(x, y) && !fill(x + 4, y - 1) && !fill(x - 1, y + 8);
            if corner
                && share(x..x + 9, y + 1..y + 17) > 0.92
                && share(x..x + 40, y + 1..y + 6) > 0.92
                && share(x - 1..x, y + 1..y + 17) < 0.1
                && share(x..x + 36, y - 1..y) < 0.1
                && !out.iter().any(|o| (o.0 - x).abs() < 6 && (o.1 - y).abs() < 6)
            {
                let end = (x + 40..w - 1).find(|&x| share(x..x + 1, y + 2..y + 6) < 0.5).unwrap_or(w - 1);
                out.push((x, y, end - x));
            }
        }
    }
    out
}
