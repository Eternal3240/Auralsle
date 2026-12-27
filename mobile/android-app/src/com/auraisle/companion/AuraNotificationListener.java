package com.auraisle.companion;

import android.app.Notification;
import android.app.PendingIntent;
import android.app.RemoteInput;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ApplicationInfo;
import android.content.pm.PackageManager;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.drawable.Drawable;
import android.graphics.drawable.Icon;
import android.os.Bundle;
import android.service.notification.NotificationListenerService;
import android.service.notification.StatusBarNotification;
import android.util.Base64;
import android.util.LruCache;

import java.io.ByteArrayOutputStream;
import java.util.Iterator;
import java.util.Locale;
import java.util.concurrent.ConcurrentHashMap;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/**
 * 系统原生绑定通知监听服务：零轮询转发通知、应用友好名称、图标 PNG、来电状态与双向消除/快捷回复。
 */
public class AuraNotificationListener extends NotificationListenerService {
    private static final Pattern OTP_PATTERN = Pattern.compile("(?<!\\d)(\\d{4,8})(?!\\d)");
    private static final LruCache<String, String> ICON_CACHE = new LruCache<>(48);
    private static final LruCache<String, String> LABEL_CACHE = new LruCache<>(96);
    private static final ConcurrentHashMap<String, CachedNotif> CACHE = new ConcurrentHashMap<>();
    private static volatile AuraNotificationListener instance;
    private static volatile String activeCallKey = null;

    private static final class CachedNotif {
        final String key;
        final RemoteInput remoteInput;
        final PendingIntent replyIntent;
        final boolean isCall;
        final long postedAt;

        CachedNotif(String key, RemoteInput remoteInput, PendingIntent replyIntent, boolean isCall, long postedAt) {
            this.key = key;
            this.remoteInput = remoteInput;
            this.replyIntent = replyIntent;
            this.isCall = isCall;
            this.postedAt = postedAt;
        }
    }

    public static boolean dismissByKey(String key) {
        if (key == null || key.isEmpty()) return false;
        AuraNotificationListener inst = instance;
        CACHE.remove(key);
        if (inst == null) return false;
        try {
            inst.cancelNotification(key);
            return true;
        } catch (Throwable ignored) {
            return false;
        }
    }

    public static boolean replyByKey(Context ctx, String key, String replyText) {
        if (ctx == null || key == null || key.isEmpty() || replyText == null || replyText.trim().isEmpty()) {
            return false;
        }
        CachedNotif cn = CACHE.get(key);
        if (cn == null || cn.remoteInput == null || cn.replyIntent == null) return false;
        try {
            Intent intent = new Intent();
            Bundle bundle = new Bundle();
            bundle.putCharSequence(cn.remoteInput.getResultKey(), replyText.trim());
            RemoteInput.addResultsToIntent(new RemoteInput[]{cn.remoteInput}, intent, bundle);
            cn.replyIntent.send(ctx, 0, intent);
            return true;
        } catch (Throwable ignored) {
            return false;
        }
    }

    @Override
    public void onCreate() {
        super.onCreate();
        instance = this;
        reviveLinkIfNeeded();
    }

    @Override
    public void onListenerConnected() {
        super.onListenerConnected();
        instance = this;
        reviveLinkIfNeeded();
    }

    @Override
    public void onDestroy() {
        if (instance == this) instance = null;
        super.onDestroy();
    }

    private void reviveLinkIfNeeded() {
        try {
            AuraClient.init(this);
            PrivilegeManager.init(this);
            ShizukuClient.requestBinder(this);
            Prefs prefs = new Prefs(this);
            if (prefs.isServiceEnabled() && prefs.hasConnection() && !AuraForegroundService.isRunning()) {
                AuraForegroundService.start(this);
            }
        } catch (Throwable ignored) {}
    }

