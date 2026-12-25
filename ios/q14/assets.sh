#!/bin/bash
set -euo pipefail
manifest="$PWD/ios/q14/mg.sha256"
dir="${RUNNER_TEMP:?}/quartz-assets"
mkdir -p "$dir"
cd "$dir"
if shasum -a 256 -c "$manifest" >/dev/null 2>&1; then exit 0; fi
# Only the two iOS frontend images are retained. Never cache an upstream IPA.
archive="$RUNNER_TEMP/prisma-mg.ipa"
trap 'rm -f "$archive"' EXIT
curl --connect-timeout 15 --max-time 240 --retry 2 -fsSL \
  https://github.com/Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher2/releases/download/v1.0.0/com.prisma-devs.prisma2-ios.ipa -o "$archive"
echo "28df48960751bbe2da43727e20ca167dda2513ca8f17301697bf0a74be14416d  $archive" | shasum -a 256 -c -
while read -r hash file; do
  unzip -p "$archive" "Payload/AngelAuraAmethyst.app/Frameworks/$file" > "$file"
done < "$manifest"
shasum -a 256 -c "$manifest"
