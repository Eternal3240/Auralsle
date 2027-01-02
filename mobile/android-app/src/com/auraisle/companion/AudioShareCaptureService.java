package com.auraisle.companion;

import android.app.Activity;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.media.AudioAttributes;
import android.media.AudioFormat;
import android.media.AudioPlaybackCaptureConfiguration;
import android.media.AudioRecord;
import android.media.MediaRecorder;
import android.media.projection.MediaProjection;
import android.media.projection.MediaProjectionManager;
import android.net.wifi.WifiManager;
import android.os.Build;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import android.os.PowerManager;

import java.util.ArrayList;
import java.util.List;

/**
 * 手机→多台电脑 10ms 超低延迟音频共享采集服务（基于 `SendFanout` 架构）。
 * 严格遵守 Android 14/15 `startForeground` -> `getMediaProjection` -> `registerCallback` -> `AudioRecord` 顺序。
 */
public class AudioShareCaptureService extends Service {
    public static final String CHANNEL_ID = "auraisle_audio_up_ch";
    private static final int NOTIF_ID = 6602;

    public static final String ACTION_START_SYSTEM = "com.auraisle.companion.AUDIO_UP_SYS";
    public static final String ACTION_START_SYSTEM_ROOT = "com.auraisle.companion.AUDIO_UP_SYS_ROOT";
    public static final String ACTION_START_MIC = "com.auraisle.companion.AUDIO_UP_MIC";
    public static final String ACTION_UPDATE_TARGETS = "com.auraisle.companion.AUDIO_UP_TARGETS";
    public static final String ACTION_STOP = "com.auraisle.companion.AUDIO_UP_STOP";
    public static final String ACTION_UPLINK_STATE = "com.auraisle.companion.AUDIO_UPLINK_STATE";
    public static final String ACTION_ROOT_CAPTURE_FALLBACK = "com.auraisle.companion.AUDIO_ROOT_FALLBACK";

    public static final String EXTRA_RESULT_CODE = "result_code";
    public static final String EXTRA_RESULT_DATA = "result_data";
    public static final String EXTRA_PC_KEY = "pc_key";
    public static final String EXTRA_PC_KEYS = "pc_keys";

    public static final class UplinkState {
        public final boolean active;
        public final String mode;
        public final String pcName;
        public final String transport;
        public final int kbps;
        public final int connectedCount;
        public final int totalCount;
        public final String statusText;

        UplinkState(boolean active, String mode, String pcName, String transport, int kbps,
                    int connectedCount, int totalCount, String statusText) {
            this.active = active;
            this.mode = mode == null ? "" : mode;
            this.pcName = pcName == null ? "" : pcName;
            this.transport = transport == null ? "udp" : transport;
            this.kbps = kbps;
            this.connectedCount = connectedCount;
            this.totalCount = totalCount;
            this.statusText = statusText == null ? "" : statusText;
        }
    }

    private static volatile UplinkState sState = new UplinkState(false, "", "", "udp", 0, 0, 0, "未共享");
    private static volatile SendFanout sActiveFanout;
    public static UplinkState getLiveState() { return sState; }

    public static java.util.Map<String, String> getLiveSlotStatuses() {
        SendFanout fo = sActiveFanout;
        return fo == null ? java.util.Collections.emptyMap() : fo.getSlotStatuses();
    }

    public static java.util.Set<String> getLiveTargetKeys() {
        SendFanout fo = sActiveFanout;
        return fo == null ? java.util.Collections.emptySet() : fo.getTargetKeys();
    }

    public static void updateCodecLive(String codec) {
        SendFanout fo = sActiveFanout;
        if (fo != null) fo.setCodec(codec);
    }

    public static void updateTargets(Context ctx, String[] pcKeys) {
        Intent it = new Intent(ctx, AudioShareCaptureService.class)
                .setAction(ACTION_UPDATE_TARGETS)
                .putExtra(EXTRA_PC_KEYS, pcKeys == null ? new String[0] : pcKeys);
        try { ctx.startService(it); } catch (Throwable ignored) {}
    }

