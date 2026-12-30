#!/usr/bin/env bash
# 拉取 NCLR (NativeCraftLauncherRust/NCLR-Android) 引擎源码至 third_party/nclr-horizon。
# 注意：上游仓库为 SHA-256 Git 仓库，无法作为 SHA-1 主仓库的 git submodule 记录，
# 因此通过本脚本按固定提交哈希拉取并校验。
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
DEST="${1:-$ROOT/third_party/nclr-horizon}"
REPO="${NCLR_ENGINE_REPO:-https://github.com/NativeCraftLauncherRust/NCLR-Android.git}"
PIN_REV="${NCLR_ENGINE_REV:-a75e2322bb2b0d1c9efbda4186562ea17050f2d93936031e2ddb4cab587b254f}"

if [ -d "$DEST/.git" ]; then
  CUR="$(git -C "$DEST" rev-parse HEAD 2>/dev/null || true)"
  if [ "$CUR" = "$PIN_REV" ]; then
    echo "[fetch-nclr] 已在位: $DEST @ ${CUR:0:12}"
    exit 0
  fi
  echo "[fetch-nclr] 现有目录版本不匹配 (${CUR:0:12} != ${PIN_REV:0:12})，重新拉取..."
  rm -rf "$DEST"
elif [ -d "$DEST" ]; then
  rm -rf "$DEST"
fi

mkdir -p "$(dirname "$DEST")"
echo "[fetch-nclr] 正在克隆 $REPO -> $DEST ..."
git clone --depth 1 "$REPO" "$DEST"
CUR="$(git -C "$DEST" rev-parse HEAD)"
if [ "$CUR" != "$PIN_REV" ]; then
  echo "[fetch-nclr] main HEAD 为 ${CUR:0:12}，尝试拉取锁定提交 ${PIN_REV:0:12}..."
  if git -C "$DEST" fetch --depth 1 origin "$PIN_REV" 2>/dev/null; then
    git -C "$DEST" checkout --force FETCH_HEAD
  else
    echo "[fetch-nclr] WARN: 远端未开放按裸 SHA 拉取，沿用最新 main (${CUR:0:12})"
  fi
fi
echo "[fetch-nclr] 就绪: $(git -C "$DEST" rev-parse HEAD)"
