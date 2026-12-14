//! A dictionary-based tagger.

use crate::{types::*, utils::parallelism::MaybeParallelRefIterator};

mod spanish;
pub use spanish::AdditionalTags;
use bimap::BiMap;
use fst::{Automaton, IntoStreamer, Map, Streamer};
use log::error;
use once_cell::sync::OnceCell;
use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
    convert::TryFrom,
    fmt,
    iter::{once, FusedIterator},
};

#[derive(Debug, Copy, Clone, Serialize, Deserialize, Hash, Eq, PartialEq, Ord, PartialOrd)]
#[serde(transparent)]
pub(crate) struct WordIdInt(u32);

#[allow(dead_code)] // used in compile module
impl WordIdInt {
    pub(crate) fn from_value_unchecked(value: u32) -> Self {
        WordIdInt(value)
    }

    pub fn value(&self) -> u32 {
        self.0
    }
}

#[derive(Debug, Copy, Clone, Serialize, Deserialize, Hash, Eq, PartialEq, Ord, PartialOrd)]
#[serde(transparent)]
pub(crate) struct PosIdInt(u16);

impl PosIdInt {
    #[allow(dead_code)] // used in compile module
    pub(crate) fn from_value_unchecked(value: u16) -> Self {
        PosIdInt(value)
    }

    pub fn value(&self) -> u16 {
        self.0
    }
}

/// A potentially identified word. If it is identified as a known word, many optimizations can be applied.
#[derive(Clone, PartialEq)]
pub struct WordId<'t>(pub(crate) Cow<'t, str>, pub(crate) Option<WordIdInt>);

impl<'t> fmt::Debug for WordId<'t> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let id_str = if let Some(id) = self.1 {
            id.0.to_string()
        } else {
            "none".into()
        };

        write!(f, "{:?}<id={}>", self.0, id_str)
    }
}

impl<'t> WordId<'t> {
    pub(crate) fn to_owned_id(&self) -> owned::WordId {
        owned::WordId(self.0.to_string(), self.1)
    }

    pub(crate) fn id(&self) -> &Option<WordIdInt> {
        &self.1
    }

    pub(crate) fn empty() -> Self {
        WordId("".into(), Some(WordIdInt(0)))
    }

    /// Gets the word as string.
    pub fn as_str(&'t self) -> &'t str {
        self.0.as_ref()
    }
}

#[derive(Copy, Clone, PartialEq)]
pub(crate) enum SpecialPos {
    None = 0,
    Unknown = 1,
    SentStart = 2,
    SentEnd = 3,
}

impl SpecialPos {
    pub fn as_str(&self) -> &'static str {
        match &self {
            SpecialPos::None => "",
            SpecialPos::Unknown => "UNKNOWN",
            SpecialPos::SentStart => "SENT_START",
            SpecialPos::SentEnd => "SENT_END",
        }
    }

    #[allow(dead_code)] // used in compile module
    pub fn iter() -> impl Iterator<Item = &'static str> + 'static {
        [
            SpecialPos::None,
            SpecialPos::Unknown,
            SpecialPos::SentStart,
            SpecialPos::SentEnd,
        ]
        .iter()
        .map(|pos| pos.as_str())
    }
}

#[derive(Clone, Copy, PartialEq)]
enum InnerPosId<'t> {
    Normal(&'t str, PosIdInt),
    Special(SpecialPos),
}

/// An identified part-of-speech tag. POS tags are treated as a closed set so every POS tag is identified.
#[derive(Clone, Copy, PartialEq)]
pub struct PosId<'t> {
    inner: InnerPosId<'t>,
}

impl<'t> fmt::Debug for PosId<'t> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}<id={}>", self.as_str(), self.id().0)
    }
}

impl<'t> PosId<'t> {
    pub(crate) fn regular(text: &'t str, id: PosIdInt) -> Self {
        PosId {
            inner: InnerPosId::Normal(text, id),
        }
    }

    pub(crate) fn special(special: SpecialPos) -> Self {
        PosId {
            inner: InnerPosId::Special(special),
        }
    }

    /// Converts this ID to an owned ID.
    pub fn to_owned_id(&self) -> owned::PosId {
        owned::PosId(self.as_str().to_string(), self.id())
    }

    pub(crate) fn id(&self) -> PosIdInt {
        match &self.inner {
            InnerPosId::Normal(_, id) => *id,
            InnerPosId::Special(special) => PosIdInt(*special as u16),
        }
    }

