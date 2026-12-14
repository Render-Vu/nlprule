//! Filters that run on a match before it becomes a suggestion, like the `<filter>` Java classes of
//! LanguageTool (`RuleFilter`). They can drop the match or change its replacements.

use super::engine::composition::{GraphId, MatchGraph, MatchSentence};
use super::grammar::is_special_pos;
use crate::{
    spell::Speller,
    tokenizer::tag::Tagger,
    types::*,
    utils::{self, regex::Regex},
};
use lazy_static::lazy_static;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

mod commas;
mod dates;
mod postponed;

pub(crate) use commas::AddCommas;
pub(crate) use dates::{DateCheck, NewYearDate};

/// What a filter changes of a match besides its replacements.
pub(crate) struct FilterChanges {
    /// The message, already built.
    pub(crate) message: String,
    /// Chars to move the start of the match back (`setOffsetPosition(getFromPos() - n, ...)`).
    pub(crate) start_back: usize,
    /// A new span of the match (start and end), for filters which return a new `RuleMatch` elsewhere.
    pub(crate) span: Option<(Position, Position)>,
}

/// What a filter sees of a match.
pub(crate) struct FilterInput<'a, 't> {
    /// The tokens of the match as in [TokenRef].
    pub(crate) tokens: &'a [&'t Token<'t>],
    /// The char position where the marked text starts.
    pub(crate) marker_start: usize,
    /// The marked text (`getOriginalErrorStr()`).
    pub(crate) marker_text: &'a str,
    /// Start and end of the marked text (`getFromPos()`, `getToPos()`).
    pub(crate) marker_span: (Position, Position),
    pub(crate) graph: &'a MatchGraph<'t>,
    pub(crate) sentence: &'t MatchSentence<'t>,
    /// The spell checker, if the caller has one (the filters of LanguageTool which use it act as
    /// without a speller otherwise).
    pub(crate) speller: Option<&'a Speller>,
}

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
                // the sentence start (an empty token) is before the marker even at position 0
                tokens
                    .iter()
                    .take_while(|x| {
                        x.span().char().start < marker_start || x.span().char().is_empty()
                    })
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

/// `confusion_pairs.txt` of LanguageTool (`ConfusionPairsDataLoader`): for each form (as written
/// in the file, looked up in lowercase), the correct word and its POS tag, in file order.
#[derive(Serialize, Deserialize, Debug, Default)]
pub(crate) struct ConfusionPairs {
    pub(crate) words: DefaultHashMap<String, Vec<(String, String)>>,
}

#[cfg_attr(not(feature = "compile"), allow(dead_code))] // used when compiling the binaries
impl ConfusionPairs {
    /// Parses the `form;correct;POSTAG` lines (`#` starts a comment).
    pub(crate) fn parse(text: &str) -> Result<Self, String> {
        let mut words: DefaultHashMap<String, Vec<(String, String)>> = DefaultHashMap::default();
        for line in text.lines().map(str::trim) {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            match line.split(';').collect::<Vec<_>>()[..] {
                [form, correct, postag] => words
                    .entry(form.to_string())
                    .or_default()
                    .push((correct.to_string(), postag.to_string())),
                _ => return Err(format!("expected 3 ';'-separated parts: '{}'", line)),
            }
        }
        Ok(ConfusionPairs { words })
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.words.is_empty()
    }
}

/// `StringTools.hasDiacritics` (a letter that NFD decomposes with a combining mark), for the
/// letters of Latin-1 and Latin Extended-A that occur in Spanish and its loanwords.
fn has_diacritics(text: &str) -> bool {
    const LETTERS: &str = "áàâäãåéèêëíìîïóòôöõúùûüñçýÿÁÀÂÄÃÅÉÈÊËÍÌÎÏÓÒÔÖÕÚÙÛÜÑÇÝ";
    text.chars().any(|c| LETTERS.contains(c))
}

