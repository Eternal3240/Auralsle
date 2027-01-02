package com.auraisle.companion;

import android.content.Context;
import android.content.SharedPreferences;
import android.os.Build;

import org.json.JSONArray;
import org.json.JSONObject;

import java.util.ArrayList;
import java.util.Iterator;
import java.util.List;

public final class Prefs {
    private static final String NAME = "auraisle_companion";
    private final SharedPreferences sp;

    public static final class SavedPc {
        public final String name;
        public final String host;
        public final int port;
        public final String token;
        public final boolean trusted;
        public final long lastSeen;
        public final String deviceId;
        public final String fingerprint;
        public final String macAddr;
        public final boolean syncEnabled;
        public final String altHosts;

        public SavedPc(String name, String host, int port, String token, boolean trusted, long lastSeen) {
            this(name, host, port, token, trusted, lastSeen, "", "", "", true, "");
        }

        public SavedPc(String name, String host, int port, String token, boolean trusted, long lastSeen, String deviceId, String fingerprint) {
            this(name, host, port, token, trusted, lastSeen, deviceId, fingerprint, "", true, "");
        }

        public SavedPc(String name, String host, int port, String token, boolean trusted, long lastSeen, String deviceId, String fingerprint, String macAddr) {
            this(name, host, port, token, trusted, lastSeen, deviceId, fingerprint, macAddr, true, "");
        }

        public SavedPc(String name, String host, int port, String token, boolean trusted, long lastSeen, String deviceId, String fingerprint, String macAddr, boolean syncEnabled) {
            this(name, host, port, token, trusted, lastSeen, deviceId, fingerprint, macAddr, syncEnabled, "");
        }

        public SavedPc(String name, String host, int port, String token, boolean trusted, long lastSeen, String deviceId, String fingerprint, String macAddr, boolean syncEnabled, String altHosts) {
            this.name = name == null || name.isEmpty() ? host : name;
            this.host = host;
            this.port = port > 0 ? port : 45822;
            this.token = token == null ? "" : token;
            this.trusted = trusted;
            this.lastSeen = lastSeen;
            this.deviceId = deviceId == null ? "" : deviceId;
            this.fingerprint = fingerprint == null ? "" : fingerprint;
            this.macAddr = macAddr == null ? "" : macAddr;
            this.syncEnabled = syncEnabled;
            this.altHosts = altHosts == null ? "" : altHosts;
        }

        public List<String> allCandidateHosts() {
            List<String> out = new ArrayList<>();
            if (host != null && !host.trim().isEmpty()) out.add(host.trim());
            if (altHosts != null && !altHosts.trim().isEmpty()) {
                for (String part : altHosts.split(",")) {
                    String h = part.trim();
                    if (!h.isEmpty() && !out.contains(h)) out.add(h);
                }
            }
            return out;
        }

        public String stableKey() {
            if (deviceId != null && !deviceId.isEmpty()) return deviceId;
            return host + ":" + port;
        }
    }

    public static final class ReceivedFile {
        public final String name;
        public final String uri;
        public final long size;
        public final String mime;
        public final long timestamp;

        public ReceivedFile(String name, String uri, long size, String mime, long timestamp) {
            this.name = name == null ? "file" : name;
            this.uri = uri == null ? "" : uri;
            this.size = Math.max(0L, size);
            this.mime = mime == null || mime.isEmpty() ? "application/octet-stream" : mime;
            this.timestamp = timestamp;
        }
    }

    public Prefs(Context ctx) {
        this.sp = ctx.getSharedPreferences(NAME, Context.MODE_PRIVATE);
    }

    private static String joinAltHosts(java.util.Collection<String> hosts) {
        StringBuilder sb = new StringBuilder();
        int cnt = 0;
        for (String h : hosts) {
            if (h == null || h.trim().isEmpty()) continue;
            if (sb.length() > 0) sb.append(',');
            sb.append(h.trim());
            cnt++;
            if (cnt >= 4) break;
        }
        return sb.toString();
    }

    public String getSavedUnlockCredType(String key) {
        if (key == null || key.isEmpty()) return "pin";
        String v = sp.getString("unlock_cred_type_" + key, "pin");
        return "password".equals(v) ? "password" : "pin";
    }

    public void setSavedUnlockCredType(String key, String credType) {
        if (key == null || key.isEmpty()) return;
        String norm = "password".equals(credType) ? "password" : "pin";
        sp.edit().putString("unlock_cred_type_" + key, norm).commit();
    }

