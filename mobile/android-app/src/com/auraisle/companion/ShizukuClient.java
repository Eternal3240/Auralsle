package com.auraisle.companion;

import android.content.ComponentName;
import android.content.Context;
import android.content.pm.PackageManager;
import android.net.Uri;
import android.os.Bundle;
import android.os.IBinder;
import android.os.ParcelFileDescriptor;

import java.io.ByteArrayOutputStream;
import java.io.InputStream;
import java.util.concurrent.CopyOnWriteArrayList;

import moe.shizuku.api.BinderContainer;
import moe.shizuku.server.IRemoteProcess;
import moe.shizuku.server.IShizukuApplication;
import moe.shizuku.server.IShizukuService;
import moe.shizuku.server.IShizukuServiceConnection;

public final class ShizukuClient {
    public static final String MANAGER_PKG = "moe.shizuku.privileged.api";
    private static final int SERVER_API_VERSION = 13;
    private static final int USER_SERVICE_VERSION = 603;

    public interface StatusListener {
        void onChanged();
    }

    public interface ClipChangeListener {
        void onClipChanged(String text);
    }

    private static volatile IBinder rawBinder;
    private static volatile IShizukuService service;
    private static volatile IAuraUserService userService;
    private static volatile IBinder userServiceBinder;
    private static volatile boolean clipEventActive = false;
    private static volatile ClipChangeListener activeClipListener;
    private static volatile int serverUid = -1;
    private static volatile int serverVersion = -1;
    private static volatile boolean permissionGranted = false;
    private static volatile boolean binderReady = false;
    private static final CopyOnWriteArrayList<StatusListener> listeners = new CopyOnWriteArrayList<>();

    private static final IBinder.DeathRecipient DEATH_RECIPIENT = () -> {
        rawBinder = null;
        service = null;
        userService = null;
        userServiceBinder = null;
        clipEventActive = false;
        binderReady = false;
        permissionGranted = false;
        serverUid = -1;
        notifyListeners();
    };

    private static final IAuraClipCallback CLIP_CB_STUB = new IAuraClipCallback.Stub() {
        @Override
        public void onClipChanged(String text) {
            ClipChangeListener l = activeClipListener;
            if (l != null && text != null && !text.isEmpty()) {
                try { l.onClipChanged(text); } catch (Throwable ignored) {}
            }
        }
    };

    private static final IShizukuServiceConnection USER_SVC_CONN = new IShizukuServiceConnection.Stub() {
        @Override
        public void connected(IBinder binder) {
            if (binder == null) return;
            userServiceBinder = binder;
            userService = IAuraUserService.Stub.asInterface(binder);
            try {
                if (activeClipListener != null) {
                    clipEventActive = userService.registerClipCallback(CLIP_CB_STUB);
                }
            } catch (Throwable ignored) {
                clipEventActive = false;
            }
            notifyListeners();
        }

        @Override
        public void died() {
            userService = null;
            userServiceBinder = null;
            clipEventActive = false;
            notifyListeners();
        }
    };

    private static final IShizukuApplication APP_STUB = new IShizukuApplication.Stub() {
        @Override
        public void bindApplication(Bundle data) {
            if (data != null) {
                serverUid = data.getInt("shizuku:attach-reply-uid", -1);
                serverVersion = data.getInt("shizuku:attach-reply-version", -1);
                permissionGranted = data.getBoolean("shizuku:attach-reply-permission-granted", false);
            }
            binderReady = true;
            notifyListeners();
        }

        @Override
        public void dispatchRequestPermissionResult(int requestCode, Bundle data) {
            permissionGranted = data != null && data.getBoolean("shizuku:request-permission-reply-allowed", false);
            notifyListeners();
        }

        @Override
        public void showPermissionConfirmation(int requestUid, int requestPid, String requestPackageName, int requestCode) {
        }
    };

    private ShizukuClient() {}

    public static void addListener(StatusListener l) {
        if (l != null && !listeners.contains(l)) listeners.add(l);
    }

