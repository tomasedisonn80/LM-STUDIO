// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Sampled sounds: zones of recordings along the keyboard, read from a folder of audio files, an SFZ file, a SoundFont
//! or one recording, or made from the starter library's instruments. [`Bank::open`] loads one (never on the audio
//! thread), [`Bank::pick`] finds the zones of a note and [`Play`] plays one.
//!
//! The rules a file name can carry (`strings_C4+KA3-F#4+V64-95+TG1+TY3+TF100+TO15.wav`) are those DirectWave's manual
//! page gives. The program files of DirectWave itself (`.dwp`) have no public layout, but the manual says where their
//! recordings lie: in a folder beside the file with the same name. That folder is read.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};

use lemon_soundfont::sf2::{self, g, SamplePool};
use os_engine::sample::{load_shared, wav_tags, Sample};
use os_engine::SampleLibrary;

use crate::parts::{Adsr, Noise};

/// Which of a trigger group's zones a note plays.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Order {
    #[default]
    All,
    Cycle,
    Random,
    /// At random, never the same twice in a row.
    Other,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Hold {
    #[default]
    Off,
    /// The loop goes on after the key is let go.
    Loop,
    /// The rest plays once the key is let go.
    Sustain,
    /// Plays to its end whatever the key does.
    Shot,
}

#[derive(Clone)]
enum Source {
    File(Arc<Sample>),
    /// A SoundFont's 16-bit pool.
    Pool(Arc<SamplePool>),
}

/// A recording and the notes that play it.
#[derive(Clone)]
pub struct Zone {
    source: Source,
    /// Frames of the source: the first, and one past the last.
    pub start: usize,
    pub end: usize,
    pub rate: f32,
    pub keys: (u8, u8),
    pub velocities: (u8, u8),
    /// The key it was recorded at, cents included.
    pub root: f32,
    /// Semitones a key.
    pub track: f32,
    pub gain: f32,
    /// -1..1.
    pub pan: f32,
    pub hold: Hold,
    pub repeat: (usize, usize),
    /// The trigger group (0: none), how its zones take turns, and how often this one plays when asked.
    pub group: u16,
    pub order: Order,
    pub chance: f32,
    /// SFZ round robin: this zone's place and the number of places.
    turn: (u32, u32),
    /// SFZ random: the span of 0..1 it plays in.
    luck: (f32, f32),
    /// The seconds the file says a note rings on after its key.
    pub release: f32,
    /// Starting it ends what plays in this group (0: none).
    pub mute: u16,
    /// Its own filter and loudness, beside the instrument's.
    pub filter: Option<Filter>,
    pub amp: Option<Adsr>,
}

/// A recording's own filter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Filter {
    pub kind: Pass,
    pub hz: f32,
    /// 0..1.
    pub res: f32,
    /// Cents a key from C5, and at full velocity.
    pub key: f32,
    pub velocity: f32,
    /// Its envelope, and the cents that moves it.
    pub env: Option<(Adsr, f32)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pass {
    Low,
    High,
    Band,
    Stop,
}

impl Zone {
    fn of(sample: Arc<Sample>, root: f32) -> Zone {
        Zone {
            start: 0,
            end: sample.frames(),
            rate: sample.rate as f32,
            source: Source::File(sample),
            keys: (0, 127),
            velocities: (0, 127),
            root,
            track: 1.0,
            gain: 1.0,
            pan: 0.0,
            hold: Hold::Off,
            repeat: (0, 0),
            group: 0,
            order: Order::All,
            chance: 1.0,
            turn: (0, 1),
            luck: (0.0, 1.0),
            release: 0.0,
            mute: 0,
            filter: None,
            amp: None,
        }
    }

    /// All of a recording, at key 60.
    pub fn whole(sample: Arc<Sample>) -> Zone {
        Zone::of(sample, 60.0)
    }

    /// The recording between its frames.
    pub fn at(&self, at: f64) -> (f32, f32) {
        let (i, t) = (at.max(0.0) as usize, at.max(0.0).fract() as f32);
        let (p0, p1, p2, p3) = (self.frame(i.saturating_sub(1)), self.frame(i), self.frame(i + 1), self.frame(i + 2));
        (curve(t, p0.0, p1.0, p2.0, p3.0), curve(t, p0.1, p1.1, p2.1, p3.1))
    }

    fn frame(&self, i: usize) -> (f32, f32) {
        if i >= self.end {
            return (0.0, 0.0);
        }
        match &self.source {
            Source::File(s) => s.frame(i),
            Source::Pool(p) => {
                let v = f32::from(p.as_slice().get(i).copied().unwrap_or(0)) / 32768.0;
                (v, v)
            }
        }
    }

    fn loops(&self) -> bool {
        self.repeat.1 > self.repeat.0 + 1 && self.repeat.1 <= self.end
    }
}

/// The curve between two samples `b` and `c`, with one more on each side.
fn curve(t: f32, a: f32, b: f32, c: f32, d: f32) -> f32 {
    b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)))
}

/// A sampled instrument.
#[derive(Clone, Default)]
pub struct Program {
    pub name: String,
    pub zones: Vec<Zone>,
}

/// What a file holds: a SoundFont's presets, or one program.
#[derive(Clone, Default)]
pub struct Bank {
    pub programs: Vec<Program>,
}

/// The most zones a note plays at once.
pub const LAYERS: usize = 6;
/// The most recordings read from a folder or an SFZ file.
const MOST: usize = 2048;

