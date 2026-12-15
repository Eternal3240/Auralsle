#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
BIN_SRC="${1:-$SCRIPT_DIR/AuraIsle}"
if [[ ! -f "$BIN_SRC" ]]; then
  BIN_SRC="$SCRIPT_DIR/../../target/release/AuraIsle"
fi
if [[ ! -f "$BIN_SRC" ]]; then
  echo "找不到 AuraIsle 可执行文件，请先编译：cargo build --release --no-default-features --features sdk-js" >&2
  exit 1
fi

INSTALL_BIN="$HOME/.local/bin"
INSTALL_APP="$HOME/.local/share/applications"
INSTALL_ICON="$HOME/.local/share/icons/hicolor/256x256/apps"
INSTALL_AUTOSTART="$HOME/.config/autostart"

mkdir -p "$INSTALL_BIN" "$INSTALL_APP" "$INSTALL_ICON"
install -m 755 "$BIN_SRC" "$INSTALL_BIN/AuraIsle"

if [[ -f "$SCRIPT_DIR/auraisle.png" ]]; then
  install -m 644 "$SCRIPT_DIR/auraisle.png" "$INSTALL_ICON/auraisle.png"
elif [[ -f "$SCRIPT_DIR/../../assets/auralsle.png" ]]; then
  install -m 644 "$SCRIPT_DIR/../../assets/auralsle.png" "$INSTALL_ICON/auraisle.png"
fi

sed "s|^Exec=.*|Exec=$INSTALL_BIN/AuraIsle|" "$SCRIPT_DIR/auraisle.desktop" > "$INSTALL_APP/auraisle.desktop"
chmod 644 "$INSTALL_APP/auraisle.desktop"

if [[ "${ENABLE_AUTOSTART:-0}" == "1" ]]; then
  mkdir -p "$INSTALL_AUTOSTART"
  cp "$INSTALL_APP/auraisle.desktop" "$INSTALL_AUTOSTART/auraisle.desktop"
fi

command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$INSTALL_APP" || true
echo "灵屿 AuraIsle 已安装到 $INSTALL_BIN/AuraIsle"
echo "可选推荐依赖（媒体/剪贴板）：playerctl、wl-clipboard（Wayland）或 xclip（X11）"
