//! Synonyms inflected like the word they replace. The thesaurus is a small one in the MyThes format with
//! entries taken from LibreOffice's Spanish thesaurus (`binaries/es/es_thesaurus.txt.gz`), plus
//! `storage/es_thesaurus.txt` for a check of the whole file.
//! Needs `storage/es_tokenizer.bin` and `storage/es_thesaurus.txt` (`scripts/download_es.sh`).

use lazy_static::lazy_static;
use nlprule::{
    thesaurus::{Synonyms, Thesaurus},
    Tokenizer,
};

const THESAURUS: &str = "UTF-8
correr|3
-|andar|transcurrir|pasar
-|embalar|acelerar|apresurarse|volar
-|hazaña
venir|1
-|acudir|presentarse|llegar
ir|1
-|marcharse|partir
grande|1
-|enorme|gigantesco|colosal
banco|1
-|banqueta|taburete|asiento
parir|1
-|alumbrar|dar a luz
ahorrativo|1
(adj.)|austero|frugal|gastador (Antónimo)
contento|1
-|alegre|feliz
rápidamente|1
-|deprisa|en un santiamén|hazaña
percatar|1
-|notar|percatar(se)
";

lazy_static! {
    static ref TOKENIZER: Tokenizer = Tokenizer::new("../storage/es_tokenizer.bin").unwrap();
    static ref THES: Thesaurus = Thesaurus::from_reader(THESAURUS.as_bytes()).unwrap();
}

/// The synonyms of `word` in `text`.
fn lookup_in(thesaurus: &Thesaurus, text: &str, word: &str) -> Vec<Synonyms> {
    for sentence in TOKENIZER.pipe(text) {
        if let Some(index) = sentence
            .tokens()
            .iter()
            .position(|t| t.word().text().as_str() == word)
        {
            return thesaurus.lookup(&sentence, index);
        }
    }
    panic!("{:?} is not in {:?}", word, text);
}

fn lookup(text: &str, word: &str) -> Vec<Synonyms> {
    lookup_in(&THES, text, word)
}

/// The forms of the first reading, all senses together.
fn forms(text: &str, word: &str) -> Vec<String> {
    let readings = lookup(text, word);
    assert!(
        !readings.is_empty(),
        "no synonyms for {:?} in {:?}",
        word,
        text
    );
    readings[0]
        .senses
        .iter()
        .flatten()
        .map(|s| s.form.clone())
        .collect()
}

#[test]
fn verbs_take_the_tag_of_the_word() {
    let readings = lookup("Los años corrieron deprisa", "corrieron");
    assert_eq!(readings.len(), 1);
    assert_eq!(
        (readings[0].lemma.as_str(), readings[0].pos.as_str()),
        ("correr", "VMIS3P0")
    );
    assert_eq!(
        forms("Los años corrieron deprisa", "corrieron"),
        [
            "anduvieron",
            "transcurrieron",
            "pasaron",
            "embalaron",
            "aceleraron",
            "se apresuraron",
            "volaron"
        ]
    );
    // a noun has no form for a verb: dropped, and so is its sense
    assert_eq!(readings[0].senses.len(), 2);
}

#[test]
fn pronominal_verbs_get_their_clitic() {
    assert!(forms("Corrimos a casa", "Corrimos").contains(&"Nos apresuramos".to_string()));
    assert!(forms("Ayer vino mi hermano", "vino").contains(&"se presentó".to_string()));
    // the clitic is already there
    assert_eq!(forms("Mi hermano se fue", "fue"), ["marchó", "partió"]);
    assert!(forms("Quiero correr", "correr").contains(&"apresurarse".to_string()));
    // the word itself is not a synonym
    assert_eq!(forms("Me percaté del error", "percaté"), ["noté"]);
}

#[test]
fn disambiguation_picks_the_reading() {
    // "vino" is "venir" here, not the noun
    let readings = lookup("Ayer vino mi hermano", "vino");
    assert!(readings.iter().all(|r| r.lemma == "venir"));
}

