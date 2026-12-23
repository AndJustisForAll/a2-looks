//! Puts the views of a page that scrolls together, so it's known where on the page everything is.
//! When two views have nothing in common, a part of it was never seen. Sizes are for a picture
//! 1080 high.

use crate::cv::Gray;
use crate::lists::{BOTTOM, PANEL, TOP};
use crate::menus::SPAN;
use crate::reader::{Mark, key};

/// How many pixels go into one spot of a row.
const SPOT: usize = 3;
const SPOTS: usize = SPAN as usize / SPOT;
/// The panel is nearly black where there's nothing.
const DARK: u8 = 14;
/// Two views have to share more than one setting's height (74), as neighbors look alike.
const SHARED: i32 = 90;

/// What the scrolling part of the panel shows.
#[derive(Clone, Debug, Default)]
pub struct Panel {
    /// One for each row of pixels from `TOP` to `BOTTOM`.
    rows: Vec<[u8; SPOTS]>,
    /// How much there is on each row. 0 when it's empty.
    ink: Vec<u32>,
    /// On which row the scrolling part starts. The small icons are above it.
    top: i32,
    /// The headings and names, and how far down each one starts.
    pub names: Vec<(String, i32)>,
    /// The same for the codes under color pickers.
    pub codes: Vec<(String, i32)>,
    /// Where there are pictures to pick from.
    pub pictures: Vec<(i32, i32)>,
}

impl Panel {
    pub fn is_empty(&self) -> bool {
        self.ink.iter().all(|&i| i == 0)
    }

    /// `top` is where the scrolling part starts.
    pub fn new(gray: &Gray, top: i32, names: Vec<(String, i32)>, pictures: Vec<(i32, i32)>) -> Self {
        let left = gray.w as i32 - PANEL;
        if left < 0 || (gray.h as i32) < BOTTOM {
            return Self::default();
        }
        let row = |y: i32| -> [u8; SPOTS] {
            if y < top {
                return [0; SPOTS];
            }
            let row = &gray.row(y as usize)[left as usize..];
            std::array::from_fn(|i| {
                let mean = row[i * SPOT..(i + 1) * SPOT].iter().map(|&v| v as u32).sum::<u32>() / SPOT as u32;
                (mean as u8).saturating_sub(DARK)
            })
        };
        let rows: Vec<_> = (TOP..BOTTOM).map(row).collect();
        let ink = |r: &[u8; SPOTS]| Some(r.iter().map(|&v| v as u32).sum()).filter(|&s| s > 60).unwrap_or(0);
        let top = (top - TOP).max(0);
        Self { ink: rows.iter().map(ink).collect(), rows, top, names, codes: Vec::new(), pictures }
    }

    /// From which row to which one both can show something, when the other is `by` further down.
    fn span(&self, other: &Self, by: i32) -> (i32, i32) {
        let n = self.rows.len() as i32;
        (self.top.max(other.top + by), (n + by).min(n))
    }

    /// Whether row `y` shows the same as row `other_y` of the other. None when both are empty.
    fn same_row(&self, y: i32, other: &Self, other_y: i32) -> Option<bool> {
        let (a, ink) = (&self.rows[y as usize], self.ink[y as usize]);
        if ink == 0 && other.ink[other_y as usize] == 0 {
            return None;
        }
        // It can be scrolled by a part of a pixel.
        Some((other_y - 1..=other_y + 1).filter(|&o| (0..other.rows.len() as i32).contains(&o)).any(|o| {
            let (b, both) = (&other.rows[o as usize], ink + other.ink[o as usize]);
            let differs: u32 = a.iter().zip(b).map(|(a, b)| a.abs_diff(*b) as u32).sum();
            differs * 10 <= both * 3
        }))
    }

