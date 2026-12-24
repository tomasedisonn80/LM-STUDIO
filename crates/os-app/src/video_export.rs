// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! FILE ▸ Export video...: the song as an MP4 with visuals that follow the sound, a title and an artist, for sites that
//! only take video. The song renders to a temporary WAV first; then a thread draws the pictures from it and writes them
//! as H.264 with the sound as AAC. FL opens its video plug-in's wizard here; the visuals are Lemon Studio's own.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use os_theme::Color;
use os_ui::{Canvas, Font, Rect};

use crate::app::App;
use crate::dialog::{spans, Kind, Then};
use crate::filedlg::{FileDlg, Mode};
use crate::sheet::{Purpose, Row, Sheet};

pub const LABEL: &str = "Export video...";
const TITLE: &str = "Export video";

const LOOKS: [&str; 4] = ["Bars", "Ring", "Waveform", "Scope"];
/// Name, the colours at the top and the bottom of the background, and the visuals' two colours.
const COLORS: [(&str, u32, u32, u32, u32); 5] = [
    ("Lemon", 0x1c1d14, 0x0c0d09, 0xf6d743, 0x9bd04a),
    ("Ocean", 0x0d1b2e, 0x050a14, 0x3fd0e8, 0x4a7bf0),
    ("Ember", 0x2a1210, 0x100605, 0xff8a3c, 0xf0436a),
    ("Violet", 0x1d1330, 0x0a0614, 0xb58bff, 0xff7ac8),
    ("Paper", 0xf6f3ea, 0xe4dfd0, 0x2a2a28, 0x8a8678),
];
/// Name, width, height.
const SIZES: [(&str, usize, usize); 4] =
    [("1920 x 1080 (wide)", 1920, 1080), ("1280 x 720 (wide)", 1280, 720), ("1080 x 1080 (square)", 1080, 1080), ("1080 x 1920 (tall)", 1080, 1920)];
const RATES: [u32; 2] = [30, 60];
/// The drawing's shorter side, whatever the pixels.
const SIDE: f32 = 720.0;

/// What the video shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Spec {
    pub title: String,
    pub artist: String,
    look: usize,
    colors: usize,
    pub width: usize,
    pub height: usize,
    pub fps: u32,
    /// A line for how far the song is.
    progress: bool,
}

/// FILE ▸ Export video...
pub fn open(app: &mut App) {
    let s = &app.state;
    if !s.session.project.arrangement().is_some_and(|a| !a.clips.is_empty()) {
        return app.tell(Kind::Warning, TITLE, spans(&["Nothing to export: the arranger is empty."]));
    }
    let kept = |k: &str| s.session.settings.get(k).and_then(|v| v.trim().parse().ok()).unwrap_or(0usize);
    let info = &s.session.project.info;
    let title = info.title.clone().filter(|t| !t.trim().is_empty()).unwrap_or_else(|| crate::backup::project_name(s.session.path.as_deref()));
    let rows = vec![
        Row::text("title", "Title", "The large text", &title),
        Row::text("artist", "Artist", "The small text", info.author.as_deref().unwrap_or_default()),
        Row::choice("look", "Visuals", "What moves with the sound", LOOKS, kept("video_look").min(LOOKS.len() - 1)),
        Row::choice("colors", "Colors", "The background and the visuals", COLORS.map(|c| c.0), kept("video_colors").min(COLORS.len() - 1)),
        Row::choice("size", "Size", "The picture's size in pixels", SIZES.map(|c| c.0), kept("video_size").min(SIZES.len() - 1)),
        Row::choice("fps", "Frame rate", "Pictures a second (60: smoother, and twice the time to write)", RATES.map(|r| format!("{r} fps")), kept("video_fps").min(1)),
        Row::check("progress", "Progress line", "A line along the bottom for how far the song is", true),
    ];
    let mut sheet = Sheet::single(TITLE, Purpose::Video, rows);
    sheet.accept = "Export...";
    app.open_sheet(sheet);
}

