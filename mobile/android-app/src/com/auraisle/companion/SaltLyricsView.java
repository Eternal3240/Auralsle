package com.auraisle.companion;

import android.content.Context;
import android.graphics.BlurMaskFilter;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.LinearGradient;
import android.graphics.Paint;
import android.graphics.PorterDuff;
import android.graphics.PorterDuffXfermode;
import android.graphics.RectF;
import android.graphics.Shader;
import android.graphics.Typeface;
import android.os.SystemClock;
import android.text.Layout;
import android.text.StaticLayout;
import android.text.TextPaint;
import android.view.HapticFeedbackConstants;
import android.view.MotionEvent;
import android.view.VelocityTracker;
import android.view.View;
import android.view.ViewConfiguration;
import android.widget.OverScroller;

import java.util.ArrayList;
import java.util.Collections;
import java.util.HashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/**
 * 1:1 复刻椒盐音乐（Moriafly/SaltPlayerSource）景深滚动歌词视图：
 * - 上下边缘 DST_IN 渐隐遮罩，歌词自然融入流光背景；
 * - 逐行缩放/透明度弹簧过渡 + 景深虚化（浏览态自动清晰化）；
 * - 完整支持多行换行歌词的逐字卡拉 OK 扫光（不再限于单行！）；
 * - 前奏与间奏三点呼吸动效（Interlude Dots）；
 * - VelocityTracker + OverScroller 惯性抛滑、水平手势让渡给父级左右切页、
 *   浏览参考线右侧可点「▶ mm:ss」胶囊一键跳转、点击任意行跳转、双击空白/当前行暂停播放；
 * - 预缓存活跃/非活跃 StaticLayout，120Hz 滚动零分配。
 */
public final class SaltLyricsView extends View {
    public interface OnSeekListener {
        void onSeek(long posMs);
    }

    public interface OnDoubleTapListener {
        void onDoubleTap();
    }

    public static final class WordSeg {
        public final long timeMs;
        public final String text;
        WordSeg(long timeMs, String text) {
            this.timeMs = timeMs;
            this.text = text;
        }
    }

    public static final class LyricLine {
        public final long timeMs;
        public final String text;
        public String translation = "";
        public List<WordSeg> words;
        public long endMs = 0L;
        float centerY = 0f;
        float height = 0f;
        float activeAnim = 0f;
        StaticLayout activeLayout;
        StaticLayout transLayout;
        int cachedWidth = 0;

        LyricLine(long timeMs, String text) {
            this.timeMs = timeMs;
            this.text = text;
        }
    }

    private static final Pattern LINE_TAG_RE = Pattern.compile("\\[(\\d{1,3}):(\\d{2})(?:[.:](\\d{1,3}))?]");
    private static final Pattern WORD_TAG_RE = Pattern.compile("<(\\d{1,3}):(\\d{2})(?:[.:](\\d{1,3}))?>([^<]*)");

    private final List<LyricLine> lines = new ArrayList<>();
    private final TextPaint activePaint = new TextPaint(Paint.ANTI_ALIAS_FLAG);
    private final TextPaint transPaint = new TextPaint(Paint.ANTI_ALIAS_FLAG);
    private final Paint guidePaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint guidePillPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint guideTextPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint dotPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint fadeMaskPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final RectF guidePillRect = new RectF();
    private final BlurMaskFilter blurNear;
    private final BlurMaskFilter blurFar;
    private final OverScroller scroller;
    private VelocityTracker velocityTracker;

    private final float density;
    private final float touchSlop;
    private final int maxFlingVel;
    private final float sidePad;
    private final float lineGap;
    private final float transGap;

    private String fallbackLine = "";
    private long currentPosMs = 0L;
    private boolean playing = false;
    private int activeIdx = -1;
    private int lastLayoutWidth = 0;
    private int lastFadeH = 0;
    private boolean showTranslation = true;
    private boolean centered = false;
    private boolean hasAnyTranslation = false;
    private int accentColor = 0xFF98E5C2;

    private float scrollY = 0f;
    private float targetScrollY = 0f;
    private float scrollVel = 0f;
    private long lastFrameNs = 0L;

