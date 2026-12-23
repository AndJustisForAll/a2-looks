//! Lists of little pictures to pick from, like hairstyles: always 5 to a row, with a bright
//! outline around the one that's picked. Sizes are for a picture 1080 high.
//!
//! A long list scrolls, so where the outline is on screen says nothing about its number. The
//! rows are recognized from one frame to the next instead, and counted from the list's top.

use image::RgbImage;

use crate::cv;

pub const ACROSS: usize = 5;
/// The panel is a fixed distance from the right edge of the screen.
pub const PANEL: i32 = 429;
const PITCH: f32 = 80.5;
const WIDTH: i32 = 74;
/// Where the scrolling part starts.
pub const TOP: i32 = 143;
pub const BOTTOM: i32 = 916;
/// A picked option is shown at this share of its brightness.
const DIMMED: f32 = 0.697;

/// What an option looks like, small enough to compare: 8x8 spots, in three colors.
pub type Sketch = Vec<u8>;

#[derive(Clone, Debug)]
pub struct ListRow {
    /// None when it's cut off by the edge of the list, or for a place without an option.
    pub options: [Option<Sketch>; ACROSS],
}

#[derive(Clone, Debug)]
pub struct Picked {
    /// Counted from the first row on screen.
    pub row: usize,
    pub column: usize,
    /// None when it's cut off.
    pub sketch: Option<Sketch>,
    pub picture: Option<RgbImage>,
    /// How much of the mouse pointer's blue sparkle is on it.
    pub sparkle: u32,
}

impl Picked {
    /// Whether it's the first option of most lists on Style: a gray cross, which means none.
    pub fn is_none(&self) -> bool {
        self.picture.as_ref().is_some_and(is_cross)
    }
}

/// Two bright lines from corner to corner, and nothing between them.
fn is_cross(img: &RgbImage) -> bool {
    let (w, h) = (img.width() as i32, img.height() as i32);
    if w < 40 || h < 40 {
        return false;
    }
    let most = |xs: std::ops::Range<i32>, y: i32| xs.map(|x| light(img.get_pixel(x as u32, y as u32))).max().unwrap_or(0);
    // Down each line, next to where it should be. The mouse pointer can be on a part of it.
    let on = |down: bool| {
        let mut row: Vec<u32> = (0..30)
            .map(|i| {
                let t = 0.08 + 0.84 * i as f32 / 29.0;
                let x = (if down { t } else { 1.0 - t } * (w - 1) as f32).round() as i32;
                most((x - 1).max(0)..(x + 2).min(w), (t * (h - 1) as f32).round() as i32)
            })
            .collect();
        row.sort_unstable();
        row[3]
    };
    let mut between = [(3..12, h / 2), (w - 12..w - 3, h / 2), (w / 2 - 5..w / 2 + 5, 5), (w / 2 - 5..w / 2 + 5, h - 6)]
        .map(|(xs, y)| most(xs, y));
    between.sort_unstable();
    on(true).min(on(false)) > between[2] + 25
}

/// The lists that decide whether a setting on Style does anything, by their names as keys: without
/// an eyeliner, its color doesn't matter. The list was made by hand. Tattoos can only be changed on the
/// face, so the lists of the other body parts have no settings.
pub fn lists_for(label: &str) -> &'static [&'static str] {
    // What a name starts with. The first that fits counts.
    const ALL: [(&str, &[&str]); 21] = [
        ("eyeshadowdetail", &["eyeshadowdetailshape"]),
        ("eyeshadow", &["eyeshadowshape"]),
        ("eyeliner", &["eyelinershape"]),
        ("lipdetail", &["lipdetailshape"]),
        ("lip", &["lipshape"]),
        ("contour", &["contourshape"]),
        ("highlighter", &["highlightershape"]),
        ("blush", &["blushshape"]),
        ("mole", &["moleshape"]),
        ("freckle", &["freckleshape"]),
        ("base", &["warpaintdesign"]),
        ("accent", &["warpaintdesign"]),
        ("scar", &["scartype"]),
        ("rotatescar", &["scartype"]),
        ("tattoo", &["tattoodesign"]),
        ("rotatetattoo", &["tattoodesign"]),
        ("flip", &["tattoodesign"]),
        ("copysymmetrically", &["tattoodesign"]),
        ("defaultintensity", &["stubbletype"]),
        // It colors both, so it matters as long as there's one of them.
        ("facialhaircolor", &["stubbletype", "facialhairtype"]),
        ("facialhairintensity", &["facialhairtype"]),
    ];
    let lists = ALL.iter().find(|(start, _)| label.starts_with(start)).map_or(&[][..], |l| l.1);
    if ALL.iter().any(|l| l.1.contains(&label)) { &[] } else { lists }
}

