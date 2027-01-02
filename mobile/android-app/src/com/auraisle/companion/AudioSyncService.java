package com.auraisle.companion;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.pm.ServiceInfo;
import android.graphics.Bitmap;
import android.media.AudioAttributes;
import android.media.AudioFocusRequest;
import android.media.AudioFormat;
import android.media.AudioManager;
import android.media.AudioTrack;
import android.media.MediaMetadata;
import android.media.session.MediaSession;
import android.media.session.PlaybackState;
import android.net.wifi.WifiManager;
import android.os.Build;
import android.os.IBinder;
import android.os.PowerManager;
import android.os.SystemClock;

import org.json.JSONObject;

import java.io.DataInputStream;
import java.io.EOFException;
import java.net.DatagramPacket;
import java.net.DatagramSocket;
import java.net.HttpURLConnection;
import java.net.InetAddress;
import java.net.SocketTimeoutException;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;
import java.util.concurrent.atomic.AtomicBoolean;

import javax.crypto.Cipher;
import javax.crypto.spec.GCMParameterSpec;
import javax.crypto.spec.SecretKeySpec;

/**
 * 电脑→手机超低延迟多设备音频同步服务 v6.7（复刻 `haop2922-ai/AudioMixing` 双线程架构）：
 * - Thread 1 (`rxThread`): 优先 10ms UDP 直连（/api/mobile/audio/join），1.2s 内无回应自动降级 TCP 流。
 * - Thread 2 (`mixThread`): 严格 10ms 墙钟驱动低延迟 `AudioTrack` + 32 槽自适应抖动缓冲 + 2ms 交叉淡化无爆音追赶。
 * - 零 `setPlaybackRate()` 变调、零 RX 线程阻塞、零 GC 分配。
 */
public class AudioSyncService extends Service {
    public static final String CHANNEL_ID = "auraisle_audio_media_v2";
    private static final int NOTIF_ID = 6601;

    public static final String ACTION_START = "com.auraisle.companion.AUDIO_SYNC_START";
    public static final String ACTION_STOP = "com.auraisle.companion.AUDIO_SYNC_STOP";
    public static final String ACTION_SET_OFFSET = "com.auraisle.companion.AUDIO_SYNC_OFFSET";
    public static final String ACTION_SET_TARGET = "com.auraisle.companion.AUDIO_SYNC_TARGET";
    public static final String ACTION_SET_GAIN = "com.auraisle.companion.AUDIO_SYNC_GAIN";
    public static final String ACTION_SWITCH_CODEC = "com.auraisle.companion.AUDIO_SYNC_CODEC";
    public static final String ACTION_SET_SOUND_FX = "com.auraisle.companion.AUDIO_SYNC_FX";
    public static final String ACTION_REOPEN_TRACK = "com.auraisle.companion.AUDIO_REOPEN_TRACK";
    public static final String ACTION_MEDIA_PREV = "com.auraisle.companion.AUDIO_MEDIA_PREV";
    public static final String ACTION_MEDIA_PLAY_PAUSE = "com.auraisle.companion.AUDIO_MEDIA_PLAY_PAUSE";
    public static final String ACTION_MEDIA_NEXT = "com.auraisle.companion.AUDIO_MEDIA_NEXT";
    public static final String ACTION_AUDIO_STATE = "com.auraisle.companion.AUDIO_STATE";

    public static final String EXTRA_PC_KEY = "pc_key";
    public static final String EXTRA_CODEC = "codec";
    public static final String EXTRA_OFFSET_MS = "offset_ms";
    public static final String EXTRA_TARGET_MS = "target_ms";
    public static final String EXTRA_GAIN_PCT = "gain_pct";
    public static final String EXTRA_MUTED = "muted";
    public static final String EXTRA_ROLE = "role";
    public static final String EXTRA_EQ = "eq_preset";

    private static final int SLOTS = 64; // 64 * 10ms = 640ms（支持 +500ms 蓝牙偏移校准）
    private static final int MASK = SLOTS - 1;
    private static final int CROSSFADE_FRAMES = 96; // 2ms @ 48kHz
    private static final int MIN_TARGET_MS = 40;
    private static final int MAX_TARGET_MS = 500;
    private static final int AUTO_ADAPT_MAX_MS = 250;
    private static final int PLAY_START_MS = 30;
    private static final byte[] TCP_AAD_PREFIX = "audio-stream".getBytes(StandardCharsets.UTF_8);

    public static final class LiveState {
        public final boolean active;
        public final boolean connected;
        public final String pcKey;
        public final String pcName;
        public final String codec;
        public final String transport; // "udp" | "tcp"
        public final float rttMs;
        public final int bufferedMs;
        public final int targetMs;
        public final long loss;
        public final int kbps;
        public final boolean sourceMuted;
        public final long fecRecovered;
        public final boolean clockSynced;
        public final String activeOutputName;
        public final String statusText;

        LiveState(boolean active, boolean connected, String pcKey, String pcName, String codec,
                  String transport, float rttMs, int bufferedMs, int targetMs, long loss,
                  int kbps, boolean sourceMuted, String statusText) {
            this(active, connected, pcKey, pcName, codec, transport, rttMs, bufferedMs, targetMs, loss,
                    kbps, sourceMuted, 0L, false, sActiveOutputName, statusText);
        }

        LiveState(boolean active, boolean connected, String pcKey, String pcName, String codec,
                  String transport, float rttMs, int bufferedMs, int targetMs, long loss,
                  int kbps, boolean sourceMuted, long fecRecovered, boolean clockSynced,
                  String activeOutputName, String statusText) {
            this.active = active;
            this.connected = connected;
            this.pcKey = pcKey == null ? "" : pcKey;
            this.pcName = pcName == null ? "" : pcName;
            this.codec = AudioCodec.normalizeCodecName(codec);
            this.transport = transport == null ? "udp" : transport;
            this.rttMs = rttMs;
            this.bufferedMs = bufferedMs;
            this.targetMs = targetMs;
            this.loss = loss;
            this.kbps = kbps;
            this.sourceMuted = sourceMuted;
            this.fecRecovered = fecRecovered;
            this.clockSynced = clockSynced;
            this.activeOutputName = activeOutputName == null ? "外放" : activeOutputName;
            this.statusText = statusText == null ? "" : statusText;
        }
    }

    private static volatile LiveState sLive = new LiveState(false, false, "", "", "pcm", "udp", 0f, 0, 55, 0, 0, false, "待机");
    private static volatile int sLocalOffsetMs = 0;
    private static volatile int sBaseTargetMs = 55;
    private static volatile int sGainPct = 100;
    private static volatile boolean sMuted = false;
    private static volatile int sChannelRole = SoundProcessor.ROLE_STEREO;
    private static volatile int sEqPreset = SoundProcessor.EQ_FLAT;
    private static volatile float sLivePeak = 0f;
    private static volatile float sLiveBass = 0f;
    private static volatile String sActiveOutputKey = "speaker";
    private static volatile String sActiveOutputName = "扬声器";

    public static LiveState getLiveState() { return sLive; }
    public static int getGainPct() { return sGainPct; }
    public static boolean isMuted() { return sMuted; }
    public static int getChannelRole() { return sChannelRole; }
    public static int getEqPreset() { return sEqPreset; }
    public static float getLivePeak() { return sLivePeak; }
    public static float getLiveBass() { return sLiveBass; }
    public static String getActiveOutputKey() { return sActiveOutputKey; }
    public static String getActiveOutputName() { return sActiveOutputName; }

    public static void setSoundFxLive(Context ctx, int role, int eqPreset) {
        sChannelRole = Math.max(0, Math.min(SoundProcessor.ROLE_MAX, role));
        sEqPreset = Math.max(0, Math.min(5, eqPreset));
        try {
            ctx.startService(new Intent(ctx, AudioSyncService.class)
                    .setAction(ACTION_SET_SOUND_FX)
                    .putExtra(EXTRA_ROLE, sChannelRole)
                    .putExtra(EXTRA_EQ, sEqPreset));
        } catch (Throwable ignored) {}
    }

    public static void startForPc(Context ctx, String pcKey, String codec) {
        Intent it = new Intent(ctx, AudioSyncService.class)
                .setAction(ACTION_START)
                .putExtra(EXTRA_PC_KEY, pcKey == null ? "" : pcKey)
                .putExtra(EXTRA_CODEC, AudioCodec.normalizeCodecName(codec));
        if (Build.VERSION.SDK_INT >= 26) ctx.startForegroundService(it);
        else ctx.startService(it);
    }

    public static void stopService(Context ctx) {
        try { ctx.startService(new Intent(ctx, AudioSyncService.class).setAction(ACTION_STOP)); } catch (Throwable ignored) {}
    }

    public static void setOffsetLive(Context ctx, int offsetMs) {
        sLocalOffsetMs = Math.max(-200, Math.min(500, offsetMs));
        try {
            ctx.startService(new Intent(ctx, AudioSyncService.class).setAction(ACTION_SET_OFFSET).putExtra(EXTRA_OFFSET_MS, sLocalOffsetMs));
        } catch (Throwable ignored) {}
    }

    public static void setGainLive(Context ctx, int gainPct, boolean muted) {
        sGainPct = Math.max(0, Math.min(150, gainPct));
        sMuted = muted;
        try {
            ctx.startService(new Intent(ctx, AudioSyncService.class)
                    .setAction(ACTION_SET_GAIN)
                    .putExtra(EXTRA_GAIN_PCT, sGainPct)
                    .putExtra(EXTRA_MUTED, sMuted));
        } catch (Throwable ignored) {}
    }

    public static void setTargetLive(Context ctx, int targetMs) {
        sBaseTargetMs = Math.max(MIN_TARGET_MS, Math.min(MAX_TARGET_MS, targetMs));
        try {
            ctx.startService(new Intent(ctx, AudioSyncService.class).setAction(ACTION_SET_TARGET).putExtra(EXTRA_TARGET_MS, sBaseTargetMs));
        } catch (Throwable ignored) {}
    }

    public static void reopenTrackLive(Context ctx) {
        try {
            ctx.startService(new Intent(ctx, AudioSyncService.class).setAction(ACTION_REOPEN_TRACK));
        } catch (Throwable ignored) {}
    }

    // 64 槽浮点环形抖动缓冲（RX 写入，MIX 读取，支持原生 32-bit 浮点直通与 +500ms 校准）
    private final Object ringLock = new Object();
    private final float[][] ringData = new float[SLOTS][AudioCodec.FRAME_I16_COUNT];
    private final boolean[] ringPresent = new boolean[SLOTS];
    private final int[] ringSeq = new int[SLOTS];
    private int readSeq = 0, highestSeq = 0;
    private boolean hasSeq = false, primed = false;
    private long firstPktMs = 0L, lastPktMs = 0L;
    private int autoGrowMs = 0, gapTicks = 0, cleanSecs = 0, padTicks = 0;
    private boolean fadeInAfterPad = false;
    private long lastAdaptMs = 0L;
    private long lastArrivalUs = 0L;
    private int lastSeqTs = 0;
    private float jitterUs = 0f;
    private float lastL = 0f, lastR = 0f;
    private boolean needCrossfade = false;
    private float fadeFromL = 0f, fadeFromR = 0f;
    private volatile long lostCount = 0L;
    private volatile long bytesInWindow = 0L;
    private volatile boolean trackIsFloat = false;

    private final AtomicBoolean running = new AtomicBoolean(false);
    private final AtomicBoolean wantReopenTrack = new AtomicBoolean(false);
    private Thread rxThread;
    private Thread mixThread;
    private volatile DatagramSocket activeUdp;
    private volatile HttpURLConnection activeTcp;
    private volatile long activeSessionId = 0L;
    private volatile AuraClient.Endpoint targetEp;
    private volatile String activeCodec = "pcm";
    private volatile String activeTransport = "udp";
    private volatile float rttMs = 0f;
    private volatile boolean sourceMuted = false;
    private volatile long fecRecovered = 0L;
    private volatile boolean clockSynced = false;
    private android.media.AudioDeviceCallback audioDevCb;
    private MediaSession mediaSession;
    private AudioFocusRequest focusRequest;
    private volatile String mediaTitle = "";
    private volatile String mediaArtist = "";
    private volatile String mediaAlbum = "";
    private volatile String mediaLyricLine = "";
    private volatile String mediaLyricSub = "";
    private volatile String mediaLyricHash = "";
    private volatile String loadingLyricHash = "";
    private volatile String mediaLyricInfoJson = "";
    private volatile String mediaTrackKey = "";
    private volatile int mediaSessionGen = 0;
    private volatile boolean mediaPlaying = true;
    private volatile long mediaDurationMs = 0L;
    private volatile long mediaPositionMs = 0L;
    private volatile long mediaPosAnchorElapsedMs = 0L;
    private volatile String mediaCoverHash = "";
    private volatile String loadingCoverHash = "";
    private volatile Bitmap mediaCoverBmp = null;
    private volatile int mediaAccentColor = 0xFF1E293B;
    private volatile String lastPushedMetaSig = "";
    private volatile String lastPushedNotifSig = "";
    private volatile int lastPushedPbState = -1;
    private volatile long lastPushedPbPosMs = -1L;
    private volatile long lastPushedPbAtMs = 0L;
    private volatile long lastRemoteStatusPollMs = 0L;
    private volatile long lastMediaUpdateMs = 0L;
    private volatile boolean statusPollInflight = false;
    private BroadcastReceiver metaReceiver;

