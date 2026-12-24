//! Reads the slider rows and 2D grids out of one picture of AION 2's customization screen.
//!
//! Rows are found by their drawing (bar, handle, grid), then the text beside them is OCR'd.
//! Each slider is therefore read twice: the printed number, and where the handle sits on its
//! bar. When the two disagree the row is marked for checking instead of trusted.

use std::sync::LazyLock;

use anyhow::Result;
use image::RgbImage;
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::cv::{self, Gray, median, percentile};
use crate::lists::{self, List, PANEL, Picked};
use crate::menus::{self, Menu, Tip};
use crate::ocr::{Ocr, Text};
use crate::scroll::Panel;

/// Every picture is scaled to this height, so the sizes below are fixed.
const WORK_H: u32 = 1080;
/// How far the printed number may be from the bar before it's flagged.
const TOLERANCE: f32 = 2.0;
/// How wide a slider's number can get. The end of it can touch the arrow, which then reads
/// as a 1, so there's a narrower second try.
const SPOT: i32 = 42;
const NARROW_SPOT: i32 = 35;
/// Where the names in the left-hand panel start.
const LEFT_PANEL: i32 = 63;
/// Preview controls and a color swatch, not sliders.
const SKIP: [&str; 2] = ["lighting", "skincolor"];
const TABS: [(&str, &str); 5] =
    [("preset", "Preset"), ("face", "Face"), ("hair", "Hair"), ("style", "Style"), ("bodyshape", "Body Shape")];

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Value {
    Number(i32),
    /// -100 to 100 from the centre, right and up are positive.
    Grid {
        x: i32,
        y: i32,
    },
    /// The game's own code, and the same color as the web writes it.
    Color {
        game: Rgb,
        web: Rgb,
        /// The numbers under the codes. Files from before they were read don't have them.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hsb: Option<Hsb>,
    },
    /// Which option of a list of pictures is picked, from 1. 0 when it couldn't be counted.
    Pick {
        pick: u32,
    },
    /// The name of the choice that's ticked.
    Choice(String),
}

/// Hue 0 to 360, saturation and brightness 0 to 100, of the game's own code.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Hsb {
    pub h: u16,
    pub s: u16,
    pub b: u16,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(into = "String", try_from = "String")]
pub struct Rgb(pub [u8; 3]);

impl std::fmt::Display for Rgb {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let [r, g, b] = self.0;
        write!(f, "#{r:02X}{g:02X}{b:02X}")
    }
}

impl From<Rgb> for String {
    fn from(c: Rgb) -> Self {
        c.to_string()
    }
}

impl TryFrom<String> for Rgb {
    type Error = String;
    fn try_from(s: String) -> Result<Self, String> {
        color_code(&s).ok_or_else(|| format!("{s} isn't a color code"))
    }
}

impl Rgb {
    /// The game's code holds plain amounts of light; the web's is curved for screens.
    pub fn to_web(self) -> Rgb {
        Rgb(self.0.map(|c| {
            let c = c as f32 / 255.0;
            let c = if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
            (c * 255.0).round() as u8
        }))
    }

    fn to_game(self) -> Rgb {
        Rgb(self.0.map(|c| {
            let c = c as f32 / 255.0;
            let c = if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
            (c * 255.0).round() as u8
        }))
    }

    pub fn hsb(self) -> Hsb {
        let [r, g, b] = self.0.map(|c| c as f32);
        let (most, least) = (r.max(g).max(b), r.min(g).min(b));
        let span = most - least;
        let h = match most {
            _ if span == 0.0 => 0.0,
            m if m == r => ((g - b) / span).rem_euclid(6.0),
            m if m == g => (b - r) / span + 2.0,
            _ => (r - g) / span + 4.0,
        };
        let s = if most == 0.0 { 0.0 } else { span / most };
        Hsb { h: (h * 60.0).round() as u16, s: (s * 100.0).round() as u16, b: (most / 2.55).round() as u16 }
    }

    /// Whether these numbers can belong to this code. The code has whole steps only, so in a dark
    /// color it leaves a lot of room for the hue and the saturation.
    fn fits(self, n: Hsb) -> bool {
        let (most, least) = (*self.0.iter().max().unwrap_or(&0) as f32, *self.0.iter().min().unwrap_or(&0) as f32);
        let own = self.hsb();
        let turn = (n.h as f32 - own.h as f32).abs();
        let turn = turn.min(360.0 - turn);
        n.b.abs_diff(own.b) <= 1
            && (most < 1.0 || (n.s as f32 - own.s as f32).abs() <= 1.0 + 100.0 / most)
            && (most - least < 1.0 || turn <= 1.0 + 60.0 / (most - least))
    }

    fn near(self, other: Rgb) -> bool {
        self.0.iter().zip(other.0).all(|(a, b)| a.abs_diff(b) <= 1)
    }
}

/// '#1F0400', also with the letters that OCR mixes up with digits.
fn color_code(text: &str) -> Option<Rgb> {
    let mut code: Vec<char> = text.chars().filter(|c| c.is_alphanumeric()).collect();
    if code.len() == 7 {
        code.remove(0); // the # read as something else
    }
    let digit = |c: &char| {
        let c = match c.to_ascii_uppercase() {
            'O' | 'Q' => '0',
            'I' | 'L' => '1',
            'Z' => '2',
            'S' => '5',
            'G' => '6',
            c => c,
        };
        c.to_digit(16)
    };
    let v: Vec<u8> = code.iter().map(digit).collect::<Option<Vec<_>>>()?.iter().map(|&d| d as u8).collect();
    let [a, b, c, d, e, f] = v[..] else { return None };
    Some(Rgb([a * 16 + b, c * 16 + d, e * 16 + f]))
}

impl std::fmt::Display for Value {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Value::Number(n) => write!(f, "{n}"),
            Value::Grid { x, y } => write!(f, "x {x}, y {y}"),
            Value::Color { game, web, hsb: None } => write!(f, "{game} (web {web})"),
            Value::Color { game, web, hsb: Some(n) } => write!(f, "{game} (web {web}, H {} S {} B {})", n.h, n.s, n.b),
            Value::Choice(name) => write!(f, "{name}"),
            Value::Pick { pick: 0 } => write!(f, "option not counted"),
            Value::Pick { pick } => {
                let across = lists::ACROSS as u32;
                write!(f, "option {pick} (row {}, column {})", (pick - 1) / across + 1, (pick - 1) % across + 1)
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    /// Skin gloss and the like.
    Left,
    Right,
}

#[derive(Clone, Debug)]
pub struct Row {
    pub label: String,
    pub section: Option<String>,
    pub side: Side,
    pub value: Value,
    /// Why a person should look at it.
    pub check: Option<String>,
    pub y: i32,
    /// For a list of pictures, what the picked one looks like.
    pub picked: Option<Picked>,
    /// For a choice with ticks, everything there is to choose from.
    pub options: Vec<String>,
    /// The edge of the list may hide a part of its name.
    pub cut_off: bool,
    pub(crate) text: Text,
    /// From the start of its name to the end of its number.
    span: (i32, i32),
}

impl Row {
    /// Whether its name could be read without doubt.
    pub fn is_clear(&self) -> bool {
        self.text.score >= 0.95
    }