/// The banks in use, by what they were opened from.
static OPEN: Mutex<BTreeMap<String, Weak<Bank>>> = Mutex::new(BTreeMap::new());

/// The bank opened from `name`, made by `make` when none is in use.
fn shared(name: String, make: impl FnOnce() -> Option<Bank>) -> Option<Arc<Bank>> {
    let find = |open: &BTreeMap<String, Weak<Bank>>| open.get(&name).and_then(Weak::upgrade);
    if let Some(b) = OPEN.lock().ok().and_then(|o| find(&o)) {
        return Some(b);
    }
    // Made without the lock: a large folder does not hold up the others.
    let made = Arc::new(make()?);
    if let Ok(mut open) = OPEN.lock() {
        open.retain(|_, b| b.strong_count() > 0);
        open.insert(name, Arc::downgrade(&made));
    }
    Some(made)
}

/// Where a path as a project stores it is on this machine.
pub fn resolve(stored: &str) -> Option<PathBuf> {
    let path = SampleLibrary::new(SampleLibrary::default_factory_dir()).resolve(stored)?;
    (os_engine::sample::reachable(&path) && path.exists()).then_some(path)
}

impl Bank {
    /// Opens a folder, an SFZ file, a SoundFont, a DirectWave program's folder or an audio file. The path is as a
    /// project stores it.
    pub fn open(stored: &str) -> Result<Arc<Bank>, String> {
        let missing = || "Not found".to_string();
        let (path, kind) = Self::path(stored).ok_or_else(missing)?;
        let mut error = None;
        let bank = shared(path.to_string_lossy().into_owned(), || {
            let read = if path.is_dir() {
                folders(&path)
            } else if kind == "sfz" {
                std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| sfz(&String::from_utf8_lossy(&b), path.parent().unwrap_or(Path::new("."))))
            } else if kind == "sf2" {
                soundfont(&path)
            } else {
                file(&path)
            };
            read.and_then(|b| if b.programs.iter().any(|p| !p.zones.is_empty()) { Ok(b) } else { Err("No recordings in it".into()) }).map_err(|e| error = Some(e)).ok()
        });
        bank.ok_or_else(|| error.unwrap_or_else(missing))
    }

    /// Where it is, and the kind of file, by its ending.
    fn path(stored: &str) -> Option<(PathBuf, String)> {
        let kind = Path::new(stored).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        let path = if kind == "dwp" {
            let own = stored[..stored.len() - 4].to_string();
            resolve(&own).filter(|p| p.is_dir()).or_else(|| resolve(stored).map(|p| p.with_extension(""))).filter(|p| p.is_dir())
        } else {
            resolve(stored)
        };
        path.map(|p| (p, kind))
    }

    /// One that is in use, for an editor, which never loads: opened from `stored`, or the starter library's `like`.
    pub fn in_use(stored: &str, like: &str) -> Option<Arc<Bank>> {
        let find = |name: &str| OPEN.lock().ok()?.get(name).and_then(Weak::upgrade);
        let opened = (!stored.is_empty()).then(|| Self::path(stored)).flatten().and_then(|(p, _)| find(&p.to_string_lossy()));
        opened.or_else(|| find(&format!("starter:{like}")))
    }

    /// An instrument of the starter library.
    pub fn starter(name: &str) -> Option<Arc<Bank>> {
        let made = os_library::instruments::instrument(name)?;
        shared(format!("starter:{name}"), || {
            let zones = made.zones().into_iter().map(|z| {
                let audio = z.tone.audio;
                let mut zone = Zone::of(Arc::new(Sample::new(48000, audio.l, audio.r)), f32::from(z.root));
                (zone.keys, zone.velocities) = ((z.keys[0], z.keys[1]), (z.velocities[0], z.velocities[1]));
                if let Some([a, b]) = z.tone.hold {
                    (zone.hold, zone.repeat) = (Hold::Loop, (a, b));
                }
                zone
            });
            Some(Bank { programs: vec![Program { name: name.into(), zones: zones.collect() }] })
        })
    }

    /// The zones of a note: how many, and their places. `count` is the number of notes before it.
    pub fn pick(&self, program: usize, key: u8, velocity: f32, count: u32, last: &mut [u16; 100], noise: &mut Noise) -> (usize, [usize; LAYERS]) {
        let mut out = [0; LAYERS];
        let mut n = 0;
        let Some(p) = self.programs.get(program) else { return (0, out) };
        let vel = (velocity * 127.0).round().clamp(1.0, 127.0) as u8;
        let fits = |z: &Zone| (z.keys.0..=z.keys.1).contains(&key) && (z.velocities.0..=z.velocities.1).contains(&vel);
        let roll = noise.unit();
        let mut done = [false; 100];
        for (i, z) in p.zones.iter().enumerate().filter(|(_, z)| fits(z)) {
            let mut take = i;
            if z.group > 0 && z.order != Order::All {
                let g = usize::from(z.group).min(99);
                if std::mem::replace(&mut done[g], true) {
                    continue;
                }
                let of = |x: &&(usize, &Zone)| fits(x.1) && x.1.group == z.group;
                let all = || p.zones.iter().enumerate();
                let size = all().filter(|x| of(&x)).count();
                let at = match z.order {
                    Order::Cycle => usize::from(last[g]) % size,
                    Order::Other if size > 1 => {
                        let k = (noise.unit() * (size - 1) as f32) as usize;
                        // `last` is one past the place played before.
                        if k + 1 >= usize::from(last[g]) && last[g] > 0 { k + 1 } else { k }
                    }
                    _ => (noise.unit() * size as f32) as usize,
                };
                let at = at.min(size - 1);
                last[g] = at as u16 + 1;
                take = all().filter(|x| of(&x)).nth(at).map_or(i, |x| x.0);
            }
            let z = &p.zones[take];
            let in_turn = z.turn.1 < 2 || count % z.turn.1 == z.turn.0;
            if in_turn && (z.luck.0..z.luck.1).contains(&roll) && (z.chance >= 1.0 || noise.unit() < z.chance) && n < LAYERS {
                out[n] = take;
                n += 1;
            }
        }
        (n, out)
    }
}

