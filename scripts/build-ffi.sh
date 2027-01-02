#!/usr/bin/env bash
# Builds undust-core for macOS and generates the Swift code the app uses:
#   app/Generated/UndustFFI.xcframework   static library + C header
#   app/Generated/Sources/undust_ffi.swift
#
# Usage: scripts/build-ffi.sh            for this Mac's processor
#        scripts/build-ffi.sh universal  Apple silicon + Intel
set -euo pipefail

repo="$(cd "$(dirname "$0")/.." && pwd)"
out="$repo/app/Generated"
target_dir="${CARGO_TARGET_DIR:-$repo/core/target}"
export MACOSX_DEPLOYMENT_TARGET=14.0

if [[ "$(uname -s)" != Darwin ]]; then
  echo "build-ffi.sh needs macOS and Xcode." >&2
  exit 1
fi

if [[ "${1:-}" == universal ]]; then
  targets=(aarch64-apple-darwin x86_64-apple-darwin)
elif [[ "$(uname -m)" == arm64 ]]; then
  targets=(aarch64-apple-darwin)
else
  targets=(x86_64-apple-darwin)
fi

cd "$repo/core"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

libs=()
for target in "${targets[@]}"; do
  rustup target add "$target"
  cargo build --locked --release -p undust-ffi --lib --target "$target"
  libs+=("$target_dir/$target/release/libundust_ffi.a")
done
lipo -create "${libs[@]}" -output "$work/libundust_ffi.a"

bindgen() {
  cargo run --locked --quiet -p undust-ffi --features bindgen --bin uniffi-bindgen-swift -- "$@"
}
rm -rf "$out"
mkdir -p "$out/Sources"
bindgen "${libs[0]}" "$out/Sources" --swift-sources
bindgen "${libs[0]}" "$work/headers" --headers
bindgen "${libs[0]}" "$work/headers" --modulemap \
  --module-name undust_ffiFFI --modulemap-filename module.modulemap

xcodebuild -create-xcframework \
  -library "$work/libundust_ffi.a" -headers "$work/headers" \
  -output "$out/UndustFFI.xcframework"
echo "Generated $out"
