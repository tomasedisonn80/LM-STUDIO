// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Apple's side of the interface: AudioToolbox, and the few Core Foundation calls its values need.
#![allow(non_snake_case)]

use std::ffi::{c_char, c_void, CStr, CString};
use std::path::Path;

use crate::abi::*;
use crate::id::{fourcc, Code};

type CFIndex = isize;

#[link(name = "AudioToolbox", kind = "framework")]
unsafe extern "C" {
    fn AudioComponentFindNext(after: AudioComponent, desc: *const AudioComponentDescription) -> AudioComponent;
    fn AudioComponentRegister(desc: *const AudioComponentDescription, name: CFTypeRef, version: u32, factory: *const c_void) -> AudioComponent;
    pub fn AudioComponentInstanceNew(component: AudioComponent, out: *mut AudioUnit) -> OSStatus;
    pub fn AudioComponentInstanceDispose(unit: AudioUnit) -> OSStatus;
    pub fn AudioUnitInitialize(unit: AudioUnit) -> OSStatus;
    pub fn AudioUnitUninitialize(unit: AudioUnit) -> OSStatus;
    pub fn AudioUnitGetPropertyInfo(unit: AudioUnit, id: u32, scope: u32, element: u32, size: *mut u32, writable: *mut u8) -> OSStatus;
    pub fn AudioUnitGetProperty(unit: AudioUnit, id: u32, scope: u32, element: u32, data: *mut c_void, size: *mut u32) -> OSStatus;
    pub fn AudioUnitSetProperty(unit: AudioUnit, id: u32, scope: u32, element: u32, data: *const c_void, size: u32) -> OSStatus;
    pub fn AudioUnitGetParameter(unit: AudioUnit, id: u32, scope: u32, element: u32, value: *mut f32) -> OSStatus;
    pub fn AudioUnitSetParameter(unit: AudioUnit, id: u32, scope: u32, element: u32, value: f32, offset: u32) -> OSStatus;
    pub fn AudioUnitRender(unit: AudioUnit, flags: *mut u32, time: *const TimeStamp, bus: u32, frames: u32, data: *mut BufferList) -> OSStatus;
    pub fn AudioUnitReset(unit: AudioUnit, scope: u32, element: u32) -> OSStatus;
    pub fn MusicDeviceMIDIEvent(unit: AudioUnit, status: u32, data1: u32, data2: u32, offset: u32) -> OSStatus;
    fn AUEventListenerCreate(proc: EventProc, user: *mut c_void, run_loop: *mut c_void, mode: CFTypeRef, interval: f32, granularity: f32, out: *mut AUEventListenerRef) -> OSStatus;
    pub fn AUEventListenerAddEventType(listener: AUEventListenerRef, object: *mut c_void, event: *const Event) -> OSStatus;
    pub fn AUListenerDispose(listener: AUEventListenerRef) -> OSStatus;
    pub fn AUParameterSet(sender: AUEventListenerRef, object: *mut c_void, at: *const Address, value: f32, offset: u32) -> OSStatus;
    pub fn AUParameterListenerNotify(sender: AUEventListenerRef, object: *mut c_void, at: *const Address) -> OSStatus;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFRunLoopCommonModes: CFTypeRef;
    fn CFRunLoopGetMain() -> *mut c_void;
    fn CFRelease(cf: CFTypeRef);
    fn CFGetTypeID(cf: CFTypeRef) -> usize;
    fn CFStringGetTypeID() -> usize;
    fn CFNumberGetTypeID() -> usize;
    fn CFDictionaryGetTypeID() -> usize;
    fn CFArrayGetTypeID() -> usize;
    fn CFStringCreateWithCString(alloc: CFTypeRef, s: *const c_char, encoding: u32) -> CFTypeRef;
    fn CFStringGetLength(s: CFTypeRef) -> CFIndex;
    fn CFStringGetCString(s: CFTypeRef, buf: *mut c_char, size: CFIndex, encoding: u32) -> u8;
    fn CFNumberGetValue(n: CFTypeRef, kind: CFIndex, out: *mut c_void) -> u8;
    fn CFArrayGetCount(a: CFTypeRef) -> CFIndex;
    fn CFArrayGetValueAtIndex(a: CFTypeRef, i: CFIndex) -> CFTypeRef;
    fn CFDictionaryGetValue(d: CFTypeRef, key: CFTypeRef) -> CFTypeRef;
    fn CFBundleGetValueForInfoDictionaryKey(bundle: CFTypeRef, key: CFTypeRef) -> CFTypeRef;
    fn CFBundleGetFunctionPointerForName(bundle: CFTypeRef, name: CFTypeRef) -> *const c_void;
    fn CFDataCreate(alloc: CFTypeRef, bytes: *const u8, len: CFIndex) -> CFTypeRef;
    fn CFDataGetBytePtr(d: CFTypeRef) -> *const u8;
    fn CFDataGetLength(d: CFTypeRef) -> CFIndex;
    fn CFPropertyListCreateData(alloc: CFTypeRef, plist: CFTypeRef, format: CFIndex, options: usize, error: *mut CFTypeRef) -> CFTypeRef;
    fn CFPropertyListCreateWithData(alloc: CFTypeRef, data: CFTypeRef, options: usize, format: *mut CFIndex, error: *mut CFTypeRef) -> CFTypeRef;
}

const UTF8: u32 = 0x0800_0100;

/// A Core Foundation value this side owns.
pub struct Owned(pub CFTypeRef);

