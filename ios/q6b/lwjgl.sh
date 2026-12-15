#!/bin/bash
set -euo pipefail
base=https://raw.githubusercontent.com/AngelAuraMC/Amethyst-iOS/f98c4133c72d39e06ceac42b57cc4477c52105fc
cd "$RUNNER_TEMP"
fetch() {
  curl -fsSL --retry 3 "$base/$1" -o "$2"
  echo "$3  $2" | shasum -a 256 -c -
}
fetch JavaApp/src/launcher/net/kdt/pojavlaunch/PojavClassLoader.java PojavClassLoader.java 97d299b80c40c420d85f6e7f724e9a2b1100811a441daaaca6e06a13ad802128
fetch JavaApp/libs/lwjgl/lwjgl.jar lwjgl.jar 9cce29844cb81adaee40a0e4b590d366f9014a88e6605c9cc503c881add636c9
fetch Natives/resources/Frameworks/liblwjgl.dylib liblwjgl.dylib e75a256e691a0da3837c271ed6a5fd29115ff3339c46c2856196b5e4313439e5
fetch LICENSE Amethyst-LICENSE.txt 525f91adf41b2ea18a5ba4000c34937ea6de77cfdedf0621184e16777a8db6e9
fetch JavaApp/libs/lwjgl/lwjgl-glfw.jar lwjgl-glfw.jar 5bc51b99ce40e2d1a7d28715a15044b3165e11cdc8996b1f76a007bbf4cd046c
fetch JavaApp/libs/lwjgl/lwjgl-opengl.jar lwjgl-opengl.jar cc7659d18fff6cda2a635454e5f9549a9bdac2070d84f7a3d80473e3f1db6b7d
fetch Natives/resources/Frameworks/liblwjgl_opengl.dylib liblwjgl_opengl.dylib 0fd536a2d84cbcf9784cc678e9c8fc03c75726625e7ae86c88359f1380655a01
fetch Natives/resources/UniversalJIT26.js UniversalJIT26.js 1a95cbed641cd8502ce32ba0f5c70458dbff7d1075dc36667a917d7ebf7a00a1
fetch Natives/resources/UniversalJIT26Extension.js UniversalJIT26Extension.js 650d66c8e185e9608ecb5aa4b9686613ccee5f4d0dbc58438f06ed4595f1905e
