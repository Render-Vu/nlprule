//! `PostponedAdjectiveConcordanceFilter` of LanguageTool (Spanish, `v6.8`), ported line by line: an
//! adjective after a noun group that does not agree with any of the nouns before it. The comments
//! follow the Java code; the names of the patterns are those of the Java (Catalan) original.

use super::FilterInput;
use crate::{tokenizer::tag::Tagger, types::*, utils::regex::Regex};
use lazy_static::lazy_static;

const MAX_LEVELS: usize = 4;

/// A Java `Pattern` used with `matches()`: the whole string.
fn re(pattern: &str) -> Regex {
    Regex::new(format!("^(?:{})$", pattern))
}

struct Patterns {
    nom: Regex,
    nom_ms: Regex,
    nom_fs: Regex,
    nom_mp: Regex,
    nom_mn: Regex,
    nom_fp: Regex,
    nom_cs: Regex,
    nom_cp: Regex,
    nom_det: Regex,
    gn: Regex,
    gn_ms: Regex,
    gn_fs: Regex,
    gn_mp: Regex,
    gn_fp: Regex,
    gn_cs: Regex,
    gn_cp: Regex,
    det: Regex,
    det_cs: Regex,
    det_ms: Regex,
    det_fs: Regex,
    det_mp: Regex,
    det_fp: Regex,
    subst_ms: Regex,
    subst_fs: Regex,
    subst_mp: Regex,
    subst_fp: Regex,
    subst_cp: Regex,
    subst_cs: Regex,
    adjectiu: Regex,
    adjectiu_ms: Regex,
    adjectiu_fs: Regex,
    adjectiu_mp: Regex,
    adjectiu_fp: Regex,
    adjectiu_cp: Regex,
    adjectiu_cs: Regex,
    adjectiu_s: Regex,
    adjectiu_p: Regex,
    adverbi: Regex,
    conjuncio: Regex,
    puntuacio: Regex,
    loc_adv: Regex,
    adverbis_acceptats: Regex,
    coordinacio_ioni: Regex,
    keep_count: Regex,
    keep_count2: Regex,
    stop_count: Regex,
    preposicions: Regex,
    preposicio_canvi_nivell: Regex,
    verb: Regex,
    gv: Regex,
}

lazy_static! {
    static ref P: Patterns = Patterns {
        nom: re("N.*"),
        nom_ms: re("N.MS.*|PI0MS000"),
        nom_fs: re("N.FS.*|PI0FS000"),
        nom_mp: re("N.MP.*"),
        nom_mn: re("N.MN.*"),
        nom_fp: re("N.FP.*"),
        nom_cs: re("N.CS.*"),
        nom_cp: re("N.CP.*"),
        nom_det: re("N.*|D[NDA0I].*|PI0[MF]S000"),
        gn: re("_GN_.*"),
        gn_ms: re("_GN_MS"),
        gn_fs: re("_GN_FS"),
        gn_mp: re("_GN_MP"),
        gn_fp: re("_GN_FP"),
        gn_cs: re("_GN_[MF]S"),
        gn_cp: re("_GN_[MF]P"),
        det: re("D[NDA0IP].*"),
        det_cs: re("D[NDA0IP]0CS0"),
        det_ms: re("D[NDA0IP]0MS0"),
        det_fs: re("D[NDA0IP]0FS0"),
        det_mp: re("D[NDA0IP]0MP0"),
        det_fp: re("D[NDA0IP]0FP0"),
        subst_ms: re("N.[MC][SN].*|A..[MC][SN].*|V.P..SM.?|PX.MS.*|D[NDA0I]0MS0|PI0MS000"),
        subst_fs: re("N.[FC][SN].*|A..[FC][SN].*|V.P..SF.?|PX.FS.*|D[NDA0I]0FS0|PI0FS000"),
        subst_mp: re("N.[MC][PN].*|A..[MC][PN].*|V.P..PM.?|PX.MP.*|D[NDA0I]0MP0"),
        subst_fp: re("N.[FC][PN].*|A..[FC][PN].*|V.P..PF.?|PX.FP.*|D[NDA0I]0FP0"),
        subst_cp: re("N.[FMC][PN].*|A..[FMC][PN].*|D[NDA0I]0[FM]P0"),
        // with the empty alternative of the Java (`||`): it matches no tag of a real reading
        subst_cs: re("N.[FMC][SN].*|A..[FMC][SN].*|D[NDA0I]0[FM]S0||PI0[MFC]S000"),
        adjectiu: re("AQ.*|V.P.*|PX.*|.*LOC_ADJ.*"),
        adjectiu_ms: re("A..[MC][SN].*|V.P..SM.?|PX.MS.*"),
        adjectiu_fs: re("A..[FC][SN].*|V.P..SF.?|PX.FS.*"),
        adjectiu_mp: re("A..[MC][PN].*|V.P..PM.?|PX.MP.*"),
        adjectiu_fp: re("A..[FC][PN].*|V.P..PF.?|PX.FP.*"),
        adjectiu_cp: re("A..C[PN].*"),
        adjectiu_cs: re("A..C[SN].*"),
        adjectiu_s: re("A...[SN].*|V.P..S..?|PX..S.*"),
        adjectiu_p: re("A...[PN].*|V.P..P..?|PX..P.*"),
        adverbi: re("R.|.*LOC_ADV.*"),
        conjuncio: re("C.|.*LOC_CONJ.*"),
        puntuacio: re("_PUNCT"),
        loc_adv: re(".*LOC_ADV.*"),
        adverbis_acceptats: re("RG_before"),
        coordinacio_ioni: re("y|e|o|u|ni"),
        keep_count: re("A.*|N.*|D[NAIDP].*|SPS.*|SP:DA|.*LOC_ADV.*|V.P.*|_PUNCT.*|.*LOC_ADJ.*|PX.*|PI0.S000|UNKNOWN|V.N.{4}"),
        keep_count2: re(",|y|e|o|ni|u"),
        stop_count: re(";|lo"),
        preposicions: re("SP.*"),
        preposicio_canvi_nivell: re("de|del|en|sobre|a|entre|por|con|sin|contra|para"),
        verb: re("V.[^P].*|_GV_"),
        gv: re("_GV_"),
    };
}

