//! Sets of grammatical error correction rules.

use crate::types::*;
use crate::utils::parallelism::MaybeParallelRefIterator;
use crate::{
    rule::id::Selector,
    rule::match_filter::{ConfusionPairs, MatchFilter},
    rule::MatchSentence,
    rule::{Rule, SpellingCheck},
    spell::Speller,
    tokenizer::Tokenizer,
    Error,
};
use fs_err::File;
use log::warn;
use serde::{Deserialize, Serialize};
use std::{
    io::{BufReader, Read, Write},
    iter::FromIterator,
    path::Path,
    sync::Arc,
};

/// Language-dependent options for a rule set.
#[cfg_attr(not(feature = "compile"), allow(dead_code))] // used when compiling the binaries
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct RulesLangOptions {
    /// Whether to allow errors while constructing the rules.
    pub allow_errors: bool,
    /// Grammar Rule selectors to use in this set.
    #[serde(default)]
    pub ids: Vec<Selector>,
    /// Grammar Rule selectors to ignore in this set.
    #[serde(default)]
    pub ignore_ids: Vec<Selector>,
}

impl Default for RulesLangOptions {
    fn default() -> Self {
        RulesLangOptions {
            allow_errors: true,
            ids: Vec::new(),
            ignore_ids: Vec::new(),
        }
    }
}

/// A set of grammatical error correction rules.
#[derive(Serialize, Deserialize, Default)]
pub struct Rules {
    pub(crate) rules: Vec<Rule>,
}

impl Rules {
    /// Creates a new rule set from a path to a binary.
    ///
    /// # Errors
    /// - If the file can not be opened.
    /// - If the file content can not be deserialized to a rules set.
    pub fn new<P: AsRef<Path>>(p: P) -> Result<Self, Error> {
        Self::from_reader(BufReader::new(File::open(p.as_ref())?))
    }

    /// Creates a new rules set from a reader. Reads the [RulesExtra] and the [RulesTables] after
    /// the rules if there are (binaries of upstream nlprule have none, older ones of the fork no
    /// tables).
    pub fn from_reader<R: Read>(mut reader: R) -> Result<Self, Error> {
        let mut rules: Rules = bincode::deserialize_from(&mut reader)?;
        let extra = match read_section::<_, RulesExtra>(&mut reader, "filters") {
            Some(extra) => extra,
            None => return Ok(rules),
        };
        let tables =
            read_section::<_, RulesTables>(&mut reader, "filter tables").unwrap_or_default();
        let spelling =
            read_section::<_, RulesSpelling>(&mut reader, "spelling checks").unwrap_or_default();
        for (i, check) in spelling.checks {
            if let Some(rule) = rules.rules.get_mut(i) {
                rule.spelling = Some(check);
            }
        }
        let confusion_pairs = Arc::new(tables.confusion_pairs);
        for (i, mut filter) in extra.filters {
            if let MatchFilter::ConfusionCheck(filter) = &mut filter {
                filter.pairs = confusion_pairs.clone();
            }
            if let Some(rule) = rules.rules.get_mut(i) {
                rule.filter = Some(filter);
            }
        }
        Ok(rules)
    }

    /// Serializes this rules set to a writer, with the [RulesExtra] and the [RulesTables] after
    /// the rules.
    pub fn to_writer<W: Write>(&self, mut writer: W) -> Result<(), Error> {
        bincode::serialize_into(&mut writer, &self)?;
        let filters: Vec<(usize, MatchFilter)> = self
            .rules
            .iter()
            .enumerate()
            .filter_map(|(i, rule)| rule.filter.clone().map(|filter| (i, filter)))
            .collect();
        // all the filters share the same table
        let confusion_pairs = filters.iter().find_map(|(_, filter)| match filter {
            MatchFilter::ConfusionCheck(filter) => Some(filter.pairs.clone()),
            _ => None,
        });
        bincode::serialize_into(&mut writer, &RulesExtra { filters })?;
        let empty = ConfusionPairs::default();
        let tables = RulesTablesRef {
            confusion_pairs: confusion_pairs.as_deref().unwrap_or(&empty),
        };
        bincode::serialize_into(&mut writer, &tables)?;
        let checks: Vec<(usize, SpellingCheck)> = self
            .rules
            .iter()
            .enumerate()
            .filter_map(|(i, rule)| rule.spelling.clone().map(|check| (i, check)))
            .collect();
        Ok(bincode::serialize_into(&mut writer, &RulesSpelling { checks })?)
    }

