package com.auraisle.companion;

import android.app.AlarmManager;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.graphics.Color;
import android.media.AudioAttributes;
import android.media.Ringtone;
import android.media.RingtoneManager;
import android.net.ConnectivityManager;
import android.net.Network;
import android.net.NetworkCapabilities;
import android.net.NetworkRequest;
import android.net.Uri;
import android.net.wifi.WifiManager;
import android.os.BatteryManager;
import android.os.Build;
import android.os.IBinder;
import android.os.PowerManager;
import android.os.VibrationEffect;
import android.os.Vibrator;
import android.webkit.MimeTypeMap;

import org.json.JSONArray;
import org.json.JSONObject;

import java.util.Collections;
import java.util.HashSet;
import java.util.Locale;
import java.util.Set;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.atomic.AtomicBoolean;

/**
 * 保活互联服务（v6.0.4）：
 * - Shizuku UserService 事件推送剪贴板（0 轮询）
 * - 手机截屏自动监听秒推电脑置物架（F2，零 Root）
 * - AI 权限审批高优先级通知快捷「允许 / 拒绝」（F4）
 * - Wi-Fi 切换自动重连与电脑 IP 变更无感漫游（F8）
 * - 端到端加密断点续传自动接收文件 + 写入本机历史记录（F7 + F9）
 */
public class AuraForegroundService extends Service {
    public static final String CHANNEL_ID = "auraisle_link_ch";
    public static final String FILES_CHANNEL_ID = "auraisle_files_ch";
    public static final String AI_ASK_CHANNEL_ID = "auraisle_ai_ask_ch";
    public static final String URL_HANDOFF_CHANNEL_ID = "auraisle_url_handoff_v2";
    public static final String ACTION_PUSH_CLIP = "com.auraisle.companion.PUSH_CLIP";
    public static final String ACTION_STOP = "com.auraisle.companion.STOP";
    public static final String ACTION_CANCEL_TRANSFER = "com.auraisle.companion.CANCEL_TRANSFER";
    public static final String ACTION_STOP_RING = "com.auraisle.companion.STOP_RING";
    public static final String ACTION_SYNC_SETTINGS = "com.auraisle.companion.SYNC_SETTINGS";
    public static final String ACTION_FILES_UPDATED = "com.auraisle.companion.FILES_UPDATED";
    public static final String ACTION_TRANSFER_PROGRESS = "com.auraisle.companion.TRANSFER_PROGRESS";
    public static final String ACTION_LINKS_CHANGED = "com.auraisle.companion.LINKS_CHANGED";
    public static final String ACTION_URL_HANDOFF = "com.auraisle.companion.URL_HANDOFF";
    public static final String EXTRA_URL = "url";
    public static final String EXTRA_FROM = "from";
    public static final String EXTRA_AUTO_OPEN = "auto_open";

    private static volatile boolean serviceRunning = false;
    private static volatile String lastSyncedClip = "";
    private static volatile long lastSyncedAt = 0L;
    private static volatile String lastSyncedImgUri = "";
    private static volatile long lastSyncedImgAt = 0L;
    private static volatile AtomicBoolean activeDownloadCancel;
    public static volatile JSONObject sLatestRemoteMedia = null;
    public static final ConcurrentHashMap<String, JSONObject> sRemoteMediaByPc = new ConcurrentHashMap<>();
    private static final ConcurrentHashMap<String, String> sRemoteMediaSigByPc = new ConcurrentHashMap<>();

    public static void putRemoteMedia(Prefs prefs, String pcKey, JSONObject np) {
        if (pcKey != null && !pcKey.isEmpty()) {
            if (np != null) sRemoteMediaByPc.put(pcKey, np);
            else sRemoteMediaByPc.remove(pcKey);
        }
        sLatestRemoteMedia = getActiveRemoteMedia(prefs);
    }

    /** 按「当前正在同步音频的电脑 -> 正在播放的电脑 -> 任意有曲目电脑 -> 主控电脑」确定唯一媒体源。 */
    public static AuraClient.Endpoint resolveActiveMediaEndpoint(Prefs prefs) {
        if (prefs == null) return null;
        AudioSyncService.LiveState st = AudioSyncService.getLiveState();
        java.util.List<Prefs.SavedPc> saved = prefs.getSavedPcs();
        if (st.active && st.pcKey != null && !st.pcKey.isEmpty()) {
            for (Prefs.SavedPc pc : saved) {
                if (st.pcKey.equals(pc.stableKey())) {
                    return AuraClient.Endpoint.fromSavedPc(prefs, pc);
                }
            }
        }
        for (Prefs.SavedPc pc : saved) {
            JSONObject np = sRemoteMediaByPc.get(pc.stableKey());
            if (np != null && !np.optString("title", "").trim().isEmpty() && np.optBoolean("playing", false)) {
                return AuraClient.Endpoint.fromSavedPc(prefs, pc);
            }
        }
        for (Prefs.SavedPc pc : saved) {
            JSONObject np = sRemoteMediaByPc.get(pc.stableKey());
            if (np != null && !np.optString("title", "").trim().isEmpty()) {
                return AuraClient.Endpoint.fromSavedPc(prefs, pc);
            }
        }
        return AuraClient.Endpoint.fromPrefs(prefs);
    }

    public static JSONObject getActiveRemoteMedia(Prefs prefs) {
        AudioSyncService.LiveState st = AudioSyncService.getLiveState();
        if (st.active && st.pcKey != null && !st.pcKey.isEmpty()) {
            return sRemoteMediaByPc.get(st.pcKey);
        }
        AuraClient.Endpoint ep = resolveActiveMediaEndpoint(prefs);
        if (ep != null && ep.key != null && !ep.key.isEmpty()) {
            JSONObject np = sRemoteMediaByPc.get(ep.key);
            if (np != null) return np;
        }
        return sLatestRemoteMedia;
    }
    private static volatile String lastPassiveUrl = "";
    private static volatile long lastPassiveUrlAtMs = 0L;
    private static volatile String lastDirectUrl = "";
    private static volatile long lastDirectUrlAtMs = 0L;
    private static final ConcurrentHashMap<String, Boolean> CONNECTED_MAP = new ConcurrentHashMap<>();

    private static final class PcLink {
        final AuraClient.Endpoint ep;
        final String sig;
        final AtomicBoolean alive = new AtomicBoolean(true);
        Thread sseThread;
        volatile boolean connected = false;
        volatile String lastSeenClipId = "";
        volatile boolean initialStateSeeded = false;
        volatile long lastAppliedRoleRev = 0L;

        PcLink(AuraClient.Endpoint ep, String sig) {
            this.ep = ep;
            this.sig = sig;
        }
    }

    private final AtomicBoolean running = new AtomicBoolean(false);
    private final Set<String> downloadingIds = Collections.newSetFromMap(new ConcurrentHashMap<>());
    private final Set<String> notifiedClipImgKeys = Collections.newSetFromMap(new ConcurrentHashMap<>());
    private final Set<Long> notifiedAskIds = Collections.newSetFromMap(new ConcurrentHashMap<>());
    private final ConcurrentHashMap<String, PcLink> activeLinks = new ConcurrentHashMap<>();
    private ExecutorService downloadExec;
    private ExecutorService fanoutExec;
    private Prefs prefs;
    private Thread telemThread;
    private Thread clipWatchThread;
    private ClipboardManager clipMgr;
    private ScreenshotWatcher shotWatcher;
    private ConnectivityManager.NetworkCallback wifiCallback;
    private android.content.BroadcastReceiver tetherRx;
    private volatile long lastFastRoamAtMs = 0L;
    private final Runnable netRoamTask = () -> {
        if (prefs == null || !prefs.hasConnection()) return;
        new Thread(() -> {
            try {
                AuraClient.invalidateNetCache();
                boolean roamed = AuraClient.roamByDeviceIdFast(AuraForegroundService.this, prefs);
                reconcilePcLinks();
                wakeAllSseLinks();
                if (roamed) {
                    NotificationManager nm = (NotificationManager) getSystemService(NOTIFICATION_SERVICE);
                    if (nm != null) nm.notify(1001, buildNotif());
                    AuraStatusWidgetProvider.updateAll(AuraForegroundService.this);
                    try { sendBroadcast(new Intent(ACTION_FILES_UPDATED).setPackage(getPackageName())); } catch (Throwable ignored) {}
                }
            } catch (Throwable ignored) {}
        }, "aura-net-roam").start();
    };
    private Ringtone activeRingtone;
    private Vibrator activeVibrator;
    private final android.os.Handler ringHandler = new android.os.Handler(android.os.Looper.getMainLooper());
    private final Runnable stopRingTask = this::stopFindPhoneRing;
    private boolean userStopped = false;
    private long lastBatteryPushAt = 0L;
    private boolean lastPushedDnd = false;
    private WifiManager.WifiLock wifiLock;
    private volatile boolean linkConnected = false;
    private volatile String liveSummary = "剪贴板与文件实时同步中";
    private volatile String lastStatusSubText = "等待网络";

