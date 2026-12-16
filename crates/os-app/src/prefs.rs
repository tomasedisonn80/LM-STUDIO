// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The declared settings (`os_session::prefs`), read and kept in the interface's store (`crate::settings_file::store`).

use std::cell::RefCell;

pub use os_session::prefs::*;

use crate::settings_file::store;

#[derive(Default)]
struct PrefCache {
    stamp: (usize, u64),
    checks: Vec<(&'static str, bool)>,
    combos: Vec<(&'static str, usize)>,
    sliders: Vec<(&'static str, u16)>,
}

thread_local! {
    static CACHE: RefCell<PrefCache> = RefCell::new(PrefCache::default());
}

#[inline]
fn with_cache<R>(f: impl FnOnce(&mut PrefCache, &os_session::settings_file::SettingsStore) -> R) -> R {
    crate::settings_file::with_current_store(|st| {
        let stamp = st.cache_stamp();
        CACHE.with(|cell| {
            let mut c = cell.borrow_mut();
            if c.stamp != stamp {
                c.stamp = stamp;
                c.checks.clear();
                c.combos.clear();
                c.sliders.clear();
            }
            f(&mut c, st)
        })
    })
}

pub fn slider(s: &Slider) -> u16 {
    with_cache(|cache, st| {
        if let Some(&(_, v)) = cache.sliders.iter().find(|&&(k, _)| k == s.key) {
            return v;
        }
        let v = st.slider(s);
        cache.sliders.push((s.key, v));
        v
    })
}

pub fn set_slider(s: &Slider, v: u16) {
    store().set_slider(s, v)
}

pub fn number_text(n: &Number) -> String {
    store().number_text(n)
}

pub fn number(n: &Number) -> u16 {
    store().number(n)
}

pub fn set_number(n: &Number, v: u16) {
    store().set_number(n, v)
}

pub fn check(c: &Check) -> bool {
    with_cache(|cache, st| {
        if let Some(&(_, v)) = cache.checks.iter().find(|&&(k, _)| k == c.key) {
            return v;
        }
        let v = st.check(c);
        cache.checks.push((c.key, v));
        v
    })
}

pub fn set_check(c: &Check, on: bool) {
    store().set_check(c, on)
}

pub fn toggle(c: &Check) -> bool {
    store().toggle(c)
}

pub fn index(c: &Combo) -> usize {
    with_cache(|cache, st| {
        if let Some(&(_, v)) = cache.combos.iter().find(|&&(k, _)| k == c.key) {
            return v;
        }
        let v = st.index(c);
        cache.combos.push((c.key, v));
        v
    })
}

pub fn choice(c: &Combo) -> &'static str {
    let i = index(c);
    c.choices[i.min(c.choices.len() - 1)]
}

pub fn set_choice(c: &Combo, i: usize) {
    store().set_choice(c, i)
}

pub fn text(key: &str) -> Option<String> {
    store().text(key)
}

pub fn set_text(key: &str, value: &str) {
    store().set_text(key, value)
}