    private boolean dragging = false;
    private boolean rejectedToParent = false;
    private boolean userBrowsing = false;
    private long browseEndAtMs = 0L;
    private float downX = 0f;
    private float downY = 0f;
    private float lastTouchY = 0f;
    private int hoverIdx = -1;
    private long lastNonSeekTapMs = 0L;

    private OnSeekListener seekListener;
    private OnDoubleTapListener doubleTapListener;

    public SaltLyricsView(Context ctx) {
        super(ctx);
        density = ctx.getResources().getDisplayMetrics().density;
        float sp = ctx.getResources().getDisplayMetrics().scaledDensity;
        ViewConfiguration vc = ViewConfiguration.get(ctx);
        touchSlop = vc.getScaledTouchSlop();
        maxFlingVel = vc.getScaledMaximumFlingVelocity();
        scroller = new OverScroller(ctx);

        sidePad = 24f * density;
        lineGap = 24f * density;
        transGap = 5f * density;

        activePaint.setColor(Color.WHITE);
        activePaint.setTextSize(25f * sp);
        activePaint.setTypeface(Typeface.create(Typeface.DEFAULT, Typeface.BOLD));

        transPaint.setColor(0xC2FFFFFF);
        transPaint.setTextSize(14f * sp);

        guidePaint.setColor(0x42FFFFFF);
        guidePaint.setStrokeWidth(1f * density);

        guidePillPaint.setColor(0x36FFFFFF);
        guideTextPaint.setColor(0xF2FFFFFF);
        guideTextPaint.setTextSize(11.5f * sp);
        guideTextPaint.setTypeface(Typeface.create(Typeface.DEFAULT, Typeface.BOLD));
        guideTextPaint.setTextAlign(Paint.Align.CENTER);

        dotPaint.setColor(Color.WHITE);

        fadeMaskPaint.setXfermode(new PorterDuffXfermode(PorterDuff.Mode.DST_IN));

        blurNear = new BlurMaskFilter(1.25f * density, BlurMaskFilter.Blur.NORMAL);
        blurFar = new BlurMaskFilter(2.6f * density, BlurMaskFilter.Blur.NORMAL);
        setLayerType(LAYER_TYPE_SOFTWARE, null);
    }

    public void setPlaying(boolean isPlaying) {
        if (this.playing != isPlaying) {
            this.playing = isPlaying;
            if (isPlaying && !lines.isEmpty()) postInvalidateOnAnimation();
        }
    }

    public void setOnSeekListener(OnSeekListener l) {
        this.seekListener = l;
    }

    public void setOnDoubleTapListener(OnDoubleTapListener l) {
        this.doubleTapListener = l;
    }

    public void setAccentColor(int color) {
        this.accentColor = color;
    }

    public void setShowTranslation(boolean show) {
        if (this.showTranslation != show) {
            this.showTranslation = show;
            lastLayoutWidth = 0;
            requestLayoutMeasureIfNeeded();
            invalidate();
        }
    }

    public boolean isShowTranslation() {
        return showTranslation;
    }

    public boolean hasTranslations() {
        return hasAnyTranslation;
    }

    public void setCentered(boolean c) {
        if (this.centered != c) {
            this.centered = c;
            lastLayoutWidth = 0;
            requestLayoutMeasureIfNeeded();
            invalidate();
        }
    }

    public boolean isCentered() {
        return centered;
    }