/// `ConfusionCheckFilter` of LanguageTool (Spanish): if the word of a pattern element is in
/// [ConfusionPairs] with a tag that matches `postag` (and agrees with the gender and number of
/// another token, with `gendernumberFrom`), suggests the correct word; otherwise drops the match.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub(crate) struct ConfusionCheck {
    /// The pattern element (`form:\N`): the text of its last token.
    pub(crate) form: GraphId,
    pub(crate) postag: Regex,
    pub(crate) gender_number_from: Option<TokenRef>,
    /// Shared by all the filters; stored once, in a section after the [RulesExtra][crate::rules].
    #[serde(skip)]
    pub(crate) pairs: Arc<ConfusionPairs>,
}

lazy_static! {
    /// The gender and number of the token of `gendernumberFrom`, checked in this order, and the
    /// tag the correct word must have for each one.
    static ref GENDER_NUMBER: Vec<(Regex, Regex)> = [
        (r"[NAPD].+MS.*|V.P..SM", "NC[MC][SN]000|A..[MC][SN].|V.P..SM"),
        (r"[NAPD].+MP.*|V.P..PM", "NC[MC][PN]000|A..[MC][PN].|V.P..PM"),
        (r"[NAPD].+FS.*|V.P..SF", "NC[FC][SN]000|A..[FC][SN].|V.P..SF"),
        (r"[NAPD].+FP.*|V.P..PF", "NC[FC][PN]000|A..[FC][PN].|V.P..PF"),
        (r"[NAPD].+CP.*|V.P..P.", "NC[MFC][PN]000|A..[MFC][PN].|V.P..P."),
        (r"[NAPD].+CS.*|V.P..S.", "NC[MFC][SN]000|A..[MFC][SN].|V.P..S."),
    ]
    .iter()
    .map(|(token, desired)| {
        (
            Regex::new(format!("^(?:{})$", token)),
            Regex::new(format!("^(?:{})$", desired)),
        )
    })
    .collect();
}

impl ConfusionCheck {
    fn apply(
        &self,
        input: &FilterInput,
        replacements: Vec<String>,
        message: &mut String,
    ) -> Option<Vec<String>> {
        let original = input
            .graph
            .try_by_id(self.form)?
            .tokens(input.sentence)
            .next_back()?
            .word()
            .text()
            .as_str();
        let form = original.to_lowercase();

        let desired = match &self.gender_number_from {
            Some(token_ref) => {
                let token = token_ref.resolve(input.tokens, input.marker_start)?;
                let tags = token.word().tags();
                // LanguageTool: a gendernumberFrom without gender and number gives no suggestion
                Some(
                    &GENDER_NUMBER
                        .iter()
                        .find(|(regex, _)| tags.iter().any(|x| regex.is_match(x.pos().as_str())))?
                        .1,
                )
            }
            None => None,
        };

        let readings = self.pairs.words.get(&form)?;
        if !readings.iter().any(|(_, tag)| self.postag.is_match(tag)) {
            return None;
        }
        let (correct, first_tag) = readings.first()?;
        if let Some(desired) = desired {
            if !desired.is_match(first_tag) {
                return None;
            }
        }

        if !(has_diacritics(correct) && !has_diacritics(&form)) {
            *message = message.replace("se escribe con tilde", "se escribe de otra manera");
        }
        let mut correct = correct.clone();
        if utils::is_uppercase(original) {
            correct = correct.to_uppercase();
        }
        if is_capitalized(original) {
            correct = utils::apply_to_first(&correct, |c| c.to_uppercase().collect());
        }
        // only the first suggestion of the rule, as LanguageTool
        let suggestion = replacements.into_iter().next()?;
        Some(vec![suggestion
            .replace("{suggestion}", &correct)
            .replace(
                "{Suggestion}",
                &utils::apply_to_first(&correct, |c| c.to_uppercase().collect()),
            )
            .replace("{SUGGESTION}", &correct.to_uppercase())])
    }
}

/// `PostponedAdjectiveConcordanceFilter` of LanguageTool (Spanish): an adjective after nouns that it
/// does not agree with; suggests the forms that agree (the rules have no suggestion of their own).
#[derive(Serialize, Deserialize, Debug, Clone)]
pub(crate) struct PostponedAdjectiveConcordance {
    /// `addComma:true`: the first suggestion puts a comma before the adjective.
    pub(crate) add_comma: bool,
}

