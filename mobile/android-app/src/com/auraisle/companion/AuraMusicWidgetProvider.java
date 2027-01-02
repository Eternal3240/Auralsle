package com.auraisle.companion;

import android.app.PendingIntent;
import android.appwidget.AppWidgetManager;
import android.appwidget.AppWidgetProvider;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.widget.RemoteViews;

import org.json.JSONObject;

/** 灵屿音乐与实时歌词小组件（无白边、无阴影）。 */
public class AuraMusicWidgetProvider extends AppWidgetProvider {
    public static final String ACTION_PREV = "com.auraisle.companion.WIDGET_MUSIC_PREV";
    public static final String ACTION_TOGGLE = "com.auraisle.companion.WIDGET_MUSIC_TOGGLE";
    public static final String ACTION_NEXT = "com.auraisle.companion.WIDGET_MUSIC_NEXT";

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
        if (ACTION_PREV.equals(act)) {
            new Thread(() -> AuraClient.postMedia(prefs, "prev")).start();
        } else if (ACTION_TOGGLE.equals(act)) {
            new Thread(() -> AuraClient.postMedia(prefs, "play_pause")).start();
        } else if (ACTION_NEXT.equals(act)) {
            new Thread(() -> AuraClient.postMedia(prefs, "next")).start();
        }
    }

    public static void updateAll(Context ctx) {
        try {
            AppWidgetManager mgr = AppWidgetManager.getInstance(ctx);
            int[] ids = mgr.getAppWidgetIds(new ComponentName(ctx, AuraMusicWidgetProvider.class));
            if (ids != null) {
                for (int id : ids) renderOne(ctx, mgr, id);
            }
        } catch (Throwable ignored) {}
    }

    private static void renderOne(Context ctx, AppWidgetManager mgr, int appWidgetId) {
        Prefs prefs = new Prefs(ctx);
        RemoteViews rv = new RemoteViews(ctx.getPackageName(), R.layout.widget_aura_music);
        String title = "当前无播放媒体";
        String lyric = "打开灵屿音乐后实时同步歌词";
        boolean playing = false;
        String cached = prefs.getCachedTelemetryJson();
        if (!cached.isEmpty()) {
            try {
                JSONObject rm = new JSONObject(cached);
                String t = rm.optString("media_title", "").trim();
                String ar = rm.optString("media_artist", "").trim();
                String ly = rm.optString("media_lyric", "").trim();
                playing = rm.optBoolean("media_playing", false);
                if (!t.isEmpty()) {
                    title = ar.isEmpty() ? t : (t + " · " + ar);
                    lyric = ly.isEmpty() ? (playing ? "♪ 正在播放" : "已暂停") : ly;
                }
            } catch (Throwable ignored) {}
        }
        rv.setTextViewText(R.id.wm_title, title);
        rv.setTextViewText(R.id.wm_lyric, lyric);
        rv.setTextViewText(R.id.wm_toggle, playing ? "⏸" : "▶");

        PendingIntent openApp = PendingIntent.getActivity(
                ctx, 20, new Intent(ctx, DeskDisplayActivity.class),
                PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
        rv.setOnClickPendingIntent(R.id.wm_root, openApp);
        rv.setOnClickPendingIntent(R.id.wm_prev, bcast(ctx, 21, ACTION_PREV));
        rv.setOnClickPendingIntent(R.id.wm_toggle, bcast(ctx, 22, ACTION_TOGGLE));
        rv.setOnClickPendingIntent(R.id.wm_next, bcast(ctx, 23, ACTION_NEXT));
        mgr.updateAppWidget(appWidgetId, rv);
    }

    private static PendingIntent bcast(Context ctx, int req, String act) {
        Intent i = new Intent(ctx, AuraMusicWidgetProvider.class).setAction(act);
        return PendingIntent.getBroadcast(ctx, req, i, PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
    }
}
