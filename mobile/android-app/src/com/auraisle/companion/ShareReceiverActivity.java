package com.auraisle.companion;

import android.app.Activity;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.content.Context;
import android.content.Intent;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.widget.Toast;

import java.util.ArrayList;
import java.util.List;
import java.util.Locale;
import java.util.concurrent.atomic.AtomicBoolean;

/**
 * 系统分享菜单直传入口（F1）：
 * 支持微信/相册/浏览器系统分享文件或文本，走端到端加密与进度通知，失败时自动按设备 ID 漫游重试一次。
 */
public class ShareReceiverActivity extends Activity {
    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        AuraClient.init(this);
        final Prefs prefs = new Prefs(this);
        if (!prefs.hasConnection()) {
            Toast.makeText(this, "请先打开灵屿互联并配对电脑", Toast.LENGTH_SHORT).show();
            startActivity(new Intent(this, MainActivity.class));
            finish();
            return;
        }
        Intent intent = getIntent();
        String action = intent != null ? intent.getAction() : "";
        String type = intent != null ? intent.getType() : "";
        final Context appCtx = getApplicationContext();
        final Handler main = new Handler(Looper.getMainLooper());
        ensureChannel(appCtx);

        if (Intent.ACTION_SEND.equals(action)) {
            Uri stream = getStreamExtra(intent);
            if (stream != null) {
                Toast.makeText(this, "正在加密发送到灵屿电脑置物架…", Toast.LENGTH_SHORT).show();
                sendFilesAsync(appCtx, prefs, java.util.Collections.singletonList(stream), main);
            } else if ("text/plain".equals(type)) {
                CharSequence txt = intent.getCharSequenceExtra(Intent.EXTRA_TEXT);
                if (txt != null && txt.length() > 0) {
                    final String body = txt.toString();
                    new Thread(() -> {
                        boolean ok = AuraClient.postClipboardText(prefs, body);
                        if (!ok && AuraClient.roamByDeviceId(appCtx, prefs)) {
                            ok = AuraClient.postClipboardText(prefs, body);
                        }
                        final boolean fOk = ok;
                        main.post(() -> Toast.makeText(appCtx, fOk ? "文本已同步到电脑剪贴板 ✓" : "发送失败，请检查局域网", Toast.LENGTH_SHORT).show());
                    }, "aura-share-txt").start();
                }
            }
        } else if (Intent.ACTION_SEND_MULTIPLE.equals(action)) {
            ArrayList<Uri> uris = getStreamListExtra(intent);
            if (uris != null && !uris.isEmpty()) {
                List<Uri> copy = new ArrayList<>(uris);
                Toast.makeText(this, "正在加密发送 " + copy.size() + " 个文件到灵屿…", Toast.LENGTH_SHORT).show();
                sendFilesAsync(appCtx, prefs, copy, main);
            }
        }
        finish();
    }

    @SuppressWarnings("deprecation")
    private static Uri getStreamExtra(Intent intent) {
        return intent.getParcelableExtra(Intent.EXTRA_STREAM);
    }

    @SuppressWarnings("deprecation")
    private static ArrayList<Uri> getStreamListExtra(Intent intent) {
        return intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM);
    }

    private static void sendFilesAsync(Context appCtx, Prefs prefs, List<Uri> uris, Handler main) {
        new Thread(() -> {
            NotificationManager nm = (NotificationManager) appCtx.getSystemService(Context.NOTIFICATION_SERVICE);
            int nid = 3400 + (int) (System.currentTimeMillis() % 100);
            int okCnt = 0;
            AtomicBoolean cancel = new AtomicBoolean(false);
            for (int i = 0; i < uris.size(); i++) {
                Uri u = uris.get(i);
                final String name = AuraClient.queryDisplayName(appCtx.getContentResolver(), u);
                final int idx = i + 1;
                final int totalCnt = uris.size();
                boolean ok = AuraClient.uploadUriWithProgress(prefs, appCtx.getContentResolver(), u, cancel, (d, t, s) -> {
                    int pct = t > 0 ? (int) Math.min(100, (d * 100L) / t) : 0;
                    updateNotif(appCtx, nm, nid, "正在发送 (" + idx + "/" + totalCnt + ") " + name, pct, s);
                });
                if (!ok && AuraClient.roamByDeviceId(appCtx, prefs)) {
                    ok = AuraClient.uploadUriWithProgress(prefs, appCtx.getContentResolver(), u, cancel, (d, t, s) -> {
                        int pct = t > 0 ? (int) Math.min(100, (d * 100L) / t) : 0;
                        updateNotif(appCtx, nm, nid, "正在重发 (" + idx + "/" + totalCnt + ") " + name, pct, s);
                    });
                }
                if (ok) okCnt++;
            }
            if (nm != null) nm.cancel(nid);
            final int done = okCnt;
            main.post(() -> Toast.makeText(
                    appCtx,
                    done == uris.size() ? ("已发送到电脑置物架 (" + done + ") ✓") : ("已发送 " + done + "/" + uris.size() + " 个文件"),
                    Toast.LENGTH_SHORT
            ).show());
        }, "aura-share-up").start();
    }

    private static void ensureChannel(Context ctx) {
        if (Build.VERSION.SDK_INT >= 26) {
            NotificationManager nm = (NotificationManager) ctx.getSystemService(Context.NOTIFICATION_SERVICE);
            if (nm != null) {
                nm.createNotificationChannel(new NotificationChannel(
                        AuraForegroundService.FILES_CHANNEL_ID, "文件收发进度与提醒", NotificationManager.IMPORTANCE_DEFAULT
                ));
            }
        }
    }

    private static void updateNotif(Context ctx, NotificationManager nm, int nid, String title, int pct, long speedBps) {
        if (nm == null) return;
        try {
            String spd = speedBps >= 1024 * 1024
                    ? String.format(Locale.US, "%.1f MB/s", speedBps / (1024.0 * 1024.0))
                    : String.format(Locale.US, "%.0f KB/s", speedBps / 1024.0);
            Notification n = new Notification.Builder(ctx, AuraForegroundService.FILES_CHANNEL_ID)
                    .setSmallIcon(R.drawable.ic_launcher)
                    .setContentTitle(title)
                    .setContentText(pct + "% · " + spd)
                    .setProgress(100, pct, pct == 0)
                    .setOnlyAlertOnce(true)
                    .setOngoing(true)
                    .build();
            nm.notify(nid, n);
        } catch (Throwable ignored) {}
    }
}
