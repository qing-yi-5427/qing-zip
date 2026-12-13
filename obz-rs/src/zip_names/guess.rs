//! Bounded, local ranking for unmarked, non-Unicode ZIP members. This is
//! a preference among reversible readings, never proof of the writer's locale.
use super::{ambiguous_gbk, Candidate, Encoding};
use crate::util::{decode_codepage, encode_codepage};
use std::collections::BTreeMap;

const PAGES: [u32; 6] = [936, 950, 932, 949, 437, 866];
const HAN: &[u8; 0x5200] = include_bytes!("han.bin");
const SAMPLE: usize = 128;

#[derive(Default)]
pub(super) struct Evidence {
    samples: BTreeMap<u32, Vec<u8>>,
    count: usize,
    invalid_utf8: bool,
    utf8: bool,
    gbk_ambiguity: bool,
}

impl Evidence {
    pub fn sampled(&self) -> bool {
        self.count > self.samples.len()
    }

    pub fn add(&mut self, bytes: &[u8]) {
        self.count += 1;
        match std::str::from_utf8(bytes) {
            Err(_) => self.invalid_utf8 = true,
            Ok(s) if !self.utf8 && ambiguous_gbk(bytes, s) => self.gbk_ambiguity = true,
            Ok(_) => self.utf8 = true,
        }
        // Deterministic bottom-k sampling over the entire directory. Repeated
        // names and listing order cannot dominate. Bound both storage and CPU.
        if bytes.len() <= 2048 {
            let key = crc32fast::hash(bytes);
            if self.samples.len() < SAMPLE
                || self.samples.keys().next_back().is_some_and(|&k| key < k)
            {
                self.samples.entry(key).or_insert_with(|| bytes.to_vec());
                if self.samples.len() > SAMPLE {
                    self.samples.pop_last();
                }
            }
        }
    }

    pub fn decide(self) -> Encoding {
        if !self.invalid_utf8 {
            return if self.utf8 {
                Encoding::Utf8
            } else if self.gbk_ambiguity {
                Encoding::Gbk
            } else {
                Encoding::Unspecified
            };
        }
        let mut ranked = Vec::new();
        for page in PAGES {
            let mut score = 0i64;
            let mut preview = String::new();
            let mut valid = true;
            for raw in self.samples.values() {
                let Some(text) = reversible(raw, page) else {
                    valid = false;
                    break;
                };
                let part = plausibility(&text, page, raw);
                score += i64::from(part);
                if preview.is_empty() {
                    preview = text.chars().take(128).collect();
                }
            }
            if valid && !preview.is_empty() {
                ranked.push((
                    score / self.samples.len() as i64,
                    Candidate {
                        codepage: page,
                        preview,
                    },
                ));
            }
        }
        ranked.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
        let Some((best, first)) = ranked.first() else {
            return Encoding::Legacy;
        };
        if *best < 4 {
            return Encoding::Legacy;
        }
        let page = first.codepage;
        let alternatives = if ranked.get(1).is_some_and(|(score, _)| best - score <= 9) {
            ranked.into_iter().take(3).map(|(_, c)| c).collect()
        } else {
            Vec::new()
        };
        Encoding::Detected { page, alternatives }
    }
}

pub(super) fn reversible(raw: &[u8], page: u32) -> Option<String> {
    let text = decode_codepage(raw, page).ok()?;
    if encode_codepage(&text, page).as_deref() != Some(raw)
        || text
            .chars()
            .any(|c| c.is_control() || matches!(c as u32, 0xe000..=0xf8ff | 0xfffd))
    {
        return None;
    }
    Some(text)
}

