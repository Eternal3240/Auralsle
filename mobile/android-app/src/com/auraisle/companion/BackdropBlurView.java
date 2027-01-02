package com.auraisle.companion;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.ColorMatrix;
import android.graphics.ColorMatrixColorFilter;
import android.graphics.LinearGradient;
import android.graphics.Outline;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.PorterDuff;
import android.graphics.PorterDuffXfermode;
import android.graphics.RecordingCanvas;
import android.graphics.Rect;
import android.graphics.RectF;
import android.graphics.RenderEffect;
import android.graphics.RenderNode;
import android.graphics.RuntimeShader;
import android.graphics.Shader;
import android.os.Build;
import android.view.View;
import android.view.ViewOutlineProvider;
import android.widget.FrameLayout;

/**
 * 实时背景高斯模糊容器：
 * - MODE_PROGRESSIVE_TOP（顶栏渐进可变模糊）：
 *   * API 33+：复刻 chrisbanes/haze 的双通道可分离 AGSL RuntimeShader，物理模糊半径自顶向下连续 smoothstep 衰减到 0，零 saveLayer(DST_IN)、零接缝。
 *   * API 31-32：4 段重叠硬件 RenderNode 梯度模糊衰减（零 saveLayer）。
 *   * API 26-30：复刻 QmBlurView ProgressiveCompositor（降采样 Bitmap + StackBlur + 渐变合成）。
 * - MODE_CAPSULE（底部悬浮毛玻璃胶囊）：
 *   * API 31+：硬件 RenderNode + 高斯模糊 + 轻度饱和度提亮 ColorMatrixColorFilter（告别发灰）+ 顶部高光玻璃脊线描边。
 */
public class BackdropBlurView extends FrameLayout {
    public static final int MODE_PROGRESSIVE_TOP = 0;
    public static final int MODE_CAPSULE = 1;

    private static final float CAPSULE_DOWNSCALE = 2f;
    private static final float PROG_DOWNSCALE = 4f;

    private static final String HORIZONTAL_PROG_AGSL =
            "uniform shader content;\n" +
            "uniform float2 uBounds;\n" +
            "uniform float uMaxRadius;\n" +
            "uniform float uSolidEnd;\n" +
            "half4 main(float2 coord) {\n" +
            "  float t = clamp((coord.y - uSolidEnd) / max(1.0, uBounds.y - uSolidEnd), 0.0, 1.0);\n" +
            "  float fade = 1.0 - t * t * (3.0 - 2.0 * t);\n" +
            "  float r = uMaxRadius * fade;\n" +
            "  if (r < 0.35) { return content.eval(coord); }\n" +
            "  float sigma = max(0.5, r * 0.46);\n" +
            "  float twoS2 = 2.0 * sigma * sigma;\n" +
            "  float4 sum = float4(content.eval(coord));\n" +
            "  float wSum = 1.0;\n" +
            "  for (int i = 1; i <= 10; i++) {\n" +
            "    float fi = float(i);\n" +
            "    float d = r * (fi / 10.0);\n" +
            "    float w = exp(-(d * d) / twoS2);\n" +
            "    float2 p1 = clamp(coord + float2(d, 0.0), float2(0.0, 0.0), uBounds);\n" +
            "    float2 p2 = clamp(coord - float2(d, 0.0), float2(0.0, 0.0), uBounds);\n" +
            "    sum += (float4(content.eval(p1)) + float4(content.eval(p2))) * w;\n" +
            "    wSum += 2.0 * w;\n" +
            "  }\n" +
            "  return half4(sum / wSum);\n" +
            "}\n";

