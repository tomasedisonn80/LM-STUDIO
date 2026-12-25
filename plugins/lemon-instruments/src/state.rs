// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! What an instrument keeps: its settings, a line of text, and the state of the FL Studio plugin a project file holds
//! for it.
//!
//! The block is the settings as little-endian ints, the text (a length and UTF-8) and then the file's own bytes as they
//! came. For a plugin whose layout is public, the settings are read from those bytes and written back into them. For
//! the others the bytes stay as they are and the settings go after them, between [`MARK`]s.

use crate::Instrument;

/// The settings, the text and the file's own bytes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Block {
    pub values: Vec<i32>,
    pub text: String,
    pub original: Vec<u8>,
}

impl Block {
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut b: Vec<u8> = self.values.iter().flat_map(|v| v.to_le_bytes()).collect();
        b.extend((self.text.len() as u32).to_le_bytes());
        b.extend(self.text.as_bytes());
        b.extend(&self.original);
        b
    }

    /// Reads a block of `n` settings (one that breaks off gives what it has, the settings missing as `None`).
    pub fn read(b: &[u8], n: usize) -> Option<Block> {
        let values = (0..n).map(|k| int(b, 4 * k)).collect::<Option<Vec<_>>>()?;
        let len = int(b, 4 * n).unwrap_or(0).max(0) as usize;
        let rest = b.get(4 * n + 4..).unwrap_or_default();
        let len = len.min(rest.len());
        Some(Block { values, text: String::from_utf8_lossy(&rest[..len]).into_owned(), original: rest[len..].to_vec() })
    }
}

/// The text of a block of `n` settings, without copying the rest.
pub fn text(b: &[u8], n: usize) -> &str {
    let len = int(b, 4 * n).unwrap_or(0).max(0) as usize;
    b.get(4 * n + 4..).and_then(|r| r.get(..len)).and_then(|t| std::str::from_utf8(t).ok()).unwrap_or("")
}

/// The first line of a block's text: the path, for an instrument that keeps more after it.
pub fn first_line(b: &[u8], n: usize) -> &str {
    text(b, n).split('\n').next().unwrap_or("").trim()
}

/// The block with another first line of text.
pub fn with_first_line(b: &[u8], n: usize, line: &str) -> Vec<u8> {
    let Some(mut block) = Block::read(b, n) else { return b.to_vec() };
    let rest = block.text.find('\n').map_or("", |at| &block.text[at..]);
    block.text = format!("{}{rest}", line.trim().trim_matches('"'));
    block.to_bytes()
}

/// The file's own bytes in a block of `n` settings, without copying them.
pub fn original(b: &[u8], n: usize) -> &[u8] {
    let len = int(b, 4 * n).unwrap_or(0).max(0) as usize;
    b.get((4 * n + 4).saturating_add(len)..).unwrap_or_default()
}

/// The block with another text.
pub fn with_text(b: &[u8], n: usize, text: &str) -> Vec<u8> {
    match Block::read(b, n) {
        Some(mut block) => {
            block.text = text.trim().trim_matches('"').into();
            block.to_bytes()
        }
        None => b.to_vec(),
    }
}

/// A piece of a text of several: `""` its first line, another name the rest of the line that starts with it and a `=`.
pub fn piece<'a>(text: &'a str, name: &str) -> &'a str {
    if name.is_empty() {
        return text.split('\n').next().unwrap_or("");
    }
    text.split('\n').skip(1).find_map(|l| l.strip_prefix(name)?.strip_prefix('=')).unwrap_or("")
}

/// The text with another piece; an empty one is left out.
pub fn put_piece(text: &str, name: &str, to: &str) -> String {
    let to = to.replace(['\n', '\r'], " ");
    let to = to.trim().trim_matches('"');
    let mut out = String::from(if name.is_empty() { to } else { piece(text, "") });
    let mut add = |line: &str| {
        out.push('\n');
        out.push_str(line);
    };
    let own = |l: &str| !name.is_empty() && l.strip_prefix(name).is_some_and(|l| l.starts_with('='));
    text.split('\n').skip(1).filter(|l| !own(l)).for_each(&mut add);
    if !name.is_empty() && !to.is_empty() {
        add(&format!("{name}={to}"));
    }
    out
}

