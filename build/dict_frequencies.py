"""Word frequencies from a Morfologik dictionary with frequency classes (`fsa.dict.frequency-included`).

Input: the output of morfologik's `DictDecompile` for LanguageTool's tagger dictionary, one
`lemma_form_TAGF` entry per line, where `F` (the last character) is the frequency class from `A`
(rare, the default) to `Z`. Output: `form count` lines for nlprule's `Frequencies` (completion ranking
and spelling suggestions), lowercased, with the highest class of each form and `count = 2^class`
(B=2, C=4, ...), so `ln(count)` grows linearly with the class. Forms of class A are left out.

Then `=form count` lines for the forms whose own class (as written, as morfologik ranks similar words) is not
the one of their lowercase line, e.g. `=Das 1` (class A; `das` is L): the speller's `similar_words` reads them
first. Each form has one class in the dictionary.

    # in a LanguageTool installation (e.g. the erikvl87/languagetool Docker image):
    unzip spanish-pos-dict.jar 'org/languagetool/resource/es/es-ES.*'
    java -cp 'libs/*' morfologik.tools.DictDecompile -i org/languagetool/resource/es/es-ES.dict -o es-ES.txt
    python build/dict_frequencies.py es-ES.txt > es_freq.txt
"""

import argparse
import sys


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("dump", help="output of DictDecompile (lemma_form_TAGF per line)")
    parser.add_argument("--separator", default="_", help="fsa.dict.separator of the dictionary")
    args = parser.parse_args()

    classes = {}
    exact = {}
    with open(args.dump, encoding="utf-8") as f:
        for line in f:
            parts = line.rstrip("\n").split(args.separator)
            if len(parts) < 3 or not parts[-1]:
                continue
            form, cls = parts[1], parts[-1][-1]
            if not form or any(c.isspace() for c in form) or not "A" <= cls <= "Z":
                continue
            if cls > exact.get(form, "A"):
                exact[form] = cls
            else:
                exact.setdefault(form, cls)
            lower = form.lower()
            if cls > classes.get(lower, "A"):
                classes[lower] = cls

    out = sys.stdout
    for form in sorted(classes):
        out.write(f"{form} {2 ** (ord(classes[form]) - ord('A'))}\n")
    for form in sorted(exact):
        if exact[form] != classes.get(form.lower(), "A"):
            out.write(f"={form} {2 ** (ord(exact[form]) - ord('A'))}\n")


if __name__ == "__main__":
    main()
