// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Note Script: notes made and changed by a Python script, in the manner of VFX Script. Scripts use the `flvfx`
//! module its public API reference describes (`flvfx.py`), and up to 32 of the controls they add show here.
//!
//! The script runs in an interpreter on its own thread. A block's notes and ticks go there together, and the audio
//! thread waits for the answer a little; one that comes too late plays in a later block.

use std::sync::LazyLock;
use std::time::Duration;

use os_engine::effects::knob::{knob, Knob, PERCENT};
use os_theme::design::lemon as brand;
use os_ui::{Canvas, Font, Rect};

use super::{changed, inside, kept, Block, Event, Events, Note, Shape, Tool, SHAPES};
use crate::live::Live;
use crate::page::Part;
use crate::Control;

const INPUTS: usize = 32;
/// Ticks of a beat, as the project's clock counts them.
const PPQ: f64 = 96.0;
/// The script of a new instance.
static FIRST: LazyLock<&str> = LazyLock::new(|| include_str!("bypass.py").split_once("\n\n").map_or("", |(_, script)| script));

const fn slot(id: &'static str, name: &'static str, start: i32) -> Knob {
    knob(id, name, "", (0, 1000), start, PERCENT)
}

// The first is where the example's control starts.
static KNOBS: [Knob; INPUTS] = [
    slot("input1", "Input 1", 500),
    slot("input2", "Input 2", 0),
    slot("input3", "Input 3", 0),
    slot("input4", "Input 4", 0),
    slot("input5", "Input 5", 0),
    slot("input6", "Input 6", 0),
    slot("input7", "Input 7", 0),
    slot("input8", "Input 8", 0),
    slot("input9", "Input 9", 0),
    slot("input10", "Input 10", 0),
    slot("input11", "Input 11", 0),
    slot("input12", "Input 12", 0),
    slot("input13", "Input 13", 0),
    slot("input14", "Input 14", 0),
    slot("input15", "Input 15", 0),
    slot("input16", "Input 16", 0),
    slot("input17", "Input 17", 0),
    slot("input18", "Input 18", 0),
    slot("input19", "Input 19", 0),
    slot("input20", "Input 20", 0),
    slot("input21", "Input 21", 0),
    slot("input22", "Input 22", 0),
    slot("input23", "Input 23", 0),
    slot("input24", "Input 24", 0),
    slot("input25", "Input 25", 0),
    slot("input26", "Input 26", 0),
    slot("input27", "Input 27", 0),
    slot("input28", "Input 28", 0),
    slot("input29", "Input 29", 0),
    slot("input30", "Input 30", 0),
    slot("input31", "Input 31", 0),
    slot("input32", "Input 32", 0),
];

const SLOTS: &[Control] = &{
    let mut all = [const { Control::Tab(0) }; INPUTS + 1];
    let mut i = 0;
    while i < INPUTS {
        all[i] = Control::Slot { id: KNOB_IDS[i], cx: 48.0 + 78.0 * (i % 8) as f32, cy: 58.0 + 62.0 * (i / 8) as f32, show: SHOWS[i] };
        i += 1;
    }
    all[INPUTS] = Control::Graph { id: "about", rect: Rect::new(8.0, 8.0, 624.0, 24.0), help: "What the script says of itself", draw: about, edit: |_, _, _| None };
    all
};
const KNOB_IDS: [&str; INPUTS] = {
    let mut all = [""; INPUTS];
    let mut i = 0;
    while i < INPUTS {
        all[i] = KNOBS[i].id;
        i += 1;
    }
    all
};
#[rustfmt::skip]
const SHOWS: [crate::SlotShow; INPUTS] = [shown::<0>, shown::<1>, shown::<2>, shown::<3>, shown::<4>, shown::<5>, shown::<6>, shown::<7>, shown::<8>, shown::<9>, shown::<10>, shown::<11>, shown::<12>, shown::<13>, shown::<14>, shown::<15>, shown::<16>, shown::<17>, shown::<18>, shown::<19>, shown::<20>, shown::<21>, shown::<22>, shown::<23>, shown::<24>, shown::<25>, shown::<26>, shown::<27>, shown::<28>, shown::<29>, shown::<30>, shown::<31>];

