//! Synonyms and antonyms from a thesaurus in the MyThes format of LibreOffice (`th_es_v2.dat`), inflected
//! like the word they replace.
//!
//! The thesaurus lists lemmas without their part of speech: under "correr" come "andar", "huir", "hazaña"...
//! [Thesaurus::lookup] starts from a disambiguated token instead ("corrieron", `correr VMIS3P0`): it looks up
//! the lemma of each reading and synthesizes every synonym with the tag of the reading ("anduvieron",
//! "huyeron"). Synonyms without a form for that tag are dropped, which also drops the other parts of speech
//! ("hazaña"). Besides:
//!
//! - gender and number which the word leaves open ("grande", `AQ0CS0`) are taken from the context, with the
//!   agreement rules of the completer ([crate::complete::context]): "una casa grande" -> "gigantesca";
//! - nouns may change gender ("banco" -> "banqueta"), which [Synonym::other_gender] flags;
//! - pronominal verbs get the clitic of their person ("vino" -> "se presentó", "corrimos" -> "nos
//!   apresuramos"), unless the word comes right after it ("se fue" -> "marchó");
//! - in a verb phrase the verb is inflected ("parió" -> "dio a luz");
//! - the case of the word is kept ("Corrieron" -> "Anduvieron").
//!
//! The thesaurus marks antonyms with the note `(Antónimo)`; they are returned apart from the synonyms.

use crate::{
    complete::context::{self, Expectation},
    tokenizer::tag::Tagger,
    types::{Sentence, Token},
};
use serde::Serialize;
use std::{
    collections::HashMap,
    fs::File,
    io::{self, Read},
    path::Path,
};

const NO_NOTE: u32 = u32::MAX;

#[derive(Debug, Clone, Copy)]
struct Item {
    /// Index in `strings`.
    term: u32,
    /// Index in `strings`, or [NO_NOTE].
    note: u32,
    antonym: bool,
}

#[derive(Debug, Clone, Copy)]
struct Entry {
    /// Index in `spans`.
    head: u32,
    /// Range in `senses`.
    senses: (u32, u32),
}

/// A thesaurus: for each entry (a lemma), its senses, each a list of synonyms. See the
/// [module documentation](self).
///
/// Everything is in a few flat vectors (~5 MB for Spanish): with a small allocation per term, the
/// memory freed after loading stays fragmented in the heap and the process keeps three times as much.
#[derive(Debug, Default)]
pub struct Thesaurus {
    /// The terms, notes and entries, each once, one after the other.
    strings: String,
    /// String id -> range in `strings`.
    spans: Vec<(u32, u32)>,
    /// Sorted by head.
    entries: Vec<Entry>,
    /// Sense -> range in `items`.
    senses: Vec<(u32, u32)>,
    items: Vec<Item>,
}

/// A term of an entry of the thesaurus, as listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Term<'a> {
    /// The synonym: "andar", "dar a luz".
    pub text: &'a str,
    /// The notes after the term ("fig.", "NoRAE", "p. us."), without the antonym mark.
    pub note: Option<&'a str>,
    /// Whether the thesaurus marks the term as an antonym.
    pub antonym: bool,
}

/// A synonym (or antonym) ready to replace a word.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Synonym {
    /// What to write instead of the word: "anduvieron", "se presentó", "dio a luz".
    pub form: String,
    /// The term of the thesaurus: "andar", "presentarse", "dar a luz".
    pub lemma: String,
    /// The tag of the synthesized form; none for terms used as they are listed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pos: Option<String>,
    /// The notes of the thesaurus ("fig.", "NoRAE", "p. us.").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Whether the synonym is a noun of the other gender ("banco" -> "banqueta"): the determiners and
    /// adjectives which agree with the word have to change too.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub other_gender: bool,
}

/// The synonyms of one reading of a word.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Synonyms {
    /// The lemma of the reading, the entry of the thesaurus.
    pub lemma: String,
    /// The tag of the reading; empty if the word was looked up without one.
    pub pos: String,
    /// The synonyms which fit, grouped by sense as in the thesaurus; senses without any are left out.
    pub senses: Vec<Vec<Synonym>>,
    /// The antonyms which fit.
    pub antonyms: Vec<Synonym>,
}

impl Synonyms {
    /// Whether no synonym nor antonym fits.
    pub fn is_empty(&self) -> bool {
        self.senses.is_empty() && self.antonyms.is_empty()
    }
}

