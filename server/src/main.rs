//! HTTP server exposing nlprule as
//! - `/v2/check`: a subset of the LanguageTool HTTP API, so LanguageTool clients (e.g. flycheck-languagetool,
//!   langtool.el) can use nlprule by changing only the server URL;
//! - `/complete`: grammar-aware word completion;
//! - `/synonyms`: synonyms of a word in its sentence, inflected like it.

mod check;
mod dictionary;

use clap::{Arg, Command};
use dictionary::DictionaryFiles;
use log::{error, info};
use nlprule::{
    complete::{Completer, CompletionOptions, Frequencies},
    native::NativeRules,
    spell::{PersonalDictionary, Speller},
    thesaurus::Thesaurus,
    types::Token,
    Rules, Tokenizer,
};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    fs::File,
    io::BufReader,
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};
use tiny_http::{Header, Method, Request, Response, Server};

/// The loaded resources, shared by all worker threads.
pub struct State {
    pub tokenizer: Tokenizer,
    pub rules: Rules,
    /// Rules implemented in Rust (only for Spanish).
    pub native: Option<NativeRules>,
    pub frequencies: Option<Arc<Frequencies>>,
    /// The user's words for the spell checker (`--dictionary`).
    pub dictionary: Option<DictionaryFiles>,
    /// For `/synonyms` (`--thesaurus`, or `<lang>_thesaurus.txt` next to the rules binary).
    pub thesaurus: Option<Thesaurus>,
    pub language: String,
}

/// The native rules for the language, with the simple replacements from `replace` if given, otherwise
/// from `<lang>_replace.txt` next to the rules binary if it exists.
fn load_native(
    language: &str,
    rules_path: &str,
    replace: Option<&str>,
    frequencies: Option<Arc<Frequencies>>,
    personal: Option<PersonalDictionary>,
) -> Option<NativeRules> {
    if language != "es" {
        return None;
    }

    let default_path = Path::new(rules_path).with_file_name(format!("{}_replace.txt", language));
    let path = match replace {
        Some(path) => Some(Path::new(path).to_path_buf()),
        None if default_path.exists() => Some(default_path),
        None => None,
    };

    let mut native = NativeRules::spanish();
    if let Some(path) = path {
        let file = File::open(&path)
            .unwrap_or_else(|e| panic!("can open replacements {}: {}", path.display(), e));
        native = native
            .with_replacements(BufReader::new(file))
            .unwrap_or_else(|e| panic!("can read replacements {}: {}", path.display(), e));
        info!(
            "{} simple replacements from {}",
            native.n_replacements(),
            path.display()
        );
    }

    // spelling: the tagger dictionary plus LanguageTool's word lists next to the rules binary, if they exist
    let mut speller = Speller::new();
    for (kind, name) in [
        ("accepted", "spelling"),
        ("prohibited", "prohibit"),
        ("ignored", "ignore"),
        ("multitoken", "multitoken"),
    ] {
        let path = Path::new(rules_path).with_file_name(format!("{}_{}.txt", language, name));
        if let Ok(file) = File::open(&path) {
            let reader = BufReader::new(file);
            speller = match kind {
                "accepted" => speller.with_accepted(reader),
                "prohibited" => speller.with_prohibited(reader),
                "multitoken" => speller.with_multitoken(reader),
                _ => speller.with_ignored(reader),
            }
            .unwrap_or_else(|e| panic!("can read {}: {}", path.display(), e));
        }
    }
    if let Some(frequencies) = frequencies {
        speller = speller.with_frequencies(frequencies);
    }
    if let Some(personal) = personal {
        speller = speller.with_personal(personal);
    }

    Some(native.with_speller(speller))
}

type Params = HashMap<String, String>;

struct HttpError(u16, String);

fn bad_request(message: impl Into<String>) -> HttpError {
    HttpError(400, message.into())
}