    public String getSavedUnlockSecret(String key, String credType) {
        if (key == null || key.isEmpty()) return "";
        String prefix = "pin".equals(credType) ? "unlock_pin_" : "unlock_pwd_";
        return sp.getString(prefix + key, "");
    }

    public void setSavedUnlockSecret(String key, String credType, String secret) {
        if (key == null || key.isEmpty()) return;
        String prefix = "pin".equals(credType) ? "unlock_pin_" : "unlock_pwd_";
        if (secret == null || secret.isEmpty()) sp.edit().remove(prefix + key).commit();
        else sp.edit().putString(prefix + key, secret).commit();
    }

    public String getSavedUnlockPwd(String key) {
        return getSavedUnlockSecret(key, "password");
    }

    public void setSavedUnlockPwd(String key, String pwd) {
        setSavedUnlockSecret(key, "password", pwd);
    }

    public String getHost() { return sp.getString("host", "").trim(); }
    public void setHost(String v) { sp.edit().putString("host", v == null ? "" : v.trim()).commit(); }

    public int getPort() { return sp.getInt("port", 45822); }
    public void setPort(int v) { sp.edit().putInt("port", v > 0 ? v : 45822).commit(); }

    public String getToken() { return sp.getString("token", ""); }
    public void setToken(String v) { sp.edit().putString("token", v == null ? "" : v.trim()).commit(); }

    public String getPcName() { return sp.getString("pc_name", "灵屿电脑"); }
    public void setPcName(String v) { sp.edit().putString("pc_name", v == null ? "灵屿电脑" : v).commit(); }

    public String getPcDeviceId() { return sp.getString("pc_device_id", ""); }
    public void setPcDeviceId(String v) { sp.edit().putString("pc_device_id", v == null ? "" : v.trim()).commit(); }

    public String getPcFingerprint() { return sp.getString("pc_fingerprint", ""); }
    public void setPcFingerprint(String v) { sp.edit().putString("pc_fingerprint", v == null ? "" : v.trim()).commit(); }

    public String getPcMac() { return sp.getString("pc_mac", ""); }
    public void setPcMac(String v) { sp.edit().putString("pc_mac", v == null ? "" : v.trim().toUpperCase(java.util.Locale.US)).commit(); }

    public boolean isShakeHighFive() { return sp.getBoolean("shake_highfive", true); }
    public void setShakeHighFive(boolean v) { sp.edit().putBoolean("shake_highfive", v).commit(); }

    public String getDeviceName() {
        String def = Build.MODEL != null && !Build.MODEL.isEmpty() ? Build.MODEL : "Android 手机";
        return sp.getString("device_name", def);
    }
    public void setDeviceName(String v) { sp.edit().putString("device_name", v).commit(); }

    public boolean isTrusted() { return sp.getBoolean("trusted", false); }
    public void setTrusted(boolean v) { sp.edit().putBoolean("trusted", v).commit(); }

    public boolean isServiceEnabled() { return sp.getBoolean("svc_on", true); }
    public void setServiceEnabled(boolean v) { sp.edit().putBoolean("svc_on", v).commit(); }

    public boolean isNotifEnabled() { return sp.getBoolean("notif_on", true); }
    public void setNotifEnabled(boolean v) { sp.edit().putBoolean("notif_on", v).commit(); }

    /** 0 = 仅微信/QQ/短信验证码，1 = 全部通知 */
    public int getNotifMode() { return sp.getInt("notif_mode", 0); }
    public void setNotifMode(int v) { sp.edit().putInt("notif_mode", v).commit(); }

    public boolean isBatterySync() { return sp.getBoolean("bat_sync", true); }
    public void setBatterySync(boolean v) { sp.edit().putBoolean("bat_sync", v).commit(); }

    public boolean isAutoCopyClip() { return sp.getBoolean("auto_copy_clip", true); }
    public void setAutoCopyClip(boolean v) { sp.edit().putBoolean("auto_copy_clip", v).commit(); }

    public boolean isBidirectionalClip() { return sp.getBoolean("bi_clip_sync", true); }
    public void setBidirectionalClip(boolean v) { sp.edit().putBoolean("bi_clip_sync", v).commit(); }

    public boolean isAutoRecvFiles() { return sp.getBoolean("auto_recv_files", true); }
    public void setAutoRecvFiles(boolean v) { sp.edit().putBoolean("auto_recv_files", v).commit(); }

