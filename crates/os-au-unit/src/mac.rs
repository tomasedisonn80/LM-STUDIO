// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! What needs macOS: the properties whose values are Core Foundation's, the news of a parameter turned in the panel, and
//! the panel as a Cocoa view.
#![allow(non_snake_case, non_upper_case_globals)]

use std::cell::Cell;
use std::ffi::{CStr, CString, c_char, c_void};
use std::sync::{Mutex, Once};

use clap_sys::ext::gui::{CLAP_WINDOW_API_COCOA, clap_window, clap_window_handle};
use objc2::runtime::{AnyClass, AnyObject, AnyProtocol, ClassBuilder, Sel};
use objc2::{ClassType, msg_send, sel};
use objc2_foundation::{NSObject, NSPoint, NSRect, NSSize};

use crate::abi::*;
use crate::clap::Out;
use crate::unit::{Unit, error, own};

type CFIndex = isize;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;
    static kCFTypeArrayCallBacks: c_void;
    fn CFRelease(cf: CFTypeRef);
    fn CFGetTypeID(cf: CFTypeRef) -> usize;
    fn CFStringGetTypeID() -> usize;
    fn CFNumberGetTypeID() -> usize;
    fn CFDictionaryGetTypeID() -> usize;
    fn CFDataGetTypeID() -> usize;
    fn CFStringCreateWithBytes(alloc: CFTypeRef, s: *const u8, len: CFIndex, encoding: u32, external: u8) -> CFTypeRef;
    fn CFStringGetLength(s: CFTypeRef) -> CFIndex;
    fn CFStringGetCString(s: CFTypeRef, buf: *mut c_char, size: CFIndex, encoding: u32) -> u8;
    fn CFNumberCreate(alloc: CFTypeRef, kind: CFIndex, value: *const c_void) -> CFTypeRef;
    fn CFNumberGetValue(n: CFTypeRef, kind: CFIndex, out: *mut c_void) -> u8;
    fn CFDataCreate(alloc: CFTypeRef, bytes: *const u8, len: CFIndex) -> CFTypeRef;
    fn CFDataGetBytePtr(d: CFTypeRef) -> *const u8;
    fn CFDataGetLength(d: CFTypeRef) -> CFIndex;
    fn CFArrayCreate(alloc: CFTypeRef, values: *const CFTypeRef, n: CFIndex, calls: *const c_void) -> CFTypeRef;
    fn CFDictionaryCreateMutable(alloc: CFTypeRef, capacity: CFIndex, keys: *const c_void, values: *const c_void) -> CFTypeRef;
    fn CFDictionarySetValue(d: CFTypeRef, key: CFTypeRef, value: CFTypeRef);
    fn CFDictionaryGetValue(d: CFTypeRef, key: CFTypeRef) -> CFTypeRef;
    fn CFURLCreateFromFileSystemRepresentation(alloc: CFTypeRef, path: *const u8, len: CFIndex, directory: u8) -> CFTypeRef;
}

#[link(name = "AudioToolbox", kind = "framework")]
unsafe extern "C" {
    fn AUEventListenerNotify(sender: *mut c_void, object: *mut c_void, event: *const Event) -> OSStatus;
    fn AudioUnitGetProperty(unit: AudioUnit, id: u32, scope: u32, element: u32, data: *mut c_void, size: *mut u32) -> OSStatus;
}

#[repr(C)]
struct DlInfo {
    file: *const c_char,
    base: *mut c_void,
    symbol: *const c_char,
    address: *mut c_void,
}
unsafe extern "C" {
    fn dladdr(address: *const c_void, info: *mut DlInfo) -> i32;
}

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}

const UTF8: u32 = 0x0800_0100;
const SINT32: CFIndex = 3;

/// A value this side owns.
struct Owned(CFTypeRef);
impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CFRelease(self.0) };
        }
    }
}

