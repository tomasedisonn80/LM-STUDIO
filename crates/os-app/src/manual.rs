// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The manual (Lemon Studio's design): F1 opens the page about the window or plugin in front in the web browser, HELP
//! and a plugin's Help open theirs. It is part of the program, so it fits the version in use and needs no internet.
//!
//! Its one source is `docs/manual` (how to edit it: `docs/manual.md`): a text file per page, `plugins.md` with a
//! section per built-in plugin, and `controls.txt`, the plugins' controls, written from the plugins
//! (`crate::manual_controls`). Shortcuts are filled in from the key map in use. The tests below fail when a page names a
//! menu entry, shortcut, page or plugin that is not there, or when a plugin has no page.
//!
//! `docs/manual/<language>` holds the same files translated ([`BOOKS`]); the pages come in the interface's language, and
//! in English where a translation is missing. Names in bold stay English in the files and are shown as the interface
//! shows them ([`on_screen`]), so a translated page always names what is on the screen.
//!
//! Addresses in the program are `manual:` and a page's name ([`page_address`], [`plugin_address`]).

use crate::app::{App, State, Win};
use crate::keymap::{now, ACTIONS};
use std::fmt::Write;

/// What the manual's addresses start with.
pub const SCHEME: &str = "manual:";
pub const INDEX: &str = "manual:index";
pub const SHORTCUTS: &str = "manual:shortcuts";
pub const FIRST_SONG: &str = "manual:first-song";
/// The list of all plugins.
pub const PLUGINS: &str = "manual:plugins";

macro_rules! pages {
    ($($name:literal),* $(,)?) => { &[$(($name, include_str!(concat!("../../../docs/manual/pages/", $name, ".md")))),*] };
}

/// The written pages, in the order the contents give them.
const PAGES: &[(&str, &str)] = pages![
    "first-song",
    "toolbar",
    "instrument-rack",
    "piano-roll",
    "arranger",
    "mixer",
    "browser",
    "plugin-window",
    "recording",
    "automation",
    "projects",
    "exporting",
    "audio-editor",
    "settings",
    "tools",
    "shortcuts",
];

const PLUGIN_TEXT: &str = include_str!("../../../docs/manual/plugins.md");
const INDEX_TEXT: &str = include_str!("../../../docs/manual/pages/index.md");

/// The manual in one of the interface's other languages: a page by its name, and the plugins' sections, which hold only
/// the name and the text (the facts of the second line are read from [`PLUGIN_TEXT`]).
struct Book {
    tag: &'static str,
    pages: &'static [(&'static str, &'static str)],
    plugins: &'static str,
}

macro_rules! book {
    ($tag:literal) => {
        book!($tag, "index", "first-song", "toolbar", "instrument-rack", "piano-roll", "arranger", "mixer", "browser", "plugin-window", "recording", "automation", "projects", "exporting", "audio-editor", "settings", "tools", "shortcuts")
    };
    ($tag:literal, $($name:literal),*) => {
        Book {
            tag: $tag,
            pages: &[$(($name, include_str!(concat!("../../../docs/manual/", $tag, "/", $name, ".md")))),*],
            plugins: include_str!(concat!("../../../docs/manual/", $tag, "/plugins.md")),
        }
    };
}

const BOOKS: &[Book] = &[book!("es"), book!("fr"), book!("de"), book!("zh-CN")];

/// The manual in the interface's language, when there is one.
fn book() -> Option<&'static Book> {
    let tag = os_lang::current().tag();
    BOOKS.iter().find(|b| b.tag == tag)
}

/// A written page's text in the interface's language, or else in English.
fn written(page: &str) -> Option<&'static str> {
    let english = || PAGES.iter().chain([&("index", INDEX_TEXT)]).find(|p| p.0 == page).map(|p| p.1);
    book().and_then(|b| b.pages.iter().find(|p| p.0 == page)).map(|p| p.1).or_else(english)
}

/// The plugins' sections of a translated `plugins.md`, as (name, text).
fn sections(text: &'static str) -> impl Iterator<Item = (&'static str, &'static str)> {
    text.split("## ").skip(1).filter_map(|s| s.split_once('\n')).map(|(name, text)| (name.trim(), text))
}

/// A built-in plugin's section of `plugins.md`.
pub struct Entry {
    pub name: &'static str,
    /// The kind it is listed under.
    pub kind: &'static str,
    /// The FL Studio plugin it stands in for.
    like: Option<&'static str>,
    /// "yes", "partly" or "no": whether that plugin's settings load from an FL Studio project.
    loads: &'static str,
    text: &'static str,
}

