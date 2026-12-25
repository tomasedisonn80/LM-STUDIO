// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Plays every factory preset once and measures it: an instrument's with a note (drums: with the keys of a kit), an
//! effect's with a short piece of music through it.

use std::f64::consts::TAU;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use os_model::{Clip, ClipSource, Note, Project};
use os_session::{library, presets};

use crate::compare::{Audio, db, fft, peak, rms};
use crate::lab::{self, Lab};
use crate::player::{Player, RATE, press};

/// How long the note or the music lasts, and how long the preset is listened to, in seconds.
const HELD: f64 = 2.0;
const HEARD: f64 = 12.0;
/// The bands and the moments of [`Sound::shape`].
const BANDS: usize = 20;
const MOMENTS: [f64; 7] = [0.0, 0.1, 0.3, 0.7, 1.3, 2.0, 3.0];

pub struct Sound {
    pub plugin: &'static str,
    pub category: &'static str,
    pub name: String,
    pub instrument: bool,
    /// The keys played, one after another when it is a kit.
    pub keys: Vec<u8>,
    /// The loudest 0.4 s, in dB rms.
    pub loud: f64,
    /// The highest peak, in dB of full scale.
    pub peak: f64,
    /// The last second, long after the note or the music ended, in dB rms.
    pub rest: f64,
    /// How far the pitch is from the key played, whatever its octave, in cents. `None` when it has no clear pitch.
    pub cents: Option<f64>,
    /// How much stronger its strongest partial is than the key itself, its octaves and their fifths, in dB: the
    /// ear follows a partial that stands far over those.
    pub over: f64,
    /// The level of each band at each moment, in dB: what two presets that sound the same share.
    pub shape: Vec<f64>,
    /// Every sixteenth sample of the first four seconds, left then right.
    trace: Vec<f32>,
    /// A sound that is not a number, or could not be played: why.
    pub error: Option<String>,
}

impl Sound {
    pub fn title(&self) -> String {
        [self.plugin, self.category, &self.name].iter().filter(|p| !p.is_empty()).copied().collect::<Vec<_>>().join("/")
    }

    /// Whether the other preset gives the same sound: to the sample, or, for one that starts at random, at every
    /// moment and in every band within 0.3 dB.
    pub fn same(&self, other: &Sound) -> bool {
        let off = self.trace.iter().zip(&other.trace).fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
        let heard: Vec<f64> = self.shape.iter().zip(&other.shape).filter(|(a, b)| a.max(**b) > -60.0).map(|(a, b)| (a - b).abs()).collect();
        let apart = heard.iter().sum::<f64>() / heard.len().max(1) as f64;
        self.plugin == other.plugin && (off < 1e-4 || (self.instrument && apart < 0.3))
    }
}

/// Every factory preset, measured once per run.
pub fn all(lab: &Lab) -> Result<&'static [Sound], String> {
    static ALL: OnceLock<Result<Vec<Sound>, String>> = OnceLock::new();
    ALL.get_or_init(|| measure(lab)).as_deref().map_err(Clone::clone)
}

fn measure(lab: &Lab) -> Result<Vec<Sound>, String> {
    // Something for Lemon Sampler to play: a struck C5 with overtones that still sounds when the note ends.
    let sample = lab.sample("preset-tone", crate::lab::RATE as usize * 3, |t| {
        let v = (1..=8).map(|k| (TAU * 261.626 * f64::from(k) * t).sin() / f64::from(k)).sum::<f64>() * 0.5 * (t * 200.0).min(1.0) * (-t).exp();
        (v as f32, v as f32)
    })?;
    let jobs = presets::factory_files();
    let next = AtomicUsize::new(0);
    let done = Mutex::new(Vec::new());
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                while let Some((plugin, category, path)) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let sound = listen(plugin, category, path, &sample);
                    done.lock().unwrap().push(sound);
                }
            });
        }
    });
    let mut all = done.into_inner().unwrap();
    all.sort_by_key(Sound::title);
    Ok(all)
}

/// The keys a preset is meant for: low ones for a bass, the drums of a kit one after another.
fn keys(plugin: &str, category: &str) -> Vec<u8> {
    match (plugin, category) {
        ("Lemon Drumhead", "Loops") => vec![84],
        ("Lemon Drumhead", _) => (36..52).collect(),
        // Lemon Trio's basses have their octave in the oscillators.
        (p, "Bass") if p != "Lemon Trio" => vec![36],
        _ => vec![60],
    }
}

