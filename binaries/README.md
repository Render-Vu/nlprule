The nlprule binaries (`*.bin`) are derived from LanguageTool and licensed under the LGPLv2.1 license. nlprule statically and dynamically links to these binaries. Under LGPLv2.1 §6(a) this does not have any implications on the license of nlprule itself.

The upstream binaries (LanguageTool v5.2) are distributed via Github Releases. As required by LGPLv2.1 a copy of the license is available here: [LICENSE](LICENSE).

## Spanish binaries of this fork (`es/`)

`es/es_tokenizer.bin.gz` and `es/es_rules.bin.gz` are compiled from LanguageTool 6.8
(`grammar.xml` + `style.xml`, `disambiguation.xml`, the `spanish-pos-dict` 2.5 dictionary) with the
build tooling of this fork. `scripts/download_es.sh` installs them into `storage/`. To rebuild them
from the LanguageTool Docker image (`erikvl87/languagetool`, which also provides Java):

```bash
# LanguageTool 6.8 out of the container, a venv for the build script, java from the image;
# absolute paths, since data/ is mounted at the same path inside the container
D=$PWD/data
mkdir -p $D/bin && docker cp languagetool:/LanguageTool $D/LanguageTool-6.8
python3 -m venv $D/venv && $D/venv/bin/pip install lxml wordfreq chardet
cat > $D/bin/java <<SH
#!/bin/sh
exec docker run --rm -u "\$(id -u):\$(id -g)" -v "$D:$D" --entrypoint java erikvl87/languagetool "\$@"
SH
chmod +x $D/bin/java
unzip -q $D/LanguageTool-6.8/libs/spanish-pos-dict.jar -d $D/posdict
(cd build && PATH=$D/bin:$PATH ../data/venv/bin/python make_build_dir.py \
    --lt_dir=$D/LanguageTool-6.8 --lang_code=es \
    --tag_dict_path=$D/posdict/org/languagetool/resource/es/es-ES.dict \
    --tag_info_path=$D/posdict/org/languagetool/resource/es/es-ES.info --out_dir=$D/es)
cargo build --release -p nlprule --features "bin compile" --bins
RUST_LOG=warn ./target/release/compile --build-dir data/es \
    --tokenizer-out storage/es_tokenizer.bin --rules-out storage/es_rules.bin
./target/release/test_disambiguation -t storage/es_tokenizer.bin
./target/release/test -t storage/es_tokenizer.bin -r storage/es_rules.bin
```

With a standalone LanguageTool (and Java) instead, pass its directory as `--lt_dir`. The first
compilation takes about 15 minutes, almost all of it building `data/es/regex_cache.bin`; later ones
take about a minute. Results: 706 disambiguation rules (all pass their examples), 1609 grammar rules
(1592 pass all their examples, with the speller lists next to the rules binary). The rules file keeps the filters of the rules (`<filter>`) in a
section after the rules, and the tables they share (`confusion_pairs.txt` of LanguageTool, copied to the
build directory by `make_build_dir.py`) in another one after it, and the `suppress_misspelled` suggestions in a
third one; older code ignores them. sha256 of the
uncompressed files:

```
172280aaf00ffb3e9f610a84d97fb7e2890ab38096c2e89f0003e3b8290c36a4  es_tokenizer.bin
f85c01b04eb90eebd7c098890299f1277ccb715da12373502fa376bbb0764a3d  es_rules.bin
```

`es/es_replace.txt` is LanguageTool's list of simple replacements for Spanish
(`org/languagetool/rules/es/replace.txt`, LanguageTool 6.8, LGPLv2.1), used by the
`ES_SIMPLE_REPLACE_SIMPLE` rule of `nlprule::native`. `nlprule-server` loads it from
`storage/es_replace.txt` (next to the rules binary) or from `--replace`.

`es/es_spelling.txt`, `es/es_prohibit.txt` and `es/es_ignore.txt` are the word lists of LanguageTool's
Spanish speller (`org/languagetool/resource/es/hunspell/`, LanguageTool 6.8, LGPLv2.1), used by
`nlprule::spell`. `es/es_freq.txt.gz` has the frequency classes of the forms of the `spanish-pos-dict` 2.5
dictionary (LGPLv2.1, as the binaries), as `form 2^class` lines (lowercase) for the forms above the lowest class,
and `=Form 2^class` lines for the 1681 forms whose class as written is another (`=Das 1`, for the similar words of
`FindSuggestionsFilter`), made with `build/dict_frequencies.py` (see its docstring). `es/es_multitoken.txt.gz` is the list
of LanguageTool's multitoken speller (`es/multiwords.txt`, `spelling_global.txt` of `languagetool-core.jar` and
`es/hyphenated_words.txt`, LanguageTool 6.8, LGPLv2.1) for `MultitokenSpellerFilter`, made with
`build/multitoken_list.py`. `scripts/download_es.sh` installs all of them.

`es/es_thesaurus.txt.gz` is the Spanish thesaurus of LibreOffice, OpenThesaurus-es by Marcelo Garrone
(snapshot of 2012-01-11, LGPLv2.1), used by `nlprule::thesaurus` for the `/synonyms` endpoint of
`nlprule-server`. It is `es/th_es_v2.dat` of the [LibreOffice dictionaries](https://github.com/LibreOffice/dictionaries)
(the same file as `th_es_ES_v2.dat` in Debian's `mythes-es`, sha256
`ee0b7ad7dfede636aa5d5509cbbcbab59bef4cb8cbdff01f9528b15bd139b889`) converted to UTF-8, with the
antonym mark fixed (the original has a replacement character in `Ant?nimo`):

```bash
iconv -f latin1 -t utf-8 th_es_v2.dat \
  | sed -e '1s/^ISO8859-1$/UTF-8/' -e 's/Antï¿½nimo/Antónimo/g' | gzip -9n > es/es_thesaurus.txt.gz
```
