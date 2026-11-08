//! Native (Rust) rules for Spanish. The expected results are what LanguageTool 6.8 reports for the same texts.
//! Needs `storage/es_tokenizer.bin` (`scripts/download_es.sh`).

use lazy_static::lazy_static;
use nlprule::{native::NativeRules, Tokenizer};
use std::{fs::File, io::BufReader};

lazy_static! {
    static ref TOKENIZER: Tokenizer = Tokenizer::new("../storage/es_tokenizer.bin").unwrap();
    static ref RULES: NativeRules = NativeRules::spanish()
        .with_replacements(BufReader::new(
            File::open("../binaries/es/es_replace.txt").unwrap()
        ))
        .unwrap();
}

/// (matched text, rule id, replacements) of each suggestion.
fn check(text: &str) -> Vec<(String, String, Vec<String>)> {
    let chars: Vec<char> = text.chars().collect();
    RULES
        .suggest(text, &TOKENIZER)
        .into_iter()
        .map(|s| {
            let span = s.span().char().clone();
            let id = s.source().split('/').nth(1).unwrap().to_string();
            (chars[span].iter().collect(), id, s.replacements().to_vec())
        })
        .collect()
}

fn one(text: &str, matched: &str, id: &str, replacements: &[&str]) {
    assert_eq!(
        check(text),
        vec![(
            matched.to_string(),
            id.to_string(),
            replacements.iter().map(|r| r.to_string()).collect()
        )],
        "{:?}",
        text
    );
}

fn none(text: &str) {
    assert_eq!(check(text), vec![], "{:?}", text);
}

#[test]
fn question_mark() {
    one(
        "Ayer fuistes al cine?",
        "Ayer",
        "ES_QUESTION_MARK",
        &["¿Ayer"],
    );
    one("Qué alegría verte!", "Qué", "ES_QUESTION_MARK", &["¡Qué"]);
    one(
        "Juan, vienes mañana?",
        "Juan",
        "ES_QUESTION_MARK",
        &["¿Juan"],
    );
    one("(Vienes?)", "Vienes", "ES_QUESTION_MARK", &["¿Vienes"]);
    one("Eh!!", "Eh", "ES_QUESTION_MARK", &["¡Eh"]);
    none("Juan, ¿vienes mañana?");
    none("¡Qué alegría verte!");
}

#[test]
fn word_repeat() {
    one(
        "Fuimos a la la playa.",
        "la la",
        "SPANISH_WORD_REPEAT_RULE",
        &["la"],
    );
    one(
        "Dijo Es es y se fue.",
        "Es es",
        "SPANISH_WORD_REPEAT_RULE",
        &["Es"],
    );
    one(
        "Dijo y y y se fue.",
        "y y",
        "SPANISH_WORD_REPEAT_RULE",
        &["y"],
    );
    for text in [
        "Dijo no no y se fue.",
        "Sí sí, ya voy.",
        "Dijo el el y se fue.",
        "Dijo tic tac y se fue.",
        "Dijo 1 1 y se fue.",
        "Dijo muy, muy bien.",
    ] {
        none(text);
    }
}

#[test]
fn comma_parenthesis_whitespace() {
    one(
        "Hola , ¿cómo estás?",
        " ,",
        "COMMA_PARENTHESIS_WHITESPACE",
        &[","],
    );
    one(
        "Hola ,adiós.",
        " ,",
        "COMMA_PARENTHESIS_WHITESPACE",
        &[", "],
    );
    one(
        "Vale,pero no.",
        ",pero",
        "COMMA_PARENTHESIS_WHITESPACE",
        &[", pero"],
    );
    one(
        "Hola,¿qué tal?",
        ",¿",
        "COMMA_PARENTHESIS_WHITESPACE",
        &[", ¿"],
    );
    one("Hola .", " .", "COMMA_PARENTHESIS_WHITESPACE", &["."]);
    assert_eq!(
        check("Es ( muy ) caro."),
        vec![
            (
                "( ".to_string(),
                "COMMA_PARENTHESIS_WHITESPACE".to_string(),
                vec!["(".to_string()]
            ),
            (
                " )".to_string(),
                "COMMA_PARENTHESIS_WHITESPACE".to_string(),
                vec![")".to_string()]
            ),
        ]
    );
    for text in [
        "Son 1,5 kilos.",
        "Bueno ...",
        "Hola ; adiós.",
        "Fue el 3 .5",
        "Vale,\"pero\" no.",
        "Ve a la tienda[ ahora ].",
    ] {
        none(text);
    }
}

#[test]
fn uppercase_sentence_start() {
    one(
        "el lunes empieza el curso.",
        "el",
        "UPPERCASE_SENTENCE_START",
        &["El"],
    );
    one(
        "Hola. el lunes vienes.",
        "el",
        "UPPERCASE_SENTENCE_START",
        &["El"],
    );
    one(
        "«hola», dijo.",
        "hola",
        "UPPERCASE_SENTENCE_START",
        &["Hola"],
    );
    one(
        "Primera línea.\nsegunda línea.",
        "segunda",
        "UPPERCASE_SENTENCE_START",
        &["Segunda"],
    );
    one(
        "Párrafo uno.\n\notro párrafo.",
        "otro",
        "UPPERCASE_SENTENCE_START",
        &["Otro"],
    );
    for text in [
        "iPhone es caro.",
        "3 personas vinieron.",
        "Bueno... vamos a ver.",
        "- hola a todos.",
        "a) primero, b) segundo.",
        "www.google.com es útil.",
        "Esto es una frase\nque sigue en otra línea.",
        "Hola, ¿qué tal? bien.",
        // unknown words: LanguageTool reports them as misspellings instead
        "Hola. cpal es rápido.",
        // abbreviations do not end the sentence (fixed segmentation)
        "Tiene var. de altura.",
        "Lo dijo el Sr. García y el núm. de casos sube.",
        "Usa aprox. dos litros.",
    ] {
        none(text);
    }
    one(
        "Ver pág. siguiente.",
        "siguiente",
        "UPPERCASE_SENTENCE_START",
        &["Siguiente"],
    );
}

#[test]
fn whitespace() {
    one("Hubo un error  grave.", "  ", "WHITESPACE_RULE", &[" "]);
    one("Hola:  adiós.", "  ", "WHITESPACE_RULE", &[" "]);
    none("Hola.  Adiós.");
}

#[test]
fn simple_replace() {
    one(
        "Yo andé por el parque.",
        "andé",
        "ES_SIMPLE_REPLACE_SIMPLE_ANDÉ",
        &["anduve"],
    );
    one(
        "Andé mucho.",
        "Andé",
        "ES_SIMPLE_REPLACE_SIMPLE_ANDÉ",
        &["Anduve"],
    );
    one(
        "ANDÉ mucho.",
        "ANDÉ",
        "ES_SIMPLE_REPLACE_SIMPLE_ANDÉ",
        &["ANDUVE"],
    );
    one(
        "A ago eso.",
        "ago",
        "ES_SIMPLE_REPLACE_SIMPLE_AGO",
        &["hago", "algo"],
    );
    assert!(RULES.n_replacements() > 200);
}
