//! The window: Record / Stop, From screenshots, Compare.
#![windows_subsystem = "windows"]

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

use a2look::outline::{Branch, Leaf};
use a2look::record::{Game, News, record};
use a2look::session::{Look, Session, compare};
use a2look::{PICTURES, read_pictures, screen};
use anyhow::Result;
use eframe::egui;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// What the background work tells the window.
enum Message {
    Status(String),
    Tree(Box<Branch>),
    /// Everything that isn't fully read at the moment.
    Warnings(Vec<String>),
    /// How many views still have to be read.
    Behind(usize),
    Done(Box<Session>),
    Failed(String),
}

#[derive(Clone)]
struct Out {
    to: Sender<Message>,
    ctx: egui::Context,
}

impl Out {
    fn send(&self, m: Message) {
        // Fails only when the window is already gone.
        let _ = self.to.send(m);
        self.ctx.request_repaint();
    }
}

#[derive(PartialEq, Clone, Copy)]
enum Work {
    None,
    Recording,
    Finishing,
    Pictures,
}

/// What to go on with once an unsaved recording has been dealt with.
#[derive(Clone, Copy)]
enum Next {
    Record,
    Pictures,
    Close,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Warning {
    /// There may be warnings once everything is read. Without any, it just stops.
    CatchingUp,
    Shown,
}

struct App {
    name: String,
    status: String,
    /// What Compare found.
    lines: Vec<String>,
    /// What was read, and what's missing.
    tree: Branch,
    /// The page that's open in the game, to scroll to it when that changes.
    page: Vec<String>,
    work: Work,
    stop: Arc<AtomicBool>,
    out: Out,
    inbox: Receiver<Message>,
    unsaved: Option<Session>,
    /// The file saved last.
    saved: Option<PathBuf>,
    asking: Option<Next>,
    closing: bool,
    warnings: Vec<String>,
    behind: usize,
    /// Stop was pressed while there were warnings or views to read.
    warning: Option<Warning>,
}

fn main() -> eframe::Result {
    screen::real_pixels();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("a2look")
            .with_inner_size([640.0, 580.0])
            .with_min_inner_size([460.0, 300.0])
            .with_always_on_top(),
        ..Default::default()
    };
    eframe::run_native("a2look", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}

impl App {
    fn new(cc: &eframe::CreationContext) -> Self {
        let mut status = "Open Customization in the game, then press Record.".to_string();
        if let Ok(RawWindowHandle::Win32(h)) = cc.window_handle().map(|h| h.as_raw())
            && !screen::hide_from_pictures(h.hwnd.get())
        {
            status += " Keep this window off the game: it would show up in the pictures.";
        }
        let (to, inbox) = channel();
        Self {
            name: String::new(),
            status,
            lines: Vec::new(),
            tree: Branch::default(),
            page: Vec::new(),
            work: Work::None,
            stop: Arc::default(),
            out: Out { to, ctx: cc.egui_ctx.clone() },
            inbox,
            unsaved: None,
            saved: None,
            asking: None,
            closing: false,
            warnings: Vec::new(),
            behind: 0,
            warning: None,
        }
    }

