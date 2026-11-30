//! `AddCommasFilter` of LanguageTool 6.8, line by line: commas around an expression ("aun así") unless there is
//! already punctuation before and after it; moves the match to where the commas go.

use super::{FilterChanges, FilterInput};
use crate::types::*;
use lazy_static::lazy_static;
use serde::{Deserialize, Serialize};

lazy_static! {
    /// `StringTools.isPunctuationOrSymbol`: `[\p{IsPunctuation}\p{S}']`, the whole token.
    static ref PUNCT_OR_SYMBOL: regex::Regex = regex::Regex::new(r"^[\p{P}\p{S}']$").unwrap();
    /// `OPENING_QUOTES`.
    static ref OPENING_QUOTES: regex::Regex = regex::Regex::new("^[«“\"‘'„¿¡]$").unwrap();
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub(crate) struct AddCommas {
    /// `suggestSemicolon`: for ", aun así" also "; aun así,".
    pub(crate) suggest_semicolon: bool,
}

fn text<'t>(token: &'t Token<'t>) -> &'t str {
    token.word().text().as_str()
}

/// `StringTools.isCapitalizedWord`.
fn is_capitalized_word(s: &str) -> bool {
    let mut chars = s.chars();
    chars.next().map_or(false, char::is_uppercase)
        && chars.all(|c| !(c.is_alphabetic() && !c.is_lowercase()))
}

impl AddCommas {
    pub(super) fn apply(
        &self,
        input: &FilterInput,
        changes: &mut FilterChanges,
    ) -> Option<Vec<String>> {
        // `getTokensWithoutWhitespace`: the sentence start first
        let tokens: Vec<&Token> = input.sentence.iter().collect();
        let (from, to) = (input.marker_span.0.char, input.marker_span.1.char);
        let mut postag_from = 1;
        while postag_from < tokens.len() && tokens[postag_from].span().char().start < from {
            postag_from += 1;
        }
        let mut postag_to = postag_from;
        while postag_to < tokens.len() && tokens[postag_to].span().char().end < to {
            postag_to += 1;
        }
        // an index out of bounds is an exception in Java: no match
        if postag_to >= tokens.len() {
            return None;
        }
        let is_punct = |token: &Token| PUNCT_OR_SYMBOL.is_match(text(token));
        let before_ok = postag_from == 1
            || is_punct(tokens[postag_from - 1])
            || is_capitalized_word(text(tokens[postag_from]));
        let after_ok = postag_to + 1 <= tokens.len() - 1
            && is_punct(tokens[postag_to + 1])
            && !(tokens[postag_to + 1].has_space_before()
                && OPENING_QUOTES.is_match(text(tokens[postag_to + 1])));
        if before_ok && after_ok {
            return None;
        }
        let matched = input.marker_text;
        // the start of a token, one char before if it has a space before
        let start_with_space = |token: &Token| {
            let mut start = token.span().start();
            if token.has_space_before() {
                let offset = start.byte - input.sentence.span().start().byte;
                let width = input.sentence.text()[..offset]
                    .chars()
                    .next_back()
                    .map_or(1, char::len_utf8);
                start.byte -= width;
                start.char -= 1;
            }
            start
        };
        let replacements = if self.suggest_semicolon
            && text(tokens[postag_from - 1]) == ","
            && !after_ok
        {
            changes.span = Some((
                tokens[postag_from - 1].span().start(),
                tokens[postag_to].span().end(),
            ));
            vec![format!("; {},", matched), format!(", {},", matched)]
        } else if before_ok && !after_ok {
            // the match ends where the marker does
            changes.span = Some((tokens[postag_to].span().start(), input.marker_span.1));
            vec![format!("{},", text(tokens[postag_to]))]
        } else if !before_ok && after_ok {
            changes.span = Some((
                start_with_space(tokens[postag_from]),
                tokens[postag_from].span().end(),
            ));
            vec![format!(", {}", text(tokens[postag_from]))]
        } else {
            changes.span = Some((
                start_with_space(tokens[postag_from]),
                tokens[postag_to].span().end(),
            ));
            vec![format!(", {},", matched)]
        };
        Some(replacements)
    }
}
