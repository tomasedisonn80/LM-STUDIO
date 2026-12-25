// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The assistant: a request in plain English read into commands (`crate::control`) that the user approves or denies,
//! or into an answer about the project. It covers what FL Studio's manual lists for Gopher's project control (tempo
//! and playback, windows, channels, step sequences, plugin controls, quantizing, playlist tracks, the mixer).
//!
//! It is a reader of set phrases, not a language model: it runs on this computer, sends nothing, and says so when it
//! does not understand. An AI of the user's own can do the same work through the control socket (`crate::control`).

use serde_json::{json, Value};

use crate::control::command::NoteIn;
use crate::control::Command;
use crate::loop_starter::genre::{Part, GENRES};
use crate::perform::Rng;
use crate::session::Session;
use crate::sounds::Instrument;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Window {
    ChannelRack,
    PianoRoll,
    Playlist,
    Mixer,
    Browser,
}

/// What a request comes to.
#[derive(Debug, Clone, PartialEq)]
pub enum Reply {
    /// Commands to propose, and what they do in a few words.
    Change(String, Vec<Command>),
    Play,
    Stop,
    Undo,
    Open(Window),
    /// Something to read.
    Say(String),
}

pub const HELP: &str = "Try: set the tempo to 128. Add 3x Osc. Mute the clap. Turn the kick up. Pan the hat 30% left. Put the kick on every beat. Write a house beat. Route the snare to track 4. Rename track 2 to Drums. Add Reverb to track 2. Set cutoff on Pluck to 40%. Quantize the pluck. Name the playlist tracks after the channels. What is in this project? Open the mixer. Play.";

/// What the words name.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Target {
    /// A channel's row.
    Channel(usize),
    /// A mixer track's place.
    Track(usize),
    /// A playlist track, from 1.
    Lane(u16),
}

/// Reads `text`, one request or several with "then", "and" or full stops between. `channel` is the selected channel's
/// row, `pattern` the current pattern's number.
pub fn read(s: &Session, text: &str, channel: usize, pattern: u16, rng: &mut Rng) -> Vec<Reply> {
    let mut out: Vec<Reply> = Vec::new();
    for part in requests(text) {
        let r = Reader { s, text: part.clone(), low: part.to_lowercase(), channel, pattern }.read(rng);
        match (r, out.last_mut()) {
            // Changes that follow each other are one proposal.
            (Reply::Change(what, more), Some(Reply::Change(all, commands))) => {
                *all = format!("{all}; {what}");
                commands.extend(more);
            }
            (r, _) => out.push(r),
        }
    }
    if out.is_empty() {
        out.push(Reply::Say(HELP.into()));
    }
    out
}

const VERBS: &[&str] = &[
    "set", "add", "remove", "delete", "mute", "unmute", "solo", "turn", "pan", "rename", "name", "call", "color", "colour", "route", "send", "put", "clear", "quantize", "open", "show", "play", "stop", "write", "make", "reset",
    "undo", "change", "raise", "lower", "match", "enable", "disable",
];

/// The requests of `text`: cut at full stops, semicolons and lines, at "then", and at "and" before another verb.
fn requests(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.split(['\n', ';', '!']).flat_map(|l| l.split(". ")) {
        let mut now: Vec<&str> = Vec::new();
        let words: Vec<&str> = line.split_whitespace().collect();
        for (i, w) in words.iter().enumerate() {
            let next = words.get(i + 1).map(|n| n.to_lowercase()).unwrap_or_default();
            let cut = match w.to_lowercase().trim_matches(',') {
                "then" => true,
                "and" => next == "then" || VERBS.contains(&next.as_str()),
                _ => false,
            };
            if cut {
                out.push(std::mem::take(&mut now).join(" "));
            } else {
                now.push(w);
            }
        }
        out.push(now.join(" "));
    }
    out.iter()
        .map(|p| p.trim_matches(|c: char| c.is_whitespace() || matches!(c, ',' | '.' | '?')).to_string())
        .map(|p| {
            let low = p.to_lowercase();
            let polite = ["please ", "can you ", "could you ", "hey ", "now "];
            polite.iter().find(|w| low.starts_with(*w)).map_or(p.clone(), |w| p[w.len()..].trim_start_matches("please ").to_string())
        })
        .filter(|p| !p.is_empty())
        .collect()
}

/// `needle` in `hay` as whole words.
fn holds(hay: &str, needle: &str) -> bool {
    !needle.is_empty()
        && hay.match_indices(needle).any(|(i, _)| {
            let edge = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
            edge(hay[..i].chars().next_back()) && edge(hay[i + needle.len()..].chars().next())
        })
}