    public void setLyricsData(String lrc, String rawEnhanced, String translationLrc) {
        lines.clear();
        hasAnyTranslation = false;
        String src = (rawEnhanced != null && rawEnhanced.contains("<") && rawEnhanced.contains(">"))
                ? rawEnhanced
                : (lrc == null ? "" : lrc);
        if (!src.trim().isEmpty()) {
            String[] rows = src.split("\\r?\\n");
            for (String raw : rows) {
                String row = raw.trim();
                if (row.isEmpty()) continue;
                Matcher lm = LINE_TAG_RE.matcher(row);
                List<Long> stamps = new ArrayList<>();
                int lastEnd = 0;
                while (lm.find()) {
                    stamps.add(parseStamp(lm.group(1), lm.group(2), lm.group(3)));
                    lastEnd = lm.end();
                }
                if (stamps.isEmpty()) continue;
                String tail = row.substring(lastEnd).trim();
                if (tail.isEmpty()) continue;
                List<WordSeg> words = null;
                long wordEndMs = 0L;
                String plain = tail;
                if (tail.contains("<") && tail.contains(">")) {
                    Matcher wm = WORD_TAG_RE.matcher(tail);
                    StringBuilder sb = new StringBuilder();
                    List<WordSeg> wList = new ArrayList<>();
                    long lastWt = stamps.get(0);
                    while (wm.find()) {
                        long wt = parseStamp(wm.group(1), wm.group(2), wm.group(3));
                        lastWt = wt;
                        String seg = wm.group(4);
                        if (seg != null && !seg.isEmpty()) {
                            wList.add(new WordSeg(wt, seg));
                            sb.append(seg);
                        }
                    }
                    if (!wList.isEmpty()) {
                        words = wList;
                        wordEndMs = lastWt;
                        plain = sb.toString();
                    }
                }
                for (long st : stamps) {
                    LyricLine ll = new LyricLine(st, plain);
                    ll.words = words;
                    ll.endMs = wordEndMs > st ? wordEndMs : (st + 2800L);
                    lines.add(ll);
                }
            }
            Collections.sort(lines, (a, b) -> Long.compare(a.timeMs, b.timeMs));
        }

        if (translationLrc != null && !translationLrc.trim().isEmpty() && !lines.isEmpty()) {
            Map<Long, String> transMap = new HashMap<>();
            for (String raw : translationLrc.split("\\r?\\n")) {
                String row = raw.trim();
                Matcher lm = LINE_TAG_RE.matcher(row);
                if (lm.find()) {
                    long st = parseStamp(lm.group(1), lm.group(2), lm.group(3));
                    String txt = row.substring(lm.end()).trim();
                    if (!txt.isEmpty()) transMap.put(st, txt);
                }
            }
            for (LyricLine ll : lines) {
                String exact = transMap.get(ll.timeMs);
                if (exact != null) {
                    ll.translation = exact;
                    hasAnyTranslation = true;
                    continue;
                }
                long bestDiff = 600L;
                String best = "";
                for (Map.Entry<Long, String> e : transMap.entrySet()) {
                    long d = Math.abs(e.getKey() - ll.timeMs);
                    if (d < bestDiff) {
                        bestDiff = d;
                        best = e.getValue();
                    }
                }
                if (!best.isEmpty()) {
                    ll.translation = best;
                    hasAnyTranslation = true;
                }
            }
        }
        scroller.forceFinished(true);
        lastLayoutWidth = 0;
        activeIdx = -1;
        updatePosition(currentPosMs);
        requestLayoutMeasureIfNeeded();
        invalidate();
    }

    public void setFallbackLine(String line) {
        String s = line == null ? "" : line.trim();
        if (!s.equals(fallbackLine)) {
            fallbackLine = s;
            if (lines.isEmpty()) invalidate();
        }
    }

    public void updatePosition(long posMs) {
        currentPosMs = Math.max(0L, posMs);
        if (lines.isEmpty()) return;
        int next = -1;
        for (int i = 0; i < lines.size(); i++) {
            if (lines.get(i).timeMs <= currentPosMs + 120L) next = i;
            else break;
        }
        if (next != activeIdx) {
            activeIdx = next;
            if (!dragging && !userBrowsing && scroller.isFinished()) {
                targetScrollY = scrollForIndex(Math.max(0, activeIdx));
            }
            postInvalidateOnAnimation();
        } else if (playing && (activeIdx >= 0 || isInInterlude())) {
            postInvalidateOnAnimation();
        }
    }

    public boolean hasParsedLyrics() {
        return !lines.isEmpty();
    }

    public String getCurrentLineText() {
        if (activeIdx >= 0 && activeIdx < lines.size()) {
            String t = lines.get(activeIdx).text;
            return t == null ? "" : t;
        }
        return "";
    }

    public String getCurrentSubText() {
        if (activeIdx >= 0 && activeIdx < lines.size()) {
            String s = lines.get(activeIdx).translation;
            return s == null ? "" : s;
        }
        return "";
    }

    private float scrollForIndex(int idx) {
        if (lines.isEmpty() || idx < 0 || idx >= lines.size() || getHeight() <= 0) return 0f;
        float sweetY = getHeight() * 0.34f;
        return lines.get(idx).centerY - sweetY;
    }

