#!/usr/bin/env bash
# Tests install.sh without a network and without a Mac: `curl`, `uname`, `sw_vers` and `xattr`
# are small stand-ins, and the release is made up. TEST_SHELL chooses the shell to test with.
set -euo pipefail

installer="$(cd "$(dirname "$0")" && pwd)/install.sh"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
asset=undust-macos-universal.tar.gz
mkdir -p "$work"/{bin,pack,www,home,tmp}

stub() {
  printf '#!/bin/sh\n%s\n' "$2" > "$work/bin/$1"
  chmod +x "$work/bin/$1"
}
stub uname 'echo "${FAKE_SYSTEM:-Darwin}"'
stub sw_vers 'echo "${FAKE_MACOS:-15.2}"'
stub xattr 'exit 1' # as if there was no quarantine
# Only knows the calls of install.sh: the last three arguments are -o <file> <url>.
stub curl 'while [ $# -gt 3 ]; do shift; done
echo "$3" >> "$FAKE_WWW/asked"
case "$3" in
  https://api.github.com/repos/ShivankK26/undust/releases\?*) cp "$FAKE_WWW/releases.json" "$2" ;;
  https://github.com/ShivankK26/undust/releases/download/*) cp "$FAKE_WWW/${3##*/}" "$2" ;;
  *) exit 22 ;;
esac'

printf '#!/bin/sh\necho "undust 9.9.9-test"\n' > "$work/pack/undust"
chmod +x "$work/pack/undust"
tar -czf "$work/www/$asset" -C "$work/pack" undust
(cd "$work/www" && shasum -a 256 "$asset" > "$asset.sha256")
# Not in order, and with notes that look like fields.
cat > "$work/www/releases.json" <<'EOF'
[
  {
    "tag_name": "v0.1.0-alpha.9",
    "author": { "login": "someone" },
    "prerelease": true,
    "published_at": "2026-12-29T01:00:00Z",
    "body": "x,\"tag_name\": \"v6.6.6\",\"published_at\": \"2099-01-01T00:00:00Z\""
  },
  {
    "tag_name": "v0.1.0-alpha.10",
    "prerelease": true,
    "published_at": "2026-12-30T01:00:00Z",
    "body": null
  },
  { "tag_name": "v0.0.1", "published_at": "2026-12-28T01:00:00Z" }
]
EOF

# run <expected exit code> [NAME=value]...: the output is in $work/out
run() {
  local expected=$1 code=0
  shift
  : > "$work/www/asked"
  env -u UNDUST_VERSION -u UNDUST_INSTALL_DIR -u UNDUST_DRY_RUN \
    -u SWEEP_VERSION -u SWEEP_INSTALL_DIR -u SWEEP_DRY_RUN \
    PATH="$work/bin:$PATH" HOME="$work/home" TMPDIR="$work/tmp" SHELL=/bin/zsh \
    FAKE_WWW="$work/www" "$@" "${TEST_SHELL:-sh}" < "$installer" > "$work/out" 2>&1 || code=$?
  if [ "$code" != "$expected" ]; then
    cat "$work/out"
    echo "FAILED: exit code $code, not $expected, with: $*" >&2
    exit 1
  fi
  if [ -n "$(ls -A "$work/tmp")" ]; then
    echo "FAILED: left temporary files, with: $*" >&2
    exit 1
  fi
}
# says <text> [file]
says() {
  local file=${2:-$work/out}
  if ! grep -qF -- "$1" "$file"; then
    cat "$file"
    echo "FAILED: does not say: $1" >&2
    exit 1
  fi
}
installed="$work/home/.local/bin/undust"
nothing_installed() {
  if [ -e "$work/home/.local" ]; then
    echo "FAILED: something was installed" >&2
    exit 1
  fi
}

run 1 FAKE_SYSTEM=Linux
says "Undust is for macOS, and this is Linux"
run 1 FAKE_MACOS=13.7
says "Undust needs macOS 14 or later"
run 1 UNDUST_INSTALL_DIR=bin
says "has to start with a slash"
run 1 UNDUST_VERSION=v1/../../evil
says "Not a version"
run 1 UNDUST_VERSION=latest
says "Not a version"
nothing_installed

run 0 FAKE_SYSTEM=Linux UNDUST_DRY_RUN=1
says "Dry run"
nothing_installed

run 0
says "/download/v0.1.0-alpha.10/$asset" "$work/www/asked"
says "Installed undust 9.9.9-test as $installed"
says "echo 'export PATH=\"$work/home/.local/bin:\$PATH\"' >> ~/.zshrc"
says "undust doctor"
test -x "$installed"
test "$(ls -A "$work/home/.local/bin")" = undust

# Again, in the PATH, with a version of the user's choice.
run 0 UNDUST_VERSION=v0.1.0-alpha.9 PATH="$work/bin:$work/home/.local/bin:$PATH"
says "/download/v0.1.0-alpha.9/$asset" "$work/www/asked"
if grep -qE "not in your PATH|Careful" "$work/out"; then cat "$work/out"; exit 1; fi

run 0 UNDUST_INSTALL_DIR="$work/home/other place"
test -x "$work/home/other place/undust"

# The settings from the time Undust was called Sweep still work, with a note.
run 0 SWEEP_VERSION=v0.1.0-alpha.9
says "/download/v0.1.0-alpha.9/$asset" "$work/www/asked"
says "SWEEP_VERSION is now called UNDUST_VERSION"
run 0 SWEEP_INSTALL_DIR="$work/home/old place"
test -x "$work/home/old place/undust"
run 0 SWEEP_VERSION=v0.1.0-alpha.9 UNDUST_VERSION=v0.1.0-alpha.10
says "/download/v0.1.0-alpha.10/$asset" "$work/www/asked"
if grep -q "is now called" "$work/out"; then cat "$work/out"; exit 1; fi
if grep -q "Sweep is now Undust" "$work/out"; then cat "$work/out"; exit 1; fi

# An old copy of Sweep is pointed out, and left where it is.
printf '#!/bin/sh\necho "sweep 0.1.1"\n' > "$work/home/.local/bin/sweep"
chmod +x "$work/home/.local/bin/sweep"
run 0 PATH="$work/bin:$work/home/.local/bin:$PATH"
says "an old copy of Sweep is still at $work/home/.local/bin/sweep"
says "rm \"$work/home/.local/bin/sweep\""
test "$(grep -c "old copy of Sweep" "$work/out")" = 1
test -x "$work/home/.local/bin/sweep"
run 0 FAKE_SYSTEM=Linux UNDUST_DRY_RUN=1
says "an old copy of Sweep is still at $work/home/.local/bin/sweep"
rm "$work/home/.local/bin/sweep"

# What does not match its checksum is not installed, and what was there stays.
echo "an older version" > "$installed"
printf 'x' >> "$work/www/$asset"
run 1
says "The checksum of the download is wrong"
: > "$work/www/$asset.sha256"
run 1
says "The checksum of the download is wrong"
says "an older version" "$installed"

echo '[]' > "$work/www/releases.json"
run 1
says "There is no release yet"

# Half a download does nothing at all.
head -c 3000 "$installer" > "$work/half.sh"
FAKE_WWW="$work/www" PATH="$work/bin:$PATH" HOME="$work/home" sh "$work/half.sh" \
  > "$work/out" 2>&1 || true
says "an older version" "$installed"

echo "install.sh works"
