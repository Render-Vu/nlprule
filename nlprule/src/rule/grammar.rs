use super::engine::composition::{GraphId, MatchGraph, MatchSentence};
use crate::utils::{self, regex::Regex};
use crate::{tokenizer::tag::Tagger, types::*};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Debug, Serialize, Deserialize, Clone)]
pub enum Conversion {
    Nop,
    AllLower,
    StartLower,
    AllUpper,
    StartUpper,
    /// The case of the matched text: uppercase if it is all uppercase, uppercase first letter if
    /// it starts with one. New variants go at the end to keep existing binaries valid.
    Preserve,
}

impl Conversion {
    /// Converts `input`; `original` is the matched text, for [Conversion::Preserve].
    fn convert(&self, input: &str, original: &str) -> String {
        match &self {
            Conversion::Nop => input.to_string(),
            Conversion::AllLower => input.to_lowercase(),
            Conversion::StartLower => utils::apply_to_first(input, |c| c.to_lowercase().collect()),
            Conversion::AllUpper => input.to_uppercase(),
            Conversion::StartUpper => utils::apply_to_first(input, |c| c.to_uppercase().collect()),
            Conversion::Preserve => {
                if !original.chars().next().map_or(false, char::is_uppercase) {
                    input.to_string()
                } else if original.chars().count() > 1 && utils::is_uppercase(original) {
                    input.to_uppercase()
                } else {
                    utils::apply_to_first(input, |c| c.to_uppercase().collect())
                }
            }
        }
    }
}

/// An example associated with a [Rule][crate::rule::Rule].
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Example {
    pub(crate) text: String,
    pub(crate) suggestion: Option<Suggestion>,
}

impl Example {
    /// Gets the text of this example.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Gets the suggestion for this example.
    /// * If this is `None`, the associated rule should not trigger for this example.
    /// * If it is `Some`, the associated rule should return a suggestion with equivalent range and suggestions.
    pub fn suggestion(&self) -> Option<&Suggestion> {
        self.suggestion.as_ref()
    }
}

/// Synthesis of a match (`postag`, `postag_replace` and a lemma as text of `<match>` in LanguageTool):
/// the forms of the lemma of the matched token with another POS tag, e.g. "Habían" -> "Había".
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct PosReplacer {
    /// The `postag` attribute: with `regex`, a regular expression over the tags of the matched token,
    /// otherwise the tag to synthesize.
    pub(crate) postag: String,
    /// `postag` as a full-match regular expression, if `postag_regexp="yes"`.
    pub(crate) regex: Option<Regex>,
    /// `postag_replace`: replacement of `regex` in the tags of the matched token, which gives the
    /// tag to synthesize (`$1` refers to the first group of `regex`).
    pub(crate) replace: Option<String>,
    /// The text of the match: the lemma to synthesize instead of the lemmas of the matched token.
    pub(crate) lemma: Option<String>,
}

impl PosReplacer {
    /// The synthesized forms, in alphabetical order. Follows `MatchState` of LanguageTool: the tag to
    /// synthesize comes from the tags of the token which match `postag` (joined with `|` if there
    /// are several), with `postag_replace` applied; if no tag matches, it is `postag` itself.
    fn apply(&self, token: &Token, tagger: &Tagger) -> Vec<String> {
        let readings: Vec<&WordData> = token
            .word()
            .tags()
            .iter()
            .filter(|x| !is_special_pos(x.pos().as_str()))
            .collect();
        let lemmas: Vec<&str> = match &self.lemma {
            Some(lemma) => vec![lemma.as_str()],
            None => readings
                .iter()
                .map(|x| x.lemma().as_str())
                .filter(|x| !x.is_empty())
                .collect(),
        };
        // an unknown word stays as it is
        if self.lemma.is_none() && lemmas.is_empty() {
            return vec![token.word().text().as_str().to_string()];
        }

        let synthesize = |accepts: &dyn Fn(&str) -> bool| -> Vec<String> {
            let forms: BTreeSet<&str> = lemmas
                .iter()
                .flat_map(|lemma| tagger.synthesize(lemma, |pos| accepts(pos)))
                .collect();
            forms.into_iter().map(str::to_string).collect()
        };

        let regex = match &self.regex {
            Some(regex) => regex,
            None => return synthesize(&|pos| pos == self.postag),
        };

        let matching: Vec<&str> = readings
            .iter()
            .map(|x| x.pos().as_str())
            .filter(|pos| regex.is_match(pos))
            .collect();
        let target = match (&self.replace, &self.lemma) {
            (None, _) => matching.last().map(|pos| pos.to_string()),
            // with a lemma, only the last matching tag
            (Some(replace), Some(_)) => matching.last().map(|pos| regex.replace_all(pos, replace)),
            (Some(replace), None) if !matching.is_empty() => Some(
                matching
                    .iter()
                    .map(|pos| regex.replace_all(pos, replace))
                    .collect::<Vec<_>>()
                    .join("|"),
            ),
            (Some(_), None) => None,
        };

        match target {
            Some(target) => {
                let target = Regex::new(format!("^(?:{})$", target));
                if target.try_compile().is_err() {
                    return Vec::new();
                }
                synthesize(&|pos| target.is_match(pos))
            }
            None => synthesize(&|pos| regex.is_match(pos)),
        }
    }
}

