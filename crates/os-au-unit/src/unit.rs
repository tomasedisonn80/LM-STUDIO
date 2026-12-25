// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The unit: the table of functions a host asks for by number (`AudioComponent.h`, `AUComponent.h`), and its
//! properties, parameters and rendering.

use std::ffi::c_void;
use std::sync::atomic::{AtomicPtr, Ordering};
use std::sync::{Mutex, MutexGuard};

use clap_sys::events::*;
use clap_sys::fixedpoint::CLAP_BEATTIME_FACTOR;

use crate::abi::*;
use crate::clap::{In, Out, Param, Plugin, Running};

/// Who makes the units ("Lemn").
pub const MANUFACTURER: [u8; 4] = *b"Lemn";

/// The numbers of the functions.
pub mod select {
    pub const INITIALIZE: i16 = 1;
    pub const UNINITIALIZE: i16 = 2;
    pub const GET_PROPERTY_INFO: i16 = 3;
    pub const GET_PROPERTY: i16 = 4;
    pub const SET_PROPERTY: i16 = 5;
    pub const GET_PARAMETER: i16 = 6;
    pub const SET_PARAMETER: i16 = 7;
    pub const RESET: i16 = 9;
    pub const ADD_PROPERTY_LISTENER: i16 = 0xA;
    pub const REMOVE_PROPERTY_LISTENER: i16 = 0xB;
    pub const RENDER: i16 = 0xE;
    pub const ADD_RENDER_NOTIFY: i16 = 0xF;
    pub const REMOVE_RENDER_NOTIFY: i16 = 0x10;
    pub const SCHEDULE_PARAMETERS: i16 = 0x11;
    pub const REMOVE_PROPERTY_LISTENER_WITH_USER_DATA: i16 = 0x12;
    pub const MIDI_EVENT: i16 = 0x101;
    pub const SYS_EX: i16 = 0x102;
}

pub mod error {
    pub const PROPERTY_NOT_WRITABLE: i32 = -10865;
    pub const INVALID_SCOPE: i32 = -10866;
    pub const UNINITIALIZED: i32 = -10867;
    pub const FORMAT_NOT_SUPPORTED: i32 = -10868;
    pub const FAILED_INITIALIZATION: i32 = -10875;
    pub const TOO_MANY_FRAMES: i32 = -10874;
    pub const INVALID_ELEMENT: i32 = -10877;
    pub const INVALID_PARAMETER: i32 = -10878;
    pub const INVALID_PROPERTY: i32 = -10879;
    pub const INITIALIZED: i32 = -10849;
    pub const INVALID_PROPERTY_VALUE: i32 = -10851;
    pub const PARAM: i32 = -50;
}

/// Properties a host does not need to name (`AudioUnitProperties.h`, `MusicDevice.h`).
pub mod own {
    pub const SAMPLE_RATE: u32 = 2;
    pub const LAST_RENDER_ERROR: u32 = 22;
    pub const PRESENT_PRESET: u32 = 36;
    pub const SHOULD_ALLOCATE_BUFFER: u32 = 51;
    pub const INSTRUMENT_COUNT: u32 = 1000;
    /// The unit's own address, for its view (64000 and up are free for a maker's own).
    pub const SELF: u32 = 64_100;
}

const PRE_RENDER: u32 = 1 << 2;
const POST_RENDER: u32 = 1 << 3;

type Beat = unsafe extern "C" fn(*mut c_void, *mut f64, *mut f64) -> OSStatus;
type Time = unsafe extern "C" fn(*mut c_void, *mut u32, *mut f32, *mut u32, *mut f64) -> OSStatus;
type Transport = unsafe extern "C" fn(*mut c_void, *mut u8, *mut u8, *mut f64, *mut u8, *mut f64, *mut f64) -> OSStatus;
type Transport2 = unsafe extern "C" fn(*mut c_void, *mut u8, *mut u8, *mut u8, *mut f64, *mut u8, *mut f64, *mut f64) -> OSStatus;

