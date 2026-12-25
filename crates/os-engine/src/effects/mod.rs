// Copyright (C) 2026 ItsAlphaNeon
// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Mixer-slot effects: Lemon Studio's own recreations, configured from a project's saved
//! plugin state.

pub mod analog_phaser;
pub mod balance;
pub mod band_splitter;
pub mod bass_harmonics;
pub mod blood_overdrive;
pub mod chorus;
pub mod classic_vocoder;
pub mod compressor;
pub mod control_surface;
pub mod convolve;
pub mod convolver;
pub mod impulse_edit;
pub mod delay;
pub mod delay2;
pub mod delay_bank;
pub mod dynamics;
pub mod eq;
pub mod equo;
pub mod fast_dist;
pub mod filter;
pub mod flanger;
pub mod formula_ctrl;
pub mod freq_shifter;
mod grains;
pub mod knob;
pub mod limiter;
pub mod loudness;
pub mod loudness_meter;
pub mod love_philter;
pub(crate) mod masks;
pub mod maximus;
pub mod multiband;
pub mod multiband_delay;
pub mod oversample;
pub mod panomatic;
pub(crate) mod parts;
pub mod parametric_eq1;
pub mod peak_ctrl;
pub mod phaser;
pub mod pitch_shifter;
pub mod pitch;
pub mod planar;
pub mod master_compressor;
pub mod reverb;
pub mod send;
pub mod soft_clipper;
pub mod soundgoodizer;
pub mod spectrum;
pub mod squeeze;
pub mod stereo_enhancer;
pub mod stereo_shaper;
pub mod stereo_spread;
pub mod mute;
pub mod tone_filter;
pub mod transient_processor;
pub mod transient_splitter;
pub mod turntable;
pub mod unison_flanger;
pub mod vocoder;
pub mod voice;
pub mod voice_tuner;
pub mod wave_shaper;
pub mod xy_controller;

/// An insert effect processing interleaved stereo in place.
pub trait Effect: Send {
    fn process(&mut self, buf: &mut [f32]);
    /// Empties delay lines and filter states (a slot switched on during the song, spec: audio/mixer.md "Changes while
    /// the song plays").
    fn reset(&mut self) {}
    /// The song's tempo in BPM (effects with tempo-based times).
    fn set_tempo(&mut self, _bpm: f64) {}
    /// The delay the effect puts its output out late by, in samples (a look-ahead; spec: audio/delay-compensation.md).
    /// The engine reads it after every `process` and delays the other paths to match. Default: none.
    fn latency(&self) -> usize {
        0
    }
    /// An extra output (Fruity Stereo Shaper's difference output): the number of the track's output it goes to,
    /// counted from 1, and what the block processed last put out on it, interleaved like the block (spec:
    /// audio/sidechain.md "Extra output").
    fn extra(&self) -> Option<(usize, &[f32])> {
        None
    }
    /// An extra output to a mixer track by its number (Fruity Send's target), with what the block processed last put
    /// out on it. It is heard when the slot's track is linked to that one.
    fn extra_track(&self) -> Option<(usize, &[f32])> {
        None
    }
    /// A sidechain input (Fruity Limiter's): the number of the track's input it listens to, counted from 1, 0 = none
    /// (spec: audio/sidechain.md "Sidechain input").
    fn key_input(&self) -> usize {
        0
    }
    /// An input that replaces the slot's main processing feed. Zero keeps the track's own signal.
    fn main_input(&self) -> usize {
        0
    }
    /// Processes one block with its sidechain input `key`, interleaved like the block. Called instead of `process`
    /// when `key_input` names an input and the track has one.
    fn process_keyed(&mut self, buf: &mut [f32], _key: &[f32]) {
        self.process(buf);
    }
    /// A controller's output `k` (0..1) as the block processed last left it, for the links that read it (Fruity Peak
    /// Controller's three; spec: plugins/lemon-peak-controller.md "Links"). `None`: no such output.
    fn control(&self, _k: usize) -> Option<f32> {
        None
    }
    /// Set a direct user control of a native controller, in ten-thousandths.
    fn set_control(&mut self, _k: usize, _level: u16) {}
    /// The song's position and tempo for the block that follows, and the song tick it is with the ticks per beat
    /// (controllers that work on the song: Fruity Formula Controller; spec: plugins/lemon-formula-controller.md "Links").
    fn transport(&mut self, _song: &crate::instrument::TransportInfo, _tick: (u64, u16)) {}
    /// Auto-bypass when silent (spec: audio/auto-bypass.md): how long, in seconds, the effect's input and output must
    /// stay silent before its slot stops running it, its delay added; `None`: never (an effect that acts or sounds
    /// without input). Default: one second.
    fn quiet_hold(&self) -> Option<f32> {
        Some(1.0)
    }
}

