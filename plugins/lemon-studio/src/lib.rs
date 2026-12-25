// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Studio as an instrument in another program, as FL Studio's own plugin is: one version with a stereo output and
//! one with 16. The plugin is small. It starts the installed Lemon Studio as a process of its own for each instance
//! ([`studio`]), hands it the other program's song position, tempo and MIDI with every block, and plays what comes
//! back. The project is kept in the other program's song.
//!
//! FL Studio's plugin: <https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/flstudio_vst_plugin.htm>
#![allow(semicolon_in_expressions_from_non_local_macros)]

mod panel;
mod studio;

use std::marker::PhantomData;
use std::sync::Arc;
use std::time::Duration;

use lemon_small_fx::editor::FxEditor;
use nih_plug::prelude::*;
use os_bridge::studio::{Format, Time};

use studio::{Core, Song, Watch};

/// The longest a block is waited for while the other program plays live: a longer hold-up is heard as a gap.
const LIVE: Duration = Duration::from_millis(500);
/// The same while it exports.
const OFFLINE: Duration = Duration::from_secs(150);

pub trait Outputs: Send + Sync + 'static {
    const NAME: &'static str;
    const CLAP_ID: &'static str;
    const CLASS_ID: [u8; 16];
    const LAYOUTS: &'static [AudioIOLayout];
}

const STEREO: AudioIOLayout = AudioIOLayout { main_input_channels: None, main_output_channels: NonZeroU32::new(2), ..AudioIOLayout::const_default() };

pub struct One;
impl Outputs for One {
    const NAME: &'static str = "Lemon Studio";
    const CLAP_ID: &'static str = "org.lemonstudio.lemon-studio";
    const CLASS_ID: [u8; 16] = *b"LemonStudioInDaw";
    const LAYOUTS: &'static [AudioIOLayout] = &[STEREO];
}

pub struct Multi;
impl Outputs for Multi {
    const NAME: &'static str = "Lemon Studio Multi";
    const CLAP_ID: &'static str = "org.lemonstudio.lemon-studio-multi";
    const CLASS_ID: [u8; 16] = *b"LemonStudioMulti";
    const LAYOUTS: &'static [AudioIOLayout] = &[AudioIOLayout {
        aux_output_ports: &[new_nonzero_u32(2); 15],
        names: PortNames {
            aux_outputs: &[
                "Lemon 2", "Lemon 3", "Lemon 4", "Lemon 5", "Lemon 6", "Lemon 7", "Lemon 8", "Lemon 9", "Lemon 10", "Lemon 11", "Lemon 12", "Lemon 13",
                "Lemon 14", "Lemon 15", "Lemon 16",
            ],
            ..PortNames::const_default()
        },
        ..STEREO
    }];
}

pub type LemonStudio = InDaw<One>;
pub type LemonStudioMulti = InDaw<Multi>;

pub struct InDaw<O: Outputs> {
    song: Arc<Song>,
    core: Arc<Core>,
    /// Ends before `core`'s Lemon Studio does.
    watch: Option<Watch>,
    notes: Vec<(u32, [u8; 3])>,
    offline: bool,
    outputs: PhantomData<O>,
}

impl<O: Outputs> Default for InDaw<O> {
    fn default() -> Self {
        let core = Arc::new(Core::new());
        InDaw { song: Arc::new(Song(core.clone())), core, watch: None, notes: Vec::with_capacity(1024), offline: false, outputs: PhantomData }
    }
}

impl<O: Outputs> Drop for InDaw<O> {
    fn drop(&mut self) {
        // The program may unload this library next: no thread of it is left.
        drop(self.watch.take());
        self.core.end();
    }
}

/// `e` as a MIDI message.
fn midi(e: &NoteEvent<()>) -> Option<[u8; 3]> {
    let seven = |v: f32| (v * 127.0).round().clamp(0.0, 127.0) as u8;
    Some(match *e {
        NoteEvent::NoteOn { channel, note, velocity, .. } => [0x90 | channel & 15, note & 127, seven(velocity).max(1)],
        NoteEvent::NoteOff { channel, note, velocity, .. } => [0x80 | channel & 15, note & 127, seven(velocity)],
        NoteEvent::Choke { channel, note, .. } => [0x80 | channel & 15, note & 127, 64],
        NoteEvent::PolyPressure { channel, note, pressure, .. } => [0xa0 | channel & 15, note & 127, seven(pressure)],
        NoteEvent::MidiChannelPressure { channel, pressure, .. } => [0xd0 | channel & 15, seven(pressure), 0],
        NoteEvent::MidiCC { channel, cc, value, .. } => [0xb0 | channel & 15, cc & 127, seven(value)],
        NoteEvent::MidiProgramChange { channel, program, .. } => [0xc0 | channel & 15, program & 127, 0],
        NoteEvent::MidiPitchBend { channel, value, .. } => {
            let v = (value * 16384.0).round().clamp(0.0, 16383.0) as u16;
            [0xe0 | channel & 15, (v & 127) as u8, (v >> 7) as u8]
        }
        _ => return None,
    })
}

