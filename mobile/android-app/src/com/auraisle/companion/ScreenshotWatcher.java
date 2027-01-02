package com.auraisle.companion;

import android.app.Notification;
import android.app.NotificationManager;
import android.content.ContentResolver;
import android.content.ContentUris;
import android.content.Context;
import android.database.ContentObserver;
import android.database.Cursor;
import android.graphics.BitmapFactory;
import android.graphics.Color;
import android.net.ConnectivityManager;
import android.net.Network;
import android.net.NetworkCapabilities;
import android.net.Uri;
import android.os.Build;
import android.os.Environment;
import android.os.FileObserver;
import android.os.Handler;
import android.os.HandlerThread;
import android.provider.MediaStore;

import java.io.File;
import java.util.ArrayList;
import java.util.Collections;
import java.util.Iterator;
import java.util.List;
import java.util.Locale;
import java.util.Set;
import java.util.concurrent.ConcurrentHashMap;
import java.util.regex.Pattern;

/**
 * 手机截屏极速同步到电脑剪贴板：
 * - FileObserver 直抓 `.pending-*` 临时完成文件 + `CLOSE_WRITE`/`MOVED_TO`（绕过 ColorOS 1.5s IS_PENDING 延迟）
 * - 规范化文件名 30s 去重窗口（防止 `.pending-xxx-Screenshot_foo.jpg` 重命名后重复上传）
 * - ContentObserver `0 / 80 / 260 / 650ms` 连拍，即使 IS_PENDING=1 也立即尝试上传
 */
public final class ScreenshotWatcher {
    private static final Pattern PENDING_PREFIX = Pattern.compile("^\\.(pending|trashed)-\\d+-");
    private static final long DEDUPE_WINDOW_MS = 30_000L;
    private static final Set<Long> seenIds = Collections.newSetFromMap(new ConcurrentHashMap<>());
    private static final ConcurrentHashMap<String, Long> seenNormNames = new ConcurrentHashMap<>();
    private static final ConcurrentHashMap<Long, Integer> failCounts = new ConcurrentHashMap<>();

    private final Context ctx;
    private final Prefs prefs;
    private HandlerThread workerThread;
    private Handler worker;
    private ContentObserver observer;
    private final List<FileObserver> dirObservers = new ArrayList<>();
    private boolean registered = false;
    private int pendingRetryCount = 0;
    private volatile long startSec = 0L;

    private final Runnable burst0 = this::scanRecentScreenshots;
    private final Runnable burst1 = this::scanRecentScreenshots;
    private final Runnable burst2 = this::scanRecentScreenshots;
    private final Runnable burst3 = this::scanRecentScreenshots;
    private final Runnable retryTask = this::scanRecentScreenshots;

    public ScreenshotWatcher(Context ctx, Prefs prefs) {
        this.ctx = ctx.getApplicationContext();
        this.prefs = prefs;
    }

    private static String normalizeShotName(String name) {
        if (name == null) return "";
        return PENDING_PREFIX.matcher(name.trim()).replaceFirst("").toLowerCase(Locale.US);
    }

    private static boolean claimNormName(String rawName) {
        String norm = normalizeShotName(rawName);
        if (norm.isEmpty()) return true;
        long now = System.currentTimeMillis();
        if (seenNormNames.size() > 160) {
            Iterator<String> it = seenNormNames.keySet().iterator();
            while (it.hasNext()) {
                String k = it.next();
                Long ts = seenNormNames.get(k);
                if (ts == null || now - ts > DEDUPE_WINDOW_MS) it.remove();
            }
        }
        Long prev = seenNormNames.putIfAbsent(norm, now);
        if (prev != null) {
            if (now - prev < DEDUPE_WINDOW_MS) return false;
            seenNormNames.put(norm, now);
        }
        return true;
    }

    private static void releaseNormName(String rawName) {
        String norm = normalizeShotName(rawName);
        if (!norm.isEmpty()) seenNormNames.remove(norm);
    }

    public static boolean claimExternalShot(String rawName) {
        return claimNormName(rawName);
    }

    public static void releaseExternalShot(String rawName) {
        releaseNormName(rawName);
    }

    public void notifyExternalShotPushed(String normName) {
        postPushedNotif(Math.abs(normalizeShotName(normName).hashCode()));
    }

    private static boolean isNormNameSeenRecently(String rawName) {
        String norm = normalizeShotName(rawName);
        if (norm.isEmpty()) return false;
        Long prev = seenNormNames.get(norm);
        return prev != null && (System.currentTimeMillis() - prev) < DEDUPE_WINDOW_MS;
    }

