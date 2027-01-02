package com.auraisle.companion;

import android.app.Activity;
import android.content.Context;
import android.content.res.Configuration;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.BitmapShader;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Matrix;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RectF;
import android.graphics.Shader;
import android.graphics.SurfaceTexture;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.media.MediaCodec;
import android.media.MediaFormat;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.text.Editable;
import android.text.TextWatcher;
import android.view.Gravity;
import android.view.HapticFeedbackConstants;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.ScaleGestureDetector;
import android.view.Surface;
import android.view.TextureView;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.view.WindowManager;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputMethodManager;
import android.widget.Button;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.HorizontalScrollView;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;
import android.widget.Toast;

import org.json.JSONArray;
import org.json.JSONObject;

import java.io.ByteArrayOutputStream;
import java.net.HttpURLConnection;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.List;
import java.util.Locale;
import java.util.concurrent.atomic.AtomicBoolean;

/**
 * 实景控屏 v6.18（真全屏沉浸横屏重构）：
 * - 100% 无边框全屏画面 + 可拖拽贴边灵动胶囊把手 + 双侧毛玻璃工具抽屉（零白描边、零外阴影）
 * - 默认 1080p60 硬件 H.264 直解（支持多显示器切换、隐私遮罩黑屏控机、等比适应/铺满裁边、音画同步）
 * - 双操控模式：触屏直点（长按 320ms 弹出 2.2x 放大镜准星） ↔ 精准指针（全屏相对触控板 + 双击拖拽）
 * - 完整多指手势（双指右键/双轴滚轮/缩放平移、三指下滑键盘/左右切虚拟桌面）+ 粘滞组合键条 + 语音/中文输入法
 * - 侧边快捷叠层：影音遥控（快退/播停/快进/音量/全屏） / 轻游戏键位（WASD + Space/↵/Esc/Shift）
 */
public class RemoteScreenActivity extends Activity {
    private static final String[] CLICK_MODES = new String[]{"left", "double", "right"};
    private static final String[] CLICK_LABELS = new String[]{"左键", "双击", "右键"};
    private static final String[] PRESET_LABELS = new String[]{"1080p60", "1080p30", "720p60"};
    private static final int[] PRESET_MAX_W = new int[]{1920, 1920, 1280};
    private static final int[] PRESET_FPS = new int[]{60, 30, 60};
    private static final int[] PRESET_BITRATE = new int[]{8_000_000, 5_000_000, 4_000_000};
    private static final int[] PRESET_QUAL = new int[]{82, 76, 70};

    private static final int OVERLAY_OFF = 0;
    private static final int OVERLAY_MEDIA = 1;
    private static final int OVERLAY_GAME = 2;

    private static final int MODE_NATIVE_TOUCH = 0;
    private static final int MODE_TRACKPAD = 1;
    private static final int MODE_DIRECT_MOUSE = 2;
    private static final String[] TOUCH_MODE_LABELS = new String[]{"原生触屏", "精准触控板", "直点鼠标"};

    public static final String EXTRA_PC_KEY = "pc_key";

    private Prefs prefs;
    private volatile AuraClient.Endpoint currentEp;
    private final Handler main = new Handler(Looper.getMainLooper());

    private FrameLayout root;
    private TextureView h264View;
    private JpegDisplayView jpegView;
    private ControlOverlayView controlOverlay;
    private TextView miniStatsPill;
    private TextView zoomResetPill;
    private TextView handlePill;
    private ScrollView leftDrawer, rightDrawer;
    private LinearLayout sideOverlayLeft, sideOverlayRight;
    private LinearLayout kbdStrip;
    private EditText imeBridge;
    private boolean imeSuppress = false;

    private Button pcSwitchBtn, monitorBtn, qualBtn, fillBtn, audioSyncBtn, privacyBtn, liveBtn, statsToggleBtn;
    private Button ctrlModeBtn, clickModeBtn, kbdToggleBtn, overlayModeBtn;
    private Button modCtrlBtn, modShiftBtn, modAltBtn, modWinBtn;
    private boolean modCtrl = false, modShift = false, modAlt = false, modWin = false;

    private final AtomicBoolean active = new AtomicBoolean(false);
    private final AtomicBoolean streamGenCancel = new AtomicBoolean(false);
    private final AtomicBoolean fallbackInFlight = new AtomicBoolean(false);
    private final HttpURLConnection[] activeConn = new HttpURLConnection[1];
    private volatile boolean autoLive = true;
    private volatile boolean useFallbackPolling = false;
    private volatile boolean forceJpegMode = false;
    private volatile boolean currentModeH264 = false;
    private volatile int videoW = 1920;
    private volatile int videoH = 1080;
    private int clickModeIdx = 0;
    private int presetIdx = 0;
    private int monitorIdx = 0;
    private final List<String> monitorLabels = new ArrayList<>();
    private boolean fillCrop = false;
    private int touchMode = MODE_NATIVE_TOUCH;
    private boolean cursorMode = false;
    private volatile boolean nativeTouchSupported = false;
    private volatile AuraClient.RemoteInputUdpClient udpInputClient;
    private boolean showStatsPill = true;
    private boolean privacyActive = false;
    private boolean drawersOpen = false;
    private int sideOverlayMode = OVERLAY_OFF;
    private int insetLeft = 0, insetRight = 0, insetTop = 0, insetBottom = 0;
    private Thread loopThread;

    // 硬件 H.264 解码器
    private final Object codecLock = new Object();
    private MediaCodec decoder;
    private Thread drainThread;
    private volatile boolean drainRunning = false;
    private int decW = 0, decH = 0;
    private long ptsUs = 0L;
    private volatile SurfaceTexture readySurfaceTex;

    // JPEG 双缓冲池
    private Bitmap spareBitmap = null;
    private final RemoteInputSender inputSender = new RemoteInputSender();

    /** 单后台合并远控输入发送器：严格 FIFO 发送点击/按键，合并高频位移/绝对拖拽/滚轮。 */
    private final class RemoteInputSender {
        private final Object lock = new Object();
        private final java.util.ArrayDeque<Runnable> discrete = new java.util.ArrayDeque<>();
        private boolean started = false;
        private volatile boolean stop = false;
        private int pendDx = 0, pendDy = 0, pendScrollX = 0, pendScrollY = 0;
        private boolean hasMoveAbs = false;
        private float absX = 0f, absY = 0f;
        private int absMon = 0;
        private AuraClient.Endpoint absEp = null, relEp = null, scrEp = null;

        private void ensure() {
            if (started) return;
            started = true;
            Thread t = new Thread(() -> {
                while (!stop) {
                    Runnable job = null;
                    int mx = 0, my = 0, sx = 0, sy = 0;
                    boolean doAbs = false;
                    float ax = 0f, ay = 0f;
                    int amon = 0;
                    AuraClient.Endpoint aep = null, rep = null, sep = null;
                    synchronized (lock) {
                        while (!stop && discrete.isEmpty() && !hasMoveAbs && pendDx == 0 && pendDy == 0 && pendScrollX == 0 && pendScrollY == 0) {
                            try { lock.wait(); } catch (InterruptedException ignored) { return; }
                        }
                        if (stop) break;
                        if (!discrete.isEmpty()) {
                            job = discrete.pollFirst();
                        } else if (hasMoveAbs) {
                            doAbs = true;
                            ax = absX; ay = absY; amon = absMon; aep = absEp;
                            hasMoveAbs = false;
                        } else if (pendDx != 0 || pendDy != 0) {
                            mx = Math.max(-400, Math.min(400, pendDx));
                            my = Math.max(-400, Math.min(400, pendDy));
                            pendDx -= mx; pendDy -= my;
                            rep = relEp;
                        } else if (pendScrollX != 0 || pendScrollY != 0) {
                            sx = Math.max(-1200, Math.min(1200, pendScrollX));
                            sy = Math.max(-1200, Math.min(1200, pendScrollY));
                            pendScrollX -= sx; pendScrollY -= sy;
                            sep = scrEp;
                        }
                    }
                    try {
                        if (job != null) {
                            job.run();
                        } else if (doAbs && aep != null) {
                            AuraClient.postRemoteMoveAbs(prefs, aep, ax, ay, amon);
                        } else if ((mx != 0 || my != 0) && rep != null) {
                            JSONObject j = new JSONObject();
                            j.put("kind", "move");
                            j.put("dx", mx);
                            j.put("dy", my);
                            AuraClient.postRemoteInput(prefs, rep, j);
                        } else if ((sx != 0 || sy != 0) && sep != null) {
                            if (Math.abs(sy) >= 8) {
                                JSONObject j = new JSONObject();
                                j.put("kind", "scroll");
                                j.put("dy", sy);
                                AuraClient.postRemoteInput(prefs, sep, j);
                            }
                            if (Math.abs(sx) >= 12) {
                                AuraClient.postRemoteHScroll(prefs, sep, sx);
                            }
                        }
                    } catch (Throwable ignored) {}
                }
            }, "aura-scr-input");
            t.setDaemon(true);
            t.start();
        }

        void enqueueDiscrete(Runnable r) {
            synchronized (lock) {
                if (discrete.size() >= 32) discrete.pollFirst();
                discrete.addLast(r);
                ensure();
                lock.notifyAll();
            }
        }

        void enqueueMoveAbs(AuraClient.Endpoint ep, float x, float y, int mon) {
            synchronized (lock) {
                absEp = ep;
                absX = x;
                absY = y;
                absMon = mon;
                hasMoveAbs = true;
                ensure();
                lock.notifyAll();
            }
        }

        void enqueueMoveRel(AuraClient.Endpoint ep, int dx, int dy) {
            if (dx == 0 && dy == 0) return;
            synchronized (lock) {
                relEp = ep;
                pendDx += dx;
                pendDy += dy;
                ensure();
                lock.notifyAll();
            }
        }

        void enqueueScroll(AuraClient.Endpoint ep, int dx, int dy) {
            if (dx == 0 && dy == 0) return;
            synchronized (lock) {
                scrEp = ep;
                pendScrollX += dx;
                pendScrollY += dy;
                ensure();
                lock.notifyAll();
            }
        }

        void shutdown() {
            stop = true;
            synchronized (lock) { lock.notifyAll(); }
        }
    }
    private volatile Bitmap currentBitmap = null;

    // 统一缩放/平移矩阵
    private float viewScale = 1f, panX = 0f, panY = 0f;
    private final Matrix baseMatrix = new Matrix();
    private final Matrix drawMatrix = new Matrix();
    private final Matrix invMatrix = new Matrix();

    // 精准指针状态（仅由 PC 画面内真实 Windows 光标渲染，消除双光标与错位）
    private long lastMovePostMs = 0L;
    private int pendingMoveDx = 0, pendingMoveDy = 0;
    private long lastScrollPostMs = 0L;

    private int fpsCounter = 0;
    private long fpsWindowStart = 0L;
    private int displayFps = 0;
    private String lastCodecTag = "H.264";
    private final Runnable dimHandleTask = () -> {
        if (handlePill != null && !drawersOpen) {
            handlePill.animate().alpha(0.36f).setDuration(300).start();
        }
    };

    // 主题色（深色控屏界面，无白描边、无阴影）
    private static final int C_BG = 0xFF05070B;
    private static final int C_PANEL = 0xE60D141F;
    private static final int C_BTN = 0xFF1A2332;
    private static final int C_BTN_ON = 0xFF0B5F47;
    private static final int C_ACCENT = 0xFF2B8CFF;
    private static final int C_ACCENT_SOFT = 0x332B8CFF;
    private static final int C_INK = 0xFFF1F5F9;
    private static final int C_DIM = 0xFF94A3B8;
    private static final int C_GREEN = 0xFF34D399;
    private static final int C_AMBER = 0xFFFBBF24;
    private static final int C_RED = 0xFFB91C1C;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        AuraClient.init(this);
        prefs = new Prefs(this);
        String reqPcKey = getIntent() != null ? getIntent().getStringExtra(EXTRA_PC_KEY) : null;
        currentEp = resolveInitialEndpoint(reqPcKey);

