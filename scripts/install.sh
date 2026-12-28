#!/bin/sh
# Installs the `sweep` command on a Mac, from the releases on GitHub:
#
#   curl -fsSL https://raw.githubusercontent.com/ShivankK26/sweep/main/scripts/install.sh | sh
#
# Settings, as environment variables of `sh`:
#   SWEEP_VERSION=v0.1.0-alpha.1    this version, not the newest one
#   SWEEP_INSTALL_DIR=/usr/local/bin    this folder, not ~/.local/bin
#   SWEEP_DRY_RUN=1    download and check, but install nothing. Works on Linux too.
#
# It never asks for a password, and changes nothing but the one file it installs.
# To remove Sweep, delete that file.
set -eu

repo=ShivankK26/sweep
asset=sweep-macos-universal.tar.gz
work=
new=

fail() {
  echo "install.sh: $*" >&2
  exit 1
}

clean_up() {
  if [ -n "$new" ]; then rm -f "$new"; fi
  if [ -n "$work" ]; then rm -rf "$work"; fi
}

# download <url> <file>
download() {
  curl --proto '=https' --proto-redir '=https' --tlsv1.2 --retry 3 --connect-timeout 20 \
    -fsSL -o "$2" "$1"
}

# Prints the tag that was published last, from GitHub's list of releases. That list includes
# prereleases and is not always in order. Quotes inside of a text have a backslash in JSON,
# so release notes cannot pretend to be one of these fields.
newest_tag() {
  tr ',{}' '\n\n\n' < "$1" | sed -n \
    -e 's/^[[:space:]]*"\(tag_name\)":[[:space:]]*"\([^"]*\)".*/\1 \2/p' \
    -e 's/^[[:space:]]*"\(published_at\)":[[:space:]]*"\([^"]*\)".*/\1 \2/p' |
    awk '$1 == "tag_name" { tag = $2 } $1 == "published_at" { print $2, tag }' |
    sort | awk 'END { print $2 }'
}

# How to add a folder to PATH, for the shell of this user.
explain_path() {
  echo
  echo "$1 is not in your PATH, so the shell does not find 'sweep' yet. Run this once:"
  echo
  case "${SHELL:-}" in
    */fish) echo "  fish_add_path \"$1\"" ;;
    */bash) echo "  echo 'export PATH=\"$1:\$PATH\"' >> ~/.bash_profile && . ~/.bash_profile" ;;
    *) echo "  echo 'export PATH=\"$1:\$PATH\"' >> ~/.zshrc && . ~/.zshrc" ;;
  esac
}

next_steps() {
  cat <<'EOF'

Start with 'sweep': a menu for all of it, where nothing moves until you confirm.

Or look around first. None of these changes, moves or deletes anything:

  sweep status           live: processor, memory, disk, network and battery
  sweep doctor           may Sweep look everywhere? If not, it says how to allow it
  sweep scan             what exists on this Mac, with sizes, by tier
  sweep clean --tier 2   preview of a cleanup
  sweep purge            what build tools left in your projects
  sweep coverage         what Sweep can find, and what it cannot find yet

Only --yes, choosing from a list, or 'y' in the menu cleans something. Files go to
the Trash, and 'sweep undo last' puts them back. Tiers 3 and 4 are never cleaned.
EOF
}

main() {
  dry_run=${SWEEP_DRY_RUN:-}
  if [ "$dry_run" = 0 ]; then dry_run=; fi
  system=$(uname -s)
  if [ "$system" != Darwin ] && [ -z "$dry_run" ]; then
    fail "Sweep is for macOS, and this is $system. Nothing was installed."
  fi
  if [ "$system" = Darwin ]; then
    macos=$(sw_vers -productVersion)
    if [ "${macos%%.*}" -lt 14 ]; then
      fail "Sweep needs macOS 14 or later, and this is $macos. Nothing was installed."
    fi
  fi

  dir=${SWEEP_INSTALL_DIR:-}
  if [ -z "$dir" ]; then dir=${HOME:?is not set}/.local/bin; fi
  case "$dir" in
    /*) ;;
    *) fail "SWEEP_INSTALL_DIR has to start with a slash: $dir" ;;
  esac

  trap clean_up EXIT
  trap 'exit 1' HUP INT TERM
  work=$(mktemp -d)

  tag=${SWEEP_VERSION:-}
  if [ -z "$tag" ]; then
    download "https://api.github.com/repos/$repo/releases?per_page=100" "$work/releases.json" ||
      fail "Could not ask GitHub for the newest release. Try again later, or name one with SWEEP_VERSION."
    tag=$(newest_tag "$work/releases.json")
    if [ -z "$tag" ]; then fail "There is no release yet."; fi
  fi
  case "$tag" in
    v[0-9]*) ;;
    *) fail "Not a version: $tag. It looks like v0.1.0-alpha.1." ;;
  esac
  case "$tag" in
    *[!0-9A-Za-z.-]*) fail "Not a version: $tag. It looks like v0.1.0-alpha.1." ;;
  esac

  echo "Downloading Sweep $tag"
  url=https://github.com/$repo/releases/download/$tag
  download "$url/$asset" "$work/$asset" || fail "Could not download $url/$asset"
  download "$url/$asset.sha256" "$work/$asset.sha256" ||
    fail "Could not download $url/$asset.sha256"

  # Only the checksum is used from that file, so it cannot name another file to check.
  sum=$(awk 'NR == 1 { print $1 }' "$work/$asset.sha256")
  (cd "$work" && echo "$sum  $asset" | shasum -a 256 -c - > /dev/null 2>&1) ||
    fail "The checksum of the download is wrong. Nothing was installed."
  echo "The checksum is right: $sum"

  mkdir "$work/files"
  tar -xzf "$work/$asset" -C "$work/files" sweep
  if [ ! -f "$work/files/sweep" ] || [ -L "$work/files/sweep" ]; then
    fail "There is no program in the download. Nothing was installed."
  fi

  if [ -n "$dry_run" ]; then
    echo "Dry run: would install it as $dir/sweep. Nothing was installed."
    return
  fi

  mkdir -p "$dir" 2> /dev/null || fail "Cannot create $dir. Choose another SWEEP_INSTALL_DIR."
  if [ ! -w "$dir" ]; then
    fail "Only an administrator may write to $dir. Leave out SWEEP_INSTALL_DIR to use ~/.local/bin."
  fi
  if [ -d "$dir/sweep" ]; then fail "$dir/sweep is a folder. Nothing was installed."; fi

  # Next to its place and then renamed, because macOS stops programs that change under it.
  new=$(mktemp "$dir/.sweep.XXXXXX")
  cat "$work/files/sweep" > "$new"
  chmod 755 "$new"
  xattr -d com.apple.quarantine "$new" 2> /dev/null || true
  version=$("$new" --version) || fail "The program does not start on this Mac. Nothing was installed."
  mv -f "$new" "$dir/sweep"
  new=
  echo "Installed $version as $dir/sweep"

  case ":$PATH:" in
    *":$dir:"*)
      found=$(command -v sweep || true)
      if [ "$found" != "$dir/sweep" ]; then
        echo "Careful: 'sweep' starts another program, $found. Use $dir/sweep instead."
      fi
      ;;
    *) explain_path "$dir" ;;
  esac
  next_steps
}

# In the last line, so that half a download does nothing.
main