/// The sheet was accepted: where to.
pub fn accept(app: &mut App, s: &Sheet) {
    for (key, setting) in [("look", "video_look"), ("colors", "video_colors"), ("size", "video_size"), ("fps", "video_fps")] {
        app.state.session.settings.write(setting, &s.pick(key).to_string());
    }
    let (_, width, height) = SIZES[s.pick("size").min(SIZES.len() - 1)];
    let spec = Spec {
        title: s.text("title").trim().into(),
        artist: s.text("artist").trim().into(),
        look: s.pick("look"),
        colors: s.pick("colors"),
        width,
        height,
        fps: RATES[s.pick("fps").min(1)],
        progress: s.check("progress"),
    };
    let path = app.state.session.path.clone();
    let name = format!("{}.mp4", crate::backup::project_name(path.as_deref()));
    let dlg = FileDlg::new(Mode::Save, TITLE, "video", Then::ExportVideo(Box::new(spec)))
        .filter("MP4 video", &["mp4"])
        .start(path.as_deref().and_then(Path::parent))
        .name(&name);
    app.file_dialog(dlg);
}

/// The file was chosen: the song renders (`rendered` goes on).
pub fn start(app: &mut App, spec: Spec, target: PathBuf) {
    if app.loading() {
        return;
    }
    let target = if target.extension().is_some_and(|e| e.eq_ignore_ascii_case("mp4")) { target } else { PathBuf::from(format!("{}.mp4", target.display())) };
    let dir = match tempfile::Builder::new().prefix("lemon-video-").tempdir() {
        Ok(d) => d,
        Err(e) => {
            app.state.message = Some(format!("Export video failed: {e}"));
            return;
        }
    };
    let mut job = crate::pattern_render_ui::job(&app.state, dir.path(), "song");
    job.options.master_fx = true;
    app.start_export(job, true);
    if app.state.session.export.is_some() {
        app.playlist_render = Some(crate::playlist::Render::Video(Box::new(Pending { spec, target, dir })));
    }
}

#[derive(Debug)]
/// A video whose sound is being rendered, into `dir`.
pub struct Pending {
    spec: Spec,
    target: PathBuf,
    dir: tempfile::TempDir,
}

/// The sound is there: the pictures are drawn on a thread.
pub fn rendered(app: &mut App, p: Pending, wav: PathBuf) {
    let stop = Arc::new(AtomicBool::new(false));
    let (flag, target) = (stop.clone(), p.target.clone());
    crate::zipped_ui::run(app, crate::zipped::Job::Video, &target, Some(stop), move |done, total| {
        let Pending { spec, target, dir } = p;
        let sound = os_engine::sample::load(&wav).map_err(|e| e.to_string())?;
        let (left, right) = sound.to_stereo_f32();
        let bytes = make(&spec, &left, &right, sound.rate, done, total, &flag)?;
        drop(dir);
        os_session::replace_file::replace(&target, &bytes).map_err(|e| e.to_string())?;
        Ok(crate::zipped::Done::Video(target))
    });
}

// --- The pictures ---

const FFT: usize = 4096;
const BANDS: usize = 64;

/// What the visuals follow: the bands' levels, falling slowly, and the sound around the moment drawn.
struct Follow<'a> {
    left: &'a [f32],
    right: &'a [f32],
    rate: u32,
    fft: Arc<dyn rustfft::Fft<f32>>,
    buf: Vec<rustfft::num_complex::Complex<f32>>,
    bands: [f32; BANDS],
    /// The low end's level, for things that pulse.
    beat: f32,
}

impl<'a> Follow<'a> {
    fn new(left: &'a [f32], right: &'a [f32], rate: u32) -> Self {
        let fft = rustfft::FftPlanner::new().plan_fft_forward(FFT);
        Follow { left, right, rate, fft, buf: vec![Default::default(); FFT], bands: [0.0; BANDS], beat: 0.0 }
    }

