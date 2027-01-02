package com.auraisle.companion;

import android.graphics.Bitmap;
import android.graphics.Color;

/**
 * 1:1 移植 PC 灵屿音乐岛（src/auralsle_music.rs）配色与极光采样引擎：
 * - 36-bin 色相直方图（过滤低饱和与过亮/过暗像素），对单色/低彩封面自动回落至柔和青薄荷盘，
 *   避免 JPEG 色度噪点被误放大成灰棕底色（如《伏线》）；
 * - 按 WCAG 4.5 对比度计算安全 accent 与 onAccent；
 * - 从四象限加权提取 4 组互补极光色（extract_salt_aurora_colors），低色差封面自动拉开冷暖层次。
 */
public final class MusicThemeExtractor {
    public static final class Palette {
        public final int background;
        public final int accent;
        public final int onAccent;
        public final int text;
        public final int muted;
        public final int[] aurora;
        public final boolean monochrome;

        public Palette(int background, int accent, int onAccent, int text, int muted, int[] aurora, boolean monochrome) {
            this.background = background;
            this.accent = accent;
            this.onAccent = onAccent;
            this.text = text;
            this.muted = muted;
            this.aurora = aurora;
            this.monochrome = monochrome;
        }
    }

    private MusicThemeExtractor() {}

    public static Palette defaultPalette() {
        int bg = Color.rgb(22, 31, 30);
        int accent = Color.rgb(152, 229, 194);
        int onAccent = Color.rgb(20, 26, 24);
        int text = Color.rgb(244, 246, 248);
        int muted = mixColor(Color.rgb(176, 184, 190), accent, 0.18f);
        int[] aurora = buildDefaultAurora(bg, accent);
        return new Palette(bg, accent, onAccent, text, muted, aurora, true);
    }

    public static Palette extract(Bitmap bmp) {
        if (bmp == null || bmp.isRecycled() || bmp.getWidth() < 2 || bmp.getHeight() < 2) {
            return defaultPalette();
        }
        Bitmap sample = null;
        try {
            sample = Bitmap.createScaledBitmap(bmp, 48, 48, true);
            int w = sample.getWidth();
            int h = sample.getHeight();
            int n = w * h;
            int[] px = new int[n];
            sample.getPixels(px, 0, w, 0, 0, w, h);

            int step = Math.max(1, n / 360);
            float[] hueBins = new float[36];
            float[] hueR = new float[36];
            float[] hueG = new float[36];
            float[] hueB = new float[36];
            float colorfulTotal = 0f;
            float sampledTotal = 0f;

            for (int i = 0; i < n; i += step) {
                int col = px[i];
                if (Color.alpha(col) < 180) continue;
                sampledTotal += 1f;
                float r = Color.red(col) / 255f;
                float g = Color.green(col) / 255f;
                float b = Color.blue(col) / 255f;
                float[] hsl = rgbToHsl(r, g, b);
                if (hsl[1] < 0.16f || hsl[2] < 0.08f || hsl[2] > 0.92f) continue;
                float weight = hsl[1] * Math.max(0.2f, 1f - Math.abs(hsl[2] - 0.5f) * 1.1f);
                int bin = Math.min(35, Math.max(0, (int) Math.floor(hsl[0] / 10f)));
                hueBins[bin] += weight;
                hueR[bin] += r * weight;
                hueG[bin] += g * weight;
                hueB[bin] += b * weight;
                colorfulTotal += 1f;
            }

            boolean mono = (sampledTotal < 8f) || (colorfulTotal / sampledTotal < 0.05f);
            int bg;
            int accent;
            int onAccent;
            int text = Color.rgb(244, 246, 248);
            int muted;

            if (mono) {
                bg = Color.rgb(22, 31, 30);
                accent = Color.rgb(152, 229, 194);
                onAccent = Color.rgb(20, 26, 24);
                muted = mixColor(Color.rgb(176, 184, 190), accent, 0.18f);
            } else {
                int bestBin = 0;
                float bestScore = 0f;
                for (int i = 0; i < 36; i++) {
                    int prev = (i + 35) % 36;
                    int next = (i + 1) % 36;
                    float score = hueBins[i] + 0.45f * (hueBins[prev] + hueBins[next]);
                    if (score > bestScore) {
                        bestScore = score;
                        bestBin = i;
                    }
                }
                float wt = Math.max(1e-4f, hueBins[bestBin]);
                int seed = Color.rgb(
                        clamp255(hueR[bestBin] / wt * 255f),
                        clamp255(hueG[bestBin] / wt * 255f),
                        clamp255(hueB[bestBin] / wt * 255f)
                );
                float[] seedHsl = rgbToHsl(Color.red(seed) / 255f, Color.green(seed) / 255f, Color.blue(seed) / 255f);
                if (seedHsl[1] < 0.09f) {
                    mono = true;
                    bg = Color.rgb(22, 31, 30);
                    accent = Color.rgb(152, 229, 194);
                    onAccent = Color.rgb(20, 26, 24);
                } else {
                    float bgS = clamp(seedHsl[1] * 0.42f, 0.18f, 0.36f);
                    bg = hslToColor(seedHsl[0], bgS, 0.13f);
                    float acS = clamp(seedHsl[1] * 0.65f, 0.32f, 0.72f);
                    float l = 0.75f;
                    accent = hslToColor(seedHsl[0], acS, l);
                    while (contrastRatio(accent, bg) < 4.5 && l < 0.94f) {
                        l += 0.03f;
                        accent = hslToColor(seedHsl[0], acS, l);
                    }
                    int darkInk = Color.rgb(20, 26, 24);
                    onAccent = contrastRatio(accent, darkInk) >= contrastRatio(accent, Color.WHITE)
                            ? darkInk : Color.WHITE;
                }
                muted = mixColor(Color.rgb(176, 184, 190), accent, 0.18f);
            }

            int[] aurora = extractAurora(px, w, h, bg, accent, mono);
            return new Palette(bg, accent, onAccent, text, muted, aurora, mono);
        } catch (Throwable ignored) {
            return defaultPalette();
        } finally {
            if (sample != null && sample != bmp && !sample.isRecycled()) {
                sample.recycle();
            }
        }
    }

