// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! What the sounds on this computer are: loop or one-shot, which instrument, how fast, in which key, and what they
//! sound like. The browser's Find sounds... and Find similar sounds work on it. FL Studio's Sounds tab does this for
//! its own online catalogue (manual: Browser, Sounds tab); here it does it for the user's files.
//!
//! Tempo and key come from the file's own tags and its name, as makers of loops write them. The likeness of two sounds
//! is our own measure: loudness in twelve bands, attack, length, noisiness, and where a loop's hits fall.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

use rustfft::{num_complex::Complex32, FftPlanner};

/// A larger file is not opened: it is a recording, not a sound to pick.
const LARGEST: u64 = 60_000_000;
/// The most files one search reads.
pub const MOST: usize = 20_000;
/// How much of a sound is listened to, in seconds.
const HEARD: f32 = 10.0;
const BANDS: usize = 12;
const SLOTS: usize = 32;
const FRAME: usize = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Instrument {
    Kick,
    Snare,
    ClosedHat,
    OpenHat,
    Cymbal,
    Tom,
    Bass,
    Keys,
    Synth,
    Guitar,
    Vocal,
    Drums,
    Effect,
    Other,
}

impl Instrument {
    pub const ALL: [(Instrument, &'static str); 14] = [
        (Instrument::Kick, "Kick"),
        (Instrument::Snare, "Snare and clap"),
        (Instrument::ClosedHat, "Closed hat"),
        (Instrument::OpenHat, "Open hat and shaker"),
        (Instrument::Cymbal, "Ride and cymbal"),
        (Instrument::Tom, "Tom and percussion"),
        (Instrument::Bass, "Bass"),
        (Instrument::Keys, "Keys"),
        (Instrument::Synth, "Synth"),
        (Instrument::Guitar, "Guitar and strings"),
        (Instrument::Vocal, "Vocal"),
        (Instrument::Drums, "Drum loop"),
        (Instrument::Effect, "Effect"),
        (Instrument::Other, "Other"),
    ];

    /// From a file's name, or else its folder's. The first that fits wins.
    pub fn of(path: &Path) -> Instrument {
        use Instrument::*;
        const WORDS: &[(Instrument, &[&str])] = &[
            (OpenHat, &["open hat", "openhat", "open hh", "ohh", "shaker", "cabasa", "maraca", "tambourine"]),
            (ClosedHat, &["hat", "hats", "hihat", "hh", "chh"]),
            (Kick, &["kick", "kicks", "bd", "bassdrum", "bass drum"]),
            (Snare, &["snare", "snares", "clap", "claps", "snap", "rim", "rimshot", "sd"]),
            (Cymbal, &["ride", "crash", "cymbal", "cymbals", "splash", "china"]),
            (Tom, &["tom", "toms", "perc", "percussion", "conga", "congas", "bongo", "bongos", "djembe", "clave", "cowbell", "agogo", "block", "triangle", "taiko"]),
            (Bass, &["bass", "808", "808s", "sub", "reese"]),
            (Keys, &["keys", "piano", "rhodes", "organ", "epiano"]),
            (Guitar, &["guitar", "gtr", "strings", "violin", "cello"]),
            (Vocal, &["vocal", "vocals", "vox", "voice", "acapella"]),
            (Synth, &["synth", "lead", "pad", "pluck", "arp", "chord", "chords", "melody", "melodic", "stab"]),
            (Drums, &["drum", "drums", "beat", "break", "breakbeat", "top", "tops", "groove"]),
            (Effect, &["fx", "effect", "effects", "riser", "impact", "downlifter", "sweep", "zap", "laser", "noise"]),
        ];
        // "Drum and bass" is a style of drums, not a bass.
        let part = |p: Option<&std::ffi::OsStr>| p.map(|n| format!(" {} ", words(&n.to_string_lossy()).join(" ")).replace(" drum and bass ", " drums ")).unwrap_or_default();
        [part(path.file_stem()), part(path.parent().and_then(Path::file_name))]
            .iter()
            .find_map(|text| WORDS.iter().find(|(_, list)| list.iter().any(|w| text.contains(&format!(" {w} ")))).map(|(i, _)| *i))
            .unwrap_or(Other)
    }
}

/// `text` in lower case, cut where letters and digits of a name end.
fn words(text: &str) -> Vec<String> {
    text.to_lowercase().split(|c: char| !c.is_alphanumeric() && c != '#').filter(|w| !w.is_empty()).map(str::to_string).collect()
}

/// A key: the root as 0 (C) to 11, and minor or not where it is known.
pub type Key = (u8, Option<bool>);

/// The key a file's name ends in or holds, as in "Pad 124 F#m" or "Bass_Cmin".
pub fn key_in(name: &str) -> Option<Key> {
    let parts: Vec<&str> = name.split([' ', '_', '-', '(', ')', '[', ']', '.']).filter(|p| !p.is_empty()).collect();
    let mut found = None;
    for (i, p) in parts.iter().enumerate() {
        let mut c = p.chars();
        let root = match c.next() {
            Some('C') => 0i32,
            Some('D') => 2,
            Some('E') => 4,
            Some('F') => 5,
            Some('G') => 7,
            Some('A') => 9,
            Some('B') => 11,
            _ => continue,
        };
        let rest = c.as_str();
        let (shift, rest) = match rest.chars().next() {
            Some('#' | '♯') => (1, &rest[rest.chars().next().map_or(0, char::len_utf8)..]),
            Some('b' | '♭') => (-1, &rest[rest.chars().next().map_or(0, char::len_utf8)..]),
            _ => (0, rest),
        };
        let next = parts.get(i + 1).map(|n| n.to_lowercase());
        let mode = match rest {
            "m" | "min" | "minor" => Some(true),
            "maj" | "major" | "M" => Some(false),
            "" => match next.as_deref() {
                Some("min" | "minor") => Some(true),
                Some("maj" | "major") => Some(false),
                _ => None,
            },
            _ => continue,
        };
        // A lone letter is a key at the end of the name only: elsewhere it is a take or a word.
        if rest.is_empty() && shift == 0 && mode.is_none() && i + 1 != parts.len() {
            continue;
        }
        found = Some((((root + shift).rem_euclid(12)) as u8, mode));
    }
    found
}

/// The tempo a file's name holds: a number from 50 to 220 by itself or before "bpm".
fn bpm_in(name: &str) -> Option<f32> {
    words(name).iter().filter_map(|w| w.strip_suffix("bpm").unwrap_or(w).parse::<f32>().ok()).find(|b| (50.0..=220.0).contains(b))
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sound {
    pub path: PathBuf,
    pub name: String,
    pub is_loop: bool,
    pub instrument: Instrument,
    pub bpm: Option<f32>,
    pub key: Option<Key>,
    pub seconds: f32,
    pub modified: SystemTime,
    shape: Shape,
}

/// What a sound is like.
#[derive(Debug, Clone, PartialEq)]
struct Shape {
    /// dB of each band beside the loudest.
    bands: [f32; BANDS],
    /// Log2 seconds to the peak, and until it has fallen by 20 dB.
    attack: f32,
    decay: f32,
    /// 0 a tone to 1 noise.
    noise: f32,
    /// Where the hits fall over the sound's length, of unit length together.
    hits: [f32; SLOTS],
}

fn shape(mono: &[f32], rate: u32) -> Shape {
    let rate = rate.max(1) as f32;
    let hop = FRAME / 2;
    let fft = FftPlanner::new().plan_fft_forward(FRAME);
    let mut frame = vec![Complex32::default(); FRAME];
    let bin_hz = rate / FRAME as f32;
    // From 40 Hz up in equal steps to 16 kHz.
    let band = |k: usize| -> Option<usize> {
        let f = k as f32 * bin_hz;
        (f >= 20.0).then(|| (((f / 40.0).log2() / 400f32.log2() * BANDS as f32).max(0.0) as usize).min(BANDS - 1))
    };
    let mut total = [1e-12f64; BANDS];
    let (mut log_sum, mut lin_sum, mut bins) = (0f64, 0f64, 0usize);
    let mut last = [0f32; BANDS];
    let mut flux = Vec::new();
    let mut start = 0;
    while start < mono.len().max(1) {
        for (i, c) in frame.iter_mut().enumerate() {
            let w = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / FRAME as f32).cos();
            *c = Complex32::new(mono.get(start + i).copied().unwrap_or(0.0) * w, 0.0);
        }
        fft.process(&mut frame);
        let mut now = [0f32; BANDS];
        for (k, c) in frame.iter().enumerate().take(FRAME / 2).skip(1) {
            let p = c.norm_sqr();
            if let Some(b) = band(k) {
                now[b] += p;
            }
            if p > 1e-9 {
                log_sum += f64::from(p).ln();
                lin_sum += f64::from(p);
                bins += 1;
            }
        }
        for (t, n) in total.iter_mut().zip(now) {
            *t += f64::from(n);
        }
        flux.push(now.iter().zip(last).map(|(n, l)| (n.sqrt() - l.sqrt()).max(0.0)).sum::<f32>());
        last = now;
        start += hop;
    }
    let top = total.iter().copied().fold(1e-12, f64::max);
    let bands = total.map(|t| (10.0 * (t / top).log10()).max(-60.0) as f32);
    let noise = if bins == 0 || lin_sum <= 0.0 { 0.0 } else { ((log_sum / bins as f64).exp() / (lin_sum / bins as f64)) as f32 };
    let block = (rate * 0.005) as usize + 1;
    let levels: Vec<f32> = mono.chunks(block).map(|c| c.iter().fold(0f32, |m, x| m.max(x.abs()))).collect();
    let peak = levels.iter().copied().fold(0.0, f32::max);
    let at = levels.iter().position(|&l| l >= peak * 0.95).unwrap_or(0);
    let end = levels.iter().rposition(|&l| l > peak * 0.1).unwrap_or(at).max(at);
    let time = |n: usize| ((n as f32 + 1.0) * 0.005).log2();
    let mut hits = [0f32; SLOTS];
    let n = flux.len().max(1);
    for (i, f) in flux.iter().enumerate() {
        hits[(i * SLOTS / n).min(SLOTS - 1)] += f;
    }
    let size = hits.iter().map(|h| h * h).sum::<f32>().sqrt().max(1e-9);
    Shape { bands, attack: time(at), decay: time(end - at), noise: noise.clamp(0.0, 1.0), hits: hits.map(|h| h / size) }
}

/// Listens to the file at `path`. `None` when it is no sound this program reads.
pub fn listen(path: &Path) -> Option<Sound> {
    let meta = std::fs::metadata(path).ok().filter(|m| m.is_file() && m.len() <= LARGEST)?;
    let audio = os_engine::sample::load(path).ok()?;
    let rate = audio.rate.max(1);
    let frames = audio.frames();
    if frames == 0 {
        return None;
    }
    let seconds = frames as f32 / rate as f32;
    let heard = frames.min((HEARD * rate as f32) as usize);
    let (mut l, mut r) = (vec![0.0; heard], vec![0.0; heard]);
    audio.copy_range_f32(0, &mut l, &mut r);
    let mono: Vec<f32> = l.iter().zip(&r).map(|(l, r)| (l + r) * 0.5).collect();
    let name = path.file_stem()?.to_string_lossy().into_owned();
    let beats = os_engine::sample::wav_tags(path).beats;
    let named = bpm_in(&name).filter(|_| seconds > 1.0);
    let is_loop = beats.is_some() || named.is_some() || words(&name).iter().any(|w| w == "loop");
    let tagged = beats.map(|b| b as f32 * 60.0 / seconds).filter(|b| (20.0..=400.0).contains(b));
    Some(Sound {
        path: path.to_path_buf(),
        is_loop,
        instrument: Instrument::of(path),
        bpm: tagged.or(named),
        key: key_in(&name),
        seconds,
        modified: meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
        shape: shape(&mono, rate),
        name,
    })
}

type Known = HashMap<PathBuf, (SystemTime, u64, Option<Arc<Sound>>)>;

/// `listen`, once for a file while it stays as it is.
pub fn sound(path: &Path) -> Option<Arc<Sound>> {
    static KNOWN: OnceLock<Mutex<Known>> = OnceLock::new();
    let known = KNOWN.get_or_init(Mutex::default);
    let meta = std::fs::metadata(path).ok()?;
    let (time, size) = (meta.modified().unwrap_or(SystemTime::UNIX_EPOCH), meta.len());
    if let Some((t, n, s)) = known.lock().unwrap_or_else(|e| e.into_inner()).get(path)
        && (*t, *n) == (time, size)
    {
        return s.clone();
    }
    let s = listen(path).map(Arc::new);
    known.lock().unwrap_or_else(|e| e.into_inner()).insert(path.to_path_buf(), (time, size, s.clone()));
    s
}

/// Listens to every file of `files` on a few threads. `done` counts them; stops early once `stop` is set.
pub fn listen_all(files: &[PathBuf], done: &AtomicU64, stop: &AtomicBool) -> Vec<Arc<Sound>> {
    let next = AtomicU64::new(0);
    let threads = std::thread::available_parallelism().map_or(1, |n| (n.get() / 2).clamp(1, 6));
    let mut out: Vec<Arc<Sound>> = std::thread::scope(|s| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                s.spawn(|| {
                    let mut mine = Vec::new();
                    while let Some(f) = files.get(next.fetch_add(1, Ordering::Relaxed) as usize) {
                        if stop.load(Ordering::Relaxed) {
                            break;
                        }
                        mine.extend(sound(f));
                        done.fetch_add(1, Ordering::Relaxed);
                    }
                    mine
                })
            })
            .collect();
        workers.into_iter().flat_map(|w| w.join().unwrap_or_default()).collect()
    });
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

