package com.auraisle.companion;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RectF;
import android.graphics.Typeface;
import android.graphics.drawable.Drawable;
import android.view.HapticFeedbackConstants;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewConfiguration;

/**
 * 相对拖动胶囊滑条（RelativeCapsuleSliderView）：
 * - iOS / ColorOS 控制中心质感，支持按住任意位置左右相对拖动增减，绝不「点到哪里就跳到哪里」。
 * - 拖动时胶囊微幅鼓起并带边界/每 10% 细腻震动刻度；纵向滑动自动让位给 ScrollView 滚屏。
 * - 点击左侧图标热区（不拖动）可触发回调（如一键静音/取消静音）。
 */
public final class RelativeCapsuleSliderView extends View {
    public interface OnSlideListener {
        void onChange(int value, boolean fromUser);
        void onCommit(int value);
    }

    private final float density;
    private final int touchSlop;
    private final Paint trackPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint fillPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint rimPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint titlePaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint pctPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final RectF capRect = new RectF();
    private final RectF fillRect = new RectF();
    private final Path clipPath = new Path();

    private int maxValue = 100;
    private int value = 50;
    private int accentColor = 0xFF2B8CFF;
    private int trackColor = 0xFF1E2634;
    private int strokeColor = 0x22FFFFFF;
    private int inkColor = 0xFFF3F6FB;
    private int dimColor = 0xFF8F9EB2;
    private String titleLabel = "";
    private Drawable icon;
    private int iconTint = 0xFFF3F6FB;
    private boolean muted = false;
    private boolean subtleStyle = false;

    private boolean dragging = false;
    private boolean verticalAbort = false;
    private boolean onIcon = false;
    private float downX = 0f, downY = 0f;
    private float dragAnchorX = 0f;
    private int dragStartVal = 50;
    private int lastTickBucket = 5;
    private float swell = 0f;

    private OnSlideListener slideListener;
    private Runnable iconClickListener;

    public RelativeCapsuleSliderView(Context ctx) {
        super(ctx);
        this.density = ctx.getResources().getDisplayMetrics().density;
        this.touchSlop = ViewConfiguration.get(ctx).getScaledTouchSlop();
        rimPaint.setStyle(Paint.Style.STROKE);
        rimPaint.setStrokeWidth(Math.max(1f, density));
        titlePaint.setTextSize(12.5f * density);
        titlePaint.setTypeface(Typeface.DEFAULT_BOLD);
        pctPaint.setTextSize(12.5f * density);
        pctPaint.setTypeface(Typeface.DEFAULT_BOLD);
        pctPaint.setTextAlign(Paint.Align.RIGHT);
        pctPaint.setFontFeatureSettings("tnum");
    }

    public void configureColors(int accent, int track, int stroke, int ink, int dim) {
        this.accentColor = accent;
        this.trackColor = track;
        this.strokeColor = stroke;
        this.inkColor = ink;
        this.dimColor = dim;
        invalidate();
    }

    public void setTitle(String title) {
        this.titleLabel = title == null ? "" : title;
        invalidate();
    }

    public void setIconResource(int resId, int tintColor) {
        try {
            Drawable d = getContext().getDrawable(resId);
            this.icon = d != null ? d.mutate() : null;
        } catch (Throwable ignored) {
            this.icon = null;
        }
        this.iconTint = tintColor;
        invalidate();
    }

    public void setMuted(boolean muted) {
        this.muted = muted;
        invalidate();
    }

    /** 极简半透明纤细模式（仅播放页底部音量条使用，避免厚重色块突兀）。 */
    public void setSubtleStyle(boolean subtle) {
        if (this.subtleStyle != subtle) {
            this.subtleStyle = subtle;
            float ts = (subtle ? 11.5f : 12.5f) * density;
            titlePaint.setTextSize(ts);
            pctPaint.setTextSize(ts);
            requestLayout();
            invalidate();
        }
    }

    public void setAccentColor(int color) {
        this.accentColor = color;
        invalidate();
    }

