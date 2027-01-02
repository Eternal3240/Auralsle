package com.auraisle.companion;

import android.content.Context;
import android.media.AudioRecord;
import android.os.Build;
import android.os.Process;
import android.os.SystemClock;

import org.json.JSONObject;

import java.io.OutputStream;
import java.net.DatagramPacket;
import java.net.DatagramSocket;
import java.net.InetAddress;
import java.net.Socket;
import java.nio.charset.StandardCharsets;
import java.util.List;
import java.util.concurrent.ArrayBlockingQueue;
import java.util.concurrent.CopyOnWriteArrayList;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicBoolean;

import javax.crypto.Cipher;
import javax.crypto.spec.GCMParameterSpec;
import javax.crypto.spec.SecretKeySpec;

/**
 * 复刻 `haop2922-ai/AudioMixing` 的 `SendFanout` + 双线程 `AudioSend` 架构：
 * - `aura-audio-cap`（`THREAD_PRIORITY_URGENT_AUDIO`）：非阻塞读取 10ms 立体声 PCM16 帧（480×2），
 *   写入有界队列（12 槽，满时丢最旧帧保低延迟，暂停内录绝不挂死）。
 * - `aura-audio-fanout`：100ms 超时自动发送 `FLAG_SILENT` 保活包；有帧时仅编码 **一次** IMA-ADPCM，
 *   以轻量直连 UDP（`PTYPE_UPLINK_AUDIO`, `FLAG_UPLINK`, 零逐包 AES-GCM 开销）并行扇出至全部目标电脑。
 * - 每台目标电脑独立持有 `TargetSlot`（独立 join/socket/Wi-Fi 绑定/重连退避），单台离线绝不拖垮其它设备。
 */
public final class SendFanout {

    public interface StatusListener {
        void onStatus(int connectedCount, int totalCount, int kbps, String summaryText);
    }

    private static final byte[] TCP_UPLINK_AAD_PREFIX = "audio-uplink".getBytes(StandardCharsets.UTF_8);

    private static final class TargetSlot {
        final AuraClient.Endpoint ep;
        volatile DatagramSocket sock;
        volatile InetAddress dst;
        volatile int udpPort;
        volatile long sessionId;
        // 独立 TCP 回退通道 + 有界非阻塞发送队列，避免单台慢设备拖垮其他 UDP 目标
        volatile Socket tcpSock;
        volatile OutputStream tcpOut;
        volatile byte[] tcpBaseNonce;
        volatile SecretKeySpec tcpKey;
        volatile long tcpChunkIdx;
        volatile ArrayBlockingQueue<byte[]> tcpQueue;
        volatile Thread tcpSendThread;
        volatile boolean tcpAlive;
        volatile boolean useTcp;
        volatile boolean ready;
        volatile boolean superseded;
        volatile long nextRetryMs;
        volatile boolean joining;
        volatile String lastErr = "";
        volatile String lastSentCoverHash = "";
        final byte[] byeBuf = new byte[AudioCodec.UDP_HEADER_BYTES];
        volatile Thread byeWatchThread;

        TargetSlot(AuraClient.Endpoint ep) {
            this.ep = ep;
        }

        void startTcpSender(final Prefs prefs) {
            final ArrayBlockingQueue<byte[]> q = new ArrayBlockingQueue<>(8);
            this.tcpQueue = q;
            this.tcpAlive = true;
            Thread th = new Thread(() -> {
                byte[] lenBuf = new byte[4];
                byte[] aad = new byte[TCP_UPLINK_AAD_PREFIX.length + 8];
                System.arraycopy(TCP_UPLINK_AAD_PREFIX, 0, aad, 0, TCP_UPLINK_AAD_PREFIX.length);
                Cipher cipher;
                try {
                    cipher = Cipher.getInstance("AES/GCM/NoPadding");
                } catch (Throwable e) {
                    lastErr = e.getMessage() == null ? "cipher init" : e.getMessage();
                    closeSocket(prefs, false);
                    nextRetryMs = SystemClock.elapsedRealtime() + 1800L;
                    return;
                }
                while (tcpAlive && ready && useTcp) {
                    byte[] frame;
                    try {
                        frame = q.poll(200L, TimeUnit.MILLISECONDS);
                    } catch (InterruptedException e) {
                        break;
                    }
                    if (frame == null) continue;
                    OutputStream os = tcpOut;
                    byte[] bn = tcpBaseNonce;
                    SecretKeySpec sk = tcpKey;
                    if (os == null || bn == null || sk == null) break;
                    try {
                        long idx = tcpChunkIdx++;
                        byte[] nonce = AuraCrypto.chunkNonce(bn, idx);
                        for (int k = 0; k < 8; k++) {
                            aad[TCP_UPLINK_AAD_PREFIX.length + k] = (byte) ((idx >>> (56 - k * 8)) & 0xFF);
                        }
                        cipher.init(Cipher.ENCRYPT_MODE, sk, new GCMParameterSpec(128, nonce));
                        cipher.updateAAD(aad);
                        byte[] ct = cipher.doFinal(frame);
                        int len = ct.length;
                        lenBuf[0] = (byte) ((len >>> 24) & 0xFF);
                        lenBuf[1] = (byte) ((len >>> 16) & 0xFF);
                        lenBuf[2] = (byte) ((len >>> 8) & 0xFF);
                        lenBuf[3] = (byte) (len & 0xFF);
                        os.write(lenBuf);
                        os.write(ct);
                    } catch (Throwable te) {
                        lastErr = te.getMessage() == null ? te.getClass().getSimpleName() : te.getMessage();
                        AudioDiagLog.log("TX", "tcp_send_err peer=" + ep.name + " err=" + lastErr);
                        closeSocket(prefs, false);
                        nextRetryMs = SystemClock.elapsedRealtime() + 1800L;
                        break;
                    }
                }
            }, "aura-fo-tcp-" + ep.name);
            this.tcpSendThread = th;
            th.start();
        }

