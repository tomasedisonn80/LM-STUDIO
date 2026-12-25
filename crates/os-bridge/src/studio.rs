// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Studio itself as a plugin: the plugin another program loads is small, and starts Lemon Studio's own program as
//! a process that plays into it ([`ARG`]). The links are a plugin bridge's, the other way round: `control` carries the
//! plugin's calls, answered in Lemon Studio's interface thread; `audio` carries each block with the other program's
//! song position; the end of `notify` tells each side that the other is gone.
//!
//! Every call has a number that its answer repeats: an answer that comes after the plugin stopped waiting is dropped.

use std::process::{Child, Command};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::link::{self, Gone, Link, Links};
use crate::wire::{Reader, Writer};

/// The switch that makes `lemonstudio` play as a plugin; the link names follow it.
pub const ARG: &str = "--as-plugin";
/// The first message's version: a plugin and a program that differ say so rather than misread each other.
const VERSION: u32 = 1;
/// The most messages and frames taken in one block.
const MAX_NOTES: usize = 1 << 16;
const MAX_FRAMES: usize = 1 << 20;

/// A project as the other program keeps it in its own song.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Saved {
    /// The project's own file, if it has one: files beside it are found from there.
    pub path: String,
    /// The project, as a `.lemon` file holds it; empty: none.
    pub project: Vec<u8>,
}

/// The rate, longest block and stereo outputs the other program plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    pub rate: u32,
    pub block: u32,
    pub pairs: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// Bars played ahead of the other program (below 0: after it).
    pub offset: i32,
    /// Every MIDI channel plays the selected channel, not the one of its number in the rack.
    pub selected: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Call {
    /// Always the first.
    Start(Format, Options, Saved),
    Format(Format),
    Options(Options),
    Show,
    /// Answered with a [`Saved`].
    Save,
    Load(Saved),
    /// Answered with a [`Status`].
    Status,
    /// The plugin goes.
    Quit,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub title: String,
    pub shown: bool,
    /// The project plays: none is being loaded.
    pub loaded: bool,
}

/// What a block comes with.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Time {
    pub playing: bool,
    pub beats: f64,
    pub tempo: f64,
    pub offline: bool,
}

impl Saved {
    fn write(&self, w: &mut Writer) {
        w.str(&self.path);
        w.bytes(&self.project);
    }
    fn read(r: &mut Reader) -> Saved {
        Saved { path: r.str(), project: r.bytes().to_vec() }
    }
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut w = Writer::default();
        self.write(&mut w);
        w.0
    }
    pub fn from_bytes(b: &[u8]) -> Option<Saved> {
        let mut r = Reader::new(b);
        let s = Saved::read(&mut r);
        (!r.bad).then_some(s)
    }
}

impl Status {
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.str(&self.title);
        w.bool(self.shown);
        w.bool(self.loaded);
        w.0
    }
    pub fn from_bytes(b: &[u8]) -> Option<Status> {
        let mut r = Reader::new(b);
        let s = Status { title: r.str(), shown: r.bool(), loaded: r.bool() };
        (!r.bad).then_some(s)
    }
}

impl Call {
    fn write(&self, w: &mut Writer) {
        let format = |w: &mut Writer, f: &Format| [f.rate, f.block, f.pairs].iter().for_each(|&v| w.u32(v));
        let options = |w: &mut Writer, o: &Options| {
            w.u32(o.offset as u32);
            w.bool(o.selected);
        };
        match self {
            Call::Start(f, o, s) => {
                w.u8(0);
                w.u32(VERSION);
                format(w, f);
                options(w, o);
                s.write(w);
            }
            Call::Format(f) => {
                w.u8(1);
                format(w, f);
            }
            Call::Options(o) => {
                w.u8(2);
                options(w, o);
            }
            Call::Show => w.u8(3),
            Call::Save => w.u8(4),
            Call::Load(s) => {
                w.u8(5);
                s.write(w);
            }
            Call::Status => w.u8(6),
            Call::Quit => w.u8(7),
        }
    }

    fn read(r: &mut Reader) -> Option<Call> {
        let format = |r: &mut Reader| Format { rate: r.u32().clamp(8000, 768_000), block: r.u32().clamp(1, MAX_FRAMES as u32), pairs: r.u32().clamp(1, 16) };
        let options = |r: &mut Reader| Options { offset: r.u32() as i32, selected: r.bool() };
        let call = match r.u8() {
            0 => {
                if r.u32() != VERSION {
                    return None;
                }
                Call::Start(format(r), options(r), Saved::read(r))
            }
            1 => Call::Format(format(r)),
            2 => Call::Options(options(r)),
            3 => Call::Show,
            4 => Call::Save,
            5 => Call::Load(Saved::read(r)),
            6 => Call::Status,
            7 => Call::Quit,
            _ => return None,
        };
        (!r.bad).then_some(call)
    }
}

