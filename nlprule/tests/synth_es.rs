//! Synthesis of forms for Spanish (lemma + POS tag -> forms), as LanguageTool's synthesizer.
//! Needs `storage/es_tokenizer.bin` (`scripts/download_es.sh`).

use lazy_static::lazy_static;
use nlprule::Tokenizer;

lazy_static! {
    static ref TOKENIZER: Tokenizer = Tokenizer::new("../storage/es_tokenizer.bin").unwrap();
}

fn synth(lemma: &str, tag: &str) -> Vec<&'static str> {
    TOKENIZER.tagger().synthesize(lemma, |pos| pos == tag)
}

#[test]
fn synthesizes_forms() {
    assert_eq!(synth("haber", "VAII3S0"), vec!["había"]);
    assert_eq!(synth("haber", "VAIS3S0"), vec!["hubo"]);
    assert_eq!(synth("casa", "NCFP000"), vec!["casas"]);
    assert_eq!(synth("negro", "AQ0MP0"), vec!["negros"]);
    assert_eq!(synth("ir", "VMIS3S0"), vec!["fue"]);
    assert_eq!(synth("mí", "PP1CSO00"), vec!["mí"]);
    // regular expressions over the tag, results in byte order
    let tagger = TOKENIZER.tagger();
    assert_eq!(
        tagger.synthesize("haber", |pos| pos.starts_with("VASI3S")),
        vec!["hubiera", "hubiese"]
    );
    assert!(synth("haber", "NCFP000").is_empty());
    assert!(synth("noexiste", "NCFP000").is_empty());
}

lazy_static! {
    static ref RULES: nlprule::Rules = nlprule::Rules::new("../storage/es_rules.bin").unwrap();
}

/// The replacements of the suggestions of rule `id` (the group ID, e.g. "HAN_HABIDO") for `text`,
/// whether other suggestions overlap them or not.
fn replacements(text: &str, id: &str) -> Vec<Vec<String>> {
    TOKENIZER
        .pipe(text)
        .flat_map(|sentence| RULES.apply_all(&sentence))
        .filter(|s| s.source().split('/').nth(1) == Some(id))
        .map(|s| s.replacements().to_vec())
        .collect()
}

#[test]
fn rules_with_synthesis() {
    // haber impersonal: the plural of "haber" in 3rd person singular, same tense
    assert_eq!(
        replacements("Habían muchas personas en la fiesta.", "ID_HUBO_HUBIERON"),
        vec![vec!["Había"]]
    );
    assert_eq!(
        replacements(
            "Hubieron muchos problemas durante el viaje.",
            "ID_HUBO_HUBIERON"
        ),
        vec![vec!["Hubo"]]
    );
    assert_eq!(
        replacements("Mañana habrán más de cien invitados.", "ID_HUBO_HUBIERON"),
        vec![vec!["habrá"]]
    );
    assert_eq!(
        replacements("Han habido varias quejas este mes.", "HAN_HABIDO"),
        vec![vec!["Ha"]]
    );
    // several forms: one suggestion each, in alphabetical order (as LanguageTool)
    assert_eq!(
        replacements(
            "Si no hubiesen habido tantos casos, se habría acabado.",
            "HAN_HABIDO"
        ),
        vec![vec!["hubiera", "hubiese"]]
    );
    // a lemma as text of the match: "mí" with the person of "mío"
    assert_eq!(
        replacements("Vive detrás mío.", "DETRAS_PX"),
        vec![vec!["detrás de mí"]]
    );
    // not when "haber" is an auxiliary
    assert!(replacements("Ellos habían nacido para jugar.", "ID_HUBO_HUBIERON").is_empty());
}

#[test]
fn rules_with_filter() {
    // AdvancedSynthesizerFilter: the lemma of one token with the gender and number of another
    assert_eq!(
        replacements("La tres reglas son estas.", "AGREEMENT_DET_GN"),
        vec![vec!["Las tres"]]
    );
    assert_eq!(
        replacements("Las casa blanca son bonitas.", "AGREEMENT_DET_GN"),
        vec![vec!["La casa"]]
    );
    // without a suggestion in the rule, the synthesized forms (with the token at the sentence start
    // counted, as LanguageTool)
    assert_eq!(
        replacements("La casa es bonito.", "CONCORDANCIAS_ATRIBUTO"),
        vec![vec!["bonita"]]
    );
    assert_eq!(
        replacements("El agua está frío.", "CONCORDANCIAS_ATRIBUTO"),
        vec![vec!["fría"]]
    );
    assert_eq!(
        replacements("Ellos no son muy bonitas.", "CONCORDANCIAS_ATRIBUTO"),
        vec![vec!["bonitos"]]
    );
    assert!(replacements("La casa es bonita.", "CONCORDANCIAS_ATRIBUTO").is_empty());
}