/// `HostCallbacks` as a host gives them: some may be missing.
#[repr(C)]
#[derive(Clone, Copy)]
struct Callbacks {
    user: *mut c_void,
    beat: Option<Beat>,
    time: Option<Time>,
    transport: Option<Transport>,
    transport2: Option<Transport2>,
}
const _: () = assert!(size_of::<Callbacks>() == size_of::<HostCallbacks>());

pub type PropertyListener = unsafe extern "C" fn(*mut c_void, AudioUnit, u32, u32, u32);
type RenderNotify = unsafe extern "C" fn(*mut c_void, *mut u32, *const TimeStamp, u32, u32, *mut c_void) -> OSStatus;

/// `AudioComponentPlugInInterface`.
#[repr(C)]
struct Interface {
    open: unsafe extern "C" fn(*mut Unit, *mut c_void) -> OSStatus,
    close: unsafe extern "C" fn(*mut Unit) -> OSStatus,
    lookup: unsafe extern "C" fn(i16) -> *const c_void,
    reserved: *mut c_void,
}

/// What rendering uses.
struct Player {
    run: Running,
    initialized: bool,
    rate: f64,
    max_frames: u32,
    offline: bool,
    callbacks: Option<Callbacks>,
    /// What each bus plays in the block at `at`, and which were fetched.
    sound: Vec<[Vec<f32>; 2]>,
    at: Option<(f64, u32)>,
    fetched: u32,
    heard: Vec<Out>,
    now: Vec<(u32, In)>,
}

#[repr(C)]
pub struct Unit {
    interface: Interface,
    /// What the host knows this instance by.
    instance: AtomicPtr<c_void>,
    pub desc: AudioComponentDescription,
    pub plugin: Plugin,
    pub params: Vec<Param>,
    pub buses: Vec<String>,
    player: Mutex<Player>,
    /// For the next block.
    queue: Mutex<Vec<(u32, In)>>,
    listeners: Mutex<Vec<(u32, PropertyListener, usize)>>,
    notified: Mutex<Vec<(RenderNotify, usize)>>,
    last_error: Mutex<OSStatus>,
    pub preset: Mutex<(i32, String)>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// How a property's value is laid out: its size and whether it can be set.
type Info = Result<(u32, bool), OSStatus>;

impl Unit {
    pub fn boxed(plugin: Plugin, desc: AudioComponentDescription) -> *mut c_void {
        let (params, buses) = (plugin.param_list(), plugin.buses());
        let sound = buses.iter().map(|_| [Vec::new(), Vec::new()]).collect();
        let unit = Unit {
            interface: Interface { open, close, lookup, reserved: std::ptr::null_mut() },
            instance: AtomicPtr::default(),
            desc,
            plugin,
            params,
            buses,
            player: Mutex::new(Player {
                run: Running::default(),
                initialized: false,
                rate: 44100.0,
                max_frames: 1156,
                offline: false,
                callbacks: None,
                sound,
                at: None,
                fetched: 0,
                heard: Vec::new(),
                now: Vec::new(),
            }),
            queue: Mutex::default(),
            listeners: Mutex::default(),
            notified: Mutex::default(),
            last_error: Mutex::new(0),
            preset: Mutex::new((-1, "Untitled".into())),
        };
        Box::into_raw(Box::new(unit)).cast()
    }

    pub fn instance(&self) -> *mut c_void {
        self.instance.load(Ordering::Acquire)
    }

    fn start(&self, p: &mut Player) -> OSStatus {
        for c in p.sound.iter_mut().flatten() {
            c.clear();
            c.resize(p.max_frames as usize, 0.0);
        }
        p.at = None;
        p.initialized = self.plugin.activate(&mut p.run, p.rate, p.max_frames, p.offline);
        if p.initialized { 0 } else { error::FAILED_INITIALIZATION }
    }

