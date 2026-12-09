/* 轻量 UI 语言层：中文为源语言，英文/越南文覆盖导航、按钮、设置与任务菜单。
   采用「文本节点 + placeholder/aria」翻译，避免把 28 个主题/旧页面全部重写成 t()
   调用；切换语言时整页 reload，保证 Svelte 重新渲染后仍按新语言翻译。 */

export type Lang = "zh" | "en" | "vi";
const KEY = "quartz.lang";

export const LANGS: { id: Lang; label: string }[] = [
  { id: "zh", label: "中文" },
  { id: "en", label: "English" },
  { id: "vi", label: "Tiếng Việt" },
];

export function getLang(): Lang {
  const raw = localStorage.getItem(KEY);
  return raw === "en" || raw === "vi" ? raw : "zh";
}

export function setLang(lang: Lang) {
  localStorage.setItem(KEY, lang);
  location.reload();
}

const en: Record<string, string> = {
  "主页": "Home", "版本": "Versions", "下载": "Downloads", "联机": "Multiplayer",
  "日志": "Logs", "设置": "Settings", "账户": "Accounts", "账号列表": "Accounts",
  "任务菜单": "Tasks", "任务": "Tasks", "文件管理器": "File manager", "游戏目录": "Game folder",
  "返回": "Back", "回到主页": "Home", "关闭": "Close", "取消": "Cancel", "保存": "Save",
  "删除": "Delete", "添加": "Add", "重试": "Retry", "安装": "Install",
  "启动": "Launch", "停止": "Stop", "继续": "Continue", "确认": "Confirm", "复制": "Copy",
  "复制路径": "Copy path", "打开路径": "Open path", "分享": "Share", "刷新": "Refresh",
  "暂无任务记录": "No tasks yet", "进行中": "In progress", "完成": "Done", "失败": "Failed",
  "准备中": "Preparing", "安装完成": "Install complete", "运行中": "Running",
  "下载 Minecraft": "Download Minecraft", "启动 Minecraft": "Launch Minecraft",
  "管理版本": "Manage versions", "下载游戏": "Download game", "安装新版本": "Install new version",
  "已安装": "Installed", "未安装": "Not installed", "暂无版本": "No versions",
  "启动游戏": "Launch game", "版本设置": "Version settings", "新建实例": "New instance",
  "实例名": "Instance name", "创建": "Create", "服务器卡片": "Server card",
  "快速联机": "Quick join", "添加新账号": "Add account", "暂无账号": "No account",
  "离线账号": "Offline account", "微软账号": "Microsoft account", "外置登录": "Authlib login",
  "微软登录": "Microsoft login", "添加离线账户": "Add offline account",
  "游戏名": "Username", "用户名": "Username", "切换": "Switch", "使用中": "In use",
  "下载任务": "Download task", "开始下载": "Start download", "下载源": "Download source",
  "自动": "Auto", "官方": "Official", "镜像": "Mirror", "语言": "Language",
  "外观": "Appearance", "图标颜色": "Icon color", "字体颜色": "Text color",
  "背景颜色": "Background color", "菜单栏颜色": "Menu bar color", "恢复默认": "Reset",
  "界面引擎": "UI engine", "游戏": "Game", "手柄": "Controller", "启动器": "Launcher",
  "Java 管理": "Java", "控制管理": "Controls", "关于": "About",
  "性能": "Performance", "下载与隔离": "Downloads & isolation", "启动参数": "Launch arguments",
  "游戏文件维护": "Game file maintenance", "下载源镜像": "Download mirrors", "存储": "Storage",
  "Java 运行时管理": "Java runtime", "控制布局管理": "Control layouts", "动画与显示": "Motion & display",
  "外观 · 设计语言": "Appearance · design language", "标准 .minecraft 目录结构": ".minecraft layout",
  "内存分配": "Memory", "下载线程": "Download threads", "版本隔离": "Version isolation",
  "额外 JVM 参数": "Extra JVM args", "内置 JRE": "Bundled JREs", "当前 JRE": "Current JRE",
  "可用空间": "Free space", "在文件 App 中打开目录": "Open folder in Files",
  "应用": "App", "开源许可": "License", "平台": "Platform",   "自动（最高 256 并发）": "Auto (up to 256 workers)", "自动（按 CPU 核数）": "Auto (CPU cores)",
  "已开启（各版本独立存档/模组/配置）": "On (per-version saves/mods/config)",
  "已关闭（共用 .minecraft）": "Off (shared .minecraft)",
  "开启隔离": "Enable isolation", "关闭隔离": "Disable isolation",
  "保存内存设置": "Save memory", "保存 JVM 参数": "Save JVM args", "修复资源文件": "Repair assets",
  "下载 Java": "Download Java", "下载运行时": "Download runtime", "下载渲染层": "Download renderer",
  "切换渲染器": "Switch renderer", "暂无源": "No source",
  "渲染层": "Renderer", "LWJGL 安卓包": "LWJGL Android package", "下载 LWJGL": "Download LWJGL",
  "多人联机": "Multiplayer", "局域网 / 服务器": "LAN / servers", "说明": "Notes",
  "渲染器": "Renderer", "渲染设置": "Renderer settings", "游戏设置": "Game settings", "手柄设置": "Controller settings", "启动器设置": "Launcher settings",
  "添加服务器地址": "Add server address", "添加服务器": "Add server", "点击复制地址": "Tap to copy",
  "快速加入": "Quick join", "服务器地址": "Server address", "地址": "Address",
  "日志查看": "Logs", "崩溃分析": "Crash analysis", "控制台": "Console", "清空": "Clear",
  "Rust MC": "Rust MC", "Rust MC · 本地原生引擎状态": "Rust MC · native engine",
  "引擎状态": "Engine status", "启动 Rust MC": "Launch Rust MC", "停止 Rust MC": "Stop Rust MC",
  "昵称": "Nickname", "种子": "Seed", "视距": "Render distance", "渲染后端": "Backend",
  "自动（引擎选择）": "Auto (engine)", "初始化中": "Initializing", "已停止": "Stopped", "错误": "Error",
  "中文": "中文", "语言 / Language": "Language", "跟随系统": "System", "浅色": "Light", "深色": "Dark",
  "磨砂玻璃": "Glass", "玻璃拟态": "Glassmorphism", "液态光学玻璃": "Liquid glass",
  "极光界面": "Aurora UI", "便当网格": "Bento grid", "经典预设": "Classic presets",
  "玻璃与光": "Glass & light", "产品语言": "Product language", "极简理性": "Minimal",
  "质感趣味": "Playful", "极客霓虹": "Geek neon",   "深色模式": "Dark mode", "动效已启用": "Motion on", "动效已减少": "Motion reduced",
  "体验反馈动效": "Try motion", "语言与外观": "Language & appearance",
  "搜索版本，如 1.20.4": "Search versions, e.g. 1.20.4", "搜索版本": "Search versions",
  "搜索模组、整合包、资源包": "Search mods, modpacks, resource packs", "按ID下载": "Download by ID",
  "收藏": "Favorites", "整合包": "Modpacks", "模组": "Mods", "资源包": "Resource packs",
  "光影包": "Shader packs", "存档": "Worlds", "全部": "All", "正式版": "Release",
  "快照": "Snapshot", "旧测试版": "Old beta", "旧经典版": "Old alpha",
  "版本清单加载中…": "Loading version manifest…", "没有匹配的版本": "No matching versions",
  "重试拉取": "Retry", "选择版本": "Select version", "开始安装": "Start install",
  "下载中": "Downloading", "安装中": "Installing", "启动中": "Launching",
  "输入服务器地址": "Enter server address", "输入实例名": "Enter instance name",
  "账号列表加载中…": "Loading accounts…", "添加账户": "Add account",
  "离线用户名": "Offline username", "进入启动器": "Enter launcher",
  "请先在账户页登录": "Please sign in on the Accounts page first",
  "请先在「账户」页登录": "Please sign in on the Accounts page first",
};