impl<O: Outputs> Plugin for InDaw<O> {
    const NAME: &'static str = O::NAME;
    const VENDOR: &'static str = "Lemon Studio";
    const URL: &'static str = "";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");
    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = O::LAYOUTS;
    const MIDI_INPUT: MidiConfig = MidiConfig::MidiCCs;
    const SAMPLE_ACCURATE_AUTOMATION: bool = false;

    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.song.clone()
    }

    fn editor(&mut self, _async_executor: AsyncExecutor<Self>) -> Option<Box<dyn Editor>> {
        Some(Box::new(FxEditor::new(panel::SPEC, self.core.fx.clone(), self.core.shown.clone())))
    }

    fn initialize(&mut self, layout: &AudioIOLayout, config: &BufferConfig, _ctx: &mut impl InitContext<Self>) -> bool {
        self.offline = config.process_mode == ProcessMode::Offline;
        let pairs = 1 + layout.aux_output_ports.len() as u32;
        self.core.open(Format { rate: config.sample_rate.round() as u32, block: config.max_buffer_size.max(1), pairs });
        self.watch.get_or_insert_with(|| Watch::start(self.core.clone()));
        // Without a Lemon Studio to play it still loads: the panel says what is missing.
        true
    }

    fn process(&mut self, buffer: &mut Buffer, aux: &mut AuxiliaryBuffers, ctx: &mut impl ProcessContext<Self>) -> ProcessStatus {
        for ch in buffer.as_slice() {
            ch.fill(0.0);
        }
        for ch in aux.outputs.iter_mut().flat_map(|p| p.as_slice()) {
            ch.fill(0.0);
        }
        self.notes.clear();
        while let Some(e) = ctx.next_event() {
            if let Some(m) = midi(&e) {
                self.notes.push((e.timing(), m));
            }
        }
        let t = ctx.transport();
        let offline = self.offline;
        let time = Time { playing: t.playing, beats: t.pos_beats().unwrap_or(0.0), tempo: t.tempo.unwrap_or(0.0), offline };
        let frames = buffer.samples();
        self.core.block(time, frames, &self.notes, if offline { OFFLINE } else { LIVE }, |k, pair| {
            let fill = |port: &mut [&mut [f32]]| {
                for (side, ch) in port.iter_mut().take(2).enumerate() {
                    for (o, f) in ch.iter_mut().zip(pair.chunks_exact(2)) {
                        *o = f[side];
                    }
                }
            };
            match k {
                0 => fill(buffer.as_slice()),
                _ => {
                    if let Some(p) = aux.outputs.get_mut(k - 1) {
                        fill(p.as_slice());
                    }
                }
            }
        });
        // Something may be played in Lemon Studio at any moment.
        ProcessStatus::KeepAlive
    }
}

impl<O: Outputs> ClapPlugin for InDaw<O> {
    const CLAP_ID: &'static str = O::CLAP_ID;
    const CLAP_DESCRIPTION: Option<&'static str> = Some("Lemon Studio, playing in this program");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_ALWAYS_PROCESS: bool = true;
    const CLAP_FEATURES: &'static [ClapFeature] = &[ClapFeature::Instrument, ClapFeature::Stereo];
}

impl<O: Outputs> Vst3Plugin for InDaw<O> {
    const VST3_CLASS_ID: [u8; 16] = O::CLASS_ID;
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] = &[Vst3SubCategory::Instrument, Vst3SubCategory::Synth];
}

nih_export_clap!(LemonStudio, LemonStudioMulti);
nih_export_vst3!(LemonStudio, LemonStudioMulti);

/// The Audio Units: Logic Pro and GarageBand load nothing else. Their subtypes are in the bundle's `Info.plist` too
/// (tools/bundle-plugins).
const UNITS: [os_au_unit::Offered; 2] =
    [os_au_unit::Offered { subtype: *b"LmSt", plugin: c"org.lemonstudio.lemon-studio" }, os_au_unit::Offered { subtype: *b"LmSM", plugin: c"org.lemonstudio.lemon-studio-multi" }];

/// Makes the Audio Units' instances.
///
/// # Safety
/// `desc` is null or valid.
#[unsafe(no_mangle)]
#[allow(non_snake_case)]
pub unsafe extern "C" fn LemonStudioAUFactory(desc: *const os_au_unit::AudioComponentDescription) -> *mut std::ffi::c_void {
    unsafe { os_au_unit::make((&raw const clap_entry).cast(), &UNITS, desc) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_become_midi() {
        let on = |velocity| NoteEvent::NoteOn { timing: 0, voice_id: None, channel: 3, note: 60, velocity };
        assert_eq!(midi(&on(1.0)), Some([0x93, 60, 127]));
        assert_eq!(midi(&on(0.0)), Some([0x93, 60, 1]), "a note on with no velocity would be a note off");
        assert_eq!(midi(&NoteEvent::MidiPitchBend { timing: 0, channel: 0, value: 0.5 }), Some([0xe0, 0, 64]));
        assert_eq!(midi(&NoteEvent::MidiCC { timing: 0, channel: 15, cc: 7, value: 1.0 }), Some([0xbf, 7, 127]));
    }

    #[test]
    fn the_two_versions_have_fl_studios_outputs() {
        let ports = |l: &[AudioIOLayout]| 1 + l[0].aux_output_ports.len();
        assert_eq!((ports(One::LAYOUTS), ports(Multi::LAYOUTS)), (1, 16));
    }
}