    private boolean isInInterlude() {
        if (lines.isEmpty()) return false;
        if (activeIdx < 0) {
            return lines.get(0).timeMs >= 2500L && currentPosMs < lines.get(0).timeMs - 300L;
        }
        if (activeIdx + 1 < lines.size()) {
            LyricLine cur = lines.get(activeIdx);
            LyricLine next = lines.get(activeIdx + 1);
            long gapStart = Math.max(cur.timeMs + 2800L, cur.endMs + 250L);
            return (next.timeMs - cur.timeMs >= 4200L)
                    && currentPosMs >= gapStart
                    && currentPosMs < next.timeMs - 300L;
        }
        return false;
    }

    private float interludeProgress() {
        if (activeIdx < 0) {
            long end = Math.max(1L, lines.get(0).timeMs - 300L);
            return Math.max(0f, Math.min(1f, currentPosMs / (float) end));
        }
        if (activeIdx + 1 < lines.size()) {
            LyricLine cur = lines.get(activeIdx);
            LyricLine next = lines.get(activeIdx + 1);
            long start = Math.max(cur.timeMs + 2800L, cur.endMs + 250L);
            long end = Math.max(start + 1L, next.timeMs - 300L);
            return Math.max(0f, Math.min(1f, (currentPosMs - start) / (float) (end - start)));
        }
        return 0f;
    }

    private void requestLayoutMeasureIfNeeded() {
        int contentW = Math.max(100, Math.round(getWidth() - sidePad * 2f));
        if (getWidth() <= 0 || contentW == lastLayoutWidth) return;
        lastLayoutWidth = contentW;
        Layout.Alignment align = centered ? Layout.Alignment.ALIGN_CENTER : Layout.Alignment.ALIGN_NORMAL;
        float y = 0f;
        for (int i = 0; i < lines.size(); i++) {
            LyricLine ll = lines.get(i);
            ll.activeLayout = StaticLayout.Builder.obtain(ll.text, 0, ll.text.length(), activePaint, contentW)
                    .setAlignment(align)
                    .setLineSpacing(2f * density, 1.06f)
                    .build();
            float h = ll.activeLayout.getHeight();
            if (showTranslation && ll.translation != null && !ll.translation.isEmpty()) {
                ll.transLayout = StaticLayout.Builder.obtain(ll.translation, 0, ll.translation.length(), transPaint, contentW)
                        .setAlignment(align)
                        .build();
                h += transGap + ll.transLayout.getHeight();
            } else {
                ll.transLayout = null;
            }
            ll.cachedWidth = contentW;
            ll.height = h;
            ll.centerY = y + h * 0.5f;
            ll.activeAnim = (i == activeIdx) ? 1f : 0f;
            y += h + lineGap;
        }
        int targetI = Math.max(0, activeIdx);
        if (!lines.isEmpty() && !dragging && !userBrowsing) {
            targetScrollY = scrollForIndex(targetI);
            if (scrollY == 0f) scrollY = targetScrollY;
        }
    }

    @Override
    protected void onSizeChanged(int w, int h, int oldw, int oldh) {
        super.onSizeChanged(w, h, oldw, oldh);
        lastLayoutWidth = 0;
        lastFadeH = 0;
        requestLayoutMeasureIfNeeded();
    }