    public boolean isE2eeEnabled() { return sp.getBoolean("e2ee_on", true); }
    public void setE2eeEnabled(boolean v) { sp.edit().putBoolean("e2ee_on", v).commit(); }

    public boolean isAutoPushScreenshots() { return sp.getBoolean("auto_push_shots", false); }
    public void setAutoPushScreenshots(boolean v) { sp.edit().putBoolean("auto_push_shots", v).commit(); }

    public boolean isDynamicColor() { return sp.getBoolean("dynamic_color", false); }
    public void setDynamicColor(boolean v) { sp.edit().putBoolean("dynamic_color", v).commit(); }

    public float getTouchpadSensitivity() { return sp.getFloat("tp_sens_v2", 0.95f); }
    public void setTouchpadSensitivity(float v) { sp.edit().putFloat("tp_sens_v2", Math.max(0.4f, Math.min(2.0f, v))).commit(); }

    public java.util.Set<String> getNotifBlockedPkgs() {
        java.util.Set<String> def = new java.util.HashSet<>();
        def.add("com.android.providers.downloads");
        def.add("com.oplus.battery");
        java.util.Set<String> raw = sp.getStringSet("notif_blocked_pkgs", null);
        return raw == null ? def : new java.util.HashSet<>(raw);
    }
    public void setNotifBlockedPkgs(java.util.Set<String> set) {
        sp.edit().putStringSet("notif_blocked_pkgs", set == null ? new java.util.HashSet<>() : new java.util.HashSet<>(set)).commit();
    }

    public synchronized void recordSeenNotifApp(String pkg, String label) {
        if (pkg == null || pkg.isEmpty()) return;
        try {
            JSONObject obj = new JSONObject(sp.getString("seen_notif_apps", "{}"));
            obj.put(pkg, label == null || label.isEmpty() ? pkg : label);
            while (obj.length() > 40) {
                Iterator<String> it = obj.keys();
                if (it.hasNext()) obj.remove(it.next());
                else break;
            }
            sp.edit().putString("seen_notif_apps", obj.toString()).commit();
        } catch (Throwable ignored) {}
    }

    public java.util.Map<String, String> getSeenNotifApps() {
        java.util.Map<String, String> map = new java.util.LinkedHashMap<>();
        try {
            JSONObject obj = new JSONObject(sp.getString("seen_notif_apps", "{}"));
            Iterator<String> it = obj.keys();
            while (it.hasNext()) {
                String k = it.next();
                map.put(k, obj.optString(k, k));
            }
        } catch (Throwable ignored) {}
        return map;
    }

    public boolean isDndSyncEnabled() { return sp.getBoolean("dnd_sync", true); }
    public void setDndSyncEnabled(boolean v) { sp.edit().putBoolean("dnd_sync", v).commit(); }

    public boolean isPcDndCached() { return sp.getBoolean("pc_dnd_cached", false); }
    public void setPcDndCached(boolean v) { sp.edit().putBoolean("pc_dnd_cached", v).commit(); }

    public boolean isPcDndCached(String key) {
        if (key == null || key.isEmpty()) return isPcDndCached();
        return sp.getBoolean("pc_dnd_" + key, isPcDndCached());
    }
    public void setPcDndCached(String key, boolean v) {
        if (key == null || key.isEmpty()) {
            setPcDndCached(v);
            return;
        }
        sp.edit().putBoolean("pc_dnd_" + key, v).commit();
    }

    public java.util.Set<String> getNotifAllowedPkgs() {
        if (!sp.contains("notif_allowed_pkgs")) {
            java.util.Set<String> def = new java.util.HashSet<>();
            def.add("com.tencent.mm");
            def.add("com.tencent.mobileqq");
            def.add("com.tencent.tim");
            def.add("com.tencent.qqlite");
            def.add("com.android.mms");
            def.add("com.google.android.apps.messaging");
            def.add("com.oplus.mms");
            def.add("com.coloros.mms");
            return def;
        }
        java.util.Set<String> raw = sp.getStringSet("notif_allowed_pkgs", null);
        return raw == null ? new java.util.HashSet<>() : new java.util.HashSet<>(raw);
    }
    public void setNotifAllowedPkgs(java.util.Set<String> set) {
        sp.edit().putStringSet("notif_allowed_pkgs", set == null ? new java.util.HashSet<>() : new java.util.HashSet<>(set)).commit();
    }

