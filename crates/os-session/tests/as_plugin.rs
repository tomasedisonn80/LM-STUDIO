// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Playing inside another program (`transport::host`): what it hears at each of its song's positions, to the sample.
//! In a process of its own, because the program Lemon Studio plays into is its one output device.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use os_engine::{Instrument, PlayMode, SharedInstrument};
use os_model::{Arrangement, Channel, ChannelKind, Clip, ClipSource, MixerTrack, Note, Pattern, Project};
use os_session::device::host_out;
use os_session::transport::{Follow, HostPlayer, HostTime, Route, Transport};

const RATE: u32 = 48000;
const PPQ: u16 = 96;

/// One sample per note, as loud as the note.
#[derive(Default)]
struct Clicks(Vec<(u32, f32)>);

impl Instrument for Clicks {
    fn note_on(&mut self, offset: u32, _key: u8, velocity: f32) {
        self.0.push((offset, velocity));
    }
    fn note_off(&mut self, _offset: u32, _key: u8) {}
    fn process(&mut self, _rate: u32, l: &mut [f32], r: &mut [f32]) {
        l.fill(0.0);
        r.fill(0.0);
        for (at, v) in self.0.drain(..) {
            let at = (at as usize).min(l.len() - 1);
            (l[at], r[at]) = (v, v);
        }
    }
    fn active(&self) -> bool {
        !self.0.is_empty()
    }
    fn reset(&mut self) {
        self.0.clear();
    }
}

/// A click on every beat of 16 bars, the first of each bar twice as loud; the project's own tempo is 130.
fn song() -> Project {
    let notes = (0..64).map(|i| Note { velocity: if i % 4 == 0 { 100 } else { 50 }, ..Note::step(0, i * u32::from(PPQ)) }).collect();
    let beats = 64 * u32::from(PPQ);
    Project {
        ppq: PPQ,
        tempo: Some(130.0),
        current_pattern: Some(1),
        channels: vec![Channel { kind: ChannelKind::Plugin, ..os_session::projects::sampler_channel(0, "Clicks", 0) }],
        patterns: vec![Pattern { number: 1, notes, length: Some(beats), ..Pattern::default() }],
        mixer: (0..3).map(MixerTrack::new).collect(),
        arrangements: vec![Arrangement { clips: vec![Clip::new(0, beats, 0, ClipSource::Pattern(1))], ..Arrangement::default() }],
        ..Project::default()
    }
}

/// The other program: its transport and the blocks it asks for.
struct Daw {
    player: HostPlayer,
    transport: Transport,
    follow: Follow,
    tempo: f64,
    beats: f64,
    playing: bool,
    offline: bool,
    /// It exports without saying so.
    hurries: bool,
    block: usize,
    others: Vec<[u8; 3]>,
}

impl Daw {
    fn new(project: &Project) -> Daw {
        let transport = Transport::new(None);
        transport.set_instruments(vec![(0, Arc::new(Mutex::new(Clicks::default())) as SharedInstrument)]);
        let player = transport.join_host();
        transport.update(project);
        let follow = Follow { mode: PlayMode::Song, ppq: PPQ, slave_tempo: true, ahead: 0.0, routes: [Route::Row(0); 16] };
        transport.host_follow(&follow);
        Daw { player, transport, follow, tempo: 120.0, beats: 0.0, playing: false, offline: true, hurries: false, block: 256, others: Vec::new() }
    }

    fn follow(&mut self, change: impl FnOnce(&mut Follow)) {
        change(&mut self.follow);
        self.transport.host_follow(&self.follow);
    }

    /// `frames` frames in blocks, with `notes` in the first: the clicks heard, as (frame, loudness).
    fn hear(&mut self, frames: usize, notes: &[(u32, [u8; 3])]) -> Vec<(usize, f32)> {
        let (mut clicks, mut at) = (Vec::new(), 0);
        while at < frames {
            let n = self.block.min(frames - at);
            let mut out = vec![0.0; 2 * n];
            let time = HostTime { playing: self.playing, beats: self.beats, tempo: self.tempo, offline: self.offline };
            let others = &mut self.others;
            self.player.block(time, if at == 0 { notes } else { &[] }, &mut out, 2, |m| others.push(m));
            clicks.extend(out.chunks(2).enumerate().filter(|(_, f)| f[0].abs() > 1e-3).map(|(i, f)| (at + i, f[0])));
            if self.playing {
                self.beats += n as f64 * self.tempo / 60.0 / f64::from(RATE);
            }
            at += n;
            if !self.offline && !self.hurries {
                std::thread::sleep(Duration::from_secs_f64(n as f64 / f64::from(RATE)));
            }
        }
        clicks
    }
}

#[track_caller]
fn near(got: &[(usize, f32)], want: &[usize], off: usize) {
    assert!(got.len() == want.len() && got.iter().zip(want).all(|(g, w)| g.0.abs_diff(*w) <= off), "heard {got:?}, wanted {want:?}");
}