fn listen(plugin: &'static str, category: &'static str, path: &std::path::Path, sample: &str) -> Sound {
    let mut sound = Sound {
        plugin,
        category,
        name: presets::shown_name(path),
        instrument: false,
        keys: keys(plugin, category),
        loud: 0.0,
        peak: 0.0,
        rest: 0.0,
        cents: None,
        over: 0.0,
        shape: Vec::new(),
        trace: Vec::new(),
        error: None,
    };
    let player = match Player::preset(plugin, path, sample) {
        Ok(p) => p,
        Err(e) => return Sound { error: Some(e), ..sound },
    };
    sound.instrument = player.is_instrument();
    let audio = if sound.instrument {
        let each = HELD / sound.keys.len() as f64;
        let notes: Vec<_> = sound.keys.iter().enumerate().map(|(i, &k)| press(k, i as f64 * each, (i as f64 + 0.95) * each)).collect();
        player.play(&notes, HEARD)
    } else {
        player.through(HEARD, music)
    };
    if audio.left.iter().chain(&audio.right).any(|v| !v.is_finite()) {
        return Sound { error: Some("sends something that is not a number".into()), ..sound };
    }
    let level = |from: f64, to: f64| (rms(audio.left_between(from, to)).powi(2) + rms(audio.right_between(from, to)).powi(2)) / 2.0;
    let loudest = (0..(HELD * 10.0) as usize + 10).map(|i| i as f64 / 10.0).max_by(|a, b| level(*a, a + 0.4).total_cmp(&level(*b, b + 0.4))).unwrap_or(0.0);
    sound.loud = db(level(loudest, loudest + 0.4).sqrt());
    sound.peak = db(peak(&audio.left).max(peak(&audio.right)));
    sound.rest = db(level(HEARD - 1.0, HEARD).sqrt());
    if sound.instrument && sound.keys.len() == 1 {
        (sound.cents, sound.over) = cents(&audio, loudest, sound.keys[0]);
    }
    sound.shape = shape(&audio);
    sound.trace = [&audio.left, &audio.right].into_iter().flat_map(|c| c.iter().take(RATE as usize * 4).step_by(16)).copied().collect();
    sound
}

/// A chord, a bass note and a drum, twice: something for every kind of effect.
fn music(t: f64) -> (f32, f32) {
    if t >= HELD {
        return (0.0, 0.0);
    }
    let tone = |hz: f64, n: u32| (1..=n).map(|k| (TAU * hz * f64::from(k) * t).sin() / f64::from(k)).sum::<f64>();
    let beat = t % 0.5;
    let drum = (TAU * (50.0 * beat + 6.0 * (1.0 - (-beat * 30.0).exp()))).sin() * (-beat * 9.0).exp();
    // A hiss that is the same each time.
    let hiss = ((t * 48000.0).floor() * 12.9898).sin() * 43758.547;
    let hat = (hiss - hiss.floor() - 0.5) * (-((t + 0.25) % 0.5) * 40.0).exp();
    let (l, r) = (tone(220.0, 12) + tone(330.0, 8), tone(277.18, 10) + tone(330.0, 8));
    let both = drum * 0.35 + tone(55.0, 6) * 0.12 + hat * 0.25;
    ((both + l * 0.07) as f32, (both + r * 0.07) as f32)
}