    /// What's picked in a list. Only the session knows how far that list is scrolled.
    pub fn of_list(label: &str, section: Option<String>, pick: u32, y: i32, picked: Picked) -> Self {
        Self {
            label: label.into(),
            section,
            side: Side::Right,
            value: Value::Pick { pick },
            check: None,
            y,
            picked: Some(picked),
            options: Vec::new(),
            cut_off: false,
            text: Text { text: label.into(), score: 1.0, x0: 0.0, y0: 0.0, x1: 0.0, y1: 0.0 },
            span: (0, 0),
        }
    }
}

/// A list of pictures, with the name above it when that's on screen.
#[derive(Clone, Debug)]
pub struct NamedList {
    pub list: List,
    pub label: Option<String>,
    pub section: Option<String>,
}

#[cfg(test)]
impl Row {
    /// A right-hand slider, for testing what's done with rows.
    pub fn made_up(section: Option<&str>, label: &str, value: Value, check: Option<&str>) -> Self {
        let text = Text { text: label.into(), score: 1.0, x0: 0.0, y0: 0.0, x1: 0.0, y1: 0.0 };
        Self {
            label: label.into(),
            section: section.map(Into::into),
            side: Side::Right,
            value,
            check: check.map(Into::into),
            y: 0,
            picked: None,
            options: Vec::new(),
            cut_off: false,
            text,
            span: (0, 0),
        }
    }
}

/// A name or a heading.
#[derive(Clone, Debug)]
pub struct Mark {
    pub name: String,
    /// Its bottom, as the top may be cut off.
    pub y: i32,
    pub heading: bool,
    pub score: f32,
}

#[derive(Clone, Default, Debug)]
pub struct Page {
    pub rows: Vec<Row>,
    pub tab: Option<String>,
    /// Whether this is the customization screen at all: other text can look like sliders.
    pub customizing: bool,
    pub lists: Vec<NamedList>,
    /// The panel holds one list without a name, and nothing else.
    pub only_list: bool,
    /// The icons beside the panel.
    pub column: Option<Menu>,
    /// The smaller icons on top of it.
    pub row: Option<Menu>,
    /// The setting names that are fully in view in the right-hand panel, also without a value,
    /// and where they are.
    pub names: Vec<(String, i32)>,
    /// All the names and headings in the right-hand panel.
    pub marks: Vec<Mark>,
    /// What the right-hand panel shows, to tell how it's scrolled.
    pub panel: Panel,
    /// The character, between the two panels.
    pub view: Option<RgbImage>,
}

/// 'RibCageSize' -> 'Rib Cage Size': OCR sometimes swallows the spaces.
fn tidy(label: &str) -> String {
    let mut out = String::new();
    let mut before = ' ';
    for c in label.trim().chars() {
        if before.is_ascii_lowercase() && c.is_ascii_uppercase() {
            out.push(' ');
        }
        out.push(c);
        before = c;
    }
    out
}

/// 'Standard Ears', without what the square before it may have been read as.
fn choice_name(text: &str) -> String {
    let text = text.trim_start_matches(|c: char| !c.is_alphanumeric());
    let name = match text.split_once(' ') {
        Some((square, name)) if square.chars().count() == 1 => name,
        _ => text,
    };
    tidy(name)
}

/// 'H 348', from under a color picker that has scrolled away. It's white, like the headings.
fn is_hsb(text: &str) -> bool {
    static RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^\W*[HSB]\W*[0-9]{1,3}\b").expect("the pattern is valid"));
    RE.is_match(text)
}

/// Compares names without spaces or punctuation: OCR drops those most often.
pub fn key(label: &str) -> String {
    label.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

/// A printed number, and whether it had a sign.
fn number(text: &str) -> Option<(i32, bool)> {
    static RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^\W*?([-+\x{2212}]?)\s*([0-9]{1,3})\W*$").expect("the pattern is valid"));
    let m = RE.captures(text)?;
    let n: i32 = m[2].parse().ok()?;
    Some((if matches!(&m[1], "-" | "\u{2212}") { -n } else { n }, !m[1].is_empty()))
}

/// The first item with the highest score.
fn first_max<T>(items: impl IntoIterator<Item = T>, score: impl Fn(&T) -> f32) -> Option<T> {
    items.into_iter().reduce(|a, b| if score(&b) > score(&a) { b } else { a })
}

struct Line {
    x0: i32,
    x1: i32,
    y: i32,
}

/// Thin bright horizontal lines. Transpose the picture for vertical ones.
fn lines(g: &Gray, reach: usize, low: i32, close: usize, length: usize) -> Vec<Line> {
    struct Run {
        y: usize,
        x0: usize,
        x1: usize,
        group: usize,
    }
    fn root(up: &mut [usize], mut i: usize) -> usize {
        while up[i] != i {
            up[i] = up[up[i]];
            i = up[i];
        }
        i
    }
    if g.h <= 2 * reach {
        return Vec::new();
    }
    let (w, h) = (g.w, g.h);
    let mut on = vec![0u8; w * h];
    for y in reach..h - reach {
        let (up, down, here) = (g.row(y - reach), g.row(y + reach), g.row(y));
        for ((o, &c), (&u, &d)) in on[y * w..(y + 1) * w].iter_mut().zip(here).zip(up.iter().zip(down)) {
            *o = (c as i32 - u.max(d) as i32 > low) as u8;
        }
    }
    let mut runs: Vec<Run> = Vec::new();
    let mut up: Vec<usize> = Vec::new();
    let mut thick = vec![0u8; w];
    let mut above = 0..0; // the runs of the row before
    for y in 0..h {
        // Thicken by a pixel so a line that wobbles between two rows stays whole.
        thick.copy_from_slice(&on[y * w..(y + 1) * w]);
        for near in [y.checked_sub(1), (y + 1 < h).then_some(y + 1)].into_iter().flatten() {
            for (t, &o) in thick.iter_mut().zip(&on[near * w..(near + 1) * w]) {
                *t |= o;
            }
        }
        let start = runs.len();
        let mut x = 0;
        let mut spans: Vec<(usize, usize)> = Vec::new();
        while x < w {
            if thick[x] == 0 {
                x += 1;
                continue;
            }
            let from = x;
            while x < w && thick[x] != 0 {
                x += 1;
            }
            match spans.last_mut() {
                Some(last) if from - last.1 < close => last.1 = x, // bridge short gaps
                _ => spans.push((from, x)),
            }
        }
        for (x0, x1) in spans.into_iter().filter(|s| s.1 - s.0 >= length) {
            let id = up.len();
            up.push(id);
            for r in &runs[above.clone()] {
                if r.x0 <= x1 && x0 <= r.x1 {
                    let (a, b) = (root(&mut up, r.group), root(&mut up, id));
                    up[a.max(b)] = a.min(b);
                }
            }
            runs.push(Run { y, x0, x1, group: id });
        }
        above = start..runs.len();
    }
    // Each group of touching runs is one line.
    let mut boxes: std::collections::BTreeMap<usize, (usize, usize, usize, usize)> = Default::default();
    for r in &runs {
        let b = boxes.entry(root(&mut up, r.group)).or_insert((r.x0, r.x1, r.y, r.y));
        *b = (b.0.min(r.x0), b.1.max(r.x1), b.2.min(r.y), b.3.max(r.y));
    }
    boxes
        .into_values()
        .map(|(x0, x1, y0, y1)| (x0, x1, y0, y1 - y0 + 1))
        .filter(|b| b.3 <= 14)
        .map(|(x0, x1, y0, tall)| Line { x0: x0 as i32, x1: x1 as i32, y: (y0 + tall / 2) as i32 })
        .collect()
}

#[derive(Clone, Copy)]
struct Grid {
    cx: i32,
    cy: i32,
    /// Half of its axes' length.
    half: f32,
}

/// The 2D grids, found by their two crossing axes.
fn grids(g: &Gray) -> Vec<Grid> {
    let across = lines(g, 5, 7, 31, 110);
    if across.is_empty() {
        return Vec::new();
    }
    let down = lines(&g.transposed(), 5, 7, 31, 110);
    let mut out: Vec<Grid> = Vec::new();
    for a in &across {
        for d in &down {
            // A long name above the box, or the one below it, can touch the end of the upright axis.
            let half = (a.x1 - a.x0) / 2;
            let end = |v: i32, own: i32| if ((v - own).abs()) <= 60 && (v - a.y).abs() > half { own } else { v };
            let (top, bottom) = (end(d.x0, a.y - half), end(d.x1, a.y + half));
            let (w, h) = (a.x1 - a.x0, bottom - top);
            if !(120..=260).contains(&w) || !(120..=260).contains(&h) || (w - h).abs() >= 26 {
                continue;
            }
            let (x, y) = (d.y, a.y);
            if ((a.x0 + a.x1) as f32 / 2.0 - x as f32).abs() >= 9.0
                || ((top + bottom) as f32 / 2.0 - y as f32).abs() >= 9.0
            {
                continue;
            }
            let inside = g.values(a.x0, top, a.x1, bottom);
            let mid = median(&inside);
            if mid > 70.0 || percentile(&inside, 80.0) > mid + 25.0 {
                continue; // a real grid is a dark, empty box
            }
            if !out.iter().any(|o| (x - o.cx).abs() < 30 && (y - o.cy).abs() < 30) {
                // The marker can hide the end of one arm, so that one mustn't count.
                let arms = [x - a.x0, a.x1 - x, y - top, bottom - y].map(|v| v as f32);
                out.push(Grid { cx: x, cy: y, half: median(&arms) });
            }
        }
    }
    out
}

/// The game's grid marker, a little knot, as it looks at 2160 high.
struct Knot {
    /// (x, y, weight) from its middle, balanced so that plain brightness counts for nothing.
    fine: Vec<(i32, i32, f32)>,
    /// The same at half the size.
    coarse: Vec<(i32, i32, f32)>,
}

/// The knot's middle in its picture is between two pixels across.
const KNOT_X: f32 = 0.5;
const KNOT_SIZE: i32 = 41;
/// How far the marker can go from the middle, at 2160 high. It's a bit more than the box.
const REACH: f32 = 204.0;

static KNOT: LazyLock<Knot> = LazyLock::new(|| {
    let img = image::load_from_memory(include_bytes!("marker.png")).expect("the marker is a good picture").into_luma8();
    let at = |x: i32, y: i32| img.get_pixel(x as u32, y as u32)[0] as f32;
    let balanced = |mut v: Vec<(i32, i32, f32)>| {
        let mean = v.iter().map(|p| p.2).sum::<f32>() / v.len() as f32;
        v.iter_mut().for_each(|p| p.2 -= mean);
        let size = v.iter().map(|p| p.2 * p.2).sum::<f32>().sqrt();
        v.iter_mut().for_each(|p| p.2 /= size);
        v
    };
    let mid = KNOT_SIZE / 2;
    let mut fine = Vec::new();
    let mut coarse = Vec::new();
    for y in -mid..=mid {
        for x in -mid..=mid {
            if (x as f32 - KNOT_X).abs() + y.abs() as f32 <= 17.0 {
                fine.push((x, y, at(mid + x, mid + y)));
            }
            if x.abs() + y.abs() <= 8 {
                let (x2, y2) = (mid + 2 * x, mid + 2 * y);
                coarse.push((x, y, (at(x2, y2) + at(x2 + 1, y2) + at(x2, y2 + 1) + at(x2 + 1, y2 + 1)) / 4.0));
            }
        }
    }
    Knot { fine: balanced(fine), coarse: balanced(coarse) }
});

/// How much the picture around a point looks like the knot: 1 is exactly, 0 not at all.
fn likeness(g: &Gray, knot: &[(i32, i32, f32)], x: i32, y: i32) -> f32 {
    let (mut sum, mut squares, mut like) = (0.0, 0.0, 0.0);
    for &(dx, dy, k) in knot {
        let (px, py) = (x + dx, y + dy);
        if px < 0 || py < 0 || px >= g.w as i32 || py >= g.h as i32 {
            return 0.0;
        }
        let v = g.at(px as usize, py as usize) as f32;
        sum += v;
        squares += v * v;
        like += v * k;
    }
    let n = knot.len() as f32;
    let spread = squares - sum * sum / n;
    if spread < n * 64.0 { 0.0 } else { like / spread.sqrt() }
}

/// The exact middle of a grid's axes, near the middle of its picture.
fn axes(g: &Gray) -> Option<(f32, f32)> {
    let across = |g: &Gray| {
        let mid = g.w as i32 / 2;
        // Most of the way along, only the axis is there.
        let columns: Vec<f32> = (mid - 10..=mid + 10)
            .map(|x| {
                let along: Vec<f32> =
                    (40..160).flat_map(|d| [mid - d, mid + d]).map(|y| g.at(x as usize, y as usize) as f32).collect();
                median(&along)
            })
            .collect();
        let base = median(&columns);
        let top = columns.iter().copied().fold(0.0, f32::max) - base;
        let line = || columns.iter().enumerate().map(|(i, v)| (i as f32, v - base)).filter(|v| v.1 > top * 0.3);
        let sum: f32 = line().map(|v| v.1).sum();
        (top > 6.0).then(|| (mid - 10) as f32 + line().map(|v| v.0 * v.1).sum::<f32>() / sum)
    };
    Some((across(g)?, across(&g.transposed())?))
}

/// Where the grid's marker sits, as x right / y up in -100..100, and why to check it. `img` is
/// the picture in its own size, `scale` what it was shrunk by to find the grid.
fn marker(img: &RgbImage, scale: f32, grid: &Grid) -> Option<(i32, i32, Option<String>)> {
    // Look at it in the size the knot was taken in.
    const HALF: f32 = 125.0;
    let native = |c: i32| ((c as f32 + 0.5) / scale) as i32;
    let (cx, cy, by) = (native(grid.cx), native(grid.cy), (HALF / scale).round() as i32);
    let part = cv::crop(img, cx - by, cy - by, cx + by, cy + by)?;
    if part.width() != part.height() || part.width() != 2 * by as u32 {
        return None; // partly off the screen
    }
    let side = HALF as u32 * 4;
    let fine = cv::resize(&part, side, side);
    let coarse = Gray::from_rgb(&cv::resize(&fine, side / 2, side / 2));
    let fine = Gray::from_rgb(&fine);
    let (mx, my) = axes(&fine)?;

    let best = |g: &Gray, knot: &[(i32, i32, f32)], x: i32, y: i32, by: i32| {
        let spots = (y - by..=y + by).flat_map(|y| (x - by..=x + by).map(move |x| (x, y)));
        first_max(spots.map(|(x, y)| (x, y, likeness(g, knot, x, y))), |s| s.2)
    };
    let (x, y, _) = best(&coarse, &KNOT.coarse, (mx / 2.0) as i32, (my / 2.0) as i32, REACH as i32 / 2 + 3)?;
    let (x, y, like) = best(&fine, &KNOT.fine, 2 * x, 2 * y, 4)?;
    if like < 0.6 {
        return Some((0, 0, Some("its marker wasn't found, so this isn't a real reading".into())));
    }
    // The top of the curve through the best spot and its neighbors.
    let top = |a: f32, c: f32| if a + c < 2.0 * like { (a - c) / (2.0 * (a + c - 2.0 * like)) } else { 0.0 };
    let near = |dx: i32, dy: i32| likeness(&fine, &KNOT.fine, x + dx, y + dy);
    let px = x as f32 + top(near(-1, 0), near(1, 0)) + KNOT_X;
    let py = y as f32 + top(near(0, -1), near(0, 1));
    let percent = |d: f32| (d / REACH * 100.0).round().clamp(-100.0, 100.0) as i32;
    let check = (like < 0.75).then(|| "its marker is hard to make out".to_string());
    Some((percent(px - mx), percent(my - py), check))
}

/// The handle is the only thing on the bar that sticks out above and below it.
fn handle(g: &Gray, x0: i32, x1: i32, y: i32) -> Option<f32> {
    let (a, b) = ((x0 - 12).max(0) as usize, (x1 + 12).min(g.w as i32) as usize);
    let y = y as usize;
    let mut out: Vec<f32> =
        (a..b).map(|x| [5, 6, 7].iter().map(|d| g.at(x, y - d).min(g.at(x, y + d))).sum::<i32>() as f32).collect();
    let mid = median(&out);
    out.iter_mut().for_each(|v| *v = (*v - mid).max(0.0));
    let out: Vec<f32> = (0..out.len()).map(|i| out[i.saturating_sub(3)..(i + 4).min(out.len())].iter().sum()).collect();
    let (i, top) = first_max(out.iter().copied().enumerate(), |v| v.1)?;
    if top < 60.0 {
        return None;
    }
    let lo = i.saturating_sub(7);
    let near = &out[lo..(i + 8).min(out.len())];
    let middle = near.iter().enumerate().map(|(i, v)| i as f32 * v).sum::<f32>() / near.iter().sum::<f32>();
    Some((a + lo) as f32 + middle)
}

/// Ends of the bar the handle is on. The arrows past each end are a clear gap away.
fn extent(g: &Gray, hx: i32, y: i32) -> (i32, i32) {
    let w = g.w as i32;
    let row = |r: i32, x: i32| g.at(x as usize, (y - 9 + r) as usize);
    let on = |x: i32| {
        (hx - 11..hx + 12).contains(&x) || (7..12).map(|r| row(r, x)).max().unwrap_or(0) - row(0, x).max(row(18, x)) > 6
    };
    let end = |step: i32| {
        let (mut x, mut last) = (hx, hx);
        while 0 < x && x < w - 1 && (x - last).abs() < 5 {
            x += step;
            if on(x) {
                last = x;
            }
        }
        last
    };
    let (mut a, mut b) = (end(-1), end(1));
    // An arrow is taller than the bar; at 0 or 100 the handle bridges the gap to it.
    let arrow = |from: i32, to: i32| {
        let mut beyond: Vec<i32> =
            (from.max(0)..to.min(w)).map(|x| row(5, x).min(row(13, x)) - row(0, x).max(row(18, x))).collect();
        beyond.sort_unstable_by(|p, q| q.cmp(p));
        beyond.truncate(3);
        beyond.last().is_some_and(|&v| v > 12)
    };
    if 11 < hx - a && hx - a < 40 && arrow(a, hx - 10) {
        a = hx;
    }
    if 11 < b - hx && b - hx < 40 && arrow(hx + 11, b + 1) {
        b = hx;
    }
    // The forced-on stretch around the handle isn't bar when the handle is at an end.
    if hx - a <= 11 {
        a = hx;
    }
    if b - hx <= 11 {
        b = hx;
    }
    (a, b)
}

#[derive(Clone, Copy)]
struct Bar {
    x0: i32,
    x1: i32,
    y: i32,
    handle: f32,
}

/// Every line that could be a slider, from the top down.
fn bars(g: &Gray, grids: &[Grid]) -> Vec<Bar> {
    let mut out = Vec::new();
    for l in lines(g, 7, 6, 27, 80) {
        if !(80..=520).contains(&(l.x1 - l.x0)) || l.y < 12 || l.y > g.h as i32 - 12 {
            continue;
        }
        let in_grid = |o: &Grid| {
            ((l.y - o.cy).abs() as f32) < o.half + 12.0
                && (l.x0 as f32) < o.cx as f32 + o.half
                && l.x1 as f32 > o.cx as f32 - o.half
        };
        if grids.iter().any(in_grid) {
            continue;
        }
        let Some(handle) = handle(g, l.x0, l.x1, l.y) else { continue };
        let (x0, x1) = extent(g, handle as i32, l.y);
        if (80..=420).contains(&(x1 - x0)) {
            out.push(Bar { x0, x1, y: l.y, handle });
        }
    }
    out.sort_by_key(|b| b.y);
    out
}

/// Where the marker sits in every 2D grid of a picture, without reading any names.
pub fn grid_values(img: &RgbImage) -> Vec<Value> {
    let w = (img.width() * WORK_H).div_ceil(img.height().max(1)).max(1);
    let gray = Gray::from_rgb(&cv::resize(img, w, WORK_H));
    grids(&gray)
        .iter()
        .filter_map(|g| marker(img, WORK_H as f32 / img.height() as f32, g))
        .map(|(x, y, _)| Value::Grid { x, y })
        .collect()
}

/// The rainbow strip of a color picker, as (x0, x1, y).
fn hue_strips(img: &RgbImage) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::new();
    for y in (0..img.height()).step_by(3) {
        let mut from = None;
        let mut last = 0;
        for x in 0..=img.width() {
            let vivid = x < img.width() && {
                let p = img.get_pixel(x, y).0;
                p.iter().max() > Some(&235) && p.iter().min() < Some(&30)
            };
            if vivid {
                from.get_or_insert(x);
                last = x;
            } else if let Some(x0) = from
                && (x - last > 24 || x == img.width())
            {
                // The strip has a marker on it, so small gaps are fine.
                if (330..=460).contains(&(last - x0)) && every_hue(img, x0, last, y) {
                    let line = Line { x0: x0 as i32, x1: last as i32, y: y as i32 };
                    if !out.iter().any(|o| (o.y - line.y).abs() < 20 && (o.x0 - line.x0).abs() < 40) {
                        out.push(line);
                    }
                }
                from = None;
            }
        }
    }
    out
}

/// Green a third of the way along, and blue at two thirds.
fn every_hue(img: &RgbImage, x0: u32, x1: u32, y: u32) -> bool {
    let at = |part: u32| img.get_pixel(x0 + (x1 - x0) * part / 6, y).0;
    let (green, cyan, blue) = (at(2), at(3), at(4));
    green[1] > 200 && green[0] < 90 && green[2] < 90 && cyan[1] > 200 && cyan[2] > 200 && blue[2] > 200 && blue[1] < 90
}

/// A little square to tick, by its top left corner.
struct Tick {
    x: i32,
    y: i32,
    on: bool,
}

/// The squares to tick in the right-hand panel, from the top down and left to right.
fn ticks(g: &Gray) -> Vec<Tick> {
    let left = g.w as i32 - PANEL;
    let mut out: Vec<Tick> = Vec::new();
    if left < 20 || g.h < 916 {
        return out;
    }
    let at = |x: i32, y: i32| g.at(x as usize, y as usize);
    // An outline of about 17 x 17 with nothing right inside or outside of it.
    let fits = |x: i32, y: i32| {
        let line = |spot: &dyn Fn(i32, i32) -> i32, a: i32| {
            (3..14).filter(|&i| spot(a, i).max(spot(a + 1, i)) > 45).count() >= 10
        };
        let empty = |spot: &dyn Fn(i32, i32) -> i32, a: i32| (3..14).filter(|&i| spot(a, i) < 40).count() >= 10;
        let across = |a: i32, i: i32| at(x + a, y + i);
        let down = |a: i32, i: i32| at(x + i, y + a);
        [&across as &dyn Fn(i32, i32) -> i32, &down]
            .into_iter()
            .all(|s| line(s, 0) && line(s, 16) && empty(s, 3) && empty(s, 13) && empty(s, -3) && empty(s, 20))
    };
    for y in 146..890 {
        for x in left - 2..left + menus::SPAN - 20 {
            if at(x, y + 8).max(at(x + 1, y + 8)) > 45
                && fits(x, y)
                && !out.iter().any(|t| (t.x - x).abs() < 6 && (t.y - y).abs() < 6)
            {
                out.push(Tick { x, y, on: median(&g.values(x + 6, y + 6, x + 11, y + 11)) > 110.0 });
            }
        }
    }
    out.sort_by_key(|t| (t.y / 8, t.x));
    out
}

/// A tooltip over the start of a name leaves a shorter one, with the tooltip right before it.
fn is_covered(g: &Gray, t: &Text) -> bool {
    let beside = |x: f32| median(&g.values(x as i32 - 4, t.y0 as i32 + 3, x as i32 + 4, t.y1 as i32 - 3));
    beside(t.x0 - 7.0) - beside(t.x1 + 9.0) > 12.0
}

/// Setting names are blue-green; the headings above them are white.
fn is_heading_color(img: &RgbImage, t: &Text) -> bool {
    let Some(part) = cv::crop(img, t.x0 as i32, t.y0 as i32, t.x1 as i32 + 1, t.y1 as i32 + 1) else { return false };
    let mut pixels: Vec<[u8; 3]> = part.pixels().map(|p| p.0).collect();
    pixels.sort_unstable_by_key(|p| std::cmp::Reverse(p.iter().map(|&c| c as u32).sum::<u32>()));
    pixels.truncate((pixels.len() / 12).max(1));
    let sum = |c: usize| pixels.iter().map(|p| p[c] as f32).sum::<f32>();
    sum(0) > sum(2) * 0.9
}

type Region = (i32, i32, i32, i32);

/// Remembers where the panels were, so later frames only OCR those parts.
pub struct Reader {
    ocr: Ocr,
    regions: Option<Vec<Region>>,
    size: (u32, u32),
    last: Option<(Gray, Page)>,
    /// Where the left and right panel's sliders start and end.
    tracks: [Option<(f32, f32)>; 2],
}

/// A bar with its name, and its number when that was read too.
struct Found {
    bar: Bar,
    number: Option<(i32, bool)>,
    label: usize,
}

impl Reader {
    pub fn new() -> Result<Self> {
        Ok(Self { ocr: Ocr::new()?, regions: None, size: (0, 0), last: None, tracks: [None; 2] })
    }

