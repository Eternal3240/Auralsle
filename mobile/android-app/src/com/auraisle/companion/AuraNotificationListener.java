package com.auraisle.companion;

import android.app.Notification;
import android.app.PendingIntent;
import android.app.RemoteInput;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ApplicationInfo;
import android.content.pm.PackageManager;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.Canvas;
import android.graphics.drawable.Drawable;
import android.graphics.drawable.Icon;
import android.media.MediaMetadata;
import android.media.session.MediaController;
import android.media.session.MediaSessionManager;
import android.media.session.PlaybackState;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.SystemClock;
import android.service.notification.NotificationListenerService;
import android.service.notification.StatusBarNotification;
import android.util.Base64;
import android.util.LruCache;

import org.json.JSONObject;

import java.io.ByteArrayOutputStream;
import java.io.InputStream;
import java.net.HttpURLConnection;
import java.net.URL;
import java.util.Iterator;
import java.util.List;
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
    private static final LruCache<String, Bitmap> URI_ART_CACHE = new LruCache<>(16);
    private static final ConcurrentHashMap<String, CachedNotif> CACHE = new ConcurrentHashMap<>();
    private static volatile AuraNotificationListener instance;
    private static volatile String activeCallKey = null;
    private static volatile CachedMediaNotif lastMediaNotif = null;
    public static volatile String lastMediaCaptureDiag = "待检测";
    public static volatile String sLastLocalCoverHash = "";
    public static volatile Bitmap sLastLocalCoverBmp = null;
    private static volatile long lastShellMediaPollAt = 0L;
    private static volatile JSONObject lastShellMediaSnap = null;

    public static boolean isNotificationAccessEnabled(Context ctx) {
        if (ctx == null) return false;
        try {
            String flat = android.provider.Settings.Secure.getString(
                    ctx.getContentResolver(), "enabled_notification_listeners");
            return flat != null && flat.contains(ctx.getPackageName());
        } catch (Throwable ignored) {
            return false;
        }
    }

    private static final class CachedMediaNotif {
        final android.media.session.MediaSession.Token token;
        final String title;
        final String artist;
        final String album;
        final boolean playing;
        final Bitmap art;
        final long atMs;

        CachedMediaNotif(android.media.session.MediaSession.Token token, String title, String artist,
                         String album, boolean playing, Bitmap art, long atMs) {
            this.token = token;
            this.title = title == null ? "" : title;
            this.artist = artist == null ? "" : artist;
            this.album = album == null ? "" : album;
            this.playing = playing;
            this.art = art;
            this.atMs = atMs;
        }
    }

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
        String pkg = sbn.getPackageName() != null ? sbn.getPackageName() : "";
        if (pkg.equals(getPackageName())) return;
        Notification notif = sbn.getNotification();
        Bundle extras = notif.extras;
        if (extras == null) return;
        String title = String.valueOf(extras.getCharSequence(Notification.EXTRA_TITLE, ""));
        if (title.isEmpty()) title = String.valueOf(extras.getCharSequence(Notification.EXTRA_TITLE_BIG, ""));
        String body = String.valueOf(extras.getCharSequence(Notification.EXTRA_TEXT, ""));
        boolean isOngoing = (notif.flags & Notification.FLAG_ONGOING_EVENT) != 0;
        String template = extras.getString(Notification.EXTRA_TEMPLATE, "");
        boolean isMediaStyle = Notification.CATEGORY_TRANSPORT.equals(notif.category)
                || extras.containsKey(Notification.EXTRA_MEDIA_SESSION)
                || (template != null && template.contains("MediaStyle"));
        // 无论通知镜像开关或连接状态如何，先缓存 MediaStyle 供音频共享歌曲同步使用
        if (isMediaStyle) {
            try {
                android.media.session.MediaSession.Token tok =
                        extras.getParcelable(Notification.EXTRA_MEDIA_SESSION);
                String mTitle = title.isEmpty() ? String.valueOf(extras.getCharSequence(Notification.EXTRA_SUB_TEXT, "")) : title;
                String mArtist = body;
                if (mArtist.isEmpty()) mArtist = String.valueOf(extras.getCharSequence(Notification.EXTRA_SUB_TEXT, ""));
                String mAlbum = String.valueOf(extras.getCharSequence(Notification.EXTRA_INFO_TEXT, ""));
                Bitmap mArt = null;
                try {
                    Icon li = notif.getLargeIcon();
                    if (li != null) {
                        Drawable dr = li.loadDrawable(this);
                        if (dr != null) {
                            mArt = extractDrawableBitmap(dr, 512);
                        }
                    }
                } catch (Throwable ignored) {}
                if (!mTitle.isEmpty() || tok != null) {
                    lastMediaNotif = new CachedMediaNotif(tok, mTitle, mArtist, mAlbum, isOngoing, mArt, System.currentTimeMillis());
                    lastMediaCaptureDiag = "通知监听·缓存";
                }
            } catch (Throwable ignored) {}
        }

        Prefs prefs = new Prefs(this);
        if (!prefs.hasConnection() || !prefs.isNotifEnabled()) return;
        if (!AuraForegroundService.isRunning() && prefs.isServiceEnabled()) {
            try { AuraForegroundService.start(this); } catch (Throwable ignored) {}
        }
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

        if (isCall) {
            if (!sbnKey.isEmpty() && !combined.contains("通话中") && !combined.contains("正在通话")) {
                if (!sbnKey.equals(activeCallKey)) {
                    activeCallKey = sbnKey;
                    CACHE.put(sbnKey, new CachedNotif(sbnKey, null, null, true, System.currentTimeMillis()));
                    final String fCaller = title.isEmpty() ? "未知来电" : title;
                    final String fDetail = body;
                    final java.util.List<Prefs.SavedPc> pcs = prefs.getSyncEnabledPcs();
                    for (final Prefs.SavedPc pc : pcs) {
                        final AuraClient.Endpoint ep = AuraClient.Endpoint.fromSavedPc(prefs, pc);
                        new Thread(() -> AuraClient.postPhoneCall(prefs, ep, "ringing", fCaller, fDetail)).start();
                    }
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

        final String finalTitle = title;
        final String finalCode = code;
        final String iconB64 = extractIconBase64(pm, pkg, notif);
        final java.util.List<Prefs.SavedPc> pcs = prefs.getSyncEnabledPcs();
        for (final Prefs.SavedPc pc : pcs) {
            final AuraClient.Endpoint ep = AuraClient.Endpoint.fromSavedPc(prefs, pc);
            if (finalCode == null && prefs.isDndSyncEnabled() && prefs.isPcDndCached(ep.key)) {
                continue;
            }
            new Thread(() -> AuraClient.postPhoneNotify(prefs, ep, pkg, appName, finalTitle, body, finalCode, iconB64, sbnKey, canReply)).start();
        }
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
            final java.util.List<Prefs.SavedPc> pcs = prefs.getSyncEnabledPcs();
            for (final Prefs.SavedPc pc : pcs) {
                final AuraClient.Endpoint ep = AuraClient.Endpoint.fromSavedPc(prefs, pc);
                new Thread(() -> AuraClient.postPhoneCall(prefs, ep, "ended", "", "")).start();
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

    private static byte[] readLimitedStream(InputStream in, int maxBytes) throws Exception {
        ByteArrayOutputStream bos = new ByteArrayOutputStream();
        byte[] buf = new byte[8192];
        int n;
        while ((n = in.read(buf)) >= 0) {
            if (bos.size() + n > maxBytes) return null;
            bos.write(buf, 0, n);
        }
        return bos.toByteArray();
    }

    private static Bitmap decodeSampledBitmap(byte[] bytes, int maxDim) {
        if (bytes == null || bytes.length == 0) return null;
        BitmapFactory.Options bounds = new BitmapFactory.Options();
        bounds.inJustDecodeBounds = true;
        BitmapFactory.decodeByteArray(bytes, 0, bytes.length, bounds);
        int w = bounds.outWidth, h = bounds.outHeight;
        if (w <= 0 || h <= 0) return null;
        int sample = 1;
        while (Math.max(w / sample, h / sample) > maxDim * 2) sample <<= 1;
        BitmapFactory.Options opts = new BitmapFactory.Options();
        opts.inSampleSize = sample;
        Bitmap raw = BitmapFactory.decodeByteArray(bytes, 0, bytes.length, opts);
        if (raw == null) return null;
        int rw = raw.getWidth(), rh = raw.getHeight();
        int rmax = Math.max(rw, rh);
        if (rmax > maxDim) {
            int nw = Math.max(1, (int) Math.round(rw * (double) maxDim / rmax));
            int nh = Math.max(1, (int) Math.round(rh * (double) maxDim / rmax));
            Bitmap scaled = Bitmap.createScaledBitmap(raw, nw, nh, true);
            if (scaled != raw && !raw.isRecycled()) raw.recycle();
            return scaled;
        }
        return raw;
    }

    private static Bitmap extractDrawableBitmap(Drawable dr, int minFallbackPx) {
        if (dr == null) return null;
        try {
            if (dr instanceof android.graphics.drawable.BitmapDrawable) {
                Bitmap b = ((android.graphics.drawable.BitmapDrawable) dr).getBitmap();
                if (b != null && !b.isRecycled()) return b;
            }
            int iw = dr.getIntrinsicWidth();
            int ih = dr.getIntrinsicHeight();
            int w = iw > 0 ? iw : minFallbackPx;
            int h = ih > 0 ? ih : minFallbackPx;
            int max = Math.max(w, h);
            if (max > 1080) {
                w = Math.max(1, Math.round(w * 1080f / max));
                h = Math.max(1, Math.round(h * 1080f / max));
            } else if (max < minFallbackPx) {
                w = Math.max(1, Math.round(w * (float) minFallbackPx / Math.max(1, max)));
                h = Math.max(1, Math.round(h * (float) minFallbackPx / Math.max(1, max)));
            }
            Bitmap bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888);
            Canvas cv = new Canvas(bmp);
            dr.setBounds(0, 0, w, h);
            dr.draw(cv);
            return bmp;
        } catch (Throwable ignored) {
            return null;
        }
    }

    private static String upgradeCoverUrl(String u) {
        if (u == null) return "";
        String t = u.trim();
        if (t.contains("music.126.net")) {
            int q = t.indexOf('?');
            String base = q >= 0 ? t.substring(0, q) : t;
            return base + "?param=1000y1000";
        }
        if (t.contains("y.gtimg.cn") && t.contains("T002R")) {
            return t.replaceAll("T002R\\d+x\\d+M000", "T002R800x800M000");
        }
        return t;
    }

    private static Bitmap loadBitmapFromUri(Context ctx, String uriStr) {
        if (ctx == null || uriStr == null || uriStr.trim().isEmpty()) return null;
        String key = uriStr.trim();
        if (key.startsWith("http://") || key.startsWith("https://")) {
            key = upgradeCoverUrl(key);
        }
        Bitmap cached = URI_ART_CACHE.get(key);
        if (cached != null && !cached.isRecycled()) return cached;
        Bitmap bmp = null;
        HttpURLConnection conn = null;
        InputStream in = null;
        try {
            if (key.startsWith("content://") || key.startsWith("file://")) {
                in = ctx.getContentResolver().openInputStream(Uri.parse(key));
                if (in != null) {
                    byte[] data = readLimitedStream(in, 6 * 1024 * 1024);
                    bmp = decodeSampledBitmap(data, 1080);
                }
            } else if (key.startsWith("http://") || key.startsWith("https://")) {
                conn = (HttpURLConnection) new URL(key).openConnection();
                conn.setConnectTimeout(3500);
                conn.setReadTimeout(3500);
                conn.setInstanceFollowRedirects(true);
                if (conn.getResponseCode() >= 200 && conn.getResponseCode() < 300) {
                    in = conn.getInputStream();
                    byte[] data = readLimitedStream(in, 4 * 1024 * 1024);
                    bmp = decodeSampledBitmap(data, 1080);
                }
            }
        } catch (Throwable ignored) {
            bmp = null;
        } finally {
            if (in != null) { try { in.close(); } catch (Throwable ignored) {} }
            if (conn != null) { try { conn.disconnect(); } catch (Throwable ignored) {} }
        }
        if (bmp != null) URI_ART_CACHE.put(key, bmp);
        return bmp;
    }

    private static Bitmap findNotificationArtForTitle(Context ctx, String title) {
        if (ctx == null || title == null || title.trim().isEmpty()) return null;
        String t = title.trim();
        CachedMediaNotif cached = lastMediaNotif;
        if (cached != null && cached.art != null && !cached.art.isRecycled() && t.equalsIgnoreCase(cached.title.trim())) {
            return cached.art;
        }
        AuraNotificationListener inst = instance;
        if (inst != null) {
            try {
                StatusBarNotification[] sbns = inst.getActiveNotifications();
                if (sbns != null) {
                    for (StatusBarNotification sbn : sbns) {
                        Notification n = sbn.getNotification();
                        if (n == null || n.extras == null) continue;
                        String tpl = n.extras.getString(Notification.EXTRA_TEMPLATE, "");
                        boolean isMedia = Notification.CATEGORY_TRANSPORT.equals(n.category)
                                || n.extras.containsKey(Notification.EXTRA_MEDIA_SESSION)
                                || (tpl != null && tpl.contains("MediaStyle"));
                        if (!isMedia) continue;
                        String nt = String.valueOf(n.extras.getCharSequence(Notification.EXTRA_TITLE, "")).trim();
                        if (nt.isEmpty()) nt = String.valueOf(n.extras.getCharSequence(Notification.EXTRA_TITLE_BIG, "")).trim();
                        if (!nt.equalsIgnoreCase(t)) continue;
                        Icon li = n.getLargeIcon();
                        if (li != null) {
                            Drawable dr = li.loadDrawable(ctx);
                            if (dr != null) {
                                return extractDrawableBitmap(dr, 512);
                            }
                        }
                    }
                }
            } catch (Throwable ignored) {}
        }
        return null;
    }

    private static JSONObject packMediaSnapshot(String title, String artist, String album,
                                                boolean playing, long posMs, long durMs, Bitmap art,
                                                String coverUrl, String lastCoverHash) {
        try {
            String t = title == null ? "" : title.trim();
            if (t.isEmpty()) return null;
            String a = artist == null ? "" : artist.trim();
            String al = album == null ? "" : album.trim();
            String covHash = art != null ? (t + "|" + a + "|img|" + art.getWidth() + "x" + art.getHeight()) : "";
            JSONObject obj = new JSONObject();
            obj.put("source_device", Build.MODEL == null ? "Android" : Build.MODEL);
            obj.put("title", t);
            obj.put("artist", a);
            obj.put("album", al);
            obj.put("playing", playing);
            obj.put("position_secs", Math.max(0L, posMs) / 1000.0);
            obj.put("duration_secs", durMs > 0L ? (durMs / 1000.0) : 0.0);
            obj.put("position_ms", Math.max(0L, posMs));
            obj.put("duration_ms", Math.max(0L, durMs));
            obj.put("cover_hash", covHash);
            if (coverUrl != null && (coverUrl.startsWith("http://") || coverUrl.startsWith("https://"))) {
                obj.put("cover_url", coverUrl);
            }
            obj.put("updated_unix_ms", System.currentTimeMillis());
            if (art != null && !art.isRecycled()) {
                try {
                    if (!covHash.equals(sLastLocalCoverHash) || sLastLocalCoverBmp == null || sLastLocalCoverBmp.isRecycled()) {
                        Bitmap.Config cfg = art.getConfig() != null ? art.getConfig() : Bitmap.Config.ARGB_8888;
                        sLastLocalCoverBmp = art.copy(cfg, false);
                        sLastLocalCoverHash = covHash;
                    }
                } catch (Throwable ignored) {}
            }
            if (art != null && !art.isRecycled() && !covHash.equals(lastCoverHash)) {
                int w = art.getWidth(), h = art.getHeight();
                int maxDim = Math.max(w, h);
                Bitmap outBmp = art;
                boolean created = false;
                if (maxDim > 1080) {
                    int nw = Math.max(1, (int) Math.round(w * 1080.0 / maxDim));
                    int nh = Math.max(1, (int) Math.round(h * 1080.0 / maxDim));
                    outBmp = Bitmap.createScaledBitmap(art, nw, nh, true);
                    created = true;
                }
                int[] qualities = {92, 85, 78};
                for (int q : qualities) {
                    ByteArrayOutputStream bos = new ByteArrayOutputStream();
                    if (outBmp.compress(Bitmap.CompressFormat.JPEG, q, bos)) {
                        byte[] jpg = bos.toByteArray();
                        if (jpg.length > 0 && jpg.length <= 900 * 1024) {
                            obj.put("cover_b64", Base64.encodeToString(jpg, Base64.NO_WRAP));
                            break;
                        }
                    }
                }
                if (created && !outBmp.isRecycled()) outBmp.recycle();
            }
            return obj;
        } catch (Throwable ignored) {
            return null;
        }
    }

    private static JSONObject snapshotFromController(Context ctx, MediaController mc, Bitmap fallbackArt, String lastCoverHash) {
        if (mc == null) return null;
        MediaMetadata md = mc.getMetadata();
        if (md == null) return null;
        String title = md.getString(MediaMetadata.METADATA_KEY_TITLE);
        if (title == null || title.trim().isEmpty()) {
            title = md.getString(MediaMetadata.METADATA_KEY_DISPLAY_TITLE);
        }
        if (title == null || title.trim().isEmpty()) return null;
        String artist = md.getString(MediaMetadata.METADATA_KEY_ARTIST);
        if (artist == null || artist.trim().isEmpty()) artist = md.getString(MediaMetadata.METADATA_KEY_ALBUM_ARTIST);
        if (artist == null || artist.trim().isEmpty()) artist = md.getString(MediaMetadata.METADATA_KEY_DISPLAY_SUBTITLE);
        String album = md.getString(MediaMetadata.METADATA_KEY_ALBUM);
        if (album == null || album.trim().isEmpty()) album = md.getString(MediaMetadata.METADATA_KEY_DISPLAY_DESCRIPTION);
        long durMs = md.getLong(MediaMetadata.METADATA_KEY_DURATION);
        PlaybackState ps = mc.getPlaybackState();
        int st = ps != null ? ps.getState() : PlaybackState.STATE_NONE;
        boolean playing = st == PlaybackState.STATE_PLAYING || st == PlaybackState.STATE_BUFFERING;
        long posMs = ps != null ? Math.max(0L, ps.getPosition()) : 0L;
        if (playing && ps != null && ps.getLastPositionUpdateTime() > 0L) {
            long delta = SystemClock.elapsedRealtime() - ps.getLastPositionUpdateTime();
            float spd = ps.getPlaybackSpeed();
            if (spd <= 0f || spd > 4f) spd = 1.0f;
            if (delta > 0L && delta < 3_600_000L) {
                posMs += Math.round(delta * spd);
            }
            if (durMs > 0L && posMs > durMs) posMs = durMs;
        }
        Bitmap art = md.getBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART);
        if (art == null) art = md.getBitmap(MediaMetadata.METADATA_KEY_ART);
        if (art == null) art = md.getBitmap(MediaMetadata.METADATA_KEY_DISPLAY_ICON);
        String coverUrl = null;
        String[] uriKeys = new String[]{
                MediaMetadata.METADATA_KEY_ALBUM_ART_URI,
                MediaMetadata.METADATA_KEY_ART_URI,
                MediaMetadata.METADATA_KEY_DISPLAY_ICON_URI
        };
        for (String uk : uriKeys) {
            String u = md.getString(uk);
            if (u == null || u.trim().isEmpty()) continue;
            u = u.trim();
            if (coverUrl == null && (u.startsWith("http://") || u.startsWith("https://"))) {
                coverUrl = upgradeCoverUrl(u);
            }
            int curMax = (art != null && !art.isRecycled()) ? Math.max(art.getWidth(), art.getHeight()) : 0;
            if (art == null || curMax < 512) {
                Bitmap uriArt = loadBitmapFromUri(ctx, u);
                if (uriArt != null && !uriArt.isRecycled()) {
                    int uMax = Math.max(uriArt.getWidth(), uriArt.getHeight());
                    if (art == null || uMax > curMax) {
                        art = uriArt;
                    }
                }
            }
        }
        if (art == null) art = fallbackArt;
        if (art == null) art = findNotificationArtForTitle(ctx, title);
        return packMediaSnapshot(title, artist, album, playing, posMs, durMs, art, coverUrl, lastCoverHash);
    }

    /** 四级回退捕获当前播放曲目：MediaSessionManager -> 活跃 MediaStyle Token -> 通知缓存 -> Root/Shizuku dumpsys。 */
    public static JSONObject captureActiveMediaSnapshot(Context ctx, String lastCoverHash) {
        if (ctx == null) return null;
        // Tier 1: MediaSessionManager
        try {
            MediaSessionManager msm = (MediaSessionManager) ctx.getSystemService(Context.MEDIA_SESSION_SERVICE);
            if (msm != null) {
                List<MediaController> list = msm.getActiveSessions(new ComponentName(ctx, AuraNotificationListener.class));
                if (list != null && !list.isEmpty()) {
                    MediaController pick = null;
                    for (MediaController mc : list) {
                        PlaybackState ps = mc.getPlaybackState();
                        MediaMetadata md = mc.getMetadata();
                        if (md == null) continue;
                        String t = md.getString(MediaMetadata.METADATA_KEY_TITLE);
                        if (t == null || t.trim().isEmpty()) t = md.getString(MediaMetadata.METADATA_KEY_DISPLAY_TITLE);
                        if (t == null || t.trim().isEmpty()) continue;
                        int st = ps != null ? ps.getState() : PlaybackState.STATE_NONE;
                        if (st == PlaybackState.STATE_PLAYING || st == PlaybackState.STATE_BUFFERING) {
                            pick = mc;
                            break;
                        }
                        if (pick == null) pick = mc;
                    }
                    if (pick != null) {
                        JSONObject j = snapshotFromController(ctx, pick, null, lastCoverHash);
                        if (j != null) {
                            lastMediaCaptureDiag = "通知监听·MediaSession";
                            return j;
                        }
                    }
                }
            }
        } catch (Throwable ignored) {}
        // Tier 2: 活跃 MediaStyle 通知内嵌 MediaSession.Token
        AuraNotificationListener inst = instance;
        if (inst != null) {
            try {
                StatusBarNotification[] sbns = inst.getActiveNotifications();
                if (sbns != null) {
                    for (StatusBarNotification sbn : sbns) {
                        Notification n = sbn.getNotification();
                        if (n == null || n.extras == null) continue;
                        android.media.session.MediaSession.Token tok =
                                n.extras.getParcelable(Notification.EXTRA_MEDIA_SESSION);
                        if (tok != null) {
                            MediaController mc = new MediaController(ctx, tok);
                            Bitmap art = null;
                            try {
                                Icon li = n.getLargeIcon();
                                if (li != null) {
                                    Drawable dr = li.loadDrawable(ctx);
                                    if (dr != null) {
                                        art = extractDrawableBitmap(dr, 512);
                                    }
                                }
                            } catch (Throwable ignored) {}
                            JSONObject j = snapshotFromController(ctx, mc, art, lastCoverHash);
                            if (j != null) {
                                lastMediaCaptureDiag = "通知监听·Token";
                                return j;
                            }
                        }
                    }
                }
            } catch (Throwable ignored) {}
        }
        // Tier 3: 最近 60s 的 MediaStyle 通知文本缓存
        CachedMediaNotif cached = lastMediaNotif;
        if (cached != null && System.currentTimeMillis() - cached.atMs <= 60_000L) {
            if (cached.token != null) {
                try {
                    JSONObject j = snapshotFromController(ctx, new MediaController(ctx, cached.token), cached.art, lastCoverHash);
                    if (j != null) {
                        lastMediaCaptureDiag = "通知监听·缓存";
                        return j;
                    }
                } catch (Throwable ignored) {}
            }
            JSONObject j = packMediaSnapshot(cached.title, cached.artist, cached.album, cached.playing, 0L, 0L, cached.art, null, lastCoverHash);
            if (j != null) {
                lastMediaCaptureDiag = "通知监听·缓存";
                return j;
            }
        }
        // Tier 4: Root/Shizuku dumpsys media_session 兜底（1.2s 节流，返回缓存副本时推进实时进度）
        if (PrivilegeManager.hasCachedPrivilege()) {
            long now = System.currentTimeMillis();
            if (now - lastShellMediaPollAt >= 1200L) {
                lastShellMediaPollAt = now;
                try {
                    lastShellMediaSnap = PrivilegeManager.captureActiveMediaViaShell();
                } catch (Throwable ignored) {
                    lastShellMediaSnap = null;
                }
            }
            JSONObject snap = lastShellMediaSnap;
            if (snap != null) {
                lastMediaCaptureDiag = "Shizuku/Root·dumpsys";
                try {
                    JSONObject copy = new JSONObject(snap.toString());
                    if (copy.optBoolean("playing", false)) {
                        long oldUp = copy.optLong("updated_unix_ms", now);
                        long dt = Math.max(0L, now - oldUp);
                        if (dt > 0L && dt < 30_000L) {
                            copy.put("position_secs", copy.optDouble("position_secs", 0.0) + dt / 1000.0);
                        }
                        copy.put("updated_unix_ms", now);
                    }
                    return copy;
                } catch (Throwable ignored) {
                    return snap;
                }
            }
        }
        if (isNotificationAccessEnabled(ctx)) {
            lastMediaCaptureDiag = "通知监听已开·暂无活跃媒体";
        } else if (PrivilegeManager.hasCachedPrivilege()) {
            lastMediaCaptureDiag = "未授通知权限·dumpsys暂无媒体";
        } else {
            lastMediaCaptureDiag = "未授权通知使用权";
        }
        return null;
    }

    /** 响应 PC 音乐岛反向播控（播放/暂停、上一曲、下一曲）。 */
    public static boolean sendMediaControl(Context ctx, String action) {
        if (ctx == null || action == null) return false;
        String act = action.trim().toLowerCase(Locale.US);
        MediaController target = null;
        try {
            MediaSessionManager msm = (MediaSessionManager) ctx.getSystemService(Context.MEDIA_SESSION_SERVICE);
            if (msm != null) {
                List<MediaController> list = msm.getActiveSessions(new ComponentName(ctx, AuraNotificationListener.class));
                if (list != null) {
                    for (MediaController mc : list) {
                        PlaybackState ps = mc.getPlaybackState();
                        if (ps != null && ps.getState() == PlaybackState.STATE_PLAYING) {
                            target = mc;
                            break;
                        }
                        if (target == null) target = mc;
                    }
                }
            }
        } catch (Throwable ignored) {}
        if (target == null && lastMediaNotif != null && lastMediaNotif.token != null) {
            try { target = new MediaController(ctx, lastMediaNotif.token); } catch (Throwable ignored) {}
        }
        if (target != null) {
            try {
                MediaController.TransportControls tc = target.getTransportControls();
                PlaybackState ps = target.getPlaybackState();
                boolean isPlaying = ps != null && ps.getState() == PlaybackState.STATE_PLAYING;
                if ("toggle".equals(act) || "play_pause".equals(act)) {
                    if (isPlaying) tc.pause(); else tc.play();
                    return true;
                } else if ("next".equals(act)) {
                    tc.skipToNext();
                    return true;
                } else if ("prev".equals(act)) {
                    tc.skipToPrevious();
                    return true;
                }
            } catch (Throwable ignored) {}
        }
        try {
            android.media.AudioManager am = (android.media.AudioManager) ctx.getSystemService(Context.AUDIO_SERVICE);
            if (am != null) {
                int kc = "next".equals(act) ? android.view.KeyEvent.KEYCODE_MEDIA_NEXT
                        : ("prev".equals(act) ? android.view.KeyEvent.KEYCODE_MEDIA_PREVIOUS
                        : android.view.KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE);
                am.dispatchMediaKeyEvent(new android.view.KeyEvent(android.view.KeyEvent.ACTION_DOWN, kc));
                am.dispatchMediaKeyEvent(new android.view.KeyEvent(android.view.KeyEvent.ACTION_UP, kc));
                return true;
            }
        } catch (Throwable ignored) {}
        return false;
    }
}
