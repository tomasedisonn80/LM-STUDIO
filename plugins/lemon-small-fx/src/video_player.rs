// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Video Player: shows a video in time with the song and adds its sound to the track, in the manner of Fruity
//! Video Player. The pictures come from `crate::video`.

use std::collections::HashMap;
use std::path::Path;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::Duration;

use nih_plug::prelude::*;
use os_engine::effects::knob::*;
use os_engine::sample::Sample;
use os_theme::Color;
use os_ui::kit::lemon::plug;
use os_ui::{Canvas, Font, Rect};

use crate::live::{Live, VALUES};
use crate::page::{described, Part};
use crate::planar::kind;
use crate::video::{rgb, Movie, Reel};
use crate::{Control, Sound};

const KNOBS: [Knob; 8] = [
    switch("link", "Follow the song", "LINK", 1),
    switch("loop", "Loop", "LOOP", 0),
    switch("play", "Play (when not following the song)", "PLAY", 0),
    knob("start", "Song time the video starts at", "START", (-600_000, 600_000), 0, Unit::Linear(0.001, 3, " s")),
    switch("audio", "Sound", "SOUND", 1),
    percent("level", "Sound level", "LEVEL", 1000),
    choice("time", "Time shown", "TIME", &["Milliseconds", "SMPTE"], 0),
    choice("aspect", "Picture", "PICTURE", &["Fill", "Keep shape"], 1),
];
const LINK: usize = 0;
const LOOP: usize = 1;
const PLAY: usize = 2;
const START: usize = 3;
const AUDIO: usize = 4;
const LEVEL: usize = 5;
const TIME: usize = 6;
const ASPECT: usize = 7;

described!(
    "Lemon Video Player", "VIDEO", "Lemon Studio's video player", KNOBS,
    page 676.0 [
        Part::Picture("VIDEO", "picture", 640.0, 384.0, picture), Part::Row,
        Part::Own("FILE", 656.0, 78.0, &[Control::File { id: "video", x0: 12.0, y0: 18.0, x1: 644.0, y1: 38.0, show: file_shown, edit: with_file }]), Part::Row,
        Part::Knobs("PLAYBACK", 4), Part::Knobs("SOUND", 2), Part::Knobs("SHOW", 2),
    ],
    sound |rate, v| Box::new(Player::new(rate, v)),
    with { rings: true }
);

kind!(LemonVideoPlayer, VideoPlayerKind, "lemon-video-player", b"LemonStudioVideo", [Utility], Tools,
    const USES_TRANSPORT: bool = true;
);

/// Where the file's path starts: after the version and the settings.
const AT: usize = 4 * (1 + KNOBS.len());

pub(crate) fn file(raw: &[u8]) -> String {
    raw.get(AT..).map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default()
}

pub(crate) fn with_file(raw: &[u8], path: &str) -> Vec<u8> {
    let mut b = raw.to_vec();
    b.resize(AT, 0);
    b.extend(path.trim().as_bytes());
    b
}

fn file_shown(raw: &[u8]) -> (String, String) {
    let path = file(raw);
    if path.is_empty() {
        return ("Open a video…".into(), "Click to open an MP4 or MOV file with H.264 video, right-click to type a path or clear it".into());
    }
    let name = Path::new(&path).file_name().map_or(path.clone(), |n| n.to_string_lossy().into_owned());
    (name, if Path::new(&path).is_file() { path } else { format!("Not found: {path}") })
}

/// What the sound needs of a file.
#[derive(Default)]
struct Opened {
    seconds: f64,
    sound: Option<Arc<Sample>>,
}

/// To the thread that opens files: a path and whether its sound is wanted, or a file to let go of there.
enum Job {
    Open(String, bool),
    Free(#[allow(dead_code)] Box<Opened>),
}

fn opened(path: &str, sound: bool) -> Opened {
    let path = Path::new(path);
    let sound = if sound { os_engine::sample::load_shared(path).ok() } else { None };
    let long = sound.as_ref().map_or(0.0, |s| s.frames() as f64 / f64::from(s.rate.max(1)));
    Opened { seconds: Movie::open(path).map_or(long, |m| m.seconds), sound }
}

struct Player {
    rate: f64,
    v: [i32; 8],
    path: String,
    asked: (String, bool),
    jobs: Sender<Job>,
    made: Receiver<Box<Opened>>,
    file: Option<Box<Opened>>,
    /// The place in the video in seconds, and whether it runs.
    at: f64,
    runs: bool,
    /// Rises and falls over a few milliseconds as the sound starts and stops.
    fade: f32,
}

impl Player {
    fn new(rate: u32, v: &[i32]) -> Player {
        let (jobs, todo) = channel::<Job>();
        let (done, made) = channel();
        std::thread::spawn(move || {
            while let Ok(first) = todo.recv() {
                // Only the newest file counts.
                let last = std::iter::once(first).chain(todo.try_iter()).filter_map(|j| if let Job::Open(p, s) = j { Some((p, s)) } else { None }).last();
                if last.is_some_and(|(p, s)| done.send(Box::new(opened(&p, s))).is_err()) {
                    return;
                }
            }
        });
        let mut p = Player { rate: rate.into(), v: [0; 8], path: String::new(), asked: (String::new(), false), jobs, made, file: None, at: 0.0, runs: false, fade: 0.0 };
        p.v.copy_from_slice(&v[..8]);
        p
    }

