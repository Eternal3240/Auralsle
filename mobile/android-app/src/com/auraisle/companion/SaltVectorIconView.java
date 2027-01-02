package com.auraisle.companion;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RectF;
import android.view.View;

/** 全自绘 Canvas 矢量图标（零系统 Emoji、零字体方块、零白边）。 */
public final class SaltVectorIconView extends View {
    public static final int KIND_CLOSE = 1;
    public static final int KIND_MORE = 2;
    public static final int KIND_AUDIO_SYNC = 3;
    public static final int KIND_PREV = 4;
    public static final int KIND_NEXT = 5;
    public static final int KIND_PLAY = 6;
    public static final int KIND_PAUSE = 7;
    public static final int KIND_LYRICS = 8;
    public static final int KIND_VOL_LOW = 9;
    public static final int KIND_VOL_HIGH = 10;
    public static final int KIND_VOL_MUTE = 11;
    public static final int KIND_TRANSLATE = 12;
    public static final int KIND_ALIGN_LEFT = 13;
    public static final int KIND_ALIGN_CENTER = 14;
    public static final int KIND_CAMERA = 15;
    public static final int KIND_LASER = 16;
    public static final int KIND_SNIPPET = 17;
    public static final int KIND_EYE = 18;
    public static final int KIND_LAPTOP = 19;
    public static final int KIND_LOCK = 20;
    public static final int KIND_PHONE = 21;
    public static final int KIND_BOLT = 22;
    public static final int KIND_MIC = 23;
    public static final int KIND_X = 24;

    private int kind;
    private int tint;
    private final Paint fillP = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint strokeP = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint textP = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Path path = new Path();
    private final RectF rf = new RectF();

    public SaltVectorIconView(Context ctx, int kind, int tint) {
        super(ctx);
        this.kind = kind;
        this.tint = tint;
        fillP.setStyle(Paint.Style.FILL);
        fillP.setColor(tint);
        strokeP.setStyle(Paint.Style.STROKE);
        strokeP.setStrokeCap(Paint.Cap.ROUND);
        strokeP.setStrokeJoin(Paint.Join.ROUND);
        strokeP.setColor(tint);
        textP.setColor(tint);
        textP.setTextAlign(Paint.Align.CENTER);
        textP.setFakeBoldText(true);
    }

    public int getKind() {
        return kind;
    }

    public void setKind(int next) {
        if (this.kind != next) {
            this.kind = next;
            invalidate();
        }
    }

    public void setTint(int color) {
        if (this.tint != color) {
            this.tint = color;
            fillP.setColor(color);
            strokeP.setColor(color);
            textP.setColor(color);
            invalidate();
        }
    }