/// How far from the key the sound is. The partials of the key's own pitch are looked for in the spectrum, then those of
/// every pitch up to a half octave away: a sound is as far off as the pitch that fits it best, unless the key's own
/// (within 15 cents) fits nearly as well, as in a chord or a bell. `None` when no pitch stands out. Then how
/// far the strongest partial stands over the key, its octaves and their fifths, in dB.
fn cents(audio: &Audio, from: f64, key: u8) -> (Option<f64>, f64) {
    let take = |x: &[f32]| x.iter().copied().chain(std::iter::repeat(0.0)).take(65536).collect::<Vec<f32>>();
    let from = from.min(HELD - 0.6).max(0.05);
    let (l, r) = (spectrum(&take(audio.left_between(from, from + 0.6))), spectrum(&take(audio.right_between(from, from + 0.6))));
    let level: Vec<f64> = l.iter().zip(&r).map(|(l, r)| f64::from(l.hypot(*r))).collect();
    let bin = f64::from(RATE) / 65536.0;
    let hz = 440.0 * 2f64.powf((f64::from(key) - 69.0) / 12.0);
    let fits = |cents: i32| {
        let f = hz * 2f64.powf(f64::from(cents) / 1200.0) / bin;
        (1..=12).map(|k| level.get((f * f64::from(k)).round() as usize).copied().unwrap_or(0.0)).sum::<f64>()
    };
    let scores: Vec<(i32, f64)> = (-600..600).map(|c| (c, fits(c))).collect();
    let Some(best) = scores.iter().copied().max_by(|a, b| a.1.total_cmp(&b.1)) else { return (None, 0.0) };
    let mean = scores.iter().map(|s| s.1).sum::<f64>() / scores.len() as f64;
    if best.1 < 3.0 * mean {
        return (None, 0.0);
    }
    let own = scores.iter().copied().filter(|(c, _)| c.abs() <= 15).max_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or(best);
    let near = |f: f64| level[(f * 0.985 / bin) as usize..=(f * 1.015 / bin) as usize + 1].iter().copied().fold(1e-9, f64::max);
    let low = [0.125, 0.25, 0.5, 1.0, 2.0, 3.0, 4.0, 6.0, 8.0, 16.0].into_iter().map(|k| near(hz * k)).fold(0.0, f64::max);
    (Some(f64::from(if own.1 > 0.6 * best.1 { own.0 } else { best.0 })), db(level.iter().copied().skip((30.0 / bin) as usize).fold(0.0, f64::max) / low))
}

fn shape(audio: &Audio) -> Vec<f64> {
    let mut out = Vec::new();
    for at in MOMENTS {
        for channel in [audio.left_between(at, at + 0.17), audio.right_between(at, at + 0.17)] {
            let x: Vec<f32> = channel.iter().copied().chain(std::iter::repeat(0.0)).take(8192).collect();
            let spectrum = spectrum(&x);
            for b in 0..BANDS {
                let edge = |b: usize| 30.0 * (18000.0f64 / 30.0).powf(b as f64 / BANDS as f64);
                let bin = |hz: f64| (hz * x.len() as f64 / f64::from(RATE)) as usize;
                let (lo, hi) = (bin(edge(b)), bin(edge(b + 1)).max(bin(edge(b)) + 1));
                out.push(db(rms(&spectrum[lo..hi])).max(-80.0));
            }
        }
    }
    out
}

/// The magnitudes of the bins of `x`, whose length is a power of two.
fn spectrum(x: &[f32]) -> Vec<f32> {
    let n = x.len() as f64;
    let mut re: Vec<f64> = x.iter().enumerate().map(|(i, &v)| f64::from(v) * (0.5 - 0.5 * (TAU * i as f64 / n).cos()) * 4.0 / n).collect();
    let mut im = vec![0.0; x.len()];
    fft(&mut re, &mut im);
    re.iter().zip(&im).take(x.len() / 2).map(|(r, i)| r.hypot(*i) as f32).collect()
}

/// Prints how every preset sounds.
pub fn run(lab: &Lab) -> Result<bool, String> {
    for s in all(lab)? {
        let cents = s.cents.map_or("-".into(), |c| format!("{c:.0}"));
        println!("{}\t{:.1}\t{:.1}\t{:.1}\t{cents}\t{:.0}\t{}", s.title(), s.loud, s.peak, s.rest, s.over, s.error.as_deref().unwrap_or(""));
    }
    for (a, b) in copies(all(lab)?) {
        println!("{} = {}", a.title(), b.title());
    }
    for s in songs(lab)? {
        println!("{}\tloud {:.1}\tpeak {:.1}\tend {:.1}\tgap {:.1} s\t{}", s.name, s.loud, s.peak, s.end, s.gap, s.parts.iter().map(|(n, l)| format!("{n} {l:.0}")).collect::<Vec<_>>().join(", "));
    }
    Ok(true)
}

/// The pairs that give the same sound.
pub fn copies(sounds: &[Sound]) -> Vec<(&Sound, &Sound)> {
    sounds.iter().enumerate().flat_map(|(i, a)| sounds[i + 1..].iter().filter(move |b| a.same(b)).map(move |b| (a, b))).collect()
}

/// A demo project, or a template with a short phrase on every channel.
pub struct Song {
    pub name: String,
    pub demo: bool,
    /// The loudest three seconds, in dB rms, and the highest peak.
    pub loud: f64,
    pub peak: f64,
    /// The last half second, in dB rms.
    pub end: f64,
    /// The longest silence before the last sound, in seconds.
    pub gap: f64,
    /// Each channel by itself: its name and its peak in dB.
    pub parts: Vec<(String, f64)>,
}