/// The plugins with a page, in the file's order.
pub fn entries() -> Vec<Entry> {
    let sections = PLUGIN_TEXT.split("## ").skip(1);
    sections
        .filter_map(|s| {
            let (name, rest) = s.split_once('\n')?;
            let (facts, text) = rest.trim_start_matches('@').split_once('\n')?;
            let mut f = facts.split('|').map(str::trim);
            let (kind, like, loads) = (f.next()?, f.next()?, f.next()?);
            Some(Entry { name: name.trim(), kind, like: (like != "-").then_some(like), loads, text })
        })
        .collect()
}

pub fn page_address(page: &str) -> String {
    format!("{SCHEME}{page}")
}

/// The page of the built-in plugin `name`; `None` when it has none.
pub fn plugin_address(name: &str) -> Option<String> {
    entries().iter().any(|e| e.name == name).then(|| page_address(&slug(name)))
}

/// A plugin's page name: "Lemon Keys" is "plugin-lemon-keys".
fn slug(plugin: &str) -> String {
    let word: String = plugin.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
    format!("plugin-{word}")
}

fn title_of(text: &'static str) -> &'static str {
    text.lines().next().unwrap_or_default().trim_start_matches("# ")
}

/// The title of the page at `address` (with or without [`SCHEME`]).
pub fn title(address: &str) -> Option<&'static str> {
    let page = address.strip_prefix(SCHEME).unwrap_or(address);
    match page {
        "plugins" => Some(os_lang::t("Plugins")),
        _ => written(page).map(title_of).or_else(|| entries().iter().find(|e| slug(e.name) == page).map(|e| e.name)),
    }
}

/// The page about what is in front: a dialog, the settings, the window or the plugin.
pub fn in_front(s: &State) -> String {
    use crate::dialog::Body;
    let page = match s.dialogs.last().map(|d| &d.body) {
        Some(Body::Shortcuts(_) | Body::Keys(_)) => Some("shortcuts"),
        Some(Body::File(_) | Body::Project(_)) => Some("projects"),
        Some(Body::Markers(_)) => Some("arranger"),
        _ => None,
    };
    if let Some(page) = page {
        return page_address(page);
    }
    if s.settings.open {
        return page_address("settings");
    }
    let front = s.surface.or_else(|| s.z.iter().rev().find(|&&w| !s.is_detached(w)).copied());
    front.map_or_else(|| INDEX.into(), |w| of_window(s, w))
}

/// The page about window `w`; a plugin's is its own, or its maker's when the plugin names one.
pub fn of_window(s: &State, w: Win) -> String {
    page_address(match w {
        Win::Playlist => "arranger",
        Win::Mixer => "mixer",
        Win::ChannelRack => "instrument-rack",
        Win::PianoRoll | Win::Strum | Win::NoteProps | Win::Arp | Win::PianoDlg => "piano-roll",
        Win::Browser => "browser",
        Win::Events => "automation",
        Win::PresetMap | Win::Perf | Win::Tapper | Win::Touch | Win::ScriptOutput | Win::Suno | Win::ControlSurface => "tools",
        Win::PluginPalette => "plugins",
        Win::Plugin => "plugin-window",
        Win::Container => return plugin_address(crate::container::CONTAINER).unwrap_or_else(|| PLUGINS.into()),
        Win::Hosted(key) => {
            let Some(p) = s.session.plugins.hosted.get(&key).and_then(|h| h.plugin.lock().ok()) else { return page_address("plugin-window") };
            return plugin_address(&p.desc().name).or_else(|| p.help_url()).unwrap_or_else(|| page_address("plugin-window"));
        }
    })
}

impl App {
    /// F1 and the toolbar's Help button.
    pub fn help_in_front(&mut self) {
        let page = in_front(&self.state);
        self.open_web(&page);
    }
}

// ---- Pages as web pages ----

const STYLE: &str = include_str!("../../../docs/manual/style.css");
/// The list of plugins' search box: hides what does not have the words typed.
const FIND: &str = "\
<script>const box=document.getElementById('find');box.oninput=()=>{const w=box.value.toLowerCase().split(/\\s+/);\
for(const s of document.querySelectorAll('section')){let any=false;for(const r of s.querySelectorAll('tr')){\
const on=w.every(x=>(r.textContent+' '+s.dataset.kind).toLowerCase().includes(x));r.hidden=!on;any=any||on}s.hidden=!any}}</script>";