super::tool!(LemonNoteScript, NoteScriptKind, "lemon-note-script", b"LemonStudioNtScr", 16,
    "Lemon Note Script", "NOTE SCRIPT", "Lemon Studio's notes by Python scripts", KNOBS,
    page 656.0 [
        Part::Tabs(&["Interface", "Script", "Log"]),
        Part::Tab, Part::Own("CONTROLS", 640.0, 296.0, SLOTS),
        Part::Tab, Part::Own("PYTHON", 640.0, 296.0, &[
            Control::TextLines { id: "text", rect: Rect::new(8.0, 8.0, 624.0, 236.0), show: |raw| Kept::of(raw).text, edit: typed },
            Control::Button { id: "compile", rect: Rect::new(8.0, 252.0, 92.0, 22.0), caption: "COMPILE", help: "Run this script", on: |raw| { let k = Kept::of(raw); k.text != k.runs }, act: compile },
            Control::Button { id: "example", rect: Rect::new(106.0, 252.0, 92.0, 22.0), caption: "EXAMPLE", help: "Start again from the example", on: |_| false, act: |raw, _| Some(typed(raw, &FIRST)) },
            Control::File { id: "file", x0: 206.0, y0: 252.0, x1: 632.0, y1: 274.0, show: |_| (String::new(), "Opens a .py file in place of this script".into()), edit: open },
        ]),
        Part::Tab, Part::Own("WHAT THE SCRIPT PRINTED", 640.0, 296.0, &[
            Control::Graph { id: "log", rect: Rect::new(8.0, 8.0, 624.0, 254.0), help: "What compiling printed, and errors", draw: log, edit: |_, _, _| None },
            Control::Live { id: "state", rect: Rect::new(8.0, 268.0, 624.0, 20.0), draw: state },
        ]),
    ],
    tool Script::default(),
    with { blank: Some(blank) }
);

/// One of the script's controls.
#[derive(Clone, Debug, PartialEq)]
struct Input {
    name: String,
    /// 0 a number, 1 a whole number, 2 a switch, 3 a choice.
    kind: i64,
    start: f64,
    low: f64,
    high: f64,
    options: Vec<String>,
}

impl Input {
    fn text(&self, v: i32) -> String {
        let x = self.low + (self.high - self.low) * f64::from(v) / 1000.0;
        match self.kind {
            0 => format!("{x:.3}"),
            1 => format!("{x:.0}"),
            2 => if x >= 0.5 { "On" } else { "Off" }.into(),
            _ => self.options.get(x.round() as usize).cloned().unwrap_or_default(),
        }
    }

    fn first(&self) -> i32 {
        if self.high > self.low { ((self.start - self.low) / (self.high - self.low) * 1000.0).round().clamp(0.0, 1000.0) as i32 } else { 0 }
    }
}

/// What the saved state holds after the settings: texts, each after its length.
#[derive(Clone, Debug, Default, PartialEq)]
struct Kept {
    text: String,
    /// The script that was compiled last, which plays.
    runs: String,
    about: String,
    inputs: Vec<Input>,
    log: String,
}

impl Kept {
    fn of(raw: &[u8]) -> Kept {
        let mut b = kept(raw, KNOBS.len());
        let mut next = || {
            let n = b.get(..4).map_or(0, |n| u32::from_le_bytes([n[0], n[1], n[2], n[3]]) as usize);
            let text = b.get(4..4 + n).unwrap_or_default();
            b = b.get(4 + n..).unwrap_or_default();
            String::from_utf8_lossy(text).into_owned()
        };
        let (text, runs, about, inputs, log) = (next(), next(), next(), next(), next());
        let inputs = inputs.lines().filter_map(|l| {
            let mut f = l.split('\x1f');
            let name = f.next()?.to_string();
            let mut number = || f.next()?.parse::<f64>().ok();
            let (kind, start, low, high) = (number()? as i64, number()?, number()?, number()?);
            Some(Input { name, kind, start, low, high, options: f.map(String::from).collect() })
        }).collect();
        Kept { text, runs, about, inputs, log }
    }

