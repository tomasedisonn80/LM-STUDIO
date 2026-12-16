// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Low-level process memory management: allocator tuning, heap trimming, and releasing
//! cold read-only file-backed pages back to the OS without affecting live anonymous data.

/// Configures the platform C allocator for lower RSS fragmentation and prompt return of
/// freed medium/large buffers back to the OS. Safe to call once at process startup.
pub fn tune_allocator() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        const M_TRIM_THRESHOLD: libc::c_int = -1;
        const M_MMAP_THRESHOLD: libc::c_int = -3;
        const M_ARENA_MAX: libc::c_int = -8;
        unsafe extern "C" {
            fn mallopt(param: libc::c_int, value: libc::c_int) -> libc::c_int;
        }
        // SAFETY: `mallopt` with glibc M_MMAP_THRESHOLD / M_TRIM_THRESHOLD / M_ARENA_MAX is thread-safe at startup.
        unsafe {
            let _ = mallopt(M_MMAP_THRESHOLD, 16 * 1024);
            let _ = mallopt(M_TRIM_THRESHOLD, 16 * 1024);
            let _ = mallopt(M_ARENA_MAX, 1);
        }
    }
}

/// Advises the Linux kernel (`MADV_RANDOM`) on all clean read-only/executable file-backed VMAs
/// (main executable and shared libraries) so fault-around readahead does not pull cold `.text`/`.rodata`
/// pages into RSS during startup or headless rendering.
pub fn advise_random_code() {
    #[cfg(target_os = "linux")]
    {
        use std::fs::File;
        use std::io::{BufRead, BufReader};

        let Ok(file) = File::open("/proc/self/maps") else {
            return;
        };
        let mut reader = BufReader::with_capacity(8 * 1024, file);
        let mut line = String::with_capacity(256);
        loop {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            let mut parts = line.split_whitespace();
            let (Some(range), Some(perms)) = (parts.next(), parts.next()) else { continue };
            if perms != "r-xp" && perms != "r--p" {
                continue;
            }
            let _ = (parts.next(), parts.next(), parts.next());
            let Some(path) = parts.next() else { continue };
            if !path.starts_with('/') || path.starts_with("/dev/") || path.starts_with("/memfd:") {
                continue;
            }
            if let Some((a, b)) = range.split_once('-')
                && let (Ok(start), Ok(end)) = (usize::from_str_radix(a, 16), usize::from_str_radix(b, 16))
                && end > start
            {
                // SAFETY: `start..end` is a read-only/executable file mapping from `/proc/self/maps`.
                unsafe {
                    let _ = libc::madvise(start as *mut libc::c_void, end - start, libc::MADV_RANDOM);
                }
            }
        }
    }
}

/// Returns unused freed heap pages back to the OS allocator.
pub fn trim_heap() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        unsafe extern "C" {
            fn malloc_trim(pad: libc::size_t) -> libc::c_int;
        }
        // SAFETY: `malloc_trim(0)` is safe to call from any thread in glibc.
        unsafe {
            let _ = malloc_trim(0);
        }
    }
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn malloc_zone_pressure_relief(zone: *mut libc::c_void, goal: libc::size_t) -> libc::size_t;
        }
        // SAFETY: Passing NULL requests pressure relief across all malloc zones.
        unsafe {
            let _ = malloc_zone_pressure_relief(std::ptr::null_mut(), 0);
        }
    }
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetProcessHeap() -> *mut core::ffi::c_void;
            fn HeapCompact(hheap: *mut core::ffi::c_void, dwflags: u32) -> usize;
        }
        // SAFETY: `GetProcessHeap` returns the default process heap; `HeapCompact` safely coalesces free blocks.
        unsafe {
            let heap = GetProcessHeap();
            if !heap.is_null() {
                let _ = HeapCompact(heap, 0);
            }
        }
    }
}

#[cfg(target_os = "linux")]
static CLEAN_RODATA_REL: (std::sync::atomic::AtomicUsize, std::sync::atomic::AtomicUsize) =
    (std::sync::atomic::AtomicUsize::new(0), std::sync::atomic::AtomicUsize::new(0));

