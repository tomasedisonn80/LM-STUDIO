// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! `launchMapPages`: pages of a pad controller, each a text file that says what every pad plays.
//!
//! The files are as FL Studio's manual and forum describe them: `Page1.scr`, `Page2.scr` and so on in a folder with the
//! device's name, each line `pad, channel, number, value, off colour, on colour`. Channel -1 is a transport command,
//! 0 to 15 play notes, 16 to 31 set controllers and 32 to 47 change them. A `'` starts a comment.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use super::{Answer, App, Args, Device, NOTHING, device, is, out_of_range, transport, unknown};
use crate::midi_in::{self, Ev};

const MOST_PAGES: usize = 100;
/// No page has more pads, nor a longer file.
const MOST_PADS: i64 = 1024;
const MOST_BYTES: u64 = 256 * 1024;

/// Of a pad that does nothing.
const NO_CHANNEL: i64 = -2;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Item {
    channel: i64,
    number: i64,
    value: i64,
    off: i64,
    on: i64,
}

#[derive(Default)]
struct Page {
    file: Option<PathBuf>,
    items: BTreeMap<i64, Item>,
}

/// A pad held down: the hardware's key it came from, and what it plays.
struct Held {
    page: usize,
    pad: i64,
    key: u8,
    item: Item,
}

/// The pages of one device.
#[derive(Default)]
pub(in super::super) struct Maps {
    pads: i64,
    pages: Vec<Page>,
    held: Vec<Held>,
    /// Where the controllers are that relative pads move, by channel and number.
    controllers: HashMap<(i64, i64), i64>,
}

#[cfg(test)]
impl Maps {
    pub(in super::super) fn controller(&self, channel: i64, number: i64) -> Option<i64> {
        self.controllers.get(&(channel, number)).copied()
    }
}

fn read(text: &str) -> BTreeMap<i64, Item> {
    let line = |l: &str| {
        let l = l.split('\'').next()?;
        let mut n = l.split(',').map(|n| n.trim().parse::<i64>().ok());
        let pad = n.next()??;
        let item = Item { channel: n.next()??, number: n.next()??, value: n.next()??, off: n.next().flatten().unwrap_or(0), on: n.next().flatten().unwrap_or(0) };
        ((0..MOST_PADS).contains(&pad) && (-1..48).contains(&item.channel)).then_some((pad, item))
    };
    text.lines().filter_map(line).collect()
}

fn read_file(path: &Path) -> BTreeMap<i64, Item> {
    let small = std::fs::metadata(path).is_ok_and(|m| m.len() <= MOST_BYTES);
    let bytes = if small { std::fs::read(path).unwrap_or_default() } else { Vec::new() };
    read(&String::from_utf8_lossy(&bytes))
}

/// The page files of the device named `name`, in the order of their numbers.
fn files(folder: &Path, name: &str) -> Vec<PathBuf> {
    // The name is one folder's, never a way out of it.
    if name.trim().is_empty() || name.contains(['/', '\\', ':']) || name.trim_matches('.').is_empty() {
        return Vec::new();
    }
    let found = std::fs::read_dir(folder.join(name)).into_iter().flatten().filter_map(Result::ok).filter_map(|e| {
        let file = e.file_name().to_str()?.to_ascii_lowercase();
        let n = file.strip_prefix("page")?.strip_suffix(".scr")?.parse::<u32>().ok()?;
        Some((n, e.path()))
    });
    found.collect::<BTreeMap<_, _>>().into_values().take(MOST_PAGES).collect()
}

fn pads(a: Args<'_>, width: usize) -> Result<i64, String> {
    let n = a.int(width)?.checked_mul(a.int(width + 1)?);
    n.filter(|n| (0..=MOST_PADS).contains(n)).ok_or_else(|| "Not a size for a page".into())
}