    /// Forgets the last picture, to start on something unrelated.
    pub fn reset(&mut self) {
        self.regions = None;
        self.last = None;
        self.tracks = [None; 2];
    }

    pub fn read(&mut self, img: &RgbImage) -> Result<Page> {
        if img.width() == 0 || img.height() == 0 {
            return Ok(Page::default());
        }
        let k = WORK_H as f64 / img.height() as f64;
        let original = img;
        let scaled;
        let img = if (k - 1.0).abs() > 0.01 {
            scaled = cv::resize(img, (img.width() as f64 * k).round().max(1.0) as u32, WORK_H);
            &scaled
        } else {
            img
        };
        if img.dimensions() != self.size {
            self.reset();
            self.size = img.dimensions();
        }
        let gray = Gray::from_rgb(img);
        if let (Some(regions), Some((before, page))) = (&self.regions, &self.last)
            && still(regions, before, &gray)
        {
            // The character can move while the panels don't.
            return Ok(Page { view: view(img), ..page.clone() });
        }
        let page = self.read_new(original, img, &gray)?;
        let view = view(img);
        self.last = Some((gray, page.clone()));
        Ok(Page { view, ..page })
    }

    fn read_new(&mut self, original: &RgbImage, img: &RgbImage, gray: &Gray) -> Result<Page> {
        let grids = grids(gray);
        let bars = bars(gray, &grids);
        let strips = hue_strips(img);
        let ticks = ticks(gray);
        let under = menus::scroll_top(menus::row(img, gray, &[]).as_ref());
        let tips = self.tips(img)?;
        let lists = lists::find(img, under);
        if bars.is_empty() && grids.is_empty() && strips.is_empty() && lists.is_empty() && ticks.is_empty() {
            return Ok(Page::default());
        }
        let (w, h) = (gray.w as i32, gray.h as i32);
        // An ultrawide screen goes through in slices, or the text gets shrunk too far.
        let n = (w + 2099) / 2100;
        let whole = || (0..n).map(|i| ((i * w / n - 150).max(0), 0, ((i + 1) * w / n + 150).min(w), h)).collect();
        let regions = self.regions.clone().unwrap_or_else(whole);
        let mut texts = Vec::new();
        for (x0, y0, x1, y1) in regions {
            let Some(part) = cv::crop(img, x0, y0, x1, y1) else { continue };
            texts.extend(self.ocr.read(&part)?.into_iter().map(|t| Text {
                x0: t.x0 + x0 as f32,
                x1: t.x1 + x0 as f32,
                y0: t.y0 + y0 as f32,
                y1: t.y1 + y0 as f32,
                ..t
            }));
        }
        let page = self.assemble(original, img, gray, &texts, &bars, &grids, &strips, &ticks, &tips, lists)?;
        if page.rows.is_empty() && page.lists.is_empty() {
            self.regions = None; // the layout moved: look everywhere next time
        } else if self.regions.is_none() {
            self.regions = panels(&page, w, h);
        }
        Ok(page)
    }

