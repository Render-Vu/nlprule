//! LanguageTool's `MultitokenSpeller` (6.8) for Spanish (`SpanishMultitokenSpeller`), which
//! `MultitokenSpellerFilter` uses: suggestions for misspelled expressions of several tokens (usually proper nouns)
//! from a list (`es_multitoken.txt`, made with `build/multitoken_list.py`). A line-by-line port of
//! `computeSuggestions` and its helpers. The candidates are visited in the iteration order of Java's `HashMap`
//! (it decides which of the candidates with the same distance come first, and where the search stops).

use super::Speller;
use crate::tokenizer::tag::Tagger;
use std::collections::HashMap;
use std::io::{self, BufRead};
use unicode_normalization::UnicodeNormalization;

const MAX_LENGTH_DIFF: i32 = 3;

/// A range of [Multitoken::text].
#[derive(Clone, Copy)]
struct Str(u32, u32);

struct Entry {
    key: Str,
    /// Range of [Multitoken::candidates].
    candidates: (u32, u32),
}

/// The list of the multitoken speller, in flat vectors (one allocation each).
#[derive(Default)]
pub(crate) struct Multitoken {
    text: String,
    candidates: Vec<Str>,
    /// `suggestionsMap`: the entries of each first char, in the iteration order of the Java `HashMap`.
    entries: Vec<Entry>,
    /// First char -> range of `entries`, sorted by char.
    by_char: Vec<(char, u32, u32)>,
    /// `suggestionsMapNoSpacesKey`: key without spaces -> range of `candidates`, sorted by key.
    no_spaces: Vec<(Str, u32, u32)>,
}

/// `String.hashCode` of Java (over UTF-16 code units).
fn java_hash(s: &str) -> i32 {
    s.encode_utf16()
        .fold(0i32, |h, c| h.wrapping_mul(31).wrapping_add(c as i32))
}

/// The bucket order of a Java `HashMap` with `n` keys: `(hash ^ hash >>> 16) & (capacity - 1)`, the capacity
/// doubling from 16 while `n > 0.75 capacity`. Within a bucket, insertion order (resizes keep it).
// TODO: bins of 8 or more keys become trees in Java, with another order (not expected with these lists)
fn java_bucket(key: &str, n: usize) -> usize {
    let mut capacity = 16usize;
    while n * 4 > capacity * 3 {
        capacity *= 2;
    }
    let h = java_hash(key) as u32;
    ((h ^ (h >> 16)) as usize) & (capacity - 1)
}

/// `StringTools.removeDiacritics`: NFD without combining diacritical marks (U+0300 to U+036F).
pub(crate) fn remove_diacritics(text: &str) -> String {
    text.nfd()
        .filter(|c| !('\u{0300}'..='\u{036f}').contains(c))
        .collect()
}

/// `getNormalizeKey`.
fn normalize_key(word: &str) -> String {
    remove_diacritics(&word.to_lowercase()).replace('-', " ")
}

