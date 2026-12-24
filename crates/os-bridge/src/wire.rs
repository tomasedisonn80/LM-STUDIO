// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! How values travel between the two processes: little-endian, fixed widths, no pointers. The reader never trusts the
//! other side: a message that is too short reads as zeros and is marked `bad`.

#[derive(Default)]
pub struct Writer(pub Vec<u8>);

impl Writer {
    pub fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    pub fn bool(&mut self, v: bool) {
        self.0.push(u8::from(v));
    }
    pub fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    pub fn u64(&mut self, v: u64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    pub fn f32(&mut self, v: f32) {
        self.u32(v.to_bits());
    }
    pub fn f64(&mut self, v: f64) {
        self.u64(v.to_bits());
    }
    pub fn bytes(&mut self, v: &[u8]) {
        self.u32(v.len() as u32);
        self.0.extend_from_slice(v);
    }
    pub fn str(&mut self, v: &str) {
        self.bytes(v.as_bytes());
    }
    pub fn opt<T>(&mut self, v: Option<T>, f: impl FnOnce(&mut Self, T)) {
        self.bool(v.is_some());
        if let Some(v) = v {
            f(self, v);
        }
    }
    pub fn list<T>(&mut self, v: &[T], mut f: impl FnMut(&mut Self, &T)) {
        self.u32(v.len() as u32);
        for x in v {
            f(self, x);
        }
    }
    /// Samples, without their count.
    pub fn samples(&mut self, v: &[f32]) {
        self.0.reserve(v.len() * 4);
        self.0.extend(v.iter().flat_map(|x| x.to_le_bytes()));
    }
}

pub struct Reader<'a> {
    data: &'a [u8],
    pub bad: bool,
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Reader { data, bad: false }
    }
    fn take(&mut self, n: usize) -> &'a [u8] {
        if n > self.data.len() {
            self.bad = true;
            self.data = &[];
            return &[];
        }
        let (a, b) = self.data.split_at(n);
        self.data = b;
        a
    }
    fn array<const N: usize>(&mut self) -> [u8; N] {
        self.take(N).try_into().unwrap_or([0; N])
    }
    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }
    pub fn u8(&mut self) -> u8 {
        self.array::<1>()[0]
    }
    pub fn bool(&mut self) -> bool {
        self.u8() != 0
    }
    pub fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.array())
    }
    pub fn u64(&mut self) -> u64 {
        u64::from_le_bytes(self.array())
    }
    pub fn f32(&mut self) -> f32 {
        f32::from_bits(self.u32())
    }
    pub fn f64(&mut self) -> f64 {
        f64::from_bits(self.u64())
    }
    pub fn bytes(&mut self) -> &'a [u8] {
        let n = self.u32() as usize;
        self.take(n)
    }
    pub fn str(&mut self) -> String {
        String::from_utf8_lossy(self.bytes()).into_owned()
    }
    pub fn opt<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> Option<T> {
        self.bool().then(|| f(self))
    }
    pub fn list<T>(&mut self, mut f: impl FnMut(&mut Self) -> T) -> Vec<T> {
        let n = self.u32();
        let mut v = Vec::new();
        for _ in 0..n {
            let x = f(self);
            if self.bad {
                break;
            }
            v.push(x);
        }
        v
    }
    /// Fills `out`; all or nothing.
    pub fn samples(&mut self, out: &mut [f32]) {
        let b = self.take(out.len() * 4);
        for (o, c) in out.iter_mut().zip(b.chunks_exact(4)) {
            *o = f32::from_le_bytes([c[0], c[1], c[2], c[3]]);
        }
    }
    /// What is left.
    pub fn rest(&self) -> &'a [u8] {
        self.data
    }
    /// Whether `n` more samples are there.
    pub fn has_samples(&self, n: usize) -> bool {
        n.checked_mul(4).is_some_and(|b| b <= self.data.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_round_trip() {
        let mut w = Writer::default();
        w.str("é");
        w.opt(Some(2.5f64), |w, v| w.f64(v));
        w.opt(None::<u32>, |w, v| w.u32(v));
        w.list(&[1u32, 2], |w, v| w.u32(*v));
        w.samples(&[0.5, -1.0]);
        let mut r = Reader::new(&w.0);
        assert_eq!(r.str(), "é");
        assert_eq!(r.opt(|r| r.f64()), Some(2.5));
        assert_eq!(r.opt(|r| r.u32()), None);
        assert_eq!(r.list(|r| r.u32()), [1, 2]);
        let mut s = [0.0; 2];
        r.samples(&mut s);
        assert_eq!(s, [0.5, -1.0]);
        assert!(r.is_empty() && !r.bad);
    }

    /// A damaged message neither panics nor makes the reader allocate what it claims to hold.
    #[test]
    fn short_messages_are_bad() {
        let mut r = Reader::new(&[0xFF; 4]);
        assert!(r.list(|r| r.u64()).is_empty());
        assert!(r.bad);
        let mut r = Reader::new(&[0xFF, 0xFF, 0xFF, 0x7F, 1]);
        assert_eq!(r.bytes(), b"");
        assert!(r.bad);
    }
}
