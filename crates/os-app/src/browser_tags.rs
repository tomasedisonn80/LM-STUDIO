// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The browser's tags: words the user gives files (a row's menu ▸ Tags, Add a tag..., Edit tags...), and the TAGS
//! button beside the search field, whose list shows only what has any or all of the chosen ones. Plugins have tags of
//! their own (their kind, category and maker) while Load plugin tags is on. The files' tags are kept in
//! `browser_tags.txt` in the user folder: a path, a tab, its tags with commas between.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use crate::app::{App, State};
use crate::browser::{BCmd, RowCmd};
use crate::playlist::{Cmd, Mark, PItem};
use crate::sheet::{Purpose, Row as Line, Sheet};
use crate::views::browser::{self as view, Item, Row};

/// The files' tags, and what the TAGS button filters by.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tags {
    pub files: BTreeMap<String, Vec<String>>,
    /// The chosen tags; none: no filter.
    pub on: Vec<String>,
    /// All of them, else any.
    pub all: bool,
}

/// The most entries a tag list shows at once.
const LISTED: usize = 200;

fn file() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    os_paths::user_file("browser_tags.txt")
}

/// The tags typed in `text`, commas between: trimmed, each once whatever its case, in the order typed.
pub fn parse(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in text.split(',') {
        let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
        if !t.is_empty() && !out.iter().any(|o| same(o, &t)) {
            out.push(t);
        }
    }
    out
}

fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

fn has(tags: &[String], tag: &str) -> bool {
    tags.iter().any(|t| same(t, tag))
}

impl Tags {
    pub fn load() -> Tags {
        Tags { files: file().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| read(&t)).unwrap_or_default(), ..Tags::default() }
    }

    fn save(&self) {
        let Some(p) = file() else { return };
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(p, write(&self.files));
    }

    /// Whether `tags` pass the filter.
    fn pass(&self, tags: &[String]) -> bool {
        if self.all { self.on.iter().all(|t| has(tags, t)) } else { self.on.iter().any(|t| has(tags, t)) }
    }

    fn set(&mut self, path: &str, tags: Vec<String>) {
        if tags.is_empty() {
            self.files.remove(path);
        } else {
            self.files.insert(path.to_string(), tags);
        }
    }
}

fn read(text: &str) -> BTreeMap<String, Vec<String>> {
    text.lines().filter_map(|l| l.split_once('\t')).map(|(p, t)| (p.to_string(), parse(t))).filter(|(_, t)| !t.is_empty()).collect()
}

fn write(files: &BTreeMap<String, Vec<String>>) -> String {
    files.iter().map(|(p, t)| format!("{p}\t{}\n", t.join(","))).collect()
}

/// A plugin's own tags.
fn plugin_tags(e: &crate::plugin_db::Entry, effect: bool) -> Vec<String> {
    let mut v = vec![if effect { "Effect" } else { "Generator" }.to_string()];
    for t in [e.category, e.vendor.as_str()] {
        if !t.trim().is_empty() && !has(&v, t) {
            v.push(t.to_string());
        }
    }
    v
}

/// The file a row's tags are kept under.
fn tagged_path(row: &Row) -> Option<&str> {
    match &row.item {
        Item::Sample(p) | Item::Preset(p) | Item::Sound(p) | Item::File(p) => Some(p),
        _ => None,
    }
}

/// Whether `row` can be tagged.
pub fn taggable(row: &Row) -> bool {
    tagged_path(row).is_some()
}

/// The files' tags, each once, alphabetical: the entries of the row menu's Tags ▸.
fn file_tags(s: &State) -> Vec<String> {
    let mut seen = BTreeMap::new();
    for t in s.browser_tags.files.values().flatten() {
        seen.entry(t.to_lowercase()).or_insert_with(|| t.clone());
    }
    seen.into_values().take(LISTED).collect()
}

/// Every tag the button's list offers: the files', then the plugins' while Load plugin tags is on.
pub fn all_tags(s: &State) -> Vec<String> {
    let mut v = file_tags(s);
    if view::opt(s, view::OPT_TAGS) {
        let lists = [(&s.plugdb.lists.gens, false), (&s.plugdb.lists.fx, true)];
        let own: BTreeSet<String> = lists.iter().flat_map(|(l, fx)| l.iter().flat_map(|e| plugin_tags(e, *fx))).collect();
        let more: Vec<String> = own.into_iter().filter(|t| !has(&v, t)).collect();
        v.extend(more);
    }
    v.truncate(LISTED);
    v
}