    fn written(&self, raw: &[u8]) -> Vec<u8> {
        let inputs: Vec<String> = self.inputs.iter().map(|i| {
            let clean = |s: &str| s.replace(['\n', '\r', '\x1f'], " ");
            let mut line = format!("{}\x1f{}\x1f{}\x1f{}\x1f{}", clean(&i.name), i.kind, i.start, i.low, i.high);
            i.options.iter().for_each(|o| line += &format!("\x1f{}", clean(o)));
            line
        }).collect();
        let mut raw = changed(raw, KNOBS.len(), 0, |_| {});
        raw.truncate(4 + 4 * KNOBS.len());
        for text in [&self.text, &self.runs, &self.about, &inputs.join("\n"), &self.log] {
            raw.extend((text.len() as u32).to_le_bytes());
            raw.extend(text.as_bytes());
        }
        raw
    }
}

/// A new instance has the example, ready to play.
fn blank() -> Vec<u8> {
    let inputs = vec![Input { name: "Transpose".into(), kind: 1, start: 0.0, low: -24.0, high: 24.0, options: Vec::new() }];
    let about = "Passes notes on, some keys higher or lower.".into();
    let settings: Vec<u8> = std::iter::once(1).chain(KNOBS.iter().map(|k| k.start)).flat_map(i32::to_le_bytes).collect();
    Kept { text: FIRST.to_string(), runs: FIRST.to_string(), about, inputs, log: String::new() }.written(&settings)
}

fn typed(raw: &[u8], text: &str) -> Vec<u8> {
    Kept { text: text.replace('\r', ""), ..Kept::of(raw) }.written(raw)
}

fn open(raw: &[u8], path: &str) -> Vec<u8> {
    match std::fs::read(path) {
        // Bigger than any script is a mistake.
        Ok(b) if b.len() < 1 << 20 => typed(raw, &String::from_utf8_lossy(&b)),
        _ => Kept { log: format!("{path} could not be read"), ..Kept::of(raw) }.written(raw),
    }
}

fn shown<const K: usize>(raw: &[u8], v: i32) -> Option<(String, String)> {
    let input = Kept::of(raw).inputs.into_iter().nth(K)?;
    let text = input.text(v);
    Some((input.name.to_uppercase(), text))
}

fn about(c: &mut Canvas, r: Rect, raw: &[u8], _: &[i32], _: Option<(f32, f32)>) {
    let k = Kept::of(raw);
    let text = if k.about.is_empty() { "The script says nothing of itself".into() } else { k.about.replace('\n', " ") };
    c.text_clip(Font::new(12), r.x + 10.0, r.y + 5.0, r.w - 20.0, brand::TEXT, &text);
}

fn log(c: &mut Canvas, r: Rect, raw: &[u8], _: &[i32], _: Option<(f32, f32)>) {
    let r = inside(r);
    let text = Kept::of(raw).log;
    let lines: Vec<&str> = text.lines().collect();
    let rows = (r.h / 16.0) as usize;
    for (i, line) in lines.iter().skip(lines.len().saturating_sub(rows)).enumerate() {
        c.text_clip(Font::new(12), r.x, r.y + 16.0 * i as f32, r.w, brand::TEXT, line);
    }
}

fn state(c: &mut Canvas, r: Rect, _: &[i32], live: &Live) {
    let text = match live.values[0] as i32 {
        1 => "The script is running",
        2 => "The script stopped at an error while it played: compile it to see which",
        _ => "The script is not running",
    };
    c.text_clip(Font::new(11), r.x + 8.0, r.y + 4.0, r.w - 16.0, brand::TEXT, text);
}

/// What a script sent back for a block.
#[derive(Default)]
struct Answer {
    /// Frame, then the note's number and what becomes of it.
    sent: Vec<(u32, i32, Sent)>,
    outputs: Vec<f32>,
}

enum Sent {
    On(Note),
    Off,
    /// Pitch, velocity, pan and mods.
    Shape([f32; 5]),
}

