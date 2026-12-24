// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! What a text sounds like: words into the sounds of English.
//!
//! Common words that do not follow the rules are in a table; the rest go through letter rules written for this module.

/// The sounds, vowels first.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[rustfmt::skip]
pub enum Ph {
    Iy, Ih, Eh, Ae, Aa, Ao, Uh, Uw, Ah, Er,
    // Two vowels in one
    Ey, Ay, Oy, Aw, Ow,
    // Voiced and gliding
    W, Y, R, L, M, N, Ng,
    // Hissing
    F, Th, S, Sh, Hh, V, Dh, Z, Zh,
    // Stopping
    P, T, K, B, D, G, Ch, Jh,
}
use Ph::*;

impl Ph {
    pub fn vowel(self) -> bool {
        (self as usize) <= Ow as usize
    }
}

/// A word: its sounds, how far its pitch is moved (semitones) and the pause after it (in shares of a comma's).
#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub sounds: Vec<Ph>,
    pub offset: f32,
    pub pause: f32,
    /// Ends a question.
    pub asks: bool,
}

/// The names of the sounds, as [`Ph`] has them.
#[rustfmt::skip]
const NAMES: [&str; 39] = [
    "IY", "IH", "EH", "AE", "AA", "AO", "UH", "UW", "AH", "ER", "EY", "AY", "OY", "AW", "OW", "W", "Y", "R", "L", "M",
    "N", "NG", "F", "TH", "S", "SH", "HH", "V", "DH", "Z", "ZH", "P", "T", "K", "B", "D", "G", "CH", "JH",
];
#[rustfmt::skip]
const ALL: [Ph; 39] = [
    Iy, Ih, Eh, Ae, Aa, Ao, Uh, Uw, Ah, Er, Ey, Ay, Oy, Aw, Ow, W, Y, R, L, M, N, Ng, F, Th, S, Sh, Hh, V, Dh, Z, Zh,
    P, T, K, B, D, G, Ch, Jh,
];

fn spelled(s: &str) -> Vec<Ph> {
    s.split(' ').filter_map(|n| NAMES.iter().position(|x| *x == n)).map(|k| ALL[k]).collect()
}

