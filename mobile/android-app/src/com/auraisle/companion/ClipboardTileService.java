package com.auraisle.companion;

import android.content.ClipData;
import android.content.ClipboardManager;
import android.os.Handler;
import android.os.Looper;
import android.service.quicksettings.Tile;
import android.service.quicksettings.TileService;
import android.widget.Toast;

public class ClipboardTileService extends TileService {
    @Override
    public void onClick() {
        super.onClick();
        AuraClient.init(this);
        final Prefs prefs = new Prefs(this);
        final Handler main = new Handler(Looper.getMainLooper());
        if (!prefs.hasConnection()) {
            Toast.makeText(this, "请先配对灵屿电脑", Toast.LENGTH_SHORT).show();
            return;
        }
        final ClipboardManager cm = (ClipboardManager) getSystemService(CLIPBOARD_SERVICE);
        String localTxt = "";
        if (cm != null && cm.hasPrimaryClip() && cm.getPrimaryClip() != null && cm.getPrimaryClip().getItemCount() > 0) {
            CharSequence cs = cm.getPrimaryClip().getItemAt(0).coerceToText(this);
            if (cs != null) localTxt = cs.toString();
        }
        final String payload = localTxt;
        new Thread(() -> {
            if (!payload.isEmpty()) {
                boolean ok = AuraClient.postClipboardText(prefs, payload);
                main.post(() -> Toast.makeText(getApplicationContext(), ok ? "已推送手机剪贴板 ✓" : "推送失败，请检查局域网", Toast.LENGTH_SHORT).show());
                return;
            }
            if (PrivilegeManager.pushClipboardViaPrivilege(prefs)) {
                main.post(() -> Toast.makeText(getApplicationContext(), "已通过 Root/Shizuku 推送剪贴板 ✓", Toast.LENGTH_SHORT).show());
                return;
            }
            String remote = AuraClient.getClipboardText(prefs);
            if (!remote.isEmpty()) {
                if (!PrivilegeManager.writeClipboardPrivileged(remote) && cm != null) {
                    cm.setPrimaryClip(ClipData.newPlainText("AuraIsle", remote));
                }
                main.post(() -> Toast.makeText(getApplicationContext(), "已从电脑拉取剪贴板 ✓", Toast.LENGTH_SHORT).show());
            } else {
                main.post(() -> Toast.makeText(getApplicationContext(), "剪贴板为空或连接失败", Toast.LENGTH_SHORT).show());
            }
        }).start();
        Tile t = getQsTile();
        if (t != null) {
            t.setState(Tile.STATE_ACTIVE);
            t.updateTile();
        }
    }
}
