# Fork de nlprule: corrector y autocompletado en español

Fork de [nlprule](https://github.com/bminixhofer/nlprule) 0.6.4 (Rust) que sirve a la vez de
corrector gramatical (reglas de LanguageTool) y de autocompletado con concordancia en español.
Documento de diseño y bitácora: «Corrector y autocompletado en español: LanguageTool y fork de
nlprule» (Claude Docs, https://claude.ai/artifact/T4K2qF5axjog57GtiANmbe).

Trabajo en la rama `claude/zealous-davinci-5xtggo` (sin PR todavía).

## Puesta en marcha

```bash
scripts/download_es.sh                     # binarios del fork (LanguageTool 6.6) -> storage/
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

Estado actual (LanguageTool 6.8 en Docker como referencia; mismos resultados que 6.6): fork 38/56
errores, LanguageTool 48/56, 0/20 falsos positivos, autocompletado 12/12. Sin el corrector ortográfico:
32/56; sin las reglas nativas: 26/56; con los binarios 5.2: 17/56. Para clasificar lo que falta en
«XML»/«Java», pasar `--lt-rules` con la carpeta de `grammar.xml` y `style.xml` de LanguageTool
(en Docker: `docker cp languagetool:/LanguageTool/org/languagetool/rules/es/grammar.xml .`).
Memoria de `nlprule-server`: ~165 MiB (LanguageTool en Docker: ~750 MiB); carga en ~1,5 s.

## Mapa del código

| Ruta | Qué es |
|---|---|
| `nlprule/src/tokenizer/tag.rs` | Tagger: `WordStore` (FST palabra -> id del binario + un buffer id -> palabra), `WordTags` (pares lema/etiqueta en un vector plano), `words_with_prefix`, `is_known_form` |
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

Instrucciones completas en `binaries/README.md`. Resumen: LanguageTool 6.6 standalone en `$LT`,
`unzip $LT/libs/spanish-pos-dict.jar`, `make_build_dir.py` (pip: lxml, wordfreq, chardet),
`compile`, luego `test_disambiguation`, `test` y el banco. **La compilación tarda ~12 min**
(el paso de reglas es el lento); lánzala en segundo plano.

Para decidir qué reglas desactivar: clasificar los fallos de `test` (RUST_LOG=warn) en «no detecta»
(inofensivo, se mantiene), «falso positivo» y «otra sugerencia». Solo los falsos positivos van a
`configs/es/rules.json`. Los `ignore_ids` van por índice: al cambiar de versión de LanguageTool,
revisar la lista entera.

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

## Roadmap

Hecho: autocompletado (prefijo + concordancia + frecuencias opcionales + validación), servidor,
integración con corfu, banco de pruebas, reglas de LanguageTool 6.6, tagger compacto sobre el FST
(~730 -> ~165 MiB, carga 2,7 -> 1,5 s), reglas nativas (signos de apertura, repetición, mayúscula
inicial, espacios con coma/punto/paréntesis, espacios dobles, `ES_SIMPLE_REPLACE`), segmentación
corregida, corrector ortográfico (`MORFOLOGIK_RULE_ES`) con las frecuencias del diccionario.

Siguiente, por impacto:

1. **Síntesis de formas** (`postag_replace` / `postag` en `<match>`, 224 reglas; error
   «postag, postag_regex, postag_replace and text in `match` are not implemented» en
   `parse_structure.rs::parse_match`). Hace falta un índice lema+etiqueta -> forma (se puede
   construir en compilación a partir de `tags/output.dump` y guardarlo en el binario de reglas, o
   derivarlo del tagger). Desbloquea haber impersonal, «Han habido», concordancia de determinante
   (4 errores del banco).
2. **Frecuencias por lectura** para el autocompletado: el diccionario da una clase por entrada
   (lema + etiqueta); guardarlas por forma y categoría (p. ej. claves `pueblo/N`, `pueblo/V`) y usar la
   de la lectura que encaja con el contexto. Ya hay frecuencias por forma (`es_freq.txt`, misma licencia
   que los binarios), usadas por el corrector.
3. **Diccionario personal** para el corrector (términos técnicos, nombres propios): en documentos
   técnicos casi todos los avisos que quedan son palabras inglesas, nombres y siglas.
4. Filtros Java más usados (173 reglas): `ConfusionCheckFilter`, `FindSuggestionsFilter`,
   `AdvancedSynthesizerFilter` (depende de 1), `PostponedAdjectiveConcordanceFilter`.
5. Autocompletado: más contexto (preposiciones, verbos + infinitivo), predicción sin prefijo.
6. Ampliar el corpus del banco y revisar casos discutibles (p. ej. «Se lo di a el ayer»).

Pendiente de decisión: licencias de distribución (código MIT/Apache, binarios LGPL-2.1, lista de
frecuencias), y si abrir PR de la rama.