    fn at(side: &[f32], i: i64) -> f32 {
        usize::try_from(i).ok().and_then(|i| side.get(i)).copied().unwrap_or(0.0)
    }

    /// Moves on to frame `mid` of the sound, `dt` seconds after the last.
    fn go(&mut self, mid: i64, dt: f32) {
        for (i, b) in self.buf.iter_mut().enumerate() {
            let k = mid - FFT as i64 / 2 + i as i64;
            let w = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / FFT as f32).cos();
            b.re = (Self::at(self.left, k) + Self::at(self.right, k)) * 0.5 * w;
            b.im = 0.0;
        }
        self.fft.process(&mut self.buf);
        let hz = self.rate as f32 / FFT as f32;
        let edge = |b: usize| 35.0 * (16_000.0f32 / 35.0).powf(b as f32 / BANDS as f32) / hz;
        for b in 0..BANDS {
            let (a, z) = (edge(b), edge(b + 1));
            let bins = a as usize..(z.ceil() as usize).clamp(a as usize + 1, FFT / 2);
            let peak = self.buf[bins].iter().map(|c| c.norm()).fold(0.0, f32::max) * 4.0 / FFT as f32;
            // Music falls off towards the highs; the tilt evens the picture out.
            let db = 20.0 * peak.max(1e-6).log10() + 18.0 * b as f32 / BANDS as f32;
            let level = ((db + 60.0) / 60.0).clamp(0.0, 1.0);
            self.bands[b] = level.max(self.bands[b] - 1.8 * dt);
        }
        let low = self.bands[..BANDS / 6].iter().sum::<f32>() / (BANDS / 6) as f32;
        self.beat = low.max(self.beat - 2.5 * dt);
    }
}

fn color(hex: u32) -> Color {
    Color::rgb(hex)
}

