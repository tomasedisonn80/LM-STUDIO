// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Hosting one unit: Lemon Studio's plugin interface over the version 2 calls.

use std::cell::UnsafeCell;
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use os_engine::{EffectInput, TransportInfo};
use os_host::{Descriptor, ParamEvent};

use crate::abi::*;
use crate::id::{split_name, version_text, Code};
use crate::sys::{self, *};

/// The longest piece a unit is asked for at once.
const MAX_FRAMES: u32 = 4096;
/// Automation inside a block splits it into pieces of at least this many frames.
const MIN_SPLIT: u32 = 32;
const MAX_NOTES: usize = 4096;
const MAX_AUTO: usize = 4096;
/// Extra input and output buses offered.
const MAX_BUSES: u32 = 32;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A `.component` bundle and the units in it.
pub struct Component {
    path: PathBuf,
    units: Vec<Listed>,
    plugins: Vec<Descriptor>,
}

// SAFETY: the component handles are the system's, usable from any thread, and never change.
unsafe impl Send for Component {}
unsafe impl Sync for Component {}

impl Component {
    pub fn load(path: &Path) -> Result<Arc<Component>, String> {
        let units = sys::list(path)?;
        let plugins = units
            .iter()
            .map(|u| {
                let (vendor, name) = split_name(&u.name);
                Descriptor {
                    format: os_host::Format::Au,
                    id: u.code.id(),
                    name: if name.is_empty() { u.code.id() } else { name },
                    vendor,
                    version: version_text(u.version),
                    features: match u.code.role() {
                        os_host::Kind::Instrument => vec!["Instrument".into()],
                        os_host::Kind::Effect => vec!["Fx".into()],
                        os_host::Kind::Other => Vec::new(),
                    },
                    kind: u.code.role(),
                    path: path.to_path_buf(),
                }
            })
            .collect();
        Ok(Arc::new(Component { path: path.to_path_buf(), units, plugins }))
    }
}

impl os_host::Library for Component {
    fn path(&self) -> &Path {
        &self.path
    }

    fn plugins(&self) -> &[Descriptor] {
        &self.plugins
    }

    fn create(self: Arc<Self>, id: &str) -> Result<os_host::SharedPlugin, String> {
        let guard = Arc::default();
        let plugin = os_host::guard::call(&guard, || Plugin::new(&self, id)).map_err(|c| os_host::guard::stopped_text(id, c))??;
        Ok(os_host::share(plugin, guard))
    }
}

/// The unit, let go when dropped.
struct Unit(AudioUnit);

impl Unit {
    fn get<T: Default>(&self, id: u32, scope: u32, element: u32) -> Option<T> {
        let mut v = T::default();
        let mut size = size_of::<T>() as u32;
        // SAFETY: room for the property's type, whose size the unit may only shorten.
        let e = unsafe { AudioUnitGetProperty(self.0, id, scope, element, (&mut v as *mut T).cast(), &mut size) };
        (e == 0 && size as usize == size_of::<T>()).then_some(v)
    }

    fn set<T>(&self, id: u32, scope: u32, element: u32, v: &T) -> bool {
        // SAFETY: the property's own type; the unit copies it.
        unsafe { AudioUnitSetProperty(self.0, id, scope, element, (v as *const T).cast(), size_of::<T>() as u32) == 0 }
    }

    /// A property that is a list of `T`.
    fn list<T: Default + Clone>(&self, id: u32) -> Vec<T> {
        let mut size = 0;
        // SAFETY: sized as the unit says, read again for how much it filled.
        unsafe {
            if AudioUnitGetPropertyInfo(self.0, id, scope::GLOBAL, 0, &mut size, std::ptr::null_mut()) != 0 {
                return Vec::new();
            }
            let mut v = vec![T::default(); size as usize / size_of::<T>()];
            if v.is_empty() || AudioUnitGetProperty(self.0, id, scope::GLOBAL, 0, v.as_mut_ptr().cast(), &mut size) != 0 {
                return Vec::new();
            }
            v.truncate(size as usize / size_of::<T>());
            v
        }
    }

    /// A property that is a Core Foundation value, given to this side to keep.
    fn object(&self, id: u32, scope: u32, element: u32) -> Option<Owned> {
        let mut p: usize = 0;
        let mut size = size_of::<usize>() as u32;
        // SAFETY: room for one pointer.
        let e = unsafe { AudioUnitGetProperty(self.0, id, scope, element, (&mut p as *mut usize).cast(), &mut size) };
        (e == 0 && p != 0).then(|| Owned(p as CFTypeRef))
    }

    fn param(&self, id: u32) -> f32 {
        let mut v = 0.0;
        // SAFETY: room for the value.
        unsafe { AudioUnitGetParameter(self.0, id, scope::GLOBAL, 0, &mut v) };
        v
    }

    fn address(&self, id: u32) -> Address {
        Address { unit: self.0, id, scope: scope::GLOBAL, element: 0 }
    }

    fn buses(&self, scope: u32) -> u32 {
        self.get::<u32>(prop::ELEMENT_COUNT, scope, 0).unwrap_or(0).min(MAX_BUSES)
    }
}

impl Drop for Unit {
    fn drop(&mut self) {
        // SAFETY: made by `AudioComponentInstanceNew`, let go once.
        unsafe { AudioComponentInstanceDispose(self.0) };
    }
}

