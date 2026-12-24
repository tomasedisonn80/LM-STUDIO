// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Keyboard Splitter: up to 16 zones of the keyboard and of velocity, each played on its own output, in the manner
//! of VFX Keyboard Splitter. A zone's two drawn curves say how loud each key and each velocity plays in it.

use os_engine::effects::knob::{choice, knob, switch, Knob, Unit};
use os_theme::design::lemon as brand;
use os_ui::{Canvas, Color, Font, Rect};

use super::color_mapper::NUMBERS;
use super::{changed, draw_bytes, inside, kept, pass_shape, Block, Chance, Event, Events, Held, Note, Tool, KEYS};
use crate::live::Live;
use crate::page::Part;
use crate::{view, Control, Stroke};

const ZONES: usize = 16;
const LONG: usize = 128;
/// A zone's curves: 128 keys, then 128 velocities.
const SIZE_OF_ZONES: usize = ZONES * 2 * LONG;

#[rustfmt::skip]
const TRANSPOSE: [(&str, &str); ZONES] = [("transpose1", "Zone 1 transpose"), ("transpose2", "Zone 2 transpose"), ("transpose3", "Zone 3 transpose"), ("transpose4", "Zone 4 transpose"), ("transpose5", "Zone 5 transpose"), ("transpose6", "Zone 6 transpose"), ("transpose7", "Zone 7 transpose"), ("transpose8", "Zone 8 transpose"), ("transpose9", "Zone 9 transpose"), ("transpose10", "Zone 10 transpose"), ("transpose11", "Zone 11 transpose"), ("transpose12", "Zone 12 transpose"), ("transpose13", "Zone 13 transpose"), ("transpose14", "Zone 14 transpose"), ("transpose15", "Zone 15 transpose"), ("transpose16", "Zone 16 transpose")];
#[rustfmt::skip]
const RANDOM: [(&str, &str); ZONES] = [("random1", "Zone 1 random"), ("random2", "Zone 2 random"), ("random3", "Zone 3 random"), ("random4", "Zone 4 random"), ("random5", "Zone 5 random"), ("random6", "Zone 6 random"), ("random7", "Zone 7 random"), ("random8", "Zone 8 random"), ("random9", "Zone 9 random"), ("random10", "Zone 10 random"), ("random11", "Zone 11 random"), ("random12", "Zone 12 random"), ("random13", "Zone 13 random"), ("random14", "Zone 14 random"), ("random15", "Zone 15 random"), ("random16", "Zone 16 random")];
#[rustfmt::skip]
const ABSOLUTE: [(&str, &str); ZONES] = [("absolute1", "Zone 1 absolute velocity"), ("absolute2", "Zone 2 absolute velocity"), ("absolute3", "Zone 3 absolute velocity"), ("absolute4", "Zone 4 absolute velocity"), ("absolute5", "Zone 5 absolute velocity"), ("absolute6", "Zone 6 absolute velocity"), ("absolute7", "Zone 7 absolute velocity"), ("absolute8", "Zone 8 absolute velocity"), ("absolute9", "Zone 9 absolute velocity"), ("absolute10", "Zone 10 absolute velocity"), ("absolute11", "Zone 11 absolute velocity"), ("absolute12", "Zone 12 absolute velocity"), ("absolute13", "Zone 13 absolute velocity"), ("absolute14", "Zone 14 absolute velocity"), ("absolute15", "Zone 15 absolute velocity"), ("absolute16", "Zone 16 absolute velocity")];

static KNOBS: [Knob; 1 + 3 * ZONES] = {
    let mut all = [choice("zone", "Zone shown", "ZONE", &NUMBERS, 0); 1 + 3 * ZONES];
    let mut i = 0;
    while i < ZONES {
        all[1 + i] = knob(TRANSPOSE[i].0, TRANSPOSE[i].1, "TRANSPOSE", (-48, 48), 0, Unit::Linear(1.0, 0, " st"));
        all[1 + ZONES + i] = switch(RANDOM[i].0, RANDOM[i].1, "", 0);
        all[1 + 2 * ZONES + i] = switch(ABSOLUTE[i].0, ABSOLUTE[i].1, "", 0);
        i += 1;
    }
    all
};

