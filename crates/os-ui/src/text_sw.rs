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
    /// Cumulative end offsets into `nz_px` for each row (populated when `w <= 255` and total non-zero pixels fit in `u16`).
    nz_rows: Box<[u16]>,
    /// Packed non-zero pixels `(dx << 8) | cv` so opaque `Sw::draw` visits only lit pixels with zero `cv == 0` branches.
    nz_px: Box<[u16]>,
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

/// Direct-mapped 128-slot adaptive gamma-blending table keyed by `(fg_rgb, bg_rgb)`.
/// Starts lazy (fast for 1-px gradients) and eagerly fills all 256 entries once a solid pair hits 8 distinct coverages.
struct BlendLut {
    key: u64,
    /// Precomputed linearized background RGB `[to_lin[r], to_lin[g], to_lin[b]]` for lazy entry population.
    bg_lin: [u32; 3],
    /// Count of lazy entries populated for `key` before promoting to `full`.
    fills: u8,
    /// True once all `table[0..=255]` entries are populated (eliminates the `out == 0` check in the inner pixel loop).
    full: bool,
    /// Opaque pixels (`0xff00_0000 | r | (g << 8) | (b << 16)`) for coverage `0..=255` (`0` = empty when `!full`).
    table: [u32; 256],
}

impl BlendLut {
    const EMPTY: BlendLut = BlendLut { key: u64::MAX, bg_lin: [0; 3], fills: 0, full: false, table: [0; 256] };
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
    /// Single-entry front cache for the most recent `(Font, scale_bits)` ASCII table (`null` when empty).
    last_ascii: ((Font, u32), *mut AsciiAdv),
    advances: FxMap<(char, Font, u32), f32>,
    /// Lazily allocated 128-slot gamma blend cache for opaque horizontal text (freed on idle).
    blend_luts: Option<Box<[BlendLut; 128]>>,
    /// Most recent fully-populated `(fg_rgb, bg_px, lut_slot)` reused across consecutive `Sw::draw` calls.
    last_blend: (u32, u64, u8),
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
            last_ascii: ((Font::new(0), 0), std::ptr::null_mut()),
            advances: FxMap::default(),
            blend_luts: None,
            last_blend: (u32::MAX, u64::MAX, u8::MAX),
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
    #[inline(always)]
    fn px(f: Font, scale: f32) -> f32 {
        crate::fast_round_i32(f32::from(f.size) * scale).max(1) as f32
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

    /// Ensures the flat ASCII advance & glyph index table exists for `(f, scale)` and returns its stable heap pointer.
    #[inline]
    fn ensure_ascii_ptr(&mut self, f: Font, scale: f32) -> *mut AsciiAdv {
        let key = (f, scale.to_bits());
        if self.last_ascii.0 == key && !self.last_ascii.1.is_null() {
            return self.last_ascii.1;
        }
        self.ensure_ascii_ptr_slow(key, f, scale)
    }

    #[cold]
    fn ensure_ascii_ptr_slow(&mut self, key: (Font, u32), f: Font, scale: f32) -> *mut AsciiAdv {
        if let Some(b) = self.ascii_adv.get_mut(&key) {
            let ptr = &mut **b as *mut AsciiAdv;
            self.last_ascii = (key, ptr);
            return ptr;
        }
        if self.ascii_adv.len() > 256 {
            self.ascii_adv.clear();
            self.last_ascii.1 = std::ptr::null_mut();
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
        let mut boxed = Box::new(AsciiAdv { adv, widest_digit, glyph_idx: [u32::MAX; 128 * 4] });
        let ptr = &mut *boxed as *mut AsciiAdv;
        self.ascii_adv.insert(key, boxed);
        self.last_ascii = (key, ptr);
        ptr
    }

    /// Ensures the flat ASCII advance & glyph index table exists for `(f, scale)`.
    #[inline]
    fn ensure_ascii(&mut self, f: Font, scale: f32) -> &AsciiAdv {
        let ptr = self.ensure_ascii_ptr(f, scale);
        // SAFETY: `ptr` points into a live `Box<AsciiAdv>` owned by `self.ascii_adv`.
        unsafe { &*ptr }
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
                let mut can_sparse = w <= 255 && h > 0;
                let mut nz_rows = if can_sparse { Vec::with_capacity(h) } else { Vec::new() };
                let mut nz_px = Vec::new();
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
                    if can_sparse {
                        if nz_px.len() + (re - rs) > u16::MAX as usize {
                            can_sparse = false;
                            nz_rows.clear();
                            nz_px.clear();
                        } else {
                            for (x, &cv) in row[rs..re].iter().enumerate() {
                                if cv != 0 {
                                    nz_px.push((((rs + x) as u16) << 8) | u16::from(cv));
                                }
                            }
                            nz_rows.push(nz_px.len() as u16);
                        }
                    }
                }
                Glyph {
                    w,
                    h,
                    left: img.placement.left,
                    top: img.placement.top,
                    cov: img.data,
                    row_spans: row_spans.into_boxed_slice(),
                    nz_rows: nz_rows.into_boxed_slice(),
                    nz_px: nz_px.into_boxed_slice(),
                }
            }
            None => Glyph {
                cov: Vec::new(),
                row_spans: Box::new([]),
                nz_rows: Box::new([]),
                nz_px: Box::new([]),
                w: 0,
                h: 0,
                left: 0,
                top: 0,
            },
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

    #[inline]
    pub fn metrics(&mut self, f: Font, scale: f32) -> (i32, i32) {
        let px = Self::px(f, scale);
        let (a, d) = self.vm(f);
        let (asc, desc) = (crate::fast_round_i32(a * px), crate::fast_round_i32(d * px));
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
        (crate::fast_round_i32(w), self.metrics(f, scale).0)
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
        let ascii = s.is_ascii();
        // Heap-boxed AsciiAdv has a stable address while `ascii_adv` is not cleared (and `ensure_ascii_ptr` is never called inside the loop).
        let ascii_ptr: *mut AsciiAdv = if ascii { self.ensure_ascii_ptr(f, scale) } else { std::ptr::null_mut() };
        let fg_rgb = u32::from(rgb[0]) | (u32::from(rgb[1]) << 8) | (u32::from(rgb[2]) << 16);
        // Hoist the 128-slot lazy gamma blend LUT outside the per-character loop so consecutive glyphs over a
        // uniform background hit `cur_table` directly without re-hashing, while gradient rows only compute the few
        // coverage levels actually encountered.
        let luts_ptr: *mut [BlendLut; 128] = if opaque && !vertical {
            &mut **self.blend_luts.get_or_insert_with(|| Box::new([BlendLut::EMPTY; 128])) as *mut [BlendLut; 128]
        } else {
            std::ptr::null_mut()
        };
        let (mut cur_px, mut cur_table) =
            if opaque && !vertical && self.last_blend.0 == fg_rgb && (self.last_blend.2 as usize) < 128 {
                // SAFETY: `luts_ptr` was initialized above when `opaque && !vertical`.
                let entry = unsafe { &(*luts_ptr)[usize::from(self.last_blend.2)] };
                let bg_rgb = (self.last_blend.1 as u32) & 0x00ff_ffff;
                let pk = u64::from(fg_rgb) | (u64::from(bg_rgb) << 24);
                if entry.key == pk && entry.full {
                    (self.last_blend.1, &entry.table as *const [u32; 256])
                } else {
                    (u64::MAX, std::ptr::null())
                }
            } else {
                (u64::MAX, std::ptr::null())
            };
        let mut pen = 0.0f32;
        let px = surf.data.as_chunks_mut::<4>().0;
        let bytes = s.as_bytes();
        let mut byte_idx = 0usize;
        let mut chars = if ascii { None } else { Some(s.chars()) };
        loop {
            let chr = if let Some(it) = &mut chars {
                let Some(c) = it.next() else { break };
                c
            } else {
                if byte_idx >= bytes.len() {
                    break;
                }
                let b = bytes[byte_idx];
                byte_idx += 1;
                b as char
            };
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
                    #[inline(always)]
                    fn compute_entry(col: [u32; 3], bg_lin: [u32; 3], a: u32, from_lin: &[u8; 4096]) -> u32 {
                        let inv = 255 - a;
                        let r = from_lin[div255_lin(col[0] * a + bg_lin[0] * inv) & 4095];
                        let g = from_lin[div255_lin(col[1] * a + bg_lin[1] * inv) & 4095];
                        let b = from_lin[div255_lin(col[2] * a + bg_lin[2] * inv) & 4095];
                        0xff00_0000 | u32::from(r) | (u32::from(g) << 8) | (u32::from(b) << 16)
                    }
                    #[cold]
                    #[inline(never)]
                    #[allow(clippy::too_many_arguments)]
                    fn slow_blend_pixel(
                        luts: &mut [BlendLut; 128],
                        px_val: u32,
                        cv: usize,
                        fg_rgb: u32,
                        col: [u32; 3],
                        to_lin: &[u16; 256],
                        from_lin: &[u8; 4096],
                        cur_px: &mut u64,
                        cur_table: &mut *const [u32; 256],
                    ) -> u32 {
                        let bg_rgb = px_val & 0x00ff_ffff;
                        let slot = ((fg_rgb ^ bg_rgb.wrapping_mul(0x9e37_79b1)) as usize) & 127;
                        let entry = &mut luts[slot];
                        let pair_key = u64::from(fg_rgb) | (u64::from(bg_rgb) << 24);
                        if entry.key != pair_key {
                            if std::ptr::eq(*cur_table, &entry.table) {
                                *cur_px = u64::MAX;
                                *cur_table = std::ptr::null();
                            }
                            entry.key = pair_key;
                            entry.bg_lin = [
                                u32::from(to_lin[(bg_rgb & 0xff) as usize]),
                                u32::from(to_lin[((bg_rgb >> 8) & 0xff) as usize]),
                                u32::from(to_lin[((bg_rgb >> 16) & 0xff) as usize]),
                            ];
                            entry.fills = 0;
                            entry.full = false;
                            entry.table = [0; 256];
                            entry.table[0] = 0xff00_0000 | bg_rgb;
                            entry.table[255] = 0xff00_0000 | fg_rgb;
                        }
                        let mut out = entry.table[cv];
                        if out == 0 {
                            out = compute_entry(col, entry.bg_lin, cv as u32, from_lin);
                            entry.table[cv] = out;
                            entry.fills = entry.fills.saturating_add(1);
                            if entry.fills >= 8 {
                                let bg_lin = entry.bg_lin;
                                for a in 1..255u32 {
                                    if entry.table[a as usize] == 0 {
                                        entry.table[a as usize] = compute_entry(col, bg_lin, a, from_lin);
                                    }
                                }
                                entry.full = true;
                            }
                        }
                        if (px_val & 0xff00_0000) == 0xff00_0000 {
                            if entry.full {
                                *cur_px = u64::from(px_val);
                                *cur_table = &entry.table as *const [u32; 256];
                            }
                            out
                        } else {
                            (px_val & 0xff00_0000) | (out & 0x00ff_ffff)
                        }
                    }
                    let unclipped = j0 == 0 && j1 == g.h && i0 == 0 && i1 == gw;
                    let base_y = oy + dy0;
                    let base_x = ox + dx0;
                    if unclipped && !g.nz_rows.is_empty() && base_y >= 0 && base_x >= 0 {
                        let su = stride as usize;
                        let base_off = (base_y as usize) * su + (base_x as usize);
                        let last_off = base_off + (g.h - 1) * su + gw;
                        if last_off <= px.len() {
                            // SAFETY: `base_off <= last_off <= px.len()`.
                            let mut row_ptr = unsafe { px.as_mut_ptr().add(base_off) };
                            let nz_ptr = g.nz_px.as_ptr();
                            let mut prev = 0usize;
                            for &end_u16 in g.nz_rows.iter() {
                                let end = usize::from(end_u16);
                                let mut k = prev;
                                while k < end {
                                    // SAFETY: `k < end <= g.nz_px.len()`, `dx < gw`, and `last_off <= px.len()`.
                                    let pair = unsafe { *nz_ptr.add(k) };
                                    let dx = (pair >> 8) as usize;
                                    let cv = (pair & 0xff) as usize;
                                    let dp = unsafe { row_ptr.add(dx) };
                                    let px_val = u32::from_le_bytes(unsafe { *dp });
                                    let out = if u64::from(px_val) == cur_px {
                                        // SAFETY: `cur_px != u64::MAX` only once `cur_table` points to a fully populated `BlendLut::table`.
                                        unsafe { (*cur_table)[cv] }
                                    } else {
                                        // SAFETY: `luts_ptr` points to `self.blend_luts`, disjoint from `px`.
                                        slow_blend_pixel(
                                            unsafe { &mut *luts_ptr },
                                            px_val,
                                            cv,
                                            fg_rgb,
                                            col,
                                            to_lin,
                                            from_lin,
                                            &mut cur_px,
                                            &mut cur_table,
                                        )
                                    };
                                    unsafe {
                                        *dp = out.to_le_bytes();
                                    }
                                    k += 1;
                                }
                                // `wrapping_add` avoids out-of-bounds pointer arithmetic on the final row while preserving provenance.
                                row_ptr = row_ptr.wrapping_add(su);
                                prev = end;
                            }
                            continue;
                        }
                    }
                    if !g.nz_rows.is_empty() {
                        let nz_px = &g.nz_px;
                        let mut prev = if j0 == 0 { 0 } else { usize::from(g.nz_rows[j0 - 1]) };
                        for j in j0..j1 {
                            let end = usize::from(g.nz_rows[j]);
                            let row_off = ((oy + dy0 + j as i32) * stride + (ox + dx0)) as usize;
                            for &pair in &nz_px[prev..end] {
                                let dx = (pair >> 8) as usize;
                                if dx < i0 || dx >= i1 {
                                    continue;
                                }
                                let cv = (pair & 0xff) as usize;
                                let d = &mut px[row_off + dx];
                                let px_val = u32::from_le_bytes(*d);
                                let out = if u64::from(px_val) == cur_px {
                                    // SAFETY: `cur_px != u64::MAX` only once `cur_table` points to a fully populated `BlendLut::table`.
                                    unsafe { (*cur_table)[cv] }
                                } else {
                                    // SAFETY: `luts_ptr` points to `self.blend_luts`, disjoint from `px`.
                                    slow_blend_pixel(
                                        unsafe { &mut *luts_ptr },
                                        px_val,
                                        cv,
                                        fg_rgb,
                                        col,
                                        to_lin,
                                        from_lin,
                                        &mut cur_px,
                                        &mut cur_table,
                                    )
                                };
                                *d = out.to_le_bytes();
                            }
                            prev = end;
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
                                let px_val = u32::from_le_bytes(*d);
                                if u64::from(px_val) == cur_px {
                                    // SAFETY: `cur_px != u64::MAX` only once `cur_table` points to a fully populated `BlendLut::table`.
                                    *d = unsafe { (*cur_table)[usize::from(cv)] }.to_le_bytes();
                                } else if cv != 0 {
                                    // SAFETY: `luts_ptr` points to `self.blend_luts`, disjoint from `px`.
                                    let out = slow_blend_pixel(
                                        unsafe { &mut *luts_ptr },
                                        px_val,
                                        usize::from(cv),
                                        fg_rgb,
                                        col,
                                        to_lin,
                                        from_lin,
                                        &mut cur_px,
                                        &mut cur_table,
                                    );
                                    *d = out.to_le_bytes();
                                }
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
        if opaque && !vertical && cur_px != u64::MAX {
            let bg_rgb = (cur_px as u32) & 0x00ff_ffff;
            let slot = ((fg_rgb ^ bg_rgb.wrapping_mul(0x9e37_79b1)) as usize) & 127;
            self.last_blend = (fg_rgb, cur_px, slot as u8);
        }
    }

    /// Releases cached rasterized glyphs, advance tables, gamma blend LUTs, and scaler scratch memory when idle.
    pub fn release_idle(&mut self) {
        self.glyph_pool.clear();
        self.glyph_pool.shrink_to_fit();
        self.glyphs.clear();
        self.glyphs.shrink_to_fit();
        self.ascii_adv.clear();
        self.ascii_adv.shrink_to_fit();
        self.last_ascii.1 = std::ptr::null_mut();
        self.advances.clear();
        self.advances.shrink_to_fit();
        self.blend_luts = None;
        self.last_blend = (u32::MAX, u64::MAX, u8::MAX);
        self.ctx = ScaleContext::new();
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
