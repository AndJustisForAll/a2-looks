//! A saved character as a web page that is laid out like the game's customization screen, with
//! plain values instead of sliders and color pickers. The sizes and colors come from a
//! screenshot. The exact values are in the page too, for Compare.

use crate::lists::ACROSS;
use crate::places::SavedItem;
use crate::reader::{Hsb, Value};
use crate::session::{COMMON, GENERAL, Look};

/// Without Preset: the game doesn't show which one a character was made from.
const TABS: [&str; 4] = ["Face", "Hair", "Style", "Body Shape"];
const DATA: &str = r#"<script type="application/json" id="look">"#;

fn safe(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The little knot that marks a place on a grid.
fn knot(at: &str) -> String {
    format!(
        r##"<svg {at} width="22" height="22" viewBox="-11 -11 22 22" fill="none"><path d="M0-10 10 0 0 10-10 0Z" fill="#000" opacity=".55"/><g stroke="#e6d6b8" stroke-width="1.7"><ellipse rx="8.3" ry="4.3"/><ellipse rx="4.3" ry="8.3"/></g><circle r="1.6" fill="#fff"/></svg>"##
    )
}

fn grid(x: i32, y: i32) -> String {
    let arrow = r#"<path d="M0-98 6-87 0-90-6-87Z"/>"#;
    let arrows: String = [0, 90, 180, 270].map(|a| format!(r#"<g transform="rotate({a})">{arrow}</g>"#)).concat();
    // The marker goes a little past the box.
    let (mx, my) = (x as f32 * 1.02 - 11.0, y as f32 * -1.02 - 11.0);
    format!(
        r##"<svg class="grid" width="202" height="202" viewBox="-101 -101 202 202"><rect x="-100.5" y="-100.5" width="201" height="201" fill="#14161c" stroke="#33353a"/><g fill="none" stroke="#25252a"><path d="M0-76Q72 0 0 76Q-72 0 0-76ZM-76 0Q0 72 76 0Q0-72-76 0Z"/></g><path d="M-97 0H97M0-97V97" stroke="#80725a" stroke-width="1.4"/><g fill="#cdbb96">{arrows}</g><path d="M0-6 6 0 0 6-6 0Z" fill="#d8d4cc" stroke="#7d705b" stroke-width="2"/>{}</svg><div class="xy">x {x} &nbsp; y {y}</div>"##,
        knot(&format!(r#"x="{mx:.1}" y="{my:.1}""#)),
    )
}

/// A small picture written into the page itself.
pub fn inline_picture(img: &image::RgbImage) -> Option<String> {
    let mut jpeg = Vec::new();
    img.write_with_encoder(image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 88)).ok()?;
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::from("data:image/jpeg;base64,");
    for three in jpeg.chunks(3) {
        let n = three.iter().fold(0u32, |n, &b| n << 8 | b as u32) << (8 * (3 - three.len()));
        for i in 0..4 {
            let letter = LETTERS[(n >> (18 - 6 * i) & 63) as usize] as char;
            out.push(if i <= three.len() { letter } else { '=' });
        }
    }
    Some(out)
}

/// The row of five with the picked option in its place.
fn pick(n: u32, picture: Option<&String>, none: bool) -> String {
    let across = ACROSS as u32;
    let shown = picture.map(|p| format!(r#"<img src="{}" alt="">"#, safe(p))).unwrap_or_default();
    let cells: String = (0..across)
        .map(|i| match n {
            0 if i == 0 => format!("<b>{shown}</b>"),
            0 => "<i></i>".into(),
            _ if i == (n - 1) % across => format!("<b>{shown}</b>"),
            _ => "<i></i>".into(),
        })
        .collect();
    let number = if n == 0 { "?".into() } else { n.to_string() };
    let place = if n == 0 {
        String::new()
    } else if none {
        "none picked".into()
    } else {
        format!("row {}, column {}", (n - 1) / across + 1, (n - 1) % across + 1)
    };
    format!(r#"<output><small>{place}</small>{number}</output><div class="pick">{cells}</div>"#)
}

/// The squares to tick, with their names.
fn choice(value: &str, options: Option<&Vec<String>>) -> String {
    let Some(options) = options else { return format!("<output>{}</output>", safe(value)) };
    let picked: Vec<&str> = value.split(" + ").collect();
    let square = |o: &String| {
        let class = if picked.contains(&o.as_str()) { r#" class="on""# } else { "" };
        format!("<span{class}>{}</span>", safe(o))
    };
    format!(r#"<div class="ticks">{}</div>"#, options.iter().map(square).collect::<String>())
}

/// The settings of one place, without those on the pages below it.
fn sections(look: &Look, tab: &str) -> String {
    let mut out = String::new();
    for (section, rows) in look.settings.get(tab).into_iter().flatten() {
        out += "<section>";
        if section != GENERAL {
            out += &format!("<h2>{}</h2>", safe(section));
        }
        let mut told = String::new();
        for (label, value) in rows {
            let start = format!("{tab} / {section} / {label}: ");
            let why = look.check_these.iter().find_map(|c| c.strip_prefix(&start));
            let unused = look.unused(tab, label);
            let class = if why.is_some() { " bad" } else if unused.is_some() { " off" } else { "" };
            if let Some(lists) = unused.filter(|l| *l != told) {
                out += &format!(r#"<p class="note">No effect while {} is set to none:</p>"#, safe(&lists));
                told = lists;
            }
            out += &format!(r#"<div class="row{class}"><span>{}</span>"#, safe(label));
            let name = format!("{tab} / {section} / {label}");
            out += &match value {
                Value::Number(v) => format!("<output>{v}</output>"),
                Value::Grid { x, y } => grid(*x, *y),
                Value::Pick { pick: n } => pick(*n, look.pictures.get(&name), look.set_to_none.contains(&name)),
                Value::Choice(v) => choice(v, look.options.get(&name)),
                Value::Color { game, web, hsb } => {
                    let numbers = |n: &Hsb| {
                        format!(
                            r#"<div class="hsb"><small>H</small><output>{}</output><small>S</small><output>{}</output><small>B</small><output>{}</output></div>"#,
                            n.h, n.s, n.b
                        )
                    };
                    format!(
                        r#"<div class="color"><i style="background:{web}"></i><output>{game}</output><small>game</small><output>{web}</output><small>web</small></div>{}"#,
                        hsb.as_ref().map(numbers).unwrap_or_default()
                    )
                }
            };
            if let Some(why) = why {
                out += &format!(r#"<p class="why">Check this one: {}</p>"#, safe(why));
            }
            out += "</div>";
        }
        out += "</section>";
    }
    out
}

/// A menu, then the page each of its buttons opens. The first page that has something is open.
/// `buttons` are the name, what the button looks like and what's on its page.
fn menu(class: &str, buttons: Vec<(String, String, String)>) -> (String, String) {
    let open = buttons.iter().position(|b| !b.2.is_empty()).unwrap_or(0);
    let mut menu = format!(r#"<div class="menu {class}">"#);
    let mut pages = String::from(r#"<div class="pages">"#);
    for (i, (name, inside, page)) in buttons.into_iter().enumerate() {
        let empty = if page.is_empty() { "empty" } else { "" };
        let open = if i == open { " open" } else { "" };
        menu += &format!(r#"<button class="{empty}{open}" aria-label="{0}">{inside}</button>"#, safe(&name));
        let page = if page.is_empty() { r#"<p class="none">Nothing was recorded here.</p>"# } else { &page };
        pages += &format!(r#"<div class="page{open}">{page}</div>"#);
    }
    (menu + "</div>", pages + "</div>")
}

/// Everything in one place: its own settings, and the pages its icons lead to.
fn place(look: &Look, path: &str) -> String {
    let own = sections(look, path);
    let Some(icons) = look.menus.get(path) else { return own };
    let button = |item: &SavedItem| {
        let name = safe(&item.name);
        let icon = item.icon.as_ref().map(|i| format!(r#"<img src="{}" alt="">"#, safe(i))).unwrap_or_default();
        let below = place(look, &format!("{path} / {}", item.name));
        let title = if below.is_empty() || icons.across { String::new() } else { format!("<h3>{name}</h3>") };
        (item.name.clone(), format!("{icon}<em>{name}</em>"), title + &below)
    };
    let buttons: Vec<_> = icons.items.iter().map(button).collect();
    if own.is_empty() && buttons.iter().all(|b| b.2.is_empty()) {
        return String::new();
    }
    let (menu, pages) = menu(if icons.across { "across" } else { "column" }, buttons);
    if icons.across {
        format!("{own}{menu}{pages}")
    } else {
        format!(r#"<div class="beside">{menu}{pages}</div>{own}"#)
    }
}

pub fn write(look: &Look) -> serde_json::Result<String> {
    // The game's tabs, then anything whose tab couldn't be read.
    let known = |t: &str| t == COMMON || TABS.contains(&t.split(" / ").next().unwrap_or(t));
    let others = look.settings.keys().map(String::as_str).filter(|t| !known(t));
    let tabs = TABS.into_iter().chain(others).map(|t| (t.to_string(), safe(t), place(look, t))).collect();
    let (tabs, pages) = menu("tabs", tabs);
    let name = if look.character.is_empty() { "Unnamed character" } else { &look.character };
    let mut about = format!("<b>{}</b>Recorded {}", safe(name), safe(&look.saved.replace('T', " ")));
    for (tab, picture) in &look.previews {
        let tabs = if tab == "Face" { "Face Style" } else { tab };
        about += &format!(
            r#"<img class="preview" data-tabs="{}" src="{}" alt="The character, as seen on the {0} tab">"#,
            safe(tabs),
            safe(picture)
        );
    }
    if !look.check_these.is_empty() {
        let list: String = look.check_these.iter().map(|c| format!("<li>{}</li>", safe(c))).collect();
        about += &format!("<p>Check these against the game:</p><ul>{list}</ul>");
    }
    // A name like </script> mustn't end the data early.
    let data = serde_json::to_string(look)?.replace('<', "\\u003c");
    let parts = [
        ("title", format!("{} - AION 2 look", safe(name))),
        ("tabs", tabs),
        ("left", sections(look, COMMON)),
        ("about", about),
        ("right", pages),
        ("data", data),
    ];
    // In one pass, so nothing that was read can be taken for a placeholder.
    let mut out = String::new();
    let mut rest = include_str!("page.html");
    while let Some((before, after)) = rest.split_once("{{") {
        let (slot, after) = after.split_once("}}").expect("the page's slots are closed");
        out += before;
        out += &parts.iter().find(|p| p.0 == slot).expect("every slot has a part").1;
        rest = after;
    }
    Ok(out + rest)
}

/// The values inside a page, as JSON. None when it isn't one of these pages.
pub fn data(page: &str) -> Option<&str> {
    Some(page.split_once(DATA)?.1.split_once("</script>")?.0)
}