    public static boolean isPcConnected(String key) {
        return key != null && Boolean.TRUE.equals(CONNECTED_MAP.get(key));
    }

    public static int getConnectedPcCount() {
        int n = 0;
        for (Boolean v : CONNECTED_MAP.values()) {
            if (Boolean.TRUE.equals(v)) n++;
        }
        return n;
    }

    private final ClipboardManager.OnPrimaryClipChangedListener clipListener = () -> {
        if (!running.get() || prefs == null || !prefs.isBidirectionalClip()) return;
        try {
            if (clipMgr == null || !clipMgr.hasPrimaryClip()) return;
            ClipData cd = clipMgr.getPrimaryClip();
            if (cd == null || cd.getItemCount() == 0) return;
            ClipData.Item item = cd.getItemAt(0);
            Uri uri = item.getUri();
            if (uri != null) {
                boolean isImage = cd.getDescription() != null && cd.getDescription().hasMimeType("image/*");
                if (!isImage) {
                    String mime = getContentResolver().getType(uri);
                    isImage = mime != null && mime.startsWith("image/");
                }
                if (isImage) {
                    pushClipImageUriIfNew(uri);
                    return;
                }
            }
            CharSequence cs = item.coerceToText(this);
            if (cs == null || cs.length() == 0) return;
            pushClipIfNew(cs.toString());
        } catch (Throwable ignored) {}
    };

    private void onPrivilegedClipChanged(String raw) {
        if (raw == null || raw.isEmpty()) return;
        if (raw.startsWith(AuraUserService.IMG_URI_PREFIX)) {
            String uriStr = raw.substring(AuraUserService.IMG_URI_PREFIX.length()).trim();
            if (!uriStr.isEmpty()) {
                try { pushClipImageUriIfNew(Uri.parse(uriStr)); } catch (Throwable ignored) {}
            }
            return;
        }
        pushClipIfNew(raw);
    }

    private void pushClipImageUriIfNew(final Uri uri) {
        if (uri == null || !running.get() || prefs == null || !prefs.isBidirectionalClip()) return;
        final java.util.List<Prefs.SavedPc> targets = prefs.getSyncEnabledPcs();
        if (targets.isEmpty()) return;
        final String uriStr = uri.toString();
        long now = System.currentTimeMillis();
        if (uriStr.equals(lastSyncedImgUri) && now - lastSyncedImgAt < 8_000L) return;
        lastSyncedImgUri = uriStr;
        lastSyncedImgAt = now;
        ExecutorService ex = fanoutExec;
        if (ex != null && !ex.isShutdown()) {
            ex.execute(() -> {
                AuraClient.EncodedImage enc = AuraClient.prepareClipboardImage(getContentResolver(), uri);
                if (enc == null) {
                    if (uriStr.equals(lastSyncedImgUri)) lastSyncedImgUri = "";
                    return;
                }
                boolean anyOk = fanoutImageBytes(enc, targets);
                if (!anyOk && uriStr.equals(lastSyncedImgUri)) {
                    lastSyncedImgUri = "";
                }
            });
        }
    }

    private void handleRootShotBytes(final String normName, final String mime, final byte[] bytes) {
        if (!running.get() || prefs == null || !prefs.isAutoPushScreenshots()) return;
        final java.util.List<Prefs.SavedPc> targets = prefs.getSyncEnabledPcs();
        if (targets.isEmpty() || bytes == null || bytes.length == 0) return;
        if (!ScreenshotWatcher.claimExternalShot(normName)) return;
        ExecutorService ex = fanoutExec;
        if (ex == null || ex.isShutdown()) {
            ScreenshotWatcher.releaseExternalShot(normName);
            return;
        }
        ex.execute(() -> {
            AuraClient.EncodedImage enc = new AuraClient.EncodedImage(bytes, mime == null || mime.isEmpty() ? "image/jpeg" : mime);
            boolean ok = fanoutImageBytes(enc, targets);
            if (ok) {
                if (shotWatcher != null) shotWatcher.notifyExternalShotPushed(normName);
            } else {
                ScreenshotWatcher.releaseExternalShot(normName);
            }
        });
    }

    private void ensureRootClipBridgeAsync() {
        new Thread(() -> {
            try {
                boolean hasRoot = PrivilegeManager.probe(AuraForegroundService.this, true).rootSuAvailable;
                if (!hasRoot || !running.get()) return;
                RootClipboardBridge.start(
                        AuraForegroundService.this,
                        new RootClipboardBridge.ClipCallback() {
                            @Override public void onText(String text) { pushClipIfNew(text); }
                            @Override public void onImageUri(String uriStr) {
                                try { pushClipImageUriIfNew(Uri.parse(uriStr)); } catch (Throwable ignored) {}
                            }
                        },
                        AuraForegroundService.this::handleRootShotBytes,
                        prefs != null && prefs.isAutoPushScreenshots()
                );
            } catch (Throwable ignored) {}
        }, "aura-root-clip-boot").start();
    }

    private final ShizukuClient.StatusListener shizukuBindListener = () -> {
        try {
            if (ShizukuClient.isRunning() && ShizukuClient.hasPermission()) {
                ShizukuClient.bindUserService(this, this::onPrivilegedClipChanged);
            }
        } catch (Throwable ignored) {}
    };

    public static boolean isRunning() {
        return serviceRunning;
    }

    public static void cancelActiveDownload() {
        AtomicBoolean c = activeDownloadCancel;
        if (c != null) c.set(true);
    }

    public static void noteRemoteOrLocalClip(String text) {
        if (text == null || text.isEmpty()) return;
        lastSyncedClip = text;
        lastSyncedAt = System.currentTimeMillis();
    }

    private boolean fanoutImageBytes(AuraClient.EncodedImage enc, java.util.List<Prefs.SavedPc> targets) {
        if (enc == null || targets == null || targets.isEmpty()) return false;
        final java.util.concurrent.atomic.AtomicBoolean anyOk = new java.util.concurrent.atomic.AtomicBoolean(false);
        java.util.List<Thread> workers = new java.util.ArrayList<>(targets.size());
        for (final Prefs.SavedPc pc : targets) {
            final AuraClient.Endpoint ep = AuraClient.Endpoint.fromSavedPc(prefs, pc);
            Thread t = new Thread(() -> {
                if (AuraClient.postClipboardRawBytes(prefs, ep, enc.bytes, enc.mime)) {
                    anyOk.set(true);
                }
            }, "aura-clip-img-tx");
            t.start();
            workers.add(t);
        }
        for (Thread t : workers) {
            try { t.join(16_000L); } catch (InterruptedException ignored) {}
        }
        return anyOk.get();
    }

    private boolean fanoutText(String payload, java.util.List<Prefs.SavedPc> targets) {
        if (payload == null || payload.isEmpty() || targets == null || targets.isEmpty()) return false;
        final java.util.concurrent.atomic.AtomicBoolean anyOk = new java.util.concurrent.atomic.AtomicBoolean(false);
        java.util.List<Thread> workers = new java.util.ArrayList<>(targets.size());
        for (final Prefs.SavedPc pc : targets) {
            final AuraClient.Endpoint ep = AuraClient.Endpoint.fromSavedPc(prefs, pc);
            Thread t = new Thread(() -> {
                if (AuraClient.postClipboardText(prefs, ep, payload)) {
                    anyOk.set(true);
                }
            }, "aura-clip-tx");
            t.start();
            workers.add(t);
        }
        for (Thread t : workers) {
            try { t.join(6_500L); } catch (InterruptedException ignored) {}
        }
        return anyOk.get();
    }

    private void pushClipIfNew(final String raw) {
        if (raw == null || raw.isEmpty() || prefs == null || !prefs.isBidirectionalClip()) return;
        final java.util.List<Prefs.SavedPc> targets = prefs.getSyncEnabledPcs();
        if (targets.isEmpty()) return;
        if (raw.equals(lastSyncedClip) && System.currentTimeMillis() - lastSyncedAt < 8_000L) return;
        if (raw.equals(lastSyncedClip)) return;
        ExecutorService ex = fanoutExec;
        if (ex == null || ex.isShutdown()) return;
        ex.execute(() -> {
            if (fanoutText(raw, targets)) {
                lastSyncedClip = raw;
                lastSyncedAt = System.currentTimeMillis();
            } else {
                // 全部失败时 350ms 后重试一次，且不锁定 lastSyncedClip 防止后续永久跳过
                try { Thread.sleep(350L); } catch (InterruptedException ie) { return; }
                if (fanoutText(raw, prefs.getSyncEnabledPcs())) {
                    lastSyncedClip = raw;
                    lastSyncedAt = System.currentTimeMillis();
                }
            }
        });
    }

