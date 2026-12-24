// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! A click on a MIDI file in the browser plays it: its notes on a small sound of the browser's own, not on the rack's
//! channels, into the browser's preview track. The file is rendered first, then played as a sample preview is, cut off
//! with it unless Full sample preview is on.

use std::f32::consts::TAU;
use std::path::Path;

use os_smf::{Kind as Ev, Smf};

const RATE: u32 = 44_100;
/// The longest a full preview is, seconds.
const LONGEST: f64 = 600.0;
const TABLE: usize = 1024;

pub fn is_midi(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.ends_with(".mid") || n.ends_with(".midi")
}

/// A note to play: start and length in seconds, key, velocity 0..=1, whether it is on the drum channel.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Hit {
    at: f64,
    len: f64,
    key: u8,
    vel: f32,
    drum: bool,
}

/// The file's notes in seconds by its own tempo, from the first one on.
fn hits(f: &Smf) -> Vec<Hit> {
    let mut tempos: Vec<(u32, f64)> = f.tracks.iter().flat_map(|t| &t.events).filter_map(|e| if let Ev::Tempo(us) = e.kind { Some((e.tick, os_smf::bpm_of_tempo(us))) } else { None }).collect();
    tempos.sort_by_key(|t| t.0);
    let ppq = f64::from(f.ppq.max(1));
    // Seconds at each tempo change.
    let mut map = vec![(0u32, 0.0f64, 120.0f64)];
    for (tick, bpm) in tempos {
        let &(t0, s0, b0) = map.last().expect("one entry at least");
        map.push((tick, s0 + f64::from(tick - t0) / ppq * 60.0 / b0, bpm.max(1.0)));
    }
    let secs = |tick: u32| {
        let (t0, s0, bpm) = map[map.partition_point(|m| m.0 <= tick).max(1) - 1];
        s0 + f64::from(tick - t0) / ppq * 60.0 / bpm
    };
    let mut out = Vec::new();
    for t in &f.tracks {
        let mut open: Vec<(u8, u8, u32, u8)> = Vec::new();
        for e in &t.events {
            let (channel, key) = match e.kind {
                Ev::NoteOn { channel, key, velocity } if velocity > 0 => {
                    open.push((channel, key, e.tick, velocity));
                    continue;
                }
                Ev::NoteOn { channel, key, .. } | Ev::NoteOff { channel, key, .. } => (channel, key),
                _ => continue,
            };
            if let Some(i) = open.iter().rposition(|o| (o.0, o.1) == (channel, key)) {
                let (_, _, start, vel) = open.remove(i);
                let at = secs(start);
                out.push(Hit { at, len: (secs(e.tick) - at).max(0.02), key, vel: f32::from(vel) / 127.0, drum: channel & 15 == 9 });
            }
        }
    }
    let first = out.iter().map(|h| h.at).fold(f64::INFINITY, f64::min);
    out.iter_mut().for_each(|h| h.at -= first);
    out.sort_by(|a, b| a.at.total_cmp(&b.at));
    out
}

/// One cycle of the tone: a few harmonics, softer the higher they are.
fn cycle() -> Vec<f32> {
    let harmonics = [1.0, 0.45, 0.28, 0.12, 0.08, 0.04];
    (0..=TABLE).map(|i| harmonics.iter().zip(1..).map(|(a, h)| a * (TAU * h as f32 * i as f32 / TABLE as f32).sin()).sum::<f32>() / 1.6).collect()
}

