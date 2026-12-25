// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The audio clip menu's work on the clip's sample: Pitch correct, Time warp, Remove reverb and Remove noise (Tesla opens with the tool), its
//! tempo, and which sample the clip plays.

use os_model::ClipSource;

use crate::app::{App, State};
use crate::control::command::Region;
use crate::edit::playlist as pl;
use crate::playlist::{Cmd, Mark, PItem, PickKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Do {
    PitchCorrect,
    TimeWarp,
    /// Takes the room out of the sample.
    Deverb,
    /// Keeps the voice, or the rest.
    Denoise,
    /// Tells the sample's tempo.
    DetectTempo,
    /// The song takes the sample's tempo.
    TempoToSong,
    /// The sample is stretched to the song's tempo.
    FitToTempo,
    /// The clip plays this channel's sample from now on.
    Source(u16),
}

/// More would not fit a menu.
const MOST_SOURCES: usize = 40;

fn channel_of(s: &State, i: usize) -> Option<(usize, u16)> {
    let ClipSource::Channel(ch) = pl::clips(&s.session).get(i)?.source else { return None };
    let row = s.session.project.channels.iter().position(|c| c.index == ch)?;
    s.session.project.channels[row].sample_path.as_ref().filter(|p| !p.is_empty())?;
    Some((row, ch))
}

/// The entries for clip `i`; none while its channel has no sample.
pub fn menu_items(s: &State, i: usize) -> Vec<PItem> {
    let Some((_, ch)) = channel_of(s, i) else { return Vec::new() };
    let item = |label: &'static str, what| PItem::new(label, Cmd::ClipAudio(i, what));
    let sources: Vec<PItem> = s.session.project.channels.iter()
        .filter(|c| pl::source_kind(&s.session, ClipSource::Channel(c.index)) == PickKind::Audio)
        .take(MOST_SOURCES)
        .map(|c| {
            let name = c.name.clone().unwrap_or_else(|| "Audio clip".into());
            PItem::new(name, Cmd::ClipAudio(i, Do::Source(c.index))).mark(Mark::Radio(c.index == ch))
        })
        .collect();
    vec![
        item("Pitch correct sample...", Do::PitchCorrect),
        item("Time warp sample...", Do::TimeWarp),
        item("Remove reverb from sample...", Do::Deverb),
        item("Remove noise from sample...", Do::Denoise),
        PItem::sub("Tempo", vec![
            item("Detect tempo", Do::DetectTempo),
            item("Fit to song tempo", Do::FitToTempo),
            item("Set song tempo to the sample's", Do::TempoToSong),
        ]),
        PItem::sub("Change source", sources),
    ]
}

/// The clip's sample decoded: both sides and the rate.
pub(crate) fn audio(s: &os_session::session::Session, ch: u16) -> Result<(Vec<f32>, Vec<f32>, u32), String> {
    let path = pl::channel_of(s, ch).and_then(|c| c.sample_path.as_deref()).filter(|p| !p.is_empty()).ok_or("The clip has no sample")?;
    let file = std::path::PathBuf::from(crate::plugins::resolve_sample(&s.settings, path));
    let sample = os_engine::sample::load(&file)
        .map_err(|e| format!("{} could not be read: {e}", file.file_name().unwrap_or_default().to_string_lossy()))?;
    let (l, r) = sample.to_stereo_f32();
    Ok((l, r, sample.rate))
}

/// Runs an entry on clip `i`; the message to show.
pub fn run(app: &mut App, i: usize, what: Do) -> Option<String> {
    let (row, ch) = channel_of(&app.state, i)?;
    let tool = match what {
        Do::PitchCorrect => Some(tesla::editor::OpenWith::Tune),
        Do::TimeWarp => Some(tesla::editor::OpenWith::Warp),
        Do::Deverb => Some(tesla::editor::OpenWith::Deverb),
        Do::Denoise => Some(tesla::editor::OpenWith::Denoise),
        _ => None,
    };
    if let Some(tool) = tool {
        let path = app.state.session.project.channels[row].sample_path.as_deref().unwrap_or_default();
        tesla::editor::open_next_with(crate::plugins::resolve_sample(&app.state.session.settings, path), tool);
        return crate::playlist::edit_sample(app, row);
    }
    if let Do::Source(to) = what {
        if to != ch {
            crate::playlist::arr_edit(&mut app.state, "Change clip source", |s| {
                let arr = crate::playlist::arr_mut(&mut s.session);
                arr.clips[i].source = ClipSource::Channel(to);
                // A trim or take belongs to the sample that was there.
                (arr.clips[i].window, arr.clips[i].timeline_length, arr.clips[i].recording) = (None, None, None);
            });
            app.invalidate();
        }
        return None;
    }
    let (l, r, rate) = match audio(&app.state.session, ch) {
        Ok(a) => a,
        Err(e) => return Some(e),
    };
    let Some(beats) = os_dsp::transients::find_beats(&l, &r, rate) else {
        return Some("No steady beat found in this sample".into());
    };
    let bpm = (beats.bpm * 100.0).round() / 100.0;
    match what {
        Do::TempoToSong => {
            crate::typein_ui::set_tempo(&mut app.state, bpm);
            app.invalidate();
            Some(format!("Song tempo: {bpm} BPM, from the sample"))
        }
        Do::FitToTempo => {
            let (song, secs) = (app.state.tempo(), l.len() as f64 / f64::from(rate));
            crate::control_ui::edit_app(app, "Fit to song tempo", Region::Project, |app| {
                os_session::clip_audio::fit_to_tempo(&mut app.state.session, ch, secs, beats.bpm, song);
            });
            app.invalidate();
            Some(format!("Stretched from {bpm} BPM to the song's {song} BPM"))
        }
        _ => Some(format!("The sample's tempo is {bpm} BPM")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two bars of clicks at 100 BPM.
    fn app_with_loop(name: &str) -> (App, std::path::PathBuf, usize) {
        let path = std::env::temp_dir().join(format!("lemon-clip-audio-{name}-{}.wav", std::process::id()));
        let beat = 44_100 * 60 / 100;
        let audio: Vec<f32> = (0..8 * beat).flat_map(|i| {
            let t = (i % beat) as f32;
            [(t * 0.3).sin() * (-t / 900.0).exp() * 0.9; 2]
        }).collect();
        os_engine::wav::write_f32_stereo(&mut std::fs::File::create(&path).unwrap(), 44_100, &audio).unwrap();
        let mut app = App::new(None);
        app.state.set_tempo(125.0);
        crate::playlist::add_audio_clip(&mut app.state, path.to_str().unwrap(), 2, 0).unwrap();
        crate::playlist::clip_ids(&mut app.state);
        let i = pl::clips(&app.state.session).len() - 1;
        (app, path, i)
    }

    #[test]
    fn the_tempo_is_detected_fitted_and_given_to_the_song() {
        let (mut app, path, i) = app_with_loop("tempo");
        assert_eq!(run(&mut app, i, Do::DetectTempo).unwrap(), "The sample's tempo is 100 BPM");
        let ppq = u32::from(app.state.session.project.ppq);
        let length = |app: &App| pl::clips(&app.state.session)[i].length;
        let was = length(&app);
        assert!(was.abs_diff(10 * ppq) <= 1, "4.8 s are ten beats at 125 BPM: {was}");
        run(&mut app, i, Do::FitToTempo).unwrap();
        assert!(length(&app).abs_diff(8 * ppq) <= 1, "eight beats fitted: {}", length(&app));
        let ClipSource::Channel(ch) = pl::clips(&app.state.session)[i].source else { panic!() };
        let sound = app.state.session.project.channel(ch).unwrap().sound.clone();
        assert!((sound.stretch_time().unwrap() - 8.0).abs() < 0.01);
        assert_eq!(sound.stretch_mode(), os_model::stretch_mode::AUTO);
        crate::history_ui::undo(&mut app.state);
        assert_eq!(length(&app), was);
        assert_eq!(app.state.session.project.channel(ch).unwrap().sound.stretch_time(), None);
        run(&mut app, i, Do::TempoToSong).unwrap();
        assert!((app.state.tempo() - 100.0).abs() < 0.01);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_clip_is_cut_at_its_hits_and_takes_another_source() {
        let (mut app, path, i) = app_with_loop("cuts");
        let n = crate::clip_chop::chop(&mut app.state, &[i], crate::clip_chop::Unit::Transients(1), 1);
        assert_eq!(n, 7, "eight hits, the first at the start");
        crate::history_ui::undo(&mut app.state);
        let other = path.with_extension("b.wav");
        std::fs::copy(&path, &other).unwrap();
        crate::playlist::add_audio_clip(&mut app.state, other.to_str().unwrap(), 3, 0).unwrap();
        let ClipSource::Channel(b) = pl::clips(&app.state.session).last().unwrap().source else { panic!() };
        run(&mut app, i, Do::Source(b));
        assert_eq!(pl::clips(&app.state.session)[i].source, ClipSource::Channel(b));
        crate::history_ui::undo(&mut app.state);
        assert_ne!(pl::clips(&app.state.session)[i].source, ClipSource::Channel(b));
        let labels: Vec<_> = menu_items(&app.state, i).iter().map(|m| m.label.to_string()).collect();
        assert_eq!(labels, ["Pitch correct sample...", "Time warp sample...", "Remove reverb from sample...", "Remove noise from sample...", "Tempo", "Change source"]);
        for p in [path, other] {
            std::fs::remove_file(p).unwrap();
        }
    }
}
