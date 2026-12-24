// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! VIEW ▸ Background ▸ Set dynamic wallpaper / HTML document: a page of text and pictures behind the windows
//! (`crate::wallpaper` holds and paints it).
//!
//! Lemon Studio has no web browser inside, so this draws the plain part of HTML: headings, paragraphs, line breaks,
//! lists, rules, bold text, `font`, `center`, pictures next to the document, and the colours, sizes and alignment of
//! `style` attributes and simple `style` sheets (`body`, `h1`, `.name`, `#name`). Scripts, tables' columns, links and
//! anything from the network are left out. A text file is shown line by line. `{version}`, `{project}` and `{tempo}` in
//! the text show Lemon Studio's version, the project's name and its tempo as they are now.

use os_ui::{Color, Rect};
use std::path::{Path, PathBuf};

use crate::app::Ui;

/// Larger documents are not read.
const MAX_BYTES: u64 = 1 << 20;
const MARGIN: f32 = 24.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Look {
    size: f32,
    /// `None`: the theme's text colour.
    color: Option<Color>,
    bold: bool,
    align: Align,
    hidden: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct Run {
    text: String,
    look: Look,
}

#[derive(Clone, Debug, PartialEq)]
enum Block {
    /// A line of text (it wraps), and the space above it.
    Text { runs: Vec<Run>, align: Align, above: f32 },
    Picture { image: usize, width: Option<f32>, align: Align },
    Rule,
}

type Image = (usize, usize, Vec<u32>);

/// A document as read.
#[derive(Debug, Default)]
pub struct Page {
    back: Option<Color>,
    back_image: Option<usize>,
    images: Vec<Image>,
    blocks: Vec<Block>,
}

/// Whether a wallpaper's name is a document's.
pub fn is_document(name: &str) -> bool {
    let ext = Path::new(name.trim()).extension().map(|e| e.to_string_lossy().to_ascii_lowercase());
    matches!(ext.as_deref(), Some("html" | "htm" | "txt"))
}

pub fn read(path: &Path) -> Option<Page> {
    if std::fs::metadata(path).ok()?.len() > MAX_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    let text = String::from_utf8_lossy(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes)).into_owned();
    Some(parse(&text, path.parent()))
}

fn color(s: &str) -> Option<Color> {
    let s = s.trim().to_ascii_lowercase();
    if let Some(hex) = s.strip_prefix('#') {
        if !hex.is_ascii() {
            return None;
        }
        let long = if hex.len() == 3 { hex.chars().flat_map(|c| [c, c]).collect() } else { hex.to_string() };
        return (long.len() == 6).then(|| u32::from_str_radix(&long, 16).ok()).flatten().map(Color::rgb);
    }
    if let Some(args) = s.strip_prefix("rgba(").or_else(|| s.strip_prefix("rgb(")) {
        let mut v = args.trim_end_matches(')').split([',', ' ', '/']).filter(|p| !p.is_empty()).map(|p| p.parse::<f32>().unwrap_or(0.0));
        let (r, g, b) = (v.next()?, v.next()?, v.next()?);
        let byte = |x: f32| x.clamp(0.0, 255.0) as u8;
        return Some(Color { r: byte(r), g: byte(g), b: byte(b), a: 255 });
    }
    let named = [
        ("black", 0x000000), ("white", 0xffffff), ("gray", 0x808080), ("grey", 0x808080), ("silver", 0xc0c0c0),
        ("red", 0xff0000), ("maroon", 0x800000), ("orange", 0xffa500), ("yellow", 0xffff00), ("olive", 0x808000),
        ("lime", 0x00ff00), ("green", 0x008000), ("teal", 0x008080), ("cyan", 0x00ffff), ("aqua", 0x00ffff),
        ("blue", 0x0000ff), ("navy", 0x000080), ("purple", 0x800080), ("magenta", 0xff00ff), ("fuchsia", 0xff00ff),
        ("pink", 0xffc0cb), ("gold", 0xffd700), ("brown", 0xa52a2a),
    ];
    named.iter().find(|(n, _)| *n == s).map(|&(_, hex)| Color::rgb(hex))
}

