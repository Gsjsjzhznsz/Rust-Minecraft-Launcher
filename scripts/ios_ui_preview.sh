#!/usr/bin/env bash
# scripts/ios_ui_preview.sh — Quartz iOS 模拟器 UI 渲染冒烟（预览 harness）
#
# 参考 Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher2 的 ui-smoke.yml +
# scripts/ui_fluent_smoke.sh 模式（编译 → 模拟器安装启动 → 渲染截图 →
# artifact 上传，无任何 release 步骤）。
#
# 与 Prisma 的差异：Prisma 是 Objective-C 自绘 harness（桩 VC 逐页冷启动）；
# Quartz 是 Tauri 2 WebView 应用 —— 预览对象就是真 app 本体
# （Release-iphonesimulator 产品，custom-protocol 在编译期内嵌 ui/dist），
# 冷启动即渲染启动器 UI，无需逐页注入参数。
#
# 用法:
#   scripts/ios_ui_preview.sh            # 自动探测 xcodebuild sim 产品目录
#   scripts/ios_ui_preview.sh /path/App.app
#
# 产物（build/ios-preview/）:
#   quartz-ui-light-12s.png / quartz-ui-dark-15s.png / quartz-ui-light-35s.png
#     —— 启动后 12s 浅色 / 切深色 15s / 回浅色 35s 三连渲染截图
#   console.log      —— simctl launch --console-pty 捕获的应用 stdout/stderr
#   simlog.log       —— log show 崩溃/启动取证（quartz 谓词过滤）
#
# 红线：仅测试验证，不产生任何 release（Prisma 同款红线）。
# 依赖：macOS + Xcode（含 iPhone 模拟器 runtime）。非 macOS 直接退出。

set -uo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$ROOT/build/ios-preview"
BUNDLE_ID="com.quartz.launcher"
FAIL=0
mkdir -p "$OUT"

if [[ "$(uname -s)" != "Darwin" ]]; then
  echo "✗ ios_ui_preview.sh 仅支持 macOS（需要 Xcode / iOS 模拟器）"
  exit 2
fi

# ---- 定位 .app（缺省探测 xcodebuild 产物）----
APP="${1:-}"
if [[ -z "$APP" ]]; then
  PROD="$ROOT/apps/shell-tauri/src-tauri/gen/apple/build/Build/Products/Release-iphonesimulator"
  if [[ ! -d "$PROD" ]]; then
    echo "✗ 未找到 Release-iphonesimulator 产品目录: $PROD"
    ls "$ROOT/apps/shell-tauri/src-tauri/gen/apple/build/Build/Products/" 2>/dev/null || true
    exit 1
  fi
  APP="$(find "$PROD" -type d -name '*.app' | head -1)"
fi
if [[ -z "$APP" || ! -d "$APP" ]]; then
  echo "✗ 未找到 .app 产物"
  exit 1
fi
echo "APP=$APP"
plutil -p "$APP/Info.plist" 2>/dev/null | grep -E 'CFBundleIdentifier|CFBundleShortVersion|UIApplicationSupportsMultipleScenes|QuartzSceneDelegate' || true

# ---- 选机（Prisma 判例同款三级回落：已 booted → iPhone Max → 任意 iPhone）----
device="$(xcrun simctl list devices booted 2>/dev/null | grep -oE '[0-9A-F-]{36}' | head -1 || true)"
if [[ -z "$device" ]]; then
  device="$(xcrun simctl list devices available 2>/dev/null | grep 'iPhone' | grep 'Max' | grep -oE '[0-9A-F-]{36}' | head -1 || true)"
fi
if [[ -z "$device" ]]; then
  device="$(xcrun simctl list devices available 2>/dev/null | grep 'iPhone' | grep -oE '[0-9A-F-]{36}' | head -1 || true)"
fi
if [[ -z "$device" ]]; then
  echo "✗ 无可用 iPhone 模拟器，可用 runtime/设备如下："
  xcrun simctl list runtimes available 2>/dev/null | head -8 || true
  xcrun simctl list devices available 2>/dev/null | head -20 || true
  exit 1
fi
echo "SIM=$device"
xcrun simctl list devices available 2>/dev/null | grep -B2 "$device" | head -4 || true

# ---- 干净安装（卸旧 → 装）----
xcrun simctl boot "$device" 2>/dev/null || true
xcrun simctl bootstatus "$device" -b
xcrun simctl terminate "$device" "$BUNDLE_ID" 2>/dev/null || true
xcrun simctl uninstall "$device" "$BUNDLE_ID" 2>/dev/null || true
if ! xcrun simctl install "$device" "$APP"; then
  echo "✗ 模拟器安装失败"
  exit 1
fi
echo "✓ 已安装 $BUNDLE_ID"

