// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! macOS: an app opened from its disk image or from where it was downloaded can't update itself (macOS runs it from a
//! read-only copy), so at such a start Lemon Studio offers to move itself to the Applications folder
//! (docs/installers.md).

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::app::App;
use crate::dialog::{spans, Answer, Kind, Msg, Next, Then};

const TITLE: &str = "Applications folder";

/// The `.app` this program runs from.
fn bundle() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    exe.ancestors().find(|p| p.extension().is_some_and(|x| x == "app")).map(Path::to_path_buf)
}

/// Whether an app there is one that was never put anywhere: on a disk image, in macOS's read-only copy, in Downloads.
pub(crate) fn misplaced(app: &Path) -> bool {
    let s = app.to_string_lossy();
    s.starts_with("/Volumes/") || s.contains("/AppTranslocation/") || app.parent().is_some_and(|d| d.ends_with("Downloads"))
}

fn done(cmd: &mut Command) -> bool {
    cmd.output().is_ok_and(|o| o.status.success())
}

/// Copies `app` into `dir`, in place of an older one of its name.
fn copy_into(app: &Path, dir: &Path) -> Result<PathBuf, String> {
    let name = app.file_name().ok_or("the app has no name")?.to_string_lossy().into_owned();
    let (to, new) = (dir.join(&name), dir.join(format!(".{name}.new")));
    let failed = |what: &str| format!("{what} {} failed", to.display());
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let _ = std::fs::remove_dir_all(&new);
    if !done(Command::new("ditto").arg(app).arg(&new)) {
        let _ = std::fs::remove_dir_all(&new);
        return Err(failed("Copying to"));
    }
    // The user has let macOS open this very app: the copy needn't ask again.
    done(Command::new("xattr").args(["-dr", "com.apple.quarantine"]).arg(&new));
    if to.exists() {
        // To the Trash, not deleted: it may be a version the user wants back.
        let script = format!("tell application \"Finder\" to delete POSIX file {:?}", to.to_string_lossy());
        if !done(Command::new("osascript").args(["-e", &script])) {
            let _ = std::fs::remove_dir_all(&new);
            return Err(failed("Replacing"));
        }
    }
    std::fs::rename(&new, &to).map_err(|e| format!("{}: {e}", to.display()))?;
    Ok(to)
}

impl App {
    /// At start: the offer. It comes each time, as the app stays unable to update itself until it is moved.
    pub fn offer_move(&mut self) {
        if self.modal_open() || !bundle().is_some_and(|b| misplaced(&b)) {
            return;
        }
        let text = os_lang::tr!("Move {} to the Applications folder? Where it is now, it can't update itself.", crate::version::NAME);
        self.show_msg(Msg::new(Kind::Info, TITLE, spans(&[&text]), &[Answer::Yes, Answer::No], Then::MoveApp).labelled(&["Move and reopen", "Not now"]));
    }

    /// The offer was answered.
    pub fn move_app_answer(&mut self, answer: Answer) {
        let Some(app) = bundle().filter(|_| answer == Answer::Yes) else { return };
        let home = std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Applications"));
        // The user's own folder where the shared one needs an administrator.
        let moved = copy_into(&app, Path::new("/Applications")).or_else(|e| home.map_or(Err(e), |h| copy_into(&app, &h)));
        match moved {
            Ok(to) => {
                // Opened once this one has closed, so that both don't hold the audio device.
                let wait = format!("while kill -0 {} 2>/dev/null; do sleep 0.2; done; open \"$0\"", std::process::id());
                let _ = Command::new("/bin/sh").arg("-c").arg(wait).arg(&to).spawn();
                self.ask_discard("moving", Next::Close);
            }
            Err(e) => self.show_msg(Msg::new(Kind::Error, TITLE, spans(&[&e]), &[Answer::Ok], Then::Nothing)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apps_that_were_never_put_anywhere() {
        for p in ["/Volumes/Lemon Studio/Lemon Studio.app", "/private/var/folders/x/T/AppTranslocation/1-2/d/Lemon Studio.app", "/Users/a/Downloads/Lemon Studio.app"] {
            assert!(misplaced(Path::new(p)), "{p}");
        }
        for p in ["/Applications/Lemon Studio.app", "/Users/a/Applications/Lemon Studio.app", "/Users/a/code/target/bundled/Lemon Studio.app"] {
            assert!(!misplaced(Path::new(p)), "{p}");
        }
    }
}