/// A block's events and ticks for the script, each at its frame.
enum Step {
    Tick(i64),
    Note(i32, Note),
    End(i32),
}

#[cfg(feature = "python")]
mod python {
    use os_script::{Out, Source, Value};

    use super::*;

    pub struct Runner {
        script: os_script::Script,
        /// A block is out and has not been answered.
        pub waits: bool,
        pub failed: Option<String>,
        pub ready: bool,
        pub about: String,
        pub inputs: Vec<Input>,
        pub log: String,
    }

    impl Runner {
        pub fn start(text: &str) -> Option<Runner> {
            let modules = vec![("flvfx".to_string(), include_str!("flvfx.py").to_string())];
            let script = os_script::Script::start(Source { file: "driver".into(), text: include_str!("driver.py").into(), modules }).ok()?;
            script.call("load", vec![Value::from(text)]);
            Some(Runner { script, waits: false, failed: None, ready: false, about: String::new(), inputs: Vec::new(), log: String::new() })
        }

        /// Sends a block off; the script must be ready and not at another.
        pub fn send(&mut self, tempo: f64, playing: bool, values: &[i32], steps: &[(u32, Step)]) {
            let values = values.iter().map(|v| Value::Float(f64::from(*v) / 1000.0)).collect();
            let steps = steps.iter().map(|(at, step)| {
                let at = Value::from(*at);
                Value::Tuple(match step {
                    Step::Tick(n) => vec![at, Value::Int(0), Value::Int(*n)],
                    Step::Note(id, n) => {
                        let mut v = vec![at, Value::Int(1), Value::from(*id), Value::Int(n.key.into())];
                        v.extend([n.velocity, n.pan, n.mod_x, n.mod_y].map(Value::from));
                        v.extend([Value::Int(n.color.into()), Value::from(n.pitch)]);
                        v
                    }
                    Step::End(id) => vec![at, Value::Int(2), Value::from(*id)],
                })
            }).collect();
            self.script.call("block", vec![Value::Float(tempo), Value::Bool(playing), Value::Tuple(values), Value::Tuple(steps)]);
            self.waits = true;
        }

        /// Takes what the script put out, for up to `wait`; its answer to the block, if it came.
        pub fn hear(&mut self, wait: Duration) -> Option<Answer> {
            let until = std::time::Instant::now() + wait;
            let mut answer = None;
            while self.failed.is_none() && (self.waits || !self.ready) {
                let left = until.saturating_duration_since(std::time::Instant::now());
                match self.script.wait(left) {
                    Ok(Some(Out::Request { name, args })) => {
                        self.script.reply(Ok(Value::None));
                        if name == "form" {
                            self.form(&args);
                        } else {
                            answer = Some(read(&args));
                        }
                    }
                    Ok(Some(Out::Done(_))) if !self.ready => self.ready = true,
                    Ok(Some(Out::Done(_))) => self.waits = false,
                    Ok(Some(Out::Print(text))) if self.log.len() < 1 << 16 => self.log += &text,
                    Ok(Some(Out::Error(e))) => self.failed = Some(e),
                    Ok(Some(_)) => {}
                    Ok(None) => break,
                    Err(()) => self.failed = Some("Python has stopped".into()),
                }
            }
            answer
        }

        fn form(&mut self, args: &[Value]) {
            self.about = args.first().and_then(Value::str).unwrap_or_default().into();
            let Some(Value::Tuple(inputs)) = args.get(1) else { return };
            self.inputs = inputs.iter().filter_map(|i| {
                let Value::Tuple(f) = i else { return None };
                let number = |k: usize| f.get(k).and_then(Value::float);
                let options = if let Some(Value::Tuple(o)) = f.get(5) { o.iter().filter_map(Value::str).map(String::from).collect() } else { Vec::new() };
                Some(Input { name: f.first()?.str()?.into(), kind: f.get(1)?.int()?, start: number(2)?, low: number(3)?, high: number(4)?, options })
            }).collect();
        }
    }