/// The main bus's channel counts to try, best first: stereo wherever the unit takes it. `infos` is what the unit says
/// it supports; without it, it takes the same count on both sides.
fn layouts(infos: &[ChannelInfo], input: bool) -> Vec<(u32, u32)> {
    const WANTED: [(u32, u32); 4] = [(2, 2), (1, 2), (1, 1), (2, 1)];
    if !input {
        let takes = |n: i16| infos.is_empty() || infos.iter().any(|i| i.outs == n || i.outs < 0);
        return [2, 1].into_iter().filter(|&n| takes(n)).map(|n| (0, n as u32)).collect();
    }
    let takes = |(a, b): (u32, u32)| {
        if infos.is_empty() {
            return a == b;
        }
        infos.iter().any(|i| match (i.ins, i.outs) {
            (-1, -1) => a == b,
            // Any count on each side, or up to so many.
            (x, y) if x < 0 && y < 0 => true,
            (x, y) => (x < 0 || x as u32 == a) && (y < 0 || y as u32 == b),
        })
    };
    WANTED.into_iter().filter(|&l| takes(l)).collect()
}

/// What the unit's calls back into the host read and write. Its address stays the same while the unit lives.
struct Shared {
    transport: Mutex<Transport>,
    /// The buses' input for the piece being rendered: up to two channels each, `frames` long. Written before a render
    /// call and read by the calls back inside it, on the same thread.
    input: UnsafeCell<Vec<[*const f32; 2]>>,
    params: Mutex<Params>,
    /// The parameters, the channels or the latency changed: looked at on the next idle.
    params_changed: AtomicBool,
    setup_changed: AtomicBool,
    attention: Arc<os_host::Attention>,
}

#[derive(Clone, Copy)]
struct Transport {
    rate: f64,
    at: Option<TransportInfo>,
    changed: bool,
    steady: u64,
}

#[derive(Default)]
struct Params {
    /// Each parameter's range, and its value as the host last set it (a unit's echo of that is no edit).
    known: BTreeMap<u32, (f32, f32, Option<f32>)>,
    events: Vec<ParamEvent>,
}

/// Normalized 0..=1 to the unit's own range, and back.
fn plain((min, max): (f32, f32), v: f64) -> f32 {
    (f64::from(min) + v.clamp(0.0, 1.0) * (f64::from(max) - f64::from(min))) as f32
}

fn normal((min, max): (f32, f32), v: f32) -> f64 {
    if max > min { ((f64::from(v) - f64::from(min)) / (f64::from(max) - f64::from(min))).clamp(0.0, 1.0) } else { 0.0 }
}

/// Writes `v` where the unit asked for it.
unsafe fn put<T>(p: *mut T, v: T) {
    if !p.is_null() {
        unsafe { *p = v };
    }
}

unsafe extern "C" fn beat_and_tempo(user: *mut c_void, beat: *mut f64, tempo: *mut f64) -> OSStatus {
    // SAFETY: `user` is the instance's `Shared`; the unit asks while it lives.
    let t = *lock(unsafe { &(*user.cast::<Shared>()).transport });
    unsafe {
        put(beat, t.at.map_or(0.0, |s| s.beats));
        put(tempo, t.at.map_or(120.0, |s| s.tempo));
    }
    0
}

unsafe extern "C" fn time_location(user: *mut c_void, to_beat: *mut u32, numerator: *mut f32, denominator: *mut u32, bar_start: *mut f64) -> OSStatus {
    // SAFETY: as above.
    let t = *lock(unsafe { &(*user.cast::<Shared>()).transport });
    unsafe {
        let next = t.at.map_or(0.0, |s| (s.beats.ceil() - s.beats) * s.frames_per_beat(t.rate as u32));
        put(to_beat, next.round() as u32);
        put(numerator, t.at.map_or(4.0, |s| f32::from(s.numerator)));
        put(denominator, t.at.map_or(4, |s| u32::from(s.denominator)));
        put(bar_start, t.at.map_or(0.0, |s| s.bar_start));
    }
    0
}

unsafe extern "C" fn transport(user: *mut c_void, playing: *mut u8, changed: *mut u8, sample: *mut f64, cycling: *mut u8, start: *mut f64, end: *mut f64) -> OSStatus {
    // SAFETY: as above.
    let t = *lock(unsafe { &(*user.cast::<Shared>()).transport });
    unsafe {
        put(playing, t.at.is_some_and(|s| s.playing).into());
        put(changed, t.changed.into());
        put(sample, t.at.map_or(t.steady as f64, |s| s.frame as f64));
        let cycle = t.at.and_then(|s| s.looping);
        put(cycling, cycle.is_some().into());
        put(start, cycle.map_or(0.0, |c| c.0));
        put(end, cycle.map_or(0.0, |c| c.1));
    }
    0
}

#[allow(clippy::too_many_arguments)]
unsafe extern "C" fn transport2(user: *mut c_void, playing: *mut u8, recording: *mut u8, changed: *mut u8, sample: *mut f64, cycling: *mut u8, start: *mut f64, end: *mut f64) -> OSStatus {
    unsafe {
        put(recording, 0);
        transport(user, playing, changed, sample, cycling, start, end)
    }
}

/// The unit wants bus `bus`'s input.
unsafe extern "C" fn give_input(user: *mut c_void, _flags: *mut u32, _time: *const TimeStamp, bus: u32, frames: u32, data: *mut BufferList) -> OSStatus {
    // SAFETY: called inside `AudioUnitRender`, on its thread, with a list for the format the bus was given; the
    // sources hold the piece's frames (`Plugin::run`), and no unit may ask for more than the piece.
    unsafe {
        let shared = &*user.cast::<Shared>();
        let sources = (&*shared.input.get()).get(bus as usize).copied().unwrap_or([std::ptr::null(); 2]);
        let list = &mut *data;
        for (buffer, source) in list.buffers.iter_mut().zip(sources).take(list.count as usize) {
            let n = frames.min(MAX_FRAMES);
            buffer.bytes = n * 4;
            if buffer.data.is_null() {
                // Without a buffer of its own it reads this one.
                if source.is_null() {
                    return -1;
                }
                buffer.data = source.cast_mut().cast();
            } else if source.is_null() {
                std::ptr::write_bytes(buffer.data.cast::<f32>(), 0, n as usize);
            } else {
                std::ptr::copy(source, buffer.data.cast::<f32>(), n as usize);
            }
        }
    }
    0
}

