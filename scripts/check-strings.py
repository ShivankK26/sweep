#!/usr/bin/env python3
"""Finds texts in the app that nobody could translate.

    scripts/check-strings.py                       check the sources, on any system
    scripts/check-strings.py --compare FILE        also compare the catalog with FILE, which
                                                   Xcode's own tools updated (CI does this)

A text for people is fine in two places: as a literal where SwiftUI takes a
`LocalizedStringKey`, such as `Text("Undo")`, or in `localized("Undo")`. Anything else that
looks like a sentence or a title is an error. Put `// not localized: why` at the end of a
line that is right as it is.

See docs/LOCALIZATION.md.
"""

import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SOURCES = ROOT / "app/Sources"
CATALOG = SOURCES / "Localizable.xcstrings"

# Calls that take a `LocalizedStringKey` first, or our own that take a
# `String.LocalizationValue`.
LOCALIZING = {
    "Button", "CommandMenu", "ContentUnavailableView", "DatePicker", "DisclosureGroup",
    "Gauge", "GroupBox", "Label", "LabeledContent", "Link", "Menu", "MenuBarExtra", "Picker",
    "ProgressView", "Section", "SettingsLink", "Stepper", "Text", "TextField", "Toggle",
    "Window", "accessibilityAction", "accessibilityDisclosure", "accessibilityHint", "accessibilityLabel",
    "accessibilityValue", "alert", "confirmationDialog", "help", "navigationTitle", "searchable",
    "localized",
}
# Labels of arguments that are for the computer.
TECHNICAL_LABELS = {
    "category", "forKey", "forResource", "format", "id", "identifier", "of", "path", "string",
    "subsystem", "suiteName", "symbol", "systemImage", "systemName", "systemSymbolName",
    "verbatim", "with", "withExtension",
}
ALL_LITERALS = re.compile(r"\s*(?:[^§]*?\s\?\s*§\s*:\s*)*§\s*", re.DOTALL)
# Calls that are for developers.
TECHNICAL_CALLS = {"debug", "error", "Logger"}
MARK = re.compile(r"//\s*not localized: \S")


class Literal:
    def __init__(self, file, line, span, text, calls, label, marked, argument):
        self.file, self.line, self.span, self.text = file, line, span, text
        # Where the argument begins that it is a part of, and later all of its code with
        # a § for each text.
        self.argument = argument
        # The names of the calls around it, the innermost last.
        self.calls, self.label, self.marked = calls, label, marked

    def is_for_people(self):
        """Has a space between words, or starts like a title."""
        words = re.sub(r"\0", "", self.text).strip()
        if not re.search(r"[^\W\d_]{2}", words):
            return False
        if re.search(r"^[\w.-]+(\.[\w-]+)+$|^\w+://|^[~/]|^[a-z-]+:\S", words):
            return False  # a symbol, a bundle id, a URL or a path
        return " " in words or words[0].isupper() or "\0" in self.text

    def is_localized(self):
        if not self.calls or self.calls[-1] not in LOCALIZING or self.is_technical():
            return False
        # Together with a `String`, a literal becomes one too, and SwiftUI shows it as it
        # is. So every branch of `a ? b : c` has to be a literal.
        return self.calls[-1] == "localized" or bool(ALL_LITERALS.fullmatch(self.argument))

    def is_technical(self):
        return self.label in TECHNICAL_LABELS or self.calls[-1:] in [[c] for c in TECHNICAL_CALLS]