    public boolean isNotifShowSystemApps() { return sp.getBoolean("notif_show_sys_apps", false); }
    public void setNotifShowSystemApps(boolean v) { sp.edit().putBoolean("notif_show_sys_apps", v).commit(); }

    public boolean isAlwaysForwardOtp() { return sp.getBoolean("always_forward_otp", true); }
    public void setAlwaysForwardOtp(boolean v) { sp.edit().putBoolean("always_forward_otp", v).commit(); }

    public boolean isHideFromRecents() { return sp.getBoolean("hide_from_recents", false); }
    public void setHideFromRecents(boolean v) { sp.edit().putBoolean("hide_from_recents", v).commit(); }

    /** 0 = 列表，1 = 大图标，2 = 紧凑 */
    public int getClipViewMode() { return sp.getInt("clip_view_mode", 0); }
    public void setClipViewMode(int v) { sp.edit().putInt("clip_view_mode", Math.max(0, Math.min(2, v))).commit(); }

    /** 0 = 列表，1 = 大图标，2 = 紧凑 */
    public int getShelfViewMode() { return sp.getInt("shelf_view_mode", 0); }
    public void setShelfViewMode(int v) { sp.edit().putInt("shelf_view_mode", Math.max(0, Math.min(2, v))).commit(); }

    public boolean isNaturalScroll() { return sp.getBoolean("tp_natural_scroll", true); }
    public void setNaturalScroll(boolean v) { sp.edit().putBoolean("tp_natural_scroll", v).commit(); }

    public boolean isInlineTouchpadExpanded() { return sp.getBoolean("inline_tp_expanded", false); }
    public void setInlineTouchpadExpanded(boolean v) { sp.edit().putBoolean("inline_tp_expanded", v).commit(); }

    /** 实景控屏触控模式：0 = 原生触屏，1 = 精准触控板，2 = 直点鼠标 */
    public int getRemoteTouchMode() { return Math.max(0, Math.min(2, sp.getInt("remote_touch_mode", 0))); }
    public void setRemoteTouchMode(int mode) { sp.edit().putInt("remote_touch_mode", Math.max(0, Math.min(2, mode))).commit(); }

    public boolean isRootGrantedCached() { return sp.getBoolean("root_granted_cached", false); }
    public void setRootGrantedCached(boolean v) { sp.edit().putBoolean("root_granted_cached", v).commit(); }

    public String getCachedTelemetryJson() { return sp.getString("cached_telem_json", ""); }
    public void setCachedTelemetryJson(String json) {
        if (json != null) sp.edit().putString("cached_telem_json", json).commit();
    }

    public List<SavedPc> getSavedPcs() {
        List<SavedPc> list = new ArrayList<>();
        try {
            JSONArray arr = new JSONArray(sp.getString("saved_pcs", "[]"));
            for (int i = 0; i < arr.length(); i++) {
                JSONObject o = arr.optJSONObject(i);
                if (o == null) continue;
                String h = o.optString("host", "").trim();
                String tok = o.optString("token", "").trim();
                if (h.isEmpty() || tok.isEmpty()) continue;
                list.add(new SavedPc(
                        o.optString("name", h),
                        h,
                        o.optInt("port", 45822),
                        tok,
                        o.optBoolean("trusted", false),
                        o.optLong("last_seen", 0L),
                        o.optString("device_id", ""),
                        o.optString("fingerprint", ""),
                        o.optString("mac_addr", ""),
                        o.optBoolean("sync_enabled", true),
                        o.optString("alt_hosts", "")
                ));
            }
        } catch (Throwable ignored) {}
        return list;
    }

    public synchronized void upsertSavedPc(String name, String host, int port, String token, boolean trusted) {
        upsertSavedPc(name, host, port, token, trusted, getPcDeviceId(), getPcFingerprint(), getPcMac());
    }

    public synchronized void upsertSavedPc(String name, String host, int port, String token, boolean trusted, String deviceId, String fingerprint) {
        upsertSavedPc(name, host, port, token, trusted, deviceId, fingerprint, getPcMac());
    }