    /// Reads the name that shows because the mouse is on something.
    fn tips(&mut self, img: &RgbImage) -> Result<Vec<Tip>> {
        let mut out = Vec::new();
        for (x, y, width) in menus::name_boxes(img) {
            let Some(inside) = cv::crop(img, x + 4, y + 4, x + width - 3, y + 37) else { continue };
            let big = cv::resize(&inside, inside.width() * 3, inside.height() * 3);
            let name = self.ocr.read_word(&big)?.unwrap_or_default();
            if key(&name).len() > 1 {
                // The box opens up and to the right of the mouse.
                out.push(Tip { mouse: (x - 1, y + 41), name: name.trim().to_string() });
            }
        }
        Ok(out)
    }

    /// OCRs just the spot where a slider's number is printed, `width` pixels of it.
    fn reread(&mut self, img: &RgbImage, x1: i32, y: i32, width: i32) -> Result<Option<(i32, bool)>> {
        let Some(spot) = cv::crop(img, x1 + 12, y - 11, x1 + 12 + width, y + 12) else { return Ok(None) };
        let big = cv::pad(&cv::resize(&spot, spot.width() * 4, spot.height() * 4), 20);
        Ok(self.ocr.read_word(&big)?.and_then(|t| number(&t)))
    }

    #[allow(clippy::too_many_arguments)]
    fn assemble(
        &mut self,
        original: &RgbImage,
        img: &RgbImage,
        gray: &Gray,
        texts: &[Text],
        bars: &[Bar],
        grids: &[Grid],
        strips: &[Line],
        ticks: &[Tick],
        tips: &[Tip],
        lists: Vec<List>,
    ) -> Result<Page> {
        let left_edge = gray.w as f32 * 0.4;
        let side = |t: &Text| if t.x0 < left_edge { Side::Left } else { Side::Right };
        let is_name = |t: &Text| number(&t.text).is_none() && key(&t.text).chars().count() >= 2 && t.score > 0.6;
        // The lowest name inside the box.
        let label_for = |xs: (f32, f32), ys: (f32, f32)| {
            let fits = |t: &Text| {
                let y = (t.y0 + t.y1) / 2.0;
                ys.0 <= y && y <= ys.1 && xs.0 <= t.x0 && t.x0 <= xs.1 && is_name(t) && !is_covered(gray, t)
            };
            first_max((0..texts.len()).filter(|&i| fits(&texts[i])), |&i| texts[i].y0)
        };
        let aligned = |a: &Found, b: &Found| (texts[a.label].x0 - texts[b.label].x0).abs() < 12.0;

        let mut found: Vec<Found> = Vec::new();
        for &bar in bars {
            let (x0, x1, y) = (bar.x0 as f32, bar.x1 as f32, bar.y as f32);
            let beside = |t: &&Text| ((t.y0 + t.y1) / 2.0 - y).abs() < 12.0 && x1 - 4.0 <= t.x0 && t.x0 <= x1 + 75.0;
            let number = texts.iter().filter(beside).find_map(|t| number(&t.text));
            if let Some(label) = label_for((x0 - 48.0, x0 + 16.0), (y - 52.0, y - 14.0)) {
                found.push(Found { bar, number, label });
            }
        }
        // Sliders in one panel all share the same bar. Text and hair that looks like one doesn't.
        let mut good: Vec<usize> = (0..found.len()).filter(|&i| found[i].number.is_some()).collect();
        if good.is_empty() && self.tracks.iter().any(Option::is_some) {
            good = (0..found.len()).collect();
        }
        for i in 0..found.len() {
            // Nothing beside it was read either, so its own number has to vouch for it.
            if found[i].number.is_none() && !good.iter().any(|&g| aligned(&found[g], &found[i])) {
                found[i].number = self.reread(img, found[i].bar.x1, found[i].bar.y, SPOT)?;
                if found[i].number.is_some() {
                    good.push(i);
                }
            }
        }

        let mut used = Vec::new();
        let mut rows = Vec::new();
        for f in &found {
            let peers: Vec<&Found> = good.iter().map(|&i| &found[i]).filter(|g| aligned(g, f)).collect();
            if peers.is_empty() {
                continue;
            }
            let label = &texts[f.label];
            let track = &mut self.tracks[side(label) as usize];
            // Only a handle well inside its bar shows both of the bar's true ends.
            let clear: Vec<&Bar> = peers
                .iter()
                .map(|g| &g.bar)
                .filter(|b| (b.handle - b.x0 as f32).min(b.x1 as f32 - b.handle) > 30.0)
                .collect();
            if !clear.is_empty() {
                let mid = |end: fn(&Bar) -> i32| median(&clear.iter().map(|b| end(b) as f32).collect::<Vec<_>>());
                *track = Some((mid(|b| b.x0), mid(|b| b.x1)));
            }
            let known = *track;
            let (a, b) = known.unwrap_or_else(|| {
                let start = peers.iter().map(|g| g.bar.x0).min().unwrap_or(f.bar.x0);
                let end = peers.iter().map(|g| g.bar.x1).max().unwrap_or(f.bar.x1);
                (start as f32, end as f32)
            });
            if !(a - 12.0 < f.bar.handle && f.bar.handle < b + 12.0) {
                continue;
            }
            // A line of text can pass for a bar, but not for one as long as the others. A real
            // one only looks shorter on the side where its handle is at the end.
            let fits = |end: f32, track: f32| (end - track).abs() <= 12.0 || (f.bar.handle - track).abs() <= 24.0;
            if f.number.is_none() && known.is_some() && !(fits(f.bar.x0 as f32, a) && fits(f.bar.x1 as f32, b)) {
                continue;
            }
            let at = ((f.bar.handle - a) / (b - a).max(1.0) * 100.0).clamp(0.0, 100.0);
            let signed = peers.iter().any(|g| g.number.is_some_and(|n| n.1));
            let read = f.number.map(|n| n.0);
            let (value, check) = self.settle(img, read, at, signed, known.is_some(), b as i32, f.bar.y)?;
            used.push(f.label);
            rows.push(Row {
                label: tidy(&label.text),
                section: None,
                side: side(label),
                value: Value::Number(value),
                check,
                y: f.bar.y,
                picked: None,
                options: Vec::new(),
                cut_off: false,
                text: label.clone(),
                span: (label.x0 as i32, f.bar.x1 + 75),
            });
        }
        let scale = gray.h as f32 / original.height() as f32;
        for g in grids {
            let (cx, cy) = (g.cx as f32, g.cy as f32);
            let label = label_for((cx - g.half - 110.0, cx - g.half + 12.0), (cy - g.half - 62.0, cy - g.half - 6.0));
            let Some(label) = label else { continue };
            let Some((x, y, check)) = marker(original, scale, g) else { continue };
            used.push(label);
            let label = &texts[label];
            rows.push(Row {
                label: tidy(&label.text),
                section: None,
                side: side(label),
                value: Value::Grid { x, y },
                check,
                y: g.cy,
                picked: None,
                options: Vec::new(),
                cut_off: false,
                text: label.clone(),
                span: (label.x0 as i32, (cx + g.half) as i32 + 30),
            });
        }
        for strip in strips {
            let (x0, y) = (strip.x0 as f32, strip.y as f32);
            let Some(label) = label_for((x0 - 14.0, x0 + 14.0), (y - 260.0, y - 20.0)) else { continue };
            let Some((mut value, mut check)) = self.color(img, texts, strip)? else { continue };
            if let Value::Color { game, hsb, .. } = &mut value {
                let (numbers, why) = self.numbers(img, texts, strip, *game)?;
                *hsb = numbers;
                check = check.or(why);
            }
            used.push(label);
            let label = &texts[label];
            rows.push(Row {
                label: tidy(&label.text),
                section: None,
                side: side(label),
                value,
                check,
                y: strip.y,
                picked: None,
                options: Vec::new(),
                cut_off: false,
                text: label.clone(),
                span: (label.x0 as i32, strip.x1),
            });
        }
        let panel = gray.w as f32 - PANEL as f32;
        // Squares under the same name belong together.
        let mut groups: Vec<(Option<usize>, Vec<&Tick>)> = Vec::new();
        for t in ticks {
            let y = t.y as f32 + 8.0;
            let label = label_for((panel - 8.0, panel + 8.0), (y - 44.0, y - 16.0));
            match groups.last_mut() {
                Some((of, group)) if t.y - group[group.len() - 1].y < 45 && (label.is_none() || label == *of) => {
                    group.push(t)
                }
                _ => groups.push((label, vec![t])),
            }
        }
        for (label, group) in groups {
            let mut names: Vec<(String, Text)> = Vec::new();
            let mut check = None;
            for (i, t) in group.iter().enumerate() {
                let (x, y) = (t.x as f32, t.y as f32 + 8.0);
                let beside = |i: &usize| {
                    ((texts[*i].y0 + texts[*i].y1) / 2.0 - y).abs() < 10.0 && (-8.0..40.0).contains(&(texts[*i].x0 - x))
                };
                let seen = (0..texts.len()).find(beside);
                used.extend(seen);
                // Up to the next square, or the end of the panel.
                let end = group.get(i + 1).filter(|n| n.x > t.x).map_or(panel as i32 + menus::SPAN, |n| n.x - 6);
                let spot = (t.x + 21, t.y - 4, end, t.y + 21);
                let own = seen.map(|i| choice_name(&texts[i].text)).filter(|n| key(n).len() > 1);
                let name = match own {
                    Some(name) => name,
                    None => {
                        let Some(part) = cv::crop(img, spot.0, spot.1, spot.2, spot.3) else { continue };
                        let big = cv::resize(&part, part.width() * 3, part.height() * 3);
                        choice_name(&self.ocr.read_word(&big)?.unwrap_or_default())
                    }
                };
                // The one that's ticked is white and the others are gray.
                let end = seen.map_or(spot.2, |i| texts[i].x1 as i32).max(spot.0 + 10);
                if (percentile(&gray.values(spot.0, spot.1, end, spot.3), 97.0) > 165.0) != t.on {
                    check = Some(format!("the square and the color of \"{name}\" don't agree on whether it's ticked"));
                }
                if name.is_empty() {
                    check = Some("a name beside a square is unreadable".into());
                }
                let place = Text { text: name.clone(), score: 1.0, x0: x, y0: y - 8.0, x1: end as f32, y1: y + 8.0 };
                names.push((name, place));
            }
            let Some((first, place)) = names.first().cloned() else { continue };
            let picked: Vec<&str> = names.iter().zip(&group).filter(|n| n.1.on).map(|n| n.0.0.as_str()).collect();
            let value = match (label, &picked[..]) {
                (None, []) if names.len() == 1 => "Off".to_string(),
                (None, _) if names.len() == 1 => "On".to_string(),
                (_, []) => {
                    check.get_or_insert("none of its squares looks ticked".into());
                    "None".into()
                }
                _ => picked.join(" + "),
            };
            // Without a name above, it's only certain what this is when there's one square.
            if label.is_none() && names.len() > 1 {
                continue;
            }
            used.extend(label);
            let text = label.map_or(place, |i| texts[i].clone());
            rows.push(Row {
                label: label.map_or(first, |i| tidy(&texts[i].text)),
                section: None,
                side: Side::Right,
                value: Value::Choice(value),
                check,
                y: group[0].y + 8,
                picked: None,
                options: if names.len() > 1 { names.into_iter().map(|n| n.0).collect() } else { Vec::new() },
                cut_off: false,
                span: (panel as i32, panel as i32 + menus::SPAN),
                text,
            });
        }
        rows.sort_by_key(|r| r.y);

        // The light part of a color picker can look like pictures, but those have no settings in them.
        let real = |l: &List| !rows.iter().any(|r| r.side == Side::Right && l.y < r.y && r.y < l.end);
        let named: Vec<(List, Option<usize>)> = lists
            .into_iter()
            .filter(real)
            .map(|l| {
                let y = l.y as f32;
                let label = label_for((panel - 8.0, panel + 8.0), (y - 28.0, y - 8.0));
                used.extend(label);
                (l, label)
            })
            .collect();
        // The name of an icon that's under the mouse can lie over the panel, right where headings are.
        let in_tip = |t: &Text| {
            let on = |tip: &Tip| {
                let (x, y) = (t.x0 as i32 - tip.mouse.0, (t.y0 + t.y1) as i32 / 2 - tip.mouse.1);
                (0..60).contains(&x) && (-41..0).contains(&y)
            };
            tips.iter().any(on)
        };
        // The nearest white text above a setting's name.
        let heading_for = |name: &Text| {
            let heading = |i: &usize| {
                let t = &texts[*i];
                !used.contains(i)
                    && !is_hsb(&t.text)
                    && !in_tip(t)
                    && t.y1 < name.y0 + 4.0
                    && !TABS.iter().any(|tab| tab.0 == key(&t.text))
                    // Its little star may be read along with it. A ticked choice, also in white,
                    // starts further to the right.
                    && (-26.0..8.0).contains(&(t.x0 - name.x0))
                    && is_name(t)
                    && is_heading_color(img, t)
            };
            first_max((0..texts.len()).filter(heading), |&i| texts[i].y0).map(|i| {
                let bullets = ['+', '\u{2726}', '\u{25c6}', '\u{2022}', '\u{b7}', '*', ' ', '-'];
                tidy(texts[i].text.trim_start_matches(bullets))
            })
        };
        for r in rows.iter_mut().filter(|r| r.side == Side::Right) {
            r.section = heading_for(&r.text);
        }
        let names_in_panel =
            texts.iter().any(|t| (t.x0 - panel).abs() < 8.0 && t.y0 > 140.0 && t.y1 < 916.0 && is_name(t));
        let only_list = named.len() == 1 && !names_in_panel && !rows.iter().any(|r| r.side == Side::Right);
        let in_lists: Vec<(i32, i32)> = named.iter().map(|(l, _)| (l.y, l.end)).collect();
        let lists = named
            .into_iter()
            .map(|(mut list, label)| {
                let name = label.map(|i| &texts[i]);
                list.at_top |= name.is_some();
                NamedList { list, label: name.map(|t| tidy(&t.text)), section: name.and_then(heading_for) }
            })
            .collect();
        // A name cut off by the scroll edge is shorter than the rest; skip it until it's whole.
        let tall = |r: &Row| r.text.y1 - r.text.y0;
        let usual = median(&rows.iter().map(tall).collect::<Vec<_>>());
        // Cut off by less, it can still be read, but wrongly.
        for side in [Side::Left, Side::Right] {
            if let Some(top) = rows.iter_mut().find(|r| r.side == side)
                && tall(top) < usual * 0.9
                && top.text.score < 0.95
            {
                top.check.get_or_insert("its name may be cut off by the edge of the list".into());
                top.cut_off = true;
            }
        }
        // Another program's window can lie over the game, and its text can pass for a setting. Ours
        // all start at the same line.
        let in_place = |r: &Row| {
            let start = if r.side == Side::Left { LEFT_PANEL as f32 } else { panel };
            (r.text.x0 - start).abs() < 14.0 || matches!(r.value, Value::Choice(_))
        };
        rows.retain(|r| {
            in_place(r)
                && tall(r) > usual * 0.72
                // The Apply button is below that.
                && (r.side == Side::Left || r.y < lists::BOTTOM)
                && (matches!(r.value, Value::Color { .. }) || !SKIP.iter().any(|s| key(&r.label).starts_with(s)))
        });
        let customizing = texts.iter().filter(|t| t.y0 < 130.0).any(|t| {
            let k = key(&t.text);
            k == "customization" || TABS.iter().any(|tab| tab.0 == k)
        });
        let (column, row) = (menus::column(img, gray, tips), menus::row(img, gray, tips));
        let top = menus::scroll_top(row.as_ref()).unwrap_or(lists::TOP) as f32;
        let whole = |t: &&Text| {
            (t.x0 - panel).abs() < 8.0
                && t.y0 > top + 2.0
                && t.y1 < lists::BOTTOM as f32 + 1.0
                && t.y1 - t.y0 > usual * 0.9
                && t.score > 0.9
                && is_name(t)
                // Not while the whole screen is fading.
                && percentile(&gray.values(t.x0 as i32, t.y0 as i32, t.x1 as i32, t.y1 as i32), 95.0) > 100.0
                && !is_hsb(&t.text)
                && !is_heading_color(img, t)
                && !is_covered(gray, t)
        };
        let names = texts.iter().filter(whole).map(|t| (tidy(&t.text), t.y1 as i32)).collect();
        let on_panel = |t: &&Text| {
            (-26.0..14.0).contains(&(t.x0 - panel))
                && t.y0 > top
                && t.y1 < lists::BOTTOM as f32 + 1.0
                && is_name(t)
                && !is_hsb(&t.text)
                && !in_tip(t)
        };
        let tops = texts.iter().filter(|t| on_panel(t) && t.score > 0.8).map(|t| (tidy(&t.text), t.y0 as i32)).collect();
        // Not the ticked choices, which are white too, and nothing in the pictures.
        let pictured = |t: &Text| in_lists.iter().any(|&(y0, y1)| y0 as f32 <= t.y0 && t.y0 < y1 as f32);
        let bullets = |c: char| !c.is_alphanumeric();
        let mark = |(i, t): (usize, &Text)| {
            let heading = is_heading_color(img, t);
            let name = tidy(t.text.trim_start_matches(bullets));
            // A heading counts as soon as it's readable, like it does for the settings under it.
            let counts = on_panel(&t) && (heading || t.score > 0.8) && !pictured(t) && !(heading && used.contains(&i));
            counts.then_some(Mark { name, y: t.y1 as i32, heading, score: t.score })
        };
        let marks = texts.iter().enumerate().filter_map(mark).collect();
        let codes = texts.iter().filter(|t| t.x0 > panel && color_code(&t.text).is_some());
        let codes = codes.map(|t| (key(&t.text), t.y0 as i32)).collect();
        let mut panel = Panel::new(gray, top as i32, tops, in_lists);
        panel.codes = codes;
        Ok(Page { rows, tab: open_tab(gray, texts), customizing, lists, only_list, column, row, names, marks, panel, view: None })
    }