    /// All rules ordered by priority.
    pub fn rules(&self) -> &[Rule] {
        &self.rules
    }

    /// All rules ordered by priority (mutable).
    pub fn rules_mut(&mut self) -> &mut [Rule] {
        &mut self.rules
    }

    /// Returns an iterator over all rules matching the selector.
    pub fn select<'a>(&'a self, selector: &'a Selector) -> RulesIter<'a> {
        RulesIter {
            inner: self.rules.iter(),
            selector: Some(selector),
        }
    }

    /// Returns an iterator over all rules matching the selector (mutable).
    pub fn select_mut<'a>(&'a mut self, selector: &'a Selector) -> RulesIterMut<'a> {
        RulesIterMut {
            inner: self.rules.iter_mut(),
            selector: Some(selector),
        }
    }

    /// The suggestions of every enabled rule, in rule order (and by position within a rule),
    /// without removing those that overlap: for callers that resolve overlaps themselves, as
    /// LanguageTool does with rule priorities.
    pub fn apply_all(&self, sentence: &Sentence) -> Vec<Suggestion> {
        self.apply_all_with(sentence, None)
    }

    /// As [Rules::apply_all], with a spell checker for the rule filters which need one (LanguageTool's
    /// `FindSuggestionsFilter`, `SpanishSuppressMisspelledSuggestionsFilter`, ...). Without it, they act
    /// as LanguageTool without a speller.
    pub fn apply_all_with(&self, sentence: &Sentence, speller: Option<&Speller>) -> Vec<Suggestion> {
        let sentence = MatchSentence::new(sentence);

        let mut output: Vec<(usize, Suggestion)> = self
            .rules
            .maybe_par_iter()
            .enumerate()
            .filter(|(_, rule)| rule.enabled())
            .map(|(i, rule)| {
                rule.apply_with(&sentence, speller)
                    .map(|suggestion| (i, suggestion))
                    .collect::<Vec<_>>()
            })
            .flatten()
            .collect();
        output.sort_by_key(|(i, _)| *i);
        output
            .into_iter()
            .map(|(_, suggestion)| suggestion)
            .collect()
    }

    /// Compute the suggestions for the given sentence by checking all rules.
    pub fn apply(&self, sentence: &Sentence) -> Vec<Suggestion> {
        let sentence = MatchSentence::new(sentence);

        let mut output: Vec<(usize, Suggestion)> = self
            .rules
            .maybe_par_iter()
            .enumerate()
            .filter(|(_, rule)| rule.enabled())
            .map(|(i, rule)| {
                let mut output = Vec::new();

                for suggestion in rule.apply(&sentence) {
                    output.push((i, suggestion));
                }

                output
            })
            .flatten()
            .collect();

        output.sort_by(|(ia, a), (ib, b)| {
            a.span()
                .char()
                .start
                .cmp(&b.span().char().start)
                .then_with(|| ib.cmp(ia))
        });

        let mut mask = vec![false; sentence.text().chars().count()];

        output
            .into_iter()
            .filter_map(|(_, suggestion)| {
                let span = suggestion.span().clone().lshift(sentence.span().start());

                if mask[span.char().clone()].iter().all(|x| !x) {
                    mask[span.char().clone()].iter_mut().for_each(|x| *x = true);
                    Some(suggestion)
                } else {
                    None
                }
            })
            .collect()
    }

    /// Compute the suggestions for a text by checking all rules.
    pub fn suggest(&self, text: &str, tokenizer: &Tokenizer) -> Vec<Suggestion> {
        if text.is_empty() {
            return Vec::new();
        }

        let mut suggestions = Vec::new();

        // get suggestions sentence by sentence
        for sentence in tokenizer.pipe(text) {
            suggestions.extend(self.apply(&sentence));
        }

        suggestions
    }

    /// Correct a text by first tokenizing, then finding all suggestions and choosing the first replacement of each suggestion.
    pub fn correct(&self, text: &str, tokenizer: &Tokenizer) -> String {
        let suggestions = self.suggest(text, tokenizer);
        apply_suggestions(text, &suggestions)
    }
}

