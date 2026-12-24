//! Collects readings from many frames or pictures into one character's settings.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use anyhow::{Context, Result};
use image::RgbImage;
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

use crate::lists::{ACROSS, Known, Picked, difference, lists_for};
use crate::places::{Place, Places, SavedMenus, numbered};
use crate::names::{self, PIECE};
use crate::outline::{Branch, Leaf};
use crate::reader::{NamedList, Page, Row, Side, Value, key};
use crate::scroll::{Panel, Spot, Views};

const UNKNOWN: &str = "Unknown tab";
pub(crate) const COMMON: &str = "Common";
pub(crate) const GENERAL: &str = "General";
/// Grid positions are measured, so they wobble by a point or so.
const SAME_GRID: i32 = 2;

pub fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Grid { x, y }, Value::Grid { x: x2, y: y2 }) => {
            (x - x2).abs() <= SAME_GRID && (y - y2).abs() <= SAME_GRID
        }
        // H, S and B may still be off screen for one of them.
        (Value::Color { game, web, hsb }, Value::Color { game: g, web: w, hsb: n }) => {
            game == g && web == w && (hsb == n || hsb.is_none() || n.is_none())
        }
        // Two that couldn't be counted may well be different ones.
        (Value::Pick { pick: 0 }, Value::Pick { pick: 0 }) => false,
        _ => a == b,
    }
}

/// H, S and B are below the codes, so they can be missing from one reading of the same color.
fn add_hsb(known: &mut Value, other: &Value) {
    if let (Value::Color { game, web, hsb: hsb @ None }, Value::Color { game: g, web: w, hsb: n }) = (known, other)
        && (&*game, &*web) == (g, w)
    {
        *hsb = *n;
    }
}

#[derive(Clone, Debug)]
pub struct Entry {
    /// Its place in words: "Face / Eyes / Eyebrows".
    pub tab: String,
    pub section: String,
    pub label: String,
    pub value: Value,
    pub check: Option<String>,
    /// For a list of pictures, what the picked one looks like.
    pub picked: Option<Picked>,
    /// For a choice with ticks, everything there is to choose from.
    pub options: Vec<String>,
}

impl std::fmt::Display for Entry {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        for part in [&self.tab, &self.section] {
            if !part.is_empty() {
                write!(f, "{part} / ")?;
            }
        }
        write!(f, "{}: {}", self.label, self.value)?;
        match &self.check {
            Some(why) => write!(f, "   <- CHECK: {why}"),
            None => Ok(()),
        }
    }
}

/// Place, section key and label key.
type Key = (Place, String, String);

/// How a picture was taken.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Frame {
    /// A screenshot. Everything on it counts.
    Alone,
    /// One of a row. What's on it counts once the next one agrees, which leaves out half-scrolled
    /// pages and sliders in motion.
    Live,
    /// Taken while the panel was changing, so there may be no other picture of this. Like `Live`,
    /// but the names on it are known to have gone by.
    Passing,
    /// Taken when the panel had held still for a moment, so it doesn't need another one to agree.
    Held,
}

/// The section a label belongs to, or Many when it's in more than one.
#[derive(Clone)]
enum Under {
    One(String),
    Many,
}

pub struct Session {
    pub items: IndexMap<Key, Entry>,
    tab: String,
    last: HashMap<Key, Value>,
    sections: HashMap<(Place, String), Under>,
    places: Places,
    /// Every setting name that was in view.
    names: IndexMap<Key, String>,
    /// Where they are on their page, and where the ones in `items` are.
    names_at: HashMap<Key, Spot>,
    items_at: HashMap<Key, Spot>,
    last_names: Vec<(Place, String)>,
    /// How each page was scrolled.
    scrolled: IndexMap<Place, Views>,
    last_panel: Option<(Place, Panel)>,
    /// The last place.
    on: Option<Place>,
    /// For how many pictures in a row the last page has shown under another icon.
    late: u32,
    /// Views of a place that were known from another one.
    suspects: Vec<(Place, usize)>,
    /// What the character looks like, by tab.
    views: IndexMap<&'static str, View>,
    last_view: Option<(&'static str, RgbImage)>,
    /// The lists of pictures seen so far.
    lists: Vec<Seen>,
    /// Scrolled pages of lists that couldn't be placed yet, with where they are.
    loose: Vec<(Place, NamedList)>,
    /// What was read with half a name.
    pieces: IndexMap<Key, Entry>,
}

struct View {
    picture: RgbImage,
    /// The camera wasn't moving.
    steady: bool,
    /// From the front. Some pages of Body Shape turn the character around.
    front: bool,
}

/// Which preview a place belongs to. Face and Style have the same camera, except that it goes
/// to the body part on Style's page of tattoos.
fn view_of(on: &Place) -> Option<&'static str> {
    match (on.tab.as_str(), on.icon, on.small) {
        ("Style", Some(5), Some(0)) => None,
        ("Face" | "Style", ..) => Some("Face"),
        ("Hair", ..) => Some("Hair"),
        ("Body Shape", ..) => Some("Body Shape"),
        _ => None,
    }
}

/// Whether the game has a setting with this name on this page.
fn is_known(k: &Key) -> bool {
    names::on(&k.0).is_some_and(|n| n.section(&k.2).is_some())
}

fn one_letter_off(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let start = a.iter().zip(&b).take_while(|(a, b)| a == b).count();
    let end = a.iter().rev().zip(b.iter().rev()).take_while(|(a, b)| a == b).count();
    a.len().abs_diff(b.len()) <= 1 && a.len().max(b.len()) <= start + end + 1
}

/// Two pictures of a character that's only breathing.
fn steady(a: &RgbImage, b: &RgbImage) -> bool {
    if a.dimensions() != b.dimensions() {
        return false; // the window was resized
    }
    let small = |i: &RgbImage| crate::cv::resize(i, 84, 87).into_raw();
    difference(&small(a), &small(b)) < 4.0
}

fn skipped(gap: &str) -> String {
    format!("{SKIPPED} {gap}").trim_end().to_string()
}

struct Seen {
    on: Place,
    label: String,
    section: Option<String>,
    known: Known,
}

const LOOSE_KEPT: usize = 40;
const NO_VALUE: &str = "its name was in view, but its value wasn't: scroll until all of it shows";
const SKIPPED: &str = "a part of this page was scrolled past too fast to read: scroll slowly";
const NOT_SEEN: &str = "never in view, so scroll down to the bottom of the page";
const NOT_OPENED: &str = "nothing was read on this page: open it too";
const NO_HSB: &str = "H, S and B were out of view";
const NOT_COUNTED: &str = "its number isn't known: scroll the list to the top, then slowly down to it";

/// The game doesn't show a name for the lists that fill the whole panel.
fn nameless_list(on: &Place) -> &'static str {
    match (on.tab.as_str(), on.icon) {
        ("Face" | "Style", Some(0)) => "Preset",
        ("Hair", Some(0)) => "Hairstyle",
        _ => "Options",
    }
}

/// The same option, by its looks.
fn same_look(a: &Option<Picked>, b: &Option<Picked>) -> bool {
    match (a.as_ref().and_then(|a| a.sketch.as_ref()), b.as_ref().and_then(|b| b.sketch.as_ref())) {
        (Some(a), Some(b)) => difference(a, b) < 6.0,
        _ => false,
    }
}

impl Default for Session {
    fn default() -> Self {
        Self {
            items: IndexMap::new(),
            tab: UNKNOWN.into(),
            last: HashMap::new(),
            sections: HashMap::new(),
            places: Places::default(),
            names: IndexMap::new(),
            names_at: HashMap::new(),
            items_at: HashMap::new(),
            last_names: Vec::new(),
            scrolled: IndexMap::new(),
            last_panel: None,
            on: None,
            late: 0,
            suspects: Vec::new(),
            views: IndexMap::new(),
            last_view: None,
            lists: Vec::new(),
            loose: Vec::new(),
            pieces: IndexMap::new(),
        }
    }
}

