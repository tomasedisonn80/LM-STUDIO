// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Keyboard Lights: the lights of Razer Chroma keyboards, mice and the like follow the sound or the song, in the
//! manner of FL's Razer Chroma. The lights are set through the web interface that Razer Synapse opens on the same
//! computer, by Razer's public "Chroma SDK REST" documentation. No device was at hand to try it on.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nih_plug::prelude::*;
use os_engine::effects::knob::*;
use os_engine::effects::planar::Planar;
use os_engine::effects::spectrum::{between, levels};
use os_theme::Color;
use os_ui::{Canvas, Font, Rect};

use crate::live::Live;
use crate::page::{effect, Part};

const KNOBS: [Knob; 10] = [
    knob("amplitude", "Amplitude", "AMP", (0, 6), 3, Unit::Linear(1.0, 0, "")),
    choice("mode", "Mode", "MODE", &["Spectrum", "Level", "Metronome", "Plain", "Breathing", "Wave", "Typing piano"], 0),
    knob("decay", "Decay", "DECAY", (0, 100), 50, Unit::Linear(1.0, 0, "%")),
    choice("colors", "Color mode", "COLORS", &[
        "Green", "Red", "Blue", "Yellow", "Cyan", "Magenta", "White", "Orange", "Green to red", "Blue to red", "Blue to white", "Violet to yellow", "Cyan to pink",
        "Red to yellow", "Lemon to lime", "Rainbow",
    ], 8),
    switch("keyboard", "Keyboard", "KEYBOARD", 1),
    switch("link", "Chroma Link", "LINK", 0),
    switch("headset", "Headset", "HEADSET", 0),
    switch("mouse", "Mouse", "MOUSE", 0),
    switch("mat", "Mouse mat", "MAT", 0),
    switch("keypad", "Keypad", "KEYPAD", 0),
];
const DEVICES: usize = 4;

effect!(LemonKeyboardLights, KeyboardLightsKind, "lemon-keyboard-lights", b"LemonStudioKbdLt", [Utility], Tools,
    "Lemon Keyboard Lights", "KEYBOARD LIGHTS", "Lemon Studio's lights for Chroma devices", KNOBS,
    page 560.0 [
        Part::Picture("LIGHTS", "lights", 528.0, 156.0, lights), Part::Row,
        Part::Knobs("LOOK", 4), Part::Row, Part::Knobs("DEVICES", 6),
    ],
    sound Lights::new,
    with { rings: true },
    ports { const USES_TRANSPORT: bool = true; }
);

/// A keyboard's rows and columns in Razer's grid.
const ROWS: usize = 6;
const COLS: usize = 22;
type Grid = [[u32; COLS]; ROWS];

/// What the lights are worked out from.
#[derive(Clone, Copy, Default)]
struct Heard {
    bands: [f32; COLS],
    peaks: [f32; 2],
    /// Beats into the song while it plays, and seconds since the start.
    beats: Option<f32>,
    time: f32,
}

/// The colors a preset goes through from quiet to loud, 0xRRGGBB.
fn shade(preset: i32, x: f32) -> u32 {
    let (a, b) = match preset {
        0 => (0x00ff00, 0x00ff00),
        1 => (0xff0000, 0xff0000),
        2 => (0x0030ff, 0x0030ff),
        3 => (0xffe000, 0xffe000),
        4 => (0x00ffff, 0x00ffff),
        5 => (0xff00ff, 0xff00ff),
        6 => (0xffffff, 0xffffff),
        7 => (0xff6000, 0xff6000),
        8 => (0x00ff00, 0xff0000),
        9 => (0x0030ff, 0xff0000),
        10 => (0x0030ff, 0xffffff),
        11 => (0x8000ff, 0xffe000),
        12 => (0x00ffff, 0xff40a0),
        13 => (0xff0000, 0xffe000),
        14 => (0xffe000, 0x80ff00),
        _ => {
            let part = |o: f32| (255.0 * (((x + o).fract() * 6.0 - 3.0).abs() - 1.0).clamp(0.0, 1.0)) as u32;
            return part(0.0) << 16 | part(2.0 / 3.0) << 8 | part(1.0 / 3.0);
        }
    };
    let part = |s: u32| {
        let (p, q) = ((a >> s & 255) as f32, (b >> s & 255) as f32);
        ((p + (q - p) * x.clamp(0.0, 1.0)) as u32) << s
    };
    part(16) | part(8) | part(0)
}

