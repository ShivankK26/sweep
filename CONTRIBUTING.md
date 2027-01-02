# Contributing to Undust

Thanks for helping. Undust will delete people's files one day, so we would rather miss 10 GB than remove one wrong file.

## Add a rule

1. Pick a gap from [COVERAGE.md](docs/COVERAGE.md), and read [`rules/README.md`](rules/README.md).
2. Add `rules/catalog/<id>.yaml` and `rules/fixtures/<id>.yaml`.
3. Put the id of the rule into its rows in COVERAGE.md. A test fails if a rule is in none.
4. Check them:

   ```sh
   cd core
   cargo run -- rules validate ../rules/catalog
   cargo test -p undust-core --test rule_fixtures
   cargo test -p undust-cli coverage
   ```

   On a Mac, `undust scan --all` lists the rules that found nothing with the reason, and large folders that no rule knows. `undust scan --all --json | scripts/check-scan.py` compares the report with the disk.

When unsure about a tier, pick the higher number.

For the malware scan, see [`rules/yara/README.md`](rules/yara/README.md). Never send us real malware, not even a part of it.

## Verify a rule on your Mac

A tier 1 rule acts as tier 2 until someone has measured it. To verify one:

1. Run `cargo run --release -- scan --rule <id> --items` and compare the size with `du -sk <path>`.
2. By hand, move the items to the Trash. Start the app or tool again and use it.
3. If it works and rebuilds the data, add a `verified:` block with your macOS version, the app version, the measured bytes and the date.

## Change code

```sh
cd core
cargo fmt --all
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace
```

- **The scan is read-only.** `core/clippy.toml` bans calls that write files or start programs. Only `disk.rs` in `core/undust-core/src`, which holds every change Undust makes to the disk, and `tool.rs`, which starts owner tools, may use them. Do not allow them anywhere else outside tests and benchmarks.
- **Owner commands are listed in `tool.rs`.** A new one needs a review of everything it can delete, and of the settings that could send it somewhere else. Never add one that takes a path.
- **`sudo` is for `undust optimize` only.** Its commands are constants in `tool.rs` with nothing to fill in. A new one has to be harmless, part of macOS, and in [OPTIMIZE.md](docs/OPTIMIZE.md).
- **Only `processes.rs` ends processes,** and only politely. A new reason to end something belongs into `free/judge.rs`, with tests for everything that has to stay. Not knowing is always a no.
- **The deny list only grows.** Removing an entry from `guard.rs` needs a very good reason and its own pull request.
- Put macOS-only code behind `cfg(target_os = "macos")` so the engine keeps building on Linux.
- Texts of the app have to be translatable, see [LOCALIZATION.md](docs/LOCALIZATION.md). `scripts/check-strings.py` finds those that are not.
- For the app, see [`app/README.md`](app/README.md).

## CI rules

Every failed run sends the owner an email, and macOS runners are scarce. This holds for people and for AI agents.

- **Check before every push,** in `core`: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --all-features -- -D warnings` and `cargo test --workspace`.
- **Push rarely.** Collect your fixes and push them together.
- **Never push a throwaway branch or an extra workflow** to try something out, such as a `probe` or `diag` branch.
- **To learn how macOS behaves,** add a step with `continue-on-error: true` to the CI of your own pull request. Remove it before the merge.
- **A push to main runs only the Linux checks.** The macOS checks run on pull requests, so rebase on the latest main before you merge. For a full run at any time: `gh workflow run ci.yml --ref <branch>`.
- **If a job got no runner,** CI tries again once by itself. Never rerun a real failure until it passes: find the reason.

## Code we cannot accept

Do not copy from these projects, whose licences do not fit ours. Reading a GPL project for ideas is fine, copying its code or rule files is not.

- **Pearcleaner** (Commons Clause), **Cork**, and PureMac's `Logic/Scanning/*`
- Apple's **XProtect** rules, and YARA collections such as Elastic's (ELv2) or YARA-Forge (a different licence for each rule)
- GPL projects, including **Mole after V1.42.0**, BleachBit, Lemon Cleaner and the Objective-See tools

Mole up to V1.42.0 is MIT, so its rules can be reused with attribution. The full list is in [PLAN.md §6](docs/PLAN.md#6-reuse-map).

By contributing you agree that your code is licensed under Apache-2.0 and your rules under CC0.

Please follow the [code of conduct](CODE_OF_CONDUCT.md).
