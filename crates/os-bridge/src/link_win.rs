// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! A link between the host and a bridge process on Windows: shared memory and events (`os_vst2_bridge::ipc`, which the
//! 32-bit VST 2 bridge uses too). Messages take turns: a request, its answer.

use std::os::windows::io::AsRawHandle;
use std::process::{Child, Command};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub use os_vst2_bridge::ipc::Gone;
use os_vst2_bridge::ipc::{Channel, Pump};
use os_vst2_bridge::proto::Header;
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE};

pub struct Link {
    channel: Channel,
    /// The other process, whose end ends a wait.
    peer: HANDLE,
    /// Keeps the host's handle on the process open.
    _child: Option<Arc<Mutex<Child>>>,
    /// What waits on this link let through: a bridge's main thread runs its plugin's windows.
    pump: Pump,
}

// SAFETY: process-wide handles; one thread uses a link at a time.
unsafe impl Send for Link {}
unsafe impl Sync for Link {}

impl Link {
    pub fn send(&self, data: &[u8]) -> Result<(), Gone> {
        self.channel.send(Header::default(), data);
        Ok(())
    }

    fn wait(&self, out: &mut Vec<u8>, pump: Pump, timeout: Option<Duration>) -> Result<(), Gone> {
        self.channel.wait(self.peer, pump, timeout)?;
        *out = self.channel.read().1;
        Ok(())
    }

    pub fn recv(&self, out: &mut Vec<u8>, timeout: Option<Duration>) -> Result<(), Gone> {
        self.wait(out, self.pump, timeout)
    }

    /// [`Link::recv`] while messages sent to this thread's windows are answered: a plugin's editor in one process and
    /// its parent window in the other send each other such messages.
    pub fn recv_pumping(&self, out: &mut Vec<u8>, timeout: Option<Duration>) -> Result<(), Gone> {
        self.wait(out, Pump::Sent, timeout)
    }
}

pub struct Links {
    pub control: Link,
    pub audio: Link,
    pub notify: Link,
}

/// Starts bridge `cmd` (its switch already given) with the links' names added.
pub fn spawn(mut cmd: Command) -> Result<(Links, Arc<Mutex<Child>>), String> {
    use std::os::windows::process::CommandExt;
    static NEXT: AtomicU64 = AtomicU64::new(0);
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let pid = std::process::id();
    let base = format!("Local\\LemonBridge.{pid}.{}", NEXT.fetch_add(1, Ordering::Relaxed));
    let make = |k: &str| Channel::create(&format!("{base}.{k}"));
    let (a, b, c) = (make("control")?, make("audio")?, make("notify")?);
    cmd.arg(&base).arg(pid.to_string()).creation_flags(CREATE_NO_WINDOW);
    let child = Arc::new(Mutex::new(cmd.spawn().map_err(|e| format!("the plugin bridge did not start: {e}"))?));
    let peer = child.lock().unwrap_or_else(|e| e.into_inner()).as_raw_handle() as HANDLE;
    let link = |channel| Link { channel, peer, _child: Some(child.clone()), pump: Pump::None };
    Ok((Links { control: link(a), audio: link(b), notify: link(c) }, child))
}

/// The links named by a bridge process's arguments.
pub fn open(args: &[String]) -> Result<Links, String> {
    let (Some(base), Some(pid)) = (args.first(), args.get(1).and_then(|p| p.parse().ok())) else {
        return Err("a plugin bridge is started by Lemon Studio only".into());
    };
    // SAFETY: only waited on.
    let peer = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    if peer.is_null() {
        return Err("Lemon Studio has ended".into());
    }
    let link = |k: &str, pump| Channel::open(&format!("{base}.{k}")).map(|channel| Link { channel, peer, _child: None, pump });
    Ok(Links { control: link("control", Pump::All)?, audio: link("audio", Pump::None)?, notify: link("notify", Pump::Sent)? })
}

/// The exception code of a bridge process that ended by itself: Windows ends a crashed process with it.
pub fn crash_code(status: std::process::ExitStatus) -> Option<u32> {
    status.code().map(|c| c as u32).filter(|c| c >> 30 == 3)
}
