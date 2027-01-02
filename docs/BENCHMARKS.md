# Benchmarks

Two kinds: Undust next to other cleaners on the same Mac, and how fast the scanner is.

## Undust next to Mole and the CleanMyMac CLI

`scripts/benchmark.py` runs each cleaner that is installed on one Mac and writes down, for
each: how much it finds, how much its cleanup would free, how many items it lists, how long
its preview takes, and what can be undone. It needs only Python 3, which macOS has.

### Reproduce it

```sh
curl -fsSLO https://raw.githubusercontent.com/ShivankK26/undust/main/scripts/benchmark.py
python3 benchmark.py
```

or `python3 scripts/benchmark.py` in a clone. It is read-only: every tool runs in its preview
mode, and nothing is cleaned. It writes `benchmark-results/<time>/results.md` (the table
below), `results.json` (every number, each run's time, the tiers) and `raw/` (the tools' own
output). `results.md` and `results.json` contain no paths, user or computer names; `raw/`
names your files, so never commit or paste it.

Before a run:

1. Give the terminal app Full Disk Access (System Settings → Privacy & Security), or Undust
   scans in partial mode and the results say so. Mole's preview skips system caches without
   `sudo`; run it as your user, as most people do.
2. Quit apps you do not need, so that fewer caches are in use.
3. Install what you want to compare. Each tool is skipped if it is not on the `PATH`:

| Tool | Binary | Install | How the script runs it |
|---|---|---|---|
| Undust | `undust` (or `--undust-bin NAME`, or `$UNDUST_BIN`) | `brew install shivankk26/undust/undust` | `scan --json`, then `clean --tier 1 --tier 2 --json` (a preview) |
| Mole | `mo` (`--mole-bin`) | `brew install mole` | `mo clean --dry-run`, reading its last summary line |
| CleanMyMac CLI | `cleanmymac` or `cmm` | `brew install --cask cleanmymac-cli` | only `--version`, see below |

Options: `--runs N` previews per tool (default 3; the median time counts, all are in the
JSON), `--out DIR`, `--timeout SECONDS`.

**The CleanMyMac CLI** exists: MacPaw's `cleanmymac-cli`, a public beta. Its scan
runs only inside an interactive review screen. Its `cleanmymac clean --help` (version 1.0.0)
lists one option, `--force`, which cleans the preselected items without asking: no dry run and
no JSON, and it is not documented what it does when no terminal is attached. So
the script never runs `cleanmymac clean` by itself. Run `cleanmymac clean` in a terminal,
time it, read "N GB of items found", quit without cleaning, and pass
`--cleanmymac-found-gb N --cleanmymac-seconds S`. Its row is then marked as read by hand.

**Mole** runs only as a binary. The script reads what `mo` prints and contains no Mole code.
Undust's rules use Mole's lists up to V1.42.0 (MIT, see [NOTICE](../NOTICE)); later Mole versions
are GPL-3.0 and nothing was read or copied from them. Mole's dry run may also write its list
of files to `~/.config/mole/clean-list.txt`, as V1.42.0 does.

### What the columns mean

| Column | Undust | Mole | CleanMyMac CLI |
|---|---|---|---|
| Found (GB) | Tiers 1 and 2 of `scan`, what it may clean | "Potential space" of the dry run | "N GB of items found" |
| Would free (GB) | What `clean --tier 1 --tier 2 --yes` would move: no items that are in use or that it cannot check, no owner commands. The notes under the table say what was left out and why | Same as found | Same as found |
| Shown, never cleaned (GB) | Tiers 3 and 4: personal data and things to keep, which it only shows | n/a | n/a |
| Items | Items in tiers 1 and 2 | The item count of the dry run's summary | n/a |
| Preview time (s) | `scan` alone, median of the runs | the whole dry run | by stopwatch |
| Undo | Moves to the Trash and `undust undo` puts it back | measured with `--clean` | measured with `--clean` |

GB are 10⁹ bytes, as Finder, Mole and Undust show them. Undust counts blocks on the disk, hard
links once. Mole's number has two decimals, so it is exact to 0.01 GB.

### Fairness

- **Each tool decides what junk is.** Undust's tiers: 1 safest, 2 check first, 3 personal (only
  shown), 4 keep (only shown). Its default `clean` takes tier 1 only; the benchmark compares its
  tiers 1 and 2, the closest to what Mole's `clean` deletes. Mole has no tiers. A bigger number
  is not better if it includes things you wanted to keep: look at what each one lists in `raw/`.
- **Overlaps are counted once** by Undust: an item that two rules find is in one of them.
- **In use:** Undust's cleanup leaves out items that a running program uses, and those it cannot
  check, so its "would free" can be below "found". The other tools' previews do not say.
- **Commands:** Undust leaves owner commands such as `brew cleanup` out of a cleanup unless
  `--allow-commands`, and a scan does not measure them. Whether another tool's number includes
  such commands shows in its output in `raw/`.
- **Projects:** `undust purge` and `mo purge` (build folders of projects) are not in this
  benchmark; each finds folders in different places.
- **Caches:** the first preview reads from the disk, the next ones from memory. The JSON has the
  time of each run; the table shows the median.
- **Order:** the tools run one after another, with nothing cleaned in between, so each sees the
  same files.

### Cleaning for real (opt-in, a throwaway user only)

```sh
python3 benchmark.py --clean undust      # or --clean mole, or --clean cleanmymac
```

This **deletes files** of the user who runs it. Only do it on a macOS user made for the test,
filled with caches by using the apps for a while, never on your own account. It prints a
warning and goes on only when you type `delete as <your user name>`; it refuses to run as
root. It previews with every tool, cleans with the one you named (Mole and the CleanMyMac CLI
interactively, so you answer their questions yourself), and previews with every tool again.
It measures:

