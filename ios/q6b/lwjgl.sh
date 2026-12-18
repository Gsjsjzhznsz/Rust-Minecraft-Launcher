#!/bin/bash
set -euo pipefail
base=https://raw.githubusercontent.com/AngelAuraMC/Amethyst-iOS/f98c4133c72d39e06ceac42b57cc4477c52105fc
cd "$RUNNER_TEMP"
mkdir -p quartz-lwjgl
fetch() {
  local dest="quartz-lwjgl/$2"
  if ! [[ -s "$dest" ]] || ! echo "$3  $dest" | shasum -a 256 -c - >/dev/null; then
    curl -fsSL --retry 3 "${4:-$base}/$1" -o "$dest.part"
    echo "$3  $dest.part" | shasum -a 256 -c -
    mv "$dest.part" "$dest"
  fi
  # The GLFW jar is patched later. Never mutate the cached upstream copy.
  cp "$dest" "$2"
}
pids=()
schedule_fetch() {
  fetch "$@" &
  pids+=("$!")
  if (( ${#pids[@]} == 5 )); then
    for pid in "${pids[@]}"; do wait "$pid"; done
    pids=()
  fi
}
schedule_fetch Natives/resources/Frameworks/libSDL3.dylib libSDL3.dylib 5f4558880be44b70f2c7e4402cc504374ac04a6b1a30044cbd1f5a48ab4c9bce https://raw.githubusercontent.com/Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher2/151f522214d29173514179d1ff1075bec935e6e3
schedule_fetch JavaApp/src/launcher/net/kdt/pojavlaunch/PojavClassLoader.java PojavClassLoader.java 97d299b80c40c420d85f6e7f724e9a2b1100811a441daaaca6e06a13ad802128
schedule_fetch JavaApp/libs/lwjgl/lwjgl.jar lwjgl.jar 9cce29844cb81adaee40a0e4b590d366f9014a88e6605c9cc503c881add636c9
schedule_fetch Natives/resources/Frameworks/liblwjgl.dylib liblwjgl.dylib e75a256e691a0da3837c271ed6a5fd29115ff3339c46c2856196b5e4313439e5
schedule_fetch LICENSE Amethyst-LICENSE.txt 525f91adf41b2ea18a5ba4000c34937ea6de77cfdedf0621184e16777a8db6e9
schedule_fetch JavaApp/libs/lwjgl/lwjgl-glfw.jar lwjgl-glfw.jar 5bc51b99ce40e2d1a7d28715a15044b3165e11cdc8996b1f76a007bbf4cd046c
schedule_fetch JavaApp/libs/lwjgl/lwjgl-opengl.jar lwjgl-opengl.jar cc7659d18fff6cda2a635454e5f9549a9bdac2070d84f7a3d80473e3f1db6b7d
schedule_fetch Natives/resources/Frameworks/liblwjgl_opengl.dylib liblwjgl_opengl.dylib 0fd536a2d84cbcf9784cc678e9c8fc03c75726625e7ae86c88359f1380655a01
schedule_fetch Natives/resources/UniversalJIT26.js UniversalJIT26.js 1a95cbed641cd8502ce32ba0f5c70458dbff7d1075dc36667a917d7ebf7a00a1
schedule_fetch Natives/resources/UniversalJIT26Extension.js UniversalJIT26Extension.js 650d66c8e185e9608ecb5aa4b9686613ccee5f4d0dbc58438f06ed4595f1905e
schedule_fetch JavaApp/libs/lwjgl/lwjgl-freetype.jar lwjgl-freetype.jar 1374cee64ceafb3210808e8de5c222024f0b267fecc0ce431643710c34287918
schedule_fetch Natives/resources/Frameworks/libfreetype.dylib libfreetype.dylib b751c0ef410848fa20ddfe0ea6d2a86fbee5f664623f1ea44771a4d61f63ae61
schedule_fetch JavaApp/libs/lwjgl/lwjgl-openal.jar lwjgl-openal.jar 3e8a3727f011470906e953f1f1857d8c07243cdb92fb57fdde01a6d3dfe51c1d
schedule_fetch JavaApp/libs/lwjgl/lwjgl-stb.jar lwjgl-stb.jar 59287bc2c6b398819c410b436c754ac342c6ca86f86d3cd9171528ce39ef68b2
schedule_fetch JavaApp/libs/lwjgl/lwjgl-tinyfd.jar lwjgl-tinyfd.jar 2a1ddbc5725950741a3bcc20561ce0ee15b0a0291aace3a334cb08c4942dad19
schedule_fetch Natives/resources/Frameworks/libopenal.dylib libopenal.dylib bbb2ae66e1e8bb05d6ba7e5253abbeafd8b65d195b066ebba8ea28db0530416a
schedule_fetch Natives/resources/Frameworks/liblwjgl_stb.dylib liblwjgl_stb.dylib 7b23e0aa6ff3a1d8091a0b40aa77b5b50c3955d479c9d6566881d2cb7f34f59c
schedule_fetch Natives/resources/Frameworks/liblwjgl_tinyfd.dylib liblwjgl_tinyfd.dylib c1efe5739e6ef17b85bf75f63dfb3c0ff44a1eebedd6ca8a4f523b500b0747ff
if (( ${#pids[@]} )); then
  for pid in "${pids[@]}"; do wait "$pid"; done
fi