    @Override
    public void onCreate() {
        super.onCreate();
        AuraClient.init(this);
        PrivilegeManager.init(this);
        ShizukuClient.addListener(shizukuBindListener);
        ShizukuClient.requestBinder(this);
        ShizukuClient.bindUserService(this, this::onPrivilegedClipChanged);
        prefs = new Prefs(this);
        downloadExec = Executors.newSingleThreadExecutor();
        fanoutExec = Executors.newFixedThreadPool(2);
        shotWatcher = new ScreenshotWatcher(this, prefs);
        ensureChannels();
        syncScreenshotWatcher();
        registerWifiCallback();
        KeepAliveHelper.scheduleWatchdog(this);
        acquireLowLatencyWifiLock();
        try {
            clipMgr = (ClipboardManager) getSystemService(CLIPBOARD_SERVICE);
            if (clipMgr != null) clipMgr.addPrimaryClipChangedListener(clipListener);
        } catch (Throwable ignored) {}
    }

    @SuppressWarnings("deprecation")
    private void acquireLowLatencyWifiLock() {
        try {
            WifiManager wm = (WifiManager) getApplicationContext().getSystemService(Context.WIFI_SERVICE);
            if (wm == null) return;
            int mode = Build.VERSION.SDK_INT >= 29
                    ? WifiManager.WIFI_MODE_FULL_LOW_LATENCY
                    : WifiManager.WIFI_MODE_FULL_HIGH_PERF;
            wifiLock = wm.createWifiLock(mode, "auraisle-link-ll");
            wifiLock.setReferenceCounted(false);
            wifiLock.acquire();
        } catch (Throwable ignored) {}
    }

    private void syncScreenshotWatcher() {
        if (shotWatcher == null || prefs == null) return;
        boolean on = prefs.isAutoPushScreenshots();
        RootClipboardBridge.setScreenshotWatchEnabled(on);
        if (on) shotWatcher.start();
        else shotWatcher.stop();
    }

    private void scheduleNetRoam() {
        ringHandler.removeCallbacks(netRoamTask);
        ringHandler.postDelayed(netRoamTask, 250L);
    }

    private void wakeAllSseLinks() {
        for (PcLink link : activeLinks.values()) {
            if (link != null && !link.connected && link.sseThread != null) {
                link.sseThread.interrupt();
            }
        }
    }

    private void registerWifiCallback() {
        try {
            ConnectivityManager cm = (ConnectivityManager) getSystemService(CONNECTIVITY_SERVICE);
            if (cm != null) {
                NetworkRequest.Builder rb = new NetworkRequest.Builder()
                        .addTransportType(NetworkCapabilities.TRANSPORT_WIFI)
                        .addTransportType(NetworkCapabilities.TRANSPORT_ETHERNET);
                if (Build.VERSION.SDK_INT >= 31) {
                    rb.addTransportType(NetworkCapabilities.TRANSPORT_USB);
                }
                wifiCallback = new ConnectivityManager.NetworkCallback() {
                    @Override
                    public void onAvailable(Network network) {
                        scheduleNetRoam();
                    }
                };
                cm.registerNetworkCallback(rb.build(), wifiCallback);
            }
        } catch (Throwable ignored) {}
        try {
            if (tetherRx == null) {
                tetherRx = new android.content.BroadcastReceiver() {
                    @Override
                    public void onReceive(Context context, Intent intent) {
                        scheduleNetRoam();
                    }
                };
                IntentFilter tf = new IntentFilter();
                tf.addAction("android.net.conn.TETHER_STATE_CHANGED");
                tf.addAction("android.hardware.usb.action.USB_STATE");
                if (Build.VERSION.SDK_INT >= 33) {
                    registerReceiver(tetherRx, tf, Context.RECEIVER_EXPORTED);
                } else {
                    registerReceiver(tetherRx, tf);
                }
            }
        } catch (Throwable ignored) {}
    }

    private void broadcastLinksChanged() {
        try {
            sendBroadcast(new Intent(ACTION_LINKS_CHANGED).setPackage(getPackageName()));
        } catch (Throwable ignored) {}
    }

    private void updateNotificationFromLinks() {
        int cnt = getConnectedPcCount();
        linkConnected = cnt > 0;
        if (cnt > 0) {
            String enc = prefs.isE2eeEnabled() ? "加密" : "";
            String priv = (ShizukuClient.isClipEventActive() || (ShizukuClient.isRunning() && ShizukuClient.hasPermission()))
                    ? "Shizuku"
                    : PrivilegeManager.hasCachedPrivilege() ? "Root" : "";
            if (!priv.isEmpty() && !enc.isEmpty()) lastStatusSubText = priv + " · " + enc;
            else if (!priv.isEmpty()) lastStatusSubText = priv;
            else if (!enc.isEmpty()) lastStatusSubText = enc;
            else lastStatusSubText = "实时同步";
        } else {
            lastStatusSubText = "等待网络";
        }
        NotificationManager nm = (NotificationManager) getSystemService(NOTIFICATION_SERVICE);
        if (nm != null) nm.notify(1001, buildNotif());
        AuraStatusWidgetProvider.updateAll(this);
        broadcastLinksChanged();
    }

