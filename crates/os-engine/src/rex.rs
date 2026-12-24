// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Sliced loops: REX2 (`.rx2`), and the older REX (`.rex`) and ReCycle (`.rcy`) files, which are AIFFs with an
//! application chunk. A loop's audio is its loop region; its slices and tempo go to Lemon Slicer.
//!
//! Written from the public-domain (Unlicense) description of the formats in the VelociLoops project,
//! https://github.com/kunitoki/VelociLoops (docs/format.md and its readers for the two older files).

use crate::sample::Sample;

/// What a sliced loop says beyond its sound.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Info {
    /// The loop region, frames of the whole audio, the end not included.
    pub region: (usize, usize),
    /// Where the slices start, frames from the region's start; the first is 0.
    pub slices: Vec<u32>,
    pub bpm: Option<f64>,
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn is_rex2(b: &[u8]) -> bool {
    b.get(..4) == Some(b"CAT ") && b.get(8..12) == Some(b"REX2")
}

fn is_aiff(b: &[u8]) -> bool {
    b.get(..4) == Some(b"FORM") && matches!(b.get(8..12), Some(b"AIFF" | b"AIFC"))
}

/// The chunks of `b`, those inside `CAT ` containers in their place.
fn chunks<'a>(mut b: &'a [u8], depth: u8, out: &mut Vec<([u8; 4], &'a [u8])>) {
    while b.len() >= 8 {
        let id = [b[0], b[1], b[2], b[3]];
        let size = u32_at(b, 4).unwrap_or(0) as usize;
        let body = &b[8..(8 + size).min(b.len())];
        if &id == b"CAT " && body.len() >= 4 && depth < 8 {
            chunks(&body[4..], depth + 1, out);
        } else {
            out.push((id, body));
        }
        b = b.get(8 + size + (size & 1)..).unwrap_or(&[]);
    }
}

fn bpm(v: Option<u32>) -> Option<f64> {
    v.filter(|v| (20_000..=450_000).contains(v)).map(|v| f64::from(v) / 1000.0)
}

/// Slice starts (frames of the whole audio) as frames of `region`, in order, the first at its start.
fn placed(mut starts: Vec<u32>, region: (usize, usize)) -> Vec<u32> {
    starts.retain(|&s| (region.0..region.1).contains(&(s as usize)));
    starts.iter_mut().for_each(|s| *s -= region.0 as u32);
    starts.push(0);
    starts.sort_unstable();
    starts.dedup();
    starts
}

/// The loop region `start..end` of `frames` frames, or all of them when it is none.
fn region(start: u32, end: u32, frames: usize) -> (usize, usize) {
    let (a, b) = (start as usize, (end as usize).min(frames));
    if a < b { (a, b) } else { (0, frames) }
}

struct Rex2<'a> {
    channels: usize,
    deep: bool,
    rate: u32,
    frames: usize,
    audio: &'a [u8],
    info: Info,
}

fn rex2(b: &[u8]) -> Result<Rex2<'_>, String> {
    let mut all = Vec::new();
    chunks(b, 0, &mut all);
    let find = |id: &[u8; 4]| all.iter().find(|c| &c.0 == id).map(|c| c.1);
    let sinf = find(b"SINF").filter(|s| s.len() >= 18).ok_or("the REX2 file has no sample information")?;
    let word = |at| u32_at(sinf, at).unwrap_or(0);
    let (channels, rate, frames) = (usize::from(sinf[0]), word(2), word(6) as usize);
    if !(1..=2).contains(&channels) || rate == 0 || frames == 0 || !matches!(sinf[1], 3 | 5) {
        return Err("a REX2 file of a kind Lemon Studio does not read".into());
    }
    let audio = find(b"SDAT").or_else(|| find(b"DWOP")).ok_or("the REX2 file has no audio")?;
    // Every sample takes a bit at the least.
    if frames.saturating_mul(channels) > audio.len().saturating_mul(8) {
        return Err("the REX2 file is cut short".into());
    }
    let glob = find(b"GLOB").unwrap_or_default();
    let at = region(word(10), word(14), frames);
    // A marker of no length is a slice when the loop's sensitivity shows it, or it was locked, muted or selected.
    let sensitivity = u32::from(glob.get(9).copied().unwrap_or(99)).min(99);
    let hidden = 0x7fff - (sensitivity * 0x7fff + 98) / 99;
    let starts = all.iter().filter(|c| &c.0 == b"SLCE").filter_map(|(_, s)| {
        let shown = u32_at(s, 4)? > 1 || s.get(10)? & 7 != 0 || u32::from(u16_at(s, 8)?) > hidden;
        shown.then(|| u32_at(s, 0)).flatten()
    });
    let info = Info { region: at, slices: placed(starts.collect(), at), bpm: bpm(u32_at(glob, 16)) };
    Ok(Rex2 { channels, deep: sinf[1] == 5, rate, frames, audio, info })
}

