package com.auraisle.companion;

import android.os.Handler;
import android.os.Looper;
import android.service.quicksettings.Tile;
import android.service.quicksettings.TileService;
import android.widget.Toast;

/** 快捷设置磁贴：一键熄灭已信任电脑屏幕。 */
public class ScreenOffTileService extends TileService {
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
        new Thread(() -> {
            boolean ok = AuraClient.postPower(prefs, "hangup_toggle");
            main.post(() -> Toast.makeText(
                    getApplicationContext(),
                    ok ? "已切换电脑纯黑息屏（不锁屏·任务不停）" : "操作被拒绝（请先在 App 申请信任设备）",
                    Toast.LENGTH_SHORT
            ).show());
        }).start();
        Tile t = getQsTile();
        if (t != null) {
            t.setState(Tile.STATE_INACTIVE);
            t.updateTile();
        }
    }
}
