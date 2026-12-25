// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! A large project, to see how the app holds up: every built-in instrument on a track of its own, playing chords, and
//! every built-in effect behind them. It is saved, opened again and played as playing live does.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

use os_engine::{Engine, PlayMode, SampleLibrary};
use os_model::{Clip, ClipSource, MixerTrack};
use os_session::control::command::Command;
use os_session::plugins::Plugins;
use os_session::project_io::{host_tick, open_headless, save};
use os_session::session::Session;
use os_session::settings_file::SettingsStore;
use os_session::transport::Transport;

use crate::lab::note;

pub const RATE: u32 = 48000;
/// The frames of a usual audio buffer.
pub const BUFFER: usize = 512;
const BEAT: u32 = 96;
/// Effects on each track.
const DEEP: usize = 2;

/// How the settings of the plugins are.
#[derive(Clone, Copy, PartialEq)]
pub enum Knobs {
    AsNew,
    /// Every setting somewhere in its range, by this seed.
    Anywhere(u32),
}

/// What a plugin holds: its name, its saved state and the values of its settings.
#[derive(Clone, PartialEq)]
pub struct Held {
    pub name: String,
    pub state: Vec<u8>,
    pub values: Vec<(String, f64)>,
}

pub fn session(tracks: u16) -> Session {
    let st = SettingsStore::memory();
    let mut project = os_session::projects::empty_project(&st);
    project.mixer = (0..tracks + 2).map(MixerTrack::new).collect();
    // The hidden last one is routed nowhere.
    project.mixer[usize::from(tracks) + 1].routes.clear();
    let mut s = Session::new(project, Transport::new(None), st);
    s.plugins = Plugins::builtins();
    s.plugins.set_rate(RATE);
    s.control.settle(s.project.get_mut());
    s
}

/// The project, `bars` long.
pub fn big_project(bars: u32, knobs: Knobs) -> Result<Session, String> {
    let names = |list: &[os_session::plugins::Available]| list.iter().map(|a| a.desc.name.clone()).collect::<Vec<_>>();
    let plugins = Plugins::builtins();
    let (instruments, effects) = (names(&plugins.available), names(&plugins.effects));
    let tracks = instruments.len().max(effects.len().div_ceil(DEEP)) as u16;
    let mut s = session(tracks);
    let ids: Vec<u32> = s.project.mixer.iter().map(|t| t.id.0).collect();
    for (k, name) in instruments.iter().enumerate() {
        let add = Command::AddChannel {
            name: None,
            plugin: Some(name.clone()),
            sample: None,
            track: Some(ids[k + 1]),
            kind: None,
            color: None,
            target: None,
            points: Vec::new(),
            children: Vec::new(),
            state: None,
        };
        add.apply(&mut s).map_err(|e| format!("{name}: {e:?}"))?;
    }
    for (k, name) in effects.iter().enumerate() {
        let add = Command::AddEffect { track: ids[1 + k / DEEP], slot: Some((k % DEEP) as u8), plugin: name.clone() };
        add.apply(&mut s).map_err(|e| format!("{name}: {e:?}"))?;
    }
    settle(&mut s)?;
    if s.plugins.hosted.len() != instruments.len() + effects.len() {
        return Err(format!("{} plugins run of {} instruments and {} effects", s.plugins.hosted.len(), instruments.len(), effects.len()));
    }
    if let Knobs::Anywhere(seed) = knobs {
        turn(&s, seed);
        settle(&mut s)?;
    }
    let project = s.project.get_mut();
    let channels: Vec<u16> = project.channels.iter().map(|c| c.index).collect();
    let mut notes = Vec::new();
    for bar in 0..bars {
        for &c in &channels {
            for (n, key) in [48u16, 55, 60, 64].into_iter().enumerate() {
                notes.push(note(c, bar * 4 * BEAT + n as u32 * BEAT / 2, 2 * BEAT, key + (bar % 4) as u16));
            }
        }
    }
    notes.sort_by_key(|n| (n.position, n.channel, n.key));
    project.patterns[0].notes = notes;
    project.patterns[0].length = Some(bars * 4 * BEAT);
    if project.arrangements.is_empty() {
        project.arrangements.push(os_flp::project::default_arrangement());
        project.current_arrangement = Some(0);
    }
    project.arrangements[0].clips = vec![Clip::new(0, bars * 4 * BEAT, 0, ClipSource::Pattern(project.patterns[0].number))];
    s.control.settle(s.project.get_mut());
    Ok(s)
}

