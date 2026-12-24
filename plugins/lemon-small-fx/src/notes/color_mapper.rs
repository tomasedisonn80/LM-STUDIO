// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Color Mapper: sends each note colour to one of 16 outputs, and can give it another colour on the way, in the
//! manner of VFX Color Mapper.

use os_engine::effects::knob::{choice, Knob};
use os_ui::Rect;

use super::{pass_shape, Event, Events, Held, Note, Tool};
use crate::page::Part;
use crate::Control;

pub(crate) const NUMBERS: [&str; 16] = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16"];
const PORTS: [(&str, &str); 16] = [
    ("port1", "Color 1 output"), ("port2", "Color 2 output"), ("port3", "Color 3 output"), ("port4", "Color 4 output"),
    ("port5", "Color 5 output"), ("port6", "Color 6 output"), ("port7", "Color 7 output"), ("port8", "Color 8 output"),
    ("port9", "Color 9 output"), ("port10", "Color 10 output"), ("port11", "Color 11 output"), ("port12", "Color 12 output"),
    ("port13", "Color 13 output"), ("port14", "Color 14 output"), ("port15", "Color 15 output"), ("port16", "Color 16 output"),
];
const COLORS: [(&str, &str); 16] = [
    ("color1", "Color 1 becomes"), ("color2", "Color 2 becomes"), ("color3", "Color 3 becomes"), ("color4", "Color 4 becomes"),
    ("color5", "Color 5 becomes"), ("color6", "Color 6 becomes"), ("color7", "Color 7 becomes"), ("color8", "Color 8 becomes"),
    ("color9", "Color 9 becomes"), ("color10", "Color 10 becomes"), ("color11", "Color 11 becomes"), ("color12", "Color 12 becomes"),
    ("color13", "Color 13 becomes"), ("color14", "Color 14 becomes"), ("color15", "Color 15 becomes"), ("color16", "Color 16 becomes"),
];

static KNOBS: [Knob; 32] = {
    let mut all = [choice("", "", "", &NUMBERS, 0); 32];
    let mut i = 0;
    while i < 16 {
        all[i] = choice(PORTS[i].0, PORTS[i].1, "", &NUMBERS, i as i32);
        all[16 + i] = choice(COLORS[i].0, COLORS[i].1, "", &NUMBERS, i as i32);
        i += 1;
    }
    all
};

/// Four columns of four fields, each with the number of the colour it is for.
const fn fields(ids: &'static [(&'static str, &'static str); 16]) -> [Control; 32] {
    let mut all = [const { Control::Tab(0) }; 32];
    let mut i = 0;
    while i < 16 {
        let (x, y) = (12.0 + 72.0 * (i / 4) as f32, 10.0 + 26.0 * (i % 4) as f32);
        all[2 * i] = Control::Label { x: x + 8.0, y: y + 3.0, text: NUMBERS[i] };
        all[2 * i + 1] = Control::List { id: ids[i].0, rect: Rect::new(x + 20.0, y, 44.0, 18.0), names: &NUMBERS };
        i += 1;
    }
    all
}

const PORT_FIELDS: &[Control] = &fields(&PORTS);
const COLOR_FIELDS: &[Control] = &fields(&COLORS);

super::tool!(LemonColorMapper, ColorMapperKind, "lemon-color-mapper", b"LemonStudioColMp", 16,
    "Lemon Color Mapper", "COLOR MAPPER", "Lemon Studio's splitter of notes by their color", KNOBS,
    page 420.0 [Part::Own("OUTPUT OF EACH COLOR", 300.0, 116.0, PORT_FIELDS), Part::Own("COLOR IT GETS", 300.0, 116.0, COLOR_FIELDS)],
    tool ColorMapper::default()
);

#[derive(Default)]
pub struct ColorMapper {
    ports: [u8; 16],
    colors: [u8; 16],
    held: Held,
}

impl Tool for ColorMapper {
    fn set(&mut self, v: &[i32]) {
        self.ports = std::array::from_fn(|i| v[i].clamp(0, 15) as u8);
        self.colors = std::array::from_fn(|i| v[16 + i].clamp(0, 15) as u8);
    }

    fn reset(&mut self) {
        self.held.clear();
    }

    fn process(&mut self, _: &super::Block, events: &[(u32, Event)], out: &mut Events) {
        for &(at, event) in events {
            match event {
                Event::On(n) => {
                    let c = usize::from(n.color & 15);
                    out.extend(self.held.start(&n, Note { port: self.ports[c], color: self.colors[c], ..n }).map(|n| (at, Event::On(n))));
                }
                Event::Off(n, velocity) => self.held.end(at, &n, velocity, out),
                Event::Shape(n, shape, x) => pass_shape(&mut self.held, at, &n, shape, x, out),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;
    use crate::notes::Shape;

    #[test]
    fn a_color_goes_to_its_output_and_ends_there_after_a_change() {
        let mut t = ColorMapper::default();
        let mut v = SPEC.start();
        v[2] = 9;
        v[16 + 2] = 5;
        t.set(&v);
        let a = play(&mut t, &[(3, Event::On(note(60, 2))), (4, Event::On(note(61, 0)))]);
        assert_eq!(starts(&a).iter().map(|n| (n.key, n.port, n.color)).collect::<Vec<_>>(), [(60, 9, 5), (61, 0, 0)]);
        t.set(&SPEC.start());
        let b = play(&mut t, &[(0, Event::Shape(note(60, 2), Shape::Pan, 0.5)), (7, Event::Off(note(60, 2), 0.25))]);
        assert!(matches!(b[0], (0, Event::Shape(Note { port: 9, color: 5, .. }, Shape::Pan, 0.5))));
        assert!(matches!(b[1], (7, Event::Off(Note { port: 9, key: 60, .. }, 0.25))));
        assert_eq!(b.len(), 2);
    }
}
