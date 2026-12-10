// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! A CLAP entry table without exported symbols, for plugins compiled into Lemon Studio itself.
//!
//! nih-plug's `nih_export_clap!` / `nih_export_vst3!` define the C entry points (`clap_entry`, `GetPluginFactory`,
//! `InitDll`, ...). Two plugins linked into one program would define them twice, so a plugin crate built with its
//! `linked` feature skips those exports and offers [`linked_clap_entry!`]'s table instead; the host passes its
//! address to `os_clap::Library::from_entry`. The table works like the exported one (same descriptors, same
//! wrapper), only without the global symbol.
//!
// spec: plugins/plugin-formats.md (built-in plugins)

/// Static metadata and entry pointer of a built-in CLAP plugin linked into Lemon Studio.
/// Reading this struct avoids invoking the plugin's factory or initializing its `PluginDescriptor` until an instance is created.
#[derive(Clone, Copy)]
pub struct LinkedPlugin {
    pub id: &'static str,
    pub name: &'static str,
    pub vendor: &'static str,
    pub version: &'static str,
    pub features: &'static [&'static str],
    pub entry: *const std::ffi::c_void,
}

// SAFETY: `entry` points to an immutable `'static` `clap_plugin_entry` table.
unsafe impl Send for LinkedPlugin {}
// SAFETY: `entry` points to an immutable `'static` `clap_plugin_entry` table.
unsafe impl Sync for LinkedPlugin {}

/// Compile-time string form of a nih-plug `ClapFeature` (matches `ClapFeature::as_str`).
pub const fn feature_str(f: ::nih_plug::prelude::ClapFeature) -> &'static str {
    use ::nih_plug::prelude::ClapFeature;
    match f {
        ClapFeature::Instrument => "instrument",
        ClapFeature::AudioEffect => "audio-effect",
        ClapFeature::NoteDetector => "note-detector",
        ClapFeature::NoteEffect => "note-effect",
        ClapFeature::Analyzer => "analyzer",
        ClapFeature::Synthesizer => "synthesizer",
        ClapFeature::Sampler => "sampler",
        ClapFeature::Drum => "drum",
        ClapFeature::DrumMachine => "drum-machine",
        ClapFeature::Filter => "filter",
        ClapFeature::Phaser => "phaser",
        ClapFeature::Equalizer => "equalizer",
        ClapFeature::Deesser => "de-esser",
        ClapFeature::PhaseVocoder => "phase-vocoder",
        ClapFeature::Granular => "granular",
        ClapFeature::FrequencyShifter => "frequency-shifter",
        ClapFeature::PitchShifter => "pitch-shifter",
        ClapFeature::Distortion => "distortion",
        ClapFeature::TransientShaper => "transient-shaper",
        ClapFeature::Compressor => "compressor",
        ClapFeature::Expander => "expander",
        ClapFeature::Gate => "gate",
        ClapFeature::Limiter => "limiter",
        ClapFeature::Flanger => "flanger",
        ClapFeature::Chorus => "chorus",
        ClapFeature::Delay => "delay",
        ClapFeature::Reverb => "reverb",
        ClapFeature::Tremolo => "tremolo",
        ClapFeature::Glitch => "glitch",
        ClapFeature::Utility => "utility",
        ClapFeature::PitchCorrection => "pitch-correction",
        ClapFeature::Restoration => "restoration",
        ClapFeature::MultiEffects => "multi-effects",
        ClapFeature::Mixing => "mixing",
        ClapFeature::Mastering => "mastering",
        ClapFeature::Mono => "mono",
        ClapFeature::Stereo => "stereo",
        ClapFeature::Surround => "surround",
        ClapFeature::Ambisonic => "ambisonic",
        ClapFeature::Custom(s) => s,
    }
}