#[test]
fn verb_phrases_inflect_the_verb() {
    assert_eq!(
        forms("La vaca parió ayer", "parió"),
        ["alumbró", "dio a luz"]
    );
}

#[test]
fn adjectives_agree_with_the_context() {
    // "grande" has one form for both genders, its synonyms do not
    assert_eq!(
        forms("Es una casa grande", "grande"),
        ["enorme", "gigantesca", "colosal"]
    );
    assert_eq!(
        forms("Es un perro grande", "grande"),
        ["enorme", "gigantesco", "colosal"]
    );
    assert_eq!(
        forms("La casa es grande", "grande"),
        ["enorme", "gigantesca", "colosal"]
    );
    // before the noun
    assert_eq!(
        forms("Grandes casas", "Grandes"),
        ["Enormes", "Gigantescas", "Colosales"]
    );
    // the adjective reading first ("contentas" can also be a noun)
    let readings = lookup("Las niñas estaban contentas", "contentas");
    assert_eq!(readings[0].pos, "AQ0FP0");
    assert_eq!(
        forms("Las niñas estaban contentas", "contentas"),
        ["alegres", "felices"]
    );
}

#[test]
fn nouns_flag_another_gender() {
    let readings = lookup("Me senté en un banco", "banco");
    let sense = &readings[0].senses[0];
    let flagged: Vec<(&str, bool)> = sense
        .iter()
        .map(|s| (s.form.as_str(), s.other_gender))
        .collect();
    assert_eq!(
        flagged,
        [("banqueta", true), ("taburete", false), ("asiento", false)]
    );
    assert_eq!(
        forms("Hay dos bancos", "bancos"),
        ["banquetas", "taburetes", "asientos"]
    );
}

#[test]
fn antonyms_apart() {
    let readings = lookup("Es un hombre ahorrativo", "ahorrativo");
    assert_eq!(
        forms("Es un hombre ahorrativo", "ahorrativo"),
        ["austero", "frugal"]
    );
    let antonyms: Vec<&str> = readings[0]
        .antonyms
        .iter()
        .map(|s| s.form.as_str())
        .collect();
    assert_eq!(antonyms, ["gastador"]);
    let antonyms: Vec<String> = lookup("Son mujeres ahorrativas", "ahorrativas")[0]
        .antonyms
        .iter()
        .map(|s| s.form.clone())
        .collect();
    assert_eq!(antonyms, ["gastadoras"]);
}

#[test]
fn invariable_words_keep_phrases() {
    // adverbs: phrases as listed, a noun is dropped
    assert_eq!(
        forms("Lo hizo rápidamente", "rápidamente"),
        ["deprisa", "en un santiamén"]
    );
}

#[test]
fn case_is_kept() {
    assert_eq!(forms("Corrieron", "Corrieron")[0], "Anduvieron");
    assert_eq!(forms("CORRIERON", "CORRIERON")[0], "ANDUVIERON");
}

#[test]
fn words_without_entry() {
    assert!(lookup("Hola", "Hola").is_empty());
    assert!(lookup("Es un perro", "un").is_empty());
}

#[test]
fn whole_thesaurus() {
    let thesaurus = Thesaurus::from_path("../storage/es_thesaurus.txt").unwrap();
    assert_eq!(thesaurus.len(), 21846);
    let readings = lookup_in(&thesaurus, "Los años corrieron deprisa", "corrieron");
    let all: Vec<&str> = readings[0]
        .senses
        .iter()
        .flatten()
        .map(|s| s.form.as_str())
        .collect();
    for form in ["anduvieron", "transcurrieron", "huyeron", "se apresuraron"] {
        assert!(all.contains(&form), "{} not in {:?}", form, all);
    }
    assert!(!all.contains(&"hazaña"));
}