/// The compressed audio's bits: big-endian 32-bit words, the highest bit first, which is byte order.
struct Bits<'a> {
    b: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn bit(&mut self) -> Option<u32> {
        let v = self.b.get(self.at / 8)? >> (7 - self.at % 8) & 1;
        self.at += 1;
        Some(u32::from(v))
    }

    fn take(&mut self, n: u32) -> Option<u32> {
        (0..n).try_fold(0u32, |v, _| Some(v << 1 | self.bit()?))
    }
}

/// One coded channel's predictors: five orders of integration, the one whose residuals have been smallest predicts.
struct Coder {
    d: [i32; 5],
    average: [u32; 5],
    scale: u32,
    bits: u32,
}

impl Coder {
    fn new() -> Coder {
        Coder { d: [0; 5], average: [2560; 5], scale: 2, bits: 0 }
    }

    /// The next sample, doubled.
    fn next(&mut self, bits: &mut Bits) -> Option<i32> {
        let order = (0..5).min_by_key(|&i| self.average[i])?;
        let mut step = self.average[order].wrapping_mul(3).wrapping_add(36) >> 7;
        let (mut prefix, mut window) = (0u32, 7);
        while bits.bit()? == 0 {
            prefix = prefix.wrapping_add(step);
            window -= 1;
            if window == 0 {
                step = step.wrapping_shl(2);
                window = 7;
            }
        }
        if step < self.scale {
            let mut half = self.scale >> 1;
            while step < half {
                self.scale = half;
                self.bits = self.bits.checked_sub(1)?;
                half >>= 1;
            }
        } else {
            while step >= self.scale {
                self.scale = self.scale.checked_mul(2)?;
                self.bits += 1;
            }
        }
        let mut rest = bits.take(self.bits)?;
        let limit = self.scale.wrapping_sub(step);
        if rest >= limit {
            rest = (rest * 2).wrapping_sub(limit).wrapping_add(bits.bit()?);
        }
        let code = prefix.wrapping_add(rest) as i32;
        let r = -(code & 1) ^ code;
        // Integrate the residual up to the sample, and difference it down for the higher orders.
        let old = self.d;
        let mut v = r;
        self.d[order] = r;
        for k in (0..order).rev() {
            v = v.wrapping_add(old[k]);
            self.d[k] = v;
        }
        let mut t = r;
        for k in order..4 {
            t = t.wrapping_sub(old[k]);
            self.d[k + 1] = t;
        }
        for (a, d) in self.average.iter_mut().zip(self.d) {
            *a = a.wrapping_add((d ^ (d >> 31)) as u32).wrapping_sub(*a >> 5);
        }
        Some(self.d[0])
    }
}

/// The whole audio of a REX2 file, per channel.
fn audio(f: &Rex2) -> Result<Vec<Vec<f32>>, String> {
    let k = if f.deep { 1.0 / 8_388_608.0 } else { 1.0 / 32_768.0 };
    let mut out = vec![Vec::with_capacity(f.frames); f.channels];
    let mut bits = Bits { b: f.audio, at: 0 };
    let (mut first, mut second) = (Coder::new(), Coder::new());
    for _ in 0..f.frames {
        let l = first.next(&mut bits).ok_or("the REX2 file is cut short")?;
        out[0].push((l >> 1) as f32 * k);
        if f.channels == 2 {
            // The right channel is coded as its difference from the left.
            let r = second.next(&mut bits).ok_or("the REX2 file is cut short")?;
            out[1].push((l.wrapping_add(r) >> 1) as f32 * k);
        }
    }
    Ok(out)
}

/// The loop in `b` when it is a sliced loop.
pub fn decode(b: &[u8]) -> Option<Result<Sample, String>> {
    if is_aiff(b) {
        return old(b).map(|i| old_audio(b, &i));
    }
    is_rex2(b).then(|| {
        let f = rex2(b)?;
        let (from, to) = f.info.region;
        let mut parts = audio(&f)?.into_iter().map(|c| c[from..to].to_vec());
        let left = parts.next().unwrap_or_default();
        Ok(match parts.next() {
            Some(right) => Sample::new(f.rate, left, right),
            None => Sample::mono(f.rate, left),
        })
    })
}