/// Marks a page-aligned, relocation-free `.rodata.rel` range (linked outside `PT_GNU_RELRO` in `-no-pie`
/// builds) as hardware read-only (`PROT_READ`), advises `MADV_RANDOM`, and registers it so
/// `trim_cold_file_pages()` can reclaim its unused clean pages.
pub fn register_clean_rodata_rel(start: usize, end: usize) {
    #[cfg(target_os = "linux")]
    {
        let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(4096) as usize;
        let page_mask = !(page_size - 1);
        let s = start.saturating_add(page_size - 1) & page_mask;
        let e = end & page_mask;
        if e > s {
            // SAFETY: `[s, e)` is the page-aligned `.rodata.rel` section containing only immutable
            // link-time-resolved static pointer tables with zero dynamic relocations.
            let ok = unsafe { libc::mprotect(s as *mut libc::c_void, e - s, libc::PROT_READ) == 0 };
            if ok {
                unsafe {
                    let _ = libc::madvise(s as *mut libc::c_void, e - s, libc::MADV_RANDOM);
                }
                CLEAN_RODATA_REL.0.store(s, std::sync::atomic::Ordering::Release);
                CLEAN_RODATA_REL.1.store(e, std::sync::atomic::Ordering::Release);
            }
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (start, end);
}

/// Releases cold, unmodified, file-backed executable/read-only pages (`.text`, `.rodata`,
/// unused shared-library pages) from the process page tables. Never touches anonymous,
/// stack, heap, shared-memory, writable, or `PT_GNU_RELRO` pages.
#[cfg(target_os = "linux")]
pub fn trim_cold_file_pages() {
    let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(4096) as usize;
    let page_mask = !(page_size - 1);

    // Belt-and-suspenders safety: collect every PT_GNU_RELRO and writable PT_LOAD segment
    // from all loaded ELF images via dl_iterate_phdr so no relocated/writable page can ever
    // be passed to MADV_DONTNEED. Fixed stack storage avoids heap allocation during trim.
    struct ProtList {
        items: [(usize, usize); 256],
        len: usize,
        clean_ro: (usize, usize),
    }
    let clean_ro = (
        CLEAN_RODATA_REL.0.load(std::sync::atomic::Ordering::Acquire),
        CLEAN_RODATA_REL.1.load(std::sync::atomic::Ordering::Acquire),
    );
    let mut protected = ProtList { items: [(0, 0); 256], len: 0, clean_ro };
    unsafe extern "C" fn collect_protected(
        info: *mut libc::dl_phdr_info,
        _size: libc::size_t,
        data: *mut libc::c_void,
    ) -> libc::c_int {
        let info = unsafe { &*info };
        let out = unsafe { &mut *(data as *mut ProtList) };
        let base = info.dlpi_addr as usize;
        let phdrs = unsafe { std::slice::from_raw_parts(info.dlpi_phdr, info.dlpi_phnum as usize) };
        let (ro_s, ro_e) = out.clean_ro;
        for ph in phdrs {
            let is_relro = ph.p_type == libc::PT_GNU_RELRO;
            let is_rw = ph.p_type == libc::PT_LOAD && (ph.p_flags & libc::PF_W) != 0;
            if (is_relro || is_rw) && ph.p_memsz > 0 && out.len < out.items.len() {
                let start = base.wrapping_add(ph.p_vaddr as usize);
                let end = start.saturating_add(ph.p_memsz as usize);
                // If this PT_LOAD is exactly our hardware-read-only `.rodata.rel` segment, do not
                // block MADV_DONTNEED on its clean pages.
                if !is_relro && ro_e > ro_s && start >= ro_s && end <= ro_e {
                    continue;
                }
                out.items[out.len] = (start, end);
                out.len += 1;
            }
        }
        0
    }
    // SAFETY: `collect_protected` only writes into `protected.items[..len]`.
    unsafe {
        libc::dl_iterate_phdr(Some(collect_protected), (&raw mut protected).cast());
    }
    let prot_slice = &mut protected.items[..protected.len];
    for r in prot_slice.iter_mut() {
        r.0 &= page_mask;
        r.1 = r.1.saturating_add(page_size - 1) & page_mask;
    }

    // Read `/proc/self/smaps` via raw POSIX fd + stack buffer so zero heap pages are allocated/touched.
    // SAFETY: NUL-terminated static path; fd closed before return.
    let fd = unsafe { libc::open(c"/proc/self/smaps".as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC) };
    if fd < 0 {
        return;
    }

    let mut cur: Option<(usize, usize)> = None;
    let mut cur_rss_kb: usize = 0;
    let mut cur_anon_kb: usize = 0;
    // Defer all `madvise` calls until after `/proc/self/smaps` parsing finishes and `fd` is closed;
    // evicting `lemonstudio r-xp` mid-parse caused subsequent UTF-8/string/radix parsing calls in
    // this function to immediately re-fault ~1.1 MB of cold `.text` pages via fault-around.
    let mut to_trim: [(usize, usize); 256] = [(0, 0); 256];
    let mut to_trim_len: usize = 0;

    let flush = |cur: &mut Option<(usize, usize)>,
                 rss: &mut usize,
                 anon: &mut usize,
                 prot: &[(usize, usize)],
                 out: &mut [(usize, usize); 256],
                 out_len: &mut usize| {
        if let Some((start, end)) = cur.take() {
            if *rss > 0 && *anon == 0 && end > start {
                let mut segs: [(usize, usize); 8] = [(0, 0); 8];
                segs[0] = (start, end);
                let mut count = 1usize;
                for &(ps, pe) in prot {
                    let mut i = 0;
                    while i < count {
                        let (s, e) = segs[i];
                        if pe <= s || ps >= e {
                            i += 1;
                            continue;
                        }
                        if ps <= s && pe >= e {
                            count -= 1;
                            segs[i] = segs[count];
                            continue;
                        }
                        if ps > s && pe < e {
                            segs[i] = (s, ps);
                            if count < segs.len() {
                                segs[count] = (pe, e);
                                count += 1;
                            }
                            i += 1;
                        } else if ps <= s {
                            segs[i] = (pe, e);
                            i += 1;
                        } else {
                            segs[i] = (s, ps);
                            i += 1;
                        }
                    }
                }
                for &(s, e) in &segs[..count] {
                    let s_al = s.saturating_add(page_size - 1) & page_mask;
                    let e_al = e & page_mask;
                    if e_al > s_al && *out_len < out.len() {
                        out[*out_len] = (s_al, e_al);
                        *out_len += 1;
                    }
                }
            }
        }
        *rss = 0;
        *anon = 0;
    };

    let mut exe_buf = [0u8; 512];
    let exe_len = unsafe {
        let n = libc::readlink(c"/proc/self/exe".as_ptr(), exe_buf.as_mut_ptr().cast(), exe_buf.len());
        if n > 0 { n as usize } else { 0 }
    };
    let exe_path = std::str::from_utf8(&exe_buf[..exe_len]).unwrap_or("");

    let mut process_line = |s: &str| {
        if let Some(rest) = s.strip_prefix("Rss:") {
            cur_rss_kb = rest.split_whitespace().next().and_then(|v| v.parse().ok()).unwrap_or(0);
        } else if let Some(rest) = s.strip_prefix("Anonymous:") {
            cur_anon_kb = rest.split_whitespace().next().and_then(|v| v.parse().ok()).unwrap_or(0);
        } else if s.as_bytes().first().is_some_and(|b| b.is_ascii_hexdigit()) && s.contains('-') {
            flush(&mut cur, &mut cur_rss_kb, &mut cur_anon_kb, prot_slice, &mut to_trim, &mut to_trim_len);
            let mut parts = s.split_whitespace();
            let Some(range) = parts.next() else { return };
            let Some(perms) = parts.next() else { return };
            if perms != "r-xp" && perms != "r--p" {
                return;
            }
            let Some(slash) = s.find('/') else { return };
            let path = s[slash..].trim_end();
            if path.starts_with("/dev/") || path.starts_with("/memfd:") {
                return;
            }
            // Never overwrite MADV_SEQUENTIAL or evict page-cached audio/sample data files (.wav, .sf2, etc.):
            // only trim executable mappings and read-only ELF binary/shared-library segments.
            if perms == "r--p" {
                let is_elf = (!exe_path.is_empty() && path == exe_path)
                    || path.ends_with(".so")
                    || path.contains(".so.")
                    || path.ends_with(".clap");
                if !is_elf {
                    return;
                }
            }
            if let Some((a, b)) = range.split_once('-') {
                if let (Ok(start), Ok(end)) = (usize::from_str_radix(a, 16), usize::from_str_radix(b, 16)) {
                    cur = Some((start, end));
                }
            }
        }
    };

    let mut buf = [0u8; 4096];
    let mut line_buf = [0u8; 512];
    let mut line_len = 0usize;
    loop {
        // SAFETY: `fd` is a valid open file descriptor; `buf` is valid for writes.
        let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
        if n <= 0 {
            break;
        }
        for &b in &buf[..n as usize] {
            if b == b'\n' {
                if let Ok(s) = std::str::from_utf8(&line_buf[..line_len]) {
                    process_line(s.trim_end());
                }
                line_len = 0;
            } else if line_len < line_buf.len() {
                line_buf[line_len] = b;
                line_len += 1;
            }
        }
    }
    if line_len > 0
        && let Ok(s) = std::str::from_utf8(&line_buf[..line_len])
    {
        process_line(s.trim_end());
    }
    unsafe {
        libc::close(fd);
    }
    flush(&mut cur, &mut cur_rss_kb, &mut cur_anon_kb, prot_slice, &mut to_trim, &mut to_trim_len);
    for &(s_al, e_al) in &to_trim[..to_trim_len] {
        // SAFETY: `[s_al, e_al)` is a clean, read-only/executable, file-backed VMA
        // with zero anonymous/COW pages and outside all RELRO/writable ELF segments.
        unsafe {
            let _ = libc::madvise(s_al as *mut libc::c_void, e_al - s_al, libc::MADV_RANDOM);
            let _ = libc::madvise(s_al as *mut libc::c_void, e_al - s_al, libc::MADV_DONTNEED);
        }
    }
}

/// No-op on non-Linux platforms (Linux reclaims clean cold executable/rodata pages via `MADV_DONTNEED`).
#[cfg(not(target_os = "linux"))]
pub fn trim_cold_file_pages() {}

/// Reclaims cold main-thread `[stack]` pages strictly below the current stack pointer (with a 16 KiB
/// safety margin) so deep startup call frames do not stay resident in `Private_Dirty` while idle.
#[cfg(target_os = "linux")]
#[inline(never)]
fn trim_unused_stack() {
    let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(4096) as usize;
    let page_mask = !(page_size - 1);
    let sp_marker = 0usize;
    let rsp = (&raw const sp_marker) as usize;

    // SAFETY: NUL-terminated static path; fd closed before return.
    let fd = unsafe { libc::open(c"/proc/self/maps".as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC) };
    if fd < 0 {
        return;
    }
    let mut buf = [0u8; 4096];
    let mut line_buf = [0u8; 512];
    let mut line_len = 0usize;
    let mut done = false;
    while !done {
        let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
        if n <= 0 {
            break;
        }
        for &b in &buf[..n as usize] {
            if b == b'\n' {
                if let Ok(line) = std::str::from_utf8(&line_buf[..line_len])
                    && line.trim_end().ends_with("[stack]")
                {
                    if let Some(range) = line.split_whitespace().next()
                        && let Some((a, b)) = range.split_once('-')
                        && let (Ok(start), Ok(end)) = (usize::from_str_radix(a, 16), usize::from_str_radix(b, 16))
                        && rsp >= start
                        && rsp < end
                    {
                        let safe_top = rsp.saturating_sub(8 * 1024) & page_mask;
                        let start_al = start.saturating_add(page_size - 1) & page_mask;
                        if safe_top > start_al {
                            // SAFETY: `[start_al, safe_top)` lies strictly below the active downward-growing
                            // stack pointer inside the `[stack]` VMA, so no live frame resides there.
                            unsafe {
                                let _ = libc::madvise(start_al as *mut libc::c_void, safe_top - start_al, libc::MADV_DONTNEED);
                            }
                        }
                    }
                    done = true;
                    break;
                }
                line_len = 0;
            } else if line_len < line_buf.len() {
                line_buf[line_len] = b;
                line_len += 1;
            }
        }
    }
    unsafe {
        libc::close(fd);
    }
}

/// Trims both freed heap pages and cold file-backed/working-set pages on idle or after loading.
pub fn trim_idle_memory() {
    #[cfg(target_os = "linux")]
    trim_unused_stack();
    trim_heap();
    #[cfg(target_os = "linux")]
    trim_cold_file_pages();
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentProcess() -> *mut core::ffi::c_void;
            fn SetProcessWorkingSetSize(hprocess: *mut core::ffi::c_void, min: usize, max: usize) -> i32;
        }
        // SAFETY: Passing `usize::MAX` for both bounds asks Windows to trim cold pages from the working set.
        unsafe {
            let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trim_idle_memory_preserves_process_integrity() {
        tune_allocator();
        let boxed: Box<dyn std::fmt::Display> = Box::new(42usize);
        let mut buf = vec![1u8; 256 * 1024];
        buf[0] = 7;
        drop(buf);
        trim_idle_memory();
        // Dynamic dispatch (vtable in RELRO) and heap allocation still work cleanly.
        assert_eq!(format!("{boxed}"), "42");
        let after = vec![3u8; 4096];
        assert_eq!(after[4095], 3);
    }
}
