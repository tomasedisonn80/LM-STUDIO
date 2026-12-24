// Copyright (C) 2026 tomasedisonn80
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! What scripts are told of changes: every so often the project and the interface are compared with what they were,
//! and each script gets the callbacks for what differs. Changes a script makes itself come back the same way.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::Instant;

use os_script::Value;

use super::api::transport::beat_light;
use crate::app::{App, State};

/// The flags of `OnRefresh` (`midi.HW_Dirty_*`).
const MIXER_SELECTION: i64 = 1;
const MIXER_DISPLAY: i64 = 2;
const MIXER_CONTROLS: i64 = 4;
const REMOTE_LINKS: i64 = 16;
const FOCUSED_WINDOW: i64 = 32;
const PERFORMANCE: i64 = 64;
const LEDS: i64 = 256;
const REMOTE_VALUES: i64 = 512;
const PATTERNS: i64 = 1024;
const TRACKS: i64 = 2048;
const CONTROL_VALUES: i64 = 4096;
const COLORS: i64 = 8192;
const NAMES: i64 = 16384;
const RACK_GROUP: i64 = 32768;
const CHANNEL_EVENT: i64 = 0x1_0000;
const UNDO: i64 = 0x2_0000;
const RACK: i64 = 0x4_0000;
const GRAPH: i64 = 0x8_0000;

pub(super) const ALL: i64 = MIXER_SELECTION | MIXER_DISPLAY | MIXER_CONTROLS | REMOTE_LINKS | FOCUSED_WINDOW | PERFORMANCE | LEDS
    | REMOTE_VALUES | PATTERNS | TRACKS | CONTROL_VALUES | COLORS | NAMES | RACK_GROUP | CHANNEL_EVENT | UNDO | RACK | GRAPH;

/// What `OnDirtyChannel` says happened (`midi.CE_*`).
const ADDED: i64 = 0;
const DELETED: i64 = 1;
const REPLACED: i64 = 2;
const RENAMED: i64 = 3;
const SELECTED: i64 = 4;

/// The parts of the state that a flag each stands for, as hashes of what they show.
#[derive(Clone, PartialEq, Default)]
pub(super) struct Seen {
    /// Each of these with its flag (`flags`).
    parts: [u64; 13],
    /// For each mixer track and each channel: its values, its name, its colour.
    tracks: Vec<[u64; 3]>,
    channels: Vec<[u64; 3]>,
    ids: Vec<u32>,
    zone: u64,
    message: Option<String>,
    waiting: bool,
    light: i64,
}

fn hash(v: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}

const FLAGS: [i64; 13] =
    [MIXER_SELECTION, FOCUSED_WINDOW, PERFORMANCE, LEDS, PATTERNS, TRACKS, CONTROL_VALUES, RACK_GROUP, UNDO, RACK, GRAPH, REMOTE_LINKS, REMOTE_VALUES];

fn rgb(c: Option<os_model::Rgb>) -> Option<(u8, u8, u8)> {
    c.map(|c| (c.r, c.g, c.b))
}