/// Collects the query string and (for POST) form-encoded body parameters.
fn read_params(request: &mut Request) -> Result<Params, HttpError> {
    let mut params = Params::new();

    if let Some((_, query)) = request.url().split_once('?') {
        params.extend(form_urlencoded::parse(query.as_bytes()).into_owned());
    }

    if *request.method() == Method::Post {
        let mut body = String::new();
        request
            .as_reader()
            .read_to_string(&mut body)
            .map_err(|e| bad_request(format!("cannot read body: {}", e)))?;

        let is_json = request.headers().iter().any(|h| {
            h.field.equiv("Content-Type") && h.value.as_str().starts_with("application/json")
        });

        if is_json {
            let value: Value = serde_json::from_str(&body)
                .map_err(|e| bad_request(format!("invalid JSON body: {}", e)))?;
            if let Value::Object(map) = value {
                for (key, value) in map {
                    let value = match value {
                        Value::String(s) => s,
                        other => other.to_string(),
                    };
                    params.insert(key, value);
                }
            }
        } else {
            params.extend(form_urlencoded::parse(body.as_bytes()).into_owned());
        }
    }

    Ok(params)
}

fn flag(params: &Params, name: &str, default: bool) -> Result<bool, HttpError> {
    match params.get(name).map(String::as_str) {
        None => Ok(default),
        Some("true") | Some("1") | Some("yes") => Ok(true),
        Some("false") | Some("0") | Some("no") => Ok(false),
        Some(other) => Err(bad_request(format!(
            "invalid value for {}: {}",
            name, other
        ))),
    }
}

fn complete(state: &State, params: &Params) -> Result<Value, HttpError> {
    let text = params
        .get("text")
        .ok_or_else(|| bad_request("missing parameter: text"))?;

    // optional cursor position (in characters); the text after it is ignored
    let text: String = match params.get("cursor") {
        Some(cursor) => {
            let cursor: usize = cursor
                .parse()
                .map_err(|_| bad_request("cursor must be a number"))?;
            text.chars().take(cursor).collect()
        }
        None => text.clone(),
    };

    let mut options = CompletionOptions::default();
    if let Some(limit) = params.get("limit") {
        options.limit = limit
            .parse()
            .map_err(|_| bad_request("limit must be a number"))?;
    }
    options.tag_filter = params.get("tag").filter(|t| !t.is_empty()).cloned();
    options.use_context = flag(params, "context", true)?;
    options.validate = flag(params, "validate", false)?;

    let mut completer = Completer::new(&state.tokenizer).with_rules(&state.rules);
    if let Some(freq) = &state.frequencies {
        completer = completer.with_frequencies(freq.as_ref());
    }

    serde_json::to_value(completer.complete(&text, &options))
        .map_err(|e| HttpError(500, e.to_string()))
}

/// The synonyms of the word at `offset` (in characters; also right after the word) of `text`.
fn synonyms(state: &State, params: &Params) -> Result<Value, HttpError> {
    let thesaurus = state.thesaurus.as_ref().ok_or_else(|| {
        HttpError(
            503,
            "no thesaurus loaded (--thesaurus, or <lang>_thesaurus.txt next to the rules binary)"
                .into(),
        )
    })?;
    let text = params
        .get("text")
        .ok_or_else(|| bad_request("missing parameter: text"))?;
    let offset: usize = match params.get("offset") {
        Some(offset) => offset
            .parse()
            .map_err(|_| bad_request("offset must be a number"))?,
        None => 0,
    };

    let is_word = |token: &Token| {
        token
            .word()
            .text()
            .as_str()
            .chars()
            .any(char::is_alphanumeric)
    };
    for sentence in state.tokenizer.pipe(text) {
        let tokens = sentence.tokens();
        let index = tokens
            .iter()
            .position(|t| is_word(t) && t.span().char().contains(&offset))
            .or_else(|| {
                tokens
                    .iter()
                    .position(|t| is_word(t) && t.span().char().end == offset)
            });
        if let Some(index) = index {
            let token = &tokens[index];
            let span = token.span().char();
            return Ok(json!({
                "word": token.word().text().as_str(),
                "start": span.start,
                "end": span.end,
                "readings": thesaurus.lookup(&sentence, index),
            }));
        }
    }
    Err(bad_request(format!("no word at offset {}", offset)))
}