    public static void startSystemShare(Context ctx, int resultCode, Intent data, String pcKey) {
        startSystemShareMulti(ctx, resultCode, data,
                (pcKey == null || pcKey.isEmpty()) ? new String[0] : new String[]{pcKey});
    }

    public static void startSystemShareMulti(Context ctx, int resultCode, Intent data, String[] pcKeys) {
        Intent it = new Intent(ctx, AudioShareCaptureService.class)
                .setAction(ACTION_START_SYSTEM)
                .putExtra(EXTRA_RESULT_CODE, resultCode)
                .putExtra(EXTRA_RESULT_DATA, data)
                .putExtra(EXTRA_PC_KEYS, pcKeys == null ? new String[0] : pcKeys);
        if (Build.VERSION.SDK_INT >= 26) ctx.startForegroundService(it);
        else ctx.startService(it);
    }

    public static void startSystemShareRootMulti(Context ctx, String[] pcKeys) {
        Intent it = new Intent(ctx, AudioShareCaptureService.class)
                .setAction(ACTION_START_SYSTEM_ROOT)
                .putExtra(EXTRA_PC_KEYS, pcKeys == null ? new String[0] : pcKeys);
        if (Build.VERSION.SDK_INT >= 26) ctx.startForegroundService(it);
        else ctx.startService(it);
    }

    public static void startMicShare(Context ctx, String pcKey) {
        startMicShareMulti(ctx, (pcKey == null || pcKey.isEmpty()) ? new String[0] : new String[]{pcKey});
    }

    public static void startMicShareMulti(Context ctx, String[] pcKeys) {
        Intent it = new Intent(ctx, AudioShareCaptureService.class)
                .setAction(ACTION_START_MIC)
                .putExtra(EXTRA_PC_KEYS, pcKeys == null ? new String[0] : pcKeys);
        if (Build.VERSION.SDK_INT >= 26) ctx.startForegroundService(it);
        else ctx.startService(it);
    }

    public static void stopService(Context ctx) {
        try { ctx.startService(new Intent(ctx, AudioShareCaptureService.class).setAction(ACTION_STOP)); } catch (Throwable ignored) {}
    }

    private MediaProjection mediaProjection;
    private AudioRecord audioRecord;
    private volatile java.net.ServerSocket rootServer;
    private volatile java.net.Socket rootClient;
    private volatile java.io.InputStream rootStream;
    private volatile java.lang.Process rootProc;
    private volatile Thread rootBootThread;
    private SendFanout fanout;
    private PowerManager.WakeLock wakeLock;
    private WifiManager.WifiLock wifiLock;
    private Prefs prefs;