    private static final String VERTICAL_PROG_AGSL =
            "uniform shader content;\n" +
            "uniform float2 uBounds;\n" +
            "uniform float uMaxRadius;\n" +
            "uniform float uSolidEnd;\n" +
            "half4 main(float2 coord) {\n" +
            "  float t = clamp((coord.y - uSolidEnd) / max(1.0, uBounds.y - uSolidEnd), 0.0, 1.0);\n" +
            "  float fade = 1.0 - t * t * (3.0 - 2.0 * t);\n" +
            "  float r = uMaxRadius * fade;\n" +
            "  if (r < 0.35) { return content.eval(coord); }\n" +
            "  float sigma = max(0.5, r * 0.46);\n" +
            "  float twoS2 = 2.0 * sigma * sigma;\n" +
            "  float4 sum = float4(content.eval(coord));\n" +
            "  float wSum = 1.0;\n" +
            "  for (int i = 1; i <= 10; i++) {\n" +
            "    float fi = float(i);\n" +
            "    float d = r * (fi / 10.0);\n" +
            "    float w = exp(-(d * d) / twoS2);\n" +
            "    float2 p1 = clamp(coord + float2(0.0, d), float2(0.0, 0.0), uBounds);\n" +
            "    float2 p2 = clamp(coord - float2(0.0, d), float2(0.0, 0.0), uBounds);\n" +
            "    sum += (float4(content.eval(p1)) + float4(content.eval(p2))) * w;\n" +
            "    wSum += 2.0 * w;\n" +
            "  }\n" +
            "  return half4(sum / wSum);\n" +
            "}\n";

    private final int mode;
    private final float cornerRadiusPx;
    private final float blurRadiusPx;
    private int tintColorTop;
    private int tintColorBot;
    private int rimColorTop;
    private int rimColorBot;
    private boolean isDark;
    private final float solidEndRatio;

    private final Paint tintPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint sheenPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private int lastSheenH = -1;
    private boolean lastSheenDark = true;
    private final Paint rimPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint maskPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint fallbackBmpPaint = new Paint(Paint.ANTI_ALIAS_FLAG | Paint.FILTER_BITMAP_FLAG);
    private final Path clipPath = new Path();
    private final RectF rect = new RectF();
    private final Rect srcRect = new Rect();
    private final int[] myLoc = new int[2];
    private final int[] targetLoc = new int[2];

    private BlurTargetLayout blurTarget;
    private Object hwBlurHolder;
    private boolean agslFailed = false;
    private int lastTintH = -1;
    private int lastRimH = -1;
    private Bitmap fallbackBmp;
    private Canvas fallbackCanvas;
    private Bitmap fallbackOutBmp;
    private Canvas fallbackOutCanvas;

    /** API 33+ 双通道 AGSL 渐进可变半径模糊。 */
    private static final class Api33ProgressiveNode {
        final RenderNode node = new RenderNode("AuraTopProgBlur");
        final RuntimeShader hShader = new RuntimeShader(HORIZONTAL_PROG_AGSL);
        final RuntimeShader vShader = new RuntimeShader(VERTICAL_PROG_AGSL);
        int lastW = -1;
        int lastH = -1;
        float lastRadius = -1f;
        float lastSolidEnd = -1f;

        void draw(Canvas canvas, RenderNode targetNode, int w, int h, float offX, float offY, float blurRadius, float solidEndRatio) {
            int rw = Math.max(2, (int) Math.ceil(w / PROG_DOWNSCALE));
            int rh = Math.max(2, (int) Math.ceil(h / PROG_DOWNSCALE));
            float scaledR = Math.max(1f, blurRadius / PROG_DOWNSCALE);
            float solidEnd = Math.max(1f, rh * solidEndRatio);
            node.setPosition(0, 0, rw, rh);
            if (rw != lastW || rh != lastH || Math.abs(scaledR - lastRadius) > 0.25f || Math.abs(solidEnd - lastSolidEnd) > 0.5f) {
                lastW = rw;
                lastH = rh;
                lastRadius = scaledR;
                lastSolidEnd = solidEnd;
                hShader.setFloatUniform("uBounds", (float) (rw - 1), (float) (rh - 1));
                hShader.setFloatUniform("uMaxRadius", scaledR);
                hShader.setFloatUniform("uSolidEnd", solidEnd);
                vShader.setFloatUniform("uBounds", (float) (rw - 1), (float) (rh - 1));
                vShader.setFloatUniform("uMaxRadius", scaledR);
                vShader.setFloatUniform("uSolidEnd", solidEnd);
                RenderEffect hEff = RenderEffect.createRuntimeShaderEffect(hShader, "content");
                RenderEffect vEff = RenderEffect.createRuntimeShaderEffect(vShader, "content");
                node.setRenderEffect(RenderEffect.createChainEffect(vEff, hEff));
            }
            RecordingCanvas rc = node.beginRecording(rw, rh);
            try {
                rc.scale(1f / PROG_DOWNSCALE, 1f / PROG_DOWNSCALE);
                rc.translate(-offX, -offY);
                rc.drawRenderNode(targetNode);
            } finally {
                node.endRecording();
            }
            canvas.save();
            canvas.scale(PROG_DOWNSCALE, PROG_DOWNSCALE);
            canvas.drawRenderNode(node);
            canvas.restore();
        }
    }