/// A new string, the caller's to release.
fn string(s: &str) -> CFTypeRef {
    unsafe { CFStringCreateWithBytes(std::ptr::null(), s.as_ptr(), s.len() as CFIndex, UTF8, 0) }
}

fn text(s: CFTypeRef) -> Option<String> {
    unsafe {
        if s.is_null() || CFGetTypeID(s) != CFStringGetTypeID() {
            return None;
        }
        let mut buf = vec![0u8; CFStringGetLength(s) as usize * 4 + 1];
        if CFStringGetCString(s, buf.as_mut_ptr().cast(), buf.len() as CFIndex, UTF8) == 0 {
            return None;
        }
        CStr::from_bytes_until_nul(&buf).ok().map(|c| c.to_string_lossy().into_owned())
    }
}

/// `AUPreset`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Preset {
    number: i32,
    name: CFTypeRef,
}

/// The most steps a parameter names one by one.
const NAMED: f64 = 512.0;

pub fn info(u: &Unit, id: u32, scope: u32, element: u32) -> Result<(u32, bool), OSStatus> {
    let ptr = size_of::<CFTypeRef>() as u32;
    let known = [prop::CLASS_INFO, prop::PARAMETER_VALUE_STRINGS, prop::ELEMENT_NAME, prop::COCOA_UI, prop::PARAMETER_STRING_FROM_VALUE, own::PRESENT_PRESET];
    if !known.contains(&id) {
        return Err(error::INVALID_PROPERTY);
    }
    if id == prop::ELEMENT_NAME {
        return match scope {
            scope::OUTPUT if (element as usize) < u.buses.len() => Ok((ptr, false)),
            scope::OUTPUT => Err(error::INVALID_ELEMENT),
            _ => Err(error::INVALID_PROPERTY),
        };
    }
    if scope != scope::GLOBAL {
        return Err(error::INVALID_SCOPE);
    }
    match id {
        prop::PARAMETER_VALUE_STRINGS => match u.params.iter().find(|p| p.id == element) {
            Some(p) if p.stepped && p.max - p.min < NAMED => Ok((ptr, false)),
            Some(_) => Err(error::INVALID_PROPERTY),
            None => Err(error::INVALID_PARAMETER),
        },
        prop::PARAMETER_STRING_FROM_VALUE => Ok((size_of::<StringFromValue>() as u32, false)),
        prop::COCOA_UI if u.plugin.gui.is_null() => Err(error::INVALID_PROPERTY),
        prop::COCOA_UI => Ok((size_of::<CocoaViewInfo>() as u32, false)),
        own::PRESENT_PRESET => Ok((size_of::<Preset>() as u32, true)),
        _ => Ok((ptr, true)),
    }
}