/// The region, slices and tempo of a REX or ReCycle file; `None` for any other AIFF.
fn old(b: &[u8]) -> Option<Info> {
    let mut all = Vec::new();
    chunks(b.get(12..)?, 0, &mut all);
    let find = |id: &[u8; 4]| all.iter().find(|c| &c.0 == id).map(|c| c.1);
    let app = all.iter().filter(|c| &c.0 == b"APPL").map(|c| c.1).find(|a| matches!(a.get(..4), Some(b"REX " | b"ReCy")))?;
    let frames = u32_at(find(b"COMM")?, 2)? as usize;
    let (mut start, mut end) = (0, frames as u32);
    if let Some(m) = find(b"MARK") {
        let mut at = 2;
        for _ in 0..u16_at(m, 0).unwrap_or(0) {
            let (Some(pos), Some(&len)) = (u32_at(m, at + 2), m.get(at + 6)) else { break };
            match m.get(at + 7..at + 7 + usize::from(len)) {
                Some(b"Loop start") => start = pos,
                Some(b"Loop end") => end = pos,
                _ => {}
            }
            at += 7 + usize::from(len) + usize::from(len & 1 == 0);
        }
    }
    let at = region(start, end, frames);
    let d = &app[4..];
    let mut starts = Vec::new();
    let tempo;
    if &app[..4] == b"REX " {
        tempo = u32_at(app, 16);
        for i in 0..usize::from(u16_at(d, 0x0a).unwrap_or(0)).min(1000) {
            let r = 0x3f8 + 12 * i;
            let (Some(s), Some(n)) = (u32_at(d, r), u32_at(d, r + 4)) else { break };
            if n > 0 {
                starts.push(s);
            }
        }
    } else {
        tempo = u32_at(app, 14);
        let sensitivity = u32::from(u16_at(d, 0x14).unwrap_or(1000)).min(1000);
        let hidden = 0x7fff - (sensitivity * 0x7fff + 999) / 1000;
        for i in 0..usize::from(u16_at(d, 0x9e).unwrap_or(0)).min(1000) {
            let r = 0xa0 + 8 * i;
            let (Some(&state), Some(s), Some(points)) = (d.get(r), u32_at(d, r + 1), u16_at(d, r + 6)) else { break };
            if state & 0x80 != 0 || (state == 0 && u32::from(points) > hidden) {
                starts.push(s);
            }
        }
    }
    Some(Info { region: at, slices: placed(starts, at), bpm: bpm(tempo) })
}

/// The region, slices and tempo of the sliced loop in `b`; `None` when it is not one.
pub fn info(b: &[u8]) -> Option<Info> {
    if is_rex2(b) {
        rex2(b).ok().map(|f| f.info)
    } else if is_aiff(b) {
        old(b)
    } else {
        None
    }
}