    /** API 31+ 硬件 RenderNode 高斯模糊 + 轻度饱和度提亮（胶囊模式 / 顶栏 API 31-32 分段渐进回退）。 */
    private static final class Api31BlurNode {
        final RenderNode capsuleNode = new RenderNode("AuraDockBlur");
        final RenderNode[] bandNodes = new RenderNode[]{
                new RenderNode("AuraBand0"),
                new RenderNode("AuraBand1"),
                new RenderNode("AuraBand2"),
                new RenderNode("AuraBand3")
        };
        float lastCapsuleRadius = -1f;
        boolean lastDark = true;
        float lastBandRadius = -1f;

        void drawCapsule(Canvas canvas, RenderNode targetNode, int w, int h, float offX, float offY, float blurRadius, boolean dark) {
            int rw = Math.max(2, (int) Math.ceil(w / CAPSULE_DOWNSCALE));
            int rh = Math.max(2, (int) Math.ceil(h / CAPSULE_DOWNSCALE));
            capsuleNode.setPosition(0, 0, rw, rh);
            float scaledR = Math.max(1f, blurRadius / CAPSULE_DOWNSCALE);
            if (Math.abs(scaledR - lastCapsuleRadius) > 0.25f || dark != lastDark) {
                lastCapsuleRadius = scaledR;
                lastDark = dark;
                ColorMatrix cm = new ColorMatrix();
                cm.setSaturation(dark ? 1.28f : 1.22f);
                // 轻度玻璃提亮（暗色微亮，浅色更通透）
                float bias = dark ? 6f : 10f;
                float scale = dark ? 1.04f : 1.02f;
                ColorMatrix bright = new ColorMatrix(new float[]{
                        scale, 0, 0, 0, bias,
                        0, scale, 0, 0, bias,
                        0, 0, scale, 0, bias,
                        0, 0, 0, 1, 0
                });
                cm.postConcat(bright);
                RenderEffect blur = RenderEffect.createBlurEffect(scaledR, scaledR, Shader.TileMode.CLAMP);
                RenderEffect sat = RenderEffect.createColorFilterEffect(new ColorMatrixColorFilter(cm));
                capsuleNode.setRenderEffect(RenderEffect.createChainEffect(sat, blur));
            }
            RecordingCanvas rc = capsuleNode.beginRecording(rw, rh);
            try {
                rc.scale(1f / CAPSULE_DOWNSCALE, 1f / CAPSULE_DOWNSCALE);
                rc.translate(-offX, -offY);
                rc.drawRenderNode(targetNode);
            } finally {
                capsuleNode.endRecording();
            }
            canvas.save();
            canvas.scale(CAPSULE_DOWNSCALE, CAPSULE_DOWNSCALE);
            canvas.drawRenderNode(capsuleNode);
            canvas.restore();
        }