    fn start(&mut self, work: Work, job: impl FnOnce(&Out, &AtomicBool) -> Result<Session> + Send + 'static) {
        self.lines.clear();
        self.tree = Branch::default();
        self.page.clear();
        self.warnings.clear();
        self.behind = 0;
        self.warning = None;
        self.work = work;
        self.status = "Loading the text reader. The very first time, it downloads about 31 MB...".into();
        self.stop = Arc::default();
        let (out, stop) = (self.out.clone(), self.stop.clone());
        std::thread::spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job(&out, &stop)));
            out.send(match result {
                Ok(Ok(session)) => Message::Done(Box::new(session)),
                Ok(Err(e)) => Message::Failed(format!("{e:#}")),
                Err(_) => Message::Failed("the reader crashed".into()),
            });
        });
    }

    /// Goes on when nothing is unsaved, and asks first otherwise.
    fn go(&mut self, next: Next) {
        if self.unsaved.is_some() {
            self.asking = Some(next);
            return;
        }
        match next {
            Next::Record => self.start(Work::Recording, watch_game),
            Next::Pictures => self.pictures(),
            Next::Close => {
                self.closing = true;
                self.out.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    fn pictures(&mut self) {
        let files = rfd::FileDialog::new()
            .set_title("Screenshots of one character")
            .add_filter("Pictures", &PICTURES)
            .pick_files();
        let Some(files) = files else { return };
        self.start(Work::Pictures, move |out, _| {
            let session = read_pictures(&files, |i, f, n| {
                let name = f.file_name().unwrap_or_default().to_string_lossy();
                let what = n.map_or_else(|e| format!("{e:#}"), |n| format!("{n} settings"));
                out.send(Message::Status(format!("{i} of {}: {name}, {what}", files.len())));
            })?;
            Ok(session)
        });
    }

    fn receive(&mut self) {
        while let Ok(m) = self.inbox.try_recv() {
            match m {
                Message::Status(s) if self.work != Work::Finishing => self.status = s,
                Message::Status(_) => {}
                Message::Tree(t) => self.tree = *t,
                Message::Warnings(w) => self.warnings = w,
                Message::Behind(n) => {
                    self.behind = n;
                    if self.work == Work::Finishing {
                        self.finishing();
                    }
                }
                Message::Done(session) => {
                    self.work = Work::None;
                    self.warnings = session.warnings();
                    self.tree = session.outline();
                    if session.items.is_empty() {
                        self.status = "Nothing was read, so there's nothing to save.".into();
                    } else {
                        self.unsaved = Some(*session);
                        self.save();
                    }
                }
                Message::Failed(why) => {
                    self.work = Work::None;
                    self.status = format!("Stopped on an error: {why}");
                }
            }
        }
    }

    fn save(&mut self) -> bool {
        let Some(session) = &self.unsaved else { return true };
        let name = self.name.trim();
        let stem: String = name.chars().filter(|c| !r#"<>:"/\|?*"#.contains(*c)).collect();
        let stem = if stem.trim().is_empty() { "character" } else { stem.trim() };
        let path = rfd::FileDialog::new()
            .set_title("Save this character's settings")
            .set_file_name(format!("{stem} look.html"))
            .add_filter("Page that looks like the game", &["html"])
            .add_filter("Just the values (JSON)", &["json"])
            .save_file();
        let Some(path) = path else {
            self.status = "Not saved yet. Press Save, or you'll be asked again before it's replaced.".into();
            return false;
        };
        if let Err(e) = session.to_look(name).save(&path) {
            self.status = format!("Not saved: {e:#}");
            return false;
        }
        self.status = format!("Saved {} settings to {}", session.items.len(), path.display());
        match session.to_check() {
            0 => self.status += ".",
            n => self.status += &format!(". {n} to check, shown in red."),
        }
        self.unsaved = None;
        self.saved = Some(path);
        true
    }

    fn compare(&mut self) {
        let pick = |title| {
            rfd::FileDialog::new().set_title(title).add_filter("Saved looks", &["html", "json", "txt"]).pick_file()
        };
        let Some(want) = pick("The look you want") else { return };
        let Some(have) = pick("The character you're changing") else { return };
        let load = |p: PathBuf| Look::load(&p);
        match load(want).and_then(|w| Ok((w, load(have)?))) {
            Ok((want, have)) => {
                self.lines = compare(&want, &have);
                self.tree = Branch::default();
                self.status = match self.lines.len() {
                    0 => "They match.".into(),
                    n => format!("{n} settings to change."),
                };
            }
            Err(e) => self.status = format!("{e:#}"),
        }
    }

    fn finish(&mut self) {
        self.warning = None;
        self.stop.store(true, Ordering::Relaxed);
        self.work = Work::Finishing;
        self.finishing();
    }

    fn finishing(&mut self) {
        self.status = match self.behind {
            0 => "Finishing...".into(),
            1 => "Finishing: reading the last view...".into(),
            n => format!("Finishing: {n} more views to read..."),
        };
    }

    /// Before stopping, shows what may have been cut off. Recording goes on meanwhile, so the
    /// list gets shorter as those settings are scrolled into view.
    fn warn(&mut self, ctx: &egui::Context) {
        let Some(warning) = self.warning.filter(|_| self.work == Work::Recording) else { return };
        if self.behind == 0 && warning == Warning::CatchingUp {
            if self.warnings.is_empty() {
                self.finish();
                return;
            }
            self.warning = Some(Warning::Shown);
        }
        let (mut stop, mut go_on) = (false, false);
        egui::Modal::new(egui::Id::unique("warning")).show(ctx, |ui| {
            ui.set_width(ui.ctx().content_rect().width().min(640.0) - 70.0);
            if self.behind > 0 {
                let views = if self.behind == 1 { "view" } else { "views" };
                ui.heading(format!("Still reading: {} {views} to go", self.behind));
                if !self.warnings.is_empty() {
                    ui.label("So far, these may be cut off or skipped:");
                }
            } else if self.warnings.is_empty() {
                ui.heading("Everything is read now");
            } else {
                ui.heading("Some settings may be cut off");
                ui.label(
                    "Still recording. In the game, scroll until each of these is fully in view. It then \
                     disappears from this list.",
                );
            }
            ui.add_space(6.0);
            let room = (ui.ctx().content_rect().height() - 190.0).max(60.0);
            egui::ScrollArea::vertical().max_height(room).show(ui, |ui| {
                for w in &self.warnings {
                    ui.colored_label(ui.visuals().warn_fg_color, w);
                }
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                go_on = ui.button("Keep recording").clicked();
                stop = ui.button(if self.warnings.is_empty() && self.behind == 0 { "Stop and save" } else { "Stop anyway" }).clicked();
            });
        });
        if stop {
            self.finish();
        } else if go_on {
            self.warning = None;
        }
    }

    fn ask(&mut self, ctx: &egui::Context) {
        let Some(next) = self.asking else { return };
        let mut answer = None;
        egui::Modal::new(egui::Id::unique("unsaved")).show(ctx, |ui| {
            ui.label("The last recording isn't saved. Save it first?");
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                for (text, a) in [("Save", Some(true)), ("Don't save", Some(false)), ("Cancel", None)] {
                    if ui.button(text).clicked() {
                        answer = Some(a);
                    }
                }
            });
        });
        let Some(answer) = answer else { return };
        self.asking = None;
        let go_on = match answer {
            Some(true) => self.save(),
            Some(false) => {
                self.unsaved = None;
                true
            }
            None => false,
        };
        if go_on {
            self.go(next);
        }
    }
}

fn watch_game(out: &Out, stop: &AtomicBool) -> Result<Session> {
    record(Game::default(), stop, |news| {
        out.send(match news {
            News::Status(s) => Message::Status(s),
            News::Tree(t) => Message::Tree(t),
            News::Warnings(w) => Message::Warnings(w),
            News::Behind(n) => Message::Behind(n),
        })
    })
}

/// The usual one is hard to read on a dark window.
fn red(ui: &egui::Ui) -> egui::Color32 {
    if ui.visuals().dark_mode { egui::Color32::from_rgb(255, 105, 105) } else { ui.visuals().error_fg_color }
}

/// Where the values start, measured from the left of the tree.
const VALUES_AT: f32 = 270.0;

/// One branch of the tree, opened until it's clicked. `path` leads to it, `page` was the one open
/// in the game before and `now` gets the one that's open now.
fn branch(
    ui: &mut egui::Ui,
    b: &Branch,
    values_at: f32,
    path: &mut Vec<String>,
    page: &[String],
    now: &mut Vec<String>,
) {
    let (red, gray) = (red(ui), ui.visuals().weak_text_color());
    if b.open_now {
        now.clone_from(path);
    }
    let new = b.open_now && path[..] != *page;
    if b.is_empty() && !b.open_now && !b.branches.iter().any(|b| b.open_now) {
        // As far to the right as the names with an arrow.
        ui.horizontal(|ui| {
            ui.add_space(ui.spacing().indent);
            ui.colored_label(gray, format!("{}: nothing read yet", b.name));
        });
        return;
    }
    let font = egui::TextStyle::Body.resolve(ui.style());
    let mut title = egui::text::LayoutJob::default();
    let mut add = |text: &str, color| title.append(text, 0.0, egui::TextFormat::simple(font.clone(), color));
    add(&b.name, ui.visuals().strong_text_color());
    match b.doubts() {
        0 => {}
        n => add(&format!("   {n} to check"), red),
    }
    if b.open_now {
        add("   open in the game", ui.visuals().hyperlink_color);
    }
    let header = egui::CollapsingHeader::new(title).id_salt(&b.name).default_open(true).show(ui, |ui| {
        for why in &b.skipped {
            ui.colored_label(red, why);
        }
        for l in &b.leaves {
            leaf(ui, l, values_at);
        }
        for b in &b.branches {
            path.push(b.name.clone());
            branch(ui, b, values_at, path, page, now);
            path.pop();
        }
    });
    if new {
        header.header_response.scroll_to_me(Some(egui::Align::TOP));
    }
}

fn leaf(ui: &mut egui::Ui, l: &Leaf, values_at: f32) {
    let red = red(ui);
    let row = ui.horizontal(|ui| {
        match l.doubt {
            Some(_) => ui.colored_label(red, &l.name),
            None if l.unused => ui.weak(&l.name),
            None => ui.label(&l.name),
        };
        ui.add_space((values_at - ui.cursor().left()).max(0.0));
        let value = l.value.as_deref().unwrap_or("not read yet");
        match l.doubt {
            Some(_) => ui.colored_label(red, value),
            None if l.unused => ui.weak(value),
            None => ui.strong(value),
        };
    });
    // Without a value it's clear enough.
    if let Some(why) = &l.doubt {
        row.response.on_hover_text(why);
        if l.value.is_some() {
            ui.indent(&l.name, |ui| ui.small(egui::RichText::new(why).color(red)));
        }
    } else if l.unused {
        row.response.on_hover_text("It has no effect, as nothing is picked in its list.");
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        self.draw(ui);
    }
}

impl App {
    fn draw(&mut self, ui: &mut egui::Ui) {
        self.receive();
        let ctx = ui.ctx().clone();
        if ctx.input(|i| i.viewport().close_requested()) && !self.closing && self.unsaved.is_some() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.asking = Some(Next::Close);
        }
        egui::Panel::top("controls").show(ui, |ui| {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label("Character");
                ui.add(egui::TextEdit::singleline(&mut self.name).desired_width(150.0));
                let idle = self.work == Work::None;
                if self.work == Work::Recording {
                    if ui.button("Stop").clicked() {
                        if self.behind > 0 {
                            self.warning = Some(Warning::CatchingUp);
                        } else if self.warnings.is_empty() {
                            self.finish();
                        } else {
                            self.warning = Some(Warning::Shown);
                        }
                    }
                } else if ui.add_enabled(idle, egui::Button::new("Record")).clicked() {
                    self.go(Next::Record);
                }
                if ui.add_enabled(idle, egui::Button::new("From screenshots...")).clicked() {
                    self.go(Next::Pictures);
                }
                if ui.add_enabled(idle, egui::Button::new("Compare...")).clicked() {
                    self.compare();
                }
                if idle && self.unsaved.is_some() && ui.button("Save...").clicked() {
                    self.save();
                }
                if let Some(path) = &self.saved
                    && ui.button("Open").on_hover_text("Shows the last saved character").clicked()
                    && let Err(e) = std::process::Command::new("explorer").arg(path).spawn()
                {
                    self.status = format!("Can't open it: {e}");
                }
            });
            ui.add_space(4.0);
            ui.label(&self.status);
            if !self.warnings.is_empty() {
                let n = self.warnings.len();
                let what = if n == 1 { "1 setting isn't" } else { &format!("{n} settings aren't") };
                ui.colored_label(ui.visuals().warn_fg_color, format!("{what} fully read"))
                    .on_hover_text(self.warnings.join("\n"));
            }
            ui.add_space(8.0);
        });
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                for text in &self.lines {
                    ui.label(text);
                }
                let spacing = ui.spacing_mut();
                (spacing.item_spacing.y, spacing.interact_size.y) = (2.0, 17.0);
                let mut page = Vec::new();
                let values_at = ui.cursor().left() + VALUES_AT;
                for b in &self.tree.branches {
                    branch(ui, b, values_at, &mut vec![b.name.clone()], &self.page, &mut page);
                }
                if !page.is_empty() {
                    self.page = page;
                }
            });
        });
        self.warn(&ctx);
        self.ask(&ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One frame of a window as big as the real one, with these clicks. Gives every text on it.
    fn frame(app: &mut App, clicks: &[egui::Pos2]) -> Vec<(String, egui::Rect)> {
        let ctx = app.out.ctx.clone();
        let mut events = Vec::new();
        for &pos in clicks {
            events.push(egui::Event::PointerMoved(pos));
            for pressed in [true, false] {
                let (button, modifiers) = (egui::PointerButton::Primary, Default::default());
                events.push(egui::Event::PointerButton { pos, button, pressed, modifiers });
            }
        }
        let screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 580.0)));
        let mut out = ctx.run_ui(egui::RawInput { screen_rect, events, ..Default::default() }, |ui| app.draw(ui));
        out.textures_delta.clear();
        let mut texts = Vec::new();
        for s in out.shapes {
            if let egui::Shape::Text(t) = s.shape {
                texts.push((t.galley.text().to_string(), t.visual_bounding_rect()));
            }
        }
        texts
    }

    fn click(app: &mut App, button: &str) -> Vec<String> {
        // A new message takes a frame to find its size.
        frame(app, &[]);
        let at = frame(app, &[]).iter().find(|t| t.0 == button).unwrap_or_else(|| panic!("no {button}")).1.center();
        frame(app, &[at]);
        frame(app, &[]);
        frame(app, &[]).into_iter().map(|t| t.0).collect()
    }

    fn recording() -> App {
        let (to, inbox) = channel();
        App {
            name: String::new(),
            status: String::new(),
            lines: Vec::new(),
            tree: Branch::default(),
            page: Vec::new(),
            work: Work::Recording,
            stop: Arc::default(),
            out: Out { to, ctx: egui::Context::default() },
            inbox,
            unsaved: None,
            saved: None,
            asking: None,
            closing: false,
            warnings: Vec::new(),
            behind: 0,
            warning: None,
        }
    }

    #[test]
    fn stop_warns_first() {
        let mut app = recording();
        let stopped = |app: &App| app.stop.load(Ordering::Relaxed);
        let many: Vec<String> = (0..40).map(|i| format!("Style / Skin / Details / Blush {i}: cut off")).collect();
        app.out.send(Message::Warnings(many.clone()));
        let shown = click(&mut app, "Stop");
        assert!(shown.iter().any(|t| t == "Some settings may be cut off") && shown.contains(&many[0]), "{shown:?}");
        // However long the list is, its buttons stay in the window.
        let window = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 580.0));
        assert!(frame(&mut app, &[]).iter().any(|t| t.0 == "Stop anyway" && window.contains_rect(t.1)));
        let shown = click(&mut app, "Keep recording");
        assert!(!stopped(&app) && !shown.iter().any(|t| t == "Stop anyway"), "{shown:?}");
        click(&mut app, "Stop");
        // Scrolled into view in the meantime.
        app.out.send(Message::Warnings(Vec::new()));
        click(&mut app, "Stop and save");
        assert!(stopped(&app) && app.work == Work::Finishing);
    }

    #[test]
    fn stop_just_stops_when_all_is_well() {
        let mut app = recording();
        click(&mut app, "Stop");
        assert!(app.stop.load(Ordering::Relaxed));
    }

    #[test]
    fn stop_waits_for_views_that_are_not_read_yet() {
        let mut app = recording();
        let stopped = |app: &App| app.stop.load(Ordering::Relaxed);
        app.out.send(Message::Behind(3));
        let shown = click(&mut app, "Stop");
        assert!(!stopped(&app) && shown.iter().any(|t| t == "Still reading: 3 views to go"), "{shown:?}");
        // One of them turned out to be cut off.
        app.out.send(Message::Warnings(vec!["Face / Nose: cut off".into()]));
        app.out.send(Message::Behind(0));
        frame(&mut app, &[]);
        assert!(!stopped(&app) && app.warning == Some(Warning::Shown));
        click(&mut app, "Keep recording");
        // This time all goes well, so there's nothing to ask.
        app.out.send(Message::Warnings(Vec::new()));
        app.out.send(Message::Behind(2));
        click(&mut app, "Stop");
        assert!(!stopped(&app));
        app.out.send(Message::Behind(0));
        frame(&mut app, &[]);
        assert!(stopped(&app) && app.work == Work::Finishing);
    }

    fn missing(name: &str) -> Leaf {
        Leaf { name: name.into(), value: None, doubt: Some("its name was in view, but its value wasn't".into()), unused: false }
    }

    #[test]
    fn the_tree_is_open_and_follows_the_recording() {
        let mut app = recording();
        let mut tree = Branch::default();
        let read = |name: &str, value: &str| Leaf { name: name.into(), value: Some(value.into()), doubt: None, unused: false };
        let eyes = tree.at(["Face", "Eyes", "Shape"].map(Into::into));
        eyes.open_now = true;
        eyes.leaves = vec![read("Eye Depth", "60"), missing("Eye Size")];
        tree.at(["Hair".to_string()]);
        app.out.send(Message::Tree(Box::new(tree.clone())));
        let shown = |app: &mut App| -> Vec<String> {
            for _ in 0..30 {
                frame(app, &[]); // it opens smoothly
            }
            frame(app, &[]).into_iter().map(|t| t.0).collect()
        };
        let has = |shown: &[String], text: &str| shown.iter().any(|t| t == text);
        let now = shown(&mut app);
        for text in ["Eye Depth", "60", "Eye Size", "not read yet", "Hair: nothing read yet"] {
            assert!(has(&now, text), "{text} isn't in {now:?}");
        }
        assert!(has(&now, "Face   1 to check") && has(&now, "Shape   1 to check   open in the game"), "{now:?}");
        // Back on that page, all of it scrolled into view.
        tree.at(["Face", "Eyes", "Shape"].map(Into::into)).leaves[1] = read("Eye Size", "x 0, y -12");
        app.out.send(Message::Tree(Box::new(tree)));
        let now = shown(&mut app);
        assert!(has(&now, "x 0, y -12") && has(&now, "Face") && !has(&now, "not read yet"), "{now:?}");
        // It stays closed when it's closed by hand.
        click(&mut app, "Face");
        assert!(!has(&shown(&mut app), "Eye Depth"));
    }
}