/// Words that break the rules.
const WORDS: &[(&str, &str)] = &[
    ("a", "AH"),
    ("the", "DH AH"),
    ("of", "AH V"),
    ("to", "T UW"),
    ("too", "T UW"),
    ("two", "T UW"),
    ("do", "D UW"),
    ("does", "D AH Z"),
    ("done", "D AH N"),
    ("you", "Y UW"),
    ("your", "Y AO R"),
    ("i", "AY"),
    ("is", "IH Z"),
    ("as", "AE Z"),
    ("was", "W AA Z"),
    ("has", "HH AE Z"),
    ("his", "HH IH Z"),
    ("are", "AA R"),
    ("were", "W ER"),
    ("where", "W EH R"),
    ("there", "DH EH R"),
    ("their", "DH EH R"),
    ("they", "DH EY"),
    ("this", "DH IH S"),
    ("that", "DH AE T"),
    ("these", "DH IY Z"),
    ("those", "DH OW Z"),
    ("then", "DH EH N"),
    ("than", "DH AE N"),
    ("them", "DH EH M"),
    ("with", "W IH DH"),
    ("what", "W AH T"),
    ("who", "HH UW"),
    ("whole", "HH OW L"),
    ("how", "HH AW"),
    ("now", "N AW"),
    ("have", "HH AE V"),
    ("give", "G IH V"),
    ("live", "L IH V"),
    ("love", "L AH V"),
    ("come", "K AH M"),
    ("some", "S AH M"),
    ("one", "W AH N"),
    ("once", "W AH N S"),
    ("none", "N AH N"),
    ("gone", "G AO N"),
    ("move", "M UW V"),
    ("said", "S EH D"),
    ("says", "S EH Z"),
    ("again", "AH G EH N"),
    ("any", "EH N IY"),
    ("many", "M EH N IY"),
    ("been", "B IH N"),
    ("be", "B IY"),
    ("he", "HH IY"),
    ("she", "SH IY"),
    ("we", "W IY"),
    ("me", "M IY"),
    ("my", "M AY"),
    ("by", "B AY"),
    ("fly", "F L AY"),
    ("sky", "S K AY"),
    ("try", "T R AY"),
    ("why", "W AY"),
    ("so", "S OW"),
    ("no", "N OW"),
    ("go", "G OW"),
    ("could", "K UH D"),
    ("would", "W UH D"),
    ("should", "SH UH D"),
    ("put", "P UH T"),
    ("good", "G UH D"),
    ("look", "L UH K"),
    ("book", "B UH K"),
    ("know", "N OW"),
    ("show", "SH OW"),
    ("low", "L OW"),
    ("slow", "S L OW"),
    ("flow", "F L OW"),
    ("four", "F AO R"),
    ("eight", "EY T"),
    ("seven", "S EH V AH N"),
    ("eleven", "IH L EH V AH N"),
    ("people", "P IY P AH L"),
    ("world", "W ER L D"),
    ("word", "W ER D"),
    ("work", "W ER K"),
    ("every", "EH V R IY"),
    ("everybody", "EH V R IY B AA D IY"),
    ("music", "M Y UW Z IH K"),
    ("studio", "S T UW D IY OW"),
    ("radio", "R EY D IY OW"),
    ("video", "V IH D IY OW"),
    ("lemon", "L EH M AH N"),
    ("hello", "HH EH L OW"),
    ("body", "B AA D IY"),
    ("party", "P AA R T IY"),
    ("baby", "B EY B IY"),
    ("sound", "S AW N D"),
    ("computer", "K AH M P Y UW T ER"),
    ("synthesizer", "S IH N TH AH S AY Z ER"),
    ("example", "IH G Z AE M P AH L"),
    ("sentence", "S EH N T AH N S"),
    ("semitone", "S EH M IY T OW N"),
    ("robot", "R OW B AA T"),
    ("human", "HH Y UW M AH N"),
    ("ready", "R EH D IY"),
    ("heart", "HH AA R T"),
    ("great", "G R EY T"),
    ("break", "B R EY K"),
    ("head", "HH EH D"),
    ("dead", "D EH D"),
    ("feel", "F IY L"),
    ("real", "R IY L"),
    ("only", "OW N L IY"),
    ("over", "OW V ER"),
    ("open", "OW P AH N"),
    ("into", "IH N T UW"),
    ("from", "F R AH M"),
    ("front", "F R AH N T"),
    ("mother", "M AH DH ER"),
    ("brother", "B R AH DH ER"),
    ("other", "AH DH ER"),
    ("another", "AH N AH DH ER"),
    ("money", "M AH N IY"),
    ("water", "W AO T ER"),
    ("because", "B IH K AH Z"),
    ("friend", "F R EH N D"),
    ("enough", "IH N AH F"),
    ("through", "TH R UW"),
    ("though", "DH OW"),
    ("thought", "TH AO T"),
    ("laugh", "L AE F"),
    ("group", "G R UW P"),
    ("house", "HH AW S"),
    ("use", "Y UW Z"),
    ("bass", "B EY S"),
    ("techno", "T EH K N OW"),
    ("echo", "EH K OW"),
    ("sure", "SH UH R"),
    ("sugar", "SH UH G ER"),
    ("eye", "AY"),
    ("eyes", "AY Z"),
    ("hour", "AW ER"),
    ("listen", "L IH S AH N"),
    ("island", "AY L AH N D"),
    ("machine", "M AH SH IY N"),
    ("woman", "W UH M AH N"),
    ("women", "W IH M AH N"),
    ("child", "CH AY L D"),
    ("find", "F AY N D"),
    ("mind", "M AY N D"),
    ("kind", "K AY N D"),
    ("wild", "W AY L D"),
    ("old", "OW L D"),
    ("cold", "K OW L D"),
    ("gold", "G OW L D"),
    ("most", "M OW S T"),
    ("both", "B OW TH"),
];

