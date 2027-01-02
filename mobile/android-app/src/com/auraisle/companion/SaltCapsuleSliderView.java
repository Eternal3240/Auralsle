package com.auraisle.companion;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.RectF;
import android.view.HapticFeedbackConstants;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewConfiguration;

/** 椒盐无圆球胶囊滑条：静止极细，拖动平滑加粗，支持绝对定位或相对增减拖动。 */
public final class SaltCapsuleSliderView extends View {
    public interface Listener {
        void onScrubStart();
        void onScrubChanged(long progress, float thumbXRatio);
        void onScrubEnd(long progress);
    }

    private final float idleH;
    private final float activeH;
    private final int touchSlop;
    private final Paint trackP = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint fillP = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final RectF rect = new RectF();
    private long max = 100L;
    private long progress = 0L;
    private float activeFrac = 0f;
    private boolean scrubbing = false;
    private boolean relativeDrag = false;
    private boolean verticalAbort = false;
    private float downX = 0f, downY = 0f, dragAnchorX = 0f;
    private long dragStartProgress = 0L;
    private int lastTickBucket = -1;
    private Listener listener;

    public SaltCapsuleSliderView(Context ctx, float idleDp, float activeDp, int trackCol, int fillCol) {
        super(ctx);
        float d = ctx.getResources().getDisplayMetrics().density;
        idleH = idleDp * d;
        activeH = activeDp * d;
        touchSlop = ViewConfiguration.get(ctx).getScaledTouchSlop();
        trackP.setColor(trackCol);
        fillP.setColor(fillCol);
    }

    public void setRelativeDrag(boolean enabled) {
        this.relativeDrag = enabled;
    }

    public void setListener(Listener l) {
        this.listener = l;
    }

    public void setColors(int trackCol, int fillCol) {
        if (trackP.getColor() != trackCol || fillP.getColor() != fillCol) {
            trackP.setColor(trackCol);
            fillP.setColor(fillCol);
            invalidate();
        }
    }

    public void setMax(long m) {
        long next = Math.max(1L, m);
        if (this.max != next) {
            this.max = next;
            if (progress > max) progress = max;
            invalidate();
        }
    }

    public long getMax() {
        return max;
    }

    public void setProgress(long p) {
        long next = Math.max(0L, Math.min(max, p));
        if (this.progress != next) {
            this.progress = next;
            invalidate();
        }
    }

    public long getProgress() {
        return progress;
    }

    public boolean isScrubbing() {
        return scrubbing;
    }

    @Override
    protected void onDraw(Canvas canvas) {
        float target = scrubbing ? 1f : 0f;
        if (Math.abs(target - activeFrac) > 0.01f) {
            activeFrac += (target - activeFrac) * 0.25f;
            postInvalidateOnAnimation();
        } else {
            activeFrac = target;
        }
        float w = getWidth();
        float cy = getHeight() * 0.5f;
        float h = idleH + (activeH - idleH) * activeFrac;
        float r = h * 0.5f;
        rect.set(0f, cy - r, w, cy + r);
        canvas.drawRoundRect(rect, r, r, trackP);
        float frac = Math.max(0f, Math.min(1f, progress / (float) max));
        if (frac > 0.002f) {
            rect.set(0f, cy - r, Math.max(h, w * frac), cy + r);
            canvas.drawRoundRect(rect, r, r, fillP);
        }
    }

    @Override
    public boolean onTouchEvent(MotionEvent ev) {
        if (!isEnabled()) return false;
        float w = Math.max(1f, getWidth());
        if (relativeDrag) {
            float x = ev.getX();
            float y = ev.getY();
            switch (ev.getActionMasked()) {
                case MotionEvent.ACTION_DOWN:
                    downX = x;
                    downY = y;
                    dragStartProgress = progress;
                    scrubbing = false;
                    verticalAbort = false;
                    return true;
                case MotionEvent.ACTION_MOVE:
                    if (verticalAbort) return false;
                    if (!scrubbing) {
                        float dx = Math.abs(x - downX);
                        float dy = Math.abs(y - downY);
                        if (dy > touchSlop && dy > dx * 1.15f) {
                            verticalAbort = true;
                            return false;
                        }
                        if (dx > touchSlop && dx >= dy) {
                            scrubbing = true;
                            dragAnchorX = x;
                            lastTickBucket = (int) ((progress * 10L) / Math.max(1L, max));
                            if (getParent() != null) getParent().requestDisallowInterceptTouchEvent(true);
                            performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
                            if (listener != null) listener.onScrubStart();
                        }
                        return true;
                    }
                    long delta = Math.round(((x - dragAnchorX) / Math.max(1f, w * 0.88f)) * max);
                    long nextRel = Math.max(0L, Math.min(max, dragStartProgress + delta));
                    if (nextRel != progress) {
                        progress = nextRel;
                        int bucket = (int) ((progress * 10L) / Math.max(1L, max));
                        if (bucket != lastTickBucket) {
                            lastTickBucket = bucket;
                            performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
                        }
                        if (listener != null) listener.onScrubChanged(progress, progress / (float) max);
                        invalidate();
                    }
                    return true;
                case MotionEvent.ACTION_UP:
                case MotionEvent.ACTION_CANCEL:
                    if (scrubbing) {
                        scrubbing = false;
                        if (getParent() != null) getParent().requestDisallowInterceptTouchEvent(false);
                        if (listener != null) listener.onScrubEnd(progress);
                        invalidate();
                    }
                    return true;
                default:
                    return false;
            }
        }
        float frac = Math.max(0f, Math.min(1f, ev.getX() / w));
        long next = Math.round(frac * max);
        switch (ev.getActionMasked()) {
            case MotionEvent.ACTION_DOWN:
                scrubbing = true;
                progress = next;
                if (getParent() != null) getParent().requestDisallowInterceptTouchEvent(true);
                if (listener != null) {
                    listener.onScrubStart();
                    listener.onScrubChanged(progress, frac);
                }
                invalidate();
                return true;
            case MotionEvent.ACTION_MOVE:
                progress = next;
                if (listener != null) listener.onScrubChanged(progress, frac);
                invalidate();
                return true;
            case MotionEvent.ACTION_UP:
            case MotionEvent.ACTION_CANCEL:
                scrubbing = false;
                progress = next;
                if (getParent() != null) getParent().requestDisallowInterceptTouchEvent(false);
                if (listener != null) listener.onScrubEnd(progress);
                invalidate();
                return true;
            default:
                return false;
        }
    }
}
