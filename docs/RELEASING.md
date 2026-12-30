# Releasing Sweep

Only the owner says when a version ships. Test builds (`-alpha.N`, `-beta.N`, `-rc.N`) may be tagged by whoever works on Sweep; `v0.1.0` and every later plain version only after the owner says go.

## When the owner says go

1. **Tag the newest commit of `main`, and only once its CI is green.** The tag commit must be `origin/main`'s HEAD, the last CI run on `main` must be for exactly that commit and have passed, and every pull request that should be in the release must be merged into it. `v0.1.0-alpha.6` was tagged before two pull requests it was meant to have had landed; this step is there so that does not happen again. Check out `origin/main` and run:

   ```sh
   git fetch origin && git switch --detach origin/main
   scripts/release-check.sh 37 38 39      # the numbers of the pull requests that must be in it
   ```

   It stops if HEAD is not `origin/main`, if CI on `main` is for another commit, still running or failed, or if one of the pull requests is not merged or not in `origin/main`. It then lists every commit since the last tag, so you can read what the release holds, and prints the tag command for that exact commit. By hand, the same checks are:

   ```sh
   git rev-parse origin/main
   gh run list --repo ShivankK26/sweep --branch main --workflow CI --limit 1 --json headSha,status,conclusion
   gh pr view 39 --repo ShivankK26/sweep --json state,mergeCommit
   git log --oneline "$(git describe --tags --abbrev=0 origin/main)..origin/main"
   ```

   If anything is still merging, wait for it and its CI on `main`, and run the check again.

2. **Tag it.** A tag never moves. If a release went wrong, fix it and use the next number. Use the commit that `release-check.sh` printed, not the branch name, so that nothing merged in between ends up in the tag:

   ```sh
   git tag v0.1.0 <commit> && git push origin v0.1.0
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
   brew tap shivankk26/sweep                # once
   brew install sweep                       # or: brew update && brew upgrade sweep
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
