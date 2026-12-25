// Copyright (C) 2026 ItsAlphaNeon
// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The pages Lemon Studio opens in the default web browser (Lemon Studio's design): HELP's entries, the toolbar's Help
//! button, the About page's buttons and a plugin's Help. How Lemon Studio works is in the manual that comes with it
//! (`crate::manual`); setting up, solving problems and the project's own pages are on the website, with what the website
//! leaves out on GitHub: the releases (the site has no changelog of its own and links to them too), bug reports and
//! the source code. Diagnostics writes a report instead (`crate::diagnostics`).

pub const WEBSITE_URL: &str = "https://getlemonstudio.app/";
pub const HELP_INDEX_URL: &str = "https://getlemonstudio.app/wiki/";
pub const TROUBLESHOOTING_URL: &str = "https://getlemonstudio.app/wiki/reference/troubleshooting/";
pub const WHATS_NEW_URL: &str = "https://github.com/ItsAlphaNeon/Lemon-Studio/releases";
pub const REPORT_BUG_URL: &str = "https://github.com/ItsAlphaNeon/Lemon-Studio/issues/new/choose";
pub const SOURCE_CODE_URL: &str = "https://github.com/ItsAlphaNeon/Lemon-Studio";

/// HELP ▸ Tutorials ▸, as (entry, page): the manual's first song and the wiki's pages for starting out.
pub const TUTORIALS: [(&str, &str); 5] = [
    ("Start here", "https://getlemonstudio.app/wiki/getting-started/"),
    ("Set up your audio", "https://getlemonstudio.app/wiki/getting-started/audio-setup/"),
    ("A tour of the window", "https://getlemonstudio.app/wiki/getting-started/tour/"),
    ("Your first song", crate::manual::FIRST_SONG),
    ("Command-line rendering", "https://getlemonstudio.app/wiki/reference/command-line-rendering/"),
];

/// The manual's page about the built-in plugin `name`, or its list of plugins.
pub fn plugin_page(name: &str) -> String {
    crate::manual::plugin_address(name).unwrap_or_else(|| crate::manual::PLUGINS.into())
}

/// HELP ▸ Tutorials ▸'s entries.
pub fn tutorial_items() -> Vec<crate::playlist::PItem> {
    TUTORIALS.iter().map(|&(label, url)| crate::playlist::PItem::new(label, crate::playlist::Cmd::Web(url))).collect()
}

/// Opens `url` in the default web browser (tests: nothing).
pub fn open(url: &str) {
    if cfg!(test) {
        return;
    }
    #[cfg(windows)]
    let _ = std::process::Command::new("explorer").arg(url).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(url).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(url).spawn();
}

impl crate::app::App {
    /// Opens `url`, a web address or a page of the manual, in the default web browser, the hint bar saying so.
    pub fn open_web(&mut self, url: &str) {
        self.state.message = Some(match url.strip_prefix(crate::manual::SCHEME) {
            Some(page) => {
                // The tests only name the page.
                let ready = if cfg!(test) { Ok(String::new()) } else { crate::manual::ready(page) };
                match ready {
                    Ok(at) => {
                        open(&at);
                        os_lang::tr!("Opening the manual: {}", crate::manual::title(page).unwrap_or(page))
                    }
                    Err(e) => {
                        let text = os_lang::tr!("The manual could not be written: {}", e);
                        self.tell(crate::dialog::Kind::Warning, "Lemon Studio manual", vec![(text.clone(), false)]);
                        text
                    }
                }
            }
            None => {
                open(url);
                os_lang::tr!("Opening {}", url)
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use crate::views::menus::{item_at, works, HELP_ABOUT, HELP_MENU};

    /// HELP's entries that go online work and open their pages.
    #[test]
    fn help_entries_open_their_pages() {
        let mut app = crate::app::App::new(None);
        let at = |label: &str| (0..20).find(|&i| item_at(HELP_MENU, i).is_some_and(|it| it.label == label)).unwrap();
        for (label, url) in [
            ("Help index", "the manual: Lemon Studio manual"),
            ("Keyboard shortcuts", "the manual: Keyboard shortcuts"),
            ("Troubleshooting", super::TROUBLESHOOTING_URL),
            ("Report a bug", super::REPORT_BUG_URL),
            ("What's new", super::WHATS_NEW_URL),
            ("Lemon Studio website", super::WEBSITE_URL),
        ] {
            assert!(works(HELP_MENU, item_at(HELP_MENU, at(label)).unwrap()));
            app.menu_item(HELP_MENU, at(label));
            assert_eq!(app.state.message.as_deref(), Some(format!("Opening {url}").as_str()));
        }
    }

    /// Tutorials ▸ works: its submenu lists the pages for starting out, each opening its page.
    #[test]
    fn tutorials_open_their_pages() {
        use crate::views::menus::submenu;
        let mut app = crate::app::App::new(None);
        let at = (0..20).find(|&i| item_at(HELP_MENU, i).is_some_and(|it| it.label == "Tutorials")).unwrap();
        assert!(works(HELP_MENU, item_at(HELP_MENU, at).unwrap()));
        let items = submenu(HELP_MENU, "Tutorials").unwrap()(&app.state);
        let labels: Vec<&str> = items.iter().map(|i| i.label.as_ref()).collect();
        assert_eq!(labels, ["Start here", "Set up your audio", "A tour of the window", "Your first song", "Command-line rendering"]);
        crate::playlist::run(&mut app, items[0].cmd.clone());
        assert_eq!(app.state.message.as_deref(), Some(format!("Opening {}", super::TUTORIALS[0].1).as_str()));
    }

    /// About... opens the settings window on its About page, however it's reached.
    #[test]
    fn about_opens_the_about_page() {
        use crate::views::settings::{ABOUT, TABS};
        let mut app = crate::app::App::new(None);
        assert_eq!(TABS[ABOUT].0, "About");
        assert!(works(HELP_MENU, item_at(HELP_MENU, HELP_ABOUT).unwrap()));
        app.menu_item(HELP_MENU, HELP_ABOUT);
        assert!(app.state.settings.open);
        assert_eq!(app.state.settings.tab, ABOUT);
    }

    /// The About page's buttons open the project's pages.
    #[test]
    fn about_page_buttons_open_the_project_pages() {
        use crate::views::settings::{SAct, SOURCE_CODE, WEBSITE, WIKI};
        let mut app = crate::app::App::new(None);
        for (label, url) in [(WEBSITE, super::WEBSITE_URL), (WIKI, super::HELP_INDEX_URL), (SOURCE_CODE, super::SOURCE_CODE_URL)] {
            app.settings_act(SAct::Button(label));
            assert_eq!(app.state.message.as_deref(), Some(format!("Opening {url}").as_str()));
        }
    }

    /// Any other name gets the list of plugins (`crate::manual` has a page for every built-in one).
    #[test]
    fn plugins_have_their_pages() {
        assert_eq!(super::plugin_page(crate::container::CONTAINER), "manual:plugin-lemon-container");
        assert_eq!(super::plugin_page("Not a plugin"), crate::manual::PLUGINS);
    }
}
