//! Records drawn characters with known values, at several window sizes, and checks every one.
//! Real screenshots are worth more: see `samples` below.

mod mock;

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use a2look::menus::Menu;
use a2look::names;
use a2look::places::Place;
use a2look::record::{News, Screen, record};
use a2look::reader::{Page, Reader, Rgb, Value, key};
use a2look::session::{Frame, Look, Session, compare};
use mock::{PAGES, Values};

/// Repeatable made-up numbers.
struct Dice(u64);

impl Dice {
    fn upto(&mut self, n: u64) -> i32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) % n) as i32
    }
}

fn check(w: u32, h: u32, seed: u64, jpeg: bool) {
    let mut dice = Dice(seed);
    let mut want = Values::new();
    for name in PAGES.iter().flat_map(|p| p.iter()).flat_map(|s| s.1.iter()) {
        let v = if name.starts_with('#') {
            Value::Grid { x: dice.upto(181) - 90, y: dice.upto(181) - 90 }
        } else if name.starts_with('@') {
            let game = Rgb([dice.upto(256) as u8, dice.upto(256) as u8, dice.upto(40) as u8]);
            Value::Color { game, web: game.to_web(), hsb: Some(game.hsb()) }
        } else {
            // Ends and lone digits are the hard ones.
            Value::Number([0, 100, dice.upto(101), dice.upto(101), dice.upto(10)][dice.upto(5) as usize])
        };
        want.insert(name, v);
    }
    let mut session = Session::default();
    let mut reader = Reader::new().unwrap();
    for page in PAGES {
        let mut scroll = 0;
        loop {
            let (img, most) = mock::draw(&want, page, scroll, w, h, jpeg);
            for _ in 0..2 {
                session.add(&reader.read(&img).unwrap(), Frame::Live);
            }
            if scroll >= most {
                break;
            }
            scroll = most.min(scroll + 130 + dice.upto(290));
        }
    }
    let mut wrong = Vec::new();
    let mut left = session.items.clone();
    for (section, names) in PAGES.iter().flat_map(|p| p.iter()) {
        for name in names.iter() {
            let k = (Place::tab("Body Shape"), key(section), key(name));
            let Some(e) = left.shift_remove(&k) else {
                wrong.push(format!("missing: {section} / {name}"));
                continue;
            };
            let right = match (&want[name], &e.value) {
                (Value::Grid { x, y }, Value::Grid { x: x2, y: y2 }) => (x - x2).abs() <= 3 && (y - y2).abs() <= 3,
                (a, b) => a == b,
            };
            // A misread is only acceptable when a person is told to check it.
            if !right && e.check.is_none() {
                wrong.push(format!("wrong and not flagged: {e}, should be {}", want[name]));
            } else if !right {
                println!("wrong but flagged: {e}, should be {}", want[name]);
            } else if e.check.is_some() {
                println!("right but flagged: {e}");
            }
        }
    }
    wrong.extend(left.values().filter(|e| e.check.is_none()).map(|e| format!("made up: {e}")));
    assert!(wrong.is_empty(), "{w}x{h}:\n{}", wrong.join("\n"));
}

#[test]
fn full_hd() {
    check(1920, 1080, 1, false);
}

#[test]
fn full_hd_jpeg() {
    check(1920, 1080, 2, true);
}

#[test]
fn quad_hd_jpeg() {
    check(2560, 1440, 3, true);
}

#[test]
fn four_k() {
    check(3840, 2160, 4, false);
}

#[test]
fn ultrawide_21_9() {
    check(3440, 1440, 5, false);
}

#[test]
fn ultrawide_32_9() {
    check(7680, 2160, 6, true);
}

