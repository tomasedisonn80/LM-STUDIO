// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The main menus and the Export form behind FILE.

use os_app::app::{Action, Win};
use os_app::dialog::DHit;
use os_app::export_form::ExportForm;
use os_app::project_forms::FHit;
use os_app::views::menus::{self, EDIT_MENU, FILE_EXPORT, FILE_EXPORT_MP3, MENUS, OPTIONS_MENU, PATTERNS, TOOLS_MENU, VIEW};
use os_model::TimeMarker;

use super::{both, same, used};
use crate::checks::{Check, Outcome};
use crate::desk::Desk;
use crate::lab::BEAT;

const AREA: &str = "Project, files and export";
const RENDER: &str = "fformats_save_export.htm";

type Done = Result<Outcome, String>;

fn main(id: &str, page: &str, expected: &str, act: impl Fn(&mut Desk) -> Done + 'static) -> Check {
    used(&format!("menus.{id}"), AREA, page, expected, act)
}

/// Picks an entry of a main menu by its label.
fn pick(d: &mut Desk, menu: usize, label: &str) -> Result<(), String> {
    let mut items = MENUS[menu].cols.iter().flat_map(|(_, items)| items.iter()).enumerate();
    let i = items.find(|(_, i)| i.label == label).ok_or_else(|| format!("no {label} in {}", MENUS[menu].title))?.0;
    d.app.act(Action::MenuItem(menu, i));
    d.settle();
    Ok(())
}

/// The labels of a submenu.
fn submenu(d: &Desk, menu: usize, label: &str) -> Result<Vec<String>, String> {
    let items = menus::submenu(menu, label).ok_or("no submenu")?(&d.app.state);
    Ok(items.iter().map(|i| i.label.to_string()).collect())
}

/// A check with the Export form open.
fn export(id: &str, expected: &str, act: impl Fn(&mut Desk) -> Done + 'static) -> Check {
    used(&format!("export.{id}"), AREA, RENDER, expected, move |d| {
        d.app.act(Action::MenuItem(0, FILE_EXPORT));
        d.settle();
        form(d)?;
        act(d)
    })
}

fn form(d: &mut Desk) -> Result<&ExportForm, String> {
    d.app.export_form().ok_or_else(|| "the Export form is not open".into())
}

fn press(d: &mut Desk, hit: FHit) {
    d.app.act(Action::Dlg(DHit::Form(hit)));
    d.settle();
}

