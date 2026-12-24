// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! A link between the host and a bridge process on Linux and macOS: a socket pair, whose end tells each side at once
//! when the other is gone. Messages take turns (a request, its answer), each led by its length.

use std::io::{ErrorKind, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Why a wait ended without a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gone {
    /// The other process ended, or sent what no bridge sends.
    Peer,
    Timeout,
}

/// The largest message taken (a plugin's whole state travels in one).
const LIMIT: usize = 1 << 30;

pub struct Link(UnixStream);

impl Link {
    pub fn send(&self, data: &[u8]) -> Result<(), Gone> {
        let mut s = &self.0;
        // Small messages in one write: one wake-up of the other side.
        if data.len() <= 65536 {
            let mut one = Vec::with_capacity(data.len() + 4);
            one.extend_from_slice(&(data.len() as u32).to_le_bytes());
            one.extend_from_slice(data);
            return s.write_all(&one).map_err(|_| Gone::Peer);
        }
        s.write_all(&(data.len() as u32).to_le_bytes()).and_then(|()| s.write_all(data)).map_err(|_| Gone::Peer)
    }

    /// The other side's next message, in `out`. A message that has begun is always read to its end.
    pub fn recv(&self, out: &mut Vec<u8>, timeout: Option<Duration>) -> Result<(), Gone> {
        if !ready(self.0.as_raw_fd(), timeout) {
            return Err(Gone::Timeout);
        }
        let mut s = &self.0;
        let mut head = [0; 4];
        s.read_exact(&mut head).map_err(|_| Gone::Peer)?;
        let n = u32::from_le_bytes(head) as usize;
        if n > LIMIT {
            return Err(Gone::Peer);
        }
        out.clear();
        match s.take(n as u64).read_to_end(out) {
            Ok(got) if got == n => Ok(()),
            _ => Err(Gone::Peer),
        }
    }

    /// [`Link::recv`] while this thread's windows stay served (Windows needs that; here plugin windows have no message
    /// queue of the system's).
    pub fn recv_pumping(&self, out: &mut Vec<u8>, timeout: Option<Duration>) -> Result<(), Gone> {
        self.recv(out, timeout)
    }
}

/// Waits until `fd` has something to read (its end counts).
fn ready(fd: RawFd, timeout: Option<Duration>) -> bool {
    let end = timeout.map(|t| Instant::now() + t);
    loop {
        // Rounded up: a wait must not turn into a spin below a millisecond.
        let ms = end.map_or(-1, |e| e.saturating_duration_since(Instant::now()).as_micros().div_ceil(1000).min(i32::MAX as u128) as i32);
        let mut p = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
        // SAFETY: one descriptor, owned by the caller.
        let r = unsafe { libc::poll(&mut p, 1, ms) };
        match r {
            1.. => return true,
            0 => return false,
            _ if std::io::Error::last_os_error().kind() == ErrorKind::Interrupted => {}
            _ => return true,
        }
    }
}

/// The three ends one process holds.
pub struct Links {
    pub control: Link,
    pub audio: Link,
    pub notify: Link,
}

/// Starts bridge `cmd` (its switch already given) with the links' names added.
pub fn spawn(mut cmd: Command) -> Result<(Links, Arc<Mutex<Child>>), String> {
    let pair = || UnixStream::pair().map_err(|e| format!("cannot join the plugin bridge: {e}"));
    let (a, b, c) = (pair()?, pair()?, pair()?);
    let theirs = [a.1.as_raw_fd(), b.1.as_raw_fd(), c.1.as_raw_fd()];
    cmd.args(theirs.map(|f| f.to_string()));
    // SAFETY: fcntl may be called between fork and exec. Only this child keeps its ends: they stay close-on-exec here.
    unsafe {
        cmd.pre_exec(move || {
            for f in theirs {
                if libc::fcntl(f, libc::F_SETFD, 0) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            Ok(())
        });
    }
    let child = cmd.spawn().map_err(|e| format!("the plugin bridge did not start: {e}"))?;
    Ok((Links { control: Link(a.0), audio: Link(b.0), notify: Link(c.0) }, Arc::new(Mutex::new(child))))
}

/// The links named by a bridge process's arguments.
pub fn open(args: &[String]) -> Result<Links, String> {
    let mut fds = args.iter().map(|a| a.parse::<RawFd>().ok().filter(|&f| f > 2));
    let mut next = || {
        let fd = fds.next().flatten().ok_or("a plugin bridge is started by Lemon Studio only")?;
        // SAFETY: the host made this descriptor for this process. Programs the plugin starts do not get it.
        unsafe {
            if libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) < 0 {
                return Err("a plugin bridge is started by Lemon Studio only");
            }
            Ok(Link(UnixStream::from_raw_fd(fd)))
        }
    };
    Ok(Links { control: next()?, audio: next()?, notify: next()? })
}

/// The exception code (as the crash guard names them) of a bridge process that ended by itself.
pub fn crash_code(status: std::process::ExitStatus) -> Option<u32> {
    use std::os::unix::process::ExitStatusExt;
    Some(match status.signal()? {
        libc::SIGSEGV | libc::SIGBUS => 0xC000_0005,
        libc::SIGILL | libc::SIGTRAP => 0xC000_001D,
        libc::SIGFPE => 0xC000_0094,
        libc::SIGABRT => 0xE06D_7363,
        _ => return None,
    })
}
