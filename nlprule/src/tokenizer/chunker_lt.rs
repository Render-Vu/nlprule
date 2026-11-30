//! `MultiWordChunker` of LanguageTool 6.8, line by line, as `SpanishHybridDisambiguator` uses it: readings for
//! expressions of several tokens from a list (`multiwords.txt`, `spelling_global.txt`), with casing variants, all the
//! matches (also nested or overlapping), `<TAG>`/`</TAG>` markers on the first and last tokens, and
//! `removePreviousTags`, which leaves the tokens of a multiword with its reading only.

use crate::types::*;
use lazy_static::lazy_static;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

const MAX_TOKENS_IN_MULTIWORD: usize = 20;
/// `MultiWordChunker.tagForNotAddingTags`.
const TAG_FOR_NOT_ADDING_TAGS: &str = "_NONE_";

lazy_static! {
    static ref GERMAN_LINE_EXPANDER: regex::Regex = regex::Regex::new("^.*/[ESN]+$").unwrap();
    static ref CAMEL_CASE: regex::Regex = regex::Regex::new("^[a-z]+[A-Z][A-Za-z]+$").unwrap();
}

/// A list and the settings of a `MultiWordChunker` (stored in the tokenizer binary; the maps are built on load).
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ChunkerList {
    /// The text of the list file.
    pub(crate) text: String,
    pub(crate) allow_first_capitalized: bool,
    pub(crate) allow_all_uppercase: bool,
    /// The tag of every entry (the lines are only the expression).
    pub(crate) default_tag: Option<String>,
    /// `setRemovePreviousTags(true)`.
    pub(crate) remove_previous_tags: bool,
}

/// A reading of the chunker: a tag (`<TAG>` opening, `</TAG>` closing or a plain one) and the multiword as lemma.
#[derive(Clone, Debug, PartialEq)]
struct Marker {
    tag: String,
    lemma: String,
}

/// A built `MultiWordChunker`, in FST maps and flat buffers (few allocations: the lists have ~100 000 keys).
#[derive(Clone, Default)]
pub struct Chunker {
    /// First token (or first char for keys without spaces) -> the longest number of tokens (or chars).
    start_space: fst::Map<Vec<u8>>,
    start_no_space: fst::Map<Vec<u8>>,
    /// Key -> `tag index << 32 | original index`.
    full_space: fst::Map<Vec<u8>>,
    full_no_space: fst::Map<Vec<u8>>,
    tags: Vec<String>,
    /// The originals (the lemmas), one after the other, and where each ends.
    originals: String,
    original_ends: Vec<u32>,
    remove_previous_tags: bool,
}

/// The maps while building (`HashMap.put` semantics: the last value of a key wins).
#[derive(Default)]
struct Building {
    start_space: HashMap<String, usize>,
    start_no_space: HashMap<String, usize>,
    full_space: HashMap<String, u64>,
    full_no_space: HashMap<String, u64>,
}

fn to_fst(map: HashMap<String, u64>) -> fst::Map<Vec<u8>> {
    let mut pairs: Vec<(String, u64)> = map.into_iter().collect();
    pairs.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    fst::Map::from_iter(pairs).expect("sorted unique keys")
}

/// `StringTools.uppercaseFirstChar`.
fn uppercase_first(s: &str) -> String {
    crate::utils::apply_to_first(s, |c| c.to_uppercase().collect())
}

/// `String.split(regex)`: without trailing empty strings.
fn java_split<'a>(text: &'a str, separator: &regex::Regex) -> Vec<&'a str> {
    let mut parts: Vec<&str> = separator.split(text).collect();
    while parts.last() == Some(&"") {
        parts.pop();
    }
    parts
}

