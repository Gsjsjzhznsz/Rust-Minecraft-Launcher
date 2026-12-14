#!/bin/bash
set -euo pipefail
repo="$(pwd)"
dir="${RUNNER_TEMP:?}/quartz-assets"
mkdir -p "$dir"
cd "$dir"
fetch() {
  local url="$1" file="$2" digest="$3" attempt rc=0
  mkdir -p "$(dirname "$file")"
  if [[ -s "$file" ]] && echo "$digest  $file" | shasum -a 256 -c -; then return 0; fi
  for attempt in 1 2 3 4; do
    echo "Fetch $file ($attempt/4)"
    if curl --connect-timeout 15 --max-time 180 -fsSL "$url" -o "$file.part"; then
      if echo "$digest  $file.part" | shasum -a 256 -c -; then
        mv "$file.part" "$file"
        return 0
      fi
      rc=1
    else
      rc=$?
    fi
    echo "::warning::Fetch $file failed (status $rc)"
    if [[ $attempt -lt 4 ]]; then sleep $((attempt*3)); fi
  done
  echo "::error::Failed to fetch or verify $file"
  return "$rc"
}
archive=jre17-ios-arm64-20260708-release.tar.xz
fetch "https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/releases/download/runtime-assets/$archive" "$archive" cf1b841740e7aa3bc1d15f31dbd074d45571442a2c117e9540ffffc265005807
base=https://raw.githubusercontent.com/AngelAuraMC/Amethyst-iOS/f98c4133c72d39e06ceac42b57cc4477c52105fc/Natives/resources/Frameworks
while read -r digest path; do
  fetch "$base/$path" "$path" "$digest"
done < "$repo/ios/q2/angle.sha256"
shasum -a 256 -c "$repo/ios/q2/angle.sha256"
