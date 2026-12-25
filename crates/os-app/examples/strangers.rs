// Copyright (C) 2026 tomasedisonn80
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Opens damaged files of every kind, as files from strangers may be, and reports what panics, hangs or takes too much
//! memory: `cargo run -p os-app --example strangers -- KIND SECONDS SEED FILE...`, with whole files to damage. KIND is
//! `library` (writes the starter library into the folder FILE, for files to damage), `project` (opened and played), `state` (the plugins' saved states; no files), `window` (the plugins' windows opened
//! with damaged states and clicked in; no files, Linux with an X11 display, such as `xvfb-run`), `sample`, `bank` or `small` (MIDI, presets, scores, themes,
//! pictures, pages: every small reader gets each file). A panic is told once for each place in the code. The file being
//! read is `strangers-KIND-SEED.*` in the temporary folder, for when the process dies; 0 SECONDS opens the files as they are.

use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

static SEEN: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Default::default);
static CASE: Mutex<Option<PathBuf>> = Mutex::new(None);
static SINCE: AtomicU64 = AtomicU64::new(0);
static PANICS: AtomicU64 = AtomicU64::new(0);
/// The windows that opened, and those where the clicks changed the plugin's settings.
static OPENED: AtomicU64 = AtomicU64::new(0);
static CHANGED: AtomicU64 = AtomicU64::new(0);

/// xorshift: the same damage for the same seed.
struct Dice(u64);
impl Dice {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % n.max(1)
    }
}

const ODD: [u32; 12] = [0, 1, 0x7F, 0x80, 0xFF, 0x7FFF, 0x8000, 0xFFFF, 0x7FFF_FFFF, 0x8000_0000, 0xFFFF_FFFF, 0x7FC0_0000];

fn damage(d: &mut Dice, whole: &[u8]) -> Vec<u8> {
    let mut b = whole.to_vec();
    // Most of a file's structure is near its start; sound data after it is dull.
    let near = |d: &mut Dice, n: usize| if d.below(3) == 0 { d.below(n) } else { d.below(n.min(4096)) };
    for _ in 0..1 + d.below(6) {
        if b.is_empty() {
            break;
        }
        let at = near(d, b.len());
        match d.below(9) {
            0 => b[at] ^= 1 << d.below(8),
            1 => b[at] = d.below(256) as u8,
            2 | 3 => {
                let v = ODD[d.below(ODD.len())];
                for (i, x) in (if d.below(4) == 0 { v.to_be_bytes() } else { v.to_le_bytes() }).into_iter().enumerate() {
                    if let Some(p) = b.get_mut(at + i) {
                        *p = x;
                    }
                }
            }
            4 => {
                let v = ODD[d.below(ODD.len())] as u16;
                for (i, x) in v.to_le_bytes().into_iter().enumerate() {
                    if let Some(p) = b.get_mut(at + i) {
                        *p = x;
                    }
                }
            }
            5 => b.truncate(at),
            6 => {
                let n = d.below(64).min(b.len() - at);
                b.drain(at..at + n);
            }
            7 => {
                let n = d.below(64).min(b.len() - at);
                let part = b[at..at + n].to_vec();
                let to = near(d, b.len());
                b.splice(to..to, part);
            }
            _ => {
                let end = (at + d.below(32)).min(b.len());
                b[at..end].fill([0, 0xFF, b'9', b'('][d.below(4)]);
            }
        }
    }
    b
}

fn guarded(f: impl FnOnce()) {
    SINCE.store(now(), Ordering::SeqCst);
    let _ = catch_unwind(AssertUnwindSafe(f));
    SINCE.store(0, Ordering::SeqCst);
}

fn now() -> u64 {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    START.elapsed().as_millis() as u64 + 1
}

fn small(path: &Path, bytes: &[u8]) {
    let text = String::from_utf8_lossy(bytes);
    let _ = os_flp::score::Score::decode(bytes);
    let _ = os_app::arpeggiate::parse(bytes);
    let _ = os_app::channel_states::read(path);
    let _ = os_app::html_wall::parse(&text, path.parent());
    let _ = os_app::wallpaper::read(path);
    let _ = os_app::quantize::load_template(path);
    let _ = os_app::keymap::Map::parse(&text);
    let _ = os_app::wav_facts::read(path);
    let _ = os_theme::Theme::parse("x", &text);
    let _ = os_theme::fl::FlTheme::parse(&text);
    let _ = os_session::presets::decode(bytes);
    let _ = os_session::presets::parse_params(&text);
    let _ = os_session::mixer_state::load(path);
    let _ = os_engine::formula::Formula::parse(&text);
    if let Ok(m) = os_smf::read(bytes) {
        let _ = os_smf::write(&m);
    }
}