impl Chunker {
    /// `fillMaps` with `loadWords` (`allowTitlecase` is false for Spanish and not supported).
    pub fn new(list: &ChunkerList) -> Self {
        let mut separator = regex::Regex::new("\t").unwrap();
        let mut lines = Vec::new();
        for line in list.text.lines() {
            let line = line.trim();
            if let Some(regex) = line.strip_prefix("#separatorRegExp=") {
                if let Ok(regex) = regex::Regex::new(regex) {
                    separator = regex;
                }
            }
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let line = line.split('#').next().unwrap_or_default().trim();
            if GERMAN_LINE_EXPANDER.is_match(line) {
                let mut parts = line.split('/');
                let base = parts.next().unwrap_or_default().trim();
                let flags = parts.next().unwrap_or_default();
                lines.push((base.to_string(), separator.clone()));
                for (flag, suffix) in [('E', "e"), ('S', "s"), ('N', "n")] {
                    if flags.contains(flag) {
                        lines.push((format!("{}{}", base, suffix), separator.clone()));
                    }
                }
            } else {
                lines.push((line.to_string(), separator.clone()));
            }
        }

        let mut building = Building::default();
        let mut tags: Vec<String> = Vec::new();
        let mut originals = String::new();
        let mut original_ends: Vec<u32> = Vec::new();
        for (line, separator) in lines {
            let parts = java_split(&line, &separator);
            let (original, tag) = match (&list.default_tag, parts.as_slice()) {
                (Some(tag), [original]) => (original.to_string(), tag.clone()),
                (None, [original, tag]) => (original.to_string(), tag.to_string()),
                // an invalid line is an exception in Java
                _ => continue,
            };
            let contains_space = original.find(' ').map_or(false, |i| i > 0);
            let tag_index = match tags.iter().position(|x| *x == tag) {
                Some(i) => i,
                None => {
                    tags.push(tag.clone());
                    tags.len() - 1
                }
            } as u64;
            originals.push_str(&original);
            original_ends.push(originals.len() as u32);
            let value = tag_index << 32 | (original_ends.len() - 1) as u64;
            let mut variants = vec![original.clone()];
            {
                let map = if contains_space {
                    &building.full_space
                } else {
                    &building.full_no_space
                };
                if list.allow_all_uppercase && !CAMEL_CASE.is_match(&original) {
                    let upper = original.to_uppercase();
                    if !map.contains_key(&upper) && original != upper {
                        variants.push(upper);
                    }
                }
                if list.allow_first_capitalized {
                    let first = uppercase_first(&original);
                    if !map.contains_key(&first) && original != first {
                        variants.push(first);
                    }
                }
            }
            for variant in variants {
                if !contains_space {
                    let first: String = variant.chars().next().map(String::from).unwrap_or_default();
                    let length = variant.encode_utf16().count();
                    let entry = building.start_no_space.entry(first).or_insert(length);
                    *entry = (*entry).max(length);
                    building.full_no_space.insert(variant, value);
                } else {
                    let tokens: Vec<&str> = variant.split(' ').collect();
                    let entry = building
                        .start_space
                        .entry(tokens[0].to_string())
                        .or_insert(tokens.len());
                    *entry = (*entry).max(tokens.len());
                    building.full_space.insert(variant.clone(), value);
                }
            }
        }
        let widen = |map: HashMap<String, usize>| -> HashMap<String, u64> {
            map.into_iter().map(|(k, v)| (k, v as u64)).collect()
        };
        originals.shrink_to_fit();
        original_ends.shrink_to_fit();
        Chunker {
            start_space: to_fst(widen(building.start_space)),
            start_no_space: to_fst(widen(building.start_no_space)),
            full_space: to_fst(building.full_space),
            full_no_space: to_fst(building.full_no_space),
            tags,
            originals,
            original_ends,
            remove_previous_tags: list.remove_previous_tags,
        }
    }

    /// The tag and lemma of a value of the full maps.
    fn entry(&self, value: u64) -> (&str, &str) {
        let index = (value & 0xffff_ffff) as usize;
        let start = if index == 0 { 0 } else { self.original_ends[index - 1] as usize };
        let end = self.original_ends[index] as usize;
        (&self.tags[(value >> 32) as usize], &self.originals[start..end])
    }
}

/// The readings of the tokens during the chunkers: those of the tagger plus the markers.
struct Readings<'t> {
    markers: Vec<Vec<Marker>>,
    /// Tokens whose readings were replaced by one of a multiword (`removePreviousTags`).
    replaced: Vec<Option<Marker>>,
    texts: Vec<&'t str>,
    space_before: Vec<bool>,
    unknown: Vec<bool>,
}