const vi: Record<string, string> = {
  "主页": "Trang chủ", "版本": "Phiên bản", "下载": "Tải xuống", "联机": "Nhiều người chơi",
  "日志": "Nhật ký", "设置": "Cài đặt", "账户": "Tài khoản", "账号列表": "Tài khoản",
  "任务菜单": "Tác vụ", "任务": "Tác vụ", "文件管理器": "Quản lý tệp", "游戏目录": "Thư mục game",
  "返回": "Quay lại", "回到主页": "Trang chủ", "关闭": "Đóng", "取消": "Hủy", "保存": "Lưu",
  "删除": "Xóa", "添加": "Thêm", "重试": "Thử lại", "安装": "Cài đặt",
  "启动": "Khởi chạy", "停止": "Dừng", "继续": "Tiếp tục", "确认": "Xác nhận", "复制": "Sao chép",
  "复制路径": "Sao chép đường dẫn", "打开路径": "Mở đường dẫn", "分享": "Chia sẻ", "刷新": "Làm mới",
  "暂无任务记录": "Chưa có tác vụ", "进行中": "Đang chạy", "完成": "Hoàn tất", "失败": "Thất bại",
  "准备中": "Đang chuẩn bị", "安装完成": "Cài đặt hoàn tất", "运行中": "Đang chạy",
  "下载 Minecraft": "Tải Minecraft", "启动 Minecraft": "Khởi chạy Minecraft",
  "管理版本": "Quản lý phiên bản", "下载游戏": "Tải game", "安装新版本": "Cài phiên bản mới",
  "已安装": "Đã cài", "未安装": "Chưa cài", "暂无版本": "Chưa có phiên bản",
  "启动游戏": "Khởi chạy game", "版本设置": "Cài đặt phiên bản", "新建实例": "Tạo instance",
  "实例名": "Tên instance", "创建": "Tạo", "服务器卡片": "Thẻ máy chủ",
  "快速联机": "Vào nhanh", "添加新账号": "Thêm tài khoản", "暂无账号": "Chưa có tài khoản",
  "离线账号": "Tài khoản offline", "微软账号": "Tài khoản Microsoft", "外置登录": "Đăng nhập Authlib",
  "微软登录": "Đăng nhập Microsoft", "添加离线账户": "Thêm tài khoản offline",
  "游戏名": "Tên người chơi", "用户名": "Tên người dùng", "切换": "Chuyển", "使用中": "Đang dùng",
  "下载任务": "Tác vụ tải", "开始下载": "Bắt đầu tải", "下载源": "Nguồn tải",
  "自动": "Tự động", "官方": "Chính thức", "镜像": "Gương", "语言": "Ngôn ngữ",
  "外观": "Giao diện", "图标颜色": "Màu biểu tượng", "字体颜色": "Màu chữ",
  "背景颜色": "Màu nền", "菜单栏颜色": "Màu thanh menu", "恢复默认": "Đặt lại",
  "界面引擎": "Bộ giao diện", "游戏": "Game", "手柄": "Tay cầm", "启动器": "Trình khởi chạy",
  "Java 管理": "Java", "控制管理": "Điều khiển", "关于": "Giới thiệu",
  "性能": "Hiệu năng", "下载与隔离": "Tải & cách ly", "启动参数": "Tham số khởi chạy",
  "游戏文件维护": "Bảo trì tệp game", "下载源镜像": "Nguồn tải", "存储": "Lưu trữ",
  "Java 运行时管理": "Java runtime", "控制布局管理": "Bố cục điều khiển", "动画与显示": "Chuyển động & hiển thị",
  "外观 · 设计语言": "Giao diện · ngôn ngữ thiết kế", "标准 .minecraft 目录结构": "Cấu trúc .minecraft",
  "内存分配": "Bộ nhớ", "下载线程": "Luồng tải", "版本隔离": "Cách ly phiên bản",
  "额外 JVM 参数": "Tham số JVM", "内置 JRE": "JRE tích hợp", "当前 JRE": "JRE hiện tại",
  "可用空间": "Dung lượng trống", "在文件 App 中打开目录": "Mở thư mục trong Tệp",
  "应用": "Ứng dụng", "开源许可": "Giấy phép", "平台": "Nền tảng",   "自动（最高 256 并发）": "Tự động (tối đa 256 luồng)", "自动（按 CPU 核数）": "Tự động (theo CPU)",
  "已开启（各版本独立存档/模组/配置）": "Bật (lưu/mod/config riêng)",
  "已关闭（共用 .minecraft）": "Tắt (dùng chung .minecraft)",
  "开启隔离": "Bật cách ly", "关闭隔离": "Tắt cách ly",
  "保存内存设置": "Lưu bộ nhớ", "保存 JVM 参数": "Lưu tham số JVM", "修复资源文件": "Sửa tài nguyên",
  "下载 Java": "Tải Java", "下载运行时": "Tải runtime", "下载渲染层": "Tải renderer",
  "切换渲染器": "Đổi renderer", "暂无源": "Không có nguồn",
  "渲染层": "Renderer", "LWJGL 安卓包": "Gói LWJGL Android", "下载 LWJGL": "Tải LWJGL",
  "多人联机": "Nhiều người chơi", "局域网 / 服务器": "LAN / máy chủ", "说明": "Ghi chú",
  "渲染器": "Renderer", "渲染设置": "Cài đặt renderer", "游戏设置": "Cài đặt game", "手柄设置": "Cài đặt tay cầm", "启动器设置": "Cài đặt trình khởi chạy",
  "添加服务器地址": "Thêm địa chỉ máy chủ", "添加服务器": "Thêm máy chủ", "点击复制地址": "Nhấn để sao chép",
  "快速加入": "Vào nhanh", "服务器地址": "Địa chỉ máy chủ", "地址": "Địa chỉ",
  "日志查看": "Nhật ký", "崩溃分析": "Phân tích sự cố", "控制台": "Bảng điều khiển", "清空": "Xóa",
  "Rust MC": "Rust MC", "Rust MC · 本地原生引擎状态": "Rust MC · engine gốc",
  "引擎状态": "Trạng thái engine", "启动 Rust MC": "Khởi chạy Rust MC", "停止 Rust MC": "Dừng Rust MC",
  "昵称": "Biệt danh", "种子": "Seed", "视距": "Tầm nhìn", "渲染后端": "Backend",
  "自动（引擎选择）": "Tự động (engine)", "初始化中": "Đang khởi tạo", "已停止": "Đã dừng", "错误": "Lỗi",
  "中文": "中文", "语言 / Language": "Ngôn ngữ", "跟随系统": "Theo hệ thống", "浅色": "Sáng", "深色": "Tối",
  "磨砂玻璃": "Kính mờ", "玻璃拟态": "Kính mờ", "液态光学玻璃": "Kính lỏng",
  "极光界面": "Giao diện cực quang", "便当网格": "Lưới bento", "经典预设": "Mặc định cổ điển",
  "玻璃与光": "Kính & ánh sáng", "产品语言": "Ngôn ngữ sản phẩm", "极简理性": "Tối giản",
  "质感趣味": "Vui nhộn", "极客霓虹": "Neon geek",   "深色模式": "Chế độ tối", "动效已启用": "Bật chuyển động", "动效已减少": "Giảm chuyển động",
  "体验反馈动效": "Thử chuyển động", "语言与外观": "Ngôn ngữ & giao diện",
  "搜索版本，如 1.20.4": "Tìm phiên bản, vd 1.20.4", "搜索版本": "Tìm phiên bản",
  "搜索模组、整合包、资源包": "Tìm mod, modpack, resource pack", "按ID下载": "Tải theo ID",
  "收藏": "Yêu thích", "整合包": "Modpack", "模组": "Mod", "资源包": "Resource pack",
  "光影包": "Shader pack", "存档": "Thế giới", "全部": "Tất cả", "正式版": "Bản phát hành",
  "快照": "Snapshot", "旧测试版": "Beta cũ", "旧经典版": "Alpha cũ",
  "版本清单加载中…": "Đang tải danh sách phiên bản…", "没有匹配的版本": "Không có phiên bản phù hợp",
  "重试拉取": "Thử lại", "选择版本": "Chọn phiên bản", "开始安装": "Bắt đầu cài",
  "下载中": "Đang tải", "安装中": "Đang cài", "启动中": "Đang khởi chạy",
  "输入服务器地址": "Nhập địa chỉ máy chủ", "输入实例名": "Nhập tên instance",
  "账号列表加载中…": "Đang tải tài khoản…", "添加账户": "Thêm tài khoản",
  "离线用户名": "Tên người dùng offline", "进入启动器": "Vào trình khởi chạy",
  "请先在账户页登录": "Vui lòng đăng nhập ở trang Tài khoản trước",
  "请先在「账户」页登录": "Vui lòng đăng nhập ở trang Tài khoản trước",
};