impl Session {
    /// Takes in one picture. Returns what's new.
    pub fn add(&mut self, page: &Page, frame: Frame) -> Vec<Entry> {
        let twice = matches!(frame, Frame::Live | Frame::Passing);
        if let Some(tab) = &page.tab {
            if self.tab == UNKNOWN {
                self.name_unknown_tab(tab);
            }
            // Its name can be hidden behind hair for a frame, so the last one is kept.
            self.tab = tab.clone();
        }
        let tab = self.tab.clone();
        if tab == "Preset" {
            self.last.clear();
            return Vec::new(); // the game doesn't show which one a character was made from
        }
        let on = self.places.visit(&tab, page);
        if [&page.column, &page.row].into_iter().flatten().any(|m| m.tip.is_some()) {
            // It may have named the place of what's known already.
            for (k, e) in &mut self.items {
                e.tab = self.places.path(&k.0);
            }
        }
        let on = match on {
            Some(on) => on,
            None if frame != Frame::Alone => return Vec::new(), // the next frame will tell
            None => Place::tab(&tab),
        };
        let Some(on) = self.sure_place(on, page, frame) else { return Vec::new() };
        if frame != Frame::Alone && self.is_late(&on, page, frame) {
            return Vec::new();
        }
        self.look_at(&on, page);
        let names = names::on(&on);
        let corrected = names.map(|n| n.correct(page));
        let page = corrected.as_ref().unwrap_or(page);
        let passing = frame == Frame::Passing;
        let top = self.note_scrolling(&on, page, twice);
        if frame != Frame::Alone
            && let Some(top) = top
        {
            self.drop_strays(&on, page, top);
        }
        self.note_names(&on, page, twice && !passing, top);
        self.on = Some(on.clone());
        let mut rows = page.rows.clone();
        rows.extend(self.read_lists(&on, page));
        rows.sort_by_key(|r| r.y);
        let mut spots = HashMap::new();
        for r in rows.iter_mut().filter(|r| r.side == Side::Right) {
            let Some((top, views)) = top.zip(self.scrolled.get(&on)) else { break };
            let list = matches!(r.value, Value::Pick { .. });
            let mark = || page.marks.iter().find(|m| key(&m.name) == key(&r.label)).map(|m| m.y);
            let y = if list { mark().unwrap_or(r.y) } else { r.text.y1 as i32 };
            let spot = top.down(y);
            // Lists can take each other's place, like the tattoos of each body part.
            let known = names.is_some_and(|n| n.section(&key(&r.label)).is_some());
            if !list && !known && let Some(name) = views.name_at(spot, &r.label) {
                r.label = name.to_string();
            }
            r.section = views.heading_in(top, &page.marks, y, r.section.as_deref());
            spots.insert((r.y, key(&r.label)), spot);
        }
        self.carry_sections(&on, &mut rows);
        for r in rows.iter_mut().filter(|r| r.side == Side::Right) {
            if let Some(section) = names.and_then(|n| n.section(&key(&r.label))) {
                r.section = Some(section.to_string()).filter(|s| !s.is_empty());
            }
        }

        let mut now: IndexMap<Key, Row> = IndexMap::new();
        let mut found_at = HashMap::new();
        for r in rows {
            let label = key(&r.label);
            let k = match r.side {
                Side::Left => (Place::tab(COMMON), String::new(), label),
                Side::Right => (on.clone(), key(r.section.as_deref().unwrap_or("")), label),
            };
            if let (Side::Right, Some(section)) = (r.side, &r.section) {
                let under =
                    self.sections.entry((on.clone(), k.2.clone())).or_insert_with(|| Under::One(section.clone()));
                if matches!(under, Under::One(s) if key(s) != key(section)) {
                    *under = Under::Many;
                }
            }
            if let Some(spot) = spots.get(&(r.y, k.2.clone())) {
                found_at.insert(k.clone(), *spot);
            }
            now.insert(k, r);
        }

        let mut new = Vec::new();
        for (at, (k, r)) in now.iter().enumerate() {
            let uncounted = r.value == Value::Pick { pick: 0 };
            if twice && !self.last.get(k).is_some_and(|v| same(v, &r.value) || uncounted && *v == r.value) {
                continue;
            }
            let entry = Entry {
                tab: self.places.path(&k.0),
                section: r.section.clone().unwrap_or_default(),
                label: r.label.clone(),
                value: r.value.clone(),
                check: r.check.clone(),
                picked: r.picked.clone(),
                options: r.options.clone(),
            };
            if r.check.as_deref() == Some(PIECE) {
                self.pieces.insert(k.clone(), entry);
                continue;
            }
            if let Some(old) = self.items.get_mut(k) {
                if uncounted && same_look(&old.picked, &r.picked) {
                    continue; // still the one that's known already
                }
                if old.value == r.value && !uncounted {
                    // Keep the picture with the least of the mouse pointer on it.
                    let sparkle = |p: &Option<Picked>| p.as_ref().map_or(u32::MAX, |p| p.sparkle);
                    if sparkle(&r.picked) < sparkle(&old.picked) {
                        old.picked.clone_from(&r.picked);
                    }
                }
                if r.check.is_none() {
                    add_hsb(&mut old.value, &r.value);
                }
                if same(&old.value, &r.value) && (old.check.is_none() || r.check.is_some()) {
                    continue;
                }
                // A measured value never replaces a properly read one.
                if old.check.is_none() && r.check.as_ref().is_some_and(|c| c.contains("unreadable")) {
                    continue;
                }
            }
            if self.items.contains_key(k) {
                self.items.insert(k.clone(), entry.clone());
            } else {
                // Next to its neighbors on screen, as something may have covered it until now.
                let known = |(n, _): (&Key, &Row)| if n.0 == k.0 { self.items.get_index_of(n) } else { None };
                let before = now.iter().skip(at + 1).find_map(known);
                let after = || now.iter().take(at).rev().find_map(known).map(|i| i + 1);
                let i = before.or_else(after).unwrap_or(self.items.len());
                self.items.shift_insert(i, k.clone(), entry.clone());
            }
            new.push(entry);
            if is_known(k) {
                // Read under another heading before its tab was known. There's only one on the page.
                self.items.retain(|i, _| i == k || (&i.0, &i.2) != (&k.0, &k.2) || i.1.is_empty());
            }
            if !k.1.is_empty() {
                // The same slider first seen without its heading.
                if let Some(before) = self.items.shift_remove(&(k.0.clone(), String::new(), k.2.clone())) {
                    self.items.entry(k.clone()).and_modify(|e| add_hsb(&mut e.value, &before.value));
                }
            }
        }
        for (k, spot) in found_at {
            if self.items.contains_key(&k) {
                self.items_at.entry(k).or_insert(spot);
            }
        }
        self.correct_names(&on);
        self.last = now.into_iter().map(|(k, r)| (k, r.value)).collect();
        new
    }

    /// Whether at least half of the names on a page have been seen on this place.
    fn mostly_known(&self, on: &Place, page: &Page) -> bool {
        let seen = |n: &str| self.names.keys().any(|k| k.0 == *on && k.2 == key(n));
        page.names.iter().filter(|n| seen(&n.0)).count() * 2 >= page.names.len()
    }

    fn note_names(&mut self, on: &Place, page: &Page, twice: bool, top: Option<Spot>) {
        let presets = |n: &&(String, i32)| {
            on.tab != "Body Shape" || !page.lists.iter().any(|l| l.label.as_ref().is_some_and(|l| key(l) == key(&n.0)))
        };
        let mut now = Vec::new();
        for (name, y) in page.names.iter().filter(presets) {
            let spot = top.map(|t| t.down(*y));
            let known = names::on(on).and_then(|n| n.section(&key(name)));
            let heading = || top.and_then(|t| self.scrolled.get(on)?.heading_in(t, &page.marks, *y, None));
            let heading = known.map(Into::into).or_else(heading);
            let last = (on.clone(), key(name));
            if !twice || self.last_names.contains(&last) {
                let k = (on.clone(), key(heading.as_deref().unwrap_or("")), last.1.clone());
                if let Some(spot) = spot {
                    self.names_at.entry(k.clone()).or_insert(spot);
                    // Seen before without knowing where it is.
                    let unplaced = (on.clone(), String::new(), last.1.clone());
                    if unplaced != k && !self.names_at.contains_key(&unplaced) {
                        self.names.shift_remove(&unplaced);
                    }
                }
                self.names.entry(k).or_insert_with(|| name.clone());
            }
            now.push(last);
        }
        self.last_names = now;
    }

    /// Right after a click on an icon, the old page can still show under the new one.
    fn is_late(&mut self, on: &Place, page: &Page, frame: Frame) -> bool {
        let times = |place: &Place| self.known_on(place, page).iter().map(|s| s.1).sum::<u32>();
        let old = self.on.as_ref().filter(|o| *o != on);
        let shown = old.is_some_and(|old| {
            let still = || self.last_panel.as_ref().is_some_and(|(p, before)| p == old && before.fits(&page.panel, 0));
            let before = times(old);
            before > times(on) && (before > 1 || still()) || frame == Frame::Passing && self.mostly_known(old, page)
        });
        // It never takes this long, so then the two pages do look alike.
        const LONG: u32 = 6;
        self.late = if shown { self.late + 1 } else { 0 };
        shown && self.late <= LONG
    }

