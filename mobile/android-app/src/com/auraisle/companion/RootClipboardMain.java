package com.auraisle.companion;

import android.content.ClipData;
import android.content.ClipDescription;
import android.net.Uri;
import android.os.Binder;
import android.os.Build;
import android.os.FileObserver;
import android.os.IBinder;
import android.os.Looper;
import android.os.Parcel;
import android.os.Process;

import java.io.BufferedReader;
import java.io.File;
import java.io.InputStreamReader;
import java.io.OutputStream;
import java.io.RandomAccessFile;
import java.lang.reflect.Method;
import java.lang.reflect.Proxy;
import java.net.InetSocketAddress;
import java.net.Socket;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Base64;
import java.util.Iterator;
import java.util.List;
import java.util.Locale;
import java.util.concurrent.ConcurrentHashMap;
import java.util.regex.Pattern;

/**
 * Root 提权降权至 shell (uid=2000) 的常驻剪贴板与截屏守护进程：
 * - 通过 `su 2000` + `/system/bin/app_process` 启动，严格绑定与当前 UID 归属一致的包名
 *   （UID 2000 → `com.android.shell`，UID 1000 → `android`），严禁以 UID 0 或跨 UID 包名
 *   调用 `IClipboard.getPrimaryClip`，避免触发 `ClipboardService.addActiveOwnerLocked`
 *   抛出 `SecurityException` 导致系统主动清空剪贴板；
 * - 优先通过 `IClipboard` Binder 注册 `IOnPrimaryClipChangedListener`（零轮询事件推送），
 *   ROM 不兼容时自动退回同 JVM 350ms 轻量轮询（零 `su` fork）；
 * - 启用截屏自动同步时，监听截屏目录并在本进程完成压缩直传宿主。
 */
public final class RootClipboardMain {
    private static final String CLIP_LISTENER_DESC = "android.content.IOnPrimaryClipChangedListener";
    private static final Pattern PENDING_PREFIX = Pattern.compile("^\\.(pending|trashed)-\\d+-");
    private static final long SHOT_DEDUPE_MS = 30_000L;
    private static final long WRITE_ECHO_MS = 4_000L;

    private static final Object outLock = new Object();
    private static volatile OutputStream outStream;
    private static volatile boolean running = true;
    private static volatile boolean shotWatchEnabled = false;

    private static volatile Object clipboardSvc;
    private static volatile Object activeListenerProxy;
    private static volatile String ownedPkg;

    private static volatile String lastEmittedPayload = "";
    private static volatile String lastWrittenText = "";
    private static volatile long lastWrittenAt = 0L;

    private static final List<FileObserver> dirObservers = new ArrayList<>();
    private static final ConcurrentHashMap<String, Long> seenShotNames = new ConcurrentHashMap<>();

    private RootClipboardMain() {}

    /**
     * 仅返回真正归属当前进程 UID 的系统包名：
     * Android 12–16 的 ClipboardService.getPrimaryClip() 在调用 addActiveOwnerLocked() 时，
     * 会校验 PackageManager 中 pkg 的 uid 与调用方 UID 是否同属一个应用；
     * 若不匹配（例如 UID 0 传 "android"/"com.android.shell"），会抛出 SecurityException，
     * 而 ClipboardService 捕获该异常后会直接执行 setPrimaryClipInternalLocked(null, ...) 清空系统剪贴板。
     */
    private static String resolveOwnedPackageForUid(int uid) {
        if (uid == Process.SHELL_UID) return "com.android.shell";
        if (uid == Process.SYSTEM_UID) return "android";
        return null;
    }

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