    fn read(args: &[Value]) -> Answer {
        let mut answer = Answer::default();
        if let Some(Value::Tuple(sent)) = args.first() {
            answer.sent.extend(sent.iter().filter_map(|s| {
                let Value::Tuple(f) = s else { return None };
                let int = |k: usize| f.get(k).and_then(Value::int);
                let shape = |from: usize| std::array::from_fn(|k| f.get(from + k).and_then(Value::float).unwrap_or(0.0) as f32);
                let what = match int(1)? {
                    0 => Sent::Off,
                    1 => {
                        let [pitch, velocity, pan, mod_x, mod_y] = shape(6);
                        let (key, color, port) = (int(3)?.clamp(0, 127) as u8, int(4)? as u8 & 15, int(5)? as u8 & 15);
                        Sent::On(Note { color, port, pitch, pan, mod_x, mod_y, ..Note::new(key, velocity) })
                    }
                    _ => Sent::Shape(shape(3)),
                };
                Some((int(0)? as u32, int(2)? as i32, what))
            }));
        }
        if let Some(Value::Tuple(o)) = args.get(1) {
            answer.outputs.extend(o.iter().filter_map(Value::float).map(|x| x as f32));
        }
        answer
    }
}

/// Without Python nothing starts.
#[cfg(not(feature = "python"))]
mod python {
    use super::*;

    pub struct Runner {
        pub waits: bool,
        pub failed: Option<String>,
        pub ready: bool,
        pub about: String,
        pub inputs: Vec<Input>,
        pub log: String,
    }

    impl Runner {
        pub fn start(_: &str) -> Option<Runner> {
            None
        }
        pub fn send(&mut self, _: f64, _: bool, _: &[i32], _: &[(u32, Step)]) {}
        pub fn hear(&mut self, _: Duration) -> Option<Answer> {
            None
        }
    }
}

use python::Runner;

/// How long a script gets to start, and to show that it plays a note.
const START: Duration = Duration::from_secs(5);

/// Runs the script once by itself: its controls, what it prints, and any error, also of its first note.
fn compile(raw: &[u8], _: &[i32]) -> Option<Vec<u8>> {
    let mut k = Kept::of(raw);
    let Some(mut r) = Runner::start(&k.text) else {
        k.log = "This build of Lemon Studio has no Python".into();
        return Some(k.written(raw));
    };
    r.hear(START);
    let values: Vec<i32> = r.inputs.iter().map(Input::first).collect();
    if r.ready {
        let note = |id| Step::Note(id, Note::new(60, 0.8));
        r.send(130.0, true, &values, &[(0, Step::Tick(0)), (0, note(1)), (0, Step::Tick(1)), (0, note(1)), (0, Step::Tick(2)), (0, Step::End(1)), (0, Step::Tick(3))]);
        r.hear(START);
    }
    k.log = std::mem::take(&mut r.log);
    if let Some(e) = r.failed {
        k.log += &e;
        return Some(k.written(raw));
    }
    if !r.ready || r.waits {
        k.log += "The script did not come to an end within 5 seconds, so it was stopped";
        return Some(k.written(raw));
    }
    if r.inputs.len() > INPUTS {
        k.log += &format!("Only the first {INPUTS} controls show; the others keep the values they start with\n");
    }
    // Controls the last script had too keep their values.
    let was: Vec<Input> = k.inputs;
    let mut raw = raw.to_vec();
    let place = |i: usize| 4 + 4 * i..8 + 4 * i;
    let old = raw.clone();
    for (i, input) in r.inputs.iter().enumerate().take(INPUTS) {
        let same = was.iter().take(INPUTS).position(|w| w == input);
        let v = same.map_or(input.first().to_le_bytes().to_vec(), |w| old[place(w)].to_vec());
        raw[place(i)].copy_from_slice(&v);
    }
    k.runs.clone_from(&k.text);
    k.log += "Compiled";
    let k = Kept { about: r.about, inputs: r.inputs, ..k };
    Some(k.written(&raw))
}

