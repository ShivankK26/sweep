# Releasing Sweep

Only the owner says when a version ships. Test builds (`-alpha.N`, `-beta.N`, `-rc.N`) may be tagged by whoever works on Sweep; `v0.1.0` and every later plain version only after the owner says go.

## When the owner says go

1. **Main is green.** The last run of CI on `main` passed, on Linux and macOS, and nothing is merging:

   ```sh
   gh run list --repo ShivankK26/sweep --branch main --workflow CI --limit 1
   ```

2. **Tag it.** A tag never moves. If a release went wrong, fix it and use the next number.

   ```sh
   git fetch origin && git tag v0.1.0 origin/main && git push origin v0.1.0
   ```

3. **Wait for the release workflow** (about 15 minutes), and check what it published:

   ```sh
   gh run watch --repo ShivankK26/sweep "$(gh run list --repo ShivankK26/sweep --workflow Release --limit 1 --json databaseId --jq '.[0].databaseId')"
   gh release view v0.1.0 --repo ShivankK26/sweep --json isPrerelease,assets --jq '{isPrerelease, assets: [.assets[].name]}'
   ```

   A plain version is not a prerelease, and the release has `sweep-macos-universal.tar.gz` and `sweep-macos-universal.tar.gz.sha256`. Check that they match:

   ```sh
   cd "$(mktemp -d)" && gh release download v0.1.0 --repo ShivankK26/sweep && shasum -a 256 -c sweep-macos-universal.tar.gz.sha256
   ```

4. **Point the Homebrew formula at it**, with your own `gh` login. The script checks the checksum again, writes `Formula/sweep.rb` of [ShivankK26/homebrew-sweep](https://github.com/ShivankK26/homebrew-sweep), commits and pushes. `--dry-run` only shows the formula.

   ```sh
   scripts/bump-formula.sh v0.1.0
   ```

5. **Try it on a Mac**, one that had no Sweep yet if you can:

   ```sh
   brew install shivankk26/sweep/sweep     # or: brew update && brew upgrade sweep
   brew test sweep
   brew audit --strict --online shivankk26/sweep/sweep
   sweep --version                          # sweep 0.1.0
   sweep doctor && sweep scan               # both only look
   ```

   And the installer and the updater, without Homebrew:

   ```sh
   curl -fsSL https://raw.githubusercontent.com/ShivankK26/sweep/main/scripts/install.sh | sh
   ~/.local/bin/sweep update --check        # "up to date"
   ```

6. **Tell people.** The release notes come from the workflow. Add what changed since the last version if you like: `gh release edit v0.1.0 --notes-file notes.md`.

## If something went wrong

- **The workflow failed before it created the release:** fix it on `main` and tag the next number (`v0.1.1`). Delete the failed tag only if nothing was published for it.
- **The release is bad:** mark it as a prerelease (`gh release edit v0.1.0 --prerelease`) so that `sweep update` without `--pre` skips it, point the formula back with `scripts/bump-formula.sh <older tag>`, and ship a fix as the next number soon. `install.sh` takes the newest release of any kind, so until the fix is out, people can name an older one with `SWEEP_VERSION`.

## Test builds

The same steps, with a tag such as `v0.1.0-rc.1`. Step 4 is optional: the formula may stay on the last plain version. `sweep update --pre` and `install.sh` find a test build without it.
