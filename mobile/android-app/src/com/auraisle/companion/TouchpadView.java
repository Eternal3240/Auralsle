package com.auraisle.companion;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Rect;
import android.graphics.RectF;
import android.os.Build;
import android.view.HapticFeedbackConstants;
import android.view.MotionEvent;
import android.view.View;

import org.json.JSONObject;

import java.util.ArrayDeque;
import java.util.Arrays;

/**
 * 无线触控板（v6.2.1 防误触与零乱序升级）：
 * - 单指平滑加速移动光标 / 轻点左键（严控位移与时长阈值，防止拖动抬手误触点击）
 * - 双指轻触右键 / 双指上下滚轮（支持自然/传统方向）
 * - 三指轻触 Alt+Tab / 左右滑切换虚拟桌面 / 上滑任务视图 / 下滑 Esc
 * - Android 10+ 扩宽边缘手势排除区至 48dp，防止侧滑返回误触
 * - 单后台合并队列发送（TouchpadSender），消除逐帧建线程引起的乱序跳动与卡顿
 */
public final class TouchpadView extends View {
    public interface InputSink {
        void onMove(int dx, int dy);
        void onClick(String button);
        void onScroll(int dy);
        void onGestureKey(String code);
    }

    private static final class Api29GestureExclusion {
        static void apply(View v, int w, int h, float density) {
            if (w <= 0 || h <= 0) return;
            int stripW = Math.round(48f * density);
            int maxExclH = Math.round(200f * density);
            int exclH = Math.min(h, maxExclH);
            int top = Math.max(0, (h - exclH) / 2);
            int bot = top + exclH;
            v.setSystemGestureExclusionRects(Arrays.asList(
                    new Rect(0, top, Math.min(w, stripW), bot),
                    new Rect(Math.max(0, w - stripW), top, w, bot)
            ));
        }
    }

    /** 全局单一合并发送器：按序发送点击/按键，合并高频位移与滚轮，彻底杜绝乱序跳动。 */
    private static final class TouchpadSender {
        private static final Object LOCK = new Object();
        private static Prefs currentPrefs;
        private static int pendingDx = 0;
        private static int pendingDy = 0;
        private static int pendingScroll = 0;
        private static final ArrayDeque<JSONObject> discrete = new ArrayDeque<>();
        private static boolean started = false;

        private static void ensureStartedLocked() {
            if (started) return;
            started = true;
            Thread t = new Thread(() -> {
                while (true) {
                    Prefs p;
                    JSONObject event = null;
                    int mx = 0, my = 0, sc = 0;
                    synchronized (LOCK) {
                        while (discrete.isEmpty() && pendingDx == 0 && pendingDy == 0 && pendingScroll == 0) {
                            try {
                                LOCK.wait();
                            } catch (InterruptedException ignored) {
                                return;
                            }
                        }
                        p = currentPrefs;
                        if (!discrete.isEmpty()) {
                            event = discrete.pollFirst();
                        } else if (pendingDx != 0 || pendingDy != 0) {
                            mx = Math.max(-400, Math.min(400, pendingDx));
                            my = Math.max(-400, Math.min(400, pendingDy));
                            pendingDx -= mx;
                            pendingDy -= my;
                        } else if (pendingScroll != 0) {
                            sc = Math.max(-1200, Math.min(1200, pendingScroll));
                            pendingScroll -= sc;
                        }
                    }
                    if (p == null) continue;
                    try {
                        if (event != null) {
                            AuraClient.postRemoteInput(p, event);
                        } else if (mx != 0 || my != 0) {
                            JSONObject j = new JSONObject();
                            j.put("kind", "move");
                            j.put("dx", mx);
                            j.put("dy", my);
                            AuraClient.postRemoteInput(p, j);
                        } else if (sc != 0) {
                            JSONObject j = new JSONObject();
                            j.put("kind", "scroll");
                            j.put("dy", sc);
                            AuraClient.postRemoteInput(p, j);
                        }
                    } catch (Throwable ignored) {}
                }
            }, "aura-tp-sender");
            t.setDaemon(true);
            t.start();
        }

        static void enqueueMove(Prefs prefs, int dx, int dy) {
            if (dx == 0 && dy == 0) return;
            synchronized (LOCK) {
                currentPrefs = prefs;
                pendingDx += dx;
                pendingDy += dy;
                ensureStartedLocked();
                LOCK.notifyAll();
            }
        }

        static void enqueueScroll(Prefs prefs, int dy) {
            if (dy == 0) return;
            synchronized (LOCK) {
                currentPrefs = prefs;
                pendingScroll += dy;
                ensureStartedLocked();
                LOCK.notifyAll();
            }
        }