pub(super) fn call(app: &mut App, d: &mut Device, f: &str, a: Args<'_>) -> Answer {
    match f {
        "init" => {
            let folder = super::super::library::folder();
            let name = a.str(0)?;
            let pads = pads(a, 1)?;
            let pages = folder.map(|f| files(&f, name)).unwrap_or_default();
            let pages = pages.into_iter().map(|p| Page { items: read_file(&p), file: Some(p) }).collect();
            let held = std::mem::take(&mut d.maps.held);
            d.maps = Maps { pads, pages, ..Default::default() };
            held.into_iter().for_each(|h| let_go(app, d, h));
            return NOTHING;
        }
        "createOverlayMap" => {
            let (off, on, pads) = (a.int(0)?, a.int(1)?, pads(a, 2)?);
            if d.maps.pages.len() >= MOST_PAGES {
                return Err("There are too many pages".into());
            }
            let items = (0..pads).map(|k| (k, Item { channel: NO_CHANNEL, number: k, value: 100, off, on })).collect();
            d.maps.pages.push(Page { file: None, items });
            return NOTHING;
        }
        "length" => return is(d.maps.pages.len()),
        "checkMapForHiddenItem" => {
            // Pads held while their page changed under them.
            let pages = &d.maps.pages;
            let (kept, hidden) = std::mem::take(&mut d.maps.held).into_iter().partition(|h| pages.get(h.page).is_some_and(|p| p.items.get(&h.pad) == Some(&h.item)));
            d.maps.held = kept;
            let hidden: Vec<Held> = hidden;
            hidden.into_iter().for_each(|h| let_go(app, d, h));
            return NOTHING;
        }
        _ => {}
    }
    // The others are about one page; those with an event have it first.
    let first = usize::from(matches!(f, "processMapItem" | "releaseMapItem"));
    let page = usize::try_from(a.int(first)?).unwrap_or(usize::MAX);
    let count = d.maps.pads;
    // Without pages there is nothing to get or play, and no error either.
    let Some(p) = d.maps.pages.get_mut(page) else {
        return match f {
            "getMapItemColor" | "getMapCount" | "getMapItemAftertouch" => is(0),
            "getMapItemChannel" | "setMapItemTarget" => is(-1),
            "updateMap" | "processMapItem" | "releaseMapItem" => NOTHING,
            _ => unknown(),
        };
    };
    let pad = |i: usize| a.int(i);
    match f {
        "updateMap" => {
            if let Some(file) = &p.file {
                p.items = read_file(file);
            }
            NOTHING
        }
        "getMapCount" => is(if p.file.is_some() { count } else { p.items.len() as i64 }),
        "getMapItemColor" => {
            let pad = pad(1)?;
            let held = d.maps.held.iter().any(|h| h.page == page && h.pad == pad);
            is(p.items.get(&pad).map_or(0, |i| if held { i.on } else { i.off }))
        }
        "getMapItemChannel" => is(p.items.get(&pad(1)?).map_or(NO_CHANNEL, |i| i.channel).max(-1)),
        // The channel whose notes the pressure of a held pad is for: none has a pressure of its own.
        "getMapItemAftertouch" => is(0),
        "setMapItemTarget" => {
            let target = a.int(2)?;
            if !(-1..48).contains(&target) {
                return Err(out_of_range());
            }
            let Some(item) = p.items.get_mut(&pad(1)?) else { return is(-1) };
            is(std::mem::replace(&mut item.channel, target).max(-1))
        }
        "processMapItem" => {
            let key = device::event(a.get(0)?)?[1];
            let (pad, velocity) = (pad(2)?, a.int(3)?);
            if let Some(&item) = p.items.get(&pad) {
                // The same pad again: its last press is over.
                release(app, d, |h| h.key == key);
                press(app, d, item, velocity)?;
                d.maps.held.push(Held { page, pad, key, item });
            }
            NOTHING
        }
        "releaseMapItem" => {
            let key = device::event(a.get(0)?)?[1];
            release(app, d, |h| h.page == page && h.key == key);
            NOTHING
        }
        _ => unknown(),
    }
}

fn release(app: &mut App, d: &mut Device, which: impl Fn(&Held) -> bool) {
    let (over, kept) = std::mem::take(&mut d.maps.held).into_iter().partition(which);
    d.maps.held = kept;
    let over: Vec<Held> = over;
    over.into_iter().for_each(|h| let_go(app, d, h));
}

/// As if the device had sent it without a script.
fn play(app: &mut App, d: &Device, bytes: [u8; 3]) {
    if let Some(msg) = midi_in::parse(&bytes) {
        app.midi_ordinary(vec![Ev { dev: Arc::from(d.input.as_str()), msg, at: Instant::now() }]);
    }
}

fn press(app: &mut App, d: &mut Device, i: Item, velocity: i64) -> Result<(), String> {
    let number = i.number.clamp(0, 127) as u8;
    match i.channel {
        -1 => {
            transport::command(app, i.number, if i.value == 0 { 1 } else { i.value })?;
        }
        // As hard as the pad was hit, or as the page says when the script does not know.
        0..16 => {
            let velocity = if velocity > 0 { velocity } else { i.value };
            play(app, d, [0x90 | i.channel as u8, number, velocity.clamp(1, 127) as u8]);
        }
        16..48 => {
            let channel = i.channel % 16;
            let at = d.maps.controllers.entry((channel, i.number)).or_insert(0);
            *at = if i.channel < 32 { i.value } else { *at + i.value }.clamp(0, 127);
            let v = *at as u8;
            play(app, d, [0xb0 | channel as u8, number, v]);
        }
        _ => {}
    }
    Ok(())
}

/// The end of a press: a note stops, and so does a command that lasts while it is held.
fn let_go(app: &mut App, d: &Device, h: Held) {
    match h.item.channel {
        -1 => _ = transport::command(app, h.item.number, 0),
        c @ 0..16 => play(app, d, [0x80 | c as u8, h.item.number.clamp(0, 127) as u8, 0]),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_read_line_by_line() {
        let page = read("' My page\r\n0,0,60,100,1,3\r\n 1, -1, 10, 0, 48, 16 ' play\r\n2,16,0,32\r\n3,32,1,-32,17,51\r\n4,99,1,1,1,1\r\nx,1\r\n\r\n-1,0,0,0,0,0");
        assert_eq!(page.keys().copied().collect::<Vec<_>>(), [0, 1, 2, 3]);
        assert_eq!(page[&1], Item { channel: -1, number: 10, value: 0, off: 48, on: 16 });
        assert_eq!((page[&2].off, page[&3].value), (0, -32));
    }

    #[test]
    fn pages_are_in_the_order_of_their_numbers_and_only_of_the_device() {
        let dir = std::env::temp_dir().join(format!("lemon-pages-{}", std::process::id()));
        let own = dir.join("Pads");
        std::fs::create_dir_all(&own).unwrap();
        for name in ["Page10.scr", "page2.scr", "Page1.scr", "notes.txt", "Pagex.scr"] {
            std::fs::write(own.join(name), "0,0,60,100,1,3").unwrap();
        }
        let names: Vec<_> = files(&dir, "Pads").iter().map(|p| p.file_name().unwrap().to_str().unwrap().to_string()).collect();
        assert_eq!(names, ["Page1.scr", "page2.scr", "Page10.scr"]);
        for name in ["", "..", "Pads/../Pads", "C:Pads", "None"] {
            assert!(files(&dir, name).is_empty(), "{name}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
