//! Rules implemented in Rust instead of LanguageTool XML: checks which LanguageTool implements in Java
//! and are therefore not part of the binaries (missing opening question marks, repeated words, ...).
//!
//! Only Spanish is supported. Rule IDs, categories, messages and exceptions follow LanguageTool, so clients
//! can disable the rules in the same way. They are not serialized: [NativeRules] is built in code, with an
//! optional list of simple replacements in the format of LanguageTool's `replace.txt` and an optional
//! [Speller] (`MORFOLOGIK_RULE_ES`).

use crate::{
    spell::Speller,
    types::{Position, Sentence, Span, Suggestion, Token},
    Rules, Tokenizer,
};
use std::{
    collections::HashMap,
    io::{self, BufRead},
};

/// The ID of the simple replacement rule. Each suggestion carries `ES_SIMPLE_REPLACE_SIMPLE_<WORD>`
/// as ID, as in LanguageTool; this prefix designates all of them.
pub const SIMPLE_REPLACE_ID: &str = "ES_SIMPLE_REPLACE_SIMPLE";

/// The ID of the spelling rule.
pub const SPELLING_ID: &str = "MORFOLOGIK_RULE_ES";

/// Words which LanguageTool does not report when repeated (`SpanishWordRepeatRule`), e.g. "no no".
const REPEAT_EXCEPTIONS: &[&str] = &[
    "no", "muy", "el", "se", "sí", "te", "me", "sólo", "he", "je", "ja",
];

/// Tokens skipped at the start of a sentence to find its first word.
const OPENING: &[&str] = &["¿", "¡", "«", "\"", "“", "‘", "'", "(", "["];

/// Tokens skipped at the end of a sentence to find its final punctuation.
const CLOSING: &[&str] = &[")", "]", "»", "\"", "”", "’", "'"];

/// Sentences starting with these tokens are list items, their case is not checked.
const LIST_MARKERS: &[&str] = &["-", "–", "—", "*", "•"];

fn text<'a>(token: &'a Token) -> &'a str {
    token.word().text().as_str()
}

fn is_word(text: &str) -> bool {
    !text.is_empty() && text.chars().all(char::is_alphabetic)
}

fn starts_with_letter(text: &str) -> bool {
    text.chars().next().map_or(false, char::is_alphabetic)
}

/// The text between two tokens of the sentence.
fn gap<'s>(sentence: &'s Sentence, a: &Token, b: &Token) -> &'s str {
    let offset = sentence.span().byte().start;
    &sentence.text()[a.span().byte().end - offset..b.span().byte().start - offset]
}

/// Whether `gap` consists of spaces only (no line breaks or tabs).
fn is_spaces(gap: &str) -> bool {
    !gap.is_empty() && gap.chars().all(|c| c == ' ')
}

fn suggestion(
    category: &str,
    id: &str,
    message: impl Into<String>,
    start: Position,
    end: Position,
    replacements: Vec<String>,
) -> Suggestion {
    Suggestion::new(
        format!("{}/{}/0", category, id),
        message.into(),
        Span::from_positions(start, end),
        replacements,
    )
}

fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    let mut out = String::with_capacity(word.len());
    if let Some(c) = chars.next() {
        out.extend(c.to_uppercase());
    }
    out.extend(chars);
    out
}

/// Applies the case of `word` (all uppercase or capitalized) to `replacement`.
fn match_case(word: &str, replacement: &str) -> String {
    let mut chars = word.chars();
    let first_upper = chars.next().map_or(false, char::is_uppercase);
    let rest: Vec<char> = chars.collect();

    if first_upper && !rest.is_empty() && rest.iter().all(|c| !c.is_lowercase()) {
        replacement.to_uppercase()
    } else if first_upper {
        capitalize(replacement)
    } else {
        replacement.to_string()
    }
}

/// A set of rules implemented in Rust, see the [module documentation](self).
#[derive(Debug, Clone, Default)]
pub struct NativeRules {
    /// Lowercase word -> replacements, from `replace.txt`.
    replacements: HashMap<String, Vec<String>>,
    speller: Option<Speller>,
}

impl NativeRules {
    /// The Spanish rules, without simple replacements.
    pub fn spanish() -> Self {
        NativeRules::default()
    }

