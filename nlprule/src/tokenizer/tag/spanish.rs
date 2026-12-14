//! `SpanishTagger.additionalTags` of LanguageTool 6.8: readings for Spanish words which are not in the dictionary,
//! line by line: adverbs in "-mente" of feminine adjectives, verbs with "auto-"/"autor-", adjectives with "super-",
//! and compounds "adjective-adjective" ("templado-frescos").

use super::{AddLower, Tagger};
use crate::types::*;
use lazy_static::lazy_static;
use serde::{Deserialize, Serialize};

/// Which language-specific readings the tagger adds to words without any (`additionalTags` of the language's tagger
/// in LanguageTool). New variants go at the end.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum AdditionalTags {
    /// No additional readings.
    None,
    /// The Spanish ones: prefixes, adverbs in -mente and compounds.
    Spanish,
}

impl Default for AdditionalTags {
    fn default() -> Self {
        AdditionalTags::None
    }
}

lazy_static! {
    static ref ADJ_PART_FS: regex::Regex = regex::Regex::new("^(?:VMP00SF|A[QO].[FC]S.)$").unwrap();
    static ref VERB: regex::Regex = regex::Regex::new("^V.+$").unwrap();
    static ref PREFIXES_FOR_VERBS: regex::Regex = regex::Regex::new("(?i)^(auto)([^r]...+)$").unwrap();
    static ref PREFIXES_FOR_VERBS2: regex::Regex = regex::Regex::new("(?i)^(autor)(r...+)$").unwrap();
    static ref PREFIXES_FOR_ADJ: regex::Regex = regex::Regex::new("(?i)^(.+)-(.+)$").unwrap();
    static ref ADJ: regex::Regex = regex::Regex::new("^AQ.+$").unwrap();
    static ref ADJ_MS: regex::Regex = regex::Regex::new("^(?:AQ.MS.|AQ.CS.|AQ.MN.)$").unwrap();
    static ref NO_PREFIXES_FOR_ADJ: regex::Regex =
        regex::Regex::new("(?i)^(?:anti|pre|ex|pro|afro|ultra|super|súper)$").unwrap();
    static ref PREFIXES_FOR_ADJECTIVES: regex::Regex =
        regex::Regex::new("(?i)^(super)(.*[aeiouàéèíòóïü].+[aeiouàéèíòóïü].*)$").unwrap();
    static ref ADJ_VP: regex::Regex = regex::Regex::new("^(?:AQ.*|V.P.*)$").unwrap();
}

/// `StringTools.isMixedCase`: not all uppercase, not capitalized, and with an uppercase letter.
pub(crate) fn is_mixed_case(s: &str) -> bool {
    let all_upper = !s.chars().any(char::is_lowercase);
    let mut chars = s.chars();
    let capitalized = chars.next().map_or(false, char::is_uppercase)
        && chars.all(|c| !(c.is_alphabetic() && !c.is_lowercase()));
    !all_upper && !capitalized && s.chars().any(char::is_uppercase)
}

impl Tagger {
    /// `dictLookup.lookup(word)`: the readings of the word as written.
    fn lookup<'a>(&'a self, word: &str) -> Vec<WordData<'a>> {
        self.get_strict_tags(word, AddLower::Never).collect()
    }

    /// `additionalTags(word)` of `SpanishTagger` (only for words without readings, not in mixed case).
    pub(crate) fn spanish_additional_tags<'a>(&'a self, word: &str) -> Vec<WordData<'a>> {
        let lower = word.to_lowercase();
        let reading = |lemma: String, pos: PosId<'a>| WordData::new(self.id_word(lemma.into()), pos);

        if let Some(possible_adj) = lower.strip_suffix("mente") {
            if !possible_adj.is_empty()
                && self
                    .lookup(possible_adj)
                    .iter()
                    .any(|x| ADJ_PART_FS.is_match(x.pos().as_str()))
            {
                return vec![reading(lower.clone(), self.id_tag("RG"))];
            }
        }
        // a prefix and the readings of the rest which match `filter`, with the prefix before the lemma
        let with_prefix = |caps: regex::Captures, filter: &regex::Regex| -> Vec<WordData<'a>> {
            let prefix = caps[1].to_lowercase();
            self.lookup(&caps[2].to_lowercase())
                .into_iter()
                .filter(|x| filter.is_match(x.pos().as_str()))
                .map(|x| reading(format!("{}{}", prefix, x.lemma().as_str()), *x.pos()))
                .collect()
        };
        // a match returns (even without readings)
        if let Some(caps) = PREFIXES_FOR_VERBS.captures(word) {
            return with_prefix(caps, &VERB);
        }
        if let Some(caps) = PREFIXES_FOR_VERBS2.captures(word) {
            return with_prefix(caps, &VERB);
        }
        if let Some(caps) = PREFIXES_FOR_ADJECTIVES.captures(word) {
            return with_prefix(caps, &ADJ_VP);
        }
        if let Some(caps) = PREFIXES_FOR_ADJ.captures(word) {
            let prefix = caps[1].to_lowercase();
            if !NO_PREFIXES_FOR_ADJ.is_match(&prefix) {
                let adj = caps[2].to_lowercase();
                let prefix_matches = self
                    .lookup(&prefix)
                    .iter()
                    .any(|x| ADJ_MS.is_match(x.pos().as_str()));
                let adj_reading = self
                    .lookup(&adj)
                    .into_iter()
                    .find(|x| ADJ.is_match(x.pos().as_str()));
                if let (true, Some(adj_reading)) = (prefix_matches, adj_reading) {
                    return vec![reading(
                        format!("{}-{}", prefix, adj_reading.lemma().as_str()),
                        *adj_reading.pos(),
                    )];
                }
            }
        }
        // TODO: `_emoji_` for emojis (not a tag of the tagger)
        Vec::new()
    }
}
