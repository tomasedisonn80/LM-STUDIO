// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! What holds for every instrument, and the public facts the file formats' readers agree on.

use super::*;
use lemon_small_fx::Control;
use voices::Voices;

const RATE: f32 = 48000.0;

fn starts<I: Instrument>() -> Vec<i32> {
    I::defs().iter().map(|d| d.start).collect()
}

/// `held` seconds of a note and `after` seconds past its end; how many frames, and whether the voice ended.
fn play<I: Instrument>(v: &[i32], key: u8, held: f32, after: f32) -> (Vec<f32>, Vec<f32>, bool) {
    let mut voices = Voices::<I>::new(RATE);
    // As the plugin starts.
    let bank = I::Sound::load("").map(Arc::new);
    voices.sound.take(bank);
    let (a, b) = ((held * RATE) as usize, (after * RATE) as usize);
    let (mut l, mut r) = (vec![0.0; a + b], vec![0.0; a + b]);
    voices.note_on(key, 0.78, Some(5), v);
    voices.render(&mut l[..a], &mut r[..a], v);
    voices.note_off(key, Some(5), v);
    voices.render(&mut l[a..], &mut r[a..], v);
    let ended: Vec<_> = voices.take_ended().collect();
    assert!(ended.len() <= 1 && ended.iter().all(|e| *e == (key, Some(5))), "{ended:?}");
    (l, r, !ended.is_empty() && !voices.has_voices())
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0, |m, v| if v.is_finite() { m.max(v.abs()) } else { f32::INFINITY })
}

/// How strong `hz` is in `x`.
fn tone(x: &[f32], hz: f32) -> f32 {
    let w = std::f64::consts::TAU * f64::from(hz) / f64::from(RATE);
    let (c, s) = x.iter().enumerate().fold((0.0, 0.0), |(c, s), (i, v)| {
        let a = w * i as f64;
        (c + f64::from(*v) * a.cos(), s + f64::from(*v) * a.sin())
    });
    (2.0 * c.hypot(s) / x.len() as f64) as f32
}

/// The description is whole, a note sounds at a sensible level and ends, and a file's state comes back.
fn holds<I: Instrument>() {
    let spec = I::spec();
    assert!(I::defs().len() <= lemon_small_fx::MAX, "{}", I::NAME);
    for (k, d) in I::defs().iter().enumerate() {
        assert_eq!(spec.index(d.id), Some(k), "{} {}", I::NAME, d.id);
        assert_eq!(spec.controls.iter().filter(|c| c.id() == d.id).count(), 1, "{} {}", I::NAME, d.id);
        assert!((d.range.0..=d.range.1).contains(&d.start), "{} {}", I::NAME, d.id);
        let every = ((d.range.1 - d.range.0) / 5000).max(1) as usize;
        for v in (d.range.0..=d.range.1).step_by(every) {
            let t = def::text(d, v);
            let back = def::parse(d, &t).unwrap_or_else(|| panic!("{} {} {v}: {t}", I::NAME, d.id));
            assert_eq!(def::text(d, back), t, "{} {} {v}", I::NAME, d.id);
        }
    }
    // Controls stay inside the editor.
    let (w, h) = (spec.size.0 as f32, spec.size.1 as f32);
    for c in spec.controls {
        if let Control::Knob { id, cx, cy, r, .. } = *c {
            assert!(cx - r > 8.0 && cx + r < w - 8.0 && cy + r + 16.0 < h - 40.0, "{} {id}", I::NAME);
        }
    }
    if !I::CONTROLS.is_empty() {
        assert_eq!(voices::Voices::<I>::new(RATE).sound.controls().len(), I::CONTROLS.len(), "{}", I::NAME);
        comes_back::<I>(&starts::<I>());
        return;
    }
    // Kept for all the notes below: samples are made once.
    let _bank = I::Sound::load("");
    let v = starts::<I>();
    // A drum synth's pads are 16 keys, 44 settings each.
    let drums = I::NAME == deep::drumhead::Drumhead::NAME;
    // Slices start at a key of their own.
    let is_chop = I::NAME == chop::Chop::NAME;
    let cutter = I::NAME == more::cutter::LoopCutter::NAME;
    for key in if drums {
        [36, 38, 50]
    } else if is_chop {
        [60, 64, 70]
    } else if cutter {
        [60, 70, 75]
    } else {
        [36, 60, 84]
    } {
        let (l, r, ended) = play::<I>(&v, key, 0.5, 12.0);
        let p = peak(&l).max(peak(&r));
        println!("{} key {key}: peak {p:.3}", I::NAME);
        assert!((0.03..1.3).contains(&p), "{} key {key}: peak {p}", I::NAME);
        assert!(ended, "{} key {key} goes on", I::NAME);
    }
    // Every setting at either end keeps the sound finite.
    for k in 0..v.len() {
        for x in [I::defs()[k].range.0, I::defs()[k].range.1] {
            let mut v = v.clone();
            v[k] = x;
            let (l, r, _) = play::<I>(&v, if drums { 36 + (k / 44).min(15) as u8 } else if I::NAME == drums::Drums::NAME { 36 + (k / 28) as u8 % 84 } else { 48 }, 0.1, 0.1);
            let p = peak(&l).max(peak(&r));
            assert!(p < 8.0, "{} {} {x}: {p}", I::NAME, I::defs()[k].id);
        }
    }
    comes_back::<I>(&v);
}

