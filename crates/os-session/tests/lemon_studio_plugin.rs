// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Studio as a plugin, whole: this test is the other program. It loads the built plugin, which starts the built
//! Lemon Studio, gives it a project as its song keeps one, plays it, and takes the project back.
//! `LEMONSTUDIO_PROGRAM=<a built lemonstudio> OS_STUDIO_PLUGIN=<the built lemon-studio .clap, .vst3 or .component>`, and a screen
//! (Xvfb will do); without them it does nothing.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use os_engine::TransportInfo;
use os_host::{Format, SharedPlugin};
use os_model::{Arrangement, Clip, ClipSource, MixerTrack, Note, Pattern, Project};
use os_session::projects::sampler_channel;

const RATE: u32 = 48000;
const BLOCK: usize = 256;

/// A short burst, loud from its first sample.
fn burst(path: &Path) {
    let data: Vec<u8> = (0..2000).flat_map(|i| ((24000.0 * (1.0 - i as f32 / 2000.0) * if i / 40 % 2 == 0 { 1.0 } else { -1.0 }) as i16).to_le_bytes()).collect();
    let mut w = b"RIFF".to_vec();
    w.extend((36 + data.len() as u32).to_le_bytes());
    w.extend(b"WAVEfmt ");
    w.extend(16u32.to_le_bytes());
    w.extend([1, 0, 1, 0]);
    w.extend(RATE.to_le_bytes());
    w.extend((2 * RATE).to_le_bytes());
    w.extend([2, 0, 16, 0]);
    w.extend(b"data");
    w.extend((data.len() as u32).to_le_bytes());
    w.extend(data);
    std::fs::write(path, w).unwrap();
}

/// The burst on every beat through the master, and on beat 3 of each bar through insert 2, whose output is the third.
/// The song goes by quarter notes at 90 BPM.
fn project(dir: &Path) -> Vec<u8> {
    let wav = dir.join("burst.wav");
    burst(&wav);
    let mut channels = vec![sampler_channel(0, "Beat", 1), sampler_channel(1, "Third", 2)];
    for c in &mut channels {
        c.sample_path = Some(wav.to_string_lossy().into_owned());
    }
    let mut notes: Vec<Note> = (0..32).map(|i| Note::step(0, i * 96)).collect();
    notes.extend((0..8).map(|i| Note::step(1, i * 384 + 192)));
    let mut mixer: Vec<MixerTrack> = (0..4).map(MixerTrack::new).collect();
    mixer[2].routes.clear();
    mixer[2].audio_out = 2;
    let project = Project {
        ppq: 96,
        tempo: Some(90.0),
        current_pattern: Some(1),
        song_mode: Some(true),
        channels,
        patterns: vec![Pattern { number: 1, notes, length: Some(32 * 96), ..Pattern::default() }],
        mixer,
        arrangements: vec![Arrangement { clips: vec![Clip::new(0, 32 * 96, 0, ClipSource::Pattern(1))], ..Arrangement::default() }],
        ..Project::default()
    };
    let mut ses = os_session::session::Session::new(project, os_session::transport::Transport::new(None), os_session::settings_file::SettingsStore::memory());
    let file = dir.join("song.lemon");
    os_session::project_io::copy(&mut ses, &file).unwrap();
    std::fs::read(file).unwrap()
}

struct Played {
    main: Vec<f32>,
    others: Vec<Vec<f32>>,
}

/// `seconds` from quarter note `beats` on, at 120 BPM.
fn play(p: &SharedPlugin, playing: bool, beats: f64, seconds: f64, notes: &[(usize, u8)]) -> Played {
    let mut p = p.lock().unwrap();
    p.idle();
    let ports = p.extra_outputs();
    let mut out = Played { main: Vec::new(), others: vec![Vec::new(); ports] };
    for b in 0..(seconds * f64::from(RATE)) as usize / BLOCK {
        let at = beats + (b * BLOCK) as f64 * 2.0 / f64::from(RATE);
        let bar = (at / 4.0).floor();
        p.transport(&TransportInfo { playing, tempo: 120.0, frame: (at * f64::from(RATE) / 2.0) as u64, beats: at, bar_start: bar * 4.0, bar: bar as i32, numerator: 4, denominator: 4, looping: None });
        for (_, key) in notes.iter().filter(|n| n.0 == b) {
            p.note_on(0, *key, 0.8);
        }
        let (mut l, mut r, mut extra) = ([0.0; BLOCK], [0.0; BLOCK], vec![0.0; ports * 2 * BLOCK]);
        os_engine::Instrument::process_extra(&mut *p, RATE, &mut l, &mut r, &mut extra);
        out.main.extend(l);
        for (o, e) in out.others.iter_mut().zip(extra.chunks(2 * BLOCK)) {
            o.extend(&e[..BLOCK]);
        }
    }
    out
}

/// Where sound starts after quiet, in frames.
fn onsets(x: &[f32]) -> Vec<usize> {
    let mut quiet = 5000;
    let mut found = Vec::new();
    for (i, v) in x.iter().enumerate() {
        if v.abs() > 0.02 {
            if quiet >= 5000 {
                found.push(i);
            }
            quiet = 0;
        } else {
            quiet += 1;
        }
    }
    found
}

#[track_caller]
fn near(got: &[usize], want: &[usize]) {
    assert!(got.len() == want.len() && got.iter().zip(want).all(|(g, w)| g.abs_diff(*w) < 120), "heard {got:?}, wanted {want:?}");
}