/// The block with another piece of its text.
pub fn with_piece(b: &[u8], n: usize, name: &str, to: &str) -> Vec<u8> {
    match Block::read(b, n) {
        Some(mut block) => {
            block.text = put_piece(&block.text, name, to);
            block.to_bytes()
        }
        None => b.to_vec(),
    }
}

/// Whether a line's value is the path of one file. A folder, and a file that names others beside it, can't be moved by
/// itself.
fn is_file_path(value: &str) -> bool {
    let b = value.as_bytes();
    let rooted = value.starts_with("./") || value.starts_with('/') || value.starts_with(r"\\") || (b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'/' | b'\\'));
    let ending = value.rsplit(['/', '\\']).next().and_then(|n| n.rsplit_once('.')).map(|(_, e)| e.to_ascii_lowercase());
    rooted && ending.is_some_and(|e| !matches!(e.as_str(), "sfz" | "dwp")) && !std::path::Path::new(value).is_dir()
}

/// The text with other paths where `map` gives one: on its first line, and after the `=` of the others. `None` when
/// nothing changes.
pub fn map_files(text: &str, map: &mut dyn FnMut(&str) -> Option<String>) -> Option<String> {
    let mut changed = false;
    let lines: Vec<String> = text
        .split('\n')
        .enumerate()
        .map(|(n, line)| {
            let from = if n == 0 { 0 } else { line.find('=').map_or(line.len(), |k| k + 1) };
            let (name, value) = line.split_at(from);
            match is_file_path(value.trim()).then(|| map(value.trim())).flatten() {
                Some(to) if to != value => {
                    changed = true;
                    format!("{name}{to}")
                }
                _ => line.into(),
            }
        })
        .collect();
    changed.then(|| lines.join("\n"))
}

/// Whether a file's state has settings of ours after its own bytes.
pub fn is_added_to(fl: &[u8]) -> bool {
    split(fl).1.is_some()
}

pub fn int(b: &[u8], at: usize) -> Option<i32> {
    b.get(at..at + 4).map(|s| i32::from_le_bytes(s.try_into().unwrap()))
}

pub fn put_int(b: &mut [u8], at: usize, v: i32) {
    if let Some(s) = b.get_mut(at..at + 4) {
        s.copy_from_slice(&v.to_le_bytes());
    }
}

pub fn double(b: &[u8], at: usize) -> Option<f64> {
    b.get(at..at + 8).map(|s| f64::from_le_bytes(s.try_into().unwrap())).filter(|x| x.is_finite())
}

/// Around the settings added after a state with no public layout.
pub const MARK: &[u8; 8] = b"LEMONSET";

/// `original` with the settings after it.
fn append(original: &[u8], values: &[i32], text: &str) -> Vec<u8> {
    let mut b = original.to_vec();
    let from = b.len();
    b.extend(MARK);
    b.extend((values.len() as u32).to_le_bytes());
    b.extend(values.iter().flat_map(|v| v.to_le_bytes()));
    b.extend((text.len() as u32).to_le_bytes());
    b.extend(text.as_bytes());
    let len = (b.len() - from) as u32;
    b.extend(len.to_le_bytes());
    b.extend(MARK);
    b
}

/// A state's own bytes, and the settings and text after them when there are any.
fn split(b: &[u8]) -> (&[u8], Option<(Vec<i32>, String)>) {
    let added = || {
        let end = b.strip_suffix(MARK)?;
        let len = int(end, end.len().checked_sub(4)?)? as usize;
        let from = end.len().checked_sub(4)?.checked_sub(len)?;
        let body = end[from..end.len() - 4].strip_prefix(MARK)?;
        let n = int(body, 0)? as usize;
        if n > 16384 {
            return None;
        }
        let values = (0..n).map(|k| int(body, 4 + 4 * k)).collect::<Option<Vec<_>>>()?;
        let at = 4 + 4 * n;
        let text = body.get(at + 4..at + 4 + int(body, at)? as usize)?;
        Some((from, values, String::from_utf8_lossy(text).into_owned()))
    };
    match added() {
        Some((from, values, text)) => (&b[..from], Some((values, text))),
        None => (b, None),
    }
}