// Unicode 17.0.0 Unihan. See scripts/generate-unihan.py and
// licenses/unicode/UNICODE-LICENSE.txt for the sources of the flags.
fn han(c: char, cp: u32) -> i32 {
    let f = HAN[c as usize - 0x4e00];
    let has = |flag| i32::from(f & flag != 0);
    match cp {
        936 => -6 + 14 * has(1) + 6 * has(32) + 6 * has(64),
        // Frequent Traditional-only forms are stronger evidence than
        // a character present in several regional core sets.
        950 => {
            -6 + 10 * has(2)
                + 8 * has(4)
                + 5 * has(64)
                + 6 * (1 - has(1)) * has(2) * has(4) * has(64)
        }
        932 => -6 + 9 * has(8) + 16 * has(16),
        949 => -6,
        _ => -12,
    }
}

fn hangul(c: char, core: bool) -> i32 {
    let syllable = c as u32 - 0xac00;
    let vowel = (syllable / 28) % 21;
    let ending = syllable % 28;
    // Ordinary KS X 1001 syllables are more likely than arbitrary UHC pairs.
    // Complex final clusters and compound vowels carry less evidence.
    const SYLLABLES: &[u8; 1397] = include_bytes!("hangul.bin");
    let common = SYLLABLES[syllable as usize / 8] & (1 << (syllable % 8)) != 0;
    let core_score = if core { 3 } else { -5 } + if common { 14 } else { 0 };
    let simple_vowel = matches!(vowel, 0 | 1 | 2 | 4 | 5 | 6 | 8 | 12 | 13 | 17 | 18 | 20);
    let simple_final = matches!(ending, 0 | 1 | 4 | 7 | 8 | 16 | 17 | 21);
    core_score + if simple_vowel { 4 } else { -5 } + if simple_final { 5 } else { -7 }
}

fn plausibility(text: &str, cp: u32, raw: &[u8]) -> i32 {
    let mut score = 0i32;
    let mut count = 0;
    let mut ascii_letters = 0;
    let mut latin_run = 0;
    let mut cyrillic = false;
    let mut half_kana = 0;
    let korean_core = cp == 949 && raw.iter().all(|b| b.is_ascii() || *b >= 0xa1);
    for part in text.split(['/', '\\']) {
        let stem = part
            .rsplit_once('.')
            .filter(|(_, ext)| ext.is_ascii())
            .map_or(part, |(stem, _)| stem);
        let mut previous_lower = false;
        for c in stem.chars() {
            if c.is_ascii() {
                ascii_letters += i32::from(c.is_ascii_alphabetic());
                latin_run = 0;
                previous_lower = c.is_ascii_lowercase();
                continue;
            }
            count += 1;
            score += match c as u32 {
                0x4e00..=0x9fff => han(c, cp),
                0x3041..=0x30ff if cp == 932 => 24,
                0xff61..=0xff9f if cp == 932 => {
                    half_kana += 1;
                    3
                }
                0xac00..=0xd7a3 if cp == 949 => hangul(c, korean_core),
                0x400..=0x4ff if cp == 866 => {
                    cyrillic = true;
                    if previous_lower && c.is_uppercase() {
                        -14
                    } else {
                        19
                    }
                }
                0xc0..=0x17f if cp == 437 && c.is_alphabetic() => {
                    latin_run += 1;
                    if latin_run <= 2 {
                        18
                    } else {
                        -12
                    }
                }
                0x3000..=0x303f | 0xff01..=0xff5e if cp >= 932 => 4,
                0xa0..=0xbf if cp == 437 => 1,
                _ => -16,
            };
            previous_lower = c.is_lowercase();
        }
    }
    if count == 0 {
        return -20;
    }
    let mut average = score / count;
    // Shift-JIS trail bytes often look like Latin letters in a CP437
    // rendering. An accent on almost every other letter is weak evidence.
    if cp == 437 {
        average += if ascii_letters == 0 {
            -9
        } else if count >= ascii_letters {
            -5
        } else {
            4
        };
    }
    if cp == 866 && cyrillic && ascii_letters > 0 {
        average -= 12;
    }
    if cp == 932 && half_kana == count {
        average -= 2;
    }
    average
}