    @Override
    protected void onDraw(Canvas canvas) {
        int w = getWidth();
        int h = getHeight();
        if (w <= 0 || h <= 0) return;

        if (lines.isEmpty()) {
            String msg = fallbackLine.isEmpty() ? "暂无同步歌词" : fallbackLine;
            int cw = Math.max(100, Math.round(w - sidePad * 2f));
            StaticLayout sl = StaticLayout.Builder.obtain(msg, 0, msg.length(), activePaint, cw)
                    .setAlignment(Layout.Alignment.ALIGN_CENTER)
                    .build();
            canvas.save();
            canvas.translate(sidePad, (h - sl.getHeight()) * 0.42f);
            activePaint.setMaskFilter(null);
            activePaint.setShader(null);
            activePaint.setAlpha(fallbackLine.isEmpty() ? 130 : 245);
            sl.draw(canvas);
            canvas.restore();
            return;
        }

        requestLayoutMeasureIfNeeded();

        long nowNs = SystemClock.elapsedRealtimeNanos();
        float dt = lastFrameNs == 0L ? 0.016f : Math.min(0.05f, (nowNs - lastFrameNs) / 1_000_000_000f);
        lastFrameNs = nowNs;

        boolean needAnim = false;
        if (!scroller.isFinished()) {
            scroller.computeScrollOffset();
            scrollY = scroller.getCurrY();
            targetScrollY = scrollY;
            browseEndAtMs = SystemClock.elapsedRealtime() + 2600L;
            needAnim = true;
        } else if (userBrowsing && !dragging && SystemClock.elapsedRealtime() >= browseEndAtMs) {
            userBrowsing = false;
            targetScrollY = scrollForIndex(Math.max(0, activeIdx));
            needAnim = true;
        }

        if (!dragging && scroller.isFinished()) {
            float diff = targetScrollY - scrollY;
            scrollVel += diff * 86f * dt;
            scrollVel *= (float) Math.exp(-13.8f * dt);
            scrollY += scrollVel * dt;
            if (Math.abs(diff) > 0.6f || Math.abs(scrollVel) > 1.2f) {
                needAnim = true;
            } else {
                scrollY = targetScrollY;
                scrollVel = 0f;
            }
        }

        int layerId = canvas.saveLayer(0f, 0f, w, h, null);

        float sweetY = h * 0.34f;
        int closestIdx = 0;
        float bestDist = Float.MAX_VALUE;
        int baseIdx = Math.max(0, activeIdx);

        for (int i = 0; i < lines.size(); i++) {
            LyricLine ll = lines.get(i);
            float goalAnim = (i == activeIdx) ? 1f : 0f;
            if (Math.abs(goalAnim - ll.activeAnim) > 0.005f) {
                ll.activeAnim += (goalAnim - ll.activeAnim) * Math.min(1f, dt * 11.5f);
                needAnim = true;
            } else {
                ll.activeAnim = goalAnim;
            }

            float screenY = ll.centerY - scrollY;
            float dist = Math.abs(screenY - sweetY);
            if (dist < bestDist) {
                bestDist = dist;
                closestIdx = i;
            }
            if (screenY + ll.height < -100f || screenY - ll.height > h + 100f) {
                continue;
            }

            int deltaIdx = Math.abs(i - baseIdx);
            float topY = screenY - ll.height * 0.5f;
            float sc = userBrowsing ? (i == hoverIdx ? 0.96f : 0.88f) : (0.86f + 0.14f * ll.activeAnim);
            float pivotX = centered ? (ll.cachedWidth * 0.5f) : 0f;

            canvas.save();
            canvas.translate(sidePad, topY);
            canvas.scale(sc, sc, pivotX, ll.height * 0.5f);

            if (i == activeIdx && !userBrowsing) {
                activePaint.setMaskFilter(null);
                drawActiveKaraoke(canvas, ll);
                if (ll.transLayout != null) {
                    canvas.translate(0f, ll.activeLayout.getHeight() + transGap);
                    transPaint.setMaskFilter(null);
                    transPaint.setAlpha(212);
                    ll.transLayout.draw(canvas);
                }
            } else {
                float idleA = userBrowsing ? 0.64f : Math.max(0.24f, 0.60f - deltaIdx * 0.11f);
                float a = idleA + (1f - idleA) * ll.activeAnim;
                if (userBrowsing && i == hoverIdx) a = 0.96f;
                activePaint.setShader(null);
                activePaint.setAlpha(Math.round(a * 255f));
                if (!userBrowsing && ll.activeAnim < 0.35f) {
                    if (deltaIdx >= 3) activePaint.setMaskFilter(blurFar);
                    else if (deltaIdx == 2) activePaint.setMaskFilter(blurNear);
                    else activePaint.setMaskFilter(null);
                } else {
                    activePaint.setMaskFilter(null);
                }
                ll.activeLayout.draw(canvas);
                activePaint.setMaskFilter(null);
                if (ll.transLayout != null) {
                    canvas.translate(0f, ll.activeLayout.getHeight() + transGap);
                    transPaint.setAlpha(Math.round(a * 0.72f * 255f));
                    ll.transLayout.draw(canvas);
                }
            }
            canvas.restore();
        }

        // 前奏 / 间奏三点呼吸动效
        if (!userBrowsing && isInInterlude()) {
            float prog = interludeProgress();
            float dotsY;
            if (activeIdx < 0) {
                dotsY = (lines.get(0).centerY - lines.get(0).height * 0.5f - 22f * density) - scrollY;
            } else {
                LyricLine cur = lines.get(activeIdx);
                dotsY = (cur.centerY + cur.height * 0.5f + 16f * density) - scrollY;
            }
            drawInterludeDots(canvas, w, dotsY, prog);
            needAnim = true;
        }

        // 上下边缘柔和渐隐遮罩（DST_IN）
        if (lastFadeH != h) {
            lastFadeH = h;
            float topStop = Math.min(0.18f, (48f * density) / Math.max(1f, h));
            float botStop = Math.max(0.80f, 1f - (56f * density) / Math.max(1f, h));
            fadeMaskPaint.setShader(new LinearGradient(
                    0f, 0f, 0f, h,
                    new int[]{0x00000000, 0xFF000000, 0xFF000000, 0x00000000},
                    new float[]{0f, topStop, botStop, 1f},
                    Shader.TileMode.CLAMP));
        }
        canvas.drawRect(0f, 0f, w, h, fadeMaskPaint);
        canvas.restoreToCount(layerId);

        // 浏览态中心时间参考线 + 右侧可点击跳转胶囊
        hoverIdx = closestIdx;
        if (userBrowsing && hoverIdx >= 0 && hoverIdx < lines.size()) {
            LyricLine hl = lines.get(hoverIdx);
            float pillW = 62f * density;
            float pillH = 24f * density;
            float pillR = pillH * 0.5f;
            float pxRight = w - sidePad;
            float pxLeft = pxRight - pillW;
            guidePillRect.set(pxLeft, sweetY - pillR, pxRight, sweetY + pillR);
            canvas.drawLine(sidePad, sweetY, pxLeft - 8f * density, sweetY, guidePaint);
            canvas.drawRoundRect(guidePillRect, pillR, pillR, guidePillPaint);
            Paint.FontMetrics fm = guideTextPaint.getFontMetrics();
            float baseY = sweetY - (fm.ascent + fm.descent) * 0.5f;
            canvas.drawText("▶ " + formatMs(hl.timeMs), guidePillRect.centerX(), baseY, guideTextPaint);
        }

        if (needAnim) {
            postInvalidateOnAnimation();
        }
    }

