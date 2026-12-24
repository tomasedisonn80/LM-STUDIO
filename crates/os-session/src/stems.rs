// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Putting the parts of an audio clip's sample (its stems) into the arrangement.

#![allow(deprecated)] // model changes are the app's single project history edit

use os_model::ClipSource;

use crate::edit::{mixer, playlist as pl};
use crate::session::Session;

/// Puts `stems` (name and file, each as long as the sample) on new tracks right below clip `i`, which plays channel
/// `ch`: each a copy of the clip on a copy of its channel. `group`: the new tracks are grouped with the clip's;
/// `mixers`: each stem gets a new mixer track. The caller makes sure that there are tracks enough.
pub fn place(s: &mut Session, i: usize, ch: u16, stems: &[(&str, String)], group: bool, mixers: bool) {
    let clip = pl::clips(s)[i];
    let Some(original) = s.project.channel(ch).cloned() else { return };
    for (k, (stem, file)) in stems.iter().enumerate() {
        let name = pl::unique_channel_name(s, &format!("{} - {stem}", original.name.as_deref().unwrap_or("Sample")));
        let mixer = mixers.then(|| {
            let n = mixer::add_track_in(s, None);
            if let Some(m) = mixer::track_mut(s, n) {
                m.name = Some(name.clone());
            }
            n
        });
        let p = s.project.get_mut();
        let index = p.channels.iter().map(|c| c.index + 1).max().unwrap_or(0);
        let mut channel = original.clone();
        channel.id = os_model::Id::NONE;
        channel.index = index;
        channel.name = Some(name);
        channel.sample_path = Some(file.clone());
        if let Some(n) = mixer {
            channel.mixer_track = n;
        }
        p.channels.push(channel);
        let lane = clip.track + 1 + k as u16;
        pl::insert_track(s, lane);
        let arr = pl::arr_mut(s);
        let color = arr.tracks[usize::from(clip.track)].color;
        let row = &mut arr.tracks[usize::from(lane)];
        row.name = Some((*stem).into());
        row.color = color;
        row.grouped = group;
        let mut copy = clip;
        copy.id = os_model::Id::NONE;
        copy.track = lane;
        copy.source = ClipSource::Channel(index);
        copy.recording = None;
        copy.muted = false;
        arr.clips.push(copy);
    }
    s.touched.clips = true;
    s.dirty = true;
}
