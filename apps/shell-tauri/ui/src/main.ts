import { mount } from "svelte";
import "./styles/base.css";
import "./styles/themes.css";
import "./styles/presets.css";
import { initTheme } from "./lib/theme.svelte";
import { initFeedback } from "./lib/feedback.svelte";
import App from "./App.svelte";

// 在 mount 前同步恢复上次选择的设计语言与动效开关（避免首帧闪默认主题）
initTheme();
// 交互反馈（清脆音效 + 振动）：恢复开关并安装全局点击捕获
initFeedback();

// 浏览器预览（dev / Pages 演示构建）：无 Tauri 时注入模拟后端。
// APK 生产构建两个开关皆为 false，本段整体 tree-shake，不会进包。
if (import.meta.env.DEV || import.meta.env.VITE_DEMO === "1") {
  void import("./lib/mock").then((m) => m.installMock());
}

const app = mount(App, { target: document.getElementById("app")! });

export default app;
