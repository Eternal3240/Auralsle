package com.auraisle.companion;

import android.app.Activity;
import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Matrix;
import android.graphics.Paint;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.view.GestureDetector;
import android.view.Gravity;
import android.view.HapticFeedbackConstants;
import android.view.MotionEvent;
import android.view.ScaleGestureDetector;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.widget.Button;
import android.widget.LinearLayout;
import android.widget.TextView;
import android.widget.Toast;

import org.json.JSONObject;

import java.io.ByteArrayOutputStream;
import java.util.concurrent.atomic.AtomicBoolean;

/**
 * 实景控屏（RemoteScreenActivity）：
 * - 实时自动刷新（默认 1.1s，单线程防堆积）电脑屏幕预览。
 * - 支持双指捏合缩放（1x..4x）、放大后单指拖动平移。
 * - 单击画面任意位置即可按精确屏幕归一化坐标远程点击电脑（左键 / 双击 / 右键可切），并带视觉点击波纹反馈。
 */
public class RemoteScreenActivity extends Activity {
    private static final String[] CLICK_MODES = new String[]{"left", "double", "right"};
    private static final String[] CLICK_LABELS = new String[]{"左键", "双击", "右键"};

    private Prefs prefs;
    private final Handler main = new Handler(Looper.getMainLooper());
    private InteractiveScreenView screenView;
    private TextView statusTv;
    private Button liveBtn;
    private Button modeBtn;

    private volatile boolean active = false;
    private volatile boolean autoLive = true;
    private final AtomicBoolean inFlight = new AtomicBoolean(false);
    private int clickModeIdx = 0;
    private Thread loopThread;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        AuraClient.init(this);
        prefs = new Prefs(this);

        LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        root.setBackgroundColor(0xFF070A0F);

        final LinearLayout topBar = new LinearLayout(this);
        topBar.setOrientation(LinearLayout.HORIZONTAL);
        topBar.setGravity(Gravity.CENTER_VERTICAL);
        topBar.setBackgroundColor(0xFF0F1520);
        topBar.setPadding(dp(10), dp(10), dp(10), dp(10));

        Button closeBtn = pillBtn("关闭", 0xFF1E2634, Color.WHITE);
        closeBtn.setOnClickListener(v -> finish());
        topBar.addView(closeBtn);
        topBar.addView(hspace(5));

        modeBtn = pillBtn("点击:左键", 0xFF1E2634, 0xFF7DD3FC);
        modeBtn.setOnClickListener(v -> {
            clickModeIdx = (clickModeIdx + 1) % CLICK_MODES.length;
            modeBtn.setText("点击:" + CLICK_LABELS[clickModeIdx]);
            toast("已切换为点按发送「" + CLICK_LABELS[clickModeIdx] + "」");
        });
        topBar.addView(modeBtn);
        topBar.addView(hspace(5));

        liveBtn = pillBtn("实时 开", 0xFF065F46, Color.WHITE);
        liveBtn.setOnClickListener(v -> {
            autoLive = !autoLive;
            liveBtn.setText(autoLive ? "实时 开" : "实时 关");
            liveBtn.setBackground(round(autoLive ? 0xFF065F46 : 0xFF1E2634, 12));
            if (autoLive) triggerRefreshOnce();
        });
        topBar.addView(liveBtn);
        topBar.addView(new View(this), new LinearLayout.LayoutParams(0, 1, 1f));

        Button saveBtn = pillBtn("存相册", 0xFF1E2634, Color.WHITE);
        saveBtn.setOnClickListener(v -> {
            final Bitmap bmp = screenView != null ? screenView.getBitmap() : null;
            if (bmp == null) { toast("暂无画面可保存"); return; }
            new Thread(() -> {
                ByteArrayOutputStream bos = new ByteArrayOutputStream();
                bmp.compress(Bitmap.CompressFormat.JPEG, 92, bos);
                Uri u = AuraClient.saveImageBytesToGallery(this, bos.toByteArray(),
                        "AuraPC_" + System.currentTimeMillis() + ".jpg", "image/jpeg");
                main.post(() -> toast(u != null ? "已保存到相册 Pictures/AuraIsle ✓" : "保存失败"));
            }, "aura-shot-save").start();
        });
        topBar.addView(saveBtn);
        topBar.addView(hspace(5));