    /** 平滑对齐多台已启用同步的电脑 SSE 链接，不中断未变化的现有连接。 */
    private synchronized void reconcilePcLinks() {
        if (!running.get() || prefs == null) return;
        java.util.List<Prefs.SavedPc> desired = prefs.getSyncEnabledPcs();
        java.util.Map<String, Prefs.SavedPc> wantMap = new java.util.LinkedHashMap<>();
        for (Prefs.SavedPc pc : desired) {
            wantMap.put(pc.stableKey(), pc);
        }
        // 停止已移除/禁用或地址令牌变更的链接
        java.util.List<String> keys = new java.util.ArrayList<>(activeLinks.keySet());
        for (String k : keys) {
            Prefs.SavedPc pc = wantMap.get(k);
            PcLink existing = activeLinks.get(k);
            if (existing == null) continue;
            String wantSig = pc == null ? "" : (pc.host + ":" + pc.port + "|" + pc.token);
            if (pc == null || !wantSig.equals(existing.sig)) {
                existing.alive.set(false);
                if (existing.sseThread != null) existing.sseThread.interrupt();
                activeLinks.remove(k);
                CONNECTED_MAP.remove(k);
                sRemoteMediaByPc.remove(k);
                sRemoteMediaSigByPc.remove(k);
            }
        }
        // 启动新增链接
        for (Prefs.SavedPc pc : desired) {
            final String key = pc.stableKey();
            if (activeLinks.containsKey(key)) continue;
            final AuraClient.Endpoint ep = AuraClient.Endpoint.fromSavedPc(prefs, pc);
            final String sig = pc.host + ":" + pc.port + "|" + pc.token;
            final PcLink link = new PcLink(ep, sig);
            activeLinks.put(key, link);
            Thread t = new Thread(() -> AuraClient.runSseLoop(prefs, ep, link.alive, new AuraClient.SseCallback() {
                @Override
                public void onStatus(boolean connected, String msg) {
                    if (!link.alive.get()) return;
                    link.connected = connected;
                    CONNECTED_MAP.put(key, connected);
                    updateNotificationFromLinks();
                }

                @Override
                public void onFastRoamNeeded() {
                    if (!link.alive.get()) return;
                    long now = System.currentTimeMillis();
                    if (now - lastFastRoamAtMs < 4000L) return;
                    lastFastRoamAtMs = now;
                    scheduleNetRoam();
                }

                @Override
                public void onState(JSONObject state) {
                    if (!link.alive.get()) return;
                    handleStateUpdate(link, state);
                }

                @Override
                public void onCommandPending() {
                    if (!link.alive.get()) return;
                    JSONArray cmds = AuraClient.fetchCommands(prefs, ep);
                    for (int i = 0; i < cmds.length(); i++) {
                        JSONObject cmd = cmds.optJSONObject(i);
                        if (cmd == null) continue;
                        String kind = cmd.optString("kind");
                        String payload = cmd.optString("payload");
                        if ("find_phone".equals(kind)) {
                            startFindPhoneRing();
                        } else if ("media_key".equals(kind)) {
                            AuraNotificationListener.sendMediaControl(AuraForegroundService.this, payload);
                        } else if ("audio_probe".equals(kind)) {
                            if ("mseq5".equals(payload)) {
                                new Thread(AcousticCalibrator::playMseq5Locally, "aura-rx-mseq").start();
                            }
                        } else if ("dismiss_notif".equals(kind)) {
                            AuraNotificationListener.dismissByKey(payload);
                        } else if ("reply_notif".equals(kind)) {
                            try {
                                JSONObject robj = new JSONObject(payload);
                                AuraNotificationListener.replyByKey(
                                        AuraForegroundService.this,
                                        robj.optString("key", ""),
                                        robj.optString("text", "")
                                );
                            } catch (Throwable ignored) {}
                        } else if ("open_url".equals(kind)) {
                            String url = extractFirstUrl(payload);
                            if (url != null) handleRemoteUrlHandoff(url, ep.name, true);
                        } else if ("watcher_alert".equals(kind)) {
                            postWatcherNotification(payload);
                        } else if ("ai_all_done".equals(kind)) {
                            postAiDoneNotification(payload);
                        } else if ("audio_stop_broadcast".equals(kind)) {
                            AudioShareCaptureService.stopService(AuraForegroundService.this);
                            try {
                                sendBroadcast(new Intent(AudioShareCaptureService.ACTION_UPLINK_STATE).setPackage(getPackageName()));
                            } catch (Throwable ignored) {}
                        } else if ("audio_stop_listen".equals(kind)) {
                            AudioSyncService.LiveState st = AudioSyncService.getLiveState();
                            if (st.active && (st.pcKey.isEmpty() || st.pcKey.equals(ep.key))) {
                                AudioSyncService.stopService(AuraForegroundService.this);
                            }
                        } else if ("audio_start_listen".equals(kind)) {
                            AudioSyncService.LiveState st = AudioSyncService.getLiveState();
                            if (!st.active || !ep.key.equals(st.pcKey)) {
                                prefs.setAudioTargetPcKey(ep.key);
                                AudioSyncService.startForPc(AuraForegroundService.this, ep.key, prefs.getAudioCodec());
                            }
                        }
                    }
                }
            }), "aura-sse-" + Math.abs(key.hashCode() % 1000));
            link.sseThread = t;
            t.start();
        }
        updateNotificationFromLinks();
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        String act = intent != null ? intent.getAction() : null;
        if (ACTION_STOP.equals(act)) {
            userStopped = true;
            prefs.setServiceEnabled(false);
            KeepAliveHelper.cancelWatchdog(this);
            new Thread(PrivilegeManager::stopRootWatchdog, "aura-wd-stop").start();
            stopSelf();
            return START_NOT_STICKY;
        }
        if (ACTION_CANCEL_TRANSFER.equals(act)) {
            cancelActiveDownload();
            return START_STICKY;
        }
        if (ACTION_STOP_RING.equals(act)) {
            stopFindPhoneRing();
            return START_STICKY;
        }
        if (ACTION_SYNC_SETTINGS.equals(act)) {
            syncScreenshotWatcher();
            if (running.get()) {
                reconcilePcLinks();
                wakeAllSseLinks();
            }
            return START_STICKY;
        }
        if (ACTION_PUSH_CLIP.equals(act)) {
            pushCurrentClipboard();
            return START_STICKY;
        }
        KeepAliveHelper.scheduleWatchdog(this);
        startForeground(1001, buildNotif());
        serviceRunning = true;
        new Thread(() -> {
            try {
                PrivilegeManager.ensureBackgroundClipboardAllowed(AuraForegroundService.this);
                PrivilegeManager.hardenProcessOomRoot();
                if (prefs.isServiceEnabled() && PrivilegeManager.hasCachedPrivilege()) {
                    PrivilegeManager.startRootWatchdog(AuraForegroundService.this);
                }
                ensureRootClipBridgeAsync();
            } catch (Throwable ignored) {}
        }, "aura-ka-boot").start();
        if (running.compareAndSet(false, true)) {
            reconcilePcLinks();

            telemThread = new Thread(() -> {
                while (running.get()) {
                    boolean interactive = true;
                    try {
                        PowerManager pm = (PowerManager) getSystemService(POWER_SERVICE);
                        interactive = pm == null || pm.isInteractive();
                        long now = System.currentTimeMillis();
                        boolean phoneDnd = false;
                        try {
                            NotificationManager dndNm = (NotificationManager) getSystemService(NOTIFICATION_SERVICE);
                            if (dndNm != null) {
                                phoneDnd = dndNm.getCurrentInterruptionFilter() != NotificationManager.INTERRUPTION_FILTER_ALL;
                            }
                        } catch (Throwable ignored) {}
                        java.util.List<Prefs.SavedPc> enabledPcs = prefs.getSyncEnabledPcs();
                        if (!enabledPcs.isEmpty() && prefs.isBatterySync()
                                && (now - lastBatteryPushAt >= 60_000L || phoneDnd != lastPushedDnd)) {
                            lastBatteryPushAt = now;
                            lastPushedDnd = phoneDnd;
                            Intent bat = registerReceiver(null, new IntentFilter(Intent.ACTION_BATTERY_CHANGED));
                            if (bat != null) {
                                int level = bat.getIntExtra(BatteryManager.EXTRA_LEVEL, -1);
                                int scale = bat.getIntExtra(BatteryManager.EXTRA_SCALE, 100);
                                int pct = scale > 0 && level >= 0 ? (level * 100 / scale) : 0;
                                int st = bat.getIntExtra(BatteryManager.EXTRA_STATUS, -1);
                                boolean chg = st == BatteryManager.BATTERY_STATUS_CHARGING || st == BatteryManager.BATTERY_STATUS_FULL;
                                int temp10 = bat.getIntExtra(BatteryManager.EXTRA_TEMPERATURE, -1);
                                Float tempC = temp10 > 0 ? temp10 / 10.0f : null;
                                boolean hasPriv = PrivilegeManager.hasCachedPrivilege();
                                for (Prefs.SavedPc pc : enabledPcs) {
                                    AuraClient.Endpoint ep = AuraClient.Endpoint.fromSavedPc(prefs, pc);
                                    AuraClient.postPhoneStatus(prefs, ep, pct, chg, tempC, hasPriv, phoneDnd);
                                }
                            }
                        }
                        if (prefs.hasConnection()) {
                            try {
                                AuraClient.Endpoint primaryEp = AuraClient.Endpoint.fromPrefs(prefs);
                                JSONObject rm = AuraClient.fetchRemoteStatus(prefs, primaryEp);
                                boolean dnd = rm.optBoolean("pc_dnd", false);
                                prefs.setPcDndCached(dnd);
                                prefs.setPcDndCached(primaryEp.key, dnd);
                                prefs.setCachedTelemetryJson(rm.toString());
                                if (!rm.isNull("cpu_pct") && !rm.isNull("ram_pct")) {
                                    liveSummary = String.format(Locale.US, "CPU %.0f%% · 内存 %.0f%% · 实时同步中",
                                            rm.optDouble("cpu_pct"), rm.optDouble("ram_pct"));
                                } else {
                                    liveSummary = "剪贴板与文件实时同步中";
                                }
                                if (linkConnected) {
                                    NotificationManager nm = (NotificationManager) getSystemService(NOTIFICATION_SERVICE);
                                    if (nm != null) nm.notify(1001, buildNotif());
                                }
                                syncAiAskNotifications(rm.optJSONArray("pending_asks"));
                                AuraStatusWidgetProvider.updateAll(AuraForegroundService.this);
                            } catch (Throwable ignored) {}
                        }
                    } catch (Throwable ignored) {}
                    long sleepMs = interactive ? 10_000L : 20_000L;
                    try { Thread.sleep(sleepMs); } catch (InterruptedException ignored) { return; }
                }
            }, "aura-telem");
            telemThread.start();

            clipWatchThread = new Thread(() -> {
                boolean seeded = false;
                while (running.get()) {
                    try {
                        if (RootClipboardBridge.isClipEventActive() || ShizukuClient.isClipEventActive()) {
                            Thread.sleep(10_000L);
                            continue;
                        }
                        PowerManager pm = (PowerManager) getSystemService(POWER_SERVICE);
                        if (pm != null && !pm.isInteractive()) {
                            Thread.sleep(5000L);
                            continue;
                        }
                        if (!prefs.getSyncEnabledPcs().isEmpty() && prefs.isBidirectionalClip() && PrivilegeManager.hasCachedPrivilege()) {
                            String txt = PrivilegeManager.readClipboardPrivileged(clipMgr);
                            if (txt != null && !txt.isEmpty()) {
                                if (!seeded) {
                                    seeded = true;
                                    if (lastSyncedClip.isEmpty()) noteRemoteOrLocalClip(txt);
                                } else {
                                    pushClipIfNew(txt);
                                }
                            }
                        }
                    } catch (InterruptedException ignored) {
                        return;
                    } catch (Throwable ignored) {}
                    try { Thread.sleep(900L); } catch (InterruptedException ignored) { return; }
                }
            }, "aura-clip-watch");
            clipWatchThread.start();
        } else {
            reconcilePcLinks();
        }
        return START_STICKY;
    }

