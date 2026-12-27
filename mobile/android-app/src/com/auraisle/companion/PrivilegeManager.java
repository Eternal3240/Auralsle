package com.auraisle.companion;

import android.content.Context;
import android.os.Process;

import java.io.ByteArrayOutputStream;
import java.io.InputStream;
import java.util.concurrent.TimeUnit;

/**
 * 轻量特权助手（Root(su) 与 Shizuku）。
 * 状态持久化在 Prefs，避免杀后台冷启动后归零；不执行高频 dumpsys notification 轮询。
 */
public final class PrivilegeManager {
    public static final String PKG = "com.auraisle.companion";
    public static final String LISTENER_COMP = PKG + "/com.auraisle.companion.AuraNotificationListener";
    private static final String[] KEEPALIVE_CMDS = new String[]{
            "dumpsys deviceidle whitelist +" + PKG,
            "cmd appops set " + PKG + " RUN_IN_BACKGROUND allow",
            "cmd appops set " + PKG + " RUN_ANY_IN_BACKGROUND allow",
            "cmd appops set " + PKG + " START_FOREGROUND allow",
            "cmd appops set " + PKG + " AUTO_START allow",
            "am set-standby-bucket " + PKG + " active",
            "cmd notification allow_listener " + LISTENER_COMP
    };

    public static final class Status {
        public final boolean rootSuAvailable;
        public final boolean shizukuInstalled;
        public final boolean shizukuRunning;
        public final boolean shizukuPermitted;
        public final int shizukuUid;

        public Status(boolean rootSuAvailable, boolean shizukuInstalled,
                      boolean shizukuRunning, boolean shizukuPermitted, int shizukuUid) {
            this.rootSuAvailable = rootSuAvailable;
            this.shizukuInstalled = shizukuInstalled;
            this.shizukuRunning = shizukuRunning;
            this.shizukuPermitted = shizukuPermitted;
            this.shizukuUid = shizukuUid;
        }

        public boolean hasAnyPrivilege() {
            return rootSuAvailable || (shizukuRunning && shizukuPermitted);
        }
    }

    private static volatile Prefs appPrefs;
    private static volatile Boolean cachedSu = null;
    private static volatile long cachedSuAt = 0L;

    private PrivilegeManager() {}

    public static void init(Context ctx) {
        if (ctx != null && appPrefs == null) {
            appPrefs = new Prefs(ctx.getApplicationContext());
            if (appPrefs.isRootGrantedCached() && cachedSu == null) {
                cachedSu = true;
            }
        }
    }

    public static Status probe(Context ctx, boolean allowSuExec) {
        init(ctx);
        boolean suOk = allowSuExec ? probeRootSu() : (Boolean.TRUE.equals(cachedSu) || (appPrefs != null && appPrefs.isRootGrantedCached()));
        boolean shInstalled = ShizukuClient.isInstalled(ctx);
        boolean shRun = ShizukuClient.isRunning();
        boolean shPerm = shRun && ShizukuClient.hasPermission();
        int shUid = shRun ? ShizukuClient.getUid() : -1;
        return new Status(suOk, shInstalled, shRun, shPerm, shUid);
    }

    public static boolean hasCachedPrivilege() {
        return Boolean.TRUE.equals(cachedSu)
                || (appPrefs != null && appPrefs.isRootGrantedCached())
                || (ShizukuClient.isRunning() && ShizukuClient.hasPermission());
    }

    public static boolean probeRootSuNow() {
        cachedSu = null;
        cachedSuAt = 0L;
        return probeRootSu();
    }

    private static boolean probeRootSu() {
        long now = System.currentTimeMillis();
        Boolean prev = cachedSu;
        if (prev != null && now - cachedSuAt < 60_000L && cachedSuAt > 0L) {
            return prev;
        }
        String out = runSuCommand("id", 1800);
        boolean ok = out != null && out.contains("uid=0");
        cachedSu = ok;
        cachedSuAt = now;
        if (appPrefs != null) {
            appPrefs.setRootGrantedCached(ok);
        }
        return ok;
    }

    public static String execPrivileged(String cmd, int timeoutMs) {
        if (ShizukuClient.isRunning() && ShizukuClient.hasPermission()) {
            String out = ShizukuClient.execShell(cmd, timeoutMs);
            if (out != null) return out;
        }
        if (probeRootSu()) {
            return runSuCommand(cmd, timeoutMs);
        }
        return null;
    }