/// The real marker, all over the real grid: on the arrowheads, the middle and past the edge.
#[test]
fn grid_marker_everywhere() {
    let spots = [-100, -97, -93, -88, -80, -45, -6, -2, -1, 0, 1, 3, 12, 60, 85, 91, 95, 99, 100];
    let look = |h: u32, see_through: bool| {
        let mut wrong = Vec::new();
        for x in spots {
            for y in spots {
                let got = a2look::reader::grid_values(&mock::draw_grid(x, y, h, see_through));
                // To the point at full size; a point is a single pixel at 1080 high.
                let slack = if h == 2160 { 0 } else { 1 };
                let right =
                    matches!(got[..], [Value::Grid { x: a, y: b }] if (a - x).abs() <= slack && (b - y).abs() <= slack);
                if !right {
                    wrong.push(format!("{h} {see_through} x {x}, y {y}: {got:?}"));
                }
            }
        }
        wrong
    };
    let mut wrong: Vec<String> = std::thread::scope(|s| {
        let kinds = [1080, 1440, 2160].into_iter().flat_map(|h| [(h, true), (h, false)]);
        let running: Vec<_> = kinds.map(|(h, see)| s.spawn(move || look(h, see))).collect();
        running.into_iter().flat_map(|r| r.join().unwrap()).collect()
    });
    let n = wrong.len();
    wrong.truncate(50);
    assert!(n == 0, "{n} of 2166 wrong:\n{}", wrong.join("\n"));
}

/// Real screenshots: put them in `samples/NAME/` with the true values in `samples/NAME/want.json`,
/// in the format the tool saves. Folders without that file are skipped.
#[test]
fn samples() {
    let Ok(folders) = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/samples")) else { return };
    for folder in folders.map(|f| f.unwrap().path()) {
        let want = folder.join("want.json");
        if !want.exists() {
            continue;
        }
        let want = Look::load(&want).unwrap();
        let files = a2look::list_pictures(std::slice::from_ref(&folder)).unwrap();
        let got = a2look::read_pictures(&files, |_, f, n| assert!(n.is_ok(), "{}: {n:?}", f.display()));
        let wrong = compare(&want, &got.unwrap().to_look(""));
        assert!(wrong.is_empty(), "{}: read -> true\n{}", folder.display(), wrong.join("\n"));
    }
}

/// A real recording: `samples/NAME/NN.png` in order, and in `known.json` what has to be
/// known after each one, as {"NN": {"place / section / label": value}}.
///
/// With `size`, as it would look in a window of another shape: the game keeps the panels at the
/// edges and the tabs in the middle.
fn replay(name: &str, size: Option<(u32, u32)>) {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("samples").join(name);
    let Ok(want) = std::fs::read_to_string(folder.join("known.json")) else { return };
    let want: std::collections::HashMap<String, std::collections::HashMap<String, Value>> =
        serde_json::from_str(&want).unwrap();
    let mut session = Session::default();
    let mut reader = Reader::new().unwrap();
    let mut wrong = Vec::new();
    for f in a2look::list_pictures(&[folder]).unwrap() {
        let mut img = a2look::load_picture(&f).unwrap();
        if let Some((w, h)) = size {
            img = reshape(&img, w, h);
        }
        let page = reader.read(&img).unwrap();
        session.add(&page, Frame::Live);
        session.add(&page, Frame::Live);
        let look = session.to_look("");
        for (name, value) in want.get(f.file_stem().unwrap().to_str().unwrap()).into_iter().flatten() {
            let mut parts = name.rsplitn(3, " / ");
            let (label, section, place) = (parts.next().unwrap(), parts.next().unwrap(), parts.next().unwrap());
            let got = look.settings.get(place).and_then(|t| t.get(section)).and_then(|s| s.get(label));
            let pictured = !matches!(value, Value::Pick { .. }) || look.pictures.contains_key(name);
            if got != Some(value) || !pictured {
                wrong.push(format!("{}: {name} should be {value}, got {got:?}", f.display()));
            }
        }
    }
    // Nothing was skipped in these.
    let skipped: Vec<String> = session.warnings().into_iter().filter(|w| w.contains("too fast")).collect();
    assert!(skipped.is_empty(), "{skipped:#?}");
    let all: Vec<String> = session.items.values().map(|e| e.to_string()).collect();
    assert!(wrong.is_empty(), "{}\nall:\n{}", wrong.join("\n"), all.join("\n"));
    // Every name is one of the game's, as far as those are known.
    let made_up = |k: &&(Place, String, String)| names::on(&k.0).is_some_and(|n| n.section(&k.2).is_none());
    let made_up: Vec<_> = session.items.keys().filter(made_up).collect();
    assert!(made_up.is_empty(), "{made_up:#?}");
}

#[test]
fn recording() {
    replay("recording", None);
}

#[test]
fn tattoos() {
    replay("tattoos", None);
}

