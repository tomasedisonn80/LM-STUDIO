// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Multi-core rendering: a pool of worker threads that runs a tick's jobs (mixer tracks, generator channels) in the
//! order a dependency graph allows, the rendering thread taking part and waiting for the last one.
//!
//! - [`Graph`]: jobs `0..n` and their edges, built once (when what it was built from changes) and run every tick.
//!   Every edge goes from a lower job to a higher one, so job order is a valid serial order. A job can be pinned to the
//!   rendering thread ([`Graph::pin`]: a mixer track whose threaded processing is off).
//! - [`Pool`]: the workers. [`Pool::run`] hands them a graph and the job function; a job whose last predecessor
//!   finished is queued, any thread takes it. Nothing allocates, locks or spawns while it runs. Between runs a worker
//!   spins a short while (the next tick usually follows at once while a stream fills its buffer), then parks.
//! - The program's switches (Audio settings ▸ CPU: Multithreaded mixer / generator processing) and its pool:
//!   [`configure`], [`global`]. An engine takes the pool when it is built; the switches count from its next tick.
//! - [`on_audio_thread`]: true on the threads that render (workers always, a thread inside an engine's tick), for plugin
//!   formats that ask (CLAP's `thread-check`).
//!
//! The engine keeps its results identical to rendering on one thread: what tracks add into one bus is summed in a
//! fixed order once its producers are done, never in the order they happen to finish.
// spec: audio/multicore.md

use std::any::Any;
use std::cell::{Cell, UnsafeCell};
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{JoinHandle, Thread};
use std::time::Duration;
#[cfg(test)]
use std::time::Instant;

thread_local! {
    static AUDIO: Cell<bool> = const { Cell::new(false) };
}

/// Whether the calling thread renders audio: a pool's worker, or a thread inside an engine's tick.
pub fn on_audio_thread() -> bool {
    AUDIO.with(Cell::get)
}

/// Marks the calling thread as rendering and flushes floating-point denormals to zero (FTZ/DAZ)
/// until the value is dropped, restoring the previous thread state on exit.
pub struct AudioScope {
    prev_audio: bool,
    #[cfg(target_arch = "x86_64")]
    prev_mxcsr: u32,
    #[cfg(target_arch = "aarch64")]
    prev_fpcr: u64,
}

impl AudioScope {
    #[inline]
    pub fn enter() -> AudioScope {
        let prev_audio = AUDIO.with(|a| a.replace(true));
        #[cfg(target_arch = "x86_64")]
        let prev_mxcsr = unsafe {
            let mut old = 0u32;
            std::arch::asm!("stmxcsr [{}]", in(reg) &mut old, options(nostack, preserves_flags));
            // Bit 15 = FTZ (Flush-To-Zero), Bit 6 = DAZ (Denormals-Are-Zero).
            const FTZ_DAZ: u32 = 0x8040;
            if old & FTZ_DAZ != FTZ_DAZ {
                let new = old | FTZ_DAZ;
                std::arch::asm!("ldmxcsr [{}]", in(reg) &new, options(nostack, preserves_flags));
            }
            old
        };
        #[cfg(target_arch = "aarch64")]
        let prev_fpcr = unsafe {
            let old: u64;
            std::arch::asm!("mrs {}, fpcr", out(reg) old, options(nomem, nostack, preserves_flags));
            // Bit 24 = FZ (Flush-to-zero mode).
            const FZ: u64 = 1 << 24;
            if old & FZ == 0 {
                std::arch::asm!("msr fpcr, {}", in(reg) (old | FZ), options(nomem, nostack, preserves_flags));
            }
            old
        };
        AudioScope {
            prev_audio,
            #[cfg(target_arch = "x86_64")]
            prev_mxcsr,
            #[cfg(target_arch = "aarch64")]
            prev_fpcr,
        }
    }
}

impl Drop for AudioScope {
    #[inline]
    fn drop(&mut self) {
        #[cfg(target_arch = "x86_64")]
        unsafe {
            std::arch::asm!("ldmxcsr [{}]", in(reg) &self.prev_mxcsr, options(nostack, preserves_flags));
        }
        #[cfg(target_arch = "aarch64")]
        unsafe {
            std::arch::asm!("msr fpcr, {}", in(reg) self.prev_fpcr, options(nomem, nostack, preserves_flags));
        }
        AUDIO.with(|a| a.set(self.prev_audio));
    }
}