/// The plugin's side: a Lemon Studio that plays into it. Dropped, it ends.
pub struct Studio {
    control: Mutex<Line>,
    audio: Mutex<Line>,
    child: Arc<Mutex<Child>>,
    /// Kept open: its end tells the other side.
    _notify: Link,
}

struct Line {
    link: Link,
    out: Vec<u8>,
    answer: Vec<u8>,
}

static NUMBER: AtomicU32 = AtomicU32::new(1);

impl Line {
    fn new(link: Link) -> Mutex<Line> {
        Mutex::new(Line { link, out: Vec::new(), answer: Vec::new() })
    }

    /// Sends what `write` writes and waits for its answer, which follows the number in `self.answer`.
    fn ask(&mut self, timeout: Duration, pump: bool, write: impl FnOnce(&mut Writer)) -> Result<&[u8], Gone> {
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let mut w = Writer(std::mem::take(&mut self.out));
        w.0.clear();
        w.u32(number);
        write(&mut w);
        let sent = self.link.send(&w.0);
        self.out = w.0;
        sent?;
        let end = Instant::now() + timeout;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            if pump {
                self.link.recv_pumping(&mut self.answer, Some(left))?;
            } else {
                self.link.recv(&mut self.answer, Some(left))?;
            }
            if self.answer.get(..4) == Some(&number.to_le_bytes()[..]) {
                return Ok(&self.answer[4..]);
            }
        }
    }
}

impl Studio {
    /// Starts Lemon Studio (`program`) and gives it its first call. It answers once it plays; meanwhile blocks are silent.
    pub fn start(mut program: Command, format: Format, options: Options, saved: Saved) -> Result<Studio, String> {
        program.arg(ARG);
        let (Links { control, audio, notify }, child) = link::spawn(program)?;
        let studio = Studio { control: Line::new(control), audio: Line::new(audio), child, _notify: notify };
        match studio.call(&Call::Start(format, options, saved), Duration::from_secs(20)) {
            Ok(_) => Ok(studio),
            Err(Gone::Timeout) => Err("Lemon Studio did not answer".into()),
            Err(Gone::Peer) => Err("Lemon Studio ended as it started. Update Lemon Studio and this plugin".into()),
        }
    }

    pub fn call(&self, call: &Call, timeout: Duration) -> Result<Vec<u8>, Gone> {
        let mut line = self.control.lock().unwrap_or_else(|e| e.into_inner());
        line.ask(timeout, true, |w| call.write(w)).map(<[u8]>::to_vec)
    }

    /// `call` unless another call is waiting for its answer (`None`): for a display that asks often.
    pub fn try_call(&self, call: &Call, timeout: Duration) -> Option<Result<Vec<u8>, Gone>> {
        let mut line = self.control.try_lock().ok()?;
        Some(line.ask(timeout, true, |w| call.write(w)).map(<[u8]>::to_vec))
    }

    /// The next `frames` frames: `put` gets each stereo output that is not silent, by its number, interleaved.
    pub fn block(&self, time: Time, frames: usize, notes: &[(u32, [u8; 3])], timeout: Duration, mut put: impl FnMut(usize, &[f32])) -> Result<(), Gone> {
        let mut line = self.audio.lock().unwrap_or_else(|e| e.into_inner());
        let answer = line.ask(timeout, false, |w| {
            w.bool(time.playing);
            w.f64(time.beats);
            w.f64(time.tempo);
            w.bool(time.offline);
            w.u32(frames as u32);
            w.list(notes, |w, (at, m)| {
                w.u32(*at);
                m.iter().for_each(|&b| w.u8(b));
            });
        })?;
        let mut r = Reader::new(answer);
        let there = r.u32();
        let mut pair = vec![0.0; frames * 2];
        for k in (0..16).filter(|k| there >> k & 1 != 0) {
            if !r.has_samples(pair.len()) {
                return Err(Gone::Peer);
            }
            r.samples(&mut pair);
            put(k, &pair);
        }
        Ok(())
    }

    pub fn running(&self) -> bool {
        self.child.lock().is_ok_and(|mut c| matches!(c.try_wait(), Ok(None)))
    }
}