/// Letters and what they sound like, the longest first: `<` before is a word's start, `>` after its end, `+` after a
/// letter e, i or y, `*` after a consonant and an e that ends the word (or its plural), which stays silent.
const RULES: &[(&str, &str)] = &[
    ("<kn", "N"),
    ("<gn", "N"),
    ("<wr", "R"),
    ("<ps", "S"),
    ("<rh", "R"),
    ("<wh", "W"),
    ("<x", "Z"),
    ("<y", "Y"),
    ("nging>", "NG IH NG"),
    ("tion", "SH AH N"),
    ("sion", "ZH AH N"),
    ("ture", "CH ER"),
    ("ought", "AO T"),
    ("aught", "AO T"),
    ("ough", "OW"),
    ("igh", "AY"),
    ("eigh", "EY"),
    ("tch", "CH"),
    ("dge", "JH"),
    ("sch", "S K"),
    ("cious", "SH AH S"),
    ("tious", "SH AH S"),
    ("ous>", "AH S"),
    ("ing>", "IH NG"),
    ("nk", "NG K"),
    ("ng>", "NG"),
    ("ng", "NG G"),
    ("mb>", "M"),
    ("ch", "CH"),
    ("sh", "SH"),
    ("ph", "F"),
    ("th", "TH"),
    ("gh", "G"),
    ("ck", "K"),
    ("qu", "K W"),
    ("air", "EH R"),
    ("are>", "EH R"),
    ("ear", "IH R"),
    ("eer", "IH R"),
    ("ere>", "IH R"),
    ("ire>", "AY ER"),
    ("ore>", "AO R"),
    ("ure>", "Y UH R"),
    ("our", "AW ER"),
    ("oor", "AO R"),
    ("ar", "AA R"),
    ("er", "ER"),
    ("ir", "ER"),
    ("or", "AO R"),
    ("ur", "ER"),
    ("all", "AO L"),
    ("alk", "AO K"),
    ("aw", "AO"),
    ("au", "AO"),
    ("ai", "EY"),
    ("ay", "EY"),
    ("ee", "IY"),
    ("ea", "IY"),
    ("ei", "IY"),
    ("ey>", "IY"),
    ("ew", "UW"),
    ("eu", "Y UW"),
    ("ie>", "AY"),
    ("ies>", "IY Z"),
    ("ie", "IY"),
    ("oa", "OW"),
    ("oe>", "OW"),
    ("oi", "OY"),
    ("oy", "OY"),
    ("oo", "UW"),
    ("ou", "AW"),
    ("ow>", "OW"),
    ("ow", "AW"),
    ("ue>", "UW"),
    ("ui", "UW"),
    ("a*", "EY"),
    ("e*", "IY"),
    ("i*", "AY"),
    ("o*", "OW"),
    ("u*", "UW"),
    ("y*", "AY"),
    ("le>", "AH L"),
    ("ed>", "D"),
    ("es>", "Z"),
    ("e>", ""),
    ("a>", "AH"),
    ("i>", "IY"),
    ("o>", "OW"),
    ("u>", "UW"),
    ("y>", "IY"),
    ("c+", "S"),
    ("g+", "JH"),
    ("a", "AE"),
    ("b", "B"),
    ("c", "K"),
    ("d", "D"),
    ("e", "EH"),
    ("f", "F"),
    ("g", "G"),
    ("h", "HH"),
    ("i", "IH"),
    ("j", "JH"),
    ("k", "K"),
    ("l", "L"),
    ("m", "M"),
    ("n", "N"),
    ("o", "AA"),
    ("p", "P"),
    ("q", "K"),
    ("r", "R"),
    ("s", "S"),
    ("t", "T"),
    ("u", "AH"),
    ("v", "V"),
    ("w", "W"),
    ("x", "K S"),
    ("y", "IH"),
    ("z", "Z"),
];