    /// Grids, color pickers and bars all look alike, so what two views share has to have a name, a
    /// color's code or a picture in it.
    fn sure(&self, other: &Self, by: i32, from: i32, to: i32) -> bool {
        let inside = |y: i32| from <= y - TOP && y - TOP < to;
        let both = |a: &[(String, i32)], b: &[(String, i32)]| {
            a.iter().any(|(name, y)| inside(*y) && b.iter().any(|(o, oy)| o == name && (y - by - oy).abs() <= 3))
        };
        let shown = |p: &Self, from: i32, to: i32| p.pictures.iter().any(|&(a, b)| b.min(to) - a.max(from) > 60);
        both(&self.names, &other.names)
            || both(&self.codes, &other.codes)
            || shown(self, TOP + from, TOP + to) && shown(other, TOP + from - by, TOP + to - by)
    }

    /// How many names in what two views share are the same, and how many aren't. Most settings come
    /// in blocks that only differ in their names, so those count more than all the rest. It goes by
    /// their looks too, as they can be misread.
    fn names_shared(&self, other: &Self, by: i32, from: i32, to: i32) -> (usize, usize) {
        const TALL: i32 = 14;
        let near = |a: i32, b: i32| (a - b).abs() <= 3;
        let ours = self.names.iter().map(|(name, y)| {
            let there: Vec<_> = other.names.iter().filter(|o| near(o.1 + by, *y)).map(|o| key(&o.0)).collect();
            let same = there.contains(&key(name));
            (*y, same, there.iter().all(|t| alike(t, &key(name))))
        });
        // Those that were only read in the other one, as they'd be here.
        let theirs = other.names.iter().map(|n| n.1 + by).filter(|&y| !self.names.iter().any(|n| near(n.1, y)));
        let all = ours.chain(theirs.map(|y| (y, false, true)));
        let inside = all.filter(|n| from <= n.0 - TOP && n.0 - TOP + TALL <= to);
        let (good, bad): (Vec<_>, Vec<_>) =
            inside.partition(|&(y, same, maybe)| same || maybe && self.same_words(other, by, y - TOP));
        (good.len(), bad.len())
    }

    /// Whether the name that starts at row `y` looks the same in both. It goes by how much ink
    /// there is above each other, as that stays when it's scrolled by a part of a pixel. One other
    /// word in a long name has to make a difference.
    fn same_words(&self, other: &Self, by: i32, y: i32) -> bool {
        let n = self.rows.len() as i32;
        let (mut a, mut b) = ([0u32; SPOTS], [0u32; SPOTS]);
        for y in (y - 3..y + 19).filter(|y| (0..n).contains(y) && (0..n).contains(&(y - by))) {
            let both = self.rows[y as usize].iter().zip(&other.rows[(y - by) as usize]);
            for ((a, b), (s, o)) in a.iter_mut().zip(&mut b).zip(both) {
                *a += *s as u32;
                *b += *o as u32;
            }
        }
        let differs: u32 = a.iter().zip(&b).map(|(a, b)| a.abs_diff(*b)).sum();
        differs * 10 <= a.iter().chain(&b).sum()
    }

    /// One name can be under the mouse pointer or a tooltip.
    fn names_agree(&self, other: &Self, by: i32, from: i32, to: i32) -> bool {
        let (good, bad) = self.names_shared(other, by, from, to);
        bad * 2 <= good
    }

    /// Whether the names say that both are of the same part of a page. The same color or the same
    /// pictures can be on it twice, so without any name it has to be scrolled there from the other,
    /// and even then a gray says nothing, as most colors that were never changed are black. Nor do
    /// two rows of pictures: a shape and its detail have the same ones. Only the long lists have no
    /// names at all.
    fn named(&self, other: &Self, by: i32, right_after: bool) -> bool {
        let (from, to) = self.span(other, by);
        if self.names.is_empty() && other.names.is_empty() && !self.pictures.is_empty() {
            return true;
        }
        let (good, bad) = self.names_shared(other, by, from, to);
        let inside = |y: i32| from <= y - TOP && y - TOP < to;
        let gray = |code: &str| code.len() == 6 && code[..2] == code[2..4] && code[..2] == code[4..];
        let color = self.codes.iter().any(|c| inside(c.1) && !gray(&c.0));
        good > 0 || bad == 0 && right_after && (color || to - from > 250)
    }

