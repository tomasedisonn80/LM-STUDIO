// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The browser's own tabs next to the built-in ones, each a few folders or a kept search, the tabs' menu, and the
//! commands of FL Studio's browser menus for folders and files ("Browser" in its manual).

use std::path::{Path, PathBuf};

use crate::app::{App, State};
use crate::browser::{BCmd, RowCmd};
use crate::playlist::{Cmd, EditTarget, Mark, PItem, Popup};
use crate::views::browser::{self as view, Item, Row};

/// The first of the user's tabs, as `State::browser_tab` counts them.
pub const FIRST: usize = view::TIPS.len();
/// Expand all opens no more folders than this at a time.
const MOST_OPEN: usize = 2000;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Tab {
    pub name: String,
    pub hidden: bool,
    pub folders: Vec<PathBuf>,
    /// Save search result as tab: the text, searched in the built-in tab `base`.
    pub search: String,
    pub base: usize,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TabCmd {
    Rename(usize),
    Hide(usize),
    Show(usize),
    Delete(usize),
    Clone(usize),
    /// Move the tab left (-1) or right (1) among the user's.
    Move(usize, i8),
    SaveSearch,
    Zoom(u8),
}

pub fn get(s: &State, tab: usize) -> Option<&Tab> {
    s.browser_tabs.get(tab.checked_sub(FIRST)?)
}

/// The tabs shown after the built-in ones, by number.
pub fn shown(s: &State) -> Vec<usize> {
    (FIRST..FIRST + s.browser_tabs.len()).filter(|&t| get(s, t).is_some_and(|t| !t.hidden)).collect()
}

/// Tree key of folder `path` in the user's tab `tab`.
pub fn key(tab: usize, path: &Path) -> String {
    format!("{tab}:@{}", path.display())
}

/// Shows tab `tab`: a kept search is searched again, and goes when another tab comes.
pub fn go(s: &mut State, tab: usize) {
    let search = |s: &State, t: usize| get(s, t).map(|t| t.search.clone()).filter(|q| !q.is_empty());
    if let Some(q) = search(s, tab) {
        s.browser_search = q;
    } else if search(s, s.browser_tab).is_some_and(|q| q == s.browser_search) {
        s.browser_search.clear();
    }
    s.browser_tab = tab;
    s.browser_scroll = 0.0;
}

fn file() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    os_paths::user_file("browser_tabs.txt")
}

/// One tab a line: name, `hidden` or nothing, the search, its tab, then the folders, with tabs between.
fn text(tabs: &[Tab]) -> String {
    let line = |t: &Tab| {
        let mut parts = vec![t.name.clone(), if t.hidden { "hidden" } else { "" }.into(), t.search.clone(), t.base.to_string()];
        parts.extend(t.folders.iter().map(|f| f.to_string_lossy().into_owned()));
        parts.join("\t") + "\n"
    };
    tabs.iter().map(line).collect()
}

fn parse(text: &str) -> Vec<Tab> {
    text.lines()
        .filter_map(|l| {
            let mut parts = l.split('\t');
            let name = parts.next().filter(|n| !n.is_empty())?.to_string();
            let hidden = parts.next()? == "hidden";
            let search = parts.next()?.to_string();
            let base = parts.next()?.parse().ok().filter(|b| *b < FIRST)?;
            Some(Tab { name, hidden, folders: parts.map(PathBuf::from).collect(), search, base })
        })
        .collect()
}

pub fn load() -> Vec<Tab> {
    file().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| parse(&t)).unwrap_or_default()
}

fn save(s: &State) {
    let Some(p) = file() else { return };
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let _ = std::fs::write(p, text(&s.browser_tabs));
}