pub struct Script {
    v: [i32; INPUTS],
    /// The settings that are the script's controls, and those past them, at their starts.
    values: Vec<i32>,
    inputs: Vec<Input>,
    text: Option<String>,
    runner: Option<Runner>,
    /// What waits for the script to be ready for it.
    steps: Vec<(u32, Step)>,
    /// The notes that came in and have not ended, by the number the script has them under.
    coming: Vec<(i32, Note)>,
    /// The script's notes that sound: its number, and the note.
    sounding: Vec<(i32, Note, f32)>,
    next: i32,
    /// Ticks since the song's start, and how far the next one is, in frames.
    tick: i64,
    to_next: f64,
    outputs: Vec<f32>,
    fresh: bool,
}

impl Default for Script {
    fn default() -> Self {
        Script {
            v: [0; INPUTS],
            values: Vec::with_capacity(INPUTS),
            inputs: Vec::new(),
            text: None,
            runner: None,
            steps: Vec::with_capacity(256),
            coming: Vec::with_capacity(256),
            sounding: Vec::with_capacity(256),
            next: 0,
            tick: 0,
            to_next: 0.0,
            outputs: Vec::new(),
            fresh: false,
        }
    }
}

impl Script {
    /// The number of the note `n` means.
    fn number(&self, n: &Note) -> Option<usize> {
        self.coming.iter().position(|c| c.1.is(n))
    }

    fn play(&mut self, answer: Answer, frames: usize, out: &mut Events) {
        for (at, id, what) in answer.sent {
            let at = at.min(frames.saturating_sub(1) as u32);
            match what {
                Sent::On(n) => {
                    let velocity = n.velocity.clamp(0.0, 1.0);
                    // A velocity of 0 would end the note: it starts as quiet as can be.
                    let n = Note { id: Some(id), velocity: velocity.max(1.0 / 127.0), ..n };
                    self.sounding.push((id, n, n.velocity));
                    out.push((at, Event::On(n)));
                }
                Sent::Off => {
                    if let Some(i) = self.sounding.iter().position(|s| s.0 == id) {
                        out.push((at, Event::Off(self.sounding.swap_remove(i).1, 0.0)));
                    }
                }
                Sent::Shape([pitch, velocity, pan, mod_x, mod_y]) => {
                    let Some((_, n, first)) = self.sounding.iter_mut().find(|s| s.0 == id) else { continue };
                    let new = Note { pitch, gain: (velocity.clamp(0.0, 1.0) / *first).min(4.0), pan, mod_x, mod_y, ..*n };
                    for shape in SHAPES {
                        if (new.shape(shape) - n.shape(shape)).abs() > 1e-5 {
                            out.push((at, Event::Shape(*n, shape, new.shape(shape))));
                        }
                    }
                    *n = new;
                }
            }
        }
        if !answer.outputs.is_empty() {
            self.outputs = answer.outputs;
            self.fresh = true;
        }
    }

    fn silence(&mut self, out: &mut Events) {
        out.extend(self.sounding.drain(..).map(|s| (0, Event::Off(s.1, 0.0))));
    }
}

impl Tool for Script {
    fn set(&mut self, v: &[i32]) {
        self.v.copy_from_slice(v);
        self.values.clear();
        let starts = self.inputs.iter().skip(INPUTS).map(Input::first);
        self.values.extend(self.v.iter().copied().take(self.inputs.len()).chain(starts));
    }

    fn set_state(&mut self, raw: &[u8]) {
        let k = Kept::of(raw);
        if self.text.as_ref() == Some(&k.runs) {
            return;
        }
        self.inputs = k.inputs;
        self.runner = Runner::start(&k.runs);
        self.text = Some(k.runs);
        self.steps.clear();
        // The new script gets the notes that are held.
        self.steps.extend(self.coming.iter().map(|c| (0, Step::Note(c.0, c.1))));
    }

    fn reset(&mut self) {
        self.coming.clear();
        self.sounding.clear();
        self.steps.clear();
        self.to_next = 0.0;
        self.runner = self.text.as_ref().and_then(|t| Runner::start(t));
    }

