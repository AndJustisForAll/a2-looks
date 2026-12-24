//! The settings the game has on each page. With them, a misread name gets its real one, half a name
//! doesn't become a setting of its own, and it's known which settings were never in view.
//!
//! Taken from seven characters that were read in full or nearly so. The game can have more: the
//! settings that come with "Asymmetrical" were never seen. So a name that isn't here still counts.

use std::collections::HashSet;
use std::sync::LazyLock;

use crate::places::Place;
use crate::reader::{Page, Side, Value, key};

/// A heading, empty for settings without one, and what's under it.
type Section = (&'static str, &'static [&'static str]);
/// The tab, the icon beside the panel and the small icon.
type Known = ((&'static str, usize, Option<usize>), &'static [Section]);

const PAGES: &[Known] = &[
    (
        ("Face", 1, Some(0)),
        &[
            ("Face Shape", &["Face Type"]),
            ("Chin", &["Chin Shape", "Side Jawline", "Lower Jaw Shape", "Jaw Protrusion"]),
            ("Cheeks", &["Cheek"]),
            ("Forehead", &["Forehead Protrusion", "Brow Bone Position", "Distance Between Brows"]),
            ("Cheekbones", &["Cheekbone Protrusion", "Lower Cheekbone Protrusion", "Cheekbone Height"]),
        ],
    ),
    (("Face", 1, Some(1)), &[("Ears", &["Change Ear Shape", "Size", "Ear Position", "Rotate Ears", "Earlobe Length"])]),
    (
        ("Face", 2, Some(0)),
        &[
            ("Eye Size", &["Eye Size"]),
            ("Eye Position", &["Eye Position", "Eye Depth", "Rotate Eyes"]),
            (
                "Eye Details",
                &[
                    "Inner Eye Corner Width",
                    "Inner Eye Corner Height",
                    "Outer Eye Corner Width",
                    "Outer Eye Corner Height",
                    "Upper Eyelid Position",
                    "Lower Eyelid Position",
                ],
            ),
        ],
    ),
    (
        ("Face", 2, Some(1)),
        &[(
            "Eyebrow",
            &[
                "Eyebrow Shape",
                "Eyebrow Size",
                "Eyebrow Color",
                "Eyebrow Intensity",
                "Eyebrow Position",
                "Eyebrow Gloss",
                "Eyebrow Angle",
            ],
        )],
    ),
    (
        ("Face", 2, Some(2)),
        &[(
            "Eyelash",
            &[
                "Eyelash Shape",
                "Eyelash Length",
                "Eyelash Color Area",
                "Default Eyelash Color",
                "Eyelash Angle",
                "Upper Eyelash Intensity",
                "Lower Eyelash Intensity",
            ],
        )],
    ),
    (
        ("Face", 3, Some(0)),
        &[(
            "Iris",
            &["Custom Iris", "Basic Iris Shape", "Basic Iris Size", "Default Center Color", "Default Border Color"],
        )],
    ),
    (
        ("Face", 3, Some(1)),
        &[(
            "Pupil",
            &["Custom Pupils", "Basic Pupil Size", "Basic Pupil Shape", "Basic Pupil Color", "Default Eyeshine"],
        )],
    ),
    (
        ("Face", 3, Some(2)),
        &[(
            "Sclera",
            &["Custom Sclera", "Default Sclera Color", "Basic Sclera Vein Intensity", "Basic Sclera Vein Color"],
        )],
    ),
    (
        ("Face", 4, None),
        &[(
            "",
            &[
                "Nose Size",
                "Nose Length",
                "Nose Tip Height",
                "Nose Tip Position",
                "Nose Root Position",
                "Nose Root Height",
                "Nose Bridge Height",
                "Nose Bridge Position",
                "Nostril Width",
                "Nostril Position",
            ],
        )],
    ),
    (
        ("Face", 5, None),
        &[
            (
                "Mouth Position / Size",
                &[
                    "Lip Size",
                    "Upper Lip Width",
                    "Lower Lip Width",
                    "Upper Lip Center Thickness",
                    "Upper Lip Outer Thickness",
                    "Lower Lip Thickness",
                    "Lip Position",
                    "Lip Angle",
                ],
            ),
            ("Lip Corner", &["Lip Corner Position", "Lip Corner Depth"]),
            ("Protrusion", &["Lip Protrusion", "Upper Lip Protrusion", "Lower Lip Protrusion"]),
        ],
    ),
    (
        ("Hair", 1, None),
        &[(
            "",
            &["Color Selection", "Default Color", "Two-Tone Dye", "Two-Tone Dye Area", "Dye Contrast", "Hair Gloss"],
        )],
    ),
    (("Style", 1, Some(0)), &[("Contour", &["Contour Shape", "Contour Color", "Contour Intensity", "Contour Gloss"])]),
    (
        ("Style", 1, Some(1)),
        &[
            ("Highlighter", &["Highlighter Shape", "Highlighter Color", "Highlighter Intensity", "Highlighter Gloss"]),
            (
                "Blush",
                &[
                    "Blush Shape",
                    "Blush Color",
                    "Blush Intensity",
                    "Blush Gloss",
                    "Blush Glitter Distribution",
                    "Blush Glitter Color",
                    "Blush Glitter Particle Size",
                    "Blush Glitter Intensity",
                    "Blush Glitter Reflection",
                ],
            ),
        ],
    ),
    (
        ("Style", 2, Some(0)),
        &[(
            "Eyeliner",
            &["Eyeliner Shape", "Eyeliner Color", "Eyeliner Intensity", "Eyeliner Gloss", "Eyeliner Reflection"],
        )],
    ),
    (
        ("Style", 2, Some(1)),
        &[
            (
                "Base",
                &[
                    "Eyeshadow Shape",
                    "Eyeshadow Color",
                    "Eyeshadow Intensity",
                    "Eyeshadow Gloss",
                    "Eyeshadow Reflection",
                    "Eyeshadow Glitter Distribution",
                    "Eyeshadow Glitter Color",
                    "Eyeshadow Glitter Particle Size",
                    "Eyeshadow Glitter Opacity",
                    "Eyeshadow Glitter Reflection",
                ],
            ),
            (
                "Eyeshadow Detail",
                &[
                    "Eyeshadow Detail Shape",
                    "Eyeshadow Detail Color",
                    "Eyeshadow Detail Intensity",
                    "Eyeshadow Detail Gloss",
                    "Eyeshadow Detail Reflection",
                    "Eyeshadow Detail Glitter Distribution",
                    "Eyeshadow Detail Glitter Color",
                    "Eyeshadow Detail Glitter Particle Size",
                    "Eyeshadow Detail Glitter Opacity",
                    "Eyeshadow Detail Glitter Reflection",
                ],
            ),
        ],
    ),
    (
        ("Style", 3, None),
        &[
            (
                "Base",
                &[
                    "Lip Shape",
                    "Lip Color",
                    "Lip Intensity",
                    "Lip Gloss",
                    "Lip Reflection",
                    "Lip Glitter Distribution",
                    "Lip Glitter Color",
                    "Lip Glitter Particle Size",
                    "Lip Glitter Opacity",
                    "Lip Glitter Reflection",
                ],
            ),
            (
                "Detail",
                &[
                    "Lip Detail Shape",
                    "Lip Detail Color",
                    "Lip Detail Intensity",
                    "Lip Detail Gloss",
                    "Lip Detail Reflection",
                ],
            ),
        ],
    ),
    (
        ("Style", 4, None),
        &[
            ("Mole", &["Mole Shape", "Mole Color", "Mole Intensity", "Mole Position"]),
            ("Freckle", &["Freckle Shape", "Freckle Color", "Freckle Intensity"]),
        ],
    ),
    (
        ("Style", 5, Some(0)),
        &[(
            "Tattoo",
            &[
                "Tattoo Design",
                "Body Tattoo Design (Front)",
                "Body Tattoo Design (Back)",
                "Right Arm Tattoo Design",
                "Left Arm Tattoo Design",
                "Right Leg Tattoo Design",
                "Left Leg Tattoo Design",
                "Tattoo Color",
                "Tattoo Position",
                "Tattoo Size",
                "Rotate Tattoo",
                "Flip Horizontally",
                "Flip Vertically",
                "Copy Symmetrically",
            ],
        )],
    ),
    (
        ("Style", 5, Some(1)),
        &[(
            "War Paint",
            &[
                "War Paint Design",
                "Base Color",
                "Base Texture Intensity",
                "Base Metallic",
                "Base Gloss",
                "Accent Color",
                "Accent Texture Intensity",
                "Accent Metallic",
                "Accent Gloss",
            ],
        )],
    ),
    (("Style", 5, Some(2)), &[("Scars", &["Scar Type", "Scar Position", "Scar Size", "Rotate Scar", "Scar Depth"])]),
    (("Style", 6, None), &[("", &["Stubble Type", "Default Intensity", "Facial Hair Type", "Facial Hair Color"])]),
    (
        ("Body Shape", 1, None),
        &[
            ("Body", &["Height", "Build", "Width", "Vein Intensity"]),
            ("Head", &["Head Size"]),
            ("Neck", &["Neck Thickness", "Neck Length"]),
        ],
    ),
    (
        ("Body Shape", 2, None),
        &[
            (
                "Arms / Hands",
                &[
                    "Upper Arm Length",
                    "Lower Arm Length",
                    "Overall Arm Thickness",
                    "Lower Arm Thickness",
                    "Upper Arm Thickness",
                    "Triceps Thickness",
                    "Biceps Thickness",
                    "Forearm Thickness",
                    "Hand Size",
                    "Finger Length",
                    "Finger Thickness",
                ],
            ),
            ("Muscle", &["Arm Muscle Definition"]),
        ],
    ),
    (
        ("Body Shape", 3, None),
        &[
            ("Shoulder / Trapezius Muscle", &["Shoulder Size", "Trapezius Size"]),
            (
                "Chest / Rib Cage",
                &[
                    "Rib Cage Size",
                    "Rib Cage Length",
                    "Chest Size",
                    "Upper Chest Volume",
                    "Chest Position",
                    "Chest Muscle",
                    "Back Muscle",
                ],
            ),
            ("Stomach / Waist", &["Waist Circumference", "Waist Length", "Belly Protrusion"]),
            ("Muscle", &["Abdominal Definition"]),
        ],
    ),
    (
        ("Body Shape", 4, None),
        &[
            ("Glutes", &["Pelvis Size", "Hip Size", "Hip Height"]),
            ("Legs", &["Leg Thickness", "Thigh Length", "Thigh Thickness", "Calf Length", "Calf Thickness"]),
            ("Feet", &["Foot Width"]),
            ("Muscle", &["Leg Muscle Definition"]),
        ],
    ),
];

/// Only there while something else is chosen.
const AT_TIMES: [&str; 9] = [
    "Two-Tone Dye",
    "Two-Tone Dye Area",
    "Dye Contrast",
    "Body Tattoo Design (Front)",
    "Body Tattoo Design (Back)",
    "Right Arm Tattoo Design",
    "Left Arm Tattoo Design",
    "Right Leg Tattoo Design",
    "Left Leg Tattoo Design",
];
/// A character has the first of these or the second.
const EITHER: [&[&str]; 2] = [
    &[
        "Lower Arm Thickness",
        "Upper Arm Thickness",
        "Chest Size",
        "Upper Chest Volume",
        "Chest Position",
        "Pelvis Size",
        "Hip Height",
    ],
    &["Triceps Thickness", "Biceps Thickness", "Forearm Thickness", "Chest Muscle"],
];

/// Why something that was read isn't a setting yet.
pub const PIECE: &str =
    "it was read once with a name that was cut off or covered, and no setting on this page has its value";
const NEW_NAME: &str = "a2look doesn't know this name, so it may be misread";

struct Name {
    key: String,
    name: &'static str,
    section: &'static str,
}

/// The settings of one page, in the game's order.
pub struct Names(Vec<Name>);

enum Found<'a> {
    Known(&'a Name),
    /// Half a name, or one that's cut off, and it could be of several settings.
    Piece,
    New,
}

static ALL: LazyLock<Vec<(Place, Names)>> = LazyLock::new(|| {
    let page = |&((tab, icon, small), sections): &Known| {
        let names = |&(section, names): &Section| {
            names.iter().map(move |&name| Name { key: key(name), name, section }).collect::<Vec<_>>()
        };
        (Place { tab: tab.into(), icon: Some(icon), small }, Names(sections.iter().flat_map(names).collect()))
    };
    PAGES.iter().map(page).collect()
});

/// What the game has on a page. None when that isn't known.
pub fn on(place: &Place) -> Option<&'static Names> {
    ALL.iter().find(|p| p.0 == *place).map(|p| &p.1)
}

/// How many letters to change, add or leave out to make one from the other.
pub fn apart(a: &[char], b: &[char]) -> usize {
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
    row[b.len()]
}

/// How different a reading is from a name, if it can be that name with some letters misread. Every
/// word has to look like its own: "Left Center Color" isn't "Default Center Color".
fn misread(read: &str, name: &str) -> Option<usize> {
    let words = |s: &str| s.split_whitespace().map(|w| key(w).chars().collect()).collect::<Vec<Vec<char>>>();
    let (a, b) = (words(read), words(name));
    let near = |a: &[char], b: &[char], percent: usize| {
        Some(apart(a, b)).filter(|n| n * 100 <= a.len().max(b.len()) * percent)
    };
    if a.len() == b.len() {
        return a.iter().zip(&b).map(|(a, b)| near(a, b, 40)).sum();
    }
    near(&a.concat(), &b.concat(), 15) // a space was lost, or added
}

impl Names {
    fn at(&self, key: &str) -> Option<&Name> {
        self.0.iter().find(|n| n.key == key)
    }

    /// Which setting a name stands for.
    fn find(&self, read: &str) -> Found<'_> {
        let k = key(read);
        if let Some(name) = self.at(&k) {
            return Found::Known(name);
        }
        let mut whole = self.0.iter().filter(|n| k.len() > 1 && (n.key.starts_with(&k) || n.key.ends_with(&k)));
        match (whole.next(), whole.next()) {
            (Some(only), None) => return Found::Known(only),
            (Some(_), _) => return Found::Piece,
            _ => {}
        }
        // The old page can still show for a moment under the icon of this one.
        if ALL.iter().any(|(_, page)| page.at(&k).is_some()) {
            return Found::New;
        }
        let mut near: Vec<_> = self.0.iter().filter_map(|n| Some((misread(read, n.name)?, n))).collect();
        near.sort_by_key(|n| n.0);
        match near[..] {
            [(a, _), (b, _), ..] if a == b => Found::New,
            [(_, name), ..] => Found::Known(name),
            [] => Found::New,
        }
    }

    /// The heading a setting is under, empty when it has none. None for a name that isn't known.
    pub fn section(&self, key: &str) -> Option<&'static str> {
        self.at(key).map(|n| n.section)
    }

    /// Its place on the page, counted from the top.
    pub fn index(&self, key: &str) -> Option<usize> {
        self.0.iter().position(|n| n.key == key)
    }

    /// Gives what was read on this page the game's own names.
    pub fn correct(&self, page: &Page) -> Page {
        let mut page = page.clone();
        page.names.retain_mut(|n| match self.find(&n.0) {
            Found::Known(name) => {
                n.0 = name.name.into();
                true
            }
            Found::Piece => false,
            Found::New => true,
        });
        for m in &mut page.marks {
            if !m.heading {
                if let Found::Known(name) = self.find(&m.name) {
                    m.name = name.name.into();
                }
                continue;
            }
            let near = |n: &&Name| misread(&m.name, n.section).is_some();
            if let Some(n) = self.0.iter().filter(near).min_by_key(|n| misread(&m.name, n.section)) {
                m.name = n.section.into();
            }
        }
        for r in page.rows.iter_mut().filter(|r| r.side == Side::Right) {
            match self.find(&r.label) {
                Found::Known(name) => r.label = name.name.into(),
                Found::Piece => r.check = Some(PIECE.into()),
                Found::New if r.cut_off => r.check = Some(PIECE.into()),
                Found::New if !r.is_clear() => {
                    r.check.get_or_insert(NEW_NAME.into());
                }
                Found::New => {}
            }
        }
        for l in &mut page.lists {
            match l.label.as_deref().map(|label| self.find(label)) {
                Some(Found::Known(name)) => {
                    l.label = Some(name.name.into());
                    l.section = Some(name.section.into()).filter(|s: &String| !s.is_empty());
                }
                Some(Found::Piece) => l.label = None,
                _ => {}
            }
        }
        page
    }

    /// The settings that should be here and weren't read, going by everything that was read on this
    /// page and on all of them.
    pub fn unseen(&self, here: &[(&str, &Value)], everywhere: &HashSet<&str>) -> Vec<&'static str> {
        // These put other settings in the place of some, which were never seen.
        let other = |v: &Value| matches!(v, Value::Choice(c) if ["asymmetrical", "twotone"].contains(&key(c).as_str()));
        if !here.iter().any(|h| self.at(h.0).is_some()) || here.iter().any(|h| other(h.1)) {
            return Vec::new();
        }
        let seen = EITHER.map(|names| names.iter().any(|n| everywhere.contains(key(n).as_str())));
        let expected = |n: &&Name| match EITHER.iter().position(|names| names.contains(&n.name)) {
            Some(i) => seen[i] && !seen[1 - i],
            None => !AT_TIMES.contains(&n.name),
        };
        let read = |n: &&Name| here.iter().any(|h| h.0 == n.key);
        self.0.iter().filter(expected).filter(|n| !read(n)).map(|n| n.name).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(place: (&str, usize, Option<usize>), read: &str) -> Option<&'static str> {
        let on = on(&Place { tab: place.0.into(), icon: Some(place.1), small: place.2 }).unwrap();
        match on.find(read) {
            Found::Known(n) => Some(n.name),
            Found::Piece => Some("a piece"),
            Found::New => None,
        }
    }

    #[test]
    fn misread_names_are_known() {
        let shadow = ("Style", 2, Some(1));
        let lips = ("Style", 3, None);
        // All of these were read in the game.
        assert_eq!(found(shadow, "Eyesnagow Detait intensity"), Some("Eyeshadow Detail Intensity"));
        assert_eq!(found(lips, "Lip Gutter \u{3ba}ertection"), Some("Lip Glitter Reflection"));
        assert_eq!(found(lips, "Lip"), Some("a piece"));
        assert_eq!(found(("Hair", 1, None), "Default"), Some("Default Color"));
        assert_eq!(found(shadow, "Lyesnauuw ensity"), None);
        assert_eq!(found(shadow, "EyeshadowGloss"), Some("Eyeshadow Gloss"));
        assert_eq!(found(("Body Shape", 4, None), "ip Height"), Some("Hip Height"));
        // Other settings, not misread ones.
        assert_eq!(found(("Face", 3, Some(0)), "Left Center Color"), None);
        assert_eq!(found(("Face", 5, None), "Hip Size"), None);
        assert_eq!(found(("Style", 2, Some(0)), "Eyeshadow Gloss"), None);
    }

    #[test]
    fn every_name_is_on_one_page() {
        let mut all: Vec<&str> = ALL.iter().flat_map(|p| &p.1.0).map(|n| n.key.as_str()).collect();
        let count = all.len();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), count);
        for name in AT_TIMES.iter().chain(EITHER.iter().copied().flatten()) {
            assert!(all.contains(&key(name).as_str()), "{name}");
        }
    }
}
