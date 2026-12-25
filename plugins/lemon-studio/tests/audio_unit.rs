// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The Audio Unit's interface, asked the way a host asks, on any system: its functions by number, its properties, and
//! rendering its buses. No Lemon Studio is started. On a Mac, Apple's own `auval` checks the rest (plugin-hosting.yml).

use std::ffi::c_void;

use lemon_studio::LemonStudioAUFactory;
use os_au_unit::{AudioComponentDescription, MANUFACTURER, StreamDescription, error, prop, scope, select};

#[repr(C)]
struct Interface {
    open: unsafe extern "C" fn(*mut c_void, *mut c_void) -> i32,
    close: unsafe extern "C" fn(*mut c_void) -> i32,
    lookup: unsafe extern "C" fn(i16) -> *const c_void,
}

struct Unit(*mut c_void);

/// Function `$n` of the unit, called with the arguments after itself.
macro_rules! ask {
    ($u:expr, $n:expr $(, $a:expr => $t:ty)*) => {
        unsafe {
            let f = ((*$u.0.cast::<Interface>()).lookup)($n);
            assert!(!f.is_null(), "function {}", $n);
            std::mem::transmute::<*const c_void, unsafe extern "C" fn(*mut c_void $(, $t)*) -> i32>(f)($u.0 $(, $a)*)
        }
    };
}

impl Unit {
    fn new(subtype: &[u8; 4]) -> Option<Unit> {
        let code = |c: &[u8; 4]| u32::from_be_bytes(*c);
        let desc = AudioComponentDescription { kind: code(b"aumu"), subtype: code(subtype), manufacturer: code(&MANUFACTURER), flags: 0, flags_mask: 0 };
        let u = unsafe { LemonStudioAUFactory(&desc) };
        (!u.is_null()).then(|| {
            assert_eq!(unsafe { ((*u.cast::<Interface>()).open)(u, 0x1234 as *mut c_void) }, 0);
            Unit(u)
        })
    }

    fn get<T: Copy + Default>(&self, id: u32, scope: u32, element: u32) -> Result<T, i32> {
        let (mut v, mut size) = (T::default(), size_of::<T>() as u32);
        let e = ask!(self, select::GET_PROPERTY, id => u32, scope => u32, element => u32, (&raw mut v).cast() => *mut c_void, &mut size => *mut u32);
        if e == 0 { Ok(v) } else { Err(e) }
    }

    fn set<T>(&self, id: u32, scope: u32, element: u32, v: T) -> i32 {
        ask!(self, select::SET_PROPERTY, id => u32, scope => u32, element => u32, (&raw const v).cast() => *const c_void, size_of::<T>() as u32 => u32)
    }