/// A length in pixels; `em` and `%` are of `of`.
fn length(s: &str, of: f32) -> Option<f32> {
    let s = s.trim();
    let end = s.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(s.len());
    let n: f32 = s[..end].parse().ok()?;
    let v = match s[end..].trim() {
        "em" | "rem" => n * of,
        "%" => n / 100.0 * of,
        "pt" => n * 4.0 / 3.0,
        _ => n,
    };
    Some(v.clamp(0.0, 8192.0))
}

fn align(s: &str) -> Option<Align> {
    match s.trim().to_ascii_lowercase().as_str() {
        "left" => Some(Align::Left),
        "center" | "middle" => Some(Align::Center),
        "right" => Some(Align::Right),
        _ => None,
    }
}

/// The file a `url(...)` names.
fn url(s: &str) -> Option<&str> {
    let s = &s[s.find("url(")? + 4..];
    Some(s[..s.find(')')?].trim().trim_matches(['"', '\'']))
}

struct Tag {
    name: String,
    close: bool,
    attrs: Vec<(String, String)>,
}

impl Tag {
    fn parse(s: &str) -> Tag {
        let (close, s) = s.strip_prefix('/').map_or((false, s), |s| (true, s));
        let end = s.find(|c: char| c.is_whitespace() || c == '/').unwrap_or(s.len());
        let name = s[..end].to_ascii_lowercase();
        let mut attrs = Vec::new();
        let mut rest = s[end..].trim_start_matches(|c: char| c.is_whitespace() || c == '/');
        while !rest.is_empty() {
            let end = rest.find(|c: char| c.is_whitespace() || c == '=').unwrap_or(rest.len());
            let key = rest[..end].to_ascii_lowercase();
            rest = rest[end..].trim_start();
            let mut value = "";
            if let Some(r) = rest.strip_prefix('=') {
                let r = r.trim_start();
                match r.chars().next().filter(|c| matches!(c, '"' | '\'')) {
                    Some(q) => {
                        let r = &r[1..];
                        let end = r.find(q).unwrap_or(r.len());
                        value = &r[..end];
                        rest = r[end..].strip_prefix(q).unwrap_or("");
                    }
                    None => {
                        let end = r.find(char::is_whitespace).unwrap_or(r.len());
                        value = &r[..end];
                        rest = &r[end..];
                    }
                }
            }
            if !key.is_empty() {
                attrs.push((key, entities(value)));
            }
            rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '/');
        }
        Tag { name, close, attrs }
    }

    fn get(&self, key: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }
}

