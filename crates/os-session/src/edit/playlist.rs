// Copyright (C) 2026 ItsAlphaNeon
// Copyright (C) 2026 thacer13
// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The session's half of `crate::playlist`: what reads and changes the project, apart from the interface (specs
//! `roadmap/control-plane.md`, part 2, step 6).

#![allow(deprecated)] // writes the project directly (`crate::locked`; control-plane step 14 removes this)
#![allow(unused_imports)]

use crate::icon::ICONS;
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use os_model::{
    target, AutoMode, AutoPoint, Arrangement, Automation, Channel, ChannelKind, Clip, ClipSource, PlaylistTrack, Rgb, TimeMarker,
};

/// The icon `owner` shows: the project's (the channel's, the track's or the slot's `lemon_icon` / `slot_icons`, by
/// name; kept in `.lemon`).
pub fn icon_of(p: &os_model::Project, owner: IconOwner) -> Option<crate::icon::Icon> {
    let name = match owner {
        IconOwner::Channel(id) => p.channels.iter().find(|c| c.id.0 == id)?.lemon_icon.as_deref()?,
        IconOwner::Track(t) => p.mixer.iter().find(|m| m.index == t)?.lemon_icon.as_deref()?,
        IconOwner::Slot(t, k) => p.mixer.iter().find(|m| m.index == t)?.slot_icons.get(usize::from(k))?.as_deref()?,
    };
    crate::icon::ICONS.iter().find(|(n, _)| *n == name).map(|&(_, i)| i)
}

/// Sets (`None`: clears) the icon `owner` shows; the project is written only when it changes.
pub fn put_icon(s: &mut crate::session::Session, owner: IconOwner, icon: Option<crate::icon::Icon>) {
    let name = icon.and_then(|i| ICONS.iter().find(|(_, x)| *x == i)).map(|&(n, _)| n.to_string());
    s.project.write_if(|p| {
        let slot = match owner {
            IconOwner::Channel(id) => p.channels.iter_mut().find(|c| c.id.0 == id).map(|c| &mut c.lemon_icon),
            IconOwner::Track(t) => p.mixer.iter_mut().find(|m| m.index == t).map(|m| &mut m.lemon_icon),
            IconOwner::Slot(t, k) => p.mixer.iter_mut().find(|m| m.index == t).and_then(|m| m.slot_icons.get_mut(usize::from(k))),
        };
        slot.is_some_and(|v| std::mem::replace(v, name) != *v)
    });
}

/// The arrangement being edited, created (with FL's 500 default tracks) when the project has none.
pub fn arr_mut(s: &mut crate::session::Session) -> &mut Arrangement {
    if s.project.arrangements.is_empty() {
        s.project.get_mut().arrangements.push(os_flp::project::default_arrangement());
    }
    let a = s.project.get_mut().arrangement_mut().expect("not empty");
    while a.tracks.len() < usize::from(TRACKS) {
        let n = a.tracks.len() as u32 + 1;
        a.tracks.push(PlaylistTrack::new(n));
    }
    a
}

pub fn clips(s: &crate::session::Session) -> &[Clip] {
    s.project.arrangement().map(|a| a.clips.as_slice()).unwrap_or(&[])
}

pub fn markers(s: &crate::session::Session) -> &[TimeMarker] {
    s.project.arrangement().map(|a| a.markers.as_slice()).unwrap_or(&[])
}

/// Adds a marker among the others, which stay in position order as FL saves them (spec: flp/events/playlist.md
/// "Marker kinds"); returns its index.
pub fn add_marker(s: &mut crate::session::Session, m: TimeMarker) -> usize {
    sort_markers(s);
    let list = &mut arr_mut(s).markers;
    let i = list.partition_point(|o| o.position <= m.position);
    list.insert(i, m);
    s.dirty = true;
    i
}

/// Puts the markers in position order (markers on one tick keep theirs).
pub fn sort_markers(s: &mut crate::session::Session) {
    if let Some(a) = s.project.get_mut().arrangement_mut() {
        a.markers.sort_by_key(|m| m.position);
    }
}

/// The Start marker's tick, the later one of two (§7a; spec: audio/transport.md "Time markers in SONG mode").
pub fn start_marker(s: &crate::session::Session) -> Option<u32> {
    markers(s).iter().filter(|m| m.kind == TimeMarker::START).map(|m| m.position).max()
}

/// Move content right / left (§7a): marker `i`'s section (from it to the next marker) trades places with the section
/// after it (to the marker after that, or the song's end), or with the one before it (from the previous marker). The
/// clips that start in the two sections move, automation clips too, and so do the markers at their starts. False
/// when there is no section to trade with.
pub fn move_content(s: &mut crate::session::Session, i: usize, right: bool) -> bool {
    let Some(here) = markers(s).get(i).map(|m| m.position) else { return false };
    let mut cuts: Vec<u32> = markers(s).iter().map(|m| m.position).collect();
    cuts.sort_unstable();
    cuts.dedup();
    let end = clips(s).iter().map(|c| c.end()).max().unwrap_or(0);
    let k = cuts.partition_point(|&p| p < here);
    // Where the section from cut j ends: the next cut, else the song's end.
    let after = |j: usize| cuts.get(j + 1).copied().unwrap_or(end);
    let (a, b, c) = if right {
        let Some(&b) = cuts.get(k + 1) else { return false };
        (here, b, after(k + 1))
    } else {
        let Some(&a) = k.checked_sub(1).and_then(|j| cuts.get(j)) else { return false };
        (a, here, after(k))
    };
    if !(a < b && b < c) {
        return false;
    }
    let (first, second) = (b - a, c - b);
    let to = |t: u32| match t {
        _ if t >= a && t < b => Some(t + second),
        _ if t >= b && t < c => Some(t - first),
        _ => None,
    };
    let arr = arr_mut(s);
    for cl in &mut arr.clips {
        if let Some(t) = to(cl.position) {
            cl.position = t;
        }
    }
    for m in &mut arr.markers {
        if let Some(t) = to(m.position) {
            m.position = t;
        }
    }
    sort_markers(s);
    s.dirty = true;
    true
}

/// The group track leading track `t`'s group (§6a): the nearest ungrouped track above a grouped track.
pub fn group_track(s: &crate::session::Session, t: u16) -> Option<u16> {
    if t == 0 || !track_info(s, t).is_some_and(|x| x.grouped) {
        return None;
    }
    (0..t).rev().find(|&k| !track_info(s, k).is_some_and(|x| x.grouped))
}

/// Track `t` leads a group: it is not grouped and the track below it is.
pub fn is_group_track(s: &crate::session::Session, t: u16) -> bool {
    !track_info(s, t).is_some_and(|x| x.grouped) && track_info(s, t + 1).is_some_and(|x| x.grouped)
}

pub fn track_info(s: &crate::session::Session, t: u16) -> Option<&PlaylistTrack> {
    s.project.arrangement().and_then(|a| a.tracks.get(usize::from(t)))
}

pub fn track_on(s: &crate::session::Session, t: u16) -> bool {
    track_info(s, t).is_none_or(|t| t.enabled)
}

pub fn track_name(s: &crate::session::Session, t: u16) -> String {
    track_info(s, t).and_then(|t| t.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| format!("Track {}", t + 1))
}

pub fn ppq(s: &crate::session::Session) -> u32 {
    u32::from(s.project.ppq.max(4))
}

/// The project's bar in ticks (its time signature: `Project::bar_ticks`).
pub fn bar(s: &crate::session::Session) -> u32 {
    s.project.bar_ticks()
}

/// Four quarter notes: the span the playlist's zoom is counted in (`State::playlist_bar_w` is the width of this many
/// ticks, whatever the time signature), so the width of a tick does not change with it.
pub fn ref_bar(s: &crate::session::Session) -> u32 {
    ppq(s) * 4
}

/// The song's bars. The project's bar from the start; a time-signature marker of the arrangement starts bars of its
/// own length at its position (the bar it lands in is cut short there), as a pattern's marker sets the pattern's bars
/// (spec: ui/pattern-time-signature.md). Bar numbers count from 0.
#[derive(Debug, Clone)]
pub struct Bars {
    /// First segment `(0, bar length in ticks)` stored inline so projects without signature markers allocate nothing.
    first: (u32, u32),
    /// Additional signature-change segments `(first tick, bar length in ticks)`, ascending after `first`.
    extra: Vec<(u32, u32)>,
}

impl Bars {
    pub fn new(s: &crate::session::Session) -> Bars {
        let mut first = (0u32, s.project.bar_ticks());
        let all = markers(s);
        let has_sig = all.iter().any(|m| m.kind == TimeMarker::SIGNATURE && m.numerator > 0 && m.denominator > 0);
        if !has_sig {
            return Bars { first, extra: Vec::new() };
        }
        let ppq = u32::from(s.project.ppq.max(1));
        let mut marks: Vec<&TimeMarker> = all.iter().filter(|m| m.kind == TimeMarker::SIGNATURE && m.numerator > 0 && m.denominator > 0).collect();
        marks.sort_by_key(|m| m.position);
        let mut extra: Vec<(u32, u32)> = Vec::with_capacity(marks.len());
        for m in marks {
            let len = (ppq * 4 * u32::from(m.numerator) / u32::from(m.denominator)).max(1);
            if m.position == 0 {
                first.1 = len;
            } else {
                match extra.last_mut() {
                    Some(l) if l.0 == m.position => l.1 = len,
                    _ => extra.push((m.position, len)),
                }
            }
        }
        Bars { first, extra }
    }

    #[inline]
    fn len(&self) -> usize {
        1 + self.extra.len()
    }

    #[inline]
    fn get(&self, i: usize) -> Option<(u32, u32)> {
        if i == 0 { Some(self.first) } else { self.extra.get(i - 1).copied() }
    }

    #[inline]
    fn at(&self, i: usize) -> (u32, u32) {
        if i == 0 { self.first } else { self.extra[i - 1] }
    }

    #[inline]
    fn seg(&self, t: u32) -> usize {
        if self.extra.is_empty() { 0 } else { self.extra.partition_point(|&(st, _)| st <= t) }
    }

    /// How many bars segment `i` holds (the last one cut short counts), `None` for the open-ended last segment.
    fn count(&self, i: usize) -> Option<u32> {
        let (st, len) = self.at(i);
        self.get(i + 1).map(|n| (n.0 - st).div_ceil(len))
    }

