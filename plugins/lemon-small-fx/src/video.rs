// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The pictures of an MP4 or QuickTime file: where each is in the file and when it shows (ISO/IEC 14496-12 and -15),
//! and H.264 decoding to the one a moment needs.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;

use rusty_h264_common::YuvFrame;
use rusty_h264_decoder::Decoder;

/// The largest index read, and the largest coded picture: more is a broken file.
const LARGEST_INDEX: u64 = 256 << 20;
const LARGEST_PICTURE: u32 = 64 << 20;
/// The most pictures a file may have: a day at 120 a second.
const MOST_PICTURES: usize = 10_400_000;

/// A coded picture, in the order they are decoded.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Coded {
    offset: u64,
    size: u32,
    /// When it shows, in seconds.
    at: f64,
    /// Decoding can start here.
    key: bool,
}

/// A file's pictures.
pub(crate) struct Movie {
    pictures: Vec<Coded>,
    /// The places in `pictures` in the order they show.
    shown: Vec<u32>,
    /// The parameter sets as an Annex B stream.
    head: Vec<u8>,
    /// Bytes of the length before each unit.
    length: usize,
    /// How far the picture is turned, in quarters clockwise.
    pub turned: u8,
    /// Its colors are BT.709's, else BT.601's.
    pub hd: bool,
    pub seconds: f64,
    /// Pictures a second.
    pub fps: f64,
}

fn u16_at(b: &[u8], at: usize) -> Option<usize> {
    Some(usize::from(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?)))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn u64_at(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

/// The boxes in `b`, a broken one ending them.
fn boxes(mut b: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    std::iter::from_fn(move || {
        let id = b.get(4..8)?.try_into().ok()?;
        let (from, size) = match u32_at(b, 0)? {
            0 => (8, b.len()),
            1 => (16, usize::try_from(u64_at(b, 8)?).ok()?),
            n => (8, n as usize),
        };
        let inner = b.get(from..size)?;
        b = &b[size..];
        Some((id, inner))
    })
}

fn inside<'a>(b: &'a [u8], path: &[&[u8; 4]]) -> Option<&'a [u8]> {
    path.iter().try_fold(b, |b, want| boxes(b).find(|(id, _)| id == *want).map(|(_, inner)| inner))
}

/// The entries of a table of `N` 32-bit columns: a count after the version, then the rows.
fn rows<const N: usize>(b: Option<&[u8]>) -> impl Iterator<Item = [u32; N]> + '_ {
    let b = b.unwrap_or_default();
    let count = u32_at(b, 4).unwrap_or(0) as usize;
    b.get(8..).unwrap_or_default().chunks_exact(4 * N).take(count).map(|r| std::array::from_fn(|k| u32_at(r, 4 * k).unwrap_or(0)))
}

/// The scale and length of a `mvhd` or `mdhd`.
fn times(b: &[u8]) -> Option<(f64, f64)> {
    let (scale, length) = if b.first() == Some(&1) { (u32_at(b, 20)?, u64_at(b, 24)? as f64) } else { (u32_at(b, 12)?, f64::from(u32_at(b, 16)?)) };
    (scale > 0).then(|| (f64::from(scale), length))
}

/// The file's `moov` box, the rest left where it is.
fn index(f: &mut File) -> Result<Vec<u8>, String> {
    let end = f.metadata().map_err(|e| e.to_string())?.len();
    let mut at = 0;
    while at + 8 <= end {
        let mut head = [0; 16];
        f.seek(SeekFrom::Start(at)).map_err(|e| e.to_string())?;
        let got = if at + 16 <= end { 16 } else { 8 };
        f.read_exact(&mut head[..got]).map_err(|e| e.to_string())?;
        let (from, size) = match u32_at(&head, 0).unwrap_or(0) {
            0 => (8, end - at),
            1 => (16, u64_at(&head, 8).unwrap_or(0)),
            n => (8, u64::from(n)),
        };
        if size < from || size > end - at {
            break;
        }
        if &head[4..8] == b"moov" {
            if size > LARGEST_INDEX {
                break;
            }
            let mut b = vec![0; (size - from) as usize];
            f.seek(SeekFrom::Start(at + from)).and_then(|_| f.read_exact(&mut b)).map_err(|e| e.to_string())?;
            return Ok(b);
        }
        at += size;
    }
    Err("This is not an MP4 or QuickTime video".into())
}