#[derive(Clone, Debug)]
pub struct List {
    pub rows: Vec<ListRow>,
    pub picked: Option<Picked>,
    /// The first row on screen is the list's first.
    pub at_top: bool,
    /// Top of its first row.
    pub y: i32,
    /// Bottom of its last row.
    pub end: i32,
}

impl List {
    /// Not while its pictures are all the same: then the game is still loading them.
    pub fn loaded(&self) -> bool {
        let mut looks = self.rows.iter().flat_map(|r| r.options.iter().flatten());
        let Some(first) = looks.next() else { return true };
        looks.clone().count() < 3 || looks.any(|l| difference(first, l) >= 3.0)
    }
}

fn light(p: &image::Rgb<u8>) -> u32 {
    (p.0[0] as u32 * 3 + p.0[1] as u32 * 6 + p.0[2] as u32) / 10
}

fn left_of(img: &RgbImage, column: usize) -> i32 {
    img.width() as i32 - PANEL + (column as f32 * PITCH).round() as i32
}

/// How much of a row of pixels in one column isn't black.
fn filled(img: &RgbImage, column: usize, y: i32) -> f32 {
    let x0 = left_of(img, column);
    (x0 + 4..x0 + 70).filter(|&x| light(img.get_pixel(x as u32, y as u32)) > 14).count() as f32 / 66.0
}

/// Whether a row of pixels goes through an option. Its picture can be all black, but there's
/// always a thin gray border on both sides.
fn in_option(img: &RgbImage, column: usize, y: i32) -> bool {
    let x0 = left_of(img, column);
    let most = |from: i32, to: i32| (from..to).map(|x| light(img.get_pixel(x as u32, y as u32))).max().unwrap_or(0);
    filled(img, column, y) > 0.25
        || most(x0 - 1, x0 + 4) > most(x0 - 6, x0 - 2) + 10 && most(x0 + 70, x0 + 76) > most(x0 + 77, x0 + 79) + 10
}

/// How much of a stretch from `y0` to `y1` has the outline's color somewhere in `xs`.
pub(crate) fn lit(img: &RgbImage, xs: std::ops::Range<i32>, y0: i32, y1: i32) -> f32 {
    let bright = |y: &i32| {
        xs.clone().any(|x| {
            let [r, g, b] = img.get_pixel(x.clamp(0, img.width() as i32 - 1) as u32, *y as u32).0.map(|c| c as i32);
            g > 110 && b > 110 && g - r > 18 && (b - g).abs() < 30
        })
    };
    (y0..y1).filter(bright).count() as f32 / (y1 - y0).max(1) as f32
}

fn outlined(img: &RgbImage, x0: i32, width: i32, y0: i32, y1: i32) -> bool {
    lit(img, x0 - 1..x0 + 4, y0 + 6, y1 - 6) > 0.8 && lit(img, x0 + width - 4..x0 + width + 2, y0 + 6, y1 - 6) > 0.8
}

fn sketch(img: &RgbImage, x0: i32, y0: i32, y1: i32) -> Option<Sketch> {
    let part = cv::crop(img, x0 + 5, y0 + 5, x0 + WIDTH - 5, y1 - 5)?;
    Some(cv::resize(&part, 8, 8).into_raw())
}

fn brightened(img: &RgbImage) -> RgbImage {
    let mut out = img.clone();
    out.pixels_mut().for_each(|p| p.0 = p.0.map(|c| (c as f32 / DIMMED).min(255.0) as u8));
    out
}