    private static int boostAccentForLyrics(int accent) {
        float[] hsv = new float[3];
        Color.colorToHSV(accent, hsv);
        hsv[1] = Math.max(0.52f, Math.min(0.88f, hsv[1] < 0.18f ? 0.62f : hsv[1] * 1.18f));
        hsv[2] = Math.max(0.90f, hsv[2]);
        return Color.HSVToColor(255, hsv);
    }

    private void drawActiveKaraoke(Canvas canvas, LyricLine ll) {
        StaticLayout lay = ll.activeLayout;
        if (lay == null) return;
        int sweepCol = boostAccentForLyrics(accentColor);
        float sungChars;
        if (ll.words != null && !ll.words.isEmpty()) {
            sungChars = wordSweepCharPos(ll, currentPosMs);
        } else {
            // 普通 LRC 同样平滑逐字扫光，避免死板单色静态行
            long nextT = (activeIdx >= 0 && activeIdx + 1 < lines.size())
                    ? lines.get(activeIdx + 1).timeMs
                    : (ll.timeMs + 3600L);
            long span = Math.max(900L, Math.min(6200L, nextT - ll.timeMs));
            float p = Math.max(0f, Math.min(1f, (currentPosMs - ll.timeMs) / (float) span));
            sungChars = ll.text.length() * p;
        }
        int count = lay.getLineCount();
        for (int r = 0; r < count; r++) {
            int ls = lay.getLineStart(r);
            int le = lay.getLineEnd(r);
            float top = lay.getLineTop(r) - 4f * density;
            float bot = lay.getLineBottom(r) + 4f * density;
            canvas.save();
            canvas.clipRect(-sidePad, top, ll.cachedWidth + sidePad, bot);
            if (sungChars >= le) {
                activePaint.setShader(null);
                activePaint.setColor(sweepCol);
                activePaint.setAlpha(255);
                lay.draw(canvas);
            } else if (sungChars <= ls) {
                activePaint.setShader(null);
                activePaint.setColor(0xF5FFFFFF);
                activePaint.setAlpha(245);
                lay.draw(canvas);
            } else {
                float frac = (sungChars - ls) / Math.max(1f, le - ls);
                float edge = Math.max(0.01f, Math.min(0.99f, frac));
                float soft = Math.min(1f, edge + 0.045f);
                float left = lay.getLineLeft(r);
                float right = Math.max(left + 2f, lay.getLineRight(r));
                activePaint.setAlpha(255);
                activePaint.setShader(new LinearGradient(
                        left, 0f, right, 0f,
                        new int[]{sweepCol, sweepCol, 0xF5FFFFFF},
                        new float[]{0f, edge, soft},
                        Shader.TileMode.CLAMP));
                lay.draw(canvas);
                activePaint.setShader(null);
            }
            canvas.restore();
        }
        activePaint.setColor(Color.WHITE);
    }