static AUTO: AtomicBool = AtomicBool::new(false);
static MIXER: AtomicBool = AtomicBool::new(true);
static GENERATORS: AtomicBool = AtomicBool::new(true);
static GLOBAL: Mutex<Option<Arc<Pool>>> = Mutex::new(None);

/// The program's switches: the mixer's tracks and the generator channels on several cores. Engines built with the
/// program's pool read them every tick.
pub fn configure(mixer: bool, generators: bool) {
    MIXER.store(mixer, Ordering::Relaxed);
    GENERATORS.store(generators, Ordering::Relaxed);
}

/// Sets the program's "only when needed" switch: an engine playing live keeps to one thread until its load calls for
/// more (`Multicore`'s gate; spec: audio/multicore.md "Only when needed"). Off by default, as in the tools.
pub fn configure_auto(on: bool) {
    AUTO.store(on, Ordering::Relaxed);
}

/// Whether engines playing live use the workers only when needed.
pub fn auto_on() -> bool {
    AUTO.load(Ordering::Relaxed)
}

/// Whether the mixer runs on several cores (the program's switch).
pub fn mixer_on() -> bool {
    MIXER.load(Ordering::Relaxed)
}

/// Whether the generator channels run on several cores (the program's switch).
pub fn generators_on() -> bool {
    GENERATORS.load(Ordering::Relaxed)
}

/// Sets the program's pool, which engines built from now on use (`None`: they render on one thread).
pub fn set_global(pool: Option<Arc<Pool>>) {
    if let Ok(mut g) = GLOBAL.lock() {
        *g = pool;
    }
}

/// The program's pool. Without one set, `OS_MIX_THREADS=n` in the environment makes one of `n` workers (the tools and
/// the tests use it to render on several cores).
pub fn global() -> Option<Arc<Pool>> {
    let mut g = GLOBAL.lock().ok()?;
    if g.is_none() {
        static FROM_ENV: OnceLock<Option<Arc<Pool>>> = OnceLock::new();
        let env = FROM_ENV.get_or_init(|| {
            let n: usize = std::env::var("OS_MIX_THREADS").ok()?.trim().parse().ok()?;
            (n > 0).then(|| Pool::new(n, None))
        });
        *g = env.clone();
    }
    g.clone()
}

/// Workers for a pool on this machine: half its physical cores, at least one. On a 6-core machine, more workers made
/// every project measured slower, and took several times the CPU (spec: audio/multicore.md "Size"). `physical` is what the caller found out (`None`: the logical count halved when it is even and above 4, a
/// guess at hyper-threading).
pub fn default_workers(physical: Option<usize>) -> usize {
    let logical = std::thread::available_parallelism().map_or(1, |n| n.get());
    let cores = physical.unwrap_or(if logical > 4 && logical % 2 == 0 { logical / 2 } else { logical });
    (cores.clamp(1, logical) / 2).max(1)
}

#[repr(align(64))]
#[derive(Default)]
struct CachePadded<T>(T);

/// Maximum helper workers to activate simultaneously so `1 (caller) + active <= hardware threads`, preventing
/// oversubscribed preemption stalls inside short spin-waits.
#[inline]
fn hw_worker_cap() -> usize {
    static CAP: OnceLock<usize> = OnceLock::new();
    *CAP.get_or_init(|| std::thread::available_parallelism().map_or(1, |n| n.get()).saturating_sub(1).max(1))
}

/// Jobs `0..n` and their edges (each from a lower job to a higher one), with the state of a run.
#[derive(Default)]
pub struct Graph {
    n: usize,
    /// Per job: its number of predecessors; where its successors start in `next` (`n + 1` entries).
    deps: Vec<u32>,
    first: Vec<u32>,
    next: Vec<u32>,
    /// Some two jobs can run at once (else running the jobs in order on one thread is as fast).
    wide: bool,
    /// Maximum number of jobs at any single dependency level (caps how many workers Pool::run wakes).
    max_parallel: usize,
    /// Per job: runs on the rendering thread only (lane 0).
    pinned: Vec<bool>,
    /// A run: predecessors still to finish per job, the queue of jobs ready (job + 1; 0 = being written), its read and
    /// write ends, and the jobs finished.
    pending: Vec<AtomicU32>,
    ready: Vec<AtomicU32>,
    head: CachePadded<AtomicUsize>,
    tail: CachePadded<AtomicUsize>,
    /// The queue of pinned jobs ready, which only the rendering thread reads (job + 1; 0 = being written).
    ready0: Vec<AtomicU32>,
    head0: AtomicUsize,
    tail0: AtomicUsize,
    done: CachePadded<AtomicUsize>,
    /// Scratch for `set`: each job's level, and the jobs per level.
    level: Vec<u32>,
    per: Vec<u32>,
}