    public synchronized void upsertSavedPc(String name, String host, int port, String token, boolean trusted, String deviceId, String fingerprint, String macAddr) {
        if (host == null || host.trim().isEmpty() || token == null || token.trim().isEmpty()) return;
        String fh = host.trim();
        int fp = port > 0 ? port : 45822;
        String fid = deviceId == null ? "" : deviceId.trim();
        String fprint = fingerprint == null ? "" : fingerprint.trim();
        String fmac = macAddr == null ? "" : macAddr.trim().toUpperCase(java.util.Locale.US);
        List<SavedPc> list = getSavedPcs();
        boolean prevSync = true;
        java.util.LinkedHashSet<String> altSet = new java.util.LinkedHashSet<>();
        for (SavedPc p : list) {
            boolean sameEndpoint = p.host.equals(fh) && p.port == fp;
            boolean sameDevice = !fid.isEmpty() && fid.equals(p.deviceId);
            if (sameEndpoint || sameDevice) {
                prevSync = p.syncEnabled;
                if (p.host != null && !p.host.trim().isEmpty() && !p.host.trim().equals(fh)) {
                    altSet.add(p.host.trim());
                }
                for (String ah : p.allCandidateHosts()) {
                    if (!ah.equals(fh) && altSet.size() < 4) altSet.add(ah);
                }
                break;
            }
        }
        String altStr = joinAltHosts(altSet);
        List<SavedPc> next = new ArrayList<>();
        next.add(new SavedPc(name, fh, fp, token.trim(), trusted, System.currentTimeMillis(), fid, fprint, fmac, prevSync, altStr));
        for (SavedPc p : list) {
            boolean sameEndpoint = p.host.equals(fh) && p.port == fp;
            boolean sameDevice = !fid.isEmpty() && fid.equals(p.deviceId);
            if (sameEndpoint || sameDevice) continue;
            next.add(p);
            if (next.size() >= 8) break;
        }
        savePcList(next);
    }

    public synchronized void setSavedPcSyncEnabled(String host, int port, boolean enabled) {
        List<SavedPc> next = new ArrayList<>();
        for (SavedPc p : getSavedPcs()) {
            if (p.host.equals(host) && p.port == port) {
                next.add(new SavedPc(p.name, p.host, p.port, p.token, p.trusted, p.lastSeen, p.deviceId, p.fingerprint, p.macAddr, enabled, p.altHosts));
            } else {
                next.add(p);
            }
        }
        savePcList(next);
    }

    public synchronized void updateSavedPcFingerprint(String host, int port, String fp) {
        if (fp == null || fp.trim().isEmpty()) return;
        String clean = fp.trim();
        List<SavedPc> next = new ArrayList<>();
        for (SavedPc p : getSavedPcs()) {
            if (p.host.equals(host) && p.port == port) {
                next.add(new SavedPc(p.name, p.host, p.port, p.token, p.trusted, p.lastSeen, p.deviceId, clean, p.macAddr, p.syncEnabled, p.altHosts));
            } else {
                next.add(p);
            }
        }
        savePcList(next);
    }

    public synchronized void updateSavedPcMac(String host, int port, String mac) {
        if (mac == null || mac.trim().isEmpty()) return;
        String clean = mac.trim().toUpperCase(java.util.Locale.US);
        List<SavedPc> next = new ArrayList<>();
        for (SavedPc p : getSavedPcs()) {
            if (p.host.equals(host) && p.port == port) {
                next.add(new SavedPc(p.name, p.host, p.port, p.token, p.trusted, p.lastSeen, p.deviceId, p.fingerprint, clean, p.syncEnabled, p.altHosts));
            } else {
                next.add(p);
            }
        }
        savePcList(next);
    }

    /** 返回所有启用后台同步的已配对电脑（主控电脑排首位并自动补全）。 */
    public List<SavedPc> getSyncEnabledPcs() {
        List<SavedPc> out = new ArrayList<>();
        java.util.Set<String> keys = new java.util.HashSet<>();
        String curHost = getHost();
        int curPort = getPort();
        String curTok = getToken();
        if (!curHost.isEmpty() && !curTok.isEmpty()) {
            SavedPc curEntry = null;
            for (SavedPc p : getSavedPcs()) {
                if (p.host.equals(curHost) && p.port == curPort) {
                    curEntry = p;
                    break;
                }
            }
            if (curEntry == null) {
                curEntry = new SavedPc(getPcName(), curHost, curPort, curTok, isTrusted(), System.currentTimeMillis(), getPcDeviceId(), getPcFingerprint(), getPcMac(), true);
            }
            if (curEntry.syncEnabled) {
                out.add(curEntry);
                keys.add(curEntry.stableKey());
            }
        }
        for (SavedPc p : getSavedPcs()) {
            if (!p.syncEnabled || p.host.isEmpty() || p.token.isEmpty()) continue;
            if (keys.add(p.stableKey())) {
                out.add(p);
            }
        }
        return out;
    }