/// A key's name, with middle C as C5 as FL Studio writes it.
fn key(name: &str) -> Option<u8> {
    let mut c = name.trim().chars();
    let note = match c.next()?.to_ascii_uppercase() {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let rest = c.as_str();
    let (up, rest) = match rest.strip_prefix('#').or(rest.strip_prefix('s')) {
        Some(r) => (1, r),
        None => rest.strip_prefix('b').map_or((0, rest), |r| (-1, r)),
    };
    let octave: i32 = rest.parse().ok()?;
    u8::try_from(octave * 12 + note + up).ok().filter(|k| *k < 128)
}

/// What a file's name says about its zone.
#[derive(Debug, Default, PartialEq)]
struct Rules {
    root: Option<u8>,
    keys: Option<(u8, u8)>,
    velocities: Option<(u8, u8)>,
    group: u16,
    order: Order,
    chance: Option<f32>,
}

/// Reads the rules after the last `_` or ` - ` of a file's name.
fn rules(stem: &str) -> Rules {
    // A range has a `-` of its own, so only one with spaces around it starts the rules.
    let at = [stem.rfind('_').map(|i| i + 1), stem.rfind(" - ").map(|i| i + 3)].into_iter().flatten().max();
    let mut out = Rules::default();
    for rule in at.map_or("", |at| &stem[at..]).split('+').map(str::trim) {
        let number = |s: &str| s.parse::<i32>().ok();
        let range = |s: &str| s.split_once('-').map(|(a, b)| (a.trim().to_string(), b.trim().to_string()));
        if let Some(k) = key(rule) {
            out.root = Some(k);
        } else if let Some((a, b)) = rule.strip_prefix('K').and_then(range) {
            out.keys = key(&a).zip(key(&b)).map(|(a, b)| (a.min(b), a.max(b)));
        } else if let Some((a, b)) = rule.strip_prefix('V').and_then(range) {
            out.velocities = number(&a).zip(number(&b)).map(|(a, b)| (a.clamp(0, 127) as u8, b.clamp(0, 127) as u8));
        } else if let Some(n) = rule.strip_prefix("TG").and_then(number) {
            out.group = n.clamp(0, 99) as u16;
        } else if let Some(n) = rule.strip_prefix("TY").and_then(number) {
            out.order = [Order::All, Order::Cycle, Order::Random, Order::Other][n.clamp(0, 3) as usize];
        } else if let Some(n) = rule.strip_prefix("TF").and_then(number) {
            out.chance = Some(n.clamp(0, 100) as f32 / 100.0);
        }
    }
    out
}

const AUDIO: [&str; 9] = ["wav", "flac", "ogg", "wv", "aif", "aiff", "mp3", "m4a", "w64"];

fn one(path: &Path) -> Result<(Zone, Rules, bool), String> {
    let sample = load_shared(path).map_err(|e| e.to_string())?;
    let rules = rules(path.file_stem().and_then(|s| s.to_str()).unwrap_or(""));
    let tags = wav_tags(path);
    let root = rules.root.or(tags.unity_note);
    let mut zone = Zone::of(sample, f32::from(root.unwrap_or(60)));
    zone.velocities = rules.velocities.unwrap_or(zone.velocities);
    (zone.group, zone.order, zone.chance) = (rules.group, rules.order, rules.chance.unwrap_or(1.0));
    Ok((zone, rules, root.is_some()))
}

fn named(path: &Path, zones: Vec<Zone>) -> Bank {
    Bank { programs: vec![Program { name: path.file_stem().and_then(|s| s.to_str()).unwrap_or("").into(), zones }] }
}

fn file(path: &Path) -> Result<Bank, String> {
    one(path).map(|(z, ..)| named(path, vec![z]))
}

/// A folder of recordings, or one that has only folders of them: each is a program then.
fn folders(path: &Path) -> Result<Bank, String> {
    let own = folder(path)?;
    if !own.programs[0].zones.is_empty() {
        return Ok(own);
    }
    let mut inside: Vec<PathBuf> = std::fs::read_dir(path).map_err(|e| e.to_string())?.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    inside.sort();
    let programs = inside.iter().take(128).filter_map(|p| folder(p).ok()).flat_map(|b| b.programs).filter(|p| !p.zones.is_empty());
    Ok(Bank { programs: programs.collect() })
}

/// The audio files in a folder, by name.
fn recordings(path: &Path) -> Result<Vec<PathBuf>, String> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(path)
        .map_err(|e| e.to_string())?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()).is_some_and(|e| AUDIO.contains(&e.to_ascii_lowercase().as_str())))
        .collect();
    files.sort();
    files.truncate(MOST);
    Ok(files)
}