impl Graph {
    /// Builds the graph of `n` jobs and `edges` (sorted and deduplicated here). Allocates only to grow.
    pub fn set(&mut self, n: usize, edges: &mut Vec<(u32, u32)>) {
        edges.sort_unstable();
        edges.dedup();
        debug_assert!(edges.iter().all(|&(a, b)| a < b && (b as usize) < n), "edges run forward");
        self.n = n;
        self.deps.clear();
        self.deps.resize(n, 0);
        self.first.clear();
        self.first.resize(n + 1, 0);
        self.next.clear();
        for &(a, b) in edges.iter() {
            self.deps[b as usize] += 1;
            self.first[a as usize + 1] += 1;
            self.next.push(b);
        }
        for j in 0..n {
            self.first[j + 1] += self.first[j];
        }
        // Each job's level: one past its latest predecessor's. Two jobs on one level can run at once.
        self.level.clear();
        self.level.resize(n, 0);
        self.per.clear();
        self.per.resize(n, 0);
        for &(a, b) in edges.iter() {
            self.level[b as usize] = self.level[b as usize].max(self.level[a as usize] + 1);
        }
        for &l in &self.level {
            self.per[l as usize] += 1;
        }
        self.max_parallel = self.per.iter().copied().max().unwrap_or(0) as usize;
        self.wide = self.max_parallel > 1;
        self.pinned.clear();
        self.pinned.resize(n, false);
        while self.pending.len() < n {
            self.pending.push(AtomicU32::new(0));
            self.ready.push(AtomicU32::new(0));
            self.ready0.push(AtomicU32::new(0));
        }
    }

    /// Job `j` runs on the rendering thread only (`on`), or on any (the default after `set`).
    pub fn pin(&mut self, j: usize, on: bool) {
        if let Some(p) = self.pinned.get_mut(j) {
            *p = on;
        }
    }

    pub fn len(&self) -> usize {
        self.n
    }

    pub fn is_empty(&self) -> bool {
        self.n == 0
    }

    /// Some two jobs can run at the same time.
    pub fn wide(&self) -> bool {
        self.wide
    }

    /// Job `j`'s successors.
    pub fn successors(&self, j: usize) -> &[u32] {
        &self.next[self.first[j] as usize..self.first[j + 1] as usize]
    }

    /// Ready for a run: every count back at its start, the jobs without predecessors queued.
    /// Called exclusively on the rendering thread before workers enter the run (no concurrent readers).
    fn reset(&self) {
        let mut t = 0usize;
        let mut t0 = 0usize;
        for j in 0..self.n {
            let d = self.deps[j];
            self.pending[j].store(d, Ordering::Relaxed);
            if d == 0 {
                if self.pinned[j] {
                    self.ready0[t0].store(j as u32 + 1, Ordering::Relaxed);
                    t0 += 1;
                } else {
                    self.ready[t].store(j as u32 + 1, Ordering::Relaxed);
                    t += 1;
                }
            }
        }
        for i in t..self.n {
            self.ready[i].store(0, Ordering::Relaxed);
        }
        for i in t0..self.n {
            self.ready0[i].store(0, Ordering::Relaxed);
        }
        self.head.0.store(0, Ordering::Relaxed);
        self.tail.0.store(t, Ordering::Relaxed);
        self.head0.store(0, Ordering::Relaxed);
        self.tail0.store(t0, Ordering::Relaxed);
        self.done.0.store(0, Ordering::Relaxed);
    }

    fn push(&self, j: usize) {
        let (tail, ready) = if self.pinned[j] { (&self.tail0, &self.ready0) } else { (&self.tail.0, &self.ready) };
        let i = tail.fetch_add(1, Ordering::SeqCst);
        ready[i].store(j as u32 + 1, Ordering::Release);
    }
}

/// What the workers run: a graph, and the job function behind a pointer.
#[derive(Clone, Copy)]
struct Batch {
    graph: *const Graph,
    ctx: *const (),
    call: unsafe fn(*const (), usize, usize),
}

