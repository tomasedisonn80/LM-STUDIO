// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The manual's lists of plugin controls, `docs/manual/controls.txt`: written from the built-in plugins themselves, and
//! compared with them by a test. After changing a plugin's controls run
//! `OS_UPDATE_MANUAL=1 cargo test -p os-app manual_controls`.
//!
//! A line `# Name` starts a plugin; each line under it is a control: group, name, what it goes from, to, and starts at,
//! with tabs between.

pub const FILE: &str = include_str!("../../../docs/manual/controls.txt");

/// One control of a plugin, as the file has it.
pub struct Control<'a> {
    pub group: &'a str,
    pub name: &'a str,
    pub from: &'a str,
    pub to: &'a str,
    pub start: &'a str,
}

/// The names of the plugins listed, in order.
pub fn plugins() -> impl Iterator<Item = &'static str> {
    FILE.lines().filter_map(|l| l.strip_prefix("# "))
}

/// The controls of `plugin`.
pub fn of(plugin: &str) -> Vec<Control<'static>> {
    let lines = FILE.lines().skip_while(|l| l.strip_prefix("# ") != Some(plugin)).skip(1).take_while(|l| !l.starts_with("# "));
    lines
        .filter_map(|l| {
            let mut f = l.split('\t');
            Some(Control { group: f.next()?, name: f.next()?, from: f.next()?, to: f.next()?, start: f.next()? })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use crate::plugins::Plugins;

    /// Alike controls in a row (steps, bands, drawn points) past this many are counted instead of listed.
    const ALIKE: usize = 3;

    /// `name` with its numbers taken out: "Step 12 gate" and "Step 13 gate" are alike.
    fn pattern(name: &str) -> String {
        let mut out = String::new();
        for c in name.chars() {
            match c.is_ascii_digit() {
                true if out.ends_with('#') => {}
                true => out.push('#'),
                false => out.push(c),
            }
        }
        out
    }

    /// Lemon Drum Synth's drums all have the controls of its first one, named after the drum: they are listed once.
    fn once_per_drum(infos: &mut Vec<os_host::ParamInfo>) {
        let first: Vec<String> = infos.iter().filter_map(|p| p.name.strip_prefix("Kick").filter(|n| n.starts_with(' ')).map(str::to_string)).collect();
        infos.retain(|p| p.name.starts_with("Kick ") || !first.iter().any(|n| p.name.ends_with(n)));
        for p in infos {
            if let Some(n) = p.name.strip_prefix("Kick ") {
                p.name = format!("{}{}", n[..1].to_uppercase(), &n[1..]);
                p.group = "Each drum".into();
            }
        }
    }

    fn list(plugin: &dyn os_host::Plugin, name: &str) -> String {
        use std::collections::HashMap;
        let clean = |t: &str| t.replace(['\t', '\n'], " ").trim().to_string();
        let mut infos: Vec<_> = (0..plugin.param_count()).filter_map(|i| plugin.param_info(i)).filter(|p| !p.hidden && !p.read_only && !p.name.trim().is_empty() && !p.name.starts_with("Unused")).collect();
        if name == "Lemon Drum Synth" {
            once_per_drum(&mut infos);
        }
        let mut alike: HashMap<(String, String), usize> = HashMap::new();
        let key = |p: &os_host::ParamInfo| (pattern(&p.group), pattern(&p.name));
        for p in &infos {
            *alike.entry(key(p)).or_default() += 1;
        }
        let mut told = std::collections::HashSet::new();
        let mut out = String::new();
        for p in &infos {
            let k = key(p);
            let n = alike[&k];
            if n > ALIKE && !told.insert(k) {
                continue;
            }
            let text = |v: f64| clean(&plugin.param_text(p.id, v).unwrap_or_default());
            let name = if n > ALIKE { format!("{} (and {} more like it)", clean(&p.name), n - 1) } else { clean(&p.name) };
            out += &format!("{}\t{name}\t{}\t{}\t{}\n", clean(&p.group), text(0.0), text(1.0), text(p.default));
        }
        out
    }

    fn all() -> String {
        let mut out = String::new();
        let mut plugins = Plugins::builtins();
        let (n, m) = (plugins.available.len(), plugins.effects.len());
        for i in 0..n + m {
            let (plugin, name) = if i < n { plugins.instantiate(i, None) } else { plugins.instantiate_effect(i - n, None) }.unwrap();
            out += &format!("# {name}\n{}", list(&*plugin.lock().unwrap(), &name));
        }
        out
    }

    /// The manual lists the controls the plugins have.
    #[test]
    fn manual_controls_are_the_plugins() {
        let now = all();
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/manual/controls.txt");
        if std::env::var_os("OS_UPDATE_MANUAL").is_some() {
            std::fs::write(path, now).unwrap();
            return;
        }
        let kept = super::FILE.replace("\r\n", "\n");
        if let Some((a, b)) = kept.lines().zip(now.lines()).find(|(a, b)| a != b) {
            panic!("the manual has {a:?}, the plugin {b:?}: run OS_UPDATE_MANUAL=1 cargo test -p os-app manual_controls");
        }
        assert_eq!(kept.lines().count(), now.lines().count(), "run OS_UPDATE_MANUAL=1 cargo test -p os-app manual_controls");
    }
}
