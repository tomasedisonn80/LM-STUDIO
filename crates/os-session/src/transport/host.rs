// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Studio plays inside another program (it runs as a plugin, `crate::as_plugin`): that program has the clock. It
//! asks for each block (`HostPlayer::block`) and says where its song is, and the playback starts, stops, jumps and
//! keeps its tempo with it, to the sample.
//!
//! The engine renders inside the call (`Stream::open` makes no feeder thread), so what the other program hears does
//! not depend on how fast it asks: an export there is right too. A playback's engine takes a moment to build. An
//! export waits for it. Live, the start is late by that moment, and then the engine first renders what was missed
//! without its being heard (`Renderer::take_host_position`), so that it comes in at the right place. A jump of a running
//! playback (the other program's loop) is made in the engine at once.

use std::sync::Condvar;

use os_engine::HostTempo;

use super::*;

/// Blocks are rendered in pieces of at most this many frames.
const PIECE: usize = 512;
/// The other program moved its position when a block starts this far from where the one before ended.
const JUMP: f64 = 0.008;
/// A playback this far from the other program's position is put back there; a nearer one runs faster or slower until it
/// is there.
const ASTRAY: f64 = 0.05;

/// Where the other program is as a block starts.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HostTime {
    pub playing: bool,
    /// The song's position in quarter notes; below 0 in a count-in.
    pub beats: f64,
    /// Quarter notes a minute; 0: it does not say.
    pub tempo: f64,
    /// It renders to a file: it waits, however long a block takes.
    pub offline: bool,
}

/// What a MIDI channel of the other program plays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Route {
    /// Nothing here: the messages go the way a MIDI device's do.
    #[default]
    Device,
    /// The channel at this place in the rack.
    Row(usize),
    /// No channel: notes are not heard.
    None,
}

/// Where a playback the other program started began.
#[derive(Clone, Copy, Debug)]
struct Begin {
    generation: u64,
    /// `Host::clock` then, and the part of a tick (in frames) that the position was into its tick.
    clock: u64,
    into: u64,
}

/// What the session, the audio thread and the caller of the blocks share.
#[derive(Default)]
pub(super) struct Host {
    pub(super) tempo: Arc<HostTempo>,
    /// Frames asked for before the piece being rendered.
    clock: AtomicU64,
    begin: Mutex<Option<Begin>>,
    /// The last playback the audio thread was asked for that it has handed in (or could not).
    ready: Mutex<u64>,
    told: Condvar,
    /// The playing loop's length in ticks (0: it does not loop).
    pub(super) length: AtomicU64,
    /// The stream that plays.
    main: Mutex<Option<(Weak<Mutex<Slot>>, Weak<super::Queue>)>>,
    /// What the session chose (`Transport::host_follow`): the pattern to play (0: the song), its ticks per quarter
    /// note, whether the other program's tempo counts, how many quarter notes ahead of it to be, `Starts`, and what its
    /// MIDI channels play.
    pattern: AtomicU16,
    ppq: AtomicU16,
    own_tempo: AtomicBool,
    ahead: AtomicU64,
    truncated: AtomicBool,
    reset: AtomicBool,
    routes: Mutex<[Route; 16]>,
}

impl Host {
    pub(super) fn playing_on(&self, slot: &Arc<Mutex<Slot>>, queue: &Arc<super::Queue>) {
        if let Ok(mut m) = self.main.lock() {
            *m = Some((Arc::downgrade(slot), Arc::downgrade(queue)));
        }
    }

    fn main(&self) -> Option<(Arc<Mutex<Slot>>, Arc<super::Queue>)> {
        let m = self.main.lock().ok()?;
        let (s, q) = m.as_ref()?;
        Some((s.upgrade()?, q.upgrade()?))
    }
}

/// Whether a playback loops when another program has the position: a pattern does, and the pattern that plays for a song
/// with no clips. A song does not: the other program goes on past its end.
pub(super) fn loops(project: &Project, mode: PlayMode) -> bool {
    !matches!(mode, PlayMode::Song) || project.arrangement().is_none_or(|a| a.clips.is_empty())
}