/// One worker's place: asleep (parked) or not, and its thread to wake.
#[repr(align(64))]
struct Sleeper {
    asleep: AtomicBool,
    work_asleep: AtomicBool,
    thread: OnceLock<Thread>,
}

struct Shared {
    /// Odd while a run is on, even between runs; each run adds 2.
    generation: CachePadded<AtomicU64>,
    /// Workers between seeing a run and leaving it.
    inside: CachePadded<AtomicUsize>,
    /// A rendering thread is using the pool (another one renders on its own meanwhile).
    taken: AtomicBool,
    stop: AtomicBool,
    batch: UnsafeCell<Batch>,
    /// Calling thread handle for lane 0 wakeups during a run (populated lazily only when lane 0 parks).
    main_thread: UnsafeCell<Option<Thread>>,
    main_asleep: CachePadded<AtomicBool>,
    /// Count of threads currently parked inside `work()`.
    work_waiters: CachePadded<AtomicUsize>,
    /// Number of workers permitted to join the current run (`1..=sleepers.len()`).
    active_workers: AtomicUsize,
    sleepers: Box<[Sleeper]>,
    /// The first panic of a run's jobs, raised again on the rendering thread.
    panic: Mutex<Option<Box<dyn Any + Send>>>,
}

// SAFETY: `batch` and `main_thread` are written only by the thread that holds `taken`, between runs (no worker is
// inside then); workers read them during the run they belong to (see `Pool::run`).
unsafe impl Sync for Shared {}
unsafe impl Send for Shared {}

struct LazySpawn {
    workers: usize,
    init: Option<ThreadInit>,
}

/// Worker threads for rendering on several cores. Shared by engines: one runs on it at a time, another meanwhile renders
/// on its own thread (the results are the same either way).
pub struct Pool {
    shared: Arc<Shared>,
    workers_cap: usize,
    started: AtomicBool,
    lazy: Mutex<Option<LazySpawn>>,
    handles: Mutex<Vec<JoinHandle<()>>>,
}

/// A worker's start: the program's own setup for rendering threads (priority, platform registration).
pub type ThreadInit = Arc<dyn Fn() + Send + Sync>;

/// Park timeout while waiting on a long-running dependency job: periodic voluntary context switches satisfy real-time
/// watchdogs while burning ~0% CPU until woken by `wake_work`.
const WORK_PARK_TIMEOUT: Duration = Duration::from_millis(15);

/// Spin iterations inside `work()` before parking on an unsatisfied dependency (~2-3 us).
const WORK_SPIN_ITERS: u32 = 64;

/// Spin iterations a worker performs between consecutive runs before parking (~8-12 us, bridging back-to-back
/// generator/mixer passes without futex syscalls while avoiding spin-wait CPU waste).
const WORKER_SPIN_ITERS: u32 = 256;

impl Pool {
    fn make_shared(workers: usize) -> Arc<Shared> {
        Arc::new(Shared {
            generation: CachePadded(AtomicU64::new(0)),
            inside: CachePadded(AtomicUsize::new(0)),
            taken: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            batch: UnsafeCell::new(Batch { graph: std::ptr::null(), ctx: std::ptr::null(), call: nothing }),
            main_thread: UnsafeCell::new(None),
            main_asleep: CachePadded(AtomicBool::new(false)),
            work_waiters: CachePadded(AtomicUsize::new(0)),
            active_workers: AtomicUsize::new(0),
            sleepers: (0..workers).map(|_| Sleeper { asleep: AtomicBool::new(false), work_asleep: AtomicBool::new(false), thread: OnceLock::new() }).collect(),
            panic: Mutex::new(None),
        })
    }

    fn spawn_workers(shared: &Arc<Shared>, workers: usize, init: Option<ThreadInit>) -> Vec<JoinHandle<()>> {
        let mut handles = Vec::with_capacity(workers);
        for _ in 0..workers {
            let w = handles.len();
            let (shared, init) = (shared.clone(), init.clone());
            if let Ok(h) = std::thread::Builder::new().name(format!("lemonstudio-mix-{}", w + 1)).spawn(move || {
                AUDIO.with(|a| a.set(true));
                if let Some(init) = init {
                    init();
                }
                let _ = shared.sleepers[w].thread.set(std::thread::current());
                worker(&shared, w);
            }) {
                handles.push(h);
            }
        }
        handles
    }

