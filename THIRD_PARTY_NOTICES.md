# Third-Party Notices & External Runtime Components

Quartz Launcher itself is licensed under the **Apache License, Version 2.0** (see [`LICENSE`](./LICENSE)).

Starting from v0.2.109, all graphics renderers and game runtime native libraries (LWJGL3, SDL3, OpenAL Soft, FreeType, Shaderc, SPIRV-Cross, JREs, and platform renderers) are **not bundled in the main repository or default installers**; instead, they are downloaded on demand at runtime from external release packages (`runtime-assets`) or upstream repositories. Each external component remains subject to its own respective open-source license:

| Component | Purpose | License | Upstream |
|---|---|---|---|
| **LWJGL 3** | Java bindings for OpenGL / Vulkan / SDL3 / OpenAL | BSD-3-Clause | https://github.com/LWJGL/lwjgl3 |
| **SDL3** | Windowing and input backend (MC 26.3+) | zlib | https://github.com/libsdl-org/SDL |
| **OpenAL Soft** | Cross-platform 3D audio library | LGPL-2.0-or-later | https://github.com/kcat/openal-soft |
| **MoltenVK** | Vulkan-over-Metal translation layer | Apache-2.0 | https://github.com/KhronosGroup/MoltenVK |
| **MobileGL** | Desktop OpenGL to Vulkan/GLES renderer | LGPL-2.1 / Apache-2.0 | https://github.com/MobileGL-Dev |
| **MobileGlues** | GLSL to SPIR-V to Metal/GLES renderer | LGPL-2.1 | https://github.com/MobileGL-Dev/MobileGlues |
| **Mesa 3D (Zink / OSMesa / Turnip)** | OpenGL-over-Vulkan & Freedreno Turnip driver | MIT | https://gitlab.freedesktop.org/mesa/mesa |
| **MetalANGLE / TinyGL4ANGLE** | OpenGL ES to Metal translation | BSD-2-Clause / MIT | https://github.com/khanhduytran0/MetalANGLE |
| **GL4ES / NG-GL4ES** | OpenGL 1.x/2.x to GLES translation | MIT | https://github.com/ptitSeb/gl4es |
| **FreeType** | Font rasterization engine | FTL / GPL-2.0 | https://gitlab.freedesktop.org/freetype/freetype |
| **shaderc** | GLSL/HLSL to SPIR-V compiler | Apache-2.0 | https://github.com/google/shaderc |
| **SPIRV-Cross** | SPIR-V reflection and cross-compilation | Apache-2.0 | https://github.com/KhronosGroup/SPIRV-Cross |
| **OpenJDK / Azul Zulu JDK** | Java Runtime Environments (8 / 17 / 21 / 25) | GPL-2.0 with Classpath Exception | https://openjdk.org/ |
| **Caciocavallo** | Java 8 AWT headless/window toolkit compatibility | GPL-2.0 with Classpath Exception | https://github.com/PojavLauncherTeam/caciocavallo |
| **JNA** | Java Native Access (`libjnidispatch`) | Apache-2.0 / LGPL-2.1 | https://github.com/java-native-access/jna |
| **authlib-injector** | Third-party Yggdrasil authentication agent | AGPL-3.0 | https://github.com/yushijinhun/authlib-injector |
| **EasyTier** | P2P virtual LAN userspace core (iOS / Android / Desktop, statically linked) | LGPL-3.0 | https://github.com/EasyTier/EasyTier |
| **Tauri 2** | Cross-platform WebView application shell | Apache-2.0 / MIT | https://github.com/tauri-apps/tauri |
| **Svelte 5** | Reactive frontend UI framework | MIT | https://github.com/sveltejs/svelte |
| **skinview3d** | 3D Minecraft skin & cape WebGL viewer | MIT | https://github.com/bs-community/skinview3d |

### LGPL-3.0 Notice (EasyTier)

Quartz Launcher statically links the pure-Rust **EasyTier** (`v2.6.4`, licensed under **LGPL-3.0**) userspace networking core (`no_tun = true`, `smoltcp`) to provide cross-platform virtual LAN multiplayer without requiring root or VPN privileges. Full source code and build scripts for Quartz Launcher are published in this repository so users may rebuild and relink against modified versions of EasyTier in accordance with LGPL-3.0 Section 4.

If you believe any attribution or license notice is missing or inaccurate, please open an issue at https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/issues.

## Sunrise Engine Binary Distribution Notice

- **Wrapper Crates**: `crates/sunrise-embed` and `crates/sunrise-classic-embed` are licensed under **Apache-2.0**.
- **Upstream Engine Artifacts**: Pre-built binary releases that bundle upstream Sunrise engine artifacts remain subject to **PolyForm Shield 1.0.0 + Sunrise Additional Terms 1.0** (source-available / non-compete restrictions). Users building pure Apache-2.0 launcher binaries may omit Sunrise engine artifacts.
