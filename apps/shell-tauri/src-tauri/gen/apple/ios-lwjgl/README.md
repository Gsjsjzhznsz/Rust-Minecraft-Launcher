# iOS LWJGL pack（Prisma/Amethyst 同源）

来源：Prisma 7.0.0 beta1 iOS IPA（Action artifact 16241818570）内的
`Payload/AngelAuraAmethyst.app/libs/lwjgl-341/lwjgl.jar` 与
`Payload/AngelAuraAmethyst.app/Frameworks/`。

- `lwjgl-ios.jar`：Prisma 的 LWJGL 3.4.1 合并 jar（含 Amethyst iOS overlay）。
- `natives/26.2/*.dylib`：iOS arm64 Mach-O；不是 macOS/Linux 版本。
- 仅用于 Quartz iOS 本地构建；上游组件遵循各自许可证（LWJGL BSD-3、
  MobileGL/MoltenVK/ANGLE 等各自许可证），发布前需保留相应 NOTICE。
