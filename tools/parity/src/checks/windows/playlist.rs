// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The playlist: the tools, the mouse with its modifier keys, tracks, markers, the zoom levels and the keys.

use os_app::app::{Action, Win};
use os_app::playlist::{PGeom, PickKind, PlTool, clip_at};
use os_model::{Clip, ClipSource, TimeMarker};

use super::{SHORTCUTS, both, same, used};
use crate::checks::{Check, Outcome};
use crate::desk::{Button::{self, Left, Right}, Desk};
use crate::lab::BEAT;

const PLAYLIST: &str = "playlist.htm";
const AREA: &str = "Playlist";
const BAR: u32 = 4 * BEAT;

type Done = Result<Outcome, String>;
/// A clip's start and end in beats from 0, its track from 1 and its pattern.
type Span = (u32, u32, u16, u16);

/// A check with the playlist in front, the time wide enough to aim at a beat, snapping to beats.
fn list(id: &str, page: &str, expected: &str, act: impl Fn(&mut Desk) -> Done + 'static) -> Check {
    used(&format!("playlist.{id}"), AREA, page, expected, move |d| {
        d.focus(Win::Playlist);
        d.app.state.playlist_bar_w = 160.0;
        d.app.state.playlist.snap = os_app::snap::EditorSnap::Grid(os_app::playlist::Snap::Beat);
        d.settle();
        act(d)
    })
}

/// What [`super::studio`] puts there.
const SONG: [Span; 3] = [(0, 4, 1, 1), (0, 4, 2, 2), (4, 8, 1, 1)];

fn spans(d: &Desk) -> Vec<Span> {
    let mut all: Vec<Span> = d.clips().iter().map(|c| {
        let ClipSource::Pattern(n) = c.source else { return (c.position / BEAT, c.end() / BEAT, c.track + 1, 0) };
        (c.position / BEAT, c.end() / BEAT, c.track + 1, n)
    }).collect();
    all.sort_unstable();
    all
}

fn chosen(d: &Desk) -> Vec<Span> {
    let all = d.clips();
    let mut picked: Vec<Span> = d.app.state.playlist.sel.iter().map(|&i| {
        let c = all[i];
        let n = if let ClipSource::Pattern(n) = c.source { n } else { 0 };
        (c.position / BEAT, c.end() / BEAT, c.track + 1, n)
    }).collect();
    picked.sort_unstable();
    picked
}

pub(super) fn geom(d: &Desk) -> Result<PGeom, String> {
    Ok(PGeom::new(&d.app.state, d.find(|a| *a == Action::PlaylistArea)?))
}

/// The point `beat` beats in, in the lower half of a track counted from 1 (the title strip is at the top).
fn at(d: &Desk, beat: f32, track: u16) -> Result<(f32, f32), String> {
    let g = geom(d)?;
    let (top, next) = (g.y_of(track - 1), g.y_of(track));
    Ok((g.x_of(beat * BEAT as f32), top + (next - top) * 0.7))
}

fn click(d: &mut Desk, button: Button, held: &str, beat: f32, track: u16) -> Result<(), String> {
    let p = at(d, beat, track)?;
    d.click_at(button, held, p);
    Ok(())
}

fn drag(d: &mut Desk, button: Button, held: &str, from: (f32, u16), to: (f32, u16)) -> Result<(), String> {
    let (a, b) = (at(d, from.0, from.1)?, at(d, to.0, to.1)?);
    d.drag(button, held, a, b);
    Ok(())
}

/// Drags an end of the clip of track 1 there, `inside` pixels from it.
fn edge_drag(d: &mut Desk, held: &str, end: f32, inside: f32, to: f32) -> Result<(), String> {
    let (a, b) = (at(d, end, 1)?, at(d, to, 1)?);
    d.drag(Left, held, (a.0 + inside, a.1), (b.0 + inside, b.1));
    Ok(())
}

/// The clip that starts at this beat of track 1: its end, and the beats of its source it shows.
fn shown_part(d: &Desk, start: u32) -> Result<(u32, u32, u32), String> {
    let c = d.clips().iter().find(|c| c.position == start * BEAT && c.track == 0).copied().ok_or("no clip starts there")?;
    let w = c.window.unwrap_or((0.0, f64::from(c.length)));
    Ok((c.end() / BEAT, w.0 as u32 / BEAT, w.1 as u32 / BEAT))
}

/// Selects the clips under these points.
fn select(d: &mut Desk, clips: &[(f32, u16)]) -> Result<(), String> {
    let g = geom(d)?;
    let mut sel = Vec::new();
    for &(beat, track) in clips {
        let p = at(d, beat, track)?;
        sel.push(clip_at(&d.app.state.session, &g, p.0, p.1).ok_or("no clip there")?);
    }
    d.app.state.playlist.sel = sel;
    Ok(())
}

fn with_tool(d: &mut Desk, tool: PlTool) -> Result<(), String> {
    d.click(Left, "", |a| *a == Action::PlTool(tool))
}