/// A file's state comes back, whatever is changed.
fn comes_back<I: Instrument>(v: &[i32]) {
    if I::LAYOUT_KNOWN {
        let new = state::to_fl::<I>(&state::blank::<I>()).unwrap();
        let raw = state::from_fl::<I>(&new);
        assert_eq!(state::Block::read(&raw, v.len()).unwrap().values, v, "{}", I::NAME);
        assert_eq!(state::to_fl::<I>(&raw), Some(new.clone()), "{}", I::NAME);
        // Every setting is written where it is read.
        for (k, d) in I::defs().iter().enumerate() {
            let mut block = state::Block::read(&raw, v.len()).unwrap();
            block.values[k] = if d.start == d.range.1 { d.range.0 } else { d.range.1 };
            let fl = state::to_fl::<I>(&block.to_bytes()).unwrap();
            let again = state::Block::read(&state::from_fl::<I>(&fl), v.len()).unwrap();
            assert_eq!(again.values, block.values, "{} {}", I::NAME, d.id);
        }
    } else {
        assert_eq!(state::to_fl::<I>(&state::blank::<I>()), None);
        let file = b"\x07\x00\x01something the file holds\x00\xff".to_vec();
        let raw = state::from_fl::<I>(&file);
        assert_eq!(state::to_fl::<I>(&raw), Some(file.clone()), "{}", I::NAME);
        let mut block = state::Block::read(&raw, v.len()).unwrap();
        block.values[0] = if v[0] == I::defs()[0].range.1 { I::defs()[0].range.0 } else { I::defs()[0].range.1 };
        block.text = "kept".into();
        let fl = state::to_fl::<I>(&block.to_bytes()).unwrap();
        assert!(fl.starts_with(&file) && fl.len() > file.len());
        assert_eq!(state::from_fl::<I>(&fl), block.to_bytes(), "{}", I::NAME);
    }
}

