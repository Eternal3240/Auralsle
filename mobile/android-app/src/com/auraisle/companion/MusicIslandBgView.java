package com.auraisle.companion;

import android.animation.ValueAnimator;
import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.LinearGradient;
import android.graphics.Paint;
import android.graphics.RadialGradient;
import android.graphics.RectF;
import android.graphics.Shader;
import android.view.View;
import android.view.animation.LinearInterpolator;

/**
 * 将 PC 音乐岛（src/auralsle_music.rs paint_music_surface_flowing）移植为圆角卡片背景：
 * - 待机时呈现 Material You 标准底色（idleColor）；
 * - 有音乐时平滑融合为：垂直主色渐变 + 柔和模糊封面底图 + 4 组极光流光光斑 + 顶部微弱亚克力高光；
 * - 零白边、零外阴影。
 */
public final class MusicIslandBgView extends View {
    private final Paint gradP = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint imgP = new Paint(Paint.ANTI_ALIAS_FLAG | Paint.FILTER_BITMAP_FLAG);
    private final Paint blobP = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint sheenP = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final RectF dstRect = new RectF();

    private int idleColor = 0xFF1A2232;
    private MusicThemeExtractor.Palette curPal = MusicThemeExtractor.defaultPalette();
    private int curBg = curPal.background;
    private int curAccent = curPal.accent;
    private int[] curAurora = curPal.aurora.clone();
    private int fromBg = curBg;
    private int fromAccent = curAccent;
    private int[] fromAurora = curAurora.clone();
    private int toBg = curBg;
    private int toAccent = curAccent;
    private int[] toAurora = curAurora.clone();

    private Bitmap blurredCover;
    private float activeBlend = 0f;
    private boolean musicActive = false;
    private boolean playing = false;
    private boolean attached = false;
    private float phase = 0f;
    private int lastSheenH = 0;
    private int lastGradH = 0;
    private int lastGradTop = 0;
    private int lastGradBot = 0;

    private ValueAnimator blendAnim;
    private ValueAnimator activeAnim;
    private ValueAnimator flowAnim;

    public MusicIslandBgView(Context ctx) {
        super(ctx);
        imgP.setAlpha(92);
    }

    public void setIdleColor(int color) {
        if (idleColor != color) {
            idleColor = color;
            invalidate();
        }
    }

    public MusicThemeExtractor.Palette getPalette() {
        return curPal;
    }

    public void setCover(Bitmap raw, MusicThemeExtractor.Palette palette) {
        MusicThemeExtractor.Palette next = palette != null ? palette : MusicThemeExtractor.defaultPalette();
        curPal = next;
        fromBg = curBg;
        fromAccent = curAccent;
        fromAurora = curAurora.clone();
        toBg = next.background;
        toAccent = next.accent;
        toAurora = next.aurora.clone();

        if (raw != null && !raw.isRecycled()) {
            try {
                Bitmap tiny = Bitmap.createScaledBitmap(raw, 28, 28, true);
                Bitmap softened = darkenAndBlur(tiny, 2);
                if (softened != tiny) tiny.recycle();
                Bitmap old = blurredCover;
                blurredCover = softened;
                if (old != null && old != softened && !old.isRecycled()) old.recycle();
            } catch (Throwable ignored) {}
        } else {
            Bitmap old = blurredCover;
            blurredCover = null;
            if (old != null && !old.isRecycled()) old.recycle();
        }
        startColorBlend();
    }

    public void setMusicActive(boolean active, boolean isPlaying) {
        boolean activeChanged = (this.musicActive != active);
        this.musicActive = active;
        this.playing = isPlaying;
        if (activeChanged) {
            startActiveBlend(active ? 1f : 0f);
        }
        updateFlowAnimator();
    }

    public void setHostVisible(boolean visible) {
        if (!visible) {
            stopFlow();
        } else {
            updateFlowAnimator();
        }
    }

