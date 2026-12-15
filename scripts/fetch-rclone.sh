#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
target="$root/src-tauri/binaries/rclone-aarch64-apple-darwin"
archive="rclone-v1.76.1-osx-arm64"
sha256="f8a11796fca19cf93e8f2ea9975c63ce976b48975af3f3ccf734441479eac292"

if [[ -s "$target" && "${1:-}" != --force ]]; then
  echo "rclone already exists at $target. Use --force to re-download."
  exit 0
fi

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
cd "$tmp"
curl -fL "https://downloads.rclone.org/v1.76.1/$archive.zip" -o "$archive.zip"
printf '%s  %s\n' "$sha256" "$archive.zip" | shasum -a 256 -c -
unzip -q "$archive.zip" "$archive/rclone"
mkdir -p "$(dirname "$target")"
cp "$archive/rclone" "$target"
chmod +x "$target"
"$target" version | sed -n '1,3p'