macro_rules! every {
    ($($name:ident: $kind:ty),* $(,)?) => {
        $(#[test] fn $name() { holds::<$kind>(); })*
        /// Each has names, ids and an entry of its own.
        #[test]
        fn all_are_listed_once() {
            let names = [$(<$kind as Instrument>::NAME),*];
            assert_eq!(ALL.iter().map(|e| e.name).collect::<Vec<_>>(), names);
            let ids: std::collections::BTreeSet<_> = [$(<$kind as Instrument>::CLASS_ID),*].into();
            assert_eq!(ids.len(), ALL.len());
            let files: Vec<_> = ALL.iter().flat_map(|e| e.file_names).collect();
            assert_eq!(files.iter().collect::<std::collections::BTreeSet<_>>().len(), files.len());
        }
    };
}

every! {
    kick_holds: kick::Kick,
    bass_holds: bass::Bass,
    keys_holds: keys::Keys,
    analog_holds: analog::Analog,
    mini_holds: mini::Mini,
    groove_holds: groove::Groove,
    harmonics_holds: harmonics::Harmonics,
    drums_holds: drums::Drums,
    zones_holds: zones::Zones,
    flow_holds: flow::Flow,
    chop_holds: chop::Chop,
    prism_holds: deep::prism::Prism,
    strings_holds: deep::strings::Strings,
    saw_holds: deep::saw::Saw,
    matrix_holds: deep::matrix::Matrix,
    morph_holds: deep::morph::Morph,
    duo_holds: deep::duo::Duo,
    drumhead_holds: deep::drumhead::Drumhead,
    acid_holds: deep::acid::Acid,
    six_holds: deep::six::Six,
    fm_holds: more::fm::Fm10,
    pluck_holds: more::pluck::Pluck,
    bassdrum_holds: more::bassdrum::BassDrum,
    drumpad_holds: more::drumpad::Drumpad,
    grains_holds: more::grains::Grains,
    cutter_holds: more::cutter::LoopCutter,
    traveler_holds: more::traveler::Traveler,
    image_holds: more::image::ImageSynth,
    speech_holds: more::speech::Speaker,
    roulette_holds: more::roulette::Roulette,
    twelve_holds: more::twelve::Twelve,
    key_envelopes_hold: control::envelopes::Envelopes,
    key_values_hold: control::keyboard::Keyboard,
}

/// PyFLP's sample kick reads as PyFLP says.
#[test]
fn a_public_kick_state_reads() {
    let mut fl = vec![0u8; 4];
    for v in [-876i32, 75, 163, 208, 39, 62, 1] {
        fl.extend(v.to_le_bytes());
    }
    let raw = state::from_fl::<kick::Kick>(&fl);
    assert_eq!(state::Block::read(&raw, 6).unwrap().values, [-876, 75, 163, 208, 39, 62]);
    assert_eq!(state::to_fl::<kick::Kick>(&raw), Some(fl));
}

/// States saved before an instrument gained settings keep their settings, text and file bytes.
#[test]
fn a_block_from_before_reads() {
    fn check<I: Instrument>() {
        for &was in I::WAS {
            from::<I>(was);
        }
    }
    fn from<I: Instrument>(was: usize) {
        let now = starts::<I>();
        assert!(was < now.len(), "{}", I::NAME);
        for text in ["", "C3 C3!", "/a/long enough/path of a sound file that goes on and on.wav"] {
            for original in
                [Vec::new(), b"\x07\0\0\0 what a file held, longer than the new settings \xff\xff".repeat(4)]
            {
                let mut old = state::Block { values: now[..was].to_vec(), text: text.into(), original };
                old.values[0] = I::defs()[0].range.1;
                let read = state::older::<I>(&old.to_bytes()).unwrap();
                let block = state::Block::read(&read, now.len()).unwrap();
                assert_eq!((&block.values[..was], &block.values[was..]), (&old.values[..], &now[was..]), "{}", I::NAME);
                assert_eq!((&block.text, &block.original), (&old.text, &old.original), "{}", I::NAME);
                assert_eq!(state::older::<I>(&read), None, "{}", I::NAME);
            }
        }
    }
    check::<drums::Drums>();
    check::<deep::acid::Acid>();
    check::<deep::drumhead::Drumhead>();
    check::<deep::morph::Morph>();
    check::<deep::prism::Prism>();
    check::<flow::Flow>();
    check::<zones::Zones>();
    check::<chop::Chop>();
    check::<more::cutter::LoopCutter>();
}

#[test]
fn values_outside_a_knob_keep_their_bytes() {
    let mut fl = vec![0u8; 4];
    for v in [70000i32, 5, 6] {
        fl.extend(v.to_le_bytes());
    }
    let mut block = state::Block::read(&state::from_fl::<bass::Bass>(&fl), 3).unwrap();
    assert_eq!(block.values, [65535, 5, 6]);
    block.values[1] = 9;
    fl[8] = 9;
    assert_eq!(state::to_fl::<bass::Bass>(&block.to_bytes()), Some(fl));
}

#[test]
fn keys_find_the_sound_by_its_name_and_write_it_back() {
    let mut fl = vec![3, 0, 0, 0, 19];
    fl.extend(b"Rhodes (mda ePiano)");
    for v in 1..=15i32 {
        fl.extend(v.to_le_bytes());
    }
    let mut block = state::Block::read(&state::from_fl::<keys::Keys>(&fl), 16).unwrap();
    assert_eq!(block.values, [2, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15]);
    block.values[0] = 3;
    let organ = state::to_fl::<keys::Keys>(&block.to_bytes()).unwrap();
    assert_eq!(&organ[..15], b"\x03\0\0\0\x0aRoto Organ");
    assert_eq!(organ[15..], fl[24..]);
}

#[test]
fn pitched_instruments_play_in_tune() {
    let a4 =
        |l: &[f32]| (tone(&l[4800..24000], 440.0), tone(&l[4800..24000], 466.16).max(tone(&l[4800..24000], 415.3)));
    let keys = play::<keys::Keys>(&starts::<keys::Keys>(), 69, 0.5, 0.0).0;
    let analog = play::<analog::Analog>(&starts::<analog::Analog>(), 69, 0.5, 0.0).0;
    let bass = play::<bass::Bass>(&starts::<bass::Bass>(), 69, 0.5, 0.0).0;
    let harmonics = play::<harmonics::Harmonics>(&starts::<harmonics::Harmonics>(), 69, 0.5, 0.0).0;
    for (name, l) in [("keys", keys), ("analog", analog), ("bass", bass), ("harmonics", harmonics)] {
        let (on, off) = a4(&l);
        assert!(on > 0.01 && on > 5.0 * off, "{name}: {on} {off}");
    }
}

/// One note at a time: a second note takes over, and the first comes back when the second is let go. Every id is
/// given back once.
#[test]
fn a_mono_voice_returns_to_the_note_under_it() {
    let v = starts::<bass::Bass>();
    let mut p = Voices::<bass::Bass>::new(RATE);
    let mut buf = (vec![0.0; 4800], vec![0.0; 4800]);
    p.note_on(40, 0.8, Some(1), &v);
    p.note_on(47, 0.8, Some(2), &v);
    assert_eq!(p.sounding().collect::<Vec<_>>(), [47]);
    p.note_off(47, Some(2), &v);
    assert_eq!(p.sounding().collect::<Vec<_>>(), [40]);
    assert_eq!(p.take_ended().collect::<Vec<_>>(), [(47, Some(2))]);
    p.note_off(40, Some(1), &v);
    for _ in 0..10 {
        p.render(&mut buf.0, &mut buf.1, &v);
    }
    assert_eq!(p.take_ended().collect::<Vec<_>>(), [(40, Some(1))]);
    assert!(!p.has_voices());
}

#[test]
fn words_are_found_one_and_two_bytes_wide() {
    let mut b = vec![1, 2, 200];
    b.extend(b"Grand");
    b.extend([0, 0]);
    b.extend("Strings".encode_utf16().flat_map(u16::to_le_bytes));
    b.push(9);
    // A path after its length, 36, which reads as `$`.
    b.extend([0, 36]);
    b.extend(br"C:\Sounds\Orchestra\Slow Strings.wav");
    b.push(0);
    let w = state::words(&b);
    assert!(w.contains(&r"C:\Sounds\Orchestra\Slow Strings.wav".into()), "{w:?}");
    assert!(w.contains(&"Grand".into()) && w.contains(&"Strings".into()), "{w:?}");
}

/// Writes every editor as a picture to `target/instruments` when `LEMON_PICTURES` is set, in the language whose tag
/// `LEMON_LANGUAGE` holds.
#[cfg(feature = "editor")]
#[test]
fn editors_paint() {
    use lemon_small_fx::editor::Logic;
    if let Some(l) = std::env::var("LEMON_LANGUAGE").ok().and_then(|tag| os_ui::lang::find(&tag)) {
        os_ui::lang::set(l);
    }
    let palette = os_plugkit::palette();
    for e in &ALL {
        let spec = (e.spec)();
        let mut l = Logic::new(spec, Arc::new(FxParams::new(spec)), Arc::default(), None);
        let pages = spec
            .controls
            .iter()
            .find_map(|c| if let Control::Tabs { names, .. } = c { Some(names.len()) } else { None })
            .unwrap_or(1);
        for page in 0..pages {
            l.view.tab = page;
            let mut c = os_ui::Canvas::new(spec.size.0, spec.size.1, 1.0).unwrap();
            l.paint(&mut c, &palette);
            assert!(!l.hits.is_empty(), "{}", spec.name);
            if std::env::var_os("LEMON_PICTURES").is_some() {
                let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/instruments");
                std::fs::create_dir_all(dir).unwrap();
                let (w, h) = spec.size;
                let mut px = vec![0u32; (w * h) as usize];
                c.copy_to_xrgb(&mut px);
                let mut picture = tiny_skia::Pixmap::new(w, h).unwrap();
                for (o, p) in picture.data_mut().chunks_mut(4).zip(&px) {
                    o.copy_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255]);
                }
                picture.save_png(format!("{dir}/{} {page}.png", spec.name)).unwrap();
            }
        }
    }
}

/// Every drum of the kit is heard, at a like level.
#[test]
fn every_drum_sounds() {
    let v = starts::<drums::Drums>();
    for key in 36..52 {
        let (l, r, ended) = play::<drums::Drums>(&v, key, 0.2, 12.0);
        let p = peak(&l).max(peak(&r));
        println!("drum {key}: {p:.3}");
        assert!((0.12..1.3).contains(&p) && ended, "{key}: {p}");
    }
}