    /// The views of a place that show some of what this page shows, and how often each was seen.
    fn known_on(&self, place: &Place, page: &Page) -> Vec<(usize, u32)> {
        self.scrolled.get(place).map(|v| v.sightings(&page.panel)).unwrap_or_default()
    }

    /// An old page that was saved under another icon after all is taken away there.
    fn drop_strays(&mut self, on: &Place, page: &Page, top: Spot) {
        let mut strays = Vec::new();
        // One that's known from another page, and nothing on this page connects to it.
        self.suspects.retain(|(place, view)| {
            let stray = place == on && self.scrolled[on].apart(*view, top);
            if stray {
                strays.push((place.clone(), *view));
            }
            !stray
        });
        // Pages without names are the long lists of pictures, which take long to compare.
        if !page.panel.names.is_empty() {
            let here: u32 = self.known_on(on, page).iter().map(|s| s.1).sum();
            let mut elsewhere = false;
            for place in self.scrolled.keys().filter(|p| *p != on) {
                for (view, times) in self.known_on(place, page) {
                    elsewhere = true;
                    // Seen more often here, so this is where it belongs.
                    if times < here {
                        strays.push((place.clone(), view));
                    }
                }
            }
            let suspect = (on.clone(), top.view);
            if elsewhere && here == 1 && !self.suspects.contains(&suspect) {
                self.suspects.push(suspect);
            }
        }
        for (place, view) in strays {
            let Some(views) = self.scrolled.get_mut(&place) else { continue };
            let names: Vec<String> = views.forget(view).iter().map(|n| key(n)).collect();
            let stray = |k: &Key, at: &HashMap<Key, Spot>| {
                k.0 == place && at.get(k).map_or(names.contains(&k.2), |s| s.view == view)
            };
            self.items.retain(|k, _| !stray(k, &self.items_at));
            self.names.retain(|k, _| !stray(k, &self.names_at));
            self.items_at.retain(|k, _| self.items.contains_key(k));
            self.names_at.retain(|k, _| self.names.contains_key(k));
            self.lists.retain(|l| l.on != place || !names.contains(&key(&l.label)));
            self.suspects.retain(|s| *s != (place.clone(), view));
        }
    }

    /// Now and then the row of small icons can't be made out, and it would look like a page
    /// that doesn't exist. Then it's still the last page if that shows some of the same.
    fn sure_place(&self, on: Place, page: &Page, frame: Frame) -> Option<Place> {
        if !self.places.leads_on(&on) {
            return Some(on);
        }
        let last = self.last_panel.as_ref().filter(|(last, before)| {
            last.tab == on.tab
                && on.icon.is_none_or(|i| last.icon == Some(i))
                && *last != on
                && before.shift(&page.panel).is_some()
        });
        last.map(|l| l.0.clone()).or((frame == Frame::Alone).then_some(on))
    }

    /// Finds out how the page is scrolled. Gives where on the page the top of this view is.
    fn note_scrolling(&mut self, on: &Place, page: &Page, twice: bool) -> Option<Spot> {
        let presets = on.tab == "Body Shape" && page.rows.iter().all(|r| r.side == Side::Left);
        if presets || page.panel.is_empty() || !page.lists.iter().all(|l| l.list.loaded()) {
            self.last_panel = None;
            return None;
        }
        let still = || self.last_panel.as_ref().is_some_and(|(o, p)| o == on && p.fits(&page.panel, 0));
        let read = |n: &(String, i32)| self.items.keys().any(|k| k.0 == *on && k.2 == key(&n.0));
        let sure = !twice || still() || !page.names.is_empty() && page.names.iter().all(read);
        self.last_panel = Some((on.clone(), page.panel.clone()));
        if let Some(before) = self.on.as_ref().filter(|o| *o != on).and_then(|o| self.scrolled.get_mut(o)) {
            before.leave();
        }
        let views = self.scrolled.entry(on.clone()).or_default();
        if !sure {
            return views.find(&page.panel);
        }
        let top = views.add(&page.panel);
        views.learn(top, &page.marks);
        Some(top)
    }

    /// A name can be misread, or its heading may not be known yet. Once that spot on the page is
    /// read better, what was read there moves to its right name.
    fn correct_names(&mut self, on: &Place) {
        let Some(views) = self.scrolled.get(on) else { return };
        let better = |k: &Key, name: &str, section: &str, spot: Option<&Spot>, list: bool| {
            if is_known(k) {
                return None;
            }
            let spot = *spot?;
            let name = views.name_at(spot, name).filter(|_| !list).unwrap_or(name).to_string();
            let section = views.heading_above(spot).unwrap_or(section).to_string();
            let to = (k.0.clone(), key(&section), key(&name));
            (to != *k).then_some((to, name, section))
        };
        let on_page = |k: &&Key| k.0 == *on;
        let list = |k: &Key| self.items.get(k).is_some_and(|e| matches!(e.value, Value::Pick { .. }));
        let is_list = |name: &str| self.items.iter().any(|(k, _)| k.0 == *on && k.2 == key(name) && list(k));
        let names: Vec<_> = self.names.keys().filter(on_page).cloned().collect();
        let names: Vec<_> = names
            .into_iter()
            .filter_map(|k| {
                let name = &self.names[&k];
                let lists = is_list(name) || self.lists.iter().any(|l| l.on == *on && key(&l.label) == k.2);
                let to = better(&k, name, &k.1, self.names_at.get(&k), lists)?;
                Some((k, to))
            })
            .collect();
        let items: Vec<_> = self.items.keys().filter(on_page).cloned().collect();
        let items: Vec<_> = items
            .into_iter()
            .filter_map(|k| {
                let e = &self.items[&k];
                let to = better(&k, &e.label, &e.section, self.items_at.get(&k), list(&k))?;
                Some((k, to))
            })
            .collect();
        for (from, (to, name, _)) in names {
            self.names.shift_remove(&from);
            self.names.entry(to.clone()).or_insert(name);
            if let Some(spot) = self.names_at.remove(&from) {
                self.names_at.entry(to).or_insert(spot);
            }
        }
        for (from, (to, label, section)) in items {
            let Some((at, _, e)) = self.items.shift_remove_full(&from) else { continue };
            let spot = self.items_at.remove(&from);
            if let Some(known) = self.items.get_mut(&to).filter(|_| e.check.is_none()) {
                add_hsb(&mut known.value, &e.value);
            }
            let known = self.items.get(&to);
            // Two values, so it's another setting after all.
            if known.is_some_and(|old| !same(&old.value, &e.value) && old.check.is_none() && e.check.is_none()) {
                self.items.shift_insert(at, from.clone(), e);
                self.items_at.extend(spot.map(|s| (from, s)));
                continue;
            }
            if known.is_some_and(|old| old.check.is_none() || e.check.is_some()) {
                continue;
            }
            let e = Entry { label, section, ..e };
            if known.is_some() {
                self.items.insert(to.clone(), e);
            } else {
                self.items.shift_insert(at, to.clone(), e);
            }
            if let Some(spot) = spot {
                self.items_at.entry(to).or_insert(spot);
            }
        }
    }

    /// The pages that were scrolled too fast to see everything.
    fn skipped(&self) -> impl Iterator<Item = String> {
        self.scrolled
            .iter()
            .flat_map(|(on, views)| views.gaps().map(|gap| format!("{}: {}", self.places.path(on), skipped(gap))))
    }

    /// The settings whose name was in view but whose value never was.
    fn without_value(&self) -> Vec<(&Key, &String)> {
        // A name with a letter missing was cut off or covered, and is known in full.
        let same = |known: &str, seen: &str| {
            known == seen
                || (known.ends_with(seen) || known.starts_with(seen)) && seen.len() * 5 >= known.len() * 4
                || one_letter_off(known, seen)
        };
        let there = |k: &Key, at: Option<&Spot>| match self.scrolled.get(&k.0) {
            Some(views) => views.maybe_same(at.copied(), self.names_at.get(k).copied()),
            None => true,
        };
        let read = |n: &Key| {
            // There's only one with this name on the page.
            is_known(n) && self.items.keys().any(|k| k.0 == n.0 && k.2 == n.2)
                || self.items.keys().any(|k| k.0 == n.0 && same(&k.2, &n.2) && there(n, self.items_at.get(k)))
        };
        let longer = |n: &Key| {
            let better = |k: &Key| k.0 == n.0 && k.2.len() > n.2.len() && same(&k.2, &n.2);
            self.names.keys().any(|k| better(k) && there(n, self.names_at.get(k)))
        };
        self.names.iter().filter(|(k, _)| !read(k) && !longer(k) && !self.is_of_another_page(k)).collect()
    }

