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
    private static final String WD_SENTINEL = "/data/local/tmp/auraisle_wd.run";
    private static final String WD_PIDFILE = "/data/local/tmp/auraisle_wd.pid";
    private static final String[] KEEPALIVE_CMDS = new String[]{
            "dumpsys deviceidle whitelist +" + PKG,
            "cmd appops set " + PKG + " RUN_IN_BACKGROUND allow",
            "cmd appops set " + PKG + " RUN_ANY_IN_BACKGROUND allow",
            "cmd appops set " + PKG + " START_FOREGROUND allow",
            "cmd appops set " + PKG + " WAKE_LOCK allow",
            "cmd appops set " + PKG + " AUTO_START allow",
            "cmd appops set " + PKG + " READ_CLIPBOARD_IN_BACKGROUND allow",
            "cmd appops set " + PKG + " WRITE_CLIPBOARD_IN_BACKGROUND allow",
            "cmd appops set " + PKG + " PROJECT_MEDIA allow",
            "cmd appops set " + PKG + " SYSTEM_EXEMPT_FROM_SUSPENSION allow",
            "cmd appops set " + PKG + " SYSTEM_EXEMPT_FROM_HIBERNATION allow",
            "cmd appops set " + PKG + " SYSTEM_EXEMPT_FROM_POWER_RESTRICTIONS allow",
            "cmd appops set " + PKG + " SYSTEM_EXEMPT_FROM_ACTIVITY_BG_START_RESTRICTION allow",
            "am set-standby-bucket " + PKG + " exempted || am set-standby-bucket " + PKG + " active",
            "pm set-app-standby-bucket --user 0 " + PKG + " 5",
            "am set-inactive " + PKG + " false",
            "cmd activity set-bg-restriction-level --user 0 " + PKG + " unrestricted",
            "cmd notification allow_listener " + LISTENER_COMP,
            "dumpsys oplus_hans unfreeze " + PKG
    };
    private static volatile boolean bgClipAllowedAttempted = false;
    private static volatile boolean bgClipAllowedOk = false;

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
            String out = ShizukuClient.execShell(joined, 7000);
            if (out != null) {
                bgClipAllowedAttempted = true;
                bgClipAllowedOk = true;
                if (probeRootSu()) {
                    hardenProcessOomRoot();
                    startRootWatchdog(ctx);
                    return "已通过 Shizuku + Root 写入全量豁免、OOM -800 与守护 ✓";
                }
                return "已通过 Shizuku 应用后台保活与后台剪贴板授权 ✓";
            }
        }
        if (probeRootSu()) {
            String out = runSuCommand(joined, 7000);
            if (out != null) {
                bgClipAllowedAttempted = true;
                bgClipAllowedOk = true;
                hardenProcessOomRoot();
                startRootWatchdog(ctx);
                return "已通过 Root (su) 写入全量豁免、OOM -800 与单例守护 ✓";
            }
        }
        return null;
    }

    /** 启动后静默授权后台剪贴板读写（仅尝试一次），使复制网址无需打开 App 即刻同步到电脑。 */
    public static void ensureBackgroundClipboardAllowed(Context ctx) {
        init(ctx);
        if (bgClipAllowedAttempted || !hasCachedPrivilege()) return;
        bgClipAllowedAttempted = true;
        String cmd = "cmd appops set " + PKG + " READ_CLIPBOARD_IN_BACKGROUND allow 2>/dev/null; "
                + "cmd appops set " + PKG + " WRITE_CLIPBOARD_IN_BACKGROUND allow 2>/dev/null; echo OK";
        String out = execPrivileged(cmd, 3500);
        bgClipAllowedOk = out != null && out.contains("OK");
    }

    public static boolean isBackgroundClipboardAllowed() {
        return bgClipAllowedOk;
    }

    /** 将本进程 oom_score_adj 压至 -800（高优先级安全档，非 -1000），降低 LMK/Athena 误杀率。 */
    public static boolean hardenProcessOomRoot() {
        if (!probeRootSu()) return false;
        int pid = Process.myPid();
        String out = runSuCommand(
                "echo -800 > /proc/" + pid + "/oom_score_adj 2>/dev/null; cat /proc/" + pid + "/oom_score_adj 2>/dev/null",
                2000
        );
        return out != null && out.trim().startsWith("-");
    }

    public static String readProcessOomAdj() {
        try {
            java.io.BufferedReader br = new java.io.BufferedReader(
                    new java.io.FileReader("/proc/" + Process.myPid() + "/oom_score_adj"));
            String line = br.readLine();
            br.close();
            return line == null ? "?" : line.trim();
        } catch (Throwable ignored) {
            return "?";
        }
    }

    /** 启动单例轻量 Root 守护（15s 休眠零 CPU，自动解冻 cgroup.freeze、回写 OOM -800 并在被杀后拉起服务）。 */
    public static void startRootWatchdog(Context ctx) {
        init(ctx);
        if (!probeRootSu()) return;
        String script = "if [ -f " + WD_PIDFILE + " ]; then old=$(cat " + WD_PIDFILE + " 2>/dev/null); "
                + "if [ -n \"$old\" ]; then kill -9 \"$old\" 2>/dev/null; fi; fi; "
                + "echo 1 > " + WD_SENTINEL + "; "
                + "nohup sh -c 'echo $$ > " + WD_PIDFILE + "; "
                + "while [ -f " + WD_SENTINEL + " ]; do "
                + "pid=$(pidof " + PKG + " 2>/dev/null | awk \"{print \\$1}\"); "
                + "if [ -z \"$pid\" ]; then "
                + "am start-foreground-service -n " + PKG + "/.AuraForegroundService >/dev/null 2>&1 "
                + "|| am startservice -n " + PKG + "/.AuraForegroundService >/dev/null 2>&1; "
                + "else "
                + "adj=$(cat /proc/$pid/oom_score_adj 2>/dev/null || echo 0); "
                + "if [ \"$adj\" -gt -500 ] 2>/dev/null; then echo -800 > /proc/$pid/oom_score_adj 2>/dev/null; fi; "
                + "for f in /sys/fs/cgroup/uid_*/pid_$pid/cgroup.freeze; do "
                + "if [ -f \"$f\" ] && [ \"$(cat \"$f\" 2>/dev/null)\" = \"1\" ]; then echo 0 > \"$f\" 2>/dev/null; fi; "
                + "done; "
                + "fi; "
                + "sleep 15; "
                + "done; rm -f " + WD_PIDFILE + "' >/dev/null 2>&1 &";
        runSuCommand(script, 3000);
    }

    public static void stopRootWatchdog() {
        if (!hasCachedPrivilege()) return;
        String cmd = "rm -f " + WD_SENTINEL + "; "
                + "if [ -f " + WD_PIDFILE + " ]; then old=$(cat " + WD_PIDFILE + " 2>/dev/null); "
                + "if [ -n \"$old\" ]; then kill \"$old\" 2>/dev/null; fi; rm -f " + WD_PIDFILE + "; fi";
        runSuCommand(cmd, 2500);
    }

    public static boolean isRootWatchdogRunning() {
        if (!Boolean.TRUE.equals(cachedSu) && (appPrefs == null || !appPrefs.isRootGrantedCached())) return false;
        String out = runSuCommand(
                "if [ -f " + WD_SENTINEL + " ] && [ -f " + WD_PIDFILE + " ]; then "
                        + "p=$(cat " + WD_PIDFILE + " 2>/dev/null); "
                        + "if [ -n \"$p\" ] && [ -d \"/proc/$p\" ]; then echo ON; fi; fi",
                1500
        );
        return out != null && out.contains("ON");
    }

    public static String readKeepAliveDiagSummary(Context ctx) {
        init(ctx);
        String oom = readProcessOomAdj();
        boolean wd = isRootWatchdogRunning();
        String clipMode = RootClipboardBridge.isClipEventActive()
                ? "Root 实时 ✓"
                : ShizukuClient.isClipEventActive()
                ? "Shizuku 实时 ✓"
                : (bgClipAllowedOk ? "AppOps 已放行" : "AppOps ○");
        return "OOM " + oom
                + " · Root守护 " + (wd ? "✓" : "○")
                + " · 后台剪贴板 " + clipMode;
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
        return readClipboardPrivileged(null);
    }

    public static String readClipboardPrivileged(android.content.ClipboardManager fallbackMgr) {
        String viaUs = ShizukuClient.readClipboardUserService();
        if (viaUs != null && !viaUs.isEmpty()) {
            return viaUs;
        }
        if (bgClipAllowedOk && fallbackMgr != null) {
            try {
                if (fallbackMgr.hasPrimaryClip()) {
                    android.content.ClipData cd = fallbackMgr.getPrimaryClip();
                    if (cd != null && cd.getItemCount() > 0) {
                        CharSequence cs = cd.getItemAt(0).getText();
                        if (cs != null && cs.length() > 0) return cs.toString();
                    }
                }
            } catch (Throwable ignored) {}
        }
        return null;
    }

    public static boolean writeClipboardPrivileged(String text) {
        if (text == null || text.isEmpty()) return false;
        if (RootClipboardBridge.writeClipboard(text)) return true;
        return ShizukuClient.writeClipboardUserService(text);
    }

    /** 第 4 级媒体会话兜底：通过 Root / Shizuku 解析 `dumpsys media_session`（无通知使用权或关通知转发也 100% 生效）。 */
    public static org.json.JSONObject captureActiveMediaViaShell() {
        if (!hasCachedPrivilege()) return null;
        String out = execPrivileged("dumpsys media_session 2>/dev/null", 1500);
        if (out == null || out.isEmpty()) return null;
        try {
            String bestTitle = "", bestArtist = "", bestAlbum = "";
            boolean bestPlaying = false;
            long bestPosMs = 0L;
            boolean foundPlaying = false;

            boolean curPlaying = false;
            long curPosMs = 0L;
            float curSpeed = 1.0f;
            long curUpdatedMs = 0L;
            String curDesc = null;
            String[] lines = out.split("\\r?\\n");
            for (String raw : lines) {
                String line = raw.trim();
                if (line.startsWith("state=PlaybackState")) {
                    int brace = line.indexOf('{');
                    String stTok = "";
                    if (brace >= 0) {
                        int stPos = line.indexOf("state=", brace);
                        if (stPos >= 0) {
                            int end = stPos + 6;
                            while (end < line.length() && line.charAt(end) != ',' && line.charAt(end) != '}') end++;
                            stTok = line.substring(stPos + 6, end).trim().toUpperCase(java.util.Locale.US);
                        }
                    }
                    curPlaying = stTok.contains("PLAYING") || stTok.contains("BUFFERING")
                            || "3".equals(stTok) || "6".equals(stTok);
                    int pPos = line.indexOf("position=");
                    curPosMs = 0L;
                    if (pPos >= 0) {
                        int end = pPos + 9;
                        while (end < line.length() && (Character.isDigit(line.charAt(end)) || line.charAt(end) == '-')) end++;
                        try { curPosMs = Math.max(0L, Long.parseLong(line.substring(pPos + 9, end))); } catch (Throwable ignored) {}
                    }
                    curSpeed = 1.0f;
                    int spPos = line.indexOf("speed=");
                    if (spPos >= 0) {
                        int end = spPos + 6;
                        while (end < line.length() && (Character.isDigit(line.charAt(end)) || line.charAt(end) == '.' || line.charAt(end) == '-')) end++;
                        try {
                            float sp = Float.parseFloat(line.substring(spPos + 6, end));
                            if (sp > 0f && sp <= 4f) curSpeed = sp;
                        } catch (Throwable ignored) {}
                    }
                    curUpdatedMs = 0L;
                    int upPos = line.indexOf("updated=");
                    if (upPos >= 0) {
                        int end = upPos + 8;
                        while (end < line.length() && (Character.isDigit(line.charAt(end)) || line.charAt(end) == '-')) end++;
                        try { curUpdatedMs = Math.max(0L, Long.parseLong(line.substring(upPos + 8, end))); } catch (Throwable ignored) {}
                    }
                    if (curPlaying && curUpdatedMs > 0L) {
                        long delta = android.os.SystemClock.elapsedRealtime() - curUpdatedMs;
                        if (delta > 0L && delta < 3_600_000L) {
                            curPosMs += Math.round(delta * curSpeed);
                        }
                    }
                } else if (line.contains("metadata:") && line.contains("description=")) {
                    int dPos = line.indexOf("description=");
                    curDesc = line.substring(dPos + 12).trim();
                    if (!curDesc.isEmpty() && !"null".equalsIgnoreCase(curDesc)) {
                        String[] parts = curDesc.split(",", 3);
                        String t = parts.length > 0 ? parts[0].trim() : "";
                        String a = parts.length > 1 ? parts[1].trim() : "";
                        String al = parts.length > 2 ? parts[2].trim() : "";
                        if ("null".equalsIgnoreCase(a)) a = "";
                        if ("null".equalsIgnoreCase(al)) al = "";
                        if (!t.isEmpty() && !"null".equalsIgnoreCase(t)) {
                            if (curPlaying && !foundPlaying) {
                                bestTitle = t; bestArtist = a; bestAlbum = al;
                                bestPlaying = true; bestPosMs = curPosMs;
                                foundPlaying = true;
                            } else if (bestTitle.isEmpty()) {
                                bestTitle = t; bestArtist = a; bestAlbum = al;
                                bestPlaying = curPlaying; bestPosMs = curPosMs;
                            }
                        }
                    }
                }
            }
            if (bestTitle.isEmpty()) return null;
            org.json.JSONObject obj = new org.json.JSONObject();
            obj.put("source_device", android.os.Build.MODEL == null ? "Android" : android.os.Build.MODEL);
            obj.put("title", bestTitle);
            obj.put("artist", bestArtist);
            obj.put("album", bestAlbum);
            obj.put("playing", bestPlaying);
            obj.put("position_secs", bestPosMs / 1000.0);
            obj.put("duration_secs", 0.0);
            obj.put("cover_hash", "");
            obj.put("updated_unix_ms", System.currentTimeMillis());
            return obj;
        } catch (Throwable ignored) {
            return null;
        }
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
