// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The messages of the bridge (both sides), above [`crate::wire`].

use os_engine::{MidiOutput, NoteLevels, NoteOutput, TransportInfo};
use os_host::{Descriptor, Format, Kind, Menu, MenuItem, ParamEvent, ParamInfo, Plugin};

use crate::wire::{Reader, Writer};

/// The host's calls on the control link. Each is answered by one reply.
pub mod op {
    /// Load a file: format, path. Reply: ok, then the plugins or why not.
    pub const LOAD: u8 = 1;
    /// Create the instance: id. Reply: ok, then its [`super::About`] and status, or why not.
    pub const CREATE: u8 = 2;
    pub const ACTIVATE: u8 = 3;
    /// Forget every sounding and gathered note; the gathered commands travel along.
    pub const RESET: u8 = 4;
    pub const RESET_FX: u8 = 5;
    pub const SAVE: u8 = 6;
    pub const SAVE_NOW: u8 = 7;
    pub const LOAD_STATE: u8 = 8;
    pub const PARAMS: u8 = 9;
    pub const PARAM_VALUES: u8 = 10;
    pub const PARAM_TEXT: u8 = 11;
    pub const SET_PARAM: u8 = 12;
    pub const OPEN_EDITOR: u8 = 13;
    pub const CLOSE_EDITOR: u8 = 14;
    pub const MENU_DONE: u8 = 15;
    pub const OFFLINE: u8 = 16;
    pub const START_PARAM: u8 = 17;
    pub const CAPTURE_NOTES: u8 = 18;
    pub const TAKE_NOTES: u8 = 19;
    pub const CAPTURE_OUTPUT: u8 = 20;
    /// Drop the instance and end. No reply.
    pub const BYE: u8 = 21;
}

/// Which processing call a block is.
pub mod mode {
    pub const PLAY: u8 = 0;
    pub const PLAY_EXTRA: u8 = 1;
    pub const PLAY_CHECKED: u8 = 2;
    pub const FX: u8 = 3;
    pub const FX_KEYED: u8 = 4;
    pub const FX_BUSES: u8 = 5;
}

/// What a plugin is told ahead of a block, in order: written by the client as the engine calls, run by the server just
/// before the block.
pub mod cmd {
    pub const NOTE_ON: u8 = 1;
    pub const NOTE_OFF: u8 = 2;
    pub const NOTE_RELEASE: u8 = 3;
    pub const SCHEDULED_OFF: u8 = 4;
    pub const NOTE_ON_FROM: u8 = 5;
    pub const NOTE_START: u8 = 6;
    pub const SCHEDULED_START: u8 = 7;
    pub const CHOKE: u8 = 8;
    pub const VOICE_START: u8 = 9;
    pub const VOICE_GAIN: u8 = 10;
    pub const VOICE_CHOKE: u8 = 11;
    pub const TUNE: u8 = 12;
    pub const TUNE_SCHEDULED: u8 = 13;
    pub const BEND_RANGE: u8 = 14;
    pub const PARAM: u8 = 15;
    pub const TRANSPORT: u8 = 16;
    pub const MIDI: u8 = 17;
    pub const PARAM_FX: u8 = 18;
    pub const TRANSPORT_FX: u8 = 19;
}

