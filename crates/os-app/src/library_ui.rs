// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The starter library in the interface: its folder in the browser, and its making on the first launch
//! (`os_session::library`), which goes on behind the open window.

use std::path::PathBuf;
use std::sync::Mutex;

use crate::app::App;

/// How the making of the library ended, until a tick has taken it.
static ENDED: Mutex<Option<Result<(), String>>> = Mutex::new(None);

/// The library's folder, once it is there; in tests, the test thread's own when it set one (`tests::ROOT`).
pub fn root() -> Option<PathBuf> {
    #[cfg(test)]
    return tests::ROOT.with(|r| r.borrow().clone());
    #[cfg(not(test))]
    os_session::library::root()
}

/// Makes the library on the first launch, or after an update that changed it.
pub fn start(app: &mut App) {
    let started = os_session::library::install_in_background(|r| {
        *ENDED.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
        crate::wake_ui();
    });
    if started && app.state.message.is_none() {
        app.state.message = Some("Making the starter library: drums, loops, instruments and demo projects will be in the browser in a moment".into());
    }
}

/// Shows the library once it is made.
pub fn tick(app: &mut App) {
    let Some(r) = ENDED.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
    app.state.message = Some(match r {
        Ok(()) => "The starter library is ready: Browser > Starter library".into(),
        Err(e) => format!("The starter library could not be made: {e}"),
    });
    crate::browser::reset_cache(&mut app.state);
    app.invalidate();
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::views::browser::{rows, Item, STARTER_LIBRARY};

    thread_local! {
        pub static ROOT: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
    }

    /// The browser lists the library's folders and files, and a search finds them.
    #[test]
    fn the_browser_shows_the_library() {
        let dir = tempfile::tempdir().unwrap();
        let kicks = dir.path().join("Drums").join("Kicks");
        std::fs::create_dir_all(&kicks).unwrap();
        std::fs::write(kicks.join("Kick House.wav"), b"").unwrap();
        std::fs::write(dir.path().join("House Kit.oschannel"), b"").unwrap();
        let mut app = App::new(None);
        let root = format!("0:{STARTER_LIBRARY}");
        app.state.browser_open.insert(root.clone());
        assert!(!rows(&app.state).iter().any(|r| r.label.contains("Kit")), "no library, no rows");
        ROOT.with(|r| *r.borrow_mut() = Some(dir.path().to_path_buf()));
        crate::browser::reset_cache(&mut app.state);
        let all = rows(&app.state);
        assert!(all.iter().any(|r| r.label == "Drums" && r.depth == 1));
        assert!(all.iter().any(|r| r.label.starts_with("House Kit") && matches!(r.item, Item::Preset(_))));
        assert!(crate::browser::index_roots(&app.state).contains(&dir.path().to_path_buf()));
        ROOT.with(|r| *r.borrow_mut() = None);
    }
}