    /// Whether both are views of the same page, for sure.
    fn same_page(&self, other: &Self) -> bool {
        let known = |a: &(String, i32)| other.names.iter().any(|b| a.0 == b.0);
        self.names.iter().any(known) && self.shift(other).is_some_and(|by| {
            let (from, to) = self.span(other, by);
            let (good, bad) = self.names_shared(other, by, from, to);
            good >= 2 && bad * 3 <= good
        })
    }

    /// Whether a good part of what both show is the same when the other is `by` further down,
    /// while something else on the page was changed.
    fn partly_fits(&self, other: &Self, by: i32) -> bool {
        let (from, to) = self.span(other, by);
        let mut start = from;
        (from..to).any(|y| {
            if self.same_row(y, other, y - by) == Some(false) {
                start = y + 1;
            }
            // A name that's on the page twice, with the bars around it, makes 132.
            y - start == 145 && self.sure(other, by, start, y) && {
                let (good, bad) = self.names_shared(other, by, start, y);
                bad == 0 && (good > 0 || self.pictures.iter().any(|p| p.0 - TOP < y && start < p.1 - TOP))
            }
        })
    }

    /// Whether everything both show is the same when the other is `by` further down the page.
    pub fn fits(&self, other: &Self, by: i32) -> bool {
        let (from, to) = self.span(other, by);
        if to - from < SHARED {
            return false;
        }
        if !self.sure(other, by, from, to) || !self.names_agree(other, by, from, to) {
            return false;
        }
        let all = (from..to).filter(|&y| self.ink[y as usize] > 0 || other.ink[(y - by) as usize] > 0).count();
        // The mouse pointer or a slider that was moved makes some of it different.
        let allowed = all / 5;
        let mut wrong = 0;
        for y in from..to {
            if self.same_row(y, other, y - by) == Some(false) {
                wrong += 1;
                if wrong > allowed {
                    return false;
                }
            }
        }
        all >= 25
    }

    /// How much further down the page the other view is, if they show some of the same settings.
    pub fn shift(&self, other: &Self) -> Option<i32> {
        // Seen the other way around, a doubtful row can fall on the other side.
        self.shift_to(other).or_else(|| other.shift_to(self).map(|by| -by))
    }

    fn shift_to(&self, other: &Self) -> Option<i32> {
        if self.fits(other, 0) {
            return Some(0);
        }
        let shifts = |(name, y): &(String, i32)| {
            let same = other.names.iter().chain(&other.codes).filter(move |o| o.0 == *name);
            same.flat_map(|o| (y - o.1 - 2)..=(y - o.1 + 2)).collect::<Vec<_>>()
        };
        let known = self.names.iter().chain(&self.codes);
        // Among neighboring pixels, the middle one is the best.
        let good = |by: &i32| self.fits(other, *by) || self.partly_fits(other, *by);
        if let Some(by) = known.flat_map(shifts).find(good) {
            return Some((by..by + 5).take_while(good).fold((0, 0), |(n, sum), by| (n + 1, sum + by))).map(|(n, sum)| sum / n);
        }
        let most = self.rows.len() as i32 - SHARED;
        if self.pictures.is_empty() || other.pictures.is_empty() {
            return None;
        }
        (-most..=most).find(|&by| self.fits(other, by))
    }

