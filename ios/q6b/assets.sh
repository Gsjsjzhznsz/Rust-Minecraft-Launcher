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
base=https://raw.githubusercontent.com/AngelAuraMC/Amethyst-iOS/f98c4133c72d39e06ceac42b57cc4477c52105fc/Natives/resources/Frameworks
jobs=()
for manifest in "$repo/ios/q2/angle.sha256" "$repo/ios/q13/zink.sha256"; do
  if [[ "$manifest" == */zink.sha256 ]]; then
    base=https://raw.githubusercontent.com/Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher2/151f522214d29173514179d1ff1075bec935e6e3/Natives/resources/Frameworks
  fi
  while read -r digest path; do
    fetch "$base/$path" "$path" "$digest" &
    jobs+=("$!")
  done < "$manifest"
done
rc=0
for pid in "${jobs[@]}"; do wait "$pid" || rc=1; done
exit "$rc"
