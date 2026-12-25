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

## Baseline, 2026-12-25

### macOS

GitHub's `macos-latest`: a virtual Apple M1 with 3 cores, macOS 26.7.3, APFS. Two runs of the test tree:

| Walker | Threads | Run 1 | Run 2 | Files and folders per second |
|---|---:|---:|---:|---:|
| Portable | 1 | 2305 ms | 3902 ms | 27,000 to 46,000 |
| Portable | 4 | 1084 ms | 1107 ms | 95,000 to 97,000 |
| Portable | 8 | 708 ms | 888 ms | 118,000 to 148,000 |
| Fast | 1 | 1648 ms | 2568 ms | 41,000 to 64,000 |
| Fast | 4 | 882 ms | 701 ms | 119,000 to 150,000 |
| Fast | 8 | 595 ms | 696 ms | 151,000 to 177,000 |

Real folders on the same kind of machine, 8 threads, two runs each:

| Folder | Files and folders | Portable | Fast |
|---|---:|---:|---:|
| `Xcode.app/Contents/Developer/Platforms` | 128,533 | 1594 / 2225 ms | 911 / 1666 ms |
| `/usr/share` | 20,180 | 139 / 196 ms | 39 / 73 ms |

These were measured before the fast walker stopped asking for clone details of files that cannot be clones, so it should be faster now.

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