fn reshape(img: &image::RgbImage, w: u32, h: u32) -> image::RgbImage {
    use image::imageops::{crop_imm, replace};
    let tall = img.height();
    let wide = w * tall / h;
    // The left panel and the right one with its icons.
    let (left, right) = (490 * tall / 1080, 536 * tall / 1080);
    let mut out = image::RgbImage::new(wide, tall);
    let middle = img.width() / 2 - (wide / 2 - left);
    for (from, width, to) in
        [(0, left, 0), (middle, wide - left - right, left), (img.width() - right, right, wide - right)]
    {
        replace(&mut out, &crop_imm(img, from, 0, width, tall).to_image(), to as i64, 0);
    }
    a2look::cv::resize(&out, w, h)
}

#[test]
fn recording_16_9() {
    replay("recording", Some((1920, 1080)));
}

#[test]
fn recording_21_9() {
    replay("recording", Some((3440, 1440)));
}

#[test]
fn tattoos_16_9() {
    replay("tattoos", Some((2560, 1440)));
}

/// The real Hair > Dye page with a hue of three digits, scrolled until only the bottom of the
/// color picker is left. "H 391" is then white text where the headings are.
#[test]
fn half_a_color_picker_is_no_heading() {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/half-picker/dye.png");
    if !file.exists() {
        return;
    }
    let img = a2look::load_picture(&file).unwrap();
    let (w, x) = (img.width(), img.width() - 2 * 440);
    let mut reader = Reader::new().unwrap();
    // How far it's scrolled, at 2160 high: past the strip, past the codes, and into H, S and B.
    for by in [560, 610, 640] {
        let mut scrolled = img.clone();
        let panel = image::imageops::crop_imm(&img, x, 286 + by, w - x, 1546 - by).to_image();
        let below = image::RgbImage::new(w - x, by);
        image::imageops::replace(&mut scrolled, &panel, x as i64, 286);
        image::imageops::replace(&mut scrolled, &below, x as i64, (1832 - by) as i64);
        if let Ok(folder) = std::env::var("SAVE_SCROLLED") {
            scrolled.save(format!("{folder}/{by}.png")).unwrap();
        }
        let mut session = Session::default();
        session.add(&reader.read(&scrolled).unwrap(), Frame::Alone);
        let all: Vec<String> = session.items.values().map(|e| e.to_string()).collect();
        assert!(all.contains(&"Hair / Dye / Hair Gloss: 50".to_string()), "{by}: {all:?}");
        assert!(!all.iter().any(|e| e.contains("/ H") && !e.contains("/ Hair")), "{by}: {all:?}");
    }
}

/// A game that shows these pictures, each for a while, and then stops the recording.
struct Player<'a> {
    pictures: Vec<(u64, image::RgbImage)>,
    started: Option<Instant>,
    stop: &'a AtomicBool,
}

impl Screen for Player<'_> {
    fn size(&mut self) -> Option<(i32, i32)> {
        let img = &self.pictures[0].1;
        Some((img.width() as i32, img.height() as i32))
    }

    fn grab(&mut self, x: i32, y: i32, w: i32, h: i32) -> anyhow::Result<image::RgbImage> {
        let mut left = self.started.get_or_insert_with(Instant::now).elapsed();
        let now = self.pictures.iter().find(|(ms, _)| {
            let there = left < Duration::from_millis(*ms);
            left = left.saturating_sub(Duration::from_millis(*ms));
            there
        });
        if now.is_none() {
            self.stop.store(true, Ordering::SeqCst);
        }
        let img = &now.or(self.pictures.last()).unwrap().1;
        Ok(image::imageops::crop_imm(img, x as u32, y as u32, w as u32, h as u32).to_image())
    }
}

/// One long page, scrolled to each of these spots and held there for less than half a second.
fn scroll_quickly(spots: &[i32]) -> (Values, Session) {
    let spots: Vec<_> = spots.iter().map(|&s| (s, 450)).collect();
    scroll(&spots, |_| {})
}