    /// The start of the bar `t` is in.
    pub fn floor(&self, t: u32) -> u32 {
        let (st, len) = self.at(self.seg(t));
        st + (t - st) / len * len
    }

    /// The grid line after `tick`. A signature marker starts a new grid at its exact position.
    pub fn next_grid(&self, tick: u32, unit: Option<u32>) -> Option<u32> {
        let segment = self.seg(tick);
        let (start, len) = self.at(segment);
        let bar = start + (tick - start) / len * len;
        let step = unit.unwrap_or(len).max(1);
        let within = step - (tick - bar) % step;
        let next_bar = len - (tick - bar);
        let delta = self.get(segment + 1).map_or(within.min(next_bar), |(marker, _)| {
            within.min(next_bar).min(marker - tick)
        });
        tick.checked_add(delta)
    }

    /// The nearest bar line to `t` (halfway goes up).
    pub fn nearest(&self, t: f32) -> u32 {
        let t = t.max(0.0);
        let f = self.floor(t as u32);
        let i = self.seg(f);
        let (_, len) = self.at(i);
        let next = self.get(i + 1).map_or(f + len, |n| (f + len).min(n.0));
        if t - f as f32 >= (next - f) as f32 / 2.0 { next } else { f }
    }

    /// The number of the bar `t` is in.
    pub fn index(&self, t: u32) -> i32 {
        let i = self.seg(t);
        let before: u32 = (0..i).filter_map(|k| self.count(k)).sum();
        let (st, len) = self.at(i);
        (before + (t - st) / len) as i32
    }

    /// Visits each bar overlapping `t0..t1` as `(number, first tick, length)` without allocating.
    pub fn for_each_line(&self, t0: u32, t1: u32, mut f: impl FnMut(i32, u32, u32)) {
        let first = self.seg(t0);
        let mut before: u32 = (0..first).filter_map(|k| self.count(k)).sum();
        for i in first..self.len() {
            let (st, len) = self.at(i);
            let end = self.get(i + 1).map(|n| n.0);
            if st >= t1 {
                break;
            }
            let mut k = if i == first { (t0 - st) / len } else { 0 };
            loop {
                let at = st + k * len;
                if at >= t1 || end.is_some_and(|e| at >= e) {
                    break;
                }
                f((before + k) as i32, at, end.map_or(len, |e| len.min(e - at)));
                k += 1;
            }
            before += self.count(i).unwrap_or(0);
        }
    }

    /// The bars that overlap `t0..t1`: (number, first tick, length).
    pub fn lines(&self, t0: u32, t1: u32) -> Vec<(i32, u32, u32)> {
        let mut out = Vec::new();
        self.for_each_line(t0, t1, |b, at, len| out.push((b, at, len)));
        out
    }
}

pub fn channel_of(s: &crate::session::Session, ch: u16) -> Option<&Channel> {
    s.project.channel(ch)
}

/// The rack row of the channel an audio clip plays (`None` for pattern and automation clips).
pub fn audio_clip_row(s: &crate::session::Session, c: &Clip) -> Option<usize> {
    let ClipSource::Channel(ch) = c.source else { return None };
    s.project.channels.iter().position(|x| x.index == ch && x.kind.is_sampler())
}

pub fn source_name(s: &crate::session::Session, src: ClipSource) -> String {
    match src {
        ClipSource::Pattern(n) => s.project.pattern(n).and_then(|p| p.name.clone()).unwrap_or_else(|| format!("Pattern {n}")),
        ClipSource::Channel(c) => channel_of(s, c).and_then(|ch| ch.name.clone()).unwrap_or_else(|| format!("Channel {}", c + 1)),
    }
}

pub fn source_color(s: &crate::session::Session, src: ClipSource) -> Option<Rgb> {
    match src {
        ClipSource::Pattern(n) => s.project.pattern(n).and_then(|p| p.color),
        ClipSource::Channel(c) => channel_of(s, c).and_then(|ch| ch.color),
    }
}

/// The colour an audio or automation clip's title strip and waveform take: its channel's colour as the file stores
/// it (custom or not), else a pastel picked from the channel's name (spec: ui/playlist.md §2, "Channel-colour rule").
/// `None` for pattern clips (neutral titles).
pub fn clip_tint(s: &crate::session::Session, src: ClipSource) -> Option<Rgb> {
    let ClipSource::Channel(c) = src else { return None };
    let ch = channel_of(s, c)?;
    ch.color.or(ch.rack.stored_color).or_else(|| Some(pastel(ch.name.as_deref().or(ch.sample_path.as_deref()).unwrap_or(""))))
}

pub fn source_kind(s: &crate::session::Session, src: ClipSource) -> PickKind {
    match src {
        ClipSource::Pattern(_) => PickKind::Pattern,
        ClipSource::Channel(c) => match channel_of(s, c).map(|ch| ch.kind) {
            Some(ChannelKind::Automation) => PickKind::Automation,
            _ => PickKind::Audio,
        },
    }
}

/// How fast an audio clip's channel goes through its sample: its stretch in any method (§9b, audio/time-stretch.md),
/// times the channel's pitch where that moves the sample (no stretch time, not a realtime method), as the engine
/// plays it (audio/audio-clips.md "Length for the song").
pub fn audio_speed(s: &crate::session::Session, src: ClipSource) -> f64 {
    let ClipSource::Channel(c) = src else { return 1.0 };
    let Some(ch) = channel_of(s, c) else { return 1.0 };
    let sound = &ch.sound;
    let stretch = if sound.stretch == [0; 4] {
        1.0
    } else {
        // A fitted time needs the sample's duration (the multiplier alone does not).
        let duration = if sound.stretch_time().is_some() { sample_secs(s, ch) } else { 0.0 };
        1.0 / sound.stretch_factor(duration, s.project.tick_tempo(s.tempo()))
    };
    if !pitch_moves_speed(sound) {
        return stretch;
    }
    let main = ch.misc.main_pitch.then(|| i32::from(s.project.main_pitch.unwrap_or(0)));
    let cents = f64::from(os_engine::laws::channel_pitch(f64::from(ch.pitch_cents), ch.misc.fine, ch.misc.root, main)) + 6000.0;
    stretch * os_engine::laws::cents_rate(cents)
}

/// Whether a pitch plays the channel's sample faster or slower (Resample and the methods that stretch first), rather
/// than keeping its length (the realtime stretch methods).
fn pitch_moves_speed(sound: &os_model::ChannelSound) -> bool {
    sound.channel_pitch_applies() && !os_model::stretch_mode::realtime(sound.stretch_mode())
}

/// How much faster audio clip `c` plays its sample for its own pitch: `2^(cents / 1200)` where a pitch moves the
/// speed, 1 where the channel keeps the length (spec: ui/audio-clip-pitch-reverse.md "How it plays").
pub fn clip_pitch_speed(s: &crate::session::Session, c: &Clip) -> f64 {
    let ClipSource::Channel(ch) = c.source else { return 1.0 };
    match channel_of(s, ch) {
        Some(ch) if c.pitch_cents() != 0 && pitch_moves_speed(&ch.sound) => os_engine::laws::cents_rate(f64::from(c.pitch_cents())),
        _ => 1.0,
    }
}

/// Works every audio clip's length out again from its trims and its channel's stretch, pitch and the tempo, as FL
/// does (the stored length is not used for an audio clip): each trim point becomes ticks on its own, rounded; an
/// untrimmed clip spans the whole sample (ui/playlist.md §9c, audio/audio-clips.md). Clips whose sample is not
/// loaded keep their length. Returns whether a length changed. (The app's tick uses `audio_fits` + `fit_clips`.)
#[cfg(any(test, feature = "test-util"))]
pub fn fit_audio(s: &mut crate::session::Session) -> bool {
    audio_fits(s).is_some_and(|fits| fit_clips(&mut s.project.get_mut().arrangements, &fits))
}

/// The fits of every channel with clips (`fit_audio`); `None` while waveforms are loading.
pub fn audio_fits(s: &crate::session::Session) -> Option<Fits> {
    if s.samples.wait {
        return None;
    }
    let mut per = Fits::new();
    for a in &s.project.arrangements {
        for c in &a.clips {
            let ClipSource::Channel(ch) = c.source else { continue };
            if per.contains_key(&ch) {
                continue;
            }
            let fit = (source_kind(s, c.source) == PickKind::Audio)
                .then(|| channel_of(s, ch))
                .flatten()
                .map(|x| AudioFit { ticks: audio_ticks(s, x), ms: sample_secs(s, x) * 1000.0, natural_rate: natural_audio_rate(s, x) })
                .filter(|fit| fit.ms > 0.0 && fit.ticks > 0.0 && fit.ticks.is_finite());
            per.insert(ch, fit);
        }
    }
    Some(per)
}

/// The project's automatic crossfades were switched (`App::toggle_auto_crossfades`): turned off, the crossfades'
/// lengths go to 0 and their tensions stay; turned on, they are set from the overlaps on the next tick.
pub fn crossfades_switched(s: &mut crate::session::Session) {
    if !os_model::crossfade::on(&s.project) {
        os_model::crossfade::clear(s.project.get_mut());
    }
    s.dirty = true;
}

/// The channel's whole sample in ticks, unrounded: the stretch time (whole 1/192 beats) or the sample's duration at
/// the tempo, times the multiplier, over the channel pitch's rate where that moves the sample (`audio_speed`). 0 while
/// the waveform is not loaded.
pub fn audio_ticks(s: &crate::session::Session, ch: &os_model::Channel) -> f64 {
    let secs = sample_secs(s, ch);
    if secs <= 0.0 {
        return 0.0;
    }
    let sound = &ch.sound;
    let ppq = f64::from(ppq(s));
    let base = match sound.stretch_time() {
        Some(_) => f64::from(f32::from_bits(sound.stretch[0])) * ppq / 192.0,
        None => secs * s.project.tick_tempo(s.tempo().max(1.0)) / 60.0 * ppq,
    };
    let ticks = base * sound.stretch_multiplier();
    if !sound.channel_pitch_applies() || os_model::stretch_mode::realtime(sound.stretch_mode()) {
        return ticks;
    }
    let main = ch.misc.main_pitch.then(|| i32::from(s.project.main_pitch.unwrap_or(0)));
    let cents = f64::from(os_engine::laws::channel_pitch(f64::from(ch.pitch_cents), ch.misc.fine, ch.misc.root, main)) + 6000.0;
    ticks / os_engine::laws::cents_rate(cents)
}