def literals(file, source):
    """Every string literal in a Swift file. `\\0` stands for an interpolation."""
    found = []
    lines = source.split("\n")

    def scan(i, end_paren):
        """Reads code from `i`. Stops after the parenthesis that ends an interpolation."""
        stack = []  # of [name, label]
        while i < len(source):
            c = source[i]
            if source.startswith("//", i):
                i = source.find("\n", i)
                if i < 0:
                    return len(source)
            elif source.startswith("/*", i):
                i = source.index("*/", i) + 2
            elif c == '"' or (c == "#" and re.match(r'#+"', source[i:])):
                i = literal(i, stack)
            elif c in "([{":
                name = re.search(r"([\w.]+)(<[\w, .]+>)?\s*$", source[:i][-80:])
                called = name.group(1).split(".")[-1] if name and c == "(" else ""
                stack.append([called, None, i + 1])
                i += 1
            elif c in ")]}":
                if not stack:
                    if end_paren and c == ")":
                        return i + 1
                    raise SystemExit(f"{file}: unbalanced '{c}' at {i}")
                stack.pop()
                i += 1
            elif c == ",":
                if stack:
                    stack[-1][1:] = "", i + 1
                i += 1
            else:
                label = re.match(r"(\w+):(?!:)\s*", source[i:]) if c.isalpha() else None
                word = re.match(r"\w+", source[i:])
                if label and stack and re.search(r"[(,]\s*$", source[:i][-60:]):
                    stack[-1][1:] = label.group(1), i + label.end()
                i += len(word.group()) if word else 1
        return i

    def literal(i, stack):
        start = i
        hashes = len(re.match(r"#*", source[i:]).group())
        i += hashes
        quote = '"""' if source.startswith('"""', i) else '"'
        i += len(quote)
        close, escape = quote + "#" * hashes, "\\" + "#" * hashes
        text = ""
        while not source.startswith(close, i):
            if source.startswith(escape + "(", i):
                i = scan(i + len(escape) + 1, True)
                text += "\0"
            elif source.startswith(escape, i):
                following = source[i + len(escape)]
                text += {"n": "\n", "t": "\t", '"': '"', "\\": "\\"}.get(following, "")
                i += len(escape) + 1
            else:
                text += source[i]
                i += 1
        line = source.count("\n", 0, start) + 1
        found.append(Literal(
            file, line, (start, i + len(close)), text, [name for name, _, _ in stack], stack[-1][1] if stack else None,
            bool(MARK.search(lines[line - 1])), stack[-1][2] if stack else 0))
        return i + len(close)

    def argument(start):
        ends = {item.span[0]: item.span[1] for item in found}
        text, depth, i = "", 0, start
        while i < len(source) and not (depth == 0 and source[i] in ",)]}"):
            if i in ends:
                text += "§"
                i = ends[i]
                continue
            depth += (source[i] in "([{") - (source[i] in ")]}")
            text += source[i]
            i += 1
        return text

    scan(0, False)
    for item in found:
        item.argument = argument(item.argument)
    return found


def sources():
    for file in sorted(SOURCES.rglob("*.swift")):
        yield from literals(file.relative_to(ROOT), file.read_text())


def hard_coded():
    return [
        item for item in sources()
        if item.is_for_people() and not item.marked
        and not item.is_localized() and not item.is_technical()
    ]


def shape(key):
    """A key without the types of its values, which this script does not know."""
    key = re.sub(r"%(\d+\$)?(lld|llu|ld|lu|lf|[@dufx])", "\0", key)
    return key.replace("%%", "%")


def read_catalog(path):
    strings = json.loads(Path(path).read_text())["strings"]
    return {key for key, entry in strings.items() if entry.get("extractionState") != "stale"}


def main():
    problems = []
    for item in hard_coded():
        text = item.text.replace("\0", "…").replace("\n", " ")
        problems.append(f"{item.file}:{item.line}: \"{text}\" is not translatable")

    ours = read_catalog(CATALOG)
    if len(sys.argv) == 3 and sys.argv[1] == "--compare":
        # Exact, because the compiler knows the types.
        theirs = read_catalog(sys.argv[2])
        problems += [f"the catalog lacks \"{key}\"" for key in sorted(theirs - ours)]
        problems += [f"nothing uses \"{key}\" of the catalog" for key in sorted(ours - theirs)]
        known = {shape(key) for key in theirs}
        why = "is a plain String here, so nobody translates it. Use localized()"
    elif len(sys.argv) == 1:
        known = {shape(key) for key in ours}
        used = {item.text for item in sources() if item.is_localized()}
        problems += [
            f"nothing uses \"{key}\" of the catalog"
            for key in sorted(ours) if shape(key) not in used
        ]
        why = "is not in the catalog"
    else:
        raise SystemExit(__doc__)
    for item in sources():
        # Also texts that are only a value: the compiler lists `Text("\\(count)")` too.
        matters = item.is_for_people() or "\0" in item.text
        if item.is_localized() and matters and item.text not in known:
            text = item.text.replace("\0", "…").replace("\n", " ")
            problems.append(f"{item.file}:{item.line}: \"{text}\" {why}")

    for problem in problems:
        print(problem)
    if problems:
        raise SystemExit(f"\n{len(problems)} problem(s). See docs/LOCALIZATION.md.")
    print(f"All texts are translatable, and all {len(ours)} are in the catalog.")


if __name__ == "__main__":
    main()