/// The same, held for this many ms at each spot.
fn scroll(spots: &[(i32, u64)], tell: impl FnMut(News)) -> (Values, Session) {
    let page: Vec<_> = PAGES.iter().flat_map(|p| p.iter().copied()).collect();
    let mut dice = Dice(7);
    let mut want = Values::new();
    for name in page.iter().flat_map(|s| s.1.iter()) {
        let game = Rgb([120, 40, 9]);
        want.insert(
            name,
            match name.chars().next() {
                Some('#') => Value::Grid { x: 40, y: -30 },
                Some('@') => Value::Color { game, web: game.to_web(), hsb: Some(game.hsb()) },
                _ => Value::Number(dice.upto(101)),
            },
        );
    }
    let draw = |scroll: i32| mock::draw(&want, &page, scroll, 1920, 1080, false).0;
    let mut pictures = Vec::new();
    let mut before = spots[0].0;
    for &(spot, held) in spots {
        // On the way there.
        pictures.extend([1, 2, 3].map(|i| (50, draw(before + (spot - before) * i / 4))));
        pictures.push((held, draw(spot)));
        before = spot;
    }
    let stop = AtomicBool::new(false);
    let session = record(Player { pictures, started: None, stop: &stop }, &stop, tell).unwrap();
    (want, session)
}

#[test]
fn a_quick_scroller() {
    let spots: Vec<i32> = (0..8).map(|i| i * 400).collect();
    let (want, session) = scroll_quickly(&spots);
    for (name, value) in &want {
        let read = session.items.iter().find(|(k, _)| k.2 == key(name));
        let right = read.is_some_and(|(_, e)| a2look::session::same(&e.value, value));
        assert!(right, "{name} should be {value}, got {:?}", read.map(|r| r.1.to_string()));
    }
    assert!(session.warnings().is_empty(), "{:#?}", session.warnings());
}

#[test]
fn a_skipped_part_is_warned_about() {
    let skipped = |s: &Session| s.warnings().iter().filter(|w| w.contains("too fast")).count();
    let (_, session) = scroll_quickly(&[0, 1500]);
    assert_eq!(skipped(&session), 1, "{:#?}", session.warnings());
    // Saved anyway, it's still on the page.
    assert!(session.to_look("").check_these.iter().any(|c| c.contains("too fast")));
    let (_, session) = scroll_quickly(&[0, 1500, 500, 1000]);
    assert_eq!(skipped(&session), 0, "{:#?}", session.warnings());
}

/// Too fast at first, so a lot is missing. Going back over the page fills it in while recording.
#[test]
fn going_back_fills_in_what_was_missing() {
    let quick = (0..8).map(|i| (i * 400, 120));
    let back = (0..8).rev().map(|i| (i * 400, 450));
    let mut trees = Vec::new();
    let spots: Vec<_> = quick.chain(back).collect();
    let (want, session) = scroll(&spots, |news| {
        if let News::Tree(t) = news {
            trees.push(*t);
        }
    });
    let most = trees.iter().map(|t| t.doubts()).max().unwrap();
    assert!(most > 3, "only {most} were ever missing");
    let last = trees.last().unwrap();
    assert_eq!(last.doubts(), 0, "{last:#?}");
    assert_eq!(*last, session.outline());
    let page = last.branches.iter().find(|b| b.name == "Body Shape").unwrap();
    let leaves: Vec<_> = page.branches.iter().flat_map(|b| &b.leaves).collect();
    assert_eq!(leaves.len(), want.len());
    // Everything is where it is in the game, whatever order it was read in.
    let order = PAGES.iter().flat_map(|p| p.iter()).flat_map(|s| s.1.iter()).map(|n| n.trim_start_matches(['#', '@']));
    assert_eq!(leaves.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), order.collect::<Vec<_>>());
}

/// Real pages with a color picker right under the small icons, where the line under the open
/// icon is harder to see. They mustn't end up on a page of their own.
#[test]
fn a_color_picker_under_the_small_icons() {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/tattoos/41.png");
    if !file.exists() {
        return;
    }
    let img = a2look::load_picture(&file).unwrap();
    let (w, x) = (img.width(), img.width() - 2 * 430);
    let mut reader = Reader::new().unwrap();
    for by in [0, 10, 14, 40] {
        let mut scrolled = img.clone();
        let panel = image::imageops::crop_imm(&img, x, 410 + by, w - x, 1422 - by).to_image();
        image::imageops::replace(&mut scrolled, &panel, x as i64, 410);
        let page = reader.read(&scrolled).unwrap();
        assert_eq!(page.row.and_then(|r| r.open), Some(0), "scrolled by {by}");
    }
}

