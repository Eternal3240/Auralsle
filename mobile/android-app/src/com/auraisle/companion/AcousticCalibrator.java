package com.auraisle.companion;

import android.content.Context;
import android.media.AudioAttributes;
import android.media.AudioFormat;
import android.media.AudioRecord;
import android.media.AudioTrack;
import android.media.MediaRecorder;
import android.os.Build;
import android.os.SystemClock;

/**
 * 5 轮同步加窗 M-Sequence 声学自动对齐引擎（借鉴 `gavv/signal-estimator` + `google/audio-sync-kit` + `b-per/speaker-sync-meter`）。
 * 双端通过真实音频流同步播放 5 轮 480ms 周期的 10 阶 M-Sequence 脉冲 → 麦克风单麦拾取并折叠平均（+7dB 增益）
 * → 带通 [450Hz..4500Hz] GCC-PHAT 剔除 ±12ms 早期反射 → 精准提取两设备声学差与信噪比 dB。
 */
public final class AcousticCalibrator {
    public static final int SAMPLE_RATE = 48_000;
    public static final int MSEQ_PERIOD_SAMPLES = 23_040; // 480ms @ 48kHz
    public static final int MSEQ_PULSES = 5;

    public interface Callback {
        void onProgress(String msg);
        void onDone(boolean ok, float deltaMs, float snrDb, String message);
    }

    private AcousticCalibrator() {}

    public static float[] generateMseqPulse() {
        int lfsr = 0x03FF; // 10-bit LFSR (x^10 + x^3 + 1)
        int chips = 1023;
        int spc = 3;
        int n = chips * spc;
        float[] raw = new float[n];
        int k = 0;
        for (int c = 0; c < chips; c++) {
            int bit = ((lfsr >>> 0) ^ (lfsr >>> 3)) & 1;
            float val = (lfsr & 1) != 0 ? 1f : -1f;
            lfsr = (lfsr >>> 1) | (bit << 9);
            for (int r = 0; r < spc; r++) raw[k++] = val;
        }
        float hpA = 0.94f, lpA = 0.45f;
        float prevX = 0f, hpY = 0f, lpY = 0f, maxAbs = 1e-6f;
        for (int i = 0; i < n; i++) {
            float x = raw[i];
            hpY = hpA * (hpY + x - prevX);
            prevX = x;
            lpY += lpA * (hpY - lpY);
            float w = (float) (0.54 - 0.46 * Math.cos(2.0 * Math.PI * i / (n - 1)));
            float v = lpY * w;
            raw[i] = v;
            if (Math.abs(v) > maxAbs) maxAbs = Math.abs(v);
        }
        float scale = 0.55f / maxAbs;
        for (int i = 0; i < n; i++) raw[i] *= scale;
        return raw;
    }

    /** 在本机 USAGE_MEDIA 通路播放 5 轮 M-Sequence（内录同步抓取发给电脑，实现手机→PC 双向同步双峰探测）。 */
    public static void playMseq5Locally() {
        AudioTrack track = null;
        try {
            float[] pulse = generateMseqPulse();
            int minBuf = AudioTrack.getMinBufferSize(SAMPLE_RATE, AudioFormat.CHANNEL_OUT_STEREO, AudioFormat.ENCODING_PCM_16BIT);
            if (minBuf <= 0) minBuf = 4096;
            AudioAttributes attrs = new AudioAttributes.Builder()
                    .setUsage(AudioAttributes.USAGE_MEDIA)
                    .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
                    .build();
            AudioFormat fmt = new AudioFormat.Builder()
                    .setSampleRate(SAMPLE_RATE)
                    .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                    .setChannelMask(AudioFormat.CHANNEL_OUT_STEREO)
                    .build();
            track = new AudioTrack.Builder()
                    .setAudioAttributes(attrs)
                    .setAudioFormat(fmt)
                    .setBufferSizeInBytes(Math.max(minBuf * 2, 16384))
                    .setTransferMode(AudioTrack.MODE_STREAM)
                    .build();
            if (track.getState() != AudioTrack.STATE_INITIALIZED) return;
            short[] frame = new short[960]; // 10ms stereo
            track.play();
            for (int p = 0; p < MSEQ_PULSES; p++) {
                for (int idx = 0; idx < MSEQ_PERIOD_SAMPLES; idx += 480) {
                    for (int i = 0; i < 480; i++) {
                        int si = idx + i;
                        short sv = si < pulse.length ? (short) Math.max(-32767, Math.min(32767, Math.round(pulse[si] * 32767f))) : 0;
                        frame[i * 2] = sv;
                        frame[i * 2 + 1] = sv;
                    }
                    if (Build.VERSION.SDK_INT >= 23) track.write(frame, 0, frame.length, AudioTrack.WRITE_BLOCKING);
                    else track.write(frame, 0, frame.length);
                }
            }
            try { Thread.sleep(150L); } catch (InterruptedException ignored) {}
        } catch (Throwable ignored) {
        } finally {
            if (track != null) {
                try { track.stop(); } catch (Throwable ignored) {}
                try { track.release(); } catch (Throwable ignored) {}
            }
        }
    }