/// One picture on `c`, which is `w` by `h` in the drawing's units; `part`: how far the song is.
fn draw(c: &mut Canvas, spec: &Spec, f: &Follow, mid: i64, part: f32) {
    let (w, h) = c.size();
    let (_, top, bottom, one, two) = COLORS[spec.colors.min(COLORS.len() - 1)];
    let (one, two) = (color(one), color(two));
    c.fill_rect_gradient(Rect::new(0.0, 0.0, w, h), color(top), color(bottom), 0.0);
    let ink = if spec.colors == 4 { color(0x2a2a28) } else { color(0xffffff) };
    let margin = 56.0;
    // The visuals' place: over the text.
    let area = Rect::new(margin, margin, w - 2.0 * margin, h - 2.0 * margin - 120.0);
    match spec.look {
        0 => {
            let step = area.w / BANDS as f32;
            for (i, &v) in f.bands.iter().enumerate() {
                let tall = (area.h * 0.9 * v).max(4.0);
                let bar = Rect::new(area.x + i as f32 * step + step * 0.15, area.bottom() - tall, step * 0.7, tall);
                c.fill_rrect(bar, (step * 0.2).min(tall / 2.0), one.mix(two, i as f32 / BANDS as f32));
            }
        }
        1 => {
            let r = area.w.min(area.h) * (0.24 + 0.03 * f.beat);
            // Both halves the same, the lows at the top.
            for i in 0..BANDS * 2 {
                let b = if i < BANDS { i } else { 2 * BANDS - 1 - i };
                let a = (i as f32 + 0.5) / (2 * BANDS) as f32 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
                let out = r + 8.0 + area.w.min(area.h) * 0.22 * f.bands[b];
                let (x, y) = (a.cos(), a.sin());
                c.line(area.cx() + x * (r + 4.0), area.cy() + y * (r + 4.0), area.cx() + x * out, area.cy() + y * out, 5.0, one.mix(two, b as f32 / BANDS as f32));
            }
            c.fill_circle(area.cx(), area.cy(), r - 6.0, one.with_alpha((30.0 + 90.0 * f.beat) as u8));
            c.stroke_circle(area.cx(), area.cy(), r - 6.0, 3.0, one);
        }
        2 => {
            let n = 480;
            let span = i64::from(f.rate) / 25;
            for (side, y, col) in [(f.left, 0.3, one), (f.right, 0.7, two)] {
                let pts: Vec<(f32, f32)> = (0..n)
                    .map(|i| {
                        let v = Follow::at(side, mid + span * (i as i64 - n as i64 / 2) / n as i64).clamp(-1.0, 1.0);
                        // The ends rest.
                        let k = (std::f32::consts::PI * i as f32 / (n - 1) as f32).sin();
                        (area.x + area.w * i as f32 / (n - 1) as f32, area.y + area.h * (y - 0.26 * v * k))
                    })
                    .collect();
                c.polyline(&pts, 4.0, col);
            }
        }
        _ => {
            // The sound's sides against each other: mono stands upright, wide sound spreads.
            let r = area.w.min(area.h) * 0.62;
            let n = i64::from(f.rate) / 30;
            let mut last: Option<(f32, f32)> = None;
            for i in (0..n).step_by(3) {
                let k = mid - n / 2 + i;
                let (l, rr) = (Follow::at(f.left, k), Follow::at(f.right, k));
                let p = (area.cx() + ((rr - l) * r).clamp(-area.w / 2.0, area.w / 2.0), area.cy() - ((l + rr) * 0.5 * r).clamp(-area.h / 2.0, area.h / 2.0));
                if let Some(q) = last {
                    c.line(q.0, q.1, p.0, p.1, 2.5, one.mix(two, i as f32 / n as f32).with_alpha(170));
                }
                last = Some(p);
            }
        }
    }
    let text_w = w - 2.0 * margin;
    if !spec.title.is_empty() {
        let font = c.fit_font(Font::new(48).bold(), &spec.title, text_w);
        c.text_center(font, Rect::new(margin, h - 160.0, text_w, 60.0), ink, &spec.title);
    }
    if !spec.artist.is_empty() {
        let font = c.fit_font(Font::new(28), &spec.artist, text_w);
        c.text_center(font, Rect::new(margin, h - 98.0, text_w, 36.0), ink.with_alpha(180), &spec.artist);
    }
    if spec.progress {
        let line = Rect::new(margin, h - 36.0, text_w, 6.0);
        c.fill_rrect(line, 3.0, ink.with_alpha(45));
        c.fill_rrect(Rect::new(line.x, line.y, (line.w * part).max(6.0), line.h), 3.0, one);
    }
}

/// RGBA pixels as BT.709 studio-range luma and chroma, the chroma at half size.
fn to_yuv(rgba: &[u8], w: usize, out: &mut rusty_h264_common::YuvFrame) {
    let px = |x: usize, y: usize| {
        let p = &rgba[(y * w + x) * 4..][..3];
        (i32::from(p[0]), i32::from(p[1]), i32::from(p[2]))
    };
    for (row, y) in out.y.chunks_exact_mut(w).zip(0..) {
        for (v, x) in row.iter_mut().zip(0..) {
            let (r, g, b) = px(x, y);
            *v = (16 + ((11966 * r + 40254 * g + 4064 * b + 32768) >> 16)) as u8;
        }
    }
    let cw = w / 2;
    for y in 0..out.height / 2 {
        for x in 0..cw {
            let (mut r, mut g, mut b) = (0, 0, 0);
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let p = px(2 * x + dx, 2 * y + dy);
                (r, g, b) = (r + p.0, g + p.1, b + p.2);
            }
            out.u[y * cw + x] = (128 + ((-6596 * r - 22189 * g + 28784 * b + 131_072) >> 18)) as u8;
            out.v[y * cw + x] = (128 + ((28784 * r - 26145 * g - 2639 * b + 131_072) >> 18)) as u8;
        }
    }
}