    // 4 组滑动窗口 XOR FEC 解码器
    private static final class FecGroup {
        int base, codec, mask;
        boolean recovered;
        byte[][] frames = new byte[AudioCodec.FEC_GROUP_K][];
        byte[] parity;

        FecGroup(int base, int codec) { this.base = base; this.codec = codec; }

        byte[] tryRecover(int[] outSeqCodec) {
            if (recovered) return null;
            int full = (1 << AudioCodec.FEC_GROUP_K) - 1;
            if (Integer.bitCount(mask) != AudioCodec.FEC_GROUP_K - 1 || parity == null || parity.length < 2) return null;
            int miss = Integer.numberOfTrailingZeros((~mask) & full);
            if (miss >= AudioCodec.FEC_GROUP_K) return null;
            byte[] rec = parity.clone();
            for (int i = 0; i < AudioCodec.FEC_GROUP_K; i++) {
                if (i == miss) continue;
                byte[] d = frames[i];
                if (d == null || d.length + 2 > rec.length) return null;
                rec[0] ^= (byte) (d.length & 0xFF);
                rec[1] ^= (byte) ((d.length >>> 8) & 0xFF);
                for (int k = 0; k < d.length; k++) rec[2 + k] ^= d[k];
            }
            int origLen = (rec[0] & 0xFF) | ((rec[1] & 0xFF) << 8);
            if (origLen > rec.length - 2) return null;
            recovered = true;
            outSeqCodec[0] = base + miss;
            outSeqCodec[1] = codec;
            return Arrays.copyOfRange(rec, 2, 2 + origLen);
        }
    }

    private static final class FecDecoder {
        private final FecGroup[] ring = new FecGroup[6];
        private int nextIdx = 0;
        long recoveredCount = 0L;

        private FecGroup getGroup(int base, int codec) {
            for (FecGroup g : ring) {
                if (g != null && g.base == base) {
                    if (g.codec != codec) {
                        g.codec = codec; g.mask = 0; g.recovered = false; g.parity = null;
                        Arrays.fill(g.frames, null);
                    }
                    return g;
                }
            }
            FecGroup g = new FecGroup(base, codec);
            ring[nextIdx % ring.length] = g;
            nextIdx++;
            return g;
        }

        byte[] onData(int seq, int codec, byte[] plain, int off, int len, int[] outSeqCodec) {
            int base = seq & ~(AudioCodec.FEC_GROUP_K - 1);
            int slot = seq - base;
            FecGroup g = getGroup(base, codec);
            g.frames[slot] = Arrays.copyOfRange(plain, off, off + len);
            g.mask |= (1 << slot);
            byte[] r = g.tryRecover(outSeqCodec);
            if (r != null) recoveredCount++;
            return r;
        }

        byte[] onFec(int seqBase, int codec, byte[] plain, int off, int len, int[] outSeqCodec) {
            FecGroup g = getGroup(seqBase, codec);
            g.parity = Arrays.copyOfRange(plain, off, off + len);
            byte[] r = g.tryRecover(outSeqCodec);
            if (r != null) recoveredCount++;
            return r;
        }
    }

    // 三时间戳 NTP/Snapcast 滑窗中位数时钟同步
    private static final class ClockSyncEstimator {
        private final long[] rtts = new long[9];
        private final long[] offs = new long[9];
        private int count = 0, idx = 0;
        long lastRttUs = 0L;

        void record(long t0, long t1, long t2) {
            if (t2 < t0) return;
            long rtt = t2 - t0;
            long off = t1 - (t0 + rtt / 2L);
            lastRttUs = rtt;
            if (count >= 3) {
                long minRtt = Long.MAX_VALUE;
                for (int i = 0; i < count; i++) if (rtts[i] < minRtt) minRtt = rtts[i];
                if (rtt > minRtt * 2L + 8_000L) return;
            }
            rtts[idx] = rtt;
            offs[idx] = off;
            idx = (idx + 1) % 9;
            if (count < 9) count++;
        }

        boolean synced() { return count >= 2; }
        long medianOffsetUs() {
            if (count == 0) return 0L;
            long[] copy = Arrays.copyOf(offs, count);
            Arrays.sort(copy);
            return copy[count / 2];
        }
        float rttMs() { return lastRttUs / 1000f; }
    }

    private void refreshActiveOutputProfile(boolean applySaved) {
        try {
            android.media.AudioManager am = (android.media.AudioManager) getSystemService(AUDIO_SERVICE);
            if (am == null) return;
            android.media.AudioDeviceInfo[] outs = am.getDevices(android.media.AudioManager.GET_DEVICES_OUTPUTS);
            String bestKey = "speaker";
            String bestName = "扬声器";
            int bestRank = 0;
            if (outs != null) {
                for (android.media.AudioDeviceInfo d : outs) {
                    int ty = d.getType();
                    int rank = 0;
                    String tag = "扬声器";
                    if (ty == android.media.AudioDeviceInfo.TYPE_BLUETOOTH_A2DP || ty == 26) { rank = 4; tag = "蓝牙耳机"; }
                    else if (ty == android.media.AudioDeviceInfo.TYPE_USB_HEADSET || ty == android.media.AudioDeviceInfo.TYPE_USB_DEVICE) { rank = 3; tag = "USB 音频"; }
                    else if (ty == android.media.AudioDeviceInfo.TYPE_WIRED_HEADSET || ty == android.media.AudioDeviceInfo.TYPE_WIRED_HEADPHONES) { rank = 2; tag = "有线耳机"; }
                    else if (ty == android.media.AudioDeviceInfo.TYPE_BUILTIN_SPEAKER) { rank = 1; tag = "扬声器"; }
                    if (rank > bestRank) {
                        bestRank = rank;
                        CharSequence prod = d.getProductName();
                        String pname = prod == null ? "" : prod.toString().trim();
                        bestName = (!pname.isEmpty() && rank >= 2) ? pname : tag;
                        bestKey = ty + ":" + bestName;
                    }
                }
            }
            boolean changed = !bestKey.equals(sActiveOutputKey);
            sActiveOutputKey = bestKey;
            sActiveOutputName = bestName;
            if (applySaved && changed && prefs != null) {
                Prefs.AudioProfile prof = prefs.getAudioDeviceProfile(bestKey);
                if (prof != null) {
                    sLocalOffsetMs = prof.offsetMs;
                    sGainPct = prof.gainPct;
                    sMuted = prof.muted;
                    sChannelRole = prof.role;
                    sEqPreset = prof.eq;
                    prefs.setAudioLocalOffsetMs(sLocalOffsetMs);
                    prefs.setDeviceAudioVolume("local", sGainPct);
                    prefs.setDeviceAudioMuted("local", sMuted);
                    prefs.setAudioChannelRole(sChannelRole);
                    prefs.setAudioEqPreset(sEqPreset);
                    AudioDiagLog.log("PROF", "restore " + bestName + " off=" + sLocalOffsetMs + "ms role=" + sChannelRole + " eq=" + sEqPreset);
                    sendBroadcast(new Intent(ACTION_AUDIO_STATE).setPackage(getPackageName()));
                }
            }
        } catch (Throwable ignored) {}
    }

    private void saveActiveOutputProfile() {
        if (prefs != null && sActiveOutputKey != null && !sActiveOutputKey.isEmpty()) {
            prefs.saveAudioDeviceProfile(sActiveOutputKey, sActiveOutputName, sLocalOffsetMs, sGainPct, sMuted, sChannelRole, sEqPreset);
        }
    }

    private PowerManager.WakeLock wakeLock;
    private WifiManager.WifiLock wifiLock;
    private Prefs prefs;

    @Override
    public void onCreate() {
        super.onCreate();
        prefs = new Prefs(this);
        AudioDiagLog.init(this);
        sLocalOffsetMs = prefs.getAudioLocalOffsetMs();
        sBaseTargetMs = prefs.getAudioSyncDelayMs();
        sGainPct = prefs.getDeviceAudioVolume("local");
        sMuted = prefs.isDeviceAudioMuted("local");
        sChannelRole = prefs.getAudioChannelRole();
        sEqPreset = prefs.getAudioEqPreset();
        refreshActiveOutputProfile(false);
        try {
            android.media.AudioManager am = (android.media.AudioManager) getSystemService(AUDIO_SERVICE);
            if (am != null) {
                audioDevCb = new android.media.AudioDeviceCallback() {
                    @Override public void onAudioDevicesAdded(android.media.AudioDeviceInfo[] addedDevices) {
                        refreshActiveOutputProfile(true);
                    }
                    @Override public void onAudioDevicesRemoved(android.media.AudioDeviceInfo[] removedDevices) {
                        refreshActiveOutputProfile(true);
                    }
                };
                am.registerAudioDeviceCallback(audioDevCb, null);
            }
        } catch (Throwable ignored) {}
        ensureChannel();
        initMediaSession();
        registerMetaReceiver();
    }