fn route(state: &State, request: &mut Request) -> Result<Value, HttpError> {
    let path = request.url().split('?').next().unwrap_or("").to_string();

    match (request.method().clone(), path.as_str()) {
        (Method::Get, "/health") => Ok(json!({ "status": "ok" })),
        (Method::Get, "/v2/languages") => Ok(json!([{
            "name": check::language_name(&state.language),
            "code": state.language,
            "longCode": state.language,
        }])),
        (Method::Get, "/rules") => {
            // rule ids as LanguageTool names them (the group of `CATEGORY/GROUP/index`)
            let mut ids: Vec<String> = state
                .rules
                .rules()
                .iter()
                .map(|rule| {
                    let full = rule.id().to_string();
                    full.split('/').nth(1).unwrap_or(&full).to_string()
                })
                .collect();
            if let Some(native) = &state.native {
                ids.extend(native.rule_ids().into_iter().map(str::to_string));
            }
            ids.sort();
            ids.dedup();
            Ok(json!({ "count": ids.len(), "rules": ids }))
        }
        (Method::Get, "/v2/check") | (Method::Post, "/v2/check") => {
            let params = read_params(request)?;
            if let Some(dictionary) = &state.dictionary {
                dictionary.refresh();
            }
            check::check(state, &params).map_err(bad_request)
        }
        (Method::Get, "/v2/words") => {
            // as LanguageTool lists the user's words (without accounts: the words of --dictionary)
            let words = match &state.dictionary {
                Some(dictionary) => {
                    dictionary.refresh();
                    dictionary.dictionary.words()
                }
                None => Vec::new(),
            };
            Ok(json!({ "words": words }))
        }
        (Method::Get, "/complete") | (Method::Post, "/complete") => {
            let params = read_params(request)?;
            complete(state, &params)
        }
        (Method::Get, "/synonyms") | (Method::Post, "/synonyms") => {
            let params = read_params(request)?;
            synonyms(state, &params)
        }
        (_, "/health")
        | (_, "/rules")
        | (_, "/v2/languages")
        | (_, "/v2/check")
        | (_, "/v2/words")
        | (_, "/complete")
        | (_, "/synonyms") => Err(HttpError(405, "method not allowed".into())),
        _ => Err(HttpError(404, format!("not found: {}", path))),
    }
}

fn handle(state: &State, mut request: Request) {
    let start = Instant::now();
    let (status, body) = match route(state, &mut request) {
        Ok(value) => (200, value),
        Err(HttpError(status, message)) => (status, json!({ "error": message })),
    };

    info!(
        "{} {} -> {} in {:.2?}",
        request.method(),
        request.url().split('?').next().unwrap_or(""),
        status,
        start.elapsed()
    );

    let response = Response::from_string(body.to_string())
        .with_status_code(status)
        .with_header(
            Header::from_bytes(
                &b"Content-Type"[..],
                &b"application/json; charset=utf-8"[..],
            )
            .expect("valid header"),
        )
        .with_header(
            Header::from_bytes(&b"Access-Control-Allow-Origin"[..], &b"*"[..])
                .expect("valid header"),
        );

    if let Err(e) = request.respond(response) {
        error!("failed to respond: {}", e);
    }
}

/// Returns the memory freed after loading (temporary buffers of the deserialization and of the
/// synthesis index, ~20-30 MB) to the OS. glibc keeps freed memory of its arenas otherwise, so it would stay in the RSS.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn release_free_memory() {
    extern "C" {
        fn malloc_trim(pad: usize) -> i32;
    }
    // SAFETY: malloc_trim only releases free memory and has no preconditions.
    unsafe {
        malloc_trim(0);
    }
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
fn release_free_memory() {}