    /// A pool of `workers` threads, each started with `init`.
    pub fn new(workers: usize, init: Option<ThreadInit>) -> Arc<Pool> {
        let shared = Self::make_shared(workers);
        let handles = Self::spawn_workers(&shared, workers, init);
        let workers_cap = handles.len();
        Arc::new(Pool {
            shared,
            workers_cap,
            started: AtomicBool::new(true),
            lazy: Mutex::new(None),
            handles: Mutex::new(handles),
        })
    }

    /// A pool of up to `workers` threads whose OS threads (and `init`) are spawned lazily on the first `run()`.
    /// Idle sessions and single-threaded workloads incur zero background threads or real-time setup overhead.
    pub fn new_lazy(workers: usize, init: Option<ThreadInit>) -> Arc<Pool> {
        let shared = Self::make_shared(workers);
        Arc::new(Pool {
            shared,
            workers_cap: workers,
            started: AtomicBool::new(workers == 0),
            lazy: Mutex::new((workers > 0).then_some(LazySpawn { workers, init })),
            handles: Mutex::new(Vec::new()),
        })
    }

    #[cold]
    fn ensure_started(&self) {
        let Ok(mut lazy) = self.lazy.lock() else { return };
        if let Some(cfg) = lazy.take() {
            let spawned = Self::spawn_workers(&self.shared, cfg.workers, cfg.init);
            if let Ok(mut h) = self.handles.lock() {
                *h = spawned;
            }
            self.started.store(true, Ordering::Release);
        }
    }

    /// The pool's worker threads.
    pub fn workers(&self) -> usize {
        self.workers_cap
    }

    /// Runs every job of `graph` as `job(j, lane)` (lane 0: the calling thread, 1.. the workers), each once its
    /// predecessors have finished, the calling thread taking part; returns when all have. `false` (nothing run) when
    /// another thread is using the pool. A panic in a job is raised here once every job has run.
    pub fn run<F: Fn(usize, usize) + Sync>(&self, graph: &Graph, job: &F) -> bool {
        let sh = &*self.shared;
        if graph.n == 0 {
            return true;
        }
        if sh.taken.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
            return false;
        }
        if !self.started.load(Ordering::Acquire) {
            self.ensure_started();
        }
        unsafe fn call<F: Fn(usize, usize)>(ctx: *const (), j: usize, lane: usize) {
            unsafe { (*(ctx as *const F))(j, lane) }
        }
        graph.reset();
        let batch = Batch { graph, ctx: job as *const F as *const (), call: call::<F> };
        // SAFETY: no worker is inside a run (the last run waited for them), so none reads batch now.
        unsafe {
            *sh.batch.get() = batch;
        }
        let active = graph.max_parallel.saturating_sub(1).max(1).min(sh.sleepers.len()).min(hw_worker_cap());
        sh.active_workers.store(active, Ordering::Relaxed);
        sh.generation.0.fetch_add(1, Ordering::SeqCst);
        for s in &sh.sleepers[..active] {
            if s.asleep.load(Ordering::SeqCst) {
                if let Some(t) = s.thread.get() {
                    t.unpark();
                }
            }
        }
        work(sh, graph, batch, 0);
        sh.generation.0.fetch_add(1, Ordering::SeqCst);
        wake_work(sh);
        let mut spins = 0u32;
        while sh.inside.0.load(Ordering::Acquire) != 0 {
            spins += 1;
            if spins < 512 {
                std::hint::spin_loop();
            } else {
                std::thread::yield_now();
            }
        }
        // SAFETY: all workers have left the run, so no thread reads `main_thread`.
        unsafe {
            if (*sh.main_thread.get()).is_some() {
                *sh.main_thread.get() = None;
            }
        }
        sh.taken.store(false, Ordering::Release);
        if let Some(p) = sh.panic.lock().ok().and_then(|mut p| p.take()) {
            resume_unwind(p);
        }
        true
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        if let Ok(mut lazy) = self.lazy.lock() {
            *lazy = None;
        }
        for s in self.shared.sleepers.iter() {
            if let Some(t) = s.thread.get() {
                t.unpark();
            }
        }
        if let Ok(mut handles) = self.handles.lock() {
            for h in handles.drain(..) {
                let _ = h.join();
            }
        }
    }
}

unsafe fn nothing(_: *const (), _: usize, _: usize) {}