impl PostponedAdjectiveConcordance {
    fn apply(
        &self,
        input: &FilterInput,
        changes: &mut FilterChanges,
        tagger: &Tagger,
    ) -> Option<Vec<String>> {
        // `patternTokenPos`: the first token of the match in the sentence (0 is the sentence start)
        let sent_start = input.sentence.index(0);
        let first = input
            .tokens
            .iter()
            .find(|x| !std::ptr::eq(**x, sent_start))?;
        let i = input
            .sentence
            .iter()
            .position(|x| std::ptr::eq(x, *first))?;
        let suggestions = postponed::suggestions(input, i, self.add_comma, tagger)?;
        if self.add_comma {
            changes.start_back = 1;
        }
        Some(suggestions)
    }
}

/// `SpanishSuppressMisspelledSuggestionsFilter` (`AbstractSuppressMisspelledSuggestionsFilter` of
/// LanguageTool): drops the replacements with a misspelled word, and the match if none is left and
/// `suppressMatch` is true.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub(crate) struct SuppressMisspelledSuggestions {
    pub(crate) suppress_match: bool,
}

impl SuppressMisspelledSuggestions {
    fn apply(
        &self,
        input: &FilterInput,
        replacements: Vec<String>,
        tagger: &Tagger,
    ) -> Option<Vec<String>> {
        // without a speller nothing is misspelled, as in LanguageTool
        let kept: Vec<String> = match input.speller {
            Some(speller) => replacements
                .into_iter()
                .filter(|x| !has_misspelled_word(speller, tagger, x))
                .collect(),
            None => replacements,
        };
        if kept.is_empty() && self.suppress_match {
            None
        } else {
            Some(kept)
        }
    }
}

/// Whether a word of `text` is misspelled (LanguageTool splits it with its word tokenizer; the parts
/// which are not words are never misspelled).
// TODO: compare with SpanishWordTokenizer for the apostrophes and other separators
pub(crate) fn has_misspelled_word(speller: &Speller, tagger: &Tagger, text: &str) -> bool {
    text.split(|c: char| !(c.is_alphanumeric() || matches!(c, '-' | '\'' | '’' | '·')))
        .filter(|word| !word.is_empty())
        .any(|word| speller.is_misspelled(tagger, word))
}

/// Where `FindSuggestionsFilter` takes the word from (`wordFrom`).
#[derive(Serialize, Deserialize, Debug, Clone)]
pub(crate) enum WordFrom {
    Token(TokenRef),
    /// `inmarker`: the marked text without spaces.
    InMarker,
}

/// `FindSuggestionsFilter` of LanguageTool (Spanish; `AbstractFindSuggestionsFilter`): the words of the dictionary
/// similar to a word ([Speller::similar_words]) with a tag that matches `desiredPostag`, in `{suggestion}` or as
/// the replacements. The Spanish filter has no synthesizer; `Mode:diacritics` and `priorityPostag` are not used.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub(crate) struct FindSuggestions {
    pub(crate) word_from: WordFrom,
    pub(crate) desired_postag: Regex,
    /// `removeSuggestionsRegexp`: suggestions it matches (whole) are dropped.
    pub(crate) remove_regex: Option<Regex>,
    /// `suppressMatch`: drop the match if there is no suggestion.
    pub(crate) suppress_match: bool,
}

/// `MAX_SUGGESTIONS` of `AbstractFindSuggestionsFilter`.
const MAX_SUGGESTIONS: usize = 10;