    /// Whether nothing was scrolled, but something was chosen that changed a part of the page.
    fn changed_in_place(&self, other: &Self) -> bool {
        // It can move by a few pixels.
        (-3..=3).any(|by: i32| {
            let (mut long, mut full) = (0, 0);
            let (from, to) = self.span(other, by);
            (from..to).any(|y| {
                match self.same_row(y, other, y - by) {
                    Some(false) => (long, full) = (0, 0),
                    Some(true) => (long, full) = (long + 1, full + 1),
                    None => long += 1,
                }
                // Without a name there or above it, it can be the bars of any other settings.
                long >= 62 && full >= 20 && self.names_shared(other, by, from, y + 1).0 > 0
            })
        })
    }
}

/// A spot on a page: so far down in one of its views.
#[derive(Clone, Copy, Debug)]
pub struct Spot {
    pub view: usize,
    y: i32,
}

struct View {
    panel: Panel,
    /// Views that share something are in the same part of the page.
    part: usize,
    /// How far down that part it starts.
    down: i32,
    /// How often it was seen.
    times: u32,
}

/// A name or heading, and every way it was read.
struct Known {
    spot: Spot,
    heading: bool,
    /// With the best score of each.
    read: Vec<(String, f32)>,
}

/// Everything known about how one page is laid out.
#[derive(Default)]
pub struct Views {
    seen: Vec<View>,
    /// Between which names the page was left out, for each group of parts but the first.
    gaps: Vec<(usize, String)>,
    /// The last one's number in `seen`.
    last: usize,
    /// Another page was open since then.
    left: bool,
    /// For each part, the lowest one it's known to belong with.
    groups: Vec<usize>,
    known: Vec<Known>,
    /// Parts that show the same page before and after a choice changed what's on it. What they
    /// have in common doesn't say where the rest is.
    changed: Vec<(usize, usize)>,
}

const KEPT: usize = 200;
/// Settings are at least 39 apart. A name can be cut off or measured a bit differently.
const NEAR: i32 = 9;