    /// Tells the host's listeners that property `id` changed.
    pub fn changed(&self, id: u32, scope: u32, element: u32) {
        let to: Vec<_> = lock(&self.listeners).iter().filter(|l| l.0 == id).map(|l| (l.1, l.2)).collect();
        for (f, user) in to {
            unsafe { f(user as *mut c_void, self.instance(), id, scope, element) };
        }
    }

    /// The output bus `element`, of the global or output scope.
    fn output(&self, scope: u32, element: u32) -> Result<(), OSStatus> {
        match scope {
            scope::GLOBAL | scope::OUTPUT if (element as usize) < self.buses.len() => Ok(()),
            // An instrument without audio inputs.
            scope::GLOBAL | scope::OUTPUT | scope::INPUT => Err(error::INVALID_ELEMENT),
            _ => Err(error::INVALID_SCOPE),
        }
    }

    fn info(&self, id: u32, scope: u32, element: u32) -> Info {
        const PTR: u32 = size_of::<*const c_void>() as u32;
        let global = |r: (u32, bool)| match (scope, element) {
            (scope::GLOBAL, 0) => Ok(r),
            (scope::GLOBAL, _) => Err(error::INVALID_ELEMENT),
            _ => Err(error::INVALID_SCOPE),
        };
        match id {
            prop::STREAM_FORMAT => self.output(scope, element).map(|()| (size_of::<StreamDescription>() as u32, true)),
            own::SAMPLE_RATE => self.output(scope, element).map(|()| (8, true)),
            prop::ELEMENT_COUNT if scope <= scope::OUTPUT => Ok((4, false)),
            prop::ELEMENT_COUNT => Err(error::INVALID_SCOPE),
            // Parameters are the global scope's; the others have none.
            prop::PARAMETER_LIST if scope == scope::GLOBAL => Ok((4 * self.params.len() as u32, false)),
            prop::PARAMETER_LIST => Ok((0, false)),
            prop::PARAMETER_INFO => {
                // The element is the parameter's id.
                if scope != scope::GLOBAL {
                    return Err(error::INVALID_SCOPE);
                }
                self.param(element).map(|_| (size_of::<ParameterInfo>() as u32, false))
            }
            prop::LATENCY | prop::TAIL_TIME => global((8, false)),
            prop::SUPPORTED_NUM_CHANNELS => global((size_of::<ChannelInfo>() as u32, false)),
            prop::MAXIMUM_FRAMES_PER_SLICE | prop::OFFLINE_RENDER => global((4, true)),
            own::LAST_RENDER_ERROR | own::INSTRUMENT_COUNT => global((4, false)),
            own::SHOULD_ALLOCATE_BUFFER => self.output(scope, element).map(|()| (4, true)),
            prop::HOST_CALLBACKS => global((size_of::<Callbacks>() as u32, true)),
            own::SELF => global((PTR, false)),
            #[cfg(target_os = "macos")]
            _ => crate::mac::info(self, id, scope, element),
            #[cfg(not(target_os = "macos"))]
            _ => Err(error::INVALID_PROPERTY),
        }
    }

    fn param(&self, id: u32) -> Result<&Param, OSStatus> {
        self.params.iter().find(|p| p.id == id).ok_or(error::INVALID_PARAMETER)
    }

