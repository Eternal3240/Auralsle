package com.auraisle.companion;

import android.app.PendingIntent;
import android.appwidget.AppWidgetManager;
import android.appwidget.AppWidgetProvider;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.widget.RemoteViews;
import android.widget.Toast;

import org.json.JSONObject;

import java.util.Locale;

/** 桌面小组件：展示电脑状态与正在播放音乐，支持一键播放暂停、推剪贴板与刷新。 */
public class AuraStatusWidgetProvider extends AppWidgetProvider {
    public static final String ACTION_PLAY_PAUSE = "com.auraisle.companion.WIDGET_PLAY_PAUSE";
    public static final String ACTION_PUSH_CLIP = "com.auraisle.companion.WIDGET_PUSH_CLIP";
    public static final String ACTION_REFRESH = "com.auraisle.companion.WIDGET_REFRESH";

    @Override
    public void onUpdate(Context context, AppWidgetManager mgr, int[] appWidgetIds) {
        AuraClient.init(context);
        for (int id : appWidgetIds) {
            renderOne(context, mgr, id, true);
        }
        refreshAsync(context.getApplicationContext());
    }

    @Override
    public void onReceive(Context context, Intent intent) {
        super.onReceive(context, intent);
        if (intent == null || intent.getAction() == null) return;
        AuraClient.init(context);
        String act = intent.getAction();
        final Prefs prefs = new Prefs(context);
        if (ACTION_PLAY_PAUSE.equals(act)) {
            if (prefs.hasConnection()) {
                new Thread(() -> AuraClient.postMedia(prefs, "play_pause")).start();
            } else {
                Toast.makeText(context, "请先配对灵屿电脑", Toast.LENGTH_SHORT).show();
            }
        } else if (ACTION_PUSH_CLIP.equals(act)) {
            if (prefs.hasConnection()) {
                new Thread(() -> {
                    String txt = PrivilegeManager.readClipboardPrivileged();
                    if ((txt == null || txt.isEmpty())) {
                        try {
                            ClipboardManager cm = (ClipboardManager) context.getSystemService(Context.CLIPBOARD_SERVICE);
                            if (cm != null && cm.hasPrimaryClip() && cm.getPrimaryClip() != null && cm.getPrimaryClip().getItemCount() > 0) {
                                CharSequence cs = cm.getPrimaryClip().getItemAt(0).coerceToText(context);
                                if (cs != null) txt = cs.toString();
                            }
                        } catch (Throwable ignored) {}
                    }
                    if (txt != null && !txt.isEmpty()) AuraClient.postClipboardText(prefs, txt);
                }).start();
                Toast.makeText(context, "正在推送剪贴板…", Toast.LENGTH_SHORT).show();
            }
        } else if (ACTION_REFRESH.equals(act)) {
            refreshAsync(context.getApplicationContext());
        }
    }

    public static void updateAll(Context ctx) {
        try {
            AppWidgetManager mgr = AppWidgetManager.getInstance(ctx);
            int[] ids = mgr.getAppWidgetIds(new ComponentName(ctx, AuraStatusWidgetProvider.class));
            if (ids != null && ids.length > 0) {
                for (int id : ids) renderOne(ctx, mgr, id, true);
            }
            AuraMusicWidgetProvider.updateAll(ctx);
        } catch (Throwable ignored) {}
    }

    private static void refreshAsync(final Context ctx) {
        final Prefs prefs = new Prefs(ctx);
        if (!prefs.hasConnection()) return;
        new Thread(() -> {
            try {
                JSONObject rm = AuraClient.fetchRemoteStatus(prefs);
                prefs.setCachedTelemetryJson(rm.toString());
                AppWidgetManager mgr = AppWidgetManager.getInstance(ctx);
                int[] ids = mgr.getAppWidgetIds(new ComponentName(ctx, AuraStatusWidgetProvider.class));
                if (ids != null) {
                    for (int id : ids) renderOne(ctx, mgr, id, true);
                }
            } catch (Throwable ignored) {
                AppWidgetManager mgr = AppWidgetManager.getInstance(ctx);
                int[] ids = mgr.getAppWidgetIds(new ComponentName(ctx, AuraStatusWidgetProvider.class));
                if (ids != null) {
                    for (int id : ids) renderOne(ctx, mgr, id, false);
                }
            }
        }, "aura-widget-refresh").start();
    }

    private static void renderOne(Context ctx, AppWidgetManager mgr, int appWidgetId, boolean online) {
        Prefs prefs = new Prefs(ctx);
        RemoteViews rv = new RemoteViews(ctx.getPackageName(), R.layout.widget_aura_status);
        String name = prefs.getPcName();
        String metrics = "CPU —  ·  内存 —  ·  电量 —";
        String media = prefs.hasConnection() ? "点击刷新获取最新状态" : "点击打开灵屿互联配对";

        String cached = prefs.getCachedTelemetryJson();
        if (!cached.isEmpty()) {
            try {
                JSONObject rm = new JSONObject(cached);
                String dn = rm.optString("device_name", "").trim();
                if (!dn.isEmpty()) name = dn;
                String cpu = rm.isNull("cpu_pct") ? "—" : String.format(Locale.US, "%.0f%%", rm.optDouble("cpu_pct"));
                String tmp = rm.isNull("cpu_temp") ? "" : String.format(Locale.US, " %.0f°C", rm.optDouble("cpu_temp"));
                String ram = rm.isNull("ram_pct") ? "—" : String.format(Locale.US, "%.0f%%", rm.optDouble("ram_pct"));
                String bat = rm.isNull("battery_pct") ? "AC" : (rm.optInt("battery_pct") + "%");
                metrics = "CPU " + cpu + tmp + " · 内存 " + ram + " · 电量 " + bat;
                String mt = rm.optString("media_title", "").trim();
                if (!mt.isEmpty()) {
                    media = (rm.optBoolean("media_playing") ? "▶ " : "⏸ ") + mt;
                } else {
                    media = online ? "当前无播放媒体" : "上次缓存状态";
                }
            } catch (Throwable ignored) {}
        }

        rv.setTextViewText(R.id.w_pc_name, name);
        rv.setTextViewText(R.id.w_status_dot, prefs.hasConnection() ? (online ? "● 在线" : "○ 离线") : "○ 未配对");
        rv.setTextColor(R.id.w_status_dot, prefs.hasConnection() && online ? 0xFF34D399 : 0xFF94A3B8);
        rv.setTextViewText(R.id.w_metrics, metrics);
        rv.setTextViewText(R.id.w_media, media);

        PendingIntent openApp = PendingIntent.getActivity(
                ctx, 10, new Intent(ctx, MainActivity.class),
                PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT
        );
        rv.setOnClickPendingIntent(R.id.w_root, openApp);
        rv.setOnClickPendingIntent(R.id.w_btn_play, widgetBroadcast(ctx, 11, ACTION_PLAY_PAUSE));
        rv.setOnClickPendingIntent(R.id.w_btn_clip, widgetBroadcast(ctx, 12, ACTION_PUSH_CLIP));
        rv.setOnClickPendingIntent(R.id.w_btn_refresh, widgetBroadcast(ctx, 13, ACTION_REFRESH));

        mgr.updateAppWidget(appWidgetId, rv);
    }

    private static PendingIntent widgetBroadcast(Context ctx, int reqCode, String action) {
        Intent i = new Intent(ctx, AuraStatusWidgetProvider.class).setAction(action);
        return PendingIntent.getBroadcast(ctx, reqCode, i, PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
    }
}
