// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Web Notebook: a web page or an HTML file that belongs to the song, in the manner of Fruity HTML NoteBook. Its
//! text shows here; the page itself opens in the web browser.

use std::path::Path;

use nih_plug::prelude::*;
use os_engine::effects::knob::*;
use os_ui::Rect;

use crate::page::{effect, Part};
use crate::planar::Through;
use crate::Control;

/// The project keeps the address alone, as the original does.
const KNOBS: [Knob; 0] = [];

effect!(LemonWebNotebook, WebNotebookKind, "lemon-web-notebook", b"LemonStudioWebNt", [Utility], Tools,
    "Lemon Web Notebook", "WEB NOTEBOOK", "Lemon Studio's notebook for web pages", KNOBS,
    page 560.0 [
        Part::Own("PAGE", 544.0, 60.0, &[
            Control::File { id: "address", x0: 8.0, y0: 8.0, x1: 408.0, y1: 28.0, show: address, edit: typed },
            Control::Button { id: "open", rect: Rect::new(424.0, 8.0, 112.0, 24.0), caption: "OPEN", help: "Open the page in the web browser", on: |_| false, act: open },
        ]),
        Part::Row,
        Part::Own("TEXT", 544.0, 312.0, &[Control::TextLines { id: "text", rect: Rect::new(8.0, 8.0, 528.0, 296.0), show: text_of, edit: |raw, _| raw.to_vec() }]),
    ],
    sound |_, _| Through,
    with { version: None, locate: Some(|_| Some(0)), blank: Some(|| vec![1, 0, 0, 0, 0]) }
);

/// The most of a file that is read for its text.
const MOST: u64 = 2 << 20;

/// The address: after the version, its length in a byte and its characters.
pub(crate) fn stored(raw: &[u8]) -> String {
    let n = raw.get(4).map_or(0, |n| usize::from(*n));
    raw.get(5..5 + n).map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default()
}

pub(crate) fn typed(raw: &[u8], text: &str) -> Vec<u8> {
    let text = text.trim();
    let mut n = text.len().min(255);
    while !text.is_char_boundary(n) {
        n -= 1;
    }
    let old = raw.get(4).map_or(0, |n| 5 + usize::from(*n));
    let mut b = raw.get(..4).unwrap_or(&[1, 0, 0, 0]).to_vec();
    b.push(n as u8);
    b.extend(&text.as_bytes()[..n]);
    b.extend(raw.get(old.max(5)..).unwrap_or_default());
    b
}

fn is_web(s: &str) -> bool {
    let s = s.to_ascii_lowercase();
    s.starts_with("http://") || s.starts_with("https://")
}

/// The file an address names.
fn file(address: &str) -> &Path {
    Path::new(address.strip_prefix("file://").unwrap_or(address))
}

fn is_page(address: &str) -> bool {
    file(address).extension().is_some_and(|e| ["html", "htm", "xhtml", "txt"].iter().any(|k| e.eq_ignore_ascii_case(k))) && file(address).is_file()
}

fn address(raw: &[u8]) -> (String, String) {
    let a = stored(raw);
    let about = match a.as_str() {
        "" => "Click to choose an HTML file, right-click to type an address",
        a if is_web(a) => "A web page",
        a if is_page(a) => "A file on this computer",
        _ => "No HTML file there",
    };
    (if a.is_empty() { "No page".into() } else { a }, about.into())
}

/// Opens the page: a web address, or a file that is one of a page's kinds, never a program.
fn open(raw: &[u8], _: &[i32]) -> Option<Vec<u8>> {
    let a = stored(raw);
    if !cfg!(test) && (is_web(&a) || is_page(&a)) {
        #[cfg(windows)]
        let program = "explorer";
        #[cfg(target_os = "macos")]
        let program = "open";
        #[cfg(all(unix, not(target_os = "macos")))]
        let program = "xdg-open";
        let _ = std::process::Command::new(program).arg(if is_web(&a) { a.clone() } else { file(&a).to_string_lossy().into_owned() }).spawn();
    }
    None
}

fn text_of(raw: &[u8]) -> String {
    let a = stored(raw);
    if a.is_empty() {
        return String::new();
    }
    if is_web(&a) {
        return os_ui::lang::owned("Press OPEN to see this page in the web browser.");
    }
    if !is_page(&a) {
        return String::new();
    }
    use std::io::Read;
    let mut b = Vec::new();
    match std::fs::File::open(file(&a)).and_then(|f| f.take(MOST).read_to_end(&mut b)) {
        Ok(_) => wrapped(&plain(&String::from_utf8_lossy(&b)), 84),
        Err(e) => os_ui::lang::tr!("The file does not open: {}", e),
    }
}

