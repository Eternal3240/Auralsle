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
import android.graphics.RenderEffect;
import android.graphics.Shader;
import android.os.Build;
import android.view.View;
import android.view.animation.LinearInterpolator;

/**
 * 椒盐音乐（Moriafly/SaltPlayerSource / SaltUI）标志性「流光背景」：
 * 统一复用 PC 音乐岛 MusicThemeExtractor 配色引擎（彻底消除单色封面的灰棕噪点问题），
 * 叠加缓动流体径向光斑与柔和模糊封面底图，切歌平滑过渡、暂停静止省电；零边框、零阴影。
 */
public final class SaltFlowBackgroundView extends View {
    private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint dimPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint imgPaint = new Paint(Paint.ANTI_ALIAS_FLAG | Paint.FILTER_BITMAP_FLAG);
    private final RectF dstRect = new RectF();

    private MusicThemeExtractor.Palette palette = MusicThemeExtractor.defaultPalette();
    private int curBg = palette.background;
    private int fromBg = curBg;
    private int targetBg = curBg;
    private int[] curColors = palette.aurora.clone();
    private int[] fromColors = curColors.clone();
    private int[] targetColors = curColors.clone();
    private int scrimH = 0;

    private Bitmap blurredCover;
    private float phase = 0f;
    private boolean flowing = false;
    private ValueAnimator flowAnim;
    private ValueAnimator blendAnim;

    public SaltFlowBackgroundView(Context ctx) {
        super(ctx);
        dimPaint.setColor(0x52060A12);
        imgPaint.setAlpha(Build.VERSION.SDK_INT >= 31 ? 145 : 120);
    }

    public MusicThemeExtractor.Palette getPalette() {
        return palette;
    }

    public int getAccentColor() {
        return palette.accent;
    }

    public void setCover(Bitmap raw) {
        setCover(raw, MusicThemeExtractor.extract(raw));
    }

    public void setCover(Bitmap raw, MusicThemeExtractor.Palette nextPalette) {
        MusicThemeExtractor.Palette next = nextPalette != null ? nextPalette : MusicThemeExtractor.extract(raw);
        palette = next;
        fromBg = curBg;
        targetBg = next.background;
        fromColors = curColors.clone();
        targetColors = next.aurora.clone();
        if (raw != null && !raw.isRecycled()) {
            try {
                Bitmap tiny = Bitmap.createScaledBitmap(raw, 28, 28, true);
                Bitmap soft = stackFastBlur(tiny, 3);
                if (soft != tiny) tiny.recycle();
                Bitmap old = blurredCover;
                blurredCover = soft;
                if (old != null && old != soft && !old.isRecycled()) old.recycle();
            } catch (Throwable ignored) {}
        } else {
            Bitmap old = blurredCover;
            blurredCover = null;
            if (old != null && !old.isRecycled()) old.recycle();
        }
        startColorBlend();
    }

    public void setFlowing(boolean play) {
        if (flowing == play) return;
        flowing = play;
        if (play) startFlow();
        else stopFlow();
    }

    private void startColorBlend() {
        if (blendAnim != null) blendAnim.cancel();
        blendAnim = ValueAnimator.ofFloat(0f, 1f);
        blendAnim.setDuration(680L);
        blendAnim.addUpdateListener(a -> {
            float t = (float) a.getAnimatedValue();
            curBg = MusicThemeExtractor.mixColor(fromBg, targetBg, t);
            for (int i = 0; i < 4; i++) {
                curColors[i] = MusicThemeExtractor.mixColor(fromColors[i], targetColors[i], t);
            }
            invalidate();
        });
        blendAnim.start();
    }

    private void startFlow() {
        if (flowAnim != null && flowAnim.isRunning()) return;
        flowAnim = ValueAnimator.ofFloat(phase, phase + (float) (Math.PI * 2.0));
        flowAnim.setDuration(18000L);
        flowAnim.setRepeatCount(ValueAnimator.INFINITE);
        flowAnim.setInterpolator(new LinearInterpolator());
        flowAnim.addUpdateListener(a -> {
            phase = (float) a.getAnimatedValue();
            invalidate();
        });
        flowAnim.start();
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
        if (flowing) startFlow();
    }

    @Override
    protected void onDetachedFromWindow() {
        stopFlow();
        if (blendAnim != null) {
            blendAnim.cancel();
            blendAnim = null;
        }
        super.onDetachedFromWindow();
    }