    private static int[] extractAurora(int[] px, int w, int h, int bg, int accent, boolean mono) {
        int[] out = buildDefaultAurora(bg, accent);
        if (mono || w < 2 || h < 2) {
            return out;
        }
        int mx = w / 2;
        int my = h / 2;
        int[] q0 = sampleQuad(px, w, 0, mx, 0, my);
        int[] q1 = sampleQuad(px, w, mx, w, 0, my);
        int[] q2 = sampleQuad(px, w, 0, mx, my, h);
        int[] q3 = sampleQuad(px, w, mx, w, my, h);
        int[][] qs = {q0, q1, q2, q3};
        for (int i = 0; i < 4; i++) {
            if (qs[i] != null) {
                out[i] = normalizeAuroraBlob(qs[i][0], accent);
            }
        }
        float lumDiff = Math.abs(luminance(out[0]) - luminance(out[3]));
        float h0 = rgbToHsl(Color.red(out[0]) / 255f, Color.green(out[0]) / 255f, Color.blue(out[0]) / 255f)[0];
        float h1 = rgbToHsl(Color.red(out[1]) / 255f, Color.green(out[1]) / 255f, Color.blue(out[1]) / 255f)[0];
        if (Math.abs(h0 - h1) < 16f && lumDiff < 0.08f) {
            out[1] = hslToColor(h0 + 34f, 0.78f, 0.52f);
            out[2] = hslToColor(h0 - 26f, 0.68f, 0.30f);
            out[3] = hslToColor(h0 + 18f, 0.82f, 0.44f);
        }
        return out;
    }

    private static int[] buildDefaultAurora(int bg, int accent) {
        float baseH = rgbToHsl(Color.red(accent) / 255f, Color.green(accent) / 255f, Color.blue(accent) / 255f)[0];
        return new int[]{
                normalizeAuroraBlob(accent, accent),
                normalizeAuroraBlob(hslToColor(baseH + 46f, 0.72f, 0.42f), accent),
                normalizeAuroraBlob(mixColor(bg, accent, 0.56f), accent),
                normalizeAuroraBlob(hslToColor(baseH - 48f, 0.68f, 0.36f), accent)
        };
    }

    private static int[] sampleQuad(int[] px, int w, int x0, int x1, int y0, int y1) {
        int stepX = Math.max(1, (x1 - x0) / 10);
        int stepY = Math.max(1, (y1 - y0) / 10);
        float sr = 0f, sg = 0f, sb = 0f, sw = 0f;
        float bestSat = 0f;
        int bestCol = 0;
        boolean hasBest = false;
        for (int y = y0; y < y1; y += stepY) {
            int row = y * w;
            for (int x = x0; x < x1; x += stepX) {
                int c = px[row + x];
                if (Color.alpha(c) < 160) continue;
                float r = Color.red(c) / 255f;
                float g = Color.green(c) / 255f;
                float b = Color.blue(c) / 255f;
                float[] hsl = rgbToHsl(r, g, b);
                float wt = 0.25f + hsl[1] * Math.max(0.15f, 1f - Math.abs(hsl[2] - 0.5f) * 1.1f);
                sr += r * wt;
                sg += g * wt;
                sb += b * wt;
                sw += wt;
                if (hsl[1] > bestSat && hsl[2] >= 0.14f && hsl[2] <= 0.86f) {
                    bestSat = hsl[1];
                    bestCol = c;
                    hasBest = true;
                }
            }
        }
        if (sw <= 1e-4f) return null;
        int avg = Color.rgb(clamp255(sr / sw * 255f), clamp255(sg / sw * 255f), clamp255(sb / sw * 255f));
        return new int[]{(hasBest && bestSat > 0.22f) ? mixColor(avg, bestCol, 0.55f) : avg};
    }

