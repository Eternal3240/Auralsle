package com.auraisle.companion;

import android.animation.ValueAnimator;
import android.content.Context;
import android.graphics.Canvas;
import android.graphics.LinearGradient;
import android.graphics.Paint;
import android.graphics.RectF;
import android.graphics.Shader;
import android.view.View;
import android.view.animation.LinearInterpolator;

/** 轻量流光骨架屏占位条（扫描/拉取电脑状态时替代空白）。 */
public final class SkeletonView extends View {
    private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final RectF rect = new RectF();
    private final float rad;
    private final int baseCol;
    private final int hiCol;
    private ValueAnimator anim;
    private float phase = 0f;

    public SkeletonView(Context ctx, boolean isDark, int radiusDp) {
        super(ctx);
        this.rad = radiusDp * ctx.getResources().getDisplayMetrics().density;
        this.baseCol = isDark ? 0xFF232B39 : 0xFFE2E8F0;
        this.hiCol = isDark ? 0xFF334155 : 0xFFF1F5F9;
    }

    @Override
    protected void onAttachedToWindow() {
        super.onAttachedToWindow();
        if (anim == null) {
            anim = ValueAnimator.ofFloat(-1f, 2f);
            anim.setDuration(1250);
            anim.setRepeatCount(ValueAnimator.INFINITE);
            anim.setInterpolator(new LinearInterpolator());
            anim.addUpdateListener(a -> {
                phase = (float) a.getAnimatedValue();
                if (isShown()) invalidate();
            });
            anim.start();
        }
    }

    @Override
    protected void onDetachedFromWindow() {
        if (anim != null) {
            anim.cancel();
            anim = null;
        }
        super.onDetachedFromWindow();
    }

    @Override
    protected void onDraw(Canvas canvas) {
        int w = getWidth(), h = getHeight();
        if (w <= 0 || h <= 0) return;
        float x0 = phase * w;
        paint.setShader(new LinearGradient(x0 - w * 0.4f, 0, x0 + w * 0.4f, 0,
                new int[]{baseCol, hiCol, baseCol}, null, Shader.TileMode.CLAMP));
        rect.set(0, 0, w, h);
        canvas.drawRoundRect(rect, rad, rad, paint);
    }
}
