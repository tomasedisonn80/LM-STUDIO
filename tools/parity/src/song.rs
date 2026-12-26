// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! A heavy song as people make them: drums, twelve synths with factory presets, eight audio clips, a mixer with
//! effects on every track, two send effects, a mastering chain and automation. It plays in real time through the app's
//! own playback on a simulated sound device ([`os_session::device::sim`]), which counts the dropouts, at the usual
//! buffer sizes and with and without the mixing threads. Then it keeps playing while it is edited.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

use os_engine::PlayMode;
use os_engine::parallel;
use os_model::target;
use os_session::control::command::{Command, NoteIn, PointIn};
use os_session::control::{By, apply_in};
use os_session::device::sim;
use os_session::project_io::{host_tick, save};
use os_session::session::Session;
use os_session::{history, mix_threads, presets};

use crate::lab::Lab;
use crate::load::{self, RATE, held, lost, reopened, settle};

const BEAT: u32 = 96;
const BAR: u32 = 4 * BEAT;
pub const BARS: u32 = 32;
/// The buffer sizes people choose.
const BUFFERS: [u32; 5] = [64, 128, 256, 512, 1024];

const SYNTHS: [(&str, &str, Part); 12] = [
    ("Kumquat", "Bass", Part::Bass),
    ("Smith", "Bass", Part::Bass),
    ("Lemon Saw", "Leads", Part::Lead),
    ("Lemon Six", "Pads", Part::Chords),
    ("Smith", "Plucks", Part::Arp),
    ("Kumquat", "Bells", Part::Arp),
    ("Lemon Morph", "Pads", Part::Chords),
    ("Lemon Prism", "Keys", Part::Chords),
    ("Lemon Matrix", "Leads", Part::Lead),
    ("Lemon FM", "Keys", Part::Chords),
    ("Lemon Trio", "Strings and pads", Part::Chords),
    ("Lemon String", "Guitars", Part::Arp),
];
const DRUMS: [&str; 6] = ["kick", "snare", "hat", "clap", "tom", "ride"];
const CLIPS: usize = 8;
const REVERB: usize = DRUMS.len() + SYNTHS.len() + CLIPS + 1;
const DELAY: usize = REVERB + 1;

#[derive(Clone, Copy)]
enum Part {
    Bass,
    Lead,
    Chords,
    Arp,
}

impl Part {
    /// Its notes in bar `bar`: position in the bar, length and key.
    fn notes(self, bar: u32) -> Vec<(u32, u32, u16)> {
        let root = [0u16, 5, 7, 3][(bar % 4) as usize];
        match self {
            Part::Bass => (0..8).map(|k| (k * BEAT / 2, BEAT * 3 / 8, 36 + root)).collect(),
            Part::Lead => [0u16, 7, 12, 10, 7, 3].iter().zip([0, 1, 2, 4, 5, 6]).map(|(k, at)| (at * BEAT / 2, BEAT / 2, 60 + root + k)).collect(),
            Part::Chords => [0u16, 3, 7, 10].iter().map(|k| (0, BAR - BEAT / 8, 48 + root + k)).collect(),
            Part::Arp => (0..16).map(|k| (k * BEAT / 4, BEAT / 4, 60 + root + [0u16, 3, 7, 12][(k % 4) as usize])).collect(),
        }
    }
}

fn note(channel: u32, position: u32, length: u32, key: u16) -> NoteIn {
    serde_json::from_value(serde_json::json!({ "channel": channel, "position": position, "length": length, "key": key })).expect("a note")
}

fn point(beat: f64, value: f64) -> PointIn {
    PointIn { beat, value, tension: None, mode: None, flag: None, id: None }
}

/// Runs a command and gives the id it names as `what`.
fn made(s: &mut Session, c: Command, what: &str) -> Result<u32, String> {
    let done = c.apply(s)?;
    s.control.settle(s.project.get_mut());
    done.result[what].as_u64().map(|v| v as u32).ok_or_else(|| format!("no {what} in {}", done.result))
}

fn channel(name: &str, plugin: Option<&str>, sample: Option<String>, track: Option<u32>, automates: Option<(u32, Vec<PointIn>)>) -> Command {
    let kind = automates.as_ref().map(|_| "automation".to_string());
    let (target, points) = automates.map_or((None, Vec::new()), |(t, p)| (Some(t), p));
    Command::AddChannel { name: Some(name.into()), plugin: plugin.map(Into::into), sample, track, kind, color: None, target, points, children: Vec::new(), state: None }
}

