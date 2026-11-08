# Fork de nlprule: corrector y autocompletado en español

Fork de [nlprule](https://github.com/bminixhofer/nlprule) 0.6.4 (Rust) que sirve a la vez de
corrector gramatical (reglas de LanguageTool) y de autocompletado con concordancia en español.
Documento de diseño y bitácora: «Corrector y autocompletado en español: LanguageTool y fork de
nlprule» (Claude Docs, https://claude.ai/artifact/T4K2qF5axjog57GtiANmbe).

Trabajo en la rama `claude/zealous-davinci-5xtggo` (sin PR todavía).

## Puesta en marcha

```bash
scripts/download_es.sh                     # binarios del fork (LanguageTool 6.8) -> storage/
cargo build --release -p nlprule-server
cargo build --release -p nlprule --features bin --bins
./target/release/nlprule-server -t storage/es_tokenizer.bin -r storage/es_rules.bin   # :8011
./target/release/complete -t storage/es_tokenizer.bin "Los niños jue"
```

LanguageTool de referencia en :8010 (Docker `erikvl87/languagetool`, o el standalone:
`java -cp languagetool-server.jar org.languagetool.server.HTTPServer --port 8010`).

## Tests y banco de pruebas

```bash
cargo test -p nlprule -p nlprule-server          # necesita storage/es_*.bin y storage/en_*.bin
scripts/download_es.sh --upstream en             # binarios en inglés para tests/tests.rs
python3 bench/es/run.py -v                       # fork :8011 vs LanguageTool :8010 + autocompletado
python3 bench/es/run.py --lt none                # sin LanguageTool (usa la línea base)
emacs -Q --batch -L emacs -l emacs/nlprule-complete-tests.el -f ert-run-tests-batch-and-exit
./target/release/test_disambiguation -t storage/es_tokenizer.bin
./target/release/test -t storage/es_tokenizer.bin -r storage/es_rules.bin
```

`bench/es/run.py` sale con código 1 si el fork empeora frente a `bench/es/baseline.json`.
**Pasa el banco antes y después de tocar reglas, el compilador o el autocompletado.** Tras una
mejora intencionada: `--save bench/es/baseline.json`.

Estado actual (binarios de LanguageTool 6.8, referencia LanguageTool 6.8 en Docker): fork 45/56
errores, LanguageTool 48/56, 0/20 falsos positivos, autocompletado 12/12. Evolución: binarios 5.2, 17/56;
binarios 6.6, 26/56; reglas nativas, 32/56; corrector ortográfico, 38/56; síntesis, 45/56. Faltan
`AGREEMENT_DET_GN` y `CONCORDANCIAS_ATRIBUTO` (filtro Java `AdvancedSynthesizerFilter`) y
`AGREEMENT_POSTPONED_ADJ` (`PostponedAdjectiveConcordanceFilter`). Para clasificar lo que falta en
«XML»/«Java», pasar `--lt-rules data/LanguageTool-6.8/org/languagetool/rules/es`.
Memoria de `nlprule-server`: ~175 MiB (LanguageTool en Docker: ~750 MiB); carga en ~1,7-2 s.

## Mapa del código

| Ruta | Qué es |
|---|---|
| `nlprule/src/tokenizer/tag.rs` | Tagger: `WordStore` (FST palabra -> id del binario + un buffer id -> palabra), `WordTags` (pares lema/etiqueta en un vector plano), `LemmaForms` (formas de cada lema, para `synthesize`), `words_with_prefix`, `is_known_form` |
| `nlprule/src/rule/grammar.rs` | sugerencias de las reglas: `Match` (con `PosReplacer`: síntesis de `postag`/`postag_replace`, como `MatchState` de LanguageTool), `Synthesizer` (una sugerencia por combinación de formas), `Conversion`; tests en `tests/synth_es.rs` |
| `nlprule/src/tokenizer/sentencizer.rs` | segmentación en frases con las reglas SRX del binario (sustituye a `srx::Rules`, que cortaba mal) |
| `nlprule/src/native.rs` | reglas en Rust de las que LanguageTool tiene en Java (¿¡, mayúscula inicial, repetición, espacios, `replace.txt`); tests en `tests/native_es.rs` con lo que da LanguageTool |
| `nlprule/src/spell.rs` | corrector ortográfico sobre el FST del tagger (el mismo diccionario que usa LanguageTool), con los ajustes de `es-ES.info`; tests en `tests/spell_es.rs` con las sugerencias de LanguageTool |
| `build/dict_frequencies.py` | frecuencias de las formas a partir del diccionario de morfologik (`binaries/es/es_freq.txt.gz`) |
| `nlprule/src/complete/` | Autocompletado: `mod.rs` (Completer, ranking), `context.rs` (reglas EAGLES de concordancia), `freq.rs` (frecuencias en FST) |
| `nlprule/src/bin/complete.rs` | CLI de autocompletado |
| `server/` | `nlprule-server`: `/v2/check` compatible con LanguageTool, `/complete`, `/rules`, `/health` |
| `emacs/nlprule-complete.el` | capf para corfu; tests ERT en `emacs/nlprule-complete-tests.el` |
| `bench/es/` | corpus (`check.jsonl`, `complete.jsonl`), `run.py`, líneas base |
| `build/make_build_dir.py` | extrae de LanguageTool el directorio de compilación (`data/es`, fuera de git) |
| `nlprule/src/compile/` | compilador XML -> binarios (`structure.rs`, `parse_structure.rs`, `impls.rs`) |
| `nlprule/configs/es/` | opciones por idioma: `tagger.json` (extra_tags), `tokenizer.json` (`skip_unsupported`, ignore_ids), `rules.json` (ignore_ids) |
| `binaries/es/` | binarios del fork comprimidos (LGPL), con instrucciones para regenerarlos en `binaries/README.md`; `es_replace.txt`, `es_spelling.txt`, `es_prohibit.txt`, `es_ignore.txt` (de LanguageTool 6.8) y `es_freq.txt.gz` para las reglas nativas |

## Recompilar el español desde LanguageTool

Instrucciones completas en `binaries/README.md`. Todo vive en `data/` (fuera de git, sobrevive a los
reinicios): `data/LanguageTool-6.8` (copiado del contenedor), `data/venv` (lxml, wordfreq, chardet sin
versión fija), `data/bin/java` (Java del contenedor), `data/es` (directorio de compilación, con
`regex_cache.bin`). Ya está preparado: basta `compile`, luego `test_disambiguation`, `test` y el banco.
**La primera compilación tarda ~15 min** (construye `regex_cache.bin`); con la caché, ~1 min. Para
probar sin tocar `storage/`, compilar a otra carpeta de `data/` y arrancar el servidor en otro puerto
(copiando al lado los `es_*.txt` de `storage/`).

Para decidir qué reglas desactivar: clasificar los fallos de `test` (RUST_LOG=warn) en «no detecta»
(inofensivo, se mantiene), «falso positivo» y «otra sugerencia» (a menudo solo el span). Van a
`configs/es/rules.json` las reglas con falsos positivos en más del 10 % de sus ejemplos correctos; las
demás se quedan si en texto real coinciden con LanguageTool (comparar los avisos nuevos de cada regla con
los de LanguageTool sobre un corpus). Quedan con algún falso positivo `AGREEMENT_ADJ_NOUN/4`,
`SUBJUNTIVO_FUTURO/2` y `SUBJUNTIVO_PASADO/1` (≤4 %). Los `ignore_ids` van por índice: al cambiar de
versión de LanguageTool, comparar las subreglas de la lista con las de la versión anterior.

## Trampas encontradas (no repetir)

- **No añadir campos a structs serializados** (`TokenizerLangOptions`, `TaggerFields`, etc.):
  bincode es posicional y rompe la carga de todos los `.bin` existentes. Las opciones solo de
  compilación se leen del JSON crudo (`compile/utils.rs::tokenizer_skip_unsupported`).
- Desambiguación: sin `skip_unsupported`, la primera regla no soportada descarta todas las
  siguientes (con LanguageTool 6.6 quedaba 1 de ~800 y el fork caía a 8/56).
- `clap_derive` no compila: `python/Cargo.toml` fija `syn = "=1.0.57"`. Todos los bins usan la API
  builder de clap 3.
- Emacs: `url-retrieve-synchronously` sondea cada 50 ms y keep-alive con tiny_http añade ~40 ms
  (ACK retardado); el paquete usa `url-retrieve` + espera de 5 ms y keep-alive desactivado (~10 ms).
- Emacs en batch sin `LANG=C.UTF-8` decodifica mal los `--eval` con tildes.
- Los offsets de `/v2/check` son UTF-16 (como LanguageTool); `/complete` devuelve caracteres.
- `pkill -f <patrón>` dentro de un `bash -c` se mata a sí mismo; usar `pgrep` + `kill`.
- La serialización no es determinista (`BiMap` con hash aleatorio en `tag_store`): dos escrituras del
  mismo tokenizer difieren en bytes. Comparar binarios por comportamiento, no con `cmp`.
- glibc retiene la memoria temporal de la carga (~20-30 MB); el servidor llama a `malloc_trim`
  después de cargar. Para medir memoria, mirar el RSS tras cargar, no el pico.
- srx 0.1.4 corta en el primer grupo de captura de `before_break(after_break)`: con grupos en
  `before_break` (abreviaturas, «...») las reglas caen en otra posición. `Sentencizer` corta en el grupo
  de `after_break`. Las pruebas de las reglas tratan cada ejemplo como una frase y no lo detectan:
  para la segmentación, comparar con el campo `sentence` de los avisos de LanguageTool.
- LanguageTool descarta los avisos que se solapan con otro de más prioridad (p. ej. `ES_QUESTION_MARK`
  bajo `INCORRECT_SPACES`, `UPPERCASE_SENTENCE_START` bajo `MORFOLOGIK_RULE_ES`); el servidor no. Al
  comparar una regla con LanguageTool, mirar si el aviso que falta está tapado por otro.
- `DictDecompile` de morfologik da `lema_forma_ETIQUETA` + un carácter de frecuencia (A rara ... W «de»),
  con el lema primero. Las frecuencias son por forma, no por lectura: «pueblo» (sustantivo frecuente,
  forma rara de «poblar») ganaría a «puedo» tras «Yo». Por eso el autocompletado solo las usa con `--freq`.
- El equipo puede reiniciarse: Docker no arranca solo (`sudo systemctl start docker`) y `/tmp` (el
  scratchpad) se vacía. Lo que haga falta conservar, en el repositorio o en `storage/`.
- Para cambios que no deben alterar resultados (optimizaciones): volcar tokens, lemas, etiquetas,
  sugerencias y autocompletado de un corpus antes y después y comparar byte a byte; el banco solo
  mide calidad sobre 75 frases.
- Cada token lleva lecturas especiales (etiqueta `""`, `UNKNOWN`, `SENT_END`) con la propia forma como
  lema. La síntesis y la unificación las ignoran; una excepción negada sobre el lema (`<exception
  inflected="yes" negate="yes">`) sí las ve y anula el token (por eso `ERAR/4` no detecta).
- Unificación como LanguageTool: solo cuentan las lecturas que encajan con el token del patrón (en
  `<and>`, con el primero). El compilador envuelve cada token de un `<and>` en su propio `AndAtom`
  (`AndAtom::group`) para que `Atom::reading_matcher` lo reconozca.
- LanguageTool desactiva en su nivel por defecto las reglas `picky` y no avisa de las de
  `min_prev_matches` hasta la n-ésima vez; el compilador las deja desactivadas (`enabled = false`).
- `postag_replace` implica `postag_regexp` aunque no lo ponga (`DESTORNILLAR_RISA`, comprobado contra
  LanguageTool).
- Variantes nuevas en enums serializados (p. ej. `Conversion::Preserve`) al final: el código nuevo lee los
  binarios viejos, pero un binario viejo de `nlprule-server` no lee las reglas nuevas («invalid value:
  integer `5`»). Recompilar el servidor además de los bins de `nlprule`.
- `cargo build -p nlprule` también compila los bins: tras un `git stash` + build, `target/release/compile`
  es el de HEAD.
- `make_build_dir.py` con la cuña de Java en Docker: rutas absolutas y sin `..` (`build/../data` no existe
  dentro del contenedor). Las versiones fijadas en `build/requirements.txt` no compilan con Python 3.12.

## Roadmap

Hecho: autocompletado (prefijo + concordancia + frecuencias opcionales + validación), servidor,
integración con corfu, banco de pruebas, reglas de LanguageTool 6.6, tagger compacto sobre el FST
(~730 -> ~165 MiB, carga 2,7 -> 1,5 s), reglas nativas (signos de apertura, repetición, mayúscula
inicial, espacios con coma/punto/paréntesis, espacios dobles, `ES_SIMPLE_REPLACE`), segmentación
corregida, corrector ortográfico (`MORFOLOGIK_RULE_ES`) con las frecuencias del diccionario, binarios
de LanguageTool 6.8, síntesis de formas (232 reglas más), unificación y reglas `picky` como LanguageTool.

Siguiente, por impacto:

1. **Filtros Java** (`<filter>`, 174 reglas; «rules with filter are not implemented»). Primero
   `AdvancedSynthesizerFilter` (10 reglas, usa `Tagger::synthesize`: `AGREEMENT_DET_GN`,
   `CONCORDANCIAS_ATRIBUTO`, 2 errores del banco), luego `ConfusionCheckFilter` (57),
   `FindSuggestionsFilter` (41) y `PostponedAdjectiveConcordanceFilter` (1 error del banco). Hay que
   guardar el filtro en `Rule`: es un struct serializado, así que cambia el formato del binario de
   reglas (se publica junto con el código) o hay que encajarlo en un campo existente.
2. **Frecuencias por lectura** para el autocompletado: el diccionario da una clase por entrada
   (lema + etiqueta); guardarlas por forma y categoría (p. ej. claves `pueblo/N`, `pueblo/V`) y usar la
   de la lectura que encaja con el contexto. Ya hay frecuencias por forma (`es_freq.txt`, misma licencia
   que los binarios), usadas por el corrector.
3. **Diccionario personal** para el corrector (términos técnicos, nombres propios): en documentos
   técnicos casi todos los avisos que quedan son palabras inglesas, nombres y siglas.
4. Restos del compilador: `<match>` con `postag_replace` dentro de `<token>` (7), `include_skipped` (2),
   excepciones negadas sobre el lema (ver trampas).
5. Autocompletado: más contexto (preposiciones, verbos + infinitivo), predicción sin prefijo.
6. Ampliar el corpus del banco y revisar casos discutibles (p. ej. «Se lo di a el ayer»).

Pendiente de decisión: licencias de distribución (código MIT/Apache, binarios LGPL-2.1, lista de
frecuencias), y si abrir PR de la rama.