/// How far apart two sounds are, 0 for the same: tone, course, and for loops where the hits fall.
pub fn distance(a: &Sound, b: &Sound) -> f32 {
    let (x, y) = (&a.shape, &b.shape);
    let tone = (x.bands.iter().zip(y.bands).map(|(a, b)| (a - b) * (a - b)).sum::<f32>() / BANDS as f32).sqrt() / 12.0;
    let course = (x.attack - y.attack).abs() / 4.0 + (x.decay - y.decay).abs() / 3.0 + (x.noise.sqrt() - y.noise.sqrt()).abs();
    let rhythm = if a.is_loop && b.is_loop { 1.0 - x.hits.iter().zip(y.hits).map(|(a, b)| a * b).sum::<f32>() } else { 0.0 };
    let kind = if a.is_loop == b.is_loop { 0.0 } else { 1.5 };
    tone + course * 0.5 + rhythm * 2.0 + kind
}

/// The sounds of `all` most like `to`, nearest first, without itself.
pub fn similar(to: &Sound, all: &[Arc<Sound>], most: usize) -> Vec<Arc<Sound>> {
    let mut v: Vec<(f32, &Arc<Sound>)> = all.iter().filter(|s| s.path != to.path).map(|s| (distance(to, s), s)).collect();
    v.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.path.cmp(&b.1.path)));
    v.into_iter().take(most).map(|(_, s)| s.clone()).collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sort {
    #[default]
    Name,
    Newest,
    Shortest,
    Longest,
    Random(u64),
}