        root = new FrameLayout(this);
        root.setBackgroundColor(C_BG);

        // 1) 100% 全屏画面层
        h264View = new TextureView(this);
        h264View.setVisibility(View.GONE);
        h264View.setSurfaceTextureListener(new TextureView.SurfaceTextureListener() {
            @Override
            public void onSurfaceTextureAvailable(SurfaceTexture surface, int width, int height) {
                readySurfaceTex = surface;
                updateVideoMatrix();
            }

            @Override
            public void onSurfaceTextureSizeChanged(SurfaceTexture surface, int width, int height) {
                updateVideoMatrix();
            }

            @Override
            public boolean onSurfaceTextureDestroyed(SurfaceTexture surface) {
                readySurfaceTex = null;
                releaseDecoder();
                return true;
            }

            @Override
            public void onSurfaceTextureUpdated(SurfaceTexture surface) {
                if (currentModeH264) {
                    fpsCounter++;
                    long now = System.currentTimeMillis();
                    if (now - fpsWindowStart >= 1000L) {
                        displayFps = Math.round(fpsCounter * 1000f / Math.max(1L, now - fpsWindowStart));
                        fpsCounter = 0;
                        fpsWindowStart = now;
                        lastCodecTag = "H.264";
                        updateStatsBadge(lastCodecTag + " · " + displayFps + " FPS · " + videoW + "×" + videoH, C_GREEN);
                    }
                }
            }
        });
        root.addView(h264View, new FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

        jpegView = new JpegDisplayView(this);
        root.addView(jpegView, new FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

        // 2) 统一多指手势 / 放大镜准星 / 虚拟指针覆盖层
        controlOverlay = new ControlOverlayView(this);
        root.addView(controlOverlay, new FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

        // 3) 侧边快捷叠层（影音遥控 / 轻游戏键位）
        buildSideOverlays();
        root.addView(sideOverlayLeft);
        root.addView(sideOverlayRight);

        // 4) 左上角迷你帧率/编码角标
        miniStatsPill = new TextView(this);
        miniStatsPill.setText("连接中…");
        miniStatsPill.setTextColor(C_DIM);
        miniStatsPill.setTextSize(10f);
        miniStatsPill.setTypeface(Typeface.MONOSPACE);
        miniStatsPill.setBackground(round(0xB3090E16, 12));
        miniStatsPill.setPadding(dp(8), dp(3), dp(8), dp(3));
        FrameLayout.LayoutParams statsLp = new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.TOP | Gravity.CENTER_HORIZONTAL);
        statsLp.topMargin = dp(8);
        root.addView(miniStatsPill, statsLp);

        // 5) 双侧半透明工具抽屉
        buildDrawers();
        root.addView(leftDrawer);
        root.addView(rightDrawer);

        // 6) 可拖拽贴边灵动胶囊把手
        handlePill = new TextView(this);
        handlePill.setText("🎛");
        handlePill.setTextColor(C_INK);
        handlePill.setTextSize(12.5f);
        handlePill.setTypeface(Typeface.DEFAULT_BOLD);
        handlePill.setGravity(Gravity.CENTER);
        handlePill.setBackground(round(0xCC162030, 18));
        handlePill.setPadding(dp(11), dp(7), dp(11), dp(7));
        FrameLayout.LayoutParams hpLp = new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.TOP | Gravity.START);
        hpLp.leftMargin = dp(10);
        hpLp.topMargin = dp(70);
        setupDraggableHandle(handlePill);
        root.addView(handlePill, hpLp);

        // 7) 底部悬浮软键盘 & 粘滞组合键条
        buildKeyboardStrip();
        root.addView(kbdStrip);

        // 8) 缩放还原悬浮胶囊（仅在放大时显示，轻点一键还原）
        zoomResetPill = new TextView(this);
        zoomResetPill.setTextColor(Color.WHITE);
        zoomResetPill.setTextSize(11f);
        zoomResetPill.setTypeface(Typeface.DEFAULT_BOLD);
        zoomResetPill.setBackground(round(0xCC162030, 14));
        zoomResetPill.setPadding(dp(12), dp(5), dp(12), dp(5));
        zoomResetPill.setVisibility(View.GONE);
        zoomResetPill.setOnClickListener(v -> {
            v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
            viewScale = 1f; panX = 0f; panY = 0f;
            updateVideoMatrix();
            refreshZoomPill();
        });
        FrameLayout.LayoutParams zpLp = new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.BOTTOM | Gravity.CENTER_HORIZONTAL);
        zpLp.bottomMargin = dp(12);
        root.addView(zoomResetPill, zpLp);

        root.setOnApplyWindowInsetsListener((v, insets) -> {
            if (Build.VERSION.SDK_INT >= 30) {
                android.graphics.Insets ins = insets.getInsets(WindowInsets.Type.displayCutout());
                insetLeft = ins.left;
                insetRight = ins.right;
                insetTop = ins.top;
                insetBottom = ins.bottom;
            } else {
                insetLeft = 0;
                insetRight = 0;
                insetTop = 0;
                insetBottom = 0;
            }
            applyCutoutMargins();
            return insets;
        });