    @Override public void onCreate() {
        super.onCreate();
        AuraClient.init(this);
        PrivilegeManager.init(this);
        prefs = new Prefs(this);
        AudioDiagLog.init(this);
        ensureChannel();
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        String action = intent == null ? ACTION_STOP : intent.getAction();
        if (ACTION_STOP.equals(action)) { shutdown(); stopSelf(); return START_NOT_STICKY; }
        // 严格互斥：手机开启广播时立即停止收听电脑音频，杜绝回声与双播打架
        AudioSyncService.stopService(this);
        if (ACTION_UPDATE_TARGETS.equals(action)) {
            SendFanout fo = fanout;
            if (fo != null) {
                String[] keys = intent != null ? intent.getStringArrayExtra(EXTRA_PC_KEYS) : null;
                List<AuraClient.Endpoint> next = resolveEndpointsExact(keys);
                if (next.isEmpty()) {
                    AudioDiagLog.log("CAP", "updateTargets empty -> stopping");
                    shutdown();
                    stopSelf();
                    return START_NOT_STICKY;
                }
                fo.updateTargets(next);
                AudioDiagLog.log("CAP", "updateTargets count=" + next.size());
                updateNotification("正在共享到 " + joinTargetNames(next));
            }
            return START_STICKY;
        }
        shutdown();

        String[] reqKeys = intent != null ? intent.getStringArrayExtra(EXTRA_PC_KEYS) : null;
        if ((reqKeys == null || reqKeys.length == 0) && intent != null) {
            String single = intent.getStringExtra(EXTRA_PC_KEY);
            if (single != null && !single.isEmpty()) reqKeys = new String[]{single};
        }
        List<AuraClient.Endpoint> targets = resolveEndpoints(reqKeys);
        if (targets.isEmpty()) {
            publishState(new UplinkState(false, "", "", "udp", 0, 0, 0, "未连接电脑"));
            stopSelf();
            return START_NOT_STICKY;
        }
        String joinedNames = joinTargetNames(targets);
        boolean isSystemRoot = ACTION_START_SYSTEM_ROOT.equals(action);
        boolean isSystem = ACTION_START_SYSTEM.equals(action) || isSystemRoot;
        String mode = isSystem ? "system" : "mic";
        Notification n = buildNotification((isSystem ? "正在共享系统音频到 " : "正在共享麦克风到 ") + joinedNames);
        try {
            if (Build.VERSION.SDK_INT >= 29) {
                int fgsType = isSystemRoot
                        ? ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK
                        : (isSystem
                            ? ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION
                            : (Build.VERSION.SDK_INT >= 30 ? ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE : 0));
                startForeground(NOTIF_ID, n, fgsType);
            } else {
                startForeground(NOTIF_ID, n);
            }
        } catch (Throwable e) {
            publishState(new UplinkState(false, mode, joinedNames, "udp", 0, 0, targets.size(), "无法启动前台采集：" + e.getMessage()));
            stopSelf();
            return START_NOT_STICKY;
        }

        if (isSystemRoot) {
            startRootSystemCapture(targets, reqKeys, mode, joinedNames);
            return START_NOT_STICKY;
        }

        AudioRecord rec = null;
        boolean isFloatRecord = false;
        if (isSystem) {
            if (Build.VERSION.SDK_INT < 29) {
                publishState(new UplinkState(false, mode, joinedNames, "udp", 0, 0, targets.size(), "内部音频需要 Android 10+"));
                shutdown(); stopSelf(); return START_NOT_STICKY;
            }
            int resCode = intent.getIntExtra(EXTRA_RESULT_CODE, Activity.RESULT_CANCELED);
            Intent resData = intent.getParcelableExtra(EXTRA_RESULT_DATA);
            if (resCode != Activity.RESULT_OK || resData == null) {
                publishState(new UplinkState(false, mode, joinedNames, "udp", 0, 0, targets.size(), "未授予音频捕获权限"));
                shutdown(); stopSelf(); return START_NOT_STICKY;
            }
            try {
                MediaProjectionManager mpm = (MediaProjectionManager) getSystemService(MEDIA_PROJECTION_SERVICE);
                mediaProjection = mpm.getMediaProjection(resCode, resData);
                if (mediaProjection == null) throw new IllegalStateException("MediaProjection 为空");
                mediaProjection.registerCallback(new MediaProjection.Callback() {
                    @Override public void onStop() { shutdown(); stopSelf(); }
                }, new Handler(Looper.getMainLooper()));
                AudioPlaybackCaptureConfiguration cfg = new AudioPlaybackCaptureConfiguration.Builder(mediaProjection)
                        .addMatchingUsage(AudioAttributes.USAGE_MEDIA)
                        .addMatchingUsage(AudioAttributes.USAGE_GAME)
                        .addMatchingUsage(AudioAttributes.USAGE_UNKNOWN)
                        .build();
                // 对齐 haop2922-ai/AudioMixing AudioSend.java：优先 48kHz 立体声 16-bit PCM（8 块 80ms 环形缓冲），避开厂商浮点内录衰减/发闷
                int[] encs = new int[]{AudioFormat.ENCODING_PCM_16BIT, AudioFormat.ENCODING_PCM_FLOAT};
                for (int enc : encs) {
                    boolean isF = (enc == AudioFormat.ENCODING_PCM_FLOAT);
                    int fb = isF ? AudioCodec.PCM_F32_FRAME_BYTES : AudioCodec.PCM_FRAME_BYTES;
                    AudioRecord cand = null;
                    try {
                        AudioFormat fmt = new AudioFormat.Builder()
                                .setEncoding(enc)
                                .setSampleRate(AudioCodec.SAMPLE_RATE)
                                .setChannelMask(AudioFormat.CHANNEL_IN_STEREO)
                                .build();
                        int minBuf = AudioRecord.getMinBufferSize(AudioCodec.SAMPLE_RATE, AudioFormat.CHANNEL_IN_STEREO, enc);
                        cand = new AudioRecord.Builder()
                                .setAudioPlaybackCaptureConfig(cfg)
                                .setAudioFormat(fmt)
                                .setBufferSizeInBytes(Math.max(minBuf, fb * 8))
                                .build();
                        if (cand.getState() == AudioRecord.STATE_INITIALIZED) {
                            rec = cand;
                            isFloatRecord = isF;
                            break;
                        }
                        cand.release();
                    } catch (Throwable ignored) {
                        if (cand != null) { try { cand.release(); } catch (Throwable ignored2) {} }
                    }
                }
            } catch (Throwable e) {
                publishState(new UplinkState(false, mode, joinedNames, "udp", 0, 0, targets.size(), "启动内录失败：" + e.getMessage()));
                shutdown(); stopSelf(); return START_NOT_STICKY;
            }
        } else {
            try {
                // 优先 UNPROCESSED + ENCODING_PCM_16BIT，避免通话降噪/AGC 染色与厂商浮点畸变
                int[] micSources = {
                        MediaRecorder.AudioSource.UNPROCESSED,
                        MediaRecorder.AudioSource.MIC,
                        MediaRecorder.AudioSource.DEFAULT
                };
                int[] encs = new int[]{AudioFormat.ENCODING_PCM_16BIT, AudioFormat.ENCODING_PCM_FLOAT};
                outer:
                for (int enc : encs) {
                    boolean isF = (enc == AudioFormat.ENCODING_PCM_FLOAT);
                    int fb = isF ? AudioCodec.PCM_F32_FRAME_BYTES : AudioCodec.PCM_FRAME_BYTES;
                    int minBuf = AudioRecord.getMinBufferSize(AudioCodec.SAMPLE_RATE, AudioFormat.CHANNEL_IN_STEREO, enc);
                    int bufBytes = Math.max(minBuf, fb * 8);
                    for (int src : micSources) {
                        AudioRecord cand = null;
                        try {
                            cand = new AudioRecord(src, AudioCodec.SAMPLE_RATE,
                                    AudioFormat.CHANNEL_IN_STEREO, enc, bufBytes);
                            if (cand.getState() == AudioRecord.STATE_INITIALIZED) {
                                rec = cand;
                                isFloatRecord = isF;
                                break outer;
                            }
                            cand.release();
                        } catch (Throwable ignored) {
                            if (cand != null) { try { cand.release(); } catch (Throwable ignored2) {} }
                        }
                    }
                }
            } catch (Throwable e) {
                publishState(new UplinkState(false, mode, joinedNames, "udp", 0, 0, targets.size(), "打开麦克风失败：" + e.getMessage()));
                shutdown(); stopSelf(); return START_NOT_STICKY;
            }
        }
        if (rec == null || rec.getState() != AudioRecord.STATE_INITIALIZED) {
            if (rec != null) { try { rec.release(); } catch (Throwable ignored) {} }
            publishState(new UplinkState(false, mode, joinedNames, "udp", 0, 0, targets.size(), "音频采集初始化失败"));
            shutdown(); stopSelf(); return START_NOT_STICKY;
        }

        acquireLocks();
        audioRecord = rec;
        publishState(new UplinkState(true, mode, joinedNames, "udp", 0, 0, targets.size(),
                "正在建立 " + targets.size() + " 台直连 UDP 通道…"));
        final String fMode = mode;
        final String fNames = joinedNames;
        fanout = new SendFanout(this, prefs, mode, rec, isFloatRecord, targets,
                (conn, total, kbps, summary) -> {
                    SendFanout fo = fanout;
                    String tr = fo == null ? "udp" : fo.currentTransport();
                    publishState(new UplinkState(true, fMode, fNames, tr, kbps, conn, total, summary));
                });
        sActiveFanout = fanout;
        AudioDiagLog.log("CAP", "start mode=" + mode + " float_rec=" + isFloatRecord + " targets=" + targets.size());
        fanout.start();
        return START_NOT_STICKY;
    }