    /// Reads the two codes under a color picker. They're the same color written in two ways, so
    /// each one checks the other.
    fn color(&mut self, img: &RgbImage, texts: &[Text], strip: &Line) -> Result<Option<(Value, Option<String>)>> {
        let mut read = [Vec::new(), Vec::new()];
        for (codes, (from, to)) in read.iter_mut().zip([(38, 172), (228, 362)]) {
            let (x0, x1, y0, y1) = (strip.x0 + from, strip.x0 + to, strip.y + 32, strip.y + 57);
            let inside = |t: &&Text| {
                let (x, y) = ((t.x0 + t.x1) / 2.0, (t.y0 + t.y1) / 2.0);
                x0 as f32 <= x && x <= x1 as f32 && y0 as f32 <= y && y <= y1 as f32
            };
            codes.extend(texts.iter().filter(inside).filter_map(|t| color_code(&t.text)));
            if let Some(spot) = cv::crop(img, x0, y0, x1, y1) {
                let big = cv::resize(&spot, spot.width() * 3, spot.height() * 3);
                codes.extend(self.ocr.read_word(&big)?.and_then(|t| color_code(&t)));
            }
        }
        let [games, webs] = read;
        for &game in &games {
            if let Some(&web) = webs.iter().find(|w| w.near(game.to_web())) {
                return Ok(Some((Value::Color { game, web, hsb: None }, None)));
            }
        }
        Ok(match (games.first(), webs.first()) {
            (Some(&game), Some(&web)) => {
                Some((Value::Color { game, web, hsb: None }, Some("the game's two codes for it don't match".into())))
            }
            (Some(&game), None) => Some((
                Value::Color { game, web: game.to_web(), hsb: None },
                Some("web code unreadable; worked out from the other".into()),
            )),
            (None, Some(&web)) => Some((
                Value::Color { game: web.to_game(), web, hsb: None },
                Some("game code unreadable; worked out from the other".into()),
            )),
            (None, None) => None,
        })
    }