fn drum(lab: &Lab, name: &str) -> Result<String, String> {
    let frames = RATE as usize / if name == "ride" { 1 } else { 3 };
    let hiss = |t: f64| ((t * 91_234.567).sin() * 43_758.545).fract();
    lab.sample(&format!("song-{name}"), frames, |t| {
        let v = match name {
            "kick" => (std::f64::consts::TAU * (50.0 * t + 4.0 * (1.0 - (-t * 30.0).exp()))).sin() * (-t * 12.0).exp(),
            "tom" => (std::f64::consts::TAU * 110.0 * t).sin() * (-t * 10.0).exp(),
            "snare" => (hiss(t) * 0.7 + (std::f64::consts::TAU * 190.0 * t).sin() * 0.4) * (-t * 18.0).exp(),
            "ride" => hiss(t) * 0.4 * (-t * 4.0).exp(),
            _ => hiss(t) * 0.6 * (-t * 35.0).exp(),
        } as f32;
        (v, v)
    })
}

/// Eight bars of something like a voice or a guitar.
fn recording(lab: &Lab, k: usize) -> Result<String, String> {
    let hz = 110.0 * (1.0 + k as f64 / 4.0);
    lab.sample(&format!("song-clip-{k}"), RATE as usize * 16, |t| {
        let tone: f64 = (1..6).map(|h| (std::f64::consts::TAU * hz * f64::from(h) * t).sin() / f64::from(h)).sum();
        let v = tone * 0.25 * (0.6 + 0.4 * (std::f64::consts::TAU * 1.5 * t).sin());
        ((v * 0.9) as f32, v as f32)
    })
}