    @Override
    public void onNotificationPosted(StatusBarNotification sbn) {
        if (sbn == null || sbn.getNotification() == null) return;
        AuraClient.init(this);
        Prefs prefs = new Prefs(this);
        if (!prefs.hasConnection() || !prefs.isNotifEnabled()) return;
        if (!AuraForegroundService.isRunning() && prefs.isServiceEnabled()) {
            try { AuraForegroundService.start(this); } catch (Throwable ignored) {}
        }

        String pkg = sbn.getPackageName() != null ? sbn.getPackageName() : "";
        if (pkg.equals(getPackageName())) return;
        Notification notif = sbn.getNotification();
        Bundle extras = notif.extras;
        if (extras == null) return;
        String title = String.valueOf(extras.getCharSequence(Notification.EXTRA_TITLE, ""));
        String body = String.valueOf(extras.getCharSequence(Notification.EXTRA_TEXT, ""));
        if (title.isEmpty() && body.isEmpty()) return;

        String sbnKey = sbn.getKey() == null ? "" : sbn.getKey();
        String pkgLow = pkg.toLowerCase(Locale.US);
        String combined = title + " " + body;
        boolean hasOtpKeyword = combined.contains("验证码") || combined.contains("动态码")
                || combined.contains("校验码") || combined.toLowerCase(Locale.US).contains("otp")
                || combined.toLowerCase(Locale.US).contains("verification code");
        String code = null;
        if (hasOtpKeyword) {
            Matcher m = OTP_PATTERN.matcher(combined);
            if (m.find()) code = m.group(1);
        }

        boolean isMissed = combined.contains("未接");
        boolean isCallPkg = pkgLow.contains("incallui") || pkgLow.contains("dialer");
        boolean isCall = !isMissed && (Notification.CATEGORY_CALL.equals(notif.category) || isCallPkg);
        boolean isOngoing = (notif.flags & Notification.FLAG_ONGOING_EVENT) != 0;

        if (isCall) {
            if (!sbnKey.isEmpty() && !combined.contains("通话中") && !combined.contains("正在通话")) {
                if (!sbnKey.equals(activeCallKey)) {
                    activeCallKey = sbnKey;
                    CACHE.put(sbnKey, new CachedNotif(sbnKey, null, null, true, System.currentTimeMillis()));
                    final String fCaller = title.isEmpty() ? "未知来电" : title;
                    final String fDetail = body;
                    new Thread(() -> AuraClient.postPhoneCall(prefs, "ringing", fCaller, fDetail)).start();
                }
            }
            return;
        }
        if (isOngoing && code == null) return;

        boolean isWeChat = pkg.equals("com.tencent.mm");
        boolean isQq = pkg.equals("com.tencent.mobileqq") || pkg.equals("com.tencent.tim") || pkg.equals("com.tencent.qqlite");

        final PackageManager pm = getPackageManager();
        final String appName = resolveAppName(pm, pkg, isWeChat, isQq, code != null);
        prefs.recordSeenNotifApp(pkg, appName);

        boolean allowed = prefs.getNotifAllowedPkgs().contains(pkg);
        if (!allowed && !(code != null && prefs.isAlwaysForwardOtp())) {
            return;
        }
        if (code == null && prefs.isDndSyncEnabled() && prefs.isPcDndCached()) {
            return;
        }

        RemoteInput replyInput = null;
        PendingIntent replyIntent = null;
        if (notif.actions != null) {
            for (Notification.Action act : notif.actions) {
                if (act == null || act.actionIntent == null) continue;
                RemoteInput[] ris = act.getRemoteInputs();
                if (ris != null && ris.length > 0 && ris[0] != null) {
                    replyInput = ris[0];
                    replyIntent = act.actionIntent;
                    break;
                }
            }
        }
        final boolean canReply = replyInput != null && replyIntent != null;
        if (!sbnKey.isEmpty()) {
            if (CACHE.size() > 120) {
                long cutoff = System.currentTimeMillis() - 600_000L;
                Iterator<String> it = CACHE.keySet().iterator();
                while (it.hasNext() && CACHE.size() > 80) {
                    String k = it.next();
                    CachedNotif old = CACHE.get(k);
                    if (old == null || (!old.isCall && old.postedAt < cutoff)) {
                        it.remove();
                    }
                }
            }
            CACHE.put(sbnKey, new CachedNotif(sbnKey, replyInput, replyIntent, false, System.currentTimeMillis()));
        }

        final String finalCode = code;
        final String iconB64 = extractIconBase64(pm, pkg, notif);
        new Thread(() -> AuraClient.postPhoneNotify(prefs, pkg, appName, title, body, finalCode, iconB64, sbnKey, canReply)).start();
    }

    @Override
    public void onNotificationRemoved(StatusBarNotification sbn) {
        if (sbn == null) return;
        String key = sbn.getKey();
        if (key == null || key.isEmpty()) return;
        CACHE.remove(key);
        if (key.equals(activeCallKey)) {
            activeCallKey = null;
            final Prefs prefs = new Prefs(this);
            if (prefs.hasConnection()) {
                new Thread(() -> AuraClient.postPhoneCall(prefs, "ended", "", "")).start();
            }
        }
    }

    private String resolveAppName(PackageManager pm, String pkg, boolean isWeChat, boolean isQq, boolean hasOtp) {
        if (isWeChat) return "微信";
        if (isQq) return "QQ";
        if (hasOtp) {
            String known = mapKnownAppName(pkg);
            return known != null ? known : "短信";
        }
        String mapped = mapKnownAppName(pkg);
        if (mapped != null) return mapped;
        if (pkg == null || pkg.isEmpty()) return "手机通知";
        String cached = LABEL_CACHE.get(pkg);
        if (cached != null) return cached;
        try {
            ApplicationInfo info = pm.getApplicationInfo(pkg, 0);
            CharSequence label = pm.getApplicationLabel(info);
            if (label != null) {
                String s = label.toString().trim();
                if (!s.isEmpty() && !s.equalsIgnoreCase(pkg)) {
                    LABEL_CACHE.put(pkg, s);
                    return s;
                }
            }
        } catch (Throwable ignored) {}
        int dot = pkg.lastIndexOf('.');
        String seg = dot >= 0 && dot + 1 < pkg.length() ? pkg.substring(dot + 1) : pkg;
        if (!seg.isEmpty()) {
            String clean = Character.toUpperCase(seg.charAt(0)) + seg.substring(1);
            LABEL_CACHE.put(pkg, clean);
            return clean;
        }
        return "手机通知";
    }