        void drawProgressiveBands(Canvas canvas, RenderNode targetNode, int w, int h, float offX, float offY, float maxRadius) {
            float[] endFracs = new float[]{1.0f, 0.86f, 0.72f, 0.56f};
            float[] radiiFrac = new float[]{0.22f, 0.45f, 0.72f, 1.0f};
            float[] alphas = new float[]{0.45f, 0.62f, 0.78f, 0.96f};
            boolean radiusDirty = Math.abs(maxRadius - lastBandRadius) > 0.25f;
            if (radiusDirty) lastBandRadius = maxRadius;

            for (int i = 0; i < 4; i++) {
                int bh = Math.max(2, Math.round(h * endFracs[i]));
                int rw = Math.max(2, (int) Math.ceil(w / CAPSULE_DOWNSCALE));
                int rh = Math.max(2, (int) Math.ceil(bh / CAPSULE_DOWNSCALE));
                RenderNode bn = bandNodes[i];
                bn.setPosition(0, 0, rw, rh);
                bn.setAlpha(alphas[i]);
                if (radiusDirty) {
                    float sr = Math.max(1f, (maxRadius * radiiFrac[i]) / CAPSULE_DOWNSCALE);
                    bn.setRenderEffect(RenderEffect.createBlurEffect(sr, sr, Shader.TileMode.CLAMP));
                }
                RecordingCanvas rc = bn.beginRecording(rw, rh);
                try {
                    rc.scale(1f / CAPSULE_DOWNSCALE, 1f / CAPSULE_DOWNSCALE);
                    rc.translate(-offX, -offY);
                    rc.drawRenderNode(targetNode);
                } finally {
                    bn.endRecording();
                }
                canvas.save();
                canvas.scale(CAPSULE_DOWNSCALE, CAPSULE_DOWNSCALE);
                canvas.drawRenderNode(bn);
                canvas.restore();
            }
        }
    }

    public BackdropBlurView(
            Context context,
            int mode,
            float cornerRadiusPx,
            float blurRadiusPx,
            int tintColorTop,
            int tintColorBot,
            int rimColor
    ) {
        this(context, mode, cornerRadiusPx, blurRadiusPx, tintColorTop, tintColorBot, rimColor, 0x33FFFFFF, true, 0.56f);
    }

    public BackdropBlurView(
            Context context,
            int mode,
            float cornerRadiusPx,
            float blurRadiusPx,
            int tintColorTop,
            int tintColorBot,
            int rimColorTop,
            int rimColorBot,
            boolean isDark,
            float solidEndRatio
    ) {
        super(context);
        this.mode = mode;
        this.cornerRadiusPx = cornerRadiusPx;
        this.blurRadiusPx = blurRadiusPx;
        this.tintColorTop = tintColorTop;
        this.tintColorBot = tintColorBot;
        this.rimColorTop = rimColorTop;
        this.rimColorBot = rimColorBot;
        this.isDark = isDark;
        this.solidEndRatio = solidEndRatio;
        setWillNotDraw(false);
        maskPaint.setXfermode(new PorterDuffXfermode(PorterDuff.Mode.DST_IN));
        rimPaint.setStyle(Paint.Style.STROKE);
        rimPaint.setStrokeWidth(Math.max(1f, getResources().getDisplayMetrics().density * 1.0f));

        if (mode == MODE_CAPSULE && cornerRadiusPx > 0f) {
            setOutlineProvider(new ViewOutlineProvider() {
                @Override
                public void getOutline(View view, Outline outline) {
                    outline.setRoundRect(0, 0, view.getWidth(), view.getHeight(), cornerRadiusPx);
                }
            });
            setClipToOutline(true);
        }

        if (mode == MODE_PROGRESSIVE_TOP && Build.VERSION.SDK_INT >= 33) {
            try {
                hwBlurHolder = new Api33ProgressiveNode();
            } catch (Throwable ignored) {
                agslFailed = true;
                try { hwBlurHolder = new Api31BlurNode(); } catch (Throwable ignored2) {}
            }
        } else if (Build.VERSION.SDK_INT >= 31) {
            try {
                hwBlurHolder = new Api31BlurNode();
            } catch (Throwable ignored) {
                hwBlurHolder = null;
            }
        }
    }

