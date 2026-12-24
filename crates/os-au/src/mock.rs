// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Two small Audio Units standing in for Apple's library, so the host is tested where there is none: "Gain", an
//! effect (input times `GAIN`, plus a tenth of its side-chain), and "Beep", an instrument (each held key adds its
//! velocity to a constant, half of that on a second output).
#![allow(non_snake_case, clippy::missing_safety_doc)]

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::path::Path;

use crate::abi::*;
use crate::id::{fourcc, Code};

pub const GAIN: u32 = 70;
pub const SHAPE: u32 = 71;

const NOT_THERE: OSStatus = -10879;

/// A value as Core Foundation would hand it out.
pub enum Object {
    Text(String),
    List(Vec<String>),
    Plist(Vec<u8>),
}

pub struct Owned(pub CFTypeRef);

impl Owned {
    fn make(o: Object) -> CFTypeRef {
        LIVE.with_borrow_mut(|n| *n += 1);
        Box::into_raw(Box::new(o)) as CFTypeRef
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        LIVE.with_borrow_mut(|n| *n -= 1);
        drop(unsafe { Box::from_raw(self.0 as *mut Object) });
    }
}

thread_local! {
    /// Objects and units not let go yet.
    pub static LIVE: RefCell<i32> = const { RefCell::new(0) };
    pub static LOG: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn log(s: String) {
    LOG.with_borrow_mut(|l| l.push(s));
}

pub fn string(s: CFTypeRef) -> Option<String> {
    match unsafe { s.cast::<Object>().as_ref() }? {
        Object::Text(t) => Some(t.clone()),
        _ => None,
    }
}

pub fn strings(a: CFTypeRef) -> Vec<String> {
    match unsafe { a.cast::<Object>().as_ref() } {
        Some(Object::List(l)) => l.clone(),
        _ => Vec::new(),
    }
}

pub fn plist_bytes(p: &Owned) -> Option<Vec<u8>> {
    match unsafe { &*p.0.cast::<Object>() } {
        Object::Plist(b) => Some(b.clone()),
        _ => None,
    }
}

pub fn plist(b: &[u8]) -> Option<Owned> {
    b.starts_with(b"plist").then(|| Owned(Owned::make(Object::Plist(b.to_vec()))))
}

pub struct Listed {
    pub code: Code,
    pub name: String,
    pub version: u32,
    pub component: AudioComponent,
}

pub fn list(path: &Path) -> Result<Vec<Listed>, String> {
    if !path.ends_with("Test.component") {
        return Err("no Audio Unit".into());
    }
    let unit = |kind, name: &str, n: usize| Listed { code: Code { kind: fourcc(kind), subtype: fourcc(b"test"), manufacturer: fourcc(b"Lemn") }, name: name.into(), version: 0x1_0200, component: n as AudioComponent };
    Ok(vec![unit(b"aufx", "Lemon: Gain", 1), unit(b"aumu", "Lemon: Beep", 2)])
}

struct Mock {
    synth: bool,
    ready: bool,
    formats: BTreeMap<(u32, u32), StreamDescription>,
    inputs: BTreeMap<u32, RenderCallback>,
    host: Option<HostCallbacks>,
    params: BTreeMap<u32, f32>,
    keys: BTreeMap<u32, f32>,
    /// MIDI for the next render: (offset, bytes).
    midi: Vec<(u32, [u32; 3])>,
    listener: Option<(EventProc, *mut c_void)>,
    /// The last rendered time's sound, for the second output.
    last: Vec<f32>,
    own: Vec<f32>,
}

unsafe fn mock<'a>(u: AudioUnit) -> &'a mut Mock {
    unsafe { &mut *u.cast::<Mock>() }
}

pub unsafe fn AudioComponentInstanceNew(c: AudioComponent, out: *mut AudioUnit) -> OSStatus {
    LIVE.with_borrow_mut(|n| *n += 1);
    let m = Mock {
        synth: c as usize == 2,
        ready: false,
        formats: BTreeMap::new(),
        inputs: BTreeMap::new(),
        host: None,
        params: [(GAIN, 1.0), (SHAPE, 0.0)].into(),
        keys: BTreeMap::new(),
        midi: Vec::new(),
        listener: None,
        last: Vec::new(),
        own: vec![0.0; 4096],
    };
    unsafe { *out = Box::into_raw(Box::new(m)).cast() };
    0
}

pub unsafe fn AudioComponentInstanceDispose(u: AudioUnit) -> OSStatus {
    LIVE.with_borrow_mut(|n| *n -= 1);
    drop(unsafe { Box::from_raw(u.cast::<Mock>()) });
    0
}

pub unsafe fn AudioUnitInitialize(u: AudioUnit) -> OSStatus {
    let m = unsafe { mock(u) };
    log(format!("initialize {}", m.formats[&(scope::OUTPUT, 0)].sample_rate));
    m.ready = true;
    0
}

pub unsafe fn AudioUnitUninitialize(u: AudioUnit) -> OSStatus {
    log("uninitialize".into());
    unsafe { mock(u) }.ready = false;
    0
}

const IDS: [u32; 2] = [GAIN, SHAPE];

pub unsafe fn AudioUnitGetPropertyInfo(u: AudioUnit, id: u32, _scope: u32, _e: u32, size: *mut u32, _w: *mut u8) -> OSStatus {
    let n = match id {
        prop::PARAMETER_LIST => 8,
        prop::SUPPORTED_NUM_CHANNELS => 4,
        _ => return NOT_THERE,
    };
    let _ = u;
    unsafe { *size = n };
    0
}

pub unsafe fn AudioUnitGetProperty(u: AudioUnit, id: u32, scope: u32, e: u32, data: *mut c_void, size: *mut u32) -> OSStatus {
    unsafe fn give<T>(data: *mut c_void, size: *mut u32, v: T) -> OSStatus {
        unsafe {
            assert!(*size as usize >= size_of::<T>());
            *data.cast() = v;
            *size = size_of::<T>() as u32;
        }
        0
    }
    unsafe {
        let m = mock(u);
        match id {
            prop::PARAMETER_LIST => give(data, size, IDS),
            prop::SUPPORTED_NUM_CHANNELS => give(data, size, if m.synth { ChannelInfo { ins: 0, outs: 2 } } else { ChannelInfo { ins: -1, outs: -1 } }),
            prop::PARAMETER_INFO => {
                let (name, unit, max, default, more) = match e {
                    GAIN => ("Gain", 14, 2.0, 1.0, 0),
                    SHAPE => ("Shape", UNIT_INDEXED, 2.0, 0.0, param_flag::VALUES_HAVE_STRINGS),
                    _ => return NOT_THERE,
                };
                let flags = param_flag::READABLE | param_flag::WRITABLE | param_flag::HAS_CF_NAME | param_flag::CF_NAME_RELEASE | more;
                give(data, size, ParameterInfo { name: [0; 52], unit_name: std::ptr::null(), clump: 0, cf_name: Owned::make(Object::Text(name.into())), unit, min: 0.0, max, default, flags })
            }
            prop::PARAMETER_VALUE_STRINGS if e == SHAPE => give(data, size, Owned::make(Object::List(["Sine", "Saw", "Square"].map(String::from).into()))),
            prop::ELEMENT_COUNT => give(data, size, match (scope, m.synth) { (scope::INPUT, true) => 0u32, (scope::INPUT, false) | (_, true) => 2, _ => 1 }),
            prop::ELEMENT_NAME if m.synth && e == 1 => give(data, size, Owned::make(Object::Text("Half".into()))),
            prop::STREAM_FORMAT => give(data, size, m.formats[&(scope, e)]),
            prop::LATENCY => give(data, size, 0.001f64),
            prop::CLASS_INFO => {
                let mut b = b"plist".to_vec();
                m.params.iter().for_each(|(k, v)| b.extend([k.to_le_bytes(), v.to_le_bytes()].concat()));
                give(data, size, Owned::make(Object::Plist(b)))
            }
            _ => NOT_THERE,
        }
    }
}

pub unsafe fn AudioUnitSetProperty(u: AudioUnit, id: u32, scope: u32, e: u32, data: *const c_void, size: u32) -> OSStatus {
    unsafe {
        let m = mock(u);
        match id {
            prop::STREAM_FORMAT => {
                assert!(!m.ready, "formats are set before the unit is initialized");
                m.formats.insert((scope, e), *data.cast());
            }
            prop::SET_RENDER_CALLBACK => {
                m.inputs.insert(e, std::ptr::read(data.cast()));
            }
            prop::HOST_CALLBACKS => {
                assert_eq!(size, 40);
                m.host = Some(*data.cast());
            }
            prop::CLASS_INFO => {
                let Object::Plist(b) = &**data.cast::<*const Object>() else { return NOT_THERE };
                for c in b[5..].chunks(8) {
                    m.params.insert(u32::from_le_bytes(c[..4].try_into().unwrap()), f32::from_le_bytes(c[4..].try_into().unwrap()));
                }
            }
            prop::MAXIMUM_FRAMES_PER_SLICE => assert_eq!(*data.cast::<u32>(), 4096),
            _ => return NOT_THERE,
        }
    }
    0
}

pub unsafe fn AudioUnitGetParameter(u: AudioUnit, id: u32, _s: u32, _e: u32, v: *mut f32) -> OSStatus {
    unsafe { *v = mock(u).params[&id] };
    0
}

pub unsafe fn AudioUnitSetParameter(u: AudioUnit, id: u32, _s: u32, _e: u32, v: f32, _offset: u32) -> OSStatus {
    unsafe { mock(u) }.params.insert(id, v);
    0
}

pub unsafe fn AudioUnitRender(u: AudioUnit, flags: *mut u32, time: *const TimeStamp, bus: u32, n: u32, data: *mut BufferList) -> OSStatus {
    unsafe {
        let m = mock(u);
        assert!(m.ready && n <= 4096);
        let list = &mut *data;
        let gain = m.params[&GAIN];
        if m.synth {
            if bus == 0 {
                let (mut beat, mut tempo) = (0.0, 0.0);
                let h = m.host.as_ref().unwrap();
                (h.beat_and_tempo)(h.user, &mut beat, &mut tempo);
                log(format!("render {} +{n} beat {beat} tempo {tempo}", (*time).sample_time));
                m.last.clear();
                for i in 0..n {
                    for &(_, [status, key, v]) in m.midi.iter().filter(|e| e.0 == i) {
                        match status & 0xF0 {
                            0x90 => drop(m.keys.insert(key, v as f32 / 127.0)),
                            0x80 => drop(m.keys.remove(&key)),
                            0xB0 if key == 120 => m.keys.clear(),
                            _ => {}
                        }
                    }
                    m.last.push(m.keys.values().sum::<f32>() * gain);
                }
                m.midi.clear();
            }
            let k = if bus == 0 { 1.0 } else { 0.5 };
            for b in &list.buffers[..list.count as usize] {
                m.last.iter().enumerate().for_each(|(i, v)| *b.data.cast::<f32>().add(i) = v * k);
            }
            return 0;
        }
        // The input is asked for in the output's buffers, the side-chain without any.
        let cb = &m.inputs[&0];
        let e = (cb.proc)(cb.refcon, flags, time, 0, n, list);
        assert_eq!(e, 0);
        let none = AudioBuffer { channels: 1, bytes: 0, data: std::ptr::null_mut() };
        let mut side = BufferList { count: 2, buffers: [none; 2] };
        let cb = &m.inputs[&1];
        assert_eq!((cb.proc)(cb.refcon, flags, time, 1, n, &mut side), 0);
        for (b, s) in list.buffers.iter().zip(&side.buffers) {
            for i in 0..n as usize {
                let v = b.data.cast::<f32>().add(i);
                *v = *v * gain + *s.data.cast::<f32>().add(i) * 0.1;
            }
        }
        // The left channel comes back in a buffer of the unit's own.
        std::ptr::copy(list.buffers[0].data.cast(), m.own.as_mut_ptr(), n as usize);
        list.buffers[0].data.cast::<f32>().write_bytes(0, n as usize);
        list.buffers[0].data = m.own.as_mut_ptr().cast();
    }
    0
}

pub unsafe fn AudioUnitReset(_u: AudioUnit, _s: u32, _e: u32) -> OSStatus {
    log("reset".into());
    0
}

pub unsafe fn MusicDeviceMIDIEvent(u: AudioUnit, status: u32, a: u32, b: u32, offset: u32) -> OSStatus {
    let m = unsafe { mock(u) };
    assert!(m.synth, "an effect without MIDI gets none");
    log(format!("midi {status:x} {a} {b} @{offset}"));
    m.midi.push((offset, [status, a, b]));
    0
}

type Listener = (EventProc, *mut c_void);

pub unsafe fn listen(proc: EventProc, user: *mut c_void) -> AUEventListenerRef {
    Box::into_raw(Box::<Listener>::new((proc, user))).cast()
}

pub unsafe fn AUEventListenerAddEventType(l: AUEventListenerRef, _object: *mut c_void, e: *const Event) -> OSStatus {
    unsafe { mock((*e).at.unit).listener = Some(*l.cast::<Listener>()) };
    0
}

pub unsafe fn AUListenerDispose(l: AUEventListenerRef) -> OSStatus {
    drop(unsafe { Box::from_raw(l.cast::<Listener>()) });
    0
}

pub unsafe fn AUParameterSet(_l: AUEventListenerRef, _o: *mut c_void, at: *const Address, v: f32, _offset: u32) -> OSStatus {
    unsafe { AudioUnitSetParameter((*at).unit, (*at).id, 0, 0, v, 0) }
}

pub unsafe fn AUParameterListenerNotify(_l: AUEventListenerRef, _o: *mut c_void, _at: *const Address) -> OSStatus {
    0
}

/// The unit's editor moves parameter `id`.
pub fn edit(u: AudioUnit, id: u32, v: f32) {
    let m = unsafe { mock(u) };
    m.params.insert(id, v);
    let (proc, user) = m.listener.unwrap();
    for kind in [event::BEGIN, event::VALUE, event::END] {
        unsafe { proc(user, std::ptr::null_mut(), &Event { kind, at: Address { unit: u, id, scope: 0, element: 0 } }, 0, v) };
    }
}

/// No windows here.
pub struct View;

impl View {
    pub fn open(_unit: AudioUnit, _parent: *mut c_void) -> Option<View> {
        None
    }
    pub fn size(&self) -> (f64, f64) {
        (0.0, 0.0)
    }
}