/// Turns every setting of every plugin to a place of its own.
fn turn(s: &Session, seed: u32) {
    let mut x = seed.wrapping_mul(0x9e37_79b9) | 1;
    for h in s.plugins.hosted.values() {
        let mut p = h.plugin.lock().unwrap();
        for info in (0..p.param_count()).filter_map(|i| p.param_info(i)).collect::<Vec<_>>() {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            p.set_param(info.id, f64::from(x) / f64::from(u32::MAX));
        }
    }
}

/// Lets the session load and start what it still has to, and the plugins take their settings.
pub fn settle(s: &mut Session) -> Result<(), String> {
    let start = Instant::now();
    let (mut last, mut same) = (usize::MAX, 0);
    while same < 5 {
        host_tick(s);
        let now = s.plugins.hosted.len();
        same = if s.loading.is_some() || now != last { 0 } else { same + 1 };
        last = now;
        if start.elapsed() > Duration::from_secs(120) {
            return Err("still loading after two minutes".into());
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    Ok(())
}

/// What every plugin holds, by its place in the project.
pub fn held(s: &Session) -> BTreeMap<usize, Held> {
    let mut all = BTreeMap::new();
    for (&key, h) in &s.plugins.hosted {
        let state = s.plugins.state(key).unwrap_or_default();
        let p = h.plugin.lock().unwrap();
        let values = (0..p.param_count()).filter_map(|i| p.param_info(i)).map(|i| (i.name.clone(), p.param_value(i.id).unwrap_or(f64::NAN))).collect();
        all.insert(key, Held { name: p.desc().name.clone(), state, values });
    }
    all
}

/// Saves the project at `path` and opens it in a new session. Says how long each took.
pub fn reopened(s: &mut Session, path: &Path) -> Result<(Session, Duration, Duration), String> {
    let start = Instant::now();
    let (saved, message) = save(s, path);
    saved.map_err(|e| format!("{message}: {e}"))?;
    let saving = start.elapsed();
    let mut again = session(1);
    let start = Instant::now();
    open_headless(&mut again, path)?;
    settle(&mut again)?;
    // Without the ticks that only wait to see that nothing more comes.
    Ok((again, saving, start.elapsed()))
}

/// The settings that differ between two looks at the plugins.
/// `whole` compares the saved bytes too, which only stay the same from the second time on: a plugin
/// that was turned has settings between two steps of the file's.
pub fn lost(before: &BTreeMap<usize, Held>, after: &BTreeMap<usize, Held>, whole: bool) -> Vec<String> {
    let mut out = Vec::new();
    for (key, b) in before {
        let Some(a) = after.get(key) else {
            out.push(format!("{} is gone", b.name));
            continue;
        };
        if a.name != b.name {
            out.push(format!("{} came back as {}", b.name, a.name));
            continue;
        }
        // These are the channel's own and saved with it, which turning them on the plugin goes past.
        let channels = |name: &str| b.name == "Lemon Sampler" || matches!(name, "Mod A" | "Mod B");
        let off: Vec<_> = b.values.iter().zip(&a.values).filter(|(b, a)| !channels(&b.0) && ((b.1 - a.1).abs() > 1e-3 || b.1.is_nan() != a.1.is_nan())).collect();
        if let Some((b1, a1)) = off.first() {
            out.push(format!("{}: {} settings changed, as {} from {:.4} to {:.4}", b.name, off.len(), b1.0, b1.1, a1.1));
        } else if whole && a.state != b.state {
            let at = a.state.iter().zip(&b.state).position(|(a, b)| a != b).unwrap_or(a.state.len().min(b.state.len()));
            out.push(format!("{}: its state differs from byte {at} of {} on, now {} long", b.name, b.state.len(), a.state.len()));
        }
    }
    out
}

/// How playing went.
pub struct Played {
    pub seconds: f64,
    /// How long it took until the first sound.
    pub starting: Duration,
    /// The time each buffer after that took, as a share of how long it sounds.
    pub buffers: Vec<f64>,
    pub peak: f32,
    /// Seconds into the song of the first value that is no number.
    pub broken: Option<f64>,
    /// Plugins with their processing time for each second of sound, the slowest first.
    pub costs: Vec<(String, f64)>,
    /// The slowest buffers: when they sound, their share of the time, and the plugin that took most of it with its
    /// share.
    pub slowest: Vec<(f64, f64, String, f64)>,
}

impl Played {
    pub fn mean(&self) -> f64 {
        self.buffers.iter().sum::<f64>() / self.buffers.len().max(1) as f64
    }

    pub fn worst(&self) -> f64 {
        self.buffers.iter().fold(0.0, |m, v| m.max(*v))
    }

    /// Buffers that took longer to make than they sound.
    pub fn late(&self) -> usize {
        self.buffers.iter().filter(|b| **b > 1.0).count()
    }
}

/// Plays the song as playing live does, as fast as it goes.
pub fn play(s: &Session) -> Played {
    let project = os_session::edit::rack::play_project_in(s);
    let mut library = SampleLibrary::new(None);
    let mut e = Engine::with_instruments(&project, &mut library, RATE, PlayMode::Song, &s.plugins.instruments());
    os_session::effect_ports::attach_effects(&mut e, &project, s.plugins.effects());
    os_session::effect_ports::attach_outputs(&mut e, &project);
    let before: BTreeMap<usize, u64> = s.plugins.hosted.iter().filter_map(|(k, h)| Some((*k, h.meter.as_ref()?.busy_ns()))).collect();
    let (mut buffers, mut peak, mut broken) = (Vec::new(), 0.0f32, None);
    let (mut frames, mut held, mut spent) = (0usize, 0usize, Duration::ZERO);
    let most = e.length() as usize + RATE as usize;
    // The first tick also makes what delay compensation leaves out of the start: seconds of sound behind slow plugins.
    let begin = Instant::now();
    frames += e.next_tick().map_or(0, |t| t.0.len() / 2);
    let starting = begin.elapsed();
    let meters: Vec<_> = s.plugins.hosted.iter().filter_map(|(k, h)| Some((*k, h.meter.clone()?))).collect();
    let mut last: Vec<u64> = meters.iter().map(|m| m.1.busy_ns()).collect();
    let mut slowest: Vec<(f64, f64, usize, f64)> = Vec::new();
    while frames < most {
        let start = Instant::now();
        let Some((x, ..)) = e.next_tick() else { break };
        spent += start.elapsed();
        for v in x {
            if !v.is_finite() && broken.is_none() {
                broken = Some(frames as f64 / f64::from(RATE));
            }
            peak = peak.max(v.abs());
        }
        frames += x.len() / 2;
        held += x.len() / 2;
        if held >= BUFFER {
            let share = |d: Duration| d.as_secs_f64() * f64::from(RATE) / held as f64;
            let now: Vec<u64> = meters.iter().map(|m| m.1.busy_ns()).collect();
            let (k, most) = now.iter().zip(&last).map(|(n, l)| n - l).enumerate().max_by_key(|m| m.1).unwrap_or_default();
            slowest.push((frames as f64 / f64::from(RATE), share(spent), meters.get(k).map_or(0, |m| m.0), share(Duration::from_nanos(most))));
            last = now;
            buffers.push(share(spent));
            (held, spent) = (0, Duration::ZERO);
        }
    }
    let seconds = frames as f64 / f64::from(RATE);
    let mut costs: Vec<(String, f64)> = s
        .plugins
        .hosted
        .iter()
        .filter_map(|(k, h)| {
            let busy = h.meter.as_ref()?.busy_ns() - before.get(k)?;
            Some((h.plugin.lock().unwrap().desc().name.clone(), busy as f64 / 1e9 / seconds))
        })
        .collect();
    costs.sort_by(|a, b| b.1.total_cmp(&a.1));
    slowest.sort_by(|a, b| b.1.total_cmp(&a.1));
    slowest.truncate(10);
    let name = |k| s.plugins.hosted.get(&k).map_or(String::new(), |h| h.plugin.lock().unwrap().desc().name.clone());
    let slowest = slowest.into_iter().map(|(at, share, k, most)| (at, share, name(k), most)).collect();
    Played { seconds, starting, buffers, peak, broken, costs, slowest }
}

/// The whole trial, told on standard output, with the settings of each seed (0: as new). False when something is lost or breaks.
pub fn run(out: &Path, bars: u32, seeds: &[u32]) -> Result<bool, String> {
    os_session::transport::headless();
    // As the app starts it.
    os_engine::parallel::set_global(Some(os_engine::parallel::Pool::new(os_engine::parallel::default_workers(None), None)));
    let mut good = true;
    for &seed in seeds {
        let (what, knobs) = if seed == 0 { ("as new".into(), Knobs::AsNew) } else { (format!("settings anywhere, {seed}"), Knobs::Anywhere(seed)) };
        let start = Instant::now();
        let mut s = big_project(bars, knobs)?;
        println!("== {what}: {} plugins, made in {:.1} s", s.plugins.hosted.len(), start.elapsed().as_secs_f64());
        let before = held(&s);
        let path = out.join(format!("load-{seed}.lemon"));
        let (again, saving, opening) = reopened(&mut s, &path)?;
        let size = std::fs::metadata(&path).map_or(0, |m| m.len());
        println!("saved in {:.2} s ({:.1} MB), opened in {:.2} s", saving.as_secs_f64(), size as f64 / 1e6, opening.as_secs_f64());
        let after = held(&again);
        for l in lost(&before, &after, false) {
            println!("LOST {l}");
            good = false;
        }
        drop(s);
        let mut again = again;
        let (third, ..) = reopened(&mut again, &path)?;
        for l in lost(&after, &held(&third), true) {
            println!("LOST THE SECOND TIME {l}");
            good = false;
        }
        let p = play(&again);
        println!("playing starts after {:.0} ms", p.starting.as_secs_f64() * 1000.0);
        println!(
            "{:.0} s played: load {:.0} % on average, {:.0} % at worst, {} of {} buffers late, peak {:.1}",
            p.seconds,
            p.mean() * 100.0,
            p.worst() * 100.0,
            p.late(),
            p.buffers.len(),
            p.peak
        );
        let whole: f64 = p.costs.iter().map(|c| c.1).sum();
        let mut sorted = p.buffers.clone();
        sorted.sort_by(f64::total_cmp);
        println!("the plugins alone take {:.0} % of one core; half of the buffers take under {:.0} %", whole * 100.0, sorted[sorted.len() / 2] * 100.0);
        for (name, cost) in p.costs.iter().take(12) {
            println!("  {:5.1} % {name}", cost * 100.0);
        }
        for (at, share, name, most) in &p.slowest {
            println!("  slow at {at:.2} s: {:.0} %, of which {:.0} % {name}", share * 100.0, most * 100.0);
        }
        if let Some(at) = p.broken {
            println!("BROKEN: no number at {at:.2} s");
            good = false;
        }
    }
    Ok(good)
}