    /// Adds simple replacements (`ES_SIMPLE_REPLACE_SIMPLE`) in the format of LanguageTool's `replace.txt`:
    /// one `wrong|variant=suggestion|other suggestion` entry per line, `#` starts a comment.
    /// Words are matched case-insensitively.
    pub fn with_replacements<R: BufRead>(mut self, reader: R) -> io::Result<Self> {
        for line in reader.lines() {
            let line = line?;
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }

            let (words, suggestions) = line.split_once('=').ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("expected `word=replacement`, got {:?}", line),
                )
            })?;
            let suggestions: Vec<String> = suggestions.split('|').map(str::to_string).collect();

            for word in words.split('|') {
                self.replacements
                    .insert(word.to_lowercase(), suggestions.clone());
            }
        }

        Ok(self)
    }

    /// Adds the spelling rule (`MORFOLOGIK_RULE_ES`).
    pub fn with_speller(mut self, speller: Speller) -> Self {
        self.speller = Some(speller);
        self
    }

    /// The number of words with simple replacements.
    pub fn n_replacements(&self) -> usize {
        self.replacements.len()
    }

    /// The IDs of the rules (for the simple replacements, [SIMPLE_REPLACE_ID] if any are loaded).
    pub fn rule_ids(&self) -> Vec<&'static str> {
        let mut ids = vec![
            "ES_QUESTION_MARK",
            "UPPERCASE_SENTENCE_START",
            "SPANISH_WORD_REPEAT_RULE",
            "COMMA_PARENTHESIS_WHITESPACE",
            "WHITESPACE_RULE",
        ];
        if !self.replacements.is_empty() {
            ids.push(SIMPLE_REPLACE_ID);
        }
        if self.speller.is_some() {
            ids.push(SPELLING_ID);
        }
        ids
    }

    /// Checks the sentence.
    pub fn apply(&self, sentence: &Sentence) -> Vec<Suggestion> {
        let mut output = Vec::new();

        question_mark(sentence, &mut output);
        uppercase_sentence_start(sentence, &mut output);
        word_repeat(sentence, &mut output);
        comma_parenthesis_whitespace(sentence, &mut output);
        whitespace(sentence, &mut output);
        self.simple_replace(sentence, &mut output);
        let spelling = self.spelling(sentence);
        add_spelling(&mut output, spelling);

        output.sort_by_key(|suggestion| suggestion.span().char().start);
        output
    }

    /// Checks the sentence with the XML `rules` and these rules. Suggestions are sorted by position, those of the
    /// XML rules first at the same position. As in LanguageTool, a misspelling is not reported where another rule
    /// reports something.
    pub fn apply_with(&self, sentence: &Sentence, rules: &Rules) -> Vec<Suggestion> {
        let mut output = rules.apply(sentence);
        let (spelling, other): (Vec<Suggestion>, Vec<Suggestion>) =
            self.apply(sentence).into_iter().partition(is_spelling);
        output.extend(other);
        add_spelling(&mut output, spelling);

        output.sort_by_key(|suggestion| suggestion.span().char().start);
        output
    }

    /// Tokenizes the text and checks every sentence.
    pub fn suggest(&self, text: &str, tokenizer: &Tokenizer) -> Vec<Suggestion> {
        tokenizer
            .pipe(text)
            .flat_map(|sentence| self.apply(&sentence))
            .collect()
    }

    /// `MORFOLOGIK_RULE_ES`: words which are not in the dictionary.
    fn spelling(&self, sentence: &Sentence) -> Vec<Suggestion> {
        let speller = match &self.speller {
            Some(speller) => speller,
            None => return Vec::new(),
        };
        let tagger = sentence.tagger();

        let tokens = sentence.tokens();

        tokens
            .iter()
            .enumerate()
            .filter(|(i, token)| {
                // single letters which are not words are initials, abbreviations or variables
                text(token).chars().nth(1).is_some()
                    && !is_abbreviation(tokens, *i)
                    && !is_in_code_like_chunk(sentence, token)
                    && speller.is_misspelled(tagger, text(token))
            })
            .map(|(_, token)| {
                suggestion(
                    "TYPOS",
                    SPELLING_ID,
                    "Se ha encontrado un posible error ortográfico.",
                    token.span().start(),
                    token.span().end(),
                    speller.suggest(tagger, text(token)),
                )
            })
            .collect()
    }

    /// `ES_SIMPLE_REPLACE_SIMPLE`: words from `replace.txt`.
    fn simple_replace(&self, sentence: &Sentence, output: &mut Vec<Suggestion>) {
        if self.replacements.is_empty() {
            return;
        }

        for token in sentence.tokens() {
            let word = text(token);
            if !is_word(word) {
                continue;
            }

            let lower = word.to_lowercase();
            if let Some(suggestions) = self.replacements.get(&lower) {
                let replacements: Vec<String> =
                    suggestions.iter().map(|s| match_case(word, s)).collect();

                output.push(suggestion(
                    "TYPOS",
                    &format!("{}_{}", SIMPLE_REPLACE_ID, lower.to_uppercase()),
                    format!("¿Quería decir «{}»?", suggestions[0]),
                    token.span().start(),
                    token.span().end(),
                    replacements,
                ));
            }
        }
    }
}