/// Runs gathered commands (`crate::client` writes them) on `p`.
pub fn run_commands(data: &[u8], p: &mut dyn Plugin) {
    let mut r = Reader::new(data);
    while !r.is_empty() && !r.bad {
        let (tag, at) = (r.u8(), r.u32());
        match tag {
            cmd::NOTE_ON => p.note_on(at, r.u8(), r.f32()),
            cmd::NOTE_OFF => p.note_off(at, r.u8()),
            cmd::NOTE_RELEASE => p.note_release(at, r.u8(), r.u8()),
            cmd::SCHEDULED_OFF => p.scheduled_note_off(at, r.u8(), r.opt(|r| r.u8()), r.u32()),
            cmd::NOTE_ON_FROM => p.note_on_from(at, r.u8(), r.f32(), r.f32()),
            cmd::NOTE_START => p.note_start(at, r.u8(), r.f32(), r.f32(), read_levels(&mut r)),
            cmd::SCHEDULED_START => p.scheduled_note_start(at, r.u8(), r.f32(), r.f32(), read_levels(&mut r), r.u32()),
            cmd::CHOKE => p.choke(at, r.u8()),
            cmd::VOICE_START => p.voice_start(at, r.u8(), r.f32(), r.f32(), r.f32(), read_levels(&mut r), r.u32()),
            cmd::VOICE_GAIN => p.voice_gain(at, r.u32(), r.f32()),
            cmd::VOICE_CHOKE => p.voice_choke(at, r.u8(), r.u32()),
            cmd::TUNE => p.tune(at, r.u8(), r.f32()),
            cmd::TUNE_SCHEDULED => p.tune_scheduled(at, r.u8(), r.f32(), r.u32()),
            cmd::BEND_RANGE => p.set_bend_range(at),
            cmd::PARAM => p.param(at, r.u32(), r.f64()),
            cmd::TRANSPORT => p.transport(&read_transport(&mut r)),
            cmd::MIDI => p.midi(at, [r.u8(), r.u8(), r.u8()]),
            cmd::PARAM_FX => p.param_fx(at, r.u32(), r.f64()),
            cmd::TRANSPORT_FX => p.transport_fx(&read_transport(&mut r)),
            _ => return,
        }
    }
}

pub fn write_levels(w: &mut Writer, l: &NoteLevels) {
    w.f32(l.pan);
    w.f32(l.mod_x);
    w.f32(l.mod_y);
    w.u8(l.channel);
    w.bool(l.reverse);
}

fn read_levels(r: &mut Reader) -> NoteLevels {
    NoteLevels { pan: r.f32(), mod_x: r.f32(), mod_y: r.f32(), channel: r.u8(), reverse: r.bool() }
}

pub fn write_transport(w: &mut Writer, t: &TransportInfo) {
    w.bool(t.playing);
    w.f64(t.tempo);
    w.u64(t.frame);
    w.f64(t.beats);
    w.f64(t.bar_start);
    w.u32(t.bar as u32);
    w.u32(t.numerator.into());
    w.u32(t.denominator.into());
    w.opt(t.looping, |w, (a, b)| {
        w.f64(a);
        w.f64(b);
    });
}

fn read_transport(r: &mut Reader) -> TransportInfo {
    TransportInfo {
        playing: r.bool(),
        tempo: r.f64(),
        frame: r.u64(),
        beats: r.f64(),
        bar_start: r.f64(),
        bar: r.u32() as i32,
        numerator: r.u32() as u16,
        denominator: r.u32() as u16,
        looping: r.opt(|r| (r.f64(), r.f64())),
    }
}

pub fn write_desc(w: &mut Writer, d: &Descriptor) {
    for s in [&d.id, &d.name, &d.vendor, &d.version] {
        w.str(s);
    }
    w.list(&d.features, |w, f| w.str(f));
    w.u8(match d.kind {
        Kind::Instrument => 0,
        Kind::Effect => 1,
        Kind::Other => 2,
    });
}

/// A plugin of file `path` as the bridge listed it.
pub fn read_desc(r: &mut Reader, format: Format, path: &std::path::Path) -> Descriptor {
    Descriptor {
        format,
        id: r.str(),
        name: r.str(),
        vendor: r.str(),
        version: r.str(),
        features: r.list(|r| r.str()),
        kind: match r.u8() {
            0 => Kind::Instrument,
            1 => Kind::Effect,
            _ => Kind::Other,
        },
        path: path.to_path_buf(),
    }
}

/// What stays the same for an instance's life.
#[derive(Default)]
pub struct About {
    pub help: Option<String>,
    pub note_ports: Vec<os_engine::NoteOutputPort>,
}

