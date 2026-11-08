//! Sentence segmentation with SRX rules.
//!
//! Replaces `srx::Rules` (srx 0.1.4) at runtime, with the same serialized form, so existing binaries load
//! unchanged. srx compiles each rule into one regex `before_break(after_break)` and takes the start of the
//! *first* capture group as the break position. Many LanguageTool rules have groups in `before_break`
//! (e.g. `\b(s|ca)\.[\s]` or the list of abbreviations), so their "no break" applied at the wrong position
//! and abbreviations or an ellipsis followed by lowercase split sentences ("el Sr. | García"). Here the break
//! position is the start of the `after_break` group, found by parsing the pattern.

use regex::Regex;
use regex_syntax_08::ast::{parse::Parser, Ast, GroupKind};
use serde::{Deserialize, Serialize};
use std::ops::Range;

/// The index of the `after_break` capture group in a pattern `before_break(after_break)`: the last group
/// at the top level. Falls back to 1 (what srx uses) if the pattern has another shape.
fn break_group(pattern: &str) -> usize {
    let parsed = match Parser::new().parse(pattern) {
        Ok(ast) => ast,
        Err(_) => return 1,
    };

    let mut ast = &parsed;
    loop {
        ast = match ast {
            Ast::Group(group) => {
                return match &group.kind {
                    GroupKind::CaptureIndex(index) => *index as usize,
                    GroupKind::CaptureName { name, .. } => name.index as usize,
                    GroupKind::NonCapturing(_) => 1,
                }
            }
            Ast::Concat(concat) => match concat.asts.last() {
                Some(last) => last,
                None => return 1,
            },
            // `before_break` with a top level `|`: the group is in the last alternative
            Ast::Alternation(alternation) => match alternation.asts.last() {
                Some(last) => last,
                None => return 1,
            },
            _ => return 1,
        };
    }
}

#[derive(Debug, Clone)]
struct Rule {
    regex: Regex,
    /// The capture group whose start is the break position.
    group: usize,
    do_break: bool,
}

impl Rule {
    /// All byte indices at which this rule matches. Like srx, does not find overlapping matches.
    fn match_indices<'a>(&'a self, text: &'a str) -> impl Iterator<Item = usize> + 'a {
        self.regex
            .captures_iter(text)
            .filter_map(move |captures| captures.get(self.group).map(|m| m.start()))
    }
}

/// The serialized form, the same as `srx::Rules`.
#[derive(Serialize, Deserialize)]
struct RuleFields {
    regex: String,
    do_break: bool,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct SentencizerFields {
    rules: Vec<RuleFields>,
}

impl From<SentencizerFields> for Sentencizer {
    fn from(data: SentencizerFields) -> Self {
        Sentencizer {
            rules: data
                .rules
                .into_iter()
                .map(|rule| Rule {
                    group: break_group(&rule.regex),
                    regex: Regex::new(&rule.regex).expect("SRX regexes are valid"),
                    do_break: rule.do_break,
                })
                .collect(),
        }
    }
}

impl From<Sentencizer> for SentencizerFields {
    fn from(sentencizer: Sentencizer) -> Self {
        SentencizerFields {
            rules: sentencizer
                .rules
                .into_iter()
                .map(|rule| RuleFields {
                    regex: rule.regex.as_str().to_string(),
                    do_break: rule.do_break,
                })
                .collect(),
        }
    }
}

/// An ordered set of SRX rules. Rules are executed in order; once a rule matches at an index, no other rule
/// can match there. Each rule either breaks (splits the text at this index) or prevents breaking.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(from = "SentencizerFields", into = "SentencizerFields")]
pub(crate) struct Sentencizer {
    rules: Vec<Rule>,
}

impl Sentencizer {
    /// The byte ranges of the sentences. Guaranteed to be at character bounds.
    pub(crate) fn split_ranges(&self, text: &str) -> Vec<Range<usize>> {
        let mut segments = Vec::new();
        let mut masked_bytes: Vec<Option<bool>> = vec![None; text.len()];

        'outer: for rule in &self.rules {
            for byte_index in rule.match_indices(text) {
                if byte_index >= text.len() {
                    continue 'outer;
                }

                if masked_bytes[byte_index].is_none() {
                    masked_bytes[byte_index] = Some(rule.do_break);
                }
            }
        }

        let mut prev_byte_pos = 0;

        for (byte_pos, _) in text.char_indices() {
            if let Some(true) = masked_bytes[byte_pos] {
                segments.push(prev_byte_pos..byte_pos);
                prev_byte_pos = byte_pos;
            }
        }

        // the trailing element is not required to be followed by a break
        if text[prev_byte_pos..].chars().next().is_some() {
            segments.push(prev_byte_pos..text.len());
        }

        segments
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_break_group() {
        assert_eq!(break_group(r"\.\s(\p{Lu})"), 1);
        assert_eq!(break_group(r"\b(s|ca)\.[\s]([XIV]+\b)"), 2);
        assert_eq!(break_group(r"[^\s](\.\.\.|…)[\s](\p{Ll})"), 2);
        assert_eq!(break_group(r"(?:a|b)\.\s()"), 1);
        assert_eq!(break_group(r"(\p{Lu})"), 1);
        assert_eq!(break_group(r"a|(b)c(d(e))"), 2);
    }
}