    public synchronized void removeSavedPc(String host, int port) {
        List<SavedPc> next = new ArrayList<>();
        for (SavedPc p : getSavedPcs()) {
            if (p.host.equals(host) && p.port == port) continue;
            next.add(p);
        }
        savePcList(next);
    }

    public void switchToSavedPc(SavedPc pc) {
        if (pc == null) return;
        setHost(pc.host);
        setPort(pc.port);
        setToken(pc.token);
        setPcName(pc.name);
        setTrusted(pc.trusted);
        setPcDeviceId(pc.deviceId);
        setPcFingerprint(pc.fingerprint);
        setPcMac(pc.macAddr);
    }

    private void savePcList(List<SavedPc> list) {
        JSONArray arr = new JSONArray();
        for (SavedPc p : list) {
            try {
                JSONObject o = new JSONObject();
                o.put("name", p.name);
                o.put("host", p.host);
                o.put("port", p.port);
                o.put("token", p.token);
                o.put("trusted", p.trusted);
                o.put("last_seen", p.lastSeen);
                o.put("device_id", p.deviceId);
                o.put("fingerprint", p.fingerprint);
                o.put("mac_addr", p.macAddr);
                o.put("sync_enabled", p.syncEnabled);
                o.put("alt_hosts", p.altHosts);
                arr.put(o);
            } catch (Throwable ignored) {}
        }
        sp.edit().putString("saved_pcs", arr.toString()).commit();
    }

    public List<ReceivedFile> getReceivedFiles() {
        List<ReceivedFile> list = new ArrayList<>();
        try {
            JSONArray arr = new JSONArray(sp.getString("received_files_hist", "[]"));
            for (int i = 0; i < arr.length(); i++) {
                JSONObject o = arr.optJSONObject(i);
                if (o == null) continue;
                String u = o.optString("uri", "");
                if (u.isEmpty()) continue;
                list.add(new ReceivedFile(
                        o.optString("name", "file"),
                        u,
                        o.optLong("size", 0L),
                        o.optString("mime", "application/octet-stream"),
                        o.optLong("ts", 0L)
                ));
            }
        } catch (Throwable ignored) {}
        return list;
    }

    public synchronized void addReceivedFile(String name, String uri, long size, String mime, long ts) {
        if (uri == null || uri.isEmpty()) return;
        List<ReceivedFile> next = new ArrayList<>();
        next.add(new ReceivedFile(name, uri, size, mime, ts));
        for (ReceivedFile f : getReceivedFiles()) {
            if (uri.equals(f.uri)) continue;
            next.add(f);
            if (next.size() >= 40) break;
        }
        saveReceivedFiles(next);
    }

    public synchronized void removeReceivedFile(String uri) {
        if (uri == null || uri.isEmpty()) return;
        List<ReceivedFile> next = new ArrayList<>();
        for (ReceivedFile f : getReceivedFiles()) {
            if (uri.equals(f.uri)) continue;
            next.add(f);
        }
        saveReceivedFiles(next);
    }

    public synchronized void clearReceivedFiles() {
        sp.edit().putString("received_files_hist", "[]").commit();
    }

    private void saveReceivedFiles(List<ReceivedFile> list) {
        JSONArray arr = new JSONArray();
        for (ReceivedFile f : list) {
            try {
                JSONObject o = new JSONObject();
                o.put("name", f.name);
                o.put("uri", f.uri);
                o.put("size", f.size);
                o.put("mime", f.mime);
                o.put("ts", f.timestamp);
                arr.put(o);
            } catch (Throwable ignored) {}
        }
        sp.edit().putString("received_files_hist", arr.toString()).commit();
    }

    public String getDownloadedOutboxUri(String id) {
        if (id == null || id.isEmpty()) return "";
        try {
            JSONObject obj = new JSONObject(sp.getString("downloaded_outbox", "{}"));
            return obj.optString(id, "");
        } catch (Throwable ignored) {
            return "";
        }
    }

    public synchronized void markOutboxDownloaded(String id, String uriStr) {
        if (id == null || id.isEmpty() || uriStr == null || uriStr.isEmpty()) return;
        try {
            JSONObject obj = new JSONObject(sp.getString("downloaded_outbox", "{}"));
            obj.put(id, uriStr);
            while (obj.length() > 80) {
                Iterator<String> it = obj.keys();
                if (it.hasNext()) obj.remove(it.next());
                else break;
            }
            sp.edit().putString("downloaded_outbox", obj.toString()).commit();
        } catch (Throwable ignored) {}
    }