/// Seconds the channel's sample lasts (0 while its waveform is not loaded).
pub fn sample_secs(s: &crate::session::Session, ch: &os_model::Channel) -> f64 {
    ch.sample_path.as_deref().and_then(|p| s.samples.wave(&s.settings, p)).map_or(0.0, |w| w.secs())
}

/// Seconds per tick at the project tempo (the ticks run at `Project::tick_tempo`).
pub fn secs_per_tick(s: &crate::session::Session) -> f64 {
    60.0 / s.project.tick_tempo(s.tempo().max(1.0)) / f64::from(ppq(s))
}

/// Natural length of a source in ticks: a pattern's length (its bars, the engine's rule: `Project::pattern_length`,
/// spec: audio/song-structure.md), a sample's duration, an automation's last point.
pub fn source_len(s: &crate::session::Session, src: ClipSource) -> u32 {
    let bar = bar(s);
    match src {
        ClipSource::Pattern(n) => s.project.pattern_length(n),
        ClipSource::Channel(c) => {
            if let Some(a) = s.project.automation(c) {
                let beats = a.points.last().map_or(0.0, |p| p.beat);
                return ((beats * f64::from(ppq(s))).round() as u32).max(ppq(s));
            }
            // The whole sample at the channel's speed (`fit_audio`).
            let t = channel_of(s, c).map_or(0.0, |ch| audio_ticks(s, ch));
            if t > 0.0 && t.is_finite() { (t.round() as u32).max(1) } else { bar }
        }
    }
}

/// Pattern `n`'s length changed from `old` (its time signature, spec: ui/pattern-time-signature.md §5): its clips that
/// were not resized by hand (uncut, at the old natural length) take the new one, in every arrangement.
pub fn refit_pattern_clips(s: &mut crate::session::Session, n: u16, old: u32) {
    let new = s.project.pattern_length(n);
    for a in &mut s.project.get_mut().arrangements {
        for c in a.clips.iter_mut().filter(|c| c.source == ClipSource::Pattern(n) && c.window.is_none() && c.length == old) {
            c.length = new;
        }
    }
    s.dirty = true;
}

/// A clip's window in its source's unit (pattern ticks, audio ms, automation beats), filled in when unset.
pub fn window(s: &crate::session::Session, c: &Clip) -> (f64, f64) {
    c.window.unwrap_or_else(|| (0.0, clip_to_src(s, c, f64::from(c.length))))
}

pub(crate) fn natural_audio_rate(s: &crate::session::Session, channel: &os_model::Channel) -> bool {
    channel.sound.stretch_time().is_none() && (audio_speed(s, ClipSource::Channel(channel.index)) - 1.0).abs() < 1e-9
}

/// Sample effects that preserve an audio interval under reversal. Whole-file gain, DC removal, peak
/// normalization and per-sample polarity, clipping, and swap commute with reversal.
pub fn reversible_sample_fx(mut fx: os_model::SampleFx) -> bool {
    let defaults = os_model::SampleFx::default();
    fx.flags &= !(os_model::SampleFx::REVERSE | os_model::SampleFx::CLIP | os_model::SampleFx::SWAP);
    fx.boost = 0;
    fx.polarity = false;
    fx.normalize = false;
    fx.remove_dc = false;
    fx.loop_follows_reverse = false;
    fx.ring_freq = defaults.ring_freq;
    fx.reverb_type = defaults.reverb_type;
    fx == defaults
}

/// Source units per clip tick. A measured placement uses the duration of its sample or explicit source window.
pub fn clip_to_src(s: &crate::session::Session, c: &Clip, ticks: f64) -> f64 {
    if let (Some(length), ClipSource::Channel(ch)) = (c.timeline_length, c.source)
        && let Some(channel) = channel_of(s, ch).filter(|ch| natural_audio_rate(s, ch))
    {
        let ms = c.window.map_or_else(|| sample_secs(s, channel) * 1000.0, |(a, b)| b - a);
        if ms > 0.0 {
            return ticks * ms / f64::from(length.max(1));
        }
    }
    to_src(s, c.source, ticks)
}

/// Places a newly generated whole audio file over its measured timeline span without changing its playback rate.
/// Call within the edit that created the clip so its placement and span undo together.
pub fn preserve_timeline_length(s: &mut crate::session::Session, index: usize, length: u32) -> bool {
    let Some(clip) = clips(s).get(index) else { return false };
    let ClipSource::Channel(channel) = clip.source else { return false };
    if length == 0 || !channel_of(s, channel).is_some_and(|channel| channel.kind == ChannelKind::AudioClip) {
        return false;
    }
    let clip = &mut arr_mut(s).clips[index];
    clip.length = length;
    clip.window = None;
    clip.timeline_length = Some(length);
    s.touched.clips = true;
    s.dirty = true;
    true
}

/// Ticks to the source's unit.
pub fn to_src(s: &crate::session::Session, src: ClipSource, ticks: f64) -> f64 {
    match source_kind(s, src) {
        PickKind::Pattern => ticks,
        PickKind::Audio => ticks * secs_per_tick(s) * 1000.0 * audio_speed(s, src),
        PickKind::Automation => ticks / f64::from(ppq(s)),
    }
}

/// Undo snapshot of everything the playlist edits: a step of the project's undo history (`crate::history`).
pub fn snapshot(s: &mut crate::session::Session) {
    snapshot_as(s, ARRANGER_EDIT);
}

/// The undo step of most playlist edits.
pub const ARRANGER_EDIT: &str = "Arranger edit";

/// `snapshot`, the step named `name` (as the browser's History lists it; spec: ui/settings-choices.md "Undo history:
/// the four checks (2026-10-16)").
pub fn snapshot_as(s: &mut crate::session::Session, name: &'static str) {
    arr_mut(s);
    let snap = crate::history::Snap::Playlist(Box::new(capture(s)));
    crate::history::record(s, name, snap);
}

/// The playlist's undo state now (`snapshot`).
pub fn capture(s: &crate::session::Session) -> Snapshot {
    let (clips, markers, tracks) = s.project.arrangement().map(|a| (a.clips.clone(), a.markers.clone(), a.tracks.clone())).unwrap_or_default();
    let stretch = s.project.channels.iter().map(|c| (c.sound.stretch, c.mixer_track)).collect();
    (clips, markers, tracks, s.project.automations.clone(), stretch)
}

/// Puts an undo state back (undo and redo, `crate::history`).
pub fn restore(s: &mut crate::session::Session, (c, m, t, a, st): Snapshot) {
    let arr = arr_mut(s);
    arr.clips = c;
    arr.markers = m;
    arr.tracks = t;
    s.project.get_mut().automations = a;
    for (ch, (v, m)) in s.project.get_mut().channels.iter_mut().zip(st) {
        ch.sound.stretch = v;
        ch.mixer_track = m;
    }
    s.touched.views.push(crate::session::View::ClipsCleared);
    s.dirty = true;
}

/// `idx` plus every clip that shares a group with one of them (grouped clips select and move as one, §3a); just `idx`
/// while Enable groups is off (spec: ui/enable-groups.md §3).
pub fn with_groups(s: &crate::session::Session, mut idx: Vec<usize>) -> Vec<usize> {
    if !crate::enable_groups::on() {
        return idx;
    }
    let groups: Vec<u16> = idx.iter().filter_map(|&i| clips(s).get(i)).map(Clip::group).filter(|&g| g != 0).collect();
    if groups.is_empty() {
        return idx;
    }
    for (i, c) in clips(s).iter().enumerate() {
        if groups.contains(&c.group()) && !idx.contains(&i) {
            idx.push(i);
        }
    }
    idx
}

/// Copies of grouped clips (`from..` in the clip list) form new groups of their own, numbered as Shift+G numbers
/// a new group (§3a).
pub fn regroup_copies(s: &mut crate::session::Session, from: usize) {
    let arr = arr_mut(s);
    let mut used: Vec<u16> = arr.clips[..from.min(arr.clips.len())].iter().map(Clip::group).collect();
    let mut map: HashMap<u16, u16> = HashMap::new();
    for c in arr.clips.iter_mut().skip(from) {
        c.id = os_model::Id::NONE;
        let g = c.group();
        if g != 0 {
            let n = *map.entry(g).or_insert_with(|| {
                let n = free_group(&used);
                used.push(n);
                n
            });
            c.set_group(n);
        }
    }
    regroup_take_copies(s, from, false);
}

/// Copy take groups to fresh project-wide group IDs, keeping the original lane numbers and mute states. Isolated
/// lanes copied by a Playlist gesture are ordinary audio clips. Merging in an arrangement keeps its entire take state.
pub fn regroup_take_copies(s: &mut crate::session::Session, from: usize, keep_single_lane: bool) {
    let Some(copies) = clips(s).get(from..) else { return };
    let mut single_lanes = HashMap::new();
    for take in copies.iter().filter_map(|clip| clip.recording) {
        single_lanes.entry(take.group)
            .and_modify(|lane| {
                if *lane != Some(take.lane) {
                    *lane = None;
                }
            })
            .or_insert(Some(take.lane));
    }
    if single_lanes.is_empty() {
        return;
    }
    let used: std::collections::HashSet<_> = s.project.arrangements.iter().flat_map(|a| &a.clips)
        .filter_map(|clip| clip.recording.map(|take| take.group)).collect();
    let mut fresh = (1..).filter(|group| !used.contains(group));
    let mut groups = HashMap::new();
    for clip in arr_mut(s).clips.iter_mut().skip(from) {
        if let Some(mut take) = clip.recording {
            clip.recording = if keep_single_lane || single_lanes[&take.group].is_none() {
                take.group = *groups.entry(take.group).or_insert_with(|| fresh.next().expect("available take group"));
                Some(take)
            } else {
                None
            };
        }
    }
}

/// Copies of the moved clips `orig` (index, clip as the move began) for a held click's pick-up (spec:
/// ui/settings-choices.md "Input: Click-and-hold and both mouse buttons (2026-10-16)"): the originals go back to where
/// they were and the copies are added after every clip, grouped copies in groups of their own as a Shift+drag's are.
/// Returns the copies.
pub fn clone_clips(s: &mut crate::session::Session, orig: &[(usize, Clip)]) -> Vec<(usize, Clip)> {
    let arr = arr_mut(s);
    for &(i, o) in orig {
        if let Some(c) = arr.clips.get_mut(i) {
            c.position = o.position;
            c.track = o.track;
        }
    }
    let first = arr.clips.len();
    for &(_, o) in orig {
        let mut cp = o;
        cp.set_id(0);
        arr.clips.push(cp);
    }
    regroup_copies(s, first);
    s.dirty = true;
    clips(s).iter().enumerate().skip(first).map(|(i, c)| (i, *c)).collect()
}

