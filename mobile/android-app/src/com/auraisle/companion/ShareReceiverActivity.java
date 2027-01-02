package com.auraisle.companion;

import android.app.Activity;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.content.Context;
import android.content.Intent;
import android.content.res.Configuration;
import android.graphics.Color;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.widget.Button;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.TextView;
import android.widget.Toast;

import org.json.JSONObject;

import java.io.ByteArrayOutputStream;
import java.io.InputStream;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.Locale;
import java.util.concurrent.atomic.AtomicBoolean;

/**
 * 系统分享菜单 Bottom-Sheet 目标选择器（Material You，无白边、无阴影）：
 * - 文件：收入置物架 / 单图发送到剪贴板 / 单图离线 OCR 提取粘贴
 * - 文本：同步剪贴板 / 作为追问发给 AI / 链接在电脑打开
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

        final Context appCtx = getApplicationContext();
        final Handler main = new Handler(Looper.getMainLooper());
        ensureChannel(appCtx);

        Intent intent = getIntent();
        String action = intent != null ? intent.getAction() : "";
        String type = intent != null ? intent.getType() : "";
        final boolean isImageSingle;
        final List<Uri> files = new ArrayList<>();
        String sharedText = "";

        if (Intent.ACTION_SEND.equals(action)) {
            Uri stream = getStreamExtra(intent);
            if (stream != null) {
                files.add(stream);
                String mime = type != null ? type : getContentResolver().getType(stream);
                isImageSingle = mime != null && mime.startsWith("image/");
            } else {
                isImageSingle = false;
                CharSequence txt = intent.getCharSequenceExtra(Intent.EXTRA_TEXT);
                if (txt != null) sharedText = txt.toString();
            }
        } else if (Intent.ACTION_SEND_MULTIPLE.equals(action)) {
            isImageSingle = false;
            ArrayList<Uri> uris = getStreamListExtra(intent);
            if (uris != null) files.addAll(uris);
        } else {
            finish();
            return;
        }

        if (files.isEmpty() && sharedText.trim().isEmpty()) {
            finish();
            return;
        }

        boolean dark = (getResources().getConfiguration().uiMode & Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES;
        int sheetBg = dark ? 0xFF161B24 : 0xFFF4F6FA;
        int ink = dark ? 0xFFF1F5F9 : 0xFF0F172A;
        int dim = dark ? 0xFF94A3B8 : 0xFF475569;
        int ctrlBg = dark ? 0xFF222938 : 0xFFE6EBF3;
        int accentBg = 0xFF2563EB;

        FrameLayout root = new FrameLayout(this);
        root.setBackgroundColor(0x88000000);
        root.setOnClickListener(v -> finish());

        LinearLayout sheet = new LinearLayout(this);
        sheet.setOrientation(LinearLayout.VERTICAL);
        GradientDrawable sbg = new GradientDrawable();
        sbg.setColor(sheetBg);
        float rTop = dp(22);
        sbg.setCornerRadii(new float[]{rTop, rTop, rTop, rTop, 0, 0, 0, 0});
        sheet.setBackground(sbg);
        sheet.setPadding(dp(20), dp(14), dp(20), dp(26));
        sheet.setOnClickListener(v -> {}); // 消费点击防穿透关闭

        View handle = new View(this);
        GradientDrawable hd = new GradientDrawable();
        hd.setColor(dark ? 0xFF334155 : 0xFFCBD5E1);
        hd.setCornerRadius(dp(3));
        handle.setBackground(hd);
        LinearLayout.LayoutParams hlp = new LinearLayout.LayoutParams(dp(40), dp(4));
        hlp.gravity = Gravity.CENTER_HORIZONTAL;
        hlp.bottomMargin = dp(14);
        sheet.addView(handle, hlp);

        TextView titleTv = new TextView(this);
        titleTv.setText(files.isEmpty() ? "发送文本到灵屿电脑" : ("发送 " + files.size() + " 个文件到灵屿电脑"));
        titleTv.setTextSize(16.5f);
        titleTv.setTypeface(null, Typeface.BOLD);
        titleTv.setTextColor(ink);
        sheet.addView(titleTv);

        TextView subTv = new TextView(this);
        subTv.setText(files.isEmpty()
                ? (sharedText.length() > 54 ? sharedText.substring(0, 54) + "…" : sharedText)
                : "选择接收目标 · 全程局域网加密直传");
        subTv.setTextSize(12f);
        subTv.setTextColor(dim);
        LinearLayout.LayoutParams slp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        slp.topMargin = dp(4);
        slp.bottomMargin = dp(14);
        sheet.addView(subTv, slp);

        if (!files.isEmpty()) {
            addSheetBtn(sheet, "📦 收入灵屿置物架", accentBg, Color.WHITE, v -> {
                Toast.makeText(appCtx, "正在加密发送至灵屿置物架…", Toast.LENGTH_SHORT).show();
                sendFilesAsync(appCtx, prefs, files, main);
                finish();
            });
            if (isImageSingle) {
                final Uri imgUri = files.get(0);
                addSheetBtn(sheet, "📋 发送图片到电脑剪贴板", ctrlBg, ink, v -> {
                    Toast.makeText(appCtx, "正在发送到电脑剪贴板…", Toast.LENGTH_SHORT).show();
                    sendImageClipAsync(appCtx, prefs, imgUri, false, main);
                    finish();
                });
                addSheetBtn(sheet, "📝 离线 OCR 提取文字并粘贴", ctrlBg, ink, v -> {
                    Toast.makeText(appCtx, "正在识别并粘贴到电脑…", Toast.LENGTH_SHORT).show();
                    sendImageClipAsync(appCtx, prefs, imgUri, true, main);
                    finish();
                });
            }
        } else {
            final String body = sharedText;
            final String extractedUrl = AuraForegroundService.extractFirstUrl(body);
            final boolean isUrl = extractedUrl != null;
            addSheetBtn(sheet, isUrl ? "🌐 推送并在电脑打开链接" : "📋 同步到电脑剪贴板", accentBg, Color.WHITE, v -> {
                new Thread(() -> {
                    boolean ok;
                    if (isUrl) {
                        ok = AuraClient.postOpenUrlOnPc(prefs, extractedUrl);
                        if (!ok && AuraClient.roamByDeviceId(appCtx, prefs)) {
                            ok = AuraClient.postOpenUrlOnPc(prefs, extractedUrl);
                        }
                        if (!ok) {
                            ok = AuraClient.postClipboardText(prefs, body);
                        }
                    } else {
                        ok = AuraClient.postClipboardText(prefs, body);
                        if (!ok && AuraClient.roamByDeviceId(appCtx, prefs)) {
                            ok = AuraClient.postClipboardText(prefs, body);
                        }
                    }
                    final boolean fOk = ok;
                    main.post(() -> Toast.makeText(appCtx,
                            fOk ? (isUrl ? "已在电脑打开链接 ✓" : "已同步到电脑 ✓") : "发送失败",
                            Toast.LENGTH_SHORT).show());
                }, "aura-share-txt").start();
                finish();
            });
            addSheetBtn(sheet, "🤖 作为追问发给当前 AI 助手", ctrlBg, ink, v -> {
                new Thread(() -> {
                    boolean ok = AuraClient.postAiPrompt(prefs, "", "", 0, body, false);
                    main.post(() -> Toast.makeText(appCtx, ok ? "已发送到 AI 助手输入框 ✓" : "需要信任设备或连接电脑", Toast.LENGTH_SHORT).show());
                }, "aura-share-ai").start();
                finish();
            });
        }

        addSheetBtn(sheet, "取消", Color.TRANSPARENT, dim, v -> finish());

        FrameLayout.LayoutParams shLp = new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.BOTTOM);
        root.addView(sheet, shLp);
        setContentView(root);
    }

    private void addSheetBtn(LinearLayout parent, String text, int bg, int fg, View.OnClickListener l) {
        Button b = new Button(this);
        b.setAllCaps(false);
        b.setText(text);
        b.setTextSize(14f);
        b.setTextColor(fg);
        GradientDrawable d = new GradientDrawable();
        d.setColor(bg);
        d.setCornerRadius(dp(14));
        b.setBackground(d);
        b.setOnClickListener(l);
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(46));
        lp.bottomMargin = dp(8);
        parent.addView(b, lp);
    }

    private static void sendImageClipAsync(Context appCtx, Prefs prefs, Uri uri, boolean ocrMode, Handler main) {
        new Thread(() -> {
            try (InputStream is = appCtx.getContentResolver().openInputStream(uri)) {
                if (is == null) return;
                ByteArrayOutputStream bos = new ByteArrayOutputStream();
                byte[] buf = new byte[16 * 1024];
                int n;
                while ((n = is.read(buf)) > 0) bos.write(buf, 0, n);
                byte[] raw = bos.toByteArray();
                if (ocrMode) {
                    JSONObject res = AuraClient.postCameraPaste(prefs, raw, true, true);
                    boolean ok = res != null && res.optBoolean("ok", false);
                    main.post(() -> Toast.makeText(appCtx, ok ? "OCR 文字已粘贴到电脑 ✓" : "识别失败或未信任设备", Toast.LENGTH_SHORT).show());
                } else {
                    boolean ok = AuraClient.postClipboardImage(prefs, appCtx.getContentResolver(), uri);
                    main.post(() -> Toast.makeText(appCtx, ok ? "图片已同步到电脑剪贴板 ✓" : "发送失败", Toast.LENGTH_SHORT).show());
                }
            } catch (Throwable e) {
                main.post(() -> Toast.makeText(appCtx, "读取图片失败", Toast.LENGTH_SHORT).show());
            }
        }, "aura-share-img").start();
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

    private int dp(int v) {
        return Math.round(v * getResources().getDisplayMetrics().density);
    }
}
