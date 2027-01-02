package com.auraisle.companion;

import android.app.PendingIntent;
import android.appwidget.AppWidgetManager;
import android.appwidget.AppWidgetProvider;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.Intent;
import android.widget.RemoteViews;
import android.widget.Toast;

/** 灵屿快捷操作条小组件：锁屏 / 静音 / 推剪贴板 / 拍照秒贴。 */
public class AuraQuickActionsWidgetProvider extends AppWidgetProvider {
    public static final String ACTION_LOCK = "com.auraisle.companion.WIDGET_QUICK_LOCK";
    public static final String ACTION_MUTE = "com.auraisle.companion.WIDGET_QUICK_MUTE";
    public static final String ACTION_CLIP = "com.auraisle.companion.WIDGET_QUICK_CLIP";

    @Override
    public void onUpdate(Context ctx, AppWidgetManager mgr, int[] ids) {
        AuraClient.init(ctx);
        for (int id : ids) renderOne(ctx, mgr, id);
    }

    @Override
    public void onReceive(Context ctx, Intent intent) {
        super.onReceive(ctx, intent);
        if (intent == null || intent.getAction() == null) return;
        AuraClient.init(ctx);
        final Prefs prefs = new Prefs(ctx);
        if (!prefs.hasConnection()) return;
        String act = intent.getAction();
        if (ACTION_LOCK.equals(act)) {
            new Thread(() -> AuraClient.postPower(prefs, "lock")).start();
            Toast.makeText(ctx, "已发送锁屏指令", Toast.LENGTH_SHORT).show();
        } else if (ACTION_MUTE.equals(act)) {
            new Thread(() -> AuraClient.postRemoteKey(prefs, "vol_mute")).start();
        } else if (ACTION_CLIP.equals(act)) {
            new Thread(() -> {
                String txt = PrivilegeManager.readClipboardPrivileged();
                if (txt == null || txt.isEmpty()) {
                    try {
                        ClipboardManager cm = (ClipboardManager) ctx.getSystemService(Context.CLIPBOARD_SERVICE);
                        if (cm != null && cm.hasPrimaryClip() && cm.getPrimaryClip() != null && cm.getPrimaryClip().getItemCount() > 0) {
                            CharSequence cs = cm.getPrimaryClip().getItemAt(0).coerceToText(ctx);
                            if (cs != null) txt = cs.toString();
                        }
                    } catch (Throwable ignored) {}
                }
                if (txt != null && !txt.isEmpty()) AuraClient.postClipboardText(prefs, txt);
            }).start();
            Toast.makeText(ctx, "正在推送剪贴板…", Toast.LENGTH_SHORT).show();
        }
    }

    private static void renderOne(Context ctx, AppWidgetManager mgr, int id) {
        RemoteViews rv = new RemoteViews(ctx.getPackageName(), R.layout.widget_aura_quick);
        rv.setOnClickPendingIntent(R.id.wq_lock, bcast(ctx, 31, ACTION_LOCK));
        rv.setOnClickPendingIntent(R.id.wq_mute, bcast(ctx, 32, ACTION_MUTE));
        rv.setOnClickPendingIntent(R.id.wq_clip, bcast(ctx, 33, ACTION_CLIP));
        PendingIntent camPi = PendingIntent.getActivity(
                ctx, 34, new Intent(ctx, CameraSnapActivity.class),
                PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
        rv.setOnClickPendingIntent(R.id.wq_cam, camPi);
        mgr.updateAppWidget(id, rv);
    }

    private static PendingIntent bcast(Context ctx, int req, String act) {
        Intent i = new Intent(ctx, AuraQuickActionsWidgetProvider.class).setAction(act);
        return PendingIntent.getBroadcast(ctx, req, i, PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
    }
}
