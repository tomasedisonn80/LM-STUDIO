// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Recordings that were cut off: by a crash, a lost power or a full disk. While a take is written, a small record
//! says where its raw audio is and how to read it. The record goes when the take's WAVs are there. A record that no
//! running copy holds locked is a take that never got its WAV: the next start makes it (`recover_in`).

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

static NEXT: AtomicU64 = AtomicU64::new(0);

/// A take being written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Record {
    /// Its audio so far: stereo frames of 32-bit floats, no header.
    raw: PathBuf,
    /// The WAV it was to become.
    file: PathBuf,
    rate: u32,
}

/// Where the records are: beside the crash recovery's own.
pub fn folder() -> Option<PathBuf> {
    crate::backup::folder().map(|d| d.join(".recovery").join("recordings"))
}

/// Holds a take's record while it is written. Dropped without `done`, it leaves the record for the next start.
pub(super) struct Mark {
    index: PathBuf,
    lock: File,
}

impl Mark {
    /// Without a user folder, or when the record can't be written, the take is recorded all the same.
    pub fn new(raw: &Path, file: &Path, rate: u32) -> Option<Mark> {
        Self::new_in(&folder()?, raw, file, rate).inspect_err(|e| eprintln!("recording recovery: {e}")).ok()
    }

    fn new_in(dir: &Path, raw: &Path, file: &Path, rate: u32) -> io::Result<Mark> {
        fs::create_dir_all(dir)?;
        let clock = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let index = dir.join(format!("{}-{clock}-{}.json", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        let record = Record { raw: std::path::absolute(raw)?, file: std::path::absolute(file)?, rate };
        let lock = OpenOptions::new().read(true).write(true).create_new(true).open(index.with_extension("lock"))?;
        lock.lock()?;
        let mark = Mark { index, lock };
        if let Err(e) = crate::replace_file::replace(&mark.index, &serde_json::to_vec(&record)?) {
            mark.done();
            return Err(e);
        }
        Ok(mark)
    }

    /// The take has its WAVs, or there is nothing to keep.
    pub fn done(self) {
        let _ = fs::remove_file(&self.index);
        drop(self.lock);
        let _ = fs::remove_file(self.index.with_extension("lock"));
    }
}

/// What became of the takes that were cut off.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Recovered {
    pub files: Vec<PathBuf>,
    /// The raw files that could not be made into a WAV, and why. They stay for the next start.
    pub failed: Vec<(PathBuf, String)>,
}

/// Makes the WAV of every take in `dir` that no running copy is still writing.
pub fn recover_in(dir: &Path) -> Recovered {
    let mut out = Recovered::default();
    let Ok(entries) = fs::read_dir(dir) else { return out };
    let mut found: Vec<_> = entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
    found.sort();
    for index in found {
        let Ok(lock) = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(index.with_extension("lock")) else { continue };
        if lock.try_lock().is_err() {
            continue;
        }
        let Some(record) = fs::read(&index).ok().and_then(|b| serde_json::from_slice::<Record>(&b).ok()) else { continue };
        let mark = Mark { index, lock };
        match finish(&record) {
            Ok(Some(file)) => {
                out.files.push(file);
                mark.done();
            }
            Ok(None) => mark.done(),
            Err(e) => out.failed.push((record.raw, e.to_string())),
        }
    }
    out
}

/// The WAV of a cut-off take. None when no audio of it is left; its drive being away is an error.
fn finish(record: &Record) -> io::Result<Option<PathBuf>> {
    let frames = match fs::metadata(&record.raw) {
        Ok(m) => m.len() / 8,
        // Its folder is there and it is not: somebody removed it.
        Err(e) if e.kind() == io::ErrorKind::NotFound && record.raw.parent().is_some_and(Path::is_dir) => return Ok(None),
        Err(e) => return Err(e),
    };
    let takes = if frames == 0 {
        Vec::new()
    } else {
        let timing = super::CaptureTiming { bits: 32, ..Default::default() };
        super::finish_takes(&record.raw, &record.file, record.rate, 0, frames, &[], None, timing)?
    };
    let _ = fs::remove_file(&record.raw);
    Ok(takes.into_iter().next().map(|t| t.path))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("lemon-unfinished-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn take(d: &Path, frames: usize) -> (PathBuf, PathBuf) {
        let raw = d.join("Song.wav.part");
        let mut bytes: Vec<u8> = (0..frames).flat_map(|i| [i as f32 / 100.0, -0.5]).flat_map(f32::to_le_bytes).collect();
        // Cut off in the middle of a frame.
        bytes.extend([1, 2, 3]);
        fs::write(&raw, bytes).unwrap();
        (raw, d.join("Song.wav"))
    }

    #[test]
    fn a_take_cut_off_by_a_crash_gets_its_wav() {
        let d = dir("crash");
        let records = d.join("records");
        let (raw, file) = take(&d, 50);
        let mark = Mark::new_in(&records, &raw, &file, 44100).unwrap();
        assert_eq!(recover_in(&records), Recovered::default(), "still being recorded");
        drop(mark);
        let got = recover_in(&records);
        assert_eq!(got, Recovered { files: vec![file.clone()], failed: Vec::new() });
        let wave = os_engine::sample::load(&file).unwrap().to_stereo_f32();
        assert_eq!((wave.0.len(), wave.0[49], wave.1[49]), (50, 0.49, -0.5));
        assert!(!raw.exists());
        assert_eq!(fs::read_dir(&records).unwrap().count(), 0, "it is offered once");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_take_that_cannot_be_finished_stays() {
        let d = dir("stays");
        let records = d.join("records");
        let (raw, _) = take(&d, 50);
        drop(Mark::new_in(&records, &raw, &d.join("no such folder").join("Song.wav"), 44100).unwrap());
        let got = recover_in(&records);
        assert!(got.files.is_empty() && got.failed.len() == 1 && got.failed[0].0 == raw, "{got:?}");
        assert!(raw.exists());
        fs::create_dir(d.join("no such folder")).unwrap();
        assert_eq!(recover_in(&records).files.len(), 1, "the next start tries again");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_take_that_was_removed_is_forgotten() {
        let d = dir("removed");
        let records = d.join("records");
        let (raw, file) = take(&d, 50);
        drop(Mark::new_in(&records, &raw, &file, 44100).unwrap());
        fs::remove_file(&raw).unwrap();
        assert_eq!(recover_in(&records), Recovered::default());
        assert_eq!(fs::read_dir(&records).unwrap().count(), 0);
        fs::remove_dir_all(d).unwrap();
    }
}