    private List<AuraClient.Endpoint> resolveEndpointsExact(String[] pcKeys) {
        List<AuraClient.Endpoint> out = new ArrayList<>();
        if (pcKeys == null || pcKeys.length == 0) return out;
        List<Prefs.SavedPc> saved = prefs.getSavedPcs();
        for (String k : pcKeys) {
            if (k == null || k.isEmpty()) continue;
            for (Prefs.SavedPc pc : saved) {
                if (k.equals(pc.stableKey())) {
                    AuraClient.Endpoint ep = AuraClient.Endpoint.fromSavedPc(prefs, pc);
                    if (ep.hasConnection()) out.add(ep);
                    break;
                }
            }
        }
        return out;
    }

    private List<AuraClient.Endpoint> resolveEndpoints(String[] pcKeys) {
        List<AuraClient.Endpoint> out = new ArrayList<>();
        List<Prefs.SavedPc> saved = prefs.getSavedPcs();
        if (pcKeys != null && pcKeys.length > 0) {
            for (String k : pcKeys) {
                if (k == null || k.isEmpty()) continue;
                for (Prefs.SavedPc pc : saved) {
                    if (k.equals(pc.stableKey())) {
                        AuraClient.Endpoint ep = AuraClient.Endpoint.fromSavedPc(prefs, pc);
                        if (ep.hasConnection()) out.add(ep);
                        break;
                    }
                }
            }
        }
        if (out.isEmpty()) {
            // 默认面向全部已配对电脑广播（不再被 sync_enabled 开关误过滤）
            for (Prefs.SavedPc pc : saved) {
                AuraClient.Endpoint ep = AuraClient.Endpoint.fromSavedPc(prefs, pc);
                if (ep.hasConnection()) out.add(ep);
            }
        }
        if (out.isEmpty()) {
            AuraClient.Endpoint def = AuraClient.Endpoint.fromPrefs(prefs);
            if (def.hasConnection()) out.add(def);
        }
        return out;
    }

