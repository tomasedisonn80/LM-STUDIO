// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! What FL Studio does with FL Cloud and Gopher. Lemon Studio does the part that needs no server on this computer:
//! mastering, Loop Starter, searching sounds, backups and an assistant that reads set phrases. What needs somebody to
//! run a service fails here and says what it would take, so that it is not mistaken for done.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64};

use os_session::assistant::{self, Reply};
use os_session::loop_starter::genre::{GENRES, Part};
use os_session::mastering::{self, PLATFORMS, Settings};
use os_session::perform::Rng;
use os_session::sounds::{self, Query, Sound};

use super::{Check, Outcome, behaves, exists};

const AREA: &str = "Cloud and AI services";
const RATE: u32 = 24_000;

/// Six seconds of kicks, a bass and hats, interleaved.
fn mix() -> Vec<f32> {
    let mut noise = 1u32;
    (0..RATE as usize * 6)
        .flat_map(|i| {
            let t = i as f32 / RATE as f32;
            let sine = |hz: f32| (std::f32::consts::TAU * hz * t).sin();
            noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let hiss = (noise >> 16) as f32 / 32768.0 - 1.0;
            let x = 0.3 * sine(50.0) * (-(t % 0.5) * 8.0).exp() + 0.08 * sine(98.0) + 0.04 * sine(392.0) + 0.05 * hiss * (-((t + 0.25) % 0.5) * 40.0).exp();
            [x + 0.01 * sine(587.0), x - 0.01 * sine(587.0)]
        })
        .collect()
}

fn master(mix: &[f32], s: Settings) -> Result<mastering::Master, String> {
    mastering::master(mix, RATE, 120.0, &s, &|_| Ok(()))
}

/// The starter library's sounds of these names, listened to.
fn library(names: &[&str]) -> Result<Vec<Arc<Sound>>, String> {
    let dir = std::env::temp_dir().join(format!("parity-sounds-{}-{}", std::process::id(), names.join("").len()));
    let mut files = Vec::new();
    for name in names {
        let (folder, title, bytes) = if let Some(s) = os_library::SHOTS.iter().find(|s| s.name == *name) {
            (s.folder, s.name.to_string(), os_library::wav(&os_library::render(s), os_library::Tags { beats: None }))
        } else {
            let l = os_library::LOOPS.iter().find(|l| l.name == *name).ok_or(format!("no sound {name}"))?;
            (l.folder, l.title(), os_library::wav(&l.render(), os_library::Tags { beats: Some((l.beats(), l.bpm as f32)) }))
        };
        let at = dir.join(folder).join(format!("{title}.wav"));
        std::fs::create_dir_all(dir.join(folder)).and_then(|()| std::fs::write(&at, bytes)).map_err(|e| e.to_string())?;
        files.push(at);
    }
    let all = sounds::listen_all(&files, &AtomicU64::new(0), &AtomicBool::new(false));
    let _ = std::fs::remove_dir_all(&dir);
    Ok(all)
}

fn session() -> os_session::session::Session {
    let mut s = os_session::session::Session::new(
        os_session::projects::default_project(&os_session::settings_file::SettingsStore::memory()),
        os_session::transport::Transport::new(None),
        os_session::settings_file::SettingsStore::memory(),
    );
    os_session::control::settle_in(&mut s);
    s
}

/// Something only a running service gives.
fn service(id: &str, page: &str, expected: &str, needs: &'static str) -> Check {
    exists(id, AREA, page, expected, move |_| Ok(Outcome { pass: false, measured: format!("not there: needs {needs}") }))
}

