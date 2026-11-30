use clap::{Arg, Command};
use nlprule::{rules::Rules, spell::Speller, tokenizer::Tokenizer};
use std::{fs::File, io::BufReader, path::Path};

/// The spell checker for the filters which use one, with the lists next to the rules binary as `nlprule-server`
/// (`<lang>_spelling.txt`, `_prohibit.txt`, `_ignore.txt`, `_freq.txt`, `_multitoken.txt`) if they exist.
fn speller(rules: &str, lang: &str) -> Speller {
    let path = |name: &str| Path::new(rules).with_file_name(format!("{}_{}.txt", lang, name));
    let open = |name: &str| File::open(path(name)).ok().map(BufReader::new);
    let mut speller = Speller::new();
    if let Some(r) = open("spelling") {
        speller = speller.with_accepted(r).expect("can read the accepted words");
    }
    if let Some(r) = open("prohibit") {
        speller = speller.with_prohibited(r).expect("can read the prohibited words");
    }
    if let Some(r) = open("ignore") {
        speller = speller.with_ignored(r).expect("can read the ignored words");
    }
    if let Some(r) = open("multitoken") {
        speller = speller.with_multitoken(r).expect("can read the multitoken list");
    }
    if path("freq").exists() {
        let freq = nlprule::complete::Frequencies::from_path(path("freq")).expect("can read the frequencies");
        speller = speller.with_frequencies(std::sync::Arc::new(freq));
    }
    speller
}

fn main() {
    env_logger::init();
    let matches = Command::new("test")
        .about("Runs the examples of the grammar rules as tests.")
        .arg(
            Arg::new("tokenizer")
                .long("tokenizer")
                .short('t')
                .takes_value(true)
                .required(true),
        )
        .arg(
            Arg::new("rules")
                .long("rules")
                .short('r')
                .takes_value(true)
                .required(true),
        )
        .arg(
            Arg::new("ids")
                .long("ids")
                .short('i')
                .takes_value(true)
                .multiple_occurrences(true)
                .help("Only test these rule ids (full ids, e.g. GRAMMAR/WAS_BEEN/1)."),
        )
        .get_matches();
    let ids: Vec<String> = matches
        .values_of("ids")
        .map(|v| v.map(str::to_string).collect())
        .unwrap_or_default();

    let tokenizer = Tokenizer::new(matches.value_of("tokenizer").unwrap()).unwrap();
    // the language from the name of the rules binary (`es_rules.bin`)
    let rules_path = matches.value_of("rules").unwrap();
    let lang = Path::new(rules_path)
        .file_name()
        .and_then(|x| x.to_str())
        .and_then(|x| x.split('_').next())
        .unwrap_or_default();
    let speller = speller(rules_path, lang);
    let rules_container = Rules::new(matches.value_of("rules").unwrap()).unwrap();
    let rules = rules_container.rules();

    println!("Runnable rules: {}", rules.len());

    let mut passes = 0;
    for rule in rules {
        if ids.is_empty() || ids.contains(&rule.id().to_string()) {
            passes += rule.test_with(&tokenizer, &speller) as usize;
        }
    }

    println!("Rules passing tests: {}", passes);
    if passes == rules.len() {
        std::process::exit(0);
    } else {
        std::process::exit(1);
    }
}