/// What to find. The default finds everything.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Query {
    /// Words the name or folder holds: all of them; `OR` between two for either; `NOT` or a `-` before one for without;
    /// quotes around several for just those.
    pub words: String,
    pub is_loop: Option<bool>,
    pub instrument: Option<Instrument>,
    pub bpm: Option<(f32, f32)>,
    pub root: Option<u8>,
    pub minor: Option<bool>,
    pub sort: Sort,
}

/// The words of a search: groups that must each be met by any of their terms, and terms that must not be there.
fn terms(text: &str) -> (Vec<Vec<String>>, Vec<String>) {
    let mut list: Vec<(String, bool)> = Vec::new();
    let mut rest = text.trim();
    while !rest.is_empty() {
        let (minus, r) = rest.strip_prefix('-').map_or((false, rest), |r| (true, r));
        let (term, quoted, after) = match r.strip_prefix('"') {
            Some(q) => q.split_once('"').map_or((q, true, ""), |(t, a)| (t, true, a)),
            None => r.split_once(char::is_whitespace).map_or((r, false, ""), |(t, a)| (t, false, a)),
        };
        if minus {
            list.push(("NOT".into(), false));
        }
        if !term.is_empty() {
            list.push((term.to_string(), quoted));
        }
        rest = after.trim_start();
    }
    let (mut all, mut without) = (Vec::<Vec<String>>::new(), Vec::new());
    let (mut either, mut not) = (false, false);
    for (term, quoted) in list {
        match term.as_str() {
            "OR" if !quoted => either = true,
            "AND" if !quoted => {}
            "NOT" if !quoted => not = true,
            _ => {
                let term = term.to_lowercase();
                if not {
                    without.push(term);
                } else if let Some(group) = all.last_mut().filter(|_| either) {
                    group.push(term);
                } else {
                    all.push(vec![term]);
                }
                (either, not) = (false, false);
            }
        }
    }
    (all, without)
}

