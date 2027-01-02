package com.auraisle.companion;

/**
 * 与 PC 端 `src/lan_share/audio_sync.rs` 逐位一致的 10ms IMA-ADPCM 编解码器、
 * 28 字节小端 UDP 协议头与 16 字节大端 TCP 回退帧头。
 * 音频格式：48kHz / 2ch / 16-bit LE / 10ms（480 帧 = 960 样本 = 1920B PCM / 487B ADPCM）。
 */
public final class AudioCodec {
    public static final int SAMPLE_RATE = 48_000;
    public static final int CHANNELS = 2;
    public static final int FRAME_SAMPLES = 480;
    public static final int FRAME_I16_COUNT = FRAME_SAMPLES * CHANNELS; // 960
    public static final int PCM_FRAME_BYTES = FRAME_I16_COUNT * 2; // 1920
    public static final int PCM_F32_FRAME_BYTES = FRAME_I16_COUNT * 4; // 3840
    public static final int ADPCM_FRAME_BYTES = 8 + (FRAME_SAMPLES - 1); // 487
    public static final int HEADER_BYTES = 16;

    public static final int UDP_MAGIC = 0x414D;
    public static final int UDP_VER = 1;
    public static final int UDP_HEADER_BYTES = 28;

    public static final int PTYPE_AUDIO = 1;
    public static final int PTYPE_HELLO = 2;
    public static final int PTYPE_STATS = 3;
    public static final int PTYPE_PING = 4;
    public static final int PTYPE_PONG = 5;
    public static final int PTYPE_BYE = 6;
    public static final int PTYPE_UPLINK_AUDIO = 7;
    public static final int PTYPE_CTRL = 8;
    public static final int PTYPE_FEC = 9;
    public static final int FEC_GROUP_K = 4;

    public static final int CODEC_PCM = 0;
    public static final int CODEC_ADPCM = 1;
    public static final int CODEC_PCM_F32 = 2;

    public static String normalizeCodecName(String c) {
        if (c == null) return "pcm";
        String low = c.trim().toLowerCase(java.util.Locale.US);
        if ("adpcm".equals(low)) return "adpcm";
        if ("pcm_f32".equals(low) || "f32".equals(low)) return "pcm_f32";
        return "pcm";
    }

    public static int codecIdFromName(String c) {
        String n = normalizeCodecName(c);
        if ("adpcm".equals(n)) return CODEC_ADPCM;
        if ("pcm".equals(n)) return CODEC_PCM;
        return CODEC_PCM_F32;
    }

    public static final int FLAG_SILENT = 0x01;
    public static final int FLAG_UPLINK = 0x02;
    public static final int FLAG_ENCRYPTED = 0x04;

    private static final int[] STEP_TABLE = {
            7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66,
            73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449,
            494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272,
            2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630, 9493,
            10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794, 32767
    };

    private static final int[] INDEX_TABLE = {-1, -1, -1, -1, 2, 4, 6, 8, -1, -1, -1, -1, 2, 4, 6, 8};

    public static final class FrameHeader {
        public int seq;
        public long captureUs;
        public int codec;
        public int flags;
        public int syncDelayMs;
    }

    public static final class UdpHeader {
        public int ptype;
        public int flags;
        public int codec;
        public int targetMs;
        public int seq;
        public long sessionId;
        public int originId;
        public int payloadLen;
    }

    private AudioCodec() {}

    public static byte[] packPingPayload(long t0Us, int clientBufMs, int flags) {
        byte[] b = new byte[16];
        for (int i = 0; i < 8; i++) b[i] = (byte) ((t0Us >>> (i * 8)) & 0xFF);
        for (int i = 0; i < 4; i++) b[8 + i] = (byte) ((clientBufMs >>> (i * 8)) & 0xFF);
        for (int i = 0; i < 4; i++) b[12 + i] = (byte) ((flags >>> (i * 8)) & 0xFF);
        return b;
    }

    public static final class PongPayload {
        public final long echoT0Us;
        public final long t1HostUs;
        public final int hostSeq;
        public final int groupTargetMs;
        public final long hostSeqTsUs;

        PongPayload(long echoT0Us, long t1HostUs, int hostSeq, int groupTargetMs, long hostSeqTsUs) {
            this.echoT0Us = echoT0Us;
            this.t1HostUs = t1HostUs;
            this.hostSeq = hostSeq;
            this.groupTargetMs = groupTargetMs;
            this.hostSeqTsUs = hostSeqTsUs;
        }
    }