/// The rows while tags are chosen: what passes them (and the search text, if any) from every folder, plugins first.
pub fn rows(s: &State) -> Option<Vec<Row>> {
    let t = &s.browser_tags;
    if t.on.is_empty() {
        return None;
    }
    let q = s.browser_search.to_lowercase();
    let found = |label: &str| crate::browser_index::found(&label.to_lowercase(), &q);
    let mut out = Vec::new();
    if view::opt(s, view::OPT_TAGS) {
        for (list, effect) in [(&s.plugdb.lists.gens, false), (&s.plugdb.lists.fx, true)] {
            for e in list.iter().filter(|e| found(&e.label) && t.pass(&plugin_tags(e, effect))) {
                out.push(view::plugin_row("tags:", e, effect));
            }
        }
    }
    let mut files: Vec<Row> = t.files.iter().filter(|(_, tags)| t.pass(tags)).map(|(p, _)| view::file_row("tags:", p, None)).filter(|r| found(&r.label)).collect();
    files.sort_by_cached_key(|r| r.label.to_lowercase());
    out.extend(files);
    Some(out)
}

/// The TAGS button's list.
pub fn menu(s: &State) -> Vec<PItem> {
    let t = &s.browser_tags;
    let b = |label: &str, c: BCmd| PItem::new(label.to_string(), Cmd::Browser(c));
    let clear = b("Clear all", BCmd::TagsClear);
    let mut v = vec![
        PItem::head("Show content with"),
        b("Any of the tags", BCmd::TagsAll(false)).mark(Mark::Radio(!t.all)),
        b("All of the tags", BCmd::TagsAll(true)).mark(Mark::Radio(t.all)),
        PItem::sep(),
        if t.on.is_empty() { clear.off() } else { clear },
        PItem::head("Tags"),
    ];
    let all = all_tags(s);
    if all.is_empty() {
        v.push(PItem::not_yet("(right-click a file to add tags)"));
    }
    v.extend(all.iter().zip(0u16..).map(|(n, i)| b(n, BCmd::Tag(i)).mark(Mark::Check(has(&t.on, n)))));
    v
}

/// A row's Tags ▸, Add a tag... and Edit tags....
pub fn row_items(s: &State, row: &Row) -> Vec<PItem> {
    let Some(path) = tagged_path(row) else { return Vec::new() };
    let r = |label: String, c: RowCmd| PItem::new(label, Cmd::Browser(BCmd::Row(c)));
    let mine = s.browser_tags.files.get(path).cloned().unwrap_or_default();
    let all = file_tags(s);
    let list = if all.is_empty() {
        vec![PItem::not_yet("(no tags yet)")]
    } else {
        all.iter().zip(0u16..).map(|(t, i)| r(t.clone(), RowCmd::Tag(i)).mark(Mark::Check(has(&mine, t)))).collect()
    };
    let edit = r("Edit tags...".into(), RowCmd::EditTags);
    vec![PItem::sub("Tags", list), r("Add a tag...".into(), RowCmd::AddTag), if mine.is_empty() { edit.off() } else { edit }]
}

/// The files the row menu's tags go to: every selected one when `row` is among them.
fn paths(s: &State, row: &Row) -> Vec<String> {
    let Some(own) = tagged_path(row).map(str::to_string) else { return Vec::new() };
    let several: Vec<String> = view::rows(s).iter().filter(|r| crate::browser_pick::selected(s, &r.key)).filter_map(|r| tagged_path(r).map(str::to_string)).collect();
    if several.contains(&own) { several } else { vec![own] }
}

/// Turns tag `i` of the button's list on or off as a filter.
pub fn toggle_filter(s: &mut State, i: u16) {
    let Some(tag) = all_tags(s).into_iter().nth(usize::from(i)) else { return };
    let on = &mut s.browser_tags.on;
    if has(on, &tag) {
        on.retain(|t| !same(t, &tag));
    } else {
        on.push(tag);
    }
    s.browser_scroll = 0.0;
}

/// Tag `i` of the row menu's list given to the row's files, or taken away when the row has it.
pub fn toggle_row(s: &mut State, row: &Row, i: u16) -> Option<String> {
    let tag = file_tags(s).into_iter().nth(usize::from(i))?;
    let off = s.browser_tags.files.get(tagged_path(row)?).is_some_and(|t| has(t, &tag));
    let paths = paths(s, row);
    for p in &paths {
        let mut t = s.browser_tags.files.get(p).cloned().unwrap_or_default();
        t.retain(|t| !same(t, &tag));
        if !off {
            t.push(tag.clone());
        }
        s.browser_tags.set(p, t);
    }
    s.browser_tags.save();
    drop_unused(s);
    Some(format!("Tag \"{tag}\" {} {}", if off { "removed from" } else { "added to" }, count(paths.len(), &row.label)))
}

fn count(n: usize, label: &str) -> String {
    if n == 1 { label.to_string() } else { format!("{n} files") }
}

/// A tag nothing has any more is no filter.
fn drop_unused(s: &mut State) {
    let all = all_tags(s);
    s.browser_tags.on.retain(|t| has(&all, t));
}