    private void initMediaSession() {
        try {
            mediaSession = new MediaSession(this, "AuraIsleAudioSync");
            PendingIntent openPi = PendingIntent.getActivity(this, 10,
                    new Intent(this, MusicPlayerActivity.class).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
                    PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
            mediaSession.setSessionActivity(openPi);
            AudioAttributes attrs = new AudioAttributes.Builder()
                    .setUsage(AudioAttributes.USAGE_MEDIA)
                    .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
                    .build();
            mediaSession.setPlaybackToLocal(attrs);
            mediaSession.setCallback(new MediaSession.Callback() {
                @Override public void onPlay() { dispatchMediaRemote("play_pause"); }
                @Override public void onPause() { dispatchMediaRemote("play_pause"); }
                @Override public void onSkipToPrevious() { dispatchMediaRemote("prev"); }
                @Override public void onSkipToNext() { dispatchMediaRemote("next"); }
                @Override public void onSeekTo(long pos) {
                    long clamped = Math.max(0L, mediaDurationMs > 0L ? Math.min(mediaDurationMs, pos) : pos);
                    mediaPositionMs = clamped;
                    mediaPosAnchorElapsedMs = SystemClock.elapsedRealtime();
                    pushPlaybackState(true);
                    final AuraClient.Endpoint ep = targetEp != null ? targetEp : AuraClient.Endpoint.fromPrefs(prefs);
                    if (ep != null && ep.hasConnection()) {
                        new Thread(() -> AuraClient.postMediaSeek(prefs, ep, clamped), "aura-ms-seek").start();
                    }
                }
                @Override public void onStop() {
                    shutdown();
                    stopSelf();
                }
            });
            mediaSession.setFlags(MediaSession.FLAG_HANDLES_MEDIA_BUTTONS | MediaSession.FLAG_HANDLES_TRANSPORT_CONTROLS);
        } catch (Throwable ignored) {}
    }

    private void registerMetaReceiver() {
        try {
            metaReceiver = new BroadcastReceiver() {
                @Override public void onReceive(Context context, Intent intent) {
                    if (intent == null || !ACTION_AUDIO_STATE.equals(intent.getAction())) return;
                    syncRemoteMediaFromLatest();
                }
            };
            IntentFilter f = new IntentFilter(ACTION_AUDIO_STATE);
            if (Build.VERSION.SDK_INT >= 33) registerReceiver(metaReceiver, f, Context.RECEIVER_NOT_EXPORTED);
            else registerReceiver(metaReceiver, f);
        } catch (Throwable ignored) {}
    }

    private void dispatchMediaRemote(final String action) {
        final AuraClient.Endpoint ep = targetEp != null ? targetEp : AuraClient.Endpoint.fromPrefs(prefs);
        if (ep == null || !ep.hasConnection()) return;
        new Thread(() -> AuraClient.postMedia(prefs, ep, action), "aura-ms-cmd").start();
    }

    private void requestMusicAudioFocus() {
        try {
            AudioManager am = (AudioManager) getSystemService(AUDIO_SERVICE);
            if (am == null) return;
            if (Build.VERSION.SDK_INT >= 26) {
                if (focusRequest == null) {
                    AudioAttributes attrs = new AudioAttributes.Builder()
                            .setUsage(AudioAttributes.USAGE_MEDIA)
                            .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
                            .build();
                    focusRequest = new AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
                            .setAudioAttributes(attrs)
                            .setAcceptsDelayedFocusGain(false)
                            .setWillPauseWhenDucked(false)
                            .setOnAudioFocusChangeListener(change -> {
                                if (change == AudioManager.AUDIOFOCUS_LOSS) {
                                    // 仅记录或降低，避免抢占瞬时中断多设备局域网同步；由用户显式停止
                                }
                            })
                            .build();
                }
                am.requestAudioFocus(focusRequest);
            } else {
                am.requestAudioFocus(null, AudioManager.STREAM_MUSIC, AudioManager.AUDIOFOCUS_GAIN);
            }
        } catch (Throwable ignored) {}
    }

    private void abandonMusicAudioFocus() {
        try {
            AudioManager am = (AudioManager) getSystemService(AUDIO_SERVICE);
            if (am == null) return;
            if (Build.VERSION.SDK_INT >= 26 && focusRequest != null) {
                am.abandonAudioFocusRequest(focusRequest);
            } else {
                am.abandonAudioFocus(null);
            }
        } catch (Throwable ignored) {}
    }

    private static Bitmap prepareFluidCloudCover(Bitmap raw) {
        if (raw == null) return null;
        try {
            int w = raw.getWidth();
            int h = raw.getHeight();
            if (w <= 0 || h <= 0) return raw;
            int side = Math.min(w, h);
            int x0 = (w - side) / 2;
            int y0 = (h - side) / 2;
            Bitmap sq = (w == h) ? raw : Bitmap.createBitmap(raw, x0, y0, side, side);
            if (side > 512) {
                Bitmap scaled = Bitmap.createScaledBitmap(sq, 512, 512, true);
                if (sq != raw && sq != scaled) sq.recycle();
                return scaled;
            }
            return sq;
        } catch (Throwable ignored) {
            return raw;
        }
    }

    private static int computeCoverAccent(Bitmap bmp) {
        if (bmp == null) return 0xFF1E293B;
        try {
            int w = bmp.getWidth(), h = bmp.getHeight();
            long rSum = 0, gSum = 0, bSum = 0, cnt = 0;
            int stepX = Math.max(1, w / 8), stepY = Math.max(1, h / 8);
            for (int y = stepY / 2; y < h; y += stepY) {
                for (int x = stepX / 2; x < w; x += stepX) {
                    int px = bmp.getPixel(x, y);
                    rSum += (px >> 16) & 0xFF;
                    gSum += (px >> 8) & 0xFF;
                    bSum += px & 0xFF;
                    cnt++;
                }
            }
            if (cnt == 0) return 0xFF1E293B;
            int r = (int) Math.min(180, Math.max(24, (rSum / cnt) * 0.65));
            int g = (int) Math.min(180, Math.max(24, (gSum / cnt) * 0.65));
            int b = (int) Math.min(195, Math.max(30, (bSum / cnt) * 0.65));
            return 0xFF000000 | (r << 16) | (g << 8) | b;
        } catch (Throwable ignored) {
            return 0xFF1E293B;
        }
    }

    private static String formatLrcTime(long ms) {
        long c = Math.max(0L, ms);
        long min = c / 60_000L;
        long sec = (c % 60_000L) / 1000L;
        long mil = c % 1000L;
        return String.format(java.util.Locale.US, "%02d:%02d.%03d", min, sec, mil);
    }

    private String effectiveLyricInfoJson() {
        if (mediaLyricInfoJson != null && !mediaLyricInfoJson.isEmpty()) return mediaLyricInfoJson;
        if (mediaLyricLine == null || mediaLyricLine.isEmpty()) return "";
        try {
            JSONObject jo = new JSONObject();
            jo.put("songName", mediaTitle);
            jo.put("artist", mediaArtist);
            if (!mediaAlbum.isEmpty()) jo.put("album", mediaAlbum);
            jo.put("lyricType", 0);
            jo.put("lyric", "[" + formatLrcTime(Math.max(0L, mediaPositionMs)) + "]" + mediaLyricLine + "\n");
            if (mediaLyricSub != null && !mediaLyricSub.isEmpty()) {
                jo.put("translationLyric", "[" + formatLrcTime(Math.max(0L, mediaPositionMs)) + "]" + mediaLyricSub + "\n");
            }
            jo.put("provider", getPackageName());
            jo.put("source", "auraisle-sync-line");
            jo.put("trackKey", mediaTrackKey);
            jo.put("sessionGeneration", Math.max(1, mediaSessionGen));
            jo.put("noLyric", false);
            return jo.toString();
        } catch (Throwable ignored) {
            return "";
        }
    }

    private void pollRemoteMediaIfStale() {
        if (!running.get() || statusPollInflight) return;
        long now = SystemClock.elapsedRealtime();
        boolean stale = mediaTitle.isEmpty() || (now - lastMediaUpdateMs > 3000L);
        if (!stale || now - lastRemoteStatusPollMs < 2500L) return;
        final AuraClient.Endpoint ep = targetEp != null ? targetEp : AuraClient.Endpoint.fromPrefs(prefs);
        if (ep == null || !ep.hasConnection()) return;
        lastRemoteStatusPollMs = now;
        statusPollInflight = true;
        new Thread(() -> {
            try {
                JSONObject st = AuraClient.fetchAudioStatus(prefs, ep);
                if (st != null && st.has("now_playing")) {
                    JSONObject np = st.optJSONObject("now_playing");
                    if (np != null) {
                        AuraForegroundService.putRemoteMedia(prefs, ep.key, np);
                        syncRemoteMediaFromLatest();
                    }
                }
            } catch (Throwable ignored) {
            } finally {
                statusPollInflight = false;
            }
        }, "aura-ms-poll").start();
    }

    private void syncRemoteMediaFromLatest() {
        if (!running.get()) return;
        JSONObject np = (targetEp != null && targetEp.key != null && !targetEp.key.isEmpty())
                ? AuraForegroundService.sRemoteMediaByPc.get(targetEp.key)
                : AuraForegroundService.getActiveRemoteMedia(prefs);
        if (np == null) return;
        lastMediaUpdateMs = SystemClock.elapsedRealtime();
        String t = np.optString("title", "").trim();
        String a = np.optString("artist", "").trim();
        String al = np.optString("album", "").trim();
        String lLine = np.optString("lyric_line", "").trim();
        String lSub = np.optString("lyric_sub", "").trim();
        String lHash = np.optString("lyric_hash", "").trim();
        boolean playing = np.optBoolean("playing", true);
        long dur = np.optLong("duration_ms", 0L);
        if (dur <= 0L) dur = Math.round(np.optDouble("duration_secs", 0.0) * 1000.0);
        long pos = np.optLong("position_ms", -1L);
        if (pos < 0L) pos = Math.round(np.optDouble("position_secs", 0.0) * 1000.0);
        if (pos < 0L) pos = 0L;
        String covHash = np.optString("cover_hash", "").trim();
        String nextTrackKey = t + "|" + a;
        boolean trackChanged = !t.isEmpty() && !nextTrackKey.equals(mediaTrackKey);
        if (trackChanged) {
            mediaSessionGen++;
            mediaTrackKey = nextTrackKey;
            mediaCoverBmp = null;
            mediaCoverHash = "";
            mediaAccentColor = 0xFF1E293B;
            mediaLyricHash = "";
            mediaLyricInfoJson = "";
            lastPushedMetaSig = "";
        }
        final int gen = mediaSessionGen;
        boolean changed = trackChanged || !t.equals(mediaTitle) || !a.equals(mediaArtist) || !al.equals(mediaAlbum)
                || !lLine.equals(mediaLyricLine) || !lSub.equals(mediaLyricSub)
                || playing != mediaPlaying || Math.abs(dur - mediaDurationMs) > 500L;
        mediaTitle = t;
        mediaArtist = a;
        mediaAlbum = al;
        mediaLyricLine = lLine;
        mediaLyricSub = lSub;
        mediaPlaying = playing;
        mediaDurationMs = Math.max(0L, dur);
        mediaPositionMs = Math.max(0L, pos);
        mediaPosAnchorElapsedMs = SystemClock.elapsedRealtime();

        boolean needCover = (!covHash.isEmpty() && !covHash.equals(mediaCoverHash) && !covHash.equals(loadingCoverHash))
                || (mediaCoverBmp == null && !t.isEmpty() && loadingCoverHash.isEmpty());
        if (needCover) {
            final String reqHash = covHash.isEmpty() ? ("track-" + gen) : covHash;
            loadingCoverHash = reqHash;
            final AuraClient.Endpoint ep = targetEp != null ? targetEp : AuraClient.Endpoint.fromPrefs(prefs);
            new Thread(() -> {
                try {
                    Bitmap raw = AuraClient.fetchMediaCover(prefs, ep);
                    if (raw != null && gen == mediaSessionGen) {
                        Bitmap bmp = prepareFluidCloudCover(raw);
                        mediaCoverBmp = bmp;
                        mediaAccentColor = computeCoverAccent(bmp);
                        mediaCoverHash = reqHash;
                        pushMediaSessionAndNotif(sLive.statusText);
                    }
                } catch (Throwable ignored) {
                } finally {
                    if (reqHash.equals(loadingCoverHash)) loadingCoverHash = "";
                }
            }, "aura-ms-cov").start();
        } else if (covHash.isEmpty() && !mediaCoverHash.isEmpty() && t.isEmpty()) {
            mediaCoverHash = "";
            mediaCoverBmp = null;
            mediaAccentColor = 0xFF1E293B;
            changed = true;
        }

        if (!lHash.isEmpty() && !lHash.equals(mediaLyricHash) && !lHash.equals(loadingLyricHash)) {
            loadingLyricHash = lHash;
            final AuraClient.Endpoint ep = targetEp != null ? targetEp : AuraClient.Endpoint.fromPrefs(prefs);
            new Thread(() -> {
                try {
                    JSONObject lrc = AuraClient.fetchMediaLyrics(prefs, ep);
                    if (lrc != null && gen == mediaSessionGen && !lrc.optBoolean("noLyric", false)) {
                        String lBody = lrc.optString("lyric", "").trim();
                        if (!lBody.isEmpty()) {
                            lrc.put("provider", getPackageName());
                            lrc.put("source", "auraisle-sync-v1");
                            lrc.put("trackKey", mediaTrackKey);
                            lrc.put("sessionGeneration", Math.max(1, gen));
                            String serialized = lrc.toString();
                            if (serialized.getBytes(StandardCharsets.UTF_8).length > 220_000) {
                                lrc.remove("rawLyric");
                                serialized = lrc.toString();
                            }
                            if (serialized.getBytes(StandardCharsets.UTF_8).length <= 220_000) {
                                mediaLyricInfoJson = serialized;
                                mediaLyricHash = lHash;
                                pushMediaSessionAndNotif(sLive.statusText);
                            }
                        }
                    }
                } catch (Throwable ignored) {
                } finally {
                    if (lHash.equals(loadingLyricHash)) loadingLyricHash = "";
                }
            }, "aura-ms-lrc").start();
        }
        if (changed) {
            pushMediaSessionAndNotif(sLive.statusText);
        } else {
            pushPlaybackState(false);
        }
    }

    private void pushPlaybackState(boolean force) {
        if (mediaSession == null) return;
        try {
            int pbState = !running.get()
                    ? PlaybackState.STATE_STOPPED
                    : (mediaPlaying ? PlaybackState.STATE_PLAYING : PlaybackState.STATE_PAUSED);
            long now = SystemClock.elapsedRealtime();
            long expectedPos = lastPushedPbPosMs;
            if (lastPushedPbState == PlaybackState.STATE_PLAYING && lastPushedPbAtMs > 0L && expectedPos >= 0L) {
                expectedPos += Math.max(0L, now - lastPushedPbAtMs);
            }
            if (!force && pbState == lastPushedPbState && Math.abs(mediaPositionMs - expectedPos) <= 1800L) {
                return;
            }
            long actions = PlaybackState.ACTION_PLAY | PlaybackState.ACTION_PAUSE
                    | PlaybackState.ACTION_PLAY_PAUSE | PlaybackState.ACTION_SKIP_TO_PREVIOUS
                    | PlaybackState.ACTION_SKIP_TO_NEXT | PlaybackState.ACTION_SEEK_TO
                    | PlaybackState.ACTION_STOP;
            mediaSession.setPlaybackState(new PlaybackState.Builder()
                    .setActions(actions)
                    .setState(pbState, mediaPositionMs, mediaPlaying ? 1.0f : 0.0f, now)
                    .build());
            lastPushedPbState = pbState;
            lastPushedPbPosMs = mediaPositionMs;
            lastPushedPbAtMs = now;
        } catch (Throwable ignored) {}
    }

    private void pushMediaSessionAndNotif(String fallbackText) {
        try {
            if (mediaSession != null) {
                String title = !mediaTitle.isEmpty() ? mediaTitle : (targetEp != null ? ("灵屿音频 · " + targetEp.name) : "灵屿音频同步");
                String artist = !mediaArtist.isEmpty() ? mediaArtist : (fallbackText != null && !fallbackText.isEmpty() ? fallbackText : "局域网无损同步");
                String lyricInfo = effectiveLyricInfoJson();
                String metaSig = title + "|" + artist + "|" + mediaAlbum + "|" + mediaDurationMs + "|"
                        + mediaCoverHash + "|" + mediaLyricHash + "|" + lyricInfo.length() + "|" + mediaLyricLine;
                if (!metaSig.equals(lastPushedMetaSig)) {
                    // 每次构造全新的 Typed MediaMetadata.Builder，避免 ColorOS 复用旧 Builder 丢失封面 Bitmap
                    MediaMetadata.Builder mb = new MediaMetadata.Builder()
                            .putString(MediaMetadata.METADATA_KEY_MEDIA_ID, mediaTrackKey.isEmpty() ? title : mediaTrackKey)
                            .putString(MediaMetadata.METADATA_KEY_TITLE, title)
                            .putString(MediaMetadata.METADATA_KEY_ARTIST, artist)
                            .putString(MediaMetadata.METADATA_KEY_DISPLAY_TITLE, title)
                            .putString(MediaMetadata.METADATA_KEY_DISPLAY_SUBTITLE, !mediaLyricLine.isEmpty() ? mediaLyricLine : artist);
                    if (!mediaAlbum.isEmpty()) {
                        mb.putString(MediaMetadata.METADATA_KEY_ALBUM, mediaAlbum);
                        mb.putString(MediaMetadata.METADATA_KEY_DISPLAY_DESCRIPTION, mediaArtist + " · " + mediaAlbum);
                    } else if (!mediaArtist.isEmpty()) {
                        mb.putString(MediaMetadata.METADATA_KEY_DISPLAY_DESCRIPTION, mediaArtist);
                    }
                    if (mediaDurationMs > 0L) mb.putLong(MediaMetadata.METADATA_KEY_DURATION, mediaDurationMs);
                    if (mediaCoverBmp != null) {
                        mb.putBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART, mediaCoverBmp);
                        mb.putBitmap(MediaMetadata.METADATA_KEY_ART, mediaCoverBmp);
                        mb.putBitmap(MediaMetadata.METADATA_KEY_DISPLAY_ICON, mediaCoverBmp);
                    }
                    if (!lyricInfo.isEmpty()) {
                        mb.putString("lyricInfo", lyricInfo);
                    }
                    mediaSession.setMetadata(mb.build());
                    lastPushedMetaSig = metaSig;
                }
                pushPlaybackState(false);
                mediaSession.setActive(running.get());
            }
        } catch (Throwable ignored) {}
        if (running.get()) {
            String notifSig = mediaTitle + "|" + mediaArtist + "|" + mediaLyricLine + "|"
                    + mediaPlaying + "|" + mediaCoverHash + "|" + mediaAccentColor + "|"
                    + (mediaTitle.isEmpty() ? fallbackText : "");
            if (!notifSig.equals(lastPushedNotifSig)) {
                lastPushedNotifSig = notifSig;
                updateNotification(fallbackText);
            }
        }
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        String action = intent == null ? ACTION_START : intent.getAction();
        if (ACTION_STOP.equals(action)) { shutdown(); stopSelf(); return START_NOT_STICKY; }
        if (ACTION_MEDIA_PREV.equals(action)) { dispatchMediaRemote("prev"); return START_STICKY; }
        if (ACTION_MEDIA_PLAY_PAUSE.equals(action)) { dispatchMediaRemote("play_pause"); return START_STICKY; }
        if (ACTION_MEDIA_NEXT.equals(action)) { dispatchMediaRemote("next"); return START_STICKY; }
        if (ACTION_SET_OFFSET.equals(action)) {
            sLocalOffsetMs = Math.max(-200, Math.min(500, intent.getIntExtra(EXTRA_OFFSET_MS, prefs.getAudioLocalOffsetMs())));
            saveActiveOutputProfile();
            return START_STICKY;
        }
        if (ACTION_SET_GAIN.equals(action)) {
            sGainPct = Math.max(0, Math.min(150, intent.getIntExtra(EXTRA_GAIN_PCT, sGainPct)));
            sMuted = intent.getBooleanExtra(EXTRA_MUTED, sMuted);
            saveActiveOutputProfile();
            return START_STICKY;
        }
        if (ACTION_SET_SOUND_FX.equals(action)) {
            sChannelRole = Math.max(0, Math.min(SoundProcessor.ROLE_MAX, intent.getIntExtra(EXTRA_ROLE, sChannelRole)));
            sEqPreset = Math.max(0, Math.min(5, intent.getIntExtra(EXTRA_EQ, sEqPreset)));
            prefs.setAudioChannelRole(sChannelRole);
            prefs.setAudioEqPreset(sEqPreset);
            saveActiveOutputProfile();
            return START_STICKY;
        }
        if (ACTION_SET_TARGET.equals(action)) {
            sBaseTargetMs = Math.max(MIN_TARGET_MS, Math.min(MAX_TARGET_MS, intent.getIntExtra(EXTRA_TARGET_MS, prefs.getAudioSyncDelayMs())));
            synchronized (ringLock) { autoGrowMs = 0; }
            return START_STICKY;
        }
        if (ACTION_SWITCH_CODEC.equals(action)) {
            String next = AudioCodec.normalizeCodecName(intent.getStringExtra(EXTRA_CODEC));
            if (!next.equals(activeCodec) && targetEp != null) {
                activeCodec = next;
                restartSession(targetEp, next);
            }
            return START_STICKY;
        }
        if (ACTION_REOPEN_TRACK.equals(action)) {
            wantReopenTrack.set(true);
            return START_STICKY;
        }

        String reqKey = intent != null ? intent.getStringExtra(EXTRA_PC_KEY) : prefs.getAudioTargetPcKey();
        // 严格互斥：开启收听电脑音频时立即停止手机音频广播
        AudioShareCaptureService.stopService(this);
        String reqCodec = intent != null ? intent.getStringExtra(EXTRA_CODEC) : prefs.getAudioCodec();
        activeCodec = AudioCodec.normalizeCodecName(reqCodec);
        sLocalOffsetMs = prefs.getAudioLocalOffsetMs();
        sBaseTargetMs = prefs.getAudioSyncDelayMs();
        sGainPct = prefs.getDeviceAudioVolume("local");
        sMuted = prefs.isDeviceAudioMuted("local");

        AuraClient.Endpoint ep = resolveEndpoint(reqKey);
        if (ep == null || !ep.hasConnection()) {
            publishState(new LiveState(false, false, "", "", activeCodec, "udp", 0f, 0, sBaseTargetMs, 0, 0, false, "未连接电脑"));
            stopSelf();
            return START_NOT_STICKY;
        }
        Notification n = buildNotification("正在连接 " + ep.name + "…");
        if (Build.VERSION.SDK_INT >= 29) startForeground(NOTIF_ID, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK);
        else startForeground(NOTIF_ID, n);
        acquireLocks();
        requestMusicAudioFocus();
        restartSession(ep, activeCodec);
        lastMediaUpdateMs = 0L;
        lastRemoteStatusPollMs = 0L;
        syncRemoteMediaFromLatest();
        pollRemoteMediaIfStale();
        pushMediaSessionAndNotif("正在连接 " + ep.name + "…");
        return START_STICKY;
    }