impl About {
    pub fn of(p: &dyn Plugin) -> About {
        About { help: p.help_url(), note_ports: p.note_output_ports() }
    }
    pub fn write(&self, w: &mut Writer) {
        w.opt(self.help.as_deref(), |w, s| w.str(s));
        w.list(&self.note_ports, |w, p| {
            w.u32(p.id);
            w.u32(p.index);
            w.str(&p.name);
        });
    }
    pub fn read(r: &mut Reader) -> About {
        About {
            help: r.opt(|r| r.str()),
            note_ports: r.list(|r| os_engine::NoteOutputPort { id: r.u32(), index: r.u32(), name: r.str() }),
        }
    }
}

/// The instance's answers to the calls that only look, sent whenever they may have changed: the client gives them
/// without asking.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub stopped: Option<u32>,
    pub live: Live,
    pub extra_outputs: u32,
    pub extra_outputs_fx: u32,
    pub extra_output_names: Vec<String>,
    pub extra_input_names: Vec<Option<String>>,
    /// The yes / no answers, in the order of [`Status::flags_of`].
    pub flags: u32,
    pub editor_size: Option<(u32, u32)>,
}

/// The part that changes with every block.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Live {
    pub voices: u32,
    pub active: bool,
    pub latency: u32,
    pub requested: bool,
}

impl Live {
    pub fn of(p: &dyn Plugin) -> Live {
        Live { voices: p.voices() as u32, active: p.active(), latency: p.latency(), requested: p.process_requested_fx() }
    }
    pub fn write(&self, w: &mut Writer) {
        w.u32(self.voices);
        w.bool(self.active);
        w.u32(self.latency);
        w.bool(self.requested);
    }
    pub fn read(r: &mut Reader) -> Live {
        Live { voices: r.u32(), active: r.bool(), latency: r.u32(), requested: r.bool() }
    }
}

/// `Status::flags` bits.
pub mod flag {
    pub const TAKES_TUNING: u32 = 1 << 0;
    pub const TUNES_BY_BEND: u32 = 1 << 1;
    pub const TUNES_SCHEDULED: u32 = 1 << 2;
    pub const NOTE_ONLY: u32 = 1 << 3;
    pub const TICK_PARAMS: u32 = 1 << 4;
    pub const TICK_PARAMS_FX: u32 = 1 << 5;
    pub const VOICE_GAINS: u32 = 1 << 6;
    pub const VOICE_ENDS: u32 = 1 << 7;
    pub const KEY_FROM_MAIN: u32 = 1 << 8;
    pub const HAS_EDITOR: u32 = 1 << 9;
    pub const EDITOR_OPEN: u32 = 1 << 10;
    pub const MAIN_INPUT: u32 = 1 << 11;
    pub const NOTES_OUT: u32 = 1 << 12;
}

impl Status {
    fn flags_of(p: &dyn Plugin) -> u32 {
        [
            (p.takes_tuning(), flag::TAKES_TUNING),
            (p.tunes_by_bend(), flag::TUNES_BY_BEND),
            (p.tunes_scheduled(), flag::TUNES_SCHEDULED),
            (p.note_only(), flag::NOTE_ONLY),
            (p.tick_params(), flag::TICK_PARAMS),
            (p.tick_params_fx(), flag::TICK_PARAMS_FX),
            (p.voice_gains(), flag::VOICE_GAINS),
            (p.voice_ends(), flag::VOICE_ENDS),
            (p.key_from_main_fx(), flag::KEY_FROM_MAIN),
            (p.has_editor(), flag::HAS_EDITOR),
            (p.editor_open(), flag::EDITOR_OPEN),
            (p.has_main_input(), flag::MAIN_INPUT),
            (p.puts_out_notes(), flag::NOTES_OUT),
        ]
        .iter()
        .filter(|f| f.0)
        .fold(0, |a, f| a | f.1)
    }

    pub fn of(p: &dyn Plugin) -> Status {
        Status {
            stopped: p.stopped(),
            live: Live::of(p),
            extra_outputs: p.extra_outputs() as u32,
            extra_outputs_fx: p.extra_outputs_fx() as u32,
            extra_output_names: p.extra_output_names(),
            extra_input_names: p.extra_input_names(),
            flags: Status::flags_of(p),
            editor_size: p.editor_size(),
        }
    }

