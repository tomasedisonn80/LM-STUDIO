// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! What is there at all: plugins, script functions, formats, slots.

use std::path::Path;
use std::process::{Command, Stdio};

use os_app::{export, project_plugins};
use os_model::{Channel, ChannelKind, MixerTrack, SlotPlugin};

use super::{Check, Kind, Outcome, exists};
use crate::lab::{channel, project_file, song};

const PLUGINS: &str = include_str!("../../data/plugins.txt");
const MIDI_API: &str = include_str!("../../data/midi_api.txt");
/// The host's plugin formats are an enum: its names are read from the source.
const HOST: &str = include_str!("../../../../crates/os-host/src/lib.rs");

fn lines(data: &'static str) -> impl Iterator<Item = &'static str> {
    data.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#'))
}

/// Whether a project's plugin stored as `name` is played by one of Lemon Studio's own.
fn has_counterpart(name: &str) -> bool {
    // The sampler is a channel of its own kind; the other two open as Lemon Studio's own containers and surfaces
    // where their contents allow it.
    name == "*sampler"
        || name == os_flp::patcher::PATCHER
        || name == "Control Surface"
        || project_plugins::has_recreation(name)
}

pub fn checks() -> Vec<Check> {
    let mut checks: Vec<Check> = lines(PLUGINS).map(plugin).collect();
    checks.push(exists(
        "midi.functions",
        "MIDI controllers",
        "midi_scripting.htm",
        "every documented script function exists (376)",
        |_| {
            let wanted: Vec<&str> = lines(MIDI_API).collect();
            let found = script_functions(&wanted)?;
            Ok(Outcome { pass: found == wanted.len(), measured: format!("{found} of {}", wanted.len()) })
        },
    ));
    checks.push(exists("mixer.slots", "Mixer", "mixer.htm", "25 effect slots per mixer track", |_| {
        let slots = MixerTrack::new(1).slots.len();
        Ok(Outcome { pass: slots >= 25, measured: format!("{slots} slots") })
    }));
    checks.push(exists("mixer.inserts", "Mixer", "mixer.htm", "500 insert tracks", |_| {
        let inserts = os_model::MAX_MIXER_INSERTS;
        Ok(Outcome { pass: inserts >= 500, measured: format!("{inserts} inserts") })
    }));
    for format in ["wav", "mp3", "ogg", "flac", "m4a"] {
        checks.push(exists(
            &format!("export.{format}"),
            "Recording and export",
            "fformats_save_export.htm",
            &format!("exports .{format}"),
            move |_| {
                Ok(Outcome { pass: export::EXTENSIONS.contains(&format), measured: format!("exports {}", export::EXTENSIONS.join(", ")) })
            },
        ));
    }
    for (format, variant) in [("VST2", "Vst2"), ("VST3", "Vst3"), ("CLAP", "Clap"), ("Audio Units", "Au")] {
        checks.push(exists(
            &format!("hosting.{}", variant.to_lowercase()),
            "Plugin hosting",
            "plugins/wrapper.htm",
            &format!("hosts {format} plugins"),
            move |_| {
                let formats: Vec<&str> = HOST
                    .split_once("pub enum Format {")
                    .and_then(|(_, rest)| rest.split_once('}'))
                    .ok_or("os-host has no `enum Format` any more: update this check")?
                    .0
                    .lines()
                    .map(|l| l.trim().trim_end_matches(','))
                    .filter(|l| !l.is_empty() && !l.starts_with("//"))
                    .collect();
                let pass = formats.iter().any(|f| f.eq_ignore_ascii_case(variant) || (variant == "Au" && f.eq_ignore_ascii_case("AudioUnit")));
                Ok(Outcome { pass, measured: format!("hosts {}", formats.join(", ")) })
            },
        ));
    }
    checks.push(exists(
        "sounds.samples",
        "Sounds and presets",
        "browser.htm",
        "comes with samples to browse",
        |_| {
            // The samples are made by code on the first launch: that is done here into a folder of its own.
            let user = std::env::temp_dir().join(format!("parity-library-{}", std::process::id()));
            let made = os_app::library::install(&user, 4);
            let samples = audio_files(&user, 0);
            let _ = std::fs::remove_dir_all(&user);
            made?;
            Ok(Outcome { pass: samples > 0, measured: format!("{samples} audio files installed on the first launch") })
        },
    ));
    checks.push(super::behaves(
        "flp.unknown-plugins",
        "FLP compatibility",
        "fformats_project.htm",
        "a project keeps the settings of plugins that are not installed",
        |_| {
            let state = vec![7u8, 0, 1, 254, 3];
            let instrument = Channel {
                plugin: Some("Some Instrument".into()),
                plugin_state: Some(state.clone()),
                ..channel(0, ChannelKind::Plugin, None)
            };
            let mut project = song(vec![instrument], vec![], 4);
            project.mixer[1].slots[0] = Some(SlotPlugin { id: os_model::Id::NONE, name: "Some Effect".into(), state: state.clone() });
            let read = reopened(&project)?;
            let slot = read.mixer.get(1).and_then(|m| m.slots[0].as_ref());
            let pass = read.channels[0].plugin_state.as_ref() == Some(&state)
                && slot.is_some_and(|s| s.name == "Some Effect" && s.state == state);
            Ok(Outcome { pass, measured: if pass { "kept byte for byte" } else { "changed or lost" }.into() })
        },
    ));
    checks.push(exists("flp.slot-25", "FLP compatibility", "mixer.htm", "an effect in slot 25 survives saving and opening", |_| {
        let mut project = song(vec![channel(0, ChannelKind::Sampler, None)], vec![], 4);
        let Some(slot) = project.mixer[1].slots.get_mut(24) else {
            return Ok(Outcome { pass: false, measured: "no slot 25".into() });
        };
        *slot = Some(SlotPlugin { id: os_model::Id::NONE, name: "Fruity Balance".into(), state: vec![0; 8] });
        let read = reopened(&project)?;
        let pass = read.mixer.get(1).and_then(|m| m.slots.get(24)).is_some_and(|s| s.as_ref().is_some_and(|s| s.name == "Fruity Balance"));
        Ok(Outcome { pass, measured: if pass { "kept" } else { "lost" }.into() })
    }));
    checks
}

/// A project written to a file's bytes and read back.
fn reopened(project: &os_model::Project) -> Result<os_model::Project, String> {
    let file = os_flp::FlpFile::parse(&project_file(project)?).map_err(|e| e.to_string())?;
    os_flp::project::load(&file).map_err(|e| e.to_string())
}

/// A line of `plugins.txt`: kind | name | stored names.
fn plugin(line: &'static str) -> Check {
    let mut parts = line.split('|').map(str::trim);
    let (kind, name, files) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let (area, prefix) = match kind {
        "instrument" => ("Instruments", "instrument"),
        "effect" if matches!(name, "Patcher" | "Control Surface") => ("Patcher and Control Surface", "effect"),
        "effect" => ("Effects", "effect"),
        "audio tool" => ("Audio editing", "tool"),
        _ => ("Effects", "visual"),
    };
    let slug: String = name.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
    Check {
        id: format!("{prefix}.{}", slug.trim_matches('-')),
        area,
        kind: Kind::Exists,
        expected: format!("{name} plays in an opened project"),
        source: "https://www.image-line.com/fl-studio/compare-editions".into(),
        measure: Box::new(move |_| {
            let pass = files.split(';').any(has_counterpart);
            Ok(Outcome { pass, measured: if pass { "has a Lemon counterpart" } else { "no counterpart" }.into() })
        }),
    }
}

/// How many of the documented functions a controller script can reach, asked by a script run through the app's own
/// adapter.
// The adapter's payload is `midi_script.rs`'s.
fn script_functions(names: &[&str]) -> Result<usize, String> {
    use std::io::Write;
    let list: Vec<String> = names.iter().map(|n| format!("\\\"{n}\\\"")).collect();
    let source = format!(
        "import importlib\\nfound = 0\\nfor name in [{}]:\\n    module, function = name.split('.')\\n    try:\\n        found += \
         callable(getattr(importlib.import_module(module), function, None))\\n    except ImportError:\\n        pass\\nprint('FOUND', \
         found)\\ndef OnMidiMsg(event):\\n    pass\\n",
        list.join(", ")
    );
    let payload = format!(
        r#"{{"source": "{source}", "filename": "parity.py", "has_output": false, "playing": false, "input_name": "", "initial": true,
        "events": [], "state": null, "refresh": 0, "mixer": {{"tracks": {{}}, "selected": 0}},
        "transport": {{"song": true, "pattern": {{"position": 0, "length": 0}}, "arrangement": {{"position": 0, "length": 0}}}}}}"#
    );
    let adapter = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/os-app/src");
    let console = std::fs::read_to_string(adapter.join("script_console.py")).map_err(|e| format!("script_console.py: {e}"))?;
    let script = std::fs::read_to_string(adapter.join("midi_script.py")).map_err(|e| format!("midi_script.py: {e}"))?;
    let mut child = Command::new(if cfg!(windows) { "python" } else { "python3" })
        .args(["-I", "-c", &format!("{console}\n{script}")])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Python did not start: {e}"))?;
    child.stdin.take().ok_or("no input to Python")?.write_all(payload.as_bytes()).map_err(|e| e.to_string())?;
    let reply = child.wait_with_output().map_err(|e| e.to_string())?;
    let reply = String::from_utf8_lossy(&reply.stdout).into_owned();
    let count = reply.split_once("FOUND ").map(|(_, n)| n.chars().take_while(char::is_ascii_digit).collect::<String>());
    count.and_then(|n| n.parse().ok()).ok_or_else(|| format!("the script did not run: {reply}"))
}

/// The audio files of the repository that are not build output, tests or third-party sources.
fn audio_files(dir: &Path, depth: usize) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    entries
        .flatten()
        .map(|e| {
            let (path, name) = (e.path(), e.file_name().to_string_lossy().to_lowercase());
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                let skipped = name.starts_with('.') || name.starts_with("target") || ["vendor", "tests", "docs"].contains(&name.as_str());
                if skipped || depth > 8 { 0 } else { audio_files(&path, depth + 1) }
            } else {
                usize::from(path.extension().is_some_and(|x| ["wav", "flac", "ogg", "mp3"].iter().any(|a| x.eq_ignore_ascii_case(a))))
            }
        })
        .sum()
}
