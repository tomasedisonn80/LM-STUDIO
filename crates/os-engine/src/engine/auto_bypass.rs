// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Auto-bypass when silent, the original's "Smart disable" (spec: audio/auto-bypass.md): a mixer slot whose effect has
//! heard and put out silence for its hold time stops running the effect, and runs it again as soon as sound reaches it.
//! The switch is per slot (`os_model::MixerTrack::slot_cpu`, `PluginCpu::smart_disable`) and, over all of them, the program's Audio ▸ CPU setting.
//! How the original tells silence was not measured: the level and the hold times are Lemon Studio's.

/// The program-wide switch (Audio settings ▸ CPU ▸ Auto-bypass when silent), on by default.
#[cfg(not(test))]
static ENABLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

#[cfg(test)]
thread_local! {
    /// The switch, one per test thread: tests run side by side, and one turning it off turned it off for the engines
    /// of the others.
    static ENABLED: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

/// Turns auto-bypass on or off for every slot whose own switch is on (the program's setting).
#[cfg(not(test))]
pub fn set_enabled(on: bool) {
    ENABLED.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// The program's setting.
#[cfg(not(test))]
pub fn enabled() -> bool {
    ENABLED.load(std::sync::atomic::Ordering::Relaxed)
}

/// Turns auto-bypass on or off for this test thread.
#[cfg(test)]
pub fn set_enabled(on: bool) {
    ENABLED.with(|e| e.set(on));
}

/// This test thread's setting.
#[cfg(test)]
pub fn enabled() -> bool {
    ENABLED.with(|e| e.get())
}

/// A block whose samples all stay at or below this level counts as silent: -100 dBFS.
pub const SILENT: f32 = 1e-5;

/// The hold of a hosted plugin's slot, in seconds: hosted plugins are not asked for their tails, so they get a long one.
pub const HOSTED_HOLD: f32 = 4.0;

/// Whether every sample of `buf` is silent.
#[inline]
pub fn silent(buf: &[f32]) -> bool {
    #[cfg(target_arch = "x86_64")]
    if buf.len() >= 8 && is_x86_feature_detected!("avx2") {
        // SAFETY: AVX2 verified by runtime detection; loads stay within `buf.len()`.
        return unsafe { silent_avx2(buf) };
    }
    #[cfg(target_arch = "aarch64")]
    if buf.len() >= 4 {
        // SAFETY: NEON is baseline on aarch64; loads stay within `buf.len()`.
        return unsafe { silent_neon(buf) };
    }
    buf.iter().all(|x| x.abs() <= SILENT)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn silent_avx2(buf: &[f32]) -> bool {
    use std::arch::x86_64::*;
    let sign = _mm256_set1_ps(-0.0);
    let thr = _mm256_set1_ps(SILENT);
    let mut ptr = buf.as_ptr();
    let end = unsafe { ptr.add(buf.len() & !7) };
    while ptr < end {
        let v = unsafe { _mm256_loadu_ps(ptr) };
        let abs = _mm256_andnot_ps(sign, v);
        // `<=` with `_CMP_LE_OQ` returns all-1s only when finite and `<= SILENT` (matches `x.abs() <= SILENT` for NaNs too).
        if _mm256_movemask_ps(_mm256_cmp_ps::<_CMP_LE_OQ>(abs, thr)) != 0xFF {
            return false;
        }
        ptr = unsafe { ptr.add(8) };
    }
    buf[buf.len() & !7..].iter().all(|x| x.abs() <= SILENT)
}

#[cfg(target_arch = "aarch64")]
unsafe fn silent_neon(buf: &[f32]) -> bool {
    use std::arch::aarch64::*;
    let mut i = 0;
    let n = buf.len();
    unsafe {
        let thr = vdupq_n_f32(SILENT);
        while i + 4 <= n {
            let v = vld1q_f32(buf.as_ptr().add(i));
            let le = vcleq_f32(vabsq_f32(v), thr);
            if vminvq_u32(le) == 0 {
                return false;
            }
            i += 4;
        }
    }
    buf[i..].iter().all(|x| x.abs() <= SILENT)
}

/// How long a slot's input and output have been silent, in frames.
#[derive(Debug, Clone, Copy, Default)]
pub struct Quiet {
    frames: u64,
}

impl Quiet {
    /// Whether the effect may be skipped this block: its input is silent (`quiet_in`), and its input and output have
    /// been for `hold` frames (`None`: never skipped).
    pub fn skip(&self, quiet_in: bool, hold: Option<u64>) -> bool {
        quiet_in && hold.is_some_and(|h| self.frames >= h)
    }

    /// A block of `n` frames ran: silent in and out (`quiet`), or not, which starts the count again.
    pub fn note(&mut self, quiet: bool, n: usize) {
        self.frames = if quiet { self.frames.saturating_add(n as u64) } else { 0 };
    }

    /// Frames counted so far.
    pub fn frames(&self) -> u64 {
        self.frames
    }
}

/// A hold of `seconds` (plus the effect's own delay `delay`, in frames) at `rate`, in frames.
pub fn hold_frames(seconds: f32, rate: u32, delay: u32) -> u64 {
    (f64::from(seconds.max(0.0)) * f64::from(rate)).round() as u64 + u64::from(delay)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Silence is counted until the hold; sound in or out starts it again, and sound in always runs the effect.
    #[test]
    fn the_hold_counts_silent_blocks() {
        let mut q = Quiet::default();
        let hold = Some(hold_frames(1.0, 1000, 24));
        assert_eq!(hold, Some(1024));
        for _ in 0..7 {
            assert!(!q.skip(true, hold));
            q.note(true, 128);
        }
        assert!(!q.skip(true, hold), "896 frames");
        q.note(true, 128);
        assert!(q.skip(true, hold), "1024 frames");
        assert!(!q.skip(false, hold), "sound in");
        assert!(!q.skip(true, None), "never for an effect without a hold");
        q.note(false, 128);
        assert_eq!(q.frames(), 0);
        assert!(silent(&[0.0, 1e-5, -1e-5]) && !silent(&[0.0, 2e-5]));
    }
}
