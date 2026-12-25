// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! TOOLS ▸ Assistant...: requests typed in plain English (`os_session::assistant`). A change is a proposal the user
//! applies or discards; nothing is changed without that. What was said stays in the window while the program runs.

use os_session::assistant::{self, Reply, Window};
use os_session::perform::Rng;

use crate::app::{App, Win};
use crate::control::{mcp, By};
use crate::dialog::{spans, Kind};
use crate::sheet::{Purpose, Row, Sheet};

pub const LABEL: &str = "Assistant...";
const NAME: &str = "Assistant";
/// Lines of the talk shown.
const LINES: usize = 14;
/// Characters in a line.
const WIDE: usize = 90;

pub fn open(app: &mut App) {
    if app.state.assistant.is_empty() {
        app.state.assistant.push(format!("Type what to do. You approve every change before it is made. This runs on your computer and knows set phrases only. {}", assistant::HELP));
    }
    let lines: Vec<String> = app.state.assistant.iter().flat_map(|t| wrap(t)).collect();
    let talk = Row::note(lines[lines.len().saturating_sub(LINES)..].to_vec());
    let mut sheet = Sheet::single(NAME, Purpose::Assistant, vec![talk, Row::text("ask", "Request", "Several at once: put a full stop or \"then\" between them", "")]);
    sheet.accept = "Ask";
    sheet.extras = &[("Connect your AI...", "Lets an AI app on this computer read the project and propose changes")];
    sheet.focus = Some(1);
    app.open_sheet(sheet);
}

/// `text` in lines, cut between words.
fn wrap(text: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    for w in text.split_whitespace() {
        let last = out.last_mut().expect("one line");
        if !last.is_empty() && last.chars().count() + 1 + w.chars().count() > WIDE {
            out.push(format!("  {w}"));
        } else {
            if !last.is_empty() {
                last.push(' ');
            }
            last.push_str(w);
        }
    }
    out
}

/// Ask was pressed.
pub fn accept(app: &mut App, s: &Sheet) {
    let text = s.text("ask").trim().to_string();
    if text.is_empty() {
        return open(app);
    }
    crate::control_ui::settle_ids(&mut app.state);
    crate::mixer::track_ids(&mut app.state);
    let st = &app.state;
    let replies = assistant::read(&st.session, &text, st.selected_channel, st.pattern(), &mut Rng(crate::loop_starter_ui::seed()));
    app.state.assistant.push(format!("You: {text}"));
    let mut proposed = None;
    for r in replies {
        let said = match r {
            Reply::Say(t) => t,
            Reply::Play => {
                app.start_playback();
                "Playing.".into()
            }
            Reply::Stop => {
                app.state.session.transport.stop();
                "Stopped.".into()
            }
            Reply::Undo => crate::history_ui::undo(&mut app.state).map_or_else(|| "There is nothing to undo.".into(), |n| format!("Undone: {n}.")),
            Reply::Open(w) => {
                let (win, name) = match w {
                    Window::ChannelRack => (Win::ChannelRack, "channel rack"),
                    Window::PianoRoll => (Win::PianoRoll, "piano roll"),
                    Window::Playlist => (Win::Playlist, "arranger"),
                    Window::Mixer => (Win::Mixer, "mixer"),
                    Window::Browser => (Win::Browser, "browser"),
                };
                if win == Win::Browser {
                    app.state.show_browser = true;
                }
                app.state.raise(win);
                format!("The {name} is open.")
            }
            Reply::Change(what, commands) => match crate::control_ui::propose(&mut app.state, &By::Client(NAME.into()), &what, commands) {
                Ok((n, changes)) if changes.is_empty() => {
                    let _ = crate::control::discard(&mut app.state.session, n);
                    "It is like that already.".into()
                }
                Ok((n, _)) => {
                    proposed = Some(n);
                    format!("Proposed: {what}. Apply it or discard it.")
                }
                Err(e) => format!("That can't be done: {e}."),
            },
        };
        app.state.assistant.push(format!("{NAME}: {said}"));
    }
    open(app);
    if let Some(n) = proposed {
        app.ask_proposal(n);
    }
}

/// Connect your AI...: from now until the program closes an AI app may read the project and propose changes.
pub fn connect(app: &mut App) {
    if app.state.session.rpc_server.is_none() {
        let server = match crate::control::server::start("0", crate::control::Level::Propose, crate::wake_ui) {
            Ok(s) => s,
            Err(e) => return app.tell(Kind::Warning, NAME, spans(&[&format!("The connection could not be opened: {e}")])),
        };
        app.listen(server);
    }
    let Some((at, token)) = app.state.session.rpc_server.as_ref().and_then(|s| Some((s.at.clone(), s.token.clone()?))) else {
        return app.tell(Kind::Info, NAME, spans(&["Lemon Studio was started with --control on a socket of its own. Your AI app can use that one."]));
    };
    let kept = mcp::connection_file().filter(|_| !cfg!(test)).map(|f| mcp::write_connection(&f, &at, &token));
    if let Some(Err(e)) = kept {
        return app.tell(Kind::Warning, NAME, spans(&[&format!("The connection could not be written down: {e}")]));
    }
    let program = std::env::current_exe().map_or_else(|_| "lemonstudio".into(), |p| p.display().to_string());
    let text = format!(
        "Lemon Studio is ready for your AI app until you close it.\n\nIn an AI app that takes local MCP servers, add one with\n  command: {program}\n  argument: --mcp\n\nWhat you ask it goes to that app's maker under its terms, with what it reads of this project. It can propose changes; you apply or discard each one here."
    );
    app.tell(Kind::Info, "Connect your AI", spans(&[&text]));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::{Key, NamedKey};

    fn ask(app: &mut App, text: &str) {
        app.state.dialogs.clear();
        open(app);
        let Some(Row { kind: crate::sheet::Kind::Text(f), .. }) = app.sheet().unwrap().row_mut("ask") else { panic!("a field") };
        f.set(text);
        app.dialog_key(&Key::Named(NamedKey::Enter), false, false);
    }

    #[test]
    fn a_change_waits_for_the_user_and_is_one_undo_step() {
        let mut app = App::new(None);
        let before = app.state.tempo();
        ask(&mut app, "set the tempo to 101 and mute the first channel");
        let muted = "mute channel 1";
        assert_eq!(app.state.tempo(), before);
        app.state.dialogs.clear();
        ask(&mut app, &format!("set the tempo to 101 and {muted}"));
        assert_eq!(app.state.tempo(), before, "nothing changes before it is approved");
        let n = app.state.session.control.proposals.last().map(|p| p.n).unwrap();
        app.dialog_done(crate::dialog::Then::Proposal(n), crate::dialog::Reply::Button(crate::dialog::Answer::Yes));
        assert_eq!(app.state.tempo(), 101.0);
        assert!(!app.state.session.project.channels[0].enabled);
        crate::history_ui::undo(&mut app.state);
        assert_eq!(app.state.tempo(), before);
        assert!(app.state.session.project.channels[0].enabled);
        ask(&mut app, "what is the tempo");
        assert!(app.state.assistant.last().unwrap().contains("BPM"));
    }
}
