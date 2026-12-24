// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! DrumSynth presets (`.ds`, Paul Kellett's DrumSynth 1 and 2) as samples. A preset is an INI text file that describes
//! a drum: a tone that sweeps from one frequency to another, noise, two overtones that mix, modulate each other or ring
//! as a cymbal, two bands of noise, a filter and a distortion, each with an envelope of (frame, percent) points at
//! 44.1 kHz. Loading one renders it. The maths of the parts is Lemon Studio's own: a preset sounds like the drum it
//! describes, not sample for sample as another player's.

use std::collections::HashMap;
use std::f64::consts::TAU;

use crate::sample::Sample;

const RATE: f64 = 44_100.0;
/// The longest a drum is, seconds.
const LONGEST: f64 = 20.0;

/// A preset's values by "section/key", lower case.
struct Preset(HashMap<String, String>);

impl Preset {
    fn read(text: &str) -> Option<Preset> {
        let (mut section, mut map) = (String::new(), HashMap::new());
        for line in text.lines().map(str::trim) {
            if let Some(s) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                section = s.trim().to_lowercase();
            } else if let Some((k, v)) = line.split_once('=') {
                map.entry(format!("{section}/{}", k.trim().to_lowercase())).or_insert_with(|| v.trim().to_string());
            }
        }
        map.get("general/version").is_some_and(|v| v.to_lowercase().starts_with("drumsynth")).then_some(Preset(map))
    }

    fn num(&self, key: &str, default: f64) -> f64 {
        self.0.get(key).and_then(|v| v.parse::<f64>().ok()).filter(|v| v.is_finite()).unwrap_or(default)
    }

    fn on(&self, key: &str) -> bool {
        self.num(key, 0.0) != 0.0
    }

    /// The part's loudness: 128 is half of full scale.
    fn level(&self, part: &str) -> f64 {
        (self.num(&format!("{part}/level"), 0.0).clamp(0.0, 181.0) / 128.0).powi(2) * 0.5
    }

    fn envelope(&self, key: &str, stretch: f64) -> Envelope {
        let text = self.0.get(key).map_or("", String::as_str);
        let mut points: Vec<(f64, f64)> = text
            .split_whitespace()
            .filter_map(|p| p.split_once(','))
            .filter_map(|(t, v)| Some((t.parse::<f64>().ok()?.max(0.0) * stretch, v.parse::<f64>().ok()?.clamp(0.0, 100.0) / 100.0)))
            .filter(|p| p.0.is_finite())
            .collect();
        points.sort_by(|a, b| a.0.total_cmp(&b.0));
        Envelope { points, i: 0 }
    }
}

struct Envelope {
    points: Vec<(f64, f64)>,
    i: usize,
}

impl Envelope {
    fn end(&self) -> f64 {
        self.points.last().map_or(0.0, |p| p.0)
    }

    /// The value at frame `t`; frames are asked for in order. 0 past the last point.
    fn at(&mut self, t: f64) -> f64 {
        while self.i + 1 < self.points.len() && self.points[self.i + 1].0 <= t {
            self.i += 1;
        }
        match (self.points.get(self.i), self.points.get(self.i + 1)) {
            (Some(a), Some(b)) => a.1 + (b.1 - a.1) * ((t - a.0) / (b.0 - a.0)).clamp(0.0, 1.0),
            _ => 0.0,
        }
    }
}

/// A repeatable noise source, -1..1.
struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        f64::from(self.0) / f64::from(u32::MAX) * 2.0 - 1.0
    }
}

/// The overtones' waves: sine, sine squared, triangle, saw, square.
fn wave(kind: u8, phase: f64) -> f64 {
    let x = phase.rem_euclid(1.0);
    match kind {
        0 => (x * TAU).sin(),
        1 => (2.0 * (x * TAU).sin().powi(2)) - 1.0,
        2 => 1.0 - 4.0 * (x - 0.5).abs(),
        3 => 2.0 * x - 1.0,
        _ => if x < 0.5 { 0.7 } else { -0.7 },
    }
}

/// A band of noise around a frequency.
struct Band {
    level: f64,
    step: f64,
    width: f64,
    env: Envelope,
    phase: f64,
    low: [f64; 2],
}