/// Recordings with a key are spread around their keys; those without one lie side by side from the drums' first key.
fn folder(path: &Path) -> Result<Bank, String> {
    let files = recordings(path)?;
    let read: Vec<_> = files.iter().filter_map(|p| one(p).ok()).collect();
    let mut roots: Vec<u8> = read.iter().filter(|(_, r, known)| *known && r.keys.is_none()).map(|(z, ..)| z.root as u8).collect();
    roots.sort_unstable();
    roots.dedup();
    let mut drum = 36u8;
    let zones = read.into_iter().map(|(mut z, r, known)| {
        z.keys = if let Some(keys) = r.keys {
            keys
        } else if known {
            let at = roots.binary_search(&(z.root as u8)).unwrap_or(0);
            // Halfway to the neighbours, a little more above, where a recording is played lower.
            let edge = |a: u8, b: u8| (a + b).div_ceil(2);
            (if at == 0 { 0 } else { edge(roots[at - 1], roots[at]) }, roots.get(at + 1).map_or(127, |&up| edge(roots[at], up) - 1))
        } else {
            z.root = f32::from(drum);
            drum = (drum + 1).min(127);
            (drum - 1, drum - 1)
        };
        z
    });
    Ok(named(path, zones.collect()))
}

/// The opcodes of an SFZ text, header by header: a value runs to the next opcode, so a file's name may have spaces.
fn opcodes(text: &str) -> Vec<(String, BTreeMap<String, String>)> {
    let mut out: Vec<(String, BTreeMap<String, String>)> = Vec::new();
    for line in text.lines() {
        let line = line.split("//").next().unwrap_or("").trim();
        let mut rest = line;
        while !rest.is_empty() {
            if let Some(r) = rest.strip_prefix('<') {
                let end = r.find('>').unwrap_or(r.len());
                out.push((r[..end].to_ascii_lowercase(), BTreeMap::new()));
                rest = r.get(end + 1..).unwrap_or("").trim_start();
                continue;
            }
            let Some(eq) = rest.find('=') else { break };
            let name = rest[..eq].rsplit(char::is_whitespace).next().unwrap_or("").to_ascii_lowercase();
            let value = &rest[eq + 1..];
            let mut end = value.find('<').unwrap_or(value.len());
            if let Some(next) = value[..end].find('=') {
                end = value[..next].rfind(char::is_whitespace).unwrap_or(next);
            }
            if let Some((_, all)) = out.last_mut() {
                all.insert(name, value[..end].trim().into());
            }
            rest = value[end..].trim_start();
        }
    }
    out
}

/// The files a folder of recordings or an SFZ file needs, to take them along.
pub struct Parts {
    /// The folder they are all in.
    pub root: PathBuf,
    /// What a project names, from there: the SFZ file's place, or nothing for the folder itself.
    pub entry: String,
    /// Where each is, and its place from the root with `/` between its names.
    pub files: Vec<(PathBuf, String)>,
    /// Those that are not there, or that an SFZ file names by where they are on this computer.
    pub missing: Vec<String>,
}

/// The path without the steps back in it.
fn straight(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => _ = out.pop(),
            c => out.push(c),
        }
    }
    out
}

impl Parts {
    /// `None` for what is neither a folder nor an SFZ file.
    pub fn of(stored: &str) -> Option<Parts> {
        let (path, kind) = Bank::path(stored)?;
        let path = std::path::absolute(path).ok()?;
        let mut parts = Parts { root: path.clone(), entry: String::new(), files: Vec::new(), missing: Vec::new() };
        let mut found: Vec<(PathBuf, PathBuf)> = Vec::new();
        if path.is_dir() {
            let mut own = recordings(&path).ok()?;
            if own.is_empty() {
                let mut inside: Vec<PathBuf> = std::fs::read_dir(&path).ok()?.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
                inside.sort();
                own = inside.iter().take(128).filter_map(|p| recordings(p).ok()).flatten().collect();
            }
            found = own.into_iter().map(|p| (p.clone(), p)).collect();
        } else if kind == "sfz" {
            let from = path.parent()?;
            let text = std::fs::read(&path).ok()?;
            let mut folder = String::new();
            found.push((path.clone(), path.clone()));
            for (header, set) in opcodes(&String::from_utf8_lossy(&text)) {
                if header == "control" {
                    folder = set.get("default_path").cloned().unwrap_or(folder);
                }
                // A name with a star is a sound the player makes itself.
                let Some(name) = set.get("sample").filter(|n| !n.starts_with('*')) else { continue };
                let name = format!("{folder}{name}").replace('\\', "/");
                let place = straight(&from.join(&name));
                if found.iter().any(|f| f.1 == place) || parts.missing.contains(&name) {
                    continue;
                }
                let is = if os_engine::sample::reachable(&place) && place.is_file() { Some(place.clone()) } else { resolve(&place.to_string_lossy()).filter(|p| p.is_file()) };
                let fixed = Path::new(&name).has_root() || name.as_bytes().get(1) == Some(&b':');
                match is.filter(|_| !fixed) {
                    Some(is) => found.push((is, place)),
                    None => parts.missing.push(name),
                }
            }
            parts.root = from.to_path_buf();
            while !found.iter().all(|f| f.1.starts_with(&parts.root)) {
                parts.root.pop();
            }
        } else {
            return None;
        }
        let place = |p: &Path| {
            let names = p.strip_prefix(&parts.root).ok()?.iter().map(|c| c.to_str()).collect::<Option<Vec<_>>>()?;
            Some(names.join("/"))
        };
        if kind == "sfz" && !path.is_dir() {
            parts.entry = place(&path)?;
        }
        for (is, at) in &found {
            match place(at) {
                Some(name) => parts.files.push((is.clone(), name)),
                None => parts.missing.push(at.to_string_lossy().into_owned()),
            }
        }
        Some(parts)
    }
}