        static void enqueueDiscrete(Prefs prefs, JSONObject j) {
            if (j == null) return;
            synchronized (LOCK) {
                currentPrefs = prefs;
                if (discrete.size() >= 24) discrete.pollFirst();
                discrete.addLast(j);
                ensureStartedLocked();
                LOCK.notifyAll();
            }
        }
    }

    private final Paint bgPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint rimPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint dotPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint hintPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint touchPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final RectF rect = new RectF();
    private final float density;

    private InputSink sink;
    private float sensitivity = 0.95f;
    private boolean naturalScroll = true;

    private float downX, downY, lastX, lastY, accumDx, accumDy, accumScroll;
    private float triStartX, triStartY, triLastX, triLastY;
    private long downTime = 0L;
    private long lastSendAt = 0L;
    private boolean moved = false;
    private boolean twoFinger = false;
    private boolean threeFinger = false;
    private boolean triFired = false;
    private float touchX = -1f, touchY = -1f;
    private boolean isDark = true;

    public TouchpadView(Context ctx, boolean isDark) {
        super(ctx);
        this.isDark = isDark;
        this.density = ctx.getResources().getDisplayMetrics().density;
        rimPaint.setStyle(Paint.Style.STROKE);
        rimPaint.setStrokeWidth(Math.max(1f, density));
        hintPaint.setTextAlign(Paint.Align.CENTER);
        hintPaint.setTextSize(11.5f * density);
        applyTheme(isDark);
    }

    public void setSensitivity(float sens) {
        this.sensitivity = Math.max(0.4f, Math.min(2.0f, sens));
    }

    public void setNaturalScroll(boolean natural) {
        this.naturalScroll = natural;
    }

    public void applyTheme(boolean dark) {
        this.isDark = dark;
        bgPaint.setColor(dark ? 0xFF1D2430 : 0xFFE6ECF5);
        rimPaint.setColor(dark ? 0x2FFFFFFF : 0x220F172A);
        dotPaint.setColor(dark ? 0x22FFFFFF : 0x220F172A);
        hintPaint.setColor(dark ? 0x77CBD5E1 : 0x77475569);
        touchPaint.setColor(dark ? 0x442B8CFF : 0x331E7BF5);
        invalidate();
    }

    public void setInputSink(InputSink sink) {
        this.sink = sink;
    }

    @Override
    protected void onLayout(boolean changed, int left, int top, int right, int bottom) {
        super.onLayout(changed, left, top, right, bottom);
        if (Build.VERSION.SDK_INT >= 29) {
            try { Api29GestureExclusion.apply(this, right - left, bottom - top, density); } catch (Throwable ignored) {}
        }
    }

    @Override
    protected void onDraw(Canvas canvas) {
        int w = getWidth(), h = getHeight();
        if (w <= 0 || h <= 0) return;
        float rad = 16f * density;
        rect.set(0.5f * density, 0.5f * density, w - 0.5f * density, h - 0.5f * density);
        canvas.drawRoundRect(rect, rad, rad, bgPaint);
        canvas.drawRoundRect(rect, rad, rad, rimPaint);

        float step = 20f * density;
        for (float y = step; y < h - step * 0.5f; y += step) {
            for (float x = step; x < w - step * 0.5f; x += step) {
                canvas.drawCircle(x, y, 1.15f * density, dotPaint);
            }
        }
        if (touchX >= 0f && touchY >= 0f) {
            canvas.drawCircle(touchX, touchY, (threeFinger ? 34f : 24f) * density, touchPaint);
        } else {
            canvas.drawText("单指移动 · 双指滚轮/右键 · 三指切桌面", w * 0.5f, h * 0.5f + 4f * density, hintPaint);
        }
    }

    private static float centroidX(MotionEvent ev) {
        int n = Math.min(3, ev.getPointerCount());
        float s = 0f;
        for (int i = 0; i < n; i++) s += ev.getX(i);
        return s / Math.max(1, n);
    }

    private static float centroidY(MotionEvent ev) {
        int n = Math.min(3, ev.getPointerCount());
        float s = 0f;
        for (int i = 0; i < n; i++) s += ev.getY(i);
        return s / Math.max(1, n);
    }