/// The parameter sets of an `avcC` box as an Annex B stream, and the bytes of the length before each unit.
fn parameters(b: &[u8]) -> Option<(Vec<u8>, usize)> {
    let length = usize::from(b.get(4)? & 3) + 1;
    let (mut head, mut at) = (Vec::new(), 5);
    for mask in [31, 255] {
        let count = b.get(at)? & mask;
        at += 1;
        for _ in 0..count {
            let n = u16_at(b, at)?;
            head.extend([0, 0, 0, 1]);
            head.extend(b.get(at + 2..at + 2 + n)?);
            at += 2 + n;
        }
    }
    Some((head, length))
}

/// The start of a track's first edit, in the track's time: B pictures and encoders put pictures after 0.
fn first_edit(trak: &[u8], movie: f64, media: f64) -> f64 {
    let Some(b) = inside(trak, &[b"edts", b"elst"]) else { return 0.0 };
    let (mut wait, mut at) = (0.0, 8);
    for _ in 0..u32_at(b, 4).unwrap_or(0) {
        let v1 = b[0] == 1;
        let (length, start) = if v1 { (u64_at(b, at), u64_at(b, at + 8).map(|v| v as i64)) } else { (u32_at(b, at).map(u64::from), u32_at(b, at + 4).map(|v| i64::from(v as i32))) };
        let (Some(length), Some(start)) = (length, start) else { break };
        // An empty edit holds the track back.
        if start >= 0 {
            return start as f64 / media - wait;
        }
        wait += length as f64 / movie;
        at += if v1 { 20 } else { 12 };
    }
    -wait
}

impl Movie {
    pub fn open(path: &Path) -> Result<Movie, String> {
        Movie::read(&mut File::open(path).map_err(|e| e.to_string())?)
    }

    fn read(f: &mut File) -> Result<Movie, String> {
        let moov = index(f)?;
        let trak = boxes(&moov)
            .filter(|(id, _)| id == b"trak")
            .map(|(_, b)| b)
            .find(|b| inside(b, &[b"mdia", b"hdlr"]).and_then(|h| h.get(8..12)) == Some(b"vide"))
            .ok_or("There is no picture in this file")?;
        let entries = inside(trak, &[b"mdia", b"minf", b"stbl", b"stsd"]).and_then(|b| b.get(8..)).unwrap_or_default();
        let (kind, entry) = boxes(entries).next().ok_or("This video is broken")?;
        if &kind != b"avc1" && &kind != b"avc3" {
            return Err(format!("This video is {}; only H.264 plays here", String::from_utf8_lossy(&kind).trim()));
        }
        Movie::track(&moov, trak, entry).ok_or_else(|| "This video is broken, or streamed in pieces".into())
    }