/// The regions of an SFZ file with the opcodes that say where a recording plays. Its macros and
/// controller conditions are not read.
fn sfz(text: &str, from: &Path) -> Result<Bank, String> {
    let mut levels: [BTreeMap<String, String>; 3] = Default::default();
    let mut path = String::new();
    let mut zones = Vec::new();
    let mut failed = None;
    for (header, set) in opcodes(text) {
        match header.as_str() {
            "control" => path = set.get("default_path").cloned().unwrap_or(path),
            "global" => levels = [set, BTreeMap::new(), BTreeMap::new()],
            "master" => (levels[1], levels[2]) = (set, BTreeMap::new()),
            "group" => levels[2] = set,
            "region" if zones.len() < MOST => {
                let get = |k: &str| set.get(k).or_else(|| levels.iter().rev().find_map(|l| l.get(k))).map(String::as_str);
                let number = |k: &str| get(k).and_then(|v| v.parse::<f32>().ok());
                // SFZ counts middle C as C4, or gives its number.
                let note = |k: &str| get(k).and_then(|v| v.parse::<i32>().ok().or_else(|| key(v).map(|k| i32::from(k) + 12)));
                if get("trigger").is_some_and(|t| t.starts_with("release")) {
                    continue;
                }
                let Some(name) = get("sample") else { continue };
                let file = from.join(format!("{path}{name}").replace('\\', "/"));
                let file = if os_engine::sample::reachable(&file) && file.exists() { file } else { resolve(&file.to_string_lossy()).unwrap_or(file) };
                let sample = match load_shared(&file) {
                    Ok(s) => s,
                    Err(e) => {
                        failed = Some(format!("{name}: {e}"));
                        continue;
                    }
                };
                let all = note("key");
                let centre = note("pitch_keycenter").or(all).unwrap_or(60);
                let mut z = Zone::of(sample, centre as f32 - number("tune").or(number("pitch")).unwrap_or(0.0) / 100.0 - number("transpose").unwrap_or(0.0));
                let bound = |v: Option<i32>, d: i32| v.unwrap_or(d).clamp(0, 127) as u8;
                z.keys = (bound(note("lokey").or(all), 0), bound(note("hikey").or(all), 127));
                if note("hikey") == Some(-1) {
                    continue;
                }
                z.velocities = (bound(note("lovel"), 0), bound(note("hivel"), 127));
                z.track = number("pitch_keytrack").unwrap_or(100.0) / 100.0;
                z.gain = 10f32.powf(number("volume").unwrap_or(0.0).clamp(-144.0, 24.0) / 20.0);
                z.pan = number("pan").unwrap_or(0.0).clamp(-100.0, 100.0) / 100.0;
                z.start = (number("offset").unwrap_or(0.0).max(0.0) as usize).min(z.end);
                if let Some(e) = number("end").filter(|e| *e > 0.0) {
                    z.end = z.end.min(e as usize + 1);
                }
                let looped = number("loop_start").zip(number("loop_end"));
                z.repeat = looped.map_or((z.start, z.end), |(a, b)| (a.max(0.0) as usize, (b.max(0.0) as usize + 1).min(z.end)));
                z.hold = match get("loop_mode").or(get("loopmode")) {
                    Some("loop_continuous") => Hold::Loop,
                    Some("loop_sustain") => Hold::Sustain,
                    Some("one_shot") => Hold::Shot,
                    Some(_) => Hold::Off,
                    None => if looped.is_some() { Hold::Loop } else { Hold::Off },
                };
                let places = number("seq_length").unwrap_or(1.0).max(1.0) as u32;
                z.turn = ((number("seq_position").unwrap_or(1.0).max(1.0) as u32 - 1) % places, places);
                z.luck = (number("lorand").unwrap_or(0.0), number("hirand").unwrap_or(1.0));
                z.release = number("ampeg_release").unwrap_or(0.0).clamp(0.0, 20.0);
                let envelope = |of: &str| {
                    let at = |k: &str| number(&format!("{of}_{k}"));
                    let secs = |k: &str| at(k).unwrap_or(0.0).clamp(0.0, 100.0);
                    let any = ["attack", "hold", "decay", "sustain"].iter().any(|k| at(k).is_some());
                    let sustain = at("sustain").unwrap_or(100.0).clamp(0.0, 100.0) / 100.0;
                    any.then(|| Adsr { attack: secs("attack"), hold: secs("hold"), decay: secs("decay"), sustain, release: secs("release").max(0.005) })
                };
                z.amp = envelope("ampeg");
                z.filter = number("cutoff").map(|hz| Filter {
                    kind: match get("fil_type").unwrap_or("lpf_2p") {
                        t if t.starts_with("hpf") => Pass::High,
                        t if t.starts_with("bpf") => Pass::Band,
                        t if t.starts_with("brf") => Pass::Stop,
                        _ => Pass::Low,
                    },
                    hz: hz.clamp(20.0, 20000.0),
                    // From decibels of a peak: 40 is near ringing.
                    res: (number("resonance").unwrap_or(0.0) / 40.0).clamp(0.0, 1.0),
                    key: number("fil_keytrack").unwrap_or(0.0).clamp(-1200.0, 1200.0),
                    velocity: number("fil_veltrack").unwrap_or(0.0).clamp(-9600.0, 9600.0),
                    env: envelope("fileg").zip(number("fileg_depth")).map(|(e, depth)| (e, depth.clamp(-12000.0, 12000.0))),
                });
                // Only a group that ends itself: one ending another has no place here.
                z.mute = note("group").filter(|g| note("off_by") == Some(*g)).map_or(0, |g| g.clamp(0, 99) as u16);
                zones.push(z);
            }
            _ => {}
        }
    }
    match failed {
        Some(e) if zones.is_empty() => Err(e),
        _ => Ok(Bank { programs: vec![Program { name: String::new(), zones }] }),
    }
}