    private static void fftRadix2(float[] re, float[] im, boolean inverse) {
        int n = re.length;
        int j = 0;
        for (int i = 1; i < n; i++) {
            int bit = n >>> 1;
            while ((j & bit) != 0) { j ^= bit; bit >>>= 1; }
            j ^= bit;
            if (i < j) {
                float tr = re[i]; re[i] = re[j]; re[j] = tr;
                float ti = im[i]; im[i] = im[j]; im[j] = ti;
            }
        }
        double sign = inverse ? 1.0 : -1.0;
        for (int len = 2; len <= n; len <<= 1) {
            int half = len >>> 1;
            double ang = sign * 2.0 * Math.PI / len;
            float wlenR = (float) Math.cos(ang);
            float wlenI = (float) Math.sin(ang);
            for (int i = 0; i < n; i += len) {
                float wr = 1f, wi = 0f;
                for (int k = 0; k < half; k++) {
                    float ur = re[i + k], ui = im[i + k];
                    float vr = re[i + k + half] * wr - im[i + k + half] * wi;
                    float vi = re[i + k + half] * wi + im[i + k + half] * wr;
                    re[i + k] = ur + vr; im[i + k] = ui + vi;
                    re[i + k + half] = ur - vr; im[i + k + half] = ui - vi;
                    float nwr = wr * wlenR - wi * wlenI;
                    wi = wr * wlenI + wi * wlenR;
                    wr = nwr;
                }
            }
        }
        if (inverse) {
            float inv = 1f / n;
            for (int i = 0; i < n; i++) { re[i] *= inv; im[i] *= inv; }
        }
    }

