package com.auraisle.companion;

import android.content.ClipData;
import android.os.Binder;
import android.os.IBinder;
import android.os.Parcel;
import android.os.Process;

import java.io.ByteArrayOutputStream;
import java.io.InputStream;
import java.lang.reflect.Method;
import java.lang.reflect.Proxy;
import java.util.concurrent.TimeUnit;

/**
 * 原生 Shizuku UserService：以 shell(UID 2000) 或 root(UID 0) 权限常驻运行，
 * 直接通过 IClipboard Binder 注册剪贴板变化回调（零轮询事件推送）并读写剪贴板。
 */
public class AuraUserService extends IAuraUserService.Stub {
    private static final String CLIP_LISTENER_DESC = "android.content.IOnPrimaryClipChangedListener";
    private Object clipboardService;
    private Object activeListenerProxy;
    private IAuraClipCallback clientCb;

    public AuraUserService() {
    }

    private String callerPkg() {
        return Process.myUid() == 0 ? "android" : "com.android.shell";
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

    @Override
    public String readClipboard() {
        Object svc = getClipboardService();
        if (svc != null) {
            String pkg = callerPkg();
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
                    } else if (pt.length == 5) {
                        res = m.invoke(svc, pkg, null, 0, 0, false);
                    }
                    if (res instanceof ClipData) {
                        ClipData cd = (ClipData) res;
                        if (cd.getItemCount() > 0) {
                            CharSequence cs = cd.getItemAt(0).getText();
                            if (cs != null) return cs.toString();
                        }
                        return "";
                    }
                } catch (Throwable ignored) {}
            }
        }
        String out = execShell("cmd clipboard get 2>/dev/null");
        if (out != null && !out.contains("Unknown command")) return out.trim();
        return "";
    }

    @Override
    public boolean writeClipboard(String text) {
        if (text == null || text.isEmpty()) return false;
        Object svc = getClipboardService();
        if (svc != null) {
            ClipData cd = ClipData.newPlainText("AuraIsle", text);
            String pkg = callerPkg();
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
                    } else if (pt.length == 5 && pt[0] == ClipData.class) {
                        m.invoke(svc, cd, pkg, null, 0, 0);
                        return true;
                    }
                } catch (Throwable ignored) {}
            }
        }
        String safe = text.replace("'", "'\"'\"'");
        String out = execShell("cmd clipboard set -- '" + safe + "' 2>/dev/null || cmd clipboard set '" + safe + "' 2>/dev/null");
        return out != null && !out.contains("Unknown command");
    }

    @Override
    public synchronized boolean registerClipCallback(IAuraClipCallback cb) {
        unregisterClipCallback();
        clientCb = cb;
        if (cb == null) return false;
        Object svc = getClipboardService();
        if (svc == null) return false;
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
            String pkg = callerPkg();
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
                    } else if (pt.length == 5 && pt[0].isAssignableFrom(listenerIface)) {
                        m.invoke(svc, proxy, pkg, null, 0, 0);
                        activeListenerProxy = proxy;
                        return true;
                    }
                } catch (Throwable ignored) {}
            }
        } catch (Throwable ignored) {}
        return false;
    }

    private void dispatchClipChangedToClient() {
        final IAuraClipCallback cb = clientCb;
        if (cb == null) return;
        new Thread(() -> {
            try {
                String txt = readClipboard();
                if (txt != null && !txt.isEmpty()) {
                    cb.onClipChanged(txt);
                }
            } catch (Throwable ignored) {}
        }, "aura-us-clip").start();
    }

    @Override
    public synchronized void unregisterClipCallback() {
        clientCb = null;
        Object proxy = activeListenerProxy;
        activeListenerProxy = null;
        if (proxy == null) return;
        Object svc = getClipboardService();
        if (svc == null) return;
        try {
            String pkg = callerPkg();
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
                    } else if (pt.length == 5) {
                        m.invoke(svc, proxy, pkg, null, 0, 0);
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