pub fn checks() -> Vec<Check> {
    vec![
        main("cut-paste", "menu_edit.htm", "Edit > Cut and Paste move the selected channel's steps through the clipboard", |d| {
            let mine = |d: &Desk| d.notes().iter().filter(|n| n.channel == 0).count();
            d.focus(Win::ChannelRack);
            d.app.state.selected_channel = 0;
            d.app.state.rack.select_only(0);
            pick(d, EDIT_MENU, "Cut")?;
            let cut = mine(d);
            pick(d, EDIT_MENU, "Paste")?;
            Ok(same((cut, mine(d)), (0, 4)))
        }),
        main("undo", "menu_edit.htm", "Edit > Undo takes the last change back", |d| {
            d.focus(Win::ChannelRack);
            d.app.state.rack.select_only(0);
            pick(d, EDIT_MENU, "Cut")?;
            pick(d, EDIT_MENU, "Undo")?;
            Ok(same(d.notes().iter().filter(|n| n.channel == 0).count(), 4))
        }),
        main("export-tracks", "menu_file.htm", "Export all playlist tracks has a file for each track from the song's start, the track's start or over the selection", |d| {
            Ok(same(submenu(d, 0, "Export all arranger tracks")?.len(), 3))
        }),
        main("patterns", "menu_patterns.htm", "Patterns lists the patterns; Clone copies the current one", |d| {
            let before = d.project().patterns.len();
            pick(d, PATTERNS, "Clone")?;
            let p = d.project();
            let count = |n: u16| p.pattern(n).map_or(0, |p| p.notes.len());
            let cloned = d.app.state.pattern();
            Ok(both(same(p.patterns.len() > before || cloned != 1, true), same(count(cloned), count(1))))
        }),
        main("view", "menu_view.htm", "View shows and hides the windows", |d| {
            let before = d.shown(Win::Mixer);
            pick(d, VIEW, "Mixer")?;
            let after = d.shown(Win::Mixer);
            Ok(same(before != after || after, true))
        }),
        main("options", "menu_options.htm", "Options > Metronome switches the metronome", |d| {
            let on = || os_app::metronome::on();
            let before = on();
            pick(d, OPTIONS_MENU, menus::METRONOME_LABEL)?;
            Ok(same(on(), !before))
        }),
        main("riff", "menu_tools.htm", "Tools > Riff machine opens on a new channel", |d| {
            let before = d.project().channels.len();
            pick(d, TOOLS_MENU, "Riff machine...")?;
            Ok(same(d.project().channels.len(), before + 1))
        }),
        main("external-tools", "envsettings_files.htm", "external tools are listed in Tools, each with Launch with path, Launch with file and Launch at startup", |d| {
            let tool = std::env::temp_dir().join("Wave Editor");
            os_app::external_tools::chosen(&mut d.app, tool);
            let items = menus::submenu(TOOLS_MENU, os_app::external_tools::LABEL).ok_or("no submenu")?(&d.app.state);
            let entry = items.iter().find(|i| i.label == "Wave Editor").ok_or("the tool is not listed")?;
            let there = ["Launch with path", "Launch with file", "Launch at startup"].iter().all(|l| entry.children.iter().any(|c| c.label == *l));
            let remove = entry.children.iter().find(|c| c.label == "Remove").ok_or("no Remove")?.cmd.clone();
            os_app::playlist::run(&mut d.app, remove);
            Ok(same((there, submenu(d, TOOLS_MENU, os_app::external_tools::LABEL)?.len()), (true, 1)))
        }),
        export("key", "Ctrl+R opens the export with the last formats, Export MP3 with MP3", |d| {
            d.key("Esc")?;
            d.key("Ctrl+R")?;
            let open = form(d).is_ok();
            d.key("Esc")?;
            d.app.act(Action::MenuItem(0, FILE_EXPORT_MP3));
            d.settle();
            Ok(both(same(open, true), same(form(d)?.o.formats, [false, false, true, false, false])))
        }),
        export("tail", "Tail cuts the remainder, leaves it or wraps it round", |d| {
            use os_session::export::Tail;
            let mut tails = Vec::new();
            for i in 0..3 {
                press(d, FHit::Seg(2, i));
                tails.push(form(d)?.o.tail);
            }
            Ok(same(tails == [Tail::Cut, Tail::Ring, Tail::Wrap], true))
        }),
        export("pattern", "Pattern exports the current pattern, Song the playlist", |d| {
            press(d, FHit::Seg(0, 1));
            let pattern = form(d)?.song;
            press(d, FHit::Seg(0, 0));
            Ok(same((pattern, form(d)?.song), (false, true)))
        }),
        export("formats", "more than one format can be made at once", |d| {
            let on = |d: &mut Desk| form(d).map(|f| f.o.formats.iter().filter(|&&f| f).count());
            for i in 0..5 {
                if !form(d)?.o.formats[i] {
                    press(d, FHit::Tile(i as u8));
                }
            }
            Ok(same(on(d)?, 5))
        }),
        export("voices", "the polyphony limits can be left out of the render", |d| {
            let before = form(d)?.o.all_voices;
            press(d, FHit::Check(12));
            let after = form(d)?.o.all_voices;
            press(d, FHit::Check(12));
            Ok(same((before, after), (false, true)))
        }),
        export("last-marker", "a song runs on to its last time marker", |d| {
            d.key("Esc")?;
            let length = |d: &mut Desk| {
                d.app.act(Action::MenuItem(0, FILE_EXPORT));
                form(d).map(|f| (f.song_secs / f.secs_per_tick / f64::from(BEAT)).round() as u32)
            };
            let before = length(d)?;
            d.key("Esc")?;
            d.app.state.session.project.get_mut().arrangements[0].markers.push(TimeMarker::new(40 * BEAT, "End"));
            Ok(same((before, length(d)?), (8, 40)))
        }),
    ]
}