    pub fn has(&self, f: u32) -> bool {
        self.flags & f != 0
    }

    pub fn write(&self, w: &mut Writer) {
        w.opt(self.stopped, Writer::u32);
        self.live.write(w);
        w.u32(self.extra_outputs);
        w.u32(self.extra_outputs_fx);
        w.list(&self.extra_output_names, |w, s| w.str(s));
        w.list(&self.extra_input_names, |w, s| w.opt(s.as_deref(), |w, s| w.str(s)));
        w.u32(self.flags);
        w.opt(self.editor_size, |w, (a, b)| {
            w.u32(a);
            w.u32(b);
        });
    }

    pub fn read(r: &mut Reader) -> Status {
        Status {
            stopped: r.opt(|r| r.u32()),
            live: Live::read(r),
            extra_outputs: r.u32(),
            extra_outputs_fx: r.u32(),
            extra_output_names: r.list(|r| r.str()),
            extra_input_names: r.list(|r| r.opt(|r| r.str())),
            flags: r.u32(),
            editor_size: r.opt(|r| (r.u32(), r.u32())),
        }
    }
}

/// One parameter with its automation ranges.
#[derive(Clone)]
pub struct Param {
    pub info: Option<ParamInfo>,
    pub range: Option<(f64, f64)>,
    pub range_fx: Option<(f64, f64)>,
}

fn write_range(w: &mut Writer, v: Option<(f64, f64)>) {
    w.opt(v, |w, (a, b)| {
        w.f64(a);
        w.f64(b);
    });
}

fn read_range(r: &mut Reader) -> Option<(f64, f64)> {
    r.opt(|r| (r.f64(), r.f64()))
}

pub fn write_params(w: &mut Writer, p: &dyn Plugin) {
    let n = p.param_count();
    w.u32(n as u32);
    for i in 0..n {
        w.opt(p.param_info(i), |w, p| {
            w.u32(p.id);
            for s in [&p.name, &p.unit, &p.group] {
                w.str(s);
            }
            for v in [p.min, p.max, p.default] {
                w.f64(v);
            }
            w.u32(p.steps);
            for b in [p.automatable, p.read_only, p.hidden, p.bypass, p.enumerated] {
                w.bool(b);
            }
        });
        write_range(w, p.param_range(i));
        write_range(w, p.param_range_fx(i));
    }
}

pub fn read_params(r: &mut Reader) -> Vec<Param> {
    r.list(|r| Param {
        info: r.opt(|r| ParamInfo {
            id: r.u32(),
            name: r.str(),
            unit: r.str(),
            group: r.str(),
            min: r.f64(),
            max: r.f64(),
            default: r.f64(),
            steps: r.u32(),
            automatable: r.bool(),
            read_only: r.bool(),
            hidden: r.bool(),
            bypass: r.bool(),
            enumerated: r.bool(),
        }),
        range: read_range(r),
        range_fx: read_range(r),
    })
}

pub fn write_notes(w: &mut Writer, v: &[NoteOutput]) {
    w.list(v, |w, n| {
        w.u32(n.offset);
        w.u8(n.key);
        w.u8(n.channel);
        w.f32(n.velocity);
        w.bool(n.on);
        w.u32(n.port);
        w.opt(n.voice, |w, v| w.u32(v as u32));
    });
}

pub fn read_notes(r: &mut Reader) -> Vec<NoteOutput> {
    r.list(|r| NoteOutput {
        offset: r.u32(),
        key: r.u8(),
        channel: r.u8(),
        velocity: r.f32(),
        on: r.bool(),
        port: r.u32(),
        voice: r.opt(|r| r.u32() as i32),
    })
}

pub fn write_midi(w: &mut Writer, v: &[MidiOutput]) {
    w.list(v, |w, m| {
        w.u32(m.offset);
        w.u32(m.port);
        m.bytes.iter().for_each(|b| w.u8(*b));
    });
}

pub fn read_midi(r: &mut Reader) -> Vec<MidiOutput> {
    r.list(|r| MidiOutput { offset: r.u32(), port: r.u32(), bytes: [r.u8(), r.u8(), r.u8()] })
}