fn dimmed(col: u32, x: f32) -> u32 {
    let part = |s: u32| (((col >> s & 255) as f32 * x.clamp(0.0, 1.0)) as u32) << s;
    part(16) | part(8) | part(0)
}

/// The white and the black keys of the typing piano: row and column of Z, S, X and so on, two octaves.
const WHITE: [(usize, usize); 17] = [
    (4, 3), (4, 4), (4, 5), (4, 6), (4, 7), (4, 8), (4, 9), (2, 2), (2, 3), (2, 4), (2, 5), (2, 6), (2, 7), (2, 8), (2, 9), (2, 10), (2, 11),
];
const BLACK: [(usize, usize); 12] = [(3, 3), (3, 4), (3, 6), (3, 7), (3, 8), (1, 3), (1, 4), (1, 6), (1, 7), (1, 8), (1, 10), (1, 11)];

/// The color of every light.
fn paint(v: &[i32], h: &Heard) -> Grid {
    let mut g = [[0; COLS]; ROWS];
    let gain = v[0].clamp(0, 6) as f32 / 3.0;
    let preset = v[3];
    let cell = |g: &mut Grid, f: &dyn Fn(usize, usize) -> u32| {
        for (r, row) in g.iter_mut().enumerate() {
            for (k, c) in row.iter_mut().enumerate() {
                *c = f(r, k);
            }
        }
    };
    match v[1] {
        0 => cell(&mut g, &|r, k| {
            let up = (ROWS - 1 - r) as f32 / (ROWS - 1) as f32;
            if h.bands[k] * gain * ROWS as f32 > (ROWS - 1 - r) as f32 + 0.3 { shade(preset, up) } else { 0 }
        }),
        1 => cell(&mut g, &|r, k| {
            let x = k as f32 / (COLS - 1) as f32;
            if h.peaks[r * 2 / ROWS] * gain > x + 0.01 { shade(preset, x) } else { 0 }
        }),
        2 => {
            // The beats of a bar of four from left to right, the first the brightest.
            if let Some(b) = h.beats {
                let (beat, on) = (b.rem_euclid(4.0) as usize, 1.0 - b.rem_euclid(1.0));
                let col = dimmed(shade(preset, if beat == 0 { 1.0 } else { 0.0 }), on * gain);
                cell(&mut g, &|_, k| if k * 4 / COLS == beat { col } else { 0 });
            }
        }
        3 => cell(&mut g, &|_, k| dimmed(shade(preset, k as f32 / COLS as f32), gain)),
        4 => {
            let on = 0.5 - 0.5 * (std::f32::consts::TAU * h.time / 4.0).cos();
            cell(&mut g, &|_, k| dimmed(shade(preset, k as f32 / COLS as f32), on * gain));
        }
        5 => cell(&mut g, &|r, k| {
            let x = ((k + r) as f32 / COLS as f32 - 0.5 * h.time).rem_euclid(1.0);
            dimmed(shade(preset, x), (0.5 + 0.5 * (std::f32::consts::TAU * x).cos()) * gain)
        }),
        _ => {
            WHITE.iter().for_each(|&(r, k)| g[r][k] = dimmed(shade(preset, 0.0), gain));
            BLACK.iter().for_each(|&(r, k)| g[r][k] = dimmed(shade(preset, 1.0), 0.35 * gain));
        }
    }
    g
}