    /// Gets the part-of-speech as string.
    pub fn as_str(&self) -> &'t str {
        match &self.inner {
            InnerPosId::Normal(text, _) => *text,
            InnerPosId::Special(special) => special.as_str(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct TaggerLangOptions {
    /// Whether to use a heuristic to split potential compound words.
    pub use_compound_split_heuristic: bool,
    /// Whether to always add tags for a lowercase version of the word when assigning part-of-speech tags.
    pub always_add_lower_tags: bool,
    /// Used part-of-speech tags which are not in the tagger dictionary.
    pub extra_tags: Vec<String>,
    /// Whether to retain the last tag if disambiguation leads to an empty tag.
    /// Language-specific in LT so it has to be an option.
    pub retain_last: bool,
}

impl Default for TaggerLangOptions {
    fn default() -> Self {
        TaggerLangOptions {
            use_compound_split_heuristic: false,
            always_add_lower_tags: false,
            extra_tags: Vec::new(),
            retain_last: false,
        }
    }
}

#[derive(Serialize, Deserialize)]
struct TaggerFields {
    tag_fst: Vec<u8>,
    word_store_fst: Vec<u8>,
    tag_store: BiMap<String, PosIdInt>,
    lang_options: TaggerLangOptions,
    anchors: Vec<String>,
}

impl From<Tagger> for TaggerFields {
    fn from(tagger: Tagger) -> Self {
        let mut tag_fst_items = Vec::new();

        for (word_id, pairs) in tagger.tags.iter() {
            let word = tagger.str_for_word_id(&word_id);

            for (i, (inflect_id, pos_id)) in pairs.iter().enumerate() {
                assert!(i < 255);

                let key: Vec<u8> = word
                    .as_bytes()
                    .iter()
                    .chain(once(&(i as u8)))
                    .copied()
                    .collect();
                let pos_bytes = pos_id.0.to_be_bytes();
                let inflect_bytes = inflect_id.0.to_be_bytes();

                let value = u64::from_be_bytes([
                    inflect_bytes[0],
                    inflect_bytes[1],
                    inflect_bytes[2],
                    inflect_bytes[3],
                    0,
                    0,
                    pos_bytes[0],
                    pos_bytes[1],
                ]);
                tag_fst_items.push((key, value));
            }
        }

        tag_fst_items.sort_by(|(a, _), (b, _)| a.cmp(b));

        let mut anchors = Vec::new();
        {
            let mut stream = tagger.word_store.fst().stream();
            let mut i = 0;
            while let Some((key, _)) = stream.next() {
                // The distance between anchors, there are usually more than 300k words, so a step of 1000 allows dividing
                // the work between threads nicely. Changing this by a factor of 10 only makes a couple of percent difference in speed.
                if i % 1_000 == 0 {
                    anchors.push(
                        std::str::from_utf8(key)
                            .expect("word store keys are valid utf-8.")
                            .to_owned(),
                    );
                }
                i += 1;
            }
        }

        let tag_fst = Map::from_iter(tag_fst_items)
            .unwrap()
            .into_fst()
            .as_bytes()
            .to_vec();
        let word_store_fst = tagger.word_store.into_fst_bytes();

        TaggerFields {
            tag_fst,
            word_store_fst,
            tag_store: tagger.tag_store,
            lang_options: tagger.lang_options,
            anchors,
        }
    }
}

impl From<TaggerFields> for Tagger {
    fn from(data: TaggerFields) -> Self {
        let word_store = WordStore::from_fst(Map::new(data.word_store_fst).unwrap());

        let tag_fst = Map::new(data.tag_fst).unwrap();
        let anchors = data.anchors;

        // Anchors are strings set at more or less equal distance in the FST.
        // Here, we iterate from one anchor to the next, on each thread, collecting
        // (word, lemma, POS) triples. The chunks are kept in key order, so the pairs
        // of each word keep the order they have in the FST.
        let chunks: Vec<Vec<(WordIdInt, WordIdInt, PosIdInt)>> = anchors
            .maybe_par_iter()
            .enumerate()
            .map(|(i, _)| {
                let mut stream_builder = tag_fst.range().ge(anchors[i].as_bytes());

                if i + 1 < anchors.len() {
                    stream_builder = stream_builder.lt(anchors[i + 1].as_bytes());
                }

                let mut stream = stream_builder.into_stream();

                let mut triples = Vec::new();
                let mut current_word: Vec<u8> = Vec::new();
                let mut current_word_id: Option<WordIdInt> = None;

                while let Some((key, value)) = stream.next() {
                    let word = &key[..key.len() - 1];

                    // consecutive keys usually belong to the same word, only look up new ones
                    let word_id = match current_word_id {
                        Some(id) if current_word == word => id,
                        _ => {
                            let id = word_store
                                .get_by_left_bytes(word)
                                .expect("tagged words are in the word store");
                            current_word.clear();
                            current_word.extend_from_slice(word);
                            current_word_id = Some(id);
                            id
                        }
                    };

                    let value_bytes = value.to_be_bytes();
                    let lemma_id = WordIdInt(u32::from_be_bytes([
                        value_bytes[0],
                        value_bytes[1],
                        value_bytes[2],
                        value_bytes[3],
                    ]));
                    let pos_id = PosIdInt(u16::from_be_bytes([value_bytes[6], value_bytes[7]]));

                    triples.push((word_id, lemma_id, pos_id));
                }

                triples
            })
            .collect();

        Tagger {
            tags: WordTags::from_triples(word_store.len(), &chunks),
            tag_store: data.tag_store,
            word_store,
            lang_options: data.lang_options,
            lemma_forms: OnceCell::new(),
            additional_tags: AdditionalTags::None,
        }
    }
}

/// A read-only bidirectional map between words and their 32-bit IDs.
///
/// Words are looked up in an FST (word -> ID). For the other direction, all words are stored
/// back to back in one string and `starts` holds the offset of each ID. Compared to a
/// `BiMap<String, WordIdInt>` this avoids one heap allocation and two hash map entries per word,
/// which matters for dictionaries with millions of words.
#[derive(Default, Clone)]
pub(crate) struct WordStore {
    fst: Map<Vec<u8>>,
    /// All words concatenated, in ID order.
    text: String,
    /// The word with ID `i` is `text[starts[i]..starts[i + 1]]`.
    starts: Vec<u32>,
}

impl WordStore {
    /// Creates the store from an FST mapping each word to its ID. IDs are expected to be dense,
    /// a missing ID maps to the empty string.
    fn from_fst(fst: Map<Vec<u8>>) -> Self {
        let mut lengths = vec![0u32; fst.len()];
        let mut stream = fst.stream();
        while let Some((key, id)) = stream.next() {
            let id = id as usize;
            if id >= lengths.len() {
                lengths.resize(id + 1, 0);
            }
            lengths[id] = key.len() as u32;
        }

        let mut starts = Vec::with_capacity(lengths.len() + 1);
        let mut total = 0usize;
        starts.push(0);
        for length in lengths {
            total += length as usize;
            starts.push(u32::try_from(total).expect("word store text fits in 4GB"));
        }

        let mut bytes = vec![0u8; total];
        let mut stream = fst.stream();
        while let Some((key, id)) = stream.next() {
            let start = starts[id as usize] as usize;
            bytes[start..start + key.len()].copy_from_slice(key);
        }
        let text = String::from_utf8(bytes).expect("word store keys are valid utf-8.");

        WordStore { fst, text, starts }
    }

    /// Creates the store from (word, ID) pairs.
    #[allow(dead_code)] // used in compile module
    pub(crate) fn from_pairs<'a>(pairs: impl IntoIterator<Item = (&'a str, WordIdInt)>) -> Self {
        let mut items: Vec<(&str, u64)> = pairs
            .into_iter()
            .map(|(word, id)| (word, id.0 as u64))
            .collect();
        items.sort_unstable_by(|(a, _), (b, _)| a.cmp(b));

        WordStore::from_fst(Map::from_iter(items).expect("words are unique"))
    }

    fn into_fst_bytes(self) -> Vec<u8> {
        self.fst.into_fst().into_inner()
    }

    /// The FST mapping each word to its ID, sorted by word.
    pub(crate) fn fst(&self) -> &Map<Vec<u8>> {
        &self.fst
    }

    pub(crate) fn len(&self) -> usize {
        self.starts.len().saturating_sub(1)
    }

    pub(crate) fn get_by_left(&self, word: &str) -> Option<WordIdInt> {
        self.get_by_left_bytes(word.as_bytes())
    }

    fn get_by_left_bytes(&self, word: &[u8]) -> Option<WordIdInt> {
        self.fst.get(word).map(|id| WordIdInt(id as u32))
    }

    pub(crate) fn get_by_right(&self, id: &WordIdInt) -> Option<&str> {
        let i = id.0 as usize;
        let start = *self.starts.get(i)? as usize;
        let end = *self.starts.get(i + 1)? as usize;
        Some(&self.text[start..end])
    }

    /// Iterates over all (word, ID) pairs in ID order.
    #[allow(dead_code)] // used in compile module
    pub(crate) fn iter(&self) -> impl Iterator<Item = (&str, WordIdInt)> {
        (0..self.len()).map(move |i| {
            let id = WordIdInt(i as u32);
            (self.get_by_right(&id).unwrap(), id)
        })
    }
}

/// The (lemma, POS) pairs of every word, stored contiguously: the pairs of the word with ID `i`
/// are `pairs[offsets[i]..offsets[i + 1]]`. This avoids one `Vec` per word.
#[derive(Default, Clone)]
pub(crate) struct WordTags {
    offsets: Vec<u32>,
    pairs: Vec<(WordIdInt, PosIdInt)>,
}

impl WordTags {
    /// Creates the table from chunks of (word, lemma, POS) triples. The pairs of a word keep
    /// the order in which they appear in the chunks.
    fn from_triples(n_words: usize, chunks: &[Vec<(WordIdInt, WordIdInt, PosIdInt)>]) -> Self {
        let triples = || chunks.iter().flatten();

        // count the pairs of each word, then turn the counts into start offsets
        let mut offsets = vec![0u32; n_words + 1];
        for (word_id, _, _) in triples() {
            offsets[word_id.0 as usize] += 1;
        }
        let mut total = 0u32;
        for offset in offsets.iter_mut() {
            let count = *offset;
            *offset = total;
            total += count;
        }

        // `offsets[i]` serves as the write position of word `i`, so afterwards it holds the
        // end of word `i`, i.e. the start of word `i + 1`
        let mut pairs = vec![(WordIdInt(0), PosIdInt(0)); total as usize];
        for (word_id, lemma_id, pos_id) in triples() {
            let slot = &mut offsets[word_id.0 as usize];
            pairs[*slot as usize] = (*lemma_id, *pos_id);
            *slot += 1;
        }
        offsets.rotate_right(1);
        offsets[0] = 0;

        WordTags { offsets, pairs }
    }