    fn track(moov: &[u8], trak: &[u8], entry: &[u8]) -> Option<Movie> {
        let (head, length) = parameters(inside(entry.get(78..)?, &[b"avcC"])?)?;
        let (movie, _) = times(inside(moov, &[b"mvhd"])?)?;
        let (media, long) = times(inside(trak, &[b"mdia", b"mdhd"])?)?;
        let table = inside(trak, &[b"mdia", b"minf", b"stbl"])?;
        let part = |id: &[u8; 4]| inside(table, &[id]);
        // The sizes: one for all, or one each.
        let stsz = part(b"stsz")?;
        let (all, count) = (u32_at(stsz, 4)?, u32_at(stsz, 8)? as usize);
        if count == 0 || count > MOST_PICTURES || (all == 0 && stsz.len() < 12 + 4 * count) {
            return None;
        }
        let from = first_edit(trak, movie, media);
        let mut pictures = Vec::with_capacity(count);
        // The chunks, and how many pictures are in each from a chunk on.
        let chunks: Vec<u64> = match part(b"stco") {
            Some(b) => rows::<1>(Some(b)).map(|[o]| o.into()).collect(),
            None => rows::<2>(part(b"co64")).map(|[a, b]| u64::from(a) << 32 | u64::from(b)).collect(),
        };
        let runs: Vec<[u32; 3]> = rows(part(b"stsc")).collect();
        let mut run = 0;
        for (i, chunk) in chunks.iter().enumerate() {
            while runs.get(run + 1).is_some_and(|r| r[0] as usize <= i + 1) {
                run += 1;
            }
            let mut offset = *chunk;
            for _ in 0..runs.get(run)?[1] {
                if pictures.len() == count {
                    break;
                }
                let size = if all > 0 { all } else { u32_at(stsz, 12 + 4 * pictures.len())? };
                pictures.push(Coded { offset, size, at: 0.0, key: false });
                offset = offset.checked_add(size.into())?;
            }
        }
        // When each is decoded, then how much later it shows.
        let mut at = 0u64;
        let mut i = 0;
        for [n, step] in rows::<2>(part(b"stts")) {
            for _ in 0..n {
                let Some(p) = pictures.get_mut(i) else { break };
                p.at = at as f64 / media - from;
                at += u64::from(step);
                i += 1;
            }
        }
        i = 0;
        for [n, later] in rows::<2>(part(b"ctts")) {
            for _ in 0..n {
                let Some(p) = pictures.get_mut(i) else { break };
                p.at += f64::from(later as i32) / media;
                i += 1;
            }
        }
        match part(b"stss") {
            Some(b) => rows::<1>(Some(b)).for_each(|[n]| {
                if let Some(p) = (n as usize).checked_sub(1).and_then(|n| pictures.get_mut(n)) {
                    p.key = true;
                }
            }),
            None => pictures.iter_mut().for_each(|p| p.key = true),
        }
        pictures.first_mut()?.key = true;
        let mut shown: Vec<u32> = (0..pictures.len() as u32).collect();
        shown.sort_by(|a, b| pictures[*a as usize].at.total_cmp(&pictures[*b as usize].at));
        // The matrix is after the times and the layer.
        let tkhd = inside(trak, &[b"tkhd"])?;
        let m = if tkhd.first() == Some(&1) { 52 } else { 40 };
        let turned = match (u32_at(tkhd, m)? as i32, u32_at(tkhd, m + 4)? as i32) {
            (0, 1..) => 1,
            (..=-1, 0) => 2,
            (0, ..=-1) => 3,
            _ => 0,
        };
        // As the file says, else HD ones are taken for BT.709.
        let hd = match inside(entry.get(78..)?, &[b"colr"]).filter(|b| matches!(b.get(..4), Some(b"nclx" | b"nclc"))).and_then(|b| u16_at(b, 8)) {
            Some(1) => true,
            Some(5 | 6) => false,
            _ => u16_at(entry, 26)? >= 720,
        };
        let long = if long > 0.0 { long } else { at as f64 } / media;
        let fps = if at > 0 { pictures.len() as f64 * media / at as f64 } else { 25.0 };
        Some(Movie { pictures, shown, head, length, turned, hd, seconds: long, fps })
    }

    /// The place of the picture that shows at a time; none before the first.
    fn at(&self, seconds: f64) -> Option<usize> {
        // A little early counts, as times are rounded.
        let n = self.shown.partition_point(|&i| self.pictures[i as usize].at <= seconds + 1e-4);
        Some(self.shown[n.checked_sub(1)?] as usize)
    }

