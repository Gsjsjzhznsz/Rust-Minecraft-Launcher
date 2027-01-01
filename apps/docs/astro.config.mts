import { defineConfig } from "astro/config";
import starlight from "@astrojs/starlight";
import md3Theme from "starlight-theme-md3";

export default defineConfig({
  // GitHub Pages 项目站点：https://gsjsjzhznsz.github.io/Rust-Minecraft-Launcher/
  // UI 在线演示部署在 <base>/demo/（由 .github/workflows/pages.yml 自动重建）
  site: "https://gsjsjzhznsz.github.io",
  base: "/Rust-Minecraft-Launcher",
  output: "static",
  integrations: [
    starlight({
      title: "Quartz Launcher",
      description:
        "Apache-2.0 开源 · Rust 核心 + Tauri 2 + Svelte 5 跨端 Minecraft: Java Edition 启动器。全外置按需渲染器与运行库、MetalFX / FSR 3.1 超分与帧生成、完整键鼠手柄支持。",
      locales: {
        root: { label: "简体中文", lang: "zh-CN" },
      },
      head: [
        {
          tag: "script",
          attrs: {},
          content:
            "window.StarlightThemeProvider = window.StarlightThemeProvider ?? { updatePickers() {}, fetchPreferredTheme() {} };",
        },
      ],
      logo: { src: "./src/assets/icon.svg" },
      social: [
        {
          icon: "github",
          label: "GitHub",
          href: "https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher",
        },
      ],
      plugins: [
        md3Theme({
          seed: "#3ddc97",
          variant: "tonalSpot",
          density: "compact",
          shape: "medium",
          contrast: "standard",
          tonalSurface: true,
          motion: true,
        }),
      ],
      sidebar: [
        {
          label: "开始使用",
          items: [
            { label: "安装与 JIT 指南", link: "/guides/install/" },
            { label: "快速上手", link: "/guides/quickstart/" },
            { label: "账号与外置登录", link: "/guides/account/" },
          ],
        },
        {
          label: "核心功能与调优",
          items: [
            { label: "渲染器与外置运行库", link: "/guides/renderers/" },
            { label: "超分、帧生成与外设", link: "/guides/upscaling-and-peripherals/" },
            { label: "实例与整合包（.mrpack）", link: "/guides/instances/" },
          ],
        },
        {
          label: "技术参考与许可",
          items: [
            { label: "架构设计", link: "/reference/architecture/" },
            { label: "外部资源与许可证（Apache-2.0）", link: "/reference/licenses/" },
            { label: "UI 实时更新（ui-pack）", link: "/reference/uipack/" },
            { label: "网页演示版", link: "/reference/demo/" },
            { label: "路线图", link: "/reference/roadmap/" },
            { label: "常见问题", link: "/reference/faq/" },
          ],
        },
        {
          label: "社区与支持",
          items: [
            { label: "联系我们与捐赠支持", link: "/community/" },
          ],
        },
      ],
    }),
  ],
});
