// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The CLAP plugin inside, and the host it sees.

use std::cell::Cell;
use std::ffi::{CStr, c_char, c_void};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use clap_sys::audio_buffer::clap_audio_buffer;
use clap_sys::entry::clap_plugin_entry;
use clap_sys::events::*;
use clap_sys::ext::audio_ports::{CLAP_EXT_AUDIO_PORTS, clap_audio_port_info, clap_plugin_audio_ports};
use clap_sys::ext::gui::{CLAP_EXT_GUI, clap_plugin_gui};
use clap_sys::ext::latency::{CLAP_EXT_LATENCY, clap_plugin_latency};
use clap_sys::ext::params::*;
use clap_sys::ext::render::{CLAP_EXT_RENDER, CLAP_RENDER_OFFLINE, CLAP_RENDER_REALTIME, clap_plugin_render};
use clap_sys::ext::state::{CLAP_EXT_STATE, clap_plugin_state};
use clap_sys::ext::thread_check::{CLAP_EXT_THREAD_CHECK, clap_host_thread_check};
use clap_sys::factory::plugin_factory::{CLAP_PLUGIN_FACTORY_ID, clap_plugin_factory};
use clap_sys::host::clap_host;
use clap_sys::plugin::clap_plugin;
use clap_sys::process::clap_process;
use clap_sys::stream::{clap_istream, clap_ostream};
use clap_sys::version::CLAP_VERSION;

/// An event to the plugin: a MIDI message, or a parameter's new value.
#[derive(Clone, Copy)]
pub enum In {
    Midi([u8; 3]),
    Param(u32, f64),
}

/// What a parameter did in the plugin's own editor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Out {
    Value(u32),
    Begin(u32),
    End(u32),
}

pub struct Param {
    pub id: u32,
    pub name: String,
    pub min: f64,
    pub max: f64,
    pub default: f64,
    pub stepped: bool,
}

pub struct Plugin {
    raw: *const clap_plugin,
    /// The plugin keeps its address.
    _host: Box<clap_host>,
    audio_ports: *const clap_plugin_audio_ports,
    params: *const clap_plugin_params,
    state: *const clap_plugin_state,
    render: *const clap_plugin_render,
    latency: *const clap_plugin_latency,
    pub gui: *const clap_plugin_gui,
}

/// What the audio thread's calls share. `Unit` keeps it behind a lock, so that they come one at a time; the others
/// (a save, which may take a while) go on beside them.
#[derive(Default)]
pub struct Running {
    active: bool,
    processing: bool,
    steady: i64,
}

// SAFETY: CLAP's thread rules are kept through `Running`.
unsafe impl Send for Plugin {}
unsafe impl Sync for Plugin {}

thread_local!(static RENDERING: Cell<bool> = const { Cell::new(false) });

static THREADS: clap_host_thread_check = clap_host_thread_check { is_main_thread: Some(is_main), is_audio_thread: Some(is_audio) };

/// An Audio Unit is made, asked and set on whatever thread its host likes: all but the rendering one count as the main.
unsafe extern "C" fn is_main(_: *const clap_host) -> bool {
    !RENDERING.get()
}
unsafe extern "C" fn is_audio(_: *const clap_host) -> bool {
    RENDERING.get()
}
unsafe extern "C" fn extension(_: *const clap_host, id: *const c_char) -> *const c_void {
    if unsafe { CStr::from_ptr(id) } == CLAP_EXT_THREAD_CHECK { (&raw const THREADS).cast() } else { std::ptr::null() }
}
unsafe extern "C" fn nothing(_: *const clap_host) {}
/// `Plugin::main_thread` is due.
unsafe extern "C" fn callback(host: *const clap_host) {
    let wanted = unsafe { &*(*host).host_data.cast::<AtomicBool>() };
    wanted.store(true, Ordering::Release);
}

fn text(s: &[c_char]) -> String {
    let b: Vec<u8> = s.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
    String::from_utf8_lossy(&b).into_owned()
}