/// The NAL units in an Annex B stream.
fn nals(b: &[u8]) -> Vec<&[u8]> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= b.len() {
        if b[i..i + 3] == [0, 0, 1] {
            starts.push(i + 3);
            i += 3;
        } else {
            i += 1;
        }
    }
    (0..starts.len())
        .map(|k| {
            let end = starts.get(k + 1).map_or(b.len(), |n| n - 3);
            let mut n = &b[starts[k]..end];
            while n.last() == Some(&0) {
                n = &n[..n.len() - 1];
            }
            n
        })
        .filter(|n| !n.is_empty())
        .collect()
}

/// Adds the pictures in `stream` to `v`.
fn collect(stream: &[u8], v: &mut crate::mp4::Video) {
    for n in nals(stream) {
        match n[0] & 31 {
            7 => v.sps = n.to_vec(),
            8 => v.pps = n.to_vec(),
            kind @ (1 | 5) => {
                // A slice that starts at the first block starts a picture.
                if n.get(1).is_some_and(|b| b & 0x80 != 0) || v.pictures.is_empty() {
                    v.pictures.push((Vec::new(), kind == 5));
                }
                let p = &mut v.pictures.last_mut().expect("one was just added").0;
                p.extend_from_slice(&(n.len() as u32).to_be_bytes());
                p.extend_from_slice(n);
            }
            _ => {}
        }
    }
}