    public void setGlassStyle(int tintTop, int tintBot, int rimTop, int rimBot, boolean dark) {
        if (this.tintColorTop == tintTop && this.tintColorBot == tintBot
                && this.rimColorTop == rimTop && this.rimColorBot == rimBot
                && this.isDark == dark) {
            return;
        }
        this.tintColorTop = tintTop;
        this.tintColorBot = tintBot;
        this.rimColorTop = rimTop;
        this.rimColorBot = rimBot;
        this.isDark = dark;
        this.lastTintH = -1;
        this.lastRimH = -1;
        this.lastSheenH = -1;
        invalidate();
    }

    public void setBlurTarget(BlurTargetLayout target) {
        if (blurTarget == target) return;
        if (blurTarget != null) blurTarget.removeBlurConsumer(this);
        blurTarget = target;
        if (blurTarget != null && isAttachedToWindow()) blurTarget.addBlurConsumer(this);
        invalidate();
    }

    @Override
    protected void onAttachedToWindow() {
        super.onAttachedToWindow();
        if (blurTarget != null) blurTarget.addBlurConsumer(this);
    }

    @Override
    protected void onDetachedFromWindow() {
        if (blurTarget != null) blurTarget.removeBlurConsumer(this);
        super.onDetachedFromWindow();
    }

    @Override
    protected void onDraw(Canvas canvas) {
        int w = getWidth();
        int h = getHeight();
        if (w <= 0 || h <= 0) return;

        if (lastTintH != h) {
            lastTintH = h;
            if (mode == MODE_PROGRESSIVE_TOP) {
                float[] stops = new float[]{0f, solidEndRatio * 0.65f, solidEndRatio, 1f};
                tintPaint.setShader(new LinearGradient(
                        0, 0, 0, h,
                        new int[]{tintColorTop, tintColorTop, tintColorBot, Color.TRANSPARENT},
                        stops,
                        Shader.TileMode.CLAMP
                ));
            } else {
                tintPaint.setShader(new LinearGradient(0, 0, 0, h, tintColorTop, tintColorBot, Shader.TileMode.CLAMP));
            }
        }

        rect.set(0, 0, w, h);
        boolean renderedBlur = false;

        if (blurTarget != null && canvas.isHardwareAccelerated() && Build.VERSION.SDK_INT >= 31) {
            Object rnObj = blurTarget.getRenderNodeObject();
            if (rnObj instanceof RenderNode) {
                getLocationInWindow(myLoc);
                blurTarget.getLocationInWindow(targetLoc);
                float offX = myLoc[0] - targetLoc[0];
                float offY = myLoc[1] - targetLoc[1];
                try {
                    if (mode == MODE_CAPSULE) {
                        clipPath.reset();
                        clipPath.addRoundRect(rect, cornerRadiusPx, cornerRadiusPx, Path.Direction.CW);
                        canvas.save();
                        canvas.clipPath(clipPath);
                        if (hwBlurHolder instanceof Api31BlurNode) {
                            ((Api31BlurNode) hwBlurHolder).drawCapsule(canvas, (RenderNode) rnObj, w, h, offX, offY, blurRadiusPx, isDark);
                            renderedBlur = true;
                        }
                        canvas.drawRect(rect, tintPaint);
                        drawCapsuleSheen(canvas, h);
                        canvas.restore();
                    } else {
                        if (!agslFailed && Build.VERSION.SDK_INT >= 33 && hwBlurHolder instanceof Api33ProgressiveNode) {
                            try {
                                ((Api33ProgressiveNode) hwBlurHolder).draw(canvas, (RenderNode) rnObj, w, h, offX, offY, blurRadiusPx, solidEndRatio);
                                renderedBlur = true;
                            } catch (Throwable ignored) {
                                agslFailed = true;
                                hwBlurHolder = new Api31BlurNode();
                            }
                        }
                        if (!renderedBlur && hwBlurHolder instanceof Api31BlurNode) {
                            ((Api31BlurNode) hwBlurHolder).drawProgressiveBands(canvas, (RenderNode) rnObj, w, h, offX, offY, blurRadiusPx);
                            renderedBlur = true;
                        }
                        canvas.drawRect(rect, tintPaint);
                    }
                } catch (Throwable ignored) {
                    renderedBlur = false;
                }
            }
        }

        if (!renderedBlur) {
            // API 26-30 或异常回退：QmBlurView ProgressiveCompositor 风格降采样 StackBlur
            drawSoftwareFallback(canvas, w, h);
        }

        if (mode == MODE_CAPSULE && (Color.alpha(rimColorTop) > 0 || Color.alpha(rimColorBot) > 0)) {
            if (lastRimH != h) {
                lastRimH = h;
                rimPaint.setShader(new LinearGradient(0, 0, 0, h, rimColorTop, rimColorBot, Shader.TileMode.CLAMP));
            }
            float half = rimPaint.getStrokeWidth() * 0.5f;
            rect.set(half, half, w - half, h - half);
            canvas.drawRoundRect(rect, Math.max(0f, cornerRadiusPx - half), Math.max(0f, cornerRadiusPx - half), rimPaint);
        }
    }

