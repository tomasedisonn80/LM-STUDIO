// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The starter library: the drums, loops and instruments of `os_library`, drum kits and channel presets made of them,
//! demo projects ([`songs`]) and project templates.
//!
//! Nothing of it is shipped as audio. The program renders it into the user folder once, on a thread of its own, the
//! first time it runs (and again when [`os_library::VERSION`] goes up), so the download and the repository stay small
//! and every sound's origin is its code. What was installed is written to `starter-library.txt` in the user folder:
//! a user who deletes the library does not get it back unless that file goes too.
//!
//! A project or preset names a library file by its full path on this machine. Where that does not exist (the project
//! came from another machine), `os_engine::sample` finds the same file in this machine's library
//! (`set_library`).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use os_model::{Channel, ChannelKind, Project};

pub mod songs;

/// The library's folder in the user folder, and its name in the browser.
pub const FOLDER: &str = os_engine::sample::LIBRARY_FOLDER;
/// Remembers the version installed.
const MARKER: &str = "starter-library.txt";

pub const DRUMS: &str = "Drums";
pub const LOOPS: &str = "Loops";
pub const INSTRUMENTS: &str = "Instruments";
pub const KITS: &str = "Drum kits";
pub const DEMOS: &str = "Demo projects";
/// The user folder's template folder (`os-app`'s `templates`).
const TEMPLATES: &str = "Templates";

/// The library's folder, once it is there.
pub fn root() -> Option<PathBuf> {
    os_paths::user_file(FOLDER).filter(|d| d.is_dir())
}

/// Whether user folder `user` has had this version of the library.
pub fn installed(user: &Path) -> bool {
    std::fs::read_to_string(user.join(MARKER)).ok().and_then(|t| t.trim().parse::<u32>().ok()).is_some_and(|v| v >= os_library::VERSION)
}

/// Lets projects from other machines find their library files in this machine's library (`os_engine::sample::library_file`).
pub fn use_installed() {
    os_engine::sample::set_library(root());
}

/// Installs the library on a thread of its own when the user folder lacks this version, then calls `done` with how it
/// went. Returns whether it started.
pub fn install_in_background(done: impl FnOnce(Result<(), String>) + Send + 'static) -> bool {
    let Some(user) = os_paths::user_dir() else { return false };
    if installed(&user) {
        return false;
    }
    std::thread::Builder::new()
        .name("starter-library".into())
        .spawn(move || {
            // The interface and the audio keep most of the machine.
            let threads = std::thread::available_parallelism().map_or(1, |n| (n.get() / 2).clamp(1, 4));
            done(install(&user, threads));
        })
        .is_ok()
}

/// Writes the whole library into user folder `user` with `threads` threads. A file is complete or not there, and one the
/// user may have changed (a demo project, a template) is never written over.
pub fn install(user: &Path, threads: usize) -> Result<(), String> {
    let root = user.join(FOLDER);
    let mut jobs: Vec<Box<dyn Fn() -> Result<(), String> + Sync + Send>> = Vec::new();
    // The big ones first, so that the threads end together.
    for i in os_library::INSTRUMENTS {
        let at = instrument_file(&root, i.name);
        jobs.push(Box::new(move || write(&at, &i.soundfont(), true)));
    }
    for l in os_library::LOOPS {
        let at = root.join(LOOPS).join(l.folder).join(format!("{}.wav", l.title()));
        jobs.push(Box::new(move || write(&at, &os_library::wav(&l.render(), os_library::Tags { beats: Some((l.beats(), l.bpm as f32)) }), true)));
    }
    for d in os_library::SHOTS {
        let at = shot_file(&root, d);
        jobs.push(Box::new(move || write(&at, &os_library::wav(&os_library::render(d), os_library::Tags { beats: None }), true)));
    }
    let next = AtomicUsize::new(0);
    let failed = AtomicBool::new(false);
    let mut first_error = Ok(());
    std::thread::scope(|s| {
        let workers: Vec<_> = (0..threads.max(1))
            .map(|_| {
                s.spawn(|| -> Result<(), String> {
                    while let Some(job) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
                        if failed.load(Ordering::Relaxed) {
                            break;
                        }
                        job().inspect_err(|_| failed.store(true, Ordering::Relaxed))?;
                    }
                    Ok(())
                })
            })
            .collect();
        for w in workers {
            let r = w.join().unwrap_or_else(|_| Err("the starter library's rendering stopped".into()));
            if first_error.is_ok() {
                first_error = r;
            }
        }
    });
    first_error?;
    for (path, channel) in channel_presets(&root) {
        write(&path, &channel_file(channel)?, true)?;
    }
    for song in songs::DEMOS {
        let at = root.join(DEMOS).join(format!("{}.lemon", song.name));
        write(&at, &project_file((song.make)(&root), &at)?, false)?;
    }
    for t in songs::TEMPLATES {
        let at = user.join(TEMPLATES).join(t.category).join(t.name).join(format!("{}.lemon", t.name));
        write(&at, &project_file((t.make)(&root), &at)?, false)?;
    }
    write(&root.join("Read me.txt"), read_me().as_bytes(), true)?;
    os_engine::sample::set_library(Some(root));
    write(&user.join(MARKER), format!("{}\n", os_library::VERSION).as_bytes(), true)
}

