// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! A unit's editor: its own Cocoa view, else the system's generic one.

use std::ffi::c_void;

use objc2::ffi::objc_msgSend;
use objc2::rc::{autoreleasepool, Retained};
use objc2::runtime::{AnyClass, AnyObject, Sel};
use objc2::{msg_send, sel};
use objc2_foundation::{NSRect, NSSize};

use crate::abi::*;
use crate::sys::{AudioUnitGetProperty, Owned};

#[link(name = "CoreAudioKit", kind = "framework")]
unsafe extern "C" {}

/// An open editor. Main thread only.
pub struct View(Retained<AnyObject>);

impl View {
    /// Opens the editor of `unit` in `parent` (an `NSView`).
    pub fn open(unit: AudioUnit, parent: *mut c_void) -> Option<View> {
        if parent.is_null() {
            return None;
        }
        autoreleasepool(|_| {
            // SAFETY: messages of the documented classes, on the main thread; `parent` is the frame's view.
            unsafe {
                let view = own(unit).or_else(|| generic(unit))?;
                let _: () = msg_send![parent.cast::<AnyObject>(), addSubview: &*view];
                Some(View(view))
            }
        })
    }

    /// Its size, in points.
    pub fn size(&self) -> (f64, f64) {
        // SAFETY: an `NSView`'s own method.
        let r: NSRect = unsafe { msg_send![&*self.0, frame] };
        (r.size.width, r.size.height)
    }
}

impl Drop for View {
    fn drop(&mut self) {
        // SAFETY: as above.
        autoreleasepool(|_| unsafe {
            let _: () = msg_send![&*self.0, removeFromSuperview];
        });
    }
}

/// The view the unit brings: a class of a bundle it names, that makes views for units (`AUCocoaUIBase`).
unsafe fn own(unit: AudioUnit) -> Option<Retained<AnyObject>> {
    unsafe {
        // The property may name several classes: room for them, the first is used.
        let mut info = [std::ptr::null::<c_void>(); 16];
        let mut size = size_of_val(&info) as u32;
        if AudioUnitGetProperty(unit, prop::COCOA_UI, scope::GLOBAL, 0, info.as_mut_ptr().cast(), &mut size) != 0 {
            return None;
        }
        let given: Vec<Owned> = info.iter().take(size as usize / size_of::<CFTypeRef>()).filter(|p| !p.is_null()).map(|&p| Owned(p)).collect();
        let [url, class, ..] = given.as_slice() else { return None };
        // The URL and string are their Objective-C classes too.
        let bundle: Option<Retained<AnyObject>> = msg_send![AnyClass::get(c"NSBundle")?, bundleWithURL: url.0.cast::<AnyObject>()];
        let class: Option<&AnyClass> = msg_send![&*bundle?, classNamed: class.0.cast::<AnyObject>()];
        let factory: Option<Retained<AnyObject>> = msg_send![class?, new];
        // Sent by hand: what the unit's type is called differs between plugins, and `msg_send!` insists on one name.
        let send: unsafe extern "C-unwind" fn(*const AnyObject, Sel, AudioUnit, NSSize) -> *mut AnyObject = std::mem::transmute(objc_msgSend as unsafe extern "C-unwind" fn());
        Retained::retain_autoreleased(send(&*factory?, sel!(uiViewForAudioUnit:withSize:), unit, NSSize::new(0.0, 0.0)))
    }
}

/// The system's view for units without one.
unsafe fn generic(unit: AudioUnit) -> Option<Retained<AnyObject>> {
    unsafe {
        let made: *mut AnyObject = msg_send![AnyClass::get(c"AUGenericView")?, alloc];
        let send: unsafe extern "C-unwind" fn(*mut AnyObject, Sel, AudioUnit) -> *mut AnyObject = std::mem::transmute(objc_msgSend as unsafe extern "C-unwind" fn());
        Retained::from_raw(send(made, sel!(initWithAudioUnit:), unit))
    }
}