/// Something changed that the host did not do itself (main thread).
unsafe extern "C" fn heard(user: *mut c_void, _object: *mut c_void, event: *const Event, _time: u64, value: f32) {
    // SAFETY: `user` is the instance's `Shared`, alive while its listener is.
    let (shared, e) = unsafe { (&*user.cast::<Shared>(), &*event) };
    if e.kind == event::PROPERTY {
        match e.at.id {
            prop::PARAMETER_LIST | prop::PARAMETER_INFO => shared.params_changed.store(true, Ordering::Release),
            _ => shared.setup_changed.store(true, Ordering::Release),
        }
    } else {
        let mut p = lock(&shared.params);
        let id = e.at.id;
        let Some(&(min, max, set)) = p.known.get(&id) else { return };
        let event = match e.kind {
            event::BEGIN => ParamEvent::Begin(id),
            event::END => ParamEvent::End(id),
            event::VALUE if set != Some(value) => {
                p.known.insert(id, (min, max, None));
                ParamEvent::Value(id, normal((min, max), value))
            }
            _ => return,
        };
        p.events.push(event);
    }
    shared.attention.raise();
    os_host::wake();
}

/// A MIDI message waiting for its piece.
#[derive(Clone, Copy)]
struct Message {
    time: u32,
    bytes: [u8; 3],
    /// Stays queued when Stop is followed by Play before another block.
    cleanup: bool,
}

/// One bus's buffers: up to two channels of `MAX_FRAMES`.
struct Bus {
    channels: u32,
    data: Vec<f32>,
}

impl Bus {
    fn new(channels: u32) -> Bus {
        Bus { channels, data: vec![0.0; 2 * MAX_FRAMES as usize] }
    }

    fn side(&self, c: usize) -> &[f32] {
        &self.data[c * MAX_FRAMES as usize..(c + 1) * MAX_FRAMES as usize]
    }
}

/// A running unit.
pub struct Plugin {
    desc: Descriptor,
    code: Code,
    unit: Unit,
    listener: AUEventListenerRef,
    shared: Box<Shared>,
    /// Active at this rate (0: not initialized).
    rate: u32,
    wanted_rate: AtomicU32,
    /// The buses, main ones first, as set up.
    ins: Vec<Bus>,
    outs: Vec<Bus>,
    out_names: Vec<Option<String>>,
    in_names: Vec<Option<String>>,
    queue: Vec<Message>,
    auto: Vec<(u32, u32, f64)>,
    /// Automated since the last idle: an open editor is told.
    touched: bool,
    params: Vec<os_host::ParamInfo>,
    latency: u32,
    sounding: bool,
    ledger: os_engine::voices::VoiceLedger,
    /// The channels each key's note went on, the ones used since the last Stop, and glides as pitch bend.
    key_ch: [u8; 128],
    used_channels: u16,
    bend: os_engine::TuningBend,
    steady: u64,
    song: Option<TransportInfo>,
    was: (bool, Option<(f64, f64)>),
    restarted: bool,
    view: Option<View>,
    view_scale: f32,
    _component: Arc<Component>,
}

// SAFETY: used behind a mutex (`os_host::SharedPlugin`); the editor and the listener are touched on the UI thread only.
unsafe impl Send for Plugin {}

impl Plugin {
    /// Creates unit `id` of `component`, not yet active.
    pub fn new(component: &Arc<Component>, id: &str) -> Result<Plugin, String> {
        let i = component.plugins.iter().position(|d| d.id.eq_ignore_ascii_case(id)).ok_or_else(|| format!("no Audio Unit {id} in {}", component.path.display()))?;
        let desc = component.plugins[i].clone();
        let mut unit = std::ptr::null_mut();
        // SAFETY: a component the system gave.
        let e = unsafe { AudioComponentInstanceNew(component.units[i].component, &mut unit) };
        if e != 0 || unit.is_null() {
            return Err(format!("{} could not be created (error {e})", desc.name));
        }
        let shared = Box::new(Shared {
            transport: Mutex::new(Transport { rate: 48000.0, at: None, changed: false, steady: 0 }),
            input: UnsafeCell::default(),
            params: Mutex::default(),
            params_changed: AtomicBool::new(false),
            setup_changed: AtomicBool::new(false),
            attention: Arc::default(),
        });
        let mut p = Plugin {
            desc,
            code: component.units[i].code,
            unit: Unit(unit),
            listener: std::ptr::null_mut(),
            shared,
            rate: 0,
            wanted_rate: AtomicU32::new(0),
            ins: Vec::new(),
            outs: Vec::new(),
            out_names: Vec::new(),
            in_names: Vec::new(),
            queue: Vec::with_capacity(MAX_NOTES),
            auto: Vec::with_capacity(MAX_AUTO),
            touched: false,
            params: Vec::new(),
            latency: 0,
            sounding: false,
            ledger: os_engine::voices::VoiceLedger::new(),
            key_ch: [0; 128],
            used_channels: 0,
            bend: os_engine::TuningBend::default(),
            steady: 0,
            song: None,
            was: (false, None),
            restarted: false,
            view: None,
            view_scale: 1.0,
            _component: component.clone(),
        };
        let user = p.user();
        p.unit.set(prop::HOST_CALLBACKS, scope::GLOBAL, 0, &HostCallbacks { user, beat_and_tempo, time_location, transport, transport2 });
        // SAFETY: `shared` outlives the listener (`drop`).
        p.listener = unsafe { sys::listen(heard, user) };
        for id in [prop::PARAMETER_LIST, prop::PARAMETER_INFO, prop::LATENCY, prop::STREAM_FORMAT, prop::ELEMENT_COUNT] {
            let scopes: &[u32] = if matches!(id, prop::STREAM_FORMAT | prop::ELEMENT_COUNT) { &[scope::INPUT, scope::OUTPUT] } else { &[scope::GLOBAL] };
            for &scope in scopes {
                p.listen(Event { kind: event::PROPERTY, at: Address { unit: p.unit.0, id, scope, element: 0 } });
            }
        }
        p.read_params();
        Ok(p)
    }

