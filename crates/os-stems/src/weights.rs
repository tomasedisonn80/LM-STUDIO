// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The two models' weights: which files they are and where they come from. None are in the repository; they are
//! downloaded when first needed.
//!
//! Four stems: UMX-HQ, "Open-Unmix - A Reference Implementation for Music Source Separation" (Stöter, Uhlich, Liutkus,
//! Mitsufuji, JOSS 2019). Its authors published the weights on Zenodo under the MIT licence:
//! <https://zenodo.org/records/3370489>.
//!
//! Six stems: MVSep Mega 53 Stems by Roman Solovyev (ZFTurbo), who released its weights under the MIT licence and
//! confirmed it at <https://github.com/ZFTurbo/Music-Source-Separation-Training/issues/245>. The model knows 53
//! instruments and its file has 1.4 GB. Only the parts of five of them are fetched, as ranges of that file. The part
//! that all instruments share is spread all over the file, so it comes with the guitar's from a copy that holds just
//! those two (<https://huggingface.co/lumabeat/mvsep-mega53-guitar>, MIT; its values were compared with the original
//! file's and are the same).
//!
//! Every file is checked against its SHA-256 before it is used, so where the layers are in it can be known beforehand
//! and nothing in it has to be parsed.

use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::Kind;

/// One of a model's files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WeightFile {
    pub name: &'static str,
    pub url: &'static str,
    /// Its size in bytes.
    pub size: u64,
    /// Where it starts in what is at `url`, if it is only a part of that.
    pub start: Option<u64>,
    pub sha256: &'static str,
}

const FOUR: [WeightFile; 4] = [
    WeightFile {
        name: "vocals-b62c91ce.pth",
        url: "https://zenodo.org/api/records/3370489/files/vocals-b62c91ce.pth/content",
        size: 35_637_796,
        start: None,
        sha256: "b62c91cedbc7a066f1778ead5b5cecb377aa3a46a31af1cce7c5c8769339d083",
    },
    WeightFile {
        name: "drums-9619578f.pth",
        url: "https://zenodo.org/api/records/3370489/files/drums-9619578f.pth/content",
        size: 35_637_796,
        start: None,
        sha256: "9619578f885c54737cb0234f9f9a4a679ee4f31438fd77fd1dbe02bb16c2da0a",
    },
    WeightFile {
        name: "bass-8d85a5bd.pth",
        url: "https://zenodo.org/api/records/3370489/files/bass-8d85a5bd.pth/content",
        size: 35_637_796,
        start: None,
        sha256: "8d85a5bd3f996a8867fca0e8442e077e5a3f5ec747a6112742452a8f347b39c8",
    },
    WeightFile {
        name: "other-b52fbbf7.pth",
        url: "https://zenodo.org/api/records/3370489/files/other-b52fbbf7.pth/content",
        size: 35_637_796,
        start: None,
        sha256: "b52fbbf76479e752bd72e02304c602ac7802aa5bfbfb9cd12054b2695d5093ab",
    },
];

const MEGA53: &str = "https://github.com/ZFTurbo/Music-Source-Separation-Training/releases/download/v1.0.21/mvsep_mega_model_bs_roformer_53_stems_v1.ckpt";

const SIX: [WeightFile; 5] = [
    WeightFile {
        name: "mega53-guitar.safetensors",
        url: "https://huggingface.co/lumabeat/mvsep-mega53-guitar/resolve/ba42e7dec9f73631b3a89a3d0c365a5c21bd487c/mvsep_mega53_guitar.safetensors",
        size: 77_455_608,
        start: None,
        sha256: "24fbd2bd29f134f94cb2396e5f43d6b8dcbcef621ae75783275b1c9c281c6fec",
    },
    WeightFile {
        name: "mega53-vocals.part",
        url: MEGA53,
        size: 26_982_528,
        start: Some(297_063_904),
        sha256: "9e236281fea01a84315a4cb6c6e32a4defc86ed91de9cc153fe2da4b48a7537b",
    },
    WeightFile {
        name: "mega53-drums.part",
        url: MEGA53,
        size: 26_033_152,
        start: Some(722_186_016),
        sha256: "338bd8cd583180ba954db2a118c95b1bfdefb6c7d57ece762536a160a7a5196f",
    },
    WeightFile {
        name: "mega53-bass.part",
        url: MEGA53,
        size: 30_026_496,
        start: Some(420_072_544),
        sha256: "8da9a8ebc8bbeb0b16054e13560966042636b0cf4af24f224999ae56db0b3cb7",
    },
    WeightFile {
        name: "mega53-piano.part",
        url: MEGA53,
        size: 27_231_104,
        start: Some(1_216_106_016),
        sha256: "162968ac20ed5b0007ac126f04a198c6bfd8574ec5fbedba55e556bf6e5f2dfc",
    },
];