/// After a click on another small icon, the game can still show the old page for a while.
#[test]
fn an_old_page_under_a_new_icon() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/recording");
    if !folder.exists() {
        return;
    }
    // Face Type > Shape and Face Type > Ears, and the ears still there with the icon of Shape.
    let load = |n| a2look::load_picture(&folder.join(n)).unwrap();
    let (shape, ears) = (load("05.png"), load("06.png"));
    let mut late = shape.clone();
    let (x, y) = (shape.width() - 2 * 430, 2 * 206);
    let panel = image::imageops::crop_imm(&ears, x, y, 2 * 430, 2 * 920 - y).to_image();
    image::imageops::replace(&mut late, &panel, x as i64, y as i64);
    let mut reader = Reader::new().unwrap();
    let [shape, ears, late] = [shape, ears, late].map(|p| reader.read(&p).unwrap());
    let run = |pages: &[&a2look::reader::Page]| {
        let mut session = Session::default();
        pages.iter().for_each(|p| drop(session.add(p, Frame::Held)));
        let all: Vec<String> = session.items.values().map(|e| e.to_string()).collect();
        assert!(all.iter().any(|e| e.starts_with("Face / Face Type / Ears / Ears / Earlobe Length")), "{all:#?}");
        assert!(!all.iter().any(|e| e.starts_with("Face / Face Type / Shape") && e.contains("Ear")), "{all:#?}");
        assert!(all.iter().any(|e| e.starts_with("Face / Face Type / Shape / Cheeks / Cheek")), "{all:#?}");
        // These pictures only show a part of each page.
        let warnings: Vec<_> = session.warnings().into_iter().filter(|w| !w.contains("never in view")).collect();
        assert!(warnings.is_empty(), "{warnings:#?}");
    };
    run(&[&ears, &late, &shape]);
    run(&[&ears, &late, &late, &late, &shape, &ears]);
    // The old page wasn't seen before, so this can't be known yet. Later it is.
    run(&[&shape, &late, &shape, &ears, &ears]);
    // Known from before, but not the last thing that was seen.
    run(&[&ears, &shape, &late, &shape]);
    run(&[&late, &shape, &shape, &ears, &ears, &ears]);
}

/// A view of one of the makeup pages: which page, and how far it's scrolled down.
type Shown = (usize, i32);

/// The pages of Style with makeup, as read at every step of the mouse wheel.
struct Makeup {
    want: Values,
    seen: std::collections::HashMap<Shown, Page>,
    /// How far down each page goes.
    most: Vec<i32>,
}

const WHEEL: i32 = 60;

impl Makeup {
    fn read() -> Self {
        let mut dice = Dice(3);
        let mut want = Values::new();
        for name in mock::MAKEUP.iter().flat_map(|p| p.2.iter()).flat_map(|s| s.1.iter()) {
            // Most of it is hardly ever changed, so it's all the same.
            let glitter = name.contains("Glitter");
            let game = match name {
                _ if glitter => Rgb([0x84; 3]),
                _ if ["Eyeliner", "Mole", "Freckle", "Detail"].iter().any(|n| name.contains(n)) => Rgb([0; 3]),
                _ if ["@Base", "@Accent"].iter().any(|n| name.starts_with(n)) => Rgb([255; 3]),
                _ => Rgb([dice.upto(256) as u8, dice.upto(90) as u8, 24]),
            };
            let value = match name.chars().next() {
                Some('#') => Value::Grid { x: -88, y: -88 },
                Some('@') => Value::Color { game, web: game.to_web(), hsb: Some(game.hsb()) },
                Some('%') => Value::Pick { pick: if name.contains("Contour") { 4 } else { 1 } },
                _ if glitter => Value::Number(if name.contains("Size") { 56 } else { 55 }),
                _ => Value::Number([0, 50, 70, 90, dice.upto(101)][dice.upto(5) as usize]),
            };
            want.insert(name, value);
        }
        let draw = |page: usize, scroll| mock::draw(&want, mock::MAKEUP[page].2, scroll, 1920, 1080, false);
        let most: Vec<i32> = (0..mock::MAKEUP.len()).map(|p| draw(p, 0).1).collect();
        let down = |(p, &most): (usize, &i32)| (0..=most / WHEEL).map(move |i| (p, i * WHEEL)).chain([(p, most)]);
        let views: Vec<Shown> = most.iter().enumerate().flat_map(down).collect();
        let menu = |open, n| Menu { open: Some(open), icons: vec![image::RgbImage::new(4, 4); n], tip: None };
        let read = |views: &[Shown]| {
            let mut reader = Reader::new().unwrap();
            let one = |&(page, scroll): &Shown| {
                let (img, (icon, small, _)) = (draw(page, scroll).0, mock::MAKEUP[page]);
                if let Ok(folder) = std::env::var("SAVE_MAKEUP") {
                    img.save(format!("{folder}/{icon}-{}-{scroll:04}.png", small.unwrap_or(0))).unwrap();
                }
                let mut seen = reader.read(&img).unwrap();
                seen.tab = Some("Style".into());
                seen.column = Some(menu(icon, 7));
                seen.row = small.map(|s| menu(s, if icon == 5 { 3 } else { 2 }));
                ((page, scroll), seen)
            };
            views.iter().map(one).collect::<Vec<_>>()
        };
        let seen = std::thread::scope(|s| {
            let read = &read;
            let running: Vec<_> = views.chunks(views.len().div_ceil(8)).map(|v| s.spawn(move || read(v))).collect();
            running.into_iter().flat_map(|r| r.join().unwrap()).collect()
        });
        Self { want, seen, most }
    }

