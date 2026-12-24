// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Writes MP4 files (ISO/IEC 14496-12 and 14496-14): AAC sound for the .m4a export, and H.264 pictures with it for the
//! video export. The index goes in front of the media, so a file plays while it is still downloading.

/// AAC-LC sound, already encoded.
pub struct Audio {
    /// The AudioSpecificConfig.
    pub config: Vec<u8>,
    pub rate: u32,
    pub channels: u16,
    pub bitrate: u32,
    /// The access units, `UNIT` frames each.
    pub units: Vec<Vec<u8>>,
    /// The frames the encoder adds in front, which players leave out.
    pub priming: u32,
    /// The sound's own length.
    pub frames: u64,
}

/// Frames in an AAC-LC access unit.
pub const UNIT: u32 = 1024;

/// H.264 pictures, already encoded, each `rate.1 / rate.0` seconds long.
pub struct Video {
    pub width: u16,
    pub height: u16,
    /// Pictures a second, as a fraction.
    pub rate: (u32, u32),
    pub sps: Vec<u8>,
    pub pps: Vec<u8>,
    /// Each picture's NAL units behind 4-byte lengths, and whether it stands on its own.
    pub pictures: Vec<(Vec<u8>, bool)>,
}

/// The movie's own time base.
const MOVIE_RATE: u32 = 1000;
const UNITY: [u32; 9] = [0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x4000_0000];

/// A box: its size, its name, its body.
fn atom(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len() + 8);
    out.extend_from_slice(&(body.len() as u32 + 8).to_be_bytes());
    out.extend_from_slice(name);
    out.extend_from_slice(body);
    out
}

/// A box with a version and flags in front of its body.
fn full(name: &[u8; 4], version: u8, flags: u32, body: &[u8]) -> Vec<u8> {
    let mut b = (u32::from(version) << 24 | flags).to_be_bytes().to_vec();
    b.extend_from_slice(body);
    atom(name, &b)
}

fn words(v: &[u32]) -> Vec<u8> {
    v.iter().flat_map(|w| w.to_be_bytes()).collect()
}

/// An MPEG-4 descriptor.
fn descriptor(tag: u8, body: &[u8]) -> Vec<u8> {
    let n = body.len() as u32;
    let mut out = vec![tag, (n >> 21) as u8 | 0x80, (n >> 14) as u8 | 0x80, (n >> 7) as u8 | 0x80, n as u8 & 0x7f];
    out.extend_from_slice(body);
    out
}

/// One track, as the index needs it.
struct Track<'a> {
    audio: Option<&'a Audio>,
    video: Option<&'a Video>,
    /// The samples' bytes.
    samples: Vec<&'a [u8]>,
    /// The media's time base and a sample's length in it.
    scale: u32,
    step: u32,
    /// Samples in a chunk (about half a second), so that sound and pictures alternate in the file.
    per_chunk: usize,
}

