//! Spell checking for Spanish. The expected suggestions are what LanguageTool 6.8 gives for the same words.
//! Needs `storage/es_tokenizer.bin`, `storage/es_rules.bin` and `storage/es_freq.txt` (`scripts/download_es.sh`).

use lazy_static::lazy_static;
use nlprule::{complete::Frequencies, native::NativeRules, spell::Speller, Rules, Tokenizer};
use std::{fs::File, io::BufReader, sync::Arc};

fn open(path: &str) -> BufReader<File> {
    BufReader::new(File::open(path).unwrap())
}

lazy_static! {
    static ref TOKENIZER: Tokenizer = Tokenizer::new("../storage/es_tokenizer.bin").unwrap();
    static ref SPELLER: Speller = Speller::new()
        .with_accepted(open("../binaries/es/es_spelling.txt"))
        .unwrap()
        .with_prohibited(open("../binaries/es/es_prohibit.txt"))
        .unwrap()
        .with_ignored(open("../binaries/es/es_ignore.txt"))
        .unwrap()
        .with_frequencies(Arc::new(
            Frequencies::from_path("../storage/es_freq.txt").unwrap()
        ));
    static ref NATIVE: NativeRules = NativeRules::spanish().with_speller(SPELLER.clone());
}

fn misspelled(word: &str) -> bool {
    SPELLER.is_misspelled(TOKENIZER.tagger(), word)
}

fn suggest(word: &str) -> Vec<String> {
    SPELLER.suggest(TOKENIZER.tagger(), word)
}

fn starts_with(word: &str, expected: &[&str]) {
    let suggestions = suggest(word);
    assert_eq!(
        &suggestions[..expected.len().min(suggestions.len())],
        expected,
        "{:?}",
        word
    );
}

#[test]
fn detects_misspellings() {
    for word in ["interezante", "exámen", "fuistes", "kasa", "cpal", "españa"] {
        assert!(misspelled(word), "{:?}", word);
    }
    // prohibit.txt
    assert!(misspelled("sólo"));
    for word in [
        "casa",
        "Casa",
        "CASA",
        "España",
        "Gatwick",        // spelling.txt
        "upgrade",        // ignore.txt
        "físico-químico", // all parts known
        "3D",
        "1,5",
        "¿",
    ] {
        assert!(!misspelled(word), "{:?}", word);
    }
}

#[test]
fn suggests_like_languagetool() {
    starts_with(
        "kasa",
        &[
            "casa", "pasa", "basa", "masa", "tasa", "asa", "rasa", "gasa",
        ],
    );
    starts_with("fuistes", &["quistes", "fustes", "fuiste", "fuisteis"]);
    starts_with("exámen", &["examen", "eximen"]);
    starts_with("haver", &["haber", "háber", "hacer", "saber", "caber"]);
    starts_with("aora", &["ahora", "hora", "abra", "adora", "aorta", "aura"]);
    // replacement pair ll/y
    starts_with("llendo", &["yendo", "lleno"]);
    // transposition of identical letters only ("camino", not "caminó")
    starts_with("camion", &["camión", "camino", "catión", "camisón"]);
    starts_with("Mexico", &["México", "Médico", "Léxico"]);
    starts_with("Interezante", &["Interesante"]);
    starts_with("INTEREZANTE", &["INTERESANTE"]);
    // nothing within one edit: edit distance 2
    assert!(suggest("esepcion").contains(&"excepción".to_string()));
}

/// (matched text, rule id, first replacement) of each suggestion.
fn check(text: &str, rules: Option<&Rules>) -> Vec<(String, String, Option<String>)> {
    let chars: Vec<char> = text.chars().collect();
    TOKENIZER
        .pipe(text)
        .flat_map(|sentence| match rules {
            Some(rules) => NATIVE.apply_with(&sentence, rules),
            None => NATIVE.apply(&sentence),
        })
        .map(|s| {
            (
                chars[s.span().char().clone()].iter().collect(),
                s.source().split('/').nth(1).unwrap().to_string(),
                s.replacements().first().cloned(),
            )
        })
        .collect()
}

#[test]
fn spelling_rule() {
    assert_eq!(
        check("Ese libro es muy interezante.", None),
        vec![(
            "interezante".to_string(),
            "MORFOLOGIK_RULE_ES".to_string(),
            Some("interesante".to_string())
        )]
    );
    // a period that ends the sentence is not an abbreviation
    assert_eq!(
        check("Vivo en una kasa. Es bonita.", None),
        vec![(
            "kasa".to_string(),
            "MORFOLOGIK_RULE_ES".to_string(),
            Some("casa".to_string())
        )]
    );
    // file names, versions, inline code and abbreviations are not words to check
    for text in [
        "Edita README.md y Cargo.toml en chip/libc.c.",
        "Es la versión v0.3 del `toml`.",
        "Hay muchos, p. ej. los de la lista.",
    ] {
        assert_eq!(check(text, None), vec![], "{:?}", text);
    }
}

#[test]
fn other_rules_win_over_spelling() {
    let rules = Rules::new("../storage/es_rules.bin").unwrap();
    let ids: Vec<String> = check("Ojalá haiga sol mañana.", Some(&rules))
        .into_iter()
        .map(|(_, id, _)| id)
        .collect();
    assert!(ids.contains(&"HAIGA".to_string()), "{:?}", ids);
    assert!(
        !ids.contains(&"MORFOLOGIK_RULE_ES".to_string()),
        "{:?}",
        ids
    );
}