    private static String joinTargetNames(List<AuraClient.Endpoint> list) {
        if (list.size() == 1) return list.get(0).name;
        return list.size() + " 台电脑";
    }

    private void startRootSystemCapture(final List<AuraClient.Endpoint> targets, final String[] reqKeys,
                                        final String mode, final String joinedNames) {
        acquireLocks();
        publishState(new UplinkState(true, mode, joinedNames, "udp", 0, 0, targets.size(),
                "正在免弹窗启动 Root 原声内录…"));
        final String[] fallbackKeys = reqKeys == null ? new String[0] : reqKeys;
        Thread t = new Thread(() -> {
            java.net.ServerSocket srv = null;
            java.net.Socket cli = null;
            java.io.InputStream is = null;
            java.lang.Process proc = null;
            try {
                srv = new java.net.ServerSocket(0, 1, java.net.InetAddress.getByName("127.0.0.1"));
                srv.setSoTimeout(2800);
                rootServer = srv;
                int port = srv.getLocalPort();
                String apk = getApplicationInfo().sourceDir;
                String cmd = "CLASSPATH=\"" + apk + "\" /system/bin/app_process /system/bin "
                        + "com.auraisle.companion.RootAudioCaptureMain " + port;
                AudioDiagLog.log("CAP", "root_exec port=" + port);
                proc = new ProcessBuilder("su", "-c", cmd).redirectErrorStream(true).start();
                rootProc = proc;

                cli = srv.accept();
                cli.setTcpNoDelay(true);
                cli.setReceiveBufferSize(AudioCodec.PCM_FRAME_BYTES * 16);
                is = cli.getInputStream();
                byte[] hdr = new byte[8];
                int got = 0;
                while (got < hdr.length) {
                    int n = is.read(hdr, got, hdr.length - got);
                    if (n < 0) throw new java.io.IOException("root_hdr_eof");
                    got += n;
                }
                if (hdr[0] != 'A' || hdr[1] != 'U' || hdr[2] != 'R' || hdr[3] != 'A') {
                    throw new java.io.IOException("root_hdr_magic");
                }
                int capMode = hdr[4] & 0xFF;
                if (capMode != 1 && capMode != 2) {
                    throw new java.io.IOException("root_cap_mode=" + capMode);
                }
                if (Thread.currentThread().isInterrupted()) {
                    throw new InterruptedException("cancelled");
                }
                rootClient = cli;
                rootStream = is;
                final String modeTag = capMode == 1 ? "Root 双路原声" : "Root 内录";
                AudioDiagLog.log("CAP", "root_ok mode=" + capMode + " targets=" + targets.size());
                publishState(new UplinkState(true, mode, joinedNames, "udp", 0, 0, targets.size(),
                        modeTag + " · 正在建立 " + targets.size() + " 台通道…"));
                updateNotification(modeTag + "共享到 " + joinedNames);
                SendFanout fo = new SendFanout(AudioShareCaptureService.this, prefs, mode, is,
                        this::closeRootResources, targets, (conn, total, kbps, summary) -> {
                            SendFanout cur = fanout;
                            String tr = cur == null ? "udp" : cur.currentTransport();
                            publishState(new UplinkState(true, mode, joinedNames, tr, kbps, conn, total,
                                    modeTag + " · " + summary));
                        });
                fanout = fo;
                sActiveFanout = fo;
                fo.start();
            } catch (Throwable e) {
                AudioDiagLog.log("CAP", "root_fallback err=" + e.getMessage());
                if (is != null) { try { is.close(); } catch (Throwable ignored) {} }
                if (cli != null) { try { cli.close(); } catch (Throwable ignored) {} }
                if (srv != null) { try { srv.close(); } catch (Throwable ignored) {} }
                if (proc != null) { try { proc.destroy(); } catch (Throwable ignored) {} }
                closeRootResources();
                boolean cancelled = Thread.currentThread().isInterrupted();
                releaseLocks();
                publishState(new UplinkState(false, "", "", "udp", 0, 0, 0, "未共享"));
                if (!cancelled) {
                    try {
                        sendBroadcast(new Intent(ACTION_ROOT_CAPTURE_FALLBACK)
                                .setPackage(getPackageName())
                                .putExtra(EXTRA_PC_KEYS, fallbackKeys));
                    } catch (Throwable ignored) {}
                }
                stopSelf();
            }
        }, "aura-root-cap-boot");
        rootBootThread = t;
        t.start();
    }