/// The beats across the window, and the first one in view.
fn view(d: &Desk) -> Result<(f32, f32), String> {
    let g = geom(d)?;
    let round = |v: f32| (v * 100.0).round() / 100.0;
    Ok((round(g.grid.w / g.ppt / BEAT as f32), round(g.scroll_x / g.ppt / BEAT as f32)))
}

fn picks(id: &str, key: &'static str, wanted: PlTool) -> Check {
    list(id, SHORTCUTS, &format!("{key} picks the {wanted:?} tool"), move |d| {
        d.app.state.playlist.tool = if wanted == PlTool::Draw { PlTool::Paint } else { PlTool::Draw };
        d.key(key)?;
        Ok(same(d.app.state.playlist.tool, wanted))
    })
}

/// A key on the selected clip at bar 2 of track 1.
fn after(id: &str, page: &str, expected: &str, key: &'static str, wanted: Vec<Span>) -> Check {
    list(id, page, expected, move |d| {
        select(d, &[(5.0, 1)])?;
        d.key(key)?;
        Ok(same(spans(d), wanted.clone()))
    })
}

fn tracks_on(d: &Desk) -> Vec<bool> {
    let all = d.project().arrangements[0].tracks.clone();
    (0..4).map(|i| all.iter().find(|t| t.number == i + 1).is_none_or(|t| t.enabled)).collect()
}

fn markers(d: &Desk) -> Vec<TimeMarker> {
    d.project().arrangements[0].markers.clone()
}

fn led(track: u16) -> impl Fn(&Action) -> bool {
    move |a| *a == Action::PlLed(track - 1)
}

fn muted(d: &Desk) -> Vec<Span> {
    let mut all: Vec<Span> = d.clips().iter().filter(|c| c.muted).map(|c: &Clip| (c.position / BEAT, c.end() / BEAT, c.track + 1, 0)).collect();
    all.sort_unstable();
    all
}