/// The file rendered at `RATE`, at most `limit` seconds; `None` when it has no notes.
fn render(f: &Smf, limit: f64) -> Option<Vec<f32>> {
    let hits = hits(f);
    let end = hits.iter().map(|h| h.at + h.len + 0.6).fold(0.0, f64::max).min(limit);
    if hits.is_empty() {
        return None;
    }
    let rate = RATE as f32;
    let mut out = vec![0f32; (end * f64::from(RATE)).ceil() as usize];
    let table = cycle();
    let mut seed = 0x9e37_79b9u32;
    for h in hits.iter().take_while(|h| h.at < end) {
        let from = (h.at * f64::from(RATE)) as usize;
        let hold = (h.len * f64::from(RATE)) as usize;
        let level = h.vel * h.vel * 0.3;
        // Drums ring out by their kind; other notes fade while held and are let go of quickly.
        let (body, decay) = match (h.drum, h.key) {
            (false, _) => (hold + RATE as usize / 5, 1.2),
            (true, 35 | 36 | 41 | 43 | 45 | 47 | 48 | 50) => (RATE as usize / 3, 0.09),
            (true, 42 | 44) => (RATE as usize / 12, 0.02),
            (true, 46 | 49 | 51..=53 | 55 | 57 | 59) => (RATE as usize / 2, 0.15),
            (true, _) => (RATE as usize / 5, 0.05),
        };
        let fade = (-1.0 / (decay * rate)).exp();
        let release = (-1.0 / (0.04 * rate)).exp();
        let step = 440.0 * 2f32.powf((f32::from(h.key) - 69.0) / 12.0) / rate * TABLE as f32;
        let (mut env, mut phase, mut low) = (level, 0f32, 0f32);
        for (i, o) in out.iter_mut().skip(from).take(body).enumerate() {
            let attack = (i as f32 / 90.0).min(1.0);
            let v = if !h.drum {
                phase = (phase + step) % TABLE as f32;
                let (k, x) = (phase as usize, phase.fract());
                table[k] + (table[k + 1] - table[k]) * x
            } else if matches!(h.key, 35 | 36 | 41 | 43 | 45 | 47 | 48 | 50) {
                // A tone that falls: low for the kicks, higher for the toms.
                let base = if h.key <= 36 { 48.0 } else { 60.0 + f32::from(h.key) * 1.6 };
                phase = (phase + base * (1.0 + 2.5 * (-(i as f32) / (0.02 * rate)).exp()) / rate) % 1.0;
                (phase * TAU).sin() * 2.2
            } else {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                let noise = seed as f32 / u32::MAX as f32 * 2.0 - 1.0;
                low += (noise - low) * 0.35;
                if matches!(h.key, 37..=40) { low * 1.6 } else { noise - low }
            };
            *o += v * env * attack;
            env *= if !h.drum && i > hold { release } else { fade };
        }
    }
    // Many notes at once: kept from clipping.
    out.iter_mut().for_each(|v| *v = v.tanh());
    Some(out)
}

/// The preview of the MIDI file at `path`; `limit` seconds of it at most (`None`: whole).
pub fn sample(path: &Path, limit: Option<f64>) -> Result<os_engine::sample::Sample, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let f = os_smf::read(&bytes).map_err(|e| format!("{e:?}"))?;
    let audio = render(&f, limit.unwrap_or(LONGEST)).ok_or("the file has no notes")?;
    Ok(os_engine::sample::Sample::mono(RATE, audio))
}

#[cfg(test)]
mod tests {
    use super::*;
    use os_smf::{Event, Track};

    fn file(events: Vec<(u32, Ev)>) -> Smf {
        let events = events.into_iter().map(|(tick, kind)| Event { tick, kind }).collect();
        Smf { format: 0, ppq: 96, tracks: vec![Track { events }] }
    }

    #[test]
    fn notes_sound_at_the_files_tempo_from_the_first_one() {
        let on = |key| Ev::NoteOn { channel: 0, key, velocity: 100 };
        let off = |key| Ev::NoteOff { channel: 0, key, velocity: 0 };
        let f = file(vec![(0, Ev::Tempo(500_000)), (96, on(69)), (192, off(69)), (192, Ev::Tempo(1_000_000)), (288, on(81)), (384, off(81))]);
        let h = hits(&f);
        let near = |a: f64, b: f64| (a - b).abs() < 1e-9;
        assert!(near(h[0].at, 0.0) && near(h[0].len, 0.5), "{h:?}");
        assert!(near(h[1].at, 1.5) && near(h[1].len, 1.0), "a second a beat after the change: {h:?}");
        let audio = render(&f, 10.0).unwrap();
        let rms = |a: f64, b: f64| {
            let s = &audio[(a * 44100.0) as usize..(b * 44100.0) as usize];
            (s.iter().map(|v| v * v).sum::<f32>() / s.len() as f32).sqrt()
        };
        assert!(rms(0.1, 0.4) > 0.02 && rms(0.9, 1.4) < 1e-3 && rms(1.6, 2.0) > 0.02);
        // 440 Hz: 440 rising zero crossings a second.
        let part = &audio[4410..4410 + 13230];
        let ups = part.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        assert!((131..=133).contains(&ups), "{ups}");
        assert_eq!(render(&f, 1.0).unwrap().len(), 44_100, "cut off");
        assert!(render(&file(vec![]), 5.0).is_none());
    }

    #[test]
    fn drums_do_not_depend_on_their_length() {
        let f = file(vec![(0, Ev::NoteOn { channel: 9, key: 36, velocity: 127 }), (1, Ev::NoteOff { channel: 9, key: 36, velocity: 0 })]);
        let a = render(&f, 5.0).unwrap();
        assert!(a[2205..4410].iter().any(|v| v.abs() > 0.05), "still sounding after 50 ms");
    }
}
