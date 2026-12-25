// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Builds small projects and renders them the way `FILE > Export audio` does: written as a project file, opened by the
//! session with only the built-in plugins, and exported. A check therefore covers the file format, the plugins and the
//! engine together. The same project files opened and exported by FL Studio give the reference renders
//! ([`crate::references`]).

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use os_app::render::{Hosted, Opts};
use os_model::{Channel, ChannelKind, Clip, ClipSource, MixerTrack, Note, Pattern, Project};

use crate::compare::Audio;

pub const RATE: u32 = 44100;
pub const PPQ: u16 = 96;
pub const BEAT: u32 = PPQ as u32;
pub const STEP: u32 = BEAT / 4;
/// 120 BPM: a beat is half a second.
pub const TEMPO: f64 = 120.0;

/// A folder for the projects, their samples and their renders.
pub struct Lab {
    dir: PathBuf,
    /// The name of the check that runs, for the files it makes, and how many projects it has rendered.
    current: RefCell<(String, usize)>,
}

impl Lab {
    pub fn new(dir: &Path) -> Result<Lab, String> {
        std::fs::create_dir_all(dir.join("samples")).map_err(|e| format!("{}: {e}", dir.display()))?;
        let dir = dir.canonicalize().map_err(|e| format!("{}: {e}", dir.display()))?;
        Ok(Lab { dir, current: RefCell::default() })
    }

    pub fn begin(&self, check: &str) {
        *self.current.borrow_mut() = (check.to_string(), 0);
    }