/// The color of a device with one light for all: the grid's lit cells mixed, dimmer the fewer they are.
fn whole(g: &Grid) -> u32 {
    let mut sum = [0u32; 3];
    let mut lit = 0;
    for c in g.iter().flatten().filter(|c| **c != 0) {
        lit += 1;
        [16, 8, 0].iter().zip(&mut sum).for_each(|(s, t)| *t += c >> s & 255);
    }
    if lit == 0 {
        return 0;
    }
    let [r, g_, b] = sum.map(|s| s / lit);
    dimmed(r << 16 | g_ << 8 | b, 2.0 * lit as f32 / (ROWS * COLS) as f32)
}

/// What the sound tells the lights.
struct Told {
    v: [i32; KNOBS.len()],
    frames: Vec<f32>,
    peaks: [f32; 2],
    beats: Option<f32>,
    rate: f32,
    /// Worked out by the lights' thread, for the editor.
    heard: Heard,
    connected: bool,
}

const WINDOW: usize = 2048;

struct Lights {
    told: Arc<Mutex<Told>>,
    stop: Arc<AtomicBool>,
    v: [i32; KNOBS.len()],
    ring: Vec<f32>,
    at: usize,
    peaks: [f32; 2],
    beats: Option<f64>,
    rate: u32,
    worker: Option<std::thread::Thread>,
}

impl Lights {
    fn new(rate: u32, v: &[i32]) -> Lights {
        Lights::on(rate, v, if cfg!(test) { None } else { Some(SocketAddr::from(([127, 0, 0, 1], 54235))) })
    }

    /// With the lights' program at `host`.
    fn on(rate: u32, v: &[i32], host: Option<SocketAddr>) -> Lights {
        let v: [i32; KNOBS.len()] = std::array::from_fn(|k| v[k]);
        let told = Arc::new(Mutex::new(Told { v, frames: vec![0.0; WINDOW], peaks: [0.0; 2], beats: None, rate: 0.0, heard: Heard::default(), connected: false }));
        let stop = Arc::new(AtomicBool::new(false));
        let (t, s) = (told.clone(), stop.clone());
        let worker = std::thread::Builder::new().name("keyboard lights".into()).spawn(move || work(&t, &s, host)).ok().map(|h| h.thread().clone());
        Lights { told, stop, v, ring: vec![0.0; WINDOW], at: 0, peaks: [0.0; 2], beats: None, rate, worker }
    }
}

impl Drop for Lights {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(w) = &self.worker {
            w.unpark();
        }
    }
}

impl Planar for Lights {
    fn set(&mut self, v: &[i32]) {
        self.v.copy_from_slice(&v[..KNOBS.len()]);
    }
    fn set_sample_rate(&mut self, rate: u32) {
        self.rate = rate;
    }
    fn reset(&mut self) {
        self.ring.fill(0.0);
    }
    fn hold(&self) -> f32 {
        f32::INFINITY
    }
    fn set_beats(&mut self, beats: Option<f64>) {
        self.beats = beats;
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l, r) in left.iter().zip(&*right) {
            self.ring[self.at] = 0.5 * (l + r);
            self.at = (self.at + 1) % WINDOW;
            self.peaks = [self.peaks[0].max(l.abs()), self.peaks[1].max(r.abs())];
        }
        // The thread holds the lock for a copy only; when it does, the next block tells it.
        if let Ok(mut t) = self.told.try_lock() {
            let (new, old) = self.ring.split_at(self.at);
            t.frames[..old.len()].copy_from_slice(old);
            t.frames[old.len()..].copy_from_slice(new);
            t.peaks = [t.peaks[0].max(self.peaks[0]), t.peaks[1].max(self.peaks[1])];
            self.peaks = [0.0; 2];
            t.beats = self.beats.map(|b| (b % 4096.0) as f32);
            (t.rate, t.v) = (self.rate as f32, self.v);
        }
    }
    fn show(&self, values: &mut [f32]) {
        if let Ok(t) = self.told.try_lock() {
            values[..COLS].copy_from_slice(&t.heard.bands);
            values[COLS..COLS + 2].copy_from_slice(&t.heard.peaks);
            values[COLS + 2] = t.heard.beats.unwrap_or(-1.0);
            values[COLS + 3] = t.heard.time;
            values[COLS + 4] = f32::from(u8::from(t.connected));
        }
    }
}