/// The menu of tab `tab`.
pub fn menu(s: &State, tab: usize, x: f32, y: f32) -> Popup {
    let c = |label: &'static str, c: TabCmd| PItem::new(label, Cmd::Browser(BCmd::Tab(c)));
    let own = get(s, tab).is_some();
    let mine = |i: PItem| if own { i } else { i.off() };
    let last = FIRST + s.browser_tabs.len();
    let hidden: Vec<PItem> = (FIRST..last)
        .filter(|&t| get(s, t).is_some_and(|t| t.hidden))
        .map(|t| PItem::new(s.browser_tabs[t - FIRST].name.clone(), Cmd::Browser(BCmd::Tab(TabCmd::Show(t)))))
        .collect();
    let when = |on: bool, i: PItem| if on { i } else { i.off() };
    let toggle = |label: &'static str, k: &'static str| PItem::new(label, Cmd::Browser(BCmd::Toggle(k))).mark(Mark::Check(view::opt(s, k)));
    let zoom = ["Compact", "Normal", "Large", "Huge", "Massive"].into_iter().zip(0u8..);
    let items = vec![
        mine(c("Rename...", TabCmd::Rename(tab))),
        PItem::head("Manage tabs"),
        mine(c("Hide", TabCmd::Hide(tab))),
        if hidden.is_empty() { PItem::not_yet("Show hidden") } else { PItem::sub("Show hidden", hidden) },
        mine(c("Delete", TabCmd::Delete(tab))),
        mine(c("Clone this tab", TabCmd::Clone(tab))),
        when(own && tab > FIRST, c("Move left", TabCmd::Move(tab, -1))),
        when(own && tab + 1 < last, c("Move right", TabCmd::Move(tab, 1))),
        when(!s.browser_search.is_empty(), c("Save search result as tab", TabCmd::SaveSearch)),
        PItem::head("View"),
        PItem::sub("Zoom", zoom.map(|(label, z)| c(label, TabCmd::Zoom(z)).mark(Mark::Radio(view::zoom(s) == z))).collect()),
        toggle("Show only one folder content", view::OPT_ONE),
        toggle("Show file extensions", view::OPT_EXTENSIONS),
        crate::browser_pick::sort_menu(s),
    ];
    Popup { x, y, items, sub: None, scroll: [0; 2] }
}

fn add(s: &mut State, tab: Tab) {
    s.browser_tabs.push(tab);
    go(s, FIRST + s.browser_tabs.len() - 1);
    save(s);
}

pub fn run(app: &mut App, c: TabCmd) -> Option<String> {
    let at = app.mouse;
    let s = &mut app.state;
    match c {
        TabCmd::Rename(t) => {
            get(s, t)?;
            crate::playlist::start_edit(s, EditTarget::BrowserTab(t), at);
        }
        TabCmd::Hide(t) => {
            s.browser_tabs.get_mut(t.checked_sub(FIRST)?)?.hidden = true;
            if s.browser_tab == t {
                go(s, 0);
            }
            save(s);
        }
        TabCmd::Show(t) => {
            s.browser_tabs.get_mut(t.checked_sub(FIRST)?)?.hidden = false;
            go(s, t);
            save(s);
        }
        TabCmd::Delete(t) => {
            get(s, t)?;
            go(s, 0);
            s.browser_tabs.remove(t - FIRST);
            close_own(s);
            save(s);
        }
        TabCmd::Clone(t) => {
            let tab = get(s, t)?.clone();
            add(s, tab);
        }
        TabCmd::Move(t, d) => {
            get(s, t)?;
            let to = t.checked_add_signed(isize::from(d)).filter(|&to| get(s, to).is_some())?;
            s.browser_tabs.swap(t - FIRST, to - FIRST);
            close_own(s);
            go(s, to);
            save(s);
        }
        TabCmd::SaveSearch => {
            let search = s.browser_search.trim().replace('\t', " ");
            if search.is_empty() {
                return None;
            }
            let (folders, base) = match get(s, s.browser_tab) {
                Some(t) => (t.folders.clone(), t.base),
                None => (Vec::new(), s.browser_tab),
            };
            add(s, Tab { name: search.clone(), folders, search, base, ..Tab::default() });
        }
        TabCmd::Zoom(z) => set_zoom(s, z),
    }
    None
}

/// The user's tabs were renumbered: what was open in them is keyed by the old numbers.
fn close_own(s: &mut State) {
    s.browser_open.retain(|k| k.split(':').next().and_then(|t| t.parse::<usize>().ok()).is_none_or(|t| t < FIRST));
}

pub fn rename(s: &mut State, tab: usize, name: &str) {
    let name = name.trim().replace('\t', " ");
    if let Some(t) = tab.checked_sub(FIRST).and_then(|i| s.browser_tabs.get_mut(i)).filter(|_| !name.is_empty()) {
        t.name = name;
        save(s);
    }
}

fn set_zoom(s: &mut State, z: u8) {
    for k in view::OPT_ZOOM.into_iter().flatten() {
        s.browser_opts.remove(k);
    }
    s.browser_opts.extend(view::OPT_ZOOM.get(usize::from(z)).copied().flatten());
    crate::browser::save_opts(&s.browser_opts);
    s.browser_scroll = s.browser_scroll.min(view::max_scroll(s));
}