impl FindSuggestions {
    fn apply(
        &self,
        input: &FilterInput,
        rule_replacements: Vec<String>,
        tagger: &Tagger,
    ) -> Option<Vec<String>> {
        let word = match &self.word_from {
            WordFrom::InMarker => input.marker_text.replace(' ', ""),
            WordFrom::Token(token) => token
                .resolve(input.tokens, input.marker_start)?
                .word()
                .text()
                .as_str()
                .to_string(),
        };
        // LanguageTool gets the typographic apostrophe as `'` here (with `’`, morfologik does not find
        // "L'Alcora" for "L’Alcoia" and LanguageTool suggests it)
        let word = word.replace('’', "'");
        let is_capitalized = is_capitalized_word(&word);
        let is_all_upper = word.chars().all(|c| !(c.is_alphabetic() && c.is_lowercase()));
        let matches_desired =
            |text: &str| tagger.get_tags(text).any(|x| self.desired_postag.is_match(x.pos().as_str()));

        let mut replacements: Vec<String> = Vec::new();
        // without a speller, no similar words (LanguageTool always has one)
        let similar = input
            .speller
            .map(|speller| speller.similar_words(tagger, &word))
            .unwrap_or_default();
        for suggestion in similar {
            if replacements.len() >= 2 * MAX_SUGGESTIONS {
                break;
            }
            if suggestion == word || !matches_desired(&suggestion) {
                continue;
            }
            if replacements.contains(&suggestion)
                || replacements.contains(&suggestion.to_lowercase())
            {
                continue;
            }
            if self
                .remove_regex
                .as_ref()
                .map_or(false, |regex| regex.is_match(&suggestion))
            {
                continue;
            }
            let mut replacement = suggestion;
            if is_all_upper {
                replacement = replacement.to_uppercase();
            }
            if is_capitalized {
                replacement = utils::apply_to_first(&replacement, |c| c.to_uppercase().collect());
            }
            replacements.push(replacement);
        }

        let has_finished = rule_replacements
            .iter()
            .any(|x| !x.to_lowercase().contains("{suggestion}"));
        if replacements.is_empty() && self.suppress_match && !has_finished {
            return None;
        }

        let upper_first = |x: &str| utils::apply_to_first(x, |c| c.to_uppercase().collect());
        let mut definitive: Vec<String> = Vec::new();
        let mut used = false;
        for s in &rule_replacements {
            if s.contains("{suggestion}") || s.contains("{Suggestion}") || s.contains("{SUGGESTION}") {
                used = true;
                for s2 in &replacements {
                    if definitive.len() >= MAX_SUGGESTIONS {
                        break;
                    }
                    // as the Java: the check is on the word, the replacement is the template filled
                    if s.contains("{suggestion}") {
                        if !definitive.contains(s2) {
                            definitive.push(s.replace("{suggestion}", s2));
                        }
                    } else if s.contains("{Suggestion}") {
                        let s2 = upper_first(s2);
                        if !definitive.contains(&s2) {
                            definitive.push(s.replace("{Suggestion}", &s2));
                        }
                    } else {
                        let s2 = s2.to_uppercase();
                        if !definitive.contains(&s2) {
                            definitive.push(s.replace("{SUGGESTION}", &s2));
                        }
                    }
                }
            } else if !definitive.contains(s) {
                definitive.push(s.clone());
            }
        }
        if !used {
            for replacement in replacements {
                if definitive.len() >= MAX_SUGGESTIONS {
                    break;
                }
                if !definitive.contains(&replacement) {
                    definitive.push(replacement);
                }
            }
        }
        if let Some(i) = definitive.iter().position(|x| x == input.marker_text) {
            definitive.remove(i);
        }
        let mut distinct = Vec::new();
        for x in definitive {
            if !distinct.contains(&x) {
                distinct.push(x);
            }
        }
        Some(distinct)
    }
}

/// `StringTools.isCapitalizedWord`: an uppercase first char and no other uppercase letter.
fn is_capitalized_word(word: &str) -> bool {
    let mut chars = word.chars();
    chars.next().map_or(false, char::is_uppercase) && chars.all(|c| !c.is_uppercase())
}

/// `MultitokenSpellerFilter` of LanguageTool (6.8, Spanish): the suggestions of the multitoken speller
/// ([Speller::multitoken_suggestions]) for the marked text replace those of the rule; without any, no match. The
/// arguments (`keepSpaces`, `requireRegexp`) are not read by the Java filter in 6.8.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub(crate) struct MultitokenSpeller;