/// An active automation LFO, or one whose continued phase must survive while switched off.
fn continues_automation_lfo(s: &crate::session::Session, clip: &Clip) -> bool {
    let ClipSource::Channel(channel) = clip.source else { return false };
    s.project.automation(channel).is_some_and(|a| a.lfo.on() || clip.automation_lfo_ticks != 0)
}

/// The pieces between consecutive boundaries, which include the clip's start and end. Each piece uses the
/// original source window so additional cuts cannot move the boundaries of a clocked recording.
pub fn slice_pieces<'a>(s: &'a crate::session::Session, c: Clip, boundaries: &'a [u32]) -> impl Iterator<Item = Clip> + 'a {
    let audio = source_kind(s, c.source) == PickKind::Audio;
    let continue_lfo = continues_automation_lfo(s, &c);
    let measured = audio && !c.reversed() && c.timeline_length == Some(c.length);
    let timing = match c.source {
        ClipSource::Channel(channel) if measured => crate::track_rec::take_timing(s, channel),
        _ => None,
    };
    let (w0, w1) = play_window(s, &c);
    let (rate, reverse) = clip_rate(s, &c);
    let offset = move |tick| {
        let ticks = f64::from(tick - c.position);
        if audio { rate * ticks } else { to_src(s, c.source, ticks) }
    };
    boundaries.windows(2).map(move |pair| {
        let (start, end) = (pair[0], pair[1]);
        let mut piece = if measured {
            crate::track_rec::take_piece(s, c, start, end, timing.as_deref())
        } else {
            let (a, b) = if reverse {
                let a = if end == c.end() { w0 } else { (w1 - offset(end)).max(w0) };
                (a, (w1 - offset(start)).max(a))
            } else {
                let a = if audio { (w0 + offset(start)).min(w1) } else { w0 + offset(start) };
                let b = w0 + offset(end);
                (a, if end == c.end() { w1.max(a) } else if audio { b.min(w1) } else { b })
            };
            let mut part = Clip { position: start, length: end - start, window: Some((a, b)), timeline_length: None, ..c };
            if audio {
                if start != c.position {
                    part.set_fade_in(None);
                }
                if end != c.end() {
                    part.set_fade_out(None);
                }
            }
            part
        };
        if start != c.position {
            if continue_lfo {
                piece.automation_lfo_ticks = c.automation_lfo_ticks.saturating_add(start - c.position);
            }
            piece.id = os_model::Id::NONE;
            piece.set_id(0);
        }
        piece
    })
}

/// Split clip `i` at `tick` (inside it); the right part keeps the content in place. Returns the new clip's index.
pub fn split(s: &mut crate::session::Session, i: usize, tick: u32) -> Option<usize> {
    let c = *clips(s).get(i)?;
    if tick <= c.position || tick >= c.end() {
        return None;
    }
    let (left, right) = {
        let boundaries = [c.position, tick, c.end()];
        let mut parts = slice_pieces(s, c, &boundaries);
        (parts.next()?, parts.next()?)
    };
    let a = arr_mut(s);
    a.clips[i] = left;
    a.clips.push(right);
    let n = a.clips.len();
    s.dirty = true;
    Some(n - 1)
}

/// Slice every clip crossing `tick` on tracks `t0..=t1`.
pub fn slice(s: &mut crate::session::Session, tick: u32, t0: u16, t1: u16) -> usize {
    let hit: Vec<usize> = clips(s).iter().enumerate().filter(|(_, c)| c.track >= t0 && c.track <= t1 && c.position < tick && c.end() > tick).map(|(i, _)| i).collect();
    hit.iter().filter(|&&i| split(s, i, tick).is_some()).count()
}

/// [`slice`], and the smaller part of every clip cut goes (the left one of two equal parts).
pub fn slice_trim(s: &mut crate::session::Session, tick: u32, t0: u16, t1: u16) -> usize {
    let hit: Vec<usize> = clips(s).iter().enumerate().filter(|(_, c)| c.track >= t0 && c.track <= t1 && c.position < tick && c.end() > tick).map(|(i, _)| i).collect();
    let mut gone: Vec<usize> = hit.iter().filter_map(|&i| {
        let right = split(s, i, tick)?;
        Some(if clips(s)[i].length > clips(s)[right].length { right } else { i })
    }).collect();
    let n = gone.len();
    gone.sort_unstable();
    for i in gone.into_iter().rev() {
        arr_mut(s).clips.remove(i);
    }
    n
}

/// How much of its source clip `c` goes through per tick (`to_src` of one tick, times an audio clip's own pitch speed,
/// `clip_pitch_speed`) and whether it plays its window backwards (a reversed audio clip, spec:
/// ui/audio-clip-pitch-reverse.md "How it plays"). Splits, trims and slips keep the content in place with these.
pub fn clip_rate(s: &crate::session::Session, c: &Clip) -> (f64, bool) {
    if source_kind(s, c.source) != PickKind::Audio {
        return (to_src(s, c.source, 1.0), false);
    }
    (clip_to_src(s, c, 1.0) * clip_pitch_speed(s, c), c.reversed())
}

/// The full source interval used in playback. An untrimmed audio clip spans the sample, regardless of its playlist length.
pub fn play_window(s: &crate::session::Session, c: &Clip) -> (f64, f64) {
    match (c.window, sample_ms(s, c)) {
        (None, Some(end)) if source_kind(s, c.source) == PickKind::Audio => (0.0, end),
        _ => window(s, c),
    }
}

/// The sample's length in window units (ms) for an audio clip, when its waveform is loaded.
fn sample_ms(s: &crate::session::Session, c: &Clip) -> Option<f64> {
    let ClipSource::Channel(ch) = c.source else { return None };
    let ms = channel_of(s, ch).map_or(0.0, |ch| sample_secs(s, ch)) * 1000.0;
    (ms > 0.0).then_some(ms)
}

/// Move the content of a clip by `dt` ticks inside it (Slip tool).
pub fn slip(s: &mut crate::session::Session, i: usize, orig: &Clip, dt: i64) {
    let (w0, w1) = play_window(s, orig);
    if dt != 0 && !orig.reversed() && orig.timeline_length == Some(orig.length)
        && let Some(source) = crate::track_rec::slip_take_window(s, orig, (w0, w1), -(dt as f64))
        && let Some(clip) = arr_mut(s).clips.get_mut(i)
    {
        let window = if source == (w0, w1) { orig.window } else { Some(source) };
        if clip.window != window || clip.timeline_length != orig.timeline_length {
            clip.window = window;
            clip.timeline_length = orig.timeline_length;
            s.dirty = true;
        }
        return;
    }
    let (rate, rev) = clip_rate(s, orig);
    // A reversed clip's content moves right when its window moves later in the sample.
    let d = rate * if rev { dt as f64 } else { -dt as f64 };
    let (mut a, mut b) = (w0 + d, w1 + d);
    if a < 0.0 {
        b -= a;
        a = 0.0;
    }
    // A reversed clip starts at its window's end, which stops at the sample's end as a forward clip's start stops at
    // the sample's start.
    if let Some(end) = sample_ms(s, orig).filter(|&end| rev && b > end) {
        a = (a - (b - end)).max(0.0);
        b = end;
    }
    if let Some(c) = arr_mut(s).clips.get_mut(i) {
        c.timeline_length = orig.timeline_length.filter(|_| dt == 0);
        c.window = if c.timeline_length.is_some() { orig.window } else { Some((a, b)) };
    }
    s.dirty = true;
}

/// An inward trim of a capture with a stored clock keeps its measured span and exact source boundaries.
fn trim_measured(s: &mut crate::session::Session, i: usize, orig: &Clip, pos: u32, len: u32) -> bool {
    let ClipSource::Channel(channel) = orig.source else { return false };
    if orig.timeline_length != Some(orig.length) || source_kind(s, orig.source) != PickKind::Audio {
        return false;
    }
    let Some(timing) = crate::track_rec::take_timing(s, channel) else { return false };
    let span = crate::track_rec::take_window(s, orig, pos, pos + len, Some(&timing));
    let Some(clip) = arr_mut(s).clips.get_mut(i) else { return false };
    (clip.position, clip.length, clip.timeline_length, clip.window) = (pos, len, Some(len), Some(span));
    s.dirty = true;
    true
}

/// Restore a trimmed edge using its original clock. The opposite source edge stays anchored.
fn extend_measured(s: &mut crate::session::Session, i: usize, orig: &Clip, delta: i64) -> bool {
    if orig.timeline_length != Some(orig.length) || source_kind(s, orig.source) != PickKind::Audio {
        return false;
    }
    let Some((applied, span)) = crate::track_rec::extend_take_window(s, orig, delta) else { return false };
    let Some(clip) = arr_mut(s).clips.get_mut(i) else { return false };
    clip.position = (i64::from(orig.position) + applied.min(0)) as u32;
    clip.length = orig.length + applied.unsigned_abs() as u32;
    clip.timeline_length = Some(clip.length);
    clip.window = if applied == 0 { orig.window } else { Some(span) };
    s.dirty = true;
    true
}

/// Resize from the right: the window end follows the length.
pub fn resize_right(s: &mut crate::session::Session, i: usize, orig: &Clip, len: u32) {
    if !orig.reversed() && len.max(1) < orig.length && trim_measured(s, i, orig, orig.position, len.max(1)) {
        return;
    }
    if !orig.reversed() && len > orig.length && extend_measured(s, i, orig, i64::from(len - orig.length)) {
        return;
    }
    let (w0, w1) = play_window(s, orig);
    let (rate, rev) = clip_rate(s, orig);
    let span = rate * f64::from(len);
    // A reversed clip's right edge is its window's start.
    let audio = source_kind(s, orig.source) == PickKind::Audio;
    let trimming = audio && len < orig.length;
    let w = if rev {
        ((w1 - span).max(if trimming { w0 } else { 0.0 }), w1)
    } else {
        (w0, if trimming { (w0 + span).min(w1) } else { w0 + span })
    };
    // An audio clip without trims plays its whole sample (`fit_audio`), and an uncut pattern clip its whole pattern
    // whatever its length (spec: audio/song-structure.md): resized, either gets a window and plays only that. An
    // unset automation window already means "from the start for the clip's length".
    let cuts = match orig.source {
        ClipSource::Pattern(_) => true,
        ClipSource::Channel(_) => source_kind(s, orig.source) == PickKind::Audio,
    };
    if let Some(c) = arr_mut(s).clips.get_mut(i) {
        c.length = len.max(1);
        c.timeline_length = orig.timeline_length.filter(|_| c.length == orig.length);
        if c.timeline_length.is_some() {
            c.window = orig.window;
        } else if orig.window.is_some() || cuts {
            c.window = Some(w);
        }
    }
    s.dirty = true;
}