/// A SoundFont's presets, with what DirectWave's manual says it imports: ranges, tuning, level, pan and loops.
fn soundfont(path: &Path) -> Result<Bank, String> {
    let font = sf2::Font::open(path)?;
    let range = |v: i32| ((v & 0xff).clamp(0, 127) as u8, (v >> 8 & 0xff).clamp(0, 127) as u8);
    let get = |z: Option<&sf2::Zone>, k: usize| z.and_then(|z| z.gens.iter().rev().find(|x| usize::from(x.0) == k)).map(|x| i32::from(x.1));
    let defaults = sf2::default_gens();
    let mut programs = Vec::new();
    for preset in &font.presets {
        let mut zones = Vec::new();
        for pz in &preset.zones {
            let above = |k: usize| get(Some(pz), k).or_else(|| get(preset.global.as_ref(), k));
            let Some(inst) = above(g::INSTRUMENT).and_then(|i| font.instruments.get(i as usize)) else { continue };
            for iz in &inst.zones {
                let own = |k: usize| get(Some(iz), k).or_else(|| get(inst.global.as_ref(), k));
                let value = |k: usize| own(k).unwrap_or(defaults[k]) + above(k).unwrap_or(0);
                let Some(h) = own(g::SAMPLE_ID).and_then(|i| font.samples.get(i as usize)) else { continue };
                let within = |k: usize| {
                    let (a, b) = (own(k).map_or((0, 127), range), above(k).map_or((0, 127), range));
                    (a.0.max(b.0), a.1.min(b.1))
                };
                let (keys, velocities) = (within(g::KEY_RANGE), within(g::VEL_RANGE));
                if keys.0 > keys.1 || velocities.0 > velocities.1 || zones.len() >= MOST {
                    continue;
                }
                let raw = |fine: usize, coarse: usize| own(fine).unwrap_or(0) + 32768 * own(coarse).unwrap_or(0);
                let place = |at: u32, by: i32| (i64::from(at) + i64::from(by)).clamp(0, font.data.as_slice().len() as i64) as usize;
                let root = own(g::ROOT_KEY).filter(|r| (0..128).contains(r)).unwrap_or(i32::from(h.root.min(127)));
                let cents = value(g::COARSE_TUNE) * 100 + value(g::FINE_TUNE) + i32::from(h.correction);
                // Left and right halves are zones of their own, panned.
                zones.push(Zone {
                    source: Source::Pool(font.data.clone()),
                    start: place(h.start, raw(g::START_OFS, g::START_COARSE)),
                    end: place(h.end, raw(g::END_OFS, g::END_COARSE)),
                    rate: h.rate.max(1) as f32,
                    keys,
                    velocities,
                    root: root as f32 - cents as f32 / 100.0,
                    track: own(g::SCALE_TUNING).unwrap_or(100) as f32 / 100.0,
                    gain: 10f32.powf(-value(g::ATTENUATION).max(0) as f32 * 0.4 / 200.0),
                    pan: (value(g::PAN) as f32 / 500.0).clamp(-1.0, 1.0),
                    hold: match own(g::SAMPLE_MODES).unwrap_or(0) & 3 {
                        1 => Hold::Loop,
                        3 => Hold::Sustain,
                        _ => Hold::Off,
                    },
                    repeat: (place(h.loop_start, raw(g::STARTLOOP_OFS, g::STARTLOOP_COARSE)), place(h.loop_end, raw(g::ENDLOOP_OFS, g::ENDLOOP_COARSE))),
                    group: 0,
                    order: Order::All,
                    chance: 1.0,
                    turn: (0, 1),
                    luck: (0.0, 1.0),
                    release: 2f32.powf(value(g::VOLENV_RELEASE).clamp(-12000, 8000) as f32 / 1200.0).min(20.0),
                    mute: 0,
                    filter: None,
                    amp: None,
                });
            }
        }
        programs.push(Program { name: preset.name.clone(), zones });
    }
    Ok(Bank { programs })
}

/// How a zone is played besides what its file says.
#[derive(Clone, Copy)]
pub struct Way {
    /// `None`: as the file says.
    pub hold: Option<Hold>,
    /// The loop runs forward and back.
    pub bounce: bool,
    pub backward: bool,
    /// Where it starts, a share of its length.
    pub from: f32,
    /// Pitch and length go their own ways.
    pub stretch: Option<Stretch>,
}

/// Playing in grains, which keeps a recording's length on every key.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stretch {
    pub length: Length,
    /// A grain's length, seconds.
    pub grain: f32,
    /// How much of it passes over into the next, 0..1.
    pub smooth: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Length {
    /// So many times its own.
    Times(f32),
    /// All of it in so many seconds.
    Seconds(f32),
}

/// A grain being read: where, and how far through it is.
#[derive(Clone, Copy, Default)]
struct Grain {
    at: f64,
    t: f32,
}

/// One zone sounding.
#[derive(Clone, Copy)]
pub struct Play {
    pub zone: usize,
    at: f64,
    back: bool,
    over: bool,
    grains: Option<[Grain; 2]>,
}