/// Damages a text or bytes a saved state's field holds (hexadecimal or Base64, or plain), inside its writing.
fn damage_field(d: &mut Dice, text: &str) -> String {
    use base64::prelude::{BASE64_STANDARD, Engine as _};
    let bare = text.trim_matches('"');
    let quote = if bare.len() < text.len() { "\"" } else { "" };
    let hex: Option<Vec<u8>> = (bare.len() % 2 == 0 && bare.len() > 7)
        .then(|| bare.as_bytes().chunks(2).map(|c| u8::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok()).collect())
        .flatten();
    if let Some(b) = hex {
        let hex: String = damage(d, &b).iter().map(|b| format!("{b:02x}")).collect();
        return format!("{quote}{hex}{quote}");
    }
    if bare.len() > 15 && let Ok(b) = BASE64_STANDARD.decode(bare) {
        return format!("{quote}{}{quote}", BASE64_STANDARD.encode(damage(d, &b)));
    }
    String::from_utf8_lossy(&damage(d, text.as_bytes())).into_owned()
}

/// Damages the values inside a plugin's saved state, which stays one that is read.
fn damage_state(d: &mut Dice, whole: &[u8]) -> Option<Vec<u8>> {
    let (length_first, json) = os_hostlink::state::json(whole);
    let mut v: serde_json::Value = serde_json::from_slice(json).ok()?;
    for part in ["fields", "params"] {
        let Some(map) = v.get_mut(part).and_then(|m| m.as_object_mut()).filter(|m| !m.is_empty()) else { continue };
        for _ in 0..1 + d.below(3) {
            let n = d.below(map.len());
            match map.values_mut().nth(n) {
                Some(serde_json::Value::String(s)) => *s = damage_field(d, s),
                Some(serde_json::Value::Object(o)) => {
                    let odd = [-1.0, 0.0, 1.0, 2.0, 1e9, -1e9, 1e38, f64::from(ODD[d.below(ODD.len())])][d.below(8)];
                    o.values_mut().for_each(|x| *x = if x.is_i64() || x.is_u64() { (odd as i64).into() } else { odd.into() });
                }
                _ => {}
            }
        }
    }
    let json = serde_json::to_vec(&v).ok()?;
    let mut out = if length_first { (json.len() as u64).to_le_bytes().to_vec() } else { Vec::new() };
    out.extend(json);
    Some(out)
}

fn state(d: &mut Dice, plugin: &os_host::SharedPlugin, whole: &[u8]) {
    let b = if d.below(10) == 0 { None } else { damage_state(d, whole) }.unwrap_or_else(|| damage(d, whole));
    if let Some(p) = CASE.lock().unwrap().as_ref() {
        let _ = std::fs::write(p, &b);
    }
    guarded(|| {
        // A plugin that panicked before is used again: the panic is what counts.
        let mut p = plugin.lock().unwrap_or_else(|e| e.into_inner());
        p.load_state(&b);
        p.idle();
        let (mut l, mut r) = ([0.1f32; 256], [0.1f32; 256]);
        p.note_on(1, 60, 0.8);
        for _ in 0..4 {
            p.process(48_000, &mut l, &mut r);
            p.process_fx(48_000, &mut l, &mut r);
        }
        p.note_off(1, 60);
        let _ = p.save_state();
    });
}

/// An X11 window for the plugins' windows, and mouse input for them.
#[cfg(target_os = "linux")]
struct Desk {
    c: x11rb::rust_connection::RustConnection,
    root: u32,
    parent: u32,
}

#[cfg(target_os = "linux")]
impl Desk {
    fn new() -> Desk {
        use x11rb::connection::Connection as _;
        use x11rb::protocol::xproto::{ConnectionExt as _, CreateWindowAux, WindowClass};
        // Menus and type-in boxes would wait for an answer, and buttons would start other programs.
        // SAFETY: no other thread reads the environment yet.
        unsafe {
            std::env::set_var("OPENSTUDIO_PLUGIN_NO_MODAL", "1");
            std::env::set_var("PATH", "");
        }
        let (c, screen) = x11rb::connect(None).expect("an X11 display");
        let root = c.setup().roots[screen].root;
        let parent = c.generate_id().unwrap();
        c.create_window(0, parent, root, 0, 0, 1600, 1200, 0, WindowClass::INPUT_OUTPUT, 0, &CreateWindowAux::new()).unwrap();
        c.map_window(parent).unwrap();
        c.flush().unwrap();
        Desk { c, root, parent }
    }