/// Writes a file whole: beside its place first, then into it.
fn write(at: &Path, bytes: &[u8], over: bool) -> Result<(), String> {
    if !over && at.exists() {
        return Ok(());
    }
    let error = |e: std::io::Error| format!("{}: {e}", at.display());
    std::fs::create_dir_all(at.parent().unwrap_or(Path::new("."))).map_err(error)?;
    let mut part = at.as_os_str().to_owned();
    part.push(format!(".{}.part", std::process::id()));
    std::fs::write(&part, bytes).and_then(|()| std::fs::rename(&part, at)).map_err(|e| {
        let _ = std::fs::remove_file(&part);
        error(e)
    })
}

fn shot_file(root: &Path, d: &os_library::Shot) -> PathBuf {
    root.join(DRUMS).join(d.folder).join(format!("{}.wav", d.name))
}

/// The file of the library's drum sound `name`.
pub fn shot_path(root: &Path, name: &str) -> PathBuf {
    let d = os_library::shot(name).unwrap_or_else(|| panic!("the starter library has no sound {name}"));
    shot_file(root, d)
}

fn instrument_file(root: &Path, name: &str) -> PathBuf {
    let i = os_library::instrument(name).unwrap_or_else(|| panic!("the starter library has no instrument {name}"));
    root.join(INSTRUMENTS).join(i.folder).join(format!("{name}.sf2"))
}

/// A plugin channel holding the project file's plugin `plugin` with state `state`.
fn plugin_channel(name: &str, plugin: &str, state: Vec<u8>) -> Channel {
    Channel { kind: ChannelKind::Plugin, plugin: Some(plugin.into()), plugin_state: Some(state), ..crate::projects::sampler_channel(0, name, 0) }
}

/// A channel playing the library's instrument `name`; `None` when this build has no SoundFont player, or its state cannot
/// hold the font's path (`crate::soundfont::general_midi_states`).
pub fn instrument_channel(root: &Path, name: &str) -> Option<Channel> {
    let file = instrument_file(root, name);
    #[cfg(feature = "stock-soundfont")]
    {
        let path = file.to_string_lossy();
        if path.chars().count() > 255 || path.chars().any(|c| c as u32 > 255) {
            return None;
        }
        let mut st = lemon_soundfont::state::State::default();
        st.set_path(&path);
        st.set_program(0, 0);
        Some(plugin_channel(name, crate::soundfont::FILE_NAME, st.to_bytes()))
    }
    #[cfg(not(feature = "stock-soundfont"))]
    {
        let _ = file;
        None
    }
}