/// Shift+mouse wheel over the browser: larger or smaller rows.
pub fn wheel_zoom(s: &mut State, notches: i32) {
    set_zoom(s, (i32::from(view::zoom(s)) + notches).clamp(0, view::OPT_ZOOM.len() as i32 - 1) as u8);
}

/// Opens the node `key`; with "Show only one folder content" the others but those it is in close.
pub fn open(s: &mut State, key: &str) {
    if view::opt(s, view::OPT_ONE) {
        let tab = format!("{}:", s.browser_tab);
        s.browser_open.retain(|k| !k.starts_with(&tab) || key.strip_prefix(k.as_str()).is_some_and(|rest| rest.starts_with('/')));
    }
    s.browser_open.insert(key.to_string());
}

/// The folder entries of a row's menu.
pub fn folder_items(s: &State, row: &Row) -> Vec<PItem> {
    let r = |label: &'static str, c: RowCmd| PItem::new(label, Cmd::Browser(BCmd::Row(c)));
    let mut items = vec![r("Expand all", RowCmd::ExpandAll), r("Collapse all", RowCmd::CollapseAll)];
    if row.path.is_some() {
        items.push(r("Open in new tab", RowCmd::NewTab));
        let tabs: Vec<PItem> = shown(s)
            .into_iter()
            .filter(|&t| get(s, t).is_some_and(|t| t.search.is_empty()))
            .map(|t| PItem::new(s.browser_tabs[t - FIRST].name.clone(), Cmd::Browser(BCmd::Row(RowCmd::ToTab(t)))))
            .collect();
        items.push(if tabs.is_empty() { PItem::not_yet("Add folder to tab") } else { PItem::sub("Add folder to tab", tabs) });
        if row.path.as_ref().is_some_and(|p| row.key == key(s.browser_tab, p)) {
            items.push(r("Remove from tab", RowCmd::OutOfTab));
        }
    }
    items
}

/// The entries of an audio file's menu that send it somewhere.
pub fn sample_items() -> Vec<PItem> {
    let r = |label: &'static str, c: RowCmd| PItem::new(label, Cmd::Browser(BCmd::Row(c)));
    vec![
        r("Send to arranger as audio clip", RowCmd::AudioClip),
        r("Send to arranger as audio track", RowCmd::AudioTrack),
        r("Send to arranger as instrument track", RowCmd::InstrumentTrack),
        PItem::sep(),
        r("Edit in audio editor", RowCmd::Edit(None)),
        r("Edit in pitch corrector", RowCmd::Edit(Some(tesla::editor::OpenWith::Tune))),
        r("Edit in time warper", RowCmd::Edit(Some(tesla::editor::OpenWith::Warp))),
        r("Open in new Lemon Slicer channel", RowCmd::NewSlicer),
    ]
}

/// The entries for a file on the disk.
pub fn file_items() -> Vec<PItem> {
    let r = |label: &'static str, c: RowCmd| PItem::new(label, Cmd::Browser(BCmd::Row(c)));
    vec![r("Show parent folder in the browser", RowCmd::ShowParent), r("Delete file...", RowCmd::DeleteFile)]
}