    public static PongPayload unpackPongPayload(byte[] raw, int off, int len) {
        if (raw == null || len < 32 || off + 32 > raw.length) return null;
        long echoT0 = 0L, t1Host = 0L, seqTs = 0L;
        for (int i = 0; i < 8; i++) echoT0 |= ((long) (raw[off + i] & 0xFF)) << (i * 8);
        for (int i = 0; i < 8; i++) t1Host |= ((long) (raw[off + 8 + i] & 0xFF)) << (i * 8);
        int hseq = (raw[off + 16] & 0xFF)
                | ((raw[off + 17] & 0xFF) << 8)
                | ((raw[off + 18] & 0xFF) << 16)
                | ((raw[off + 19] & 0xFF) << 24);
        int grpMs = (raw[off + 20] & 0xFF) | ((raw[off + 21] & 0xFF) << 8);
        for (int i = 0; i < 8; i++) seqTs |= ((long) (raw[off + 24 + i] & 0xFF)) << (i * 8);
        return new PongPayload(echoT0, t1Host, hseq, grpMs, seqTs);
    }

    public static void writeUdpNonce(int seq, long sessionId, byte[] out12) {
        out12[0] = (byte) (seq & 0xFF);
        out12[1] = (byte) ((seq >>> 8) & 0xFF);
        out12[2] = (byte) ((seq >>> 16) & 0xFF);
        out12[3] = (byte) ((seq >>> 24) & 0xFF);
        out12[4] = (byte) (sessionId & 0xFF);
        out12[5] = (byte) ((sessionId >>> 8) & 0xFF);
        out12[6] = (byte) ((sessionId >>> 16) & 0xFF);
        out12[7] = (byte) ((sessionId >>> 24) & 0xFF);
        out12[8] = (byte) ((sessionId >>> 32) & 0xFF);
        out12[9] = (byte) ((sessionId >>> 40) & 0xFF);
        out12[10] = (byte) ((sessionId >>> 48) & 0xFF);
        out12[11] = (byte) ((sessionId >>> 56) & 0xFF);
    }

    public static int packUdpHeader(int ptype, int flags, int codec, int targetMs, int seq,
                                    long sessionId, int originId, int payloadLen, byte[] out) {
        out[0] = (byte) (UDP_MAGIC & 0xFF);
        out[1] = (byte) ((UDP_MAGIC >>> 8) & 0xFF);
        out[2] = (byte) UDP_VER;
        out[3] = (byte) (ptype & 0xFF);
        out[4] = (byte) (flags & 0xFF);
        out[5] = (byte) (codec & 0xFF);
        out[6] = (byte) (targetMs & 0xFF);
        out[7] = (byte) ((targetMs >>> 8) & 0xFF);
        out[8] = (byte) (seq & 0xFF);
        out[9] = (byte) ((seq >>> 8) & 0xFF);
        out[10] = (byte) ((seq >>> 16) & 0xFF);
        out[11] = (byte) ((seq >>> 24) & 0xFF);
        for (int i = 0; i < 8; i++) {
            out[12 + i] = (byte) ((sessionId >>> (i * 8)) & 0xFF);
        }
        out[20] = (byte) (originId & 0xFF);
        out[21] = (byte) ((originId >>> 8) & 0xFF);
        out[22] = (byte) ((originId >>> 16) & 0xFF);
        out[23] = (byte) ((originId >>> 24) & 0xFF);
        out[24] = (byte) (payloadLen & 0xFF);
        out[25] = (byte) ((payloadLen >>> 8) & 0xFF);
        out[26] = 0;
        out[27] = 0;
        return UDP_HEADER_BYTES;
    }

    public static boolean unpackUdpHeader(byte[] raw, int len, UdpHeader out) {
        if (raw == null || len < UDP_HEADER_BYTES) return false;
        int magic = (raw[0] & 0xFF) | ((raw[1] & 0xFF) << 8);
        if (magic != UDP_MAGIC || (raw[2] & 0xFF) != UDP_VER) return false;
        int plen = (raw[24] & 0xFF) | ((raw[25] & 0xFF) << 8);
        if (len < UDP_HEADER_BYTES + plen) return false;
        out.ptype = raw[3] & 0xFF;
        out.flags = raw[4] & 0xFF;
        out.codec = raw[5] & 0xFF;
        out.targetMs = (raw[6] & 0xFF) | ((raw[7] & 0xFF) << 8);
        out.seq = (raw[8] & 0xFF)
                | ((raw[9] & 0xFF) << 8)
                | ((raw[10] & 0xFF) << 16)
                | ((raw[11] & 0xFF) << 24);
        long sid = 0L;
        for (int i = 0; i < 8; i++) {
            sid |= ((long) (raw[12 + i] & 0xFF)) << (i * 8);
        }
        out.sessionId = sid;
        out.originId = (raw[20] & 0xFF)
                | ((raw[21] & 0xFF) << 8)
                | ((raw[22] & 0xFF) << 16)
                | ((raw[23] & 0xFF) << 24);
        out.payloadLen = plen;
        return true;
    }

