// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The Lemon Studio an instance plays: finding the program, starting it, and keeping its project in the other program's
//! song.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use lemon_small_fx::Shared;
use lemon_small_fx::params::FxParams;
use nih_plug::prelude::*;
use os_bridge::studio::{Call, Format, Options, Saved, Status, Studio, Time};

use crate::panel::{self, Tail};

/// Names the program to start, instead of what is installed.
const PROGRAM: &str = "LEMONSTUDIO_PROGRAM";
/// How long a call waits for Lemon Studio's interface (it may be loading a project).
const CALL: Duration = Duration::from_secs(20);
/// How often the panel's state is looked at, and how often Lemon Studio is asked for its own.
const LOOK: Duration = Duration::from_millis(50);
const ASK: Duration = Duration::from_millis(500);

/// The Lemon Studio that started last on this computer (`os_paths::PROGRAM_FILE`), else one where installers put it.
fn program() -> Option<PathBuf> {
    if let Some(named) = std::env::var_os(PROGRAM).map(PathBuf::from) {
        return named.is_file().then_some(named);
    }
    let last = os_paths::user_file(os_paths::PROGRAM_FILE).and_then(|f| std::fs::read_to_string(f).ok()).map(|t| PathBuf::from(t.trim()));
    let mut places: Vec<PathBuf> = last.into_iter().collect();
    #[cfg(windows)]
    for (key, folder, file) in [("Stable", "Lemon Studio", "LemonStudio.exe"), ("Nightly", "Lemon Studio Nightly", "LemonStudioNightly.exe")] {
        places.extend(installed(key).map(|d| d.join(file)));
        places.extend(std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("Programs").join(folder).join(file)));
    }
    #[cfg(target_os = "macos")]
    places.extend(["Lemon Studio", "Lemon Studio Nightly"].map(|a| PathBuf::from(format!("/Applications/{a}.app/Contents/MacOS/lemonstudio"))));
    #[cfg(target_os = "linux")]
    places.extend(std::env::var_os("HOME").map(|d| PathBuf::from(d).join("Applications/LemonStudio.AppImage")));
    let file = if cfg!(windows) { "lemonstudio.exe" } else { "lemonstudio" };
    places.extend(std::env::var_os("PATH").iter().flat_map(std::env::split_paths).map(|d| d.join(file)));
    places.into_iter().find(|p| p.is_file())
}

/// The folder the installer of channel `key` recorded (docs/installers.md).
#[cfg(windows)]
fn installed(key: &str) -> Option<PathBuf> {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (key, value) = (wide(&format!("Software\\Lemon Studio\\Install\\{key}")), wide("Path"));
    let mut text = vec![0u16; 1024];
    let mut bytes = (2 * text.len()) as u32;
    // SAFETY: the strings end in 0 and `bytes` is the buffer's size.
    let e = unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), value.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), text.as_mut_ptr().cast(), &mut bytes) };
    let n = text.iter().position(|&c| c == 0).unwrap_or(0);
    (e == 0 && n > 0).then(|| PathBuf::from(String::from_utf16_lossy(&text[..n])))
}

/// `program` without what a host that is an AppImage itself left for its own parts.
fn command(program: PathBuf) -> Command {
    let mut c = Command::new(program);
    for var in ["APPIMAGE", "APPDIR", "ARGV0", "OWD"] {
        c.env_remove(var);
    }
    c
}

/// What an instance's parts share.
pub struct Core {
    pub fx: Arc<FxParams>,
    pub shown: Arc<Shared>,
    studio: RwLock<Option<Studio>>,
    /// Its interface answers: blocks are asked for from then on.
    ready: AtomicBool,
    format: Mutex<Option<Format>>,
    /// The project as the other program's song had it last.
    saved: Mutex<Saved>,
    /// Why there is no Lemon Studio.
    trouble: Mutex<String>,
}

