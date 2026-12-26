// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Sounds the editors picture: loaded beside the editor, the last few kept, and their peaks.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

/// The highest and lowest a sound gets in every stretch of [`Peaks::EACH`] frames.
pub struct Peaks {
    each: Vec<(f32, f32)>,
    frames: usize,
}

impl Peaks {
    const EACH: usize = 16;

    pub fn new(l: &[f32], r: &[f32]) -> Peaks {
        let of = |x: &[f32]| x.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), &v| (a.min(v), b.max(v)));
        let each = l.chunks(Self::EACH).zip(r.chunks(Self::EACH)).map(|(l, r)| {
            let (a, b) = (of(l), of(r));
            (a.0.min(b.0), a.1.max(b.1))
        });
        Peaks { each: each.collect(), frames: l.len().min(r.len()) }
    }

    /// The lowest and highest between two places, 0 to 1.
    pub fn between(&self, from: f32, to: f32) -> (f32, f32) {
        let place = |x: f32| (f64::from(x) * self.frames as f64 / Self::EACH as f64) as usize;
        let a = place(from).min(self.each.len());
        let b = place(to).clamp(a, self.each.len()).max((a + 1).min(self.each.len()));
        self.each[a..b].iter().copied().reduce(|x, y| (x.0.min(y.0), x.1.max(y.1))).unwrap_or((0.0, 0.0))
    }

    /// The first and the last place louder than `share` of the loudest.
    pub fn heard(&self, share: f32) -> Option<(f32, f32)> {
        let size = |p: &(f32, f32)| p.0.abs().max(p.1.abs());
        let most = self.each.iter().map(size).fold(0.0, f32::max);
        let loud = |p: &(f32, f32)| size(p) > share * most;
        let place = |k: usize| ((k * Self::EACH) as f32 / self.frames as f32).min(1.0);
        Some((place(self.each.iter().position(loud)?), place(self.each.iter().rposition(loud)? + 1)))
    }
}

/// What is known of a sound asked for.
pub enum Got<T> {
    Loading,
    /// It cannot be read.
    Missing,
    Here(Arc<T>),
}

/// The changed file is another sound.
type Name = (String, Option<SystemTime>);

struct Known<T> {
    /// What came of each, and when it was last asked for; `None` while it loads.
    sounds: HashMap<Name, (Option<Option<Arc<T>>>, u64)>,
    clock: u64,
}

/// The sounds last asked for, by their names.
pub struct Store<T: 'static> {
    known: Mutex<Option<Known<T>>>,
    /// Held while one loads, so that nothing is loaded twice.
    loading: Mutex<()>,
    load: fn(&str) -> Option<T>,
}

/// How many are kept.
const KEPT: usize = 3;