        void enqueueTcpFrame(byte[] frameCopy) {
            ArrayBlockingQueue<byte[]> q = tcpQueue;
            if (q == null || !tcpAlive) return;
            while (!q.offer(frameCopy)) {
                q.poll();
            }
        }

        void closeSocket(Prefs prefs, boolean sendBye) {
            ready = false;
            lastSentCoverHash = "";
            tcpAlive = false;
            Thread bth = byeWatchThread;
            byeWatchThread = null;
            if (bth != null) bth.interrupt();
            Thread tth = tcpSendThread;
            tcpSendThread = null;
            if (tth != null) tth.interrupt();
            if (tcpQueue != null) {
                tcpQueue.clear();
                tcpQueue = null;
            }
            DatagramSocket s = sock;
            sock = null;
            long sid = sessionId;
            sessionId = 0L;
            InetAddress d = dst;
            int p = udpPort;
            Socket ts = tcpSock;
            tcpSock = null;
            OutputStream to = tcpOut;
            tcpOut = null;
            useTcp = false;
            if (to != null) {
                try {
                    if (sendBye) {
                        to.write(new byte[]{0, 0, 0, 0});
                        to.flush();
                    }
                } catch (Throwable ignored) {}
            }
            if (ts != null) {
                try { ts.close(); } catch (Throwable ignored) {}
            }
            if (s != null) {
                if (sendBye && d != null && p > 0 && sid > 0L) {
                    try {
                        int bl = AudioCodec.packUdpHeader(AudioCodec.PTYPE_BYE, 0,
                                AudioCodec.CODEC_ADPCM, 0, 0, sid, 0, 0, byeBuf);
                        s.send(new DatagramPacket(byeBuf, bl, d, p));
                    } catch (Throwable ignored) {}
                }
                try { s.close(); } catch (Throwable ignored) {}
            }
            if (sendBye && sid > 0L) {
                final long leaveSid = sid;
                new Thread(() -> AuraClient.leaveAudioSession(prefs, ep, leaveSid), "aura-fo-lv").start();
            }
        }
    }

    private final Context ctx;
    private final Prefs prefs;
    private final String mode;
    private final AudioRecord rec;
    private final boolean isFloatRecord;
    private final java.io.InputStream pcmStream;
    private final Runnable closeStreamCallback;
    private final StatusListener listener;

    private final AtomicBoolean running = new AtomicBoolean(false);
    // 队列 24 槽 < 帧池 32 槽，消除高负载下 capThread 覆写 netThread 正在编码缓冲区的 aliasing 隐患
    private final ArrayBlockingQueue<float[]> queue = new ArrayBlockingQueue<>(24);
    // 预分配复用浮点帧池，消除每 10ms 分配带来的 GC 抖动卡顿
    private final float[][] framePool = new float[32][AudioCodec.FRAME_I16_COUNT];
    private final CopyOnWriteArrayList<TargetSlot> slots = new CopyOnWriteArrayList<>();
    private volatile int activeCodec;
    private Thread capThread;
    private Thread netThread;
    private Thread mediaSyncThread;
    private volatile int capFpsSec = 0;
    private volatile long capMaxMsSec = 0L;

    public SendFanout(Context ctx, Prefs prefs, String mode, AudioRecord rec, boolean isFloatRecord,
                      List<AuraClient.Endpoint> targets, StatusListener listener) {
        this.ctx = ctx.getApplicationContext();
        this.prefs = prefs;
        this.mode = mode;
        this.rec = rec;
        this.isFloatRecord = isFloatRecord;
        this.pcmStream = null;
        this.closeStreamCallback = null;
        this.listener = listener;
        this.activeCodec = AudioCodec.codecIdFromName(prefs.getAudioCodec());
        for (AuraClient.Endpoint ep : targets) {
            if (ep != null && ep.hasConnection()) {
                slots.add(new TargetSlot(ep));
            }
        }
    }

