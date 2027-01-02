# Texts of the app

The texts of the app are in one String Catalog, [`app/Sources/Localizable.xcstrings`](../app/Sources/Localizable.xcstrings). English is the base. There is no translation yet.

## Writing a text

| Where | How |
|---|---|
| A literal in a SwiftUI view | `Text("Undo")`, `Button("Undo")`, `.help("Undo")`. SwiftUI looks it up by itself |
| Anywhere else, such as a `String` property of a model | `localized("Undo")` |
| A number of things | `counted(3, .item)`. Add a case to `Countable` and its forms to the catalog. Never add an "s" yourself |
| Not for people, but looks like it | `// not localized: why` at the end of the line |

Watch out for a literal that becomes a plain `String`, because SwiftUI then shows it as it is: `Text(name ?? "Unknown")` and `Text(isOpen ? title : "Closed")` need `localized("…")`.

Write whole sentences. A language with another word order cannot do much with half of one.

## The catalog

Build the app in Xcode, and it adds new texts to the catalog and marks those that nothing uses any more. Commit the result.

CI checks two things:

1. [`scripts/check-strings.py`](../scripts/check-strings.py) reads the sources on any system. It fails on texts that nobody could translate, on texts that are not in the catalog, and on texts that nothing uses. Run it before you push.
2. The macOS job lets the compiler list all texts, updates a copy of the catalog with Xcode's `xcstringstool`, and compares the two. This is exact, also about the types of values (`%@` or `%lld`). If it fails, the artifact `strings` of the run has the updated catalog.

The script guesses. It takes a text for one for people if it has a space or starts with a capital letter, so a single word in lower case can get past it.

## What stays English

- **The `undust` command**, its output and its errors. Scripts and people who help each other depend on it.
- **What the engine writes**: the explanations of rules, reasons why something stays, and error messages. The app shows them as they are. Translating them needs codes instead of sentences in the engine, and translated rule files.
- **The reason for Apple events** in `project.yml`, which macOS shows in its own question. It belongs in an `InfoPlist.xcstrings` once there is a first translation.