    public static String applyKeepAlive(Context ctx) {
        init(ctx);
        String joined = joinCmds(KEEPALIVE_CMDS);
        if (ShizukuClient.isRunning() && ShizukuClient.hasPermission()) {
            String out = ShizukuClient.execShell(joined, 6000);
            if (out != null) return "已通过 Shizuku 应用后台保活与通知监听授权 ✓";
        }
        if (probeRootSu()) {
            String out = runSuCommand(joined, 6000);
            if (out != null) return "已通过 Root (su) 应用后台保活与通知监听授权 ✓";
        }
        return null;
    }

    public static void restartForegroundServicePrivileged() {
        String cmd = "am start-foreground-service -n " + PKG + "/.AuraForegroundService 2>/dev/null"
                + " || am startservice -n " + PKG + "/.AuraForegroundService 2>/dev/null";
        execPrivileged(cmd, 3000);
    }

    /** 仅在用户点击「修复网络策略」时执行的安全无破坏性网络策略放行。 */
    public static String repairNetworkPolicy(Context ctx) {
        init(ctx);
        int uid = Process.myUid();
        String[] cmds = new String[]{
                "cmd netpolicy remove restrict-background-blacklist " + uid,
                "dumpsys deviceidle whitelist +" + PKG,
                "cmd appops set " + PKG + " RUN_IN_BACKGROUND allow",
                "cmd appops set " + PKG + " RUN_ANY_IN_BACKGROUND allow"
        };
        String out = execPrivileged(joinCmds(cmds) + "; id -G " + uid + " 2>/dev/null; cmd netpolicy list restrict-background-blacklist 2>/dev/null", 6000);
        if (out == null) return null;
        String trimmed = out.trim();
        if (trimmed.length() > 140) trimmed = trimmed.substring(0, 140) + "…";
        return "已尝试放行 UID " + uid + " 网络策略 ✓" + (trimmed.isEmpty() ? "" : ("\n" + trimmed));
    }

    public static boolean pushClipboardViaPrivilege(Prefs prefs) {
        String clip = readClipboardPrivileged();
        if (clip != null && !clip.isEmpty() && prefs != null && prefs.hasConnection()) {
            return AuraClient.postClipboardText(prefs, clip);
        }
        return false;
    }

    public static String readClipboardPrivileged() {
        String viaUs = ShizukuClient.readClipboardUserService();
        if (viaUs != null && !viaUs.isEmpty()) {
            return viaUs;
        }
        String out = execPrivileged("cmd clipboard get 2>/dev/null", 2000);
        if (out != null && !out.trim().isEmpty() && !out.contains("Unknown command")) {
            return out.trim();
        }
        return null;
    }

    public static boolean writeClipboardPrivileged(String text) {
        if (text == null || text.isEmpty()) return false;
        if (ShizukuClient.writeClipboardUserService(text)) return true;
        if (!hasCachedPrivilege()) return false;
        String safe = text.replace("'", "'\"'\"'");
        String out = execPrivileged("cmd clipboard set -- '" + safe + "' 2>/dev/null || cmd clipboard set '" + safe + "' 2>/dev/null", 2000);
        return out != null && !out.contains("Unknown command");
    }

    public static String runSuCommand(String cmd, int timeoutMs) {
        String[] suBins = new String[]{"su", "/data/adb/ksu/bin/su", "/system/bin/su"};
        for (String bin : suBins) {
            String res = execSuBin(bin, cmd, timeoutMs);
            if (res != null) return res;
        }
        return null;
    }

    private static String execSuBin(String bin, String cmd, int timeoutMs) {
        java.lang.Process p = null;
        try {
            p = Runtime.getRuntime().exec(new String[]{bin, "-c", cmd});
            final InputStream is = p.getInputStream();
            final ByteArrayOutputStream bos = new ByteArrayOutputStream();
            Thread reader = new Thread(() -> {
                try {
                    byte[] buf = new byte[4096];
                    int n;
                    while ((n = is.read(buf)) >= 0) bos.write(buf, 0, n);
                } catch (Throwable ignored) {}
            }, "su-read");
            reader.start();
            boolean finished = p.waitFor(Math.max(500, timeoutMs), TimeUnit.MILLISECONDS);
            if (!finished) {
                p.destroyForcibly();
                return null;
            }
            try { reader.join(300); } catch (Throwable ignored) {}
            if (p.exitValue() != 0 && bos.size() == 0) return null;
            return bos.toString("UTF-8");
        } catch (Throwable t) {
            return null;
        } finally {
            if (p != null) {
                try { p.destroy(); } catch (Throwable ignored) {}
            }
        }
    }

    private static String joinCmds(String[] cmds) {
        StringBuilder sb = new StringBuilder();
        for (int i = 0; i < cmds.length; i++) {
            if (i > 0) sb.append("; ");
            sb.append(cmds[i]).append(" 2>/dev/null");
        }
        return sb.toString();
    }
}