        setContentView(root);
        configureBars();
        scheduleDimHandle();
        fetchMonitorsAsync();
    }

    private void applyCutoutMargins() {
        if (leftDrawer != null) {
            FrameLayout.LayoutParams lp = (FrameLayout.LayoutParams) leftDrawer.getLayoutParams();
            lp.leftMargin = Math.max(dp(6), insetLeft + dp(4));
            lp.topMargin = dp(10);
            lp.bottomMargin = dp(10);
            leftDrawer.setLayoutParams(lp);
        }
        if (rightDrawer != null) {
            FrameLayout.LayoutParams lp = (FrameLayout.LayoutParams) rightDrawer.getLayoutParams();
            lp.rightMargin = Math.max(dp(6), insetRight + dp(4));
            lp.topMargin = dp(10);
            lp.bottomMargin = dp(10);
            rightDrawer.setLayoutParams(lp);
        }
        if (sideOverlayLeft != null) {
            FrameLayout.LayoutParams lp = (FrameLayout.LayoutParams) sideOverlayLeft.getLayoutParams();
            lp.leftMargin = Math.max(dp(8), insetLeft + dp(6));
            sideOverlayLeft.setLayoutParams(lp);
        }
        if (sideOverlayRight != null) {
            FrameLayout.LayoutParams lp = (FrameLayout.LayoutParams) sideOverlayRight.getLayoutParams();
            lp.rightMargin = Math.max(dp(8), insetRight + dp(6));
            sideOverlayRight.setLayoutParams(lp);
        }
    }

    private void setupDraggableHandle(final View handle) {
        final float[] d = new float[4]; // startRawX, startRawY, startX, startY
        final boolean[] moved = new boolean[1];
        handle.setOnTouchListener((v, e) -> {
            switch (e.getActionMasked()) {
                case MotionEvent.ACTION_DOWN:
                    main.removeCallbacks(dimHandleTask);
                    handle.animate().alpha(0.95f).setDuration(100).start();
                    d[0] = e.getRawX();
                    d[1] = e.getRawY();
                    d[2] = handle.getX();
                    d[3] = handle.getY();
                    moved[0] = false;
                    return true;
                case MotionEvent.ACTION_MOVE:
                    float dx = e.getRawX() - d[0];
                    float dy = e.getRawY() - d[1];
                    if (Math.hypot(dx, dy) > dp(6)) moved[0] = true;
                    if (moved[0]) {
                        int rw = root.getWidth(), rh = root.getHeight();
                        float nx = Math.max(dp(4), Math.min(rw - handle.getWidth() - dp(4), d[2] + dx));
                        float ny = Math.max(dp(6), Math.min(rh - handle.getHeight() - dp(6), d[3] + dy));
                        handle.setX(nx);
                        handle.setY(ny);
                    }
                    return true;
                case MotionEvent.ACTION_UP:
                    if (!moved[0]) {
                        v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
                        toggleDrawers();
                    } else {
                        int rw = root.getWidth();
                        float snapX = (handle.getX() + handle.getWidth() * 0.5f < rw * 0.5f)
                                ? Math.max(dp(6), insetLeft + dp(4))
                                : Math.max(dp(6), rw - handle.getWidth() - Math.max(dp(6), insetRight + dp(4)));
                        handle.animate().x(snapX).setDuration(180).start();
                        scheduleDimHandle();
                    }
                    return true;
            }
            return false;
        });
    }

    private void scheduleDimHandle() {
        main.removeCallbacks(dimHandleTask);
        if (handlePill != null) {
            handlePill.setAlpha(0.9f);
            if (!drawersOpen) main.postDelayed(dimHandleTask, 4000L);
        }
    }

    private void toggleDrawers() {
        setDrawersOpen(!drawersOpen);
    }

    private void setDrawersOpen(boolean open) {
        drawersOpen = open;
        if (leftDrawer != null) leftDrawer.setVisibility(open ? View.VISIBLE : View.GONE);
        if (rightDrawer != null) rightDrawer.setVisibility(open ? View.VISIBLE : View.GONE);
        if (open) {
            main.removeCallbacks(dimHandleTask);
            if (handlePill != null) handlePill.setAlpha(0.95f);
            refreshAudioSyncBtn();
        } else {
            scheduleDimHandle();
        }
    }

    private void buildDrawers() {
        // 左侧抽屉：连接 / 显示器 / 画质 / 铺满 / 音画同步 / 隐私屏 / 刷新
        leftDrawer = new ScrollView(this);
        leftDrawer.setBackground(round(C_PANEL, 16));
        leftDrawer.setVerticalScrollBarEnabled(false);
        leftDrawer.setVisibility(View.GONE);
        FrameLayout.LayoutParams lLp = new FrameLayout.LayoutParams(dp(186), ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.CENTER_VERTICAL | Gravity.START);
        lLp.leftMargin = dp(8);
        leftDrawer.setLayoutParams(lLp);

        LinearLayout lCol = new LinearLayout(this);
        lCol.setOrientation(LinearLayout.VERTICAL);
        lCol.setPadding(dp(10), dp(10), dp(10), dp(10));
        lCol.addView(drawerTitle("画面与连接"));

        pcSwitchBtn = drawerBtn(shortPcName(currentEp), C_BTN, 0xFF93C5FD);
        pcSwitchBtn.setOnClickListener(v -> showPcSwitchDialog());
        lCol.addView(pcSwitchBtn, btnLp());

        monitorBtn = drawerBtn("显示器：主屏", C_BTN, C_INK);
        monitorBtn.setOnClickListener(v -> cycleMonitor());
        lCol.addView(monitorBtn, btnLp());

        qualBtn = drawerBtn("画质：" + PRESET_LABELS[presetIdx], C_BTN, 0xFFFDE68A);
        qualBtn.setOnClickListener(v -> {
            presetIdx = (presetIdx + 1) % PRESET_LABELS.length;
            qualBtn.setText("画质：" + PRESET_LABELS[presetIdx]);
            if (autoLive && !useFallbackPolling) restartStream();
            else triggerFallbackOnce();
        });
        lCol.addView(qualBtn, btnLp());

        fillBtn = drawerBtn("比例：完整适应", C_BTN, C_INK);
        fillBtn.setOnClickListener(v -> {
            fillCrop = !fillCrop;
            fillBtn.setText(fillCrop ? "比例：等比铺满" : "比例：完整适应");
            fillBtn.setBackground(round(fillCrop ? C_BTN_ON : C_BTN, 10));
            viewScale = 1f; panX = 0f; panY = 0f;
            updateVideoMatrix();
        });
        lCol.addView(fillBtn, btnLp());

        audioSyncBtn = drawerBtn("🔊 控屏声音：关", C_BTN, C_INK);
        audioSyncBtn.setOnClickListener(v -> toggleScreenAudioSync());
        lCol.addView(audioSyncBtn, btnLp());

        privacyBtn = drawerBtn("🕶 隐私遮罩：关", C_BTN, C_INK);
        privacyBtn.setOnClickListener(v -> togglePrivacyCurtain());
        lCol.addView(privacyBtn, btnLp());

        liveBtn = drawerBtn("实时流：开", C_BTN_ON, Color.WHITE);
        liveBtn.setOnClickListener(v -> {
            autoLive = !autoLive;
            liveBtn.setText(autoLive ? "实时流：开" : "实时流：关");
            liveBtn.setBackground(round(autoLive ? C_BTN_ON : C_BTN, 10));
            if (autoLive) restartStream();
            else disconnectStreamAsync();
        });
        lCol.addView(liveBtn, btnLp());

        statsToggleBtn = drawerBtn("角标：显示", C_BTN, C_DIM);
        statsToggleBtn.setOnClickListener(v -> {
            showStatsPill = !showStatsPill;
            statsToggleBtn.setText(showStatsPill ? "角标：显示" : "角标：隐藏");
            miniStatsPill.setVisibility(showStatsPill ? View.VISIBLE : View.GONE);
        });
        lCol.addView(statsToggleBtn, btnLp());

        Button refBtn = drawerBtn("↻ 强制重连 H.264", C_ACCENT, Color.WHITE);
        refBtn.setOnClickListener(v -> {
            forceJpegMode = false;
            useFallbackPolling = false;
            if (autoLive) restartStream();
            else triggerFallbackOnce();
            setDrawersOpen(false);
        });
        lCol.addView(refBtn, btnLp());
        leftDrawer.addView(lCol);

        // 右侧抽屉：操控模式 / 键盘 / 叠层 / 存相册 / 关闭
        rightDrawer = new ScrollView(this);
        rightDrawer.setBackground(round(C_PANEL, 16));
        rightDrawer.setVerticalScrollBarEnabled(false);
        rightDrawer.setVisibility(View.GONE);
        FrameLayout.LayoutParams rLp = new FrameLayout.LayoutParams(dp(186), ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.CENTER_VERTICAL | Gravity.END);
        rLp.rightMargin = dp(8);
        rightDrawer.setLayoutParams(rLp);

        LinearLayout rCol = new LinearLayout(this);
        rCol.setOrientation(LinearLayout.VERTICAL);
        rCol.setPadding(dp(10), dp(10), dp(10), dp(10));
        rCol.addView(drawerTitle("操控与快捷键"));

        touchMode = prefs.getRemoteTouchMode();
        cursorMode = (touchMode == MODE_TRACKPAD);
        ctrlModeBtn = drawerBtn(TOUCH_MODE_LABELS[touchMode], touchMode == MODE_NATIVE_TOUCH ? C_BTN_ON : (touchMode == MODE_TRACKPAD ? C_ACCENT : C_BTN), Color.WHITE);
        ctrlModeBtn.setOnClickListener(v -> {
            int next = (touchMode + 1) % 3;
            if (next == MODE_NATIVE_TOUCH && !nativeTouchSupported) {
                next = MODE_TRACKPAD;
                toast("当前电脑不支持原生触屏注入，已切换精准触控板");
            }
            applyTouchMode(next, true);
        });
        rCol.addView(ctrlModeBtn, btnLp());

        clickModeBtn = drawerBtn("点按：左键", C_BTN, 0xFF7DD3FC);
        clickModeBtn.setOnClickListener(v -> {
            clickModeIdx = (clickModeIdx + 1) % CLICK_MODES.length;
            clickModeBtn.setText("点按：" + CLICK_LABELS[clickModeIdx]);
        });
        rCol.addView(clickModeBtn, btnLp());

        kbdToggleBtn = drawerBtn("⌨ 键盘与组合键", C_BTN, C_INK);
        kbdToggleBtn.setOnClickListener(v -> {
            setDrawersOpen(false);
            toggleKeyboardStrip();
        });
        rCol.addView(kbdToggleBtn, btnLp());

        overlayModeBtn = drawerBtn("🎮 侧边叠层：关", C_BTN, C_INK);
        overlayModeBtn.setOnClickListener(v -> {
            sideOverlayMode = (sideOverlayMode + 1) % 3;
            applySideOverlayMode();
        });
        rCol.addView(overlayModeBtn, btnLp());

        Button resetBtn = drawerBtn("↺ 重置缩放", C_BTN, C_INK);
        resetBtn.setOnClickListener(v -> {
            viewScale = 1f; panX = 0f; panY = 0f;
            updateVideoMatrix();
            setDrawersOpen(false);
        });
        rCol.addView(resetBtn, btnLp());

        Button saveBtn = drawerBtn("📷 存当前帧到相册", C_BTN, C_INK);
        saveBtn.setOnClickListener(v -> {
            saveCurrentFrame();
            setDrawersOpen(false);
        });
        rCol.addView(saveBtn, btnLp());

        Button closeBtn = drawerBtn("✕ 退出实景控屏", C_RED, Color.WHITE);
        closeBtn.setOnClickListener(v -> finish());
        rCol.addView(closeBtn, btnLp());
        rightDrawer.addView(rCol);
    }

    private void buildSideOverlays() {
        sideOverlayLeft = new LinearLayout(this);
        sideOverlayLeft.setOrientation(LinearLayout.VERTICAL);
        sideOverlayLeft.setGravity(Gravity.CENTER);
        sideOverlayLeft.setVisibility(View.GONE);
        sideOverlayLeft.setLayoutParams(new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.CENTER_VERTICAL | Gravity.START));

        sideOverlayRight = new LinearLayout(this);
        sideOverlayRight.setOrientation(LinearLayout.VERTICAL);
        sideOverlayRight.setGravity(Gravity.CENTER);
        sideOverlayRight.setVisibility(View.GONE);
        sideOverlayRight.setLayoutParams(new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.CENTER_VERTICAL | Gravity.END));
    }

    private void applySideOverlayMode() {
        sideOverlayLeft.removeAllViews();
        sideOverlayRight.removeAllViews();
        if (sideOverlayMode == OVERLAY_OFF) {
            overlayModeBtn.setText("🎮 侧边叠层：关");
            overlayModeBtn.setBackground(round(C_BTN, 10));
            sideOverlayLeft.setVisibility(View.GONE);
            sideOverlayRight.setVisibility(View.GONE);
            return;
        }
        sideOverlayLeft.setVisibility(View.VISIBLE);
        sideOverlayRight.setVisibility(View.VISIBLE);
        overlayModeBtn.setBackground(round(C_ACCENT_SOFT, 10));
        if (sideOverlayMode == OVERLAY_MEDIA) {
            overlayModeBtn.setText("📺 侧边叠层：影音");
            addPadBtn(sideOverlayLeft, "⏪", () -> sendKey("left"));
            addPadBtn(sideOverlayLeft, "⏯", () -> sendKey("space"));
            addPadBtn(sideOverlayLeft, "⏩", () -> sendKey("right"));
            addPadBtn(sideOverlayRight, "🔊+", () -> sendKey("vol_up"));
            addPadBtn(sideOverlayRight, "🔊-", () -> sendKey("vol_down"));
            addPadBtn(sideOverlayRight, "全屏", () -> sendKey("f11"));
        } else {
            overlayModeBtn.setText("🎮 侧边叠层：游戏");
            addPadBtn(sideOverlayLeft, "W", () -> sendKey("w"));
            LinearLayout ad = new LinearLayout(this);
            ad.setOrientation(LinearLayout.HORIZONTAL);
            Button ba = compactKeyBtn("A", () -> sendKey("a"));
            Button bs = compactKeyBtn("S", () -> sendKey("s"));
            Button bd = compactKeyBtn("D", () -> sendKey("d"));
            ad.addView(ba, new LinearLayout.LayoutParams(dp(38), dp(38)));
            ad.addView(hspace(3));
            ad.addView(bs, new LinearLayout.LayoutParams(dp(38), dp(38)));
            ad.addView(hspace(3));
            ad.addView(bd, new LinearLayout.LayoutParams(dp(38), dp(38)));
            sideOverlayLeft.addView(ad);
            addPadBtn(sideOverlayRight, "␣ 空格", () -> sendKey("space"));
            addPadBtn(sideOverlayRight, "↵ 回车", () -> sendKey("enter"));
            addPadBtn(sideOverlayRight, "Esc", () -> sendKey("esc"));
        }
    }

    private void addPadBtn(LinearLayout parent, String text, Runnable action) {
        Button b = compactKeyBtn(text, action);
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(dp(54), dp(38));
        lp.bottomMargin = dp(6);
        parent.addView(b, lp);
    }

    private Button compactKeyBtn(String text, final Runnable action) {
        Button b = new Button(this);
        b.setAllCaps(false);
        b.setText(text);
        b.setTextSize(11.5f);
        b.setTypeface(Typeface.DEFAULT_BOLD);
        b.setTextColor(C_INK);
        b.setBackground(round(0xA6131C2A, 12));
        b.setPadding(0, 0, 0, 0);
        b.setMinimumWidth(0);
        b.setMinimumHeight(0);
        b.setElevation(0f);
        b.setStateListAnimator(null);
        b.setOnClickListener(v -> {
            v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
            action.run();
        });
        return b;
    }

    private void buildKeyboardStrip() {
        kbdStrip = new LinearLayout(this);
        kbdStrip.setOrientation(LinearLayout.VERTICAL);
        kbdStrip.setBackground(round(0xEC0C121C, 14));
        kbdStrip.setPadding(dp(8), dp(6), dp(8), dp(6));
        kbdStrip.setVisibility(View.GONE);
        FrameLayout.LayoutParams kp = new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.BOTTOM);
        kp.leftMargin = dp(10);
        kp.rightMargin = dp(10);
        kp.bottomMargin = dp(8);
        kbdStrip.setLayoutParams(kp);

        // 顶部输入条：支持中文输入法 & 语音听写直输电脑
        LinearLayout inputRow = new LinearLayout(this);
        inputRow.setGravity(Gravity.CENTER_VERTICAL);
        imeBridge = new EditText(this);
        imeBridge.setHint("在此输入或语音听写，实时发往电脑…");
        imeBridge.setHintTextColor(C_DIM);
        imeBridge.setTextColor(C_INK);
        imeBridge.setTextSize(12f);
        imeBridge.setSingleLine(true);
        imeBridge.setImeOptions(EditorInfo.IME_ACTION_SEND | EditorInfo.IME_FLAG_NO_EXTRACT_UI);
        imeBridge.setBackground(round(C_BTN, 10));
        imeBridge.setPadding(dp(10), dp(6), dp(10), dp(6));
        imeBridge.addTextChangedListener(new TextWatcher() {
            String prev = "";
            @Override public void beforeTextChanged(CharSequence s, int start, int count, int after) { prev = s.toString(); }
            @Override public void onTextChanged(CharSequence s, int start, int before, int count) {}
            @Override public void afterTextChanged(Editable s) {
                if (imeSuppress) return;
                String cur = s.toString();
                if (cur.length() > prev.length() && cur.startsWith(prev)) {
                    String added = cur.substring(prev.length());
                    sendText(added);
                    imeSuppress = true;
                    s.clear();
                    imeSuppress = false;
                } else if (cur.length() < prev.length()) {
                    sendKey("backspace");
                }
            }
        });
        imeBridge.setOnEditorActionListener((v, actionId, event) -> {
            if (actionId == EditorInfo.IME_ACTION_SEND || (event != null && event.getKeyCode() == KeyEvent.KEYCODE_ENTER)) {
                sendKey("enter");
                return true;
            }
            return false;
        });
        inputRow.addView(imeBridge, new LinearLayout.LayoutParams(0, dp(34), 1f));
        inputRow.addView(hspace(6));
        Button hideKbd = pillBtn("收起", C_BTN, C_DIM);
        hideKbd.setOnClickListener(v -> hideKeyboardStrip());
        inputRow.addView(hideKbd, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, dp(32)));
        kbdStrip.addView(inputRow);

        // 粘滞修饰键 + 常用快捷键横滚条
        HorizontalScrollView hsv = new HorizontalScrollView(this);
        hsv.setHorizontalScrollBarEnabled(false);
        LinearLayout row = new LinearLayout(this);
        row.setOrientation(LinearLayout.HORIZONTAL);
        row.setPadding(0, dp(6), 0, 0);

        modCtrlBtn = modBtn("Ctrl", () -> { modCtrl = !modCtrl; refreshModBtns(); });
        modShiftBtn = modBtn("Shift", () -> { modShift = !modShift; refreshModBtns(); });
        modAltBtn = modBtn("Alt", () -> { modAlt = !modAlt; refreshModBtns(); });
        modWinBtn = modBtn("Win", () -> { modWin = !modWin; refreshModBtns(); });
        row.addView(modCtrlBtn); row.addView(hspace(4));
        row.addView(modShiftBtn); row.addView(hspace(4));
        row.addView(modAltBtn); row.addView(hspace(4));
        row.addView(modWinBtn); row.addView(hspace(8));

        String[][] keys = new String[][]{
                {"Esc", "esc"}, {"Tab", "tab"}, {"←", "left"}, {"↑", "up"}, {"↓", "down"}, {"→", "right"},
                {"⌫", "backspace"}, {"Del", "delete"}, {"↵", "enter"},
                {"复制", "copy"}, {"粘贴", "paste"}, {"撤销", "undo"}, {"全选", "select_all"},
                {"Alt+Tab", "alt_tab"}, {"显桌面", "show_desktop"}, {"Alt+F4", "alt_f4"}, {"F5", "f5"}, {"F11", "f11"}
        };
        for (String[] kv : keys) {
            final String label = kv[0];
            final String code = kv[1];
            Button b = pillBtn(label, C_BTN, C_INK);
            b.setOnClickListener(v -> {
                v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
                if ((modCtrl || modShift || modAlt || modWin)
                        && !code.equals("copy") && !code.equals("paste") && !code.equals("undo")
                        && !code.equals("select_all") && !code.equals("alt_tab") && !code.equals("show_desktop") && !code.equals("alt_f4")) {
                    sendComboAndClear(code);
                } else {
                    sendKey(code);
                }
            });
            row.addView(b);
            row.addView(hspace(4));
        }
        hsv.addView(row);
        kbdStrip.addView(hsv);
    }

    private Button modBtn(String label, Runnable onClick) {
        Button b = pillBtn(label, C_BTN, C_DIM);
        b.setOnClickListener(v -> {
            v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
            onClick.run();
        });
        return b;
    }

    private void refreshModBtns() {
        modCtrlBtn.setBackground(round(modCtrl ? C_ACCENT : C_BTN, 10));
        modCtrlBtn.setTextColor(modCtrl ? Color.WHITE : C_DIM);
        modShiftBtn.setBackground(round(modShift ? C_ACCENT : C_BTN, 10));
        modShiftBtn.setTextColor(modShift ? Color.WHITE : C_DIM);
        modAltBtn.setBackground(round(modAlt ? C_ACCENT : C_BTN, 10));
        modAltBtn.setTextColor(modAlt ? Color.WHITE : C_DIM);
        modWinBtn.setBackground(round(modWin ? C_ACCENT : C_BTN, 10));
        modWinBtn.setTextColor(modWin ? Color.WHITE : C_DIM);
    }

    private void sendComboAndClear(String key) {
        final List<String> mods = new ArrayList<>();
        if (modCtrl) mods.add("ctrl");
        if (modShift) mods.add("shift");
        if (modAlt) mods.add("alt");
        if (modWin) mods.add("win");
        modCtrl = modShift = modAlt = modWin = false;
        refreshModBtns();
        final AuraClient.Endpoint ep = currentEp;
        new Thread(() -> AuraClient.postRemoteCombo(prefs, ep, mods, key), "aura-scr-combo").start();
    }

    private void toggleKeyboardStrip() {
        if (kbdStrip.getVisibility() == View.VISIBLE) hideKeyboardStrip();
        else {
            kbdStrip.setVisibility(View.VISIBLE);
            imeBridge.requestFocus();
            InputMethodManager imm = (InputMethodManager) getSystemService(INPUT_METHOD_SERVICE);
            if (imm != null) imm.showSoftInput(imeBridge, InputMethodManager.SHOW_IMPLICIT);
        }
    }

    private void hideKeyboardStrip() {
        kbdStrip.setVisibility(View.GONE);
        InputMethodManager imm = (InputMethodManager) getSystemService(INPUT_METHOD_SERVICE);
        if (imm != null) imm.hideSoftInputFromWindow(imeBridge.getWindowToken(), 0);
        configureBars();
    }

    private void fetchMonitorsAsync() {
        final AuraClient.Endpoint ep = currentEp;
        new Thread(() -> {
            try {
                JSONObject res = AuraClient.fetchRemoteMonitors(prefs, ep);
                JSONArray arr = res.optJSONArray("monitors");
                final boolean priv = res.optBoolean("privacy_active", false);
                final boolean nativeTouch = res.optBoolean("native_touch", false);
                final int udpPort = res.optInt("input_udp_port", 0);
                final int udpKey = res.optInt("input_udp_key", 0);
                final List<String> names = new ArrayList<>();
                if (arr != null) {
                    for (int i = 0; i < arr.length(); i++) {
                        JSONObject m = arr.optJSONObject(i);
                        if (m != null) names.add(m.optString("name", "显示器 " + (i + 1)));
                    }
                }
                if (udpPort > 0 && udpKey != 0 && ep != null && ep.host != null && !ep.host.isEmpty()) {
                    AuraClient.RemoteInputUdpClient cur = udpInputClient;
                    if (cur == null || !cur.matches(ep.host, udpPort, udpKey)) {
                        closeUdpClient();
                        try {
                            udpInputClient = new AuraClient.RemoteInputUdpClient(ep.host, udpPort, udpKey);
                        } catch (Throwable ignored) {}
                    }
                }
                main.post(() -> {
                    nativeTouchSupported = nativeTouch;
                    monitorLabels.clear();
                    monitorLabels.addAll(names);
                    if (monitorIdx >= monitorLabels.size()) monitorIdx = 0;
                    updateMonitorBtn();
                    privacyActive = priv;
                    updatePrivacyBtn();
                    if (touchMode == MODE_NATIVE_TOUCH && !nativeTouchSupported) {
                        applyTouchMode(MODE_TRACKPAD, false);
                        toast("电脑暂不支持原生触屏，已自动切为精准触控板");
                    } else {
                        applyTouchMode(touchMode, false);
                    }
                });
            } catch (Throwable ignored) {}
        }, "aura-scr-mons").start();
    }

    private void cycleMonitor() {
        if (monitorLabels.size() <= 1) {
            fetchMonitorsAsync();
            toast("当前仅检测到 1 块显示器");
            return;
        }
        monitorIdx = (monitorIdx + 1) % monitorLabels.size();
        updateMonitorBtn();
        toast("切换至 " + monitorLabels.get(monitorIdx));
        releaseDecoder();
        if (autoLive && !useFallbackPolling) restartStream();
        else triggerFallbackOnce();
    }

    private void updateMonitorBtn() {
        if (monitorBtn == null) return;
        String lbl = monitorLabels.isEmpty() ? "主屏" : monitorLabels.get(Math.min(monitorIdx, monitorLabels.size() - 1));
        if (lbl.length() > 10) lbl = "显示器 " + (monitorIdx + 1);
        monitorBtn.setText("屏：" + lbl);
    }

    private void toggleScreenAudioSync() {
        AudioSyncService.LiveState st = AudioSyncService.getLiveState();
        if (st.active) {
            AudioSyncService.stopService(this);
            toast("已停止同步电脑声音");
        } else if (currentEp != null && currentEp.hasConnection()) {
            prefs.setAudioTargetPcKey(currentEp.key);
            AudioSyncService.startForPc(this, currentEp.key, prefs.getAudioCodec());
            toast("已开启控屏音画同步");
        }
        main.postDelayed(this::refreshAudioSyncBtn, 220L);
    }

    private void refreshAudioSyncBtn() {
        if (audioSyncBtn == null) return;
        boolean on = AudioSyncService.getLiveState().active;
        audioSyncBtn.setText(on ? "🔊 控屏声音：开" : "🔊 控屏声音：关");
        audioSyncBtn.setBackground(round(on ? C_BTN_ON : C_BTN, 10));
    }

    private void togglePrivacyCurtain() {
        final boolean want = !privacyActive;
        final AuraClient.Endpoint ep = currentEp;
        new Thread(() -> {
            boolean ok = AuraClient.postRemotePrivacy(prefs, ep, want);
            main.post(() -> {
                if (ok) {
                    privacyActive = want;
                    updatePrivacyBtn();
                    toast(want ? "已开启电脑隐私黑屏遮罩" : "已恢复电脑正常显示");
                } else {
                    toast("隐私遮罩需要「已信任设备」");
                }
            });
        }, "aura-scr-priv").start();
    }

    private void updatePrivacyBtn() {
        if (privacyBtn == null) return;
        privacyBtn.setText(privacyActive ? "🕶 隐私遮罩：开" : "🕶 隐私遮罩：关");
        privacyBtn.setBackground(round(privacyActive ? C_AMBER : C_BTN, 10));
        privacyBtn.setTextColor(privacyActive ? 0xFF0A0F18 : C_INK);
    }

    private void updateStatsBadge(String text, int color) {
        if (miniStatsPill != null) {
            miniStatsPill.setText(text);
            miniStatsPill.setTextColor(color);
        }
    }

    private AuraClient.Endpoint resolveInitialEndpoint(String pcKey) {
        if (pcKey != null && !pcKey.isEmpty()) {
            for (Prefs.SavedPc pc : prefs.getSavedPcs()) {
                if (pcKey.equals(pc.stableKey())) return AuraClient.Endpoint.fromSavedPc(prefs, pc);
            }
        }
        return AuraClient.Endpoint.fromPrefs(prefs);
    }

    private static String shortPcName(AuraClient.Endpoint ep) {
        String n = (ep == null || ep.name == null || ep.name.trim().isEmpty()) ? "电脑" : ep.name.trim();
        if (n.length() > 10) n = n.substring(0, 10) + "…";
        return "💻 " + n + " ▾";
    }

    private void refreshZoomPill() {
        if (zoomResetPill == null) return;
        if (viewScale > 1.05f) {
            zoomResetPill.setText(String.format(Locale.US, "%.1f× · 点此还原", viewScale));
            zoomResetPill.setVisibility(View.VISIBLE);
        } else {
            zoomResetPill.setVisibility(View.GONE);
        }
    }

    private void showPcSwitchDialog() {
        List<Prefs.SavedPc> pcs = prefs.getSavedPcs();
        if (pcs.isEmpty()) {
            toast("暂无已配对电脑");
            return;
        }
        final android.app.Dialog dlg = new android.app.Dialog(this);
        dlg.requestWindowFeature(Window.FEATURE_NO_TITLE);
        dlg.setCanceledOnTouchOutside(true);

        LinearLayout card = new LinearLayout(this);
        card.setOrientation(LinearLayout.VERTICAL);
        card.setBackground(round(0xFF0E1522, 20));
        card.setPadding(dp(18), dp(16), dp(18), dp(14));

        LinearLayout hdr = new LinearLayout(this);
        hdr.setGravity(Gravity.CENTER_VERTICAL);
        TextView title = new TextView(this);
        title.setText("切换要控制的电脑");
        title.setTextSize(15.5f);
        title.setTextColor(0xFFF8FAFC);
        title.setTypeface(Typeface.DEFAULT_BOLD);
        hdr.addView(title, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        Button closeDlg = pillBtn("关闭", 0xFF1A2332, 0xFFCBD5E1);
        closeDlg.setOnClickListener(v -> dlg.dismiss());
        hdr.addView(closeDlg);
        card.addView(hdr);

        View sp = new View(this);
        sp.setLayoutParams(new LinearLayout.LayoutParams(1, dp(12)));
        card.addView(sp);

        ScrollView sv = new ScrollView(this);
        LinearLayout listBox = new LinearLayout(this);
        listBox.setOrientation(LinearLayout.VERTICAL);
        for (int i = 0; i < pcs.size(); i++) {
            final Prefs.SavedPc pick = pcs.get(i);
            boolean cur = currentEp != null && pick.stableKey().equals(currentEp.key);
            LinearLayout item = new LinearLayout(this);
            item.setOrientation(LinearLayout.HORIZONTAL);
            item.setGravity(Gravity.CENTER_VERTICAL);
            item.setBackground(round(cur ? 0xFF172338 : 0xFF141C2B, 14));
            item.setPadding(dp(14), dp(11), dp(14), dp(11));

            LinearLayout col = new LinearLayout(this);
            col.setOrientation(LinearLayout.VERTICAL);
            TextView nameTv = new TextView(this);
            nameTv.setText(pick.name);
            nameTv.setTextSize(13.8f);
            nameTv.setTextColor(0xFFF8FAFC);
            nameTv.setTypeface(Typeface.DEFAULT_BOLD);
            TextView addrTv = new TextView(this);
            addrTv.setText(pick.port > 0 ? (pick.host + ":" + pick.port) : pick.host);
            addrTv.setTextSize(11.2f);
            addrTv.setTextColor(0xFF94A3B8);
            col.addView(nameTv);
            col.addView(addrTv);
            item.addView(col, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));

            if (cur) {
                TextView badge = new TextView(this);
                badge.setText("当前");
                badge.setTextSize(10.5f);
                badge.setTextColor(0xFF93C5FD);
                badge.setTypeface(Typeface.DEFAULT_BOLD);
                badge.setBackground(round(0xFF1E3A5F, 10));
                badge.setPadding(dp(8), dp(3), dp(8), dp(3));
                item.addView(badge);
            }
            item.setOnClickListener(v -> {
                currentEp = AuraClient.Endpoint.fromSavedPc(prefs, pick);
                pcSwitchBtn.setText(shortPcName(currentEp));
                updateStatsBadge("切换至 " + pick.name + "…", C_DIM);
                monitorIdx = 0;
                forceJpegMode = false;
                useFallbackPolling = false;
                releaseDecoder();
                fetchMonitorsAsync();
                restartStream();
                dlg.dismiss();
            });
            LinearLayout.LayoutParams ilp = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            if (i > 0) ilp.topMargin = dp(8);
            listBox.addView(item, ilp);
        }
        sv.addView(listBox);
        card.addView(sv, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        dlg.setContentView(card);
        Window w = dlg.getWindow();
        if (w != null) {
            w.setBackgroundDrawable(new android.graphics.drawable.ColorDrawable(Color.TRANSPARENT));
            WindowManager.LayoutParams lp = w.getAttributes();
            lp.width = Math.min(dp(380), Math.max(dp(260), getResources().getDisplayMetrics().widthPixels - dp(48)));
            lp.height = WindowManager.LayoutParams.WRAP_CONTENT;
            lp.dimAmount = 0.58f;
            w.setAttributes(lp);
            w.addFlags(WindowManager.LayoutParams.FLAG_DIM_BEHIND);
        }
        dlg.show();
    }

    private void sendAbsClick(float xNorm, float yNorm, String buttonOverride) {
        final String btn = buttonOverride != null ? buttonOverride : CLICK_MODES[clickModeIdx];
        final AuraClient.Endpoint ep = currentEp;
        final int mon = monitorIdx;
        inputSender.enqueueDiscrete(() -> {
            boolean ok = AuraClient.postRemoteAbsClick(prefs, ep, xNorm, yNorm, btn, mon);
            if (!ok) {
                main.post(() -> toast("点击需要「已信任设备」"));
            } else if (useFallbackPolling || !autoLive) {
                main.postDelayed(this::triggerFallbackOnce, 180L);
            }
        });
    }

    private void applyTouchMode(int mode, boolean showToast) {
        touchMode = Math.max(0, Math.min(2, mode));
        cursorMode = (touchMode == MODE_TRACKPAD);
        prefs.setRemoteTouchMode(touchMode);
        if (ctrlModeBtn != null) {
            ctrlModeBtn.setText(TOUCH_MODE_LABELS[touchMode]);
            int bg = (touchMode == MODE_NATIVE_TOUCH) ? C_BTN_ON : (touchMode == MODE_TRACKPAD ? C_ACCENT : C_BTN);
            ctrlModeBtn.setBackground(round(bg, 10));
        }
        if (clickModeBtn != null) {
            clickModeBtn.setVisibility(touchMode == MODE_DIRECT_MOUSE ? View.VISIBLE : View.GONE);
        }
        if (controlOverlay != null) controlOverlay.invalidate();
        if (showToast) {
            if (touchMode == MODE_NATIVE_TOUCH) {
                toast("原生触屏：多指缩放、滑动滚动、长按右键直通 Windows");
            } else if (touchMode == MODE_TRACKPAD) {
                toast("精准触控板：相对指针 · 双指滚动/右键 · 双击按住拖拽");
            } else {
                toast("直点鼠标：指哪打哪 · 长按弹出 2.2x 放大镜准星");
            }
        }
    }

    private void closeUdpClient() {
        AuraClient.RemoteInputUdpClient c = udpInputClient;
        udpInputClient = null;
        if (c != null) c.close();
    }

    private void sendMoveBatched(int dx, int dy) {
        AuraClient.RemoteInputUdpClient u = udpInputClient;
        if (u != null) {
            u.sendRelMove(dx, dy);
            return;
        }
        inputSender.enqueueMoveRel(currentEp, dx, dy);
    }

    private void sendScroll(int dx, int dy) {
        AuraClient.RemoteInputUdpClient u = udpInputClient;
        if (u != null) {
            u.sendScroll(dx * 2, dy * 2);
            return;
        }
        inputSender.enqueueScroll(currentEp, dx, dy);
    }

    private void sendTouchFrameFast(final int monitor, final java.util.List<AuraClient.RemoteTouchContact> contacts, final boolean discrete) {
        AuraClient.RemoteInputUdpClient u = udpInputClient;
        if (u != null) {
            u.sendTouchFrame(monitor, contacts);
            return;
        }
        final AuraClient.Endpoint ep = currentEp;
        if (discrete) {
            inputSender.enqueueDiscrete(() -> AuraClient.postRemoteTouchFrame(prefs, ep, monitor, contacts));
        } else {
            new Thread(() -> AuraClient.postRemoteTouchFrame(prefs, ep, monitor, contacts), "aura-touch-fb").start();
        }
    }

    private void sendMouseButton(String button, boolean down) {
        final AuraClient.Endpoint ep = currentEp;
        inputSender.enqueueDiscrete(() -> {
            if (down) AuraClient.postRemoteMouseDown(prefs, ep, button);
            else AuraClient.postRemoteMouseUp(prefs, ep, button);
        });
    }

    private void sendDirectDragStart(float xNorm, float yNorm) {
        final AuraClient.Endpoint ep = currentEp;
        final int mon = monitorIdx;
        inputSender.enqueueDiscrete(() -> {
            AuraClient.postRemoteMoveAbs(prefs, ep, xNorm, yNorm, mon);
            AuraClient.postRemoteMouseDown(prefs, ep, "left");
        });
    }

    private void sendDirectDragMove(float xNorm, float yNorm) {
        AuraClient.RemoteInputUdpClient u = udpInputClient;
        if (u != null) {
            u.sendAbsMove(monitorIdx, Math.round(xNorm * 10000f), Math.round(yNorm * 10000f));
            return;
        }
        inputSender.enqueueMoveAbs(currentEp, xNorm, yNorm, monitorIdx);
    }

    private void sendKey(final String code) {
        final AuraClient.Endpoint ep = currentEp;
        new Thread(() -> {
            try {
                JSONObject j = new JSONObject();
                j.put("kind", "key");
                j.put("code", code);
                AuraClient.postRemoteInput(prefs, ep, j);
            } catch (Throwable ignored) {}
        }, "aura-scr-key").start();
    }

    private void sendText(final String text) {
        if (text == null || text.isEmpty()) return;
        final AuraClient.Endpoint ep = currentEp;
        new Thread(() -> {
            try {
                JSONObject j = new JSONObject();
                j.put("kind", "text");
                j.put("text", text);
                AuraClient.postRemoteInput(prefs, ep, j);
            } catch (Throwable ignored) {}
        }, "aura-scr-txt").start();
    }

    private void saveCurrentFrame() {
        final Bitmap bmp = currentModeH264 ? h264View.getBitmap() : currentBitmap;
        if (bmp == null || bmp.isRecycled()) { toast("暂无画面可保存"); return; }
        final Bitmap copy = currentModeH264 ? bmp : bmp.copy(Bitmap.Config.ARGB_8888, false);
        new Thread(() -> {
            ByteArrayOutputStream bos = new ByteArrayOutputStream();
            copy.compress(Bitmap.CompressFormat.JPEG, 92, bos);
            copy.recycle();
            Uri u = AuraClient.saveImageBytesToGallery(this, bos.toByteArray(),
                    "AuraPC_" + System.currentTimeMillis() + ".jpg", "image/jpeg");
            main.post(() -> toast(u != null ? "已保存到相册 Pictures/AuraIsle ✓" : "保存失败"));
        }, "aura-shot-save").start();
    }

    @Override
    public void onWindowFocusChanged(boolean hasFocus) {
        super.onWindowFocusChanged(hasFocus);
        if (hasFocus) configureBars();
    }

    @Override
    public void onConfigurationChanged(Configuration newConfig) {
        super.onConfigurationChanged(newConfig);
        configureBars();
        main.postDelayed(this::updateVideoMatrix, 120L);
    }

    @Override
    protected void onResume() {
        super.onResume();
        configureBars();
        active.set(true);
        startLoop();
    }

    @Override
    protected void onPause() {
        active.set(false);
        disconnectStreamAsync();
        releaseDecoder();
        super.onPause();
    }

    @Override
    protected void onDestroy() {
        active.set(false);
        main.removeCallbacks(dimHandleTask);
        if (privacyActive && currentEp != null) {
            final AuraClient.Endpoint ep = currentEp;
            new Thread(() -> AuraClient.postRemotePrivacy(prefs, ep, false), "aura-priv-off").start();
        }
        disconnectStreamAsync();
        releaseDecoder();
        closeUdpClient();
        inputSender.shutdown();
        super.onDestroy();
    }

    private void disconnectStreamAsync() {
        streamGenCancel.set(true);
        final HttpURLConnection c = activeConn[0];
        activeConn[0] = null;
        if (c != null) {
            new Thread(() -> { try { c.disconnect(); } catch (Throwable ignored) {} }, "aura-scr-close").start();
        }
    }

    private void restartStream() {
        disconnectStreamAsync();
        main.postDelayed(() -> { if (active.get() && autoLive) startLoop(); }, 60L);
    }

    private void startLoop() {
        if (loopThread != null && loopThread.isAlive()) return;
        streamGenCancel.set(false);
        fpsWindowStart = System.currentTimeMillis();
        fpsCounter = 0;

        loopThread = new Thread(() -> {
            while (active.get() && autoLive) {
                if (useFallbackPolling) {
                    triggerFallbackBlocking();
                    try { Thread.sleep(350L); } catch (InterruptedException e) { break; }
                    continue;
                }
                final int maxW = PRESET_MAX_W[presetIdx];
                final int fps = PRESET_FPS[presetIdx];
                final int bitrate = PRESET_BITRATE[presetIdx];
                final int qual = PRESET_QUAL[presetIdx];
                final int mon = monitorIdx;
                final String reqCodec = forceJpegMode ? "jpeg" : "h264";
                final AtomicBoolean genAlive = new AtomicBoolean(true);
                streamGenCancel.set(false);
                final AtomicBoolean stopWatcher = new AtomicBoolean(false);
                Thread watcher = new Thread(() -> {
                    while (!stopWatcher.get() && active.get() && autoLive && !streamGenCancel.get()) {
                        try { Thread.sleep(60L); } catch (InterruptedException ignored) { break; }
                    }
                    genAlive.set(false);
                }, "aura-scr-guard");
                watcher.setDaemon(true);
                watcher.start();

                final boolean[] gotFallback = new boolean[]{false};
                final AuraClient.Endpoint ep = currentEp;
                AuraClient.streamRemoteScreen(prefs, ep, maxW, fps, qual, bitrate, reqCodec, mon, genAlive, activeConn, new AuraClient.ScreenFrameCallback() {
                    @Override
                    public void onVideoConfig(String codec, int width, int height) {
                        boolean isH = "h264".equalsIgnoreCase(codec);
                        currentModeH264 = isH;
                        if (width > 0 && height > 0) {
                            videoW = width;
                            videoH = height;
                        }
                        main.post(() -> {
                            h264View.setVisibility(isH ? View.VISIBLE : View.GONE);
                            jpegView.setVisibility(isH ? View.GONE : View.VISIBLE);
                            updateVideoMatrix();
                            if (isH) updateStatsBadge("H.264 硬解 · " + videoW + "×" + videoH, C_GREEN);
                        });
                    }

                    @Override
                    public void onH264AccessUnit(byte[] nal, int w, int h, boolean keyframe) {
                        if (!active.get()) return;
                        if (w > 0 && h > 0 && (w != videoW || h != videoH)) {
                            videoW = w;
                            videoH = h;
                            main.post(RemoteScreenActivity.this::updateVideoMatrix);
                        }
                        feedH264(nal, videoW, videoH);
                    }

                    @Override
                    public void onFrame(byte[] jpegBytes, long frameDtMs) {
                        if (!active.get()) return;
                        long decStart = System.currentTimeMillis();
                        Bitmap decoded = decodeFrameReusable(jpegBytes);
                        long decMs = System.currentTimeMillis() - decStart;
                        if (decoded == null) return;
                        fpsCounter++;
                        long now = System.currentTimeMillis();
                        if (now - fpsWindowStart >= 1000L) {
                            displayFps = Math.round(fpsCounter * 1000f / Math.max(1L, now - fpsWindowStart));
                            fpsCounter = 0;
                            fpsWindowStart = now;
                        }
                        final int w = decoded.getWidth(), h = decoded.getHeight();
                        final boolean sizeChanged = (w != videoW || h != videoH);
                        videoW = w;
                        videoH = h;
                        final int showFps = displayFps > 0 ? displayFps : fps;
                        final long showMs = Math.max(1L, decMs);
                        lastCodecTag = "JPEG";
                        main.post(() -> {
                            boolean wasHidden = jpegView.getVisibility() != View.VISIBLE;
                            h264View.setVisibility(View.GONE);
                            jpegView.setVisibility(View.VISIBLE);
                            Bitmap prev = currentBitmap;
                            currentBitmap = decoded;
                            jpegView.setBitmap(decoded);
                            if (sizeChanged || wasHidden) updateVideoMatrix();
                            if (prev != null && prev != decoded && !prev.isRecycled()) spareBitmap = prev;
                            updateStatsBadge("JPEG · " + showFps + " FPS · " + w + "×" + h + " · " + showMs + "ms", C_GREEN);
                        });
                    }

                    @Override
                    public void onError(String message, boolean fallbackSingleShot) {
                        if (fallbackSingleShot) {
                            useFallbackPolling = true;
                            gotFallback[0] = true;
                        }
                        main.post(() -> updateStatsBadge(message, C_AMBER));
                    }
                });
                stopWatcher.set(true);
                watcher.interrupt();
                if (!active.get() || !autoLive) break;
                if (gotFallback[0]) continue;
                try { Thread.sleep(450L); } catch (InterruptedException e) { break; }
            }
        }, "aura-live-screen");
        loopThread.setDaemon(true);
        loopThread.start();
    }

    private void feedH264(byte[] nal, int w, int h) {
        SurfaceTexture st = readySurfaceTex;
        if (st == null) return;
        synchronized (codecLock) {
            try {
                if (decoder == null || decW != w || decH != h) {
                    releaseDecoderLocked();
                    MediaCodec mc = MediaCodec.createDecoderByType("video/avc");
                    MediaFormat fmt = MediaFormat.createVideoFormat("video/avc", Math.max(320, w), Math.max(240, h));
                    fmt.setInteger(MediaFormat.KEY_PRIORITY, 0);
                    fmt.setInteger(MediaFormat.KEY_OPERATING_RATE, 60);
                    if (Build.VERSION.SDK_INT >= 30) {
                        fmt.setInteger(MediaFormat.KEY_LOW_LATENCY, 1);
                    }
                    mc.configure(fmt, new Surface(st), null, 0);
                    mc.start();
                    decoder = mc;
                    decW = w;
                    decH = h;
                    drainRunning = true;
                    final MediaCodec drainMc = mc;
                    drainThread = new Thread(() -> drainLoop(drainMc), "aura-h264-out");
                    drainThread.setDaemon(true);
                    drainThread.start();
                }
                int inIdx = decoder.dequeueInputBuffer(10_000L);
                if (inIdx >= 0) {
                    ByteBuffer inBuf = decoder.getInputBuffer(inIdx);
                    if (inBuf != null) {
                        inBuf.clear();
                        if (inBuf.capacity() >= nal.length) {
                            inBuf.put(nal);
                            decoder.queueInputBuffer(inIdx, 0, nal.length, ptsUs, 0);
                            ptsUs += 16_667L;
                        }
                    }
                }
            } catch (Throwable e) {
                releaseDecoderLocked();
                forceJpegMode = true;
                currentModeH264 = false;
                main.post(() -> updateStatsBadge("硬解不可用，切换高清 JPEG", C_AMBER));
            }
        }
    }

    private void drainLoop(MediaCodec mc) {
        MediaCodec.BufferInfo info = new MediaCodec.BufferInfo();
        while (drainRunning && active.get()) {
            try {
                int outIdx = mc.dequeueOutputBuffer(info, 20_000L);
                if (outIdx >= 0) mc.releaseOutputBuffer(outIdx, true);
            } catch (Throwable ignored) {
                break;
            }
        }
    }

    private void releaseDecoder() {
        synchronized (codecLock) { releaseDecoderLocked(); }
    }

    private void releaseDecoderLocked() {
        drainRunning = false;
        if (drainThread != null) { drainThread.interrupt(); drainThread = null; }
        if (decoder != null) {
            try { decoder.stop(); } catch (Throwable ignored) {}
            try { decoder.release(); } catch (Throwable ignored) {}
            decoder = null;
        }
        decW = 0; decH = 0;
    }

    private void updateVideoMatrix() {
        int vw = (controlOverlay != null && controlOverlay.getWidth() > 0) ? controlOverlay.getWidth() : root.getWidth();
        int vh = (controlOverlay != null && controlOverlay.getHeight() > 0) ? controlOverlay.getHeight() : root.getHeight();
        if (vw <= 0 || vh <= 0 || videoW <= 0 || videoH <= 0) return;
        float scale = fillCrop
                ? Math.max((float) vw / videoW, (float) vh / videoH)
                : Math.min((float) vw / videoW, (float) vh / videoH);
        float drawW = videoW * scale;
        float drawH = videoH * scale;
        baseMatrix.reset();
        baseMatrix.setScale(drawW / vw, drawH / vh);
        baseMatrix.postTranslate((vw - drawW) * 0.5f, (vh - drawH) * 0.5f);
        drawMatrix.set(baseMatrix);
        drawMatrix.postScale(viewScale, viewScale, vw * 0.5f, vh * 0.5f);
        drawMatrix.postTranslate(panX, panY);
        if (h264View != null) h264View.setTransform(drawMatrix);
        if (jpegView != null) jpegView.invalidate();
    }

    private Bitmap decodeFrameReusable(byte[] jpeg) {
        BitmapFactory.Options opts = new BitmapFactory.Options();
        opts.inPreferredConfig = Bitmap.Config.ARGB_8888;
        opts.inMutable = true;
        Bitmap reuse = spareBitmap;
        if (reuse != null && !reuse.isRecycled() && reuse != currentBitmap) {
            opts.inBitmap = reuse;
            try {
                Bitmap b = BitmapFactory.decodeByteArray(jpeg, 0, jpeg.length, opts);
                if (b != null) { spareBitmap = null; return b; }
            } catch (IllegalArgumentException ignored) {}
        }
        opts.inBitmap = null;
        return BitmapFactory.decodeByteArray(jpeg, 0, jpeg.length, opts);
    }

    private void triggerFallbackOnce() {
        new Thread(this::triggerFallbackBlocking, "aura-shot-one").start();
    }

    private void triggerFallbackBlocking() {
        if (!fallbackInFlight.compareAndSet(false, true)) return;
        try {
            final long t0 = System.currentTimeMillis();
            final Bitmap bmp = AuraClient.fetchRemoteScreenshot(prefs, currentEp, PRESET_MAX_W[presetIdx], monitorIdx);
            final long ms = System.currentTimeMillis() - t0;
            videoW = bmp.getWidth();
            videoH = bmp.getHeight();
            main.post(() -> {
                h264View.setVisibility(View.GONE);
                jpegView.setVisibility(View.VISIBLE);
                currentBitmap = bmp;
                jpegView.setBitmap(bmp);
                updateVideoMatrix();
                updateStatsBadge("快照 · " + videoW + "×" + videoH + " · " + ms + "ms", C_GREEN);
            });
        } catch (Throwable e) {
            final String msg = e.getMessage() == null ? e.toString() : e.getMessage();
            main.post(() -> updateStatsBadge(msg, C_AMBER));
        } finally {
            fallbackInFlight.set(false);
        }
    }

    @SuppressWarnings("deprecation")
    private void configureBars() {
        Window w = getWindow();
        if (w == null) return;
        w.setStatusBarColor(Color.TRANSPARENT);
        w.setNavigationBarColor(Color.TRANSPARENT);
        if (Build.VERSION.SDK_INT >= 28) {
            WindowManager.LayoutParams lp = w.getAttributes();
            lp.layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
            w.setAttributes(lp);
        }
        try {
            if (Build.VERSION.SDK_INT >= 30) {
                if (w.peekDecorView() == null) w.getDecorView();
                w.setDecorFitsSystemWindows(false);
                WindowInsetsController ctrl = w.getInsetsController();
                if (ctrl != null) {
                    ctrl.hide(WindowInsets.Type.systemBars());
                    ctrl.setSystemBarsBehavior(WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE);
                }
            } else {
                w.getDecorView().setSystemUiVisibility(
                        View.SYSTEM_UI_FLAG_LAYOUT_STABLE
                                | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION
                                | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN
                                | View.SYSTEM_UI_FLAG_HIDE_NAVIGATION
                                | View.SYSTEM_UI_FLAG_FULLSCREEN
                                | View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY);
            }
        } catch (Throwable ignored) {}
    }

    private TextView drawerTitle(String s) {
        TextView tv = new TextView(this);
        tv.setText(s);
        tv.setTextColor(C_DIM);
        tv.setTextSize(10.5f);
        tv.setTypeface(Typeface.DEFAULT_BOLD);
        tv.setPadding(dp(2), 0, 0, dp(6));
        return tv;
    }

    private Button drawerBtn(String txt, int bg, int fg) {
        Button b = new Button(this);
        b.setAllCaps(false);
        b.setSingleLine(true);
        b.setText(txt);
        b.setTextSize(11f);
        b.setTypeface(Typeface.DEFAULT_BOLD);
        b.setTextColor(fg);
        b.setGravity(Gravity.CENTER_VERTICAL | Gravity.START);
        b.setBackground(round(bg, 10));
        b.setPadding(dp(10), dp(4), dp(10), dp(4));
        b.setMinimumWidth(0);
        b.setMinimumHeight(0);
        b.setElevation(0f);
        b.setStateListAnimator(null);
        return b;
    }

    private LinearLayout.LayoutParams btnLp() {
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(33));
        lp.bottomMargin = dp(5);
        return lp;
    }

    private Button pillBtn(String txt, int bg, int fg) {
        Button b = new Button(this);
        b.setAllCaps(false);
        b.setSingleLine(true);
        b.setText(txt);
        b.setTextSize(11f);
        b.setTypeface(Typeface.DEFAULT_BOLD);
        b.setTextColor(fg);
        b.setBackground(round(bg, 10));
        b.setPadding(dp(10), dp(4), dp(10), dp(4));
        b.setMinimumWidth(0);
        b.setMinimumHeight(0);
        b.setElevation(0f);
        b.setStateListAnimator(null);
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

    private int dp(int v) { return Math.round(v * getResources().getDisplayMetrics().density); }
    private void toast(String msg) { Toast.makeText(this, msg, Toast.LENGTH_SHORT).show(); }

    /** 纯展示层：与 H.264 共享完全一致的等比适应 / 等比铺满矩阵。 */
    private final class JpegDisplayView extends View {
        private final Paint bmpPaint = new Paint(Paint.ANTI_ALIAS_FLAG | Paint.FILTER_BITMAP_FLAG);
        private final Paint emptyPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Matrix m = new Matrix();
        private Bitmap bitmap;

        JpegDisplayView(Context ctx) {
            super(ctx);
            float d = ctx.getResources().getDisplayMetrics().density;
            emptyPaint.setColor(0xFF64748B);
            emptyPaint.setTextSize(13f * d);
            emptyPaint.setTextAlign(Paint.Align.CENTER);
        }

        void setBitmap(Bitmap b) { this.bitmap = b; invalidate(); }

        @Override
        protected void onDraw(Canvas canvas) {
            if (bitmap == null || bitmap.isRecycled()) {
                canvas.drawText("正在加载电脑实时画面…", getWidth() * 0.5f, getHeight() * 0.5f, emptyPaint);
                return;
            }
            int vw = getWidth(), vh = getHeight();
            int bw = bitmap.getWidth(), bh = bitmap.getHeight();
            if (vw <= 0 || vh <= 0 || bw <= 0 || bh <= 0) return;
            float s = fillCrop ? Math.max((float) vw / bw, (float) vh / bh) : Math.min((float) vw / bw, (float) vh / bh);
            m.reset();
            m.setScale(s, s);
            m.postTranslate((vw - bw * s) * 0.5f, (vh - bh * s) * 0.5f);
            m.postScale(viewScale, viewScale, vw * 0.5f, vh * 0.5f);
            m.postTranslate(panX, panY);
            canvas.drawBitmap(bitmap, m, bmpPaint);
        }
    }

    /** 统一多指手势覆盖层：放大镜准星 / 精准指针 / 双指滚轮 / 三指手势。 */
    private final class ControlOverlayView extends View {
        private final float density;
        private final Paint ripplePaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint loupeRing = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint loupeCross = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint loupeImgPaint = new Paint(Paint.ANTI_ALIAS_FLAG | Paint.FILTER_BITMAP_FLAG);
        private final Paint touchDotPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Matrix loupeMat = new Matrix();
        private final ScaleGestureDetector scaleDet;
        private final float[] pt = new float[2];
        private final List<float[]> activeTouchPts = new ArrayList<>();
        private long lastTouchMoveSendMs = 0L;

        private float tapX = -1f, tapY = -1f, tapAnim = -1f;
        private int tapRgb = 0x38BDF8;
        private float downX = 0f, downY = 0f, lastX = 0f, lastY = 0f;
        private float lastTapX = -1f, lastTapY = -1f;
        private long downAt = 0L, lastTapUpAt = 0L, lastMoveTs = 0L;
        private boolean moved = false, draggingMouse = false, directDragging = false, loupeActive = false, loupeMoved = false;
        private float loupeX = 0f, loupeY = 0f, loupeStartX = 0f, loupeStartY = 0f;
        private Bitmap loupeBmp = null;

        private int maxPointers = 0;
        private int twoMode = 0; // 0=undecided, 1=pinch_zoom, 2=scroll
        private float twoDownSpan = 0f, twoLastSpan = 0f;
        private float twoLastX = 0f, twoLastY = 0f, twoDownX = 0f, twoDownY = 0f;
        private float threeDownX = 0f, threeDownY = 0f;
        private boolean threeFired = false;

        private final Runnable triggerLoupe = () -> {
            if (!cursorMode && maxPointers == 1 && !moved && !directDragging) {
                loupeActive = true;
                loupeMoved = false;
                loupeX = loupeStartX = lastX;
                loupeY = loupeStartY = lastY;
                performHapticFeedback(HapticFeedbackConstants.LONG_PRESS);
                loupeBmp = currentModeH264 ? h264View.getBitmap() : currentBitmap;
                invalidate();
            }
        };

        ControlOverlayView(Context ctx) {
            super(ctx);
            density = ctx.getResources().getDisplayMetrics().density;
            ripplePaint.setStyle(Paint.Style.STROKE);
            ripplePaint.setStrokeWidth(2.6f * density);
            loupeRing.setColor(0xFF38BDF8);
            loupeRing.setStyle(Paint.Style.STROKE);
            loupeRing.setStrokeWidth(2.4f * density);
            loupeCross.setColor(0xCCFFFFFF);
            loupeCross.setStrokeWidth(1.2f * density);
            touchDotPaint.setStyle(Paint.Style.STROKE);
            touchDotPaint.setStrokeWidth(2.4f * density);
            touchDotPaint.setColor(0xCC38BDF8);

            scaleDet = new ScaleGestureDetector(ctx, new ScaleGestureDetector.SimpleOnScaleGestureListener() {
                @Override
                public boolean onScale(ScaleGestureDetector d) {
                    return false; // 缩放已由严格的 twoMode 状态机接管，彻底消除双指滚动/缩放串扰
                }
            });
        }

        @Override
        protected void onSizeChanged(int w, int h, int oldw, int oldh) {
            super.onSizeChanged(w, h, oldw, oldh);
            updateVideoMatrix();
        }

        private float span2(MotionEvent e) {
            if (e.getPointerCount() < 2) return 0f;
            return (float) Math.hypot(e.getX(1) - e.getX(0), e.getY(1) - e.getY(0));
        }

        private void showRipple(float x, float y, int rgb) {
            tapX = x; tapY = y; tapRgb = rgb; tapAnim = 0f;
            invalidate();
        }

        private boolean mapScreenToNorm(float sx, float sy, float[] outNorm) {
            int vw = getWidth(), vh = getHeight();
            if (vw <= 0 || vh <= 0) return false;
            updateVideoMatrix();
            if (!drawMatrix.invert(invMatrix)) return false;
            pt[0] = sx;
            pt[1] = sy;
            invMatrix.mapPoints(pt);
            float nx = pt[0] / vw;
            float ny = pt[1] / vh;
            if (nx < 0f || nx > 1f || ny < 0f || ny > 1f) return false;
            outNorm[0] = nx;
            outNorm[1] = ny;
            return true;
        }

        private boolean handleNativeTouch(MotionEvent e) {
            int act = e.getActionMasked();
            int idx = e.getActionIndex();
            int cnt = Math.min(5, e.getPointerCount());
            long now = System.currentTimeMillis();
            boolean isMove = (act == MotionEvent.ACTION_MOVE);
            if (isMove && now - lastTouchMoveSendMs < 8L) {
                return true;
            }
            if (isMove) lastTouchMoveSendMs = now;

            List<AuraClient.RemoteTouchContact> contacts = new ArrayList<>(cnt);
            activeTouchPts.clear();
            float[] norm = new float[2];
            for (int i = 0; i < cnt; i++) {
                int pid = e.getPointerId(i);
                float sx = e.getX(i);
                float sy = e.getY(i);
                int state = 1; // move
                if ((act == MotionEvent.ACTION_DOWN || act == MotionEvent.ACTION_POINTER_DOWN) && i == idx) {
                    state = 0;
                } else if ((act == MotionEvent.ACTION_UP || act == MotionEvent.ACTION_POINTER_UP) && i == idx) {
                    state = 2;
                } else if (act == MotionEvent.ACTION_CANCEL) {
                    state = 3;
                }
                if (state <= 1) {
                    activeTouchPts.add(new float[]{sx, sy});
                }
                if (mapScreenToNorm(sx, sy, norm)) {
                    contacts.add(new AuraClient.RemoteTouchContact(
                            pid, state,
                            Math.round(norm[0] * 10000f),
                            Math.round(norm[1] * 10000f)));
                } else if (state == 2 || state == 3) {
                    float cx = Math.max(0f, Math.min(1f, sx / Math.max(1, getWidth())));
                    float cy = Math.max(0f, Math.min(1f, sy / Math.max(1, getHeight())));
                    contacts.add(new AuraClient.RemoteTouchContact(
                            pid, state,
                            Math.round(cx * 10000f),
                            Math.round(cy * 10000f)));
                }
            }
            if (act == MotionEvent.ACTION_UP || act == MotionEvent.ACTION_CANCEL) {
                activeTouchPts.clear();
            }
            if (!contacts.isEmpty()) {
                sendTouchFrameFast(monitorIdx, contacts, !isMove);
            }
            invalidate();
            return true;
        }

        @Override
        public boolean onTouchEvent(MotionEvent e) {
            if (drawersOpen && e.getActionMasked() == MotionEvent.ACTION_DOWN) {
                setDrawersOpen(false);
                return true;
            }
            if (touchMode == MODE_NATIVE_TOUCH && nativeTouchSupported) {
                return handleNativeTouch(e);
            }
            int pc = e.getPointerCount();
            int act = e.getActionMasked();
            float[] norm = new float[2];

            switch (act) {
                case MotionEvent.ACTION_DOWN:
                    maxPointers = 1;
                    twoMode = 0;
                    threeFired = false;
                    moved = false;
                    directDragging = false;
                    loupeActive = false;
                    loupeMoved = false;
                    downX = lastX = e.getX();
                    downY = lastY = e.getY();
                    downAt = lastMoveTs = System.currentTimeMillis();
                    if (cursorMode && downAt - lastTapUpAt < 260L) {
                        draggingMouse = true;
                        sendMouseButton("left", true);
                    } else {
                        draggingMouse = false;
                    }
                    main.removeCallbacks(triggerLoupe);
                    if (!cursorMode) main.postDelayed(triggerLoupe, 400L);
                    return true;

                case MotionEvent.ACTION_POINTER_DOWN:
                    main.removeCallbacks(triggerLoupe);
                    if (directDragging) {
                        directDragging = false;
                        sendMouseButton("left", false);
                    }
                    loupeActive = false;
                    maxPointers = Math.max(maxPointers, pc);
                    if (pc == 2) {
                        twoMode = 0;
                        twoDownX = twoLastX = (e.getX(0) + e.getX(1)) * 0.5f;
                        twoDownY = twoLastY = (e.getY(0) + e.getY(1)) * 0.5f;
                        twoDownSpan = twoLastSpan = span2(e);
                    } else if (pc == 3) {
                        threeDownX = (e.getX(0) + e.getX(1) + e.getX(2)) / 3f;
                        threeDownY = (e.getY(0) + e.getY(1) + e.getY(2)) / 3f;
                    }
                    return true;

                case MotionEvent.ACTION_MOVE:
                    if (pc >= 3 && !threeFired) {
                        float mx = (e.getX(0) + e.getX(1) + e.getX(2)) / 3f;
                        float my = (e.getY(0) + e.getY(1) + e.getY(2)) / 3f;
                        float dx = mx - threeDownX, dy = my - threeDownY;
                        if (dy > dp(52) && Math.abs(dy) > Math.abs(dx)) {
                            threeFired = true;
                            performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
                            toggleKeyboardStrip();
                        } else if (dy < -dp(52) && Math.abs(dy) > Math.abs(dx)) {
                            threeFired = true;
                            performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
                            sendKey("task_view");
                        } else if (Math.abs(dx) > dp(60) && Math.abs(dx) > Math.abs(dy)) {
                            threeFired = true;
                            performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
                            sendKey(dx > 0 ? "desktop_prev" : "desktop_next");
                        }
                        return true;
                    }
                    if (pc == 2) {
                        float mx = (e.getX(0) + e.getX(1)) * 0.5f;
                        float my = (e.getY(0) + e.getY(1)) * 0.5f;
                        float dx = mx - twoLastX, dy = my - twoLastY;
                        float curSpan = span2(e);
                        if (twoMode == 0) {
                            if (!cursorMode && Math.abs(curSpan - twoDownSpan) > dp(16)) {
                                twoMode = 1;
                            } else if (Math.hypot(mx - twoDownX, my - twoDownY) > dp(12)) {
                                twoMode = 2;
                            }
                        }
                        if (twoMode == 1) {
                            if (twoLastSpan > 1f && curSpan > 1f) {
                                float ratio = curSpan / twoLastSpan;
                                float nextScale = Math.max(1f, Math.min(4f, viewScale * ratio));
                                float eff = nextScale / viewScale;
                                viewScale = nextScale;
                                if (viewScale <= 1.03f && !fillCrop) {
                                    panX = 0f; panY = 0f;
                                } else {
                                    float fx = mx - getWidth() * 0.5f;
                                    float fy = my - getHeight() * 0.5f;
                                    panX = (panX - fx) * eff + fx + dx;
                                    panY = (panY - fy) * eff + fy + dy;
                                    clampPan();
                                }
                                updateVideoMatrix();
                                refreshZoomPill();
                            }
                        } else if (twoMode == 2 && (Math.abs(dx) > 1.0f || Math.abs(dy) > 1.0f)) {
                            sendScroll(Math.round(dx * 2.2f), Math.round(dy * 2.8f));
                        }
                        twoLastX = mx; twoLastY = my;
                        twoLastSpan = curSpan;
                        return true;
                    }
                    if (pc == 1 && maxPointers == 1) {
                        float cx = e.getX(), cy = e.getY();
                        float dx = cx - lastX, dy = cy - lastY;
                        long now = System.currentTimeMillis();
                        float dtMs = Math.max(4f, now - lastMoveTs);
                        lastMoveTs = now;
                        lastX = cx; lastY = cy;
                        if (Math.hypot(cx - downX, cy - downY) > dp(10)) {
                            moved = true;
                            if (!loupeActive) main.removeCallbacks(triggerLoupe);
                        }
                        if (loupeActive) {
                            loupeX = cx;
                            loupeY = cy;
                            if (Math.hypot(cx - loupeStartX, cy - loupeStartY) >= dp(12)) {
                                loupeMoved = true;
                                if (mapScreenToNorm(loupeX, loupeY, norm)) {
                                    sendDirectDragMove(norm[0], norm[1]);
                                }
                            }
                            invalidate();
                        } else if (cursorMode) {
                            float rawMag = (float) Math.hypot(dx, dy);
                            if (rawMag < 0.6f) {
                                return true; // 抖动死区过滤（防静止微漂）
                            }
                            float speed = rawMag / dtMs * 16f;
                            float gain = speed < 4f ? 0.72f : (1.05f + Math.min(1.65f, (speed - 4f) * 0.055f));
                            sendMoveBatched(Math.round(dx * gain), Math.round(dy * gain));
                        } else if (viewScale > 1.03f || fillCrop) {
                            panX += dx;
                            panY += dy;
                            clampPan();
                            updateVideoMatrix();
                        } else if (moved) {
                            if (!directDragging) {
                                if (mapScreenToNorm(downX, downY, norm)) {
                                    directDragging = true;
                                    sendDirectDragStart(norm[0], norm[1]);
                                }
                            } else if (mapScreenToNorm(cx, cy, norm)) {
                                sendDirectDragMove(norm[0], norm[1]);
                            }
                        }
                    }
                    return true;

                case MotionEvent.ACTION_UP:
                case MotionEvent.ACTION_CANCEL:
                    main.removeCallbacks(triggerLoupe);
                    if (draggingMouse) {
                        draggingMouse = false;
                        sendMouseButton("left", false);
                        return true;
                    }
                    if (directDragging) {
                        directDragging = false;
                        sendMouseButton("left", false);
                        return true;
                    }
                    if (loupeActive) {
                        loupeActive = false;
                        loupeBmp = null;
                        if (mapScreenToNorm(loupeX, loupeY, norm)) {
                            performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
                            if (loupeMoved) {
                                showRipple(loupeX, loupeY, 0x38BDF8);
                                sendAbsClick(norm[0], norm[1], "left");
                            } else {
                                showRipple(loupeX, loupeY, 0xF97316);
                                sendAbsClick(norm[0], norm[1], "right");
                            }
                        }
                        invalidate();
                        return true;
                    }
                    long dt = System.currentTimeMillis() - downAt;
                    if (maxPointers == 2 && twoMode == 0 && dt < 280L) {
                        performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
                        if (cursorMode) {
                            inputSender.enqueueDiscrete(() -> {
                                try {
                                    JSONObject j = new JSONObject();
                                    j.put("kind", "click");
                                    j.put("button", "right");
                                    AuraClient.postRemoteInput(prefs, currentEp, j);
                                } catch (Throwable ignored) {}
                            });
                        } else if (mapScreenToNorm(twoLastX, twoLastY, norm)) {
                            showRipple(twoLastX, twoLastY, 0xF97316);
                            sendAbsClick(norm[0], norm[1], "right");
                        }
                        return true;
                    }
                    if (maxPointers == 1 && !moved && dt < 300L) {
                        long now = System.currentTimeMillis();
                        if (cursorMode) {
                            performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
                            inputSender.enqueueDiscrete(() -> {
                                try {
                                    JSONObject j = new JSONObject();
                                    j.put("kind", "click");
                                    j.put("button", "left");
                                    AuraClient.postRemoteInput(prefs, currentEp, j);
                                } catch (Throwable ignored) {}
                            });
                            lastTapUpAt = now;
                        } else if (now - lastTapUpAt < 260L && Math.hypot(e.getX() - lastTapX, e.getY() - lastTapY) < dp(26)) {
                            // 原生 Windows 双击（放大改用双指捏合，一键还原胶囊点击复原）
                            lastTapUpAt = 0L;
                            if (mapScreenToNorm(e.getX(), e.getY(), norm)) {
                                performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
                                showRipple(e.getX(), e.getY(), 0x34D399);
                                sendAbsClick(norm[0], norm[1], "double");
                            }
                        } else {
                            lastTapUpAt = now;
                            lastTapX = e.getX();
                            lastTapY = e.getY();
                            if (mapScreenToNorm(e.getX(), e.getY(), norm)) {
                                performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
                                showRipple(e.getX(), e.getY(), 0x38BDF8);
                                sendAbsClick(norm[0], norm[1], null);
                            }
                        }
                    }
                    return true;
            }
            return super.onTouchEvent(e);
        }

        private void clampPan() {
            float limX = getWidth() * (viewScale * (fillCrop ? 1.3f : 1f) - 0.8f) * 0.55f;
            float limY = getHeight() * (viewScale * (fillCrop ? 1.3f : 1f) - 0.8f) * 0.55f;
            panX = Math.max(-Math.max(0f, limX), Math.min(Math.max(0f, limX), panX));
            panY = Math.max(-Math.max(0f, limY), Math.min(Math.max(0f, limY), panY));
        }

        @Override
        protected void onDraw(Canvas canvas) {
            // 1) 点击波纹（左键冰蓝 / 双击翡翠绿 / 右键珊瑚橙）
            if (tapAnim >= 0f && tapX >= 0f) {
                float r = (8f + 32f * tapAnim) * density;
                ripplePaint.setColor(Color.argb(Math.round((1f - tapAnim) * 235),
                        Color.red(tapRgb), Color.green(tapRgb), Color.blue(tapRgb)));
                canvas.drawCircle(tapX, tapY, r, ripplePaint);
                tapAnim += 0.08f;
                if (tapAnim > 1f) tapAnim = -1f;
                else postInvalidateOnAnimation();
            }
            // 1.5) 原生触屏实时触点反馈环
            if (touchMode == MODE_NATIVE_TOUCH && !activeTouchPts.isEmpty()) {
                for (float[] tp : activeTouchPts) {
                    canvas.drawCircle(tp[0], tp[1], 18f * density, touchDotPaint);
                }
            }
            // 2) 长按 2.2x 放大镜准星（不再叠画本地假鼠标，避免与电脑真实光标错位/双光标）
            if (loupeActive) {
                float lr = 52f * density;
                float cx = loupeX;
                float cy = Math.max(lr + 10f * density, loupeY - 82f * density);
                if (loupeBmp != null && !loupeBmp.isRecycled()) {
                    float[] norm = new float[2];
                    if (mapScreenToNorm(loupeX, loupeY, norm)) {
                        float bx = norm[0] * loupeBmp.getWidth();
                        float by = norm[1] * loupeBmp.getHeight();
                        float zoom = 2.2f * density;
                        BitmapShader shader = new BitmapShader(loupeBmp, Shader.TileMode.CLAMP, Shader.TileMode.CLAMP);
                        loupeMat.reset();
                        loupeMat.postTranslate(-bx, -by);
                        loupeMat.postScale(zoom, zoom);
                        loupeMat.postTranslate(cx, cy);
                        shader.setLocalMatrix(loupeMat);
                        loupeImgPaint.setShader(shader);
                        canvas.drawCircle(cx, cy, lr, loupeImgPaint);
                    }
                } else {
                    loupeImgPaint.setShader(null);
                    loupeImgPaint.setColor(0xCC0D141F);
                    canvas.drawCircle(cx, cy, lr, loupeImgPaint);
                }
                canvas.drawCircle(cx, cy, lr, loupeRing);
                canvas.drawLine(cx - 12f * density, cy, cx + 12f * density, cy, loupeCross);
                canvas.drawLine(cx, cy - 12f * density, cx, cy + 12f * density, loupeCross);
            }
        }
    }
}