    private void closeRootResources() {
        java.io.InputStream is = rootStream; rootStream = null;
        java.net.Socket cli = rootClient; rootClient = null;
        java.net.ServerSocket srv = rootServer; rootServer = null;
        java.lang.Process proc = rootProc; rootProc = null;
        if (is != null) { try { is.close(); } catch (Throwable ignored) {} }
        if (cli != null) { try { cli.close(); } catch (Throwable ignored) {} }
        if (srv != null) { try { srv.close(); } catch (Throwable ignored) {} }
        if (proc != null) { try { proc.destroy(); } catch (Throwable ignored) {} }
    }

    private void shutdown() {
        Thread bt = rootBootThread;
        rootBootThread = null;
        if (bt != null) bt.interrupt();
        SendFanout fo = fanout;
        fanout = null;
        sActiveFanout = null;
        if (fo != null) {
            AudioDiagLog.log("CAP", "shutdown");
            try { fo.stop(); } catch (Throwable ignored) {}
        }
        closeRootResources();
        if (audioRecord != null) {
            try { audioRecord.stop(); } catch (Throwable ignored) {}
            try { audioRecord.release(); } catch (Throwable ignored) {}
            audioRecord = null;
        }
        if (mediaProjection != null) {
            try { mediaProjection.stop(); } catch (Throwable ignored) {}
            mediaProjection = null;
        }
        releaseLocks();
        publishState(new UplinkState(false, "", "", "udp", 0, 0, 0, "未共享"));
    }