/// The text of an HTML page: no tags, scripts or styles; a new line for each block.
fn plain(html: &str) -> String {
    const BLOCKS: [&str; 16] = ["p", "div", "br", "li", "tr", "h1", "h2", "h3", "h4", "h5", "h6", "ul", "ol", "table", "pre", "title"];
    let mut out = String::new();
    let mut rest = html;
    let push = |out: &mut String, text: &str| {
        for c in text.chars() {
            let c = if c.is_whitespace() { ' ' } else { c };
            if c != ' ' || !(out.is_empty() || out.ends_with([' ', '\n'])) {
                out.push(c);
            }
        }
    };
    while let Some(a) = rest.find('<') {
        push(&mut out, &decoded(&rest[..a]));
        rest = &rest[a..];
        if rest.starts_with("<!--") {
            rest = rest.find("-->").map_or("", |e| &rest[e + 3..]);
            continue;
        }
        let Some(e) = rest.find('>') else { return out };
        let tag = &rest[1..e];
        let name: String = tag.trim_start_matches('/').chars().take_while(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase();
        rest = &rest[e + 1..];
        if !tag.starts_with('/') && (name == "script" || name == "style") {
            let end = format!("</{name}");
            let at = rest.char_indices().map(|(i, _)| i).find(|&i| rest.as_bytes()[i..].get(..end.len()).is_some_and(|s| s.eq_ignore_ascii_case(end.as_bytes())));
            rest = at.map_or("", |i| &rest[i..]);
        } else if BLOCKS.contains(&name.as_str()) && !out.is_empty() && !out.ends_with('\n') {
            out.truncate(out.trim_end_matches(' ').len());
            out.push('\n');
        }
    }
    push(&mut out, &decoded(rest));
    out.trim().into()
}

/// The characters behind `&amp;` and its like.
fn decoded(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(a) = rest.find('&') {
        out.push_str(&rest[..a]);
        rest = &rest[a..];
        let c = rest.find(';').filter(|e| *e < 10).and_then(|e| {
            let name = &rest[1..e];
            let c = match name {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                "nbsp" => ' ',
                _ => {
                    let n = name.strip_prefix('#')?;
                    let n = n.strip_prefix(['x', 'X']).map_or_else(|| n.parse().ok(), |h| u32::from_str_radix(h, 16).ok())?;
                    char::from_u32(n)?
                }
            };
            Some((c, e + 1))
        });
        let (c, n) = c.unwrap_or(('&', 1));
        out.push(c);
        rest = &rest[n..];
    }
    out + rest
}

/// Lines of at most `wide` characters, broken between words.
fn wrapped(text: &str, wide: usize) -> String {
    let mut out = String::new();
    for line in text.lines() {
        let mut n = 0;
        for word in line.split(' ') {
            let w = word.chars().count();
            if n > 0 && n + 1 + w > wide {
                out.push('\n');
                n = 0;
            } else if n > 0 {
                out.push(' ');
                n += 1;
            }
            out.push_str(word);
            n += w;
        }
        out.push('\n');
    }
    out.trim_end().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_kept_as_the_original_does() {
        let b = typed(&[1, 0, 0, 0, 3, b'a', b'b', b'c', 9], " https://example.com ");
        assert_eq!(b[4], 19);
        assert_eq!((stored(&b), b.last()), ("https://example.com".into(), Some(&9)));
        assert_eq!(typed(&b, "").len(), 6);
        assert_eq!(stored(&typed(&b, &"é".repeat(200))).chars().count(), 127);
        // A program is no page.
        assert!(!is_page("/bin/sh") && !is_web("ftp://a"));
    }

    #[test]
    fn the_text_of_a_page() {
        let page = "<html><head><title>Song &amp; notes</title><style>p { a > b }</style></head><body><!-- <p> --><h1>One</h1>\n<p>Two\n  three&#33;</p><SCRIPT>if (a<b) x();</SCRIPT><br>4 &lt; 5</body>";
        assert_eq!(plain(page), "Song & notes\nOne\nTwo three!\n4 < 5");
        assert_eq!(wrapped("aa bb cc\ndd", 5), "aa bb\ncc\ndd");
    }
}