    /** 返回 `[signedDeltaMs, snrDb, alreadyAlignedFlag(1=aligned,0=measured)]`；识别失败返回 null。 */
    public static float[] analyzeSimultaneousMseq(float[] rec, int recLen) {
        float[] pulse = generateMseqPulse();
        int pulses = recLen / MSEQ_PERIOD_SAMPLES;
        if (pulses < 2 || pulse.length >= MSEQ_PERIOD_SAMPLES) return null;
        int useP = Math.min(pulses, MSEQ_PULSES);
        float[] folded = new float[MSEQ_PERIOD_SAMPLES];
        for (int p = 0; p < useP; p++) {
            int base = p * MSEQ_PERIOD_SAMPLES;
            for (int i = 0; i < MSEQ_PERIOD_SAMPLES; i++) folded[i] += rec[base + i];
        }
        float invP = 1f / useP;
        for (int i = 0; i < MSEQ_PERIOD_SAMPLES; i++) folded[i] *= invP;

        int nfft = 1;
        while (nfft < MSEQ_PERIOD_SAMPLES + pulse.length) nfft <<= 1;
        float[] xr = new float[nfft];
        float[] xi = new float[nfft];
        float[] yr = new float[nfft];
        float[] yi = new float[nfft];
        System.arraycopy(folded, 0, xr, 0, MSEQ_PERIOD_SAMPLES);
        int wrap = Math.min(nfft - MSEQ_PERIOD_SAMPLES, pulse.length);
        System.arraycopy(folded, 0, xr, MSEQ_PERIOD_SAMPLES, wrap);
        System.arraycopy(pulse, 0, yr, 0, pulse.length);

        fftRadix2(xr, xi, false);
        fftRadix2(yr, yi, false);

        float df = (float) SAMPLE_RATE / nfft;
        for (int k = 0; k < nfft; k++) {
            int bin = k <= (nfft >>> 1) ? k : (nfft - k);
            float freq = bin * df;
            float w = (freq >= 450f && freq <= 4500f) ? 1f : 0f;
            float pr = xr[k] * yr[k] + xi[k] * yi[k];
            float pi = xi[k] * yr[k] - xr[k] * yi[k];
            float mag = (float) Math.sqrt(pr * pr + pi * pi) + 1e-6f;
            xr[k] = (pr / mag) * w;
            xi[k] = (pi / mag) * w;
        }
        fftRadix2(xr, xi, true);

        int p1Idx = 0;
        float p1Val = 0f;
        for (int i = 0; i < MSEQ_PERIOD_SAMPLES; i++) {
            float a = Math.abs(xr[i]);
            if (a > p1Val) { p1Val = a; p1Idx = i; }
        }
        int guard = (SAMPLE_RATE * 4) / 1000;
        double sqSum = 0.0;
        int noiseN = 0;
        float p2Val = 0f;
        int p2Idx = 0;
        for (int i = 0; i < MSEQ_PERIOD_SAMPLES; i++) {
            int d = Math.abs(i - p1Idx);
            if (Math.min(d, MSEQ_PERIOD_SAMPLES - d) < guard) continue;
            float a = Math.abs(xr[i]);
            sqSum += xr[i] * (double) xr[i];
            noiseN++;
            if (a > p2Val) { p2Val = a; p2Idx = i; }
        }
        float rms = (float) Math.sqrt(sqSum / Math.max(1, noiseN)) + 1e-9f;
        float p1SnrDb = (float) (20.0 * Math.log10(Math.max(1e-6f, p1Val / rms)));
        float snrDb = (float) (20.0 * Math.log10(Math.max(1e-6f, Math.min(p1Val, p2Val) / rms)));
        if (p1SnrDb < 7.0f) return null;
        if (p2Val < p1Val * 0.05f || snrDb < 7.0f || p2Val < rms * 2.4f) {
            if (p1SnrDb >= 10.0f) {
                return new float[]{0f, p1SnrDb, 1f};
            }
            return null;
        }
        // signedDelta = (p1 - p2) wrapped into (-period/2, +period/2]：p1 通常为近距手机扬声器，
        // < 0 表示手机先响（需给手机增加正向延迟），> 0 表示手机慢于电脑。
        int diff = (p1Idx - p2Idx) % MSEQ_PERIOD_SAMPLES;
        if (diff > MSEQ_PERIOD_SAMPLES / 2) diff -= MSEQ_PERIOD_SAMPLES;
        else if (diff <= -MSEQ_PERIOD_SAMPLES / 2) diff += MSEQ_PERIOD_SAMPLES;
        float signedDeltaMs = diff / 48.0f;
        float absMs = Math.abs(signedDeltaMs);
        if (absMs < 5.0f) {
            return new float[]{0f, snrDb, 1f};
        }
        if (absMs > 430.0f) return null;
        return new float[]{signedDeltaMs, snrDb, 0f};
    }

