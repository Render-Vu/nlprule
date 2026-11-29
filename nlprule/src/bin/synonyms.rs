//! Looks up the synonyms of a word, inflected like it and agreeing with its context.
//!
//! ```bash
//! cargo run --release --features bin --bin synonyms -- -t storage/es_tokenizer.bin "anduvieron"
//! ./target/release/synonyms -t storage/es_tokenizer.bin -w casa "Vivían en una casa pequeña"
//! ```
//!
//! The word is the last one of the text, or the first one equal to `--word`. Without a text, reads one
//! text per line from stdin (`palabra` or `frase | palabra`).

use clap::{Arg, Command};
use nlprule::{
    thesaurus::{Synonym, Thesaurus},
    types::Token,
    Tokenizer,
};
use serde_json::json;
use std::{
    fs::File,
    io::{self, BufRead, BufReader, Write},
    path::Path,
    time::Instant,
};

struct Opts {
    text: Option<String>,
    word: Option<String>,
    tokenizer: String,
    thesaurus: Vec<String>,
    json: bool,
}

impl Opts {
    fn parse() -> Self {
        let matches = Command::new("synonyms")
            .about("Synonyms of a word, inflected like it (\"anduvieron\" -> \"caminaron\").")
            .arg(Arg::new("text").help(
                "A word, or a sentence with the word (the last one, or --word). If omitted, texts are \
                 read line by line from stdin, as `text` or `text | word`.",
            ))
            .arg(
                Arg::new("word")
                    .long("word")
                    .short('w')
                    .takes_value(true)
                    .help("The word of the text to look up (its first occurrence)."),
            )
            .arg(
                Arg::new("tokenizer")
                    .long("tokenizer")
                    .short('t')
                    .takes_value(true)
                    .required(true),
            )
            .arg(
                Arg::new("thesaurus")
                    .long("thesaurus")
                    .short('T')
                    .takes_value(true)
                    .multiple_occurrences(true)
                    .help(
                        "Thesaurus in the MyThes format; can be repeated. Default: \
                         es_thesaurus.txt next to the tokenizer.",
                    ),
            )
            .arg(Arg::new("json").long("json").help("Print the result as JSON."))
            .get_matches();

        let tokenizer = matches.value_of("tokenizer").expect("required").to_string();
        let thesaurus = match matches.values_of("thesaurus") {
            Some(paths) => paths.map(str::to_string).collect(),
            None => vec![Path::new(&tokenizer)
                .with_file_name("es_thesaurus.txt")
                .to_string_lossy()
                .into_owned()],
        };

        Opts {
            text: matches.value_of("text").map(str::to_string),
            word: matches.value_of("word").map(str::to_string),
            tokenizer,
            thesaurus,
            json: matches.is_present("json"),
        }
    }
}

fn is_word(token: &Token) -> bool {
    token
        .word()
        .text()
        .as_str()
        .chars()
        .any(char::is_alphanumeric)
}

/// "anduvieron (andar)", with the notes and a mark for nouns of the other gender.
fn describe(synonym: &Synonym) -> String {
    let mut out = synonym.form.clone();
    if synonym.lemma != synonym.form {
        out.push_str(&format!(" ({})", synonym.lemma));
    }
    if let Some(note) = &synonym.note {
        out.push_str(&format!(" [{}]", note));
    }
    if synonym.other_gender {
        out.push_str(" ⚥");
    }
    out
}

fn main() {
    env_logger::init();
    let opts = Opts::parse();

    let start = Instant::now();
    let tokenizer = Tokenizer::new(&opts.tokenizer).expect("can load tokenizer");
    let files = opts.thesaurus.iter().map(|path| {
        BufReader::new(
            File::open(path).unwrap_or_else(|e| panic!("can open thesaurus {}: {}", path, e)),
        )
    });
    let thesaurus = Thesaurus::from_readers(files).expect("can read thesaurus");
    eprintln!(
        "loaded in {:.2?} ({} entries)",
        start.elapsed(),
        thesaurus.len()
    );

    // returns whether a word was found
    let run = |text: &str, word: Option<&str>| -> bool {
        let wanted = word.map(str::to_lowercase);
        let mut found = None;
        for sentence in tokenizer.pipe(text) {
            let tokens = sentence.tokens();
            let index = match &wanted {
                Some(wanted) => tokens
                    .iter()
                    .position(|t| t.word().text().as_str().to_lowercase() == *wanted),
                None => tokens.iter().rposition(is_word),
            };
            if let Some(index) = index {
                found = Some((
                    tokens[index].word().text().as_str().to_string(),
                    thesaurus.lookup(&sentence, index),
                ));
                if wanted.is_some() {
                    break;
                }
            }
        }

        let (word, readings) = match found {
            Some(found) => found,
            None => {
                eprintln!("no word {:?} in {:?}", word.unwrap_or(""), text);
                return false;
            }
        };

        if opts.json {
            println!("{}", json!({ "word": word, "readings": readings }));
            return true;
        }
        if readings.is_empty() {
            println!("{}: sin sinónimos", word);
        }
        for reading in &readings {
            if reading.pos.is_empty() {
                println!("{} ({})", word, reading.lemma);
            } else {
                println!("{} ({}, {})", word, reading.lemma, reading.pos);
            }
            for (i, sense) in reading.senses.iter().enumerate() {
                let terms: Vec<_> = sense.iter().map(describe).collect();
                println!("  {}. {}", i + 1, terms.join(", "));
            }
            if !reading.antonyms.is_empty() {
                let terms: Vec<_> = reading.antonyms.iter().map(describe).collect();
                println!("  antónimos: {}", terms.join(", "));
            }
        }
        true
    };

    match &opts.text {
        Some(text) => {
            if !run(text, opts.word.as_deref()) {
                std::process::exit(1);
            }
        }
        None => {
            let stdin = io::stdin();
            print!("> ");
            io::stdout().flush().ok();
            for line in stdin.lock().lines() {
                let line = line.expect("can read stdin");
                let (text, word) = match line.rsplit_once('|') {
                    Some((text, word)) => (text.trim(), Some(word.trim())),
                    None => (line.trim(), opts.word.as_deref()),
                };
                if !text.is_empty() {
                    run(text, word);
                }
                print!("> ");
                io::stdout().flush().ok();
            }
        }
    }
}