fn color(name: &str) -> Option<String> {
    const NAMES: &[(&str, &str)] = &[
        ("red", "#d04a4a"), ("orange", "#d98a3c"), ("yellow", "#d9c94a"), ("green", "#58b058"), ("blue", "#4a7fd0"), ("purple", "#8a5cd0"), ("pink", "#d068a8"), ("white", "#e8e8e8"), ("black", "#202020"), ("grey", "#808080"), ("gray", "#808080"),
        ("teal", "#3fa8a0"), ("brown", "#8a6040"), ("cyan", "#4ac0d0"),
    ];
    let hex = name.split_whitespace().find(|w| w.len() == 7 && w.starts_with('#') && w[1..].chars().all(|c| c.is_ascii_hexdigit()));
    hex.map(str::to_string).or_else(|| NAMES.iter().find(|(n, _)| holds(name, n)).map(|(_, c)| c.to_string()))
}

struct Reader<'a> {
    s: &'a Session,
    text: String,
    low: String,
    channel: usize,
    pattern: u16,
}

impl Reader<'_> {
    fn has(&self, w: &str) -> bool {
        holds(&self.low, w)
    }

    fn any(&self, w: &[&str]) -> bool {
        w.iter().any(|w| self.has(w))
    }

    fn starts(&self, w: &[&str]) -> bool {
        w.iter().any(|w| self.low.strip_prefix(w).is_some_and(|r| r.is_empty() || r.starts_with(' ')))
    }

    /// The numbers the words hold, and whether each is a percentage.
    fn numbers(&self, text: &str) -> Vec<(f64, bool)> {
        text.split(|c: char| c.is_whitespace() || c == ',')
            .filter_map(|w| {
                let w = w.trim_end_matches(['.', '?']).trim_end_matches("bpm").trim_end_matches("db");
                let n = w.strip_suffix('%').unwrap_or(w).parse::<f64>().ok().filter(|n| n.is_finite())?;
                Some((n, w.ends_with('%')))
            })
            .collect()
    }

    /// The words after `w`, as typed.
    fn after(&self, w: &str) -> Option<&str> {
        // Lower case may be longer than what was typed: only used where it is not.
        let i = self.low.rfind(&format!(" {w} "))?;
        (self.low.len() == self.text.len()).then(|| self.text[i + w.len() + 2..].trim().trim_matches('"'))
    }

    fn channel_name(&self, row: usize) -> String {
        crate::edit::rack::channel_name(self.s, row)
    }

    fn name(&self, t: Target) -> String {
        match t {
            Target::Channel(r) => self.channel_name(r),
            Target::Track(i) => crate::edit::mixer::name(self.s, self.s.project.mixer[i].index),
            Target::Lane(n) => format!("playlist track {n}"),
        }
    }

    /// What `text` names: "track 3", "playlist track 2", "channel 1", "master", a name, or "it" for the selected.
    fn target(&self, text: &str) -> Option<Target> {
        let p = &self.s.project;
        let numbered = |w: &str| {
            let rest = text.split(&format!("{w} ")).nth(1)?;
            rest.split(|c: char| !c.is_ascii_digit()).next()?.parse::<u16>().ok()
        };
        if holds(text, "playlist") || holds(text, "arranger") {
            return numbered("track").filter(|n| (1..=500).contains(n)).map(Target::Lane);
        }
        if let Some(n) = numbered("channel").filter(|n| (1..=p.channels.len()).contains(&usize::from(*n))) {
            return Some(Target::Channel(usize::from(n) - 1));
        }
        for w in ["track", "insert"] {
            if let Some(n) = numbered(w) {
                return p.mixer.iter().position(|m| m.index == n).map(Target::Track);
            }
        }
        // The longest name that is there: "Snare" is not "Snare Room".
        let track = |i: usize| p.mixer[i].name.as_deref().map(str::to_lowercase).filter(|n| holds(text, n));
        let tracks = (0..p.mixer.len()).filter_map(|i| track(i).map(|n| (n.len(), Target::Track(i))));
        let channels = (0..p.channels.len()).filter_map(|r| {
            let n = self.channel_name(r).to_lowercase();
            // "The kicks" are the Kick.
            (holds(text, &n) || holds(text, &format!("{n}s"))).then_some((n.len(), Target::Channel(r)))
        });
        let wants_track = holds(text, "track") || holds(text, "mixer") || holds(text, "insert");
        let best = |v: Vec<(usize, Target)>| v.into_iter().rev().max_by_key(|(n, _)| *n).map(|(_, t)| t);
        let (tracks, channels) = (best(tracks.collect()), best(channels.collect()));
        let named = if wants_track { tracks.or(channels) } else { channels.or(tracks) };
        named.or_else(|| holds(text, "master").then_some(Target::Track(0))).or_else(|| {
            let own = ["it", "this", "this channel", "selected", "selected channel"].iter().any(|w| holds(text, w));
            (own && self.channel < p.channels.len()).then_some(Target::Channel(self.channel))
        })
    }

    /// A command that sets `values` of `t`.
    fn set(&self, t: Target, values: Value) -> Command {
        let p = &self.s.project;
        let mut v = match t {
            Target::Channel(r) => json!({ "op": "set_channel", "channel": p.channels[r].id.0 }),
            Target::Track(i) => json!({ "op": "set_track", "track": p.mixer[i].id.0 }),
            Target::Lane(n) => json!({ "op": "set_playlist_track", "track": n }),
        };
        if let (Some(v), Value::Object(more)) = (v.as_object_mut(), values) {
            v.extend(more);
        }
        made(v)
    }

    fn unknown(&self) -> Reply {
        Reply::Say(format!("I did not understand \"{}\". {HELP}", self.text))
    }

    fn no_target(&self) -> Reply {
        let names: Vec<String> = (0..self.s.project.channels.len().min(12)).map(|r| self.channel_name(r)).collect();
        Reply::Say(format!("I could not tell which channel or track \"{}\" is about. The channels are: {}.", self.text, names.join(", ")))
    }

    fn read(&self, rng: &mut Rng) -> Reply {
        if self.starts(&["help", "what can you do"]) {
            return Reply::Say(HELP.into());
        }
        if self.starts(&["undo"]) {
            return Reply::Undo;
        }
        if self.starts(&["what", "which", "how", "describe", "list", "tell", "is", "are"]) {
            return self.answer();
        }
        if self.starts(&["open", "show", "go"]) {
            return self.open();
        }
        if self.starts(&["play", "start playback", "start playing"]) && !self.has("on") {
            return Reply::Play;
        }
        if self.starts(&["stop", "pause"]) {
            return Reply::Stop;
        }
        if (self.any(&["tempo", "bpm"]) || self.low.ends_with("bpm")) && !self.has("delay") {
            return self.tempo();
        }
        if self.has("playlist tracks") && self.any(&["channel", "channels", "match", "after"]) {
            return self.match_lanes();
        }
        if self.starts(&["add", "insert", "load"]) {
            return self.add();
        }
        if self.starts(&["remove", "delete"]) {
            return self.remove();
        }
        if self.starts(&["rename", "name", "call"]) {
            return self.rename();
        }
        if self.starts(&["color", "colour", "make", "set", "paint"]) && self.steps_genre().is_none() {
            if let Some(c) = color(&self.low).filter(|_| !self.any(&["volume", "pan"])) {
                let Some(t) = self.target(&self.low) else { return self.no_target() };
                return Reply::Change(format!("Color {}", self.name(t)), vec![self.set(t, json!({ "color": c }))]);
            }
        }
        if self.starts(&["mute", "unmute", "enable", "disable", "solo", "unsolo"]) {
            return self.mute();
        }
        if self.starts(&["route", "send"]) {
            return self.route();
        }
        if self.starts(&["reset"]) {
            return match self.target(&self.low) {
                Some(Target::Track(i)) => Reply::Change(format!("Reset {}", self.name(Target::Track(i))), vec![made(json!({ "op": "reset_track", "track": self.s.project.mixer[i].id.0 }))]),
                _ => Reply::Say("Say which mixer track to reset, as in: reset track 3.".into()),
            };
        }
        if self.starts(&["quantize", "quantise"]) {
            return self.quantize();
        }
        if let Some(g) = self.steps_genre() {
            return self.beat(g, rng);
        }
        if self.any(&["step", "steps", "every beat", "every other beat", "four on the floor", "offbeat", "offbeats", "backbeat", "beats"]) {
            return self.steps();
        }
        if self.any(&["pan", "panned", "left", "right", "center", "centre"]) {
            return self.pan();
        }
        if self.any(&["volume", "up", "down", "louder", "quieter", "raise", "lower", "level"]) {
            return self.volume();
        }
        self.param()
    }

    fn open(&self) -> Reply {
        let w = [
            ("mixer", Window::Mixer),
            ("piano", Window::PianoRoll),
            ("channel rack", Window::ChannelRack),
            ("instrument rack", Window::ChannelRack),
            ("rack", Window::ChannelRack),
            ("step sequencer", Window::ChannelRack),
            ("playlist", Window::Playlist),
            ("arranger", Window::Playlist),
            ("browser", Window::Browser),
        ];
        w.iter().find(|(n, _)| self.has(n)).map_or_else(|| self.unknown(), |(_, w)| Reply::Open(*w))
    }

    fn tempo(&self) -> Reply {
        let now = self.s.tempo();
        let n = self.numbers(&self.low).first().map(|n| n.0);
        let by = |d: f64| if self.has("by") { d } else { 0.0 };
        let to = match n {
            Some(n) if self.any(&["raise", "faster", "up", "increase"]) && self.has("by") => now + by(n),
            Some(n) if self.any(&["lower", "slower", "down", "decrease"]) && self.has("by") => now - by(n),
            Some(n) => n,
            None if self.has("double") => now * 2.0,
            None if self.has("half") || self.has("halve") => now / 2.0,
            None => return Reply::Say(format!("The tempo is {now} BPM. To change it, say a number, as in: set the tempo to 128.")),
        };
        if !(10.0..=522.0).contains(&to) {
            return Reply::Say("The tempo can be 10 to 522 BPM.".into());
        }
        Reply::Change(format!("Tempo to {to} BPM"), vec![Command::SetTempo { bpm: to }])
    }

    /// The plugin whose name `text` holds, the longest first.
    fn plugin(&self, text: &str, instrument: bool) -> Option<(String, String)> {
        let list = if instrument { &self.s.plugins.available } else { &self.s.plugins.effects };
        let short = |n: &str| n.to_lowercase().trim_start_matches("lemon ").trim_start_matches("fruity ").to_string();
        list.iter()
            .filter(|a| holds(text, &a.desc.name.to_lowercase()) || holds(text, &short(&a.desc.name)))
            .max_by_key(|a| (holds(text, &a.desc.name.to_lowercase()), a.desc.name.len()))
            .map(|a| (a.desc.uid(), a.desc.name.clone()))
    }

    fn add(&self) -> Reply {
        let called = self.after("called").or_else(|| self.after("named"));
        let to = self.low.split(" to ").nth(1).or_else(|| self.low.split(" on ").nth(1));
        let what = self.low.split(" to ").next().unwrap_or(&self.low);
        if let Some(t) = to.and_then(|t| self.target(t)) {
            let Some((uid, name)) = self.plugin(what, false) else { return Reply::Say(format!("I found no effect named in \"{}\".", self.text)) };
            let i = match t {
                Target::Track(i) => Some(i),
                Target::Channel(r) => {
                    let n = self.s.project.channels[r].mixer_track;
                    self.s.project.mixer.iter().position(|m| m.index == n)
                }
                Target::Lane(_) => None,
            };
            let Some(i) = i else { return self.no_target() };
            return Reply::Change(format!("Add {name} to {}", self.name(Target::Track(i))), vec![made(json!({ "op": "add_effect", "track": self.s.project.mixer[i].id.0, "plugin": uid }))]);
        }
        if let Some((uid, name)) = self.plugin(what, true) {
            return Reply::Change(format!("Add {name}"), vec![made(json!({ "op": "add_channel", "name": called, "plugin": uid }))]);
        }
        if self.any(&["channel", "sampler"]) {
            let name = called.unwrap_or("Sampler");
            return Reply::Change(format!("Add channel {name}"), vec![made(json!({ "op": "add_channel", "name": name }))]);
        }
        if self.plugin(what, false).is_some() {
            return Reply::Say("Say which mixer track the effect goes on, as in: add Reverb to track 2.".into());
        }
        Reply::Say(format!("I found no plugin named in \"{}\".", self.text))
    }

    fn remove(&self) -> Reply {
        let p = &self.s.project;
        if let Some((what, from)) = self.low.split_once(" from ") {
            let Some(Target::Track(i)) = self.target(from).map(|t| match t {
                Target::Channel(r) => p.mixer.iter().position(|m| m.index == p.channels[r].mixer_track).map_or(t, Target::Track),
                t => t,
            }) else {
                return self.no_target();
            };
            let slot = p.mixer[i].slots.iter().enumerate().find_map(|(k, sl)| {
                let name = crate::plugins::slot_label(&sl.as_ref()?.name).to_lowercase();
                (holds(what, &name) || holds(what, name.trim_start_matches("lemon "))).then_some((k, name))
            });
            let Some((k, name)) = slot else { return Reply::Say(format!("{} has no such effect.", self.name(Target::Track(i)))) };
            return Reply::Change(format!("Remove {name} from {}", self.name(Target::Track(i))), vec![made(json!({ "op": "remove_effect", "track": p.mixer[i].id.0, "slot": k }))]);
        }
        match self.target(&self.low) {
            Some(Target::Channel(r)) => Reply::Change(format!("Delete {}", self.channel_name(r)), vec![Command::DeleteChannel { channel: p.channels[r].id.0 }]),
            Some(_) => Reply::Say("I delete channels and effects only. For a mixer track, say: reset track 3.".into()),
            None => self.no_target(),
        }
    }

    fn rename(&self) -> Reply {
        let Some(name) = self.after("to").or_else(|| self.after("as")).filter(|n| !n.is_empty()) else {
            return Reply::Say("Say the new name after \"to\", as in: rename track 2 to Drums.".into());
        };
        let what = self.low.split(" to ").next().unwrap_or(&self.low);
        let Some(t) = self.target(what) else { return self.no_target() };
        Reply::Change(format!("Rename {} to {name}", self.name(t)), vec![self.set(t, json!({ "name": name }))])
    }

    fn mute(&self) -> Reply {
        let p = &self.s.project;
        if self.has("all") || self.starts(&["unsolo"]) {
            let on = self.starts(&["unmute", "enable", "unsolo"]);
            let all = (0..p.channels.len()).filter(|r| p.channels[*r].enabled != on).map(|r| self.set(Target::Channel(r), json!({ "enabled": on }))).collect::<Vec<_>>();
            return if all.is_empty() { Reply::Say("They are already.".into()) } else { Reply::Change(if on { "Unmute all channels" } else { "Mute all channels" }.into(), all) };
        }
        let Some(t) = self.target(&self.low) else { return self.no_target() };
        if self.starts(&["solo"]) {
            let commands: Vec<Command> = match t {
                Target::Channel(own) => (0..p.channels.len()).filter(|r| p.channels[*r].enabled != (*r == own)).map(|r| self.set(Target::Channel(r), json!({ "enabled": r == own }))).collect(),
                // The master carries the soloed track.
                Target::Track(own) => (1..p.mixer.len()).filter(|i| p.mixer[*i].enabled != (*i == own)).map(|i| self.set(Target::Track(i), json!({ "enabled": i == own }))).collect(),
                Target::Lane(_) => return Reply::Say("I can solo channels and mixer tracks.".into()),
            };
            return if commands.is_empty() { Reply::Say(format!("{} is soloed already.", self.name(t))) } else { Reply::Change(format!("Solo {}", self.name(t)), commands) };
        }
        let on = self.starts(&["unmute", "enable"]);
        Reply::Change(format!("{} {}", if on { "Unmute" } else { "Mute" }, self.name(t)), vec![self.set(t, json!({ "enabled": on }))])
    }

    fn route(&self) -> Reply {
        let p = &self.s.project;
        let Some((from, to)) = self.low.rsplit_once(" to ") else { return Reply::Say("Say where to, as in: route the snare to track 4.".into()) };
        let to = if holds(to, "master") { Some(0) } else { match self.target(to) {
            Some(Target::Track(i)) => Some(i),
            _ => self.numbers(to).first().and_then(|n| p.mixer.iter().position(|m| f64::from(m.index) == n.0)),
        } };
        let (Some(from), Some(to)) = (self.target(from), to) else { return self.no_target() };
        let what = format!("Route {} to {}", self.name(from), self.name(Target::Track(to)));
        match from {
            Target::Channel(_) => Reply::Change(what, vec![self.set(from, json!({ "track": p.mixer[to].id.0 }))]),
            Target::Track(i) if i != to => Reply::Change(what, vec![made(json!({ "op": "set_send", "from": p.mixer[i].id.0, "to": p.mixer[to].id.0, "level": 0.8 }))]),
            _ => Reply::Say("I can route channels and mixer tracks to another mixer track.".into()),
        }
    }

    fn volume(&self) -> Reply {
        let Some(t) = self.target(&self.low) else { return self.no_target() };
        let p = &self.s.project;
        let now = match t {
            Target::Channel(r) => p.channels[r].volume,
            Target::Track(i) => p.mixer[i].volume.unwrap_or(0.8),
            Target::Lane(_) => return Reply::Say("Playlist tracks have no volume.".into()),
        };
        // A track's or channel's own number is not the amount.
        let amount = self.numbers(&self.low).into_iter().rfind(|n| n.1 || self.has("to") || self.has("by")).map(|n| n.0 / 100.0);
        let to = match amount {
            Some(a) if self.has("by") && self.any(&["down", "lower", "quieter"]) => now - a,
            Some(a) if self.has("by") => now + a,
            Some(a) => a,
            None if self.any(&["down", "lower", "quieter"]) => now - 0.1,
            None if self.any(&["up", "raise", "louder"]) => now + 0.1,
            None => return Reply::Say(format!("{} is at {:.0}%.", self.name(t), now * 100.0)),
        };
        let to = (to.clamp(0.0, 1.0) * 1000.0).round() / 1000.0;
        Reply::Change(format!("{} volume to {:.0}%", self.name(t), to * 100.0), vec![self.set(t, json!({ "volume": to }))])
    }

    fn pan(&self) -> Reply {
        let left = self.has("left");
        let words = self.low.replace("left", "").replace("right", "");
        let Some(t) = self.target(&words).filter(|t| !matches!(t, Target::Lane(_))) else { return self.no_target() };
        let amount = self.numbers(&self.low).into_iter().rfind(|n| n.1).map(|n| (n.0 / 100.0).clamp(0.0, 1.0));
        let pan = match (self.any(&["center", "centre"]), left, self.has("right")) {
            (true, ..) => 0.0,
            (_, true, _) => -amount.unwrap_or(if self.any(&["hard", "fully"]) { 1.0 } else { 0.5 }),
            (_, _, true) => amount.unwrap_or(if self.any(&["hard", "fully"]) { 1.0 } else { 0.5 }),
            _ => return Reply::Say("Say left, right or centre, as in: pan the hat 30% left.".into()),
        };
        Reply::Change(format!("Pan {}", self.name(t)), vec![self.set(t, json!({ "pan": pan }))])
    }

    fn pattern_id(&self) -> Option<(u32, &os_model::Pattern)> {
        self.s.project.pattern(self.pattern).filter(|p| p.id.0 != 0).map(|p| (p.id.0, p))
    }

    /// `steps` alone on channel `row` in the current pattern.
    fn write(&self, row: usize, steps: &[u32]) -> Vec<Command> {
        let Some((pattern, p)) = self.pattern_id() else { return Vec::new() };
        let ch = &self.s.project.channels[row];
        let per = crate::edit::rack::per_step(self.s);
        let mut old: Vec<u32> = p.notes.iter().filter(|n| n.channel == ch.index).map(|n| n.position / per).collect();
        old.sort_unstable();
        old.dedup();
        let step = |step: u32, on: bool| Command::SetStep { pattern, channel: ch.id.0, step, on, mute: false };
        old.iter().filter(|k| !steps.contains(k)).map(|k| step(*k, false)).chain(steps.iter().filter(|k| !old.contains(k)).map(|k| step(*k, true))).collect()
    }

    fn steps(&self) -> Reply {
        let Some(Target::Channel(row)) = self.target(&self.low) else { return self.no_target() };
        if self.pattern_id().is_none() {
            return Reply::Say("There is no pattern to write in yet.".into());
        }
        let beat = u32::from(self.s.project.bar().1).max(1);
        let bar = beat * u32::from(self.s.project.bar().0).max(1);
        let every = |from: u32, by: u32| (from..bar).step_by(by.max(1) as usize).collect::<Vec<u32>>();
        let list: Vec<u32> = self.low.split(" on ").nth(1).map(|t| self.numbers(&t.replace(" and ", " ").replace("step", " "))).unwrap_or_default().iter().map(|n| n.0 as u32).collect();
        let steps = if self.starts(&["clear"]) {
            Vec::new()
        } else if self.any(&["every other beat", "backbeat"]) {
            every(beat, beat * 2)
        } else if self.any(&["offbeat", "offbeats"]) {
            every(beat / 2, beat)
        } else if self.any(&["every beat", "four on the floor", "each beat"]) {
            every(0, beat)
        } else if self.any(&["every other step", "every second step"]) {
            every(0, 2)
        } else if self.any(&["every step", "all steps"]) {
            every(0, 1)
        } else if let Some(n) = self.low.split("every ").nth(1).and_then(|t| self.numbers(t).first().map(|n| n.0)) {
            every(0, n as u32)
        } else if !list.is_empty() {
            let by = if self.has("beats") { beat } else { 1 };
            list.iter().filter_map(|n| n.checked_sub(1).map(|n| n * by)).filter(|k| *k < bar * 8).collect()
        } else {
            return Reply::Say("Say where the steps go, as in: put the kick on every beat, or: put the clap on steps 5 and 13.".into());
        };
        let commands = self.write(row, &steps);
        if commands.is_empty() {
            return Reply::Say("It plays those steps already.".into());
        }
        Reply::Change(format!("Steps of {}", self.channel_name(row)), commands)
    }

    /// The genre a request for a beat names.
    fn steps_genre(&self) -> Option<usize> {
        if !self.any(&["beat", "groove", "drums", "drum pattern", "steps", "pattern"]) {
            return None;
        }
        let low = self.low.replace("hip-hop", "hip hop").replace("lofi", "lo-fi").replace("dnb", "drum and bass");
        (0..GENRES.len()).filter(|i| holds(&low, &GENRES[*i].name.to_lowercase())).max_by_key(|i| GENRES[*i].name.len())
    }

    /// Steps in the style of a genre for every drum channel, told by its name.
    fn beat(&self, genre: usize, rng: &mut Rng) -> Reply {
        let g = &GENRES[genre];
        if self.pattern_id().is_none() {
            return Reply::Say("There is no pattern to write in yet.".into());
        }
        let sixteenths = u32::from(self.s.project.ppq.max(4)) / 4;
        let per = crate::edit::rack::per_step(self.s).max(1);
        let mut commands = Vec::new();
        let mut parts: Vec<Part> = Vec::new();
        for row in 0..self.s.project.channels.len() {
            let part = match Instrument::of(std::path::Path::new(&format!("{}.wav", self.channel_name(row)))) {
                Instrument::Kick => Part::Kick,
                Instrument::Snare => Part::Snare,
                Instrument::ClosedHat => Part::Hat,
                Instrument::OpenHat => Part::Open,
                _ => continue,
            };
            // One channel for each part: a clap and a snare together would only double.
            if parts.contains(&part) {
                continue;
            }
            parts.push(part);
            let mut steps: Vec<u32> = g.steps(part, rng).iter().map(|k| u32::from(*k) * sixteenths / per).collect();
            steps.dedup();
            commands.extend(self.write(row, &steps));
        }
        if parts.is_empty() {
            return Reply::Say("I found no kick, snare, clap or hat by name in the channel rack to write a beat for.".into());
        }
        Reply::Change(format!("{} beat", g.name), commands)
    }

    fn quantize(&self) -> Reply {
        let Some(Target::Channel(row)) = self.target(&self.low).or((self.channel < self.s.project.channels.len()).then_some(Target::Channel(self.channel))) else { return self.no_target() };
        let Some((pattern, p)) = self.pattern_id() else { return Reply::Say("There is no pattern to quantize.".into()) };
        let ch = &self.s.project.channels[row];
        let per = crate::edit::rack::per_step(self.s).max(1);
        let mut moved = false;
        let notes: Vec<NoteIn> = p
            .notes
            .iter()
            .filter(|n| n.channel == ch.index)
            .map(|n| {
                let mut to = NoteIn::of(n, ch.id.0);
                to.position = (n.position + per / 2) / per * per;
                moved |= to.position != n.position;
                to
            })
            .collect();
        if !moved {
            return Reply::Say(format!("Every note of {} is on a step already.", self.channel_name(row)));
        }
        Reply::Change(format!("Quantize {}", self.channel_name(row)), vec![Command::SetNotes { pattern, channel: Some(ch.id.0), notes }])
    }

    /// Playlist tracks take the names and colours of the channels, in order.
    fn match_lanes(&self) -> Reply {
        let p = &self.s.project;
        let commands: Vec<Command> = (0..p.channels.len().min(500))
            .map(|r| self.set(Target::Lane(r as u16 + 1), json!({ "name": self.channel_name(r), "color": crate::control::command::color_text(p.channels[r].color) })))
            .collect();
        if commands.is_empty() { Reply::Say("There are no channels.".into()) } else { Reply::Change("Playlist tracks as the channels".into(), commands) }
    }

    /// "Set cutoff on Pluck to 40%": a control of the plugin on a channel.
    fn param(&self) -> Reply {
        if !self.starts(&["set", "turn", "change", "raise", "lower"]) {
            return self.unknown();
        }
        let Some((what, value)) = self.low.rsplit_once(" to ") else { return self.unknown() };
        let Some(value) = self.numbers(value).first().map(|n| if n.1 || n.0 > 1.0 { n.0 / 100.0 } else { n.0 }).filter(|v| (0.0..=1.0).contains(v)) else { return self.unknown() };
        let row = match self.target(what) {
            Some(Target::Channel(r)) => r,
            None => self.channel,
            _ => return Reply::Say("I can set the controls of a channel's plugin, as in: set cutoff on Pluck to 40%.".into()),
        };
        let Some(ch) = self.s.project.channels.get(row) else { return self.no_target() };
        let list = crate::control::command::owner_key(self.s, ch.id.0).and_then(|k| self.s.params.lists.get(&k));
        let Some(list) = list else { return Reply::Say(format!("{} has no plugin whose controls I can reach.", self.channel_name(row))) };
        let found = list.params.iter().filter(|e| !e.hidden && holds(what, &e.name.to_lowercase())).max_by_key(|e| e.name.len());
        match found {
            Some(e) => Reply::Change(format!("{} of {} to {:.0}%", e.name, self.channel_name(row), value * 100.0), vec![Command::SetParam { owner: ch.id.0, param: e.id, value, from: None }]),
            None => {
                let some: Vec<&str> = list.params.iter().filter(|e| !e.hidden).take(12).map(|e| e.name.as_str()).collect();
                Reply::Say(format!("I found no such control on {}. It has: {}.", self.channel_name(row), some.join(", ")))
            }
        }
    }

    fn answer(&self) -> Reply {
        let p = &self.s.project;
        let channels = || (0..p.channels.len()).map(|r| self.channel_name(r)).collect::<Vec<_>>();
        let effects = || {
            p.mixer
                .iter()
                .enumerate()
                .filter_map(|(i, m)| {
                    let v: Vec<String> = m.slots.iter().flatten().map(|s| crate::plugins::slot_label(&s.name).to_string()).collect();
                    (!v.is_empty()).then(|| format!("{}: {}", self.name(Target::Track(i)), v.join(", ")))
                })
                .collect::<Vec<_>>()
        };
        let say = |v: Vec<String>, none: &str| if v.is_empty() { none.to_string() } else { format!("{}.", v.join("; ")) };
        if self.any(&["tempo", "bpm", "fast"]) {
            return Reply::Say(format!("The tempo is {} BPM.", self.s.tempo()));
        }
        if self.any(&["effect", "effects"]) {
            return Reply::Say(say(effects(), "There are no effects in the mixer."));
        }
        if self.any(&["channel", "channels", "instrument", "instruments"]) {
            return Reply::Say(format!("{} channels: {}", p.channels.len(), say(channels(), "none.")));
        }
        if self.any(&["muted"]) {
            return Reply::Say(say((0..p.channels.len()).filter(|r| !p.channels[*r].enabled).map(|r| self.channel_name(r)).collect(), "No channel is muted."));
        }
        if self.any(&["project", "song", "everything", "here"]) {
            let clips = p.arrangement().map_or(0, |a| a.clips.len());
            return Reply::Say(format!(
                "{} BPM, {} channels, {} patterns, {clips} clips in the arranger. Channels: {} Effects: {}",
                self.s.tempo(), p.channels.len(), p.patterns.len(), say(channels(), "none."), say(effects(), "none."),
            ));
        }
        self.unknown()
    }
}

