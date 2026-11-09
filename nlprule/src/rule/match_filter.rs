//! Filters that run on a match before it becomes a suggestion, like the `<filter>` Java classes of
//! LanguageTool (`RuleFilter`). They can drop the match or change its replacements.

use super::grammar::is_special_pos;
use crate::{
    tokenizer::tag::Tagger,
    types::*,
    utils::{self, regex::Regex},
};
use lazy_static::lazy_static;
use serde::{Deserialize, Serialize};

/// A token of the match, as LanguageTool counts them: the sentence tokens from the first to the
/// last matched one (with the sentence start if the pattern matched it).
#[derive(Serialize, Deserialize, Debug, Clone)]
pub(crate) enum TokenRef {
    /// 1-based position.
    Index(usize),
    /// The first token of the marker plus an offset (`marker`, `marker+1`, ...).
    Marker(isize),
}

impl TokenRef {
    fn resolve<'t>(&self, tokens: &[&'t Token<'t>], marker_start: usize) -> Option<&'t Token<'t>> {
        let index = match self {
            TokenRef::Index(index) => *index as isize,
            TokenRef::Marker(offset) => {
                tokens
                    .iter()
                    .take_while(|x| x.span().char().start < marker_start)
                    .count() as isize
                    + 1
                    + offset
            }
        };
        if index < 1 {
            return None;
        }
        tokens.get(index as usize - 1).copied()
    }
}

/// `AdvancedSynthesizerFilter` of LanguageTool: synthesizes the lemma of one token with the
/// POS tag of another and puts the forms in `{suggestion}`.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub(crate) struct AdvancedSynthesizer {
    pub(crate) lemma_from: TokenRef,
    pub(crate) lemma_select: Regex,
    pub(crate) postag_from: TokenRef,
    pub(crate) postag_select: Regex,
    pub(crate) postag_replace: Option<String>,
    pub(crate) new_lemma: Option<String>,
}

/// The reading whose tag matches `select`, or the first one (as LanguageTool). `None` for a token
/// without real readings, where LanguageTool has no lemma.
fn select_reading<'a>(token: &'a Token, select: &Regex) -> Option<&'a WordData<'a>> {
    let mut readings = token
        .word()
        .tags()
        .iter()
        .filter(|x| !is_special_pos(x.pos().as_str()));
    let first = readings.clone().next()?;
    Some(
        readings
            .find(|x| select.is_match(x.pos().as_str()))
            .unwrap_or(first),
    )
}

/// `\aN` are the groups of `lemma_select` in the tag of the lemma, `\bN` those of `postag_select`
/// in the other tag; if either does not match, the template stays as it is.
fn composite_postag(
    lemma_select: &Regex,
    postag_select: &Regex,
    original: &str,
    desired: &str,
    template: &str,
) -> String {
    let mut result = template.to_string();
    if let (Some(a), Some(b)) = (
        lemma_select.captures(original),
        postag_select.captures(desired),
    ) {
        for i in 1..lemma_select.captures_len() {
            if let Some(group) = a.get(i) {
                result = result.replace(&format!("\\a{}", i), group.as_str());
            }
        }
        for i in 1..postag_select.captures_len() {
            if let Some(group) = b.get(i) {
                result = result.replace(&format!("\\b{}", i), group.as_str());
            }
        }
    }
    result
}

const PLACEHOLDERS: [&str; 3] = ["{suggestion}", "{Suggestion}", "{SUGGESTION}"];

/// `Spanish.adaptSuggestion`: "de el" -> "del", "a el" -> "al".
fn adapt_suggestion(text: &str) -> String {
    lazy_static! {
        static ref CONTRACTIONS: Regex = Regex::new(r"\b([Aa]|[Dd]e) e(l)\b".into());
    }
    CONTRACTIONS.replace_all(text, "$1$2")
}