    /// Asks for the file when another is wanted, and takes it when it is open.
    fn refill(&mut self) {
        let sound = self.v[AUDIO] != 0;
        if self.asked.0 != self.path || self.asked.1 != sound {
            self.asked = (self.path.clone(), sound);
            let _ = self.jobs.send(Job::Open(self.path.clone(), sound));
        }
        while let Ok(f) = self.made.try_recv() {
            if let Some(old) = self.file.replace(f) {
                let _ = self.jobs.send(Job::Free(old));
            }
        }
    }

    /// A place in the video, going round when it loops.
    fn place(&self, at: f64) -> f64 {
        match &self.file {
            Some(f) if self.v[LOOP] != 0 && f.seconds > 0.0 && at >= 0.0 => at % f.seconds,
            _ => at,
        }
    }
}

impl Sound for Player {
    fn set(&mut self, v: &[i32]) {
        let was = self.v;
        self.v.copy_from_slice(&v[..8]);
        // Play starts over at the end.
        if was[PLAY] == 0 && self.v[PLAY] != 0 && self.v[LINK] == 0 && self.file.as_ref().is_some_and(|f| self.at >= f.seconds) {
            self.at = 0.0;
        }
    }
    fn set_state(&mut self, raw: &[u8]) {
        self.path = file(raw);
    }
    fn set_sample_rate(&mut self, rate: u32) {
        self.rate = rate.into();
    }
    fn reset(&mut self) {
        self.fade = 0.0;
        if self.v[LINK] == 0 {
            self.at = 0.0;
        }
    }
    fn is_quiet(&self) -> bool {
        // The picture has to follow the song in silence.
        false
    }
    fn follow_transport(&mut self, t: &Transport) {
        if self.v[LINK] != 0 {
            self.runs = t.playing;
            if let Some(s) = t.pos_seconds() {
                self.at = s - f64::from(self.v[START]) / 1000.0;
            }
        } else {
            self.runs = self.v[PLAY] != 0;
        }
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.refill();
        let n = left.len();
        let step = 1.0 / self.rate;
        let sound = self.file.as_ref().filter(|_| self.v[AUDIO] != 0).and_then(|f| f.sound.clone());
        let level = self.v[LEVEL] as f32 / 1000.0;
        let ramp = (1.0 / (0.004 * self.rate)) as f32;
        for (i, (l, r)) in left.iter_mut().zip(right).enumerate() {
            self.fade = if self.runs { (self.fade + ramp).min(1.0) } else { (self.fade - ramp).max(0.0) };
            let Some(s) = sound.as_ref().filter(|_| self.fade > 0.0) else { continue };
            let at = self.place(self.at + i as f64 * step) * f64::from(s.rate);
            if at < 0.0 || at >= s.frames() as f64 {
                continue;
            }
            let (k, x) = (at as usize, at.fract() as f32);
            let get = |k: usize| if k < s.frames() { s.frame(k) } else { (0.0, 0.0) };
            let (p, a, b, q) = (get(k.saturating_sub(1)), get(k), get(k + 1), get(k + 2));
            // Hermite's curve through the four frames around.
            let curve = |p: f32, a: f32, b: f32, q: f32| a + 0.5 * x * (b - p + x * (2.0 * p - 5.0 * a + 4.0 * b - q + x * (3.0 * (a - b) + q - p)));
            let g = level * self.fade;
            *l += g * curve(p.0, a.0, b.0, q.0);
            *r += g * curve(p.1, a.1, b.1, q.1);
        }
        if self.runs {
            self.at += n as f64 * step;
            if self.v[LINK] == 0 {
                self.at = self.place(self.at);
            }
        }
    }
    fn show(&self, values: &mut [f32; VALUES]) {
        values[0] = self.place(self.at) as f32;
    }
}

/// What the thread that decodes and the picture share.
#[derive(Default)]
struct Screen {
    want: Mutex<Option<f64>>,
    asked: Condvar,
    shown: Mutex<Shown>,
}

#[derive(Clone, Default)]
struct Shown {
    picture: Option<Arc<(usize, usize, Vec<u32>)>>,
    error: String,
    seconds: f64,
    fps: f64,
}

/// The screens open anywhere, by the editor and its file.
static SCREENS: Mutex<Option<HashMap<(usize, String), Weak<Screen>>>> = Mutex::new(None);

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The widest picture made: more than an editor shows.
const WIDEST: usize = 1280;

fn decode(path: &str, screen: &Screen) {
    let mut reel = match Reel::open(Path::new(path)) {
        Ok(r) => r,
        Err(e) => {
            lock(&screen.shown).error = e;
            return;
        }
    };
    {
        let mut s = lock(&screen.shown);
        (s.seconds, s.fps) = (reel.movie.seconds, reel.movie.fps);
    }
    let mut last = usize::MAX;
    loop {
        let mut want = lock(&screen.want);
        let at = loop {
            if let Some(at) = want.take() {
                break at;
            }
            let (w, over) = screen.asked.wait_timeout(want, Duration::from_secs(5)).unwrap_or_else(|e| e.into_inner());
            want = w;
            // Nobody looks any more.
            if over.timed_out() && want.is_none() {
                return;
            }
        };
        drop(want);
        match reel.at(at) {
            Some((k, _)) if k == last => {}
            Some((k, f)) => {
                last = k;
                let p = Arc::new(rgb(&f, reel.movie.hd, reel.movie.turned, WIDEST));
                lock(&screen.shown).picture = Some(p);
            }
            None => {
                last = usize::MAX;
                lock(&screen.shown).picture = None;
            }
        }
    }
}

/// The newest picture for a time of a file: asks for the right one and gives what is there.
fn look(editor: usize, path: &str, at: f64) -> Shown {
    let key = (editor, path.to_owned());
    let mut screens = lock(&SCREENS);
    let screens = screens.get_or_insert_default();
    let screen = screens.get(&key).and_then(Weak::upgrade).unwrap_or_else(|| {
        screens.retain(|k, w| k.0 != editor && w.strong_count() > 0);
        let s = Arc::new(Screen::default());
        screens.insert(key, Arc::downgrade(&s));
        let (s2, path) = (s.clone(), path.to_owned());
        std::thread::spawn(move || {
            decode(&path, &s2);
            // A file that does not open is tried again after a while.
            if !lock(&s2.shown).error.is_empty() {
                std::thread::sleep(Duration::from_secs(3));
            }
        });
        s
    });
    *lock(&screen.want) = Some(at);
    screen.asked.notify_one();
    let shown = lock(&screen.shown).clone();
    shown
}

/// Hours, minutes, seconds, then milliseconds or the picture's number in the second.
fn clock(at: f64, fps: Option<f64>) -> String {
    let (sign, ms) = (if at < -0.0005 { "-" } else { "" }, (at.abs() * 1000.0).round() as u64);
    let (h, m, s) = (ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60);
    match fps {
        None => format!("{sign}{h:02}:{m:02}:{s:02}.{:03}", ms % 1000),
        Some(fps) => format!("{sign}{h:02}:{m:02}:{s:02}:{:02}", ((ms % 1000) as f64 / 1000.0 * fps + 0.01) as u64),
    }
}

fn picture(c: &mut Canvas, r: Rect, v: &[i32], live: &Live) {
    let (screen, foot) = (Rect::new(r.x, r.y, r.w, r.h - 24.0), Rect::new(r.x, r.bottom() - 24.0, r.w, 24.0));
    c.fill_rect(screen, Color::rgb(0));
    let path = file(&live.raw);
    let at = f64::from(live.values[0]);
    let shown = if path.is_empty() { Shown::default() } else { look(Arc::as_ptr(&live.memory) as usize, &path, at) };
    if let Some(p) = &shown.picture {
        let (w, h) = (p.0 as f32, p.1 as f32);
        let k = (screen.w / w).min(screen.h / h);
        let to = if v[ASPECT] != 0 { Rect::new(screen.cx() - 0.5 * k * w, screen.cy() - 0.5 * k * h, k * w, k * h) } else { screen };
        c.push_clip(screen);
        c.image(to, p.0, p.1, &p.2);
        c.pop_clip();
    } else {
        let text = if path.is_empty() { "No video" } else { &shown.error };
        c.text_center(Font::new(13), screen, plug::DIM, text);
    }
    let fps = (v[TIME] != 0).then_some(shown.fps);
    let text = format!("{}  /  {}", clock(at, fps), clock(shown.seconds, fps));
    c.text_center(Font::new(13), foot, Color::rgb(0xd8d8d8), &text);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video::tests::FILE;

    fn player(v: [i32; 8]) -> Player {
        let mut p = Player::new(44100, &v);
        p.set_state(&with_file(&crate::params::default_state(SPEC), FILE));
        for _ in 0..500 {
            p.refill();
            if p.file.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(p.file.as_ref().unwrap().seconds > 1.9);
        p
    }

    fn run(p: &mut Player, frames: usize) -> Vec<f32> {
        p.runs = p.v[LINK] != 0 || p.v[PLAY] != 0;
        let (mut l, mut r) = (vec![0.0; frames], vec![0.0; frames]);
        p.process(&mut l, &mut r);
        l
    }

    fn first_heard(x: &[f32]) -> usize {
        x.iter().position(|v| v.abs() > 0.05).unwrap_or(usize::MAX)
    }

    #[test]
    fn the_sound_is_where_the_video_has_it() {
        // The tone starts half a second in.
        let mut p = player([0, 0, 1, 0, 1, 1000, 0, 1]);
        let x = run(&mut p, 44100);
        assert!((first_heard(&x) as i32 - 22050).abs() < 60, "{}", first_heard(&x));
        assert!((x[30000..].iter().fold(0.0f32, |m, v| m.max(v.abs())) - 0.5).abs() < 0.05);
        // From another place, and at half the level.
        (p.at, p.v[LEVEL]) = (0.4, 500);
        let x = run(&mut p, 44100);
        assert!((first_heard(&x) as i32 - 4410).abs() < 60);
        assert!((x[30000..].iter().fold(0.0f32, |m, v| m.max(v.abs())) - 0.25).abs() < 0.03);
        // Paused, and with no sound.
        p.v[PLAY] = 0;
        run(&mut p, 4410);
        let at = p.at;
        assert!(run(&mut p, 4410).iter().all(|v| *v == 0.0) && p.at == at);
        (p.v[PLAY], p.v[AUDIO], p.at) = (1, 0, 0.6);
        assert!(run(&mut p, 4410).iter().all(|v| *v == 0.0));
    }

    #[test]
    fn it_loops_or_ends() {
        let mut p = player([0, 0, 1, 0, 1, 1000, 0, 1]);
        p.at = 5.0;
        assert!(run(&mut p, 441).iter().all(|v| *v == 0.0));
        p.v[LOOP] = 1;
        let long = p.file.as_ref().unwrap().seconds;
        p.at = 2.0 * long + 0.3;
        let x = run(&mut p, 22050);
        assert!((first_heard(&x) as i32 - 8820).abs() < 60, "{}", first_heard(&x));
        assert!(p.at < long);
    }

    #[test]
    fn the_editor_gets_the_picture_of_the_time() {
        let color = |at: f64| {
            for _ in 0..400 {
                let s = look(7, FILE, at);
                std::thread::sleep(Duration::from_millis(5));
                if s.picture.is_some() && *lock(&SCREENS).as_ref().unwrap()[&(7, FILE.to_owned())].upgrade().unwrap().want.lock().unwrap() == None {
                    std::thread::sleep(Duration::from_millis(30));
                    let p = look(7, FILE, at).picture.unwrap();
                    return (p.2[96 * 20 + 20] >> 8 & 255) as i32;
                }
            }
            panic!("no picture");
        };
        let gray = |k: i32| 1192 * (30 + 4 * k - 16) / 1024;
        for k in [0, 30, 10, 11] {
            let got = color((f64::from(k) + 0.5) / 25.0);
            assert!((got - gray(k)).abs() <= 4, "{k}: {got} {}", gray(k));
        }
        for _ in 0..400 {
            let s = look(8, "/nowhere.mp4", 0.0);
            if !s.error.is_empty() {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("no error shown");
    }

    #[test]
    fn times_are_written() {
        assert_eq!(clock(3723.456, None), "01:02:03.456");
        assert_eq!(clock(1.52, Some(25.0)), "00:00:01:13");
        assert_eq!(clock(-0.5, None), "-00:00:00.500");
    }
}