/// # Safety
/// `out` has room for `info`'s size.
pub unsafe fn get(u: &Unit, id: u32, element: u32, out: *mut c_void) -> Result<(), OSStatus> {
    unsafe {
        match id {
            prop::CLASS_INFO => {
                out.cast::<CFTypeRef>().write_unaligned(save(u).ok_or(error::INVALID_PROPERTY_VALUE)?);
            }
            prop::PARAMETER_INFO => {
                let p = u.params.iter().find(|p| p.id == element).ok_or(error::INVALID_PARAMETER)?;
                let mut name = [0u8; 52];
                for (to, b) in name[..51].iter_mut().zip(p.name.bytes()) {
                    *to = b;
                }
                let strings = if p.stepped { param_flag::VALUES_HAVE_STRINGS } else { 0 };
                out.cast::<ParameterInfo>().write_unaligned(ParameterInfo {
                    name,
                    unit_name: std::ptr::null(),
                    clump: 0,
                    cf_name: string(&p.name),
                    unit: if p.stepped { UNIT_INDEXED } else { 0 },
                    min: p.min as f32,
                    max: p.max as f32,
                    default: p.default as f32,
                    flags: param_flag::READABLE | param_flag::WRITABLE | param_flag::HAS_CF_NAME | param_flag::CF_NAME_RELEASE | strings,
                });
            }
            prop::PARAMETER_VALUE_STRINGS => {
                let p = u.params.iter().find(|p| p.id == element).ok_or(error::INVALID_PARAMETER)?;
                let all: Vec<Owned> = (0..=(p.max - p.min) as i64).map(|i| Owned(string(&u.plugin.value_text(p.id, p.min + i as f64).unwrap_or_default()))).collect();
                let raw: Vec<CFTypeRef> = all.iter().map(|s| s.0).collect();
                out.cast::<CFTypeRef>().write_unaligned(CFArrayCreate(std::ptr::null(), raw.as_ptr(), raw.len() as CFIndex, &raw const kCFTypeArrayCallBacks));
            }
            prop::PARAMETER_STRING_FROM_VALUE => {
                let asked = &mut *out.cast::<StringFromValue>();
                let v = match asked.value.as_ref() {
                    Some(&v) => f64::from(v),
                    None => u.value(asked.id).ok_or(error::INVALID_PARAMETER)?,
                };
                asked.string = string(&u.plugin.value_text(asked.id, v).ok_or(error::INVALID_PARAMETER)?);
            }
            prop::ELEMENT_NAME => out.cast::<CFTypeRef>().write_unaligned(string(&u.buses[element as usize])),
            prop::COCOA_UI => out.cast::<CocoaViewInfo>().write_unaligned(view_info().ok_or(error::INVALID_PROPERTY)?),
            own::PRESENT_PRESET => {
                let p = u.preset.lock().map_err(|_| error::PARAM)?;
                out.cast::<Preset>().write_unaligned(Preset { number: p.0, name: string(&p.1) });
            }
            _ => return Err(error::INVALID_PROPERTY),
        }
    }
    Ok(())
}

/// # Safety
/// `data` holds the property's value.
pub unsafe fn set(u: &Unit, id: u32, data: *const c_void) -> Result<(), OSStatus> {
    unsafe {
        match id {
            prop::CLASS_INFO => load(u, data.cast::<CFTypeRef>().read_unaligned()),
            own::PRESENT_PRESET => {
                let p = data.cast::<Preset>().read_unaligned();
                // There are no factory presets; a user's is only named here, its state comes by itself.
                if p.number >= 0 {
                    return Err(error::INVALID_PROPERTY_VALUE);
                }
                *u.preset.lock().map_err(|_| error::PARAM)? = (p.number, text(p.name).unwrap_or_default());
                Ok(())
            }
            _ => Err(error::INVALID_PROPERTY),
        }
    }
}

