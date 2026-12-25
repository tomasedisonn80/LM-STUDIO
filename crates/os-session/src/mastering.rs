// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! FILE ▸ Export master...: a finished mix brought to a streaming site's loudness and nearer the balance usual in its
//! genre. What can be set (a loudness target per site, a reference genre found by itself or chosen, bass, mid,
//! brightness and warmth a step up or down, and four switches) follows Image-Line's public description of FL Cloud
//! mastering, which runs on Image-Line's servers with a trained model. This runs on this computer and is plain signal
//! processing: a measured balance, moved part of the way to the genre's, and Lemon Loudness as the limiter. The
//! genres' balances are Lemon Studio's own estimates, not measurements of released music.

use os_engine::effects::loudness::{self, Loudness};
use os_engine::effects::loudness_meter::LoudnessMeter;
use os_engine::effects::planar::Planar;

/// Where the master goes and how loud it should be (LUFS, integrated): the loudness each site turns songs to.
pub const PLATFORMS: [(&str, f64); 9] = [
    ("Spotify", -14.0),
    ("YouTube", -14.0),
    ("Apple Music", -16.0),
    ("Amazon Music", -14.0),
    ("Tidal", -14.0),
    ("Deezer", -15.0),
    ("SoundCloud", -14.0),
    ("Club", -8.0),
    ("Broadcast (EBU R 128)", -23.0),
];
pub const LOUDEST: f64 = -5.0;
pub const QUIETEST: f64 = -24.0;
/// The peaks stay below this, between the samples too, so that lossy files don't clip.
const CEILING_DB: f64 = -1.0;

/// The bands' centres in Hz, about an octave apart.
const BANDS: [f64; 9] = [45.0, 90.0, 180.0, 360.0, 720.0, 1440.0, 2880.0, 5760.0, 11520.0];

pub struct Genre {
    pub name: &'static str,
    /// The bands' levels in dB, only their differences matter.
    balance: [f64; 9],
    /// The sides' level under the middle's, in dB.
    width: f64,
    /// Usual tempos.
    tempo: (f64, f64),
}

const fn g(name: &'static str, balance: [f64; 9], width: f64, tempo: (f64, f64)) -> Genre {
    Genre { name, balance, width, tempo }
}

/// The first is the one for any music.
pub const GENRES: [Genre; 13] = [
    g("Default", [-3.0, 0.0, -3.0, -5.0, -7.0, -9.0, -12.0, -15.0, -19.0], -9.0, (10.0, 522.0)),
    g("House", [-1.0, 1.0, -4.0, -7.0, -8.0, -9.0, -11.0, -13.0, -16.0], -8.0, (118.0, 130.0)),
    g("Techno", [0.0, 1.0, -5.0, -8.0, -10.0, -11.0, -12.0, -13.0, -17.0], -10.0, (126.0, 145.0)),
    g("Trance", [-2.0, 0.0, -5.0, -6.0, -7.0, -8.0, -9.0, -11.0, -15.0], -6.0, (130.0, 142.0)),
    g("Drum and bass", [1.0, 1.0, -4.0, -8.0, -9.0, -9.0, -10.0, -11.0, -15.0], -8.0, (165.0, 180.0)),
    g("Dubstep", [2.0, 1.0, -4.0, -6.0, -7.0, -8.0, -10.0, -12.0, -16.0], -8.0, (138.0, 150.0)),
    g("Trap", [3.0, 1.0, -5.0, -9.0, -10.0, -11.0, -12.0, -13.0, -16.0], -10.0, (130.0, 160.0)),
    g("Hip hop", [1.0, 1.0, -3.0, -7.0, -8.0, -10.0, -12.0, -15.0, -19.0], -11.0, (80.0, 105.0)),
    g("Lo-fi", [-3.0, 0.0, -1.0, -4.0, -8.0, -12.0, -17.0, -23.0, -30.0], -11.0, (65.0, 92.0)),
    g("Pop", [-3.0, 0.0, -4.0, -5.0, -6.0, -7.0, -9.0, -12.0, -15.0], -8.0, (90.0, 130.0)),
    g("Rock", [-6.0, -1.0, -2.0, -3.0, -5.0, -6.0, -8.0, -12.0, -17.0], -7.0, (95.0, 160.0)),
    g("R&B", [0.0, 1.0, -2.0, -5.0, -7.0, -9.0, -12.0, -14.0, -18.0], -10.0, (60.0, 100.0)),
    g("Acoustic and orchestral", [-10.0, -4.0, -1.0, -2.0, -4.0, -8.0, -13.0, -19.0, -26.0], -6.0, (50.0, 140.0)),
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settings {
    /// LUFS.
    pub target: f64,
    /// A place in `GENRES`; none: found from the mix.
    pub reference: Option<usize>,
    /// Bass, mid, brightness and warmth: -1, 0 or 1.
    pub tune: [i8; 4],
    pub high_exciter: bool,
    pub low_exciter: bool,
    pub compressor: bool,
    pub widener: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { target: -14.0, reference: Some(0), tune: [0; 4], high_exciter: false, low_exciter: false, compressor: true, widener: false }
    }
}