impl Audio {
    pub(super) fn host_play(&mut self, start: u64, generation: u64) {
        let Some(h) = self.shared.host.get().cloned() else { return };
        let mode = match h.pattern.load(Ordering::Relaxed) {
            0 => PlayMode::Song,
            n => PlayMode::Pattern(n),
        };
        let starts = Starts { truncated: h.truncated.load(Ordering::Relaxed), reset: h.reset.load(Ordering::Relaxed), count_in: 0 };
        match self.live_project.clone() {
            Some(p) => self.play((*p).clone(), mode, start as f64, generation, starts),
            None => {
                let _ = self.shared.state.compare_exchange(PLAYING, STOPPED, Ordering::AcqRel, Ordering::Acquire);
            }
        }
        *h.ready.lock().unwrap_or_else(|e| e.into_inner()) = generation;
        h.told.notify_all();
    }
}

impl Renderer {
    /// Inside another program: goes on to the engine handed in last at this block's first frame, what the one before
    /// left fading out over it, and to where that program is by now.
    pub(super) fn take_host_position(&mut self, frames: usize) {
        let Some(h) = self.shared.host.get().cloned().filter(|_| self.tap) else { return };
        let Some(mut feeder) = self.inline.take() else { return };
        // No more is rendered than this block needs, so a note played next is heard soon.
        self.queue.block.store(frames, Ordering::Relaxed);
        feeder.fill(0);
        let w = self.queue.w;
        let next = feeder.epoch;
        if next != self.epoch && let Some(at) = self.queue.start_of(next) {
            let left = at.saturating_sub(self.queue.read.load(Ordering::Relaxed)) as usize;
            self.left.resize(left.min(PIECE * w), 0.0);
            let mut left = std::mem::take(&mut self.left);
            let got = self.queue.pop(&mut left, Some(at));
            left.truncate(got);
            let n = (got / w).max(1) as f32;
            for (i, f) in left.chunks_exact_mut(w).enumerate() {
                let gain = self.gain * (1.0 - i as f32 / n);
                f.iter_mut().for_each(|s| *s *= gain);
            }
            self.left = left;
            if self.take_epoch(next, 0) {
                self.skip = 0;
                let begin = h.begin.lock().ok().and_then(|b| *b).filter(|b| feeder.generation == Some(b.generation));
                if let Some(b) = begin {
                    self.gain = 1.0;
                    self.skip = h.clock.load(Ordering::Relaxed).saturating_sub(b.clock) + b.into;
                }
            }
        }
        // A jump inside the engine (`HostPlayer::go`) into the middle of a tick.
        if let Ok(mut b) = h.begin.lock()
            && let Some(b) = b.as_mut().filter(|b| feeder.generation == Some(b.generation) && b.clock == h.clock.load(Ordering::Relaxed))
        {
            self.skip = self.skip.max(std::mem::take(&mut b.into));
        }
        if self.skip > 0 {
            let mut past = std::mem::take(&mut self.other);
            while self.skip > 0 {
                past.resize((self.skip as usize).min(PIECE) * w, 0.0);
                feeder.fill(0);
                let got = self.queue.pop(&mut past, None);
                self.queue.heard();
                if got == 0 {
                    break;
                }
                self.skip -= (got / w) as u64;
            }
            self.other = past;
        }
        self.inline = Some(feeder);
    }
}

/// Plays the blocks the other program asks for, on the thread it asks on.
pub struct HostPlayer {
    shared: Arc<Shared>,
    host: Arc<Host>,
    tx: Sender<Cmd>,
    /// It played in the last block, and where that block ended.
    was: bool,
    next: f64,
    /// Its position is before the song's start: the playback begins once it gets there.
    waits: bool,
    /// The playback it started (`Shared::generation`), while it is the one that plays.
    mine: Option<u64>,
    /// `Host::clock` when a playback astray was last put back.
    put_back: u64,
    /// When the last block was asked for, its length, and how far the blocks are ahead of real time, in seconds.
    asked: Instant,
    length: f64,
    rush: f64,
}

/// How long a program that hurries is kept waiting.
const HURRIED: Duration = Duration::from_millis(400);

impl HostPlayer {
    /// How long a start may hold up a block of `length` seconds. Not every program says that it exports (Ardour): one
    /// that asks for blocks faster than they play does, and hears no gap from waiting.
    fn patience(&mut self, length: f64, offline: bool) -> Duration {
        self.rush = (self.rush + self.length - self.asked.elapsed().as_secs_f64()).clamp(0.0, 1.0);
        (self.asked, self.length) = (Instant::now(), length);
        if offline {
            Duration::from_secs(30)
        } else if self.rush > 2.0 * length + 0.01 {
            HURRIED
        } else {
            Duration::from_secs_f64((length * 0.5).min(0.02))
        }
    }

