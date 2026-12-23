//! Recording. One thread watches the settings panel, and takes a picture of the whole game each
//! time the panel holds still. The other one reads those pictures, which takes much longer, so it
//! can run behind while the user clicks and scrolls on.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

use anyhow::Result;
use image::RgbImage;

use crate::outline::Branch;
use crate::reader::Reader;
use crate::screen;
use crate::session::{Frame, Session};

/// How long the panel has to hold still. While it fades in, or right after a click, it can still
/// show what was there before.
const HOLD: Duration = Duration::from_millis(250);
/// Between two looks at the panel.
const LOOK: Duration = Duration::from_millis(50);
/// Between two pictures while there's nothing else to read.
const IDLE: Duration = Duration::from_millis(300);
/// Between two pictures while the panel keeps changing. About as fast as they're read.
const PASSING: Duration = Duration::from_millis(600);
/// More of those aren't taken while this many views wait to be read.
const FEW: usize = 5;
/// Pictures waiting to be read may take this much memory: 30 of a 7680x2160 screen.
const ROOM: usize = 1_500_000_000;

/// Where the pictures come from.
pub trait Screen: Send {
    /// The game's width and height, or None when it can't be seen.
    fn size(&mut self) -> Option<(i32, i32)>;
    /// Copies a part of the game: left, top, width, height.
    fn grab(&mut self, x: i32, y: i32, w: i32, h: i32) -> Result<RgbImage>;
}

/// The real game.
#[derive(Default)]
pub struct Game(Option<screen::Area>);

impl Screen for Game {
    fn size(&mut self) -> Option<(i32, i32)> {
        self.0 = screen::find_game();
        self.0.map(|a| (a.width, a.height))
    }

    fn grab(&mut self, x: i32, y: i32, width: i32, height: i32) -> Result<RgbImage> {
        let at = self.0.map_or((0, 0), |a| (a.x, a.y));
        screen::grab(screen::Area { x: at.0 + x, y: at.1 + y, width, height })
    }
}

/// What there is to tell while recording.
pub enum News {
    Status(String),
    /// Everything read and everything missing. Comes each time any of it changes.
    Tree(Box<Branch>),
    /// Everything that isn't fully read at the moment.
    Warnings(Vec<String>),
    /// How many views still have to be read.
    Behind(usize),
}

enum Shot {
    /// The panel held still.
    Held(RgbImage),
    /// The panel didn't hold still. Shows what went by without being read.
    Passing(RgbImage),
    /// Just what's on screen now, as there was nothing else to read.
    Now(RgbImage),
    NoGame,
}

/// The settings panel and the icons beside it, at 1080 high, to see whether anything changed.
struct Look {
    w: usize,
    data: Vec<u8>,
}

const CELL: usize = 8;

impl Look {
    /// Where to look in a window of this size: left, top, width, height.
    fn area(w: i32, h: i32) -> (i32, i32, i32, i32) {
        let part = |n: i32| h * n / 1080;
        let width = part(532).min(w);
        (w - width, part(140), width, part(920) - part(140))
    }

    fn new(img: &RgbImage, game_height: i32) -> Self {
        let step = (game_height as f32 / 1080.0).max(1.0);
        let at = |i: usize| ((i as f32 + 0.5) * step) as u32;
        let (w, h) = ((img.width() as f32 / step) as usize, (img.height() as f32 / step) as usize);
        let light = |x, y| {
            let p = img.get_pixel(at(x).min(img.width() - 1), at(y).min(img.height() - 1)).0;
            ((p[0] as u32 * 3 + p[1] as u32 * 6 + p[2] as u32) / 10) as u8
        };
        Self { w, data: (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).map(|(x, y)| light(x, y)).collect() }
    }

