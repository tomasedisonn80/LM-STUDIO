// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Cross-platform read-only file memory mapping for zero-copy, zero-dirty-RAM audio sample and SoundFont access.

use std::fs::File;
use std::io;
use std::ptr::NonNull;

/// A read-only memory mapping of a file's contents.
///
/// Pages are demand-paged from the OS page cache with zero `Private_Dirty` RAM overhead.
/// On Unix, cold ranges can be released back to the OS via [`advise_dontneed_range`] without unmapping.
pub struct ReadOnlyMap {
    ptr: NonNull<u8>,
    len: usize,
    #[cfg(windows)]
    mapping: windows_sys::Win32::Foundation::HANDLE,
    // Keep the file descriptor open on Unix so unlinking the path does not invalidate pages.
    #[cfg(unix)]
    _file: File,
}

// SAFETY: The mapping is strictly read-only (`PROT_READ` / `FILE_MAP_READ`) and immutable for its lifetime.
unsafe impl Send for ReadOnlyMap {}
unsafe impl Sync for ReadOnlyMap {}

impl std::fmt::Debug for ReadOnlyMap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReadOnlyMap").field("len", &self.len).finish()
    }
}

impl ReadOnlyMap {
    /// Maps the entire readable length of `file` read-only. Returns an error if the file is empty or cannot be mapped.
    pub fn open(file: File) -> io::Result<Self> {
        let len_u64 = file.metadata()?.len();
        let len = usize::try_from(len_u64).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "file too large to map"))?;
        if len == 0 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "cannot map empty file"));
        }
        Self::open_unix_or_windows(file, len)
    }

    #[cfg(unix)]
    fn open_unix_or_windows(file: File, len: usize) -> io::Result<Self> {
        use std::os::fd::AsRawFd;
        // SAFETY: Valid open file descriptor, `len > 0`, read-only private mapping.
        let raw = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                len,
                libc::PROT_READ,
                libc::MAP_PRIVATE,
                file.as_raw_fd(),
                0,
            )
        };
        if raw == libc::MAP_FAILED || raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        // Suppress kernel speculative read-ahead until a reader explicitly asks for sequential access.
        unsafe {
            let _ = libc::madvise(raw, len, libc::MADV_RANDOM);
        }
        Ok(Self {
            ptr: NonNull::new(raw.cast::<u8>()).expect("non-null mmap"),
            len,
            _file: file,
        })
    }

    #[cfg(windows)]
    fn open_unix_or_windows(file: File, len: usize) -> io::Result<Self> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Memory::{CreateFileMappingW, MapViewOfFile, FILE_MAP_READ, PAGE_READONLY};
        // SAFETY: Valid open file handle; `CreateFileMappingW` duplicates its own reference to the file.
        let mapping = unsafe { CreateFileMappingW(file.as_raw_handle() as _, std::ptr::null(), PAGE_READONLY, 0, 0, std::ptr::null()) };
        if mapping.is_null() {
            return Err(io::Error::last_os_error());
        }
        let view = unsafe { MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, len) };
        if view.Value.is_null() {
            let err = io::Error::last_os_error();
            unsafe { CloseHandle(mapping) };
            return Err(err);
        }
        Ok(Self {
            ptr: NonNull::new(view.Value.cast::<u8>()).expect("non-null view"),
            len,
            mapping,
        })
    }

    #[cfg(not(any(unix, windows)))]
    fn open_unix_or_windows(_file: File, _len: usize) -> io::Result<Self> {
        Err(io::Error::new(io::ErrorKind::Unsupported, "mmap unsupported on this platform"))
    }

    #[inline]
    pub fn as_bytes(&self) -> &[u8] {
        // SAFETY: `self.ptr` points to a valid read-only mapping of `self.len` bytes for the lifetime of `&self`.
        unsafe { std::slice::from_raw_parts(self.ptr.as_ptr(), self.len) }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Advises the OS that pages in `[offset .. offset + len)` are no longer hot and can be dropped from RSS.
    ///
    /// Safe for read-only file-backed mappings even under concurrent reads: any subsequent read simply faults the
    /// clean page back in from the OS page cache / disk.
    pub fn advise_dontneed_range(&self, offset: usize, len: usize) {
        #[cfg(unix)]
        {
            let page = page_size();
            let end = offset.saturating_add(len).min(self.len);
            // Only discard whole pages strictly within the requested range so adjacent hot data stays resident.
            let aligned_start = (offset + page - 1) & !(page - 1);
            let aligned_end = if end == self.len { end } else { end & !(page - 1) };
            if aligned_end > aligned_start {
                unsafe {
                    let _ = libc::madvise(
                        self.ptr.as_ptr().add(aligned_start).cast(),
                        aligned_end - aligned_start,
                        libc::MADV_DONTNEED,
                    );
                }
            }
        }
        #[cfg(not(unix))]
        {
            let _ = (offset, len);
        }
    }

    /// Releases all clean resident pages of this mapping back to the OS.
    pub fn advise_dontneed_all(&self) {
        self.advise_dontneed_range(0, self.len);
    }
}

#[cfg(unix)]
#[inline]
fn page_size() -> usize {
    static PAGE: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *PAGE.get_or_init(|| {
        let p = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        if p > 0 { p as usize } else { 4096 }
    })
}

impl Drop for ReadOnlyMap {
    fn drop(&mut self) {
        #[cfg(unix)]
        unsafe {
            let _ = libc::munmap(self.ptr.as_ptr().cast(), self.len);
        }
        #[cfg(windows)]
        unsafe {
            use windows_sys::Win32::Foundation::CloseHandle;
            use windows_sys::Win32::System::Memory::{UnmapViewOfFile, MEMORY_MAPPED_VIEW_ADDRESS};
            let _ = UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: self.ptr.as_ptr().cast() });
            let _ = CloseHandle(self.mapping);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_and_reads_file_bytes() {
        let path = std::env::temp_dir().join(format!("os_engine_mmap_{}.bin", std::process::id()));
        let payload: Vec<u8> = (0..16384u32).map(|i| (i.wrapping_mul(31) & 0xFF) as u8).collect();
        std::fs::write(&path, &payload).unwrap();
        let map = ReadOnlyMap::open(File::open(&path).unwrap()).unwrap();
        assert_eq!(map.as_bytes(), &payload[..]);
        map.advise_dontneed_all();
        assert_eq!(map.as_bytes(), &payload[..]);
        drop(map);
        let _ = std::fs::remove_file(&path);
    }
}
