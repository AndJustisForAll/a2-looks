//! The command line: read screenshots, compare two saved looks, test the screen capture.

use std::path::PathBuf;
use std::time::Instant;

use a2look::session::{Look, compare};
use a2look::{list_pictures, read_pictures, reader, screen};
use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(about = "Saves AION 2's character customization settings to a page that looks like the game", version)]
struct Args {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Read screenshots you already have
    Images {
        /// Pictures, or folders of pictures, of one character
        #[arg(required = true)]
        paths: Vec<PathBuf>,
        /// A page that looks like the game, or just the values if it ends in .json
        #[arg(short, long)]
        out: PathBuf,
        /// The character's name
        #[arg(long, default_value = "")]
        name: String,
    },
    /// Show what to change on HAVE to match WANT
    Compare { want: PathBuf, have: PathBuf },
    /// Turn a saved .json into a page that looks like the game
    Page { look: PathBuf },
    /// Take one picture of the game, to check that it can be seen and read
    Grab {
        /// Also save the picture here
        #[arg(short, long)]
        out: Option<PathBuf>,
    },
}

fn main() -> Result<()> {
    screen::real_pixels();
    match Args::parse().command {
        Command::Images { paths, out, name } => {
            let files = list_pictures(&paths)?;
            let session = read_pictures(&files, |i, f, n| {
                let what = n.map_or_else(|e| format!("{e:#}"), |n| format!("{n} settings"));
                println!("[{i}/{}] {}: {what}", files.len(), f.display());
            })?;
            for e in session.items.values() {
                println!("  {e}");
            }
            for w in session.warnings() {
                println!("  Not fully read: {w}");
            }
            ensure!(!session.items.is_empty(), "no sliders found in those pictures");
            session.to_look(&name).save(&out)?;
            println!("Saved {}", out.display());
        }
        Command::Compare { want, have } => {
            let lines = compare(&Look::load(&want)?, &Look::load(&have)?);
            println!("{}", if lines.is_empty() { "They match.".into() } else { lines.join("\n") });
        }
        Command::Page { look } => {
            let out = look.with_extension("html");
            ensure!(!out.exists(), "{} is already there", out.display());
            Look::load(&look)?.save(&out)?;
            println!("Saved {}", out.display());
        }
        Command::Grab { out } => {
            let area = screen::find_game().context("can't see the AION 2 window: is it running and not minimized?")?;
            println!("Game window: {}x{} at {}, {}", area.width, area.height, area.x, area.y);
            let start = Instant::now();
            let img = screen::grab(area)?;
            let light = img.as_raw().iter().map(|&v| v as f64).sum::<f64>() / img.as_raw().len() as f64;
            println!("Picture taken in {:.0?}, average brightness {light:.0} of 255", start.elapsed());
            if let Some(out) = out {
                img.save(&out).with_context(|| format!("can't write {}", out.display()))?;
                println!("Saved {}", out.display());
            }
            let mut reader = reader::Reader::new()?;
            let start = Instant::now();
            let page = reader.read(&img)?;
            println!("Read in {:.0?}: tab {}", start.elapsed(), page.tab.as_deref().unwrap_or("not seen"));
            if !page.rows.is_empty() && !page.customizing {
                println!("This isn't the customization screen, so Record would leave these out:");
            }
            for r in &page.rows {
                let check = r.check.as_ref().map(|c| format!("   <- CHECK: {c}")).unwrap_or_default();
                println!("  {} / {}: {}{check}", r.section.as_deref().unwrap_or("-"), r.label, r.value);
            }
        }
    }
    Ok(())
}
