# Unreleased (fork)

## New features

- Grammar-aware word completion in the new `complete` module: prefix search over the tagger FST,
  expected part-of-speech tags inferred from the preceding words (Spanish EAGLES agreement rules),
  optional frequency ranking and optional validation of candidates with the rules.
- `Tagger::words_with_prefix` and `Tagger::is_known_form`.
- `complete` CLI (`--features bin`) and the `nlprule-server` crate (LanguageTool-compatible `/v2/check` and `/complete`).
- `scripts/download_es.sh` to fetch the Spanish binaries.
- `bench/es`: quality benchmark against LanguageTool over the same `/v2/check` API (75 sentences,
  12 completion cases), with a saved baseline and regression exit code. `nlprule-server` gets `/rules`.
- Spanish binaries compiled from LanguageTool 6.6 in `binaries/es/` (installed by `scripts/download_es.sh`):
  698 disambiguation rules, 1179 grammar rules; benchmark detection 17/56 -> 26/56 (coverage of LanguageTool
  35 % -> 54 %), no new false positives. Build tooling updated for current LanguageTool XML (entities,
  style.xml, `*_custom.txt`, `;` in multiwords, new attributes, examples in antipatterns, `skip_unsupported`
  disambiguation rules). The `compile`, `test`, `test_disambiguation` and `run` bins build again.
- `emacs/nlprule-complete.el`: a `completion-at-point` function and minor mode for corfu (or any capf frontend)
  backed by `/complete`, keeping the server ranking, re-querying while typing, with ERT tests.