/// Resize from the left (trim start): the content stays in place (§2a).
pub fn resize_left(s: &mut crate::session::Session, i: usize, orig: &Clip, dt: i64) {
    if !orig.reversed() && dt < 0 && extend_measured(s, i, orig, dt.max(-i64::from(orig.position))) {
        return;
    }
    let (w0, w1) = play_window(s, orig);
    let (rate, rev) = clip_rate(s, orig);
    // The window start may not go below the source start; a reversed clip's left edge is its window's end, which
    // may not go past the sample's end (when its length is known).
    let room = if rev { sample_ms(s, orig).map_or(f64::INFINITY, |end| (end - w1).max(0.0)) } else { w0 };
    let min_dt = if room.is_finite() { -(room / rate).floor() as i64 } else { i64::MIN };
    let dt = dt.max(min_dt).max(-i64::from(orig.position)).min(i64::from(orig.length) - 1);
    if !rev && dt > 0 && trim_measured(s, i, orig, orig.position + dt as u32, orig.length - dt as u32) {
        return;
    }
    let d = rate * dt as f64;
    let start = (w0 + d).max(0.0);
    let w = if rev { (w0, (w1 - d).max(w0)) } else if source_kind(s, orig.source) == PickKind::Audio {
        (start.min(w1), w1)
    } else { (start, w1) };
    let lfo_ticks = if continues_automation_lfo(s, orig) {
        (i64::from(orig.automation_lfo_ticks) + dt).clamp(0, i64::from(u32::MAX)) as u32
    } else {
        orig.automation_lfo_ticks
    };
    if let Some(c) = arr_mut(s).clips.get_mut(i) {
        c.position = (i64::from(orig.position) + dt) as u32;
        c.length = (i64::from(orig.length) - dt) as u32;
        c.automation_lfo_ticks = lfo_ticks;
        c.timeline_length = orig.timeline_length.filter(|_| dt == 0);
        c.window = if c.timeline_length.is_some() { orig.window } else { Some(w) };
    }
    s.dirty = true;
}

/// Ripple edit: the end (or with `end` false the start) moves by `dt` with the content at it; the other end keeps its
/// place and shows more or less of the source, as far as there is any.
pub fn ripple(s: &mut crate::session::Session, i: usize, orig: &Clip, dt: i64, end: bool) {
    let dt = if end { dt.max(1 - i64::from(orig.length)) } else { dt.clamp(-i64::from(orig.position), i64::from(orig.length) - 1) };
    if end {
        // The content's start moves the other way, as when the start is dragged; there the song's start is no limit.
        let shift = u32::try_from(dt).unwrap_or(0).saturating_sub(orig.position);
        let at = Clip { position: orig.position + shift, ..*orig };
        resize_left(s, i, &at, -dt);
    } else {
        resize_right(s, i, orig, (i64::from(orig.length) - dt) as u32);
    }
    if let Some(c) = arr_mut(s).clips.get_mut(i) {
        c.position = if end { orig.position } else { (i64::from(orig.position) + dt) as u32 };
    }
}

/// Swap two tracks with their clips.
pub fn swap_tracks(s: &mut crate::session::Session, a: u16, b: u16) {
    let arr = arr_mut(s);
    let (ta, tb) = (arr.tracks[usize::from(a)].clone(), arr.tracks[usize::from(b)].clone());
    arr.tracks[usize::from(a)] = PlaylistTrack { number: ta.number, ..tb };
    arr.tracks[usize::from(b)] = PlaylistTrack { number: tb.number, ..ta };
    for c in &mut arr.clips {
        if c.track == a {
            c.track = b;
        } else if c.track == b {
            c.track = a;
        }
    }
    s.dirty = true;
}

/// Delete track `t` with its clips (the rest move up; an empty track comes in last).
pub fn delete_track_in(s: &mut crate::session::Session, t: u16) {
    let arr = arr_mut(s);
    arr.clips.retain(|c| c.track != t);
    for c in &mut arr.clips {
        if c.track > t {
            c.track -= 1;
        }
    }
    let n = arr.tracks.len();
    for k in usize::from(t)..n - 1 {
        let next = arr.tracks[k + 1].clone();
        arr.tracks[k] = PlaylistTrack { number: arr.tracks[k].number, ..next };
    }
    arr.tracks[n - 1] = PlaylistTrack::new(n as u32);
    s.dirty = true;
}

/// Insert an empty track at `t` (the rest move down; the last track's clips stay on it).
pub fn insert_track(s: &mut crate::session::Session, t: u16) {
    let arr = arr_mut(s);
    for c in &mut arr.clips {
        if c.track >= t && c.track < TRACKS - 1 {
            c.track += 1;
        }
    }
    let n = arr.tracks.len();
    for k in (usize::from(t) + 1..n).rev() {
        let prev = arr.tracks[k - 1].clone();
        arr.tracks[k] = PlaylistTrack { number: arr.tracks[k].number, ..prev };
    }
    arr.tracks[usize::from(t)] = PlaylistTrack::new(u32::from(t) + 1);
    s.dirty = true;
}

/// First track at or below `from` with no clips overlapping `[a, b)`.
pub fn free_track(s: &crate::session::Session, from: u16, a: u32, b: u32) -> u16 {
    (from..TRACKS).find(|&t| !clips(s).iter().any(|c| c.track == t && c.position < b && c.end() > a)).unwrap_or(from)
}

/// The track below the last one that has clips.
pub fn track_after_used(s: &crate::session::Session) -> u16 {
    clips(s).iter().map(|c| c.track + 1).max().unwrap_or(0).min(TRACKS - 1)
}

/// `name`, or `name #2`, `name #3`... when a channel already has it (spec: plugins/plugin-parameters.md §4).
pub fn unique_channel_name(s: &crate::session::Session, name: &str) -> String {
    let taken = |n: &str| s.project.channels.iter().any(|c| c.name.as_deref() == Some(n));
    if !taken(name) {
        return name.to_string();
    }
    (2..).map(|k| format!("{name} #{k}")).find(|n| !taken(n)).unwrap_or_default()
}

/// Add a point to automation channel `ch` at `beat` with `value`; returns its index.
pub fn add_point(s: &mut crate::session::Session, ch: u16, beat: f64, value: f64) -> Option<usize> {
    let a = s.project.get_mut().automation_mut(ch)?;
    let i = a.points.partition_point(|p| p.beat <= beat);
    // A new point takes the mode / tension of the segment it splits ("new segments use the last tension").
    let (mode, tension) = a.points.get(i).map_or((AutoMode::Single, 0.0), |q| (q.mode, q.tension));
    let flag = if mode.has_tension() { 2 } else { 0 };
    a.points.insert(i, AutoPoint { id: os_model::Id::NONE, beat: beat.max(0.0), value: value.clamp(0.0, 1.0), tension, mode, flag });
    s.dirty = true;
    Some(i)
}

/// Insert at the sampled envelope level. A Single curve remains the same exponential on both sides:
/// its exponent is proportional to the tension, so each part takes its fraction of the original tension.
pub fn split_point(s: &mut crate::session::Session, ch: u16, beat: f64, value: f64) {
    let Some(i) = add_point(s, ch, beat, value) else { return };
    let Some(a) = s.project.get_mut().automation_mut(ch) else { return };
    if i > 0 && let Some(end) = a.points.get(i + 1).copied() && end.mode == AutoMode::Single {
        let start = a.points[i - 1].beat;
        let fraction = (beat - start) / (end.beat - start);
        let tension = f64::from(end.tension);
        a.points[i].tension = (tension * fraction) as f32;
        a.points[i + 1].tension = (tension * (1.0 - fraction)) as f32;
    }
}

/// Move point `i` to (beat, value), kept between its neighbours; the first point stays at beat 0.
pub fn move_point(s: &mut crate::session::Session, ch: u16, i: usize, beat: f64, value: f64) {
    let Some(a) = s.project.get_mut().automation_mut(ch) else { return };
    let n = a.points.len();
    if i >= n {
        return;
    }
    let lo = if i == 0 { 0.0 } else { a.points[i - 1].beat };
    let hi = if i + 1 < n { a.points[i + 1].beat } else { f64::MAX };
    a.points[i].beat = if i == 0 { 0.0 } else { beat.clamp(lo, hi) };
    a.points[i].value = value.clamp(0.0, 1.0);
    s.dirty = true;
}

/// A typed or pasted value leaves the point's time and curve settings intact.
pub fn set_point_value(s: &mut crate::session::Session, ch: u16, i: usize, value: f64) {
    if let Some(point) = s.project.get_mut().automation_mut(ch).and_then(|a| a.points.get_mut(i)) {
        point.value = value.clamp(0.0, 1.0);
    }
}

/// Point `i`'s tension, -1..1 (a drag's live change; the drag's end applies `set_points`).
pub fn set_point_tension(s: &mut crate::session::Session, ch: u16, i: usize, t: f32) {
    if let Some(p) = s.project.get_mut().automation_mut(ch).and_then(|a| a.points.get_mut(i)) {
        p.tension = t.clamp(-1.0, 1.0);
        s.dirty = true;
    }
}

/// Point `i`'s mode, its tension flag following (inside an edit `set_points` applies).
pub fn set_point_mode(s: &mut crate::session::Session, ch: u16, i: usize, m: AutoMode) {
    if let Some(p) = s.project.get_mut().automation_mut(ch).and_then(|a| a.points.get_mut(i)) {
        p.mode = m;
        p.flag = if m.has_tension() && !matches!(m, AutoMode::Stairs | AutoMode::SmoothStairs | AutoMode::Pulse | AutoMode::Wave) { 2 } else { 0 };
    }
}

/// Channel `ch`'s automation points become `points` (an edit's live changes put back before its command).
pub fn put_points(s: &mut crate::session::Session, ch: u16, points: Vec<AutoPoint>) {
    if let Some(a) = s.project.get_mut().automation_mut(ch) {
        a.points = points;
    }
}