impl Thesaurus {
    /// Reads a thesaurus in the MyThes format: a first line with the encoding (`UTF-8` or `ISO8859-1`),
    /// then entries `term|n` followed by `n` lines `(part of speech)|synonym|synonym|...`.
    pub fn from_reader<R: Read>(reader: R) -> io::Result<Self> {
        Self::from_readers(std::iter::once(reader))
    }

    /// Reads several thesauri into one; the senses of an entry in several are joined.
    pub fn from_readers<R: Read>(readers: impl IntoIterator<Item = R>) -> io::Result<Self> {
        let mut builder = Builder::default();
        for mut reader in readers {
            let mut bytes = Vec::new();
            reader.read_to_end(&mut bytes)?;
            builder.add(&decode(bytes)?);
        }
        Ok(builder.finish())
    }

    /// Reads a thesaurus from a file, see [Thesaurus::from_reader].
    pub fn from_path<P: AsRef<Path>>(path: P) -> io::Result<Self> {
        Self::from_reader(File::open(path)?)
    }

    /// The number of entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether there are no entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn str(&self, id: u32) -> &str {
        let (start, end) = self.spans[id as usize];
        &self.strings[start as usize..end as usize]
    }

    fn find(&self, word: &str) -> Option<(u32, u32)> {
        let search = |word: &str| {
            self.entries
                .binary_search_by(|entry| self.str(entry.head).cmp(word))
                .ok()
                .map(|i| self.entries[i].senses)
        };
        search(word).or_else(|| search(&word.to_lowercase()))
    }

    fn term(&self, item: &Item) -> Term<'_> {
        Term {
            text: self.str(item.term),
            note: (item.note != NO_NOTE).then(|| self.str(item.note)),
            antonym: item.antonym,
        }
    }

    /// The senses of the entry for `word` (as given, else in lowercase) as the thesaurus lists them.
    pub fn entry(&self, word: &str) -> Option<Vec<Vec<Term<'_>>>> {
        let (start, end) = self.find(word)?;
        Some(
            self.senses[start as usize..end as usize]
                .iter()
                .map(|&(start, end)| {
                    self.items[start as usize..end as usize]
                        .iter()
                        .map(|item| self.term(item))
                        .collect()
                })
                .collect(),
        )
    }

    /// The synonyms of the token at `index` of a disambiguated sentence, one [Synonyms] per reading
    /// whose lemma has an entry (with any synonym which fits), inflected like the token. See the
    /// [module documentation](self).
    ///
    /// Words without a reading which can be inflected but with an entry of their own get its terms as
    /// they are listed.
    pub fn lookup(&self, sentence: &Sentence, index: usize) -> Vec<Synonyms> {
        let tokens = sentence.tokens();
        let token = match tokens.get(index) {
            Some(token) => token,
            None => return Vec::new(),
        };
        let word = token.word().text().as_str();
        let context = Context::new(tokens, index);

        let mut readings: Vec<(&str, &str)> = Vec::new();
        for data in token.word().tags().iter() {
            let reading = (data.lemma().as_str(), data.pos().as_str());
            if context::is_eagles_tag(reading.1) && !readings.contains(&reading) {
                readings.push(reading);
            }
        }
        // the readings which fit the words before first ("estaban contentas": the adjective)
        readings.sort_by_key(|(_, pos)| std::cmp::Reverse(context.expectation.weight(&[*pos])));

        let mut out = Vec::new();
        let mut found = false;
        for (lemma, pos) in readings {
            if let Some(range) = self.find(lemma) {
                found = true;
                let inflect = |term: &str| inflect(sentence.tagger(), term, pos, word, &context);
                out.push(self.collect(range, lemma, pos, word, inflect));
            }
        }
        if !found {
            if let Some(range) = self.find(word) {
                let as_listed = |term: &str| Some(Inflected::as_listed(term));
                out.push(self.collect(range, &word.to_lowercase(), "", word, as_listed));
            }
        }

        out.retain(|synonyms| !synonyms.is_empty());
        out
    }

    fn collect(
        &self,
        (start, end): (u32, u32),
        lemma: &str,
        pos: &str,
        word: &str,
        inflect: impl Fn(&str) -> Option<Inflected>,
    ) -> Synonyms {
        let mut senses = Vec::new();
        let mut antonyms: Vec<Synonym> = Vec::new();
        let lower = word.to_lowercase();

        for &(start, end) in &self.senses[start as usize..end as usize] {
            let mut sense: Vec<Synonym> = Vec::new();
            for item in &self.items[start as usize..end as usize] {
                let term = self.term(item);
                if term.text == lemma {
                    continue;
                }
                if let Some(inflected) = inflect(term.text) {
                    // "percatar(se)" under "percatar" for "me percaté"
                    if inflected.form.to_lowercase() == lower {
                        continue;
                    }
                    let synonym = Synonym {
                        form: match_case(word, &inflected.form),
                        lemma: term.text.to_string(),
                        pos: inflected.pos,
                        note: term.note.map(str::to_string),
                        other_gender: inflected.other_gender,
                    };
                    let list = if term.antonym {
                        &mut antonyms
                    } else {
                        &mut sense
                    };
                    if !list.iter().any(|s| s.form == synonym.form) {
                        list.push(synonym);
                    }
                }
            }
            if !sense.is_empty() {
                senses.push(sense);
            }
        }

        Synonyms {
            lemma: lemma.to_string(),
            pos: pos.to_string(),
            senses,
            antonyms,
        }
    }
}

