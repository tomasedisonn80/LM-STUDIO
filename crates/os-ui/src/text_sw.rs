// Copyright (C) 2026 ItsAlphaNeon
// Copyright (C) 2026 thacer13
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Text on Linux and macOS: outlines through swash (TrueType hinting, quarter-pixel pen positions, blending in a
//! gamma of 1.8) in the Barlow family (SIL OFL 1.1, see `fonts/Barlow/OFL.txt`), which stays crisp at the
//! fractional scales Wayland and X11 desktops run at.
//!
//! It keeps the layout model of the portable engine (Cuprum's cell height and baseline, `Font::width` as
//! an average character width), so the layouts measured for Cuprum hold: Barlow is sized so that its
//! capitals are as tall as Cuprum's and fitted to Cuprum's average width. Bold text uses the family's
//! semibold, strongly condensed text its narrow cut, and digits are tabular so a counting number keeps
//! its width. `OPENSTUDIO_TEXT=cuprum` brings back the portable engine with Cuprum.
//!
//! Barlow has Latin only: other characters are drawn in Cuprum (Cyrillic, Greek) or, failing that, in a system font
//! that has them (`fallback.rs`), sized to the same capital height and on the same baseline.

use std::collections::HashMap;
use std::hash::BuildHasherDefault;
use std::sync::OnceLock;

use os_theme::Color;
use swash::scale::{Render, ScaleContext, Source};
use swash::zeno::{Format, Transform, Vector};
use swash::FontRef;
#[cfg(test)]
use tiny_skia::Pixmap;

use crate::cache::Fx;

use super::fallback;
use super::{ClipPx, Face, Font, Surface, CUPRUM};

type FxMap<K, V> = HashMap<K, V, BuildHasherDefault<Fx>>;

struct GammaTables {
    to_lin: [u16; 256],
    from_lin: [u8; 4096],
}

fn gamma_tables() -> &'static GammaTables {
    static TABLES: OnceLock<GammaTables> = OnceLock::new();
    TABLES.get_or_init(|| {
        let mut to_lin = [0u16; 256];
        for (i, v) in to_lin.iter_mut().enumerate() {
            *v = ((i as f32 / 255.0).powf(GAMMA) * 4095.0).round() as u16;
        }
        let mut from_lin = [0u8; 4096];
        for (i, v) in from_lin.iter_mut().enumerate() {
            *v = ((i as f32 / 4095.0).powf(1.0 / GAMMA) * 255.0).round() as u8;
        }
        GammaTables { to_lin, from_lin }
    })
}

/// Cached per-(Font, scale_bits) ASCII character advances, widest tabular digit width, and direct glyph pool indices.
struct AsciiAdv {
    adv: [f32; 128],
    widest_digit: f32,
    /// Direct index into `Sw::glyph_pool` for `(ascii_byte << 2) | phase` (`u32::MAX` = not yet rasterized).
    glyph_idx: [u32; 128 * 4],
}

static REGULAR: &[u8] = include_bytes!("../fonts/Barlow/BarlowSemiCondensed-Regular.ttf");
static SEMIBOLD: &[u8] = include_bytes!("../fonts/Barlow/BarlowSemiCondensed-SemiBold.ttf");
static NARROW: &[u8] = include_bytes!("../fonts/Barlow/BarlowCondensed-Medium.ttf");
/// The space text is blended in.
const GAMMA: f32 = 1.8;

/// Segoe UI's baseline (see the portable engine).
const SEGOE_UI: (f32, f32) = (2210.0 / 2048.0, 514.0 / 2048.0);
/// Synthetic italic slant.
const SLANT: f32 = 0.21;
/// Positions per pixel a glyph is rendered at.
const PHASES: f32 = 4.0;
/// Cap on cached rasterized glyphs so memory stays bounded across font sizes and scales.
const MAX_GLYPHS: usize = 4096;

#[inline(always)]
fn div255_lin(x: u32) -> usize {
    ((u64::from(x) * 0x8080_8081) >> 39) as usize
}

