import { readFileSync } from "node:fs";
import { defineConfig } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";

/* 真实版本号注入（__APP_VERSION__）：与 src-tauri/tauri.conf.json 同源，
   演示页版本角标随构建同步（v0.2.33 前演示角标写死 v0.2.8，iPad/网页预览
   无法分辨新旧构建——2026-11-29 用户反馈根因之一）。 */
const APP_VERSION: string = JSON.parse(
  readFileSync(new URL("../src-tauri/tauri.conf.json", import.meta.url), "utf-8"),
).version;

export default defineConfig({
  plugins: [svelte()],
  clearScreen: false,
  server: {
    port: 5173,
    strictPort: true,
    // 真机 dev（tauri ios dev --host）：CLI 会把 devUrl 的 localhost 换成
    // 网络地址并向子进程注入 TAURI_DEV_HOST（tauri-cli mobile/mod.rs
    // use_network_address_for_dev_url）。dev server 必须绑同一地址，否则
    // 真机报「Failed to request http://localhost:5173/」（localhost 在
    // 设备上解析为设备自身）。桌面 dev 不受影响（env 未设时仍为 localhost）。
    host: process.env.TAURI_DEV_HOST || false,
    hmr: process.env.TAURI_DEV_HOST
      ? { protocol: "ws", host: process.env.TAURI_DEV_HOST, port: 5174 }
      : undefined,
    watch: {
      ignored: ["**/src-tauri/**"],
    },
  },
  // Pages 演示构建用：VITE_BASE=/Rust-Minecraft-Launcher/demo/ VITE_DEMO=1 npm run build:demo
  base: process.env.VITE_BASE || "/",
  define: {
    __APP_VERSION__: JSON.stringify(APP_VERSION),
  },
  build: {
    target: "es2021",
    outDir: process.env.VITE_OUT_DIR || "dist",
    rollupOptions: {
      output: {
        manualChunks(id) {
          if (id.includes("vendor/skinview3d")) return "skinview3d";
        },
      },
    },
  },
});