impl Multitoken {
    /// Reads the prepared lines (`initMultitokenSpeller`): those whose key has several tokens.
    pub(crate) fn from_reader<R: BufRead>(reader: R) -> io::Result<Self> {
        let mut out = Multitoken::default();
        // key -> (first char, candidate texts), in insertion order
        let mut keys: Vec<(String, Vec<u32>)> = Vec::new();
        let mut key_index: HashMap<String, usize> = HashMap::new();
        let mut no_spaces: Vec<(String, Vec<u32>)> = Vec::new();
        let mut no_spaces_index: HashMap<String, usize> = HashMap::new();
        let mut line_index: HashMap<String, u32> = HashMap::new();

        for line in reader.lines() {
            let line = line?;
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let key = normalize_key(line);
            if !key.contains(' ') {
                continue;
            }
            let id = *line_index.entry(line.to_string()).or_insert_with(|| {
                let start = out.text.len() as u32;
                out.text.push_str(line);
                out.candidates.push(Str(start, line.len() as u32));
                (out.candidates.len() - 1) as u32
            });
            let i = *key_index.entry(key.clone()).or_insert_with(|| {
                keys.push((key.clone(), Vec::new()));
                keys.len() - 1
            });
            if !keys[i].1.contains(&id) {
                keys[i].1.push(id);
            }
            let no_space = key.replace(' ', "");
            let j = *no_spaces_index.entry(no_space.clone()).or_insert_with(|| {
                no_spaces.push((no_space, Vec::new()));
                no_spaces.len() - 1
            });
            if !no_spaces[j].1.contains(&id) {
                no_spaces[j].1.push(id);
            }
        }

        // the inner maps by first char, each in its Java order
        let mut by_char: Vec<(char, Vec<usize>)> = Vec::new();
        for (i, (key, _)) in keys.iter().enumerate() {
            let c = key.chars().next().expect("keys have a space");
            match by_char.iter_mut().find(|(x, _)| *x == c) {
                Some((_, list)) => list.push(i),
                None => by_char.push((c, vec![i])),
            }
        }
        by_char.sort_by_key(|(c, _)| *c);
        let mut ordered_candidates: Vec<Str> = Vec::new();
        for (c, mut list) in by_char {
            let n = list.len();
            // stable: insertion order within a bucket
            list.sort_by_key(|&i| java_bucket(&keys[i].0, n));
            let start = out.entries.len() as u32;
            for i in list {
                let (key, ids) = &keys[i];
                let key_start = out.text.len() as u32;
                out.text.push_str(key);
                let cand_start = ordered_candidates.len() as u32;
                ordered_candidates.extend(ids.iter().map(|&id| out.candidates[id as usize]));
                out.entries.push(Entry {
                    key: Str(key_start, key.len() as u32),
                    candidates: (cand_start, ordered_candidates.len() as u32),
                });
            }
            out.by_char.push((c, start, out.entries.len() as u32));
        }
        no_spaces.sort_by(|a, b| a.0.cmp(&b.0));
        let mut no_spaces_out = Vec::with_capacity(no_spaces.len());
        for (key, ids) in no_spaces {
            let key_start = out.text.len() as u32;
            out.text.push_str(&key);
            let cand_start = ordered_candidates.len() as u32;
            ordered_candidates.extend(ids.iter().map(|&id| out.candidates[id as usize]));
            no_spaces_out.push((
                Str(key_start, key.len() as u32),
                cand_start,
                ordered_candidates.len() as u32,
            ));
        }
        out.no_spaces = no_spaces_out;
        out.candidates = ordered_candidates;
        out.text.shrink_to_fit();
        out.candidates.shrink_to_fit();
        out.entries.shrink_to_fit();
        Ok(out)
    }

    /// The number of entries (normalized keys).
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    fn str(&self, s: Str) -> &str {
        &self.text[s.0 as usize..(s.0 + s.1) as usize]
    }

    fn candidates(&self, range: (u32, u32)) -> impl Iterator<Item = &str> {
        self.candidates[range.0 as usize..range.1 as usize]
            .iter()
            .map(move |s| self.str(*s))
    }