/// What the plugin did by itself, sent on the notify link; answered with an empty message.
#[derive(Default)]
pub struct News {
    pub status: Status,
    pub events: Vec<ParamEvent>,
    pub automate: Vec<u32>,
    /// Its saved state changed without a parameter.
    pub state_changed: bool,
    pub menu: Option<Menu>,
}

/// Submenus deeper than this are cut (a damaged message must not recurse without end).
const MENU_DEPTH: u32 = 16;

impl News {
    pub fn write(&self, w: &mut Writer) {
        self.status.write(w);
        w.list(&self.events, |w, e| match *e {
            ParamEvent::Begin(id) => {
                w.u8(0);
                w.u32(id);
            }
            ParamEvent::Value(id, v) => {
                w.u8(1);
                w.u32(id);
                w.f64(v);
            }
            ParamEvent::End(id) => {
                w.u8(2);
                w.u32(id);
            }
        });
        w.list(&self.automate, |w, id| w.u32(*id));
        w.u8(u8::from(self.state_changed));
        w.opt(self.menu.as_ref(), |w, m| {
            w.u64(m.id);
            w.u32(m.at.0 as u32);
            w.u32(m.at.1 as u32);
            write_items(w, &m.items);
        });
    }

    pub fn read(r: &mut Reader) -> News {
        News {
            status: Status::read(r),
            events: r.list(|r| match r.u8() {
                0 => ParamEvent::Begin(r.u32()),
                1 => ParamEvent::Value(r.u32(), r.f64()),
                _ => ParamEvent::End(r.u32()),
            }),
            automate: r.list(|r| r.u32()),
            state_changed: r.u8() != 0,
            menu: r.opt(|r| Menu { id: r.u64(), at: (r.u32() as i32, r.u32() as i32), items: read_items(r, 0) }),
        }
    }
}

fn write_items(w: &mut Writer, items: &[MenuItem]) {
    w.list(items, |w, i| match i {
        MenuItem::Separator => w.u8(0),
        MenuItem::Entry { label, pick, enabled, checked } => {
            w.u8(1);
            w.str(label);
            w.u32(*pick as u32);
            w.bool(*enabled);
            w.bool(*checked);
        }
        MenuItem::Sub { label, items } => {
            w.u8(2);
            w.str(label);
            write_items(w, items);
        }
    });
}

fn read_items(r: &mut Reader, depth: u32) -> Vec<MenuItem> {
    if depth > MENU_DEPTH {
        r.bad = true;
        return Vec::new();
    }
    r.list(|r| match r.u8() {
        1 => MenuItem::Entry { label: r.str(), pick: r.u32() as usize, enabled: r.bool(), checked: r.bool() },
        2 => MenuItem::Sub { label: r.str(), items: read_items(r, depth + 1) },
        _ => MenuItem::Separator,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn news_round_trips() {
        let menu = Menu {
            id: 7,
            at: (-3, 9),
            items: vec![
                MenuItem::Entry { label: "A".into(), pick: 1, enabled: true, checked: false },
                MenuItem::Separator,
                MenuItem::Sub { label: "More".into(), items: vec![MenuItem::Separator] },
            ],
        };
        let status = Status {
            stopped: Some(5),
            live: Live { voices: 3, active: true, latency: 64, requested: true },
            extra_input_names: vec![None, Some("Key".into())],
            flags: flag::HAS_EDITOR,
            editor_size: Some((10, 20)),
            ..Status::default()
        };
        let n = News { status: status.clone(), events: vec![ParamEvent::Begin(1), ParamEvent::Value(1, 0.25), ParamEvent::End(1)], automate: vec![4], state_changed: true, menu: Some(menu.clone()) };
        let mut w = Writer::default();
        n.write(&mut w);
        let mut r = Reader::new(&w.0);
        let b = News::read(&mut r);
        assert!(r.is_empty() && !r.bad);
        assert_eq!((b.status, b.events, b.automate, b.state_changed, b.menu), (status, n.events, n.automate, true, Some(menu)));
    }
}