/// The words a state holds: runs of four or more printable characters, one or two bytes each. A plugin with no public
/// layout still names its preset or its files this way.
pub fn words(b: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let printable = |c: u8| (0x20..0x7f).contains(&c);
    // A length before the text can look like its first letter.
    let mut add = |run: &str| {
        let run = if run.bytes().next().is_some_and(|c| usize::from(c) == run.len() - 1) { &run[1..] } else { run };
        if run.trim().len() >= 4 {
            out.push(run.trim().to_string());
        }
    };
    for step in [1usize, 2] {
        for shift in 0..step {
            let mut run = String::new();
            for at in (shift..b.len()).step_by(step) {
                if printable(b[at]) && (step == 1 || b.get(at + 1) == Some(&0)) {
                    run.push(b[at] as char);
                } else {
                    add(&run);
                    run.clear();
                }
            }
            add(&run);
        }
    }
    out
}

fn starts<I: Instrument>() -> Vec<i32> {
    I::defs().iter().map(|d| d.start).collect()
}

fn fitted<I: Instrument>(mut v: Vec<i32>) -> Vec<i32> {
    let defs = I::defs();
    v.truncate(defs.len());
    for d in &defs[v.len()..] {
        v.push(d.start);
    }
    v.iter().zip(defs).map(|(v, d)| (*v).clamp(d.range.0, d.range.1)).collect()
}

/// A new instance's block.
pub fn blank<I: Instrument>() -> Vec<u8> {
    Block { values: starts::<I>(), ..Default::default() }.to_bytes()
}

/// The block of now for one saved before the instrument's newest settings ([`Instrument::WAS`]). Where they would be,
/// such a block has its text and the file's bytes: too few of them, or numbers no setting has.
pub fn older<I: Instrument>(raw: &[u8]) -> Option<Vec<u8>> {
    let defs = I::defs();
    let first = *I::WAS.last()?;
    let fits = |k: usize| int(raw, 4 * k).is_some_and(|v| (defs[k].range.0..=defs[k].range.1).contains(&v));
    let whole = |n: &usize| {
        let len = int(raw, 4 * n).and_then(|l| usize::try_from(l).ok());
        len.is_some_and(|l| l <= raw.len().saturating_sub(4 * n + 4)) && (first..*n).all(fits)
    };
    if whole(&defs.len()) {
        return None;
    }
    let block = Block::read(raw, *I::WAS.iter().find(|n| whole(n))?)?;
    Some(Block { values: fitted::<I>(block.values), ..block }.to_bytes())
}

/// What a file's state sounds like: read where the layout is public, guessed from its words where it is not.
fn heard<I: Instrument>(own: &[u8]) -> (Vec<i32>, String) {
    let mut v = starts::<I>();
    let mut text = String::new();
    if I::LAYOUT_KNOWN {
        I::read(own, &mut v);
    } else {
        I::guess(&words(own), &mut v, &mut text);
    }
    (fitted::<I>(v), text)
}

/// The block for a file's state.
pub fn from_fl<I: Instrument>(fl: &[u8]) -> Vec<u8> {
    let (own, added) = split(fl);
    let (values, text) = match added {
        Some((v, text)) => (fitted::<I>(v), text),
        None => heard::<I>(own),
    };
    Block { values, text, original: own.to_vec() }.to_bytes()
}

/// The file's state for a block; `None` when the file's plugin has no public layout and the instrument did not come
/// from a file, so there is nothing to write its settings after.
pub fn to_fl<I: Instrument>(raw: &[u8]) -> Option<Vec<u8>> {
    let block = Block::read(raw, I::defs().len())?;
    let values = fitted::<I>(block.values);
    if I::LAYOUT_KNOWN {
        // Settings that still mean what the bytes say leave the bytes alone, values out of their range included.
        let (mut b, was) = if block.original.is_empty() {
            (I::fl_blank(), None)
        } else {
            let was = heard::<I>(&block.original).0;
            (block.original, Some(was))
        };
        for (k, &v) in values.iter().enumerate() {
            if was.as_ref().is_none_or(|w| w[k] != v) {
                I::write(&mut b, k, v);
            }
        }
        return Some(b);
    }
    if block.original.is_empty() {
        return None;
    }
    let was = heard::<I>(&block.original);
    Some(if was == (values.clone(), block.text.clone()) {
        block.original
    } else {
        append(&block.original, &values, &block.text)
    })
}
