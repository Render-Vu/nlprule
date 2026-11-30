# Fork de nlprule: corrector y autocompletado en español

Fork de [nlprule](https://github.com/bminixhofer/nlprule) 0.6.4 (Rust) que sirve a la vez de
corrector gramatical (reglas de LanguageTool), de autocompletado con concordancia y de diccionario de
sinónimos (ya conjugados) en español.
Documento de diseño y bitácora: «Corrector y autocompletado en español: LanguageTool y fork de
nlprule» (Claude Docs, https://claude.ai/artifact/T4K2qF5axjog57GtiANmbe).

Trabajo en la rama `claude/zealous-davinci-5xtggo` (sin PR todavía).

Solo en local (excluidos en `.git/info/exclude`, sin copia en GitHub): `references/decisiones.md` y
`references/deliberaciones.md` (IDs `D-nn`, `DL-nn`, `P-nn`; añadir una entrada por cada decisión nueva) y la
documentación interna en HTML, `docs/` (`python3 docs/build.py`, `--api` para rustdoc; comprueba los enlaces).

## Puesta en marcha

```bash
scripts/download_es.sh                     # binarios del fork (LanguageTool 6.8) -> storage/
cargo build --release -p nlprule-server
cargo build --release -p nlprule --features bin --bins
./target/release/nlprule-server -t storage/es_tokenizer.bin -r storage/es_rules.bin   # :8011
./target/release/complete -t storage/es_tokenizer.bin "Los niños jue"
./target/release/synonyms -t storage/es_tokenizer.bin anduvieron
```

LanguageTool de referencia en :8010 (Docker `erikvl87/languagetool`, o el standalone:
`java -cp languagetool-server.jar org.languagetool.server.HTTPServer --port 8010`).

## Tests y banco de pruebas

```bash
cargo test -p nlprule -p nlprule-server          # necesita storage/es_*.bin y storage/en_*.bin
scripts/download_es.sh --upstream en             # binarios en inglés para tests/tests.rs
python3 bench/es/run.py -v                       # fork :8011 vs LanguageTool :8010 + autocompletado
python3 bench/es/run.py --lt none                # sin LanguageTool (usa la línea base)
LANG=C.UTF-8 emacs -Q --batch -L emacs -l emacs/nlprule-complete-tests.el -l emacs/nlprule-synonyms-tests.el -f ert-run-tests-batch-and-exit
./target/release/test_disambiguation -t storage/es_tokenizer.bin
./target/release/test -t storage/es_tokenizer.bin -r storage/es_rules.bin
```

`bench/es/run.py` sale con código 1 si el fork empeora frente a `bench/es/baseline.json`.
**Pasa el banco antes y después de tocar reglas, el compilador o el autocompletado.** Tras una
mejora intencionada: `--save bench/es/baseline.json`.

Estado actual (binarios de LanguageTool 6.8, referencia LanguageTool 6.8 en Docker): fork 67/75
errores (63 con la corrección esperada), igual que LanguageTool 67/75 (63), 0/27 falsos positivos,
autocompletado 12/12. Evolución (sobre 56 errores): binarios 5.2, 17; binarios 6.6, 26; reglas nativas, 32; corrector
ortográfico, 38; síntesis, 45; filtros y solapamientos, 47. Con 5 frases de `ConfusionCheckFilter` (61):
47 antes del filtro, 52 después; con `PostponedAdjectiveConcordanceFilter` y 3 frases suyas (64), 56;
con `SpanishSuppressMisspelledSuggestionsFilter` y 2 frases suyas (66), 58 (55 con la corrección, antes 53);
con `FindSuggestionsFilter` y 2 frases suyas (68), 60 (57; antes 59, 56);
con `MultitokenSpellerFilter` y 2 frases suyas (70), 62 (59; antes 62, 57);
con los filtros restantes, `include_skipped` y 4 frases (74), 66 (63; antes 62, 59);
con el tokenizer como LanguageTool (D-38) y 2 frases (75 y 27 correctas), 67 y 0/27 (antes 66 y 1/27). Ya no
hay errores del banco que detecte LanguageTool y el fork no. Para clasificar lo que falta en «XML»/«Java», pasar
`--lt-rules data/LanguageTool-6.8/org/languagetool/rules/es`.
Memoria de `nlprule-server`: ~167-180 MiB (desde D-41) con el tesauro (~5 MiB; el RSS varía ±7 MiB entre arranques: medir
varias veces) (LanguageTool en Docker: ~750 MiB); carga en ~2 s.

## Mapa del código

| Ruta | Qué es |
|---|---|
| `nlprule/src/tokenizer/tag.rs` | Tagger: `WordStore` (FST palabra -> id del binario + un buffer id -> palabra), `WordTags` (pares lema/etiqueta en un vector plano), `LemmaForms` (formas de cada lema, para `synthesize`), `words_with_prefix`, `is_known_form` |
| `nlprule/src/rule/grammar.rs` | sugerencias de las reglas: `Match` (con `PosReplacer`: síntesis de `postag`/`postag_replace`, como `MatchState` de LanguageTool), `Synthesizer` (una sugerencia por combinación de formas), `Conversion`; tests en `tests/synth_es.rs` |
| `nlprule/src/rule/match_filter.rs` | filtros de las reglas (`<filter>`, los `RuleFilter` de LanguageTool): `MatchFilter::AdvancedSynthesizer`, `MatchFilter::ConfusionCheck` (con `ConfusionPairs`, de `confusion_pairs.txt`), `MatchFilter::PostponedAdjectiveConcordance` (`match_filter/postponed.rs`, traducción línea a línea del Java), `MatchFilter::SuppressMisspelledSuggestions`, `MatchFilter::FindSuggestions` (con `Speller::similar_words`), `MatchFilter::MultitokenSpeller` (con `Speller::multitoken_suggestions`), `AdaptSuggestions`, `ApostropheType`, `NumberInWord`, `AddCommas` (`match_filter/commas.rs`), `DateCheck` y `NewYearDate` (`match_filter/dates.rs`, calendario gregoriano propio); reciben `FilterInput` (tokens, grafo, frase y el `Speller` si lo hay: `Rules::apply_all_with`, que usa `NativeRules::apply_with`) y cambian mensaje, inicio o fragmento entero del aviso con `FilterChanges`; se guardan tras las reglas en el binario (`RulesExtra` y, para las tablas compartidas, `RulesTables` en `rules.rs`); tests en `tests/synth_es.rs` |
| `nlprule/src/tokenizer/sentencizer.rs` | segmentación en frases con las reglas SRX del binario (sustituye a `srx::Rules`, que cortaba mal) |
| `nlprule/src/native.rs` | reglas en Rust de las que LanguageTool tiene en Java (¿¡, mayúscula inicial, repetición, espacios, `replace.txt`) y resolución de solapamientos como LanguageTool (`same_rule_group`, `clean_overlapping`, prioridades de `Spanish.java`); tests en `tests/native_es.rs` con lo que da LanguageTool |
| `nlprule/src/spell.rs` | corrector ortográfico sobre el FST del tagger (el mismo diccionario que usa LanguageTool), con los ajustes de `es-ES.info` y el diccionario personal (`PersonalDictionary`); `spell/oflazer.rs`: `findSimilarWords` de morfologik 2.1.9 traducido línea a línea (`Speller::similar_words`, para `FindSuggestionsFilter`; idéntico, orden incluido, en 3632 palabras); `spell/multitoken.rs`: `MultitokenSpeller` de LanguageTool traducido (`Speller::multitoken_suggestions`, con `es_multitoken.txt`; idéntico en 3133 frases, con el orden del `HashMap` de Java); tests en `tests/spell_es.rs` con las sugerencias de LanguageTool |
| `nlprule/src/thesaurus.rs` | sinónimos: `Thesaurus` (formato MyThes de LibreOffice, en vectores planos), `lookup` (lema de cada lectura -> sinónimos sintetizados con su etiqueta, concordancia del contexto con `complete::context`, clíticos de los pronominales, locuciones verbales, mayúsculas); tests en `tests/thesaurus_es.rs` |
| `build/dict_frequencies.py` | frecuencias de las formas a partir del diccionario de morfologik (`binaries/es/es_freq.txt.gz`) |
| `nlprule/src/complete/` | Autocompletado: `mod.rs` (Completer, ranking), `context.rs` (reglas EAGLES de concordancia), `freq.rs` (frecuencias en FST) |
| `nlprule/src/bin/complete.rs` | CLI de autocompletado |
| `nlprule/src/bin/synonyms.rs` | CLI de sinónimos: `synonyms -t storage/es_tokenizer.bin [-w palabra] "frase"` (última palabra por defecto; sin texto, interactivo con `frase \| palabra`; `--json`) |
| `server/` | `nlprule-server`: `/v2/check` compatible con LanguageTool, `/complete`, `/synonyms`, `/rules`, `/v2/words`, `/health`; `dictionary.rs` relee el diccionario personal cuando cambia |
| `emacs/nlprule-complete.el` | capf para corfu; tests ERT en `emacs/nlprule-complete-tests.el` |
| `emacs/nlprule-synonyms.el` | comando `nlprule-synonyms` (sustituye la palabra del cursor; `SPC s T` en la config de Doom), usa el transporte de `nlprule-complete`; tests en `emacs/nlprule-synonyms-tests.el` |
| `bench/es/` | corpus (`check.jsonl`, `complete.jsonl`), `run.py`, líneas base |
| `build/make_build_dir.py` | extrae de LanguageTool el directorio de compilación (`data/es`, fuera de git) |
| `nlprule/src/compile/` | compilador XML -> binarios (`structure.rs`, `parse_structure.rs`, `impls.rs`) |
| `nlprule/configs/es/` | opciones por idioma: `tagger.json` (extra_tags), `tokenizer.json` (`skip_unsupported`, ignore_ids), `rules.json` (ignore_ids) |
| `binaries/es/` | binarios del fork comprimidos (LGPL), con instrucciones para regenerarlos en `binaries/README.md`; `es_replace.txt`, `es_spelling.txt`, `es_prohibit.txt`, `es_ignore.txt` (de LanguageTool 6.8) y `es_freq.txt.gz` para las reglas nativas; `es_thesaurus.txt.gz` (tesauro de LibreOffice, LGPL-2.1, en UTF-8) para `/synonyms` |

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
- Cada token lleva lecturas especiales (etiqueta `""`, `UNKNOWN`, `SENT_END`) con la propia forma como lema, que
  LanguageTool no tiene. La síntesis y la unificación las ignoran, y el lema (`inflected`) solo se compara con ellas
  si el token no tiene otra lectura (`WordDataMatcher`, D-44; antes `ERAR/4` no detectaba). Comparaciones del motor
  como en Java (D-44): un texto vacío (`SENT_START`) se compara con la regex (`[^.,]*` encaja); un `<wd>` sin `pos` o
  sin `lemma` en `remove` vale para cualquiera.
- Traza de la desambiguación: `NLPRULE_TRACE=1` imprime cada cambio (regla, token, lecturas antes y después) en stderr.
  Para comparar con LanguageTool: oráculos `data/oracle/Tags.java` (lecturas), `RawTag.java` (tagger sin
  desambiguación), `Ws.java` (espacio delante), `Toks.java` (tokens).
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
- El bin `compile` necesita `--features "bin compile"`: con solo `bin`, cargo no lo recompila (sin aviso) y
  `target/release/compile` se queda viejo; tampoco se comprueba que compile el código de `src/compile/`.
- Datos nuevos de las reglas que no caben en los structs serializados van en `RulesExtra`, una sección
  tras las reglas (`Rules::to_writer`/`from_reader`): los binarios sin ella (los de upstream, para los tests
  en inglés) cargan igual y el código viejo lee los nuevos. Pero el código viejo no aplica los filtros
  (saldría `{suggestion}` literal): código y binarios se actualizan juntos.
- Ejemplos de LanguageTool: sin `correction` ni `type` son ejemplos correctos aunque lleven `<marker>`;
  `correction=""` (o `type="incorrect"`) es incorrecto sin sugerencia. Los índices de un filtro
  (`lemmaFrom:2`) cuentan tokens de la frase desde el primero del aviso, con el inicio de frase si el
  patrón lo incluye (`CONCORDANCIAS_ATRIBUTO`), no tokens del patrón.
- Tablas que comparten muchos filtros (`confusion_pairs.txt`) van una vez, en `RulesTables`, la sección tras
  `RulesExtra` (no como campo de `RulesExtra`: el código nuevo dejaría de leer los binarios actuales, y sin
  aviso perdería los filtros); el filtro las recibe por `Arc` al cargar. Sin la sección, tabla vacía.
- Plantillas de los filtros: la mayúscula de inicio de frase la pone el `Synthesizer` en la primera letra,
  que en `{suggestion}` es la llave; por eso convierte `{suggestion}` en `{Suggestion}` y el filtro la aplica.
- Los avisos de subreglas con `id` propio dentro de un `rulegroup`: LanguageTool da el id de la subregla
  (`DIACRITICS_02`) y el fork el del grupo (`DIACRITICS_BY_GROUPS`). Al comparar por regla, no es una diferencia.
- Los filtros que miran las lecturas (`PostponedAdjectiveConcordanceFilter`) ven también la lectura de
  etiqueta `""` que el fork añade a cada token y LanguageTool no tiene: ignorarla, y tomar `UNKNOWN` solo si
  el token no tiene otra (en Java, etiqueta `null`). Sus diferencias con LanguageTool vienen de la
  desambiguación: multipalabras («a continuación», «no agresión»), «bajo» + determinante como `SPS00`, `_GV_`.
- Los filtros que usan el corrector lo reciben al aplicar las reglas (`Rules::apply_all_with`), no van en el binario:
  `Rules::apply`/`apply_all` no lo pasan y esos filtros actúan como LanguageTool sin corrector (nada está mal escrito).
  `Rule::test` usa un `Speller::new()` (solo el diccionario del tagger).
- `ignore_spelling` de la desambiguación (74 reglas) marca el token (`Token::ignore_spelling`): el corrector lo salta, y
  `MultitokenSpellerFilter` descarta el aviso si lo están todos. Antes era `Nop`.
- `test` carga las listas del corrector que hay junto al binario de reglas (`es_spelling.txt`, `es_multitoken.txt`, ...),
  como el servidor: sin ellas, las 17 reglas de `MultitokenSpellerFilter` no pasan.
- Oráculos en `data/oracle/` (fuera de git): `Multi.java` (`SpanishMultitokenSpeller.getSuggestions`, con
  `-cp "data/LanguageTool-6.8/languagetool.jar:data/LanguageTool-6.8/libs/*:data/LanguageTool-6.8"`) y `Sim.java`, que llama a `findSimilarWords` con `es-ES.dict`
  (`data/bin/java -cp "data/LanguageTool-6.8/libs/*" data/oracle/Sim.java <dict> <palabras.txt>`; el contenedor
  no recibe stdin, por eso lee un archivo). Para portar código de morfologik, comparar con él palabra a palabra.
- Frecuencias: `es_freq.txt` va en minúsculas (la clase más alta), pero morfologik ordena por la clase de la forma
  como está escrita («Das» A, «das» L). Las 1681 formas en que difieren van como líneas `=Forma n`
  (`Frequencies::get_exact`); las demás consultas no las ven.
- Mayúsculas de las sugerencias como LanguageTool (`Synthesizer::finish`): mayúscula inicial solo si el primer token
  marcado la lleva (no por estar al inicio de frase), todo en mayúsculas si el fragmento lo está, y nada si la primera
  sugerencia empieza por una referencia y alguna `<match>` de la regla convierte (`preserve` también:
  `Synthesizer::preserves_case`). El mensaje no se ajusta. Las correcciones de los ejemplos se comparan tal cual (el
  nlprule original las capitalizaba en la posición 0 y escondía la diferencia).
- `suppress_misspelled="yes"` (en `<message>` o `<suggestion>`) no usa el corrector sino el **tagger**: cada forma de
  un `<match>` de esas sugerencias que el tagger no conoce es un `<mistake/>` (`MatchState`) y su sugerencia se borra; si
  estaba en el mensaje y no queda ninguna, no hay aviso. Va en `Rule::spelling`, en la sección `RulesSpelling` del binario.
- `DateCheckFilter` sin año y `NewYearDateFilter` dependen de la fecha de hoy (LanguageTool los prueba con 2014 y en
  enero): `ES_DATE_WEEKDAY/1` y `DATE_NEW_YEAR/0` fallan en `test` y está bien.
- `include_skipped`: nlprule guarda los tokens que salta un `skip` en grupos propios del grafo, entre el elemento y el
  siguiente (`SynthesizerPart::MatchSkipped`, `grammar.rs::skipped_text`).
- El corrector (`MORFOLOGIK_RULE_ES`) no marca un token con alguna etiqueta real (también de la desambiguación o de
  `additionalTags`), salvo los de `prohibit.txt`: `setIgnoreTaggedWords` de LanguageTool (D-40, `NativeRules::is_tagged`).
- `<disambig action="filter" postag="…">` (sin `<match>`) solo actúa si una lectura del token ya tiene la etiqueta
  (`Disambiguation::FilterPos`, D-43); el fork quitaba todas las lecturas aunque no quedara ninguna. `filter` con
  `<match>` y `filterall` crean una lectura nueva en Java y siguen como `Disambiguation::Filter`.
- Los volcados del scratchpad (`memcount`: `tagsdump`, `toks`, `sim`, `multi`) dependen de `nlprule` por ruta y **no se
  recompilan solos**: tras cambiar el formato del binario, un volcado viejo lo lee sin error pero ignora las secciones
  nuevas (así salió la conclusión falsa de D-41 sobre congelar). Recompilarlos antes de cada medición.
- Multipalabras como `MultiWordChunker` de LanguageTool (D-41, `tokenizer/chunker_lt.rs`): `"multiword_chunkers"` en
  `configs/es/tokenizer.json` (JSON crudo; las listas van en `TokenizerChunkers`, sección tras `TokenizerExtra`) sustituye
  al `MultiwordTagger`; con `remove_previous_tags`, los tokens de la multipalabra se quedan solo con su lectura (sin
  congelar, como LanguageTool; D-43). Mapas FST y
  buffers planos: con `HashMap` (~100 000 claves) el RSS subía 30 MiB por fragmentación. Dos listas, en el orden de
  `SpanishHybridDisambiguator`: `spelling_global.txt` (nombres propios, `NPCN000`, D-42; `make_build_dir.py` la copia de
  `languagetool-core.jar`) y `tags/multiwords.txt`.
- `additionalTags` de `SpanishTagger` (D-39) en `tokenizer/tag/spanish.rs`: lecturas para palabras sin ninguna
  («ecográficamente» `RG`, «autoconsidera», «superbonito», «templado-frescos»), y el tokenizer no parte una palabra con
  guion que el tagger reconoce. Se activa con `"additional_tags": "es"` en `configs/es/tokenizer.json` (JSON crudo) y va
  en `TokenizerExtra`, una sección tras el tokenizer en el binario (`Tagger::additional_tags`, campo de ejecución).
- Tokenizer del español como `SpanishWordTokenizer` (D-38): `extra_split_chars` con la raya «—», «―», ¹²³ y ′″ (no «ㅡ»,
  que es una letra); la regex de números protege cada dígito-[.,]-dígito una sola vez («20.1.1985» → «20.1», «.»,
  «1985») e incluye `%‰‱°§€£$&` como caracteres de palabra. `configs/es/*.json` entra en `compile` por `build.rs`:
  tras cambiarlos, recompilar el bin `compile`. Comparar tokens con `data/oracle/Toks.java`.
- Tras cambiar `MatchFilter`, **recompilar `nlprule-server`**: el viejo descarta todos los filtros de las reglas
  nuevas (sale `{suggestion}` literal y avisos sin sugerencia), y el banco parece un desastre de falsos positivos.
- Memoria tras la carga: muchas asignaciones pequeñas que se liberan entre otras vivas dejan el heap
  fragmentado y `malloc_trim` no lo recupera (el tesauro con un `Box<str>` por término retenía 15 MB para 5 vivos:
  por eso va en vectores planos). Además, liberar un buffer grande (el archivo leído) sube el umbral dinámico de
  `mmap` de glibc y lo que se carga después va al heap: con el tesauro cargado antes del tokenizer, el RSS
  subía ~5 MiB más (mediana de varios arranques); el servidor lo carga al final. Medir el RSS en varios
  arranques (varía ±7 MiB) o con un asignador que cuente bytes vivos.
- Solapamientos: `Rules::apply` (biblioteca) se queda con la regla posterior; el servidor usa
  `NativeRules::apply_with`, que hace lo de LanguageTool (ordena por posición antes de `SameRuleGroupFilter`,
  y en `CleanOverlappingFilter` prioridad > longitud > el último). Las prioridades de `Spanish.java` están
  copiadas en `native.rs::priority_for_id`: revisarlas al cambiar de versión de LanguageTool.

## Roadmap

Hecho: autocompletado (prefijo + concordancia + frecuencias opcionales + validación), servidor,
integración con corfu, banco de pruebas, reglas de LanguageTool 6.6, tagger compacto sobre el FST
(~730 -> ~165 MiB, carga 2,7 -> 1,5 s), reglas nativas (signos de apertura, repetición, mayúscula
inicial, espacios con coma/punto/paréntesis, espacios dobles, `ES_SIMPLE_REPLACE`), segmentación
corregida, corrector ortográfico (`MORFOLOGIK_RULE_ES`) con las frecuencias del diccionario, binarios
de LanguageTool 6.8, síntesis de formas (232 reglas más), unificación y reglas `picky` como LanguageTool,
filtro `AdvancedSynthesizerFilter` y reglas sin sugerencia (35 reglas más), filtro `ConfusionCheckFilter`
(55 reglas más, tildes de nombre/verbo), filtro `PostponedAdjectiveConcordanceFilter` (adjetivo pospuesto), solapamientos con las
prioridades de LanguageTool, diccionario personal (`--dictionary`, el `.pws` de aspell que escribe el `zg`
de Doom, releído al cambiar), sinónimos conjugados (`/synonyms` con el tesauro de LibreOffice, comando de
Emacs `nlprule-synonyms`).

Siguiente, por impacto:

1. **Filtros Java**: todos los del español portados (`ConfusionCheckFilter`, 57; `PostponedAdjectiveConcordanceFilter`, 3;
   `SpanishSuppressMisspelledSuggestionsFilter`, 21; `FindSuggestionsFilter`, 41; `MultitokenSpellerFilter`, 17;
   `AddCommasFilter`, 13; `AdaptSuggestionsFilter`, `ApostropheTypeFilter`, `DateCheckFilter`, 4 cada uno;
   `NewYearDateFilter`, `SpanishNumberInWordFilter`, 1). Al cambiar de versión de LanguageTool, mirar «filter X is not
   implemented» en el log de `compile`. Código Java en
   `languagetool-language-modules/es/.../rules/es/` y `languagetool-core/.../rules/` (etiqueta `v6.8`).
   Reglas Java sin portar activas en LanguageTool: `ES_UNPAIRED_BRACKETS`, `replace_verbs.txt`,
   `wrongWordInContext.txt`.
2. **Frecuencias por lectura** para el autocompletado: el diccionario da una clase por entrada
   (lema + etiqueta); guardarlas por forma y categoría (p. ej. claves `pueblo/N`, `pueblo/V`) y usar la
   de la lectura que encaja con el contexto. Ya hay frecuencias por forma (`es_freq.txt`, misma licencia
   que los binarios), usadas por el corrector.
3. Restos del compilador y del tokenizer: `<match>` con `postag_replace` dentro de `<token>` (7); tokens distintos de
   LanguageTool: ver abajo;
   antipatrones con `<unify>` y `<unify-ignore>` opcional no
   paran el aviso (`AGREEMENT_POSTPONED_ADJ`, «comparadas con (algunas)…»); tokens distintos de LanguageTool en 9 de 6701 ejemplos (`’` → `'`, «4,9.27», casos sueltos).
4. Autocompletado: más contexto (preposiciones, verbos + infinitivo), predicción sin prefijo.
5. Ampliar el corpus del banco y revisar casos discutibles (p. ej. «Se lo di a el ayer»).
6. Sinónimos: antónimos de otra fuente (el tesauro de LibreOffice solo marca 20; candidatos: WordNet español del
   MCR / Open Multilingual Wordnet, Wikcionario; revisar licencias), un archivo propio de sinónimos con
   `--thesaurus` repetido, clíticos tras gerundio/imperativo («apresurándose»), locuciones nominales en plural.

Pendiente de decisión: licencias de distribución (código MIT/Apache, binarios LGPL-2.1, lista de
frecuencias), y si abrir PR de la rama.