    public void setMaxValue(int max) {
        int nextMax = Math.max(1, max);
        if (nextMax != maxValue) {
            maxValue = nextMax;
            value = Math.max(0, Math.min(maxValue, value));
            lastTickBucket = value / 10;
            invalidate();
        }
    }

    public int getMaxValue() {
        return maxValue;
    }

    public void setValue(int v) {
        if (dragging) return;
        int clamped = Math.max(0, Math.min(maxValue, v));
        if (clamped != value) {
            value = clamped;
            lastTickBucket = clamped / 10;
            invalidate();
        }
    }

    public int getValue() {
        return value;
    }

    public boolean isDragging() {
        return dragging;
    }

    public void setOnSlideListener(OnSlideListener l) {
        this.slideListener = l;
    }

    public void setOnIconClickListener(Runnable r) {
        this.iconClickListener = r;
    }

    @Override
    protected void onMeasure(int widthMeasureSpec, int heightMeasureSpec) {
        int desiredH = Math.round((subtleStyle ? 32f : 42f) * density);
        int h = resolveSize(desiredH, heightMeasureSpec);
        int w = MeasureSpec.getSize(widthMeasureSpec);
        setMeasuredDimension(w, h);
    }

    @Override
    public boolean onTouchEvent(MotionEvent ev) {
        int act = ev.getActionMasked();
        float x = ev.getX();
        float y = ev.getY();

        if (act == MotionEvent.ACTION_DOWN) {
            downX = x;
            downY = y;
            dragStartVal = value;
            dragging = false;
            verticalAbort = false;
            onIcon = x < (subtleStyle ? 38f : 44f) * density;
            return true;
        } else if (act == MotionEvent.ACTION_MOVE) {
            if (verticalAbort) return false;
            if (!dragging) {
                float adx = Math.abs(x - downX);
                float ady = Math.abs(y - downY);
                if (ady > touchSlop && ady > adx * 1.1f) {
                    verticalAbort = true;
                    return false;
                }
                if (adx > touchSlop * 0.7f && adx > ady * 1.15f) {
                    dragging = true;
                    dragAnchorX = x;
                    dragStartVal = value;
                    lastTickBucket = value / 10;
                    if (getParent() != null) getParent().requestDisallowInterceptTouchEvent(true);
                    performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
                    postInvalidateOnAnimation();
                }
            }
            if (dragging) {
                float usable = Math.max(120f * density, getWidth() - 24f * density);
                int next = Math.max(0, Math.min(maxValue, Math.round(dragStartVal + ((x - dragAnchorX) / usable) * maxValue)));
                if (next != value) {
                    value = next;
                    int bucket = next / 10;
                    if (next == 0 || next == maxValue || (maxValue > 100 && next == 100) || bucket != lastTickBucket) {
                        lastTickBucket = bucket;
                        performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
                    }
                    if (slideListener != null) slideListener.onChange(next, true);
                    invalidate();
                }
            }
            return true;
        } else if (act == MotionEvent.ACTION_UP || act == MotionEvent.ACTION_CANCEL) {
            if (dragging) {
                dragging = false;
                if (slideListener != null) slideListener.onCommit(value);
                postInvalidateOnAnimation();
            } else if (act == MotionEvent.ACTION_UP && onIcon && iconClickListener != null
                    && Math.hypot(x - downX, y - downY) < touchSlop) {
                performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
                iconClickListener.run();
            }
            verticalAbort = false;
            onIcon = false;
            return true;
        }
        return true;
    }

