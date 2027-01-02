package com.auraisle.companion;

import android.content.Context;
import android.view.Choreographer;
import android.view.MotionEvent;
import android.view.VelocityTracker;
import android.view.View;
import android.view.ViewConfiguration;
import android.view.ViewGroup;

/**
 * 原生手势跟手 + 临界阻尼弹簧滑动分页器（无 AndroidX 依赖）。
 * 实时回调连续页码 pos (0.0 .. pageCount-1)，驱动底部毛玻璃胶囊滑块 1:1 跟手。
 */
public final class SpringPagerLayout extends ViewGroup {
    public interface OnPageListener {
        void onScroll(float pagePos);
        void onPageSelected(int index);
    }

    private final int touchSlop;
    private final int minFlingVel;
    private OnPageListener listener;
    private int currentPage = 0;
    private float currentPos = 0f;
    private float targetPos = 0f;
    private float velocity = 0f;
    private boolean springActive = false;
    private long lastFrameNs = 0L;

    private boolean dragging = false;
    private boolean childBlocked = false;
    private float downX, downY, lastX;
    private VelocityTracker vt;

    private final Choreographer.FrameCallback frameCb = new Choreographer.FrameCallback() {
        @Override
        public void doFrame(long frameTimeNanos) {
            if (!springActive) return;
            float dt = lastFrameNs == 0L ? (1f / 60f) : Math.min(0.032f, (frameTimeNanos - lastFrameNs) / 1_000_000_000f);
            lastFrameNs = frameTimeNanos;
            // Critically damped spring (stiffness = 380, dampingRatio = 0.86)
            float stiffness = 380f;
            float damping = 2f * 0.86f * (float) Math.sqrt(stiffness);
            float disp = currentPos - targetPos;
            float accel = -stiffness * disp - damping * velocity;
            velocity += accel * dt;
            currentPos += velocity * dt;
            if (Math.abs(disp) < 0.002f && Math.abs(velocity) < 0.01f) {
                currentPos = targetPos;
                velocity = 0f;
                springActive = false;
            }
            applyScroll();
            if (springActive) {
                Choreographer.getInstance().postFrameCallback(this);
            }
        }
    };

    public SpringPagerLayout(Context ctx) {
        super(ctx);
        ViewConfiguration vc = ViewConfiguration.get(ctx);
        touchSlop = vc.getScaledTouchSlop();
        minFlingVel = vc.getScaledMinimumFlingVelocity() * 3;
    }

    public void setOnPageListener(OnPageListener l) {
        this.listener = l;
    }

    public int getCurrentPage() {
        return currentPage;
    }

    public void setCurrentPage(int idx, boolean animate) {
        int count = Math.max(1, getChildCount());
        int clamped = Math.max(0, Math.min(count - 1, idx));
        boolean changed = clamped != currentPage;
        currentPage = clamped;
        targetPos = clamped;
        if (!animate || Math.abs(currentPos - clamped) < 0.002f) {
            springActive = false;
            currentPos = clamped;
            velocity = 0f;
            applyScroll();
        } else {
            startSpring();
        }
        if (changed && listener != null) {
            listener.onPageSelected(clamped);
        }
    }

    /** 供底部可拖动玻璃胶囊实时翻页预览（严格夹紧页码边界）。 */
    public void scrubToPosition(float pos) {
        int count = Math.max(1, getChildCount());
        springActive = false;
        velocity = 0f;
        currentPos = Math.max(0f, Math.min(count - 1, pos));
        applyScroll();
    }

    /** 底部胶囊松手后带初速度弹簧吸附至目标页。 */
    public void settleFromScrub(int idx, float pageVelocity) {
        int count = Math.max(1, getChildCount());
        int clamped = Math.max(0, Math.min(count - 1, idx));
        boolean changed = clamped != currentPage;
        currentPage = clamped;
        targetPos = clamped;
        velocity = Math.max(-10f, Math.min(10f, pageVelocity));
        startSpring();
        if (changed && listener != null) {
            listener.onPageSelected(clamped);
        }
    }

    private void startSpring() {
        lastFrameNs = 0L;
        if (!springActive) {
            springActive = true;
            Choreographer.getInstance().postFrameCallback(frameCb);
        }
    }

    private void applyScroll() {
        int w = getWidth();
        if (w > 0) {
            scrollTo(Math.round(currentPos * w), 0);
        }
        if (listener != null) {
            listener.onScroll(currentPos);
        }
    }

    @Override
    protected void onMeasure(int widthMeasureSpec, int heightMeasureSpec) {
        int w = MeasureSpec.getSize(widthMeasureSpec);
        int h = MeasureSpec.getSize(heightMeasureSpec);
        setMeasuredDimension(w, h);
        int cw = MeasureSpec.makeMeasureSpec(w, MeasureSpec.EXACTLY);
        int ch = MeasureSpec.makeMeasureSpec(h, MeasureSpec.EXACTLY);
        for (int i = 0; i < getChildCount(); i++) {
            getChildAt(i).measure(cw, ch);
        }
    }