/// All the lists on screen, from the top down. `under` is where the scrolling part starts when
/// there's a row of icons above it.
pub fn find(img: &RgbImage, under: Option<i32>) -> Vec<List> {
    if (img.width() as i32) < 2 * PANEL || (img.height() as i32) < BOTTOM {
        return Vec::new();
    }
    let (top, from) = under.map_or((TOP, TOP - 4), |y| (y, y));
    let gap = left_of(img, 0) + 77;
    let on = |y: i32| in_option(img, 0, y) && (gap..gap + 2).all(|x| light(img.get_pixel(x as u32, y as u32)) < 22);
    // Stretches of the first column that aren't black: (top, bottom).
    let mut runs: Vec<(i32, i32)> = Vec::new();
    for y in (from..BOTTOM).filter(|&y| on(y)) {
        match runs.last_mut() {
            Some(r) if y - r.1 <= 1 => r.1 = y + 1,
            _ => runs.push((y, y + 1)),
        }
    }
    let whole = |r: &(i32, i32)| (70..=78).contains(&(r.1 - r.0)) || (83..=91).contains(&(r.1 - r.0));
    let mut out: Vec<List> = Vec::new();
    let mut i = 0;
    while i < runs.len() {
        if !whole(&runs[i]) {
            i += 1;
            continue;
        }
        // Rows of one list are 6 px apart. The ones at the edges can be cut off.
        let next_to = |a: &(i32, i32), b: &(i32, i32)| (4..=8).contains(&(b.0 - a.1));
        let mut last = i;
        while last + 1 < runs.len() && next_to(&runs[last], &runs[last + 1]) && {
            let r = &runs[last + 1];
            whole(r) || r.1 >= BOTTOM - 2
        } {
            last += 1;
        }
        let cut = i > 0 && next_to(&runs[i - 1], &runs[i]) && runs[i - 1].0 <= top + 1 && !whole(&runs[i - 1]);
        let first = if cut { i - 1 } else { i };
        let rows_at = &runs[first..=last];

        let mut rows = Vec::new();
        let mut picked = None;
        for (n, r) in rows_at.iter().enumerate() {
            let full = whole(r);
            let mut options: [Option<Sketch>; ACROSS] = Default::default();
            for (column, option) in options.iter_mut().enumerate() {
                let x0 = left_of(img, column);
                let there = (r.0..r.1).filter(|&y| in_option(img, column, y)).count() as i32 * 10 > (r.1 - r.0) * 8;
                if !there {
                    continue;
                }
                let look = if full { sketch(img, x0, r.0, r.1) } else { None };
                if r.1 - r.0 >= 35 && outlined(img, x0, WIDTH, r.0, r.1) {
                    let part = cv::crop(img, x0 + 2, r.0 + 2, x0 + WIDTH - 2, r.1 - 2).filter(|_| full);
                    let blue = |p: &&image::Rgb<u8>| p.0[2] as i32 - p.0[0] as i32 > 50 && p.0[2] > 90;
                    picked = Some(Picked {
                        row: n,
                        column,
                        sketch: look,
                        sparkle: part.as_ref().map_or(u32::MAX, |p| p.pixels().filter(blue).count() as u32),
                        picture: part.map(|p| brightened(&p)),
                    });
                } else {
                    // Dimmed ones aren't kept, as they'd look different from frame to frame.
                    *option = look;
                }
            }
            rows.push(ListRow { options });
        }
        // Above a list's first row there's more room than between two rows.
        let at_top = !cut && rows_at[0].0 >= top + 9 && (rows_at[0].0 - 9..rows_at[0].0 - 1).all(|y| !on(y));
        out.push(List { rows, picked, at_top, y: rows_at[0].0, end: runs[last].1 });
        i = last + 1;
    }
    out
}

/// How different two options look, 0 to 255.
pub fn difference(a: &Sketch, b: &Sketch) -> f32 {
    a.iter().zip(b).map(|(a, b)| a.abs_diff(*b) as f32).sum::<f32>() / a.len().max(1) as f32
}

/// The rows of one list seen so far, from its first one on.
#[derive(Clone, Default, Debug)]
pub struct Known {
    rows: Vec<ListRow>,
}

impl Known {
    /// How many rows down the list is scrolled, when enough of it is recognized.
    pub fn place(&self, list: &List) -> Option<usize> {
        if list.at_top {
            return Some(0);
        }
        // For each possible place, how much the options there differ from the known ones.
        let mut fits: Vec<(f32, usize)> = Vec::new();
        for start in 0..self.rows.len() {
            let mut all = Vec::new();
            for (seen, known) in list.rows.iter().zip(&self.rows[start..]) {
                for (a, b) in seen.options.iter().zip(&known.options) {
                    if let (Some(a), Some(b)) = (a, b) {
                        all.push(difference(a, b));
                    }
                }
            }
            if all.len() >= 6 {
                // The worst ones may be under the mouse pointer.
                all.sort_unstable_by(f32::total_cmp);
                all.truncate(all.len() - all.len() / 5);
                fits.push((all.iter().sum::<f32>() / all.len() as f32, start));
            }
        }
        fits.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let best = fits.first()?;
        let clear = fits.get(1).is_none_or(|second| second.0 > best.0 * 1.8 + 1.0);
        (best.0 < 6.0 && clear).then_some(best.1)
    }