const patterns: { re: RegExp; en: string; vi: string }[] = [
  { re: /^(\d+) 进行中$/, en: "$1 in progress", vi: "$1 đang chạy" },
  { re: /^(\d+) 线程$/, en: "$1 threads", vi: "$1 luồng" },
  { re: /^(\d+) 个任务$/, en: "$1 tasks", vi: "$1 tác vụ" },
  { re: /^下载 Minecraft (.+)$/, en: "Download Minecraft $1", vi: "Tải Minecraft $1" },
  { re: /^启动 Minecraft (.+)$/, en: "Launch Minecraft $1", vi: "Khởi chạy Minecraft $1" },
  { re: /^安装 (.+)（MC (.+)）$/, en: "Install $1 (MC $2)", vi: "Cài $1 (MC $2)" },
  { re: /^修复资源 (.+)$/, en: "Repair assets $1", vi: "Sửa tài nguyên $1" },
  { re: /^Java (\d+) 运行时$/, en: "Java $1 runtime", vi: "Java $1 runtime" },
  { re: /^渲染层 (.+)$/, en: "Renderer $1", vi: "Renderer $1" },
  { re: /^已复制[：:]\s*(.*)$/, en: "Copied: $1", vi: "Đã sao chép: $1" },
  { re: /^已切换[到為]\s*(.*)$/, en: "Switched to $1", vi: "Đã chuyển sang $1" },
  { re: /^已添加账号\s*(.*)$/, en: "Account added: $1", vi: "Đã thêm tài khoản: $1" },
  { re: /^已删除\s*(.*)$/, en: "Deleted $1", vi: "Đã xóa $1" },
  { re: /^下载完成$/, en: "Download complete", vi: "Tải hoàn tất" },
  { re: /^下载失败$/, en: "Download failed", vi: "Tải thất bại" },
];