    public SendFanout(Context ctx, Prefs prefs, String mode, java.io.InputStream pcmStream,
                      Runnable closeStreamCallback, List<AuraClient.Endpoint> targets, StatusListener listener) {
        this.ctx = ctx.getApplicationContext();
        this.prefs = prefs;
        this.mode = mode;
        this.rec = null;
        this.isFloatRecord = false;
        this.pcmStream = pcmStream;
        this.closeStreamCallback = closeStreamCallback;
        this.listener = listener;
        this.activeCodec = AudioCodec.codecIdFromName(prefs.getAudioCodec());
        for (AuraClient.Endpoint ep : targets) {
            if (ep != null && ep.hasConnection()) {
                slots.add(new TargetSlot(ep));
            }
        }
    }

    public void setCodec(String codec) {
        this.activeCodec = AudioCodec.codecIdFromName(codec);
        AudioDiagLog.log("TX", "switch_codec=" + AudioCodec.normalizeCodecName(codec));
    }

    public int targetCount() {
        return slots.size();
    }

    public synchronized void updateTargets(List<AuraClient.Endpoint> desired) {
        java.util.Map<String, AuraClient.Endpoint> wantMap = new java.util.LinkedHashMap<>();
        if (desired != null) {
            for (AuraClient.Endpoint ep : desired) {
                if (ep != null && ep.hasConnection()) wantMap.put(ep.key, ep);
            }
        }
        for (TargetSlot s : slots) {
            if (!wantMap.containsKey(s.ep.key)) {
                AudioDiagLog.log("TX", "remove_target peer=" + s.ep.name);
                s.closeSocket(prefs, true);
                slots.remove(s);
            }
        }
        for (AuraClient.Endpoint ep : wantMap.values()) {
            boolean exists = false;
            for (TargetSlot s : slots) {
                if (ep.key.equals(s.ep.key)) { exists = true; break; }
            }
            if (!exists) {
                TargetSlot ns = new TargetSlot(ep);
                slots.add(ns);
                AudioDiagLog.log("TX", "add_target peer=" + ep.name);
                if (running.get()) scheduleJoin(ns);
            }
        }
        emitStatus(connectedCount(), 0, connectedCount() + "/" + slots.size() + " 台 · 正在更新目标…");
    }

    public java.util.Map<String, String> getSlotStatuses() {
        java.util.Map<String, String> out = new java.util.LinkedHashMap<>();
        for (TargetSlot s : slots) {
            if (s.ready) out.put(s.ep.key, s.useTcp ? "TCP" : "UDP");
            else if (!s.lastErr.isEmpty()) out.put(s.ep.key, "失败:" + s.lastErr);
            else out.put(s.ep.key, "连接中");
        }
        return out;
    }

    public java.util.Set<String> getTargetKeys() {
        java.util.Set<String> out = new java.util.LinkedHashSet<>();
        for (TargetSlot s : slots) out.add(s.ep.key);
        return out;
    }

    public String currentTransport() {
        boolean anyUdp = false;
        boolean anyTcp = false;
        for (TargetSlot s : slots) {
            if (s.ready) {
                if (s.useTcp) anyTcp = true;
                else anyUdp = true;
            }
        }
        if (anyUdp && anyTcp) return "udp+tcp";
        if (anyTcp) return "tcp";
        return "udp";
    }

    public void start() {
        if (!running.compareAndSet(false, true)) return;
        for (TargetSlot slot : slots) {
            scheduleJoin(slot);
        }
        capThread = new Thread(this::runCaptureLoop, "aura-audio-cap");
        capThread.setPriority(Thread.MAX_PRIORITY);
        netThread = new Thread(this::runFanoutLoop, "aura-audio-fanout");
        mediaSyncThread = new Thread(this::runMediaSyncLoop, "aura-fo-media");
        capThread.start();
        netThread.start();
        mediaSyncThread.start();
    }

    public void stop() {
        if (!running.compareAndSet(true, false)) return;
        // 立刻 stop AudioRecord 或关闭 Root PCM 流以秒解阻塞 read()，防止线程挂住
        if (rec != null) {
            try { rec.stop(); } catch (Throwable ignored) {}
        }
        if (closeStreamCallback != null) {
            try { closeStreamCallback.run(); } catch (Throwable ignored) {}
        } else if (pcmStream != null) {
            try { pcmStream.close(); } catch (Throwable ignored) {}
        }
        Thread ct = capThread;
        capThread = null;
        if (ct != null) ct.interrupt();
        Thread nt = netThread;
        netThread = null;
        if (nt != null) nt.interrupt();
        Thread mt = mediaSyncThread;
        mediaSyncThread = null;
        if (mt != null) mt.interrupt();
        for (TargetSlot slot : slots) {
            slot.closeSocket(prefs, true);
        }
        queue.clear();
    }