    /// Whether both show the same settings. The mouse pointer sparkles all the time, so changes
    /// that fit in two small squares don't count: where it was and where it is.
    fn same(&self, other: &Self) -> bool {
        if (self.w, self.data.len()) != (other.w, other.data.len()) {
            return false;
        }
        const SMALL: usize = 8; // smaller than a picture to pick from, as its outline has to count
        let mut squares: Vec<[usize; 4]> = Vec::new();
        let both = self.data.chunks(self.w * CELL).zip(other.data.chunks(self.w * CELL));
        for (y, (a, b)) in both.enumerate() {
            let mut sums = vec![0u32; self.w.div_ceil(CELL)];
            for (i, (a, b)) in a.iter().zip(b).enumerate() {
                sums[i % self.w / CELL] += a.abs_diff(*b) as u32;
            }
            for x in (0..sums.len()).filter(|&x| sums[x] > 10 * (CELL * CELL) as u32) {
                let grown = |s: &[usize; 4]| [s[0].min(x), s[1].min(y), s[2].max(x), s[3].max(y)];
                let fits = |s: &&mut [usize; 4]| {
                    let g = grown(s);
                    g[2] - g[0] < SMALL && g[3] - g[1] < SMALL
                };
                if let Some(s) = squares.iter_mut().find(fits) {
                    *s = grown(s);
                } else if squares.len() < 2 {
                    squares.push([x, y, x, y]);
                } else {
                    return false;
                }
            }
        }
        true
    }
}

/// Reads the character on screen until `stop`. What was seen by then is still read to the end.
pub fn record(screen: impl Screen, stop: &AtomicBool, mut tell: impl FnMut(News)) -> Result<Session> {
    let reader = Reader::new()?;
    let (to, shots) = channel();
    let shared = Shared { stop, failed: AtomicBool::new(false), hungry: AtomicBool::new(true), behind: 0.into() };
    std::thread::scope(|s| {
        let watching = s.spawn(|| watch(screen, &shared, to));
        let session = read(reader, &shared, shots, &mut tell);
        shared.failed.store(true, SeqCst); // or done: there's nobody left to watch for
        watching.join().unwrap_or_else(|e| std::panic::resume_unwind(e))?;
        session
    })
}

struct Shared<'a> {
    stop: &'a AtomicBool,
    failed: AtomicBool,
    /// Everything is read, so any picture is welcome.
    hungry: AtomicBool,
    /// How many views that held still aren't read yet.
    behind: AtomicUsize,
}

/// What the panel shows since it last changed.
struct View {
    look: Look,
    since: Instant,
    /// The whole game, taken as soon as the panel stopped.
    picture: Option<RgbImage>,
}

fn watch(mut screen: impl Screen, shared: &Shared, to: Sender<Shot>) -> Result<()> {
    let mut view: Option<View> = None;
    let mut sent: Option<Look> = None;
    let mut last = Instant::now();
    while !shared.stop.load(SeqCst) && !shared.failed.load(SeqCst) {
        let started = Instant::now();
        let behind = shared.behind.load(SeqCst);
        let passing = |rest| behind < FEW && last.elapsed() >= rest;
        let idle = shared.hungry.load(SeqCst) && last.elapsed() >= IDLE;
        let mut shot = None;
        if let Some((w, h)) = screen.size() {
            let (x, y, width, height) = Look::area(w, h);
            let look = Look::new(&screen.grab(x, y, width, height)?, h);
            let new = !sent.as_ref().is_some_and(|s| s.same(&look));
            match &mut view {
                Some(v) if v.look.same(&look) => {
                    let room = behind * (w * h * 3) as usize <= ROOM;
                    if !new {
                        if idle {
                            shot = Some(Shot::Now(screen.grab(0, 0, w, h)?));
                        }
                    } else if v.picture.is_none() && room {
                        let img = screen.grab(0, 0, w, h)?;
                        let part = image::imageops::crop_imm(&img, x as u32, y as u32, width as u32, height as u32);
                        // It may have gone on just now.
                        if v.look.same(&Look::new(&part.to_image(), h)) {
                            v.picture = Some(img);
                        }
                    } else if v.since.elapsed() >= HOLD
                        && let Some(img) = v.picture.take()
                    {
                        sent = Some(look);
                        shot = Some(Shot::Held(img));
                    }
                }
                _ => {
                    let before = view.replace(View { look, since: started, picture: None });
                    if let Some(img) = before.and_then(|v| v.picture).filter(|_| passing(PASSING)) {
                        shot = Some(Shot::Passing(img));
                    } else if new && passing(PASSING * 2) {
                        shot = Some(Shot::Passing(screen.grab(0, 0, w, h)?)); // it never stops
                    }
                }
            }
        } else if idle {
            shot = Some(Shot::NoGame);
        }
        if let Some(shot) = shot {
            last = Instant::now();
            if matches!(shot, Shot::Held(_) | Shot::Passing(_)) {
                shared.behind.fetch_add(1, SeqCst);
            }
            shared.hungry.store(false, SeqCst);
            if to.send(shot).is_err() {
                break;
            }
        }
        std::thread::sleep(LOOK.saturating_sub(started.elapsed()).max(Duration::from_millis(5)));
    }
    Ok(())
}

