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
    public static final String ACTION_PUSH_CLIP = "com.auraisle.companion.PUSH_CLIP";
    public static final String ACTION_STOP = "com.auraisle.companion.STOP";
    public static final String ACTION_CANCEL_TRANSFER = "com.auraisle.companion.CANCEL_TRANSFER";
    public static final String ACTION_STOP_RING = "com.auraisle.companion.STOP_RING";
    public static final String ACTION_SYNC_SETTINGS = "com.auraisle.companion.SYNC_SETTINGS";
    public static final String ACTION_FILES_UPDATED = "com.auraisle.companion.FILES_UPDATED";
    public static final String ACTION_TRANSFER_PROGRESS = "com.auraisle.companion.TRANSFER_PROGRESS";

    private static volatile boolean serviceRunning = false;
    private static volatile String lastSyncedClip = "";
    private static volatile long lastSyncedAt = 0L;
    private static volatile String lastSyncedImgUri = "";
    private static volatile long lastSyncedImgAt = 0L;
    private static volatile AtomicBoolean activeDownloadCancel;

    private final AtomicBoolean running = new AtomicBoolean(false);
    private final Set<String> downloadingIds = Collections.newSetFromMap(new ConcurrentHashMap<>());
    private final Set<Long> notifiedAskIds = Collections.newSetFromMap(new ConcurrentHashMap<>());
    private ExecutorService downloadExec;
    private Prefs prefs;
    private Thread sseThread;
    private Thread telemThread;
    private Thread clipWatchThread;
    private ClipboardManager clipMgr;
    private ScreenshotWatcher shotWatcher;
    private ConnectivityManager.NetworkCallback wifiCallback;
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

    private final ClipboardManager.OnPrimaryClipChangedListener clipListener = () -> {
        if (!running.get() || prefs == null || !prefs.hasConnection() || !prefs.isBidirectionalClip()) return;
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
                    String uriStr = uri.toString();
                    long now = System.currentTimeMillis();
                    if (!uriStr.equals(lastSyncedImgUri) || now - lastSyncedImgAt >= 8_000L) {
                        lastSyncedImgUri = uriStr;
                        lastSyncedImgAt = now;
                        final Uri finalUri = uri;
                        new Thread(() -> AuraClient.postClipboardImage(prefs, getContentResolver(), finalUri), "aura-clip-img-up").start();
                    }
                    return;
                }
            }
            CharSequence cs = item.coerceToText(this);
            if (cs == null || cs.length() == 0) return;
            pushClipIfNew(cs.toString());
        } catch (Throwable ignored) {}
    };

    private final ShizukuClient.StatusListener shizukuBindListener = () -> {
        try {
            if (ShizukuClient.isRunning() && ShizukuClient.hasPermission()) {
                ShizukuClient.bindUserService(this, this::pushClipIfNew);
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

    private void pushClipIfNew(String raw) {
        if (raw == null || raw.isEmpty() || prefs == null || !prefs.hasConnection() || !prefs.isBidirectionalClip()) return;
        if (raw.equals(lastSyncedClip) && System.currentTimeMillis() - lastSyncedAt < 8_000L) return;
        if (raw.equals(lastSyncedClip)) return;
        lastSyncedClip = raw;
        lastSyncedAt = System.currentTimeMillis();
        final String payload = raw;
        new Thread(() -> AuraClient.postClipboardText(prefs, payload), "aura-clip-up").start();
    }

    @Override
    public void onCreate() {
        super.onCreate();
        AuraClient.init(this);
        PrivilegeManager.init(this);
        ShizukuClient.addListener(shizukuBindListener);
        ShizukuClient.requestBinder(this);
        ShizukuClient.bindUserService(this, this::pushClipIfNew);
        prefs = new Prefs(this);
        downloadExec = Executors.newSingleThreadExecutor();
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
        if (prefs.isAutoPushScreenshots()) shotWatcher.start();
        else shotWatcher.stop();
    }

    private void registerWifiCallback() {
        try {
            ConnectivityManager cm = (ConnectivityManager) getSystemService(CONNECTIVITY_SERVICE);
            if (cm == null) return;
            NetworkRequest req = new NetworkRequest.Builder()
                    .addTransportType(NetworkCapabilities.TRANSPORT_WIFI)
                    .build();
            wifiCallback = new ConnectivityManager.NetworkCallback() {
                @Override
                public void onAvailable(Network network) {
                    if (prefs == null || !prefs.hasConnection()) return;
                    new Thread(() -> {
                        try {
                            boolean roamed = AuraClient.roamByDeviceId(AuraForegroundService.this, prefs);
                            if (roamed) {
                                NotificationManager nm = (NotificationManager) getSystemService(NOTIFICATION_SERVICE);
                                if (nm != null) nm.notify(1001, buildNotif());
                                AuraStatusWidgetProvider.updateAll(AuraForegroundService.this);
                                try { sendBroadcast(new Intent(ACTION_FILES_UPDATED).setPackage(getPackageName())); } catch (Throwable ignored) {}
                            }
                        } catch (Throwable ignored) {}
                    }, "aura-wifi-roam").start();
                }
            };
            cm.registerNetworkCallback(req, wifiCallback);
        } catch (Throwable ignored) {}
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        String act = intent != null ? intent.getAction() : null;
        if (ACTION_STOP.equals(act)) {
            userStopped = true;
            prefs.setServiceEnabled(false);
            KeepAliveHelper.cancelWatchdog(this);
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
            return START_STICKY;
        }
        if (ACTION_PUSH_CLIP.equals(act)) {
            pushCurrentClipboard();
            return START_STICKY;
        }
        KeepAliveHelper.scheduleWatchdog(this);
        startForeground(1001, buildNotif());
        serviceRunning = true;
        if (running.compareAndSet(false, true)) {
            sseThread = new Thread(() -> AuraClient.runSseLoop(prefs, running, new AuraClient.SseCallback() {
                @Override
                public void onStatus(boolean connected, String msg) {
                    linkConnected = connected;
                    if (connected) {
                        String enc = prefs.isE2eeEnabled() ? "加密" : "";
                        String priv = (ShizukuClient.isClipEventActive() || (ShizukuClient.isRunning() && ShizukuClient.hasPermission()))
                                ? "Shizuku"
                                : PrivilegeManager.hasCachedPrivilege() ? "Root" : "";
                        if (!priv.isEmpty() && !enc.isEmpty()) lastStatusSubText = priv + " · " + enc;
                        else if (!priv.isEmpty()) lastStatusSubText = priv;
                        else if (!enc.isEmpty()) lastStatusSubText = enc;
                        else lastStatusSubText = "实时同步";
                    } else {
                        lastStatusSubText = (msg != null && !msg.isEmpty() && msg.length() <= 10) ? msg : "等待网络";
                    }
                    NotificationManager nm = (NotificationManager) getSystemService(NOTIFICATION_SERVICE);
                    if (nm != null) nm.notify(1001, buildNotif());
                    AuraStatusWidgetProvider.updateAll(AuraForegroundService.this);
                }

                @Override
                public void onState(JSONObject state) {
                    handleStateUpdate(state);
                }

                @Override
                public void onCommandPending() {
                    JSONArray cmds = AuraClient.fetchCommands(prefs);
                    for (int i = 0; i < cmds.length(); i++) {
                        JSONObject cmd = cmds.optJSONObject(i);
                        if (cmd == null) continue;
                        String kind = cmd.optString("kind");
                        String payload = cmd.optString("payload");
                        if ("find_phone".equals(kind)) {
                            startFindPhoneRing();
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
                        } else if ("open_url".equals(kind) && (payload.startsWith("http://") || payload.startsWith("https://"))) {
                            Intent view = new Intent(Intent.ACTION_VIEW, Uri.parse(payload));
                            view.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
                            try { startActivity(view); } catch (Throwable ignored) {}
                        }
                    }
                }
            }), "aura-sse");
            sseThread.start();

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
                        if (prefs.hasConnection() && prefs.isBatterySync()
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
                                AuraClient.postPhoneStatus(prefs, pct, chg, tempC, PrivilegeManager.hasCachedPrivilege(), phoneDnd);
                            }
                        }
                        if (prefs.hasConnection()) {
                            try {
                                JSONObject rm = AuraClient.fetchRemoteStatus(prefs);
                                prefs.setPcDndCached(rm.optBoolean("pc_dnd", false));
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
                    long sleepMs = interactive ? 10_000L : 45_000L;
                    try { Thread.sleep(sleepMs); } catch (InterruptedException ignored) { return; }
                }
            }, "aura-telem");
            telemThread.start();

            clipWatchThread = new Thread(() -> {
                boolean seeded = false;
                while (running.get()) {
                    try {
                        if (ShizukuClient.isClipEventActive()) {
                            Thread.sleep(10_000L);
                            continue;
                        }
                        PowerManager pm = (PowerManager) getSystemService(POWER_SERVICE);
                        if (pm != null && !pm.isInteractive()) {
                            Thread.sleep(5000L);
                            continue;
                        }
                        if (prefs.hasConnection() && prefs.isBidirectionalClip() && PrivilegeManager.hasCachedPrivilege()) {
                            String txt = PrivilegeManager.readClipboardPrivileged();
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
                    try { Thread.sleep(2500L); } catch (InterruptedException ignored) { return; }
                }
            }, "aura-clip-watch");
            clipWatchThread.start();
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

    private void handleStateUpdate(JSONObject state) {
        if (state == null) return;
        // 1) PC -> Phone 实时剪贴板（文本 + 图片）
        if (prefs.isAutoCopyClip() || prefs.isBidirectionalClip()) {
            JSONArray clips = state.optJSONArray("clipboard");
            if (clips != null && clips.length() > 0) {
                JSONObject top = clips.optJSONObject(0);
                if (top != null) {
                    String kind = top.optString("kind");
                    if ("text".equals(kind)) {
                        String txt = top.optString("text", "");
                        if (!txt.isEmpty() && !txt.equals(lastSyncedClip)) {
                            noteRemoteOrLocalClip(txt);
                            boolean wrote = false;
                            try {
                                if (clipMgr != null) {
                                    clipMgr.setPrimaryClip(ClipData.newPlainText("AuraIsle", txt));
                                    wrote = true;
                                }
                            } catch (Throwable ignored) {}
                            if (!wrote && PrivilegeManager.hasCachedPrivilege()) {
                                PrivilegeManager.writeClipboardPrivileged(txt);
                            }
                        }
                    } else if ("image".equals(kind) && downloadExec != null) {
                        if ("手机".equals(top.optString("from"))) {
                            // 跳过本机上传引起的回环镜像
                        } else {
                            final String cid = top.optString("id", "");
                            final String key = "img_" + cid;
                            if (!cid.isEmpty() && prefs.getDownloadedOutboxUri(key).isEmpty() && downloadingIds.add(key)) {
                                downloadExec.execute(() -> {
                                    try {
                                        Uri saved = AuraClient.downloadClipImageToGallery(this, prefs, cid);
                                        if (saved != null) {
                                            prefs.markOutboxDownloaded(key, saved.toString());
                                            lastSyncedImgUri = saved.toString();
                                            lastSyncedImgAt = System.currentTimeMillis();
                                            try {
                                                if (clipMgr != null) {
                                                    clipMgr.setPrimaryClip(ClipData.newUri(getContentResolver(), "AuraIsle", saved));
                                                }
                                            } catch (Throwable ignored) {}
                                            postClipImageSavedNotif("电脑剪贴板图片", "已复制并存入相册", saved, 2600 + Math.abs(cid.hashCode() % 200));
                                        }
                                    } finally {
                                        downloadingIds.remove(key);
                                    }
                                });
                            }
                        }
                    }
                }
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
                    if (!prefs.getDownloadedOutboxUri(fid).isEmpty()) continue;
                    if (!downloadingIds.add(fid)) continue;
                    downloadExec.execute(() -> {
                        AtomicBoolean cancelFlag = new AtomicBoolean(false);
                        activeDownloadCancel = cancelFlag;
                        int nid = 2000 + Math.abs(fid.hashCode() % 400);
                        try {
                            Uri saved = AuraClient.downloadOutboxFileResumable(this, prefs, fid, fname, cancelFlag, (done, total, speed) -> {
                                int pct = total > 0 ? (int) Math.min(100, (done * 100L) / total) : 0;
                                postProgressNotif(nid, fname, pct, speed);
                                broadcastProgress(fname, done, total, speed, true, "接收");
                            });
                            NotificationManager nm = (NotificationManager) getSystemService(NOTIFICATION_SERVICE);
                            if (nm != null) nm.cancel(nid);
                            broadcastProgress(fname, 0, 0, 0, false, "接收");
                            if (saved != null) {
                                prefs.markOutboxDownloaded(fid, saved.toString());
                                String mime = guessMime(fname);
                                prefs.addReceivedFile(fname, saved.toString(), fsize, mime, System.currentTimeMillis());
                                postFileSavedNotif("已自动接收文件", fname + " · 已存入 Download/AuraIsle", saved, nid);
                                try { sendBroadcast(new Intent(ACTION_FILES_UPDATED).setPackage(getPackageName())); } catch (Throwable ignored) {}
                            }
                        } finally {
                            if (activeDownloadCancel == cancelFlag) activeDownloadCancel = null;
                            downloadingIds.remove(fid);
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
                if (clipMgr != null && clipMgr.hasPrimaryClip()) {
                    ClipData cd = clipMgr.getPrimaryClip();
                    if (cd != null && cd.getItemCount() > 0) {
                        CharSequence cs = cd.getItemAt(0).coerceToText(this);
                        if (cs != null && cs.length() > 0) {
                            noteRemoteOrLocalClip(cs.toString());
                            AuraClient.postClipboardText(prefs, cs.toString());
                            return;
                        }
                    }
                }
                if (PrivilegeManager.hasCachedPrivilege()) {
                    String txt = PrivilegeManager.readClipboardPrivileged();
                    if (txt != null && !txt.isEmpty()) {
                        noteRemoteOrLocalClip(txt);
                        AuraClient.postClipboardText(prefs, txt);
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
        String title = linkConnected ? ("已连接 · " + pcName) : ("正在重连 · " + pcName);
        String body = linkConnected ? liveSummary : "恢复同一局域网后将自动连接";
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
            } catch (Throwable ignored) {}
            new Thread(PrivilegeManager::restartForegroundServicePrivileged, "aura-revive").start();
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

    @Override
    public void onDestroy() {
        stopFindPhoneRing();
        serviceRunning = false;
        running.set(false);
        ShizukuClient.removeListener(shizukuBindListener);
        if (shotWatcher != null) shotWatcher.stop();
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
        if (sseThread != null) sseThread.interrupt();
        if (telemThread != null) telemThread.interrupt();
        if (clipWatchThread != null) clipWatchThread.interrupt();
        if (downloadExec != null) downloadExec.shutdownNow();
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