/// Channel `ch`'s time stretch length in beats (a stretch-mode resize's live change).
pub fn set_stretch_time(s: &mut crate::session::Session, ch: u16, beats: f64) {
    if let Some(c) = s.project.get_mut().channels.iter_mut().find(|c| c.index == ch) {
        c.sound.set_stretch_time(beats);
    }
}

pub fn delete_point(s: &mut crate::session::Session, ch: u16, i: usize) {
    let Some(a) = s.project.get_mut().automation_mut(ch) else { return };
    // The first and a lone second point stay (a clip needs a curve).
    if a.points.len() > 2 && i > 0 && i < a.points.len() {
        a.points.remove(i);
        s.dirty = true;
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PointUnit {
    Normalized,
    Bpm(os_model::TempoRange),
    Pitch { min: f64, max: f64 },
}

/// Native units are meaningful only when every destination agrees on the same mapping.
pub fn point_unit(automation: &Automation) -> PointUnit {
    let unit = |word| {
        let decoded = target::decode(word);
        match decoded {
            target::Target::Tempo => PointUnit::Bpm(automation.tempo_range),
            target::Target::MainPitch | target::Target::ChannelPitch(_) => {
                let (min, max) = target::point_range(decoded).unwrap();
                PointUnit::Pitch { min, max }
            }
            _ => PointUnit::Normalized,
        }
    };
    let Some((&first, rest)) = automation.targets.split_first() else { return PointUnit::Normalized };
    let first = unit(first);
    if rest.iter().all(|&word| unit(word) == first) { first } else { PointUnit::Normalized }
}

/// Parse the point editor's units. Explicit percentages always refer to the normalized curve.
pub fn parse_point_value(unit: PointUnit, text: &str) -> Option<f64> {
    use crate::typein::{number, strip_suffix_ci};

    let text = text.trim();
    if text.ends_with('%') {
        return number(text).map(|(v, _)| (v / 100.0).clamp(0.0, 1.0));
    }
    if let PointUnit::Bpm(range) = unit {
        let bare = strip_suffix_ci(text, "bpm");
        let (v, percent) = number(bare)?;
        if percent {
            return None;
        }
        let normalized = bare.len() == text.len() && (0.0..=1.0).contains(&v);
        return Some(if normalized { v } else { range.level_of(v * 1000.0) });
    }
    if let PointUnit::Pitch { min, max } = unit {
        for (suffix, scale) in [
            ("semitones", 100.0), ("semitone", 100.0), ("st", 100.0),
            ("cents", 1.0), ("cent", 1.0), ("ct", 1.0), ("c", 1.0),
        ] {
            let bare = strip_suffix_ci(text, suffix);
            if bare.len() < text.len() {
                let (pitch, percent) = number(bare)?;
                return (!percent).then(|| ((pitch * scale - min) / (max - min)).clamp(0.0, 1.0));
            }
        }
    }
    let (v, _) = number(text)?;
    Some((if v > 1.0 { v / 100.0 } else { v }).clamp(0.0, 1.0))
}

/// Milliseconds of a fade per tick at the tempo.
pub fn fade_ms_per_tick(s: &crate::session::Session) -> f64 {
    secs_per_tick(s) * 1000.0
}

/// Whether a clip's fade-in (`out` false) or fade-out belongs to the automatic crossfades: the switch is on and the
/// edge's bit is clear. Its length follows the overlaps, and a fade-out's tension too (spec: audio/audio-clips.md
/// "Automatic crossfades"), so it has no tension handle of its own.
pub fn managed(s: &crate::session::Session, c: &Clip, out: bool) -> bool {
    os_model::crossfade::on(&s.project) && !if out { c.fade_out_set() } else { c.fade_in_set() }
}

/// The current arrangement's name.
pub fn arrangement_name(s: &crate::session::Session) -> String {
    s.project.arrangement().and_then(|a| a.name.clone()).unwrap_or_else(|| "Arrangement".into())
}

/// Collapses or expands the group led by track `t` or by `t`'s group track (§6a); no-op for an ungrouped track
/// without members.
pub fn toggle_collapse(s: &mut crate::session::Session, t: u16) {
    let Some(g) = group_track(s, t).or_else(|| is_group_track(s, t).then_some(t)) else { return };
    snapshot(s);
    let tr = &mut arr_mut(s).tracks[usize::from(g)];
    tr.collapsed = !tr.collapsed;
}

/// The CPU switches of the plugin in window `key` (a channel row or an `fx_key`; `None`: no plugin there, or a
/// channel that hosts none, a sampler's or an audio clip's).
pub fn plugin_cpu(s: &crate::session::Session, key: usize) -> Option<os_model::PluginCpu> {
    // A container's member: its own (Lemon Studio's design, `crate::container::Member::cpu`).
    if let Some((t, k, id)) = crate::edit::container::of_key(s, key) {
        return crate::edit::container::member(s, t, k, id).map(|m| m.cpu);
    }
    match crate::plugins::fx_of(key) {
        Some((t, k)) => {
            let m = s.project.mixer.iter().find(|m| m.index == t)?;
            m.slots.get(usize::from(k))?.as_ref().map(|_| m.slot_cpu[usize::from(k)])
        }
        None => s.project.channels.get(key).filter(|c| c.kind == os_model::ChannelKind::Plugin).map(|c| c.misc.cpu),
    }
}

/// The project's samples as decoded once (a waveform's peaks and length, its tones), shared with the samplers playing
/// them: the session's, since what a clip's length is follows from them (`source_len`).
#[derive(Debug, Default)]
pub struct Samples {
    /// Waveform cache by sample path (`None` = could not be loaded).
    pub waves: Mutex<HashMap<String, Option<Arc<Wave>>>>,
    /// Tones of the same samples for colourful waveforms, analysed when first needed (`tones`).
    pub tones: Mutex<HashMap<String, Option<Arc<os_dsp::tone::Tones>>>>,
    /// Spectra of the same samples for the Spectrum view, analysed when first needed (`spectra`).
    pub spectra: Mutex<HashMap<String, Option<Arc<os_dsp::tone::Spectra>>>>,
    /// Left and right waveforms of the stereo ones for the Multichannel waveform view (`sides`).
    pub sides: Mutex<HashMap<String, Option<[Arc<Wave>; 2]>>>,
    /// A project is loading and its files decode off the UI thread: waveforms wait (spec: ui/project-loading.md).
    pub wait: bool,
}

impl Samples {
    /// The waveform of a sample path (loaded and summarised once).
    pub fn wave(&self, st: &crate::settings_file::SettingsStore, path: &str) -> Option<Arc<Wave>> {
        if let Some(w) = self.waves.lock().unwrap_or_else(|e| e.into_inner()).get(path) {
            return w.clone();
        }
        if self.wait {
            return None;
        }
        // If the decode is already held in RAM, summarise it directly; otherwise stream peaks from uncompressed WAV
        // files without decoding the entire file into RAM (important for Keep-on-disk long audio clips).
        let file = crate::plugins::resolve_sample(st, path);
        let p = std::path::Path::new(&file);
        let per = 64usize;
        let w = if !os_engine::sample::held(p) {
            os_engine::sample::wav_peaks(p, per).map(|(rate, frames, peaks)| Arc::new(Wave::new(rate, frames, per, peaks)))
        } else {
            None
        }
        .or_else(|| {
            os_engine::sample::load_shared(p).ok().map(|s| {
                let peaks = s.peaks_f32(per);
                s.advise_dontneed();
                Arc::new(Wave::new(s.rate, s.frames(), per, peaks))
            })
        });
        self.waves.lock().unwrap_or_else(|e| e.into_inner()).insert(path.to_string(), w.clone());
        w
    }

    /// The tones of a sample path, block by block (spec: ui/settings-choices.md "Display: Colorful waveforms
    /// (2026-10-16)"): analysed once, the first time a waveform is drawn in colour, and kept with the peaks.
    pub fn tones(&self, st: &crate::settings_file::SettingsStore, path: &str) -> Option<Arc<os_dsp::tone::Tones>> {
        if let Some(t) = self.tones.lock().unwrap_or_else(|e| e.into_inner()).get(path) {
            return t.clone();
        }
        if self.wait {
            return None;
        }
        let file = crate::plugins::resolve_sample(st, path);
        let t = os_engine::sample::load_shared(std::path::Path::new(&file)).ok().map(|s| {
            let tones = s.analyse_tones();
            s.advise_dontneed();
            Arc::new(tones)
        });
        self.tones.lock().unwrap_or_else(|e| e.into_inner()).insert(path.to_string(), t.clone());
        t
    }
}

impl Samples {
    /// What `make` finds in the sample at `path`, made once and kept in `cache`.
    fn kept<T: Clone>(
        &self, st: &crate::settings_file::SettingsStore, path: &str, cache: &Mutex<HashMap<String, Option<T>>>,
        make: impl FnOnce(&os_engine::sample::Sample) -> Option<T>,
    ) -> Option<T> {
        if let Some(t) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(path) {
            return t.clone();
        }
        if self.wait {
            return None;
        }
        let file = crate::plugins::resolve_sample(st, path);
        let t = os_engine::sample::load_shared(std::path::Path::new(&file)).ok().and_then(|s| {
            let t = make(&s);
            s.advise_dontneed();
            t
        });
        cache.lock().unwrap_or_else(|e| e.into_inner()).insert(path.to_string(), t.clone());
        t
    }

    /// The spectrum over time of a sample path.
    pub fn spectra(&self, st: &crate::settings_file::SettingsStore, path: &str) -> Option<Arc<os_dsp::tone::Spectra>> {
        self.kept(st, path, &self.spectra, |s| Some(Arc::new(s.analyse_spectra())))
    }

    /// The left and right waveforms of a sample path; `None` for a mono sound.
    pub fn sides(&self, st: &crate::settings_file::SettingsStore, path: &str) -> Option<[Arc<Wave>; 2]> {
        self.kept(st, path, &self.sides, |s| {
            if s.is_mono() {
                return None;
            }
            let per = 64;
            let mut peaks = [Vec::new(), Vec::new()];
            for a in (0..s.frames()).step_by(per) {
                let mut m = [(f32::MAX, f32::MIN); 2];
                for i in a..(a + per).min(s.frames()) {
                    let (l, r) = s.frame(i);
                    for (m, x) in m.iter_mut().zip([l, r]) {
                        *m = (m.0.min(x), m.1.max(x));
                    }
                }
                peaks.iter_mut().zip(m).for_each(|(p, m)| p.push(m));
            }
            Some(peaks.map(|p| Arc::new(Wave::new(s.rate, s.frames(), per, p))))
        })
    }
}

/// How far from a cut its zero crossing may be (ms).
const ZERO_REACH: f64 = 50.0;

/// Zero-crossing edits: the tick and the place in the source (ms) for a cut or an edge of audio clip `c` near `tick`,
/// where the sound crosses zero. Clips sit on whole ticks, so of the crossings around it the one wins that is near
/// both the cut and a tick. `None` leaves the cut as it is (no audio, no crossing in reach).
pub fn zero_cut(s: &crate::session::Session, c: &Clip, tick: i64) -> Option<(i64, f64)> {
    let ClipSource::Channel(ch) = c.source else { return None };
    if source_kind(s, c.source) != PickKind::Audio {
        return None;
    }
    let channel = channel_of(s, ch)?;
    let file = crate::plugins::resolve_sample(&s.settings, channel.sample_path.as_deref()?);
    let sample = os_engine::sample::load_shared(std::path::Path::new(&file)).ok()?;
    let frames = sample.frames();
    let ((w0, w1), (ms_per_tick, rev)) = (play_window(s, c), clip_rate(s, c));
    if ms_per_tick <= 0.0 || frames < 2 {
        return None;
    }
    let per_ms = f64::from(sample.rate) / 1000.0;
    let offset = f64::from(channel.sound.start_offset() as f32).clamp(0.0, 1.0);
    let start = (offset * frames as f64).floor();
    let backwards = channel.sound.fx.flags & os_model::SampleFx::REVERSE != 0;
    let to_frame = |ms: f64| {
        let f = start + ms * per_ms;
        if backwards { frames as f64 - f } else { f }
    };
    let to_ms = |f: f64| (if backwards { frames as f64 - f } else { f } - start) / per_ms;
    let along = |tick: f64| if rev { w1 - tick * ms_per_tick } else { w0 + tick * ms_per_tick };
    let want = along((tick - i64::from(c.position)) as f64);
    let (mid, reach) = (to_frame(want), ZERO_REACH * per_ms);
    let (a, b) = ((mid - reach).max(0.0) as usize, ((mid + reach).max(0.0) as usize).min(frames - 1));
    let at = |i: usize| {
        let (l, r) = sample.frame(i);
        l + r
    };
    let mut best: Option<(f64, i64, f64)> = None;
    for i in a..b {
        let (x, y) = (at(i), at(i + 1));
        // A silent stretch is all crossing.
        if x != 0.0 && (y == 0.0 || (x < 0.0) == (y < 0.0)) {
            continue;
        }
        let ms = to_ms(i as f64 + if x == 0.0 { 0.0 } else { f64::from(x / (x - y)) });
        let t = if rev { w1 - ms } else { ms - w0 } / ms_per_tick;
        let cost = (ms - want).abs() + 8.0 * (t - t.round()).abs() * ms_per_tick;
        if best.is_none_or(|(c, ..)| cost < c) {
            best = Some((cost, i64::from(c.position) + t.round() as i64, ms));
        }
    }
    best.map(|(_, t, ms)| (t, ms))
}

/// [`slice`] with the cuts through audio clips at zero crossings.
pub fn slice_at_zero(s: &mut crate::session::Session, tick: u32, t0: u16, t1: u16) -> usize {
    let hit: Vec<usize> = clips(s).iter().enumerate().filter(|(_, c)| c.track >= t0 && c.track <= t1 && c.position < tick && c.end() > tick).map(|(i, _)| i).collect();
    let mut n = 0;
    for i in hit {
        let c = clips(s)[i];
        let zero = zero_cut(s, &c, i64::from(tick)).filter(|&(t, _)| t > i64::from(c.position) && t < i64::from(c.end()));
        let Some(right) = split(s, i, zero.map_or(tick, |z| z.0 as u32)) else { continue };
        n += 1;
        if let Some((_, ms)) = zero {
            set_edge(s, i, true, ms);
            set_edge(s, right, false, ms);
        }
    }
    n
}

/// Clip `i`'s right (`end`) or left edge plays from place `ms` of its source, unless its recording has a clock of its own.
fn set_edge(s: &mut crate::session::Session, i: usize, end: bool, ms: f64) {
    let Some(c) = arr_mut(s).clips.get_mut(i) else { return };
    if let Some((a, b)) = c.window.filter(|_| c.timeline_length.is_none()) {
        c.window = Some(if end != c.reversed() { (a, ms.max(a)) } else { (ms.min(b), b) });
    }
}

/// After a trim of clip `i` from `orig` by its right (`end`) or left edge: that edge goes to a zero crossing.
pub fn trim_to_zero(s: &mut crate::session::Session, i: usize, orig: &Clip, end: bool) {
    let Some(&c) = clips(s).get(i) else { return };
    let edge = if end { c.end() } else { c.position };
    if edge == if end { orig.end() } else { orig.position } {
        return;
    }
    let Some((t, ms)) = zero_cut(s, orig, i64::from(edge)) else { return };
    let Ok(t) = u32::try_from(t) else { return };
    if end && t > c.position {
        resize_right(s, i, orig, t - orig.position);
    } else if !end && t < c.end() {
        resize_left(s, i, orig, i64::from(t) - i64::from(orig.position));
    } else {
        return;
    }
    set_edge(s, i, end, ms);
}

/// Number of tracks (flp playlist.md).
pub const TRACKS: u16 = 500;

/// Picker panel lists (§1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PickKind {
    #[default]
    Pattern,
    Audio,
    Automation,
}

/// A waveform summary for drawing audio clips: min/max per `per` frames (left channel + right mixed),
/// stored as scaled `i16` pairs (4 bytes/bucket, 2× smaller than `(f32, f32)` with < 0.0001 dB error).
#[derive(Debug, Clone)]
pub struct Wave {
    pub rate: u32,
    pub frames: usize,
    pub per: usize,
    peaks: Vec<(i16, i16)>,
    scale: f32,
    timing: OnceLock<Option<Arc<crate::capture::TakeTiming>>>,
}

impl Wave {
    pub fn new(rate: u32, frames: usize, per: usize, peaks: Vec<(f32, f32)>) -> Self {
        let max_abs = peaks.iter().fold(0.0f32, |m, &(lo, hi)| m.max(lo.abs()).max(hi.abs()));
        let (scale, compact) = if max_abs > 0.0 && max_abs.is_finite() {
            let inv = 32767.0 / max_abs;
            let mut v = Vec::with_capacity(peaks.len());
            for (lo, hi) in peaks {
                let qlo = (lo * inv).round().clamp(-32767.0, 32767.0) as i16;
                let qhi = (hi * inv).round().clamp(-32767.0, 32767.0) as i16;
                v.push((qlo, qhi));
            }
            (max_abs / 32767.0, v)
        } else {
            (0.0, vec![(0i16, 0i16); peaks.len()])
        };
        Self { rate, frames, per, peaks: compact, scale, timing: OnceLock::new() }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.peaks.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.peaks.is_empty()
    }

    #[inline]
    pub fn peak(&self, i: usize) -> (f32, f32) {
        let (lo, hi) = self.peaks[i];
        (f32::from(lo) * self.scale, f32::from(hi) * self.scale)
    }

    /// Min/max waveform envelope over bucket range `a..b` (folded in `i16` before scaling once).
    #[inline]
    pub fn range_minmax(&self, a: usize, b: usize) -> (f32, f32) {
        let a = a.min(self.peaks.len());
        let b = b.min(self.peaks.len());
        if a >= b {
            return (0.0, 0.0);
        }
        let mut lo = i16::MAX;
        let mut hi = i16::MIN;
        for &(x, y) in &self.peaks[a..b] {
            if x < lo {
                lo = x;
            }
            if y > hi {
                hi = y;
            }
        }
        (f32::from(lo) * self.scale, f32::from(hi) * self.scale)
    }

    /// Strided min/max envelope over bucket range `a..b` (for zoomed-out playlist columns).
    #[inline]
    pub fn range_minmax_strided(&self, a: usize, b: usize, stride: usize) -> (f32, f32) {
        let a = a.min(self.peaks.len());
        let b = b.min(self.peaks.len());
        if a >= b {
            return (0.0, 0.0);
        }
        let step = stride.max(1);
        let mut lo = i16::MAX;
        let mut hi = i16::MIN;
        let mut idx = a;
        while idx < b {
            let (x, y) = self.peaks[idx];
            if x < lo {
                lo = x;
            }
            if y > hi {
                hi = y;
            }
            idx += step;
        }
        (f32::from(lo) * self.scale, f32::from(hi) * self.scale)
    }

    /// Maximum absolute amplitude over bucket range `a..b`.
    #[inline]
    pub fn range_max_abs(&self, a: usize, b: usize) -> f32 {
        let a = a.min(self.peaks.len());
        let b = b.min(self.peaks.len());
        let mut m = 0u16;
        for &(lo, hi) in &self.peaks[a..b] {
            let a_abs = lo.unsigned_abs();
            let b_abs = hi.unsigned_abs();
            if a_abs > m {
                m = a_abs;
            }
            if b_abs > m {
                m = b_abs;
            }
        }
        f32::from(m) * self.scale
    }

    pub(crate) fn take_timing(&self, settings: &crate::settings_file::SettingsStore, path: &str) -> Option<Arc<crate::capture::TakeTiming>> {
        // A waveform reload after a media replacement also discards this file's timing map.
        self.timing.get_or_init(|| {
            let file = crate::plugins::resolve_sample(settings, path);
            crate::capture::TakeTiming::read(std::path::Path::new(&file), self.rate, self.frames).map(Arc::new)
        }).clone()
    }

    pub fn secs(&self) -> f64 {
        self.frames as f64 / f64::from(self.rate.max(1))
    }
}

/// What a playlist undo step keeps (`crate::history`): the shown arrangement's clips, markers and tracks, the
/// automation data and the channels' stretch settings and mixer tracks (an audio clip placed on an audio track moves
/// its channel to the track's mixer track, `track_links::route_clips`).
pub type Snapshot = (Vec<Clip>, Vec<TimeMarker>, Vec<PlaylistTrack>, Vec<Automation>, Vec<([u32; 4], u16)>);

/// Whose icon: a channel (by id, so it follows the channel when rows move), a mixer slot (track, slot) or a mixer track.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IconOwner {
    Channel(u32),
    Slot(u16, u8),
    Track(u16),
}