/// Every zone's own controls, where the zone shown has them on the page.
const OWN: &[Control] = &{
    let mut all = [const { Control::Tab(0) }; 3 * ZONES];
    let mut i = 0;
    while i < ZONES {
        all[3 * i] = Control::Knob { id: TRANSPOSE[i].0, cx: 52.0, cy: 298.0, r: 18.0, caption: "TRANSPOSE", bipolar: true };
        all[3 * i + 1] = Control::Switch { id: RANDOM[i].0, x: 108.0, y: 286.0, name: "Random" };
        all[3 * i + 2] = Control::Switch { id: ABSOLUTE[i].0, x: 108.0, y: 308.0, name: "Absolute velocity" };
        i += 1;
    }
    all
};
const SHOWN: [Control; 3 * ZONES] = {
    let mut all = [const { Control::Tab(0) }; 3 * ZONES];
    let mut i = 0;
    while i < 3 * ZONES {
        all[i] = Control::When { setting: 0, values: 1 << (i / 3), control: &OWN[i] };
        i += 1;
    }
    all
};
const ZONE: &[Control] = &{
    let mut all = [const { Control::Tab(0) }; 3 * ZONES + 6];
    let mut i = 0;
    while i < 3 * ZONES {
        all[i] = SHOWN[i];
        i += 1;
    }
    all[i] = Control::Names { id: "zone", rect: Rect::new(8.0, 8.0, 608.0, 20.0), cols: 16, names: &NUMBERS };
    all[i + 1] = Control::Graph {
        id: "keys",
        rect: Rect::new(8.0, 34.0, 400.0, 200.0),
        help: "Draw how loud each key plays in this zone; right-click takes keys out",
        draw: graph::<0>,
        edit: edit::<0>,
    };
    all[i + 2] = Control::Graph {
        id: "velocities",
        rect: Rect::new(416.0, 34.0, 200.0, 200.0),
        help: "Draw how loud each velocity plays in this zone; right-click brings it back",
        draw: graph::<1>,
        edit: edit::<1>,
    };
    all[i + 3] = Control::Text { id: "splits", x0: 250.0, y0: 250.0, x1: 470.0, y1: 272.0, show: splits, edit: split };
    all[i + 4] = Control::Label { x: 220.0, y: 256.0, text: "SPLITS" };
    all[i + 5] = Control::Live { id: "played", rect: Rect::new(478.0, 250.0, 138.0, 22.0), draw: played };
    all
};

super::tool!(LemonKeyboardSplitter, KeyboardSplitterKind, "lemon-keyboard-splitter", b"LemonStudioKbSpl", 16,
    "Lemon Keyboard Splitter", "KEYBOARD SPLITTER", "Lemon Studio's splitter of the keyboard into zones", KNOBS,
    page 640.0 [Part::Own("ZONES", 624.0, 318.0, ZONE)],
    tool Splitter::default(),
    with { blank: Some(blank) }
);

/// A new instance: the first zone has every key, the others none, at the velocity they are played.
fn blank() -> Vec<u8> {
    let mut raw: Vec<u8> = std::iter::once(1).chain(KNOBS.iter().map(|k| k.start)).flat_map(i32::to_le_bytes).collect();
    for zone in 0..ZONES {
        raw.extend([if zone == 0 { 255 } else { 0 }; LONG]);
        raw.extend([255; LONG]);
    }
    raw
}

fn curve(raw: &[u8], zone: usize, which: usize) -> [u8; LONG] {
    let from = (2 * zone + which) * LONG;
    let mut out = [0; LONG];
    if let Some(b) = kept(raw, KNOBS.len()).get(from..from + LONG) {
        out.copy_from_slice(b);
    }
    out
}