    /// `getSuggestions(originalWord, false)` (Spanish: `areTokensAcceptedBySpeller` is false).
    pub(crate) fn suggestions(
        &self,
        speller: &Speller,
        tagger: &Tagger,
        original_word: &str,
    ) -> Vec<String> {
        // `\p{Zs}+` -> " "
        let mut original = String::new();
        let mut in_space = false;
        for c in original_word.chars() {
            if is_space_separator(c) {
                if !in_space {
                    original.push(' ');
                }
                in_space = true;
            } else {
                original.push(c);
                in_space = false;
            }
        }
        let original_word = original.as_str();

        let word = original_word.replace("- ", "-").replace(" -", "-");
        if discard_run_on_words(speller, tagger, &word) {
            return Vec::new();
        }
        let normalized_word = normalize_key(&word);
        let mut weighted: Vec<(String, i32)> = Vec::new();

        let no_spaces = normalized_word.replace(' ', "");
        if let Ok(i) = self
            .no_spaces
            .binary_search_by(|(key, _, _)| self.str(*key).cmp(no_spaces.as_str()))
        {
            let (_, start, end) = self.no_spaces[i];
            let candidates: Vec<&str> = self.candidates((start, end)).collect();
            if stop_searching(&candidates, original_word) {
                return Vec::new();
            }
            weighted.extend(candidates.iter().map(|x| (x.to_string(), 0)));
        }

        let first_char = match normalized_word.chars().next() {
            Some(c) => c,
            None => return Vec::new(),
        };
        let bucket = self
            .by_char
            .binary_search_by(|(c, _, _)| c.cmp(&first_char))
            .ok()
            .map(|i| self.by_char[i]);
        if let (true, Some((_, start, end))) = (weighted.is_empty(), bucket) {
            let word_len = len(&word);
            let word_parts = split_by_space(&normalized_word);
            for entry in &self.entries[start as usize..end as usize] {
                let normalized_candidate = self.str(entry.key);
                let candidates: Vec<&str> = self.candidates(entry.candidates).collect();
                if stop_searching(&candidates, original_word) {
                    return Vec::new();
                }
                if (len(normalized_candidate) - word_len).abs() > MAX_LENGTH_DIFF {
                    continue;
                }
                let candidate_parts = split_by_space(normalized_candidate);
                let distances = distances_per_word(
                    &candidate_parts,
                    &word_parts,
                    normalized_candidate,
                    &normalized_word,
                );
                let total: i32 = distances.iter().sum();
                if total < 1 {
                    weighted.extend(candidates.iter().map(|x| (x.to_string(), 0)));
                    // "continue" allows several candidates with different casing
                    if weighted.len() == 2 {
                        break;
                    }
                    continue;
                }
                // for very short candidates, only distance 0 (case and diacritics)
                if len(normalized_candidate) < 7 {
                    continue;
                }
                let exceeds = distances.iter().enumerate().any(|(i, d)| {
                    let max = if word_parts.get(i).map_or(0, |x| len(x)) > 5
                        && candidate_parts.get(i).map_or(0, |x| len(x)) > 4
                    {
                        2
                    } else {
                        1
                    };
                    *d > max
                });
                if exceeds {
                    continue;
                }
                if total <= max_edit_distance(normalized_candidate, &normalized_word) {
                    weighted.extend(candidates.iter().map(|x| (x.to_string(), total)));
                }
            }
        }
        if weighted.is_empty() {
            return Vec::new();
        }
        // stable, by weight
        weighted.sort_by_key(|(_, weight)| *weight);
        let first = weighted[0].1;
        let mut results: Vec<String> = Vec::new();
        for (candidate, weight) in weighted {
            if weight - first < 1 && !results.contains(&candidate) {
                results.push(candidate);
            }
        }
        results
    }
}