impl MultitokenSpeller {
    fn apply(&self, input: &FilterInput, tagger: &Tagger) -> Option<Vec<String>> {
        // the tokens of the pattern (not the sentence start)
        let tokens: Vec<&Token> = input
            .tokens
            .iter()
            .copied()
            .filter(|x| !x.span().char().is_empty())
            .collect();
        if tokens.iter().all(|x| x.ignore_spelling()) {
            return None;
        }
        let underlined = input.marker_text;
        let mut replacements = input.speller?.multitoken_suggestions(tagger, underlined);
        if replacements.is_empty() {
            return None;
        }
        let is_all_upper = underlined.chars().all(|c| !(c.is_alphabetic() && c.is_lowercase()));
        if underlined.chars().count() > 4 && is_all_upper {
            let mut upper: Vec<String> = Vec::new();
            for replacement in replacements {
                let x = replacement.to_uppercase();
                if !upper.contains(&x) && x != underlined {
                    upper.push(x);
                }
            }
            replacements = upper;
        } else {
            // capitalize at the sentence start, after punctuation marks
            let sentence: Vec<&Token> = input.sentence.iter().collect();
            let mut words_start = 1;
            while words_start < sentence.len()
                && !sentence[words_start]
                    .word()
                    .text()
                    .as_str()
                    .chars()
                    .any(char::is_alphanumeric)
            {
                words_start += 1;
            }
            let first = tokens.first()?;
            let position = sentence.iter().position(|x| std::ptr::eq(*x, *first));
            if position == Some(words_start) {
                let mut capitalized: Vec<String> = Vec::new();
                for replacement in replacements {
                    let x = if replacement == replacement.to_lowercase() {
                        utils::apply_to_first(&replacement, |c| c.to_uppercase().collect())
                    } else {
                        replacement
                    };
                    if !capitalized.contains(&x) && x != underlined {
                        capitalized.push(x);
                    }
                }
                replacements = capitalized;
            }
        }
        if replacements.is_empty() {
            None
        } else {
            Some(replacements)
        }
    }
}

lazy_static! {
    /// `ES_CONTRACTIONS` of `Spanish.adaptSuggestion`.
    static ref ES_CONTRACTIONS: regex::Regex = regex::Regex::new(r"\b([Aa]|[Dd]e) e(l)\b").unwrap();
}

/// `AdaptSuggestionsFilter` (with `Spanish.adaptSuggestion`): "a el" -> "al", "de el" -> "del".
#[derive(Serialize, Deserialize, Debug, Clone)]
pub(crate) struct AdaptSuggestions;

impl AdaptSuggestions {
    fn apply(&self, replacements: Vec<String>) -> Option<Vec<String>> {
        Some(
            replacements
                .into_iter()
                .map(|x| ES_CONTRACTIONS.replace_all(&x, "$1$2").into_owned())
                .collect(),
        )
    }
}

/// `ApostropheTypeFilter`: the match only if the token has (or has not) a typographic apostrophe.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub(crate) struct ApostropheType {
    pub(crate) word_from: TokenRef,
    pub(crate) has_typographical: bool,
}

impl ApostropheType {
    fn apply(&self, input: &FilterInput, replacements: Vec<String>) -> Option<Vec<String>> {
        let token = self.word_from.resolve(input.tokens, input.marker_start)?;
        (has_typographic_apostrophe(input.sentence, token) == self.has_typographical)
            .then(|| replacements)
    }
}

/// `AnalyzedTokenReadings.hasTypographicApostrophe`, set by `SpanishTagger`: the token has `’` and is longer than one
/// char, or comes right after "l" or "d" or right before "s".
fn has_typographic_apostrophe(sentence: &MatchSentence, token: &Token) -> bool {
    let text = token.word().text().as_str();
    if !text.contains('’') {
        return false;
    }
    if text.chars().count() > 1 {
        return true;
    }
    let tokens: Vec<&Token> = sentence.iter().collect();
    let i = match tokens.iter().position(|x| std::ptr::eq(*x, token)) {
        Some(i) => i,
        None => return false,
    };
    let previous = (i > 0 && !token.has_space_before())
        .then(|| tokens[i - 1].word().text().as_str().to_lowercase());
    let next = tokens
        .get(i + 1)
        .filter(|x| !x.has_space_before())
        .map(|x| x.word().text().as_str().to_lowercase());
    matches!(previous.as_deref(), Some("l") | Some("d")) || next.as_deref() == Some("s")
}