    public static boolean unpackHeader(byte[] pkt, int len, FrameHeader out) {
        if (pkt == null || len < HEADER_BYTES) return false;
        out.seq = ((pkt[0] & 0xFF) << 24)
                | ((pkt[1] & 0xFF) << 16)
                | ((pkt[2] & 0xFF) << 8)
                | (pkt[3] & 0xFF);
        out.captureUs = ((long) (pkt[4] & 0xFF) << 56)
                | ((long) (pkt[5] & 0xFF) << 48)
                | ((long) (pkt[6] & 0xFF) << 40)
                | ((long) (pkt[7] & 0xFF) << 32)
                | ((long) (pkt[8] & 0xFF) << 24)
                | ((long) (pkt[9] & 0xFF) << 16)
                | ((long) (pkt[10] & 0xFF) << 8)
                | (pkt[11] & 0xFF);
        out.codec = pkt[12] & 0xFF;
        out.flags = pkt[13] & 0xFF;
        out.syncDelayMs = ((pkt[14] & 0xFF) << 8) | (pkt[15] & 0xFF);
        return true;
    }

    public static int packFrame(int seq, long captureUs, int codec, int flags, int syncDelayMs,
                                byte[] payload, int payloadLen, byte[] out) {
        out[0] = (byte) (seq >>> 24);
        out[1] = (byte) (seq >>> 16);
        out[2] = (byte) (seq >>> 8);
        out[3] = (byte) seq;
        out[4] = (byte) (captureUs >>> 56);
        out[5] = (byte) (captureUs >>> 48);
        out[6] = (byte) (captureUs >>> 40);
        out[7] = (byte) (captureUs >>> 32);
        out[8] = (byte) (captureUs >>> 24);
        out[9] = (byte) (captureUs >>> 16);
        out[10] = (byte) (captureUs >>> 8);
        out[11] = (byte) captureUs;
        out[12] = (byte) (codec & 0xFF);
        out[13] = (byte) (flags & 0xFF);
        out[14] = (byte) ((syncDelayMs >>> 8) & 0xFF);
        out[15] = (byte) (syncDelayMs & 0xFF);
        if ((flags & FLAG_SILENT) != 0 || payload == null || payloadLen <= 0) {
            return HEADER_BYTES;
        }
        System.arraycopy(payload, 0, out, HEADER_BYTES, payloadLen);
        return HEADER_BYTES + payloadLen;
    }

    private static int clamp(int v, int lo, int hi) {
        return v < lo ? lo : (v > hi ? hi : v);
    }

    private static int estimateInitialImaIdx(short[] pcm, int ch) {
        int maxDelta = 0;
        int checkN = Math.min(FRAME_SAMPLES, 16);
        for (int i = 1; i < checkN; i++) {
            int d = Math.abs(pcm[i * 2 + ch] - pcm[(i - 1) * 2 + ch]);
            if (d > maxDelta) maxDelta = d;
        }
        int target = maxDelta / 3;
        int best = 0;
        for (int idx = 0; idx < STEP_TABLE.length; idx++) {
            best = idx;
            if (STEP_TABLE[idx] >= target) break;
        }
        return clamp(best, 0, 88);
    }