    /** 0 = 跟随系统，1 = 浅色，2 = 深色 */
    public int getThemeMode() { return sp.getInt("theme_mode", 0); }
    public void setThemeMode(int v) { sp.edit().putInt("theme_mode", v).commit(); }

    public int getLastTab() { return sp.getInt("last_tab", -1); }
    public void setLastTab(int v) { sp.edit().putInt("last_tab", v).commit(); }

    /** 0 = 效率，1 = 窗口，2 = 演示 */
    public int getMacroPreset() { return sp.getInt("macro_preset", 0); }
    public void setMacroPreset(int v) { sp.edit().putInt("macro_preset", Math.max(0, Math.min(2, v))).commit(); }

    public String getAudioCodec() {
        if (!sp.getBoolean("audio_codec_v4_migrated", false)) {
            String cur = sp.getString("audio_codec_v3", "pcm_f32");
            String next = "pcm_f32".equals(cur) ? "pcm" : AudioCodec.normalizeCodecName(cur);
            int d = sp.getInt("audio_sync_delay_ms_v2", 55);
            int nextD = d < 40 ? 55 : Math.min(500, d);
            sp.edit()
                    .putBoolean("audio_codec_v4_migrated", true)
                    .putString("audio_codec_v3", next)
                    .putInt("audio_sync_delay_ms_v2", nextD)
                    .commit();
            return next;
        }
        return AudioCodec.normalizeCodecName(sp.getString("audio_codec_v3", "pcm"));
    }
    public void setAudioCodec(String v) {
        sp.edit()
                .putBoolean("audio_codec_v4_migrated", true)
                .putString("audio_codec_v3", AudioCodec.normalizeCodecName(v))
                .commit();
    }

    public int getAudioSyncDelayMs() { return Math.max(40, Math.min(500, sp.getInt("audio_sync_delay_ms_v2", 55))); }
    public void setAudioSyncDelayMs(int v) { sp.edit().putInt("audio_sync_delay_ms_v2", Math.max(40, Math.min(500, v))).commit(); }

    public int getAudioLocalOffsetMs() { return Math.max(-200, Math.min(500, sp.getInt("audio_local_offset_ms", 0))); }
    public void setAudioLocalOffsetMs(int v) { sp.edit().putInt("audio_local_offset_ms", Math.max(-200, Math.min(500, v))).commit(); }

    public boolean isAudioFecEnabled() { return sp.getBoolean("audio_fec_enabled", true); }
    public void setAudioFecEnabled(boolean v) { sp.edit().putBoolean("audio_fec_enabled", v).commit(); }

    /** false（默认）= 普通媒体混音通道，保留 OPPO OReality / 杜比全景声 / Dirac；true = 极速直通通道。 */
    public boolean isAudioFastTrack() { return sp.getBoolean("audio_fast_track", false); }
    public void setAudioFastTrack(boolean v) { sp.edit().putBoolean("audio_fast_track", v).commit(); }

    public boolean isAutoFollowBroadcast() { return sp.getBoolean("audio_auto_follow_broadcast", false); }
    public void setAutoFollowBroadcast(boolean v) { sp.edit().putBoolean("audio_auto_follow_broadcast", v).commit(); }

    private void ensureAudioEqV5Migrated() {
        if (sp.getBoolean("audio_eq_v5_migrated", false)) return;
        SharedPreferences.Editor ed = sp.edit()
                .putBoolean("audio_eq_v5_migrated", true)
                .putInt("audio_eq_preset", SoundProcessor.EQ_FLAT)
                .putInt("audio_channel_role", SoundProcessor.ROLE_STEREO);
        try {
            JSONObject all = new JSONObject(sp.getString("audio_dev_profiles_json", "{}"));
            java.util.Iterator<String> it = all.keys();
            while (it.hasNext()) {
                String k = it.next();
                JSONObject o = all.optJSONObject(k);
                if (o != null) {
                    o.put("eq", SoundProcessor.EQ_FLAT);
                    o.put("role", SoundProcessor.ROLE_STEREO);
                }
            }
            ed.putString("audio_dev_profiles_json", all.toString());
        } catch (Throwable ignored) {}
        ed.commit();
    }