    @Override
    protected void onDraw(Canvas c) {
        float l = getPaddingLeft(), t = getPaddingTop();
        float w = getWidth() - l - getPaddingRight();
        float h = getHeight() - t - getPaddingBottom();
        float s = Math.min(w, h);
        if (s <= 1f) return;
        float cx = l + w * 0.5f;
        float cy = t + h * 0.5f;
        float r = s * 0.5f;
        strokeP.setStrokeWidth(Math.max(2f, s * 0.105f));
        path.reset();

        switch (kind) {
            case KIND_CLOSE:
                path.moveTo(cx - r * 0.58f, cy - r * 0.25f);
                path.lineTo(cx, cy + r * 0.30f);
                path.lineTo(cx + r * 0.58f, cy - r * 0.25f);
                c.drawPath(path, strokeP);
                break;
            case KIND_MORE: {
                float sw = Math.max(2f, s * 0.095f);
                strokeP.setStrokeWidth(sw);
                for (int i = -1; i <= 1; i++) {
                    float yy = cy + i * r * 0.48f;
                    c.drawLine(cx - r * 0.62f, yy, cx + r * 0.62f, yy, strokeP);
                }
                c.drawCircle(cx + r * 0.22f, cy - r * 0.48f, sw * 0.9f, fillP);
                c.drawCircle(cx - r * 0.28f, cy, sw * 0.9f, fillP);
                c.drawCircle(cx + r * 0.16f, cy + r * 0.48f, sw * 0.9f, fillP);
                break;
            }
            case KIND_PLAY:
                path.moveTo(cx - r * 0.36f, cy - r * 0.62f);
                path.lineTo(cx + r * 0.62f, cy);
                path.lineTo(cx - r * 0.36f, cy + r * 0.62f);
                path.close();
                c.drawPath(path, fillP);
                break;
            case KIND_PAUSE: {
                float bw = r * 0.28f;
                float gap = r * 0.18f;
                float hh = r * 0.58f;
                rf.set(cx - gap - bw, cy - hh, cx - gap, cy + hh);
                c.drawRoundRect(rf, bw * 0.4f, bw * 0.4f, fillP);
                rf.set(cx + gap, cy - hh, cx + gap + bw, cy + hh);
                c.drawRoundRect(rf, bw * 0.4f, bw * 0.4f, fillP);
                break;
            }
            case KIND_PREV:
                rf.set(cx - r * 0.62f, cy - r * 0.48f, cx - r * 0.42f, cy + r * 0.48f);
                c.drawRoundRect(rf, r * 0.08f, r * 0.08f, fillP);
                path.moveTo(cx + r * 0.52f, cy - r * 0.48f);
                path.lineTo(cx - r * 0.32f, cy);
                path.lineTo(cx + r * 0.52f, cy + r * 0.48f);
                path.close();
                c.drawPath(path, fillP);
                break;
            case KIND_NEXT:
                rf.set(cx + r * 0.42f, cy - r * 0.48f, cx + r * 0.62f, cy + r * 0.48f);
                c.drawRoundRect(rf, r * 0.08f, r * 0.08f, fillP);
                path.moveTo(cx - r * 0.52f, cy - r * 0.48f);
                path.lineTo(cx + r * 0.32f, cy);
                path.lineTo(cx - r * 0.52f, cy + r * 0.48f);
                path.close();
                c.drawPath(path, fillP);
                break;
            case KIND_LYRICS:
                strokeP.setStrokeWidth(Math.max(2f, s * 0.09f));
                c.drawLine(cx - r * 0.58f, cy - r * 0.42f, cx + r * 0.58f, cy - r * 0.42f, strokeP);
                c.drawLine(cx - r * 0.58f, cy, cx + r * 0.34f, cy, strokeP);
                c.drawLine(cx - r * 0.58f, cy + r * 0.42f, cx + r * 0.48f, cy + r * 0.42f, strokeP);
                break;
            case KIND_AUDIO_SYNC: {
                // 1:1 复刻 PC 灵屿音乐岛 draw_audio_share_airplay（双同心圆弧 + 中心空心环 + 底部弧底三角）
                float u = (r * 0.88f) / 5.85f;
                float ocX = cx;
                float ocY = cy - 0.15f * u;
                float[] arcRadii = {5.75f, 3.85f};
                float[] arcWidths = {1.35f, 1.30f};
                for (int i = 0; i < arcRadii.length; i++) {
                    float ar = arcRadii[i] * u;
                    strokeP.setStrokeWidth(Math.max(1.5f, arcWidths[i] * u));
                    rf.set(ocX - ar, ocY - ar, ocX + ar, ocY + ar);
                    c.drawArc(rf, 132f, 276f, false, strokeP);
                }
                strokeP.setStrokeWidth(Math.max(1.5f, 1.25f * u));
                c.drawCircle(ocX, ocY, 1.65f * u, strokeP);
                path.moveTo(cx, cy + 1.65f * u);
                path.lineTo(cx + 3.15f * u, cy + 5.65f * u);
                for (int i = 1; i <= 6; i++) {
                    float tNorm = i / 7f;
                    double ang = Math.toRadians(38.0 + 104.0 * tNorm);
                    path.lineTo(ocX + 5.85f * u * (float) Math.cos(ang),
                            ocY + 5.85f * u * (float) Math.sin(ang));
                }
                path.lineTo(cx - 3.15f * u, cy + 5.65f * u);
                path.close();
                c.drawPath(path, fillP);
                break;
            }
            case KIND_VOL_LOW:
            case KIND_VOL_HIGH:
            case KIND_VOL_MUTE:
                path.moveTo(cx - r * 0.62f, cy - r * 0.24f);
                path.lineTo(cx - r * 0.28f, cy - r * 0.24f);
                path.lineTo(cx + r * 0.08f, cy - r * 0.54f);
                path.lineTo(cx + r * 0.08f, cy + r * 0.54f);
                path.lineTo(cx - r * 0.28f, cy + r * 0.24f);
                path.lineTo(cx - r * 0.62f, cy + r * 0.24f);
                path.close();
                c.drawPath(path, fillP);
                strokeP.setStrokeWidth(Math.max(1.8f, s * 0.095f));
                if (kind == KIND_VOL_MUTE) {
                    c.drawLine(cx + r * 0.24f, cy - r * 0.26f, cx + r * 0.64f, cy + r * 0.26f, strokeP);
                    c.drawLine(cx + r * 0.64f, cy - r * 0.26f, cx + r * 0.24f, cy + r * 0.26f, strokeP);
                } else {
                    rf.set(cx - r * 0.08f, cy - r * 0.30f, cx + r * 0.36f, cy + r * 0.30f);
                    c.drawArc(rf, -52f, 104f, false, strokeP);
                    if (kind == KIND_VOL_HIGH) {
                        rf.set(cx - r * 0.08f, cy - r * 0.56f, cx + r * 0.66f, cy + r * 0.56f);
                        c.drawArc(rf, -55f, 110f, false, strokeP);
                    }
                }
                break;
            case KIND_TRANSLATE: {
                textP.setTextSize(s * 0.68f);
                Paint.FontMetrics fm = textP.getFontMetrics();
                float baseY = cy - (fm.ascent + fm.descent) * 0.5f;
                c.drawText("译", cx, baseY, textP);
                break;
            }
            case KIND_ALIGN_LEFT:
                strokeP.setStrokeWidth(Math.max(2f, s * 0.09f));
                c.drawLine(cx - r * 0.58f, cy - r * 0.42f, cx + r * 0.58f, cy - r * 0.42f, strokeP);
                c.drawLine(cx - r * 0.58f, cy, cx + r * 0.22f, cy, strokeP);
                c.drawLine(cx - r * 0.58f, cy + r * 0.42f, cx + r * 0.46f, cy + r * 0.42f, strokeP);
                break;
            case KIND_ALIGN_CENTER:
                strokeP.setStrokeWidth(Math.max(2f, s * 0.09f));
                c.drawLine(cx - r * 0.56f, cy - r * 0.42f, cx + r * 0.56f, cy - r * 0.42f, strokeP);
                c.drawLine(cx - r * 0.34f, cy, cx + r * 0.34f, cy, strokeP);
                c.drawLine(cx - r * 0.48f, cy + r * 0.42f, cx + r * 0.48f, cy + r * 0.42f, strokeP);
                break;
            case KIND_CAMERA:
                strokeP.setStrokeWidth(Math.max(1.8f, s * 0.09f));
                rf.set(cx - r * 0.68f, cy - r * 0.34f, cx + r * 0.68f, cy + r * 0.56f);
                c.drawRoundRect(rf, r * 0.16f, r * 0.16f, strokeP);
                path.moveTo(cx - r * 0.30f, cy - r * 0.34f);
                path.lineTo(cx - r * 0.18f, cy - r * 0.54f);
                path.lineTo(cx + r * 0.18f, cy - r * 0.54f);
                path.lineTo(cx + r * 0.30f, cy - r * 0.34f);
                c.drawPath(path, strokeP);
                c.drawCircle(cx, cy + r * 0.11f, r * 0.24f, strokeP);
                break;
            case KIND_LASER:
                strokeP.setStrokeWidth(Math.max(1.8f, s * 0.09f));
                c.drawCircle(cx, cy, r * 0.60f, strokeP);
                c.drawCircle(cx, cy, r * 0.18f, fillP);
                c.drawLine(cx, cy - r * 0.80f, cx, cy - r * 0.42f, strokeP);
                c.drawLine(cx, cy + r * 0.42f, cx, cy + r * 0.80f, strokeP);
                c.drawLine(cx - r * 0.80f, cy, cx - r * 0.42f, cy, strokeP);
                c.drawLine(cx + r * 0.42f, cy, cx + r * 0.80f, cy, strokeP);
                break;
            case KIND_SNIPPET:
                strokeP.setStrokeWidth(Math.max(1.8f, s * 0.088f));
                rf.set(cx - r * 0.50f, cy - r * 0.52f, cx + r * 0.50f, cy + r * 0.62f);
                c.drawRoundRect(rf, r * 0.14f, r * 0.14f, strokeP);
                rf.set(cx - r * 0.24f, cy - r * 0.66f, cx + r * 0.24f, cy - r * 0.40f);
                c.drawRoundRect(rf, r * 0.08f, r * 0.08f, fillP);
                c.drawLine(cx - r * 0.26f, cy - r * 0.06f, cx + r * 0.26f, cy - r * 0.06f, strokeP);
                c.drawLine(cx - r * 0.26f, cy + r * 0.24f, cx + r * 0.14f, cy + r * 0.24f, strokeP);
                break;
            case KIND_EYE:
                strokeP.setStrokeWidth(Math.max(1.8f, s * 0.09f));
                path.moveTo(cx - r * 0.72f, cy);
                path.quadTo(cx, cy - r * 0.68f, cx + r * 0.72f, cy);
                path.quadTo(cx, cy + r * 0.68f, cx - r * 0.72f, cy);
                path.close();
                c.drawPath(path, strokeP);
                c.drawCircle(cx, cy, r * 0.20f, fillP);
                break;
            case KIND_LAPTOP:
                strokeP.setStrokeWidth(Math.max(1.8f, s * 0.09f));
                rf.set(cx - r * 0.58f, cy - r * 0.48f, cx + r * 0.58f, cy + r * 0.26f);
                c.drawRoundRect(rf, r * 0.12f, r * 0.12f, strokeP);
                c.drawLine(cx - r * 0.74f, cy + r * 0.46f, cx + r * 0.74f, cy + r * 0.46f, strokeP);
                break;
            case KIND_LOCK:
                strokeP.setStrokeWidth(Math.max(1.8f, s * 0.095f));
                rf.set(cx - r * 0.52f, cy - r * 0.12f, cx + r * 0.52f, cy + r * 0.62f);
                c.drawRoundRect(rf, r * 0.14f, r * 0.14f, strokeP);
                rf.set(cx - r * 0.30f, cy - r * 0.62f, cx + r * 0.30f, cy + r * 0.10f);
                c.drawArc(rf, 180f, 180f, false, strokeP);
                c.drawCircle(cx, cy + r * 0.24f, r * 0.10f, fillP);
                break;
            case KIND_PHONE:
                strokeP.setStrokeWidth(Math.max(1.8f, s * 0.09f));
                rf.set(cx - r * 0.42f, cy - r * 0.66f, cx + r * 0.42f, cy + r * 0.66f);
                c.drawRoundRect(rf, r * 0.16f, r * 0.16f, strokeP);
                c.drawCircle(cx, cy + r * 0.42f, r * 0.07f, fillP);
                break;
            case KIND_BOLT:
                path.moveTo(cx + r * 0.12f, cy - r * 0.68f);
                path.lineTo(cx - r * 0.44f, cy + r * 0.08f);
                path.lineTo(cx - r * 0.04f, cy + r * 0.08f);
                path.lineTo(cx - r * 0.16f, cy + r * 0.68f);
                path.lineTo(cx + r * 0.44f, cy - r * 0.12f);
                path.lineTo(cx + r * 0.04f, cy - r * 0.12f);
                path.close();
                c.drawPath(path, fillP);
                break;
            case KIND_MIC:
                strokeP.setStrokeWidth(Math.max(1.8f, s * 0.095f));
                rf.set(cx - r * 0.27f, cy - r * 0.70f, cx + r * 0.27f, cy + r * 0.08f);
                c.drawRoundRect(rf, r * 0.27f, r * 0.27f, fillP);
                rf.set(cx - r * 0.50f, cy - r * 0.34f, cx + r * 0.50f, cy + r * 0.34f);
                c.drawArc(rf, 0f, 180f, false, strokeP);
                c.drawLine(cx, cy + r * 0.34f, cx, cy + r * 0.68f, strokeP);
                c.drawLine(cx - r * 0.32f, cy + r * 0.68f, cx + r * 0.32f, cy + r * 0.68f, strokeP);
                break;
            case KIND_X: {
                strokeP.setStrokeWidth(Math.max(1.8f, s * 0.11f));
                float k = r * 0.44f;
                c.drawLine(cx - k, cy - k, cx + k, cy + k, strokeP);
                c.drawLine(cx + k, cy - k, cx - k, cy + k, strokeP);
                break;
            }
            default:
                break;
        }
    }
}