    public static void encodeStereoAdpcm(short[] pcm, byte[] out) {
        int predL = pcm[0];
        int predR = pcm[1];
        int idxL = estimateInitialImaIdx(pcm, 0);
        int idxR = estimateInitialImaIdx(pcm, 1);

        out[0] = (byte) (predL & 0xFF);
        out[1] = (byte) ((predL >> 8) & 0xFF);
        out[2] = (byte) idxL;
        out[3] = 0;
        out[4] = (byte) (predR & 0xFF);
        out[5] = (byte) ((predR >> 8) & 0xFF);
        out[6] = (byte) idxR;
        out[7] = 0;

        for (int i = 1; i < FRAME_SAMPLES; i++) {
            int sL = pcm[i * 2];
            int stepL = STEP_TABLE[idxL];
            int diffL = sL - predL;
            int nL = 0;
            if (diffL < 0) { nL = 8; diffL = -diffL; }
            int vpL = stepL >> 3;
            if (diffL >= stepL) { nL |= 4; diffL -= stepL; vpL += stepL; }
            if (diffL >= (stepL >> 1)) { nL |= 2; diffL -= stepL >> 1; vpL += stepL >> 1; }
            if (diffL >= (stepL >> 2)) { nL |= 1; vpL += stepL >> 2; }
            predL = clamp((nL & 8) != 0 ? (predL - vpL) : (predL + vpL), -32768, 32767);
            idxL = clamp(idxL + INDEX_TABLE[nL], 0, 88);

            int sR = pcm[i * 2 + 1];
            int stepR = STEP_TABLE[idxR];
            int diffR = sR - predR;
            int nR = 0;
            if (diffR < 0) { nR = 8; diffR = -diffR; }
            int vpR = stepR >> 3;
            if (diffR >= stepR) { nR |= 4; diffR -= stepR; vpR += stepR; }
            if (diffR >= (stepR >> 1)) { nR |= 2; diffR -= stepR >> 1; vpR += stepR >> 1; }
            if (diffR >= (stepR >> 2)) { nR |= 1; vpR += stepR >> 2; }
            predR = clamp((nR & 8) != 0 ? (predR - vpR) : (predR + vpR), -32768, 32767);
            idxR = clamp(idxR + INDEX_TABLE[nR], 0, 88);

            out[7 + i] = (byte) ((nL & 0x0F) | ((nR & 0x0F) << 4));
        }
    }

    public static boolean decodeStereoAdpcm(byte[] pkt, int offset, int len, short[] outPcm) {
        if (len < ADPCM_FRAME_BYTES) return false;
        int predL = (short) ((pkt[offset] & 0xFF) | ((pkt[offset + 1] & 0xFF) << 8));
        int idxL = clamp(pkt[offset + 2] & 0xFF, 0, 88);
        int predR = (short) ((pkt[offset + 4] & 0xFF) | ((pkt[offset + 5] & 0xFF) << 8));
        int idxR = clamp(pkt[offset + 6] & 0xFF, 0, 88);

        outPcm[0] = (short) predL;
        outPcm[1] = (short) predR;
        for (int i = 0; i < FRAME_SAMPLES - 1; i++) {
            int b = pkt[offset + 8 + i] & 0xFF;
            int nL = b & 0x0F;
            int nR = (b >> 4) & 0x0F;

            int stepL = STEP_TABLE[idxL];
            int vpL = stepL >> 3;
            if ((nL & 4) != 0) vpL += stepL;
            if ((nL & 2) != 0) vpL += stepL >> 1;
            if ((nL & 1) != 0) vpL += stepL >> 2;
            predL = clamp((nL & 8) != 0 ? (predL - vpL) : (predL + vpL), -32768, 32767);
            idxL = clamp(idxL + INDEX_TABLE[nL], 0, 88);

            int stepR = STEP_TABLE[idxR];
            int vpR = stepR >> 3;
            if ((nR & 4) != 0) vpR += stepR;
            if ((nR & 2) != 0) vpR += stepR >> 1;
            if ((nR & 1) != 0) vpR += stepR >> 2;
            predR = clamp((nR & 8) != 0 ? (predR - vpR) : (predR + vpR), -32768, 32767);
            idxR = clamp(idxR + INDEX_TABLE[nR], 0, 88);

            outPcm[(i + 1) * 2] = (short) predL;
            outPcm[(i + 1) * 2 + 1] = (short) predR;
        }
        return true;
    }

    public static void encodePcmLe(short[] pcm, byte[] out) {
        for (int i = 0; i < FRAME_I16_COUNT; i++) {
            int s = pcm[i];
            int bi = i * 2;
            out[bi] = (byte) (s & 0xFF);
            out[bi + 1] = (byte) ((s >>> 8) & 0xFF);
        }
    }

    public static boolean decodePcmLe(byte[] pkt, int offset, int len, short[] outPcm) {
        if (len < PCM_FRAME_BYTES) return false;
        for (int i = 0; i < FRAME_I16_COUNT; i++) {
            int bi = offset + i * 2;
            outPcm[i] = (short) ((pkt[bi] & 0xFF) | ((pkt[bi + 1] & 0xFF) << 8));
        }
        return true;
    }

