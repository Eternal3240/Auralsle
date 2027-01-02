package com.auraisle.companion;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Path;
import android.os.SystemClock;
import android.util.AttributeSet;
import android.view.HapticFeedbackConstants;
import android.view.MotionEvent;
import android.view.View;

import java.util.Locale;

/**
 * 1:1 复刻 PC 音乐岛（图4）动态波浪进度条：
 * - 已播放段：主题强调色正弦波浪曲线（播放态轻柔流动，暂停态自然抚平）；
 * - 圆形主题色滑块（无白边、无投影）；
 * - 未播放段：细半透明直线 + 右端小圆点；
 * - 底部等宽时间标签（左 `00:19`，右默认剩余 `-03:32`，点击右时间可切换总时长）；
 * - 支持直接点击/拖动 Seek（拖动期间阻止父级 ScrollView 抢手势）。
 */
public final class MusicIslandWaveProgressView extends View {
    public interface OnSeekListener {
        void onSeek(long posMs);
    }

    public interface OnScrubListener {
        void onScrubStart();
        void onScrubChanged(long posMs, float ratio);
        void onScrubEnd(long posMs, boolean commit);
    }

    private final Paint wavePaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint trackPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint thumbPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint timePaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Path wavePath = new Path();

    private final float density;
    private final float sp;
    private final float sidePad;
    private final float trackY;

    private int accentColor = 0xFF98E5C2;
    private int trackColor = 0x3EFFFFFF;
    private int timeColor = 0xB8FFFFFF;

    private long posMs = 0L;
    private long durMs = 0L;
    private boolean playing = false;
    private boolean scrubbing = false;
    private boolean showRemaining = true;
    private boolean showTimeLabels = true;
    private float scrubRatio = 0f;
    private float phase = 0f;
    private float ampAnim = 0.2f;
    private long lastTickMs = 0L;
    private boolean lightMode = false;

    private OnSeekListener seekListener;
    private OnScrubListener scrubListener;

    public MusicIslandWaveProgressView(Context ctx) {
        this(ctx, null);
    }

    public MusicIslandWaveProgressView(Context ctx, AttributeSet attrs) {
        super(ctx, attrs);
        density = ctx.getResources().getDisplayMetrics().density;
        sp = ctx.getResources().getDisplayMetrics().scaledDensity;
        sidePad = 6f * density;
        trackY = 12f * density;

        wavePaint.setStyle(Paint.Style.STROKE);
        wavePaint.setStrokeWidth(2.6f * density);
        wavePaint.setStrokeCap(Paint.Cap.ROUND);
        wavePaint.setStrokeJoin(Paint.Join.ROUND);

        trackPaint.setStyle(Paint.Style.STROKE);
        trackPaint.setStrokeWidth(1.6f * density);
        trackPaint.setStrokeCap(Paint.Cap.ROUND);

        thumbPaint.setStyle(Paint.Style.FILL);

        timePaint.setTextSize(10.5f * sp);
        timePaint.setFontFeatureSettings("tnum");
        timePaint.setColor(timeColor);
    }

    public void setOnSeekListener(OnSeekListener l) {
        this.seekListener = l;
    }

    public void setOnScrubListener(OnScrubListener l) {
        this.scrubListener = l;
    }

    public void setShowTimeLabels(boolean show) {
        if (this.showTimeLabels != show) {
            this.showTimeLabels = show;
            requestLayout();
            invalidate();
        }
    }

    public void setAccentColor(int color) {
        if (this.accentColor != color) {
            this.accentColor = color;
            invalidate();
        }
    }

    public void setPaletteColors(int accent, int track, int time) {
        this.accentColor = accent;
        this.trackColor = track;
        this.timeColor = time;
        this.lightMode = false;
        invalidate();
    }

    public void setLightMode(boolean light) {
        this.lightMode = light;
        this.trackColor = light ? 0x26000000 : 0x3EFFFFFF;
        this.timeColor = light ? 0x99111827 : 0xB8FFFFFF;
        invalidate();
    }

    public void setProgress(long posMs, long durMs) {
        if (scrubbing) return;
        this.posMs = Math.max(0L, posMs);
        this.durMs = Math.max(0L, durMs);
        invalidate();
    }

    public void setPlaying(boolean isPlaying) {
        if (this.playing != isPlaying) {
            this.playing = isPlaying;
            lastTickMs = SystemClock.elapsedRealtime();
            postInvalidateOnAnimation();
        }
    }

    public boolean isScrubbing() {
        return scrubbing;
    }

    @Override
    protected void onMeasure(int widthMeasureSpec, int heightMeasureSpec) {
        int h = Math.round((showTimeLabels ? 38f : 26f) * density);
        int w = resolveSize(Math.round(240f * density), widthMeasureSpec);
        setMeasuredDimension(w, resolveSize(h, heightMeasureSpec));
    }

