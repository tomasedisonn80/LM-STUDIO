// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The pages of text the notebooks keep, in the layout Fruity NoteBook and Fruity NoteBook 2 save them: the version,
//! the page shown, each page that has text as its number (from 1), length and text, -1, and whether it can be edited.

use crate::Control;

/// Pages a notebook has.
pub(crate) const PAGES: i32 = 100;

/// How the text of a page is stored.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Kind {
    /// UTF-16 after a length of seven bits a byte.
    Plain,
    /// RTF after a 32-bit length.
    Rich,
}

#[derive(Debug, PartialEq)]
struct Book {
    /// The version and the page shown, as stored.
    head: [u8; 8],
    pages: Vec<(i32, Vec<u8>)>,
    /// From the -1 on.
    tail: Vec<u8>,
}

impl Book {
    fn read(kind: Kind, b: &[u8]) -> Option<Book> {
        let head = b.get(..8)?.try_into().ok()?;
        let mut at = 8;
        let mut pages = Vec::new();
        loop {
            let page = b.get(at..at + 4).map(|s| i32::from_le_bytes(s.try_into().unwrap()))?;
            if !(1..=PAGES).contains(&page) {
                return Some(Book { head, pages, tail: b[at..].to_vec() });
            }
            at += 4;
            let mut len = 0usize;
            match kind {
                Kind::Rich => {
                    len = u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?) as usize;
                    at += 4;
                }
                Kind::Plain => {
                    for shift in (0..32).step_by(7) {
                        let x = *b.get(at)?;
                        at += 1;
                        len |= usize::from(x & 127) << shift;
                        if x < 128 {
                            break;
                        }
                    }
                }
            }
            pages.push((page, b.get(at..at.checked_add(len)?)?.to_vec()));
            at += len;
        }
    }

    fn write(&self, kind: Kind) -> Vec<u8> {
        let mut b = self.head.to_vec();
        for (page, text) in &self.pages {
            b.extend(page.to_le_bytes());
            let mut len = text.len();
            match kind {
                Kind::Rich => b.extend((len as u32).to_le_bytes()),
                Kind::Plain => {
                    while len > 127 {
                        b.push(len as u8 | 128);
                        len >>= 7;
                    }
                    b.push(len as u8);
                }
            }
            b.extend(text);
        }
        b.extend(&self.tail);
        b
    }

    fn page(&self) -> i32 {
        i32::from_le_bytes(self.head[4..].try_into().unwrap()).clamp(1, PAGES)
    }
}

/// A new notebook: the first page, all of them empty.
pub(crate) fn blank(version: i32) -> Vec<u8> {
    [&version.to_le_bytes()[..], &1i32.to_le_bytes(), &(-1i32).to_le_bytes(), &[1]].concat()
}

pub(crate) fn show(kind: Kind, raw: &[u8]) -> String {
    let Some(book) = Book::read(kind, raw) else { return String::new() };
    let Some((_, text)) = book.pages.iter().find(|p| p.0 == book.page()) else { return String::new() };
    let text = match kind {
        Kind::Plain => String::from_utf16_lossy(&text.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()),
        // Bytes past ASCII are the code page's; Latin letters are at the same place in Unicode.
        Kind::Rich => os_ui::plain_rtf(&text.iter().map(|b| *b as char).collect::<String>()),
    };
    text.replace("\r\n", "\n").replace('\r', "\n").trim_end_matches(['\0', '\n']).into()
}

/// The saved state with another text on the page shown. A page whose text stays keeps its bytes.
pub(crate) fn edit(kind: Kind, raw: &[u8], text: &str) -> Vec<u8> {
    let Some(mut book) = Book::read(kind, raw) else { return raw.to_vec() };
    if show(kind, raw) == text {
        return raw.to_vec();
    }
    let page = book.page();
    let at = book.pages.partition_point(|p| p.0 < page);
    if book.pages.get(at).is_some_and(|p| p.0 == page) {
        book.pages.remove(at);
    }
    if !text.is_empty() {
        let bytes = match kind {
            Kind::Plain => text.replace('\n', "\r\n").encode_utf16().flat_map(u16::to_le_bytes).collect(),
            Kind::Rich => rtf(text).into_bytes(),
        };
        book.pages.insert(at, (page, bytes));
    }
    book.write(kind)
}

fn rtf(text: &str) -> String {
    let mut out = String::from("{\\rtf1\\ansi\\ansicpg1252\\uc1{\\fonttbl{\\f0 Arial;}}\\f0\\fs20 ");
    for c in text.chars() {
        match c {
            '\n' => out.push_str("\\par\r\n"),
            '\\' | '{' | '}' => out.extend(['\\', c]),
            ' '..='~' => out.push(c),
            _ => c.encode_utf16(&mut [0; 2]).iter().for_each(|u| out.push_str(&format!("\\u{}?", *u as i16))),
        }
    }
    out + "}"
}

/// Turns to another page.
pub(crate) fn turn(raw: &[u8], v: &[i32], by: i32) -> Option<Vec<u8>> {
    let mut b = raw.to_vec();
    b.get_mut(4..8)?.copy_from_slice(&(v[0] + by).clamp(1, PAGES).to_le_bytes());
    Some(b)
}

pub(crate) const fn turner(id: &'static str, x: f32, caption: &'static str, help: &'static str, act: fn(&[u8], &[i32]) -> Option<Vec<u8>>) -> Control {
    Control::Button { id, rect: os_ui::Rect::new(x, 26.0, 84.0, 26.0), caption, help, on: |_| false, act }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_written_and_read_in_both_layouts() {
        for kind in [Kind::Plain, Kind::Rich] {
            let text = format!("Verse {{1}}\nnaïve \\ Ω 🎵\n{}", "la ".repeat(200));
            let b = edit(kind, &blank(0), text.trim_end());
            assert_eq!(show(kind, &b), text.trim_end());
            // The next page is empty; writing it leaves the first alone.
            let two = turn(&b, &[1], 1).unwrap();
            assert_eq!(show(kind, &two), "");
            let two = edit(kind, &two, "Two");
            assert_eq!(show(kind, &two), "Two");
            assert_eq!(show(kind, &turn(&two, &[2], -1).unwrap()), text.trim_end());
            assert_eq!(edit(kind, &two, "").len(), b.len());
            assert_eq!(two.last(), Some(&1));
        }
    }

    #[test]
    fn a_state_that_cannot_be_read_is_left_alone() {
        let mut b = edit(Kind::Plain, &blank(0), "Some text");
        b.truncate(16);
        assert_eq!((show(Kind::Plain, &b), edit(Kind::Plain, &b, "x")), (String::new(), b.clone()));
        assert_eq!(edit(Kind::Rich, &[1, 2], "x"), [1, 2]);
    }
}