    private AuraClient.Endpoint resolveEndpoint(String pcKey) {
        if (pcKey != null && !pcKey.isEmpty()) {
            for (Prefs.SavedPc pc : prefs.getSavedPcs()) {
                if (pcKey.equals(pc.stableKey())) return AuraClient.Endpoint.fromSavedPc(prefs, pc);
            }
        }
        return AuraClient.Endpoint.fromPrefs(prefs);
    }

    private void resetRing() {
        synchronized (ringLock) {
            Arrays.fill(ringPresent, false);
            hasSeq = false;
            primed = false;
            firstPktMs = 0L;
            lastPktMs = 0L;
            autoGrowMs = 0;
            gapTicks = 0;
            cleanSecs = 0;
            padTicks = 0;
            fadeInAfterPad = false;
            needCrossfade = false;
            lastL = 0f;
            lastR = 0f;
            lostCount = 0L;
        }
    }

    private void pushRing(int seq, float[] pcm) {
        long now = SystemClock.elapsedRealtime();
        long nowUs = SystemClock.elapsedRealtimeNanos() / 1000L;
        synchronized (ringLock) {
            if (lastArrivalUs > 0L) {
                long exp = (long) (seq - lastSeqTs) * 10_000L;
                long act = nowUs - lastArrivalUs;
                if (exp > 0L && exp < 200_000L) {
                    jitterUs += (Math.abs(act - exp) - jitterUs) / 16f;
                }
            }
            lastArrivalUs = nowUs;
            lastSeqTs = seq;
            lastPktMs = now;

            if (!hasSeq) {
                hasSeq = true;
                readSeq = seq;
                highestSeq = seq;
                firstPktMs = now;
                primed = false;
            } else {
                int delta = seq - readSeq;
                if (delta < 0) {
                    if (delta < -16) {
                        Arrays.fill(ringPresent, false);
                        readSeq = seq;
                        highestSeq = seq;
                        firstPktMs = now;
                        primed = false;
                    } else {
                        return;
                    }
                } else if (delta >= SLOTS) {
                    int skip = Math.max(1, delta - (SLOTS / 2));
                    for (int k = 0; k < Math.min(skip, SLOTS); k++) {
                        ringPresent[(readSeq + k) & MASK] = false;
                    }
                    readSeq += skip;
                    fadeFromL = lastL; fadeFromR = lastR; needCrossfade = true;
                }
                if (seq - highestSeq > 0) highestSeq = seq;
            }
            int idx = seq & MASK;
            System.arraycopy(pcm, 0, ringData[idx], 0, AudioCodec.FRAME_I16_COUNT);
            ringSeq[idx] = seq;
            ringPresent[idx] = true;
        }
    }

    private int safeFloorMsLocked() {
        if (jitterUs <= 0f) return MIN_TARGET_MS;
        int floor = (int) Math.ceil((jitterUs / 1000f) * 3.0f);
        return Math.max(MIN_TARGET_MS, Math.min(70, floor));
    }

    private int effectiveTargetMs() {
        int raw = Math.max(MIN_TARGET_MS, Math.min(MAX_TARGET_MS, sBaseTargetMs + sLocalOffsetMs));
        int base = Math.max(safeFloorMsLocked(), raw);
        return Math.max(MIN_TARGET_MS, Math.min(MAX_TARGET_MS, base + autoGrowMs));
    }

    // 连续 PI 闭环晶振漂移微重采样器（±14ms 宽死区直通，最大 ±150ppm 4 点 Catmull-Rom 三次 Hermite 插值）
    private static final class DriftCompensator {
        private float emaErrMs = 0f;
        private float integ = 0f;
        private double frac = 0.0;
        private final float[] hl = new float[3];
        private final float[] hr = new float[3];
        private double ratio = 1.0;

        void reset() {
            emaErrMs = 0f; integ = 0f; frac = 0.0; ratio = 1.0;
            Arrays.fill(hl, 0f); Arrays.fill(hr, 0f);
        }

        private static float catmullRom(float y0, float y1, float y2, float y3, float t) {
            float t2 = t * t;
            float t3 = t2 * t;
            return 0.5f * ((2f * y1)
                    + (-y0 + y2) * t
                    + (2f * y0 - 5f * y1 + 4f * y2 - y3) * t2
                    + (-y0 + 3f * y1 - 3f * y2 + y3) * t3);
        }

        private static float sampleAt(int i, float[] inStereo, int frames, float[] hist, int ch) {
            if (i < 0) {
                int hi = Math.max(0, Math.min(2, 3 + i));
                return hist[hi];
            }
            int k = Math.min(i, frames - 1);
            return inStereo[k * 2 + ch];
        }

        private void pushHist(float[] inStereo, int frames) {
            if (frames >= 3) {
                hl[0] = inStereo[(frames - 3) * 2]; hl[1] = inStereo[(frames - 2) * 2]; hl[2] = inStereo[(frames - 1) * 2];
                hr[0] = inStereo[(frames - 3) * 2 + 1]; hr[1] = inStereo[(frames - 2) * 2 + 1]; hr[2] = inStereo[(frames - 1) * 2 + 1];
            } else {
                hl[0] = hl[2]; hl[1] = inStereo[0]; hl[2] = inStereo[(frames - 1) * 2];
                hr[0] = hr[2]; hr[1] = inStereo[1]; hr[2] = inStereo[(frames - 1) * 2 + 1];
            }
        }