    /// Waits until the playback it started is there.
    fn wait(&self, limit: Duration) {
        let Some(mine) = self.mine else { return };
        let ready = self.host.ready.lock().unwrap_or_else(|e| e.into_inner());
        let _ = self.host.told.wait_timeout_while(ready, limit, |r| *r < mine);
    }

    /// Fills `out` (`frames` frames, `width` channels, interleaved) with what plays from `time` on. `notes`: messages at
    /// frames of the block, in order; those that no route takes are handed to `other`.
    pub fn block(&mut self, time: HostTime, notes: &[(u32, [u8; 3])], out: &mut [f32], width: usize, mut other: impl FnMut([u8; 3])) {
        let rate = f64::from(crate::device::host_out::config().map_or(48000, |c| c.rate).max(1));
        let host = self.host.clone();
        let follow = !host.own_tempo.load(Ordering::Relaxed) && time.tempo > 0.0;
        if !follow {
            host.tempo.set(None, 1.0);
        }
        let mut played_at = if time.tempo > 0.0 { time.tempo } else { 120.0 };
        if !follow && let Some(own) = Some(f64::from_bits(self.shared.tempo.load(Ordering::Relaxed))).filter(|t| *t > 0.0) {
            played_at = own;
        }
        let ppq = f64::from(host.ppq.load(Ordering::Relaxed).max(1));
        let beats_per_frame = if time.tempo > 0.0 { time.tempo / 60.0 / rate } else { played_at / 60.0 / rate };
        let ahead = f64::from_bits(host.ahead.load(Ordering::Relaxed));
        let tick = |beats: f64| (beats + ahead) * ppq;
        let frames = out.len() / width.max(1);
        let patience = self.patience(frames as f64 / rate, time.offline);

        let mut start = None;
        if !time.playing {
            if self.was {
                self.stop();
            }
            self.waits = false;
        } else {
            let jumped = !self.was || (time.beats - self.next).abs() / beats_per_frame / rate > JUMP;
            // Play pressed in Lemon Studio while the other program runs: it plays along.
            let asked = self.shared.state.load(Ordering::Acquire) == PLAYING && self.mine != Some(self.shared.generation.load(Ordering::Acquire));
            if jumped || self.waits || asked {
                let at = tick(time.beats);
                let lead = if at < 0.0 { (-at / ppq / beats_per_frame).round() as usize } else { 0 };
                self.waits = lead >= frames;
                if !self.waits {
                    start = Some((lead, at.max(0.0)));
                } else if self.was && jumped {
                    self.stop();
                }
            }
        }
        self.was = time.playing;
        self.next = time.beats + frames as f64 * beats_per_frame;

        let (mut at, mut notes) = (0, notes.iter().peekable());
        while at < frames {
            while let Some(&(_, m)) = notes.next_if(|n| n.0 as usize <= at) {
                self.message(m, &mut other);
            }
            if let Some((_, tick)) = start.take_if(|s| s.0 <= at) {
                if follow {
                    host.tempo.set(Some(time.tempo), 1.0);
                }
                self.go(tick, played_at, rate, patience);
            } else if time.playing && patience >= HURRIED {
                self.wait(patience);
            }
            if follow {
                let pull = if time.playing { self.pull(tick(time.beats + at as f64 * beats_per_frame), ppq, time.tempo, rate, patience) } else { 1.0 };
                host.tempo.set(Some(time.tempo), pull);
            }
            let mut end = (at + PIECE).min(frames);
            for stop in [start.map(|s| s.0), notes.peek().map(|n| n.0 as usize)].into_iter().flatten() {
                end = end.min(stop.max(at + 1));
            }
            let piece = &mut out[at * width..end * width];
            let played = crate::device::host_out::render(end - at, |mix, w| {
                if w == width {
                    piece.copy_from_slice(mix);
                } else {
                    let n = w.min(width);
                    for (o, m) in piece.chunks_exact_mut(width).zip(mix.chunks_exact(w)) {
                        o.fill(0.0);
                        o[..n].copy_from_slice(&m[..n]);
                    }
                }
            });
            if !played {
                piece.fill(0.0);
            }
            host.clock.fetch_add((end - at) as u64, Ordering::Relaxed);
            at = end;
        }
        for &(_, m) in notes {
            self.message(m, &mut other);
        }
    }