/// `SpanishNumberInWordFilter` (`AbstractNumberInWordFilter`): a word with digits ("h0la"), with "o" for "0" or
/// without the digits if that is a correct word, else the spelling suggestions of the word without digits.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub(crate) struct NumberInWord {
    pub(crate) word: GraphId,
}

impl NumberInWord {
    fn apply(&self, input: &FilterInput, tagger: &Tagger) -> Option<Vec<String>> {
        let speller = input.speller?;
        let word = input
            .graph
            .try_by_id(self.word)?
            .tokens(input.sentence)
            .next_back()?
            .word()
            .text()
            .as_str();
        let with_o = word.replace('0', "o");
        let without_digits: String = word.chars().filter(|c| !c.is_ascii_digit()).collect();
        let mut replacements = Vec::new();
        if !speller.is_misspelled(tagger, &with_o) && word != with_o {
            replacements.push(with_o);
        }
        if !speller.is_misspelled(tagger, &without_digits) {
            replacements.push(without_digits.clone());
        }
        if replacements.is_empty() {
            replacements.extend(speller.suggest(tagger, &without_digits));
        }
        (!replacements.is_empty()).then(|| replacements)
    }
}

/// A filter of a rule. New variants go at the end to keep existing binaries valid.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub(crate) enum MatchFilter {
    AdvancedSynthesizer(AdvancedSynthesizer),
    ConfusionCheck(ConfusionCheck),
    PostponedAdjectiveConcordance(PostponedAdjectiveConcordance),
    SuppressMisspelledSuggestions(SuppressMisspelledSuggestions),
    FindSuggestions(FindSuggestions),
    MultitokenSpeller(MultitokenSpeller),
    AdaptSuggestions(AdaptSuggestions),
    ApostropheType(ApostropheType),
    AddCommas(AddCommas),
    DateCheck(DateCheck),
    NewYearDate(NewYearDate),
    NumberInWord(NumberInWord),
}

impl MatchFilter {
    /// Runs the filter on a match. `None` drops the match, otherwise the new replacements; it may
    /// change the message and the start of the match (`changes`).
    pub(crate) fn apply(
        &self,
        input: &FilterInput,
        replacements: Vec<String>,
        changes: &mut FilterChanges,
        tagger: &Tagger,
    ) -> Option<Vec<String>> {
        match self {
            MatchFilter::AdvancedSynthesizer(filter) => {
                filter.apply(input.tokens, input.marker_start, replacements, tagger)
            }
            MatchFilter::ConfusionCheck(filter) => {
                filter.apply(input, replacements, &mut changes.message)
            }
            MatchFilter::PostponedAdjectiveConcordance(filter) => {
                filter.apply(input, changes, tagger)
            }
            MatchFilter::SuppressMisspelledSuggestions(filter) => {
                filter.apply(input, replacements, tagger)
            }
            MatchFilter::FindSuggestions(filter) => filter.apply(input, replacements, tagger),
            MatchFilter::MultitokenSpeller(filter) => filter.apply(input, tagger),
            MatchFilter::AdaptSuggestions(filter) => filter.apply(replacements),
            MatchFilter::ApostropheType(filter) => filter.apply(input, replacements),
            MatchFilter::AddCommas(filter) => filter.apply(input, changes),
            MatchFilter::DateCheck(filter) => filter.apply(input, changes),
            MatchFilter::NewYearDate(filter) => filter.apply(input, replacements, changes),
            MatchFilter::NumberInWord(filter) => filter.apply(input, tagger),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_confusion_pairs() {
        let pairs = ConfusionPairs::parse(
            "# comment\n\necho;hecho;NCMS000\nsolo;sólo;RG\nsolo;solo;AQ0MS0\n",
        )
        .unwrap();
        assert_eq!(pairs.words.len(), 2);
        assert_eq!(
            pairs.words["solo"],
            vec![
                ("sólo".into(), "RG".into()),
                ("solo".into(), "AQ0MS0".into())
            ]
        );
        assert!(ConfusionPairs::parse("echo;hecho").is_err());
    }

    #[test]
    fn diacritics() {
        assert!(has_diacritics("término") && has_diacritics("Ñandú") && has_diacritics("pingüino"));
        assert!(!has_diacritics("hecho"));
    }
}
