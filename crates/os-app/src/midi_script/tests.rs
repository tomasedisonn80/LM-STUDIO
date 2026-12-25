// Copyright (C) 2026 tomasedisonn80
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

use std::path::PathBuf;
use std::sync::atomic::AtomicU32;

use super::*;
use crate::midi_in::InPort;

/// A script file that goes with the test.
struct File(PathBuf);

impl File {
    fn new(source: &str) -> File {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("lemon-scripts-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("device_test.py"), source).unwrap();
        File(dir)
    }

    fn key(&self) -> String {
        format!("{}{}", library::FILE, self.0.join("device_test.py").display())
    }
}

impl Drop for File {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Two controllers with an output each, and a keyboard.
fn rig() -> App {
    let mut app = App::new(None);
    app.state.session.settings = crate::settings_file::SettingsStore::memory();
    Switch::Remote.set(&app.state.session.settings, true);
    Switch::Output.set(&app.state.session.settings, true);
    app.state.midi.inputs = ["Pads", "Faders", "Keyboard"].map(|n| InPort { name: n.into(), open: true, failed: false }).to_vec();
    app.state.midi.outputs = vec!["Pads".into(), "Faders".into()];
    app
}

#[track_caller]
fn wait(app: &mut App, ready: impl Fn(&App) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !ready(app) {
        assert!(Instant::now() < deadline, "{:?} {:?}", app.state.message, lines(app));
        tick(app);
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn lines(app: &App) -> Vec<String> {
    app.state.script_output.page(400).map(String::from).collect()
}

fn printed(app: &App, text: &str) -> bool {
    lines(app).iter().any(|l| l.contains(text))
}

fn quiet(app: &App, input: &str) -> bool {
    app.midi_script.device(input).is_some_and(|d| d.callbacks.is_some() && d.running.is_none() && d.waiting() == 0 && d.refresh == 0)
}

#[track_caller]
fn load(app: &mut App, input: &str, key: &str) {
    choose(app, input, key);
    wait(app, |app| quiet(app, input) || app.midi_script.failed.contains(input));
    assert!(!app.midi_script.failed.contains(input), "{key}: {:?}", lines(app));
}

fn midi(app: &mut App, input: &str, bytes: [u8; 3]) {
    let ev = Ev { dev: Arc::from(input), msg: midi_in::parse(&bytes).unwrap(), at: Instant::now() };
    app.midi_events(vec![ev]);
}

/// Sends the message and waits until the script is done with it.
#[track_caller]
fn play(app: &mut App, input: &str, bytes: [u8; 3]) {
    midi(app, input, bytes);
    wait(app, |app| quiet(app, input));
}

fn sent(app: &App, input: &str) -> Vec<Vec<u8>> {
    app.midi_script.sent.take().into_iter().filter(|s| s.0 == input).map(|s| s.1).collect()
}

/// Runs `code` in a script and returns what it prints.
#[track_caller]
fn python(app: &mut App, code: &str) -> Vec<String> {
    let body: String = code.lines().map(|l| format!("    {l}\n")).collect();
    let modules = "transport, mixer, channels, patterns, playlist, arrangement, ui, device, plugins, general, midi";
    let file = File::new(&format!("import {modules}\ndef OnNoteOn(event):\n    event.handled = True\n{body}    print('the end')\n"));
    load(app, "Pads", &file.key());
    let before = lines(app).len();
    midi(app, "Pads", [0x90, 1, 1]);
    wait(app, |app| quiet(app, "Pads"));
    let out = lines(app).split_off(before);
    assert!(out.iter().any(|l| l.contains("the end")), "{out:?}");
    out
}

/// The parameters and result type of an `API` line.
fn signature(line: &str) -> (&str, Vec<&str>, &str) {
    let (name, rest) = line.split_once('(').unwrap();
    let (params, result) = rest.rsplit_once(") -> ").unwrap();
    (name, params.split(',').map(str::trim).filter(|p| !p.is_empty()).collect(), result.trim())
}

#[test]
fn every_documented_function_is_there_and_returns_its_type() {
    let mut app = rig();
    let file = File::new("def OnNoteOn(event):\n    pass\n");
    load(&mut app, "Pads", &file.key());
    let mut wrong = Vec::new();
    let mut count = 0;
    for line in os_script::API.lines().filter(|l| !l.trim().is_empty() && !l.starts_with('#')) {
        count += 1;
        let (name, params, result) = signature(line);
        let i = app.midi_script.devices.iter().position(|s| s.input == "Pads").unwrap();
        let mut d = app.midi_script.devices[i].device.take().unwrap();
        let mut args = vec![Value::Int(1); params.len()];
        // What each parameter takes is told by its errors.
        let answer = loop {
            let answer = api::call(&mut app, &mut d, name, &args);
            let Err(e) = &answer else { break answer };
            let n = e.strip_prefix("Argument ").and_then(|e| e.split(' ').next()?.parse::<usize>().ok());
            match n {
                Some(n) if e.contains("string") && args[n - 1] == Value::Int(1) => args[n - 1] = Value::Str("1".into()),
                _ => break answer,
            }
        };
        app.midi_script.devices[i].device = Some(d);
        match answer {
            Err(e) if e.contains("does not have this function") || e.contains("Missing argument") => wrong.push(format!("{name}: {e}")),
            Err(_) => {}
            Ok(v) => {
                let fits = match result {
                    "None" => v == Value::None,
                    "int" => matches!(v, Value::Int(_) | Value::Bool(_)),
                    "bool" => matches!(v, Value::Bool(_) | Value::Int(_)),
                    "float" => matches!(v, Value::Float(_) | Value::Int(_)),
                    "str" => matches!(v, Value::Str(_)),
                    "bytes" => matches!(v, Value::Bytes(_)),
                    _ => true,
                };
                if !fits {
                    wrong.push(format!("{name}: {v:?} for {result}"));
                }
            }
        }
    }
    assert!(count > 390);
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn a_script_keeps_its_state_and_consumes_what_it_handles() {
    let file = File::new(
        "import channels\ncount = 0\ndef OnMidiMsg(event):\n    global count\n    count += 1\n    event.handled = event.data1 == 57\n    print('seen', count, channels.channelCount())\n",
    );
    let mut app = rig();
    load(&mut app, "Pads", &file.key());
    play(&mut app, "Pads", [0x90, 57, 91]);
    assert!(app.state.session.midi_play.held.is_empty(), "handled: not played");
    play(&mut app, "Pads", [0x90, 58, 91]);
    assert_eq!(app.state.session.midi_play.held.len(), 1, "not handled: played");
    play(&mut app, "Pads", [0x80, 58, 0]);
    assert!(app.state.session.midi_play.held.is_empty());
    assert!(printed(&app, "seen 3"), "{:?}", lines(&app));
    midi(&mut app, "Keyboard", [0x90, 57, 91]);
    assert_eq!(app.state.session.midi_play.held.len(), 1, "another device's messages are its own");
}

#[test]
fn a_script_can_change_a_message_before_it_plays() {
    let file = File::new("def OnMidiMsg(event):\n    if event.data1 < 100:\n        event.data1 += 12\n");
    let mut app = rig();
    load(&mut app, "Pads", &file.key());
    play(&mut app, "Pads", [0x90, 50, 91]);
    let held = format!("{:?}", app.state.session.midi_play.held);
    assert!(held.contains("62"), "{held}");
}

#[test]
fn several_devices_run_at_once_and_reach_each_other() {
    let script = |name: &str, more: &str| {
        File::new(&format!(
            "# name={name}\nimport device\ndef OnInit():\n    print('{name} up')\ndef OnNoteOn(event):\n    event.handled = True\n    device.midiOutMsg(0x90, 0, event.note, 5)\n{more}"
        ))
    };
    let (pads, faders) = (script("One", ""), script("Two", ""));
    let mut app = rig();
    load(&mut app, "Pads", &pads.key());
    load(&mut app, "Faders", &faders.key());
    assert_eq!((app.midi_script.name("Pads"), app.midi_script.name("Faders")), (Some("One"), Some("Two")));
    app.midi_script.sent.take();
    midi(&mut app, "Pads", [0x90, 10, 1]);
    midi(&mut app, "Faders", [0x90, 20, 1]);
    wait(&mut app, |app| quiet(app, "Pads") && quiet(app, "Faders"));
    let mut all = app.midi_script.sent.take();
    all.sort();
    assert_eq!(all, [("Faders".to_string(), vec![0x90, 20, 5]), ("Pads".to_string(), vec![0x90, 10, 5])]);
    choose(&mut app, "Pads", "");
    tick(&mut app);
    assert_eq!((app.midi_script.name("Pads"), app.midi_script.name("Faders")), (None, Some("Two")));
}

#[test]
fn a_script_gets_what_another_dispatches() {
    let to = File::new("# receiveFrom=Sender\ndef OnMidiMsg(event):\n    event.handled = True\n    print('received', event.data1)\n");
    let from = File::new(
        "# name=Sender\nimport device\ndef OnNoteOn(event):\n    event.handled = True\n    print('receivers', device.dispatchReceiverCount())\n    device.dispatch(0, 0x90 | 77 << 8 | 1 << 16)\n",
    );
    let mut app = rig();
    load(&mut app, "Faders", &to.key());
    load(&mut app, "Pads", &from.key());
    play(&mut app, "Pads", [0x90, 10, 1]);
    wait(&mut app, |app| printed(app, "received 77"));
    assert!(printed(&app, "receivers 1"));
}

#[test]
fn system_exclusive_messages_go_both_ways() {
    let file = File::new(
        "import device\ndef OnSysEx(event):\n    event.handled = True\n    print('sysex', event.sysex.hex())\n    device.midiOutSysex(bytes([0xF0, 1, 2, 0xF7]))\n",
    );
    let mut app = rig();
    load(&mut app, "Pads", &file.key());
    app.midi_script.sent.take();
    app.state.session.midi.arrive_sysex("Pads", &[0xf0, 0x7f, 1, 0xf7]);
    wait(&mut app, |app| printed(app, "sysex f07f01f7") && quiet(app, "Pads"));
    assert_eq!(sent(&app, "Pads"), [vec![0xf0, 1, 2, 0xf7]]);
}

#[test]
fn errors_are_shown_and_only_a_script_that_cannot_load_stops() {
    let file = File::new("def OnMidiMsg(event):\n    if event.data1 == 1:\n        raise ValueError('controller boom')\n    event.handled = True\n");
    let mut app = rig();
    load(&mut app, "Pads", &file.key());
    play(&mut app, "Pads", [0x90, 1, 1]);
    assert!(printed(&app, "controller boom"));
    assert_eq!(app.state.session.midi_play.held.len(), 1, "the message plays");
    play(&mut app, "Pads", [0x90, 2, 1]);
    assert_eq!(app.state.session.midi_play.held.len(), 1, "the script goes on");

    let broken = File::new("import mixer\nmixer.nothing()\n");
    choose(&mut app, "Faders", &broken.key());
    wait(&mut app, |app| app.midi_script.failed.contains("Faders"));
    assert!(app.midi_script.device("Faders").is_none());
    midi(&mut app, "Faders", [0x90, 40, 1]);
    assert_eq!(app.state.session.midi_play.held.len(), 2, "its device plays as any other");
}

#[test]
fn an_endless_script_holds_up_neither_the_window_nor_the_others() {
    let file = File::new("def OnMidiMsg(event):\n    while True:\n        pass\n");
    let other = File::new("def OnMidiMsg(event):\n    event.handled = True\n    print('alive')\n");
    let mut app = rig();
    load(&mut app, "Pads", &file.key());
    load(&mut app, "Faders", &other.key());
    midi(&mut app, "Pads", [0x90, 1, 1]);
    let start = Instant::now();
    tick(&mut app);
    assert!(start.elapsed() < Duration::from_secs(1));
    play(&mut app, "Faders", [0x90, 1, 1]);
    assert!(printed(&app, "alive"));
    choose(&mut app, "Pads", "");
    assert_eq!(app.state.session.midi_play.held.len(), 1, "its message plays after all");
}

#[test]
fn remote_control_off_ends_the_scripts_and_the_choice_stays() {
    let file = File::new("def OnDeInit():\n    print('bye')\ndef OnMidiMsg(event):\n    pass\n");
    let mut app = rig();
    load(&mut app, "Pads", &file.key());
    disable(&mut app);
    Switch::Remote.set(&app.state.session.settings, false);
    tick(&mut app);
    assert!(app.midi_script.devices.is_empty());
    assert!(printed(&app, "bye"));
    Switch::Remote.set(&app.state.session.settings, true);
    wait(&mut app, |app| quiet(app, "Pads"));
}

#[test]
fn functions_act_on_the_project_at_once() {
    let mut app = rig();
    let out = python(
        &mut app,
        "mixer.setTrackVolume(3, 0.5)\nprint('volume', round(mixer.getTrackVolume(3), 3))\n\
         mixer.setTrackName(3, 'Bass')\nprint('name', mixer.getTrackName(3))\n\
         mixer.setTrackColor(3, 0x102030)\nprint('color', hex(mixer.getTrackColor(3) & 0xffffff))\n\
         mixer.muteTrack(3)\nprint('muted', bool(mixer.isTrackMuted(3)))\n\
         channels.setGridBit(0, 4, 1)\nprint('bit', channels.getGridBit(0, 4), channels.getGridBit(0, 5))\n\
         channels.setChannelPan(0, -0.5)\nprint('pan', round(channels.getChannelPan(0), 2))\n\
         patterns.setPatternName(1, 'Verse')\nprint('pattern', patterns.getPatternName(1))\n\
         playlist.setTrackName(2, 'Drums')\nprint('track', playlist.getTrackName(2))\n\
         transport.setLoopMode()\nprint('mode', transport.getLoopMode())\n\
         mixer.setCurrentTempo(150)\nprint('tempo', mixer.getCurrentTempo())",
    );
    for want in [
        "volume 0.5", "name Bass", "color 0x102030", "muted True", "bit 1 0", "pan -0.5", "pattern Verse", "track Drums", "mode ", "tempo 150",
    ] {
        assert!(out.iter().any(|l| l.contains(want)), "{want}: {out:?}");
    }
}

#[test]
fn undo_takes_a_scripts_edit_back() {
    let mut app = rig();
    let out = python(
        &mut app,
        "before = mixer.getTrackName(2)\nmixer.setTrackName(2, 'Lead')\npos = general.getUndoHistoryPos()\n\
         general.undoUp()\nprint('undone', mixer.getTrackName(2) == before, general.getUndoHistoryPos() - pos)\n\
         general.undoDown()\nprint('redone', mixer.getTrackName(2), general.getUndoHistoryPos() - pos)",
    );
    assert!(out.iter().any(|l| l.contains("undone True 1")), "{out:?}");
    assert!(out.iter().any(|l| l.contains("redone Lead 0")), "{out:?}");
}

#[test]
fn a_change_in_the_window_refreshes_the_scripts() {
    let file = File::new("import midi\ndef OnRefresh(flags):\n    print('refresh', flags)\n");
    let mut app = rig();
    load(&mut app, "Pads", &file.key());
    let count = |app: &App| lines(app).iter().filter(|l| l.contains("refresh ")).count();
    wait(&mut app, |app| count(app) > 0);
    // What the first look finds is not a change.
    for _ in 0..100 {
        tick(&mut app);
        std::thread::sleep(Duration::from_millis(1));
    }
    let before = count(&app);
    crate::mixer::select(&mut app.state, 4, false);
    wait(&mut app, |app| count(app) > before);
}

#[test]
fn the_bundled_scripts_load_and_take_messages() {
    for kind in library::all().into_iter().filter(|k| k.key.starts_with(library::BUNDLED)) {
        let mut app = rig();
        load(&mut app, "Pads", &kind.key);
        // Every controller and note, pressed and released, with the lights it answers.
        for n in 0..128 {
            for bytes in [[0xb0, n, 65], [0xb0, n, 0], [0x90, n, 100], [0x80, n, 0]] {
                midi(&mut app, "Pads", bytes);
            }
            wait(&mut app, |app| quiet(app, "Pads"));
        }
        choose(&mut app, "Pads", "");
        let errors: Vec<String> = lines(&app).into_iter().filter(|l| l.contains("Error") || l.contains("Traceback")).collect();
        assert!(errors.is_empty(), "{}: {:?}", kind.name, lines(&app));
    }
}

#[test]
fn pad_scripts_edit_the_steps_and_light_them() {
    for (id, pad, on) in [("akai_apc_mini", 56, 1), ("launchpad_mini", 81, 21)] {
        let mut app = rig();
        load(&mut app, "Pads", &format!("{}{id}", library::BUNDLED));
        app.midi_script.sent.take();
        play(&mut app, "Pads", [0x90, pad, 100]);
        assert_eq!(python_steps(&app), [0], "{id}");
        let want = vec![0x90, pad, on];
        wait(&mut app, |app| app.midi_script.sent.borrow().iter().any(|s| s.1 == want));
    }
}

/// The steps of the first channel in the pattern.
fn python_steps(app: &App) -> Vec<u32> {
    let mut steps: Vec<u32> = app.state.session.project.patterns.iter().flat_map(|p| &p.notes).map(|n| n.position / 24).collect();
    steps.sort_unstable();
    steps
}

#[test]
fn mixer_scripts_move_faders() {
    for (id, bytes) in [("korg_nanokontrol2", [0xb0, 1, 0]), ("mackie_control", [0xe1, 0, 0]), ("generic_controls", [0xb1, 7, 0])] {
        let mut app = rig();
        load(&mut app, "Faders", &format!("{}{id}", library::BUNDLED));
        // From the top down, past where the fader is, for scripts that pick up.
        play(&mut app, "Faders", [bytes[0], bytes[1], 127]);
        play(&mut app, "Faders", bytes);
        assert_eq!(app.state.knob(crate::knobs::KnobId::MixVol(2)), 0.0, "{id}");
    }
}

#[test]
fn the_type_is_chosen_in_the_settings() {
    use crate::app::Action;
    use crate::views::{midi_page::MAct, settings};
    let mut app = rig();
    // Opening the page reads the system's devices.
    let inputs = app.state.midi.inputs.clone();
    app.open_settings(settings::MIDI);
    app.state.midi.inputs = inputs;
    app.state.midi.input = 0;
    let mut canvas = os_ui::Canvas::new(1280, 880, 1.0).unwrap();
    app.paint(&mut canvas, None);
    let combo = |a: &Action| matches!(a, Action::Settings(settings::SAct::Midi(MAct::Script(..))));
    let r = app.hits.iter().rev().find(|h| combo(&h.action)).expect("the controller type").rect;
    app.mouse_move(r.cx(), r.cy());
    app.mouse_down();
    app.mouse_up();
    let items = app.state.playlist.popup.take().expect("its menu").items;
    let item = items.iter().find(|i| i.label == "Akai APC mini").expect("the bundled script");
    crate::playlist::run(&mut app, item.cmd.clone());
    wait(&mut app, |app| quiet(app, "Pads"));
    assert_eq!(app.midi_script.name("Pads"), Some("Akai APC mini"));
}

#[test]
fn a_device_is_offered_its_script() {
    assert_eq!(library::for_device("APC MINI MIDI 1").unwrap().name, "Akai APC mini");
    assert_eq!(library::for_device("nanoKONTROL2 SLIDER/KNOB").unwrap().name, "Korg nanoKONTROL2");
    assert!(library::for_device("Some piano").is_none());
}

/// `python`, for code that prints one line.
#[track_caller]
fn answer(app: &mut App, code: &str) -> String {
    let out = python(app, code);
    let end = out.iter().position(|l| l.contains("the end")).unwrap();
    out[end - 1].clone()
}

#[test]
fn several_tracks_and_patterns_are_selected_at_once() {
    let mut app = rig();
    let code = "playlist.deselectAll()\nplaylist.selectTrack(3)\nplaylist.selectTrack(5)\nplaylist.selectTrack(7)\nplaylist.selectTrack(3)\n\
        print([t for t in range(1, 10) if playlist.isTrackSelected(t)])";
    assert!(answer(&mut app, code).ends_with("[5, 7]"));
    assert_eq!(app.state.playlist.track, 6, "the last one selected is the current one");
    assert!(answer(&mut app, "playlist.selectAll()\nprint(all(playlist.isTrackSelected(t) for t in range(1, playlist.trackCount() + 1)))").ends_with("True"));
    // Another track made the current one is the only one selected.
    app.state.playlist.track = 1;
    assert!(answer(&mut app, "print([t for t in range(1, 10) if playlist.isTrackSelected(t)])").ends_with("[2]"));

    let code = "for n in (1, 2, 3):\n    patterns.setPatternName(n, 'P%d' % n)\npatterns.deselectAll()\npatterns.selectPattern(2, 1)\npatterns.selectPattern(3)\n\
        patterns.selectPattern(2, 0)\nprint([n for n in range(1, 6) if patterns.isPatternSelected(n)], patterns.patternNumber())";
    assert!(answer(&mut app, code).ends_with("[3] 3"));
    assert!(answer(&mut app, "patterns.jumpToPattern(1)\nprint([n for n in range(1, 6) if patterns.isPatternSelected(n)])").ends_with("[1]"));
}

#[test]
fn a_mute_locked_track_stays_as_it_is_in_a_solo() {
    let mut app = rig();
    let code = "playlist.muteTrackLock(2)\nplaylist.muteTrack(4, 1)\nplaylist.muteTrackLock(4)\nplaylist.soloTrack(3, 1)\n\
        print([playlist.isTrackMuted(t) for t in (1, 2, 3, 4)], playlist.isTrackMuteLock(2), playlist.isTrackMuteLock(1), playlist.isTrackSolo(3))";
    let out = answer(&mut app, code).replace("True", "1").replace("False", "0");
    assert!(out.ends_with("[1, 0, 0, 1] 1 0 1"), "{out}");
    let code = "playlist.soloTrack(3, 0)\nplaylist.muteTrackLock(2)\nprint([playlist.isTrackMuted(t) for t in (1, 2, 3, 4)], playlist.isTrackMuteLock(2))";
    let out = answer(&mut app, code).replace("True", "1").replace("False", "0");
    assert!(out.ends_with("[0, 0, 0, 1] 0"), "{out}");
}

#[test]
fn the_playback_speed_ends_with_its_script() {
    let mut app = rig();
    let speed = || f32::from_bits(crate::transport::speed_flag().load(Ordering::Relaxed));
    python(&mut app, "transport.setPlaybackSpeed(1.5)");
    assert_eq!(speed(), 1.5);
    python(&mut app, "transport.setPlaybackSpeed(9)");
    assert_eq!(speed(), 4.0);
    choose(&mut app, "Pads", "");
    tick(&mut app);
    assert_eq!(speed(), 1.0);
}

#[test]
fn the_score_log_goes_into_the_pattern_and_held_notes_are_told() {
    let mut app = rig();
    let channel = app.state.session.project.channels[0].index;
    let key = crate::step_edit_ui::typing;
    let now = Instant::now();
    let log = &mut app.state.session.rec.log;
    log.down(key(crate::keys::KeyCode::KeyZ), 60, 100, channel, now);
    let code = "a = channels.getPlayingNotes(0)\nchannels.setNoteFeedback(0)\nprint(a, channels.getPlayingNotes(0))";
    assert!(answer(&mut app, code).ends_with("() ()"), "what played before is not told");
    // The script of `python` is a new one each time: this one follows the notes from its start.
    let file = File::new("import channels\ndef OnInit():\n    channels.setNoteFeedback(0)\ndef OnNoteOn(event):\n    event.handled = True\n    print('notes', channels.getPlayingNotes(0))\n");
    app.state.session.rec.log.up(key(crate::keys::KeyCode::KeyZ), Instant::now());
    load(&mut app, "Pads", &file.key());
    app.state.session.rec.log.down(key(crate::keys::KeyCode::KeyX), 64, 90, channel, Instant::now());
    app.state.session.rec.log.down(key(crate::keys::KeyCode::KeyC), 62, 80, channel, Instant::now());
    play(&mut app, "Pads", [0x90, 1, 1]);
    assert!(printed(&app, "notes ((62, 80), (64, 90))"), "{:?}", lines(&app));

    python(&mut app, "general.dumpScoreLog(60, True)");
    let n = app.state.pattern();
    let keys = |app: &App| app.state.session.project.pattern(n).map_or(Vec::new(), |p| p.notes.iter().map(|n| n.key).collect::<Vec<_>>());
    let mut dumped = keys(&app);
    dumped.sort_unstable();
    assert_eq!(dumped, [60, 62, 64]);
    app.state.message = None;
    python(&mut app, "general.clearLog()\ngeneral.dumpScoreLog(60, True)");
    assert_eq!(keys(&app).len(), 3);
}

#[test]
fn the_undo_history_is_cut_to_its_newest_steps() {
    let mut app = rig();
    let code = "for n in (1, 2, 3, 4):\n    patterns.setPatternName(n, 'P%d' % n)\ngeneral.setUndoHistoryCount(2)\nprint(general.getUndoHistoryCount())";
    assert!(answer(&mut app, code).ends_with('2'));
    python(&mut app, "general.undoUp()\ngeneral.undoUp()\ngeneral.undoUp()");
    let name = |n| crate::edit::patterns::name_of(&app.state.session, n);
    assert_eq!((name(2).as_str(), name(3).as_str() == "P3"), ("P2", false));
}

#[test]
fn a_frame_stands_around_mixer_tracks_for_its_time() {
    let mut app = rig();
    python(&mut app, "ui.miDisplayRect(2, 4, 2000)");
    assert_eq!(app.state.mixer.framed.iter().copied().collect::<Vec<_>>(), [2, 3, 4]);
    assert!(app.midi_script.busy());
    python(&mut app, "ui.miDisplayRect(501, 501, 30)");
    assert_eq!(app.state.mixer.framed.iter().copied().collect::<Vec<_>>(), [app.state.selected_mixer]);
    wait(&mut app, |app| app.state.mixer.framed.is_empty());
    python(&mut app, "ui.miDisplayDockRect(0, 1, 1, 0)");
    assert!(app.state.mixer.framed.is_empty());
}

#[test]
fn a_pattern_is_made_ready_for_notes() {
    let mut app = rig();
    assert!(app.state.session.project.pattern(9).is_none());
    python(&mut app, "patterns.ensureValidNoteRecord(9)");
    assert!(app.state.session.project.pattern(9).is_some());
    assert!(!app.state.session.transport.playing());
}

/// Files of its own in the user's folder while it lives.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let dir = std::env::temp_dir().join(format!("lemon-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        crate::user_dir::THEME_DIR.with(|d| *d.borrow_mut() = Some(dir.clone()));
        Folder(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        crate::user_dir::THEME_DIR.with(|d| d.borrow_mut().take());
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn launch_map_pages_play_notes_controllers_and_commands() {
    let folder = Folder::new("launch-maps");
    let own = folder.0.join("Hardware").join("My pads");
    std::fs::create_dir_all(&own).unwrap();
    std::fs::write(own.join("Page1.scr"), "' Notes\n0,0,60,100,1,3\n1,-1,110,0,48,16\n2,16,20,32,17,51\n3,32,20,-10,17,51\n").unwrap();
    std::fs::write(own.join("Page2.scr"), "0,2,72,90,5,6\n").unwrap();
    let mut app = rig();
    let file = File::new(
        "import launchMapPages as lm\n\
         def OnInit():\n    lm.init('My pads', 8, 8)\n    print('pages', lm.length(), lm.getMapCount(0), lm.getMapItemColor(0, 0), lm.getMapItemChannel(0, 1), lm.getMapItemChannel(1, 0), lm.getMapItemColor(9, 0))\n\
         def OnNoteOn(event):\n    event.handled = True\n    lm.processMapItem(event, 0, event.data1, event.data2)\n    print('color', lm.getMapItemColor(0, event.data1))\n\
         def OnNoteOff(event):\n    event.handled = True\n    lm.releaseMapItem(event, 0)\n    print('off', lm.getMapItemColor(0, event.data1))\n\
         def OnControlChange(event):\n    event.handled = True\n    lm.updateMap(0)\n    lm.checkMapForHiddenItem()\n    print('changed', lm.getMapItemColor(0, 0))\n\
         def OnProgramChange(event):\n    lm.createOverlayMap(7, 9, 2, 2)\n    was = lm.setMapItemTarget(2, 1, 4)\n    print('overlay', lm.length(), lm.getMapCount(2), lm.getMapItemColor(2, 3), was, lm.getMapItemChannel(2, 1), lm.getMapItemChannel(2, 0))\n",
    );
    load(&mut app, "Pads", &file.key());
    assert!(printed(&app, "pages 2 64 1 -1 2 0"), "{:?}", lines(&app));
    // A note sounds until its pad is let go, and the pad shows its other colour meanwhile.
    play(&mut app, "Pads", [0x90, 0, 80]);
    assert_eq!(app.state.session.midi_play.held.len(), 1);
    assert!(printed(&app, "color 3"), "{:?}", lines(&app));
    play(&mut app, "Pads", [0x80, 0, 0]);
    assert!(app.state.session.midi_play.held.is_empty() && printed(&app, "off 1"));
    // A transport command: the metronome.
    let clicks = crate::metronome::on();
    play(&mut app, "Pads", [0x90, 1, 80]);
    play(&mut app, "Pads", [0x80, 1, 0]);
    assert_ne!(crate::metronome::on(), clicks);
    play(&mut app, "Pads", [0x90, 1, 80]);
    play(&mut app, "Pads", [0x80, 1, 0]);
    assert_eq!(crate::metronome::on(), clicks);
    // A pad that sets a controller, and one that turns it down from there.
    for pad in [2, 3, 3] {
        play(&mut app, "Pads", [0x90, pad, 80]);
        play(&mut app, "Pads", [0x80, pad, 0]);
    }
    let at = |app: &App| app.midi_script.devices[0].device.as_ref().unwrap().maps.controller(0, 20);
    assert_eq!(at(&app), Some(12));
    // The page's file changes while a pad is held: its note stops.
    play(&mut app, "Pads", [0x90, 0, 80]);
    std::fs::write(own.join("Page1.scr"), "0,0,61,100,8,3\n").unwrap();
    play(&mut app, "Pads", [0xb0, 1, 1]);
    assert!(app.state.session.midi_play.held.is_empty() && printed(&app, "changed 8"), "{:?}", lines(&app));
    play(&mut app, "Pads", [0xc0, 1, 0]);
    assert!(printed(&app, "overlay 3 4 7 -1 4 -1"), "{:?}", lines(&app));
}

#[test]
fn a_loop_is_rerolled_for_another_of_its_length() {
    let folder = Folder::new("reroll");
    let write = |name: &str, beats: u32| {
        let mut wav = Vec::new();
        os_engine::wav::write_f32_stereo(&mut wav, 48000, &[0.1; 9600]).unwrap();
        let mut acid = [0u8; 24];
        acid[12..16].copy_from_slice(&beats.to_le_bytes());
        wav.extend(b"acid");
        wav.extend(24u32.to_le_bytes());
        wav.extend(acid);
        let size = wav.len() as u32 - 8;
        wav[4..8].copy_from_slice(&size.to_le_bytes());
        let path = folder.0.join(name);
        std::fs::write(&path, wav).unwrap();
        path.to_str().unwrap().to_string()
    };
    let (a, b) = (write("A.wav", 4), write("B.wav", 4));
    write("Longer.wav", 8);
    let mut app = rig();
    let s = &mut app.state.session;
    crate::edit::playlist::add_audio_clip_on(s, &a, 1, 0, None, None).unwrap();
    let row = s.project.channels.len() - 1;
    let steps = s.history.len();
    python(&mut app, &format!("channels.rerollLoopStarterLoop({row})"));
    let ch = &app.state.session.project.channels[row];
    assert_eq!((ch.sample_path.as_deref(), ch.name.as_deref()), (Some(b.as_str()), Some("B")));
    assert_eq!(app.state.session.history.len(), steps + 1);
    // Other channels have no loop to change.
    let out = python(&mut app, "try:\n    channels.rerollLoopStarterLoop(0)\nexcept Exception as e:\n    print('no:', e)");
    assert!(out.iter().any(|l| l.contains("no: ")), "{out:?}");
}