/// A command from its JSON form, which this module writes itself.
fn made(mut v: Value) -> Command {
    // Settings left out are not the same as settings given as null.
    if let Some(o) = v.as_object_mut() {
        o.retain(|_, v| !v.is_null());
    }
    serde_json::from_value(v).expect("a command of the control plane")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control::{apply_in, settle_in, By};

    fn session() -> Session {
        let mut s = Session::new(crate::projects::test_project(), crate::transport::Transport::new(None), crate::settings_file::SettingsStore::memory());
        settle_in(&mut s);
        s
    }

    fn ask(s: &Session, text: &str) -> Vec<Reply> {
        read(s, text, 0, 1, &mut Rng(3))
    }

    /// Asks, and applies what comes back.
    fn run(s: &mut Session, text: &str) {
        for r in ask(s, text) {
            let Reply::Change(_, commands) = r else { panic!("{text}: {r:?}") };
            apply_in(s, &By::User, None, commands).unwrap_or_else(|e| panic!("{text}: {e}"));
        }
    }

    fn steps(s: &Session, row: usize) -> Vec<u32> {
        let per = crate::edit::rack::per_step(s);
        let index = s.project.channels[row].index;
        s.project.pattern(1).unwrap().notes.iter().filter(|n| n.channel == index).map(|n| n.position / per).collect()
    }

    #[test]
    fn requests_become_undoable_commands() {
        let mut s = session();
        run(&mut s, "Set the tempo to 128, then mute the clap and pan the hat 30% left.");
        assert_eq!(s.tempo(), 128.0);
        assert!(!s.project.channels[1].enabled);
        assert!((s.project.channels[2].pan + 0.3).abs() < 0.01, "{}", s.project.channels[2].pan);
        run(&mut s, "turn the kick volume to 50%");
        assert!((s.project.channels[0].volume - 0.5).abs() < 0.001);
        run(&mut s, "turn the kick down");
        assert!((s.project.channels[0].volume - 0.4).abs() < 0.001);
        run(&mut s, "rename track 2 to Drum Bus");
        assert_eq!(s.project.mixer[2].name.as_deref(), Some("Drum Bus"));
        run(&mut s, "route the snare to the drum bus track");
        assert_eq!(s.project.channels[3].mixer_track, 2);
        run(&mut s, "route track 5 to track 2");
        assert!(s.project.mixer[5].routes.contains(&2));
        run(&mut s, "color the pluck blue");
        assert!(s.project.channels[4].color.is_some());
        run(&mut s, "solo the pluck");
        assert_eq!(s.project.channels.iter().map(|c| c.enabled).collect::<Vec<_>>(), [false, false, false, false, true]);
        run(&mut s, "add a channel called Shaker Loop");
        assert_eq!(s.project.channels.last().unwrap().name.as_deref(), Some("Shaker Loop"));
        run(&mut s, "delete the shaker loop");
        assert_eq!(s.project.channels.len(), 5);
        run(&mut s, "name the playlist tracks after the channels");
        assert_eq!(s.project.arrangement().unwrap().tracks[1].name.as_deref(), Some("Clap"));
    }

    #[test]
    fn step_sequences_are_written_cleared_and_quantized() {
        let mut s = session();
        run(&mut s, "put the kick on every beat");
        assert_eq!(steps(&s, 0), [0, 4, 8, 12]);
        run(&mut s, "put the clap on steps 5 and 13");
        assert_eq!(steps(&s, 1), [4, 12]);
        run(&mut s, "clear the steps of the kick");
        assert!(steps(&s, 0).is_empty());
        run(&mut s, "write a house beat");
        assert!([0, 4, 8, 12, 16, 20, 24, 28].iter().all(|k| steps(&s, 0).contains(k)));
        assert!(steps(&s, 3).is_empty(), "the clap has the snare's part already");
        let index = s.project.channels[4].index;
        crate::edit::patterns::pat_mut(&mut s, 1).notes.push(os_model::Note::step(index, 29));
        settle_in(&mut s);
        run(&mut s, "quantize the pluck");
        assert_eq!(s.project.pattern(1).unwrap().notes.iter().find(|n| n.channel == index).unwrap().position, 24);
    }

    #[test]
    fn it_answers_opens_and_says_what_it_cannot_do() {
        let s = session();
        assert_eq!(ask(&s, "open the mixer and play"), [Reply::Open(Window::Mixer), Reply::Play]);
        assert_eq!(ask(&s, "Please stop."), [Reply::Stop]);
        let said = |t: &str| match &ask(&s, t)[..] {
            [Reply::Say(x)] => x.clone(),
            r => panic!("{t}: {r:?}"),
        };
        assert!(said("What is the tempo?").contains("130"));
        assert!(said("which channels are there?").contains("Kick; Clap; Hat; Snare; Pluck"));
        assert!(said("mute the tuba").contains("could not tell"));
        assert!(said("sing me a song").contains("did not understand"));
        assert!(said("set the tempo to 9000").contains("522"));
    }
}