    #[cfg(all(test, not(target_os = "macos")))]
    pub(crate) fn raw(&self) -> AudioUnit {
        self.unit.0
    }

    fn user(&self) -> *mut c_void {
        (&*self.shared as *const Shared).cast_mut().cast()
    }

    fn listen(&self, e: Event) {
        if !self.listener.is_null() {
            // SAFETY: a listener and unit of this instance; the event is copied.
            unsafe { AUEventListenerAddEventType(self.listener, self.user(), &e) };
        }
    }

    /// Reads the unit's parameters and listens to those it did not have before.
    fn read_params(&mut self) {
        let ids: Vec<u32> = self.unit.list(prop::PARAMETER_LIST);
        let mut list = Vec::with_capacity(ids.len());
        let mut known = std::mem::take(&mut lock(&self.shared.params).known);
        for id in ids {
            // SAFETY: plain data the unit fills.
            let mut i: ParameterInfo = unsafe { std::mem::zeroed() };
            let mut size = size_of::<ParameterInfo>() as u32;
            // SAFETY: room for the structure (its scope is the parameter's, its element the parameter's id).
            if unsafe { AudioUnitGetProperty(self.unit.0, prop::PARAMETER_INFO, scope::GLOBAL, id, (&mut i as *mut ParameterInfo).cast(), &mut size) } != 0 {
                continue;
            }
            let mut name = None;
            if i.flags & param_flag::HAS_CF_NAME != 0 && !i.cf_name.is_null() {
                name = sys::string(i.cf_name);
                if i.flags & param_flag::CF_NAME_RELEASE != 0 {
                    drop(Owned(i.cf_name));
                }
            }
            let name = name.unwrap_or_else(|| String::from_utf8_lossy(i.name.split(|&b| b == 0).next().unwrap_or_default()).into_owned());
            let unit = if i.unit == UNIT_CUSTOM { sys::string(i.unit_name).unwrap_or_default() } else { unit_name(i.unit).into() };
            let range = (i.min, i.max);
            let writable = i.flags & param_flag::WRITABLE != 0 && i.flags & param_flag::METER_READ_ONLY == 0;
            let steps = match i.unit {
                UNIT_BOOLEAN => 1,
                UNIT_INDEXED => (i.max - i.min).clamp(1.0, 1000.0) as u32,
                _ => 0,
            };
            list.push(os_host::ParamInfo {
                id,
                name,
                unit,
                group: String::new(),
                min: i.min.into(),
                max: i.max.into(),
                default: normal(range, i.default),
                steps,
                automatable: writable && i.flags & param_flag::NON_REAL_TIME == 0,
                read_only: !writable,
                hidden: false,
                bypass: false,
                enumerated: i.unit == UNIT_INDEXED && i.flags & param_flag::VALUES_HAVE_STRINGS != 0,
            });
            if known.insert(id, (i.min, i.max, None)).is_none() {
                for kind in [event::VALUE, event::BEGIN, event::END] {
                    self.listen(Event { kind, at: self.unit.address(id) });
                }
            }
        }
        lock(&self.shared.params).known = known;
        self.params = list;
    }

    fn info(&self, id: u32) -> Option<&os_host::ParamInfo> {
        self.params.iter().find(|p| p.id == id)
    }

    fn range(&self, id: u32) -> Option<(f32, f32)> {
        lock(&self.shared.params).known.get(&id).map(|k| (k.0, k.1))
    }

    /// Notes that the host set parameter `id`, whose own echo is not reported as an edit.
    fn host_set(&self, id: u32, value: f32) {
        if let Some(k) = lock(&self.shared.params).known.get_mut(&id) {
            k.2 = Some(value);
        }
    }

    /// Whether the unit has an audio input to feed.
    fn takes_input(&self) -> bool {
        self.code.role() == os_host::Kind::Effect
    }

    /// Gives every bus its format; the main ones the counts `ins` and `outs`, the others stereo or, failing that, mono.
    fn set_formats(&mut self, rate: u32, (ins, outs): (u32, u32)) -> bool {
        let mut sets = [Vec::new(), Vec::new()];
        for (scope, main, set) in [(scope::INPUT, ins, 0), (scope::OUTPUT, outs, 1)] {
            for bus in 0..self.unit.buses(scope) {
                let choices: &[u32] = if bus == 0 && main > 0 { &[main] } else { &[2, 1] };
                let taken = choices.iter().find(|&&n| self.unit.set(prop::STREAM_FORMAT, scope, bus, &StreamDescription::floats(rate, n)));
                match taken {
                    Some(&n) => sets[set].push(Bus::new(n)),
                    None if bus == 0 && main > 0 => return false,
                    // A bus that takes neither is left as it is and not offered.
                    None => sets[set].push(Bus::new(0)),
                }
            }
        }
        [self.ins, self.outs] = sets;
        !self.outs.is_empty()
    }