    fn process(&mut self, block: &Block, events: &[(u32, Event)], out: &mut Events) {
        let long = 60.0 / block.tempo * f64::from(block.rate) / PPQ;
        if let Some(b) = block.beats {
            let ticks = b * PPQ;
            // The next tick is the first at or after the block's start.
            let next = (ticks - 1e-3).ceil().max(0.0);
            (self.tick, self.to_next) = (next as i64, ((next - ticks) * long).max(0.0));
        }
        let mut next = events.iter().peekable();
        loop {
            let tick = self.to_next < block.frames as f64;
            let at = self.to_next as u32;
            if let Some((frame, event)) = next.next_if(|e| !tick || e.0 <= at) {
                match event {
                    Event::On(n) => {
                        self.next = (self.next + 1) & 0x3fff_ffff;
                        self.coming.push((self.next, *n));
                        self.steps.push((*frame, Step::Note(self.next, *n)));
                    }
                    Event::Off(n, _) => {
                        if let Some(i) = self.number(n) {
                            self.steps.push((*frame, Step::End(self.coming.remove(i).0)));
                        }
                    }
                    Event::Shape(n, shape, x) => {
                        if let Some(i) = self.number(n) {
                            let (id, note) = &mut self.coming[i];
                            if *shape == Shape::Gain {
                                note.velocity = (note.velocity * x / note.gain.max(1e-3)).clamp(0.0, 1.0);
                            }
                            note.set_shape(*shape, *x);
                            self.steps.push((*frame, Step::Note(*id, *note)));
                        }
                    }
                }
            } else if tick {
                self.steps.push((at, Step::Tick(self.tick)));
                self.tick += i64::from(block.beats.is_some());
                self.to_next += long;
            } else {
                break;
            }
        }
        self.to_next -= block.frames as f64;
        let Some(mut runner) = self.runner.take() else {
            self.steps.clear();
            self.silence(out);
            return;
        };
        // Playing live, half the block is as long as it can wait.
        let wait = if block.offline { START } else { Duration::from_secs_f32(block.frames as f32 / block.rate / 2.0) };
        if let Some(answer) = runner.hear(if runner.ready || block.offline { wait } else { Duration::ZERO }) {
            // It belonged to an earlier block.
            self.play(answer, 1, out);
        }
        if runner.ready && !runner.waits {
            runner.send(block.tempo, block.beats.is_some(), &self.values, &self.steps);
            self.steps.clear();
            if let Some(answer) = runner.hear(wait) {
                self.play(answer, block.frames, out);
            }
        } else {
            // Ticks it was too slow for are left out, notes are not.
            self.steps.retain(|s| !matches!(s.1, Step::Tick(_)));
            self.steps.iter_mut().for_each(|s| s.0 = 0);
        }
        if runner.failed.is_some() {
            self.silence(out);
        }
        self.runner = Some(runner);
    }

    fn controllers(&mut self) -> &[f32] {
        if std::mem::take(&mut self.fresh) { &self.outputs } else { &[] }
    }

    fn busy(&self) -> bool {
        self.runner.as_ref().is_some_and(|r| r.failed.is_none())
    }

    fn show(&self, values: &mut [f32; crate::live::VALUES]) {
        values[0] = match &self.runner {
            Some(r) if r.failed.is_some() => 2.0,
            Some(r) if r.ready => 1.0,
            _ => 0.0,
        };
    }
}

#[cfg(all(test, feature = "python"))]
mod tests {
    use super::super::testing::*;
    use super::*;

    fn compiled(text: &str) -> (Vec<u8>, Kept) {
        let raw = compile(&typed(&blank(), text), &[]).unwrap();
        let k = Kept::of(&raw);
        (raw, k)
    }

    fn playing(raw: &[u8]) -> Script {
        let mut t = Script::default();
        t.set_state(raw);
        let v: Vec<i32> = (0..INPUTS).map(|i| i32::from_le_bytes(raw[4 + 4 * i..8 + 4 * i].try_into().unwrap())).collect();
        t.set(&v);
        t
    }