    @SuppressWarnings("deprecation")
    public synchronized void start() {
        if (registered) return;
        try {
            startSec = (System.currentTimeMillis() / 1000L) - 5L;
            workerThread = new HandlerThread("aura-shot-watch");
            workerThread.start();
            worker = new Handler(workerThread.getLooper());
            observer = new ContentObserver(worker) {
                @Override
                public void onChange(boolean selfChange) {
                    pendingRetryCount = 0;
                    scheduleBurst();
                }

                @Override
                public void onChange(boolean selfChange, Uri uri) {
                    pendingRetryCount = 0;
                    scheduleBurst();
                }

                @Override
                public void onChange(boolean selfChange, Uri uri, int flags) {
                    pendingRetryCount = 0;
                    scheduleBurst();
                }
            };
            ctx.getContentResolver().registerContentObserver(
                    MediaStore.Images.Media.EXTERNAL_CONTENT_URI,
                    true,
                    observer
            );
            startDirObserver(new File(Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_PICTURES), "Screenshots"));
            startDirObserver(new File(Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DCIM), "Screenshots"));
            registered = true;
        } catch (Throwable ignored) {}
    }

    @SuppressWarnings("deprecation")
    private void startDirObserver(final File dir) {
        try {
            if (dir == null || !dir.exists() || !dir.isDirectory()) return;
            int mask = FileObserver.CLOSE_WRITE | FileObserver.MOVED_TO;
            FileObserver fo;
            if (Build.VERSION.SDK_INT >= 29) {
                fo = new FileObserver(dir, mask) {
                    @Override
                    public void onEvent(int event, String path) {
                        handleDirEvent(dir, path);
                    }
                };
            } else {
                fo = new FileObserver(dir.getAbsolutePath(), mask) {
                    @Override
                    public void onEvent(int event, String path) {
                        handleDirEvent(dir, path);
                    }
                };
            }
            fo.startWatching();
            dirObservers.add(fo);
        } catch (Throwable ignored) {}
    }

    private static boolean hasCompleteImageTrailer(File file) {
        String low = file.getName().toLowerCase(Locale.US);
        long len = file.length();
        if (len < 64L) return false;
        try (java.io.RandomAccessFile raf = new java.io.RandomAccessFile(file, "r")) {
            int tailLen = (int) Math.min(len, 64L);
            byte[] tail = new byte[tailLen];
            raf.seek(len - tailLen);
            raf.readFully(tail);
            if (low.endsWith(".jpg") || low.endsWith(".jpeg")) {
                for (int i = tailLen - 2; i >= 0; i--) {
                    if ((tail[i] & 0xFF) == 0xFF && (tail[i + 1] & 0xFF) == 0xD9) return true;
                }
                return false;
            }
            if (low.endsWith(".png")) {
                for (int i = tailLen - 8; i >= 0; i--) {
                    if (tail[i] == 'I' && tail[i + 1] == 'E' && tail[i + 2] == 'N' && tail[i + 3] == 'D') return true;
                }
                return false;
            }
            return true;
        } catch (Throwable ignored) {
            return false;
        }
    }

    private boolean fanoutEncodedShot(AuraClient.EncodedImage enc) {
        if (enc == null) return false;
        java.util.List<Prefs.SavedPc> targets = prefs.getSyncEnabledPcs();
        if (targets.isEmpty()) return false;
        final java.util.concurrent.atomic.AtomicBoolean anyOk = new java.util.concurrent.atomic.AtomicBoolean(false);
        java.util.List<Thread> workers = new java.util.ArrayList<>(targets.size());
        for (final Prefs.SavedPc pc : targets) {
            final AuraClient.Endpoint ep = AuraClient.Endpoint.fromSavedPc(prefs, pc);
            Thread t = new Thread(() -> {
                if (AuraClient.postClipboardRawBytes(prefs, ep, enc.bytes, enc.mime)) {
                    anyOk.set(true);
                }
            }, "aura-shot-tx");
            t.start();
            workers.add(t);
        }
        for (Thread t : workers) {
            try { t.join(8_000L); } catch (InterruptedException ignored) {}
        }
        return anyOk.get();
    }

    private void handleDirEvent(final File dir, final String path) {
        if (worker == null) return;
        if (path != null && !path.isEmpty()) {
            String low = path.toLowerCase(Locale.US);
            boolean imgExt = low.endsWith(".png") || low.endsWith(".jpg") || low.endsWith(".jpeg") || low.endsWith(".webp");
            if (imgExt) {
                if (isNormNameSeenRecently(path)) return;
                final File file = new File(dir, path);
                // 快速双采样稳定检测（去除冗余 decodeFile bounds 调用）：确认文件尾完整后单次编码并扇出
                worker.postDelayed(() -> {
                    if (!prefs.isAutoPushScreenshots() || prefs.getSyncEnabledPcs().isEmpty() || !isLanLikelyAvailable()) return;
                    try {
                        long s1 = file.exists() && file.isFile() ? file.length() : 0L;
                        if (s1 > 4096L) {
                            try { Thread.sleep(15L); } catch (InterruptedException ie) { return; }
                            long s2 = file.length();
                            if (s2 == s1 && hasCompleteImageTrailer(file)) {
                                if (!claimNormName(path)) return;
                                new Thread(() -> {
                                    AuraClient.EncodedImage enc = AuraClient.prepareClipboardFile(file);
                                    boolean ok = enc != null && fanoutEncodedShot(enc);
                                    if (ok) {
                                        postPushedNotif(Math.abs(normalizeShotName(path).hashCode()));
                                    } else {
                                        releaseNormName(path);
                                        if (worker != null) {
                                            worker.post(() -> {
                                                pendingRetryCount = 0;
                                                scheduleBurst();
                                            });
                                        }
                                    }
                                }, "aura-shot-up").start();
                                return;
                            }
                        }
                    } catch (Throwable ignored) {}
                    pendingRetryCount = 0;
                    scheduleBurst();
                }, 10L);
                return;
            }
        }
        worker.post(() -> {
            pendingRetryCount = 0;
            scheduleBurst();
        });
    }

    public synchronized void stop() {
        if (!registered) return;
        try {
            if (observer != null) ctx.getContentResolver().unregisterContentObserver(observer);
        } catch (Throwable ignored) {}
        for (FileObserver fo : dirObservers) {
            try { fo.stopWatching(); } catch (Throwable ignored) {}
        }
        dirObservers.clear();
        if (worker != null) worker.removeCallbacksAndMessages(null);
        if (workerThread != null) {
            try { workerThread.quitSafely(); } catch (Throwable ignored) {}
        }
        observer = null;
        worker = null;
        workerThread = null;
        registered = false;
    }

    private void scheduleBurst() {
        if (worker == null) return;
        worker.removeCallbacks(burst0);
        worker.removeCallbacks(burst1);
        worker.removeCallbacks(burst2);
        worker.removeCallbacks(burst3);
        worker.post(burst0);
        worker.postDelayed(burst1, 80L);
        worker.postDelayed(burst2, 260L);
        worker.postDelayed(burst3, 650L);
    }

    private void scheduleRetry(long delayMs) {
        if (worker == null) return;
        worker.removeCallbacks(retryTask);
        worker.postDelayed(retryTask, delayMs);
    }

    @SuppressWarnings("deprecation")
    private boolean isLanLikelyAvailable() {
        try {
            if (AuraClient.hasAnyUsableLanInterface(ctx)) return true;
            ConnectivityManager cm = (ConnectivityManager) ctx.getSystemService(Context.CONNECTIVITY_SERVICE);
            if (cm == null) return true;
            Network[] all = cm.getAllNetworks();
            if (all == null || all.length == 0) return true;
            for (Network net : all) {
                NetworkCapabilities caps = cm.getNetworkCapabilities(net);
                if (caps == null) continue;
                if (caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI)
                        || caps.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET)
                        || (Build.VERSION.SDK_INT >= 31 && caps.hasTransport(NetworkCapabilities.TRANSPORT_USB))) {
                    return true;
                }
            }
            return false;
        } catch (Throwable ignored) {
            return true;
        }
    }

    @SuppressWarnings("deprecation")
    private void scanRecentScreenshots() {
        if (!prefs.isAutoPushScreenshots() || prefs.getSyncEnabledPcs().isEmpty() || !isLanLikelyAvailable()) return;
        long nowSec = System.currentTimeMillis() / 1000L;
        long minSec = Math.max(startSec, nowSec - 45L);
        ContentResolver cr = ctx.getContentResolver();
        Uri queryUri = Build.VERSION.SDK_INT >= 29
                ? MediaStore.setIncludePending(MediaStore.Images.Media.EXTERNAL_CONTENT_URI)
                : MediaStore.Images.Media.EXTERNAL_CONTENT_URI;
        String[] proj = Build.VERSION.SDK_INT >= 29
                ? new String[]{
                MediaStore.Images.Media._ID,
                MediaStore.Images.Media.DISPLAY_NAME,
                MediaStore.Images.Media.RELATIVE_PATH,
                MediaStore.Images.Media.BUCKET_DISPLAY_NAME,
                MediaStore.Images.Media.DATE_ADDED,
                MediaStore.Images.Media.DATE_MODIFIED,
                MediaStore.Images.Media.SIZE,
                MediaStore.Images.Media.IS_PENDING
        }
                : new String[]{
                MediaStore.Images.Media._ID,
                MediaStore.Images.Media.DISPLAY_NAME,
                MediaStore.Images.Media.DATA,
                MediaStore.Images.Media.BUCKET_DISPLAY_NAME,
                MediaStore.Images.Media.DATE_ADDED,
                MediaStore.Images.Media.DATE_MODIFIED,
                MediaStore.Images.Media.SIZE
        };
        boolean sawPendingShot = false;
        boolean needFailRetry = false;
        try (Cursor cur = cr.query(
                queryUri,
                proj,
                MediaStore.Images.Media.DATE_ADDED + ">=? OR " + MediaStore.Images.Media.DATE_MODIFIED + ">=?",
                new String[]{String.valueOf(minSec), String.valueOf(minSec)},
                MediaStore.Images.Media.DATE_MODIFIED + " DESC"
        )) {
            if (cur == null) return;
            int checked = 0;
            while (cur.moveToNext() && checked < 8) {
                checked++;
                long id = cur.getLong(0);
                String name = cur.getString(1) == null ? "" : cur.getString(1);
                String path = cur.getString(2) == null ? "" : cur.getString(2);
                String bucket = cur.getString(3) == null ? "" : cur.getString(3);
                long added = cur.getLong(4);
                long modified = cur.getLong(5);
                if (Math.max(added, modified) < minSec) continue;
                int pending = (Build.VERSION.SDK_INT >= 29 && cur.getColumnCount() > 7) ? cur.getInt(7) : 0;

                String lower = (name + " " + path + " " + bucket).toLowerCase(Locale.US);
                boolean isShot = lower.contains("screenshot")
                        || lower.contains("screen_shot")
                        || lower.contains("screenclip")
                        || lower.contains("截屏")
                        || lower.contains("截图");
                if (!isShot) continue;

                if (isNormNameSeenRecently(name) || seenIds.contains(id)) {
                    seenIds.add(id);
                    continue;
                }
                if (!claimNormName(name)) continue;

                Uri uri = ContentUris.withAppendedId(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, id);
                AuraClient.EncodedImage enc = AuraClient.prepareClipboardImage(cr, uri);
                boolean ok = fanoutEncodedShot(enc);
                if (ok) {
                    if (seenIds.size() > 200) seenIds.clear();
                    seenIds.add(id);
                    failCounts.remove(id);
                    postPushedNotif(id);
                } else {
                    releaseNormName(name);
                    if (pending != 0) {
                        // IS_PENDING=1 且字节尚未落盘完整：100ms 后快速再试
                        sawPendingShot = true;
                    } else {
                        int prevFails = failCounts.getOrDefault(id, 0);
                        if (prevFails < 4) {
                            failCounts.put(id, prevFails + 1);
                            needFailRetry = true;
                        } else {
                            failCounts.remove(id);
                            if (isLanLikelyAvailable()) {
                                postFailedNotif(id);
                            }
                        }
                    }
                }
            }
        } catch (Throwable ignored) {}

        if (sawPendingShot && pendingRetryCount < 18) {
            pendingRetryCount++;
            scheduleRetry(100L);
        } else if (needFailRetry) {
            long delay = pendingRetryCount == 0 ? 180L : (pendingRetryCount == 1 ? 380L : (pendingRetryCount == 2 ? 750L : 1500L));
            pendingRetryCount = Math.min(4, pendingRetryCount + 1);
            scheduleRetry(delay);
        } else {
            pendingRetryCount = 0;
        }
    }

    private void postPushedNotif(long id) {
        try {
            NotificationManager nm = (NotificationManager) ctx.getSystemService(Context.NOTIFICATION_SERVICE);
            if (nm == null) return;
            Notification n = new Notification.Builder(ctx, AuraForegroundService.FILES_CHANNEL_ID)
                    .setSmallIcon(R.drawable.ic_notif_island)
                    .setColor(Color.parseColor("#1677FF"))
                    .setContentTitle("截屏已同步剪贴板")
                    .setContentText("电脑可直接 Ctrl+V 粘贴")
                    .setAutoCancel(true)
                    .build();
            nm.notify(3200 + (int) Math.abs(id % 100), n);
        } catch (Throwable ignored) {}
    }

    private void postFailedNotif(long id) {
        try {
            NotificationManager nm = (NotificationManager) ctx.getSystemService(Context.NOTIFICATION_SERVICE);
            if (nm == null) return;
            Notification n = new Notification.Builder(ctx, AuraForegroundService.FILES_CHANNEL_ID)
                    .setSmallIcon(R.drawable.ic_notif_island)
                    .setColor(Color.parseColor("#1677FF"))
                    .setContentTitle("截屏同步剪贴板失败")
                    .setContentText("请检查与电脑的连接")
                    .setAutoCancel(true)
                    .build();
            nm.notify(3300 + (int) Math.abs(id % 100), n);
        } catch (Throwable ignored) {}
    }
}
