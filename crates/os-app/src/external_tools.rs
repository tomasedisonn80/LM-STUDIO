// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! TOOLS ▸ External tools ▸: programs of the user's own, launched alone, with the selected channel's sample or with the
//! folder it is in, and at Lemon Studio's start when wanted. The audio editor of File settings is apart
//! (`crate::external_editor`).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::app::{App, State};
use crate::playlist::{Cmd, Mark, PItem};
use crate::settings_file::SettingsStore;

pub const LABEL: &str = "External tools";
const MOST: usize = 20;

/// What a tool is given when it is launched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum With {
    Nothing,
    /// The selected channel's sample.
    File,
    /// The folder that sample is in, else the project's.
    Folder,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tool {
    pub path: PathBuf,
    pub with: With,
    pub startup: bool,
}

impl Tool {
    pub fn name(&self) -> String {
        self.path.file_stem().unwrap_or(self.path.as_os_str()).to_string_lossy().into_owned()
    }
}

/// An entry of the menu, on tool `.0`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TCmd {
    Add,
    Launch(usize),
    With(usize, With),
    Startup(usize),
    Remove(usize),
}

fn key(i: usize) -> String {
    format!("external_tool_{i}")
}

/// Kept as `<with><startup>|<path>`.
pub fn list(st: &SettingsStore) -> Vec<Tool> {
    (0..MOST)
        .map_while(|i| st.get(&key(i)).filter(|t| !t.is_empty()))
        .filter_map(|t| {
            let (flags, path) = t.split_once('|')?;
            let with = match flags.get(..1)? {
                "f" => With::File,
                "p" => With::Folder,
                _ => With::Nothing,
            };
            Some(Tool { path: path.into(), with, startup: flags.ends_with('s') })
        })
        .collect()
}

fn store(st: &SettingsStore, tools: &[Tool]) {
    for i in 0..MOST {
        let text = tools.get(i).map_or_else(String::new, |t| {
            let with = match t.with {
                With::Nothing => "-",
                With::File => "f",
                With::Folder => "p",
            };
            format!("{with}{}|{}", if t.startup { "s" } else { "-" }, t.path.display())
        });
        if !text.is_empty() || st.get(&key(i)).is_some_and(|t| !t.is_empty()) {
            st.write(&key(i), &text);
        }
    }
}

pub fn items(s: &State) -> Vec<PItem> {
    let tools = list(&s.session.settings);
    let mut items: Vec<PItem> = tools
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let with = |label, w| PItem::new(label, Cmd::ExternalTool(TCmd::With(i, w))).mark(Mark::Check(t.with == w));
            PItem::sub(
                t.name(),
                vec![
                    PItem::new("Launch", Cmd::ExternalTool(TCmd::Launch(i))),
                    with("Launch with file", With::File),
                    with("Launch with path", With::Folder),
                    PItem::new("Launch at startup", Cmd::ExternalTool(TCmd::Startup(i))).mark(Mark::Check(t.startup)),
                    PItem::new("Remove", Cmd::ExternalTool(TCmd::Remove(i))),
                ],
            )
        })
        .collect();
    if tools.len() < MOST {
        items.push(PItem::new("Add tool...", Cmd::ExternalTool(TCmd::Add)));
    }
    items
}

pub fn run(app: &mut App, cmd: TCmd) -> Option<String> {
    let mut tools = list(&app.state.session.settings);
    match cmd {
        TCmd::Add => {
            use crate::filedlg::{FileDlg, Mode};
            let dlg = FileDlg::new(Mode::Open, "Choose a program", "external tool", crate::dialog::Then::ExternalTool);
            #[cfg(windows)]
            let dlg = dlg.filter("Programs", &["exe", "com", "bat", "cmd"]);
            app.file_dialog(dlg);
            return None;
        }
        TCmd::Launch(i) => return tools.get(i).map(|t| launch(t, argument(&app.state, t.with).as_deref())),
        TCmd::With(i, w) => {
            if let Some(t) = tools.get_mut(i) {
                t.with = if t.with == w { With::Nothing } else { w };
            }
        }
        TCmd::Startup(i) => {
            if let Some(t) = tools.get_mut(i) {
                t.startup = !t.startup;
            }
        }
        TCmd::Remove(i) if i < tools.len() => {
            tools.remove(i);
        }
        TCmd::Remove(_) => {}
    }
    store(&app.state.session.settings, &tools);
    None
}

/// The program chosen for Add tool...
pub fn chosen(app: &mut App, path: PathBuf) {
    let mut tools = list(&app.state.session.settings);
    let tool = Tool { path, with: With::Nothing, startup: false };
    let name = tool.name();
    tools.push(tool);
    store(&app.state.session.settings, &tools);
    app.say(os_lang::tr!("{} is in Tools > External tools", name));
}

/// The tools launched with Lemon Studio.
pub fn at_startup(st: &SettingsStore) {
    for t in list(st).iter().filter(|t| t.startup) {
        launch(t, None);
    }
}

fn argument(s: &State, with: With) -> Option<PathBuf> {
    let sample = || {
        let path = s.session.project.channels.get(s.selected_channel)?.sample_path.clone().filter(|p| !p.is_empty())?;
        Some(PathBuf::from(crate::plugins::resolve_sample(&s.session.settings, &path)))
    };
    match with {
        With::Nothing => None,
        With::File => sample(),
        With::Folder => sample().or_else(|| s.session.path.clone()).and_then(|p| p.parent().map(Path::to_path_buf)),
    }
}

fn launch(tool: &Tool, argument: Option<&Path>) -> String {
    let mut cmd = if cfg!(target_os = "macos") && tool.path.extension().is_some_and(|e| e == "app") {
        let mut c = Command::new("open");
        c.arg("-a").arg(&tool.path);
        c
    } else {
        Command::new(&tool.path)
    };
    cmd.args(argument);
    match cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
        Ok(mut child) => {
            // Reaped when it exits.
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            os_lang::tr!("Launched {}", tool.name())
        }
        Err(e) => os_lang::tr!("{} could not be launched: {}", tool.name(), e),
    }
}
