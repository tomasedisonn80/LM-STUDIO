// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Linux: Lemon Studio in the applications menu (docs/installers.md). An AppImage is one file that installs nothing, so
//! at its first start it offers, once, to move itself to `~/Applications` and to write what a package would: its
//! desktop entry, its icon and the types of the project files, all for this user only. Updates replace the AppImage at
//! the same path, so the entry, and a pin to it, stays right.
//!
//! `--add-to-menu` and `--remove-from-menu` do the same without a window; removing leaves the AppImage where it is.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// In the settings file once the offer was answered, whatever the answer.
const ASKED_KEY: &str = "applications_menu_asked";
const ENTRY: &str = include_str!("../assets/lemonstudio.desktop");
const ID: &str = if crate::version::NIGHTLY { "lemonstudio-nightly" } else { "lemonstudio" };
const ICON: &[u8] = include_bytes!("../assets/lemonstudio.png");
const NIGHTLY_ICON: &[u8] = include_bytes!("../assets/lemonstudio-nightly.png");
/// The project files' types: the ones the desktop entry names.
const TYPES: &str = include_str!("../assets/lemonstudio-mime.xml");

/// Where this run moved its AppImage: `APPIMAGE` still names the old place.
static MOVED: OnceLock<PathBuf> = OnceLock::new();

/// The AppImage this program runs from.
pub fn appimage() -> Option<PathBuf> {
    MOVED.get().cloned().or_else(|| std::env::var_os("APPIMAGE").map(PathBuf::from)).filter(|p| p.is_absolute())
}

/// The user's folders the pieces go to.
struct Folders {
    applications: PathBuf,
    data: PathBuf,
}

impl Folders {
    fn of_user() -> Option<Folders> {
        let dir = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute());
        let home = dir("HOME")?;
        Some(Folders { applications: home.join("Applications"), data: dir("XDG_DATA_HOME").unwrap_or_else(|| home.join(".local/share")) })
    }

    fn entry(&self) -> PathBuf {
        self.data.join(format!("applications/{ID}.desktop"))
    }

    fn icon(&self) -> PathBuf {
        self.data.join(format!("icons/hicolor/256x256/apps/{ID}.png"))
    }

    /// One for each channel, so that removing a nightly leaves Lemon Studio's.
    fn types(&self) -> PathBuf {
        self.data.join(format!("mime/packages/{ID}.xml"))
    }

    /// Tells the desktop of the change; one without these programs finds it by itself, or at the next login.
    fn announce(&self) {
        for (program, dir) in [("update-desktop-database", "applications"), ("update-mime-database", "mime")] {
            let _ = std::process::Command::new(program).arg(self.data.join(dir)).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
        }
    }
}

/// The desktop entry that starts `program`.
fn entry(program: &Path) -> String {
    // An Exec argument in quotes; `%` starts a field code.
    let mut quoted = String::from("\"");
    for c in program.to_string_lossy().chars() {
        match c {
            // The key file's own escaping comes on top of the quoting.
            '"' | '`' | '$' => quoted.extend(["\\\\", c.encode_utf8(&mut [0; 4])]),
            '\\' => quoted.push_str("\\\\\\\\"),
            '%' => quoted.push_str("%%"),
            c => quoted.push(c),
        }
    }
    quoted.push('"');
    let mut out = String::new();
    for line in ENTRY.lines() {
        match line.split_once('=').map(|(k, _)| k) {
            Some("Exec") => out.push_str(&format!("Exec={quoted} %f")),
            Some("Name") => out.push_str(&format!("Name={}", crate::version::NAME)),
            Some("Icon") => out.push_str(&format!("Icon={ID}")),
            Some("StartupWMClass") => out.push_str(&format!("StartupWMClass={ID}")),
            _ => out.push_str(line),
        }
        out.push('\n');
    }
    out
}

/// Moves a file, to another disk too.
fn move_file(from: &Path, to: &Path) -> io::Result<()> {
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    let part = to.with_extension(format!("{}.part", std::process::id()));
    std::fs::copy(from, &part).and_then(|_| std::fs::rename(&part, to)).inspect_err(|_| {
        let _ = std::fs::remove_file(&part);
    })?;
    // The copy is in place: an original that can't be deleted (a read-only disk) is only left over.
    let _ = std::fs::remove_file(from);
    Ok(())
}

fn put(path: &Path, bytes: &[u8]) -> io::Result<()> {
    std::fs::create_dir_all(path.parent().expect("a file in a folder"))?;
    std::fs::write(path, bytes)
}