    private void runMediaSyncLoop() {
        String lastTitle = "";
        String lastDiag = "";
        boolean pushedOnce = false;
        while (running.get()) {
            boolean anyReady = false;
            String commonCoverHash = null;
            for (TargetSlot slot : slots) {
                if (!slot.ready) continue;
                anyReady = true;
                String h = slot.lastSentCoverHash == null ? "" : slot.lastSentCoverHash;
                if (commonCoverHash == null) commonCoverHash = h;
                else if (!commonCoverHash.equals(h)) commonCoverHash = "";
            }
            if (!anyReady) {
                try { Thread.sleep(200L); } catch (InterruptedException e) { break; }
                continue;
            }
            if (commonCoverHash == null) commonCoverHash = "";
            try {
                JSONObject snap = AuraNotificationListener.captureActiveMediaSnapshot(ctx, commonCoverHash);
                String diag = AuraNotificationListener.lastMediaCaptureDiag;
                if (diag != null && !diag.equals(lastDiag)) {
                    lastDiag = diag;
                    AudioDiagLog.log("MEDIA", "tier=" + diag);
                }
                if (snap != null) {
                    String title = snap.optString("title", "");
                    String covHash = snap.optString("cover_hash", "");
                    boolean hasCoverBytes = snap.has("cover_b64");
                    if (!title.equals(lastTitle)) {
                        lastTitle = title;
                        AudioDiagLog.log("MEDIA", "push title=" + title + " artist=" + snap.optString("artist", "")
                                + " pos=" + String.format(java.util.Locale.US, "%.1f", snap.optDouble("position_secs", 0.0))
                                + " dur=" + String.format(java.util.Locale.US, "%.1f", snap.optDouble("duration_secs", 0.0))
                                + " cov=" + hasCoverBytes + " via=" + diag);
                    }
                    for (TargetSlot slot : slots) {
                        if (slot.ready) {
                            if (AuraClient.postMobileAudioMedia(prefs, slot.ep, snap)) {
                                if (!covHash.isEmpty() && (hasCoverBytes || covHash.equals(commonCoverHash))) {
                                    slot.lastSentCoverHash = covHash;
                                }
                            }
                        }
                    }
                    pushedOnce = true;
                }
            } catch (Throwable ignored) {}
            try { Thread.sleep(pushedOnce ? 1400L : 400L); } catch (InterruptedException e) { break; }
        }
    }