impl Synthesizer {
    /// `matchPreservesCase` of LanguageTool for the suggestions of a rule: false (the case is not adjusted) if the
    /// first suggestion starts with a match (`\\N` or `<match>`) and one of the matches converts the case.
    // TODO: LanguageTool checks the suggestions in the message and those after it separately
    pub(crate) fn preserves_case(suggesters: &[Synthesizer]) -> bool {
        let first_is_match = suggesters
            .first()
            .and_then(|x| x.parts.first())
            .map_or(false, |x| x.as_match().is_some());
        let converts = suggesters
            .iter()
            .flat_map(|x| x.parts.iter())
            .filter_map(SynthesizerPart::as_match)
            .any(Match::has_conversion);
        !(first_is_match && converts)
    }
}

/// `StringTools.isMixedCase`: not all uppercase, not capitalized, and with an uppercase letter.
fn is_mixed_case(s: &str) -> bool {
    let all_upper = !s.chars().any(char::is_lowercase);
    let mut chars = s.chars();
    let capitalized = chars.next().map_or(false, char::is_uppercase)
        && chars.all(|c| !(c.is_alphabetic() && !c.is_lowercase()));
    !all_upper && !capitalized && s.chars().any(char::is_uppercase)
}

pub(crate) fn is_special_pos(pos: &str) -> bool {
    matches!(pos, "" | "UNKNOWN" | "SENT_START" | "SENT_END")
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Match {
    pub(crate) id: GraphId,
    pub(crate) conversion: Conversion,
    pub(crate) pos_replacer: Option<PosReplacer>,
    pub(crate) regex_replacer: Option<(Regex, String)>,
}

impl Match {
    /// The texts this match stands for: the matched text, or the synthesized forms (none if nothing
    /// could be synthesized, several for e.g. "hubiera" and "hubiese").
    fn apply(&self, sentence: &MatchSentence, graph: &MatchGraph) -> Vec<String> {
        let group = graph.by_id(self.id);
        let text = group.text(sentence);
        let original = text;

        let texts = match (&self.pos_replacer, group.tokens(sentence).next()) {
            (Some(replacer), Some(token)) => replacer.apply(token, sentence.tagger()),
            _ => vec![text.to_string()],
        };

        texts
            .into_iter()
            .map(|text| {
                let text = if let Some((regex, replacement)) = &self.regex_replacer {
                    regex.replace_all(&text, replacement)
                } else {
                    text
                };
                self.conversion.convert(&text, original)
            })
            .collect()
    }

    /// Whether the match converts the case (`Match.convertsCase` of LanguageTool, also with `preserve`): then the
    /// case of the suggestion is not adjusted (`matchPreservesCase`).
    fn has_conversion(&self) -> bool {
        !matches!(self.conversion, Conversion::Nop)
    }
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub enum SynthesizerPart {
    Text(String),
    // Regex with the `fancy_regex` backend is large on the stack
    Match(Box<Match>),
    /// `include_skipped` of LanguageTool: the match followed by the tokens skipped after its element (`true`:
    /// `following`, only the skipped tokens). New variants go at the end.
    MatchSkipped(Box<Match>, bool),
}

/// The tokens skipped after the element `id` (nlprule keeps them in the groups between it and the next element),
/// with the spaces before them, as `MatchState.setToken`; `following` drops the first space.
fn skipped_text(id: GraphId, following: bool, sentence: &MatchSentence, graph: &MatchGraph) -> String {
    let index = graph.get_index(id);
    let next_index = match graph.try_by_id(GraphId(id.0 + 1)) {
        Some(next) => graph
            .groups()
            .iter()
            .position(|x| std::ptr::eq(x, next))
            .unwrap_or(index + 1),
        None => return String::new(),
    };
    let mut out = String::new();
    let mut first = true;
    for group in graph.groups().get(index + 1..next_index).unwrap_or_default() {
        for token in group.tokens(sentence) {
            if token.has_space_before() && !(first && following) {
                out.push(' ');
            }
            out.push_str(token.word().text().as_str());
            first = false;
        }
    }
    out
}

impl SynthesizerPart {
    /// The texts of a match part (see [Match::apply]), with the skipped tokens.
    fn match_texts(&self, sentence: &MatchSentence, graph: &MatchGraph) -> Option<Vec<String>> {
        match self {
            SynthesizerPart::Text(_) => None,
            SynthesizerPart::Match(m) => Some(m.apply(sentence, graph)),
            SynthesizerPart::MatchSkipped(m, following) => {
                let skipped = skipped_text(m.id, *following, sentence, graph);
                let texts = if *following {
                    vec![String::new()]
                } else {
                    m.apply(sentence, graph)
                };
                Some(texts.into_iter().map(|x| x + &skipped).collect())
            }
        }
    }

    fn as_match(&self) -> Option<&Match> {
        match self {
            SynthesizerPart::Text(_) => None,
            SynthesizerPart::Match(m) | SynthesizerPart::MatchSkipped(m, _) => Some(m),
        }
    }
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Synthesizer {
    pub(crate) use_titlecase_adjust: bool,
    pub(crate) parts: Vec<SynthesizerPart>,
}

impl Synthesizer {
    /// The suggestions: one for each combination of the forms of the matches (usually one).
    pub fn apply(
        &self,
        sentence: &MatchSentence,
        graph: &MatchGraph,
        start: GraphId,
        end: GraphId,
    ) -> Vec<String> {
        self.apply_checked(sentence, graph, start, end, None, true)
    }

    /// As [Synthesizer::apply]; with `is_known`, only the forms of the matches it accepts (`suppress_misspelled` of
    /// LanguageTool: a form the tagger does not know is a `<mistake/>` and its suggestion is dropped).
    pub(crate) fn apply_checked(
        &self,
        sentence: &MatchSentence,
        graph: &MatchGraph,
        start: GraphId,
        _end: GraphId,
        is_known: Option<&dyn Fn(&str) -> bool>,
        adjust_case: bool,
    ) -> Vec<String> {
        let mut outputs = vec![String::new()];

        for part in &self.parts {
            match part {
                SynthesizerPart::Text(t) => outputs.iter_mut().for_each(|x| x.push_str(t)),
                _ => {
                    let mut texts = part.match_texts(sentence, graph).unwrap_or_default();
                    if let Some(is_known) = is_known {
                        texts.retain(|text| is_known(text));
                    }
                    outputs = outputs
                        .iter()
                        .flat_map(|x| texts.iter().map(move |text| format!("{}{}", x, text)))
                        .collect();
                }
            }
        }

        outputs
            .iter()
            .map(|x| self.finish(x, sentence, graph, start, _end, adjust_case))
            .collect()
    }

    /// The text of a message: the forms of a match with several are listed with commas, a match
    /// without any keeps the matched text.
    pub fn apply_message(
        &self,
        sentence: &MatchSentence,
        graph: &MatchGraph,
        _start: GraphId,
        _end: GraphId,
    ) -> String {
        let mut output = String::new();

        for part in &self.parts {
            match part {
                SynthesizerPart::Text(t) => output.push_str(t),
                _ => {
                    let texts = part.match_texts(sentence, graph).unwrap_or_default();
                    if texts.is_empty() {
                        let m = part.as_match().expect("a match part");
                        output.push_str(graph.by_id(m.id).text(sentence));
                    } else {
                        output.push_str(&texts.join(", "));
                    }
                }
            }
        }

        // LanguageTool does not adjust the case of the message
        utils::normalize_whitespace(&output)
    }

    /// The case of a suggestion as `PatternRuleMatcher` and `RuleMatch` of LanguageTool: all uppercase if the tokens
    /// from the first marked one to the last matched one are, else uppercase first letter if the first marked token
    /// (after the sentence start) starts with one. `adjust_case` is false for rules whose case comes from their
    /// matches (see [Synthesizer::preserves_case]).
    fn finish(
        &self,
        output: &str,
        sentence: &MatchSentence,
        graph: &MatchGraph,
        start: GraphId,
        end: GraphId,
        adjust_case: bool,
    ) -> String {
        let suggestion = utils::normalize_whitespace(output);
        if !adjust_case || !self.use_titlecase_adjust {
            return suggestion;
        }

        // the tokens from the first marked one (not the sentence start) to the last matched one
        let tokens: Vec<&Token> = graph.groups()[graph.get_index(start)..]
            .iter()
            .flat_map(|x| x.tokens(sentence))
            .filter(|x| !x.word().as_str().is_empty())
            .collect();
        let first_token = match tokens.first() {
            Some(token) => token,
            None => return suggestion,
        };
        let first_text = first_token.word().as_str();

        // `StringTools.isAllUppercase(List)`: all tokens without lowercase letters, not all without letters
        let all_upper = tokens.iter().all(|x| !x.word().as_str().chars().any(char::is_lowercase))
            && tokens.iter().any(|x| x.word().as_str().chars().any(char::is_alphabetic))
            // one-char words (A, J', L') are not enough
            && (first_text.replace('\'', "").chars().count() > 1 || tokens.len() > 1);
        if all_upper && !(is_mixed_case(&suggestion) && !suggestion.contains(' ')) {
            // do not create a suggestion equal to the marked text
            let marked = sentence.slice(crate::types::Span::from_positions(
                graph.by_id(start).span.start(),
                graph.by_id(end).span.end(),
            ));
            let upper = suggestion.to_uppercase();
            if marked != upper {
                return upper;
            }
            return suggestion;
        }

        if first_text.chars().next().map_or(false, char::is_uppercase) {
            // a filter fills the placeholder later: the case goes in the placeholder
            if let Some(rest) = suggestion.strip_prefix("{suggestion}") {
                return format!("{{Suggestion}}{}", rest);
            }
            utils::apply_to_first(&suggestion, |x| x.to_uppercase().collect())
        } else {
            suggestion
        }
    }
}
