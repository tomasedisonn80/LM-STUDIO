// Copyright (C) 2026 ItsAlphaNeon
// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Vocoder: Lemon Studio's vocoder (a recreation of FL's Vocodex) as a VST3 / CLAP plugin. Stereo in and out,
//! with a stereo sidechain input bus. The modulator and the carrier are picked from the main input (the track's own
//! audio) and the sidechain by the two input settings, as the original picks them from its track and the tracks
//! sidechained to it: by default the modulator is the main input and the carrier the sidechain.
//!
//! The vocoder is `os_engine::effects::vocoder`, which the engine also plays project slots with; the settings, the
//! parameters and the editor are `lemon_small_fx::vocoder`.
//!
// spec: plugins/lemon-vocoder.md, plugins/vocodex.md
#![allow(semicolon_in_expressions_from_non_local_macros)]

use std::cell::RefCell;
use std::num::NonZeroU32;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use lemon_small_fx::params::FxParams;
use lemon_small_fx::vocoder::{self as vc, SPEC};
#[cfg(feature = "editor")]
use lemon_small_fx::editor;
use lemon_small_fx::Shared;
use nih_plug::prelude::*;
use os_engine::effects::vocoder::{Settings, Vocoder};

#[derive(Default)]
struct VocoderScratch {
    own: [Vec<f32>; 2],
    side: [Vec<f32>; 2],
    silent: Vec<f32>,
    out: [Vec<f32>; 2],
}

impl VocoderScratch {
    fn ensure(&mut self, n: usize) {
        for v in self.own.iter_mut().chain(self.side.iter_mut()).chain(self.out.iter_mut()).chain(std::iter::once(&mut self.silent)) {
            if v.len() < n {
                v.resize(n, 0.0);
            }
        }
    }
}

thread_local! {
    static LEMON_VOCODER_SCRATCH: RefCell<VocoderScratch> = RefCell::new(VocoderScratch::default());
}

pub struct LemonVocoder {
    params: Arc<FxParams>,
    shared: Arc<Shared>,
    raw: Vec<u8>,
    raw_settings: Settings,
    raw_seen: u64,
    /// The settings as last read, in a list that keeps its size.
    values: Vec<i32>,
    rate: u32,
    dsp: Option<Vocoder>,
    /// What the vocoder plays (kept to see changes without rebuilding it).
    now: Settings,
}

impl Default for LemonVocoder {
    fn default() -> Self {
        let now = Settings::default();
        LemonVocoder {
            params: Arc::new(FxParams::new(SPEC)),
            shared: Arc::new(Shared::default()),
            raw: lemon_small_fx::params::default_state(SPEC),
            raw_seen: u64::MAX,
            values: vec![0; SPEC.settings.len()],
            raw_settings: now,
            rate: 44100,
            dsp: None,
            now,
        }
    }
}

impl LemonVocoder {
    fn dsp_mut(&mut self) -> &mut Vocoder {
        let rate = self.rate;
        let now = self.now;
        self.dsp.get_or_insert_with(|| {
            let mut v = Vocoder::new(rate, now.params());
            v.set_internal_carrier(now.internal_carrier());
            v
        })
    }

    /// What the vocoder plays: the saved state (its curves and the settings no parameter covers) under the parameters
    /// (an editor edit the host has not confirmed yet wins; stored values out of a knob's range play as stored).
    fn settings(&mut self) -> Settings {
        let v = self.params.raw_version.load(Ordering::Acquire);
        if v != self.raw_seen {
            if let Ok(b) = self.params.raw.try_read() {
                self.raw.clone_from(&b);
                self.raw_settings = Settings::from_state(&b).unwrap_or_default();
                self.raw_seen = v;
            }
        }
        self.params.settings_into(&self.raw, &mut self.values);
        vc::apply_settings(self.raw_settings, &self.values)
    }

    fn apply(&mut self) {
        let s = self.settings();
        if s != self.now || self.dsp.is_none() {
            self.now = s;
            let dsp = self.dsp_mut();
            dsp.set(s.params());
            dsp.set_internal_carrier(s.internal_carrier());
        }
    }
}

impl Plugin for LemonVocoder {
    const NAME: &'static str = SPEC.name;
    const VENDOR: &'static str = "Lemon Studio";
    const URL: &'static str = "";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    // Stereo with a stereo sidechain input, the carrier's by default (spec plugins/lemon-vocoder.md §1).
    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[AudioIOLayout {
        main_input_channels: NonZeroU32::new(2),
        main_output_channels: NonZeroU32::new(2),
        aux_input_ports: &[new_nonzero_u32(2)],
        names: PortNames { aux_inputs: &["Sidechain"], ..PortNames::const_default() },
        ..AudioIOLayout::const_default()
    }];
    const MIDI_INPUT: MidiConfig = MidiConfig::Basic;
    const SAMPLE_ACCURATE_AUTOMATION: bool = false;

    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    #[cfg(feature = "editor")]
    fn editor(&mut self, _async_executor: AsyncExecutor<Self>) -> Option<Box<dyn Editor>> {
        Some(Box::new(editor::FxEditor::new(SPEC, self.params.clone(), self.shared.clone())))
    }

