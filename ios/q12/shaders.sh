#!/bin/bash
set -euo pipefail
# Use the released glslang build with its matching shims, not the obsolete
# shaderc implementation in the upstream source tree.
src=$(cd "$(dirname "$0")" && pwd)
cache="${RUNNER_TEMP:?}/quartz-lwjgl/shaders"
mkdir -p "$cache"
cd "$cache"
if ! shasum -a 256 -c "$src/shaders.sha256" >/dev/null 2>&1; then
  ipa="$RUNNER_TEMP/prisma-shaders.ipa"
  trap 'rm -f "$ipa"' EXIT
  curl --retry 3 --max-time 240 -fsSL https://github.com/Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher2/releases/download/v1.0.0/com.prisma-devs.prisma2-ios.ipa -o "$ipa"
  echo "28df48960751bbe2da43727e20ca167dda2513ca8f17301697bf0a74be14416d  $ipa" | shasum -a 256 -c -
  while read -r hash file; do
    unzip -p "$ipa" "Payload/AngelAuraAmethyst.app/Frameworks/$file" > "$file"
  done < "$src/shaders.sha256"
fi
shasum -a 256 -c "$src/shaders.sha256"