/// Renders the preset in `text`; `None` when it is not one.
pub fn render(text: &str) -> Option<Result<Sample, String>> {
    let p = Preset::read(text)?;
    let stretch = p.num("general/stretch", 100.0).clamp(10.0, 1000.0) / 100.0;
    let tune = 2f64.powf(p.num("general/tuning", 0.0).clamp(-48.0, 48.0) / 12.0);
    let part = |name: &str, key: &str| if p.on(&format!("{name}/on")) { p.envelope(&format!("{name}/{key}"), stretch) } else { Envelope { points: Vec::new(), i: 0 } };
    let mut tone = part("tone", "envelope");
    let mut noise = part("noise", "envelope");
    let mut over = [part("overtones", "envelope1"), part("overtones", "envelope2")];
    let mut bands = ["noiseband", "noiseband2"].map(|n| Band {
        level: p.level(n) * 2.5,
        step: p.num(&format!("{n}/f"), 0.0).clamp(0.0, 20_000.0) * tune / RATE,
        width: 1.0 - (-TAU * p.num(&format!("{n}/df"), 0.0).clamp(0.0, 100.0).powi(2) * 0.25 / RATE).exp(),
        env: part(n, "envelope"),
        phase: 0.0,
        low: [0.0; 2],
    });
    let end = [tone.end(), noise.end(), over[0].end(), over[1].end(), bands[0].env.end(), bands[1].env.end()].into_iter().fold(0.0, f64::max);
    let frames = end.min(LONGEST * RATE).ceil() as usize;
    if frames == 0 {
        return Some(Err("the DrumSynth preset makes no sound".into()));
    }

    // The tone falls (or rises) from F1 to F2 over its envelope: evenly, or quickly at first with Droop.
    let (f1, f2) = (p.num("tone/f1", 200.0).clamp(0.0, 20_000.0) * tune, p.num("tone/f2", 120.0).clamp(0.0, 20_000.0) * tune);
    let droop = p.num("tone/droop", 0.0).clamp(0.0, 100.0);
    let tone_end = tone.end().max(1.0);
    let curve = 4.0 * 10f64.powf((droop - 20.0) / 30.0);
    let pitch = |t: f64| {
        let x = (t / tone_end).min(1.0);
        let k = if droop > 0.0 { (1.0 - (-curve * x).exp()) / (1.0 - (-curve).exp()) } else { x };
        f1 + (f2 - f1) * k
    };
    let tone_level = p.level("tone");
    let mut phase = p.num("tone/phase", 0.0) / 360.0;

    // Noise coloured by its slope: below 0 darker, above 0 brighter.
    let slope = p.num("noise/slope", 0.0).clamp(-100.0, 100.0) / 100.0;
    let noise_level = p.level("noise");
    let mut rnd = Noise(0x2545_f491);
    let (mut last, mut dark) = (0.0, 0.0);

    // Overtones: each at its own frequency or, with Track, in step with the tone's sweep.
    let method = p.num("overtones/method", 0.0) as u8;
    let depth = p.num("overtones/param", 50.0).clamp(0.0, 100.0) / 100.0;
    let over_level = p.level("overtones");
    let of = [1, 2].map(|i| p.num(&format!("overtones/f{i}"), 0.0).clamp(0.0, 20_000.0) * tune);
    let track = [1, 2].map(|i| p.on(&format!("overtones/track{i}")) && f1 > 0.0);
    let kinds = [1, 2].map(|i| p.num(&format!("overtones/wave{i}"), 0.0) as u8);
    let mut op = [0.0f64; 2];
    let mut metal = [0.0f64; 6];
    let mut metal_low = [0.0f64; 2];

    // The filter opens with its envelope: low pass, or with HighPass what it leaves out.
    let filter = p.on("general/filter");
    let high = p.on("general/highpass");
    let damp = 1.0 - 0.95 * p.num("general/resonance", 0.0).clamp(0.0, 100.0) / 100.0;
    let mut filter_env = p.envelope("general/filterenv", stretch);
    let (mut lp, mut bp) = (0.0f64, 0.0f64);

    // Distortion: driven by Clipping dB into the ceiling, then fewer bits and a lower rate.
    let dist = p.on("distortion/on");
    let drive = if dist { 10f64.powf(p.num("distortion/clipping", 0.0).clamp(0.0, 100.0) / 20.0) } else { 1.0 };
    let steps = 2f64.powf(15.0 - 2.0 * if dist { p.num("distortion/bits", 0.0).clamp(0.0, 7.0) } else { 0.0 });
    let hold = if dist { [1, 2, 3, 4, 6, 8, 12, 16][p.num("distortion/rate", 0.0).clamp(0.0, 7.0) as usize] } else { 1 };
    let volume = 10f64.powf(p.num("general/level", 0.0).clamp(-60.0, 24.0) / 20.0);

    let mut out = Vec::with_capacity(frames);
    let mut held = 0.0;
    for i in 0..frames {
        let t = i as f64;
        let mut v = 0.0;
        let f = pitch(t);
        let e = tone.at(t);
        if e > 0.0 {
            v += (phase * TAU).sin() * e * tone_level;
        }
        phase += f / RATE;
        let e = noise.at(t);
        if e > 0.0 {
            let n = rnd.next();
            dark += (n - dark) * 0.15;
            let c = if slope < 0.0 { n + (dark * 2.5 - n) * -slope } else { n + (n - last - n) * slope };
            last = n;
            v += c * e * noise_level;
        }
        let e = [over[0].at(t), over[1].at(t)];
        if e != [0.0; 2] {
            let f = [0, 1].map(|k| if track[k] { of[k] * f / f1 } else { of[k] });
            v += over_level
                * match method {
                    // Mixed; the second bends the first's pitch; they multiply.
                    0 => wave(kinds[0], op[0]) * e[0] * (1.0 - depth) + wave(kinds[1], op[1]) * e[1] * depth,
                    1 => wave(kinds[0], op[0] + wave(kinds[1], op[1]) * e[1] * depth * depth * 2.0) * e[0],
                    2 => wave(kinds[0], op[0]) * e[0] * (1.0 - depth + depth * wave(kinds[1], op[1]) * e[1]),
                    // A cymbal: six squares out of tune with each other, the lows taken out.
                    _ => {
                        let mut s = 0.0;
                        for (k, m) in metal.iter_mut().enumerate() {
                            s += wave(4, *m);
                            *m += (f[k % 2] * [1.0, 1.0, 1.342, 1.411, 1.523, 1.787][k] / RATE).min(0.45);
                        }
                        let cut = 0.1 + 0.5 * depth;
                        metal_low[0] += (s - metal_low[0]) * cut;
                        metal_low[1] += (s - metal_low[0] - metal_low[1]) * cut * 0.5;
                        (s - metal_low[0] - metal_low[1]) * 0.6 * (e[0] + e[1]) * 0.5
                    }
                };
            op[0] += f[0] / RATE;
            op[1] += f[1] / RATE;
        }
        for b in &mut bands {
            let e = b.env.at(t);
            if e > 0.0 {
                // Slow noise times a sine lies around the sine; its loudness kept whatever the width.
                b.low[0] += (rnd.next() - b.low[0]) * b.width;
                b.low[1] += (rnd.next() - b.low[1]) * b.width;
                let gain = ((2.0 - b.width) / b.width.max(1e-6)).sqrt().min(60.0);
                let (s, c) = (b.phase * TAU).sin_cos();
                v += (b.low[0] * s + b.low[1] * c) * gain * e * b.level * 0.4;
            }
            b.phase += b.step;
        }
        if filter {
            let open = filter_env.at(t);
            let g = (std::f64::consts::PI * (30.0 * 600f64.powf(open)).min(18_000.0) / RATE).tan();
            // A state-variable filter, stable however fast it moves.
            let h = (v - lp - (damp * 1.4 + g) * bp) / (1.0 + g * (g + damp * 1.4));
            let b1 = bp + g * h;
            let l1 = lp + g * b1;
            bp = b1 + g * h;
            lp = l1 + g * b1;
            v = if high { h } else { l1 };
        }
        if i % hold == 0 {
            held = ((v * drive).clamp(-1.0, 1.0) * steps).round() / steps;
        }
        let v = if dist { held } else { v };
        out.push((v * volume).clamp(-1.0, 1.0) as f32);
    }
    Some(Ok(Sample::mono(RATE as u32, out)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preset(parts: &str) -> Vec<f32> {
        render(&format!("[General]\r\nVersion=DrumSynth v2.0\r\nTuning=0\r\nStretch=100\r\nLevel=0\r\n{parts}")).unwrap().unwrap().to_stereo_f32().0
    }

    fn ups(a: &[f32]) -> usize {
        a.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count()
    }

    #[test]
    fn a_tone_sweeps_over_its_envelope() {
        let a = preset("[Tone]\nOn=1\nLevel=128\nF1=400\nF2=100\nDroop=0\nEnvelope=0,100 44100,100 44100,0");
        assert_eq!(a.len(), 44_100);
        // An even sweep from 400 to 100 Hz goes through 250 cycles a second.
        assert!((248..=251).contains(&ups(&a)), "{}", ups(&a));
        assert!(ups(&a[..11025]) > 2 * ups(&a[33075..]));
        let d = preset("[Tone]\nOn=1\nLevel=128\nF1=400\nF2=100\nDroop=60\nEnvelope=0,100 44100,100 44100,0");
        assert!(ups(&d) < 150, "droop falls at once: {}", ups(&d));
        let peak = a.iter().fold(0f32, |m, v| m.max(*v));
        assert!((peak - 0.5).abs() < 0.01, "{peak}");
    }

    #[test]
    fn every_part_sounds_and_ends() {
        for part in [
            "[Noise]\nOn=1\nLevel=128\nSlope=-50\nEnvelope=0,100 9000,0",
            "[Overtones]\nOn=1\nLevel=128\nF1=300\nF2=500\nMethod=0\nParam=50\nEnvelope1=0,100 9000,0\nEnvelope2=0,100 9000,0",
            "[Overtones]\nOn=1\nLevel=128\nF1=300\nF2=500\nMethod=1\nParam=50\nEnvelope1=0,100 9000,0\nEnvelope2=0,100 9000,0",
            "[Overtones]\nOn=1\nLevel=128\nF1=300\nF2=500\nMethod=2\nParam=50\nEnvelope1=0,100 9000,0\nEnvelope2=0,100 9000,0",
            "[Overtones]\nOn=1\nLevel=128\nF1=800\nF2=1100\nMethod=3\nParam=50\nEnvelope1=0,100 9000,0\nEnvelope2=0,100 9000,0",
            "[NoiseBand]\nOn=1\nLevel=128\nF=3000\ndF=40\nEnvelope=0,100 9000,0",
            "[Noise]\nOn=1\nLevel=181\nEnvelope=0,100 9000,0\n[Distortion]\nOn=1\nClipping=20\nBits=4\nRate=3",
        ] {
            let a = preset(part);
            assert_eq!(a.len(), 9000, "{part}");
            let rms = (a.iter().map(|v| v * v).sum::<f32>() / 9000.0).sqrt();
            assert!(rms > 0.02 && a.iter().all(|v| v.is_finite() && v.abs() <= 1.0), "{part}: {rms}");
        }
        let band = preset("[NoiseBand]\nOn=1\nLevel=128\nF=3000\ndF=20\nEnvelope=0,100 44100,100 44100,0");
        assert!((2700..3300).contains(&ups(&band)), "around its frequency: {}", ups(&band));
    }

    #[test]
    fn the_filter_takes_highs_or_lows_away() {
        let noise = "[Noise]\nOn=1\nLevel=128\nEnvelope=0,100 20000,100 20000,0";
        let run = |high: u8| {
            let text = format!("[General]\nVersion=DrumSynth v2.0\nFilter=1\nHighPass={high}\nResonance=0\nFilterEnv=0,60 44100,60\n{noise}");
            ups(&render(&text).unwrap().unwrap().to_stereo_f32().0)
        };
        let plain = ups(&preset(noise));
        assert!(run(0) * 2 < plain && run(1) > run(0) * 2, "{} {} {plain}", run(0), run(1));
    }

    #[test]
    fn other_text_is_no_preset() {
        assert!(render("[General]\nVersion=1").is_none() && render("hello").is_none());
        assert!(render("[General]\nVersion=DrumSynth v1.0").unwrap().is_err());
    }
}