impl Drop for Studio {
    fn drop(&mut self) {
        let asked = self.call(&Call::Quit, Duration::from_secs(5)).is_ok();
        let child = self.child.clone();
        // It ends by itself; one that hangs is ended. Not waited for here: the other program is closing its song.
        let wait = move || {
            let end = Instant::now() + Duration::from_secs(if asked { 10 } else { 1 });
            let Ok(mut c) = child.lock() else { return };
            while Instant::now() < end {
                if !matches!(c.try_wait(), Ok(None)) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            let _ = c.kill();
            let _ = c.wait();
        };
        wait();
    }
}

/// Lemon Studio's side of the links.
pub struct Host {
    pub calls: Calls,
    pub blocks: Blocks,
    pub first: (Format, Options, Saved),
}

/// The plugin's calls, one at a time: each is answered before the next comes.
pub struct Calls {
    link: Link,
    data: Vec<u8>,
    number: [u8; 4],
}

pub struct Blocks {
    link: Link,
    data: Vec<u8>,
    out: Writer,
}

/// Opens the links named by the arguments and takes the first call.
pub fn open(args: &[String]) -> Result<Host, String> {
    let Links { control, audio, notify } = link::open(args)?;
    // The plugin's end of this one says nothing; it stays open as long as this process runs.
    std::mem::forget(notify);
    let mut calls = Calls { link: control, data: Vec::new(), number: [0; 4] };
    match calls.next() {
        Ok(Some(Call::Start(f, o, s))) => {
            calls.answer(&[]).map_err(|_| "the plugin is gone")?;
            Ok(Host { calls, blocks: Blocks { link: audio, data: Vec::new(), out: Writer::default() }, first: (f, o, s) })
        }
        _ => Err("this Lemon Studio and the plugin that started it do not fit together: update both".into()),
    }
}

impl Calls {
    /// The next call; `None`: one this version does not know (answered already).
    pub fn next(&mut self) -> Result<Option<Call>, Gone> {
        self.link.recv(&mut self.data, None)?;
        let mut r = Reader::new(self.data.get(4..).unwrap_or(&[]));
        self.number = self.data.get(..4).and_then(|n| n.try_into().ok()).unwrap_or_default();
        let call = Call::read(&mut r);
        if call.is_none() && !matches!(self.data.get(4), Some(0)) {
            self.answer(&[])?;
        }
        Ok(call)
    }

    pub fn answer(&mut self, data: &[u8]) -> Result<(), Gone> {
        self.link.send(&[&self.number, data].concat())
    }
}

impl Blocks {
    /// Waits for the next block; `play` fills it: the time, the notes, `frames` frames of `pairs` stereo outputs
    /// interleaved.
    pub fn serve(&mut self, pairs: usize, mix: &mut Vec<f32>, play: impl FnOnce(Time, &[(u32, [u8; 3])], &mut [f32])) -> Result<(), Gone> {
        self.link.recv(&mut self.data, None)?;
        let mut r = Reader::new(self.data.get(4..).unwrap_or(&[]));
        let time = Time { playing: r.bool(), beats: r.f64(), tempo: r.f64(), offline: r.bool() };
        let frames = r.u32() as usize;
        let mut notes = r.list(|r| (r.u32(), [r.u8(), r.u8(), r.u8()]));
        if r.bad || frames > MAX_FRAMES || notes.len() > MAX_NOTES || !time.beats.is_finite() || !time.tempo.is_finite() {
            return Err(Gone::Peer);
        }
        notes.sort_by_key(|n| n.0);
        let w = pairs * 2;
        mix.clear();
        mix.resize(frames * w, 0.0);
        play(time, &notes, mix);
        let out = &mut self.out;
        out.0.clear();
        out.0.extend_from_slice(&self.data[..4]);
        let there = (0..pairs.min(16)).filter(|k| mix.chunks_exact(w).any(|f| f[2 * k] != 0.0 || f[2 * k + 1] != 0.0)).fold(0u32, |m, k| m | 1 << k);
        out.u32(there);
        for k in (0..16).filter(|k| there >> k & 1 != 0) {
            for f in mix.chunks_exact(w) {
                out.samples(&f[2 * k..2 * k + 2]);
            }
        }
        self.link.send(&out.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calls_round_trip() {
        let f = Format { rate: 44100, block: 256, pairs: 16 };
        let o = Options { offset: -2, selected: true };
        let s = Saved { path: "/songs/a.lemon".into(), project: vec![1, 2, 3] };
        for c in [Call::Start(f, o, s.clone()), Call::Format(f), Call::Options(o), Call::Show, Call::Save, Call::Load(s.clone()), Call::Status, Call::Quit] {
            let mut w = Writer::default();
            c.write(&mut w);
            assert_eq!(Call::read(&mut Reader::new(&w.0)), Some(c));
        }
        assert_eq!(Saved::from_bytes(&s.to_bytes()), Some(s));
        assert_eq!(Call::read(&mut Reader::new(&[99])), None);
        assert_eq!(Call::read(&mut Reader::new(&[1, 0])), None, "cut short");
    }
}
