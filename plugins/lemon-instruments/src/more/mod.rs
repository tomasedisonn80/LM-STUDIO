// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The remaining instruments: small synthesizers, drums, players of a sample, an image or a text, and a large eighties
//! polyphonic synthesizer.
//!
//! They stand in for FL Studio's Fruity DX10, Plucked!, BassDrum, Drumpad, Fruity Granulizer, Fruity Slicer 2, Wave
//! Traveller, BeepMap, Speech Synthesizer, Autogun and Kepler Exo. The controls follow the public manual pages; each
//! module says what is known of the saved state and what is Lemon Studio's own choice. See
//! `docs/plugins/more-instruments.md`.

pub mod bassdrum;
pub mod cutter;
pub mod drumpad;
pub mod fm;
pub mod grains;
pub mod image;
mod phonemes;
mod path;
pub mod pluck;
pub mod roulette;
pub mod speech;
mod tape;
pub mod traveler;
pub mod twelve;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deep::check::starts_well;

    #[test]
    fn each_starts_in_tune_and_ends() {
        starts_well::<fm::Fm10>();
        starts_well::<pluck::Pluck>();
        starts_well::<grains::Grains>();
        starts_well::<twelve::Twelve>();
    }
}