fn entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let known = rest.find(';').filter(|&e| e <= 10).and_then(|e| {
            let c = match &rest[1..e] {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                "nbsp" => '\u{a0}',
                "copy" => '©',
                "mdash" => '—',
                "ndash" => '–',
                "hellip" => '…',
                "bull" => '•',
                n => {
                    let n = n.strip_prefix('#')?;
                    let v = match n.strip_prefix(['x', 'X']) {
                        Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                        None => n.parse().ok()?,
                    };
                    char::from_u32(v)?
                }
            };
            Some((c, e))
        });
        match known {
            Some((c, e)) => {
                out.push(c);
                rest = &rest[e + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

struct Parser<'a> {
    dir: Option<&'a Path>,
    page: Page,
    /// Style sheet rules: one plain selector and its declarations.
    rules: Vec<(String, String)>,
    /// The open tags, each with the look outside it.
    open: Vec<(String, Look)>,
    look: Look,
    runs: Vec<Run>,
    above: f32,
}

impl Parser<'_> {
    fn image(&mut self, src: &str) -> Option<usize> {
        // Only files: nothing is fetched.
        if src.contains("://") && !src.starts_with("file://") || src.starts_with("data:") {
            return None;
        }
        let path: PathBuf = crate::wallpaper::resolve(src.strip_prefix("file://").unwrap_or(src), self.dir);
        self.page.images.push(crate::wallpaper::read(&path)?);
        Some(self.page.images.len() - 1)
    }

    fn declarations(&mut self, css: &str, body: bool) {
        for (k, v) in css.split(';').filter_map(|d| d.split_once(':')) {
            let v = v.trim().trim_end_matches("!important").trim();
            match k.trim().to_ascii_lowercase().as_str() {
                "color" => self.look.color = color(v).or(self.look.color),
                "font-size" => self.look.size = length(v, self.look.size).unwrap_or(self.look.size).clamp(6.0, 300.0),
                "font-weight" => self.look.bold = v == "bold" || v.parse::<u32>().is_ok_and(|w| w >= 600),
                "text-align" => self.look.align = align(v).unwrap_or(self.look.align),
                "display" if v == "none" => self.look.hidden = true,
                "background" | "background-color" | "background-image" if body => {
                    if let Some(i) = url(v).map(str::to_string).and_then(|u| self.image(&u)) {
                        self.page.back_image = Some(i);
                    }
                    if let Some(c) = color(v).or_else(|| v.split_whitespace().find_map(color)) {
                        self.page.back = Some(c);
                    }
                }
                _ => {}
            }
        }
    }

    fn sheet(&mut self, css: &str) {
        let mut css = css.to_string();
        while let Some(i) = css.find("/*") {
            let end = css[i + 2..].find("*/").map_or(css.len(), |e| i + 2 + e + 2);
            css.replace_range(i..end, " ");
        }
        for rule in css.split('}') {
            let Some((selectors, body)) = rule.split_once('{') else { continue };
            for s in selectors.split(',') {
                self.rules.push((s.trim().to_ascii_lowercase(), body.to_string()));
            }
        }
    }

    /// Ends the line being filled.
    fn flush(&mut self, above_next: f32) {
        let mut runs = std::mem::take(&mut self.runs);
        if let Some(last) = runs.last_mut() {
            last.text.truncate(last.text.trim_end_matches(' ').len());
        }
        if runs.iter().any(|r| !r.text.is_empty()) {
            let align = runs[0].look.align;
            self.page.blocks.push(Block::Text { runs, align, above: std::mem::take(&mut self.above) });
        }
        self.above = self.above.max(above_next);
    }

    fn text(&mut self, raw: &str) {
        if self.look.hidden {
            return;
        }
        let mut out = String::new();
        let mut space = self.runs.last().is_none_or(|r| r.text.ends_with(' '));
        for c in raw.chars() {
            if c.is_ascii_whitespace() {
                if !space {
                    out.push(' ');
                }
                space = true;
            } else {
                out.push(c);
                space = false;
            }
        }
        if !out.is_empty() {
            self.runs.push(Run { text: entities(&out), look: self.look });
        }
    }

    fn tag(&mut self, t: &Tag) {
        // Browsers' own sizes and margins, in parts of a 16 pixel text.
        let heading = match t.name.as_str() {
            "h1" => Some((32.0, 21.0)),
            "h2" => Some((24.0, 20.0)),
            "h3" => Some((19.0, 19.0)),
            "h4" => Some((16.0, 21.0)),
            "h5" => Some((13.0, 22.0)),
            "h6" => Some((11.0, 25.0)),
            _ => None,
        };
        let above = match t.name.as_str() {
            _ if heading.is_some() => heading.map(|h| h.1),
            "p" | "ul" | "ol" | "pre" | "blockquote" => Some(16.0),
            "div" | "center" | "li" | "tr" | "section" | "header" | "footer" | "main" | "article" | "table" | "body" => Some(0.0),
            _ => None,
        };
        if let Some(a) = above {
            self.flush(a);
        }
        if t.close {
            if let Some(i) = self.open.iter().rposition(|(n, _)| *n == t.name) {
                self.look = self.open[i].1;
                self.open.truncate(i);
            }
            return;
        }
        match t.name.as_str() {
            "br" => {
                if self.runs.is_empty() {
                    self.above += self.look.size * 1.25;
                }
                return self.flush(0.0);
            }
            "hr" => {
                self.flush(0.0);
                return self.page.blocks.push(Block::Rule);
            }
            "img" => {
                self.flush(0.0);
                if let Some(image) = t.get("src").and_then(|s| self.image(s)).filter(|_| !self.look.hidden) {
                    let width = t.get("width").and_then(|w| length(w, 640.0));
                    self.page.blocks.push(Block::Picture { image, width, align: self.look.align });
                }
                return;
            }
            "meta" | "link" | "input" | "wbr" | "source" | "!doctype" => return,
            _ => {}
        }
        self.open.push((t.name.clone(), self.look));
        if let Some((size, _)) = heading {
            (self.look.size, self.look.bold) = (size, true);
        }
        match t.name.as_str() {
            "b" | "strong" | "th" => self.look.bold = true,
            "center" => self.look.align = Align::Center,
            "small" => self.look.size *= 0.83,
            "big" => self.look.size *= 1.2,
            "title" | "template" | "select" | "svg" => self.look.hidden = true,
            "font" => {
                self.look.color = t.get("color").and_then(color).or(self.look.color);
                if let Some(n) = t.get("size").and_then(|s| s.parse::<usize>().ok()) {
                    self.look.size = [10.0, 13.0, 16.0, 18.0, 24.0, 32.0, 48.0][n.clamp(1, 7) - 1];
                }
            }
            _ => {}
        }
        self.look.align = t.get("align").and_then(align).unwrap_or(self.look.align);
        let body = t.name == "body";
        if body {
            self.look.color = t.get("text").and_then(color).or(self.look.color);
            self.page.back = t.get("bgcolor").and_then(color).or(self.page.back);
            if let Some(i) = t.get("background").and_then(|s| self.image(s)) {
                self.page.back_image = Some(i);
            }
        }
        let classes: Vec<String> = t.get("class").unwrap_or("").split_whitespace().map(|c| format!(".{}", c.to_ascii_lowercase())).collect();
        let id = t.get("id").map(|i| format!("#{}", i.to_ascii_lowercase()));
        let matching = |s: &str| s == t.name || s == "*" || classes.iter().any(|c| s == c || s.strip_prefix(t.name.as_str()) == Some(c)) || id.as_deref() == Some(s);
        let css: Vec<String> = self.rules.iter().filter(|(s, _)| matching(s)).map(|(_, d)| d.clone()).collect();
        for d in css {
            self.declarations(&d, body || t.name == "html");
        }
        if let Some(d) = t.get("style") {
            self.declarations(d, body);
        }
        if t.name == "li" {
            self.runs.push(Run { text: "• ".into(), look: self.look });
        }
    }
}

/// Reads `text`, whose pictures are in `dir`. Text without a tag is shown line by line.
pub fn parse(text: &str, dir: Option<&Path>) -> Page {
    let look = Look { size: 16.0, color: None, bold: false, align: Align::Left, hidden: false };
    let mut p = Parser { dir, page: Page::default(), rules: Vec::new(), open: Vec::new(), look, runs: Vec::new(), above: 0.0 };
    let tagged = text.match_indices('<').any(|(i, _)| text[i + 1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '!' || c == '/'));
    if !tagged {
        for line in text.lines() {
            if line.trim().is_empty() {
                p.above += 20.0;
            } else {
                p.runs.push(Run { text: line.replace('\t', "    "), look });
                p.flush(0.0);
            }
        }
        return p.page;
    }
    let mut rest = text;
    while let Some(i) = rest.find('<') {
        p.text(&rest[..i]);
        rest = &rest[i + 1..];
        if let Some(r) = rest.strip_prefix("!--") {
            rest = r.find("-->").map_or("", |e| &r[e + 3..]);
            continue;
        }
        if !rest.starts_with(|c: char| c.is_ascii_alphabetic() || c == '!' || c == '/') {
            p.text("&lt;");
            continue;
        }
        let Some(end) = rest.find('>') else {
            rest = "";
            break;
        };
        let tag = Tag::parse(&rest[..end]);
        rest = &rest[end + 1..];
        if !tag.close && matches!(tag.name.as_str(), "script" | "style") {
            let close = format!("</{}", tag.name);
            // Lowered for the search only: ASCII case leaves every byte where it is.
            let end = rest.to_ascii_lowercase().find(&close).unwrap_or(rest.len());
            if tag.name == "style" {
                p.sheet(&rest[..end]);
            }
            rest = rest[end..].find('>').map_or("", |e| &rest[end + e + 1..]);
            continue;
        }
        p.tag(&tag);
    }
    p.text(rest);
    p.flush(0.0);
    p.page
}

/// What the names in braces stand for.
pub struct Facts {
    pub version: String,
    pub project: String,
    pub tempo: String,
}

impl Facts {
    pub fn now(s: &crate::app::State) -> Facts {
        let titled = s.session.project.info.title.clone().filter(|t| !t.is_empty());
        let project = titled.or_else(|| s.session.path.as_ref().and_then(|p| p.file_stem()).map(|n| n.to_string_lossy().into_owned()));
        let tempo = format!("{:.3}", s.session.tempo());
        Facts {
            version: crate::version::staged().to_string(),
            project: project.unwrap_or_else(|| os_lang::owned("untitled")),
            tempo: tempo.trim_end_matches('0').trim_end_matches('.').to_string(),
        }
    }
}

fn fill_in(s: &str, f: &Facts) -> String {
    if !s.contains('{') {
        return s.to_string();
    }
    s.replace("{version}", &f.version).replace("{project}", &f.project).replace("{tempo}", &f.tempo)
}

impl Page {
    /// Draws the page over `work`, from its top; what does not fit is cut off.
    pub fn paint(&self, ui: &mut Ui, work: Rect, facts: &Facts) {
        ui.c.push_clip(work);
        if let Some(c) = self.back {
            ui.c.fill_rect(work, c);
        }
        if let Some((w, h, px)) = self.back_image.and_then(|i| self.images.get(i)) {
            // Covering the area with its proportions kept, centred.
            let k = (work.w / *w as f32).max(work.h / *h as f32);
            let (dw, dh) = (*w as f32 * k, *h as f32 * k);
            ui.c.image(Rect::new(work.cx() - dw / 2.0, work.cy() - dh / 2.0, dw, dh), *w, *h, px);
        }
        let (left, width) = (work.x + MARGIN, (work.w - 2.0 * MARGIN).max(1.0));
        let at = |align: Align, w: f32| match align {
            Align::Left => left,
            Align::Center => left + (width - w) / 2.0,
            Align::Right => left + width - w,
        };
        let mut y = work.y + MARGIN;
        for b in &self.blocks {
            if y >= work.bottom() {
                break;
            }
            match b {
                Block::Rule => {
                    ui.c.fill_rect(Rect::new(left, y + 8.0, width, 1.0), ui.t.text_dim);
                    y += 17.0;
                }
                Block::Picture { image, width: want, align } => {
                    let Some((w, h, px)) = self.images.get(*image) else { continue };
                    let dw = want.unwrap_or(*w as f32).clamp(1.0, width);
                    let dh = *h as f32 * dw / *w as f32;
                    ui.c.image(Rect::new(at(*align, dw), y, dw, dh), *w, *h, px);
                    y += dh + 4.0;
                }
                Block::Text { runs, align, above } => {
                    y += above;
                    for line in wrap(ui, runs, width, facts) {
                        let w: f32 = line.iter().map(|p| p.2).sum();
                        let size = line.iter().fold(0.0f32, |m, p| m.max(p.1.size));
                        let mut x = at(*align, w);
                        let base = y + size;
                        for (text, look, w) in &line {
                            let c = look.color.unwrap_or(ui.t.text);
                            ui.c.text(font(look), x, base, c, text);
                            x += w;
                        }
                        y += size * 1.25;
                    }
                }
            }
        }
        ui.c.pop_clip();
    }
}

fn font(look: &Look) -> os_ui::Font {
    let f = crate::views::fnt(look.size);
    if look.bold { f.bold() } else { f }
}

/// `runs` cut into lines at spaces, each piece with its look and width.
fn wrap(ui: &mut Ui, runs: &[Run], width: f32, facts: &Facts) -> Vec<Vec<(String, Look, f32)>> {
    let mut lines: Vec<Vec<(String, Look, f32)>> = vec![Vec::new()];
    let mut used = 0.0;
    for r in runs {
        let f = font(&r.look);
        for word in fill_in(&r.text, facts).split_inclusive(' ') {
            let w = ui.c.text_width(f, word);
            let bare = ui.c.text_width(f, word.trim_end());
            if used > 0.0 && used + bare > width {
                lines.push(Vec::new());
                used = 0.0;
            }
            used += w;
            let line = lines.last_mut().expect("never empty");
            match line.last_mut() {
                Some(last) if last.1 == r.look => {
                    last.0.push_str(word);
                    last.2 += w;
                }
                _ => line.push((word.to_string(), r.look, w)),
            }
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(p: &Page) -> Vec<String> {
        p.blocks
            .iter()
            .map(|b| match b {
                Block::Text { runs, .. } => runs.iter().map(|r| r.text.as_str()).collect(),
                Block::Picture { .. } => "[picture]".into(),
                Block::Rule => "[rule]".into(),
            })
            .collect()
    }

    #[test]
    fn a_page_reads_as_a_browser_reads_it() {
        let p = parse(
            "<!DOCTYPE html><html><head><title>No</title><style>/* a > b */ body { background: #102030; color: white } h1, .big { font-size: 40px } #me{color:#f00}</style>\
             <script>if (a < b) { document.write('<p>no</p>') }</script></head>\
             <body><!-- <p>no</p> --><h1 align=center>Hi &amp; <b>bye</b></h1>\n<p>One\n   two<br/>three</p><hr><ul><li>a<li>b</ul>\
             <span id='me' style=\"font-size: 2em\">red</span> 1 < 2 &#8364;&unknown;</body></html>",
            None,
        );
        assert_eq!(lines(&p), ["Hi & bye", "One two", "three", "[rule]", "• a", "• b", "red 1 < 2 €&unknown;"]);
        assert_eq!(p.back, Some(Color::rgb(0x102030)));
        let Block::Text { runs, align, .. } = &p.blocks[0] else { panic!("text") };
        assert_eq!((runs[0].look.size, runs[0].look.color, *align), (40.0, Some(Color::rgb(0xffffff)), Align::Center));
        let Block::Text { runs, .. } = &p.blocks[6] else { panic!("text") };
        assert_eq!((runs[0].look.size, runs[0].look.color), (32.0, Some(Color::rgb(0xff0000))));
        assert_eq!(runs[1].look.size, 16.0, "the look ends with its tag");
    }

    #[test]
    fn plain_text_keeps_its_lines_and_broken_pages_do_not_stop_it() {
        assert_eq!(lines(&parse("one\n\n a < b\n", None)), ["one", " a < b"]);
        for s in ["<", "<p", "<p style=", "</", "<!--", "<style>", "<a b='", "&#x;", "<h1>é</h1", "<script>é", "<p =x>y", "<p style='color:#é'>z"] {
            let _ = parse(s, None);
        }
        assert_eq!(lines(&parse("<img src='http://example.com/a.png'><p>x", None)), ["x"], "nothing is fetched");
        assert!(is_document("C:\\a\\Wall.HTM") && is_document("w.txt") && !is_document("w.png"));
    }
}
