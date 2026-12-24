// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Rich Notebook: a hundred pages of text kept in the project, in the manner of Fruity NoteBook.

use nih_plug::prelude::*;
use os_engine::effects::knob::*;
use os_ui::Rect;

use crate::page::{effect, Part};
use crate::pages::{self, Kind};
use crate::params::loose_int;
use crate::planar::Through;
use crate::Control;

const KIND: Kind = Kind::Rich;
const KNOBS: [Knob; 1] = [knob("page", "Page", "PAGE", (1, pages::PAGES), 1, Unit::Linear(1.0, 0, ""))];

effect!(LemonRichNotebook, LemonRichNotebookKind, "lemon-rich-notebook", b"LemonStudioRchNt", [Utility], Tools,
    "Lemon Rich Notebook", "RICH NOTEBOOK", "Lemon Studio's notebook for RTF text", KNOBS,
    page 560.0 [
        Part::Own("NOTES", 544.0, 312.0, &[Control::TextLines { id: "text", rect: Rect::new(8.0, 8.0, 528.0, 296.0), show, edit }]), Part::Row,
        Part::Knobs("PAGE", 1),
        Part::Own("TURN", 204.0, 78.0, &[
            pages::turner("back", 12.0, "BACK", "The page before", |b, v| pages::turn(b, v, -1)),
            pages::turner("next", 108.0, "NEXT", "The next page", |b, v| pages::turn(b, v, 1)),
        ]),
    ],
    sound |_, _| Through,
    with { version: None, locate: Some(|_| Some(0)), fields: &[loose_int(4)], blank: Some(|| pages::blank(1000)) }
);

fn show(raw: &[u8]) -> String {
    pages::show(KIND, raw)
}

fn edit(raw: &[u8], text: &str) -> Vec<u8> {
    pages::edit(KIND, raw, text)
}
