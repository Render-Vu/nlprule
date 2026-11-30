//! `findSimilarWords` of morfologik's `Speller` (2.1.9), which LanguageTool's `FindSuggestionsFilter` uses: K.
//! Oflazer's search for the words of a dictionary within an edit distance, with the replacement pairs of the
//! dictionary (`fsa.dict.speller.replacement-pairs`). A line-by-line port of `findReplacementCandidates`,
//! `findRepl`, `ed`, `cuted`, `matchAnyToOne`, `matchAnyToTwo`, `getAllReplacements` and `HMatrix`, over the FST
//! of the tagger instead of morfologik's FSA, so that the candidates and their order are the same.

use super::REPLACEMENT_PAIRS;
use crate::{complete::Frequencies, tokenizer::tag::Tagger};
use fst::raw::{Fst, Node, Output};
use std::collections::{HashMap, HashSet};

const MAX_WORD_LENGTH: usize = 120;
const UPPER_SEARCH_LIMIT: usize = 15;
const MIN_WORD_LENGTH: usize = 4;
const MAX_RECURSION_LEVEL: usize = 6;
const FREQ_RANGES: i32 = 26;

/// The cut-off edit distance matrix of Oflazer's algorithm (`HMatrix`): a band around the diagonal.
struct HMatrix {
    p: Vec<i32>,
    row_length: i32,
    edit_distance: i32,
}

impl HMatrix {
    fn new(distance: i32, max_length: usize) -> Self {
        let row_length = max_length as i32 + 2;
        let column_height = 2 * distance + 3;
        let size = (row_length * column_height) as usize;
        let mut p = vec![0; size];
        for i in 0..(row_length - distance - 1) as usize {
            p[i] = distance + 1;
            p[size - i - 1] = distance + 1;
        }
        for j in 0..(2 * distance + 1) {
            p[(j * row_length) as usize] = distance + 1 - j;
            let index = ((j + distance + 1) * row_length + j) as usize;
            p[index.min(size - 1)] = j;
        }
        HMatrix {
            p,
            row_length,
            edit_distance: distance,
        }
    }

    fn index(&self, i: i32, j: i32) -> usize {
        ((j - i + self.edit_distance + 1) * self.row_length + j) as usize
    }

    fn get(&self, i: i32, j: i32) -> i32 {
        self.p[self.index(i, j)]
    }

    fn set(&mut self, i: i32, j: i32, value: i32) {
        let index = self.index(i, j);
        self.p[index] = value;
    }
}

/// The replacement pairs split as morfologik does (`createReplacementsMaps`): by the length of the replacement.
struct Replacements {
    /// Replacement of one char -> the texts it replaces.
    any_to_one: HashMap<char, Vec<Vec<char>>>,
    /// Replacement of two chars -> the texts it replaces.
    any_to_two: HashMap<(char, char), Vec<Vec<char>>>,
    /// The others (longer replacements): text -> its replacements, in the order of the pairs.
    the_rest: Vec<(Vec<char>, Vec<Vec<char>>)>,
}

impl Replacements {
    fn new() -> Self {
        let mut any_to_one: HashMap<char, Vec<Vec<char>>> = HashMap::new();
        let mut any_to_two: HashMap<(char, char), Vec<Vec<char>>> = HashMap::new();
        let mut the_rest: Vec<(Vec<char>, Vec<Vec<char>>)> = Vec::new();
        for (from, to) in REPLACEMENT_PAIRS {
            let from: Vec<char> = from.chars().collect();
            let to: Vec<char> = to.chars().collect();
            match to.len() {
                1 => any_to_one.entry(to[0]).or_default().push(from),
                2 => any_to_two.entry((to[0], to[1])).or_default().push(from),
                _ => match the_rest.iter_mut().find(|(key, _)| *key == from) {
                    Some((_, reps)) => reps.push(to),
                    None => the_rest.push((from, vec![to])),
                },
            }
        }
        Replacements {
            any_to_one,
            any_to_two,
            the_rest,
        }
    }
}

/// `fsa.dict.speller.equivalent-chars` of `es-ES.info`.
fn are_equivalent(x: char, y: char) -> bool {
    matches!(
        (x, y),
        ('b', 'v') | ('v', 'b') | ('y', 'i') | ('i', 'y') | ('g', 'j') | ('j', 'g')
    )
}

/// The first char of the NFD decomposition: the letter without its diacritic.
fn base(c: char) -> char {
    match c {
        'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ó' | 'ò' | 'ô' | 'ö' | 'õ' => 'o',
        'ú' | 'ù' | 'û' | 'ü' => 'u',
        'ý' | 'ÿ' => 'y',
        'ñ' => 'n',
        'ç' => 'c',
        'Á' | 'À' | 'Â' | 'Ä' | 'Ã' | 'Å' => 'A',
        'É' | 'È' | 'Ê' | 'Ë' => 'E',
        'Í' | 'Ì' | 'Î' | 'Ï' => 'I',
        'Ó' | 'Ò' | 'Ô' | 'Ö' | 'Õ' => 'O',
        'Ú' | 'Ù' | 'Û' | 'Ü' => 'U',
        'Ý' => 'Y',
        'Ñ' => 'N',
        'Ç' => 'C',
        c => c,
    }
}