    /// Writes property `id` to `out`, which has room for `info`'s size.
    #[cfg_attr(not(target_os = "macos"), allow(unused_variables))]
    unsafe fn get(&self, id: u32, scope: u32, element: u32, out: *mut c_void) -> Result<(), OSStatus> {
        unsafe fn put<T>(out: *mut c_void, v: T) {
            unsafe { out.cast::<T>().write_unaligned(v) };
        }
        unsafe {
            match id {
                prop::STREAM_FORMAT => put(out, StreamDescription { sample_rate: lock(&self.player).rate, ..StreamDescription::floats(0, 2) }),
                own::SAMPLE_RATE => put(out, lock(&self.player).rate),
                prop::ELEMENT_COUNT => put(out, [1, 0, self.buses.len() as u32][scope as usize]),
                prop::PARAMETER_LIST if scope == scope::GLOBAL => {
                    for (i, p) in self.params.iter().enumerate() {
                        put(out.cast::<u32>().add(i).cast(), p.id);
                    }
                }
                prop::PARAMETER_LIST => {}
                prop::LATENCY => put(out, f64::from(self.plugin.latency()) / lock(&self.player).rate),
                prop::TAIL_TIME => put(out, 0.0f64),
                prop::SUPPORTED_NUM_CHANNELS => put(out, ChannelInfo { ins: 0, outs: 2 }),
                prop::MAXIMUM_FRAMES_PER_SLICE => put(out, lock(&self.player).max_frames),
                prop::OFFLINE_RENDER => put(out, u32::from(lock(&self.player).offline)),
                own::LAST_RENDER_ERROR => put(out, std::mem::take(&mut *lock(&self.last_error))),
                own::INSTRUMENT_COUNT => put(out, 0u32),
                own::SHOULD_ALLOCATE_BUFFER => put(out, 1u32),
                prop::HOST_CALLBACKS => return Err(error::PARAM),
                own::SELF => put(out, self as *const Unit),
                #[cfg(target_os = "macos")]
                _ => return crate::mac::get(self, id, element, out),
                #[cfg(not(target_os = "macos"))]
                _ => return Err(error::INVALID_PROPERTY),
            }
        }
        Ok(())
    }

    unsafe fn set(&self, id: u32, scope: u32, element: u32, data: *const c_void, size: u32) -> Result<(), OSStatus> {
        let (wanted, writable) = self.info(id, scope, element)?;
        if !writable {
            return Err(error::PROPERTY_NOT_WRITABLE);
        }
        if id == prop::HOST_CALLBACKS {
            // Older hosts have fewer of them.
            let mut given = [0usize; size_of::<Callbacks>() / size_of::<usize>()];
            let n = (size as usize).min(size_of_val(&given));
            if !data.is_null() {
                unsafe { std::ptr::copy_nonoverlapping(data.cast::<u8>(), given.as_mut_ptr().cast(), n) };
            }
            // SAFETY: pointers, each null or the function of its place.
            lock(&self.player).callbacks = Some(unsafe { std::mem::transmute::<[usize; 5], Callbacks>(given) });
            return Ok(());
        }
        if data.is_null() || size < wanted {
            return Err(error::INVALID_PROPERTY_VALUE);
        }
        let rate = |to: f64| {
            let mut p = lock(&self.player);
            if to == p.rate {
                return Ok(());
            }
            if p.initialized {
                return Err(error::INITIALIZED);
            }
            if !(1000.0..=1_000_000.0).contains(&to) {
                return Err(error::FORMAT_NOT_SUPPORTED);
            }
            p.rate = to;
            drop(p);
            // All buses play at one rate.
            for bus in 0..self.buses.len() as u32 {
                self.changed(prop::STREAM_FORMAT, scope::OUTPUT, bus);
                self.changed(own::SAMPLE_RATE, scope::OUTPUT, bus);
            }
            Ok(())
        };
        unsafe {
            match id {
                prop::STREAM_FORMAT => {
                    let f = data.cast::<StreamDescription>().read_unaligned();
                    let wanted = StreamDescription { sample_rate: f.sample_rate, reserved: f.reserved, ..StreamDescription::floats(0, 2) };
                    if f != wanted {
                        return Err(error::FORMAT_NOT_SUPPORTED);
                    }
                    rate(f.sample_rate)
                }
                own::SAMPLE_RATE => rate(data.cast::<f64>().read_unaligned()),
                prop::MAXIMUM_FRAMES_PER_SLICE => {
                    let n = data.cast::<u32>().read_unaligned();
                    let mut p = lock(&self.player);
                    if n == p.max_frames {
                        return Ok(());
                    }
                    if p.initialized {
                        return Err(error::INITIALIZED);
                    }
                    if n == 0 || n > 1 << 20 {
                        return Err(error::INVALID_PROPERTY_VALUE);
                    }
                    p.max_frames = n;
                    drop(p);
                    self.changed(id, scope::GLOBAL, 0);
                    Ok(())
                }
                prop::OFFLINE_RENDER => {
                    let on = data.cast::<u32>().read_unaligned() != 0;
                    let mut p = lock(&self.player);
                    if on != p.offline {
                        p.offline = on;
                        if p.initialized && self.start(&mut p) != 0 {
                            return Err(error::FAILED_INITIALIZATION);
                        }
                    }
                    Ok(())
                }
                // Buffers are always there.
                own::SHOULD_ALLOCATE_BUFFER => Ok(()),
                #[cfg(target_os = "macos")]
                _ => crate::mac::set(self, id, data),
                #[cfg(not(target_os = "macos"))]
                _ => Err(error::INVALID_PROPERTY),
            }
        }
    }