/// The starter library's demos and templates, rendered once per run with a library made for it.
pub fn songs(lab: &Lab) -> Result<&'static [Song], String> {
    static SONGS: OnceLock<Result<Vec<Song>, String>> = OnceLock::new();
    SONGS.get_or_init(|| render_songs(lab)).as_deref().map_err(Clone::clone)
}

fn render_songs(lab: &Lab) -> Result<Vec<Song>, String> {
    let dir = lab.folder("library")?;
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    library::install(&dir, threads)?;
    let root = dir.join(library::FOLDER);
    let demos = library::songs::DEMOS.iter().map(|d| (d.name, true, (d.make)(&root)));
    let templates = library::songs::TEMPLATES.iter().map(|t| (t.name, false, phrased((t.make)(&root))));
    let songs: Vec<(&str, bool, Project)> = demos.chain(templates).collect();
    // The whole song (no channel), then each channel by itself.
    let jobs: Vec<(usize, Option<usize>)> =
        songs.iter().enumerate().flat_map(|(s, (_, _, p))| std::iter::once((s, None)).chain((0..p.channels.len()).map(move |c| (s, Some(c))))).collect();
    let next = AtomicUsize::new(0);
    let done = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                while let Some(&(s, only)) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let mut p = songs[s].2.clone();
                    if let Some(only) = only {
                        p.patterns.iter_mut().for_each(|pattern| pattern.notes.retain(|n| usize::from(n.channel) == only));
                    }
                    let file = dir.join(format!("{s}-{}.flp", only.map_or("all".into(), |c| c.to_string())));
                    let audio = lab::project_file(&p).and_then(|b| std::fs::write(&file, b).map_err(|e| e.to_string())).and_then(|()| lab::export(&file, &file.with_extension("wav"), lab::RATE));
                    let _ = std::fs::remove_file(file.with_extension("wav"));
                    done.lock().unwrap().push(((s, only), audio));
                }
            });
        }
    });
    let mut done = done.into_inner().unwrap();
    done.sort_by_key(|(job, _)| *job);
    let mut out: Vec<Song> = Vec::new();
    for ((s, only), audio) in done {
        let (name, demo, project) = &songs[s];
        let audio = audio.map_err(|e| format!("{name}: {e}"))?;
        let top = db(peak(&audio.left).max(peak(&audio.right)));
        if let Some(c) = only {
            let part = project.channels[c].name.clone().unwrap_or_default();
            out.last_mut().ok_or("no song before its channels")?.parts.push((part, top));
            continue;
        }
        let half = audio.rate as usize / 2;
        let halves: Vec<f64> = audio.left.chunks(half).zip(audio.right.chunks(half)).map(|(l, r)| ((rms(l).powi(2) + rms(r).powi(2)) / 2.0).sqrt()).collect();
        let loud = halves.windows(6).map(|w| (w.iter().map(|x| x * x).sum::<f64>() / 6.0).sqrt()).fold(0.0, f64::max);
        let sounding: Vec<usize> = (0..halves.len()).filter(|&i| db(halves[i]) > -60.0).collect();
        let gap = sounding.windows(2).map(|w| w[1] - w[0] - 1).max().unwrap_or(halves.len());
        out.push(Song { name: name.to_string(), demo: *demo, loud: db(loud), peak: top, end: db(halves.last().copied().unwrap_or(0.0)), gap: gap as f64 / 2.0, parts: Vec::new() });
    }
    Ok(out)
}

/// A template with two bars on every channel: a low key, the middle one and one above, so that drums, basses and
/// leads all have one of theirs.
fn phrased(mut p: Project) -> Project {
    let step = u32::from(p.ppq) / 4;
    p.patterns.truncate(1);
    if let Some(pattern) = p.patterns.first_mut() {
        pattern.notes = [36, 48, 60, 67].iter().zip(0..).flat_map(|(&key, at)| p.channels.iter().map(move |c| Note { length: step * 6, key, ..Note::step(c.index, at * step * 8) })).collect();
        pattern.length = Some(step * 32);
        let mut clip = Clip::new(0, step * 32, 0, ClipSource::Pattern(pattern.number));
        clip.set_id(1);
        p.arrangements[0].clips = vec![clip];
    }
    p.song_mode = Some(true);
    p
}