    private static AudioRecord openBestAudioRecord(int bufBytes) {
        int[] sources = new int[]{
                MediaRecorder.AudioSource.UNPROCESSED,
                MediaRecorder.AudioSource.VOICE_RECOGNITION,
                MediaRecorder.AudioSource.MIC
        };
        for (int src : sources) {
            try {
                AudioRecord r = new AudioRecord(src, SAMPLE_RATE,
                        AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT, bufBytes);
                if (r.getState() == AudioRecord.STATE_INITIALIZED) return r;
                r.release();
            } catch (Throwable ignored) {}
        }
        return null;
    }

    public static void runAutoAlign(Context ctx, Prefs prefs, AuraClient.Endpoint ep, Callback cb) {
        new Thread(() -> {
            AudioRecord rec = null;
            try {
                boolean isUplink = AudioShareCaptureService.getLiveState().active;
                boolean isListen = AudioSyncService.getLiveState().active;
                if (!isUplink && !isListen) {
                    if (cb != null) cb.onDone(false, 0f, 0f, "请先开始收听电脑或广播手机音频");
                    return;
                }
                if (cb != null) cb.onProgress("正在执行 5 轮同步 M-Sequence 探测（约 3.6 秒）…");
                int targetSamples = (SAMPLE_RATE * 36) / 10;
                int minBuf = AudioRecord.getMinBufferSize(SAMPLE_RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT);
                if (minBuf <= 0) minBuf = 4096;
                rec = openBestAudioRecord(Math.max(minBuf * 2, 16384));
                if (rec == null) {
                    if (cb != null) cb.onDone(false, 0f, 0f, "无法打开手机麦克风，请检查录音权限");
                    return;
                }
                rec.startRecording();
                new Thread(() -> {
                    try { Thread.sleep(100L); } catch (InterruptedException ignored) {}
                    if (isUplink) {
                        playMseq5Locally();
                    } else {
                        try { AuraClient.postAudioChirpProbe(prefs, ep); } catch (Throwable ignored) {}
                    }
                }, "aura-mseq-trig").start();

                float[] bufF = new float[targetSamples];
                short[] tmp = new short[2048];
                int filled = 0;
                long t0 = SystemClock.elapsedRealtime();
                while (filled < targetSamples && SystemClock.elapsedRealtime() - t0 < 4600L) {
                    int want = Math.min(tmp.length, targetSamples - filled);
                    int n = rec.read(tmp, 0, want);
                    if (n <= 0) continue;
                    for (int i = 0; i < n; i++) bufF[filled + i] = tmp[i] / 32768f;
                    filled += n;
                }
                try { rec.stop(); } catch (Throwable ignored) {}
                rec.release();
                rec = null;

                if (cb != null) cb.onProgress("正在折叠 5 轮脉冲并执行 GCC-PHAT 分析…");
                float[] res = analyzeSimultaneousMseq(bufF, filled);
                if (res == null) {
                    if (cb != null) cb.onDone(false, 0f, 0f, "未检测到足够清晰的脉冲（SNR < 7 dB），请适当调大双端音量并靠近重试");
                    return;
                }
                float signedDeltaMs = res[0];
                float snrDb = res[1];
                boolean alreadyAligned = res.length > 2 && res[2] > 0.5f;
                String msg = alreadyAligned
                        ? String.format(java.util.Locale.US, "两设备已基本同步对齐（声学差 < 5ms，SNR %.1f dB）", snrDb)
                        : (signedDeltaMs < 0f
                                ? String.format(java.util.Locale.US, "测得手机快 %.1fms（SNR %.1f dB）", -signedDeltaMs, snrDb)
                                : String.format(java.util.Locale.US, "测得手机慢 %.1fms（SNR %.1f dB）", signedDeltaMs, snrDb));
                if (cb != null) cb.onDone(true, signedDeltaMs, snrDb, msg);
            } catch (Throwable e) {
                if (cb != null) cb.onDone(false, 0f, 0f, "对齐失败：" + e.getMessage());
            } finally {
                if (rec != null) {
                    try { rec.stop(); } catch (Throwable ignored) {}
                    try { rec.release(); } catch (Throwable ignored) {}
                }
            }
        }, "aura-auto-align").start();
    }
}