    /// Creates the table from the pairs of each word, indexed by word ID.
    #[allow(dead_code)] // used in compile module
    pub(crate) fn from_vecs(tags: Vec<Option<Vec<(WordIdInt, PosIdInt)>>>) -> Self {
        let mut offsets = Vec::with_capacity(tags.len() + 1);
        let mut pairs = Vec::new();
        offsets.push(0);
        for word_tags in tags {
            pairs.extend(word_tags.unwrap_or_default());
            offsets.push(u32::try_from(pairs.len()).expect("less than 2^32 tags"));
        }

        WordTags { offsets, pairs }
    }

    /// The pairs of the given word, empty if it has none.
    pub fn get(&self, id: &WordIdInt) -> &[(WordIdInt, PosIdInt)] {
        let i = id.0 as usize;
        match (self.offsets.get(i), self.offsets.get(i + 1)) {
            (Some(&start), Some(&end)) => &self.pairs[start as usize..end as usize],
            _ => &[],
        }
    }

    /// Iterates over the words which have at least one pair.
    pub fn iter(&self) -> impl Iterator<Item = (WordIdInt, &[(WordIdInt, PosIdInt)])> {
        self.offsets
            .windows(2)
            .enumerate()
            .filter(|(_, range)| range[0] < range[1])
            .map(move |(i, range)| {
                (
                    WordIdInt(i as u32),
                    &self.pairs[range[0] as usize..range[1] as usize],
                )
            })
    }
}

/// The inflected forms of each lemma (the reverse of [WordTags]), for synthesis.
///
/// The form IDs of each lemma are sorted and stored as varint-encoded differences. Word IDs follow
/// the alphabetical order of the words and the forms of a lemma mostly share its beginning, so
/// nearly all differences take one byte: ~4.5 MB for Spanish instead of ~14 MB as `u32`s.
#[derive(Default, Clone)]
pub(crate) struct LemmaForms {
    /// IDs of the words which are the lemma of at least one form, sorted.
    lemmas: Vec<u32>,
    /// The forms of `lemmas[i]` are encoded in `data[offsets[i]..offsets[i + 1]]`.
    offsets: Vec<u32>,
    data: Vec<u8>,
}

impl LemmaForms {
    fn new(tags: &WordTags, n_words: usize) -> Self {
        // the lemmas, as a bitset over word IDs; `ranks[b]` is the number of lemmas before block `b`
        let mut is_lemma = vec![0u64; n_words / 64 + 1];
        for (_, pairs) in tags.iter() {
            for (lemma, _) in pairs {
                let i = lemma.0 as usize;
                is_lemma[i / 64] |= 1 << (i % 64);
            }
        }
        let mut ranks = Vec::with_capacity(is_lemma.len());
        let mut total = 0u32;
        for block in &is_lemma {
            ranks.push(total);
            total += block.count_ones();
        }
        let index = |lemma: WordIdInt| {
            let i = lemma.0 as usize;
            let below = is_lemma[i / 64] & ((1u64 << (i % 64)) - 1);
            (ranks[i / 64] + below.count_ones()) as usize
        };
        let mut lemmas = Vec::with_capacity(total as usize);
        lemmas.extend(
            (0..is_lemma.len() * 64)
                .filter(|i| is_lemma[i / 64] & (1 << (i % 64)) != 0)
                .map(|i| i as u32),
        );

        // forms are visited in ID order, so a lemma sees its forms in ascending order and a form
        // with several pairs of the same lemma comes up as a repetition of the last one
        let visit = |f: &mut dyn FnMut(usize, u32)| {
            for (form, pairs) in tags.iter() {
                for (lemma, _) in pairs {
                    f(index(*lemma), form.0);
                }
            }
        };

        // first the encoded length of each lemma, then the bytes
        let mut last = vec![0u32; lemmas.len()];
        let mut lengths = vec![0u32; lemmas.len()];
        visit(&mut |i, form| {
            if last[i] != form {
                lengths[i] += varint_len(form - last[i]) as u32;
                last[i] = form;
            }
        });
        let mut offsets = Vec::with_capacity(lemmas.len() + 1);
        let mut end = 0u32;
        offsets.push(0);
        for length in lengths {
            end += length;
            offsets.push(end);
        }

        let mut data = vec![0u8; end as usize];
        let mut cursors = offsets[..lemmas.len()].to_vec();
        last.iter_mut().for_each(|x| *x = 0);
        visit(&mut |i, form| {
            if last[i] != form {
                let mut delta = form - last[i];
                let cursor = &mut cursors[i];
                while delta >= 0x80 {
                    data[*cursor as usize] = (delta as u8 & 0x7f) | 0x80;
                    *cursor += 1;
                    delta >>= 7;
                }
                data[*cursor as usize] = delta as u8;
                *cursor += 1;
                last[i] = form;
            }
        });

        LemmaForms {
            lemmas,
            offsets,
            data,
        }
    }