impl Track<'_> {
    fn seconds(&self) -> f64 {
        match self.audio {
            Some(a) => a.frames as f64 / f64::from(a.rate),
            None => self.samples.len() as f64 * f64::from(self.step) / f64::from(self.scale),
        }
    }

    /// Where chunk `c` starts, in seconds.
    fn chunk_time(&self, c: usize) -> f64 {
        (c * self.per_chunk) as f64 * f64::from(self.step) / f64::from(self.scale)
    }

    fn sample_entry(&self) -> Vec<u8> {
        let mut e = vec![0u8; 6];
        e.extend_from_slice(&1u16.to_be_bytes());
        if let Some(a) = self.audio {
            e.extend_from_slice(&[0; 8]);
            for v in [a.channels, 16, 0, 0] {
                e.extend_from_slice(&v.to_be_bytes());
            }
            e.extend_from_slice(&(a.rate << 16).to_be_bytes());
            let mut dec = vec![0x40, 0x15, 0, 0x18, 0];
            dec.extend_from_slice(&words(&[a.bitrate, a.bitrate]));
            dec.extend_from_slice(&descriptor(5, &a.config));
            let mut es = vec![0, 0, 0];
            es.extend_from_slice(&descriptor(4, &dec));
            es.extend_from_slice(&descriptor(6, &[2]));
            e.extend_from_slice(&full(b"esds", 0, 0, &descriptor(3, &es)));
            return atom(b"mp4a", &e);
        }
        let v = self.video.expect("a track is sound or pictures");
        e.extend_from_slice(&[0; 16]);
        e.extend_from_slice(&v.width.to_be_bytes());
        e.extend_from_slice(&v.height.to_be_bytes());
        e.extend_from_slice(&words(&[0x0048_0000, 0x0048_0000, 0]));
        e.extend_from_slice(&1u16.to_be_bytes());
        e.extend_from_slice(&[0; 32]);
        e.extend_from_slice(&[0, 0x18, 0xff, 0xff]);
        let mut c = vec![1];
        c.extend_from_slice(&v.sps[1..4]);
        c.extend_from_slice(&[0xff, 0xe1]);
        c.extend_from_slice(&(v.sps.len() as u16).to_be_bytes());
        c.extend_from_slice(&v.sps);
        c.push(1);
        c.extend_from_slice(&(v.pps.len() as u16).to_be_bytes());
        c.extend_from_slice(&v.pps);
        e.extend_from_slice(&atom(b"avcC", &c));
        // BT.709, as high definition pictures are; studio range.
        e.extend_from_slice(&atom(b"colr", &[b'n', b'c', b'l', b'x', 0, 1, 0, 1, 0, 1, 0]));
        atom(b"avc1", &e)
    }

    fn index(&self, id: u32, offsets: &[u32]) -> Vec<u8> {
        let n = self.samples.len() as u32;
        let movie_len = (self.seconds() * f64::from(MOVIE_RATE)).round() as u32;
        let mut tkhd = words(&[0, 0, id, 0, movie_len, 0, 0, 0]);
        tkhd.extend_from_slice(&(if self.audio.is_some() { 0x100u16 } else { 0 }).to_be_bytes());
        tkhd.extend_from_slice(&[0, 0]);
        tkhd.extend_from_slice(&words(&UNITY));
        let (w, h) = self.video.map_or((0, 0), |v| (u32::from(v.width) << 16, u32::from(v.height) << 16));
        tkhd.extend_from_slice(&words(&[w, h]));
        let mut trak = full(b"tkhd", 0, 3, &tkhd);
        let priming = self.audio.map_or(0, |a| a.priming);
        trak.extend_from_slice(&atom(b"edts", &full(b"elst", 0, 0, &words(&[1, movie_len, priming, 0x10000]))));

        let mut mdia = full(b"mdhd", 0, 0, &words(&[0, 0, self.scale, n * self.step, 0x55c4_0000]));
        let (kind, name): (&[u8; 4], &[u8]) = if self.audio.is_some() { (b"soun", b"Sound\0") } else { (b"vide", b"Video\0") };
        let mut hdlr = vec![0; 4];
        hdlr.extend_from_slice(kind);
        hdlr.extend_from_slice(&[0; 12]);
        hdlr.extend_from_slice(name);
        mdia.extend_from_slice(&full(b"hdlr", 0, 0, &hdlr));
        let mut minf = if self.audio.is_some() { full(b"smhd", 0, 0, &[0; 4]) } else { full(b"vmhd", 0, 1, &[0; 8]) };
        let mut dref = words(&[1]);
        dref.extend_from_slice(&full(b"url ", 0, 1, &[]));
        minf.extend_from_slice(&atom(b"dinf", &full(b"dref", 0, 0, &dref)));

        let mut stsd = words(&[1]);
        stsd.extend_from_slice(&self.sample_entry());
        let mut stbl = full(b"stsd", 0, 0, &stsd);
        stbl.extend_from_slice(&full(b"stts", 0, 0, &words(&[1, n, self.step])));
        if let Some(v) = self.video {
            let keys: Vec<u32> = v.pictures.iter().zip(1..).filter(|(p, _)| p.1).map(|(_, i)| i).collect();
            stbl.extend_from_slice(&full(b"stss", 0, 0, &[words(&[keys.len() as u32]), words(&keys)].concat()));
        }
        let per = self.per_chunk as u32;
        let (whole, rest) = (n / per, n % per);
        let mut runs = Vec::new();
        if whole > 0 {
            runs.extend([1, per, 1]);
        }
        if rest > 0 {
            runs.extend([whole + 1, rest, 1]);
        }
        stbl.extend_from_slice(&full(b"stsc", 0, 0, &[words(&[runs.len() as u32 / 3]), words(&runs)].concat()));
        let sizes: Vec<u32> = self.samples.iter().map(|s| s.len() as u32).collect();
        stbl.extend_from_slice(&full(b"stsz", 0, 0, &[words(&[0, n]), words(&sizes)].concat()));
        stbl.extend_from_slice(&full(b"stco", 0, 0, &[words(&[offsets.len() as u32]), words(offsets)].concat()));
        minf.extend_from_slice(&atom(b"stbl", &stbl));
        mdia.extend_from_slice(&atom(b"minf", &minf));
        trak.extend_from_slice(&atom(b"mdia", &mdia));
        atom(b"trak", &trak)
    }
}