    #[test]
    fn the_example_is_ready_and_passes_notes() {
        let (raw, k) = compiled(&FIRST);
        assert_eq!(raw, Kept { log: "Compiled".into(), ..Kept::of(&blank()) }.written(&blank()), "{}", k.log);
        let mut t = playing(&raw);
        t.values[0] = 750;
        let out = play(&mut t, &[(100, Event::On(Note { pan: 0.5, mod_y: -0.25, ..note(60, 3) }))]);
        let n = starts(&out)[0];
        assert_eq!((n.key, n.color, n.port, n.velocity, n.pan, n.mod_y), (72, 3, 0, 0.5, 0.5, -0.25));
        // It follows a slide, and ends with its note.
        let out = play(&mut t, &[(0, Event::Shape(note(60, 3), Shape::Pitch, 2.0))]);
        assert!(out.iter().any(|e| matches!(e.1, Event::Shape(_, Shape::Pitch, x) if x == 2.0)), "{out:?}");
        assert_eq!(ends(&play(&mut t, &[(0, Event::Off(note(60, 3), 0.0))])), 1);
    }

    #[test]
    fn a_script_makes_its_own_notes_controls_and_outputs() {
        let (raw, k) = compiled(
            "import flvfx as vfx\nimport math\nkinds = ['Up', 'Down']\nprint('hello')\n\
             def onTick():\n    if vfx.context.isPlaying and vfx.context.ticks % 24 == 1:\n        v = vfx.Voice()\n        \
             v.note = vfx.context.form.getInputValue('Note Number')\n        v.length = 6\n        v.output = 2 if kinds[vfx.context.form.getInputValue('Way: Kind')] == 'Down' else 0\n        v.trigger()\n    \
             vfx.setOutputController('LFO', 0.25)\n\
             def createDialog():\n    form = vfx.ScriptDialog('', 'A pulse')\n    form.addInputKnobInt('Note Number', 60, 0, 120, hint='x')\n    form.addGroup('Way')\n    \
             form.addInputCombo('Kind', kinds, 1)\n    form.endGroup()\n    vfx.addOutputController('LFO', 0)\n    return form\n",
        );
        assert!(k.log.contains("hello") && k.log.ends_with("Compiled"), "{}", k.log);
        assert_eq!((k.about.as_str(), k.inputs.len()), ("A pulse", 2));
        assert_eq!(shown::<0>(&raw, 500), Some(("NOTE NUMBER".into(), "60".into())));
        assert_eq!(shown::<1>(&raw, 1000), Some(("WAY: KIND".into(), "Down".into())));
        assert_eq!(shown::<2>(&raw, 0), None);
        let mut t = playing(&raw);
        let (mut on, mut off, mut outputs) = (Vec::new(), Vec::new(), Vec::new());
        for b in 0..100 {
            let mut out = Vec::new();
            t.process(&Block { beats: Some(b as f64 * 0.02), ..BLOCK }, &[], &mut out);
            outputs.extend(t.controllers().iter().copied());
            for (at, e) in out {
                match e {
                    Event::On(n) => on.push((b * 480 + at, n.key, n.port)),
                    Event::Off(..) => off.push(b * 480 + at),
                    Event::Shape(..) => panic!("{e:?}"),
                }
            }
        }
        // A tick at 120 bpm is 250 frames.
        assert_eq!(on.len(), 8);
        assert!(on.iter().enumerate().all(|(i, n)| (n.1, n.2) == (60, 2) && n.0.abs_diff(250 + 6000 * i as u32) <= 1), "{on:?}");
        assert!(off.iter().zip(&on).all(|(e, s)| (1200..=1510).contains(&(e - s.0))), "{off:?}");
        assert_eq!(outputs, [0.25]);
    }

    #[test]
    fn errors_are_shown_and_the_last_script_plays_on() {
        let (raw, k) = compiled("def onTick(:\n    pass\n");
        assert!(k.log.contains("SyntaxError"), "{}", k.log);
        assert_eq!(k.runs, *FIRST);
        let (_, k) = compiled("def onTriggerVoice(v):\n    v.nothing()\n");
        assert!(k.log.contains("nothing"), "{}", k.log);
        let mut t = playing(&raw);
        assert_eq!(starts(&play(&mut t, &[(0, Event::On(note(60, 0)))])).len(), 1);
    }
}