    /// The forms of the given lemma, in ID order.
    fn get(&self, lemma: WordIdInt) -> impl Iterator<Item = WordIdInt> + '_ {
        let bytes = match self.lemmas.binary_search(&lemma.0) {
            Ok(i) => &self.data[self.offsets[i] as usize..self.offsets[i + 1] as usize],
            Err(_) => &[],
        };
        let mut bytes = bytes.iter();
        let mut form = 0u32;
        std::iter::from_fn(move || {
            let mut delta = 0u32;
            let mut shift = 0;
            loop {
                let byte = *bytes.next()?;
                delta |= ((byte & 0x7f) as u32) << shift;
                if byte & 0x80 == 0 {
                    break;
                }
                shift += 7;
            }
            form += delta;
            Some(WordIdInt(form))
        })
    }
}

fn varint_len(mut value: u32) -> usize {
    let mut len = 1;
    while value >= 0x80 {
        value >>= 7;
        len += 1;
    }
    len
}

pub(crate) enum AddLower {
    Always,
    IfEmpty,
    Never,
}

struct RawTagIter<'a> {
    tagger: &'a Tagger,
    slice_iter: std::slice::Iter<'a, (WordIdInt, PosIdInt)>,
}

impl<'a> Iterator for RawTagIter<'a> {
    type Item = WordData<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        self.slice_iter.next().map(move |(lemma_id, pos_id)| {
            // the IDs are known, so there is no need to look the strings up again
            WordData::new(
                WordId(
                    self.tagger.str_for_word_id(lemma_id).into(),
                    Some(*lemma_id),
                ),
                PosId::regular(self.tagger.str_for_pos_id(pos_id), *pos_id),
            )
        })
    }
}