    /// The playback goes on from `tick` at this frame.
    fn go(&mut self, tick: f64, tempo: f64, rate: f64, patience: Duration) {
        let h = self.host.clone();
        let ppq = f64::from(h.ppq.load(Ordering::Relaxed).max(1));
        let whole = tick.floor();
        let into = ((tick - whole) * rate * 60.0 / (tempo * ppq)).round() as u64;
        let clock = h.clock.load(Ordering::Relaxed);
        let now = self.shared.generation.load(Ordering::Acquire);
        let playing = self.shared.state.load(Ordering::Acquire) == PLAYING;
        if let (Some(mine), true) = (self.mine.filter(|&m| m == now), playing)
            && let Some((slot, queue)) = h.main()
            && let Ok(mut s) = slot.lock()
            && s.generation == Some(mine)
            && let Some(e) = s.engine.as_mut().filter(|e| !e.finished())
        {
            let to = if e.looping() && e.end_tick() > 0 { whole as u64 % e.end_tick() } else { whole as u64 };
            e.jump_now(to);
            // The rest of the tick it was in is not heard.
            queue.read.store(queue.written.load(Ordering::Acquire), Ordering::Release);
            if let Ok(mut b) = h.begin.lock() {
                *b = Some(Begin { generation: mine, clock, into });
            }
            return;
        }
        let generation = self.shared.generation.fetch_add(1, Ordering::AcqRel) + 1;
        let pattern = h.pattern.load(Ordering::Relaxed);
        self.shared.marker_hold.store(0, Ordering::Relaxed);
        self.shared.song.store(pattern == 0, Ordering::Relaxed);
        self.shared.pattern.store(pattern, Ordering::Relaxed);
        self.shared.rewind(whole);
        self.shared.state.store(PLAYING, Ordering::Release);
        if let Ok(mut b) = h.begin.lock() {
            *b = Some(Begin { generation, clock, into });
        }
        self.mine = Some(generation);
        let _ = self.tx.send(Cmd::HostPlay(whole as u64, generation));
        self.wait(patience);
    }

    /// How much faster (above 1) the ticks run until the playback is where the other program is (`expected`).
    fn pull(&mut self, expected: f64, ppq: f64, tempo: f64, rate: f64, patience: Duration) -> f64 {
        let h = &self.host;
        let now = self.shared.generation.load(Ordering::Acquire);
        let clock = h.clock.load(Ordering::Relaxed);
        let begun = h.begin.lock().ok().and_then(|b| *b);
        // Just started or moved: the position heard is not from there yet.
        let settled = begun.is_some_and(|b| clock > b.clock + (rate * 0.05) as u64) && *h.ready.lock().unwrap_or_else(|e| e.into_inner()) >= now;
        if self.mine != Some(now) || !settled || self.shared.state.load(Ordering::Acquire) != PLAYING {
            return 1.0;
        }
        // The next frame's position: the engine's, less what it rendered that is not played yet.
        let Some((slot, queue)) = h.main() else { return 1.0 };
        let Some(rendered) = slot.lock().ok().filter(|s| s.generation == Some(now)).and_then(|s| Some(s.engine.as_ref()?.tick_position())) else { return 1.0 };
        let left = queue.written.load(Ordering::Acquire).saturating_sub(queue.read.load(Ordering::Acquire)) / queue.w as u64;
        let frame = tempo * ppq / (60.0 * rate);
        let mut off = expected - (rendered - left as f64 * frame);
        let length = h.length.load(Ordering::Relaxed) as f64;
        if length > 0.0 {
            off = (off + length / 2.0).rem_euclid(length) - length / 2.0;
        }
        if off.abs() / ppq * 60.0 / tempo > ASTRAY && clock.saturating_sub(self.put_back) > rate as u64 {
            self.put_back = clock;
            self.go(expected.max(0.0), tempo, rate, patience);
            return 1.0;
        }
        if off.abs() < 1.5 * frame { 1.0 } else { 1.0 + (off / (ppq * 0.5)).clamp(-0.02, 0.02) }
    }