        void updateErrorMs(float bufMs, float targetMs) {
            // 对齐 AudioMixing rtpaudio.py v2.54.16：以 target+10ms 为中性深度、±15ms 宽死区完全直通，
            // 过深时最多 +100ppm（≈1.7 音分），浅时 -300ppm 快速回填补满即停。
            float err = bufMs - (targetMs + 10.0f);
            emaErrMs += (err - emaErrMs) * 0.04f;
            if (Math.abs(emaErrMs) <= 15.0f) {
                integ *= 0.995f;
                ratio = 1.0;
                return;
            }
            integ = Math.max(-10f, Math.min(10f, integ + emaErrMs * 0.0005f));
            float adjPpm = Math.max(-300f, Math.min(100f, emaErrMs * 3.5f + integ * 6.0f));
            ratio = Math.max(0.9997, Math.min(1.0001, 1.0 + adjPpm * 1e-6));
        }

        int processFrame(float[] inStereo, float[] outStereo) {
            int frames = AudioCodec.FRAME_SAMPLES;
            if (Math.abs(ratio - 1.0) < 1e-6) {
                System.arraycopy(inStereo, 0, outStereo, 0, frames * 2);
                pushHist(inStereo, frames);
                frac = 0.0;
                return frames * 2;
            }
            double pos = frac;
            int outLen = 0;
            int maxOut = outStereo.length - 2;
            while (pos < frames && outLen <= maxOut) {
                int idx = (int) Math.floor(pos);
                float t = (float) (pos - idx);
                float l = catmullRom(
                        sampleAt(idx - 1, inStereo, frames, hl, 0),
                        sampleAt(idx, inStereo, frames, hl, 0),
                        sampleAt(idx + 1, inStereo, frames, hl, 0),
                        sampleAt(idx + 2, inStereo, frames, hl, 0), t);
                float r = catmullRom(
                        sampleAt(idx - 1, inStereo, frames, hr, 1),
                        sampleAt(idx, inStereo, frames, hr, 1),
                        sampleAt(idx + 1, inStereo, frames, hr, 1),
                        sampleAt(idx + 2, inStereo, frames, hr, 1), t);
                outStereo[outLen++] = Math.max(-1f, Math.min(1f, l));
                outStereo[outLen++] = Math.max(-1f, Math.min(1f, r));
                pos += ratio;
            }
            frac = Math.max(0.0, Math.min(1.0, pos - frames));
            pushHist(inStereo, frames);
            return outLen;
        }
    }

    private int bufferedSlotsLocked() {
        if (!hasSeq) return 0;
        int d = highestSeq - readSeq;
        return d < 0 ? 0 : Math.min(SLOTS, d + 1);
    }

    private boolean popRing(float[] out) {
        long now = SystemClock.elapsedRealtime();
        synchronized (ringLock) {
            if (now - lastAdaptMs >= 1000L) {
                lastAdaptMs = now;
                int maxGrow = Math.max(0, Math.min(AUTO_ADAPT_MAX_MS, MAX_TARGET_MS) - sBaseTargetMs);
                int curTarget = effectiveTargetMs();
                float jMs = jitterUs / 1000f;
                int grow = 0;
                if (gapTicks >= 3) {
                    grow = 40;
                    gapTicks = 0;
                    cleanSecs = 0;
                } else if (gapTicks >= 1) {
                    grow = 20;
                    gapTicks = 0;
                    cleanSecs = 0;
                } else if (jMs >= 12f) {
                    int need = Math.round(jMs * 3.0f) + 30;
                    if (need > curTarget) {
                        grow = Math.min(40, need - curTarget);
                        cleanSecs = 0;
                    }
                }
                if (grow > 0) {
                    autoGrowMs = Math.min(maxGrow, autoGrowMs + grow);
                    int needPad = effectiveTargetMs() - bufferedSlotsLocked() * 10 - 10;
                    if (needPad >= 10) {
                        padTicks += Math.max(1, Math.min(6, (needPad + 9) / 10));
                    }
                } else if (autoGrowMs > 0 && jMs < 10f) {
                    cleanSecs++;
                    if (cleanSecs >= 6) {
                        cleanSecs = 4; // 连续 6s 干净后每 2s 收 5ms，不低于 sBaseTargetMs
                        autoGrowMs = Math.max(0, autoGrowMs - 5);
                    }
                } else {
                    cleanSecs = 0;
                }
            }

            if (!hasSeq) return false;
            // AudioMixing v2.49 padTicks：扩深时先垫平滑淡出静音块，让 FIFO 真正积攒深起来
            if (padTicks > 0) {
                padTicks--;
                Arrays.fill(out, 0f);
                if (Math.abs(lastL) > 1e-5f || Math.abs(lastR) > 1e-5f) {
                    float pl = lastL, pr = lastR;
                    for (int i = 0; i < CROSSFADE_FRAMES; i++) {
                        float k = 1f - (i + 1f) / (CROSSFADE_FRAMES + 1f);
                        out[i * 2] = pl * k;
                        out[i * 2 + 1] = pr * k;
                    }
                    lastL = 0f;
                    lastR = 0f;
                }
                fadeFromL = 0f;
                fadeFromR = 0f;
                needCrossfade = true;
                fadeInAfterPad = true;
                return true;
            }
            int slots = bufferedSlotsLocked();
            if (slots == 0 && now - lastPktMs > 260L) {
                primed = false;
                return false;
            }
            if (!primed) {
                // 至少攒满 4~6 帧再开播，防止 Wi-Fi 首包抖动导致起初几秒频繁欠载卡顿
                int needSlots = Math.max(4, Math.min(6, effectiveTargetMs() / 10));
                long waited = now - firstPktMs;
                if (slots >= needSlots || (slots >= 3 && waited >= 90L) || (slots >= 1 && waited >= 150L)) {
                    primed = true;
                    fadeFromL = 0f;
                    fadeFromR = 0f;
                    needCrossfade = true;
                } else {
                    return false;
                }
            }

            // AudioMixing slack=30ms，防止临界点频繁丢帧产生周期性杂音
            int maxSlots = Math.max(4, (effectiveTargetMs() + 30) / 10);
            int curBuf = bufferedSlotsLocked();
            boolean trimmed = false;
            if (curBuf > maxSlots) {
                int limit = (curBuf > maxSlots + 10) ? (curBuf - maxSlots) : 1;
                for (int k = 0; k < limit; k++) {
                    ringPresent[readSeq & MASK] = false;
                    readSeq++;
                    trimmed = true;
                }
            }
            if (trimmed) { fadeFromL = lastL; fadeFromR = lastR; needCrossfade = true; }

            int ridx = readSeq & MASK;
            if (ringPresent[ridx] && ringSeq[ridx] == readSeq) {
                System.arraycopy(ringData[ridx], 0, out, 0, AudioCodec.FRAME_I16_COUNT);
                ringPresent[ridx] = false;
                readSeq++;
                if (needCrossfade) {
                    needCrossfade = false;
                    for (int i = 0; i < CROSSFADE_FRAMES; i++) {
                        float t = 0.5f - 0.5f * (float) Math.cos(Math.PI * (i + 1f) / (CROSSFADE_FRAMES + 1f));
                        out[i * 2] = fadeFromL + (out[i * 2] - fadeFromL) * t;
                        out[i * 2 + 1] = fadeFromR + (out[i * 2 + 1] - fadeFromR) * t;
                    }
                }
                lastL = out[AudioCodec.FRAME_I16_COUNT - 2];
                lastR = out[AudioCodec.FRAME_I16_COUNT - 1];
                return true;
            }

            // 区分「消费端稍微跑在发送端时钟前」与「真实丢包」：下一帧仍在路上时绝不虚构丢包
            boolean aheadOfSender = (highestSeq - readSeq) < 0;
            long sinceLast = now - lastPktMs;
            if (aheadOfSender && sinceLast <= 40L) {
                return false;
            }
            if (sinceLast <= 200L) {
                lostCount++;
                gapTicks++;
                float l = lastL, r = lastR;
                for (int i = 0; i < AudioCodec.FRAME_SAMPLES; i++) {
                    l *= 0.97f; r *= 0.97f;
                    out[i * 2] = l;
                    out[i * 2 + 1] = r;
                }
                lastL = l;
                lastR = r;
                readSeq++;
                fadeFromL = lastL; fadeFromR = lastR; needCrossfade = true;
                return true;
            }
            primed = false;
            return false;
        }
    }

    private synchronized void restartSession(final AuraClient.Endpoint ep, final String codec) {
        stopWorkers();
        resetRing();
        targetEp = ep;
        running.set(true);
        publishState(new LiveState(true, false, ep.key, ep.name, codec, "udp", 0f, 0, sBaseTargetMs, 0, 0, false, "正在建立 UDP 同步通道…"));

        final AtomicBoolean alive = new AtomicBoolean(true);
        rxThread = new Thread(() -> runRxLoop(ep, codec, alive), "aura-aud-rx");
        mixThread = new Thread(() -> runMixLoop(ep, codec, alive), "aura-aud-mix");
        rxThread.start();
        mixThread.start();
    }

    private void runRxLoop(AuraClient.Endpoint ep, String codec, AtomicBoolean alive) {
        try {
            android.os.Process.setThreadPriority(android.os.Process.THREAD_PRIORITY_URGENT_AUDIO);
        } catch (Throwable ignored) {}
        while (running.get() && alive.get() && targetEp == ep) {
            boolean triedUdp = false;
            try {
                JSONObject join = AuraClient.joinAudioSession(prefs, ep, "listener", codec);
                long sid = join.optLong("session_id", 0L);
                int uport = join.optInt("udp_port", 0);
                int targetMs = join.optInt("target_ms", sBaseTargetMs);
                if (targetMs >= MIN_TARGET_MS && targetMs <= MAX_TARGET_MS) sBaseTargetMs = targetMs;
                if (sid > 0L && uport > 0) {
                    activeSessionId = sid;
                    triedUdp = true;
                    activeTransport = "udp";
                    boolean okUdp = runUdpSession(ep, sid, uport, codec, alive);
                    activeSessionId = 0L;
                    AuraClient.leaveAudioSession(prefs, ep, sid);
                    if (okUdp || !running.get() || !alive.get()) continue;
                }
            } catch (Throwable ignored) {}

            if (!running.get() || !alive.get() || targetEp != ep) break;
            // UDP 不可达（如防火墙拦截），自动无缝降级到 TCP 流，依然共用同一 32 槽抖动缓冲
            activeTransport = "tcp";
            runTcpFallback(ep, codec, alive);
            if (!running.get() || !alive.get() || targetEp != ep) break;
            try { Thread.sleep(triedUdp ? 900L : 1400L); } catch (InterruptedException e) { break; }
        }
    }

