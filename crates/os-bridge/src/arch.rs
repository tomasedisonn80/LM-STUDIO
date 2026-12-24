// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Which processor a plugin file is built for, read from the file without loading it, and which bridge it needs.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// A processor a plugin file or a program is built for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cpu {
    X86,
    X64,
    Arm64,
}

impl Cpu {
    /// This program's.
    pub const OWN: Option<Cpu> = if cfg!(target_arch = "x86") {
        Some(Cpu::X86)
    } else if cfg!(target_arch = "x86_64") {
        Some(Cpu::X64)
    } else if cfg!(target_arch = "aarch64") {
        Some(Cpu::Arm64)
    } else {
        None
    };

    /// As users know it.
    pub fn name(self) -> &'static str {
        match self {
            Cpu::X86 => "32-bit",
            Cpu::X64 => "64-bit Intel",
            Cpu::Arm64 => "64-bit ARM",
        }
    }
}

fn at(f: &mut File, pos: u64, n: usize) -> Option<Vec<u8>> {
    let mut b = vec![0; n];
    f.seek(SeekFrom::Start(pos)).ok()?;
    f.read_exact(&mut b).ok()?;
    Some(b)
}

fn u16_le(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}

fn u32_le(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

fn u32_be(b: &[u8], i: usize) -> u32 {
    u32_le(b, i).swap_bytes()
}

fn macho_cpu(c: u32) -> Option<Cpu> {
    match c {
        7 => Some(Cpu::X86),
        0x0100_0007 => Some(Cpu::X64),
        0x0100_000C => Some(Cpu::Arm64),
        _ => None,
    }
}

/// The processors library file `p` is built for (several for a universal Mac file); empty when it does not tell.
pub fn cpus(p: &Path) -> Vec<Cpu> {
    read(p).unwrap_or_default()
}

fn read(p: &Path) -> Option<Vec<Cpu>> {
    let mut f = File::open(p).ok()?;
    let h = at(&mut f, 0, 20)?;
    if h.starts_with(b"MZ") {
        let pe = u64::from(u32_le(&at(&mut f, 0x3C, 4)?, 0));
        let h = at(&mut f, pe, 6)?;
        let cpu = match u16_le(&h, 4) {
            0x014C => Cpu::X86,
            0x8664 => Cpu::X64,
            0xAA64 => Cpu::Arm64,
            _ => return None,
        };
        return h.starts_with(b"PE\0\0").then(|| vec![cpu]);
    }
    if h.starts_with(b"\x7FELF") {
        return Some(vec![match u16_le(&h, 18) {
            3 => Cpu::X86,
            62 => Cpu::X64,
            183 => Cpu::Arm64,
            _ => return None,
        }]);
    }
    match u32_be(&h, 0) {
        0xCFFA_EDFE | 0xCEFA_EDFE => macho_cpu(u32_le(&h, 4)).map(|c| vec![c]),
        magic @ (0xCAFE_BABE | 0xCAFE_BABF) => {
            let (n, size) = (u32_be(&h, 4).min(32) as usize, if magic == 0xCAFE_BABE { 20 } else { 32 });
            let table = at(&mut f, 8, n * size)?;
            Some((0..n).filter_map(|i| macho_cpu(u32_be(&table, i * size))).collect())
        }
        _ => None,
    }
}

/// The processor a bridge must be built for to load library file `p`; `None` when this program can load it itself, or
/// when the file does not tell.
pub fn foreign(p: &Path) -> Option<Cpu> {
    let built = cpus(p);
    if built.is_empty() || Cpu::OWN.is_none_or(|own| built.contains(&own)) {
        return None;
    }
    built.first().copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_tell_their_processor() {
        let p = std::env::temp_dir().join(format!("os-bridge-arch-{}", std::process::id()));
        let check = |bytes: &[u8], want: &[Cpu]| {
            std::fs::write(&p, bytes).unwrap();
            assert_eq!(cpus(&p), want);
        };
        let mut elf = b"\x7FELF".to_vec();
        elf.resize(64, 0);
        elf[18] = 3;
        check(&elf, &[Cpu::X86]);
        let mut pe = b"MZ".to_vec();
        pe.resize(0x80, 0);
        pe[0x3C] = 0x40;
        pe[0x40..0x46].copy_from_slice(&[b'P', b'E', 0, 0, 0x4C, 0x01]);
        check(&pe, &[Cpu::X86]);
        let mut thin = 0xFEED_FACFu32.to_le_bytes().to_vec();
        thin.extend(0x0100_0007u32.to_le_bytes());
        thin.resize(64, 0);
        check(&thin, &[Cpu::X64]);
        let mut fat = 0xCAFE_BABEu32.to_be_bytes().to_vec();
        fat.extend(2u32.to_be_bytes());
        for c in [0x0100_0007u32, 0x0100_000C] {
            fat.extend(c.to_be_bytes());
            fat.extend([0; 16]);
        }
        check(&fat, &[Cpu::X64, Cpu::Arm64]);
        check(b"not a library, but long enough", &[]);
        std::fs::write(&p, &elf).unwrap();
        assert_eq!(foreign(&p), (Cpu::OWN != Some(Cpu::X86)).then_some(Cpu::X86));
        let _ = std::fs::remove_file(p);
        // This very program is no stranger.
        assert_eq!(foreign(&std::env::current_exe().unwrap()), None);
    }
}