    private void drawSoftwareFallback(Canvas canvas, int w, int h) {
        if (blurTarget != null && blurTarget.getWidth() > 0 && blurTarget.getHeight() > 0) {
            try {
                final int scale = 6;
                int bw = Math.max(8, w / scale);
                int bh = Math.max(8, h / scale);
                if (fallbackBmp == null || fallbackBmp.getWidth() != bw || fallbackBmp.getHeight() != bh) {
                    if (fallbackBmp != null) fallbackBmp.recycle();
                    fallbackBmp = Bitmap.createBitmap(bw, bh, Bitmap.Config.ARGB_8888);
                    fallbackCanvas = new Canvas(fallbackBmp);
                }
                getLocationInWindow(myLoc);
                blurTarget.getLocationInWindow(targetLoc);
                float offX = myLoc[0] - targetLoc[0];
                float offY = myLoc[1] - targetLoc[1];
                fallbackCanvas.save();
                fallbackCanvas.scale(1f / scale, 1f / scale);
                fallbackCanvas.translate(-offX, -offY);
                blurTarget.drawSnapshotToCanvas(fallbackCanvas);
                fallbackCanvas.restore();
                fastBoxBlur(fallbackBmp, 4);

                srcRect.set(0, 0, bw, bh);
                rect.set(0, 0, w, h);
                if (mode == MODE_CAPSULE) {
                    clipPath.reset();
                    clipPath.addRoundRect(rect, cornerRadiusPx, cornerRadiusPx, Path.Direction.CW);
                    canvas.save();
                    canvas.clipPath(clipPath);
                    canvas.drawBitmap(fallbackBmp, srcRect, rect, fallbackBmpPaint);
                    canvas.drawRect(rect, tintPaint);
                    drawCapsuleSheen(canvas, h);
                    canvas.restore();
                } else {
                    if (fallbackOutBmp == null || fallbackOutBmp.getWidth() != bw || fallbackOutBmp.getHeight() != bh) {
                        if (fallbackOutBmp != null) fallbackOutBmp.recycle();
                        fallbackOutBmp = Bitmap.createBitmap(bw, bh, Bitmap.Config.ARGB_8888);
                        fallbackOutCanvas = new Canvas(fallbackOutBmp);
                    }
                    fallbackOutCanvas.drawColor(Color.TRANSPARENT, PorterDuff.Mode.CLEAR);
                    fallbackOutCanvas.drawBitmap(fallbackBmp, 0, 0, fallbackBmpPaint);
                    maskPaint.setShader(new LinearGradient(
                            0, 0, 0, bh,
                            new int[]{Color.WHITE, Color.WHITE, Color.TRANSPARENT},
                            new float[]{0f, solidEndRatio, 1f},
                            Shader.TileMode.CLAMP
                    ));
                    fallbackOutCanvas.drawRect(0, 0, bw, bh, maskPaint);
                    canvas.drawBitmap(fallbackOutBmp, srcRect, rect, fallbackBmpPaint);
                    canvas.drawRect(rect, tintPaint);
                }
                return;
            } catch (Throwable ignored) {}
        }
        rect.set(0, 0, w, h);
        if (mode == MODE_CAPSULE) {
            clipPath.reset();
            clipPath.addRoundRect(rect, cornerRadiusPx, cornerRadiusPx, Path.Direction.CW);
            canvas.save();
            canvas.clipPath(clipPath);
            canvas.drawRect(rect, tintPaint);
            drawCapsuleSheen(canvas, h);
            canvas.restore();
        } else {
            canvas.drawRect(rect, tintPaint);
        }
    }

