package com.auraisle.companion;

import android.content.Context;
import android.media.AudioAttributes;
import android.media.AudioFormat;
import android.media.AudioManager;
import android.media.AudioRecord;
import android.media.MediaRecorder;
import android.os.Looper;

import java.io.OutputStream;
import java.lang.reflect.Constructor;
import java.lang.reflect.Method;
import java.net.InetSocketAddress;
import java.net.Socket;

/**
 * Root (uid=0) 系统内录辅助进程：通过 `su` + `/system/bin/app_process` 启动，
 * 绕过 Android 14/15 `MediaProjectionPermissionActivity` 弹窗，直接采集 48kHz 立体声 16-bit PCM。
 *
 * 采集优先级：
 * 1. `AudioPolicy` (`ROUTE_FLAG_LOOP_BACK | ROUTE_FLAG_RENDER` = 0x3) 双路输出，不静音手机外放；
 * 2. `MediaRecorder.AudioSource.REMOTE_SUBMIX` (8) 通用回退。
 *
 * 启动时通过 loopback TCP `127.0.0.1:<port>` 发送 8 字节协议头 `{'A','U','R','A', mode, 0, 0, 0}`
 *（mode: 1=AudioPolicy 双路, 2=REMOTE_SUBMIX, 0=失败），随后连续输出 10ms (`1920` 字节) PCM 帧。
 */
public final class RootAudioCaptureMain {
    private static final int SAMPLE_RATE = 48_000;
    private static final int FRAME_BYTES = 1920; // 480 samples * 2ch * 2bytes
    private static final int RULE_MATCH_ATTRIBUTE_USAGE = 0x1;
    private static final int ROUTE_FLAG_LOOP_BACK_RENDER = 0x3;

    private static volatile AudioRecord sRecord;
    private static volatile Object sAudioManager;
    private static volatile Object sAudioPolicy;
    private static volatile boolean sRunning = true;

    private RootAudioCaptureMain() {}

    public static void main(String[] args) {
        if (args == null || args.length < 1) {
            System.exit(1);
            return;
        }
        int port;
        try {
            port = Integer.parseInt(args[0]);
        } catch (Throwable e) {
            System.exit(1);
            return;
        }

        Runtime.getRuntime().addShutdownHook(new Thread(RootAudioCaptureMain::cleanup));

        Socket sock = null;
        OutputStream out = null;
        try {
            if (Looper.myLooper() == null) {
                Looper.prepareMainLooper();
            }
            sock = new Socket();
            sock.setTcpNoDelay(true);
            sock.setSendBufferSize(FRAME_BYTES * 16);
            sock.connect(new InetSocketAddress("127.0.0.1", port), 2500);
            out = sock.getOutputStream();
            final Socket watchSock = sock;
            Thread eofWatch = new Thread(() -> {
                try {
                    while (sRunning && watchSock.getInputStream().read() != -1) {
                        // 等待宿主关闭 loopback TCP
                    }
                } catch (Throwable ignored) {
                } finally {
                    sRunning = false;
                    cleanup();
                    Runtime.getRuntime().halt(0);
                }
            }, "root-eof-watch");
            eofWatch.setDaemon(true);
            eofWatch.start();

            int mode = 0;
            try {
                if (tryStartAudioPolicyDualPlayback()) {
                    mode = 1;
                }
            } catch (Throwable t) {
                cleanupAudioPolicy();
                cleanupRecord();
            }
            if (mode == 0) {
                try {
                    if (tryStartRemoteSubmix()) {
                        mode = 2;
                    }
                } catch (Throwable t) {
                    cleanupRecord();
                }
            }

            byte[] hdr = new byte[]{'A', 'U', 'R', 'A', (byte) mode, 0, 0, 0};
            out.write(hdr);
            out.flush();

            if (mode == 0 || sRecord == null) {
                System.exit(2);
                return;
            }

            byte[] buf = new byte[FRAME_BYTES];
            while (sRunning) {
                int filled = 0;
                while (filled < FRAME_BYTES && sRunning) {
                    int n = sRecord.read(buf, filled, FRAME_BYTES - filled);
                    if (n < 0) {
                        sRunning = false;
                        break;
                    }
                    if (n == 0) {
                        Thread.sleep(2L);
                        continue;
                    }
                    filled += n;
                }
                if (!sRunning) break;
                out.write(buf, 0, FRAME_BYTES);
            }
        } catch (Throwable ignored) {
            // 对端关闭 socket 或系统回收时静默退出
        } finally {
            sRunning = false;
            cleanup();
            try { if (out != null) out.close(); } catch (Throwable ignored) {}
            try { if (sock != null) sock.close(); } catch (Throwable ignored) {}
        }
    }

    private static Context resolveSystemContext() throws Exception {
        Class<?> atCls = Class.forName("android.app.ActivityThread");
        Method sysMain = atCls.getDeclaredMethod("systemMain");
        sysMain.setAccessible(true);
        Object at = sysMain.invoke(null);
        Method getCtx = atCls.getDeclaredMethod("getSystemContext");
        getCtx.setAccessible(true);
        return (Context) getCtx.invoke(at);
    }