    /// Clicks, drags and wheel turns at random places of the open window.
    fn play(&self, d: &mut Dice, (w, h): (u32, u32)) {
        use x11rb::connection::Connection as _;
        use x11rb::protocol::xproto::{
            BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, ButtonPressEvent, ConnectionExt as _, EventMask, KeyButMask, MOTION_NOTIFY_EVENT, MotionNotifyEvent, Motion,
        };
        let Some(child) = self.c.query_tree(self.parent).ok().and_then(|t| t.reply().ok()).and_then(|t| t.children.last().copied()) else { return };
        for _ in 0..12 {
            let (x, y) = (d.below(w as usize) as i16, d.below(h as usize) as i16);
            let button = |kind, detail, x, y| ButtonPressEvent {
                response_type: kind, detail, sequence: 0, time: 0, root: self.root, event: child, child: 0, root_x: x, root_y: y, event_x: x, event_y: y,
                state: KeyButMask::default(), same_screen: true,
            };
            let motion = |x, y| MotionNotifyEvent {
                response_type: MOTION_NOTIFY_EVENT, detail: Motion::NORMAL, sequence: 0, time: 0, root: self.root, event: child, child: 0, root_x: x, root_y: y,
                event_x: x, event_y: y, state: KeyButMask::default(), same_screen: true,
            };
            let _ = self.c.send_event(false, child, EventMask::NO_EVENT, motion(x, y));
            let which = [1, 1, 1, 3, 4, 5][d.below(6)];
            let _ = self.c.send_event(false, child, EventMask::NO_EVENT, button(BUTTON_PRESS_EVENT, which, x, y));
            if which == 1 {
                let _ = self.c.send_event(false, child, EventMask::NO_EVENT, motion(x + d.below(80) as i16 - 40, y + d.below(80) as i16 - 40));
            }
            let _ = self.c.send_event(false, child, EventMask::NO_EVENT, button(BUTTON_RELEASE_EVENT, which, x, y));
        }
        let _ = self.c.flush();
    }
}