/// The folder and file commands on `row`; a message.
pub fn row_cmd(app: &mut App, row: &Row, c: RowCmd) -> Option<String> {
    let s = &mut app.state;
    match c {
        RowCmd::ExpandAll => {
            let below = format!("{}/", row.key);
            for _ in 0..64 {
                let closed: Vec<String> = view::rows(s).into_iter().filter(|r| r.open == Some(false) && (r.key == row.key || r.key.starts_with(&below))).map(|r| r.key).take(MOST_OPEN).collect();
                if closed.is_empty() || s.browser_open.len() > MOST_OPEN {
                    break;
                }
                s.browser_open.extend(closed);
            }
        }
        RowCmd::CollapseAll => {
            let below = format!("{}/", row.key);
            s.browser_open.retain(|k| *k != row.key && !k.starts_with(&below));
            s.browser_scroll = s.browser_scroll.min(view::max_scroll(s));
        }
        RowCmd::NewTab => {
            let path = row.path.clone()?;
            let tab = Tab { name: row.label.clone(), folders: vec![path.clone()], ..Tab::default() };
            add(s, tab);
            let key = key(s.browser_tab, &path);
            s.browser_open.insert(key);
        }
        RowCmd::ToTab(t) => {
            let path = row.path.clone()?;
            let tab = s.browser_tabs.get_mut(t.checked_sub(FIRST)?)?;
            if !tab.folders.contains(&path) {
                tab.folders.push(path);
            }
            let name = tab.name.clone();
            save(s);
            return Some(os_lang::tr!("Added {} to {}", row.label, name));
        }
        RowCmd::OutOfTab => {
            let path = row.path.as_ref()?;
            let i = s.browser_tab.checked_sub(FIRST)?;
            s.browser_tabs.get_mut(i)?.folders.retain(|f| f != path);
            save(s);
        }
        RowCmd::ShowParent => show_file(s, row.path.as_deref()?),
        RowCmd::DeleteFile => {
            use crate::dialog::{Answer, Kind, Msg, Then};
            let path = row.path.clone()?;
            let text = vec![(os_lang::tr!("Delete {} from the disk? This can't be undone.", path.display()), false)];
            app.show_msg(Msg::new(Kind::Question, "Delete file", text, &[Answer::Yes, Answer::No], Then::DeleteFile(path)));
        }
        _ => {}
    }
    let Item::Sample(path) = &row.item else { return None };
    let s = &mut app.state;
    match c {
        RowCmd::AudioClip => add_clip(s, path, false),
        RowCmd::AudioTrack => add_clip(s, path, true),
        RowCmd::InstrumentTrack => {
            app.sample_to_channel(path.clone(), None);
            let row = app.state.selected_channel;
            crate::track_links_ui::assign_instrument(&mut app.state, &[row])
        }
        RowCmd::Edit(tool) => {
            if let Some(tool) = tool {
                tesla::editor::open_next_with(crate::plugins::resolve_sample(&s.session.settings, path), tool);
            }
            crate::playlist::edit_sample_file(app, path)
        }
        RowCmd::NewSlicer => {
            app.sample_to_slicer(path.clone());
            None
        }
        _ => None,
    }
}

/// An audio clip of `path` at the start of the first bar from the song position on where a track is free; `own`: on a
/// new audio track.
fn add_clip(s: &mut State, path: &str, own: bool) -> Option<String> {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path).to_string();
    let bar = crate::playlist::ref_bar(&s.session).max(1);
    let start = s.session.song_pos.div_ceil(bar) * bar;
    let secs = s.session.samples.wave(&s.session.settings, path).map_or(0.0, |w| w.secs());
    let p = &s.session.project;
    let ticks = (secs * p.tick_tempo(s.tempo().max(1.0)) / 60.0 * f64::from(p.ppq.max(1))).ceil() as u32;
    let track = if own {
        let t = crate::track_links::new_track(&s.session)?;
        if let Some(e) = crate::track_links_ui::set_mode(s, t, crate::track_links::Mode::NewAudio) {
            return Some(e);
        }
        t
    } else {
        crate::edit::playlist::free_track(&s.session, 0, start, start + ticks.max(1))
    };
    Some(match crate::playlist::add_audio_clip(s, path, track, start) {
        Some(_) => os_lang::tr!("Added audio clip {}", name),
        None => os_lang::tr!("Could not read {} as audio", name),
    })
}

/// Shows file `path` among the files next to it, in the All tab.
fn show_file(s: &mut State, path: &Path) {
    go(s, 0);
    s.browser_search.clear();
    let roots = view::disk_roots(s);
    let Some((key, dir)) = roots.into_iter().filter(|(_, d)| path.starts_with(d)).max_by_key(|(_, d)| d.components().count()) else { return };
    let mut key = key;
    for part in path.strip_prefix(&dir).into_iter().flat_map(|p| p.iter()) {
        s.browser_open.insert(key.clone());
        key = format!("{key}/{}", part.to_string_lossy());
    }
    crate::browser::select(s, &key);
    crate::browser::reveal(s);
}

/// The question's Yes.
pub fn delete_file(s: &mut State, path: &Path) -> String {
    match std::fs::remove_file(path) {
        Ok(()) => {
            crate::browser::reset_cache(s);
            os_lang::tr!("Deleted {}", path.display())
        }
        Err(e) => os_lang::tr!("Could not delete {}: {}", path.display(), e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_are_kept() {
        let tabs = vec![
            Tab { name: "Drums".into(), folders: vec!["/a/b".into(), "/c".into()], ..Tab::default() },
            Tab { name: "kick".into(), hidden: true, search: "kick".into(), base: 2, ..Tab::default() },
        ];
        assert_eq!(parse(&text(&tabs)), tabs);
        assert_eq!(parse("\n\tx\nbad\nA\t\t\t9\n"), []);
    }
}