/// The sounds of `all` that `q` asks for, in its order.
pub fn find(q: &Query, all: &[Arc<Sound>]) -> Vec<Arc<Sound>> {
    let (with, without) = terms(&q.words);
    let mut v: Vec<Arc<Sound>> = all
        .iter()
        .filter(|s| {
            let folder = s.path.parent().and_then(Path::file_name).map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
            let text = format!("{} {folder}", s.name.to_lowercase());
            with.iter().all(|g| g.iter().any(|t| text.contains(t.as_str())))
                && !without.iter().any(|t| text.contains(t.as_str()))
                && q.is_loop.is_none_or(|l| l == s.is_loop)
                && q.instrument.is_none_or(|i| i == s.instrument)
                && q.bpm.is_none_or(|(a, b)| s.bpm.is_some_and(|x| (a - 0.05..=b + 0.05).contains(&x)))
                && q.root.is_none_or(|r| s.key.is_some_and(|k| k.0 == r))
                && q.minor.is_none_or(|m| s.key.is_some_and(|k| k.1 == Some(m)))
        })
        .cloned()
        .collect();
    match q.sort {
        Sort::Name => v.sort_by_cached_key(|s| s.name.to_lowercase()),
        Sort::Newest => v.sort_by_key(|s| std::cmp::Reverse(s.modified)),
        Sort::Shortest => v.sort_by(|a, b| a.seconds.total_cmp(&b.seconds)),
        Sort::Longest => v.sort_by(|a, b| b.seconds.total_cmp(&a.seconds)),
        Sort::Random(seed) => {
            let mut rng = crate::perform::Rng(seed.max(1));
            for i in (1..v.len()).rev() {
                v.swap(i, rng.below(i + 1));
            }
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library(names: &[(&str, &str)]) -> (tempfile::TempDir, Vec<Arc<Sound>>) {
        let dir = tempfile::tempdir().unwrap();
        let mut files = Vec::new();
        for (folder, name) in names {
            let d = dir.path().join(folder);
            std::fs::create_dir_all(&d).unwrap();
            let (audio, tags, title) = match os_library::SHOTS.iter().find(|s| s.name == *name) {
                Some(s) => (os_library::render(s), os_library::Tags { beats: None }, s.name.to_string()),
                None => {
                    let l = os_library::LOOPS.iter().find(|l| l.name == *name).expect(name);
                    (l.render(), os_library::Tags { beats: Some((l.beats(), l.bpm as f32)) }, l.title())
                }
            };
            let at = d.join(format!("{title}.wav"));
            std::fs::write(&at, os_library::wav(&audio, tags)).unwrap();
            files.push(at);
        }
        let done = AtomicU64::new(0);
        let v = listen_all(&files, &done, &AtomicBool::new(false));
        assert_eq!(done.into_inner() as usize, names.len());
        (dir, v)
    }

    #[test]
    fn names_say_key_and_tempo() {
        assert_eq!(key_in("Pad 124 F#m"), Some((6, Some(true))));
        assert_eq!(key_in("Bass_Cmin_120"), Some((0, Some(true))));
        assert_eq!(key_in("Pluck Garden 90 G"), Some((7, None)));
        assert_eq!(key_in("Lead Bb major"), Some((10, Some(false))));
        assert_eq!(key_in("A Big Kick"), None);
        assert_eq!(key_in("Kick Deep"), None);
        assert_eq!(bpm_in("Loop 128bpm"), Some(128.0));
        assert_eq!(bpm_in("808 Clean"), None);
    }

    #[test]
    fn finds_and_compares_the_library() {
        let (_dir, all) = library(&[
            ("Kicks", "Kick House"), ("Kicks", "Kick Punch"), ("Closed Hats", "Hat Closed"), ("Closed Hats", "Hat House"), ("Snares", "Snare House"),
            ("Drum Loops", "House Classic"), ("Drum Loops", "House Deep"), ("Drum Loops", "Drum and Bass Roller"), ("Bass Loops", "Bass House Offbeat"),
        ]);
        let names = |q: Query| find(&q, &all).iter().map(|s| s.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(Query { is_loop: Some(true), bpm: Some((118.0, 126.0)), ..Default::default() }), ["Bass House Offbeat 124 Am", "House Classic 124", "House Deep 120"]);
        assert_eq!(names(Query { root: Some(9), minor: Some(true), ..Default::default() }), ["Bass House Offbeat 124 Am"]);
        assert_eq!(names(Query { words: "kick OR snare -punch".into(), ..Default::default() }), ["Kick House", "Snare House"]);
        assert_eq!(names(Query { words: "\"hat closed\"".into(), ..Default::default() }), ["Hat Closed"]);
        assert_eq!(names(Query { instrument: Some(Instrument::ClosedHat), ..Default::default() }).len(), 2);
        assert_eq!(names(Query { is_loop: Some(true), sort: Sort::Longest, ..Default::default() })[0], "House Deep 120");
        let like = |name: &str| similar(all.iter().find(|s| s.name == name).unwrap(), &all, 1)[0].name.clone();
        assert_eq!(like("Kick House"), "Kick Punch");
        assert_eq!(like("Hat Closed"), "Hat House");
        assert_eq!(like("House Classic 124"), "House Deep 120");
    }
}