/// A pastel of FL's audio-clip family (one component 0x68, one 0x7e, the third between), its hue from a hash of
/// `seed` (a Lemon Studio choice for clips whose file has no colour).
pub fn pastel(seed: &str) -> Rgb {
    let h = seed.bytes().fold(2_166_136_261u32, |h, b| (h ^ u32::from(b)).wrapping_mul(16_777_619));
    let hue = (h % 360) as f32 / 60.0;
    let (lo, hi) = (f32::from(0x68u8), f32::from(0x7eu8));
    let mid = lo + (hi - lo) * (1.0 - (hue % 2.0 - 1.0).abs());
    let (r, g, b) = match hue as u32 {
        0 => (hi, mid, lo),
        1 => (mid, hi, lo),
        2 => (lo, hi, mid),
        3 => (lo, mid, hi),
        4 => (mid, lo, hi),
        _ => (hi, lo, mid),
    };
    Rgb { r: r.round() as u8, g: g.round() as u8, b: b.round() as u8 }
}

/// Per audio channel, the whole sample in ticks and in ms; `None` for a channel whose sample is not loaded.
pub type Fits = HashMap<u16, Option<AudioFit>>;

#[derive(Clone, Copy)]
pub struct AudioFit {
    pub ticks: f64,
    ms: f64,
    natural_rate: bool,
}