#[derive(Default)]
struct Builder {
    thesaurus: Thesaurus,
    ids: HashMap<Box<str>, u32>,
}

impl Builder {
    fn intern(&mut self, s: &str) -> u32 {
        if let Some(id) = self.ids.get(s) {
            return *id;
        }
        let t = &mut self.thesaurus;
        let id = t.spans.len() as u32;
        let start = t.strings.len() as u32;
        t.strings.push_str(s);
        t.spans.push((start, t.strings.len() as u32));
        self.ids.insert(s.into(), id);
        id
    }

    fn add(&mut self, text: &str) {
        let mut lines = text.lines().skip(1); // the encoding
        while let Some(line) = lines.next() {
            let (head, count) = match line.rsplit_once('|') {
                Some((head, count)) => match count.trim().parse::<usize>() {
                    Ok(count) => (head.trim(), count),
                    Err(_) => continue,
                },
                None => continue,
            };
            let first = self.thesaurus.senses.len() as u32;
            for line in lines.by_ref().take(count) {
                // the first field is the part of speech, "-" for most senses
                let start = self.thesaurus.items.len() as u32;
                for term in line.split('|').skip(1) {
                    if let Some(item) = self.parse_term(term) {
                        self.thesaurus.items.push(item);
                    }
                }
                let end = self.thesaurus.items.len() as u32;
                if end > start {
                    self.thesaurus.senses.push((start, end));
                }
            }
            let end = self.thesaurus.senses.len() as u32;
            if !head.is_empty() && end > first {
                let head = self.intern(head);
                self.thesaurus.entries.push(Entry {
                    head,
                    senses: (first, end),
                });
            }
        }
    }

    /// "simposia (NoRAE)", "gastador (Antónimo)", "percatar(se)", "dar a luz".
    fn parse_term(&mut self, raw: &str) -> Option<Item> {
        let mut term = raw.trim().to_string();
        if let Some(verb) = term.strip_suffix("(se)") {
            term = format!("{}se", verb.trim_end());
        }

        let mut notes = Vec::new();
        let mut antonym = false;
        while term.ends_with(')') {
            let open = match term.rfind('(') {
                Some(open) => open,
                None => break,
            };
            let note = term[open + 1..term.len() - 1].trim().to_string();
            term = term[..open].trim_end().to_string();
            if is_antonym_note(&note) {
                antonym = true;
            } else if !note.is_empty() {
                notes.push(note);
            }
        }
        if term.is_empty() {
            return None;
        }

        notes.reverse();
        let note = if notes.is_empty() {
            NO_NOTE
        } else {
            self.intern(&notes.join(", "))
        };
        Some(Item {
            term: self.intern(&term),
            note,
            antonym,
        })
    }

    /// Sorts the entries by head and joins the senses of repeated ones.
    fn finish(self) -> Thesaurus {
        let mut t = self.thesaurus;
        let mut entries = std::mem::take(&mut t.entries);
        entries.sort_by(|a, b| t.str(a.head).cmp(t.str(b.head)));

        let mut senses = Vec::with_capacity(t.senses.len());
        for entry in entries {
            let start = senses.len() as u32;
            senses.extend_from_slice(&t.senses[entry.senses.0 as usize..entry.senses.1 as usize]);
            let end = senses.len() as u32;
            match t.entries.last_mut() {
                Some(last) if last.head == entry.head => last.senses.1 = end,
                _ => t.entries.push(Entry {
                    head: entry.head,
                    senses: (start, end),
                }),
            }
        }
        t.senses = senses;

        t.strings.shrink_to_fit();
        t.spans.shrink_to_fit();
        t.entries.shrink_to_fit();
        t.items.shrink_to_fit();
        t
    }
}