/// Defines `pub static LINKED_CLAP_ENTRY: clap_plugin_entry` and `pub static LINKED_PLUGIN: LinkedPlugin` for one plugin type.
#[macro_export]
macro_rules! linked_clap_entry {
    ($plugin_ty:ty) => {
        #[doc(hidden)]
        mod linked_clap {
            use ::nih_plug::wrapper::clap::{
                clap_host, clap_plugin, clap_plugin_descriptor, clap_plugin_factory, PluginDescriptor, Wrapper, CLAP_PLUGIN_FACTORY_ID,
            };
            use ::std::ffi::{c_void, CStr};
            use ::std::os::raw::c_char;
            use ::std::sync::{Arc, OnceLock};

            use super::*;

            const FACTORY: clap_plugin_factory = clap_plugin_factory {
                get_plugin_count: Some(get_plugin_count),
                get_plugin_descriptor: Some(get_plugin_descriptor),
                create_plugin: Some(create_plugin),
            };

            static DESCRIPTOR: OnceLock<PluginDescriptor> = OnceLock::new();

            fn descriptor() -> &'static PluginDescriptor {
                DESCRIPTOR.get_or_init(PluginDescriptor::for_plugin::<$plugin_ty>)
            }

            unsafe extern "C" fn get_plugin_count(_factory: *const clap_plugin_factory) -> u32 {
                1
            }

            unsafe extern "C" fn get_plugin_descriptor(_factory: *const clap_plugin_factory, index: u32) -> *const clap_plugin_descriptor {
                if index == 0 { descriptor().clap_plugin_descriptor() } else { ::std::ptr::null() }
            }

            unsafe extern "C" fn create_plugin(_factory: *const clap_plugin_factory, host: *const clap_host, plugin_id: *const c_char) -> *const clap_plugin {
                // SAFETY: the host passes a valid C string (CLAP factory contract).
                if plugin_id.is_null() || unsafe { CStr::from_ptr(plugin_id) } != descriptor().clap_id() {
                    return ::std::ptr::null();
                }
                // The wrapper's `destroy` takes this reference back (as in nih-plug's own factory).
                // SAFETY: `Wrapper::new` returns a live Arc; its plugin struct outlives the returned pointer.
                unsafe { (*Arc::into_raw(Wrapper::<$plugin_ty>::new(host))).clap_plugin.as_ptr() }
            }

            pub extern "C" fn init(_plugin_path: *const c_char) -> bool {
                true
            }

            pub extern "C" fn deinit() {}

            pub extern "C" fn get_factory(factory_id: *const c_char) -> *const c_void {
                // SAFETY: the host passes a valid C string (CLAP entry contract).
                if !factory_id.is_null() && unsafe { CStr::from_ptr(factory_id) } == CLAP_PLUGIN_FACTORY_ID {
                    &FACTORY as *const _ as *const c_void
                } else {
                    ::std::ptr::null()
                }
            }

            const FEATURE_COUNT: usize = <$plugin_ty as ::nih_plug::prelude::ClapPlugin>::CLAP_FEATURES.len();
            pub const FEATURES: [&'static str; FEATURE_COUNT] = {
                let src = <$plugin_ty as ::nih_plug::prelude::ClapPlugin>::CLAP_FEATURES;
                let mut out = [""; FEATURE_COUNT];
                let mut i = 0;
                while i < FEATURE_COUNT {
                    out[i] = $crate::linked::feature_str(src[i]);
                    i += 1;
                }
                out
            };
        }

        /// The plugin's CLAP entry table for hosting it inside the same program (no exported symbol).
        pub static LINKED_CLAP_ENTRY: ::nih_plug::wrapper::clap::clap_plugin_entry = ::nih_plug::wrapper::clap::clap_plugin_entry {
            clap_version: ::nih_plug::wrapper::clap::CLAP_VERSION,
            init: Some(self::linked_clap::init),
            deinit: Some(self::linked_clap::deinit),
            get_factory: Some(self::linked_clap::get_factory),
        };

        /// Static metadata and entry pointer for lazy built-in plugin listing without faulting unused plugin code.
        pub static LINKED_PLUGIN: $crate::linked::LinkedPlugin = $crate::linked::LinkedPlugin {
            id: <$plugin_ty as ::nih_plug::prelude::ClapPlugin>::CLAP_ID,
            name: <$plugin_ty as ::nih_plug::prelude::Plugin>::NAME,
            vendor: <$plugin_ty as ::nih_plug::prelude::Plugin>::VENDOR,
            version: <$plugin_ty as ::nih_plug::prelude::Plugin>::VERSION,
            features: &self::linked_clap::FEATURES,
            entry: &LINKED_CLAP_ENTRY as *const _ as *const ::std::ffi::c_void,
        };
    };
}
