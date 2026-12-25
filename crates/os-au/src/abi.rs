// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The numbers and structures of the version 2 Audio Unit interface (AudioToolbox: `AudioComponent.h`,
//! `AUComponent.h`, `AudioUnitProperties.h`, `AudioUnitUtilities.h`, `MusicDevice.h`).
#![allow(dead_code)]

use std::ffi::c_void;

pub type OSStatus = i32;
pub type CFTypeRef = *const c_void;
pub type AudioComponent = *mut c_void;
pub type AudioUnit = *mut c_void;
pub type AUEventListenerRef = *mut c_void;

pub mod prop {
    pub const CLASS_INFO: u32 = 0;
    pub const PARAMETER_LIST: u32 = 3;
    pub const PARAMETER_INFO: u32 = 4;
    pub const STREAM_FORMAT: u32 = 8;
    pub const ELEMENT_COUNT: u32 = 11;
    pub const LATENCY: u32 = 12;
    pub const SUPPORTED_NUM_CHANNELS: u32 = 13;
    pub const MAXIMUM_FRAMES_PER_SLICE: u32 = 14;
    pub const PARAMETER_VALUE_STRINGS: u32 = 16;
    pub const TAIL_TIME: u32 = 20;
    pub const SET_RENDER_CALLBACK: u32 = 23;
    pub const HOST_CALLBACKS: u32 = 27;
    pub const ELEMENT_NAME: u32 = 30;
    pub const COCOA_UI: u32 = 31;
    pub const PARAMETER_STRING_FROM_VALUE: u32 = 33;
    pub const OFFLINE_RENDER: u32 = 37;
}

pub mod scope {
    pub const GLOBAL: u32 = 0;
    pub const INPUT: u32 = 1;
    pub const OUTPUT: u32 = 2;
}

pub mod param_flag {
    pub const CF_NAME_RELEASE: u32 = 1 << 4;
    pub const METER_READ_ONLY: u32 = 1 << 15;
    pub const VALUES_HAVE_STRINGS: u32 = 1 << 21;
    pub const NON_REAL_TIME: u32 = 1 << 24;
    pub const EXPERT_MODE: u32 = 1 << 26;
    pub const HAS_CF_NAME: u32 = 1 << 27;
    pub const READABLE: u32 = 1 << 30;
    pub const WRITABLE: u32 = 1 << 31;
}

pub mod event {
    pub const VALUE: u32 = 0;
    pub const BEGIN: u32 = 1;
    pub const END: u32 = 2;
    pub const PROPERTY: u32 = 3;
}

/// Tells listeners that any parameter may have changed (`kAUParameterListener_AnyParameter`).
pub const ANY_PARAMETER: u32 = u32::MAX;

/// The unit's name for a parameter unit (`AudioUnitParameterUnit`); 26 names its own.
pub fn unit_name(unit: u32) -> &'static str {
    match unit {
        3 | 16 => "%",
        4 => "s",
        5 => "samples",
        6 | 15 => "°",
        7 | 25 => "x",
        8 => "Hz",
        9 | 20 => "ct",
        10 => "st",
        13 => "dB",
        19 => "m",
        21 => "oct",
        22 => "BPM",
        23 => "beats",
        24 => "ms",
        _ => "",
    }
}
pub const UNIT_INDEXED: u32 = 1;
pub const UNIT_BOOLEAN: u32 = 2;
pub const UNIT_CUSTOM: u32 = 26;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct AudioComponentDescription {
    pub kind: u32,
    pub subtype: u32,
    pub manufacturer: u32,
    pub flags: u32,
    pub flags_mask: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StreamDescription {
    pub sample_rate: f64,
    pub format_id: u32,
    pub format_flags: u32,
    pub bytes_per_packet: u32,
    pub frames_per_packet: u32,
    pub bytes_per_frame: u32,
    pub channels: u32,
    pub bits_per_channel: u32,
    pub reserved: u32,
}

impl StreamDescription {
    /// 32-bit floats, each channel in a buffer of its own: the format every unit takes.
    pub fn floats(rate: u32, channels: u32) -> StreamDescription {
        const FLOAT_PACKED_NON_INTERLEAVED: u32 = 1 | 8 | 32;
        StreamDescription {
            sample_rate: f64::from(rate),
            format_id: u32::from_be_bytes(*b"lpcm"),
            format_flags: FLOAT_PACKED_NON_INTERLEAVED,
            bytes_per_packet: 4,
            frames_per_packet: 1,
            bytes_per_frame: 4,
            channels,
            bits_per_channel: 32,
            reserved: 0,
        }
    }
}

/// `AUChannelInfo`: channel counts a unit takes; -1 is any count, a pair of -1 the same any count on both sides.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ChannelInfo {
    pub ins: i16,
    pub outs: i16,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct AudioBuffer {
    pub channels: u32,
    pub bytes: u32,
    pub data: *mut c_void,
}

/// An `AudioBufferList` with room for the most channels a bus is given here.
#[repr(C)]
pub struct BufferList {
    pub count: u32,
    pub buffers: [AudioBuffer; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct TimeStamp {
    pub sample_time: f64,
    pub host_time: u64,
    pub rate_scalar: f64,
    pub word_clock: u64,
    pub smpte: [u32; 6],
    /// 1: the sample time is valid.
    pub flags: u32,
    pub reserved: u32,
}

pub type RenderProc = unsafe extern "C" fn(*mut c_void, *mut u32, *const TimeStamp, u32, u32, *mut BufferList) -> OSStatus;

#[repr(C)]
pub struct RenderCallback {
    pub proc: RenderProc,
    pub refcon: *mut c_void,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct HostCallbacks {
    pub user: *mut c_void,
    pub beat_and_tempo: unsafe extern "C" fn(*mut c_void, *mut f64, *mut f64) -> OSStatus,
    pub time_location: unsafe extern "C" fn(*mut c_void, *mut u32, *mut f32, *mut u32, *mut f64) -> OSStatus,
    pub transport: unsafe extern "C" fn(*mut c_void, *mut u8, *mut u8, *mut f64, *mut u8, *mut f64, *mut f64) -> OSStatus,
    #[allow(clippy::type_complexity)]
    pub transport2: unsafe extern "C" fn(*mut c_void, *mut u8, *mut u8, *mut u8, *mut f64, *mut u8, *mut f64, *mut f64) -> OSStatus,
}

#[repr(C)]
pub struct ParameterInfo {
    pub name: [u8; 52],
    pub unit_name: CFTypeRef,
    pub clump: u32,
    pub cf_name: CFTypeRef,
    pub unit: u32,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub flags: u32,
}

#[repr(C)]
pub struct StringFromValue {
    pub id: u32,
    pub value: *const f32,
    pub string: CFTypeRef,
}

/// `AudioUnitParameter` and `AudioUnitProperty`, which have the same shape.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Address {
    pub unit: AudioUnit,
    pub id: u32,
    pub scope: u32,
    pub element: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Event {
    pub kind: u32,
    pub at: Address,
}

pub type EventProc = unsafe extern "C" fn(*mut c_void, *mut c_void, *const Event, u64, f32);

#[repr(C)]
pub struct CocoaViewInfo {
    pub bundle: CFTypeRef,
    pub class: CFTypeRef,
}

/// The sizes Apple's headers give these structures on 64-bit Macs.
const _: () = {
    assert!(size_of::<StreamDescription>() == 40);
    assert!(size_of::<TimeStamp>() == 64);
    assert!(size_of::<ParameterInfo>() == 104);
    assert!(size_of::<BufferList>() == 40);
    assert!(size_of::<Event>() == 32);
};