    @Override
    protected void onDraw(Canvas canvas) {
        int w = getWidth();
        if (w <= 0) return;

        long now = SystemClock.elapsedRealtime();
        float dt = lastTickMs == 0L ? 0.016f : Math.min(0.06f, Math.max(0.001f, (now - lastTickMs) / 1000f));
        lastTickMs = now;

        float targetAmp = playing ? 1f : 0.14f;
        boolean needFrame = false;
        if (playing) {
            phase += dt * 4.2f;
            needFrame = true;
        }
        if (Math.abs(targetAmp - ampAnim) > 0.01f) {
            ampAnim += (targetAmp - ampAnim) * Math.min(1f, dt * 8f);
            needFrame = true;
        } else {
            ampAnim = targetAmp;
        }

        float left = sidePad;
        float right = Math.max(left + 10f, w - sidePad);
        float span = right - left;
        float cy = showTimeLabels ? trackY : (getHeight() * 0.5f);
        float ratio = scrubbing ? scrubRatio : (durMs > 0L ? Math.max(0f, Math.min(1f, posMs / (float) durMs)) : 0f);
        float thumbX = left + span * ratio;
        float thumbR = (scrubbing ? 7.8f : 6.2f) * density;

        // 1) 未播放段细直线 + 右端小圆点
        trackPaint.setColor(trackColor);
        if (thumbX < right) {
            canvas.drawLine(thumbX, cy, right, cy, trackPaint);
        }
        thumbPaint.setColor(trackColor);
        canvas.drawCircle(right, cy, 2.2f * density, thumbPaint);

        // 2) 已播放段正弦波浪线
        wavePaint.setColor(accentColor);
        if (thumbX > left + 1f) {
            wavePath.reset();
            float ampPx = 2.65f * density * ampAnim;
            float wl = 18.5f * density;
            float step = 2.2f * density;
            float firstX = left;
            float firstFade = Math.min(1f, (thumbX - left) / (10f * density));
            wavePath.moveTo(firstX, cy);
            for (float x = left + step; x < thumbX; x += step) {
                float edgeFade = Math.min(1f, Math.min(x - left, thumbX - x) / (7f * density));
                float y = cy + (float) Math.sin((x - left) * (2.0 * Math.PI / wl) - phase) * ampPx * edgeFade * firstFade;
                wavePath.lineTo(x, y);
            }
            wavePath.lineTo(thumbX, cy);
            canvas.drawPath(wavePath, wavePaint);
        }

        // 3) 圆形强调色滑块（无描边无投影）
        thumbPaint.setColor(accentColor);
        canvas.drawCircle(thumbX, cy, thumbR, thumbPaint);

        // 4) 底部等宽时间文本（左当前时间，右默认剩余时间 -mm:ss）
        if (showTimeLabels) {
            long showPos = scrubbing ? Math.round(scrubRatio * durMs) : posMs;
            String leftTxt = fmt(showPos);
            String rightTxt;
            if (durMs <= 0L) {
                rightTxt = "00:00";
            } else if (showRemaining) {
                rightTxt = "-" + fmt(Math.max(0L, durMs - showPos));
            } else {
                rightTxt = fmt(durMs);
            }
            timePaint.setColor(timeColor);
            float textY = cy + 21f * density;
            timePaint.setTextAlign(Paint.Align.LEFT);
            canvas.drawText(leftTxt, left, textY, timePaint);
            timePaint.setTextAlign(Paint.Align.RIGHT);
            canvas.drawText(rightTxt, right, textY, timePaint);
        }

        if (needFrame && isAttachedToWindow() && getVisibility() == VISIBLE) {
            postInvalidateOnAnimation();
        }
    }

    @Override
    public boolean onTouchEvent(MotionEvent ev) {
        int w = getWidth();
        float left = sidePad;
        float right = Math.max(left + 10f, w - sidePad);
        float span = right - left;

        switch (ev.getActionMasked()) {
            case MotionEvent.ACTION_DOWN:
                // 点击右下角时间标签切换剩余 / 总时长
                if (showTimeLabels && ev.getY() > trackY + 10f * density && ev.getX() > right - 56f * density) {
                    showRemaining = !showRemaining;
                    performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
                    invalidate();
                    return true;
                }
                if (durMs <= 0L) return false;
                scrubbing = true;
                scrubRatio = Math.max(0f, Math.min(1f, (ev.getX() - left) / span));
                if (getParent() != null) getParent().requestDisallowInterceptTouchEvent(true);
                if (scrubListener != null) {
                    scrubListener.onScrubStart();
                    scrubListener.onScrubChanged(Math.round(scrubRatio * durMs), scrubRatio);
                }
                invalidate();
                return true;
            case MotionEvent.ACTION_MOVE:
                if (!scrubbing) return false;
                scrubRatio = Math.max(0f, Math.min(1f, (ev.getX() - left) / span));
                if (scrubListener != null) {
                    scrubListener.onScrubChanged(Math.round(scrubRatio * durMs), scrubRatio);
                }
                invalidate();
                return true;
            case MotionEvent.ACTION_UP:
            case MotionEvent.ACTION_CANCEL:
                if (!scrubbing) return false;
                scrubbing = false;
                if (getParent() != null) getParent().requestDisallowInterceptTouchEvent(false);
                boolean commit = ev.getActionMasked() == MotionEvent.ACTION_UP && durMs > 0L;
                long target = commit ? Math.round(scrubRatio * durMs) : posMs;
                if (commit) {
                    posMs = target;
                    performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
                    if (seekListener != null) seekListener.onSeek(target);
                }
                if (scrubListener != null) scrubListener.onScrubEnd(target, commit);
                invalidate();
                return true;
            default:
                return super.onTouchEvent(ev);
        }
    }

    private static String fmt(long ms) {
        long s = Math.max(0L, ms / 1000L);
        return String.format(Locale.US, "%02d:%02d", s / 60L, s % 60L);
    }
}