impl<T: Send + Sync + 'static> Store<T> {
    pub const fn new(load: fn(&str) -> Option<T>) -> Store<T> {
        Store { known: Mutex::new(None), loading: Mutex::new(()), load }
    }

    fn name(name: &str) -> Name {
        (name.into(), std::fs::metadata(name).and_then(|m| m.modified()).ok())
    }

    fn with<R>(&self, f: impl FnOnce(&mut Known<T>) -> R) -> R {
        let mut known = self.known.lock().unwrap_or_else(|e| e.into_inner());
        f(known.get_or_insert_with(|| Known { sounds: HashMap::new(), clock: 0 }))
    }

    fn found(&self, name: &Name) -> Option<Option<Option<Arc<T>>>> {
        self.with(|k| {
            k.clock += 1;
            let now = k.clock;
            k.sounds.get_mut(name).map(|s| {
                s.1 = now;
                s.0.clone()
            })
        })
    }

    fn put(&self, name: Name, sound: Option<Option<Arc<T>>>) {
        self.with(|k| {
            k.clock += 1;
            k.sounds.insert(name, (sound, k.clock));
            while k.sounds.len() > KEPT {
                let Some(oldest) = k.sounds.iter().min_by_key(|s| s.1.1).map(|s| s.0.clone()) else { break };
                k.sounds.remove(&oldest);
            }
        });
    }

    /// The sound, loaded now when it is not known: for a thread that may wait.
    pub fn wait(&self, name: &str) -> Option<Arc<T>> {
        let name = Self::name(name);
        let _one = self.loading.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(Some(sound)) = self.found(&name) {
            return sound;
        }
        self.load(name)
    }

    /// Loads it, `loading` being held.
    fn load(&self, name: Name) -> Option<Arc<T>> {
        let sound = (self.load)(&name.0).map(Arc::new);
        self.put(name, Some(sound.clone()));
        sound
    }

    /// The sound, or that it is being loaded on a thread of its own: for an editor.
    pub fn get(&'static self, name: &str) -> Got<T> {
        let key = Self::name(name);
        match self.found(&key) {
            Some(Some(Some(sound))) => Got::Here(sound),
            Some(Some(None)) => Got::Missing,
            Some(None) => Got::Loading,
            None => {
                self.put(key.clone(), None);
                std::thread::spawn(move || {
                    let _one = self.loading.lock().unwrap_or_else(|e| e.into_inner());
                    // Loaded meanwhile, or pushed out by newer ones: nobody waits for it, and it is no newer for this.
                    if self.with(|k| k.sounds.get(&key).is_some_and(|s| s.0.is_none())) {
                        self.load(key);
                    }
                });
                Got::Loading
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peaks_cover_every_place() {
        let mut x = vec![0.0f32; 1000];
        (x[500], x[900]) = (0.8, -0.5);
        let p = Peaks::new(&x, &vec![0.0; 1000]);
        assert_eq!(p.between(0.0, 1.0), (-0.5, 0.8));
        assert_eq!((p.between(0.0, 0.4), p.between(0.95, 1.0)), ((0.0, 0.0), (0.0, 0.0)));
        let (a, b) = p.heard(0.1).unwrap();
        assert!((0.48..=0.5).contains(&a) && (0.9..0.92).contains(&b));
        // Past its end there is nothing.
        assert_eq!(p.between(1.0, 1.1), (0.0, 0.0));
        assert_eq!(Peaks::new(&[], &[]).between(0.0, 1.0), (0.0, 0.0));
    }

    /// The thread that loads a sound may come to run only after the sound was loaded or pushed out by others.
    #[test]
    fn a_late_thread_changes_nothing() {
        use std::sync::atomic::{AtomicU32, Ordering};
        static LOADS: AtomicU32 = AtomicU32::new(0);
        static STORE: Store<String> = Store::new(|name| {
            LOADS.fetch_add(1, Ordering::Relaxed);
            Some(name.into())
        });
        let held = STORE.loading.lock().unwrap();
        assert!(matches!(STORE.get("a"), Got::Loading));
        for name in ["b", "c", "d"] {
            STORE.put(Store::<String>::name(name), Some(None));
        }
        drop(held);
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert_eq!(LOADS.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn sounds_load_once_and_the_last_ones_are_kept() {
        use std::sync::atomic::{AtomicU32, Ordering};
        static LOADS: AtomicU32 = AtomicU32::new(0);
        static STORE: Store<String> = Store::new(|name| {
            LOADS.fetch_add(1, Ordering::Relaxed);
            (name != "none").then(|| name.into())
        });
        assert!(matches!(STORE.get("a"), Got::Loading));
        assert_eq!(STORE.wait("a").unwrap().as_str(), "a");
        assert!(matches!(STORE.get("a"), Got::Here(_)) && STORE.wait("none").is_none() && matches!(STORE.get("none"), Got::Missing));
        assert_eq!(LOADS.load(Ordering::Relaxed), 2);
        for name in ["b", "c", "d"] {
            STORE.wait(name);
        }
        STORE.wait("a");
        assert_eq!(LOADS.load(Ordering::Relaxed), 6);
    }
}