/// `Character.isSpaceChar`-like test for `\p{Zs}`.
fn is_space_separator(c: char) -> bool {
    matches!(c, ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{202f}' | '\u{205f}' | '\u{3000}')
}

/// `String.length()` (the texts are expected in the BMP: chars).
fn len(s: &str) -> i32 {
    s.chars().count() as i32
}

/// `StringUtils.split(s, ' ')`: without empty parts.
fn split_by_space(s: &str) -> Vec<&str> {
    s.split(' ').filter(|x| !x.is_empty()).collect()
}

/// `stopSearching`: the word is one of the candidates, or one of them in title case.
fn stop_searching(candidates: &[&str], original_word: &str) -> bool {
    if candidates.iter().any(|x| *x == original_word) {
        return true;
    }
    candidates
        .iter()
        .any(|x| *x == x.to_lowercase() && title_case_iterating_chars(x) == original_word)
}

/// `StringTools.convertToTitleCaseIteratingChars`.
fn title_case_iterating_chars(text: &str) -> String {
    let mut out = String::new();
    let mut convert_next = true;
    for c in text.chars() {
        if is_space_separator(c) || c == '-' {
            convert_next = true;
            out.push(c);
        } else if convert_next {
            out.extend(c.to_uppercase());
            convert_next = false;
        } else {
            out.extend(c.to_lowercase());
        }
    }
    out
}

/// `StringTools.isCapitalizedWord`.
fn is_capitalized_word(s: &str) -> bool {
    let mut chars = s.chars();
    chars.next().map_or(false, char::is_uppercase)
        && chars.all(|c| !(c.is_alphabetic() && !c.is_lowercase()))
}

/// `discardRunOnWords`: two tokens that are two correct words with a letter moved from one to the other.
fn discard_run_on_words(speller: &Speller, tagger: &Tagger, underlined: &str) -> bool {
    let parts = split_by_space(underlined);
    if parts.len() != 2 {
        return false;
    }
    if is_capitalized_word(parts[1]) {
        return false;
    }
    let misspelled = |x: &str| is_misspelled(speller, tagger, x);
    let first: Vec<char> = parts[0].chars().collect();
    let second: Vec<char> = parts[1].chars().collect();
    let sugg1a: String = first[..first.len() - 1].iter().collect();
    let sugg1b: String = first[first.len() - 1..].iter().chain(second.iter()).collect();
    if !misspelled(&sugg1a) && !misspelled(&sugg1b) {
        return true;
    }
    let sugg2a: String = first.iter().chain(second.first()).collect();
    let sugg2b: String = second[1..].iter().collect();
    !misspelled(&sugg2a) && !misspelled(&sugg2b)
}

/// `isMisspelled` of the spelling rule for any string: words as [Speller::is_misspelled]; other strings (with
/// digits or punctuation, which the rule never reports as tokens) as morfologik's `isMisspelled` with `es-ES.info`
/// (`ignore-punctuation` only skips a single char that is not a letter, `ignore-numbers` is false): misspelled unless
/// known in a case variant ("pixel8", ".chaffepensis" are misspelled).
fn is_misspelled(speller: &Speller, tagger: &Tagger, text: &str) -> bool {
    if super::is_checkable(text) {
        return speller.is_misspelled(tagger, text);
    }
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (None, _) => false,
        (Some(c), None) if !c.is_alphabetic() => false,
        _ => !speller.is_known_any_case(tagger, text),
    }
}