fn read(app: &App) -> Seen {
    let s: &State = &app.state;
    let (session, project) = (&s.session, &s.session.project);
    let bits = |v: Option<f64>| v.map(f64::to_bits);
    let t = &session.transport;
    let light = beat_light(s);
    let last = crate::edit::mixer::inserts(session);
    let tracks: Vec<[u64; 3]> = project.mixer.iter().filter(|m| m.index <= last).map(|m| {
        let sends: Vec<(u16, u64)> = m.send_levels.iter().map(|l| (l.0, l.1.to_bits())).collect();
        let mix: Vec<u64> = m.slot_mix.iter().map(|v| v.to_bits()).collect();
        let values = (
            (bits(m.volume), bits(m.pan), bits(m.stereo_separation), m.enabled, m.armed, m.mute_lock, m.dock),
            (m.polarity, m.swap, m.slots_enabled, &m.routes, sends, m.eq, &m.slot_on[..], mix, m.audio_in),
        );
        [hash(values), hash(&m.name), hash(rgb(m.color))]
    }).collect();
    let channels = project.channels.iter().map(|c| {
        [hash((c.volume.to_bits(), c.pan.to_bits(), c.pitch_cents, c.enabled, c.mixer_track)), hash(&c.name), hash(rgb(c.color))]
    }).collect();
    let patterns = |f: &mut DefaultHasher| for p in &project.patterns {
        (p.number, &p.name, rgb(p.color), p.length, &p.group).hash(f);
    };
    let mut pattern_hash = DefaultHasher::new();
    s.pattern().hash(&mut pattern_hash);
    patterns(&mut pattern_hash);
    let shown = project.pattern(s.pattern());
    let notes = shown.map(|p| {
        let mut h = DefaultHasher::new();
        for n in &p.notes {
            (n.position, n.length, n.channel, n.key, n.velocity, n.pan, n.fine_pitch, n.release, n.mod_x, n.mod_y, n.repeat).hash(&mut h);
        }
        (&p.loops, p.loop_mode).hash(&mut h);
        h.finish()
    });
    let playlist_tracks = project.arrangement().map(|a| {
        let mut h = DefaultHasher::new();
        for p in &a.tracks {
            (p.number, &p.name, rgb(p.color), p.enabled).hash(&mut h);
        }
        h.finish()
    });
    let live: Vec<(u16, usize, u32, bool)> = session.perform.live.iter().map(|(t, l)| (*t, l.column, l.until(), l.armed)).collect();
    let set = &session.settings;
    use crate::record::Opt;
    let leds = (
        (t.playing(), t.paused(), s.song_mode(), session.rec.armed, session.rec.waiting, crate::metronome::on()),
        (Opt::Wait.on(set), Opt::Precount.on(set), Opt::Loop.on(set), Opt::Blend.on(set), crate::step_edit::on(set)),
        session.dirty,
    );
    let selection: Vec<u16> = crate::mixer::selected(s);
    let rack_selection: Vec<usize> = s.rack.sel.iter().copied().collect();
    let links: Vec<(Option<u8>, u8, String)> = app.active_remote_links().iter().map(|l| (l.1.port, l.1.ch, format!("{:?}{:?}", l.1.controller, l.1.target))).collect();
    let values: Vec<u64> = app.active_remote_links().iter().map(|l| crate::typein_ui::position(s, l.1.target).unwrap_or(0.0).to_bits()).collect();
    Seen {
        parts: [
            hash((s.selected_mixer, selection)),
            hash((s.z.last().map(|w| format!("{w:?}")), s.no_focus, s.shown(crate::app::Win::Mixer), s.shown(crate::app::Win::ChannelRack))),
            hash((project.performance, live)),
            hash(leds),
            pattern_hash.finish(),
            hash((playlist_tracks, s.playlist.track)),
            hash((project.main_volume, project.main_pitch, project.swing, s.tempo().to_bits())),
            hash(project.current_group),
            hash((session.history.len(), session.history.done())),
            hash((notes, s.selected_channel, &rack_selection)),
            hash((s.rack.graph_open, s.rack.graph_tab as u8)),
            hash(links),
            hash(values),
        ],
        tracks,
        channels,
        ids: project.channels.iter().map(|c| u32::from(c.index)).collect(),
        zone: hash((s.playlist_scroll.0.to_bits(), s.playlist_scroll.1.to_bits(), s.playlist_bar_w.to_bits(), app.midi_script.zone.map(|z| z.0))),
        message: s.message.clone(),
        waiting: session.rec.waiting,
        light,
    }
}