/// Calls `f` of the interface `$t`, if the plugin has both.
macro_rules! call {
    ($t:expr, $f:ident($($a:expr),*)) => {
        unsafe { $t.as_ref() }.and_then(|t| t.$f).map(|f| unsafe { f($($a),*) })
    };
}

impl Plugin {
    /// # Safety
    /// `entry` is valid for as long as the library is loaded.
    pub unsafe fn new(entry: *const clap_plugin_entry, id: &CStr) -> Option<Plugin> {
        static STARTED: Mutex<bool> = Mutex::new(false);
        let e = unsafe { entry.as_ref() }?;
        {
            let mut started = STARTED.lock().ok()?;
            if !*started {
                *started = unsafe { e.init?(c"".as_ptr()) };
            }
            if !*started {
                return None;
            }
        }
        let factory = unsafe { e.get_factory?(CLAP_PLUGIN_FACTORY_ID.as_ptr()).cast::<clap_plugin_factory>().as_ref() }?;
        let host = Box::new(clap_host {
            clap_version: CLAP_VERSION,
            host_data: Box::into_raw(Box::new(AtomicBool::new(false))).cast(),
            name: c"Audio Unit".as_ptr(),
            vendor: c"Lemon Studio".as_ptr(),
            url: c"".as_ptr(),
            version: c"1".as_ptr(),
            get_extension: Some(extension),
            request_restart: Some(nothing),
            request_process: Some(nothing),
            request_callback: Some(callback),
        });
        let raw = unsafe { factory.create_plugin?(factory, &*host, id.as_ptr()) };
        let p = unsafe { raw.as_ref() }?;
        if !unsafe { p.init?(raw) } {
            return None;
        }
        let get = |id: &CStr| p.get_extension.map_or(std::ptr::null(), |f| unsafe { f(raw, id.as_ptr()) });
        Some(Plugin {
            raw,
            _host: host,
            audio_ports: get(CLAP_EXT_AUDIO_PORTS).cast(),
            params: get(CLAP_EXT_PARAMS).cast(),
            state: get(CLAP_EXT_STATE).cast(),
            render: get(CLAP_EXT_RENDER).cast(),
            latency: get(CLAP_EXT_LATENCY).cast(),
            gui: get(CLAP_EXT_GUI).cast(),
        })
    }

    pub fn raw(&self) -> *const clap_plugin {
        self.raw
    }

    /// Runs what the plugin asked to have run outside the audio thread.
    pub fn main_thread(&self) {
        let wanted = unsafe { &*self._host.host_data.cast::<AtomicBool>() };
        if wanted.swap(false, Ordering::AcqRel)
            && let Some(f) = unsafe { (*self.raw).on_main_thread }
        {
            unsafe { f(self.raw) };
        }
    }

    /// The names of the output buses; all are stereo.
    pub fn buses(&self) -> Vec<String> {
        let n = call!(self.audio_ports, count(self.raw, false)).unwrap_or(0);
        (0..n)
            .map(|i| {
                let mut info: clap_audio_port_info = unsafe { std::mem::zeroed() };
                call!(self.audio_ports, get(self.raw, i, false, &mut info));
                text(&info.name)
            })
            .collect()
    }

    pub fn param_list(&self) -> Vec<Param> {
        let n = call!(self.params, count(self.raw)).unwrap_or(0);
        (0..n)
            .filter_map(|i| {
                let mut p: clap_param_info = unsafe { std::mem::zeroed() };
                if !call!(self.params, get_info(self.raw, i, &mut p)).unwrap_or(false) || p.flags & (CLAP_PARAM_IS_HIDDEN | CLAP_PARAM_IS_BYPASS) != 0 {
                    return None;
                }
                Some(Param { id: p.id, name: text(&p.name), min: p.min_value, max: p.max_value, default: p.default_value, stepped: p.flags & CLAP_PARAM_IS_STEPPED != 0 })
            })
            .collect()
    }

