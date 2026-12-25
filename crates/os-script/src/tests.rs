// Copyright (C) 2026 tomasedisonn80
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

use std::time::{Duration, Instant};

use super::*;

const LONG: Duration = Duration::from_secs(20);

fn load(text: &str) -> Script {
    Script::start(Source { file: "device_test.py".into(), text: text.into(), modules: vec![("neighbour".into(), "NAME = 'next door'".into())] }).unwrap()
}

/// Runs a job, answering each request with `answer`; what it printed and how it ended.
fn finish(s: &Script, mut answer: impl FnMut(&str, &[Value]) -> Result<Value, String>) -> (String, Out) {
    let mut printed = String::new();
    loop {
        match s.wait(LONG).ok().flatten().expect("the script answers") {
            Out::Print(t) => printed.push_str(&t),
            Out::Request { name, args } => s.reply(answer(&name, &args)),
            end => return (printed, end),
        }
    }
}

fn none(_: &str, _: &[Value]) -> Result<Value, String> {
    Ok(Value::None)
}

#[test]
fn globals_live_on_between_calls() {
    let s = load("count = 0\ndef OnInit():\n    global count\n    count += 1\n    print(count)\ndef helper(): pass");
    assert_eq!(finish(&s, none).1, Out::Loaded(vec!["OnInit".into()]));
    for n in 1..4 {
        s.call("OnInit", vec![]);
        assert_eq!(finish(&s, none), (format!("{n}\n"), Out::Done(Value::None)));
    }
}

#[test]
fn functions_have_their_documented_parameters() {
    let s = load("import mixer, midi, channels\ndef OnInit():\n    mixer.setTrackVolume(3, 0.5)\n    channels.getChannelName(1, useGlobalIndex=True)\n    print(mixer.trackCount())\n    mixer.trackCount(1)");
    finish(&s, none);
    s.call("OnInit", vec![]);
    let mut seen = Vec::new();
    let (printed, end) = finish(&s, |n, a| {
        seen.push((n.to_string(), a.to_vec()));
        Ok(Value::Int(127))
    });
    assert_eq!(printed, "127\n");
    assert_eq!(seen[0], ("mixer.setTrackVolume".into(), vec![Value::Int(3), Value::Float(0.5), Value::Int(0)]));
    assert_eq!(seen[1], ("channels.getChannelName".into(), vec![Value::Int(1), Value::Bool(true)]));
    assert!(matches!(end, Out::Error(e) if e.contains("TypeError") && e.contains("line 6")));
}

#[test]
fn messages_go_through_the_callbacks_until_one_handles_them() {
    let s = load("def OnMidiIn(e): print('in', e.status, e.sysex)\ndef OnMidiMsg(e):\n    e.data2 = 5\ndef OnNoteOn(e):\n    print(e.note, e.velocity, e.midiChan)\n    e.handled = True\ndef OnSysEx(e): print(e.sysex.hex())\ndef OnNoteOff(e): print('off')");
    finish(&s, none);
    let midi = |b: [i64; 3], sysex: Value| vec![b[0].into(), b[1].into(), b[2].into(), 0i64.into(), 0i64.into(), sysex, 0i64.into()];
    s.call("@midi", midi([0x92, 60, 100], Value::None));
    let (printed, end) = finish(&s, none);
    assert_eq!(printed, "in 146 None\n60 5 2\n");
    let Out::Done(Value::Tuple(t)) = end else { panic!("{end:?}") };
    assert_eq!(t[..4], [Value::Bool(true), Value::Int(0x92), Value::Int(60), Value::Int(5)]);
    s.call("@midi", midi([0xf0, 0, 0], Value::Bytes(vec![0xf0, 1, 0xf7])));
    let (printed, end) = finish(&s, none);
    assert!(printed.ends_with("f001f7\n"), "{printed}");
    assert!(matches!(end, Out::Done(Value::Tuple(t)) if t[0] == Value::Bool(false)));
}

#[test]
fn the_standard_library_is_there_and_the_system_is_not() {
    let s = load("import math, random, struct, array, json, enum, collections, functools, itertools, operator, re, copy, typing, time, dataclasses, datetime, string, bisect, heapq, traceback, binascii, abc, types, contextlib, threading, colorsys, textwrap, decimal, statistics, queue, base64\nimport neighbour, utils, midi\nclass Mode(enum.Enum):\n    A = 1\n@dataclasses.dataclass\nclass P:\n    x: int = 3\nprint(Mode.A, P(), json.dumps([1]), re.sub('a', 'b', 'aa'), struct.pack('>H', 258), neighbour.NAME, midi.REC_Control, utils.GetNoteName(61), utils.VolTodB(0.8))\nprint([n for n in ('system', 'remove', 'open', 'listdir', 'environ') if hasattr(__import__('os'), n)])\nfor m in ('socket', 'subprocess', 'ctypes', 'shutil', 'pathlib'):\n    try:\n        __import__(m)\n        print('has', m)\n    except ImportError:\n        pass\ntry:\n    open('/etc/passwd')\n    print('opened')\nexcept Exception:\n    pass");
    let (printed, end) = finish(&s, none);
    assert_eq!(printed, "Mode.A P(x=3) [1] bb b'\\x01\\x02' next door 1957 C#5 0.0\n[]\n", "{end:?}");
    assert!(matches!(end, Out::Loaded(_)), "{end:?}");
}

#[test]
fn an_endless_loop_stops_when_the_script_goes() {
    // Another interpreter shares the flag that announces the interruption.
    let other = load("def OnIdle():\n    x = 0\n    for i in range(200000): x += i\n    print(x)");
    let s = load("def OnInit():\n    while True:\n        try:\n            while True: pass\n        except ValueError: pass");
    finish(&other, none);
    finish(&s, none);
    s.call("OnInit", vec![]);
    std::thread::sleep(Duration::from_millis(50));
    let stop = s.stop.clone();
    drop(s);
    other.call("OnIdle", vec![]);
    assert_eq!(finish(&other, none).0, "19999900000\n");
    let since = Instant::now();
    while Arc::strong_count(&stop) > 1 {
        assert!(since.elapsed() < LONG, "the thread goes on");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_typed_line_sees_the_script() {
    let s = load("level = 4");
    finish(&s, none);
    s.call("@eval", vec!["level * 2".into()]);
    assert_eq!(finish(&s, none).1, Out::Done("8".into()));
    s.call("@eval", vec!["level = 9".into()]);
    assert_eq!(finish(&s, none).1, Out::Done(Value::None));
    s.call("@eval", vec!["level".into()]);
    assert_eq!(finish(&s, none).1, Out::Done("9".into()));
}

/// A project that opens replaces a script right after it starts: stopping one while Python starts must not harm others.
#[test]
fn scripts_dropped_while_they_start_leave_the_others_alone() {
    let source = || Source { file: "s".into(), text: "def f():\n    return 7\n".into(), modules: Vec::new() };
    for pause in 0..40 {
        let s = Script::start(source()).unwrap();
        std::thread::sleep(Duration::from_millis(pause * 5 % 60));
        drop(s);
    }
    let s = Script::start(source()).unwrap();
    assert!(matches!(s.wait(Duration::from_secs(20)), Ok(Some(Out::Loaded(_)))));
    s.call("f", Vec::new());
    assert!(matches!(s.wait(Duration::from_secs(20)), Ok(Some(Out::Done(_)))));
}