/// Compares with the last look and queues the callbacks for what changed.
pub(super) fn look(app: &mut App, now: Instant) {
    let next = read(app);
    let meters = app.state.session.transport.playing() || app.state.mixer.meters.iter().any(|m| m.active());
    app.midi_script.zone = app.midi_script.zone.filter(|z| z.1.is_none_or(|t| t > now));
    let tracks_shown = app.state.session.perform.live.keys().next_back().map_or(0, |&t| i64::from(t) + 1);
    let last = app.midi_script.seen.replace(next.clone());
    for d in app.midi_script.each() {
        // A script that is far behind gets the flags only.
        let keeps_up = d.queue.len() < 64;
        if d.meters && meters && keeps_up {
            d.call("OnUpdateMeters", vec![]);
        }
        let Some(last) = &last else { continue };
        let mut flags = 0;
        for (i, flag) in FLAGS.iter().enumerate() {
            if last.parts[i] != next.parts[i] {
                flags |= flag;
            }
        }
        if last.light != next.light {
            d.call("OnUpdateBeatIndicator", vec![Value::Int(next.light)]);
        }
        flags |= tracks(d, &last.tracks, &next.tracks, keeps_up);
        flags |= channels(d, last, &next, keeps_up);
        if flags & PERFORMANCE != 0 {
            d.call("OnUpdateLiveMode", vec![Value::Int(tracks_shown)]);
        }
        if last.zone != next.zone && keeps_up {
            d.call("OnDisplayZone", vec![]);
        }
        if last.message != next.message
            && keeps_up
            && let Some(m) = &next.message
        {
            d.call("OnSendTempMsg", vec![m.as_str().into(), Value::Int(1000)]);
        }
        if next.waiting && !last.waiting {
            d.call("OnWaitingForInput", vec![]);
        }
        d.refresh |= flags;
    }
}

fn tracks(d: &mut super::Device, last: &[[u64; 3]], next: &[[u64; 3]], each: bool) -> i64 {
    if last.len() != next.len() {
        d.call("OnDirtyMixerTrack", vec![Value::Int(-1)]);
        return MIXER_DISPLAY | MIXER_CONTROLS | NAMES | COLORS;
    }
    let mut flags = 0;
    let mut changed = Vec::new();
    for (i, (a, b)) in last.iter().zip(next).enumerate() {
        if a != b {
            changed.push(i as i64);
            flags |= if a[0] != b[0] { MIXER_CONTROLS } else { 0 };
            flags |= if a[1] != b[1] { MIXER_DISPLAY | NAMES } else { 0 };
            flags |= if a[2] != b[2] { MIXER_DISPLAY | COLORS } else { 0 };
        }
    }
    if changed.len() > 16 || !each && !changed.is_empty() {
        changed = vec![-1];
    }
    for i in changed {
        d.call("OnDirtyMixerTrack", vec![Value::Int(i)]);
    }
    flags
}

fn channels(d: &mut super::Device, last: &Seen, next: &Seen, each: bool) -> i64 {
    let mut said = |i: i64, what: i64| d.call("OnDirtyChannel", vec![Value::Int(i), Value::Int(what)]);
    if last.ids != next.ids {
        let what = match next.ids.len().cmp(&last.ids.len()) {
            std::cmp::Ordering::Greater => ADDED,
            std::cmp::Ordering::Less => DELETED,
            std::cmp::Ordering::Equal => REPLACED,
        };
        let one = next.ids.iter().zip(&last.ids).position(|(a, b)| a != b).unwrap_or(last.ids.len().min(next.ids.len()));
        said(if what == REPLACED { -1 } else { one as i64 }, what);
        return CHANNEL_EVENT | RACK | NAMES | COLORS;
    }
    let mut flags = 0;
    for (i, (a, b)) in last.channels.iter().zip(&next.channels).enumerate() {
        if a == b {
            continue;
        }
        flags |= if a[0] != b[0] { RACK } else { 0 };
        flags |= if a[2] != b[2] { COLORS | CHANNEL_EVENT } else { 0 };
        if a[1] != b[1] {
            flags |= NAMES | CHANNEL_EVENT;
        }
        if each && (a[1] != b[1] || a[2] != b[2]) {
            said(i as i64, if a[1] != b[1] { RENAMED } else { REPLACED });
        }
    }
    if last.parts[9] != next.parts[9] {
        // The notes and the selection share a flag; the selection is what a script would look up.
        flags |= CHANNEL_EVENT;
        if each {
            said(-1, SELECTED);
        }
    }
    flags
}
