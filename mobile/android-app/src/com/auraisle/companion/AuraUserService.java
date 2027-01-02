package com.auraisle.companion;

import android.content.ClipData;
import android.content.ClipDescription;
import android.net.Uri;
import android.os.Binder;
import android.os.IBinder;
import android.os.Parcel;
import android.os.Process;

import java.io.ByteArrayOutputStream;
import java.io.InputStream;
import java.lang.reflect.Method;
import java.lang.reflect.Proxy;
import java.util.Locale;
import java.util.concurrent.TimeUnit;

/**
 * 原生 Shizuku UserService：以 shell(UID 2000) 或 system(UID 1000) 身份常驻运行，
 * 直接通过 IClipboard Binder 注册剪贴板变化回调（零轮询事件推送，失败时自动退回同进程 400ms 轻量轮询），
 * 同时支持文本与复制图片 URI 的后台免开 App 同步与回环抑制。
 * 注意：严格只使用归属当前 UID 的系统包名，禁止 UID 0 或跨 UID 包名访问 IClipboard，避免系统清空剪贴板。
 */
public class AuraUserService extends IAuraUserService.Stub {
    public static final String IMG_URI_PREFIX = "\u0001AURA_IMG_URI:";
    private static final String CLIP_LISTENER_DESC = "android.content.IOnPrimaryClipChangedListener";
    private static final long WRITE_ECHO_MS = 4_000L;

    private Object clipboardService;
    private Object activeListenerProxy;
    private IAuraClipCallback clientCb;
    private volatile String lastEmitted = "";
    private volatile String lastWrittenText = "";
    private volatile long lastWrittenAt = 0L;
    private volatile Thread fallbackPollThread;
    private volatile boolean pollRunning = false;

    public AuraUserService() {
    }

    private String ownedPkg() {
        int uid = Process.myUid();
        if (uid == Process.SHELL_UID) return "com.android.shell";
        if (uid == Process.SYSTEM_UID) return "android";
        return null;
    }

    private synchronized Object getClipboardService() {
        if (clipboardService != null) return clipboardService;
        try {
            Class<?> sm = Class.forName("android.os.ServiceManager");
            Method getSvc = sm.getMethod("getService", String.class);
            IBinder b = (IBinder) getSvc.invoke(null, "clipboard");
            if (b == null) return null;
            Class<?> stub = Class.forName("android.content.IClipboard$Stub");
            Method asIface = stub.getMethod("asInterface", IBinder.class);
            clipboardService = asIface.invoke(null, b);
            return clipboardService;
        } catch (Throwable ignored) {
            return null;
        }
    }