#[derive(Debug)]
pub struct Master {
    /// Interleaved stereo, as long as the mix.
    pub audio: Vec<f32>,
    /// LUFS.
    pub loudness: f64,
    /// The highest sample, dB.
    pub peak: f64,
    /// The reference used, a place in `GENRES`.
    pub reference: usize,
}

/// A rendered mix.
#[derive(Debug)]
pub struct Mix {
    /// Interleaved stereo.
    pub audio: Vec<f32>,
    pub rate: u32,
    pub tempo: f64,
}

/// A mix and what was made of it.
#[derive(Debug)]
pub struct Take {
    pub mix: std::sync::Arc<Mix>,
    /// The mix's, LUFS.
    pub loudness: f64,
    pub masters: Vec<Master>,
}

/// A second-order filter for both sides (the formulas of the public "Audio EQ Cookbook").
#[derive(Clone, Copy)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    z: [[f64; 2]; 2],
}

impl Biquad {
    fn new(b: [f64; 3], a: [f64; 3]) -> Self {
        Self { b: b.map(|x| x / a[0]), a: [a[1] / a[0], a[2] / a[0]], z: [[0.0; 2]; 2] }
    }

    fn angle(hz: f64, rate: f64, q: f64) -> (f64, f64) {
        let w = std::f64::consts::TAU * hz.min(rate * 0.45) / rate;
        (w.cos(), w.sin() / (2.0 * q))
    }

