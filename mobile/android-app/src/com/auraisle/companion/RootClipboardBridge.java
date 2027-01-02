package com.auraisle.companion;

import android.content.Context;

import java.io.BufferedReader;
import java.io.InputStream;
import java.io.InputStreamReader;
import java.io.OutputStream;
import java.net.InetAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.nio.charset.StandardCharsets;
import java.util.Base64;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicBoolean;

/**
 * 宿主侧 RootClipboardMain 生命周期与 loopback IPC 桥接：
 * - 通过 Root (`su 2000`) 降权至 shell (UID 2000) 拉起常驻 `app_process`，
 *   避免以 UID 0 直接访问 `IClipboard` 触发 `ClipboardService.addActiveOwnerLocked`
 *   包名/UID 校验失败而被系统清空剪贴板；
 * - 提供免开 App 实时剪贴板收发与截屏秒传；
 * - 异常退出时自动按 2s → 5s → 15s 退避重启（最多连续 3 次）。
 */
public final class RootClipboardBridge {
    public interface ClipCallback {
        void onText(String text);
        void onImageUri(String uriStr);
    }

    public interface ShotCallback {
        void onShotBytes(String normName, String mime, byte[] bytes);
    }

    private static final String[] SU_BINS = new String[]{"su", "/data/adb/ksu/bin/su", "/system/bin/su"};
    private static final String[] SHELL_TARGET_USERS = new String[]{"2000", "shell"};
    private static final long[] BACKOFF_MS = new long[]{2000L, 5000L, 15000L};
    private static final long SET_ACK_TIMEOUT_MS = 1200L;

    private static final AtomicBoolean wanted = new AtomicBoolean(false);
    private static volatile Thread workerThread;
    private static volatile ServerSocket serverSock;
    private static volatile Socket clientSock;
    private static volatile OutputStream writer;
    private static final Object writeLock = new Object();
    private static final Object setRpcLock = new Object();
    private static volatile CountDownLatch pendingSetLatch;
    private static volatile boolean pendingSetResult = false;
    private static volatile Process rootProc;

    private static volatile boolean connected = false;
    private static volatile boolean clipReady = false;
    private static volatile boolean listenerOk = false;
    private static volatile boolean shotDirOk = false;
    private static volatile boolean desiredShotWatch = false;
    private static volatile ClipCallback activeClipCb;
    private static volatile ShotCallback activeShotCb;

    private RootClipboardBridge() {}

    public static boolean isConnected() {
        return connected && clientSock != null && !clientSock.isClosed();
    }

    public static boolean isClipEventActive() {
        return isConnected() && clipReady;
    }

    public static boolean isShotWatchActive() {
        return isConnected() && shotDirOk && desiredShotWatch;
    }

    public static String getModeLabel() {
        if (!isClipEventActive()) return "";
        return listenerOk ? "Root 实时监听" : "Root 后台引擎";
    }

    public static synchronized void start(
            Context ctx,
            ClipCallback clipCb,
            ShotCallback shotCb,
            boolean shotWatchEnabled
    ) {
        if (ctx == null) return;
        activeClipCb = clipCb;
        activeShotCb = shotCb;
        desiredShotWatch = shotWatchEnabled;
        if (wanted.get() && workerThread != null && workerThread.isAlive()) {
            setScreenshotWatchEnabled(shotWatchEnabled);
            return;
        }
        final String apkPath = ctx.getApplicationInfo().sourceDir;
        wanted.set(true);
        workerThread = new Thread(() -> runLoop(apkPath), "aura-root-clip-bridge");
        workerThread.setDaemon(true);
        workerThread.start();
    }

    public static void setScreenshotWatchEnabled(boolean enabled) {
        desiredShotWatch = enabled;
        if (isConnected()) {
            sendRawLine("SHOT_WATCH " + (enabled ? "1" : "0"));
        }
    }

    public static boolean writeClipboard(String text) {
        if (text == null || text.isEmpty() || !isClipEventActive()) return false;
        String b64 = Base64.getEncoder().encodeToString(text.getBytes(StandardCharsets.UTF_8));
        synchronized (setRpcLock) {
            if (!isClipEventActive()) return false;
            CountDownLatch latch = new CountDownLatch(1);
            pendingSetResult = false;
            pendingSetLatch = latch;
            try {
                if (!sendRawLine("SET " + b64)) {
                    return false;
                }
                if (latch.await(SET_ACK_TIMEOUT_MS, TimeUnit.MILLISECONDS)) {
                    return pendingSetResult;
                }
                return false;
            } catch (InterruptedException ie) {
                Thread.currentThread().interrupt();
                return false;
            } finally {
                if (pendingSetLatch == latch) {
                    pendingSetLatch = null;
                }
            }
        }
    }

    public static synchronized void stop() {
        wanted.set(false);
        closeSession();
        Thread wt = workerThread;
        workerThread = null;
        if (wt != null) wt.interrupt();
    }

    private static boolean sendRawLine(String line) {
        OutputStream os = writer;
        if (os == null) return false;
        synchronized (writeLock) {
            try {
                os.write((line + "\n").getBytes(StandardCharsets.UTF_8));
                os.flush();
                return true;
            } catch (Throwable ignored) {
                return false;
            }
        }
    }

    private static void completePendingSet(boolean ok) {
        pendingSetResult = ok;
        CountDownLatch latch = pendingSetLatch;
        if (latch != null) {
            latch.countDown();
        }
    }

