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
    }

    private AuraClient() {}

    @SuppressWarnings("deprecation")
    private static Network findWifiNetwork(Context ctx) {
        if (ctx == null) return null;
        try {
            ConnectivityManager cm = (ConnectivityManager) ctx.getApplicationContext()
                    .getSystemService(Context.CONNECTIVITY_SERVICE);
            if (cm == null) return null;
            Network[] all = cm.getAllNetworks();
            Network fallback = null;
            for (Network net : all) {
                NetworkCapabilities caps = cm.getNetworkCapabilities(net);
                if (caps == null || !caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI)) continue;
                LinkProperties lp = cm.getLinkProperties(net);
                if (lp != null) {
                    for (LinkAddress la : lp.getLinkAddresses()) {
                        InetAddress addr = la.getAddress();
                        if (addr instanceof Inet4Address && isPrivateLanIpv4(addr.getHostAddress()) && !isCgnatIpv4(addr.getHostAddress())) {
                            return net;
                        }
                    }
                }
                if (fallback == null) fallback = net;
            }
            return fallback;
        } catch (Throwable ignored) {
            return null;
        }
    }

    @SuppressWarnings("deprecation")
    private static boolean hasActiveVpn(Context ctx) {
        if (ctx == null) return false;
        try {
            ConnectivityManager cm = (ConnectivityManager) ctx.getApplicationContext()
                    .getSystemService(Context.CONNECTIVITY_SERVICE);
            if (cm == null) return false;
            for (Network net : cm.getAllNetworks()) {
                NetworkCapabilities caps = cm.getNetworkCapabilities(net);
                if (caps != null && caps.hasTransport(NetworkCapabilities.TRANSPORT_VPN)) return true;
            }
        } catch (Throwable ignored) {}
        return false;
    }

    private static boolean isPreferredLanInterface(String name) {
        if (name == null) return false;
        String n = name.toLowerCase(Locale.US);
        if (n.startsWith("rmnet") || n.startsWith("ccmni") || n.startsWith("tun")
                || n.startsWith("ppp") || n.startsWith("dummy") || n.equals("lo")
                || n.startsWith("p2p") || n.startsWith("v4-rmnet") || n.startsWith("sit")) {
            return false;
        }
        return n.startsWith("wlan") || n.startsWith("eth") || n.startsWith("ap") || n.startsWith("swlan");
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
        Socket s = null;
        try {
            s = new Socket();
            s.connect(new InetSocketAddress(ip, port), timeoutMs);
            return true;
        } catch (Throwable e) {
            if (isEperm(e)) {
                recordEpermDiag(appCtx, "TCP 探测");
            }
            if (vpnActive && wifiNet != null) {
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
        String devName = Build.MODEL != null && !Build.MODEL.isEmpty() ? Build.MODEL : "Android";
        long t0 = System.currentTimeMillis();
        Exception lastErr = null;
        int attempts = (vpnActive && wifiNet != null) ? 2 : 1;
        for (int attempt = 0; attempt < attempts; attempt++) {
            Socket s = null;
            try {
                s = (attempt == 0 || wifiNet == null) ? new Socket() : wifiNet.getSocketFactory().createSocket();
                s.connect(new InetSocketAddress(h, p), 1800);
                s.close();
                s = null;
                PeerBean pb = registerOrProbeHttp(attempt == 1 ? wifiNet : null, vpnActive, h, p, devName, 0, "直连");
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
        final String wifiIp = getWifiIpv4(ctx, wifiNet);
        final String primaryPrefix = prefix24(wifiIp);
        final String devName = Build.MODEL != null && !Build.MODEL.isEmpty() ? Build.MODEL : "Android";

        if (!preDiag.ok && (preDiag.socketEperm || !preDiag.hasAidInetGroup)) {
            lastEpermBlocked = true;
            lastSocketDiag = preDiag.summary;
            return new ScanResult(new ArrayList<>(), wifiIp, primaryPrefix, false, preDiag.summary);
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

        // 1) t=0ms 并发直探：上次 IP + 全部已保存电脑 + Wi-Fi 网关 + /proc/net/arp 邻居（覆盖热点/跨网段）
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
        collectGatewayAndArpHosts(ctx, wifiNet, wifiIp, seedHosts);
        if (!seedHosts.isEmpty()) {
            ExecutorService seedPool = Executors.newFixedThreadPool(Math.min(8, seedHosts.size()));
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

        // 2) 组播 + mDNS `_auraisle._tcp.local` 查询（兼容手机热点与不同路由器隔离）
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
            NetworkInterface wifiNif = findInterfaceForIp(wifiIp);
            if (wifiNif != null) {
                try { sock.setNetworkInterface(wifiNif); } catch (Throwable ignored) {}
            }
            try { sock.setTimeToLive(4); } catch (Throwable ignored) {}
            try {
                if (wifiNif != null) {
                    sock.joinGroup(new InetSocketAddress(InetAddress.getByName(COMPAT_MCAST_ADDR), COMPAT_DISCOVERY_PORT), wifiNif);
                } else {
                    sock.joinGroup(InetAddress.getByName(COMPAT_MCAST_ADDR));
                }
            } catch (Throwable ignored) {}
            sock.setSoTimeout(160);

            byte[] annBytes = buildDiscoveryPayload(devName, regPortFinal, true).toString().getBytes(StandardCharsets.UTF_8);
            sendUdpBurst(sock, annBytes, primaryPrefix);
            sendMdnsQuery(sock);

            long start = System.currentTimeMillis();
            boolean b1 = false, startedFallback = false;
            long deadline = start + Math.max(1200, Math.min(timeoutMs, 1800));
            byte[] buf = new byte[2048];
            while (System.currentTimeMillis() < deadline) {
                long elapsed = System.currentTimeMillis() - start;
                if (elapsed >= 450 && !found.isEmpty()) break;
                if (!b1 && elapsed >= 320) {
                    b1 = true;
                    sendUdpBurst(sock, annBytes, primaryPrefix);
                    sendMdnsQuery(sock);
                }
                // 若 650ms 仍未发现设备，退回轻量 24 线程单 /24 HTTP 探测
                if (!startedFallback && elapsed >= 650 && found.isEmpty() && !primaryPrefix.isEmpty()) {
                    startedFallback = true;
                    fallbackPool = Executors.newFixedThreadPool(24);
                    final ExecutorService fp = fallbackPool;
                    for (int hostNum = 1; hostNum <= 254; hostNum++) {
                        final String ip = primaryPrefix + hostNum;
                        if (ip.equals(wifiIp) || seedHosts.contains(ip)) continue;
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
                try {
                    DatagramPacket pkt = new DatagramPacket(buf, buf.length);
                    sock.receive(pkt);
                    String txt = new String(pkt.getData(), 0, pkt.getLength(), StandardCharsets.UTF_8);
                    InetAddress addr = pkt.getAddress();
                    if (addr == null) continue;
                    String host = addr.getHostAddress();
                    if (host == null || host.startsWith("127.") || host.equals(wifiIp)) continue;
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
                try { fallbackPool.awaitTermination(1000, TimeUnit.MILLISECONDS); } catch (InterruptedException ignored) {}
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
        if (wifiIp.isEmpty() && list.isEmpty()) {
            note = "未检测到 Wi-Fi 连接，请确认手机与电脑处于同一网络";
        } else if (list.isEmpty() && lastEpermBlocked) {
            note = lastSocketDiag.isEmpty() ? "系统拦截了联网权限 (EPERM)" : lastSocketDiag;
        } else if (list.isEmpty()) {
            String extra = vpnActive ? "（VPN 开启中）" : "";
            note = "Wi-Fi " + wifiIp + extra + " · 未发现电脑（确认电脑灵屿已开启，或手动输入 IP 连接）";
        } else {
            note = "已发现 " + list.size() + " 台电脑，点击即可连接";
        }
        return new ScanResult(list, wifiIp, subnetLabel, vpnActive && wifiNet != null, note);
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
        boolean canTryWifi = vpnActive && wifiNet != null && isPrivateLanIpv4(host);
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

    private static void verifyOrPinFingerprint(Prefs prefs, String fp) throws SecurityException {
        if (prefs == null || fp == null || fp.trim().isEmpty()) return;
        String clean = fp.trim();
        String pinned = prefs.getPcFingerprint();
        if (pinned.isEmpty()) {
            prefs.setPcFingerprint(clean);
            prefs.upsertSavedPc(prefs.getPcName(), prefs.getHost(), prefs.getPort(), prefs.getToken(), prefs.isTrusted(), prefs.getPcDeviceId(), clean);
        } else if (!pinned.equals(clean)) {
            throw new SecurityException("电脑身份指纹不匹配（可能遭遇局域网中间人或 IP 被复用），请在连接页重新配对");
        }
    }

    /** 端到端加密请求（F9）：支持 TOFU 指纹校验，自动回退兼容旧版未启用加密的 PC。 */
    private static HttpResult execAuthed(Prefs prefs, String pathWithQuery, String method, String innerContentType, byte[] plainBody, int timeoutMs) throws Exception {
        String pathOnly = pathWithQuery;
        int q = pathWithQuery.indexOf('?');
        if (q >= 0) pathOnly = pathWithQuery.substring(0, q);
        byte[] aad = pathOnly.getBytes(StandardCharsets.UTF_8);
        String tok = prefs.getToken();
        boolean useEnc = prefs.isE2eeEnabled() && tok != null && !tok.isEmpty();

        Map<String, String> hdrs = new java.util.HashMap<>();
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
        HttpResult r = executeHttpFull(
                findWifiNetwork(appCtx), hasActiveVpn(appCtx),
                prefs.baseUrl() + pathWithQuery, method, tok,
                wireContentType, wireBody, timeoutMs, timeoutMs, hdrs
        );
        verifyOrPinFingerprint(prefs, r.fingerprint);
        if (AuraCrypto.ENC_SINGLE.equals(r.encMode) && !r.nonceB64.isEmpty()) {
            byte[] dec = AuraCrypto.decrypt(tok, r.nonceB64, aad, r.rawBytes);
            return new HttpResult(r.code, new String(dec, StandardCharsets.UTF_8), dec, r.encMode, r.nonceB64, r.fingerprint);
        }
        return r;
    }

    private static HttpURLConnection openPlainOrWifi(boolean useWifi, String urlStr, String method, String token, int connectMs, int readMs) throws Exception {
        URL url = new URL(urlStr);
        boolean vpn = hasActiveVpn(appCtx);
        Network wifiNet = (useWifi && vpn) ? findWifiNetwork(appCtx) : null;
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

    public static JSONObject fetchRemoteStatus(Prefs prefs) throws Exception {
        HttpResult r = execAuthed(prefs, "/api/mobile/remote/status", "GET", null, null, 5000);
        if (r.code < 200 || r.code >= 300) throw new Exception("HTTP " + r.code);
        JSONObject obj = new JSONObject(r.body);
        String mac = obj.optString("mac", "").trim();
        if (!mac.isEmpty() && !mac.equals(prefs.getPcMac())) {
            prefs.setPcMac(mac);
            prefs.upsertSavedPc(prefs.getPcName(), prefs.getHost(), prefs.getPort(), prefs.getToken(), prefs.isTrusted(), prefs.getPcDeviceId(), prefs.getPcFingerprint(), mac);
        }
        return obj;
    }

    public static boolean postClipboardText(Prefs prefs, String text) {
        if (!prefs.hasConnection() || text == null || text.isEmpty()) return false;
        try {
            HttpResult r = execAuthed(prefs, "/api/mobile/clipboard", "POST",
                    "text/plain; charset=utf-8", text.getBytes(StandardCharsets.UTF_8), 5000);
            return r.code >= 200 && r.code < 300;
        } catch (Throwable e) {
            return false;
        }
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
        return postJsonOk(prefs, "/api/mobile/remote/media", "{\"action\":\"" + action + "\"}");
    }

    public static boolean postVolume(Prefs prefs, int pct) {
        int clamped = Math.max(0, Math.min(100, pct));
        return postJsonOk(prefs, "/api/mobile/remote/media", "{\"action\":\"set_volume\",\"volume\":" + clamped + "}");
    }

    public static Bitmap fetchRemoteScreenshot(Prefs prefs, int maxW) throws Exception {
        if (prefs == null || !prefs.hasConnection()) throw new Exception("尚未连接电脑");
        int cw = Math.max(320, Math.min(1920, maxW));
        HttpResult r = execAuthed(prefs, "/api/mobile/remote/screenshot?max_w=" + cw, "GET", null, null, 12000);
        if (r.code == 403) throw new Exception("查看电脑屏幕需要「已信任设备」，请先点击「申请设为信任设备」");
        if (r.code < 200 || r.code >= 300) throw new Exception("获取屏幕快照失败 (HTTP " + r.code + ")");
        Bitmap bmp = BitmapFactory.decodeByteArray(r.rawBytes, 0, r.rawBytes.length);
        if (bmp == null) throw new Exception("屏幕快照解码失败");
        return bmp;
    }

    public static Bitmap fetchMediaCover(Prefs prefs) {
        if (prefs == null || !prefs.hasConnection()) return null;
        try {
            HttpResult r = execAuthed(prefs, "/api/mobile/remote/media-cover", "GET", null, null, 6000);
            if (r.code < 200 || r.code >= 300 || r.rawBytes.length == 0) return null;
            return BitmapFactory.decodeByteArray(r.rawBytes, 0, r.rawBytes.length);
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
        if (prefs == null || !prefs.hasConnection()) return false;
        try {
            JSONObject obj = new JSONObject();
            obj.put("kind", "abs_click");
            obj.put("x", Math.max(0f, Math.min(1f, xNorm)));
            obj.put("y", Math.max(0f, Math.min(1f, yNorm)));
            obj.put("button", (button == null || button.isEmpty()) ? "left" : button);
            HttpResult r = execAuthed(prefs, "/api/mobile/remote/input", "POST",
                    "application/json; charset=utf-8", obj.toString().getBytes(StandardCharsets.UTF_8), 5000);
            return r.code >= 200 && r.code < 300;
        } catch (Throwable ignored) {
            return false;
        }
    }

    public static boolean postPower(Prefs prefs, String action) {
        return postJsonOk(prefs, "/api/mobile/remote/power", "{\"action\":\"" + action + "\"}");
    }

    public static boolean postAiAsk(Prefs prefs, long id, String action) {
        return postJsonOk(prefs, "/api/mobile/remote/ai-ask", "{\"id\":" + id + ",\"action\":\"" + action + "\"}");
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
        if (url == null || !(url.startsWith("http://") || url.startsWith("https://"))) return false;
        try {
            JSONObject obj = new JSONObject();
            obj.put("url", url.trim());
            return postJsonOk(prefs, "/api/mobile/open-url", obj.toString());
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

    public static boolean postPhoneNotify(Prefs prefs, String pkg, String app, String title, String body, String code, String iconB64, String sbnKey, boolean canReply) {
        if (!prefs.hasConnection()) return false;
        try {
            JSONObject obj = new JSONObject();
            if (pkg != null && !pkg.isEmpty()) obj.put("pkg", pkg);
            obj.put("app", app);
            obj.put("title", title);
            obj.put("body", body);
            obj.put("device_name", prefs.getDeviceName());
            if (code != null && !code.isEmpty()) obj.put("code", code);
            if (iconB64 != null && !iconB64.isEmpty()) obj.put("icon_b64", iconB64);
            if (sbnKey != null && !sbnKey.isEmpty()) obj.put("sbn_key", sbnKey);
            obj.put("can_reply", canReply);
            return postJsonOk(prefs, "/api/mobile/phone-notify", obj.toString());
        } catch (Throwable e) {
            return false;
        }
    }

    public static boolean postPhoneCall(Prefs prefs, String state, String caller, String detail) {
        if (!prefs.hasConnection()) return false;
        try {
            JSONObject obj = new JSONObject();
            obj.put("state", "ringing".equalsIgnoreCase(state) ? "ringing" : "ended");
            obj.put("caller", caller == null ? "" : caller);
            obj.put("detail", detail == null ? "" : detail);
            return postJsonOk(prefs, "/api/mobile/phone-call", obj.toString());
        } catch (Throwable e) {
            return false;
        }
    }

    public static boolean postPhoneStatus(Prefs prefs, int battery, boolean charging, Float tempC, boolean hasPriv) {
        return postPhoneStatus(prefs, battery, charging, tempC, hasPriv, false);
    }

    public static boolean postPhoneStatus(Prefs prefs, int battery, boolean charging, Float tempC, boolean hasPriv, boolean dnd) {
        if (!prefs.hasConnection()) return false;
        try {
            JSONObject obj = new JSONObject();
            obj.put("device_name", prefs.getDeviceName());
            obj.put("battery", battery);
            obj.put("charging", charging);
            if (tempC != null) obj.put("temp_c", tempC);
            obj.put("root_ksu", hasPriv);
            obj.put("dnd", dnd);
            return postJsonOk(prefs, "/api/mobile/phone-status", obj.toString());
        } catch (Throwable e) {
            return false;
        }
    }

    public static JSONArray fetchCommands(Prefs prefs) {
        if (!prefs.hasConnection()) return new JSONArray();
        try {
            HttpResult r = execAuthed(prefs, "/api/mobile/commands", "GET", null, null, 5000);
            if (r.code >= 200 && r.code < 300) {
                JSONObject obj = new JSONObject(r.body);
                return obj.optJSONArray("commands") != null ? obj.optJSONArray("commands") : new JSONArray();
            }
        } catch (Throwable ignored) {}
        return new JSONArray();
    }

    private static boolean postJsonOk(Prefs prefs, String path, String json) {
        if (!prefs.hasConnection()) return false;
        try {
            HttpResult r = execAuthed(prefs, path, "POST",
                    "application/json; charset=utf-8", json.getBytes(StandardCharsets.UTF_8), 5000);
            return r.code >= 200 && r.code < 300;
        } catch (Throwable e) {
            return false;
        }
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
        if (prefs == null || !prefs.hasConnection() || body == null) return false;
        return postJsonOk(prefs, "/api/mobile/remote/input", body.toString());
    }

    /** 多电脑自动漫游：并发探测历史已配对设备，返回首个在线设备。 */
    public static Prefs.SavedPc roamSavedPcs(Prefs prefs) {
        if (prefs == null) return null;
        List<Prefs.SavedPc> list = prefs.getSavedPcs();
        if (list.isEmpty()) return null;
        for (Prefs.SavedPc pc : list) {
            try {
                HttpResult r = executeHttp(findWifiNetwork(appCtx), hasActiveVpn(appCtx),
                        "http://" + pc.host + ":" + pc.port + "/api/info",
                        "GET", null, null, null, 700, 900);
                if (r.code == 200) {
                    return pc;
                }
            } catch (Throwable ignored) {}
        }
        return null;
    }

    /** Wi-Fi 切换自动重连与电脑 IP 变更无感漫游（F8）：按 device_id 匹配并自动刷新 IP。 */
    public static boolean roamByDeviceId(Context ctx, Prefs prefs) {
        if (ctx == null || prefs == null || !prefs.hasConnection()) return false;
        try {
            HttpResult ping = executeHttp(findWifiNetwork(ctx), hasActiveVpn(ctx),
                    prefs.baseUrl() + "/api/info", "GET", null, null, null, 700, 900);
            if (ping.code == 200) {
                JSONObject info = new JSONObject(ping.body);
                String id = info.optString("id", "");
                String fp = info.optString("aura_fingerprint", "");
                if (!id.isEmpty() && prefs.getPcDeviceId().isEmpty()) prefs.setPcDeviceId(id);
                if (!fp.isEmpty() && prefs.getPcFingerprint().isEmpty()) prefs.setPcFingerprint(fp);
                return false;
            }
        } catch (Throwable ignored) {}

        ScanResult sr = discoverPeers(ctx, "", prefs.getPort(), 1600, null);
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

    /** 极速直发图片原始字节（跳过 Android 端解码/缩放/重编码，0ms CPU 预处理）。 */
    public static boolean postClipboardRawBytes(Prefs prefs, byte[] payload, String mime) {
        if (prefs == null || !prefs.hasConnection() || payload == null || payload.length == 0 || payload.length > 5 * 1024 * 1024) {
            return false;
        }
        try {
            HttpResult r = execAuthed(prefs, "/api/mobile/clipboard", "POST", mime, payload, 15000);
            return r.code >= 200 && r.code < 300;
        } catch (Throwable e) {
            return false;
        }
    }

    private static String detectRawFastMime(byte[] data, int len) {
        if (data == null || len < 8) return null;
        // JPEG (FF D8) <= 2.2 MB: direct pass-through
        if ((data[0] & 0xFF) == 0xFF && (data[1] & 0xFF) == 0xD8 && len <= 2_200_000) {
            return "image/jpeg";
        }
        // PNG (89 50 4E 47) <= 900 KB: direct pass-through
        if ((data[0] & 0xFF) == 0x89 && (data[1] & 0xFF) == 0x50
                && (data[2] & 0xFF) == 0x4E && (data[3] & 0xFF) == 0x47
                && len <= 900_000) {
            return "image/png";
        }
        return null;
    }

    /** 手机图片剪贴板上传（小图零编解码直传，大图硬件级子采样 + RGB_565 + JPEG 86 极速压缩）。 */
    public static boolean postClipboardImage(Prefs prefs, ContentResolver cr, Uri imgUri) {
        if (prefs == null || !prefs.hasConnection() || cr == null || imgUri == null) return false;
        try {
            byte[] raw = null;
            try (InputStream is = cr.openInputStream(imgUri)) {
                if (is == null) return false;
                ByteArrayOutputStream bos = new ByteArrayOutputStream(65536);
                byte[] buf = new byte[32768];
                int n;
                int total = 0;
                while ((n = is.read(buf)) >= 0) {
                    total += n;
                    if (total > 12 * 1024 * 1024) { raw = null; break; }
                    bos.write(buf, 0, n);
                    raw = bos.toByteArray();
                }
            }
            if (raw != null && raw.length > 0) {
                String fastMime = detectRawFastMime(raw, raw.length);
                if (fastMime != null) {
                    return postClipboardRawBytes(prefs, raw, fastMime);
                }
                BitmapFactory.Options bounds = new BitmapFactory.Options();
                bounds.inJustDecodeBounds = true;
                BitmapFactory.decodeByteArray(raw, 0, raw.length, bounds);
                if (bounds.outWidth <= 0 || bounds.outHeight <= 0) return false;
                int sample = 1;
                int maxSrc = Math.max(bounds.outWidth, bounds.outHeight);
                while (maxSrc / sample > 1800) sample *= 2;
                BitmapFactory.Options opts = new BitmapFactory.Options();
                opts.inSampleSize = sample;
                opts.inPreferredConfig = Bitmap.Config.RGB_565;
                Bitmap bmp = BitmapFactory.decodeByteArray(raw, 0, raw.length, opts);
                return bmp != null && postClipboardBitmap(prefs, bmp);
            }
            BitmapFactory.Options bounds = new BitmapFactory.Options();
            bounds.inJustDecodeBounds = true;
            try (InputStream is = cr.openInputStream(imgUri)) {
                if (is == null) return false;
                BitmapFactory.decodeStream(is, null, bounds);
            }
            int sample = 1;
            int maxSrc = Math.max(bounds.outWidth, bounds.outHeight);
            while (maxSrc / sample > 1800) sample *= 2;
            BitmapFactory.Options opts = new BitmapFactory.Options();
            opts.inSampleSize = sample;
            opts.inPreferredConfig = Bitmap.Config.RGB_565;
            Bitmap bmp;
            try (InputStream is = cr.openInputStream(imgUri)) {
                if (is == null) return false;
                bmp = BitmapFactory.decodeStream(is, null, opts);
            }
            if (bmp == null) return false;
            return postClipboardBitmap(prefs, bmp);
        } catch (Throwable e) {
            return false;
        }
    }

    /** 截屏 FileObserver 直传文件（零编解码直传 + 硬件级子采样 + RGB_565 + JPEG 86 快压）。 */
    public static boolean postClipboardFile(Prefs prefs, File file) {
        if (prefs == null || !prefs.hasConnection() || file == null || !file.isFile()) return false;
        try {
            long len = file.length();
            if (len <= 0L) return false;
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
                            return postClipboardRawBytes(prefs, raw, fastMime);
                        }
                    }
                }
            }
            String path = file.getAbsolutePath();
            BitmapFactory.Options bounds = new BitmapFactory.Options();
            bounds.inJustDecodeBounds = true;
            BitmapFactory.decodeFile(path, bounds);
            if (bounds.outWidth <= 0 || bounds.outHeight <= 0) return false;
            int sample = 1;
            int maxSrc = Math.max(bounds.outWidth, bounds.outHeight);
            while (maxSrc / sample > 1800) sample *= 2;
            BitmapFactory.Options opts = new BitmapFactory.Options();
            opts.inSampleSize = sample;
            opts.inPreferredConfig = Bitmap.Config.RGB_565;
            Bitmap bmp = BitmapFactory.decodeFile(path, opts);
            if (bmp == null) return false;
            return postClipboardBitmap(prefs, bmp);
        } catch (Throwable e) {
            return false;
        }
    }

    public static boolean postClipboardBitmap(Prefs prefs, Bitmap bmp) {
        if (prefs == null || !prefs.hasConnection() || bmp == null) return false;
        try {
            int w = bmp.getWidth(), h = bmp.getHeight();
            int maxDim = 1600;
            if (w > maxDim || h > maxDim) {
                float scale = Math.min((float) maxDim / w, (float) maxDim / h);
                Bitmap scaled = Bitmap.createScaledBitmap(bmp, Math.max(1, Math.round(w * scale)), Math.max(1, Math.round(h * scale)), true);
                if (scaled != bmp) bmp.recycle();
                bmp = scaled;
            }
            ByteArrayOutputStream bos = new ByteArrayOutputStream(131072);
            String mime;
            if (Math.max(bmp.getWidth(), bmp.getHeight()) > 600) {
                bmp.compress(Bitmap.CompressFormat.JPEG, 86, bos);
                mime = "image/jpeg";
            } else {
                bmp.compress(Bitmap.CompressFormat.PNG, 95, bos);
                mime = "image/png";
                if (bos.size() == 0 || bos.size() > 3500 * 1024) {
                    bos.reset();
                    bmp.compress(Bitmap.CompressFormat.JPEG, 86, bos);
                    mime = "image/jpeg";
                }
            }
            byte[] payload = bos.toByteArray();
            bmp.recycle();
            return postClipboardRawBytes(prefs, payload, mime);
        } catch (Throwable e) {
            return false;
        }
    }

    /** 仅读入内存预览电脑图片剪贴板（不自动写入相册）。 */
    public static byte[] fetchClipImageBytes(Prefs prefs, String clipId) {
        if (prefs == null || !prefs.hasConnection() || clipId == null || clipId.isEmpty()) return null;
        try {
            HttpResult r = execAuthed(prefs, "/api/mobile/clip-image/" + URLEncoder.encode(clipId, "UTF-8"), "GET", null, null, 15000);
            if (r.code < 200 || r.code >= 300 || r.rawBytes.length == 0) return null;
            return r.rawBytes;
        } catch (Throwable e) {
            return null;
        }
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
    public static Uri downloadClipImageToGallery(Context ctx, Prefs prefs, String clipId) {
        byte[] bytes = fetchClipImageBytes(prefs, clipId);
        if (bytes == null) return null;
        return saveImageBytesToGallery(ctx, bytes, "AuraIsle_clip_" + clipId + ".png", "image/png");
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
        if (!prefs.hasConnection()) return false;
        String name = queryDisplayName(cr, uri);
        long size = querySize(cr, uri);
        String url;
        try {
            url = prefs.baseUrl() + "/api/mobile/upload?name=" + URLEncoder.encode(name, "UTF-8");
        } catch (Throwable e) {
            return false;
        }
        boolean useEnc = prefs.isE2eeEnabled() && !prefs.getToken().isEmpty();
        int attempts = hasActiveVpn(appCtx) && findWifiNetwork(appCtx) != null ? 2 : 1;
        for (int attempt = 0; attempt < attempts; attempt++) {
            HttpURLConnection conn = null;
            try {
                conn = openPlainOrWifi(attempt == 1, url, "POST", prefs.getToken(), 5000, 120_000);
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
                                prefs.getToken(), baseNonce, "mobile-upload".getBytes(StandardCharsets.UTF_8),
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
            String fileId,
            String fileName,
            AtomicBoolean cancelFlag,
            ProgressListener progress
    ) {
        return downloadFileResumable(ctx, prefs, "/api/mobile/download/", fileId, fileName, cancelFlag, progress);
    }

    public static Uri downloadShelfFileResumable(
            Context ctx,
            Prefs prefs,
            String fileId,
            String fileName,
            AtomicBoolean cancelFlag,
            ProgressListener progress
    ) {
        return downloadFileResumable(ctx, prefs, "/api/mobile/shelf-download/", fileId, fileName, cancelFlag, progress);
    }

    /** 支持 HTTP Range 断点续传 + AES-256-GCM 分块流式解密 + 进度速度回调 + 取消的免确认接收。 */
    private static Uri downloadFileResumable(
            Context ctx,
            Prefs prefs,
            String apiPrefix,
            String fileId,
            String fileName,
            AtomicBoolean cancelFlag,
            ProgressListener progress
    ) {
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
            url = prefs.baseUrl() + apiPrefix + URLEncoder.encode(fileId, "UTF-8");
        } catch (Throwable e) {
            return null;
        }

        File partFile = new File(ctx.getCacheDir(), "dl_" + fileId.replaceAll("[^A-Za-z0-9_-]", "_") + ".part");
        long existing = partFile.exists() ? partFile.length() : 0L;
        final long tStart = System.currentTimeMillis();
        final long[] lastCb = new long[]{0L};

        HttpURLConnection conn = null;
        Uri pendingUri = null;
        try {
            conn = openPlainOrWifi(false, url, "GET", prefs.getToken(), 6000, 120_000);
            if (prefs.isE2eeEnabled() && !prefs.getToken().isEmpty()) {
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
                conn = openPlainOrWifi(false, url, "GET", prefs.getToken(), 6000, 120_000);
                if (prefs.isE2eeEnabled() && !prefs.getToken().isEmpty()) {
                    conn.setRequestProperty("X-Aura-Accept-Enc", AuraCrypto.ENC_CHUNKED);
                }
                code = conn.getResponseCode();
            }
            if (code != 200 && code != 206) return null;
            verifyOrPinFingerprint(prefs, conn.getHeaderField("X-Aura-Fingerprint"));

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
                            prefs.getToken(), baseNonce, "mobile-download".getBytes(StandardCharsets.UTF_8),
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

    public static void runSseLoop(Prefs prefs, AtomicBoolean running, SseCallback cb) {
        boolean useWifiNext = false;
        int failStreak = 0;
        while (running.get()) {
            if (!prefs.hasConnection()) {
                cb.onStatus(false, "未配对");
                try { Thread.sleep(2000); } catch (InterruptedException ignored) { return; }
                continue;
            }
            HttpURLConnection conn = null;
            try {
                conn = openPlainOrWifi(useWifiNext, prefs.baseUrl() + "/api/mobile/events", "GET", prefs.getToken(), 6000, 45000);
                conn.setRequestProperty("Accept", "text/event-stream");
                if (conn.getResponseCode() != 200) {
                    cb.onStatus(false, "认证失败 " + conn.getResponseCode());
                    Thread.sleep(5000);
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
            } finally {
                if (conn != null) conn.disconnect();
            }
            long backoff = failStreak >= 3 ? 8000L : 3000L;
            try { Thread.sleep(backoff); } catch (InterruptedException ignored) { return; }
        }
    }
}