    /// Whether a name was only left from another page, in a picture taken while the game was still
    /// changing the panel. No setting is on two pages, so where its value was read is where it is.
    /// Only the exact name counts: Lip Size and Hip Size are two settings.
    fn is_of_another_page(&self, k: &Key) -> bool {
        let mut read = self.items.keys().filter(|i| i.2 == k.2).peekable();
        read.peek().is_some() && read.all(|i| i.0 != k.0)
    }

    /// The settings that a page always has and that were never seen on it, as (page, heading, name).
    fn unseen(&self) -> Vec<(Key, &'static str)> {
        let everywhere = self.items.keys().map(|k| k.2.as_str()).collect();
        let named: HashSet<&Key> = self.without_value().into_iter().map(|n| n.0).collect();
        let mut places: Vec<&Place> = self.items.keys().map(|k| &k.0).collect();
        places.sort_by_key(|p| self.places.order(p));
        places.dedup();
        let mut out = Vec::new();
        for place in places {
            let Some(names) = names::on(place) else { continue };
            let here: Vec<_> = self.items.iter().filter(|i| i.0.0 == *place).map(|(k, e)| (k.2.as_str(), &e.value)).collect();
            for name in names.unseen(&here, &everywhere) {
                let label = key(name);
                let k = (place.clone(), key(names.section(&label).unwrap_or("")), label);
                // Without its list, it does nothing in the game either.
                if !named.iter().any(|n| (&n.0, &n.2) == (&k.0, &k.2)) && !self.is_unused(&k) {
                    out.push((k, name));
                }
            }
        }
        out
    }

    /// The same, one line for each page.
    fn never_seen(&self) -> Vec<String> {
        let mut pages: IndexMap<Place, Vec<&str>> = IndexMap::new();
        for (k, name) in self.unseen() {
            pages.entry(k.0).or_default().push(name);
        }
        pages.iter().map(|(p, names)| format!("{}: {NOT_SEEN}: {}", self.places.path(p), names.join(", "))).collect()
    }

    /// What was read with half a name, and isn't one of the settings on its page read once more.
    fn lost_pieces(&self) -> impl Iterator<Item = (&Key, &Entry)> {
        let read = |k: &Key, e: &Entry| self.items.iter().any(|(i, known)| i.0 == k.0 && same(&known.value, &e.value));
        self.pieces.iter().filter(move |(k, e)| !read(k, e))
    }

    fn unnamed(&self) -> impl Iterator<Item = String> {
        self.lost_pieces().map(|(k, e)| format!("{} / \"{}\", {}: {PIECE}", self.places.path(&k.0), e.label, e.value))
    }

    /// The same, as "Place / name".
    fn named_without_value(&self) -> impl Iterator<Item = String> {
        self.without_value().into_iter().map(|(k, name)| format!("{} / {name}: {NO_VALUE}", self.places.path(&k.0)))
    }

    /// The pages behind small icons that were never opened, next to one that was. The game shows only
    /// one of them after a click on the icon beside the panel, so they're easily forgotten.
    fn not_opened(&self) -> impl Iterator<Item = String> {
        let named = self.names.keys().filter(|k| !self.is_of_another_page(k));
        let shown: HashSet<&Place> = self.items.keys().chain(named).map(|k| &k.0).collect();
        let read = |p: &Place| shown.contains(p);
        let mut pages = self.places.pages();
        pages.sort_by_key(|p| self.places.order(p));
        let opened: Vec<_> = pages.iter().filter(|p| p.small.is_some() && read(p)).cloned().collect();
        let beside = move |p: &Place| opened.iter().any(|o| (&o.tab, o.icon) == (&p.tab, p.icon) && o.small != p.small);
        let forgotten: Vec<_> = pages.into_iter().filter(|p| p.small.is_some() && !read(p) && beside(p)).collect();
        forgotten.into_iter().map(|p| format!("{}: {NOT_OPENED}", self.places.path(&p)))
    }

    /// Whether a setting does nothing, as its list is set to none.
    fn is_unused(&self, k: &Key) -> bool {
        let none = |list: &&str| {
            let mut lists = self.items.iter().filter(|(l, _)| l.0 == k.0 && l.2 == **list).peekable();
            lists.peek().is_some() && lists.all(|(_, e)| e.picked.as_ref().is_some_and(Picked::is_none))
        };
        let lists = if k.0.tab == "Style" { lists_for(&k.2) } else { &[] };
        !lists.is_empty() && lists.iter().all(none)
    }