impl Readings<'_> {
    fn has_marker(&self, i: usize, tag: &str, lemma: &str) -> bool {
        self.markers[i].iter().any(|x| x.tag == tag && x.lemma == lemma)
    }
}

/// `MultiWordChunker.isLowPriorityTag` (CA, ES).
fn is_low_priority_tag(tag: &str) -> bool {
    tag == "NPCN000"
}

/// `getNextPosTag`: the tokens after the first of a noun multiword get the adjective tag (ES, PT, CA).
fn next_pos_tag(tag: &str) -> String {
    if tag.starts_with("NC") && tag.len() >= 4 {
        format!("AQ0{}0", &tag[2..4])
    } else {
        tag.to_string()
    }
}

impl Chunker {
    /// `disambiguate`: adds the markers (and the readings of one-token entries) of this list.
    fn apply(&self, r: &mut Readings) {
        let n = r.texts.len();
        for i in 0..n {
            if r.texts[i].is_empty() {
                continue;
            }
            // the token and the following ones without whitespace
            let mut tok = r.texts[i].to_string();
            let mut k = i + 1;
            while k < n && !r.space_before[k] {
                tok.push_str(r.texts[k]);
                k += 1;
            }
            if let Some(len) = self.start_space.get(&tok).map(|x| x as usize) {
                let mut key = String::new();
                let mut len_counter = 0;
                let mut j = i;
                // LanguageTool counts the whitespace tokens too
                let mut counted = 0;
                while j < n && counted < MAX_TOKENS_IN_MULTIWORD {
                    if j > i && r.space_before[j] {
                        key.push(' ');
                        len_counter += 1;
                        counted += 1;
                        if len_counter == len {
                            break;
                        }
                    }
                    key.push_str(r.texts[j]);
                    if let Some((tag, lemma)) = self.full_space.get(&key).map(|x| self.entry(x)) {
                        if tag != TAG_FOR_NOT_ADDING_TAGS {
                            if j == i {
                                r.markers[i].push(Marker {
                                    tag: tag.to_string(),
                                    lemma: lemma.to_string(),
                                });
                            } else {
                                r.markers[i].push(Marker {
                                    tag: format!("<{}>", tag),
                                    lemma: lemma.to_string(),
                                });
                                r.markers[j].push(Marker {
                                    tag: format!("</{}>", tag),
                                    lemma: lemma.to_string(),
                                });
                            }
                        }
                    }
                    j += 1;
                    counted += 1;
                }
            }
            let first: String = r.texts[i].chars().next().map(String::from).unwrap_or_default();
            if self.start_no_space.contains_key(&first) {
                let mut key = String::new();
                let mut j = i;
                while j < n && (j == i || !r.space_before[j]) && j - i < MAX_TOKENS_IN_MULTIWORD {
                    key.push_str(r.texts[j]);
                    if let Some((tag, lemma)) = self.full_no_space.get(&key).map(|x| self.entry(x)) {
                        if tag != TAG_FOR_NOT_ADDING_TAGS {
                            if i == j {
                                if !is_low_priority_tag(tag) || r.unknown[i] {
                                    r.markers[i].push(Marker {
                                        tag: tag.to_string(),
                                        lemma: lemma.to_string(),
                                    });
                                }
                            } else {
                                r.markers[i].push(Marker {
                                    tag: format!("<{}>", tag),
                                    lemma: lemma.to_string(),
                                });
                                r.markers[j].push(Marker {
                                    tag: format!("</{}>", tag),
                                    lemma: lemma.to_string(),
                                });
                            }
                        }
                    }
                    j += 1;
                }
            }
        }
        if self.remove_previous_tags {
            remove_previous_tags(r);
        }
    }
}

/// `getMultiWordAnalyzedToken`: the opening marker of the token whose closing one is farthest (ties: the later one,
/// as Java's `isLowPriorityTag(cleanTag)`, whose `cleanTag` drops one char too many, is always false).
fn multiword_marker(r: &Readings, i: usize) -> Option<Marker> {
    let mut selected = None;
    let mut max_distance = 0;
    for m in r.markers[i].iter().filter(|x| x.tag.starts_with('<') && !x.tag.starts_with("</")) {
        let closing = format!("</{}", &m.tag[1..]);
        let mut distance = 1;
        while i + distance < r.texts.len() {
            if r.has_marker(i + distance, &closing, &m.lemma) {
                if distance >= max_distance {
                    max_distance = distance;
                    selected = Some(m.clone());
                }
                break;
            }
            distance += 1;
        }
    }
    selected
}