/// The POS tags of a token as LanguageTool sees them: the readings of the fork with an empty tag
/// do not exist there, and a token without others has one reading with a null tag (`UNKNOWN`).
fn tags<'a>(token: &'a Token) -> impl Iterator<Item = &'a WordData<'a>> {
    token
        .word()
        .tags()
        .iter()
        .filter(|x| !x.pos().as_str().is_empty())
}

/// `matchPostagRegexp`.
fn has(token: &Token, pattern: &Regex) -> bool {
    let mut any = false;
    for reading in tags(token) {
        any = true;
        if pattern.is_match(reading.pos().as_str()) {
            return true;
        }
    }
    !any && pattern.is_match("UNKNOWN")
}

/// `matchRegexp` on the text of the token.
fn text_is(token: &Token, pattern: &Regex) -> bool {
    pattern.is_match(token.word().text().as_str())
}

/// `getAnalyzedToken`: the lemma of the first reading whose tag matches.
fn lemma_of<'a>(token: &'a Token, pattern: &Regex) -> Option<&'a str> {
    tags(token)
        .find(|x| pattern.is_match(x.pos().as_str()))
        .map(|x| x.lemma().as_str())
}

/// `adverbAppeared`, `conjunctionAppeared`, `punctuationAppeared`.
#[derive(Default)]
struct Apparitions {
    adverb: bool,
    conjunction: bool,
    punctuation: bool,
}

impl Apparitions {
    fn keep_counting(&self, token: &Token) -> bool {
        // stop searching if there is some of these combinations: adverb+comma,
        // adverb+conjunction, comma+conjunction, punctuation+punctuation
        if (self.adverb && self.conjunction)
            || (self.adverb && self.punctuation)
            || (self.conjunction && self.punctuation)
            || (self.punctuation && has(token, &P.puntuacio))
        {
            return false;
        }
        (has(token, &P.keep_count)
            || text_is(token, &P.keep_count2)
            || has(token, &P.adverbis_acceptats))
            && !text_is(token, &P.stop_count)
            && (!has(token, &P.gv) || has(token, &P.gn))
    }

    fn update(&mut self, token: &Token) {
        if has(token, &P.nom) || has(token, &P.adjectiu) {
            *self = Apparitions::default();
            return;
        }
        self.adverb |= has(token, &P.adverbi);
        self.conjunction |= has(token, &P.conjuncio);
        self.punctuation |= has(token, &P.puntuacio) || token.word().text().as_str() == ",";
    }
}