    /// Coded picture `i` as an Annex B stream.
    fn coded(&self, f: &mut File, i: usize) -> Option<Vec<u8>> {
        let p = &self.pictures[i];
        if p.size > LARGEST_PICTURE {
            return None;
        }
        let mut b = vec![0; p.size as usize];
        f.seek(SeekFrom::Start(p.offset)).ok()?;
        f.read_exact(&mut b).ok()?;
        let mut out = if p.key { self.head.clone() } else { Vec::with_capacity(b.len() + 16) };
        let mut b = &b[..];
        while b.len() > self.length {
            let n = b[..self.length].iter().fold(0usize, |n, &x| n << 8 | usize::from(x));
            let Some(unit) = b.get(self.length..self.length + n) else { break };
            out.extend([0, 0, 0, 1]);
            out.extend(unit);
            b = &b[self.length + n..];
        }
        Some(out)
    }
}

/// Pictures kept after decoding: more than any stream puts out of order.
const KEPT: usize = 18;

/// Decodes a file's pictures as they are asked for.
pub(crate) struct Reel {
    file: File,
    pub movie: Movie,
    decoder: Decoder,
    /// The next picture to decode, and those decoded that have not come out.
    next: usize,
    inside: VecDeque<usize>,
    kept: VecDeque<(usize, Arc<YuvFrame>)>,
}

impl Reel {
    pub fn open(path: &Path) -> Result<Reel, String> {
        let mut file = File::open(path).map_err(|e| e.to_string())?;
        let movie = Movie::read(&mut file)?;
        Ok(Reel { file, movie, decoder: Decoder::new(), next: 0, inside: VecDeque::new(), kept: VecDeque::new() })
    }

    /// The picture at a time and its place; none before the first or where the stream is broken.
    pub fn at(&mut self, seconds: f64) -> Option<(usize, Arc<YuvFrame>)> {
        let want = self.movie.at(seconds)?;
        let kept = |r: &Reel| r.kept.iter().find(|k| k.0 == want).cloned();
        if let Some(k) = kept(self) {
            return Some(k);
        }
        // From the last key picture before it, unless decoding is already past that one.
        let key = (0..=want).rev().find(|&i| self.movie.pictures[i].key).unwrap_or(0);
        if self.next <= key || self.next > want {
            self.decoder = Decoder::new();
            self.next = key;
            self.inside.clear();
            self.kept.clear();
        }
        // An interlaced picture comes out one later.
        while self.next <= (want + 1).min(self.movie.pictures.len() - 1) {
            let i = self.next;
            self.next += 1;
            self.inside.push_back(i);
            let out = self.movie.coded(&mut self.file, i).map(|b| self.decoder.decode(&b));
            match out {
                Some(Ok(Some(frame))) => {
                    let of = self.inside.pop_front().unwrap_or(i);
                    self.kept.push_back((of, Arc::new(frame)));
                    if self.kept.len() > KEPT {
                        self.kept.pop_front();
                    }
                    if of == want {
                        break;
                    }
                }
                Some(Ok(None)) => {}
                // A broken picture is passed over.
                _ => {
                    self.inside.pop_back();
                }
            }
        }
        kept(self).or_else(|| self.kept.back().cloned())
    }
}