    /// Everything that was read and everything that's missing, the way the game has it.
    pub fn outline(&self) -> Branch {
        type Line<'a> = (Option<(usize, i32)>, &'a str, Leaf);
        let mut pages: HashMap<Place, Vec<Line>> = HashMap::new();
        let at = |k: &Key, at: &HashMap<Key, Spot>| Some(self.scrolled.get(&k.0)?.at(*at.get(k)?));
        for (k, e) in &self.items {
            let hsb = matches!(e.value, Value::Color { hsb: None, .. }).then(|| NO_HSB.to_string());
            let none = e.picked.as_ref().is_some_and(Picked::is_none);
            let value = Some(if none { "none".to_string() } else { e.value.to_string() });
            let doubt = e.check.clone().or(hsb);
            let leaf = Leaf { name: e.label.clone(), value, doubt, unused: self.is_unused(k) };
            pages.entry(k.0.clone()).or_default().push((at(k, &self.items_at), &e.section, leaf));
        }
        for (k, name) in self.without_value() {
            let section = self.names_at.get(k).and_then(|s| self.scrolled.get(&k.0)?.heading_above(*s));
            let leaf = Leaf { name: name.clone(), value: None, doubt: Some(NO_VALUE.into()), unused: false };
            pages.entry(k.0.clone()).or_default().push((at(k, &self.names_at), section.unwrap_or(""), leaf));
        }
        for (k, name) in self.unseen() {
            let section = names::on(&k.0).and_then(|n| n.section(&k.2)).unwrap_or("");
            let leaf = Leaf { name: name.into(), value: None, doubt: Some(NOT_SEEN.into()), unused: false };
            pages.entry(k.0).or_default().push((None, section, leaf));
        }
        for (k, e) in self.lost_pieces() {
            let leaf = Leaf { name: e.label.clone(), value: Some(e.value.to_string()), doubt: e.check.clone(), unused: false };
            pages.entry(k.0.clone()).or_default().push((None, &e.section, leaf));
        }
        let mut places: Vec<Place> = pages.keys().chain(self.scrolled.keys()).cloned().collect();
        places.extend(self.places.pages());
        places.sort_by_key(|p| self.places.order(p));
        places.dedup();
        let mut root = Branch::default();
        for p in places {
            let page = root.at(self.places.names_to(&p));
            page.open_now = self.on.as_ref() == Some(&p);
            page.skipped = self.scrolled.get(&p).into_iter().flat_map(|v| v.gaps()).map(skipped).collect();
            let mut lines = pages.remove(&p).unwrap_or_default();
            // What has no known spot stays behind the one before it.
            let mut before = (0, 0);
            for l in &mut lines {
                before = *l.0.get_or_insert(before);
            }
            lines.sort_by_key(|l| l.0);
            if let Some(names) = names::on(&p) {
                // What isn't known stays behind the one before it, again.
                let mut before = 0;
                let mut placed = Vec::new();
                for l in lines {
                    before = names.index(&key(&l.2.name)).unwrap_or(before);
                    placed.push((before, l));
                }
                placed.sort_by_key(|l| l.0);
                lines = placed.into_iter().map(|l| l.1).collect();
            }
            for (_, section, leaf) in lines {
                // Some pages have one heading, the same as their name.
                let own = section.is_empty() || key(section) == key(&page.name);
                let to = if own { &mut *page } else { page.at([section.to_string()]) };
                to.leaves.push(leaf);
            }
        }
        root
    }

    /// What may have been cut off, or needs a look for another reason. Empty when all is well.
    pub fn warnings(&self) -> Vec<String> {
        let mut out: Vec<String> = self.not_opened().chain(self.skipped()).collect();
        out.extend(self.never_seen());
        out.extend(self.named_without_value());
        out.extend(self.unnamed());
        for e in self.items.values() {
            let name = [&e.tab, &e.section, &e.label].into_iter().filter(|p| !p.is_empty());
            let name = name.map(String::as_str).collect::<Vec<_>>().join(" / ");
            if let Some(why) = &e.check {
                out.push(format!("{name}: {why}"));
            } else if matches!(e.value, Value::Color { hsb: None, .. }) {
                out.push(format!("{name}: {NO_HSB}"));
            }
        }
        out
    }

    /// Keeps the last picture of the character in which the camera had stopped.
    fn look_at(&mut self, on: &Place, page: &Page) {
        let (Some(which), Some(now)) = (view_of(on), &page.view) else {
            self.last_view = None;
            return;
        };
        let steady = self.last_view.as_ref().is_some_and(|(w, before)| *w == which && steady(before, now));
        let front = which != "Body Shape" || on.icon.is_none_or(|i| i < 2);
        if self.views.get(which).is_none_or(|v| (front, steady) >= (v.front, v.steady)) {
            self.views.insert(which, View { picture: now.clone(), steady, front });
        }
        self.last_view = Some((which, now.clone()));
    }

    /// Works out the number of what's picked in each list on the page.
    fn read_lists(&mut self, on: &Place, page: &Page) -> Vec<Row> {
        let mut out = Vec::new();
        if on.tab == "Body Shape" {
            return out; // its only list is the presets, which are left out on purpose
        }
        for named in &page.lists {
            let found = self.place(on, named).or_else(|| {
                let label = match &named.label {
                    Some(label) => label.clone(),
                    None if named.list.at_top && page.only_list => nameless_list(on).to_string(),
                    None => return None,
                };
                let same = |s: &Seen| s.on == *on && key(&s.label) == key(&label) && s.section == named.section;
                let i = self.lists.iter().position(same).unwrap_or_else(|| {
                    let (on, section) = (on.clone(), named.section.clone());
                    self.lists.push(Seen { on, label, section, known: Known::default() });
                    self.lists.len() - 1
                });
                Some((i, 0))
            });
            let Some((i, start)) = found else {
                if let (Some(p), true) = (&named.list.picked, page.only_list) {
                    let mut row = Row::of_list(nameless_list(on), None, 0, named.list.y, p.clone());
                    row.check = Some(NOT_COUNTED.into());
                    out.push(row);
                }
                if self.loose.len() == LOOSE_KEPT {
                    self.loose.remove(0);
                }
                self.loose.push((on.clone(), named.clone()));
                continue;
            };
            self.lists[i].known.learn(&named.list, start);
            if let Some(p) = &named.list.picked {
                let pick = ((start + p.row) * ACROSS + p.column + 1) as u32;
                let seen = &self.lists[i];
                out.push(Row::of_list(&seen.label, seen.section.clone(), pick, named.list.y, p.clone()));
            }
            self.place_loose();
        }
        out
    }

    /// Which list this is and how many rows down it's scrolled, going by its pictures.
    fn place(&self, on: &Place, named: &NamedList) -> Option<(usize, usize)> {
        if named.label.is_some() {
            return None; // its name says which, and its first row is on screen
        }
        let mut list = named.list.clone();
        list.at_top = false;
        let lists = self.lists.iter().enumerate().filter(|(_, s)| s.on == *on);
        lists.filter_map(|(i, s)| Some((i, s.known.place(&list)?))).next()
    }

    /// Tries the scrolled pages again now that more of a list is known, and gives what was
    /// picked on them its number.
    fn place_loose(&mut self) {
        while let Some((at, (i, start))) =
            self.loose.iter().enumerate().find_map(|(at, (on, l))| Some((at, self.place(on, l)?)))
        {
            let (on, named) = self.loose.remove(at);
            self.lists[i].known.learn(&named.list, start);
            let Some(p) = named.list.picked else { continue };
            let seen = &self.lists[i];
            let k = (on, key(seen.section.as_deref().unwrap_or("")), key(&seen.label));
            let pick = ((start + p.row) * ACROSS + p.column + 1) as u32;
            let p = Some(p);
            if let Some(e) = self.items.get_mut(&k)
                && e.value == (Value::Pick { pick: 0 })
                && same_look(&e.picked, &p)
            {
                e.value = Value::Pick { pick };
                e.check = None;
            }
        }
    }

    /// What came before the first tab name could be read belongs to that same tab.
    fn name_unknown_tab(&mut self, tab: &str) {
        self.last_names.clear();
        self.last_panel = None;
        self.on = None;
        self.suspects.clear();
        self.places.rename_tab(UNKNOWN, tab);
        let name = |mut on: Place| {
            if on.tab == UNKNOWN {
                on.tab = tab.to_string();
            }
            on
        };
        self.items = std::mem::take(&mut self.items)
            .into_iter()
            .map(|((on, s, l), mut e)| {
                let on = name(on);
                e.tab = self.places.path(&on);
                ((on, s, l), e)
            })
            .collect();
        self.last = std::mem::take(&mut self.last).into_iter().map(|((on, s, l), v)| ((name(on), s, l), v)).collect();
        self.sections = std::mem::take(&mut self.sections).into_iter().map(|((on, l), u)| ((name(on), l), u)).collect();
        self.names = std::mem::take(&mut self.names).into_iter().map(|((on, s, l), n)| ((name(on), s, l), n)).collect();
        for at in [&mut self.names_at, &mut self.items_at] {
            *at = std::mem::take(at).into_iter().map(|((on, s, l), spot)| ((name(on), s, l), spot)).collect();
        }
        self.scrolled = std::mem::take(&mut self.scrolled).into_iter().map(|(on, v)| (name(on), v)).collect();
        for on in self.lists.iter_mut().map(|s| &mut s.on).chain(self.loose.iter_mut().map(|l| &mut l.0)) {
            *on = name(std::mem::take(on));
        }
    }

    /// Names repeat between sections ("Size"), so a heading that has scrolled off the top is
    /// carried over from the rows that were already under it.
    fn carry_sections(&self, on: &Place, rows: &mut [Row]) {
        let orphan = |r: &Row| r.side == Side::Right && r.section.is_none();
        let own = |r: &Row| match self.sections.get(&(on.clone(), key(&r.label))) {
            Some(Under::One(s)) => Some(s),
            _ => None,
        };
        let mut known: Vec<&String> = rows.iter().filter(|r| orphan(r)).filter_map(own).collect();
        known.sort();
        known.dedup();
        let only = if let [only] = known[..] { Some(only) } else { None };
        for r in rows.iter_mut().filter(|r| orphan(r)) {
            r.section = only.or_else(|| own(r)).cloned();
        }
    }

    pub fn to_look(&self, name: &str) -> Look {
        let mut settings: Settings = IndexMap::new();
        let or_general = |s: &str| if s.is_empty() { GENERAL.to_string() } else { s.to_string() };
        for e in self.items.values() {
            settings
                .entry(e.tab.clone())
                .or_default()
                .entry(or_general(&e.section))
                .or_default()
                .insert(e.label.clone(), e.value.clone());
        }
        let name_of = |e: &Entry| format!("{} / {} / {}", e.tab, or_general(&e.section), e.label);
        let picture =
            |e: &Entry| Some((name_of(e), crate::page::inline_picture(e.picked.as_ref()?.picture.as_ref()?)?));
        let none = self.items.values().filter(|e| e.picked.as_ref().is_some_and(Picked::is_none));
        Look {
            set_to_none: none.map(name_of).collect(),
            pictures: self.items.values().filter_map(picture).collect(),
            options: self
                .items
                .values()
                .filter(|e| !e.options.is_empty())
                .map(|e| (name_of(e), e.options.clone()))
                .collect(),
            previews: self
                .views
                .iter()
                .filter_map(|(tab, v)| Some((tab.to_string(), crate::page::inline_picture(&v.picture)?)))
                .collect(),
            menus: self.places.save(),
            character: name.to_string(),
            saved: chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string(),
            note: "Sliders are the numbers the game shows. x/y pairs are 2D grids: measured, \
                   -100 to 100 from the centre, right and up are positive. \
                   Colors have the game's own code and the web's code for the same color."
                .into(),
            settings,
            check_these: self
                .items
                .values()
                .filter_map(|e| {
                    let why = e.check.as_ref()?;
                    Some(format!("{}: {why}", name_of(e)))
                })
                .chain(self.not_opened())
                .chain(self.skipped())
                .chain(self.never_seen())
                .chain(self.named_without_value())
                .chain(self.unnamed())
                .collect(),
        }
    }

    pub fn to_check(&self) -> usize {
        self.items.values().filter(|e| e.check.is_some()).count()
    }
}

