// Copyright (C) 2026 tomasedisonn80
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! One script's thread: the interpreter, `_lemon` (the native module under `host.py`) and the job loop.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use rustpython_vm::builtins::{PyBaseExceptionRef, PyBytes, PyFloat, PyInt, PyStr, PyTuple};
use rustpython_vm::function::PosArgs;
use rustpython_vm::signal::{UserSignalSender, user_signal_channel};
use rustpython_vm::vm::thread::allow_threads;
use rustpython_vm::{AsObject, Interpreter, PyObjectRef, PyResult, Settings, VirtualMachine};

use crate::{In, Out, Source, Value};

/// Module name, whether it is a package, source.
static STDLIB: &[(&str, bool, &str)] = include!(concat!(env!("OUT_DIR"), "/stdlib.rs"));
static OWN: &[(&str, bool, &str)] = &[
    ("midi", false, include_str!("python/midi.py")),
    ("utils", false, include_str!("python/utils.py")),
    ("os", false, include_str!("python/os.py")),
    ("importlib", true, include_str!("python/importlib.py")),
    ("importlib.machinery", false, include_str!("python/machinery.py")),
];

struct Link {
    jobs: Receiver<In>,
    out: Sender<Out>,
    stop: Arc<AtomicBool>,
    modules: Vec<(String, String)>,
}

thread_local! {
    static LINK: RefCell<Option<Link>> = const { RefCell::new(None) };
}

fn with<T>(f: impl FnOnce(&Link) -> T) -> Option<T> {
    LINK.with_borrow(|l| l.as_ref().map(f))
}

/// How long a script that is no longer wanted gets to end by itself.
const GRACE: Duration = Duration::from_secs(1);

/// Gives back the import lock if this thread still has it, as after an interrupted import. All interpreters of the
/// process share it, so none could import again.
fn free_imports(vm: &VirtualMachine) {
    let release = vm.sys_module.get_attr("modules", vm).and_then(|m| m.get_item("_imp", vm)).and_then(|m| m.get_attr("release_lock", vm));
    if let Ok(release) = release {
        // It raises an error once the lock is not this thread's. Imports are never this deep.
        let _ = (0..1000).find(|_| release.call((), vm).is_err());
    }
}

/// Stops the Python code a thread is running.
pub(crate) struct Interrupt {
    signal: UserSignalSender,
    /// Gone when the thread is.
    alive: Weak<()>,
}

impl Interrupt {
    /// Interrupts until the thread has ended, if it does not end by itself soon: only one in a long loop has to be
    /// interrupted, and doing that to one in the middle of an import can hold up the others (`free_imports`). The interpreters of a process share the flag that says a signal waits,
    /// so another one can take it first: hence the repeats, from a thread of their own.
    pub(crate) fn until_ended(self) {
        let _ = std::thread::Builder::new().name("controller-script-stop".into()).spawn(move || {
            let start = Instant::now();
            while self.alive.strong_count() > 0 && start.elapsed() < GRACE {
                std::thread::sleep(Duration::from_millis(5));
            }
            while self.alive.strong_count() > 0 {
                let stop = Box::new(|vm: &VirtualMachine| Err(vm.new_exception_msg(vm.ctx.exceptions.system_exit.to_owned(), "the script was stopped".into())));
                if self.signal.send(stop).is_err() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        });
    }
}

fn to_py(v: Value, vm: &VirtualMachine) -> PyObjectRef {
    match v {
        Value::None => vm.ctx.none(),
        Value::Bool(b) => vm.ctx.new_bool(b).into(),
        Value::Int(i) => vm.ctx.new_int(i).into(),
        Value::Float(f) => vm.ctx.new_float(f).into(),
        Value::Str(s) => vm.ctx.new_str(s).into(),
        Value::Bytes(b) => vm.ctx.new_bytes(b).into(),
        Value::Tuple(t) => vm.ctx.new_tuple(t.into_iter().map(|v| to_py(v, vm)).collect()).into(),
    }
}

fn from_py(o: &PyObjectRef, vm: &VirtualMachine) -> PyResult<Value> {
    if vm.is_none(o) {
        return Ok(Value::None);
    }
    if o.class().is(vm.ctx.types.bool_type) {
        return Ok(Value::Bool(o.is(&vm.ctx.true_value)));
    }
    if let Some(i) = o.downcast_ref::<PyInt>() {
        return i64::try_from(i.as_bigint()).map(Value::Int).map_err(|_| vm.new_overflow_error("the number is too large"));
    }
    if let Some(f) = o.downcast_ref::<PyFloat>() {
        return Ok(Value::Float(f.to_f64()));
    }
    if let Some(s) = o.downcast_ref::<PyStr>() {
        return Ok(Value::Str(s.to_string_lossy().into_owned()));
    }
    if let Some(b) = o.downcast_ref::<PyBytes>() {
        return Ok(Value::Bytes(b.as_bytes().to_vec()));
    }
    if let Some(t) = o.downcast_ref::<PyTuple>() {
        return Ok(Value::Tuple(t.iter().map(|v| from_py(v, vm)).collect::<PyResult<_>>()?));
    }
    Err(vm.new_type_error(format!("a {} cannot be passed to Lemon Studio", o.class().name())))
}

#[rustpython_vm::pymodule]
mod _lemon {
    use super::*;