    private void startColorBlend() {
        if (blendAnim != null) blendAnim.cancel();
        blendAnim = ValueAnimator.ofFloat(0f, 1f);
        blendAnim.setDuration(600L);
        blendAnim.addUpdateListener(a -> {
            float t = (float) a.getAnimatedValue();
            curBg = MusicThemeExtractor.mixColor(fromBg, toBg, t);
            curAccent = MusicThemeExtractor.mixColor(fromAccent, toAccent, t);
            for (int i = 0; i < 4; i++) {
                curAurora[i] = MusicThemeExtractor.mixColor(fromAurora[i], toAurora[i], t);
            }
            invalidate();
        });
        blendAnim.start();
    }

    private void startActiveBlend(float target) {
        if (activeAnim != null) activeAnim.cancel();
        activeAnim = ValueAnimator.ofFloat(activeBlend, target);
        activeAnim.setDuration(420L);
        activeAnim.addUpdateListener(a -> {
            activeBlend = (float) a.getAnimatedValue();
            invalidate();
        });
        activeAnim.start();
    }

    private void updateFlowAnimator() {
        if (attached && musicActive && playing && getVisibility() == VISIBLE) {
            if (flowAnim == null || !flowAnim.isRunning()) {
                flowAnim = ValueAnimator.ofFloat(phase, phase + (float) (Math.PI * 2.0));
                flowAnim.setDuration(16000L);
                flowAnim.setRepeatCount(ValueAnimator.INFINITE);
                flowAnim.setInterpolator(new LinearInterpolator());
                flowAnim.addUpdateListener(a -> {
                    phase = (float) a.getAnimatedValue();
                    invalidate();
                });
                flowAnim.start();
            }
        } else {
            stopFlow();
        }
    }

    private void stopFlow() {
        if (flowAnim != null) {
            flowAnim.cancel();
            flowAnim = null;
        }
    }

    @Override
    protected void onAttachedToWindow() {
        super.onAttachedToWindow();
        attached = true;
        updateFlowAnimator();
    }

    @Override
    protected void onDetachedFromWindow() {
        attached = false;
        stopFlow();
        if (blendAnim != null) { blendAnim.cancel(); blendAnim = null; }
        if (activeAnim != null) { activeAnim.cancel(); activeAnim = null; }
        super.onDetachedFromWindow();
    }

    @Override
    protected void onDraw(Canvas c) {
        int w = getWidth();
        int h = getHeight();
        if (w <= 0 || h <= 0) return;

        c.drawColor(idleColor);
        if (activeBlend <= 0.005f) return;

        int saveAlpha = Math.round(activeBlend * 255f);
        int topCol = MusicThemeExtractor.mixColor(curBg, curAccent, 0.12f);
        int botCol = MusicThemeExtractor.mixColor(curBg, Color.BLACK, 0.24f);
        if (lastGradH != h || lastGradTop != topCol || lastGradBot != botCol) {
            lastGradH = h;
            lastGradTop = topCol;
            lastGradBot = botCol;
            gradP.setShader(new LinearGradient(0f, 0f, 0f, h, topCol, botCol, Shader.TileMode.CLAMP));
        }
        gradP.setAlpha(saveAlpha);
        c.drawRect(0f, 0f, w, h, gradP);

        if (blurredCover != null && !blurredCover.isRecycled()) {
            float scale = Math.max(w / (float) blurredCover.getWidth(), h / (float) blurredCover.getHeight()) * 1.1f;
            float dw = blurredCover.getWidth() * scale;
            float dh = blurredCover.getHeight() * scale;
            dstRect.set((w - dw) * 0.5f, (h - dh) * 0.5f, (w + dw) * 0.5f, (h + dh) * 0.5f);
            imgP.setAlpha(Math.round(84f * activeBlend));
            c.drawBitmap(blurredCover, null, dstRect, imgP);
        }

        float maxDim = Math.max(w, h);
        drawBlob(c,
                w * (0.20f + 0.18f * (float) Math.sin(phase * 0.9f)),
                h * (0.24f + 0.18f * (float) Math.cos(phase * 0.7f)),
                maxDim * 0.72f, curAurora[0], 0.52f * activeBlend);
        drawBlob(c,
                w * (0.82f + 0.15f * (float) Math.cos(phase * 0.8f + 1.2f)),
                h * (0.30f + 0.20f * (float) Math.sin(phase * 1.0f + 0.6f)),
                maxDim * 0.74f, curAurora[1], 0.44f * activeBlend);
        drawBlob(c,
                w * (0.28f + 0.20f * (float) Math.cos(phase * 0.6f + 2.5f)),
                h * (0.78f + 0.16f * (float) Math.sin(phase * 0.85f + 1.8f)),
                maxDim * 0.76f, curAurora[2], 0.44f * activeBlend);
        drawBlob(c,
                w * (0.74f + 0.16f * (float) Math.sin(phase * 0.7f + 3.9f)),
                h * (0.72f + 0.16f * (float) Math.cos(phase * 0.9f + 2.2f)),
                maxDim * 0.62f, curAurora[3], 0.34f * activeBlend);

        if (lastSheenH != h) {
            lastSheenH = h;
            sheenP.setShader(new LinearGradient(
                    0f, 0f, 0f, h * 0.55f,
                    0x14FFFFFF, 0x00FFFFFF, Shader.TileMode.CLAMP));
        }
        sheenP.setAlpha(saveAlpha);
        c.drawRect(0f, 0f, w, h, sheenP);
    }

