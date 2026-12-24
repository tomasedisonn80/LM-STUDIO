// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! A real plugin file hosted by a session, moved into a process of its own and back, as "Make bridged" does.
//! `OS_PLUGIN_BRIDGE=<a built lemonstudio> OS_BRIDGE_PLUGIN=<a CLAP effect for this machine>`; without them it does
//! nothing.
#![cfg(target_os = "linux")]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use os_session::plugin_db::{Cache, FileScan, Prefs, Record, Status};
use os_session::plugins::{fx_key, load_file, sweep_retired, Plugins};

/// The processes this one started that still run, whichever of its threads did.
fn children() -> usize {
    let tasks = std::fs::read_dir("/proc/self/task").unwrap();
    tasks.flatten().map(|t| std::fs::read_to_string(t.path().join("children")).unwrap_or_default().split_whitespace().count()).sum()
}

#[test]
fn an_effect_moves_out_and_back_with_its_settings() {
    let (Some(_), Some(path)) = (std::env::var_os("OS_PLUGIN_BRIDGE"), std::env::var_os("OS_BRIDGE_PLUGIN").map(PathBuf::from)) else { return };
    let format = os_host::Format::Clap;
    let plugins: Vec<Record> = load_file(&path, format).unwrap().plugins().iter().map(Record::of).collect();
    let file = FileScan { path: path.to_string_lossy().into_owned(), format: format.as_str().into(), size: 1, modified: 1, status: Status::Ok, error: String::new(), plugins };
    let mut p = Plugins::default();
    p.merge(&Cache { files: vec![file], ..Cache::default() });
    p.set_rate(48000);
    let uid = p.effects[0].desc.uid();
    let key = fx_key(1, 0);
    p.create_effect(1, 0, 0, None).unwrap();
    assert_eq!(children(), 0, "plugins run in this process at first");
    let id = {
        let mut x = p.hosted[&key].plugin.lock().unwrap();
        let id = x.param_info(0).unwrap().id;
        x.set_param(id, 0.25);
        id
    };
    let project = os_model::Project::default();
    let mut prefs = Prefs::default();
    for (bridged, processes) in [(true, 1), (false, 0), (true, 1)] {
        prefs.toggle_bridged(&uid);
        assert_eq!(prefs.is_bridged(&uid), bridged);
        os_session::plugin_bridge::configure(&prefs);
        assert_eq!(p.remake(&project, &uid), Ok(1));
        let value = p.hosted[&key].plugin.lock().unwrap().param_value(id).unwrap();
        assert!((value - 0.25).abs() < 0.01, "the setting came along: {value}");
        let end = Instant::now() + Duration::from_secs(5);
        while children() != processes && Instant::now() < end {
            sweep_retired();
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(children(), processes);
    }
    // Its process is ended from outside: the instance says so, and made again it has the setting still.
    let mine: Vec<String> = std::fs::read_dir("/proc/self/task").unwrap().flatten().flat_map(|t| std::fs::read_to_string(t.path().join("children")).unwrap_or_default().split_whitespace().map(String::from).collect::<Vec<_>>()).collect();
    assert!(std::process::Command::new("kill").arg("-9").args(&mine).status().unwrap().success());
    let end = Instant::now() + Duration::from_secs(5);
    while p.hosted[&key].plugin.lock().unwrap().stopped().is_none() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(p.hosted[&key].plugin.lock().unwrap().stopped().is_some());
    assert_eq!(p.remake(&project, &uid), Ok(1));
    let x = p.hosted[&key].plugin.lock().unwrap();
    assert_eq!(x.stopped(), None);
    assert!((x.param_value(id).unwrap() - 0.25).abs() < 0.01);
}