    /// Stops what plays, as the Stop button does; the effects' tails ring on.
    fn stop(&mut self) {
        // What the user started in Lemon Studio itself plays on.
        if self.mine != Some(self.shared.generation.load(Ordering::Acquire)) {
            self.mine = None;
            return;
        }
        // At this frame: the audio thread may come to it later, and an export is far on by then.
        if let Some((slot, queue)) = self.host.main()
            && let Ok(mut s) = slot.lock()
            && s.generation == self.mine
            && let Some(e) = s.engine.as_mut()
        {
            e.pause();
            queue.read.store(queue.written.load(Ordering::Acquire), Ordering::Release);
        }
        self.mine = None;
        self.shared.generation.fetch_add(1, Ordering::AcqRel);
        self.shared.marker_hold.store(0, Ordering::Relaxed);
        self.shared.marker_resumed.store(0, Ordering::Relaxed);
        self.shared.state.store(STOPPED, Ordering::Release);
        self.shared.rewind(0.0);
        let _ = self.tx.send(Cmd::Stop(true));
    }

    fn message(&self, m: [u8; 3], other: &mut impl FnMut([u8; 3])) {
        let ch = m[0] & 15;
        let route = self.host.routes.lock().map_or(Route::Device, |r| r[usize::from(ch)]);
        let row = match route {
            Route::Device => return other(m),
            Route::Row(row) => Some(row),
            Route::None => None,
        };
        let cmd = match (m[0] & 0xf0, row) {
            (0x90, Some(row)) if m[2] > 0 => Cmd::NoteOn(row, u16::from(m[1]), m[2], 0),
            (0x80 | 0x90, Some(row)) => Cmd::NoteOff(row, u16::from(m[1]), 0),
            // A pitch wheel, pressure: for the channel's instrument, on MIDI channel 1 as a device's are.
            (0xa0 | 0xd0 | 0xe0, Some(row)) => Cmd::Midi(row, [m[0] & 0xf0, m[1], m[2]], 200.0),
            // Controllers may be linked to a knob, programs to a script.
            (0xb0 | 0xc0, _) => return other(m),
            _ => return,
        };
        // Straight into the engine that plays, at this frame's tick; else the audio thread starts one for it.
        if let Some((slot, _)) = self.host.main()
            && let Ok(mut s) = slot.lock()
            && let Some(e) = s.engine.as_mut()
        {
            match cmd {
                Cmd::NoteOn(row, key, vel, midi) => e.note_on_midi(row, key, vel, midi),
                Cmd::NoteOff(row, key, midi) => e.note_off_midi(row, key, midi),
                Cmd::Midi(row, bytes, bend) => e.midi(row, bytes, bend),
                _ => {}
            }
            return;
        }
        let _ = self.tx.send(cmd);
    }
}

/// What the session wants of the other program's clock (`Transport::host_follow`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Follow {
    pub mode: PlayMode,
    pub ppq: u16,
    /// Settings ▸ Audio ▸ Slave tempo: the other program's tempo counts, not the project's.
    pub slave_tempo: bool,
    /// Quarter notes this plays ahead of the other program (the plugin's Time offset).
    pub ahead: f64,
    pub routes: [Route; 16],
}

impl Transport {
    /// Another program plays Lemon Studio from here on: once, before anything plays, with the device set
    /// (`device::host_out::set`). The player goes to the thread that serves that program's blocks.
    pub fn join_host(&self) -> HostPlayer {
        let host = self.shared.host.get_or_init(|| Arc::new(Host { ppq: AtomicU16::new(96), ..Host::default() })).clone();
        self.ensure_started();
        HostPlayer { shared: self.shared.clone(), host, tx: self.tx.clone(), was: false, next: 0.0, waits: false, mine: None, put_back: 0, asked: Instant::now(), length: 0.0, rush: 0.0 }
    }

    /// Keeps what the other program's next start goes by up to date.
    pub fn host_follow(&self, f: &Follow) {
        let Some(h) = self.shared.host.get() else { return };
        let starts = Starts::from_prefs(&self.settings);
        h.pattern.store(if let PlayMode::Pattern(n) = f.mode { n } else { 0 }, Ordering::Relaxed);
        h.ppq.store(f.ppq, Ordering::Relaxed);
        h.own_tempo.store(!f.slave_tempo, Ordering::Relaxed);
        h.ahead.store(f.ahead.to_bits(), Ordering::Relaxed);
        h.truncated.store(starts.truncated, Ordering::Relaxed);
        h.reset.store(starts.reset, Ordering::Relaxed);
        if let Ok(mut r) = h.routes.lock() {
            *r = f.routes;
        }
    }
}