- `nlprule::native`: Spanish rules implemented in Rust for checks LanguageTool codes in Java, with
  LanguageTool's IDs, categories, messages and exceptions: `ES_QUESTION_MARK`, `UPPERCASE_SENTENCE_START`,
  `SPANISH_WORD_REPEAT_RULE`, `COMMA_PARENTHESIS_WHITESPACE`, `WHITESPACE_RULE` and `ES_SIMPLE_REPLACE_SIMPLE`
  (LanguageTool's `replace.txt`, in `binaries/es/es_replace.txt`). `nlprule-server` applies them for Spanish
  (`--replace`, default `es_replace.txt` next to the rules binary). Benchmark detection 26/56 -> 32/56
  (coverage of LanguageTool 54 % -> 67 %), no false positives.
- Spell checking (`nlprule::spell`, rule `MORFOLOGIK_RULE_ES` of `nlprule::native`) over the tagger dictionary,
  which is the dictionary LanguageTool's Spanish speller uses, plus its `spelling.txt`, `prohibit.txt` and
  `ignore.txt`. Suggestions follow the speller settings of `es-ES.info` (case, diacritics and b/v, y/i, g/j
  are free, replacement pairs like ll/y, edit distance 1 then 2) and are ranked by the frequency classes of
  the dictionary (`binaries/es/es_freq.txt.gz`, made with `build/dict_frequencies.py`); for most words checked
  they are LanguageTool's, in the same order. Not reported: words where another rule reports something, file
  names, versions and inline code, abbreviations, single letters. Benchmark detection 32/56 -> 38/56, no false
  positives. `nlprule-server` loads the lists and the frequencies from next to the rules binary.
- Synthesis of forms, as LanguageTool's synthesizer but over the tagger dictionary: `Tagger::synthesize`
  (forms of a lemma whose POS tag satisfies a predicate) and `Tagger::prepare_synthesis`, backed by an index
  of the forms of each lemma built on first use (varint-coded differences of word IDs: ~4.5 MB and ~0.1 s
  for Spanish). Grammar rules can now use `postag`, `postag_regexp`, `postag_replace` and a lemma as text
  in `<match>` (232 more Spanish rules: haber impersonal, determiner-noun agreement, "detrás mío", ...); a
  match with several forms gives one suggestion each, like "hubiera" and "hubiese". `case_conversion="preserve"`
  is implemented (`Conversion::Preserve`). `nlprule-server` builds the index at startup.
- Spanish binaries compiled from LanguageTool 6.8 (706 disambiguation rules, 1410 grammar rules). Benchmark
  detection 38/56 -> 45/56 (coverage of LanguageTool 79 % -> 94 %), no false positives.
- Rule filters (`<filter>`, LanguageTool's `RuleFilter` classes) in `nlprule::rule::match_filter`, starting
  with `AdvancedSynthesizerFilter` (the lemma of one token synthesized with the POS tag of another, into
  `{suggestion}`): 10 more Spanish rules (`AGREEMENT_DET_GN`, `CONCORDANCIAS_ATRIBUTO`, `AGREEMENT_ORDINALS`).
  Rules with only a message, without suggestions, are compiled too (25 Spanish rules: impossible dates,
  roman numerals, ...), and so are their examples without `correction` (they check where the rule warns).
  The rules binary keeps the filters in a section after the rules, so existing binaries (also upstream's)
  still load and older code still reads the new ones. 1443 Spanish grammar rules.
- `nlprule::native` resolves overlapping suggestions of the XML and native rules as LanguageTool
  (`SameRuleGroupFilter` and `CleanOverlappingFilter` with the rule priorities of LanguageTool's Spanish
  module), instead of nlprule's "the later rule wins" (`Rules::apply`, unchanged); new `Rules::apply_all`
  returns the suggestions of every rule without removing overlaps. Benchmark detection 45/56 -> 47/56
  (coverage of LanguageTool 94 % -> 98 %), with the expected correction 41/56 -> 44/56, no false positives.
- `nlprule-server`: `subId` counts from 1 as in LanguageTool, and rules coded in Java there have none.
- Personal dictionary for the spell checker: `spell::PersonalDictionary` (`Speller::with_personal`), a
  shared handle whose words can change while the speller is in use; they are correct, also over
  `prohibit.txt`, and are suggested. A lowercase word is accepted in any case, others as written or in
  uppercase. `spell::read_words` reads word lists, also aspell personal dictionaries (`.pws`).
  `nlprule-server --dictionary` (repeatable) reads them again when they change, so the editor's "add word"
  (e.g. `zg` in Doom Emacs, spell-fu) works for both spell checkers; `GET /v2/words` lists the words.
- Synonyms inflected like the word they replace: `thesaurus::Thesaurus` reads thesauri in the MyThes format
  of LibreOffice (UTF-8 or ISO-8859-1) and `Thesaurus::lookup` takes a token of a disambiguated sentence,
  looks up the lemma of each reading and synthesizes each synonym with its tag ("corrieron" -> "anduvieron"),
  dropping those without that form (which drops other parts of speech). Gender and number left open by the
  word come from the context (the agreement rules of `complete::context`), nouns of the other gender are
  flagged, pronominal verbs get their clitic ("vino" -> "se presentó"), verb phrases inflect their verb
  ("parió" -> "dio a luz") and the case of the word is kept. Antonyms marked `(Antónimo)` are returned apart.
  The Spanish thesaurus of LibreOffice (OpenThesaurus-es, LGPL-2.1) is in `binaries/es/es_thesaurus.txt.gz`.
  `nlprule-server` serves `/synonyms` (`--thesaurus`, default `es_thesaurus.txt` next to the rules binary;
  ~5 MB) and `emacs/nlprule-synonyms.el` replaces the word at point with one.

## Fixes

- Unification uses only the readings of a token which match its pattern token (in an `<and>` group, its
  first token), as LanguageTool: "Art + Nom/Adj = Nom" removed the adjective reading of "la envolvente"
  because the adjective reading agreed with the article, and agreement rules then reported it.
- Rules with the `picky` tag and rules with `min_prev_matches` (style repetitions) are disabled by default,
  as in LanguageTool's default level: they reported dashes, quotes and repeated words LanguageTool does
  not report (~760 warnings over 220 KB of technical documents).
- Completion: the boost of a grammatical cue (imperfect subjunctive after "si") now always wins over
  frequency; with frequencies "si nosotros escrib" ranked "escribimos" first.
- Sentence segmentation: srx 0.1.4 took the first capture group of `before_break(after_break)` as the break
  position, so the many LanguageTool SRX rules with groups in `before_break` applied at the wrong position:
  abbreviations ("Sr.", "núm.", "aprox.", "p. ej.") and an ellipsis followed by lowercase split sentences,
  and some real sentence ends were not split. The tokenizer now segments with its own `Sentencizer`, which
  reads the same serialized rules and breaks at the `after_break` group. Binaries are unchanged.

## Internal improvements

- Compact in-memory tagger: words are looked up in the FST of the binary instead of a `BiMap<String, _>`,
  word strings live in one buffer and the (lemma, POS) pairs in one flat vector. The Spanish tokenizer
  takes ~165 MB instead of ~710 MB (English: 59 MB instead of 127 MB) and loads in about half the time.
  The binary format is unchanged.
- The multiword tagger uses an Aho-Corasick NFA instead of a DFA (~3 MB instead of ~25 MB for Spanish).
- `nlprule-server` returns the memory freed after loading to the OS (glibc `malloc_trim`).

# 0.6.4

## Internal improvements

- Decrease time it takes to load the `Tokenizer` by ~ 40% (#70).
- Tag lookup is backed by a vector instead of a hashmap now.

## Breaking changes

- The tagger now returns iterators over tags instead of allocating a vector.
- Remove `get_group_members` function.

# 0.6.3

## Fixes

- Fix a bug where calling `Rule::suggest` in parallel across threads would cause a panic (#68, thanks @drahnr!)

# 0.6.2

## Internal improvements

Speed up loading the `Tokenizer` by ~ 25% (#66).

# 0.6.1

## Fixes

- Build Python wheels in container for full manylinux2014 compliance, now works for glibc 2.17 and above (thanks @dvwright!)
- Speed up loading the `Tokenizer` by avoiding an allocation (thanks @drahnr!)

# 0.6.0

## Fixes

- Fix a significant bug where text with multiple sentences would sometimes cause an error if one of the latter sentences matches some pattern (#61, #63, thanks @drahnr!).

## Breaking changes

- Remove `multiword_tags` on tokens (now part of the regular tags).
- Make fields of the `Word` private and add getter methods.
- `Word` constructor is now called `new` instead of `new_with_tags`.

## New features

- Adds `as_str` convenience method to multiple structs (`WordId`, `PosId`, `Word`).

# 0.5.3

- Restore `FromIterator` and `IntoIterator` impl on `Rules` (#58, thanks @drahnr!)
- Add `Clone` derives on `Tokenizer` and `Rules` (and, accordingly, on their fields)

# 0.5.1

## Breaking changes

- Changes the focus from `Vec<Token>` to `Sentence` (#54). `pipe` and `sentencize` return iterators over `Sentence` / `IncompleteSentence` now.
- Removes the special `SENT_START` token (now only used internally). Each token corresponds to at least one character in the input text now.
- Makes the fields of `Token` and `IncompleteToken` private and adds getter methods (#54).
- `char_span` and `byte_span` are replaced by a `Span` struct which keeps track of char and byte indices at the same time (#54). To e.g. get the byte range, use `token.span().byte()`.
- Spans are relative to the input text now, not anymore to sentence boundaries (#53, thanks @drahnr!).

## New features

- The regex backend can now be chosen from Oniguruma or fancy-regex with the features `regex-onig` and `regex-fancy`. `regex-onig` is the default.
- nlprule now compiles to WebAssembly. WebAssembly support is guaranteed for future versions and tested in CI.
- A new selector API to select individual rules (details documented in `nlprule::rule::id`). For example:

```rust
use nlprule::{Tokenizer, Rules, rule::id::Category};
use std::convert::TryInto;

let mut rules = Rules::new("path/to/en_rules.bin")?;

// disable rules named "confusion_due_do" in category "confused_words"
rules
   .select_mut(
       &Category::new("confused_words")
           .join("confusion_due_do")
           .into(),
   )
   .for_each(|rule| rule.disable());

// disable all grammar rules
rules
   .select_mut(&Category::new("grammar").into())
   .for_each(|rule| rule.disable());

// a string syntax where slashes are the separator is also supported
rules
    .select_mut(&"confused_words/confusion_due_do".try_into()?)
    .for_each(|rule| rule.enable());
```

# 0.4.6

## Breaking changes

- `.validate()` in `nlprule-build` now returns a `Result<()>` to encourage calling it after `.postprocess()`.

## Fixes

- Fixes an error where `Cursor` position in `nlprule-build` was not reset appropriately.
- Use `fs_err` everywhere for better error messages.

# 0.4.5

## New features
- A `transform` function in `nlprule-build` to transform binaries immediately after acquiring them. Suited for e. g. compressing the binaries before caching them.

## Fixes
- Require `srx=^0.1.2` to include a patch for out of bounds access.

# 0.4.4

## Breaking changes

This is a patch release but there are some small breaking changes to the public API:
- `from_reader` and `new` methods of the `Tokenizer` and `Rules` now return an `nlprule::Error` instead of `bincode:Error`.
- `tag_store` and `word_store` methods of the `Tagger` are now private.

## New features

- The `nlprule-build` crate now has a `postprocess` method to allow e.g. compression of the produced binaries (#32, thanks @drahnr!).

## Internal improvements

- Newtypes for `PosIdInt` and `WordIdInt` to clarify use of ids in the tagger (#31).
- Newtype for indices into the match graph (`GraphId`). All graph ids are validated at build-time now (also fixed an error where invalid graph ids in the XML files were ignored through this) (#31).
- Reduced size of the English tokenizer through better serialization of the chunker. From 15MB (7.7MB gzipped) to 11MB (6.9MB gzipped).
- Reduce allocations through making more use of iterators internally (#30). Improves speed but there is no significant benchmark improvement on my machine.
- Improve error handling by propagating more errors in the `compile` module instead of panicking and better build-time validation. Reduces `unwrap`s from ~80 to ~40.

# 0.4.3

## Breaking changes

- `nlprule` does sentence segmentation internally now using [srx](https://github.com/bminixhofer/srx). The Python API has changed, removing the `SplitOn` class and the `*_sentence` methods:

```python
tokenizer = Tokenizer.load("en")
rules = Rules.load("en", tokenizer)

rules.correct("He wants that you send him an email.") # this takes an arbitrary text
```

- `new_from` is now called `from_reader` in the Rust API (thanks @drahnr!)
- `Token.text` and `IncompleteToken.text` are now called `Token.sentence` / `IncompleteToken.sentence` to avoid confusion with `Token.word.text`.
- `Tokenizer.tokenize` is now private. Use `Tokenizer.pipe` instead (also does sentence segmentation).

## New features
- Support for Spanish (*experimental*).
- A new multiword tagger improves tagging of e. g. named entities for English and Spanish.
- Adds the `nlprule-build` crate which makes using the correct binaries in Rust easier (thanks @drahnr for the suggestion and discussion!)
- Scripts and docs in `build/README.md` to make creating the nlprule build directories easier and more reproducible.
- Full support for LanguageTool *unifications*.
- Binary size of the `Tokenizer` improved a lot. Now roughly x6 smaller for German and x2 smaller for English.
- New iterator helpers for `Rules` (thanks @drahnr!)
- A method `.sentencize` on the `Tokenizer` which does only sentence segmentation and nothing else.

# 0.3.0

__BREAKING: `suggestion.text` is now more accurately called `suggestion.replacements`__

- Lots of speed improvements: NLPRule is now roughly 2.5x to 5x faster for German and English, respectively.

- Rules have more information in the public API now: See #5 

# 0.2.2

- Python 3.9 support (fixes #7)

# 0.2.1

- Fix precedence of Rule IDs over Rule Group IDs.

# 0.2.0

- Updated to LT version 5.2.
- Suggestions now have a `message` and `source` attribute (#5):

```python
suggestions = rules.suggest_sentence("She was not been here since Monday.")
for s in suggestions:
  print(s.start, s.end, s.text, s.source, s.message)

# prints:
# 4 16 ['was not', 'has not been'] WAS_BEEN.1 Did you mean was not or has not been?
```

- NLPRule is parallelized by default now. Parallelism can be turned off by setting the `NLPRULE_PARALLELISM` environment variable to false.
