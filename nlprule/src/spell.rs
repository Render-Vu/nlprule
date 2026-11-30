//! Spell checking with the tagger dictionary.
//!
//! Follows LanguageTool's `MorfologikSpanishSpellerRule`, which uses the same dictionary (`es-ES.dict`) and the
//! speller settings of its `es-ES.info`:
//! - a word is misspelled if no case variant of it is a known form (`convert-case`), it is not in the list of
//!   accepted words (`spelling.txt`) and not ignored (`ignore.txt`); words in `prohibit.txt` are always misspelled;
//! - suggestions are the known forms within edit distance 1, or 2 if there are none. Case, diacritics
//!   (`ignore-diacritics`) and the equivalent letters b/v, y/i, g/j (`equivalent-chars`) do not count; swapping
//!   two adjacent letters counts as one edit if they are identical ("camion" -> "camino", not "caminó"). A word
//!   with one replacement pair (`replacement-pairs`, e.g. ll/y, x/cc) applied is a suggestion without cost if it is
//!   a known form ("llendo" -> "yendo"). Suggestions are ranked by distance, then by frequency (if [Frequencies]
//!   are given), then alphabetically; of two candidates differing only in case, the one with the case of the word
//!   is kept. These rules reproduce the suggestions of LanguageTool for most words checked.
//!
//! A [PersonalDictionary] adds the user's words: they are correct (even if prohibited) and can be suggested, and
//! it can change while the speller is in use.

use crate::{complete::Frequencies, tokenizer::tag::Tagger};
use fst::raw::{Node, Output};

mod multitoken;
mod oflazer;
use std::{
    collections::{HashMap, HashSet},
    io::{self, BufRead},
    sync::{Arc, PoisonError, RwLock},
};

/// The maximum number of suggestions.
const MAX_SUGGESTIONS: usize = 20;

/// Words shorter than this (in chars) get no suggestions at edit distance 2.
const MIN_LENGTH_DISTANCE_2: usize = 4;

/// `fsa.dict.speller.replacement-pairs` of LanguageTool's `es-ES.info`.
const REPLACEMENT_PAIRS: &[(&str, &str)] = &[
    ("ás", "az"),
    ("az", "ás"),
    ("cc", "x"),
    ("és", "ez"),
    ("ez", "és"),
    ("güe", "hue"),
    ("güi", "hui"),
    ("hue", "güe"),
    ("hui", "güi"),
    ("ís", "iz"),
    ("ío", "ido"),
    ("ke", "que"),
    ("ki", "qui"),
    ("ll", "y"),
    ("mb", "nv"),
    ("nv", "mb"),
    ("seci", "cesi"),
    ("x", "cc"),
    ("y", "ll"),
    ("o", "ue"),
    ("ge", "gue"),
    ("gi", "gui"),
    ("si", "ci"),
    ("ci", "si"),
    ("se", "ce"),
    ("ce", "se"),
];

/// The char used to compare letters: lowercase, without diacritics, and one of each pair of equivalent letters
/// (`fsa.dict.speller.equivalent-chars`: b v, y i, g j).
fn canonical(c: char) -> char {
    let c = c.to_lowercase().next().unwrap_or(c);
    match c {
        'á' | 'à' | 'â' | 'ä' | 'ã' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' | 'y' => 'i',
        'ó' | 'ò' | 'ô' | 'ö' | 'õ' => 'o',
        'ú' | 'ù' | 'û' | 'ü' => 'u',
        'ñ' => 'n',
        'ç' => 'c',
        'v' => 'b',
        'j' => 'g',
        c => c,
    }
}

/// Whether the token is a word which can be spell checked: letters, possibly joined by hyphens or apostrophes.
fn is_checkable(word: &str) -> bool {
    word.chars().any(char::is_alphabetic)
        && word
            .chars()
            .all(|c| c.is_alphabetic() || matches!(c, '-' | '\'' | '’' | '·'))
}

fn is_capitalized(word: &str) -> bool {
    let mut chars = word.chars();
    chars.next().map_or(false, char::is_uppercase) && chars.all(|c| !c.is_uppercase())
}

fn is_all_uppercase(word: &str) -> bool {
    word.chars().any(char::is_alphabetic) && word.chars().all(|c| !c.is_lowercase())
}

fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// Reads a word list: one word per line, `#` starts a comment, the words of multiword entries are read one by
/// one. The header of aspell personal dictionaries (`personal_ws-1.1 es 12`) is skipped.
pub fn read_words<R: BufRead>(reader: R) -> io::Result<HashSet<String>> {
    let mut words = HashSet::new();
    for (i, line) in reader.lines().enumerate() {
        let line = line?;
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || (i == 0 && line.starts_with("personal_ws-"))
        {
            continue;
        }
        // multiword entries accept each of their words
        words.extend(line.split_whitespace().map(str::to_string));
    }
    Ok(words)
}

#[derive(Default)]
struct PersonalWords {
    words: HashSet<String>,
    /// The words in uppercase, which are accepted too.
    upper: HashSet<String>,
}

/// The user's words for a [Speller]. Cloning it gives a handle to the same words, so they can be changed (e.g.
/// reloaded from a file) while the speller is in use.
///
/// A word in lowercase accepts the word in any case ("nlprule": "Nlprule", "NLPRULE", "NlpRule"); one with
/// uppercase letters only as written and in uppercase ("GitHub": "GITHUB", not "github").
#[derive(Default, Clone)]
pub struct PersonalDictionary {
    inner: Arc<RwLock<PersonalWords>>,
}

impl std::fmt::Debug for PersonalDictionary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PersonalDictionary")
            .field("words", &self.len())
            .finish()
    }
}

impl PersonalDictionary {
    /// An empty dictionary.
    pub fn new() -> Self {
        PersonalDictionary::default()
    }

    /// Replaces the words of the dictionary.
    pub fn set_words<I: IntoIterator<Item = String>>(&self, words: I) {
        let words: HashSet<String> = words.into_iter().collect();
        let upper = words.iter().map(|word| word.to_uppercase()).collect();
        // the sets are always valid, also after a panic of another thread
        *self.inner.write().unwrap_or_else(PoisonError::into_inner) =
            PersonalWords { words, upper };
    }

    /// The number of words.
    pub fn len(&self) -> usize {
        self.read().words.len()
    }

    /// Whether the dictionary has no words.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The words, sorted.
    pub fn words(&self) -> Vec<String> {
        let mut words: Vec<String> = self.read().words.iter().cloned().collect();
        words.sort();
        words
    }

    /// Whether the word is accepted, see the [type documentation](Self).
    pub fn contains(&self, word: &str) -> bool {
        let inner = self.read();
        if inner.words.is_empty() {
            return false;
        }
        inner.words.contains(word)
            || inner.words.contains(&word.to_lowercase())
            || (is_all_uppercase(word) && inner.upper.contains(word))
    }

    fn read(&self) -> std::sync::RwLockReadGuard<'_, PersonalWords> {
        self.inner.read().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A spell checker over the dictionary of a [Tagger], see the [module documentation](self).
#[derive(Default, Clone)]
pub struct Speller {
    accepted: HashSet<String>,
    prohibited: HashSet<String>,
    ignored: HashSet<String>,
    personal: PersonalDictionary,
    frequencies: Option<Arc<Frequencies>>,
    multitoken: Option<Arc<multitoken::Multitoken>>,
}

impl std::fmt::Debug for Speller {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Speller")
            .field("accepted", &self.accepted.len())
            .field("prohibited", &self.prohibited.len())
            .field("ignored", &self.ignored.len())
            .field("personal", &self.personal.len())
            .field("frequencies", &self.frequencies.as_ref().map(|f| f.len()))
            .field("multitoken", &self.multitoken.as_ref().map(|m| m.len()))
            .finish()
    }
}

impl Speller {
    /// A speller accepting the forms of the tagger dictionary.
    pub fn new() -> Self {
        Speller::default()
    }

    /// Adds words which are correct and can be suggested (LanguageTool's `spelling.txt`): one per line,
    /// `#` starts a comment.
    pub fn with_accepted<R: BufRead>(mut self, reader: R) -> io::Result<Self> {
        self.accepted.extend(read_words(reader)?);
        Ok(self)
    }

    /// Adds words which are misspelled even if they are in the dictionary (LanguageTool's `prohibit.txt`).
    pub fn with_prohibited<R: BufRead>(mut self, reader: R) -> io::Result<Self> {
        self.prohibited.extend(read_words(reader)?);
        Ok(self)
    }

    /// Adds words which are never reported nor suggested (LanguageTool's `ignore.txt`).
    pub fn with_ignored<R: BufRead>(mut self, reader: R) -> io::Result<Self> {
        self.ignored.extend(read_words(reader)?);
        Ok(self)
    }

