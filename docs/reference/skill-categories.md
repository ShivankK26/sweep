# What an audit has to look at

The requirements for a careful audit of a Mac, in 14 categories. They come from the way the owner of this project cleans up by hand, put into Undust's terms. How far Undust is with each of them is in [COVERAGE.md](../COVERAGE.md#audit-requirements), under the same numbers.

They describe what Undust has to **find, tell apart and explain**. What it may clean is a separate question, and the answer is the four tiers:

| Tier | Meaning | Cleaned? |
|---|---|---|
| 1 Safest | Made again by itself, not in use, measured on a real Mac | Yes |
| 2 Check first | Probably fine, but somebody has to look | If the user picks it |
| 3 Personal | Personal data, or something that works offline. Review only | Never by a cleanup |
| 4 Keep | Shown so that the user knows why it stays | Never |

## Rules for all categories

- **An audit only reads.** What a tool of another program offers, such as `docker` or `simctl`, is asked for a list and never told to delete.
- **Existence first.** For each place, Undust says whether it is there, how large it really is, who owns it, and whether something uses it. If it could not look, it says that too. "Not allowed to look" is not "empty".
- **Not knowing is a reason to keep.** That goes for the owner, for use, and for the question whether there is another copy.
- **Private contents stay private.** No history, web address, password, token or full command line in any output, including `--json`.

## 1. Measure

Start with the free space of the disk. Then measure the home folder, its `Library`, `/Library`, `/private/var` and the folders of developer tools one level deep, and go further down only where it is large. A folder and something in it must not both count. macOS shows a block called "System Data": this is what it could not sort anywhere else and no folder, so Undust explains it with the parts it knows.

## 2. Snapshots

Tell two kinds apart. Local snapshots of Time Machine keep deleted files for a while, and explain why space does not come back at once. Snapshots of macOS updates belong to the system, and Undust never suggests to delete one. Both are only listed. Deleting one of Time Machine is a decision of its own, with its own explanation.

## 3. Browsers

For Arc, Chrome, Brave, Edge, Firefox and Safari, and for each profile:

| What | Tier |
|---|---|
| Caches of pages, code, graphics and icons | 1 |
| What websites store to work offline: service workers, IndexedDB, local storage. Listed by website | 3 |
| The program of an extension, apart from its data | 3 |
| Data of an extension that may exist nowhere else, such as a wallet or the list of a download manager | 3 or 4 |
| History, cookies, passwords, open sessions | 4 |

Where the path guard refuses a whole profile, that is stricter than this table, and the guard wins.

## 4. Package stores

npm, Yarn, pnpm, pip, uv, Cargo, Go, Gradle, Maven, Homebrew, bun and others. Three things are easily mixed up, and each is a choice of its own: the store of downloads, the packages installed in a project, and the versions of the language or tool. If the tool can clean its store itself, that is better than taking the folder away, because it knows what is still in use.

## 5. Build outputs

What a build makes is tier 1 or 2, depending on how long it takes to make it again. Archives of released versions and their debug symbols are not build output in this sense. Without them nobody can read the crash reports of that version, so they stay unless the user decides otherwise.

## 6. Docker

Show build cache, images, containers and volumes as four numbers. A volume that no container uses can still hold a database, so it is tier 3. The disk of the virtual machine stays: it is all of these together. Nothing is pruned without a clear order.

## 7. Simulators

Look at installed runtimes, at devices, and at which are running. A runtime is a download and can come back. Caches are made again. The data in a device is the user's, tier 3. Which versions can go depends on what the user tests on, so Undust asks.

## 8. Updaters

Compare the installed version of an app with the one its updater has downloaded. What is about to be installed stays. A download that is installed by now is tier 2.

## 9. Startup items

List what launchd starts for the user, in the graphical session and for the system. Not being loaded at the moment does not mean that nobody needs it. Taking away such a definition only stops the start, and the program stays. Uninstalling is something else.

## 10. App leftovers

Something is a leftover only if nothing that could own it is left. Compare its bundle id with the apps in both `Applications` folders and everywhere else Spotlight or Launch Services knows of, with command line tools, and with what is running. Even then its data can be the only copy.

## 11. In use

Before anything is suggested for removal, look for open files in it and for programs that run from it or work in it. To decide, a user needs the name of the program, what started it, the folder it works in and the ports it listens on. The full command line is not shown, because it can contain passwords.

## 12. Personal media and cloud

Name libraries for what they are: Photos is one thing, Photo Booth another. In a folder that a cloud service syncs, deleting also deletes on all other devices, and Undust says so. Projects, databases, keys and the user's own media stay.

## 13. Agent tools

Claude, Codex, Cursor and similar tools keep very different things in one folder. Show them apart: chats, history databases, what they made for the user, sign-ins, plugins, the packages they run, and caches. A SQLite database with a `-wal` or `-shm` file next to it is open, and nobody touches any of the three. An old version of the program can be the way back from a bad update.

## 14. Output

Begin with the free space and the most important finding. Then one table, ordered by tier: safest, check first, personal and offline, keep. Within a tier the largest comes first. Mark every number that is an estimate. End by saying that nothing was changed.
