// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The browser: folders, tabs, search, what a file's menu does with it, and the keys.

use std::path::PathBuf;

use os_app::app::{Action, Win};
use os_app::views::browser::{self as view, Item, Place, Row};
use os_model::ChannelKind;

use super::{SHORTCUTS, both, same, used};
use crate::checks::{Check, Outcome};
use crate::desk::{Button::{Left, Right}, Desk};
use crate::lab::BEAT;

const BROWSER: &str = "browser.htm";
const AREA: &str = "Browser, content and cloud";
const BAR: u32 = 4 * BEAT;

type Done = Result<Outcome, String>;

/// A check with the folder `Kit` in the browser, opened: `Hats` with `closed` and `open`, `Kicks` with `deep` and
/// `Old` with `dusty`, and the sample `snare`.
fn browser(id: &str, page: &str, expected: &str, act: impl Fn(&mut Desk) -> Done + 'static) -> Check {
    used(&format!("browser.{id}"), AREA, page, expected, move |d| {
        let kit = kit(d)?;
        d.app.add_browser_folder(kit);
        d.settle();
        act(d)
    })
}

fn kit(d: &Desk) -> Result<PathBuf, String> {
    let sample = d.project().channels.iter().find_map(|c| c.sample_path.clone()).ok_or("the project has no sample")?;
    let kit = PathBuf::from(&sample).with_file_name("Kit");
    let _ = std::fs::remove_dir_all(&kit);
    for file in ["Hats/closed.wav", "Hats/open.wav", "Kicks/deep.wav", "Kicks/Old/dusty.wav", "snare.wav"] {
        let file = kit.join(file);
        std::fs::create_dir_all(file.parent().expect("in the folder")).map_err(|e| e.to_string())?;
        std::fs::copy(&sample, &file).map_err(|e| e.to_string())?;
    }
    Ok(kit)
}

/// The rows from the folder on, two spaces in for each folder they are in.
fn listed(d: &Desk) -> Vec<String> {
    let rows = view::rows(&d.app.state);
    let from = rows.iter().position(|r| r.label == "Kit").unwrap_or(rows.len());
    let depth = rows.get(from).map_or(0, |r| r.depth);
    let inside = rows.iter().skip(from + 1).take_while(|r| r.depth > depth);
    inside.map(|r| "  ".repeat(usize::from(r.depth - depth - 1)) + &r.label).collect()
}

fn row(d: &Desk, label: &str) -> Result<(usize, Row), String> {
    view::rows(&d.app.state).into_iter().enumerate().find(|(_, r)| r.label == label).ok_or_else(|| format!("no {label} in the browser"))
}

/// Drags the browser by its title.
fn title_to(d: &mut Desk, to: (f32, f32)) -> Result<(), String> {
    let r = d.find(|a| *a == Action::BrowserTitle)?;
    d.drag(Left, "", (r.cx(), r.cy()), to);
    Ok(())
}

fn click(d: &mut Desk, button: crate::desk::Button, held: &str, label: &str) -> Result<(), String> {
    let (i, _) = row(d, label)?;
    d.click(button, held, move |a| *a == Action::BrowserRow(i))
}

fn row_menu(d: &mut Desk, label: &str, entry: &str) -> Result<(), String> {
    click(d, Right, "", label)?;
    d.choose(entry)
}

fn tab_menu(d: &mut Desk, tab: usize, entry: &str) -> Result<(), String> {
    d.click(Right, "", move |a| *a == Action::BrowserTab(tab))?;
    d.choose(entry)
}

fn option(d: &mut Desk, entry: &str) -> Result<(), String> {
    d.click(Left, "", |a| *a == Action::BrowserMenu)?;
    d.choose(entry)
}

fn chosen(d: &Desk) -> String {
    let s = &d.app.state;
    view::rows(s).into_iter().find(|r| Some(&r.key) == s.browser_sel.as_ref()).map(|r| r.label).unwrap_or_default()
}