    /// Uses the words of the given dictionary: they are correct and can be suggested. The speller sees later
    /// changes of the dictionary.
    pub fn with_personal(mut self, dictionary: PersonalDictionary) -> Self {
        self.personal = dictionary;
        self
    }

    /// Adds the list of the multitoken speller (`es_multitoken.txt`, see `build/multitoken_list.py`): expressions of
    /// several tokens for [Speller::multitoken_suggestions].
    pub fn with_multitoken<R: BufRead>(mut self, reader: R) -> io::Result<Self> {
        self.multitoken = Some(Arc::new(multitoken::Multitoken::from_reader(reader)?));
        Ok(self)
    }

    /// Suggestions for a misspelled expression of several tokens (usually a proper noun: "Nueva Yorck" -> "Nueva
    /// York"), as `SpanishMultitokenSpeller` of LanguageTool (`MultitokenSpellerFilter`). Empty without the list.
    pub fn multitoken_suggestions(&self, tagger: &Tagger, text: &str) -> Vec<String> {
        self.multitoken
            .as_ref()
            .map_or_else(Vec::new, |m| m.suggestions(self, tagger, text))
    }

    /// Uses the given frequencies to rank suggestions.
    pub fn with_frequencies(mut self, frequencies: Arc<Frequencies>) -> Self {
        self.frequencies = Some(frequencies);
        self
    }

    fn is_known(&self, tagger: &Tagger, word: &str) -> bool {
        (tagger.is_known_form(word) || self.accepted.contains(word))
            && !self.prohibited.contains(word)
    }

    /// Whether the word is known in one of its case variants (`convert-case`): as written, in lowercase if it is
    /// capitalized or uppercase, and capitalized if it is uppercase.
    fn is_known_any_case(&self, tagger: &Tagger, word: &str) -> bool {
        if self.is_known(tagger, word) {
            return true;
        }
        if is_capitalized(word) || is_all_uppercase(word) {
            let lower = word.to_lowercase();
            if self.is_known(tagger, &lower) {
                return true;
            }
            if is_all_uppercase(word) && self.is_known(tagger, &capitalize(&lower)) {
                return true;
            }
        }
        false
    }

    /// Whether the word is in the prohibited words (`prohibit.txt`), as written or in lowercase.
    pub fn is_prohibited(&self, word: &str) -> bool {
        self.prohibited.contains(word) || self.prohibited.contains(&word.to_lowercase())
    }

    /// Whether the word is misspelled. Tokens which are not words (numbers, punctuation, URLs) never are.
    pub fn is_misspelled(&self, tagger: &Tagger, word: &str) -> bool {
        if !is_checkable(word) {
            return false;
        }
        let lower = word.to_lowercase();
        if self.ignored.contains(word) || self.ignored.contains(&lower) {
            return false;
        }
        // the user's words win over prohibit.txt
        if self.personal.contains(word) {
            return false;
        }
        if self.prohibited.contains(word) || self.prohibited.contains(&lower) {
            return true;
        }
        if self.is_known_any_case(tagger, word) {
            return false;
        }
        // compounds like "físico-químico" are correct if all their parts are
        if word.contains('-') {
            let mut parts = word.split('-').filter(|part| !part.is_empty()).peekable();
            if parts.peek().is_some()
                && parts.all(|part| {
                    self.is_known_any_case(tagger, part) || self.personal.contains(part)
                })
            {
                return false;
            }
        }
        true
    }