const LETTERS: [&str; 26] = [
    "EY", "B IY", "S IY", "D IY", "IY", "EH F", "JH IY", "EY CH", "AY", "JH EY", "K EY", "EH L", "EH M", "EH N", "OW",
    "P IY", "K Y UW", "AA R", "EH S", "T IY", "Y UW", "V IY", "D AH B AH L Y UW", "EH K S", "W AY", "Z IY",
];

const ONES: [&str; 20] = [
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
];
const TENS: [&str; 10] = ["", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];

fn vowel(c: u8) -> bool {
    b"aeiouy".contains(&c)
}

/// A word's sounds. `w` has only the letters a to z.
fn sounds(w: &str) -> Vec<Ph> {
    if let Some((_, s)) = WORDS.iter().find(|x| x.0 == w) {
        return spelled(s);
    }
    let b = w.as_bytes();
    // Without a vowel it is read out.
    if !b.iter().any(|&c| vowel(c)) {
        return b.iter().flat_map(|c| spelled(LETTERS[usize::from(c - b'a')])).collect();
    }
    // A plural of a known word, and of any other.
    if let Some((_, s)) = w.strip_suffix('s').and_then(|w| WORDS.iter().find(|x| x.0 == w && w.len() > 2)) {
        let mut s = spelled(s);
        s.push(if [P, T, K, F, Th].contains(s.last().unwrap()) { S } else { Z });
        return s;
    }
    let mut out: Vec<Ph> = Vec::new();
    let mut at = 0;
    while at < b.len() {
        // A doubled consonant sounds once.
        if at > 0 && b[at] == b[at - 1] && !vowel(b[at]) {
            at += 1;
            continue;
        }
        let (rule, taken) = RULES
            .iter()
            .find_map(|(from, to)| {
                let (starts, from) = from.strip_prefix('<').map_or((false, *from), |f| (true, f));
                let last = from.as_bytes()[from.len() - 1];
                let from = from.trim_end_matches(['>', '+', '*']);
                let end = at + from.len();
                let fits = !(starts && at > 0)
                    && w[at..].starts_with(from)
                    && match last {
                        b'>' => end == b.len() && (from != "e" || out.iter().any(|p| p.vowel())),
                        b'+' => b.get(end).is_some_and(|c| b"eiy".contains(c)),
                        b'*' => {
                            b.get(end).is_some_and(|c| !vowel(*c) && *c != b'x' && *c != b'w')
                                && matches!(&b[end + 1..], b"e" | b"es" | b"ed")
                        }
                        _ => true,
                    };
                fits.then_some((*to, from.len()))
            })
            .unwrap_or(("", 1));
        out.extend(spelled(rule));
        at += taken;
    }
    // A lone e at the end is heard.
    if !out.iter().any(|p| p.vowel()) {
        out.push(Iy);
    }
    // S between vowels, and at the end after a voiced sound, hums.
    for k in 1..out.len() {
        if out[k] == S && b[b.len() - 1] == b's' && k + 1 == out.len() && !w.ends_with("ss") && !w.ends_with("us") {
            let before = out[k - 1];
            if !matches!(before, P | T | K | F | Th | S | Sh | Ch) {
                out[k] = Z;
            }
        }
    }
    out
}

fn number(digits: &str) -> Vec<Ph> {
    let say = |n: usize| -> Vec<Ph> {
        match n {
            0..=19 => sounds(ONES[n]),
            _ => {
                let mut s = sounds(TENS[n / 10]);
                if n % 10 > 0 {
                    s.extend(sounds(ONES[n % 10]));
                }
                s
            }
        }
    };
    match digits.parse::<usize>() {
        Ok(n) if n < 100 => say(n),
        Ok(n) if n < 1000 => {
            let mut s = say(n / 100);
            s.extend(sounds("hundred"));
            if n % 100 > 0 {
                s.extend(say(n % 100));
            }
            s
        }
        _ => digits.bytes().flat_map(|d| say(usize::from(d - b'0'))).collect(),
    }
}