    public int getAudioChannelRole() {
        ensureAudioEqV5Migrated();
        return Math.max(0, Math.min(SoundProcessor.ROLE_MAX, sp.getInt("audio_channel_role", 0)));
    }
    public void setAudioChannelRole(int v) {
        sp.edit().putBoolean("audio_eq_v5_migrated", true)
                .putInt("audio_channel_role", Math.max(0, Math.min(SoundProcessor.ROLE_MAX, v))).commit();
    }

    public boolean isAiDoneAlarmEnabled() { return sp.getBoolean("ai_done_alarm_enabled", true); }
    public void setAiDoneAlarmEnabled(boolean v) { sp.edit().putBoolean("ai_done_alarm_enabled", v).commit(); }

    public int getAudioEqPreset() {
        ensureAudioEqV5Migrated();
        return Math.max(0, Math.min(5, sp.getInt("audio_eq_preset", 0)));
    }
    public void setAudioEqPreset(int v) {
        sp.edit().putBoolean("audio_eq_v5_migrated", true)
                .putInt("audio_eq_preset", Math.max(0, Math.min(5, v))).commit();
    }

    public static final class AudioProfile {
        public final String key;
        public final String name;
        public final int offsetMs;
        public final int gainPct;
        public final boolean muted;
        public final int role;
        public final int eq;

        public AudioProfile(String key, String name, int offsetMs, int gainPct, boolean muted, int role, int eq) {
            this.key = key;
            this.name = name;
            this.offsetMs = offsetMs;
            this.gainPct = gainPct;
            this.muted = muted;
            this.role = role;
            this.eq = eq;
        }
    }

    public AudioProfile getAudioDeviceProfile(String devKey) {
        if (devKey == null || devKey.isEmpty()) return null;
        try {
            JSONObject all = new JSONObject(sp.getString("audio_dev_profiles_json", "{}"));
            JSONObject o = all.optJSONObject(devKey);
            if (o == null) return null;
            return new AudioProfile(
                    devKey,
                    o.optString("name", devKey),
                    Math.max(-200, Math.min(500, o.optInt("offset_ms", 0))),
                    Math.max(0, Math.min(150, o.optInt("gain_pct", 100))),
                    o.optBoolean("muted", false),
                    Math.max(0, Math.min(3, o.optInt("role", 0))),
                    Math.max(0, Math.min(5, o.optInt("eq", 0)))
            );
        } catch (Throwable ignored) {
            return null;
        }
    }

    public synchronized void saveAudioDeviceProfile(String devKey, String name, int offsetMs,
                                                    int gainPct, boolean muted, int role, int eq) {
        if (devKey == null || devKey.isEmpty()) return;
        try {
            JSONObject all = new JSONObject(sp.getString("audio_dev_profiles_json", "{}"));
            JSONObject o = new JSONObject();
            o.put("name", name == null || name.isEmpty() ? devKey : name);
            o.put("offset_ms", Math.max(-200, Math.min(500, offsetMs)));
            o.put("gain_pct", Math.max(0, Math.min(150, gainPct)));
            o.put("muted", muted);
            o.put("role", Math.max(0, Math.min(SoundProcessor.ROLE_MAX, role)));
            o.put("eq", Math.max(0, Math.min(5, eq)));
            all.put(devKey, o);
            sp.edit().putString("audio_dev_profiles_json", all.toString()).commit();
        } catch (Throwable ignored) {}
    }

    public int getDeviceAudioVolume(String key) {
        String k = key == null ? "local" : key;
        return Math.max(0, Math.min(150, sp.getInt("aud_vol_" + k, 100)));
    }
    public void setDeviceAudioVolume(String key, int pct) {
        String k = key == null ? "local" : key;
        sp.edit().putInt("aud_vol_" + k, Math.max(0, Math.min(150, pct))).commit();
    }
    public boolean isDeviceAudioMuted(String key) {
        String k = key == null ? "local" : key;
        return sp.getBoolean("aud_mute_" + k, false);
    }
    public void setDeviceAudioMuted(String key, boolean muted) {
        String k = key == null ? "local" : key;
        sp.edit().putBoolean("aud_mute_" + k, muted).commit();
    }

    public String getAudioTargetPcKey() { return sp.getString("audio_target_pc_key", ""); }
    public void setAudioTargetPcKey(String v) { sp.edit().putString("audio_target_pc_key", v == null ? "" : v).commit(); }

    public boolean hasConnection() {
        return !getHost().isEmpty() && !getToken().isEmpty();
    }

    public String baseUrl() {
        return "http://" + getHost() + ":" + getPort();
    }
}