    private void acquireLocks() {
        try {
            if (wakeLock == null) {
                PowerManager pm = (PowerManager) getSystemService(POWER_SERVICE);
                if (pm != null) {
                    wakeLock = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "auraisle:audio_up_wake");
                    wakeLock.setReferenceCounted(false);
                }
            }
            if (wakeLock != null && !wakeLock.isHeld()) wakeLock.acquire(4 * 60 * 60 * 1000L);
        } catch (Throwable ignored) {}
        try {
            if (wifiLock == null) {
                WifiManager wm = (WifiManager) getApplicationContext().getSystemService(WIFI_SERVICE);
                if (wm != null) {
                    int mode = Build.VERSION.SDK_INT >= 29
                            ? WifiManager.WIFI_MODE_FULL_LOW_LATENCY
                            : WifiManager.WIFI_MODE_FULL_HIGH_PERF;
                    wifiLock = wm.createWifiLock(mode, "auraisle:audio_up_wifi");
                    wifiLock.setReferenceCounted(false);
                }
            }
            if (wifiLock != null && !wifiLock.isHeld()) wifiLock.acquire();
        } catch (Throwable ignored) {}
    }

    private void releaseLocks() {
        try { if (wakeLock != null && wakeLock.isHeld()) wakeLock.release(); } catch (Throwable ignored) {}
        try { if (wifiLock != null && wifiLock.isHeld()) wifiLock.release(); } catch (Throwable ignored) {}
    }

    private void ensureChannel() {
        if (Build.VERSION.SDK_INT >= 26) {
            NotificationManager nm = (NotificationManager) getSystemService(NOTIFICATION_SERVICE);
            if (nm != null) {
                NotificationChannel ch = new NotificationChannel(CHANNEL_ID, "手机音频共享", NotificationManager.IMPORTANCE_LOW);
                ch.setSound(null, null); ch.setShowBadge(false);
                nm.createNotificationChannel(ch);
            }
        }
    }

    private Notification buildNotification(String text) {
        PendingIntent openPi = PendingIntent.getActivity(this, 20, new Intent(this, MainActivity.class),
                PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
        PendingIntent stopPi = PendingIntent.getService(this, 21, new Intent(this, AudioShareCaptureService.class).setAction(ACTION_STOP),
                PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
        Notification.Builder nb = Build.VERSION.SDK_INT >= 26 ? new Notification.Builder(this, CHANNEL_ID) : new Notification.Builder(this);
        return nb.setSmallIcon(R.drawable.ic_launcher)
                .setContentTitle("灵屿音频共享")
                .setContentText(text)
                .setContentIntent(openPi)
                .addAction(0, "停止共享", stopPi)
                .setOngoing(true)
                .setOnlyAlertOnce(true)
                .build();
    }

    private void updateNotification(String text) {
        try {
            NotificationManager nm = (NotificationManager) getSystemService(NOTIFICATION_SERVICE);
            if (nm != null) nm.notify(NOTIF_ID, buildNotification(text));
        } catch (Throwable ignored) {}
    }

    private void publishState(UplinkState st) {
        sState = st;
        try { sendBroadcast(new Intent(ACTION_UPLINK_STATE).setPackage(getPackageName())); } catch (Throwable ignored) {}
    }

    @Override public void onDestroy() { shutdown(); super.onDestroy(); }
    @Override public IBinder onBind(Intent intent) { return null; }
}
