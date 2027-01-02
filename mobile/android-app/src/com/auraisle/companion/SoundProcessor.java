package com.auraisle.companion;

/**
 * 零分配立体声声场角色与 5 段 RBJ 双二阶均衡器（48kHz，double 直接 II 转置型 + 真左右隔离 + 级联 24dB/oct 165Hz 低音炮 + 相干 RBJ 人声凹陷 K歌 + 软膝限幅，与 PC `SoundProcessorF32` 完全对齐）。
 */
public final class SoundProcessor {
    public static final int ROLE_STEREO = 0;
    public static final int ROLE_LEFT_ONLY = 1;
    public static final int ROLE_RIGHT_ONLY = 2;
    public static final int ROLE_MONO_MIX = 3;
    public static final int ROLE_SUBWOOFER = 4;
    public static final int ROLE_KARAOKE = 5;
    public static final int ROLE_MAX = ROLE_KARAOKE;

    public static final int EQ_FLAT = 0;
    public static final int EQ_BASS = 1;
    public static final int EQ_VOCAL = 2;
    public static final int EQ_BRIGHT = 3;
    public static final int EQ_CINEMA = 4;
    public static final int EQ_NIGHT = 5;

    private static final double FS = 48000.0;
    private static final int SWITCH_FADE_SAMPLES = 240;

    public static String roleLabel(int role) {
        switch (role) {
            case ROLE_LEFT_ONLY: return "左声道";
            case ROLE_RIGHT_ONLY: return "右声道";
            case ROLE_MONO_MIX: return "合声";
            case ROLE_SUBWOOFER: return "低音炮";
            case ROLE_KARAOKE: return "K歌伴奏";
            default: return "立体声";
        }
    }

    public static String eqLabel(int eq) {
        switch (eq) {
            case EQ_BASS: return "低音";
            case EQ_VOCAL: return "人声";
            case EQ_BRIGHT: return "通透";
            case EQ_CINEMA: return "影院";
            case EQ_NIGHT: return "夜间";
            default: return "原声";
        }
    }

    private static float[] eqGains(int preset) {
        switch (preset) {
            case EQ_BASS: return new float[]{4.5f, 2.0f, 0.0f, -0.5f, 0.5f};
            case EQ_VOCAL: return new float[]{0.0f, -0.5f, 0.8f, 1.5f, 1.2f};
            case EQ_BRIGHT: return new float[]{0.5f, 0.0f, 0.0f, 1.5f, 3.0f};
            case EQ_CINEMA: return new float[]{3.5f, 1.5f, -0.5f, 1.0f, 2.0f};
            case EQ_NIGHT: return new float[]{-4.0f, -1.0f, 1.5f, -0.5f, -2.5f};
            default: return new float[]{0f, 0f, 0f, 0f, 0f};
        }
    }

    private static float eqPreampLinear(int preset) {
        switch (preset) {
            case EQ_BASS: return 0.668f;   // -3.5 dB
            case EQ_VOCAL: return 0.891f;  // -1.0 dB
            case EQ_BRIGHT: return 0.750f; // -2.5 dB
            case EQ_CINEMA: return 0.708f; // -3.0 dB
            case EQ_NIGHT: return 0.891f;  // -1.0 dB
            default: return 1.0f;
        }
    }

    private static float[] eqFreqs(int preset) {
        switch (preset) {
            case EQ_BASS: return new float[]{55f, 140f, 1000f, 3500f, 10000f};
            case EQ_VOCAL: return new float[]{60f, 220f, 1000f, 3000f, 10000f};
            case EQ_BRIGHT: return new float[]{60f, 220f, 1000f, 4500f, 12000f};
            case EQ_CINEMA: return new float[]{55f, 180f, 900f, 3500f, 11000f};
            case EQ_NIGHT: return new float[]{60f, 200f, 1000f, 3500f, 10000f};
            default: return new float[]{60f, 230f, 910f, 3600f, 12000f};
        }
    }

    private static float softLimit(float x) {
        if (!Float.isFinite(x)) return 0f;
        float a = Math.abs(x);
        if (a <= 0.95f) return x;
        float over = (a - 0.95f) / 0.045f;
        float shaped = Math.min(0.995f, 0.95f + 0.045f * (over / (1f + over)));
        return x >= 0f ? shaped : -shaped;
    }

    private static final class Biquad {
        double b0 = 1.0, b1 = 0.0, b2 = 0.0, a1 = 0.0, a2 = 0.0;
        double z1l, z2l, z1r, z2r;

        void reset() {
            z1l = z2l = z1r = z2r = 0.0;
        }

        boolean isBypass() {
            return Math.abs(b0 - 1.0) < 1e-9 && Math.abs(b1) < 1e-9 && Math.abs(b2) < 1e-9;
        }