/// `LevenshteinDistance.getDefaultInstance()` of Apache Commons Text.
fn levenshtein(a: &[char], b: &[char]) -> i32 {
    let mut previous: Vec<i32> = (0..=b.len() as i32).collect();
    let mut current = vec![0; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        current[0] = i as i32 + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = if ca == cb { 0 } else { 1 };
            current[j + 1] = (previous[j + 1] + 1)
                .min(current[j] + 1)
                .min(previous[j] + cost);
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous[b.len()]
}

/// `normalizeSimilarChars`.
fn normalize_similar_chars(s: &str) -> String {
    s.replace('y', "i").replace("ko", "co").replace("ka", "ca")
}

/// `StringTools.isAnagram`.
fn is_anagram(a: &str, b: &str) -> bool {
    let mut a: Vec<char> = a.chars().collect();
    let mut b: Vec<char> = b.chars().collect();
    if a.len() != b.len() {
        return false;
    }
    a.sort_unstable();
    b.sort_unstable();
    a == b
}

/// `levenshteinDistance` of `MultitokenSpeller`.
fn distance(s1: &str, s2: &str) -> i32 {
    if s1.replace(' ', "") == s2.replace(' ', "") {
        return 0;
    }
    let chars = |s: &str| s.chars().collect::<Vec<_>>();
    let mut distance = levenshtein(&chars(s1), &chars(s2));
    let (ns1, ns2) = (normalize_similar_chars(s1), normalize_similar_chars(s2));
    if s1 != ns1 || s2 != ns2 {
        distance = distance.min(levenshtein(&chars(&ns1), &chars(&ns2)));
    }
    let anagram = is_anagram(s1, s2);
    if distance > 1 && anagram {
        distance -= 1;
    }
    if distance > 0 && len(s1) == len(s2) && anagram {
        distance = 1;
    }
    distance
}

/// `distancesPerWord`.
fn distances_per_word(parts1: &[&str], parts2: &[&str], s1: &str, s2: &str) -> Vec<i32> {
    if parts1.len() == parts2.len() && parts1.len() > 1 {
        parts1
            .iter()
            .zip(parts2)
            .map(|(a, b)| distance(a, b))
            .collect()
    } else {
        vec![distance(s1, s2)]
    }
}

/// `charDistance`.
fn char_distance(a: char, b: char) -> f32 {
    if a == b {
        return 0.0;
    }
    match (a, b) {
        ('s', 'z') | ('z', 's') | ('b', 'v') | ('v', 'b') => 0.2,
        ('i', 'y') | ('y', 'i') => 0.0,
        _ => 1.0,
    }
}

/// `firstCharacterDistances`: only for two tokens.
fn first_character_distances(s1: &str, s2: &str) -> f32 {
    let (parts1, parts2) = (split_by_space(s1), split_by_space(s2));
    if parts1.len() == parts2.len() && parts1.len() == 2 {
        parts1
            .iter()
            .zip(&parts2)
            .map(|(a, b)| {
                char_distance(
                    a.chars().next().unwrap_or('\0'),
                    b.chars().next().unwrap_or('\0'),
                )
            })
            .sum()
    } else {
        0.0
    }
}

/// `numberOfCorrectChars`: the length of the tokens which are equal (`String.split(" ")`).
fn number_of_correct_chars(s1: &str, s2: &str) -> i32 {
    let java_split = |s: &'_ str| {
        let mut parts: Vec<&str> = s.split(' ').collect();
        while parts.last() == Some(&"") {
            parts.pop();
        }
        parts.into_iter().map(str::to_string).collect::<Vec<_>>()
    };
    let (parts1, parts2) = (java_split(s1), java_split(s2));
    if parts1.len() == parts2.len() && parts1.len() > 1 {
        parts1
            .iter()
            .zip(&parts2)
            .filter(|(a, b)| a == b)
            .map(|(a, _)| len(a))
            .sum()
    } else {
        0
    }
}

/// `maxEditDistance`.
fn max_edit_distance(normalized_candidate: &str, normalized_word: &str) -> i32 {
    let total_length = len(normalized_word);
    let correct_length = total_length - number_of_correct_chars(normalized_candidate, normalized_word);
    let first_char_wrong = first_character_distances(normalized_candidate, normalized_word);
    if correct_length <= 7 {
        return (2.0 - first_char_wrong) as i32;
    }
    (2.0 + 0.25 * (correct_length - 7) as f64 - 0.6 * first_char_wrong as f64) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn java_hash_code() {
        // "hello".hashCode() in Java
        assert_eq!(java_hash("hello"), 99162322);
        assert_eq!(java_hash("nueva york"), "nueva york".encode_utf16().fold(0i32, |h, c| h
            .wrapping_mul(31)
            .wrapping_add(c as i32)));
    }

    #[test]
    fn distances() {
        assert_eq!(levenshtein(&['a', 'b', 'c'], &['a', 'c']), 1);
        assert_eq!(distance("nueva york", "nueva yorck"), 1);
        assert_eq!(distance("abc", "bca"), 1);
        assert_eq!(remove_diacritics("Dvořák Ñandú"), "Dvorak Nandu");
    }
}