impl Play {
    pub fn new(zone: usize, z: &Zone, way: &Way) -> Play {
        Play { zone, at: f64::from(way.from.clamp(0.0, 1.0)) * z.end.saturating_sub(z.start + 1) as f64, back: false, over: z.end <= z.start, grains: None }
    }

    pub fn done(&self) -> bool {
        self.over
    }

    /// Adds the zone at `pitch` (in keys); `held`: its key is down.
    #[allow(clippy::too_many_arguments)]
    pub fn add(&mut self, z: &Zone, way: &Way, pitch: f32, held: bool, rate: f32, l: &mut [f32], r: &mut [f32]) {
        if self.over {
            return;
        }
        let hold = way.hold.unwrap_or(z.hold);
        let step = f64::from(crate::parts::semitones((pitch - z.root) * z.track) * z.rate / rate).clamp(0.0, 256.0);
        let len = (z.end - z.start) as f64;
        let (a, b) = if z.loops() { (z.repeat.0.max(z.start) - z.start, z.repeat.1 - z.start) } else { (0, z.end - z.start) };
        let (a, b) = (a as f64, b as f64);
        let looping = !way.backward && (hold == Hold::Loop || (hold == Hold::Sustain && held));
        let (gl, gr) = (z.gain * (1.0 - z.pan).min(1.0), z.gain * (1.0 + z.pan).min(1.0));
        if let Some(s) = &way.stretch {
            let speed = match s.length {
                Length::Times(n) => f64::from(z.rate / rate / n.max(0.01)),
                Length::Seconds(n) => len / f64::from(n.max(0.01) * rate),
            };
            let dt = 1.0 / (s.grain.max(0.002) * rate);
            let wide = 0.5 * s.smooth.clamp(0.02, 1.0);
            let place = |at: f64| z.start as f64 + if way.backward { (len - 1.0 - at).max(-1.0) } else { at };
            let start = self.at;
            let grains = self.grains.get_or_insert([Grain { at: start, t: 0.5 }, Grain { at: start, t: 0.0 }]);
            for (x, y) in l.iter_mut().zip(r) {
                for g in grains.iter_mut() {
                    // Two of them half a grain apart: together always at full level.
                    let level = ((0.25 - (g.t - 0.5).abs()) / wide + 0.5).clamp(0.0, 1.0);
                    if level > 0.0 && g.at < len && place(g.at) >= z.start as f64 {
                        let (p, q) = z.at(place(g.at));
                        *x += p * gl * level;
                        *y += q * gr * level;
                    }
                    g.at += step;
                    if looping && g.at >= b {
                        g.at = a + (g.at - a) % (b - a);
                    }
                    g.t += dt;
                    if g.t >= 1.0 {
                        *g = Grain { at: self.at, t: g.t - 1.0 };
                    }
                }
                self.at += speed;
                if looping && self.at >= b {
                    self.at = a + (self.at - a) % (b - a);
                } else if self.at >= len {
                    self.over = true;
                    return;
                }
            }
            return;
        }
        for (x, y) in l.iter_mut().zip(r) {
            let p = if way.backward { len - 1.0 - self.at } else { self.at }.max(0.0);
            let i = p as usize;
            let t = (p - i as f64) as f32;
            // The samples before and after, across the loop's seam.
            let frame = |k: isize| {
                let mut j = i as isize + k;
                if looping && !way.bounce && j >= b as isize {
                    j -= (b - a) as isize;
                }
                z.frame(z.start + j.max(0) as usize)
            };
            let (p0, p1, p2, p3) = (frame(-1), frame(0), frame(1), frame(2));
            *x += curve(t, p0.0, p1.0, p2.0, p3.0) * gl;
            *y += curve(t, p0.1, p1.1, p2.1, p3.1) * gr;
            if self.back {
                self.at -= step;
                if self.at <= a {
                    (self.at, self.back) = ((2.0 * a - self.at).min(b - 1.0), false);
                }
            } else {
                self.at += step;
                if looping && self.at >= b {
                    if way.bounce {
                        (self.at, self.back) = ((2.0 * b - self.at).max(a), true);
                    } else {
                        self.at = a + (self.at - a) % (b - a);
                    }
                } else if self.at >= len {
                    self.over = true;
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_name_carries_the_manuals_rules() {
        let r = rules("samplename_C4+KA3-F#4+V64-95+TG1+TY3+TF100+TO15");
        assert_eq!(r, Rules { root: Some(48), keys: Some((45, 54)), velocities: Some((64, 95)), group: 1, order: Order::Other, chance: Some(1.0) });
        assert_eq!(rules("Strings - C#5").root, Some(61));
        assert_eq!(rules("Strings-C4"), Rules::default());
        assert_eq!(rules("C4_Strings"), Rules::default());
    }

    fn wav(path: &Path, hz: f32) {
        let mut b = Vec::new();
        let x: Vec<f32> = (0..9600).flat_map(|i| [(i as f32 * hz * std::f32::consts::TAU / 48000.0).sin() * 0.5; 2]).collect();
        os_engine::wav::write_f32_stereo(&mut b, 48000, &x).unwrap();
        std::fs::write(path, b).unwrap();
    }

    #[test]
    fn a_folder_and_an_sfz_file_become_zones() {
        let dir = tempfile::tempdir().unwrap();
        let at = |n: &str| dir.path().join(n);
        for (name, hz) in [("pad_C5.wav", 261.6), ("pad_C6.wav", 523.3), ("pad_C5+V100-127.wav", 261.6)] {
            wav(&at(name), hz);
        }
        // A DirectWave program's recordings lie in the folder of its name.
        let bank = Bank::open(&format!("{}.dwp", dir.path().display())).unwrap();
        let z = &bank.programs[0].zones;
        assert_eq!(z.iter().map(|z| (z.root, z.keys, z.velocities)).collect::<Vec<_>>(), [(60.0, (0, 65), (100, 127)), (60.0, (0, 65), (0, 127)), (72.0, (66, 127), (0, 127))]);
        let text = "<control> default_path=\n<global> ampeg_release=0.5\n<group> lovel=64\n<region> sample=pad_C5.wav lokey=c4 hikey=70 pitch_keycenter=60 tune=-20 volume=-6 // one\n<region>sample=pad_C6.wav\nkey=72 lovel=0 loop_mode=one_shot seq_length=2 seq_position=2";
        std::fs::write(at("pad.sfz"), text).unwrap();
        let bank = Bank::open(at("pad.sfz").to_str().unwrap()).unwrap();
        let z = &bank.programs[0].zones;
        assert_eq!((z[0].keys, z[0].velocities, z[0].hold), ((60, 70), (64, 127), Hold::Off));
        assert!((z[0].root - 60.2).abs() < 1e-4 && (z[0].gain - 0.501).abs() < 0.01);
        assert_eq!((z[1].keys, z[1].hold, z[1].turn), ((72, 72), Hold::Shot, (1, 2)));
        // The second of two turns plays on every other note.
        let mut noise = Noise::new(1);
        let turns: Vec<usize> = (0..4).map(|n| bank.pick(0, 72, 0.8, n, &mut [0; 100], &mut noise).0).collect();
        assert_eq!(turns, [0, 1, 0, 1]);
        assert!(Bank::open(at("nothing.sfz").to_str().unwrap()).is_err());
    }

    #[test]
    fn a_group_never_repeats_itself() {
        let quiet = Arc::new(Sample::mono(48000, vec![0.0; 100]));
        let zone = |order| Zone { group: 3, order, ..Zone::of(quiet.clone(), 60.0) };
        let bank = |order| Bank { programs: vec![Program { name: String::new(), zones: vec![zone(order), zone(order), zone(order)] }] };
        let mut noise = Noise::new(9);
        let mut run = |order| {
            let (b, mut last) = (bank(order), [0; 100]);
            (0..60)
                .map(|n| {
                    let (count, at) = b.pick(0, 60, 0.8, n, &mut last, &mut noise);
                    assert_eq!(count, 1);
                    at[0]
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(run(Order::Cycle)[..6], [0, 1, 2, 0, 1, 2]);
        let other = run(Order::Other);
        assert!(other.windows(2).all(|w| w[0] != w[1]), "{other:?}");
        assert_eq!(run(Order::Random).into_iter().collect::<std::collections::BTreeSet<_>>().len(), 3);
    }

    #[test]
    fn a_stretched_recording_keeps_its_length_on_every_key() {
        let x: Vec<f32> = (0..24000).map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / 48000.0).sin()).collect();
        let z = Zone::whole(Arc::new(Sample::mono(48000, x)));
        for (key, length, frames) in [(72.0, Length::Times(1.0), 24000usize), (48.0, Length::Times(2.0), 48000), (60.0, Length::Seconds(0.25), 12000)] {
            let way = Way { hold: None, bounce: false, backward: false, from: 0.0, stretch: Some(Stretch { length, grain: 0.05, smooth: 0.5 }) };
            let mut p = Play::new(0, &z, &way);
            let (mut l, mut r) = (vec![0.0; 60000], vec![0.0; 60000]);
            p.add(&z, &way, key, true, 48000.0, &mut l, &mut r);
            let end = l.iter().rposition(|x| x.abs() > 1e-3).unwrap();
            assert!(p.done() && end.abs_diff(frames) < 1300, "{key}: {end}");
            let ups = l[..frames].windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count() as f32 * 48000.0 / frames as f32;
            let want = 440.0 * crate::parts::semitones(key - 60.0);
            assert!((ups / want - 1.0).abs() < 0.1, "{key}: {ups} for {want}");
        }
    }

    #[test]
    fn an_sfz_regions_filter_and_envelope_are_read_and_a_folder_of_folders_is_programs() {
        let dir = tempfile::tempdir().unwrap();
        for sub in ["b", "a"] {
            std::fs::create_dir(dir.path().join(sub)).unwrap();
            wav(&dir.path().join(sub).join("x_C5.wav"), 440.0);
        }
        let bank = Bank::open(dir.path().to_str().unwrap()).unwrap();
        assert_eq!(bank.programs.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        let text = "<region> sample=a/x_C5.wav cutoff=800 resonance=20 fil_type=hpf_2p fileg_decay=0.5 fileg_sustain=0 fileg_depth=2400 ampeg_attack=0.1 ampeg_sustain=50 group=3 off_by=3";
        std::fs::write(dir.path().join("x.sfz"), text).unwrap();
        let bank = Bank::open(dir.path().join("x.sfz").to_str().unwrap()).unwrap();
        let z = &bank.programs[0].zones[0];
        let f = z.filter.unwrap();
        assert_eq!((f.kind, f.hz, f.res, z.mute), (Pass::High, 800.0, 0.5, 3));
        assert_eq!(f.env.map(|e| (e.0.decay, e.0.sustain, e.1)), Some((0.5, 0.0, 2400.0)));
        assert_eq!(z.amp.map(|a| (a.attack, a.sustain)), Some((0.1, 0.5)));
    }
}