        void setBypass() {
            b0 = 1.0; b1 = b2 = a1 = a2 = 0.0;
            reset();
        }

        void setPeaking(double freq, double q, double gainDb) {
            if (Math.abs(gainDb) < 0.05) { setBypass(); return; }
            double a = Math.pow(10.0, gainDb / 40.0);
            double w0 = 2.0 * Math.PI * freq / FS;
            double cosw = Math.cos(w0);
            double alpha = Math.sin(w0) / (2.0 * Math.max(0.2, q));
            double a0 = 1.0 + alpha / a;
            b0 = (1.0 + alpha * a) / a0;
            b1 = (-2.0 * cosw) / a0;
            b2 = (1.0 - alpha * a) / a0;
            a1 = (-2.0 * cosw) / a0;
            a2 = (1.0 - alpha / a) / a0;
        }

        void setLowShelf(double freq, double gainDb) {
            if (Math.abs(gainDb) < 0.05) { setBypass(); return; }
            double a = Math.pow(10.0, gainDb / 40.0);
            double w0 = 2.0 * Math.PI * freq / FS;
            double cosw = Math.cos(w0);
            double alpha = Math.sin(w0) / 2.0 * Math.sqrt(2.0);
            double sa = 2.0 * Math.sqrt(a) * alpha;
            double a0 = (a + 1.0) + (a - 1.0) * cosw + sa;
            b0 = (a * ((a + 1.0) - (a - 1.0) * cosw + sa)) / a0;
            b1 = (2.0 * a * ((a - 1.0) - (a + 1.0) * cosw)) / a0;
            b2 = (a * ((a + 1.0) - (a - 1.0) * cosw - sa)) / a0;
            a1 = (-2.0 * ((a - 1.0) + (a + 1.0) * cosw)) / a0;
            a2 = ((a + 1.0) + (a - 1.0) * cosw - sa) / a0;
        }

        void setHighShelf(double freq, double gainDb) {
            if (Math.abs(gainDb) < 0.05) { setBypass(); return; }
            double a = Math.pow(10.0, gainDb / 40.0);
            double w0 = 2.0 * Math.PI * freq / FS;
            double cosw = Math.cos(w0);
            double alpha = Math.sin(w0) / 2.0 * Math.sqrt(2.0);
            double sa = 2.0 * Math.sqrt(a) * alpha;
            double a0 = (a + 1.0) - (a - 1.0) * cosw + sa;
            b0 = (a * ((a + 1.0) + (a - 1.0) * cosw + sa)) / a0;
            b1 = (-2.0 * a * ((a - 1.0) + (a + 1.0) * cosw)) / a0;
            b2 = (a * ((a + 1.0) + (a - 1.0) * cosw - sa)) / a0;
            a1 = (2.0 * ((a - 1.0) - (a + 1.0) * cosw)) / a0;
            a2 = ((a + 1.0) - (a - 1.0) * cosw - sa) / a0;
        }

        void setLowPass(double freq, double q) {
            double w0 = 2.0 * Math.PI * freq / FS;
            double cosw = Math.cos(w0);
            double alpha = Math.sin(w0) / (2.0 * Math.max(0.2, q));
            double a0 = 1.0 + alpha;
            b0 = ((1.0 - cosw) * 0.5) / a0;
            b1 = (1.0 - cosw) / a0;
            b2 = ((1.0 - cosw) * 0.5) / a0;
            a1 = (-2.0 * cosw) / a0;
            a2 = (1.0 - alpha) / a0;
            reset();
        }

        double processMono(double x) {
            double y = b0 * x + z1l;
            z1l = b1 * x - a1 * y + z2l;
            z2l = b2 * x - a2 * y;
            if (!Double.isFinite(y)) { reset(); return 0.0; }
            return y;
        }

        void process(float[] samples, int frames) {
            if (isBypass()) return;
            for (int i = 0; i < frames; i++) {
                int li = i * 2;
                int ri = li + 1;
                double xl = samples[li];
                double yl = b0 * xl + z1l;
                z1l = b1 * xl - a1 * yl + z2l;
                z2l = b2 * xl - a2 * yl;

                double xr = samples[ri];
                double yr = b0 * xr + z1r;
                z1r = b1 * xr - a1 * yr + z2r;
                z2r = b2 * xr - a2 * yr;

                if (!Double.isFinite(yl) || !Double.isFinite(yr)) {
                    reset();
                    samples[li] = 0f;
                    samples[ri] = 0f;
                } else {
                    samples[li] = (float) yl;
                    samples[ri] = (float) yr;
                }
            }
        }
    }

    private int curRole = ROLE_STEREO;
    private int curEq = EQ_FLAT;
    private int switchFadeRem = 0;
    private final Biquad[] bands = {new Biquad(), new Biquad(), new Biquad(), new Biquad(), new Biquad()};
    private final Biquad subLpf1 = new Biquad();
    private final Biquad subLpf2 = new Biquad();
    private final Biquad karaokeCut = new Biquad();

