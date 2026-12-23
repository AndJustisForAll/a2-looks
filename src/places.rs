//! Where a setting is: its tab, then the icon beside the panel, then the smaller icon on top of
//! it. Icons go by their number, as their names only show while the mouse is on them.

use std::collections::HashMap;

use image::RgbImage;
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

use crate::menus::Menu;
use crate::reader::{Page, key};

#[derive(Clone, PartialEq, Eq, Hash, Default, Debug)]
pub struct Place {
    pub tab: String,
    pub icon: Option<usize>,
    pub small: Option<usize>,
}

impl Place {
    pub fn tab(tab: &str) -> Self {
        Self { tab: tab.into(), ..Default::default() }
    }

    fn above(&self) -> Option<Self> {
        match (self.icon, self.small) {
            (None, None) => None,
            (_, Some(_)) => Some(Self { small: None, ..self.clone() }),
            (_, None) => Some(Self::tab(&self.tab)),
        }
    }
}

/// An icon, and the smaller icons it leads to.
type Named = (&'static str, &'static [&'static str]);

/// Names known without the mouse on the icon, listed by hand: each tab's icons from the top
/// down, with the smaller icons of each from left to right.
const NAMES: [(&str, &[Named]); 4] = [
    (
        "Face",
        &[
            ("Shape", &[]),
            ("Face Type", &["Shape", "Ears"]),
            ("Eyes", &["Shape", "Eyebrows", "Eyelashes"]),
            ("Eyeballs", &["Iris", "Pupil", "Sclera"]),
            ("Nose", &[]),
            ("Mouth", &[]),
        ],
    ),
    ("Hair", &[("Hairstyle", &[]), ("Dye", &[])]),
    (
        "Style",
        &[
            ("Preset", &[]),
            ("Skin", &["Base", "Details"]),
            ("Eyes", &["Eyeliner", "Eyeshadow"]),
            ("Lips", &[]),
            ("Mole/Freckle", &[]),
            ("Face Art/Scar", &["Tattoos", "War Paint", "Scars"]),
            // Our name for the beard icon. It has the lists Stubble Type and Facial Hair Type.
            ("Facial Hair", &[]),
        ],
    ),
    // Only the first of these names is the game's. The others say what's on the page.
    ("Body Shape", &[("Preset", &[]), ("Body", &[]), ("Arms", &[]), ("Torso", &[]), ("Legs", &[])]),
];

fn known_name(tab: &str, icon: Option<usize>, small: Option<usize>) -> Option<&'static str> {
    let (name, smaller) = NAMES.iter().find(|n| n.0 == tab)?.1.get(icon?)?;
    small.map_or(Some(*name), |i| smaller.get(i).copied())
}

/// A menu as it's saved.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct SavedMenu {
    /// The smaller icons on top of the panel, not the column beside it.
    pub across: bool,
    pub items: Vec<SavedItem>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct SavedItem {
    pub name: String,
    /// The icon, as a data: address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

pub type SavedMenus = IndexMap<String, SavedMenu>;

#[derive(Default)]
struct Known {
    across: bool,
    items: Vec<Item>,
}

#[derive(Default)]
struct Item {
    /// The names that were read, and how often.
    names: IndexMap<String, u32>,
    /// Best is one that isn't open, with little of the mouse pointer on it.
    icon: Option<((bool, u32), RgbImage)>,
}

/// All the menus seen so far, by the place they're on.
#[derive(Default)]
pub struct Places {
    menus: HashMap<Place, Known>,
    /// The last tab, its number of icons and for how many frames.
    odd: Option<(String, usize, u32)>,
}

impl Places {
    /// Learns the menus on a page and says which place it is. None when that can't be seen.
    pub fn visit(&mut self, tab: &str, page: &Page) -> Option<Place> {
        let mut place = Place::tab(tab);
        if let Some(column) = &page.column {
            // Right after a switch, one tab can show with the icons of another. Another number of
            // icons than expected has to stay for a while to be believed.
            let count = column.icons.len();
            let expected = NAMES.iter().find(|n| n.0 == tab).is_none_or(|n| n.1.len() == count);
            match &mut self.odd {
                Some((t, c, times)) if t == tab && *c == count => *times += 1,
                odd => *odd = Some((tab.to_string(), count, 1)),
            }
            let times = self.odd.as_ref().map_or(0, |o| o.2);
            if !expected && (page.tab.is_none() || times < 4) {
                return None;
            }
        }
        if let Some(column) = &page.column {
            self.learn(&place, false, column);
            place.icon = Some(column.open?);
        }
        if let Some(row) = &page.row {
            self.learn(&place, true, row);
            place.small = Some(row.open?);
        }
        Some(place)
    }

    /// Whether the pages are behind its icons, so this isn't one itself.
    pub fn leads_on(&self, on: &Place) -> bool {
        let small = |icon| NAMES.iter().find(|n| n.0 == on.tab)?.1.get(icon).map(|n: &Named| !n.1.is_empty());
        self.menus.contains_key(on) || on.small.is_none() && on.icon.and_then(small) == Some(true)
    }

    /// Every page there is behind the icons seen so far. Tabs that were never opened count as one.
    pub fn pages(&self) -> Vec<Place> {
        let all = self.menus.iter().flat_map(|(on, menu)| {
            (0..menu.items.len()).map(move |i| match menu.across {
                true => Place { small: Some(i), ..on.clone() },
                false => Place { icon: Some(i), ..on.clone() },
            })
        });
        // Only has the presets, which aren't read.
        let presets = |p: &Place| p.tab == "Body Shape" && p.icon == Some(0);
        let mut out: Vec<Place> = all.filter(|p| !self.menus.contains_key(p) && !presets(p)).collect();
        let tabs = NAMES.iter().map(|n| Place::tab(n.0));
        out.extend(tabs.filter(|t| !self.menus.contains_key(t)));
        out
    }

    /// Sorts places the way the game does.
    pub fn order(&self, on: &Place) -> (usize, String, Option<usize>, Option<usize>) {
        let tab = NAMES.iter().position(|n| n.0 == on.tab).map_or(0, |i| i + 1);
        (tab, on.tab.clone(), on.icon, on.small)
    }

    /// The names of the tab and icons that lead to a place.
    pub fn names_to(&self, on: &Place) -> Vec<String> {
        let Some(above) = on.above() else { return vec![on.tab.clone()] };
        let i = on.small.or(on.icon).unwrap_or(0);
        let mut out = self.names_to(&above);
        out.push(self.names(&above).get(i).cloned().unwrap_or_else(|| format!("Page {}", i + 1)));
        out
    }

    fn learn(&mut self, on: &Place, across: bool, menu: &Menu) {
        let known = self.menus.entry(on.clone()).or_insert_with(|| Known { across, ..Default::default() });
        if known.across != across {
            return;
        }
        if known.items.len() < menu.icons.len() {
            known.items.resize_with(menu.icons.len(), Item::default);
        }
        if let Some((i, name)) = &menu.tip {
            if let Some(item) = known.items.get_mut(*i) {
                *item.names.entry(name.replace(" / ", "/")).or_default() += 1;
            }
            return; // it covers some of the icons
        }
        for (i, (item, icon)) in known.items.iter_mut().zip(&menu.icons).enumerate() {
            let blue = |p: &&image::Rgb<u8>| p.0[2] as i32 - p.0[0] as i32 > 50 && p.0[2] > 90;
            let rank = (menu.open == Some(i), icon.pixels().filter(blue).count() as u32);
            if item.icon.as_ref().is_none_or(|old| rank < old.0) {
                item.icon = Some((rank, icon.clone()));
            }
        }
    }

    fn names(&self, on: &Place) -> Vec<String> {
        let Some(menu) = self.menus.get(on) else { return Vec::new() };
        let mut out: Vec<String> = Vec::new();
        for (i, item) in menu.items.iter().enumerate() {
            let (icon, small) = if menu.across { (on.icon, Some(i)) } else { (Some(i), None) };
            let known = known_name(&on.tab, icon, small);
            let number = || format!("{} {}", if menu.across { "Tab" } else { "Page" }, i + 1);
            // The one read most often, or the longest: a letter can get lost, but none appear.
            let read = item.names.iter().max_by_key(|(n, times)| (**times, n.len())).map(|(n, _)| n.clone());
            let same = |a: &str, b: &str| key(a).contains(&key(b));
            let read = read.filter(|n| !known.is_some_and(|k| same(k, n)));
            let mut name = read.or(known.map(Into::into)).unwrap_or_else(number);
            if out.iter().any(|n| key(n) == key(&name)) {
                name = format!("{name} ({})", i + 1);
            }
            out.push(name);
        }
        out
    }

    /// "Face / Eyes / Eyebrows"
    pub fn path(&self, place: &Place) -> String {
        self.names_to(place).join(" / ")
    }

    /// Everything known about a tab moves to the tab's real name.
    pub fn rename_tab(&mut self, from: &str, to: &str) {
        for (mut on, menu) in std::mem::take(&mut self.menus) {
            if on.tab == from {
                on.tab = to.into();
            }
            self.menus.insert(on, menu);
        }
    }

    pub fn save(&self) -> SavedMenus {
        let mut all: Vec<_> = self.menus.iter().collect();
        all.sort_by_key(|(on, _)| (on.tab.clone(), on.icon));
        let saved = |(on, menu): (&Place, &Known)| {
            let icons = menu.items.iter().map(|i| crate::page::inline_picture(&i.icon.as_ref()?.1));
            let items = self.names(on).into_iter().zip(icons).map(|(name, icon)| SavedItem { name, icon }).collect();
            (self.path(on), SavedMenu { across: menu.across, items })
        };
        all.into_iter().map(saved).collect()
    }
}

/// A saved place by the numbers of its icons, which stay the same when a name was only learned
/// for one of two characters.
pub fn numbered(menus: &SavedMenus, path: &str) -> String {
    let mut on = String::new();
    let mut out = String::new();
    for part in path.split(" / ") {
        let i = menus.get(&on).and_then(|m| m.items.iter().position(|i| i.name == part));
        out += &i.map_or_else(|| format!("/{}", key(part)), |i| format!("/{i}"));
        on = if on.is_empty() { part.into() } else { format!("{on} / {part}") };
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn menu(open: usize, tip: Option<(usize, &str)>) -> Option<Menu> {
        let tip = tip.map(|(i, n)| (i, n.to_string()));
        Some(Menu { open: Some(open), icons: vec![RgbImage::new(4, 4); 3], tip })
    }

    #[test]
    fn a_name_is_learned_from_its_tooltip() {
        let mut places = Places::default();
        let page = |tip| Page { column: menu(1, tip), row: menu(2, None), ..Default::default() };
        let place = places.visit("New Tab", &page(None)).unwrap();
        assert_eq!(places.path(&place), "New Tab / Page 2 / Tab 3");
        let before = places.save();
        places.visit("New Tab", &page(Some((1, "Torso"))));
        assert_eq!(places.path(&place), "New Tab / Torso / Tab 3");
        let after = places.save();
        assert_eq!(numbered(&before, "New Tab / Page 2 / Tab 3"), numbered(&after, "New Tab / Torso / Tab 3"));
        let eyes = Place { tab: "Face".into(), icon: Some(2), small: Some(1) };
        // A letter got lost, and another tab's icons showed for a moment.
        let six =
            |tip: Option<(usize, &str)>| Some(Menu { icons: vec![RgbImage::new(4, 4); 6], ..menu(2, tip).unwrap() });
        let face = |column, row| Page { column, row, ..Default::default() };
        assert!(places.visit("Face", &face(menu(1, None), None)).is_none());
        places.visit("Face", &face(six(Some((1, "ace Type"))), None));
        assert_eq!(places.names(&Place::tab("Face"))[1], "Face Type");
        places.visit("Face", &Page { column: six(None), row: menu(1, None), ..Default::default() });
        assert_eq!(places.path(&eyes), "Face / Eyes / Eyebrows");
        assert_eq!(known_name("Style", Some(5), Some(1)), Some("War Paint"));
        assert_eq!(known_name("Style", Some(3), Some(0)), None);
    }
}