/// The MP4 of `spec` over the sound.
fn make(spec: &Spec, left: &[f32], right: &[f32], rate: u32, done: &AtomicU64, total: &AtomicU64, stop: &AtomicBool) -> Result<Vec<u8>, String> {
    use rusty_h264_encoder::{Encoder, EncoderConfig, Preset};
    let (w, h, fps) = (spec.width, spec.height, spec.fps);
    let len = left.len().min(right.len());
    let frames = (len as u64 * u64::from(fps)).div_ceil(u64::from(rate)).max(1);
    total.store(frames, Ordering::Relaxed);
    let mut cfg = EncoderConfig::new(w, h);
    cfg.level_idc = if fps > 30 { 42 } else { 40 };
    cfg.gop_size = fps * 4;
    cfg.framerate = fps as f32;
    // About 8 Mbit/s for 1080p at 30, as the video sites advise.
    cfg.bitrate = (w * h) as u32 * 4 * if fps > 30 { 3 } else { 2 } / 2;
    cfg.preset = Preset::Fast;
    let mut enc = Encoder::new(cfg).map_err(|e| format!("H.264: {e:?}"))?;
    let mut video = crate::mp4::Video { width: w as u16, height: h as u16, rate: (fps, 1), sps: Vec::new(), pps: Vec::new(), pictures: Vec::new() };
    let mut canvas = Canvas::new(w as u32, h as u32, w.min(h) as f32 / SIDE)?;
    let mut yuv = rusty_h264_common::YuvFrame::black(w, h);
    let mut follow = Follow::new(left, right, rate);
    for i in 0..frames {
        if stop.load(Ordering::Relaxed) {
            return Err(crate::export::CANCELLED.into());
        }
        let mid = (i * u64::from(rate) / u64::from(fps)) as i64;
        follow.go(mid, 1.0 / fps as f32);
        canvas.begin_frame(None);
        draw(&mut canvas, spec, &follow, mid, i as f32 / frames as f32);
        to_yuv(canvas.pixmap.data(), w, &mut yuv);
        collect(&enc.encode(&yuv), &mut video);
        done.store(i + 1, Ordering::Relaxed);
    }
    collect(&enc.flush(), &mut video);
    if video.pictures.len() as u64 != frames {
        return Err(format!("H.264: {} pictures of {frames} came out", video.pictures.len()));
    }
    let mix: Vec<f32> = left.iter().zip(right).flat_map(|(l, r)| [*l, *r]).collect();
    let sound = crate::export::aac(&mix, 2, rate, 256, 64)?;
    crate::mp4::write(Some(&sound), Some(&video))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(look: usize, width: usize, height: usize) -> Spec {
        Spec { title: "Song title".into(), artist: "Artist".into(), look, colors: look, width, height, fps: 30, progress: true }
    }

    fn sound(secs: f32) -> (Vec<f32>, Vec<f32>) {
        let n = (44_100.0 * secs) as usize;
        let tone = |i: usize, hz: f32| (i as f32 * hz * std::f32::consts::TAU / 44_100.0).sin();
        let kick = |i: usize| (-((i % 22_050) as f32) / 3000.0).exp() * tone(i % 22_050, 60.0);
        ((0..n).map(|i| 0.5 * kick(i) + 0.2 * tone(i, 440.0) + 0.05 * tone(i, 3000.0)).collect(), (0..n).map(|i| 0.5 * kick(i) + 0.2 * tone(i, 554.0)).collect())
    }

    /// The file holds a picture for each 30th of a second and the sound, which reads back. `OS_VIDEO_OUT=<folder>` keeps
    /// one of each look at its full size.
    #[test]
    fn writes_pictures_and_sound() {
        let (l, r) = sound(1.0);
        let (done, total) = Default::default();
        let stop = AtomicBool::new(false);
        let bytes = make(&spec(0, 320, 180), &l, &r, 44_100, &done, &total, &stop).unwrap();
        assert_eq!((done.into_inner(), total.into_inner()), (30, 30));
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.m4a");
        std::fs::write(&file, &bytes).unwrap();
        let back = os_engine::sample::load(&file).unwrap();
        assert!((44_100..44_100 + 4096).contains(&back.frames()), "{}", back.frames());
        stop.store(true, Ordering::Relaxed);
        assert_eq!(make(&spec(0, 320, 180), &l, &r, 44_100, &Default::default(), &Default::default(), &stop).unwrap_err(), crate::export::CANCELLED);
        if let Some(out) = std::env::var_os("OS_VIDEO_OUT") {
            let (l, r) = sound(3.0);
            for (look, name) in LOOKS.iter().enumerate() {
                let (_, w, h) = SIZES[look];
                let start = std::time::Instant::now();
                let bytes = make(&spec(look, w, h), &l, &r, 44_100, &Default::default(), &Default::default(), &AtomicBool::new(false)).unwrap();
                eprintln!("{name} {w}x{h}: {:.1} s for 3 s", start.elapsed().as_secs_f32());
                std::fs::write(Path::new(&out).join(format!("{name}.mp4")), bytes).unwrap();
            }
        }
    }

    #[test]
    fn colors_become_studio_range_yuv() {
        let mut f = rusty_h264_common::YuvFrame::black(2, 2);
        for (rgb, yuv) in [([255, 255, 255], [235, 128, 128]), ([0, 0, 0], [16, 128, 128]), ([255, 0, 0], [63, 102, 240]), ([0, 0, 255], [32, 240, 118])] {
            let px: Vec<u8> = [rgb[0], rgb[1], rgb[2], 255].repeat(4);
            to_yuv(&px, 2, &mut f);
            for (got, want) in [f.y[0], f.u[0], f.v[0]].iter().zip(yuv) {
                assert!(got.abs_diff(want) <= 1, "{rgb:?}: {:?} for {yuv:?}", [f.y[0], f.u[0], f.v[0]]);
            }
        }
    }

    #[test]
    fn an_empty_song_has_no_video() {
        let mut app = App::new(None);
        app.state.session.project = crate::locked::Locked::new(crate::projects::test_project());
        open(&mut app);
        assert!(app.sheet().is_none(), "a warning instead");
        app.state.dialogs.clear();
        crate::edit::playlist::place_in(&mut app.state.session, os_model::ClipSource::Pattern(1), 0, 0, None);
        open(&mut app);
        assert_eq!(app.sheet().map(|s| s.title), Some(TITLE));
    }
}