    private boolean runUdpSession(AuraClient.Endpoint ep, long sid, int udpPort, String codec, AtomicBoolean alive) {
        DatagramSocket sock = null;
        try {
            sock = new DatagramSocket();
            AuraClient.bindSocketToWifiIfVpn(this, sock, ep.host);
            try { sock.setReceiveBufferSize(1024 * 1024); } catch (Throwable ignored) {}
            sock.setSoTimeout(200);
            activeUdp = sock;
            InetAddress hostAddr = InetAddress.getByName(ep.host);

            byte[] txBuf = new byte[192];
            byte[] rxBuf = new byte[AudioCodec.UDP_HEADER_BYTES + AudioCodec.PCM_F32_FRAME_BYTES + 128];
            byte[] nonce = new byte[12];
            float[] floatBuf = new float[AudioCodec.FRAME_I16_COUNT];
            float[] fecFloatBuf = new float[AudioCodec.FRAME_I16_COUNT];
            float[] silentBuf = new float[AudioCodec.FRAME_I16_COUNT];
            short[] adpcmScratch = new short[AudioCodec.FRAME_I16_COUNT];
            AudioCodec.UdpHeader hdr = new AudioCodec.UdpHeader();
            SecretKeySpec sk = new SecretKeySpec(AuraCrypto.deriveKey(ep.token), "AES");
            Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");

            long startMs = SystemClock.elapsedRealtime();
            long startNs = SystemClock.elapsedRealtimeNanos();
            long lastHello = 0L, lastStats = 0L, lastPkt = startMs;
            int pingSeq = 1;
            FecDecoder fecDec = new FecDecoder();
            ClockSyncEstimator clockSync = new ClockSyncEstimator();
            int[] fecOutMeta = new int[2];
            boolean gotAny = false;
            int codecInt = AudioCodec.codecIdFromName(codec);

            while (running.get() && alive.get() && targetEp == ep) {
                long now = SystemClock.elapsedRealtime();
                if (!gotAny && now - startMs > 1200L) return false;
                if (gotAny && now - lastPkt > 5000L) return true;

                if (!gotAny && now - lastHello >= 220L) {
                    lastHello = now;
                    int hl = AudioCodec.packUdpHeader(AudioCodec.PTYPE_HELLO, 0, codecInt, 0, 0, sid, 0, 0, txBuf);
                    sock.send(new DatagramPacket(txBuf, hl, hostAddr, udpPort));
                } else if (gotAny && now - lastStats >= 1000L) {
                    lastStats = now;
                    int bufMs; float jMs;
                    synchronized (ringLock) { bufMs = bufferedSlotsLocked() * 10; jMs = jitterUs / 1000f; }
                    JSONObject js = new JSONObject();
                    try {
                        js.put("rtt_ms", rttMs);
                        js.put("buf_ms", bufMs);
                        js.put("jitter_ms", jMs);
                        js.put("loss", lostCount);
                    } catch (Throwable ignored) {}
                    byte[] jb = js.toString().getBytes(StandardCharsets.UTF_8);
                    int sl = AudioCodec.packUdpHeader(AudioCodec.PTYPE_STATS, 0, codecInt, 0, pingSeq, sid, 0, jb.length, txBuf);
                    System.arraycopy(jb, 0, txBuf, sl, jb.length);
                    sock.send(new DatagramPacket(txBuf, sl + jb.length, hostAddr, udpPort));

                    int ps = pingSeq++;
                    long t0Us = (SystemClock.elapsedRealtimeNanos() - startNs) / 1000L;
                    byte[] pp = AudioCodec.packPingPayload(t0Us, bufMs, 0);
                    int pl = AudioCodec.packUdpHeader(AudioCodec.PTYPE_PING, 0, codecInt, 0, ps, sid, 0, pp.length, txBuf);
                    System.arraycopy(pp, 0, txBuf, pl, pp.length);
                    sock.send(new DatagramPacket(txBuf, pl + pp.length, hostAddr, udpPort));
                }

                DatagramPacket dp = new DatagramPacket(rxBuf, rxBuf.length);
                try {
                    sock.receive(dp);
                } catch (SocketTimeoutException te) {
                    continue;
                }
                int len = dp.getLength();
                bytesInWindow += len;
                if (!AudioCodec.unpackUdpHeader(rxBuf, len, hdr)) continue;
                if (hdr.sessionId != sid) continue;
                lastPkt = SystemClock.elapsedRealtime();

                if (hdr.ptype == AudioCodec.PTYPE_PONG) {
                    gotAny = true;
                    long t2Us = (SystemClock.elapsedRealtimeNanos() - startNs) / 1000L;
                    AudioCodec.PongPayload pong = AudioCodec.unpackPongPayload(rxBuf, AudioCodec.UDP_HEADER_BYTES, hdr.payloadLen);
                    if (pong != null) {
                        clockSync.record(pong.echoT0Us, pong.t1HostUs, t2Us);
                        rttMs = clockSync.rttMs();
                        clockSynced = clockSync.synced();
                        if (clockSynced && pong.groupTargetMs >= MIN_TARGET_MS && pong.groupTargetMs <= MAX_TARGET_MS) {
                            sBaseTargetMs = pong.groupTargetMs;
                        }
                    }
                } else if (hdr.ptype == AudioCodec.PTYPE_AUDIO) {
                    gotAny = true;
                    if (hdr.targetMs >= MIN_TARGET_MS && hdr.targetMs <= MAX_TARGET_MS) sBaseTargetMs = hdr.targetMs;
                    if ((hdr.flags & AudioCodec.FLAG_SILENT) != 0) {
                        pushRing(hdr.seq, silentBuf);
                        continue;
                    }
                    byte[] plain;
                    int pOff = AudioCodec.UDP_HEADER_BYTES;
                    int pLen = hdr.payloadLen;
                    if ((hdr.flags & AudioCodec.FLAG_ENCRYPTED) != 0) {
                        AudioCodec.writeUdpNonce(hdr.seq, hdr.sessionId, nonce);
                        cipher.init(Cipher.DECRYPT_MODE, sk, new GCMParameterSpec(128, nonce));
                        cipher.updateAAD(rxBuf, 0, AudioCodec.UDP_HEADER_BYTES);
                        plain = cipher.doFinal(rxBuf, pOff, pLen);
                        pOff = 0; pLen = plain.length;
                    } else {
                        plain = rxBuf;
                    }
                    byte[] recBytes = fecDec.onData(hdr.seq, hdr.codec, plain, pOff, pLen, fecOutMeta);
                    if (recBytes != null) {
                        fecRecovered = fecDec.recoveredCount;
                        boolean rOk = (fecOutMeta[1] == AudioCodec.CODEC_PCM_F32)
                                ? AudioCodec.decodePcmF32ToFloat(recBytes, 0, recBytes.length, fecFloatBuf)
                                : ((fecOutMeta[1] == AudioCodec.CODEC_PCM)
                                        ? AudioCodec.decodePcm16ToFloat(recBytes, 0, recBytes.length, fecFloatBuf)
                                        : AudioCodec.decodeAdpcmToFloat(recBytes, 0, recBytes.length, adpcmScratch, fecFloatBuf));
                        if (rOk) pushRing(fecOutMeta[0], fecFloatBuf);
                    }
                    boolean ok = (hdr.codec == AudioCodec.CODEC_PCM_F32)
                            ? AudioCodec.decodePcmF32ToFloat(plain, pOff, pLen, floatBuf)
                            : ((hdr.codec == AudioCodec.CODEC_PCM)
                                    ? AudioCodec.decodePcm16ToFloat(plain, pOff, pLen, floatBuf)
                                    : AudioCodec.decodeAdpcmToFloat(plain, pOff, pLen, adpcmScratch, floatBuf));
                    if (ok) pushRing(hdr.seq, floatBuf);
                } else if (hdr.ptype == AudioCodec.PTYPE_FEC) {
                    byte[] plain;
                    int pOff = AudioCodec.UDP_HEADER_BYTES;
                    int pLen = hdr.payloadLen;
                    if ((hdr.flags & AudioCodec.FLAG_ENCRYPTED) != 0) {
                        AudioCodec.writeUdpNonce(hdr.seq ^ 0x8000_0000, hdr.sessionId, nonce);
                        cipher.init(Cipher.DECRYPT_MODE, sk, new GCMParameterSpec(128, nonce));
                        cipher.updateAAD(rxBuf, 0, AudioCodec.UDP_HEADER_BYTES);
                        plain = cipher.doFinal(rxBuf, pOff, pLen);
                        pOff = 0; pLen = plain.length;
                    } else {
                        plain = rxBuf;
                    }
                    byte[] recBytes = fecDec.onFec(hdr.seq, hdr.codec, plain, pOff, pLen, fecOutMeta);
                    if (recBytes != null) {
                        fecRecovered = fecDec.recoveredCount;
                        boolean rOk = (fecOutMeta[1] == AudioCodec.CODEC_PCM_F32)
                                ? AudioCodec.decodePcmF32ToFloat(recBytes, 0, recBytes.length, floatBuf)
                                : ((fecOutMeta[1] == AudioCodec.CODEC_PCM)
                                        ? AudioCodec.decodePcm16ToFloat(recBytes, 0, recBytes.length, floatBuf)
                                        : AudioCodec.decodeAdpcmToFloat(recBytes, 0, recBytes.length, adpcmScratch, floatBuf));
                        if (rOk) pushRing(fecOutMeta[0], floatBuf);
                    }
                } else if (hdr.ptype == AudioCodec.PTYPE_CTRL) {
                    gotAny = true;
                    try {
                        String jstr = new String(rxBuf, AudioCodec.UDP_HEADER_BYTES, hdr.payloadLen, StandardCharsets.UTF_8);
                        JSONObject ctrl = new JSONObject(jstr);
                        final boolean hasGain = ctrl.has("gain_pct");
                        final boolean hasMuted = ctrl.has("muted");
                        final boolean hasOff = ctrl.has("offset_ms");
                        final boolean hasRole = ctrl.has("role");
                        final boolean hasEq = ctrl.has("eq_preset");
                        if (hasGain) sGainPct = Math.max(0, Math.min(150, ctrl.optInt("gain_pct", sGainPct)));
                        if (hasMuted) sMuted = ctrl.optBoolean("muted", sMuted);
                        if (hasOff) sLocalOffsetMs = Math.max(-200, Math.min(500, ctrl.optInt("offset_ms", sLocalOffsetMs)));
                        if (hasRole) sChannelRole = Math.max(0, Math.min(SoundProcessor.ROLE_MAX, ctrl.optInt("role", sChannelRole)));
                        if (hasEq) sEqPreset = Math.max(0, Math.min(5, ctrl.optInt("eq_preset", sEqPreset)));
                        final int pg = sGainPct, po = sLocalOffsetMs, pr = sChannelRole, pe = sEqPreset;
                        final boolean pm = sMuted;
                        // 立即在内存中生效，磁盘 SharedPreferences 与广播移至后台线程，绝不阻塞 UDP 音频 RX 线程
                        new Thread(() -> {
                            try {
                                if (hasGain) prefs.setDeviceAudioVolume("local", pg);
                                if (hasMuted) prefs.setDeviceAudioMuted("local", pm);
                                if (hasOff) prefs.setAudioLocalOffsetMs(po);
                                if (hasRole) prefs.setAudioChannelRole(pr);
                                if (hasEq) prefs.setAudioEqPreset(pe);
                                saveActiveOutputProfile();
                                sendBroadcast(new Intent(ACTION_AUDIO_STATE).setPackage(getPackageName()));
                            } catch (Throwable ignored) {}
                        }, "aura-ctrl-persist").start();
                    } catch (Throwable ignored) {}
                } else if (hdr.ptype == AudioCodec.PTYPE_BYE) {
                    // PC 主动停止/切换广播者：立即干净退出，绝不无限重连打架
                    AudioDiagLog.log("RX", "server_bye -> stop");
                    running.set(false);
                    new Thread(() -> {
                        try {
                            shutdown();
                            stopSelf();
                        } catch (Throwable ignored) {}
                    }, "aura-rx-bye").start();
                    return true;
                }
            }

            if (gotAny) {
                int bl = AudioCodec.packUdpHeader(AudioCodec.PTYPE_BYE, 0, codecInt, 0, 0, sid, 0, 0, txBuf);
                sock.send(new DatagramPacket(txBuf, bl, hostAddr, udpPort));
            }
            return gotAny;
        } catch (Throwable e) {
            return false;
        } finally {
            activeUdp = null;
            if (sock != null) sock.close();
        }
    }

    private void runTcpFallback(AuraClient.Endpoint ep, String codec, AtomicBoolean alive) {
        HttpURLConnection conn = null;
        try {
            conn = AuraClient.openAudioStream(ep, codec, false);
            activeTcp = conn;
            if (conn.getResponseCode() != 200) return;
            String enc = conn.getHeaderField("X-Aura-Enc");
            String nonceB64 = conn.getHeaderField("X-Aura-Nonce");
            boolean isEnc = AuraCrypto.ENC_CHUNKED.equals(enc) && nonceB64 != null && !nonceB64.isEmpty();
            byte[] baseNonce = isEnc ? AuraCrypto.decodeB64(nonceB64) : null;
            SecretKeySpec sk = isEnc ? new SecretKeySpec(AuraCrypto.deriveKey(ep.token), "AES") : null;
            Cipher cipher = isEnc ? Cipher.getInstance("AES/GCM/NoPadding") : null;
            DataInputStream din = new DataInputStream(conn.getInputStream());
            AudioCodec.FrameHeader hdr = new AudioCodec.FrameHeader();
            float[] floatBuf = new float[AudioCodec.FRAME_I16_COUNT];
            float[] fecFloatBuf = new float[AudioCodec.FRAME_I16_COUNT];
            float[] silentBuf = new float[AudioCodec.FRAME_I16_COUNT];
            short[] adpcmScratch = new short[AudioCodec.FRAME_I16_COUNT];
            long idx = 0L;

            while (running.get() && alive.get() && targetEp == ep) {
                int cLen;
                try { cLen = din.readInt(); } catch (EOFException eof) { break; }
                if (cLen <= 0 || cLen > AudioCodec.PCM_F32_FRAME_BYTES + 256) break;
                byte[] raw = new byte[cLen];
                din.readFully(raw);
                bytesInWindow += cLen + 4;
                byte[] plain;
                if (isEnc) {
                    byte[] nonce = AuraCrypto.chunkNonce(baseNonce, idx);
                    byte[] aad = new byte[TCP_AAD_PREFIX.length + 8];
                    System.arraycopy(TCP_AAD_PREFIX, 0, aad, 0, TCP_AAD_PREFIX.length);
                    for (int k = 0; k < 8; k++) aad[TCP_AAD_PREFIX.length + k] = (byte) ((idx >>> (56 - k * 8)) & 0xFF);
                    cipher.init(Cipher.DECRYPT_MODE, sk, new GCMParameterSpec(128, nonce));
                    cipher.updateAAD(aad);
                    plain = cipher.doFinal(raw);
                    idx++;
                } else {
                    plain = raw;
                }
                if (plain.length <= 1 || !AudioCodec.unpackHeader(plain, plain.length, hdr)) continue;
                if ((hdr.flags & AudioCodec.FLAG_SILENT) != 0) pushRing(hdr.seq, silentBuf);
                else if (hdr.codec == AudioCodec.CODEC_PCM_F32) {
                    if (AudioCodec.decodePcmF32ToFloat(plain, AudioCodec.HEADER_BYTES, plain.length - AudioCodec.HEADER_BYTES, floatBuf)) pushRing(hdr.seq, floatBuf);
                } else if (hdr.codec == AudioCodec.CODEC_PCM) {
                    if (AudioCodec.decodePcm16ToFloat(plain, AudioCodec.HEADER_BYTES, plain.length - AudioCodec.HEADER_BYTES, floatBuf)) pushRing(hdr.seq, floatBuf);
                } else if (AudioCodec.decodeAdpcmToFloat(plain, AudioCodec.HEADER_BYTES, plain.length - AudioCodec.HEADER_BYTES, adpcmScratch, floatBuf)) {
                    pushRing(hdr.seq, floatBuf);
                }
            }
        } catch (Throwable ignored) {
        } finally {
            activeTcp = null;
            if (conn != null) conn.disconnect();
        }
    }