struct Glyph {
    cov: Vec<u8>,
    /// Non-zero `(x_start, x_end)` column span per row so `Sw::draw` skips empty margins in a single sequential pass.
    row_spans: Box<[(u16, u16)]>,
    w: usize,
    h: usize,
    left: i32,
    top: i32,
}

struct FaceData {
    font: FontRef<'static>,
    /// Em factor that makes this face's capitals as tall as Cuprum's.
    size_k: f32,
    /// Average advance (em, after `size_k`) of the fitting sample at the default axis values.
    avg: f32,
}

pub struct Sw {
    ctx: ScaleContext,
    regular: FaceData,
    bold: FaceData,
    narrow: FaceData,
    /// Cuprum's win ascent / descent and average character width (em): the layout's reference.
    ui: (f32, f32),
    ref_avg: f32,
    /// Cuprum's average advance over the fitting sample (em).
    ref_sample: f32,
    tables: &'static GammaTables,
    /// Contiguous pool of rasterized glyphs indexed by `AsciiAdv::glyph_idx` (ASCII) and `glyphs` (non-ASCII).
    glyph_pool: Vec<Glyph>,
    glyphs: FxMap<(char, Font, u32, u8), u32>,
    ascii_adv: FxMap<(Font, u32), Box<AsciiAdv>>,
    advances: FxMap<(char, Font, u32), f32>,
    /// Cuprum's capital height (em): fallback faces are sized to it.
    cap_ref: f32,
    /// Faces for characters Barlow lacks: Cuprum first, then system fonts as characters need them (by their bytes'
    /// address and face index, so a font is loaded once).
    fallbacks: Vec<((usize, u32), FaceData)>,
    /// The fallback face that draws a character Barlow lacks (`None`: none has it).
    covers: FxMap<char, Option<usize>>,
}

