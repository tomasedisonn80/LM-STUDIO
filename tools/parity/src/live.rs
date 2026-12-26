// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Whether a song sounds in the exported file as it does when it is played: the start of a project, played through the
//! simulated sound device and exported, compared.

use std::path::Path;
use std::time::{Duration, Instant};

use os_app::render::{Hosted, Opts};
use os_engine::PlayMode;
use os_session::device::sim;
use os_session::library;
use os_session::project_io::{host_tick, open_headless};

use crate::compare::{Audio, Difference, Require, compare};
use crate::lab::{self, Lab, RATE};
use crate::load::{session, settle};

/// The sound device's buffer: long enough that a busy machine drops nothing.
const BLOCK: u32 = 1024;
/// The first sound is where either channel passes this.
const SOUND: f32 = 1e-3;

/// How one project's playback compares with its export.
pub struct Heard {
    pub name: String,
    /// The playback against the export.
    pub live: Difference,
    /// The export against a second one: what the song's own randomness makes of it.
    pub again: Difference,
    /// Dropouts heard while it played.
    pub drops: u64,
    /// Whose they were, and how late the simulated device's thread woke: a computer too busy to keep time shows there.
    pub timing: String,
    /// Smith plays in it: played live, the later notes of a big chord start some milliseconds after the first, so that
    /// none misses its block; an export starts them together and at the top quality (`smith::synth`).
    pub smith: bool,
}

impl Heard {
    /// The same samples where two exports are, else the same but for the song's randomness or Smith's chords.
    pub fn same(&self) -> bool {
        let steady = self.again.null_db <= -90.0 && !self.smith;
        self.drops == 0 && if steady { Require::Null } else { Require::Spectrum }.met(&self.live)
    }

    pub fn line(&self) -> String {
        let side = |d: &Difference| format!("null {:.0} dB, shape {:.0} dB, {} frames later, {:+.2} dB, spectrum {:.2} dB", d.null_db, d.shape_db, d.lag, d.gain_db, d.spectrum_db);
        format!("{}: played {} ({} dropouts: {}); exported twice {}", self.name, side(&self.live), self.drops, self.timing, side(&self.again))
    }
}

/// `seconds` of a sound from its first sample above silence.
fn from_first_sound(a: &Audio, seconds: f64) -> Result<Audio, String> {
    let at = a.left.iter().zip(&a.right).position(|(l, r)| l.abs().max(r.abs()) > SOUND).ok_or("silent")?;
    let end = (at + (seconds * f64::from(a.rate)) as usize).min(a.frames());
    Ok(Audio { rate: a.rate, left: a.left[at..end].to_vec(), right: a.right[at..end].to_vec() })
}

/// Switches off what only playback has, which a check before may have left on: the metronome, the tapper's mute, half
/// speed and the like. An export has none of them.
fn heard_alone() {
    use std::sync::atomic::Ordering::Relaxed;
    use os_session::{metronome, transport};
    if metronome::on() {
        metronome::toggle();
    }
    transport::run_on_flag().store(false, Relaxed);
    transport::tap_mute_flag().store(false, Relaxed);
    transport::nudge_flag().store(0, Relaxed);
    transport::half_flag().store(false, Relaxed);
    transport::speed_flag().store(1.0f32.to_bits(), Relaxed);
}

/// What a playback came to: its sound, the dropouts heard, `Heard::timing` and whether Smith plays in it.
struct Played {
    audio: Audio,
    drops: u64,
    timing: String,
    smith: bool,
}

