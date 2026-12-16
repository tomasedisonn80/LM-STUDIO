// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The interface's settings: the store of its session (`os_session::settings_file`), one for the program, read through
//! these functions where no session is in reach (drawing, scaling, key names). The app gives its session this store
//! (`App::new`); each test thread has one of its own, in memory, so tests never read or write the user folder.

pub use os_session::settings_file::*;

#[cfg(not(any(test, feature = "test-util")))]
static STORE: std::sync::OnceLock<SettingsStore> = std::sync::OnceLock::new();

#[cfg(any(test, feature = "test-util"))]
thread_local! {
    static TEST: std::cell::RefCell<SettingsStore> = std::cell::RefCell::new(SettingsStore::memory());
}

/// The program's store: the user folder's, read at the first use.
pub fn store() -> SettingsStore {
    #[cfg(any(test, feature = "test-util"))]
    return TEST.with(|t| t.borrow().clone());
    #[cfg(not(any(test, feature = "test-util")))]
    STORE.get_or_init(SettingsStore::user).clone()
}

/// Borrows the active store without cloning its inner `Arc`, eliminating atomic refcount traffic on hot paint paths.
#[inline]
pub(crate) fn with_current_store<R>(f: impl FnOnce(&SettingsStore) -> R) -> R {
    #[cfg(any(test, feature = "test-util"))]
    return TEST.with(|t| f(&t.borrow()));
    #[cfg(not(any(test, feature = "test-util")))]
    f(STORE.get_or_init(SettingsStore::user))
}

/// Runs `f` with `st` bound as this thread's test settings store (used so parallel UI worker bands see the caller's test store).
#[cfg(any(test, feature = "test-util"))]
pub(crate) fn with_store<R>(st: SettingsStore, f: impl FnOnce() -> R) -> R {
    let prev = TEST.with(|t| std::mem::replace(&mut *t.borrow_mut(), st));
    struct Restore(Option<SettingsStore>);
    impl Drop for Restore {
        fn drop(&mut self) {
            if let Some(prev) = self.0.take() {
                TEST.with(|t| *t.borrow_mut() = prev);
            }
        }
    }
    let _g = Restore(Some(prev));
    f()
}

/// Runs `f` on the settings.
pub fn read<R>(f: impl FnOnce(&Store) -> R) -> R {
    store().read(f)
}

/// Sets `key` to `value` (one line) and keeps the file when that changed it.
pub fn write(key: &str, value: &str) {
    store().write(key, value);
}

/// Sets each key to its value, keeping the file once.
pub fn write_all(pairs: &[(String, String)]) {
    store().write_all(pairs);
}

/// `key`'s value as text, `None` when it is not set or empty.
pub fn get(key: &str) -> Option<String> {
    store().get(key)
}

/// A switch kept as `1` / `0` under `key`; `default` when it is not set or is something else.
pub fn flag(key: &str, default: bool) -> bool {
    #[derive(Default)]
    struct FlagCache {
        stamp: (usize, u64),
        entries: Vec<(String, bool, bool)>,
    }
    thread_local! {
        static CACHE: std::cell::RefCell<FlagCache> = std::cell::RefCell::new(FlagCache::default());
    }
    with_current_store(|st| {
        let stamp = st.cache_stamp();
        CACHE.with(|cell| {
            let mut c = cell.borrow_mut();
            if c.stamp != stamp {
                c.stamp = stamp;
                c.entries.clear();
            }
            if let Some(&(_, _, v)) = c.entries.iter().find(|(k, d, _)| *d == default && k == key) {
                return v;
            }
            let v = st.flag(key, default);
            if c.entries.len() < 64 {
                c.entries.push((key.to_owned(), default, v));
            }
            v
        })
    })
}

/// Keeps switch `key` as `1` / `0`.
pub fn set_flag(key: &str, on: bool) {
    store().set_flag(key, on);
}