        Button refBtn = pillBtn("刷新", 0xFF2B8CFF, Color.WHITE);
        refBtn.setOnClickListener(v -> triggerRefreshOnce());
        topBar.addView(refBtn);
        root.addView(topBar, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        statusTv = new TextView(this);
        statusTv.setText("正在连接电脑画面…（点按画面可直点电脑，双指缩放）");
        statusTv.setTextColor(0xFF94A3B8);
        statusTv.setTextSize(11f);
        statusTv.setGravity(Gravity.CENTER);
        statusTv.setBackgroundColor(0xFF0B1018);
        statusTv.setPadding(dp(10), dp(4), dp(10), dp(4));
        root.addView(statusTv, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        screenView = new InteractiveScreenView(this);
        screenView.setOnTapListener((xNorm, yNorm) -> {
            final String btn = CLICK_MODES[clickModeIdx];
            new Thread(() -> {
                boolean ok = AuraClient.postRemoteAbsClick(prefs, xNorm, yNorm, btn);
                if (!ok) {
                    main.post(() -> toast("点击需要「已信任设备」，请在连接页申请信任"));
                } else {
                    main.postDelayed(this::triggerRefreshOnce, 300L);
                }
            }, "aura-abs-click").start();
        });
        root.addView(screenView, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f));

        final LinearLayout botBar = new LinearLayout(this);
        botBar.setOrientation(LinearLayout.HORIZONTAL);
        botBar.setBackgroundColor(0xFF0F1520);
        botBar.setPadding(dp(8), dp(8), dp(8), dp(10));
        String[] labels = new String[]{"Esc", "↵", "⌫", "Alt+Tab", "显桌面", "重置缩放"};
        String[] codes = new String[]{"esc", "enter", "backspace", "alt_tab", "show_desktop", "__reset__"};
        for (int i = 0; i < labels.length; i++) {
            final String code = codes[i];
            Button b = pillBtn(labels[i], 0xFF1E2634, Color.WHITE);
            b.setTextSize(11f);
            b.setOnClickListener(v -> {
                v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
                if ("__reset__".equals(code)) {
                    screenView.resetZoom();
                } else {
                    sendKey(code);
                    main.postDelayed(this::triggerRefreshOnce, 350L);
                }
            });
            botBar.addView(b, new LinearLayout.LayoutParams(0, dp(36), 1f));
            if (i < labels.length - 1) botBar.addView(hspace(4));
        }
        root.addView(botBar, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        root.setOnApplyWindowInsetsListener((v, insets) -> {
            int top = Build.VERSION.SDK_INT >= 30
                    ? insets.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout()).top
                    : insets.getSystemWindowInsetTop();
            int bot = Build.VERSION.SDK_INT >= 30
                    ? insets.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout()).bottom
                    : insets.getSystemWindowInsetBottom();
            topBar.setPadding(dp(10), top + dp(8), dp(10), dp(8));
            botBar.setPadding(dp(8), dp(8), dp(8), bot + dp(10));
            return insets;
        });

