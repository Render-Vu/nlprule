//! The personal dictionary of the spell checker: word lists on disk (e.g. the aspell personal dictionary of the
//! editor), reloaded when they change.

use log::{info, warn};
use nlprule::spell::{read_words, PersonalDictionary};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{self, BufReader},
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
    time::SystemTime,
};

/// The modification time and size of a file, `None` if it does not exist.
type Stamp = Option<(SystemTime, u64)>;

fn stamp(path: &Path) -> Stamp {
    let metadata = fs::metadata(path).ok()?;
    Some((metadata.modified().ok()?, metadata.len()))
}

pub struct DictionaryFiles {
    pub dictionary: PersonalDictionary,
    paths: Vec<PathBuf>,
    /// The stamps of the files when they were read; empty before the first read.
    stamps: Mutex<Vec<Stamp>>,
}

impl DictionaryFiles {
    /// Reads the files; missing files are read when they appear.
    pub fn new(paths: Vec<PathBuf>) -> Self {
        let files = DictionaryFiles {
            dictionary: PersonalDictionary::new(),
            paths,
            stamps: Mutex::new(Vec::new()),
        };
        files.refresh();
        files
    }

    /// Reads the words again if a file changed since the last read (one `stat` per file). If a file cannot be
    /// read, the words stay as they were and the next call tries again.
    pub fn refresh(&self) {
        let mut stamps = self.stamps.lock().unwrap_or_else(PoisonError::into_inner);
        let current: Vec<Stamp> = self.paths.iter().map(|path| stamp(path)).collect();
        if current == *stamps {
            return;
        }

        let mut words = HashSet::new();
        for path in &self.paths {
            let read = File::open(path).and_then(|file| read_words(BufReader::new(file)));
            match read {
                Ok(read) => words.extend(read),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    info!(
                        "personal dictionary {} does not exist (yet)",
                        path.display()
                    )
                }
                Err(e) => {
                    warn!("cannot read personal dictionary {}: {}", path.display(), e);
                    return;
                }
            }
        }
        self.dictionary.set_words(words);
        *stamps = current;
        info!("{} words in the personal dictionary", self.dictionary.len());
    }
}