    private void drawCapsuleSheen(Canvas canvas, int h) {
        float sheenH = Math.max(2f, h * 0.24f);
        if (lastSheenH != h || lastSheenDark != isDark) {
            lastSheenH = h;
            lastSheenDark = isDark;
            sheenPaint.setShader(new LinearGradient(
                    0, 0, 0, sheenH,
                    isDark ? 0x22FFFFFF : 0x40FFFFFF,
                    0x00FFFFFF,
                    Shader.TileMode.CLAMP
            ));
        }
        canvas.drawRect(rect.left, rect.top, rect.right, sheenH, sheenPaint);
    }

    /** 轻量两通道盒状模糊（仅用于 API 26-30 低版本回退）。 */
    private static void fastBoxBlur(Bitmap bmp, int radius) {
        int w = bmp.getWidth(), h = bmp.getHeight();
        if (w < 3 || h < 3) return;
        int[] pix = new int[w * h];
        int[] tmp = new int[w * h];
        bmp.getPixels(pix, 0, w, 0, 0, w, h);
        int div = radius * 2 + 1;
        for (int pass = 0; pass < 2; pass++) {
            for (int y = 0; y < h; y++) {
                int row = y * w;
                int r = 0, g = 0, b = 0;
                for (int k = -radius; k <= radius; k++) {
                    int c = pix[row + Math.max(0, Math.min(w - 1, k))];
                    r += (c >> 16) & 0xFF;
                    g += (c >> 8) & 0xFF;
                    b += c & 0xFF;
                }
                for (int x = 0; x < w; x++) {
                    tmp[row + x] = 0xFF000000 | ((r / div) << 16) | ((g / div) << 8) | (b / div);
                    int outC = pix[row + Math.max(0, x - radius)];
                    int inC = pix[row + Math.min(w - 1, x + radius + 1)];
                    r += ((inC >> 16) & 0xFF) - ((outC >> 16) & 0xFF);
                    g += ((inC >> 8) & 0xFF) - ((outC >> 8) & 0xFF);
                    b += (inC & 0xFF) - (outC & 0xFF);
                }
            }
            for (int x = 0; x < w; x++) {
                int r = 0, g = 0, b = 0;
                for (int k = -radius; k <= radius; k++) {
                    int c = tmp[Math.max(0, Math.min(h - 1, k)) * w + x];
                    r += (c >> 16) & 0xFF;
                    g += (c >> 8) & 0xFF;
                    b += c & 0xFF;
                }
                for (int y = 0; y < h; y++) {
                    pix[y * w + x] = 0xFF000000 | ((r / div) << 16) | ((g / div) << 8) | (b / div);
                    int outC = tmp[Math.max(0, y - radius) * w + x];
                    int inC = tmp[Math.min(h - 1, y + radius + 1) * w + x];
                    r += ((inC >> 16) & 0xFF) - ((outC >> 16) & 0xFF);
                    g += ((inC >> 8) & 0xFF) - ((outC >> 8) & 0xFF);
                    b += (inC & 0xFF) - (outC & 0xFF);
                }
            }
        }
        bmp.setPixels(pix, 0, w, 0, 0, w, h);
    }
}