    private void runMixLoop(AuraClient.Endpoint ep, String codec, AtomicBoolean alive) {
        try {
            android.os.Process.setThreadPriority(android.os.Process.THREAD_PRIORITY_URGENT_AUDIO);
        } catch (Throwable ignored) {}
        AudioTrack track = null;
        try {
            track = createAudioTrack();
            if (track == null || track.getState() != AudioTrack.STATE_INITIALIZED) {
                publishState(new LiveState(false, false, ep.key, ep.name, codec, activeTransport, 0f, 0, sBaseTargetMs, 0, 0, false, "初始化音频输出失败"));
                shutdown(); stopSelf(); return;
            }
            // 懒启动 AudioTrack：收到第一帧真实音频后再预填 20ms 静音并 play；支持原生 ENCODING_PCM_FLOAT 零量化直通 + 逐样本平滑增益斜坡
            float[] leadFloat = new float[AudioCodec.FRAME_I16_COUNT * 2];
            short[] leadShort = new short[AudioCodec.FRAME_I16_COUNT * 2];
            boolean trackPlaying = false;
            long totalFramesWritten = 0L;
            int idleTicks = 0;
            float[] mixFloat = new float[AudioCodec.FRAME_I16_COUNT];
            float[] driftFloat = new float[AudioCodec.FRAME_I16_COUNT + 8];
            short[] mixShort = new short[AudioCodec.FRAME_I16_COUNT + 8];
            DriftCompensator driftComp = new DriftCompensator();
            SoundProcessor soundFx = new SoundProcessor();
            float dcPrevXL = 0f, dcPrevYL = 0f, dcPrevXR = 0f, dcPrevYR = 0f;
            float mixAgc = 1.0f;
            int ditherRng = 0x9E37_79B9;
            float curGain = sMuted ? 0f : (sGainPct / 100f);
            long nextPullNs = 0L;
            long statAt = SystemClock.elapsedRealtime();
            int playedSec = 0;
            int emptyWaits = 0;
            long writeMaxMs = 0L;
            long prevLost = lostCount;
            int prevUnderrun = Build.VERSION.SDK_INT >= 24 ? track.getUnderrunCount() : 0;
            AudioDiagLog.log("RX", "start peer=" + ep.name + " codec=" + codec + " pcm16_track=true target=" + sBaseTargetMs + "ms");

            while (running.get() && alive.get() && targetEp == ep) {
                if (wantReopenTrack.compareAndSet(true, false)) {
                    try { track.stop(); } catch (Throwable ignored) {}
                    try { track.release(); } catch (Throwable ignored) {}
                    track = createAudioTrack();
                    if (track == null || track.getState() != AudioTrack.STATE_INITIALIZED) {
                        publishState(new LiveState(false, false, ep.key, ep.name, codec, activeTransport, 0f, 0, sBaseTargetMs, 0, 0, false, "重开音频输出失败"));
                        shutdown(); stopSelf(); return;
                    }
                    totalFramesWritten = 0L;
                    trackPlaying = false;
                    nextPullNs = 0L;
                    dcPrevXL = dcPrevYL = dcPrevXR = dcPrevYR = 0f;
                    mixAgc = 1.0f;
                    driftComp.reset();
                }
                long nowNs = SystemClock.elapsedRealtimeNanos();
                int curBufSlots;
                synchronized (ringLock) { curBufSlots = bufferedSlotsLocked(); }
                // 严格 10.0ms 墙钟排程（AudioMixing AudioRecv.mixLoop）：杜绝 Math.max(..., nowNs) 导致消费漂慢、周期性裁帧爆音
                if (trackPlaying && nextPullNs > 0L && nowNs < nextPullNs) {
                    long remainMs = (nextPullNs - nowNs) / 1_000_000L;
                    try { Thread.sleep(Math.max(1L, Math.min(3L, remainMs))); } catch (InterruptedException e) { break; }
                    continue;
                }
                if (trackPlaying && nextPullNs > 0L && (nowNs - nextPullNs) > 100_000_000L) {
                    nextPullNs = nowNs;
                }
                long now = SystemClock.elapsedRealtime();
                if (popRing(mixFloat)) {
                    idleTicks = 0;
                    playedSec++;
                    // 逐样本平滑增益斜坡 + 软膝限幅（零咔哒声、零重开设备）
                    float targetGain = sMuted ? 0f : (sGainPct / 100f);
                    if (Math.abs(curGain - 1f) > 1e-4f || Math.abs(targetGain - 1f) > 1e-4f) {
                        int frames = AudioCodec.FRAME_SAMPLES;
                        float step = (targetGain - curGain) / frames;
                        boolean softLimit = targetGain > 1f || curGain > 1f;
                        for (int i = 0; i < frames; i++) {
                            float g = curGain + step * i;
                            for (int ch = 0; ch < 2; ch++) {
                                int idx = i * 2 + ch;
                                float v = mixFloat[idx] * g;
                                if (softLimit) {
                                    float a = Math.abs(v);
                                    if (a > 0.95f) {
                                        float over = (a - 0.95f) / 0.045f;
                                        float shaped = 0.95f + 0.045f * (over / (1f + over));
                                        v = v >= 0f ? shaped : -shaped;
                                    }
                                }
                                if (v > 1f) v = 1f;
                                else if (v < -1f) v = -1f;
                                mixFloat[idx] = v;
                            }
                        }
                        curGain = targetGain;
                    }
                    soundFx.processStereoFrame(mixFloat, sChannelRole, sEqPreset);
                    {
                        float peakFrame = 0f, lp = 0f, bassAcc = 0f;
                        int nf = AudioCodec.FRAME_SAMPLES;
                        for (int i = 0; i < nf; i++) {
                            float l = mixFloat[i * 2], rr = mixFloat[i * 2 + 1];
                            float al = Math.abs(l), ar = Math.abs(rr);
                            if (al > peakFrame) peakFrame = al;
                            if (ar > peakFrame) peakFrame = ar;
                            float m = (l + rr) * 0.5f;
                            lp += 0.0205f * (m - lp);
                            bassAcc += lp * lp;
                        }
                        sLivePeak = Math.min(1f, peakFrame);
                        sLiveBass = Math.min(1f, (float) Math.sqrt(bassAcc / nf) * 2.4f);
                    }
                    float effNowMs;
                    synchronized (ringLock) { effNowMs = effectiveTargetMs(); }
                    float trackQueuedMs = 0f;
                    if (trackPlaying) {
                        long head = track.getPlaybackHeadPosition() & 0xFFFFFFFFL;
                        long queuedFrames = Math.max(0L, totalFramesWritten - head);
                        trackQueuedMs = queuedFrames / 48.0f;
                        if (trackQueuedMs > effNowMs + 75f) {
                            AudioDiagLog.log("RX", String.format(java.util.Locale.US, "flush_backlog=%.1fms eff=%.0fms", trackQueuedMs, effNowMs));
                            try { track.pause(); track.flush(); } catch (Throwable ignored) {}
                            totalFramesWritten = 0L;
                            trackPlaying = false;
                            nextPullNs = 0L;
                            dcPrevXL = dcPrevYL = dcPrevXR = dcPrevYR = 0f;
                            mixAgc = 1.0f;
                            driftComp.reset();
                            synchronized (ringLock) {
                                fadeFromL = lastL; fadeFromR = lastR; needCrossfade = true;
                            }
                        }
                    }
                    // AudioMixing rtpaudio.py v2.54.16：仅传入抖动缓冲深度（不叠加 HAL 排队偏置），避免常驻变调插值
                    driftComp.updateErrorMs(curBufSlots * 10f, effNowMs);
                    int outFloats = driftComp.processFrame(mixFloat, driftFloat);
                    // AudioMixing 输出级：15Hz 一阶隔直高通（零低频滚降）+ 块级快压慢放 AGC (0.98) + 0.95 tanh 软限幅 + TPDF 抖动
                    final float dcAlpha = 0.998037f;
                    float maxAbs = 0f;
                    for (int i = 0; i + 1 < outFloats; i += 2) {
                        float xl = driftFloat[i];
                        float yl = dcAlpha * (dcPrevYL + xl - dcPrevXL);
                        dcPrevXL = xl; dcPrevYL = yl;
                        driftFloat[i] = yl;
                        float xr = driftFloat[i + 1];
                        float yr = dcAlpha * (dcPrevYR + xr - dcPrevXR);
                        dcPrevXR = xr; dcPrevYR = yr;
                        driftFloat[i + 1] = yr;
                        float al = Math.abs(yl), ar = Math.abs(yr);
                        if (al > maxAbs) maxAbs = al;
                        if (ar > maxAbs) maxAbs = ar;
                    }
                    float agcTarget = maxAbs > 0.98f ? (0.98f / maxAbs) : 1.0f;
                    if (agcTarget < mixAgc) mixAgc = Math.max(agcTarget, mixAgc * 0.5f);
                    else if (mixAgc < agcTarget) mixAgc = Math.min(agcTarget, mixAgc + 0.03f);
                    for (int i = 0; i < outFloats; i++) {
                        float x = driftFloat[i] * mixAgc;
                        if (x > 0.95f) x = 0.95f + 0.05f * (float) Math.tanh((x - 0.95f) / 0.05f);
                        else if (x < -0.95f) x = -(0.95f + 0.05f * (float) Math.tanh((-x - 0.95f) / 0.05f));
                        if (Math.abs(x) < 1e-7f) {
                            mixShort[i] = 0;
                        } else {
                            ditherRng ^= (ditherRng << 13); ditherRng ^= (ditherRng >>> 17); ditherRng ^= (ditherRng << 5);
                            float u1 = (ditherRng >>> 8) * (1f / 16777216f);
                            ditherRng ^= (ditherRng << 13); ditherRng ^= (ditherRng >>> 17); ditherRng ^= (ditherRng << 5);
                            float u2 = (ditherRng >>> 8) * (1f / 16777216f);
                            int q = Math.round(Math.max(-1f, Math.min(1f, x)) * 32767f + (u1 - u2));
                            mixShort[i] = (short) Math.max(-32768, Math.min(32767, q));
                        }
                    }
                    if (!trackPlaying) {
                        track.write(leadShort, 0, leadShort.length);
                        totalFramesWritten = leadShort.length / 2L;
                        track.play();
                        trackPlaying = true;
                        nextPullNs = SystemClock.elapsedRealtimeNanos() + 10_000_000L;
                    } else {
                        nextPullNs += 10_000_000L;
                    }
                    long wt0 = SystemClock.elapsedRealtime();
                    int w = Build.VERSION.SDK_INT >= 23
                            ? track.write(mixShort, 0, outFloats, AudioTrack.WRITE_BLOCKING)
                            : track.write(mixShort, 0, outFloats);
                    if (w > 0) totalFramesWritten += (w / 2L);
                    long wtMs = SystemClock.elapsedRealtime() - wt0;
                    if (wtMs > writeMaxMs) writeMaxMs = wtMs;
                    if (wtMs > 20L) {
                        AudioDiagLog.log("RX", "slow_write=" + wtMs + "ms tr=" + activeTransport);
                    }
                    if (w < 0) {
                        AudioDiagLog.log("RX", "track_write_err=" + w + " recreating");
                        try { track.stop(); } catch (Throwable ignored) {}
                        try { track.release(); } catch (Throwable ignored) {}
                        track = createAudioTrack();
                        totalFramesWritten = 0L;
                        trackPlaying = false;
                        nextPullNs = 0L;
                        dcPrevXL = dcPrevYL = dcPrevXR = dcPrevYR = 0f;
                        mixAgc = 1.0f;
                    }
                } else {
                    emptyWaits++;
                    idleTicks++;
                    if (idleTicks == 80 && trackPlaying) {
                        try { track.pause(); track.flush(); } catch (Throwable ignored) {}
                        totalFramesWritten = 0L;
                        trackPlaying = false;
                        nextPullNs = 0L;
                        dcPrevXL = dcPrevYL = dcPrevXR = dcPrevYR = 0f;
                        mixAgc = 1.0f;
                        driftComp.reset();
                    }
                    try { Thread.sleep(3L); } catch (InterruptedException e) { break; }
                }

                if (now - statAt >= 1000L) {
                    int kbps = (int) ((bytesInWindow * 8L) / Math.max(1L, now - statAt));
                    bytesInWindow = 0L;
                    statAt = now;
                    int bufMs; int effMs; float jMs;
                    synchronized (ringLock) { bufMs = bufferedSlotsLocked() * 10; effMs = effectiveTargetMs(); jMs = jitterUs / 1000f; }
                    int und = Build.VERSION.SDK_INT >= 24 ? track.getUnderrunCount() : 0;
                    int dUnd = und - prevUnderrun; prevUnderrun = und;
                    long dLost = lostCount - prevLost; prevLost = lostCount;
                    AudioDiagLog.log("RX", String.format(java.util.Locale.US,
                            "tr=%s played=%d ring=%dms eff=%dms jit=%.1fms rtt=%.1fms lost=%d(+%d) und=%d(+%d) wmax=%dms empty=%d %dkbps",
                            activeTransport, playedSec, bufMs, effMs, jMs, rttMs, lostCount, dLost, und, dUnd, writeMaxMs, emptyWaits, kbps));
                    playedSec = 0;
                    emptyWaits = 0;
                    writeMaxMs = 0L;

                    boolean connOk = hasSeq && (now - lastPktMs < 2000L);
                    String tr = activeTransport.toUpperCase();
                    String txt = connOk
                            ? String.format(java.util.Locale.US, "%s · 缓冲 %dms · RTT %.1fms · %d kbps", tr, bufMs, rttMs, kbps)
                            : "重连音频通道…";
                    publishState(new LiveState(true, connOk, ep.key, ep.name, codec, activeTransport, rttMs, bufMs, effMs, lostCount, kbps, sourceMuted, fecRecovered, clockSynced, sActiveOutputName, txt));
                    syncRemoteMediaFromLatest();
                    pollRemoteMediaIfStale();
                    pushMediaSessionAndNotif(ep.name + " · " + tr + " · " + bufMs + "ms");
                }
            }
        } finally {
            if (track != null) {
                try { track.stop(); } catch (Throwable ignored) {}
                try { track.release(); } catch (Throwable ignored) {}
            }
        }
    }

