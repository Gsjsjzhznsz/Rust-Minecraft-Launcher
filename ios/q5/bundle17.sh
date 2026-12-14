#!/bin/bash
set -euo pipefail
root="${1:?missing app directory}/jres/jre17"
archive="$RUNNER_TEMP/jre17-ios-arm64-20260708-release.tar.xz"
curl -fsSL --retry 3 "https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/releases/download/runtime-assets/${archive##*/}" -o "$archive"
echo "cf1b841740e7aa3bc1d15f31dbd074d45571442a2c117e9540ffffc265005807  $archive" | shasum -a 256 -c -
mkdir -p "$root"
tar -xJf "$archive" -C "$root"
grep '^JAVA_VERSION="17\.' "$root/release"
test -s "$root/lib/modules"
test ! -e "$root/bin/javac"
test ! -d "$root/jmods"
for lib in lib/libjli.dylib lib/server/libjvm.dylib; do
  xcrun lipo "$root/$lib" -verify_arch arm64
  xcrun otool -L "$root/$lib"
done
# Prepare Mach-O files for IPA packaging. Device signing still happens at install.
find "$root" -type f -print0 | xargs -0 -P 4 -n 1 sh -c 'if file "$1" | grep -q Mach-O; then exec ldid -S "$1"; fi' _