impl Views {
    /// The views that show some of the same, and how much further down this one is.
    fn hits(&self, now: &Panel) -> impl DoubleEndedIterator<Item = (usize, i32)> {
        let counts = |i: usize, v: &View, by: i32| v.panel.named(now, by, i == self.last && !self.left);
        let shift = move |(i, v): (usize, &View)| v.panel.shift(now).filter(|&by| counts(i, v, by)).map(|by| (i, by));
        self.seen.iter().enumerate().filter_map(shift)
    }

    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.groups[a], self.groups[b]);
        let (first, gone) = (a.min(b), a.max(b));
        if first != gone {
            self.groups.iter_mut().filter(|g| **g == gone).for_each(|g| *g = first);
            self.gaps.retain(|g| g.0 != gone);
        }
    }

    /// Another page was opened, so the next view can be of any part of this one.
    pub fn leave(&mut self) {
        self.left = true;
    }

    /// Adds a view. Gives the spot of its top.
    pub fn add(&mut self, now: &Panel) -> Spot {
        let hits: Vec<_> = self.hits(now).collect();
        let left = std::mem::take(&mut self.left);
        let current = self.seen.get(self.last).map(|v| v.part);
        let best = |h: &&(usize, i32)| (Some(self.seen[h.0].part) != current, self.seen[h.0].part);
        let Some(&(first, by)) = hits.iter().min_by_key(best) else {
            let part = self.groups.len();
            self.groups.push(part);
            if let Some(before) = self.seen.get(self.last).filter(|v| !left && v.panel.changed_in_place(now)) {
                self.changed.push((before.part, part));
                self.join(before.part, part);
            } else if let Some(before) = self.seen.get(self.last).filter(|v| !v.panel.is_empty()) {
                let gap = match (before.panel.names.first(), now.names.first()) {
                    (Some(a), Some(b)) if a.0 != b.0 => format!("between \"{}\" and \"{}\"", a.0, b.0),
                    _ => String::new(),
                };
                self.gaps.push((part, gap));
            }
            self.seen.push(View { panel: now.clone(), part, down: 0, times: 1 });
            self.last = self.seen.len() - 1;
            return Spot { view: self.last, y: 0 };
        };
        let (part, down) = (self.seen[first].part, self.seen[first].down + by);
        for &(i, by) in &hits {
            let (other, move_by) = (self.seen[i].part, down - self.seen[i].down - by);
            // What was missing between these parts has now been seen.
            self.join(part, other);
            let changed = |c: &(usize, usize)| *c == (other, part) || *c == (part, other);
            if other != part && !self.changed.iter().any(changed) {
                for v in self.seen.iter_mut().filter(|v| v.part == other) {
                    (v.part, v.down) = (part, v.down + move_by);
                }
                for c in &mut self.changed {
                    let new = |p: usize| if p == other { part } else { p };
                    *c = (new(c.0), new(c.1));
                }
            }
        }
        // One that only partly fits is kept too, as the next one may only look like that.
        if let Some(same) = hits.iter().find(|h| h.1 == 0 && self.seen[h.0].panel.fits(now, 0)) {
            self.last = same.0;
            self.seen[same.0].times += 1;
        } else if self.seen.len() < KEPT {
            self.seen.push(View { panel: now.clone(), part, down, times: 1 });
            self.last = self.seen.len() - 1;
        } else {
            self.last = first;
            return Spot { view: first, y: by };
        }
        Spot { view: self.last, y: 0 }
    }

    /// Where a view is, without adding it.
    pub fn find(&self, now: &Panel) -> Option<Spot> {
        self.hits(now).next_back().map(|(view, y)| Spot { view, y })
    }

    /// The views that surely show some of the same page, and how often each was seen.
    pub fn sightings(&self, now: &Panel) -> Vec<(usize, u32)> {
        self.seen.iter().enumerate().filter(|(_, v)| v.panel.same_page(now)).map(|(i, v)| (i, v.times)).collect()
    }

    /// Whether these are in parts of the page that nothing connects.
    pub fn apart(&self, view: usize, spot: Spot) -> bool {
        self.groups[self.seen[view].part] != self.groups[self.seen[spot.view].part]
    }

    /// Forgets a view that turned out to be of another page. Gives the names on it.
    pub fn forget(&mut self, view: usize) -> Vec<String> {
        let panel = std::mem::take(&mut self.seen[view].panel);
        self.known.retain(|k| k.spot.view != view);
        let left = |v: &&View| !v.panel.is_empty();
        let mut groups: Vec<usize> = self.seen.iter().filter(left).map(|v| self.groups[v.part]).collect();
        groups.sort_unstable();
        // The first part that's left has nothing before it.
        self.gaps.retain(|g| groups.contains(&g.0) && groups.first() != Some(&g.0));
        if self.last == view {
            self.last = self.seen.iter().rposition(|v| !v.panel.is_empty()).unwrap_or(view);
        }
        panel.names.into_iter().map(|n| n.0).collect()
    }

    /// Where parts of the page were skipped. Empty names when those aren't known.
    pub fn gaps(&self) -> impl Iterator<Item = &str> {
        self.gaps.iter().map(|g| g.1.as_str())
    }

    /// The part of the page, and how far down it is there.
    pub fn at(&self, spot: Spot) -> (usize, i32) {
        let v = &self.seen[spot.view];
        (v.part, v.down + spot.y)
    }

    /// Whether these can be the same setting: they are, or it isn't known how far apart they are.
    pub fn maybe_same(&self, a: Option<Spot>, b: Option<Spot>) -> bool {
        let (Some(a), Some(b)) = (a, b) else { return true };
        let (a, b) = (self.at(a), self.at(b));
        a.0 != b.0 || (a.1 - b.1).abs() <= NEAR
    }

    /// Learns the names on a view with its top at `top`.
    pub fn learn(&mut self, top: Spot, marks: &[Mark]) {
        for m in marks {
            let spot = top.down(m.y);
            let (part, y) = self.at(spot);
            let near = |k: &Known| {
                let at = self.at(k.spot);
                k.heading == m.heading && at.0 == part && (at.1 - y).abs() <= NEAR
            };
            match self.known.iter().position(near) {
                Some(i) => match self.known[i].read.iter_mut().find(|r| key(&r.0) == key(&m.name)) {
                    Some(r) => r.1 = r.1.max(m.score),
                    None => self.known[i].read.push((m.name.clone(), m.score)),
                },
                None => {
                    self.known.push(Known { spot, heading: m.heading, read: vec![(m.name.clone(), m.score)] });
                }
            }
        }
    }

    /// The best reading of the name at a spot that was read as `name`. Another page part can have
    /// shown there before, so it has to look like it.
    pub fn name_at(&self, spot: Spot, name: &str) -> Option<&str> {
        let (part, y) = self.at(spot);
        let near = |k: &&Known| {
            let at = self.at(k.spot);
            !k.heading && at.0 == part && (at.1 - y).abs() <= NEAR
        };
        let read = self.known.iter().filter(near).flat_map(|k| &k.read);
        read.filter(|r| alike(&key(&r.0), &key(name))).max_by(|a, b| a.1.total_cmp(&b.1)).map(|r| r.0.as_str())
    }

    /// The heading above a spot, also when that's only in this view, with its top at `top`.
    /// `own` is what the view itself gives for it.
    pub fn heading_in(&self, top: Spot, marks: &[Mark], y: i32, own: Option<&str>) -> Option<String> {
        let here = marks.iter().filter(|m| m.heading && m.y < y).max_by_key(|m| m.y);
        if let (None, Some(own)) = (here, own) {
            return Some(own.into());
        }
        // From there on, so nothing further up counts.
        let from = here.map(|m| self.at(top.down(m.y - NEAR)).1);
        let known = self.heading_from(top.down(y), from).map(Into::into);
        known.or_else(|| Some(here?.name.clone()))
    }

    pub fn heading_above(&self, spot: Spot) -> Option<&str> {
        self.heading_from(spot, None)
    }

    fn heading_from(&self, spot: Spot, from: Option<i32>) -> Option<&str> {
        let (part, y) = self.at(spot);
        let above = self.known.iter().filter(|k| k.heading).map(|k| (self.at(k.spot), k));
        let nearest = above.filter(|(at, _)| at.0 == part && at.1 < y && from.is_none_or(|f| at.1 >= f)).max_by_key(|(at, _)| at.1)?.1;
        nearest.read.iter().max_by(|a, b| a.1.total_cmp(&b.1)).map(|r| r.0.as_str())
    }
}