#[inline]
fn wake_work(sh: &Shared) {
    if sh.work_waiters.0.load(Ordering::SeqCst) == 0 {
        return;
    }
    if sh.main_asleep.0.load(Ordering::SeqCst) {
        // SAFETY: `main_thread` is written by lane 0 before `main_asleep` becomes true, and cleared only after `inside == 0`.
        if let Some(t) = unsafe { (*sh.main_thread.get()).as_ref() } {
            t.unpark();
        }
    }
    let active = sh.active_workers.load(Ordering::Relaxed).min(sh.sleepers.len());
    for s in &sh.sleepers[..active] {
        if s.work_asleep.load(Ordering::SeqCst) {
            if let Some(t) = s.thread.get() {
                t.unpark();
            }
        }
    }
}

/// Takes ready jobs of the run and runs them until every job has finished. The rendering thread (lane 0) takes the
/// pinned ones first; the workers never do.
fn work(sh: &Shared, graph: &Graph, batch: Batch, lane: usize) {
    let n = graph.n;
    let mut idle = 0u32;
    let asleep_flag = if lane == 0 { &sh.main_asleep.0 } else { &sh.sleepers[lane - 1].work_asleep };
    while graph.done.0.load(Ordering::Acquire) < n {
        if lane == 0 {
            let h = graph.head0.load(Ordering::Relaxed);
            if h < graph.tail0.load(Ordering::Acquire) {
                graph.head0.store(h + 1, Ordering::Relaxed);
                let j = loop {
                    match graph.ready0[h].load(Ordering::Acquire) {
                        0 => std::hint::spin_loop(),
                        v => break v as usize - 1,
                    }
                };
                run_job(sh, graph, batch, j, lane);
                idle = 0;
                continue;
            }
        }
        let h = graph.head.0.load(Ordering::Relaxed);
        if h >= graph.tail.0.load(Ordering::Acquire) {
            // Nothing ready: spin briefly for fast handoffs, then park until woken by a successor or completion.
            idle += 1;
            if idle < WORK_SPIN_ITERS {
                std::hint::spin_loop();
            } else {
                if lane == 0 {
                    // Populate main_thread lazily only when lane 0 actually blocks on a dependency.
                    // SAFETY: only lane 0 writes `main_thread`, and workers only read it while `main_asleep == true`.
                    unsafe {
                        if (*sh.main_thread.get()).is_none() {
                            *sh.main_thread.get() = Some(std::thread::current());
                        }
                    }
                }
                asleep_flag.store(true, Ordering::SeqCst);
                sh.work_waiters.0.fetch_add(1, Ordering::SeqCst);
                let still_empty = graph.done.0.load(Ordering::SeqCst) < n
                    && graph.head.0.load(Ordering::SeqCst) >= graph.tail.0.load(Ordering::SeqCst)
                    && (lane != 0 || graph.head0.load(Ordering::SeqCst) >= graph.tail0.load(Ordering::SeqCst));
                if still_empty {
                    std::thread::park_timeout(WORK_PARK_TIMEOUT);
                }
                asleep_flag.store(false, Ordering::SeqCst);
                sh.work_waiters.0.fetch_sub(1, Ordering::SeqCst);
                idle = 0;
            }
            continue;
        }
        if graph.head.0.compare_exchange_weak(h, h + 1, Ordering::AcqRel, Ordering::Relaxed).is_err() {
            continue;
        }
        // The slot was claimed by its writer before it wrote it.
        let j = loop {
            match graph.ready[h].load(Ordering::Acquire) {
                0 => std::hint::spin_loop(),
                v => break v as usize - 1,
            }
        };
        run_job(sh, graph, batch, j, lane);
        idle = 0;
    }
}

/// Runs job `j`, then queues its successors that were waiting for it alone.
fn run_job(sh: &Shared, graph: &Graph, batch: Batch, j: usize, lane: usize) {
    // SAFETY: the job function and its context live until the run is over (`Pool::run` waits for every job).
    if let Err(p) = catch_unwind(AssertUnwindSafe(|| unsafe { (batch.call)(batch.ctx, j, lane) })) {
        if let Ok(mut slot) = sh.panic.lock() {
            slot.get_or_insert(p);
        }
    }
    let mut pushed = false;
    for &s in graph.successors(j) {
        if graph.pending[s as usize].fetch_sub(1, Ordering::AcqRel) == 1 {
            graph.push(s as usize);
            pushed = true;
        }
    }
    let done = graph.done.0.fetch_add(1, Ordering::SeqCst) + 1;
    if pushed || done == graph.n {
        wake_work(sh);
    }
}