/// Creates a Lemon Studio effect for a slot plugin, if one exists for that plugin.
/// The FLP plugin name only identifies the saved-state format.
pub fn from_slot(name: &str, state: &[u8], sample_rate: u32) -> Option<Box<dyn Effect>> {
    match name {
        control_surface::NAME => control_surface::Surface::from_state(state).map(|effect| Box::new(effect) as Box<dyn Effect>),
        "Fruity Parametric EQ 2" => eq::ParametricEq::from_state(state, sample_rate).map(|e| Box::new(e) as Box<dyn Effect>),
        "Fruity Limiter" => limiter::Limiter::from_state(state, sample_rate).map(|e| Box::new(e) as Box<dyn Effect>),
        "Fruity Reeverb 2" => reverb::Reverb::from_state(state, sample_rate).map(|e| Box::new(e) as Box<dyn Effect>),
        "Fruity Delay 3" => delay::Delay::from_state(state, sample_rate).map(|e| Box::new(e) as Box<dyn Effect>),
        "Fruity Soft Clipper" => soft_clipper::SoftClipper::from_state(state).map(|e| Box::new(e) as Box<dyn Effect>),
        "Fruity Fast Dist" => fast_dist::FastDist::from_state(state).map(|e| Box::new(e) as Box<dyn Effect>),
        "Fruity Balance" => balance::Balance::from_state(state, sample_rate).map(|e| Box::new(e) as Box<dyn Effect>),
        "Fruity Stereo Enhancer" => stereo_enhancer::StereoEnhancer::from_state(state, sample_rate).map(|e| Box::new(e) as Box<dyn Effect>),
        "Fruity Chorus" => chorus::Chorus::from_state(state, sample_rate).map(|e| Box::new(e) as Box<dyn Effect>),
        "Fruity Flanger" => flanger::Flanger::from_state(state, sample_rate).map(|e| Box::new(e) as Box<dyn Effect>),
        "Fruity Phaser" => phaser::Phaser::from_state(state, sample_rate).map(|e| Box::new(e) as Box<dyn Effect>),
        "Fruity Stereo Shaper" => stereo_shaper::StereoShaper::from_state(state, sample_rate).map(|e| Box::new(e) as Box<dyn Effect>),
        "Fruity Love Philter" => love_philter::LovePhilter::from_state(state, sample_rate).map(|e| Box::new(e) as Box<dyn Effect>),
        "Maximus" => maximus::Maximus::from_state(state, sample_rate).map(|e| Box::new(e) as Box<dyn Effect>),
        "Transient Processor" => {
            transient_processor::TransientProcessor::from_state(state, sample_rate).map(|e| Box::new(e) as Box<dyn Effect>)
        }
        "Fruity Filter" => filter::Filter::from_state(state, sample_rate).map(|e| Box::new(e) as Box<dyn Effect>),
        "Fruity Peak Controller" => peak_ctrl::PeakController::from_state(state).map(|e| Box::new(e) as Box<dyn Effect>),
        "Fruity Formula Controller" => {
            formula_ctrl::FormulaController::from_state(state).map(|e| Box::new(e) as Box<dyn Effect>)
        }
        "Vocodex" => vocoder::VocoderFx::from_state(state, sample_rate).map(|e| Box::new(e) as Box<dyn Effect>),
        "Fruity Compressor" => {
            planar::from_ints::<{ compressor::PARAMS }, _>(state, 1, |v| compressor::Compressor::new(sample_rate, v))
        }
        "Fruity Delay 2" => planar::from_ints::<{ delay2::PARAMS }, _>(state, 0, |v| delay2::Delay2::new(sample_rate, v)),
        "Fruity Send" => send::SendSlot::from_state(state, sample_rate).map(|e| Box::new(e) as Box<dyn Effect>),
        "Fruity WaveShaper" => {
            wave_shaper::WaveShaper::from_state(sample_rate, state).map(|e| Box::new(planar::Slot::new(e)) as Box<dyn Effect>)
        }
        "Fruity Blood Overdrive" => {
            planar::from_ints::<{ blood_overdrive::PARAMS }, _>(state, 1, |v| blood_overdrive::Overdrive::new(sample_rate, v))
        }
        "Fruity PanOMatic" => planar::from_ints::<{ panomatic::PARAMS }, _>(state, 0, |v| panomatic::AutoPan::new(sample_rate, v)),
        "Fruity Multiband Compressor" => {
            planar::from_ints::<{ multiband::PARAMS }, _>(state, 1, |v| multiband::Multiband::new(sample_rate, v))
        }
        "Fruity Parametric EQ" => {
            planar::from_ints::<{ parametric_eq1::PARAMS }, _>(state, 0, |v| parametric_eq1::SevenBand::new(sample_rate, v))
        }
        // A state of 8 bytes has no version (PyFLP reads both).
        "Soundgoodizer" => planar::from_ints::<{ soundgoodizer::PARAMS }, _>(state, usize::from(state.len() != 8), |v| {
            soundgoodizer::Sweetener::new(sample_rate, v)
        }),
        // Projects and other programs do not agree on the capitals of some names.
        _ => {
            let known = ["Fruity WaveShaper", "Fruity PanOMatic", "Fruity Blood Overdrive", "Fruity Delay 2"];
            let known = known.into_iter().find(|k| *k != name && k.eq_ignore_ascii_case(name))?;
            from_slot(known, state, sample_rate)
        }
    }
}

/// Little-endian int32 field `k` of a saved state.
pub(crate) fn field(state: &[u8], k: usize) -> Option<i32> {
    state.get(4 * k..4 * k + 4).map(|b| i32::from_le_bytes(b.try_into().unwrap()))
}

/// `N` little-endian int32 fields of a saved state from field `first` on; `None` when the state is shorter.
pub(crate) fn ints<const N: usize>(state: &[u8], first: usize) -> Option<[i32; N]> {
    let mut v = [0; N];
    for (k, x) in v.iter_mut().enumerate() {
        *x = field(state, first + k)?;
    }
    Some(v)
}

/// Values as a saved state of little-endian int32 fields.
pub(crate) fn state_of(v: &[i32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

