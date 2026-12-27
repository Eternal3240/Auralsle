package com.auraisle.companion;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.RectF;
import android.view.View;

/**
 * 纤细圆角性能指标进度条（U3）：支持负载/温度语义色自动映射。
 */
public final class MetricProgressView extends View {
    private final Paint trackPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint fillPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final RectF rect = new RectF();
    private float targetPct = 0f;
    private float drawPct = 0f;
    private int fillColor = 0xFF34D399;

    public MetricProgressView(Context ctx, int trackColor) {
        super(ctx);
        trackPaint.setColor(trackColor);
        fillPaint.setColor(fillColor);
    }

    public void setTrackColor(int trackColor) {
        trackPaint.setColor(trackColor);
        invalidate();
    }

    public void setValue(float pct, int color) {
        float clamped = Math.max(0f, Math.min(100f, pct));
        this.fillColor = color;
        fillPaint.setColor(color);
        if (Math.abs(clamped - targetPct) > 0.5f || Math.abs(clamped - drawPct) > 0.5f) {
            targetPct = clamped;
            drawPct = clamped;
            invalidate();
        }
    }

    public static int colorForMetric(float pct, float tempC, boolean isDark) {
        if (tempC >= 82f || pct >= 88f) return isDark ? 0xFFF87171 : 0xFFDC2626;
        if (tempC >= 70f || pct >= 68f) return isDark ? 0xFFFBBF24 : 0xFFD97706;
        if (pct >= 40f) return isDark ? 0xFF60A5FA : 0xFF2563EB;
        return isDark ? 0xFF34D399 : 0xFF059669;
    }

    @Override
    protected void onDraw(Canvas canvas) {
        int w = getWidth();
        int h = getHeight();
        if (w <= 0 || h <= 0) return;
        float r = h * 0.5f;
        rect.set(0f, 0f, w, h);
        canvas.drawRoundRect(rect, r, r, trackPaint);
        float fw = w * (drawPct / 100f);
        if (fw > 1f) {
            rect.set(0f, 0f, Math.max(h, Math.min(w, fw)), h);
            canvas.drawRoundRect(rect, r, r, fillPaint);
        }
    }
}