    private AudioTrack createAudioTrack() {
        AudioAttributes attrs = new AudioAttributes.Builder()
                .setUsage(AudioAttributes.USAGE_MEDIA)
                .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
                .build();
        boolean wantFast = prefs != null && prefs.isAudioFastTrack();
        // 对齐 haop2922-ai/AudioMixing：48kHz 立体声 ENCODING_PCM_16BIT，内部保持 32-bit 浮点混音与软限幅；
        // 默认使用 PERFORMANCE_MODE_NONE 进入普通媒体混音通道，完整保留 OPPO OReality / 杜比全景声 / Dirac 调音，避免发闷发平。
        try {
            int minBuf = AudioTrack.getMinBufferSize(AudioCodec.SAMPLE_RATE, AudioFormat.CHANNEL_OUT_STEREO, AudioFormat.ENCODING_PCM_16BIT);
            if (minBuf <= 0) minBuf = AudioCodec.PCM_FRAME_BYTES * 4;
            int bufBytes = Math.max(minBuf, AudioCodec.PCM_FRAME_BYTES * 4);
            AudioFormat fmt = new AudioFormat.Builder()
                    .setSampleRate(AudioCodec.SAMPLE_RATE)
                    .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                    .setChannelMask(AudioFormat.CHANNEL_OUT_STEREO)
                    .build();
            AudioTrack.Builder b = new AudioTrack.Builder()
                    .setAudioAttributes(attrs)
                    .setAudioFormat(fmt)
                    .setBufferSizeInBytes(bufBytes)
                    .setTransferMode(AudioTrack.MODE_STREAM);
            if (Build.VERSION.SDK_INT >= 26) {
                b.setPerformanceMode(wantFast
                        ? AudioTrack.PERFORMANCE_MODE_LOW_LATENCY
                        : AudioTrack.PERFORMANCE_MODE_NONE);
            }
            AudioTrack t = b.build();
            if (t.getState() == AudioTrack.STATE_INITIALIZED) {
                trackIsFloat = false;
                int capFrames = Build.VERSION.SDK_INT >= 23 ? t.getBufferCapacityInFrames() : 0;
                AudioDiagLog.log("RX", "track_open rate=" + AudioCodec.SAMPLE_RATE
                        + " ch=2 enc=16bit perfMode=" + (wantFast ? "FAST" : "NORMAL_HIFI")
                        + " bufBytes=" + bufBytes + " capFrames=" + capFrames
                        + " sessionId=" + t.getAudioSessionId());
                return t;
            }
            t.release();
        } catch (Throwable ignored) {}
        return null;
    }

    private void stopWorkers() {
        running.set(false);
        DatagramSocket u = activeUdp; activeUdp = null;
        if (u != null) { try { u.close(); } catch (Throwable ignored) {} }
        HttpURLConnection t = activeTcp; activeTcp = null;
        if (t != null) { try { new Thread(t::disconnect, "aura-aud-dc").start(); } catch (Throwable ignored) {} }
        long sid = activeSessionId; activeSessionId = 0L;
        AuraClient.Endpoint ep = targetEp;
        if (sid > 0L && ep != null) {
            new Thread(() -> AuraClient.leaveAudioSession(prefs, ep, sid), "aura-aud-lv").start();
        }
        if (rxThread != null) { rxThread.interrupt(); rxThread = null; }
        if (mixThread != null) { mixThread.interrupt(); mixThread = null; }
    }

    private void shutdown() {
        stopWorkers();
        targetEp = null;
        abandonMusicAudioFocus();
        try {
            if (mediaSession != null) {
                mediaSession.setPlaybackState(new PlaybackState.Builder()
                        .setState(PlaybackState.STATE_STOPPED, 0L, 0f, SystemClock.elapsedRealtime())
                        .build());
                mediaSession.setActive(false);
            }
        } catch (Throwable ignored) {}
        lastPushedMetaSig = "";
        lastPushedNotifSig = "";
        lastPushedPbState = -1;
        mediaCoverBmp = null;
        mediaCoverHash = "";
        mediaLyricInfoJson = "";
        mediaLyricHash = "";
        mediaLyricLine = "";
        try {
            NotificationManager nm = (NotificationManager) getSystemService(NOTIFICATION_SERVICE);
            if (nm != null) nm.cancel(NOTIF_ID);
        } catch (Throwable ignored) {}
        releaseLocks();
        publishState(new LiveState(false, false, "", "", activeCodec, "udp", 0f, 0, sBaseTargetMs, 0, 0, false, "待机"));
    }

    private void acquireLocks() {
        try {
            if (wakeLock == null) {
                PowerManager pm = (PowerManager) getSystemService(POWER_SERVICE);
                if (pm != null) {
                    wakeLock = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "auraisle:audio_sync");
                    wakeLock.setReferenceCounted(false);
                }
            }
            if (wakeLock != null && !wakeLock.isHeld()) wakeLock.acquire(4 * 60 * 60 * 1000L);
        } catch (Throwable ignored) {}
        try {
            if (wifiLock == null) {
                WifiManager wm = (WifiManager) getApplicationContext().getSystemService(WIFI_SERVICE);
                if (wm != null) {
                    int mode = Build.VERSION.SDK_INT >= 29 ? WifiManager.WIFI_MODE_FULL_LOW_LATENCY : WifiManager.WIFI_MODE_FULL_HIGH_PERF;
                    wifiLock = wm.createWifiLock(mode, "auraisle:audio_wifi");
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
                NotificationChannel ch = new NotificationChannel(CHANNEL_ID, "多设备音频同步与媒体", NotificationManager.IMPORTANCE_DEFAULT);
                ch.setSound(null, null);
                ch.enableVibration(false);
                ch.setShowBadge(false);
                ch.setLockscreenVisibility(Notification.VISIBILITY_PUBLIC);
                nm.createNotificationChannel(ch);
            }
        }
    }

    private Notification buildNotification(String text) {
        Class<?> openCls = !mediaTitle.isEmpty() ? MusicPlayerActivity.class : MainActivity.class;
        PendingIntent openPi = PendingIntent.getActivity(this, 10,
                new Intent(this, openCls).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
                PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
        PendingIntent prevPi = PendingIntent.getService(this, 12, new Intent(this, AudioSyncService.class).setAction(ACTION_MEDIA_PREV),
                PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
        PendingIntent ppPi = PendingIntent.getService(this, 13, new Intent(this, AudioSyncService.class).setAction(ACTION_MEDIA_PLAY_PAUSE),
                PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
        PendingIntent nextPi = PendingIntent.getService(this, 14, new Intent(this, AudioSyncService.class).setAction(ACTION_MEDIA_NEXT),
                PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
        PendingIntent stopPi = PendingIntent.getService(this, 11, new Intent(this, AudioSyncService.class).setAction(ACTION_STOP),
                PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
        String title = !mediaTitle.isEmpty() ? mediaTitle : "灵屿音频同步";
        String contentText = !mediaLyricLine.isEmpty()
                ? mediaLyricLine
                : (!mediaArtist.isEmpty()
                        ? mediaArtist
                        : (text != null && !text.isEmpty() ? text : "局域网无损音频同步"));
        String subText = !mediaArtist.isEmpty()
                ? mediaArtist
                : (targetEp != null ? targetEp.name : "灵屿互联");
        Notification.Builder nb = Build.VERSION.SDK_INT >= 26 ? new Notification.Builder(this, CHANNEL_ID) : new Notification.Builder(this);
        nb.setSmallIcon(R.drawable.ic_notif_island)
                .setContentTitle(title)
                .setContentText(contentText)
                .setSubText(subText)
                .setContentIntent(openPi)
                .setCategory(Notification.CATEGORY_TRANSPORT)
                .setVisibility(Notification.VISIBILITY_PUBLIC)
                .setColor(mediaAccentColor)
                .setShowWhen(false)
                .setOngoing(true)
                .setOnlyAlertOnce(true)
                .addAction(new Notification.Action.Builder(R.drawable.ic_prev, "上一首", prevPi).build())
                .addAction(new Notification.Action.Builder(mediaPlaying ? R.drawable.ic_pause : R.drawable.ic_play,
                        mediaPlaying ? "暂停" : "播放", ppPi).build())
                .addAction(new Notification.Action.Builder(R.drawable.ic_next, "下一首", nextPi).build())
                .addAction(new Notification.Action.Builder(R.drawable.ic_mute, "停止", stopPi).build());
        if (mediaCoverBmp != null) {
            nb.setLargeIcon(mediaCoverBmp);
            if (Build.VERSION.SDK_INT >= 26) nb.setColorized(true);
        }
        if (mediaSession != null) {
            Notification.MediaStyle style = new Notification.MediaStyle()
                    .setMediaSession(mediaSession.getSessionToken())
                    .setShowActionsInCompactView(0, 1, 2);
            nb.setStyle(style);
        }
        return nb.build();
    }

    private void updateNotification(String text) {
        try {
            NotificationManager nm = (NotificationManager) getSystemService(NOTIFICATION_SERVICE);
            if (nm != null) nm.notify(NOTIF_ID, buildNotification(text));
        } catch (Throwable ignored) {}
    }

    private void publishState(LiveState st) {
        sLive = st;
        try { sendBroadcast(new Intent(ACTION_AUDIO_STATE).setPackage(getPackageName())); } catch (Throwable ignored) {}
    }

    @Override public void onDestroy() {
        try {
            if (metaReceiver != null) {
                unregisterReceiver(metaReceiver);
                metaReceiver = null;
            }
        } catch (Throwable ignored) {}
        try {
            if (audioDevCb != null) {
                android.media.AudioManager am = (android.media.AudioManager) getSystemService(AUDIO_SERVICE);
                if (am != null) am.unregisterAudioDeviceCallback(audioDevCb);
                audioDevCb = null;
            }
        } catch (Throwable ignored) {}
        shutdown();
        try {
            if (mediaSession != null) {
                mediaSession.release();
                mediaSession = null;
            }
        } catch (Throwable ignored) {}
        super.onDestroy();
    }
    @Override public IBinder onBind(Intent intent) { return null; }
}
