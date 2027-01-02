#!/bin/sh
# Installs the `undust` command on a Mac, from the releases on GitHub:
#
#   curl -fsSL https://raw.githubusercontent.com/ShivankK26/undust/main/scripts/install.sh | sh
#
# Settings, as environment variables of `sh`:
#   UNDUST_VERSION=v0.1.0-alpha.1    this version, not the newest one
#   UNDUST_INSTALL_DIR=/usr/local/bin    this folder, not ~/.local/bin
#   UNDUST_DRY_RUN=1    download and check, but install nothing. Works on Linux too.
#
# Undust was called Sweep before 0.2.0. SWEEP_VERSION, SWEEP_INSTALL_DIR and SWEEP_DRY_RUN
# still work until Undust 0.3.0.
#
# It never asks for a password, and changes nothing but the one file it installs.
# To remove Undust, delete that file.
set -eu

repo=ShivankK26/undust
asset=undust-macos-universal.tar.gz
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
  echo "$1 is not in your PATH, so the shell does not find 'undust' yet. Run this once:"
  echo
  case "${SHELL:-}" in
    */fish) echo "  fish_add_path \"$1\"" ;;
    */bash) echo "  echo 'export PATH=\"$1:\$PATH\"' >> ~/.bash_profile && . ~/.bash_profile" ;;
    *) echo "  echo 'export PATH=\"$1:\$PATH\"' >> ~/.zshrc && . ~/.zshrc" ;;
  esac
}

next_steps() {
  cat <<'EOF'

Start with 'undust': a menu for all of it, where nothing moves until you confirm.

Or look around first. None of these changes, moves or deletes anything:

  undust status           live: processor, memory, disk, network and battery
  undust doctor           may Undust look everywhere? If not, it says how to allow it
  undust scan             what exists on this Mac, with sizes, by tier
  undust clean --tier 2   preview of a cleanup
  undust purge            what build tools left in your projects
  undust coverage         what Undust can find, and what it cannot find yet

Only --yes, choosing from a list, or 'y' in the menu cleans something. Files go to
the Trash, and 'undust undo last' puts them back. Tiers 3 and 4 are never cleaned.
EOF
}

# old_setting <name> <old name>: takes a setting from the time Undust was called Sweep.
# Both names are fixed words of this script, and the value is never run.
old_setting() {
  eval "value=\${$1:-} old=\${$2:-}"
  if [ -z "$value" ] && [ -n "$old" ]; then
    echo "Note: $2 is now called $1. The old name works until Undust 0.3.0." >&2
    eval "$1=\$old"
  fi
}

# Undust was called Sweep. An old 'sweep' can come first in the PATH and hide a newer
# install, so point each one out. Nothing is removed here.
old_sweep() {
  shown=
  for old in "$1/sweep" "${HOME:-}/.local/bin/sweep" "$(command -v sweep 2> /dev/null || true)"; do
    case "$old" in /*) ;; *) continue ;; esac
    if [ ! -f "$old" ] || [ "$old" = "$shown" ]; then continue; fi
    shown=$old
    echo
    echo "Sweep is now Undust, and an old copy of Sweep is still at $old."
    case "$(cd "$(dirname "$old")" && pwd -P)/$(basename "$old") $(ls -l "$old" 2> /dev/null)" in
      */Cellar/* | *Cellar/sweep/*)
        echo "It came with Homebrew. Remove it with: brew uninstall sweep" ;;
      *) echo "Remove it, so that it cannot start instead of undust: rm \"$old\"" ;;
    esac
  done
}

main() {
  old_setting UNDUST_VERSION SWEEP_VERSION
  old_setting UNDUST_INSTALL_DIR SWEEP_INSTALL_DIR
  old_setting UNDUST_DRY_RUN SWEEP_DRY_RUN
  dry_run=${UNDUST_DRY_RUN:-}
  if [ "$dry_run" = 0 ]; then dry_run=; fi
  system=$(uname -s)
  if [ "$system" != Darwin ] && [ -z "$dry_run" ]; then
    fail "Undust is for macOS, and this is $system. Nothing was installed."
  fi
  if [ "$system" = Darwin ]; then
    macos=$(sw_vers -productVersion)
    if [ "${macos%%.*}" -lt 14 ]; then
      fail "Undust needs macOS 14 or later, and this is $macos. Nothing was installed."
    fi
  fi

  dir=${UNDUST_INSTALL_DIR:-}
  if [ -z "$dir" ]; then dir=${HOME:?is not set}/.local/bin; fi
  case "$dir" in
    /*) ;;
    *) fail "UNDUST_INSTALL_DIR has to start with a slash: $dir" ;;
  esac

  trap clean_up EXIT
  trap 'exit 1' HUP INT TERM
  work=$(mktemp -d)

  tag=${UNDUST_VERSION:-}
  if [ -z "$tag" ]; then
    download "https://api.github.com/repos/$repo/releases?per_page=100" "$work/releases.json" ||
      fail "Could not ask GitHub for the newest release. Try again later, or name one with UNDUST_VERSION."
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

  echo "Downloading Undust $tag"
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
  tar -xzf "$work/$asset" -C "$work/files" undust
  if [ ! -f "$work/files/undust" ] || [ -L "$work/files/undust" ]; then
    fail "There is no program in the download. Nothing was installed."
  fi

  if [ -n "$dry_run" ]; then
    echo "Dry run: would install it as $dir/undust. Nothing was installed."
    old_sweep "$dir"
    return
  fi

  mkdir -p "$dir" 2> /dev/null || fail "Cannot create $dir. Choose another UNDUST_INSTALL_DIR."
  if [ ! -w "$dir" ]; then
    fail "Only an administrator may write to $dir. Leave out UNDUST_INSTALL_DIR to use ~/.local/bin."
  fi
  if [ -d "$dir/undust" ]; then fail "$dir/undust is a folder. Nothing was installed."; fi

  # Next to its place and then renamed, because macOS stops programs that change under it.
  new=$(mktemp "$dir/.undust.XXXXXX")
  cat "$work/files/undust" > "$new"
  chmod 755 "$new"
  xattr -d com.apple.quarantine "$new" 2> /dev/null || true
  version=$("$new" --version) || fail "The program does not start on this Mac. Nothing was installed."
  mv -f "$new" "$dir/undust"
  new=
  echo "Installed $version as $dir/undust"

  case ":$PATH:" in
    *":$dir:"*)
      found=$(command -v undust || true)
      if [ "$found" != "$dir/undust" ]; then
        echo "Careful: 'undust' starts another program, $found. Use $dir/undust instead."
      fi
      ;;
    *) explain_path "$dir" ;;
  esac
  old_sweep "$dir"
  next_steps
}

# In the last line, so that half a download does nothing.
main