    private String extractClipPayload(ClipData cd) {
        if (cd == null || cd.getItemCount() == 0) return "";
        ClipData.Item item = cd.getItemAt(0);
        if (item == null) return "";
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
                return IMG_URI_PREFIX + uriStr;
            }
        }
        CharSequence cs = item.getText();
        if (cs == null || cs.length() == 0) cs = item.getHtmlText();
        if ((cs == null || cs.length() == 0) && uri != null) {
            String u = uri.toString();
            if (u.startsWith("http://") || u.startsWith("https://")) cs = u;
        }
        return cs == null ? "" : cs.toString();
    }

    private Boolean invokeHasPrimaryClip(Object svc, String pkg) {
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

    private ClipData invokeGetPrimaryClip(Object svc, String pkg) {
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

    @Override
    public String readClipboard() {
        String pkg = ownedPkg();
        if (pkg == null) return "";
        Object svc = getClipboardService();
        if (svc == null) return "";
        Boolean has = invokeHasPrimaryClip(svc, pkg);
        if (Boolean.FALSE.equals(has)) return "";
        ClipData cd = invokeGetPrimaryClip(svc, pkg);
        return extractClipPayload(cd);
    }

    @Override
    public boolean writeClipboard(String text) {
        if (text == null || text.isEmpty()) return false;
        String pkg = ownedPkg();
        if (pkg == null) return false;
        Object svc = getClipboardService();
        if (svc == null) return false;
        lastWrittenText = text;
        lastWrittenAt = System.currentTimeMillis();
        lastEmitted = text;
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

    @Override
    public synchronized boolean registerClipCallback(IAuraClipCallback cb) {
        unregisterClipCallback();
        clientCb = cb;
        if (cb == null) return false;
        String pkg = ownedPkg();
        if (pkg == null) return false;
        Object svc = getClipboardService();
        if (svc == null) return false;
        String init = readClipboard();
        if (init != null && !init.isEmpty()) lastEmitted = init;

        try {
            final Class<?> listenerIface = Class.forName(CLIP_LISTENER_DESC);
            final Binder localBinder = new Binder() {
                @Override
                protected boolean onTransact(int code, Parcel data, Parcel reply, int flags) {
                    if (code == IBinder.FIRST_CALL_TRANSACTION) {
                        try {
                            data.enforceInterface(CLIP_LISTENER_DESC);
                        } catch (Throwable ignored) {}
                        dispatchClipChangedToClient();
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
                            dispatchClipChangedToClient();
                            return null;
                        }
                        if ("toString".equals(mn)) return "AuraClipListener";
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

        // Binder 监听注册失败时，在已常驻的 UserService 进程内启 400ms 轻量轮询（零 fork）
        pollRunning = true;
        Thread pt = new Thread(() -> {
            while (pollRunning && clientCb != null) {
                try {
                    Thread.sleep(400L);
                    emitIfChanged();
                } catch (InterruptedException ie) {
                    return;
                } catch (Throwable ignored) {}
            }
        }, "aura-us-clip-poll");
        pt.setDaemon(true);
        fallbackPollThread = pt;
        pt.start();
        return true;
    }

    private void emitIfChanged() {
        final IAuraClipCallback cb = clientCb;
        if (cb == null) return;
        try {
            String txt = readClipboard();
            if (txt == null || txt.isEmpty() || txt.equals(lastEmitted)) return;
            if (txt.equals(lastWrittenText) && (System.currentTimeMillis() - lastWrittenAt) < WRITE_ECHO_MS) {
                lastEmitted = txt;
                return;
            }
            lastEmitted = txt;
            cb.onClipChanged(txt);
        } catch (Throwable ignored) {}
    }

    private void dispatchClipChangedToClient() {
        new Thread(this::emitIfChanged, "aura-us-clip").start();
    }

    @Override
    public synchronized void unregisterClipCallback() {
        pollRunning = false;
        Thread pollT = fallbackPollThread;
        fallbackPollThread = null;
        if (pollT != null) pollT.interrupt();
        clientCb = null;
        Object proxy = activeListenerProxy;
        activeListenerProxy = null;
        if (proxy == null) return;
        String pkg = ownedPkg();
        if (pkg == null) return;
        Object svc = getClipboardService();
        if (svc == null) return;
        try {
            for (Method m : svc.getClass().getMethods()) {
                if (!"removePrimaryClipChangedListener".equals(m.getName())) continue;
                try {
                    Class<?>[] pt = m.getParameterTypes();
                    if (pt.length == 1) {
                        m.invoke(svc, proxy);
                        return;
                    } else if (pt.length == 2) {
                        m.invoke(svc, proxy, pkg);
                        return;
                    } else if (pt.length == 3) {
                        m.invoke(svc, proxy, pkg, 0);
                        return;
                    } else if (pt.length == 4) {
                        m.invoke(svc, proxy, pkg, null, 0);
                        return;
                    } else if (pt.length >= 5) {
                        Object[] args = new Object[pt.length];
                        args[0] = proxy;
                        args[1] = pkg;
                        for (int k = 2; k < pt.length; k++) {
                            if (pt[k] == int.class) args[k] = 0;
                            else if (pt[k] == boolean.class) args[k] = false;
                            else args[k] = null;
                        }
                        m.invoke(svc, args);
                        return;
                    }
                } catch (Throwable ignored) {}
            }
        } catch (Throwable ignored) {}
    }

    @Override
    public String execShell(String cmd) {
        if (cmd == null || cmd.isEmpty()) return "";
        java.lang.Process p = null;
        try {
            p = Runtime.getRuntime().exec(new String[]{"sh", "-c", cmd});
            final InputStream is = p.getInputStream();
            final ByteArrayOutputStream bos = new ByteArrayOutputStream();
            Thread reader = new Thread(() -> {
                try {
                    byte[] buf = new byte[4096];
                    int n;
                    while ((n = is.read(buf)) >= 0) bos.write(buf, 0, n);
                } catch (Throwable ignored) {}
            }, "aura-us-sh");
            reader.start();
            boolean finished = p.waitFor(6000, TimeUnit.MILLISECONDS);
            if (!finished) {
                p.destroyForcibly();
                return null;
            }
            try { reader.join(300); } catch (Throwable ignored) {}
            return bos.toString("UTF-8");
        } catch (Throwable t) {
            return null;
        } finally {
            if (p != null) {
                try { p.destroy(); } catch (Throwable ignored) {}
            }
        }
    }

    @Override
    public void destroy() {
        unregisterClipCallback();
        System.exit(0);
    }

    @Override
    public void exit() {
        destroy();
    }
}