/// Every page as (file name, web page).
pub fn build() -> Vec<(String, String)> {
    let mut out = vec![("index.html".into(), whole("index", &index())), ("plugins.html".into(), whole("plugins", &plugin_list()))];
    out.extend(PAGES.iter().map(|(page, text)| (format!("{page}.html"), whole(page, &html(written(page).unwrap_or(text))))));
    out.extend(entries().iter().map(|e| (format!("{}.html", slug(e.name)), whole(&slug(e.name), &plugin_page(e)))));
    out
}

/// `body` with the page's head and the contents beside it.
fn whole(page: &str, body: &str) -> String {
    let title = escape(title(page).unwrap_or_default());
    let mut nav = String::new();
    for (p, name) in [("index", os_lang::t("Contents"))].into_iter().chain(PAGES.iter().map(|p| (p.0, title_of(written(p.0).unwrap_or(p.1))))).chain([("plugins", os_lang::t("Plugins"))]) {
        let here = if p == page || (p == "plugins" && page.starts_with("plugin-") && page != "plugin-window") { " class=here" } else { "" };
        let _ = write!(nav, "<a{here} href=\"{p}.html\">{}</a>", escape(name));
    }
    format!(
        "<!DOCTYPE html><html lang={}><head><meta charset=utf-8><meta name=viewport content=\"width=device-width\"><title>{title}</title><style>{STYLE}</style></head><body><nav>{nav}</nav><main>{body}<footer>Lemon Studio {}</footer></main></body></html>",
        if book().is_some() { os_lang::current().tag() } else { "en" },
        escape(&crate::version::staged())
    )
}

fn index() -> String {
    let mut out = html(written("index").unwrap_or(INDEX_TEXT));
    out += "<ul>";
    for (page, text) in PAGES {
        let _ = write!(out, "<li><a href=\"{page}.html\">{}</a></li>", escape(title_of(written(page).unwrap_or(text))));
    }
    let all = os_lang::tr!("all {} instruments, effects and tools", entries().len());
    let _ = write!(out, "<li><a href=\"plugins.html\">{}</a>: {}</li></ul>", escape(os_lang::t("Plugins")), escape(&all));
    out
}

fn plugin_list() -> String {
    let all = entries();
    let mut kinds: Vec<&str> = Vec::new();
    for e in &all {
        if !kinds.contains(&e.kind) {
            kinds.push(e.kind);
        }
    }
    let mut out = format!(
        "<h1>{}</h1><p>{}</p><input id=find type=search placeholder=\"{}\" autofocus>{FIND}",
        escape(os_lang::t("Plugins")),
        escape(os_lang::t("Everything here comes with Lemon Studio.")),
        escape(os_lang::t("Find a plugin, or the FL Studio one it stands in for"))
    );
    for kind in kinds {
        let _ = write!(out, "<section data-kind=\"{0}\"><h2>{0}</h2><table>", escape(os_lang::t(kind)));
        for e in all.iter().filter(|e| e.kind == kind) {
            let _ = write!(out, "<tr><td><a href=\"{}.html\">{}</a></td><td>{}</td></tr>", slug(e.name), escape(e.name), e.like.map(escape).unwrap_or_default());
        }
        out += "</table></section>";
    }
    out
}

fn plugin_page(e: &Entry) -> String {
    let mut out = format!("<h1>{}</h1><p class=facts>{}", escape(e.name), escape(os_lang::t(e.kind)));
    if let Some(like) = e.like {
        let loads = match e.loads {
            "yes" => "Its settings load from FL Studio projects.",
            "partly" => "Some of its settings load from FL Studio projects.",
            _ => "Its settings can not be read from FL Studio projects, so set the sound up again here.",
        };
        let _ = write!(out, ". {} {}", escape(&os_lang::tr!("Does the job of FL Studio's {}.", like)), escape(os_lang::t(loads)));
    }
    out += "</p>";
    let text = book().and_then(|b| sections(b.plugins).find(|s| s.0 == e.name)).map_or(e.text, |s| s.1);
    out += &html(text);
    let more = escape(os_lang::t("How presets, automation and the window's menu work is the same for all plugins:"));
    let _ = write!(out, "<p>{more} <a href=\"plugin-window.html\">{}</a></p>", escape(title("plugin-window").unwrap_or_default()));
    let controls = crate::manual_controls::of(e.name);
    if !controls.is_empty() {
        let _ = write!(out, "<h2>{}</h2><table><tr>", escape(os_lang::t("Controls")));
        for head in ["Control", "Minimum", "Maximum", "Starts at"] {
            let _ = write!(out, "<th>{}</th>", escape(os_lang::t(head)));
        }
        out += "</tr>";
        let mut group = "";
        for c in &controls {
            if c.group != group {
                group = c.group;
                let _ = write!(out, "<tr><th colspan=4 class=group>{}</th></tr>", escape(&control(group)));
            }
            let _ = write!(out, "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>", escape(&control(c.name)), escape(os_lang::t(c.from)), escape(os_lang::t(c.to)), escape(os_lang::t(c.start)));
        }
        out += "</table>";
    }
    out
}