        Runtime.getRuntime().addShutdownHook(new Thread(RootClipboardMain::cleanup));
        Socket sock = null;
        try {
            if (Looper.myLooper() == null) {
                Looper.prepareMainLooper();
            }
            sock = new Socket();
            sock.setTcpNoDelay(true);
            sock.setSendBufferSize(512 * 1024);
            sock.connect(new InetSocketAddress("127.0.0.1", port), 2500);
            outStream = sock.getOutputStream();

            ownedPkg = resolveOwnedPackageForUid(Process.myUid());
            boolean listenerOk = false;
            if (ownedPkg != null) {
                clipboardSvc = getClipboardService();
                listenerOk = registerClipListener();
                // 预种当前剪贴板内容，避免刚连接就把历史剪贴板误推到电脑
                String initial = readCurrentPayload();
                if (initial != null && !initial.isEmpty()) {
                    lastEmittedPayload = initial;
                }
            }
            boolean shotDirOk = startScreenshotObservers();

            sendLine("READY " + (listenerOk ? "1" : "0") + " " + (shotDirOk ? "1" : "0")
                    + " " + (ownedPkg != null ? ownedPkg : "none"));

            if (ownedPkg != null && !listenerOk && clipboardSvc != null) {
                startFallbackPollThread();
            }

            BufferedReader br = new BufferedReader(new InputStreamReader(sock.getInputStream(), StandardCharsets.UTF_8));
            String line;
            while (running && (line = br.readLine()) != null) {
                handleHostCommand(line.trim());
            }
        } catch (Throwable ignored) {
        } finally {
            running = false;
            cleanup();
            Runtime.getRuntime().halt(0);
        }
    }

    private static void handleHostCommand(String cmd) {
        if (cmd.isEmpty()) return;
        if ("PING".equals(cmd)) {
            sendLine("PONG");
            return;
        }
        if (cmd.startsWith("SHOT_WATCH ")) {
            shotWatchEnabled = cmd.endsWith("1");
            return;
        }
        if (cmd.startsWith("SET ")) {
            String b64 = cmd.substring(4).trim();
            boolean ok = false;
            try {
                String text = new String(Base64.getDecoder().decode(b64), StandardCharsets.UTF_8);
                ok = writeClipboardText(text);
            } catch (Throwable ignored) {}
            sendLine(ok ? "SET_OK" : "SET_ERR");
        }
    }

    private static void sendLine(String line) {
        OutputStream os = outStream;
        if (os == null) return;
        synchronized (outLock) {
            try {
                os.write((line + "\n").getBytes(StandardCharsets.UTF_8));
                os.flush();
            } catch (Throwable ignored) {
                running = false;
            }
        }
    }

    private static Object getClipboardService() {
        try {
            Class<?> sm = Class.forName("android.os.ServiceManager");
            Method getSvc = sm.getMethod("getService", String.class);
            IBinder b = (IBinder) getSvc.invoke(null, "clipboard");
            if (b == null) return null;
            Class<?> stub = Class.forName("android.content.IClipboard$Stub");
            Method asIface = stub.getMethod("asInterface", IBinder.class);
            return asIface.invoke(null, b);
        } catch (Throwable ignored) {
            return null;
        }
    }

    private static String extractClipPayload(ClipData cd) {
        if (cd == null || cd.getItemCount() == 0) return null;
        ClipData.Item item = cd.getItemAt(0);
        if (item == null) return null;
        ClipDescription desc = cd.getDescription();
        Uri uri = item.getUri();
        if (uri != null) {
            String uriStr = uri.toString();
            String low = uriStr.toLowerCase(Locale.US);
            boolean isImage = (desc != null && desc.hasMimeType("image/*"))
                    || low.endsWith(".png") || low.endsWith(".jpg")
                    || low.endsWith(".jpeg") || low.endsWith(".webp")
                    || low.contains("/images/") || low.contains("/media/");
            if (isImage && !uriStr.isEmpty()) {
                return "IMG_URI " + Base64.getEncoder().encodeToString(uriStr.getBytes(StandardCharsets.UTF_8));
            }
        }
        CharSequence cs = item.getText();
        if (cs == null || cs.length() == 0) {
            cs = item.getHtmlText();
        }
        if (cs == null || cs.length() == 0) {
            if (uri != null) {
                String u = uri.toString();
                if (u.startsWith("http://") || u.startsWith("https://")) {
                    cs = u;
                }
            }
        }
        if (cs == null || cs.length() == 0) return null;
        String text = cs.toString();
        return "TEXT " + Base64.getEncoder().encodeToString(text.getBytes(StandardCharsets.UTF_8));
    }

    private static Boolean invokeHasPrimaryClip(Object svc, String pkg) {
        if (svc == null || pkg == null) return null;
        for (Method m : svc.getClass().getMethods()) {
            if (!"hasPrimaryClip".equals(m.getName())) continue;
            try {
                Class<?>[] pt = m.getParameterTypes();
                Object res = null;
                if (pt.length == 1 && pt[0] == String.class) {
                    res = m.invoke(svc, pkg);
                } else if (pt.length == 2 && pt[0] == String.class && pt[1] == int.class) {
                    res = m.invoke(svc, pkg, 0);
                } else if (pt.length == 3 && pt[0] == String.class && pt[1] == String.class && pt[2] == int.class) {
                    res = m.invoke(svc, pkg, null, 0);
                } else if (pt.length == 4 && pt[0] == String.class && pt[1] == String.class && pt[2] == int.class && pt[3] == int.class) {
                    res = m.invoke(svc, pkg, null, 0, 0);
                } else if (pt.length >= 5 && pt[0] == String.class) {
                    Object[] args = new Object[pt.length];
                    args[0] = pkg;
                    for (int k = 1; k < pt.length; k++) {
                        if (pt[k] == int.class) args[k] = 0;
                        else if (pt[k] == boolean.class) args[k] = false;
                        else args[k] = null;
                    }
                    res = m.invoke(svc, args);
                }
                if (res instanceof Boolean) return (Boolean) res;
            } catch (Throwable ignored) {}
        }
        return null;
    }

    private static ClipData invokeGetPrimaryClip(Object svc, String pkg) {
        if (svc == null || pkg == null) return null;
        for (Method m : svc.getClass().getMethods()) {
            if (!"getPrimaryClip".equals(m.getName())) continue;
            try {
                Class<?>[] pt = m.getParameterTypes();
                Object res = null;
                if (pt.length == 1 && pt[0] == String.class) {
                    res = m.invoke(svc, pkg);
                } else if (pt.length == 2 && pt[0] == String.class && pt[1] == int.class) {
                    res = m.invoke(svc, pkg, 0);
                } else if (pt.length == 3 && pt[0] == String.class && pt[1] == String.class && pt[2] == int.class) {
                    res = m.invoke(svc, pkg, null, 0);
                } else if (pt.length == 4 && pt[0] == String.class && pt[1] == String.class && pt[2] == int.class && pt[3] == int.class) {
                    res = m.invoke(svc, pkg, null, 0, 0);
                } else if (pt.length >= 5 && pt[0] == String.class) {
                    Object[] args = new Object[pt.length];
                    args[0] = pkg;
                    for (int k = 1; k < pt.length; k++) {
                        if (pt[k] == int.class) args[k] = 0;
                        else if (pt[k] == boolean.class) args[k] = false;
                        else args[k] = null;
                    }
                    res = m.invoke(svc, args);
                }
                if (res instanceof ClipData) return (ClipData) res;
            } catch (Throwable ignored) {}
        }
        return null;
    }

    private static String readCurrentPayload() {
        Object svc = clipboardSvc;
        String pkg = ownedPkg;
        if (svc == null || pkg == null) return null;
        Boolean has = invokeHasPrimaryClip(svc, pkg);
        if (Boolean.FALSE.equals(has)) return null;
        ClipData cd = invokeGetPrimaryClip(svc, pkg);
        return extractClipPayload(cd);
    }

    private static boolean writeClipboardText(String text) {
        if (text == null || text.isEmpty()) return false;
        Object svc = clipboardSvc;
        String pkg = ownedPkg;
        if (svc == null || pkg == null) return false;
        lastWrittenText = text;
        lastWrittenAt = System.currentTimeMillis();
        lastEmittedPayload = "TEXT " + Base64.getEncoder().encodeToString(text.getBytes(StandardCharsets.UTF_8));
        ClipData cd = ClipData.newPlainText("AuraIsle", text);
        for (Method m : svc.getClass().getMethods()) {
            if (!"setPrimaryClip".equals(m.getName())) continue;
            try {
                Class<?>[] pt = m.getParameterTypes();
                if (pt.length == 2 && pt[0] == ClipData.class && pt[1] == String.class) {
                    m.invoke(svc, cd, pkg);
                    return true;
                } else if (pt.length == 3 && pt[0] == ClipData.class && pt[1] == String.class && pt[2] == int.class) {
                    m.invoke(svc, cd, pkg, 0);
                    return true;
                } else if (pt.length == 4 && pt[0] == ClipData.class && pt[1] == String.class && pt[2] == String.class && pt[3] == int.class) {
                    m.invoke(svc, cd, pkg, null, 0);
                    return true;
                } else if (pt.length >= 5 && pt[0] == ClipData.class && pt[1] == String.class) {
                    Object[] args = new Object[pt.length];
                    args[0] = cd;
                    args[1] = pkg;
                    for (int k = 2; k < pt.length; k++) {
                        if (pt[k] == int.class) args[k] = 0;
                        else if (pt[k] == boolean.class) args[k] = false;
                        else args[k] = null;
                    }
                    m.invoke(svc, args);
                    return true;
                }
            } catch (Throwable ignored) {}
        }
        return false;
    }

    private static boolean registerClipListener() {
        Object svc = clipboardSvc;
        String pkg = ownedPkg;
        if (svc == null || pkg == null) return false;
        try {
            final Class<?> listenerIface = Class.forName(CLIP_LISTENER_DESC);
            final Binder localBinder = new Binder() {
                @Override
                protected boolean onTransact(int code, Parcel data, Parcel reply, int flags) {
                    if (code == IBinder.FIRST_CALL_TRANSACTION) {
                        try { data.enforceInterface(CLIP_LISTENER_DESC); } catch (Throwable ignored) {}
                        onClipEvent();
                        return true;
                    }
                    if (code == INTERFACE_TRANSACTION && reply != null) {
                        reply.writeString(CLIP_LISTENER_DESC);
                        return true;
                    }
                    try {
                        return super.onTransact(code, data, reply, flags);
                    } catch (Throwable t) {
                        return false;
                    }
                }
            };
            Object proxy = Proxy.newProxyInstance(
                    listenerIface.getClassLoader(),
                    new Class<?>[]{listenerIface},
                    (p, method, args) -> {
                        String mn = method.getName();
                        if ("asBinder".equals(mn)) return localBinder;
                        if ("dispatchPrimaryClipChanged".equals(mn)) {
                            onClipEvent();
                            return null;
                        }
                        if ("toString".equals(mn)) return "AuraRootClipListener";
                        if ("hashCode".equals(mn)) return System.identityHashCode(p);
                        if ("equals".equals(mn)) return args != null && args.length == 1 && args[0] == p;
                        return null;
                    }
            );
            for (Method m : svc.getClass().getMethods()) {
                if (!"addPrimaryClipChangedListener".equals(m.getName())) continue;
                try {
                    Class<?>[] pt = m.getParameterTypes();
                    if (pt.length == 2 && pt[0].isAssignableFrom(listenerIface)) {
                        m.invoke(svc, proxy, pkg);
                        activeListenerProxy = proxy;
                        return true;
                    } else if (pt.length == 3 && pt[0].isAssignableFrom(listenerIface) && pt[2] == int.class) {
                        m.invoke(svc, proxy, pkg, 0);
                        activeListenerProxy = proxy;
                        return true;
                    } else if (pt.length == 4 && pt[0].isAssignableFrom(listenerIface)) {
                        m.invoke(svc, proxy, pkg, null, 0);
                        activeListenerProxy = proxy;
                        return true;
                    } else if (pt.length >= 5 && pt[0].isAssignableFrom(listenerIface)) {
                        Object[] args = new Object[pt.length];
                        args[0] = proxy;
                        args[1] = pkg;
                        for (int k = 2; k < pt.length; k++) {
                            if (pt[k] == int.class) args[k] = 0;
                            else if (pt[k] == boolean.class) args[k] = false;
                            else args[k] = null;
                        }
                        m.invoke(svc, args);
                        activeListenerProxy = proxy;
                        return true;
                    }
                } catch (Throwable ignored) {}
            }
        } catch (Throwable ignored) {}
        return false;
    }

    private static void onClipEvent() {
        new Thread(RootClipboardMain::emitCurrentIfNew, "root-clip-ev").start();
    }

    private static void emitCurrentIfNew() {
        try {
            String payload = readCurrentPayload();
            if (payload == null || payload.isEmpty()) return;
            if (payload.equals(lastEmittedPayload)) return;
            if (payload.startsWith("TEXT ")) {
                String txt = new String(Base64.getDecoder().decode(payload.substring(5)), StandardCharsets.UTF_8);
                if (txt.equals(lastWrittenText) && (System.currentTimeMillis() - lastWrittenAt) < WRITE_ECHO_MS) {
                    lastEmittedPayload = payload;
                    return;
                }
            }
            lastEmittedPayload = payload;
            sendLine(payload);
        } catch (Throwable ignored) {}
    }

    private static void startFallbackPollThread() {
        Thread t = new Thread(() -> {
            while (running) {
                try {
                    Thread.sleep(350L);
                    emitCurrentIfNew();
                } catch (InterruptedException ie) {
                    return;
                } catch (Throwable ignored) {}
            }
        }, "root-clip-poll");
        t.setDaemon(true);
        t.start();
    }

    @SuppressWarnings("deprecation")
    private static boolean startScreenshotObservers() {
        String[] relDirs = new String[]{
                "Pictures/Screenshots",
                "DCIM/Screenshots"
        };
        int started = 0;
        int mask = FileObserver.CLOSE_WRITE | FileObserver.MOVED_TO;
        for (String rel : relDirs) {
            File dir = new File("/data/media/0/" + rel);
            if (!dir.exists() || !dir.isDirectory() || !dir.canRead()) {
                dir = new File("/storage/emulated/0/" + rel);
            }
            if (!dir.exists() || !dir.isDirectory() || !dir.canRead()) continue;
            final File watchDir = dir;
            try {
                FileObserver fo = Build.VERSION.SDK_INT >= 29
                        ? new FileObserver(watchDir, mask) {
                            @Override
                            public void onEvent(int event, String path) {
                                handleShotEvent(watchDir, path);
                            }
                        }
                        : new FileObserver(watchDir.getAbsolutePath(), mask) {
                            @Override
                            public void onEvent(int event, String path) {
                                handleShotEvent(watchDir, path);
                            }
                        };
                fo.startWatching();
                dirObservers.add(fo);
                started++;
            } catch (Throwable ignored) {}
        }
        return started > 0;
    }

    private static String normalizeShotName(String name) {
        if (name == null) return "";
        return PENDING_PREFIX.matcher(name.trim()).replaceFirst("").toLowerCase(Locale.US);
    }

    private static boolean claimShotName(String raw) {
        String norm = normalizeShotName(raw);
        if (norm.isEmpty()) return false;
        long now = System.currentTimeMillis();
        if (seenShotNames.size() > 160) {
            Iterator<String> it = seenShotNames.keySet().iterator();
            while (it.hasNext()) {
                String k = it.next();
                Long ts = seenShotNames.get(k);
                if (ts == null || now - ts > SHOT_DEDUPE_MS) it.remove();
            }
        }
        Long prev = seenShotNames.putIfAbsent(norm, now);
        if (prev != null) {
            if (now - prev < SHOT_DEDUPE_MS) return false;
            seenShotNames.put(norm, now);
        }
        return true;
    }

    private static boolean hasCompleteImageTrailer(File file) {
        String low = file.getName().toLowerCase(Locale.US);
        long len = file.length();
        if (len < 64L) return false;
        try (RandomAccessFile raf = new RandomAccessFile(file, "r")) {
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

    private static void handleShotEvent(final File dir, final String path) {
        if (!running || !shotWatchEnabled || path == null || path.isEmpty()) return;
        String low = path.toLowerCase(Locale.US);
        if (!low.endsWith(".png") && !low.endsWith(".jpg") && !low.endsWith(".jpeg") && !low.endsWith(".webp")) {
            return;
        }
        final String norm = normalizeShotName(path);
        Long prev = seenShotNames.get(norm);
        if (prev != null && (System.currentTimeMillis() - prev) < SHOT_DEDUPE_MS) return;

        final File file = new File(dir, path);
        new Thread(() -> {
            long[] delays = new long[]{12L, 25L, 60L, 120L};
            for (long d : delays) {
                try { Thread.sleep(d); } catch (InterruptedException ie) { return; }
                if (!running || !shotWatchEnabled) return;
                try {
                    if (file.exists() && file.isFile() && file.length() > 4096L && hasCompleteImageTrailer(file)) {
                        if (!claimShotName(path)) return;
                        AuraClient.EncodedImage enc = AuraClient.prepareClipboardFile(file);
                        if (enc == null || enc.bytes == null || enc.bytes.length == 0) {
                            seenShotNames.remove(norm);
                            return;
                        }
                        String nameB64 = Base64.getEncoder().encodeToString(norm.getBytes(StandardCharsets.UTF_8));
                        String dataB64 = Base64.getEncoder().encodeToString(enc.bytes);
                        sendLine("SHOT_BYTES " + nameB64 + " " + enc.mime + " " + dataB64);
                        return;
                    }
                } catch (Throwable ignored) {}
            }
        }, "root-shot-tx").start();
    }

    private static void cleanup() {
        for (FileObserver fo : dirObservers) {
            try { fo.stopWatching(); } catch (Throwable ignored) {}
        }
        dirObservers.clear();
        Object proxy = activeListenerProxy;
        activeListenerProxy = null;
        Object svc = clipboardSvc;
        String pkg = ownedPkg;
        if (proxy != null && svc != null && pkg != null) {
            for (Method m : svc.getClass().getMethods()) {
                if (!"removePrimaryClipChangedListener".equals(m.getName())) continue;
                try {
                    Class<?>[] pt = m.getParameterTypes();
                    if (pt.length == 1) { m.invoke(svc, proxy); break; }
                    if (pt.length == 2) { m.invoke(svc, proxy, pkg); break; }
                    if (pt.length == 3) { m.invoke(svc, proxy, pkg, 0); break; }
                    if (pt.length == 4) { m.invoke(svc, proxy, pkg, null, 0); break; }
                    if (pt.length >= 5) {
                        Object[] args = new Object[pt.length];
                        args[0] = proxy;
                        args[1] = pkg;
                        for (int k = 2; k < pt.length; k++) {
                            if (pt[k] == int.class) args[k] = 0;
                            else if (pt[k] == boolean.class) args[k] = false;
                            else args[k] = null;
                        }
                        m.invoke(svc, args);
                        break;
                    }
                } catch (Throwable ignored) {}
            }
        }
    }
}