/// "Antónimo", also as LibreOffice's Spanish file has it (a replacement character in Latin-1, "Antï¿½nimo").
fn is_antonym_note(note: &str) -> bool {
    let note = note.to_lowercase();
    note.starts_with("ant") && note.ends_with("nimo")
}

fn decode(bytes: Vec<u8>) -> io::Result<String> {
    let end = bytes
        .iter()
        .position(|b| *b == b'\n')
        .unwrap_or(bytes.len());
    let header = String::from_utf8_lossy(&bytes[..end])
        .trim()
        .trim_start_matches('\u{feff}')
        .to_uppercase()
        .replace('-', "")
        .replace('_', "");

    if header == "UTF8" {
        Ok(String::from_utf8(bytes)
            .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()))
    } else if header.starts_with("ISO8859") || header == "LATIN1" {
        // Latin-1: each byte is the code point
        Ok(bytes.iter().map(|&b| b as char).collect())
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("unsupported thesaurus encoding: {}", header),
        ))
    }
}

/// What the sentence says about the word.
struct Context {
    /// What the words before expect (as for completion).
    expectation: Expectation,
    /// The genders of the next word if it is a noun or a determiner.
    next_genders: Vec<char>,
    /// The word before, in lowercase.
    previous: Option<String>,
}

fn is_word(token: &&Token) -> bool {
    token
        .word()
        .text()
        .as_str()
        .chars()
        .any(char::is_alphanumeric)
}

impl Context {
    fn new(tokens: &[Token], index: usize) -> Self {
        let left: Vec<(&str, Vec<&str>)> = tokens[..index]
            .iter()
            .map(|token| {
                let tags = token.word().tags().iter().map(|d| d.pos().as_str());
                (token.word().text().as_str(), tags.collect())
            })
            .collect();

        let next_genders = tokens[index + 1..]
            .iter()
            .find(is_word)
            .map(|token| {
                token
                    .word()
                    .tags()
                    .iter()
                    .filter_map(|data| {
                        let tag: Vec<char> = data.pos().as_str().chars().collect();
                        let gender = match tag.as_slice() {
                            ['N', 'C', gender, ..] => *gender,
                            ['D', _, _, gender, ..] => *gender,
                            _ => return None,
                        };
                        "MF".contains(gender).then(|| gender)
                    })
                    .collect()
            })
            .unwrap_or_default();

        let previous = tokens[..index]
            .iter()
            .rev()
            .find(is_word)
            .map(|token| token.word().text().as_str().to_lowercase());

        Context {
            expectation: context::infer(&left),
            next_genders,
            previous,
        }
    }
}

struct Inflected {
    form: String,
    pos: Option<String>,
    other_gender: bool,
}

impl Inflected {
    fn as_listed(term: &str) -> Self {
        Inflected {
            form: term.to_string(),
            pos: None,
            other_gender: false,
        }
    }
}

/// `term` (a lemma of the thesaurus) in the form of `word`, a reading with tag `pos`.
fn inflect(
    tagger: &Tagger,
    term: &str,
    pos: &str,
    word: &str,
    context: &Context,
) -> Option<Inflected> {
    let verb = pos.starts_with('V');
    match term.split_once(' ') {
        // "dar a luz": the verb is inflected
        Some((head, rest)) if verb => {
            let mut inflected = inflect_verb(tagger, head, pos, word, context)?;
            inflected.form = format!("{} {}", inflected.form, rest);
            Some(inflected)
        }
        // other phrases are listed in their base form
        Some(_) => is_base_form(pos).then(|| Inflected::as_listed(term)),
        None if verb => inflect_verb(tagger, term, pos, word, context),
        None => synthesize(tagger, term, pos, word, context),
    }
}