/// One test: the output device is the process's.
#[test]
fn the_other_program_leads() {
    host_out::set(host_out::Config { rate: RATE, block: 1024, pairs: 1 });
    let mut daw = Daw::new(&song());

    // Stopped: nothing.
    assert_eq!(daw.hear(4096, &[]), []);

    // Its tempo, not the project's: 120 is 24000 frames a beat. Any block length.
    for block in [256, 1024, 37] {
        (daw.playing, daw.beats, daw.block) = (true, 0.0, block);
        let c = daw.hear(100_000, &[]);
        near(&c, &[0, 24000, 48000, 72000, 96000], 1);
        assert!(c[0].1 > 1.5 * c[1].1 && c[4].1 > 1.5 * c[3].1, "bars start where its bars do: {c:?}");
        daw.playing = false;
        assert_eq!(daw.hear(30_000, &[]), [], "stopped");
    }
    daw.block = 256;

    // An export the other program doesn't tell of.
    (daw.offline, daw.hurries) = (false, true);
    for _ in 0..20 {
        daw.hear(4096, &[]);
        (daw.playing, daw.beats) = (true, 0.0);
        near(&daw.hear(50_000, &[]), &[0, 24000, 48000], 1);
        daw.playing = false;
    }
    daw.hear(30_000, &[]);
    (daw.offline, daw.hurries) = (true, false);

    // Started in the middle, off the beat.
    (daw.playing, daw.beats) = (true, 6.5);
    near(&daw.hear(48_000, &[]), &[12000, 36000], 1);
    // It loops back to beat 4 in the middle of the playing.
    daw.beats = 4.0;
    let c = daw.hear(48_100, &[]);
    near(&c, &[0, 24000, 48000], 1);
    assert!(c[0].1 > 1.5 * c[1].1);
    // To between two ticks.
    daw.beats = 4.997;
    near(&daw.hear(20_000, &[]), &[72], 1);

    // Its tempo changes while it plays.
    daw.beats = 8.0;
    near(&daw.hear(24_000, &[]), &[0], 1);
    daw.tempo = 60.0;
    near(&daw.hear(96_100, &[]), &[0, 48000, 96000], 300);
    daw.tempo = 120.0;
    // Playing on for long, it stays there.
    daw.playing = false;
    daw.hear(1000, &[]);
    (daw.playing, daw.beats, daw.tempo) = (true, 0.0, 133.7);
    let c = daw.hear(48000 * 25, &[]);
    let want: Vec<usize> = (0..c.len()).map(|i| (i as f64 * 60.0 * 48000.0 / 133.7).round() as usize).collect();
    assert_eq!(c.len(), 56);
    near(&c, &want, 40);
    daw.tempo = 120.0;
    daw.playing = false;
    daw.hear(1000, &[]);

    // A count-in: its position is below 0.
    (daw.playing, daw.beats) = (true, -1.0);
    near(&daw.hear(50_000, &[]), &[24000, 48000], 1);
    daw.playing = false;
    daw.hear(1000, &[]);

    // Time offset: a bar ahead, a bar late.
    daw.follow(|f| f.ahead = 4.0);
    (daw.playing, daw.beats) = (true, 0.5);
    near(&daw.hear(20_000, &[]), &[12000], 1);
    daw.playing = false;
    daw.hear(1000, &[]);
    daw.follow(|f| f.ahead = -4.0);
    (daw.playing, daw.beats) = (true, 3.5);
    let c = daw.hear(20_000, &[]);
    near(&c, &[12000], 1);
    daw.playing = false;
    daw.hear(1000, &[]);
    daw.follow(|f| f.ahead = 0.0);

    // Slave tempo off: the project's 130, started and stopped with the other program.
    daw.follow(|f| f.slave_tempo = false);
    (daw.playing, daw.beats) = (true, 0.0);
    near(&daw.hear(50_000, &[]), &[0, 22154, 44308], 2);
    daw.playing = false;
    assert_eq!(daw.hear(30_000, &[]), []);
    daw.follow(|f| f.slave_tempo = true);

    // A pattern repeats under a song that goes on.
    let mut short = song();
    short.patterns[0].length = Some(4 * u32::from(PPQ));
    short.patterns[0].notes.truncate(4);
    daw.transport.update(&short);
    daw.follow(|f| f.mode = PlayMode::Pattern(1));
    (daw.playing, daw.beats) = (true, 7.0);
    let c = daw.hear(50_000, &[]);
    near(&c, &[0, 24000, 48000], 1);
    assert!(c[1].1 > 1.5 * c[0].1, "its bar starts at beat 8: {c:?}");
    daw.playing = false;
    daw.hear(1000, &[]);

    // Notes while it is stopped, live: the first starts the engine, the others play within a tick of their frames. A
    // controller goes to the MIDI settings' links.
    daw.offline = false;
    assert_eq!(daw.hear(24_000, &[(10, [0x90, 60, 100])]).len(), 1);
    daw.block = 2048;
    let c = daw.hear(4096, &[(0, [0x90, 60, 100]), (100, [0xb0, 1, 5]), (200, [0x80, 60, 0]), (1500, [0x93, 62, 60])]);
    assert!(c.len() == 2 && c[0].0 <= 250 && (1500..=1750).contains(&c[1].0), "{c:?}");
    assert_eq!(daw.others, [[0xb0, 1, 5]]);
    daw.block = 256;

    // Live, not faster than it sounds: the start may come late, but then at the right place.
    daw.follow(|f| f.mode = PlayMode::Song);
    daw.transport.update(&song());
    (daw.playing, daw.beats) = (true, 1.5);
    near(&daw.hear(62_000, &[]), &[12000, 36000, 60000], 40);
}
