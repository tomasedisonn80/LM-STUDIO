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

/// Borrowed external little-endian `0xFFRRGGBB` (`[B, G, R, 0xFF]`) buffer bound during [`Canvas::paint_into_xrgb`].
struct ExternalTarget {
    ptr: *mut u32,
    len: usize,
    w: u32,
    h: u32,
    stride: usize,
    off: (usize, usize),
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
    /// Cached quarter-circle AA coverage masks + tight AA/solid row spans for rounded rectangles, keyed by `(rad_px.to_bits(), cr)`.
    rrect_corners: std::collections::HashMap<(u32, i32), Rc<RrectCorner>, std::hash::BuildHasherDefault<Fx>>,
    /// Cached device-pixel bounds of the innermost clip `(x0, y0, x1, y1)`, updated only on clip/scale/target/resize changes.
    top_clip_px: (i32, i32, i32, i32),
    /// Device bounds of everything drawn since the last `take_drawn` (x0, y0, x1, y1).
    drawn: Option<(i32, i32, i32, i32)>,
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
    cov: Vec<[u8; 3]>,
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

fn glyph_row_spans(cov: &[[u8; 3]], w: i32, h: i32) -> Vec<(u16, u16)> {
    let (wu, hu) = (w as usize, h as usize);
    let mut spans = Vec::with_capacity(hu);
    for y in 0..hu {
        let row = &cov[y * wu..(y + 1) * wu];
        let mut s = 0usize;
        while s < wu && row[s] == [0, 0, 0] {
            s += 1;
        }
        let mut e = wu;
        while e > s && row[e - 1] == [0, 0, 0] {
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
            top_clip_px: (0, 0, w as i32, h as i32),
            drawn: None,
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
        self.target = Some(ExternalTarget { ptr: buf.as_mut_ptr(), len: buf.len(), w, h, stride, off });
        self.sync_top_px();
        let guard = Reset(self);
        f(guard.0)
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

    /// Active surface dimensions in device pixels.
    #[inline]
    pub fn pixel_size(&self) -> (u32, u32) {
        match &self.target {
            Some(t) => (t.w, t.h),
            None => (self.pixmap.width(), self.pixmap.height()),
        }
    }

    #[inline]
    fn surface_bytes_mut(&mut self) -> (&mut [u8], usize, usize, usize, bool) {
        if let Some(t) = &self.target {
            // SAFETY: `t` borrows the slice passed to `paint_into_xrgb` exclusively for the duration of the closure.
            let bytes = unsafe { std::slice::from_raw_parts_mut(t.ptr.cast::<u8>(), t.len * 4) };
            (bytes, t.stride, t.off.0, t.off.1, true)
        } else {
            let stride = self.pixmap.width() as usize;
            (self.pixmap.data_mut(), stride, 0, 0, false)
        }
    }

    #[inline]
    fn surface_u32_mut(&mut self) -> Option<(&mut [u32], usize, usize, usize, bool)> {
        if let Some(t) = &self.target {
            // SAFETY: `t` borrows the slice passed to `paint_into_xrgb` exclusively for the duration of the closure.
            let px = unsafe { std::slice::from_raw_parts_mut(t.ptr, t.len) };
            Some((px, t.stride, t.off.0, t.off.1, true))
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
            let dst = &mut data[((oy + y as usize) * stride + ox + x0 as usize) * 4..][..n * 4];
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
            let dst = &mut data[((oy + y as usize) * stride + ox + x0 as usize) * 4..][..n * 4];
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
        let x0 = (r.x * k).floor() as i32;
        let y0 = (r.y * k).floor() as i32;
        let x1 = (r.right() * k).ceil() as i32;
        let y1 = (r.bottom() * k).ceil() as i32;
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
        let x0 = ((r.x * k).floor().max(0.0) as usize).min(pw as usize);
        let y0 = ((r.y * k).floor().max(0.0) as usize).min(ph as usize);
        let x1 = ((r.right() * k).ceil().max(0.0) as usize).min(pw as usize);
        let y1 = ((r.bottom() * k).ceil().max(0.0) as usize).min(ph as usize);
        (x0, y0, x1.saturating_sub(x0), y1.saturating_sub(y0))
    }

    /// Axis-aligned rectangle, snapped to device pixels. Bypasses the path rasterizer.
    pub fn fill_rect(&mut self, r: Rect, c: Color) {
        self.fill_rect_vgrad(r, c, c);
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
        // Pre-snap overlays once outside clips.
        let mut snapped_ov: Vec<(i32, i32, Color)> = Vec::with_capacity(overlays.len());
        for o in overlays {
            if o.c.a == 0 {
                continue;
            }
            let (ox0, ox1) = snap_span(o.x, o.w, sc);
            if ox0 < ox1 {
                snapped_ov.push((ox0, ox1, o.c));
            }
        }
        let clip_count = self.clip_count();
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
            self.mark(x0, y0, x1, y1);
            let w = (x1 - x0) as usize;
            let Some((px, stride, off_x, off_y, bgra)) = self.surface_u32_mut() else {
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
            // Build one L1-hot scanline template per unique base band color.
            let mut templates: Vec<(Color, Vec<u32>)> = Vec::with_capacity(4);
            let build_row = |bg: Color, post: Option<Color>| -> Vec<u32> {
                let bg = if bgra { swap_rb(bg) } else { bg };
                let mut row = vec![u32::from_ne_bytes([bg.r, bg.g, bg.b, bg.a]); w];
                for &(ox0, ox1, oc) in &snapped_ov {
                    let a = ox0.max(x0);
                    let b = ox1.min(x1);
                    if a >= b {
                        continue;
                    }
                    let slice = &mut row[(a - x0) as usize..(b - x0) as usize];
                    let oc = if bgra { swap_rb(oc) } else { oc };
                    if oc.a == 255 {
                        fill_u32_fast(slice, u32::from_ne_bytes([oc.r, oc.g, oc.b, 255]));
                    } else {
                        blend_row(slice, oc);
                    }
                }
                if let Some(pc) = post {
                    let pc = if bgra { swap_rb(pc) } else { pc };
                    if pc.a == 255 {
                        fill_u32_fast(&mut row, u32::from_ne_bytes([pc.r, pc.g, pc.b, 255]));
                    } else if pc.a > 0 {
                        blend_row(&mut row, pc);
                    }
                }
                row
            };
            for b in bands {
                if b.bg.a != 255 {
                    continue;
                }
                let (by0, by1) = snap_span(b.y, b.h, sc);
                let (ry0, ry1) = (by0.max(y0), by1.min(y1));
                if ry0 >= ry1 {
                    continue;
                }
                let tmpl_idx = match templates.iter().position(|(c, _)| *c == b.bg) {
                    Some(i) => i,
                    None => {
                        templates.push((b.bg, build_row(b.bg, None)));
                        templates.len() - 1
                    }
                };
                let row = &templates[tmpl_idx].1;
                let x_off = off_x + x0 as usize;
                for y in ry0..ry1 {
                    let at = (off_y + y as usize) * stride + x_off;
                    px[at..at + w].copy_from_slice(row);
                }
            }
            let mut post_templates: Vec<(Color, Vec<u32>)> = Vec::with_capacity(2);
            for b in post_bands {
                let (by0, by1) = snap_span(b.y, b.h, sc);
                let (ry0, ry1) = (by0.max(y0), by1.min(y1));
                if ry0 >= ry1 {
                    continue;
                }
                let x_off = off_x + x0 as usize;
                if b.bg.a == 255 {
                    let c = if bgra { swap_rb(b.bg) } else { b.bg };
                    let v = u32::from_ne_bytes([c.r, c.g, c.b, 255]);
                    for y in ry0..ry1 {
                        let at = (off_y + y as usize) * stride + x_off;
                        fill_u32_fast(&mut px[at..at + w], v);
                    }
                } else if b.bg.a > 0 {
                    // Semi-transparent post band (e.g. gap line drawn over existing row): blend onto current pixels
                    // or reuse cached row if it matches the base band's color.
                    let key = b.bg;
                    let idx = match post_templates.iter().position(|(c, _)| *c == key) {
                        Some(i) => Some(i),
                        None if templates.len() == 1 => {
                            let mut row = templates[0].1.clone();
                            let c = if bgra { swap_rb(b.bg) } else { b.bg };
                            blend_row(&mut row, c);
                            post_templates.push((key, row));
                            Some(post_templates.len() - 1)
                        }
                        None => None,
                    };
                    if let Some(i) = idx {
                        let row = &post_templates[i].1;
                        for y in ry0..ry1 {
                            let at = (off_y + y as usize) * stride + x_off;
                            px[at..at + w].copy_from_slice(row);
                        }
                    } else {
                        let c = if bgra { swap_rb(b.bg) } else { b.bg };
                        for y in ry0..ry1 {
                            let at = (off_y + y as usize) * stride + x_off;
                            blend_row(&mut px[at..at + w], c);
                        }
                    }
                }
            }
        }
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
                let mut idx = (oy + y0 as usize) * stride + ox + x0u;
                if w == 1 {
                    for _ in y0..y1 {
                        px[idx] = v;
                        idx += stride;
                    }
                } else if w <= 4 {
                    for _ in y0..y1 {
                        for p in &mut px[idx..idx + w] {
                            *p = v;
                        }
                        idx += stride;
                    }
                } else {
                    for _ in y0..y1 {
                        fill_u32_fast(&mut px[idx..idx + w], v);
                        idx += stride;
                    }
                }
            } else if top.a > 0 {
                let mut idx = (oy + y0 as usize) * stride + ox + x0u;
                for _ in y0..y1 {
                    blend_row(&mut px[idx..idx + w], top);
                    idx += stride;
                }
            }
            return;
        }
        let inv_span = 1.0 / span;
        let mut idx = (oy + y0 as usize) * stride + ox + x0u;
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
                let i = ((oy + y as usize) * stride + ox + x as usize) * 4;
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
        if fill.a == 255 && border.a == 255 && self.cover.is_none() && inner.w * inner.h >= 4096.0 {
            let sc = self.scale;
            let (ix0, ix1) = snap_span(inner.x, inner.w, sc);
            let (iy0, iy1) = snap_span(inner.y, inner.h, sc);
            let irad = inner_radius.max(0.0).min(inner.w * 0.5).min(inner.h * 0.5);
            let icr = if irad * sc <= 0.35 {
                0
            } else {
                ((irad * sc).ceil() as i32).min((ix1 - ix0) / 2).min((iy1 - iy0) / 2)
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
        let cr = (rad_px.ceil() as i32).min((rx1 - rx0) / 2).min((ry1 - ry0) / 2);
        if cr <= 0 {
            self.fill_px((rx0, rx1), (ry0, ry1), top, bottom);
            return;
        }
        let flat = top == bottom;
        let clip_count = self.clip_count();
        let div = |x: u32| (x * 0x8081) >> 23;
        if cr <= 64 {
            let key = (rad_px.to_bits(), cr);
            let corner: Rc<RrectCorner> = if let Some(m) = self.rrect_corners.get(&key) {
                m.clone()
            } else {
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
                if self.rrect_corners.len() >= 256 {
                    self.rrect_corners.clear();
                }
                self.rrect_corners.insert(key, m.clone());
                m
            };
            let cu = cr as usize;
            let mask = &corner.cov;
            let spans = &corner.spans;
            let cover = self.cover;
            // Dedicated branch-free single-pass fast path for uncovered flat opaque rounded rectangles (95%+ of boxes):
            if flat && top.a == 255 && cover.is_none() {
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
                    let c = if bgra { swap_rb(top) } else { top };
                    let v = u32::from_ne_bytes([c.r, c.g, c.b, 255]);
                    let (cr_r, cr_g, cr_b) = (u32::from(c.r), u32::from(c.g), u32::from(c.b));
                    let mid_y0 = y0.max(ry0 + cr);
                    let mid_y1 = y1.min(ry1 - cr);
                    if mid_y0 < mid_y1 {
                        let w = (x1 - x0) as usize;
                        let mut idx = (oy + mid_y0 as usize) * stride + ox + x0 as usize;
                        if w <= 4 {
                            for _ in mid_y0..mid_y1 {
                                for p in &mut px[idx..idx + w] {
                                    *p = v;
                                }
                                idx += stride;
                            }
                        } else {
                            for _ in mid_y0..mid_y1 {
                                fill_u32_fast(&mut px[idx..idx + w], v);
                                idx += stride;
                            }
                        }
                    }
                    let paint_band = |px: &mut [u32], by0: i32, by1: i32, is_bot: bool| {
                        for y in by0..by1 {
                            let my = if is_bot { (ry1 - 1 - y) as usize } else { (y - ry0) as usize };
                            let (aa_s, sol_s) = spans[my];
                            let (aa_i, sol_i) = (i32::from(aa_s), i32::from(sol_s));
                            let row_base = (oy + y as usize) * stride + ox;
                            let sx0 = (rx0 + sol_i).max(x0);
                            let sx1 = (rx1 - sol_i).min(x1);
                            if sx0 < sx1 {
                                let sw = (sx1 - sx0) as usize;
                                let row = &mut px[row_base + sx0 as usize..row_base + sx1 as usize];
                                if sw <= 4 {
                                    for p in row {
                                        *p = v;
                                    }
                                } else {
                                    fill_u32_fast(row, v);
                                }
                            }
                            if aa_i < sol_i {
                                let mrow = &mask[my * cu..(my + 1) * cu];
                                let lx0 = (rx0 + aa_i).max(x0);
                                let lx1 = (rx0 + sol_i).min(x1);
                                for x in lx0..lx1 {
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
                                let rx_a0 = (rx1 - sol_i).max(x0);
                                let rx_a1 = (rx1 - aa_i).min(x1);
                                for x in rx_a0..rx_a1 {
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
            // Fast single-pass path for opaque vertical gradients and covered opaque rounded rectangles:
            if top.a == 255 && bottom.a == 255 {
                let inv_span = 1.0 / (ry1 - ry0).max(1) as f32;
                let fill_span = |px: &mut [u32], row_base: usize, a: i32, b: i32, v: u32| {
                    let w = (b - a) as usize;
                    let row = &mut px[row_base + a as usize..row_base + b as usize];
                    if w == 1 {
                        row[0] = v;
                    } else if w <= 4 {
                        for p in row {
                            *p = v;
                        }
                    } else {
                        fill_u32_fast(row, v);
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
                                    let mut idx = (oy + mid_y0 as usize) * stride + ox + x0 as usize;
                                    if w <= 4 {
                                        for _ in mid_y0..mid_y1 {
                                            for p in &mut px[idx..idx + w] {
                                                *p = flat_v;
                                            }
                                            idx += stride;
                                        }
                                    } else {
                                        for _ in mid_y0..mid_y1 {
                                            fill_u32_fast(&mut px[idx..idx + w], flat_v);
                                            idx += stride;
                                        }
                                    }
                                }
                                Some((hx0, hy0, hx1, hy1)) => {
                                    let b0 = hy0.clamp(mid_y0, mid_y1);
                                    let b1 = hy1.clamp(mid_y0, mid_y1);
                                    for y in mid_y0..b0 {
                                        fill_span(px, (oy + y as usize) * stride + ox, x0, x1, flat_v);
                                    }
                                    for y in b0..b1 {
                                        let rb = (oy + y as usize) * stride + ox;
                                        if x0 < hx0 {
                                            fill_span(px, rb, x0, hx0, flat_v);
                                        }
                                        if hx1 < x1 {
                                            fill_span(px, rb, hx1, x1, flat_v);
                                        }
                                    }
                                    for y in b1..mid_y1 {
                                        fill_span(px, (oy + y as usize) * stride + ox, x0, x1, flat_v);
                                    }
                                }
                            }
                        } else {
                            for y in mid_y0..mid_y1 {
                                let c = top_s.mix(bot_s, ((y - ry0) as f32 * inv_span).clamp(0.0, 1.0));
                                let v = u32::from_ne_bytes([c.r, c.g, c.b, 255]);
                                let rb = (oy + y as usize) * stride + ox;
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
                            let row_base = (oy + y as usize) * stride + ox;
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
                        let row = &mut data[((oy + y as usize) * stride + ox + x0 as usize) * 4..((oy + y as usize) * stride + ox + x1 as usize) * 4];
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
                    let row = &mut data[((oy + y as usize) * stride + ox + x0 as usize) * 4..((oy + y as usize) * stride + ox + x1 as usize) * 4];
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
                    let off = ((oy + y0 as usize) * stride_px + xu) * 4;
                    blend_px(&mut data[off..off + 4], c, cov);
                    continue;
                }
                // Top partial pixel.
                let mut mid_y0 = y0;
                let top_cov = (((y0 + 1) as f32 - yt).clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
                if top_cov < 255 {
                    let off = ((oy + y0 as usize) * stride_px + xu) * 4;
                    blend_px(&mut data[off..off + 4], c, top_cov);
                    mid_y0 = y0 + 1;
                }
                // Bottom partial pixel.
                let mut mid_y1 = y1;
                let bot_cov = ((yb - (y1 - 1) as f32).clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
                if bot_cov < 255 && y1 - 1 >= mid_y0 {
                    let off = ((oy + (y1 - 1) as usize) * stride_px + xu) * 4;
                    blend_px(&mut data[off..off + 4], c, bot_cov);
                    mid_y1 = y1 - 1;
                }
                // Solid middle span.
                if mid_y0 < mid_y1 {
                    if c.a == 255 {
                        let px_bytes = [c.r, c.g, c.b, 255];
                        let mut off = ((oy + mid_y0 as usize) * stride_px + xu) * 4;
                        for _ in mid_y0..mid_y1 {
                            data[off..off + 4].copy_from_slice(&px_bytes);
                            off += stride;
                        }
                    } else {
                        let mut off = ((oy + mid_y0 as usize) * stride_px + xu) * 4;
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
        if radius <= 2.5 && c.a == 255 && (r.w > 40.0 || r.h > 40.0) {
            // Square-cornered outline from four native rects.
            self.fill_rect(Rect::new(r.x, r.y, r.w, width), c);
            self.fill_rect(Rect::new(r.x, r.bottom() - width, r.w, width), c);
            self.fill_rect(Rect::new(r.x, r.y + width, width, r.h - 2.0 * width), c);
            self.fill_rect(Rect::new(r.right() - width, r.y + width, width, r.h - 2.0 * width), c);
            return;
        }
        let r = r.inset(width / 2.0);
        if let Some(path) = rrect_path(r, radius) {
            self.stroke(&path, width, c);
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
        let ix = (x0 * k).floor() as i32;
        let iy = (y0 * k).floor() as i32;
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
        if let Some(path) = poly_path(pts, false) {
            self.stroke(&path, width, c);
        }
    }

    pub fn fill_polygon(&mut self, pts: &[(f32, f32)], c: Color) {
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
        let ix = (cx * k).floor() as i32;
        let iy = (cy * k).floor() as i32;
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
        let ix = (cx * k).floor() as i32;
        let iy = (cy * k).floor() as i32;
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

    /// Draw `s` with its text cell's top-left at (x, y). Returns the advance width.
    pub fn text(&mut self, f: Font, x: f32, y: f32, c: Color, s: &str) -> f32 {
        let k = self.scale;
        let (xi, yi) = (fast_round_i32(x * k), fast_round_i32(y * k));
        let (w, h) = self.text.extent(f, k, s);
        let (pw, ph) = self.pixel_size();
        for i in 0..self.clip_count() {
            let clip = self.clip_at(i);
            if clip.0 >= clip.2 || clip.1 >= clip.3 || xi > clip.2 || yi > clip.3 || xi + w + 8 < clip.0 || yi + h + 4 < clip.1 {
                continue;
            }
            // Glyphs overhang their cell (italics, descenders, ClearType fringes): mark generously.
            self.mark((xi - h).max(clip.0), (yi - h).max(clip.1), (xi + w + h).min(clip.2), (yi + 2 * h).min(clip.3));
            let mut surf = if let Some(t) = &self.target {
                // SAFETY: `t` borrows the external buffer exclusively for `paint_into_xrgb`.
                let data = unsafe { std::slice::from_raw_parts_mut(t.ptr.cast::<u8>(), t.len * 4) };
                text::Surface { data, w: pw as i32, h: ph as i32, stride: t.stride, off_x: t.off.0, off_y: t.off.1, bgra: true }
            } else {
                text::Surface { data: self.pixmap.data_mut(), w: pw as i32, h: ph as i32, stride: pw as usize, off_x: 0, off_y: 0, bgra: false }
            };
            self.text.draw(&mut surf, clip, f, k, xi, yi, c, s, false);
        }
        w as f32 / k
    }

    /// Text centered in `r` (both axes, by the cell box).
    pub fn text_center(&mut self, f: Font, r: Rect, c: Color, s: &str) {
        let w = self.text_width(f, s);
        let h = self.line_height(f);
        self.text(f, fast_round_i32(r.cx() - w * 0.5) as f32, fast_round_i32(r.cy() - h * 0.5) as f32, c, s);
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
        self.text(f, x, y, c, s)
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
        let h = self.line_height(f);
        self.push_clip(Rect::new(x - 2.0, y - 4.0, max_w + 2.0, h + 8.0));
        self.text(f, x, y, c, s);
        self.pop_clip();
    }

    /// Text right-aligned to `right`.
    pub fn text_right(&mut self, f: Font, right: f32, y: f32, c: Color, s: &str) {
        let w = self.text_width(f, s);
        self.text(f, right - w, y, c, s);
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
                text::Surface { data, w: pw as i32, h: ph as i32, stride: t.stride, off_x: t.off.0, off_y: t.off.1, bgra: true }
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
        let dx = (ox * sc).floor() as i32;
        let dy = (oy * sc).floor() as i32;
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
            self.glyphs.insert(key, cov.clone(), cov.cov.len() * 3 + 64);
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
            self.glyphs.insert(key, cov.clone(), cov.cov.len() * 3 + 64);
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
        let sx0 = (ext.x * sc).floor() as i32 - 1;
        let sy0 = (ext.y * sc).floor() as i32 - 1;
        let sx1 = (ext.right() * sc).ceil() as i32 + 2;
        let sy1 = (ext.bottom() * sc).ceil() as i32 + 2;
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
            let dst = &mut data[((oy + y as usize) * stride + ox + rx0 as usize) * 4..][..n * 4];
            let dst_px = dst.as_chunks_mut::<4>().0;
            if bgra {
                for (d, s) in dst_px.iter_mut().zip(src) {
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
                for (d, s) in dst_px.iter_mut().zip(src) {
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
        self.glyphs.insert(key, cov.clone(), cov.cov.len() * 3 + 64);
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
            if bgra {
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
                    let dst = &mut data[((oy + y as usize) * stride + ox + rx0 as usize) * 4..][..n * 4];
                    for (d, cv) in dst.as_chunks_mut::<4>().0.iter_mut().zip(src) {
                        if *cv == [0, 0, 0] {
                            continue;
                        }
                        let al0 = u32::from(cv[2]);
                        let al1 = u32::from(cv[1]);
                        let al2 = u32::from(cv[0]);
                        d[0] = div(fg[0] * al0 + u32::from(d[0]) * (255 - al0)) as u8;
                        d[1] = div(fg[1] * al1 + u32::from(d[1]) * (255 - al1)) as u8;
                        d[2] = div(fg[2] * al2 + u32::from(d[2]) * (255 - al2)) as u8;
                    }
                }
            } else {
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
                    let dst = &mut data[((oy + y as usize) * stride + ox + rx0 as usize) * 4..][..n * 4];
                    for (d, cv) in dst.as_chunks_mut::<4>().0.iter_mut().zip(src) {
                        if *cv == [0, 0, 0] {
                            continue;
                        }
                        let al0 = u32::from(cv[0]);
                        let al1 = u32::from(cv[1]);
                        let al2 = u32::from(cv[2]);
                        d[0] = div(fg[0] * al0 + u32::from(d[0]) * (255 - al0)) as u8;
                        d[1] = div(fg[1] * al1 + u32::from(d[1]) * (255 - al1)) as u8;
                        d[2] = div(fg[2] * al2 + u32::from(d[2]) * (255 - al2)) as u8;
                    }
                }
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
                let dst = &mut data[((oy + y as usize) * stride + ox + rx0 as usize) * 4..][..n * 4];
                for (d, cv) in dst.as_chunks_mut::<4>().0.iter_mut().zip(src) {
                    if *cv == [0, 0, 0] {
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
                let dst = &mut data[((oy + y as usize) * stride + ox + x0 as usize) * 4..((oy + y as usize) * stride + ox + x1 as usize) * 4];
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
            let row_base = (oy + y as usize) * stride + ox;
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
                let s = (t.off.1 + y + row) * t.stride + t.off.0 + x;
                let dst = &mut out[row * w..(row + 1) * w];
                for (o, &v) in dst.iter_mut().zip(&src[s..s + w]) {
                    *o = v & 0x00ff_ffff;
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
                let s = (t.off.1 + row) * t.stride + t.off.0 + x;
                for (o, &v) in dst.iter_mut().zip(&src[s..s + w]) {
                    *o = v & 0x00ff_ffff;
                }
            }
            return;
        }
        let stride = self.pixmap.width() as usize;
        let data = self.pixmap.data();
        // SAFETY: a u32 view of whole RGBA pixels; an unaligned head (not expected) takes the per-byte path.
        let (head, px, _) = unsafe { data.align_to::<u32>() };
        #[cfg(target_arch = "x86_64")]
        let use_avx2 = head.is_empty() && std::is_x86_feature_detected!("avx2");
        for row in y..y + h {
            let d = (row + oy) * out_stride + x + ox;
            let Some(dst) = out.get_mut(d..d + w) else { return };
            if head.is_empty() && cfg!(target_endian = "little") {
                let src = &px[row * stride + x..row * stride + x + w];
                #[cfg(target_arch = "x86_64")]
                if use_avx2 {
                    // SAFETY: AVX2 feature detection succeeded above and src.len() == dst.len().
                    unsafe {
                        rgba_to_xrgb_avx2(src, dst);
                    }
                    continue;
                }
                // Bytes R G B A read as a little-endian word: swap R and B, drop A (the compiler vectorizes this).
                for (o, &v) in dst.iter_mut().zip(src) {
                    *o = ((v & 0xff) << 16) | (v & 0xff00) | ((v >> 16) & 0xff);
                }
            } else {
                for (o, p) in dst.iter_mut().zip(data[(row * stride + x) * 4..(row * stride + x + w) * 4].as_chunks::<4>().0) {
                    *o = (u32::from(p[0]) << 16) | (u32::from(p[1]) << 8) | u32::from(p[2]);
                }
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
            let line = &mut data[((oy + row) * stride + ox + x) * 4..((oy + row) * stride + ox + x + w) * 4];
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
                let row = &mut data[((oy + y) * stride + ox + x0 as usize) * 4..((oy + y) * stride + ox + x1 as usize) * 4];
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
            let line = &mut data[((oy + l.y + row) * stride + ox + l.x) * 4..((oy + l.y + row) * stride + ox + l.x + l.w) * 4];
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
                let row = &mut data[((oy + y as usize) * stride + ox + x0 as usize) * 4..((oy + y as usize) * stride + ox + x1 as usize) * 4];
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
    while i + 8 <= n {
        unsafe {
            let v = _mm256_loadu_si256(sp.add(i).cast::<__m256i>());
            let out = _mm256_shuffle_epi8(v, mask);
            _mm256_storeu_si256(dp.add(i).cast::<__m256i>(), out);
        }
        i += 8;
    }
    while i < n {
        let v = src[i];
        dst[i] = ((v & 0xff) << 16) | (v & 0xff00) | ((v >> 16) & 0xff);
        i += 1;
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn fill_u32_avx2(dst: &mut [u32], v: u32) {
    use std::arch::x86_64::*;
    let n = dst.len();
    let p = dst.as_mut_ptr();
    let vec = _mm256_set1_epi32(v as i32);
    let mut i = 0;
    while i + 32 <= n {
        unsafe {
            _mm256_storeu_si256(p.add(i).cast::<__m256i>(), vec);
            _mm256_storeu_si256(p.add(i + 8).cast::<__m256i>(), vec);
            _mm256_storeu_si256(p.add(i + 16).cast::<__m256i>(), vec);
            _mm256_storeu_si256(p.add(i + 24).cast::<__m256i>(), vec);
        }
        i += 32;
    }
    while i + 8 <= n {
        unsafe {
            _mm256_storeu_si256(p.add(i).cast::<__m256i>(), vec);
        }
        i += 8;
    }
    while i < n {
        unsafe {
            *p.add(i) = v;
        }
        i += 1;
    }
}

#[inline]
fn fill_u32_fast(dst: &mut [u32], v: u32) {
    #[cfg(target_arch = "x86_64")]
    if dst.len() >= 16 && std::is_x86_feature_detected!("avx2") {
        // SAFETY: AVX2 feature detected above.
        unsafe {
            fill_u32_avx2(dst, v);
        }
        return;
    }
    dst.fill(v);
}

/// Inline ties-away-from-zero round to `i32` (bit-exact to `x.round() as i32` for finite UI coordinates, without glibc `roundf@PLT`).
#[inline(always)]
fn fast_round_i32(x: f32) -> i32 {
    let d = f64::from(x);
    (d + 0.5_f64.copysign(d)) as i32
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
fn blend_cov_row(row: &mut [[u8; 4]], cov: &[u8], c: Color) {
    let ca = u32::from(c.a);
    let div = |x: u32| (x * 0x8081) >> 23;
    #[cfg(target_arch = "x86_64")]
    let (row, cov) = {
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

/// Move the pixels of the device area `(x0, y0, x1, y1)` of an image (`stride` pixels a row) by `dx`, `dy`, except
/// those in the `keep` areas, as [`Canvas::shift`] does; also for a window buffer holding the same picture, so it
/// can follow the canvas.
pub fn shift_pixels<T: Copy>(data: &mut [T], stride: usize, (x0, y0, x1, y1): (i32, i32, i32, i32), dx: i32, dy: i32, keep: &[(i32, i32, i32, i32)]) {
    // The destination pixels that have a source inside the area.
    let (dx0, dx1) = (x0.max(x0 + dx), x1.min(x1 + dx));
    let (dy0, dy1) = (y0.max(y0 + dy), y1.min(y1 + dy));
    if dx0 >= dx1 || dy0 >= dy1 {
        return;
    }
    let mut kept_rects: Vec<(i32, i32, i32, i32)> = Vec::new();
    let mut kept_px: Vec<T> = Vec::new();
    for k in keep {
        let r = (k.0.max(x0), k.1.max(y0), k.2.min(x1), k.3.min(y1));
        if r.0 < r.2 && r.1 < r.3 {
            let w = (r.2 - r.0) as usize;
            let h = (r.3 - r.1) as usize;
            kept_px.reserve(w * h);
            for y in r.1..r.3 {
                let at = y as usize * stride + r.0 as usize;
                kept_px.extend_from_slice(&data[at..at + w]);
            }
            kept_rects.push(r);
        }
    }
    let n = (dx1 - dx0) as usize;
    if dy > 0 {
        for y in (dy0..dy1).rev() {
            let src = (y - dy) as usize * stride + (dx0 - dx) as usize;
            data.copy_within(src..src + n, y as usize * stride + dx0 as usize);
        }
    } else {
        for y in dy0..dy1 {
            let src = (y - dy) as usize * stride + (dx0 - dx) as usize;
            data.copy_within(src..src + n, y as usize * stride + dx0 as usize);
        }
    }
    let mut off = 0;
    for r in kept_rects {
        let w = (r.2 - r.0) as usize;
        for y in r.1..r.3 {
            let at = y as usize * stride + r.0 as usize;
            data[at..at + w].copy_from_slice(&kept_px[off..off + w]);
            off += w;
        }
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
}
