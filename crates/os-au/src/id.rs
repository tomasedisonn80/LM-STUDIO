// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! What an Audio Unit is known by: its type, subtype and manufacturer, four characters each.

use os_host::Kind;

pub const fn fourcc(b: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*b)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Code {
    pub kind: u32,
    pub subtype: u32,
    pub manufacturer: u32,
}

impl Code {
    /// The id Lemon Studio knows the plugin by: the three codes as 24 uppercase hex digits.
    pub fn id(self) -> String {
        format!("{:08X}{:08X}{:08X}", self.kind, self.subtype, self.manufacturer)
    }

    pub fn parse(id: &str) -> Option<Code> {
        if id.len() != 24 || !id.is_ascii() {
            return None;
        }
        let n = |i: usize| u32::from_str_radix(&id[i..i + 8], 16).ok();
        Some(Code { kind: n(0)?, subtype: n(8)?, manufacturer: n(16)? })
    }

    /// Instruments and generators go to channels, effects (with or without MIDI) to mixer slots.
    pub fn role(self) -> Kind {
        match &self.kind.to_be_bytes() {
            b"aumu" | b"augn" => Kind::Instrument,
            b"aufx" | b"aumf" => Kind::Effect,
            _ => Kind::Other,
        }
    }

    /// Whether it takes MIDI.
    pub fn hears_midi(self) -> bool {
        matches!(&self.kind.to_be_bytes(), b"aumu" | b"aumf")
    }
}

/// A component's name is "Vendor: Plugin".
pub fn split_name(full: &str) -> (String, String) {
    match full.split_once(':') {
        Some((v, n)) if !n.trim().is_empty() => (v.trim().into(), n.trim().into()),
        _ => (String::new(), full.trim().into()),
    }
}

/// A component's version number, 0xMMMMmmbb.
pub fn version_text(v: u32) -> String {
    format!("{}.{}.{}", v >> 16, v >> 8 & 0xFF, v & 0xFF)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_names_and_versions() {
        let c = Code { kind: fourcc(b"aumu"), subtype: fourcc(b"dls "), manufacturer: fourcc(b"appl") };
        assert_eq!(c.id(), "61756D75646C73206170706C");
        assert_eq!(Code::parse(&c.id()), Some(c));
        assert_eq!(Code::parse("61756D75"), None);
        assert_eq!((c.role(), c.hears_midi()), (Kind::Instrument, true));
        assert_eq!(Code { kind: fourcc(b"aufx"), ..c }.role(), Kind::Effect);
        assert_eq!(Code { kind: fourcc(b"aumi"), ..c }.role(), Kind::Other);
        assert_eq!(split_name("Apple: AULowpass"), ("Apple".into(), "AULowpass".into()));
        assert_eq!(split_name("Lonely"), ("".into(), "Lonely".into()));
        assert_eq!(version_text(0x0001_0203), "1.2.3");
    }
}