/// A drum kit: sounds by key, as General MIDI places them (36 kick, 38 snare, 42 closed hat, 46 open hat ...).
struct Kit {
    name: &'static str,
    pads: [&'static str; 16],
}

/// The keys of [`Kit::pads`]: bank A of a new Lemon Drum Sampler, from the bottom left pad.
const KIT_KEYS: [i32; 16] = [36, 38, 42, 46, 39, 37, 44, 54, 45, 47, 50, 70, 49, 51, 56, 35];

const KITS_ALL: &[Kit] = &[
    Kit {
        name: "House Kit",
        pads: ["Kick House", "Snare House", "Hat House", "Open Hat House", "Clap House", "Rim Click", "Hat Pedal", "Tambourine", "Tom Low", "Tom Mid", "Tom High", "Shaker", "Crash Bright", "Ride", "Cowbell", "Kick Deep House"],
    },
    Kit {
        name: "Techno Kit",
        pads: ["Kick Techno", "Snare Techno", "Hat Techno", "Open Hat Techno", "Clap Dark", "Rim Shot", "Hat Tight", "Cabasa", "Tom Machine Low", "Tom Machine Mid", "Tom Machine High", "Shaker Short", "Crash Dark", "Ride Dark", "Clave", "Kick Warehouse"],
    },
    Kit {
        name: "Trap Kit",
        pads: ["Kick Trap", "Snare Trap", "Hat Trap", "Open Hat Trap", "Clap Trap", "Rim Click", "Hat Tick", "Finger Snap", "808 Clean", "808 Drive", "808 Short", "Shaker", "Crash Dark", "Ride Bell", "Cowbell", "Kick Boom"],
    },
    Kit {
        name: "Hip Hop Kit",
        pads: ["Kick Hip Hop", "Snare Break", "Hat Dusty", "Open Hat Soft", "Clap Classic", "Rim Shot", "Hat Pedal", "Tambourine", "Tom Floor", "Tom Low", "Tom Mid", "Shaker", "Crash Short", "Ride Dark", "Cowbell Low", "Kick Dusty"],
    },
    Kit {
        name: "Lo-Fi Kit",
        pads: ["Kick Felt", "Snare Lo-Fi", "Hat Soft", "Open Hat Soft", "Finger Snap Room", "Rim Click", "Hat Pedal", "Maraca", "Bongo Low", "Bongo High", "Conga High", "Shaker Long", "Crash Wash", "Ride Dark", "Wood Block Low", "Kick Dusty"],
    },
    Kit {
        name: "Studio Kit",
        pads: ["Kick Studio", "Snare Studio", "Hat Closed", "Open Hat", "Snare Room", "Rim Shot", "Hat Pedal", "Tambourine", "Tom Floor", "Tom Mid", "Tom High", "Maraca", "Crash Bright", "Ride", "Cowbell", "Kick Acoustic"],
    },
    Kit {
        name: "Drum Machine Kit",
        pads: ["Kick Round", "Snare Drum Machine", "Hat Noise", "Open Hat Short", "Clap Classic", "Rim Click", "Hat Tight", "Maraca", "Tom Machine Low", "Tom Machine Mid", "Tom Machine High", "Shaker Short", "Splash", "Ride Bell", "Cowbell", "Kick Snap"],
    },
    Kit {
        name: "World Percussion Kit",
        pads: ["Djembe Bass", "Djembe Tone", "Shaker Short", "Shaker Long", "Conga Slap", "Clave", "Cabasa", "Tambourine", "Conga Low", "Conga High", "Bongo High", "Maraca", "Finger Cymbal", "Triangle", "Agogo High", "Tom Taiko"],
    },
];

/// The sounds that cut each other off on a pad kit: the closed, pedal and open hats.
const HAT_KEYS: [i32; 3] = [42, 44, 46];

/// A channel playing drum kit `name`; `None` when this build has no Lemon Drum Sampler.
pub fn kit_channel(root: &Path, name: &str) -> Option<Channel> {
    let kit = KITS_ALL.iter().find(|k| k.name == name).unwrap_or_else(|| panic!("the starter library has no kit {name}"));
    #[cfg(feature = "stock-drum-sampler")]
    {
        use lemon_drum_sampler::state::{State, NEW_KEYS, PAD_CUT, PAD_CUT_BY, PAD_KEY};
        let mut st = State::default();
        for (pad, (sound, key)) in kit.pads.iter().zip(KIT_KEYS).enumerate() {
            st.set_sample(pad, &shot_path(root, sound).to_string_lossy());
            st.set_pad(pad, PAD_KEY, key);
            if HAT_KEYS.contains(&key) {
                st.set_pad(pad, PAD_CUT, 1);
                st.set_pad(pad, PAD_CUT_BY, 1);
            }
        }
        // The empty pads keep to keys of their own.
        for pad in KIT_KEYS.len()..NEW_KEYS.len() {
            st.set_pad(pad, PAD_KEY, 60 + pad as i32);
        }
        Some(plugin_channel(name, crate::drums::FILE_NAME, st.to_bytes()))
    }
    #[cfg(not(feature = "stock-drum-sampler"))]
    {
        let _ = (root, kit, HAT_KEYS, KIT_KEYS);
        None
    }
}

/// A channel of factory preset `preset` ("Kumquat/Pads/Halo"); `None` when this build lacks the instrument.
fn preset_channel(name: &str, preset: &str) -> Option<Channel> {
    let mut path = Path::new(crate::presets::FACTORY_ROOT).to_path_buf();
    path.extend(preset.split('/'));
    let bytes = crate::presets::read(&path.with_extension(crate::presets::EXT)).unwrap_or_else(|e| panic!("{e}"));
    let (_, state) = crate::presets::decode(&bytes)?;
    match preset.split('/').next()? {
        #[cfg(feature = "stock-citrus")]
        "Kumquat" => Some(plugin_channel(name, crate::citrus::FILE_NAME, citrus::fl_from_plugin_state(state)?)),
        #[cfg(feature = "stock-smith")]
        "Smith" => Some(plugin_channel(name, crate::smith::FILE_NAME, smith::fl_from_plugin_state(state)?)),
        _ => {
            let _ = (state, name);
            None
        }
    }
}

/// The channel presets of the library: its instruments and drum kits, ready to play.
fn channel_presets(root: &Path) -> Vec<(PathBuf, Channel)> {
    let ext = crate::edit::rack::CHANNEL_STATE_EXT;
    let instruments = os_library::INSTRUMENTS
        .iter()
        .filter_map(|i| Some((instrument_file(root, i.name).with_extension(ext), instrument_channel(root, i.name)?)));
    let kits = KITS_ALL.iter().filter_map(|k| Some((root.join(KITS).join(format!("{}.{ext}", k.name)), kit_channel(root, k.name)?)));
    instruments.chain(kits).collect()
}

/// A channel state file, as "Save channel state as..." writes one: a project of the one channel.
fn channel_file(channel: Channel) -> Result<Vec<u8>, String> {
    let one = Project { ppq: 96, channels: vec![channel], ..Project::default() };
    os_flp::project::create(&one).map_err(|e| e.to_string())?.to_bytes().map_err(|e| e.to_string())
}

fn project_file(project: Project, at: &Path) -> Result<Vec<u8>, String> {
    let mut file = os_flp::project::create(&project).map_err(|e| e.to_string())?;
    crate::project_io::lemon_or_flp(&mut file, at, Vec::new())?;
    file.to_bytes().map_err(|e| e.to_string())
}

fn read_me() -> String {
    let mut t = String::from(
        "Lemon Studio starter library\n\
         \n\
         Where the sounds come from: Lemon Studio made every file in this folder on this computer, from the code in\n\
         its source folder crates/os-library. Nothing was recorded and nothing was taken from another library.\n\
         \n\
         Licence: CC0 1.0 (public domain). Use the sounds, presets and demo projects in any music, free or sold, with no\n\
         credit needed. https://creativecommons.org/publicdomain/zero/1.0/\n\
         \n\
         To get the library back after deleting or changing it, delete starter-library.txt in the folder above this one\n\
         and start Lemon Studio again. Demo projects and templates that are still there are kept as you left them.\n",
    );
    let mut list = |title: &str, names: Vec<String>| {
        t.push_str(&format!("\n{title} ({})\n", names.len()));
        for n in names {
            t.push_str(&format!("  {n}\n"));
        }
    };
    list(DRUMS, os_library::SHOTS.iter().map(|d| format!("{}/{}", d.folder, d.name)).collect());
    list(LOOPS, os_library::LOOPS.iter().map(|l| format!("{}/{}", l.folder, l.title())).collect());
    list(INSTRUMENTS, os_library::INSTRUMENTS.iter().map(|i| format!("{}/{}", i.folder, i.name)).collect());
    list(KITS, KITS_ALL.iter().map(|k| k.name.to_string()).collect());
    list(DEMOS, songs::DEMOS.iter().map(|s| s.name.to_string()).collect());
    t
}

#[cfg(test)]
mod tests;