    @Override
    protected void onDraw(Canvas canvas) {
        int w = getWidth(), h = getHeight();
        if (w <= 0 || h <= 0) return;

        float targetSwell = dragging ? 1f : 0f;
        if (Math.abs(targetSwell - swell) > 0.01f) {
            swell += (targetSwell - swell) * 0.28f;
            postInvalidateOnAnimation();
        } else {
            swell = targetSwell;
        }

        float baseCapH = subtleStyle
                ? Math.min(26f * density, Math.max(22f * density, h - 6f * density))
                : Math.min(34f * density, Math.max(26f * density, h - 8f * density));
        float capH = Math.min(h - 2f * density, baseCapH + (subtleStyle ? 3.0f : 4.0f) * density * swell);
        float top = (h - capH) * 0.5f;
        float bot = top + capH;
        float rad = capH * 0.5f;

        capRect.set(0.5f * density, top, w - 0.5f * density, bot);
        trackPaint.setColor(trackColor);
        canvas.drawRoundRect(capRect, rad, rad, trackPaint);

        // 填充进度
        int fillAlpha = subtleStyle
                ? (muted ? 0x26 : (dragging ? 0x7A : 0x52))
                : (muted ? 0x45 : (dragging ? 0xF2 : 0xD8));
        int activeFill = Color.argb(fillAlpha, Color.red(accentColor), Color.green(accentColor), Color.blue(accentColor));
        float fw = capRect.width() * (value / (float) maxValue);
        if (fw > 1f) {
            clipPath.reset();
            clipPath.addRoundRect(capRect, rad, rad, Path.Direction.CW);
            canvas.save();
            canvas.clipPath(clipPath);
            fillRect.set(capRect.left, capRect.top, capRect.left + fw, capRect.bottom);
            fillPaint.setColor(activeFill);
            canvas.drawRect(fillRect, fillPaint);
            canvas.restore();
        }

        // 细边高光（strokeColor 透明时零静止外描边）
        int rimCol = dragging
                ? Color.argb(0x66, Color.red(accentColor), Color.green(accentColor), Color.blue(accentColor))
                : strokeColor;
        if (Color.alpha(rimCol) > 0) {
            rimPaint.setColor(rimCol);
            canvas.drawRoundRect(capRect, rad, rad, rimPaint);
        }

        // 填充过亮时自动切换深墨字，保证清晰对比度（subtleStyle 为半透明填充，始终维持主题前景色）
        double fillLum = 0.299 * Color.red(accentColor) + 0.587 * Color.green(accentColor) + 0.114 * Color.blue(accentColor);
        int onFillInk = fillLum >= 180.0 ? 0xFF0F172A : Color.WHITE;

        // 左侧图标 + 标题（填充超过对应位置时自动切高对比色）
        float midY = (top + bot) * 0.5f;
        float textX = (subtleStyle ? 12f : 14f) * density;
        if (icon != null) {
            int icSize = Math.round((subtleStyle ? 15f : 17f) * density);
            int icL = Math.round((subtleStyle ? 11f : 13f) * density);
            int icT = Math.round(midY - icSize * 0.5f);
            boolean overFill = !subtleStyle && !muted && fw > icL + icSize * 0.5f;
            icon.setBounds(icL, icT, icL + icSize, icT + icSize);
            icon.setTint(overFill ? onFillInk : iconTint);
            icon.draw(canvas);
            textX = (subtleStyle ? 31f : 36f) * density;
        }
        if (!titleLabel.isEmpty()) {
            boolean overFill = !subtleStyle && !muted && fw > textX + 18f * density;
            titlePaint.setColor(overFill ? onFillInk : inkColor);
            Paint.FontMetrics fm = titlePaint.getFontMetrics();
            canvas.drawText(titleLabel, textX, midY - (fm.ascent + fm.descent) * 0.5f, titlePaint);
        }

        // 右侧等宽百分比
        boolean pctOverFill = !subtleStyle && !muted && fw > w - 34f * density;
        pctPaint.setColor(pctOverFill ? onFillInk : (muted ? dimColor : inkColor));
        Paint.FontMetrics pfm = pctPaint.getFontMetrics();
        canvas.drawText(muted ? "静音" : (value + "%"), w - (subtleStyle ? 12f : 14f) * density, midY - (pfm.ascent + pfm.descent) * 0.5f, pctPaint);
    }
}
