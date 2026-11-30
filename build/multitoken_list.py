"""The list of LanguageTool's multitoken speller (`SpanishMultitokenSpeller`, for `MultitokenSpellerFilter`).

Reads, in this order, LanguageTool's `es/multiwords.txt`, `spelling_global.txt` (in `languagetool-core.jar`) and
`es/hyphenated_words.txt`, prepares each line as `MultitokenSpeller.initMultitokenSpeller` and
`Spanish.prepareLineForSpeller` do (text before `#`, trimmed; of `form<TAB or ;>tag` lines only the form, and only
for tags starting with `N`, `_Latin_` and `LOC_ADV`) and writes the lines whose normalized key (lowercase, without
diacritics, `-` as space) has several tokens, in order: nlprule's `Speller::with_multitoken` reads them.

    unzip -p languagetool-core.jar org/languagetool/resource/spelling_global.txt > spelling_global.txt
    python build/multitoken_list.py resource/es/multiwords.txt spelling_global.txt \\
        resource/es/hyphenated_words.txt > es_multitoken.txt
"""
import re
import sys
import unicodedata


def java_split(text, pattern):
    """`String.split`: trailing empty strings are removed."""
    parts = re.split(pattern, text)
    while parts and parts[-1] == "":
        parts.pop()
    return parts


def prepare_line(line):
    """`Spanish.prepareLineForSpeller`."""
    parts = java_split(line, "#")
    if not parts:
        return line
    form_tag = java_split(parts[0], "[\t;]")
    if len(form_tag) > 1:
        tag = form_tag[1].strip()
        if tag.startswith("N") or tag == "_Latin_" or tag == "LOC_ADV":
            return form_tag[0].strip()
        return ""
    return line


def normalize_key(word):
    """`getNormalizeKey`: `StringTools.removeDiacritics(word.toLowerCase()).replace("-", " ")`."""
    decomposed = unicodedata.normalize("NFD", word.lower())
    return "".join(c for c in decomposed if not "̀" <= c <= "ͯ").replace("-", " ")


def main():
    out = sys.stdout
    for path in sys.argv[1:]:
        with open(path, encoding="utf-8") as f:
            for original in f:
                original = original.rstrip("\n").rstrip("\r")
                if not original or original[0] == "#":
                    continue
                line = prepare_line(original.split("#", 1)[0].strip())
                if line and " " in normalize_key(line):
                    out.write(line + "\n")


if __name__ == "__main__":
    main()