/// Place -> section -> label -> value.
type Settings = IndexMap<String, IndexMap<String, IndexMap<String, Value>>>;

/// A saved character.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Look {
    #[serde(default)]
    pub character: String,
    #[serde(default)]
    pub saved: String,
    #[serde(default)]
    pub note: String,
    pub settings: Settings,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub check_these: Vec<String>,
    /// The lists where the cross is picked, as "Place / section / label".
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub set_to_none: Vec<String>,
    /// "Place / section / label" -> what's picked there, as a data: address.
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub pictures: IndexMap<String, String>,
    /// "Place / section / label" -> what there is to choose from there.
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub options: IndexMap<String, Vec<String>>,
    /// The icons that lead to the places, by the place they're on.
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub menus: SavedMenus,
    /// Tab -> what the character looks like, as a data: address. Only for showing on the page.
    #[serde(skip)]
    pub previews: IndexMap<String, String>,
}

impl Look {
    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path).with_context(|| format!("can't open {}", path.display()))?;
        let text = crate::page::data(&text).unwrap_or(text.trim_start_matches('\u{feff}'));
        serde_json::from_str(text).with_context(|| format!("{} isn't a saved look", path.display()))
    }

    /// Saves a page that looks like the game, or just the values when the name ends in .json.
    pub fn save(&self, path: &Path) -> Result<()> {
        let only_values = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("json"));
        let text = if only_values { serde_json::to_string_pretty(self)? } else { crate::page::write(self)? };
        std::fs::write(path, text).with_context(|| format!("can't write {}", path.display()))
    }

    /// The lists that make a setting do nothing, as all of them are set to none.
    pub fn unused(&self, place: &str, label: &str) -> Option<String> {
        let lists = if place.starts_with("Style / ") { lists_for(&key(label)) } else { &[] };
        let found = |list: &&str| {
            let on_page = self.set_to_none.iter().filter_map(|l| l.strip_prefix(place)?.strip_prefix(" / "));
            on_page.filter_map(|l| l.rsplit(" / ").next()).find(|l| key(l) == **list)
        };
        let names: Option<Vec<&str>> = lists.iter().map(found).collect();
        names.filter(|n| !n.is_empty()).map(|n| n.join(" and "))
    }

    fn flat(&self) -> IndexMap<FlatKey, (String, &Value)> {
        let mut out = IndexMap::new();
        for (t, sections) in &self.settings {
            for (s, labels) in sections {
                for (n, v) in labels {
                    out.insert((numbered(&self.menus, t), key(s), key(n)), (format!("{t} / {s} / {n}"), v));
                }
            }
        }
        out
    }
}

/// Place by number, section key and label key.
type FlatKey = (String, String, String);