fn add(appimage: &Path, to: &Folders) -> io::Result<PathBuf> {
    let name = appimage.file_name().ok_or_else(|| io::Error::other("the AppImage has no name"))?;
    let program = to.applications.join(name);
    if program != appimage {
        std::fs::create_dir_all(&to.applications)?;
        move_file(appimage, &program)?;
    }
    put(&to.icon(), if crate::version::NIGHTLY { NIGHTLY_ICON } else { ICON })?;
    put(&to.types(), TYPES.as_bytes())?;
    put(&to.entry(), entry(&program).as_bytes())?;
    Ok(program)
}

/// Moves the AppImage to `~/Applications` and puts it into the applications menu; its new place.
pub fn add_to_menu() -> Result<PathBuf, String> {
    let appimage = appimage().ok_or("This copy of Lemon Studio is not running from its AppImage.")?;
    let to = Folders::of_user().ok_or("There is no home folder.")?;
    let program = add(&appimage, &to).map_err(|e| e.to_string())?;
    let _ = MOVED.set(program.clone());
    to.announce();
    Ok(program)
}

/// Takes the entry, the icon and the file types out again.
pub fn remove_from_menu() -> Result<(), String> {
    let from = Folders::of_user().ok_or("There is no home folder.")?;
    for f in [from.entry(), from.icon(), from.types()] {
        match std::fs::remove_file(&f) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(format!("{}: {e}", f.display())),
            _ => {}
        }
    }
    from.announce();
    Ok(())
}

/// Whether to offer it: not to an AppImage that is in `~/Applications` already, nor where AppImageLauncher or Gear
/// Lever (which keeps its AppImages in `~/AppImages`) looks after it.
fn wanted(appimage: &Path, to: &Folders, launcher: bool) -> bool {
    let dir = appimage.parent();
    !launcher && dir != Some(&to.applications) && !dir.is_some_and(|d| d.file_name().is_some_and(|n| n == "AppImages")) && !to.entry().exists()
}

impl crate::app::App {
    /// At start: the offer, until it is answered once.
    pub fn offer_menu_entry(&mut self) {
        use crate::dialog::{spans, Answer, Kind, Msg, Then};
        let (Some(appimage), Some(to)) = (appimage(), Folders::of_user()) else { return };
        let launcher = Path::new("/usr/bin/AppImageLauncher").exists();
        if self.modal_open() || crate::settings_file::get(ASKED_KEY).is_some() || !wanted(&appimage, &to, launcher) {
            return;
        }
        let text = os_lang::tr!("Add {} to your applications menu? This moves it to {}, where it keeps updating itself.", crate::version::NAME, to.applications.display());
        self.show_msg(Msg::new(Kind::Info, "Applications menu", spans(&[&text]), &[Answer::Yes, Answer::No], Then::MenuEntry).labelled(&["Add to the menu", "Not now"]));
    }

    /// The offer was answered.
    pub fn menu_entry_answer(&mut self, answer: crate::dialog::Answer) {
        use crate::dialog::{spans, Answer, Kind, Msg, Then};
        crate::settings_file::write(ASKED_KEY, "1");
        if answer != Answer::Yes {
            return self.offer_other_daws();
        }
        match add_to_menu() {
            Ok(p) => self.state.message = Some(os_lang::tr!("{} is in your applications menu, and its file is now {}", crate::version::NAME, p.display())),
            Err(e) => return self.show_msg(Msg::new(Kind::Error, "Applications menu", spans(&[&e]), &[Answer::Ok], Then::Nothing)),
        }
        self.offer_other_daws();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_appimage_moves_in_and_its_entry_starts_it() {
        let d = tempfile::tempdir().unwrap();
        let to = Folders { applications: d.path().join("Applications"), data: d.path().join("share") };
        let old = d.path().join("Downloads/LemonStudio.AppImage");
        put(&old, b"program").unwrap();
        assert!(wanted(&old, &to, false) && !wanted(&old, &to, true));
        let new = add(&old, &to).unwrap();
        assert_eq!(new, to.applications.join("LemonStudio.AppImage"));
        assert!(!old.exists());
        assert_eq!(std::fs::read(&new).unwrap(), b"program");
        let written = std::fs::read_to_string(to.entry()).unwrap();
        assert!(written.contains(&format!("\nExec=\"{}\" %f\n", new.display())), "{written}");
        assert!(written.contains("\nMimeType="), "{written}");
        assert!(to.icon().exists() && to.types().exists());
        assert!(!wanted(&new, &to, false), "it is where it belongs");
        // Again (a repair): the AppImage stays.
        assert_eq!(add(&new, &to).unwrap(), new);
        assert!(new.exists());
    }

    #[test]
    fn an_odd_path_is_quoted() {
        let e = entry(Path::new("/home/a b/100%/$x/L.AppImage"));
        assert!(e.contains(r#"Exec="/home/a b/100%%/\\$x/L.AppImage" %f"#), "{e}");
    }
}