    /// Reads H, S and B, below the codes. They have to belong to the game's code.
    fn numbers(
        &mut self,
        img: &RgbImage,
        texts: &[Text],
        strip: &Line,
        game: Rgb,
    ) -> Result<(Option<Hsb>, Option<String>)> {
        let (y0, y1) = (strip.y + 68, strip.y + 92);
        if y1 > lists::BOTTOM - 2 {
            return Ok((None, None)); // not scrolled into view yet
        }
        // What was read with everything else, then a second look at just the number.
        let mut read = [[None; 2]; 3];
        for (n, (from, to)) in read.iter_mut().zip([(14, 64), (84, 133), (154, 203)]) {
            let (x0, x1) = (strip.x0 + from, strip.x0 + to);
            let inside = |t: &&Text| {
                let (x, y) = ((t.x0 + t.x1) / 2.0, (t.y0 + t.y1) / 2.0);
                x0 as f32 <= x && x <= x1 as f32 && y0 as f32 <= y && y <= y1 as f32 && t.x0 > x0 as f32 - 2.0
            };
            n[0] = texts.iter().filter(inside).find_map(|t| number(&t.text)).map(|n| n.0);
            if let Some(spot) = cv::crop(img, x0, y0 + 2, x1, y1 - 2) {
                let big = cv::resize(&spot, spot.width() * 4, spot.height() * 4);
                n[1] = self.ocr.read_word(&big)?.and_then(|t| number(&t)).map(|n| n.0);
            }
        }
        for i in 0..8 {
            let [h, s, b] = [0, 1, 2].map(|k| read[k][i >> k & 1]);
            if let (Some(h @ 0..=360), Some(s @ 0..=100), Some(b @ 0..=100)) = (h, s, b) {
                let n = Hsb { h: h as u16, s: s as u16, b: b as u16 };
                if game.fits(n) {
                    return Ok((Some(n), None));
                }
            }
        }
        let why = if read.iter().any(|n| n[0].or(n[1]).is_none()) {
            "H, S or B is unreadable; worked out from the game's code"
        } else {
            "H, S and B don't match the game's code; worked out from the code"
        };
        Ok((Some(game.hsb()), Some(why.into())))
    }