const STEP: Duration = Duration::from_millis(50);

/// The lights' thread: works out the lights twenty times a second and sends them while a device is on.
fn work(told: &Mutex<Told>, stop: &AtomicBool, host: Option<SocketAddr>) {
    let start = Instant::now();
    let mut heard = Heard::default();
    let mut frames = vec![0.0; WINDOW];
    let mut link: Option<Link> = None;
    let mut tried: Option<Instant> = None;
    while !stop.load(Ordering::Acquire) {
        std::thread::park_timeout(STEP);
        let (v, peaks, rate) = {
            let mut t = told.lock().unwrap_or_else(|e| e.into_inner());
            frames.copy_from_slice(&t.frames);
            (heard.beats, heard.time) = (t.beats, start.elapsed().as_secs_f32() % 3600.0);
            t.heard = heard;
            t.connected = link.is_some();
            (t.v, std::mem::take(&mut t.peaks), t.rate)
        };
        // No sound came through yet.
        if rate <= 0.0 {
            continue;
        }
        let keep = 0.98 * (v[2].clamp(0, 100) as f32 / 100.0).powf(0.3);
        let l = levels(&frames);
        for (k, b) in heard.bands.iter_mut().enumerate() {
            let hz = |k: usize| 40.0 * 400f32.powf(k as f32 / COLS as f32);
            let db = 20.0 * between(&l, rate, hz(k), hz(k + 1)).max(1e-7).log10();
            *b = ((db + 54.0) / 54.0).clamp(0.0, 1.0).max(*b * keep);
        }
        for (p, new) in heard.peaks.iter_mut().zip(peaks) {
            *p = ((20.0 * new.max(1e-6).log10() + 48.0) / 48.0).clamp(0.0, 1.0).max(*p * keep);
        }
        let Some(host) = host else { continue };
        if v[DEVICES..].iter().all(|on| *on == 0) {
            link = None;
            continue;
        }
        if link.is_none() && tried.is_none_or(|t| t.elapsed() > Duration::from_secs(10)) {
            tried = Some(Instant::now());
            link = Link::open(host);
        }
        if let Some(l) = &mut link {
            if !l.show(&v, &paint(&v, &heard)) {
                link = None;
            }
        }
    }
}

/// The names of the devices in the web interface, in the settings' order.
const PLACES: [&str; 6] = ["keyboard", "chromalink", "headset", "mouse", "mousepad", "keypad"];

/// A session with the lights' program. It ends with this.
struct Link {
    host: SocketAddr,
    path: String,
    /// What each device shows, and when the program last heard from here.
    sent: [String; 6],
    last: Instant,
}

impl Link {
    fn open(host: SocketAddr) -> Option<Link> {
        let about = serde_json::json!({
            "title": "Lemon Studio", "description": "Lights that follow the song", "author": { "name": "Lemon Studio", "contact": "https://github.com/ItsAlphaNeon/Lemon-Studio" },
            "device_supported": PLACES, "category": "application",
        });
        let answer = ask(host, "POST", "/razer/chromasdk", &about.to_string())?;
        let answer: serde_json::Value = serde_json::from_str(&answer).ok()?;
        // http://localhost:PORT/chromasdk: the session is always on this computer.
        let uri = answer["uri"].as_str()?;
        let (place, path) = uri.strip_prefix("http://")?.split_once('/')?;
        let port = place.rsplit_once(':')?.1.parse().ok()?;
        Some(Link { host: SocketAddr::new(host.ip(), port), path: format!("/{path}"), sent: Default::default(), last: Instant::now() })
    }

