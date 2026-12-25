// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Piano roll ▸ File ▸ Copy to MIDI clipboard and Paste from MIDI clipboard (Ctrl+Shift+V): notes to and from other
//! programs, as a MIDI file on the system clipboard. Windows has the "Standard MIDI File" format sequencers share, macOS
//! the MIDI type of its pasteboard. Linux has no common one: there the file travels as text (a `data:` address), which
//! another Lemon Studio reads.

use crate::app::App;
use crate::midi_file::{clipboard_file, notes_of};

/// The text form.
#[cfg_attr(all(not(test), any(windows, target_os = "macos")), allow(dead_code))]
const TEXT: &str = "data:audio/midi;base64,";

#[cfg(test)]
thread_local! {
    /// The clipboard as the tests see it.
    static TEST_CLIP: std::cell::RefCell<Option<Vec<u8>>> = const { std::cell::RefCell::new(None) };
}

#[cfg_attr(all(not(test), any(windows, target_os = "macos")), allow(dead_code))]
fn to_text(file: &[u8]) -> String {
    use base64::Engine;
    format!("{TEXT}{}", base64::engine::general_purpose::STANDARD.encode(file))
}

#[cfg_attr(all(not(test), any(windows, target_os = "macos")), allow(dead_code))]
fn from_text(text: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.decode(text.trim().strip_prefix(TEXT)?).ok()
}

fn put(file: &[u8]) -> Result<(), String> {
    #[cfg(test)]
    {
        TEST_CLIP.with(|c| *c.borrow_mut() = from_text(&to_text(file)));
        Ok(())
    }
    #[cfg(all(not(test), windows))]
    {
        win::put(file)
    }
    #[cfg(all(not(test), target_os = "macos"))]
    {
        mac::put(file)
    }
    #[cfg(all(not(test), not(windows), not(target_os = "macos")))]
    {
        crate::text_clipboard::set(&to_text(file));
        Ok(())
    }
}

pub(crate) fn get() -> Option<Vec<u8>> {
    #[cfg(test)]
    {
        TEST_CLIP.with(|c| c.borrow().clone())
    }
    #[cfg(all(not(test), windows))]
    {
        win::get()
    }
    #[cfg(all(not(test), target_os = "macos"))]
    {
        mac::get()
    }
    #[cfg(all(not(test), not(windows), not(target_os = "macos")))]
    {
        from_text(&crate::text_clipboard::get()?)
    }
}

impl App {
    /// The selected notes, or all of the channel's, to the MIDI clipboard.
    pub fn copy_to_midi_clipboard(&mut self) {
        let s = &mut self.state;
        let ch = crate::piano::channel(s);
        let sel = s.piano.selection(s.pattern(), ch);
        let notes: Vec<os_model::Note> = crate::piano::notes(&s.session)
            .iter()
            .enumerate()
            .filter(|(i, n)| Some(n.channel) == ch && (sel.is_empty() || sel.contains(i)))
            .map(|(_, n)| *n)
            .collect();
        s.message = Some(if notes.is_empty() {
            "There are no notes to copy".into()
        } else {
            match put(&os_smf::write(&clipboard_file(&notes, s.session.project.ppq, s.tempo()))) {
                Ok(()) => format!("Copied {} notes to the MIDI clipboard", notes.len()),
                Err(e) => format!("Could not copy to the MIDI clipboard: {e}"),
            }
        });
        self.invalidate();
    }

    /// The MIDI clipboard's notes, pasted where Ctrl+V pastes; one undo step.
    pub fn paste_from_midi_clipboard(&mut self) {
        crate::piano_dlg::cancel_script_audition(&mut self.state);
        let s = &mut self.state;
        let file = get().and_then(|b| os_smf::read(&b).ok());
        let notes = file.map(|f| notes_of(&f, s.session.project.ppq)).unwrap_or_default();
        if notes.is_empty() {
            s.message = Some("The MIDI clipboard has no notes".into());
        } else {
            let at = crate::piano::paste_tick(s, &notes);
            crate::piano::paste(s, &notes, at);
            s.session.dirty = true;
            s.message = Some(format!("Pasted {} notes from the MIDI clipboard", notes.len()));
        }
        self.invalidate();
    }
}

