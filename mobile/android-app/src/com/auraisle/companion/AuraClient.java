package com.auraisle.companion;

import android.content.ContentResolver;
import android.content.ContentValues;
import android.content.Context;
import android.content.pm.PackageManager;
import android.database.Cursor;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.net.ConnectivityManager;
import android.net.LinkAddress;
import android.net.LinkProperties;
import android.net.Network;
import android.net.NetworkCapabilities;
import android.net.Uri;
import android.net.wifi.WifiManager;
import android.os.Build;
import android.os.Environment;
import android.os.Process;
import android.provider.MediaStore;
import android.provider.OpenableColumns;
import android.webkit.MimeTypeMap;

import org.json.JSONArray;
import org.json.JSONObject;

import java.io.BufferedReader;
import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.InputStreamReader;
import java.io.OutputStream;
import java.io.RandomAccessFile;
import java.net.DatagramPacket;
import java.net.DatagramSocket;
import java.net.HttpURLConnection;
import java.net.Inet4Address;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.MulticastSocket;
import java.net.NetworkInterface;
import java.net.Proxy;
import java.net.ServerSocket;
import java.net.Socket;
import java.net.URL;
import java.net.URLEncoder;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Enumeration;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.UUID;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicBoolean;

/**
 * 灵屿互联客户端：多路快速发现、mDNS 兜底、长轮询免密配对与端到端加密传输。
 * 零 Root 强依赖、零高频子网 SYN 洪水、无误报 EPERM。
 */
public final class AuraClient {
    public static final int DISCOVERY_PORT = 45821;
    public static final int COMPAT_DISCOVERY_PORT = 53317;
    public static final String COMPAT_MCAST_ADDR = "224.0.0.167";
    public static final int MDNS_PORT = 5353;
    public static final String MDNS_MCAST_ADDR = "224.0.0.251";
    private static final String FINGERPRINT = "mob-" + UUID.randomUUID().toString().substring(0, 8);

    private static volatile Context appCtx;
    private static volatile boolean lastEpermBlocked = false;
    private static volatile String lastSocketDiag = "";

    public static void init(Context ctx) {
        if (ctx != null && appCtx == null) {
            appCtx = ctx.getApplicationContext();
        }
    }

    private static void resetEpermState() {
        lastEpermBlocked = false;
        lastSocketDiag = "";
    }

    public static boolean consumeEpermBlocked() {
        boolean v = lastEpermBlocked;
        lastEpermBlocked = false;
        return v;
    }

    public static String getLastSocketDiag() {
        return lastSocketDiag == null ? "" : lastSocketDiag;
    }

    private static boolean isEperm(Throwable t) {
        if (t == null) return false;
        String m = t.getMessage();
        return m != null && (m.contains("EPERM") || m.contains("Operation not permitted"));
    }

    public static final class SocketDiag {
        public final boolean ok;
        public final boolean hasInternetPerm;
        public final boolean hasAidInetGroup;
        public final boolean vpnActive;
        public final boolean socketEperm;
        public final int uid;
        public final String summary;

        SocketDiag(boolean ok, boolean hasInternetPerm, boolean hasAidInetGroup,
                   boolean vpnActive, boolean socketEperm, int uid, String summary) {
            this.ok = ok;
            this.hasInternetPerm = hasInternetPerm;
            this.hasAidInetGroup = hasAidInetGroup;
            this.vpnActive = vpnActive;
            this.socketEperm = socketEperm;
            this.uid = uid;
            this.summary = summary;
        }
    }

    /** 快速自检当前进程 UID、INTERNET 授权、AID_INET(3003) 内核网络组与 VPN 状态。 */
    public static SocketDiag diagnoseSocketState(Context ctx) {
        int uid = Process.myUid();
        boolean permOk = false;
        if (ctx != null) {
            try {
                permOk = ctx.checkSelfPermission("android.permission.INTERNET") == PackageManager.PERMISSION_GRANTED;
            } catch (Throwable ignored) {}
        }
        boolean hasInetGroup = readHasAidInetGroup();
        boolean vpn = hasActiveVpn(ctx);
        boolean sockEperm = false;
        String sockErr = "";
        Socket s = null;
        try {
            s = new Socket();
        } catch (Throwable t) {
            sockErr = t.getMessage() == null ? t.toString() : t.getMessage();
            sockEperm = isEperm(t);
        } finally {
            if (s != null) { try { s.close(); } catch (Throwable ignored) {} }
        }

        if (!hasInetGroup) {
            String msg = "UID " + uid + " 未分配网络组 AID_INET(3003)，请先彻底卸载旧版「灵屿互联」再全新安装";
            return new SocketDiag(false, permOk, false, vpn, sockEperm, uid, msg);
        }
        if (sockEperm) {
            String msg = vpn
                    ? ("UID " + uid + " 创建 Socket 被拒绝 (EPERM)：检测到 VPN/代理开启中，请将本应用加入绕过局域网/分流")
                    : ("UID " + uid + " 系统网络策略拦截联网 (EPERM)，可在下方修复网络策略或检查「联网/本地网络」权限");
            return new SocketDiag(false, permOk, true, vpn, true, uid, msg);
        }
        if (!sockErr.isEmpty()) {
            return new SocketDiag(false, permOk, true, vpn, false, uid, "UID " + uid + " Socket 异常：" + sockErr);
        }
        return new SocketDiag(true, permOk, true, vpn, false, uid,
                "UID " + uid + " · INTERNET=" + (permOk ? "已授" : "缺失") + " · AID_INET(3003)=正常" + (vpn ? " · VPN=开" : ""));
    }

    private static boolean readHasAidInetGroup() {
        File f = new File("/proc/self/status");
        if (!f.exists() || !f.canRead()) return true;
        try (BufferedReader br = new BufferedReader(new InputStreamReader(new FileInputStream(f), StandardCharsets.UTF_8))) {
            String line;
            while ((line = br.readLine()) != null) {
                if (line.startsWith("Groups:")) {
                    String[] parts = line.substring(7).trim().split("\\s+");
                    for (String p : parts) {
                        if ("3003".equals(p)) return true;
                    }
                    return false;
                }
            }
        } catch (Throwable ignored) {}
        return true;
    }

    private static void recordEpermDiag(Context ctx, String stage) {
        lastEpermBlocked = true;
        SocketDiag d = diagnoseSocketState(ctx != null ? ctx : appCtx);
        if (!d.ok) {
            lastSocketDiag = d.summary;
        } else {
            lastSocketDiag = stage + " 遇到 EPERM（" + d.summary + "）：如已开代理/VPN 或系统限制了局域网访问，请允许本地网络或尝试下方修复";
        }
    }

    private static final class HttpResult {
        final int code;
        final String body;
        final byte[] rawBytes;
        final String encMode;
        final String nonceB64;
        final String fingerprint;
        HttpResult(int code, String body) {
            this(code, body, body == null ? new byte[0] : body.getBytes(StandardCharsets.UTF_8), "", "", "");
        }
        HttpResult(int code, String body, byte[] rawBytes, String encMode, String nonceB64, String fingerprint) {
            this.code = code;
            this.body = body == null ? "" : body;
            this.rawBytes = rawBytes == null ? new byte[0] : rawBytes;
            this.encMode = encMode == null ? "" : encMode;
            this.nonceB64 = nonceB64 == null ? "" : nonceB64;
            this.fingerprint = fingerprint == null ? "" : fingerprint;
        }
    }

    public static final class PeerBean {
        public final String id;
        public final String name;
        public final String os;
        public final String host;
        public final int port;
        public final String source;
        public final String fingerprint;

        public PeerBean(String id, String name, String os, String host, int port, String source) {
            this(id, name, os, host, port, source, "");
        }

        public PeerBean(String id, String name, String os, String host, int port, String source, String fingerprint) {
            this.id = id;
            this.name = name;
            this.os = os;
            this.host = host;
            this.port = port;
            this.source = source == null || source.isEmpty() ? "自动发现" : source;
            this.fingerprint = fingerprint == null ? "" : fingerprint;
        }
    }

    public interface DiscoveryListener {
        void onPeerFound(PeerBean peer);
    }

    public static final class ScanResult {
        public final List<PeerBean> peers;
        public final String wifiIp;
        public final String subnet;
        public final boolean vpnBypassed;
        public final String note;

        public ScanResult(List<PeerBean> peers, String wifiIp, String subnet, boolean vpnBypassed, String note) {
            this.peers = peers;
            this.wifiIp = wifiIp;
            this.subnet = subnet;
            this.vpnBypassed = vpnBypassed;
            this.note = note;
        }
    }

    public static final class ProbeDiag {
        public final PeerBean peer;
        public final String message;
        public final boolean ok;

        public ProbeDiag(boolean ok, PeerBean peer, String message) {
            this.ok = ok;
            this.peer = peer;
            this.message = message;
        }
    }

    public interface SseCallback {
        void onStatus(boolean connected, String msg);
        void onState(JSONObject state);
        void onCommandPending();
        default void onFastRoamNeeded() {}
    }

    public static final class Endpoint {
        public final String key;
        public final String name;
        public final String host;
        public final int port;
        public final String token;
        public final boolean trusted;
        public final String deviceId;
        public final String fingerprint;
        public final String macAddr;
        public final boolean e2ee;
        public final String myDeviceName;

        public Endpoint(String key, String name, String host, int port, String token, boolean trusted,
                        String deviceId, String fingerprint, String macAddr, boolean e2ee, String myDeviceName) {
            this.key = (key == null || key.isEmpty()) ? (host + ":" + port) : key;
            this.name = (name == null || name.isEmpty()) ? host : name;
            this.host = host == null ? "" : host.trim();
            this.port = port > 0 ? port : 45822;
            this.token = token == null ? "" : token.trim();
            this.trusted = trusted;
            this.deviceId = deviceId == null ? "" : deviceId.trim();
            this.fingerprint = fingerprint == null ? "" : fingerprint.trim();
            this.macAddr = macAddr == null ? "" : macAddr.trim();
            this.e2ee = e2ee;
            this.myDeviceName = (myDeviceName == null || myDeviceName.isEmpty()) ? "Android" : myDeviceName;
        }

        public static Endpoint fromPrefs(Prefs prefs) {
            if (prefs == null) return new Endpoint("", "", "", 45822, "", false, "", "", "", false, "Android");
            String devId = prefs.getPcDeviceId();
            String h = prefs.getHost();
            int p = prefs.getPort();
            String k = !devId.isEmpty() ? devId : (h + ":" + p);
            return new Endpoint(k, prefs.getPcName(), h, p, prefs.getToken(), prefs.isTrusted(),
                    devId, prefs.getPcFingerprint(), prefs.getPcMac(), prefs.isE2eeEnabled(), prefs.getDeviceName());
        }

        public static Endpoint fromSavedPc(Prefs prefs, Prefs.SavedPc pc) {
            boolean e2ee = prefs != null && prefs.isE2eeEnabled();
            String myName = prefs != null ? prefs.getDeviceName() : "Android";
            return new Endpoint(pc.stableKey(), pc.name, pc.host, pc.port, pc.token, pc.trusted,
                    pc.deviceId, pc.fingerprint, pc.macAddr, e2ee, myName);
        }

        public boolean hasConnection() {
            return !host.isEmpty() && !token.isEmpty();
        }

        public String baseUrl() {
            return "http://" + host + ":" + port;
        }
    }

    public static final class EncodedImage {
        public final byte[] bytes;
        public final String mime;
        EncodedImage(byte[] bytes, String mime) {
            this.bytes = bytes;
            this.mime = mime;
        }
    }

    public interface ScreenFrameCallback {
        void onFrame(byte[] jpegBytes, long decodeHintMs);
        default void onVideoConfig(String codec, int width, int height) {}
        default void onH264AccessUnit(byte[] nal, int width, int height, boolean keyframe) {}
        void onError(String message, boolean fallbackSingleShot);
    }

    private AuraClient() {}

    private static volatile long cachedNetCheckAt = 0L;
    private static volatile boolean cachedVpnActive = false;
    private static volatile Network cachedWifiNet = null;

    public static void invalidateNetCache() {
        cachedNetCheckAt = 0L;
    }

    public static final class LanIface {
        public final String name;
        public final String ip;
        public final String prefix24;
        public final int prefixLen;
        public final NetworkInterface nif;
        public final boolean isUsb;

        public LanIface(String name, String ip, int prefixLen, NetworkInterface nif, boolean isUsb) {
            this.name = name == null ? "" : name;
            this.ip = ip == null ? "" : ip;
            this.prefix24 = prefix24(this.ip);
            this.prefixLen = (prefixLen > 0 && prefixLen <= 32) ? prefixLen : 24;
            this.nif = nif;
            this.isUsb = isUsb;
        }
    }