    private static int normalizeAuroraBlob(int col, int accentFallback) {
        float[] hsl = rgbToHsl(Color.red(col) / 255f, Color.green(col) / 255f, Color.blue(col) / 255f);
        if (hsl[1] < 0.08f) {
            float[] ahsl = rgbToHsl(Color.red(accentFallback) / 255f, Color.green(accentFallback) / 255f, Color.blue(accentFallback) / 255f);
            return hslToColor(ahsl[0], 0.52f, clamp(hsl[2] * 0.42f + 0.24f, 0.24f, 0.44f));
        }
        return hslToColor(hsl[0], clamp(hsl[1] * 1.18f, 0.46f, 0.90f), clamp(hsl[2], 0.28f, 0.56f));
    }

    public static int mixColor(int a, int b, float t) {
        float k = clamp(t, 0f, 1f);
        return Color.rgb(
                Math.round(Color.red(a) + (Color.red(b) - Color.red(a)) * k),
                Math.round(Color.green(a) + (Color.green(b) - Color.green(a)) * k),
                Math.round(Color.blue(a) + (Color.blue(b) - Color.blue(a)) * k)
        );
    }

    public static int withAlpha(int col, float alpha) {
        return Color.argb(clamp255(alpha * 255f), Color.red(col), Color.green(col), Color.blue(col));
    }

    public static float luminance(int col) {
        double r = lin(Color.red(col) / 255.0);
        double g = lin(Color.green(col) / 255.0);
        double b = lin(Color.blue(col) / 255.0);
        return (float) (0.2126 * r + 0.7152 * g + 0.0722 * b);
    }

    public static double contrastRatio(int a, int b) {
        double la = luminance(a);
        double lb = luminance(b);
        double hi = Math.max(la, lb);
        double lo = Math.min(la, lb);
        return (hi + 0.05) / (lo + 0.05);
    }

    private static double lin(double c) {
        return c <= 0.03928 ? (c / 12.92) : Math.pow((c + 0.055) / 1.055, 2.4);
    }

    private static float[] rgbToHsl(float r, float g, float b) {
        float max = Math.max(r, Math.max(g, b));
        float min = Math.min(r, Math.min(g, b));
        float l = (max + min) * 0.5f;
        if (Math.abs(max - min) < 1e-5f) return new float[]{0f, 0f, l};
        float d = max - min;
        float s = l > 0.5f ? d / (2f - max - min) : d / (max + min);
        float h;
        if (Math.abs(max - r) < 1e-5f) {
            h = (g - b) / d + (g < b ? 6f : 0f);
        } else if (Math.abs(max - g) < 1e-5f) {
            h = (b - r) / d + 2f;
        } else {
            h = (r - g) / d + 4f;
        }
        return new float[]{(h / 6f) * 360f, s, l};
    }

    private static int hslToColor(float hDeg, float s, float l) {
        float h = (((hDeg % 360f) + 360f) % 360f) / 360f;
        float q = l < 0.5f ? l * (1f + s) : l + s - l * s;
        float p = 2f * l - q;
        return Color.rgb(
                clamp255(hue2rgb(p, q, h + 1f / 3f) * 255f),
                clamp255(hue2rgb(p, q, h) * 255f),
                clamp255(hue2rgb(p, q, h - 1f / 3f) * 255f)
        );
    }

    private static float hue2rgb(float p, float q, float tIn) {
        float t = tIn;
        if (t < 0f) t += 1f;
        if (t > 1f) t -= 1f;
        if (t < 1f / 6f) return p + (q - p) * 6f * t;
        if (t < 0.5f) return q;
        if (t < 2f / 3f) return p + (q - p) * (2f / 3f - t) * 6f;
        return p;
    }

    private static float clamp(float v, float lo, float hi) {
        return Math.max(lo, Math.min(hi, v));
    }

    private static int clamp255(float v) {
        return Math.max(0, Math.min(255, Math.round(v)));
    }
}