pub fn checks() -> Vec<Check> {
    vec![
        picks("tool-draw", "P", PlTool::Draw),
        picks("tool-paint", "B", PlTool::Paint),
        picks("tool-delete", "D", PlTool::Delete),
        picks("tool-mute", "T", PlTool::Mute),
        picks("tool-slip", "S", PlTool::Slip),
        picks("tool-slice", "C", PlTool::Slice),
        picks("tool-select", "E", PlTool::Select),
        picks("tool-zoom", "Z", PlTool::Zoom),
        picks("tool-playback", "Y", PlTool::Playback),
        list("draw", PLAYLIST, "in Draw a left click adds the current clip", |d| {
            click(d, Left, "", 8.2, 3)?;
            Ok(same(spans(d).last().copied(), Some((8, 12, 3, 1))))
        }),
        list("draw-drag", PLAYLIST, "dragging before letting go moves the new clip", |d| {
            drag(d, Left, "", (8.2, 3), (12.2, 4))?;
            Ok(same(spans(d).last().copied(), Some((12, 16, 4, 1))))
        }),
        list("draw-alt", PLAYLIST, "Alt adds a clip without the snap", |d| {
            click(d, Left, "Alt", 8.5, 3)?;
            let at = d.clips().last().map(|c| c.position);
            Ok(Outcome { pass: at.is_some_and(|p| p.abs_diff(8 * BEAT + BEAT / 2) <= 3), measured: format!("tick {at:?}") })
        }),
        list("draw-shift", PLAYLIST, "Shift with Draw paints", |d| {
            drag(d, Left, "Shift", (8.2, 3), (18.0, 3))?;
            Ok(same(spans(d)[3..].to_vec(), vec![(8, 12, 3, 1), (12, 16, 3, 1), (16, 20, 3, 1)]))
        }),
        list("paint", PLAYLIST, "in Paint a drag adds a clip after the other", |d| {
            with_tool(d, PlTool::Paint)?;
            drag(d, Left, "", (8.2, 3), (18.0, 3))?;
            Ok(same(spans(d)[3..].to_vec(), vec![(8, 12, 3, 1), (12, 16, 3, 1), (16, 20, 3, 1)]))
        }),
        list("click-source", PLAYLIST, "a click on a clip makes it the one that is added next", |d| {
            click(d, Left, "", 2.0, 2)?;
            click(d, Left, "", 8.2, 3)?;
            Ok(same(spans(d).last().copied(), Some((8, 12, 3, 2))))
        }),
        list("right-delete", PLAYLIST, "a right click deletes a clip", |d| {
            click(d, Right, "", 6.0, 1)?;
            Ok(same(spans(d), SONG[..2].to_vec()))
        }),
        list("right-delete-drag", PLAYLIST, "dragging with the right button deletes every clip on the way", |d| {
            drag(d, Right, "", (2.0, 1), (6.0, 1))?;
            Ok(same(spans(d), vec![SONG[1]]))
        }),
        list("delete-tool", PLAYLIST, "Delete removes the clips a drag passes over", |d| {
            with_tool(d, PlTool::Delete)?;
            drag(d, Left, "", (2.0, 1), (6.0, 1))?;
            Ok(same(spans(d), vec![SONG[1]]))
        }),
        list("mute-tool", PLAYLIST, "Mute mutes the clips a drag passes over", |d| {
            with_tool(d, PlTool::Mute)?;
            drag(d, Left, "", (2.0, 1), (6.0, 1))?;
            Ok(same(muted(d), vec![(0, 4, 1, 0), (4, 8, 1, 0)]))
        }),
        list("mute-track-switch", PLAYLIST, "a muted clip stays muted when its track is switched off and on", |d| {
            with_tool(d, PlTool::Mute)?;
            click(d, Left, "", 2.0, 1)?;
            d.click(Left, "", led(1))?;
            d.click(Left, "", led(1))?;
            Ok(same(muted(d), vec![(0, 4, 1, 0)]))
        }),
        list("move", PLAYLIST, "dragging a clip moves it in time and between tracks", |d| {
            drag(d, Left, "", (6.0, 1), (10.0, 3))?;
            Ok(same(spans(d), vec![SONG[0], SONG[1], (8, 12, 3, 1)]))
        }),
        list("clone", PLAYLIST, "Shift and a drag copy the clip", |d| {
            drag(d, Left, "Shift", (6.0, 1), (10.0, 1))?;
            Ok(same(spans(d), vec![SONG[0], SONG[1], SONG[2], (8, 12, 1, 1)]))
        }),
        list("resize", PLAYLIST, "dragging the right edge changes the length", |d| {
            let (a, b) = (at(d, 8.0, 1)?, at(d, 6.0, 1)?);
            d.drag(Left, "", (a.0 - 2.0, a.1), (b.0 - 2.0, b.1));
            Ok(same(spans(d), vec![SONG[0], SONG[1], (4, 6, 1, 1)]))
        }),
        list("resize-left", PLAYLIST, "dragging the left edge moves the start and leaves the content in place", |d| {
            let (a, b) = (at(d, 4.0, 1)?, at(d, 6.0, 1)?);
            d.drag(Left, "", (a.0 + 2.0, a.1), (b.0 + 2.0, b.1));
            let from = d.clips().iter().find(|c| c.position == 6 * BEAT).and_then(|c| c.window).map(|w| w.0);
            Ok(both(same(spans(d), vec![SONG[0], SONG[1], (6, 8, 1, 1)]), same(from, Some(f64::from(2 * BEAT)))))
        }),
        list("resize-left-key", SHORTCUTS, "Ctrl+Alt+Home switches resizing from the left", |d| {
            d.key("Ctrl+Alt+Home")?;
            let (a, b) = (at(d, 4.0, 1)?, at(d, 6.0, 1)?);
            d.drag(Left, "", (a.0 + 2.0, a.1), (b.0 + 2.0, b.1));
            Ok(same(spans(d), vec![SONG[0], SONG[1], (6, 10, 1, 1)]))
        }),
        list("slip", PLAYLIST, "Slip edit moves the content and leaves the start and end", |d| {
            let (a, b) = (at(d, 8.0, 1)?, at(d, 6.0, 1)?);
            d.drag(Left, "", (a.0 - 2.0, a.1), (b.0 - 2.0, b.1));
            with_tool(d, PlTool::Slip)?;
            drag(d, Left, "", (5.5, 1), (4.5, 1))?;
            let c = d.clips().iter().find(|c| c.position == 4 * BEAT).copied().ok_or("the clip is gone")?;
            Ok(same((c.end() / BEAT, c.window.map(|w| w.0)), (6, Some(f64::from(BEAT)))))
        }),
        list("ripple-end", PLAYLIST, "Slip on a clip's end moves the end with its content", |d| {
            with_tool(d, PlTool::Slip)?;
            edge_drag(d, "", 8.0, -2.0, 6.0)?;
            Ok(same(shown_part(d, 4)?, (6, 2, 4)))
        }),
        list("ripple-start", PLAYLIST, "Slip on a clip's start moves the start with its content", |d| {
            with_tool(d, PlTool::Slip)?;
            edge_drag(d, "", 4.0, 2.0, 5.0)?;
            Ok(same(shown_part(d, 5)?, (8, 0, 3)))
        }),
        list("ripple-extend", PLAYLIST, "a cut clip's end pulled out again shows what was cut from its start", |d| {
            with_tool(d, PlTool::Slip)?;
            edge_drag(d, "", 8.0, -2.0, 6.0)?;
            edge_drag(d, "", 6.0, -2.0, 7.0)?;
            Ok(same(shown_part(d, 4)?, (7, 1, 4)))
        }),
        list("ripple-shift", SHORTCUTS, "Shift on a clip's end is a ripple edit in the Draw tool", |d| {
            edge_drag(d, "Shift", 8.0, -2.0, 6.0)?;
            Ok(same(shown_part(d, 4)?, (6, 2, 4)))
        }),
        list("ripple-alt", PLAYLIST, "Alt turns snapping off while ripple editing", |d| {
            with_tool(d, PlTool::Slip)?;
            edge_drag(d, "Alt", 8.0, -2.0, 6.5)?;
            let c = d.clips().iter().find(|c| c.position == 4 * BEAT).copied().ok_or("the clip is gone")?;
            Ok(Outcome { pass: c.end().abs_diff(6 * BEAT + BEAT / 2) < BEAT / 8, measured: format!("the end is at tick {} of {BEAT} a beat", c.end()) })
        }),
        list("shift-v-drag", PLAYLIST, "Shift+V and a drag copies a clip and makes the copy unique", |d| {
            let before = d.project().patterns.len();
            drag(d, Left, "Shift+V", (5.5, 1), (9.5, 1))?;
            let copy = d.clips().iter().find(|c| c.position == 8 * BEAT).copied().ok_or("no copy")?;
            Ok(same((d.clips().len(), d.project().patterns.len(), copy.source == ClipSource::Pattern(1)), (4, before + 1, false)))
        }),
        list("right-alt-mute", SHORTCUTS, "right Alt with the left button mutes the selection", |d| {
            select(d, &[(2.0, 1), (5.5, 1)])?;
            click(d, Left, "RAlt", 2.0, 1)?;
            Ok(same(muted(d), vec![(0, 4, 1, 0), (4, 8, 1, 0)]))
        }),
        list("right-alt-quantize", SHORTCUTS, "right Alt with the right button quantizes the selection", |d| {
            let i = d.clips().iter().position(|c| c.position == 4 * BEAT).ok_or("no clip")?;
            d.app.state.session.project.get_mut().arrangements[0].clips[i].position += BEAT / 4;
            select(d, &[(6.0, 1)])?;
            click(d, Right, "RAlt", 6.0, 1)?;
            Ok(same(d.clips()[i].position, 4 * BEAT))
        }),
        list("rescale", PLAYLIST, "right Shift on the end of the last selected clip moves the clips apart", |d| {
            select(d, &[(2.0, 1), (5.5, 1)])?;
            edge_drag(d, "RShift", 8.0, -2.0, 16.0)?;
            Ok(same(spans(d), vec![SONG[0], SONG[1], (8, 12, 1, 1)]))
        }),
        list("rescale-alt", PLAYLIST, "Alt rescales the placement by quarters", |d| {
            select(d, &[(2.0, 1), (5.5, 1)])?;
            edge_drag(d, "RShift+Alt", 8.0, -2.0, 11.6)?;
            Ok(same(spans(d), vec![SONG[0], SONG[1], (6, 10, 1, 1)]))
        }),
        list("slice", PLAYLIST, "Slice cuts the clips a vertical drag passes over", |d| {
            with_tool(d, PlTool::Slice)?;
            drag(d, Left, "", (2.0, 1), (2.0, 2))?;
            Ok(same(spans(d), vec![(0, 2, 1, 1), (0, 2, 2, 2), (2, 4, 1, 1), (2, 4, 2, 2), SONG[2]]))
        }),
        list("slice-plays-on", PLAYLIST, "the right part of a cut clip starts where the left one ends", |d| {
            with_tool(d, PlTool::Slice)?;
            click(d, Left, "", 2.0, 1)?;
            let c = d.clips().iter().find(|c| c.position == 2 * BEAT).copied().ok_or("nothing was cut")?;
            Ok(same(c.window.map(|w| w.0), Some(f64::from(2 * BEAT))))
        }),
        list("slice-right-shift", PLAYLIST, "right Shift slices in the Draw tool", |d| {
            click(d, Left, "RShift", 2.0, 1)?;
            Ok(same(spans(d), vec![(0, 2, 1, 1), SONG[1], (2, 4, 1, 1), SONG[2]]))
        }),
        list("slice-trim", SHORTCUTS, "right Shift with the right button cuts and deletes the smaller part", |d| {
            click(d, Right, "RShift", 3.0, 1)?;
            Ok(same(spans(d), vec![(0, 3, 1, 1), SONG[1], SONG[2]]))
        }),
        list("slice-insert", SHORTCUTS, "Insert cuts the clip at the cursor", |d| {
            let p = at(d, 2.0, 1)?;
            d.app.mouse_move(p.0, p.1);
            d.key("Ins")?;
            Ok(same(spans(d), vec![(0, 2, 1, 1), SONG[1], (2, 4, 1, 1), SONG[2]]))
        }),
        list("select-tool", PLAYLIST, "Select picks the clips in the box dragged", |d| {
            with_tool(d, PlTool::Select)?;
            drag(d, Left, "", (1.0, 1), (2.0, 2))?;
            Ok(same(chosen(d), SONG[..2].to_vec()))
        }),
        list("select-tool-shift", PLAYLIST, "with Select, Shift adds a clip to the selection and takes it off", |d| {
            with_tool(d, PlTool::Select)?;
            click(d, Left, "", 1.0, 1)?;
            click(d, Left, "Shift", 1.0, 2)?;
            let two = chosen(d);
            click(d, Left, "Shift", 1.0, 1)?;
            Ok(both(same(two, SONG[..2].to_vec()), same(chosen(d), vec![SONG[1]])))
        }),
        list("ctrl-box", PLAYLIST, "Ctrl and a drag select in any tool", |d| {
            drag(d, Left, "Ctrl", (9.0, 1), (5.0, 2))?;
            Ok(same(chosen(d), vec![SONG[2]]))
        }),
        list("ctrl-shift", SHORTCUTS, "Ctrl+Shift and a click add to the selection", |d| {
            click(d, Left, "Ctrl", 1.0, 1)?;
            click(d, Left, "Ctrl+Shift", 5.0, 1)?;
            Ok(same(chosen(d), vec![SONG[0], SONG[2]]))
        }),
        list("move-selection", PLAYLIST, "dragging a selected clip moves the selection", |d| {
            select(d, &[(1.0, 1), (1.0, 2)])?;
            drag(d, Left, "", (1.0, 1), (9.0, 2))?;
            Ok(same(spans(d), vec![SONG[2], (8, 12, 2, 1), (8, 12, 3, 2)]))
        }),
        list("play-tool", PLAYLIST, "Play selected starts the song at the click", |d| {
            with_tool(d, PlTool::Playback)?;
            let p = at(d, 4.0, 1)?;
            d.app.mouse_move(p.0, p.1);
            d.app.mouse_down();
            let on = d.app.state.session.transport.playing();
            d.app.mouse_up();
            Ok(both(same(on, true), same(d.app.state.session.song_pos / BEAT, 4)))
        }),
        list("ruler", PLAYLIST, "a click on the ruler puts the play position there", |d| {
            let y = d.find(|a| *a == Action::PlRuler)?.cy();
            let x = at(d, 8.0, 1)?.0;
            d.click_at(Left, "", (x + 1.0, y));
            Ok(same(d.app.state.session.song_pos / BEAT, 8))
        }),
        list("ruler-select", PLAYLIST, "Ctrl and a drag on the ruler select time", |d| {
            let y = d.find(|a| *a == Action::PlRuler)?.cy();
            let (a, b) = (at(d, 4.0, 1)?.0, at(d, 8.0, 1)?.0);
            d.drag(Left, "Ctrl", (a, y), (b, y));
            Ok(same(d.app.state.playlist.range, Some((4 * BEAT, 8 * BEAT))))
        }),
        list("home", SHORTCUTS, "Home moves the play position to the start", |d| {
            d.app.state.session.song_pos = 8 * BEAT;
            d.key("Home")?;
            Ok(same(d.app.state.session.song_pos, 0))
        }),
        list("track-mute", PLAYLIST, "a click on a track's switch mutes it", |d| {
            d.click(Left, "", led(1))?;
            Ok(same(tracks_on(d), vec![false, true, true, true]))
        }),
        list("track-solo", PLAYLIST, "a right click or Ctrl and a click on it solo the track, and again end the solo", |d| {
            d.click(Right, "", led(2))?;
            let solo = tracks_on(d);
            d.click(Left, "Ctrl", led(2))?;
            Ok(both(same(solo, vec![false, true, false, false]), same(tracks_on(d), vec![true; 4])))
        }),
        list("track-lock", PLAYLIST, "Shift and a click on it lock its state", |d| {
            d.click(Left, "Shift", led(1))?;
            let locked = d.project().arrangements[0].tracks.iter().find(|t| t.number == 1).is_some_and(|t| t.locked);
            Ok(both(same(locked, true), same(tracks_on(d)[0], true)))
        }),
        list("track-lock-solo", PLAYLIST, "a solo leaves a locked track as it is", |d| {
            d.click(Left, "Shift", led(1))?;
            d.click(Right, "", led(2))?;
            Ok(same(tracks_on(d), vec![true, true, false, false]))
        }),
        list("track-reorder", PLAYLIST, "Shift and the wheel over a track's name reorder the tracks", |d| {
            let r = d.find(|a| *a == Action::PlHeader(1))?;
            d.click_at(Left, "", (r.x + 30.0, r.bottom() - 6.0));
            d.wheel("Shift", (r.x + 30.0, r.bottom() - 6.0), 1.0);
            Ok(same(spans(d), vec![(0, 4, 1, 2), (0, 4, 2, 1), (4, 8, 2, 1)]))
        }),
        list("track-keys", SHORTCUTS, "Ctrl+Down selects the next track and Ctrl+Alt+Down adds one", |d| {
            d.app.state.playlist.track = 0;
            d.keys(&["Ctrl+Down", "Ctrl+Alt+Down"])?;
            Ok(same(os_app::playlist::tracks_selected(&d.app.state).into_iter().map(|t| t + 1).collect::<Vec<_>>(), vec![2, 3]))
        }),
        after("shift-right", PLAYLIST, "Shift+Right moves the selection by a snap unit", "Shift+Right", vec![SONG[0], SONG[1], (5, 9, 1, 1)]),
        after("shift-down", PLAYLIST, "Shift+Down moves the selection down a track", "Shift+Down", vec![SONG[0], SONG[1], (4, 8, 2, 1)]),
        after("delete", SHORTCUTS, "Del deletes the selection", "Del", SONG[..2].to_vec()),
        after("cut", SHORTCUTS, "Ctrl+X cuts the selection", "Ctrl+X", SONG[..2].to_vec()),
        after("duplicate", PLAYLIST, "Ctrl+B repeats the selection to its right", "Ctrl+B", vec![SONG[0], SONG[1], SONG[2], (8, 12, 1, 1)]),
        list("duplicate-all", PLAYLIST, "Ctrl+B without a selection repeats everything", |d| {
            d.key("Ctrl+B")?;
            Ok(same(spans(d)[3..].to_vec(), vec![(8, 12, 1, 1), (8, 12, 2, 2), (12, 16, 1, 1)]))
        }),
        list("unique", PLAYLIST, "Shift+Ctrl+V gives the selected clip a pattern of its own", |d| {
            select(d, &[(5.0, 1)])?;
            d.key("Shift+Ctrl+V")?;
            let clips = spans(d);
            let new = clips[2].3;
            let copied = d.project().patterns.iter().find(|p| p.number == new).map_or(0, |p| p.notes.len());
            Ok(Outcome { pass: clips[0].3 == 1 && new > 2 && copied == 5, measured: format!("patterns {} and {new}, with {copied} notes", clips[0].3) })
        }),
        list("nudge-wheel", SHORTCUTS, "Shift+Alt and the wheel over a clip move it a little", |d| {
            let p = at(d, 6.0, 1)?;
            d.wheel("Shift+Alt", p, 1.0);
            let moved = d.clips().iter().map(|c| c.position).max().unwrap_or(0) - BAR;
            Ok(Outcome { pass: moved > 0 && moved < BEAT / 2, measured: format!("{moved} ticks") })
        }),
        list("nudge-wheel-menu", PLAYLIST, "with \"Nudge clips with mouse wheel\" on, Shift alone does it", |d| {
            d.click(Left, "", |a| *a == Action::PlOptions)?;
            d.choose("Edit > Nudge clips with mouse wheel")?;
            let p = at(d, 6.0, 1)?;
            d.wheel("Shift", p, 1.0);
            let moved = d.clips().iter().map(|c| c.position).max().unwrap_or(0) - BAR;
            Ok(Outcome { pass: moved > 0 && moved < BEAT / 2, measured: format!("{moved} ticks") })
        }),
        list("select-all", SHORTCUTS, "Ctrl+A selects all and Ctrl+D none", |d| {
            d.key("Ctrl+A")?;
            let all = chosen(d).len();
            d.key("Ctrl+D")?;
            Ok(both(same(all, 3), same(chosen(d).len(), 0)))
        }),
        list("invert", PLAYLIST, "Shift+I inverts the selection", |d| {
            select(d, &[(1.0, 1)])?;
            d.key("Shift+I")?;
            Ok(same(chosen(d), SONG[1..].to_vec()))
        }),
        list("select-source", PLAYLIST, "Shift+C selects every clip of the current source", |d| {
            click(d, Left, "", 2.0, 1)?;
            d.key("Shift+C")?;
            Ok(same(chosen(d), vec![SONG[0], SONG[2]]))
        }),
        list("time-around", PLAYLIST, "Ctrl+Enter selects the time of the selected clips", |d| {
            select(d, &[(5.0, 1)])?;
            d.key("Ctrl+Enter")?;
            Ok(same(d.app.state.playlist.range, Some((BAR, 2 * BAR))))
        }),
        list("time-next", SHORTCUTS, "Ctrl+Right selects the same length of time after it", |d| {
            d.app.state.playlist.range = Some((0, BAR));
            d.key("Ctrl+Right")?;
            Ok(same(d.app.state.playlist.range, Some((BAR, 2 * BAR))))
        }),
        list("insert-space", PLAYLIST, "Ctrl+Ins adds the selected time and Ctrl+Del takes it out", |d| {
            d.app.state.playlist.range = Some((BAR, 2 * BAR));
            d.key("Ctrl+Ins")?;
            let wide = spans(d);
            d.app.state.playlist.range = Some((BAR, 2 * BAR));
            d.key("Ctrl+Del")?;
            Ok(both(same(wide, vec![SONG[0], SONG[1], (8, 12, 1, 1)]), same(spans(d), SONG.to_vec())))
        }),
        list("slice-insert-space", PLAYLIST, "Ctrl+Alt+Ins cuts the clips at the selection's start first", |d| {
            d.app.state.playlist.range = Some((2 * BEAT, 6 * BEAT));
            d.key("Ctrl+Alt+Ins")?;
            Ok(same(spans(d), vec![(0, 2, 1, 1), (0, 2, 2, 2), (6, 8, 1, 1), (6, 8, 2, 2), (8, 12, 1, 1)]))
        }),
        list("mute-keys", SHORTCUTS, "Alt+M mutes the selection and Alt+Shift+M unmutes it", |d| {
            select(d, &[(5.0, 1)])?;
            d.key("Alt+M")?;
            let on = muted(d);
            d.key("Alt+Shift+M")?;
            Ok(both(same(on, vec![(4, 8, 1, 0)]), same(muted(d), vec![])))
        }),
        list("group", PLAYLIST, "Shift+G groups clips, so that moving one moves them all, and Alt+G ungroups", |d| {
            select(d, &[(1.0, 1), (1.0, 2)])?;
            d.keys(&["Shift+G", "Ctrl+D"])?;
            drag(d, Left, "", (1.0, 1), (9.0, 1))?;
            let together = spans(d);
            select(d, &[(9.0, 1)])?;
            d.keys(&["Alt+G", "Ctrl+D"])?;
            // Not the second click of a double one.
            d.app.state.playlist.last_clip = None;
            drag(d, Left, "", (9.0, 1), (1.0, 1))?;
            Ok(both(same(together, vec![SONG[2], (8, 12, 1, 1), (8, 12, 2, 2)]), same(spans(d), vec![SONG[0], SONG[2], (8, 12, 2, 2)])))
        }),
        list("merge", PLAYLIST, "Ctrl+G merges the selected pattern clips into one", |d| {
            select(d, &[(1.0, 1), (5.0, 1)])?;
            d.key("Ctrl+G")?;
            let clips = spans(d);
            Ok(Outcome { pass: clips.len() == 2 && clips.iter().any(|c| (c.0, c.1, c.2) == (0, 8, 1)), measured: format!("{clips:?}") })
        }),
        list("quantize", PLAYLIST, "Shift+Q moves the clips' starts to the snap", |d| {
            d.app.state.session.project.get_mut().arrangements[0].clips[2].position += 7;
            select(d, &[(5.0, 1)])?;
            d.key("Shift+Q")?;
            Ok(same(d.clips().iter().map(|c| c.position % BEAT).max(), Some(0)))
        }),
        list("zoom-pages", SHORTCUTS, "PgUp zooms in and PgDn out", |d| {
            let start = view(d)?.0;
            d.key("PgUp")?;
            let near = view(d)?.0;
            d.keys(&["PgDn", "PgDn"])?;
            let far = view(d)?.0;
            Ok(Outcome { pass: near < start && far > start, measured: format!("{start}, {near}, {far} beats") })
        }),
        list("zoom-wheel", PLAYLIST, "Ctrl and the wheel zoom at the mouse", |d| {
            let p = at(d, 8.0, 1)?;
            d.wheel("Ctrl", p, 1.0);
            for _ in 0..200 {
                d.app.tick();
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            d.settle();
            let (x, wide) = (at(d, 8.0, 1)?.0, view(d)?.0);
            Ok(Outcome { pass: (x - p.0).abs() < 2.0 && wide > 0.0, measured: format!("the beat under the mouse moved {:.1} px, {wide} beats in view", x - p.0) })
        }),
        list("zoom-levels", SHORTCUTS, "Shift+1, 2 and 3 are three zoom levels", |d| {
            let mut wide = Vec::new();
            for key in ["Shift+1", "Shift+2", "Shift+3"] {
                d.key(key)?;
                wide.push(view(d)?.0);
            }
            Ok(Outcome { pass: wide[0] > wide[1] && wide[1] > wide[2], measured: format!("{wide:?} beats") })
        }),
        list("zoom-out", PLAYLIST, "Shift+4 switches between zoomed out and the zoom before", |d| {
            let before = view(d)?;
            d.key("Shift+4")?;
            let far = view(d)?;
            d.key("Shift+4")?;
            Ok(both(same(far.1 == 0.0 && far != before, true), same(view(d)?, before)))
        }),
        list("zoom-selection", PLAYLIST, "Shift+5 zooms to the time selection", |d| {
            d.app.state.playlist.range = Some((BAR, 3 * BAR));
            d.key("Shift+5")?;
            let v = view(d)?;
            Ok(Outcome { pass: (v.1 - 4.0).abs() < 0.05 && (v.0 - 8.0).abs() < 0.1, measured: format!("{} beats from beat {}", v.0, v.1) })
        }),
        list("zoom-menu", PLAYLIST, "a right click on the Zoom tool lists the quick zooms", |d| {
            d.click(Right, "", |a| *a == Action::PlTool(PlTool::Zoom))?;
            let menu = d.menu();
            Ok(Outcome { pass: menu.iter().any(|m| m == "Quick zoom 3"), measured: menu.join(", ") })
        }),
        list("zoom-ctrl-right", PLAYLIST, "Ctrl and a right drag zoom to the box", |d| {
            drag(d, Right, "Ctrl", (4.0, 1), (8.0, 2))?;
            let v = view(d)?;
            Ok(Outcome { pass: (v.1 - 4.0).abs() < 0.3 && (v.0 - 4.0).abs() < 0.3, measured: format!("{} beats from beat {}", v.0, v.1) })
        }),
        list("zoom-clip", SHORTCUTS, "Ctrl+Shift and a right click zoom to the clip", |d| {
            click(d, Right, "Ctrl+Shift", 6.0, 1)?;
            let v = view(d)?;
            Ok(Outcome { pass: (v.1 - 4.0).abs() < 0.1 && v.0 < 16.0, measured: format!("{} beats from beat {}", v.0, v.1) })
        }),
        list("center", SHORTCUTS, "Shift+0 centers the view on the play position", |d| {
            d.app.state.session.song_pos = 40 * BAR;
            d.key("Shift+0")?;
            let (wide, first) = view(d)?;
            Ok(Outcome { pass: (first + wide / 2.0 - 160.0).abs() < 0.5, measured: format!("beat {} in the middle", first + wide / 2.0) })
        }),
        list("marker", PLAYLIST, "Alt+T asks for a name and adds a marker at the play position", |d| {
            d.app.state.session.song_pos = BAR;
            d.key("Alt+T")?;
            d.enter("Drop")?;
            Ok(same(markers(d).iter().map(|m| (m.position / BAR, m.name.clone())).collect::<Vec<_>>(), vec![(1, "Drop".to_string())]))
        }),
        list("marker-loop", PLAYLIST, "Shift+T places a loop marker at the time selection", |d| {
            d.app.state.playlist.range = Some((BAR, 2 * BAR));
            d.key("Shift+T")?;
            Ok(same(markers(d).iter().map(|m| (m.position / BAR, m.kind)).collect::<Vec<_>>(), vec![(1, TimeMarker::LOOP)]))
        }),
        list("marker-drag", PLAYLIST, "dragging a marker moves it", |d| {
            d.app.state.playlist.range = Some((BAR, 2 * BAR));
            d.key("Shift+T")?;
            let y = d.find(|a| *a == Action::PlMarkers)?.cy();
            let (a, b) = (at(d, 4.0, 1)?.0, at(d, 8.0, 1)?.0);
            d.drag(Left, "", (a + 1.0, y), (b + 1.0, y));
            Ok(same(markers(d).iter().map(|m| m.position / BEAT).collect::<Vec<_>>(), vec![8]))
        }),
        list("focus", PLAYLIST, "M goes through the kinds of clips", |d| {
            let first = d.app.state.playlist.picker;
            d.key("M")?;
            let second = d.app.state.playlist.picker;
            d.keys(&["M", "M"])?;
            Ok(both(same((first, second != first), (PickKind::Pattern, true)), same(d.app.state.playlist.picker, first)))
        }),
        list("picker", PLAYLIST, "Alt+P shows and hides the picker panel", |d| {
            let shown = |d: &Desk| d.find(|a| matches!(a, Action::PlPick(_))).is_ok();
            let before = shown(d);
            d.key("Alt+P")?;
            Ok(same((before, shown(d)), (true, false)))
        }),
        list("picker-source", PLAYLIST, "a click in the picker panel picks what is added next", |d| {
            d.click(Left, "", |a| *a == Action::PlPick(ClipSource::Pattern(2)))?;
            click(d, Left, "", 8.2, 3)?;
            Ok(same(spans(d).last().copied(), Some((8, 12, 3, 2))))
        }),
        list("open-pattern", PLAYLIST, "a double click on a pattern clip opens its piano roll", |d| {
            if d.shown(Win::PianoRoll) {
                d.key("F7")?;
                d.focus(Win::Playlist);
            }
            click(d, Left, "", 2.0, 2)?;
            click(d, Left, "", 2.0, 2)?;
            Ok(both(same(d.shown(Win::PianoRoll), true), same(d.app.state.pattern(), 2)))
        }),
        list("performance", SHORTCUTS, "Ctrl+P switches performance mode", |d| {
            let on = |d: &Desk| os_app::perform_ui::on(&d.app.state);
            let before = on(d);
            d.key("Ctrl+P")?;
            Ok(same((before, on(d)), (false, true)))
        }),
        list("undo", SHORTCUTS, "Ctrl+Z takes back the last change", |d| {
            select(d, &[(5.0, 1)])?;
            d.keys(&["Del", "Ctrl+Z"])?;
            Ok(same(spans(d), SONG.to_vec()))
        }),
        list("snap-off", SHORTCUTS, "Backspace switches the global snap off", |d| {
            d.app.state.playlist.snap = os_app::snap::EditorSnap::Main;
            d.key("Backspace")?;
            let p = at(d, 6.0, 1)?;
            d.drag(Left, "", p, (p.0 + 15.0, p.1));
            let moved = d.clips().iter().map(|c| c.position).max().unwrap_or(0) - BAR;
            Ok(Outcome { pass: moved > 0 && !moved.is_multiple_of(BEAT / 4), measured: format!("{moved} ticks") })
        }),
    ]
}
