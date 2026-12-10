// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Compiles the factory presets in (`crate::presets`) and rebuilds when the release workflow's version or channel
//! changes (`crate::version`; `cfg(lemon_nightly)` when `LEMON_CHANNEL` is `nightly`).

use std::path::PathBuf;

/// Compact zero-dep LZSS compressor (4 KiB window, 3..=18 byte matches) to shrink embedded factory presets.
fn lzss_compress(src: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(src.len() / 2);
    let mut i = 0usize;
    while i < src.len() {
        let flag_pos = out.len();
        out.push(0);
        let mut flags = 0u8;
        for bit in 0..8 {
            if i >= src.len() {
                break;
            }
            let win_start = i.saturating_sub(4096);
            let max_len = (src.len() - i).min(18);
            let mut best_len = 0usize;
            let mut best_dist = 0usize;
            if max_len >= 3 {
                let (b0, b1, b2) = (src[i], src[i + 1], src[i + 2]);
                let mut j = i;
                while j > win_start {
                    j -= 1;
                    if src[j] == b0 && src[j + 1] == b1 && src[j + 2] == b2 {
                        let mut len = 3;
                        while len < max_len && src[j + len] == src[i + len] {
                            len += 1;
                        }
                        if len > best_len {
                            best_len = len;
                            best_dist = i - j;
                            if len == max_len {
                                break;
                            }
                        }
                    }
                }
            }
            if best_len >= 3 {
                flags |= 1 << bit;
                let token = (((best_len - 3) as u16) << 12) | ((best_dist - 1) as u16);
                out.extend_from_slice(&token.to_le_bytes());
                i += best_len;
            } else {
                out.push(src[i]);
                i += 1;
            }
        }
        out[flag_pos] = flags;
    }
    out
}

/// The factory presets in `factory-presets/<plugin>/[<folder>/]<name>.ospreset`, packed into contiguous name/data blobs
/// with a relocation-free integer index for `presets.rs` (spec: plugins/presets.md "Factory presets").
fn factory_presets() {
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("factory-presets");
    println!("cargo:rerun-if-changed={}", root.display());
    let mut found: Vec<(String, PathBuf)> = Vec::new();
    let files = |dir: &std::path::Path| -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = std::fs::read_dir(dir).map(|rd| rd.flatten().map(|e| e.path()).collect()).unwrap_or_default();
        v.sort();
        v
    };
    let name = |p: &std::path::Path| p.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let preset = |p: &std::path::Path| p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("ospreset"));
    for plugin in files(&root).into_iter().filter(|p| p.is_dir()) {
        for p in files(&plugin) {
            if preset(&p) {
                found.push((format!("{}/{}", name(&plugin), name(&p)), p));
            } else if p.is_dir() {
                for q in files(&p).into_iter().filter(|q| preset(q)) {
                    found.push((format!("{}/{}/{}", name(&plugin), name(&p), name(&q)), q));
                }
            }
        }
    }
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let mut names = String::new();
    let mut data = Vec::new();
    let mut index = String::from("static FACTORY_INDEX: &[(u32, u16, u32, u32, u32)] = &[\n");
    for (rel, path) in found {
        println!("cargo:rerun-if-changed={}", path.display());
        let raw = std::fs::read(&path).unwrap();
        let comp = lzss_compress(&raw);
        let name_off = names.len() as u32;
        let name_len = rel.len() as u16;
        names.push_str(&rel);
        let data_off = data.len() as u32;
        let comp_len = comp.len() as u32;
        let raw_len = raw.len() as u32;
        data.extend_from_slice(&comp);
        index.push_str(&format!("    ({name_off}, {name_len}, {data_off}, {comp_len}, {raw_len}),\n"));
    }
    index.push_str("];\n");
    std::fs::write(out_dir.join("factory_names.bin"), names).unwrap();
    std::fs::write(out_dir.join("factory_data.bin"), data).unwrap();
    std::fs::write(out_dir.join("factory_presets.rs"), index).unwrap();
}

fn main() {
    factory_presets();
    println!("cargo:rerun-if-env-changed=LEMON_VERSION");
    println!("cargo::rustc-check-cfg=cfg(lemon_nightly)");
    println!("cargo:rerun-if-env-changed=LEMON_CHANNEL");
    if std::env::var("LEMON_CHANNEL").is_ok_and(|c| c == "nightly") {
        println!("cargo::rustc-cfg=lemon_nightly");
    }
}