    fn draw(&self, (page, scroll): Shown) -> image::RgbImage {
        mock::draw(&self.want, mock::MAKEUP[page].2, scroll, 1920, 1080, false).0
    }

    fn session(&self, walk: &[Shown], frame: Frame) -> Session {
        let mut session = Session::default();
        walk.iter().for_each(|v| drop(session.add(&self.seen[v], frame)));
        session
    }

    /// Scrolls over a page from top to bottom, this far at a time.
    fn down(&self, page: usize, step: i32) -> Vec<Shown> {
        let most = self.most[page];
        (0..).map(|i| i * step).take_while(|&y| y < most).chain([most]).map(|y| (page, y)).collect()
    }

    /// What was read wrongly, and what wasn't read of all of it.
    fn wrong(&self, session: &Session) -> (Vec<String>, Vec<String>) {
        let (mut wrong, mut missing) = (Vec::new(), session.warnings());
        // There's no drawing of these pages.
        missing.retain(|w| !w.starts_with("Style / Face Art/Scar / Tattoos: ") && !w.starts_with("Style / Face Art/Scar / Scars: "));
        let mut left = session.items.clone();
        for (icon, small, page) in mock::MAKEUP {
            let on = Place { tab: "Style".into(), icon: Some(*icon), small: *small };
            for (section, name) in page.iter().flat_map(|(s, names)| names.iter().map(move |n| (s, n))) {
                match left.shift_remove(&(on.clone(), key(section), key(name))) {
                    Some(e) if a2look::session::same(&e.value, &self.want[name]) => {}
                    // Like a graph that's half out of view.
                    Some(e) if e.check.is_some() => missing.push(e.to_string()),
                    Some(e) => wrong.push(format!("should be {}: {e}", self.want[name])),
                    None => missing.push(format!("not there: {icon} / {small:?} / {section} / {name}")),
                }
            }
        }
        for e in left.values() {
            // Not even a name that's cut off by the edge, as the game's names are known.
            (if e.check.is_some() { &mut missing } else { &mut wrong }).push(format!("made up: {e}"));
        }
        (wrong, missing)
    }
}