- what the tool says it freed (Undust only, from its JSON);
- the change of free disk space. Undust moves to the Trash, so the space comes back only when
  the Trash is emptied, which the script never does. APFS snapshots keep deleted files until the
  snapshot goes, and other programs write too, so small changes are noise;
- how much landed in the Trash, which is what Finder can put back, and for Undust the number of
  items `undust undo --list` can restore;
- what each tool still finds afterwards.

To compare cleanups, use one fresh test user per tool: after one tool cleaned, the others
find less.

### Fake home with known sizes

```sh
cd core && cargo build -p undust-cli
python3 ../scripts/benchmark.py --fixture --undust-bin target/debug/undust
```

This needs no Mac and runs in CI on Linux and macOS. It puts the files of the rule fixtures
(`rules/fixtures/`, 10 times their size with `--fixture-scale 10`) into one fake home, moves
the paths outside a home into it as the rule tests do, and runs Undust's real `scan` on it. It
fails unless Undust finds exactly the items the fixtures expect, with the tier they expect,
and its byte totals equal the sizes of the files in them. A fixture whose "must not match"
file is what another rule rightly finds cannot share a home with that rule; those are left
out, listed with the reason, and the run fails if fewer than 85% fit. Each of them is still
checked alone by `cargo test --test rule_fixtures`. `scripts/test_benchmark.py` tests the
reading of Mole's summary and of the fixtures.

### Results

Not measured yet. To be filled from one run on Shivank's Mac: paste `results.md`, nothing from
`raw/`.

| Tool | Version | Found (GB) | Would free (GB) | Review only (GB) | Items | Preview time (s) | Undo |
|---|---|---:|---:|---:|---:|---:|---|
| Undust | | | | | | | |
| Mole | | | | | | | |
| CleanMyMac CLI | | | | | | | |

Machine: model, macOS version, disk size and free space, Full Disk Access on or off, date.

## Scanner speed

### How to measure

```sh
cd core
cargo bench -p undust-core --bench scan               # makes a test tree and removes it again
cargo bench -p undust-core --bench scan -- ~/Library  # a real folder, read-only
```

The test tree is the same every time: 100,000 files of 0 to 12 kB in 5,000 folders, up to 4 levels deep, with 5,000 hard links. Each time is the median of 7 runs after a warm-up run, so files are already in the system's cache. A first scan after a restart is slower.

*Portable* is `readdir` plus one `stat` per file. *Fast* is `getattrlistbulk` and exists only on macOS. CI fails if the two disagree on any count or size of the test tree.

CI runs this for every pull request and shows the table in the job summary. There is no pass mark, because the shared machines are too noisy: the same code can take 50% longer from one run to the next.

#### Finding out what exists

```sh
cargo bench -p undust-core --bench probe              # makes two home folders and removes them
cargo bench -p undust-core --bench probe -- ~         # a real one, read-only
```

This measures a whole scan with the built-in catalog: expanding all rules, settling overlaps, the path guard, and measuring what was found. One home folder is empty. The other has the files of all rule fixtures and 60,000 more, in 1,500 folders for apps. The tests repeat this with a smaller home and fail if it takes longer than 5 seconds, or 15 with unknown folders. They also count the looks at the disk: an empty home may cost at most one per path in the catalog, and no listing except of the home folder itself.

On 2026-12-27, with 38 rules, on a busy Linux server with 6 cores:

| Home | Looking for | Time |
|---|---|---:|
| Empty | rules | 26 ms |
| Empty | rules and unknown folders | 13 ms |
| Full | rules, which found 572 items with 20,078 files | 265 ms |
| Full | rules and unknown folders | 528 ms |

The two times for the empty home are the same within the noise of that machine. The job summary of CI has the numbers of a Mac.

### Baseline, 2026-12-25

#### macOS

GitHub's `macos-latest`: a virtual Apple M1 with 3 cores, macOS 26, APFS. The test tree:

| Walker | Threads | Time | Files and folders per second |
|---|---:|---:|---:|
| Portable | 1 | 3816 ms | 28,000 |
| Portable | 2 | 1745 ms | 60,000 |
| Portable | 4 | 696 ms | 151,000 |
| Portable | 6 (default here) | 557 ms | 189,000 |
| Portable | 8 | 671 ms | 156,000 |
| Fast | 1 | 346 ms | 303,000 |
| Fast | 2 | 196 ms | 535,000 |
| Fast | 4 | 127 ms | 826,000 |
| Fast | 6 (default here) | 134 ms | 785,000 |
| Fast | 8 | 135 ms | 778,000 |

This is one run. In two earlier runs the portable walker took 2305 and 3902 ms with 1 thread, and 708 and 888 ms with 8.

Most of the difference comes from asking for clone details only for files that may be clones. When the fast walker asked for every file, it took 1648 and 2568 ms with 1 thread. The portable walker still does. A folder full of clones is therefore slower than this tree, which has none.

#### Linux

GitHub's `ubuntu-latest`: x86_64 with 4 cores, Ubuntu 26.04. The test tree with the portable walker:

| Threads | Time | Files and folders per second |
|---:|---:|---:|
| 1 | 228 ms | 460,000 |
| 2 | 119 ms | 883,000 |
| 4 | 76 ms | 1,382,000 |
| 8 | 76 ms | 1,384,000 |

### What this says about the goal

PLAN.md aims for a 500 GB Mac in under 60 seconds. That is not shown yet: it needs a real Mac, a real home folder and cold caches.