    @Override
    protected void onLayout(boolean changed, int l, int t, int r, int b) {
        int w = r - l;
        int h = b - t;
        for (int i = 0; i < getChildCount(); i++) {
            getChildAt(i).layout(i * w, 0, (i + 1) * w, h);
        }
        applyScroll();
    }

    private boolean childCanConsumeHorizontal(View v, int x, int y) {
        if (v instanceof TouchpadView
                || v instanceof PetMoodOrbView
                || v instanceof RelativeCapsuleSliderView
                || v instanceof MusicIslandWaveProgressView
                || v instanceof android.widget.SeekBar) {
            return true;
        }
        if (v instanceof ViewGroup) {
            ViewGroup vg = (ViewGroup) v;
            for (int i = vg.getChildCount() - 1; i >= 0; i--) {
                View c = vg.getChildAt(i);
                if (c.getVisibility() != VISIBLE) continue;
                int cx = x - c.getLeft() + vg.getScrollX();
                int cy = y - c.getTop() + vg.getScrollY();
                if (cx >= 0 && cx < c.getWidth() && cy >= 0 && cy < c.getHeight()) {
                    if (childCanConsumeHorizontal(c, cx, cy)) return true;
                }
            }
        }
        return false;
    }

    @Override
    public boolean onInterceptTouchEvent(MotionEvent ev) {
        int act = ev.getActionMasked();
        if (act == MotionEvent.ACTION_DOWN) {
            downX = ev.getX();
            downY = ev.getY();
            lastX = downX;
            dragging = false;
            childBlocked = childCanConsumeHorizontal(this, Math.round(downX), Math.round(downY));
            if (childBlocked) {
                return false;
            }
            if (springActive) {
                springActive = false;
                velocity = 0f;
            }
            if (vt != null) vt.recycle();
            vt = VelocityTracker.obtain();
            vt.addMovement(ev);
        } else if (act == MotionEvent.ACTION_MOVE) {
            if (childBlocked) {
                return false;
            }
            if (vt != null) vt.addMovement(ev);
            float dx = ev.getX() - downX;
            float dy = ev.getY() - downY;
            if (Math.abs(dx) > touchSlop && Math.abs(dx) > Math.abs(dy) * 1.25f) {
                dragging = true;
                lastX = ev.getX();
                if (getParent() != null) getParent().requestDisallowInterceptTouchEvent(true);
                return true;
            }
        } else if (act == MotionEvent.ACTION_CANCEL || act == MotionEvent.ACTION_UP) {
            childBlocked = false;
            dragging = false;
            if (!springActive && Math.abs(currentPos - currentPage) > 0.002f) {
                setCurrentPage(Math.round(Math.max(0f, Math.min(Math.max(0, getChildCount() - 1), currentPos))), true);
            }
        }
        return dragging;
    }

    @Override
    public boolean onTouchEvent(MotionEvent ev) {
        int w = getWidth();
        int count = Math.max(1, getChildCount());
        if (w <= 0) return false;
        if (vt == null) vt = VelocityTracker.obtain();
        vt.addMovement(ev);

        int act = ev.getActionMasked();
        if (act == MotionEvent.ACTION_DOWN) {
            lastX = ev.getX();
            return true;
        } else if (act == MotionEvent.ACTION_MOVE) {
            float dx = ev.getX() - lastX;
            lastX = ev.getX();
            float deltaPage = -dx / w;
            // Edge rubber-band resistance
            if ((currentPos < 0f && deltaPage < 0f) || (currentPos > count - 1 && deltaPage > 0f)) {
                deltaPage *= 0.32f;
            }
            currentPos += deltaPage;
            applyScroll();
            return true;
        } else if (act == MotionEvent.ACTION_UP || act == MotionEvent.ACTION_CANCEL) {
            int next = Math.round(Math.max(0f, Math.min(count - 1, currentPos)));
            float vx = 0f;
            if (act == MotionEvent.ACTION_UP) {
                vt.computeCurrentVelocity(1000);
                vx = vt.getXVelocity();
                if (Math.abs(vx) > minFlingVel) {
                    next = vx < 0 ? currentPage + 1 : currentPage - 1;
                }
            }
            next = Math.max(0, Math.min(count - 1, next));
            velocity = -vx / w;
            setCurrentPage(next, true);
            dragging = false;
            vt.recycle();
            vt = null;
            return true;
        }
        return super.onTouchEvent(ev);
    }

    @Override
    protected void onDetachedFromWindow() {
        springActive = false;
        Choreographer.getInstance().removeFrameCallback(frameCb);
        super.onDetachedFromWindow();
    }
}