    @SuppressWarnings("deprecation")
    private static void refreshNetCacheIfNeeded(Context ctx) {
        if (ctx == null) return;
        long now = System.currentTimeMillis();
        if (now - cachedNetCheckAt < 2500L && cachedNetCheckAt > 0L) return;
        boolean vpn = false;
        Network wifi = null;
        Network fallback = null;
        try {
            ConnectivityManager cm = (ConnectivityManager) ctx.getApplicationContext()
                    .getSystemService(Context.CONNECTIVITY_SERVICE);
            if (cm != null) {
                for (Network net : cm.getAllNetworks()) {
                    NetworkCapabilities caps = cm.getNetworkCapabilities(net);
                    if (caps == null) continue;
                    if (caps.hasTransport(NetworkCapabilities.TRANSPORT_VPN)) vpn = true;
                    boolean isWifi = caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI);
                    if (isWifi) {
                        if (wifi == null) {
                            LinkProperties lp = cm.getLinkProperties(net);
                            if (lp != null) {
                                for (LinkAddress la : lp.getLinkAddresses()) {
                                    InetAddress addr = la.getAddress();
                                    if (addr instanceof Inet4Address
                                            && isPrivateLanIpv4(addr.getHostAddress())
                                            && !isCgnatIpv4(addr.getHostAddress())) {
                                        wifi = net;
                                        break;
                                    }
                                }
                            }
                        }
                        if (fallback == null) fallback = net;
                    }
                }
            }
        } catch (Throwable ignored) {}
        cachedVpnActive = vpn;
        cachedWifiNet = wifi != null ? wifi : fallback;
        cachedNetCheckAt = now;
    }

    @SuppressWarnings("deprecation")
    private static Network findWifiNetwork(Context ctx) {
        if (ctx == null) return null;
        refreshNetCacheIfNeeded(ctx);
        return cachedWifiNet;
    }

    public static void bindSocketToWifiIfVpn(Context ctx, java.net.DatagramSocket sock) {
        bindSocketToWifiIfVpn(ctx, sock, null);
    }

    @SuppressWarnings("deprecation")
    public static void bindSocketToWifiIfVpn(Context ctx, java.net.DatagramSocket sock, String targetHost) {
        if (ctx == null || sock == null) return;
        try {
            if (targetHost != null && !targetHost.trim().isEmpty()
                    && isHostOnLocalNonWifiInterface(targetHost.trim())) {
                return;
            }
            if (!hasActiveVpn(ctx)) return;
            Network wifi = findWifiNetwork(ctx);
            if (wifi != null) wifi.bindSocket(sock);
        } catch (Throwable ignored) {}
    }

    public static boolean hasActiveVpn(Context ctx) {
        if (ctx == null) return false;
        refreshNetCacheIfNeeded(ctx);
        return cachedVpnActive;
    }

    private static boolean isUsbTetherInterfaceName(String name) {
        if (name == null) return false;
        String n = name.toLowerCase(Locale.US);
        return n.startsWith("rndis") || n.startsWith("usb")
                || n.startsWith("ncm") || n.startsWith("ecm");
    }

    private static boolean isNonWifiTetherInterfaceName(String name) {
        if (name == null) return false;
        String n = name.toLowerCase(Locale.US);
        return isUsbTetherInterfaceName(n) || n.startsWith("ap") || n.startsWith("swlan");
    }

    private static boolean isPreferredLanInterface(String name) {
        if (name == null) return false;
        String n = name.toLowerCase(Locale.US);
        if (n.startsWith("rmnet") || n.startsWith("ccmni") || n.startsWith("r_rmnet")
                || n.startsWith("tun") || n.startsWith("ppp") || n.startsWith("dummy")
                || n.equals("lo") || n.startsWith("p2p") || n.startsWith("v4-rmnet")
                || n.startsWith("sit") || n.startsWith("ip_vti")) {
            return false;
        }
        return n.startsWith("wlan") || n.startsWith("eth") || n.startsWith("ap")
                || n.startsWith("swlan") || n.startsWith("rndis") || n.startsWith("usb")
                || n.startsWith("ncm") || n.startsWith("ecm") || n.startsWith("en");
    }

    private static int ipv4ToInt(String ip) {
        if (ip == null) return 0;
        String[] parts = ip.trim().split("\\.");
        if (parts.length != 4) return 0;
        try {
            int a = Integer.parseInt(parts[0]) & 0xFF;
            int b = Integer.parseInt(parts[1]) & 0xFF;
            int c = Integer.parseInt(parts[2]) & 0xFF;
            int d = Integer.parseInt(parts[3]) & 0xFF;
            return (a << 24) | (b << 16) | (c << 8) | d;
        } catch (Throwable ignored) {
            return 0;
        }
    }

    private static boolean isSameSubnet(String ipA, String ipB, int prefixLen) {
        if (!isPrivateLanIpv4(ipA) || !isPrivateLanIpv4(ipB)) return false;
        int p = (prefixLen > 0 && prefixLen <= 32) ? prefixLen : 24;
        int mask = p == 32 ? -1 : (~0 << (32 - p));
        return (ipv4ToInt(ipA) & mask) == (ipv4ToInt(ipB) & mask);
    }

    public static String findLocalIpForHostOnNonWifi(String host) {
        if (host == null || host.trim().isEmpty() || !isPrivateLanIpv4(host.trim())) return "";
        String target = host.trim();
        try {
            Enumeration<NetworkInterface> nifs = NetworkInterface.getNetworkInterfaces();
            while (nifs != null && nifs.hasMoreElements()) {
                NetworkInterface nif = nifs.nextElement();
                if (!nif.isUp() || nif.isLoopback() || !isNonWifiTetherInterfaceName(nif.getName())) continue;
                for (java.net.InterfaceAddress ia : nif.getInterfaceAddresses()) {
                    InetAddress addr = ia.getAddress();
                    if (!(addr instanceof Inet4Address)) continue;
                    String lip = addr.getHostAddress();
                    if (isPrivateLanIpv4(lip) && !isCgnatIpv4(lip)
                            && isSameSubnet(lip, target, ia.getNetworkPrefixLength())) {
                        return lip;
                    }
                }
            }
        } catch (Throwable ignored) {}
        return "";
    }

    public static boolean isHostOnLocalNonWifiInterface(String host) {
        return !findLocalIpForHostOnNonWifi(host).isEmpty();
    }

    public static List<LanIface> enumerateLanInterfaces(Context ctx, Network wifiNet) {
        List<LanIface> out = new ArrayList<>();
        java.util.HashSet<String> seenIps = new java.util.HashSet<>();
        try {
            Enumeration<NetworkInterface> nifs = NetworkInterface.getNetworkInterfaces();
            while (nifs != null && nifs.hasMoreElements()) {
                NetworkInterface nif = nifs.nextElement();
                if (!nif.isUp() || nif.isLoopback() || !isPreferredLanInterface(nif.getName())) continue;
                boolean isUsb = isUsbTetherInterfaceName(nif.getName());
                for (java.net.InterfaceAddress ia : nif.getInterfaceAddresses()) {
                    InetAddress a = ia.getAddress();
                    if (!(a instanceof Inet4Address)) continue;
                    String ip = a.getHostAddress();
                    if (isPrivateLanIpv4(ip) && !isCgnatIpv4(ip) && seenIps.add(ip)) {
                        out.add(new LanIface(nif.getName(), ip, ia.getNetworkPrefixLength(), nif, isUsb));
                    }
                }
            }
        } catch (Throwable ignored) {}
        if (ctx != null && wifiNet != null) {
            try {
                ConnectivityManager cm = (ConnectivityManager) ctx.getApplicationContext()
                        .getSystemService(Context.CONNECTIVITY_SERVICE);
                if (cm != null) {
                    LinkProperties lp = cm.getLinkProperties(wifiNet);
                    if (lp != null) {
                        String nifName = lp.getInterfaceName() == null ? "wlan0" : lp.getInterfaceName();
                        for (LinkAddress la : lp.getLinkAddresses()) {
                            InetAddress a = la.getAddress();
                            if (a instanceof Inet4Address) {
                                String ip = a.getHostAddress();
                                if (isPrivateLanIpv4(ip) && !isCgnatIpv4(ip) && seenIps.add(ip)) {
                                    NetworkInterface nif = findInterfaceForIp(ip);
                                    out.add(new LanIface(nifName, ip, la.getPrefixLength(), nif, false));
                                }
                            }
                        }
                    }
                }
            } catch (Throwable ignored) {}
        }
        // 优先排布 USB 共享网卡，便于 USB 直连时优先探测
        out.sort((a, b) -> {
            if (a.isUsb != b.isUsb) return a.isUsb ? -1 : 1;
            return a.name.compareTo(b.name);
        });
        return out;
    }

    public static boolean hasAnyUsableLanInterface(Context ctx) {
        return !enumerateLanInterfaces(ctx, findWifiNetwork(ctx)).isEmpty();
    }

    public static String getPrimaryLanIpForHost(Context ctx, String targetHost) {
        List<LanIface> list = enumerateLanInterfaces(ctx, findWifiNetwork(ctx));
        if (targetHost != null && !targetHost.trim().isEmpty()) {
            String t = targetHost.trim();
            for (LanIface li : list) {
                if (isSameSubnet(li.ip, t, li.prefixLen)) return li.ip;
            }
        }
        return list.isEmpty() ? "" : list.get(0).ip;
    }

    private static boolean isPrivateLanIpv4(String ip) {
        if (ip == null) return false;
        if (ip.startsWith("127.") || ip.startsWith("169.254.") || ip.startsWith("198.18.") || ip.startsWith("198.19.")) {
            return false;
        }
        if (ip.startsWith("192.168.") || ip.startsWith("10.")) return true;
        if (ip.startsWith("172.")) {
            String[] seg = ip.split("\\.");
            if (seg.length >= 2) {
                try {
                    int s = Integer.parseInt(seg[1]);
                    return s >= 16 && s <= 31;
                } catch (Throwable ignored) {}
            }
        }
        return false;
    }

    private static boolean isCgnatIpv4(String ip) {
        if (ip == null || !ip.startsWith("100.")) return false;
        String[] seg = ip.split("\\.");
        if (seg.length >= 2) {
            try {
                int s = Integer.parseInt(seg[1]);
                return s >= 64 && s <= 127;
            } catch (Throwable ignored) {}
        }
        return false;
    }

    private static String getWifiIpv4(Context ctx, Network wifiNet) {
        if (ctx != null && wifiNet != null) {
            try {
                ConnectivityManager cm = (ConnectivityManager) ctx.getApplicationContext()
                        .getSystemService(Context.CONNECTIVITY_SERVICE);
                if (cm != null) {
                    LinkProperties lp = cm.getLinkProperties(wifiNet);
                    if (lp != null) {
                        for (LinkAddress la : lp.getLinkAddresses()) {
                            InetAddress a = la.getAddress();
                            if (a instanceof Inet4Address) {
                                String ip = a.getHostAddress();
                                if (isPrivateLanIpv4(ip) && !isCgnatIpv4(ip)) return ip;
                            }
                        }
                    }
                }
            } catch (Throwable ignored) {}
        }
        try {
            Enumeration<NetworkInterface> nifs = NetworkInterface.getNetworkInterfaces();
            while (nifs != null && nifs.hasMoreElements()) {
                NetworkInterface nif = nifs.nextElement();
                if (!nif.isUp() || nif.isLoopback() || !isPreferredLanInterface(nif.getName())) continue;
                Enumeration<InetAddress> addrs = nif.getInetAddresses();
                while (addrs.hasMoreElements()) {
                    InetAddress a = addrs.nextElement();
                    if (!(a instanceof Inet4Address)) continue;
                    String ip = a.getHostAddress();
                    if (isPrivateLanIpv4(ip) && !isCgnatIpv4(ip)) return ip;
                }
            }
        } catch (Throwable ignored) {}
        return "";
    }

    private static NetworkInterface findInterfaceForIp(String ip) {
        if (ip == null || ip.isEmpty()) return null;
        try {
            Enumeration<NetworkInterface> nifs = NetworkInterface.getNetworkInterfaces();
            while (nifs != null && nifs.hasMoreElements()) {
                NetworkInterface nif = nifs.nextElement();
                if (!nif.isUp() || nif.isLoopback()) continue;
                Enumeration<InetAddress> addrs = nif.getInetAddresses();
                while (addrs.hasMoreElements()) {
                    if (ip.equals(addrs.nextElement().getHostAddress())) return nif;
                }
            }
        } catch (Throwable ignored) {}
        return null;
    }

    private static String prefix24(String ip) {
        if (ip == null) return "";
        int dot = ip.lastIndexOf('.');
        return dot > 0 ? ip.substring(0, dot + 1) : "";
    }

    private static JSONObject buildDiscoveryPayload(String devName, int callbackPort, boolean announce) {
        JSONObject obj = new JSONObject();
        try {
            obj.put("alias", devName);
            obj.put("version", "2.0");
            obj.put("deviceModel", devName);
            obj.put("deviceType", "mobile");
            obj.put("fingerprint", FINGERPRINT);
            obj.put("port", callbackPort > 0 ? callbackPort : COMPAT_DISCOVERY_PORT);
            obj.put("protocol", "http");
            obj.put("download", false);
            obj.put("announce", announce);
            obj.put("announcement", announce);
            obj.put("v", 1);
            obj.put("probe", announce);
            obj.put("name", devName);
            obj.put("os", "Android");
            if (callbackPort > 0) obj.put("http_port", callbackPort);
        } catch (Throwable ignored) {}
        return obj;
    }

    private static PeerBean parsePeerJson(String json, String fallbackIp, int fallbackPort, String source) {
        try {
            JSONObject obj = new JSONObject(json);
            String model = obj.optString("deviceModel", "");
            String dtype = obj.optString("deviceType", "");
            boolean isAura = obj.has("http_port") || "AuraIsle".equalsIgnoreCase(model);
            if (!isAura && !"desktop".equalsIgnoreCase(dtype)) return null;

            int rPort = obj.optInt("http_port", obj.optInt("port", fallbackPort));
            if (rPort <= 0) rPort = fallbackPort;
            String id = obj.optString("id", obj.optString("fingerprint", fallbackIp + ":" + rPort));
            if (id.isEmpty() || FINGERPRINT.equals(id)) return null;
            String name = obj.optString("name", obj.optString("alias", "AuraIsle"));
            String os = obj.optString("os", "Windows");
            String fp = obj.optString("aura_fingerprint", "");
            return new PeerBean(id, name, os, fallbackIp, rPort, source, fp);
        } catch (Throwable t) {
            return null;
        }
    }

    /** 局域网 HTTP 注册探测：兼容 POST /api/localsend/v2/register（退回 GET /api/info）。 */
    private static PeerBean registerOrProbeHttp(Network wifiNet, boolean vpnActive, String ip, int port, String devName, int regPort, String source) {
        byte[] payload = buildDiscoveryPayload(devName, regPort, false).toString().getBytes(StandardCharsets.UTF_8);
        try {
            HttpResult r = executeHttp(wifiNet, vpnActive, "http://" + ip + ":" + port + "/api/localsend/v2/register",
                    "POST", null, "application/json; charset=utf-8", payload, 450, 650);
            if (r.code == 200) {
                PeerBean pb = parsePeerJson(r.body, ip, port, source);
                if (pb != null) return pb;
            }
        } catch (Throwable ignored) {}
        try {
            HttpResult r2 = executeHttp(wifiNet, vpnActive, "http://" + ip + ":" + port + "/api/info",
                    "GET", null, null, null, 450, 650);
            if (r2.code == 200) {
                return parsePeerJson(r2.body, ip, port, source);
            }
        } catch (Throwable ignored) {}
        return null;
    }

    /** 本地 HTTP 注册监听：电脑收到发现广播后反向注册。 */
    private static final class LocalPeerServer {
        ServerSocket ss;
        volatile boolean active = true;
        int port = 0;

        void start(String devName, java.util.function.Consumer<PeerBean> onPeer) {
            try {
                try {
                    ss = new ServerSocket();
                    ss.setReuseAddress(true);
                    ss.bind(new InetSocketAddress("0.0.0.0", COMPAT_DISCOVERY_PORT), 16);
                } catch (Throwable ignored) {
                    ss = new ServerSocket(0, 16);
                }
                port = ss.getLocalPort();
                Thread t = new Thread(() -> {
                    while (active && ss != null && !ss.isClosed()) {
                        try {
                            Socket client = ss.accept();
                            client.setSoTimeout(1500);
                            handle(client, devName, onPeer);
                        } catch (Throwable ignored) {}
                    }
                }, "aura-peer-reg");
                t.setDaemon(true);
                t.start();
            } catch (Throwable ignored) {
                port = 0;
            }
        }

        private void handle(Socket sock, String devName, java.util.function.Consumer<PeerBean> onPeer) {
            try {
                String remoteIp = sock.getInetAddress() != null ? sock.getInetAddress().getHostAddress() : "";
                InputStream in = sock.getInputStream();
                ByteArrayOutputStream headBuf = new ByteArrayOutputStream();
                String reqLine = "";
                int contentLen = 0;
                int b;
                while ((b = in.read()) >= 0) {
                    if (b == '\n') {
                        String line = headBuf.toString("UTF-8");
                        if (line.endsWith("\r")) line = line.substring(0, line.length() - 1);
                        headBuf.reset();
                        if (reqLine.isEmpty()) reqLine = line;
                        else if (line.isEmpty()) break;
                        else if (line.toLowerCase(Locale.US).startsWith("content-length:")) {
                            try { contentLen = Integer.parseInt(line.substring(15).trim()); } catch (Throwable ignored) {}
                        }
                    } else {
                        headBuf.write(b);
                        if (headBuf.size() > 8192) break;
                    }
                }
                int len = Math.max(0, Math.min(contentLen, 8192));
                byte[] body = new byte[len];
                int off = 0;
                while (off < len) {
                    int n = in.read(body, off, len - off);
                    if (n < 0) break;
                    off += n;
                }
                if ((reqLine.contains("/api/localsend/v2/register") || reqLine.contains("/api/register"))
                        && off > 0 && !remoteIp.isEmpty() && !remoteIp.startsWith("127.")) {
                    PeerBean pb = parsePeerJson(new String(body, 0, off, StandardCharsets.UTF_8), remoteIp, 45822, "自动发现");
                    if (pb != null) onPeer.accept(pb);
                }
                String reply = buildDiscoveryPayload(devName, port, false).toString();
                byte[] rb = reply.getBytes(StandardCharsets.UTF_8);
                String http = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: " + rb.length + "\r\nConnection: close\r\n\r\n";
                OutputStream out = sock.getOutputStream();
                out.write(http.getBytes(StandardCharsets.UTF_8));
                out.write(rb);
                out.flush();
            } catch (Throwable ignored) {
            } finally {
                try { sock.close(); } catch (Throwable ignored) {}
            }
        }

        void close() {
            active = false;
            if (ss != null) {
                try { ss.close(); } catch (Throwable ignored) {}
            }
        }
    }

    private static boolean tcpProbeOpen(Network wifiNet, boolean vpnActive, String ip, int port, int timeoutMs) {
        String nonWifiLocal = findLocalIpForHostOnNonWifi(ip);
        boolean onNonWifi = !nonWifiLocal.isEmpty();
        Socket s = null;
        try {
            s = new Socket();
            s.connect(new InetSocketAddress(ip, port), timeoutMs);
            return true;
        } catch (Throwable e) {
            if (isEperm(e)) {
                recordEpermDiag(appCtx, "TCP 探测");
            }
            if (vpnActive && onNonWifi) {
                Socket s2 = null;
                try {
                    s2 = new Socket();
                    s2.bind(new InetSocketAddress(nonWifiLocal, 0));
                    s2.connect(new InetSocketAddress(ip, port), timeoutMs);
                    lastEpermBlocked = false;
                    return true;
                } catch (Throwable ignored) {
                } finally {
                    if (s2 != null) { try { s2.close(); } catch (Throwable ignored3) {} }
                }
            } else if (vpnActive && wifiNet != null && !onNonWifi) {
                Socket s2 = null;
                try {
                    s2 = wifiNet.getSocketFactory().createSocket();
                    s2.connect(new InetSocketAddress(ip, port), timeoutMs);
                    lastEpermBlocked = false;
                    return true;
                } catch (Throwable ignored) {
                } finally {
                    if (s2 != null) { try { s2.close(); } catch (Throwable ignored3) {} }
                }
            }
            return false;
        } finally {
            if (s != null) { try { s.close(); } catch (Throwable ignored) {} }
        }
    }

    public static ProbeDiag probeSingleHost(Context ctx, String host, int port) {
        init(ctx);
        resetEpermState();
        String h = host == null ? "" : host.trim();
        int p = port > 0 ? port : 45822;
        if (h.isEmpty()) return new ProbeDiag(false, null, "请先填写电脑 IP");
        Network wifiNet = findWifiNetwork(ctx);
        boolean vpnActive = hasActiveVpn(ctx);
        String nonWifiLocal = findLocalIpForHostOnNonWifi(h);
        boolean onNonWifi = !nonWifiLocal.isEmpty();
        String devName = Build.MODEL != null && !Build.MODEL.isEmpty() ? Build.MODEL : "Android";
        long t0 = System.currentTimeMillis();
        Exception lastErr = null;
        int attempts = (vpnActive && (onNonWifi || wifiNet != null)) ? 2 : 1;
        for (int attempt = 0; attempt < attempts; attempt++) {
            Socket s = null;
            try {
                if (attempt == 1 && onNonWifi) {
                    s = new Socket();
                    s.bind(new InetSocketAddress(nonWifiLocal, 0));
                } else {
                    s = (attempt == 0 || wifiNet == null || onNonWifi) ? new Socket() : wifiNet.getSocketFactory().createSocket();
                }
                s.connect(new InetSocketAddress(h, p), 1800);
                s.close();
                s = null;
                PeerBean pb = registerOrProbeHttp((attempt == 1 && !onNonWifi) ? wifiNet : null, vpnActive, h, p, devName, 0, "直连");
                long ms = System.currentTimeMillis() - t0;
                if (pb != null) {
                    return new ProbeDiag(true, pb, "已连通 " + pb.name + " (" + h + ":" + p + " · " + ms + "ms) ✓");
                }
                return new ProbeDiag(false, null, "端口 " + p + " 可达但未返回灵屿信息");
            } catch (Exception e) {
                lastErr = e;
                if (attempt == 0 && isEperm(e)) {
                    recordEpermDiag(ctx, "直连测试");
                }
            } finally {
                if (s != null) { try { s.close(); } catch (Throwable ignored) {} }
            }
        }
        if (lastEpermBlocked) {
            return new ProbeDiag(false, null, lastSocketDiag);
        }
        String err = lastErr == null ? "未知错误" : (lastErr.getClass().getSimpleName() + ": " + lastErr.getMessage());
        return new ProbeDiag(false, null, "直连失败 " + h + ":" + p + "（" + err + "）");
    }

    public static ScanResult discoverPeers(Context ctx, String preferredHost, int preferredPort, int timeoutMs, DiscoveryListener liveCb) {
        init(ctx);
        resetEpermState();
        final SocketDiag preDiag = diagnoseSocketState(ctx);
        final Map<String, PeerBean> found = new ConcurrentHashMap<>();
        final Network wifiNet = findWifiNetwork(ctx);
        final boolean vpnActive = hasActiveVpn(ctx);
        final List<LanIface> lanIfaces = enumerateLanInterfaces(ctx, wifiNet);
        final java.util.HashSet<String> localIps = new java.util.HashSet<>();
        boolean hasUsb = false;
        String firstUsbIp = "";
        for (LanIface li : lanIfaces) {
            localIps.add(li.ip);
            if (li.isUsb && firstUsbIp.isEmpty()) {
                hasUsb = true;
                firstUsbIp = li.ip;
            }
        }
        final String primaryIp = !lanIfaces.isEmpty() ? lanIfaces.get(0).ip : getWifiIpv4(ctx, wifiNet);
        if (!primaryIp.isEmpty()) localIps.add(primaryIp);
        final String primaryPrefix = prefix24(primaryIp);
        final String devName = Build.MODEL != null && !Build.MODEL.isEmpty() ? Build.MODEL : "Android";

        if (!preDiag.ok && (preDiag.socketEperm || !preDiag.hasAidInetGroup)) {
            lastEpermBlocked = true;
            lastSocketDiag = preDiag.summary;
            return new ScanResult(new ArrayList<>(), primaryIp, primaryPrefix, false, preDiag.summary);
        }

        final java.util.function.Consumer<PeerBean> emit = pb -> {
            if (pb == null) return;
            if (found.putIfAbsent(pb.id, pb) == null && liveCb != null) {
                try { liveCb.onPeerFound(pb); } catch (Throwable ignored) {}
            }
        };

        LocalPeerServer regSrv = new LocalPeerServer();
        regSrv.start(devName, emit);

        WifiManager.MulticastLock mlock = null;
        try {
            WifiManager wm = (WifiManager) ctx.getApplicationContext().getSystemService(Context.WIFI_SERVICE);
            if (wm != null) {
                mlock = wm.createMulticastLock("auraisle-discovery");
                mlock.setReferenceCounted(false);
                mlock.acquire();
            }
        } catch (Throwable ignored) {}

        final int regPortFinal = regSrv.port;
        final List<Integer> ports = new ArrayList<>();
        ports.add(45822);
        if (preferredPort > 0 && preferredPort != 45822) ports.add(preferredPort);

        // 1) t=0ms 并发直探：上次 IP + 全部已保存电脑 + 网关 + /proc/net/arp + ip neigh（秒连 USB 共享与热点）
        java.util.LinkedHashSet<String> seedHosts = new java.util.LinkedHashSet<>();
        if (preferredHost != null && !preferredHost.trim().isEmpty()) {
            seedHosts.add(preferredHost.trim());
        }
        try {
            Prefs p = new Prefs(ctx);
            for (Prefs.SavedPc sp : p.getSavedPcs()) {
                if (sp.host != null && !sp.host.trim().isEmpty()) {
                    seedHosts.add(sp.host.trim());
                }
            }
        } catch (Throwable ignored) {}
        collectGatewayAndArpHosts(ctx, wifiNet, primaryIp, seedHosts);
        tryCollectIpNeighHosts(localIps, seedHosts);
        if (!seedHosts.isEmpty()) {
            ExecutorService seedPool = Executors.newFixedThreadPool(Math.min(10, seedHosts.size()));
            for (final String sh : seedHosts) {
                seedPool.execute(() -> {
                    for (int p : ports) {
                        PeerBean pb = registerOrProbeHttp(wifiNet, vpnActive, sh, p, devName, regPortFinal, "直连");
                        if (pb != null) { emit.accept(pb); break; }
                    }
                });
            }
            seedPool.shutdown();
        }

        // 2) 全网卡组播（含 USB RNDIS/NCM/ECM、Wi-Fi、热点）+ mDNS `_auraisle._tcp.local` 查询
        MulticastSocket sock = null;
        ExecutorService fallbackPool = null;
        try {
            sock = new MulticastSocket(null);
            sock.setReuseAddress(true);
            sock.setBroadcast(true);
            try {
                sock.bind(new InetSocketAddress(COMPAT_DISCOVERY_PORT));
            } catch (Throwable busy) {
                sock.bind(new InetSocketAddress(0));
            }
            try { sock.setTimeToLive(4); } catch (Throwable ignored) {}
            boolean joinedAny = false;
            InetAddress mcastGroup = InetAddress.getByName(COMPAT_MCAST_ADDR);
            for (LanIface li : lanIfaces) {
                if (li.nif != null) {
                    try {
                        sock.joinGroup(new InetSocketAddress(mcastGroup, COMPAT_DISCOVERY_PORT), li.nif);
                        joinedAny = true;
                    } catch (Throwable ignored) {}
                }
            }
            if (!joinedAny) {
                try { sock.joinGroup(mcastGroup); } catch (Throwable ignored) {}
            }
            sock.setSoTimeout(160);

            byte[] annBytes = buildDiscoveryPayload(devName, regPortFinal, true).toString().getBytes(StandardCharsets.UTF_8);
            sendUdpBurstMulti(sock, annBytes, lanIfaces, primaryPrefix);
            sendMdnsQuery(sock);

            final java.util.HashSet<String> scannedPrefixes = new java.util.HashSet<>();
            long start = System.currentTimeMillis();
            boolean b1 = false, startedUsbScan = false, startedFallback = false;
            long deadline = start + Math.max(1400, Math.min(timeoutMs, 2400));
            byte[] buf = new byte[2048];
            while (System.currentTimeMillis() < deadline) {
                long elapsed = System.currentTimeMillis() - start;
                if (elapsed >= 180 && !found.isEmpty()) break;
                if (!b1 && elapsed >= 320) {
                    b1 = true;
                    sendUdpBurstMulti(sock, annBytes, lanIfaces, primaryPrefix);
                    sendMdnsQuery(sock);
                }
                // USB 共享网络通常只有 1~2 台直连设备，t=180ms 立即启动高速 /24 探测
                if (hasUsb && !startedUsbScan && elapsed >= 180 && found.isEmpty()) {
                    startedUsbScan = true;
                    if (fallbackPool == null) fallbackPool = Executors.newFixedThreadPool(32);
                    for (LanIface li : lanIfaces) {
                        if (!li.isUsb || li.prefix24.isEmpty() || !scannedPrefixes.add(li.prefix24)) continue;
                        final String pfx = li.prefix24;
                        final ExecutorService fp = fallbackPool;
                        for (int hostNum = 1; hostNum <= 254; hostNum++) {
                            final String ip = pfx + hostNum;
                            if (localIps.contains(ip) || seedHosts.contains(ip)) continue;
                            fp.execute(() -> {
                                if (Thread.currentThread().isInterrupted() || !found.isEmpty()) return;
                                for (int port : ports) {
                                    if (!tcpProbeOpen(wifiNet, vpnActive, ip, port, 240)) continue;
                                    PeerBean pb = registerOrProbeHttp(wifiNet, vpnActive, ip, port, devName, regPortFinal, "USB");
                                    if (pb != null) { emit.accept(pb); break; }
                                }
                            });
                        }
                    }
                }
                // 若 650ms 仍未发现设备，遍历全部其余活动网卡 /24 网段（含热点/Wi-Fi）
                if (!startedFallback && elapsed >= 650 && found.isEmpty()) {
                    startedFallback = true;
                    if (fallbackPool == null) fallbackPool = Executors.newFixedThreadPool(24);
                    java.util.ArrayList<String> remainPrefixes = new java.util.ArrayList<>();
                    for (LanIface li : lanIfaces) {
                        if (!li.prefix24.isEmpty() && scannedPrefixes.add(li.prefix24)) remainPrefixes.add(li.prefix24);
                    }
                    if (!primaryPrefix.isEmpty() && scannedPrefixes.add(primaryPrefix)) remainPrefixes.add(primaryPrefix);
                    final ExecutorService fp = fallbackPool;
                    for (final String pfx : remainPrefixes) {
                        for (int hostNum = 1; hostNum <= 254; hostNum++) {
                            final String ip = pfx + hostNum;
                            if (localIps.contains(ip) || seedHosts.contains(ip)) continue;
                            fp.execute(() -> {
                                if (Thread.currentThread().isInterrupted() || !found.isEmpty()) return;
                                for (int port : ports) {
                                    if (!tcpProbeOpen(wifiNet, vpnActive, ip, port, 260)) continue;
                                    PeerBean pb = registerOrProbeHttp(wifiNet, vpnActive, ip, port, devName, regPortFinal, "网段");
                                    if (pb != null) { emit.accept(pb); break; }
                                }
                            });
                        }
                    }
                }
                try {
                    DatagramPacket pkt = new DatagramPacket(buf, buf.length);
                    sock.receive(pkt);
                    String txt = new String(pkt.getData(), 0, pkt.getLength(), StandardCharsets.UTF_8);
                    InetAddress addr = pkt.getAddress();
                    if (addr == null) continue;
                    String host = addr.getHostAddress();
                    if (host == null || host.startsWith("127.") || localIps.contains(host)) continue;
                    PeerBean pb = parsePeerJson(txt, host, 45822, "自动发现");
                    if (pb != null) {
                        emit.accept(pb);
                        final String fh = pb.host;
                        final int fp = pb.port;
                        new Thread(() -> registerOrProbeHttp(wifiNet, vpnActive, fh, fp, devName, regPortFinal, "自动发现"), "aura-peer-ack").start();
                    }
                } catch (Throwable ignored) {}
            }
        } catch (Throwable e) {
            if (isEperm(e)) recordEpermDiag(ctx, "组播扫描");
        } finally {
            if (sock != null) sock.close();
            if (fallbackPool != null) {
                fallbackPool.shutdown();
                try { fallbackPool.awaitTermination(1200, TimeUnit.MILLISECONDS); } catch (InterruptedException ignored) {}
                fallbackPool.shutdownNow();
            }
            regSrv.close();
            if (mlock != null && mlock.isHeld()) {
                try { mlock.release(); } catch (Throwable ignored) {}
            }
        }

        List<PeerBean> list = new ArrayList<>(found.values());
        String subnetLabel = primaryPrefix.isEmpty() ? "" : (primaryPrefix + "0/24");
        String note;
        if (lanIfaces.isEmpty() && primaryIp.isEmpty() && list.isEmpty()) {
            note = "未检测到局域网连接，请确认已连接同一 Wi-Fi、热点或开启 USB 共享网络";
        } else if (list.isEmpty() && lastEpermBlocked) {
            note = lastSocketDiag.isEmpty() ? "系统拦截了联网权限 (EPERM)" : lastSocketDiag;
        } else if (list.isEmpty()) {
            String extra = vpnActive ? "（VPN 开启中）" : "";
            String netLabel = hasUsb ? ("USB 共享 " + firstUsbIp) : ("Wi-Fi " + primaryIp);
            note = netLabel + extra + " · 未发现电脑（确认电脑灵屿已开启，或手动输入 IP 连接）";
        } else {
            note = "已发现 " + list.size() + " 台电脑，点击即可连接";
        }
        return new ScanResult(list, primaryIp, subnetLabel, vpnActive && wifiNet != null, note);
    }

    private static void tryCollectIpNeighHosts(java.util.Set<String> localIps, java.util.Set<String> out) {
        java.lang.Process proc = null;
        try {
            proc = new ProcessBuilder("ip", "neigh", "show").redirectErrorStream(true).start();
            try (BufferedReader br = new BufferedReader(new InputStreamReader(proc.getInputStream(), StandardCharsets.UTF_8))) {
                String line;
                while ((line = br.readLine()) != null) {
                    String trimmed = line.trim();
                    if (trimmed.isEmpty() || trimmed.contains("FAILED") || trimmed.contains("INCOMPLETE")) continue;
                    String[] parts = trimmed.split("\\s+");
                    if (parts.length < 1) continue;
                    String ip = parts[0];
                    if (isPrivateLanIpv4(ip) && !isCgnatIpv4(ip) && !localIps.contains(ip)) {
                        out.add(ip);
                        if (out.size() >= 32) break;
                    }
                }
            }
        } catch (Throwable ignored) {
        } finally {
            if (proc != null) { try { proc.destroy(); } catch (Throwable ignored) {} }
        }
    }

    private static void sendUdpBurstMulti(MulticastSocket sock, byte[] payload, List<LanIface> lanIfaces, String fallbackPrefix) {
        if (lanIfaces == null || lanIfaces.isEmpty()) {
            sendUdpBurst(sock, payload, fallbackPrefix);
            return;
        }
        for (LanIface li : lanIfaces) {
            if (li.nif != null) {
                try { sock.setNetworkInterface(li.nif); } catch (Throwable ignored) {}
            }
            sendUdpBurst(sock, payload, li.prefix24);
        }
    }

    @SuppressWarnings("deprecation")
    private static void collectGatewayAndArpHosts(Context ctx, Network wifiNet, String wifiIp, java.util.Set<String> out) {
        if (ctx != null) {
            try {
                WifiManager wm = (WifiManager) ctx.getApplicationContext().getSystemService(Context.WIFI_SERVICE);
                if (wm != null) {
                    android.net.DhcpInfo di = wm.getDhcpInfo();
                    if (di != null && di.gateway != 0) {
                        int gw = di.gateway;
                        String ip = (gw & 0xff) + "." + ((gw >> 8) & 0xff) + "." + ((gw >> 16) & 0xff) + "." + ((gw >> 24) & 0xff);
                        if (isPrivateLanIpv4(ip) && !ip.equals(wifiIp)) out.add(ip);
                    }
                }
            } catch (Throwable ignored) {}
            if (wifiNet != null) {
                try {
                    ConnectivityManager cm = (ConnectivityManager) ctx.getApplicationContext().getSystemService(Context.CONNECTIVITY_SERVICE);
                    LinkProperties lp = cm != null ? cm.getLinkProperties(wifiNet) : null;
                    if (lp != null) {
                        for (android.net.RouteInfo ri : lp.getRoutes()) {
                            InetAddress gw = ri.getGateway();
                            if (gw instanceof Inet4Address) {
                                String ip = gw.getHostAddress();
                                if (isPrivateLanIpv4(ip) && !ip.equals(wifiIp)) out.add(ip);
                            }
                        }
                    }
                } catch (Throwable ignored) {}
            }
        }
        File arp = new File("/proc/net/arp");
        if (arp.exists() && arp.canRead()) {
            try (BufferedReader br = new BufferedReader(new InputStreamReader(new FileInputStream(arp), StandardCharsets.UTF_8))) {
                String line;
                boolean first = true;
                while ((line = br.readLine()) != null) {
                    if (first) { first = false; continue; }
                    String[] parts = line.trim().split("\\s+");
                    if (parts.length < 4) continue;
                    String ip = parts[0];
                    String mac = parts[3];
                    if ("00:00:00:00:00:00".equals(mac)) continue;
                    if (isPrivateLanIpv4(ip) && !isCgnatIpv4(ip) && !ip.equals(wifiIp)) {
                        out.add(ip);
                        if (out.size() >= 24) break;
                    }
                }
            } catch (Throwable ignored) {}
        }
    }

    private static void sendMdnsQuery(MulticastSocket sock) {
        try {
            // Minimal DNS-SD PTR query for _auraisle._tcp.local
            ByteArrayOutputStream q = new ByteArrayOutputStream(64);
            q.write(new byte[]{0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0});
            String[] labels = new String[]{"_auraisle", "_tcp", "local"};
            for (String lbl : labels) {
                byte[] b = lbl.getBytes(StandardCharsets.US_ASCII);
                q.write(b.length);
                q.write(b);
            }
            q.write(new byte[]{0, 0, 12, 0, 1}); // terminator, PTR (12), IN (1)
            byte[] pkt = q.toByteArray();
            sock.send(new DatagramPacket(pkt, pkt.length, InetAddress.getByName(MDNS_MCAST_ADDR), MDNS_PORT));
        } catch (Throwable ignored) {}
    }

    private static void sendUdpBurst(MulticastSocket sock, byte[] payload, String prefix) {
        try { sock.send(new DatagramPacket(payload, payload.length, InetAddress.getByName(COMPAT_MCAST_ADDR), COMPAT_DISCOVERY_PORT)); } catch (Throwable ignored) {}
        try { sock.send(new DatagramPacket(payload, payload.length, InetAddress.getByName(COMPAT_MCAST_ADDR), DISCOVERY_PORT)); } catch (Throwable ignored) {}
        if (prefix != null && !prefix.isEmpty()) {
            try { sock.send(new DatagramPacket(payload, payload.length, InetAddress.getByName(prefix + "255"), COMPAT_DISCOVERY_PORT)); } catch (Throwable ignored) {}
            try { sock.send(new DatagramPacket(payload, payload.length, InetAddress.getByName(prefix + "255"), DISCOVERY_PORT)); } catch (Throwable ignored) {}
        }
    }

    /** 仅在开启 VPN 时才尝试 wifiNet 绑定回退，彻底避免 ColorOS 无 VPN 环境下触发 fwmark EPERM。 */
    private static HttpResult executeHttp(
            Network wifiNet,
            boolean vpnActive,
            String urlStr,
            String method,
            String token,
            String contentType,
            byte[] body,
            int connectMs,
            int readMs
    ) throws Exception {
        return executeHttpFull(wifiNet, vpnActive, urlStr, method, token, contentType, body, connectMs, readMs, null);
    }

    private static HttpResult executeHttpFull(
            Network wifiNet,
            boolean vpnActive,
            String urlStr,
            String method,
            String token,
            String contentType,
            byte[] body,
            int connectMs,
            int readMs,
            Map<String, String> extraHeaders
    ) throws Exception {
        URL url = new URL(urlStr);
        String host = url.getHost();
        boolean canTryWifi = vpnActive && wifiNet != null && isPrivateLanIpv4(host) && !isHostOnLocalNonWifiInterface(host);
        Exception firstErr = null;
        for (int attempt = 0; attempt < (canTryWifi ? 2 : 1); attempt++) {
            HttpURLConnection conn = null;
            try {
                conn = (attempt == 0)
                        ? (HttpURLConnection) url.openConnection(Proxy.NO_PROXY)
                        : (HttpURLConnection) wifiNet.openConnection(url, Proxy.NO_PROXY);
                conn.setRequestMethod(method);
                conn.setConnectTimeout(connectMs);
                conn.setReadTimeout(readMs);
                conn.setUseCaches(false);
                if (token != null && !token.isEmpty()) conn.setRequestProperty("X-Aura-Token", token);
                if (contentType != null && !contentType.isEmpty()) conn.setRequestProperty("Content-Type", contentType);
                if (extraHeaders != null) {
                    for (Map.Entry<String, String> e : extraHeaders.entrySet()) {
                        conn.setRequestProperty(e.getKey(), e.getValue());
                    }
                }
                if (body != null) {
                    conn.setDoOutput(true);
                    conn.setFixedLengthStreamingMode(body.length);
                    try (OutputStream os = conn.getOutputStream()) {
                        os.write(body);
                    }
                }
                int code = conn.getResponseCode();
                byte[] raw = readAllBytes(code >= 400 ? conn.getErrorStream() : conn.getInputStream());
                String enc = conn.getHeaderField("X-Aura-Enc");
                String nonce = conn.getHeaderField("X-Aura-Nonce");
                String fp = conn.getHeaderField("X-Aura-Fingerprint");
                String text = AuraCrypto.ENC_SINGLE.equals(enc) ? "" : new String(raw, StandardCharsets.UTF_8);
                return new HttpResult(code, text, raw, enc, nonce, fp);
            } catch (Exception e) {
                cachedNetCheckAt = 0L;
                if (attempt == 0) {
                    firstErr = e;
                    if (isEperm(e) && !canTryWifi) {
                        recordEpermDiag(appCtx, "HTTP 请求");
                        throw new Exception(lastSocketDiag);
                    }
                } else {
                    if (isEperm(firstErr)) {
                        recordEpermDiag(appCtx, "HTTP 请求");
                        throw new Exception(lastSocketDiag);
                    }
                    throw firstErr != null ? firstErr : e;
                }
            } finally {
                if (conn != null) conn.disconnect();
            }
        }
        throw firstErr != null ? firstErr : new Exception("网络请求失败");
    }

    private static HttpResult execDefault(String urlStr, String method, String token, String contentType, byte[] body, int timeoutMs) throws Exception {
        return executeHttp(findWifiNetwork(appCtx), hasActiveVpn(appCtx), urlStr, method, token, contentType, body, timeoutMs, timeoutMs);
    }

    private static void verifyOrPinFingerprint(Prefs prefs, Endpoint ep, String fp) throws SecurityException {
        if (ep == null || fp == null || fp.trim().isEmpty()) return;
        String clean = fp.trim();
        String pinned = ep.fingerprint;
        if (pinned.isEmpty()) {
            if (prefs != null) {
                if (ep.host.equals(prefs.getHost()) && ep.port == prefs.getPort()) {
                    prefs.setPcFingerprint(clean);
                }
                prefs.updateSavedPcFingerprint(ep.host, ep.port, clean);
            }
        } else if (!pinned.equals(clean)) {
            throw new SecurityException("电脑身份指纹不匹配（可能遭遇局域网中间人或 IP 被复用），请在连接页重新配对");
        }
    }

    private static void verifyOrPinFingerprint(Prefs prefs, String fp) throws SecurityException {
        verifyOrPinFingerprint(prefs, Endpoint.fromPrefs(prefs), fp);
    }

    /** 端到端加密请求（F9）：支持多电脑独立 Endpoint 与 TOFU 指纹校验，自动回退兼容旧版未启用加密的 PC。 */
    private static HttpResult execAuthed(Prefs prefs, Endpoint ep, String pathWithQuery, String method, String innerContentType, byte[] plainBody, int timeoutMs) throws Exception {
        String pathOnly = pathWithQuery;
        int q = pathWithQuery.indexOf('?');
        if (q >= 0) pathOnly = pathWithQuery.substring(0, q);
        byte[] aad = pathOnly.getBytes(StandardCharsets.UTF_8);
        String tok = ep.token;
        boolean useEnc = ep.e2ee && tok != null && !tok.isEmpty();

        Map<String, String> hdrs = new java.util.HashMap<>();
        hdrs.put("X-Aura-Device-Name", ep.myDeviceName);
        String wireContentType = innerContentType;
        byte[] wireBody = plainBody;
        if (useEnc) {
            hdrs.put("X-Aura-Accept-Enc", AuraCrypto.ENC_SINGLE);
            if (plainBody != null) {
                AuraCrypto.EncResult enc = AuraCrypto.encrypt(tok, aad, plainBody);
                hdrs.put("X-Aura-Enc", AuraCrypto.ENC_SINGLE);
                hdrs.put("X-Aura-Nonce", enc.nonceB64);
                if (innerContentType != null && !innerContentType.isEmpty()) {
                    hdrs.put("X-Aura-Inner-Type", innerContentType);
                }
                wireContentType = "application/octet-stream";
                wireBody = enc.ciphertext;
            }
        }
        int connectMs = Math.min(timeoutMs, 2200);
        HttpResult r = executeHttpFull(
                findWifiNetwork(appCtx), hasActiveVpn(appCtx),
                ep.baseUrl() + pathWithQuery, method, tok,
                wireContentType, wireBody, connectMs, timeoutMs, hdrs
        );
        verifyOrPinFingerprint(prefs, ep, r.fingerprint);
        if (AuraCrypto.ENC_SINGLE.equals(r.encMode) && !r.nonceB64.isEmpty()) {
            byte[] dec = AuraCrypto.decrypt(tok, r.nonceB64, aad, r.rawBytes);
            return new HttpResult(r.code, new String(dec, StandardCharsets.UTF_8), dec, r.encMode, r.nonceB64, r.fingerprint);
        }
        return r;
    }

    private static HttpResult execAuthed(Prefs prefs, String pathWithQuery, String method, String innerContentType, byte[] plainBody, int timeoutMs) throws Exception {
        return execAuthed(prefs, Endpoint.fromPrefs(prefs), pathWithQuery, method, innerContentType, plainBody, timeoutMs);
    }

    private static HttpURLConnection openPlainOrWifi(boolean useWifi, String urlStr, String method, String token, int connectMs, int readMs) throws Exception {
        URL url = new URL(urlStr);
        boolean vpn = hasActiveVpn(appCtx);
        String host = url.getHost();
        Network wifiNet = (useWifi && vpn && !isHostOnLocalNonWifiInterface(host)) ? findWifiNetwork(appCtx) : null;
        HttpURLConnection conn = (wifiNet != null && isPrivateLanIpv4(url.getHost()))
                ? (HttpURLConnection) wifiNet.openConnection(url, Proxy.NO_PROXY)
                : (HttpURLConnection) url.openConnection(Proxy.NO_PROXY);
        conn.setRequestMethod(method);
        conn.setConnectTimeout(connectMs);
        conn.setReadTimeout(readMs);
        conn.setUseCaches(false);
        if (token != null && !token.isEmpty()) conn.setRequestProperty("X-Aura-Token", token);
        return conn;
    }

    private static byte[] readAllBytes(InputStream in) throws Exception {
        if (in == null) return new byte[0];
        ByteArrayOutputStream bos = new ByteArrayOutputStream();
        byte[] buf = new byte[8192];
        int n;
        while ((n = in.read(buf)) >= 0) bos.write(buf, 0, n);
        return bos.toByteArray();
    }

    private static String readAll(InputStream in) throws Exception {
        return new String(readAllBytes(in), StandardCharsets.UTF_8);
    }

    /** 一键免密连接：携带已知受信任令牌时电脑端免弹窗直接放行，否则向电脑发起弹窗审批请求。 */
    public static JSONObject requestPasswordlessPairFull(String host, int port, String deviceName, List<String> knownTokens) throws Exception {
        resetEpermState();
        JSONObject req = new JSONObject();
        req.put("device_name", deviceName);
        if (knownTokens != null && !knownTokens.isEmpty()) {
            JSONArray arr = new JSONArray();
            String first = null;
            for (String t : knownTokens) {
                if (t == null) continue;
                String trimmed = t.trim();
                if (trimmed.isEmpty()) continue;
                boolean dup = false;
                for (int i = 0; i < arr.length(); i++) {
                    if (trimmed.equals(arr.optString(i))) { dup = true; break; }
                }
                if (!dup) {
                    if (first == null) first = trimmed;
                    arr.put(trimmed);
                }
            }
            if (first != null) req.put("token", first);
            if (arr.length() > 0) req.put("tokens", arr);
        }
        byte[] body = req.toString().getBytes(StandardCharsets.UTF_8);
        HttpResult r = execDefault("http://" + host + ":" + port + "/api/mobile/pair/request", "POST", null,
                "application/json; charset=utf-8", body, 5000);
        if (r.code < 200 || r.code >= 300) throw new Exception("HTTP " + r.code + " " + r.body);
        return new JSONObject(r.body.isEmpty() ? "{}" : r.body);
    }

    public static String requestPasswordlessPair(String host, int port, String deviceName) throws Exception {
        JSONObject obj = requestPasswordlessPairFull(host, port, deviceName, null);
        return obj.optString("request_id", "");
    }

    public static JSONObject pollPasswordlessPair(String host, int port, String reqId) throws Exception {
        return pollPasswordlessPair(host, port, reqId, false);
    }

    public static JSONObject pollPasswordlessPair(String host, int port, String reqId, boolean longPoll) throws Exception {
        String url = "http://" + host + ":" + port + "/api/mobile/pair/poll?id=" + URLEncoder.encode(reqId, "UTF-8")
                + (longPoll ? "&wait=1" : "");
        HttpResult r = executeHttp(findWifiNetwork(appCtx), hasActiveVpn(appCtx), url, "GET",
                null, null, null, 5000, longPoll ? 15000 : 5000);
        if (r.code >= 400 && r.code != 404) throw new Exception("HTTP " + r.code);
        return new JSONObject(r.body.isEmpty() ? "{}" : r.body);
    }

    public static JSONObject exchangeSession(String host, int port, String token, String pin, String deviceName) throws Exception {
        resetEpermState();
        JSONObject req = new JSONObject();
        req.put("device_name", deviceName);
        if (pin != null && !pin.isEmpty()) req.put("pin", pin);
        else req.put("token", token);
        byte[] body = req.toString().getBytes(StandardCharsets.UTF_8);
        HttpResult r = execDefault("http://" + host + ":" + port + "/api/mobile/session/exchange", "POST", null,
                "application/json; charset=utf-8", body, 5000);
        if (r.code < 200 || r.code >= 300) throw new Exception("HTTP " + r.code + " " + r.body);
        return new JSONObject(r.body);
    }

    public static JSONObject fetchState(Prefs prefs) throws Exception {
        HttpResult r = execAuthed(prefs, "/api/mobile/state", "GET", null, null, 5000);
        if (r.code < 200 || r.code >= 300) throw new Exception("HTTP " + r.code);
        return new JSONObject(r.body);
    }

    public static JSONObject fetchRemoteStatus(Prefs prefs, Endpoint ep) throws Exception {
        HttpResult r = execAuthed(prefs, ep, "/api/mobile/remote/status", "GET", null, null, 5000);
        if (r.code < 200 || r.code >= 300) throw new Exception("HTTP " + r.code);
        JSONObject obj = new JSONObject(r.body);
        String mac = obj.optString("mac", "").trim();
        if (!mac.isEmpty() && !mac.equals(ep.macAddr) && prefs != null) {
            prefs.updateSavedPcMac(ep.host, ep.port, mac);
            if (ep.host.equals(prefs.getHost()) && ep.port == prefs.getPort()) {
                prefs.setPcMac(mac);
            }
        }
        return obj;
    }

    public static JSONObject fetchRemoteStatus(Prefs prefs) throws Exception {
        return fetchRemoteStatus(prefs, Endpoint.fromPrefs(prefs));
    }

    public static boolean postClipboardText(Prefs prefs, Endpoint ep, String text) {
        if (ep == null || !ep.hasConnection() || text == null || text.isEmpty()) return false;
        byte[] payload = text.getBytes(StandardCharsets.UTF_8);
        for (int attempt = 0; attempt < 2; attempt++) {
            try {
                HttpResult r = execAuthed(prefs, ep, "/api/mobile/clipboard", "POST",
                        "text/plain; charset=utf-8", payload, 5000);
                if (r.code >= 200 && r.code < 300) return true;
                if (r.code >= 400 && r.code < 500 && r.code != 408 && r.code != 429) return false;
            } catch (Throwable ignored) {}
            if (attempt == 0) {
                try { Thread.sleep(260L); } catch (InterruptedException ie) { return false; }
            }
        }
        return false;
    }

    public static boolean postClipboardText(Prefs prefs, String text) {
        return postClipboardText(prefs, Endpoint.fromPrefs(prefs), text);
    }

    public static String getClipboardText(Prefs prefs) {
        if (!prefs.hasConnection()) return "";
        try {
            HttpResult r = execAuthed(prefs, "/api/mobile/clipboard", "GET", null, null, 5000);
            if (r.code >= 200 && r.code < 300) return r.body;
        } catch (Throwable ignored) {}
        return "";
    }

    public static boolean postMedia(Prefs prefs, String action) {
        return postMedia(prefs, Endpoint.fromPrefs(prefs), action);
    }

    public static boolean postMedia(Prefs prefs, Endpoint ep, String action) {
        return postJsonOk(prefs, ep, "/api/mobile/remote/media", "{\"action\":\"" + action + "\"}");
    }

    public static boolean postMediaSeek(Prefs prefs, Endpoint ep, long positionMs) {
        long clamped = Math.max(0L, positionMs);
        return postJsonOk(prefs, ep, "/api/mobile/remote/media", "{\"action\":\"seek\",\"position_ms\":" + clamped + "}");
    }

    public static boolean postVolume(Prefs prefs, int pct) {
        int clamped = Math.max(0, Math.min(100, pct));
        return postJsonOk(prefs, "/api/mobile/remote/media", "{\"action\":\"set_volume\",\"volume\":" + clamped + "}");
    }

    public static Bitmap fetchRemoteScreenshot(Prefs prefs, int maxW) throws Exception {
        return fetchRemoteScreenshot(prefs, Endpoint.fromPrefs(prefs), maxW);
    }

    public static Bitmap fetchRemoteScreenshot(Prefs prefs, Endpoint ep, int maxW) throws Exception {
        return fetchRemoteScreenshot(prefs, ep, maxW, 0);
    }

    public static Bitmap fetchRemoteScreenshot(Prefs prefs, Endpoint ep, int maxW, int monitorIdx) throws Exception {
        if (ep == null || !ep.hasConnection()) throw new Exception("尚未连接电脑");
        int cw = Math.max(320, Math.min(1920, maxW));
        String monQ = monitorIdx > 0 ? ("&monitor=" + monitorIdx) : "";
        HttpResult r = execAuthed(prefs, ep, "/api/mobile/remote/screenshot?max_w=" + cw + monQ, "GET", null, null, 12000);
        if (r.code == 403) throw new Exception("查看电脑屏幕需要「已信任设备」，请先点击「申请设为信任设备」");
        if (r.code < 200 || r.code >= 300) throw new Exception("获取屏幕快照失败 (HTTP " + r.code + ")");
        Bitmap bmp = BitmapFactory.decodeByteArray(r.rawBytes, 0, r.rawBytes.length);
        if (bmp == null) throw new Exception("屏幕快照解码失败");
        return bmp;
    }

    /** 持久低延迟屏幕帧流（支持 AES-256-GCM 分块加密与明文 frames-v1 协议，404 自动回退单帧轮询）。 */
    public static void streamRemoteScreen(
            Prefs prefs,
            int maxW,
            int fps,
            int quality,
            AtomicBoolean active,
            HttpURLConnection[] connHolder,
            ScreenFrameCallback cb
    ) {
        streamRemoteScreen(prefs, maxW, fps, quality, 8_000_000, "h264", active, connHolder, cb);
    }

    /** 持久低延迟屏幕帧流（默认 H.264 1080p60 硬件编解码，不支持时自动回落高清 JPEG；全程 E2EE）。 */
    public static void streamRemoteScreen(
            Prefs prefs,
            int maxW,
            int fps,
            int quality,
            int bitrate,
            String codecPref,
            AtomicBoolean active,
            HttpURLConnection[] connHolder,
            ScreenFrameCallback cb
    ) {
        streamRemoteScreen(prefs, Endpoint.fromPrefs(prefs), maxW, fps, quality, bitrate, codecPref, active, connHolder, cb);
    }

    public static void streamRemoteScreen(
            Prefs prefs,
            Endpoint ep,
            int maxW,
            int fps,
            int quality,
            int bitrate,
            String codecPref,
            AtomicBoolean active,
            HttpURLConnection[] connHolder,
            ScreenFrameCallback cb
    ) {
        streamRemoteScreen(prefs, ep, maxW, fps, quality, bitrate, codecPref, 0, active, connHolder, cb);
    }

    public static void streamRemoteScreen(
            Prefs prefs,
            Endpoint ep,
            int maxW,
            int fps,
            int quality,
            int bitrate,
            String codecPref,
            int monitorIdx,
            AtomicBoolean active,
            HttpURLConnection[] connHolder,
            ScreenFrameCallback cb
    ) {
        if (ep == null || !ep.hasConnection()) {
            cb.onError("尚未连接电脑", false);
            return;
        }
        int cw = Math.max(320, Math.min(2560, maxW));
        int cf = Math.max(4, Math.min(60, fps));
        int cq = Math.max(45, Math.min(92, quality));
        int cbps = Math.max(1_500_000, Math.min(20_000_000, bitrate));
        String reqCodec = "jpeg".equalsIgnoreCase(codecPref) ? "jpeg" : "h264";
        String monQ = monitorIdx > 0 ? ("&monitor=" + monitorIdx) : "";
        String urlStr = ep.baseUrl() + "/api/mobile/remote/screen-stream?codec=" + reqCodec
                + "&max_w=" + cw + "&fps=" + cf + "&q=" + cq + "&bitrate=" + cbps + monQ;
        HttpURLConnection conn = null;
        try {
            conn = openPlainOrWifi(false, urlStr, "GET", ep.token, 5000, 10_000);
            conn.setRequestProperty("X-Aura-Stream", "frames-v1");
            conn.setRequestProperty("X-Aura-Device-Name", ep.myDeviceName);
            if (ep.e2ee && !ep.token.isEmpty()) {
                conn.setRequestProperty("X-Aura-Accept-Enc", AuraCrypto.ENC_CHUNKED);
            }
            if (connHolder != null && connHolder.length > 0) connHolder[0] = conn;
            int code = conn.getResponseCode();
            if (code == 404) {
                cb.onError("电脑端为旧版，已自动切回快照刷新", true);
                return;
            }
            if (code == 403) {
                cb.onError("查看电脑屏幕需要「已信任设备」，请先点击「申请设为信任设备」", false);
                return;
            }
            if (code == 429) {
                cb.onError("当前看屏连接数已满，请稍后再试", false);
                return;
            }
            if (code < 200 || code >= 300) {
                cb.onError("连接屏幕流失败 (HTTP " + code + ")", false);
                return;
            }
            verifyOrPinFingerprint(prefs, ep, conn.getHeaderField("X-Aura-Fingerprint"));
            String videoCodec = conn.getHeaderField("X-Aura-Video-Codec");
            boolean isH264 = "h264".equalsIgnoreCase(videoCodec);
            int vidW = 0, vidH = 0;
            try { String s = conn.getHeaderField("X-Aura-Video-Width"); if (s != null) vidW = Integer.parseInt(s.trim()); } catch (Throwable ignored) {}
            try { String s = conn.getHeaderField("X-Aura-Video-Height"); if (s != null) vidH = Integer.parseInt(s.trim()); } catch (Throwable ignored) {}
            cb.onVideoConfig(isH264 ? "h264" : "jpeg", vidW, vidH);

            String encMode = conn.getHeaderField("X-Aura-Enc");
            String nonceB64 = conn.getHeaderField("X-Aura-Nonce");
            boolean isEnc = AuraCrypto.ENC_CHUNKED.equals(encMode) && nonceB64 != null && !nonceB64.isEmpty();
            byte[] baseNonce = isEnc ? AuraCrypto.decodeB64(nonceB64) : null;
            byte[] key = isEnc ? AuraCrypto.deriveKey(ep.token) : null;
            byte[] aadPrefix = "remote-screen".getBytes(StandardCharsets.UTF_8);
            javax.crypto.spec.SecretKeySpec sk = isEnc ? new javax.crypto.spec.SecretKeySpec(key, "AES") : null;
            javax.crypto.Cipher cipher = isEnc ? javax.crypto.Cipher.getInstance("AES/GCM/NoPadding") : null;

            java.io.DataInputStream din = new java.io.DataInputStream(new java.io.BufferedInputStream(conn.getInputStream(), 131072));
            long idx = 0L;
            byte[] frameBuf = new byte[256 * 1024];
            long prevAt = System.currentTimeMillis();
            while (active.get()) {
                int len;
                try {
                    len = din.readInt();
                } catch (java.io.EOFException eof) {
                    break;
                }
                if (len == 0) break;
                if (len < 0 || len > 8 * 1024 * 1024) {
                    cb.onError("屏幕流帧长度异常", false);
                    return;
                }
                if (frameBuf.length < len) frameBuf = new byte[len];
                din.readFully(frameBuf, 0, len);
                byte[] plain;
                if (isEnc) {
                    byte[] nonce = AuraCrypto.chunkNonce(baseNonce, idx);
                    byte[] aad = new byte[aadPrefix.length + 8];
                    System.arraycopy(aadPrefix, 0, aad, 0, aadPrefix.length);
                    for (int i = 0; i < 8; i++) {
                        aad[aadPrefix.length + i] = (byte) ((idx >>> (56 - i * 8)) & 0xFF);
                    }
                    cipher.init(javax.crypto.Cipher.DECRYPT_MODE, sk, new javax.crypto.spec.GCMParameterSpec(128, nonce));
                    cipher.updateAAD(aad);
                    plain = cipher.doFinal(frameBuf, 0, len);
                    idx++;
                } else {
                    plain = java.util.Arrays.copyOf(frameBuf, len);
                }
                if (plain.length <= 1) continue; // 心跳帧
                if (isH264 && plain.length > 6 && plain[0] == 0x01) {
                    int w = ((plain[1] & 0xFF) << 8) | (plain[2] & 0xFF);
                    int h = ((plain[3] & 0xFF) << 8) | (plain[4] & 0xFF);
                    boolean isKey = (plain[5] & 1) != 0;
                    byte[] nal = java.util.Arrays.copyOfRange(plain, 6, plain.length);
                    cb.onH264AccessUnit(nal, w, h, isKey);
                } else {
                    long now = System.currentTimeMillis();
                    long dt = Math.max(1L, now - prevAt);
                    prevAt = now;
                    cb.onFrame(plain, dt);
                }
            }
        } catch (Throwable e) {
            if (active.get()) {
                cb.onError(e.getMessage() == null ? "屏幕流已断开" : e.getMessage(), false);
            }
        } finally {
            if (connHolder != null && connHolder.length > 0 && connHolder[0] == conn) connHolder[0] = null;
            if (conn != null) conn.disconnect();
        }
    }

    public static Bitmap fetchMediaCover(Prefs prefs) {
        return fetchMediaCover(prefs, Endpoint.fromPrefs(prefs));
    }

    public static Bitmap fetchMediaCover(Prefs prefs, Endpoint ep) {
        if (prefs == null || ep == null || !ep.hasConnection()) return null;
        try {
            HttpResult r = execAuthed(prefs, ep, "/api/mobile/remote/media-cover", "GET", null, null, 6000);
            if (r.code < 200 || r.code >= 300 || r.rawBytes.length == 0) return null;
            return BitmapFactory.decodeByteArray(r.rawBytes, 0, r.rawBytes.length);
        } catch (Throwable ignored) {
            return null;
        }
    }

    public static JSONObject fetchMediaLyrics(Prefs prefs, Endpoint ep) {
        if (prefs == null || ep == null || !ep.hasConnection()) return null;
        try {
            HttpResult r = execAuthed(prefs, ep, "/api/mobile/remote/media-lyrics", "GET", null, null, 4000);
            if (r.code < 200 || r.code >= 300 || r.body == null || r.body.isEmpty()) return null;
            return new JSONObject(r.body);
        } catch (Throwable ignored) {
            return null;
        }
    }

    public static boolean postBrightness(Prefs prefs, int pct) {
        int clamped = Math.max(0, Math.min(100, pct));
        return postJsonOk(prefs, "/api/mobile/remote/brightness", "{\"pct\":" + clamped + "}");
    }

    public static boolean postPetSay(Prefs prefs, String text) {
        if (text == null || text.trim().isEmpty()) return false;
        try {
            JSONObject obj = new JSONObject();
            obj.put("action", "say");
            obj.put("text", text.trim());
            return postJsonOk(prefs, "/api/mobile/island/pet", obj.toString());
        } catch (Throwable ignored) {
            return false;
        }
    }

    public static boolean postRemoteAbsClick(Prefs prefs, float xNorm, float yNorm, String button) {
        return postRemoteAbsClick(prefs, Endpoint.fromPrefs(prefs), xNorm, yNorm, button);
    }

    public static JSONObject fetchRemoteMonitors(Prefs prefs, Endpoint ep) throws Exception {
        HttpResult r = execAuthed(prefs, ep, "/api/mobile/remote/monitors", "GET", null, null, 3500);
        if (r.code < 200 || r.code >= 300) throw new Exception("HTTP " + r.code);
        return new JSONObject(r.body);
    }

    public static JSONArray fetchAppMixer(Prefs prefs) throws Exception {
        HttpResult r = execAuthed(prefs, Endpoint.fromPrefs(prefs), "/api/mobile/remote/mixer", "GET", null, null, 4000);
        if (r.code < 200 || r.code >= 300) throw new Exception("HTTP " + r.code);
        JSONObject jo = new JSONObject(r.body);
        JSONArray arr = jo.optJSONArray("apps");
        return arr == null ? new JSONArray() : arr;
    }

    public static boolean postAppMixerVolume(Prefs prefs, int pid, Integer volumePct, Boolean muted) {
        try {
            JSONObject obj = new JSONObject();
            obj.put("pid", pid);
            if (volumePct != null) obj.put("volume_pct", Math.max(0, Math.min(100, volumePct)));
            if (muted != null) obj.put("muted", muted);
            return postJsonOk(prefs, Endpoint.fromPrefs(prefs), "/api/mobile/remote/mixer", obj.toString());
        } catch (Throwable ignored) {
            return false;
        }
    }

    public static JSONArray fetchSnippets(Prefs prefs) throws Exception {
        HttpResult r = execAuthed(prefs, Endpoint.fromPrefs(prefs), "/api/mobile/snippets", "GET", null, null, 3500);
        if (r.code < 200 || r.code >= 300) throw new Exception("HTTP " + r.code);
        JSONArray arr = new JSONObject(r.body).optJSONArray("snippets");
        return arr == null ? new JSONArray() : arr;
    }

    public static boolean postSnippetAction(Prefs prefs, JSONObject body) {
        return postJsonOk(prefs, Endpoint.fromPrefs(prefs), "/api/mobile/snippets", body.toString());
    }

    public static boolean postRemoteLaser(Prefs prefs, float xNorm, float yNorm, boolean visible, int monitorIdx) {
        return postRemoteLaserHandshake(prefs, xNorm, yNorm, visible, monitorIdx) != null;
    }

    public static JSONObject postRemoteLaserHandshake(Prefs prefs, float xNorm, float yNorm, boolean visible, int monitorIdx) {
        try {
            JSONObject obj = new JSONObject();
            obj.put("x", Math.max(0f, Math.min(1f, xNorm)));
            obj.put("y", Math.max(0f, Math.min(1f, yNorm)));
            obj.put("visible", visible);
            if (monitorIdx > 0) obj.put("monitor", monitorIdx);
            HttpResult r = execAuthed(prefs, Endpoint.fromPrefs(prefs), "/api/mobile/remote/laser", "POST",
                    "application/json; charset=utf-8", obj.toString().getBytes(StandardCharsets.UTF_8), 2500);
            if (r.code >= 200 && r.code < 300) {
                return new JSONObject(r.body);
            }
        } catch (Throwable ignored) {}
        return null;
    }

    public static JSONObject fetchWatcherStatus(Prefs prefs) throws Exception {
        HttpResult r = execAuthed(prefs, Endpoint.fromPrefs(prefs), "/api/mobile/remote/watcher", "GET", null, null, 3500);
        if (r.code < 200 || r.code >= 300) throw new Exception("HTTP " + r.code);
        return new JSONObject(r.body);
    }

    public static JSONObject postWatcher(Prefs prefs, JSONObject body) throws Exception {
        HttpResult r = execAuthed(prefs, Endpoint.fromPrefs(prefs), "/api/mobile/remote/watcher", "POST",
                "application/json; charset=utf-8", body.toString().getBytes(StandardCharsets.UTF_8), 4000);
        if (r.code < 200 || r.code >= 300) throw new Exception("HTTP " + r.code);
        return new JSONObject(r.body);
    }

    public static Bitmap fetchWatcherSnapshot(Prefs prefs) {
        try {
            HttpResult r = execAuthed(prefs, Endpoint.fromPrefs(prefs), "/api/mobile/remote/watcher-snapshot", "GET", null, null, 4500);
            if (r.code >= 200 && r.code < 300 && r.rawBytes != null && r.rawBytes.length > 0) {
                return BitmapFactory.decodeByteArray(r.rawBytes, 0, r.rawBytes.length);
            }
        } catch (Throwable ignored) {}
        return null;
    }

    public static boolean postRemoteKey(Prefs prefs, String code) {
        if (code == null || code.isEmpty()) return false;
        try {
            JSONObject obj = new JSONObject();
            obj.put("kind", "key");
            obj.put("code", code);
            return postRemoteInput(prefs, Endpoint.fromPrefs(prefs), obj);
        } catch (Throwable ignored) {
            return false;
        }
    }

    public static JSONObject postCameraPaste(Prefs prefs, byte[] jpegBytes, boolean ocrMode, boolean autoPaste) throws Exception {
        String path = "/api/mobile/remote/camera-paste?mode=" + (ocrMode ? "ocr" : "image") + "&auto_paste=" + (autoPaste ? "1" : "0");
        HttpResult r = execAuthed(prefs, Endpoint.fromPrefs(prefs), path, "POST", "image/jpeg", jpegBytes, 15000);
        return new JSONObject(r.body == null || r.body.isEmpty() ? "{\"ok\":false}" : r.body);
    }

    public static boolean postProximity(Prefs prefs, boolean present) {
        return postJsonOk(prefs, Endpoint.fromPrefs(prefs), "/api/mobile/remote/proximity", "{\"present\":" + present + "}");
    }

    public static boolean postAiPrompt(Prefs prefs, String tool, String project, int pid, String prompt, boolean autoEnter) {
        if (prompt == null || prompt.trim().isEmpty()) return false;
        try {
            JSONObject obj = new JSONObject();
            if (tool != null && !tool.isEmpty()) obj.put("tool", tool);
            if (project != null && !project.isEmpty()) obj.put("project", project);
            if (pid > 0) obj.put("pid", pid);
            obj.put("prompt", prompt.trim());
            obj.put("auto_enter", autoEnter);
            return postJsonOk(prefs, Endpoint.fromPrefs(prefs), "/api/mobile/remote/ai-prompt", obj.toString());
        } catch (Throwable ignored) {
            return false;
        }
    }

    public static boolean postAiQuotaRefresh(Prefs prefs) {
        return postJsonOk(prefs, Endpoint.fromPrefs(prefs), "/api/mobile/remote/ai-quota-refresh", "{}");
    }

    public static boolean postRemotePrivacy(Prefs prefs, Endpoint ep, boolean enabled) {
        if (ep == null || !ep.hasConnection()) return false;
        return postJsonOk(prefs, ep, "/api/mobile/remote/privacy", "{\"enabled\":" + enabled + "}");
    }

    public static boolean postRemoteAbsClick(Prefs prefs, Endpoint ep, float xNorm, float yNorm, String button) {
        return postRemoteAbsClick(prefs, ep, xNorm, yNorm, button, 0);
    }

    public static boolean postRemoteAbsClick(Prefs prefs, Endpoint ep, float xNorm, float yNorm, String button, int monitorIdx) {
        if (ep == null || !ep.hasConnection()) return false;
        try {
            JSONObject obj = new JSONObject();
            obj.put("kind", "abs_click");
            obj.put("x", Math.max(0f, Math.min(1f, xNorm)));
            obj.put("y", Math.max(0f, Math.min(1f, yNorm)));
            obj.put("button", (button == null || button.isEmpty()) ? "left" : button);
            if (monitorIdx > 0) obj.put("monitor", monitorIdx);
            HttpResult r = execAuthed(prefs, ep, "/api/mobile/remote/input", "POST",
                    "application/json; charset=utf-8", obj.toString().getBytes(StandardCharsets.UTF_8), 5000);
            return r.code >= 200 && r.code < 300;
        } catch (Throwable ignored) {
            return false;
        }
    }

    public static boolean postRemoteMoveAbs(Prefs prefs, Endpoint ep, float xNorm, float yNorm, int monitorIdx) {
        if (ep == null || !ep.hasConnection()) return false;
        try {
            JSONObject obj = new JSONObject();
            obj.put("kind", "move_abs");
            obj.put("x", Math.max(0f, Math.min(1f, xNorm)));
            obj.put("y", Math.max(0f, Math.min(1f, yNorm)));
            if (monitorIdx > 0) obj.put("monitor", monitorIdx);
            HttpResult r = execAuthed(prefs, ep, "/api/mobile/remote/input", "POST",
                    "application/json; charset=utf-8", obj.toString().getBytes(StandardCharsets.UTF_8), 3000);
            return r.code >= 200 && r.code < 300;
        } catch (Throwable ignored) {
            return false;
        }
    }

    public static boolean postRemoteMouseDown(Prefs prefs, Endpoint ep, String button) {
        if (ep == null || !ep.hasConnection()) return false;
        return postJsonOk(prefs, ep, "/api/mobile/remote/input", "{\"kind\":\"mouse_down\",\"button\":\"" + ("right".equals(button) ? "right" : "left") + "\"}");
    }

    public static boolean postRemoteMouseUp(Prefs prefs, Endpoint ep, String button) {
        if (ep == null || !ep.hasConnection()) return false;
        return postJsonOk(prefs, ep, "/api/mobile/remote/input", "{\"kind\":\"mouse_up\",\"button\":\"" + ("right".equals(button) ? "right" : "left") + "\"}");
    }

    public static boolean postRemoteHScroll(Prefs prefs, Endpoint ep, int dx) {
        if (ep == null || !ep.hasConnection()) return false;
        int c = Math.max(-1200, Math.min(1200, dx));
        return postJsonOk(prefs, ep, "/api/mobile/remote/input", "{\"kind\":\"hscroll\",\"dx\":" + c + "}");
    }

    public static boolean postRemoteCombo(Prefs prefs, Endpoint ep, java.util.List<String> mods, String key) {
        if (ep == null || !ep.hasConnection() || key == null || key.isEmpty()) return false;
        try {
            JSONObject obj = new JSONObject();
            obj.put("kind", "combo");
            JSONArray ma = new JSONArray();
            if (mods != null) {
                for (String m : mods) ma.put(m);
            }
            obj.put("mods", ma);
            obj.put("key", key);
            return postRemoteInput(prefs, ep, obj);
        } catch (Throwable ignored) {
            return false;
        }
    }

    public static boolean postPower(Prefs prefs, String action) {
        return postJsonOk(prefs, "/api/mobile/remote/power", "{\"action\":\"" + action + "\"}");
    }

    public static JSONObject postRemoteUnlock(Prefs prefs, Endpoint ep, String password) throws Exception {
        return postRemoteUnlock(prefs, ep, password, "auto");
    }

    public static JSONObject postRemoteUnlock(Prefs prefs, Endpoint ep, String password, String credType) throws Exception {
        if (ep == null || !ep.hasConnection()) throw new Exception("未连接电脑");
        String normType = ("pin".equals(credType) || "password".equals(credType)) ? credType : "auto";
        JSONObject body = new JSONObject();
        body.put("password", password == null ? "" : password);
        body.put("cred_type", normType);
        HttpResult r = execAuthed(prefs, ep, "/api/mobile/remote/unlock", "POST",
                "application/json", body.toString().getBytes(StandardCharsets.UTF_8), 12000);
        if (r.code == 403) throw new Exception("请先在电脑灵动岛将此手机设为信任设备");
        if (r.code == 429) throw new Exception("尝试过于频繁，请稍后再试");
        if (r.code < 200 || r.code >= 300) throw new Exception("HTTP " + r.code);
        return new JSONObject(r.body);
    }

    public static boolean postAiAsk(Prefs prefs, long id, String action) {
        return postAiAsk(prefs, Endpoint.fromPrefs(prefs), id, action);
    }

    public static boolean postAiAsk(Prefs prefs, Endpoint ep, long id, String action) {
        if (ep == null || !ep.hasConnection()) return false;
        return postJsonOk(prefs, ep, "/api/mobile/remote/ai-ask", "{\"id\":" + id + ",\"action\":\"" + action + "\"}");
    }

    public static boolean postPetInteract(Prefs prefs, String action) {
        return postJsonOk(prefs, "/api/mobile/island/pet", "{\"action\":\"" + action + "\"}");
    }

    public static boolean postPomo(Prefs prefs, String action) {
        return postJsonOk(prefs, "/api/mobile/island/pomo", "{\"action\":\"" + action + "\"}");
    }

    public static boolean postWater(Prefs prefs, int ml) {
        int clamped = Math.max(50, Math.min(1000, ml));
        return postJsonOk(prefs, "/api/mobile/island/water", "{\"ml\":" + clamped + "}");
    }

    public static boolean postTodoAdd(Prefs prefs, String text) {
        if (text == null || text.trim().isEmpty()) return false;
        try {
            JSONObject obj = new JSONObject();
            obj.put("action", "add");
            obj.put("text", text.trim());
            return postJsonOk(prefs, "/api/mobile/island/todo", obj.toString());
        } catch (Throwable ignored) {
            return false;
        }
    }

    public static boolean postTodoToggle(Prefs prefs, int index) {
        return postJsonOk(prefs, "/api/mobile/island/todo", "{\"action\":\"toggle\",\"index\":" + Math.max(0, index) + "}");
    }

    public static boolean postOpenUrlOnPc(Prefs prefs, String url) {
        return postOpenUrlOnPc(prefs, Endpoint.fromPrefs(prefs), url);
    }

    public static boolean postOpenUrlOnPc(Prefs prefs, Endpoint ep, String url) {
        if (ep == null || !ep.hasConnection() || url == null || !(url.startsWith("http://") || url.startsWith("https://"))) return false;
        try {
            JSONObject obj = new JSONObject();
            obj.put("url", url.trim());
            return postJsonOk(prefs, ep, "/api/mobile/open-url", obj.toString());
        } catch (Throwable ignored) {
            return false;
        }
    }

    public static JSONObject requestTrust(Prefs prefs) throws Exception {
        JSONObject req = new JSONObject();
        req.put("name", prefs.getDeviceName());
        HttpResult r = execAuthed(prefs, "/api/mobile/trust/request", "POST",
                "application/json; charset=utf-8", req.toString().getBytes(StandardCharsets.UTF_8), 5000);
        if (r.code < 200 || r.code >= 300) throw new Exception("HTTP " + r.code);
        return new JSONObject(r.body);
    }

    public static JSONObject pollTrust(Prefs prefs, String reqId) throws Exception {
        String path = "/api/mobile/trust/poll?id=" + URLEncoder.encode(reqId, "UTF-8");
        HttpResult r = execAuthed(prefs, path, "GET", null, null, 5000);
        return new JSONObject(r.body.isEmpty() ? "{}" : r.body);
    }

    public static boolean postPhoneNotify(Prefs prefs, String app, String title, String body, String code) {
        return postPhoneNotify(prefs, "", app, title, body, code, "", "", false);
    }

    public static boolean postPhoneNotify(Prefs prefs, String pkg, String app, String title, String body, String code, String iconB64) {
        return postPhoneNotify(prefs, pkg, app, title, body, code, iconB64, "", false);
    }

    public static boolean postPhoneNotify(Prefs prefs, Endpoint ep, String pkg, String app, String title, String body, String code, String iconB64, String sbnKey, boolean canReply) {
        if (ep == null || !ep.hasConnection()) return false;
        try {
            JSONObject obj = new JSONObject();
            if (pkg != null && !pkg.isEmpty()) obj.put("pkg", pkg);
            obj.put("app", app);
            obj.put("title", title);
            obj.put("body", body);
            obj.put("device_name", ep.myDeviceName);
            if (code != null && !code.isEmpty()) obj.put("code", code);
            if (iconB64 != null && !iconB64.isEmpty()) obj.put("icon_b64", iconB64);
            if (sbnKey != null && !sbnKey.isEmpty()) obj.put("sbn_key", sbnKey);
            obj.put("can_reply", canReply);
            return postJsonOk(prefs, ep, "/api/mobile/phone-notify", obj.toString());
        } catch (Throwable e) {
            return false;
        }
    }

    public static boolean postPhoneNotify(Prefs prefs, String pkg, String app, String title, String body, String code, String iconB64, String sbnKey, boolean canReply) {
        return postPhoneNotify(prefs, Endpoint.fromPrefs(prefs), pkg, app, title, body, code, iconB64, sbnKey, canReply);
    }

    public static boolean postPhoneCall(Prefs prefs, Endpoint ep, String state, String caller, String detail) {
        if (ep == null || !ep.hasConnection()) return false;
        try {
            JSONObject obj = new JSONObject();
            obj.put("state", "ringing".equalsIgnoreCase(state) ? "ringing" : "ended");
            obj.put("caller", caller == null ? "" : caller);
            obj.put("detail", detail == null ? "" : detail);
            return postJsonOk(prefs, ep, "/api/mobile/phone-call", obj.toString());
        } catch (Throwable e) {
            return false;
        }
    }

    public static boolean postPhoneCall(Prefs prefs, String state, String caller, String detail) {
        return postPhoneCall(prefs, Endpoint.fromPrefs(prefs), state, caller, detail);
    }

    public static boolean postPhoneStatus(Prefs prefs, int battery, boolean charging, Float tempC, boolean hasPriv) {
        return postPhoneStatus(prefs, Endpoint.fromPrefs(prefs), battery, charging, tempC, hasPriv, false);
    }

    public static boolean postPhoneStatus(Prefs prefs, Endpoint ep, int battery, boolean charging, Float tempC, boolean hasPriv, boolean dnd) {
        if (ep == null || !ep.hasConnection()) return false;
        try {
            JSONObject obj = new JSONObject();
            obj.put("device_name", ep.myDeviceName);
            obj.put("battery", battery);
            obj.put("charging", charging);
            if (tempC != null) obj.put("temp_c", tempC);
            obj.put("root_ksu", hasPriv);
            obj.put("dnd", dnd);
            return postJsonOk(prefs, ep, "/api/mobile/phone-status", obj.toString());
        } catch (Throwable e) {
            return false;
        }
    }

    public static boolean postPhoneStatus(Prefs prefs, int battery, boolean charging, Float tempC, boolean hasPriv, boolean dnd) {
        return postPhoneStatus(prefs, Endpoint.fromPrefs(prefs), battery, charging, tempC, hasPriv, dnd);
    }

    public static JSONArray fetchCommands(Prefs prefs, Endpoint ep) {
        if (ep == null || !ep.hasConnection()) return new JSONArray();
        try {
            HttpResult r = execAuthed(prefs, ep, "/api/mobile/commands", "GET", null, null, 5000);
            if (r.code >= 200 && r.code < 300) {
                JSONObject obj = new JSONObject(r.body);
                return obj.optJSONArray("commands") != null ? obj.optJSONArray("commands") : new JSONArray();
            }
        } catch (Throwable ignored) {}
        return new JSONArray();
    }

    public static JSONArray fetchCommands(Prefs prefs) {
        return fetchCommands(prefs, Endpoint.fromPrefs(prefs));
    }

    private static boolean postJsonOk(Prefs prefs, Endpoint ep, String path, String json) {
        if (ep == null || !ep.hasConnection()) return false;
        try {
            HttpResult r = execAuthed(prefs, ep, path, "POST",
                    "application/json; charset=utf-8", json.getBytes(StandardCharsets.UTF_8), 5000);
            return r.code >= 200 && r.code < 300;
        } catch (Throwable e) {
            return false;
        }
    }

    private static boolean postJsonOk(Prefs prefs, String path, String json) {
        return postJsonOk(prefs, Endpoint.fromPrefs(prefs), path, json);
    }

    public static String queryDisplayName(ContentResolver cr, Uri uri) {
        try (Cursor cur = cr.query(uri, new String[]{OpenableColumns.DISPLAY_NAME}, null, null, null)) {
            if (cur != null && cur.moveToFirst()) {
                String s = cur.getString(0);
                if (s != null && !s.isEmpty()) return s;
            }
        } catch (Throwable ignored) {}
        String last = uri.getLastPathSegment();
        return last != null && !last.isEmpty() ? last : "shared_file.bin";
    }

    public static long querySize(ContentResolver cr, Uri uri) {
        try (Cursor cur = cr.query(uri, new String[]{OpenableColumns.SIZE}, null, null, null)) {
            if (cur != null && cur.moveToFirst() && !cur.isNull(0)) return cur.getLong(0);
        } catch (Throwable ignored) {}
        return -1;
    }

    public static boolean uploadUri(Prefs prefs, ContentResolver cr, Uri uri) {
        return uploadUriWithProgress(prefs, cr, uri, null, null);
    }

    /**
     * 免确认自动接收电脑发来的文件：直接写入 MediaStore.Downloads/AuraIsle（API 29+ 无需额外存储权限）。
     */
    public static Uri downloadOutboxFileToDownloads(Context ctx, Prefs prefs, String fileId, String fileName) {
        if (ctx == null || prefs == null || !prefs.hasConnection() || fileId == null || fileId.isEmpty()) {
            return null;
        }
        String safeName = (fileName == null || fileName.trim().isEmpty()) ? ("file_" + fileId + ".bin") : fileName.trim();
        safeName = safeName.replace('/', '_').replace('\\', '_');
        String ext = "";
        int dot = safeName.lastIndexOf('.');
        if (dot >= 0 && dot < safeName.length() - 1) {
            ext = safeName.substring(dot + 1).toLowerCase(Locale.US);
        }
        String mime = ext.isEmpty() ? null : MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext);
        if (mime == null || mime.isEmpty()) mime = "application/octet-stream";

        String url;
        try {
            url = prefs.baseUrl() + "/api/mobile/download/" + URLEncoder.encode(fileId, "UTF-8");
        } catch (Throwable e) {
            return null;
        }

        int attempts = hasActiveVpn(appCtx) && findWifiNetwork(appCtx) != null ? 2 : 1;
        for (int attempt = 0; attempt < attempts; attempt++) {
            HttpURLConnection conn = null;
            Uri pendingUri = null;
            try {
                conn = openPlainOrWifi(attempt == 1, url, "GET", prefs.getToken(), 6000, 120_000);
                if (conn.getResponseCode() < 200 || conn.getResponseCode() >= 300) {
                    return null;
                }
                if (Build.VERSION.SDK_INT >= 29) {
                    ContentResolver cr = ctx.getContentResolver();
                    ContentValues cv = new ContentValues();
                    cv.put(MediaStore.Downloads.DISPLAY_NAME, safeName);
                    cv.put(MediaStore.Downloads.MIME_TYPE, mime);
                    cv.put(MediaStore.Downloads.RELATIVE_PATH, Environment.DIRECTORY_DOWNLOADS + "/AuraIsle");
                    cv.put(MediaStore.Downloads.IS_PENDING, 1);
                    pendingUri = cr.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, cv);
                    if (pendingUri == null) return null;
                    try (InputStream in = conn.getInputStream(); OutputStream out = cr.openOutputStream(pendingUri)) {
                        if (out == null) throw new Exception("no output stream");
                        byte[] buf = new byte[65536];
                        int n;
                        while ((n = in.read(buf)) >= 0) out.write(buf, 0, n);
                        out.flush();
                    }
                    ContentValues done = new ContentValues();
                    done.put(MediaStore.Downloads.IS_PENDING, 0);
                    cr.update(pendingUri, done, null, null);
                    return pendingUri;
                } else {
                    File dir = ctx.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS);
                    if (dir == null) dir = ctx.getFilesDir();
                    File sub = new File(dir, "AuraIsle");
                    if (!sub.exists()) sub.mkdirs();
                    File dst = new File(sub, safeName);
                    try (InputStream in = conn.getInputStream(); FileOutputStream out = new FileOutputStream(dst)) {
                        byte[] buf = new byte[65536];
                        int n;
                        while ((n = in.read(buf)) >= 0) out.write(buf, 0, n);
                        out.flush();
                    }
                    return Uri.fromFile(dst);
                }
            } catch (Throwable e) {
                if (pendingUri != null && Build.VERSION.SDK_INT >= 29) {
                    try { ctx.getContentResolver().delete(pendingUri, null, null); } catch (Throwable ignored) {}
                }
                if (attempt == attempts - 1) return null;
            } finally {
                if (conn != null) conn.disconnect();
            }
        }
        return null;
    }

    public interface ProgressListener {
        void onProgress(long done, long total, long speedBps);
    }

    public static boolean postRemoteInput(Prefs prefs, JSONObject body) {
        return postRemoteInput(prefs, Endpoint.fromPrefs(prefs), body);
    }

    public static boolean postRemoteInput(Prefs prefs, Endpoint ep, JSONObject body) {
        if (ep == null || !ep.hasConnection() || body == null) return false;
        return postJsonOk(prefs, ep, "/api/mobile/remote/input", body.toString());
    }

    public static final class RemoteTouchContact {
        public final int id;
        /** 0 = down, 1 = move, 2 = up, 3 = cancel */
        public final int state;
        public final int xBp;
        public final int yBp;

        public RemoteTouchContact(int id, int state, int xBp, int yBp) {
            this.id = id & 0xFF;
            this.state = Math.max(0, Math.min(3, state));
            this.xBp = Math.max(0, Math.min(10000, xBp));
            this.yBp = Math.max(0, Math.min(10000, yBp));
        }
    }

    public static boolean postRemoteTouchFrame(Prefs prefs, Endpoint ep, int monitor, java.util.List<RemoteTouchContact> contacts) {
        if (ep == null || !ep.hasConnection() || contacts == null || contacts.isEmpty()) return false;
        try {
            JSONObject obj = new JSONObject();
            obj.put("kind", "touch_frame");
            obj.put("monitor", Math.max(0, Math.min(15, monitor)));
            JSONArray arr = new JSONArray();
            int cnt = Math.min(5, contacts.size());
            for (int i = 0; i < cnt; i++) {
                RemoteTouchContact c = contacts.get(i);
                JSONObject item = new JSONObject();
                item.put("id", c.id);
                item.put("state", c.state);
                item.put("x_bp", c.xBp);
                item.put("y_bp", c.yBp);
                arr.put(item);
            }
            obj.put("contacts", arr);
            return postRemoteInput(prefs, ep, obj);
        } catch (Throwable ignored) {
            return false;
        }
    }

    /** AURI 低延迟二进制 UDP 远控输入发送器（大端字节序，与 PC screen_stream.rs 一致）。 */
    public static final class RemoteInputUdpClient {
        private static final byte[] MAGIC = new byte[]{'A', 'U', 'R', 'I'};
        private final InetAddress host;
        private final int port;
        private final int udpKey;
        private final java.util.concurrent.atomic.AtomicInteger seq = new java.util.concurrent.atomic.AtomicInteger(1);
        private final java.util.concurrent.atomic.AtomicInteger moveBacklog = new java.util.concurrent.atomic.AtomicInteger(0);
        private final java.util.concurrent.ExecutorService exec =
                java.util.concurrent.Executors.newSingleThreadExecutor(r -> {
                    Thread t = new Thread(r, "aura-input-udp");
                    t.setDaemon(true);
                    return t;
                });
        private DatagramSocket socket;
        private volatile boolean closed = false;

        public RemoteInputUdpClient(String hostStr, int port, int udpKey) throws Exception {
            this.host = InetAddress.getByName(hostStr);
            this.port = port;
            this.udpKey = udpKey;
            this.socket = new DatagramSocket();
            this.socket.setSendBufferSize(32 * 1024);
        }

        public boolean matches(String hostStr, int port, int udpKey) {
            return !closed && this.port == port && this.udpKey == udpKey
                    && hostStr != null && hostStr.equals(this.host.getHostAddress());
        }

        public void sendRelMove(int dx, int dy) {
            if (closed || (dx == 0 && dy == 0)) return;
            short sdx = (short) Math.max(-32767, Math.min(32767, dx));
            short sdy = (short) Math.max(-32767, Math.min(32767, dy));
            int s = seq.getAndIncrement();
            byte[] buf = new byte[17];
            writeHeader(buf, s, (byte) 1);
            putI16(buf, 13, sdx);
            putI16(buf, 15, sdy);
            submitMove(buf);
        }

        public void sendAbsMove(int monitor, int xBp, int yBp) {
            if (closed) return;
            int s = seq.getAndIncrement();
            byte[] buf = new byte[18];
            writeHeader(buf, s, (byte) 2);
            buf[13] = (byte) Math.max(0, Math.min(15, monitor));
            putU16(buf, 14, Math.max(0, Math.min(10000, xBp)));
            putU16(buf, 16, Math.max(0, Math.min(10000, yBp)));
            submitMove(buf);
        }

        public void sendScroll(int dx, int dy) {
            if (closed || (dx == 0 && dy == 0)) return;
            short sdx = (short) Math.max(-32767, Math.min(32767, dx));
            short sdy = (short) Math.max(-32767, Math.min(32767, dy));
            int s = seq.getAndIncrement();
            byte[] buf = new byte[17];
            writeHeader(buf, s, (byte) 3);
            putI16(buf, 13, sdx);
            putI16(buf, 15, sdy);
            submitMove(buf);
        }

        public void sendTouchFrame(int monitor, java.util.List<RemoteTouchContact> contacts) {
            if (closed || contacts == null || contacts.isEmpty()) return;
            int cnt = Math.min(5, contacts.size());
            boolean discrete = false;
            for (int i = 0; i < cnt; i++) {
                if (contacts.get(i).state != 1) { discrete = true; break; }
            }
            int s = seq.getAndIncrement();
            byte[] buf = new byte[15 + cnt * 6];
            writeHeader(buf, s, (byte) 4);
            buf[13] = (byte) Math.max(0, Math.min(15, monitor));
            buf[14] = (byte) cnt;
            for (int i = 0; i < cnt; i++) {
                RemoteTouchContact c = contacts.get(i);
                int off = 15 + i * 6;
                buf[off] = (byte) c.id;
                buf[off + 1] = (byte) c.state;
                putU16(buf, off + 2, c.xBp);
                putU16(buf, off + 4, c.yBp);
            }
            if (discrete) {
                submitDiscrete(buf);
            } else {
                submitMove(buf);
            }
        }

        private void submitMove(final byte[] buf) {
            if (moveBacklog.get() >= 2) return;
            moveBacklog.incrementAndGet();
            try {
                exec.execute(() -> {
                    try {
                        DatagramSocket ds = socket;
                        if (!closed && ds != null && !ds.isClosed()) {
                            ds.send(new DatagramPacket(buf, buf.length, host, port));
                        }
                    } catch (Throwable ignored) {
                    } finally {
                        moveBacklog.decrementAndGet();
                    }
                });
            } catch (Throwable ignored) {
                moveBacklog.decrementAndGet();
            }
        }

        private void submitDiscrete(final byte[] buf) {
            try {
                exec.execute(() -> {
                    try {
                        DatagramSocket ds = socket;
                        if (!closed && ds != null && !ds.isClosed()) {
                            ds.send(new DatagramPacket(buf, buf.length, host, port));
                        }
                    } catch (Throwable ignored) {}
                });
            } catch (Throwable ignored) {}
        }

        private void writeHeader(byte[] buf, int s, byte kind) {
            System.arraycopy(MAGIC, 0, buf, 0, 4);
            putI32(buf, 4, udpKey);
            putI32(buf, 8, s);
            buf[12] = kind;
        }

        private static void putI32(byte[] b, int o, int v) {
            b[o] = (byte) ((v >>> 24) & 0xFF);
            b[o + 1] = (byte) ((v >>> 16) & 0xFF);
            b[o + 2] = (byte) ((v >>> 8) & 0xFF);
            b[o + 3] = (byte) (v & 0xFF);
        }

        private static void putI16(byte[] b, int o, short v) {
            b[o] = (byte) ((v >>> 8) & 0xFF);
            b[o + 1] = (byte) (v & 0xFF);
        }

        private static void putU16(byte[] b, int o, int v) {
            b[o] = (byte) ((v >>> 8) & 0xFF);
            b[o + 1] = (byte) (v & 0xFF);
        }

        public void close() {
            closed = true;
            try {
                if (socket != null) socket.close();
            } catch (Throwable ignored) {}
            socket = null;
            exec.shutdownNow();
        }
    }

    /** 多电脑自动漫游：并发竞速探测所有已配对设备及其历史备用 IP（Wi-Fi / USB 共享 / 热点）。 */
    public static Prefs.SavedPc roamSavedPcs(Prefs prefs) {
        if (prefs == null) return null;
        List<Prefs.SavedPc> list = prefs.getSavedPcs();
        if (list.isEmpty()) return null;
        final java.util.concurrent.atomic.AtomicReference<Prefs.SavedPc> winner = new java.util.concurrent.atomic.AtomicReference<>();
        final java.util.concurrent.CountDownLatch latch = new java.util.concurrent.CountDownLatch(1);
        final java.util.concurrent.atomic.AtomicInteger remaining = new java.util.concurrent.atomic.AtomicInteger(0);
        final Network wifi = findWifiNetwork(appCtx);
        final boolean vpn = hasActiveVpn(appCtx);
        java.util.List<Runnable> tasks = new java.util.ArrayList<>();
        for (final Prefs.SavedPc pc : list) {
            for (final String h : pc.allCandidateHosts()) {
                tasks.add(() -> {
                    try {
                        if (winner.get() != null) return;
                        HttpResult r = executeHttp(wifi, vpn,
                                "http://" + h + ":" + pc.port + "/api/info",
                                "GET", null, null, null, 350, 500);
                        if (r.code == 200) {
                            Prefs.SavedPc hit = h.equals(pc.host)
                                    ? pc
                                    : new Prefs.SavedPc(pc.name, h, pc.port, pc.token, pc.trusted, System.currentTimeMillis(), pc.deviceId, pc.fingerprint, pc.macAddr, pc.syncEnabled, pc.altHosts);
                            if (winner.compareAndSet(null, hit)) {
                                latch.countDown();
                            }
                        }
                    } catch (Throwable ignored) {
                    } finally {
                        if (remaining.decrementAndGet() == 0) latch.countDown();
                    }
                });
            }
        }
        if (tasks.isEmpty()) return null;
        remaining.set(tasks.size());
        ExecutorService pool = Executors.newFixedThreadPool(Math.min(8, tasks.size()));
        try {
            for (Runnable task : tasks) pool.execute(task);
            latch.await(650L, java.util.concurrent.TimeUnit.MILLISECONDS);
        } catch (InterruptedException ignored) {
        } finally {
            pool.shutdownNow();
        }
        return winner.get();
    }

    /** 极速无感漫游：先并发竞速主 IP、备用 IP（altHosts）与网关/ARP 邻居（350ms），未命中再走发现扫描。 */
    public static boolean roamByDeviceIdFast(Context ctx, Prefs prefs) {
        if (ctx == null || prefs == null || !prefs.hasConnection()) return false;
        final Network wifi = findWifiNetwork(ctx);
        final boolean vpn = hasActiveVpn(ctx);
        final String targetId = prefs.getPcDeviceId();
        final String curHost = prefs.getHost();
        final int curPort = prefs.getPort();
        java.util.LinkedHashSet<String> fastHosts = new java.util.LinkedHashSet<>();
        fastHosts.add(curHost);
        for (Prefs.SavedPc sp : prefs.getSavedPcs()) {
            if (!targetId.isEmpty() && targetId.equals(sp.deviceId)) {
                fastHosts.addAll(sp.allCandidateHosts());
            } else if (sp.host.equals(curHost) && sp.port == curPort) {
                fastHosts.addAll(sp.allCandidateHosts());
            }
        }
        collectGatewayAndArpHosts(ctx, wifi, getWifiIpv4(ctx, wifi), fastHosts);
        if (!fastHosts.isEmpty()) {
            final java.util.concurrent.atomic.AtomicReference<JSONObject> hitInfo = new java.util.concurrent.atomic.AtomicReference<>();
            final java.util.concurrent.atomic.AtomicReference<String> hitHost = new java.util.concurrent.atomic.AtomicReference<>();
            final java.util.concurrent.CountDownLatch latch = new java.util.concurrent.CountDownLatch(1);
            final java.util.concurrent.atomic.AtomicInteger rem = new java.util.concurrent.atomic.AtomicInteger(fastHosts.size());
            ExecutorService pool = Executors.newFixedThreadPool(Math.min(8, fastHosts.size()));
            try {
                for (final String h : fastHosts) {
                    pool.execute(() -> {
                        try {
                            if (hitInfo.get() != null) return;
                            HttpResult r = executeHttp(wifi, vpn,
                                    "http://" + h + ":" + curPort + "/api/info",
                                    "GET", null, null, null, 350, 500);
                            if (r.code == 200) {
                                JSONObject info = new JSONObject(r.body);
                                String id = info.optString("id", "");
                                if (targetId.isEmpty() || targetId.equals(id)) {
                                    if (hitInfo.compareAndSet(null, info)) {
                                        hitHost.set(h);
                                        latch.countDown();
                                    }
                                }
                            }
                        } catch (Throwable ignored) {
                        } finally {
                            if (rem.decrementAndGet() == 0) latch.countDown();
                        }
                    });
                }
                latch.await(550L, java.util.concurrent.TimeUnit.MILLISECONDS);
            } catch (InterruptedException ignored) {
            } finally {
                pool.shutdownNow();
            }
            JSONObject info = hitInfo.get();
            String h = hitHost.get();
            if (info != null && h != null) {
                String id = info.optString("id", "");
                String fp = info.optString("aura_fingerprint", "");
                String name = info.optString("name", prefs.getPcName());
                if (!id.isEmpty() && prefs.getPcDeviceId().isEmpty()) prefs.setPcDeviceId(id);
                if (!fp.isEmpty() && prefs.getPcFingerprint().isEmpty()) prefs.setPcFingerprint(fp);
                if (!h.equals(curHost)) {
                    prefs.setHost(h);
                    prefs.upsertSavedPc(name, h, curPort, prefs.getToken(), prefs.isTrusted(), id, prefs.getPcFingerprint());
                    return true;
                }
                return false;
            }
        }
        return roamByDeviceId(ctx, prefs);
    }

    /** Wi-Fi 切换自动重连与电脑 IP 变更无感漫游（F8）：按 device_id 匹配并自动刷新 IP。 */
    public static boolean roamByDeviceId(Context ctx, Prefs prefs) {
        if (ctx == null || prefs == null || !prefs.hasConnection()) return false;
        try {
            HttpResult ping = executeHttp(findWifiNetwork(ctx), hasActiveVpn(ctx),
                    prefs.baseUrl() + "/api/info", "GET", null, null, null, 400, 600);
            if (ping.code == 200) {
                JSONObject info = new JSONObject(ping.body);
                String id = info.optString("id", "");
                String fp = info.optString("aura_fingerprint", "");
                if (!id.isEmpty() && prefs.getPcDeviceId().isEmpty()) prefs.setPcDeviceId(id);
                if (!fp.isEmpty() && prefs.getPcFingerprint().isEmpty()) prefs.setPcFingerprint(fp);
                return false;
            }
        } catch (Throwable ignored) {}

        ScanResult sr = discoverPeers(ctx, "", prefs.getPort(), 1400, null);
        String targetId = prefs.getPcDeviceId();
        for (PeerBean peer : sr.peers) {
            if (!targetId.isEmpty() && targetId.equals(peer.id)) {
                prefs.setHost(peer.host);
                prefs.setPort(peer.port);
                if (!peer.fingerprint.isEmpty()) prefs.setPcFingerprint(peer.fingerprint);
                prefs.upsertSavedPc(peer.name, peer.host, peer.port, prefs.getToken(), prefs.isTrusted(), peer.id, prefs.getPcFingerprint());
                return true;
            }
            for (Prefs.SavedPc sp : prefs.getSavedPcs()) {
                if (!sp.deviceId.isEmpty() && sp.deviceId.equals(peer.id)) {
                    prefs.switchToSavedPc(new Prefs.SavedPc(peer.name, peer.host, peer.port, sp.token, sp.trusted, System.currentTimeMillis(), peer.id, peer.fingerprint.isEmpty() ? sp.fingerprint : peer.fingerprint));
                    prefs.upsertSavedPc(peer.name, peer.host, peer.port, sp.token, sp.trusted, peer.id, prefs.getPcFingerprint());
                    return true;
                }
            }
        }
        return false;
    }

    /** 极速直发图片原始字节到指定电脑（跳过重复编码，带 1 次偶发断线/422 重试）。 */
    public static boolean postClipboardRawBytes(Prefs prefs, Endpoint ep, byte[] payload, String mime) {
        if (ep == null || !ep.hasConnection() || payload == null || payload.length == 0 || payload.length > 5 * 1024 * 1024) {
            return false;
        }
        for (int attempt = 0; attempt < 2; attempt++) {
            try {
                HttpResult r = execAuthed(prefs, ep, "/api/mobile/clipboard", "POST", mime, payload, 15000);
                if (r.code >= 200 && r.code < 300) return true;
                if (r.code >= 400 && r.code < 500 && r.code != 408 && r.code != 422 && r.code != 429) return false;
            } catch (Throwable ignored) {}
            if (attempt == 0) {
                try { Thread.sleep(280L); } catch (InterruptedException ie) { return false; }
            }
        }
        return false;
    }

    public static boolean postClipboardRawBytes(Prefs prefs, byte[] payload, String mime) {
        return postClipboardRawBytes(prefs, Endpoint.fromPrefs(prefs), payload, mime);
    }

    private static String detectRawFastMime(byte[] data, int len) {
        if (data == null || len < 8) return null;
        // JPEG (FF D8) <= 380 KB: direct pass-through (larger images re-encode fast to compact JPEG)
        if ((data[0] & 0xFF) == 0xFF && (data[1] & 0xFF) == 0xD8 && len <= 380_000) {
            return "image/jpeg";
        }
        // PNG (89 50 4E 47) <= 240 KB: direct pass-through
        if ((data[0] & 0xFF) == 0x89 && (data[1] & 0xFF) == 0x50
                && (data[2] & 0xFF) == 0x4E && (data[3] & 0xFF) == 0x47
                && len <= 240_000) {
            return "image/png";
        }
        return null;
    }

    /** 预处理 Uri 图片一次（修复旧版循环内 bos.toByteArray() O(N²) 内存爆炸 Bug），供多电脑并行直发。 */
    public static EncodedImage prepareClipboardImage(ContentResolver cr, Uri imgUri) {
        if (cr == null || imgUri == null) return null;
        try {
            byte[] raw = null;
            try (InputStream is = cr.openInputStream(imgUri)) {
                if (is == null) return null;
                ByteArrayOutputStream bos = new ByteArrayOutputStream(65536);
                byte[] buf = new byte[32768];
                int n;
                int total = 0;
                boolean tooBig = false;
                while ((n = is.read(buf)) >= 0) {
                    total += n;
                    if (total > 12 * 1024 * 1024) { tooBig = true; break; }
                    bos.write(buf, 0, n);
                }
                if (!tooBig && bos.size() > 0) {
                    raw = bos.toByteArray();
                }
            }
            if (raw != null && raw.length > 0) {
                String fastMime = detectRawFastMime(raw, raw.length);
                if (fastMime != null) {
                    return new EncodedImage(raw, fastMime);
                }
                BitmapFactory.Options bounds = new BitmapFactory.Options();
                bounds.inJustDecodeBounds = true;
                BitmapFactory.decodeByteArray(raw, 0, raw.length, bounds);
                if (bounds.outWidth <= 0 || bounds.outHeight <= 0) return null;
                int sample = 1;
                int maxSrc = Math.max(bounds.outWidth, bounds.outHeight);
                while (maxSrc / sample > 1500) sample *= 2;
                BitmapFactory.Options opts = new BitmapFactory.Options();
                opts.inSampleSize = sample;
                opts.inPreferredConfig = Bitmap.Config.RGB_565;
                Bitmap bmp = BitmapFactory.decodeByteArray(raw, 0, raw.length, opts);
                return bmp != null ? encodeClipboardBitmap(bmp) : null;
            }
            BitmapFactory.Options bounds = new BitmapFactory.Options();
            bounds.inJustDecodeBounds = true;
            try (InputStream is = cr.openInputStream(imgUri)) {
                if (is == null) return null;
                BitmapFactory.decodeStream(is, null, bounds);
            }
            if (bounds.outWidth <= 0 || bounds.outHeight <= 0) return null;
            int sample = 1;
            int maxSrc = Math.max(bounds.outWidth, bounds.outHeight);
            while (maxSrc / sample > 1500) sample *= 2;
            BitmapFactory.Options opts = new BitmapFactory.Options();
            opts.inSampleSize = sample;
            opts.inPreferredConfig = Bitmap.Config.RGB_565;
            Bitmap bmp;
            try (InputStream is = cr.openInputStream(imgUri)) {
                if (is == null) return null;
                bmp = BitmapFactory.decodeStream(is, null, opts);
            }
            return bmp != null ? encodeClipboardBitmap(bmp) : null;
        } catch (Throwable e) {
            return null;
        }
    }

    /** 预处理截屏文件一次（小图直传，大图硬件子采样 + RGB_565 + JPEG 86），供多电脑并行直发。 */
    public static EncodedImage prepareClipboardFile(File file) {
        if (file == null || !file.isFile()) return null;
        try {
            long len = file.length();
            if (len <= 0L) return null;
            if (len <= 2_200_000L) {
                byte[] header = new byte[8];
                int hread;
                try (FileInputStream fis = new FileInputStream(file)) {
                    hread = fis.read(header);
                }
                String fastMime = detectRawFastMime(header, (int) len);
                if (hread >= 4 && fastMime != null) {
                    byte[] raw = new byte[(int) len];
                    try (FileInputStream fis = new FileInputStream(file)) {
                        int off = 0;
                        while (off < raw.length) {
                            int n = fis.read(raw, off, raw.length - off);
                            if (n < 0) break;
                            off += n;
                        }
                        if (off == raw.length) {
                            return new EncodedImage(raw, fastMime);
                        }
                    }
                }
            }
            String path = file.getAbsolutePath();
            BitmapFactory.Options bounds = new BitmapFactory.Options();
            bounds.inJustDecodeBounds = true;
            BitmapFactory.decodeFile(path, bounds);
            if (bounds.outWidth <= 0 || bounds.outHeight <= 0) return null;
            int sample = 1;
            int maxSrc = Math.max(bounds.outWidth, bounds.outHeight);
            while (maxSrc / sample > 1500) sample *= 2;
            BitmapFactory.Options opts = new BitmapFactory.Options();
            opts.inSampleSize = sample;
            opts.inPreferredConfig = Bitmap.Config.RGB_565;
            Bitmap bmp = BitmapFactory.decodeFile(path, opts);
            return bmp != null ? encodeClipboardBitmap(bmp) : null;
        } catch (Throwable e) {
            return null;
        }
    }

    private static EncodedImage encodeClipboardBitmap(Bitmap bmp) {
        if (bmp == null) return null;
        try {
            int w = bmp.getWidth(), h = bmp.getHeight();
            int maxDim = 1440;
            if (w > maxDim || h > maxDim) {
                float scale = Math.min((float) maxDim / w, (float) maxDim / h);
                Bitmap scaled = Bitmap.createScaledBitmap(bmp, Math.max(1, Math.round(w * scale)), Math.max(1, Math.round(h * scale)), true);
                if (scaled != bmp) bmp.recycle();
                bmp = scaled;
            }
            ByteArrayOutputStream bos = new ByteArrayOutputStream(98304);
            String mime;
            if (Math.max(bmp.getWidth(), bmp.getHeight()) > 600) {
                bmp.compress(Bitmap.CompressFormat.JPEG, 82, bos);
                mime = "image/jpeg";
            } else {
                bmp.compress(Bitmap.CompressFormat.PNG, 95, bos);
                mime = "image/png";
                if (bos.size() == 0 || bos.size() > 3500 * 1024) {
                    bos.reset();
                    bmp.compress(Bitmap.CompressFormat.JPEG, 82, bos);
                    mime = "image/jpeg";
                }
            }
            byte[] payload = bos.toByteArray();
            return payload.length > 0 ? new EncodedImage(payload, mime) : null;
        } catch (Throwable e) {
            return null;
        } finally {
            try { if (!bmp.isRecycled()) bmp.recycle(); } catch (Throwable ignored) {}
        }
    }

    public static boolean postClipboardImage(Prefs prefs, ContentResolver cr, Uri imgUri) {
        if (prefs == null || !prefs.hasConnection()) return false;
        EncodedImage enc = prepareClipboardImage(cr, imgUri);
        return enc != null && postClipboardRawBytes(prefs, enc.bytes, enc.mime);
    }

    public static boolean postClipboardFile(Prefs prefs, File file) {
        if (prefs == null || !prefs.hasConnection()) return false;
        EncodedImage enc = prepareClipboardFile(file);
        return enc != null && postClipboardRawBytes(prefs, enc.bytes, enc.mime);
    }

    public static boolean postClipboardBitmap(Prefs prefs, Bitmap bmp) {
        if (prefs == null || !prefs.hasConnection()) return false;
        EncodedImage enc = encodeClipboardBitmap(bmp);
        return enc != null && postClipboardRawBytes(prefs, enc.bytes, enc.mime);
    }

    /** 仅读入内存预览电脑图片剪贴板（不自动写入相册）。 */
    public static byte[] fetchClipImageBytes(Prefs prefs, Endpoint ep, String clipId) {
        if (ep == null || !ep.hasConnection() || clipId == null || clipId.isEmpty()) return null;
        try {
            HttpResult r = execAuthed(prefs, ep, "/api/mobile/clip-image/" + URLEncoder.encode(clipId, "UTF-8"), "GET", null, null, 15000);
            if (r.code < 200 || r.code >= 300 || r.rawBytes.length == 0) return null;
            return r.rawBytes;
        } catch (Throwable e) {
            return null;
        }
    }

    public static byte[] fetchClipImageBytes(Prefs prefs, String clipId) {
        return fetchClipImageBytes(prefs, Endpoint.fromPrefs(prefs), clipId);
    }

    public static Bitmap fetchClipImageBitmap(Prefs prefs, String clipId) {
        byte[] bytes = fetchClipImageBytes(prefs, clipId);
        if (bytes == null) return null;
        try {
            return BitmapFactory.decodeByteArray(bytes, 0, bytes.length);
        } catch (Throwable ignored) {
            return null;
        }
    }

    /** 仅读入内存预览电脑置物架图片缩略图/预览图（不保存文件）。 */
    public static Bitmap fetchShelfThumb(Prefs prefs, String fileId, int maxW) {
        if (prefs == null || !prefs.hasConnection() || fileId == null || fileId.isEmpty()) return null;
        try {
            int cw = Math.max(64, Math.min(1280, maxW));
            HttpResult r = execAuthed(prefs, "/api/mobile/shelf-thumb/" + URLEncoder.encode(fileId, "UTF-8") + "?w=" + cw,
                    "GET", null, null, 15000);
            if (r.code < 200 || r.code >= 300 || r.rawBytes.length == 0) return null;
            return BitmapFactory.decodeByteArray(r.rawBytes, 0, r.rawBytes.length);
        } catch (Throwable ignored) {
            return null;
        }
    }

    /** 仅读入内存预览电脑置物架文本/代码文件（最多 64KB，不保存文件）。 */
    public static JSONObject fetchShelfTextPreview(Prefs prefs, String fileId) {
        if (prefs == null || !prefs.hasConnection() || fileId == null || fileId.isEmpty()) return null;
        try {
            HttpResult r = execAuthed(prefs, "/api/mobile/shelf-preview/" + URLEncoder.encode(fileId, "UTF-8"),
                    "GET", null, null, 10000);
            if (r.code < 200 || r.code >= 300 || r.body.isEmpty()) return null;
            return new JSONObject(r.body);
        } catch (Throwable ignored) {
            return null;
        }
    }

    /** 将剪贴板文本手动保存到 Download/AuraIsle/ 下。 */
    public static Uri saveTextToDownloads(Context ctx, String fileName, String text) {
        if (ctx == null || text == null) return null;
        String safe = (fileName == null || fileName.trim().isEmpty()) ? ("clip_" + System.currentTimeMillis() + ".txt") : fileName.trim();
        byte[] bytes = text.getBytes(StandardCharsets.UTF_8);
        Uri pendingUri = null;
        try {
            if (Build.VERSION.SDK_INT >= 29) {
                ContentResolver cr = ctx.getContentResolver();
                ContentValues cv = new ContentValues();
                cv.put(MediaStore.Downloads.DISPLAY_NAME, safe);
                cv.put(MediaStore.Downloads.MIME_TYPE, "text/plain");
                cv.put(MediaStore.Downloads.RELATIVE_PATH, Environment.DIRECTORY_DOWNLOADS + "/AuraIsle");
                cv.put(MediaStore.Downloads.IS_PENDING, 1);
                pendingUri = cr.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, cv);
                if (pendingUri == null) return null;
                try (OutputStream out = cr.openOutputStream(pendingUri)) {
                    if (out == null) throw new Exception("no stream");
                    out.write(bytes);
                    out.flush();
                }
                ContentValues done = new ContentValues();
                done.put(MediaStore.Downloads.IS_PENDING, 0);
                cr.update(pendingUri, done, null, null);
                return pendingUri;
            } else {
                File dir = ctx.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS);
                if (dir == null) dir = ctx.getFilesDir();
                File sub = new File(dir, "AuraIsle");
                if (!sub.exists()) sub.mkdirs();
                File dst = new File(sub, safe);
                try (FileOutputStream out = new FileOutputStream(dst)) {
                    out.write(bytes);
                    out.flush();
                }
                return Uri.fromFile(dst);
            }
        } catch (Throwable e) {
            if (pendingUri != null && Build.VERSION.SDK_INT >= 29) {
                try { ctx.getContentResolver().delete(pendingUri, null, null); } catch (Throwable ignored) {}
            }
            return null;
        }
    }

    /** 下载电脑图片剪贴板并存入系统相册 Pictures/AuraIsle。 */
    public static Uri downloadClipImageToGallery(Context ctx, Prefs prefs, Endpoint ep, String clipId) {
        byte[] bytes = fetchClipImageBytes(prefs, ep, clipId);
        if (bytes == null) return null;
        return saveImageBytesToGallery(ctx, bytes, "AuraIsle_clip_" + clipId + ".png", "image/png");
    }

    public static Uri downloadClipImageToGallery(Context ctx, Prefs prefs, String clipId) {
        return downloadClipImageToGallery(ctx, prefs, Endpoint.fromPrefs(prefs), clipId);
    }

    public static Uri saveImageBytesToGallery(Context ctx, byte[] bytes, String fname, String mime) {
        if (ctx == null || bytes == null || bytes.length == 0) return null;
        Uri pendingUri = null;
        try {
            if (Build.VERSION.SDK_INT >= 29) {
                ContentResolver cr = ctx.getContentResolver();
                ContentValues cv = new ContentValues();
                cv.put(MediaStore.Images.Media.DISPLAY_NAME, fname);
                cv.put(MediaStore.Images.Media.MIME_TYPE, mime);
                cv.put(MediaStore.Images.Media.RELATIVE_PATH, Environment.DIRECTORY_PICTURES + "/AuraIsle");
                cv.put(MediaStore.Images.Media.IS_PENDING, 1);
                pendingUri = cr.insert(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, cv);
                if (pendingUri == null) return null;
                try (OutputStream out = cr.openOutputStream(pendingUri)) {
                    if (out == null) throw new Exception("no stream");
                    out.write(bytes);
                    out.flush();
                }
                ContentValues done = new ContentValues();
                done.put(MediaStore.Images.Media.IS_PENDING, 0);
                cr.update(pendingUri, done, null, null);
                return pendingUri;
            } else {
                File dir = ctx.getExternalFilesDir(Environment.DIRECTORY_PICTURES);
                if (dir == null) dir = ctx.getFilesDir();
                File dst = new File(dir, fname);
                try (FileOutputStream out = new FileOutputStream(dst)) {
                    out.write(bytes);
                    out.flush();
                }
                return Uri.fromFile(dst);
            }
        } catch (Throwable e) {
            if (pendingUri != null && Build.VERSION.SDK_INT >= 29) {
                try { ctx.getContentResolver().delete(pendingUri, null, null); } catch (Throwable ignored) {}
            }
            return null;
        }
    }

    public static boolean uploadUriWithProgress(Prefs prefs, ContentResolver cr, Uri uri, AtomicBoolean cancelFlag, ProgressListener progress) {
        return uploadUriWithProgress(prefs, Endpoint.fromPrefs(prefs), cr, uri, cancelFlag, progress);
    }

    public static boolean uploadUriWithProgress(Prefs prefs, Endpoint ep, ContentResolver cr, Uri uri, AtomicBoolean cancelFlag, ProgressListener progress) {
        if (ep == null || !ep.hasConnection()) return false;
        String name = queryDisplayName(cr, uri);
        long size = querySize(cr, uri);
        String url;
        try {
            url = ep.baseUrl() + "/api/mobile/upload?name=" + URLEncoder.encode(name, "UTF-8");
        } catch (Throwable e) {
            return false;
        }
        boolean useEnc = ep.e2ee && !ep.token.isEmpty();
        int attempts = hasActiveVpn(appCtx) && findWifiNetwork(appCtx) != null ? 2 : 1;
        for (int attempt = 0; attempt < attempts; attempt++) {
            HttpURLConnection conn = null;
            try {
                conn = openPlainOrWifi(attempt == 1, url, "POST", ep.token, 5000, 120_000);
                conn.setRequestProperty("Content-Type", "application/octet-stream");
                conn.setDoOutput(true);
                final long tStart = System.currentTimeMillis();
                final long[] lastCb = new long[]{0L};
                if (useEnc) {
                    byte[] baseNonce = AuraCrypto.randomNonce12();
                    conn.setRequestProperty("X-Aura-Enc", AuraCrypto.ENC_CHUNKED);
                    conn.setRequestProperty("X-Aura-Nonce", AuraCrypto.encodeB64(baseNonce));
                    conn.setRequestProperty("X-Aura-Accept-Enc", AuraCrypto.ENC_SINGLE);
                    conn.setChunkedStreamingMode(65536);
                    long sent;
                    try (InputStream in = cr.openInputStream(uri); OutputStream out = conn.getOutputStream()) {
                        if (in == null) return false;
                        sent = AuraCrypto.writeEncryptedStream(
                                ep.token, baseNonce, "mobile-upload".getBytes(StandardCharsets.UTF_8),
                                in, out, cancelFlag, done -> {
                                    long now = System.currentTimeMillis();
                                    if (progress != null && now - lastCb[0] >= 150) {
                                        lastCb[0] = now;
                                        long elapsed = Math.max(1L, now - tStart);
                                        progress.onProgress(done, size, (done * 1000L) / elapsed);
                                    }
                                }
                        );
                    }
                    if (sent < 0) return false;
                    boolean ok = conn.getResponseCode() >= 200 && conn.getResponseCode() < 300;
                    if (ok && progress != null) {
                        long elapsed = Math.max(1L, System.currentTimeMillis() - tStart);
                        progress.onProgress(sent, size > 0 ? size : sent, (sent * 1000L) / elapsed);
                    }
                    verifyOrPinFingerprint(prefs, conn.getHeaderField("X-Aura-Fingerprint"));
                    return ok;
                } else {
                    if (size >= 0) conn.setFixedLengthStreamingMode(size);
                    else conn.setChunkedStreamingMode(65536);
                    long sent = 0L;
                    try (InputStream in = cr.openInputStream(uri); OutputStream out = conn.getOutputStream()) {
                        if (in == null) return false;
                        byte[] buf = new byte[65536];
                        int n;
                        while ((n = in.read(buf)) >= 0) {
                            if (cancelFlag != null && cancelFlag.get()) return false;
                            out.write(buf, 0, n);
                            sent += n;
                            long now = System.currentTimeMillis();
                            if (progress != null && now - lastCb[0] >= 150) {
                                lastCb[0] = now;
                                long elapsed = Math.max(1L, now - tStart);
                                progress.onProgress(sent, size, (sent * 1000L) / elapsed);
                            }
                        }
                        out.flush();
                    }
                    boolean ok = conn.getResponseCode() >= 200 && conn.getResponseCode() < 300;
                    if (ok && progress != null) {
                        long elapsed = Math.max(1L, System.currentTimeMillis() - tStart);
                        progress.onProgress(sent, size > 0 ? size : sent, (sent * 1000L) / elapsed);
                    }
                    return ok;
                }
            } catch (Throwable e) {
                if (attempt == attempts - 1) return false;
            } finally {
                if (conn != null) conn.disconnect();
            }
        }
        return false;
    }

    public static Uri downloadOutboxFileResumable(
            Context ctx,
            Prefs prefs,
            Endpoint ep,
            String fileId,
            String fileName,
            AtomicBoolean cancelFlag,
            ProgressListener progress
    ) {
        return downloadFileResumable(ctx, prefs, ep, "/api/mobile/download/", fileId, fileName, cancelFlag, progress);
    }

    public static Uri downloadOutboxFileResumable(
            Context ctx,
            Prefs prefs,
            String fileId,
            String fileName,
            AtomicBoolean cancelFlag,
            ProgressListener progress
    ) {
        return downloadFileResumable(ctx, prefs, Endpoint.fromPrefs(prefs), "/api/mobile/download/", fileId, fileName, cancelFlag, progress);
    }

    public static Uri downloadShelfFileResumable(
            Context ctx,
            Prefs prefs,
            String fileId,
            String fileName,
            AtomicBoolean cancelFlag,
            ProgressListener progress
    ) {
        return downloadFileResumable(ctx, prefs, Endpoint.fromPrefs(prefs), "/api/mobile/shelf-download/", fileId, fileName, cancelFlag, progress);
    }

    /** 支持 HTTP Range 断点续传 + AES-256-GCM 分块流式解密 + 进度速度回调 + 取消的免确认接收。 */
    private static Uri downloadFileResumable(
            Context ctx,
            Prefs prefs,
            Endpoint ep,
            String apiPrefix,
            String fileId,
            String fileName,
            AtomicBoolean cancelFlag,
            ProgressListener progress
    ) {
        if (ctx == null || ep == null || !ep.hasConnection() || fileId == null || fileId.isEmpty()) {
            return null;
        }
        String safeName = (fileName == null || fileName.trim().isEmpty()) ? ("file_" + fileId + ".bin") : fileName.trim();
        safeName = safeName.replace('/', '_').replace('\\', '_');
        String ext = "";
        int dot = safeName.lastIndexOf('.');
        if (dot >= 0 && dot < safeName.length() - 1) {
            ext = safeName.substring(dot + 1).toLowerCase(Locale.US);
        }
        String mime = ext.isEmpty() ? null : MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext);
        if (mime == null || mime.isEmpty()) mime = "application/octet-stream";

        String url;
        try {
            url = ep.baseUrl() + apiPrefix + URLEncoder.encode(fileId, "UTF-8");
        } catch (Throwable e) {
            return null;
        }

        String partTag = (ep.key + "_" + fileId).replaceAll("[^A-Za-z0-9_-]", "_");
        File partFile = new File(ctx.getCacheDir(), "dl_" + partTag + ".part");
        long existing = partFile.exists() ? partFile.length() : 0L;
        final long tStart = System.currentTimeMillis();
        final long[] lastCb = new long[]{0L};

        HttpURLConnection conn = null;
        Uri pendingUri = null;
        try {
            conn = openPlainOrWifi(false, url, "GET", ep.token, 6000, 120_000);
            if (ep.e2ee && !ep.token.isEmpty()) {
                conn.setRequestProperty("X-Aura-Accept-Enc", AuraCrypto.ENC_CHUNKED);
            }
            if (existing > 0) {
                conn.setRequestProperty("Range", "bytes=" + existing + "-");
            }
            int code = conn.getResponseCode();
            if (code == 416) {
                partFile.delete();
                conn.disconnect();
                existing = 0L;
                conn = openPlainOrWifi(false, url, "GET", ep.token, 6000, 120_000);
                if (ep.e2ee && !ep.token.isEmpty()) {
                    conn.setRequestProperty("X-Aura-Accept-Enc", AuraCrypto.ENC_CHUNKED);
                }
                code = conn.getResponseCode();
            }
            if (code != 200 && code != 206) return null;
            verifyOrPinFingerprint(prefs, ep, conn.getHeaderField("X-Aura-Fingerprint"));

            long startBytes = code == 206 ? existing : 0L;
            long total = -1L;
            if (code == 206) {
                String crHdr = conn.getHeaderField("Content-Range");
                if (crHdr != null && crHdr.contains("/")) {
                    try { total = Long.parseLong(crHdr.substring(crHdr.indexOf('/') + 1).trim()); } catch (Throwable ignored) {}
                }
            } else {
                String plainLenHdr = conn.getHeaderField("X-Aura-Plain-Length");
                if (plainLenHdr != null && !plainLenHdr.isEmpty()) {
                    try { total = Long.parseLong(plainLenHdr.trim()); } catch (Throwable ignored) {}
                }
                if (total <= 0) total = conn.getContentLengthLong();
            }

            final String encMode = conn.getHeaderField("X-Aura-Enc");
            final String nonceB64 = conn.getHeaderField("X-Aura-Nonce");
            final long fTotal = total;
            final long fStart = startBytes;

            if (AuraCrypto.ENC_CHUNKED.equals(encMode) && nonceB64 != null && !nonceB64.isEmpty()) {
                byte[] baseNonce = AuraCrypto.decodeB64(nonceB64);
                try (InputStream in = conn.getInputStream(); RandomAccessFile raf = new RandomAccessFile(partFile, "rw")) {
                    long written = AuraCrypto.readEncryptedStream(
                            ep.token, baseNonce, "mobile-download".getBytes(StandardCharsets.UTF_8),
                            in, raf, fStart, cancelFlag, done -> {
                                long now = System.currentTimeMillis();
                                if (progress != null && now - lastCb[0] >= 150) {
                                    lastCb[0] = now;
                                    long elapsed = Math.max(1L, now - tStart);
                                    progress.onProgress(done, fTotal, ((done - fStart) * 1000L) / elapsed);
                                }
                            }
                    );
                    if (written < 0) return null;
                    long finalDone = fStart + written;
                    if (progress != null) {
                        long elapsed = Math.max(1L, System.currentTimeMillis() - tStart);
                        progress.onProgress(finalDone, fTotal > 0 ? fTotal : finalDone, ((finalDone - fStart) * 1000L) / elapsed);
                    }
                }
            } else {
                try (InputStream in = conn.getInputStream(); RandomAccessFile raf = new RandomAccessFile(partFile, "rw")) {
                    if (code == 206) raf.seek(fStart);
                    else raf.setLength(0L);
                    byte[] buf = new byte[65536];
                    int n;
                    long done = fStart;
                    while ((n = in.read(buf)) >= 0) {
                        if (cancelFlag != null && cancelFlag.get()) return null;
                        raf.write(buf, 0, n);
                        done += n;
                        long now = System.currentTimeMillis();
                        if (progress != null && now - lastCb[0] >= 150) {
                            lastCb[0] = now;
                            long elapsed = Math.max(1L, now - tStart);
                            progress.onProgress(done, fTotal, ((done - fStart) * 1000L) / elapsed);
                        }
                    }
                    if (progress != null) {
                        long elapsed = Math.max(1L, System.currentTimeMillis() - tStart);
                        progress.onProgress(done, fTotal > 0 ? fTotal : done, ((done - fStart) * 1000L) / elapsed);
                    }
                }
            }

            if (Build.VERSION.SDK_INT >= 29) {
                ContentResolver cr = ctx.getContentResolver();
                ContentValues cv = new ContentValues();
                cv.put(MediaStore.Downloads.DISPLAY_NAME, safeName);
                cv.put(MediaStore.Downloads.MIME_TYPE, mime);
                cv.put(MediaStore.Downloads.RELATIVE_PATH, Environment.DIRECTORY_DOWNLOADS + "/AuraIsle");
                cv.put(MediaStore.Downloads.IS_PENDING, 1);
                pendingUri = cr.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, cv);
                if (pendingUri == null) return null;
                try (FileInputStream fis = new FileInputStream(partFile); OutputStream out = cr.openOutputStream(pendingUri)) {
                    if (out == null) throw new Exception("no output stream");
                    byte[] buf = new byte[65536];
                    int n;
                    while ((n = fis.read(buf)) >= 0) out.write(buf, 0, n);
                    out.flush();
                }
                ContentValues doneCv = new ContentValues();
                doneCv.put(MediaStore.Downloads.IS_PENDING, 0);
                cr.update(pendingUri, doneCv, null, null);
                partFile.delete();
                return pendingUri;
            } else {
                File dir = ctx.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS);
                if (dir == null) dir = ctx.getFilesDir();
                File sub = new File(dir, "AuraIsle");
                if (!sub.exists()) sub.mkdirs();
                File dst = new File(sub, safeName);
                try (FileInputStream fis = new FileInputStream(partFile); FileOutputStream out = new FileOutputStream(dst)) {
                    byte[] buf = new byte[65536];
                    int n;
                    while ((n = fis.read(buf)) >= 0) out.write(buf, 0, n);
                    out.flush();
                }
                partFile.delete();
                return Uri.fromFile(dst);
            }
        } catch (Throwable e) {
            if (pendingUri != null && Build.VERSION.SDK_INT >= 29) {
                try { ctx.getContentResolver().delete(pendingUri, null, null); } catch (Throwable ignored) {}
            }
            return null;
        } finally {
            if (conn != null) conn.disconnect();
        }
    }

    public static JSONObject probeAudioClock(Endpoint ep, long t0Us) throws Exception {
        if (ep == null || !ep.hasConnection()) throw new Exception("未连接电脑");
        HttpURLConnection conn = openPlainOrWifi(false, ep.baseUrl() + "/api/mobile/audio/clock?t0=" + t0Us, "GET", ep.token, 1800, 1800);
        try {
            int code = conn.getResponseCode();
            if (code != 200) throw new Exception("clock HTTP " + code);
            return new JSONObject(readAll(conn.getInputStream()));
        } finally {
            conn.disconnect();
        }
    }

    public static HttpURLConnection openAudioStream(Endpoint ep, String codec, boolean useWifi) throws Exception {
        String c = AudioCodec.normalizeCodecName(codec);
        HttpURLConnection conn = openPlainOrWifi(useWifi, ep.baseUrl() + "/api/mobile/audio/stream?codec=" + c, "GET", ep.token, 4000, 6000);
        conn.setRequestProperty("X-Aura-Device-Name", ep.myDeviceName);
        if (ep.e2ee && !ep.token.isEmpty()) {
            conn.setRequestProperty("X-Aura-Accept-Enc", AuraCrypto.ENC_CHUNKED);
        } else {
            conn.setRequestProperty("X-Aura-Stream", "frames-v1");
        }
        return conn;
    }

    public static Socket openAudioUplinkSocket(Endpoint ep, byte[] baseNonce, String deviceName) throws Exception {
        Socket sock = new Socket();
        sock.setTcpNoDelay(true);
        sock.setSoTimeout(6000);
        sock.connect(new InetSocketAddress(ep.host, ep.port), 4000);
        String safeName = (deviceName == null || deviceName.isEmpty()) ? "Android" : deviceName.replace("\r", "").replace("\n", "");
        String hdr = "POST /api/mobile/audio/uplink HTTP/1.1\r\n"
                + "Host: " + ep.host + ":" + ep.port + "\r\n"
                + "X-Aura-Token: " + ep.token + "\r\n"
                + "X-Aura-Device-Name: " + safeName + "\r\n"
                + "X-Aura-Enc: " + AuraCrypto.ENC_CHUNKED + "\r\n"
                + "X-Aura-Nonce: " + AuraCrypto.encodeB64(baseNonce) + "\r\n"
                + "Connection: close\r\n\r\n";
        OutputStream os = sock.getOutputStream();
        os.write(hdr.getBytes(StandardCharsets.UTF_8));
        os.flush();
        return sock;
    }

    public static JSONObject joinAudioSession(Prefs prefs, Endpoint ep, String role, String codec) throws Exception {
        JSONObject req = new JSONObject();
        req.put("role", "uplink".equals(role) ? "uplink" : "listener");
        req.put("codec", AudioCodec.normalizeCodecName(codec));
        req.put("device_name", ep.myDeviceName);
        req.put("direct", true);
        HttpResult r = execAuthed(prefs, ep, "/api/mobile/audio/join", "POST", "application/json",
                req.toString().getBytes(StandardCharsets.UTF_8), 3000);
        if (r.code != 200) throw new Exception("HTTP " + r.code);
        return new JSONObject(r.body);
    }

    public static boolean postMobileAudioMedia(Prefs prefs, Endpoint ep, JSONObject media) {
        if (ep == null || !ep.hasConnection() || media == null) return false;
        try {
            HttpResult r = execAuthed(prefs, ep, "/api/mobile/audio/media", "POST", "application/json",
                    media.toString().getBytes(StandardCharsets.UTF_8), 2500);
            if (r.code == 200) {
                return true;
            }
            AudioDiagLog.log("MEDIA_ERR", "peer=" + ep.name + " http=" + r.code);
            return false;
        } catch (Throwable e) {
            AudioDiagLog.log("MEDIA_ERR", "peer=" + ep.name + " err=" + e.getMessage());
            return false;
        }
    }

    public static JSONObject fetchAudioApps(Prefs prefs, Endpoint ep) throws Exception {
        HttpResult r = execAuthed(prefs, ep, "/api/mobile/audio/apps", "GET", null, null, 3000);
        if (r.code != 200) throw new Exception("HTTP " + r.code);
        return new JSONObject(r.body);
    }

    public static JSONObject postAudioChirpProbe(Prefs prefs, Endpoint ep) throws Exception {
        HttpResult r = execAuthed(prefs, ep, "/api/mobile/audio/chirp-probe", "POST", "application/json",
                "{}".getBytes(StandardCharsets.UTF_8), 3000);
        if (r.code != 200) throw new Exception("HTTP " + r.code);
        return new JSONObject(r.body);
    }

    public static JSONObject postAudioAutoAlign(Prefs prefs, Endpoint ep) throws Exception {
        HttpResult r = execAuthed(prefs, ep, "/api/mobile/audio/auto-align", "POST", "application/json",
                "{}".getBytes(StandardCharsets.UTF_8), 3000);
        if (r.code != 200) throw new Exception("HTTP " + r.code);
        return new JSONObject(r.body);
    }

    public static JSONObject fetchAudioOutputs(Prefs prefs, Endpoint ep) throws Exception {
        HttpResult r = execAuthed(prefs, ep, "/api/mobile/audio/outputs", "GET", null, null, 3000);
        if (r.code != 200) throw new Exception("HTTP " + r.code);
        return new JSONObject(r.body);
    }

    public static void leaveAudioSession(Prefs prefs, Endpoint ep, long sessionId) {
        if (ep == null || !ep.hasConnection() || sessionId <= 0) return;
        try {
            JSONObject req = new JSONObject();
            req.put("session_id", sessionId);
            execAuthed(prefs, ep, "/api/mobile/audio/leave", "POST", "application/json",
                    req.toString().getBytes(StandardCharsets.UTF_8), 2000);
        } catch (Throwable ignored) {}
    }

    public static JSONObject fetchAudioStatus(Prefs prefs, Endpoint ep) throws Exception {
        HttpResult r = execAuthed(prefs, ep, "/api/mobile/audio/status", "GET", null, null, 3000);
        if (r.code != 200) throw new Exception("HTTP " + r.code);
        return new JSONObject(r.body);
    }

    public static JSONObject postAudioConfig(Prefs prefs, Endpoint ep, JSONObject body) throws Exception {
        HttpResult r = execAuthed(prefs, ep, "/api/mobile/audio/config", "POST", "application/json",
                body.toString().getBytes(StandardCharsets.UTF_8), 3000);
        if (r.code != 200) throw new Exception("HTTP " + r.code);
        return new JSONObject(r.body);
    }

    public static JSONObject postAudioRoute(Prefs prefs, Endpoint ep, JSONObject body) throws Exception {
        HttpResult r = execAuthed(prefs, ep, "/api/mobile/audio/route", "POST", "application/json",
                body.toString().getBytes(StandardCharsets.UTF_8), 3000);
        if (r.code != 200) throw new Exception("HTTP " + r.code);
        return new JSONObject(r.body);
    }

    public static void runSseLoop(Prefs prefs, Endpoint ep, AtomicBoolean running, SseCallback cb) {
        boolean useWifiNext = false;
        int failStreak = 0;
        while (running.get()) {
            if (ep == null || !ep.hasConnection()) {
                cb.onStatus(false, "未配对");
                try { Thread.sleep(2000); } catch (InterruptedException ignored) { return; }
                continue;
            }
            HttpURLConnection conn = null;
            try {
                conn = openPlainOrWifi(useWifiNext, ep.baseUrl() + "/api/mobile/events", "GET", ep.token, 1800, 20000);
                conn.setRequestProperty("Accept", "text/event-stream");
                conn.setRequestProperty("X-Aura-Device-Name", ep.myDeviceName);
                if (conn.getResponseCode() != 200) {
                    cb.onStatus(false, "认证失败 " + conn.getResponseCode());
                    Thread.sleep(3000);
                    continue;
                }
                failStreak = 0;
                cb.onStatus(true, "已连接");
                BufferedReader br = new BufferedReader(new InputStreamReader(conn.getInputStream(), StandardCharsets.UTF_8));
                String curEvent = "message";
                StringBuilder data = new StringBuilder();
                String line;
                while (running.get() && (line = br.readLine()) != null) {
                    if (line.startsWith("event:")) curEvent = line.substring(6).trim();
                    else if (line.startsWith("data:")) {
                        if (data.length() > 0) data.append('\n');
                        data.append(line.substring(5).trim());
                    } else if (line.isEmpty()) {
                        if (data.length() > 0) {
                            if ("state".equals(curEvent)) {
                                try { cb.onState(new JSONObject(data.toString())); } catch (Throwable ignored) {}
                            } else if ("command".equals(curEvent)) {
                                cb.onCommandPending();
                            }
                        }
                        curEvent = "message";
                        data.setLength(0);
                    }
                }
            } catch (Throwable e) {
                failStreak++;
                if (hasActiveVpn(appCtx) && findWifiNetwork(appCtx) != null) useWifiNext = !useWifiNext;
                cb.onStatus(false, "重连中…");
                if (failStreak == 1) {
                    try { cb.onFastRoamNeeded(); } catch (Throwable ignored) {}
                }
            } finally {
                if (conn != null) conn.disconnect();
            }
            long backoff = failStreak >= 4 ? 3500L : (failStreak == 3 ? 1800L : (failStreak == 2 ? 900L : 400L));
            try { Thread.sleep(backoff); } catch (InterruptedException ignored) { if (!running.get()) return; }
        }
    }

    public static void runSseLoop(Prefs prefs, AtomicBoolean running, SseCallback cb) {
        runSseLoop(prefs, Endpoint.fromPrefs(prefs), running, cb);
    }
}
