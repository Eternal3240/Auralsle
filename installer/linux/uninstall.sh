#!/usr/bin/env bash
set -euo pipefail

pkill -x AuraIsle 2>/dev/null || true
rm -f "$HOME/.local/bin/AuraIsle"
rm -f "$HOME/.local/share/applications/auraisle.desktop"
rm -f "$HOME/.config/autostart/auraisle.desktop"
rm -f "$HOME/.local/share/icons/hicolor/256x256/apps/auraisle.png"

command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$HOME/.local/share/applications" || true
echo "灵屿 AuraIsle 已卸载（用户配置保留在 ~/.config/AuraIsle）。"