impl<'a> FusedIterator for RawTagIter<'a> {}
impl<'a> ExactSizeIterator for RawTagIter<'a> {
    fn len(&self) -> usize {
        self.slice_iter.len()
    }
}

struct StrictTagIter<'a> {
    tag_iter: RawTagIter<'a>,
    lower_tag_iter: Option<RawTagIter<'a>>,
}

impl<'a> Iterator for StrictTagIter<'a> {
    type Item = WordData<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        self.tag_iter.next().or_else(|| {
            self.lower_tag_iter
                .as_mut()
                .and_then(|lower_iter| lower_iter.next())
        })
    }
}

impl<'a> FusedIterator for StrictTagIter<'a> {}
impl<'a> ExactSizeIterator for StrictTagIter<'a> {
    fn len(&self) -> usize {
        self.tag_iter.len()
            + self
                .lower_tag_iter
                .as_ref()
                .map_or(0, |lower_iter| lower_iter.len())
    }
}

/// An iterator over [WordData].
pub struct TagIter<'a> {
    tagger: &'a Tagger,
    tag_iter: StrictTagIter<'a>,
    prefix: Option<&'a str>,
    /// Readings which are not from the dictionary ([AdditionalTags]), after those of `tag_iter`.
    extra: std::vec::IntoIter<WordData<'a>>,
}