/// The song: 28 mixer tracks and the master.
pub fn song(lab: &Lab) -> Result<Session, String> {
    let mut s = load::session(DELAY as u16);
    let ids: Vec<u32> = s.project.mixer.iter().map(|t| t.id.0).collect();
    let s = &mut s;
    let pattern = s.project.patterns[0].id.0;
    let mut notes = Vec::new();
    let mut effect = |s: &mut Session, track: usize, slot: u8, name: &str| {
        Command::AddEffect { track: ids[track], slot: Some(slot), plugin: name.into() }.apply(s).map(|_| ()).map_err(|e| format!("{name}: {e}"))
    };
    let mut track = 0;
    for name in DRUMS {
        track += 1;
        let c = made(s, channel(name, None, Some(drum(lab, name)?), Some(ids[track]), None), "channel")?;
        let steps: &[u32] = match name {
            "kick" => &[0, 4, 8, 12],
            "snare" | "clap" => &[4, 12],
            "hat" => &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
            "tom" => &[13, 14, 15],
            _ => &[0, 4, 8, 12],
        };
        for bar in 0..BARS {
            notes.extend(steps.iter().map(|k| note(c, bar * BAR + k * BEAT / 4, 0, 60)));
        }
        effect(s, track, 0, "Lemon Parametric EQ")?;
        effect(s, track, 1, "Lemon Compressor")?;
    }
    let mut keyed = Vec::new();
    for (k, (name, category, part)) in SYNTHS.into_iter().enumerate() {
        track += 1;
        let c = made(s, channel(name, Some(name), None, Some(ids[track]), None), "channel").map_err(|e| format!("{name}: {e}"))?;
        keyed.push((c, name, category, k));
        for bar in 0..BARS {
            notes.extend(part.notes(bar).into_iter().map(|(at, length, key)| note(c, bar * BAR + at, length, key)));
        }
        effect(s, track, 0, "Lemon Parametric EQ")?;
        effect(s, track, 1, if k % 2 == 0 { "Lemon Compressor" } else { "Lemon Chorus" })?;
        effect(s, track, 2, if k % 3 == 0 { "Lemon Stereo Enhancer" } else { "Lemon Filter" })?;
    }
    for k in 0..CLIPS {
        track += 1;
        let path = recording(lab, k)?;
        let add = Command::AddAudioClip { path, track: 2 + k as u16, position: 0, mixer: Some(ids[track]) };
        let c = made(s, add, "channel")?;
        for part in 1..BARS / 8 {
            Command::AddClip { track: 2 + k as u16, position: part * 8 * BAR, length: Some(8 * BAR), pattern: None, channel: Some(c) }.apply(s)?;
        }
        effect(s, track, 0, "Lemon Parametric EQ")?;
        effect(s, track, 1, "Lemon Compressor")?;
        effect(s, track, 2, "Lemon Fast Distortion")?;
    }
    effect(s, REVERB, 0, "Lemon Reverb")?;
    effect(s, DELAY, 0, "Lemon Delay")?;
    for (slot, name) in ["Lemon Parametric EQ", "Lemon Multiband Compressor", "Lemon Soft Clipper", "Lemon Limiter"].into_iter().enumerate() {
        effect(s, 0, slot as u8, name)?;
    }
    for t in DRUMS.len()..REVERB {
        for (to, level) in [(REVERB, 0.3), (DELAY, 0.2)] {
            Command::SetSend { from: ids[t], to: ids[to], level: Some(level) }.apply(s)?;
        }
    }
    for t in 1..REVERB {
let set = serde_json::json!({ "op": "set_track", "track": ids[t], "volume": 0.35, "pan": (t % 5) as f64 / 5.0 - 0.4 });
        serde_json::from_value::<Command>(set).map_err(|e| e.to_string())?.apply(s)?;
    }
    Command::SetNotes { pattern, channel: None, notes }.apply(s)?;
    let length = BARS * BAR;
    s.project.get_mut().patterns[0].length = Some(length);
    Command::AddClip { track: 1, position: 0, length: Some(length), pattern: Some(pattern), channel: None }.apply(s)?;
    // Levels, sends and settings of effects that move all along.
    let synth = |k: usize| (DRUMS.len() + 1 + k) as u16;
    let targets = [
        target::mixer(synth(2), target::MIXER_VOLUME),
        target::mixer(synth(3), target::MIXER_PAN),
        target::slot(synth(3), 1, target::SLOT_MIX),
        target::slot_param(synth(1), 2, 0),
        target::slot_param(synth(4), 2, 0),
        target::slot_param(synth(7), 2, 0),
        target::slot_param(0, 0, 0),
        target::mixer(synth(6), target::MIXER_VOLUME),
        target::send(synth(5), REVERB as u16),
        target::slot(synth(8), 1, target::SLOT_MIX),
    ];
    for (k, t) in targets.into_iter().enumerate() {
        let points = (0..=BARS / 2).map(|b| point(f64::from(b) * 8.0, if b % 2 == 0 { 0.3 } else { 0.7 })).collect();
        let c = made(s, channel(&format!("automation {k}"), None, None, None, Some((t, points))), "channel")?;
        Command::AddClip { track: 2 + (CLIPS + k) as u16, position: 0, length: Some(length), pattern: None, channel: Some(c) }.apply(s)?;
    }
    settle(s)?;
    for (c, name, category, k) in keyed {
        let row = s.project.channels.iter().position(|ch| ch.id.0 == c).ok_or("a channel is gone")?;
        let list: Vec<_> = presets::factory_by_category(name).into_iter().filter(|p| p.0 == category).collect();
        let path = &list.get(k % list.len().max(1)).ok_or_else(|| format!("{name} has no {category}"))?.1;
        let said = presets::load_with(s, row, path, false).unwrap_or_default();
        if !said.starts_with("Preset: ") {
            return Err(format!("{name}: {said}"));
        }
    }
    settle(s)?;
    s.control.settle(s.project.get_mut());
    if !s.plugins.not_found.is_empty() {
        return Err(format!("not found: {}", s.plugins.not_found.join(", ")));
    }
    let slots = s.project.mixer.iter().flat_map(|t| &t.slots).flatten().count();
    let running = s.plugins.effects().len();
    if slots != running {
        return Err(format!("{running} effects run of {slots}"));
    }
    Ok(std::mem::replace(s, load::session(1)))
}

/// Seconds each thread of the program has run, by its number, with its name.
fn threads() -> BTreeMap<u32, (String, f64)> {
    let mut all = BTreeMap::new();
    for t in std::fs::read_dir("/proc/self/task").into_iter().flatten().flatten() {
        let Some(id) = t.file_name().to_str().and_then(|n| n.parse().ok()) else { continue };
        let read = |f: &str| std::fs::read_to_string(t.path().join(f)).unwrap_or_default();
        // Nanoseconds on a processor come first.
        let ran = read("schedstat").split(' ').next().and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0) / 1e9;
        all.insert(id, (read("comm").trim().to_string(), ran));
    }
    all
}

/// Megabytes of memory in use (0 where the system does not say).
fn memory() -> f64 {
    let pages = std::fs::read_to_string("/proc/self/statm").ok().and_then(|s| s.split(' ').nth(1)?.parse::<f64>().ok());
    pages.unwrap_or(0.0) * 4096.0 / 1e6
}

/// How the song went for a while.
struct Heard {
    /// Blocks that came empty because the song was not ready, that the device missed by itself, and those heard.
    late: u64,
    device: u64,
    heard: u64,
    load: f64,
    worst: f64,
    /// The share of a core each thread that did much used, the busiest first.
    cores: Vec<(String, f64)>,
    /// The longest time the playing position stood still.
    stall: Duration,
}