/// "Eyeshadow Intensity" was once saved as "Lyesnauuw ensity", as the edge of the list hid a part of it.
#[test]
fn names_half_hidden_by_the_edge() {
    let (icon, small, page) = mock::MAKEUP[3];
    let game = Rgb([48, 13, 23]);
    let value = |(i, name): (usize, &&'static str)| {
        let value = match name.chars().next() {
            Some('#') => Value::Grid { x: 20, y: 40 },
            Some('@') => Value::Color { game, web: game.to_web(), hsb: Some(game.hsb()) },
            Some('%') => Value::Pick { pick: 2 },
            _ => Value::Number(11 + 4 * i as i32),
        };
        (*name, value)
    };
    let want: Values = page.iter().flat_map(|s| s.1).enumerate().map(value).collect();
    // Eyeshadow Intensity, Gloss and Reflection go by, and Eyeshadow Detail Color.
    let views: Vec<i32> = (640..=800).chain(1955..=1990).step_by(3).collect();
    let menu = |open, n| Menu { open: Some(open), icons: vec![image::RgbImage::new(4, 4); n], tip: None };
    let look = |scroll: i32, reader: &mut Reader| {
        reader.reset(); // or it depends on the view before
        let mut seen = reader.read(&mock::draw(&want, page, scroll, 1920, 1080, false).0).unwrap();
        (seen.tab, seen.column, seen.row) = (Some("Style".into()), Some(menu(icon, 7)), small.map(|s| menu(s, 2)));
        let mut session = Session::default();
        session.add(&seen, Frame::Held);
        let real = |k: &str| want.iter().find(|w| key(w.0) == k).map(|w| w.1);
        let wrong = |(k, e): (&(Place, String, String), &a2look::session::Entry)| {
            let right = real(&k.2).is_some_and(|v| e.check.is_some() || a2look::session::same(v, &e.value));
            (!right).then(|| format!("{scroll}: {e}"))
        };
        let misread = seen.rows.iter().filter(|r| real(&key(&r.label)).is_none()).count();
        (session.items.iter().filter_map(wrong).collect::<Vec<_>>(), misread)
    };
    let (wrong, misread): (Vec<_>, Vec<_>) = std::thread::scope(|s| {
        let look = &look;
        let some = |views: Vec<i32>| {
            s.spawn(move || {
                let mut reader = Reader::new().unwrap();
                views.into_iter().map(|v| look(v, &mut reader)).collect::<Vec<_>>()
            })
        };
        let running: Vec<_> = views.chunks(views.len().div_ceil(8)).map(|v| some(v.to_vec())).collect();
        running.into_iter().flat_map(|r| r.join().unwrap()).unzip()
    });
    let wrong = wrong.concat();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(misread.iter().sum::<usize>() > 0, "no name was ever misread, so this checks nothing");
}

/// Another program's window over the game, with text and bars like settings.
#[test]
fn text_over_the_game_is_no_setting() {
    let (page, mut want) = (PAGES[0], Values::new());
    want.extend(page.iter().flat_map(|s| s.1.iter()).map(|n| (*n, Value::Number(40))));
    let mut img = mock::draw(&want, page, 0, 1920, 1080, false).0;
    let window = image::imageops::crop_imm(&img, 1470, 150, 440, 500).to_image();
    image::imageops::replace(&mut img, &window, 130, 300);
    image::imageops::replace(&mut img, &window, 900, 300);
    let read = Reader::new().unwrap().read(&img).unwrap();
    let count = page.iter().map(|s| s.1.len()).sum::<usize>();
    let rows: Vec<_> = read.rows.iter().map(|r| (r.side, &r.label, r.y)).collect();
    assert_eq!(rows.len(), count, "{rows:#?}");
}

/// The name of an icon under the mouse can lie over the panel. It once became a heading.
#[test]
fn an_icons_name_is_no_heading() {
    let page = mock::MAKEUP[6].2;
    let mut want = Values::new();
    for name in page.iter().flat_map(|s| s.1.iter()) {
        let game = Rgb([255; 3]);
        let value = match name.chars().next() {
            Some('%') => Value::Pick { pick: 1 },
            Some('@') => Value::Color { game, web: game.to_web(), hsb: Some(game.hsb()) },
            _ => Value::Number(40),
        };
        want.insert(name, value);
    }
    let mut img = mock::draw(&want, page, 200, 1920, 1080, false).0;
    let read = |img: &image::RgbImage| Reader::new().unwrap().read(img).unwrap();
    let before = read(&img);
    mock::tooltip(&mut img, 1920 - 526 + 84, 285, "Mole / Freckle");
    let after = read(&img);
    assert!(after.column.as_ref().is_none_or(|c| c.tip.as_ref().is_none_or(|t| t.1.contains("Mole"))));
    assert!(!after.marks.iter().any(|m| m.name.contains("Mole")), "{:?}", after.marks);
    let sections = |p: &Page| p.rows.iter().map(|r| (r.label.clone(), r.section.clone())).collect::<Vec<_>>();
    assert!(!sections(&before).is_empty());
    assert_eq!(sections(&before), sections(&after));
}