    fn low_pass(hz: f64, rate: f64) -> Self {
        let (c, al) = Self::angle(hz, rate, std::f64::consts::FRAC_1_SQRT_2);
        Self::new([(1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0], [1.0 + al, -2.0 * c, 1.0 - al])
    }

    fn high_pass(hz: f64, rate: f64) -> Self {
        let (c, al) = Self::angle(hz, rate, std::f64::consts::FRAC_1_SQRT_2);
        Self::new([(1.0 + c) / 2.0, -1.0 - c, (1.0 + c) / 2.0], [1.0 + al, -2.0 * c, 1.0 - al])
    }

    fn band_pass(hz: f64, rate: f64) -> Self {
        let (c, al) = Self::angle(hz, rate, 1.4);
        Self::new([al, 0.0, -al], [1.0 + al, -2.0 * c, 1.0 - al])
    }

    fn peak(hz: f64, rate: f64, db: f64) -> Self {
        let (c, al) = Self::angle(hz, rate, 1.2);
        let a = 10f64.powf(db / 40.0);
        Self::new([1.0 + al * a, -2.0 * c, 1.0 - al * a], [1.0 + al / a, -2.0 * c, 1.0 - al / a])
    }

    fn next(&mut self, c: usize, x: f64) -> f64 {
        let y = self.b[0] * x + self.z[c][0];
        self.z[c][0] = self.b[1] * x - self.a[0] * y + self.z[c][1];
        self.z[c][1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

/// Splits a sound in two that add up to its own level at every pitch (Linkwitz-Riley, fourth order).
struct Split {
    low: [Biquad; 2],
    high: [Biquad; 2],
}

impl Split {
    fn new(hz: f64, rate: f64) -> Self {
        Self { low: [Biquad::low_pass(hz, rate); 2], high: [Biquad::high_pass(hz, rate); 2] }
    }

    fn next(&mut self, c: usize, x: f64) -> (f64, f64) {
        (self.low.iter_mut().fold(x, |x, f| f.next(c, x)), self.high.iter_mut().fold(x, |x, f| f.next(c, x)))
    }
}

fn db(power: f64) -> f64 {
    10.0 * power.max(1e-12).log10()
}

/// What the mix is like: the bands' levels and the sides' under the middle's, in dB.
struct Measured {
    balance: [f64; 9],
    width: f64,
}

fn measure(audio: &[f32], rate: f64) -> Measured {
    let mut filters = BANDS.map(|hz| Biquad::band_pass(hz, rate));
    let (mut power, mut mid, mut side) = ([0.0; 9], 0.0, 0.0);
    for f in audio.chunks_exact(2) {
        let x = [f64::from(f[0]), f64::from(f[1])];
        for (filter, power) in filters.iter_mut().zip(&mut power) {
            for (c, x) in x.iter().enumerate() {
                *power += filter.next(c, *x).powi(2);
            }
        }
        mid += (x[0] + x[1]).powi(2);
        side += (x[0] - x[1]).powi(2);
    }
    let frames = (audio.len() / 2).max(1) as f64;
    Measured { balance: power.map(|p| db(p / frames)), width: (db(side / frames) - db(mid / frames)).max(-60.0) }
}

/// How far the mix's bands are from a genre's, in dB, the level left out.
fn differences(m: &Measured, genre: &Genre) -> [f64; 9] {
    let d: [f64; 9] = std::array::from_fn(|i| genre.balance[i] - m.balance[i]);
    let mean = d.iter().sum::<f64>() / 9.0;
    d.map(|d| d - mean)
}

/// The genre whose balance, width and tempo the mix is nearest to.
fn nearest(m: &Measured, tempo: f64) -> usize {
    let far = |genre: &Genre| {
        let d = differences(m, genre);
        let balance = (d.iter().map(|d| d * d).sum::<f64>() / 9.0).sqrt();
        let (from, to) = genre.tempo;
        // A half-time project is often written at twice or half the tempo it is felt at.
        let off = [tempo, tempo * 2.0, tempo / 2.0].into_iter().map(|t| (from - t).max(t - to).max(0.0)).fold(f64::MAX, f64::min);
        balance + 0.1 * (genre.width - m.width).abs().min(12.0) + (0.25 * off).min(5.0)
    };
    (1..GENRES.len()).min_by(|&a, &b| far(&GENRES[a]).total_cmp(&far(&GENRES[b]))).unwrap_or(0)
}

/// The genre a mix sounds most like, a place in `GENRES`.
pub fn detect(audio: &[f32], rate: u32, tempo: f64) -> usize {
    nearest(&measure(audio, f64::from(rate)), tempo)
}

/// Integrated loudness in LUFS (ITU-R BS.1770).
pub fn loudness(audio: &[f32], rate: u32) -> f64 {
    let mut m = LoudnessMeter::new(rate);
    audio.chunks_exact(2).for_each(|f| m.hear(f[0], f[1]));
    f64::from(m.integrated())
}

/// `step` hears how much is done, 0..=1, and stops the work with an error.
pub fn master(mix: &[f32], rate: u32, tempo: f64, settings: &Settings, step: &dyn Fn(f64) -> Result<(), String>) -> Result<Master, String> {
    let r = f64::from(rate);
    step(0.0)?;
    if loudness(mix, rate) < -69.0 {
        return Err("the song is silent or shorter than half a second".into());
    }
    let measured = measure(mix, r);
    step(0.15)?;
    let reference = settings.reference.unwrap_or_else(|| nearest(&measured, tempo)).min(GENRES.len() - 1);
    let mut audio = mix.to_vec();
    balance(&mut audio, r, &measured, &GENRES[reference], settings);
    step(0.25)?;
    if settings.compressor {
        compress(&mut audio, r);
    }
    step(0.4)?;
    if settings.widener {
        let gain = 10f64.powf(((GENRES[reference].width - measured.width) * 0.5).clamp(1.0, 3.0) / 20.0);
        widen(&mut audio, r, gain);
    }
    // The limiter takes away some of the loudness it is driven for: the drive is found in a few goes.
    let mut gain = settings.target - loudness(&audio, rate);
    let mut out = Vec::new();
    let mut reached = f64::NEG_INFINITY;
    for go in 0..6 {
        step(0.45 + 0.09 * f64::from(go))?;
        out = limit(&audio, rate, gain);
        reached = loudness(&out, rate);
        let missing = settings.target - reached;
        // Past this the sound only gets worse, not louder.
        if missing.abs() < 0.1 || gain + missing > 40.0 {
            break;
        }
        gain += missing;
    }
    let peak = out.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    step(1.0)?;
    Ok(Master { audio: out, loudness: reached, peak: 20.0 * f64::from(peak.max(1e-6)).log10(), reference })
}

/// The bands part of the way to the genre's, the tuning on top, and the exciters.
fn balance(audio: &mut [f32], rate: f64, m: &Measured, genre: &Genre, s: &Settings) {
    let mut gains = differences(m, genre).map(|d| (d * 0.35).clamp(-3.0, 3.0));
    // A band with next to nothing in it is left alone: raising it would only raise noise.
    let top = m.balance.iter().copied().fold(f64::MIN, f64::max);
    for (gain, level) in gains.iter_mut().zip(m.balance) {
        if level < top - 45.0 {
            *gain = gain.min(0.0);
        }
    }
    let [bass, mid, bright, warmth] = s.tune.map(|t| f64::from(t.clamp(-1, 1)));
    for (bands, by) in [(0..3, bass * 1.5), (4..6, mid * 1.5), (7..9, bright * 1.5), (2..4, warmth)] {
        gains[bands].iter_mut().for_each(|g| *g += by);
    }
    let mut eq: Vec<Biquad> = BANDS.iter().zip(gains).map(|(&hz, gain)| Biquad::peak(hz, rate, gain)).collect();
    let (mut low, mut high) = (Biquad::low_pass(120.0, rate), Biquad::high_pass(4500.0, rate));
    let (mut low_out, mut high_out) = ([Biquad::high_pass(130.0, rate), Biquad::low_pass(700.0, rate)], Biquad::high_pass(7000.0, rate));
    // Bends the band at its own level, whatever the mix's.
    let level = |band: usize| 10f64.powf((m.balance[band] + 6.0) / 20.0).max(1e-4);
    let (low_level, high_level) = (level(1), level(7));
    let warm = if warmth > 0.0 { 0.15 } else { 0.0 };
    for f in audio.chunks_exact_mut(2) {
        for (c, out) in f.iter_mut().enumerate() {
            let mut x = eq.iter_mut().fold(f64::from(*out), |x, f| f.next(c, x));
            if s.low_exciter {
                let bent = (low.next(c, x) / low_level).tanh() * low_level;
                let more = low_out.iter_mut().fold(bent, |x, f| f.next(c, x));
                x += 0.7 * more;
            }
            if s.high_exciter {
                // Off its middle, so that both even and odd overtones come.
                let bent = (high.next(c, x) / high_level * 2.0 + 0.5).tanh() * high_level;
                x += 0.3 * high_out.next(c, bent);
            }
            if warm > 0.0 {
                x += warm * (x.tanh() - x);
            }
            *out = x as f32;
        }
    }
}

/// Three bands, each held together where it goes over its own usual level.
fn compress(audio: &mut [f32], rate: f64) {
    const RATIO: f64 = 2.0;
    const MOST_DB: f64 = 6.0;
    let split = |rate| (Split::new(140.0, rate), Split::new(2500.0, rate), Split::new(2500.0, rate));
    let bands = |s: &mut (Split, Split, Split), c: usize, x: f64| {
        let (low, rest) = s.0.next(c, x);
        let (mid, high) = s.1.next(c, rest);
        // The low band goes round the second split too, to stay in step with the others.
        let (a, b) = s.2.next(c, low);
        [a + b, mid, high]
    };
    let mut filters = split(rate);
    let mut power = [0.0; 3];
    for f in audio.chunks_exact(2) {
        for (c, x) in f.iter().enumerate() {
            for (p, x) in power.iter_mut().zip(bands(&mut filters, c, f64::from(*x))) {
                *p += x * x;
            }
        }
    }
    let usual = power.map(|p| db(p / (audio.len() / 2).max(1) as f64) + 2.0);
    let mut filters = split(rate);
    let k = |seconds: f64| 1.0 - (-1.0 / (seconds * rate)).exp();
    let (up, down) = ([k(0.03), k(0.015), k(0.006)], [k(0.25), k(0.16), k(0.1)]);
    let mut follow = [0.0f64; 3];
    for f in audio.chunks_exact_mut(2) {
        let sides = [bands(&mut filters, 0, f64::from(f[0])), bands(&mut filters, 1, f64::from(f[1]))];
        let mut out = [0.0; 2];
        for b in 0..3 {
            let now = sides[0][b].powi(2) + sides[1][b].powi(2);
            follow[b] += (now - follow[b]) * if now > follow[b] { up[b] } else { down[b] };
            let over = (db(follow[b]) - usual[b]).max(0.0);
            let gain = 10f64.powf(-(over * (1.0 - 1.0 / RATIO)).min(MOST_DB) / 20.0);
            out[0] += sides[0][b] * gain;
            out[1] += sides[1][b] * gain;
        }
        (f[0], f[1]) = (out[0] as f32, out[1] as f32);
    }
}

/// The sides louder above 200 Hz; the bass stays in the middle.
fn widen(audio: &mut [f32], rate: f64, gain: f64) {
    let mut high = Biquad::high_pass(200.0, rate);
    for f in audio.chunks_exact_mut(2) {
        let more = high.next(0, f64::from(f[0] - f[1]) * 0.5) * (gain - 1.0);
        f[0] += more as f32;
        f[1] -= more as f32;
    }
}

/// `audio` at `gain` dB through Lemon Loudness under the ceiling.
fn limit(audio: &[f32], rate: u32, gain: f64) -> Vec<f32> {
    let mut knobs = os_engine::effects::knob::starts(&loudness::KNOBS);
    knobs[loudness::OUTPUT] = (CEILING_DB * 10.0) as i32;
    let mut p = Loudness::new(rate, &knobs);
    let late = p.latency();
    let g = 10f64.powf(gain / 20.0) as f32;
    let side = |c: usize| audio.iter().skip(c).step_by(2).map(|x| x * g).chain(std::iter::repeat_n(0.0, late)).collect::<Vec<f32>>();
    let (mut l, mut r) = (side(0), side(1));
    p.process(&mut l, &mut r);
    l[late..].iter().zip(&r[late..]).flat_map(|(l, r)| [*l, *r]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 24_000;

    /// Kicks, a bass, chords and hats: `hats` and `sides` set how bright and wide it is.
    fn song(hats: f32, sides: f32) -> Vec<f32> {
        let mut noise = 1u32;
        (0..RATE as usize * 6)
            .flat_map(|i| {
                let t = i as f32 / RATE as f32;
                let beat = t % 0.5;
                let sine = |hz: f32| (std::f32::consts::TAU * hz * t).sin();
                noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let hiss = (noise >> 16) as f32 / 32768.0 - 1.0;
                let mid = 0.3 * sine(50.0) * (-beat * 8.0).exp() + 0.08 * sine(98.0) + 0.04 * sine(392.0)
                    + hats * hiss * (-((t + 0.25) % 0.5) * 40.0).exp();
                let side = sides * (sine(587.0) + sine(1174.0));
                [mid + side, mid - side]
            })
            .collect()
    }

    fn run(mix: &[f32], s: Settings) -> Master {
        master(mix, RATE, 120.0, &s, &|_| Ok(())).unwrap()
    }

    #[test]
    fn every_target_is_reached_under_the_ceiling() {
        let mix = song(0.05, 0.01);
        for target in [-23.0, -16.0, -14.0, -9.0] {
            let m = run(&mix, Settings { target, ..Default::default() });
            assert!((m.loudness - target).abs() < 0.3, "{target}: {}", m.loudness);
            assert!((loudness(&m.audio, RATE) - m.loudness).abs() < 1e-6);
            assert!(m.peak <= CEILING_DB + 0.01, "{}", m.peak);
            assert_eq!(m.audio.len(), mix.len());
        }
    }

    #[test]
    fn tuning_and_switches_move_what_they_say() {
        let mix = song(0.05, 0.01);
        let bands = |s: Settings| measure(&run(&mix, s).audio, f64::from(RATE));
        let plain = Settings { compressor: false, ..Default::default() };
        let base = bands(plain);
        let over = |m: &Measured, a: usize, b: usize| (m.balance[a] - m.balance[b]) - (base.balance[a] - base.balance[b]);
        assert!(over(&bands(Settings { tune: [1, 0, 0, 0], ..plain }), 1, 5) > 0.7);
        assert!(over(&bands(Settings { tune: [-1, 0, 0, 0], ..plain }), 1, 5) < -0.7);
        assert!(over(&bands(Settings { tune: [0, 0, 1, 0], ..plain }), 7, 1) > 0.7);
        assert!(over(&bands(Settings { high_exciter: true, ..plain }), 8, 4) > 0.2);
        assert!(over(&bands(Settings { low_exciter: true, ..plain }), 2, 0) > 0.2);
        assert!(bands(Settings { widener: true, ..plain }).width > base.width + 0.5);
    }

    #[test]
    fn references_differ_and_one_is_found_from_the_mix() {
        let (dark, bright) = (song(0.002, 0.002), song(0.25, 0.01));
        let rate = f64::from(RATE);
        // A mix shaped to a genre's own balance is taken for that genre.
        for (i, genre) in GENRES.iter().enumerate().skip(1) {
            let m = Measured { balance: genre.balance, width: genre.width };
            assert_eq!(nearest(&m, (genre.tempo.0 + genre.tempo.1) / 2.0), i, "{}", genre.name);
        }
        assert_ne!(detect(&dark, RATE, 80.0), detect(&bright, RATE, 174.0));
        let with = |reference| run(&dark, Settings { reference, ..Default::default() });
        assert_eq!(with(None).reference, detect(&dark, RATE, 120.0));
        let mix = song(0.05, 0.01);
        let like = |reference| measure(&run(&mix, Settings { reference: Some(reference), ..Default::default() }).audio, rate);
        let (lofi, trance) = (like(8), like(3));
        assert!(trance.balance[7] - trance.balance[1] > lofi.balance[7] - lofi.balance[1] + 0.5);
    }

    #[test]
    fn silence_is_refused_and_the_work_can_be_stopped() {
        assert!(master(&vec![0.0; 48_000], RATE, 120.0, &Settings::default(), &|_| Ok(())).is_err());
        let stopped = master(&song(0.05, 0.01), RATE, 120.0, &Settings::default(), &|p| if p > 0.3 { Err("stop".into()) } else { Ok(()) });
        assert_eq!(stopped.err().as_deref(), Some("stop"));
    }
}