/// A plugin control's name, as the hints on the screen have it. The same few hundred names come again and again, and
/// finding the template of one ("Band {} gain") takes a while, so each is looked up once.
fn control(name: &'static str) -> String {
    use std::cell::RefCell;
    use std::collections::HashMap;
    thread_local!(static SEEN: RefCell<HashMap<(String, &'static str), String>> = RefCell::default());
    let key = (os_lang::current().tag().to_string(), name);
    SEEN.with(|s| s.borrow_mut().entry(key).or_insert_with(|| {
        // Only the first of many alike has a row: `Pad 1 pitch (and 15 more like it)`.
        let alike = name.strip_suffix(" more like it)").and_then(|n| n.rsplit_once(" (and "));
        match alike {
            Some((first, more)) => os_lang::tr!("{} (and {} more like it)", numbered(first), more),
            None => numbered(name),
        }
    }).clone())
}

/// `os_lang::made`, also for a control named after its number (`1 Drive`).
fn numbered(name: &str) -> String {
    let made = os_lang::made(name);
    match name.split_once(' ') {
        Some((n, rest)) if made == name && n.bytes().all(|b| b.is_ascii_digit()) => format!("{n} {}", os_lang::t(rest)),
        _ => made.into_owned(),
    }
}

/// A name in bold (`FILE > Export audio...`) as the interface has it on the screen, where a menu's dots or another case
/// may differ from the page's.
fn on_screen(name: &str) -> String {
    use std::cell::RefCell;
    use std::collections::HashMap;
    // The labels of the language used last, by their small letters.
    thread_local!(static LABELS: RefCell<(String, HashMap<String, String>)> = RefCell::default());
    let language = os_lang::current();
    let Some(catalog) = language.catalog() else { return name.into() };
    LABELS.with(|l| {
        let (tag, labels) = &mut *l.borrow_mut();
        if tag != language.tag() {
            *tag = language.tag().into();
            *labels = catalog.entries().filter(|e| e.0.is_none()).map(|e| (e.1.to_lowercase(), e.2.to_string())).collect();
        }
        let one = |part: &str| {
            // A caption in capitals (TRACK) is drawn as it is when it has no translation of its own.
            if part == part.to_uppercase() {
                return catalog.get(part).unwrap_or(part).to_string();
            }
            let small = part.to_lowercase();
            let found = catalog.get(part).or_else(|| labels.get(&small).map(String::as_str));
            let dotted = || labels.get(&format!("{small}...")).map(|t| t.trim_end_matches("...").trim_end_matches('\u{2026}'));
            found.or_else(dotted).unwrap_or(part).to_string()
        };
        name.split(" > ").map(one).collect::<Vec<_>>().join(" > ")
    })
}

fn escape(t: &str) -> String {
    t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The action `{key:...}` names: "Name", or "Category/Name" where more than one category has it. Action names can have
/// a "/" of their own.
fn action(text: &str) -> Option<usize> {
    let find = |cat: Option<&str>, name: &str| ACTIONS.iter().position(|a| a.name == name && cat.is_none_or(|c| a.cat.name() == c));
    find(None, text).or_else(|| text.split_once('/').and_then(|(cat, name)| find(Some(cat), name)))
}

/// The keys of action `i` as they are set now.
fn keys(i: usize) -> Option<String> {
    now().1.get(i).map(|c| c.to_string())
}

/// The pages' small part of Markdown as HTML: headings, paragraphs, lists, bold, italics, code, links to pages, and the
/// shortcuts `{key:Action}` and `{{keys:Category}}`.
fn html(text: &str) -> String {
    let mut out = String::new();
    // The open list's tag, and the lines of the paragraph being gathered.
    let mut list = "";
    let mut para: Vec<&str> = Vec::new();
    for line in text.lines().chain([""]) {
        let item = line.strip_prefix("- ").map(|t| ("ul", t)).or_else(|| {
            let (n, t) = line.split_once(". ")?;
            (!n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())).then_some(("ol", t))
        });
        let head = line.strip_prefix("## ").map(|t| ("h2", t)).or_else(|| line.strip_prefix("# ").map(|t| ("h1", t)));
        let table = line.strip_prefix("{{keys:").and_then(|t| t.strip_suffix("}}"));
        let plain = item.is_none() && head.is_none() && table.is_none() && !line.trim().is_empty();
        if !para.is_empty() && !plain {
            let _ = write!(out, "<p>{}</p>", inline(&para.join(" ")));
            para.clear();
        }
        let tag = item.map_or("", |i| i.0);
        // A blank line does not end a list: the next line decides.
        if list != tag && !line.trim().is_empty() {
            if !list.is_empty() {
                let _ = write!(out, "</{list}>");
            }
            if !tag.is_empty() {
                let _ = write!(out, "<{tag}>");
            }
            list = tag;
        }
        if let Some((_, t)) = item {
            let _ = write!(out, "<li>{}</li>", inline(t));
        } else if let Some((h, t)) = head {
            let _ = write!(out, "<{h}>{}</{h}>", inline(t));
        } else if let Some(cat) = table {
            out += "<table>";
            for (i, a) in ACTIONS.iter().enumerate().filter(|(_, a)| a.cat.name() == cat) {
                let shown = keys(i).map_or_else(|| os_lang::owned("no shortcut set"), |k| format!("<kbd>{}</kbd>", escape(&k)));
                let _ = write!(out, "<tr><td>{}</td><td>{shown}</td></tr>", escape(os_lang::t(a.name)));
            }
            out += "</table>";
        } else if plain {
            para.push(line.trim());
        }
    }
    if !list.is_empty() {
        let _ = write!(out, "</{list}>");
    }
    out
}

/// A line's text as HTML.
fn inline(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    'text: while let Some(c) = rest.chars().next() {
        for (open, close) in [("`", "`"), ("**", "**"), ("*", "*"), ("{key:", "}"), ("[", ")")] {
            let Some((inner, after)) = rest.strip_prefix(open).and_then(|r| r.split_once(close)) else { continue };
            out += &match open {
                "`" => format!("<code>{}</code>", escape(inner)),
                "**" => format!("<b>{}</b>", inline(&on_screen(inner))),
                "*" => format!("<i>{}</i>", inline(inner)),
                "[" => match inner.split_once("](") {
                    Some((label, page)) => format!("<a href=\"{}.html\">{}</a>", escape(page), inline(label)),
                    None => continue,
                },
                _ => match action(inner) {
                    // The page still reads well when the person took the action's shortcut away.
                    Some(i) => keys(i).map_or_else(|| os_lang::owned("no shortcut set"), |k| format!("<kbd>{}</kbd>", escape(&k))),
                    None => escape(inner),
                },
            };
            rest = after;
            continue 'text;
        }
        out += &escape(c.encode_utf8(&mut [0; 4]));
        rest = &rest[c.len_utf8()..];
    }
    out
}

// ---- Opening ----

/// Makes the pages ready and gives what the web browser opens for `page` (without [`SCHEME`]).
///
/// On Linux a browser installed as a Snap or Flatpak can read neither the hidden folders of the home folder nor /tmp,
/// so the program hands the pages out itself, to this computer only, for as long as it runs. Elsewhere, or when that
/// does not work, they are files.
pub fn ready(page: &str) -> Result<String, String> {
    #[cfg(all(unix, not(target_os = "macos")))]
    if let Some(port) = serve::port() {
        return Ok(format!("http://127.0.0.1:{port}/{page}.html"));
    }
    let folders = [os_paths::user_file("Manual"), Some(std::env::temp_dir().join("Lemon Studio Manual"))];
    let mut problem = String::new();
    for dir in folders.into_iter().flatten() {
        match write_to(&dir) {
            Ok(()) => return Ok(dir.join(format!("{page}.html")).to_string_lossy().into_owned()),
            Err(e) => problem = format!("{}: {e}", dir.display()),
        }
    }
    Err(problem)
}

/// Writes every page into `dir`.
pub fn write_to(dir: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    build().into_iter().try_for_each(|(name, text)| std::fs::write(dir.join(name), text))
}

#[cfg(all(unix, not(target_os = "macos")))]
mod serve {
    use std::io::{BufRead, BufReader, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::{Arc, Mutex, OnceLock};
    use std::time::Duration;

    type Pages = Vec<(String, String)>;

    /// The port the pages are at, with the pages as they are now; the first call starts handing them out.
    pub fn port() -> Option<u16> {
        static SERVER: OnceLock<Option<(u16, Arc<Mutex<Pages>>)>> = OnceLock::new();
        let start = || {
            let listener = TcpListener::bind(("127.0.0.1", 0)).ok()?;
            let port = listener.local_addr().ok()?.port();
            let pages: Arc<Mutex<Pages>> = Arc::default();
            let shared = pages.clone();
            std::thread::Builder::new()
                .name("manual".into())
                .spawn(move || {
                    for stream in listener.incoming().flatten() {
                        let _ = answer(stream, &shared);
                    }
                })
                .ok()?;
            Some((port, pages))
        };
        let (port, pages) = SERVER.get_or_init(start).as_ref()?;
        *pages.lock().ok()? = super::build();
        Some(*port)
    }

    /// Answers one request with the page it names. Nothing but the manual's pages can be asked for.
    fn answer(mut stream: TcpStream, pages: &Mutex<Pages>) -> std::io::Result<()> {
        // A connection that says nothing must not hold up the next one for long.
        stream.set_read_timeout(Some(Duration::from_millis(500)))?;
        stream.set_write_timeout(Some(Duration::from_secs(2)))?;
        let mut line = String::new();
        BufReader::new(std::io::Read::take(&stream, 4096)).read_line(&mut line)?;
        let name = line.split_whitespace().nth(1).unwrap_or_default().trim_start_matches('/');
        let name = if name.is_empty() { "index.html" } else { name };
        let page = pages.lock().ok().and_then(|p| p.iter().find(|p| p.0 == name).map(|p| p.1.clone()));
        let (status, body) = page.map_or(("404 Not Found", "There is no such page.".into()), |p| ("200 OK", p));
        write!(stream, "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}", body.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::menus::{submenu, MENUS};

    /// The written text: every page and the plugins' sections, with a name for messages.
    fn texts() -> Vec<(&'static str, &'static str)> {
        PAGES.iter().copied().chain([("plugins.md", PLUGIN_TEXT)]).collect()
    }

    /// What stands between `open` and `close` in `text`.
    fn between(text: &'static str, open: &str, close: &str) -> Vec<&'static str> {
        text.split(open).skip(1).filter_map(|t| t.split_once(close)).map(|t| t.0).collect()
    }

    #[test]
    fn every_built_in_plugin_has_a_page() {
        let all = entries();
        for a in crate::plugins::builtin().iter().chain(&crate::plugins::builtin_effects()) {
            assert!(all.iter().any(|e| e.name == a.desc.name), "docs/manual/plugins.md has no section for {}", a.desc.name);
        }
        let known: Vec<_> = crate::manual_controls::plugins().chain([crate::container::CONTAINER]).collect();
        for e in &all {
            assert!(known.contains(&e.name), "docs/manual/plugins.md has {}, which is not a built-in plugin", e.name);
            assert!(["yes", "partly", "no", "-"].contains(&e.loads) && !e.text.trim().is_empty(), "{}", e.name);
        }
        let mut files: Vec<_> = build().into_iter().map(|p| p.0).collect();
        let n = files.len();
        files.sort();
        files.dedup();
        assert_eq!(files.len(), n, "two pages with one file name");
    }

    #[test]
    fn shortcuts_named_are_actions() {
        for (page, text) in texts() {
            for k in between(text, "{key:", "}") {
                assert!(action(k).is_some(), "{page}: no action {k:?}");
            }
            for c in between(text, "{{keys:", "}}") {
                assert!(ACTIONS.iter().any(|a| a.cat.name() == c), "{page}: no category {c:?}");
            }
        }
    }

    /// Every link leads to a page.
    #[test]
    fn links_lead_somewhere() {
        let pages = build();
        for (page, text) in &pages {
            for to in text.split("href=\"").skip(1).filter_map(|t| t.split_once('"')).map(|t| t.0) {
                assert!(pages.iter().any(|p| p.0 == to), "{page} links to {to}");
            }
        }
    }

    /// `**FILE > Export audio...**` and the like are entries of the menus.
    #[test]
    fn menu_entries_named_are_there() {
        let app = App::new(None);
        let mut seen = 0;
        for (page, text) in texts() {
            for path in text.split("**").skip(1).step_by(2).filter(|p| p.contains(" > ")) {
                let parts: Vec<&str> = path.split(" > ").collect();
                let Some(m) = MENUS.iter().position(|m| m.title == parts[0]) else { continue };
                let item = MENUS[m].cols.iter().flat_map(|c| c.1).find(|i| i.label == parts[1]);
                assert!(item.is_some(), "{page}: no {path:?}");
                if let Some(entry) = parts.get(2) {
                    let sub = submenu(m, parts[1]).unwrap_or_else(|| panic!("{page}: {path:?} has no submenu"))(&app.state);
                    assert!(sub.iter().any(|i| i.label == *entry), "{page}: no {path:?}");
                }
                seen += 1;
            }
        }
        assert!(seen > 20, "{seen}");
    }

    /// Bold is for names seen on the screen: each is a text in the program's or a plugin's source.
    #[test]
    fn names_in_bold_are_on_the_screen() {
        fn read(dir: &std::path::Path, out: &mut String) {
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let p = e.path();
                if p.is_dir() {
                    if p.file_name().is_none_or(|n| n != "target") {
                        read(&p, out);
                    }
                } else if p.extension().is_some_and(|x| x == "rs") && !p.ends_with("os-app/src/manual.rs") {
                    *out += &std::fs::read_to_string(&p).unwrap_or_default().to_lowercase();
                }
            }
        }
        let root = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
        let mut source = String::new();
        read(&root.join("crates"), &mut source);
        read(&root.join("plugins"), &mut source);
        let mut missing = Vec::new();
        for (page, text) in texts() {
            // The odd pieces of a text split at ** are the bold ones.
            for name in text.split("**").skip(1).step_by(2).flat_map(|t| t.split(" > ")) {
                let name = name.to_lowercase();
                if !source.contains(&format!("\"{name}\"")) && !source.contains(&format!("\"{name}...\"")) {
                    missing.push(format!("{page}: {name}"));
                }
            }
        }
        assert!(missing.is_empty(), "not on the screen: {missing:#?}");
    }

    /// What a page has besides its words: names in bold, shortcuts, links, and how many headings, items and paragraphs.
    fn shape(text: &'static str) -> Vec<String> {
        let mut out: Vec<String> = text.split("**").skip(1).step_by(2).map(|t| format!("bold {t}")).collect();
        out.extend(between(text, "{key:", "}").into_iter().map(|t| format!("key {t}")));
        out.extend(between(text, "](", ")").into_iter().map(|t| format!("link {t}")));
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            out.push(line.split(' ').next().filter(|w| matches!(*w, "#" | "##" | "-")).unwrap_or("text").to_string());
        }
        out.sort();
        out
    }

    /// The translations have every page and plugin, with the same names, shortcuts, links and parts as the English.
    #[test]
    fn translations_match_the_english_pages() {
        // Folders of sounds keep their English names on the disk, so the translations have them in italics.
        let folders = ["bold Drums", "bold Kicks", "bold Recorded"];
        let same = |what: String, english: &'static str, other: &'static str| {
            let mut english = shape(english);
            english.retain(|s| !folders.contains(&s.as_str()));
            assert_eq!(shape(other), english, "{what} differs from the English page: update its translation");
        };
        for book in BOOKS {
            for (page, text) in PAGES.iter().chain([&("index", INDEX_TEXT)]) {
                let other = book.pages.iter().find(|p| p.0 == *page).unwrap_or_else(|| panic!("{} has no {page}", book.tag));
                same(format!("docs/manual/{}/{page}.md", book.tag), text, other.1);
            }
            let translated: Vec<_> = sections(book.plugins).collect();
            for e in entries() {
                let s = translated.iter().find(|s| s.0 == e.name).unwrap_or_else(|| panic!("docs/manual/{}/plugins.md has no {}", book.tag, e.name));
                same(format!("docs/manual/{}/plugins.md, {}", book.tag, e.name), e.text, s.1);
            }
            assert_eq!(translated.len(), entries().len(), "{}", book.tag);
        }
    }

    /// The pages come in the interface's language, with the names in bold as the interface has them.
    #[test]
    fn pages_are_in_the_language() {
        os_lang::set_for_this_thread(os_lang::find("de"));
        let start = std::time::Instant::now();
        let pages = build();
        let took = start.elapsed();
        let title = title("manual:mixer");
        os_lang::set_for_this_thread(None);
        if let Some(dir) = std::env::var_os("OS_MANUAL_SHOT") {
            println!("{took:?}");
            for tag in ["de", "es", "fr", "zh-CN", "en"] {
                os_lang::set_for_this_thread(os_lang::find(tag));
                write_to(&std::path::Path::new(&dir).join(tag)).unwrap();
            }
            os_lang::set_for_this_thread(None);
        }
        let page = |name: &str| &pages.iter().find(|p| p.0 == name).unwrap().1;
        assert_eq!(title, Some("Der Mixer"));
        assert!(page("exporting.html").contains("<b>DATEI &gt; Audio exportieren...</b>"), "{}", page("exporting.html"));
        assert!(page("mixer.html").contains("<b>TRACK</b>"), "a caption the interface leaves in English");
        assert!(page("mixer.html").contains("<html lang=de>") && page("mixer.html").contains("<h1>Der Mixer</h1>"));
        assert!(page("plugin-lemon-keys.html").contains("Flügel") && page("plugin-lemon-keys.html").contains("<h2>Regler</h2>"));
        for (name, page) in &pages {
            assert!(!page.contains("**") && !page.contains("{key"), "{name} has markup left");
        }
        assert!(build().iter().any(|p| p.1.contains("<h1>The mixer</h1>")), "English again");
    }

    #[test]
    fn text_becomes_html() {
        assert_eq!(html("# A & B\n\none\ntwo **b `c*`**\n\n- x\n- [y](mixer)\n\n1. z\n"), "<h1>A &amp; B</h1><p>one two <b>b <code>c*</code></b></p><ul><li>x</li><li><a href=\"mixer.html\">y</a></li></ul><ol><li>z</li></ol>");
        assert_eq!(inline("{key:Help index} 2 * 3 <"), "<kbd>F1</kbd> 2 * 3 &lt;");
        for (name, page) in build() {
            assert!(!page.contains("**") && !page.contains("{key"), "{name} has markup left");
        }
    }

    /// F1 opens the page about the window in front, a built-in plugin's own page included.
    #[test]
    fn f1_opens_the_page_about_what_is_in_front() {
        use crate::keys::{Key, NamedKey};
        let mut app = App::new(None);
        for (w, page) in [(Win::Mixer, "The mixer"), (Win::Playlist, "The arranger"), (Win::PianoRoll, "The piano roll"), (Win::ChannelRack, "The instrument rack"), (Win::Events, "Automation")] {
            app.state.raise(w);
            app.key(&Key::Named(NamedKey::F1), false, false);
            assert_eq!(app.state.message.as_deref(), Some(format!("Opening the manual: {page}").as_str()));
        }
        app.state.settings.open = true;
        assert_eq!(in_front(&app.state), "manual:settings");
        app.state.settings.open = false;
        app.state.session.plugins = crate::plugins::Plugins::builtins();
        let i = app.state.session.plugins.available.iter().position(|a| a.desc.name == "Lemon Keys").unwrap();
        app.state.session.plugins.create(0, i).unwrap();
        let key = *app.state.session.plugins.hosted.keys().next().unwrap();
        assert_eq!(of_window(&app.state, Win::Hosted(key)), "manual:plugin-lemon-keys");
        assert_eq!(title("manual:plugin-lemon-keys"), Some("Lemon Keys"));
    }

    #[test]
    fn the_pages_are_written() {
        let dir = std::env::temp_dir().join(format!("lemon-manual-{}", std::process::id()));
        write_to(&dir).unwrap();
        assert!(std::fs::read_to_string(dir.join("plugin-lemon-keys.html")).unwrap().contains("<h2>Controls</h2>"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn the_pages_are_handed_out() {
        use std::io::{Read, Write};
        let port = serve::port().unwrap();
        let ask = |path: &str| {
            let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            write!(s, "GET {path} HTTP/1.1\r\n\r\n").unwrap();
            let mut t = String::new();
            s.read_to_string(&mut t).unwrap();
            t
        };
        assert!(ask("/mixer.html").contains("<h1>The mixer</h1>"));
        assert!(ask("/../../etc/passwd").starts_with("HTTP/1.1 404"));
    }
}