    fn render(&self, at: f64, bus: u32, frames: u32, out: &mut [Vec<f32>; 2]) -> i32 {
        #[repr(C)]
        struct List {
            count: u32,
            buffers: [(u32, u32, *mut f32); 2],
        }
        // An `AudioTimeStamp`: the sample time first, 64 bytes in all.
        let time = [at, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        let mut list = List { count: 2, buffers: out.each_mut().map(|c| (1, 4 * c.len() as u32, c.as_mut_ptr())) };
        let mut flags = 0u32;
        ask!(self, select::RENDER, &mut flags => *mut u32, time.as_ptr() => *const f64, bus => u32, frames => u32, &mut list => *mut List)
    }

    fn param(&self, id: u32) -> f32 {
        let mut v = f32::NAN;
        assert_eq!(ask!(self, select::GET_PARAMETER, id => u32, scope::GLOBAL => u32, 0 => u32, &mut v => *mut f32), 0);
        v
    }

    fn set_param(&self, id: u32, v: f32) -> i32 {
        ask!(self, select::SET_PARAMETER, id => u32, scope::GLOBAL => u32, 0 => u32, v => f32, 0 => u32)
    }
}

impl Drop for Unit {
    fn drop(&mut self) {
        assert_eq!(unsafe { ((*self.0.cast::<Interface>()).close)(self.0) }, 0);
    }
}

#[test]
fn a_host_finds_what_an_instrument_has() {
    // SAFETY: the one test of this process.
    unsafe { std::env::set_var("LEMONSTUDIO_PROGRAM", "/none") };
    assert!(Unit::new(b"none").is_none());
    assert!(unsafe { LemonStudioAUFactory(std::ptr::null()) }.is_null());
    for (subtype, buses) in [(b"LmSt", 1), (b"LmSM", 16)] {
        let u = Unit::new(subtype).unwrap();
        assert_eq!(u.get::<u32>(prop::ELEMENT_COUNT, scope::OUTPUT, 0), Ok(buses));
        assert_eq!(u.get::<u32>(prop::ELEMENT_COUNT, scope::INPUT, 0), Ok(0));
        assert_eq!(u.get::<StreamDescription>(prop::STREAM_FORMAT, scope::INPUT, 0), Err(error::INVALID_ELEMENT));
        assert_eq!(u.get::<StreamDescription>(prop::STREAM_FORMAT, scope::OUTPUT, buses), Err(error::INVALID_ELEMENT));
        assert_eq!(u.get::<u32>(12345, scope::GLOBAL, 0), Err(error::INVALID_PROPERTY));

        let mut out = [vec![1.0f32; 512], vec![1.0f32; 512]];
        assert_eq!(u.render(0.0, 0, 512, &mut out), error::UNINITIALIZED);
        assert_eq!(u.set(prop::STREAM_FORMAT, scope::OUTPUT, 0, StreamDescription::floats(96000, 1)), error::FORMAT_NOT_SUPPORTED);
        assert_eq!(u.set(prop::STREAM_FORMAT, scope::OUTPUT, 0, StreamDescription::floats(96000, 2)), 0);
        assert_eq!(u.get::<StreamDescription>(prop::STREAM_FORMAT, scope::OUTPUT, buses - 1), Ok(StreamDescription::floats(96000, 2)));
        assert_eq!(u.set(prop::MAXIMUM_FRAMES_PER_SLICE, scope::GLOBAL, 0, 512u32), 0);
        assert_eq!(ask!(u, select::INITIALIZE), 0);
        assert_eq!(u.set(prop::MAXIMUM_FRAMES_PER_SLICE, scope::GLOBAL, 0, 64u32), error::INITIALIZED);

        // Silence, because no Lemon Studio plays: every bus for one block, then for the next.
        for at in [0.0, 512.0] {
            for bus in 0..buses {
                out[0].fill(1.0);
                assert_eq!(u.render(at, bus, 512, &mut out), 0);
                assert!(out[0].iter().all(|&s| s == 0.0));
            }
        }
        assert_eq!(u.render(1024.0, buses, 512, &mut out), error::INVALID_ELEMENT);
        assert_eq!(u.render(1024.0, 0, 513, &mut out), error::TOO_MANY_FRAMES);
        assert_eq!(ask!(u, select::MIDI_EVENT, 0x90 => u32, 60 => u32, 100 => u32, 5000 => u32), 0);
        assert_eq!(u.render(1024.0, 0, 512, &mut out), 0);
        assert_eq!(ask!(u, select::RESET, 0 => u32, 0 => u32), 0);
        assert_eq!(ask!(u, select::UNINITIALIZE), 0);

        // The panel's two settings.
        let ids = u.get::<[u32; 2]>(prop::PARAMETER_LIST, scope::GLOBAL, 0).unwrap();
        assert_eq!(ids.map(|id| u.param(id)), [64.0, 0.0], "counted from the lowest");
        assert_eq!(u.set_param(ids[0], 56.0), 0);
        assert_eq!(u.set_param(ids[1], 9.0), 0);
        assert_eq!(ids.map(|id| u.param(id)), [56.0, 1.0], "kept in range");
        assert_eq!(u.set_param(77, 0.0), error::INVALID_PARAMETER);
    }
}