impl<'a> Iterator for TagIter<'a> {
    type Item = WordData<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.tag_iter.len() == 0 {
            return self.extra.next();
        }
        self.tag_iter.next().map(|data| {
            let lemma = if let Some(prefix) = &self.prefix {
                self.tagger
                    .id_word(format!("{}{}", prefix, data.lemma().as_str().to_lowercase()).into())
            } else {
                data.lemma().clone()
            };

            WordData::new(lemma, *data.pos())
        })
    }
}

impl<'a> FusedIterator for TagIter<'a> {}
impl<'a> ExactSizeIterator for TagIter<'a> {
    fn len(&self) -> usize {
        self.tag_iter.len() + self.extra.len()
    }
}

/// The lexical tagger.
/// Created from a dictionary that looks like this:
///
/// ```raw
/// actualize   actualize   VB
/// actualize   actualize   VBP
/// actualized  actualize   VBD
/// actualized  actualize   VBN
/// actualizes  actualize   VBZ
/// actualizing actualize   VBG
/// actually    actually    RB
/// ```
///
/// i.e. one word (left) associated with one or more pairs of lemma (middle) and POS (part-of-speech) tag (right).
/// From this structure, the tagger must be able to look up:
/// 1. lemma and pos by word: all lemmas and POS tags associated with a given word.
///
/// (1) is called extensively (at least once for every word) so it has to be as fast as possible.
///
/// ## Implementation
///
/// The tagger stores two bidirectional maps:
/// - A POS bimap: A bimap assigning each POS tag a 16-bit ID. POS tags are a closed set, so there is an entry
/// for every tag in the bimap. This allows e.g. storing a set of IDs of matching tags for a regex instead of actually
/// evaluating it in the matcher logic.
/// - A word store ([WordStore]): A read-only bimap assigning each known word a 32-bit ID. Words are not a closed set,
/// so if an entry in this map does not exist it only means that the word is not known to nlprule. Still, the map can
/// be used for optimizations similar to the POS bimap. The word store also stores lemmas since there is often a large
/// overlap between known words and known lemmas. Words are looked up in an FST, IDs in one contiguous string.
///
/// These two maps can be used to relatively cheaply in terms of memory allow (1) while retaining fast lookup.
///
/// There is a `tags` table ([WordTags]) which associates a Word ID with *multiple* pairs of
/// `(lemma_id, pos_id)` where the ID for the lemma is a regular 32-bit Word ID.
#[derive(Default, Serialize, Deserialize, Clone)]
#[serde(from = "TaggerFields", into = "TaggerFields")]
pub struct Tagger {
    pub(crate) tags: WordTags,
    pub(crate) tag_store: BiMap<String, PosIdInt>,
    pub(crate) word_store: WordStore,
    pub(crate) lang_options: TaggerLangOptions,
    /// Built on the first synthesis (not serialized).
    pub(crate) lemma_forms: OnceCell<LemmaForms>,
    /// Readings for words without any (not serialized with the tagger: a section after the tokenizer).
    pub(crate) additional_tags: AdditionalTags,
}