/// The file a channel plays, without its folder and ending.
fn sample_of(d: &Desk, channel: usize) -> String {
    let path = d.project().channels.get(channel).and_then(|c| c.sample_path.clone()).unwrap_or_default();
    PathBuf::from(path).file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Puts the mouse on the browser, whose keys answer there.
fn over(d: &mut Desk) -> Result<(), String> {
    let r = d.find(|a| *a == Action::BrowserList)?;
    d.app.mouse_move(r.cx(), r.bottom() - 4.0);
    Ok(())
}

fn search(d: &mut Desk, text: &str) -> Result<(), String> {
    d.key("Ctrl+F")?;
    for c in text.chars() {
        d.key(&c.to_string())?;
    }
    Ok(())
}

fn own_tabs(d: &Desk) -> Vec<String> {
    os_app::browser_tabs::shown(&d.app.state).into_iter().filter_map(|t| os_app::browser_tabs::get(&d.app.state, t).map(|t| t.name.clone())).collect()
}

const OWN: usize = os_app::browser_tabs::FIRST;

fn row_height(d: &Desk) -> Result<f32, String> {
    let (i, _) = row(d, "Kit")?;
    Ok(d.find(|a| *a == Action::BrowserRow(i))?.h)
}

pub fn checks() -> Vec<Check> {
    vec![
        browser("folder", BROWSER, "a click on a folder opens it, another one closes it", |d| {
            click(d, Left, "", "Hats")?;
            let open = same(listed(d), ["Hats", "  closed", "  open", "Kicks", "snare"].map(String::from).to_vec());
            d.settle();
            d.app.state.browser_pick = Default::default();
            click(d, Left, "", "Hats")?;
            Ok(both(open, same(listed(d), ["Hats", "Kicks", "snare"].map(String::from).to_vec())))
        }),
        browser("expand-all", BROWSER, "Expand all opens all folders in a folder, Collapse all closes them", |d| {
            row_menu(d, "Kit", "Expand all")?;
            let open = same(listed(d).len(), 8);
            row_menu(d, "Kit", "Collapse all")?;
            Ok(both(open, same(listed(d).len(), 0)))
        }),
        browser("collapse-key", SHORTCUTS, "Ctrl+Up closes all folders", |d| {
            click(d, Left, "", "Hats")?;
            over(d)?;
            d.key("Ctrl+Up")?;
            Ok(same(listed(d).len(), 0))
        }),
        browser("reread-key", BROWSER, "Ctrl+R shows files made since", |d| {
            let kit = row(d, "Kit")?.1.path.ok_or("the folder has a path")?;
            std::fs::copy(kit.join("snare.wav"), kit.join("tom.wav")).map_err(|e| e.to_string())?;
            over(d)?;
            d.key("Ctrl+R")?;
            Ok(same(listed(d).last().cloned(), Some("tom".into())))
        }),
        browser("one-folder", BROWSER, "Show only one folder content closes the other folders", |d| {
            tab_menu(d, 0, "Show only one folder content")?;
            click(d, Left, "", "Hats")?;
            click(d, Left, "", "Kicks")?;
            Ok(same(listed(d), ["Hats", "Kicks", "  Old", "  deep", "snare"].map(String::from).to_vec()))
        }),
        browser("extensions", BROWSER, "Show file extensions shows them", |d| {
            tab_menu(d, 0, "Show file extensions")?;
            Ok(same(listed(d).last().cloned(), Some("snare.wav".into())))
        }),
        browser("zoom-menu", BROWSER, "Zoom has five sizes from Compact to Massive", |d| {
            let mut heights = Vec::new();
            for size in ["Compact", "Normal", "Large", "Huge", "Massive"] {
                tab_menu(d, 0, &format!("Zoom > {size}"))?;
                heights.push(row_height(d)?);
            }
            Ok(Outcome { pass: heights.windows(2).all(|h| h[0] < h[1]), measured: format!("{heights:?}") })
        }),
        browser("zoom-wheel", BROWSER, "Shift+mouse wheel zooms", |d| {
            let before = row_height(d)?;
            let r = d.find(|a| *a == Action::BrowserList)?;
            d.wheel("Shift", (r.cx(), r.cy()), 1.0);
            let after = row_height(d)?;
            Ok(Outcome { pass: after > before, measured: format!("{before} to {after} pixels") })
        }),
        // Where it is.
        browser("dock-right", BROWSER, "dragging the word Browser to the right side docks it there", |d| {
            title_to(d, (d.app.state.screen.0 - 2.0, 300.0))?;
            let s = &d.app.state;
            let work = s.work_rect();
            Ok(same((view::rect(s).right() == s.screen.0, work.x, work.right() == view::rect(s).x), (true, 0.0, true)))
        }),
        browser("undock", BROWSER, "dropped elsewhere it floats, and the windows take its place", |d| {
            title_to(d, (700.0, 400.0))?;
            let s = &d.app.state;
            Ok(both(same(matches!(s.browser_place, Place::Float(..)), true), same(s.work_rect().w, s.screen.0)))
        }),
        browser("undock-use", BROWSER, "undocked it lists and opens folders as before", |d| {
            title_to(d, (700.0, 400.0))?;
            let before = listed(d);
            click(d, Left, "", "Hats")?;
            Ok(same(listed(d) != before && chosen(d) == "Hats", true))
        }),
        browser("dock-left", BROWSER, "dragged back to the left side it docks again", |d| {
            title_to(d, (700.0, 400.0))?;
            title_to(d, (2.0, 400.0))?;
            Ok(same(d.app.state.browser_place, Place::Left))
        }),
        browser("hide-dragging", BROWSER, "Hide while dragging: undocked, it goes when a file was dropped", |d| {
            title_to(d, (700.0, 400.0))?;
            let (i, _) = row(d, "snare")?;
            let from = d.find(|a| *a == Action::BrowserRow(i))?;
            d.drag(Left, "", (from.cx(), from.cy()), (1500.0, 300.0));
            Ok(same(d.app.state.show_browser, false))
        }),
        // Going back and forward, and searching.
        browser("history-keys", SHORTCUTS, "Backspace and Shift+Backspace go back and forward through what was chosen", |d| {
            click(d, Left, "", "Hats")?;
            click(d, Left, "", "Kicks")?;
            click(d, Left, "", "snare")?;
            over(d)?;
            d.keys(&["Backspace", "Backspace"])?;
            let back = same(chosen(d), "Hats".into());
            d.key("Shift+Backspace")?;
            Ok(both(back, same(chosen(d), "Kicks".into())))
        }),
        browser("search", SHORTCUTS, "Ctrl+F searches, also in closed folders", |d| {
            click(d, Left, "", "Hats")?;
            search(d, "clos")?;
            Ok(Outcome { pass: row(d, "closed").is_ok() && row(d, "snare").is_err(), measured: format!("{:?}", view::rows(&d.app.state).iter().map(|r| r.label.clone()).collect::<Vec<_>>()) })
        }),
        browser("search-next", SHORTCUTS, "F3 goes to the next match", |d| {
            row_menu(d, "Kit", "Expand all")?;
            search(d, "s")?;
            let mut seen = Vec::new();
            for _ in 0..2 {
                d.key("F3")?;
                seen.push(chosen(d));
            }
            Ok(Outcome { pass: seen[0] != seen[1] && seen.iter().all(|l| l.to_lowercase().contains('s')), measured: seen.join(", ") })
        }),
        browser("search-tab", BROWSER, "Save search result as tab keeps the search in a tab", |d| {
            row_menu(d, "Kit", "Expand all")?;
            search(d, "dust")?;
            tab_menu(d, 0, "Save search result as tab")?;
            d.click(Left, "", |a| *a == Action::BrowserTab(0))?;
            let cleared = same(d.app.state.browser_search.clone(), String::new());
            d.click(Left, "", |a| *a == Action::BrowserTab(OWN))?;
            Ok(both(cleared, Outcome { pass: row(d, "dusty").is_ok() && row(d, "snare").is_err(), measured: format!("{:?}", own_tabs(d)) }))
        }),
        // Tabs.
        browser("folder-tab", BROWSER, "Open in new tab gives the folder a tab of its own", |d| {
            row_menu(d, "Kicks", "Open in new tab")?;
            let rows: Vec<String> = view::rows(&d.app.state).into_iter().map(|r| r.label).collect();
            Ok(both(same(own_tabs(d), vec!["Kicks".into()]), same(rows, ["Kicks", "Old", "deep"].map(String::from).to_vec())))
        }),
        browser("add-to-tab", BROWSER, "Add folder to tab puts the folder into a tab of the user", |d| {
            row_menu(d, "Kicks", "Open in new tab")?;
            d.click(Left, "", |a| *a == Action::BrowserTab(0))?;
            row_menu(d, "Hats", "Add folder to tab > Kicks")?;
            d.click(Left, "", |a| *a == Action::BrowserTab(OWN))?;
            let roots: Vec<String> = view::rows(&d.app.state).into_iter().filter(|r| r.depth == 0).map(|r| r.label).collect();
            Ok(same(roots, vec!["Kicks".into(), "Hats".into()]))
        }),
        browser("tab-rename", BROWSER, "a tab can be renamed", |d| {
            row_menu(d, "Kicks", "Open in new tab")?;
            tab_menu(d, OWN, "Rename...")?;
            d.enter("Low")?;
            Ok(same(own_tabs(d), vec!["Low".into()]))
        }),
        browser("tab-move", BROWSER, "Move right / left moves a tab", |d| {
            row_menu(d, "Kicks", "Open in new tab")?;
            d.click(Left, "", |a| *a == Action::BrowserTab(0))?;
            row_menu(d, "Hats", "Open in new tab")?;
            tab_menu(d, OWN, "Move right")?;
            Ok(same(own_tabs(d), vec!["Hats".into(), "Kicks".into()]))
        }),
        browser("tab-hide", BROWSER, "Hide hides a tab, Show hidden brings it back", |d| {
            row_menu(d, "Kicks", "Open in new tab")?;
            tab_menu(d, OWN, "Hide")?;
            let hidden = same(own_tabs(d).len(), 0);
            tab_menu(d, 0, "Show hidden > Kicks")?;
            Ok(both(hidden, same(own_tabs(d), vec!["Kicks".into()])))
        }),
        browser("tab-delete", BROWSER, "Delete removes the tab, not the folder", |d| {
            row_menu(d, "Kicks", "Open in new tab")?;
            tab_menu(d, OWN, "Delete")?;
            Ok(both(same(own_tabs(d).len(), 0), same(listed(d).len(), 3)))
        }),
        browser("tab-clone", BROWSER, "Clone makes a copy of the tab", |d| {
            row_menu(d, "Kicks", "Open in new tab")?;
            tab_menu(d, OWN, "Clone this tab")?;
            Ok(same(own_tabs(d), vec!["Kicks".into(), "Kicks".into()]))
        }),
        // What is done with a file.
        browser("preview", BROWSER, "a click on a sample plays it", |d| {
            click(d, Left, "", "snare")?;
            Ok(same(d.app.state.browser_play.is_some(), true))
        }),
        browser("enter", SHORTCUTS, "Enter puts the sample into the selected channel", |d| {
            d.app.state.selected_channel = 1;
            click(d, Left, "", "snare")?;
            over(d)?;
            d.key("Enter")?;
            Ok(same((sample_of(d, 1), d.project().channels.len()), ("snare".into(), 4)))
        }),
        browser("ctrl-alt-click", SHORTCUTS, "Ctrl+Alt+click puts the sample into the selected channel", |d| {
            d.app.state.selected_channel = 1;
            click(d, Left, "Ctrl+Alt", "snare")?;
            Ok(same(sample_of(d, 1), "snare".into()))
        }),
        browser("step", SHORTCUTS, "Shift+Down and Shift+Up step through the files into the selected channel", |d| {
            d.app.state.selected_channel = 1;
            click(d, Left, "", "Hats")?;
            click(d, Left, "", "closed")?;
            over(d)?;
            d.key("Shift+Down")?;
            let next = same(sample_of(d, 1), "open".into());
            d.key("Shift+Up")?;
            Ok(both(next, same(sample_of(d, 1), "closed".into())))
        }),
        browser("new-channel", BROWSER, "a sample can open in a new sampler channel", |d| {
            row_menu(d, "snare", "Add to instrument rack")?;
            Ok(same((d.project().channels.len(), sample_of(d, 4)), (5, "snare".into())))
        }),
        browser("audio-clip", BROWSER, "Send to playlist as an audio clip puts it at the start of a bar", |d| {
            d.app.state.session.song_pos = BEAT;
            row_menu(d, "snare", "Send to arranger as audio clip")?;
            let clip = d.clips().into_iter().find(|c| c.position == BAR && c.track > 0);
            Ok(both(same(clip.is_some(), true), same(sample_of(d, 4), "snare".into())))
        }),
        browser("audio-track", BROWSER, "Send to playlist as an audio track puts it on a new audio track", |d| {
            row_menu(d, "snare", "Send to arranger as audio track")?;
            let track = d.clips().into_iter().find(|c| c.track > 1).map(|c| c.track).ok_or("no new clip")?;
            Ok(same(os_app::track_links::audio_mixer(&d.app.state.session, track).is_some(), true))
        }),
        browser("instrument-track", BROWSER, "Send to playlist as an instrument track links a new sampler to a track", |d| {
            row_menu(d, "snare", "Send to arranger as instrument track")?;
            let channel = d.project().channels.get(4).map(|c| (c.index, c.kind == ChannelKind::Sampler)).ok_or("no new channel")?;
            Ok(both(same(channel.1, true), same(os_app::track_links::instrument_track_of(&d.app.state.session, channel.0).is_some(), true)))
        }),
        browser("edit", BROWSER, "Edit in audio editor opens the file there", |d| {
            row_menu(d, "snare", "Edit in audio editor")?;
            let slots: Vec<String> = d.project().mixer[0].slots.iter().flatten().map(|p| p.name.clone()).collect();
            Ok(Outcome { pass: slots.iter().any(|s| s.contains("Tesla")), measured: format!("{slots:?}") })
        }),
        browser("slicer", BROWSER, "a sample can open in a new slicer channel", |d| {
            row_menu(d, "snare", "Open in new Lemon Slicer channel")?;
            Ok(same(d.project().channels.len(), 5))
        }),
        browser("show-parent", BROWSER, "Show parent folder shows a found file among its neighbors", |d| {
            row_menu(d, "Kit", "Expand all")?;
            search(d, "dust")?;
            row_menu(d, "dusty", "Show parent folder in the browser")?;
            Ok(both(same(chosen(d), "dusty".into()), same(d.app.state.browser_search.clone(), String::new())))
        }),
        browser("delete", BROWSER, "Delete file asks first and then deletes the file", |d| {
            row_menu(d, "snare", "Delete file...")?;
            let asked = same((d.app.state.dialogs.len(), listed(d).len()), (1, 3));
            d.app.dialog_click(os_app::dialog::DHit::Button(0));
            d.settle();
            Ok(both(asked, same(listed(d), vec!["Hats".into(), "Kicks".into()])))
        }),
        browser("favorite", BROWSER, "Favorite shows the file in the favorites tab", |d| {
            row_menu(d, "snare", "Favorite")?;
            d.click(Left, "", |a| *a == Action::BrowserTab(view::FAV_TAB))?;
            Ok(same(row(d, "snare").is_ok(), true))
        }),
        browser("drag-playlist", BROWSER, "a sample dragged to the playlist becomes an audio clip", |d| {
            d.focus(Win::Playlist);
            let (i, _) = row(d, "snare")?;
            let from = d.find(|a| *a == Action::BrowserRow(i))?;
            let to = d.find(|a| *a == Action::PlaylistArea)?;
            let before = d.clips().len();
            d.drag(Left, "", (from.cx(), from.cy()), (to.cx(), to.cy()));
            Ok(both(same(d.clips().len(), before + 1), same(sample_of(d, 4), "snare".into())))
        }),
        browser("project-tab", BROWSER, "the current project tab lists the project's patterns, effects and samples", |d| {
            d.click(Left, "", |a| *a == Action::BrowserTab(view::PROJECT_TAB))?;
            let rows = view::rows(&d.app.state);
            let patterns = rows.iter().filter(|r| matches!(r.item, Item::Pattern(_))).count();
            let sections = ["History", "Patterns", "Effects", "Generators", "Samples"].iter().all(|l| rows.iter().any(|r| r.label == *l));
            Ok(both(same(sections, true), same(patterns >= 2, true)))
        }),
        browser("plugin-tab", BROWSER, "the plugin tab lists instruments and effects", |d| {
            d.click(Left, "", |a| *a == Action::BrowserTab(view::PLUGIN_TAB))?;
            let labels: Vec<String> = view::rows(&d.app.state).into_iter().map(|r| r.label).collect();
            Ok(Outcome { pass: labels.iter().any(|l| l == "Effects") && labels.iter().any(|l| l == "Generators" || l == "Instruments"), measured: labels.join(", ") })
        }),
        browser("toggle", SHORTCUTS, "Alt+F8 hides and shows the browser", |d| {
            d.key("Alt+F8")?;
            let hidden = same(d.app.state.show_browser, false);
            d.key("Alt+F8")?;
            Ok(both(hidden, same(d.app.state.show_browser, true)))
        }),
        browser("divider", BROWSER, "a right click on the divider goes back to the width before the last drag", |d| {
            let r = d.find(|a| *a == Action::BrowserSplitter)?;
            let before = d.app.state.browser_w;
            d.drag(Left, "", (r.cx(), r.cy()), (r.cx() + 100.0, r.cy()));
            let wide = d.app.state.browser_w;
            d.click(Right, "", |a| *a == Action::BrowserSplitter)?;
            let back = d.app.state.browser_w;
            d.click(Right, "", |a| *a == Action::BrowserSplitter)?;
            Ok(Outcome { pass: wide > before && back == before && d.app.state.browser_w == wide, measured: format!("{before}, {wide}, {back}, {}", d.app.state.browser_w) })
        }),
        browser("options", BROWSER, "the options menu can put the search box on top", |d| {
            let list = |d: &Desk| d.find(|a| *a == Action::BrowserList).map(|r| r.y);
            let before = list(d)?;
            option(d, "Search box on top")?;
            let after = list(d)?;
            Ok(Outcome { pass: after > before, measured: format!("the list begins at {before}, then {after}") })
        }),
    ]
}
