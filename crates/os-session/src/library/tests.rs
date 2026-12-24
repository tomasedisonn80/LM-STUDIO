// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

use super::*;

/// Every channel preset, demo and template names sounds that exist, and reads back from its file.
#[test]
fn projects_and_channel_presets_read_back() {
    let root = Path::new("/library").join(FOLDER);
    for (path, channel) in channel_presets(&root) {
        let back = os_flp::project::load(&os_flp::FlpFile::parse(&channel_file(channel.clone()).unwrap()).unwrap()).unwrap();
        assert_eq!(back.channels.len(), 1, "{}", path.display());
        assert_eq!(back.channels[0].plugin_state, channel.plugin_state, "{}", path.display());
    }
    let demos = songs::DEMOS.iter().map(|d| (d.name, (d.make)(&root)));
    let templates = songs::TEMPLATES.iter().map(|t| (t.name, (t.make)(&root)));
    for (name, project) in demos.chain(templates) {
        let bytes = project_file(project.clone(), Path::new("x.lemon")).unwrap();
        let back = os_flp::project::load(&os_flp::FlpFile::parse(&bytes).unwrap()).unwrap();
        assert_eq!(back.channels.len(), project.channels.len(), "{name}");
        assert_eq!(back.arrangements[0].clips.len(), project.arrangements[0].clips.len(), "{name}");
        for (a, b) in back.patterns.iter().zip(&project.patterns) {
            assert_eq!((a.notes.len(), &a.name), (b.notes.len(), &b.name), "{name}");
        }
        for (a, b) in back.mixer.iter().zip(&project.mixer) {
            assert_eq!(a.name, b.name, "{name}");
            for (x, y) in a.slots.iter().zip(b.slots.iter()) {
                assert_eq!(x.as_ref().map(|s| &s.name), y.as_ref().map(|s| &s.name), "{name}");
            }
        }
    }
}

/// A file is written whole or not at all, and one that is there stays when it must not be written over.
#[test]
fn files_are_written_whole() {
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path().join("a").join("b.txt");
    write(&at, b"one", true).unwrap();
    write(&at, b"two", false).unwrap();
    assert_eq!(std::fs::read(&at).unwrap(), b"one");
    write(&at, b"two", true).unwrap();
    assert_eq!(std::fs::read(&at).unwrap(), b"two");
    assert_eq!(std::fs::read_dir(at.parent().unwrap()).unwrap().count(), 1);
    assert!(!installed(dir.path()));
    std::fs::write(dir.path().join(MARKER), os_library::VERSION.to_string()).unwrap();
    assert!(installed(dir.path()));
}