    /// Calls API function `name` in Lemon Studio and waits for its result.
    #[pyfunction]
    fn call(name: String, args: PosArgs, vm: &VirtualMachine) -> PyResult {
        let args = args.iter().map(|a| from_py(a, vm)).collect::<PyResult<Vec<_>>>()?;
        let answer = with(|l| {
            if l.stop.load(Ordering::Relaxed) || l.out.send(Out::Request { name, args }).is_err() {
                return None;
            }
            // Waiting, the thread must not hold up a garbage collection, which stops every interpreter.
            match allow_threads(vm, || l.jobs.recv()) {
                Ok(In::Reply(r)) => Some(r),
                _ => None,
            }
        });
        match answer.flatten() {
            Some(Ok(v)) => Ok(to_py(v, vm)),
            Some(Err(e)) => Err(vm.new_type_error(e)),
            None => Err(vm.new_exception_msg(vm.ctx.exceptions.system_exit.to_owned(), "the script was stopped".into())),
        }
    }

    #[pyfunction]
    fn write(text: String) {
        with(|l| l.out.send(Out::Print(text)));
    }

    #[pyfunction]
    fn api() -> &'static str {
        crate::API
    }

    /// The source of importable module `name`: (source, whether it is a package), or None.
    #[pyfunction]
    fn source(name: String, vm: &VirtualMachine) -> PyObjectRef {
        // Lemon Studio's modules first, then the files beside the script, then the standard library.
        let bundled = |all: &[(&str, bool, &str)]| all.iter().find(|m| m.0 == name).map(|m| (m.2.to_string(), m.1));
        let beside = || {
            with(|l| {
                let package = l.modules.iter().any(|m| m.0.strip_prefix(&name).is_some_and(|r| r.starts_with('.')));
                l.modules.iter().find(|m| m.0 == name).map(|m| (m.1.clone(), package)).or_else(|| package.then(|| (String::new(), true)))
            })
            .flatten()
        };
        match bundled(OWN).or_else(beside).or_else(|| bundled(STDLIB)) {
            Some((text, package)) => vm.ctx.new_tuple(vec![vm.ctx.new_str(text).into(), vm.ctx.new_bool(package).into()]).into(),
            None => vm.ctx.none(),
        }
    }
}

pub(crate) fn run(source: Source, jobs: Receiver<In>, out: Sender<Out>, stop: Arc<AtomicBool>, interrupt: Arc<Mutex<Option<Interrupt>>>) {
    let alive = Arc::new(());
    let (signal, signals) = user_signal_channel();
    LINK.set(Some(Link { jobs, out: out.clone(), stop: stop.clone(), modules: source.modules }));
    let mut settings = Settings::default();
    settings.install_signal_handlers = false;
    settings.import_site = false;
    let builder = Interpreter::builder(settings);
    let mut defs = rustpython_stdlib::stdlib_module_defs(&builder.ctx);
    defs.push(_lemon::module_def(&builder.ctx));
    let interp = builder.add_native_modules(&defs).init_hook(move |vm| vm.set_user_signal_channel(signals)).build();
    // Only now can it be interrupted: an interpreter stopped while it starts panics, and the others then hang.
    if let Ok(mut i) = interrupt.lock() {
        *i = Some(Interrupt { signal, alive: Arc::downgrade(&alive) });
    }
    // `Script::drop` sets this before it looks for the interrupt, so one dropped until now is seen here.
    if stop.load(Ordering::SeqCst) {
        LINK.set(None);
        return;
    }
    interp.enter(|vm| {
        serve(vm, source.text, source.file, &out, &stop);
        // No interrupts while the interpreter is taken down.
        drop(alive);
        free_imports(vm);
    });
    LINK.set(None);
}

/// Runs the script's body, then its jobs until it is no longer wanted.
fn serve(vm: &VirtualMachine, text: String, file: String, out: &Sender<Out>, stop: &AtomicBool) {
    let error = |e: PyBaseExceptionRef| {
        let mut text = String::new();
        let _ = vm.write_exception(&mut text, &e);
        let _ = out.send(Out::Error(text.trim_end().to_string()));
    };
    let host = vm.new_scope_with_builtins();
    if let Err(e) = vm.run_string(host.clone(), include_str!("python/host.py"), "host.py") {
        return error(e);
    }
    let Ok(run) = host.globals.get_item("run", vm) else { return };
    let mut job = Some(("@load".to_string(), vec![Value::Str(text), Value::Str(file)]));
    while let Some((name, args)) = job.take() {
        let loading = name == "@load";
        let args: Vec<PyObjectRef> = std::iter::once(Value::Str(name)).chain(args).map(|v| to_py(v, vm)).collect();
        match run.call(args, vm).and_then(|r| from_py(&r, vm)) {
            Ok(Value::Tuple(names)) if loading => {
                let _ = out.send(Out::Loaded(names.iter().filter_map(|n| n.str().map(String::from)).collect()));
            }
            Ok(v) => {
                let _ = out.send(Out::Done(v));
            }
            Err(e) => error(e),
        }
        while job.is_none() && !stop.load(Ordering::Relaxed) {
            match with(|l| allow_threads(vm, || l.jobs.recv())) {
                Some(Ok(In::Call(name, args))) => job = Some((name, args)),
                // An answer to a request nobody waits for.
                Some(Ok(In::Reply(_))) => {}
                _ => return,
            }
        }
    }
}
