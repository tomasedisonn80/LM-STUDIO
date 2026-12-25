// Copyright (C) 2026 tomasedisonn80
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The Python that controller scripts run in. Each device's script has its own interpreter on its own thread, which
//! stays alive while the script is loaded: its globals keep their values between events. The interpreter is part of
//! the program (RustPython), so no Python installation is needed; a script reaches Lemon Studio only through the
//! modules of `api.txt`, and has no access to files, processes or the network.
//!
//! A `Script` runs one job at a time (`Script::call`). While it runs, every API function it calls arrives as
//! `Out::Request`, which the owner answers with `Script::reply` from its own state, so a script always reads the
//! present and sees what it just changed.

mod host;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The functions scripts can call, one `module.name(parameters) -> result` line each.
pub const API: &str = include_str!("api.txt");

/// A value on its way into or out of a script.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Value {
    #[default]
    None,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Bytes(Vec<u8>),
    Tuple(Vec<Value>),
}

impl Value {
    pub fn int(&self) -> Option<i64> {
        match *self {
            Value::Bool(b) => Some(i64::from(b)),
            Value::Int(i) => Some(i),
            Value::Float(f) if f.is_finite() => Some(f as i64),
            _ => None,
        }
    }

    pub fn float(&self) -> Option<f64> {
        match *self {
            Value::Bool(b) => Some(f64::from(u8::from(b))),
            Value::Int(i) => Some(i as f64),
            Value::Float(f) => Some(f),
            _ => None,
        }
    }

    pub fn str(&self) -> Option<&str> {
        if let Value::Str(s) = self { Some(s) } else { None }
    }

    /// Bytes, or a string's characters below 256 (`device.midiOutSysex` takes both).
    pub fn bytes(&self) -> Option<Vec<u8>> {
        match self {
            Value::Bytes(b) => Some(b.clone()),
            Value::Str(s) => s.chars().map(|c| u8::try_from(u32::from(c)).ok()).collect(),
            _ => None,
        }
    }
}

macro_rules! from {
    ($($t:ty => $v:ident as $e:expr;)*) => { $(impl From<$t> for Value { fn from($v: $t) -> Value { $e } })* };
}
from! {
    () => _v as Value::None;
    bool => v as Value::Bool(v);
    i32 => v as Value::Int(v.into());
    u16 => v as Value::Int(v.into());
    u32 => v as Value::Int(v.into());
    i64 => v as Value::Int(v);
    usize => v as Value::Int(v as i64);
    f32 => v as Value::Float(v.into());
    f64 => v as Value::Float(v);
    &str => v as Value::Str(v.into());
    String => v as Value::Str(v);
    Vec<u8> => v as Value::Bytes(v);
}

/// What a script is made of.
#[derive(Debug, Clone, Default)]
pub struct Source {
    /// The file's name, for error messages.
    pub file: String,
    pub text: String,
    /// The other modules it can import: the `.py` files beside it (name, source), packages as `name` and `name.part`.
    pub modules: Vec<(String, String)>,
}

/// What comes out of a script's thread, in order.
#[derive(Debug, Clone, PartialEq)]
pub enum Out {
    /// The script's body ran: the callbacks it defines.
    Loaded(Vec<String>),
    /// It calls an API function and waits for `Script::reply`.
    Request { name: String, args: Vec<Value> },
    /// The job of the last `Script::call` is done.
    Done(Value),
    /// What it printed.
    Print(String),
    /// The body or the job raised an exception: its traceback. The script stays loaded.
    Error(String),
}

pub(crate) enum In {
    Call(String, Vec<Value>),
    Reply(Result<Value, String>),
}

/// A script's thread.
pub struct Script {
    tx: Option<Sender<In>>,
    rx: Receiver<Out>,
    stop: Arc<AtomicBool>,
    interrupt: Arc<Mutex<Option<host::Interrupt>>>,
}

impl Script {
    /// Starts an interpreter and runs the script's body in it; `Out::Loaded` or `Out::Error` follows.
    pub fn start(source: Source) -> std::io::Result<Script> {
        let (tx, jobs) = channel();
        let (out, rx) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let interrupt = Arc::new(Mutex::new(None));
        let (s, i) = (stop.clone(), interrupt.clone());
        // Python's deepest allowed recursion takes more stack than a thread's default.
        std::thread::Builder::new().name("controller-script".into()).stack_size(16 << 20).spawn(move || host::run(source, jobs, out, s, i))?;
        Ok(Script { tx: Some(tx), rx, stop, interrupt })
    }

    /// Runs `name` with `args`: a callback, or one of `host.py`'s jobs (`@midi`, `@eval`). `Out::Done` or `Out::Error`
    /// follows. Not before the last job's.
    pub fn call(&self, name: &str, args: Vec<Value>) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(In::Call(name.into(), args));
        }
    }

    /// Answers `Out::Request`.
    pub fn reply(&self, value: Result<Value, String>) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(In::Reply(value));
        }
    }

    /// The next thing out of the script, if there is one. `Err` when its thread has ended.
    pub fn poll(&self) -> Result<Option<Out>, ()> {
        match self.rx.try_recv() {
            Ok(o) => Ok(Some(o)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(()),
        }
    }

    /// Waits up to `wait` for the next thing out of the script. `Err` when its thread has ended.
    pub fn wait(&self, wait: Duration) -> Result<Option<Out>, ()> {
        match self.rx.recv_timeout(wait) {
            Ok(o) => Ok(Some(o)),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => Err(()),
        }
    }
}

impl Drop for Script {
    /// Ends the thread, also out of an endless loop; nobody waits for it.
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        self.tx = None;
        let interrupt = self.interrupt.lock().map_or(None, |mut i| i.take());
        if let Some(interrupt) = interrupt {
            interrupt.until_ended();
        }
    }
}

#[cfg(test)]
mod tests;
