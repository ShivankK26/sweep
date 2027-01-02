# YARA rules

What `undust malware scan` looks for. The rules are written for Undust from public descriptions of how adware and malware works on a Mac, and are [CC0](../LICENSE) like the rest of this folder.

They describe *ways of doing things*, such as a launch agent that pipes a download into a shell. They are not a list of known malware. macOS has such a list, XProtect, and Undust reads it where it is. It belongs to Apple, so **never copy it into this repository**.

## Add a rule

1. Add it to one of the `.yar` files. All files are compiled together in name order, so the private rules in `00_types.yar` can be used everywhere.
2. Add `fixtures/<rule>.yaml` with samples that must match and similar ones that must not.
3. Check both:

   ```sh
   cd core
   cargo run -- malware rules --rules ../rules/yara
   cargo test -p undust-core --test yara_rules
   cargo run --release -- malware scan --rules ../rules/yara --path /usr/bin   # should find nothing
   ```

```yara
rule undust_reverse_shell
{
    meta:
        description = "It gives someone on another computer control of a command line on this Mac."
        score = 75
        date = "2026-12-26"
        reference = "https://attack.mitre.org/techniques/T1059/004/"
    strings:
        ...
    condition:
        (is_script or is_launch_item) and any of them
}
```

| Field | Meaning |
|---|---|
| name | Begins with `undust_` |
| `description` | What it does, in plain words and without fear. The user reads this |
| `score` | How unusual a match is by itself. From 25: *Review*. From 50: *Suspicious*. Signatures and other signs are added |
| `known_bad` | `true`, with a score of 100, only if the rule recognises one certain thing. Nothing else can become a *Known threat* |
| `date` | When it was last changed. The newest one is shown as "last updated" |
| `reference` | An `https://` link to a public description |

- Say what kind of file you mean (`is_script`, `is_launch_item`, `is_macho`, `is_extension_manifest`). Security tools and documentation contain the same words as malware.
- Undust defines `undust_is_script`, true if something runs the file as a script, and `undust_file_size`. Use that instead of `filesize` for limits above 32 MB, because YARA sees only the beginning of a larger file.
- The modules `hash`, `math` and `string` are there. The others are not, because each is a parser that hostile files could attack. Rules in a folder of your own that need them are skipped, and Undust says so.

## Samples

**Never commit real malware, not even a part of it.** Write a harmless text that has what the rule looks for. Use `example.invalid` and addresses such as `192.0.2.1`, which lead nowhere.

A fixture has `hits` and `misses`. Each sample has a `name` and one of these:

| Field | Becomes |
|---|---|
| `launch` | A launch agent with these arguments, as XML and as a binary property list. `label` is optional |
| `script`, `text` | A file with this content |
| `mach_o` | A file that starts like a program. `\|` separates strings |
| `parts` | A text in parts, for what other scanners would react to |

Every miss is checked against all rules. `fixtures/benign.yaml` has more ordinary files. If a rule matches something harmless on your Mac, add a sample like it there.