    /// Suggestions for a misspelled word, best first, in the case of the word.
    pub fn suggest(&self, tagger: &Tagger, word: &str) -> Vec<String> {
        let lower = word.to_lowercase();
        let mut found: HashMap<String, u8> = HashMap::new();

        self.search(tagger, &lower, 1, &mut found);
        for variant in replacement_variants(&lower) {
            self.search(tagger, &variant, 0, &mut found);
        }
        if found.is_empty() && lower.chars().count() >= MIN_LENGTH_DISTANCE_2 {
            self.search(tagger, &lower, 2, &mut found);
        }

        let frequency = |candidate: &str| {
            self.frequencies
                .as_ref()
                .map_or(0, |freq| freq.get(&candidate.to_lowercase()))
        };
        let mut candidates: Vec<(String, u8, u64)> = found
            .into_iter()
            .filter(|(candidate, _)| {
                !self.prohibited.contains(candidate) && !self.ignored.contains(candidate)
            })
            .map(|(candidate, distance)| {
                let freq = frequency(&candidate);
                (candidate, distance, freq)
            })
            .collect();
        candidates.sort_by(|a, b| a.1.cmp(&b.1).then(b.2.cmp(&a.2)).then(a.0.cmp(&b.0)));

        // "aura" and "Aura" share their frequency: keep only the variant with the case of the word
        let lower_word = !word.chars().any(char::is_uppercase);
        let has_lowercase_twin: HashSet<String> = candidates
            .iter()
            .filter(|(c, _, _)| !c.chars().any(char::is_uppercase))
            .map(|(c, _, _)| c.clone())
            .collect();
        candidates.retain(|(c, _, _)| {
            !(lower_word
                && c.chars().any(char::is_uppercase)
                && has_lowercase_twin.contains(&c.to_lowercase()))
        });

        let mut suggestions: Vec<String> = Vec::new();
        for (candidate, _, _) in candidates {
            let suggestion = apply_case(word, &candidate);
            if suggestion != word && !suggestions.contains(&suggestion) {
                suggestions.push(suggestion);
            }
            if suggestions.len() == MAX_SUGGESTIONS {
                break;
            }
        }
        suggestions
    }

    /// Words of the tagger dictionary similar to `word`, as `findSimilarWords` of morfologik's `Speller` (which
    /// LanguageTool's `FindSuggestionsFilter` uses, with `es-ES.dict` and edit distance 1; see [oflazer]): the known
    /// forms within one edit, with the replacement pairs, also if the word itself is known, but not the word. Only
    /// the dictionary: no accepted, personal or prohibited words. Ranked by distance, then frequency (if given).
    pub fn similar_words(&self, tagger: &Tagger, word: &str) -> Vec<String> {
        oflazer::similar_words(tagger, self.frequencies.as_deref(), word)
    }

    /// Adds the known forms within `max` edits of `word` to `found`, with their distance: of the tagger dictionary,
    /// the accepted words and the personal dictionary.
    fn search(&self, tagger: &Tagger, word: &str, max: u8, found: &mut HashMap<String, u8>) {
        self.search_dictionary(tagger, word, max, found);
        let input: Vec<Letter> = word.chars().map(Letter::new).collect();
        let mut add = |candidate: &str, distance: u8| {
            let entry = found.entry(candidate.to_string()).or_insert(distance);
            *entry = (*entry).min(distance);
        };
        let personal = self.personal.read();
        for accepted in self.accepted.iter().chain(&personal.words) {
            let candidate: Vec<Letter> = accepted.chars().map(Letter::new).collect();
            if let Some(distance) = edit_distance(&input, &candidate, max) {
                add(accepted, distance);
            }
        }
    }

    /// Adds the forms of the tagger dictionary within `max` edits of `word` to `found`, with their distance.
    fn search_dictionary(
        &self,
        tagger: &Tagger,
        word: &str,
        max: u8,
        found: &mut HashMap<String, u8>,
    ) {
        let input: Vec<Letter> = word.chars().map(Letter::new).collect();
        let mut add = |candidate: &str, distance: u8| {
            let entry = found.entry(candidate.to_string()).or_insert(distance);
            *entry = (*entry).min(distance);
        };

        let fst = tagger.word_fst().as_fst();
        let mut search = Search {
            tagger,
            fst,
            input: &input,
            max,
            bytes: Vec::new(),
            rows: vec![(0..=input.len()).map(|i| i.min(255) as u8).collect()],
            letters: Vec::new(),
        };
        search.walk(fst.root(), Output::zero(), 0, &mut add);
    }
}

/// The word with one replacement pair applied, for each pair and position.
fn replacement_variants(word: &str) -> Vec<String> {
    let mut variants = Vec::new();
    for (from, to) in REPLACEMENT_PAIRS {
        for (i, _) in word.match_indices(from) {
            variants.push(format!("{}{}{}", &word[..i], to, &word[i + from.len()..]));
        }
    }
    variants
}

/// Applies the case of the misspelled `word` to the suggestion: all uppercase stays all uppercase, a capitalized
/// word gets a capitalized suggestion. Suggestions with uppercase letters (proper nouns) keep their case otherwise.
fn apply_case(word: &str, candidate: &str) -> String {
    if is_all_uppercase(word) && word.chars().filter(|c| c.is_alphabetic()).count() > 1 {
        candidate.to_uppercase()
    } else if candidate.chars().any(char::is_uppercase) {
        candidate.to_string()
    } else if is_capitalized(word) {
        capitalize(candidate)
    } else {
        candidate.to_string()
    }
}