fn children() -> usize {
    if cfg!(windows) {
        return 0;
    }
    let out = std::process::Command::new("pgrep").arg("-P").arg(std::process::id().to_string()).output().unwrap();
    // `pgrep` itself is one.
    String::from_utf8_lossy(&out.stdout).split_whitespace().filter(|p| Path::new(&format!("/proc/{p}")).exists()).count()
}

#[test]
fn another_program_plays_lemon_studio() {
    let (Some(_), Some(path)) = (std::env::var_os("LEMONSTUDIO_PROGRAM"), std::env::var_os("OS_STUDIO_PLUGIN").map(PathBuf::from)) else { return };
    let format = match path.extension().and_then(|e| e.to_str()) {
        Some("vst3") => Format::Vst3,
        Some("component") => Format::Au,
        _ => Format::Clap,
    };
    let dir = std::env::temp_dir().join(format!("lemon-studio-plugin-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let library = os_session::plugins::load_file(&path, format).unwrap();
    let id = |name: &str| library.plugins().iter().find(|d| d.name == name).unwrap_or_else(|| panic!("no {name}")).id.clone();
    let saved = os_session::as_plugin::Saved { path: String::new(), project: project(&dir) };

    for (name, ports) in [("Lemon Studio", 0), ("Lemon Studio Multi", 15)] {
        let plugin = library.clone().create(&id(name)).unwrap();
        plugin.lock().unwrap().set_offline(true);
        assert!(plugin.lock().unwrap().activate(RATE));
        assert_eq!(plugin.lock().unwrap().extra_outputs(), ports);
        // A new one gives its song a project; this one is given ours, in the same form.
        let state = plugin.lock().unwrap().save_state().expect("a state");
        let state = with_project(state, &saved, &id(name));
        let started = Instant::now();
        assert!(plugin.lock().unwrap().load_state(&state));
        println!("{name}: loaded in {:?}", started.elapsed());

        // From its start and from the middle, at this program's tempo, not the project's 90.
        let a = play(&plugin, true, 0.0, 2.2, &[]);
        near(&onsets(&a.main), &[0, 24000, 48000, 72000, 96000]);
        if ports > 0 {
            near(&onsets(&a.others[1]), &[48000]);
            assert!(a.others.iter().enumerate().all(|(i, o)| i == 1 || onsets(o).is_empty()), "only the third output plays");
        }
        assert!(onsets(&play(&plugin, false, 4.4, 1.0, &[]).main).is_empty(), "it stops with this program");
        near(&onsets(&play(&plugin, true, 5.5, 1.0, &[]).main), &[12000, 36000]);
        play(&plugin, false, 0.0, 0.5, &[]);
        // A key here plays the first channel, on the first MIDI channel.
        plugin.lock().unwrap().set_offline(false);
        let mut heard = 0;
        let end = Instant::now() + Duration::from_secs(10);
        while heard == 0 && Instant::now() < end {
            heard = onsets(&play(&plugin, false, 0.0, 0.3, &[(1, 60)]).main).len();
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(heard > 0, "a key is heard");

        // Its song keeps the project: another instance plays it.
        let state = plugin.lock().unwrap().save_state().unwrap();
        let other = library.clone().create(&id(name)).unwrap();
        assert!(other.lock().unwrap().load_state(&state));
        other.lock().unwrap().set_offline(true);
        assert!(other.lock().unwrap().activate(RATE));
        near(&onsets(&play(&other, true, 0.0, 1.2, &[]).main), &[0, 24000, 48000]);
        // Both at once, each its own.
        near(&onsets(&play(&plugin, true, 0.5, 0.6, &[]).main), &[12000]);
        drop((plugin, other));
        os_session::plugins::sweep_retired();
        let end = Instant::now() + Duration::from_secs(15);
        while children() > 0 && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(100));
        }
        assert_eq!(children(), 0, "each Lemon Studio ends with its plugin");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// The plugin's state (JSON, with whatever its format puts around it) with `saved` as its project.
fn with_project(state: Vec<u8>, saved: &os_session::as_plugin::Saved, id: &str) -> Vec<u8> {
    use base64::Engine;
    let start = state.iter().position(|&b| b == b'{').unwrap();
    // A VST3 state goes on after it with the controller's part.
    let mut json: serde_json::Value = serde_json::Deserializer::from_slice(&state[start..]).into_iter().next().unwrap().unwrap();
    json["fields"]["project"] = format!("\"{}\"", base64::prelude::BASE64_STANDARD.encode(saved.to_bytes())).into();
    let json = serde_json::to_vec(&json).unwrap();
    // Only the CLAP state has its length in front.
    let clap = start == 8 && state[..8] == (state.len() as u64 - 8).to_le_bytes();
    let framed = [&(json.len() as u64).to_le_bytes()[..], &json].concat();
    if state.starts_with(b"bplist") {
        // An Audio Unit's: a property list with the unit's codes (its id here) and the CLAP state as data.
        let code = |i: usize| i32::from_str_radix(&id[i..i + 8], 16).unwrap();
        let data = base64::prelude::BASE64_STANDARD.encode(framed);
        let codes = format!("<key>type</key><integer>{}</integer><key>subtype</key><integer>{}</integer><key>manufacturer</key><integer>{}</integer>", code(0), code(8), code(16));
        return format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><plist version=\"1.0\"><dict><key>version</key><integer>0</integer>{codes}<key>data</key><data>{data}</data></dict></plist>").into_bytes();
    }
    if clap { framed } else { json }
}