/// The box Add a tag... and Edit tags... open over the files at `paths`.
#[derive(Debug, Clone, PartialEq)]
pub struct Work {
    paths: Vec<String>,
    /// The tags typed are the files' only ones; else they join theirs.
    replace: bool,
}

pub fn open(app: &mut App, row: &Row, replace: bool) {
    let paths = paths(&app.state, row);
    if paths.is_empty() {
        return;
    }
    let now = tagged_path(row).filter(|_| replace).and_then(|p| app.state.browser_tags.files.get(p)).map(|t| t.join(", ")).unwrap_or_default();
    let line = Line::text("tags", "Tags", "Several tags have commas between them", &now);
    let mut sheet = Sheet::single(if replace { "Edit tags" } else { "Add a tag" }, Purpose::Tags(Work { paths, replace }), vec![line]);
    sheet.focus = Some(0);
    app.open_sheet(sheet);
}

/// The box was accepted.
pub fn accept(app: &mut App, sheet: &Sheet, w: &Work) {
    let typed = parse(sheet.text("tags"));
    let s = &mut app.state;
    for p in &w.paths {
        let mut t = if w.replace { Vec::new() } else { s.browser_tags.files.get(p).cloned().unwrap_or_default() };
        for new in &typed {
            if !has(&t, new) {
                t.push(new.clone());
            }
        }
        s.browser_tags.set(p, t);
    }
    s.browser_tags.save();
    drop_unused(s);
    let name = w.paths.first().and_then(|p| p.rsplit(['/', '\\']).next()).unwrap_or_default().to_string();
    s.message = Some(format!("Tags of {}: {}", count(w.paths.len(), &name), if typed.is_empty() { "none".into() } else { typed.join(", ") }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_typed_with_commas_and_kept_as_text() {
        assert_eq!(parse(" Kick, 808 ,,C#, kick,  deep   house"), ["Kick", "808", "C#", "deep house"]);
        let files = BTreeMap::from([("/a b/kick.wav".to_string(), parse("Kick,808")), ("C:\\x.mid".to_string(), parse("Riff"))]);
        assert_eq!(read(&write(&files)), files);
    }

    #[test]
    fn chosen_tags_list_what_has_any_or_all_of_them() {
        let mut app = App::new(None);
        let s = &mut app.state;
        for (p, t) in [("/s/kick.wav", "Kick,808"), ("/s/snare.wav", "Snare,808"), ("/s/riff.mid", "Riff")] {
            s.browser_tags.set(p, parse(t));
        }
        s.browser_opts.remove(view::OPT_TAGS);
        assert_eq!(all_tags(s), ["808", "Kick", "Riff", "Snare"]);
        let names = |s: &State| view::rows(s).into_iter().map(|r| r.label).collect::<Vec<_>>();
        toggle_filter(s, 0);
        assert_eq!(names(s).len(), 2);
        toggle_filter(s, 1);
        assert_eq!(names(s).len(), 2, "any");
        s.browser_tags.all = true;
        assert_eq!(names(s), ["kick"], "all");
        s.browser_search = "zzz".into();
        assert!(names(s).is_empty(), "with the search text");
        s.browser_search.clear();
        // Taking a tag off its last file takes it out of the filter.
        let row = view::rows(s).remove(0);
        assert_eq!(toggle_row(s, &row, 1).unwrap(), "Tag \"Kick\" removed from kick");
        assert_eq!(s.browser_tags.on, ["808"]);
        // Plugins' own tags.
        s.browser_opts.insert(view::OPT_TAGS);
        s.browser_tags.on = vec!["Effect".into()];
        assert_eq!(names(s).len(), s.plugdb.lists.fx.len());
    }

    #[test]
    fn add_joins_and_edit_replaces() {
        let mut app = App::new(None);
        app.state.browser_tags.set("/s/kick.wav", parse("Kick"));
        app.state.browser_tags.on = vec!["Kick".into()];
        let row = view::rows(&app.state).remove(0);
        open(&mut app, &row, false);
        let mut sheet = app.sheet().expect("the box").clone();
        assert_eq!(sheet.text("tags"), "");
        let w = Work { paths: vec!["/s/kick.wav".into()], replace: false };
        *sheet.row_mut("tags").unwrap() = Line::text("tags", "Tags", "", "808, kick");
        accept(&mut app, &sheet, &w);
        assert_eq!(app.state.browser_tags.files["/s/kick.wav"], ["Kick", "808"]);
        accept(&mut app, &sheet, &Work { replace: true, ..w.clone() });
        assert_eq!(app.state.browser_tags.files["/s/kick.wav"], ["808", "kick"]);
        *sheet.row_mut("tags").unwrap() = Line::text("tags", "Tags", "", "");
        accept(&mut app, &sheet, &Work { replace: true, ..w });
        assert!(app.state.browser_tags.files.is_empty() && app.state.browser_tags.on.is_empty());
    }
}