impl Kind {
    /// The model's files: one per stem in the order of [`crate::Stem::ALL`], or in the order [`crate::bands`] takes them.
    pub fn files(self) -> &'static [WeightFile] {
        match self {
            Kind::Four => &FOUR,
            Kind::Six => &SIX,
        }
    }
}

/// Whether `bytes` are the file `f` names.
pub fn is_genuine(f: &WeightFile, bytes: &[u8]) -> bool {
    let sum: String = Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect();
    sum == f.sha256
}

/// The files that `dir` does not have, or has at another size (an interrupted download).
pub fn missing(kind: Kind, dir: &Path) -> Vec<WeightFile> {
    kind.files().iter().copied().filter(|f| std::fs::metadata(dir.join(f.name)).map_or(true, |m| m.len() != f.size)).collect()
}

/// Puts a downloaded file into `dir`, in one step, once it proves to be the right one.
pub fn install(dir: &Path, f: &WeightFile, bytes: &[u8]) -> io::Result<PathBuf> {
    if !is_genuine(f, bytes) {
        return Err(io::Error::new(io::ErrorKind::InvalidData, format!("{} is not the published file", f.name)));
    }
    std::fs::create_dir_all(dir)?;
    let part = dir.join(format!("{}.{}.part", f.name, std::process::id()));
    std::fs::write(&part, bytes)?;
    let path = dir.join(f.name);
    std::fs::rename(&part, &path).inspect_err(|_| {
        let _ = std::fs::remove_file(&part);
    })?;
    Ok(path)
}

pub(crate) fn read(dir: &Path, f: &WeightFile) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::with_capacity(f.size as usize);
    File::open(dir.join(f.name))?.take(f.size + 1).read_to_end(&mut bytes)?;
    if !is_genuine(f, &bytes) {
        return Err(io::Error::new(io::ErrorKind::InvalidData, format!("{} is damaged", f.name)));
    }
    Ok(bytes)
}

/// Byte offsets of the layers in each file of the four-stem model (saved by PyTorch), in the order [`crate::net::Net::new`] takes them: the input's mean and
/// scale, the output's scale and mean, the first dense layer and its normalisation (weight, bias, mean, variance), the
/// recurrent layers (three, each forwards then backwards: input weights, state weights, their two biases), and the
/// other two dense layers with their normalisations.
pub(crate) const OFFSETS: [[usize; 43]; 4] = [
    [
        27216756, 27222712, 27228668, 27236872, 21060380, 21031616, 6632, 21050068, 5263904, 10529392,
        17881768, 18930352, 13679240, 13683344, 12626552, 13675136, 1061376, 1065480, 8688, 1057272, 3162640,
        3166744, 7367224, 8415808, 5265960, 5270064, 9476704, 10525288, 15780504, 15784608, 8419912, 9468496,
        9472600, 18934456, 21056268, 21052156, 21058324, 21054212, 27245092, 27151140, 27167540, 27183940,
        27200340,
    ],
    [
        22977280, 22983236, 22989192, 22997396, 16837304, 2120216, 4221504, 4223560, 2122272, 4225616, 18944,
        1067528, 10736, 2124344, 1071632, 14840, 6632, 23026100, 25123260, 23021996, 26171844, 26175948,
        28273108, 29321692, 29325796, 29329900, 31427060, 32475644, 32479748, 32483852, 34581012, 35629596,
        35633700, 14723744, 6322776, 6324832, 6326888, 6328944, 6331016, 16820904, 22928064, 22960864,
        22944464,
    ],
    [
        35609484, 35615440, 35621396, 35629600, 5274188, 8704, 3156504, 3158560, 6632, 10760, 2107920,
        19765900, 19774108, 19778212, 21875372, 19770004, 25021116, 22923956, 25025220, 26073804, 26077908,
        26082012, 28179172, 29227756, 29248260, 29252364, 31349524, 32398108, 32402212, 32406316, 34503476,
        35552060, 35556164, 3177028, 11367004, 11369060, 11364948, 11371116, 11373188, 35560268, 29231860,
        35576668, 35593068,
    ],
    [
        14580372, 14586328, 14592284, 14600488, 23044, 14608692, 14610748, 14612804, 14614860, 14616932,
        16714092, 17762676, 17766780, 18823572, 20920732, 21969316, 18819468, 21973420, 17770884, 24070580,
        24074684, 24078788, 26175948, 27224532, 27228636, 27232740, 29329900, 30378484, 30382588, 30386692,
        32483852, 33532436, 33536540, 33540644, 6113804, 6115860, 6117916, 6119972, 6122044, 14514756,
        14531156, 14547556, 14563956,
    ],
];