        setContentView(root);
        configureBars();
    }

    @Override
    protected void onResume() {
        super.onResume();
        active = true;
        startLoop();
    }

    @Override
    protected void onPause() {
        active = false;
        super.onPause();
    }

    private void startLoop() {
        if (loopThread != null && loopThread.isAlive()) return;
        loopThread = new Thread(() -> {
            triggerRefreshBlocking();
            while (active) {
                try { Thread.sleep(1100L); } catch (InterruptedException e) { break; }
                if (!active) break;
                if (autoLive) triggerRefreshBlocking();
            }
        }, "aura-live-screen");
        loopThread.setDaemon(true);
        loopThread.start();
    }

    private void triggerRefreshOnce() {
        new Thread(this::triggerRefreshBlocking, "aura-shot-one").start();
    }

    private void triggerRefreshBlocking() {
        if (!inFlight.compareAndSet(false, true)) return;
        try {
            final long t0 = System.currentTimeMillis();
            final Bitmap bmp = AuraClient.fetchRemoteScreenshot(prefs, 1280);
            final long ms = System.currentTimeMillis() - t0;
            main.post(() -> {
                if (screenView != null) screenView.setBitmap(bmp);
                if (statusTv != null) {
                    statusTv.setText(bmp.getWidth() + "×" + bmp.getHeight() + " · " + ms + "ms · 点按画面即可直点电脑");
                    statusTv.setTextColor(0xFF34D399);
                }
            });
        } catch (Throwable e) {
            final String msg = e.getMessage() == null ? e.toString() : e.getMessage();
            main.post(() -> {
                if (statusTv != null) {
                    statusTv.setText(msg);
                    statusTv.setTextColor(0xFFFBBF24);
                }
            });
        } finally {
            inFlight.set(false);
        }
    }

    private void sendKey(final String code) {
        new Thread(() -> {
            try {
                JSONObject j = new JSONObject();
                j.put("kind", "key");
                j.put("code", code);
                AuraClient.postRemoteInput(prefs, j);
            } catch (Throwable ignored) {}
        }, "aura-scr-key").start();
    }

    @SuppressWarnings("deprecation")
    private void configureBars() {
        Window w = getWindow();
        if (w == null) return;
        w.setStatusBarColor(Color.TRANSPARENT);
        w.setNavigationBarColor(Color.TRANSPARENT);
        if (Build.VERSION.SDK_INT >= 30) {
            w.setDecorFitsSystemWindows(false);
            WindowInsetsController ctrl = w.getInsetsController();
            if (ctrl != null) {
                int mask = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS
                        | WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS;
                ctrl.setSystemBarsAppearance(0, mask);
            }
        }
    }

    private Button pillBtn(String txt, int bg, int fg) {
        Button b = new Button(this);
        b.setAllCaps(false);
        b.setSingleLine(true);
        b.setText(txt);
        b.setTextSize(11.5f);
        b.setTypeface(Typeface.DEFAULT_BOLD);
        b.setTextColor(fg);
        b.setBackground(round(bg, 12));
        b.setPadding(dp(9), dp(4), dp(9), dp(4));
        b.setMinimumWidth(0);
        b.setMinimumHeight(0);
        return b;
    }

    private GradientDrawable round(int col, int r) {
        GradientDrawable d = new GradientDrawable();
        d.setColor(col);
        d.setCornerRadius(dp(r));
        return d;
    }

    private View hspace(int w) {
        View v = new View(this);
        v.setLayoutParams(new LinearLayout.LayoutParams(dp(w), 1));
        return v;
    }

    private int dp(int v) {
        return Math.round(v * getResources().getDisplayMetrics().density);
    }

    private void toast(String msg) {
        Toast.makeText(this, msg, Toast.LENGTH_SHORT).show();
    }

    /** 缩放平移 + 坐标反算直点视图。 */
    private static final class InteractiveScreenView extends View {
        interface OnTapListener {
            void onTapNormalized(float xNorm, float yNorm);
        }

        private final float density;
        private final Paint bmpPaint = new Paint(Paint.ANTI_ALIAS_FLAG | Paint.FILTER_BITMAP_FLAG);
        private final Paint ripplePaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint emptyPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Matrix baseMatrix = new Matrix();
        private final Matrix drawMatrix = new Matrix();
        private final Matrix invMatrix = new Matrix();
        private final float[] pt = new float[2];

        private Bitmap bitmap;
        private float userScale = 1f;
        private float panX = 0f, panY = 0f;
        private float tapX = -1f, tapY = -1f, tapAnim = -1f;
        private OnTapListener tapListener;

        private final ScaleGestureDetector scaleDet;
        private final GestureDetector gestDet;

        InteractiveScreenView(Context ctx) {
            super(ctx);
            density = ctx.getResources().getDisplayMetrics().density;
            ripplePaint.setStyle(Paint.Style.STROKE);
            ripplePaint.setStrokeWidth(2.6f * density);
            emptyPaint.setColor(0xFF64748B);
            emptyPaint.setTextSize(13f * density);
            emptyPaint.setTextAlign(Paint.Align.CENTER);

            scaleDet = new ScaleGestureDetector(ctx, new ScaleGestureDetector.SimpleOnScaleGestureListener() {
                @Override
                public boolean onScale(ScaleGestureDetector d) {
                    float next = Math.max(1f, Math.min(4f, userScale * d.getScaleFactor()));
                    userScale = next;
                    if (next <= 1.02f) { panX = 0f; panY = 0f; }
                    invalidate();
                    return true;
                }
            });
            gestDet = new GestureDetector(ctx, new GestureDetector.SimpleOnGestureListener() {
                @Override
                public boolean onDown(MotionEvent e) { return true; }

                @Override
                public boolean onScroll(MotionEvent e1, MotionEvent e2, float dx, float dy) {
                    if (userScale > 1.02f) {
                        panX -= dx;
                        panY -= dy;
                        float limX = getWidth() * (userScale - 1f) * 0.55f;
                        float limY = getHeight() * (userScale - 1f) * 0.55f;
                        panX = Math.max(-limX, Math.min(limX, panX));
                        panY = Math.max(-limY, Math.min(limY, panY));
                        invalidate();
                        return true;
                    }
                    return false;
                }

                @Override
                public boolean onSingleTapConfirmed(MotionEvent e) {
                    if (bitmap == null) return true;
                    recomputeMatrix();
                    if (drawMatrix.invert(invMatrix)) {
                        pt[0] = e.getX();
                        pt[1] = e.getY();
                        invMatrix.mapPoints(pt);
                        float bx = pt[0], by = pt[1];
                        if (bx >= 0f && by >= 0f && bx <= bitmap.getWidth() && by <= bitmap.getHeight()) {
                            float nx = bx / bitmap.getWidth();
                            float ny = by / bitmap.getHeight();
                            performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
                            tapX = e.getX();
                            tapY = e.getY();
                            tapAnim = 0f;
                            invalidate();
                            if (tapListener != null) tapListener.onTapNormalized(nx, ny);
                        }
                    }
                    return true;
                }

                @Override
                public boolean onDoubleTap(MotionEvent e) {
                    if (userScale > 1.2f) {
                        resetZoom();
                    } else {
                        userScale = 2.2f;
                        invalidate();
                    }
                    return true;
                }
            });
        }

        void setOnTapListener(OnTapListener l) { this.tapListener = l; }

        void setBitmap(Bitmap b) {
            this.bitmap = b;
            invalidate();
        }

        Bitmap getBitmap() { return bitmap; }

        void resetZoom() {
            userScale = 1f;
            panX = 0f;
            panY = 0f;
            invalidate();
        }

        private void recomputeMatrix() {
            int vw = getWidth(), vh = getHeight();
            if (bitmap == null || vw <= 0 || vh <= 0) return;
            int bw = bitmap.getWidth(), bh = bitmap.getHeight();
            float s = Math.min((float) vw / bw, (float) vh / bh);
            float tx = (vw - bw * s) * 0.5f;
            float ty = (vh - bh * s) * 0.5f;
            baseMatrix.reset();
            baseMatrix.setScale(s, s);
            baseMatrix.postTranslate(tx, ty);
            drawMatrix.set(baseMatrix);
            drawMatrix.postScale(userScale, userScale, vw * 0.5f, vh * 0.5f);
            drawMatrix.postTranslate(panX, panY);
        }

        @Override
        public boolean onTouchEvent(MotionEvent event) {
            boolean s = scaleDet.onTouchEvent(event);
            boolean g = gestDet.onTouchEvent(event);
            return s || g || super.onTouchEvent(event);
        }

        @Override
        protected void onDraw(Canvas canvas) {
            int vw = getWidth(), vh = getHeight();
            if (bitmap == null) {
                canvas.drawText("正在加载电脑实时画面…", vw * 0.5f, vh * 0.5f, emptyPaint);
                return;
            }
            recomputeMatrix();
            canvas.drawBitmap(bitmap, drawMatrix, bmpPaint);
            if (tapAnim >= 0f && tapX >= 0f) {
                float r = (8f + 34f * tapAnim) * density;
                int a = Math.round((1f - tapAnim) * 235);
                ripplePaint.setColor(Color.argb(a, 56, 189, 248));
                canvas.drawCircle(tapX, tapY, r, ripplePaint);
                tapAnim += 0.08f;
                if (tapAnim > 1f) tapAnim = -1f;
                else postInvalidateOnAnimation();
            }
        }
    }
}