    pub fn value(&self, id: u32) -> Option<f64> {
        let mut v = 0.0;
        call!(self.params, get_value(self.raw, id, &mut v)).unwrap_or(false).then_some(v)
    }

    pub fn value_text(&self, id: u32, v: f64) -> Option<String> {
        let mut out = [0 as c_char; 256];
        call!(self.params, value_to_text(self.raw, id, v, out.as_mut_ptr(), out.len() as u32)).unwrap_or(false).then(|| text(&out))
    }

    pub fn latency(&self) -> u32 {
        call!(self.latency, get(self.raw)).unwrap_or(0)
    }

    pub fn save(&self) -> Option<Vec<u8>> {
        unsafe extern "C" fn write(s: *const clap_ostream, data: *const c_void, n: u64) -> i64 {
            let to = unsafe { &mut *(*s).ctx.cast::<Vec<u8>>() };
            to.extend_from_slice(unsafe { std::slice::from_raw_parts(data.cast::<u8>(), n as usize) });
            n as i64
        }
        let mut out: Vec<u8> = Vec::new();
        let s = clap_ostream { ctx: (&raw mut out).cast(), write: Some(write) };
        call!(self.state, save(self.raw, &s)).unwrap_or(false).then_some(out)
    }

    pub fn load(&self, data: &[u8]) -> bool {
        unsafe extern "C" fn read(s: *const clap_istream, to: *mut c_void, n: u64) -> i64 {
            let left = unsafe { &mut *(*s).ctx.cast::<&[u8]>() };
            let n = left.len().min(n as usize);
            unsafe { std::ptr::copy_nonoverlapping(left.as_ptr(), to.cast(), n) };
            *left = &left[n..];
            n as i64
        }
        let mut left = data;
        let s = clap_istream { ctx: (&raw mut left).cast(), read: Some(read) };
        call!(self.state, load(self.raw, &s)).unwrap_or(false)
    }

    pub fn activate(&self, run: &mut Running, rate: f64, frames: u32, offline: bool) -> bool {
        self.deactivate(run);
        call!(self.render, set(self.raw, if offline { CLAP_RENDER_OFFLINE } else { CLAP_RENDER_REALTIME }));
        run.active = unsafe { (*self.raw).activate.is_some_and(|f| f(self.raw, rate, 1, frames)) };
        run.active
    }

    pub fn deactivate(&self, run: &mut Running) {
        if run.processing {
            on_audio_thread(|| unsafe { (*self.raw).stop_processing.inspect(|f| f(self.raw)) });
            run.processing = false;
        }
        if run.active {
            unsafe { (*self.raw).deactivate.inspect(|f| f(self.raw)) };
            run.active = false;
        }
    }

    pub fn reset(&self, run: &Running) {
        if run.active {
            on_audio_thread(|| unsafe { (*self.raw).reset.inspect(|f| f(self.raw)) });
        }
    }

    /// Hands the plugin `events` without playing.
    pub fn flush(&self, run: &Running, events: &[(u32, In)], out: &mut Vec<Out>) {
        let list = Events::new(events);
        let (i, o) = (list.input(), output(out));
        let give = || {
            call!(self.params, flush(self.raw, &i, &o));
        };
        if run.active { on_audio_thread(give) } else { give() }
    }

    /// Plays `frames` frames into `buses`, each a left and a right channel.
    pub fn process(&self, run: &mut Running, frames: u32, transport: &clap_event_transport, events: &[(u32, In)], buses: &mut [[Vec<f32>; 2]], out: &mut Vec<Out>) -> bool {
        let list = Events::new(events);
        let (i, o) = (list.input(), output(out));
        let mut channels: Vec<[*mut f32; 2]> = buses.iter_mut().map(|b| b.each_mut().map(|c| c.as_mut_ptr())).collect();
        let mut outs: Vec<clap_audio_buffer> = channels
            .iter_mut()
            .map(|c| clap_audio_buffer { data32: c.as_mut_ptr(), data64: std::ptr::null_mut(), channel_count: 2, latency: 0, constant_mask: 0 })
            .collect();
        let p = clap_process {
            steady_time: run.steady,
            frames_count: frames,
            transport,
            audio_inputs: std::ptr::null(),
            audio_outputs: outs.as_mut_ptr(),
            audio_inputs_count: 0,
            audio_outputs_count: outs.len() as u32,
            in_events: &i,
            out_events: &o,
        };
        run.steady += i64::from(frames);
        on_audio_thread(|| unsafe {
            if !run.processing {
                run.processing = (*self.raw).start_processing.is_none_or(|f| f(self.raw));
            }
            // 0 is an error.
            run.processing && (*self.raw).process.is_some_and(|f| f(self.raw, &p) != 0)
        })
    }
}