impl Core {
    pub fn new() -> Core {
        Core {
            fx: Arc::new(FxParams::new(panel::SPEC)),
            shown: Arc::default(),
            studio: RwLock::new(None),
            ready: AtomicBool::new(false),
            format: Mutex::new(None),
            saved: Mutex::default(),
            trouble: Mutex::default(),
        }
    }

    fn options(&self) -> Options {
        Options { offset: self.fx.v(panel::OFFSET), selected: self.fx.v(panel::NOTES) != 0 }
    }

    fn running(&self) -> bool {
        self.studio.read().is_ok_and(|s| s.as_ref().is_some_and(Studio::running))
    }

    /// Plays at `format` from here on, starting Lemon Studio if it does not run.
    pub fn open(&self, format: Format) {
        let was = self.format.lock().ok().and_then(|mut f| f.replace(format));
        if !self.running() {
            self.start();
        } else if was != Some(format) {
            self.call(&Call::Format(format));
        }
    }

    fn start(&self) {
        let Some(format) = self.format.lock().ok().and_then(|f| *f) else { return };
        let saved = self.saved.lock().map(|s| s.clone()).unwrap_or_default();
        self.end();
        let started = match program() {
            Some(p) => Studio::start(command(p), format, self.options(), saved),
            None => Err("Lemon Studio is not installed here. Start it once by itself, then press Open".into()),
        };
        let (studio, trouble) = match started {
            Ok(s) => (Some(s), String::new()),
            Err(e) => (None, e),
        };
        if let Ok(mut t) = self.trouble.lock() {
            *t = trouble;
        }
        if let Ok(mut s) = self.studio.write() {
            *s = studio;
        }
        self.settle();
    }

