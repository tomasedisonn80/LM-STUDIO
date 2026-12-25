// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Recording what comes into an effect, and the click that makes other effects ring ([`crate::Control::Record`],
//! [`crate::Control::Click`]). The recording starts with the first sound and ends by itself once it has died away.
//!
//! The editor makes the room and takes the sound out; between those it only reads the stage, so the audio thread always
//! gets the lock while it records.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Mutex, PoisonError};

/// The longest recording, in seconds: as long as an impulse can be.
const SECONDS: usize = os_engine::effects::convolver::LONGEST as usize;
/// A sound louder than this starts the recording (-80 dB).
const LOUD: f32 = 1e-4;
/// Silence is under this (-96 dB), and ends the recording after half a second.
const QUIET: f32 = 1.6e-5;

const IDLE: u8 = 0;
const WAITING: u8 = 1;
const RECORDING: u8 = 2;
const DONE: u8 = 3;

#[derive(Default)]
struct Take {
    frames: Vec<[f32; 2]>,
    /// The frames up to the last one that is not silent.
    sounding: usize,
    room: usize,
    pause: usize,
}

#[derive(Default)]
pub struct Capture {
    stage: AtomicU8,
    click: AtomicBool,
    take: Mutex<Take>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stage {
    #[default]
    Idle,
    Waiting,
    Recording,
}

impl Capture {
    pub fn stage(&self) -> Stage {
        match self.stage.load(Ordering::Acquire) {
            WAITING => Stage::Waiting,
            RECORDING => Stage::Recording,
            _ => Stage::Idle,
        }
    }

    /// Starts to wait for a sound, or ends a recording (one that has not begun is dropped).
    pub fn press(&self, rate: u32) {
        match self.stage.load(Ordering::Acquire) {
            IDLE => {
                let rate = rate as usize;
                *self.take.lock().unwrap_or_else(PoisonError::into_inner) =
                    Take { frames: Vec::with_capacity(rate * SECONDS), sounding: 0, room: rate * SECONDS, pause: rate / 2 };
                self.stage.store(WAITING, Ordering::Release);
            }
            _ => self.stage.store(DONE, Ordering::Release),
        }
    }

    /// Asks for one click in the effect's sound.
    pub fn click(&self) {
        self.click.store(true, Ordering::Release);
    }

    /// The finished recording, once.
    pub fn finished(&self) -> Option<Vec<f32>> {
        if self.stage.load(Ordering::Acquire) != DONE {
            return None;
        }
        let mut take = std::mem::take(&mut *self.take.lock().unwrap_or_else(PoisonError::into_inner));
        self.stage.store(IDLE, Ordering::Release);
        take.frames.truncate(take.sounding);
        Some(take.frames.into_iter().flatten().collect())
    }

    /// The audio thread: what comes into the effect.
    pub fn hear(&self, left: &[f32], right: &[f32]) {
        let stage = self.stage.load(Ordering::Acquire);
        if stage != WAITING && stage != RECORDING {
            return;
        }
        let Ok(mut take) = self.take.try_lock() else { return };
        let loud = |l: f32, r: f32| l.abs().max(r.abs());
        let from = match stage {
            RECORDING => 0,
            _ => match left.iter().zip(right).position(|(l, r)| loud(*l, *r) > LOUD) {
                Some(k) => k,
                None => return,
            },
        };
        let mut now = RECORDING;
        for (l, r) in left[from..].iter().zip(&right[from..]) {
            if take.frames.len() >= take.room || take.frames.len() - take.sounding >= take.pause {
                now = DONE;
                break;
            }
            take.frames.push([*l, *r]);
            if loud(*l, *r) > QUIET {
                take.sounding = take.frames.len();
            }
        }
        // The editor may have ended it meanwhile.
        _ = self.stage.compare_exchange(stage, now, Ordering::AcqRel, Ordering::Acquire);
    }

    /// The audio thread: adds the click that was asked for.
    pub fn add_click(&self, left: &mut [f32], right: &mut [f32]) {
        if let (Some(l), Some(r)) = (left.first_mut(), right.first_mut())
            && self.click.swap(false, Ordering::AcqRel)
        {
            *l += 1.0;
            *r += 1.0;
        }
    }
}

/// Where recordings go.
pub fn folder() -> Option<PathBuf> {
    os_paths::user_dir().map(|d| d.join("Recorded").join("Impulses"))
}

/// Writes a recording as a file with a name of its own.
pub fn save(folder: &Path, rate: u32, sound: &[f32]) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(folder)?;
    for n in 1.. {
        let path = folder.join(format!("Impulse {n}.wav"));
        let file = match std::fs::File::create_new(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            file => file?,
        };
        let mut file = std::io::BufWriter::new(file);
        os_engine::wav::write_f32_stereo(&mut file, rate, sound)?;
        std::io::Write::flush(&mut file)?;
        return Ok(path);
    }
    unreachable!()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recording_waits_for_a_sound_and_ends_after_it() {
        let c = Capture::default();
        let quiet = [0.0f32; 100];
        c.hear(&[1.0; 100], &quiet);
        assert_eq!((c.stage(), c.finished()), (Stage::Idle, None));
        c.press(1000);
        c.hear(&quiet, &quiet);
        assert_eq!(c.stage(), Stage::Waiting);
        // It starts at the click itself.
        let mut ring = quiet;
        (ring[40], ring[41], ring[60]) = (1.0, 0.5, 0.25);
        c.hear(&ring, &quiet);
        assert_eq!(c.stage(), Stage::Recording);
        for _ in 0..5 {
            assert!(c.finished().is_none());
            c.hear(&quiet, &quiet);
        }
        let sound = c.finished().unwrap();
        assert_eq!((sound.len(), sound[0], sound[1], sound[2], sound[40]), (42, 1.0, 0.0, 0.5, 0.25));
        assert_eq!(c.stage(), Stage::Idle);
    }

    #[test]
    fn a_recording_is_ended_by_hand_or_when_full() {
        let c = Capture::default();
        c.press(100);
        c.press(100);
        assert_eq!(c.finished(), Some(vec![]));
        c.press(100);
        for _ in 0..3 * SECONDS {
            c.hear(&[0.5; 50], &[0.5; 50]);
        }
        assert_eq!(c.finished().unwrap().len(), 2 * 100 * SECONDS);
    }

    #[test]
    fn a_click_is_one_sample_once() {
        let c = Capture::default();
        c.click();
        let (mut l, mut r) = ([0.0; 4], [0.0; 4]);
        c.add_click(&mut [], &mut []);
        c.add_click(&mut l, &mut r);
        c.add_click(&mut l, &mut r);
        assert_eq!((l, r), ([1.0, 0.0, 0.0, 0.0], [1.0, 0.0, 0.0, 0.0]));
    }

    #[test]
    fn recordings_do_not_overwrite_each_other() {
        let dir = std::env::temp_dir().join(format!("lemon-impulses-{}", std::process::id()));
        let paths = [0.5, 0.25].map(|x| save(&dir, 44100, &[x, x]).unwrap());
        assert_ne!(paths[0], paths[1]);
        assert!(paths.iter().all(|p| p.is_file()));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