/// A picture as `0x00RRGGBB`, turned, and made smaller when it is far wider than `most`.
pub(crate) fn rgb(f: &YuvFrame, hd: bool, turned: u8, most: usize) -> (usize, usize, Vec<u32>) {
    let step = f.width.max(f.height).div_ceil(most.max(1)).max(1);
    let (w, h) = (f.width / step, f.height / step);
    // Both of limited range, in 1/1024.
    let [rv, gu, gv, bu] = if hd { [1836, 218, 546, 2163] } else { [1634, 401, 832, 2066] };
    let pixel = |x: usize, y: usize| {
        let (x, y) = (x * step, y * step);
        let c = (y / 2) * (f.width / 2) + x / 2;
        let l = 1192 * (i32::from(f.y[y * f.width + x]) - 16) + 512;
        let at = |p: &[u8]| i32::from(p.get(c).copied().unwrap_or(128)) - 128;
        let (u, v) = (at(&f.u), at(&f.v));
        let b = |v: i32| (v >> 10).clamp(0, 255) as u32;
        b(l + rv * v) << 16 | b(l - gu * u - gv * v) << 8 | b(l + bu * u)
    };
    let (ow, oh) = if turned % 2 == 1 { (h, w) } else { (w, h) };
    let mut out = Vec::with_capacity(w * h);
    for y in 0..oh {
        out.extend((0..ow).map(|x| match turned {
            1 => pixel(y, h - 1 - x),
            2 => pixel(w - 1 - x, h - 1 - y),
            3 => pixel(w - 1 - y, x),
            _ => pixel(x, y),
        }));
    }
    (ow, oh, out)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// 50 pictures at 25 a second with B pictures and a key picture every 20; picture `k` has the luma `30 + 4k`.
    pub(crate) const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/video.mp4");

    fn number(f: &YuvFrame) -> i32 {
        ((f32::from(f.y[f.width * 20 + 20]) - 30.0) / 4.0).round() as i32
    }

    #[test]
    fn the_index_is_read() {
        let m = Movie::open(Path::new(FILE)).unwrap();
        assert_eq!((m.pictures.len(), m.turned), (50, 0));
        assert!((m.seconds - 2.0).abs() < 0.05 && (m.fps - 25.0).abs() < 0.01, "{} {}", m.seconds, m.fps);
        assert_eq!(m.pictures.iter().filter(|p| p.key).count(), 3);
        assert_eq!(m.at(-0.1), None);
        assert_eq!(m.at(0.0), Some(0));
        assert!(m.pictures[m.at(0.5).unwrap()].at < 0.5);
    }

    #[test]
    fn a_moment_gives_its_picture_in_any_order() {
        let mut r = Reel::open(Path::new(FILE)).unwrap();
        for k in (0..50).chain([3, 47, 12, 11, 10, 25, 26, 49, 0, 19, 20, 21]) {
            let (_, f) = r.at((f64::from(k) + 0.5) / 25.0).unwrap();
            assert_eq!((f.width, f.height, number(&f)), (96, 64, k));
        }
        // After the end the last one stays.
        assert_eq!(number(&r.at(60.0).unwrap().1), 49);
    }

    #[test]
    fn colors_and_turns() {
        let mut f = YuvFrame::black(4, 2);
        f.y = vec![235, 16, 16, 16, 16, 16, 16, 81];
        (f.u, f.v) = (vec![128, 90], vec![128, 240]);
        let (w, h, px) = rgb(&f, false, 0, 100);
        assert_eq!((w, h, px[0], px[1]), (4, 2, 0xffffff, 0));
        let red = px[7];
        assert!(red >> 16 > 250 && red & 0xffff < 0x0600, "{red:06x}");
        let (w, h, px) = rgb(&f, false, 1, 100);
        assert_eq!((w, h, px[1], px[6]), (2, 4, 0xffffff, red));
        assert_eq!(rgb(&f, false, 2, 100).2[7], 0xffffff);
        assert_eq!(rgb(&f, false, 3, 100).2[6], 0xffffff);
        assert_eq!(rgb(&f, false, 0, 2).0, 2);
    }

    #[test]
    fn broken_files_give_an_error() {
        let whole = std::fs::read(FILE).unwrap();
        let dir = std::env::temp_dir().join(format!("lemon-video-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("broken.mp4");
        let start = whole.windows(4).position(|w| w == b"moov").unwrap();
        for k in 0..400 {
            let mut b = whole.clone();
            // Another byte of the index each time.
            let at = start + k * (whole.len() - start) / 400;
            b[at] ^= 0xff;
            if k % 10 == 0 {
                b.truncate(at);
            }
            std::fs::write(&path, &b).unwrap();
            if let Ok(mut r) = Reel::open(&path) {
                r.at(0.0);
                r.at(1.9);
            }
        }
        std::fs::write(&path, b"").unwrap();
        assert!(Reel::open(&path).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