fn graph<const WHICH: usize>(c: &mut Canvas, r: Rect, raw: &[u8], v: &[i32], mouse: Option<(f32, f32)>) {
    let shown = v[0].clamp(0, 15) as usize;
    if WHICH == 0 {
        let octaves: [f32; 10] = std::array::from_fn(|k| (k + 1) as f32 * 12.0 / 127.0);
        view::graph_grid(c, r, &octaves, &[0.5]);
    } else {
        view::graph_grid(c, r, &[0.25, 0.5, 0.75], &[0.25, 0.5, 0.75]);
    }
    let area = inside(r);
    // The other zones behind the one shown.
    for zone in (0..ZONES).filter(|z| WHICH == 0 && *z != shown).chain([shown]) {
        let values = curve(raw, zone, WHICH);
        if values.iter().all(|x| *x == 0) && zone != shown {
            continue;
        }
        let of = |x: f32| f32::from(values[(x * 127.0).round() as usize]) / 255.0;
        if zone == shown {
            for i in 0..area.w as usize {
                let h = area.h * of(i as f32 / area.w);
                c.fill_rect(Rect::new(area.x + i as f32, area.bottom() - h, 1.0, h), brand::MAIN.with_alpha(45));
            }
        }
        view::graph_line(c, r, if zone == shown { brand::MAIN } else { brand::TEXT.with_alpha(60) }, of);
    }
    if let Some((x, _)) = mouse {
        let k = (x * 127.0).round() as usize;
        let ink: Color = brand::TEXT;
        let name = if WHICH == 0 { KEYS[k].to_string() } else { k.to_string() };
        c.text(Font::new(11), area.x + 4.0, area.y + 2.0, ink, &name);
    }
}

fn edit<const WHICH: usize>(raw: &[u8], v: &[i32], s: &mut Stroke) -> Option<Vec<u8>> {
    let from = (2 * v[0].clamp(0, 15) as usize + WHICH) * LONG;
    Some(changed(raw, KNOBS.len(), SIZE_OF_ZONES, |b| {
        draw_bytes(&mut b[from..from + LONG], s, if WHICH == 0 { 0 } else { 255 });
    }))
}

/// Where the zones start, when each has its own stretch of keys at full level.
fn splits(raw: &[u8]) -> (String, String) {
    let zones: Vec<Option<(usize, usize)>> = (0..ZONES)
        .map(|z| {
            let c = curve(raw, z, 0);
            let from = c.iter().position(|x| *x > 0)?;
            Some((from, c.iter().rposition(|x| *x > 0)?))
        })
        .take_while(Option::is_some)
        .collect();
    let names: Vec<&str> = zones.iter().skip(1).flatten().map(|z| KEYS[z.0]).collect();
    (names.join(" "), "Keys where the next zones start, such as C4 C5".into())
}

/// Splits the keyboard at the typed keys.
fn split(raw: &[u8], typed: &str) -> Vec<u8> {
    let mut at: Vec<usize> = typed
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter_map(|t| KEYS.iter().position(|k| k.eq_ignore_ascii_case(t)).or_else(|| t.parse().ok().filter(|k| *k < LONG)))
        .filter(|k| *k > 0)
        .collect();
    at.sort_unstable();
    at.dedup();
    at.truncate(ZONES - 1);
    changed(raw, KNOBS.len(), SIZE_OF_ZONES, |b| {
        for zone in 0..ZONES {
            let from = if zone == 0 { Some(0) } else { at.get(zone - 1).copied() };
            let to = at.get(zone).copied().unwrap_or(LONG);
            for (k, x) in b[2 * zone * LONG..][..LONG].iter_mut().enumerate() {
                *x = if from.is_some_and(|f| (f..to).contains(&k)) { 255 } else { 0 };
            }
        }
    })
}

fn played(c: &mut Canvas, r: Rect, _: &[i32], live: &Live) {
    if live.values[1] > 0.0 {
        let text = format!("{} at {:.0}", KEYS[(live.values[0] as usize).min(127)], live.values[1] * 127.0);
        c.text(Font::new(11), r.x + 6.0, r.y + 5.0, brand::TEXT, &text);
    }
}

pub struct Splitter {
    v: [i32; KNOBS.len()],
    curves: Vec<[u8; LONG]>,
    held: Held,
    chance: Chance,
    last: (u8, f32),
}