fn inflect_verb(
    tagger: &Tagger,
    term: &str,
    pos: &str,
    word: &str,
    context: &Context,
) -> Option<Inflected> {
    if let Some(inflected) = synthesize(tagger, term, pos, word, context) {
        return Some(inflected);
    }

    // a pronominal verb ("apresurarse"): the verb with the clitic of its person
    let verb = term.strip_suffix("se")?;
    let mut inflected = synthesize(tagger, verb, pos, word, context)?;
    let tag: Vec<char> = pos.chars().collect();
    match tag.get(2) {
        Some('N') => inflected.form.push_str("se"),
        Some('I') | Some('S') => {
            let clitic = match (tag.get(4), tag.get(5)) {
                (Some('1'), Some('S')) => "me",
                (Some('2'), Some('S')) => "te",
                (Some('1'), Some('P')) => "nos",
                (Some('2'), Some('P')) => "os",
                _ => "se",
            };
            if context.previous.as_deref() != Some(clitic) {
                inflected.form = format!("{} {}", clitic, inflected.form);
            }
        }
        // gerund, participle, imperative: the clitic goes after the verb and may move the accent
        _ => return None,
    }
    Some(inflected)
}

/// The form of `lemma` whose tag fits `pos` best.
fn synthesize(
    tagger: &Tagger,
    lemma: &str,
    pos: &str,
    word: &str,
    context: &Context,
) -> Option<Inflected> {
    let mut tags: Vec<String> = Vec::new();
    let forms = tagger.synthesize(lemma, |tag| {
        let fits = compatible(tag, pos);
        if fits {
            tags.push(tag.to_string());
        }
        fits
    });
    if forms.is_empty() {
        return None;
    }

    // the first of the best
    let best = tags
        .iter()
        .rev()
        .max_by_key(|tag| rank(tag, pos, context))?
        .clone();
    let forms = if tags.len() == 1 {
        forms
    } else {
        tagger.synthesize(lemma, |tag| tag == best)
    };
    // variants with the same tag ("fuera", "fuese"): the one which ends like the word
    let word = word.to_lowercase();
    let form = forms
        .iter()
        .rev()
        .max_by_key(|form| common_suffix(&word, form))?;

    Some(Inflected {
        form: form.to_string(),
        other_gender: changes_gender(&best, pos),
        pos: Some(best),
    })
}

/// The positions of gender and number in an EAGLES tag.
fn agreement(pos: &str) -> (Option<usize>, Option<usize>) {
    let mut chars = pos.chars();
    match (chars.next(), chars.nth(1)) {
        (Some('N'), _) => (Some(2), Some(3)),
        (Some('A'), _) | (Some('D'), _) | (Some('P'), _) => (Some(3), Some(4)),
        // participle: V M P 0 0 number gender
        (Some('V'), Some('P')) => (Some(6), Some(5)),
        _ => (None, None),
    }
}

/// Whether a form with tag `tag` can replace a word with tag `pos`: the same tag, except for the type
/// (main or auxiliary verb, common or proper noun, ...), the gender of nouns, and gender and number which
/// either leaves open (common gender, invariable number).
fn compatible(tag: &str, pos: &str) -> bool {
    let tag: Vec<char> = tag.chars().collect();
    let (gender, number) = agreement(pos);
    let pos: Vec<char> = pos.chars().collect();
    if tag.len() != pos.len() || tag.first() != pos.first() {
        return false;
    }

    let free: &[usize] = match pos[0] {
        // the type and whether it is a participle used as adjective
        'A' => &[1, 5],
        'N' | 'V' | 'R' => &[1],
        _ => &[],
    };
    tag.iter().zip(&pos).enumerate().all(|(i, (&t, &p))| {
        if free.contains(&i) {
            true
        } else if Some(i) == gender {
            pos[0] == 'N' || t == p || "C0".contains(p) || "C0".contains(t)
        } else if Some(i) == number {
            t == p || "N0".contains(p) || "N0".contains(t)
        } else {
            t == p
        }
    })
}

/// Whether a noun with tag `tag` has another gender than the word with tag `pos`.
fn changes_gender(tag: &str, pos: &str) -> bool {
    match (pos.chars().next(), agreement(pos).0) {
        (Some('N'), Some(i)) => match (tag.chars().nth(i), pos.chars().nth(i)) {
            (Some(t), Some(p)) => "MF".contains(t) && "MF".contains(p) && t != p,
            _ => false,
        },
        _ => false,
    }
}