    fn put(&mut self, place: &str, body: &str) -> bool {
        self.last = Instant::now();
        ask(self.host, "PUT", &format!("{}/{place}", self.path), body).is_some()
    }

    /// Sends what changed; a sign of life otherwise, as the session ends after 15 seconds without one.
    fn show(&mut self, v: &[i32], g: &Grid) -> bool {
        for (k, place) in PLACES.iter().enumerate() {
            let effect = if v[DEVICES + k] == 0 {
                if self.sent[k].is_empty() {
                    continue;
                }
                r#"{"effect":"CHROMA_NONE"}"#.to_string()
            } else if k == 0 {
                serde_json::json!({ "effect": "CHROMA_CUSTOM", "param": g.map(|r| r.map(bgr).to_vec()) }).to_string()
            } else {
                serde_json::json!({ "effect": "CHROMA_STATIC", "param": { "color": bgr(whole(g)) } }).to_string()
            };
            if effect != self.sent[k] {
                if !self.put(place, &effect) {
                    return false;
                }
                self.sent[k] = effect;
            }
        }
        self.last.elapsed() < Duration::from_secs(1) || self.put("heartbeat", "")
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        let _ = ask(self.host, "DELETE", &self.path, "");
    }
}

/// The interface's colors have blue on top.
fn bgr(c: u32) -> u32 {
    (c & 255) << 16 | c & 0xff00 | c >> 16 & 255
}

/// One request on its own connection: the answer's body when it went well.
fn ask(host: SocketAddr, method: &str, path: &str, body: &str) -> Option<String> {
    let mut s = TcpStream::connect_timeout(&host, Duration::from_millis(300)).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(1))).ok()?;
    s.set_write_timeout(Some(Duration::from_secs(1))).ok()?;
    write!(s, "{method} {path} HTTP/1.1\r\nHost: localhost:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", host.port(), body.len()).ok()?;
    let mut answer = Vec::new();
    let mut part = [0; 4096];
    loop {
        // An answer is whole when its length says so: not every server closes the connection.
        let text = String::from_utf8_lossy(&answer).into_owned();
        if let Some((head, rest)) = text.split_once("\r\n\r\n") {
            let length = head.lines().find_map(|l| l.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case("content-length"))?.1.trim().parse::<usize>().ok());
            if length.is_some_and(|n| rest.len() >= n) {
                break;
            }
        }
        match s.read(&mut part) {
            Ok(0) => break,
            Ok(n) if answer.len() < 1 << 16 => answer.extend(&part[..n]),
            _ => return None,
        }
    }
    let text = String::from_utf8_lossy(&answer);
    let (head, rest) = text.split_once("\r\n\r\n")?;
    head.split(' ').nth(1).filter(|c| c.starts_with('2'))?;
    Some(rest.into())
}