/// `removePreviousTags`.
fn remove_previous_tags(r: &mut Readings) {
    let mut pos_tag = String::new();
    let mut lemma = String::new();
    let mut next_pos_tag_ = String::new();
    for i in 0..r.texts.len() {
        if r.texts[i].is_empty() {
            continue;
        }
        if !next_pos_tag_.is_empty() {
            let new = Marker {
                tag: next_pos_tag_.clone(),
                lemma: lemma.clone(),
            };
            if r.has_marker(i, &format!("</{}>", pos_tag), &lemma) {
                next_pos_tag_.clear();
                lemma.clear();
            }
            r.replaced[i] = Some(new);
            r.markers[i].clear();
        } else if let Some(m) = multiword_marker(r, i) {
            pos_tag = m.tag[1..m.tag.len() - 1].to_string();
            lemma = m.lemma.clone();
            if r.has_marker(i, &format!("</{}>", pos_tag), &lemma) {
                // only one token: the first markers with the tags go, the reading is added
                let closing = format!("</{}>", pos_tag);
                let opening = format!("<{}>", pos_tag);
                if let Some(k) = r.markers[i].iter().position(|x| x.tag == closing) {
                    r.markers[i].remove(k);
                }
                if let Some(k) = r.markers[i].iter().position(|x| x.tag == opening) {
                    r.markers[i].remove(k);
                }
                r.markers[i].push(Marker {
                    tag: pos_tag.clone(),
                    lemma: lemma.clone(),
                });
                next_pos_tag_.clear();
                lemma.clear();
            } else {
                r.replaced[i] = Some(Marker {
                    tag: pos_tag.clone(),
                    lemma: lemma.clone(),
                });
                r.markers[i].clear();
                next_pos_tag_ = next_pos_tag(&pos_tag);
            }
        }
    }
}

/// Applies the chunkers in order to the sentence: the tokens of a multiword get its reading (only it, with
/// `removePreviousTags`); the markers left (without `removePreviousTags` after them) become readings too, as in
/// LanguageTool.
pub fn apply<'t>(chunkers: &[Chunker], sentence: &mut IncompleteSentence<'t>) {
    let tagger = sentence.tagger();
    let texts: Vec<String> = sentence
        .iter()
        .map(|x| x.word().text().as_str().to_string())
        .collect();
    let mut r = Readings {
        markers: vec![Vec::new(); texts.len()],
        replaced: vec![None; texts.len()],
        texts: texts.iter().map(String::as_str).collect(),
        space_before: sentence.iter().map(|x| x.has_space_before()).collect(),
        unknown: sentence.iter().map(|x| x.word().tags().is_empty()).collect(),
    };
    for chunker in chunkers {
        chunker.apply(&mut r);
    }
    for (i, token) in sentence.iter_mut().enumerate() {
        let to_data = |m: &Marker| WordData::new(tagger.id_word(m.lemma.clone().into()), tagger.id_tag(leak_tag(&m.tag)));
        if let Some(m) = &r.replaced[i] {
            let mut data = to_data(m);
            data.freeze();
            token.word_mut().clear();
            token.word_mut().push(data);
        }
        // TODO: markers without their pair stay as readings `<TAG>` in LanguageTool; the tag store has no such tags
        for m in r.markers[i].iter().filter(|x| !x.tag.starts_with('<')) {
            let mut data = to_data(m);
            data.freeze();
            token.word_mut().push(data);
        }
    }
}

/// The tag store gives `PosId`s for `&str` with the lifetime of the text: the tags of the lists are few and
/// permanent, so they are interned once.
fn leak_tag(tag: &str) -> &'static str {
    lazy_static! {
        static ref TAGS: std::sync::Mutex<HashMap<String, &'static str>> = Default::default();
    }
    let mut tags = TAGS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(x) = tags.get(tag) {
        return x;
    }
    let leaked: &'static str = Box::leak(tag.to_string().into_boxed_str());
    tags.insert(tag.to_string(), leaked);
    leaked
}