    fn start(&mut self, rate: u32) -> bool {
        self.stop();
        self.unit.set(prop::MAXIMUM_FRAMES_PER_SLICE, scope::GLOBAL, 0, &MAX_FRAMES);
        let infos: Vec<ChannelInfo> = self.unit.list(prop::SUPPORTED_NUM_CHANNELS);
        let user = self.user();
        for layout in layouts(&infos, self.takes_input()) {
            if !self.set_formats(rate, layout) {
                continue;
            }
            for bus in 0..self.ins.len() as u32 {
                self.unit.set(prop::SET_RENDER_CALLBACK, scope::INPUT, bus, &RenderCallback { proc: give_input, refcon: user });
            }
            // SAFETY: a unit with its formats set.
            if unsafe { AudioUnitInitialize(self.unit.0) } == 0 {
                self.rate = rate;
                break;
            }
        }
        if self.rate == 0 {
            return false;
        }
        // SAFETY: nothing renders while the instance is held.
        unsafe { *self.shared.input.get() = vec![[std::ptr::null(); 2]; self.ins.len()] };
        let names = |scope, n: usize| (0..n as u32).map(|b| self.unit.object(prop::ELEMENT_NAME, scope, b).and_then(|s| sys::string(s.0)).filter(|s| !s.is_empty())).collect();
        (self.in_names, self.out_names) = (names(scope::INPUT, self.ins.len()), names(scope::OUTPUT, self.outs.len()));
        self.read_latency();
        let tail = self.unit.get::<f64>(prop::TAIL_TIME, scope::GLOBAL, 0).filter(|t| t.is_finite() && *t > 0.0);
        self.ledger.clear();
        self.ledger.set_tail(tail);
        {
            let mut t = lock(&self.shared.transport);
            t.rate = rate.into();
        }
        // What was heard so far is this set-up's own doing.
        self.shared.setup_changed.store(false, Ordering::Release);
        true
    }

    fn read_latency(&mut self) {
        let seconds = self.unit.get::<f64>(prop::LATENCY, scope::GLOBAL, 0).filter(|l| l.is_finite()).unwrap_or(0.0);
        self.latency = (seconds.clamp(0.0, 60.0) * f64::from(self.rate)).round() as u32;
    }

    fn stop(&mut self) {
        if self.rate != 0 {
            // SAFETY: initialized before.
            unsafe { AudioUnitUninitialize(self.unit.0) };
            self.rate = 0;
        }
    }

    fn queue(&mut self, time: u32, bytes: [u8; 3], cleanup: bool) {
        if self.code.hears_midi() && self.queue.len() < MAX_NOTES {
            self.queue.push(Message { time, bytes, cleanup });
        }
    }

    fn note(&mut self, offset: u32, key: u8, velocity: f32, ch: u8) {
        let (key, ch) = (key.min(127), ch & 15);
        if let Some(m) = self.bend.note_on(key) {
            self.queue(offset, m, false);
        }
        self.key_ch[usize::from(key)] = ch;
        self.queue(offset, [0x90 | ch, key, (velocity.clamp(0.0, 1.0) * 128.0).round().clamp(1.0, 127.0) as u8], false);
    }

    fn automate(&mut self, offset: u32, id: u32, value: f64) {
        if self.auto.len() < MAX_AUTO {
            self.auto.push((offset, id, value));
        }
    }

    /// Sets the automation due at frame `at` and returns where the piece starting there ends.
    fn apply_auto(&mut self, at: u32, n: u32) -> u32 {
        let (mut kept, mut next) = (0, u32::MAX);
        for i in 0..self.auto.len() {
            let (t, id, v) = self.auto[i];
            if t > at {
                next = next.min(t);
                self.auto[kept] = self.auto[i];
                kept += 1;
            } else if let Some(range) = self.range(id) {
                let v = plain(range, v);
                self.host_set(id, v);
                // SAFETY: a parameter of this unit, set on the thread that renders.
                unsafe { AudioUnitSetParameter(self.unit.0, id, scope::GLOBAL, 0, v, 0) };
                self.touched = true;
            }
        }
        self.auto.truncate(kept);
        let end = (at + MAX_FRAMES).min(n);
        if next < end { next.max(at + MIN_SPLIT).min(end) } else { end }
    }

    fn send_notes(&mut self, at: u32, end: u32) {
        let mut kept = 0;
        for i in 0..self.queue.len() {
            let m = self.queue[i];
            if m.time >= end {
                self.queue[kept] = m;
                kept += 1;
                continue;
            }
            let [status, a, b] = m.bytes;
            // SAFETY: a MIDI message for this unit, inside the next piece.
            unsafe { MusicDeviceMIDIEvent(self.unit.0, status.into(), a.into(), b.into(), m.time.saturating_sub(at)) };
            match status & 0xF0 {
                0x90 if b > 0 => {
                    self.used_channels |= 1 << (status & 15);
                    self.ledger.start(a, -1);
                }
                0x80 | 0x90 => self.ledger.release(a),
                _ => {}
            }
        }
        self.queue.truncate(kept);
    }

    fn set_time(&mut self, song: Option<TransportInfo>, at: u32, rate: u32) {
        let now = song.map(|s| s.advanced(at.into(), rate));
        let is = now.map_or((false, None), |s| (s.playing, s.looping));
        let changed = std::mem::take(&mut self.restarted) | (is != self.was);
        self.was = is;
        *lock(&self.shared.transport) = Transport { rate: rate.into(), at: now, changed, steady: self.steady };
    }

