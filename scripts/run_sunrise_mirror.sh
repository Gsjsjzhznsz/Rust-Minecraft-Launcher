#!/usr/bin/env bash
# Sunrise 引擎桌面镜像运行测试执行器：
# ① Xvfb 虚拟 X11 + lavapipe 软件 Vulkan（VK_DRIVER_FILES 本地 ICD 注入）
# ② cargo run examples/mirror（feature mirror-test）驱动 sunrise_game::main_embedded 全链
# ③ 状态/日志/退出码落 /tmp/sunrise-mirror/
# 用法：bash scripts/run_sunrise_mirror.sh [run_secs]
set -u
SECS="${1:-12}"
BASE=/tmp/sunrise-mirror
mkdir -p "$BASE/home" "$BASE/game"

export RUSTUP_HOME=/home/z/my-project/.rustup
export CARGO_HOME=/home/z/my-project/.cargo
export PATH="/home/z/my-project/.cargo/bin:$PATH"
export VK_DRIVER_FILES=/tmp/mesa/usr/share/vulkan/icd.d/lvp_icd.json
export LD_LIBRARY_PATH=/tmp/mesa/usr/lib/x86_64-linux-gnu:${LD_LIBRARY_PATH:-}
export VK_LOADER_DEBUG=  # 静默
export GALLIUM_DRIVER=llvmpipe

# Xvfb
pkill Xvfb 2>/dev/null || true
rm -f /tmp/.X99-lock
Xvfb :99 -screen 0 1280x800x24 -nolisten tcp > "$BASE/xvfb.log" 2>&1 &
XVFB_PID=$!
sleep 1.5
export DISPLAY=:99

echo "=== 环境 ==="
echo "DISPLAY=$DISPLAY VK_DRIVER_FILES=$VK_DRIVER_FILES"
ls /tmp/mesa/usr/share/vulkan/icd.d/lvp_icd.json >/dev/null && echo "lavapipe ICD 在位"

cd /home/z/my-project/crates/sunrise-embed
RES=/tmp/sunrise-prepared/root/.local/sunrise-client/26.3
if [ ! -f "$RES/sunrise-resources.json" ]; then
  echo "缺资源包：$RES/sunrise-resources.json（先跑 scripts/fetch_sunrise_prepared.py）"
  exit 1
fi

timeout 240 cargo run --quiet --features mirror-test --example mirror -- \
  "$RES" "$BASE/home" "$BASE/game" "$SECS" "$BASE/engine-status.json" \
  > "$BASE/mirror.log" 2>&1
RC=$?
echo "=== mirror 退出码 $RC ==="
echo "--- 状态 json ---"
cat "$BASE/engine-status.json" 2>/dev/null; echo
echo "--- 日志尾部 ---"
tail -40 "$BASE/mirror.log"
kill $XVFB_PID 2>/dev/null || true
exit $RC