fn is_capitalized(word: &str) -> bool {
    let mut chars = word.chars();
    match chars.next() {
        Some(c) if c.is_uppercase() => {
            let rest = chars.as_str();
            rest == rest.to_lowercase()
        }
        _ => false,
    }
}

impl AdvancedSynthesizer {
    fn apply(
        &self,
        tokens: &[&Token],
        marker_start: usize,
        replacements: Vec<String>,
        tagger: &Tagger,
    ) -> Option<Vec<String>> {
        let lemma_token = self.lemma_from.resolve(tokens, marker_start)?;
        let postag_token = self.postag_from.resolve(tokens, marker_start)?;
        let lemma_reading = select_reading(lemma_token, &self.lemma_select)?;
        let postag_reading = select_reading(postag_token, &self.postag_select)?;

        let lemma = match &self.new_lemma {
            // `getNewLemma` is not overridden for Spanish: no lemma, no match
            Some(new_lemma) if new_lemma.starts_with('_') => return None,
            Some(new_lemma) => new_lemma.as_str(),
            None => lemma_reading.lemma().as_str(),
        };
        let mut postag = postag_reading.pos().as_str().to_string();
        if let Some(template) = &self.postag_replace {
            postag = composite_postag(
                &self.lemma_select,
                &self.postag_select,
                lemma_reading.pos().as_str(),
                &postag,
                template,
            );
        }

        let target = Regex::new(format!("^(?:{})$", postag));
        let forms: Vec<&str> = if target.try_compile().is_ok() {
            tagger.synthesize(lemma, |pos| target.is_match(pos))
        } else {
            Vec::new()
        };

        if forms.is_empty() {
            // LanguageTool keeps the match as it is; drop the suggestions it cannot fill
            return Some(
                replacements
                    .into_iter()
                    .filter(|x| !PLACEHOLDERS.iter().any(|p| x.contains(p)))
                    .collect(),
            );
        }

        // the case of the lemma token, only for the forms that fill a suggestion of the rule
        let word = lemma_token.word().text().as_str();
        let (capitalized, all_upper) = (is_capitalized(word), utils::is_uppercase(word));
        let cased: Vec<String> = forms
            .iter()
            .map(|form| {
                let mut form = form.to_string();
                if capitalized {
                    form = utils::apply_to_first(&form, |c| c.to_uppercase().collect());
                }
                if all_upper {
                    form = form.to_uppercase();
                }
                form
            })
            .collect();

        let mut out: Vec<String> = Vec::new();
        let mut placeholder_used = false;
        for replacement in &replacements {
            for form in &cased {
                placeholder_used |= PLACEHOLDERS.iter().any(|p| replacement.contains(p));
                let complete = replacement
                    .replace("{suggestion}", form)
                    .replace(
                        "{Suggestion}",
                        &utils::apply_to_first(form, |c| c.to_uppercase().collect()),
                    )
                    .replace("{SUGGESTION}", &form.to_uppercase());
                if !out.contains(&complete) {
                    out.push(complete);
                }
            }
        }
        if !placeholder_used {
            out.extend(forms.into_iter().map(str::to_string));
        }
        Some(out.iter().map(|x| adapt_suggestion(x)).collect())
    }
}

/// A filter of a rule. New variants go at the end to keep existing binaries valid.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub(crate) enum MatchFilter {
    AdvancedSynthesizer(AdvancedSynthesizer),
}

impl MatchFilter {
    /// Runs the filter on a match: `tokens` as in [TokenRef], `marker_start` the char position
    /// where the marked text starts. `None` drops the match, otherwise the new replacements.
    pub(crate) fn apply(
        &self,
        tokens: &[&Token],
        marker_start: usize,
        replacements: Vec<String>,
        tagger: &Tagger,
    ) -> Option<Vec<String>> {
        match self {
            MatchFilter::AdvancedSynthesizer(filter) => {
                filter.apply(tokens, marker_start, replacements, tagger)
            }
        }
    }
}