    private static void drainStreamAsync(final Process proc) {
        if (proc == null) return;
        Thread drainer = new Thread(() -> {
            try (InputStream is = proc.getInputStream()) {
                byte[] buf = new byte[1024];
                while (is.read(buf) >= 0) {
                    // 持续排空子进程标准输出/错误，避免管道缓冲区写满阻塞
                }
            } catch (Throwable ignored) {}
        }, "aura-root-clip-drain");
        drainer.setDaemon(true);
        drainer.start();
    }

    private static void closeSession() {
        connected = false;
        clipReady = false;
        listenerOk = false;
        shotDirOk = false;
        writer = null;
        completePendingSet(false);
        Socket cs = clientSock;
        clientSock = null;
        if (cs != null) {
            try { cs.close(); } catch (Throwable ignored) {}
        }
        ServerSocket ss = serverSock;
        serverSock = null;
        if (ss != null) {
            try { ss.close(); } catch (Throwable ignored) {}
        }
        Process p = rootProc;
        rootProc = null;
        if (p != null) {
            try { p.destroy(); } catch (Throwable ignored) {}
        }
    }

    private static void runLoop(String apkPath) {
        int fails = 0;
        while (wanted.get()) {
            boolean gotReady = false;
            String targetUser = SHELL_TARGET_USERS[fails % SHELL_TARGET_USERS.length];
            try (ServerSocket srv = new ServerSocket(0, 1, InetAddress.getByName("127.0.0.1"))) {
                serverSock = srv;
                srv.setSoTimeout(5500);
                int port = srv.getLocalPort();
                String cmd = "CLASSPATH=\"" + apkPath + "\" /system/bin/app_process /system/bin "
                        + "com.auraisle.companion.RootClipboardMain " + port;

                Process proc = null;
                for (String bin : SU_BINS) {
                    if (!wanted.get()) return;
                    try {
                        // 必须在 exec app_process 之前切到 UID 2000 (shell)，
                        // 使内核 binder_open() 绑定 euid=2000，避免 UID 0 触发系统清空剪贴板
                        proc = new ProcessBuilder(bin, targetUser, "-c", cmd)
                                .redirectErrorStream(true)
                                .start();
                        break;
                    } catch (Throwable ignored) {}
                }
                if (proc == null) {
                    return;
                }
                rootProc = proc;
                drainStreamAsync(proc);

                Socket cli = srv.accept();
                cli.setTcpNoDelay(true);
                cli.setReceiveBufferSize(512 * 1024);
                clientSock = cli;
                writer = cli.getOutputStream();

                BufferedReader br = new BufferedReader(new InputStreamReader(cli.getInputStream(), StandardCharsets.UTF_8));
                String hello = br.readLine();
                if (hello != null && hello.startsWith("READY ")) {
                    String[] parts = hello.split(" ");
                    listenerOk = parts.length > 1 && "1".equals(parts[1]);
                    shotDirOk = parts.length > 2 && "1".equals(parts[2]);
                    String pkg = parts.length > 3 ? parts[3].trim() : "";
                    clipReady = !pkg.isEmpty() && !"none".equalsIgnoreCase(pkg);
                    connected = true;
                    gotReady = true;
                    fails = 0;
                    sendRawLine("SHOT_WATCH " + (desiredShotWatch ? "1" : "0"));

                    String line;
                    while (wanted.get() && (line = br.readLine()) != null) {
                        dispatchLine(line);
                    }
                }
            } catch (Throwable ignored) {
            } finally {
                closeSession();
            }

            if (!wanted.get()) return;
            if (!gotReady) {
                fails++;
                if (fails >= BACKOFF_MS.length) {
                    return;
                }
            }
            long waitMs = BACKOFF_MS[Math.min(Math.max(0, fails - 1), BACKOFF_MS.length - 1)];
            if (gotReady) waitMs = 2000L;
            try {
                Thread.sleep(waitMs);
            } catch (InterruptedException ie) {
                return;
            }
        }
    }

    private static void dispatchLine(String line) {
        if (line == null || line.isEmpty()) return;
        try {
            if ("SET_OK".equals(line)) {
                completePendingSet(true);
            } else if ("SET_ERR".equals(line)) {
                completePendingSet(false);
            } else if (line.startsWith("TEXT ")) {
                String txt = new String(Base64.getDecoder().decode(line.substring(5).trim()), StandardCharsets.UTF_8);
                ClipCallback cb = activeClipCb;
                if (cb != null && !txt.isEmpty()) cb.onText(txt);
            } else if (line.startsWith("IMG_URI ")) {
                String uri = new String(Base64.getDecoder().decode(line.substring(8).trim()), StandardCharsets.UTF_8);
                ClipCallback cb = activeClipCb;
                if (cb != null && !uri.isEmpty()) cb.onImageUri(uri);
            } else if (line.startsWith("SHOT_BYTES ")) {
                String[] parts = line.split(" ", 4);
                if (parts.length == 4) {
                    String norm = new String(Base64.getDecoder().decode(parts[1]), StandardCharsets.UTF_8);
                    String mime = parts[2];
                    byte[] bytes = Base64.getDecoder().decode(parts[3]);
                    ShotCallback scb = activeShotCb;
                    if (scb != null && bytes.length > 0) scb.onShotBytes(norm, mime, bytes);
                }
            }
        } catch (Throwable ignored) {}
    }
}