/// Opens the plugin's window on a damaged state, plays in it and closes it.
#[cfg(target_os = "linux")]
fn window(d: &mut Dice, desk: &Desk, plugin: &os_host::SharedPlugin, whole: &[u8]) {
    let b = damage_state(d, whole).unwrap_or_else(|| damage(d, whole));
    if let Some(p) = CASE.lock().unwrap().as_ref() {
        let _ = std::fs::write(p, &b);
    }
    guarded(|| {
        let with = || plugin.lock().unwrap_or_else(|e| e.into_inner());
        with().load_state(&b);
        let Ok(size) = with().open_editor(desk.parent as usize as *mut std::ffi::c_void, 1.0) else { return };
        OPENED.fetch_add(1, Ordering::SeqCst);
        let before = with().save_state();
        let (mut l, mut r) = ([0.1f32; 256], [0.1f32; 256]);
        with().note_on(1, 60, 0.8);
        for _ in 0..3 {
            std::thread::sleep(Duration::from_millis(25));
            desk.play(d, size);
            let mut p = with();
            p.process(48_000, &mut l, &mut r);
            p.process_fx(48_000, &mut l, &mut r);
            p.idle();
        }
        std::thread::sleep(Duration::from_millis(40));
        if with().save_state() != before {
            CHANGED.fetch_add(1, Ordering::SeqCst);
        }
        with().close_editor();
    });
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [kind, seconds, seed, files @ ..] = &args[..] else { panic!("KIND SECONDS SEED FILE...") };
    let case = std::env::temp_dir().join(format!("strangers-{kind}-{seed}.case"));
    *CASE.lock().unwrap() = Some(case.clone());
    std::panic::set_hook(Box::new(|info| {
        PANICS.fetch_add(1, Ordering::SeqCst);
        let place = info.location().map_or_else(String::new, |l| format!("{}:{}", l.file(), l.line()));
        // In a library, who called it says more.
        let trace = std::backtrace::Backtrace::force_capture().to_string();
        let ours: Vec<&str> = trace.lines().map(str::trim).filter(|l| ["os_", "lemon", "citrus", "smith", "tesla", "press", "pulp"].iter().any(|n| l.contains(n)) && !l.contains("strangers::")).take(4).collect();
        let key = format!("{place} {}", ours.first().unwrap_or(&""));
        if SEEN.lock().unwrap_or_else(|e| e.into_inner()).insert(key) {
            println!("PANIC {place}: {}\n    {}", info.payload_as_str().unwrap_or("?"), ours.join("\n    "));
            if let Some(p) = CASE.lock().ok().and_then(|c| c.clone()) {
                let n = SEEN.lock().map_or(0, |s| s.len());
                let _ = std::fs::copy(&p, p.with_extension(format!("panic{n}")));
            }
        }
    }));
    std::thread::spawn(|| loop {
        std::thread::sleep(Duration::from_secs(1));
        let since = SINCE.load(Ordering::SeqCst);
        if since > 0 && now() - since > 20_000 {
            println!("HANG: over 20 seconds");
            std::process::exit(3);
        }
    });
    if kind == "library" {
        os_session::library::install(Path::new(&files[0]), 4).unwrap();
        return;
    }
    let mut d = Dice(seed.parse::<u64>().unwrap() * 0x9E37_79B9 + 1);
    let end = Instant::now() + Duration::from_secs(seconds.parse().unwrap());
    let mut count = 0u64;
    if kind == "state" || kind == "window" {
        #[cfg(target_os = "linux")]
        let desk = (kind == "window").then(Desk::new);
        let all: Vec<_> = os_session::plugins::builtin().into_iter().chain(os_session::plugins::builtin_effects()).collect();
        let make = |a: &os_session::plugins::Available| {
            let p = a.lib.clone().create(&a.desc.id).ok()?;
            let mut s = p.lock().ok()?;
            s.activate(48_000);
            let state = s.save_state()?;
            drop(s);
            Some((p, state))
        };
        let mut made: Vec<_> = all.iter().filter_map(|a| Some((a, make(a)?))).collect();
        println!("{} plugins of {}", made.len(), all.len());
        while Instant::now() < end {
            let n = d.below(made.len());
            let (a, (p, whole)) = &made[n];
            let (seen, panics) = (SEEN.lock().unwrap().len(), PANICS.load(Ordering::SeqCst));
            #[cfg(target_os = "linux")]
            if let Some(desk) = &desk {
                window(&mut d, desk, p, whole);
            } else {
                state(&mut d, p, whole);
            }
            #[cfg(not(target_os = "linux"))]
            state(&mut d, p, whole);
            if SEEN.lock().unwrap().len() > seen {
                println!("    in {}", a.desc.name);
            }
            // One that panicked is not played again.
            if PANICS.load(Ordering::SeqCst) > panics && let Some(new) = make(a) {
                made[n].1 = new;
            }
            count += 1;
        }
    } else {
        let files: Vec<(PathBuf, Vec<u8>)> = files.iter().map(|f| (f.into(), std::fs::read(f).unwrap())).collect();
        let as_is = seconds == "0";
        while Instant::now() < end || (as_is && count < files.len() as u64) {
            let (from, whole) = &files[if as_is { count as usize } else { d.below(files.len()) }];
            let mut b = if as_is { whole.clone() } else { damage(&mut d, whole) };
            // A project whose length is wrong is refused at once: mostly the damage should get further.
            if kind == "project" && !as_is && d.below(8) > 0 && let Some(at) = b.windows(4).position(|w| w == b"FLdt") && at + 8 <= b.len() {
                let len = (b.len() - at - 8) as u32;
                b[at + 4..at + 8].copy_from_slice(&len.to_le_bytes());
            }
            let path = case.with_extension(from.extension().unwrap_or_default());
            std::fs::write(&path, &b).unwrap();
            *CASE.lock().unwrap() = Some(path.clone());
            guarded(|| match kind.as_str() {
                "sample" => {
                    if let Ok(s) = os_engine::sample::load(&path) {
                        assert!((0..s.frames().min(1000)).map(|i| s.frame(i).0).count() <= 1000);
                    }
                    let _ = os_engine::sample::wav_tags(&path);
                    let _ = os_app::wav_facts::read(&path);
                }
                "bank" => drop(lemon_instruments::bank::Bank::open(&path.to_string_lossy())),
                "small" => small(&path, &b),
                _ => {
                    let mut o = os_app::render::Opts::new(path.clone(), path.with_extension("out"));
                    (o.hosted, o.seconds) = (os_app::render::Hosted::Builtin, Some(0.5));
                    let _ = os_app::render::render(&o);
                }
            });
            count += 1;
        }
    }
    if kind == "window" {
        println!("{} windows opened, the clicks changed settings in {}", OPENED.load(Ordering::SeqCst), CHANGED.load(Ordering::SeqCst));
    }
    println!("{kind}: {count} files, {} places that panic", SEEN.lock().unwrap().len());
}