/// Lines telling what to change on `have` to match `want`.
pub fn compare(want: &Look, have: &Look) -> Vec<String> {
    // Older files only have the tab, so there the same name anywhere on that tab will do.
    let only_tabs = want.menus.is_empty() || have.menus.is_empty();
    let look = want;
    let (want, have) = (want.flat(), have.flat());
    let tab = |k: &FlatKey| k.0.split('/').nth(1).map(str::to_string);
    let general = key(GENERAL);
    let alike = |a: &FlatKey, b: &FlatKey| {
        let place = a.0 == b.0 || only_tabs && tab(a) == tab(b);
        // A heading that had scrolled away isn't known for every recording.
        let section = a.1 == b.1 || a.1 == general || b.1 == general;
        place && section && a.2 == b.2
    };
    let find = |k: &FlatKey| {
        let mut same = have.iter().filter(|(h, _)| alike(h, k));
        let only = same.next().filter(|_| same.next().is_none())?;
        // It mustn't stand for two different settings either.
        (want.keys().filter(|w| alike(w, only.0)).count() == 1).then_some(only.1)
    };
    let mut change = Vec::new();
    let mut missing = Vec::new();
    let mut unused = Vec::new();
    for (k, (name, v)) in &want {
        let mut parts = name.rsplitn(3, " / ");
        let (label, place) = (parts.next().unwrap_or(""), parts.nth(1).unwrap_or(""));
        let (line, to) = match have.get(k).or_else(|| find(k)) {
            Some((name, old)) if !same(v, old) => (format!("{name}: {old} -> {v}"), &mut change),
            Some(_) => continue,
            None => (format!("{name}: not read on the second character (should be {v})"), &mut missing),
        };
        match look.unused(place, label) {
            Some(lists) => unused.push(format!("{line}   (makes no difference, as {lists} is set to none)")),
            None => to.push(line),
        }
    }
    change.append(&mut missing);
    change.append(&mut unused);
    change
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(tab: Option<&str>, rows: &[(Option<&str>, &str, i32, Option<&str>)]) -> Page {
        let rows = rows.iter().map(|&(s, l, v, c)| Row::made_up(s, l, Value::Number(v), c)).collect();
        Page { rows, tab: tab.map(Into::into), customizing: true, ..Default::default() }
    }

    fn values(s: &Session) -> Vec<String> {
        s.items.values().map(Entry::to_string).collect()
    }

    #[test]
    fn a_value_counts_once_two_frames_agree() {
        let mut s = Session::default();
        for v in [10, 20, 30, 30] {
            s.add(&page(Some("Body Shape"), &[(Some("Body"), "Height", v, None)]), Frame::Live);
        }
        assert_eq!(values(&s), ["Body Shape / Body / Height: 30"]);
    }

    #[test]
    fn a_heading_that_scrolled_away_is_carried_over() {
        let mut s = Session::default();
        s.add(&page(Some("Face"), &[(Some("Eyes"), "Size", 1, None), (Some("Eyes"), "Tilt", 2, None)]), Frame::Alone);
        s.add(
            &page(Some("Face"), &[(None, "Tilt", 2, None), (None, "Depth", 3, None), (Some("Nose"), "Size", 4, None)]),
            Frame::Alone,
        );
        assert_eq!(
            values(&s),
            ["Face / Eyes / Size: 1", "Face / Eyes / Tilt: 2", "Face / Eyes / Depth: 3", "Face / Nose / Size: 4"]
        );
    }

    #[test]
    fn a_row_that_was_covered_goes_where_it_is_on_screen() {
        let mut s = Session::default();
        s.add(&page(Some("Face"), &[(Some("Iris"), "Size", 1, None), (Some("Iris"), "Gloss", 2, None)]), Frame::Alone);
        let rows =
            [(Some("Iris"), "Shape", 3, None), (Some("Iris"), "Size", 1, None), (Some("Iris"), "Depth", 4, None)];
        s.add(&page(Some("Face"), &rows), Frame::Alone);
        let names: Vec<&str> = s.items.values().map(|e| e.label.as_str()).collect();
        assert_eq!(names, ["Shape", "Size", "Depth", "Gloss"]);
    }

    #[test]
    fn body_shape_presets_are_left_out() {
        use crate::lists::{List, ListRow};
        let list = || {
            let picked = Picked { row: 0, column: 2, sketch: None, picture: None, sparkle: 0 };
            let rows = vec![ListRow { options: Default::default() }];
            NamedList { list: List { rows, picked: Some(picked), at_top: true, y: 153, end: 233 }, label: None, section: None }
        };
        let mut s = Session::default();
        for tab in ["Body Shape", "Hair"] {
            s.add(&Page { lists: vec![list()], only_list: true, ..page(Some(tab), &[]) }, Frame::Alone);
        }
        assert_eq!(values(&s), ["Hair / Options: option 3 (row 1, column 3)"]);
        // Also when they're on the same page as the sliders.
        let sliders = page(Some("Body Shape"), &[(Some("Body"), "Height", 5, None)]);
        s.add(&Page { lists: vec![list()], ..sliders }, Frame::Alone);
        assert_eq!(values(&s)[1..], ["Body Shape / Body / Height: 5"]);
    }

    #[test]
    fn a_preview_waits_for_the_camera_to_stop() {
        let shade = |v: u8| Some(RgbImage::from_pixel(84, 87, image::Rgb([v; 3])));
        let mut s = Session::default();
        let mut see = |tab, v| {
            s.add(&Page { view: shade(v), ..page(Some(tab), &[]) }, Frame::Live);
            s.views.iter().map(|(tab, v)| (*tab, v.picture.get_pixel(0, 0)[0])).collect::<Vec<_>>()
        };
        assert_eq!(see("Face", 10), [("Face", 10)]); // better than nothing
        assert_eq!(see("Face", 60), [("Face", 60)]);
        assert_eq!(see("Face", 61), [("Face", 61)]);
        assert_eq!(see("Hair", 90), [("Face", 61), ("Hair", 90)]);
        assert_eq!(see("Style", 120), [("Face", 61), ("Hair", 90)]); // still gliding back
        assert_eq!(see("Style", 121), [("Face", 121), ("Hair", 90)]);
        let tattoos = Place { tab: "Style".into(), icon: Some(5), small: Some(0) };
        assert_eq!(view_of(&tattoos), None);
    }

    #[test]
    fn a_setting_that_was_cut_off_is_warned_about() {
        let game = crate::reader::Rgb([51, 0, 10]);
        let see = |s: &mut Session, names: &[&str], rows: Vec<Row>| {
            let names = names.iter().map(|n| (n.to_string(), 0)).collect();
            let page = Page { names, rows, ..page(Some("Style"), &[]) };
            s.add(&page, Frame::Live);
            s.add(&page, Frame::Live);
            s.warnings()
        };
        let color = |hsb| Row::made_up(None, "Blush Color", Value::Color { game, web: game.to_web(), hsb }, None);
        let shape = || Row::made_up(None, "Blush Shape", Value::Number(8), None);
        let mut s = Session::default();
        // The color picker's name shows at the bottom, but not its codes.
        let got = see(&mut s, &["Blush Shape", "Blush Color"], vec![shape()]);
        assert_eq!(got, [format!("Style / Blush Color: {NO_VALUE}")]);
        assert_eq!(s.to_look("").check_these, got);
        // A cut off name isn't another setting.
        assert_eq!(see(&mut s, &["lush Shape", "Blush Color"], vec![]).len(), 1);
        let got = see(&mut s, &["Blush Color"], vec![color(None)]);
        assert_eq!(got, ["Style / Blush Color: H, S and B were out of view"]);
        assert!(see(&mut s, &["Blush Color"], vec![color(Some(game.hsb()))]).is_empty());
        assert!(!one_letter_off("upperlipwidth", "lowerlipwidth") && one_letter_off("lipsize", "lpsize"));
    }

    #[test]
    fn rows_from_before_the_tab_was_known_move_to_it() {
        let mut s = Session::default();
        s.add(&page(None, &[(Some("Body"), "Height", 5, None)]), Frame::Alone);
        s.add(&page(Some("Body Shape"), &[(Some("Body"), "Height", 5, None)]), Frame::Alone);
        assert_eq!(values(&s), ["Body Shape / Body / Height: 5"]);
    }

    #[test]
    fn a_measured_value_never_replaces_a_read_one() {
        let mut s = Session::default();
        s.add(&page(Some("Face"), &[(Some("Eyes"), "Size", 7, None)]), Frame::Alone);
        s.add(
            &page(Some("Face"), &[(Some("Eyes"), "Size", 8, Some("number unreadable; value measured from the bar"))]),
            Frame::Alone,
        );
        assert_eq!(values(&s), ["Face / Eyes / Size: 7"]);
    }

    #[test]
    fn doubts_are_saved_and_looks_compare() {
        let mut s = Session::default();
        s.add(
            &page(
                Some("Face"),
                &[(Some("Eyes"), "Size", 7, Some("read 7, but the bar looks like 40")), (None, "Tilt", 2, None)],
            ),
            Frame::Alone,
        );
        let want = s.to_look("Alt");
        assert_eq!(want.check_these, ["Face / Eyes / Size: read 7, but the bar looks like 40"]);
        let mut have: Look = serde_json::from_str(&serde_json::to_string(&want).unwrap()).unwrap();
        assert!(compare(&want, &have).is_empty());
        have.settings["Face"]["Eyes"]["Size"] = Value::Number(9);
        // The heading had scrolled away for the second character, which is no difference.
        let mut other = want.clone();
        let eyes = other.settings["Face"].shift_remove("Eyes").unwrap();
        other.settings["Face"]["General"].extend(eyes);
        assert!(compare(&want, &other).is_empty() && compare(&other, &want).is_empty());
        have.settings["Face"].shift_remove("General");
        let lines = compare(&want, &have);
        assert_eq!(
            lines,
            ["Face / Eyes / Size: 9 -> 7", "Face / General / Tilt: not read on the second character (should be 2)"]
        );
    }

    #[test]
    fn what_goes_with_nothing_is_gray() {
        let cross = RgbImage::from_fn(70, 83, |x, y| {
            let (x, y) = (x as f32 / 69.0, y as f32 / 82.0);
            image::Rgb([if (x - y).abs() < 0.015 || (x + y - 1.0).abs() < 0.015 { 130 } else { 50 }; 3])
        });
        let pick = |label: &str, n: u32, picture: RgbImage| {
            let p = Picked { row: 0, column: 0, sketch: None, picture: Some(picture), sparkle: 0 };
            Row::of_list(label, Some("Eyeliner".into()), n, 0, p)
        };
        let see = |picture: RgbImage, n| {
            let mut s = Session::default();
            let mut p = page(Some("Style"), &[(Some("Eyeliner"), "Eyeliner Gloss", 7, None)]);
            p.rows.insert(0, pick("Eyeliner Shape", n, picture));
            let menu = |open, n| Some(crate::menus::Menu { open: Some(open), icons: vec![RgbImage::new(4, 4); n], tip: None });
            (p.column, p.row) = (menu(2, 7), menu(0, 2));
            s.add(&p, Frame::Alone);
            s
        };
        let none = see(cross, 1);
        let place = "Style / Eyes / Eyeliner";
        let eyeliner = |s: &Session| s.outline().at(["Style", "Eyes", "Eyeliner"].map(Into::into)).leaves.clone();
        let leaves = eyeliner(&none);
        assert_eq!((leaves[0].value.as_deref(), leaves[0].unused, leaves[1].unused), (Some("none"), false, true));
        // Still there, with its value.
        let look = none.to_look("");
        assert_eq!(look.settings[place]["Eyeliner"]["Eyeliner Gloss"], Value::Number(7));
        let html = crate::page::write(&look).unwrap();
        assert!(html.contains(r#"<div class="row off"><span>Eyeliner Gloss</span><output>7</output>"#), "{html}");
        // The other small page was never opened.
        assert_eq!(none.warnings(), ["Style / Eyes / Eyeshadow: nothing was read on this page: open it too"]);
        assert_eq!(look.check_these, none.warnings());

        let some = see(RgbImage::from_pixel(70, 83, image::Rgb([150; 3])), 3);
        assert!(!eyeliner(&some)[1].unused && !crate::page::write(&some.to_look("")).unwrap().contains("row off"));
        let mut other = look.clone();
        other.settings[place]["Eyeliner"]["Eyeliner Gloss"] = Value::Number(90);
        let lines = compare(&look, &other);
        assert_eq!(lines, [format!("{place} / Eyeliner / Eyeliner Gloss: 90 -> 7   (makes no difference, as Eyeliner Shape is set to none)")]);
        // Stubble has its own intensity, and shares its color with the beard.
        let beard = |none: &[&str]| {
            let set_to_none = none.iter().map(|l| format!("Style / Facial Hair / General / {l}")).collect();
            let look = Look { set_to_none, ..look.clone() };
            ["Default Intensity", "Facial Hair Color"].map(|l| look.unused("Style / Facial Hair", l).is_some())
        };
        assert_eq!(beard(&["Facial Hair Type"]), [false, false]);
        assert_eq!(beard(&["Stubble Type"]), [true, false]);
        assert_eq!(beard(&["Stubble Type", "Facial Hair Type"]), [true, true]);
        other.set_to_none.clear();
        assert_eq!(compare(&other, &look), [format!("{place} / Eyeliner / Eyeliner Gloss: 7 -> 90")]);
    }

    #[test]
    fn a_page_holds_the_exact_values() {
        let mut s = Session::default();
        let mut p = page(Some("Style"), &[(Some("A <b> & {{data}}"), "Size", 7, Some("could be 7 or 1"))]);
        let game = crate::reader::Rgb([31, 4, 0]);
        p.rows.push(Row::made_up(
            Some("Contour"),
            "Contour Color",
            Value::Color { game, web: game.to_web(), hsb: Some(game.hsb()) },
            None,
        ));
        p.rows.push(Row::made_up(Some("Contour"), "Position", Value::Grid { x: 0, y: 100 }, None));
        s.add(&p, Frame::Alone);
        let look = s.to_look("</script><script>alert(1)</script>");
        let page = crate::page::write(&look).unwrap();
        assert!(!page.contains("<script>alert"));
        assert!(page.contains("<output>7</output>") && page.contains("<output>#1F0400</output>"));
        let back: Look = serde_json::from_str(crate::page::data(&page).unwrap()).unwrap();
        assert_eq!(serde_json::to_string(&back).unwrap(), serde_json::to_string(&look).unwrap());
    }

    #[test]
    fn a_name_that_went_by_is_warned_about() {
        let mut s = Session::default();
        let named = |tab, names: &[&str]| Page {
            names: names.iter().map(|n| (n.to_string(), 0)).collect(),
            ..page(Some(tab), &[])
        };
        s.add(&named("Face", &["Nose Size", "Nose Length"]), Frame::Passing);
        assert_eq!(s.warnings().len(), 2, "{:?}", s.warnings());
        // The old page, still there right after the click.
        s.add(&named("Hair", &["Nose Size", "Nose Length"]), Frame::Passing);
        assert_eq!(s.warnings().len(), 2, "{:?}", s.warnings());
        s.add(&named("Hair", &["Hair Gloss"]), Frame::Passing);
        assert_eq!(s.warnings().len(), 3, "{:?}", s.warnings());
        s.add(&page(Some("Face"), &[(None, "Nose Size", 1, None), (None, "Nose Length", 2, None)]), Frame::Held);
        assert_eq!(s.warnings().len(), 1, "{:?}", s.warnings());
    }

    #[test]
    fn a_name_left_from_another_page_is_not_missing() {
        let mut s = Session::default();
        let named = |tab, names: &[&str]| Page {
            names: names.iter().map(|n| (n.to_string(), 0)).collect(),
            ..page(Some(tab), &[])
        };
        s.add(&named("Style", &["Contour Shape", "Highlighter Color", "Hip Size"]), Frame::Passing);
        assert_eq!(s.warnings().len(), 3, "it can't be known yet: {:?}", s.warnings());
        let read = [(None, "Highlighter Color", 1, None), (None, "Lip Size", 2, None)];
        s.add(&page(Some("Face"), &read), Frame::Held);
        let left = ["Contour Shape", "Hip Size"].map(|n| format!("Style / {n}: {NO_VALUE}"));
        assert_eq!(s.warnings(), left);
        assert_eq!(s.to_look("").check_these, left);
    }

    /// A page behind an icon of a tab, and a small icon if there are any.
    fn page_at(tab: &str, icon: (usize, usize), small: Option<(usize, usize)>, rows: &[(&str, Value)]) -> Page {
        let menu = |(open, n)| crate::menus::Menu { open: Some(open), icons: vec![RgbImage::new(4, 4); n], tip: None };
        let rows = rows.iter().map(|(name, v)| Row::made_up(None, name, v.clone(), None)).collect();
        Page { rows, column: Some(menu(icon)), row: small.map(menu), ..page(Some(tab), &[]) }
    }

    /// "Eyeshadow Intensity", half hidden by the edge of the list, was saved as "Lyesnauuw ensity".
    #[test]
    fn half_a_name_is_no_setting() {
        let number = Value::Number;
        let see = |s: &mut Session, rows: &[(&str, Value)], cut: bool| {
            let mut p = page_at("Style", (2, 7), Some((1, 2)), rows);
            p.rows[0].cut_off = cut;
            if cut {
                p.rows[0].check = Some("its name may be cut off by the edge of the list".into());
            }
            s.add(&p, Frame::Held);
        };
        let about = |s: &Session| s.warnings().into_iter().filter(|w| w.contains('"')).collect::<Vec<_>>();
        let mut s = Session::default();
        see(&mut s, &[("Lyesnauuw ensity", number(70)), ("Eyeshadow Gloss", number(50))], true);
        // Its value isn't known from anywhere else yet.
        assert_eq!(about(&s), [format!("Style / Eyes / Eyeshadow / \"Lyesnauuw ensity\", 70: {PIECE}")]);
        assert_eq!(s.to_look("").check_these, s.warnings());
        assert_eq!(values(&s), ["Style / Eyes / Eyeshadow / Base / Eyeshadow Gloss: 50"]);
        see(&mut s, &[("Eyeshadow Intensity", number(70)), ("Eyeshadow Gloss", number(50))], false);
        assert!(about(&s).is_empty());
        // Neither cut off nor misread, but it could be any of them.
        see(&mut s, &[("Eyeshadow", number(50)), ("Eyesnagow Detait intensity", number(81))], false);
        assert!(about(&s).is_empty());
        let names: Vec<_> = s.items.values().map(|e| (e.section.as_str(), e.label.as_str())).collect();
        let base = [("Base", "Eyeshadow Intensity"), ("Base", "Eyeshadow Gloss")];
        assert_eq!(names[..2], base);
        assert_eq!(names[2..], [("Eyeshadow Detail", "Eyeshadow Detail Intensity")]);
        // One the list doesn't have is a setting like any other.
        see(&mut s, &[("Eyeshadow Sparkle", number(3))], false);
        assert_eq!(s.items.len(), 4);
    }

    /// The end of a page that was never scrolled to has no names that went by, so nothing told of it.
    #[test]
    fn settings_that_were_never_in_view_are_named() {
        let number = Value::Number;
        let mut s = Session::default();
        let names = ["Size", "Intensity", "Position", "Gloss"].map(|n| format!("Eyebrow {n}"));
        let rows: Vec<_> = names.iter().map(|n| (n.as_str(), number(25))).collect();
        s.add(&page_at("Face", (2, 6), Some((1, 3)), &rows), Frame::Held);
        let missing = |s: &Session| s.warnings().into_iter().filter(|w| w.contains(NOT_SEEN)).collect::<Vec<_>>();
        let line = format!("Face / Eyes / Eyebrows: {NOT_SEEN}: Eyebrow Shape, Eyebrow Color, Eyebrow Angle");
        assert!(s.to_look("").check_these.contains(&line));
        assert_eq!(missing(&s), [line]);
        let tree = s.outline().at(["Face", "Eyes", "Eyebrows", "Eyebrow"].map(Into::into)).clone();
        let shown: Vec<_> = tree.leaves.iter().map(|l| (l.name.as_str(), l.doubt.is_some())).collect();
        let want = [("Shape", true), ("Size", false), ("Color", true), ("Intensity", false), ("Position", false), ("Gloss", false), ("Angle", true)];
        assert_eq!(shown, want.map(|(n, d)| (format!("Eyebrow {n}"), d)).each_ref().map(|(n, d)| (n.as_str(), *d)));
        let rest = ["Eyebrow Shape", "Eyebrow Color", "Eyebrow Angle"].map(|n| (n, number(1)));
        s.add(&page_at("Face", (2, 6), Some((1, 3)), &rest), Frame::Held);
        assert!(missing(&s).is_empty());

        // Only one kind of character has these.
        let arms = |thick: &str| {
            let mut s = Session::default();
            s.add(&page_at("Body Shape", (2, 5), None, &[(thick, number(50)), ("Hand Size", number(5))]), Frame::Held);
            missing(&s).concat()
        };
        assert!(arms("Triceps Thickness").contains("Biceps Thickness") && !arms("Triceps Thickness").contains("Lower Arm Th"));
        assert!(arms("Upper Arm Thickness").contains("Lower Arm Thickness") && !arms("Upper Arm Thickness").contains("Biceps"));
        let unsure = arms("Finger Length");
        assert!(unsure.contains("Overall Arm Thickness") && !unsure.contains("Lower Arm Th") && !unsure.contains("Triceps"));
        // And what comes with this choice was never seen, so nothing is said about it.
        let mut s = Session::default();
        let iris = [("Custom Iris", Value::Choice("Asymmetrical".into())), ("Basic Iris Size", number(5))];
        s.add(&page_at("Face", (3, 6), Some((0, 3)), &iris), Frame::Held);
        assert!(missing(&s).is_empty());
    }

    #[test]
    fn a_flagged_value_is_replaced_when_it_is_read_again() {
        let mut s = Session::default();
        let see = |s: &mut Session, value, check| {
            s.add(&page(Some("Face"), &[(Some("Eyes"), "Size", value, check)]), Frame::Held);
        };
        let doubts = |s: &Session| s.outline().doubts();
        see(&mut s, 12, Some("read 12, but the bar looks like 72"));
        assert_eq!(doubts(&s), 1);
        see(&mut s, 72, None);
        assert_eq!((doubts(&s), s.warnings().len()), (0, 0));
        see(&mut s, 30, None);
        assert_eq!(s.outline().at(["Face", "Eyes"].map(Into::into)).leaves[0].value.as_deref(), Some("30"));
    }
}