impl Drop for Plugin {
    fn drop(&mut self) {
        unsafe {
            (*self.raw).destroy.inspect(|f| f(self.raw));
            drop(Box::from_raw(self._host.host_data.cast::<AtomicBool>()));
        }
    }
}

fn on_audio_thread<T>(f: impl FnOnce() -> T) -> T {
    let was = RENDERING.replace(true);
    let r = f();
    RENDERING.set(was);
    r
}

union Event {
    head: clap_event_header,
    midi: clap_event_midi,
    param: clap_event_param_value,
}

/// Events in the order they are due.
struct Events(Vec<Event>);

impl Events {
    fn new(from: &[(u32, In)]) -> Events {
        let head = |size: usize, time, type_| clap_event_header { size: size as u32, time, space_id: CLAP_CORE_EVENT_SPACE_ID, type_, flags: 0 };
        Events(
            from.iter()
                .map(|&(at, e)| match e {
                    In::Midi(data) => Event { midi: clap_event_midi { header: head(size_of::<clap_event_midi>(), at, CLAP_EVENT_MIDI), port_index: 0, data } },
                    In::Param(param_id, value) => Event {
                        param: clap_event_param_value {
                            header: head(size_of::<clap_event_param_value>(), at, CLAP_EVENT_PARAM_VALUE),
                            param_id,
                            cookie: std::ptr::null_mut(),
                            note_id: -1,
                            port_index: -1,
                            channel: -1,
                            key: -1,
                            value,
                        },
                    },
                })
                .collect(),
        )
    }

    /// Valid while `self` is.
    fn input(&self) -> clap_input_events {
        unsafe extern "C" fn size(l: *const clap_input_events) -> u32 {
            unsafe { (*(*l).ctx.cast::<Vec<Event>>()).len() as u32 }
        }
        unsafe extern "C" fn get(l: *const clap_input_events, i: u32) -> *const clap_event_header {
            unsafe { (&*(*l).ctx.cast::<Vec<Event>>()).get(i as usize).map_or(std::ptr::null(), |e| &raw const e.head) }
        }
        clap_input_events { ctx: (&raw const self.0).cast_mut().cast(), size: Some(size), get: Some(get) }
    }
}

/// Valid while `to` is.
fn output(to: &mut Vec<Out>) -> clap_output_events {
    unsafe extern "C" fn push(l: *const clap_output_events, e: *const clap_event_header) -> bool {
        let to = unsafe { &mut *(*l).ctx.cast::<Vec<Out>>() };
        let h = unsafe { &*e };
        if h.space_id == CLAP_CORE_EVENT_SPACE_ID {
            match h.type_ {
                CLAP_EVENT_PARAM_VALUE => to.push(Out::Value(unsafe { (*e.cast::<clap_event_param_value>()).param_id })),
                CLAP_EVENT_PARAM_GESTURE_BEGIN => to.push(Out::Begin(unsafe { (*e.cast::<clap_event_param_gesture>()).param_id })),
                CLAP_EVENT_PARAM_GESTURE_END => to.push(Out::End(unsafe { (*e.cast::<clap_event_param_gesture>()).param_id })),
                _ => {}
            }
        }
        true
    }
    clap_output_events { ctx: (to as *mut Vec<Out>).cast(), try_push: Some(push) }
}
