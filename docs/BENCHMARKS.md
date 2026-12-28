# Scanner speed

## How to measure

```sh
cd core
cargo bench -p sweep-core --bench scan               # makes a test tree and removes it again
cargo bench -p sweep-core --bench scan -- ~/Library  # a real folder, read-only
```

The test tree is the same every time: 100,000 files of 0 to 12 kB in 5,000 folders, up to 4 levels deep, with 5,000 hard links. Each time is the median of 7 runs after a warm-up run, so files are already in the system's cache. A first scan after a restart is slower.

*Portable* is `readdir` plus one `stat` per file. *Fast* is `getattrlistbulk` and exists only on macOS. CI fails if the two disagree on any count or size of the test tree.

CI runs this for every pull request and shows the table in the job summary. There is no pass mark, because the shared machines are too noisy: the same code can take 50% longer from one run to the next.

### Finding out what exists

```sh
cargo bench -p sweep-core --bench probe              # makes two home folders and removes them
cargo bench -p sweep-core --bench probe -- ~         # a real one, read-only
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

## Baseline, 2026-12-25

### macOS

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

### Linux

GitHub's `ubuntu-latest`: x86_64 with 4 cores, Ubuntu 26.04. The test tree with the portable walker:

| Threads | Time | Files and folders per second |
|---:|---:|---:|
| 1 | 228 ms | 460,000 |
| 2 | 119 ms | 883,000 |
| 4 | 76 ms | 1,382,000 |
| 8 | 76 ms | 1,384,000 |

## What this says about the goal

PLAN.md aims for a 500 GB Mac in under 60 seconds. That is not shown yet: it needs a real Mac, a real home folder and cold caches.