/// Replacements and message of the suggestions of rule `id` (group ID) for `text`, without the
/// repeated ones of several subrules (the server keeps one per group, as LanguageTool).
fn suggestions(text: &str, id: &str) -> Vec<(Vec<String>, String)> {
    let mut out: Vec<_> = TOKENIZER
        .pipe(text)
        .flat_map(|sentence| RULES.apply_all(&sentence))
        .filter(|s| s.source().split('/').nth(1) == Some(id))
        .map(|s| (s.replacements().to_vec(), s.message().to_string()))
        .collect();
    out.dedup();
    out
}

#[test]
fn confusion_check_filter() {
    // ConfusionCheckFilter (confusion_pairs.txt), checked against LanguageTool 6.8
    let tilde = "Si es adjetivo o nombre, se escribe con tilde.";
    let other = "Si es adjetivo o nombre, se escribe de otra manera.";
    // several subrules can match (the server keeps one, as LanguageTool): the expected one is there
    let has = |text: &str, id: &str, r: &str, m: &str| {
        suggestions(text, id).contains(&(vec![r.to_string()], m.to_string()))
    };
    assert!(has(
        "Tengo un deposito en el banco.",
        "DIACRITICS_VERB_N_ADJ",
        "depósito",
        tilde
    ));
    assert!(has(
        "El termino de la reunión fue tarde.",
        "DIACRITICS_VERB_N_ADJ",
        "El término",
        tilde
    ));
    // the case of the word, also at the sentence start (`{suggestion}` -> `{Suggestion}`)
    assert!(has(
        "El CAPITULO final es largo.",
        "DIACRITICS_VERB_N_ADJ",
        "El CAPÍTULO",
        tilde
    ));
    assert!(has(
        "Capitulo 3.",
        "DIACRITICS_BY_GROUPS",
        "Capítulo",
        tilde
    ));
    // not only a tilde: the message changes
    assert!(has(
        "Es un echo muy grave.",
        "DIACRITICS_VERB_N_ADJ",
        "hecho",
        other
    ));
    // the verb: no match
    assert!(suggestions("Yo termino el trabajo hoy.", "DIACRITICS_VERB_N_ADJ").is_empty());
    assert!(suggestions("Deposito el dinero cada mes.", "DIACRITICS_VERB_N_ADJ").is_empty());
}

#[test]
fn postponed_adjective_concordance_filter() {
    // PostponedAdjectiveConcordanceFilter, checked against LanguageTool 6.8
    let first = |text: &str| {
        TOKENIZER
            .pipe(text)
            .flat_map(|sentence| RULES.apply_all(&sentence))
            .find(|s| s.source().split('/').nth(1) == Some("AGREEMENT_POSTPONED_ADJ"))
            .map(|s| (s.span().char().clone(), s.replacements().to_vec()))
    };
    assert_eq!(
        first("Compré unos zapatos negra."),
        Some((20..25, vec!["negros".to_string()]))
    );
    assert_eq!(
        first("La casa del pueblo blancas."),
        Some((19..26, vec!["blanco".to_string(), "blanca".to_string()]))
    );
    assert_eq!(
        first("El impulso motriz."),
        Some((11..17, vec!["motor".to_string()]))
    );
    // addComma: the match starts one char before (the space)
    assert_eq!(
        first("Disculpe el retraso maestra."),
        Some((
            19..27,
            vec![", maestra".to_string(), " maestro".to_string()]
        ))
    );
    // agreeing with a noun before
    assert_eq!(first("Compré unos zapatos negros."), None);
    assert_eq!(first("La casa del pueblo blanca."), None);
}

#[test]
fn rules_without_suggestion() {
    // only a message, as in LanguageTool
    assert_eq!(
        replacements("Nació el 32/01/1985.", "NUMBER_DAYS_MONTH"),
        vec![Vec::<String>::new()]
    );
    assert_eq!(
        replacements("Fue en el siglo XIIV.", "ROMAN_NUMERALS_CHECK"),
        vec![Vec::<String>::new()]
    );
}