/// The most words of a text that are read.
const MOST: usize = 400;

/// A text's words. A number in brackets after a word moves its pitch: `up(1) down(-2)`. An underscore joins words into
/// one.
pub fn words(text: &str) -> Vec<Word> {
    let mut out: Vec<Word> = Vec::new();
    for part in text.split_whitespace() {
        if out.len() >= MOST {
            break;
        }
        // The offset, wherever the punctuation is.
        let mut part = part.to_string();
        let mut offset = 0.0;
        if let (Some(a), Some(b)) = (part.find('('), part.find(')')) {
            if let Some(x) = (a < b).then(|| part[a + 1..b].trim().parse::<f32>().ok()).flatten() {
                offset = x.clamp(-48.0, 48.0);
                part.replace_range(a..=b, "");
            }
        }
        let mut sounds_of = Vec::new();
        let mut run = String::new();
        let mut flush = |run: &mut String| {
            if run.starts_with(|c: char| c.is_ascii_digit()) {
                sounds_of.extend(number(run));
            } else if !run.is_empty() {
                sounds_of.extend(sounds(run));
            }
            run.clear();
        };
        for c in part.chars().flat_map(char::to_lowercase) {
            if c.is_ascii_alphanumeric() {
                if run.chars().last().is_some_and(|l| l.is_ascii_digit() != c.is_ascii_digit()) {
                    flush(&mut run);
                }
                run.push(c);
            } else if c != '\'' && c != '’' {
                flush(&mut run);
            }
        }
        flush(&mut run);
        let ends = |marks: &[char]| part.ends_with(marks);
        let pause = if ends(&['.', '!', '?']) { 2.0 } else if ends(&[',', ';', ':']) { 1.0 } else { 0.0 };
        if sounds_of.is_empty() {
            if let Some(w) = out.last_mut() {
                w.pause = w.pause.max(pause);
            }
        } else {
            out.push(Word { sounds: sounds_of, offset, pause, asks: ends(&['?']) });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_sound_as_they_should() {
        let said = |w: &str| words(w).iter().flat_map(|w| w.sounds.clone()).collect::<Vec<_>>();
        for (w, s) in [
            ("make", "M EY K"),
            ("night", "N AY T"),
            ("dance", "D AE N S"),
            ("singing", "S IH NG IH NG"),
            ("station", "S T AE SH AH N"),
            ("phone", "F OW N"),
            ("beats", "B IY T S"),
            ("drums", "D R AH M Z"),
            ("happy", "HH AE P IY"),
            ("city", "S IH T IY"),
            ("knife", "N AY F"),
            ("queen", "K W IY N"),
            ("dj", "D IY JH EY"),
            ("rhythm", "R IH TH M"),
            ("42", "F AO R T IY T UW"),
        ] {
            assert_eq!(said(w), spelled(s), "{w}");
        }
        assert!(WORDS.iter().all(|(w, s)| spelled(s).len() == s.split(' ').count() && !w.is_empty()));
        assert!(RULES.iter().all(|(_, s)| s.is_empty() || spelled(s).len() == s.split(' ').count()));
    }

    #[test]
    fn a_text_has_offsets_joints_and_pauses() {
        let w = words("Semitone up(1), 2 semitones down(-2). This_is ok?");
        assert_eq!(w.iter().map(|w| w.offset).collect::<Vec<_>>(), [0.0, 1.0, 0.0, 0.0, -2.0, 0.0, 0.0]);
        assert_eq!((w[1].pause, w[4].pause, w[6].asks), (1.0, 2.0, true));
        assert_eq!(w[5].sounds, spelled("DH IH S IH Z"));
        assert!(words("... ñ ()").is_empty() && words(&"a ".repeat(1000)).len() == MOST);
    }
}
