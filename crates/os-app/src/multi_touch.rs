// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The mixer's Multi-touch control (its title bar's hand button): while it is on, each finger on a touch screen moves
//! the fader, pan, stereo or send knob it came down on, several at once. A finger that comes down on anything else is
//! the mouse, as with the switch off. Moves made while fingers overlap are one undo step from the last finger's landing.

use crate::app::{Action, App, Drag, Win};
use crate::knobs::KnobId;
use crate::prefs::{self, Check};

pub static MULTI_TOUCH: Check = Check { key: "mixer_multi_touch", label: "Multi-touch control", default: false };

/// Where a finger is in its touch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Down,
    Move,
    Up,
}

/// The fingers holding a control: the finger, the mixer track it changes, and its drag as it would be the mouse's.
#[derive(Default)]
pub struct Fingers(Vec<(u64, u16, Drag)>);

fn track_of(a: &Action) -> Option<u16> {
    match a {
        Action::Fader(t) => Some(*t),
        Action::Knob(KnobId::MixPan(t) | KnobId::MixSep(t) | KnobId::Send(t, _)) => Some(*t),
        _ => None,
    }
}

impl App {
    /// Finger `finger` at (`x`, `y`) of the current surface. True when it holds a mixer control, so it is not the mouse.
    pub fn multi_touch(&mut self, phase: Phase, finger: u64, x: f32, y: f32) -> bool {
        let held = self.fingers.0.iter().position(|f| f.0 == finger);
        match (phase, held) {
            (Phase::Down, _) => {
                if !prefs::check(&MULTI_TOUCH) || self.drag.is_some() || self.alt || self.modal_open() || self.state.playlist.popup.is_some() || !self.state.shown(Win::Mixer) {
                    return false;
                }
                let Some(t) = self.top_hit(x, y).and_then(|h| track_of(&h.action)) else { return false };
                self.mouse = (x, y);
                self.mouse_down();
                self.pressed = None;
                let Some(drag) = self.drag.take() else { return true };
                self.fingers.0.retain(|f| f.0 != finger);
                self.fingers.0.push((finger, t, drag));
                if self.fingers.0.len() > 1 {
                    self.hold_step();
                }
                true
            }
            (Phase::Move, Some(i)) => {
                self.drag = Some(self.fingers.0[i].2.clone());
                self.mouse_move(x, y);
                self.drag = None;
                true
            }
            (Phase::Up, Some(i)) => {
                let (_, _, drag) = self.fingers.0.remove(i);
                self.drag = Some(drag);
                self.mouse_up();
                self.drag = None;
                if !self.fingers.0.is_empty() {
                    self.hold_step();
                }
                true
            }
            (_, None) => false,
        }
    }

    /// An undo step over every track a finger holds, so none moves outside one.
    fn hold_step(&mut self) {
        if !prefs::check(&prefs::UNDO_KNOB_TWEAKS) {
            return;
        }
        let mut tracks: Vec<u16> = Vec::new();
        for (_, t, drag) in &self.fingers.0 {
            tracks.push(*t);
            if let Drag::Fader { others, .. } = drag {
                tracks.extend(others.iter().map(|o| o.0));
            }
        }
        tracks.sort_unstable();
        tracks.dedup();
        let regions = tracks.into_iter().map(crate::control::command::Region::Track);
        crate::control::edit_press_all(&mut self.state.session, crate::history::MIXER_VOLUME, regions);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_fingers_move_two_faders_and_one_undo_takes_both_back() {
        let Ok(mut c) = os_ui::Canvas::new(1500, 900, 1.0) else { return };
        let mut a = App::new(None);
        a.state.session.project = crate::locked::Locked::new(crate::projects::test_project());
        a.state.z = vec![Win::Mixer];
        a.paint(&mut c, None);
        let at = |a: &App, t: u16| a.hits.iter().rev().find(|h| h.action == Action::Fader(t)).map(|h| (h.rect.cx(), h.rect.cy())).expect("a fader");
        let (p, q) = (at(&a, 1), at(&a, 2));
        assert!(!a.multi_touch(Phase::Down, 7, p.0, p.1), "off: the finger is the mouse");
        prefs::set_check(&MULTI_TOUCH, true);
        let vol = |a: &App, t: u16| crate::edit::mixer::volume(&a.state.session, t);
        let was = (vol(&a, 1), vol(&a, 2));
        assert!(a.multi_touch(Phase::Down, 7, p.0, p.1));
        assert!(a.multi_touch(Phase::Down, 8, q.0, q.1));
        a.multi_touch(Phase::Move, 7, p.0, p.1 + 30.0);
        a.multi_touch(Phase::Move, 8, q.0, q.1 + 60.0);
        a.multi_touch(Phase::Move, 7, p.0, p.1 + 40.0);
        let now = (vol(&a, 1), vol(&a, 2));
        assert!(now.0 < was.0 && now.1 < was.1 && was.1 - now.1 > was.0 - now.0, "{was:?} {now:?}");
        assert!(a.multi_touch(Phase::Up, 7, p.0, p.1 + 40.0));
        assert!(a.multi_touch(Phase::Up, 8, q.0, q.1 + 60.0));
        assert_eq!((vol(&a, 1), vol(&a, 2)), now, "letting go changes nothing");
        assert!(a.drag.is_none());
        crate::history::undo_in(&mut a.state.session);
        assert_eq!((vol(&a, 1), vol(&a, 2)), was, "one step");
        prefs::set_check(&MULTI_TOUCH, false);
    }
}