/// Keeps the playing song company for `time`: `each` runs every few milliseconds as the window's frames do.
fn listen(s: &mut Session, time: Duration, mut each: impl FnMut(&mut Session, Duration) -> Result<(), String>) -> Result<Heard, String> {
    let (drops, before) = (s.transport.drops(), threads());
    let start = Instant::now();
    let (mut loads, mut last, mut moved, mut stall) = (Vec::new(), s.transport.tick(), Instant::now(), Duration::ZERO);
    while start.elapsed() < time {
        host_tick(s);
        each(s, start.elapsed())?;
        loads.push(f64::from(s.transport.load()));
        let now = s.transport.tick();
        if now != last {
            (last, moved) = (now, Instant::now());
        }
        stall = stall.max(moved.elapsed());
        if stall > Duration::from_secs(10) {
            return Err(format!("the song stands still at tick {last}"));
        }
        std::thread::sleep(Duration::from_millis(8));
    }
    let seconds = start.elapsed().as_secs_f64();
    let after = s.transport.drops();
    let mut cores: Vec<_> = threads().into_iter().map(|(id, (name, ran))| (name, (ran - before.get(&id).map_or(0.0, |b| b.1)) / seconds)).filter(|c| c.1 > 0.01).collect();
    cores.sort_by(|a, b| b.1.total_cmp(&a.1));
    Ok(Heard {
        late: after.feeder - drops.feeder,
        device: after.device - drops.device,
        heard: after.heard - drops.heard,
        load: loads.iter().sum::<f64>() / loads.len().max(1) as f64,
        worst: loads.iter().fold(0.0, |m, v| m.max(*v)),
        cores,
        stall,
    })
}

fn start(s: &mut Session, block: u32) {
    sim::set(Some(sim::Config { block, rate: RATE }));
    s.transport.reopen();
    let project = os_session::edit::rack::play_project_in(s);
    s.transport.set_loop(Some((0, BARS * BAR)));
    s.transport.play(&project, PlayMode::Song, 0.0);
}

/// Plays the song for `seconds` at each buffer size, and at one of them on a single thread; false when it breaks up
/// at a buffer of 256 or more.
pub fn run(lab: &Lab, out: &Path, seconds: u64) -> Result<bool, String> {
    sim::set(Some(sim::STANDARD));
    let time = Duration::from_secs(seconds);
    let begin = Instant::now();
    let mut made = song(lab)?;
    let (mut s, saving, opening) = reopened(&mut made, &out.join("song.lemon"))?;
    let (channels, tracks, plugins) = (s.project.channels.len(), s.project.mixer.len() - 1, s.plugins.hosted.len());
    println!("{channels} channels, {tracks} mixer tracks, {plugins} plugins: made in {:.1} s, saved in {:.2} s, opened in {:.2} s", begin.elapsed().as_secs_f64(), saving.as_secs_f64(), opening.as_secs_f64());
    let mut good = true;
    for l in lost(&held(&made), &held(&s), false) {
        println!("LOST {l}");
        good = false;
    }
    drop(made);
    let p = load::play(&s);
    println!("one thread, as fast as it goes: {:.0} % of a core on average, peak {:.2}", p.mean() * 100.0, p.peak);
    for (name, cost) in p.costs.iter().take(10) {
        println!("  {:5.1} % {name}", cost * 100.0);
    }
    for spread in [false, true] {
        if spread {
            mix_threads::start(&s.settings);
        }
        println!("{}", if spread { format!("with {} mixing threads:", parallel::default_workers(mix_threads::physical_cores())) } else { "without mixing threads:".into() });
        for block in BUFFERS {
            start(&mut s, block);
            listen(&mut s, Duration::from_millis(1500), |_, _| Ok(()))?;
            let h = listen(&mut s, time, |_, _| Ok(()))?;
            let cores: Vec<String> = h.cores.iter().take(5).map(|(n, c)| format!("{n} {:.0} %", c * 100.0)).collect();
            println!("  {block:4} frames: {} dropouts heard ({} late, {} the device's), load {:.0} %, at most {:.0} %; {}", h.heard, h.late, h.device, h.load * 100.0, h.worst * 100.0, cores.join(", "));
            good &= !spread || block < 256 || h.heard == 0;
            s.transport.stop();
        }
    }
    Ok(good)
}