    /// Weighs the printed number against the handle's position (`at`, in percent).
    #[allow(clippy::too_many_arguments)]
    fn settle(
        &mut self,
        img: &RgbImage,
        read: Option<i32>,
        at: f32,
        signed: bool,
        ends_known: bool,
        x1: i32,
        y: i32,
    ) -> Result<(i32, Option<String>)> {
        let off = |n: i32| {
            let n = n as f32;
            if signed { (n - (at - 50.0)).abs().min((n - (at * 2.0 - 100.0)).abs()) } else { (n - at).abs() }
        };
        let digit = |n: i32| (0..10).contains(&n);
        let mut value = read;
        let mut check = None;
        // Lone digits and mismatches get a second look at just the number.
        let mut again = None;
        if read.is_none_or(|n| digit(n) || off(n) > TOLERANCE) {
            again = self.reread(img, x1, y, SPOT)?.map(|n| n.0);
            if again.is_none_or(|n| off(n) > TOLERANCE) {
                let narrow = self.reread(img, x1, y, NARROW_SPOT)?.map(|n| n.0);
                again = narrow.filter(|&n| off(n) <= TOLERANCE).or(again);
            }
        }
        if let Some(again) = again {
            match read {
                None => value = Some(again),
                Some(n) if off(again) < off(n) => {
                    if off(n) <= TOLERANCE {
                        check = Some(format!("could be {n} or {again}"));
                    }
                    value = Some(again);
                }
                Some(n) if again != n && off(again) <= TOLERANCE => {
                    check = Some(format!("could be {n} or {again}"));
                }
                Some(_) => {}
            }
        }
        let Some(n) = value else {
            let measured = at.round_ties_even() as i32;
            return Ok((measured, Some("number unreadable; value measured from the bar".into())));
        };
        if off(n) > TOLERANCE * if signed { 2.0 } else { 1.0 } {
            check = Some(format!("read {n}, but the bar looks like {:.0}", if signed { at - 50.0 } else { at }));
        } else if ends_known && digit(n) && off(n) > 0.8 && check.is_none() {
            // 0 and 1 are easy to mix up in small print, and only one step apart.
            check = Some(format!("read {n}, but the bar looks nearer {at:.1}"));
        }
        Ok((n, check))
    }
}

/// The character, below the tabs and above the buttons. The game puts them a bit left of the
/// middle of the window, 60 to 115 pixels depending on the camera, whatever they wear. Going by
/// what's in the picture instead doesn't work: wings on one side pull it away from the face.
fn view(img: &RgbImage) -> Option<RgbImage> {
    // Between the left panel and the icons beside the right one.
    let (from, to) = (490, img.width() as i32 - 536);
    let half = 420.min((to - from) / 2);
    if half < 200 || img.height() < 990 {
        return None;
    }
    let x = (img.width() as i32 / 2 - 85).clamp(from + half, to - half);
    cv::crop(img, x - half, 116, x + half, 990)
}

/// Nothing in the panels changed since the last frame, so there's nothing to redo.
fn still(regions: &[Region], before: &Gray, now: &Gray) -> bool {
    regions.iter().skip(1).all(|&(x0, y0, x1, y1)| {
        let (x0, x1) = (x0 as usize, x1 as usize);
        let w = x1 - x0;
        let diff = |y: i32| {
            let (a, b) = (&before.row(y as usize)[x0..x1], &now.row(y as usize)[x0..x1]);
            a.iter().zip(b).map(|(a, b)| a.abs_diff(*b) as u32)
        };
        // Sums over 5x5 squares, so noise in single pixels doesn't count.
        let mut cols = vec![0u32; w];
        for y in y0..y1 {
            cols.iter_mut().zip(diff(y)).for_each(|(c, d)| *c += d);
            if y - 5 >= y0 {
                cols.iter_mut().zip(diff(y - 5)).for_each(|(c, d)| *c -= d);
            }
            if cols.windows(5).any(|c| c.iter().sum::<u32>() > 262) {
                return false;
            }
        }
        true
    })
}

/// The tabs along the top, then the panels that hold sliders.
fn panels(page: &Page, w: i32, h: i32) -> Option<Vec<Region>> {
    // Only the panel with sliders was seen; the other may show up on another page.
    if !page.rows.iter().any(|r| r.side == Side::Right) && page.lists.is_empty() {
        return None;
    }
    let mut out = vec![((w as f32 * 0.2) as i32, 0, (w as f32 * 0.8) as i32, 120)];
    for side in [Side::Left, Side::Right] {
        // A list says where its panel is.
        let list = (side == Side::Right && !page.lists.is_empty()).then_some((w - PANEL, w - PANEL + 400));
        // The icons beside it are part of it too.
        let column = (side == Side::Right && page.column.is_some()).then_some((w - 495, w - PANEL));
        let list = list.into_iter().chain(column);
        let spans = || page.rows.iter().filter(|r| r.side == side).map(|r| r.span).chain(list.clone());
        if let (Some(a), Some(b)) = (spans().map(|s| s.0).min(), spans().map(|s| s.1).max()) {
            out.push(((a - 45).max(0), 60, (b + 45).min(w), h));
        }
    }
    Some(out)
}

/// The open tab has a streak of light under it. Hair can hide a tab's name, so the five tabs'
/// places are worked out from whichever names could be read.
fn open_tab(gray: &Gray, texts: &[Text]) -> Option<String> {
    let mut seen: [Option<&Text>; 5] = [None; 5];
    for t in texts.iter().filter(|t| t.y0 < 130.0) {
        if let Some(i) = TABS.iter().position(|tab| tab.0 == key(&t.text)) {
            seen[i] = Some(t);
        }
    }
    let points: Vec<(f32, &Text)> = seen.iter().enumerate().filter_map(|(i, t)| Some((i as f32, (*t)?))).collect();
    if points.len() < 2 {
        return None;
    }
    // A straight line through the middles of the names that were read.
    let n = points.len() as f32;
    let middle = |t: &Text| (t.x0 + t.x1) / 2.0;
    let (mi, mx) = (points.iter().map(|p| p.0).sum::<f32>() / n, points.iter().map(|p| middle(p.1)).sum::<f32>() / n);
    let step = points.iter().map(|p| (p.0 - mi) * (middle(p.1) - mx)).sum::<f32>()
        / points.iter().map(|p| (p.0 - mi).powi(2)).sum::<f32>();
    let y = median(&points.iter().map(|p| p.1.y1).collect::<Vec<_>>()) as i32;
    let mut lit = Vec::new();
    for i in 0..TABS.len() {
        let x = (mx + step * (i as f32 - mi)) as i32;
        // Lit nearly all the way across, and thin: a face or hair below the tabs is neither.
        let level = |y: i32| {
            let v = gray.values(x - 45, y, x + 45, y + 1);
            (!v.is_empty()).then(|| percentile(&v, 40.0))
        };
        let streak = |y: i32| Some(level(y)? - level(y - 8)?.max(level(y + 8)?));
        lit.push((y + 1..y + 32).filter_map(streak).reduce(f32::max)?);
    }
    let (best, top) = first_max(lit.iter().copied().enumerate(), |v| v.1)?;
    let others = lit.iter().enumerate().filter(|v| v.0 != best).map(|v| *v.1).fold(f32::MIN, f32::max);
    (top > 12.0 && top > others * 1.5).then(|| TABS[best].1.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wings_dont_move_the_picture() {
        for width in [3840, 2520, 1920] {
            let mut img = RgbImage::from_pixel(width, 1080, image::Rgb([10, 14, 40]));
            let face = width / 2 - 85;
            // Feathers on the right only, and a face.
            for (x, y, p) in img.enumerate_pixels_mut() {
                if x > width / 2 + 100 && x < width - 540 && x / 3 % 2 == 0 {
                    *p = image::Rgb([200, 200, 210]);
                } else if x.abs_diff(face) < 5 && y.abs_diff(500) < 5 {
                    *p = image::Rgb([255, 0, 0]);
                }
            }
            let view = view(&img).unwrap();
            let red = view.enumerate_pixels().filter(|p| p.2.0 == [255, 0, 0]);
            let at = red.map(|p| p.0).max().unwrap();
            assert!(at.abs_diff(view.width() / 2) < 40, "{width}: {at} of {}", view.width());
        }
    }

    #[test]
    fn numbers() {
        assert_eq!(number("42"), Some((42, false)));
        assert_eq!(number(" .7>"), Some((7, false)));
        assert_eq!(number("-5"), Some((-5, true)));
        assert_eq!(number("\u{2212}12"), Some((-12, true)));
        assert_eq!(number("+3"), Some((3, true)));
        assert_eq!(number("1234"), None);
        assert_eq!(number("Hip 4"), None);
    }

    #[test]
    fn colors() {
        let game = color_code("#1F0400").unwrap();
        assert_eq!(game.to_web().to_string(), "#622200"); // as the game shows them side by side
        assert_eq!(color_code("#lFO4OO"), Some(game));
        assert_eq!(color_code("#1F040"), None);
        assert_eq!(color_code("Contour"), None);
        // As the game shows them, also for dark colors.
        let seen = |code, h, s, b| color_code(code).unwrap().fits(Hsb { h, s, b });
        assert!(seen("#0B0601", 30, 91, 4) && seen("#A97350", 24, 53, 66) && seen("#33000A", 348, 100, 20));
        assert!(!seen("#A97350", 24, 58, 66) && !seen("#A97350", 2, 53, 66) && !seen("#33000A", 348, 100, 26));
        assert!(is_hsb("H 348") && is_hsb("H30") && !is_hsb("Head") && !is_hsb("Base"));
        let v = Value::Color { game, web: game.to_web(), hsb: None };
        let json = serde_json::to_string(&v).unwrap();
        assert_eq!(json, r##"{"game":"#1F0400","web":"#622200"}"##);
        assert_eq!(serde_json::from_str::<Value>(&json).unwrap(), v);
    }

    #[test]
    fn names() {
        assert_eq!(tidy("RibCageSize"), "Rib Cage Size");
        assert_eq!(key("Shoulder / Trapezius"), "shouldertrapezius");
    }
}
