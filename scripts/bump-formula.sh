#!/bin/sh
# Points the Homebrew formula of Undust at a release, by hand, with your own 'gh' login:
#
#   scripts/bump-formula.sh v0.1.0            # change it, commit it and push it to the tap
#   scripts/bump-formula.sh v0.1.0 --dry-run  # only show the new formula
#
# It downloads the archive of that release, checks it against the .sha256 of the release,
# and writes url, version and sha256 into Formula/undust.rb of ShivankK26/homebrew-undust.
# Homebrew reads "0.1.0" from the address of every tag, so a plain version gets no
# 'version' line ('brew audit --strict' calls it redundant), and a test build gets one.
#
# Nothing runs this by itself: a workflow would need a token for the other repository.
set -eu

repo=ShivankK26/undust
tap=ShivankK26/homebrew-undust
asset=undust-macos-universal.tar.gz
work=

fail() {
  echo "bump-formula.sh: $*" >&2
  exit 1
}

clean_up() {
  if [ -n "$work" ]; then rm -rf "$work"; fi
}

# sha256 <file>
sha256() {
  if command -v shasum > /dev/null; then shasum -a 256 "$1"; else sha256sum "$1"; fi |
    awk '{ print $1 }'
}

# formula <url> <version or empty> <sha256>
formula() {
  cat <<EOF
class Undust < Formula
  desc "Terminal cleaner for macOS that finds caches and junk by safety tier"
  homepage "https://github.com/$repo"
  url "$1"
EOF
  if [ -n "$2" ]; then echo "  version \"$2\""; fi
  cat <<EOF
  sha256 "$3"
  license "Apache-2.0"

  depends_on macos: :sonoma

  def install
    bin.install "undust"
  end

  test do
    assert_equal "undust #{version}", shell_output("#{bin}/undust --version").strip
  end
end
EOF
}

main() {
  tag=${1:-}
  dry_run=
  case "${2:-}" in
    "") ;;
    --dry-run) dry_run=1 ;;
    *) fail "unknown option: $2" ;;
  esac
  if ! printf '%s\n' "$tag" | grep -Eq '^v[0-9]+\.[0-9]+\.[0-9]+(-(alpha|beta|rc)(\.[0-9]+)?)?$'; then
    fail "give a tag such as v0.1.0 or v0.1.0-alpha.5, not '$tag'"
  fi
  version=${tag#v}
  command -v gh > /dev/null || fail "needs the GitHub CLI, gh, logged in as an owner of $tap"

  trap clean_up EXIT
  trap 'exit 1' HUP INT TERM
  work=$(mktemp -d)

  gh release download "$tag" --repo "$repo" --dir "$work" --pattern "$asset" \
    --pattern "$asset.sha256" || fail "the release $tag has no $asset yet. Is the release workflow done?"
  sum=$(awk 'NR == 1 { print $1 }' "$work/$asset.sha256")
  found=$(sha256 "$work/$asset")
  if ! printf '%s\n' "$sum" | grep -Eq '^[0-9a-f]{64}$' || [ "$sum" != "$found" ]; then
    fail "the archive does not match its .sha256 (it says $sum, the file is $found)"
  fi
  echo "The checksum is right: $sum" >&2

  case "$version" in
    *-*) shown=$version ;;
    *) shown= ;;
  esac
  formula "https://github.com/$repo/releases/download/$tag/$asset" "$shown" "$sum" > "$work/undust.rb"
  if [ -n "$dry_run" ]; then
    cat "$work/undust.rb"
    return
  fi

  gh repo clone "$tap" "$work/tap" -- --quiet
  cp "$work/undust.rb" "$work/tap/Formula/undust.rb"
  if git -C "$work/tap" diff --quiet; then
    echo "The formula already points at $tag. Nothing to do."
    return
  fi
  git -C "$work/tap" diff
  git -C "$work/tap" commit --quiet -am "undust $version"
  git -C "$work/tap" push --quiet origin HEAD
  echo "The formula of $tap now installs Undust $version."
  echo "On a Mac: brew update && brew upgrade undust, or brew install shivankk26/undust/undust"
}

main "$@"
