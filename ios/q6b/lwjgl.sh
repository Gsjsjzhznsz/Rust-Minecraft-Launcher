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
schedule_fetch net/java/dev/jna/jna/5.13.0/jna-5.13.0.jar jna-5.13.0.jar 66d4f819a062a51a1d5627bffc23fac55d1677f0e0a1feba144aabdd670a64bb https://repo.maven.apache.org/maven2
schedule_fetch net/java/dev/jna/jna-platform/5.13.0/jna-platform-5.13.0.jar jna-platform-5.13.0.jar 474d7b88f6e97009b6ec1d98c3024dd95c23187c65dabfbc35331bcac3d173dd https://repo.maven.apache.org/maven2
schedule_fetch Natives/resources/Frameworks/libjnidispatch.dylib libjnidispatch.dylib b8b877ddd332a737e5b30ea4a7c8ec09828dc4ba6ba720c04ec94c4684728d6c https://raw.githubusercontent.com/herbrine8403/Amethyst-iOS-MyRemastered/b977e62b5cbecbe324296bc7db842fa30be8d1a3
schedule_fetch SDL3-devel-3.4.0-mingw.tar.gz sdl-headers.tar.gz 991cb59e28328a3e4598515e181011e5041f5111bae0ec83cca7eedfd25a1f86 https://www.libsdl.org/release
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
# Vanilla 26.2: keep LWJGL 3.4.1 Java modules and matching iOS JNI binaries isolated.
schedule_fetch org/lwjgl/lwjgl-freetype/3.4.1-mojang-2.15.0.3/lwjgl-freetype-3.4.1-mojang-2.15.0.3.jar lwjgl-freetype-341.jar a58281f0c3513615b0a5dbfc573a62aa2a29f9c66cdd8753e71c6d4f6281d773 https://libraries.minecraft.net
schedule_fetch org/lwjgl/lwjgl-sdl/3.4.1/lwjgl-sdl-3.4.1.jar lwjgl-sdl-341.jar 36a9db8a3feb0a04591f7b780c15305bb17cefca1a7c2a851c210d28d92680f6 https://repo.maven.apache.org/maven2
schedule_fetch org/lwjgl/lwjgl/3.4.1/lwjgl-3.4.1-natives-macos.jar host-callback.jar b658a7cebfc978552cf773a7016b0d97c66223febccff672091d1d7afe7b9ea2 https://libraries.minecraft.net
schedule_fetch org/lwjgl/lwjgl-glfw/3.4.1/lwjgl-glfw-3.4.1.jar lwjgl-glfw-341.jar c2d93964f0a8b2a846708c7fb1b0a095e7d79dce8ea4c543969ffef508027190 https://libraries.minecraft.net
schedule_fetch org/lwjgl/lwjgl-jemalloc/3.4.1/lwjgl-jemalloc-3.4.1.jar lwjgl-jemalloc-341.jar 184866f4dcb444666e9062f690c389d69e4a62dd7fd9e2bb13ab7bdf3d03bd1e https://libraries.minecraft.net
schedule_fetch org/lwjgl/lwjgl-openal/3.4.1/lwjgl-openal-3.4.1.jar lwjgl-openal-341.jar 824a68b6f22220feb45cdaf06ebd5496b96e38c50e2588fc3ea0e819f910cf28 https://libraries.minecraft.net
schedule_fetch org/lwjgl/lwjgl-opengl/3.4.1/lwjgl-opengl-3.4.1.jar lwjgl-opengl-341.jar a76b8fd9ff7428ae5e0f01b8f91a4e44debba87285048e965757742093418702 https://libraries.minecraft.net
schedule_fetch org/lwjgl/lwjgl-shaderc/3.4.1/lwjgl-shaderc-3.4.1.jar lwjgl-shaderc-341.jar 72293c0d58aa07205f67233efed3769111e8312c73bd8e1f4c13a44ab255f27f https://libraries.minecraft.net
schedule_fetch org/lwjgl/lwjgl-spvc/3.4.1/lwjgl-spvc-3.4.1.jar lwjgl-spvc-341.jar 3c453700ea383d6f9ad736ed1d268d45b716d5acf27e9cc4f8c15c8fca1c421c https://libraries.minecraft.net
schedule_fetch org/lwjgl/lwjgl-stb/3.4.1/lwjgl-stb-3.4.1.jar lwjgl-stb-341.jar 3d77b0a242b8a52788934356560191db910ed242ab23c521d55f030b4e867970 https://libraries.minecraft.net
schedule_fetch org/lwjgl/lwjgl-tinyfd/3.4.1/lwjgl-tinyfd-3.4.1.jar lwjgl-tinyfd-341.jar 3ffad01103b6cbc8c12c7156691fd87a96f063600a5ff5c9087d321c6736963a https://libraries.minecraft.net
schedule_fetch org/lwjgl/lwjgl-vma/3.4.1/lwjgl-vma-3.4.1.jar lwjgl-vma-341.jar d6a9677b5d487c97b874c18cb9c726197e9a8773f6a1c031ea9f5950b8c0b3c2 https://libraries.minecraft.net
schedule_fetch org/lwjgl/lwjgl-vulkan/3.4.1/lwjgl-vulkan-3.4.1.jar lwjgl-vulkan-341.jar 7f39be7c1e7b14b47d18ec5e23dd25240d2e41c090393524615d760203bf14a6 https://libraries.minecraft.net
schedule_fetch org/lwjgl/lwjgl/3.4.1/lwjgl-3.4.1-unsafe.jar lwjgl-341.jar 28b8dd3421e11e90d4d93dd3b7c9261aeda2d67645324bee0194e175f6963de2 https://libraries.minecraft.net
schedule_fetch Natives/resources/Frameworks/liblwjgl.dylib liblwjgl341.dylib 2cc8f20bc357d1415b594557c9d82ea4f99b83460a84b2686bb21af9b6403240 https://raw.githubusercontent.com/Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher2/151f522214d29173514179d1ff1075bec935e6e3
schedule_fetch Natives/resources/Frameworks/liblwjgl_stb.dylib liblwjgl_stb341.dylib 4fdf43399f8f2215fef68d4f51fa3939760f296fd49b1d849ec81d7de6a861cb https://raw.githubusercontent.com/Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher2/151f522214d29173514179d1ff1075bec935e6e3
if (( ${#pids[@]} )); then
  for pid in "${pids[@]}"; do wait "$pid"; done
fi
# Only the portable public C headers are used. No desktop binaries.
tar -xzf sdl-headers.tar.gz --strip-components 3 SDL3-3.4.0/x86_64-w64-mingw32/include/SDL3