/// Correct a text by applying suggestions to it.
/// In the case of multiple possible replacements, always chooses the first one.
pub fn apply_suggestions(text: &str, suggestions: &[Suggestion]) -> String {
    let mut offset: isize = 0;
    let mut chars: Vec<_> = text.chars().collect();

    // suggestions without replacements (rules that only give a message) change nothing
    for suggestion in suggestions.iter().filter(|x| !x.replacements().is_empty()) {
        let replacement: Vec<_> = suggestion.replacements()[0].chars().collect();
        chars.splice(
            (suggestion.span().char().start as isize + offset) as usize
                ..(suggestion.span().char().end as isize + offset) as usize,
            replacement.iter().cloned(),
        );
        offset = offset + replacement.len() as isize - suggestion.span().char().len() as isize;
    }

    chars.into_iter().collect()
}

/// Data of the rules stored after them in the binary, outside the serialized [Rules]: binaries
/// without it (older ones, those of upstream nlprule) still load, and older code reads newer
/// binaries (without this data). Something new goes in a new section after this one.
#[derive(Serialize, Deserialize, Default)]
struct RulesExtra {
    /// The filters of the rules, by index.
    filters: Vec<(usize, MatchFilter)>,
}

/// Tables of the filters, after the [RulesExtra] (a new field there would break the binaries
/// that have one): shared by many filters, so stored once. Without it the tables are empty and
/// those filters drop every match. Something new goes in a new section after this one.
#[derive(Deserialize, Default)]
struct RulesTables {
    confusion_pairs: ConfusionPairs,
}

/// `suppress_misspelled` of the rules, by index, after the [RulesTables]. Without it the suggestions are not
/// checked. Something new goes in a new section after this one.
#[derive(Serialize, Deserialize, Default)]
struct RulesSpelling {
    checks: Vec<(usize, SpellingCheck)>,
}

/// [RulesTables] for writing, without copying the tables.
#[derive(Serialize)]
struct RulesTablesRef<'a> {
    confusion_pairs: &'a ConfusionPairs,
}

/// Reads an optional section after the rules: `None` at the end of the binary (silently) or if it
/// can not be read (with a warning).
pub(crate) fn read_section<R: Read, T: serde::de::DeserializeOwned>(reader: R, name: &str) -> Option<T> {
    match bincode::deserialize_from::<_, T>(reader) {
        Ok(section) => Some(section),
        Err(error) => {
            let eof = matches!(&*error, bincode::ErrorKind::Io(x) if x.kind() == std::io::ErrorKind::UnexpectedEof);
            if !eof {
                warn!("ignoring the {} of the rules binary: {}", name, error);
            }
            None
        }
    }
}

/// An iterator over references to rules.
pub struct RulesIter<'a> {
    selector: Option<&'a Selector>,
    inner: std::slice::Iter<'a, Rule>,
}

impl<'a> Iterator for RulesIter<'a> {
    type Item = &'a Rule;
    fn next(&mut self) -> Option<Self::Item> {
        let selector = self.selector.as_ref();

        self.inner
            .find(|rule| selector.map_or(true, |s| s.is_match(rule.id())))
    }
}

/// An iterator over mutable references to rules.
pub struct RulesIterMut<'a> {
    selector: Option<&'a Selector>,
    inner: std::slice::IterMut<'a, Rule>,
}

impl<'a> Iterator for RulesIterMut<'a> {
    type Item = &'a mut Rule;
    fn next(&mut self) -> Option<Self::Item> {
        let selector = self.selector.as_ref();

        self.inner
            .find(|rule| selector.map_or(true, |s| s.is_match(rule.id())))
    }
}

impl IntoIterator for Rules {
    type Item = Rule;
    type IntoIter = std::vec::IntoIter<Rule>;
    fn into_iter(self) -> Self::IntoIter {
        self.rules.into_iter()
    }
}

impl<R> FromIterator<R> for Rules
where
    R: Into<Rule>,
{
    fn from_iter<I: IntoIterator<Item = R>>(iter: I) -> Self {
        let rules: Vec<Rule> = iter.into_iter().map(|x| x.into()).collect();
        Self { rules }
    }
}
