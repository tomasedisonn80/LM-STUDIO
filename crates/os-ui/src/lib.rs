// Copyright (C) 2026 ItsAlphaNeon
// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Studio painting: a CPU canvas with shapes (tiny-skia) and text (GDI ClearType on Windows).
//!
//! All coordinates are logical pixels; the canvas multiplies by `scale` (the window's DPI factor).
//! Text uses the bundled Cuprum face (see `text`).
// spec: ui/main-window.md §10 (typography)

mod cache;
mod glyph;
pub mod kit;
/// The interface's languages: labels are drawn through `lang::t` and `lang::tr!` (`os_lang`).
pub use os_lang as lang;
pub mod tabler;
mod text;

use std::hash::Hasher;
use std::rc::Rc;

use cache::{Fx, Lru};
pub use os_theme::Color;
pub use glyph::{path_data, Glyph};
pub use text::{font_count, plain_rtf, Face, Font};
use tiny_skia::{FillRule, LineCap, Paint, PathBuilder, Pixmap, Stroke, Transform};

/// An axis-aligned rectangle in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Rect { x, y, w, h }
    }
    /// From inclusive pixel ranges, as the spec tables give them (`x0–x1`, `y0–y1`).
    pub const fn span(x0: f32, x1: f32, y0: f32, y1: f32) -> Self {
        Rect { x: x0, y: y0, w: x1 - x0 + 1.0, h: y1 - y0 + 1.0 }
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn cx(&self) -> f32 {
        self.x + self.w / 2.0
    }
    pub fn cy(&self) -> f32 {
        self.y + self.h / 2.0
    }
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
    pub fn inset(&self, d: f32) -> Rect {
        Rect::new(self.x + d, self.y + d, (self.w - 2.0 * d).max(0.0), (self.h - 2.0 * d).max(0.0))
    }
    pub fn intersect(&self, o: &Rect) -> Rect {
        let x = self.x.max(o.x);
        let y = self.y.max(o.y);
        Rect::new(x, y, (self.right().min(o.right()) - x).max(0.0), (self.bottom().min(o.bottom()) - y).max(0.0))
    }
    pub fn is_empty(&self) -> bool {
        self.w <= 0.0 || self.h <= 0.0
    }
    pub fn union(&self, o: &Rect) -> Rect {
        let x = self.x.min(o.x);
        let y = self.y.min(o.y);
        Rect::new(x, y, self.right().max(o.right()) - x, self.bottom().max(o.bottom()) - y)
    }
    pub fn outset(&self, d: f32) -> Rect {
        Rect::new(self.x - d, self.y - d, self.w + 2.0 * d, self.h + 2.0 * d)
    }
}

/// Borrowed external little-endian pixel buffer (`0xFFRRGGBB` when `bgra`, else RGBA) bound during
/// [`Canvas::paint_into_xrgb`] or [`Canvas::paint_two_bands`].
struct ExternalTarget {
    ptr: *mut u32,
    len: usize,
    w: u32,
    h: u32,
    stride: usize,
    off: (usize, isize),
    bgra: bool,
}

/// One horizontal row band of a grid: logical vertical span `(y, h)` and opaque base colour `bg`.
#[derive(Clone, Copy)]
pub struct GridBand {
    pub y: f32,
    pub h: f32,
    pub bg: Color,
}

/// One vertical overlay spanning a grid's height: logical `(x, w)` and colour `c` (opaque or blended).
#[derive(Clone, Copy)]
pub struct GridOverlay {
    pub x: f32,
    pub w: f32,
    pub c: Color,
}

#[derive(Clone, Copy)]
enum PostBandKind {
    Solid(u32),
    Template(usize),
    Blend(Color),
}

/// Reusable scratch storage for [`Canvas::fill_grid`] (cleared in [`Canvas::release_idle`]).
#[derive(Default)]
struct GridScratch {
    snapped_ov: Vec<(i32, i32, Color)>,
    templates: Vec<(Color, Vec<u32>)>,
    templates_len: usize,
    snapped_bands: Vec<(i32, i32, usize)>,
    post_templates: Vec<(Color, Vec<u32>)>,
    post_templates_len: usize,
    snapped_post: Vec<(i32, i32, PostBandKind)>,
}

/// The frame being painted.
pub struct Canvas {
    pub pixmap: Pixmap,
    pub scale: f32,
    /// Active zero-copy external XRGB window buffer (only `Some` during [`Canvas::paint_into_xrgb`]).
    target: Option<ExternalTarget>,
    text: text::TextEngine,
    clips: Vec<Rect>,
    /// The frame's damage region as disjoint device rects (x0, y0, x1, y1); empty = the whole canvas.
    region: Vec<(i32, i32, i32, i32)>,
    /// Device rect that will be painted over opaquely later: rect fills skip it (see `set_cover`).
    cover: Option<(i32, i32, i32, i32)>,
    /// Anti-aliased coverage of filled / stroked paths, by path (relative to its pixel origin) and scale: most frames
    /// repaint the same shapes, and a scrolled view the same shapes moved by whole pixels.
    shapes: Lru<Rc<Coverage>>,
    /// Subpixel coverage of icon glyphs, by glyph (or icon and box) and scale.
    glyphs: Lru<Rc<GlyphCoverage>>,
    /// Premultiplied RGBA sprites of repeated composite controls (knobs, fader handles), by style/state/phase/scale.
    sprites: Lru<Rc<CachedSprite>>,
    /// Cached quarter-circle AA coverage masks + tight AA/solid row spans for rounded rectangles, MRU-ordered by `(rad_px.to_bits(), cr)`.
    rrect_corners: Vec<((u32, i32), Rc<RrectCorner>)>,
    /// Reusable scratch buffers for `fill_grid`.
    grid_scratch: GridScratch,
    /// Cached device-pixel bounds of the innermost clip `(x0, y0, x1, y1)`, updated only on clip/scale/target/resize changes.
    top_clip_px: (i32, i32, i32, i32),
    /// Device bounds of everything drawn since the last `take_drawn` (x0, y0, x1, y1).
    drawn: Option<(i32, i32, i32, i32)>,
    /// Reusable Band 1 clip region buffer for `paint_two_bands` (avoids per-frame allocation).
    par_region: Vec<(i32, i32, i32, i32)>,
}

/// Cached quarter-circle AA coverage mask (`cr × cr`) with per-row `(aa_start, solid_start)` bounds.
struct RrectCorner {
    cov: Box<[u8]>,
    spans: Box<[(u8, u8)]>,
}

/// The scale and clips `Canvas::rescale` replaced, for `Canvas::unscale`.
pub struct Rescaled {
    scale: f32,
    clips: Vec<Rect>,
}

/// Coverage (0..=255) of a shape, `w` x `h` device pixels, with relative origin offset `(dx, dy)` for geometric cache hits.
struct Coverage {
    w: i32,
    h: i32,
    dx: i32,
    dy: i32,
    a: Vec<u8>,
}

/// A shape's coverage placed with its top-left at device pixel (x0, y0).
struct Placed {
    x0: i32,
    y0: i32,
    cov: Rc<Coverage>,
}

/// Per-channel subpixel coverage of a glyph over the device rect at (x0, y0), `w` x `h`.
struct GlyphCoverage {
    x0: i32,
    y0: i32,
    w: i32,
    h: i32,
    cov: Vec<[u8; 4]>,
    /// Per-row tight `[x_start, x_end)` span of non-zero coverage pixels.
    row_spans: Vec<(u16, u16)>,
}

/// Premultiplied RGBA sprite (`w` × `h` device pixels, RGBA byte order) for repeated controls.
struct CachedSprite {
    w: i32,
    h: i32,
    px: Vec<[u8; 4]>,
    /// Per-row tight `[x_start, x_end)` span of non-zero alpha pixels.
    row_spans: Vec<(u16, u16)>,
}

fn sprite_row_spans(px: &[[u8; 4]], w: i32, h: i32) -> Vec<(u16, u16)> {
    let (wu, hu) = (w as usize, h as usize);
    let mut spans = Vec::with_capacity(hu);
    for y in 0..hu {
        let row = &px[y * wu..(y + 1) * wu];
        let mut s = 0usize;
        while s < wu && row[s][3] == 0 {
            s += 1;
        }
        let mut e = wu;
        while e > s && row[e - 1][3] == 0 {
            e -= 1;
        }
        spans.push((s as u16, e as u16));
    }
    spans
}

fn glyph_row_spans(cov: &[[u8; 4]], w: i32, h: i32) -> Vec<(u16, u16)> {
    let (wu, hu) = (w as usize, h as usize);
    let mut spans = Vec::with_capacity(hu);
    for y in 0..hu {
        let row = &cov[y * wu..(y + 1) * wu];
        let mut s = 0usize;
        while s < wu && row[s] == [0, 0, 0, 0] {
            s += 1;
        }
        let mut e = wu;
        while e > s && row[e - 1] == [0, 0, 0, 0] {
            e -= 1;
        }
        spans.push((s as u16, e as u16));
    }
    spans
}

/// Shapes larger than this (device pixels) are rasterized for the visible part only and not cached.
const BIG_SHAPE: i64 = 1 << 20;

fn paint(c: Color) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8(c.r, c.g, c.b, c.a);
    p.anti_alias = true;
    p
}

#[inline(always)]
fn swap_rb(c: Color) -> Color {
    Color { r: c.b, g: c.g, b: c.r, a: c.a }
}

impl Canvas {
    pub fn new(width: u32, height: u32, scale: f32) -> Result<Canvas, String> {
        let w = width.max(1);
        let h = height.max(1);
        Ok(Canvas {
            pixmap: Pixmap::new(w, h).ok_or("bad canvas size")?,
            scale,
            target: None,
            text: text::TextEngine::new()?,
            clips: Vec::new(),
            region: Vec::new(),
            cover: None,
            shapes: Lru::new(512 << 10),
            glyphs: Lru::new(512 << 10),
            sprites: Lru::new(512 << 10),
            rrect_corners: Default::default(),
            grid_scratch: GridScratch::default(),
            top_clip_px: (0, 0, w as i32, h as i32),
            drawn: None,
            par_region: Vec::new(),
        })
    }

    #[inline]
    fn sync_top_px(&mut self) {
        let (pw, ph) = self.pixel_size();
        self.top_clip_px = match self.clips.last() {
            Some(&c) => {
                let s = self.scale;
                (
                    fast_round_i32(c.x * s).max(0),
                    fast_round_i32(c.y * s).max(0),
                    fast_round_i32(c.right() * s).min(pw as i32),
                    fast_round_i32(c.bottom() * s).min(ph as i32),
                )
            }
            None => (0, 0, pw as i32, ph as i32),
        };
    }

    /// Paints directly into a little-endian `0xFFRRGGBB` window buffer (`stride` u32 pixels per row, canvas placed at
    /// `off`, size `w × h` device pixels at `scale`), eliminating the duplicate offscreen framebuffer.
    pub fn paint_into_xrgb<R>(
        &mut self,
        buf: &mut [u32],
        stride: usize,
        off: (usize, usize),
        w: u32,
        h: u32,
        scale: f32,
        f: impl FnOnce(&mut Canvas) -> R,
    ) -> R {
        assert!(cfg!(target_endian = "little"), "paint_into_xrgb requires little-endian");
        assert!(w > 0 && h > 0 && off.0 + w as usize <= stride && (off.1 + h as usize) * stride <= buf.len());
        if scale != self.scale {
            self.shapes.clear();
            self.glyphs.clear();
            self.sprites.clear();
            self.rrect_corners.clear();
        }
        self.scale = scale;
        self.clips.clear();
        self.region.clear();
        self.cover = None;
        struct Reset<'a>(&'a mut Canvas);
        impl Drop for Reset<'_> {
            fn drop(&mut self) {
                self.0.target = None;
                self.0.sync_top_px();
            }
        }
        self.target = Some(ExternalTarget { ptr: buf.as_mut_ptr(), len: buf.len(), w, h, stride, off: (off.0, off.1 as isize), bgra: true });
        self.sync_top_px();
        let guard = Reset(self);
        f(guard.0)
    }

    /// Splits the active surface horizontally at device row `split_y` into two strictly disjoint mutable slices
    /// (`[0..split_y)` and `[split_y..h)`). Runs `f1` on the calling thread clipped to `[0..split_y)` and `f2` in
    /// parallel on the persistent 2nd-core worker thread (with its own thread-local warm `Canvas`) clipped to
    /// `[split_y..h)`. Zero extra framebuffer memory and zero pixel copy.
    pub fn paint_two_bands<R1, R2>(
        &mut self,
        split_y: u32,
        f1: impl FnOnce(&mut Canvas) -> R1,
        f2: impl FnOnce(&mut Canvas) -> R2 + Send,
    ) -> Option<(R1, R2)>
    where
        R2: Send,
    {
        if !cfg!(target_endian = "little") {
            return None;
        }
        let (pw, ph) = self.pixel_size();
        if split_y == 0 || split_y >= ph {
            return None;
        }
        let scale = self.scale;
        let saved_target = self.target.take();
        let saved_region = std::mem::take(&mut self.region);
        let saved_clips = std::mem::take(&mut self.clips);
        let saved_cover = self.cover.take();
        let (raw_ptr, raw_len, stride, ox, oy, bgra) = match &saved_target {
            Some(t) => (t.ptr, t.len, t.stride, t.off.0, t.off.1, t.bgra),
            None => {
                let stride = self.pixmap.width() as usize;
                let (head, px, _) = unsafe { self.pixmap.data_mut().align_to_mut::<u32>() };
                if !head.is_empty() {
                    self.target = saved_target;
                    self.region = saved_region;
                    self.clips = saved_clips;
                    self.cover = saved_cover;
                    self.sync_top_px();
                    return None;
                }
                (px.as_mut_ptr(), px.len(), stride, 0usize, 0isize, false)
            }
        };
        let split_row = oy + split_y as isize;
        if split_row < 0 {
            self.target = saved_target;
            self.region = saved_region;
            self.clips = saved_clips;
            self.cover = saved_cover;
            self.sync_top_px();
            return None;
        }
        let split_idx = (split_row as usize).saturating_mul(stride);
        if split_idx > raw_len {
            self.target = saved_target;
            self.region = saved_region;
            self.clips = saved_clips;
            self.cover = saved_cover;
            self.sync_top_px();
            return None;
        }
        let sy_i32 = split_y as i32;
        let (pw_i32, ph_i32) = (pw as i32, ph as i32);
        let mut b1_region = std::mem::take(&mut self.par_region);
        b1_region.clear();
        let mut b2_stack = [(0i32, 0i32, 0i32, 0i32); 8];
        let mut b2_len = 0usize;
        let mut b2_heap: Vec<(i32, i32, i32, i32)> = Vec::new();
        let mut push_b2 = |rect: (i32, i32, i32, i32)| {
            if !b2_heap.is_empty() {
                b2_heap.push(rect);
            } else if b2_len < b2_stack.len() {
                b2_stack[b2_len] = rect;
                b2_len += 1;
            } else {
                b2_heap.extend_from_slice(&b2_stack);
                b2_heap.push(rect);
            }
        };
        if saved_region.is_empty() {
            b1_region.push((0, 0, pw_i32, sy_i32));
            push_b2((0, sy_i32, pw_i32, ph_i32));
        } else {
            for &(rx0, ry0, rx1, ry1) in &saved_region {
                if rx0 >= rx1 || ry0 >= ry1 {
                    continue;
                }
                let t0 = ry0.max(0);
                let t1 = ry1.min(sy_i32);
                if t0 < t1 {
                    b1_region.push((rx0, t0, rx1, t1));
                }
                let b0 = ry0.max(sy_i32);
                let b1 = ry1.min(ph_i32);
                if b0 < b1 {
                    push_b2((rx0, b0, rx1, b1));
                }
            }
            let b2_empty = b2_len == 0 && b2_heap.is_empty();
            if b1_region.is_empty() || b2_empty {
                self.par_region = b1_region;
                self.target = saved_target;
                self.region = saved_region;
                self.clips = saved_clips;
                self.cover = saved_cover;
                self.sync_top_px();
                return None;
            }
        }
        let b2_slice: &[(i32, i32, i32, i32)] = if !b2_heap.is_empty() { &b2_heap } else { &b2_stack[..b2_len] };
        // SAFETY: `raw_ptr..raw_ptr + raw_len` is exclusively owned by `self` (either `self.pixmap` or
        // `saved_target`'s external buffer) and is split into strictly disjoint top and bottom slices.
        let (top_slice, bot_slice) = unsafe { std::slice::from_raw_parts_mut(raw_ptr, raw_len).split_at_mut(split_idx) };

        struct Restore<'a> {
            c: &'a mut Canvas,
            target: Option<ExternalTarget>,
            region: Vec<(i32, i32, i32, i32)>,
            clips: Vec<Rect>,
            cover: Option<(i32, i32, i32, i32)>,
        }
        impl Drop for Restore<'_> {
            fn drop(&mut self) {
                self.c.target = self.target.take();
                self.c.par_region = std::mem::replace(&mut self.c.region, std::mem::take(&mut self.region));
                self.c.clips = std::mem::take(&mut self.clips);
                self.c.cover = self.cover.take();
                self.c.sync_top_px();
            }
        }
        self.target = Some(ExternalTarget {
            ptr: top_slice.as_mut_ptr(),
            len: top_slice.len(),
            w: pw,
            h: ph,
            stride,
            off: (ox, oy),
            bgra,
        });
        self.region = b1_region;
        self.sync_top_px();
        let guard = Restore { c: self, target: saved_target, region: saved_region, clips: saved_clips, cover: saved_cover };

        let mut r1: Option<R1> = None;
        let mut r2: Option<R2> = None;
        let mut d2: Option<(i32, i32, i32, i32)> = None;
        let r2_ref = &mut r2;
        let d2_ref = &mut d2;
        let bot_off_y = -(split_y as isize);
        par_2(
            || {
                r1 = Some(f1(guard.c));
            },
            move || {
                let (out, drawn) = WORKER_CANVAS.with(|cell| {
                    let mut slot = cell.borrow_mut();
                    let wc = match slot.as_mut() {
                        Some(wc) => wc,
                        None => {
                            let Ok(new_c) = Canvas::new(1, 1, scale) else { return (None, None) };
                            slot.insert(new_c)
                        }
                    };
                    if wc.scale != scale {
                        wc.shapes.clear();
                        wc.glyphs.clear();
                        wc.sprites.clear();
                        wc.rrect_corners.clear();
                        wc.scale = scale;
                    }
                    wc.clips.clear();
                    wc.cover = None;
                    wc.drawn = None;
                    wc.region.clear();
                    wc.region.extend_from_slice(b2_slice);
                    wc.target = Some(ExternalTarget {
                        ptr: bot_slice.as_mut_ptr(),
                        len: bot_slice.len(),
                        w: pw,
                        h: ph,
                        stride,
                        off: (ox, bot_off_y),
                        bgra,
                    });
                    wc.sync_top_px();
                    struct ResetW<'b>(&'b mut Canvas);
                    impl Drop for ResetW<'_> {
                        fn drop(&mut self) {
                            self.0.target = None;
                            self.0.clips.clear();
                            self.0.region.clear();
                            self.0.cover = None;
                            self.0.sync_top_px();
                        }
                    }
                    let wg = ResetW(wc);
                    let res = f2(wg.0);
                    let drawn = wg.0.drawn.take();
                    (Some(res), drawn)
                });
                *r2_ref = out;
                *d2_ref = drawn;
            },
        );
        if let Some((x0, y0, x1, y1)) = d2 {
            guard.c.mark(x0, y0, x1, y1);
        }
        drop(guard);
        Some((r1?, r2?))
    }

    /// Resize (contents are cleared).
    pub fn resize(&mut self, width: u32, height: u32, scale: f32) {
        if let Some(p) = Pixmap::new(width.max(1), height.max(1)) {
            self.pixmap = p;
        }
        if scale != self.scale {
            // Cached coverage is per scale: entries for the old one would only wait to be evicted.
            self.shapes.clear();
            self.glyphs.clear();
            self.sprites.clear();
            self.rrect_corners.clear();
        }
        self.scale = scale;
        self.clips.clear();
        self.region.clear();
        self.sync_top_px();
    }

    /// Releases cached shapes, glyphs, sprites, corner tables, and text caches when the UI is idle.
    pub fn release_idle(&mut self) {
        self.shapes.release();
        self.glyphs.release();
        self.sprites.release();
        self.rrect_corners.clear();
        self.rrect_corners.shrink_to_fit();
        self.grid_scratch = GridScratch::default();
        self.clips.clear();
        self.clips.shrink_to_fit();
        self.region.clear();
        self.region.shrink_to_fit();
        self.text.release_idle();
        glyph::release_idle();
        par2::run_on_worker_if_alive(|| {
            WORKER_CANVAS.with(|cell| {
                *cell.borrow_mut() = None;
            });
            glyph::release_idle();
        });
    }

    /// Active surface dimensions in device pixels.
    #[inline]
    pub fn pixel_size(&self) -> (u32, u32) {
        match &self.target {
            Some(t) => (t.w, t.h),
            None => (self.pixmap.width(), self.pixmap.height()),
        }
    }

    #[inline]
    fn surface_bytes_mut(&mut self) -> (&mut [u8], usize, usize, isize, bool) {
        if let Some(t) = &self.target {
            // SAFETY: `t` borrows the external buffer exclusively for the duration of the closure.
            let bytes = unsafe { std::slice::from_raw_parts_mut(t.ptr.cast::<u8>(), t.len * 4) };
            (bytes, t.stride, t.off.0, t.off.1, t.bgra)
        } else {
            let stride = self.pixmap.width() as usize;
            (self.pixmap.data_mut(), stride, 0, 0, false)
        }
    }

    #[inline]
    fn surface_u32_mut(&mut self) -> Option<(&mut [u32], usize, usize, isize, bool)> {
        if let Some(t) = &self.target {
            // SAFETY: `t` borrows the external buffer exclusively for the duration of the closure.
            let px = unsafe { std::slice::from_raw_parts_mut(t.ptr, t.len) };
            Some((px, t.stride, t.off.0, t.off.1, t.bgra))
        } else {
            let stride = self.pixmap.width() as usize;
            // SAFETY: a u32 view of whole RGBA pixels; returns None if unaligned.
            let (head, px, _) = unsafe { self.pixmap.data_mut().align_to_mut::<u32>() };
            head.is_empty().then_some((px, stride, 0, 0, false))
        }
    }

    /// Paints at `scale` from here until `unscale`: a part of the frame scaled apart from the rest (popup menus, spec:
    /// ui/ui-scaling.md §1). Logical px become `scale` device px; the clips keep their device bounds.
    pub fn rescale(&mut self, scale: f32) -> Rescaled {
        let old = Rescaled { scale: self.scale, clips: self.clips.clone() };
        let k = self.scale / scale;
        for c in &mut self.clips {
            *c = Rect::new(c.x * k, c.y * k, c.w * k, c.h * k);
        }
        self.scale = scale;
        self.sync_top_px();
        old
    }

    /// Back to the scale and clips `rescale` replaced.
    pub fn unscale(&mut self, old: Rescaled) {
        self.scale = old.scale;
        self.clips = old.clips;
        self.sync_top_px();
    }

    /// Device pixels per logical pixel (1.5 at 150 %).
    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// Logical size.
    pub fn size(&self) -> (f32, f32) {
        let (w, h) = self.pixel_size();
        (w as f32 / self.scale, h as f32 / self.scale)
    }

    /// Current clip in logical pixels.
    pub fn clip_rect(&self) -> Rect {
        self.clips.last().copied().unwrap_or_else(|| {
            let (w, h) = self.size();
            Rect::new(0.0, 0.0, w, h)
        })
    }

    /// Restrict painting to `r` (intersected with the current clip) until `pop_clip`.
    pub fn push_clip(&mut self, r: Rect) {
        let r = r.intersect(&self.clip_rect());
        self.clips.push(r);
        self.sync_top_px();
    }

    pub fn pop_clip(&mut self) {
        self.clips.pop();
        self.sync_top_px();
    }

    /// Number of device rects drawing goes to (`clip_at`): one per rect of the frame's damage region.
    #[inline(always)]
    fn clip_count(&self) -> usize {
        self.region.len().max(1)
    }

    /// Device rect `i` drawing goes to: the innermost clip cut by damage rect `i` (may be empty).
    #[inline(always)]
    fn clip_at(&self, i: usize) -> (i32, i32, i32, i32) {
        let t = self.top_clip_px;
        if self.region.is_empty() {
            return t;
        }
        match self.region.get(i) {
            Some(&(x0, y0, x1, y1)) => (t.0.max(x0), t.1.max(y0), t.2.min(x1), t.3.min(y1)),
            None => t,
        }
    }

    /// Bounding box of every rect drawing goes to (x0 >= x1 when there is none).
    #[inline]
    fn clip_bounds(&self) -> (i32, i32, i32, i32) {
        if self.region.is_empty() {
            return self.top_clip_px;
        }
        (0..self.clip_count()).map(|i| self.clip_at(i)).filter(|c| c.0 < c.2 && c.1 < c.3).fold(
            (i32::MAX, i32::MAX, i32::MIN, i32::MIN),
            |b, c| (b.0.min(c.0), b.1.min(c.1), b.2.max(c.2), b.3.max(c.3)),
        )
    }

    /// Whether the device rect `[x0, x1) x [y0, y1)` reaches any rect drawing goes to.
    #[inline]
    fn reaches(&self, x0: i32, y0: i32, x1: i32, y1: i32) -> bool {
        if self.region.is_empty() {
            let c = self.top_clip_px;
            return c.0 < c.2 && c.1 < c.3 && x0 < c.2 && x1 > c.0 && y0 < c.3 && y1 > c.1;
        }
        (0..self.clip_count()).any(|i| {
            let c = self.clip_at(i);
            c.0 < c.2 && c.1 < c.3 && x0 < c.2 && x1 > c.0 && y0 < c.3 && y1 > c.1
        })
    }

    /// Anti-aliased coverage of `path` at the canvas scale, filled (`stroke` None) or stroked, rasterized by
    /// tiny-skia into a shape-sized buffer and cached by the path, so a repaint of the same shape only blends.
    fn coverage(&mut self, path: &tiny_skia::Path, stroke: Option<&Stroke>) -> Option<Placed> {
        let k = self.scale;
        // Device bounds, padded for anti-aliasing and the stroke (miter joins reach `miter_limit` half-widths out).
        let b = path.bounds();
        let pad = stroke.map_or(0.0, |s| s.width / 2.0 * s.miter_limit.max(1.5));
        let x0 = ((b.left() - pad) * k).floor() as i32 - 1;
        let y0 = ((b.top() - pad) * k).floor() as i32 - 1;
        let x1 = ((b.right() + pad) * k).ceil() as i32 + 1;
        let y1 = ((b.bottom() + pad) * k).ceil() as i32 + 1;
        let big = i64::from(x1 - x0) * i64::from(y1 - y0) > BIG_SHAPE;
        let (x0, y0, x1, y1) = if big {
            let (cx0, cy0, cx1, cy1) = self.clip_bounds();
            (x0.max(cx0), y0.max(cy0), x1.min(cx1), y1.min(cy1))
        } else {
            (x0, y0, x1, y1)
        };
        if x0 >= x1 || y0 >= y1 {
            return None;
        }
        let (w, h) = (x1 - x0, y1 - y0);
        // The shape is drawn from its points relative to its pixel origin, snapped to 1/64 px, and cached by those: the
        // same shape moved by whole pixels (a scrolled view) reuses its coverage, and the pixels depend only on the
        // key, so every repaint draws a shape the same way. Shapes too big to cache are drawn for the visible part.
        let q = |v: f32, o: i32| ((v * k - o as f32) * 64.0).round() as i32;
        let pts: Vec<(i32, i32)> = path.points().iter().map(|pt| (q(pt.x, x0), q(pt.y, y0))).collect();
        let key = (!big).then(|| {
            let mut hs = Fx::default();
            hs.f32(k);
            match stroke {
                None => hs.write_u8(1),
                Some(s) => {
                    hs.write_u8(2);
                    hs.f32(s.width);
                    hs.f32(s.miter_limit);
                    hs.write_u8(s.line_cap as u8);
                    hs.write_u8(s.line_join as u8);
                }
            }
            hs.write_i32(w);
            hs.write_i32(h);
            hs.write_usize(path.verbs().len());
            for v in path.verbs() {
                hs.write_u8(*v as u8);
            }
            for &(x, y) in &pts {
                hs.write_i32(x);
                hs.write_i32(y);
            }
            hs.finish()
        });
        if let Some(c) = key.and_then(|key| self.shapes.get(key)) {
            return Some(Placed { x0, y0, cov: c.clone() });
        }
        let snapped = rebuild_path(path, &pts)?;
        let mut pm = Pixmap::new(w as u32, h as u32)?;
        let p = paint(Color::rgb(0xffffff));
        match stroke {
            None => pm.fill_path(&snapped, &p, FillRule::Winding, Transform::identity(), None),
            Some(s) => {
                // In device pixels: the width scales with the canvas (hairlines below one device pixel as before).
                let s = Stroke { width: s.width * k, ..s.clone() };
                pm.stroke_path(&snapped, &p, &s, Transform::identity(), None)
            }
        }
        let a: Vec<u8> = pm.pixels().iter().map(|px| px.alpha()).collect();
        let c = Rc::new(Coverage { w, h, dx: 0, dy: 0, a });
        if let Some(key) = key {
            self.shapes.insert(key, c.clone(), c.a.len() + 64);
        }
        Some(Placed { x0, y0, cov: c })
    }

    /// Blend `top` through `cov` inside the clip; with `grad` = (bottom, y_top, y_bottom) in device pixels the
    /// colour runs from `top` to `bottom` down that span (a vertical linear gradient sampled at pixel centres).
    fn blend(&mut self, cov: &Placed, top: Color, grad: Option<(Color, f32, f32)>) {
        for i in 0..self.clip_count() {
            let clip = self.clip_at(i);
            self.blend_in(clip, cov, top, grad);
        }
    }

    fn blend_in(&mut self, (cx0, cy0, cx1, cy1): (i32, i32, i32, i32), p: &Placed, top: Color, grad: Option<(Color, f32, f32)>) {
        let cov = &*p.cov;
        let (x0, x1) = (p.x0.max(cx0), (p.x0 + cov.w).min(cx1));
        let (y0, y1) = (p.y0.max(cy0), (p.y0 + cov.h).min(cy1));
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        self.mark(x0, y0, x1, y1);
        let n = (x1 - x0) as usize;
        let (data, stride, ox, oy, bgra) = self.surface_bytes_mut();
        for y in y0..y1 {
            let mut c = match grad {
                Some((bottom, g0, g1)) => top.mix(bottom, ((y as f32 + 0.5 - g0) / (g1 - g0).max(1e-3)).clamp(0.0, 1.0)),
                None => top,
            };
            if c.a == 0 {
                continue;
            }
            if bgra {
                c = swap_rb(c);
            }
            let src = &cov.a[((y - p.y0) * cov.w + (x0 - p.x0)) as usize..][..n];
            let dst = &mut data[((oy + y as isize) as usize * stride + ox + x0 as usize) * 4..][..n * 4];
            blend_cov_row(dst.as_chunks_mut::<4>().0, src, c);
        }
    }

    /// Blend through `cov` with a colour per device-pixel column: column `x` (device) takes `cols[x - cov.x0]`.
    fn blend_columns(&mut self, p: &Placed, cols: &[Color]) {
        for i in 0..self.clip_count() {
            let clip = self.clip_at(i);
            self.blend_columns_in(clip, p, cols);
        }
    }

    fn blend_columns_in(&mut self, (cx0, cy0, cx1, cy1): (i32, i32, i32, i32), p: &Placed, cols: &[Color]) {
        let cov = &*p.cov;
        let (x0, x1) = (p.x0.max(cx0), (p.x0 + cov.w).min(cx1));
        let (y0, y1) = (p.y0.max(cy0), (p.y0 + cov.h).min(cy1));
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        self.mark(x0, y0, x1, y1);
        let n = (x1 - x0) as usize;
        let cols = &cols[(x0 - p.x0) as usize..][..n];
        let (data, stride, ox, oy, bgra) = self.surface_bytes_mut();
        for y in y0..y1 {
            let src = &cov.a[((y - p.y0) * cov.w + (x0 - p.x0)) as usize..][..n];
            let dst = &mut data[((oy + y as isize) as usize * stride + ox + x0 as usize) * 4..][..n * 4];
            let dst = dst.as_chunks_mut::<4>().0;
            // Runs of one colour blend together.
            let mut i = 0;
            while i < n {
                let c = cols[i];
                let j = (i + 1..n).find(|&j| cols[j] != c).unwrap_or(n);
                if c.a != 0 {
                    let sc = if bgra { swap_rb(c) } else { c };
                    blend_cov_row(&mut dst[i..j], &src[i..j], sc);
                }
                i = j;
            }
        }
    }

    /// Fill (`stroke` None) or stroke `path` with a colour per device-pixel column, `color` called once per column
    /// with the logical x of its centre. The shape's pixels are the ones `fill` / `stroke` draw.
    fn columns(&mut self, path: &tiny_skia::Path, stroke: Option<&Stroke>, color: &mut dyn FnMut(f32) -> Color) {
        let pad = stroke.map_or(1.0, |s| s.width + 1.0);
        if self.outside(path.bounds(), pad) {
            return;
        }
        if let Some(cov) = self.coverage(path, stroke) {
            let k = self.scale;
            let cols: Vec<Color> = (0..cov.cov.w).map(|i| color((cov.x0 + i) as f32 / k + 0.5 / k)).collect();
            self.blend_columns(&cov, &cols);
        }
    }

    /// Record that device pixels `[x0, x1) x [y0, y1)` were drawn.
    fn mark(&mut self, x0: i32, y0: i32, x1: i32, y1: i32) {
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        self.drawn = Some(match self.drawn {
            Some((a, b, c, d)) => (a.min(x0), b.min(y0), c.max(x1), d.max(y1)),
            None => (x0, y0, x1, y1),
        });
    }

    /// Logical bounds of everything drawn since the last call (None = nothing), then start over. The app uses it to
    /// learn where each view paints, so a repaint that misses a view can skip it.
    pub fn take_drawn(&mut self) -> Option<Rect> {
        let (x0, y0, x1, y1) = self.drawn.take()?;
        let k = self.scale;
        Some(Rect::new(x0 as f32 / k, y0 as f32 / k, (x1 - x0) as f32 / k, (y1 - y0) as f32 / k))
    }

    /// Start learning where a view inside another one draws: hands back what was drawn so far, for `end_drawn`.
    pub fn begin_drawn(&mut self) -> Option<(i32, i32, i32, i32)> {
        self.drawn.take()
    }

    /// End a view started with `begin_drawn`: the logical bounds it drew (as `take_drawn`). The bounds from before
    /// it come back, grown by these, so the view around it still learns what it drew.
    pub fn end_drawn(&mut self, before: Option<(i32, i32, i32, i32)>) -> Option<Rect> {
        let mine = std::mem::replace(&mut self.drawn, before);
        let (x0, y0, x1, y1) = mine?;
        self.mark(x0, y0, x1, y1);
        let k = self.scale;
        Some(Rect::new(x0 as f32 / k, y0 as f32 / k, (x1 - x0) as f32 / k, (y1 - y0) as f32 / k))
    }

    /// Whether anything drawn inside `r` (logical) would reach the current clip: views skip invisible work with it.
    #[inline]
    pub fn visible(&self, r: Rect) -> bool {
        let k = self.scale;
        let x0 = fast_floor_i32(r.x * k);
        let y0 = fast_floor_i32(r.y * k);
        let x1 = fast_ceil_i32(r.right() * k);
        let y1 = fast_ceil_i32(r.bottom() * k);
        let c = self.top_clip_px;
        if x1 <= c.0 || x0 >= c.2 || y1 <= c.1 || y0 >= c.3 {
            return false;
        }
        if self.region.is_empty() {
            return true;
        }
        self.reaches(x0, y0, x1, y1)
    }

    /// Start a frame. With `damage`, everything is clipped to that rectangle (the rest of the
    /// canvas keeps last frame's pixels) and primitives outside it are skipped outright.
    pub fn begin_frame(&mut self, damage: Option<Rect>) {
        match damage {
            Some(d) => self.begin_region(&[d]),
            None => {
                self.clips.clear();
                self.region.clear();
                self.cover = None;
                self.sync_top_px();
            }
        }
    }

    /// Start a frame clipped to several rectangles at once (one paint for damage in separate places: a playhead,
    /// the clock and some meters). The rects become disjoint, so no pixel is drawn twice: overlapping rects merge
    /// when their bounding box costs little more, else the newer one is cut around the other (rects meeting at a
    /// fractional edge share a device pixel column; merging a scroll bar and a grid strip that way would repaint
    /// the whole grid).
    pub fn begin_region(&mut self, damage: &[Rect]) {
        self.clips.clear();
        self.region.clear();
        self.cover = None;
        self.sync_top_px();
        type R = (i32, i32, i32, i32);
        let area = |r: &R| i64::from(r.2 - r.0) * i64::from(r.3 - r.1);
        let slack = (2048.0 * self.scale * self.scale) as i64;
        let mut todo: Vec<R> = damage
            .iter()
            .rev()
            .map(|d| self.device_rect(*d))
            .filter(|&(_, _, w, h)| w > 0 && h > 0)
            .map(|(x, y, w, h)| (x as i32, y as i32, (x + w) as i32, (y + h) as i32))
            .collect();
        let mut rs: Vec<R> = Vec::with_capacity(todo.len());
        while let Some(r) = todo.pop() {
            let Some(i) = rs.iter().position(|o| o.0 < r.2 && o.2 > r.0 && o.1 < r.3 && o.3 > r.1) else {
                rs.push(r);
                continue;
            };
            let o = rs[i];
            let u = (r.0.min(o.0), r.1.min(o.1), r.2.max(o.2), r.3.max(o.3));
            if area(&u) <= area(&o) + area(&r) + slack {
                rs.swap_remove(i);
                todo.push(u);
                continue;
            }
            // The parts of `r` outside `o`: the full-width bands above and below it, then the sides.
            let (y0, y1) = (r.1.max(o.1), r.3.min(o.3));
            let parts = [(r.0, r.1, r.2, o.1), (r.0, o.3, r.2, r.3), (r.0, y0, o.0, y1), (o.2, y0, r.2, y1)];
            todo.extend(parts.into_iter().filter(|p| p.0 < p.2 && p.1 < p.3));
        }
        // Nothing to paint: one empty rect (an empty region means the whole canvas).
        self.region = if rs.is_empty() { vec![(0, 0, 0, 0)] } else { rs };
    }

    /// The frame's damage region (`begin_region`) in logical pixels: disjoint rects; empty = the whole canvas.
    pub fn region(&self) -> Vec<Rect> {
        let k = self.scale;
        self.region.iter().filter(|r| r.0 < r.2 && r.1 < r.3).map(|r| Rect::new(r.0 as f32 / k, r.1 as f32 / k, (r.2 - r.0) as f32 / k, (r.3 - r.1) as f32 / k)).collect()
    }

    /// Promise that `r` will be painted over opaquely before the frame ends; until `set_cover(None)`, rect fills
    /// leave it alone (a window background under the grid that covers it, the workspace under a maximized window).
    /// Saves filling those pixels twice; the caller must really cover all of `r`.
    pub fn set_cover(&mut self, r: Option<Rect>) {
        self.cover = r.map(|r| {
            // The same rounding as a clip to `r`, which the covering paint is drawn through.
            let k = self.scale;
            (fast_round_i32(r.x * k), fast_round_i32(r.y * k), fast_round_i32(r.right() * k), fast_round_i32(r.bottom() * k))
        });
    }

    /// Temporarily subtracts opaque covering rectangles `occluders` (logical px; rounded inward via [`keep_area`]
    /// so partially covered anti-aliased edge pixels remain untouched) from the frame's active damage region.
    /// Returns the previous region to restore via [`Self::pop_occluders`].
    pub fn push_occluders(&mut self, occluders: &[Rect]) -> Vec<(i32, i32, i32, i32)> {
        let prev = self.region.clone();
        if occluders.is_empty() {
            return prev;
        }
        let size = self.pixel_size();
        let mut cur: Vec<(i32, i32, i32, i32)> = if self.region.is_empty() {
            vec![(0, 0, size.0 as i32, size.1 as i32)]
        } else {
            self.region.clone()
        };
        let mut next: Vec<(i32, i32, i32, i32)> = Vec::with_capacity(cur.len() * 2 + 4);
        for &occ in occluders {
            let (ox0, oy0, ox1, oy1) = keep_area(occ, self.scale, size);
            if ox0 >= ox1 || oy0 >= oy1 {
                continue;
            }
            next.clear();
            for &(x0, y0, x1, y1) in &cur {
                if ox1 <= x0 || ox0 >= x1 || oy1 <= y0 || oy0 >= y1 {
                    next.push((x0, y0, x1, y1));
                    continue;
                }
                let (ix0, ix1) = (x0.max(ox0), x1.min(ox1));
                let (iy0, iy1) = (y0.max(oy0), y1.min(oy1));
                if y0 < iy0 {
                    next.push((x0, y0, x1, iy0));
                }
                if iy1 < y1 {
                    next.push((x0, iy1, x1, y1));
                }
                if x0 < ix0 {
                    next.push((x0, iy0, ix0, iy1));
                }
                if ix1 < x1 {
                    next.push((ix1, iy0, x1, iy1));
                }
            }
            std::mem::swap(&mut cur, &mut next);
            if cur.is_empty() {
                break;
            }
        }
        self.region = if cur.is_empty() { vec![(0, 0, 0, 0)] } else { cur };
        prev
    }

    /// Restores the damage region saved by [`Self::push_occluders`].
    pub fn pop_occluders(&mut self, prev: Vec<(i32, i32, i32, i32)>) {
        self.region = prev;
    }

    /// Move the pixels inside `r` by `dx`, `dy` whole device pixels (a scrolled view keeps what it already drew).
    /// `r` is rounded like a clip to it ([`shift_area`]); pixels moved past it are dropped, and the strip they leave
    /// behind keeps its old pixels for the caller to repaint. The device pixels wholly inside a `keep` rect
    /// ([`keep_area`]: a window drawn over the view) stay where they are.
    pub fn shift(&mut self, r: Rect, dx: i32, dy: i32, keep: &[Rect]) {
        let size = self.pixel_size();
        let area = shift_area(r, self.scale, size);
        let scale = self.scale;
        if let Some((px, stride, ox, oy, _)) = self.surface_u32_mut() {
            let (ox, oy) = (ox as i32, oy as i32);
            let at = |(x0, y0, x1, y1): (i32, i32, i32, i32)| (x0 + ox, y0 + oy, x1 + ox, y1 + oy);
            let keep: Vec<_> = keep.iter().map(|k| at(keep_area(*k, scale, size))).collect();
            shift_pixels(px, stride, at(area), dx, dy, &keep);
        } else {
            let keep: Vec<_> = keep.iter().map(|k| keep_area(*k, scale, size)).collect();
            shift_pixels(self.pixmap.pixels_mut(), size.0 as usize, area, dx, dy, &keep);
        }
    }

    /// Logical bounds of what drawing can reach now (the clip cut by the frame's region), or None: views cull work
    /// outside it (a waveform built for a strip that scrolled in, not for the whole clip).
    pub fn paint_bounds(&self) -> Option<Rect> {
        let (x0, y0, x1, y1) = self.clip_bounds();
        let k = self.scale;
        (x0 < x1 && y0 < y1).then(|| Rect::new(x0 as f32 / k, y0 as f32 / k, (x1 - x0) as f32 / k, (y1 - y0) as f32 / k))
    }

    pub fn clear(&mut self, c: Color) {
        let (w, h) = self.size();
        self.fill_rect(Rect::new(0.0, 0.0, w, h), c);
    }

    /// True when `b` (logical, padded by `pad`) lies entirely outside the current clip.
    fn outside(&self, b: tiny_skia::Rect, pad: f32) -> bool {
        !self.visible(Rect::new(b.left() - pad, b.top() - pad, b.width() + 2.0 * pad, b.height() + 2.0 * pad))
    }

    /// Device-pixel rectangle of a logical one, clamped to the canvas: (x, y, w, h).
    pub fn device_rect(&self, r: Rect) -> (usize, usize, usize, usize) {
        let k = self.scale;
        let (pw, ph) = self.pixel_size();
        let x0 = (fast_floor_i32(r.x * k).max(0) as usize).min(pw as usize);
        let y0 = (fast_floor_i32(r.y * k).max(0) as usize).min(ph as usize);
        let x1 = (fast_ceil_i32(r.right() * k).max(0) as usize).min(pw as usize);
        let y1 = (fast_ceil_i32(r.bottom() * k).max(0) as usize).min(ph as usize);
        (x0, y0, x1.saturating_sub(x0), y1.saturating_sub(y0))
    }

    /// Axis-aligned rectangle, snapped to device pixels. Bypasses the path rasterizer.
    pub fn fill_rect(&mut self, r: Rect, c: Color) {
        self.fill_rect_vgrad(r, c, c);
    }

    /// Batched solid-colour rectangles, bit-identical to calling [`Self::fill_rect`] for each rect in `rects`
    /// while acquiring the surface pointer, active clip list, and drawn-bounds union only once.
    pub fn fill_solid_rects(&mut self, rects: &[Rect], c: Color) {
        if rects.is_empty() {
            return;
        }
        if self.cover.is_some() || c.a == 0 {
            for &r in rects {
                self.fill_rect(r, c);
            }
            return;
        }
        let sc = self.scale;
        let clip_count = self.clip_count();
        let batch_bounds = if clip_count > 1 && rects.len() >= 4 {
            let (mut bx0, mut by0, mut bx1, mut by1) = (f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
            for &r in rects {
                bx0 = bx0.min(r.x);
                by0 = by0.min(r.y);
                bx1 = bx1.max(r.x + r.w);
                by1 = by1.max(r.y + r.h);
            }
            let (ix0, ix1) = snap_span(bx0, (bx1 - bx0).max(0.0), sc);
            let (iy0, iy1) = snap_span(by0, (by1 - by0).max(0.0), sc);
            Some((ix0 - 1, iy0 - 1, ix1 + 1, iy1 + 1))
        } else {
            None
        };
        let mut clips_stack = [(0i32, 0i32, 0i32, 0i32); 16];
        let mut clips_len = 0usize;
        let mut clips_heap: Vec<(i32, i32, i32, i32)> = Vec::new();
        for ci in 0..clip_count {
            let clip = self.clip_at(ci);
            if clip.0 >= clip.2 || clip.1 >= clip.3 {
                continue;
            }
            if let Some((bx0, by0, bx1, by1)) = batch_bounds
                && (clip.2 <= bx0 || clip.0 >= bx1 || clip.3 <= by0 || clip.1 >= by1)
            {
                continue;
            }
            if !clips_heap.is_empty() {
                clips_heap.push(clip);
            } else if clips_len < clips_stack.len() {
                clips_stack[clips_len] = clip;
                clips_len += 1;
            } else {
                clips_heap.extend_from_slice(&clips_stack);
                clips_heap.push(clip);
            }
        }
        let active_clips: &[(i32, i32, i32, i32)] = if !clips_heap.is_empty() { &clips_heap } else { &clips_stack[..clips_len] };
        if active_clips.is_empty() {
            return;
        }
        let Some((px, stride, ox, oy, bgra)) = self.surface_u32_mut() else {
            for &r in rects {
                self.fill_rect(r, c);
            }
            return;
        };
        let col = if bgra { swap_rb(c) } else { c };
        let (mut mx0, mut my0, mut mx1, mut my1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        if col.a == 255 {
            let v = u32::from_ne_bytes([col.r, col.g, col.b, 255]);
            if active_clips.len() == 1 {
                let (cx0, cy0, cx1, cy1) = active_clips[0];
                let clip_in_bounds = cy0 >= 0
                    && cx0 >= 0
                    && (oy + cy0 as isize) >= 0
                    && ((oy + (cy1 - 1) as isize) as usize * stride + ox + cx1 as usize) <= px.len();
                let base_ptr = px.as_mut_ptr();
                for &r in rects {
                    let (rx0, rx1) = snap_span(r.x, r.w, sc);
                    let (ry0, ry1) = snap_span(r.y, r.h, sc);
                    let (x0, x1) = (rx0.max(cx0), rx1.min(cx1));
                    let (y0, y1) = (ry0.max(cy0), ry1.min(cy1));
                    if x0 >= x1 || y0 >= y1 {
                        continue;
                    }
                    mx0 = mx0.min(x0);
                    my0 = my0.min(y0);
                    mx1 = mx1.max(x1);
                    my1 = my1.max(y1);
                    let x0u = x0 as usize;
                    let w = (x1 - x0) as usize;
                    if w <= 8 && clip_in_bounds {
                        let mut idx = (oy + y0 as isize) as usize * stride + ox + x0u;
                        for _ in y0..y1 {
                            // SAFETY: `clip_in_bounds` verified `(oy + cy1 - 1) * stride + ox + cx1 <= px.len()` and `[x0..x1) <= cx1`, `[y0..y1) <= cy1`.
                            unsafe {
                                let p = base_ptr.add(idx);
                                let mut k = 0usize;
                                while k < w {
                                    *p.add(k) = v;
                                    k += 1;
                                }
                            }
                            idx += stride;
                        }
                    } else if w <= 8 {
                        let mut idx = (oy + y0 as isize) as usize * stride + ox + x0u;
                        for _ in y0..y1 {
                            for p in &mut px[idx..idx + w] {
                                *p = v;
                            }
                            idx += stride;
                        }
                    } else {
                        fill_u32_rect(px, stride, oy, ox + x0u, y0, y1, w, v);
                    }
                }
            } else {
                for &r in rects {
                    let (rx0, rx1) = snap_span(r.x, r.w, sc);
                    let (ry0, ry1) = snap_span(r.y, r.h, sc);
                    for &(cx0, cy0, cx1, cy1) in active_clips {
                        let (x0, x1) = (rx0.max(cx0), rx1.min(cx1));
                        let (y0, y1) = (ry0.max(cy0), ry1.min(cy1));
                        if x0 >= x1 || y0 >= y1 {
                            continue;
                        }
                        mx0 = mx0.min(x0);
                        my0 = my0.min(y0);
                        mx1 = mx1.max(x1);
                        my1 = my1.max(y1);
                        let x0u = x0 as usize;
                        let w = (x1 - x0) as usize;
                        if w <= 8 {
                            let mut idx = (oy + y0 as isize) as usize * stride + ox + x0u;
                            for _ in y0..y1 {
                                for p in &mut px[idx..idx + w] {
                                    *p = v;
                                }
                                idx += stride;
                            }
                        } else {
                            fill_u32_rect(px, stride, oy, ox + x0u, y0, y1, w, v);
                        }
                    }
                }
            }
        } else {
            for &r in rects {
                let (rx0, rx1) = snap_span(r.x, r.w, sc);
                let (ry0, ry1) = snap_span(r.y, r.h, sc);
                for &(cx0, cy0, cx1, cy1) in active_clips {
                    let (x0, x1) = (rx0.max(cx0), rx1.min(cx1));
                    let (y0, y1) = (ry0.max(cy0), ry1.min(cy1));
                    if x0 >= x1 || y0 >= y1 {
                        continue;
                    }
                    mx0 = mx0.min(x0);
                    my0 = my0.min(y0);
                    mx1 = mx1.max(x1);
                    my1 = my1.max(y1);
                    let x0u = x0 as usize;
                    let w = (x1 - x0) as usize;
                    let mut idx = (oy + y0 as isize) as usize * stride + ox + x0u;
                    for _ in y0..y1 {
                        blend_row(&mut px[idx..idx + w], col);
                        idx += stride;
                    }
                }
            }
        }
        if mx0 < mx1 && my0 < my1 {
            self.mark(mx0, my0, mx1, my1);
        }
    }

    /// Batched solid opaque rounded rectangles sharing a common radius and colour (e.g. Channel Rack step buttons),
    /// bit-identical to calling [`Self::fill_rrect`] for each rect while resolving the corner mask, clip list, and
    /// surface pointer only once.
    pub fn fill_solid_rrects(&mut self, rects: &[Rect], radius: f32, c: Color) {
        if rects.is_empty() || c.a == 0 {
            return;
        }
        if self.cover.is_some() || c.a < 255 {
            for &r in rects {
                self.fill_rrect(r, radius, c);
            }
            return;
        }
        let sc = self.scale;
        let first = rects[0];
        let rad = radius.min(first.w * 0.5).min(first.h * 0.5);
        let rad_px = rad * sc;
        if rad_px <= 0.35 {
            self.fill_solid_rects(rects, c);
            return;
        }
        let (f_rx0, f_rx1) = snap_span(first.x, first.w, sc);
        let (f_ry0, f_ry1) = snap_span(first.y, first.h, sc);
        let cr = fast_ceil_i32(rad_px).min((f_rx1 - f_rx0) / 2).min((f_ry1 - f_ry0) / 2);
        if cr <= 0 || cr > 64 {
            for &r in rects {
                self.fill_rrect(r, radius, c);
            }
            return;
        }
        let clip_count = self.clip_count();
        let mut clips_stack = [(0i32, 0i32, 0i32, 0i32); 16];
        let mut clips_len = 0usize;
        let mut clips_heap: Vec<(i32, i32, i32, i32)> = Vec::new();
        for ci in 0..clip_count {
            let clip = self.clip_at(ci);
            if clip.0 >= clip.2 || clip.1 >= clip.3 {
                continue;
            }
            if !clips_heap.is_empty() {
                clips_heap.push(clip);
            } else if clips_len < clips_stack.len() {
                clips_stack[clips_len] = clip;
                clips_len += 1;
            } else {
                clips_heap.extend_from_slice(&clips_stack);
                clips_heap.push(clip);
            }
        }
        let active_clips: &[(i32, i32, i32, i32)] = if !clips_heap.is_empty() { &clips_heap } else { &clips_stack[..clips_len] };
        if active_clips.is_empty() {
            return;
        }
        let corner = self.get_rrect_corner(rad_px, cr);
        let cu = cr as usize;
        let mask = &corner.cov;
        let spans = &corner.spans;
        let Some((px, stride, ox, oy, bgra)) = self.surface_u32_mut() else {
            for &r in rects {
                self.fill_rrect(r, radius, c);
            }
            return;
        };
        let col = if bgra { swap_rb(c) } else { c };
        let v = u32::from_ne_bytes([col.r, col.g, col.b, 255]);
        let (cr_r, cr_g, cr_b) = (u32::from(col.r), u32::from(col.g), u32::from(col.b));
        let div = |x: u32| (x * 0x8081) >> 23;
        let (mut mx0, mut my0, mut mx1, mut my1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        for &r in rects {
            let r_rad = radius.min(r.w * 0.5).min(r.h * 0.5);
            let (rx0, rx1) = snap_span(r.x, r.w, sc);
            let (ry0, ry1) = snap_span(r.y, r.h, sc);
            if rx0 >= rx1 || ry0 >= ry1 {
                continue;
            }
            let r_cr = fast_ceil_i32(r_rad * sc).min((rx1 - rx0) / 2).min((ry1 - ry0) / 2);
            debug_assert_eq!(r_cr, cr, "fill_solid_rrects requires uniform corner radius");
            for &(cx0, cy0, cx1, cy1) in active_clips {
                let (x0, x1) = (rx0.max(cx0), rx1.min(cx1));
                let (y0, y1) = (ry0.max(cy0), ry1.min(cy1));
                if x0 >= x1 || y0 >= y1 {
                    continue;
                }
                mx0 = mx0.min(x0);
                my0 = my0.min(y0);
                mx1 = mx1.max(x1);
                my1 = my1.max(y1);
                let mid_y0 = y0.max(ry0 + cr);
                let mid_y1 = y1.min(ry1 - cr);
                if mid_y0 < mid_y1 {
                    let w = (x1 - x0) as usize;
                    fill_u32_rect(px, stride, oy, ox + x0 as usize, mid_y0, mid_y1, w, v);
                }
                let paint_band = |px: &mut [u32], by0: i32, by1: i32, is_bot: bool| {
                    for y in by0..by1 {
                        let my = if is_bot { (ry1 - 1 - y) as usize } else { (y - ry0) as usize };
                        let (aa_s, sol_s) = spans[my];
                        let (aa_i, sol_i) = (i32::from(aa_s), i32::from(sol_s));
                        let row_base = (oy + y as isize) as usize * stride + ox;
                        let sx0 = (rx0 + sol_i).max(x0);
                        let sx1 = (rx1 - sol_i).min(x1);
                        if sx0 < sx1 {
                            fill_u32_fast(&mut px[row_base + sx0 as usize..row_base + sx1 as usize], v);
                        }
                        if aa_i < sol_i {
                            let mrow = &mask[my * cu..(my + 1) * cu];
                            let lx0 = (rx0 + aa_i).max(x0);
                            let lx1 = (rx0 + sol_i).min(x1);
                            if lx0 < lx1 {
                                let dst = &mut px[row_base + lx0 as usize..row_base + lx1 as usize];
                                let src = &mrow[(lx0 - rx0) as usize..(lx1 - rx0) as usize];
                                for (p, &cov_u8) in dst.iter_mut().zip(src) {
                                    let cov = u32::from(cov_u8);
                                    if cov == 255 {
                                        *p = v;
                                    } else if cov > 0 {
                                        let inv = 255 - cov;
                                        let d = p.to_ne_bytes();
                                        let r = div(cr_r * cov + u32::from(d[0]) * inv + 127) as u8;
                                        let g = div(cr_g * cov + u32::from(d[1]) * inv + 127) as u8;
                                        let b = div(cr_b * cov + u32::from(d[2]) * inv + 127) as u8;
                                        let a = if d[3] == 255 { 255 } else { div(255 * cov + u32::from(d[3]) * inv + 127) as u8 };
                                        *p = u32::from_ne_bytes([r, g, b, a]);
                                    }
                                }
                            }
                            let rx_a0 = (rx1 - sol_i).max(x0);
                            let rx_a1 = (rx1 - aa_i).min(x1);
                            if rx_a0 < rx_a1 {
                                let dst = &mut px[row_base + rx_a0 as usize..row_base + rx_a1 as usize];
                                let m_start = (rx1 - rx_a1) as usize;
                                let m_end = (rx1 - rx_a0) as usize;
                                for (p, &cov_u8) in dst.iter_mut().zip(mrow[m_start..m_end].iter().rev()) {
                                    let cov = u32::from(cov_u8);
                                    if cov == 255 {
                                        *p = v;
                                    } else if cov > 0 {
                                        let inv = 255 - cov;
                                        let d = p.to_ne_bytes();
                                        let r = div(cr_r * cov + u32::from(d[0]) * inv + 127) as u8;
                                        let g = div(cr_g * cov + u32::from(d[1]) * inv + 127) as u8;
                                        let b = div(cr_b * cov + u32::from(d[2]) * inv + 127) as u8;
                                        let a = if d[3] == 255 { 255 } else { div(255 * cov + u32::from(d[3]) * inv + 127) as u8 };
                                        *p = u32::from_ne_bytes([r, g, b, a]);
                                    }
                                }
                            }
                        }
                    }
                };
                let top_y1 = y1.min(ry0 + cr);
                if y0 < top_y1 {
                    paint_band(px, y0, top_y1, false);
                }
                let bot_y0 = y0.max(ry1 - cr);
                if bot_y0 < y1 {
                    paint_band(px, bot_y0, y1, true);
                }
            }
        }
        if mx0 < mx1 && my0 < my1 {
            self.mark(mx0, my0, mx1, my1);
        }
    }

    /// Single-pass row-template grid renderer (Playlist / Piano roll): composites all row backgrounds, vertical tints
    /// and vertical grid lines in a tiny 1-row L1-resident template per distinct row color, then blits each scanline
    /// sequentially. Matches calling `fill_rect` for each band, then each overlay, then each `post_bands` bit-for-bit.
    pub fn fill_grid(&mut self, grid: Rect, bands: &[GridBand], overlays: &[GridOverlay], post_bands: &[GridBand]) {
        if bands.is_empty() && post_bands.is_empty() {
            return;
        }
        let sc = self.scale;
        let (gx0, gx1) = snap_span(grid.x, grid.w, sc);
        let (gy0, gy1) = snap_span(grid.y, grid.h, sc);
        if gx0 >= gx1 || gy0 >= gy1 {
            return;
        }
        // Collect active non-empty clip intersections and their horizontal union once so row templates are built once
        // even when occlusion culling splits the frame region into multiple disjoint rects.
        let clip_count = self.clip_count();
        let mut clips_stack = [(0i32, 0i32, 0i32, 0i32); 16];
        let mut clips_len = 0usize;
        let mut clips_heap: Vec<(i32, i32, i32, i32)> = Vec::new();
        let (mut ux0, mut ux1) = (i32::MAX, i32::MIN);
        for ci in 0..clip_count {
            let (cx0, cy0, cx1, cy1) = self.clip_at(ci);
            let (x0, x1) = (gx0.max(cx0), gx1.min(cx1));
            let (y0, y1) = (gy0.max(cy0), gy1.min(cy1));
            if x0 >= x1 || y0 >= y1 {
                continue;
            }
            // Fall back to fill_rect if a cover rect overlaps (rare; only during full workspace clear).
            if let Some((vx0, vy0, vx1, vy1)) = self.cover
                && vx0 < x1
                && vx1 > x0
                && vy0 < y1
                && vy1 > y0
            {
                for b in bands {
                    self.fill_rect(Rect::new(grid.x, b.y, grid.w, b.h), b.bg);
                }
                for o in overlays {
                    self.fill_rect(Rect::new(o.x, grid.y, o.w, grid.h), o.c);
                }
                for b in post_bands {
                    self.fill_rect(Rect::new(grid.x, b.y, grid.w, b.h), b.bg);
                }
                return;
            }
            ux0 = ux0.min(x0);
            ux1 = ux1.max(x1);
            let clip = (x0, y0, x1, y1);
            if !clips_heap.is_empty() {
                clips_heap.push(clip);
            } else if clips_len < clips_stack.len() {
                clips_stack[clips_len] = clip;
                clips_len += 1;
            } else {
                clips_heap.extend_from_slice(&clips_stack);
                clips_heap.push(clip);
            }
        }
        let active_clips: &[(i32, i32, i32, i32)] = if !clips_heap.is_empty() { &clips_heap } else { &clips_stack[..clips_len] };
        if active_clips.is_empty() {
            return;
        }
        for &(x0, y0, x1, y1) in active_clips {
            self.mark(x0, y0, x1, y1);
        }
        let mut scratch = std::mem::take(&mut self.grid_scratch);
        scratch.snapped_ov.clear();
        for o in overlays {
            if o.c.a == 0 {
                continue;
            }
            let (ox0, ox1) = snap_span(o.x, o.w, sc);
            let (ox0, ox1) = (ox0.max(ux0), ox1.min(ux1));
            if ox0 < ox1 {
                scratch.snapped_ov.push((ox0, ox1, o.c));
            }
        }
        let Some((px, stride, off_x, off_y, bgra)) = self.surface_u32_mut() else {
            self.grid_scratch = scratch;
            for b in bands {
                self.fill_rect(Rect::new(grid.x, b.y, grid.w, b.h), b.bg);
            }
            for o in overlays {
                self.fill_rect(Rect::new(o.x, grid.y, o.w, grid.h), o.c);
            }
            for b in post_bands {
                self.fill_rect(Rect::new(grid.x, b.y, grid.w, b.h), b.bg);
            }
            return;
        };
        let uw = (ux1 - ux0) as usize;
        scratch.templates_len = 0;
        scratch.snapped_bands.clear();
        for b in bands {
            if b.bg.a != 255 {
                continue;
            }
            let (by0, by1) = snap_span(b.y, b.h, sc);
            if by0 >= by1 {
                continue;
            }
            let tmpl_idx = match scratch.templates[..scratch.templates_len].iter().position(|(c, _)| *c == b.bg) {
                Some(i) => i,
                None => {
                    let idx = scratch.templates_len;
                    if idx == scratch.templates.len() {
                        scratch.templates.push((b.bg, Vec::with_capacity(uw)));
                    } else {
                        scratch.templates[idx].0 = b.bg;
                    }
                    let row = &mut scratch.templates[idx].1;
                    row.resize(uw, 0);
                    let bg = if bgra { swap_rb(b.bg) } else { b.bg };
                    fill_u32_fast(row, u32::from_ne_bytes([bg.r, bg.g, bg.b, bg.a]));
                    for &(ox0, ox1, oc) in &scratch.snapped_ov {
                        let slice = &mut row[(ox0 - ux0) as usize..(ox1 - ux0) as usize];
                        let oc = if bgra { swap_rb(oc) } else { oc };
                        if oc.a == 255 {
                            fill_u32_fast(slice, u32::from_ne_bytes([oc.r, oc.g, oc.b, 255]));
                        } else {
                            blend_row(slice, oc);
                        }
                    }
                    scratch.templates_len += 1;
                    idx
                }
            };
            scratch.snapped_bands.push((by0, by1, tmpl_idx));
        }
        scratch.post_templates_len = 0;
        scratch.snapped_post.clear();
        for b in post_bands {
            if b.bg.a == 0 {
                continue;
            }
            let (by0, by1) = snap_span(b.y, b.h, sc);
            if by0 >= by1 {
                continue;
            }
            let kind = if b.bg.a == 255 {
                let c = if bgra { swap_rb(b.bg) } else { b.bg };
                PostBandKind::Solid(u32::from_ne_bytes([c.r, c.g, c.b, 255]))
            } else if scratch.templates_len == 1 {
                let key = b.bg;
                let idx = match scratch.post_templates[..scratch.post_templates_len].iter().position(|(c, _)| *c == key) {
                    Some(i) => i,
                    None => {
                        let idx = scratch.post_templates_len;
                        if idx == scratch.post_templates.len() {
                            scratch.post_templates.push((key, Vec::with_capacity(uw)));
                        } else {
                            scratch.post_templates[idx].0 = key;
                        }
                        let row = &mut scratch.post_templates[idx].1;
                        row.clear();
                        row.extend_from_slice(&scratch.templates[0].1[..uw]);
                        let c = if bgra { swap_rb(b.bg) } else { b.bg };
                        blend_row(row, c);
                        scratch.post_templates_len += 1;
                        idx
                    }
                };
                PostBandKind::Template(idx)
            } else {
                PostBandKind::Blend(if bgra { swap_rb(b.bg) } else { b.bg })
            };
            scratch.snapped_post.push((by0, by1, kind));
        }
        let templates = &scratch.templates[..scratch.templates_len];
        let snapped_bands = &scratch.snapped_bands;
        let post_templates = &scratch.post_templates[..scratch.post_templates_len];
        let snapped_post = &scratch.snapped_post;
        for &(x0, y0, x1, y1) in active_clips {
            let w = (x1 - x0) as usize;
            let h = (y1 - y0) as usize;
            let sx = (x0 - ux0) as usize;
            let x_off = off_x + x0 as usize;
            if w * h >= 120_000 && h >= 16 {
                let mid_y = y0 + (y1 - y0) / 2;
                let split = (off_y + mid_y as isize) as usize * stride;
                let (px_lo, px_hi) = px.split_at_mut(split);
                par_2(
                    || blit_grid_slice(px_lo, stride, off_y, x_off, sx, w, y0, mid_y, 0, snapped_bands, templates, snapped_post, post_templates),
                    || blit_grid_slice(px_hi, stride, 0, x_off, sx, w, mid_y, y1, mid_y, snapped_bands, templates, snapped_post, post_templates),
                );
            } else {
                blit_grid_slice(px, stride, off_y, x_off, sx, w, y0, y1, 0, snapped_bands, templates, snapped_post, post_templates);
            }
        }
        self.grid_scratch = scratch;
    }

    /// One cell of a picture made of adjacent cells (meter and analyzer columns, waveform columns, heatmap cells):
    /// both edges rounded, so neighbours tile without gaps or overlaps at any scale. `fill_rect` keeps a thin
    /// rect's width instead, right for a lone line but at 150 % it leaves a gap after every other 1 px column
    /// (spec: ui/ui-scaling.md §4).
    pub fn fill_cell(&mut self, r: Rect, c: Color) {
        let k = self.scale;
        let span = |a: f32, len: f32| (fast_round_i32(a * k), fast_round_i32((a + len) * k));
        self.fill_px(span(r.x, r.w), span(r.y, r.h), c, c);
    }

    fn fill_rect_vgrad(&mut self, r: Rect, top: Color, bottom: Color) {
        let sc = self.scale;
        self.fill_px(snap_span(r.x, r.w, sc), snap_span(r.y, r.h, sc), top, bottom);
    }

    /// Fill the device-pixel span `[rx0, rx1) x [ry0, ry1)` inside the clip, `top` to `bottom` down the span.
    fn fill_px(&mut self, rx: (i32, i32), ry: (i32, i32), top: Color, bottom: Color) {
        self.fill_px_grad(rx, ry, ry, top, bottom);
    }

    /// Fill `[rx0, rx1) x [ry0, ry1)` with gradient evaluated over vertical span `grad_y`.
    fn fill_px_grad(&mut self, rx: (i32, i32), ry: (i32, i32), grad_y: (i32, i32), top: Color, bottom: Color) {
        for i in 0..self.clip_count() {
            let clip = self.clip_at(i);
            self.fill_px_in(clip, rx, ry, grad_y, top, bottom);
        }
    }

    fn fill_px_in(
        &mut self,
        (cx0, cy0, cx1, cy1): (i32, i32, i32, i32),
        (rx0, rx1): (i32, i32),
        (ry0, ry1): (i32, i32),
        (gy0, gy1): (i32, i32),
        top: Color,
        bottom: Color,
    ) {
        let (x0, x1) = (rx0.max(cx0), rx1.min(cx1));
        let (y0, y1) = (ry0.max(cy0), ry1.min(cy1));
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        if let Some((vx0, vy0, vx1, vy1)) = self.cover
            && vx0 < x1
            && vx1 > x0
            && vy0 < y1
            && vy1 > y0
        {
            // Fill only around the covered rect: the bands above and below, then left and right of it.
            let cover = self.cover.take();
            let (mx0, mx1) = (vx0.max(x0), vx1.min(x1));
            let (my0, my1) = (vy0.max(y0), vy1.min(y1));
            for (bx0, by0, bx1, by1) in [(x0, y0, x1, my0), (x0, my1, x1, y1), (x0, my0, mx0, my1), (mx1, my0, x1, my1)] {
                if bx0 < bx1 && by0 < by1 {
                    self.fill_px_in((bx0, by0, bx1, by1), (rx0, rx1), (ry0, ry1), (gy0, gy1), top, bottom);
                }
            }
            self.cover = cover;
            return;
        }
        self.mark(x0, y0, x1, y1);
        let span = (gy1 - gy0).max(1) as f32;
        let flat = top == bottom;
        let (x0u, x1u) = (x0 as usize, x1 as usize);
        let w = x1u - x0u;
        let Some((px, stride, ox, oy, bgra)) = self.surface_u32_mut() else {
            let pw = self.pixmap.width() as usize;
            return Self::fill_bytes(self.pixmap.data_mut(), pw, (x0u, x1u), (y0, y1), gy0, span, top, bottom);
        };
        let top = if bgra { swap_rb(top) } else { top };
        let bottom = if bgra { swap_rb(bottom) } else { bottom };
        if flat {
            if top.a == 255 {
                let v = u32::from_ne_bytes([top.r, top.g, top.b, 255]);
                fill_u32_rect(px, stride, oy, ox + x0u, y0, y1, w, v);
            } else if top.a > 0 {
                let mut idx = (oy + y0 as isize) as usize * stride + ox + x0u;
                for _ in y0..y1 {
                    blend_row(&mut px[idx..idx + w], top);
                    idx += stride;
                }
            }
            return;
        }
        let inv_span = 1.0 / span;
        let mut idx = (oy + y0 as isize) as usize * stride + ox + x0u;
        for y in y0..y1 {
            let c = top.mix(bottom, ((y - gy0) as f32 * inv_span).clamp(0.0, 1.0));
            let row = &mut px[idx..idx + w];
            if c.a == 255 {
                let v = u32::from_ne_bytes([c.r, c.g, c.b, 255]);
                if w <= 4 {
                    for p in row {
                        *p = v;
                    }
                } else {
                    fill_u32_fast(row, v);
                }
            } else if c.a > 0 {
                blend_row(row, c);
            }
            idx += stride;
        }
    }

    /// `fill_px_in` on bytes (an unaligned pixmap, not expected in practice).
    #[allow(clippy::too_many_arguments)]
    fn fill_bytes(data: &mut [u8], pw: usize, (x0, x1): (usize, usize), (y0, y1): (i32, i32), ry0: i32, span: f32, top: Color, bottom: Color) {
        for y in y0..y1 {
            let c = if top == bottom { top } else { top.mix(bottom, (y - ry0) as f32 / span) };
            let (sa, inv) = (u32::from(c.a), 255 - u32::from(c.a));
            for d in data[(y as usize * pw + x0) * 4..(y as usize * pw + x1) * 4].as_chunks_mut::<4>().0 {
                for (k, s) in [c.r, c.g, c.b].into_iter().enumerate() {
                    d[k] = ((u32::from(s) * sa + u32::from(d[k]) * inv) / 255) as u8;
                }
            }
        }
    }

    /// Elliptical radial gradient over `r`: `center` at the middle, `edge` where the normalized
    /// distance reaches 1 (the half-width / half-height), falling off with the square of the distance.
    pub fn fill_radial(&mut self, r: Rect, center: Color, edge: Color) {
        for i in 0..self.clip_count() {
            let clip = self.clip_at(i);
            self.fill_radial_in(clip, r, center, edge);
        }
    }

    fn fill_radial_in(&mut self, (cx0, cy0, cx1, cy1): (i32, i32, i32, i32), r: Rect, center: Color, edge: Color) {
        let k = self.scale;
        let x0 = fast_round_i32(r.x * k).max(cx0);
        let x1 = fast_round_i32(r.right() * k).min(cx1);
        let y0 = fast_round_i32(r.y * k).max(cy0);
        let y1 = fast_round_i32(r.bottom() * k).min(cy1);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        self.mark(x0, y0, x1, y1);
        let (mx, my) = (r.cx() * k, r.cy() * k);
        let (hw, hh) = ((r.w * k / 2.0).max(0.5), (r.h * k / 2.0).max(0.5));
        let (data, stride, ox, oy, bgra) = self.surface_bytes_mut();
        let center = if bgra { swap_rb(center) } else { center };
        let edge = if bgra { swap_rb(edge) } else { edge };
        for y in y0..y1 {
            let ny = (y as f32 + 0.5 - my) / hh;
            for x in x0..x1 {
                let nx = (x as f32 + 0.5 - mx) / hw;
                let t = nx * nx + ny * ny;
                let i = ((oy + y as isize) as usize * stride + ox + x as usize) * 4;
                let l = |a: u8, b: u8| fast_round_i32((f32::from(a) + (f32::from(b) - f32::from(a)) * t).clamp(0.0, 255.0)) as u8;
                data[i] = l(center.r, edge.r);
                data[i + 1] = l(center.g, edge.g);
                data[i + 2] = l(center.b, edge.b);
                data[i + 3] = 255;
            }
        }
    }

    /// Set single device pixels (corner details); `a` = 255 replaces, less blends.
    pub fn pixel(&mut self, x: f32, y: f32, c: Color) {
        self.fill_rect(Rect::new(x, y, 1.0, 1.0), c);
    }

    /// Vertical gradient fill (rounded when `radius > 0`).
    pub fn fill_rect_gradient(&mut self, r: Rect, top: Color, bottom: Color, radius: f32) {
        if radius <= 0.0 {
            self.fill_rect_vgrad(r, top, bottom);
            return;
        }
        self.fill_rrect_vgrad(r, radius, top, bottom);
    }

    pub fn fill_rrect(&mut self, r: Rect, radius: f32, c: Color) {
        if radius <= 0.0 {
            self.fill_rect(r, c);
            return;
        }
        self.fill_rrect_vgrad(r, radius, c, c);
    }

    /// Draws an outer rounded rectangle `r` in `border` with an inner rounded rectangle `inner` in `fill`, skipping
    /// the outer fill behind `inner`'s opaque core (100% pixel-identical to two `fill_rrect` calls with half the pixel
    /// writes).
    pub fn fill_rrect_outlined(&mut self, r: Rect, radius: f32, border: Color, inner: Rect, inner_radius: f32, fill: Color) {
        if fill.a == 255 && border.a == 255 && self.cover.is_none() && inner.w * inner.h >= 256.0 {
            let sc = self.scale;
            let (ix0, ix1) = snap_span(inner.x, inner.w, sc);
            let (iy0, iy1) = snap_span(inner.y, inner.h, sc);
            let irad = inner_radius.max(0.0).min(inner.w * 0.5).min(inner.h * 0.5);
            let icr = if irad * sc <= 0.35 {
                0
            } else {
                fast_ceil_i32(irad * sc).min((ix1 - ix0) / 2).min((iy1 - iy0) / 2)
            };
            let (hy0, hy1) = (iy0 + icr, iy1 - icr);
            if ix0 < ix1 && hy0 < hy1 {
                self.cover = Some((ix0, hy0, ix1, hy1));
                self.fill_rrect(r, radius, border);
                self.cover = None;
                self.fill_rrect(inner, inner_radius, fill);
                return;
            }
        }
        self.fill_rrect(r, radius, border);
        self.fill_rrect(inner, inner_radius, fill);
    }

    /// Single-pass opaque outlined rounded tile split horizontally at `split_y` between `top_col` (above) and
    /// `bot_col` (below), pixel-identical to painting `outline` on `r` (`out_rad`), then `top_col` on the top part of
    /// `inner` (`in_rad`) and `bot_col` on the bottom part of `inner` (`in_rad`) — zero interior overdraw and one clip
    /// traversal instead of 7 draw calls.
    #[allow(clippy::too_many_arguments)]
    pub fn fill_split_rrect_outlined(
        &mut self,
        r: Rect,
        out_rad: f32,
        outline: Color,
        inner: Rect,
        in_rad: f32,
        split_y: f32,
        top_col: Color,
        bot_col: Color,
    ) {
        if r.w <= 0.0 || r.h <= 0.0 || !self.visible(r.outset(1.0)) {
            return;
        }
        let sc = self.scale;
        let (rx0, rx1) = snap_span(r.x, r.w, sc);
        let (ry0, ry1) = snap_span(r.y, r.h, sc);
        if rx0 >= rx1 || ry0 >= ry1 {
            return;
        }
        let (ix0, ix1) = snap_span(inner.x, inner.w, sc);
        let (iy0, iy1) = snap_span(inner.y, inner.h, sc);
        let sy = fast_round_i32(split_y * sc);
        let out_r = out_rad.max(0.0).min(r.w * 0.5).min(r.h * 0.5);
        let in_r = in_rad.max(0.0).min(inner.w * 0.5).min(inner.h * 0.5);
        let out_rad_px = out_r * sc;
        let in_rad_px = in_r * sc;
        let out_cr = if out_rad_px <= 0.35 { 0 } else { fast_ceil_i32(out_rad_px).min((rx1 - rx0) / 2).min((ry1 - ry0) / 2) };
        let in_cr = if in_rad_px <= 0.35 { 0 } else { fast_ceil_i32(in_rad_px).min((ix1 - ix0) / 2).min((iy1 - iy0) / 2) };
        if self.cover.is_none()
            && outline.a == 255
            && top_col.a == 255
            && bot_col.a == 255
            && out_cr > 0
            && out_cr <= 64
            && in_cr > 0
            && in_cr <= 64
            && ix0 >= rx0
            && ix1 <= rx1
            && iy0 >= ry0
            && iy1 <= ry1
            && ry0 + out_cr <= ry1 - out_cr
            && iy0 + in_cr <= sy
            && sy <= iy1 - in_cr
            && ix0 + in_cr <= ix1 - in_cr
            && self.surface_u32_mut().is_some()
        {
            let out_corner = self.get_rrect_corner(out_rad_px, out_cr);
            let in_corner = self.get_rrect_corner(in_rad_px, in_cr);
            let out_cu = out_cr as usize;
            let in_cu = in_cr as usize;
            let out_mask = &out_corner.cov;
            let out_spans = &out_corner.spans;
            let in_mask = &in_corner.cov;
            let in_spans = &in_corner.spans;
            let clip_count = self.clip_count();
            let div = |x: u32| (x * 0x8081) >> 23;
            for ci in 0..clip_count {
                let (cx0, cy0, cx1, cy1) = self.clip_at(ci);
                let (x0, x1) = (rx0.max(cx0), rx1.min(cx1));
                let (y0, y1) = (ry0.max(cy0), ry1.min(cy1));
                if x0 >= x1 || y0 >= y1 {
                    continue;
                }
                self.mark(x0, y0, x1, y1);
                let Some((px, stride, ox, oy, bgra)) = self.surface_u32_mut() else {
                    break;
                };
                let c_out = if bgra { swap_rb(outline) } else { outline };
                let c_top = if bgra { swap_rb(top_col) } else { top_col };
                let c_bot = if bgra { swap_rb(bot_col) } else { bot_col };
                let v_out = u32::from_ne_bytes([c_out.r, c_out.g, c_out.b, 255]);
                let v_top = u32::from_ne_bytes([c_top.r, c_top.g, c_top.b, 255]);
                let v_bot = u32::from_ne_bytes([c_bot.r, c_bot.g, c_bot.b, 255]);
                let blend_aa_pair = |px: &mut [u32], row_base: usize, bx0: i32, bx1: i32, aa_i: i32, sol_i: i32, mrow: &[u8], c: Color, v: u32, cl_x0: i32, cl_x1: i32| {
                    let (cr_r, cr_g, cr_b) = (u32::from(c.r), u32::from(c.g), u32::from(c.b));
                    let lx0 = (bx0 + aa_i).max(cl_x0);
                    let lx1 = (bx0 + sol_i).min(cl_x1);
                    if lx0 < lx1 {
                        let dst = &mut px[row_base + lx0 as usize..row_base + lx1 as usize];
                        let src = &mrow[(lx0 - bx0) as usize..(lx1 - bx0) as usize];
                        for (p, &cov_u8) in dst.iter_mut().zip(src) {
                            let cov = u32::from(cov_u8);
                            if cov == 255 {
                                *p = v;
                            } else if cov > 0 {
                                let inv = 255 - cov;
                                let d = p.to_ne_bytes();
                                let r = div(cr_r * cov + u32::from(d[0]) * inv + 127) as u8;
                                let g = div(cr_g * cov + u32::from(d[1]) * inv + 127) as u8;
                                let b = div(cr_b * cov + u32::from(d[2]) * inv + 127) as u8;
                                let a = if d[3] == 255 { 255 } else { div(255 * cov + u32::from(d[3]) * inv + 127) as u8 };
                                *p = u32::from_ne_bytes([r, g, b, a]);
                            }
                        }
                    }
                    let rx_a0 = (bx1 - sol_i).max(cl_x0);
                    let rx_a1 = (bx1 - aa_i).min(cl_x1);
                    if rx_a0 < rx_a1 {
                        let dst = &mut px[row_base + rx_a0 as usize..row_base + rx_a1 as usize];
                        let m_start = (bx1 - rx_a1) as usize;
                        let m_end = (bx1 - rx_a0) as usize;
                        for (p, &cov_u8) in dst.iter_mut().zip(mrow[m_start..m_end].iter().rev()) {
                            let cov = u32::from(cov_u8);
                            if cov == 255 {
                                *p = v;
                            } else if cov > 0 {
                                let inv = 255 - cov;
                                let d = p.to_ne_bytes();
                                let r = div(cr_r * cov + u32::from(d[0]) * inv + 127) as u8;
                                let g = div(cr_g * cov + u32::from(d[1]) * inv + 127) as u8;
                                let b = div(cr_b * cov + u32::from(d[2]) * inv + 127) as u8;
                                let a = if d[3] == 255 { 255 } else { div(255 * cov + u32::from(d[3]) * inv + 127) as u8 };
                                *p = u32::from_ne_bytes([r, g, b, a]);
                            }
                        }
                    }
                };
                // 1a. Outer top & bottom corner bands (skip interior opaque hole [ix0+in_cr .. ix1-in_cr) when inside iy0..iy1).
                let paint_outer_band = |px: &mut [u32], by0: i32, by1: i32, is_bot: bool| {
                    for y in by0..by1 {
                        let my = if is_bot { (ry1 - 1 - y) as usize } else { (y - ry0) as usize };
                        let (aa_s, sol_s) = out_spans[my];
                        let (aa_i, sol_i) = (i32::from(aa_s), i32::from(sol_s));
                        let row_base = (oy + y as isize) as usize * stride + ox;
                        let sx0 = (rx0 + sol_i).max(x0);
                        let sx1 = (rx1 - sol_i).min(x1);
                        if sx0 < sx1 {
                            if y >= iy0 && y < iy1 {
                                let hx0 = (ix0 + in_cr).clamp(sx0, sx1);
                                let hx1 = (ix1 - in_cr).clamp(hx0, sx1);
                                if sx0 < hx0 {
                                    fill_u32_fast(&mut px[row_base + sx0 as usize..row_base + hx0 as usize], v_out);
                                }
                                if hx1 < sx1 {
                                    fill_u32_fast(&mut px[row_base + hx1 as usize..row_base + sx1 as usize], v_out);
                                }
                            } else {
                                fill_u32_fast(&mut px[row_base + sx0 as usize..row_base + sx1 as usize], v_out);
                            }
                        }
                        if aa_i < sol_i {
                            let mrow = &out_mask[my * out_cu..(my + 1) * out_cu];
                            blend_aa_pair(px, row_base, rx0, rx1, aa_i, sol_i, mrow, c_out, v_out, x0, x1);
                        }
                    }
                };
                let otop_y1 = y1.min(ry0 + out_cr);
                if y0 < otop_y1 {
                    paint_outer_band(px, y0, otop_y1, false);
                }
                let obot_y0 = y0.max(ry1 - out_cr);
                if obot_y0 < y1 {
                    paint_outer_band(px, obot_y0, y1, true);
                }
                // 1b. Outer middle border strips (and behind inner corners if in_cr extends past out_cr).
                let omid_y0 = y0.max(ry0 + out_cr);
                let omid_y1 = y1.min(ry1 - out_cr);
                if omid_y0 < omid_y1 {
                    for y in omid_y0..omid_y1 {
                        let row_base = (oy + y as isize) as usize * stride + ox;
                        if y < iy0 || y >= iy1 {
                            fill_u32_fast(&mut px[row_base + x0 as usize..row_base + x1 as usize], v_out);
                        } else {
                            let in_corner_row = y < iy0 + in_cr || y >= iy1 - in_cr;
                            let lx1 = (if in_corner_row { ix0 + in_cr } else { ix0 }).min(x1);
                            if x0 < lx1 {
                                fill_u32_fast(&mut px[row_base + x0 as usize..row_base + lx1 as usize], v_out);
                            }
                            let rx_s0 = (if in_corner_row { ix1 - in_cr } else { ix1 }).max(x0);
                            if rx_s0 < x1 {
                                fill_u32_fast(&mut px[row_base + rx_s0 as usize..row_base + x1 as usize], v_out);
                            }
                        }
                    }
                }
                // 2. Inner top title & bottom body.
                let (ix_a, ix_b) = (ix0.max(cx0), ix1.min(cx1));
                if ix_a < ix_b {
                    let iw = (ix_b - ix_a) as usize;
                    let (ty_a, ty_b) = (iy0.max(cy0), sy.min(cy1));
                    if ty_a < ty_b {
                        let itop_y1 = ty_b.min(iy0 + in_cr);
                        for y in ty_a..itop_y1 {
                            let my = (y - iy0) as usize;
                            let (aa_s, sol_s) = in_spans[my];
                            let (aa_i, sol_i) = (i32::from(aa_s), i32::from(sol_s));
                            let row_base = (oy + y as isize) as usize * stride + ox;
                            let sx0 = (ix0 + sol_i).max(ix_a);
                            let sx1 = (ix1 - sol_i).min(ix_b);
                            if sx0 < sx1 {
                                fill_u32_fast(&mut px[row_base + sx0 as usize..row_base + sx1 as usize], v_top);
                            }
                            if aa_i < sol_i {
                                let mrow = &in_mask[my * in_cu..(my + 1) * in_cu];
                                blend_aa_pair(px, row_base, ix0, ix1, aa_i, sol_i, mrow, c_top, v_top, ix_a, ix_b);
                            }
                        }
                        let tflat_y0 = ty_a.max(iy0 + in_cr);
                        if tflat_y0 < ty_b {
                            fill_u32_rect(px, stride, oy, ox + ix_a as usize, tflat_y0, ty_b, iw, v_top);
                        }
                    }
                    let (by_a, by_b) = (sy.max(cy0), iy1.min(cy1));
                    if by_a < by_b {
                        let bflat_y1 = by_b.min(iy1 - in_cr);
                        if by_a < bflat_y1 {
                            fill_u32_rect(px, stride, oy, ox + ix_a as usize, by_a, bflat_y1, iw, v_bot);
                        }
                        let ibot_y0 = by_a.max(iy1 - in_cr);
                        for y in ibot_y0..by_b {
                            let my = (iy1 - 1 - y) as usize;
                            let (aa_s, sol_s) = in_spans[my];
                            let (aa_i, sol_i) = (i32::from(aa_s), i32::from(sol_s));
                            let row_base = (oy + y as isize) as usize * stride + ox;
                            let sx0 = (ix0 + sol_i).max(ix_a);
                            let sx1 = (ix1 - sol_i).min(ix_b);
                            if sx0 < sx1 {
                                fill_u32_fast(&mut px[row_base + sx0 as usize..row_base + sx1 as usize], v_bot);
                            }
                            if aa_i < sol_i {
                                let mrow = &in_mask[my * in_cu..(my + 1) * in_cu];
                                blend_aa_pair(px, row_base, ix0, ix1, aa_i, sol_i, mrow, c_bot, v_bot, ix_a, ix_b);
                            }
                        }
                    }
                }
            }
            return;
        }
        // General fallback (tiny clips, translucent colors, active cover, or non-u32 target).
        self.fill_rrect(r, out_r, outline);
        let title_cap = ((split_y - inner.y) + in_r).min(inner.h);
        if title_cap > 0.0 {
            self.fill_rrect(Rect::new(inner.x, inner.y, inner.w, title_cap), in_r, top_col);
        }
        let body_h = (inner.bottom() - split_y).max(0.0);
        if body_h > 0.0 {
            let br_bot = (in_r * 2.0 + 1.0).min(body_h);
            let flat_h = (body_h - in_r).max(0.0);
            if flat_h > 0.0 {
                self.fill_rect(Rect::new(inner.x, split_y, inner.w, flat_h), bot_col);
            }
            if br_bot > 0.0 {
                self.fill_rrect(Rect::new(inner.x, inner.bottom() - br_bot, inner.w, br_bot), in_r, bot_col);
                if flat_h == 0.0 {
                    self.fill_rect(Rect::new(inner.x, split_y, inner.w, in_r.min(body_h)), bot_col);
                }
            }
        }
    }

    fn get_rrect_corner(&mut self, rad_px: f32, cr: i32) -> Rc<RrectCorner> {
        let key = (rad_px.to_bits(), cr);
        if let Some(idx) = self.rrect_corners.iter().position(|(k, _)| *k == key) {
            if idx != 0 {
                self.rrect_corners.swap(0, idx);
            }
            return self.rrect_corners[0].1.clone();
        }
        let rad_outer = rad_px + 0.5;
        let rad_inner = (rad_px - 0.5).max(0.0);
        let r_out2 = rad_outer * rad_outer;
        let r_in2 = rad_inner * rad_inner;
        let cu = cr as usize;
        let mut cov = vec![0u8; cu * cu];
        let mut spans = Vec::with_capacity(cu);
        for ly in 0..cu {
            let dy = (ly as f32 + 0.5) - rad_px;
            let dy2 = dy * dy;
            let row = &mut cov[ly * cu..(ly + 1) * cu];
            for lx in 0..cu {
                let dx = (lx as f32 + 0.5) - rad_px;
                let dist2 = dx * dx + dy2;
                if dist2 < r_out2 {
                    row[lx] = if dist2 <= r_in2 {
                        255
                    } else {
                        ((rad_outer - dist2.sqrt()).clamp(0.0, 1.0) * 255.0 + 0.5) as u8
                    };
                }
            }
            let mut aa_s = 0usize;
            while aa_s < cu && row[aa_s] == 0 {
                aa_s += 1;
            }
            let mut sol_s = cu;
            while sol_s > aa_s && row[sol_s - 1] == 255 {
                sol_s -= 1;
            }
            spans.push((aa_s as u8, sol_s as u8));
        }
        let m = Rc::new(RrectCorner { cov: cov.into_boxed_slice(), spans: spans.into_boxed_slice() });
        if self.rrect_corners.len() >= 128 {
            self.rrect_corners.clear();
        }
        self.rrect_corners.push((key, m.clone()));
        let last = self.rrect_corners.len() - 1;
        if last != 0 {
            self.rrect_corners.swap(0, last);
        }
        m
    }

    /// Paints an opaque rounded rectangle `fg` over a known solid opaque background `bg` inside `r` in a single
    /// write-only pass (zero framebuffer reads for the corner anti-aliasing). Bit-exact to `fill_rect(r, bg)`
    /// followed by `fill_rrect(r, radius, fg)`.
    pub fn fill_rrect_on_bg(&mut self, r: Rect, radius: f32, fg: Color, bg: Color) {
        if r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        if fg.a != 255 || bg.a != 255 || self.cover.is_some() {
            self.fill_rect(r, bg);
            self.fill_rrect(r, radius, fg);
            return;
        }
        let sc = self.scale;
        let (rx0, rx1) = snap_span(r.x, r.w, sc);
        let (ry0, ry1) = snap_span(r.y, r.h, sc);
        if rx0 >= rx1 || ry0 >= ry1 {
            return;
        }
        let rad = radius.min(r.w * 0.5).min(r.h * 0.5);
        let rad_px = rad * sc;
        let cr = if rad_px <= 0.35 {
            0
        } else {
            fast_ceil_i32(rad_px).min((rx1 - rx0) / 2).min((ry1 - ry0) / 2)
        };
        if cr <= 0 {
            self.fill_px((rx0, rx1), (ry0, ry1), fg, fg);
            return;
        }
        if cr > 64 {
            self.fill_rect(r, bg);
            self.fill_rrect(r, radius, fg);
            return;
        }
        let clip_count = self.clip_count();
        let mut hit = [(0i32, 0i32, 0i32, 0i32); 8];
        let mut n_hit = 0usize;
        if clip_count <= hit.len() {
            for ci in 0..clip_count {
                let (cx0, cy0, cx1, cy1) = self.clip_at(ci);
                let (x0, x1) = (rx0.max(cx0), rx1.min(cx1));
                let (y0, y1) = (ry0.max(cy0), ry1.min(cy1));
                if x0 < x1 && y0 < y1 {
                    hit[n_hit] = (x0, y0, x1, y1);
                    n_hit += 1;
                }
            }
            if n_hit == 0 {
                return;
            }
        } else {
            self.fill_rect(r, bg);
            self.fill_rrect(r, radius, fg);
            return;
        }
        let corner = self.get_rrect_corner(rad_px, cr);
        for &(x0, y0, x1, y1) in &hit[..n_hit] {
            self.mark(x0, y0, x1, y1);
        }
        let Some((px, stride, ox, oy, bgra)) = self.surface_u32_mut() else {
            self.fill_rect(r, bg);
            self.fill_rrect(r, radius, fg);
            return;
        };
        let fc = if bgra { swap_rb(fg) } else { fg };
        let bc = if bgra { swap_rb(bg) } else { bg };
        let fv = u32::from_ne_bytes([fc.r, fc.g, fc.b, 255]);
        let bv = u32::from_ne_bytes([bc.r, bc.g, bc.b, 255]);
        let (fr, fg_g, fb) = (u32::from(fc.r), u32::from(fc.g), u32::from(fc.b));
        let (br, bg_g, bb) = (u32::from(bc.r), u32::from(bc.g), u32::from(bc.b));
        let div = |x: u32| (x * 0x8081) >> 23;
        let cu = cr as usize;
        let mask = &corner.cov;
        let spans = &corner.spans;
        for &(x0, y0, x1, y1) in &hit[..n_hit] {
            let mid_y0 = y0.max(ry0 + cr);
            let mid_y1 = y1.min(ry1 - cr);
            if mid_y0 < mid_y1 {
                let w = (x1 - x0) as usize;
                fill_u32_rect(px, stride, oy, ox + x0 as usize, mid_y0, mid_y1, w, fv);
            }
            let paint_band = |px: &mut [u32], by0: i32, by1: i32, is_bot: bool| {
                for y in by0..by1 {
                    let my = if is_bot { (ry1 - 1 - y) as usize } else { (y - ry0) as usize };
                    let (aa_s, sol_s) = spans[my];
                    let (aa_i, sol_i) = (i32::from(aa_s), i32::from(sol_s));
                    let row_base = (oy + y as isize) as usize * stride + ox;
                    // Left outside-corner background strip.
                    let bg_lx1 = (rx0 + aa_i).min(x1);
                    if x0 < bg_lx1 {
                        fill_u32_small(&mut px[row_base + x0 as usize..row_base + bg_lx1 as usize], bv);
                    }
                    // Solid center span.
                    let sx0 = (rx0 + sol_i).max(x0);
                    let sx1 = (rx1 - sol_i).min(x1);
                    if sx0 < sx1 {
                        let span = &mut px[row_base + sx0 as usize..row_base + sx1 as usize];
                        if span.len() <= 64 {
                            fill_u32_small(span, fv);
                        } else {
                            fill_u32_fast(span, fv);
                        }
                    }
                    // Right outside-corner background strip.
                    let bg_rx0 = (rx1 - aa_i).max(x0);
                    if bg_rx0 < x1 {
                        fill_u32_small(&mut px[row_base + bg_rx0 as usize..row_base + x1 as usize], bv);
                    }
                    if aa_i < sol_i {
                        let mrow = &mask[my * cu..(my + 1) * cu];
                        let lx0 = (rx0 + aa_i).max(x0);
                        let lx1 = (rx0 + sol_i).min(x1);
                        if lx0 < lx1 {
                            let dst = &mut px[row_base + lx0 as usize..row_base + lx1 as usize];
                            let src = &mrow[(lx0 - rx0) as usize..(lx1 - rx0) as usize];
                            for (p, &cov_u8) in dst.iter_mut().zip(src) {
                                let cov = u32::from(cov_u8);
                                if cov == 255 {
                                    *p = fv;
                                } else if cov == 0 {
                                    *p = bv;
                                } else {
                                    let inv = 255 - cov;
                                    let r = div(fr * cov + br * inv + 127) as u8;
                                    let g = div(fg_g * cov + bg_g * inv + 127) as u8;
                                    let b = div(fb * cov + bb * inv + 127) as u8;
                                    *p = u32::from_ne_bytes([r, g, b, 255]);
                                }
                            }
                        }
                        let rx_a0 = (rx1 - sol_i).max(x0);
                        let rx_a1 = (rx1 - aa_i).min(x1);
                        if rx_a0 < rx_a1 {
                            let dst = &mut px[row_base + rx_a0 as usize..row_base + rx_a1 as usize];
                            let m_start = (rx1 - rx_a1) as usize;
                            let m_end = (rx1 - rx_a0) as usize;
                            for (p, &cov_u8) in dst.iter_mut().zip(mrow[m_start..m_end].iter().rev()) {
                                let cov = u32::from(cov_u8);
                                if cov == 255 {
                                    *p = fv;
                                } else if cov == 0 {
                                    *p = bv;
                                } else {
                                    let inv = 255 - cov;
                                    let r = div(fr * cov + br * inv + 127) as u8;
                                    let g = div(fg_g * cov + bg_g * inv + 127) as u8;
                                    let b = div(fb * cov + bb * inv + 127) as u8;
                                    *p = u32::from_ne_bytes([r, g, b, 255]);
                                }
                            }
                        }
                    }
                }
            };
            let top_y1 = y1.min(ry0 + cr);
            if y0 < top_y1 {
                paint_band(px, y0, top_y1, false);
            }
            let bot_y0 = y0.max(ry1 - cr);
            if bot_y0 < y1 {
                paint_band(px, bot_y0, y1, true);
            }
        }
    }

    /// Analytical rounded-rectangle rasterizer (flat or vertical gradient): fills the interior rectangles directly
    /// and computes exact anti-aliased circle coverage only for the 4 tiny `cr x cr` corner squares (zero allocations).
    fn fill_rrect_vgrad(&mut self, r: Rect, radius: f32, top: Color, bottom: Color) {
        if r.w <= 0.0 || r.h <= 0.0 || (top.a == 0 && bottom.a == 0) {
            return;
        }
        if !self.visible(r.outset(1.0)) {
            return;
        }
        let sc = self.scale;
        let (rx0, rx1) = snap_span(r.x, r.w, sc);
        let (ry0, ry1) = snap_span(r.y, r.h, sc);
        if rx0 >= rx1 || ry0 >= ry1 {
            return;
        }
        let rad = radius.min(r.w * 0.5).min(r.h * 0.5);
        let rad_px = rad * sc;
        if rad_px <= 0.35 {
            self.fill_px((rx0, rx1), (ry0, ry1), top, bottom);
            return;
        }
        let cr = fast_ceil_i32(rad_px).min((rx1 - rx0) / 2).min((ry1 - ry0) / 2);
        if cr <= 0 {
            self.fill_px((rx0, rx1), (ry0, ry1), top, bottom);
            return;
        }
        let flat = top == bottom;
        let clip_count = self.clip_count();
        let div = |x: u32| (x * 0x8081) >> 23;
        if cr <= 64 {
            let cover = self.cover;
            // Dedicated branch-free single-pass fast path for uncovered flat opaque rounded rectangles (95%+ of boxes):
            if flat && top.a == 255 && cover.is_none() && clip_count <= 8 {
                let mut hit = [(0i32, 0i32, 0i32, 0i32); 8];
                let mut n_hit = 0usize;
                for ci in 0..clip_count {
                    let (cx0, cy0, cx1, cy1) = self.clip_at(ci);
                    let (x0, x1) = (rx0.max(cx0), rx1.min(cx1));
                    let (y0, y1) = (ry0.max(cy0), ry1.min(cy1));
                    if x0 < x1 && y0 < y1 {
                        hit[n_hit] = (x0, y0, x1, y1);
                        n_hit += 1;
                    }
                }
                if n_hit == 0 {
                    return;
                }
                let corner = self.get_rrect_corner(rad_px, cr);
                for &(x0, y0, x1, y1) in &hit[..n_hit] {
                    self.mark(x0, y0, x1, y1);
                }
                if let Some((px, stride, ox, oy, bgra)) = self.surface_u32_mut() {
                    let cu = cr as usize;
                    let mask = &corner.cov;
                    let spans = &corner.spans;
                    let c = if bgra { swap_rb(top) } else { top };
                    let v = u32::from_ne_bytes([c.r, c.g, c.b, 255]);
                    let (cr_r, cr_g, cr_b) = (u32::from(c.r), u32::from(c.g), u32::from(c.b));
                    for &(x0, y0, x1, y1) in &hit[..n_hit] {
                        let mid_y0 = y0.max(ry0 + cr);
                        let mid_y1 = y1.min(ry1 - cr);
                        if mid_y0 < mid_y1 {
                            let w = (x1 - x0) as usize;
                            fill_u32_rect(px, stride, oy, ox + x0 as usize, mid_y0, mid_y1, w, v);
                        }
                        let paint_band = |px: &mut [u32], by0: i32, by1: i32, is_bot: bool| {
                            for y in by0..by1 {
                                let my = if is_bot { (ry1 - 1 - y) as usize } else { (y - ry0) as usize };
                                let (aa_s, sol_s) = spans[my];
                                let (aa_i, sol_i) = (i32::from(aa_s), i32::from(sol_s));
                                let row_base = (oy + y as isize) as usize * stride + ox;
                                let sx0 = (rx0 + sol_i).max(x0);
                                let sx1 = (rx1 - sol_i).min(x1);
                                if sx0 < sx1 {
                                    let span = &mut px[row_base + sx0 as usize..row_base + sx1 as usize];
                                    if span.len() <= 64 {
                                        fill_u32_small(span, v);
                                    } else {
                                        fill_u32_fast(span, v);
                                    }
                                }
                                if aa_i < sol_i {
                                    let mrow = &mask[my * cu..(my + 1) * cu];
                                    let lx0 = (rx0 + aa_i).max(x0);
                                    let lx1 = (rx0 + sol_i).min(x1);
                                    if lx0 < lx1 {
                                        let dst = &mut px[row_base + lx0 as usize..row_base + lx1 as usize];
                                        let src = &mrow[(lx0 - rx0) as usize..(lx1 - rx0) as usize];
                                        for (p, &cov_u8) in dst.iter_mut().zip(src) {
                                            let cov = u32::from(cov_u8);
                                            if cov == 255 {
                                                *p = v;
                                            } else if cov > 0 {
                                                let inv = 255 - cov;
                                                let d = p.to_ne_bytes();
                                                let r = div(cr_r * cov + u32::from(d[0]) * inv + 127) as u8;
                                                let g = div(cr_g * cov + u32::from(d[1]) * inv + 127) as u8;
                                                let b = div(cr_b * cov + u32::from(d[2]) * inv + 127) as u8;
                                                let a = if d[3] == 255 { 255 } else { div(255 * cov + u32::from(d[3]) * inv + 127) as u8 };
                                                *p = u32::from_ne_bytes([r, g, b, a]);
                                            }
                                        }
                                    }
                                    let rx_a0 = (rx1 - sol_i).max(x0);
                                    let rx_a1 = (rx1 - aa_i).min(x1);
                                    if rx_a0 < rx_a1 {
                                        let dst = &mut px[row_base + rx_a0 as usize..row_base + rx_a1 as usize];
                                        let m_start = (rx1 - rx_a1) as usize;
                                        let m_end = (rx1 - rx_a0) as usize;
                                        for (p, &cov_u8) in dst.iter_mut().zip(mrow[m_start..m_end].iter().rev()) {
                                            let cov = u32::from(cov_u8);
                                            if cov == 255 {
                                                *p = v;
                                            } else if cov > 0 {
                                                let inv = 255 - cov;
                                                let d = p.to_ne_bytes();
                                                let r = div(cr_r * cov + u32::from(d[0]) * inv + 127) as u8;
                                                let g = div(cr_g * cov + u32::from(d[1]) * inv + 127) as u8;
                                                let b = div(cr_b * cov + u32::from(d[2]) * inv + 127) as u8;
                                                let a = if d[3] == 255 { 255 } else { div(255 * cov + u32::from(d[3]) * inv + 127) as u8 };
                                                *p = u32::from_ne_bytes([r, g, b, a]);
                                            }
                                        }
                                    }
                                }
                            }
                        };
                        let top_y1 = y1.min(ry0 + cr);
                        if y0 < top_y1 {
                            paint_band(px, y0, top_y1, false);
                        }
                        let bot_y0 = y0.max(ry1 - cr);
                        if bot_y0 < y1 {
                            paint_band(px, bot_y0, y1, true);
                        }
                    }
                    return;
                }
            }
            let corner = self.get_rrect_corner(rad_px, cr);
            let cu = cr as usize;
            let mask = &corner.cov;
            let spans = &corner.spans;
            // Fast single-pass path for opaque vertical gradients and covered opaque rounded rectangles:
            if top.a == 255 && bottom.a == 255 {
                let inv_span = 1.0 / (ry1 - ry0).max(1) as f32;
                let fill_span = |px: &mut [u32], row_base: usize, a: i32, b: i32, v: u32| {
                    let s = &mut px[row_base + a as usize..row_base + b as usize];
                    if s.len() <= 64 {
                        fill_u32_small(s, v);
                    } else {
                        fill_u32_fast(s, v);
                    }
                };
                for ci in 0..clip_count {
                    let (cx0, cy0, cx1, cy1) = self.clip_at(ci);
                    let (x0, x1) = (rx0.max(cx0), rx1.min(cx1));
                    let (y0, y1) = (ry0.max(cy0), ry1.min(cy1));
                    if x0 >= x1 || y0 >= y1 {
                        continue;
                    }
                    self.mark(x0, y0, x1, y1);
                    let Some((px, stride, ox, oy, bgra)) = self.surface_u32_mut() else {
                        break;
                    };
                    let top_s = if bgra { swap_rb(top) } else { top };
                    let bot_s = if bgra { swap_rb(bottom) } else { bottom };
                    let flat_v = u32::from_ne_bytes([top_s.r, top_s.g, top_s.b, 255]);
                    let hole = cover.and_then(|(vx0, vy0, vx1, vy1)| {
                        if vx0 < x1 && vx1 > x0 && vy0 < y1 && vy1 > y0 {
                            Some((vx0.max(x0), vy0.max(y0), vx1.min(x1), vy1.min(y1)))
                        } else {
                            None
                        }
                    });
                    let mid_y0 = y0.max(ry0 + cr);
                    let mid_y1 = y1.min(ry1 - cr);
                    if mid_y0 < mid_y1 {
                        if flat {
                            match hole {
                                None => {
                                    let w = (x1 - x0) as usize;
                                    fill_u32_rect(px, stride, oy, ox + x0 as usize, mid_y0, mid_y1, w, flat_v);
                                }
                                Some((hx0, hy0, hx1, hy1)) => {
                                    let b0 = hy0.clamp(mid_y0, mid_y1);
                                    let b1 = hy1.clamp(mid_y0, mid_y1);
                                    if mid_y0 < b0 {
                                        fill_u32_rect(px, stride, oy, ox + x0 as usize, mid_y0, b0, (x1 - x0) as usize, flat_v);
                                    }
                                    if b0 < b1 {
                                        if x0 < hx0 {
                                            fill_u32_rect(px, stride, oy, ox + x0 as usize, b0, b1, (hx0 - x0) as usize, flat_v);
                                        }
                                        if hx1 < x1 {
                                            fill_u32_rect(px, stride, oy, ox + hx1 as usize, b0, b1, (x1 - hx1) as usize, flat_v);
                                        }
                                    }
                                    if b1 < mid_y1 {
                                        fill_u32_rect(px, stride, oy, ox + x0 as usize, b1, mid_y1, (x1 - x0) as usize, flat_v);
                                    }
                                }
                            }
                        } else {
                            for y in mid_y0..mid_y1 {
                                let c = top_s.mix(bot_s, ((y - ry0) as f32 * inv_span).clamp(0.0, 1.0));
                                let v = u32::from_ne_bytes([c.r, c.g, c.b, 255]);
                                let rb = (oy + y as isize) as usize * stride + ox;
                                match hole {
                                    Some((hx0, hy0, hx1, hy1)) if y >= hy0 && y < hy1 => {
                                        if x0 < hx0 {
                                            fill_span(px, rb, x0, hx0, v);
                                        }
                                        if hx1 < x1 {
                                            fill_span(px, rb, hx1, x1, v);
                                        }
                                    }
                                    _ => fill_span(px, rb, x0, x1, v),
                                }
                            }
                        }
                    }
                    let paint_band = |px: &mut [u32], by0: i32, by1: i32, is_bot: bool| {
                        for y in by0..by1 {
                            let my = if is_bot { (ry1 - 1 - y) as usize } else { (y - ry0) as usize };
                            let (aa_s, sol_s) = spans[my];
                            let (aa_i, sol_i) = (i32::from(aa_s), i32::from(sol_s));
                            let c = if flat { top_s } else { top_s.mix(bot_s, ((y - ry0) as f32 * inv_span).clamp(0.0, 1.0)) };
                            let v = if flat { flat_v } else { u32::from_ne_bytes([c.r, c.g, c.b, 255]) };
                            let (cr_r, cr_g, cr_b) = (u32::from(c.r), u32::from(c.g), u32::from(c.b));
                            let row_base = (oy + y as isize) as usize * stride + ox;
                            let row_hole = hole.and_then(|(hx0, hy0, hx1, hy1)| (y >= hy0 && y < hy1).then_some((hx0, hx1)));
                            // Solid center span (includes interior solid part of both corners).
                            let sx0 = (rx0 + sol_i).max(x0);
                            let sx1 = (rx1 - sol_i).min(x1);
                            if sx0 < sx1 {
                                match row_hole {
                                    Some((hx0, hx1)) => {
                                        if sx0 < hx0.min(sx1) {
                                            fill_span(px, row_base, sx0, hx0.min(sx1), v);
                                        }
                                        if hx1.max(sx0) < sx1 {
                                            fill_span(px, row_base, hx1.max(sx0), sx1, v);
                                        }
                                    }
                                    None => fill_span(px, row_base, sx0, sx1, v),
                                }
                            }
                            if aa_i < sol_i {
                                let mrow = &mask[my * cu..(my + 1) * cu];
                                // Left AA edge pixels.
                                let lx0 = (rx0 + aa_i).max(x0);
                                let lx1 = (rx0 + sol_i).min(x1);
                                for x in lx0..lx1 {
                                    if row_hole.is_some_and(|(hx0, hx1)| x >= hx0 && x < hx1) {
                                        continue;
                                    }
                                    let cov = u32::from(mrow[(x - rx0) as usize]);
                                    if cov == 255 {
                                        px[row_base + x as usize] = v;
                                    } else if cov > 0 {
                                        let inv = 255 - cov;
                                        let d = px[row_base + x as usize].to_ne_bytes();
                                        let r = div(cr_r * cov + u32::from(d[0]) * inv + 127) as u8;
                                        let g = div(cr_g * cov + u32::from(d[1]) * inv + 127) as u8;
                                        let b = div(cr_b * cov + u32::from(d[2]) * inv + 127) as u8;
                                        let a = div(255 * cov + u32::from(d[3]) * inv + 127) as u8;
                                        px[row_base + x as usize] = u32::from_ne_bytes([r, g, b, a]);
                                    }
                                }
                                // Right AA edge pixels (mirrored).
                                let rx_a0 = (rx1 - sol_i).max(x0);
                                let rx_a1 = (rx1 - aa_i).min(x1);
                                for x in rx_a0..rx_a1 {
                                    if row_hole.is_some_and(|(hx0, hx1)| x >= hx0 && x < hx1) {
                                        continue;
                                    }
                                    let cov = u32::from(mrow[(rx1 - 1 - x) as usize]);
                                    if cov == 255 {
                                        px[row_base + x as usize] = v;
                                    } else if cov > 0 {
                                        let inv = 255 - cov;
                                        let d = px[row_base + x as usize].to_ne_bytes();
                                        let r = div(cr_r * cov + u32::from(d[0]) * inv + 127) as u8;
                                        let g = div(cr_g * cov + u32::from(d[1]) * inv + 127) as u8;
                                        let b = div(cr_b * cov + u32::from(d[2]) * inv + 127) as u8;
                                        let a = div(255 * cov + u32::from(d[3]) * inv + 127) as u8;
                                        px[row_base + x as usize] = u32::from_ne_bytes([r, g, b, a]);
                                    }
                                }
                            }
                        }
                    };
                    let top_y1 = y1.min(ry0 + cr);
                    if y0 < top_y1 {
                        paint_band(px, y0, top_y1, false);
                    }
                    let bot_y0 = y0.max(ry1 - cr);
                    if bot_y0 < y1 {
                        paint_band(px, bot_y0, y1, true);
                    }
                }
                if self.surface_u32_mut().is_some() {
                    return;
                }
            }
            // General path (translucent or unaligned surface).
            if ry0 + cr < ry1 - cr {
                self.fill_px_grad((rx0, rx1), (ry0 + cr, ry1 - cr), (ry0, ry1), top, bottom);
            }
            if rx0 + cr < rx1 - cr {
                self.fill_px_grad((rx0 + cr, rx1 - cr), (ry0, ry0 + cr), (ry0, ry1), top, bottom);
                self.fill_px_grad((rx0 + cr, rx1 - cr), (ry1 - cr, ry1), (ry0, ry1), top, bottom);
            }
            let inv_span = 1.0 / (ry1 - ry0).max(1) as f32;
            let corners = [
                (rx0, ry0, false, false),
                (rx1 - cr, ry0, true, false),
                (rx0, ry1 - cr, false, true),
                (rx1 - cr, ry1 - cr, true, true),
            ];
            for ci in 0..clip_count {
                let (cx0, cy0, cx1, cy1) = self.clip_at(ci);
                for &(bx, by, flip_x, flip_y) in &corners {
                    let (x0, x1) = (bx.max(cx0), (bx + cr).min(cx1));
                    let (y0, y1) = (by.max(cy0), (by + cr).min(cy1));
                    if x0 >= x1 || y0 >= y1 {
                        continue;
                    }
                    self.mark(x0, y0, x1, y1);
                    let (data, stride, ox, oy, bgra) = self.surface_bytes_mut();
                    let top_s = if bgra { swap_rb(top) } else { top };
                    let bot_s = if bgra { swap_rb(bottom) } else { bottom };
                    let lx0 = (x0 - bx) as usize;
                    for y in y0..y1 {
                        let c = if flat { top_s } else { top_s.mix(bot_s, ((y - ry0) as f32 * inv_span).clamp(0.0, 1.0)) };
                        if c.a == 0 {
                            continue;
                        }
                        let ly = (y - by) as usize;
                        let my = if flip_y { cu - 1 - ly } else { ly };
                        let mrow = &mask[my * cu..(my + 1) * cu];
                        let row = &mut data[((oy + y as isize) as usize * stride + ox + x0 as usize) * 4..((oy + y as isize) as usize * stride + ox + x1 as usize) * 4];
                        let dst = row.as_chunks_mut::<4>().0;
                        if flip_x {
                            for (ix, d) in dst.iter_mut().enumerate() {
                                let cov = u32::from(mrow[cu - 1 - (lx0 + ix)]);
                                if cov == 0 {
                                    continue;
                                }
                                let al = if c.a == 255 { cov } else { div(cov * u32::from(c.a) + 127) };
                                if al == 255 {
                                    *d = [c.r, c.g, c.b, 255];
                                } else if al > 0 {
                                    let inv = 255 - al;
                                    d[0] = div(u32::from(c.r) * al + u32::from(d[0]) * inv + 127) as u8;
                                    d[1] = div(u32::from(c.g) * al + u32::from(d[1]) * inv + 127) as u8;
                                    d[2] = div(u32::from(c.b) * al + u32::from(d[2]) * inv + 127) as u8;
                                    d[3] = div(255 * al + u32::from(d[3]) * inv + 127) as u8;
                                }
                            }
                        } else {
                            for (d, &cov_u8) in dst.iter_mut().zip(&mrow[lx0..]) {
                                let cov = u32::from(cov_u8);
                                if cov == 0 {
                                    continue;
                                }
                                let al = if c.a == 255 { cov } else { div(cov * u32::from(c.a) + 127) };
                                if al == 255 {
                                    *d = [c.r, c.g, c.b, 255];
                                } else if al > 0 {
                                    let inv = 255 - al;
                                    d[0] = div(u32::from(c.r) * al + u32::from(d[0]) * inv + 127) as u8;
                                    d[1] = div(u32::from(c.g) * al + u32::from(d[1]) * inv + 127) as u8;
                                    d[2] = div(u32::from(c.b) * al + u32::from(d[2]) * inv + 127) as u8;
                                    d[3] = div(255 * al + u32::from(d[3]) * inv + 127) as u8;
                                }
                            }
                        }
                    }
                }
            }
            return;
        }
        // Solid interior bands for large radii (`cr > 64`).
        if ry0 + cr < ry1 - cr {
            self.fill_px_grad((rx0, rx1), (ry0 + cr, ry1 - cr), (ry0, ry1), top, bottom);
        }
        if rx0 + cr < rx1 - cr {
            self.fill_px_grad((rx0 + cr, rx1 - cr), (ry0, ry0 + cr), (ry0, ry1), top, bottom);
            self.fill_px_grad((rx0 + cr, rx1 - cr), (ry1 - cr, ry1), (ry0, ry1), top, bottom);
        }
        let inv_span = 1.0 / (ry1 - ry0).max(1) as f32;
        let corners = [
            (rx0, ry0, rx0 as f32 + rad_px, ry0 as f32 + rad_px),
            (rx1 - cr, ry0, rx1 as f32 - rad_px, ry0 as f32 + rad_px),
            (rx0, ry1 - cr, rx0 as f32 + rad_px, ry1 as f32 - rad_px),
            (rx1 - cr, ry1 - cr, rx1 as f32 - rad_px, ry1 as f32 - rad_px),
        ];
        let rad_outer = rad_px + 0.5;
        let rad_inner = (rad_px - 0.5).max(0.0);
        let r_out2 = rad_outer * rad_outer;
        let r_in2 = rad_inner * rad_inner;
        for ci in 0..clip_count {
            let (cx0, cy0, cx1, cy1) = self.clip_at(ci);
            for &(bx, by, center_x, center_y) in &corners {
                let (x0, x1) = (bx.max(cx0), (bx + cr).min(cx1));
                let (y0, y1) = (by.max(cy0), (by + cr).min(cy1));
                if x0 >= x1 || y0 >= y1 {
                    continue;
                }
                self.mark(x0, y0, x1, y1);
                let (data, stride, ox, oy, bgra) = self.surface_bytes_mut();
                let top_s = if bgra { swap_rb(top) } else { top };
                let bot_s = if bgra { swap_rb(bottom) } else { bottom };
                for y in y0..y1 {
                    let c = if flat { top_s } else { top_s.mix(bot_s, ((y - ry0) as f32 * inv_span).clamp(0.0, 1.0)) };
                    if c.a == 0 {
                        continue;
                    }
                    let dy = (y as f32 + 0.5) - center_y;
                    let dy2 = dy * dy;
                    let row = &mut data[((oy + y as isize) as usize * stride + ox + x0 as usize) * 4..((oy + y as isize) as usize * stride + ox + x1 as usize) * 4];
                    for (ix, d) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                        let dx = ((x0 + ix as i32) as f32 + 0.5) - center_x;
                        let dist2 = dx * dx + dy2;
                        if dist2 >= r_out2 {
                            continue;
                        }
                        let cov = if dist2 <= r_in2 {
                            255u32
                        } else {
                            ((rad_outer - dist2.sqrt()).clamp(0.0, 1.0) * 255.0 + 0.5) as u32
                        };
                        let al = if c.a == 255 { cov } else { div(cov * u32::from(c.a) + 127) };
                        if al == 255 {
                            d[0] = c.r;
                            d[1] = c.g;
                            d[2] = c.b;
                            d[3] = 255;
                        } else if al > 0 {
                            let inv = 255 - al;
                            d[0] = div(u32::from(c.r) * al + u32::from(d[0]) * inv + 127) as u8;
                            d[1] = div(u32::from(c.g) * al + u32::from(d[1]) * inv + 127) as u8;
                            d[2] = div(u32::from(c.b) * al + u32::from(d[2]) * inv + 127) as u8;
                            d[3] = div(255 * al + u32::from(d[3]) * inv + 127) as u8;
                        }
                    }
                }
            }
        }
    }

    /// Draws anti-aliased 1-device-pixel-wide vertical spans `[yt, yb]` (in device pixels) at device column `x0 + i`.
    /// Replaces huge waveform polygons with direct per-column rasterization (zero PathBuilder / tiny-skia overhead).
    pub fn fill_vspans(&mut self, x0: i32, spans: &[(f32, f32)], c: Color) {
        if spans.is_empty() || c.a == 0 {
            return;
        }
        self.fill_vspans_inner(x0, spans, None, c);
    }

    /// Per-column coloured counterpart to [`Canvas::fill_vspans`].
    pub fn fill_vspans_colored(&mut self, x0: i32, spans: &[(f32, f32)], cols: &[Color]) {
        if spans.is_empty() || cols.len() < spans.len() {
            return;
        }
        self.fill_vspans_inner(x0, spans, Some(cols), Color::rgb(0).with_alpha(0));
    }

    fn fill_vspans_inner(&mut self, sx0: i32, spans: &[(f32, f32)], cols: Option<&[Color]>, flat_c: Color) {
        let div = |x: u32| (x * 0x8081) >> 23;
        let blend_px = |d: &mut [u8], c: Color, cov: u32| {
            let al = if c.a == 255 { cov } else { div(cov * u32::from(c.a) + 127) };
            if al == 255 {
                d[0] = c.r;
                d[1] = c.g;
                d[2] = c.b;
                d[3] = 255;
            } else if al > 0 {
                let inv = 255 - al;
                d[0] = div(u32::from(c.r) * al + u32::from(d[0]) * inv + 127) as u8;
                d[1] = div(u32::from(c.g) * al + u32::from(d[1]) * inv + 127) as u8;
                d[2] = div(u32::from(c.b) * al + u32::from(d[2]) * inv + 127) as u8;
                d[3] = div(255 * al + u32::from(d[3]) * inv + 127) as u8;
            }
        };
        for ci in 0..self.clip_count() {
            let (cx0, cy0, cx1, cy1) = self.clip_at(ci);
            let x_start = sx0.max(cx0);
            let x_end = (sx0 + spans.len() as i32).min(cx1);
            if x_start >= x_end || cy0 >= cy1 {
                continue;
            }
            let mut min_y = cy1;
            let mut max_y = cy0;
            let (data, stride_px, ox, oy, bgra) = self.surface_bytes_mut();
            let stride = stride_px * 4;
            for x in x_start..x_end {
                let idx = (x - sx0) as usize;
                let (yt, yb) = spans[idx];
                if !(yb > yt) {
                    continue;
                }
                let mut c = match cols {
                    Some(cs) => cs[idx],
                    None => flat_c,
                };
                if c.a == 0 {
                    continue;
                }
                if bgra {
                    c = swap_rb(c);
                }
                let y0 = (yt.floor() as i32).max(cy0);
                let y1 = (yb.ceil() as i32).min(cy1);
                if y0 >= y1 {
                    continue;
                }
                min_y = min_y.min(y0);
                max_y = max_y.max(y1);
                let xu = ox + x as usize;
                if y0 + 1 == y1 {
                    let cov = (((yb.min((y0 + 1) as f32) - yt.max(y0 as f32)).clamp(0.0, 1.0)) * 255.0 + 0.5) as u32;
                    let off = ((oy + y0 as isize) as usize * stride_px + xu) * 4;
                    blend_px(&mut data[off..off + 4], c, cov);
                    continue;
                }
                // Top partial pixel.
                let mut mid_y0 = y0;
                let top_cov = (((y0 + 1) as f32 - yt).clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
                if top_cov < 255 {
                    let off = ((oy + y0 as isize) as usize * stride_px + xu) * 4;
                    blend_px(&mut data[off..off + 4], c, top_cov);
                    mid_y0 = y0 + 1;
                }
                // Bottom partial pixel.
                let mut mid_y1 = y1;
                let bot_cov = ((yb - (y1 - 1) as f32).clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
                if bot_cov < 255 && y1 - 1 >= mid_y0 {
                    let off = ((oy + (y1 - 1) as isize) as usize * stride_px + xu) * 4;
                    blend_px(&mut data[off..off + 4], c, bot_cov);
                    mid_y1 = y1 - 1;
                }
                // Solid middle span.
                if mid_y0 < mid_y1 {
                    if c.a == 255 {
                        let px_bytes = [c.r, c.g, c.b, 255];
                        let mut off = ((oy + mid_y0 as isize) as usize * stride_px + xu) * 4;
                        for _ in mid_y0..mid_y1 {
                            data[off..off + 4].copy_from_slice(&px_bytes);
                            off += stride;
                        }
                    } else {
                        let mut off = ((oy + mid_y0 as isize) as usize * stride_px + xu) * 4;
                        for _ in mid_y0..mid_y1 {
                            blend_px(&mut data[off..off + 4], c, 255);
                            off += stride;
                        }
                    }
                }
            }
            if min_y < max_y {
                self.mark(x_start, min_y, x_end, max_y);
            }
        }
    }

    pub fn stroke_rrect(&mut self, r: Rect, radius: f32, width: f32, c: Color) {
        if c.a == 0 || r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        if radius <= 2.5 && c.a == 255 && (r.w > 40.0 || r.h > 40.0) {
            // Square-cornered outline from four native rects.
            self.fill_rect(Rect::new(r.x, r.y, r.w, width), c);
            self.fill_rect(Rect::new(r.x, r.bottom() - width, r.w, width), c);
            self.fill_rect(Rect::new(r.x, r.y + width, width, r.h - 2.0 * width), c);
            self.fill_rect(Rect::new(r.right() - width, r.y + width, width, r.h - 2.0 * width), c);
            return;
        }
        if !self.visible(r.outset(width + 1.0)) {
            return;
        }
        let r = r.inset(width / 2.0);
        if r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        let k = self.scale;
        let est_w = i64::from(fast_ceil_i32((r.w + width * 2.0) * k) + 4);
        let est_h = i64::from(fast_ceil_i32((r.h + width * 2.0) * k) + 4);
        let cacheable = est_w > 0 && est_h > 0 && est_w * est_h <= BIG_SHAPE;
        let ix = fast_floor_i32(r.x * k);
        let iy = fast_floor_i32(r.y * k);
        let key = cacheable.then(|| {
            let qx = fast_round_i32((r.x * k - ix as f32) * 64.0);
            let qy = fast_round_i32((r.y * k - iy as f32) * 64.0);
            let mut h = Fx::default();
            h.write_u8(14);
            h.f32(k);
            h.write_i32(qx);
            h.write_i32(qy);
            h.f32(r.w);
            h.f32(r.h);
            h.f32(radius);
            h.f32(width);
            h.finish()
        });
        if let Some(cov) = key.and_then(|key| self.shapes.get(key).cloned()) {
            self.blend(&Placed { x0: ix + cov.dx, y0: iy + cov.dy, cov }, c, None);
            return;
        }
        if let Some(path) = rrect_path(r, radius) {
            let s = Stroke { width, ..Stroke::default() };
            if let Some(placed) = self.coverage(&path, Some(&s)) {
                if let Some(key) = key
                    && i64::from(placed.cov.w) * i64::from(placed.cov.h) <= BIG_SHAPE
                {
                    let cached = Rc::new(Coverage {
                        w: placed.cov.w,
                        h: placed.cov.h,
                        dx: placed.x0 - ix,
                        dy: placed.y0 - iy,
                        a: placed.cov.a.clone(),
                    });
                    self.shapes.insert(key, cached, placed.cov.a.len() + 64);
                }
                self.blend(&placed, c, None);
            }
        }
    }

    pub fn line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, c: Color) {
        if x0 == x1 {
            let (a, b) = if y0 <= y1 { (y0, y1) } else { (y1, y0) };
            self.fill_rect(Rect::new(x0 - width * 0.5, a, width, b - a), c);
            return;
        }
        if y0 == y1 {
            let (a, b) = if x0 <= x1 { (x0, x1) } else { (x1, x0) };
            self.fill_rect(Rect::new(a, y0 - width * 0.5, b - a, width), c);
            return;
        }
        let pad = width + 1.0;
        let min_x = x0.min(x1);
        let min_y = y0.min(y1);
        let max_x = x0.max(x1);
        let max_y = y0.max(y1);
        if !self.visible(Rect::new(min_x - pad, min_y - pad, max_x - min_x + 2.0 * pad, max_y - min_y + 2.0 * pad)) {
            return;
        }
        let k = self.scale;
        let ix = fast_floor_i32(x0 * k);
        let iy = fast_floor_i32(y0 * k);
        let qx = fast_round_i32((x0 * k - ix as f32) * 64.0);
        let qy = fast_round_i32((y0 * k - iy as f32) * 64.0);
        let dx_q = fast_round_i32((x1 - x0) * k * 64.0);
        let dy_q = fast_round_i32((y1 - y0) * k * 64.0);
        let mut h = Fx::default();
        h.write_u8(13);
        h.f32(k);
        h.write_i32(qx);
        h.write_i32(qy);
        h.write_i32(dx_q);
        h.write_i32(dy_q);
        h.f32(width);
        let key = h.finish();
        if let Some(cov) = self.shapes.get(key).cloned() {
            self.blend(&Placed { x0: ix + cov.dx, y0: iy + cov.dy, cov }, c, None);
            return;
        }
        let mut pb = PathBuilder::new();
        pb.move_to(x0, y0);
        pb.line_to(x1, y1);
        if let Some(path) = pb.finish() {
            let s = Stroke { width, ..Stroke::default() };
            if let Some(placed) = self.coverage(&path, Some(&s)) {
                if i64::from(placed.cov.w) * i64::from(placed.cov.h) <= BIG_SHAPE {
                    let cached = Rc::new(Coverage {
                        w: placed.cov.w,
                        h: placed.cov.h,
                        dx: placed.x0 - ix,
                        dy: placed.y0 - iy,
                        a: placed.cov.a.clone(),
                    });
                    self.shapes.insert(key, cached.clone(), cached.a.len() + 64);
                }
                self.blend(&placed, c, None);
            }
        }
    }

    /// Polyline (open) or polygon outline.
    pub fn polyline(&mut self, pts: &[(f32, f32)], width: f32, c: Color) {
        if pts.len() < 2 || c.a == 0 {
            return;
        }
        if pts.len() <= 8 {
            let (mut min_x, mut min_y, mut max_x, mut max_y) = (pts[0].0, pts[0].1, pts[0].0, pts[0].1);
            for &(x, y) in &pts[1..] {
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
            let pad = width + 1.0;
            if !self.visible(Rect::new(min_x - pad, min_y - pad, max_x - min_x + 2.0 * pad, max_y - min_y + 2.0 * pad)) {
                return;
            }
            let k = self.scale;
            let est_w = i64::from(fast_ceil_i32((max_x - min_x + pad * 2.0) * k) + 4);
            let est_h = i64::from(fast_ceil_i32((max_y - min_y + pad * 2.0) * k) + 4);
            if est_w > 0 && est_h > 0 && est_w * est_h <= BIG_SHAPE {
                let ix = fast_floor_i32(min_x * k);
                let iy = fast_floor_i32(min_y * k);
                let mut h = Fx::default();
                h.write_u8(15);
                h.f32(k);
                h.f32(width);
                h.write_usize(pts.len());
                for &(x, y) in pts {
                    h.write_i32(fast_round_i32((x * k - ix as f32) * 64.0));
                    h.write_i32(fast_round_i32((y * k - iy as f32) * 64.0));
                }
                let key = h.finish();
                if let Some(cov) = self.shapes.get(key).cloned() {
                    self.blend(&Placed { x0: ix + cov.dx, y0: iy + cov.dy, cov }, c, None);
                    return;
                }
                if let Some(path) = poly_path(pts, false) {
                    let s = Stroke { width, ..Stroke::default() };
                    if let Some(placed) = self.coverage(&path, Some(&s)) {
                        if i64::from(placed.cov.w) * i64::from(placed.cov.h) <= BIG_SHAPE {
                            let cached = Rc::new(Coverage {
                                w: placed.cov.w,
                                h: placed.cov.h,
                                dx: placed.x0 - ix,
                                dy: placed.y0 - iy,
                                a: placed.cov.a.clone(),
                            });
                            self.shapes.insert(key, cached, placed.cov.a.len() + 64);
                        }
                        self.blend(&placed, c, None);
                    }
                }
                return;
            }
        }
        if let Some(path) = poly_path(pts, false) {
            self.stroke(&path, width, c);
        }
    }

    pub fn fill_polygon(&mut self, pts: &[(f32, f32)], c: Color) {
        if pts.len() < 3 || c.a == 0 {
            return;
        }
        if pts.len() <= 8 {
            let (mut min_x, mut min_y, mut max_x, mut max_y) = (pts[0].0, pts[0].1, pts[0].0, pts[0].1);
            for &(x, y) in &pts[1..] {
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
            if !self.visible(Rect::new(min_x - 1.0, min_y - 1.0, max_x - min_x + 2.0, max_y - min_y + 2.0)) {
                return;
            }
            let k = self.scale;
            let est_w = i64::from(fast_ceil_i32((max_x - min_x) * k) + 4);
            let est_h = i64::from(fast_ceil_i32((max_y - min_y) * k) + 4);
            if est_w > 0 && est_h > 0 && est_w * est_h <= BIG_SHAPE {
                let ix = fast_floor_i32(min_x * k);
                let iy = fast_floor_i32(min_y * k);
                let mut h = Fx::default();
                h.write_u8(16);
                h.f32(k);
                h.write_usize(pts.len());
                for &(x, y) in pts {
                    h.write_i32(fast_round_i32((x * k - ix as f32) * 64.0));
                    h.write_i32(fast_round_i32((y * k - iy as f32) * 64.0));
                }
                let key = h.finish();
                if let Some(cov) = self.shapes.get(key).cloned() {
                    self.blend(&Placed { x0: ix + cov.dx, y0: iy + cov.dy, cov }, c, None);
                    return;
                }
                if let Some(path) = poly_path(pts, true)
                    && let Some(placed) = self.coverage(&path, None)
                {
                    if i64::from(placed.cov.w) * i64::from(placed.cov.h) <= BIG_SHAPE {
                        let cached = Rc::new(Coverage {
                            w: placed.cov.w,
                            h: placed.cov.h,
                            dx: placed.x0 - ix,
                            dy: placed.y0 - iy,
                            a: placed.cov.a.clone(),
                        });
                        self.shapes.insert(key, cached, placed.cov.a.len() + 64);
                    }
                    self.blend(&placed, c, None);
                }
                return;
            }
        }
        if let Some(path) = poly_path(pts, true) {
            self.fill(&path, c);
        }
    }

    /// `fill_polygon` coloured column by column (colourful waveforms): each device-pixel column takes `color(x)`, `x`
    /// the logical x of the column's centre.
    pub fn fill_polygon_columns(&mut self, pts: &[(f32, f32)], color: &mut dyn FnMut(f32) -> Color) {
        if let Some(path) = poly_path(pts, true) {
            self.columns(&path, None, color);
        }
    }

    /// `polyline` coloured column by column, as `fill_polygon_columns`.
    pub fn polyline_columns(&mut self, pts: &[(f32, f32)], width: f32, color: &mut dyn FnMut(f32) -> Color) {
        if let Some(path) = poly_path(pts, false) {
            let s = Stroke { width, ..Stroke::default() };
            self.columns(&path, Some(&s), color);
        }
    }

    pub fn fill_circle(&mut self, cx: f32, cy: f32, r: f32, c: Color) {
        if r <= 0.0 || !self.visible(Rect::new(cx - r - 1.0, cy - r - 1.0, 2.0 * (r + 1.0), 2.0 * (r + 1.0))) {
            return;
        }
        let k = self.scale;
        let ix = fast_floor_i32(cx * k);
        let iy = fast_floor_i32(cy * k);
        let qx = fast_round_i32((cx * k - ix as f32) * 64.0);
        let qy = fast_round_i32((cy * k - iy as f32) * 64.0);
        let mut h = Fx::default();
        h.write_u8(10);
        h.f32(k);
        h.write_i32(qx);
        h.write_i32(qy);
        h.f32(r);
        let key = h.finish();
        if let Some(cov) = self.shapes.get(key).cloned() {
            self.blend(&Placed { x0: ix + cov.dx, y0: iy + cov.dy, cov }, c, None);
            return;
        }
        if let Some(path) = PathBuilder::from_circle(cx, cy, r) {
            if let Some(placed) = self.coverage(&path, None) {
                if i64::from(placed.cov.w) * i64::from(placed.cov.h) <= BIG_SHAPE {
                    let cached = Rc::new(Coverage {
                        w: placed.cov.w,
                        h: placed.cov.h,
                        dx: placed.x0 - ix,
                        dy: placed.y0 - iy,
                        a: placed.cov.a.clone(),
                    });
                    self.shapes.insert(key, cached, placed.cov.a.len() + 64);
                }
                self.blend(&placed, c, None);
            }
        }
    }

    pub fn stroke_circle(&mut self, cx: f32, cy: f32, r: f32, width: f32, c: Color) {
        let pad = r + width + 1.0;
        if r <= 0.0 || !self.visible(Rect::new(cx - pad, cy - pad, 2.0 * pad, 2.0 * pad)) {
            return;
        }
        let k = self.scale;
        let ix = fast_floor_i32(cx * k);
        let iy = fast_floor_i32(cy * k);
        let qx = fast_round_i32((cx * k - ix as f32) * 64.0);
        let qy = fast_round_i32((cy * k - iy as f32) * 64.0);
        let mut h = Fx::default();
        h.write_u8(11);
        h.f32(k);
        h.write_i32(qx);
        h.write_i32(qy);
        h.f32(r);
        h.f32(width);
        let key = h.finish();
        if let Some(cov) = self.shapes.get(key).cloned() {
            self.blend(&Placed { x0: ix + cov.dx, y0: iy + cov.dy, cov }, c, None);
            return;
        }
        if let Some(path) = PathBuilder::from_circle(cx, cy, r) {
            let s = Stroke { width, ..Stroke::default() };
            if let Some(placed) = self.coverage(&path, Some(&s)) {
                if i64::from(placed.cov.w) * i64::from(placed.cov.h) <= BIG_SHAPE {
                    let cached = Rc::new(Coverage {
                        w: placed.cov.w,
                        h: placed.cov.h,
                        dx: placed.x0 - ix,
                        dy: placed.y0 - iy,
                        a: placed.cov.a.clone(),
                    });
                    self.shapes.insert(key, cached, placed.cov.a.len() + 64);
                }
                self.blend(&placed, c, None);
            }
        }
    }

    /// Arc from `start` sweeping `sweep` radians (0 = 3 o'clock, positive = clockwise on screen).
    pub fn arc(&mut self, cx: f32, cy: f32, r: f32, start: f32, sweep: f32, width: f32, c: Color) {
        let pad = r + width + 1.0;
        if !self.visible(Rect::new(cx - pad, cy - pad, 2.0 * pad, 2.0 * pad)) {
            return;
        }
        let k = self.scale;
        let ix = (cx * k).floor() as i32;
        let iy = (cy * k).floor() as i32;
        let qx = fast_round_i32((cx * k - ix as f32) * 64.0);
        let qy = fast_round_i32((cy * k - iy as f32) * 64.0);
        let mut h = Fx::default();
        h.write_u8(12);
        h.f32(k);
        h.write_i32(qx);
        h.write_i32(qy);
        h.f32(r);
        h.f32(start);
        h.f32(sweep);
        h.f32(width);
        let key = h.finish();
        if let Some(cov) = self.shapes.get(key).cloned() {
            self.blend(&Placed { x0: ix + cov.dx, y0: iy + cov.dy, cov }, c, None);
            return;
        }
        let steps = ((sweep.abs() * r / 2.0).ceil() as usize).clamp(4, 128);
        let mut pts = [(0.0f32, 0.0f32); 129];
        let inv_steps = 1.0 / steps as f32;
        for (i, pt) in pts[..=steps].iter_mut().enumerate() {
            let a = start + sweep * (i as f32 * inv_steps);
            let (sn, cs) = a.sin_cos();
            *pt = (cx + r * cs, cy + r * sn);
        }
        if let Some(path) = poly_path(&pts[..=steps], false) {
            if self.outside(path.bounds(), width + 1.0) {
                return;
            }
            let s = Stroke { width, line_cap: LineCap::Round, ..Stroke::default() };
            if let Some(placed) = self.coverage(&path, Some(&s)) {
                if i64::from(placed.cov.w) * i64::from(placed.cov.h) <= BIG_SHAPE {
                    let cached = Rc::new(Coverage {
                        w: placed.cov.w,
                        h: placed.cov.h,
                        dx: placed.x0 - ix,
                        dy: placed.y0 - iy,
                        a: placed.cov.a.clone(),
                    });
                    self.shapes.insert(key, cached, placed.cov.a.len() + 64);
                }
                self.blend(&placed, c, None);
            }
        }
    }

    pub fn fill(&mut self, path: &tiny_skia::Path, c: Color) {
        if self.outside(path.bounds(), 1.0) {
            return;
        }
        if let Some(cov) = self.coverage(path, None) {
            self.blend(&cov, c, None);
        }
    }

    pub fn stroke(&mut self, path: &tiny_skia::Path, width: f32, c: Color) {
        if self.outside(path.bounds(), width + 1.0) {
            return;
        }
        let s = Stroke { width, ..Stroke::default() };
        if let Some(cov) = self.coverage(path, Some(&s)) {
            self.blend(&cov, c, None);
        }
    }

    /// Width of `s` in logical pixels.
    pub fn text_width(&mut self, f: Font, s: &str) -> f32 {
        self.text.extent(f, self.scale, s).0 as f32 / self.scale
    }

    /// Cell height (ascent + descent) of `f` in logical pixels.
    pub fn line_height(&mut self, f: Font) -> f32 {
        self.text.metrics(f, self.scale).0 as f32 / self.scale
    }

    /// Ascent (cell top to baseline) of `f` in logical pixels.
    pub fn ascent(&mut self, f: Font) -> f32 {
        self.text.metrics(f, self.scale).1 as f32 / self.scale
    }

    fn text_inner(
        &mut self,
        f: Font,
        x: f32,
        y: f32,
        extra_clip: Option<(i32, i32, i32, i32)>,
        known_wh: Option<(i32, i32)>,
        need_width: bool,
        c: Color,
        s: &str,
    ) -> f32 {
        if s.is_empty() {
            return 0.0;
        }
        let k = self.scale;
        let (xi, yi) = (fast_round_i32(x * k), fast_round_i32(y * k));
        let (pw, ph) = self.pixel_size();
        let clip_count = self.clip_count();
        let mut wh = known_wh;
        let mut h_only: Option<i32> = None;
        for i in 0..clip_count {
            let mut clip = self.clip_at(i);
            if let Some(ec) = extra_clip {
                clip = (clip.0.max(ec.0), clip.1.max(ec.1), clip.2.min(ec.2), clip.3.min(ec.3));
            }
            if clip.0 >= clip.2 || clip.1 >= clip.3 || xi > clip.2 || yi > clip.3 {
                continue;
            }
            let h = match (wh, h_only) {
                (Some((_, h)), _) => h,
                (None, Some(h)) => h,
                (None, None) => {
                    let h = self.text.metrics(f, k).0;
                    h_only = Some(h);
                    h
                }
            };
            if yi + h + 4 < clip.1 {
                continue;
            }
            let w = match wh {
                Some((w, _)) => w,
                None if xi < clip.0 || need_width => {
                    let ex = self.text.extent(f, k, s);
                    wh = Some(ex);
                    ex.0
                }
                None => clip.2 - xi,
            };
            if xi + w + 8 < clip.0 {
                continue;
            }
            // Glyphs overhang their cell (italics, descenders, ClearType fringes): mark generously.
            self.mark((xi - h).max(clip.0), (yi - h).max(clip.1), (xi + w + h).min(clip.2), (yi + 2 * h).min(clip.3));
            if c.a == 0 {
                continue;
            }
            let mut surf = if let Some(t) = &self.target {
                // SAFETY: `t` borrows the external buffer exclusively for `paint_into_xrgb`.
                let data = unsafe { std::slice::from_raw_parts_mut(t.ptr.cast::<u8>(), t.len * 4) };
                text::Surface { data, w: pw as i32, h: ph as i32, stride: t.stride, off_x: t.off.0, off_y: t.off.1, bgra: t.bgra }
            } else {
                text::Surface { data: self.pixmap.data_mut(), w: pw as i32, h: ph as i32, stride: pw as usize, off_x: 0, off_y: 0, bgra: false }
            };
            self.text.draw(&mut surf, clip, f, k, xi, yi, c, s, false);
        }
        if !need_width {
            return 0.0;
        }
        let w = match wh {
            Some((w, _)) => w,
            None => self.text.extent(f, k, s).0,
        };
        w as f32 / k
    }

    /// Draw `s` with its text cell's top-left at (x, y). Returns the advance width.
    pub fn text(&mut self, f: Font, x: f32, y: f32, c: Color, s: &str) -> f32 {
        self.text_inner(f, x, y, None, None, true, c, s)
    }

    /// Text centered in `r` (both axes, by the cell box).
    pub fn text_center(&mut self, f: Font, r: Rect, c: Color, s: &str) {
        if s.is_empty() {
            return;
        }
        let k = self.scale;
        let (wi, hi) = self.text.extent(f, k, s);
        let (w, h) = (wi as f32 / k, hi as f32 / k);
        self.text_inner(f, fast_round_i32(r.cx() - w * 0.5) as f32, fast_round_i32(r.cy() - h * 0.5) as f32, None, Some((wi, hi)), false, c, s);
    }

    /// Distance from a text cell's top to the middle of its capitals, in logical pixels: the label's visual centre.
    /// Cuprum's win ascent puts the baseline at 0.91 em and its capitals are 0.70 em tall (the other faces are scaled to
    /// match), so the middle is the ascent less half the cap height, which is also the middle of the cell.
    pub fn cap_mid(&mut self, f: Font) -> f32 {
        self.ascent(f) - 0.35 * f32::from(f.size)
    }

    /// `text` with the middle of its capitals on `cy`: a label sits level with the icon or control it is beside when
    /// `cy` is that thing's centre. `text` takes the cell's top, so a hand-picked top (a spec's y) leaves the label a
    /// pixel or two off the icon's middle; centring the cell (as `text_center` does) or using this does not.
    pub fn text_mid(&mut self, f: Font, x: f32, cy: f32, c: Color, s: &str) -> f32 {
        let y = cy - self.cap_mid(f);
        self.text_inner(f, x, y, None, None, true, c, s)
    }

    /// `f`, horizontally condensed step by step (then shrunk) until `s` fits in `max_w`.
    pub fn fit_font(&mut self, f: Font, s: &str, max_w: f32) -> Font {
        if self.text_width(f, s) <= max_w {
            return f;
        }
        let mut g = f;
        let natural = (self.text_width(f, s) / s.chars().count().max(1) as f32).round() as u16;
        let mut w = natural.max(2);
        while w > 2 {
            w -= 1;
            g = Font { width: w, natural: false, ..f };
            if self.text_width(g, s) <= max_w {
                return g;
            }
        }
        g
    }

    /// Text clipped to `max_w` (FL cuts long labels at the box edge).
    pub fn text_clip(&mut self, f: Font, x: f32, y: f32, max_w: f32, c: Color, s: &str) {
        if s.is_empty() || c.a == 0 {
            return;
        }
        let k = self.scale;
        let hi = self.text.metrics(f, k).0;
        let h = hi as f32 / k;
        let r = Rect::new(x - 2.0, y - 4.0, max_w + 2.0, h + 8.0);
        let extra = (
            fast_round_i32(r.x * k),
            fast_round_i32(r.y * k),
            fast_round_i32(r.right() * k),
            fast_round_i32(r.bottom() * k),
        );
        self.text_inner(f, x, y, Some(extra), None, false, c, s);
    }

    /// Text right-aligned to `right`.
    pub fn text_right(&mut self, f: Font, right: f32, y: f32, c: Color, s: &str) {
        if s.is_empty() {
            return;
        }
        let k = self.scale;
        let (wi, hi) = self.text.extent(f, k, s);
        let w = wi as f32 / k;
        self.text_inner(f, right - w, y, None, Some((wi, hi)), false, c, s);
    }

    /// Text rotated 90° counter-clockwise (reads bottom to top), starting at (x, y_bottom),
    /// with the glyph tops facing left at `x`. Returns the advance (upward extent).
    pub fn text_vertical(&mut self, f: Font, x: f32, y_bottom: f32, c: Color, s: &str) -> f32 {
        let k = self.scale;
        let (xi, yi) = (fast_round_i32(x * k), fast_round_i32(y_bottom * k));
        let (w, h) = self.text.extent(f, k, s);
        let (pw, ph) = self.pixel_size();
        for i in 0..self.clip_count() {
            let clip = self.clip_at(i);
            if clip.0 >= clip.2 || clip.1 >= clip.3 || xi > clip.2 || xi + h + 4 < clip.0 || yi + 4 < clip.1 || yi - w - 4 > clip.3 {
                continue;
            }
            self.mark((xi - h).max(clip.0), (yi - w - h).max(clip.1), (xi + 2 * h).min(clip.2), (yi + h).min(clip.3));
            let mut surf = if let Some(t) = &self.target {
                // SAFETY: `t` borrows the external buffer exclusively for `paint_into_xrgb`.
                let data = unsafe { std::slice::from_raw_parts_mut(t.ptr.cast::<u8>(), t.len * 4) };
                text::Surface { data, w: pw as i32, h: ph as i32, stride: t.stride, off_x: t.off.0, off_y: t.off.1, bgra: t.bgra }
            } else {
                text::Surface { data: self.pixmap.data_mut(), w: pw as i32, h: ph as i32, stride: pw as usize, off_x: 0, off_y: 0, bgra: false }
            };
            self.text.draw(&mut surf, clip, f, k, xi, yi, c, s, true);
        }
        w as f32 / k
    }

    /// Draw a Tabler icon (24-unit grid) centred in `r`, scaled to the shorter side, in color `c`.
    pub fn icon(&mut self, icon: &tabler::TablerIcon, r: Rect, c: Color) {
        let k = r.w.min(r.h) / 24.0;
        let stroke = if icon.filled { None } else { Some((2.0 * k).max(1.1)) };
        self.tabler(icon, r, c, stroke);
    }

    /// An outline Tabler icon like `icon`, stroked `width` logical px wide whatever its size (small, bold glyphs).
    pub fn icon_stroke(&mut self, icon: &tabler::TablerIcon, r: Rect, c: Color, width: f32) {
        self.tabler(icon, r, c, (!icon.filled).then_some(width));
    }

    /// A Tabler icon fitted into `r`; its coverage is cached by icon, size, subpixel phase, stroke and scale
    /// (independent of integer `(x, y)` so repeated icons across strips and scrolling reuse one rasterization).
    fn tabler(&mut self, icon: &tabler::TablerIcon, r: Rect, c: Color, stroke: Option<f32>) {
        // The icon lies in the square of the shorter side centred in `r`, plus half the stroke.
        if !self.visible(r.outset(stroke.unwrap_or(0.0) + 2.0)) {
            return;
        }
        let sc = self.scale;
        let k = r.w.min(r.h) / 24.0;
        let (ox, oy) = (r.cx() - 12.0 * k, r.cy() - 12.0 * k);
        let dx = fast_floor_i32(ox * sc);
        let dy = fast_floor_i32(oy * sc);
        let fx_px = ox * sc - dx as f32;
        let fy_px = oy * sc - dy as f32;
        // Quantize subpixel phase to 1/4 device pixel so scrolling and repeated rows hit the cache.
        let qx = fast_round_i32(fx_px * 4.0).clamp(0, 3);
        let qy = fast_round_i32(fy_px * 4.0).clamp(0, 3);
        let mut h = Fx::default();
        h.write_u8(5);
        h.write_usize(icon.d.as_ptr() as usize);
        h.write_usize(icon.d.len());
        h.write_u32(((qx as u32) << 4) | (qy as u32));
        for v in [k, sc, stroke.unwrap_or(-1.0)] {
            h.f32(v);
        }
        let key = h.finish();
        if let Some(cov) = self.glyphs.get(key).cloned() {
            self.blend_glyph_at(&cov, dx, dy, c);
            return;
        }
        let mut g = Glyph::new();
        g.round_caps = true;
        g.commands(icon.d, (qx as f32 * 0.25) / sc, (qy as f32 * 0.25) / sc, k, stroke);
        if let Some(cov) = self.glyph_coverage(&g) {
            self.glyphs.insert(key, cov.clone(), cov.cov.len() * 4 + 64);
            self.blend_glyph_at(&cov, dx, dy, c);
        }
    }

    /// Draw a subpixel glyph cached by `(id, scale, quarter-pixel phase)` at logical anchor `(x, y)`.
    /// On cache hit, skips invoking `build` entirely — avoiding path construction, stroking, and heap allocations.
    pub fn cached_glyph(
        &mut self,
        id: u64,
        x: f32,
        y: f32,
        bounds: Rect,
        c: Color,
        build: impl FnOnce(&mut Glyph, f32, f32),
    ) {
        if c.a == 0 || !self.visible(bounds.outset(2.0)) {
            return;
        }
        let sc = self.scale;
        let qix = fast_round_i32(x * sc * 4.0);
        let qiy = fast_round_i32(y * sc * 4.0);
        let (dx, qx) = (qix.div_euclid(4), qix.rem_euclid(4));
        let (dy, qy) = (qiy.div_euclid(4), qiy.rem_euclid(4));
        let mut h = Fx::default();
        h.write_u8(5);
        h.write_u64(id);
        h.write_u32(((qx as u32) << 4) | (qy as u32));
        h.f32(sc);
        let key = h.finish();
        if let Some(cov) = self.glyphs.get(key).cloned() {
            self.blend_glyph_at(&cov, dx, dy, c);
            return;
        }
        let mut g = Glyph::new();
        build(&mut g, (qx as f32 * 0.25) / sc, (qy as f32 * 0.25) / sc);
        if let Some(cov) = self.glyph_coverage(&g) {
            self.glyphs.insert(key, cov.clone(), cov.cov.len() * 4 + 64);
            self.blend_glyph_at(&cov, dx, dy, c);
        }
    }

    /// Draw a composite widget cached as a premultiplied RGBA sprite at logical anchor `(x, y)` with logical extent
    /// `ext` relative to `(x, y)`. On cache hit, skips `paint` completely and composites the cached sprite.
    pub fn cached_sprite(
        &mut self,
        id: u64,
        x: f32,
        y: f32,
        ext: Rect,
        paint: impl FnOnce(&mut Canvas, f32, f32),
    ) {
        let world = Rect::new(x + ext.x, y + ext.y, ext.w, ext.h);
        if !self.visible(world.outset(1.0)) {
            return;
        }
        let sc = self.scale;
        let qix = fast_round_i32(x * sc * 4.0);
        let qiy = fast_round_i32(y * sc * 4.0);
        let (dx, qx) = (qix.div_euclid(4), qix.rem_euclid(4));
        let (dy, qy) = (qiy.div_euclid(4), qiy.rem_euclid(4));
        let sx0 = fast_floor_i32(ext.x * sc) - 1;
        let sy0 = fast_floor_i32(ext.y * sc) - 1;
        let sx1 = fast_ceil_i32(ext.right() * sc) + 2;
        let sy1 = fast_ceil_i32(ext.bottom() * sc) + 2;
        let w = (sx1 - sx0).max(1);
        let h = (sy1 - sy0).max(1);
        if i64::from(w) * i64::from(h) > 128 * 128 {
            paint(self, x, y);
            return;
        }
        let mut hs = Fx::default();
        hs.write_u8(6);
        hs.write_u64(id);
        hs.write_i32(w);
        hs.write_i32(h);
        hs.write_u32(((qx as u32) << 4) | (qy as u32));
        hs.f32(sc);
        let key = hs.finish();
        if let Some(sp) = self.sprites.get(key).cloned() {
            self.blend_sprite_at(&sp, dx + sx0, dy + sy0);
            return;
        }
        let Some(mut tmp) = Pixmap::new(w as u32, h as u32) else {
            paint(self, x, y);
            return;
        };
        let ax = (-sx0 as f32 + qx as f32 * 0.25) / sc;
        let ay = (-sy0 as f32 + qy as f32 * 0.25) / sc;
        let saved_target = self.target.take();
        let saved_clips = std::mem::take(&mut self.clips);
        let saved_region = std::mem::take(&mut self.region);
        let saved_cover = self.cover.take();
        let saved_drawn = self.drawn.take();
        std::mem::swap(&mut self.pixmap, &mut tmp);
        self.sync_top_px();
        paint(self, ax, ay);
        std::mem::swap(&mut self.pixmap, &mut tmp);
        self.target = saved_target;
        self.clips = saved_clips;
        self.region = saved_region;
        self.cover = saved_cover;
        self.drawn = saved_drawn;
        self.sync_top_px();

        let raw = tmp.data();
        let mut px = Vec::with_capacity((w * h) as usize);
        for chunk in raw.as_chunks::<4>().0 {
            px.push(*chunk);
        }
        let row_spans = sprite_row_spans(&px, w, h);
        let sp = Rc::new(CachedSprite { w, h, px, row_spans });
        self.sprites.insert(key, sp.clone(), sp.px.len() * 4 + 64);
        self.blend_sprite_at(&sp, dx + sx0, dy + sy0);
    }

    fn blend_sprite_at(&mut self, sp: &CachedSprite, dx: i32, dy: i32) {
        for i in 0..self.clip_count() {
            let clip = self.clip_at(i);
            self.blend_sprite_in(clip, sp, dx, dy);
        }
    }

    fn blend_sprite_in(&mut self, clip: (i32, i32, i32, i32), sp: &CachedSprite, dx: i32, dy: i32) {
        let (x0, x1) = (dx.max(clip.0), (dx + sp.w).min(clip.2));
        let (y0, y1) = (dy.max(clip.1), (dy + sp.h).min(clip.3));
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        self.mark(x0, y0, x1, y1);
        let (data, stride, ox, oy, bgra) = self.surface_bytes_mut();
        let div = |x: u32| (x * 0x8081) >> 23;
        let sw = sp.w as usize;
        for y in y0..y1 {
            let sy = (y - dy) as usize;
            let (rs, re) = sp.row_spans[sy];
            let rx0 = x0.max(dx + i32::from(rs));
            let rx1 = x1.min(dx + i32::from(re));
            if rx0 >= rx1 {
                continue;
            }
            let n = (rx1 - rx0) as usize;
            let src = &sp.px[sy * sw + (rx0 - dx) as usize..][..n];
            let dst = &mut data[((oy + y as isize) as usize * stride + ox + rx0 as usize) * 4..][..n * 4];
            let dst_px = dst.as_chunks_mut::<4>().0;
            let mut i = 0usize;
            #[cfg(target_arch = "x86_64")]
            {
                use std::arch::x86_64::*;
                // SAFETY: SSE2 is guaranteed baseline on x86_64; `i + 4 <= n` stays within `src` and `dst_px`.
                unsafe {
                    let zero = _mm_setzero_si128();
                    let c255 = _mm_set1_epi16(255);
                    let c127 = _mm_set1_epi16(127);
                    let c1 = _mm_set1_epi16(1);
                    let sp_ptr = src.as_ptr().cast::<u8>();
                    let dp_ptr = dst_px.as_mut_ptr().cast::<u8>();
                    while i + 4 <= n {
                        let sv = _mm_loadu_si128(sp_ptr.add(i * 4).cast::<__m128i>());
                        let dv = _mm_loadu_si128(dp_ptr.add(i * 4).cast::<__m128i>());
                        let mut s_lo = _mm_unpacklo_epi8(sv, zero);
                        let mut s_hi = _mm_unpackhi_epi8(sv, zero);
                        if bgra {
                            s_lo = _mm_shufflehi_epi16::<0xC6>(_mm_shufflelo_epi16::<0xC6>(s_lo));
                            s_hi = _mm_shufflehi_epi16::<0xC6>(_mm_shufflelo_epi16::<0xC6>(s_hi));
                        }
                        let d_lo = _mm_unpacklo_epi8(dv, zero);
                        let d_hi = _mm_unpackhi_epi8(dv, zero);
                        let a_lo = _mm_shufflehi_epi16::<0xFF>(_mm_shufflelo_epi16::<0xFF>(s_lo));
                        let a_hi = _mm_shufflehi_epi16::<0xFF>(_mm_shufflelo_epi16::<0xFF>(s_hi));
                        let inv_lo = _mm_sub_epi16(c255, a_lo);
                        let inv_hi = _mm_sub_epi16(c255, a_hi);
                        let p_lo = _mm_add_epi16(_mm_mullo_epi16(d_lo, inv_lo), c127);
                        let p_hi = _mm_add_epi16(_mm_mullo_epi16(d_hi, inv_hi), c127);
                        let q_lo = _mm_srli_epi16(_mm_add_epi16(_mm_add_epi16(p_lo, c1), _mm_srli_epi16(p_lo, 8)), 8);
                        let q_hi = _mm_srli_epi16(_mm_add_epi16(_mm_add_epi16(p_hi, c1), _mm_srli_epi16(p_hi, 8)), 8);
                        let r_lo = _mm_add_epi16(s_lo, q_lo);
                        let r_hi = _mm_add_epi16(s_hi, q_hi);
                        _mm_storeu_si128(dp_ptr.add(i * 4).cast::<__m128i>(), _mm_packus_epi16(r_lo, r_hi));
                        i += 4;
                    }
                }
            }
            if bgra {
                for (d, s) in dst_px[i..].iter_mut().zip(&src[i..]) {
                    let sa = u32::from(s[3]);
                    if sa == 0 {
                        continue;
                    }
                    if sa == 255 {
                        *d = [s[2], s[1], s[0], 255];
                    } else {
                        let inv = 255 - sa;
                        d[0] = (u32::from(s[2]) + div(u32::from(d[0]) * inv + 127)).min(255) as u8;
                        d[1] = (u32::from(s[1]) + div(u32::from(d[1]) * inv + 127)).min(255) as u8;
                        d[2] = (u32::from(s[0]) + div(u32::from(d[2]) * inv + 127)).min(255) as u8;
                        d[3] = (sa + div(u32::from(d[3]) * inv + 127)).min(255) as u8;
                    }
                }
            } else {
                for (d, s) in dst_px[i..].iter_mut().zip(&src[i..]) {
                    let sa = u32::from(s[3]);
                    if sa == 0 {
                        continue;
                    }
                    if sa == 255 {
                        *d = *s;
                    } else {
                        let inv = 255 - sa;
                        d[0] = (u32::from(s[0]) + div(u32::from(d[0]) * inv + 127)).min(255) as u8;
                        d[1] = (u32::from(s[1]) + div(u32::from(d[1]) * inv + 127)).min(255) as u8;
                        d[2] = (u32::from(s[2]) + div(u32::from(d[2]) * inv + 127)).min(255) as u8;
                        d[3] = (sa + div(u32::from(d[3]) * inv + 127)).min(255) as u8;
                    }
                }
            }
        }
    }

    /// Draw an icon glyph with subpixel (ClearType-style) coverage in color `c`.
    /// Cached relative to the glyph's integer device-pixel origin so identical glyphs across mixer strips or scrolled
    /// rows share a single rasterization.
    pub fn glyph(&mut self, c: Color, g: &Glyph) {
        let Some(b) = g.bounds() else { return };
        if !self.visible(b.outset(2.0)) {
            return;
        }
        let k = self.scale;
        let x0 = (b.x * k).floor() as i32 - 1;
        let y0 = (b.y * k).floor() as i32;
        let x1 = (b.right() * k).ceil() as i32 + 1;
        let y1 = (b.bottom() * k).ceil() as i32;
        let (w, h_px) = (x1 - x0, y1 - y0);
        if w <= 0 || h_px <= 0 {
            return;
        }
        let mut hs = Fx::default();
        hs.write_u8(4);
        hs.f32(k);
        hs.write_i32(w);
        hs.write_i32(h_px);
        for (p, erase) in &g.shapes {
            hs.write_u8(u8::from(*erase));
            hs.write_usize(p.verbs().len());
            for v in p.verbs() {
                hs.write_u8(*v as u8);
            }
            for pt in p.points() {
                hs.write_i32(fast_round_i32((pt.x * k - x0 as f32) * 512.0));
                hs.write_i32(fast_round_i32((pt.y * k - y0 as f32) * 512.0));
            }
        }
        let key = hs.finish();
        if let Some(cov) = self.glyphs.get(key).cloned() {
            self.blend_glyph_at(&cov, x0, y0, c);
            return;
        }
        let Some(cov) = glyph::coverage(g, k, x0, y0, w, h_px) else { return };
        let row_spans = glyph_row_spans(&cov, w, h_px);
        let cov = Rc::new(GlyphCoverage { x0: 0, y0: 0, w, h: h_px, cov, row_spans });
        self.glyphs.insert(key, cov.clone(), cov.cov.len() * 4 + 64);
        self.blend_glyph_at(&cov, x0, y0, c);
    }

    /// Rasterize the whole glyph (the subpixel filter needs neighbours); blending clips it.
    fn glyph_coverage(&self, g: &Glyph) -> Option<Rc<GlyphCoverage>> {
        let b = g.bounds()?;
        let k = self.scale;
        let x0 = (b.x * k).floor() as i32 - 1;
        let y0 = (b.y * k).floor() as i32;
        let x1 = (b.right() * k).ceil() as i32 + 1;
        let y1 = (b.bottom() * k).ceil() as i32;
        let (w, h) = (x1 - x0, y1 - y0);
        if w <= 0 || h <= 0 {
            return None;
        }
        let cov = glyph::coverage(g, k, x0, y0, w, h)?;
        let row_spans = glyph_row_spans(&cov, w, h);
        Some(Rc::new(GlyphCoverage { x0, y0, w, h, cov, row_spans }))
    }

    fn blend_glyph_at(&mut self, g: &GlyphCoverage, dx: i32, dy: i32, c: Color) {
        for i in 0..self.clip_count() {
            let clip = self.clip_at(i);
            self.blend_glyph_in(clip, g, dx, dy, c);
        }
    }

    fn blend_glyph_in(&mut self, clip: (i32, i32, i32, i32), g: &GlyphCoverage, dx: i32, dy: i32, c: Color) {
        let gx0 = g.x0 + dx;
        let gy0 = g.y0 + dy;
        let (x0, x1) = (gx0.max(clip.0), (gx0 + g.w).min(clip.2));
        let (y0, y1) = (gy0.max(clip.1), (gy0 + g.h).min(clip.3));
        if x0 >= x1 || y0 >= y1 || c.a == 0 {
            return;
        }
        self.mark(x0, y0, x1, y1);
        let (data, stride, ox, oy, bgra) = self.surface_bytes_mut();
        let a = u32::from(c.a);
        let fg = if bgra {
            [u32::from(c.b), u32::from(c.g), u32::from(c.r)]
        } else {
            [u32::from(c.r), u32::from(c.g), u32::from(c.b)]
        };
        let div = |x: u32| (x * 0x8081) >> 23;
        let gw = g.w as usize;
        if a == 255 {
            #[cfg(target_arch = "x86_64")]
            #[target_feature(enable = "avx2")]
            #[allow(clippy::too_many_arguments)]
            unsafe fn blend_opaque_rows_avx2<const BGRA: bool>(
                data: &mut [u8],
                stride: usize,
                ox: usize,
                oy: isize,
                g: &GlyphCoverage,
                gx0: i32,
                gy0: i32,
                x0: i32,
                x1: i32,
                y0: i32,
                y1: i32,
                fg: [u32; 3],
            ) {
                use std::arch::x86_64::*;
                let div = |x: u32| (x * 0x8081) >> 23;
                let gw = g.w as usize;
                let f0 = fg[0] as i16;
                let f1 = fg[1] as i16;
                let f2 = fg[2] as i16;
                let zero256 = _mm256_setzero_si256();
                let c255_256 = _mm256_set1_epi16(255);
                let c1_256 = _mm256_set1_epi16(1);
                let fgv256 = _mm256_setr_epi16(f0, f1, f2, 0, f0, f1, f2, 0, f0, f1, f2, 0, f0, f1, f2, 0);
                let zero128 = _mm_setzero_si128();
                let c255_128 = _mm_set1_epi16(255);
                let c1_128 = _mm_set1_epi16(1);
                let fgv128 = _mm_setr_epi16(f0, f1, f2, 0, f0, f1, f2, 0);
                for y in y0..y1 {
                    let gy = (y - gy0) as usize;
                    let (rs, re) = g.row_spans[gy];
                    let rx0 = x0.max(gx0 + i32::from(rs));
                    let rx1 = x1.min(gx0 + i32::from(re));
                    if rx0 >= rx1 {
                        continue;
                    }
                    let n = (rx1 - rx0) as usize;
                    let src = &g.cov[gy * gw + (rx0 - gx0) as usize..][..n];
                    let dst = &mut data[((oy + y as isize) as usize * stride + ox + rx0 as usize) * 4..][..n * 4];
                    let dst_px = dst.as_chunks_mut::<4>().0;
                    let sp_ptr = src.as_ptr().cast::<u8>();
                    let dp_ptr = dst_px.as_mut_ptr().cast::<u8>();
                    let mut i = 0usize;
                    while i + 8 <= n {
                        // SAFETY: AVX2 enabled by target_feature; `i + 8 <= n` stays within `src` and `dst_px`.
                        unsafe {
                            let sv = _mm256_loadu_si256(sp_ptr.add(i * 4).cast::<__m256i>());
                            let dv = _mm256_loadu_si256(dp_ptr.add(i * 4).cast::<__m256i>());
                            let mut a_lo = _mm256_unpacklo_epi8(sv, zero256);
                            let mut a_hi = _mm256_unpackhi_epi8(sv, zero256);
                            if BGRA {
                                a_lo = _mm256_shufflehi_epi16::<0xC6>(_mm256_shufflelo_epi16::<0xC6>(a_lo));
                                a_hi = _mm256_shufflehi_epi16::<0xC6>(_mm256_shufflelo_epi16::<0xC6>(a_hi));
                            }
                            let d_lo = _mm256_unpacklo_epi8(dv, zero256);
                            let d_hi = _mm256_unpackhi_epi8(dv, zero256);
                            let inv_lo = _mm256_sub_epi16(c255_256, a_lo);
                            let inv_hi = _mm256_sub_epi16(c255_256, a_hi);
                            let p_lo = _mm256_add_epi16(_mm256_mullo_epi16(fgv256, a_lo), _mm256_mullo_epi16(d_lo, inv_lo));
                            let p_hi = _mm256_add_epi16(_mm256_mullo_epi16(fgv256, a_hi), _mm256_mullo_epi16(d_hi, inv_hi));
                            let q_lo = _mm256_srli_epi16(_mm256_add_epi16(_mm256_add_epi16(p_lo, c1_256), _mm256_srli_epi16(p_lo, 8)), 8);
                            let q_hi = _mm256_srli_epi16(_mm256_add_epi16(_mm256_add_epi16(p_hi, c1_256), _mm256_srli_epi16(p_hi, 8)), 8);
                            _mm256_storeu_si256(dp_ptr.add(i * 4).cast::<__m256i>(), _mm256_packus_epi16(q_lo, q_hi));
                        }
                        i += 8;
                    }
                    if i + 4 <= n {
                        // SAFETY: `i + 4 <= n` stays within `src` and `dst_px`.
                        unsafe {
                            let sv = _mm_loadu_si128(sp_ptr.add(i * 4).cast::<__m128i>());
                            let dv = _mm_loadu_si128(dp_ptr.add(i * 4).cast::<__m128i>());
                            let mut a_lo = _mm_unpacklo_epi8(sv, zero128);
                            let mut a_hi = _mm_unpackhi_epi8(sv, zero128);
                            if BGRA {
                                a_lo = _mm_shufflehi_epi16::<0xC6>(_mm_shufflelo_epi16::<0xC6>(a_lo));
                                a_hi = _mm_shufflehi_epi16::<0xC6>(_mm_shufflelo_epi16::<0xC6>(a_hi));
                            }
                            let d_lo = _mm_unpacklo_epi8(dv, zero128);
                            let d_hi = _mm_unpackhi_epi8(dv, zero128);
                            let inv_lo = _mm_sub_epi16(c255_128, a_lo);
                            let inv_hi = _mm_sub_epi16(c255_128, a_hi);
                            let p_lo = _mm_add_epi16(_mm_mullo_epi16(fgv128, a_lo), _mm_mullo_epi16(d_lo, inv_lo));
                            let p_hi = _mm_add_epi16(_mm_mullo_epi16(fgv128, a_hi), _mm_mullo_epi16(d_hi, inv_hi));
                            let q_lo = _mm_srli_epi16(_mm_add_epi16(_mm_add_epi16(p_lo, c1_128), _mm_srli_epi16(p_lo, 8)), 8);
                            let q_hi = _mm_srli_epi16(_mm_add_epi16(_mm_add_epi16(p_hi, c1_128), _mm_srli_epi16(p_hi, 8)), 8);
                            _mm_storeu_si128(dp_ptr.add(i * 4).cast::<__m128i>(), _mm_packus_epi16(q_lo, q_hi));
                        }
                        i += 4;
                    }
                    for (d, cv) in dst_px[i..].iter_mut().zip(&src[i..]) {
                        if u32::from_ne_bytes(*cv) == 0 {
                            continue;
                        }
                        let (al0, al1, al2) = if BGRA {
                            (u32::from(cv[2]), u32::from(cv[1]), u32::from(cv[0]))
                        } else {
                            (u32::from(cv[0]), u32::from(cv[1]), u32::from(cv[2]))
                        };
                        d[0] = div(fg[0] * al0 + u32::from(d[0]) * (255 - al0)) as u8;
                        d[1] = div(fg[1] * al1 + u32::from(d[1]) * (255 - al1)) as u8;
                        d[2] = div(fg[2] * al2 + u32::from(d[2]) * (255 - al2)) as u8;
                    }
                }
            }
            #[inline]
            fn blend_opaque_rows<const BGRA: bool>(
                data: &mut [u8],
                stride: usize,
                ox: usize,
                oy: isize,
                g: &GlyphCoverage,
                gx0: i32,
                gy0: i32,
                x0: i32,
                x1: i32,
                y0: i32,
                y1: i32,
                fg: [u32; 3],
            ) {
                let div = |x: u32| (x * 0x8081) >> 23;
                let gw = g.w as usize;
                #[cfg(target_arch = "x86_64")]
                let (zero, c255, c1, fgv) = {
                    use std::arch::x86_64::*;
                    // SAFETY: SSE2 is guaranteed baseline on x86_64.
                    unsafe {
                        let f0 = fg[0] as i16;
                        let f1 = fg[1] as i16;
                        let f2 = fg[2] as i16;
                        (
                            _mm_setzero_si128(),
                            _mm_set1_epi16(255),
                            _mm_set1_epi16(1),
                            _mm_setr_epi16(f0, f1, f2, 0, f0, f1, f2, 0),
                        )
                    }
                };
                for y in y0..y1 {
                    let gy = (y - gy0) as usize;
                    let (rs, re) = g.row_spans[gy];
                    let rx0 = x0.max(gx0 + i32::from(rs));
                    let rx1 = x1.min(gx0 + i32::from(re));
                    if rx0 >= rx1 {
                        continue;
                    }
                    let n = (rx1 - rx0) as usize;
                    let src = &g.cov[gy * gw + (rx0 - gx0) as usize..][..n];
                    let dst = &mut data[((oy + y as isize) as usize * stride + ox + rx0 as usize) * 4..][..n * 4];
                    let dst_px = dst.as_chunks_mut::<4>().0;
                    let mut i = 0usize;
                    #[cfg(target_arch = "x86_64")]
                    {
                        use std::arch::x86_64::*;
                        // SAFETY: SSE2 is baseline on x86_64; `i + 4 <= n` stays within `src` and `dst_px`.
                        // Coverage lane 3 is 0 so `fgv[3]*0 + d[3]*255` preserves destination alpha bit-exactly.
                        unsafe {
                            let sp_ptr = src.as_ptr().cast::<u8>();
                            let dp_ptr = dst_px.as_mut_ptr().cast::<u8>();
                            while i + 4 <= n {
                                let sv = _mm_loadu_si128(sp_ptr.add(i * 4).cast::<__m128i>());
                                let dv = _mm_loadu_si128(dp_ptr.add(i * 4).cast::<__m128i>());
                                let mut a_lo = _mm_unpacklo_epi8(sv, zero);
                                let mut a_hi = _mm_unpackhi_epi8(sv, zero);
                                if BGRA {
                                    a_lo = _mm_shufflehi_epi16::<0xC6>(_mm_shufflelo_epi16::<0xC6>(a_lo));
                                    a_hi = _mm_shufflehi_epi16::<0xC6>(_mm_shufflelo_epi16::<0xC6>(a_hi));
                                }
                                let d_lo = _mm_unpacklo_epi8(dv, zero);
                                let d_hi = _mm_unpackhi_epi8(dv, zero);
                                let inv_lo = _mm_sub_epi16(c255, a_lo);
                                let inv_hi = _mm_sub_epi16(c255, a_hi);
                                let p_lo = _mm_add_epi16(_mm_mullo_epi16(fgv, a_lo), _mm_mullo_epi16(d_lo, inv_lo));
                                let p_hi = _mm_add_epi16(_mm_mullo_epi16(fgv, a_hi), _mm_mullo_epi16(d_hi, inv_hi));
                                let q_lo = _mm_srli_epi16(_mm_add_epi16(_mm_add_epi16(p_lo, c1), _mm_srli_epi16(p_lo, 8)), 8);
                                let q_hi = _mm_srli_epi16(_mm_add_epi16(_mm_add_epi16(p_hi, c1), _mm_srli_epi16(p_hi, 8)), 8);
                                _mm_storeu_si128(dp_ptr.add(i * 4).cast::<__m128i>(), _mm_packus_epi16(q_lo, q_hi));
                                i += 4;
                            }
                        }
                    }
                    for (d, cv) in dst_px[i..].iter_mut().zip(&src[i..]) {
                        if u32::from_ne_bytes(*cv) == 0 {
                            continue;
                        }
                        let (al0, al1, al2) = if BGRA {
                            (u32::from(cv[2]), u32::from(cv[1]), u32::from(cv[0]))
                        } else {
                            (u32::from(cv[0]), u32::from(cv[1]), u32::from(cv[2]))
                        };
                        d[0] = div(fg[0] * al0 + u32::from(d[0]) * (255 - al0)) as u8;
                        d[1] = div(fg[1] * al1 + u32::from(d[1]) * (255 - al1)) as u8;
                        d[2] = div(fg[2] * al2 + u32::from(d[2]) * (255 - al2)) as u8;
                    }
                }
            }
            #[cfg(target_arch = "x86_64")]
            if (x1 - x0) >= 8 && std::is_x86_feature_detected!("avx2") {
                // SAFETY: AVX2 detected above.
                unsafe {
                    if bgra {
                        blend_opaque_rows_avx2::<true>(data, stride, ox, oy, g, gx0, gy0, x0, x1, y0, y1, fg);
                    } else {
                        blend_opaque_rows_avx2::<false>(data, stride, ox, oy, g, gx0, gy0, x0, x1, y0, y1, fg);
                    }
                }
                return;
            }
            if bgra {
                blend_opaque_rows::<true>(data, stride, ox, oy, g, gx0, gy0, x0, x1, y0, y1, fg);
            } else {
                blend_opaque_rows::<false>(data, stride, ox, oy, g, gx0, gy0, x0, x1, y0, y1, fg);
            }
        } else {
            let c_idx = if bgra { [2, 1, 0] } else { [0, 1, 2] };
            for y in y0..y1 {
                let gy = (y - gy0) as usize;
                let (rs, re) = g.row_spans[gy];
                let rx0 = x0.max(gx0 + i32::from(rs));
                let rx1 = x1.min(gx0 + i32::from(re));
                if rx0 >= rx1 {
                    continue;
                }
                let n = (rx1 - rx0) as usize;
                let src = &g.cov[gy * gw + (rx0 - gx0) as usize..][..n];
                let dst = &mut data[((oy + y as isize) as usize * stride + ox + rx0 as usize) * 4..][..n * 4];
                for (d, cv) in dst.as_chunks_mut::<4>().0.iter_mut().zip(src) {
                    if *cv == [0, 0, 0, 0] {
                        continue;
                    }
                    for ch in 0..3 {
                        let al = div(u32::from(cv[c_idx[ch]]) * a);
                        d[ch] = div(fg[ch] * al + u32::from(d[ch]) * (255 - al)) as u8;
                    }
                }
            }
        }
    }

    /// Decodes a PNG into `(w, h, 0x00RRGGBB pixels)` for [`Canvas::image`] (alpha is dropped).
    pub fn decode_png(bytes: &[u8]) -> Option<(usize, usize, Vec<u32>)> {
        let pm = tiny_skia::Pixmap::decode_png(bytes).ok()?;
        let px = pm.pixels().iter().map(|p| {
            let c = p.demultiply();
            u32::from(c.red()) << 16 | u32::from(c.green()) << 8 | u32::from(c.blue())
        });
        Some((pm.width() as usize, pm.height() as usize, px.collect()))
    }

    /// Draws a `w` x `h` image of `0x00RRGGBB` pixels stretched over `r` (clipped). Filtered, so a picture stays smooth
    /// at any display scale: each device pixel averages the source pixels it covers when shrinking, and blends the
    /// nearest four when enlarging. Pixel for pixel, the image is copied as it is. Spec: ui/ui-scaling.md §5.
    pub fn image(&mut self, r: Rect, w: usize, h: usize, px: &[u32]) {
        if w == 0 || h == 0 || px.len() < w * h {
            return;
        }
        for i in 0..self.clip_count() {
            let clip = self.clip_at(i);
            self.image_in(clip, r, w, h, px);
        }
    }

    fn image_in(&mut self, (cx0, cy0, cx1, cy1): (i32, i32, i32, i32), r: Rect, w: usize, h: usize, px: &[u32]) {
        let k = self.scale;
        let (x0, x1) = (fast_round_i32(r.x * k).max(cx0), fast_round_i32(r.right() * k).min(cx1));
        let (y0, y1) = (fast_round_i32(r.y * k).max(cy0), fast_round_i32(r.bottom() * k).min(cy1));
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        self.mark(x0, y0, x1, y1);
        let (rw, rh) = ((r.w * k).max(1.0), (r.h * k).max(1.0));
        let (ox_f, oy_f) = (r.x * k, r.y * k);
        if (rw, rh) == (w as f32, h as f32) && ox_f.fract() == 0.0 && oy_f.fract() == 0.0 {
            // Pixel for pixel on whole device pixels: what the filter gives, copied without it (a workspace picture
            // drawn behind the windows with every repaint).
            let (sx0, sy0) = (ox_f as i32, oy_f as i32);
            let (data, stride, ox, oy, bgra) = self.surface_bytes_mut();
            for y in y0..y1 {
                let src = &px[(y - sy0) as usize * w..][..w];
                let dst = &mut data[((oy + y as isize) as usize * stride + ox + x0 as usize) * 4..((oy + y as isize) as usize * stride + ox + x1 as usize) * 4];
                for (d, &v) in dst.as_chunks_mut::<4>().0.iter_mut().zip(&src[(x0 - sx0) as usize..(x1 - sx0) as usize]) {
                    let (r, g, b) = ((v >> 16) as u8, (v >> 8) as u8, v as u8);
                    *d = if bgra { [b, g, r, 255] } else { [r, g, b, 255] };
                }
            }
            return;
        }
        // Source pixels per device pixel, and the source span (start, weights) each device column / row reads.
        let (fx, fy) = (w as f32 / rw, h as f32 / rh);
        let xs: Vec<Vec<(usize, f32)>> = (x0..x1).map(|x| taps(x as f32 + 0.5 - r.x * k, fx, w)).collect();
        let ys: Vec<Vec<(usize, f32)>> = (y0..y1).map(|y| taps(y as f32 + 0.5 - r.y * k, fy, h)).collect();
        let (data, stride, ox, oy, bgra) = self.surface_bytes_mut();
        for (y, ty) in (y0..y1).zip(&ys) {
            let row_base = (oy + y as isize) as usize * stride + ox;
            for (x, tx) in (x0..x1).zip(&xs) {
                let mut acc = [0.0f32; 3];
                for &(sy, wy) in ty {
                    for &(sx, wx) in tx {
                        let v = px[sy * w + sx];
                        let wgt = wx * wy;
                        acc[0] += ((v >> 16) & 0xff) as f32 * wgt;
                        acc[1] += ((v >> 8) & 0xff) as f32 * wgt;
                        acc[2] += (v & 0xff) as f32 * wgt;
                    }
                }
                let ch = |a: f32| fast_round_i32(a.clamp(0.0, 255.0)) as u8;
                let (r, g, b) = (ch(acc[0]), ch(acc[1]), ch(acc[2]));
                let i = (row_base + x as usize) * 4;
                data[i..i + 4].copy_from_slice(&if bgra { [b, g, r, 255] } else { [r, g, b, 255] });
            }
        }
    }

    /// Reads a device-pixel region `(x, y, w, h)` from the active surface (pixmap or external buffer) into a tightly
    /// packed `0x00RRGGBB` vector of length `w * h`.
    pub fn read_region_xrgb(&self, (x, y, w, h): (usize, usize, usize, usize)) -> Vec<u32> {
        let mut out = vec![0u32; w * h];
        if w == 0 || h == 0 {
            return out;
        }
        if let Some(t) = &self.target {
            // SAFETY: `t` borrows the external buffer for the duration of `paint_into_xrgb`.
            let src = unsafe { std::slice::from_raw_parts(t.ptr, t.len) };
            for row in 0..h {
                let s = (t.off.1 + (y + row) as isize) as usize * t.stride + t.off.0 + x;
                let dst = &mut out[row * w..(row + 1) * w];
                for (o, &v) in dst.iter_mut().zip(&src[s..s + w]) {
                    *o = if t.bgra { v & 0x00ff_ffff } else { ((v & 0xff) << 16) | (v & 0xff00) | ((v >> 16) & 0xff) };
                }
            }
            return out;
        }
        let stride = self.pixmap.width() as usize;
        let data = self.pixmap.data();
        for row in 0..h {
            let src = &data[((y + row) * stride + x) * 4..((y + row) * stride + x + w) * 4];
            let dst = &mut out[row * w..(row + 1) * w];
            for (o, p) in dst.iter_mut().zip(src.as_chunks::<4>().0) {
                *o = (u32::from(p[0]) << 16) | (u32::from(p[1]) << 8) | u32::from(p[2]);
            }
        }
        out
    }

    /// Copy a device-pixel region into a `0x00RRGGBB` buffer of the same width.
    pub fn copy_region_to_xrgb(&self, out: &mut [u32], r: (usize, usize, usize, usize)) {
        self.copy_region_to_xrgb_at(out, self.pixel_size().0 as usize, r, (0, 0));
    }

    /// Copy a device-pixel region into a larger `0x00RRGGBB` buffer (row length `out_stride`),
    /// with the canvas placed at `(ox, oy)` in it (the main window's border surrounds the canvas).
    pub fn copy_region_to_xrgb_at(&self, out: &mut [u32], out_stride: usize, (x, y, w, h): (usize, usize, usize, usize), (ox, oy): (usize, usize)) {
        if let Some(t) = &self.target {
            // SAFETY: `t` borrows the external buffer for the duration of `paint_into_xrgb`.
            let src = unsafe { std::slice::from_raw_parts(t.ptr, t.len) };
            for row in y..y + h {
                let d = (row + oy) * out_stride + x + ox;
                let Some(dst) = out.get_mut(d..d + w) else { return };
                let s = (t.off.1 + row as isize) as usize * t.stride + t.off.0 + x;
                for (o, &v) in dst.iter_mut().zip(&src[s..s + w]) {
                    *o = if t.bgra { v & 0x00ff_ffff } else { ((v & 0xff) << 16) | (v & 0xff00) | ((v >> 16) & 0xff) };
                }
            }
            return;
        }
        let stride = self.pixmap.width() as usize;
        let data = self.pixmap.data();
        // SAFETY: a u32 view of whole RGBA pixels; an unaligned head (not expected) takes the per-byte path.
        let (head, px, _) = unsafe { data.align_to::<u32>() };
        if head.is_empty() && cfg!(target_endian = "little") {
            let total = w * h;
            // Contiguous full-width copy: one SIMD pass across the entire slab (2-way parallel on large frames).
            if w == stride && out_stride == stride && x == 0 && ox == 0 {
                let d0 = (y + oy) * out_stride;
                let s0 = y * stride;
                if let (Some(dst), Some(src)) = (out.get_mut(d0..d0 + total), px.get(s0..s0 + total)) {
                    if total >= 128 * 1024 {
                        let mid = (total / 2) & !31;
                        let (s_lo, s_hi) = src.split_at(mid);
                        let (d_lo, d_hi) = dst.split_at_mut(mid);
                        par_2(
                            || rgba_to_xrgb_slice(s_lo, d_lo),
                            || rgba_to_xrgb_slice(s_hi, d_hi),
                        );
                    } else {
                        rgba_to_xrgb_slice(src, dst);
                    }
                    return;
                }
            }
            let copy_rows = |dst_buf: &mut [u32], row_start: usize, row_end: usize, dst_y_bias: usize| {
                #[cfg(target_arch = "x86_64")]
                let use_avx2 = std::is_x86_feature_detected!("avx2");
                for row in row_start..row_end {
                    let d = (row - dst_y_bias) * out_stride + x + ox;
                    let Some(dst) = dst_buf.get_mut(d..d + w) else { break };
                    let src = &px[row * stride + x..row * stride + x + w];
                    #[cfg(target_arch = "x86_64")]
                    if use_avx2 {
                        // SAFETY: AVX2 detected above and src.len() == dst.len().
                        unsafe {
                            rgba_to_xrgb_avx2(src, dst);
                        }
                        continue;
                    }
                    #[cfg(target_arch = "aarch64")]
                    {
                        unsafe { rgba_to_xrgb_neon(src, dst); }
                        continue;
                    }
                    #[cfg(not(target_arch = "aarch64"))]
                    for (o, &v) in dst.iter_mut().zip(src) {
                        *o = ((v & 0xff) << 16) | (v & 0xff00) | ((v >> 16) & 0xff);
                    }
                }
            };
            if total >= 128 * 1024 && h >= 16 {
                let mid = y + h / 2;
                let split = (mid + oy) * out_stride;
                if split <= out.len() {
                    let (out_lo, out_hi) = out.split_at_mut(split);
                    let oy_bias_lo = 0usize; // row + oy
                    // For out_lo, pass rows y..mid with dst_y_bias = 0 by offsetting row+oy:
                    par_2(
                        || {
                            #[cfg(target_arch = "x86_64")]
                            let use_avx2 = std::is_x86_feature_detected!("avx2");
                            for row in y..mid {
                                let d = (row + oy) * out_stride + x + ox;
                                let Some(dst) = out_lo.get_mut(d..d + w) else { break };
                                let src = &px[row * stride + x..row * stride + x + w];
                                #[cfg(target_arch = "x86_64")]
                                if use_avx2 {
                                    unsafe { rgba_to_xrgb_avx2(src, dst); }
                                    continue;
                                }
                                #[cfg(target_arch = "aarch64")]
                                {
                                    unsafe { rgba_to_xrgb_neon(src, dst); }
                                    continue;
                                }
                                #[cfg(not(target_arch = "aarch64"))]
                                for (o, &v) in dst.iter_mut().zip(src) {
                                    *o = ((v & 0xff) << 16) | (v & 0xff00) | ((v >> 16) & 0xff);
                                }
                            }
                            let _ = oy_bias_lo;
                        },
                        || copy_rows(out_hi, mid, y + h, mid),
                    );
                    return;
                }
            }
            for row in y..y + h {
                let d = (row + oy) * out_stride + x + ox;
                let Some(dst) = out.get_mut(d..d + w) else { break };
                let src = &px[row * stride + x..row * stride + x + w];
                rgba_to_xrgb_slice(src, dst);
            }
            return;
        }
        for row in y..y + h {
            let d = (row + oy) * out_stride + x + ox;
            let Some(dst) = out.get_mut(d..d + w) else { return };
            for (o, p) in dst.iter_mut().zip(data[(row * stride + x) * 4..(row * stride + x + w) * 4].as_chunks::<4>().0) {
                *o = (u32::from(p[0]) << 16) | (u32::from(p[1]) << 8) | u32::from(p[2]);
            }
        }
    }

    /// Copy the frame into a `0x00RRGGBB` buffer (softbuffer's format).
    pub fn copy_to_xrgb(&self, out: &mut [u32]) {
        let (w, h) = self.pixel_size();
        let (w, h) = (w as usize, h as usize);
        if out.len() >= w * h {
            self.copy_region_to_xrgb_at(out, w, (0, 0, w, h), (0, 0));
            return;
        }
        for (o, p) in out.iter_mut().zip(self.pixmap.data().chunks_exact(4)) {
            *o = (u32::from(p[0]) << 16) | (u32::from(p[1]) << 8) | u32::from(p[2]);
        }
    }

    /// Starts a layer over `r` (logical): the pixels under it are kept, so what is painted over `r` next can be shown
    /// at an opacity (`end_layer`) or taken away as a picture and drawn moved, scaled or turned (`take_layer`,
    /// `sprite`). With `clear`, `r` is emptied (transparent) first, so the picture holds only what is painted.
    /// Layers are how animations fade and move a part of the frame that is painted the ordinary way.
    pub fn begin_layer(&mut self, r: Rect, clear: bool) -> Layer {
        let (mut x, mut y, mut w, mut h) = self.device_rect(r);
        // Shown at an opacity, only what the clip lets through changes: a big layer under a small repaint keeps no more
        // than that.
        if !clear {
            let (cx0, cy0, cx1, cy1) = self.clip_bounds();
            let (x0, y0) = ((x as i32).max(cx0), (y as i32).max(cy0));
            let (x1, y1) = (((x + w) as i32).min(cx1), ((y + h) as i32).min(cy1));
            (x, y, w, h) = if x0 < x1 && y0 < y1 { (x0 as usize, y0 as usize, (x1 - x0) as usize, (y1 - y0) as usize) } else { (0, 0, 0, 0) };
        }
        let mut px = Vec::with_capacity(w * h);
        let (data, stride, ox, oy, _) = self.surface_bytes_mut();
        for row in y..y + h {
            let line = &mut data[((oy + row as isize) as usize * stride + ox + x) * 4..((oy + row as isize) as usize * stride + ox + x + w) * 4];
            let chunks = line.as_chunks_mut::<4>().0;
            px.extend_from_slice(chunks);
            if clear {
                chunks.fill([0, 0, 0, 0]);
            }
        }
        Layer { x, y, w, h, px }
    }

    /// Ends a layer: within it, the frame shows what was painted since `begin_layer` at `alpha` (0 = as before it,
    /// 1 = as painted) over what was there before. Only the frame's damage region changes.
    pub fn end_layer(&mut self, l: Layer, alpha: f32) {
        let a = fast_round_i32(alpha.clamp(0.0, 1.0) * 256.0) as u32;
        if a >= 256 {
            return;
        }
        let lerp = |old: u8, new: u8| ((u32::from(old) * (256 - a) + u32::from(new) * a + 128) >> 8) as u8;
        for i in 0..self.clip_count() {
            let (cx0, cy0, cx1, cy1) = self.clip_at(i);
            let (x0, x1) = ((l.x as i32).max(cx0), ((l.x + l.w) as i32).min(cx1));
            let (y0, y1) = ((l.y as i32).max(cy0), ((l.y + l.h) as i32).min(cy1));
            if x0 >= x1 || y0 >= y1 {
                continue;
            }
            let (data, stride, ox, oy, _) = self.surface_bytes_mut();
            for y in y0 as usize..y1 as usize {
                let row = &mut data[((oy + y as isize) as usize * stride + ox + x0 as usize) * 4..((oy + y as isize) as usize * stride + ox + x1 as usize) * 4];
                let old_row = &l.px[(y - l.y) * l.w + (x0 as usize - l.x)..];
                for (d, &old) in row.as_chunks_mut::<4>().0.iter_mut().zip(old_row) {
                    let new = *d;
                    let al = lerp(old[3], new[3]);
                    *d = [lerp(old[0], new[0]).min(al), lerp(old[1], new[1]).min(al), lerp(old[2], new[2]).min(al), al];
                }
            }
        }
    }

    /// Ends a layer started with `clear`: what was painted over it becomes a picture (premultiplied, transparent where
    /// nothing was painted) and the frame gets back what was under it.
    pub fn take_layer(&mut self, l: Layer) -> Option<Sprite> {
        let mut pm = Pixmap::new(l.w.max(1) as u32, l.h.max(1) as u32)?;
        let out = pm.data_mut().as_chunks_mut::<4>().0;
        let (data, stride, ox, oy, bgra) = self.surface_bytes_mut();
        for row in 0..l.h {
            let line = &mut data[((oy + (l.y + row) as isize) as usize * stride + ox + l.x) * 4..((oy + (l.y + row) as isize) as usize * stride + ox + l.x + l.w) * 4];
            let chunks = line.as_chunks_mut::<4>().0;
            let dst = &mut out[row * l.w..(row + 1) * l.w];
            if bgra {
                for (o, &s) in dst.iter_mut().zip(chunks.iter()) {
                    *o = [s[2], s[1], s[0], s[3]];
                }
            } else {
                dst.copy_from_slice(chunks);
            }
            chunks.copy_from_slice(&l.px[row * l.w..(row + 1) * l.w]);
        }
        let k = self.scale;
        Some(Sprite { x: l.x as f32 / k, y: l.y as f32 / k, pm })
    }

    /// Draws a picture taken with `take_layer`: turned by `angle` (radians, clockwise on screen) and scaled by `zoom`
    /// about the logical point (`px`, `py`), moved by (`dx`, `dy`), at `alpha`, filtered. Clipped like any drawing.
    /// Returns the logical bounds it can reach (for damage).
    #[allow(clippy::too_many_arguments)]
    pub fn sprite(&mut self, s: &Sprite, px: f32, py: f32, angle: f32, zoom: f32, dx: f32, dy: f32, alpha: f32) -> Rect {
        let k = self.scale;
        // Device transform: sprite pixels -> canvas pixels.
        let (sx, sy) = (s.x * k, s.y * k);
        let (cx, cy) = (px * k, py * k);
        let t = Transform::from_translate(sx - cx, sy - cy)
            .post_scale(zoom, zoom)
            .post_rotate(angle.to_degrees())
            .post_translate(cx + dx * k, cy + dy * k);
        let (w, h) = (s.pm.width() as f32, s.pm.height() as f32);
        let corners = [(0.0, 0.0), (w, 0.0), (0.0, h), (w, h)].map(|(x, y)| {
            let mut p = [tiny_skia::Point::from_xy(x, y)];
            t.map_points(&mut p);
            (p[0].x, p[0].y)
        });
        let x0 = corners.iter().map(|c| c.0).fold(f32::MAX, f32::min).floor() as i32 - 1;
        let y0 = corners.iter().map(|c| c.1).fold(f32::MAX, f32::min).floor() as i32 - 1;
        let x1 = corners.iter().map(|c| c.0).fold(f32::MIN, f32::max).ceil() as i32 + 1;
        let y1 = corners.iter().map(|c| c.1).fold(f32::MIN, f32::max).ceil() as i32 + 1;
        let bounds = Rect::new(x0 as f32 / k, y0 as f32 / k, (x1 - x0) as f32 / k, (y1 - y0) as f32 / k);
        let (cb0, cb1, cb2, cb3) = self.clip_bounds();
        let (bx0, by0, bx1, by1) = (x0.max(cb0), y0.max(cb1), x1.min(cb2), y1.min(cb3));
        if bx0 >= bx1 || by0 >= by1 || alpha <= 0.0 {
            return bounds;
        }
        // Drawn into a picture of the reachable box first, then blended through the clips.
        let Some(mut tmp) = Pixmap::new((bx1 - bx0) as u32, (by1 - by0) as u32) else { return bounds };
        let paint = tiny_skia::PixmapPaint { opacity: alpha.min(1.0), blend_mode: tiny_skia::BlendMode::SourceOver, quality: tiny_skia::FilterQuality::Bilinear };
        tmp.draw_pixmap(0, 0, s.pm.as_ref(), &paint, t.post_translate(-bx0 as f32, -by0 as f32), None);
        let tw = tmp.width() as usize;
        for i in 0..self.clip_count() {
            let (cx0, cy0, cx1, cy1) = self.clip_at(i);
            let (x0, x1) = (bx0.max(cx0), bx1.min(cx1));
            let (y0, y1) = (by0.max(cy0), by1.min(cy1));
            if x0 >= x1 || y0 >= y1 {
                continue;
            }
            self.mark(x0, y0, x1, y1);
            let src = tmp.pixels();
            let (data, stride, ox, oy, bgra) = self.surface_bytes_mut();
            for y in y0..y1 {
                let row = &mut data[((oy + y as isize) as usize * stride + ox + x0 as usize) * 4..((oy + y as isize) as usize * stride + ox + x1 as usize) * 4];
                for (ix, d) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let x = x0 + ix as i32;
                    let s = src[(y - by0) as usize * tw + (x - bx0) as usize];
                    let sa = u32::from(s.alpha());
                    if sa == 0 {
                        continue;
                    }
                    let inv = 255 - sa;
                    let ch = |sv: u8, dv: u8| (u32::from(sv) + (u32::from(dv) * inv + 127) / 255).min(255) as u8;
                    let a = ch(s.alpha(), d[3]);
                    let (sr, sg, sb) = if bgra { (s.blue(), s.green(), s.red()) } else { (s.red(), s.green(), s.blue()) };
                    *d = [ch(sr, d[0]).min(a), ch(sg, d[1]).min(a), ch(sb, d[2]).min(a), a];
                }
            }
        }
        bounds
    }
}

/// The pixels under a rect, kept by `Canvas::begin_layer` (device pixels, in the active surface's channel order).
pub struct Layer {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
    px: Vec<[u8; 4]>,
}

impl Layer {
    /// The layer's logical rect at scale `k`.
    pub fn rect(&self, k: f32) -> Rect {
        Rect::new(self.x as f32 / k, self.y as f32 / k, self.w as f32 / k, self.h as f32 / k)
    }
}

/// A picture taken from the frame by `Canvas::take_layer`: premultiplied pixels, and where it was (logical).
pub struct Sprite {
    pub x: f32,
    pub y: f32,
    pm: Pixmap,
}

impl Sprite {
    /// Logical size at scale `k`.
    pub fn size(&self, k: f32) -> (f32, f32) {
        (self.pm.width() as f32 / k, self.pm.height() as f32 / k)
    }
}

/// Lazy persistent 2nd-core worker for pixel-bandwidth-bound UI blits (`copy_region_to_xrgb_at`, `shift_pixels`,
/// `fill_grid`, `fill_u32_rect`). Exits automatically after 500 ms of UI inactivity so idle sessions keep 0 extra
/// threads and 0 extra stack pages.
mod par2 {
    use std::cell::UnsafeCell;
    use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
    use std::sync::{Condvar, Mutex, OnceLock};
    use std::time::Duration;

    const IDLE: u8 = 0;
    const READY: u8 = 1;
    const DONE: u8 = 2;

    struct Job {
        run: unsafe fn(*mut ()) -> bool,
        data: *mut (),
    }

    // SAFETY: Accessed exclusively while `Par2Pool::busy` is held, synchronized via `state` Acquire/Release handoff.
    unsafe impl Send for Job {}

    struct SleepState {
        alive: bool,
        sleeping: bool,
    }

    struct Par2Pool {
        busy: AtomicBool,
        state: AtomicU8,
        needs_wake: AtomicBool,
        panicked: AtomicBool,
        job: UnsafeCell<Option<Job>>,
        sleep_mu: Mutex<SleepState>,
        wake_cv: Condvar,
    }

    // SAFETY: `job` is guarded by `busy` + `state` Acquire/Release protocol.
    unsafe impl Sync for Par2Pool {}

    static POOL: OnceLock<Par2Pool> = OnceLock::new();

    fn pool() -> &'static Par2Pool {
        POOL.get_or_init(|| Par2Pool {
            busy: AtomicBool::new(false),
            state: AtomicU8::new(IDLE),
            needs_wake: AtomicBool::new(true),
            panicked: AtomicBool::new(false),
            job: UnsafeCell::new(None),
            sleep_mu: Mutex::new(SleepState { alive: false, sleeping: false }),
            wake_cv: Condvar::new(),
        })
    }

    pub fn has_multi_core() -> bool {
        static MULTI: OnceLock<bool> = OnceLock::new();
        *MULTI.get_or_init(|| std::thread::available_parallelism().map_or(false, |n| n.get() >= 2))
    }

    fn worker_loop(p: &'static Par2Pool) {
        loop {
            let mut ready = p.state.load(Ordering::Acquire) == READY;
            if !ready {
                for _ in 0..2048 {
                    std::hint::spin_loop();
                    if p.state.load(Ordering::Acquire) == READY {
                        ready = true;
                        break;
                    }
                }
            }
            if !ready {
                let Ok(mut s) = p.sleep_mu.lock() else { return };
                loop {
                    p.needs_wake.store(true, Ordering::SeqCst);
                    if p.state.load(Ordering::SeqCst) == READY {
                        p.needs_wake.store(false, Ordering::Release);
                        break;
                    }
                    s.sleeping = true;
                    let Ok((guard, res)) = p.wake_cv.wait_timeout(s, Duration::from_millis(500)) else {
                        return;
                    };
                    s = guard;
                    s.sleeping = false;
                    if p.state.load(Ordering::SeqCst) == READY {
                        p.needs_wake.store(false, Ordering::Release);
                        break;
                    }
                    if res.timed_out() {
                        s.alive = false;
                        // Keep `needs_wake == true` so the next caller respawns the worker cleanly.
                        return;
                    }
                }
            }
            // SAFETY: `state == READY` grants exclusive access to `job` until `state = DONE`.
            let job = unsafe { (*p.job.get()).take() };
            let panicked = match job {
                Some(j) => unsafe { (j.run)(j.data) },
                None => false,
            };
            p.panicked.store(panicked, Ordering::Relaxed);
            p.state.store(DONE, Ordering::Release);
        }
    }

    unsafe fn trampoline<F: FnOnce() + Send>(ptr: *mut ()) -> bool {
        // SAFETY: `ptr` points to `Option<F>` on the caller's stack, exclusively owned until `state = DONE`.
        let slot = unsafe { &mut *(ptr.cast::<Option<F>>()) };
        let Some(f) = slot.take() else { return false };
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).is_err()
    }

    struct WaitGuard<'a>(&'a Par2Pool);

    impl Drop for WaitGuard<'_> {
        fn drop(&mut self) {
            let mut spins = 0u32;
            while self.0.state.load(Ordering::Acquire) != DONE {
                if spins < 2048 {
                    std::hint::spin_loop();
                    spins += 1;
                } else {
                    std::thread::yield_now();
                }
            }
            self.0.state.store(IDLE, Ordering::Relaxed);
            let worker_panicked = self.0.panicked.swap(false, Ordering::Relaxed);
            self.0.busy.store(false, Ordering::Release);
            if worker_panicked && !std::thread::panicking() {
                panic!("os-ui par_2 worker panicked");
            }
        }
    }

    #[inline]
    pub fn par_2<F1, F2>(f1: F1, f2: F2)
    where
        F1: FnOnce(),
        F2: FnOnce() + Send,
    {
        if !has_multi_core() {
            f1();
            f2();
            return;
        }
        let p = pool();
        if p.busy.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
            f1();
            f2();
            return;
        }
        let mut f2_slot = Some(f2);
        // SAFETY: `busy` is held exclusively and `WaitGuard` guarantees the worker finishes before `f2_slot` drops.
        unsafe {
            *p.job.get() = Some(Job {
                run: trampoline::<F2>,
                data: (&mut f2_slot as *mut Option<F2>).cast::<()>(),
            });
        }
        p.panicked.store(false, Ordering::Relaxed);
        p.state.store(READY, Ordering::SeqCst);
        if p.needs_wake.load(Ordering::SeqCst) {
            let mut s = p.sleep_mu.lock().unwrap_or_else(|e| e.into_inner());
            if !s.alive {
                s.alive = true;
                s.sleeping = false;
                p.needs_wake.store(false, Ordering::Release);
                drop(s);
                let worker_stack = if cfg!(debug_assertions) { 1024 * 1024 } else { 512 * 1024 };
                if std::thread::Builder::new()
                    .name("ui-worker".into())
                    .stack_size(worker_stack)
                    .spawn(move || worker_loop(p))
                    .is_err()
                {
                    let mut s = p.sleep_mu.lock().unwrap_or_else(|e| e.into_inner());
                    s.alive = false;
                    p.needs_wake.store(true, Ordering::SeqCst);
                    drop(s);
                    p.state.store(IDLE, Ordering::Relaxed);
                    // SAFETY: Worker was not spawned, so we retain exclusive access to `job`.
                    unsafe { (*p.job.get()).take() };
                    p.busy.store(false, Ordering::Release);
                    f1();
                    if let Some(f) = f2_slot.take() {
                        f();
                    }
                    return;
                }
            } else {
                p.needs_wake.store(false, Ordering::Release);
                if s.sleeping {
                    p.wake_cv.notify_one();
                }
                drop(s);
            }
        }
        let _guard = WaitGuard(p);
        f1();
    }

    /// Runs `f` on the persistent `par_2` worker thread if it is currently alive, without spawning a thread.
    pub fn run_on_worker_if_alive<F: FnOnce() + Send>(f: F) {
        if !has_multi_core() {
            return;
        }
        let Some(p) = POOL.get() else { return };
        if p.busy.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
            return;
        }
        let s = p.sleep_mu.lock().unwrap_or_else(|e| e.into_inner());
        if !s.alive {
            drop(s);
            p.busy.store(false, Ordering::Release);
            return;
        }
        let mut f_slot = Some(f);
        // SAFETY: `busy` is held exclusively and `WaitGuard` joins before `f_slot` drops.
        unsafe {
            *p.job.get() = Some(Job {
                run: trampoline::<F>,
                data: (&mut f_slot as *mut Option<F>).cast::<()>(),
            });
        }
        p.panicked.store(false, Ordering::Relaxed);
        p.state.store(READY, Ordering::SeqCst);
        p.needs_wake.store(false, Ordering::Release);
        if s.sleeping {
            p.wake_cv.notify_one();
        }
        drop(s);
        let _guard = WaitGuard(p);
    }
}

thread_local! {
    static WORKER_CANVAS: std::cell::RefCell<Option<Canvas>> = const { std::cell::RefCell::new(None) };
}

pub use par2::{has_multi_core, par_2, run_on_worker_if_alive};

#[inline]
fn rgba_to_xrgb_slice(src: &[u32], dst: &mut [u32]) {
    #[cfg(target_arch = "x86_64")]
    if std::is_x86_feature_detected!("avx2") {
        // SAFETY: AVX2 feature detected above.
        unsafe {
            rgba_to_xrgb_avx2(src, dst);
        }
        return;
    }
    #[cfg(target_arch = "aarch64")]
    {
        // SAFETY: NEON is baseline on aarch64.
        unsafe {
            rgba_to_xrgb_neon(src, dst);
        }
        return;
    }
    #[cfg(not(target_arch = "aarch64"))]
    {
        for (o, &v) in dst.iter_mut().zip(src) {
            *o = ((v & 0xff) << 16) | (v & 0xff00) | ((v >> 16) & 0xff);
        }
    }
}

#[cfg(target_arch = "aarch64")]
unsafe fn rgba_to_xrgb_neon(src: &[u32], dst: &mut [u32]) {
    use std::arch::aarch64::*;
    let n = src.len().min(dst.len());
    let sp = src.as_ptr().cast::<u8>();
    let dp = dst.as_mut_ptr().cast::<u8>();
    let idx: [u8; 16] = [2, 1, 0, 255, 6, 5, 4, 255, 10, 9, 8, 255, 14, 13, 12, 255];
    let mut i = 0usize;
    unsafe {
        let mask = vld1q_u8(idx.as_ptr());
        while i + 16 <= n {
            let off = i * 4;
            let v0 = vld1q_u8(sp.add(off));
            let v1 = vld1q_u8(sp.add(off + 16));
            let v2 = vld1q_u8(sp.add(off + 32));
            let v3 = vld1q_u8(sp.add(off + 48));
            vst1q_u8(dp.add(off), vqtbl1q_u8(v0, mask));
            vst1q_u8(dp.add(off + 16), vqtbl1q_u8(v1, mask));
            vst1q_u8(dp.add(off + 32), vqtbl1q_u8(v2, mask));
            vst1q_u8(dp.add(off + 48), vqtbl1q_u8(v3, mask));
            i += 16;
        }
        while i + 4 <= n {
            let off = i * 4;
            let v = vld1q_u8(sp.add(off));
            vst1q_u8(dp.add(off), vqtbl1q_u8(v, mask));
            i += 4;
        }
    }
    while i < n {
        let v = src[i];
        dst[i] = ((v & 0xff) << 16) | (v & 0xff00) | ((v >> 16) & 0xff);
        i += 1;
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn rgba_to_xrgb_avx2(src: &[u32], dst: &mut [u32]) {
    use std::arch::x86_64::*;
    let n = src.len().min(dst.len());
    let mask = _mm256_setr_epi8(
        2, 1, 0, -1, 6, 5, 4, -1, 10, 9, 8, -1, 14, 13, 12, -1,
        2, 1, 0, -1, 6, 5, 4, -1, 10, 9, 8, -1, 14, 13, 12, -1,
    );
    let sp = src.as_ptr();
    let dp = dst.as_mut_ptr();
    let mut i = 0;
    while i + 32 <= n {
        unsafe {
            let v0 = _mm256_loadu_si256(sp.add(i).cast::<__m256i>());
            let v1 = _mm256_loadu_si256(sp.add(i + 8).cast::<__m256i>());
            let v2 = _mm256_loadu_si256(sp.add(i + 16).cast::<__m256i>());
            let v3 = _mm256_loadu_si256(sp.add(i + 24).cast::<__m256i>());
            _mm256_storeu_si256(dp.add(i).cast::<__m256i>(), _mm256_shuffle_epi8(v0, mask));
            _mm256_storeu_si256(dp.add(i + 8).cast::<__m256i>(), _mm256_shuffle_epi8(v1, mask));
            _mm256_storeu_si256(dp.add(i + 16).cast::<__m256i>(), _mm256_shuffle_epi8(v2, mask));
            _mm256_storeu_si256(dp.add(i + 24).cast::<__m256i>(), _mm256_shuffle_epi8(v3, mask));
        }
        i += 32;
    }
    while i + 8 <= n {
        unsafe {
            let v = _mm256_loadu_si256(sp.add(i).cast::<__m256i>());
            _mm256_storeu_si256(dp.add(i).cast::<__m256i>(), _mm256_shuffle_epi8(v, mask));
        }
        i += 8;
    }
    while i < n {
        let v = src[i];
        dst[i] = ((v & 0xff) << 16) | (v & 0xff00) | ((v >> 16) & 0xff);
        i += 1;
    }
}

/// Inline baseline-SSE2 fill for small slices (avoids dynamic AVX2 dispatch and `vzeroupper` stalls).
#[inline(always)]
fn fill_u32_small(dst: &mut [u32], v: u32) {
    let n = dst.len();
    #[cfg(target_arch = "x86_64")]
    if n >= 4 {
        use std::arch::x86_64::*;
        let p = dst.as_mut_ptr();
        // SAFETY: SSE2 is baseline on x86_64 and `n >= 4`.
        unsafe {
            let vec = _mm_set1_epi32(v as i32);
            let mut i = 0usize;
            while i + 16 <= n {
                _mm_storeu_si128(p.add(i).cast::<__m128i>(), vec);
                _mm_storeu_si128(p.add(i + 4).cast::<__m128i>(), vec);
                _mm_storeu_si128(p.add(i + 8).cast::<__m128i>(), vec);
                _mm_storeu_si128(p.add(i + 12).cast::<__m128i>(), vec);
                i += 16;
            }
            while i + 4 <= n {
                _mm_storeu_si128(p.add(i).cast::<__m128i>(), vec);
                i += 4;
            }
            if i < n {
                _mm_storeu_si128(p.add(n - 4).cast::<__m128i>(), vec);
            }
        }
        return;
    }
    for p in dst {
        *p = v;
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn fill_u32_avx2(dst: &mut [u32], v: u32) {
    use std::arch::x86_64::*;
    let n = dst.len();
    let p = dst.as_mut_ptr();
    let vec = _mm256_set1_epi32(v as i32);
    let mut i = 0usize;
    if n >= 8 {
        let lead = (8 - (((p as usize) >> 2) & 7)) & 7;
        if lead != 0 {
            unsafe {
                _mm256_storeu_si256(p.cast::<__m256i>(), vec);
            }
            i = lead;
        }
        while i + 32 <= n {
            unsafe {
                _mm256_store_si256(p.add(i).cast::<__m256i>(), vec);
                _mm256_store_si256(p.add(i + 8).cast::<__m256i>(), vec);
                _mm256_store_si256(p.add(i + 16).cast::<__m256i>(), vec);
                _mm256_store_si256(p.add(i + 24).cast::<__m256i>(), vec);
            }
            i += 32;
        }
        while i + 8 <= n {
            unsafe {
                _mm256_store_si256(p.add(i).cast::<__m256i>(), vec);
            }
            i += 8;
        }
        if i < n {
            unsafe {
                _mm256_storeu_si256(p.add(n - 8).cast::<__m256i>(), vec);
            }
        }
        return;
    }
    while i < n {
        unsafe {
            *p.add(i) = v;
        }
        i += 1;
    }
}

/// Fills a 2D pixel rectangle with `v` using a single SIMD dispatch outside the row loop (2-core parallel when large).
#[inline]
fn fill_u32_rect(px: &mut [u32], stride: usize, oy: isize, x_off: usize, y0: i32, y1: i32, w: usize, v: u32) {
    if y0 >= y1 || w == 0 {
        return;
    }
    let rows = (y1 - y0) as usize;
    if rows * w >= 180_000 && rows >= 16 {
        let mid = rows / 2;
        let split = (oy + y0 as isize + mid as isize) as usize * stride;
        if split <= px.len() {
            let (px_lo, px_hi) = px.split_at_mut(split);
            let mid_y = y0 + mid as i32;
            par_2(
                || fill_u32_rect_seq(px_lo, stride, oy, x_off, y0, mid_y, w, v),
                || fill_u32_rect_seq(px_hi, stride, 0, x_off, 0, (rows - mid) as i32, w, v),
            );
            return;
        }
    }
    fill_u32_rect_seq(px, stride, oy, x_off, y0, y1, w, v);
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn fill_u32_rect_avx2(px: &mut [u32], stride: usize, start: usize, rows: usize, w: usize, v: u32) {
    use std::arch::x86_64::*;
    let base = px.as_mut_ptr();
    let vec = _mm256_set1_epi32(v as i32);
    if w == stride {
        let n = rows * stride;
        let p = unsafe { base.add(start) };
        let lead = (8 - (((p as usize) >> 2) & 7)) & 7;
        let mut i = 0usize;
        if lead != 0 && n >= 8 {
            unsafe {
                _mm256_storeu_si256(p.cast::<__m256i>(), vec);
            }
            i = lead;
        }
        while i + 32 <= n {
            unsafe {
                _mm256_store_si256(p.add(i).cast::<__m256i>(), vec);
                _mm256_store_si256(p.add(i + 8).cast::<__m256i>(), vec);
                _mm256_store_si256(p.add(i + 16).cast::<__m256i>(), vec);
                _mm256_store_si256(p.add(i + 24).cast::<__m256i>(), vec);
            }
            i += 32;
        }
        while i + 8 <= n {
            unsafe {
                _mm256_store_si256(p.add(i).cast::<__m256i>(), vec);
            }
            i += 8;
        }
        if i < n {
            if n >= 8 {
                unsafe {
                    _mm256_storeu_si256(p.add(n - 8).cast::<__m256i>(), vec);
                }
            } else {
                while i < n {
                    unsafe {
                        *p.add(i) = v;
                    }
                    i += 1;
                }
            }
        }
        return;
    }
    let mut idx = start;
    for _ in 0..rows {
        let p = unsafe { base.add(idx) };
        let lead = (8 - (((p as usize) >> 2) & 7)) & 7;
        let mut i = 0usize;
        if lead != 0 {
            unsafe {
                _mm256_storeu_si256(p.cast::<__m256i>(), vec);
            }
            i = lead;
        }
        while i + 32 <= w {
            unsafe {
                _mm256_store_si256(p.add(i).cast::<__m256i>(), vec);
                _mm256_store_si256(p.add(i + 8).cast::<__m256i>(), vec);
                _mm256_store_si256(p.add(i + 16).cast::<__m256i>(), vec);
                _mm256_store_si256(p.add(i + 24).cast::<__m256i>(), vec);
            }
            i += 32;
        }
        while i + 8 <= w {
            unsafe {
                _mm256_store_si256(p.add(i).cast::<__m256i>(), vec);
            }
            i += 8;
        }
        if i < w {
            unsafe {
                _mm256_storeu_si256(p.add(w - 8).cast::<__m256i>(), vec);
            }
        }
        idx += stride;
    }
}

#[inline]
fn fill_u32_rect_seq(px: &mut [u32], stride: usize, oy: isize, x_off: usize, y0: i32, y1: i32, w: usize, v: u32) {
    if y0 >= y1 || w == 0 {
        return;
    }
    let rows = (y1 - y0) as usize;
    let start = (oy + y0 as isize) as usize * stride + x_off;
    let last_end = start + (rows - 1) * stride + w;
    if last_end <= px.len() {
        if w == 1 {
            // SAFETY: `start + (rows - 1) * stride < px.len()`.
            unsafe {
                let mut p = px.as_mut_ptr().add(start);
                for _ in 0..rows {
                    *p = v;
                    p = p.wrapping_add(stride);
                }
            }
            return;
        }
        if w == 2 {
            let pair = u64::from(v) | (u64::from(v) << 32);
            // SAFETY: `start + (rows - 1) * stride + 2 <= px.len()`.
            unsafe {
                let mut p = px.as_mut_ptr().add(start);
                for _ in 0..rows {
                    std::ptr::write_unaligned(p.cast::<u64>(), pair);
                    p = p.wrapping_add(stride);
                }
            }
            return;
        }
        if w == 3 {
            let pair = u64::from(v) | (u64::from(v) << 32);
            // SAFETY: `start + (rows - 1) * stride + 3 <= px.len()`.
            unsafe {
                let mut p = px.as_mut_ptr().add(start);
                for _ in 0..rows {
                    std::ptr::write_unaligned(p.cast::<u64>(), pair);
                    *p.add(2) = v;
                    p = p.wrapping_add(stride);
                }
            }
            return;
        }
        #[cfg(target_arch = "x86_64")]
        {
            if (w > 64 || (w >= 16 && w * rows >= 256)) && std::is_x86_feature_detected!("avx2") {
                // SAFETY: AVX2 detected above, `w >= 16`, and `[start + r*stride .. +w]` is verified in bounds for all `r < rows`.
                unsafe {
                    fill_u32_rect_avx2(px, stride, start, rows, w, v);
                }
                return;
            }
            use std::arch::x86_64::*;
            // SAFETY: SSE2 is baseline on x86_64, `w >= 4`, and `[start + r*stride .. +w]` is verified in bounds.
            unsafe {
                let mut p = px.as_mut_ptr().add(start);
                let vec = _mm_set1_epi32(v as i32);
                if w <= 8 {
                    let tail = w - 4;
                    for _ in 0..rows {
                        _mm_storeu_si128(p.cast::<__m128i>(), vec);
                        _mm_storeu_si128(p.add(tail).cast::<__m128i>(), vec);
                        p = p.wrapping_add(stride);
                    }
                } else if w <= 16 {
                    let tail = w - 4;
                    for _ in 0..rows {
                        _mm_storeu_si128(p.cast::<__m128i>(), vec);
                        _mm_storeu_si128(p.add(4).cast::<__m128i>(), vec);
                        if w > 12 {
                            _mm_storeu_si128(p.add(8).cast::<__m128i>(), vec);
                        }
                        _mm_storeu_si128(p.add(tail).cast::<__m128i>(), vec);
                        p = p.wrapping_add(stride);
                    }
                } else {
                    for _ in 0..rows {
                        let mut i = 0usize;
                        while i + 16 <= w {
                            _mm_storeu_si128(p.add(i).cast::<__m128i>(), vec);
                            _mm_storeu_si128(p.add(i + 4).cast::<__m128i>(), vec);
                            _mm_storeu_si128(p.add(i + 8).cast::<__m128i>(), vec);
                            _mm_storeu_si128(p.add(i + 12).cast::<__m128i>(), vec);
                            i += 16;
                        }
                        while i + 4 <= w {
                            _mm_storeu_si128(p.add(i).cast::<__m128i>(), vec);
                            i += 4;
                        }
                        if i < w {
                            _mm_storeu_si128(p.add(w - 4).cast::<__m128i>(), vec);
                        }
                        p = p.wrapping_add(stride);
                    }
                }
            }
            return;
        }
    }
    if w == stride {
        px[start..start + rows * stride].fill(v);
        return;
    }
    let mut idx = start;
    for _ in 0..rows {
        px[idx..idx + w].fill(v);
        idx += stride;
    }
}

/// Blits one vertical slice (`y0..y1`, destination offset `y - y_bias`) of precomputed grid templates and post-bands.
#[allow(clippy::too_many_arguments)]
fn blit_grid_slice(
    px: &mut [u32],
    stride: usize,
    off_y: isize,
    x_off: usize,
    sx: usize,
    w: usize,
    y0: i32,
    y1: i32,
    y_bias: i32,
    snapped_bands: &[(i32, i32, usize)],
    templates: &[(Color, Vec<u32>)],
    snapped_post: &[(i32, i32, PostBandKind)],
    post_templates: &[(Color, Vec<u32>)],
) {
    let emit_post = |px: &mut [u32], by0: i32, by1: i32, kind: PostBandKind| {
        let (ry0, ry1) = (by0.max(y0), by1.min(y1));
        if ry0 >= ry1 {
            return;
        }
        match kind {
            PostBandKind::Solid(v) => fill_u32_rect_seq(px, stride, off_y, x_off, ry0 - y_bias, ry1 - y_bias, w, v),
            PostBandKind::Template(i) => {
                let src_row = &post_templates[i].1[sx..sx + w];
                copy_row_repeated(px, stride, off_y, x_off, ry0 - y_bias, ry1 - y_bias, src_row);
            }
            PostBandKind::Blend(c) => {
                for y in (ry0 - y_bias)..(ry1 - y_bias) {
                    let at = (off_y + y as isize) as usize * stride + x_off;
                    blend_row(&mut px[at..at + w], c);
                }
            }
        }
    };
    // Single top-to-bottom cache-hot sweep when bands are non-overlapping ascending (playlist & piano roll):
    // emit each post-band as soon as all bands that could touch it have been blitted.
    if !snapped_post.is_empty() && snapped_bands.windows(2).all(|pair| pair[0].1 <= pair[1].0) {
        let mut pi = 0usize;
        for &(by0, by1, tmpl_idx) in snapped_bands {
            while pi < snapped_post.len() && snapped_post[pi].1 <= by0 {
                let (py0, py1, kind) = snapped_post[pi];
                emit_post(px, py0, py1, kind);
                pi += 1;
            }
            let (ry0, ry1) = (by0.max(y0), by1.min(y1));
            if ry0 >= ry1 {
                continue;
            }
            let src_row = &templates[tmpl_idx].1[sx..sx + w];
            copy_row_repeated(px, stride, off_y, x_off, ry0 - y_bias, ry1 - y_bias, src_row);
        }
        while pi < snapped_post.len() {
            let (py0, py1, kind) = snapped_post[pi];
            emit_post(px, py0, py1, kind);
            pi += 1;
        }
        return;
    }
    for &(by0, by1, tmpl_idx) in snapped_bands {
        let (ry0, ry1) = (by0.max(y0), by1.min(y1));
        if ry0 >= ry1 {
            continue;
        }
        let src_row = &templates[tmpl_idx].1[sx..sx + w];
        copy_row_repeated(px, stride, off_y, x_off, ry0 - y_bias, ry1 - y_bias, src_row);
    }
    for &(by0, by1, kind) in snapped_post {
        emit_post(px, by0, by1, kind);
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn copy_row_repeated_avx2(px: &mut [u32], stride: usize, oy: isize, x_off: usize, y0: i32, y1: i32, src_row: &[u32]) {
    use std::arch::x86_64::*;
    let w = src_row.len();
    let src = src_row.as_ptr();
    let base = px.as_mut_ptr();
    let mut idx = (oy + y0 as isize) as usize * stride + x_off;
    for _ in y0..y1 {
        let dst = unsafe { base.add(idx) };
        let lead = (8 - (((dst as usize) >> 2) & 7)) & 7;
        let mut i = 0usize;
        if lead != 0 {
            unsafe {
                let v = _mm256_loadu_si256(src.cast::<__m256i>());
                _mm256_storeu_si256(dst.cast::<__m256i>(), v);
            }
            i = lead;
        }
        while i + 32 <= w {
            unsafe {
                let v0 = _mm256_loadu_si256(src.add(i).cast::<__m256i>());
                let v1 = _mm256_loadu_si256(src.add(i + 8).cast::<__m256i>());
                let v2 = _mm256_loadu_si256(src.add(i + 16).cast::<__m256i>());
                let v3 = _mm256_loadu_si256(src.add(i + 24).cast::<__m256i>());
                _mm256_store_si256(dst.add(i).cast::<__m256i>(), v0);
                _mm256_store_si256(dst.add(i + 8).cast::<__m256i>(), v1);
                _mm256_store_si256(dst.add(i + 16).cast::<__m256i>(), v2);
                _mm256_store_si256(dst.add(i + 24).cast::<__m256i>(), v3);
            }
            i += 32;
        }
        while i + 8 <= w {
            unsafe {
                let v = _mm256_loadu_si256(src.add(i).cast::<__m256i>());
                _mm256_store_si256(dst.add(i).cast::<__m256i>(), v);
            }
            i += 8;
        }
        if i < w {
            unsafe {
                let v = _mm256_loadu_si256(src.add(w - 8).cast::<__m256i>());
                _mm256_storeu_si256(dst.add(w - 8).cast::<__m256i>(), v);
            }
        }
        idx += stride;
    }
}

/// Blits an L1-hot single scanline `src_row` across `y0..y1`.
#[inline]
fn copy_row_repeated(px: &mut [u32], stride: usize, oy: isize, x_off: usize, y0: i32, y1: i32, src_row: &[u32]) {
    let w = src_row.len();
    if y0 >= y1 || w == 0 {
        return;
    }
    let last_end = (oy + (y1 - 1) as isize) as usize * stride + x_off + w;
    if last_end <= px.len() {
        // Wide scanlines (e.g. playlist grid rows): libc `memcpy` uses ERMS `rep movsb` / fast-short-rep-movsb
        // (~19 GB/s on x86_64, ~12-14% faster than manual AVX2 stores) and optimal SIMD on macOS/Windows/ARM64.
        if w >= 64 {
            let src = src_row.as_ptr();
            let base = px.as_mut_ptr();
            let mut idx = (oy + y0 as isize) as usize * stride + x_off;
            // SAFETY: `[idx..idx+w]` is in bounds for all `y in y0..y1` (verified via `last_end <= px.len()`) and
            // `src_row` is borrowed immutably separately from `px`, so regions never overlap.
            unsafe {
                for _ in y0..y1 {
                    std::ptr::copy_nonoverlapping(src, base.add(idx), w);
                    idx += stride;
                }
            }
            return;
        }
        #[cfg(target_arch = "x86_64")]
        {
            let rows = (y1 - y0) as usize;
            if w >= 8 && w * rows >= 512 && std::is_x86_feature_detected!("avx2") {
                // SAFETY: AVX2 detected above, `w >= 8`, and `[idx..idx+w]` is in bounds for all `y in y0..y1`.
                unsafe {
                    copy_row_repeated_avx2(px, stride, oy, x_off, y0, y1, src_row);
                }
                return;
            }
            if w >= 4 {
                use std::arch::x86_64::*;
                // SAFETY: SSE2 is baseline on x86_64, `w >= 4`, and `[idx..idx+w]` is verified in bounds.
                unsafe {
                    let src = src_row.as_ptr();
                    let base = px.as_mut_ptr();
                    let mut idx = (oy + y0 as isize) as usize * stride + x_off;
                    for _ in y0..y1 {
                        let dst = base.add(idx);
                        let mut i = 0usize;
                        while i + 16 <= w {
                            let v0 = _mm_loadu_si128(src.add(i).cast::<__m128i>());
                            let v1 = _mm_loadu_si128(src.add(i + 4).cast::<__m128i>());
                            let v2 = _mm_loadu_si128(src.add(i + 8).cast::<__m128i>());
                            let v3 = _mm_loadu_si128(src.add(i + 12).cast::<__m128i>());
                            _mm_storeu_si128(dst.add(i).cast::<__m128i>(), v0);
                            _mm_storeu_si128(dst.add(i + 4).cast::<__m128i>(), v1);
                            _mm_storeu_si128(dst.add(i + 8).cast::<__m128i>(), v2);
                            _mm_storeu_si128(dst.add(i + 12).cast::<__m128i>(), v3);
                            i += 16;
                        }
                        while i + 4 <= w {
                            let v = _mm_loadu_si128(src.add(i).cast::<__m128i>());
                            _mm_storeu_si128(dst.add(i).cast::<__m128i>(), v);
                            i += 4;
                        }
                        if i < w {
                            let v = _mm_loadu_si128(src.add(w - 4).cast::<__m128i>());
                            _mm_storeu_si128(dst.add(w - 4).cast::<__m128i>(), v);
                        }
                        idx += stride;
                    }
                }
                return;
            }
        }
    }
    let mut idx = (oy + y0 as isize) as usize * stride + x_off;
    for _ in y0..y1 {
        px[idx..idx + w].copy_from_slice(src_row);
        idx += stride;
    }
}

#[inline]
fn fill_u32_fast(dst: &mut [u32], v: u32) {
    #[cfg(target_arch = "x86_64")]
    {
        if dst.len() <= 64 {
            fill_u32_small(dst, v);
            return;
        }
        if std::is_x86_feature_detected!("avx2") {
            // SAFETY: AVX2 feature detected above and `dst.len() > 64`.
            unsafe {
                fill_u32_avx2(dst, v);
            }
            return;
        }
        fill_u32_small(dst, v);
        return;
    }
    #[cfg(not(target_arch = "x86_64"))]
    dst.fill(v);
}

/// Inline ties-away-from-zero round to `i32` (bit-exact to `x.round() as i32` for finite UI coordinates, without glibc `roundf@PLT`).
#[inline(always)]
fn fast_round_i32(x: f32) -> i32 {
    let d = f64::from(x);
    (d + 0.5_f64.copysign(d)) as i32
}

/// Inline floor to `i32` (bit-exact to `x.floor() as i32` for all finite `f32`, without glibc `floorf@PLT`).
#[inline(always)]
fn fast_floor_i32(x: f32) -> i32 {
    if x.abs() < 8_388_608.0 {
        let i = x as i32;
        i - i32::from((i as f32) > x)
    } else {
        x.floor() as i32
    }
}

/// Inline ceil to `i32` (bit-exact to `x.ceil() as i32` for all finite `f32`, without glibc `ceilf@PLT`).
#[inline(always)]
fn fast_ceil_i32(x: f32) -> i32 {
    if x.abs() < 8_388_608.0 {
        let i = x as i32;
        i + i32::from((i as f32) < x)
    } else {
        x.ceil() as i32
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn blend_row_avx2(row: &mut [u32], pr: u32, pg: u32, pb: u32, sa: u32, inv: u32) -> usize {
    use std::arch::x86_64::*;
    let n = row.len();
    let p = row.as_mut_ptr();
    let mut i = 0;
    unsafe {
        let (r, g, b, a) = (pr as i16, pg as i16, pb as i16, (255 * sa) as u16 as i16);
        let src = _mm256_setr_epi16(r, g, b, a, r, g, b, a, r, g, b, a, r, g, b, a);
        let invv = _mm256_set1_epi16(inv as i16);
        let magic = _mm256_set1_epi16(0x8081u16 as i16);
        let zero = _mm256_setzero_si256();
        while i + 8 <= n {
            let ptr = p.add(i).cast::<__m256i>();
            let d = _mm256_loadu_si256(ptr);
            let lo = _mm256_add_epi16(_mm256_mullo_epi16(_mm256_unpacklo_epi8(d, zero), invv), src);
            let hi = _mm256_add_epi16(_mm256_mullo_epi16(_mm256_unpackhi_epi8(d, zero), invv), src);
            let lo = _mm256_srli_epi16(_mm256_mulhi_epu16(lo, magic), 7);
            let hi = _mm256_srli_epi16(_mm256_mulhi_epu16(hi, magic), 7);
            _mm256_storeu_si256(ptr, _mm256_packus_epi16(lo, hi));
            i += 8;
        }
    }
    i
}

/// Blend `c` (straight alpha) over a row of pixels: `(c * a + d * (255 - a)) / 255` per channel, truncated, alpha
/// included (a cleared layer isn't opaque).
/// `x / 255 == (x * 0x8081) >> 23` for every x up to 255 * 255; 8 pixels at a time with AVX2, 4 with SSE2.
fn blend_row(row: &mut [u32], c: Color) {
    let sa = u32::from(c.a);
    let inv = 255 - sa;
    let (pr, pg, pb) = (u32::from(c.r) * sa, u32::from(c.g) * sa, u32::from(c.b) * sa);
    #[cfg(target_arch = "x86_64")]
    let row = {
        let mut slice = row;
        if slice.len() >= 8 && std::is_x86_feature_detected!("avx2") {
            // SAFETY: AVX2 detected above.
            let done = unsafe { blend_row_avx2(slice, pr, pg, pb, sa, inv) };
            slice = &mut slice[done..];
        }
        use std::arch::x86_64::*;
        let (chunks, rest) = slice.as_chunks_mut::<4>();
        // SAFETY: SSE2 is always available on x86-64; the loads and stores are unaligned and stay inside the chunk.
        unsafe {
            let (r, g, b, a) = (pr as i16, pg as i16, pb as i16, (255 * sa) as u16 as i16);
            let src = _mm_setr_epi16(r, g, b, a, r, g, b, a);
            let invv = _mm_set1_epi16(inv as i16);
            let magic = _mm_set1_epi16(0x8081u16 as i16);
            let zero = _mm_setzero_si128();
            for ch in chunks {
                let p = ch.as_mut_ptr().cast::<__m128i>();
                let d = _mm_loadu_si128(p);
                // Bytes to 16-bit lanes (two pixels per register); d * inv + src stays within 255 * 255.
                let lo = _mm_add_epi16(_mm_mullo_epi16(_mm_unpacklo_epi8(d, zero), invv), src);
                let hi = _mm_add_epi16(_mm_mullo_epi16(_mm_unpackhi_epi8(d, zero), invv), src);
                let lo = _mm_srli_epi16(_mm_mulhi_epu16(lo, magic), 7);
                let hi = _mm_srli_epi16(_mm_mulhi_epu16(hi, magic), 7);
                _mm_storeu_si128(p, _mm_packus_epi16(lo, hi));
            }
        }
        rest
    };
    let div = |x: u32| (x * 0x8081) >> 23;
    for p in row {
        let [r, g, b, a] = p.to_ne_bytes();
        *p = u32::from_ne_bytes([div(pr + u32::from(r) * inv) as u8, div(pg + u32::from(g) * inv) as u8, div(pb + u32::from(b) * inv) as u8, div(255 * sa + u32::from(a) * inv) as u8]);
    }
}

/// `path`'s verbs with new points given in 1/64 device pixels.
fn rebuild_path(path: &tiny_skia::Path, pts: &[(i32, i32)]) -> Option<tiny_skia::Path> {
    use tiny_skia::PathSegment;
    let mut it = pts.iter().map(|&(x, y)| (x as f32 / 64.0, y as f32 / 64.0));
    let mut pb = PathBuilder::new();
    // Segments come in point order: one point per move / line, two per quad, three per cubic.
    for seg in path.segments() {
        match seg {
            PathSegment::MoveTo(_) => {
                let (x, y) = it.next()?;
                pb.move_to(x, y);
            }
            PathSegment::LineTo(_) => {
                let (x, y) = it.next()?;
                pb.line_to(x, y);
            }
            PathSegment::QuadTo(..) => {
                let ((x1, y1), (x, y)) = (it.next()?, it.next()?);
                pb.quad_to(x1, y1, x, y);
            }
            PathSegment::CubicTo(..) => {
                let ((x1, y1), (x2, y2), (x, y)) = (it.next()?, it.next()?, it.next()?);
                pb.cubic_to(x1, y1, x2, y2, x, y);
            }
            PathSegment::Close => pb.close(),
        }
    }
    pb.finish()
}

/// Blend `c` over a row of pixels through per-pixel coverage `cov`: with `al = (cov * a + 127) / 255`, each channel
/// becomes `(c * al + d * (255 - al) + 127) / 255`, and alpha as if `c` were 255 (a cleared layer isn't opaque). Four
/// pixels at a time with SSE2 (x86-64 baseline); the
/// division is `(x * 0x8081) >> 23`, exact for every 16-bit x.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn blend_cov_row_avx2(row: &mut [[u8; 4]], cov: &[u8], c: Color) -> usize {
    use std::arch::x86_64::*;
    let n = row.len().min(cov.len()) & !7;
    if n == 0 {
        return 0;
    }
    let (r, g, b) = (i16::from(c.r), i16::from(c.g), i16::from(c.b));
    let src = _mm256_setr_epi16(r, g, b, 255, r, g, b, 255, r, g, b, 255, r, g, b, 255);
    let ca_v = _mm256_set1_epi16(c.a.into());
    let full = _mm256_set1_epi16(255);
    let half = _mm256_set1_epi16(127);
    let magic = _mm256_set1_epi16(0x8081u16 as i16);
    let zero = _mm256_setzero_si256();
    let opaque = c.a == 255;
    let solid = _mm256_set1_epi32(i32::from_ne_bytes([c.r, c.g, c.b, 255]));
    let rp = row.as_mut_ptr();
    let cp = cov.as_ptr();
    let mut i = 0usize;
    while i < n {
        let cw = unsafe { std::ptr::read_unaligned(cp.add(i).cast::<u64>()) };
        if cw == 0 {
            i += 8;
            continue;
        }
        let p = unsafe { rp.add(i).cast::<__m256i>() };
        if opaque && cw == u64::MAX {
            unsafe { _mm256_storeu_si256(p, solid) };
            i += 8;
            continue;
        }
        // Load 8 coverage bytes into 8×u16 lanes in the lower 128-bit half, then expand each to 4×u16.
        let cv8 = _mm_cvtsi64_si128(cw as i64);
        let cv16 = _mm_unpacklo_epi8(cv8, _mm_setzero_si128());
        let al128 = if opaque {
            cv16
        } else {
            let ca128 = _mm256_castsi256_si128(ca_v);
            let h128 = _mm256_castsi256_si128(half);
            let m128 = _mm256_castsi256_si128(magic);
            _mm_srli_epi16(_mm_mulhi_epu16(_mm_add_epi16(_mm_mullo_epi16(cv16, ca128), h128), m128), 7)
        };
        // Pixels 0..3 -> lower 128-bit lane of each 256-bit pair; pixels 4..7 -> upper 128-bit lane.
        // Because `_mm256_unpacklo_epi8` pairs lane0:[p0,p1] with lane1:[p4,p5], and `unpackhi` pairs [p2,p3] with [p6,p7]:
        let lo_p = _mm_unpacklo_epi16(al128, al128); // [a0,a0,a1,a1, a2,a2,a3,a3]
        let hi_p = _mm_unpackhi_epi16(al128, al128); // [a4,a4,a5,a5, a6,a6,a7,a7]
        let a_01 = _mm_unpacklo_epi32(lo_p, lo_p); // p0,p1
        let a_23 = _mm_unpackhi_epi32(lo_p, lo_p); // p2,p3
        let a_45 = _mm_unpacklo_epi32(hi_p, hi_p); // p4,p5
        let a_67 = _mm_unpackhi_epi32(hi_p, hi_p); // p6,p7
        let alo = _mm256_set_m128i(a_45, a_01);
        let ahi = _mm256_set_m128i(a_67, a_23);
        let d = unsafe { _mm256_loadu_si256(p) };
        let mix = |d16: __m256i, a: __m256i| {
            let x = _mm256_add_epi16(_mm256_add_epi16(_mm256_mullo_epi16(src, a), _mm256_mullo_epi16(d16, _mm256_sub_epi16(full, a))), half);
            _mm256_srli_epi16(_mm256_mulhi_epu16(x, magic), 7)
        };
        let lo = mix(_mm256_unpacklo_epi8(d, zero), alo);
        let hi = mix(_mm256_unpackhi_epi8(d, zero), ahi);
        unsafe { _mm256_storeu_si256(p, _mm256_packus_epi16(lo, hi)) };
        i += 8;
    }
    n
}

fn blend_cov_row(row: &mut [[u8; 4]], cov: &[u8], c: Color) {
    let ca = u32::from(c.a);
    let div = |x: u32| (x * 0x8081) >> 23;
    #[cfg(target_arch = "x86_64")]
    let (row, cov) = {
        let mut row = row;
        let mut cov = cov;
        if row.len() >= 8 && std::is_x86_feature_detected!("avx2") {
            // SAFETY: AVX2 detected above.
            let done = unsafe { blend_cov_row_avx2(row, cov, c) };
            row = &mut row[done..];
            cov = &cov[done..];
        }
        use std::arch::x86_64::*;
        let (chunks, rest) = row.as_chunks_mut::<4>();
        let n = chunks.len() * 4;
        // SAFETY: SSE2 is always available on x86-64; loads and stores are unaligned and stay inside each chunk.
        unsafe {
            let (r, g, b) = (i16::from(c.r), i16::from(c.g), i16::from(c.b));
            let src = _mm_setr_epi16(r, g, b, 255, r, g, b, 255);
            let ca_v = _mm_set1_epi16(c.a.into());
            let full = _mm_set1_epi16(255);
            let half = _mm_set1_epi16(127);
            let magic = _mm_set1_epi16(0x8081u16 as i16);
            let zero = _mm_setzero_si128();
            let opaque = c.a == 255;
            let solid = _mm_set1_epi32(i32::from_ne_bytes([c.r, c.g, c.b, 255]));
            for (ch, cv) in chunks.iter_mut().zip(cov.as_chunks::<4>().0) {
                let cw = u32::from_le_bytes(*cv);
                if cw == 0 {
                    continue;
                }
                let p = ch.as_mut_ptr().cast::<__m128i>();
                if opaque && cw == 0xFFFF_FFFF {
                    _mm_storeu_si128(p, solid);
                    continue;
                }
                // Coverage to alpha (16-bit lanes), then each pixel's alpha spread over its four channels.
                let cv16 = _mm_unpacklo_epi8(_mm_cvtsi32_si128(cw as i32), zero);
                let al = if opaque {
                    cv16
                } else {
                    _mm_srli_epi16(_mm_mulhi_epu16(_mm_add_epi16(_mm_mullo_epi16(cv16, ca_v), half), magic), 7)
                };
                let al2 = _mm_unpacklo_epi16(al, al);
                let (alo, ahi) = (_mm_unpacklo_epi32(al2, al2), _mm_unpackhi_epi32(al2, al2));
                let d = _mm_loadu_si128(p);
                let mix = |d16: __m128i, a: __m128i| {
                    let x = _mm_add_epi16(_mm_add_epi16(_mm_mullo_epi16(src, a), _mm_mullo_epi16(d16, _mm_sub_epi16(full, a))), half);
                    _mm_srli_epi16(_mm_mulhi_epu16(x, magic), 7)
                };
                let lo = mix(_mm_unpacklo_epi8(d, zero), alo);
                let hi = mix(_mm_unpackhi_epi8(d, zero), ahi);
                _mm_storeu_si128(p, _mm_packus_epi16(lo, hi));
            }
        }
        (rest, &cov[n..])
    };
    for (d, &a) in row.iter_mut().zip(cov) {
        if a == 0 {
            continue;
        }
        let al = if ca == 255 { u32::from(a) } else { div(u32::from(a) * ca + 127) };
        if al == 255 {
            *d = [c.r, c.g, c.b, 255];
            continue;
        }
        let inv = 255 - al;
        for (k, s) in [c.r, c.g, c.b, 255].into_iter().enumerate() {
            d[k] = div(u32::from(s) * al + u32::from(d[k]) * inv + 127) as u8;
        }
    }
}

/// Device span `[p0, p1)` of the logical span `[a, a + len)` at `scale`: both edges rounded, except that at a
/// fractional scale a thin span (a line or border, up to 2 logical px) keeps one width wherever it sits. Rounding
/// both edges of a 1 px line at 150 % gives 1 or 2 px depending on its position, so a grid's lines would alternate
/// thin and thick; this gives 1 px everywhere (spec: ui/ui-scaling.md §4).
#[inline]
pub fn snap_span(a: f32, len: f32, scale: f32) -> (i32, i32) {
    let p0 = fast_round_i32(a * scale);
    if len > 0.0 && len <= 2.0 && scale.fract() != 0.0 {
        return (p0, p0 + ((len * scale + 0.25).floor() as i32).max(1));
    }
    (p0, fast_round_i32((a + len) * scale))
}

/// The device pixels (x0, y0, x1, y1), end-exclusive, that [`Canvas::shift`] moves for `r` on a `size` canvas at
/// `scale`: the edges rounded as a clip to `r` rounds them, cut to the canvas.
pub fn shift_area(r: Rect, scale: f32, (w, h): (u32, u32)) -> (i32, i32, i32, i32) {
    let px = |v: f32, max: u32| fast_round_i32(v * scale).clamp(0, max as i32);
    (px(r.x, w), px(r.y, h), px(r.right(), w), px(r.bottom(), h))
}

/// The device pixels wholly inside `r` (x0, y0, x1, y1), cut to the canvas: what [`Canvas::shift`] keeps in place.
pub fn keep_area(r: Rect, scale: f32, (w, h): (u32, u32)) -> (i32, i32, i32, i32) {
    let lo = |v: f32, max: u32| ((v * scale).ceil() as i32).clamp(0, max as i32);
    let hi = |v: f32, max: u32| ((v * scale).floor() as i32).clamp(0, max as i32);
    (lo(r.x, w), lo(r.y, h), hi(r.right(), w), hi(r.bottom(), h))
}

/// The device pixels wholly inside `r`, as a logical rect (empty when there are none): what a kept `r` keeps. A
/// pixel `r` covers only in part is not kept (it blends with what is under `r`).
pub fn inner_rect(r: Rect, scale: f32) -> Rect {
    let (x0, y0) = ((r.x * scale).ceil(), (r.y * scale).ceil());
    let (x1, y1) = ((r.right() * scale).floor(), (r.bottom() * scale).floor());
    Rect::new(x0 / scale, y0 / scale, ((x1 - x0) / scale).max(0.0), ((y1 - y0) / scale).max(0.0))
}

#[derive(Clone, Copy)]
struct SendMutPtr<T>(*mut T);
// SAFETY: Used only to pass strictly disjoint cache-line-aligned column ranges to `par_2`.
unsafe impl<T: Send> Send for SendMutPtr<T> {}

/// Move the pixels of the device area `(x0, y0, x1, y1)` of an image (`stride` pixels a row) by `dx`, `dy`, except
/// those in the `keep` areas, as [`Canvas::shift`] does; also for a window buffer holding the same picture, so it
/// can follow the canvas.
pub fn shift_pixels<T: Copy + Send>(data: &mut [T], stride: usize, (x0, y0, x1, y1): (i32, i32, i32, i32), dx: i32, dy: i32, keep: &[(i32, i32, i32, i32)]) {
    if dx == 0 && dy == 0 {
        return;
    }
    // The destination pixels that have a source inside the area.
    let (dx0, dx1) = (x0.max(x0 + dx), x1.min(x1 + dx));
    let (dy0, dy1) = (y0.max(y0 + dy), y1.min(y1 + dy));
    if dx0 >= dx1 || dy0 >= dy1 {
        return;
    }
    // Clip keep rectangles to the destination area once (stack-allocated for the common <= 16 case).
    let mut clipped_stack = [(0i32, 0i32, 0i32, 0i32); 16];
    let mut clipped_len = 0usize;
    let mut clipped_heap: Vec<(i32, i32, i32, i32)> = Vec::new();
    for k in keep {
        let r = (k.0.max(dx0), k.1.max(dy0), k.2.min(dx1), k.3.min(dy1));
        if r.0 < r.2 && r.1 < r.3 {
            if !clipped_heap.is_empty() {
                clipped_heap.push(r);
            } else if clipped_len < clipped_stack.len() {
                clipped_stack[clipped_len] = r;
                clipped_len += 1;
            } else {
                clipped_heap.extend_from_slice(&clipped_stack);
                clipped_heap.push(r);
            }
        }
    }
    let kept: &[(i32, i32, i32, i32)] = if !clipped_heap.is_empty() { &clipped_heap } else { &clipped_stack[..clipped_len] };
    let area = (dx1 - dx0) as usize * (dy1 - dy0) as usize;
    // Horizontal shift: rows are 100% independent, so split rows safely with `split_at_mut`.
    if dy == 0 && area >= 150_000 && (dy1 - dy0) >= 16 {
        let mid_y = dy0 + (dy1 - dy0) / 2;
        let split = mid_y as usize * stride;
        if split <= data.len() {
            let (d_lo, d_hi) = data.split_at_mut(split);
            par_2(
                || shift_pixels_rows(d_lo, stride, dx0, dx1, dy0, mid_y, 0, dx, 0, kept),
                || shift_pixels_rows(d_hi, stride, dx0, dx1, mid_y, dy1, mid_y, dx, 0, kept),
            );
            return;
        }
    }
    // Vertical shift: columns are 100% independent, so split into two cache-line-aligned column halves.
    if dx == 0 && dy != 0 && area >= 150_000 && (dx1 - dx0) >= 64 && y0 >= 0 && dx0 >= 0 && dx1 <= stride as i32 {
        let max_y = y1.max(dy1) as usize;
        if max_y > 0 && (max_y - 1) * stride + dx1 as usize <= data.len() {
            let mid_x = ((dx0 + dx1) / 2) & !15;
            if dx0 < mid_x && mid_x < dx1 {
                let ptr_lo = SendMutPtr(data.as_mut_ptr());
                let ptr_hi = ptr_lo;
                par_2(
                    move || {
                        // SAFETY: Disjoint column range `[dx0, mid_x)` verified within `data` bounds above.
                        unsafe { shift_pixels_col_strip(ptr_lo, stride, dx0, mid_x, dy0, dy1, dy, kept) };
                    },
                    move || {
                        // SAFETY: Disjoint column range `[mid_x, dx1)` verified within `data` bounds above.
                        unsafe { shift_pixels_col_strip(ptr_hi, stride, mid_x, dx1, dy0, dy1, dy, kept) };
                    },
                );
                return;
            }
        }
    }
    shift_pixels_rows(data, stride, dx0, dx1, dy0, dy1, 0, dx, dy, kept);
}

#[allow(clippy::too_many_arguments)]
fn shift_pixels_rows<T: Copy>(
    data: &mut [T],
    stride: usize,
    dx0: i32,
    dx1: i32,
    dy0: i32,
    dy1: i32,
    y_bias: i32,
    dx: i32,
    dy: i32,
    kept: &[(i32, i32, i32, i32)],
) {
    if kept.is_empty() {
        let n = (dx1 - dx0) as usize;
        if dy > 0 {
            for y in (dy0..dy1).rev() {
                let src = (y - y_bias - dy) as usize * stride + (dx0 - dx) as usize;
                data.copy_within(src..src + n, (y - y_bias) as usize * stride + dx0 as usize);
            }
        } else {
            for y in dy0..dy1 {
                let src = (y - y_bias - dy) as usize * stride + (dx0 - dx) as usize;
                data.copy_within(src..src + n, (y - y_bias) as usize * stride + dx0 as usize);
            }
        }
        return;
    }

    let rev_x = dy == 0 && dx > 0;
    let mut row_keeps: Vec<(i32, i32)> = Vec::new();
    let mut row_spans: Vec<(i32, i32)> = Vec::new();
    let mut shift_row = |y: i32| {
        let mut ks = [(0i32, 0i32); 16];
        let mut kn = 0usize;
        let use_heap = kept.len() > ks.len();
        let sy_base = (y - y_bias - dy) as usize * stride;
        let dy_base = (y - y_bias) as usize * stride;
        if use_heap {
            row_keeps.clear();
            for &(kx0, ky0, kx1, ky1) in kept {
                if ky0 <= y && y < ky1 {
                    row_keeps.push((kx0, kx1));
                }
            }
            if row_keeps.is_empty() {
                let n = (dx1 - dx0) as usize;
                let src = sy_base + (dx0 - dx) as usize;
                data.copy_within(src..src + n, dy_base + dx0 as usize);
                return;
            }
            row_keeps.sort_unstable_by_key(|&(a, _)| a);
            row_spans.clear();
            let mut cur = dx0;
            for &(a, b) in &row_keeps {
                if a > cur {
                    row_spans.push((cur, a));
                }
                if b > cur {
                    cur = b;
                }
            }
            if cur < dx1 {
                row_spans.push((cur, dx1));
            }
            if rev_x {
                for &(sx0, sx1) in row_spans.iter().rev() {
                    let len = (sx1 - sx0) as usize;
                    let src = sy_base + (sx0 - dx) as usize;
                    data.copy_within(src..src + len, dy_base + sx0 as usize);
                }
            } else {
                for &(sx0, sx1) in &row_spans {
                    let len = (sx1 - sx0) as usize;
                    let src = sy_base + (sx0 - dx) as usize;
                    data.copy_within(src..src + len, dy_base + sx0 as usize);
                }
            }
            return;
        }
        for &(kx0, ky0, kx1, ky1) in kept {
            if ky0 <= y && y < ky1 {
                ks[kn] = (kx0, kx1);
                kn += 1;
            }
        }
        if kn == 0 {
            let n = (dx1 - dx0) as usize;
            let src = sy_base + (dx0 - dx) as usize;
            data.copy_within(src..src + n, dy_base + dx0 as usize);
            return;
        }
        // Insertion sort small slice (typically 1-3 floating windows).
        for i in 1..kn {
            let key = ks[i];
            let mut j = i;
            while j > 0 && ks[j - 1].0 > key.0 {
                ks[j] = ks[j - 1];
                j -= 1;
            }
            ks[j] = key;
        }
        let mut spans = [(0i32, 0i32); 17];
        let mut sn = 0usize;
        let mut cur = dx0;
        for &(a, b) in &ks[..kn] {
            if a > cur {
                spans[sn] = (cur, a);
                sn += 1;
            }
            if b > cur {
                cur = b;
            }
        }
        if cur < dx1 {
            spans[sn] = (cur, dx1);
            sn += 1;
        }
        if rev_x {
            for &(sx0, sx1) in spans[..sn].iter().rev() {
                let len = (sx1 - sx0) as usize;
                let src = sy_base + (sx0 - dx) as usize;
                data.copy_within(src..src + len, dy_base + sx0 as usize);
            }
        } else {
            for &(sx0, sx1) in &spans[..sn] {
                let len = (sx1 - sx0) as usize;
                let src = sy_base + (sx0 - dx) as usize;
                data.copy_within(src..src + len, dy_base + sx0 as usize);
            }
        }
    };

    if dy > 0 {
        for y in (dy0..dy1).rev() {
            shift_row(y);
        }
    } else {
        for y in dy0..dy1 {
            shift_row(y);
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn copy_vstrip_4b_avx2(base: *mut u8, stride_bytes: usize, x0_bytes: usize, w_bytes: usize, dy0: i32, dy1: i32, dy: i32) {
    use std::arch::x86_64::*;
    let copy_one = |s: *const u8, d: *mut u8| {
        let mut i = 0usize;
        while i + 128 <= w_bytes {
            unsafe {
                let v0 = _mm256_loadu_si256(s.add(i).cast::<__m256i>());
                let v1 = _mm256_loadu_si256(s.add(i + 32).cast::<__m256i>());
                let v2 = _mm256_loadu_si256(s.add(i + 64).cast::<__m256i>());
                let v3 = _mm256_loadu_si256(s.add(i + 96).cast::<__m256i>());
                _mm256_storeu_si256(d.add(i).cast::<__m256i>(), v0);
                _mm256_storeu_si256(d.add(i + 32).cast::<__m256i>(), v1);
                _mm256_storeu_si256(d.add(i + 64).cast::<__m256i>(), v2);
                _mm256_storeu_si256(d.add(i + 96).cast::<__m256i>(), v3);
            }
            i += 128;
        }
        while i + 32 <= w_bytes {
            unsafe {
                let v = _mm256_loadu_si256(s.add(i).cast::<__m256i>());
                _mm256_storeu_si256(d.add(i).cast::<__m256i>(), v);
            }
            i += 32;
        }
        while i + 4 <= w_bytes {
            unsafe {
                let v = std::ptr::read_unaligned(s.add(i).cast::<u32>());
                std::ptr::write_unaligned(d.add(i).cast::<u32>(), v);
            }
            i += 4;
        }
    };
    if dy > 0 {
        for y in (dy0..dy1).rev() {
            unsafe {
                let s = base.add((y - dy) as usize * stride_bytes + x0_bytes);
                let d = base.add(y as usize * stride_bytes + x0_bytes);
                copy_one(s, d);
            }
        }
    } else {
        for y in dy0..dy1 {
            unsafe {
                let s = base.add((y - dy) as usize * stride_bytes + x0_bytes);
                let d = base.add(y as usize * stride_bytes + x0_bytes);
                copy_one(s, d);
            }
        }
    }
}

#[inline]
unsafe fn copy_vstrip<T: Copy>(base: *mut T, stride: usize, x0: usize, w: usize, dy0: i32, dy1: i32, dy: i32) {
    if dy0 >= dy1 || w == 0 {
        return;
    }
    #[cfg(target_arch = "x86_64")]
    if std::mem::size_of::<T>() == 4 && w >= 8 && std::is_x86_feature_detected!("avx2") {
        unsafe {
            copy_vstrip_4b_avx2(base.cast::<u8>(), stride * 4, x0 * 4, w * 4, dy0, dy1, dy);
        }
        return;
    }
    if dy > 0 {
        for y in (dy0..dy1).rev() {
            let sy = (y - dy) as usize * stride + x0;
            let dst = y as usize * stride + x0;
            unsafe { std::ptr::copy_nonoverlapping(base.add(sy), base.add(dst), w) };
        }
    } else {
        for y in dy0..dy1 {
            let sy = (y - dy) as usize * stride + x0;
            let dst = y as usize * stride + x0;
            unsafe { std::ptr::copy_nonoverlapping(base.add(sy), base.add(dst), w) };
        }
    }
}

/// Vertical-only (`dx == 0`, `dy != 0`) column strip shift over `[col_lo, col_hi)`.
/// Tiles horizontally in 128-pixel (512-byte) strips so `|dy| * 512 B` stays hot inside L1d cache,
/// eliminating DRAM RFO misses across rows.
/// SAFETY: Caller guarantees `[col_lo, col_hi)` is disjoint across concurrent threads and all `(y, col)` / `(y - dy, col)` are in-bounds.
#[allow(clippy::too_many_arguments)]
unsafe fn shift_pixels_col_strip<T: Copy>(
    ptr: SendMutPtr<T>,
    stride: usize,
    col_lo: i32,
    col_hi: i32,
    dy0: i32,
    dy1: i32,
    dy: i32,
    kept: &[(i32, i32, i32, i32)],
) {
    const TILE_W: i32 = 128;
    let base = ptr.0;
    let mut row_keeps: Vec<(i32, i32)> = Vec::new();
    let mut tx0 = col_lo;
    while tx0 < col_hi {
        let tx1 = (tx0 + TILE_W).min(col_hi);
        let tw = (tx1 - tx0) as usize;
        // Collect keep rects overlapping this 128-px vertical tile.
        let mut sk = [(0i32, 0i32, 0i32, 0i32); 16];
        let mut sk_len = 0usize;
        let mut sk_overflow = false;
        let mut all_full_width = true;
        for &(kx0, ky0, kx1, ky1) in kept {
            let (a, b) = (kx0.max(tx0), kx1.min(tx1));
            if a < b {
                if a != tx0 || b != tx1 {
                    all_full_width = false;
                }
                if sk_len < sk.len() {
                    sk[sk_len] = (a, ky0, b, ky1);
                    sk_len += 1;
                } else {
                    sk_overflow = true;
                    break;
                }
            }
        }
        if !sk_overflow && sk_len == 0 {
            // Fast path: 0 keep rects touch this 128-px tile.
            unsafe { copy_vstrip(base, stride, tx0 as usize, tw, dy0, dy1, dy) };
            tx0 = tx1;
            continue;
        }
        if !sk_overflow && all_full_width {
            // Fast path: every keep rect touching this tile spans its full width -> skip kept y bands completely.
            let mut yk = [(0i32, 0i32); 16];
            for i in 0..sk_len {
                yk[i] = (sk[i].1.max(dy0), sk[i].3.min(dy1));
            }
            for i in 1..sk_len {
                let key = yk[i];
                let mut j = i;
                while j > 0 && yk[j - 1].0 > key.0 {
                    yk[j] = yk[j - 1];
                    j -= 1;
                }
                yk[j] = key;
            }
            let mut yspans = [(0i32, 0i32); 17];
            let mut yn = 0usize;
            let mut cur_y = dy0;
            for &(ya, yb) in &yk[..sk_len] {
                if ya > cur_y {
                    yspans[yn] = (cur_y, ya);
                    yn += 1;
                }
                if yb > cur_y {
                    cur_y = yb;
                }
            }
            if cur_y < dy1 {
                yspans[yn] = (cur_y, dy1);
                yn += 1;
            }
            if dy > 0 {
                for &(ya, yb) in yspans[..yn].iter().rev() {
                    unsafe { copy_vstrip(base, stride, tx0 as usize, tw, ya, yb, dy) };
                }
            } else {
                for &(ya, yb) in &yspans[..yn] {
                    unsafe { copy_vstrip(base, stride, tx0 as usize, tw, ya, yb, dy) };
                }
            }
            tx0 = tx1;
            continue;
        }
        // Boundary tile (partially covered horizontally by a floating window edge): per-row span copy within [tx0, tx1).
        let tile_kept: &[(i32, i32, i32, i32)] = if sk_overflow { kept } else { &sk[..sk_len] };
        let mut shift_row = |y: i32| {
            let sy_base = (y - dy) as usize * stride;
            let dy_base = y as usize * stride;
            let mut ks = [(0i32, 0i32); 16];
            let mut kn = 0usize;
            if tile_kept.len() > ks.len() {
                row_keeps.clear();
                for &(kx0, ky0, kx1, ky1) in tile_kept {
                    if ky0 <= y && y < ky1 {
                        let (a, b) = (kx0.max(tx0), kx1.min(tx1));
                        if a < b {
                            row_keeps.push((a, b));
                        }
                    }
                }
                if row_keeps.is_empty() {
                    unsafe { std::ptr::copy_nonoverlapping(base.add(sy_base + tx0 as usize), base.add(dy_base + tx0 as usize), tw) };
                    return;
                }
                row_keeps.sort_unstable_by_key(|&(a, _)| a);
                let mut cur = tx0;
                for &(a, b) in &row_keeps {
                    if a > cur {
                        let len = (a - cur) as usize;
                        unsafe { std::ptr::copy_nonoverlapping(base.add(sy_base + cur as usize), base.add(dy_base + cur as usize), len) };
                    }
                    if b > cur {
                        cur = b;
                    }
                }
                if cur < tx1 {
                    let len = (tx1 - cur) as usize;
                    unsafe { std::ptr::copy_nonoverlapping(base.add(sy_base + cur as usize), base.add(dy_base + cur as usize), len) };
                }
                return;
            }
            for &(kx0, ky0, kx1, ky1) in tile_kept {
                if ky0 <= y && y < ky1 {
                    let (a, b) = (kx0.max(tx0), kx1.min(tx1));
                    if a < b {
                        ks[kn] = (a, b);
                        kn += 1;
                    }
                }
            }
            if kn == 0 {
                unsafe { std::ptr::copy_nonoverlapping(base.add(sy_base + tx0 as usize), base.add(dy_base + tx0 as usize), tw) };
                return;
            }
            for i in 1..kn {
                let key = ks[i];
                let mut j = i;
                while j > 0 && ks[j - 1].0 > key.0 {
                    ks[j] = ks[j - 1];
                    j -= 1;
                }
                ks[j] = key;
            }
            let mut cur = tx0;
            for &(a, b) in &ks[..kn] {
                if a > cur {
                    let len = (a - cur) as usize;
                    unsafe { std::ptr::copy_nonoverlapping(base.add(sy_base + cur as usize), base.add(dy_base + cur as usize), len) };
                }
                if b > cur {
                    cur = b;
                }
            }
            if cur < tx1 {
                let len = (tx1 - cur) as usize;
                unsafe { std::ptr::copy_nonoverlapping(base.add(sy_base + cur as usize), base.add(dy_base + cur as usize), len) };
            }
        };
        if dy > 0 {
            for y in (dy0..dy1).rev() {
                shift_row(y);
            }
        } else {
            for y in dy0..dy1 {
                shift_row(y);
            }
        }
        tx0 = tx1;
    }
}

/// A `w` x `h` image of `0x00RRGGBB` pixels resized to `dw` x `dh` with [`Canvas::image`]'s filter: drawn once at a
/// size that then copies pixel for pixel (a workspace picture, redrawn with every repaint behind the windows).
pub fn resample(w: usize, h: usize, px: &[u32], dw: usize, dh: usize) -> Vec<u32> {
    if w == 0 || h == 0 || px.len() < w * h || dw == 0 || dh == 0 {
        return vec![0; dw * dh];
    }
    let xs: Vec<Vec<(usize, f32)>> = (0..dw).map(|x| taps(x as f32 + 0.5, w as f32 / dw as f32, w)).collect();
    let mut out = Vec::with_capacity(dw * dh);
    for y in 0..dh {
        let ty = taps(y as f32 + 0.5, h as f32 / dh as f32, h);
        for tx in &xs {
            let mut acc = [0.0f32; 3];
            for &(sy, wy) in &ty {
                for &(sx, wx) in tx {
                    let v = px[sy * w + sx];
                    let wgt = wx * wy;
                    acc[0] += ((v >> 16) & 0xff) as f32 * wgt;
                    acc[1] += ((v >> 8) & 0xff) as f32 * wgt;
                    acc[2] += (v & 0xff) as f32 * wgt;
                }
            }
            let ch = |a: f32| u32::from(a.round().clamp(0.0, 255.0) as u8);
            out.push(ch(acc[0]) << 16 | ch(acc[1]) << 8 | ch(acc[2]));
        }
    }
    out
}

/// Source pixels (index, weight; weights sum to 1) that the device pixel centred at `d` (device px from the image's
/// left / top edge) reads from an `n`-pixel source when one device pixel spans `f` source pixels.
fn taps(d: f32, f: f32, n: usize) -> Vec<(usize, f32)> {
    let last = n as f32;
    if f > 1.0 {
        // Shrinking: average the covered span [s0, s1), partial pixels by their coverage.
        let (s0, s1) = (((d - 0.5) * f).clamp(0.0, last), ((d + 0.5) * f).clamp(0.0, last));
        let mut out = Vec::with_capacity(f.ceil() as usize + 1);
        let mut i = s0.floor() as usize;
        while (i as f32) < s1 && i < n {
            let cover = (s1.min(i as f32 + 1.0) - s0.max(i as f32)).max(0.0);
            if cover > 0.0 {
                out.push((i, cover / (s1 - s0)));
            }
            i += 1;
        }
        if out.is_empty() {
            out.push(((s0 as usize).min(n - 1), 1.0));
        }
        out
    } else {
        // Enlarging (or 1:1): linear between the two nearest source centres.
        let s = (d * f - 0.5).clamp(0.0, last - 1.0);
        let i = s.floor() as usize;
        let t = s - i as f32;
        if t <= 1e-4 || i + 1 >= n {
            vec![(i.min(n - 1), 1.0)]
        } else {
            vec![(i, 1.0 - t), (i + 1, t)]
        }
    }
}

fn rrect_path(r: Rect, radius: f32) -> Option<tiny_skia::Path> {
    if r.w <= 0.0 || r.h <= 0.0 {
        return None;
    }
    let rad = radius.min(r.w / 2.0).min(r.h / 2.0);
    if rad <= 0.0 {
        return Some(PathBuilder::from_rect(tiny_skia::Rect::from_xywh(r.x, r.y, r.w, r.h)?));
    }
    let (x0, y0, x1, y1) = (r.x, r.y, r.right(), r.bottom());
    let k = rad * 0.4477; // cubic approximation of a quarter circle
    let mut pb = PathBuilder::new();
    pb.move_to(x0 + rad, y0);
    pb.line_to(x1 - rad, y0);
    pb.cubic_to(x1 - k, y0, x1, y0 + k, x1, y0 + rad);
    pb.line_to(x1, y1 - rad);
    pb.cubic_to(x1, y1 - k, x1 - k, y1, x1 - rad, y1);
    pb.line_to(x0 + rad, y1);
    pb.cubic_to(x0 + k, y1, x0, y1 - k, x0, y1 - rad);
    pb.line_to(x0, y0 + rad);
    pb.cubic_to(x0, y0 + k, x0 + k, y0, x0 + rad, y0);
    pb.close();
    pb.finish()
}

fn poly_path(pts: &[(f32, f32)], close: bool) -> Option<tiny_skia::Path> {
    let (first, rest) = pts.split_first()?;
    let mut pb = PathBuilder::new();
    pb.move_to(first.0, first.1);
    for p in rest {
        pb.line_to(p.0, p.1);
    }
    if close {
        pb.close();
    }
    pb.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The UI face's capitals are centred on its text cell, so `cap_mid` is half the line height (within the pixel
    /// rounding of the cell): `text_mid` and a cell centred on the same line put a label in the same place.
    #[test]
    fn caps_are_centred_on_the_text_cell() {
        let Ok(mut c) = Canvas::new(10, 10, 2.0) else { return };
        for size in [10u16, 12, 13, 14, 15, 17, 21] {
            let f = Font::new(size);
            let (caps, cell) = (c.cap_mid(f), c.line_height(f) / 2.0);
            assert!((caps - cell).abs() <= 1.0, "size {size}: caps' middle {caps}, cell's middle {cell}");
        }
    }

    /// A layer at 0 shows what was there, at 1 what was painted, in between a mix; only the damage region changes.
    #[test]
    fn layers_fade_what_is_painted() {
        let Ok(mut c) = Canvas::new(10, 4, 1.0) else { return };
        let px = |c: &Canvas, x: usize| c.pixmap.data()[x * 4];
        c.fill_rect(Rect::new(0.0, 0.0, 10.0, 4.0), Color::rgb(0x000000));
        for (alpha, want) in [(0.0, 0), (1.0, 200), (0.5, 100)] {
            c.fill_rect(Rect::new(0.0, 0.0, 10.0, 4.0), Color::rgb(0x000000));
            let l = c.begin_layer(Rect::new(0.0, 0.0, 10.0, 4.0), false);
            c.fill_rect(Rect::new(0.0, 0.0, 10.0, 4.0), Color::rgb(0xc80000));
            c.end_layer(l, alpha);
            assert_eq!(px(&c, 3), want, "alpha {alpha}");
        }
        // Only the region: a pixel outside it keeps the painted value (the layer can't reach it to fade it).
        c.fill_rect(Rect::new(0.0, 0.0, 10.0, 4.0), Color::rgb(0x000000));
        c.begin_region(&[Rect::new(0.0, 0.0, 5.0, 4.0)]);
        let l = c.begin_layer(Rect::new(0.0, 0.0, 10.0, 4.0), false);
        c.fill_rect(Rect::new(0.0, 0.0, 10.0, 4.0), Color::rgb(0xc80000));
        c.end_layer(l, 0.5);
        assert_eq!((px(&c, 2), px(&c, 7)), (100, 0));
    }

    /// A cleared layer becomes a picture of what was painted on it; the frame gets back what was under it; the
    /// picture drawn turned half a turn about its centre lands mirrored, and drawn at an opacity mixes.
    #[test]
    fn sprites_are_taken_and_turned() {
        let Ok(mut c) = Canvas::new(20, 10, 1.0) else { return };
        let px = |c: &Canvas, x: usize, y: usize| -> [u8; 4] { c.pixmap.data()[(y * 20 + x) * 4..][..4].try_into().unwrap() };
        c.fill_rect(Rect::new(0.0, 0.0, 20.0, 10.0), Color::rgb(0x102030));
        let l = c.begin_layer(Rect::new(4.0, 2.0, 8.0, 4.0), true);
        assert_eq!(px(&c, 5, 3), [0, 0, 0, 0], "cleared");
        c.fill_rect(Rect::new(4.0, 2.0, 2.0, 4.0), Color::rgb(0xff0000));
        let s = c.take_layer(l).expect("a picture");
        assert_eq!((px(&c, 5, 3), s.size(1.0)), ([0x10, 0x20, 0x30, 255], (8.0, 4.0)), "back as it was");
        // Half a turn about the picture's centre (8, 4): the red strip at x 4..6 lands at x 10..12.
        let b = c.sprite(&s, 8.0, 4.0, std::f32::consts::PI, 1.0, 0.0, 0.0, 1.0);
        assert!(b.x <= 4.0 && b.right() >= 12.0, "{b:?}");
        assert_eq!(px(&c, 11, 3)[..3], [255, 0, 0]);
        assert_eq!(px(&c, 5, 3)[..3], [0x10, 0x20, 0x30], "the transparent part leaves the frame alone");
        // Moved 4 px left at half opacity: the strip lands at x 0..2, half over the background.
        c.sprite(&s, 8.0, 4.0, 0.0, 1.0, -4.0, 0.0, 0.5);
        let p = px(&c, 1, 3);
        assert!((130..=140).contains(&p[0]) && p[3] == 255, "{p:?}");
    }

    #[test]
    fn present_copy_is_xrgb() {
        let Ok(mut c) = Canvas::new(7, 3, 1.0) else { return };
        c.fill_rect(Rect::new(0.0, 0.0, 7.0, 3.0), Color::rgb(0x123456));
        c.fill_rect(Rect::new(2.0, 1.0, 3.0, 1.0), Color::rgb(0xfedcba));
        let mut out = vec![0u32; 9 * 4];
        c.copy_region_to_xrgb_at(&mut out, 9, (1, 0, 5, 3), (2, 1));
        assert_eq!(out[9 + 3], 0x123456, "row 0 -> out row 1, x 1 -> 3");
        assert_eq!(out[2 * 9 + 4], 0xfedcba);
        assert_eq!(out[2 * 9 + 2], 0, "left of the copied region");
        assert_eq!(out[0], 0);
    }

    /// `rescale` paints at another scale inside the same clip (device bounds); `unscale` comes back.
    #[test]
    fn rescale_paints_at_another_scale() {
        let Ok(mut c) = Canvas::new(20, 10, 1.0) else { return };
        let px = |c: &Canvas, x: usize, y: usize| c.pixmap.data()[(y * 20 + x) * 4];
        c.push_clip(Rect::new(0.0, 0.0, 6.0, 10.0));
        let old = c.rescale(2.0);
        assert_eq!((c.size(), c.clip_rect()), ((10.0, 5.0), Rect::new(0.0, 0.0, 3.0, 5.0)));
        c.fill_rect(Rect::new(1.0, 1.0, 4.0, 1.0), Color::rgb(0xff0000));
        c.unscale(old);
        assert_eq!((c.scale, c.clip_rect()), (1.0, Rect::new(0.0, 0.0, 6.0, 10.0)));
        assert_eq!([px(&c, 2, 2), px(&c, 5, 3), px(&c, 6, 2), px(&c, 1, 2), px(&c, 2, 4)], [255, 255, 0, 0, 0], "device 2..6 x 2..4, cut at 6");
    }

    /// `shift` moves the pixels of its area by whole device pixels in any direction (overlapping copies included),
    /// leaves the strip it uncovers, everything outside the area and the kept pixels alone, and rounds the area like a
    /// clip (kept areas inwards).
    #[test]
    fn shift_moves_an_area() {
        let (w, h) = (23u32, 17u32);
        let px = |c: &Canvas, x: i32, y: i32| -> [u8; 4] {
            let i = (y as usize * w as usize + x as usize) * 4;
            c.pixmap.data()[i..i + 4].try_into().unwrap()
        };
        // Every pixel a different colour.
        let paint = |c: &mut Canvas| {
            for (i, p) in c.pixmap.data_mut().chunks_exact_mut(4).enumerate() {
                p.copy_from_slice(&[(i % 251) as u8, (i / 251) as u8, (i * 7 % 253) as u8, 255]);
            }
        };
        for scale in [1.0f32, 1.5] {
            let Ok(mut c) = Canvas::new(w, h, scale) else { return };
            // At 150 % the area (3.4, 2.2)-(13.4, 12.2) rounds to device (5, 3)-(20, 18), cut to the canvas.
            let r = Rect::new(3.4, 2.2, 10.0, 10.0);
            let (x0, y0, x1, y1) = shift_area(r, scale, (w, h));
            assert!(x1 <= w as i32 && y1 <= h as i32 && x0 < x1 && y0 < y1);
            // A window inside the area and one reaching out of it.
            let keeps = [Rect::new(6.3, 5.6, 4.0, 3.0), Rect::new(1.2, 9.5, 5.0, 4.4)];
            let kept: Vec<_> = keeps.iter().map(|k| keep_area(*k, scale, (w, h))).collect();
            let cases = [(3, 0), (-4, 0), (0, 2), (0, -5), (2, -3), (-1, 4), (30, 0), (0, 0)];
            for ((dx, dy), keep) in cases.into_iter().flat_map(|d| [(d, &[][..]), (d, &keeps[..])]) {
                let kept = if keep.is_empty() { &[][..] } else { &kept[..] };
                paint(&mut c);
                let before = c.pixmap.clone();
                let old = |x: i32, y: i32| -> [u8; 4] {
                    let i = (y as usize * w as usize + x as usize) * 4;
                    before.data()[i..i + 4].try_into().unwrap()
                };
                // A window buffer holding the canvas (wider, at an offset) follows it with the same move.
                let (bw, off) = (w as usize + 3, (2usize, 1usize));
                let mut buf = vec![0u32; bw * (h as usize + 2)];
                c.copy_region_to_xrgb_at(&mut buf, bw, (0, 0, w as usize, h as usize), off);
                c.shift(r, dx, dy, keep);
                let at = |k: &(i32, i32, i32, i32)| (k.0 + 2, k.1 + 1, k.2 + 2, k.3 + 1);
                shift_pixels(&mut buf, bw, (x0 + 2, y0 + 1, x1 + 2, y1 + 1), dx, dy, &kept.iter().map(at).collect::<Vec<_>>());
                let mut fresh = vec![0u32; bw * (h as usize + 2)];
                c.copy_region_to_xrgb_at(&mut fresh, bw, (0, 0, w as usize, h as usize), off);
                assert!(buf == fresh, "scale {scale} shift ({dx}, {dy}): the buffer follows the canvas");
                for y in 0..h as i32 {
                    for x in 0..w as i32 {
                        let inside = (x0..x1).contains(&x) && (y0..y1).contains(&y);
                        let (sx, sy) = (x - dx, y - dy);
                        let from_inside = (x0..x1).contains(&sx) && (y0..y1).contains(&sy);
                        let still = kept.iter().any(|k| (k.0..k.2).contains(&x) && (k.1..k.3).contains(&y));
                        let want = if inside && from_inside && !still { old(sx, sy) } else { old(x, y) };
                        assert_eq!(px(&c, x, y), want, "scale {scale} shift ({dx}, {dy}) at ({x}, {y})");
                    }
                }
            }
        }
    }

    /// `paint_bounds` is the clip cut by the frame's region, in logical pixels.
    #[test]
    fn paint_bounds_follow_the_region() {
        let Ok(mut c) = Canvas::new(100, 80, 2.0) else { return };
        assert_eq!(c.paint_bounds(), Some(Rect::new(0.0, 0.0, 50.0, 40.0)));
        c.begin_region(&[Rect::new(10.0, 5.0, 4.0, 3.0), Rect::new(30.0, 20.0, 2.0, 2.0)]);
        assert_eq!(c.paint_bounds(), Some(Rect::new(10.0, 5.0, 22.0, 17.0)));
        c.push_clip(Rect::new(0.0, 0.0, 12.0, 40.0));
        assert_eq!(c.paint_bounds(), Some(Rect::new(10.0, 5.0, 2.0, 3.0)));
        c.pop_clip();
        c.push_clip(Rect::new(40.0, 0.0, 5.0, 5.0));
        assert_eq!(c.paint_bounds(), None);
    }

    #[test]
    fn coverage_blend_matches_the_formula() {
        let mut seed = 777u32;
        let mut next = || {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (seed >> 16) as u8
        };
        for a in [0u8, 1, 64, 127, 128, 200, 254, 255] {
            for n in 0..14 {
                let c = Color { r: next(), g: next(), b: next(), a };
                // Coverage with zeros, full and partial values.
                let cov: Vec<u8> = (0..n).map(|i| match i % 5 { 0 => 0, 1 => 255, _ => next() }).collect();
                let row: Vec<[u8; 4]> = (0..n).map(|_| [next(), next(), next(), 255]).collect();
                let mut got = row.clone();
                blend_cov_row(&mut got, &cov, c);
                for ((g, d), &cv) in got.iter().zip(&row).zip(&cov) {
                    let al = (u32::from(cv) * u32::from(a) + 127) / 255;
                    let mix = |s: u8, d: u8| ((u32::from(s) * al + u32::from(d) * (255 - al) + 127) / 255) as u8;
                    let want = if cv == 0 { *d } else { [mix(c.r, d[0]), mix(c.g, d[1]), mix(c.b, d[2]), 255] };
                    assert_eq!(*g, want, "alpha {a}, coverage {cv}");
                }
            }
        }
    }

    /// On a cleared layer both blends leave proper premultiplied pixels, in every row length: some go through SSE2 on
    /// x86-64, and the scalar code is all there is elsewhere. Without alpha, a sprite taken from the layer loses them.
    #[test]
    fn blends_keep_alpha_on_a_cleared_layer() {
        let c = Color { r: 200, g: 100, b: 50, a: 128 };
        for n in 0..14 {
            let mut row = vec![0u32; n];
            blend_row(&mut row, c);
            for p in &row {
                let [r, g, b, a] = p.to_ne_bytes();
                assert_eq!(a, 128, "fill, {n} pixels");
                assert_eq!((r, g, b), (100, 50, 25), "fill, {n} pixels");
            }
            let cov = vec![255u8; n];
            let mut row = vec![[0u8; 4]; n];
            blend_cov_row(&mut row, &cov, c);
            for p in &row {
                assert_eq!(p[3], 128, "coverage, {n} pixels");
                assert_eq!(&p[..3], &[100, 50, 25], "coverage, {n} pixels");
            }
        }
    }

    /// A small rounded card painted on a cleared layer, taken and drawn back, looks as it does painted straight on the
    /// frame: the drag tag and the menus are drawn this way.
    #[test]
    fn a_small_shape_comes_back_from_a_cleared_layer() {
        let (Ok(mut direct), Ok(mut layered)) = (Canvas::new(60, 40, 1.0), Canvas::new(60, 40, 1.0)) else { return };
        let card = Rect::new(8.0, 8.0, 41.0, 21.0);
        for c in [&mut direct, &mut layered] {
            c.fill_rect(Rect::new(0.0, 0.0, 60.0, 40.0), Color::rgb(0x204060));
        }
        direct.fill_rrect(card, 4.0, Color::rgb(0xc0d0e0));
        let l = layered.begin_layer(Rect::new(0.0, 0.0, 60.0, 40.0), true);
        layered.fill_rrect(card, 4.0, Color::rgb(0xc0d0e0));
        let sprite = layered.take_layer(l).expect("a picture");
        layered.sprite(&sprite, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0);
        for y in 0..40 {
            for x in 0..60 {
                let (a, b) = (direct.pixmap.pixel(x, y).expect("in"), layered.pixmap.pixel(x, y).expect("in"));
                assert_eq!(b.alpha(), 255, "({x}, {y})");
                for (p, q) in [(a.red(), b.red()), (a.green(), b.green()), (a.blue(), b.blue())] {
                    assert!(p.abs_diff(q) <= 2, "({x}, {y}): {a:?} and {b:?}");
                }
            }
        }
    }

    /// A layer shown at an opacity under a small repaint keeps only what that repaint can change, and shows it right.
    #[test]
    fn a_big_layer_under_a_small_repaint_keeps_little() {
        let Ok(mut c) = Canvas::new(100, 100, 1.0) else { return };
        c.fill_rect(Rect::new(0.0, 0.0, 100.0, 100.0), Color::rgb(0x000000));
        c.begin_region(&[Rect::new(10.0, 10.0, 4.0, 4.0)]);
        let l = c.begin_layer(Rect::new(0.0, 0.0, 100.0, 100.0), false);
        assert_eq!((l.w, l.h), (4, 4));
        c.fill_rect(Rect::new(0.0, 0.0, 100.0, 100.0), Color::rgb(0xffffff));
        c.end_layer(l, 0.5);
        let inside = c.pixmap.pixel(11, 11).expect("in");
        assert!((126..=129).contains(&inside.red()), "half way: {inside:?}");
        assert_eq!(c.pixmap.pixel(20, 20).expect("in").red(), 0, "outside the repaint");
        // Nothing of it in the repaint: nothing kept, and nothing goes wrong.
        let l = c.begin_layer(Rect::new(50.0, 50.0, 10.0, 10.0), false);
        assert_eq!((l.w, l.h), (0, 0));
        c.end_layer(l, 0.5);
    }

    // spec: ui/settings-choices.md "Display: Colorful waveforms (2026-10-16)"
    /// A shape filled or stroked column by column covers the pixels the one-colour call does: with one colour the
    /// pictures are the same; with a colour per column each column has its own.
    #[test]
    fn column_colours_draw_the_same_shape() {
        let pts = [(3.2, 20.0), (9.7, 4.4), (18.1, 15.3), (29.6, 2.8), (33.0, 24.5), (12.4, 27.1)];
        for scale in [1.0, 1.5] {
            let (Ok(mut a), Ok(mut b)) = (Canvas::new(40, 30, scale), Canvas::new(40, 30, scale)) else { return };
            for c in [&mut a, &mut b] {
                c.fill_rect(Rect::new(0.0, 0.0, 40.0, 30.0), Color::rgb(0x202020));
            }
            a.fill_polygon(&pts, Color::rgb(0xc0d0e0));
            a.polyline(&pts, 1.6, Color::rgb(0x405060));
            b.fill_polygon_columns(&pts, &mut |_| Color::rgb(0xc0d0e0));
            b.polyline_columns(&pts, 1.6, &mut |_| Color::rgb(0x405060));
            assert!(a.pixmap.data() == b.pixmap.data(), "scale {scale}");
        }
        let Ok(mut c) = Canvas::new(40, 30, 1.0) else { return };
        c.fill_rect(Rect::new(0.0, 0.0, 40.0, 30.0), Color::rgb(0x000000));
        c.fill_polygon_columns(&[(0.0, 0.0), (40.0, 0.0), (40.0, 30.0), (0.0, 30.0)], &mut |x| {
            if x < 20.0 { Color::rgb(0xff0000) } else { Color::rgb(0x0000ff) }
        });
        let px = |x: usize| c.pixmap.pixels()[10 * 40 + x];
        assert_eq!((px(19).red(), px(19).blue(), px(20).red(), px(20).blue()), (255, 0, 0, 255));
    }

    #[test]
    fn moved_shapes_reuse_their_coverage() {
        // The same circle 7 px further right draws the same pixels 7 px further right, from the cache.
        let Ok(mut c) = Canvas::new(60, 30, 1.0) else { return };
        c.fill_rect(Rect::new(0.0, 0.0, 60.0, 30.0), Color::rgb(0x000000));
        c.fill_circle(10.3, 12.6, 6.0, Color::rgb(0xffffff));
        let n = c.shapes.len();
        c.fill_circle(17.3, 12.6, 6.0, Color::rgb(0xffffff));
        assert_eq!(c.shapes.len(), n, "found in the cache");
        let red = |c: &Canvas, x: usize, y: usize| c.pixmap.pixels()[y * 60 + x].red();
        let Ok(mut d) = Canvas::new(60, 30, 1.0) else { return };
        d.fill_rect(Rect::new(0.0, 0.0, 60.0, 30.0), Color::rgb(0x000000));
        d.fill_circle(17.3, 12.6, 6.0, Color::rgb(0xffffff));
        for y in 0..30 {
            for x in 18..60 {
                assert!(red(&c, x, y).abs_diff(red(&d, x, y)) <= 1, "pixel {x},{y}");
            }
        }
    }

    #[test]
    fn row_blend_matches_the_formula() {
        // Every alpha, rows of 0..11 pixels (whole SIMD chunks and leftovers), varied destinations.
        let mut seed = 12345u32;
        let mut next = || {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (seed >> 16) as u8
        };
        for a in 0..=255u8 {
            let c = Color { r: next(), g: next(), b: next(), a };
            for n in 0..12 {
                let row: Vec<u32> = (0..n).map(|_| u32::from_ne_bytes([next(), next(), next(), 255])).collect();
                let mut got = row.clone();
                blend_row(&mut got, c);
                for (g, d) in got.iter().zip(&row) {
                    let d = d.to_ne_bytes();
                    let mix = |s: u8, d: u8| ((u32::from(s) * u32::from(a) + u32::from(d) * (255 - u32::from(a))) / 255) as u8;
                    assert_eq!(g.to_ne_bytes(), [mix(c.r, d[0]), mix(c.g, d[1]), mix(c.b, d[2]), 255], "alpha {a}");
                }
            }
        }
    }

    #[test]
    fn covered_rects_are_left_for_later() {
        // A fill under a cover leaves the covered pixels; the rest is filled as without it.
        let Ok(mut c) = Canvas::new(40, 30, 1.5) else { return };
        c.fill_rect(Rect::new(0.0, 0.0, 40.0, 30.0), Color::rgb(0x000000));
        c.set_cover(Some(Rect::new(5.0, 4.0, 10.0, 8.0)));
        c.fill_rect_gradient(Rect::new(2.0, 2.0, 20.0, 15.0), Color::rgb(0x204060), Color::rgb(0x6080a0), 0.0);
        c.set_cover(None);
        let Ok(mut d) = Canvas::new(40, 30, 1.5) else { return };
        d.fill_rect(Rect::new(0.0, 0.0, 40.0, 30.0), Color::rgb(0x000000));
        d.fill_rect_gradient(Rect::new(2.0, 2.0, 20.0, 15.0), Color::rgb(0x204060), Color::rgb(0x6080a0), 0.0);
        let w = 40;
        for (i, (p, q)) in c.pixmap.pixels().iter().zip(d.pixmap.pixels()).enumerate() {
            let (x, y) = (i % w, i / w);
            let covered = (8..23).contains(&x) && (6..18).contains(&y);
            if covered {
                assert_eq!(p.red(), 0, "covered pixel {x},{y} left alone");
            } else {
                assert_eq!(p, q, "pixel {x},{y} as without a cover");
            }
        }
    }

    #[test]
    fn regions_clip_to_each_rect_once() {
        // Two overlapping damage rects: an alpha fill blends once where they overlap, nothing outside them.
        let Ok(mut c) = Canvas::new(30, 10, 1.0) else { return };
        c.fill_rect(Rect::new(0.0, 0.0, 30.0, 10.0), Color::rgb(0x000000));
        c.begin_region(&[Rect::new(2.0, 0.0, 10.0, 10.0), Rect::new(8.0, 0.0, 10.0, 10.0), Rect::new(25.0, 0.0, 2.0, 10.0)]);
        c.fill_rect(Rect::new(0.0, 0.0, 30.0, 10.0), Color::rgb(0xffffff).with_alpha(128));
        let row: Vec<u8> = c.pixmap.pixels()[..30].iter().map(|p| p.red()).collect();
        for (x, &v) in row.iter().enumerate() {
            let inside = (2..18).contains(&x) || (25..27).contains(&x);
            assert_eq!(v, if inside { 128 } else { 0 }, "x {x}: {row:?}");
        }
        assert!(c.visible(Rect::new(20.0, 0.0, 6.0, 1.0)) && !c.visible(Rect::new(19.0, 0.0, 5.0, 1.0)));
    }

    #[test]
    fn region_rects_that_barely_touch_stay_apart() {
        // A wide strip and a tall bar sharing one device column (fractional edges): no bounding box, every pixel of
        // either painted once, nothing else.
        let Ok(mut c) = Canvas::new(120, 100, 1.0) else { return };
        c.fill_rect(Rect::new(0.0, 0.0, 120.0, 100.0), Color::rgb(0x000000));
        let (strip, bar) = (Rect::new(10.3, 5.0, 90.0, 10.0), Rect::new(100.3, 0.0, 12.0, 90.0));
        c.begin_region(&[strip, bar, Rect::new(40.0, 60.0, 4.0, 4.0)]);
        let reg = c.region();
        let area: f32 = reg.iter().map(|r| r.w * r.h).sum();
        assert!(area < 91.0 * 10.0 + 13.0 * 90.0 + 16.0 + 1.0, "{reg:?}");
        c.fill_rect(Rect::new(0.0, 0.0, 120.0, 100.0), Color::rgb(0xffffff).with_alpha(128));
        let k = |r: Rect, x: usize, y: usize| r.x.floor() as usize <= x && x < r.right().ceil() as usize && r.y as usize <= y && y < r.bottom() as usize;
        for y in 0..100 {
            for x in 0..120 {
                let inside = k(strip, x, y) || k(bar, x, y) || ((40..44).contains(&x) && (60..64).contains(&y));
                assert_eq!(c.pixmap.pixel(x as u32, y as u32).unwrap().red(), if inside { 128 } else { 0 }, "pixel {x},{y}");
            }
        }
    }

    #[test]
    fn rect_span_is_inclusive() {
        let r = Rect::span(73.0, 361.0, 5.0, 35.0);
        assert_eq!((r.w, r.h), (289.0, 31.0));
        assert!(r.contains(361.5, 35.5) && !r.contains(362.0, 20.0));
    }

    #[test]
    fn thin_rects_keep_their_width_at_fractional_scales() {
        // 150 %: a 1 px line is 1 device px wherever it sits, 2 px is 3; wide spans still meet edge to edge.
        for i in 0..8 {
            let x = i as f32 * 7.0 + 0.5 * (i % 2) as f32;
            let (a, b) = snap_span(x, 1.0, 1.5);
            assert_eq!(b - a, 1, "1 px at {x}");
            let (a, b) = snap_span(x, 2.0, 1.5);
            assert_eq!(b - a, 3, "2 px at {x}");
        }
        assert_eq!(snap_span(10.0, 1.0, 1.75), (18, 20));
        assert_eq!(snap_span(0.0, 10.0, 1.5).1, snap_span(10.0, 10.0, 1.5).0);
        // Integer scales are unchanged: both edges rounded.
        assert_eq!(snap_span(3.0, 1.0, 2.0), (6, 8));
        assert_eq!(snap_span(0.5, 1.0, 1.0), (1, 2));
    }

    #[test]
    fn cells_tile_at_fractional_scales() {
        // 1 px columns side by side (a meter) cover every device pixel once at 150 %; thin rects would leave gaps.
        for (scale, w) in [(1.5, 30), (1.25, 25), (1.75, 35), (2.0, 40)] {
            let Ok(mut c) = Canvas::new(w, 2, scale) else { return };
            c.fill_rect(Rect::new(0.0, 0.0, 20.0, 2.0), Color::rgb(0x000000));
            for x in 0..20 {
                c.fill_cell(Rect::new(x as f32, 0.0, 1.0, 1.0), Color::rgb(0x808080).with_alpha(128));
            }
            let row: Vec<u8> = c.pixmap.pixels()[..w as usize].iter().map(|p| p.red()).collect();
            assert!(row.iter().all(|&r| r == 64), "cells at {scale}: {row:?}");
        }
    }

    #[test]
    fn images_are_filtered_and_one_to_one_is_exact() {
        let px: Vec<u32> = (0..16).map(|i| if i % 2 == 0 { 0x000000 } else { 0xffffff }).collect();
        let Ok(mut c) = Canvas::new(16, 1, 1.0) else { return };
        c.image(Rect::new(0.0, 0.0, 16.0, 1.0), 16, 1, &px);
        let got: Vec<u8> = c.pixmap.pixels().iter().map(|p| p.red()).collect();
        assert_eq!(got, (0..16).map(|i| if i % 2 == 0 { 0 } else { 255 }).collect::<Vec<_>>(), "1:1 copies");
        // At a whole-pixel offset, cut by the canvas edges: still a copy.
        let Ok(mut c) = Canvas::new(8, 2, 1.0) else { return };
        let grid: Vec<u32> = (0..12).map(|i| i * 0x0a0b0c).collect();
        c.image(Rect::new(5.0, -1.0, 4.0, 3.0), 4, 3, &grid);
        let mut out = vec![0u32; 16];
        c.copy_to_xrgb(&mut out);
        assert_eq!((out[5], out[7], out[8 + 6]), (grid[4], grid[6], grid[9]));
        // Half size: each device pixel averages a black and a white source pixel.
        let Ok(mut c) = Canvas::new(8, 1, 0.5) else { return };
        c.image(Rect::new(0.0, 0.0, 16.0, 2.0), 16, 1, &px);
        assert!(c.pixmap.pixels().iter().all(|p| (127..=128).contains(&p.red())), "box average when shrinking");
        // 150 %: enlarged pixels blend, no uneven doubling.
        let Ok(mut c) = Canvas::new(24, 1, 1.5) else { return };
        c.image(Rect::new(0.0, 0.0, 16.0, 1.0), 16, 1, &px);
        assert!(c.pixmap.pixels().iter().any(|p| p.red() > 20 && p.red() < 235), "linear when enlarging");
    }

    /// `resample` is `image`'s filter into a buffer: the same size copies, half size averages pairs.
    #[test]
    fn resample_filters_like_image() {
        let px: Vec<u32> = (0..16).map(|i| if i % 2 == 0 { 0x000000 } else { 0xffffff }).collect();
        assert_eq!(resample(16, 1, &px, 16, 1), px);
        assert!(resample(16, 1, &px, 8, 1).iter().all(|&v| v == 0x808080 || v == 0x7f7f7f), "box average");
        assert_eq!(resample(1, 1, &[0x102030], 3, 2), vec![0x102030; 6]);
        assert_eq!(resample(0, 0, &[], 2, 1), vec![0, 0]);
    }

    #[test]
    fn paints_text_and_shapes() {
        let Ok(mut c) = Canvas::new(200, 50, 1.0) else { return }; // no system font: skip
        c.clear(Color::rgb(0x000000));
        c.fill_rrect(Rect::new(5.0, 5.0, 20.0, 20.0), 3.0, Color::rgb(0xff0000));
        let w = c.text(Font::new(14), 40.0, 10.0, Color::rgb(0xffffff), "Lemon Studio");
        assert!(w > 40.0);
        assert!(c.pixmap.data().chunks_exact(4).any(|p| p[0] > 200 && p[1] > 200));
    }

    #[test]
    fn paint_into_xrgb_matches_pixmap_rendering() {
        let (w, h, stride, off) = (160u32, 96u32, 172usize, (5usize, 3usize));
        let Ok(mut a) = Canvas::new(w, h, 1.5) else { return };
        let Ok(mut b) = Canvas::new(1, 1, 1.0) else { return };
        let draw_scene = |c: &mut Canvas| {
            c.clear(Color::rgb(0x1e2226));
            c.fill_rect_gradient(Rect::new(4.0, 4.0, 50.0, 20.0), Color::rgb(0x3a6080), Color::rgb(0x182838), 4.0);
            c.fill_rect(Rect::new(10.0, 10.0, 30.0, 10.0), Color::rgb(0xff8040).with_alpha(120));
            c.fill_circle(70.0, 20.0, 9.0, Color::rgb(0x40c080));
            c.arc(70.0, 20.0, 11.0, 0.75 * std::f32::consts::PI, 1.1 * std::f32::consts::PI, 2.0, Color::rgb(0xf0c020));
            c.line(82.0, 8.0, 98.0, 28.0, 1.5, Color::rgb(0x90a0ff));
            let mut g = Glyph::new();
            g.polygon(&[(10.0, 38.0), (22.0, 38.0), (16.0, 48.0)]);
            c.glyph(Color::rgb(0xe05070), &g);
            c.text(Font::new(13), 28.0, 36.0, Color::rgb(0xd0e8f0), "Mix 12");
            c.text_vertical(Font::new(12), 90.0, 58.0, Color::rgb(0xa0d080), "Bus");
            let l = c.begin_layer(Rect::new(4.0, 50.0, 40.0, 12.0), false);
            c.fill_rect(Rect::new(4.0, 50.0, 40.0, 12.0), Color::rgb(0xc04020));
            c.end_layer(l, 0.5);
            let l2 = c.begin_layer(Rect::new(50.0, 46.0, 14.0, 12.0), true);
            c.fill_rect(Rect::new(52.0, 48.0, 8.0, 6.0), Color::rgb(0x2080ff));
            if let Some(sp) = c.take_layer(l2) {
                c.sprite(&sp, 57.0, 52.0, 0.4, 1.0, 8.0, 0.0, 0.8);
            }
            c.shift(Rect::new(2.0, 2.0, 40.0, 20.0), 3, 2, &[Rect::new(8.0, 6.0, 6.0, 6.0)]);
        };
        draw_scene(&mut a);
        let mut ref_buf = vec![0u32; stride * (h as usize + 8)];
        a.copy_region_to_xrgb_at(&mut ref_buf, stride, (0, 0, w as usize, h as usize), off);

        let mut dir_buf = vec![0u32; stride * (h as usize + 8)];
        let lifted = b.paint_into_xrgb(&mut dir_buf, stride, off, w, h, 1.5, |c| {
            draw_scene(c);
            c.read_region_xrgb((10, 10, 20, 12))
        });
        assert_eq!(lifted, a.read_region_xrgb((10, 10, 20, 12)));
        for y in 0..h as usize {
            for x in 0..w as usize {
                let idx = (off.1 + y) * stride + off.0 + x;
                assert_eq!(dir_buf[idx] & 0x00ff_ffff, ref_buf[idx] & 0x00ff_ffff, "pixel ({x},{y})");
            }
        }
    }

    #[test]
    fn fill_grid_matches_fill_rect() {
        for scale in [1.0f32, 1.5] {
            let (w, h) = (180u32, 120u32);
            let grid = Rect::new(8.0, 6.0, 100.0, 64.0);
            let bands = [
                GridBand { y: 6.0, h: 17.0, bg: Color::rgb(0x2d3338) },
                GridBand { y: 23.0, h: 3.0, bg: Color::rgb(0x2d3338) },
                GridBand { y: 26.0, h: 17.0, bg: Color::rgb(0x24292d) },
                GridBand { y: 43.0, h: 3.0, bg: Color::rgb(0x2d3338) },
                GridBand { y: 46.0, h: 24.0, bg: Color::rgb(0x2d3338) },
            ];
            let overlays = [
                GridOverlay { x: 8.0, w: 22.0, c: Color::rgb(0x000000).with_alpha(70) },
                GridOverlay { x: 30.0, w: 32.0, c: Color::rgb(0x222629).with_alpha(160) },
                GridOverlay { x: 38.0, w: 1.0, c: Color::rgb(0x40484e) },
                GridOverlay { x: 62.0, w: 2.0, c: Color::rgb(0x525a60) },
            ];
            let post = [
                GridBand { y: 23.0, h: 3.0, bg: Color::rgb(0x1b1e21).with_alpha(200) },
                GridBand { y: 43.0, h: 3.0, bg: Color::rgb(0x1b1e21).with_alpha(200) },
            ];
            let Ok(mut a) = Canvas::new(w, h, scale) else { return };
            let Ok(mut b) = Canvas::new(w, h, scale) else { return };
            a.push_clip(grid);
            for band in &bands {
                a.fill_rect(Rect::new(grid.x, band.y, grid.w, band.h), band.bg);
            }
            for o in &overlays {
                a.fill_rect(Rect::new(o.x, grid.y, o.w, grid.h), o.c);
            }
            for band in &post {
                a.fill_rect(Rect::new(grid.x, band.y, grid.w, band.h), band.bg);
            }
            a.pop_clip();
            b.push_clip(grid);
            b.fill_grid(grid, &bands, &overlays, &post);
            b.pop_clip();
            assert_eq!(a.pixmap.data(), b.pixmap.data(), "scale {scale}");
        }
    }

    #[test]
    fn parallel_blits_and_shifts_match_sequential() {
        let (w, h) = (640usize, 360usize); // 230,400 px -> exercises par_2 in fill_u32_rect, fill_grid, shift_pixels, copy_region_to_xrgb_at
        let stride = w + 17;
        let base: Vec<u32> = (0..stride * (h + 5)).map(|i| ((i as u32).wrapping_mul(2654435761)) | 0xff00_0000).collect();
        let keeps = [(120, 80, 340, 210), (300, 140, 480, 290)];
        for (dx, dy) in [(37, 0), (-41, 0), (0, 29), (0, -33)] {
            for keep in [&[][..], &keeps[..]] {
                let mut par = base.clone();
                let mut seq = base.clone();
                shift_pixels(&mut par, stride, (10, 5, (w - 8) as i32, (h - 6) as i32), dx, dy, keep);
                let (x0, y0, x1, y1) = (10, 5, (w - 8) as i32, (h - 6) as i32);
                let (dx0, dx1) = (x0.max(x0 + dx), x1.min(x1 + dx));
                let (dy0, dy1) = (y0.max(y0 + dy), y1.min(y1 + dy));
                let clipped: Vec<_> = keep.iter().map(|k| (k.0.max(dx0), k.1.max(dy0), k.2.min(dx1), k.3.min(dy1))).filter(|r| r.0 < r.2 && r.1 < r.3).collect();
                shift_pixels_rows(&mut seq, stride, dx0, dx1, dy0, dy1, 0, dx, dy, &clipped);
                assert_eq!(par, seq, "shift ({dx}, {dy}), keep {}", keep.len());
            }
        }
        // Large fill_u32_rect, fill_grid, and strided copy_region_to_xrgb_at
        let Ok(mut a) = Canvas::new(w as u32, h as u32, 1.0) else { return };
        let Ok(mut b) = Canvas::new(w as u32, h as u32, 1.0) else { return };
        let grid = Rect::new(4.0, 4.0, (w - 8) as f32, (h - 8) as f32);
        let bands = [
            GridBand { y: 4.0, h: 170.0, bg: Color::rgb(0x283038) },
            GridBand { y: 174.0, h: 182.0, bg: Color::rgb(0x20262c) },
        ];
        let overlays = [
            GridOverlay { x: 40.0, w: 120.0, c: Color::rgb(0x101418).with_alpha(96) },
            GridOverlay { x: 240.0, w: 2.0, c: Color::rgb(0x505860) },
        ];
        let post = [GridBand { y: 172.0, h: 4.0, bg: Color::rgb(0x14181c).with_alpha(180) }];
        for band in &bands {
            a.fill_rect(Rect::new(grid.x, band.y, grid.w, band.h), band.bg);
        }
        for o in &overlays {
            a.fill_rect(Rect::new(o.x, grid.y, o.w, grid.h), o.c);
        }
        for band in &post {
            a.fill_rect(Rect::new(grid.x, band.y, grid.w, band.h), band.bg);
        }
        b.fill_grid(grid, &bands, &overlays, &post);
        assert_eq!(a.pixmap.data(), b.pixmap.data(), "large parallel fill_grid");
        let mut out_full = vec![0u32; w * h];
        b.copy_region_to_xrgb_at(&mut out_full, w, (0, 0, w, h), (0, 0));
        let mut out_sub = vec![0u32; (w + 10) * (h + 6)];
        b.copy_region_to_xrgb_at(&mut out_sub, w + 10, (4, 4, w - 8, h - 8), (3, 2));
        for y in 4..h - 4 {
            for x in 4..w - 4 {
                assert_eq!(out_sub[(y + 2) * (w + 10) + x + 3], out_full[y * w + x], "sub copy ({x},{y})");
            }
        }
    }

    #[test]
    fn paint_two_bands_matches_single_pass() {
        let draw_scene = |c: &mut Canvas| {
            let (w, h) = c.size();
            c.clear(Color::rgb(0x1e242a));
            let grid = Rect::new(20.0, 20.0, w - 40.0, h - 40.0);
            let bands = [
                GridBand { y: 20.0, h: 120.0, bg: Color::rgb(0x283038) },
                GridBand { y: 140.0, h: 140.0, bg: Color::rgb(0x20262c) },
                GridBand { y: 280.0, h: 160.0, bg: Color::rgb(0x2a323a) },
            ];
            let overlays = [
                GridOverlay { x: 80.0, w: 90.0, c: Color::rgb(0x101418).with_alpha(96) },
                GridOverlay { x: 260.0, w: 2.0, c: Color::rgb(0x606870) },
            ];
            let post = [GridBand { y: 138.0, h: 4.0, bg: Color::rgb(0x14181c).with_alpha(180) }];
            c.push_clip(grid);
            c.fill_grid(grid, &bands, &overlays, &post);
            // Shapes straddling split_y (y = 180)
            c.fill_rrect(Rect::new(50.0, 150.0, 180.0, 70.0), 6.0, Color::rgb(0x4c8a62));
            c.fill_rect_gradient(Rect::new(250.0, 160.0, 140.0, 60.0), Color::rgb(0xd8a040), Color::rgb(0x7a4818), 4.0);
            c.stroke_rrect(Rect::new(100.0, 168.0, 220.0, 44.0), 5.0, 1.5, Color::rgb(0xf0f4f8));
            c.line(40.0, 120.0, 420.0, 260.0, 2.0, Color::rgb(0xff7050));
            c.text(Font::new(16), 70.0, 173.0, Color::rgb(0xffffff), "Split Band Boundary 123");
            c.text(Font::new(13), 70.0, 230.0, Color::rgb(0xc8d4dc), "Lower Band Text Check");
            c.pop_clip();
        };

        // 1) Internal RGBA Pixmap target
        let Ok(mut seq) = Canvas::new(480, 420, 1.0) else { return };
        let Ok(mut par) = Canvas::new(480, 420, 1.0) else { return };
        seq.begin_frame(None);
        draw_scene(&mut seq);
        par.begin_frame(None);
        let res = par.paint_two_bands(180, |c| draw_scene(c), |c| draw_scene(c));
        assert!(res.is_some());
        assert_eq!(seq.pixmap.data(), par.pixmap.data(), "pixmap paint_two_bands must match sequential");

        // 2) External XRGB (BGRA) target with non-zero (ox, oy) offset and larger stride
        let (pw, ph, stride, ox, oy) = (480usize, 420usize, 512usize, 7usize, 9usize);
        let mut buf_seq = vec![0x0011_2233u32; stride * (ph + oy + 5)];
        let mut buf_par = buf_seq.clone();
        let Ok(mut c_seq) = Canvas::new(1, 1, 1.0) else { return };
        let Ok(mut c_par) = Canvas::new(1, 1, 1.0) else { return };
        c_seq.paint_into_xrgb(&mut buf_seq, stride, (ox, oy), pw as u32, ph as u32, 1.0, |c| {
            c.begin_frame(None);
            draw_scene(c);
        });
        c_par.paint_into_xrgb(&mut buf_par, stride, (ox, oy), pw as u32, ph as u32, 1.0, |c| {
            c.begin_frame(None);
            let res = c.paint_two_bands(180, |b1| draw_scene(b1), |b2| draw_scene(b2));
            assert!(res.is_some());
        });
        assert_eq!(buf_seq, buf_par, "external XRGB paint_two_bands must match sequential");

        // 3) Partial damage region straddling split_y
        let dmg = [Rect::new(40.0, 120.0, 360.0, 160.0)];
        let Ok(mut seq_p) = Canvas::new(480, 420, 1.0) else { return };
        let Ok(mut par_p) = Canvas::new(480, 420, 1.0) else { return };
        seq_p.begin_region(&dmg);
        draw_scene(&mut seq_p);
        par_p.begin_region(&dmg);
        let res_p = par_p.paint_two_bands(180, |c| draw_scene(c), |c| draw_scene(c));
        assert!(res_p.is_some());
        assert_eq!(seq_p.pixmap.data(), par_p.pixmap.data(), "partial paint_two_bands must match sequential");
    }

    #[test]
    fn fill_solid_rects_matches_fill_rect() {
        let rects = [
            Rect::new(10.0, 10.0, 3.0, 2.0),
            Rect::new(15.5, 12.0, 14.0, 3.0),
            Rect::new(50.0, 30.0, 1.0, 1.0),
            Rect::new(80.0, 20.0, 35.0, 5.0),
            Rect::new(115.0, 18.0, 20.0, 4.0),
        ];
        let Ok(mut a) = Canvas::new(128, 64, 1.0) else { return };
        let Ok(mut b) = Canvas::new(128, 64, 1.0) else { return };
        for c in [&mut a, &mut b] {
            c.begin_frame(None);
            c.clear(Color::rgb(0x20262c));
            c.push_clip(Rect::new(8.0, 8.0, 112.0, 48.0));
        }
        for col in [Color::rgb(0xd4e288), Color::rgb(0x55aaff).with_alpha(120)] {
            for &r in &rects {
                a.fill_rect(r, col);
            }
            b.fill_solid_rects(&rects, col);
        }
        assert_eq!(a.pixmap.data(), b.pixmap.data(), "fill_solid_rects must be bit-identical to fill_rect");
    }

    #[test]
    fn fill_solid_rrects_matches_fill_rrect() {
        let rects = [
            Rect::new(10.0, 10.0, 13.0, 19.0),
            Rect::new(26.0, 10.0, 13.0, 19.0),
            Rect::new(42.0, 10.0, 13.0, 19.0),
            Rect::new(58.0, 10.0, 13.0, 19.0),
            Rect::new(108.0, 10.0, 13.0, 19.0),
        ];
        let Ok(mut a) = Canvas::new(128, 64, 1.0) else { return };
        let Ok(mut b) = Canvas::new(128, 64, 1.0) else { return };
        for c in [&mut a, &mut b] {
            c.begin_frame(None);
            c.clear(Color::rgb(0x20262c));
            c.push_clip(Rect::new(8.0, 8.0, 110.0, 48.0));
        }
        let col = Color::rgb(0x4a4e52);
        for &r in &rects {
            a.fill_rrect(r, 3.0, col);
        }
        b.fill_solid_rrects(&rects, 3.0, col);
        assert_eq!(a.pixmap.data(), b.pixmap.data(), "fill_solid_rrects must be bit-identical to fill_rrect");
    }

    #[test]
    fn blend_glyph_sse2_matches_scalar() {
        let div = |x: u32| (x * 0x8081) >> 23;
        let samples = [0u8, 1, 7, 63, 127, 128, 191, 254, 255];
        let mut cov = Vec::new();
        for &r in &samples {
            for &g in &samples {
                cov.push([r, g, r ^ g, 0]);
            }
        }
        let w = 19i32;
        let h = (cov.len() as i32) / w;
        cov.truncate((w * h) as usize);
        let row_spans = glyph_row_spans(&cov, w, h);
        let glyph = GlyphCoverage { x0: 0, y0: 0, w, h, cov: cov.clone(), row_spans };
        let col = Color::rgb(0xd4a852);

        // 1) RGBA Pixmap target
        let Ok(mut c) = Canvas::new(32, 16, 1.0) else { return };
        for (idx, chunk) in c.pixmap.data_mut().as_chunks_mut::<4>().0.iter_mut().enumerate() {
            *chunk = [(idx * 17) as u8, (idx * 31) as u8, (idx * 53) as u8, if idx % 3 == 0 { 180 } else { 255 }];
        }
        let mut expected = c.pixmap.data().to_vec();
        for y in 0..h {
            for x in 0..w {
                let cv = cov[(y * w + x) as usize];
                if cv == [0, 0, 0, 0] {
                    continue;
                }
                let off = (((y + 2) as usize) * 32 + (x + 3) as usize) * 4;
                let d = &mut expected[off..off + 4];
                d[0] = div(u32::from(col.r) * u32::from(cv[0]) + u32::from(d[0]) * (255 - u32::from(cv[0]))) as u8;
                d[1] = div(u32::from(col.g) * u32::from(cv[1]) + u32::from(d[1]) * (255 - u32::from(cv[1]))) as u8;
                d[2] = div(u32::from(col.b) * u32::from(cv[2]) + u32::from(d[2]) * (255 - u32::from(cv[2]))) as u8;
            }
        }
        c.begin_frame(None);
        c.blend_glyph_at(&glyph, 3, 2, col);
        assert_eq!(c.pixmap.data(), expected.as_slice(), "RGBA SSE2 glyph blend must match scalar bit-for-bit");

        // 2) BGRA external XRGB target
        let mut buf = vec![0u32; 32 * 16];
        for (idx, px) in buf.iter_mut().enumerate() {
            *px = u32::from_ne_bytes([(idx * 19) as u8, (idx * 37) as u8, (idx * 71) as u8, 255]);
        }
        let mut expected_bgra = buf.clone();
        for y in 0..h {
            for x in 0..w {
                let cv = cov[(y * w + x) as usize];
                if cv == [0, 0, 0, 0] {
                    continue;
                }
                let idx = (y + 2) as usize * 32 + (x + 3) as usize;
                let mut d = expected_bgra[idx].to_ne_bytes();
                d[0] = div(u32::from(col.b) * u32::from(cv[2]) + u32::from(d[0]) * (255 - u32::from(cv[2]))) as u8;
                d[1] = div(u32::from(col.g) * u32::from(cv[1]) + u32::from(d[1]) * (255 - u32::from(cv[1]))) as u8;
                d[2] = div(u32::from(col.r) * u32::from(cv[0]) + u32::from(d[2]) * (255 - u32::from(cv[0]))) as u8;
                expected_bgra[idx] = u32::from_ne_bytes(d);
            }
        }
        let Ok(mut cx) = Canvas::new(1, 1, 1.0) else { return };
        cx.paint_into_xrgb(&mut buf, 32, (0, 0), 32, 16, 1.0, |c| {
            c.begin_frame(None);
            c.blend_glyph_at(&glyph, 3, 2, col);
        });
        assert_eq!(buf, expected_bgra, "BGRA SSE2 glyph blend must match scalar bit-for-bit");
    }

    #[test]
    fn aligned_simd_fills_and_copies_exact() {
        let sentinel = 0xDEAD_BEEFu32;
        let fill_v = 0x1234_5678u32;
        for off in 0..8usize {
            for w in 1..=105usize {
                let mut buf = vec![sentinel; 140];
                fill_u32_fast(&mut buf[off..off + w], fill_v);
                assert!(buf[..off].iter().all(|&x| x == sentinel), "underflow off={off} w={w}");
                assert!(buf[off..off + w].iter().all(|&x| x == fill_v), "fill off={off} w={w}");
                assert!(buf[off + w..].iter().all(|&x| x == sentinel), "overflow off={off} w={w}");
            }
        }
        let stride = 123usize; // intentionally non-multiple of 8
        let rows = 5usize;
        for off in 0..8usize {
            for w in [1usize, 3, 4, 7, 8, 13, 16, 31, 32, 64, 65, 97] {
                let mut rect_buf = vec![sentinel; stride * rows];
                fill_u32_rect_seq(&mut rect_buf, stride, 0, off, 0, rows as i32, w, fill_v);
                for r in 0..rows {
                    let row = &rect_buf[r * stride..(r + 1) * stride];
                    assert!(row[..off].iter().all(|&x| x == sentinel), "rect underflow r={r} off={off} w={w}");
                    assert!(row[off..off + w].iter().all(|&x| x == fill_v), "rect fill r={r} off={off} w={w}");
                    assert!(row[off + w..].iter().all(|&x| x == sentinel), "rect overflow r={r} off={off} w={w}");
                }
                let src: Vec<u32> = (0..w as u32).map(|i| 0xA000_0000 | i).collect();
                let mut copy_buf = vec![sentinel; stride * rows];
                copy_row_repeated(&mut copy_buf, stride, 0, off, 0, rows as i32, &src);
                for r in 0..rows {
                    let row = &copy_buf[r * stride..(r + 1) * stride];
                    assert!(row[..off].iter().all(|&x| x == sentinel), "copy underflow r={r} off={off} w={w}");
                    assert_eq!(&row[off..off + w], src.as_slice(), "copy body r={r} off={off} w={w}");
                    assert!(row[off + w..].iter().all(|&x| x == sentinel), "copy overflow r={r} off={off} w={w}");
                }
            }
        }
    }
}