    fn initialize(&mut self, _layout: &AudioIOLayout, config: &BufferConfig, _ctx: &mut impl InitContext<Self>) -> bool {
        let rate = config.sample_rate.round() as u32;
        self.rate = rate;
        self.shared.rate.store(rate, Ordering::Relaxed);
        self.raw_seen = u64::MAX;
        if let Some(dsp) = &mut self.dsp {
            dsp.set_sample_rate(rate);
        }
        self.apply();
        true
    }

    fn reset(&mut self) {
        if let Some(dsp) = &mut self.dsp {
            dsp.reset();
        }
    }

    fn process(&mut self, buffer: &mut Buffer, aux: &mut AuxiliaryBuffers, ctx: &mut impl ProcessContext<Self>) -> ProcessStatus {
        self.apply();
        let n = buffer.samples();
        let main = buffer.as_slice();
        if main.len() < 2 {
            return ProcessStatus::Normal;
        }
        let routing = self.now.routing();
        let dsp = self.dsp_mut();
        LEMON_VOCODER_SCRATCH.with(|cell| {
            let sc = &mut *cell.borrow_mut();
            sc.ensure(n);
            sc.own[0][..n].copy_from_slice(&main[0][..n]);
            sc.own[1][..n].copy_from_slice(&main[1][..n]);
            let side = aux.inputs.first().map(|b| b.as_slice_immutable()).filter(|s| s.len() >= 2);
            match side {
                Some(s) => {
                    sc.side[0][..n].copy_from_slice(&s[0][..n]);
                    sc.side[1][..n].copy_from_slice(&s[1][..n]);
                }
                None => {
                    sc.side[0][..n].fill(0.0);
                    sc.side[1][..n].fill(0.0);
                }
            }
            let (m, c) = routing.pick((&sc.own[0][..n], &sc.own[1][..n]), (&sc.side[0][..n], &sc.side[1][..n]), &sc.silent[..n]);
            let [ol, or] = &mut sc.out;
            let mut at = 0;
            while let Some(event) = ctx.next_event() {
                let end = (event.timing() as usize).min(n);
                if end > at {
                    dsp.process((&m.0[at..end], &m.1[at..end]), (&c.0[at..end], &c.1[at..end]), (&mut ol[at..end], &mut or[at..end]));
                    at = end;
                }
                match event {
                    NoteEvent::NoteOn { note, .. } => dsp.carrier_key(note, true),
                    NoteEvent::NoteOff { note, .. } | NoteEvent::Choke { note, .. } => dsp.carrier_key(note, false),
                    _ => {}
                }
            }
            dsp.process((&m.0[at..n], &m.1[at..n]), (&c.0[at..n], &c.1[at..n]), (&mut ol[at..n], &mut or[at..n]));
            main[0][..n].copy_from_slice(&sc.out[0][..n]);
            main[1][..n].copy_from_slice(&sc.out[1][..n]);
        });
        if dsp.is_quiet() { ProcessStatus::Normal } else { ProcessStatus::KeepAlive }
    }
}

impl ClapPlugin for LemonVocoder {
    const CLAP_ID: &'static str = "org.lemonstudio.lemon-vocoder";
    const CLAP_DESCRIPTION: Option<&'static str> = Some("Lemon Studio's vocoder");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[ClapFeature::AudioEffect, ClapFeature::Stereo];
}

impl Vst3Plugin for LemonVocoder {
    const VST3_CLASS_ID: [u8; 16] = *b"LemonStudioVocdr";
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] = &[Vst3SubCategory::Fx];
}

// Built as a plugin module: the C entry points hosts look for. Linked into Lemon Studio (`linked` feature): only the
// symbol-free table, so several Lemon plugins fit in one program (spec: plugins/plugin-formats.md).
#[cfg(not(feature = "linked"))]
nih_export_clap!(LemonVocoder);
#[cfg(not(feature = "linked"))]
nih_export_vst3!(LemonVocoder);
os_plugkit::linked_clap_entry!(LemonVocoder);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_instance_plays_the_originals_default_with_the_carrier_on_the_sidechain() {
        let mut p = LemonVocoder::default();
        assert_eq!(p.settings(), Settings::default());
        let r = p.settings().routing();
        assert_eq!((r.modulator, r.carrier, r.lr), (0, 1, false));
        assert_eq!(<LemonVocoder as Plugin>::NAME, "Lemon Vocoder");
        // An editor edit reaches what it plays: the band count at its lowest (5).
        let id = p.params.p[vc::BANDS].as_ptr();
        p.params.live.set(id, 0.0);
        assert_eq!(p.settings().v[os_engine::effects::vocoder::BANDS], 5);
    }
}