    private void scheduleJoin(final TargetSlot slot) {
        if (!running.get() || slot.joining) return;
        slot.joining = true;
        new Thread(() -> {
            DatagramSocket sock = null;
            Socket tcp = null;
            try {
                // 1) 优先直连 UDP（低延迟）
                long sid = 0L;
                final int joinCodec = activeCodec;
                final String joinCodecName = (joinCodec == AudioCodec.CODEC_PCM_F32)
                        ? "pcm_f32"
                        : ((joinCodec == AudioCodec.CODEC_PCM) ? "pcm" : "adpcm");
                try {
                    JSONObject join = AuraClient.joinAudioSession(prefs, slot.ep, "uplink", joinCodecName);
                    sid = join.optLong("session_id", 0L);
                    int uport = join.optInt("udp_port", 0);
                    if (sid > 0L && uport > 0) {
                        InetAddress dst = InetAddress.getByName(slot.ep.host);
                        sock = new DatagramSocket();
                        AuraClient.bindSocketToWifiIfVpn(ctx, sock, slot.ep.host);
                        try { sock.setSendBufferSize(1024 * 1024); } catch (Throwable ignored) {}
                        try { sock.setTrafficClass(0xB8); } catch (Throwable ignored) {}
                        sock.setSoTimeout(400);

                        byte[] tx = new byte[AudioCodec.UDP_HEADER_BYTES];
                        byte[] rx = new byte[64];
                        AudioCodec.UdpHeader hdr = new AudioCodec.UdpHeader();
                        boolean ok = false;
                        for (int attempt = 0; attempt < 2 && running.get(); attempt++) {
                            int hl = AudioCodec.packUdpHeader(AudioCodec.PTYPE_HELLO, 0,
                                    joinCodec, 0, attempt + 1, sid, 0, 0, tx);
                            sock.send(new DatagramPacket(tx, hl, dst, uport));
                            try {
                                DatagramPacket dp = new DatagramPacket(rx, rx.length);
                                sock.receive(dp);
                                if (AudioCodec.unpackUdpHeader(rx, dp.getLength(), hdr)
                                        && hdr.ptype == AudioCodec.PTYPE_PONG) {
                                    ok = true;
                                    break;
                                }
                            } catch (Throwable ignored) {}
                        }
                        if (ok && running.get()) {
                            slot.dst = dst;
                            slot.udpPort = uport;
                            slot.sessionId = sid;
                            slot.sock = sock;
                            slot.useTcp = false;
                            slot.superseded = false;
                            slot.lastErr = "";
                            slot.ready = true;
                            final DatagramSocket rxSock = sock;
                            final long expectedSid = sid;
                            Thread byeWatch = new Thread(() -> {
                                byte[] brx = new byte[256];
                                AudioCodec.UdpHeader bh = new AudioCodec.UdpHeader();
                                while (running.get() && slot.ready && slot.sock == rxSock) {
                                    try {
                                        DatagramPacket bdp = new DatagramPacket(brx, brx.length);
                                        rxSock.receive(bdp);
                                        if (AudioCodec.unpackUdpHeader(brx, bdp.getLength(), bh)
                                                && bh.ptype == AudioCodec.PTYPE_BYE
                                                && bh.sessionId == expectedSid) {
                                            AudioDiagLog.log("TX", "peer_superseded peer=" + slot.ep.name);
                                            slot.superseded = true;
                                            slot.lastErr = "已被新广播取代";
                                            slot.closeSocket(prefs, false);
                                            checkAllSuperseded();
                                            break;
                                        }
                                    } catch (java.net.SocketTimeoutException ignored) {
                                    } catch (Throwable ignored) {
                                        break;
                                    }
                                }
                            }, "aura-fo-bye-" + slot.ep.name);
                            slot.byeWatchThread = byeWatch;
                            byeWatch.start();
                            AudioDiagLog.log("TX", "udp_ready peer=" + slot.ep.name + " port=" + uport + " sid=" + sid + " codec=" + joinCodecName);
                            sock = null;
                            return;
                        }
                        AudioDiagLog.log("TX", "udp_handshake_timeout peer=" + slot.ep.name + " fallback=tcp");
                    }
                } catch (Throwable ue) {
                    slot.lastErr = ue.getMessage() == null ? ue.getClass().getSimpleName() : ue.getMessage();
                    AudioDiagLog.log("TX", "udp_join_err peer=" + slot.ep.name + " err=" + slot.lastErr);
                } finally {
                    if (sock != null) { try { sock.close(); } catch (Throwable ignored) {} sock = null; }
                }
                if (sid > 0L) {
                    AuraClient.leaveAudioSession(prefs, slot.ep, sid);
                }
                if (!running.get()) return;

                // 2) UDP 握手失败（如防火墙拦截 45823）：无缝回退到独立线程异步加密 TCP 上行通道
                byte[] baseNonce = AuraCrypto.randomNonce12();
                tcp = AuraClient.openAudioUplinkSocket(slot.ep, baseNonce, slot.ep.myDeviceName);
                OutputStream os = tcp.getOutputStream();
                SecretKeySpec sk = new SecretKeySpec(AuraCrypto.deriveKey(slot.ep.token), "AES");
                if (!running.get()) {
                    try { tcp.close(); } catch (Throwable ignored) {}
                    return;
                }
                slot.tcpSock = tcp;
                slot.tcpOut = os;
                slot.tcpBaseNonce = baseNonce;
                slot.tcpKey = sk;
                slot.tcpChunkIdx = 0L;
                slot.useTcp = true;
                slot.lastErr = "";
                slot.ready = true;
                slot.startTcpSender(prefs);
                AudioDiagLog.log("TX", "tcp_ready peer=" + slot.ep.name);
                tcp = null;
            } catch (Throwable e) {
                slot.lastErr = e.getMessage() == null ? e.getClass().getSimpleName() : e.getMessage();
                AudioDiagLog.log("TX", "join_fail peer=" + slot.ep.name + " err=" + slot.lastErr);
                slot.nextRetryMs = SystemClock.elapsedRealtime() + 1800L;
                slot.ready = false;
            } finally {
                if (sock != null) { try { sock.close(); } catch (Throwable ignored) {} }
                if (tcp != null) { try { tcp.close(); } catch (Throwable ignored) {} }
                slot.joining = false;
            }
        }, "aura-fo-join").start();
    }