/// Tries `walk` with many seeds, eight at a time. It gives what went wrong, by kind.
fn in_many_ways<const N: usize>(walk: impl Fn(&mut Reader, u64) -> [(&'static str, Vec<String>); N] + Sync) {
    let walks: u64 = std::env::var("WALKS").map_or(24, |n| n.parse().unwrap());
    let (next, bad) = (AtomicU64::new(0), Mutex::new(std::collections::BTreeMap::new()));
    std::thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| {
                let mut reader = Reader::new().unwrap();
                while let Some(seed) = Some(next.fetch_add(1, Ordering::SeqCst)).filter(|&n| n < walks) {
                    for (kind, lines) in walk(&mut reader, seed) {
                        for l in lines {
                            bad.lock().unwrap().entry(format!("{kind}: {l}")).or_insert_with(Vec::new).push(seed);
                        }
                    }
                }
            });
        }
    });
    let bad = bad.into_inner().unwrap();
    assert!(bad.is_empty(), "{bad:#?}");
}

/// Real pages lost settings because of this: they were taken for another block, or another page.
#[test]
fn pages_that_look_alike() {
    let makeup = Makeup::read();
    let pages = makeup.most.len();
    let walk = |seed: u64| {
        let mut dice = Dice(seed);
        // First in any way: some pages twice, others not at all, up and down, with parts left out.
        let mut walk = Vec::new();
        for _ in 0..dice.upto(8) {
            let page = dice.upto(pages as u64) as usize;
            let all = makeup.down(page, WHEEL);
            // A page opens at its top.
            let mut at = 0i32;
            for _ in 0..1 + dice.upto(8) {
                walk.push(all[at as usize]);
                at = (at + dice.upto(26) - 9).clamp(0, all.len() as i32 - 1);
            }
        }
        let early = makeup.wrong(&makeup.session(&walk, Frame::Held)).0;
        // Then slowly over everything.
        let first = dice.upto(pages as u64) as usize;
        for page in (0..pages).map(|p| (p + first) % pages) {
            let step = WHEEL * (3 + dice.upto(4));
            let mut all = makeup.down(page, step);
            if dice.upto(3) == 0 {
                all.reverse();
            }
            walk.extend(all);
        }
        let (wrong, missing) = makeup.wrong(&makeup.session(&walk, Frame::Held));
        [("early", early), ("wrong", wrong), ("missing", missing)]
    };
    in_many_ways(|_, seed| walk(seed));
}

/// After a click on another icon, the old page shows under it for a moment, whole or partly replaced.
/// What's seen then says nothing about the new page.
#[test]
fn old_pages_under_new_icons() {
    let makeup = Makeup::read();
    let pages = makeup.most.len();
    let walk = |reader: &mut Reader, seed: u64| {
        let mut dice = Dice(seed + 1000);
        let mut session = Session::default();
        let mut before: Option<Shown> = None;
        let first = dice.upto(pages as u64) as usize;
        // Every page once, and then some of them again.
        let mut order: Vec<usize> = (0..pages).map(|p| (p + first) % pages).collect();
        (0..dice.upto(4)).for_each(|_| order.push(dice.upto(pages as u64) as usize));
        for page in order {
            let all = makeup.down(page, WHEEL * (3 + dice.upto(4)));
            if let Some(old) = before.filter(|b| b.0 != page) {
                let mut late = makeup.seen[&old].clone();
                let mut frame = if dice.upto(2) == 0 { Frame::Passing } else { Frame::Held };
                if dice.upto(2) == 0 {
                    let (mut img, new) = (makeup.draw(old), makeup.draw(all[0]));
                    let edge = 200 + dice.upto(600) as u32;
                    let y = if dice.upto(2) == 0 { 0 } else { edge };
                    let height = if y == 0 { edge } else { 1080 - edge };
                    let part = image::imageops::crop_imm(&new, 0, y, 1920, height).to_image();
                    image::imageops::replace(&mut img, &part, 0, y as i64);
                    (late, frame) = (reader.read(&img).unwrap(), Frame::Passing);
                }
                let new = &makeup.seen[&all[0]];
                (late.tab, late.column, late.row) = (new.tab.clone(), new.column.clone(), new.row.clone());
                session.add(&late, frame);
            }
            all.iter().for_each(|v| drop(session.add(&makeup.seen[v], Frame::Held)));
            before = all.last().copied();
        }
        let (wrong, missing) = makeup.wrong(&session);
        [("wrong", wrong), ("missing", missing)]
    };
    in_many_ways(walk);
}
