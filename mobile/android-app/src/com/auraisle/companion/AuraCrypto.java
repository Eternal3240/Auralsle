package com.auraisle.companion;

import android.util.Base64;

import java.io.DataInputStream;
import java.io.EOFException;
import java.io.InputStream;
import java.io.OutputStream;
import java.io.RandomAccessFile;
import java.nio.charset.StandardCharsets;
import java.security.SecureRandom;
import java.util.concurrent.atomic.AtomicBoolean;

import javax.crypto.Cipher;
import javax.crypto.Mac;
import javax.crypto.spec.GCMParameterSpec;
import javax.crypto.spec.SecretKeySpec;

/**
 * 与 PC 端 Rust (`src/lan_share/protocol.rs` ring AES-256-GCM / HMAC-SHA256) 严格对齐的端到端加密实现。
 * - 单包载荷：`X-Aura-Enc: aes-256-gcm-v1` + `X-Aura-Nonce` (Base64 12B)，AAD 为请求 path（不含 query）。
 * - 流式分块：`X-Aura-Enc: aes-256-gcm-chunked-v1`，格式 `[u32 BE ct_len][ct]... [0u32]`，64KB 分块。
 */
public final class AuraCrypto {
    public static final String ENC_SINGLE = "aes-256-gcm-v1";
    public static final String ENC_CHUNKED = "aes-256-gcm-chunked-v1";
    private static final int FILE_CHUNK_SIZE = 64 * 1024;
    private static final byte[] KEY_LABEL = "auraisle-mobile-e2ee-v1".getBytes(StandardCharsets.UTF_8);
    private static final SecureRandom RNG = new SecureRandom();

    public static final class EncResult {
        public final String nonceB64;
        public final byte[] ciphertext;

        EncResult(String nonceB64, byte[] ciphertext) {
            this.nonceB64 = nonceB64;
            this.ciphertext = ciphertext;
        }
    }

    public interface StreamProgress {
        void onBytes(long plainBytesDone);
    }

    private AuraCrypto() {}

    public static byte[] deriveKey(String token) throws Exception {
        Mac mac = Mac.getInstance("HmacSHA256");
        mac.init(new SecretKeySpec(KEY_LABEL, "HmacSHA256"));
        return mac.doFinal(token.getBytes(StandardCharsets.UTF_8));
    }

    public static byte[] randomNonce12() {
        byte[] n = new byte[12];
        RNG.nextBytes(n);
        return n;
    }

    public static String encodeB64(byte[] raw) {
        return Base64.encodeToString(raw, Base64.NO_WRAP);
    }

    public static byte[] decodeB64(String b64) {
        return Base64.decode(b64.trim(), Base64.DEFAULT);
    }

    public static EncResult encrypt(String token, byte[] aad, byte[] plain) throws Exception {
        byte[] key = deriveKey(token);
        byte[] nonce = randomNonce12();
        Cipher c = Cipher.getInstance("AES/GCM/NoPadding");
        c.init(Cipher.ENCRYPT_MODE, new SecretKeySpec(key, "AES"), new GCMParameterSpec(128, nonce));
        if (aad != null && aad.length > 0) c.updateAAD(aad);
        byte[] ct = c.doFinal(plain);
        return new EncResult(encodeB64(nonce), ct);
    }

    public static byte[] decrypt(String token, String nonceB64, byte[] aad, byte[] ct) throws Exception {
        byte[] key = deriveKey(token);
        byte[] nonce = decodeB64(nonceB64);
        if (nonce.length != 12) throw new SecurityException("无效 Nonce 长度");
        Cipher c = Cipher.getInstance("AES/GCM/NoPadding");
        c.init(Cipher.DECRYPT_MODE, new SecretKeySpec(key, "AES"), new GCMParameterSpec(128, nonce));
        if (aad != null && aad.length > 0) c.updateAAD(aad);
        return c.doFinal(ct);
    }

