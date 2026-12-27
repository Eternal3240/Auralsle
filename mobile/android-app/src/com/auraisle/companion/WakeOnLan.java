package com.auraisle.companion;

import java.net.DatagramPacket;
import java.net.DatagramSocket;
import java.net.InetAddress;

/**
 * 局域网 Wake-on-LAN (WoL) 魔法包远程唤醒休眠/关机电脑。
 */
public final class WakeOnLan {
    private WakeOnLan() {}

    public static byte[] parseMac(String macStr) {
        if (macStr == null) return null;
        String clean = macStr.replace(":", "").replace("-", "").replace(".", "").trim();
        if (clean.length() != 12) return null;
        byte[] out = new byte[6];
        try {
            for (int i = 0; i < 6; i++) {
                out[i] = (byte) Integer.parseInt(clean.substring(i * 2, i * 2 + 2), 16);
            }
            return out;
        } catch (Throwable ignored) {
            return null;
        }
    }

    public static boolean sendMagicPacket(String macStr, String pcHost) {
        byte[] mac = parseMac(macStr);
        if (mac == null) return false;
        byte[] pkt = new byte[102];
        for (int i = 0; i < 6; i++) pkt[i] = (byte) 0xFF;
        for (int i = 0; i < 16; i++) System.arraycopy(mac, 0, pkt, 6 + i * 6, 6);

        boolean sentAny = false;
        DatagramSocket sock = null;
        try {
            sock = new DatagramSocket();
            sock.setBroadcast(true);
            String[] targets;
            if (pcHost != null && pcHost.contains(".")) {
                int dot = pcHost.lastIndexOf('.');
                targets = new String[]{"255.255.255.255", pcHost.substring(0, dot + 1) + "255"};
            } else {
                targets = new String[]{"255.255.255.255"};
            }
            for (String ip : targets) {
                for (int port : new int[]{9, 7}) {
                    try {
                        InetAddress addr = InetAddress.getByName(ip);
                        sock.send(new DatagramPacket(pkt, pkt.length, addr, port));
                        sentAny = true;
                    } catch (Throwable ignored) {}
                }
            }
        } catch (Throwable ignored) {
            return false;
        } finally {
            if (sock != null) sock.close();
        }
        return sentAny;
    }
}