    @Override
    protected void onDraw(Canvas canvas) {
        int w = getWidth();
        int h = getHeight();
        if (w <= 0 || h <= 0) return;

        // 1) 音乐岛暗调基色
        canvas.drawColor(darken(curBg, 0.72f));

        // 2) 柔化暗调专辑封面底图
        if (blurredCover != null && !blurredCover.isRecycled()) {
            float sz = Math.max(w, h) * 1.18f;
            float left = (w - sz) * 0.5f;
            float top = (h - sz) * 0.5f;
            dstRect.set(left, top, left + sz, top + sz);
            canvas.drawBitmap(blurredCover, null, dstRect, imgPaint);
        }

        // 3) 4 组缓动极光光斑
        float maxDim = Math.max(w, h);
        drawBlob(canvas,
                w * (0.20f + 0.18f * (float) Math.sin(phase)),
                h * (0.20f + 0.14f * (float) Math.cos(phase * 0.9f)),
                maxDim * 0.78f, curColors[0], 0.62f);
        drawBlob(canvas,
                w * (0.82f + 0.16f * (float) Math.cos(phase * 1.1f)),
                h * (0.34f + 0.16f * (float) Math.sin(phase * 0.8f)),
                maxDim * 0.82f, curColors[1], 0.54f);
        drawBlob(canvas,
                w * (0.32f + 0.24f * (float) Math.cos(phase * 0.7f + 1.4f)),
                h * (0.76f + 0.15f * (float) Math.sin(phase * 1.0f + 0.8f)),
                maxDim * 0.86f, curColors[2], 0.54f);
        drawBlob(canvas,
                w * (0.74f + 0.15f * (float) Math.sin(phase * 0.65f + 2.3f)),
                h * (0.64f + 0.14f * (float) Math.cos(phase * 0.75f + 1.1f)),
                maxDim * 0.65f, curColors[3], 0.42f);

        // 4) 柔和纵向渐变遮罩
        if (scrimH != h) {
            scrimH = h;
            dimPaint.setShader(new LinearGradient(
                    0f, 0f, 0f, h,
                    new int[]{0x40070B12, 0x5A070B12, 0x9C070B12},
                    new float[]{0f, 0.52f, 1f},
                    Shader.TileMode.CLAMP));
        }
        canvas.drawRect(0, 0, w, h, dimPaint);
    }

    private void drawBlob(Canvas c, float cx, float cy, float radius, int color, float alpha) {
        int a = Math.max(0, Math.min(255, Math.round(alpha * 255f)));
        int inner = Color.argb(a, Color.red(color), Color.green(color), Color.blue(color));
        int outer = Color.argb(0, Color.red(color), Color.green(color), Color.blue(color));
        paint.setShader(new RadialGradient(cx, cy, Math.max(10f, radius), inner, outer, Shader.TileMode.CLAMP));
        c.drawCircle(cx, cy, radius, paint);
        paint.setShader(null);
    }

    private static int darken(int col, float factor) {
        return Color.rgb(
                Math.round(Color.red(col) * factor),
                Math.round(Color.green(col) * factor),
                Math.round(Color.blue(col) * factor)
        );
    }

    private static Bitmap stackFastBlur(Bitmap src, int radius) {
        int w = src.getWidth();
        int h = src.getHeight();
        int[] pix = new int[w * h];
        src.getPixels(pix, 0, w, 0, 0, w, h);
        for (int i = 0; i < pix.length; i++) {
            int p = pix[i];
            int r = ((p >> 16) & 0xFF) * 62 / 100;
            int g = ((p >> 8) & 0xFF) * 62 / 100;
            int b = (p & 0xFF) * 62 / 100;
            pix[i] = 0xFF000000 | (r << 16) | (g << 8) | b;
        }
        int[] tmp = new int[w * h];
        for (int pass = 0; pass < 2; pass++) {
            for (int y = 0; y < h; y++) {
                for (int x = 0; x < w; x++) {
                    int r = 0, g = 0, b = 0, c = 0;
                    for (int k = -radius; k <= radius; k++) {
                        int nx = Math.max(0, Math.min(w - 1, x + k));
                        int p = pix[y * w + nx];
                        r += (p >> 16) & 0xFF;
                        g += (p >> 8) & 0xFF;
                        b += p & 0xFF;
                        c++;
                    }
                    tmp[y * w + x] = 0xFF000000 | ((r / c) << 16) | ((g / c) << 8) | (b / c);
                }
            }
            for (int x = 0; x < w; x++) {
                for (int y = 0; y < h; y++) {
                    int r = 0, g = 0, b = 0, c = 0;
                    for (int k = -radius; k <= radius; k++) {
                        int ny = Math.max(0, Math.min(h - 1, y + k));
                        int p = tmp[ny * w + x];
                        r += (p >> 16) & 0xFF;
                        g += (p >> 8) & 0xFF;
                        b += p & 0xFF;
                        c++;
                    }
                    pix[y * w + x] = 0xFF000000 | ((r / c) << 16) | ((g / c) << 8) | (b / c);
                }
            }
        }
        Bitmap out = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888);
        out.setPixels(pix, 0, w, 0, 0, w, h);
        return out;
    }

    public void maybeEnableHardwareBlur(boolean enable) {
        if (Build.VERSION.SDK_INT >= 31) {
            try {
                if (enable) {
                    setRenderEffect(RenderEffect.createBlurEffect(2f, 2f, Shader.TileMode.CLAMP));
                } else {
                    setRenderEffect(null);
                }
            } catch (Throwable ignored) {}
        }
    }
}