/// The keyboard's lights as they are sent, and the devices.
fn lights(c: &mut Canvas, r: Rect, v: &[i32], live: &Live) {
    let x = &live.values;
    let heard = Heard { bands: std::array::from_fn(|k| x[k]), peaks: [x[COLS], x[COLS + 1]], beats: (x[COLS + 2] >= 0.0 && live.playing).then_some(x[COLS + 2]), time: x[COLS + 3] };
    let g = paint(v, &heard);
    let w = (r.w - 16.0) / COLS as f32;
    for (row, cells) in g.iter().enumerate() {
        for (k, col) in cells.iter().enumerate() {
            let key = Rect::new(r.x + 8.0 + w * k as f32, r.y + 8.0 + 20.0 * row as f32, w - 3.0, 17.0);
            c.fill_rrect(key, 3.0, os_ui::kit::lemon::plug::TRACK);
            if *col != 0 {
                c.fill_rrect(key, 3.0, Color::rgb(*col));
            }
        }
    }
    let text = if x[COLS + 4] > 0.0 { "Connected to Razer Synapse" } else { "Razer Synapse not found: a preview only" };
    c.text(Font::new(10), r.x + 9.0, r.bottom() - 20.0, os_ui::kit::lemon::plug::DIM, os_ui::lang::t(text));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::mpsc::channel;

    fn start() -> Vec<i32> {
        starts(&KNOBS).to_vec()
    }

    #[test]
    fn the_modes_light_what_they_should() {
        let mut h = Heard { peaks: [1.0, 0.0], beats: Some(5.0), ..Heard::default() };
        h.bands[3] = 1.0;
        let mut v = start();
        let lit = |g: &Grid| g.iter().flatten().filter(|c| **c != 0).count();
        let g = paint(&v, &h);
        assert_eq!((lit(&g), g[5][3], g[0][3]), (6, 0x00ff00, 0xff0000));
        v[1] = 1;
        let g = paint(&v, &h);
        assert!(g[..3].iter().all(|r| r[0] != 0) && g[3..].iter().flatten().all(|c| *c == 0));
        v[1] = 2;
        let g = paint(&v, &h);
        assert!(g[0][6] != 0 && g[0][0] == 0);
        v[1] = 6;
        assert_eq!(lit(&paint(&v, &h)), WHITE.len() + BLACK.len());
        assert_eq!(whole(&[[0; COLS]; ROWS]), 0);
        assert_eq!(whole(&[[0x102030; COLS]; ROWS]), 0x102030);
        assert_eq!(bgr(0x102030), 0x302010);
    }

    /// A stand-in for Razer's program: a session opens, the keyboard's lights come, and it ends with the plugin.
    #[test]
    fn it_speaks_to_the_lights_program() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let host = server.local_addr().unwrap();
        let (tell, told) = channel();
        std::thread::spawn(move || {
            for s in server.incoming() {
                let mut s = s.unwrap();
                let mut b = Vec::new();
                let mut part = [0; 8192];
                let text = loop {
                    let n = s.read(&mut part).unwrap();
                    b.extend(&part[..n]);
                    let t = String::from_utf8_lossy(&b).into_owned();
                    if let Some((head, body)) = t.split_once("\r\n\r\n") {
                        let n: usize = head.lines().find_map(|l| l.strip_prefix("Content-Length: ")).unwrap().parse().unwrap();
                        if body.len() >= n {
                            break t;
                        }
                    }
                };
                let answer = if text.starts_with("POST") { format!(r#"{{"sessionid":1,"uri":"http://localhost:{}/chromasdk"}}"#, host.port()) } else { r#"{"result":0}"#.into() };
                write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{answer}", answer.len()).unwrap();
                if tell.send(text).is_err() {
                    return;
                }
            }
        });
        let mut v = start();
        (v[1], v[3], v[7]) = (3, 1, 1);
        let mut l = Lights::on(48000, &v, Some(host));
        l.process(&mut [0.1; 512], &mut [0.1; 512]);
        let next = || told.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(next().starts_with("POST /razer/chromasdk "));
        let keys = next();
        assert!(keys.starts_with("PUT /chromasdk/keyboard ") && keys.contains("CHROMA_CUSTOM"));
        let body: serde_json::Value = serde_json::from_str(keys.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!((body["param"].as_array().unwrap().len(), body["param"][5][21].as_u64()), (6, Some(0xff)));
        let mouse = next();
        assert!(mouse.starts_with("PUT /chromasdk/mouse ") && mouse.contains("CHROMA_STATIC"));
        assert!(next().starts_with("PUT /chromasdk/heartbeat "));
        drop(l);
        loop {
            if next().starts_with("DELETE /chromasdk ") {
                break;
            }
        }
    }
}