    public static void removeListener(StatusListener l) {
        listeners.remove(l);
    }

    private static void notifyListeners() {
        for (StatusListener l : listeners) {
            try { l.onChanged(); } catch (Throwable ignored) {}
        }
    }

    public static IBinder getRawBinder() {
        return rawBinder;
    }

    public static void onBinderReceived(IBinder binder, String packageName) {
        if (binder == null) {
            DEATH_RECIPIENT.binderDied();
            return;
        }
        try {
            if (rawBinder != null && rawBinder != binder) {
                try { rawBinder.unlinkToDeath(DEATH_RECIPIENT, 0); } catch (Throwable ignored) {}
            }
            rawBinder = binder;
            service = IShizukuService.Stub.asInterface(binder);
            try { binder.linkToDeath(DEATH_RECIPIENT, 0); } catch (Throwable ignored) {}

            boolean attached = false;
            try {
                Bundle args = new Bundle();
                args.putInt("shizuku:attach-api-version", SERVER_API_VERSION);
                args.putString("shizuku:attach-package-name", packageName == null ? "com.auraisle.companion" : packageName);
                service.attachApplication(APP_STUB, args);
                attached = true;
            } catch (Throwable ignored) {}

            if (!attached) {
                try { serverVersion = service.getVersion(); } catch (Throwable ignored) {}
                try { serverUid = service.getUid(); } catch (Throwable ignored) {}
                try { permissionGranted = service.checkSelfPermission(); } catch (Throwable ignored) {}
                binderReady = true;
            }
            notifyListeners();
        } catch (Throwable ignored) {}
    }

    public static boolean isInstalled(Context ctx) {
        if (ctx == null) return false;
        try {
            ctx.getPackageManager().getPackageInfo(MANAGER_PKG, 0);
            return true;
        } catch (Throwable t) {
            return false;
        }
    }

    public static boolean isRunning() {
        IBinder b = rawBinder;
        return b != null && b.pingBinder() && service != null;
    }

    public static boolean isUserServiceBound() {
        IBinder b = userServiceBinder;
        return b != null && b.pingBinder() && userService != null;
    }

    public static boolean isClipEventActive() {
        return isUserServiceBound() && clipEventActive;
    }

    public static void requestBinder(Context ctx) {
        if (ctx == null || isRunning()) return;
        try {
            Bundle args = new Bundle();
            args.putString("moe.shizuku.privileged.api.intent.extra.PACKAGE", ctx.getPackageName());
            Bundle reply = ctx.getContentResolver().call(
                    Uri.parse("content://moe.shizuku.privileged.api.shizuku"),
                    "getBinder",
                    null,
                    args
            );
            if (reply != null) {
                reply.setClassLoader(BinderContainer.class.getClassLoader());
                BinderContainer bc = reply.getParcelable("moe.shizuku.privileged.api.intent.extra.BINDER");
                if (bc != null && bc.binder != null) {
                    onBinderReceived(bc.binder, ctx.getPackageName());
                    return;
                }
            }
        } catch (Throwable ignored) {}
        try {
            Bundle reply = ctx.getContentResolver().call(
                    Uri.parse("content://moe.shizuku.privileged.api.shizuku"),
                    "sendBinder",
                    ctx.getPackageName(),
                    null
            );
            if (reply != null) {
                reply.setClassLoader(BinderContainer.class.getClassLoader());
                BinderContainer bc = reply.getParcelable("moe.shizuku.privileged.api.intent.extra.BINDER");
                if (bc != null && bc.binder != null) {
                    onBinderReceived(bc.binder, ctx.getPackageName());
                }
            }
        } catch (Throwable ignored) {}
    }