/// The file with `audio` and, before it, `video`.
pub fn write(audio: Option<&Audio>, video: Option<&Video>) -> Result<Vec<u8>, String> {
    let mut tracks = Vec::new();
    if let Some(v) = video {
        let samples = v.pictures.iter().map(|p| p.0.as_slice()).collect();
        tracks.push(Track { audio: None, video, samples, scale: v.rate.0, step: v.rate.1, per_chunk: (v.rate.0 / v.rate.1 / 2).max(1) as usize });
    }
    if let Some(a) = audio {
        let samples = a.units.iter().map(Vec::as_slice).collect();
        tracks.push(Track { audio, video: None, samples, scale: a.rate, step: UNIT, per_chunk: (a.rate / UNIT / 2).max(1) as usize });
    }
    if tracks.iter().any(|t| t.samples.is_empty()) || tracks.is_empty() {
        return Err("there is nothing to write".into());
    }
    let mut chunks: Vec<(usize, usize)> = Vec::new();
    for (t, track) in tracks.iter().enumerate() {
        chunks.extend((0..track.samples.len().div_ceil(track.per_chunk)).map(|c| (t, c)));
    }
    chunks.sort_by(|a, b| tracks[a.0].chunk_time(a.1).total_cmp(&tracks[b.0].chunk_time(b.1)).then(a.0.cmp(&b.0)));
    let chunk = |&(t, c): &(usize, usize)| {
        let track = &tracks[t];
        &track.samples[c * track.per_chunk..((c + 1) * track.per_chunk).min(track.samples.len())]
    };
    let media: u64 = tracks.iter().flat_map(|t| &t.samples).map(|s| s.len() as u64).sum();
    if media > u64::from(u32::MAX) - (1 << 26) {
        return Err("too long for an MP4 file".into());
    }

    let brand: &[u8] = if video.is_some() { b"isom\0\0\x02\0isomiso2avc1mp41" } else { b"M4A \0\0\0\0M4A mp42isom" };
    let ftyp = atom(b"ftyp", brand);
    let moov = |start: u32| {
        let mut offsets: Vec<Vec<u32>> = vec![Vec::new(); tracks.len()];
        let mut at = start;
        // A track's own chunks come in order.
        for k in &chunks {
            offsets[k.0].push(at);
            at += chunk(k).iter().map(|s| s.len() as u32).sum::<u32>();
        }
        let len = tracks.iter().map(Track::seconds).fold(0.0, f64::max);
        let mut mvhd = words(&[0, 0, MOVIE_RATE, (len * f64::from(MOVIE_RATE)).round() as u32, 0x10000]);
        mvhd.extend_from_slice(&[1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        mvhd.extend_from_slice(&words(&UNITY));
        mvhd.extend_from_slice(&[0; 24]);
        mvhd.extend_from_slice(&words(&[tracks.len() as u32 + 1]));
        let mut b = full(b"mvhd", 0, 0, &mvhd);
        for (i, t) in tracks.iter().enumerate() {
            b.extend_from_slice(&t.index(i as u32 + 1, &offsets[i]));
        }
        atom(b"moov", &b)
    };
    // The index is as long whatever the offsets in it.
    let start = (ftyp.len() + moov(0).len() + 8) as u32;
    let mut out = ftyp;
    out.reserve(start as usize + media as usize);
    out.extend_from_slice(&moov(start));
    out.extend_from_slice(&(media as u32 + 8).to_be_bytes());
    out.extend_from_slice(b"mdat");
    for k in &chunks {
        chunk(k).iter().for_each(|s| out.extend_from_slice(s));
    }
    Ok(out)
}