/// The loop of an older file, `i` its facts. The files put their audio before its description, and other data in front of
/// it, which AIFF readers seldom expect.
fn old_audio(b: &[u8], i: &Info) -> Result<Sample, String> {
    let mut all = Vec::new();
    chunks(b.get(12..).unwrap_or(&[]), 0, &mut all);
    let find = |id: &[u8; 4]| all.iter().find(|c| &c.0 == id).map(|c| c.1);
    let read = || {
        let (comm, ssnd) = (find(b"COMM")?, find(b"SSND")?);
        let (channels, bits) = (usize::from(u16_at(comm, 0)?), u16_at(comm, 6)?);
        // The rate as an 80-bit float: a sign and exponent, then the mantissa, of which 32 bits do.
        let exponent = i32::from(u16_at(comm, 8)? & 0x7fff) - 16383 - 31;
        let rate = (f64::from(u32_at(comm, 10)?) * 2f64.powi(exponent)).round();
        let pcm = ssnd.get(8 + u32_at(ssnd, 0)? as usize..)?;
        let known = (1..=2).contains(&channels) && matches!(bits, 8 | 16 | 24 | 32) && (1000.0..=768_000.0).contains(&rate);
        known.then_some((channels, usize::from(bits / 8), rate as u32, pcm))
    };
    let (channels, bytes, rate, pcm) = read().ok_or("a REX file of a kind Lemon Studio does not read")?;
    let frame = channels * bytes;
    let pcm = pcm.get(i.region.0 * frame..(i.region.1 * frame).min(pcm.len())).ok_or("the REX file is cut short")?;
    let side = |c: usize| -> Vec<f32> {
        pcm.chunks_exact(frame)
            .map(|f| {
                let v = f[c * bytes..][..bytes].iter().fold(0u32, |v, &b| v << 8 | u32::from(b)) << (32 - 8 * bytes);
                v as i32 as f32 / 2_147_483_648.0
            })
            .collect()
    };
    Ok(if channels == 2 { Sample::new(rate, side(0), side(1)) } else { Sample::mono(rate, side(0)) })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A loop from VelociLoops' own test files (public domain).
    const LOOP: &[u8] = include_bytes!("rex/loop.rx2");

    #[test]
    fn a_rex2_loop_decodes_with_its_region_and_tempo() {
        let i = info(LOOP).unwrap();
        let s = decode(LOOP).unwrap().unwrap();
        assert_eq!(s.frames(), 22_044);
        assert_eq!(i.bpm, Some(100.0));
        assert_eq!((i.region, i.slices), ((0, 22_044), vec![0]), "one slice");
        // Audio, not noise: a wrong bit anywhere sends the predictors off to full scale.
        let (l, _) = s.to_stereo_f32();
        let peak = l.iter().fold(0f32, |m, v| m.max(v.abs()));
        let jump = l.windows(2).fold(0f32, |m, w| m.max((w[1] - w[0]).abs()));
        assert!(peak > 0.01 && peak <= 1.0 && jump < 1.0, "peak {peak} jump {jump}");
    }

    #[test]
    fn slices_count_from_the_region_and_start_with_it() {
        assert_eq!(placed(vec![900, 100, 400, 400, 1000], (200, 1000)), [0, 200, 700]);
        assert_eq!((region(5, 5, 90), region(10, 200, 90)), ((0, 90), (10, 90)));
    }

    #[test]
    fn broken_files_are_refused() {
        assert!(decode(b"RIFF....WAVE").is_none() && info(b"").is_none());
        for n in [12, 60, LOOP.len() / 2] {
            assert!(decode(&LOOP[..n]).unwrap().is_err(), "{n} bytes");
        }
    }

    /// Against VelociLoops' test files, when `VELOCILOOPS_DATA` names their folder: the first frames of a loop as its
    /// documentation gives them, and the same loop in the three formats.
    #[test]
    #[ignore = "needs the files"]
    fn the_reference_files() {
        let dir = std::path::PathBuf::from(std::env::var_os("VELOCILOOPS_DATA").unwrap());
        let read = |n: &str| std::fs::read(dir.join(n)).unwrap();
        let b = read("120Mono.rx2");
        let all = audio(&rex2(&b).unwrap()).unwrap().remove(0);
        let first: Vec<i32> = all[322..332].iter().map(|v| (v * 32768.0) as i32).collect();
        assert_eq!(first, [-231, -421, -410, -209, 205, 564, 709, 585, 161, -349]);
        assert_eq!(info(&read("120Stereo.rx2")).unwrap().slices[..2], [0, 10890]);
        for (n, ppq) in [("120RcyTest.rcy", [0, 7585, 12206, 15198, 19855, 22919, 30655, 38416, 45815, 53536]), ("120RexTest.rex", [0; 10])] {
            let i = info(&read(n)).unwrap();
            assert_eq!((i.bpm, i.slices.len()), (Some(120.0), 10), "{n}: {i:?}");
            let len = (i.region.1 - i.region.0) as u64;
            if ppq[1] > 0 {
                let got: Vec<u64> = i.slices.iter().map(|&s| (u64::from(s) * 61440 + len / 2) / len).collect();
                assert_eq!(got, ppq);
            }
            let s = crate::sample::load(&dir.join(n)).unwrap();
            assert_eq!((s.frames() as u64, s.rate), (len, 44_100));
            let (l, _) = s.to_stereo_f32();
            let jump = l.windows(2).fold(0f32, |m, w| m.max((w[1] - w[0]).abs()));
            assert!(jump < 0.9, "{n}: audio, not other data: {jump}");
        }
        for e in std::fs::read_dir(&dir).unwrap().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.ends_with(".rx2") {
                let r = decode(&std::fs::read(e.path()).unwrap());
                eprintln!("{name}: {:?}", r.map(|r| r.map(|s| s.frames())));
            }
        }
    }
}