/// Whether the token is followed by a period which does not end the sentence ("p. ej. los", "el núm. de"): the
/// SRX rules of the segmentation do not break after abbreviations, so this marks them.
fn is_abbreviation(tokens: &[Token], i: usize) -> bool {
    match (tokens.get(i + 1), tokens.get(i + 2)) {
        (Some(period), Some(_)) => text(period) == "." && !period.has_space_before(),
        _ => false,
    }
}

/// Whether the token is part of a run of non-space characters with more than words in it, like a file name
/// (`README.md`, `chip/libc.c`), a version (`v0.3`) or inline code (`` `toml` ``): the tokenizer splits these, but
/// their parts are not words to spell check. Punctuation at the start or end of the run does not count.
fn is_in_code_like_chunk(sentence: &Sentence, token: &Token) -> bool {
    let text = sentence.text();
    let offset = sentence.span().byte().start;
    let (start, end) = (
        token.span().byte().start - offset,
        token.span().byte().end - offset,
    );
    let chunk_start = text[..start]
        .char_indices()
        .rev()
        .find(|(_, c)| c.is_whitespace())
        .map_or(0, |(i, c)| i + c.len_utf8());
    let chunk_end = text[end..]
        .find(char::is_whitespace)
        .map_or(text.len(), |i| end + i);

    text[chunk_start..chunk_end]
        .trim_start_matches(|c: char| "¿¡«\"“‘'([".contains(c))
        .trim_end_matches(|c: char| ".,;:!?»\"”’')]…".contains(c))
        .chars()
        .any(|c| !(c.is_alphabetic() || matches!(c, '-' | '\'' | '’' | '·')))
}

fn is_spelling(suggestion: &Suggestion) -> bool {
    suggestion.source().split('/').nth(1) == Some(SPELLING_ID)
}

/// Adds the `spelling` suggestions which do not overlap any suggestion in `output`.
fn add_spelling(output: &mut Vec<Suggestion>, spelling: Vec<Suggestion>) {
    for misspelling in spelling {
        let span = misspelling.span().char();
        let overlaps = output.iter().any(|other| {
            let other = other.span().char();
            other.start < span.end && span.start < other.end
        });
        if !overlaps {
            output.push(misspelling);
        }
    }
}

/// `ES_QUESTION_MARK`: a question (exclamation) without `¿` (`¡`); the sign is added before the first word.
fn question_mark(sentence: &Sentence, output: &mut Vec<Suggestion>) {
    let tokens = sentence.tokens();

    let last = match tokens.iter().rev().find(|t| !CLOSING.contains(&text(t))) {
        Some(token) => text(token),
        None => return,
    };
    let opening = if last == "?" {
        '¿'
    } else if last == "!" {
        '¡'
    } else {
        return;
    };
    if sentence.text().contains(opening) {
        return;
    }

    let first = match tokens
        .iter()
        .find(|t| text(t).chars().any(char::is_alphanumeric))
    {
        Some(token) => token,
        None => return,
    };

    output.push(suggestion(
        "TYPOGRAPHY",
        "ES_QUESTION_MARK",
        format!("Símbolo desparejado: Parece que falta un ‘{}’", opening),
        first.span().start(),
        first.span().end(),
        vec![format!("{}{}", opening, text(first))],
    ));
}

/// `UPPERCASE_SENTENCE_START`: the first word of a sentence starts in lowercase.
fn uppercase_sentence_start(sentence: &Sentence, output: &mut Vec<Suggestion>) {
    let tokens = sentence.tokens();
    let i = match tokens.iter().position(|t| !OPENING.contains(&text(t))) {
        Some(i) => i,
        None => return,
    };
    let token = &tokens[i];
    let word = text(token);

    if LIST_MARKERS.contains(&word) || !is_word(word) {
        return;
    }
    let mut chars = word.chars();
    if !chars.next().map_or(false, char::is_lowercase) || chars.any(char::is_uppercase) {
        // already capitalized, or mixed case like "iPhone"
        return;
    }
    // enumerations like "a)" or "b."
    if word.chars().count() == 1 {
        if let Some(next) = tokens.get(i + 1) {
            if !next.has_space_before() && (text(next) == ")" || text(next) == ".") {
                return;
            }
        }
    }
    // LanguageTool reports unknown words ("cpal", "kasa") as misspellings instead
    if !sentence.tagger().is_known_form(word) {
        return;
    }

    output.push(suggestion(
        "CASING",
        "UPPERCASE_SENTENCE_START",
        "Esta frase no empieza con mayúscula.",
        token.span().start(),
        token.span().end(),
        vec![capitalize(word)],
    ));
}