function translateString(raw: string, lang: Lang): string {
  if (lang === "zh") return raw;
  const lead = raw.match(/^\s*/)?.[0] ?? "";
  const trail = raw.match(/\s*$/)?.[0] ?? "";
  const key = raw.trim();
  if (!key) return raw;
  const table = lang === "en" ? en : vi;
  if (table[key]) return lead + table[key] + trail;
  for (const p of patterns) {
    if (p.re.test(key)) return lead + key.replace(p.re, lang === "en" ? p.en : p.vi) + trail;
  }
  return raw;
}

function shouldSkip(el: Element | null): boolean {
  if (!el) return false;
  return ["SCRIPT", "STYLE", "TEXTAREA", "CODE", "PRE"].includes(el.tagName) ||
    !!el.closest("[data-no-i18n]");
}

export function installI18n() {
  const lang = getLang();
  document.documentElement.lang = lang === "zh" ? "zh-CN" : lang;
  if (lang === "zh") return;

  const walk = (root: Node) => {
    if (root.nodeType === Node.TEXT_NODE) {
      const t = root as Text;
      if (shouldSkip(t.parentElement)) return;
      const next = translateString(t.nodeValue ?? "", lang);
      if (next !== t.nodeValue) t.nodeValue = next;
      return;
    }
    if (!(root instanceof Element) && !(root instanceof Document)) return;
    const el = root as Element;
    if (shouldSkip(el)) return;
    for (const attr of ["placeholder", "title", "aria-label"]) {
      const v = el.getAttribute(attr);
      if (v) {
        const next = translateString(v, lang);
        if (next !== v) el.setAttribute(attr, next);
      }
    }
    const walker = document.createTreeWalker(el, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT);
    let node: Node | null = walker.currentNode;
    while (node) {
      if (node.nodeType === Node.TEXT_NODE) {
        const t = node as Text;
        if (!shouldSkip(t.parentElement)) {
          const next = translateString(t.nodeValue ?? "", lang);
          if (next !== t.nodeValue) t.nodeValue = next;
        }
      } else if (node instanceof Element) {
        for (const attr of ["placeholder", "title", "aria-label"]) {
          const v = node.getAttribute(attr);
          if (v) {
            const next = translateString(v, lang);
            if (next !== v) node.setAttribute(attr, next);
          }
        }
      }
      node = walker.nextNode();
    }
  };

  walk(document.body);
  const observer = new MutationObserver((mutations) => {
    for (const m of mutations) {
      if (m.type === "characterData" && m.target.nodeType === Node.TEXT_NODE) {
        const t = m.target as Text;
        if (!shouldSkip(t.parentElement)) {
          const next = translateString(t.nodeValue ?? "", lang);
          if (next !== t.nodeValue) t.nodeValue = next;
        }
      } else if (m.type === "childList") {
        m.addedNodes.forEach((n) => walk(n));
      } else if (m.type === "attributes" && m.target instanceof Element) {
        const v = m.target.getAttribute(m.attributeName ?? "");
        if (v) {
          const next = translateString(v, lang);
          if (next !== v) m.target.setAttribute(m.attributeName!, next);
        }
      }
    }
  });
  observer.observe(document.body, {
    childList: true, subtree: true, characterData: true,
    attributes: true, attributeFilter: ["placeholder", "title", "aria-label"],
  });
}