    private void drawInterludeDots(Canvas canvas, int viewW, float cy, float prog) {
        float pulse = 0.5f + 0.5f * (float) Math.sin(SystemClock.elapsedRealtime() * 0.0045);
        float gap = 14f * density;
        float startX = centered ? (viewW * 0.5f - gap) : (sidePad + 6f * density);
        for (int k = 0; k < 3; k++) {
            float thresh = (k + 1) / 3f;
            float lit = Math.max(0f, Math.min(1f, (prog - (thresh - 0.33f)) / 0.33f));
            float r = (3.4f + 1.6f * lit * pulse) * density;
            dotPaint.setColor(lit > 0.05f ? MusicThemeExtractor.mixColor(0x99FFFFFF, accentColor, 0.35f * lit) : 0x55FFFFFF);
            dotPaint.setAlpha(Math.round((0.32f + 0.62f * lit * (0.7f + 0.3f * pulse)) * 255f));
            canvas.drawCircle(startX + k * gap, cy, r, dotPaint);
        }
    }

    private static float wordSweepCharPos(LyricLine ll, long posMs) {
        if (ll.words == null || ll.words.isEmpty()) return ll.text.length();
        float doneChars = 0f;
        for (int i = 0; i < ll.words.size(); i++) {
            WordSeg w = ll.words.get(i);
            long nextT = (i + 1 < ll.words.size()) ? ll.words.get(i + 1).timeMs : (w.timeMs + 420L);
            if (posMs >= nextT) {
                doneChars += w.text.length();
            } else if (posMs > w.timeMs) {
                float span = Math.max(60f, nextT - w.timeMs);
                float p = (posMs - w.timeMs) / span;
                return doneChars + w.text.length() * p;
            } else {
                break;
            }
        }
        return doneChars;
    }

    private float minScroll() {
        return lines.isEmpty() ? 0f : scrollForIndex(0) - 48f * density;
    }

    private float maxScroll() {
        return lines.isEmpty() ? 0f : scrollForIndex(lines.size() - 1) + 48f * density;
    }