impl Owned {
    fn new(p: CFTypeRef) -> Option<Owned> {
        (!p.is_null()).then_some(Owned(p))
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: made from a non-null value this side was given to keep.
        unsafe { CFRelease(self.0) };
    }
}

fn cf_string(s: &str) -> Option<Owned> {
    let c = CString::new(s).ok()?;
    // SAFETY: a NUL-terminated string, copied.
    Owned::new(unsafe { CFStringCreateWithCString(std::ptr::null(), c.as_ptr(), UTF8) })
}

/// The text of string `s` (not released).
pub fn string(s: CFTypeRef) -> Option<String> {
    // SAFETY: a value of the string type, read into a buffer long enough for it in UTF-8.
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

fn array(a: CFTypeRef) -> Vec<CFTypeRef> {
    // SAFETY: a value of the array type, its items valid while it is.
    unsafe {
        if a.is_null() || CFGetTypeID(a) != CFArrayGetTypeID() {
            return Vec::new();
        }
        (0..CFArrayGetCount(a)).map(|i| CFArrayGetValueAtIndex(a, i)).collect()
    }
}

/// The texts of an array of strings (not released).
pub fn strings(a: CFTypeRef) -> Vec<String> {
    array(a).into_iter().map(|s| string(s).unwrap_or_default()).collect()
}

/// A property list as bytes, and back.
pub fn plist_bytes(plist: &Owned) -> Option<Vec<u8>> {
    const BINARY: CFIndex = 200;
    // SAFETY: a property list; the data is copied out before it goes.
    unsafe {
        let d = Owned::new(CFPropertyListCreateData(std::ptr::null(), plist.0, BINARY, 0, std::ptr::null_mut()))?;
        Some(std::slice::from_raw_parts(CFDataGetBytePtr(d.0), CFDataGetLength(d.0) as usize).to_vec())
    }
}

pub fn plist(bytes: &[u8]) -> Option<Owned> {
    // SAFETY: the bytes are copied; what is made belongs to this side. Units expect a dictionary.
    unsafe {
        let d = Owned::new(CFDataCreate(std::ptr::null(), bytes.as_ptr(), bytes.len() as CFIndex))?;
        let p = Owned::new(CFPropertyListCreateWithData(std::ptr::null(), d.0, 0, std::ptr::null_mut(), std::ptr::null_mut()))?;
        (CFGetTypeID(p.0) == CFDictionaryGetTypeID()).then_some(p)
    }
}

/// A unit a bundle offers.
pub struct Listed {
    pub code: Code,
    pub name: String,
    pub version: u32,
    pub component: AudioComponent,
}

/// The units bundle `path` offers (its `Info.plist`'s `AudioComponents`). The system knows those in the standard
/// folders; one elsewhere is made known to this process here.
pub fn list(path: &Path) -> Result<Vec<Listed>, String> {
    let bundle = os_host::bundle::Bundle::open(path).ok_or_else(|| format!("{}: not a bundle", path.display()))?;
    let b: CFTypeRef = bundle.as_ptr();
    let mut out = Vec::new();
    // SAFETY: values of the bundle's own dictionary, valid while it is, each checked for its type.
    unsafe {
        let key = cf_string("AudioComponents").ok_or("no memory")?;
        for d in array(CFBundleGetValueForInfoDictionaryKey(b, key.0)) {
            if CFGetTypeID(d) != CFDictionaryGetTypeID() {
                continue;
            }
            let get = |k: &str| cf_string(k).map_or(std::ptr::null(), |k| CFDictionaryGetValue(d, k.0));
            let code = |k: &str| string(get(k)).and_then(|s| Some(fourcc(s.as_bytes().try_into().ok()?)));
            let (Some(kind), Some(subtype), Some(manufacturer)) = (code("type"), code("subtype"), code("manufacturer")) else { continue };
            let desc = AudioComponentDescription { kind, subtype, manufacturer, flags: 0, flags_mask: 0 };
            let mut version = 0i32;
            let v = get("version");
            if !v.is_null() && CFGetTypeID(v) == CFNumberGetTypeID() {
                const SINT32: CFIndex = 3;
                CFNumberGetValue(v, SINT32, (&mut version as *mut i32).cast());
            }
            let mut component = AudioComponentFindNext(std::ptr::null_mut(), &desc);
            if component.is_null() {
                let factory = string(get("factoryFunction")).and_then(|f| cf_string(&f)).map_or(std::ptr::null(), |f| CFBundleGetFunctionPointerForName(b, f.0));
                if !factory.is_null() {
                    component = AudioComponentRegister(&desc, get("name"), version as u32, factory);
                    // Its code stays in use until this process ends.
                    std::mem::forget(os_host::bundle::Bundle::open(path));
                }
            }
            if !component.is_null() {
                out.push(Listed { code: Code { kind, subtype, manufacturer }, name: string(get("name")).unwrap_or_default(), version: version as u32, component });
            }
        }
    }
    if out.is_empty() {
        return Err(format!("{}: no Audio Unit in it that this version of macOS takes", path.display()));
    }
    Ok(out)
}

/// A listener on the main thread's run loop, where the unit's editor lives.
///
/// # Safety
/// `user` must stay valid until the listener is disposed of.
pub unsafe fn listen(proc: EventProc, user: *mut c_void) -> AUEventListenerRef {
    let mut l = std::ptr::null_mut();
    unsafe { AUEventListenerCreate(proc, user, CFRunLoopGetMain(), kCFRunLoopCommonModes, 0.02, 0.0, &mut l) };
    l
}

pub use crate::view::View;