    /** 绑定原生 Shizuku UserService，启用零轮询 IClipboard 事件推送与高速 IPC。 */
    public static void bindUserService(Context ctx, ClipChangeListener listener) {
        if (listener != null) activeClipListener = listener;
        if (ctx == null || !isRunning() || !hasPermission()) return;
        if (isUserServiceBound()) {
            try {
                if (activeClipListener != null && !clipEventActive) {
                    clipEventActive = userService.registerClipCallback(CLIP_CB_STUB);
                }
            } catch (Throwable ignored) {}
            return;
        }
        try {
            String pkg = ctx.getPackageName();
            Bundle args = new Bundle();
            args.putParcelable("shizuku:user-service-arg-component", new ComponentName(pkg, AuraUserService.class.getName()));
            args.putString("shizuku:user-service-arg-tag", "AuraUserService");
            args.putString("shizuku:user-service-arg-process-name", pkg + ":aura_us");
            args.putInt("shizuku:user-service-arg-version-code", USER_SERVICE_VERSION);
            args.putBoolean("shizuku:user-service-arg-daemon", true);
            args.putBoolean("shizuku:user-service-arg-debuggable", false);
            service.addUserService(USER_SVC_CONN, args);
        } catch (Throwable ignored) {}
    }

    public static String readClipboardUserService() {
        if (!isUserServiceBound()) return null;
        try {
            return userService.readClipboard();
        } catch (Throwable ignored) {
            return null;
        }
    }

    public static boolean writeClipboardUserService(String text) {
        if (!isUserServiceBound() || text == null || text.isEmpty()) return false;
        try {
            return userService.writeClipboard(text);
        } catch (Throwable ignored) {
            return false;
        }
    }

    public static String execUserService(String cmd) {
        if (!isUserServiceBound() || cmd == null || cmd.isEmpty()) return null;
        try {
            return userService.execShell(cmd);
        } catch (Throwable ignored) {
            return null;
        }
    }

    public static boolean hasPermission() {
        if (!isRunning()) return false;
        try {
            permissionGranted = service.checkSelfPermission();
        } catch (Throwable ignored) {}
        return permissionGranted;
    }

    public static int getUid() {
        if (!isRunning()) return -1;
        if (serverUid < 0) {
            try { serverUid = service.getUid(); } catch (Throwable ignored) {}
        }
        return serverUid;
    }

    public static boolean requestPermission(int requestCode) {
        if (!isRunning()) return false;
        try {
            service.requestPermission(requestCode);
            return true;
        } catch (Throwable t) {
            return false;
        }
    }

    public static String execShell(String cmd, int timeoutMs) {
        String fast = execUserService(cmd);
        if (fast != null) return fast;
        if (!isRunning() || !hasPermission() || cmd == null || cmd.isEmpty()) return null;
        IRemoteProcess proc = null;
        try {
            proc = service.newProcess(new String[]{"sh", "-c", cmd}, null, null);
            if (proc == null) return null;
            final ParcelFileDescriptor pfd = proc.getInputStream();
            final ByteArrayOutputStream bos = new ByteArrayOutputStream();
            Thread reader = null;
            if (pfd != null) {
                reader = new Thread(() -> {
                    try (InputStream is = new ParcelFileDescriptor.AutoCloseInputStream(pfd)) {
                        byte[] buf = new byte[4096];
                        int n;
                        while ((n = is.read(buf)) >= 0) bos.write(buf, 0, n);
                    } catch (Throwable ignored) {}
                }, "shizuku-read");
                reader.start();
            }
            long deadline = System.currentTimeMillis() + Math.max(500, timeoutMs);
            try {
                while (proc.alive() && System.currentTimeMillis() < deadline) Thread.sleep(25);
            } catch (Throwable ignored) {}
            if (reader != null) {
                try { reader.join(400); } catch (Throwable ignored) {}
            }
            try { if (proc.alive()) proc.destroy(); } catch (Throwable ignored) {}
            return bos.toString("UTF-8");
        } catch (Throwable t) {
            return null;
        } finally {
            if (proc != null) {
                try { proc.destroy(); } catch (Throwable ignored) {}
            }
        }
    }
}