/// Higher is better: the same gender for nouns, what the words before expect, the gender of the next
/// noun, the very tag of the word, masculine (the unmarked gender).
fn rank(tag: &str, pos: &str, context: &Context) -> (bool, u8, bool, bool, bool) {
    let gender = agreement(pos).0.and_then(|i| tag.chars().nth(i));
    (
        !changes_gender(tag, pos),
        context.expectation.weight(&[tag]),
        gender.map_or(false, |g| context.next_genders.contains(&g)),
        tag == pos,
        gender.map_or(true, |g| "MC0".contains(g)),
    )
}

/// Whether a phrase as the thesaurus lists it (singular, masculine) fits a word with tag `pos`.
fn is_base_form(pos: &str) -> bool {
    let tag: Vec<char> = pos.chars().collect();
    let is = |i: usize, values: &str| tag.get(i).map_or(false, |c| values.contains(*c));
    match tag.first() {
        Some('R') | Some('S') | Some('C') | Some('I') => true,
        Some('N') => is(3, "SN0"),
        Some('A') => is(3, "MC0") && is(4, "SN0"),
        _ => false,
    }
}

fn common_suffix(a: &str, b: &str) -> usize {
    a.chars()
        .rev()
        .zip(b.chars().rev())
        .take_while(|(x, y)| x == y)
        .count()
}

/// `form` with the case of `word`: "Corrieron" -> "Anduvieron", "CORRIERON" -> "ANDUVIERON".
fn match_case(word: &str, form: &str) -> String {
    let mut chars = word.chars();
    if !chars.next().map_or(false, char::is_uppercase) {
        return form.to_string();
    }
    if chars.clone().next().is_some() && chars.all(|c| !c.is_lowercase()) {
        return form.to_uppercase();
    }
    let mut form_chars = form.chars();
    match form_chars.next() {
        Some(first) => first.to_uppercase().chain(form_chars).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str =
        "UTF-8\nbanco|2\n-|banqueta|taburete (fig.)\n(m.)|asiento|banco\nahorrativo|1\n\
                        (adj.)|austero|gastador (Antónimo)\npercatar|1\n-|notar|percatar(se)\n";

    #[test]
    fn parses_mythes() {
        let thesaurus = Thesaurus::from_reader(TEXT.as_bytes()).unwrap();
        assert_eq!(thesaurus.len(), 3);
        let banco = thesaurus.entry("Banco").unwrap();
        assert_eq!(banco.len(), 2);
        assert_eq!(
            banco[0][1],
            Term {
                text: "taburete",
                note: Some("fig."),
                antonym: false
            }
        );
        let ahorrativo = thesaurus.entry("ahorrativo").unwrap();
        assert!(ahorrativo[0][1].antonym && ahorrativo[0][1].note.is_none());
        assert_eq!(
            thesaurus.entry("percatar").unwrap()[0][1].text,
            "percatarse"
        );
        assert!(thesaurus.entry("nada").is_none());
    }

    #[test]
    fn decodes_latin1_and_joins_entries() {
        let latin1: Vec<u8> = b"ISO8859-1\nni\xf1o|1\n-|cr\xedo\n".to_vec();
        let utf8 = "UTF-8\nniño|1\n-|chaval\n".as_bytes();
        let thesaurus = Thesaurus::from_readers(vec![&latin1[..], utf8]).unwrap();
        let senses = thesaurus.entry("niño").unwrap();
        let texts: Vec<&str> = senses.iter().flatten().map(|t| t.text).collect();
        assert_eq!(texts, vec!["crío", "chaval"]);
        assert!(Thesaurus::from_reader("KOI8-R\n".as_bytes()).is_err());
    }

    #[test]
    fn tags() {
        assert!(compatible("AQ0FS0", "AQ0CS0"));
        assert!(compatible("AQ0CS0", "AQ0MS0"));
        assert!(!compatible("AQ0FS0", "AQ0MS0"));
        assert!(!compatible("AQ0MP0", "AQ0MS0"));
        assert!(compatible("NCFS000", "NCMS000") && changes_gender("NCFS000", "NCMS000"));
        assert!(compatible("VSIS3S0", "VMIS3S0"));
        assert!(!compatible("VMIS3P0", "VMIS3S0"));
        assert!(!compatible("NCMS000", "VMIS3S0"));
        assert_eq!(match_case("Corrieron", "anduvieron"), "Anduvieron");
        assert_eq!(match_case("SOL", "astro"), "ASTRO");
        assert_eq!(match_case("A", "hacia"), "Hacia");
        assert_eq!(common_suffix("fuese", "hubiese"), 3);
    }
}