    private static String mapKnownAppName(String pkg) {
        if (pkg == null) return null;
        switch (pkg.toLowerCase(Locale.US)) {
            case "com.android.systemui":
            case "com.coloros.systemui":
            case "com.oplus.systemui":
            case "android":
                return "系统";
            case "com.tencent.mm":
                return "微信";
            case "com.tencent.mobileqq":
            case "com.tencent.tim":
            case "com.tencent.qqlite":
                return "QQ";
            case "com.android.mms":
            case "com.google.android.apps.messaging":
            case "com.oplus.mms":
            case "com.coloros.mms":
                return "短信";
            case "com.android.incallui":
            case "com.android.dialer":
            case "com.google.android.dialer":
            case "com.oplus.dialer":
                return "电话";
            case "com.alibaba.android.rimet":
                return "钉钉";
            case "com.ss.android.lark":
                return "飞书";
            case "com.tencent.wework":
                return "企业微信";
            case "com.xingin.xhs":
                return "小红书";
            case "com.sina.weibo":
                return "微博";
            case "tv.danmaku.bili":
                return "哔哩哔哩";
            case "com.netease.cloudmusic":
                return "网易云音乐";
            case "com.tencent.qqmusic":
                return "QQ音乐";
            case "com.eg.android.alipaygphone":
                return "支付宝";
            case "com.taobao.taobao":
                return "淘宝";
            case "com.jingdong.app.mall":
                return "京东";
            case "com.sankuai.meituan":
                return "美团";
            case "com.ss.android.ugc.aweme":
                return "抖音";
            case "com.android.providers.downloads":
            case "com.coloros.providers.downloads":
                return "下载";
            case "com.oplus.battery":
            case "com.coloros.oppoguardelf":
                return "电池";
            case "com.android.settings":
            case "com.oplus.settings":
                return "设置";
            case "com.android.calendar":
            case "com.coloros.calendar":
            case "com.oplus.calendar":
                return "日历";
            case "com.android.deskclock":
            case "com.coloros.alarmclock":
            case "com.oplus.alarmclock":
                return "时钟";
            case "com.tencent.androidqqmail":
            case "com.netease.mail":
            case "com.google.android.gm":
                return "邮件";
            case "org.telegram.messenger":
                return "Telegram";
            case "com.whatsapp":
                return "WhatsApp";
            case "com.discord":
                return "Discord";
            case "com.github.android":
                return "GitHub";
            default:
                return null;
        }
    }

    private String extractIconBase64(PackageManager pm, String pkg, Notification notif) {
        if (pkg != null && !pkg.isEmpty()) {
            String cached = ICON_CACHE.get(pkg);
            if (cached != null) return cached;
        }
        Drawable d = null;
        try {
            if (pkg != null && !pkg.isEmpty()) {
                d = pm.getApplicationIcon(pkg);
            }
        } catch (Throwable ignored) {}
        if (d == null && notif != null) {
            try {
                Icon large = notif.getLargeIcon();
                if (large != null) d = large.loadDrawable(this);
            } catch (Throwable ignored) {}
        }
        if (d == null && notif != null) {
            try {
                Icon small = notif.getSmallIcon();
                if (small != null) d = small.loadDrawable(this);
            } catch (Throwable ignored) {}
        }
        if (d == null) return "";
        Bitmap bmp = null;
        try {
            int size = 64;
            bmp = Bitmap.createBitmap(size, size, Bitmap.Config.ARGB_8888);
            Canvas c = new Canvas(bmp);
            d.setBounds(0, 0, size, size);
            d.draw(c);
            ByteArrayOutputStream bos = new ByteArrayOutputStream();
            if (!bmp.compress(Bitmap.CompressFormat.PNG, 90, bos)) return "";
            byte[] png = bos.toByteArray();
            if (png.length == 0 || png.length > 32 * 1024) return "";
            String b64 = Base64.encodeToString(png, Base64.NO_WRAP);
            if (pkg != null && !pkg.isEmpty()) {
                ICON_CACHE.put(pkg, b64);
            }
            return b64;
        } catch (Throwable ignored) {
            return "";
        } finally {
            if (bmp != null && !bmp.isRecycled()) {
                bmp.recycle();
            }
        }
    }
}