fn worker(sh: &Shared, w: usize) {
    let me = &sh.sleepers[w];
    let mut seen = 0u64;
    loop {
        // Wait for a run other than the last one: spin briefly, then park.
        let mut spins = 0u32;
        let g = loop {
            if sh.stop.load(Ordering::Acquire) {
                return;
            }
            let g = sh.generation.0.load(Ordering::Acquire);
            if g & 1 == 1 && g != seen && w < sh.active_workers.load(Ordering::Relaxed) {
                break g;
            }
            spins += 1;
            if spins < WORKER_SPIN_ITERS {
                std::hint::spin_loop();
                continue;
            }
            me.asleep.store(true, Ordering::SeqCst);
            let g = sh.generation.0.load(Ordering::SeqCst);
            if !(g & 1 == 1 && g != seen && w < sh.active_workers.load(Ordering::Relaxed)) && !sh.stop.load(Ordering::SeqCst) {
                std::thread::park();
            }
            me.asleep.store(false, Ordering::SeqCst);
            spins = 0;
        };
        seen = g;
        sh.inside.0.fetch_add(1, Ordering::SeqCst);
        if sh.generation.0.load(Ordering::SeqCst) == g {
            // SAFETY: the run `g` is on and cannot end while this worker is inside it.
            let batch = unsafe { *sh.batch.get() };
            work(sh, unsafe { &*batch.graph }, batch, w + 1);
        }
        sh.inside.0.fetch_sub(1, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Workers with nothing to do while one job takes long (a plugin's first block) sleep: the kernel's cap on a real-time
    /// thread and the watchdog count from a thread's last sleep, and it is not these that are stuck.
    #[cfg(target_os = "linux")]
    #[test]
    fn workers_waiting_for_a_long_job_sleep() {
        // The worker says which thread it is: other tests run pools of their own.
        let id = Arc::new(Mutex::new(String::new()));
        let seen = id.clone();
        let init: ThreadInit = Arc::new(move || {
            let stat = std::fs::read_to_string("/proc/thread-self/stat").unwrap();
            *seen.lock().unwrap() = stat.split_whitespace().next().unwrap().to_string();
        });
        let pool = Pool::new(1, Some(init));
        let mut g = Graph::default();
        // The long job is pinned to the rendering thread, so the worker can only wait for it.
        g.set(3, &mut vec![(0, 1), (1, 2)]);
        g.pin(1, true);
        let t0 = Instant::now();
        while id.lock().unwrap().is_empty() {
            assert!(t0.elapsed() < Duration::from_secs(5), "the worker never started");
            std::thread::sleep(Duration::from_millis(1));
        }
        let task = std::path::Path::new("/proc/self/task").join(id.lock().unwrap().as_str());
        let sleeps = || {
            let text = std::fs::read_to_string(task.join("status")).unwrap();
            text.lines().find_map(|l| l.strip_prefix("voluntary_ctxt_switches:")).unwrap().trim().parse::<u64>().unwrap()
        };
        let before = std::sync::Mutex::new(None);
        pool.run(&g, &|j, _| {
            if j == 1 {
                // The worker has woken for the run by now.
                std::thread::sleep(Duration::from_millis(1));
                *before.lock().unwrap() = Some(sleeps());
                let t0 = Instant::now();
                while t0.elapsed() < Duration::from_millis(150) {
                    std::hint::spin_loop();
                }
                let slept = sleeps() - before.lock().unwrap().unwrap();
                assert!(slept >= 3, "{slept} sleeps while waiting 150 ms");
            }
        });
    }

    /// Every job runs once, after all its predecessors.
    #[test]
    fn jobs_run_once_after_their_predecessors() {
        let pool = Pool::new(3, None);
        let n = 200;
        let mut edges: Vec<(u32, u32)> = (1..n as u32).flat_map(|b| [(b / 2, b), (b / 3, b)]).filter(|e| e.0 < e.1).collect();
        let mut g = Graph::default();
        g.set(n, &mut edges.clone());
        assert!(g.wide());
        for _ in 0..50 {
            let stamp: Vec<AtomicUsize> = (0..n).map(|_| AtomicUsize::new(0)).collect();
            let clock = AtomicUsize::new(1);
            let lanes = AtomicUsize::new(0);
            assert!(pool.run(&g, &|j, lane| {
                lanes.fetch_or(1 << lane, Ordering::Relaxed);
                assert_eq!(stamp[j].swap(clock.fetch_add(1, Ordering::SeqCst), Ordering::SeqCst), 0, "job {j} ran twice");
            }));
            for &(a, b) in &edges {
                let (a, b) = (stamp[a as usize].load(Ordering::SeqCst), stamp[b as usize].load(Ordering::SeqCst));
                assert!(a != 0 && b != 0 && a < b, "{a} before {b}");
            }
        }
        edges.clear();
        g.set(3, &mut edges);
        assert!(g.wide());
        g.set(3, &mut vec![(0, 1), (1, 2)]);
        assert!(!g.wide(), "a chain");
    }

    /// Pinned jobs run on the rendering thread (lane 0) only, after their predecessors; the others on any lane.
    #[test]
    fn pinned_jobs_run_on_the_rendering_thread() {
        let pool = Pool::new(3, None);
        let n = 96;
        let mut edges: Vec<(u32, u32)> = (1..n as u32).map(|b| (b / 4, b)).filter(|e| e.0 < e.1).collect();
        let mut g = Graph::default();
        g.set(n, &mut edges.clone());
        for j in (0..n).filter(|j| j % 3 == 1) {
            g.pin(j, true);
        }
        for _ in 0..50 {
            let stamp: Vec<AtomicUsize> = (0..n).map(|_| AtomicUsize::new(0)).collect();
            let lane_of: Vec<AtomicUsize> = (0..n).map(|_| AtomicUsize::new(usize::MAX)).collect();
            let clock = AtomicUsize::new(1);
            assert!(pool.run(&g, &|j, lane| {
                lane_of[j].store(lane, Ordering::SeqCst);
                assert_eq!(stamp[j].swap(clock.fetch_add(1, Ordering::SeqCst), Ordering::SeqCst), 0, "job {j} ran twice");
            }));
            for j in (0..n).filter(|j| j % 3 == 1) {
                assert_eq!(lane_of[j].load(Ordering::SeqCst), 0, "pinned job {j}");
            }
            for &(a, b) in &edges {
                let (a, b) = (stamp[a as usize].load(Ordering::SeqCst), stamp[b as usize].load(Ordering::SeqCst));
                assert!(a != 0 && b != 0 && a < b, "{a} before {b}");
            }
        }
        // `set` unpins.
        g.set(n, &mut edges);
        assert!(!g.pinned.iter().any(|&p| p));
    }

    /// A pool in use by one thread is refused to another, which renders on its own.
    #[test]
    fn a_busy_pool_is_refused() {
        let pool = Pool::new(1, None);
        let mut g = Graph::default();
        g.set(2, &mut vec![]);
        let inner = AtomicBool::new(true);
        assert!(pool.run(&g, &|_, _| {
            inner.fetch_and(!pool.run(&g, &|_, _| {}), Ordering::SeqCst);
        }));
        assert!(inner.load(Ordering::SeqCst), "refused while running");
    }

    /// A panic in a job comes back on the rendering thread once the run is over; the pool works on.
    #[test]
    fn a_panicking_job_is_raised_after_the_run() {
        let pool = Pool::new(2, None);
        let mut g = Graph::default();
        g.set(8, &mut vec![(0, 7)]);
        let ran = AtomicUsize::new(0);
        let r = catch_unwind(AssertUnwindSafe(|| {
            pool.run(&g, &|j, _| {
                ran.fetch_add(1, Ordering::SeqCst);
                assert!(j != 3, "job 3");
            })
        }));
        assert!(r.is_err());
        assert_eq!(ran.load(Ordering::SeqCst), 8);
        assert!(pool.run(&g, &|_, _| {}));
    }

    /// Workers say they render; other threads only inside a scope.
    #[test]
    fn workers_are_audio_threads() {
        let pool = Pool::new(2, None);
        let mut g = Graph::default();
        g.set(64, &mut vec![]);
        let all = AtomicBool::new(true);
        let _scope = AudioScope::enter();
        pool.run(&g, &|_, _| {
            all.fetch_and(on_audio_thread(), Ordering::SeqCst);
        });
        assert!(all.load(Ordering::SeqCst));
        drop(_scope);
        assert!(!on_audio_thread());
    }
}
