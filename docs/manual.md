# The manual

Lemon Studio comes with its manual: F1 opens the page about the window or plugin in front, in the interface's language (English, Spanish,
French, German or Simplified Chinese). It is in our own words, and is built into the program from the files in `docs/manual`, so it needs no internet and fits the version.

| File | What it is |
|---|---|
| `pages/*.md` | One page per window or subject, and the first song |
| `plugins.md` | A section per built-in plugin |
| `controls.txt` | Every plugin's controls, written by the program. Do not edit it |
| `style.css` | How the pages look |
| `es`, `fr`, `de`, `zh-CN` | The same pages and `plugins.md` translated |

## Changing it

- **A page:** edit its file. A new page also needs its name in `PAGES` in `crates/os-app/src/manual.rs`, and in
  `of_window` there if F1 should open it.
- **A new plugin:** add a section to `plugins.md`. Its second line is `@ kind | FL Studio's plugin or - | yes, partly or
  no`; the last says whether that plugin's settings load from FL Studio projects. Then update the controls.
- **A plugin's controls changed:** run `OS_UPDATE_MANUAL=1 cargo test -p os-app --lib manual_controls` and commit
  `controls.txt`.

Pages are Markdown with headings, lists, `**bold**`, `*italics*`, code and `[links](page)`. Two things are our own:

- `{key:Undo}` shows the shortcut of an action as the person has set it. Where several windows have an action of that
  name, write `{key:Mixer/Solo}`. `{{keys:Mixer}}` on a line of its own is the table of all of that window's shortcuts.
- Bold is only for names seen on the screen, and menus are written `**FILE > Export audio...**`.

## Translations

A page changed in English needs the same change in the four language folders; a test compares names, shortcuts, links and
the number of headings, items and paragraphs. A translated `plugins.md` has no `@` line. Leave names in bold in English
there too: the program shows each as the interface has it in that language, so they always match the screen. The short
texts around the pages, kinds of plugin and controls come from the interface's catalogs (`docs/translations.md`).

## What the tests catch

`cargo test -p os-app --lib manual` fails when a plugin has no section, `controls.txt` differs from the plugins, a
shortcut, menu entry or page named does not exist, or a name in bold is nowhere in the source. It can not tell whether a
sentence is still true: read the page of a window when you change how the window works.

## How it opens

On Windows and macOS the pages are files in the user folder's `Manual`. On Linux, browsers installed as a Snap or Flatpak
can not read such folders, so the program hands the pages to the browser itself, on this computer only and while it runs.