fn read(mut reader: Reader, shared: &Shared, shots: Receiver<Shot>, tell: &mut impl FnMut(News)) -> Result<Session> {
    let mut session = Session::default();
    let (mut said, mut warned, mut left) = (String::new(), Vec::new(), 0);
    let mut drawn = Branch::default();
    loop {
        let shot = match shots.try_recv() {
            Err(TryRecvError::Empty) => {
                shared.hungry.store(true, SeqCst);
                shots.recv().ok()
            }
            shot => shot.ok(),
        };
        let Some(shot) = shot else { return Ok(session) };
        let frame = match &shot {
            Shot::Held(_) => Frame::Held,
            Shot::Passing(_) => Frame::Passing,
            _ => Frame::Live,
        };
        let page = match shot {
            Shot::Held(img) | Shot::Passing(img) | Shot::Now(img) => Some(reader.read(&img)?),
            Shot::NoGame => None,
        };
        if let Some(page) = page.as_ref().filter(|p| p.customizing) {
            session.add(page, frame);
            // Also when nothing was added: something may have been corrected or gone missing.
            let tree = session.outline();
            if tree != drawn {
                tell(News::Tree(Box::new(tree.clone())));
                drawn = tree;
            }
        }
        let warnings = session.warnings();
        if warnings != warned {
            tell(News::Warnings(warnings.clone()));
            warned = warnings;
        }
        let waited = frame != Frame::Live;
        let behind = if waited { shared.behind.fetch_sub(1, SeqCst) - 1 } else { shared.behind.load(SeqCst) };
        if behind != left {
            tell(News::Behind(behind));
            left = behind;
        }
        let n = session.items.len();
        let now = match page {
            None => "Can't see the AION 2 window. Is it running and not minimized?".to_string(),
            _ if behind > 1 => format!("{n} settings read, {behind} more views to read. You can go on meanwhile."),
            Some(p) if !p.customizing || p.rows.is_empty() && p.lists.is_empty() => {
                format!("{n} settings read. No settings on screen right now.")
            }
            _ => format!(
                "{n} settings read. Click through each icon and scroll to the bottom, holding still for a moment \
                 on every view. Then press Stop."
            ),
        };
        if now != said {
            tell(News::Status(now.clone()));
            said = now;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mouse_pointer_does_not_count_as_a_change() {
        let look = |spots: &[(i64, i64, u32)]| {
            let mut img = RgbImage::new(532, 780);
            for &(x, y, size) in spots {
                image::imageops::replace(&mut img, &RgbImage::from_pixel(size, size, image::Rgb([200; 3])), x, y);
            }
            Look::new(&img, 1080)
        };
        let empty = look(&[]);
        assert!(empty.same(&look(&[(100, 300, 50)])));
        assert!(look(&[(400, 20, 50)]).same(&look(&[(100, 300, 50)])), "it moved");
        // A setting's name, handle and number.
        assert!(!empty.same(&look(&[(110, 300, 14), (300, 325, 14), (470, 325, 14)])));
        assert!(!empty.same(&look(&[(100, 300, 74)])), "another pick");
    }
}