    private static boolean tryStartAudioPolicyDualPlayback() throws Exception {
        Context sysCtx = resolveSystemContext();
        AudioManager am = (AudioManager) sysCtx.getSystemService(Context.AUDIO_SERVICE);
        if (am == null) return false;

        Class<?> ruleBuilderCls = Class.forName("android.media.audiopolicy.AudioMixingRule$Builder");
        Object ruleBuilder = ruleBuilderCls.getConstructor().newInstance();
        Method addRule = ruleBuilderCls.getMethod("addRule", AudioAttributes.class, int.class);
        int[] usages = new int[]{
                AudioAttributes.USAGE_MEDIA,
                AudioAttributes.USAGE_GAME,
                AudioAttributes.USAGE_UNKNOWN
        };
        for (int u : usages) {
            AudioAttributes attr = new AudioAttributes.Builder().setUsage(u).build();
            addRule.invoke(ruleBuilder, attr, RULE_MATCH_ATTRIBUTE_USAGE);
        }
        Object rule = ruleBuilderCls.getMethod("build").invoke(ruleBuilder);

        Class<?> mixRuleCls = Class.forName("android.media.audiopolicy.AudioMixingRule");
        Class<?> mixBuilderCls = Class.forName("android.media.audiopolicy.AudioMix$Builder");
        Constructor<?> mixCtor = mixBuilderCls.getConstructor(mixRuleCls);
        Object mixBuilder = mixCtor.newInstance(rule);

        AudioFormat fmt = new AudioFormat.Builder()
                .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                .setSampleRate(SAMPLE_RATE)
                .setChannelMask(AudioFormat.CHANNEL_OUT_STEREO)
                .build();
        mixBuilderCls.getMethod("setFormat", AudioFormat.class).invoke(mixBuilder, fmt);
        mixBuilderCls.getMethod("setRouteFlags", int.class).invoke(mixBuilder, ROUTE_FLAG_LOOP_BACK_RENDER);
        Object mix = mixBuilderCls.getMethod("build").invoke(mixBuilder);

        Class<?> mixCls = Class.forName("android.media.audiopolicy.AudioMix");
        Class<?> polBuilderCls = Class.forName("android.media.audiopolicy.AudioPolicy$Builder");
        Object polBuilder = polBuilderCls.getConstructor(Context.class).newInstance(sysCtx);
        polBuilderCls.getMethod("addMix", mixCls).invoke(polBuilder, mix);
        Object policy = polBuilderCls.getMethod("build").invoke(polBuilder);

        Class<?> polCls = Class.forName("android.media.audiopolicy.AudioPolicy");
        Method reg = AudioManager.class.getMethod("registerAudioPolicy", polCls);
        int rc = (Integer) reg.invoke(am, policy);
        if (rc != 0) {
            return false;
        }
        sAudioManager = am;
        sAudioPolicy = policy;

        Method createSink = polCls.getMethod("createAudioRecordSink", mixCls);
        AudioRecord rec = (AudioRecord) createSink.invoke(policy, mix);
        if (rec == null || rec.getState() != AudioRecord.STATE_INITIALIZED) {
            if (rec != null) { try { rec.release(); } catch (Throwable ignored) {} }
            cleanupAudioPolicy();
            return false;
        }
        rec.startRecording();
        sRecord = rec;
        return true;
    }

    private static boolean tryStartRemoteSubmix() {
        int minBuf = AudioRecord.getMinBufferSize(
                SAMPLE_RATE, AudioFormat.CHANNEL_IN_STEREO, AudioFormat.ENCODING_PCM_16BIT);
        int bufBytes = Math.max(Math.max(minBuf, 0), FRAME_BYTES * 8);
        AudioRecord rec = new AudioRecord(
                MediaRecorder.AudioSource.REMOTE_SUBMIX,
                SAMPLE_RATE,
                AudioFormat.CHANNEL_IN_STEREO,
                AudioFormat.ENCODING_PCM_16BIT,
                bufBytes);
        if (rec.getState() != AudioRecord.STATE_INITIALIZED) {
            try { rec.release(); } catch (Throwable ignored) {}
            return false;
        }
        rec.startRecording();
        sRecord = rec;
        return true;
    }

    private static void cleanupRecord() {
        AudioRecord rec = sRecord;
        sRecord = null;
        if (rec != null) {
            try { rec.stop(); } catch (Throwable ignored) {}
            try { rec.release(); } catch (Throwable ignored) {}
        }
    }

    private static void cleanupAudioPolicy() {
        Object am = sAudioManager;
        Object pol = sAudioPolicy;
        sAudioManager = null;
        sAudioPolicy = null;
        if (am != null && pol != null) {
            try {
                Class<?> polCls = Class.forName("android.media.audiopolicy.AudioPolicy");
                Method unreg = AudioManager.class.getMethod("unregisterAudioPolicyAsync", polCls);
                unreg.invoke(am, pol);
            } catch (Throwable ignored) {
                try {
                    Class<?> polCls = Class.forName("android.media.audiopolicy.AudioPolicy");
                    Method unreg = AudioManager.class.getMethod("unregisterAudioPolicy", polCls);
                    unreg.invoke(am, pol);
                } catch (Throwable ignored2) {}
            }
        }
    }

    private static void cleanup() {
        cleanupRecord();
        cleanupAudioPolicy();
    }
}