    public static byte[] chunkNonce(byte[] base12, long idx) {
        byte[] out = new byte[12];
        System.arraycopy(base12, 0, out, 0, 12);
        for (int i = 0; i < 8; i++) {
            out[4 + i] ^= (byte) ((idx >>> (56 - i * 8)) & 0xFF);
        }
        return out;
    }

    private static byte[] chunkAad(byte[] aadPrefix, long idx) {
        byte[] out = new byte[aadPrefix.length + 8];
        System.arraycopy(aadPrefix, 0, out, 0, aadPrefix.length);
        for (int i = 0; i < 8; i++) {
            out[aadPrefix.length + i] = (byte) ((idx >>> (56 - i * 8)) & 0xFF);
        }
        return out;
    }

    public static long writeEncryptedStream(
            String token,
            byte[] baseNonce,
            byte[] aadPrefix,
            InputStream in,
            OutputStream out,
            AtomicBoolean cancelFlag,
            StreamProgress progress
    ) throws Exception {
        byte[] key = deriveKey(token);
        SecretKeySpec sk = new SecretKeySpec(key, "AES");
        Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
        byte[] buf = new byte[FILE_CHUNK_SIZE];
        byte[] lenBuf = new byte[4];
        long idx = 0L;
        long total = 0L;
        int n;
        while ((n = in.read(buf)) >= 0) {
            if (n == 0) continue;
            if (cancelFlag != null && cancelFlag.get()) return -1L;
            byte[] nonce = chunkNonce(baseNonce, idx);
            cipher.init(Cipher.ENCRYPT_MODE, sk, new GCMParameterSpec(128, nonce));
            cipher.updateAAD(chunkAad(aadPrefix, idx));
            byte[] ct = cipher.doFinal(buf, 0, n);
            int len = ct.length;
            lenBuf[0] = (byte) ((len >>> 24) & 0xFF);
            lenBuf[1] = (byte) ((len >>> 16) & 0xFF);
            lenBuf[2] = (byte) ((len >>> 8) & 0xFF);
            lenBuf[3] = (byte) (len & 0xFF);
            out.write(lenBuf);
            out.write(ct);
            total += n;
            idx++;
            if (progress != null) progress.onBytes(total);
        }
        lenBuf[0] = lenBuf[1] = lenBuf[2] = lenBuf[3] = 0;
        out.write(lenBuf);
        out.flush();
        return total;
    }

    public static long readEncryptedStream(
            String token,
            byte[] baseNonce,
            byte[] aadPrefix,
            InputStream in,
            RandomAccessFile raf,
            long startOffset,
            AtomicBoolean cancelFlag,
            StreamProgress progress
    ) throws Exception {
        byte[] key = deriveKey(token);
        SecretKeySpec sk = new SecretKeySpec(key, "AES");
        Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
        DataInputStream din = new DataInputStream(in);
        if (startOffset > 0) raf.seek(startOffset);
        else raf.setLength(0L);
        long idx = 0L;
        long written = 0L;
        while (true) {
            if (cancelFlag != null && cancelFlag.get()) return -1L;
            int ctLen;
            try {
                ctLen = din.readInt();
            } catch (EOFException eof) {
                throw new Exception("加密流意外中断");
            }
            if (ctLen == 0) break;
            if (ctLen < 0 || ctLen > FILE_CHUNK_SIZE + 64) {
                throw new Exception("加密分块长度异常：" + ctLen);
            }
            byte[] ct = new byte[ctLen];
            din.readFully(ct);
            byte[] nonce = chunkNonce(baseNonce, idx);
            cipher.init(Cipher.DECRYPT_MODE, sk, new GCMParameterSpec(128, nonce));
            cipher.updateAAD(chunkAad(aadPrefix, idx));
            byte[] plain = cipher.doFinal(ct);
            raf.write(plain);
            written += plain.length;
            idx++;
            if (progress != null) progress.onBytes(startOffset + written);
        }
        return written;
    }
}
