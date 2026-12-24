//! Reads AION 2's character customization sliders from the screen or from screenshots.
//! Only pictures are looked at: nothing touches the game's memory, files or input.

pub mod cv;
pub mod lists;
pub mod menus;
pub mod names;
pub mod ocr;
pub mod outline;
pub mod page;
pub mod places;
pub mod reader;
pub mod record;
pub mod screen;
pub mod scroll;
pub mod session;

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use image::RgbImage;

pub const PICTURES: [&str; 5] = ["png", "jpg", "jpeg", "webp", "bmp"];

pub fn load_picture(path: &Path) -> Result<RgbImage> {
    let open = || -> image::ImageResult<_> { image::ImageReader::open(path)?.with_guessed_format()?.decode() };
    Ok(open().with_context(|| format!("can't read {}", path.display()))?.into_rgb8())
}

/// Replaces each folder by the pictures in it.
pub fn list_pictures(paths: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for p in paths {
        if !p.is_dir() {
            out.push(p.clone());
            continue;
        }
        let mut inside = Vec::new();
        for f in std::fs::read_dir(p).with_context(|| format!("can't open {}", p.display()))? {
            let f = f?.path();
            if f.extension().is_some_and(|e| PICTURES.iter().any(|p| e.eq_ignore_ascii_case(p))) {
                inside.push(f);
            }
        }
        inside.sort();
        out.append(&mut inside);
    }
    Ok(out)
}

/// Reads screenshots of one character. `progress` gets the picture's number and its settings,
/// or why it couldn't be opened.
pub fn read_pictures(
    files: &[PathBuf],
    mut progress: impl FnMut(usize, &Path, Result<usize>),
) -> Result<session::Session> {
    let mut session = session::Session::default();
    let mut reader = reader::Reader::new()?;
    for (i, f) in files.iter().enumerate() {
        match load_picture(f) {
            Ok(img) => {
                let page = reader.read(&img)?;
                session.add(&page, session::Frame::Alone);
                progress(i + 1, f, Ok(page.rows.len()));
            }
            Err(e) => progress(i + 1, f, Err(e)),
        }
    }
    Ok(session)
}