fn codes(u: &Unit) -> [(&'static str, u32); 3] {
    [("type", u.desc.kind), ("subtype", u.desc.subtype), ("manufacturer", u.desc.manufacturer)]
}

/// The state as hosts keep it: a dictionary that says whose it is, with the plugin's own bytes in "data".
fn save(u: &Unit) -> Option<CFTypeRef> {
    u.settle();
    let state = u.plugin.save()?;
    unsafe {
        let d = CFDictionaryCreateMutable(std::ptr::null(), 0, &raw const kCFTypeDictionaryKeyCallBacks, &raw const kCFTypeDictionaryValueCallBacks);
        let put = |k: &str, v: CFTypeRef| {
            let (k, v) = (Owned(string(k)), Owned(v));
            if !v.0.is_null() {
                CFDictionarySetValue(d, k.0, v.0);
            }
        };
        let number = |n: i32| CFNumberCreate(std::ptr::null(), SINT32, (&raw const n).cast());
        put("version", number(0));
        for (k, v) in codes(u) {
            put(k, number(v as i32));
        }
        put("name", string(&u.preset.lock().ok()?.1));
        put("data", CFDataCreate(std::ptr::null(), state.as_ptr(), state.len() as CFIndex));
        Some(d)
    }
}

fn load(u: &Unit, d: CFTypeRef) -> Result<(), OSStatus> {
    unsafe {
        if d.is_null() || CFGetTypeID(d) != CFDictionaryGetTypeID() {
            return Err(error::INVALID_PROPERTY_VALUE);
        }
        let get = |k: &str| {
            let k = Owned(string(k));
            CFDictionaryGetValue(d, k.0)
        };
        for (k, v) in codes(u) {
            let (n, mut had) = (get(k), 0i32);
            if n.is_null() || CFGetTypeID(n) != CFNumberGetTypeID() || CFNumberGetValue(n, SINT32, (&raw mut had).cast()) == 0 || had as u32 != v {
                return Err(error::INVALID_PROPERTY_VALUE);
            }
        }
        let data = get("data");
        if data.is_null() || CFGetTypeID(data) != CFDataGetTypeID() {
            return Err(error::INVALID_PROPERTY_VALUE);
        }
        // Changes from before the load must not come after it.
        u.settle();
        if !u.plugin.load(std::slice::from_raw_parts(CFDataGetBytePtr(data), CFDataGetLength(data) as usize)) {
            return Err(error::INVALID_PROPERTY_VALUE);
        }
        if let (Some(name), Ok(mut p)) = (text(get("name")), u.preset.lock()) {
            *p = (-1, name);
        }
    }
    u.changed(own::PRESENT_PRESET, scope::GLOBAL, 0);
    notify(u, event::VALUE, ANY_PARAMETER);
    Ok(())
}

fn notify(u: &Unit, kind: u32, id: u32) {
    let e = Event { kind, at: Address { unit: u.instance(), id, scope: scope::GLOBAL, element: 0 } };
    unsafe { AUEventListenerNotify(std::ptr::null_mut(), std::ptr::null_mut(), &e) };
}

/// A parameter was turned in the panel.
pub fn tell(u: &Unit, e: Out) {
    match e {
        Out::Value(id) => notify(u, event::VALUE, id),
        Out::Begin(id) => notify(u, event::BEGIN, id),
        Out::End(id) => notify(u, event::END, id),
    }
}

/// The units there are, and the view (an `NSView`) each has open: a host may keep a view longer than its unit.
static OPEN: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());

fn all() -> std::sync::MutexGuard<'static, Vec<(usize, usize)>> {
    OPEN.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn opened(u: &Unit) {
    all().push((std::ptr::from_ref(u) as usize, 0));
}

pub fn closing(u: &Unit) {
    close_view(u);
    all().retain(|o| o.0 != std::ptr::from_ref(u) as usize);
}

fn close_view(u: &Unit) {
    let mut open = all();
    let Some(o) = open.iter_mut().find(|o| o.0 == std::ptr::from_ref(u) as usize && o.1 != 0) else { return };
    o.1 = 0;
    drop(open);
    unsafe {
        if let Some(f) = (*u.plugin.gui).destroy {
            f(u.plugin.raw());
        }
    }
}

/// The two classes are this library's own: another one in the same program with these names would be taken for them.
fn class_name(what: &str) -> CString {
    CString::new(format!("LemonStudioAU{what}_{:x}", &raw const OPEN as usize)).unwrap_or_default()
}

/// Where the bundle is, and the class that makes the view.
fn view_info() -> Option<CocoaViewInfo> {
    classes();
    let mut i = DlInfo { file: std::ptr::null(), base: std::ptr::null_mut(), symbol: std::ptr::null(), address: std::ptr::null_mut() };
    if unsafe { dladdr((&raw const OPEN).cast(), &mut i) } == 0 || i.file.is_null() {
        return None;
    }
    let file = unsafe { CStr::from_ptr(i.file) }.to_str().ok()?;
    // <bundle>/Contents/MacOS/<file>
    let bundle = std::path::Path::new(file).ancestors().nth(3)?.to_str()?;
    let url = unsafe { CFURLCreateFromFileSystemRepresentation(std::ptr::null(), bundle.as_ptr(), bundle.len() as CFIndex, 1) };
    (!url.is_null()).then(|| CocoaViewInfo { bundle: url, class: string(class_name("Factory").to_str().unwrap_or_default()) })
}