/// Plays the song for `seconds` while it is edited, undone and saved; false when it stops, breaks up often or keeps
/// taking more memory.
pub fn edited(lab: &Lab, out: &Path, seconds: u64) -> Result<bool, String> {
    sim::set(Some(sim::STANDARD));
    let mut s = song(lab)?;
    mix_threads::start(&s.settings);
    start(&mut s, sim::STANDARD.block);
    let ids: Vec<u32> = s.project.mixer.iter().map(|t| t.id.0).collect();
    let notes: Vec<u32> = s.project.channels.iter().take(DRUMS.len() + SYNTHS.len()).map(|c| c.id.0).collect();
    let pattern = s.project.patterns[0].id.0;
    let mut x = 0x2545_f491u32;
    let mut rand = move |n: u32| {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x % n
    };
    let (mut next, mut edits, mut saves, mut minute) = (Duration::from_secs(2), 0u32, 0, 0);
    let (mut slowest, mut sizes) = ((Duration::ZERO, String::new()), Vec::new());
    let mut each = |s: &mut Session, at: Duration| -> Result<(), String> {
        if at.as_secs() / 30 >= minute {
            minute += 1;
            sizes.push(memory());
            println!("  {:4} s: {:.0} MB, {edits} edits, {} dropouts heard so far", at.as_secs(), memory(), s.transport.heard_dropouts());
        }
        if at < next {
            return Ok(());
        }
        next = at + Duration::from_millis(150);
        edits += 1;
        let track = ids[1 + rand(26) as usize];
        let begin = Instant::now();
        let one = |s: &mut Session, c: Command| apply_in(s, &By::User, None, vec![c]).map(|_| ());
        let kind = rand(20);
        let what = match kind {
            0..=4 => {
                let n = note(notes[rand(18) as usize], rand(BARS * 16) * BEAT / 4, BEAT / 2, 48 + rand(24) as u16);
                one(s, Command::AddNotes { pattern, notes: vec![n] })?;
                "add a note"
            }
            5..=8 => {
                let set = serde_json::json!({ "op": "set_track", "track": track, "volume": 0.2 + f64::from(rand(100)) / 400.0 });
                one(s, serde_json::from_value(set).map_err(|e| e.to_string())?)?;
                "turn a fader"
            }
            9..=10 => {
                let plugin = ["Lemon Phaser", "Lemon Flanger", "Lemon Delay", "Lemon Reverb", "Lemon Overdrive"][rand(5) as usize];
                // The slot is taken: the edit is refused, as in the app.
                let _ = one(s, Command::AddEffect { track, slot: Some(5 + rand(3) as u8), plugin: plugin.into() });
                "add an effect"
            }
            11..=12 => {
                let _ = one(s, Command::RemoveEffect { track, slot: 5 + rand(3) as u8 });
                "remove an effect"
            }
            13..=14 => {
                let clips = &s.project.arrangement().ok_or("no arrangement")?.clips;
                let clip = &clips[1 + rand(clips.len() as u32 - 1) as usize];
                let c = Command::SetClip { clip: clip.id.0, position: Some(rand(BARS) * BAR), track: None, length: None, muted: None };
                one(s, c)?;
                "move a clip"
            }
            15..=17 => {
                history::undo_in(s);
                "undo"
            }
            18 => {
                history::redo_in(s);
                "redo"
            }
            _ => {
                let to = rand(BARS) * BAR;
                let p = os_session::edit::rack::play_project_in(s);
                s.transport.play(&p, PlayMode::Song, f64::from(to));
                "jump"
            }
        };
        host_tick(s);
        if kind != 19 {
            s.transport.update(&os_session::edit::rack::play_project_in(s));
        }
        if edits % 100 == 0 {
            save(s, &out.join("song-edited.lemon")).0.map_err(|e| format!("could not save: {e}"))?;
            saves += 1;
        }
        if begin.elapsed() > slowest.0 {
            slowest = (begin.elapsed(), what.into());
        }
        Ok(())
    };
    let h = listen(&mut s, Duration::from_secs(seconds), &mut each)?;
    println!(
        "{seconds} s played with {edits} edits and {saves} saves: {} dropouts heard ({} late, {} the device's), load {:.0} %, at most {:.0} %; the song stood still for at most {:.0} ms; the slowest edit took {:.0} ms ({})",
        h.heard, h.late, h.device, h.load * 100.0, h.worst * 100.0, h.stall.as_secs_f64() * 1000.0, slowest.0.as_secs_f64() * 1000.0, slowest.1
    );
    s.transport.stop();
    let (before, path) = (held(&s), out.join("song-edited.lemon"));
    let (again, ..) = reopened(&mut s, &path)?;
    let gone = lost(&before, &held(&again), false);
    for l in &gone {
        println!("LOST {l}");
    }
    Ok(gone.is_empty() && h.stall < Duration::from_secs(2))
}