    public SoundProcessor() {
        subLpf1.setLowPass(165.0, 0.7071);
        subLpf2.setLowPass(165.0, 0.7071);
        karaokeCut.setPeaking(1100.0, 0.55, -18.0);
    }

    private void applyEqPreset(int preset) {
        int p = Math.max(EQ_FLAT, Math.min(EQ_NIGHT, preset));
        if (p == curEq) return;
        curEq = p;
        float[] g = eqGains(p);
        float[] f = eqFreqs(p);
        for (Biquad b : bands) b.reset();
        bands[0].setLowShelf(f[0], g[0]);
        bands[1].setPeaking(f[1], 1.0, g[1]);
        bands[2].setPeaking(f[2], 1.0, g[2]);
        bands[3].setPeaking(f[3], 1.0, g[3]);
        bands[4].setHighShelf(f[4], g[4]);
        switchFadeRem = SWITCH_FADE_SAMPLES;
    }

    public void processStereoFrame(float[] samples, int role, int eqPreset) {
        int prevRole = curRole;
        int prevEq = curEq;
        int r = Math.max(ROLE_STEREO, Math.min(ROLE_MAX, role));
        if (r != curRole) {
            if (r == ROLE_SUBWOOFER) {
                subLpf1.setLowPass(165.0, 0.7071);
                subLpf2.setLowPass(165.0, 0.7071);
            } else if (r == ROLE_KARAOKE) {
                karaokeCut.setPeaking(1100.0, 0.55, -18.0);
            }
            curRole = r;
            switchFadeRem = SWITCH_FADE_SAMPLES;
        }
        applyEqPreset(eqPreset);
        int frames = samples.length / 2;
        if (curRole == ROLE_STEREO && curEq == EQ_FLAT) {
            if (prevRole != ROLE_STEREO || prevEq != EQ_FLAT) switchFadeRem = SWITCH_FADE_SAMPLES;
            if (switchFadeRem > 0) {
                for (int i = 0; i < frames && switchFadeRem > 0; i++) {
                    float ramp = (SWITCH_FADE_SAMPLES - switchFadeRem) / (float) SWITCH_FADE_SAMPLES;
                    float g = 0.25f + 0.75f * ramp;
                    samples[i * 2] *= g;
                    samples[i * 2 + 1] *= g;
                    switchFadeRem--;
                }
            }
            return;
        }
        if (curEq != EQ_FLAT) {
            float preamp = eqPreampLinear(curEq);
            for (int i = 0; i < samples.length; i++) samples[i] *= preamp;
            for (Biquad b : bands) b.process(samples, frames);
        }
        if (curRole == ROLE_LEFT_ONLY) {
            for (int i = 0; i < frames; i++) samples[i * 2 + 1] = 0f;
        } else if (curRole == ROLE_RIGHT_ONLY) {
            for (int i = 0; i < frames; i++) samples[i * 2] = 0f;
        } else if (curRole == ROLE_MONO_MIX) {
            for (int i = 0; i < frames; i++) {
                float m = (samples[i * 2] + samples[i * 2 + 1]) * 0.5f;
                samples[i * 2] = m;
                samples[i * 2 + 1] = m;
            }
        } else if (curRole == ROLE_SUBWOOFER) {
            for (int i = 0; i < frames; i++) {
                double m = (samples[i * 2] + samples[i * 2 + 1]) * 0.5;
                double y1 = subLpf1.processMono(m);
                double y2 = subLpf2.processMono(y1);
                float out = (float) (y2 * 1.22);
                samples[i * 2] = out;
                samples[i * 2 + 1] = out;
            }
        } else if (curRole == ROLE_KARAOKE) {
            for (int i = 0; i < frames; i++) {
                double l = samples[i * 2];
                double rr = samples[i * 2 + 1];
                double mid = (l + rr) * 0.5;
                double side = (l - rr) * 0.5;
                double midCut = karaokeCut.processMono(mid);
                samples[i * 2] = (float) (midCut + side * 1.15);
                samples[i * 2 + 1] = (float) (midCut - side * 1.15);
            }
        }
        for (int i = 0; i < frames; i++) {
            float g = 1f;
            if (switchFadeRem > 0) {
                float ramp = (SWITCH_FADE_SAMPLES - switchFadeRem) / (float) SWITCH_FADE_SAMPLES;
                g = 0.25f + 0.75f * ramp;
                switchFadeRem--;
            }
            samples[i * 2] = softLimit(samples[i * 2] * g);
            samples[i * 2 + 1] = softLimit(samples[i * 2 + 1] * g);
        }
    }
}