unsafe extern "C-unwind" fn interface_version(_: &AnyObject, _: Sel) -> u32 {
    0
}

thread_local!(static MAKING: Cell<bool> = const { Cell::new(false) });

/// `uiViewForAudioUnit:withSize:`: the panel in a view of its size.
unsafe extern "C-unwind" fn make_view(_: &AnyObject, _: Sel, instance: AudioUnit, _: NSSize) -> *mut AnyObject {
    const NONE: *mut AnyObject = std::ptr::null_mut();
    if MAKING.replace(true) {
        return NONE;
    }
    let view = unsafe { view_of(instance) };
    MAKING.set(false);
    view.unwrap_or(NONE)
}

unsafe fn view_of(instance: AudioUnit) -> Option<*mut AnyObject> {
    unsafe {
        let mut u: *const Unit = std::ptr::null();
        let mut size = size_of::<*const Unit>() as u32;
        if AudioUnitGetProperty(instance, own::SELF, scope::GLOBAL, 0, (&raw mut u).cast(), &mut size) != 0 || !all().iter().any(|o| o.0 == u as usize) {
            return None;
        }
        let u = &*u;
        // The plugin has one panel: it moves to the newest view.
        close_view(u);
        let (gui, raw) = (u.plugin.gui.as_ref()?, u.plugin.raw());
        if !gui.create?(raw, CLAP_WINDOW_API_COCOA.as_ptr(), false) {
            return None;
        }
        let (mut w, mut h) = (0, 0);
        gui.get_size?(raw, &mut w, &mut h);
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(f64::from(w), f64::from(h)));
        let made: *mut AnyObject = msg_send![AnyClass::get(&class_name("View"))?, alloc];
        let view: *mut AnyObject = msg_send![made, initWithFrame: frame];
        let window = clap_window { api: CLAP_WINDOW_API_COCOA.as_ptr(), specific: clap_window_handle { cocoa: view.cast() } };
        if let Some(o) = all().iter_mut().find(|o| o.0 == std::ptr::from_ref(u) as usize) {
            o.1 = view as usize;
        }
        if !gui.set_parent?(raw, &window) {
            close_view(u);
            let _: () = msg_send![view, release];
            return None;
        }
        if let Some(f) = gui.show {
            f(raw);
        }
        Some(msg_send![view, autorelease])
    }
}

/// The view goes: so does the panel, if it is still in this one.
unsafe extern "C-unwind" fn dealloc(this: *mut AnyObject, _: Sel) {
    let unit = all().iter().find(|o| o.1 == this as usize).map(|o| o.0);
    if let Some(u) = unit {
        close_view(unsafe { &*(u as *const Unit) });
    }
    if let Some(parent) = AnyClass::get(c"NSView") {
        let _: () = unsafe { msg_send![super(this, parent), dealloc] };
    }
}

fn classes() {
    static MADE: Once = Once::new();
    MADE.call_once(|| {
        let Some(ns_view) = AnyClass::get(c"NSView") else { return };
        if let Some(mut c) = ClassBuilder::new(&class_name("View"), ns_view) {
            unsafe { c.add_method(sel!(dealloc), dealloc as unsafe extern "C-unwind" fn(_, _)) };
            c.register();
        }
        if let Some(mut c) = ClassBuilder::new(&class_name("Factory"), NSObject::class()) {
            if let Some(p) = AnyProtocol::get(c"AUCocoaUIBase") {
                c.add_protocol(p);
            }
            unsafe {
                c.add_method(sel!(interfaceVersion), interface_version as unsafe extern "C-unwind" fn(_, _) -> _);
                c.add_method(sel!(uiViewForAudioUnit:withSize:), make_view as unsafe extern "C-unwind" fn(_, _, _, _) -> _);
            }
            c.register();
        }
    });
}