    private void runCaptureLoop() {
        try {
            Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO);
        } catch (Throwable ignored) {}
        if (pcmStream != null) {
            runStreamCaptureLoop();
            return;
        }
        try {
            rec.startRecording();
        } catch (Throwable e) {
            emitStatus(0, 0, "启动采集失败：" + e.getMessage());
            return;
        }
        float[] floatFrame = new float[AudioCodec.FRAME_I16_COUNT];
        short[] shortFrame = new short[AudioCodec.FRAME_I16_COUNT];
        int poolIdx = 0;
        int filled = 0;
        long capStatAt = SystemClock.elapsedRealtime();
        long prevFrameAt = 0L;
        int framesSec = 0;
        long maxDtSec = 0L;
        while (running.get()) {
            int want = AudioCodec.FRAME_I16_COUNT - filled;
            int n;
            if (isFloatRecord) {
                n = rec.read(floatFrame, filled, want, AudioRecord.READ_BLOCKING);
            } else {
                n = rec.read(shortFrame, 0, want);
                if (n > 0) {
                    for (int i = 0; i < n; i++) {
                        floatFrame[filled + i] = shortFrame[i] / 32768f;
                    }
                }
            }
            if (n < 0) {
                AudioDiagLog.log("TX", "cap_read_err=" + n);
                emitStatus(connectedCount(), 0, "采集读取错误 (" + n + ")");
                break;
            }
            if (n == 0) {
                continue;
            }
            filled += n;
            if (filled >= AudioCodec.FRAME_I16_COUNT) {
                long nowF = SystemClock.elapsedRealtime();
                if (prevFrameAt > 0L) {
                    long dt = nowF - prevFrameAt;
                    if (dt > maxDtSec) maxDtSec = dt;
                }
                prevFrameAt = nowF;
                framesSec++;
                if (nowF - capStatAt >= 1000L) {
                    capFpsSec = framesSec;
                    capMaxMsSec = maxDtSec;
                    framesSec = 0;
                    maxDtSec = 0L;
                    capStatAt = nowF;
                }
                float[] pooled = framePool[poolIdx & 31];
                poolIdx++;
                System.arraycopy(floatFrame, 0, pooled, 0, AudioCodec.FRAME_I16_COUNT);
                while (!queue.offer(pooled)) {
                    queue.poll(); // 满时丢最旧帧，保证延迟不膨胀
                }
                filled = 0;
            }
        }
    }

    private void runStreamCaptureLoop() {
        byte[] raw = new byte[AudioCodec.PCM_FRAME_BYTES];
        float[] floatFrame = new float[AudioCodec.FRAME_I16_COUNT];
        int poolIdx = 0;
        long capStatAt = SystemClock.elapsedRealtime();
        long prevFrameAt = 0L;
        int framesSec = 0;
        long maxDtSec = 0L;
        try {
            while (running.get()) {
                int filled = 0;
                while (filled < raw.length && running.get()) {
                    int n = pcmStream.read(raw, filled, raw.length - filled);
                    if (n < 0) {
                        if (running.get()) {
                            AudioDiagLog.log("TX", "root_stream_eof");
                            emitStatus(connectedCount(), 0, "Root 采集通道已断开");
                        }
                        return;
                    }
                    filled += n;
                }
                if (!running.get()) break;
                for (int i = 0, j = 0; i < AudioCodec.FRAME_I16_COUNT; i++, j += 2) {
                    short s = (short) ((raw[j] & 0xFF) | ((raw[j + 1] & 0xFF) << 8));
                    floatFrame[i] = s / 32768f;
                }
                long nowF = SystemClock.elapsedRealtime();
                if (prevFrameAt > 0L) {
                    long dt = nowF - prevFrameAt;
                    if (dt > maxDtSec) maxDtSec = dt;
                }
                prevFrameAt = nowF;
                framesSec++;
                if (nowF - capStatAt >= 1000L) {
                    capFpsSec = framesSec;
                    capMaxMsSec = maxDtSec;
                    framesSec = 0;
                    maxDtSec = 0L;
                    capStatAt = nowF;
                }
                float[] pooled = framePool[poolIdx & 31];
                poolIdx++;
                System.arraycopy(floatFrame, 0, pooled, 0, AudioCodec.FRAME_I16_COUNT);
                while (!queue.offer(pooled)) {
                    queue.poll();
                }
            }
        } catch (Throwable e) {
            if (running.get()) {
                AudioDiagLog.log("TX", "root_stream_err=" + e.getMessage());
                emitStatus(connectedCount(), 0, "Root 内录读取中断");
            }
        }
    }

    private void runFanoutLoop() {
        try {
            Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO);
        } catch (Throwable ignored) {}
        byte[] payloadBuf = new byte[AudioCodec.PCM_F32_FRAME_BYTES];
        byte[] pkt = new byte[AudioCodec.UDP_HEADER_BYTES + AudioCodec.PCM_F32_FRAME_BYTES];
        byte[] tcpFrame = new byte[AudioCodec.HEADER_BYTES + AudioCodec.PCM_F32_FRAME_BYTES];
        short[] adpcmScratch = new short[AudioCodec.FRAME_I16_COUNT];
        int seq = 1;
        long bytesAccum = 0L;
        int txOkSec = 0;
        int txErrSec = 0;
        int silentSec = 0;
        long lastSendNs = 0L;
        long statAt = SystemClock.elapsedRealtime();
        // 4+1 XOR 奇偶纠错状态（每 4 帧发送 1 个 FEC 冗余包，供 PC 端单包无损还原）
        int fecBase = -1;
        int fecCount = 0;
        int fecCodec = -1;
        int fecMaxLen = 0;
        byte[] fecParity = new byte[AudioCodec.PCM_F32_FRAME_BYTES + 2];
        byte[] fecPkt = new byte[AudioCodec.UDP_HEADER_BYTES + AudioCodec.PCM_F32_FRAME_BYTES + 2];

        while (running.get()) {
            long now = SystemClock.elapsedRealtime();
            for (TargetSlot slot : slots) {
                if (!slot.ready && !slot.superseded && !slot.joining && now >= slot.nextRetryMs) {
                    scheduleJoin(slot);
                }
            }

            float[] pcm;
            try {
                pcm = queue.poll(100L, TimeUnit.MILLISECONDS);
            } catch (InterruptedException e) {
                break;
            }

            // 平滑 Android AudioPlaybackCapture 的 20ms 成对突发包：两帧紧贴到达且队列浅时微错峰 4.5ms，把接收端抖动从 10ms 降到 ~2-3ms
            if (pcm != null && lastSendNs > 0L && queue.size() <= 2) {
                long gapNs = SystemClock.elapsedRealtimeNanos() - lastSendNs;
                if (gapNs >= 0L && gapNs < 2_500_000L) {
                    try { Thread.sleep(4L, 500_000); } catch (InterruptedException e) { break; }
                }
            }
            lastSendNs = SystemClock.elapsedRealtimeNanos();

            boolean silent = (pcm == null);
            if (!silent) {
                silent = true;
                for (int i = 0; i < AudioCodec.FRAME_I16_COUNT; i++) {
                    if (Math.abs(pcm[i]) > 1e-7f) { silent = false; break; }
                }
            }
            if (silent) silentSec++;

            int s = seq++;
            int codecNow = activeCodec;
            int payLen = 0;
            if (!silent) {
                if (codecNow == AudioCodec.CODEC_PCM_F32) {
                    AudioCodec.encodePcmF32Le(pcm, payloadBuf);
                    payLen = AudioCodec.PCM_F32_FRAME_BYTES;
                } else if (codecNow == AudioCodec.CODEC_PCM) {
                    AudioCodec.encodePcm16FromFloatLe(pcm, payloadBuf);
                    payLen = AudioCodec.PCM_FRAME_BYTES;
                } else {
                    AudioCodec.encodeStereoAdpcmFromFloat(pcm, adpcmScratch, payloadBuf);
                    payLen = AudioCodec.ADPCM_FRAME_BYTES;
                }
            }

            int sentThisTick = 0;
            long capUs = SystemClock.elapsedRealtimeNanos() / 1000L;
            for (TargetSlot slot : slots) {
                if (!slot.ready) continue;
                if (slot.useTcp) {
                    int fl = AudioCodec.packFrame(
                            s,
                            capUs,
                            codecNow,
                            silent ? (AudioCodec.FLAG_SILENT | AudioCodec.FLAG_UPLINK) : AudioCodec.FLAG_UPLINK,
                            50,
                            silent ? null : payloadBuf,
                            silent ? 0 : payLen,
                            tcpFrame);
                    byte[] copy = new byte[fl];
                    System.arraycopy(tcpFrame, 0, copy, 0, fl);
                    slot.enqueueTcpFrame(copy);
                    bytesAccum += fl + 20;
                    txOkSec++;
                    sentThisTick++;
                    continue;
                }

                DatagramSocket sock = slot.sock;
                InetAddress dst = slot.dst;
                int port = slot.udpPort;
                long sid = slot.sessionId;
                if (sock == null || dst == null || port <= 0 || sid <= 0L) continue;

                int pktLen;
                if (silent) {
                    pktLen = AudioCodec.packUdpHeader(AudioCodec.PTYPE_UPLINK_AUDIO,
                            AudioCodec.FLAG_SILENT | AudioCodec.FLAG_UPLINK,
                            codecNow, 50, s, sid, 0, 0, pkt);
                } else {
                    int hl = AudioCodec.packUdpHeader(AudioCodec.PTYPE_UPLINK_AUDIO,
                            AudioCodec.FLAG_UPLINK,
                            codecNow, 50, s, sid, 0, payLen, pkt);
                    System.arraycopy(payloadBuf, 0, pkt, hl, payLen);
                    pktLen = hl + payLen;
                }
                try {
                    sock.send(new DatagramPacket(pkt, pktLen, dst, port));
                    bytesAccum += pktLen;
                    txOkSec++;
                    sentThisTick++;
                } catch (Throwable ue) {
                    txErrSec++;
                    slot.lastErr = ue.getMessage() == null ? ue.getClass().getSimpleName() : ue.getMessage();
                    slot.closeSocket(prefs, false);
                    slot.nextRetryMs = SystemClock.elapsedRealtime() + 1500L;
                }
            }

            // 4+1 XOR 奇偶纠错包：每 4 帧非静音音频额外发 1 个轻量 FEC 冗余包
            if (!silent && prefs.isAudioFecEnabled() && sentThisTick > 0) {
                int base = s & ~(AudioCodec.FEC_GROUP_K - 1);
                if (base != fecBase || codecNow != fecCodec) {
                    fecBase = base;
                    fecCodec = codecNow;
                    fecCount = 0;
                    fecMaxLen = 0;
                    java.util.Arrays.fill(fecParity, (byte) 0);
                }
                int need = payLen + 2;
                if (need > fecMaxLen) fecMaxLen = need;
                fecParity[0] ^= (byte) (payLen & 0xFF);
                fecParity[1] ^= (byte) ((payLen >>> 8) & 0xFF);
                for (int i = 0; i < payLen; i++) fecParity[2 + i] ^= payloadBuf[i];
                fecCount++;
                if (fecCount >= AudioCodec.FEC_GROUP_K) {
                    for (TargetSlot slot : slots) {
                        if (!slot.ready || slot.useTcp || slot.sock == null || slot.dst == null || slot.sessionId <= 0L) continue;
                        try {
                            int fhl = AudioCodec.packUdpHeader(AudioCodec.PTYPE_FEC,
                                    AudioCodec.FLAG_UPLINK, codecNow, 50, fecBase, slot.sessionId, 0, fecMaxLen, fecPkt);
                            System.arraycopy(fecParity, 0, fecPkt, fhl, fecMaxLen);
                            slot.sock.send(new DatagramPacket(fecPkt, fhl + fecMaxLen, slot.dst, slot.udpPort));
                            bytesAccum += fhl + fecMaxLen;
                        } catch (Throwable ignored) {}
                    }
                    fecBase = -1;
                    fecCount = 0;
                    fecMaxLen = 0;
                }
            }

            long statNow = SystemClock.elapsedRealtime();
            if (statNow - statAt >= 1000L) {
                int kbps = (int) ((bytesAccum * 8L) / Math.max(1L, statNow - statAt));
                bytesAccum = 0L;
                statAt = statNow;
                int conn = connectedCount();
                int total = slots.size();
                String tr = currentTransport().toUpperCase(java.util.Locale.US);
                AudioDiagLog.log("TX", String.format(java.util.Locale.US,
                        "mode=%s conn=%d/%d tr=%s cap_fps=%d cap_max=%dms q=%d tx_ok=%d tx_err=%d silent=%d %dkbps",
                        mode, conn, total, tr, capFpsSec, capMaxMsSec, queue.size(), txOkSec, txErrSec, silentSec, kbps));
                txOkSec = 0;
                txErrSec = 0;
                silentSec = 0;

                String tag = "system".equals(mode) ? (tr + " 内录") : (tr + " 麦克风");
                String summary;
                if (conn > 0) {
                    summary = conn + "/" + total + " 台 · " + tag + " · " + kbps + " kbps";
                } else {
                    String err = "";
                    for (TargetSlot sl : slots) {
                        if (!sl.lastErr.isEmpty()) { err = sl.lastErr; break; }
                    }
                    summary = err.isEmpty()
                            ? ("正在连接 " + total + " 台目标电脑…")
                            : ("连接重试中：" + err);
                }
                emitStatus(conn, kbps, summary);
            }
            if (sentThisTick == 0 && silent) {
                try { Thread.sleep(10L); } catch (InterruptedException e) { break; }
            }
        }
    }

    private void checkAllSuperseded() {
        if (slots.isEmpty()) return;
        boolean anyActive = false;
        for (TargetSlot s : slots) {
            if (!s.superseded) {
                anyActive = true;
                break;
            }
        }
        if (!anyActive && running.get()) {
            AudioDiagLog.log("TX", "all_slots_superseded -> stop_service");
            AudioShareCaptureService.stopService(ctx);
        }
    }

    private int connectedCount() {
        int c = 0;
        for (TargetSlot s : slots) if (s.ready) c++;
        return c;
    }

    private void emitStatus(int conn, int kbps, String text) {
        if (listener != null) {
            listener.onStatus(conn, slots.size(), kbps, text);
        }
    }
}