impl Default for Splitter {
    fn default() -> Self {
        let mut s = Splitter { v: std::array::from_fn(|k| KNOBS[k].start), curves: vec![[0; LONG]; 2 * ZONES], held: Held::default(), chance: Chance::new(), last: (0, 0.0) };
        s.set_state(&blank());
        s
    }
}

impl Tool for Splitter {
    fn set(&mut self, v: &[i32]) {
        self.v.copy_from_slice(v);
    }

    fn set_state(&mut self, raw: &[u8]) {
        for (i, c) in self.curves.iter_mut().enumerate() {
            *c = curve(raw, i / 2, i % 2);
        }
    }

    fn reset(&mut self) {
        self.held.clear();
    }

    fn process(&mut self, _: &Block, events: &[(u32, Event)], out: &mut Events) {
        for &(at, event) in events {
            match event {
                Event::On(n) => {
                    self.last = (n.key, n.velocity);
                    for zone in 0..ZONES {
                        let level = f32::from(self.curves[2 * zone][usize::from(n.key & 127)]) / 255.0;
                        if level == 0.0 {
                            continue;
                        }
                        let place = (n.velocity.clamp(0.0, 1.0) * 127.0).round() as usize;
                        let becomes = f32::from(self.curves[2 * zone + 1][place]) / 255.0;
                        let [transpose, random, absolute] = [0, 1, 2].map(|k| self.v[1 + k * ZONES + zone]);
                        let velocity = if random == 1 {
                            // The curves say how often it plays, not how loud.
                            if self.chance.next() >= level * becomes {
                                continue;
                            }
                            n.velocity
                        } else if absolute == 1 {
                            becomes * level
                        } else {
                            n.velocity * becomes * level
                        };
                        let Ok(key @ 0..128) = u8::try_from(i32::from(n.key) + transpose) else { continue };
                        if velocity > 0.0 {
                            out.extend(self.held.start(&n, Note { key, velocity, port: zone as u8, ..n }).map(|n| (at, Event::On(n))));
                        }
                    }
                }
                Event::Off(n, velocity) => self.held.end(at, &n, velocity, out),
                Event::Shape(n, shape, x) => pass_shape(&mut self.held, at, &n, shape, x, out),
            }
        }
    }

    fn show(&self, values: &mut [f32; crate::live::VALUES]) {
        (values[0], values[1]) = (f32::from(self.last.0), self.last.1);
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;

    #[test]
    fn typed_splits_send_each_stretch_to_its_output() {
        let mut t = Splitter::default();
        let raw = split(&blank(), "C5, C4 nothing");
        assert_eq!(splits(&raw).0, "C4 C5");
        t.set_state(&raw);
        let out = play(&mut t, &[(0, Event::On(note(47, 0))), (0, Event::On(note(48, 0))), (0, Event::On(note(60, 0))), (0, Event::On(note(127, 0)))]);
        assert_eq!(starts(&out).iter().map(|n| (n.key, n.port, n.velocity)).collect::<Vec<_>>(), [(47, 0, 0.5), (48, 1, 0.5), (60, 2, 0.5), (127, 2, 0.5)]);
        assert_eq!(ends(&play(&mut t, &[(5, Event::Off(note(60, 0), 0.0))])), 1);
    }

    #[test]
    fn a_zone_transposes_sets_velocity_and_plays_at_random() {
        let mut t = Splitter::default();
        let mut v = SPEC.start();
        v[1] = -12;
        v[1 + 2 * ZONES] = 1;
        t.set(&v);
        t.curves[1][64] = 51;
        let n = starts(&play(&mut t, &[(0, Event::On(note(60, 0)))]))[0];
        assert_eq!((n.key, n.velocity), (48, 0.2));
        (v[1 + ZONES], v[1 + 2 * ZONES]) = (1, 0);
        t.set(&v);
        t.curves[1][64] = 128;
        let hits = (0..400).filter(|_| !starts(&play(&mut t, &[(0, Event::On(note(60, 0)))])).is_empty()).count();
        assert!((150..250).contains(&hits), "{hits}");
    }
}