    pub fn value(&self, id: u32) -> Option<f64> {
        let waiting = lock(&self.queue).iter().rev().find_map(|e| match e.1 {
            In::Param(k, v) if k == id => Some(v),
            _ => None,
        });
        waiting.or_else(|| self.plugin.value(id))
    }

    /// Parameter changes that wait for a block reach the plugin now, unless one is being played.
    pub fn settle(&self) {
        let Ok(p) = self.player.try_lock() else { return };
        let mut waiting = lock(&self.queue);
        let (now, later): (Vec<_>, Vec<_>) = waiting.drain(..).partition(|e| matches!(e.1, In::Param(..)));
        *waiting = later;
        drop(waiting);
        if !now.is_empty() {
            self.plugin.flush(&p.run, &now, &mut Vec::new());
        }
    }

    /// Where the host's song is.
    fn transport(&self, c: Option<Callbacks>) -> clap_event_transport {
        // SAFETY: numbers, for which 0 is a value.
        let mut t: clap_event_transport = unsafe { std::mem::zeroed() };
        t.header = clap_event_header { size: size_of::<clap_event_transport>() as u32, time: 0, space_id: CLAP_CORE_EVENT_SPACE_ID, type_: CLAP_EVENT_TRANSPORT, flags: 0 };
        let Some(c) = c else { return t };
        let beats = |b: f64| (b * CLAP_BEATTIME_FACTOR as f64).round() as i64;
        unsafe {
            let (mut beat, mut tempo) = (0.0, 0.0);
            if c.beat.is_some_and(|f| f(c.user, &mut beat, &mut tempo) == 0) {
                t.flags |= CLAP_TRANSPORT_HAS_BEATS_TIMELINE;
                t.song_pos_beats = beats(beat);
                if tempo > 0.0 {
                    t.flags |= CLAP_TRANSPORT_HAS_TEMPO;
                    t.tempo = tempo;
                }
            }
            let (mut to_beat, mut above, mut below, mut bar) = (0, 0.0, 0, 0.0);
            if c.time.is_some_and(|f| f(c.user, &mut to_beat, &mut above, &mut below, &mut bar) == 0) && above > 0.0 && below > 0 {
                t.flags |= CLAP_TRANSPORT_HAS_TIME_SIGNATURE;
                (t.tsig_num, t.tsig_denom, t.bar_start) = (above as u16, below as u16, beats(bar));
                t.bar_number = (bar * f64::from(below) / 4.0 / f64::from(above)).round() as i32;
            }
            let (mut playing, mut recording, mut jumped, mut sample) = (0, 0, 0, 0.0);
            let (mut cycling, mut from, mut to) = (0, 0.0, 0.0);
            let known = c.transport2.is_some_and(|f| f(c.user, &mut playing, &mut recording, &mut jumped, &mut sample, &mut cycling, &mut from, &mut to) == 0)
                || c.transport.is_some_and(|f| f(c.user, &mut playing, &mut jumped, &mut sample, &mut cycling, &mut from, &mut to) == 0);
            if known && playing != 0 {
                t.flags |= CLAP_TRANSPORT_IS_PLAYING;
            }
            if known && cycling != 0 && to > from {
                t.flags |= CLAP_TRANSPORT_IS_LOOP_ACTIVE;
                (t.loop_start_beats, t.loop_end_beats) = (beats(from), beats(to));
            }
        }
        t
    }