impl Tagger {
    /// Returns all known *inflected forms* (i.e. words which have at least one tag) starting with `prefix`,
    /// together with their [WordData] (lemma and part-of-speech tag), in lexicographic byte order.
    ///
    /// At most `max_scan` dictionary entries are looked at, so short prefixes stay cheap.
    /// Lemmas which are not themselves inflected forms are skipped.
    pub fn words_with_prefix<'a>(
        &'a self,
        prefix: &str,
        max_scan: usize,
    ) -> Vec<(&'a str, Vec<WordData<'a>>)> {
        let mut out = Vec::new();

        let automaton = fst::automaton::Str::new(prefix).starts_with();
        let mut stream = self.word_store.fst().search(automaton).into_stream();
        let mut scanned = 0;

        while let Some((_, value)) = stream.next() {
            scanned += 1;
            if scanned > max_scan {
                break;
            }

            let id = WordIdInt(value as u32);
            let pairs = self.tags.get(&id);
            if pairs.is_empty() {
                continue;
            }
            let data = RawTagIter {
                tagger: self,
                slice_iter: pairs.iter(),
            }
            .collect();
            out.push((self.str_for_word_id(&id), data));
        }

        out
    }

    /// Whether the given word is a known inflected form (has at least one tag).
    pub fn is_known_form(&self, word: &str) -> bool {
        self.get_raw(word).len() > 0
    }

    /// The FST mapping each known word (and lemma) to its ID, for searches over the dictionary.
    pub(crate) fn word_fst(&self) -> &Map<Vec<u8>> {
        self.word_store.fst()
    }

    /// Whether the word with the given value in [Tagger::word_fst] is an inflected form (has tags).
    pub(crate) fn is_form_id(&self, value: u64) -> bool {
        !self.tags.get(&WordIdInt(value as u32)).is_empty()
    }

    /// The inflected forms of `lemma` whose POS tag satisfies `pos`, in byte order: the forms of
    /// "haber" with a tag matching `VAII3S0` are `["había"]`. Like the synthesizer of LanguageTool,
    /// but over the tagger dictionary. Empty if `lemma` is not a known lemma.
    ///
    /// The first call builds an index of the forms of each lemma (see [Tagger::prepare_synthesis]).
    pub fn synthesize<'a>(
        &'a self,
        lemma: &str,
        mut pos: impl FnMut(&str) -> bool,
    ) -> Vec<&'a str> {
        let lemma_id = match self.word_store.get_by_left(lemma) {
            Some(id) => id,
            None => return Vec::new(),
        };

        // `pos` is called once per distinct tag
        let mut accepted: Vec<Option<bool>> = Vec::new();
        let mut accepts = |pos_id: PosIdInt| {
            let i = pos_id.0 as usize;
            if i >= accepted.len() {
                accepted.resize(i + 1, None);
            }
            *accepted[i].get_or_insert_with(|| pos(self.str_for_pos_id(&pos_id)))
        };

        self.lemma_forms()
            .get(lemma_id)
            .filter(|form| {
                self.tags
                    .get(form)
                    .iter()
                    .any(|(lemma, pos_id)| *lemma == lemma_id && accepts(*pos_id))
            })
            .map(|form| self.str_for_word_id(&form))
            .collect()
    }

    /// Builds the index used by [Tagger::synthesize] now instead of on its first call. It takes about
    /// 4.5 MB for Spanish and is built in a fraction of the load time; servers call this after
    /// loading, so the first request is not slower and the memory freed while building it can be
    /// returned to the OS together with the rest.
    pub fn prepare_synthesis(&self) {
        self.lemma_forms();
    }

    fn lemma_forms(&self) -> &LemmaForms {
        self.lemma_forms
            .get_or_init(|| LemmaForms::new(&self.tags, self.word_store.len()))
    }

    /// Directly looks up the given word in the `tags` map and returns
    /// corresponding [WordData].
    fn get_raw(&self, word: &str) -> RawTagIter<'_> {
        let slice = self
            .word_store
            .get_by_left(word)
            .map_or(&[][..], |id| self.tags.get(&id));

        RawTagIter {
            tagger: &self,
            slice_iter: slice.iter(),
        }
    }

    #[allow(dead_code)] // used in compile module
    pub(crate) fn lang_options(&self) -> &TaggerLangOptions {
        &self.lang_options
    }

    /// Same as [get_tags] but optionally:
    /// - Adds tags for the lower variant of the word (if `add_lower` is `AddLower::Always`).
    /// - Adds tags for the lower variant of the word if no [WordData] is found otherwise.
    /// (if `add_lower` is `AddLower::IfEmpty`).
    fn get_strict_tags(&self, word: &str, add_lower: AddLower) -> StrictTagIter<'_> {
        let tag_iter = self.get_raw(&word);
        let lower_tag_iter = if (matches!(add_lower, AddLower::Always)
            || (matches!(add_lower, AddLower::IfEmpty) && tag_iter.len() == 0))
        {
            let lower = word.to_lowercase();

            if (word != lower)
                && (crate::utils::is_title_case(word) || crate::utils::is_uppercase(word))
            {
                Some(self.get_raw(&lower))
            } else {
                None
            }
        } else {
            None
        };

        StrictTagIter {
            tag_iter,
            lower_tag_iter,
        }
    }

    #[allow(dead_code)] // used by compile module
    pub(crate) fn tag_store(&self) -> &BiMap<String, PosIdInt> {
        &self.tag_store
    }

    #[allow(dead_code)] // used by compile module
    pub(crate) fn word_store(&self) -> &WordStore {
        &self.word_store
    }

    /// Gets the string associated with a word ID.
    fn str_for_word_id(&self, id: &WordIdInt) -> &str {
        self.word_store
            .get_by_right(id)
            .expect("only valid word ids are created")
    }

    /// Gets the string associated with a POS ID.
    fn str_for_pos_id(&self, id: &PosIdInt) -> &str {
        self.tag_store
            .get_by_right(id)
            .expect("only valid pos ids are created")
    }

    /// Tags the given string representation of a part-of-speech tag.
    /// Part-of-speech tags are treated as a closed set so each valid part-of-speech tag will get a numerical id.
    pub fn id_tag<'a>(&self, tag: &'a str) -> PosId<'a> {
        PosId::regular(
            tag,
            *self.tag_store.get_by_left(tag).unwrap_or_else(|| {
                error!(
                    "'{}' not found in tag store, please add it to the `extra_tags`. Using UNKNOWN instead.",
                    tag
                );
                self.tag_store.get_by_left("UNKNOWN").expect("UNKNOWN tag must exist in tag store")
            }),
        )
    }

    /// Tags the given text.
    /// Unknown words will not get a numerical id.
    pub fn id_word<'a>(&self, text: Cow<'a, str>) -> WordId<'a> {
        let id = self.word_store.get_by_left(text.as_ref());
        WordId(text, id)
    }

    /// Get the tags and lemmas (as [WordData]) for the given word.
    ///
    /// # Arguments
    /// * `word`: The word to lookup data for.
    /// * `add_lower`: Whether to add data for the lowercase variant of the word.
    ///     If `None`, will be set according to the language options.
    /// * `use_compound_split_heuristic`: Whether to use a heuristic to split compound words.
    ///     If `None`, will be set according to the language options.
    /// If true, will attempt to find tags for words which are longer than some cutoff and unknown by looking up tags
    /// for substrings from left to right until tags are found or a minimum length reached.
    pub fn get_tags_with_options<'a>(
        &'a self,
        word: &'a str,
        add_lower: Option<bool>,
        use_compound_split_heuristic: Option<bool>,
    ) -> TagIter<'a> {
        let add_lower = add_lower.unwrap_or(self.lang_options.always_add_lower_tags);
        let use_compound_split_heuristic =
            use_compound_split_heuristic.unwrap_or(self.lang_options.use_compound_split_heuristic);

        let mut tags = TagIter {
            tagger: &self,
            tag_iter: self.get_strict_tags(
                word,
                if add_lower {
                    AddLower::Always
                } else {
                    AddLower::IfEmpty
                },
            ),
            prefix: None,
            extra: Vec::new().into_iter(),
        };

        // compound splitting heuristic, seems to work reasonably well
        if use_compound_split_heuristic && tags.len() == 0 {
            let n_chars = word.chars().count() as isize;

            if n_chars >= 7 {
                let indices = word
                    .char_indices()
                    .take(std::cmp::max(n_chars - 4, 0) as usize)
                    .skip(1)
                    .map(|x| x.0);
                // the word always has at least one char if the above condition is satisfied
                // but semantically this is false if no char exists
                let starts_with_uppercase = word.chars().next().map_or(false, |x| x.is_uppercase());

                for i in indices {
                    let next = if starts_with_uppercase {
                        crate::utils::apply_to_first(&word[i..], |c| c.to_uppercase().collect())
                    } else {
                        word[i..].to_string()
                    };

                    let next_tags = self.get_strict_tags(
                        &next,
                        if add_lower {
                            AddLower::Always
                        } else {
                            AddLower::Never
                        },
                    );

                    if next_tags.len() != 0 {
                        tags = TagIter {
                            tagger: &self,
                            tag_iter: next_tags,
                            prefix: Some(&word[..i]),
                            extra: Vec::new().into_iter(),
                        };
                        break;
                    }
                }
            }
        }

        // `additionalTags` of the language's tagger in LanguageTool (not for words in mixed case)
        if tags.len() == 0
            && self.additional_tags == AdditionalTags::Spanish
            && !spanish::is_mixed_case(word)
        {
            tags.extra = self.spanish_additional_tags(word).into_iter();
        }

        tags
    }

    /// Get the tags and lemmas (as [WordData][crate::types::WordData]) for the given word
    /// using the default options of the tagger.
    ///
    /// # Arguments
    /// * `word`: The word to lookup data for.
    pub fn get_tags<'a>(&'a self, word: &'a str) -> TagIter<'a> {
        self.get_tags_with_options(word, None, None)
    }
}