/// A char as the speller compares it: by its [canonical] form for matches and substitutions, by its lowercase form
/// for transpositions.
#[derive(Clone, Copy)]
struct Letter {
    canonical: char,
    lower: char,
}

impl Letter {
    fn new(c: char) -> Self {
        Letter {
            canonical: canonical(c),
            lower: c.to_lowercase().next().unwrap_or(c),
        }
    }
}

/// The next row of the edit distance matrix of `input` against a word, given the row of the previous char of the
/// word, the row and letter before that (for transpositions) and the new letter `c`.
fn next_row(input: &[Letter], prev: &[u8], prev2: Option<(&[u8], Letter)>, c: Letter) -> Vec<u8> {
    let mut row = Vec::with_capacity(prev.len());
    row.push(prev[0].saturating_add(1));
    for i in 1..prev.len() {
        let cost = if input[i - 1].canonical == c.canonical {
            0
        } else {
            1
        };
        let mut value = prev[i]
            .saturating_add(1)
            .min(row[i - 1].saturating_add(1))
            .min(prev[i - 1].saturating_add(cost));
        if let Some((prev2, prev_c)) = prev2 {
            if i > 1 && input[i - 1].lower == prev_c.lower && input[i - 2].lower == c.lower {
                value = value.min(prev2[i - 2].saturating_add(1));
            }
        }
        row.push(value);
    }
    row
}

/// The edit distance of two words if it is at most `max`.
fn edit_distance(a: &[Letter], b: &[Letter], max: u8) -> Option<u8> {
    let mut rows: Vec<Vec<u8>> = vec![(0..=a.len()).map(|i| i.min(255) as u8).collect()];
    for (j, &c) in b.iter().enumerate() {
        let prev2 = if j > 0 {
            Some((rows[j - 1].as_slice(), b[j - 1]))
        } else {
            None
        };
        let row = next_row(a, &rows[j], prev2, c);
        if row.iter().min().map_or(true, |&m| m > max) {
            return None;
        }
        rows.push(row);
    }
    let distance = *rows.last()?.last()?;
    if distance <= max {
        Some(distance)
    } else {
        None
    }
}

/// A depth-first search over the FST, keeping one row of the edit distance matrix per char of the current path
/// and pruning paths whose distance can only exceed `max`.
struct Search<'a> {
    tagger: &'a Tagger,
    fst: &'a fst::raw::Fst<Vec<u8>>,
    input: &'a [Letter],
    max: u8,
    /// The bytes of the current path.
    bytes: Vec<u8>,
    /// The rows of the matrix: one for the empty prefix and one per char of the path.
    rows: Vec<Vec<u8>>,
    /// The letters of the path.
    letters: Vec<Letter>,
}

impl<'a> Search<'a> {
    /// `char_start` is the index in `bytes` where the current (possibly incomplete) char starts.
    fn walk(
        &mut self,
        node: Node<'a>,
        output: Output,
        char_start: usize,
        add: &mut impl FnMut(&str, u8),
    ) {
        for transition in node.transitions() {
            let next = self.fst.node(transition.addr);
            let output = output.cat(transition.out);
            self.bytes.push(transition.inp);

            match std::str::from_utf8(&self.bytes[char_start..]) {
                Ok(s) => {
                    let c = Letter::new(s.chars().next().expect("one complete char"));
                    let depth = self.letters.len();
                    let prev2 = if depth > 0 {
                        Some((self.rows[depth - 1].as_slice(), self.letters[depth - 1]))
                    } else {
                        None
                    };
                    let row = next_row(self.input, &self.rows[depth], prev2, c);

                    if row.iter().min().map_or(false, |&m| m <= self.max) {
                        let distance = *row.last().expect("rows are not empty");
                        if next.is_final()
                            && distance <= self.max
                            && self
                                .tagger
                                .is_form_id(output.cat(next.final_output()).value())
                        {
                            add(
                                std::str::from_utf8(&self.bytes).expect("FST keys are utf-8"),
                                distance,
                            );
                        }

                        self.rows.push(row);
                        self.letters.push(c);
                        let char_start = self.bytes.len();
                        self.walk(next, output, char_start, add);
                        self.rows.pop();
                        self.letters.pop();
                    }
                }
                // the char continues in the next byte
                Err(e) if e.error_len().is_none() => self.walk(next, output, char_start, add),
                Err(_) => {}
            }

            self.bytes.pop();
        }
    }
}