    /// Waits until the project plays, as any plugin has loaded when it returns: the other program may export right away,
    /// and not every one says that it does (Ardour).
    fn settle(&self) {
        let end = Instant::now() + CALL;
        while let Some(s) = self.call(&Call::Status).and_then(|b| Status::from_bytes(&b)) {
            self.ready.store(true, Ordering::Release);
            if s.loaded || Instant::now() > end {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    pub fn end(&self) {
        self.ready.store(false, Ordering::Release);
        let studio = self.studio.write().ok().and_then(|mut s| s.take());
        drop(studio);
    }

    fn call(&self, call: &Call) -> Option<Vec<u8>> {
        self.studio.read().ok()?.as_ref()?.call(call, CALL).ok()
    }

    pub fn block(&self, time: Time, frames: usize, notes: &[(u32, [u8; 3])], timeout: Duration, put: impl FnMut(usize, &[f32])) {
        // An export waits for a Lemon Studio that is still starting; live it is silent until then.
        let end = Instant::now() + timeout;
        while time.offline && !self.ready.load(Ordering::Acquire) && Instant::now() < end && self.running() {
            std::thread::sleep(Duration::from_millis(5));
        }
        if !self.ready.load(Ordering::Acquire) {
            return;
        }
        // Not while it is being started again.
        if let Ok(s) = self.studio.try_read()
            && let Some(s) = s.as_ref()
        {
            let _ = s.block(time, frames, notes, timeout, put);
        }
    }
}

/// The thread that takes the panel's clicks and settings to Lemon Studio, and what it says to the panel.
pub struct Watch {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Watch {
    pub fn start(core: Arc<Core>) -> Watch {
        let stop = Arc::new(AtomicBool::new(false));
        let s = stop.clone();
        let run = move || {
            let mut opens = Tail::read(&core.fx.raw_copy()).opens;
            let mut options = core.options();
            let mut asked: Option<Instant> = None;
            let mut shown = Tail::default();
            while !s.load(Ordering::Acquire) {
                std::thread::park_timeout(LOOK);
                let clicks = Tail::read(&core.fx.raw_copy()).opens;
                if clicks != opens {
                    opens = clicks;
                    if !core.running() {
                        core.start();
                    }
                    core.call(&Call::Show);
                    asked = None;
                }
                let now = core.options();
                if now != options {
                    options = now;
                    core.call(&Call::Options(now));
                }
                if asked.is_some_and(|t| t.elapsed() < ASK) {
                    continue;
                }
                let status = match core.studio.read() {
                    Ok(s) => match s.as_ref().filter(|s| s.running()).map(|s| s.try_call(&Call::Status, Duration::from_secs(2))) {
                        Some(Some(Ok(b))) => Status::from_bytes(&b).map(|s| (s.title, s.shown, true)),
                        // Another call waits for it, or it takes its time.
                        Some(_) => None,
                        None => Some((String::new(), false, false)),
                    },
                    Err(_) => None,
                };
                asked = Some(Instant::now());
                if let Some((title, open, running)) = status {
                    core.ready.store(running, Ordering::Release);
                    let trouble = core.trouble.lock().map(|t| t.clone()).unwrap_or_default();
                    let text = match (running, trouble.is_empty()) {
                        (true, _) => title,
                        (_, false) => trouble,
                        _ => "Lemon Studio has ended. Press Open to start it again".into(),
                    };
                    let tail = Tail { opens, shown: open, text };
                    if tail != shown {
                        shown = tail.clone();
                        if let Ok(mut raw) = core.fx.raw.write() {
                            tail.write(&mut raw);
                        }
                        core.fx.raw_version.fetch_add(1, Ordering::AcqRel);
                    }
                }
            }
        };
        let thread = std::thread::Builder::new().name("lemon-studio".into()).spawn(run).ok();
        Watch { stop, thread }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            t.thread().unpark();
            let _ = t.join();
        }
    }
}

/// The plugin's settings and saved state: the panel's two settings, and the project.
pub struct Song(pub Arc<Core>);

const FIELD: &str = "project";

// SAFETY: the pointers are those of `FxParams`, which lives as long as `Core` does.
unsafe impl Params for Song {
    fn param_map(&self) -> Vec<(String, ParamPtr, String)> {
        self.0.fx.param_map()
    }

    fn serialize_fields(&self) -> BTreeMap<String, String> {
        // One that does not answer in time: the project as it was last.
        let fresh = self.0.call(&Call::Save).and_then(|b| Saved::from_bytes(&b)).filter(|s| !s.project.is_empty());
        let Ok(mut saved) = self.0.saved.lock() else { return BTreeMap::new() };
        if let Some(s) = fresh {
            *saved = s;
        }
        BTreeMap::from([(FIELD.to_string(), format!("\"{}\"", BASE64_STANDARD.encode(saved.to_bytes())))])
    }

    fn deserialize_fields(&self, serialized: &BTreeMap<String, String>) {
        let read = serialized.get(FIELD).and_then(|t| BASE64_STANDARD.decode(t.trim_matches('"')).ok()).and_then(|b| Saved::from_bytes(&b));
        let Some(new) = read.filter(|s| !s.project.is_empty()) else { return };
        if let Ok(mut saved) = self.0.saved.lock() {
            saved.clone_from(&new);
        }
        if self.0.call(&Call::Load(new)).is_some() {
            self.0.settle();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_song_keeps_the_project_with_no_lemon_studio_there() {
        let a = Song(Arc::new(Core::new()));
        *a.0.saved.lock().unwrap() = Saved { path: "/a b.lemon".into(), project: vec![0, 1, 255] };
        let b = Song(Arc::new(Core::new()));
        b.deserialize_fields(&a.serialize_fields());
        assert_eq!(*b.0.saved.lock().unwrap(), *a.0.saved.lock().unwrap());
        b.deserialize_fields(&BTreeMap::from([(FIELD.to_string(), "\"!\"".to_string())]));
        assert_eq!(b.0.saved.lock().unwrap().project, [0, 1, 255], "an unreadable state changes nothing");
    }
}