#[test]
fn suppress_misspelled_suggestions_filter() {
    // SpanishSuppressMisspelledSuggestionsFilter: the suggestions must be correct words
    let speller = nlprule::spell::Speller::new();
    let with = |text: &str, speller: Option<&nlprule::spell::Speller>| -> Vec<Vec<String>> {
        TOKENIZER
            .pipe(text)
            .flat_map(|sentence| RULES.apply_all_with(&sentence, speller))
            .filter(|s| s.source().split('/').nth(1) == Some("NO_SEPARADO"))
            .map(|s| s.replacements().to_vec())
            .collect()
    };
    assert_eq!(
        with("Eso es fito-sanitario.", Some(&speller)),
        vec![vec!["fitosanitario".to_string()]]
    );
    // "fitoxqzw" is not a word: no suggestion left, no match
    assert!(with("Eso es fito-xqzw.", Some(&speller)).is_empty());
    // without a speller nothing is misspelled, as in LanguageTool
    assert_eq!(
        with("Eso es fito-xqzw.", None),
        vec![vec!["fitoxqzw".to_string()]]
    );
}

#[test]
fn find_suggestions_filter() {
    // FindSuggestionsFilter: similar words of the dictionary with the wanted tag, checked against LanguageTool 6.8
    let speller = nlprule::spell::Speller::new()
        .with_frequencies(std::sync::Arc::new(
            nlprule::complete::Frequencies::from_path("../storage/es_freq.txt").unwrap(),
        ));
    let first = |text: &str, id: &str, speller: Option<&nlprule::spell::Speller>| {
        TOKENIZER
            .pipe(text)
            .flat_map(|sentence| RULES.apply_all_with(&sentence, speller))
            .find(|s| s.source().split('/').nth(1) == Some(id))
            .map(|s| s.replacements().to_vec())
    };
    let strings = |x: &[&str]| x.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    assert_eq!(
        first("¿Por qué he decido dejar de fumar?", "HE_E", Some(&speller)),
        Some(strings(&["he decidido", "he debido", "he decaído", "he mecido"]))
    );
    assert_eq!(
        first("Le daos esto a tu hermano.", "WRONG_IMPERATIVE", Some(&speller)),
        Some(strings(&["das", "damos", "dais"]))
    );
    // `wordFrom:inmarker`, a capitalized word
    assert_eq!(
        first("Est`n aquí.", "APOSTROFO_ACENTO", Some(&speller)),
        Some(strings(&["Están", "Estén"]))
    );
    // `suppressMatch:true` and no speller: no suggestion, no match
    assert_eq!(first("Est`n aquí.", "APOSTROFO_ACENTO", None), None);
}

#[test]
fn suppress_misspelled_suggestions() {
    // `suppress_misspelled="yes"`: the forms of the matches must be known to the tagger, checked against
    // LanguageTool 6.8
    assert!(replacements("Cuenta con hablantes en todo el mundo.", "NO_SEPARADO").is_empty());
    assert_eq!(
        replacements("Él es co responsable de los gastos.", "NO_SEPARADO"),
        vec![vec!["corresponsable"]]
    );
}

#[test]
fn remaining_filters() {
    // AddCommasFilter, DateCheckFilter, AdaptSuggestionsFilter (with include_skipped), checked against
    // LanguageTool 6.8
    let first = |text: &str, id: &str| {
        TOKENIZER
            .pipe(text)
            .flat_map(|sentence| RULES.apply_all(&sentence))
            .find(|s| s.source().split('/').nth(1) == Some(id))
            .map(|s| (s.span().char().clone(), s.replacements().to_vec()))
    };
    let strings = |x: &[&str]| x.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    assert_eq!(
        first("Sin embargo no vino a la fiesta.", "COMMA_MARCADOR_DISCURSIVO"),
        Some((4..11, strings(&["embargo,"])))
    );
    // with a year: does not depend on today
    assert_eq!(
        first("La reunión es el lunes, 7 de octubre de 2014.", "ES_DATE_WEEKDAY"),
        Some((17..25, strings(&["martes, 7", "lunes, 6"])))
    );
    assert_eq!(
        first("Eso permitió que los niños conocer el museo.", "PERMITIR_QUE_A"),
        Some((
            13..34,
            strings(&["a los niños conocer", "que los niños conocieran", "que los niños conociesen"])
        ))
    );
}