    /// Adds what's new on a page that's `start` rows down.
    pub fn learn(&mut self, list: &List, start: usize) {
        if !list.loaded() {
            return;
        }
        for (i, row) in list.rows.iter().enumerate() {
            let at = start + i;
            if at > self.rows.len() {
                return;
            }
            if at == self.rows.len() {
                self.rows.push(ListRow { options: Default::default() });
            }
            for (known, seen) in self.rows[at].options.iter_mut().zip(&row.options) {
                if known.is_none() {
                    known.clone_from(seen);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rows `from..to` of a made-up list, every option its own shade.
    fn page(from: usize, to: usize, at_top: bool) -> List {
        let shade = |row: usize, column: usize| ((((row * 5 + column + 1).pow(3) * 31) >> 3) % 251) as u8;
        let row = |r| ListRow { options: std::array::from_fn(|c| Some(vec![shade(r, c); 192])) };
        List { rows: (from..to).map(row).collect(), picked: None, at_top, y: 0, end: 0 }
    }

    #[test]
    fn a_scrolled_list_is_counted_from_its_top() {
        let mut known = Known::default();
        assert_eq!(known.place(&page(4, 12, false)), None);
        for from in [0, 3, 9, 14] {
            let list = page(from, from + 9, from == 0);
            assert_eq!(known.place(&list), Some(from));
            known.learn(&list, from);
        }
        assert_eq!(known.place(&page(30, 39, false)), None, "nothing in common");
        // An option that's dimmed or under the mouse pointer doesn't matter.
        let mut list = page(6, 15, false);
        list.rows[2].options[1] = None;
        list.rows[3].options[3] = Some(vec![255; 192]);
        assert_eq!(known.place(&list), Some(6));
    }

    #[test]
    fn a_cross_means_none() {
        let picture = |line: u8, other: Option<u8>| {
            RgbImage::from_fn(70, 83, |x, y| {
                let (x, y) = (x as f32 / 69.0, y as f32 / 82.0);
                let on = (x - y).abs() < 0.015 || (x + y - 1.0).abs() < 0.015;
                let v = if on { line } else { other.filter(|_| (x - 0.5).abs() < 0.3).unwrap_or(50) };
                image::Rgb([v; 3])
            })
        };
        assert!(is_cross(&picture(130, None)));
        assert!(!is_cross(&picture(50, None)) && !is_cross(&picture(170, Some(170))) && !is_cross(&picture(50, Some(170))));
        // The mouse pointer on one end of it.
        let mut covered = picture(130, None);
        (0..8).for_each(|i| (0..8).for_each(|j| covered.put_pixel(i, j, image::Rgb([40, 60, 200]))));
        assert!(is_cross(&covered));
    }

    #[test]
    fn a_setting_goes_with_its_own_list() {
        assert_eq!(lists_for("eyeshadowdetailgloss"), ["eyeshadowdetailshape"]);
        assert_eq!(lists_for("eyeshadowgloss"), ["eyeshadowshape"]);
        assert_eq!(lists_for("basemetallic"), ["warpaintdesign"]);
        assert_eq!(lists_for("defaultintensity"), ["stubbletype"]);
        assert_eq!(lists_for("facialhaircolor"), ["stubbletype", "facialhairtype"]);
        for list in ["lipshape", "lipdetailshape", "tattoodesign", "scartype", "rightarmtattoodesign", "eyelashangle"] {
            assert!(lists_for(list).is_empty(), "{list}");
        }
    }

    #[test]
    fn a_list_of_look_alikes_is_not_guessed() {
        let same = || ListRow { options: std::array::from_fn(|_| Some(vec![90; 192])) };
        let list = |n: usize, at_top| List { rows: (0..n).map(|_| same()).collect(), picked: None, at_top, y: 0, end: 0 };
        let mut known = Known::default();
        known.learn(&list(9, true), 0);
        assert_eq!(known.place(&list(4, false)), None);
    }
}