pub fn checks() -> Vec<Check> {
    vec![
        behaves("cloud.master-loudness", AREA, "fformats_save_export.htm", "masters a song to the loudness of the chosen platform", |_| {
            let mix = mix();
            let mut worst = 0f64;
            for (_, target) in PLATFORMS {
                let m = master(&mix, Settings { target, ..Default::default() })?;
                worst = worst.max((mastering::loudness(&m.audio, RATE) - target).abs());
            }
            Ok(Outcome { pass: worst < 0.5, measured: format!("{} platforms, at most {worst:.2} LU off", PLATFORMS.len()) })
        }),
        behaves("cloud.master-references", AREA, "fformats_save_export.htm", "a reference genre sets the tone, and one is found from the song", |_| {
            let mix = mix();
            let first = master(&mix, Settings { reference: Some(1), ..Default::default() })?;
            let other = master(&mix, Settings { reference: Some(8), ..Default::default() })?;
            let apart = first.audio.iter().zip(&other.audio).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
            let found = master(&mix, Settings { reference: None, ..Default::default() })?.reference;
            Ok(Outcome { pass: apart > 0.01 && found > 0, measured: format!("two references differ by up to {apart:.2}, found {}", mastering::GENRES[found].name) })
        }),
        behaves("cloud.master-tuning", AREA, "fformats_save_export.htm", "bass, mid, brightness and warmth, two exciters, a multiband compressor and a widener change the master", |_| {
            let mix = mix();
            let plain = Settings { compressor: false, ..Default::default() };
            let base = master(&mix, plain)?.audio;
            let tuned = |i: usize| {
                let mut tune = [0; 4];
                tune[i] = 1;
                Settings { tune, ..plain }
            };
            let all = [
                tuned(0), tuned(1), tuned(2), tuned(3),
                Settings { high_exciter: true, ..plain }, Settings { low_exciter: true, ..plain }, Settings { compressor: true, ..plain }, Settings { widener: true, ..plain },
            ];
            let mut heard = 0;
            for s in all {
                heard += usize::from(master(&mix, s)?.audio.iter().zip(&base).any(|(a, b)| (a - b).abs() > 0.003));
            }
            Ok(Outcome { pass: heard == 8, measured: format!("{heard} of 8 change the sound") })
        }),
        exists("cloud.master-compare", AREA, "fformats_save_export.htm", "the master is compared with the original by ear, also blind", |_| {
            Ok(Outcome { pass: super::in_menu(os_app::master_ui::LABEL), measured: format!("File > {}", os_app::master_ui::LABEL) })
        }),
        behaves("cloud.loop-starter-genres", AREA, "channelrack.htm", "Loop Starter picks loops and one-shots for a genre", |_| {
            let all = library(&["House Classic", "Techno Drive", "Trap Bounce", "Bass House Offbeat", "Bass Trap 808", "Chords House Piano", "Tops House Shaker", "Tops Trap Rolls", "Kick House", "Kick Trap", "Snare House", "Hat House", "Open Hat House"])?;
            let picked = |genre: &str| {
                let g = GENRES.iter().find(|g| g.name == genre).expect("a genre");
                os_session::loop_starter::genre::pick(g, &all, &[], &mut Rng(9))
            };
            let drums = |genre: &str| picked(genre).iter().find(|p| p.1 == Part::Drums).map(|p| p.0.file_stem().unwrap_or_default().to_string_lossy().into_owned()).unwrap_or_default();
            let (house, trap) = (drums("House"), drums("Trap"));
            let shots = picked("House").iter().filter(|p| matches!(p.1, Part::Kick | Part::Snare | Part::Hat | Part::Open)).count();
            Ok(Outcome { pass: house.starts_with("House") && trap.starts_with("Trap") && shots == 4, measured: format!("{} genres; House: {house} and {shots} one-shots; Trap: {trap}", GENRES.len()) })
        }),
        behaves("cloud.loop-starter-steps", AREA, "channelrack.htm", "generates step patterns that suit the genre, new ones each time", |_| {
            let mut rng = Rng(3);
            let house = &GENRES[0];
            let kicks: Vec<Vec<u8>> = (0..12).map(|_| house.steps(Part::Kick, &mut rng)).collect();
            let floor = kicks.iter().all(|k| (0..32).step_by(4).all(|s| k.contains(&s)));
            let mut kinds = kicks.clone();
            kinds.sort();
            kinds.dedup();
            Ok(Outcome { pass: floor && kinds.len() > 1, measured: format!("House kick on every beat: {floor}; {} different patterns in 12", kinds.len()) })
        }),
        behaves("cloud.sound-search", AREA, "browser.htm", "finds sounds by type, instrument, tempo, key and words with OR and NOT", |_| {
            let all = library(&["House Classic", "Drum and Bass Roller", "Bass House Offbeat", "Kick House", "Kick Punch", "Snare House"])?;
            let count = |q: Query| sounds::find(&q, &all).len();
            let got = [
                count(Query { is_loop: Some(true), ..Default::default() }),
                count(Query { bpm: Some((120.0, 128.0)), ..Default::default() }),
                count(Query { root: Some(9), minor: Some(true), ..Default::default() }),
                count(Query { instrument: Some(sounds::Instrument::Kick), ..Default::default() }),
                count(Query { words: "kick OR snare -punch".into(), ..Default::default() }),
            ];
            Ok(Outcome { pass: got == [3, 2, 1, 2, 2], measured: format!("found {got:?}, wanted [3, 2, 1, 2, 2]") })
        }),
        behaves("cloud.find-similar", AREA, "browser.htm", "finds the sounds most like one in tone and rhythm", |_| {
            let all = library(&["Kick House", "Kick Punch", "Hat Closed", "Hat House", "Snare House", "House Classic", "House Deep", "Drum and Bass Roller"])?;
            let near = |name: &str| all.iter().find(|s| s.name == name).and_then(|s| sounds::similar(s, &all, 1).first().map(|s| s.name.clone())).unwrap_or_default();
            let got = [near("Kick House"), near("Hat Closed"), near("House Classic 124")];
            Ok(Outcome { pass: got == ["Kick Punch", "Hat House", "House Deep 120"], measured: got.join(", ") })
        }),
        exists("cloud.sound-license", AREA, "browser.htm", "writes a licence document for the sounds a project uses", |_| {
            Ok(Outcome { pass: super::in_menu(os_app::license_sheet::LABEL), measured: format!("File > {}: a PDF of the project's sounds", os_app::license_sheet::LABEL) })
        }),
        behaves("cloud.assistant-commands", AREA, "gopher/gopher_control.htm", "the assistant changes tempo, channels, steps, mixer and playlist when asked in plain words", |_| {
            // A channel beside the first, for solo to have something to silence.
            let mut s = session();
            for r in assistant::read(&s, "add a channel called Other", 0, 1, &mut Rng(1)) {
                let Reply::Change(name, commands) = r else { return Err("adding a channel was not understood".into()) };
                os_session::control::apply_in(&mut s, &os_session::control::By::User, Some(&name), commands)?;
            }
            let asked = [
                "set the tempo to 128", "add a channel called Perc", "rename channel 1 to Boom", "mute channel 1", "solo channel 1", "turn channel 1 volume to 50%", "pan channel 1 30% left", "color channel 1 red",
                "put channel 1 on every beat", "rename track 2 to Drums", "mute track 2", "reset track 2", "route track 3 to track 2", "name playlist track 1 to Intro", "color playlist track 1 blue", "name the playlist tracks after the channels",
            ];
            let not: Vec<&str> = asked.into_iter().filter(|t| !matches!(assistant::read(&s, t, 0, 1, &mut Rng(1))[..], [Reply::Change(..)])).collect();
            Ok(Outcome { pass: not.is_empty(), measured: format!("{} of {} requests understood{}", asked.len() - not.len(), asked.len(), if not.is_empty() { String::new() } else { format!(", not: {}", not.join("; ")) }) })
        }),
        behaves("cloud.assistant-approval", AREA, "gopher/gopher_control.htm", "nothing changes before the user approves", |_| {
            let mut s = session();
            let before = s.tempo();
            let Some(Reply::Change(name, commands)) = assistant::read(&s, "set the tempo to 97", 0, 1, &mut Rng(1)).pop() else { return Err("the request was not understood".into()) };
            let (n, _) = os_session::control::propose_in(&mut s, &os_session::control::By::Client("Assistant".into()), &name, commands, 0)?;
            let waiting = s.tempo();
            os_session::control::accept_in(&mut s, n)?;
            Ok(Outcome { pass: waiting == before && s.tempo() == 97.0, measured: format!("{before} BPM, {waiting} while it waits, {} once approved", s.tempo()) })
        }),
        exists("cloud.backups", AREA, "menu_file.htm", "saves and backs up a project with its samples, on request and at every save", |_| {
            Ok(Outcome { pass: super::in_menu(os_app::backup_zip::LABEL), measured: format!("File > {}: to a folder, which may be one that a cloud drive keeps in step", os_app::backup_zip::LABEL) })
        }),
        service("cloud.online-storage", "menu_file.htm", "keeps the backups online, to open on another computer", "hosted storage with user accounts"),
        service("cloud.sound-catalogue", "browser.htm", "streams and downloads sounds from an online catalogue", "a hosted, licensed sound catalogue"),
        service("cloud.assistant-model", "gopher/gopher_control.htm", "the assistant is a language model that also answers free questions and writes scripts", "a paid AI provider; the user's own AI app can connect instead (docs/assistant.md)"),
        Check { source: "https://www.image-line.com/fl-studio/release/2026".into(), ..service("cloud.distribution", "", "releases songs to streaming services", "a contract with a music distributor") },
    ]
}