#[cfg(windows)]
#[cfg_attr(test, allow(dead_code))]
mod win {
    use windows_sys::Win32::Foundation::GlobalFree;
    use windows_sys::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, RegisterClipboardFormatW, SetClipboardData};
    use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE};

    fn format() -> u32 {
        let name: Vec<u16> = "Standard MIDI File\0".encode_utf16().collect();
        // Safety: a string that ends in a zero.
        unsafe { RegisterClipboardFormatW(name.as_ptr()) }
    }

    pub fn put(file: &[u8]) -> Result<(), String> {
        // Safety: the block is as long as the file; the clipboard owns it once `SetClipboardData` took it.
        unsafe {
            let h = GlobalAlloc(GMEM_MOVEABLE, file.len());
            if h.is_null() {
                return Err("out of memory".into());
            }
            let p = GlobalLock(h) as *mut u8;
            if p.is_null() {
                GlobalFree(h);
                return Err("out of memory".into());
            }
            std::ptr::copy_nonoverlapping(file.as_ptr(), p, file.len());
            GlobalUnlock(h);
            if OpenClipboard(std::ptr::null_mut()) == 0 {
                GlobalFree(h);
                return Err("another program is using the clipboard".into());
            }
            EmptyClipboard();
            let done = !SetClipboardData(format(), h).is_null();
            CloseClipboard();
            if !done {
                GlobalFree(h);
                return Err("the clipboard refused it".into());
            }
        }
        Ok(())
    }

    pub fn get() -> Option<Vec<u8>> {
        // Safety: the block is read while it is locked and the clipboard open.
        unsafe {
            if OpenClipboard(std::ptr::null_mut()) == 0 {
                return None;
            }
            let h = GetClipboardData(format());
            let mut out = None;
            if !h.is_null() {
                let p = GlobalLock(h) as *const u8;
                if !p.is_null() {
                    out = Some(std::slice::from_raw_parts(p, GlobalSize(h)).to_vec());
                    GlobalUnlock(h);
                }
            }
            CloseClipboard();
            out
        }
    }
}

#[cfg(target_os = "macos")]
#[cfg_attr(test, allow(dead_code))]
mod mac {
    use objc2_app_kit::NSPasteboard;
    use objc2_foundation::{NSData, NSString};

    /// The system's type of a MIDI file.
    const MIDI_TYPE: &str = "public.midi-audio";

    pub fn put(file: &[u8]) -> Result<(), String> {
        let pb = NSPasteboard::generalPasteboard();
        pb.clearContents();
        let done = pb.setData_forType(Some(&NSData::with_bytes(file)), &NSString::from_str(MIDI_TYPE));
        if done { Ok(()) } else { Err("the pasteboard refused it".into()) }
    }

    pub fn get() -> Option<Vec<u8>> {
        NSPasteboard::generalPasteboard().dataForType(&NSString::from_str(MIDI_TYPE)).map(|d| d.to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::Key;
    use os_model::Note;

    #[test]
    fn notes_go_out_and_come_back() {
        let mut app = App::new(None);
        app.state.session.project = crate::locked::Locked::new(crate::projects::test_project());
        app.state.raise(crate::app::Win::PianoRoll);
        app.paste_from_midi_clipboard();
        assert_eq!(app.state.message.as_deref(), Some("The MIDI clipboard has no notes"));
        let ch = crate::piano::channel(&app.state).expect("a channel");
        let note = |position, key| Note { position, length: 48, key, velocity: 90, ..Note::step(ch, 0) };
        crate::piano::paste(&mut app.state, &[note(0, 60), note(96, 64), note(96, 67)], 0);
        app.copy_to_midi_clipboard();
        assert_eq!(app.state.message.as_deref(), Some("Copied 3 notes to the MIDI clipboard"));
        let before = crate::piano::notes(&app.state.session).len();
        app.shift = true;
        app.key(&Key::Character("V".into()), true, false);
        let notes = crate::piano::notes(&app.state.session);
        assert_eq!(notes.len(), before + 3, "{:?}", app.state.message);
        // The pasted notes are the selected ones.
        let sel = app.state.piano.selection(app.state.pattern(), Some(ch));
        let mut new: Vec<_> = sel.iter().map(|&i| notes[i]).map(|n| (n.position, n.key, n.length, n.velocity, n.channel)).collect();
        new.sort_unstable();
        let at = new[0].0;
        assert_eq!(new, [(at, 60, 48, 90, ch), (at + 96, 64, 48, 90, ch), (at + 96, 67, 48, 90, ch)]);
    }
}