fn main() {
    env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or("nlprule_server=info"),
    )
    .init();

    let matches = Command::new("nlprule-server")
        .about("LanguageTool-compatible checking and grammar-aware completion over HTTP.")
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
            Arg::new("freq")
                .long("freq")
                .short('f')
                .takes_value(true)
                .help(
                    "Word frequency list for ranking completions: one `word count` pair per line.",
                ),
        )
        .arg(
            Arg::new("language")
                .long("language")
                .takes_value(true)
                .default_value("es")
                .help("Language code of the binaries."),
        )
        .arg(
            Arg::new("dictionary")
                .long("dictionary")
                .short('d')
                .takes_value(true)
                .multiple_occurrences(true)
                .help(
                    "Personal dictionary: words the spell checker accepts, one per line (aspell .pws files \
                     work). Read again when it changes; it may not exist yet. Can be repeated.",
                ),
        )
        .arg(
            Arg::new("thesaurus")
                .long("thesaurus")
                .takes_value(true)
                .multiple_occurrences(true)
                .help(
                    "Thesaurus for /synonyms in the MyThes format of LibreOffice (th_*_v2.dat). Can be \
                     repeated, the entries are joined. Default: <lang>_thesaurus.txt next to the rules \
                     binary, if it exists.",
                ),
        )
        .arg(Arg::new("replace").long("replace").takes_value(true).help(
            "Simple replacements for the native rules (LanguageTool replace.txt). \
                     Default: <lang>_replace.txt next to the rules binary, if it exists.",
        ))
        .arg(
            Arg::new("host")
                .long("host")
                .takes_value(true)
                .default_value("127.0.0.1"),
        )
        .arg(
            Arg::new("port")
                .long("port")
                .short('p')
                .takes_value(true)
                .default_value("8011"),
        )
        .arg(
            Arg::new("threads")
                .long("threads")
                .takes_value(true)
                .default_value("4"),
        )
        .get_matches();

    let value = |name: &str| matches.value_of(name).expect("has default or is required");
    let threads: usize = value("threads")
        .parse()
        .expect("--threads must be a number");

    let start = Instant::now();
    // completion ranks by frequency only with --freq: the frequencies of the dictionary are per form, so e.g.
    // "Yo pue" would rank "pueblo" (a frequent noun, and a rare form of "poblar") above "puedo". Spelling
    // suggestions use --freq or <lang>_freq.txt next to the rules binary.
    let load_freq =
        |path: &Path| Arc::new(Frequencies::from_path(path).expect("can load frequencies"));
    let frequencies = matches
        .value_of("freq")
        .map(|path| load_freq(Path::new(path)));
    let default_freq =
        Path::new(value("rules")).with_file_name(format!("{}_freq.txt", value("language")));
    let spelling_frequencies = match &frequencies {
        Some(frequencies) => Some(Arc::clone(frequencies)),
        None if default_freq.exists() => Some(load_freq(&default_freq)),
        None => None,
    };

    let dictionary = matches
        .values_of("dictionary")
        .map(|paths| DictionaryFiles::new(paths.map(PathBuf::from).collect()));
    if dictionary.is_some() && value("language") != "es" {
        log::warn!("--dictionary is only used by the spell checker, which exists only for Spanish");
    }

    let tokenizer = Tokenizer::new(value("tokenizer")).expect("can load tokenizer");
    let rules = Rules::new(value("rules")).expect("can load rules");
    let native = load_native(
        value("language"),
        value("rules"),
        matches.value_of("replace"),
        spelling_frequencies,
        dictionary.as_ref().map(|files| files.dictionary.clone()),
    );
    // the index of the forms of each lemma, for the rules which synthesize forms ("Habían" -> "Había")
    tokenizer.tagger().prepare_synthesis();

    let default_thesaurus =
        Path::new(value("rules")).with_file_name(format!("{}_thesaurus.txt", value("language")));
    let thesaurus_paths: Vec<PathBuf> = match matches.values_of("thesaurus") {
        Some(paths) => paths.map(PathBuf::from).collect(),
        None if default_thesaurus.exists() => vec![default_thesaurus],
        None => Vec::new(),
    };
    // after the rest: freeing its file buffer raises glibc's dynamic mmap threshold, so the large
    // temporary buffers of loading the tokenizer would go to the heap and fragment it (a few MB more RSS)
    let thesaurus = (!thesaurus_paths.is_empty()).then(|| {
        let files = thesaurus_paths.iter().map(|path| {
            File::open(path)
                .unwrap_or_else(|e| panic!("can open thesaurus {}: {}", path.display(), e))
        });
        let thesaurus = Thesaurus::from_readers(files).expect("can read thesaurus");
        let paths: Vec<_> = thesaurus_paths
            .iter()
            .map(|p| p.display().to_string())
            .collect();
        info!(
            "{} entries in the thesaurus from {}",
            thesaurus.len(),
            paths.join(", ")
        );
        thesaurus
    });

    let state = Arc::new(State {
        tokenizer,
        rules,
        native,
        frequencies,
        dictionary,
        thesaurus,
        language: value("language").to_string(),
    });
    release_free_memory();
    info!("loaded in {:.2?}", start.elapsed());

    let address = format!("{}:{}", value("host"), value("port"));
    let server = Arc::new(Server::http(&address).expect("can bind address"));
    info!("listening on http://{}", address);

    let workers: Vec<_> = (0..threads.max(1))
        .map(|_| {
            let server = Arc::clone(&server);
            let state = Arc::clone(&state);
            std::thread::spawn(move || {
                for request in server.incoming_requests() {
                    handle(&state, request);
                }
            })
        })
        .collect();

    for worker in workers {
        worker.join().ok();
    }
}