    /// Writes a sample (left and right) and gives its path as a project names it.
    pub fn sample(&self, name: &str, frames: usize, f: impl Fn(f64) -> (f32, f32)) -> Result<String, String> {
        let path = self.dir.join("samples").join(format!("{name}.wav"));
        let audio: Vec<f32> = (0..frames).map(|i| f(i as f64 / f64::from(RATE))).flat_map(|(l, r)| [l, r]).collect();
        let mut file = std::fs::File::create(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        os_engine::wav::write_f32_stereo(&mut file, RATE, &audio).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(path.to_string_lossy().into_owned())
    }

    /// A folder of its own for a check that needs many files.
    pub fn folder(&self, name: &str) -> Result<PathBuf, String> {
        let dir = self.dir.join(name);
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        Ok(dir)
    }

    /// Writes any other file beside the samples and gives its path.
    pub fn file(&self, name: &str, bytes: &[u8]) -> Result<String, String> {
        let path = self.dir.join("samples").join(name);
        std::fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(path.to_string_lossy().into_owned())
    }

    /// A sine at half of full scale, `seconds` long.
    pub fn sine(&self, hz: f64, seconds: f64) -> Result<String, String> {
        self.sample(&format!("sine-{hz}-{seconds}"), (seconds * f64::from(RATE)) as usize, |t| {
            let v = ((t * hz * std::f64::consts::TAU).sin() * 0.5) as f32;
            (v, v)
        })
    }

    /// A constant half of full scale: its level at any time is the gain of everything it went through.
    pub fn constant(&self, seconds: f64) -> Result<String, String> {
        self.sample(&format!("constant-{seconds}"), (seconds * f64::from(RATE)) as usize, |_| (0.5, 0.5))
    }

    /// Writes the project as a file, exports it and reads the export.
    pub fn render(&self, project: &Project) -> Result<Audio, String> {
        let name = {
            let mut c = self.current.borrow_mut();
            c.1 += 1;
            if c.1 == 1 { c.0.clone() } else { format!("{}-{}", c.0, c.1) }
        };
        let flp = self.dir.join(format!("{name}.flp"));
        std::fs::write(&flp, project_file(project)?).map_err(|e| format!("{}: {e}", flp.display()))?;
        export(&flp, &self.dir.join(format!("{name}.lemon.wav")), RATE)
    }
}

/// A project as the bytes of a project file, written as the app saves a new one. An error when a setting the engine
/// reads does not come back from those bytes, so that no check measures a default in its place.
pub fn project_file(project: &Project) -> Result<Vec<u8>, String> {
    let mut file = os_flp::project::create(project).map_err(|e| e.to_string())?;
    os_flp::project::apply(project, &mut file).map_err(|e| e.to_string())?;
    let bytes = file.to_bytes().map_err(|e| e.to_string())?;
    let read = os_flp::project::load(&os_flp::FlpFile::parse(&bytes).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    for (wrote, got) in project.channels.iter().zip(&read.channels).filter(|(c, _)| c.kind.is_sampler()) {
        for (what, same) in [
            ("declick mode", wrote.sound.declick == got.sound.declick),
            ("stretch settings", wrote.sound.stretch == got.sound.stretch),
            ("envelopes", wrote.envelopes == got.envelopes),
            ("echo", wrote.misc.echo == got.misc.echo),
            ("swing", wrote.misc.swing == got.misc.swing),
            ("cut groups", (wrote.misc.cut, wrote.misc.cut_by) == (got.misc.cut, got.misc.cut_by)),
            ("level", (wrote.volume, wrote.pan) == (got.volume, got.pan)),
        ] {
            if !same {
                return Err(format!("the project file does not keep channel {}'s {what}", wrote.index + 1));
            }
        }
    }
    let settings = |p: &Project| (p.bar, p.swing.unwrap_or(0), p.panning_law.unwrap_or(0), p.automations.len());
    if settings(project) != settings(&read) {
        return Err("the project file does not keep the project's settings".into());
    }
    Ok(bytes)
}

/// Exports a project file with the built-in plugins alone, so that the result is the same on every machine.
pub fn export(project: &Path, out: &Path, rate: u32) -> Result<Audio, String> {
    let mut o = Opts::new(project.to_path_buf(), out.to_path_buf());
    o.rate = rate;
    o.hosted = Hosted::Builtin;
    os_app::render::render(&o)?;
    Audio::load(out)
}

/// A channel at FL's defaults.
pub fn channel(index: u16, kind: ChannelKind, sample: Option<String>) -> Channel {
    Channel {
        id: os_model::Id::NONE,
        index,
        kind,
        name: Some(format!("Channel {}", index + 1)),
        plugin: None,
        plugin_state: None,
        color: None,
        enabled: true,
        volume: 0.78125,
        pan: 0.0,
        pitch_cents: 0,
        mixer_track: 0,
        sample_path: sample,
        layer_children: Vec::new(),
        envelopes: Default::default(),
        rack: Default::default(),
        misc: Default::default(),
        sound: Default::default(),
        lemon_icon: None,
        midi_out_controllers: None,
    }
}

pub fn sampler(index: u16, sample: String) -> Channel {
    channel(index, ChannelKind::Sampler, Some(sample))
}

/// A note of `length` ticks (0 = a step) at the default velocity.
pub fn note(channel: u16, position: u32, length: u32, key: u16) -> Note {
    Note { length, key, ..Note::step(channel, position) }
}

/// A song at 120 BPM of these channels: pattern 1 with `notes` from the start, and an audio clip of every audio clip
/// channel, all `beats` long.
pub fn song(channels: Vec<Channel>, notes: Vec<Note>, beats: u32) -> Project {
    let mut clips = Vec::new();
    if !notes.is_empty() {
        clips.push(Clip::new(0, beats * BEAT, 0, ClipSource::Pattern(1)));
    }
    for c in channels.iter().filter(|c| c.kind == ChannelKind::AudioClip) {
        clips.push(Clip::new(0, beats * BEAT, 1 + c.index, ClipSource::Channel(c.index)));
    }
    for (id, c) in (1..).zip(&mut clips) {
        c.set_id(id);
    }
    let mut arrangement = os_flp::project::default_arrangement();
    arrangement.clips = clips;
    let mut notes = notes;
    notes.sort_by_key(|n| (n.position, n.channel, n.key));
    Project {
        ppq: PPQ,
        tempo: Some(TEMPO),
        channels,
        patterns: vec![Pattern { number: 1, notes, length: Some(beats * BEAT), ..Default::default() }],
        mixer: (0..6).map(MixerTrack::new).collect(),
        arrangements: vec![arrangement],
        current_arrangement: Some(0),
        bar: Some((4, 4)),
        ..Default::default()
    }
}

/// A song that is one audio clip of `sample`, whole beats long.
pub fn clip_song(sample: String, beats: u32) -> Project {
    song(vec![channel(0, ChannelKind::AudioClip, Some(sample))], vec![], beats)
}