    /** F4：检测电脑端新增 AI 审批请求，弹出带「允许 / 拒绝」快捷按钮的高优先级通知。 */
    private void syncAiAskNotifications(JSONArray asks) {
        NotificationManager nm = (NotificationManager) getSystemService(NOTIFICATION_SERVICE);
        if (nm == null) return;
        Set<Long> liveIds = new HashSet<>();
        if (asks != null) {
            for (int i = 0; i < asks.length(); i++) {
                JSONObject a = asks.optJSONObject(i);
                if (a == null) continue;
                long id = a.optLong("id", 0L);
                if (id <= 0L) continue;
                liveIds.add(id);
                if (notifiedAskIds.add(id)) {
                    int nid = 4100 + (int) Math.abs(id % 500);
                    String tool = a.optString("tool", "AI 工具");
                    String title = a.optString("title", "等待你的审批");
                    String body = a.optString("body", "");
                    Intent allowI = new Intent(this, AiAskActionReceiver.class)
                            .setAction(AiAskActionReceiver.ACTION_ALLOW)
                            .putExtra(AiAskActionReceiver.EXTRA_ASK_ID, id)
                            .putExtra(AiAskActionReceiver.EXTRA_NOTIF_ID, nid);
                    Intent denyI = new Intent(this, AiAskActionReceiver.class)
                            .setAction(AiAskActionReceiver.ACTION_DENY)
                            .putExtra(AiAskActionReceiver.EXTRA_ASK_ID, id)
                            .putExtra(AiAskActionReceiver.EXTRA_NOTIF_ID, nid);
                    PendingIntent piAllow = PendingIntent.getBroadcast(this, nid * 2, allowI, PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
                    PendingIntent piDeny = PendingIntent.getBroadcast(this, nid * 2 + 1, denyI, PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
                    PendingIntent piOpen = PendingIntent.getActivity(this, nid, new Intent(this, MainActivity.class), PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
                    try {
                        Notification n = new Notification.Builder(this, AI_ASK_CHANNEL_ID)
                                .setSmallIcon(R.drawable.ic_notif_island)
                                .setColor(Color.parseColor("#1677FF"))
                                .setContentTitle("AI 请求审批 · " + tool)
                                .setContentText(body.isEmpty() ? title : (title + "：" + body))
                                .setContentIntent(piOpen)
                                .addAction(new Notification.Action.Builder(null, "允许", piAllow).build())
                                .addAction(new Notification.Action.Builder(null, "拒绝", piDeny).build())
                                .setAutoCancel(false)
                                .build();
                        nm.notify(nid, n);
                    } catch (Throwable ignored) {}
                }
            }
        }
        Set<Long> snapshot = new HashSet<>(notifiedAskIds);
        for (Long oldId : snapshot) {
            if (!liveIds.contains(oldId)) {
                notifiedAskIds.remove(oldId);
                try { nm.cancel(4100 + (int) Math.abs(oldId % 500)); } catch (Throwable ignored) {}
            }
        }
    }

    private void broadcastProgress(String name, long done, long total, long speedBps, boolean active, String direction) {
        try {
            Intent i = new Intent(ACTION_TRANSFER_PROGRESS).setPackage(getPackageName());
            i.putExtra("name", name);
            i.putExtra("done", done);
            i.putExtra("total", total);
            i.putExtra("speed", speedBps);
            i.putExtra("active", active);
            i.putExtra("direction", direction);
            sendBroadcast(i);
        } catch (Throwable ignored) {}
    }

    private void handleStateUpdate(PcLink link, JSONObject state) {
        if (state == null || link == null) return;
        final AuraClient.Endpoint src = link.ep;
        if (state.has("client_role") && !state.isNull("client_role")) {
            long roleRev = state.optLong("client_role_rev", 0L);
            if (roleRev > 0L && roleRev != link.lastAppliedRoleRev) {
                link.lastAppliedRoleRev = roleRev;
                int r = Math.max(0, Math.min(SoundProcessor.ROLE_MAX, state.optInt("client_role", 0)));
                if (r != AudioSyncService.getChannelRole() || r != prefs.getAudioChannelRole()) {
                    prefs.setAudioChannelRole(r);
                    AudioSyncService.setSoundFxLive(this, r, prefs.getAudioEqPreset());
                }
            }
        }
        // 0) 实时 SSE 歌曲与歌词同步（与 PC publish_local_song_info -> bump_sse 联动）
        if (state.has("now_playing")) {
            JSONObject np = state.optJSONObject("now_playing");
            long durMs = np == null ? 0L : (np.optLong("duration_ms", 0L) > 0L
                    ? np.optLong("duration_ms", 0L)
                    : Math.round(np.optDouble("duration_secs", 0.0) * 1000.0));
            long pMs = np == null ? -1L : np.optLong("position_ms", -1L);
            double pSecRaw = np == null ? 0.0 : np.optDouble("position_secs", 0.0);
            double posSec = (pMs > 0L) ? (pMs / 1000.0) : pSecRaw;
            String sig = np == null ? "" : (
                    np.optString("title", "") + "|" +
                    np.optString("artist", "") + "|" +
                    np.optString("album", "") + "|" +
                    np.optBoolean("playing", false) + "|" +
                    (durMs / 500L) + "|" +
                    Math.round(posSec / 2.0) + "|" +
                    np.optString("lyric_line", "") + "|" +
                    np.optString("lyric_sub", "") + "|" +
                    np.optString("lyric_hash", "") + "|" +
                    np.optString("cover_hash", "")
            );
            String prevSig = sRemoteMediaSigByPc.get(src.key);
            if (!sig.equals(prevSig)) {
                sRemoteMediaSigByPc.put(src.key, sig);
                putRemoteMedia(prefs, src.key, np);
                AudioSyncService.LiveState st = AudioSyncService.getLiveState();
                AuraClient.Endpoint activeEp = resolveActiveMediaEndpoint(prefs);
                boolean isTarget = st.active
                        ? src.key.equals(st.pcKey)
                        : (activeEp != null && src.key.equals(activeEp.key));
                if (isTarget) {
                    try {
                        sendBroadcast(new Intent(AudioSyncService.ACTION_AUDIO_STATE).setPackage(getPackageName()));
                    } catch (Throwable ignored) {}
                }
            }
        }
        // 1) PC -> Phone 实时剪贴板（首次连接/切换电脑只做基准标记，绝不静默覆盖剪贴板或把历史图片存入相册）
        if (prefs.isAutoCopyClip() || prefs.isBidirectionalClip()) {
            JSONArray clips = state.optJSONArray("clipboard");
            if (clips != null && clips.length() > 0) {
                JSONObject top = clips.optJSONObject(0);
                if (top != null) {
                    String kind = top.optString("kind");
                    String cid = top.optString("id", "");
                    String from = top.optString("from", "");
                    boolean isOwnEcho = "手机".equals(from) || src.myDeviceName.equalsIgnoreCase(from);
                    if (!link.initialStateSeeded) {
                        link.initialStateSeeded = true;
                        if (!cid.isEmpty()) {
                            link.lastSeenClipId = cid;
                            notifiedClipImgKeys.add("img_" + src.key + "_" + cid);
                        }
                    } else if ("text".equals(kind)) {
                        if (!cid.isEmpty() && cid.equals(link.lastSeenClipId)) {
                            // 已处理过该来源的这条记录
                        } else if (!isOwnEcho) {
                            String txt = top.optString("text", "");
                            if (!cid.isEmpty()) link.lastSeenClipId = cid;
                            if (!txt.isEmpty() && !txt.equals(lastSyncedClip)) {
                                noteRemoteOrLocalClip(txt);
                                boolean wrotePriv = RootClipboardBridge.writeClipboard(txt)
                                        || ShizukuClient.writeClipboardUserService(txt);
                                if (!wrotePriv && clipMgr != null) {
                                    try {
                                        clipMgr.setPrimaryClip(ClipData.newPlainText("AuraIsle", txt));
                                    } catch (Throwable ignored) {}
                                }
                                String handoffUrl = extractFirstUrl(txt);
                                if (handoffUrl != null) {
                                    handleRemoteUrlHandoff(handoffUrl, src.name, false);
                                }
                            }
                        } else if (!cid.isEmpty()) {
                            link.lastSeenClipId = cid;
                        }
                    } else if ("image".equals(kind)) {
                        final String key = "img_" + src.key + "_" + cid;
                        if (!cid.isEmpty()) link.lastSeenClipId = cid;
                        // 剪贴板图片绝不自动落盘相册；仅弹轻量提示通知，由用户点击进入 App 预览后手动决定是否保存
                        if (!isOwnEcho && !cid.isEmpty() && notifiedClipImgKeys.add(key)) {
                            try {
                                NotificationManager nm = (NotificationManager) getSystemService(NOTIFICATION_SERVICE);
                                if (nm != null) {
                                    PendingIntent pi = PendingIntent.getActivity(
                                            this,
                                            2600 + Math.abs(key.hashCode() % 200),
                                            new Intent(this, MainActivity.class),
                                            PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT
                                    );
                                    Notification n = new Notification.Builder(this, FILES_CHANNEL_ID)
                                            .setSmallIcon(R.drawable.ic_notif_island)
                                            .setContentTitle(src.name + " · 剪贴板图片")
                                            .setContentText("收到新图片 · 点击查看或手动保存")
                                            .setContentIntent(pi)
                                            .setAutoCancel(true)
                                            .build();
                                    nm.notify(2600 + Math.abs(key.hashCode() % 200), n);
                                }
                            } catch (Throwable ignored) {}
                        }
                    }
                }
            } else {
                link.initialStateSeeded = true;
            }
        }
        // 2) 免确认加密断点续传自动接收文件 -> Download/AuraIsle + 本机历史
        if (prefs.isAutoRecvFiles() && downloadExec != null) {
            JSONArray outbox = state.optJSONArray("outbox");
            if (outbox != null) {
                for (int i = 0; i < Math.min(outbox.length(), 10); i++) {
                    JSONObject f = outbox.optJSONObject(i);
                    if (f == null) continue;
                    final String fid = f.optString("id", "");
                    final String fname = f.optString("name", "");
                    final long fsize = f.optLong("size", 0L);
                    if (fid.isEmpty() || fname.isEmpty()) continue;
                    final String dlKey = src.key + "_" + fid;
                    if (!prefs.getDownloadedOutboxUri(dlKey).isEmpty() || !prefs.getDownloadedOutboxUri(fid).isEmpty()) continue;
                    if (!downloadingIds.add(dlKey)) continue;
                    downloadExec.execute(() -> {
                        AtomicBoolean cancelFlag = new AtomicBoolean(false);
                        activeDownloadCancel = cancelFlag;
                        int nid = 2000 + Math.abs(dlKey.hashCode() % 400);
                        try {
                            Uri saved = AuraClient.downloadOutboxFileResumable(this, prefs, src, fid, fname, cancelFlag, (done, total, speed) -> {
                                int pct = total > 0 ? (int) Math.min(100, (done * 100L) / total) : 0;
                                postProgressNotif(nid, fname, pct, speed);
                                broadcastProgress(fname, done, total, speed, true, "接收");
                            });
                            NotificationManager nm = (NotificationManager) getSystemService(NOTIFICATION_SERVICE);
                            if (nm != null) nm.cancel(nid);
                            broadcastProgress(fname, 0, 0, 0, false, "接收");
                            if (saved != null) {
                                prefs.markOutboxDownloaded(dlKey, saved.toString());
                                String mime = guessMime(fname);
                                prefs.addReceivedFile(fname, saved.toString(), fsize, mime, System.currentTimeMillis());
                                postFileSavedNotif("已接收 · " + src.name, fname + " · 已存入 Download/AuraIsle", saved, nid);
                                try { sendBroadcast(new Intent(ACTION_FILES_UPDATED).setPackage(getPackageName())); } catch (Throwable ignored) {}
                            }
                        } finally {
                            if (activeDownloadCancel == cancelFlag) activeDownloadCancel = null;
                            downloadingIds.remove(dlKey);
                        }
                    });
                }
            }
        }
    }

    private static String guessMime(String name) {
        int dot = name.lastIndexOf('.');
        if (dot >= 0 && dot < name.length() - 1) {
            String ext = name.substring(dot + 1).toLowerCase(Locale.US);
            String m = MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext);
            if (m != null && !m.isEmpty()) return m;
        }
        return "application/octet-stream";
    }

    private void postProgressNotif(int nid, String fileName, int pct, long speedBps) {
        try {
            NotificationManager nm = (NotificationManager) getSystemService(NOTIFICATION_SERVICE);
            if (nm == null) return;
            Intent cancel = new Intent(this, AuraForegroundService.class).setAction(ACTION_CANCEL_TRANSFER);
            PendingIntent piCancel = PendingIntent.getService(this, nid, cancel, PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
            String spd = speedBps >= 1024 * 1024
                    ? String.format(Locale.US, "%.1f MB/s", speedBps / (1024.0 * 1024.0))
                    : String.format(Locale.US, "%.0f KB/s", speedBps / 1024.0);
            Notification n = new Notification.Builder(this, FILES_CHANNEL_ID)
                    .setSmallIcon(R.drawable.ic_notif_island)
                    .setColor(Color.parseColor("#1677FF"))
                    .setContentTitle("正在接收 " + fileName)
                    .setContentText(pct + "% · " + spd)
                    .setProgress(100, pct, pct == 0)
                    .addAction(new Notification.Action.Builder(null, "取消", piCancel).build())
                    .setOnlyAlertOnce(true)
                    .setOngoing(true)
                    .build();
            nm.notify(nid, n);
        } catch (Throwable ignored) {}
    }

    private void postClipImageSavedNotif(String title, String text, Uri savedUri, int nid) {
        try {
            NotificationManager nm = (NotificationManager) getSystemService(NOTIFICATION_SERVICE);
            if (nm == null) return;
            Intent view = new Intent(Intent.ACTION_VIEW);
            view.setDataAndType(savedUri, "image/*");
            view.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_GRANT_READ_URI_PERMISSION);
            PendingIntent pi = PendingIntent.getActivity(this, nid, view, PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
            Intent share = new Intent(Intent.ACTION_SEND);
            share.setType("image/*");
            share.putExtra(Intent.EXTRA_STREAM, savedUri);
            share.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
            PendingIntent piShare = PendingIntent.getActivity(
                    this, nid + 1000,
                    Intent.createChooser(share, "分享图片").addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                    PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT
            );
            Notification n = new Notification.Builder(this, FILES_CHANNEL_ID)
                    .setSmallIcon(R.drawable.ic_notif_island)
                    .setColor(Color.parseColor("#1677FF"))
                    .setContentTitle(title)
                    .setContentText(text)
                    .setContentIntent(pi)
                    .addAction(new Notification.Action.Builder(null, "分享", piShare).build())
                    .setAutoCancel(true)
                    .build();
            nm.notify(nid, n);
        } catch (Throwable ignored) {}
    }

    private void postFileSavedNotif(String title, String text, Uri savedUri, int nid) {
        try {
            NotificationManager nm = (NotificationManager) getSystemService(NOTIFICATION_SERVICE);
            if (nm == null) return;
            Intent view = new Intent(Intent.ACTION_VIEW);
            view.setData(savedUri);
            view.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_GRANT_READ_URI_PERMISSION);
            PendingIntent pi = PendingIntent.getActivity(this, nid, view, PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
            Notification n = new Notification.Builder(this, FILES_CHANNEL_ID)
                    .setSmallIcon(R.drawable.ic_notif_island)
                    .setColor(Color.parseColor("#1677FF"))
                    .setContentTitle(title)
                    .setContentText(text)
                    .setContentIntent(pi)
                    .setAutoCancel(true)
                    .build();
            nm.notify(nid, n);
        } catch (Throwable ignored) {}
    }

    private void pushCurrentClipboard() {
        new Thread(() -> {
            try {
                java.util.List<Prefs.SavedPc> targets = prefs.getSyncEnabledPcs();
                if (targets.isEmpty()) return;
                if (clipMgr != null && clipMgr.hasPrimaryClip()) {
                    ClipData cd = clipMgr.getPrimaryClip();
                    if (cd != null && cd.getItemCount() > 0) {
                        CharSequence cs = cd.getItemAt(0).coerceToText(this);
                        if (cs != null && cs.length() > 0) {
                            String txt = cs.toString();
                            if (fanoutText(txt, targets)) {
                                noteRemoteOrLocalClip(txt);
                            }
                            return;
                        }
                    }
                }
                if (PrivilegeManager.hasCachedPrivilege()) {
                    String txt = PrivilegeManager.readClipboardPrivileged();
                    if (txt != null && !txt.isEmpty()) {
                        if (fanoutText(txt, targets)) {
                            noteRemoteOrLocalClip(txt);
                        }
                    }
                }
            } catch (Throwable ignored) {}
        }, "aura-push-clip").start();
    }

    private void ensureChannels() {
        if (Build.VERSION.SDK_INT >= 26) {
            NotificationManager nm = (NotificationManager) getSystemService(NOTIFICATION_SERVICE);
            if (nm == null) return;
            NotificationChannel linkCh = new NotificationChannel(CHANNEL_ID, "灵屿常驻互联", NotificationManager.IMPORTANCE_LOW);
            linkCh.setShowBadge(false);
            nm.createNotificationChannel(linkCh);
            nm.createNotificationChannel(new NotificationChannel(FILES_CHANNEL_ID, "文件收发进度与提醒", NotificationManager.IMPORTANCE_DEFAULT));
            nm.createNotificationChannel(new NotificationChannel(AI_ASK_CHANNEL_ID, "AI 权限远程审批", NotificationManager.IMPORTANCE_HIGH));
            NotificationChannel urlCh = new NotificationChannel(URL_HANDOFF_CHANNEL_ID, "跨端链接接力", NotificationManager.IMPORTANCE_HIGH);
            urlCh.enableVibration(true);
            urlCh.setVibrationPattern(new long[]{0, 90, 60, 90});
            urlCh.setShowBadge(true);
            nm.createNotificationChannel(urlCh);
        }
    }

    private Notification buildNotif() {
        Intent open = new Intent(this, MainActivity.class);
        PendingIntent piOpen = PendingIntent.getActivity(this, 0, open, PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
        Intent push = new Intent(this, AuraForegroundService.class).setAction(ACTION_PUSH_CLIP);
        PendingIntent piPush = PendingIntent.getService(this, 1, push, PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
        Intent stopI = new Intent(this, AuraForegroundService.class).setAction(ACTION_STOP);
        PendingIntent piStop = PendingIntent.getService(this, 2, stopI, PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
        String pcName = prefs != null ? prefs.getPcName() : "灵屿电脑";
        int connCount = getConnectedPcCount();
        String title = connCount >= 2
                ? ("已同时连接 " + connCount + " 台 · 主控 " + pcName)
                : (connCount == 1 ? ("已连接 · " + pcName) : ("正在重连 · " + pcName));
        String body = connCount > 0 ? liveSummary : "恢复同一局域网后将自动连接";
        return new Notification.Builder(this, CHANNEL_ID)
                .setSmallIcon(R.drawable.ic_notif_island)
                .setColor(linkConnected ? Color.parseColor("#10B981") : Color.parseColor("#64748B"))
                .setShowWhen(false)
                .setOnlyAlertOnce(true)
                .setCategory(Notification.CATEGORY_SERVICE)
                .setVisibility(Notification.VISIBILITY_PUBLIC)
                .setSubText(lastStatusSubText)
                .setContentTitle(title)
                .setContentText(body)
                .setContentIntent(piOpen)
                .addAction(new Notification.Action.Builder(null, "推剪贴板", piPush).build())
                .addAction(new Notification.Action.Builder(null, "断开", piStop).build())
                .setOngoing(true)
                .build();
    }

    @Override
    public void onTaskRemoved(Intent rootIntent) {
        if (!userStopped && prefs != null && prefs.isServiceEnabled() && prefs.hasConnection()) {
            try {
                Intent restart = new Intent(this, KeepAliveReceiver.class).setAction(KeepAliveReceiver.ACTION_RESTART);
                PendingIntent pi = PendingIntent.getBroadcast(
                        this, 77, restart, PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT
                );
                AlarmManager am = (AlarmManager) getSystemService(ALARM_SERVICE);
                if (am != null) am.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, System.currentTimeMillis() + 1500L, pi);
                if (KeepAliveHelper.isNotificationListenerEnabled(this)) {
                    KeepAliveHelper.requestRebindNotificationListener(this);
                }
            } catch (Throwable ignored) {}
            new Thread(() -> {
                PrivilegeManager.hardenProcessOomRoot();
                PrivilegeManager.restartForegroundServicePrivileged();
            }, "aura-revive").start();
        }
        super.onTaskRemoved(rootIntent);
    }

    private void startFindPhoneRing() {
        stopFindPhoneRing();
        try {
            Uri uri = RingtoneManager.getDefaultUri(RingtoneManager.TYPE_ALARM);
            if (uri == null) uri = RingtoneManager.getDefaultUri(RingtoneManager.TYPE_RINGTONE);
            Ringtone r = RingtoneManager.getRingtone(this, uri);
            if (r != null) {
                if (Build.VERSION.SDK_INT >= 28) r.setLooping(true);
                r.setAudioAttributes(new AudioAttributes.Builder()
                        .setUsage(AudioAttributes.USAGE_ALARM)
                        .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
                        .build());
                r.play();
                activeRingtone = r;
            }
        } catch (Throwable ignored) {}
        try {
            Vibrator v = (Vibrator) getSystemService(VIBRATOR_SERVICE);
            if (v != null && v.hasVibrator()) {
                v.vibrate(VibrationEffect.createWaveform(new long[]{0, 500, 300, 500, 300}, 0));
                activeVibrator = v;
            }
        } catch (Throwable ignored) {}
        try {
            NotificationManager nm = (NotificationManager) getSystemService(NOTIFICATION_SERVICE);
            if (nm != null) {
                Intent stopI = new Intent(this, AuraForegroundService.class).setAction(ACTION_STOP_RING);
                PendingIntent piStop = PendingIntent.getService(this, 99, stopI, PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
                Notification n = new Notification.Builder(this, AI_ASK_CHANNEL_ID)
                        .setSmallIcon(R.drawable.ic_notif_island)
                        .setColor(Color.parseColor("#1677FF"))
                        .setContentTitle("正在寻找手机")
                        .setContentText("点击此处或按钮立即停止响铃")
                        .setContentIntent(piStop)
                        .addAction(new Notification.Action.Builder(null, "停止响铃", piStop).build())
                        .setOngoing(true)
                        .build();
                nm.notify(4999, n);
            }
        } catch (Throwable ignored) {}
        ringHandler.postDelayed(stopRingTask, 25_000L);
    }

    private void stopFindPhoneRing() {
        ringHandler.removeCallbacks(stopRingTask);
        try { if (activeRingtone != null) activeRingtone.stop(); } catch (Throwable ignored) {}
        activeRingtone = null;
        try { if (activeVibrator != null) activeVibrator.cancel(); } catch (Throwable ignored) {}
        activeVibrator = null;
        try {
            NotificationManager nm = (NotificationManager) getSystemService(NOTIFICATION_SERVICE);
            if (nm != null) nm.cancel(4999);
        } catch (Throwable ignored) {}
    }

    static String extractFirstUrl(String text) {
        if (text == null || text.isEmpty()) return null;
        int bestIdx = -1;
        int schemeLen = 0;
        int idxHttps = text.indexOf("https://");
        int idxHttp = text.indexOf("http://");
        if (idxHttps >= 0 && (idxHttp < 0 || idxHttps <= idxHttp)) {
            bestIdx = idxHttps;
            schemeLen = 8;
        } else if (idxHttp >= 0) {
            bestIdx = idxHttp;
            schemeLen = 7;
        }
        if (bestIdx >= 0) {
            int end = text.length();
            for (int i = bestIdx; i < text.length(); i++) {
                char ch = text.charAt(i);
                if (Character.isWhitespace(ch) || ch == '"' || ch == '\'' || ch == '<' || ch == '>'
                        || ch == '`' || ch == '，' || ch == '。' || ch == '！' || ch == '？'
                        || ch == '；' || ch == '】' || ch == '）' || ch == '」' || ch == '』') {
                    end = i;
                    break;
                }
            }
            while (end > bestIdx + schemeLen) {
                char tail = text.charAt(end - 1);
                if (tail == '.' || tail == ',' || tail == ';' || tail == ':' || tail == '!' || tail == '?'
                        || tail == ']' || tail == '}') {
                    end--;
                } else if (tail == ')') {
                    String sub = text.substring(bestIdx, end - 1);
                    if (sub.indexOf('(') >= 0) break;
                    end--;
                } else {
                    break;
                }
            }
            if (end - bestIdx > schemeLen + 3) {
                return text.substring(bestIdx, end);
            }
        }
        // 支持无协议头的裸域名链接（如 github.com/owner/repo、www.bilibili.com/video/...、b23.tv/abc）
        String[] knownTlds = {"com","cn","net","org","io","dev","app","tv","me","cc","gg","ai","edu","gov","co","xyz","top","vip","site","rs","sh","uk","jp","de","fr","kr","hk","tw","be"};
        String[] tokens = text.split("[\\s\"'<>`，。！？；【】（）「」『』]+");
        for (String raw : tokens) {
            if (raw == null || raw.isEmpty()) continue;
            String tok = raw.replaceAll("[.,;:!?\\)\\]}]+$", "");
            if (tok.length() < 5 || tok.startsWith("/") || tok.contains("@") || tok.contains("\\")) continue;
            if (tok.length() >= 2 && tok.charAt(1) == ':') continue;
            int slash = tok.indexOf('/');
            String hostPort = slash >= 0 ? tok.substring(0, slash) : tok;
            int colon = hostPort.indexOf(':');
            String host = (colon >= 0 ? hostPort.substring(0, colon) : hostPort).toLowerCase(java.util.Locale.US);
            int lastDot = host.lastIndexOf('.');
            if (lastDot <= 0 || lastDot >= host.length() - 1) continue;
            String tld = host.substring(lastDot + 1);
            boolean validTld = false;
            for (String k : knownTlds) {
                if (k.equals(tld)) { validTld = true; break; }
            }
            if (!validTld) continue;
            boolean isWww = host.startsWith("www.");
            boolean isKnownShort = host.equals("github.com") || host.equals("b23.tv") || host.equals("youtu.be")
                    || host.equals("x.com") || host.equals("t.co") || host.equals("docs.rs");
            if (isWww || slash > 0 || isKnownShort) {
                return "https://" + tok;
            }
        }
        return null;
    }

    private void handleRemoteUrlHandoff(String rawUrl, String fromPc, boolean tryDirectOpen) {
        String url = extractFirstUrl(rawUrl);
        if (url == null) return;
        long now = System.currentTimeMillis();
        if (tryDirectOpen) {
            if (url.equals(lastDirectUrl) && (now - lastDirectUrlAtMs) < 3000L) {
                return;
            }
            lastDirectUrl = url;
            lastDirectUrlAtMs = now;
        } else {
            if (url.equals(lastPassiveUrl) && (now - lastPassiveUrlAtMs) < 5000L) {
                return;
            }
            lastPassiveUrl = url;
            lastPassiveUrlAtMs = now;
        }
        String senderName = (fromPc != null && !fromPc.trim().isEmpty()) ? fromPc.trim() : "电脑";
        try {
            Intent bcast = new Intent(ACTION_URL_HANDOFF).setPackage(getPackageName());
            bcast.putExtra(EXTRA_URL, url);
            bcast.putExtra(EXTRA_FROM, senderName);
            bcast.putExtra(EXTRA_AUTO_OPEN, tryDirectOpen);
            sendBroadcast(bcast);
        } catch (Throwable ignored) {}
        try {
            Intent view = new Intent(Intent.ACTION_VIEW, Uri.parse(url));
            view.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            int nid = 4700 + Math.abs(url.hashCode() % 100);
            PendingIntent pi = PendingIntent.getActivity(
                    this,
                    nid,
                    view,
                    PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT
            );
            String hostPreview = url;
            try {
                Uri parsed = Uri.parse(url);
                String h = parsed.getHost();
                String p = parsed.getPath();
                if (h != null && !h.isEmpty()) {
                    hostPreview = (p == null || p.isEmpty() || "/".equals(p)) ? h : (h + p);
                }
            } catch (Throwable ignored) {}
            if (hostPreview.length() > 64) hostPreview = hostPreview.substring(0, 64) + "…";
            String title = "🔗 跨端链接接力 · " + senderName;
            NotificationManager nm = (NotificationManager) getSystemService(NOTIFICATION_SERVICE);
            if (nm != null) {
                Notification n = new Notification.Builder(this, URL_HANDOFF_CHANNEL_ID)
                        .setSmallIcon(R.drawable.ic_notif_island)
                        .setColor(Color.parseColor("#1677FF"))
                        .setContentTitle(title)
                        .setContentText(hostPreview)
                        .setContentIntent(pi)
                        .setCategory(Notification.CATEGORY_RECOMMENDATION)
                        .setVisibility(Notification.VISIBILITY_PUBLIC)
                        .addAction(new Notification.Action.Builder(null, "立即打开", pi).build())
                        .setAutoCancel(true)
                        .setTimeoutAfter(30_000L)
                        .build();
                nm.notify(nid, n);
            }
            if (tryDirectOpen) {
                try {
                    startActivity(view);
                } catch (Throwable ignored) {}
            }
        } catch (Throwable ignored) {}
    }

    private void postWatcherNotification(String message) {
        try {
            Vibrator v = (Vibrator) getSystemService(VIBRATOR_SERVICE);
            if (v != null && v.hasVibrator()) {
                v.vibrate(VibrationEffect.createOneShot(220L, VibrationEffect.DEFAULT_AMPLITUDE));
            }
            NotificationManager nm = (NotificationManager) getSystemService(NOTIFICATION_SERVICE);
            if (nm != null) {
                Intent open = new Intent(this, MainActivity.class);
                PendingIntent pi = PendingIntent.getActivity(this, 88, open, PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
                Notification n = new Notification.Builder(this, AI_ASK_CHANNEL_ID)
                        .setSmallIcon(R.drawable.ic_notif_island)
                        .setColor(Color.parseColor("#1677FF"))
                        .setContentTitle("👁 灵屿屏幕哨兵提醒")
                        .setContentText(message == null || message.isEmpty() ? "监测条件已触发" : message)
                        .setContentIntent(pi)
                        .setAutoCancel(true)
                        .build();
                nm.notify(5011, n);
            }
        } catch (Throwable ignored) {}
    }

    private void postAiDoneNotification(String message) {
        if (prefs != null && !prefs.isAiDoneAlarmEnabled()) return;
        try {
            Vibrator v = (Vibrator) getSystemService(VIBRATOR_SERVICE);
            if (v != null && v.hasVibrator()) {
                v.vibrate(VibrationEffect.createWaveform(new long[]{0, 220, 120, 280}, -1));
            }
            NotificationManager nm = (NotificationManager) getSystemService(NOTIFICATION_SERVICE);
            if (nm != null) {
                Intent open = new Intent(this, MainActivity.class);
                PendingIntent pi = PendingIntent.getActivity(this, 89, open, PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
                Notification n = new Notification.Builder(this, AI_ASK_CHANNEL_ID)
                        .setSmallIcon(R.drawable.ic_notif_island)
                        .setColor(Color.parseColor("#10B981"))
                        .setContentTitle("✅ AI 舰队全部完工")
                        .setContentText(message == null || message.isEmpty() ? "所有正在运行的 AI 任务已完成" : message)
                        .setContentIntent(pi)
                        .setAutoCancel(true)
                        .build();
                nm.notify(5012, n);
            }
        } catch (Throwable ignored) {}
    }

    @Override
    public void onDestroy() {
        stopFindPhoneRing();
        serviceRunning = false;
        running.set(false);
        ShizukuClient.removeListener(shizukuBindListener);
        RootClipboardBridge.stop();
        if (shotWatcher != null) shotWatcher.stop();
        ringHandler.removeCallbacks(netRoamTask);
        if (tetherRx != null) {
            try { unregisterReceiver(tetherRx); } catch (Throwable ignored) {}
            tetherRx = null;
        }
        if (wifiCallback != null) {
            try {
                ConnectivityManager cm = (ConnectivityManager) getSystemService(CONNECTIVITY_SERVICE);
                if (cm != null) cm.unregisterNetworkCallback(wifiCallback);
            } catch (Throwable ignored) {}
            wifiCallback = null;
        }
        try { if (wifiLock != null && wifiLock.isHeld()) wifiLock.release(); } catch (Throwable ignored) {}
        wifiLock = null;
        try { if (clipMgr != null) clipMgr.removePrimaryClipChangedListener(clipListener); } catch (Throwable ignored) {}
        for (PcLink link : activeLinks.values()) {
            link.alive.set(false);
            if (link.sseThread != null) link.sseThread.interrupt();
        }
        activeLinks.clear();
        CONNECTED_MAP.clear();
        if (telemThread != null) telemThread.interrupt();
        if (clipWatchThread != null) clipWatchThread.interrupt();
        if (downloadExec != null) downloadExec.shutdownNow();
        if (fanoutExec != null) fanoutExec.shutdownNow();
        super.onDestroy();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }

    public static void start(Context ctx) {
        Intent i = new Intent(ctx, AuraForegroundService.class);
        if (Build.VERSION.SDK_INT >= 26) ctx.startForegroundService(i);
        else ctx.startService(i);
    }
}