/// The number a new group gets: the lowest from 1 up that none of `used` holds (§3a, checked in FL).
pub fn free_group(used: &[u16]) -> u16 {
    (1..=u16::MAX).find(|g| !used.contains(g)).unwrap_or(u16::MAX)
}

/// A tempo as a normalized level in the legacy automation range.
pub fn tempo_value(bpm: f64) -> f64 {
    os_model::TempoRange::LEGACY.level_of(bpm * 1000.0)
}

/// Gives the audio clips of `arrangements` their lengths from `fits` (`fit_audio`). Returns whether one changed.
/// The playlist's view as the file keeps it (event 242: track height, time zoom, scroll), when it changed.
pub fn put_view(s: &mut crate::session::Session, v: os_model::PlaylistView) {
    if s.project.playlist_view != Some(v) {
        s.project.get_mut().playlist_view = Some(v);
    }
}

/// Arrangement number `n` becomes the one shown (event 100), a change of the project with no undo step.
pub fn show_arrangement_in(s: &mut crate::session::Session, n: u16) {
    s.project.get_mut().current_arrangement = Some(n);
    s.dirty = true;
}

/// The audio clips fitted now (Restretch all), in the project and in its saved copy alike: lengths worked out, not
/// edited, so no unsaved change. Whether any changed.
pub fn fit_all(s: &mut crate::session::Session) -> bool {
    let Some(fits) = audio_fits(s) else { return false };
    if !s.project.write_if(|p| fit_clips(&mut p.arrangements, &fits)) {
        return false;
    }
    fit_clips(&mut s.saved.0.arrangements, &fits);
    true
}

pub fn fit_clips(arrangements: &mut [os_model::Arrangement], fits: &Fits) -> bool {
    let mut changed = false;
    for a in arrangements {
        for c in &mut a.clips {
            let ClipSource::Channel(ch) = c.source else { continue };
            let Some(&Some(fit)) = fits.get(&ch) else { continue };
            let len = match (c.timeline_length, fit.natural_rate) {
                (Some(length), true) => length,
                _ => {
                    let (w0, w1) = c.window.unwrap_or((0.0, fit.ms));
                    // Scale from the whole length so a point at half a tick rounds up.
                    let tick = |w: f64| (w * fit.ticks / fit.ms).round();
                    (tick(w1) - tick(w0)).max(1.0) as u32
                }
            };
            if c.length != len {
                c.length = len;
                changed = true;
            }
        }
    }
    changed
}

/// The icon a project file's icon number opens as ([`FLP_ICONS`]), if it has one.
pub fn flp_icon(n: u32) -> Option<crate::icon::Icon> {
    FLP_ICONS.iter().find(|&&(k, _)| k == n).map(|&(_, i)| i)
}

/// Audio clips follow their channel's stretch, pitch and the tempo (ui/playlist.md §9c), then the automatic crossfades
/// follow the clips (`follow_crossfades`). The lengths are worked out, not edited: the saved copy gets them too, so a
/// fit alone (an opened FL project) is not an unsaved change. Returns whether a clip changed.
pub fn follow_audio(s: &mut crate::session::Session) -> bool {
    let mut changed = false;
    if let Some(fits) = audio_fits(s) {
        if s.project.write_if(|p| fit_clips(&mut p.arrangements, &fits)) {
            fit_clips(&mut s.saved.0.arrangements, &fits);
            s.dirty = true;
            changed = true;
        }
    }
    follow_crossfades(s) || changed
}

/// An audio clip's channel as one is made: no sample, name or colour yet, on the master, FL's sampler flags.
pub fn audio_clip_channel() -> Channel {
    Channel {
        id: os_model::Id::NONE,
        index: 0,
        kind: ChannelKind::AudioClip,
        name: None,
        plugin: None,
        plugin_state: None,
        color: None,
        enabled: true,
        volume: 0.78125,
        pan: 0.0,
        pitch_cents: 0,
        mixer_track: 0,
        sample_path: None,
        layer_children: Vec::new(),
        envelopes: Default::default(),
        rack: Default::default(),
        misc: Default::default(),
        sound: os_model::ChannelSound { sampler_flags: Some(os_model::ChannelSound::AUDIO_CLIP_FLAGS), ..Default::default() },
        lemon_icon: None,
        midi_out_controllers: None,
    }
}

/// `add_audio_clip_in` on the session (`brush` as `place_in` takes it): the playlist's clip source becomes the new
/// channel and the clip is selected (`View::AudioClipAdded`).
pub fn add_audio_clip_on(s: &mut crate::session::Session, path: &str, track: u16, tick: u32, mixer: Option<u16>, brush: Option<Brush>) -> Option<usize> {
    s.samples.wave(&s.settings, path)?;
    // Not on an instrument track: the next free track below it (§6c); on an audio track, through its mixer track.
    let track = crate::track_links::audio_drop_track(s, track, tick, tick + 1);
    let mixer = mixer.or_else(|| crate::track_links::audio_mixer(s, track));
    let index = s.project.channels.iter().map(|c| c.index + 1).max().unwrap_or(0);
    let name = std::path::Path::new(path).file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Audio".into());
    let mixer_track = mixer.unwrap_or_else(|| (s.project.channels.iter().map(|c| c.mixer_track).max().unwrap_or(0) + 1).min(crate::edit::mixer::max_insert(&s.project)));
    s.project.get_mut().channels.push(Channel {
        index,
        name: Some(name),
        // Spec: ui/settings-choices.md "Light mode and clip note colours (2026-10-16)" (`clip_colors`).
        color: Some(s.clip_colors.new_channel(index)),
        mixer_track,
        sample_path: Some(path.to_string()),
        ..audio_clip_channel()
    });
    let src = track_info(s, track).and_then(|t| t.clip_lock).unwrap_or(ClipSource::Channel(index));
    let i = place_in(s, src, track, tick, brush);
    s.touched.views.push(crate::session::View::AudioClipAdded { channel: index, clip: i });
    Some(i)
}

/// The icon numbers of a project file (a channel's event 155, a mixer track's event 95) whose pictures [`ICONS`] has,
/// and the icon each opens as (Lemon Studio's design, spec: ui/plugin-window.md "Change icon", the pictures in
/// flp/events/mixer.md "Icon numbers"): a snare drum or a drum kit the drum, the piano keys the keys, the microphone,
/// the waveform the wave, the note, a speaker (with a plug or without) the speaker, the jack cable the plug. Other
/// numbers open with no icon.
pub const FLP_ICONS: &[(u32, crate::icon::Icon)] = {
    use crate::icon::Icon::*;
    &[(4, Kick), (80, Kick), (71, PianoRoll), (30, Mic), (75, Wave), (70, Note), (27, Speaker), (29, Speaker), (31, Plug)]
};

/// Automatic crossfades follow the clips and the tempo (spec: audio/audio-clips.md "Automatic crossfades"): set again
/// from the overlaps on the tick an edit reaches playback (clips moved, resized, added, deleted or split, the tempo,
/// undo and redo, a project opened, the switch turned on), before the next undo step is taken, so they undo and redo
/// with the edit that made them. As with the fits, the saved copy gets them too: an opened project's crossfades are
/// not an unsaved change.
pub fn follow_crossfades(s: &mut crate::session::Session) -> bool {
    let tempo = s.tempo();
    if !(s.dirty || s.project.written_at().is_some()) || !s.project.write_if(|p| os_model::crossfade::derive(p, tempo)) {
        return false;
    }
    os_model::crossfade::derive(&mut s.saved.0, s.saved.1);
    true
}

/// The playlist's clip brush (spec: ui/playlist.md §3, issue #381) as `place_in` takes it: the last clip clicked or
/// resized, and whether it showed its whole source (new clips then take the source's length as it is when placed).
pub type Brush = (Clip, bool);

/// Byte-19 bit FL sets on a clip selected when it saved (spec: flp/events/playlist.md).
pub const CLIP_SELECTED: u8 = 0x80;

/// `place` of source `src`. With a `brush` of that source the clip is a copy of it (§3): every property but its place,
/// mute, group and selection.
pub fn place_in(s: &mut crate::session::Session, src: ClipSource, track: u16, tick: u32, brush: Option<Brush>) -> usize {
    let c = match brush {
        Some((b, whole)) if b.source == src => {
            let length = if whole { source_len(s, src) } else { b.length };
            let mut c = Clip { length, muted: false, ..b };
            c.id = os_model::Id::NONE;
            c.set_id(0);
            c.set_group(0);
            c.recording = None;
            c.raw[19] &= !CLIP_SELECTED;
            c
        }
        _ => fresh_clip(s, src, source_len(s, src)),
    };
    arr_mut(s).clips.push(Clip { position: tick, track, ..c });
    s.dirty = true;
    clips(s).len() - 1
}

/// A new clip of `src`, `len` ticks long, with FL's defaults: from the start of its source, gain 1.0 for audio.
pub fn fresh_clip(s: &crate::session::Session, src: ClipSource, len: u32) -> Clip {
    let mut c = Clip::new(0, len, 0, src);
    if source_kind(s, src) == PickKind::Audio && matches!(src, ClipSource::Channel(_)) {
        // FL writes gain 1.0 into a new audio clip (spec: flp/events/playlist.md, byte 52).
        c.set_gain(1.0);
    }
    c
}