# ---- 冷启动 + console 捕获（--console-pty 后台落文件，不阻塞截图主流程）----
xcrun simctl launch --console-pty "$device" "$BUNDLE_ID" > "$OUT/console.log" 2>&1 &
CONSOLE_PID=$!
echo "launched (console pid=$CONSOLE_PID)，等待 WebView 渲染…"
sleep 12
xcrun simctl io "$device" screenshot "$OUT/quartz-ui-light-12s.png" >/dev/null 2>&1 \
  || echo "⚠ 12s 截图失败"

# Prisma 同款浅/深两态
xcrun simctl ui "$device" appearance dark >/dev/null 2>&1 || true
sleep 3
xcrun simctl io "$device" screenshot "$OUT/quartz-ui-dark-15s.png" >/dev/null 2>&1 \
  || echo "⚠ 深色截图失败"
xcrun simctl ui "$device" appearance light >/dev/null 2>&1 || true
sleep 20
xcrun simctl io "$device" screenshot "$OUT/quartz-ui-light-35s.png" >/dev/null 2>&1 \
  || echo "⚠ 35s 截图失败"

# ---- 进程存活哨兵（Prisma r11 判例：宿主级 pgrep 优先，launchctl 兜底）----
if pgrep -f "Quartz Launcher.app" >/dev/null 2>&1 \
   || xcrun simctl spawn "$device" launchctl list 2>/dev/null | grep -qi quartz; then
  echo "✓ app 进程存活（渲染中）"
else
  echo "✗ app 进程消失（启动即崩溃？）——取证见 simlog.log / console.log"
  FAIL=1
fi

# ---- 崩溃/启动取证 ----
xcrun simctl spawn "$device" log show --last 4m --style compact \
  --predicate 'processImagePath CONTAINS[c] "quartz" OR eventMessage CONTAINS[c] "quartz"' \
  > "$OUT/simlog.log" 2>&1 || true
grep -aiE "exit|kill|crash|terminat|launch|bootstrapp|runningboard|tauri|webview" \
  "$OUT/simlog.log" 2>/dev/null | head -30 || true

kill "$CONSOLE_PID" 2>/dev/null || true
xcrun simctl terminate "$device" "$BUNDLE_ID" 2>/dev/null || true

# ---- iPadOS 多任务/多窗口冒烟（验证 UIApplicationSceneManifest + UISceneDelegate 在 iPad 上正常启动渲染）----
ipad_device="$(xcrun simctl list devices available 2>/dev/null | grep -i 'iPad' | grep -oE '[0-9A-F-]{36}' | head -1 || true)"
if [[ -n "$ipad_device" ]]; then
  echo "IPAD_SIM=$ipad_device"
  xcrun simctl boot "$ipad_device" 2>/dev/null || true
  xcrun simctl bootstatus "$ipad_device" -b
  xcrun simctl terminate "$ipad_device" "$BUNDLE_ID" 2>/dev/null || true
  xcrun simctl uninstall "$ipad_device" "$BUNDLE_ID" 2>/dev/null || true
  if xcrun simctl install "$ipad_device" "$APP"; then
    xcrun simctl launch --console-pty "$ipad_device" "$BUNDLE_ID" > "$OUT/ipad-console.log" 2>&1 &
    IPAD_CONSOLE_PID=$!
    sleep 12
    xcrun simctl io "$ipad_device" screenshot "$OUT/quartz-ipad-ui-12s.png" >/dev/null 2>&1 || echo "⚠ iPad 12s 截图失败"
    sleep 23
    xcrun simctl io "$ipad_device" screenshot "$OUT/quartz-ipad-ui-35s.png" >/dev/null 2>&1 || echo "⚠ iPad 35s 截图失败"
    if pgrep -f "AngelAuraAmethyst" >/dev/null 2>&1        || xcrun simctl spawn "$ipad_device" launchctl list 2>/dev/null | grep -qi quartz; then
      echo "✓ iPadOS app 进程存活（Multi-Scene 启动正常）"
    else
      echo "✗ iPadOS app 进程消失（SceneDelegate 兼容异常？）"
      FAIL=1
    fi
    kill "$IPAD_CONSOLE_PID" 2>/dev/null || true
    xcrun simctl terminate "$ipad_device" "$BUNDLE_ID" 2>/dev/null || true
  else
    echo "⚠ iPad 模拟器安装失败"
  fi
else
  echo "⚠ 未找到可用 iPad 模拟器，跳过 iPadOS 冒烟"
fi

echo "== 预览产物 =="
ls -la "$OUT" || true
if [[ "$FAIL" -ne 0 ]]; then
  exit 1
fi
echo "✓ 模拟器 UI 预览完成（截图 ×3 + 日志）"
