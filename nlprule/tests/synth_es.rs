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