    @Override
    public boolean onTouchEvent(MotionEvent ev) {
        if (lines.isEmpty()) {
            if (ev.getActionMasked() == MotionEvent.ACTION_UP) {
                long now = SystemClock.elapsedRealtime();
                if (now - lastNonSeekTapMs < 280L && doubleTapListener != null) {
                    lastNonSeekTapMs = 0L;
                    doubleTapListener.onDoubleTap();
                } else {
                    lastNonSeekTapMs = now;
                }
                return true;
            }
            return true;
        }
        if (velocityTracker == null) velocityTracker = VelocityTracker.obtain();
        velocityTracker.addMovement(ev);

        switch (ev.getActionMasked()) {
            case MotionEvent.ACTION_DOWN:
                scroller.forceFinished(true);
                downX = ev.getX();
                downY = ev.getY();
                lastTouchY = downY;
                dragging = false;
                rejectedToParent = false;
                if (getParent() != null) getParent().requestDisallowInterceptTouchEvent(true);
                return true;
            case MotionEvent.ACTION_MOVE: {
                if (rejectedToParent) return false;
                float totalDx = ev.getX() - downX;
                float totalDy = ev.getY() - downY;
                if (!dragging) {
                    if (Math.abs(totalDx) > touchSlop && Math.abs(totalDx) > Math.abs(totalDy) * 1.25f) {
                        rejectedToParent = true;
                        if (getParent() != null) getParent().requestDisallowInterceptTouchEvent(false);
                        return false;
                    }
                    if (Math.abs(totalDy) > touchSlop && Math.abs(totalDy) >= Math.abs(totalDx) * 1.05f) {
                        dragging = true;
                        userBrowsing = true;
                        scrollVel = 0f;
                    }
                }
                if (dragging) {
                    float dy = ev.getY() - lastTouchY;
                    scrollY -= dy;
                    float mn = minScroll();
                    float mx = maxScroll();
                    if (scrollY < mn) scrollY = mn + (scrollY - mn) * 0.35f;
                    else if (scrollY > mx) scrollY = mx + (scrollY - mx) * 0.35f;
                    targetScrollY = scrollY;
                    lastTouchY = ev.getY();
                    browseEndAtMs = SystemClock.elapsedRealtime() + 2800L;
                    invalidate();
                }
                return true;
            }
            case MotionEvent.ACTION_UP:
            case MotionEvent.ACTION_CANCEL: {
                if (getParent() != null) getParent().requestDisallowInterceptTouchEvent(false);
                if (rejectedToParent) {
                    recycleVelocity();
                    return false;
                }
                if (dragging) {
                    dragging = false;
                    velocityTracker.computeCurrentVelocity(1000, maxFlingVel);
                    float vy = velocityTracker.getYVelocity();
                    if (Math.abs(vy) > 120f) {
                        scroller.fling(0, Math.round(scrollY), 0, Math.round(-vy),
                                0, 0, Math.round(minScroll()), Math.round(maxScroll()), 0, Math.round(36f * density));
                    } else {
                        targetScrollY = Math.max(minScroll(), Math.min(maxScroll(), scrollY));
                    }
                    browseEndAtMs = SystemClock.elapsedRealtime() + 2800L;
                    postInvalidateOnAnimation();
                } else if (ev.getActionMasked() == MotionEvent.ACTION_UP) {
                    if (userBrowsing && hoverIdx >= 0 && hoverIdx < lines.size()
                            && guidePillRect.contains(ev.getX(), ev.getY())) {
                        performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
                        userBrowsing = false;
                        if (seekListener != null) seekListener.onSeek(lines.get(hoverIdx).timeMs);
                        recycleVelocity();
                        return true;
                    }
                    float tapWorldY = ev.getY() + scrollY;
                    int hitIdx = -1;
                    for (int i = 0; i < lines.size(); i++) {
                        LyricLine ll = lines.get(i);
                        if (tapWorldY >= ll.centerY - ll.height * 0.55f - lineGap * 0.45f
                                && tapWorldY <= ll.centerY + ll.height * 0.55f + lineGap * 0.45f) {
                            hitIdx = i;
                            break;
                        }
                    }
                    if (hitIdx >= 0 && (userBrowsing || hitIdx != activeIdx)) {
                        performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
                        userBrowsing = false;
                        if (seekListener != null) seekListener.onSeek(lines.get(hitIdx).timeMs);
                    } else {
                        long now = SystemClock.elapsedRealtime();
                        if (now - lastNonSeekTapMs < 280L && doubleTapListener != null) {
                            lastNonSeekTapMs = 0L;
                            performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
                            doubleTapListener.onDoubleTap();
                        } else {
                            lastNonSeekTapMs = now;
                        }
                    }
                }
                recycleVelocity();
                return true;
            }
            default:
                return super.onTouchEvent(ev);
        }
    }

    private void recycleVelocity() {
        if (velocityTracker != null) {
            velocityTracker.recycle();
            velocityTracker = null;
        }
    }

    private static long parseStamp(String mStr, String sStr, String fracStr) {
        long min = Long.parseLong(mStr);
        long sec = Long.parseLong(sStr);
        long ms = 0L;
        if (fracStr != null && !fracStr.isEmpty()) {
            long f = Long.parseLong(fracStr);
            if (fracStr.length() == 1) ms = f * 100L;
            else if (fracStr.length() == 2) ms = f * 10L;
            else ms = f;
        }
        return min * 60_000L + sec * 1000L + ms;
    }

    private static String formatMs(long ms) {
        long totalS = Math.max(0L, ms / 1000L);
        return String.format(Locale.US, "%d:%02d", totalS / 60L, totalS % 60L);
    }
}