    @Override
    public boolean onTouchEvent(MotionEvent ev) {
        if (getParent() != null) getParent().requestDisallowInterceptTouchEvent(true);
        int act = ev.getActionMasked();
        int cnt = ev.getPointerCount();
        long now = System.currentTimeMillis();

        if (act == MotionEvent.ACTION_DOWN) {
            downX = lastX = touchX = ev.getX();
            downY = lastY = touchY = ev.getY();
            downTime = now;
            moved = false;
            twoFinger = false;
            threeFinger = false;
            triFired = false;
            accumDx = accumDy = accumScroll = 0f;
            invalidate();
            return true;
        } else if (act == MotionEvent.ACTION_POINTER_DOWN) {
            if (cnt >= 3) {
                threeFinger = true;
                twoFinger = false;
                triFired = false;
                triStartX = triLastX = centroidX(ev);
                triStartY = triLastY = centroidY(ev);
                touchX = triStartX;
                touchY = triStartY;
            } else {
                twoFinger = true;
                if (cnt >= 2) lastY = (ev.getY(0) + ev.getY(1)) * 0.5f;
            }
            invalidate();
            return true;
        } else if (act == MotionEvent.ACTION_MOVE) {
            if (threeFinger && cnt >= 3) {
                triLastX = centroidX(ev);
                triLastY = centroidY(ev);
                touchX = triLastX;
                touchY = triLastY;
                float dx = triLastX - triStartX;
                float dy = triLastY - triStartY;
                float thresh = 52f * density;
                if (!triFired && (Math.abs(dx) > thresh || Math.abs(dy) > thresh)) {
                    triFired = true;
                    moved = true;
                    performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
                    String code;
                    if (Math.abs(dx) >= Math.abs(dy)) {
                        code = dx > 0 ? "desktop_prev" : "desktop_next";
                    } else {
                        code = dy < 0 ? "task_view" : "esc";
                    }
                    if (sink != null) sink.onGestureKey(code);
                }
                invalidate();
            } else if (twoFinger && cnt >= 2) {
                float avgY = (ev.getY(0) + ev.getY(1)) * 0.5f;
                float dy = avgY - lastY;
                lastY = avgY;
                float sign = naturalScroll ? 1f : -1f;
                accumScroll += dy * 2.2f * sign;
                if (Math.abs(dy) > 1.8f) moved = true;
                if (now - lastSendAt >= 28 && Math.abs(accumScroll) >= 8f) {
                    int s = Math.round(accumScroll);
                    accumScroll = 0f;
                    lastSendAt = now;
                    if (sink != null) sink.onScroll(s);
                }
            } else if (!threeFinger) {
                float x = ev.getX(), y = ev.getY();
                touchX = x;
                touchY = y;
                float dx = x - lastX, dy = y - lastY;
                lastX = x;
                lastY = y;
                if (Math.hypot(x - downX, y - downY) > 4.5f * density) moved = true;
                float dxDp = dx / density;
                float dyDp = dy / density;
                float distDp = (float) Math.hypot(dxDp, dyDp);
                float accel = 0.58f + Math.min(1.05f, distDp / 24f);
                float scale = 1.25f * sensitivity * accel;
                accumDx += dxDp * scale;
                accumDy += dyDp * scale;
                if (now - lastSendAt >= 18 && (Math.abs(accumDx) >= 1f || Math.abs(accumDy) >= 1f)) {
                    int mx = Math.round(accumDx);
                    int my = Math.round(accumDy);
                    accumDx -= mx;
                    accumDy -= my;
                    lastSendAt = now;
                    if (sink != null && (mx != 0 || my != 0)) sink.onMove(mx, my);
                }
                invalidate();
            }
            return true;
        } else if (act == MotionEvent.ACTION_UP || act == MotionEvent.ACTION_CANCEL) {
            if (act == MotionEvent.ACTION_UP) {
                if (threeFinger && !triFired && now - downTime < 260) {
                    performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
                    if (sink != null) sink.onGestureKey("alt_tab");
                } else if (!threeFinger && !moved && now - downTime < 210) {
                    performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
                    if (sink != null) sink.onClick(twoFinger ? "right" : "left");
                }
            }
            accumDx = accumDy = accumScroll = 0f;
            touchX = -1f;
            touchY = -1f;
            twoFinger = false;
            threeFinger = false;
            triFired = false;
            invalidate();
            return true;
        }
        return true;
    }

    public static InputSink bindToClient(final Prefs prefs) {
        return new InputSink() {
            @Override
            public void onMove(final int dx, final int dy) {
                TouchpadSender.enqueueMove(prefs, dx, dy);
            }

            @Override
            public void onClick(final String button) {
                try {
                    JSONObject j = new JSONObject();
                    j.put("kind", "click");
                    j.put("button", button);
                    TouchpadSender.enqueueDiscrete(prefs, j);
                } catch (Throwable ignored) {}
            }

            @Override
            public void onScroll(final int dy) {
                TouchpadSender.enqueueScroll(prefs, dy);
            }

            @Override
            public void onGestureKey(final String code) {
                try {
                    JSONObject j = new JSONObject();
                    j.put("kind", "key");
                    j.put("code", code);
                    TouchpadSender.enqueueDiscrete(prefs, j);
                } catch (Throwable ignored) {}
            }
        };
    }
}