/// The suggestions for the adjective at `i` (index in the sentence, 0 is the sentence start), or
/// `None` if it agrees (the match is dropped). With `add_comma`, the first one is the adjective
/// after a comma and the others start with a space (the caller moves the start one char back).
pub(super) fn suggestions(
    input: &FilterInput,
    i: usize,
    add_comma: bool,
    tagger: &Tagger,
) -> Option<Vec<String>> {
    let sentence = input.sentence;
    let tok = |k: usize| sentence.index(k);
    // `i - j > 0` of the Java, with usize
    let before = |j: usize| i > j;

    let mut is_plural = true;
    let mut is_prev_noun = false;
    let (mut can_be_ms, mut can_be_fs, mut can_be_mp, mut can_be_fp, mut can_be_p) =
        (false, false, false, false, false);

    // count all nouns and determiners before the adjectives
    let mut c_nt = [0usize; MAX_LEVELS];
    let mut c_nms = [0usize; MAX_LEVELS];
    let mut c_nfs = [0usize; MAX_LEVELS];
    let mut c_nmp = [0usize; MAX_LEVELS];
    let mut c_nmn = [0usize; MAX_LEVELS];
    let mut c_nfp = [0usize; MAX_LEVELS];
    let mut c_ncs = [0usize; MAX_LEVELS];
    let mut c_ncp = [0usize; MAX_LEVELS];
    let mut c_dms = [0usize; MAX_LEVELS];
    let mut c_dfs = [0usize; MAX_LEVELS];
    let mut c_dmp = [0usize; MAX_LEVELS];
    let mut c_dfp = [0usize; MAX_LEVELS];
    let mut c_n = [0usize; MAX_LEVELS];
    let mut c_d = [0usize; MAX_LEVELS];
    let mut level = 0;
    let mut j = 1;
    let mut apparitions = Apparitions::default();
    while before(j) && apparitions.keep_counting(tok(i - j)) && level < MAX_LEVELS {
        let t = tok(i - j);
        if !is_prev_noun {
            // an adjective or participle without a noun, but with a determiner before it
            if has(t, &P.nom)
                || (i - j - 1 > 0
                    && !has(t, &P.nom)
                    && has(t, &P.adjectiu)
                    && has(tok(i - j - 1), &P.det))
            {
                if has(t, &P.gn_ms) {
                    c_nms[level] += 1;
                    can_be_ms = true;
                }
                if has(t, &P.gn_fs) {
                    c_nfs[level] += 1;
                    can_be_fs = true;
                }
                if has(t, &P.gn_mp) {
                    c_nmp[level] += 1;
                    can_be_mp = true;
                }
                if has(t, &P.gn_fp) {
                    c_nfp[level] += 1;
                    can_be_fp = true;
                }
            }
            if !has(t, &P.gn) {
                if has(t, &P.nom_ms) {
                    c_nms[level] += 1;
                    can_be_ms = true;
                } else if has(t, &P.nom_fs) {
                    c_nfs[level] += 1;
                    can_be_fs = true;
                } else if has(t, &P.nom_mp) {
                    c_nmp[level] += 1;
                    can_be_mp = true;
                } else if has(t, &P.nom_mn) {
                    c_nmn[level] += 1;
                    can_be_ms = true;
                    can_be_mp = true;
                } else if has(t, &P.nom_fp) {
                    c_nfp[level] += 1;
                    can_be_fp = true;
                } else if has(t, &P.nom_cs) {
                    c_ncs[level] += 1;
                    can_be_ms = true;
                    can_be_fs = true;
                } else if has(t, &P.nom_cp) {
                    c_ncp[level] += 1;
                    can_be_fp = true;
                    can_be_mp = true;
                }
            }
        }
        // avoid two consecutive nouns
        if has(t, &P.nom) {
            c_nt[level] += 1;
            is_prev_noun = true;
        } else {
            is_prev_noun = false;
        }
        if has(t, &P.det_cs) {
            if has(tok(i - j + 1), &P.nom_ms) {
                c_dms[level] += 1;
                can_be_ms = true;
            }
            if has(tok(i - j + 1), &P.nom_fs) {
                c_dfs[level] += 1;
                can_be_fs = true;
            }
        }
        if !has(t, &P.adverbi) {
            if has(t, &P.det_ms) {
                c_dms[level] += 1;
                can_be_ms = true;
            }
            if has(t, &P.det_fs) {
                c_dfs[level] += 1;
                can_be_fs = true;
            }
            if has(t, &P.det_mp) {
                c_dmp[level] += 1;
                can_be_mp = true;
            }
            if has(t, &P.det_fp) {
                c_dfp[level] += 1;
                can_be_fp = true;
            }
        }
        if before(j)
            && text_is(t, &P.preposicio_canvi_nivell)
            && !text_is(tok(i - j - 1), &P.coordinacio_ioni)
            && !has(tok(i - j + 1), &P.adverbi)
        {
            level += 1;
        }
        if level > 0 && text_is(t, &P.coordinacio_ioni) {
            let mut k = 1;
            while k < 4
                && i - j > k
                && (has(tok(i - j - k), &P.keep_count)
                    || text_is(tok(i - j - k), &P.keep_count2)
                    || has(tok(i - j - k), &P.adverbis_acceptats))
                && !text_is(tok(i - j - k), &P.stop_count)
            {
                if has(tok(i - j - k), &P.preposicions) {
                    j += k;
                    break;
                }
                k += 1;
            }
        }
        apparitions.update(tok(i - j));
        j += 1;
    }
    level = (level + 1).min(MAX_LEVELS);

    let adjective = tok(i);
    let mut c_ntotal = 0;
    let mut c_dtotal = 0;
    for j in 0..level {
        c_n[j] = c_nms[j] + c_nfs[j] + c_nmp[j] + c_nfp[j] + c_ncs[j] + c_ncp[j] + c_nmn[j];
        c_d[j] = c_dms[j] + c_dfs[j] + c_dmp[j] + c_dfp[j];
        c_ntotal += c_n[j];
        c_dtotal += c_d[j];
        // exceptions: adjective is plural and there are several nouns before
        if has(adjective, &P.adjectiu_mp)
            && (c_n[j] > 1 || c_d[j] > 1)
            && (c_nms[j] + c_nmn[j] + c_nmp[j] + c_ncs[j] + c_ncp[j] + c_dms[j] + c_dmp[j]) > 0
            && (c_nfs[j] + c_nfp[j] <= c_nt[j])
        {
            return None;
        }
        if has(adjective, &P.adjectiu_fp)
            && (c_n[j] > 1 || c_d[j] > 1)
            && ((c_nms[j] + c_nmp[j] + c_nmn[j] + c_dms[j] + c_dmp[j]) == 0
                || (c_nt[j] > 0 && c_nfs[j] + c_nfp[j] >= c_nt[j]))
        {
            return None;
        }
        // adjective can't be singular
        if c_n[j] + c_d[j] > 0 {
            is_plural = is_plural && c_d[j] > 1;
            can_be_p = can_be_p || c_n[j] > 1;
        }
    }
    // comma + plural noun
    is_plural = is_plural
        || (i > 2
            && c_nmp[0] + c_nfp[0] + c_ncp[0] > 0
            && tok(i - 2).word().text().as_str() == ",");
    // there is no noun (no determiner)
    if c_ntotal == 0 && c_dtotal == 0 {
        return None;
    }

    // patterns according to the analyzed adjective
    let (subst, adj, gn) = if has(adjective, &P.adjectiu_cs) {
        (&P.subst_cs, &P.adjectiu_s, &P.gn_cs)
    } else if has(adjective, &P.adjectiu_cp) {
        (&P.subst_cp, &P.adjectiu_p, &P.gn_cp)
    } else if has(adjective, &P.adjectiu_ms) {
        (&P.subst_ms, &P.adjectiu_ms, &P.gn_ms)
    } else if has(adjective, &P.adjectiu_fs) {
        (&P.subst_fs, &P.adjectiu_fs, &P.gn_fs)
    } else if has(adjective, &P.adjectiu_mp) {
        (&P.subst_mp, &P.adjectiu_mp, &P.gn_mp)
    } else if has(adjective, &P.adjectiu_fp) {
        (&P.subst_fp, &P.adjectiu_fp, &P.gn_fp)
    } else {
        return None;
    };

    // combinations Det/Nom + adv (1,2..) + adj: if there is agreement, the rule doesn't match
    let mut j = 1;
    let mut keep_count = true;
    while before(j) && keep_count {
        let t = tok(i - j);
        if (has(t, &P.nom_det) && has(t, gn)) || (!has(t, &P.gn) && has(t, subst)) {
            return None; // there is a previous agreeing noun
        }
        keep_count = !has(t, &P.nom_det);
        j += 1;
    }

    // necessary condition: previous token is a non-agreeing noun, or it is adjective or adverb
    // (not preceded by verb)
    let prev = tok(i - 1);
    let necessary = (has(prev, &P.nom) && !has(prev, subst))
        || (has(prev, &P.adjectiu) && !has(prev, gn))
        || (has(prev, &P.adjectiu) && !has(prev, adj))
        || (i > 2
            && has(prev, &P.adverbis_acceptats)
            && !has(tok(i - 2), &P.verb)
            && !has(tok(i - 2), &P.preposicions))
        || (i > 3
            && has(prev, &P.loc_adv)
            && has(tok(i - 2), &P.loc_adv)
            && !has(tok(i - 3), &P.verb)
            && !has(tok(i - 3), &P.preposicions));
    if !necessary {
        return None;
    }

    // adjective can't be singular. The rule matches
    if !(is_plural && has(adjective, &P.adjectiu_s)) {
        // look into previous words
        let mut j = 1;
        let mut apparitions = Apparitions::default();
        while before(j) && apparitions.keep_counting(tok(i - j)) && (level > 1 || j < 4) {
            let t = tok(i - j);
            if !has(t, &P.gn) && has(t, &P.nom_det) && has(t, subst) {
                return None; // there is a previous agreeing noun
            } else if has(t, gn) {
                return None; // there is a previous agreeing adjective (in a nominal group)
            }
            apparitions.update(t);
            j += 1;
        }
    }

    // the rule matches: synthesize suggestions
    let synth = |lemma: &str, pattern: &str| -> Vec<String> {
        let target = re(pattern);
        tagger
            .synthesize(lemma, |pos| target.is_match(pos))
            .into_iter()
            .map(str::to_string)
            .collect()
    };
    let mut suggestions: Vec<String> = Vec::new();
    if let Some(lemma) = lemma_of(adjective, &P.adjectiu_cs) {
        suggestions.extend(synth(lemma, "A..CP."));
    }
    if suggestions.is_empty() {
        if let Some(lemma) = lemma_of(adjective, &P.adjectiu_cp) {
            suggestions.extend(synth(lemma, "A..CS."));
        }
    }
    if suggestions.is_empty() && is_plural {
        if let Some(lemma) = lemma_of(adjective, &P.adjectiu_p) {
            suggestions.extend(synth(lemma, "A...P.|V.P..P.|PX..P.*"));
        }
    }
    if let (Some(lemma), true) = (lemma_of(adjective, &P.adjectiu), suggestions.is_empty()) {
        if can_be_ms && !is_plural {
            suggestions.extend(synth(lemma, "A..MS.|V.P..SM|PX.MS.*"));
        }
        if can_be_fs && !is_plural {
            suggestions.extend(synth(lemma, "A..FS.|V.P..SF|PX.FS.*"));
        }
        if can_be_mp {
            suggestions.extend(synth(lemma, "A..MP.|V.P..PM|PX.MP.*"));
        }
        if can_be_fp {
            suggestions.extend(synth(lemma, "A..FP.|V.P..PF|PX.FP.*"));
        }
        if can_be_ms && (is_plural || can_be_p) {
            suggestions.extend(synth(lemma, "A..MP.|V.P..PM|PX.MP.*"));
        }
        if can_be_fs && !can_be_ms && (is_plural || can_be_p) {
            suggestions.extend(synth(lemma, "A..FP.|V.P..PF|PX.FP.*"));
        }
    }
    // avoid the original token as suggestion (`List.remove`: the first one)
    let original = adjective.word().text().as_str();
    if let Some(k) = suggestions
        .iter()
        .position(|x| *x == original.to_lowercase())
    {
        suggestions.remove(k);
    }
    if suggestions.is_empty() {
        return None;
    }

    let mut out = Vec::new();
    if add_comma {
        out.push(format!(", {}", original));
        out.extend(suggestions.into_iter().map(|x| format!(" {}", x)));
    } else {
        out = suggestions;
    }
    let mut distinct = Vec::new();
    for x in out {
        if !distinct.contains(&x) {
            distinct.push(x);
        }
    }
    Some(distinct)
}