fn lower(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

/// `areEqual` with `ignore-diacritics` and `convert-case` (both true in `es-ES.info`).
fn are_equal(x: char, y: char) -> bool {
    if x == y || are_equivalent(x, y) {
        return true;
    }
    let (xn, yn) = (base(x), base(y));
    if xn == yn {
        return true;
    }
    if xn.is_alphabetic() && xn.is_lowercase() != yn.is_lowercase() {
        return lower(xn) == lower(yn);
    }
    xn == yn
}

/// `indexOf(text, from)` over chars (a negative `from` is 0).
fn index_of(text: &[char], pattern: &[char], from: i32) -> Option<usize> {
    let from = from.max(0) as usize;
    if pattern.is_empty() || from > text.len() {
        return None;
    }
    (from..=text.len().saturating_sub(pattern.len()))
        .find(|&i| i + pattern.len() <= text.len() && text[i..i + pattern.len()] == *pattern)
}

struct Search<'a> {
    tagger: &'a Tagger,
    fst: &'a Fst<Vec<u8>>,
    replacements: &'a Replacements,
    h: HMatrix,
    word: Vec<char>,
    word_len: i32,
    effect: i32,
    candidate: Vec<char>,
    bytes: Vec<u8>,
    candidates: Vec<(String, i32)>,
}

impl<'a> Search<'a> {
    fn w(&self, i: i32) -> char {
        self.word.get(i as usize).copied().unwrap_or('\0')
    }

    fn c(&self, i: i32) -> char {
        self.candidate.get(i as usize).copied().unwrap_or('\0')
    }

    fn add(&mut self, cand_index: i32, distance: i32) {
        let text: String = self.candidate[..=cand_index as usize].iter().collect();
        self.candidates.push((text, distance));
    }

    fn is_end_of_candidate(&self, is_final: bool, word_index: i32) -> bool {
        is_final && (self.word_len - 1 - word_index).abs() <= self.effect
    }

    fn ed(&mut self, i: i32, j: i32, word_index: i32, cand_index: i32) -> i32 {
        let result = if are_equal(self.w(word_index), self.c(cand_index)) {
            self.h.get(i, j)
        } else if word_index > 0
            && cand_index > 0
            && self.w(word_index) == self.c(cand_index - 1)
            && self.w(word_index - 1) == self.c(cand_index)
        {
            let a = self.h.get(i - 1, j - 1);
            let b = self.h.get(i + 1, j);
            let c = self.h.get(i, j + 1);
            1 + a.min(b).min(c)
        } else {
            let a = self.h.get(i, j);
            let b = self.h.get(i + 1, j);
            let c = self.h.get(i, j + 1);
            1 + a.min(b).min(c)
        };
        self.h.set(i + 1, j + 1, result);
        result
    }

    fn cuted(&mut self, depth: i32, word_index: i32, cand_index: i32) -> i32 {
        let l = 0.max(depth - self.effect);
        let u = (self.word_len - 1 - (word_index - depth)).min(depth + self.effect);
        let mut min_ed = self.effect + 1;
        let mut wi = word_index + l - depth;
        for i in l..=u {
            let d = self.ed(i, depth, wi, cand_index);
            if d < min_ed {
                min_ed = d;
            }
            wi += 1;
        }
        min_ed
    }

    fn match_any_to_one(&self, word_index: i32, cand_index: i32) -> i32 {
        if let Some(reps) = self.replacements.any_to_one.get(&self.c(cand_index)) {
            for rep in reps {
                let mut i = 0;
                while i < rep.len()
                    && word_index + (i as i32) < self.word_len
                    && rep[i] == self.w(word_index + i as i32)
                {
                    i += 1;
                }
                if i == rep.len() {
                    return i as i32;
                }
            }
        }
        0
    }

    fn match_any_to_two(&self, word_index: i32, cand_index: i32) -> i32 {
        if cand_index > 0 && (cand_index as usize) < self.candidate.len() && word_index > 0 {
            let two = (self.c(cand_index - 1), self.c(cand_index));
            if let Some(reps) = self.replacements.any_to_two.get(&two) {
                for rep in reps {
                    if rep.len() == 2
                        && word_index < self.word_len
                        && self.c(cand_index - 1) == self.w(word_index - 1)
                        && self.c(cand_index) == self.w(word_index)
                    {
                        return 0;
                    }
                    let mut i = 0;
                    while i < rep.len()
                        && word_index - 1 + (i as i32) < self.word_len
                        && rep[i] == self.w(word_index - 1 + i as i32)
                    {
                        i += 1;
                    }
                    if i == rep.len() {
                        return i as i32;
                    }
                }
            }
        }
        0
    }