/// Where a character's glyph comes from: the face, its em factor, the horizontal factor and the glyph id.
type Pick = (FontRef<'static>, f32, f32, u16);

/// Text the widths are fitted on: the mix of letters and digits the UI's labels have.
const SAMPLE: &str = "Channel rack Mixer Playlist Insert 12 Master Volume 100% Pattern 3 Tempo 140.000";

fn face(data: &'static [u8], cap_ref: f32) -> Result<FaceData, String> {
    face_at((data, 0), cap_ref)
}

fn face_at((data, index): fallback::Source, cap_ref: f32) -> Result<FaceData, String> {
    let font = FontRef::from_index(data, index as usize).ok_or("not a font swash can read")?;
    let m = font.metrics(&[]);
    let upem = f32::from(m.units_per_em).max(1.0);
    let cap = if m.cap_height > 0.0 { m.cap_height / upem } else { 0.7 };
    let size_k = if cap_ref > 0.0 { cap_ref / cap } else { 1.0 };
    let gm = font.glyph_metrics(&[]);
    let cm = font.charmap();
    let total: f32 = SAMPLE.chars().map(|c| gm.advance_width(cm.map(c))).sum();
    let avg = total / upem / SAMPLE.chars().count() as f32 * size_k;
    Ok(FaceData { font, size_k, avg })
}

/// Faces an engine holds (regular, semibold, narrow): its fonts in the CPU panel's Misc reading.
const FACES: usize = 3;

impl Drop for Sw {
    fn drop(&mut self) {
        super::FONTS.fetch_sub(FACES + self.fallbacks.len(), std::sync::atomic::Ordering::Relaxed);
    }
}

impl Sw {
    pub fn new() -> Result<Sw, String> {
        let (asc, desc, ref_avg) = super::portable::os2(CUPRUM).ok_or("the UI font has no OS/2 metrics")?;
        let cuprum = face(CUPRUM, 0.0)?;
        let cm = cuprum.font.metrics(&[]);
        let cap_ref = cm.cap_height / f32::from(cm.units_per_em);
        let fitted = face(CUPRUM, cap_ref)?;
        let sw = Sw {
            ctx: ScaleContext::new(),
            ref_sample: cuprum.avg,
            cap_ref,
            fallbacks: vec![((CUPRUM.as_ptr() as usize, 0), fitted)],
            covers: FxMap::default(),
            regular: face(REGULAR, cap_ref)?,
            bold: face(SEMIBOLD, cap_ref)?,
            narrow: face(NARROW, cap_ref)?,
            ui: (asc, desc),
            ref_avg,
            tables: gamma_tables(),
            glyph_pool: Vec::with_capacity(256),
            glyphs: FxMap::default(),
            ascii_adv: FxMap::default(),
            advances: FxMap::default(),
        };
        super::FONTS.fetch_add(FACES + 1, std::sync::atomic::Ordering::Relaxed);
        Ok(sw)
    }

    /// The fallback face that has `c`, loading a system font the first time a character needs one.
    fn cover(&mut self, c: char) -> Option<usize> {
        if let Some(i) = self.covers.get(&c) {
            return *i;
        }
        let has = |font: &FontRef<'static>| font.charmap().map(c) != 0;
        let mut found = self.fallbacks.iter().position(|(_, fd)| has(&fd.font));
        if found.is_none()
            && let Some(src) = fallback::find(c, |src| FontRef::from_index(src.0, src.1 as usize).is_some_and(|f| has(&f)))
        {
            let id = (src.0.as_ptr() as usize, src.1);
            found = self.fallbacks.iter().position(|(k, _)| *k == id);
            if found.is_none()
                && let Ok(fd) = face_at(src, self.cap_ref)
            {
                self.fallbacks.push((id, fd));
                super::FONTS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                found = Some(self.fallbacks.len() - 1);
            }
        }
        self.covers.insert(c, found);
        found
    }

    /// The face, size and glyph `c` is drawn with: the request's own face, else the first fallback face that has it,
    /// condensed as much as the request's face is (against its own fitted width, at most to the natural width).
    fn pick(&mut self, c: char, f: Font, scale: f32) -> Pick {
        let (which, k) = self.setup(f, scale);
        let fd = self.face(which);
        let (font, size_k, avg) = (fd.font, fd.size_k, fd.avg);
        let id = font.charmap().map(c);
        if id != 0 || c.is_control() || c.is_whitespace() {
            return (font, size_k, k, id);
        }
        match self.cover(c) {
            Some(i) => {
                let fb = &self.fallbacks[i].1;
                let k = (k * avg / fb.avg.max(1e-3)).clamp(0.3, 1.0);
                (fb.font, fb.size_k, k, fb.font.charmap().map(c))
            }
            None => (font, size_k, k, 0),
        }
    }

    /// The em height in device pixels (rounded, as the layouts expect).
    fn px(f: Font, scale: f32) -> f32 {
        (f32::from(f.size) * scale).round().max(1.0)
    }

    fn vm(&self, f: Font) -> (f32, f32) {
        match f.face {
            Face::Ui => self.ui,
            Face::Light => SEGOE_UI,
        }
    }

    /// How a font request is set up: which face (0 regular, 1 bold, 2 narrow) and the horizontal factor
    /// left for the outline transform.
    fn setup(&self, f: Font, scale: f32) -> (u8, f32) {
        let mut which = u8::from(f.bold);
        let fd = self.face(which);
        // Horizontal factor wanted against the face's own width.
        let mut k = if f.width != 0 {
            let want = (f32::from(f.width) * scale).round().max(1.0);
            (want / (self.ref_avg * Self::px(f, scale))).clamp(0.3, 2.0) * self.ref_sample / fd.avg
        } else {
            self.ref_sample / fd.avg
        };
        // A strong squeeze thins the stems with the letters: the narrow cut is drawn for that width.
        if !f.bold && k < 0.9 {
            k *= fd.avg / self.narrow.avg;
            which = 2;
        }
        (which, k)
    }

    fn face(&self, which: u8) -> &FaceData {
        match which {
            1 => &self.bold,
            2 => &self.narrow,
            _ => &self.regular,
        }
    }

    /// Ensures the flat ASCII advance & glyph index table exists for `(f, scale)`.
    fn ensure_ascii(&mut self, f: Font, scale: f32) -> &AsciiAdv {
        let key = (f, scale.to_bits());
        if !self.ascii_adv.contains_key(&key) {
            if self.ascii_adv.len() > 256 {
                self.ascii_adv.clear();
            }
            let (which, k) = self.setup(f, scale);
            let fd = self.face(which);
            let (font, size_k) = (fd.font, fd.size_k);
            let gm = font.glyph_metrics(&[]).scale(Self::px(f, scale) * size_k);
            let cm = font.charmap();
            let mut adv = [0.0f32; 128];
            for code in 0u8..128u8 {
                let c = code as char;
                let id = cm.map(c);
                adv[usize::from(code)] = if id != 0 || c.is_control() || c.is_whitespace() {
                    gm.advance_width(id) * k
                } else {
                    let (fnt, sk, fk, gid) = self.pick(c, f, scale);
                    fnt.glyph_metrics(&[]).scale(Self::px(f, scale) * sk).advance_width(gid) * fk
                };
            }
            let mut widest_digit = 0.0f32;
            for b in b'0'..=b'9' {
                widest_digit = widest_digit.max(adv[usize::from(b)]);
            }
            self.ascii_adv.insert(key, Box::new(AsciiAdv { adv, widest_digit, glyph_idx: [u32::MAX; 128 * 4] }));
        }
        &self.ascii_adv[&key]
    }

    /// Digits are tabular: each takes the widest digit's advance and sits in its middle, so a number that
    /// counts does not change its width. Returns (advance, offset of the glyph inside it).
    #[inline]
    fn advance(&mut self, c: char, f: Font, scale: f32) -> (f32, f32) {
        if c.is_ascii() {
            let tbl = self.ensure_ascii(f, scale);
            let own = tbl.adv[c as usize];
            if c.is_ascii_digit() {
                let widest = tbl.widest_digit;
                return (widest, (widest - own) * 0.5);
            }
            return (own, 0.0);
        }
        let own = self.own_advance(c, f, scale);
        (own, 0.0)
    }

    fn own_advance(&mut self, c: char, f: Font, scale: f32) -> f32 {
        let key = (c, f, scale.to_bits());
        if let Some(a) = self.advances.get(&key) {
            return *a;
        }
        if self.advances.len() > 2048 {
            self.advances.clear();
        }
        let (font, size_k, k, id) = self.pick(c, f, scale);
        let gm = font.glyph_metrics(&[]).scale(Self::px(f, scale) * size_k);
        let a = gm.advance_width(id) * k;
        self.advances.insert(key, a);
        a
    }

    #[cold]
    fn rasterize_into_pool(&mut self, c: char, f: Font, scale: f32, phase: u8) -> u32 {
        if self.glyph_pool.len() >= MAX_GLYPHS {
            self.glyph_pool.clear();
            self.glyphs.clear();
            for tbl in self.ascii_adv.values_mut() {
                tbl.glyph_idx.fill(u32::MAX);
            }
        }
        let (font, size_k, k, id) = self.pick(c, f, scale);
        let px = Self::px(f, scale) * size_k;
        // The light face (the song position digits) has no cut of its own here: the regular stands in.
        let mut scaler = self.ctx.builder(font).size(px).hint(true).build();
        let mut r = Render::new(&[Source::Outline]);
        r.format(Format::Alpha);
        r.offset(Vector::new(f32::from(phase) / PHASES, 0.0));
        let slant = if f.italic { SLANT } else { 0.0 };
        if (k - 1.0).abs() > 1e-3 || f.italic {
            r.transform(Some(Transform::new(k, 0.0, slant, 1.0, 0.0, 0.0)));
        }
        let g = match r.render(&mut scaler, id) {
            Some(img) => {
                let w = img.placement.width as usize;
                let h = img.placement.height as usize;
                let mut row_spans = Vec::with_capacity(h);
                for ly in 0..h {
                    let row = &img.data[ly * w..(ly + 1) * w];
                    let mut rs = 0usize;
                    while rs < w && row[rs] == 0 {
                        rs += 1;
                    }
                    let mut re = w;
                    while re > rs && row[re - 1] == 0 {
                        re -= 1;
                    }
                    row_spans.push((rs as u16, re as u16));
                }
                Glyph {
                    w,
                    h,
                    left: img.placement.left,
                    top: img.placement.top,
                    cov: img.data,
                    row_spans: row_spans.into_boxed_slice(),
                }
            }
            None => Glyph { cov: Vec::new(), row_spans: Box::new([]), w: 0, h: 0, left: 0, top: 0 },
        };
        let idx = self.glyph_pool.len() as u32;
        self.glyph_pool.push(g);
        idx
    }

    #[inline]
    fn glyph_idx_non_ascii(&mut self, c: char, f: Font, scale: f32, scale_bits: u32, phase: u8) -> u32 {
        let key = (c, f, scale_bits, phase);
        if let Some(&idx) = self.glyphs.get(&key) {
            return idx;
        }
        let idx = self.rasterize_into_pool(c, f, scale, phase);
        self.glyphs.insert(key, idx);
        idx
    }

    pub fn metrics(&mut self, f: Font, scale: f32) -> (i32, i32) {
        let px = Self::px(f, scale);
        let (a, d) = self.vm(f);
        let (asc, desc) = ((a * px).round() as i32, (d * px).round() as i32);
        (asc + desc, asc)
    }

    pub fn extent(&mut self, f: Font, scale: f32, s: &str) -> (i32, i32) {
        let mut w = 0.0f32;
        if s.is_ascii() {
            let tbl = self.ensure_ascii(f, scale);
            let widest = tbl.widest_digit;
            for b in s.bytes() {
                w += if b.is_ascii_digit() { widest } else { tbl.adv[usize::from(b)] };
            }
        } else {
            for c in s.chars() {
                w += self.advance(c, f, scale).0;
            }
        }
        (w.round() as i32, self.metrics(f, scale).0)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(&mut self, surf: &mut Surface<'_>, clip: ClipPx, f: Font, scale: f32, x: i32, y: i32, c: Color, s: &str, vertical: bool) {
        if c.a == 0 || s.is_empty() {
            return;
        }
        let asc = self.metrics(f, scale).1;
        let stride = surf.stride as i32;
        let ox = surf.off_x as i32;
        let oy = surf.off_y as i32;
        let to_lin = &self.tables.to_lin;
        let from_lin = &self.tables.from_lin;
        let c = if surf.bgra { Color { r: c.b, g: c.g, b: c.r, a: c.a } } else { c };
        let col = [u32::from(to_lin[usize::from(c.r)]), u32::from(to_lin[usize::from(c.g)]), u32::from(to_lin[usize::from(c.b)])];
        let rgb = [c.r, c.g, c.b];
        let opaque = c.a == 255;
        let ca = u32::from(c.a);
        let scale_bits = scale.to_bits();
        let akey = (f, scale_bits);
        let ascii = s.is_ascii();
        // Heap-boxed AsciiAdv has a stable address while `ascii_adv` is not cleared (and `ensure_ascii` is never called inside the loop).
        let ascii_ptr: *mut AsciiAdv = if ascii {
            let _ = self.ensure_ascii(f, scale);
            &mut **self.ascii_adv.get_mut(&akey).unwrap() as *mut AsciiAdv
        } else {
            std::ptr::null_mut()
        };
        let mut pen = 0.0f32;
        let px = surf.data.as_chunks_mut::<4>().0;
        for chr in s.chars() {
            let (adv, inset) = if !ascii_ptr.is_null() {
                // SAFETY: `ascii_ptr` points to a heap-allocated `Box<AsciiAdv>` in `self.ascii_adv`; no entries are inserted/removed during this loop.
                let tbl = unsafe { &*ascii_ptr };
                let own = tbl.adv[chr as usize];
                if chr.is_ascii_digit() {
                    let widest = tbl.widest_digit;
                    (widest, (widest - own) * 0.5)
                } else {
                    (own, 0.0)
                }
            } else {
                self.advance(chr, f, scale)
            };
            let q = crate::fast_round_i32((pen + inset) * PHASES);
            let whole = q >> 2;
            let phase = (q & 3) as u8;
            pen += adv;
            if chr == ' ' {
                continue;
            }
            // Past the right edge of horizontal clip (or above the top edge of vertical clip): remaining chars are clipped.
            if !vertical && x + whole - 4 >= clip.2 {
                break;
            }
            if vertical && y - whole + 4 < clip.1 {
                break;
            }
            let g_idx = if !ascii_ptr.is_null() {
                let slot = ((chr as usize) << 2) | usize::from(phase);
                // SAFETY: `ascii_ptr` remains valid; `rasterize_into_pool` only clears `glyph_idx` in place, never removes `Box<AsciiAdv>`.
                let idx = unsafe { (*ascii_ptr).glyph_idx[slot] };
                if idx != u32::MAX {
                    idx
                } else {
                    let idx = self.rasterize_into_pool(chr, f, scale, phase);
                    unsafe { (*ascii_ptr).glyph_idx[slot] = idx };
                    idx
                }
            } else {
                self.glyph_idx_non_ascii(chr, f, scale, scale_bits, phase)
            };
            let g = &self.glyph_pool[g_idx as usize];
            if g.w == 0 || g.h == 0 {
                continue;
            }
            let (gx0, gy0) = (whole + g.left, asc - g.top);
            if !vertical {
                let dx0 = x + gx0;
                let dy0 = y + gy0;
                let j0 = (clip.1 - dy0).max(0) as usize;
                let j1 = (clip.3 - dy0).min(g.h as i32).max(0) as usize;
                let i0 = (clip.0 - dx0).max(0) as usize;
                let i1 = (clip.2 - dx0).min(g.w as i32).max(0) as usize;
                if j0 >= j1 || i0 >= i1 {
                    continue;
                }
                let gw = g.w;
                let cov = &g.cov;
                let spans = &g.row_spans;
                if opaque {
                    for j in j0..j1 {
                        let (rs, re) = spans[j];
                        let ri0 = i0.max(usize::from(rs));
                        let ri1 = i1.min(usize::from(re));
                        if ri0 >= ri1 {
                            continue;
                        }
                        let row_cov = &cov[j * gw + ri0..j * gw + ri1];
                        let row_off = ((oy + dy0 + j as i32) * stride + (ox + dx0 + ri0 as i32)) as usize;
                        let dst_px = &mut px[row_off..row_off + (ri1 - ri0)];
                        for (d, &cv) in dst_px.iter_mut().zip(row_cov) {
                            if cv == 0 {
                                continue;
                            }
                            if cv == 255 {
                                d[0] = rgb[0];
                                d[1] = rgb[1];
                                d[2] = rgb[2];
                            } else {
                                let a = u32::from(cv);
                                let inv = 255 - a;
                                let d0 = u32::from(to_lin[usize::from(d[0])]);
                                let d1 = u32::from(to_lin[usize::from(d[1])]);
                                let d2 = u32::from(to_lin[usize::from(d[2])]);
                                d[0] = from_lin[div255_lin(col[0] * a + d0 * inv) & 4095];
                                d[1] = from_lin[div255_lin(col[1] * a + d1 * inv) & 4095];
                                d[2] = from_lin[div255_lin(col[2] * a + d2 * inv) & 4095];
                            }
                        }
                    }
                } else {
                    for j in j0..j1 {
                        let (rs, re) = spans[j];
                        let ri0 = i0.max(usize::from(rs));
                        let ri1 = i1.min(usize::from(re));
                        if ri0 >= ri1 {
                            continue;
                        }
                        let row_cov = &cov[j * gw + ri0..j * gw + ri1];
                        let row_off = ((oy + dy0 + j as i32) * stride + (ox + dx0 + ri0 as i32)) as usize;
                        let dst_px = &mut px[row_off..row_off + (ri1 - ri0)];
                        for (d, &cv) in dst_px.iter_mut().zip(row_cov) {
                            if cv == 0 {
                                continue;
                            }
                            let a = (u32::from(cv) * ca * 0x8081) >> 23;
                            if a == 0 {
                                continue;
                            }
                            if a == 255 {
                                d[0] = rgb[0];
                                d[1] = rgb[1];
                                d[2] = rgb[2];
                            } else {
                                let inv = 255 - a;
                                let d0 = u32::from(to_lin[usize::from(d[0])]);
                                let d1 = u32::from(to_lin[usize::from(d[1])]);
                                let d2 = u32::from(to_lin[usize::from(d[2])]);
                                d[0] = from_lin[div255_lin(col[0] * a + d0 * inv) & 4095];
                                d[1] = from_lin[div255_lin(col[1] * a + d1 * inv) & 4095];
                                d[2] = from_lin[div255_lin(col[2] * a + d2 * inv) & 4095];
                            }
                        }
                    }
                }
            } else {
                let gw = g.w;
                let cov = &g.cov;
                let spans = &g.row_spans;
                let dx0 = x + gy0;
                // dy = y - gx0 - i in [clip.1, clip.3) => i in (y - gx0 - clip.3, y - gx0 - clip.1]
                let top_y = y - gx0;
                let j0 = (clip.0 - dx0).max(0) as usize;
                let j1 = (clip.2 - dx0).min(g.h as i32).max(0) as usize;
                let i0 = (top_y - clip.3 + 1).max(0) as usize;
                let i1 = (top_y - clip.1 + 1).min(gw as i32).max(0) as usize;
                if j0 >= j1 || i0 >= i1 {
                    continue;
                }
                for j in j0..j1 {
                    let (rs, re) = spans[j];
                    let ri0 = i0.max(usize::from(rs));
                    let ri1 = i1.min(usize::from(re));
                    if ri0 >= ri1 {
                        continue;
                    }
                    let dx = dx0 + j as i32;
                    let row_cov = &cov[j * gw + ri0..j * gw + ri1];
                    let mut dy = top_y - ri0 as i32;
                    for &cv in row_cov {
                        if cv != 0 {
                            let a = if opaque { u32::from(cv) } else { (u32::from(cv) * ca * 0x8081) >> 23 };
                            if a != 0 {
                                let d = &mut px[((oy + dy) * stride + (ox + dx)) as usize];
                                if a == 255 {
                                    d[0] = rgb[0];
                                    d[1] = rgb[1];
                                    d[2] = rgb[2];
                                } else {
                                    let inv = 255 - a;
                                    let d0 = u32::from(to_lin[usize::from(d[0])]);
                                    let d1 = u32::from(to_lin[usize::from(d[1])]);
                                    let d2 = u32::from(to_lin[usize::from(d[2])]);
                                    d[0] = from_lin[div255_lin(col[0] * a + d0 * inv) & 4095];
                                    d[1] = from_lin[div255_lin(col[1] * a + d1 * inv) & 4095];
                                    d[2] = from_lin[div255_lin(col[2] * a + d2 * inv) & 4095];
                                }
                            }
                        }
                        dy -= 1;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cyrillic_falls_back_to_cuprum_and_cjk_to_a_system_font() {
        let mut sw = Sw::new().unwrap();
        let f = Font::new(16);
        // Barlow has Latin; Cuprum, the first fallback, has Cyrillic.
        assert_eq!(sw.pick('a', f, 1.0).3, sw.regular.font.charmap().map('a'));
        assert_eq!(sw.cover('Ч'), Some(0));
        assert_ne!(sw.pick('Ч', f, 1.0).3, 0);
        assert!(sw.extent(f, 1.0, "Червона Рута").0 > 40);
        // An ideograph comes from a system font when one is installed (Windows always has one).
        #[cfg(windows)]
        assert!(sw.cover('三').is_some());
        if let Some(i) = sw.cover('三') {
            assert!(i > 0);
            assert_ne!(sw.pick('三', f, 1.0).3, 0);
            let mut pix = Pixmap::new(200, 40).unwrap();
            let mut surf = Surface::from_pixmap(&mut pix);
            sw.draw(&mut surf, (0, 0, 200, 40), f, 1.0, 2, 4, Color::rgb(0xffffff), "三角符文", false);
            assert!(pix.pixels().iter().any(|p| p.red() > 100));
            // The font is loaded once for every character it has.
            let n = sw.fallbacks.len();
            sw.cover('角');
            assert_eq!(sw.fallbacks.len(), n);
        }
    }
}