impl Spot {
    pub fn down(self, y: i32) -> Self {
        Self { y: self.y + y, ..self }
    }
}

/// Whether two keys can be the same name, with some letters misread or one of them cut off. Another
/// word in the middle makes it another name: "Eyeshadow Detail Gloss" isn't "Eyeshadow Gloss".
fn alike(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let (short, long) = if a.len() < b.len() { (&a, &b) } else { (&b, &a) };
    if short.len() * 2 >= long.len() && (long.starts_with(short) || long.ends_with(short)) {
        return true;
    }
    if long.len() - short.len() > 3 {
        return false;
    }
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut corner = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let changed = corner + (x != y) as usize;
            corner = row[j + 1];
            row[j + 1] = changed.min(corner + 1).min(row[j] + 1);
        }
    }
    row[b.len()] * 100 <= long.len() * 35
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A made-up page of 30 settings, 74 apart, scrolled down by this much.
    fn view(scrolled: i32) -> Panel {
        let mut gray = Gray { w: 1920, h: 1080, data: vec![5; 1920 * 1080] };
        let mut names = Vec::new();
        for i in 0..30 {
            let y = TOP + 20 + i * 74 - scrolled;
            for dy in 0..45 {
                if !(TOP..BOTTOM).contains(&(y + dy)) {
                    continue;
                }
                let row = &mut gray.data[((y + dy) as usize) * 1920 + 1920 - PANEL as usize..];
                match dy {
                    // Its name: some strokes that are different for each.
                    0..16 => (0..30).filter(|s| (i * 7919 + s * 104729) % 97 % 3 == 0).for_each(|s| {
                        row[s as usize * 4..s as usize * 4 + 3].fill(150);
                    }),
                    // Its bar, the same for all.
                    26..38 => row[24..330].fill(90),
                    _ => {}
                }
            }
            if y > TOP && y + 16 < BOTTOM {
                names.push((format!("Setting {i}"), y));
            }
        }
        Panel::new(&gray, TOP, names, Vec::new())
    }

    fn gaps(scrolled: &[i32]) -> Vec<String> {
        let mut views = Views::default();
        for &s in scrolled {
            views.add(&view(s));
        }
        views.gaps().map(Into::into).collect()
    }

    #[test]
    fn a_skipped_part_is_noticed_until_it_was_seen() {
        assert!(gaps(&[0, 300, 900, 1400, 900]).is_empty());
        assert_eq!(gaps(&[0, 300, 1100]), ["between \"Setting 4\" and \"Setting 15\""]);
        assert_eq!(gaps(&[1100, 1100, 0]).len(), 1, "scrolling up");
        assert_eq!(gaps(&[0, 740, 1480]).len(), 2);
        assert_eq!(gaps(&[0, 740, 1480, 400]).len(), 1);
        assert!(gaps(&[0, 740, 1480, 400, 1100]).is_empty());
    }

    #[test]
    fn a_color_picker_is_told_by_its_code() {
        // Two views that only share a part without a name.
        let picker = |scrolled: i32, code: &str| {
            let mut p = view(scrolled);
            p.names.clear();
            p.codes = vec![(code.into(), 700 - scrolled)];
            p
        };
        assert!(picker(0, "840035").shift(&picker(400, "840035")) == Some(400));
        assert!(picker(0, "840035").shift(&picker(400, "123456")).is_none());
    }

    #[test]
    fn a_misread_name_is_known_by_where_it_is() {
        let mark = |name: &str, y, heading, score| Mark { name: name.into(), y, heading, score };
        let mut views = Views::default();
        let top = views.add(&view(0));
        views.learn(top, &[mark("Eyesnagow Detail", 200, true, 0.85), mark("Lip Gutter \u{3ba}ertection", 500, false, 0.9)]);
        // Far away for now.
        let far = views.add(&view(1100));
        views.learn(far, &[mark("Mouth", 400, true, 0.99)]);
        let top = views.add(&view(300));
        views.learn(top, &[mark("Lip Glitter Reflection", 201, false, 0.99), mark("Lip Width", 274, false, 0.99)]);
        assert_eq!(views.name_at(top.down(199), "Lip Gutter \u{3ba}ertection"), Some("Lip Glitter Reflection"));
        assert_eq!(views.name_at(top.down(199), "Tattoo Design"), None, "something else showed there");
        assert_eq!(views.heading_above(top.down(274)), Some("Eyesnagow Detail"));
        let again = views.add(&view(0));
        views.learn(again, &[mark("Eyeshadow Detail", 200, true, 0.99)]);
        assert_eq!(views.heading_above(top.down(274)), Some("Eyeshadow Detail"));
        // Seeing what's in between puts both parts together.
        let below = far.down(500);
        assert_eq!(views.at(below).0, 1);
        views.add(&view(700));
        assert_eq!(views.at(below), (0, 1600));
        assert_eq!(views.heading_above(below), Some("Mouth"));
        assert!(!alike("eyeshadowdetailgloss", "eyeshadowgloss") && alike("lipgutterkertection", "lipglitterreflection"));
        assert!(!alike("upperlipwidth", "liplength") && !alike("chestsize", "hipsize"));
    }
}