    /// `findRepl`: `char_start` is where the current (possibly incomplete) char starts in `bytes`.
    fn find_repl(
        &mut self,
        depth: i32,
        node: Node<'a>,
        output: Output,
        char_start: usize,
        word_index: i32,
        cand_index: i32,
    ) {
        for transition in node.transitions() {
            let next = self.fst.node(transition.addr);
            let output = output.cat(transition.out);
            self.bytes.push(transition.inp);
            let decoded = std::str::from_utf8(&self.bytes[char_start..]).map(|s| s.chars().next());
            match decoded {
                Ok(Some(c)) => {
                    let new_start = self.bytes.len();
                    self.candidate[cand_index as usize] = c;
                    // the candidate ends here: a known form (the arc before the separator in morfologik)
                    let is_final = next.is_final()
                        && self.tagger.is_form_id(output.cat(next.final_output()).value());
                    let not_terminal = next.len() > 0;

                    let length = self.match_any_to_two(word_index, cand_index);
                    if length > 0 {
                        if self.is_end_of_candidate(is_final, word_index) {
                            let mut dist = self.h.get(depth - 1, depth - 1);
                            if dist <= self.effect {
                                let extra = (self.word_len - 1 - (word_index + length - 2)).abs();
                                if extra > 0 {
                                    dist += extra;
                                }
                                if dist <= self.effect {
                                    self.add(cand_index, dist);
                                }
                            }
                        }
                        if not_terminal {
                            let x = self.h.get(depth, depth);
                            let diagonal = self.h.get(depth - 1, depth - 1);
                            self.h.set(depth, depth, diagonal);
                            self.find_repl(
                                0.max(depth),
                                next,
                                output,
                                new_start,
                                word_index + length - 1,
                                cand_index + 1,
                            );
                            self.h.set(depth, depth, x);
                        }
                    }
                    let length = self.match_any_to_one(word_index, cand_index);
                    if length > 0 {
                        if self.is_end_of_candidate(is_final, word_index) {
                            let mut dist = self.h.get(depth, depth);
                            if dist <= self.effect {
                                let extra = (self.word_len - 1 - (word_index + length - 1)).abs();
                                if extra > 0 {
                                    dist += extra;
                                }
                                if dist <= self.effect {
                                    self.add(cand_index, dist);
                                }
                            }
                        }
                        if not_terminal {
                            self.find_repl(
                                depth,
                                next,
                                output,
                                new_start,
                                word_index + length,
                                cand_index + 1,
                            );
                        }
                    }
                    // general
                    if self.cuted(depth, word_index, cand_index) <= self.effect {
                        if self.is_end_of_candidate(is_final, word_index) {
                            let dist = self.ed(
                                self.word_len - 1 - (word_index - depth),
                                depth,
                                self.word_len - 1,
                                cand_index,
                            );
                            if dist <= self.effect {
                                self.add(cand_index, dist);
                            }
                        }
                        if not_terminal {
                            self.find_repl(
                                depth + 1,
                                next,
                                output,
                                new_start,
                                word_index + 1,
                                cand_index + 1,
                            );
                        }
                    }
                }
                // the char continues in the next byte (depth is not incremented)
                Err(e) if e.error_len().is_none() => {
                    if next.len() > 0 {
                        self.find_repl(depth, next, output, char_start, word_index, cand_index);
                    }
                }
                _ => {}
            }
            self.bytes.pop();
        }
    }
}

/// `getAllReplacements`: the word with each combination of the longer replacement pairs, the word itself first.
fn all_replacements(
    replacements: &Replacements,
    text: &[char],
    from_index: i32,
    level: usize,
) -> Vec<Vec<char>> {
    let mut replaced = Vec::new();
    if level > MAX_RECURSION_LEVEL {
        replaced.push(text.to_vec());
        return replaced;
    }
    let mut index = MAX_WORD_LENGTH;
    let mut key: &[char] = &[];
    let mut found = false;
    for (aux_key, _) in &replacements.the_rest {
        if let Some(aux_index) = index_of(text, aux_key, from_index) {
            if aux_index < index || (aux_index == index && aux_key.len() >= key.len()) {
                index = aux_index;
                key = aux_key;
            }
        }
    }
    if index < MAX_WORD_LENGTH {
        let reps = &replacements
            .the_rest
            .iter()
            .find(|(k, _)| k.as_slice() == key)
            .expect("the key is a pair")
            .1;
        for rep in reps {
            if !found {
                replaced.extend(all_replacements(
                    replacements,
                    text,
                    (index + key.len()) as i32,
                    level + 1,
                ));
                found = true;
            }
            // avoid unnecessary replacements
            let ind = index_of(text, rep, from_index - rep.len() as i32 + 1);
            if rep.len() > key.len()
                && ind.map_or(false, |ind| {
                    ind == index || ind as i32 == index as i32 - rep.len() as i32 + 1
                })
            {
                continue;
            }
            let mut variant = text[..index].to_vec();
            variant.extend_from_slice(rep);
            variant.extend_from_slice(&text[index + key.len()..]);
            replaced.extend(all_replacements(
                replacements,
                &variant,
                (index + rep.len()) as i32,
                level + 1,
            ));
        }
    }
    if !found {
        replaced.push(text.to_vec());
    }
    replaced
}