    public static void encodePcmF32Le(float[] pcm, byte[] out) {
        for (int i = 0; i < FRAME_I16_COUNT; i++) {
            float f = pcm[i];
            if (Float.isNaN(f) || Float.isInfinite(f)) f = 0f;
            else if (f > 1f) f = 1f;
            else if (f < -1f) f = -1f;
            int bits = Float.floatToRawIntBits(f);
            int bi = i * 4;
            out[bi] = (byte) (bits & 0xFF);
            out[bi + 1] = (byte) ((bits >>> 8) & 0xFF);
            out[bi + 2] = (byte) ((bits >>> 16) & 0xFF);
            out[bi + 3] = (byte) ((bits >>> 24) & 0xFF);
        }
    }

    public static void encodePcm16FromFloatLe(float[] pcm, byte[] out) {
        for (int i = 0; i < FRAME_I16_COUNT; i++) {
            float f = pcm[i];
            if (Float.isNaN(f) || Float.isInfinite(f)) f = 0f;
            else if (f > 1f) f = 1f;
            else if (f < -1f) f = -1f;
            int s = clamp(Math.round(f * 32767f), -32768, 32767);
            int bi = i * 2;
            out[bi] = (byte) (s & 0xFF);
            out[bi + 1] = (byte) ((s >>> 8) & 0xFF);
        }
    }

    public static void encodeStereoAdpcmFromFloat(float[] pcm, short[] scratch, byte[] out) {
        for (int i = 0; i < FRAME_I16_COUNT; i++) {
            float f = pcm[i];
            if (Float.isNaN(f) || Float.isInfinite(f)) f = 0f;
            else if (f > 1f) f = 1f;
            else if (f < -1f) f = -1f;
            scratch[i] = (short) clamp(Math.round(f * 32767f), -32768, 32767);
        }
        encodeStereoAdpcm(scratch, out);
    }

    public static boolean decodePcmF32ToFloat(byte[] pkt, int offset, int len, float[] outFloat) {
        if (len < PCM_F32_FRAME_BYTES) return false;
        for (int i = 0; i < FRAME_I16_COUNT; i++) {
            int bi = offset + i * 4;
            int bits = (pkt[bi] & 0xFF)
                    | ((pkt[bi + 1] & 0xFF) << 8)
                    | ((pkt[bi + 2] & 0xFF) << 16)
                    | ((pkt[bi + 3] & 0xFF) << 24);
            float f = Float.intBitsToFloat(bits);
            if (Float.isNaN(f) || Float.isInfinite(f)) f = 0f;
            else if (f > 1f) f = 1f;
            else if (f < -1f) f = -1f;
            outFloat[i] = f;
        }
        return true;
    }

    public static boolean decodePcm16ToFloat(byte[] pkt, int offset, int len, float[] outFloat) {
        if (len < PCM_FRAME_BYTES) return false;
        for (int i = 0; i < FRAME_I16_COUNT; i++) {
            int bi = offset + i * 2;
            short s = (short) ((pkt[bi] & 0xFF) | ((pkt[bi + 1] & 0xFF) << 8));
            outFloat[i] = s / 32768f;
        }
        return true;
    }

    public static boolean decodeAdpcmToFloat(byte[] pkt, int offset, int len, short[] scratch, float[] outFloat) {
        if (!decodeStereoAdpcm(pkt, offset, len, scratch)) return false;
        for (int i = 0; i < FRAME_I16_COUNT; i++) {
            outFloat[i] = scratch[i] / 32768f;
        }
        return true;
    }

    public static boolean decodePcmF32Le(byte[] pkt, int offset, int len, short[] outPcm) {
        if (len < PCM_F32_FRAME_BYTES) return false;
        for (int i = 0; i < FRAME_I16_COUNT; i++) {
            int bi = offset + i * 4;
            int bits = (pkt[bi] & 0xFF)
                    | ((pkt[bi + 1] & 0xFF) << 8)
                    | ((pkt[bi + 2] & 0xFF) << 16)
                    | ((pkt[bi + 3] & 0xFF) << 24);
            float f = Float.intBitsToFloat(bits);
            if (Float.isNaN(f) || Float.isInfinite(f)) f = 0f;
            if (f > 1f) f = 1f;
            else if (f < -1f) f = -1f;
            outPcm[i] = (short) clamp(Math.round(f * 32767f), -32768, 32767);
        }
        return true;
    }
}