/// `SPANISH_WORD_REPEAT_RULE`: the same word twice in a row.
fn word_repeat(sentence: &Sentence, output: &mut Vec<Suggestion>) {
    let tokens = sentence.tokens();
    let mut i = 1;

    while i < tokens.len() {
        let (a, b) = (&tokens[i - 1], &tokens[i]);
        let lower = text(a).to_lowercase();

        if is_word(text(a))
            && is_spaces(gap(sentence, a, b))
            && text(b).to_lowercase() == lower
            && !REPEAT_EXCEPTIONS.contains(&lower.as_str())
        {
            output.push(suggestion(
                "MISC",
                "SPANISH_WORD_REPEAT_RULE",
                "Posible error: repetición de una palabra",
                a.span().start(),
                b.span().end(),
                vec![text(a).to_string()],
            ));
            // "y y y" is reported once
            i += 2;
        } else {
            i += 1;
        }
    }
}

/// `COMMA_PARENTHESIS_WHITESPACE`: a space before a comma, period or closing parenthesis, after an opening
/// parenthesis, or a missing space after a comma.
fn comma_parenthesis_whitespace(sentence: &Sentence, output: &mut Vec<Suggestion>) {
    let tokens = sentence.tokens();

    for i in 0..tokens.len() {
        let token = &tokens[i];
        let next = tokens.get(i + 1);
        let next_is_glued = next.map_or(false, |next| !next.has_space_before());
        let mut reported_space_before = false;

        if i > 0 && is_spaces(gap(sentence, &tokens[i - 1], token)) {
            let prev = &tokens[i - 1];
            let message = match text(token) {
                "," => {
                    Some("Se deja un espacio después de coma y nunca antes del signo ortográfico.")
                }
                ")" if text(prev) != "(" => {
                    Some("No se deja un espacio antes de un paréntesis derecho.")
                }
                // not an ellipsis (" ...") or a decimal (" .5")
                "." if !next_is_glued => Some("No se deja un espacio antes del punto."),
                _ => None,
            };

            if let Some(message) = message {
                // "Hola ,adiós" -> "Hola, adiós"
                let replacement = if text(token) == ","
                    && next_is_glued
                    && next.map_or(false, |n| starts_with_letter(text(n)))
                {
                    ", ".to_string()
                } else {
                    text(token).to_string()
                };

                output.push(suggestion(
                    "TYPOGRAPHY",
                    "COMMA_PARENTHESIS_WHITESPACE",
                    message,
                    prev.span().end(),
                    token.span().end(),
                    vec![replacement],
                ));
                reported_space_before = true;
            }
        }

        if let Some(next) = next {
            if text(token) == "(" && is_spaces(gap(sentence, token, next)) && text(next) != ")" {
                output.push(suggestion(
                    "TYPOGRAPHY",
                    "COMMA_PARENTHESIS_WHITESPACE",
                    "No se deja un espacio después de un paréntesis izquierdo.",
                    token.span().start(),
                    next.span().start(),
                    vec!["(".to_string()],
                ));
            }

            let next_text = text(next);
            if text(token) == ","
                && !reported_space_before
                && !next.has_space_before()
                && (starts_with_letter(next_text) || next_text == "¿" || next_text == "¡")
            {
                output.push(suggestion(
                    "TYPOGRAPHY",
                    "COMMA_PARENTHESIS_WHITESPACE",
                    "Deje un espacio después de coma.",
                    token.span().start(),
                    next.span().end(),
                    vec![format!(", {}", next_text)],
                ));
            }
        }
    }
}

/// `WHITESPACE_RULE`: several spaces between two tokens of a sentence.
fn whitespace(sentence: &Sentence, output: &mut Vec<Suggestion>) {
    for pair in sentence.tokens().windows(2) {
        let gap = gap(sentence, &pair[0], &pair[1]);

        if gap.len() >= 2 && is_spaces(gap) {
            output.push(suggestion(
                "TYPOGRAPHY",
                "WHITESPACE_RULE",
                "Posible error tipográfico: múltiples espacios en blanco",
                pair[0].span().end(),
                pair[1].span().start(),
                vec![" ".to_string()],
            ));
        }
    }
}