/// The frequency class of a word (0, the rarest, to 25), from [Frequencies] (`2^class`).
/// morfologik takes the class of the form as written: the `=form` lines of the frequencies, or else the class of
/// the lowercase word.
fn frequency_class(frequencies: Option<&Frequencies>, word: &str) -> i32 {
    let count = frequencies.map_or(0, |f| {
        f.get_exact(word)
            .unwrap_or_else(|| f.get(&word.to_lowercase()))
    });
    if count == 0 {
        0
    } else {
        (63 - count.leading_zeros() as i32).min(FREQ_RANGES - 1)
    }
}

/// `findSimilarWords(word)` with edit distance 1: the known forms similar to `word` (also if it is known), without
/// it, best first.
pub(super) fn similar_words(
    tagger: &Tagger,
    frequencies: Option<&Frequencies>,
    word: &str,
) -> Vec<String> {
    const EDIT_DISTANCE: i32 = 1;
    let replacements = Replacements::new();
    let in_dictionary = |x: &str| tagger.is_known_form(x);
    let chars: Vec<char> = word.chars().collect();
    let mut candidates: Vec<(String, i32)> = Vec::new();

    if !chars.is_empty() && chars.len() < MAX_WORD_LENGTH {
        let mut words_to_check: Vec<Vec<char>> = Vec::new();
        if !replacements.the_rest.is_empty() && chars.len() > 1 {
            for checked in all_replacements(&replacements, &chars, 0, 0) {
                let text: String = checked.iter().collect();
                if in_dictionary(&text) {
                    candidates.push((text, 0));
                } else {
                    let lower_word = text.to_lowercase();
                    let upper_word = text.to_uppercase();
                    if in_dictionary(&lower_word) {
                        candidates.push((lower_word.clone(), 0));
                    }
                    if in_dictionary(&upper_word) {
                        candidates.push((upper_word, 0));
                    }
                    if lower_word.chars().count() > 1 {
                        let mut first_upper: String =
                            lower_word.chars().next().unwrap().to_uppercase().collect();
                        first_upper.extend(lower_word.chars().skip(1));
                        if in_dictionary(&first_upper) {
                            candidates.push((first_upper, 0));
                        }
                    }
                }
                words_to_check.push(checked);
            }
        } else {
            words_to_check.push(chars.clone());
        }

        let fst = tagger.word_fst().as_fst();
        let mut search = Search {
            tagger,
            fst,
            replacements: &replacements,
            h: HMatrix::new(EDIT_DISTANCE, MAX_WORD_LENGTH),
            word: Vec::new(),
            word_len: 0,
            effect: 0,
            candidate: Vec::new(),
            bytes: Vec::new(),
            candidates: Vec::new(),
        };
        let mut i = 1;
        for checked in words_to_check {
            i += 1;
            if i > UPPER_SEARCH_LIMIT {
                break;
            }
            if checked.len() < MIN_WORD_LENGTH && i > 2 {
                break;
            }
            search.word_len = checked.len() as i32;
            search.word = checked;
            search.candidate = vec!['\0'; MAX_WORD_LENGTH];
            search.effect = if search.word_len <= EDIT_DISTANCE {
                search.word_len - 1
            } else {
                EDIT_DISTANCE
            };
            search.bytes.clear();
            search.find_repl(0, fst.root(), Output::zero(), 0, 0, 0);
        }
        candidates.extend(search.candidates);
    }

    // `CandidateData`: distance, then frequency; the sort is stable
    let mut scored: Vec<(String, i32)> = candidates
        .into_iter()
        .map(|(text, distance)| {
            let score = distance * FREQ_RANGES + FREQ_RANGES - frequency_class(frequencies, &text) - 1;
            (text, score)
        })
        .collect();
    scored.sort_by_key(|(_, score)| *score);

    let mut seen = HashSet::new();
    scored
        .into_iter()
        .map(|(text, _)| text)
        .filter(|text| seen.insert(text.clone()) && text != word)
        .collect()
}