    /// Renders the piece of a block from `at` on, into the output buses' own buffers.
    fn run(&mut self, n: usize, input: Option<(&[f32], &[f32])>, aux: &[Option<EffectInput<'_>>], at: usize, all: bool) {
        for (k, bus) in self.ins.iter_mut().enumerate() {
            let source = match k {
                0 => input,
                _ => aux.get(k - 1).copied().flatten().and_then(|(l, r)| Some((l.get(at..at + n)?, r.get(at..at + n)?))),
            };
            let (a, b) = bus.data.split_at_mut(MAX_FRAMES as usize);
            match source {
                Some((l, r)) if bus.channels == 1 => a.iter_mut().zip(l.iter().zip(r)).for_each(|(m, (l, r))| *m = (l + r) * 0.5),
                Some((l, r)) => {
                    a[..n].copy_from_slice(l);
                    b[..n].copy_from_slice(r);
                }
                None => {
                    a[..n].fill(0.0);
                    b[..n].fill(0.0);
                }
            }
        }
        // SAFETY: only the calls back inside the render calls below read this, on this thread; the buffers stay put.
        unsafe {
            for (to, bus) in (*self.shared.input.get()).iter_mut().zip(&self.ins) {
                *to = [bus.side(0).as_ptr(), bus.side(1).as_ptr()];
            }
        }
        let time = TimeStamp { sample_time: self.steady as f64, rate_scalar: 1.0, flags: 1, ..TimeStamp::default() };
        let mut loud = false;
        for (k, bus) in self.outs.iter_mut().enumerate() {
            if bus.channels == 0 || k > 0 && !all {
                continue;
            }
            let (a, b) = bus.data.split_at_mut(MAX_FRAMES as usize);
            let bytes = n as u32 * 4;
            let mine = [a.as_mut_ptr(), b.as_mut_ptr()];
            let mut list = BufferList { count: bus.channels, buffers: mine.map(|p| AudioBuffer { channels: 1, bytes, data: p.cast() }) };
            let mut flags = 0;
            // SAFETY: a list for the bus's format with room for `n` frames, at most the set maximum.
            let ok = unsafe { AudioUnitRender(self.unit.0, &mut flags, &time, k as u32, n as u32, &mut list) } == 0;
            for (c, side) in [&mut *a, &mut *b].into_iter().enumerate().take(bus.channels as usize) {
                let theirs = list.buffers[c].data.cast::<f32>();
                if !ok || theirs.is_null() {
                    side[..n].fill(0.0);
                } else if !std::ptr::eq(theirs, mine[c]) {
                    // The unit answered with a buffer of its own.
                    // SAFETY: it holds the frames asked for until the next render call.
                    unsafe { std::ptr::copy_nonoverlapping(theirs, side.as_mut_ptr(), n) };
                }
            }
            if bus.channels == 1 {
                b[..n].copy_from_slice(&a[..n]);
            }
            loud |= a[..n].iter().chain(&b[..n]).any(|v| v.abs() > 1e-5);
        }
        self.sounding = loud;
        self.steady += n as u64;
        if !loud {
            self.ledger.quiet(false);
        }
        self.ledger.advance(n as f64 / f64::from(self.rate.max(1)));
    }

    /// Renders a block, or says no and asks for the block's rate.
    fn render(&mut self, rate: u32, left: &mut [f32], right: &mut [f32], effect: bool, aux: &[Option<EffectInput<'_>>], extra: &mut [f32]) -> bool {
        extra.fill(0.0);
        if self.rate != rate {
            // Set up on the UI thread; silent, or passing the sound through, until then.
            self.wanted_rate.store(rate, Ordering::Release);
            self.shared.attention.raise();
            os_host::wake();
            return false;
        }
        let song = self.song.take();
        let frames = left.len();
        let n = frames as u32;
        self.queue.sort_by_key(|m| m.time);
        self.auto.sort_by_key(|a| a.0);
        let mut at = 0;
        while at < n {
            self.set_time(song, at, rate);
            let end = self.apply_auto(at, n);
            self.send_notes(at, end);
            let (a, b) = (at as usize, end as usize);
            self.run(b - a, effect.then_some((&left[a..b], &right[a..b])), aux, a, !extra.is_empty());
            for (k, bus) in self.outs.iter().enumerate() {
                let (l, r) = if k == 0 {
                    (&mut left[a..b], &mut right[a..b])
                } else {
                    let Some(pair) = extra.get_mut(2 * (k - 1) * frames..2 * k * frames) else { break };
                    let (l, r) = pair.split_at_mut(frames);
                    (&mut l[a..b], &mut r[a..b])
                };
                l.copy_from_slice(&bus.side(0)[..b - a]);
                r.copy_from_slice(&bus.side(1)[..b - a]);
            }
            at = end;
        }
        self.queue.iter_mut().for_each(|m| m.time = m.time.saturating_sub(n));
        self.auto.iter_mut().for_each(|a| a.0 = a.0.saturating_sub(n));
        true
    }

    fn tell_all_changed(&self) {
        // SAFETY: tells this unit's other listeners (its editor) to read the parameters again.
        unsafe { AUParameterListenerNotify(self.listener, self.user(), &self.unit.address(ANY_PARAMETER)) };
    }
}

impl Drop for Plugin {
    fn drop(&mut self) {
        self.view = None;
        self.stop();
        if !self.listener.is_null() {
            // SAFETY: made by `sys::listen`, let go once, before `shared` and the unit go.
            unsafe { AUListenerDispose(self.listener) };
        }
    }
}

impl os_host::Plugin for Plugin {
    fn desc(&self) -> &Descriptor {
        &self.desc
    }

    fn activate(&mut self, rate: u32) -> bool {
        self.rate == rate || self.start(rate)
    }

    fn idle(&mut self) {
        let wanted = self.wanted_rate.swap(0, Ordering::AcqRel);
        if self.shared.params_changed.swap(false, Ordering::AcqRel) {
            self.read_params();
        }
        let changed = self.shared.setup_changed.swap(false, Ordering::AcqRel);
        if wanted != 0 && wanted != self.rate {
            self.start(wanted);
        } else if changed && self.rate != 0 {
            let same = |scope, set: &[Bus]| {
                self.unit.buses(scope) as usize == set.len()
                    && set.iter().enumerate().all(|(b, bus)| bus.channels == 0 || self.unit.get::<StreamDescription>(prop::STREAM_FORMAT, scope, b as u32).is_none_or(|f| f.channels == bus.channels))
            };
            if same(scope::INPUT, &self.ins) && same(scope::OUTPUT, &self.outs) {
                self.read_latency();
            } else {
                self.start(self.rate);
            }
        }
        if std::mem::take(&mut self.touched) && self.view.is_some() {
            self.tell_all_changed();
        }
    }

    /// Every unit has one: the system draws a plain one for those that bring none.
    fn has_editor(&self) -> bool {
        true
    }

    fn editor_open(&self) -> bool {
        self.view.is_some()
    }

    /// Units measure their editors in points and follow the window's backing scale themselves.
    fn open_editor(&mut self, parent: *mut c_void, scale: f32) -> Result<(u32, u32), String> {
        self.view = None;
        self.view_scale = if scale > 0.0 { scale } else { 1.0 };
        self.view = View::open(self.unit.0, parent);
        self.editor_size().ok_or_else(|| format!("{} did not open its editor", self.desc.name))
    }

    fn editor_size(&self) -> Option<(u32, u32)> {
        let (w, h) = self.view.as_ref()?.size();
        let px = |v: f64| (v * f64::from(self.view_scale)).round().max(1.0) as u32;
        Some((px(w), px(h)))
    }

    fn close_editor(&mut self) {
        self.view = None;
    }

    /// The unit's class info, the dictionary every host saves, as a binary property list.
    fn save_state(&self) -> Option<Vec<u8>> {
        sys::plist_bytes(&self.unit.object(prop::CLASS_INFO, scope::GLOBAL, 0)?)
    }

    fn save_state_now(&mut self) -> Option<Vec<u8>> {
        // Automation that waited for a block belongs to the state.
        self.apply_auto(u32::MAX - MAX_FRAMES, u32::MAX);
        os_host::Plugin::save_state(self)
    }

    fn load_state(&mut self, data: &[u8]) -> bool {
        let Some(plist) = sys::plist(data) else { return false };
        if !self.unit.set(prop::CLASS_INFO, scope::GLOBAL, 0, &plist.0) {
            return false;
        }
        // Its values are the host's doing, not edits.
        let ids: Vec<u32> = self.params.iter().map(|p| p.id).collect();
        for id in ids {
            self.host_set(id, self.unit.param(id));
        }
        self.tell_all_changed();
        true
    }

    fn latency(&self) -> u32 {
        if self.rate == 0 { 0 } else { self.latency }
    }

    fn set_offline(&mut self, offline: bool) {
        self.unit.set(prop::OFFLINE_RENDER, scope::GLOBAL, 0, &u32::from(offline));
    }

    fn param_count(&self) -> usize {
        self.params.len()
    }

    fn param_info(&self, index: usize) -> Option<os_host::ParamInfo> {
        self.params.get(index).cloned()
    }

    fn param_value(&self, id: u32) -> Option<f64> {
        Some(normal(self.range(id)?, self.unit.param(id)))
    }

    fn param_text(&self, id: u32, value: f64) -> Option<String> {
        let v = plain(self.range(id)?, value);
        let info = self.info(id)?;
        let mut ask = StringFromValue { id, value: &v, string: std::ptr::null() };
        let mut size = size_of::<StringFromValue>() as u32;
        // SAFETY: the property's structure; the text it gives is this side's to release.
        let own = unsafe { AudioUnitGetProperty(self.unit.0, prop::PARAMETER_STRING_FROM_VALUE, scope::GLOBAL, 0, (&mut ask as *mut StringFromValue).cast(), &mut size) } == 0;
        if own && !ask.string.is_null() {
            return sys::string(Owned(ask.string).0);
        }
        if info.enumerated {
            // SAFETY: as in `Unit::object`; the element is the parameter.
            let names = self.unit.object(prop::PARAMETER_VALUE_STRINGS, scope::GLOBAL, id).map(|a| sys::strings(a.0)).unwrap_or_default();
            if let Some(n) = names.get((f64::from(v) - info.min).round().max(0.0) as usize) {
                return Some(n.clone());
            }
        }
        Some(match (info.steps, info.unit.as_str()) {
            (1, "") => if v > 0.5 * (info.min + info.max) as f32 { "On" } else { "Off" }.into(),
            (0, "") => format!("{v:.2}"),
            (0, unit) => format!("{v:.2} {unit}"),
            _ => format!("{v:.0}"),
        })
    }

    fn set_param(&mut self, id: u32, value: f64) -> bool {
        let Some(range) = self.range(id) else { return false };
        let v = plain(range, value);
        self.host_set(id, v);
        // SAFETY: a parameter of this unit; its other listeners (the editor) hear of it.
        unsafe { AUParameterSet(self.listener, self.user(), &self.unit.address(id), v, 0) == 0 }
    }

    fn take_param_events(&mut self) -> Vec<ParamEvent> {
        std::mem::take(&mut lock(&self.shared.params).events)
    }

    fn attention(&self) -> Option<Arc<os_host::Attention>> {
        Some(self.shared.attention.clone())
    }

    fn extra_output_names(&self) -> Vec<String> {
        (1..self.outs.len()).map(|k| self.out_names.get(k).cloned().flatten().unwrap_or_else(|| format!("Output {}", k + 1))).collect()
    }

    fn has_main_input(&self) -> bool {
        self.takes_input()
    }

    fn extra_input_names(&self) -> Vec<Option<String>> {
        let name = |k: usize| self.in_names.get(k).cloned().flatten().unwrap_or_else(|| format!("Input {}", k + 1));
        (1..self.ins.len()).map(|k| (self.ins[k].channels > 0).then(|| name(k))).collect()
    }
}

impl os_engine::Instrument for Plugin {
    fn active(&self) -> bool {
        self.sounding
    }

    fn voices(&self) -> usize {
        self.ledger.count()
    }

    /// Stop: what waits is dropped, the channels used are silenced at the start of the next block, and the unit forgets
    /// what it was sounding.
    fn reset(&mut self) {
        self.queue.retain(|m| m.cleanup);
        let used = std::mem::take(&mut self.used_channels);
        for ch in (0..16).filter(|ch| used & (1 << ch) != 0) {
            for controller in [120, 123] {
                self.queue(0, [0xB0 | ch, controller, 0], true);
            }
        }
        if let Some(m) = self.bend.reset() {
            self.queue(0, m, true);
        }
        self.ledger.clear();
        self.sounding = false;
        self.restarted = true;
        lock(&self.shared.transport).at.iter_mut().for_each(|s| s.playing = false);
        if self.rate != 0 {
            // SAFETY: nothing renders while the instance is held.
            unsafe { AudioUnitReset(self.unit.0, scope::GLOBAL, 0) };
        }
    }

    fn note_on(&mut self, offset: u32, key: u8, velocity: f32) {
        self.note(offset, key, velocity, 0);
    }

    fn note_start(&mut self, offset: u32, key: u8, velocity: f32, _start: f32, levels: os_engine::NoteLevels) {
        self.note(offset, key, velocity, levels.channel);
    }

    fn note_off(&mut self, offset: u32, key: u8) {
        self.note_release(offset, key, 64);
    }

    fn note_release(&mut self, offset: u32, key: u8, velocity: u8) {
        let key = key.min(127);
        self.queue(offset, [0x80 | self.key_ch[usize::from(key)], key, velocity.min(127)], false);
    }

    fn tune(&mut self, offset: u32, key: u8, semitones: f32) {
        if let Some(m) = self.bend.tune(key, semitones) {
            self.queue(offset, m, false);
        }
    }

    fn set_bend_range(&mut self, semitones: u32) {
        self.bend.set_range(semitones);
    }

    fn tunes_by_bend(&self) -> bool {
        true
    }

    fn param(&mut self, offset: u32, index: u32, value: f64) {
        self.automate(offset, index, value);
    }

    fn midi(&mut self, offset: u32, bytes: [u8; 3]) {
        self.queue(offset, [bytes[0], bytes[1] & 0x7F, bytes[2] & 0x7F], false);
    }

    fn transport(&mut self, info: &TransportInfo) {
        self.song = Some(*info);
    }

    fn process(&mut self, rate: u32, left: &mut [f32], right: &mut [f32]) {
        self.process_extra(rate, left, right, &mut []);
    }

    fn extra_outputs(&self) -> usize {
        self.outs.len().saturating_sub(1)
    }

    fn process_extra(&mut self, rate: u32, left: &mut [f32], right: &mut [f32], extra: &mut [f32]) {
        left.fill(0.0);
        right.fill(0.0);
        self.render(rate, left, right, false, &[], extra);
    }
}

impl os_engine::HostedEffect for Plugin {
    fn process_fx(&mut self, rate: u32, left: &mut [f32], right: &mut [f32]) {
        self.render(rate, left, right, true, &[], &mut []);
    }

    fn process_fx_keyed(&mut self, rate: u32, left: &mut [f32], right: &mut [f32], key: EffectInput<'_>) {
        self.render(rate, left, right, true, &[Some(key)], &mut []);
    }

    fn extra_outputs_fx(&self) -> usize {
        os_engine::Instrument::extra_outputs(self)
    }

    fn process_fx_extra(&mut self, rate: u32, left: &mut [f32], right: &mut [f32], key: Option<EffectInput<'_>>, extra: &mut [f32]) -> bool {
        self.render(rate, left, right, true, &[key], extra)
    }

    fn process_fx_buses(&mut self, rate: u32, left: &mut [f32], right: &mut [f32], aux: &[Option<EffectInput<'_>>], extra: &mut [f32]) -> bool {
        self.render(rate, left, right, true, aux, extra)
    }

    fn reset_fx(&mut self) {
        os_engine::Instrument::reset(self);
    }

    fn param_fx(&mut self, offset: u32, index: u32, value: f64) {
        self.automate(offset, index, value);
    }

    fn transport_fx(&mut self, info: &TransportInfo) {
        self.song = Some(*info);
    }
}

#[cfg(test)]
mod layout_tests {
    use super::*;

    #[test]
    fn the_main_bus_is_stereo_where_the_unit_takes_it() {
        let info = |ins, outs| ChannelInfo { ins, outs };
        assert_eq!(layouts(&[], true), [(2, 2), (1, 1)]);
        assert_eq!(layouts(&[info(-1, -1)], true), [(2, 2), (1, 1)]);
        assert_eq!(layouts(&[info(-1, -2)], true)[0], (2, 2));
        assert_eq!(layouts(&[info(1, 1), info(1, 2)], true), [(1, 2), (1, 1)]);
        assert_eq!(layouts(&[info(6, 6)], true), []);
        assert_eq!(layouts(&[info(0, 2)], false), [(0, 2)]);
        assert_eq!(layouts(&[info(0, 1)], false), [(0, 1)]);
        assert_eq!(layouts(&[], false), [(0, 2), (0, 1)]);
    }
}