/// The project at `path` played from its start for `time`.
fn play(path: &Path, time: Duration) -> Result<Played, String> {
    sim::set(Some(sim::Config { block: BLOCK, rate: RATE }));
    heard_alone();
    let mut s = session(1);
    // As the window does when the device opens (`App::follow_device`).
    s.plugins.set_rate(RATE);
    open_headless(&mut s, path)?;
    settle(&mut s)?;
    let project = os_session::edit::rack::play_project_in(&s);
    let smith = project.channels.iter().any(|c| c.plugin.as_deref() == Some("Ogun"));
    let before = s.transport.drops();
    sim::record(Vec::new());
    sim::capture_audio(true);
    s.transport.play(&project, PlayMode::Song, 0.0);
    let start = Instant::now();
    while start.elapsed() < time {
        host_tick(&mut s);
        std::thread::sleep(Duration::from_millis(5));
    }
    let heard = sim::take_audio();
    sim::capture_audio(false);
    s.transport.stop();
    let blocks = sim::take().blocks;
    let after = s.transport.drops();
    let worst = |f: fn(&sim::Block) -> Duration| blocks.iter().map(f).max().unwrap_or_default().as_millis();
    let period = Duration::from_secs_f64(f64::from(BLOCK) / f64::from(RATE));
    let timing = format!(
        "{} the feeder's, {} the device's, whose thread woke up to {} ms late, {} of {} times by over half a block, and took up to {} ms",
        after.feeder - before.feeder,
        after.device - before.device,
        worst(|b| b.late),
        blocks.iter().filter(|b| b.late > period / 2).count(),
        blocks.len(),
        worst(|b| b.took)
    );
    let (left, right) = heard.chunks_exact(2).map(|f| (f[0], f[1])).unzip();
    Ok(Played { audio: Audio { rate: RATE, left, right }, drops: after.heard - before.heard, timing, smith })
}

fn export(path: &Path, out: &Path) -> Result<Audio, String> {
    let mut o = Opts::new(path.to_path_buf(), out.to_path_buf());
    o.rate = RATE;
    o.hosted = Hosted::Builtin;
    os_app::render::render(&o)?;
    let audio = Audio::load(out);
    let _ = std::fs::remove_file(out);
    audio
}

/// Plays the first `seconds` of the project at `path` and compares them with its export.
pub fn hear(name: &str, path: &Path, seconds: u64) -> Result<Heard, String> {
    let out = path.with_extension("live.wav");
    let first = export(path, &out)?;
    let second = export(path, &out)?;
    // A second more than is compared: the sound starts a little after the song does.
    let played = play(path, Duration::from_secs(seconds + 2))?;
    let cut = |a: &Audio| from_first_sound(a, seconds as f64);
    let (first, second, live) = (cut(&first)?, cut(&second)?, cut(&played.audio)?);
    // A song shorter than that is compared as far as it goes: playback starts it again.
    let frames = first.frames().min(live.frames());
    let short = |mut a: Audio| {
        a.left.truncate(frames);
        a.right.truncate(frames);
        a
    };
    let (first, second, live) = (short(first), short(second), short(live));
    Ok(Heard { name: name.into(), live: compare(&first, &live)?, again: compare(&first, &second)?, drops: played.drops, timing: played.timing, smith: played.smith })
}

/// [`hear`] until it was played without a dropout, a few times at most: a busy computer is no fault of the song.
pub fn hear_whole(name: &str, path: &Path, seconds: u64) -> Result<Heard, String> {
    let mut heard = hear(name, path, seconds)?;
    for _ in 0..3 {
        if heard.drops == 0 {
            break;
        }
        heard = hear(name, path, seconds)?;
    }
    Ok(heard)
}

/// Prints how the demos sound played and exported, or the projects at `files`; false when one differs.
pub fn run(lab: &Lab, seconds: u64, files: &[std::path::PathBuf]) -> Result<bool, String> {
    let mut good = true;
    let mut say = |h: Heard| {
        good &= h.same();
        println!("{} {}", if h.same() { "same" } else { "DIFFERS" }, h.line());
    };
    for f in files {
        say(hear(&f.file_stem().unwrap_or_default().to_string_lossy(), f, seconds)?);
    }
    if files.is_empty() {
        for (name, path) in demos(lab)? {
            say(hear(&name, &path, seconds)?);
        }
    }
    Ok(good)
}

/// The starter library's demos as project files, with a library made for them.
pub fn demos(lab: &Lab) -> Result<Vec<(String, std::path::PathBuf)>, String> {
    let dir = lab.folder("live")?;
    library::install(&dir, std::thread::available_parallelism().map_or(1, |n| n.get()))?;
    let root = dir.join(library::FOLDER);
    library::songs::DEMOS
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let path = dir.join(format!("{i}.flp"));
            std::fs::write(&path, lab::project_file(&(d.make)(&root))?).map_err(|e| e.to_string())?;
            Ok((d.name.to_string(), path))
        })
        .collect()
}