    unsafe fn render(&self, time: *const TimeStamp, bus: u32, frames: u32, data: *mut BufferList) -> OSStatus {
        let mut p = lock(&self.player);
        if !p.initialized {
            return error::UNINITIALIZED;
        }
        if bus as usize >= p.sound.len() {
            return error::INVALID_ELEMENT;
        }
        if frames > p.max_frames {
            return error::TOO_MANY_FRAMES;
        }
        if data.is_null() || unsafe { (*data).count } != 2 {
            return error::PARAM;
        }
        // The buses are fetched one by one for the same block.
        let at = unsafe { time.as_ref() }.map(|t| (t.sample_time, frames));
        if at.is_none() || p.at != at || p.fetched >> bus & 1 != 0 {
            let p = &mut *p;
            p.now.clear();
            p.now.append(&mut lock(&self.queue));
            for e in &mut p.now {
                e.0 = e.0.min(frames.saturating_sub(1));
            }
            // Stable: messages for one moment keep their order.
            p.now.sort_by_key(|e| e.0);
            for c in p.sound.iter_mut().flatten() {
                c[..frames as usize].fill(0.0);
            }
            p.heard.clear();
            let t = self.transport(p.callbacks);
            if !self.plugin.process(&mut p.run, frames, &t, &p.now, &mut p.sound, &mut p.heard) {
                for c in p.sound.iter_mut().flatten() {
                    c[..frames as usize].fill(0.0);
                }
            }
            #[cfg(target_os = "macos")]
            for &e in &p.heard {
                crate::mac::tell(self, e);
            }
            (p.at, p.fetched) = (at, 0);
        }
        p.fetched |= 1 << bus;
        for (side, sound) in p.sound[bus as usize].iter_mut().enumerate() {
            // SAFETY: a list of two buffers, which a host leaves empty to be given this side's.
            let b = unsafe { &mut *(&raw mut (*data).buffers).cast::<AudioBuffer>().add(side) };
            if b.data.is_null() {
                b.data = sound.as_mut_ptr().cast();
            } else if b.bytes < 4 * frames {
                return error::PARAM;
            } else {
                unsafe { std::ptr::copy_nonoverlapping(sound.as_ptr(), b.data.cast(), frames as usize) };
            }
            (b.channels, b.bytes) = (1, 4 * frames);
        }
        0
    }
}

impl Drop for Unit {
    fn drop(&mut self) {
        let p = self.player.get_mut().unwrap_or_else(|e| e.into_inner());
        self.plugin.deactivate(&mut p.run);
    }
}

fn status(r: Result<(), OSStatus>) -> OSStatus {
    r.err().unwrap_or(0)
}

unsafe extern "C" fn open(u: *mut Unit, instance: *mut c_void) -> OSStatus {
    let u = unsafe { &*u };
    u.instance.store(instance, Ordering::Release);
    #[cfg(target_os = "macos")]
    crate::mac::opened(u);
    0
}

unsafe extern "C" fn close(u: *mut Unit) -> OSStatus {
    #[cfg(target_os = "macos")]
    crate::mac::closing(unsafe { &*u });
    drop(unsafe { Box::from_raw(u) });
    0
}

unsafe extern "C" fn initialize(u: &Unit) -> OSStatus {
    let mut p = lock(&u.player);
    if p.initialized { 0 } else { u.start(&mut p) }
}

unsafe extern "C" fn uninitialize(u: &Unit) -> OSStatus {
    let mut p = lock(&u.player);
    u.plugin.deactivate(&mut p.run);
    p.initialized = false;
    0
}

unsafe extern "C" fn get_property_info(u: &Unit, id: u32, scope: u32, element: u32, size: *mut u32, writable: *mut u8) -> OSStatus {
    match u.info(id, scope, element) {
        Ok((n, w)) => {
            if let Some(s) = unsafe { size.as_mut() } {
                *s = n;
            }
            if let Some(o) = unsafe { writable.as_mut() } {
                *o = u8::from(w);
            }
            0
        }
        Err(e) => e,
    }
}

unsafe extern "C" fn get_property(u: &Unit, id: u32, scope: u32, element: u32, data: *mut c_void, size: *mut u32) -> OSStatus {
    u.plugin.main_thread();
    let Some(size) = (unsafe { size.as_mut() }) else { return error::PARAM };
    let n = match u.info(id, scope, element) {
        Ok((n, _)) => n,
        Err(e) => return e,
    };
    // Without a place for it, its size is asked for.
    if data.is_null() {
        *size = n;
        return 0;
    }
    if *size < n {
        return error::PARAM;
    }
    *size = n;
    status(unsafe { u.get(id, scope, element, data) })
}

unsafe extern "C" fn set_property(u: &Unit, id: u32, scope: u32, element: u32, data: *const c_void, size: u32) -> OSStatus {
    u.plugin.main_thread();
    status(unsafe { u.set(id, scope, element, data, size) })
}

unsafe extern "C" fn add_property_listener(u: &Unit, id: u32, f: Option<PropertyListener>, user: *mut c_void) -> OSStatus {
    let Some(f) = f else { return error::PARAM };
    lock(&u.listeners).push((id, f, user as usize));
    0
}

unsafe extern "C" fn remove_property_listener(u: &Unit, id: u32, f: Option<PropertyListener>) -> OSStatus {
    lock(&u.listeners).retain(|l| l.0 != id || Some(l.1 as usize) != f.map(|f| f as usize));
    0
}

unsafe extern "C" fn remove_property_listener_for(u: &Unit, id: u32, f: Option<PropertyListener>, user: *mut c_void) -> OSStatus {
    lock(&u.listeners).retain(|l| l.0 != id || Some(l.1 as usize) != f.map(|f| f as usize) || l.2 != user as usize);
    0
}

unsafe extern "C" fn add_render_notify(u: &Unit, f: Option<RenderNotify>, user: *mut c_void) -> OSStatus {
    let Some(f) = f else { return error::PARAM };
    lock(&u.notified).push((f, user as usize));
    0
}

unsafe extern "C" fn remove_render_notify(u: &Unit, f: Option<RenderNotify>, user: *mut c_void) -> OSStatus {
    lock(&u.notified).retain(|n| Some(n.0 as usize) != f.map(|f| f as usize) || n.1 != user as usize);
    0
}

unsafe extern "C" fn get_parameter(u: &Unit, id: u32, scope: u32, _element: u32, out: *mut f32) -> OSStatus {
    if scope != scope::GLOBAL {
        return error::INVALID_SCOPE;
    }
    match (u.param(id).ok().and_then(|_| u.value(id)), unsafe { out.as_mut() }) {
        (_, None) => error::PARAM,
        (None, _) => error::INVALID_PARAMETER,
        (Some(v), Some(out)) => {
            *out = v as f32;
            0
        }
    }
}

unsafe extern "C" fn set_parameter(u: &Unit, id: u32, scope: u32, _element: u32, v: f32, offset: u32) -> OSStatus {
    if scope != scope::GLOBAL {
        return error::INVALID_SCOPE;
    }
    let p = match u.param(id) {
        Ok(p) => p,
        Err(e) => return e,
    };
    if v.is_nan() {
        return error::INVALID_PARAMETER;
    }
    lock(&u.queue).push((offset, In::Param(id, f64::from(v).clamp(p.min, p.max))));
    if offset == 0 {
        u.settle();
    }
    0
}

/// `AudioUnitParameterEvent`.
#[repr(C)]
pub struct ParameterEvent {
    scope: u32,
    element: u32,
    id: u32,
    /// 1: a value at an offset; 2: a ramp.
    kind: u32,
    values: [u32; 4],
}

unsafe extern "C" fn schedule_parameters(u: &Unit, events: *const ParameterEvent, n: u32) -> OSStatus {
    if events.is_null() {
        return error::PARAM;
    }
    for e in unsafe { std::slice::from_raw_parts(events, n as usize) } {
        let v = e.values;
        // A ramp goes to its end value where it ends.
        let (offset, value) = if e.kind == 2 { (v[0].saturating_add(v[1]), v[3]) } else { (v[0], v[1]) };
        let r = unsafe { set_parameter(u, e.id, e.scope, e.element, f32::from_bits(value), offset.max(1)) };
        if r != 0 {
            return r;
        }
    }
    0
}

unsafe extern "C" fn render(u: &Unit, flags: *mut u32, time: *const TimeStamp, bus: u32, frames: u32, data: *mut BufferList) -> OSStatus {
    let to: Vec<_> = lock(&u.notified).clone();
    let tell = |when: u32| {
        for &(f, user) in &to {
            let mut with = unsafe { flags.as_ref() }.copied().unwrap_or(0) | when;
            unsafe { f(user as *mut c_void, &mut with, time, bus, frames, data.cast()) };
        }
    };
    tell(PRE_RENDER);
    let r = unsafe { u.render(time, bus, frames, data) };
    if r != 0 {
        let mut last = lock(&u.last_error);
        if *last == 0 {
            *last = r;
            drop(last);
            u.changed(own::LAST_RENDER_ERROR, scope::GLOBAL, 0);
        }
    }
    tell(POST_RENDER);
    r
}

unsafe extern "C" fn reset(u: &Unit, _scope: u32, _element: u32) -> OSStatus {
    let mut p = lock(&u.player);
    lock(&u.queue).retain(|e| matches!(e.1, In::Param(..)));
    p.at = None;
    u.plugin.reset(&p.run);
    0
}

unsafe extern "C" fn midi_event(u: &Unit, status: u32, a: u32, b: u32, offset: u32) -> OSStatus {
    lock(&u.queue).push((offset, In::Midi([status as u8, a as u8 & 127, b as u8 & 127])));
    0
}

unsafe extern "C" fn sys_ex(_u: &Unit, _data: *const u8, _n: u32) -> OSStatus {
    0
}

unsafe extern "C" fn lookup(n: i16) -> *const c_void {
    use select::*;
    match n {
        INITIALIZE => initialize as *const c_void,
        UNINITIALIZE => uninitialize as *const c_void,
        GET_PROPERTY_INFO => get_property_info as *const c_void,
        GET_PROPERTY => get_property as *const c_void,
        SET_PROPERTY => set_property as *const c_void,
        GET_PARAMETER => get_parameter as *const c_void,
        SET_PARAMETER => set_parameter as *const c_void,
        RESET => reset as *const c_void,
        ADD_PROPERTY_LISTENER => add_property_listener as *const c_void,
        REMOVE_PROPERTY_LISTENER => remove_property_listener as *const c_void,
        REMOVE_PROPERTY_LISTENER_WITH_USER_DATA => remove_property_listener_for as *const c_void,
        RENDER => render as *const c_void,
        ADD_RENDER_NOTIFY => add_render_notify as *const c_void,
        REMOVE_RENDER_NOTIFY => remove_render_notify as *const c_void,
        SCHEDULE_PARAMETERS => schedule_parameters as *const c_void,
        MIDI_EVENT => midi_event as *const c_void,
        SYS_EX => sys_ex as *const c_void,
        _ => std::ptr::null(),
    }
}