    private void drawBlob(Canvas c, float cx, float cy, float radius, int color, float alpha) {
        int a = Math.max(0, Math.min(255, Math.round(alpha * 255f)));
        int inner = Color.argb(a, Color.red(color), Color.green(color), Color.blue(color));
        int outer = Color.argb(0, Color.red(color), Color.green(color), Color.blue(color));
        blobP.setShader(new RadialGradient(cx, cy, Math.max(8f, radius), inner, outer, Shader.TileMode.CLAMP));
        c.drawCircle(cx, cy, radius, blobP);
        blobP.setShader(null);
    }

    private static Bitmap darkenAndBlur(Bitmap src, int radius) {
        int w = src.getWidth();
        int h = src.getHeight();
        int[] pix = new int[w * h];
        src.getPixels(pix, 0, w, 0, 0, w, h);
        for (int i = 0; i < pix.length; i++) {
            int p = pix[i];
            int r = ((p >> 16) & 0xFF) * 58 / 100;
            int g = ((p >> 8) & 0xFF) * 58 / 100;
            int b = (p & 0xFF) * 58 / 100;
            pix[i] = 0xFF000000 | (r << 16) | (g << 8) | b;
        }
        int[] tmp = new int[w * h];
        for (int pass = 0; pass < 2; pass++) {
            for (int y = 0; y < h; y++) {
                for (int x = 0; x < w; x++) {
                    int r = 0, g = 0, b = 0, cnt = 0;
                    for (int k = -radius; k <= radius; k++) {
                        int nx = Math.max(0, Math.min(w - 1, x + k));
                        int p = pix[y * w + nx];
                        r += (p >> 16) & 0xFF;
                        g += (p >> 8) & 0xFF;
                        b += p & 0xFF;
                        cnt++;
                    }
                    tmp[y * w + x] = 0xFF000000 | ((r / cnt) << 16) | ((g / cnt) << 8) | (b / cnt);
                }
            }
            for (int x = 0; x < w; x++) {
                for (int y = 0; y < h; y++) {
                    int r = 0, g = 0, b = 0, cnt = 0;
                    for (int k = -radius; k <= radius; k++) {
                        int ny = Math.max(0, Math.min(h - 1, y + k));
                        int p = tmp[ny * w + x];
                        r += (p >> 16) & 0xFF;
                        g += (p >> 8) & 0xFF;
                        b += p & 0xFF;
                        cnt++;
                    }
                    pix[y * w + x] = 0xFF000000 | ((r / cnt) << 16) | ((g / cnt) << 8) | (b / cnt);
                }
            }
        }
        Bitmap out = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888);
        out.setPixels(pix, 0, w, 0, 0, w, h);
        return out;
    }
}
