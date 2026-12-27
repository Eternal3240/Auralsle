package com.auraisle.companion;

import android.animation.LayoutTransition;
import android.app.Activity;
import android.app.AlertDialog;
import android.content.BroadcastReceiver;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.ContentValues;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.pm.PackageManager;
import android.content.res.ColorStateList;
import android.content.res.Configuration;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.Typeface;
import android.graphics.drawable.ColorDrawable;
import android.graphics.drawable.GradientDrawable;
import android.hardware.Sensor;
import android.hardware.SensorEvent;
import android.hardware.SensorEventListener;
import android.hardware.SensorManager;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Environment;
import android.os.Handler;
import android.os.Looper;
import android.os.PowerManager;
import android.provider.MediaStore;
import android.provider.Settings;
import android.text.InputType;
import android.text.TextUtils;
import android.view.Gravity;
import android.view.HapticFeedbackConstants;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.view.animation.PathInterpolator;
import android.widget.Button;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.ProgressBar;
import android.widget.ScrollView;
import android.widget.SeekBar;
import android.widget.Switch;
import android.widget.TextView;
import android.widget.Toast;

import org.json.JSONArray;
import org.json.JSONObject;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.PrintWriter;
import java.io.StringWriter;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;
import java.util.Locale;
import java.util.concurrent.atomic.AtomicBoolean;

public class MainActivity extends Activity implements SensorEventListener {
    private static final int TAB_CONNECT = 0;
    private static final int TAB_SHARE = 1;
    private static final int TAB_ISLAND = 2;
    private static final int TAB_REMOTE = 3;
    private static final int TAB_COUNT = 4;

    private static final int REQ_PICK_FILES = 2001;
    private static final int REQ_SHIZUKU_PERM = 2002;
    private static final int REQ_QR_SCAN = 2003;
    private static final int REQ_PICK_IMAGE = 2004;
    private static final int REQ_CAMERA_CAPTURE = 2005;
    private static final int REQ_MEDIA_PERM = 2006;
    private static final int REQ_QR_TYPE_TO_PC = 2007;
    private static final PathInterpolator EASE_OUT_EXPO = new PathInterpolator(0.18f, 0.9f, 0.2f, 1f);

    private boolean isDark = true;
    private int cBg, cCard, cCardStroke, cCtrl, cCtrlStroke, cTrack;
    private int cAccent, cAccentSoft, cAccentText, cGreen, cGreenBtnBg, cAmber, cRed, cCyan, cInk, cDim;
    private int cTopTintStart, cTopTintEnd, cDockTintTop, cDockTintBot, cDockRimTop, cDockRimBot;
    private int cPillTop, cPillBot, cPillRim, cLogBg, cErrLogText;

    private static final class Api30Insets {
        static int[] read(WindowInsets insets) {
            android.graphics.Insets sys = insets.getInsets(
                    WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout()
            );
            return new int[]{sys.top, sys.bottom};
        }

        static void setupEdgeToEdge(Window w, boolean lightBars) {
            w.setDecorFitsSystemWindows(false);
            WindowInsetsController ctrl = w.getInsetsController();
            if (ctrl != null) {
                int mask = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS
                        | WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS;
                ctrl.setSystemBarsAppearance(lightBars ? mask : 0, mask);
            }
        }
    }

    private static final class Api31DynamicColor {
        static int getAccent(Context ctx, boolean dark) {
            try {
                int res = dark ? android.R.color.system_accent1_300 : android.R.color.system_accent1_600;
                return ctx.getColor(res);
            } catch (Throwable ignored) {
                return dark ? Color.parseColor("#2B8CFF") : Color.parseColor("#1E7BF5");
            }
        }
    }

    private Prefs prefs;
    private final Handler main = new Handler(Looper.getMainLooper());
    private BlurTargetLayout blurTarget;
    private SpringPagerLayout pager;
    private DraggableGlassDockView dockWrap;
    private final ScrollView[] tabScrolls = new ScrollView[TAB_COUNT];
    private TextView statusBadge;

    // 摇一摇隔空击掌传感器
    private SensorManager accelMgr;
    private Sensor accelSensor;
    private boolean shakeRegistered = false;
    private long lastShakeAt = 0L;

    private boolean autoScannedOnce = false;
    private boolean scanning = false;
    private boolean roamAttempted = false;
    private volatile boolean trustRequestBusy = false;
    private volatile boolean pairingBusy = false;
    private volatile AtomicBoolean activeUploadCancel;
    private int lastTopInset = -1;
    private int lastBottomInset = -1;
    private Uri pendingCameraUri;

    // Connect Tab
    private LinearLayout pairedBannerCard;
    private TextView pairedTitleTv, pairedSubTv;
    private Button connectTrustBtn;
    private LinearLayout savedPcsCard, savedPcsBox;
    private TextView scanSummaryTv;
    private LinearLayout scanSkeletonBox, epermDiagBox;
    private TextView epermDiagTv;
    private Button repairNetBtn;
    private LinearLayout peersListBox;
    private final List<AuraClient.PeerBean> livePeers = new ArrayList<>();
    private EditText hostEt, portEt, pinEt;
    private TextView privStatusTv, normalKeepAliveTv;
    private Button shizukuBtn, notifAppsBtn;
    private Switch shotSwitch;

    // Share Tab
    private LinearLayout shareEmptyCard, shareContentWrap;
    private LinearLayout txCard;
    private TextView txTitleTv, txMetaTv;
    private ProgressBar txBar;
    private LinearLayout shareErrBox;
    private TextView shareErrTv;
    private LinearLayout clipHistBox, outboxListBox, shelfListBox, receivedListBox;
    private Button clipViewBtn, shelfViewBtn;
    private JSONObject lastShareStateJson;
    private final android.util.LruCache<String, Bitmap> previewThumbCache = new android.util.LruCache<>(24);
    private TextView receivedCountBadge;
    private Button receivedClearBtn;

    // Living Island Tab
    private LinearLayout islandEmptyCard, islandContentWrap;
    private PetMoodOrbView petOrb;
    private TextView petStateBadge, petStatsBadge;
    private Button petSleepBtn;
    private boolean currentPetSleeping = false;
    private TextView pomoTimeTv, pomoPhaseTv;
    private MetricProgressView pomoBar;
    private Button pomoToggleBtn;
    private TextView waterValTv;
    private MetricProgressView waterBar;
    private LinearLayout todoListBox;

    // Remote Tab
    private LinearLayout remoteEmptyCard, remoteContentWrap;
    private TextView telTitleTv, pcTrustBadge;
    private LinearLayout pcErrBox;
    private TextView pcErrorTv;
    private Button wolOfflineBtn;
    private LinearLayout pcSkeletonBox, pcGridBox;
    private TextView mCpuVal, mCpuSub, mRamVal, mRamSub, mGpuVal, mGpuSub, mBatVal, mBatSub;
    private MetricProgressView pCpu, pRam, pGpu, pBat;
    private TextView pcNetTv;
    private ImageView mediaCoverIv;
    private FrameLayout mediaCoverWrap;
    private String lastCoverHash = "";
    private TextView mediaTrackTv, mediaArtistTv, mediaLyricTv;
    private ImageView playPauseIconIv;
    private RelativeCapsuleSliderView volSlider, brightSlider;
    private long lastVolSendAt = 0L;
    private long lastBrightSendAt = 0L;
    private Runnable pendingVolRunnable;
    private Runnable pendingBrightRunnable;
    private LinearLayout macroPresetRow, macroKeysRow;
    private Button trustBtn;
    private TextView aiHeaderBadge;
    private LinearLayout aiConflictBox, aiFleetBox, askListBox;
    private TextView aiConflictTv;
    private TouchpadView touchpadView;
    private LinearLayout inlineTouchpadBody;
    private Switch inlineTouchpadSwitch;
    private JSONObject lastRemoteJson;

    private String lastPeersSig = "";
    private String lastClipsSig = "";
    private String lastOutboxSig = "";
    private String lastShelfSig = "";
    private String lastReceivedSig = null;
    private volatile long lastAutoSeamlessAt = 0L;
    private volatile boolean autoSeamlessBusy = false;
    private String lastAsksSig = "";
    private String lastFleetSig = "";
    private String lastTodosSig = "";
    private String lastSavedPcsSig = "";
    private String lastFocusedClip = "";
    private boolean firstRemoteLoaded = false;

    private Runnable pollTick;
    private boolean tickActive = false;

    private final ShizukuClient.StatusListener shizukuListener = () -> main.post(() -> {
        if (ShizukuClient.isRunning() && ShizukuClient.hasPermission()) {
            ShizukuClient.bindUserService(this, null);
        }
        refreshPrivilegeAsync(false);
    });

    private final BroadcastReceiver filesReceiver = new BroadcastReceiver() {
        @Override
        public void onReceive(Context context, Intent intent) {
            if (intent == null) return;
            String act = intent.getAction();
            if (AuraForegroundService.ACTION_FILES_UPDATED.equals(act)) {
                lastOutboxSig = "";
                lastShelfSig = "";
                lastReceivedSig = null;
                refreshStateAsync();
                refreshReceivedFilesUi();
            } else if (AuraForegroundService.ACTION_TRANSFER_PROGRESS.equals(act)) {
                boolean active = intent.getBooleanExtra("active", false);
                String name = intent.getStringExtra("name");
                long done = intent.getLongExtra("done", 0L);
                long total = intent.getLongExtra("total", 0L);
                long speed = intent.getLongExtra("speed", 0L);
                String dir = intent.getStringExtra("direction");
                updateTxProgressUi(active, dir == null ? "接收" : dir, name == null ? "" : name, done, total, speed);
            }
        }
    };

    private void initThemeColors() {
        int mode = prefs.getThemeMode();
        if (mode == 1) isDark = false;
        else if (mode == 2) isDark = true;
        else {
            int uiMode = getResources().getConfiguration().uiMode & Configuration.UI_MODE_NIGHT_MASK;
            isDark = uiMode == Configuration.UI_MODE_NIGHT_YES;
        }

        int accent = (prefs.isDynamicColor() && Build.VERSION.SDK_INT >= 31)
                ? Api31DynamicColor.getAccent(this, isDark)
                : (isDark ? Color.parseColor("#2B8CFF") : Color.parseColor("#1677FF"));

        if (isDark) {
            cBg = Color.parseColor("#090C12");
            cCard = Color.parseColor("#131924");
            cCardStroke = Color.parseColor("#1EFFFFFF");
            cCtrl = Color.parseColor("#1E2634");
            cCtrlStroke = Color.parseColor("#22FFFFFF");
            cTrack = Color.parseColor("#2B3444");
            cAccent = accent;
            cAccentSoft = Color.argb(0x28, Color.red(accent), Color.green(accent), Color.blue(accent));
            cAccentText = Color.parseColor("#7CC0FF");
            cGreen = Color.parseColor("#34D399");
            cGreenBtnBg = Color.parseColor("#065F46");
            cAmber = Color.parseColor("#FBBF24");
            cRed = Color.parseColor("#F87171");
            cCyan = Color.parseColor("#7DD3FC");
            cInk = Color.parseColor("#F3F6FB");
            cDim = Color.parseColor("#8F9EB2");
            cTopTintStart = Color.parseColor("#DA090C12");
            cTopTintEnd = Color.parseColor("#5A090C12");
            cDockTintTop = Color.parseColor("#442C3546");
            cDockTintBot = Color.parseColor("#5411161F");
            cDockRimTop = Color.parseColor("#6AFFFFFF");
            cDockRimBot = Color.parseColor("#1CFFFFFF");
            cPillTop = Color.parseColor("#44FFFFFF");
            cPillBot = Color.parseColor("#24FFFFFF");
            cPillRim = Color.parseColor("#48FFFFFF");
            cLogBg = Color.parseColor("#0B0F17");
            cErrLogText = Color.parseColor("#FCA5A5");
        } else {
            cBg = Color.parseColor("#EDF1F7");
            cCard = Color.parseColor("#FFFFFFFF");
            cCardStroke = Color.parseColor("#100F172A");
            cCtrl = Color.parseColor("#F1F4F9");
            cCtrlStroke = Color.parseColor("#140F172A");
            cTrack = Color.parseColor("#DDE4EE");
            cAccent = accent;
            cAccentSoft = Color.argb(0x18, Color.red(accent), Color.green(accent), Color.blue(accent));
            cAccentText = Color.parseColor("#1565D8");
            cGreen = Color.parseColor("#059669");
            cGreenBtnBg = Color.parseColor("#047857");
            cAmber = Color.parseColor("#D97706");
            cRed = Color.parseColor("#DC2626");
            cCyan = Color.parseColor("#0284C7");
            cInk = Color.parseColor("#0F172A");
            cDim = Color.parseColor("#64748B");
            cTopTintStart = Color.parseColor("#E2EDF1F7");
            cTopTintEnd = Color.parseColor("#5CEDF1F7");
            cDockTintTop = Color.parseColor("#66FFFFFF");
            cDockTintBot = Color.parseColor("#4CE4EBF5");
            cDockRimTop = Color.parseColor("#EEFFFFFF");
            cDockRimBot = Color.parseColor("#60CBD5E1");
            cPillTop = Color.parseColor("#D6FFFFFF");
            cPillBot = Color.parseColor("#92E2E8F0");
            cPillRim = Color.parseColor("#D6FFFFFF");
            cLogBg = Color.parseColor("#F1F5F9");
            cErrLogText = Color.parseColor("#B91C1C");
        }
    }

    private String themeModeLabel(int mode) {
        if (mode == 1) return "浅色";
        if (mode == 2) return "深色";
        return "自动";
    }

    private void cycleThemeMode() {
        int next = (prefs.getThemeMode() + 1) % 3;
        prefs.setThemeMode(next);
        prefs.setLastTab(pager != null ? pager.getCurrentPage() : TAB_CONNECT);
        toast("已切换为：" + (next == 0 ? "跟随系统" : next == 1 ? "浅色模式" : "深色模式"));
        recreate();
    }

    private int dialogTheme() {
        return isDark
                ? android.R.style.Theme_DeviceDefault_Dialog_Alert
                : android.R.style.Theme_DeviceDefault_Light_Dialog_Alert;
    }

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        installCrashRecorder();
        super.onCreate(savedInstanceState);
        AuraClient.init(this);
        PrivilegeManager.init(this);
        ShizukuClient.requestBinder(this);
        prefs = new Prefs(this);
        if (prefs.hasConnection() && prefs.getSavedPcs().isEmpty()) {
            prefs.upsertSavedPc(prefs.getPcName(), prefs.getHost(), prefs.getPort(), prefs.getToken(), prefs.isTrusted());
        }
        initThemeColors();
        applyExcludeFromRecents(prefs.isHideFromRecents());
        ShizukuClient.addListener(shizukuListener);

        try {
            accelMgr = (SensorManager) getSystemService(Context.SENSOR_SERVICE);
            if (accelMgr != null) accelSensor = accelMgr.getDefaultSensor(Sensor.TYPE_ACCELEROMETER);
            if (getWindow() != null) getWindow().setBackgroundDrawable(new ColorDrawable(cBg));
            if (Build.VERSION.SDK_INT >= 33) {
                requestPermissions(new String[]{"android.permission.POST_NOTIFICATIONS"}, 100);
            }
        } catch (Throwable ignored) {}

        // 1) Dimezis/BlurView v3 架构：BlurTargetLayout 包裹 4 页 SpringPagerLayout
        blurTarget = new BlurTargetLayout(this);
        blurTarget.setBackdropColor(cBg);

        pager = new SpringPagerLayout(this);
        pager.setBackgroundColor(cBg);
        for (int i = 0; i < TAB_COUNT; i++) {
            ScrollView sv = new ScrollView(this);
            sv.setSmoothScrollingEnabled(true);
            sv.setOverScrollMode(View.OVER_SCROLL_ALWAYS);
            sv.setFillViewport(true);
            sv.setClipToPadding(false);
            sv.setVerticalScrollBarEnabled(false);
            sv.setDescendantFocusability(ViewGroup.FOCUS_BEFORE_DESCENDANTS);
            sv.setFocusableInTouchMode(true);
            sv.setPadding(dp(14), dp(96), dp(14), dp(104));
            sv.setOnScrollChangeListener((v, scrollX, scrollY, oldScrollX, oldScrollY) -> {
                if (blurTarget != null) blurTarget.invalidateWithConsumers();
            });
            LinearLayout box = new LinearLayout(this);
            box.setOrientation(LinearLayout.VERTICAL);
            box.setLayoutTransition(makeSmoothTransition());
            sv.addView(box, new ViewGroup.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT
            ));
            pager.addView(sv);
            tabScrolls[i] = sv;
            if (i == TAB_CONNECT) buildConnectTab(box);
            else if (i == TAB_SHARE) buildShareTab(box);
            else if (i == TAB_ISLAND) buildIslandTab(box);
            else buildRemoteTab(box);
        }
        blurTarget.addView(pager, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT
        ));

        // 2) 真·渐进可变高斯模糊顶栏（紧致高度，不遮挡首卡）
        final BackdropBlurView topBarWrap = new BackdropBlurView(
                this,
                BackdropBlurView.MODE_PROGRESSIVE_TOP,
                0f,
                dp(22),
                cTopTintStart,
                cTopTintEnd,
                Color.TRANSPARENT,
                Color.TRANSPARENT,
                isDark,
                0.56f
        );
        topBarWrap.setBlurTarget(blurTarget);

        final LinearLayout headerBar = new LinearLayout(this);
        headerBar.setOrientation(LinearLayout.HORIZONTAL);
        headerBar.setGravity(Gravity.CENTER_VERTICAL);
        headerBar.setPadding(dp(20), dp(12), dp(16), dp(8));

        TextView title = label("灵屿互联", 21f, cInk, true);
        headerBar.addView(title, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));

        TextView themeBtn = label(themeModeLabel(prefs.getThemeMode()), 11.5f, cInk, true);
        themeBtn.setBackground(roundStroke(isDark ? Color.parseColor("#66242C3B") : Color.parseColor("#AAFFFFFF"), 14, cDockRimTop));
        themeBtn.setPadding(dp(10), dp(5), dp(10), dp(5));
        themeBtn.setOnClickListener(v -> cycleThemeMode());
        attachPressScale(themeBtn);
        LinearLayout.LayoutParams thLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT
        );
        thLp.rightMargin = dp(8);
        headerBar.addView(themeBtn, thLp);

        statusBadge = label(formatStatusBadge(prefs.hasConnection(), false), 11.5f, prefs.hasConnection() ? cGreen : cDim, true);
        statusBadge.setBackground(roundStroke(isDark ? Color.parseColor("#66242C3B") : Color.parseColor("#AAFFFFFF"), 14, cDockRimTop));
        statusBadge.setPadding(dp(10), dp(5), dp(10), dp(5));
        statusBadge.setOnClickListener(v -> showQuickSwitcherDialog());
        attachPressScale(statusBadge);
        headerBar.addView(statusBadge);

        topBarWrap.addView(headerBar, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.TOP
        ));

        // 3) Liquid Glass 2.0 光学折射可拖动悬浮玻璃底栏（4 Tab：连接 · 快传 · 灵岛 · 遥控）
        dockWrap = new DraggableGlassDockView(
                this,
                dp(30),
                dp(28),
                cDockTintTop,
                cDockTintBot,
                cDockRimTop,
                cDockRimBot,
                cPillTop,
                cPillBot,
                cPillRim,
                cInk,
                cDim,
                cAccent,
                isDark,
                new String[]{"连接", "快传", "灵岛", "遥控"},
                new int[]{R.drawable.ic_tab_connect, R.drawable.ic_tab_share, R.drawable.ic_tab_island, R.drawable.ic_tab_remote}
        );
        dockWrap.setBlurTarget(blurTarget);
        dockWrap.setOnDockListener(new DraggableGlassDockView.OnDockListener() {
            @Override
            public void onDockScrub(float pagePos) {
                pager.scrubToPosition(pagePos);
                blurTarget.invalidateWithConsumers();
            }

            @Override
            public void onDockRelease(int targetIndex, float pageVelocity) {
                pager.settleFromScrub(targetIndex, pageVelocity);
                blurTarget.invalidateWithConsumers();
            }

            @Override
            public void onDockSelect(int index, boolean animate) {
                pager.setCurrentPage(index, animate);
                blurTarget.invalidateWithConsumers();
            }
        });

        pager.setOnPageListener(new SpringPagerLayout.OnPageListener() {
            @Override
            public void onScroll(float pagePos) {
                dockWrap.setVisualPosition(pagePos);
                blurTarget.invalidateWithConsumers();
            }

            @Override
            public void onPageSelected(int index) {
                dockWrap.pulseTabIcon(index);
                onTabActivated(index);
            }
        });

        final FrameLayout frame = new FrameLayout(this);
        frame.setClipChildren(false);
        frame.setClipToPadding(false);
        frame.setBackgroundColor(cBg);
        frame.addView(blurTarget, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT
        ));

        final FrameLayout.LayoutParams topBarLp = new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, dp(86), Gravity.TOP
        );
        frame.addView(topBarWrap, topBarLp);

        int dockW = Math.min(dp(336), Math.max(dp(260), getResources().getDisplayMetrics().widthPixels - dp(28)));
        final FrameLayout.LayoutParams dockLp = new FrameLayout.LayoutParams(
                dockW, dp(60), Gravity.BOTTOM | Gravity.CENTER_HORIZONTAL
        );
        dockLp.bottomMargin = dp(18);
        frame.addView(dockWrap, dockLp);

        frame.setOnApplyWindowInsetsListener((v, insets) -> {
            try {
                int topInset, bottomInset;
                if (Build.VERSION.SDK_INT >= 30) {
                    int[] arr = Api30Insets.read(insets);
                    topInset = arr[0];
                    bottomInset = arr[1];
                } else {
                    topInset = insets.getSystemWindowInsetTop();
                    bottomInset = insets.getSystemWindowInsetBottom();
                }
                if (topInset != lastTopInset || bottomInset != lastBottomInset) {
                    lastTopInset = topInset;
                    lastBottomInset = bottomInset;
                    topBarLp.height = topInset + dp(70);
                    topBarWrap.requestLayout();
                    headerBar.setPadding(dp(20), topInset + dp(8), dp(16), dp(6));
                    dockLp.bottomMargin = bottomInset + dp(16);
                    dockWrap.requestLayout();
                    int scrollTop = topInset + dp(62);
                    int scrollBottom = bottomInset + dp(102);
                    for (ScrollView sv : tabScrolls) {
                        sv.setPadding(dp(14), scrollTop, dp(14), scrollBottom);
                    }
                    blurTarget.invalidateWithConsumers();
                }
            } catch (Throwable ignored) {}
            return insets;
        });

        setContentView(frame);
        frame.post(() -> {
            configureEdgeToEdgeSafe();
            try { frame.requestApplyInsets(); } catch (Throwable ignored) {}
            dockWrap.setVisualPosition(pager.getCurrentPage());
            blurTarget.invalidateWithConsumers();
            maybeShowPreviousCrashDialog();
        });

        try {
            IntentFilter f = new IntentFilter();
            f.addAction(AuraForegroundService.ACTION_FILES_UPDATED);
            f.addAction(AuraForegroundService.ACTION_TRANSFER_PROGRESS);
            if (Build.VERSION.SDK_INT >= 33) registerReceiver(filesReceiver, f, Context.RECEIVER_NOT_EXPORTED);
            else registerReceiver(filesReceiver, f);
        } catch (Throwable ignored) {}

        if (prefs.isServiceEnabled() && prefs.hasConnection()) {
            try { AuraForegroundService.start(this); } catch (Throwable ignored) {}
        }

        pollTick = new Runnable() {
            @Override
            public void run() {
                if (!tickActive) return;
                try {
                    if (prefs.hasConnection()) {
                        int p = pager.getCurrentPage();
                        if (p == TAB_SHARE) refreshStateAsync();
                        else if (p == TAB_ISLAND || p == TAB_REMOTE) refreshRemoteAsync();
                    }
                } catch (Throwable ignored) {}
                main.postDelayed(this, 2500);
            }
        };

        int restoreTab = prefs.getLastTab();
        int initialTab;
        if (restoreTab >= 0 && restoreTab < TAB_COUNT) {
            prefs.setLastTab(-1);
            initialTab = restoreTab;
        } else {
            initialTab = prefs.hasConnection() ? TAB_ISLAND : TAB_CONNECT;
        }
        pager.setCurrentPage(initialTab, false);
        updateEmptyStates();
        onTabActivated(initialTab);
        refreshPairedBanner();
        refreshSavedPcsUi();
        refreshReceivedFilesUi();
        refreshPrivilegeAsync(false);
        renderCachedTelemetryIfAny();
        autoSeamlessConnectAsync();
    }

    private String formatStatusBadge(boolean connected, boolean offline) {
        if (!prefs.hasConnection()) return "○ 未连接";
        if (offline) return "○ 离线";
        return (prefs.isE2eeEnabled() ? "🔒 " : "● ") + (connected ? "已连接" : "已配置");
    }

    private LayoutTransition makeSmoothTransition() {
        LayoutTransition lt = new LayoutTransition();
        lt.setDuration(190);
        lt.enableTransitionType(LayoutTransition.APPEARING);
        lt.enableTransitionType(LayoutTransition.DISAPPEARING);
        lt.enableTransitionType(LayoutTransition.CHANGE_APPEARING);
        lt.enableTransitionType(LayoutTransition.CHANGE_DISAPPEARING);
        return lt;
    }

    private void triggerWol(final String mac, final String host, final String name) {
        if (mac == null || mac.isEmpty()) {
            toast("尚未获取到电脑 MAC 地址，请先连接一次在线电脑");
            return;
        }
        toast("正在发送 Wake-on-LAN 唤醒包到 " + name + "…");
        new Thread(() -> {
            boolean ok = WakeOnLan.sendMagicPacket(mac, host);
            main.post(() -> toast(ok ? ("已发送唤醒包 (" + mac + ") ✓") : "唤醒包发送失败，请检查 Wi-Fi"));
        }, "aura-wol").start();
    }

    private void showQuickSwitcherDialog() {
        LinearLayout box = new LinearLayout(this);
        box.setOrientation(LinearLayout.VERTICAL);
        box.setPadding(dp(18), dp(14), dp(18), dp(8));

        if (prefs.hasConnection()) {
            String fp = prefs.getPcFingerprint();
            String fpShort = fp.length() > 14 ? (fp.substring(0, 14) + "…") : (fp.isEmpty() ? "待首次握手锁定" : fp);
            String mac = prefs.getPcMac().isEmpty() ? "未获取" : prefs.getPcMac();
            String sec = (prefs.isE2eeEnabled() ? "AES-256-GCM 端到端加密已开启\n" : "端到端加密已关闭\n")
                    + "指纹：" + fpShort + "\nMAC：" + mac;
            TextView secTv = label(sec, 12f, prefs.isE2eeEnabled() ? cGreen : cAmber, false);
            secTv.setBackground(roundStroke(cLogBg, 12, cCardStroke));
            secTv.setPadding(dp(12), dp(10), dp(12), dp(10));
            box.addView(secTv);
            if (!prefs.getPcMac().isEmpty()) {
                box.addView(space(8));
                Button wolBtn = actionBtn("⚡ 局域网唤醒当前电脑 (WoL)", cCtrl, cCyan);
                wolBtn.setOnClickListener(v -> triggerWol(prefs.getPcMac(), prefs.getHost(), prefs.getPcName()));
                box.addView(wolBtn, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(38)));
            }
            box.addView(space(10));
        }

        List<Prefs.SavedPc> list = prefs.getSavedPcs();
        final AlertDialog[] holder = new AlertDialog[1];
        if (!list.isEmpty()) {
            box.addView(label("已保存电脑", 13f, cDim, true));
            for (final Prefs.SavedPc pc : list) {
                boolean cur = pc.host.equals(prefs.getHost()) && pc.port == prefs.getPort();
                box.addView(space(6));
                Button b = actionBtn((cur ? "● " : "") + pc.name + " (" + pc.host + ")", cur ? cAccent : cCtrl, cur ? Color.WHITE : cInk);
                b.setGravity(Gravity.START | Gravity.CENTER_VERTICAL);
                b.setOnClickListener(v -> {
                    if (!cur) {
                        prefs.switchToSavedPc(pc);
                        if (hostEt != null) hostEt.setText(pc.host);
                        if (portEt != null) portEt.setText(String.valueOf(pc.port));
                        lastSavedPcsSig = "";
                        firstRemoteLoaded = false;
                        updateEmptyStates();
                        refreshPairedBanner();
                        refreshSavedPcsUi();
                        refreshRemoteAsync();
                        try { AuraForegroundService.start(this); } catch (Throwable ignored) {}
                        toast("已切换到 " + pc.name);
                    }
                    if (holder[0] != null) holder[0].dismiss();
                });
                box.addView(b);
            }
        } else {
            box.addView(label("尚未保存任何电脑，前往「连接」页配对。", 12.5f, cDim, false));
        }

        holder[0] = new AlertDialog.Builder(this, dialogTheme())
                .setTitle("连接与安全")
                .setView(box)
                .setPositiveButton("前往连接页", (d, w) -> pager.setCurrentPage(TAB_CONNECT, true))
                .setNegativeButton("关闭", null)
                .show();
    }

    private void updateEmptyStates() {
        boolean connected = prefs.hasConnection();
        if (shareEmptyCard != null) shareEmptyCard.setVisibility(connected ? View.GONE : View.VISIBLE);
        if (shareContentWrap != null) shareContentWrap.setVisibility(connected ? View.VISIBLE : View.GONE);
        if (islandEmptyCard != null) islandEmptyCard.setVisibility(connected ? View.GONE : View.VISIBLE);
        if (islandContentWrap != null) islandContentWrap.setVisibility(connected ? View.VISIBLE : View.GONE);
        if (remoteEmptyCard != null) remoteEmptyCard.setVisibility(connected ? View.GONE : View.VISIBLE);
        if (remoteContentWrap != null) remoteContentWrap.setVisibility(connected ? View.VISIBLE : View.GONE);
    }

    private void onTabActivated(int idx) {
        updateEmptyStates();
        if (idx == TAB_CONNECT) {
            refreshPairedBanner();
            refreshSavedPcsUi();
            refreshPrivilegeAsync(false);
            if (!prefs.hasConnection() && !autoScannedOnce) {
                autoScannedOnce = true;
                triggerLanScan();
            }
        } else if (idx == TAB_SHARE) {
            refreshReceivedFilesUi();
            if (prefs.hasConnection()) refreshStateAsync();
        } else {
            if (prefs.hasConnection()) refreshRemoteAsync();
        }
    }

    private void attachPressScale(View v) {
        v.setOnTouchListener((view, ev) -> {
            int act = ev.getActionMasked();
            if (act == MotionEvent.ACTION_DOWN) {
                view.animate().scaleX(0.96f).scaleY(0.96f).setDuration(85).setInterpolator(EASE_OUT_EXPO).start();
            } else if (act == MotionEvent.ACTION_UP || act == MotionEvent.ACTION_CANCEL) {
                view.animate().scaleX(1f).scaleY(1f).setDuration(140).setInterpolator(EASE_OUT_EXPO).start();
            }
            return false;
        });
    }

    // 摇一摇手机隔空击掌彩蛋（仅前台激活）
    private void syncShakeSensor(boolean active) {
        if (accelMgr == null || accelSensor == null) return;
        if (active && prefs.isShakeHighFive() && !shakeRegistered) {
            try {
                accelMgr.registerListener(this, accelSensor, SensorManager.SENSOR_DELAY_UI);
                shakeRegistered = true;
            } catch (Throwable ignored) {}
        } else if ((!active || !prefs.isShakeHighFive()) && shakeRegistered) {
            try { accelMgr.unregisterListener(this); } catch (Throwable ignored) {}
            shakeRegistered = false;
        }
    }

    @Override
    public void onSensorChanged(SensorEvent event) {
        if (event == null || event.values == null || event.values.length < 3 || !prefs.hasConnection()) return;
        float gx = event.values[0] / SensorManager.GRAVITY_EARTH;
        float gy = event.values[1] / SensorManager.GRAVITY_EARTH;
        float gz = event.values[2] / SensorManager.GRAVITY_EARTH;
        double gForce = Math.sqrt(gx * gx + gy * gy + gz * gz);
        if (gForce > 2.45) {
            long now = System.currentTimeMillis();
            if (now - lastShakeAt > 2400L) {
                lastShakeAt = now;
                if (dockWrap != null) dockWrap.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
                if (petOrb != null) petOrb.triggerBurst("highfive");
                sendPetAction("highfive");
                toast("✋ 摇一摇隔空击掌！");
            }
        }
    }

    @Override
    public void onAccuracyChanged(Sensor sensor, int accuracy) {}

    private void installCrashRecorder() {
        final Thread.UncaughtExceptionHandler prev = Thread.getDefaultUncaughtExceptionHandler();
        Thread.setDefaultUncaughtExceptionHandler((t, e) -> {
            try {
                StringWriter sw = new StringWriter();
                e.printStackTrace(new PrintWriter(sw));
                File f = new File(getFilesDir(), "last_crash.txt");
                try (FileOutputStream fos = new FileOutputStream(f)) {
                    fos.write((t.getName() + "\n" + sw.toString()).getBytes(StandardCharsets.UTF_8));
                }
            } catch (Throwable ignored) {}
            if (prev != null) prev.uncaughtException(t, e);
        });
    }

    private void maybeShowPreviousCrashDialog() {
        try {
            final File f = new File(getFilesDir(), "last_crash.txt");
            if (!f.exists() || f.length() == 0) return;
            byte[] buf = new byte[(int) Math.min(f.length(), 8192)];
            try (FileInputStream fis = new FileInputStream(f)) {
                int n = fis.read(buf);
                if (n <= 0) return;
                final String trace = new String(buf, 0, n, StandardCharsets.UTF_8);
                ScrollView sv = new ScrollView(this);
                TextView tv = label(trace, 10.5f, cErrLogText, false);
                tv.setTypeface(Typeface.MONOSPACE);
                tv.setPadding(dp(14), dp(12), dp(14), dp(12));
                tv.setBackgroundColor(cLogBg);
                tv.setTextIsSelectable(true);
                sv.addView(tv);
                new AlertDialog.Builder(this, dialogTheme())
                        .setTitle("检测到上次闪退日志")
                        .setView(sv)
                        .setPositiveButton("复制并清除", (d, w) -> {
                            try {
                                ClipboardManager cm = (ClipboardManager) getSystemService(CLIPBOARD_SERVICE);
                                if (cm != null) cm.setPrimaryClip(ClipData.newPlainText("AuraIsleCrash", trace));
                                f.delete();
                            } catch (Throwable ignored) {}
                        })
                        .setNegativeButton("清除", (d, w) -> { try { f.delete(); } catch (Throwable ignored) {} })
                        .show();
            }
        } catch (Throwable ignored) {}
    }

    @SuppressWarnings("deprecation")
    private void configureEdgeToEdgeSafe() {
        try {
            Window w = getWindow();
            if (w == null) return;
            w.setStatusBarColor(Color.TRANSPARENT);
            w.setNavigationBarColor(Color.TRANSPARENT);
            if (Build.VERSION.SDK_INT >= 29) {
                try { w.setNavigationBarContrastEnforced(false); } catch (Throwable ignored) {}
            }
            boolean lightBars = !isDark;
            if (Build.VERSION.SDK_INT >= 30) {
                Api30Insets.setupEdgeToEdge(w, lightBars);
            } else {
                int flags = View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN
                        | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION
                        | View.SYSTEM_UI_FLAG_LAYOUT_STABLE;
                if (lightBars) {
                    flags |= View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR;
                    if (Build.VERSION.SDK_INT >= 26) flags |= View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR;
                }
                w.getDecorView().setSystemUiVisibility(flags);
            }
        } catch (Throwable ignored) {}
    }

    @Override
    protected void onResume() {
        super.onResume();
        ShizukuClient.requestBinder(this);
        if (dockWrap != null) dockWrap.setSensorActive(true);
        syncShakeSensor(true);
        if (touchpadView != null) {
            touchpadView.setSensitivity(prefs.getTouchpadSensitivity());
            touchpadView.setNaturalScroll(prefs.isNaturalScroll());
        }
        if (prefs.isServiceEnabled() && prefs.hasConnection() && !AuraForegroundService.isRunning()) {
            try { AuraForegroundService.start(this); } catch (Throwable ignored) {}
        }
        if (!tickActive && pollTick != null) {
            tickActive = true;
            main.postDelayed(pollTick, 1400);
        }
        updateEmptyStates();
        refreshPairedBanner();
        refreshSavedPcsUi();
        refreshReceivedFilesUi();
        refreshPrivilegeAsync(false);
        applyExcludeFromRecents(prefs.isHideFromRecents());
        refreshNotifAppsCountLabel();
        if (normalKeepAliveTv != null) normalKeepAliveTv.setText(KeepAliveHelper.summaryLine(this));
        if (prefs.hasConnection()) {
            int p = pager.getCurrentPage();
            if (p == TAB_SHARE) refreshStateAsync();
            else if (p == TAB_ISLAND || p == TAB_REMOTE) refreshRemoteAsync();
        } else if (!prefs.getSavedPcs().isEmpty()) {
            autoSeamlessConnectAsync();
        }
    }

    @Override
    public void onWindowFocusChanged(boolean hasFocus) {
        super.onWindowFocusChanged(hasFocus);
        if (hasFocus && prefs != null && prefs.hasConnection() && prefs.isBidirectionalClip()) {
            try {
                ClipboardManager cm = (ClipboardManager) getSystemService(CLIPBOARD_SERVICE);
                if (cm != null && cm.hasPrimaryClip() && cm.getPrimaryClip() != null && cm.getPrimaryClip().getItemCount() > 0) {
                    CharSequence cs = cm.getPrimaryClip().getItemAt(0).coerceToText(this);
                    if (cs != null && cs.length() > 0) {
                        final String txt = cs.toString();
                        if (!txt.equals(lastFocusedClip)) {
                            lastFocusedClip = txt;
                            AuraForegroundService.noteRemoteOrLocalClip(txt);
                            new Thread(() -> AuraClient.postClipboardText(prefs, txt), "aura-focus-clip").start();
                        }
                    }
                }
            } catch (Throwable ignored) {}
        }
    }

    @Override
    protected void onPause() {
        tickActive = false;
        if (dockWrap != null) dockWrap.setSensorActive(false);
        syncShakeSensor(false);
        if (pollTick != null) main.removeCallbacks(pollTick);
        super.onPause();
    }

    @Override
    protected void onDestroy() {
        tickActive = false;
        if (dockWrap != null) dockWrap.setSensorActive(false);
        syncShakeSensor(false);
        try { unregisterReceiver(filesReceiver); } catch (Throwable ignored) {}
        ShizukuClient.removeListener(shizukuListener);
        if (pollTick != null) main.removeCallbacks(pollTick);
        super.onDestroy();
    }

    private void renderCachedTelemetryIfAny() {
        String cached = prefs.getCachedTelemetryJson();
        if (!cached.isEmpty()) {
            try {
                updateRemoteViews(new JSONObject(cached));
                firstRemoteLoaded = true;
            } catch (Throwable ignored) {}
        }
    }

    private void refreshPairedBanner() {
        if (pairedBannerCard == null) return;
        if (!prefs.hasConnection()) {
            pairedBannerCard.setVisibility(View.GONE);
            return;
        }
        pairedBannerCard.setVisibility(View.VISIBLE);
        boolean tr = prefs.isTrusted();
        pairedTitleTv.setText(prefs.getPcName() + (tr ? " · 已信任设备" : " · 访客权限"));
        pairedTitleTv.setTextColor(tr ? cGreen : cInk);
        String enc = prefs.isE2eeEnabled() ? " · AES-256 加密" : "";
        pairedSubTv.setText(prefs.getHost() + ":" + prefs.getPort() + enc + (tr ? " · 已解锁电源与看屏" : " · 申请信任解锁电源/看屏"));
        connectTrustBtn.setVisibility(tr ? View.GONE : View.VISIBLE);
    }

    private void refreshSavedPcsUi() {
        if (savedPcsCard == null || savedPcsBox == null) return;
        List<Prefs.SavedPc> list = prefs.getSavedPcs();
        if (list.size() <= 1) {
            savedPcsCard.setVisibility(View.GONE);
            return;
        }
        StringBuilder sig = new StringBuilder();
        sig.append(prefs.getHost()).append(':').append(prefs.getPort()).append('#');
        for (Prefs.SavedPc p : list) sig.append(p.host).append(':').append(p.port).append('|').append(p.macAddr).append(';');
        if (sig.toString().equals(lastSavedPcsSig)) return;
        lastSavedPcsSig = sig.toString();

        savedPcsCard.setVisibility(View.VISIBLE);
        savedPcsBox.removeAllViews();
        for (final Prefs.SavedPc pc : list) {
            boolean cur = pc.host.equals(prefs.getHost()) && pc.port == prefs.getPort();
            savedPcsBox.addView(space(6));
            LinearLayout row = new LinearLayout(this);
            Button b = actionBtn(
                    (cur ? "● 当前 · " : "切换 · ") + pc.name + " (" + pc.host + ")",
                    cur ? cAccent : cCtrl,
                    cur ? Color.WHITE : cInk
            );
            b.setGravity(Gravity.START | Gravity.CENTER_VERTICAL);
            b.setOnClickListener(v -> {
                if (cur) return;
                prefs.switchToSavedPc(pc);
                hostEt.setText(pc.host);
                portEt.setText(String.valueOf(pc.port));
                lastSavedPcsSig = "";
                firstRemoteLoaded = false;
                refreshSavedPcsUi();
                refreshPairedBanner();
                toast("已切换到 " + pc.name);
                try { AuraForegroundService.start(this); } catch (Throwable ignored) {}
                refreshRemoteAsync();
            });
            b.setOnLongClickListener(v -> {
                new AlertDialog.Builder(this, dialogTheme())
                        .setTitle("移除已保存电脑")
                        .setMessage("确认移除 " + pc.name + " (" + pc.host + ")？")
                        .setPositiveButton("移除", (d, w) -> {
                            prefs.removeSavedPc(pc.host, pc.port);
                            lastSavedPcsSig = "";
                            refreshSavedPcsUi();
                        })
                        .setNegativeButton("取消", null)
                        .show();
                return true;
            });
            row.addView(b, new LinearLayout.LayoutParams(0, dp(40), 1f));
            if (!pc.macAddr.isEmpty()) {
                row.addView(hspace(6));
                Button wb = miniIconBtn("⚡唤醒", cCtrl, cCyan);
                wb.setLayoutParams(new LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, dp(40)));
                wb.setOnClickListener(v -> triggerWol(pc.macAddr, pc.host, pc.name));
                row.addView(wb);
            }
            savedPcsBox.addView(row);
        }
    }

    private void tryAutoRoamIfOffline() {
        if (roamAttempted) return;
        roamAttempted = true;
        new Thread(() -> {
            if (AuraClient.roamByDeviceId(this, prefs)) {
                main.post(() -> {
                    lastSavedPcsSig = "";
                    refreshSavedPcsUi();
                    refreshPairedBanner();
                    toast("已自动重连至 " + prefs.getPcName() + " (" + prefs.getHost() + ")");
                    refreshRemoteAsync();
                });
                return;
            }
            if (prefs.getSavedPcs().size() > 1) {
                Prefs.SavedPc found = AuraClient.roamSavedPcs(prefs);
                if (found != null && !(found.host.equals(prefs.getHost()) && found.port == prefs.getPort())) {
                    prefs.switchToSavedPc(found);
                    main.post(() -> {
                        lastSavedPcsSig = "";
                        refreshSavedPcsUi();
                        refreshPairedBanner();
                        toast("已自动漫游至：" + found.name);
                        refreshRemoteAsync();
                    });
                }
            }
        }, "aura-roam").start();
    }

    private void startTrustRequest() {
        if (!prefs.hasConnection()) { toast("请先连接电脑"); return; }
        if (trustRequestBusy) { toast("已发送信任申请，请在电脑灵动岛点击「同意」"); return; }
        trustRequestBusy = true;
        setTrustButtonsState("等待电脑灵动岛点击「同意」…", false);
        new Thread(() -> {
            try {
                JSONObject r = AuraClient.requestTrust(prefs);
                if ("approved".equals(r.optString("status", ""))) {
                    trustRequestBusy = false;
                    prefs.setTrusted(true);
                    main.post(() -> {
                        setTrustButtonsState("申请设为信任设备", true);
                        toast("已是信任设备 ✓");
                        refreshPairedBanner();
                        refreshRemoteAsync();
                    });
                    return;
                }
                String id = r.optString("request_id", "");
                if (id.isEmpty()) throw new Exception("电脑端未返回申请编号");
                main.post(() -> toast("已发送申请，请在电脑灵动岛点击「同意」"));
                for (int i = 0; i < 50; i++) {
                    Thread.sleep(1200);
                    JSONObject pr = AuraClient.pollTrust(prefs, id);
                    String st = pr.optString("status", "");
                    if ("approved".equals(st)) {
                        String tok = pr.optString("token", "");
                        if (!tok.isEmpty()) {
                            prefs.setToken(tok);
                            prefs.setTrusted(true);
                            prefs.upsertSavedPc(prefs.getPcName(), prefs.getHost(), prefs.getPort(), tok, true);
                            trustRequestBusy = false;
                            main.post(() -> {
                                try { AuraForegroundService.start(this); } catch (Throwable ignored) {}
                                setTrustButtonsState("申请设为信任设备", true);
                                toast("已升级为信任设备 ✓");
                                refreshPairedBanner();
                                refreshRemoteAsync();
                            });
                            return;
                        }
                    } else if ("rejected".equals(st)) {
                        trustRequestBusy = false;
                        main.post(() -> {
                            setTrustButtonsState("申请设为信任设备", true);
                            toast("电脑端已拒绝信任申请");
                        });
                        return;
                    }
                }
                trustRequestBusy = false;
                main.post(() -> {
                    setTrustButtonsState("申请设为信任设备", true);
                    toast("等待电脑端同意超时，请重试");
                });
            } catch (Throwable e) {
                trustRequestBusy = false;
                final String msg = e.getMessage() == null ? e.toString() : e.getMessage();
                main.post(() -> {
                    setTrustButtonsState("申请设为信任设备", true);
                    toast("申请失败：" + msg);
                });
            }
        }, "aura-trust-req").start();
    }

    private void setTrustButtonsState(String labelTxt, boolean enabled) {
        if (trustBtn != null) { trustBtn.setText(labelTxt); trustBtn.setEnabled(enabled); }
        if (connectTrustBtn != null) { connectTrustBtn.setText(labelTxt); connectTrustBtn.setEnabled(enabled); }
    }

    private void showEpermDiag(String detail) {
        if (epermDiagBox == null || epermDiagTv == null) return;
        if (detail == null || detail.trim().isEmpty()) {
            epermDiagBox.setVisibility(View.GONE);
            return;
        }
        epermDiagTv.setText(detail.trim());
        epermDiagBox.setVisibility(View.VISIBLE);
    }

    private void hideEpermDiag() {
        if (epermDiagBox != null) epermDiagBox.setVisibility(View.GONE);
    }

    private void triggerLanScan() {
        if (scanning) return;
        scanning = true;
        livePeers.clear();
        lastPeersSig = "";
        peersListBox.removeAllViews();
        hideEpermDiag();
        if (scanSkeletonBox != null) scanSkeletonBox.setVisibility(View.VISIBLE);
        scanSummaryTv.setText("正在发现附近电脑…");
        scanSummaryTv.setTextColor(cDim);
        final String typedHost = hostEt != null ? hostEt.getText().toString().trim() : "";
        final String prefHost = !typedHost.isEmpty() ? typedHost : prefs.getHost();
        final int prefPort = portEt != null ? parseIntOr(portEt.getText().toString().trim(), prefs.getPort()) : prefs.getPort();
        new Thread(() -> {
            try {
                AuraClient.ScanResult res = AuraClient.discoverPeers(this, prefHost, prefPort, 2800, peer -> main.post(() -> {
                    for (AuraClient.PeerBean ex : livePeers) {
                        if (ex.id.equals(peer.id)) return;
                    }
                    livePeers.add(peer);
                    if (scanSkeletonBox != null) scanSkeletonBox.setVisibility(View.GONE);
                    scanSummaryTv.setText("已发现 " + livePeers.size() + " 台电脑，点击即可免密连接");
                    scanSummaryTv.setTextColor(cGreen);
                    updatePeersList(livePeers);
                }));
                final boolean eperm = AuraClient.consumeEpermBlocked();
                final String diag = AuraClient.getLastSocketDiag();
                main.post(() -> {
                    scanning = false;
                    if (scanSkeletonBox != null) scanSkeletonBox.setVisibility(View.GONE);
                    scanSummaryTv.setText(res.note);
                    scanSummaryTv.setTextColor(res.peers.isEmpty() ? cAmber : cGreen);
                    if (eperm) showEpermDiag(diag.isEmpty() ? res.note : diag);
                    else hideEpermDiag();
                    updatePeersList(res.peers);
                });
            } catch (Throwable t) {
                main.post(() -> {
                    scanning = false;
                    if (scanSkeletonBox != null) scanSkeletonBox.setVisibility(View.GONE);
                    scanSummaryTv.setText("扫描异常：" + t.getMessage());
                    scanSummaryTv.setTextColor(cRed);
                });
            }
        }, "aura-ui-scan").start();
    }

    private boolean isPeerLocallyTrusted(AuraClient.PeerBean p) {
        if (p == null) return false;
        if (prefs.isTrusted() && !prefs.getToken().isEmpty()) {
            boolean matchHost = p.host.equals(prefs.getHost());
            boolean matchId = !p.id.isEmpty() && p.id.equals(prefs.getPcDeviceId());
            boolean matchFp = !p.fingerprint.isEmpty() && p.fingerprint.equals(prefs.getPcFingerprint());
            if (matchHost || matchId || matchFp) return true;
        }
        for (Prefs.SavedPc sp : prefs.getSavedPcs()) {
            if (!sp.trusted || sp.token.isEmpty()) continue;
            boolean matchHost = p.host.equals(sp.host);
            boolean matchId = !p.id.isEmpty() && p.id.equals(sp.deviceId);
            boolean matchFp = !p.fingerprint.isEmpty() && p.fingerprint.equals(sp.fingerprint);
            if (matchHost || matchId || matchFp) return true;
        }
        return false;
    }

    private List<String> collectSavedTokensFor(String host, String peerId, String peerFp) {
        List<String> out = new ArrayList<>();
        List<Prefs.SavedPc> saved = prefs.getSavedPcs();
        for (Prefs.SavedPc sp : saved) {
            if (sp.token.isEmpty()) continue;
            boolean matchId = peerId != null && !peerId.isEmpty() && peerId.equals(sp.deviceId);
            boolean matchFp = peerFp != null && !peerFp.isEmpty() && peerFp.equals(sp.fingerprint);
            boolean matchHost = host != null && !host.isEmpty() && host.equals(sp.host);
            if ((matchId || matchFp || matchHost) && !out.contains(sp.token)) {
                out.add(sp.token);
            }
        }
        String curTok = prefs.getToken();
        if (curTok != null && !curTok.isEmpty() && !out.contains(curTok)) {
            out.add(curTok);
        }
        for (Prefs.SavedPc sp : saved) {
            if (sp.trusted && !sp.token.isEmpty() && !out.contains(sp.token)) {
                out.add(sp.token);
            }
        }
        return out;
    }

    private void updatePeersList(List<AuraClient.PeerBean> peers) {
        StringBuilder sig = new StringBuilder();
        if (peers != null) {
            for (AuraClient.PeerBean p : peers) {
                sig.append(p.id).append('|').append(p.host).append(':').append(p.port).append('|').append(isPeerLocallyTrusted(p)).append(';');
            }
        }
        if (sig.toString().equals(lastPeersSig)) return;
        lastPeersSig = sig.toString();

        peersListBox.removeAllViews();
        if (peers == null || peers.isEmpty()) return;
        for (AuraClient.PeerBean p : peers) {
            peersListBox.addView(space(6));
            boolean trustedLocal = isPeerLocallyTrusted(p);
            Button pb = actionBtn((trustedLocal ? "直连 · " : "免密连接 · ") + p.name + " (" + p.host + ")", cCtrl, cGreen);
            pb.setGravity(Gravity.START | Gravity.CENTER_VERTICAL);
            pb.setOnClickListener(v -> {
                hostEt.setText(p.host);
                portEt.setText(String.valueOf(p.port));
                startPasswordlessPair(p.host, p.port, p.name, p.id, p.fingerprint);
            });
            peersListBox.addView(pb);
        }
    }

    private void onPairSuccess(String host, int port, String token, String name, boolean trusted, String deviceId, String fingerprint, String mac) {
        prefs.setHost(host);
        prefs.setPort(port);
        prefs.setToken(token);
        prefs.setPcName(name);
        prefs.setTrusted(trusted);
        prefs.setPcDeviceId(deviceId);
        prefs.setPcFingerprint(fingerprint);
        if (mac != null && !mac.isEmpty()) prefs.setPcMac(mac);
        prefs.setServiceEnabled(true);
        prefs.upsertSavedPc(name, host, port, token, trusted, deviceId, fingerprint, prefs.getPcMac());
        lastSavedPcsSig = "";
        roamAttempted = false;
        try { AuraForegroundService.start(this); } catch (Throwable ignored) {}
        statusBadge.setText(formatStatusBadge(true, false));
        statusBadge.setTextColor(cGreen);
        updateEmptyStates();
        refreshPairedBanner();
        refreshSavedPcsUi();
        refreshStateAsync();
        refreshRemoteAsync();
    }

    private void autoSeamlessConnectAsync() {
        if (autoSeamlessBusy || pairingBusy) return;
        long now = System.currentTimeMillis();
        if (now - lastAutoSeamlessAt < 8_000L) return;
        if (!prefs.hasConnection() && prefs.getSavedPcs().isEmpty()) return;
        lastAutoSeamlessAt = now;
        autoSeamlessBusy = true;
        new Thread(() -> {
            try {
                // 1) 若当前已有配置，先轻探 /api/mobile/remote/status 校验是否已直通
                if (prefs.hasConnection()) {
                    try {
                        JSONObject rm = AuraClient.fetchRemoteStatus(prefs);
                        prefs.setCachedTelemetryJson(rm.toString());
                        main.post(() -> {
                            firstRemoteLoaded = true;
                            statusBadge.setText(formatStatusBadge(true, false));
                            statusBadge.setTextColor(cGreen);
                            updateRemoteViews(rm);
                        });
                        return;
                    } catch (Throwable ignored) {}
                }
                // 2) 携已知信任令牌静默探测历史已保存电脑（含 IP 变更发现）
                java.util.List<Prefs.SavedPc> saved = prefs.getSavedPcs();
                if (prefs.hasConnection()) {
                    Prefs.SavedPc cur = new Prefs.SavedPc(
                            prefs.getPcName(), prefs.getHost(), prefs.getPort(),
                            prefs.getToken(), prefs.isTrusted(), 0L,
                            prefs.getPcDeviceId(), prefs.getPcFingerprint(), prefs.getPcMac()
                    );
                    saved.add(0, cur);
                }
                for (Prefs.SavedPc sp : saved) {
                    if (sp.host == null || sp.host.isEmpty()) continue;
                    AuraClient.ProbeDiag diag = AuraClient.probeSingleHost(this, sp.host, sp.port);
                    if (diag.ok && diag.peer != null) {
                        java.util.List<String> toks = collectSavedTokensFor(sp.host, diag.peer.id, diag.peer.fingerprint);
                        if (toks.isEmpty()) continue;
                        try {
                            JSONObject resp = AuraClient.requestPasswordlessPairFull(sp.host, sp.port, prefs.getDeviceName(), toks);
                            if ("approved".equals(resp.optString("status", ""))) {
                                String tok = resp.optString("token", "");
                                if (!tok.isEmpty()) {
                                    final String fHost = sp.host;
                                    final int fPort = sp.port;
                                    final String fName = resp.optString("device_name", diag.peer.name);
                                    final String fDevId = resp.optString("device_id", diag.peer.id);
                                    final String fFp = resp.optString("fingerprint", diag.peer.fingerprint);
                                    final String fMac = resp.optString("mac", sp.macAddr);
                                    final boolean fTr = resp.optBoolean("trusted", true);
                                    main.post(() -> onPairSuccess(fHost, fPort, tok, fName, fTr, fDevId, fFp, fMac));
                                    return;
                                }
                            }
                        } catch (Throwable ignored) {}
                    }
                }
            } catch (Throwable ignored) {
            } finally {
                autoSeamlessBusy = false;
            }
        }, "aura-seamless").start();
    }

    private void startPasswordlessPair(final String host, final int port, final String targetLabel) {
        startPasswordlessPair(host, port, targetLabel, "", "");
    }

    private void startPasswordlessPair(final String host, final int port, final String targetLabel, final String peerId, final String peerFp) {
        if (host == null || host.trim().isEmpty()) { toast("请先填写或扫描选择电脑 IP"); return; }
        if (pairingBusy) { toast("正在等待电脑端确认，请稍候…"); return; }
        pairingBusy = true;
        hideEpermDiag();
        final String fh = host.trim();
        final int fp = port > 0 ? port : 45822;
        final String disp = (targetLabel == null || targetLabel.isEmpty()) ? fh : targetLabel;
        final List<String> knownTokens = collectSavedTokensFor(fh, peerId, peerFp);
        scanSummaryTv.setText("正在连接 " + disp + "…");
        scanSummaryTv.setTextColor(cCyan);
        new Thread(() -> {
            try {
                final JSONObject reqResp = AuraClient.requestPasswordlessPairFull(fh, fp, prefs.getDeviceName(), knownTokens);
                if ("approved".equals(reqResp.optString("status", ""))) {
                    String tok = reqResp.optString("token", "");
                    if (!tok.isEmpty()) {
                        String name = reqResp.optString("device_name", disp);
                        String devId = reqResp.optString("device_id", "");
                        String fprint = reqResp.optString("fingerprint", "");
                        String mac = reqResp.optString("mac", "");
                        final boolean tr = reqResp.optBoolean("trusted", true);
                        pairingBusy = false;
                        main.post(() -> {
                            scanSummaryTv.setText("已自动直连 " + name + " ✓");
                            scanSummaryTv.setTextColor(cGreen);
                            toast("已自动直连 " + name + " ✓");
                            onPairSuccess(fh, fp, tok, name, tr, devId, fprint, mac);
                        });
                        return;
                    }
                }
                final String reqId = reqResp.optString("request_id", "");
                if (reqId == null || reqId.isEmpty()) {
                    throw new Exception("对方版本暂不支持免密审批，请改用 6 位配对码连接");
                }
                main.post(() -> {
                    scanSummaryTv.setText("已发送通知，请在电脑灵动岛点击「同意」…");
                    scanSummaryTv.setTextColor(cCyan);
                    toast("已向电脑发出免密连接通知，请点击「同意」");
                });
                for (int i = 0; i < 8; i++) {
                    JSONObject pr = AuraClient.pollPasswordlessPair(fh, fp, reqId, true);
                    String st = pr.optString("status", "");
                    if ("approved".equals(st)) {
                        String tok = pr.optString("token", "");
                        String name = pr.optString("device_name", disp);
                        String devId = pr.optString("device_id", "");
                        String fprint = pr.optString("fingerprint", "");
                        String mac = pr.optString("mac", "");
                        if (!tok.isEmpty()) {
                            final boolean tr = pr.optBoolean("trusted", true);
                            pairingBusy = false;
                            main.post(() -> {
                                scanSummaryTv.setText("已免密连接到 " + name + " ✓");
                                scanSummaryTv.setTextColor(cGreen);
                                toast("已免密连接 " + name + " ✓");
                                onPairSuccess(fh, fp, tok, name, tr, devId, fprint, mac);
                            });
                            return;
                        }
                    } else if ("rejected".equals(st)) {
                        pairingBusy = false;
                        main.post(() -> {
                            scanSummaryTv.setText("电脑端已拒绝连接请求");
                            scanSummaryTv.setTextColor(cAmber);
                        });
                        return;
                    }
                }
                pairingBusy = false;
                main.post(() -> {
                    scanSummaryTv.setText("等待电脑端同意超时，请重试");
                    scanSummaryTv.setTextColor(cAmber);
                });
            } catch (Throwable e) {
                pairingBusy = false;
                final boolean eperm = AuraClient.consumeEpermBlocked();
                final String diag = AuraClient.getLastSocketDiag();
                final String msg = e.getMessage() == null ? e.toString() : e.getMessage();
                main.post(() -> {
                    scanSummaryTv.setText("连接失败：" + msg);
                    scanSummaryTv.setTextColor(cRed);
                    if (eperm || msg.contains("EPERM")) showEpermDiag(diag.isEmpty() ? msg : diag);
                    toast("连接失败：" + msg);
                });
            }
        }, "aura-pwless-pair").start();
    }

    private void handleQrOrLinkText(String txt) {
        if (txt == null || txt.trim().isEmpty()) { toast("内容为空"); return; }
        try {
            Uri u = Uri.parse(txt.trim());
            String h = u.getHost();
            int p = u.getPort() > 0 ? u.getPort() : 45822;
            String tok = u.getQueryParameter("t");
            if (h != null && !h.isEmpty() && hostEt != null) hostEt.setText(h);
            if (portEt != null) portEt.setText(String.valueOf(p));
            if (h != null && !h.isEmpty() && tok != null && !tok.isEmpty()) {
                exchangePair(h, p, tok, "");
            } else if (h != null && !h.isEmpty()) {
                startPasswordlessPair(h, p, h);
            } else {
                toast("未识别到有效灵屿连接地址");
            }
        } catch (Throwable ignored) {
            toast("无法解析二维码/链接");
        }
    }

    private void pasteLinkAndConnect() {
        try {
            ClipboardManager cm = (ClipboardManager) getSystemService(CLIPBOARD_SERVICE);
            if (cm == null || !cm.hasPrimaryClip() || cm.getPrimaryClip() == null || cm.getPrimaryClip().getItemCount() == 0) {
                toast("剪贴板为空");
                return;
            }
            CharSequence cs = cm.getPrimaryClip().getItemAt(0).coerceToText(this);
            handleQrOrLinkText(cs == null ? "" : cs.toString());
        } catch (Throwable ignored) {
            toast("无法读取剪贴板");
        }
    }

    private void exchangePair(final String h, final int p, final String tok, final String pin) {
        hideEpermDiag();
        new Thread(() -> {
            try {
                JSONObject res = AuraClient.exchangeSession(h, p, tok, pin.isEmpty() ? null : pin, prefs.getDeviceName());
                final String finalTok = res.optString("session_token", tok);
                final String name = res.optString("device_name", "灵屿电脑");
                final String devId = res.optString("device_id", "");
                final String fprint = res.optString("fingerprint", "");
                final String mac = res.optString("mac", "");
                final boolean tr = res.optBoolean("trusted", false);
                main.post(() -> {
                    if (pinEt != null) pinEt.setText("");
                    toast("已连接到 " + name + " ✓");
                    onPairSuccess(h, p, finalTok, name, tr, devId, fprint, mac);
                });
            } catch (Throwable e) {
                final boolean eperm = AuraClient.consumeEpermBlocked();
                final String diag = AuraClient.getLastSocketDiag();
                final String em = e.getMessage() == null ? e.toString() : e.getMessage();
                main.post(() -> {
                    if (eperm || em.contains("EPERM")) showEpermDiag(diag.isEmpty() ? em : diag);
                    toast("连接失败：" + em);
                });
            }
        }, "aura-pair").start();
    }

    private void buildConnectTab(LinearLayout box) {
        pairedBannerCard = card();
        LinearLayout pairedRow = new LinearLayout(this);
        pairedRow.setOrientation(LinearLayout.HORIZONTAL);
        pairedRow.setGravity(Gravity.CENTER_VERTICAL);
        ImageView shIc = new ImageView(this);
        shIc.setImageResource(R.drawable.ic_shield);
        shIc.setColorFilter(cGreen);
        shIc.setBackground(round(cAccentSoft, 12));
        shIc.setPadding(dp(8), dp(8), dp(8), dp(8));
        pairedRow.addView(shIc, new LinearLayout.LayoutParams(dp(36), dp(36)));
        LinearLayout pairedMeta = new LinearLayout(this);
        pairedMeta.setOrientation(LinearLayout.VERTICAL);
        pairedMeta.setPadding(dp(10), 0, 0, 0);
        pairedTitleTv = label("已连接电脑", 15, cInk, true);
        pairedSubTv = label("", 11.5f, cDim, false);
        pairedMeta.addView(pairedTitleTv);
        pairedMeta.addView(space(2));
        pairedMeta.addView(pairedSubTv);
        pairedRow.addView(pairedMeta, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        pairedBannerCard.addView(pairedRow);
        connectTrustBtn = actionBtn("申请设为信任设备", cAccent, Color.WHITE);
        connectTrustBtn.setOnClickListener(v -> startTrustRequest());
        LinearLayout.LayoutParams ctlp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(42));
        ctlp.topMargin = dp(10);
        pairedBannerCard.addView(connectTrustBtn, ctlp);
        pairedBannerCard.setVisibility(View.GONE);
        box.addView(pairedBannerCard);
        box.addView(space(10));

        savedPcsCard = card();
        savedPcsCard.addView(label("已配对电脑", 14.5f, cInk, true));
        savedPcsBox = new LinearLayout(this);
        savedPcsBox.setOrientation(LinearLayout.VERTICAL);
        savedPcsCard.addView(savedPcsBox);
        savedPcsCard.setVisibility(View.GONE);
        box.addView(savedPcsCard);
        box.addView(space(10));

        LinearLayout scanCard = card();
        scanCard.addView(label("附近电脑发现与扫码", 15, cInk, true));
        scanCard.addView(space(5));
        scanSummaryTv = label("自动发现同一网络内的灵屿电脑", 12, cDim, false);
        scanCard.addView(scanSummaryTv);
        scanCard.addView(space(10));

        LinearLayout scanRow = new LinearLayout(this);
        Button scanBtn = actionBtn("扫描电脑", cAccent, Color.WHITE);
        scanBtn.setOnClickListener(v -> triggerLanScan());
        View qrBtn = iconActionBtn(R.drawable.ic_qr, "扫码直连", cCtrl, cInk, cAccentText);
        qrBtn.setOnClickListener(v -> startActivityForResult(new Intent(this, QrScanActivity.class), REQ_QR_SCAN));
        Button pasteBtn = actionBtn("粘贴", cCtrl, cInk);
        pasteBtn.setOnClickListener(v -> pasteLinkAndConnect());
        scanRow.addView(scanBtn, new LinearLayout.LayoutParams(0, dp(42), 1.15f));
        scanRow.addView(hspace(6));
        scanRow.addView(qrBtn, new LinearLayout.LayoutParams(0, dp(42), 1.05f));
        scanRow.addView(hspace(6));
        scanRow.addView(pasteBtn, new LinearLayout.LayoutParams(0, dp(42), 0.72f));
        scanCard.addView(scanRow);

        scanSkeletonBox = new LinearLayout(this);
        scanSkeletonBox.setOrientation(LinearLayout.VERTICAL);
        scanSkeletonBox.setVisibility(View.GONE);
        scanSkeletonBox.addView(space(10));
        scanSkeletonBox.addView(skeletonRow(38));
        scanSkeletonBox.addView(space(6));
        scanSkeletonBox.addView(skeletonRow(38));
        scanCard.addView(scanSkeletonBox);

        epermDiagBox = new LinearLayout(this);
        epermDiagBox.setOrientation(LinearLayout.VERTICAL);
        epermDiagBox.setBackground(roundStroke(cLogBg, 12, cAmber));
        epermDiagBox.setPadding(dp(12), dp(10), dp(12), dp(10));
        epermDiagBox.setVisibility(View.GONE);
        epermDiagTv = label("", 11.5f, cAmber, false);
        epermDiagBox.addView(epermDiagTv);
        epermDiagBox.addView(space(8));
        LinearLayout diagBtns = new LinearLayout(this);
        Button openAppPerm = actionBtn("检查联网权限", cAmber, Color.BLACK);
        openAppPerm.setOnClickListener(v -> {
            try {
                startActivity(new Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                        Uri.parse("package:" + getPackageName())));
            } catch (Throwable ignored) {}
        });
        repairNetBtn = actionBtn("Root/Shizuku 修复", cCtrl, cGreen);
        repairNetBtn.setOnClickListener(v -> new Thread(() -> {
            final String out = PrivilegeManager.repairNetworkPolicy(this);
            main.post(() -> toast(out != null ? out : "未检测到可用 Root / Shizuku 权限"));
        }, "aura-net-fix").start());
        diagBtns.addView(openAppPerm, new LinearLayout.LayoutParams(0, dp(40), 1f));
        diagBtns.addView(hspace(8));
        diagBtns.addView(repairNetBtn, new LinearLayout.LayoutParams(0, dp(40), 1f));
        epermDiagBox.addView(diagBtns);
        LinearLayout.LayoutParams diagLp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        diagLp.topMargin = dp(10);
        scanCard.addView(epermDiagBox, diagLp);

        peersListBox = new LinearLayout(this);
        peersListBox.setOrientation(LinearLayout.VERTICAL);
        scanCard.addView(peersListBox);
        box.addView(scanCard);
        box.addView(space(10));

        LinearLayout pairCard = card();
        pairCard.addView(label("手动连接", 15, cInk, true));
        pairCard.addView(space(8));
        LinearLayout ipRow = new LinearLayout(this);
        hostEt = edit(prefs.getHost(), "电脑局域网 IP", InputType.TYPE_CLASS_TEXT);
        portEt = edit(String.valueOf(prefs.getPort()), "端口", InputType.TYPE_CLASS_NUMBER);
        ipRow.addView(hostEt, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 2.2f));
        ipRow.addView(hspace(8));
        ipRow.addView(portEt, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 0.9f));
        pairCard.addView(ipRow);
        pairCard.addView(space(8));
        Button pwlessBtn = actionBtn("一键免密连接", cAccent, Color.WHITE);
        pwlessBtn.setOnClickListener(v -> startPasswordlessPair(hostEt.getText().toString().trim(), parseIntOr(portEt.getText().toString().trim(), 45822), hostEt.getText().toString().trim()));
        pairCard.addView(pwlessBtn, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(42)));
        pairCard.addView(space(8));
        LinearLayout pinRow = new LinearLayout(this);
        pinEt = edit("", "6 位配对码", InputType.TYPE_CLASS_NUMBER);
        Button pinBtn = actionBtn("配对码连接", cCtrl, cInk);
        pinBtn.setOnClickListener(v -> {
            String h = hostEt.getText().toString().trim();
            int p = parseIntOr(portEt.getText().toString().trim(), 45822);
            String pin = pinEt.getText().toString().trim();
            if (h.isEmpty() || pin.isEmpty()) { toast("请填写 IP 与 6 位配对码"); return; }
            exchangePair(h, p, "", pin);
        });
        pinRow.addView(pinEt, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1.6f));
        pinRow.addView(hspace(8));
        pinRow.addView(pinBtn, new LinearLayout.LayoutParams(0, dp(42), 1.0f));
        pairCard.addView(pinRow);
        box.addView(pairCard);
        box.addView(space(10));

        LinearLayout svcCard = card();
        svcCard.addView(label("后台保活与增强", 15, cInk, true));
        svcCard.addView(space(5));
        privStatusTv = label("Shizuku: 检测中 · Root(su): 按需探测", 12, cCyan, true);
        svcCard.addView(privStatusTv);
        svcCard.addView(space(8));

        LinearLayout privBtns = new LinearLayout(this);
        shizukuBtn = actionBtn("授权 Shizuku", cCtrl, cInk);
        shizukuBtn.setSingleLine(true);
        shizukuBtn.setEllipsize(TextUtils.TruncateAt.END);
        shizukuBtn.setOnClickListener(v -> {
            ShizukuClient.requestBinder(this);
            if (!ShizukuClient.isRunning()) {
                refreshPrivilegeAsync(true);
                toast("未检测到运行中的 Shizuku，已刷新 Root 状态");
                return;
            }
            if (ShizukuClient.hasPermission()) {
                ShizukuClient.bindUserService(this, null);
                refreshPrivilegeAsync(true);
                toast("Shizuku 已就绪并绑定 UserService ✓");
                return;
            }
            boolean ok = ShizukuClient.requestPermission(REQ_SHIZUKU_PERM);
            toast(ok ? "已弹出 Shizuku 授权请求" : "无法请求 Shizuku 权限");
        });
        Button boostBtn = actionBtn("一键保活与授权", cAccent, Color.WHITE);
        boostBtn.setSingleLine(true);
        boostBtn.setEllipsize(TextUtils.TruncateAt.END);
        boostBtn.setOnClickListener(v -> new Thread(() -> {
            final String msg = PrivilegeManager.applyKeepAlive(this);
            main.post(() -> {
                if (msg != null) {
                    toast(msg);
                    refreshPrivilegeAsync(false);
                } else {
                    requestBatteryOptimizationFallback();
                    try { startActivity(new Intent(Settings.ACTION_NOTIFICATION_LISTENER_SETTINGS)); } catch (Throwable ignored) {}
                    toast("无 Root/Shizuku，已打开系统保活与通知权限页");
                }
            });
        }, "aura-keepalive").start());
        privBtns.addView(shizukuBtn, new LinearLayout.LayoutParams(0, dp(40), 1f));
        privBtns.addView(hspace(8));
        privBtns.addView(boostBtn, new LinearLayout.LayoutParams(0, dp(40), 1.1f));
        svcCard.addView(privBtns);
        svcCard.addView(space(6));

        svcCard.addView(toggleRow("后台常驻互联服务", prefs.isServiceEnabled(), checked -> {
            prefs.setServiceEnabled(checked);
            if (checked) {
                if (!prefs.hasConnection()) toast("请先完成配对");
                else { try { AuraForegroundService.start(this); } catch (Throwable ignored) {} }
            } else {
                try { startService(new Intent(this, AuraForegroundService.class).setAction(AuraForegroundService.ACTION_STOP)); } catch (Throwable ignored) {}
            }
        }));
        shotSwitch = toggleRow("截屏自动同步剪贴板", prefs.isAutoPushScreenshots(), checked -> {
            if (checked && !hasMediaReadPerm()) {
                requestMediaReadPerm();
                shotSwitch.setChecked(false);
                return;
            }
            prefs.setAutoPushScreenshots(checked);
            notifyServiceSyncSettings();
            toast(checked ? "已开启截屏自动同步" : "已关闭截屏自动同步");
        });
        svcCard.addView(shotSwitch);
        svcCard.addView(toggleRow("摇一摇隔空击掌", prefs.isShakeHighFive(), checked -> {
            prefs.setShakeHighFive(checked);
            syncShakeSensor(true);
        }));
        svcCard.addView(toggleRow("端到端加密传输", prefs.isE2eeEnabled(), checked -> {
            prefs.setE2eeEnabled(checked);
            statusBadge.setText(formatStatusBadge(prefs.hasConnection(), false));
            refreshPairedBanner();
        }));
        if (Build.VERSION.SDK_INT >= 31) {
            svcCard.addView(toggleRow("跟随壁纸动态取色", prefs.isDynamicColor(), checked -> {
                prefs.setDynamicColor(checked);
                prefs.setLastTab(pager.getCurrentPage());
                recreate();
            }));
        }
        svcCard.addView(toggleRow("转发手机通知与验证码到电脑", prefs.isNotifEnabled(), checked -> prefs.setNotifEnabled(checked)));
        svcCard.addView(toggleRow("始终转发短信验证码", prefs.isAlwaysForwardOtp(), checked -> prefs.setAlwaysForwardOtp(checked)));
        notifAppsBtn = actionBtn("选择镜像通知应用（已选 " + prefs.getNotifAllowedPkgs().size() + " 个）", cCtrl, cInk);
        notifAppsBtn.setOnClickListener(v -> startActivity(new Intent(this, NotifAppsActivity.class)));
        LinearLayout.LayoutParams mnLp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(38));
        mnLp.topMargin = dp(4);
        mnLp.bottomMargin = dp(4);
        svcCard.addView(notifAppsBtn, mnLp);
        svcCard.addView(toggleRow("免打扰双向联动", prefs.isDndSyncEnabled(), checked -> prefs.setDndSyncEnabled(checked)));
        svcCard.addView(toggleRow("隐藏最近任务卡片", prefs.isHideFromRecents(), checked -> {
            prefs.setHideFromRecents(checked);
            applyExcludeFromRecents(checked);
        }));
        svcCard.addView(toggleRow("同步手机电量与温度", prefs.isBatterySync(), checked -> prefs.setBatterySync(checked)));
        svcCard.addView(space(6));
        normalKeepAliveTv = label(KeepAliveHelper.summaryLine(this), 11.5f, cDim, false);
        svcCard.addView(normalKeepAliveTv);
        svcCard.addView(space(6));
        Button kaGuideBtn = actionBtn("普通用户保活向导", cAccentSoft, cAccentText);
        kaGuideBtn.setOnClickListener(v -> showNormalKeepAliveDialog());
        svcCard.addView(kaGuideBtn, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(38)));
        box.addView(svcCard);
    }

    private boolean hasMediaReadPerm() {
        String perm = Build.VERSION.SDK_INT >= 33
                ? "android.permission.READ_MEDIA_IMAGES"
                : "android.permission.READ_EXTERNAL_STORAGE";
        return checkSelfPermission(perm) == PackageManager.PERMISSION_GRANTED;
    }

    private void requestMediaReadPerm() {
        String perm = Build.VERSION.SDK_INT >= 33
                ? "android.permission.READ_MEDIA_IMAGES"
                : "android.permission.READ_EXTERNAL_STORAGE";
        requestPermissions(new String[]{perm}, REQ_MEDIA_PERM);
    }

    @Override
    public void onRequestPermissionsResult(int requestCode, String[] permissions, int[] grantResults) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults);
        if (requestCode == REQ_MEDIA_PERM) {
            if (grantResults != null && grantResults.length > 0 && grantResults[0] == PackageManager.PERMISSION_GRANTED) {
                prefs.setAutoPushScreenshots(true);
                if (shotSwitch != null) shotSwitch.setChecked(true);
                notifyServiceSyncSettings();
                toast("已授权相册并开启截屏秒推 ✓");
            } else {
                toast("请授予「全部允许」照片权限，否则无法监听新截屏");
            }
        }
    }

    private void notifyServiceSyncSettings() {
        if (prefs.hasConnection() && prefs.isServiceEnabled()) {
            try {
                if (!AuraForegroundService.isRunning()) {
                    AuraForegroundService.start(this);
                } else {
                    startService(new Intent(this, AuraForegroundService.class).setAction(AuraForegroundService.ACTION_SYNC_SETTINGS));
                }
            } catch (Throwable ignored) {}
        }
    }

    private void requestBatteryOptimizationFallback() {
        try {
            PowerManager pm = (PowerManager) getSystemService(POWER_SERVICE);
            if (pm != null && pm.isIgnoringBatteryOptimizations(getPackageName())) return;
            startActivity(new Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.parse("package:" + getPackageName())));
        } catch (Throwable e) {
            try { startActivity(new Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS)); } catch (Throwable ignored) {}
        }
    }

    private LinearLayout buildEmptyStateCard(String titleTxt, String subTxt) {
        LinearLayout c = card();
        c.setGravity(Gravity.CENTER_HORIZONTAL);
        c.setPadding(dp(20), dp(26), dp(20), dp(24));
        ImageView ic = new ImageView(this);
        ic.setImageResource(R.drawable.ic_pc);
        ic.setColorFilter(cDim);
        c.addView(ic, new LinearLayout.LayoutParams(dp(40), dp(40)));
        c.addView(space(10));
        TextView t = label(titleTxt, 16f, cInk, true);
        t.setGravity(Gravity.CENTER);
        c.addView(t);
        c.addView(space(5));
        TextView sub = label(subTxt, 12.5f, cDim, false);
        sub.setGravity(Gravity.CENTER);
        c.addView(sub);
        c.addView(space(14));
        LinearLayout row = new LinearLayout(this);
        Button qrBtn = actionBtn("扫码直连", cAccent, Color.WHITE);
        qrBtn.setOnClickListener(v -> startActivityForResult(new Intent(this, QrScanActivity.class), REQ_QR_SCAN));
        Button goConn = actionBtn("去发现电脑", cCtrl, cInk);
        goConn.setOnClickListener(v -> pager.setCurrentPage(TAB_CONNECT, true));
        row.addView(qrBtn, new LinearLayout.LayoutParams(0, dp(42), 1f));
        row.addView(hspace(8));
        row.addView(goConn, new LinearLayout.LayoutParams(0, dp(42), 1f));
        c.addView(row, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        return c;
    }

    private void buildShareTab(LinearLayout box) {
        shareEmptyCard = buildEmptyStateCard("尚未连接灵屿电脑", "连接后即可加密互传文件、拍照直贴、推送网页与双向剪贴板");
        box.addView(shareEmptyCard);

        shareContentWrap = new LinearLayout(this);
        shareContentWrap.setOrientation(LinearLayout.VERTICAL);
        shareContentWrap.setLayoutTransition(makeSmoothTransition());
        box.addView(shareContentWrap);

        txCard = card();
        txTitleTv = label("正在传输…", 13.5f, cInk, true);
        txMetaTv = label("0% · 0 KB/s", 11.5f, cDim, false);
        txBar = new ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal);
        txBar.setMax(100);
        txBar.setProgressTintList(android.content.res.ColorStateList.valueOf(cAccent));
        txBar.setProgressBackgroundTintList(android.content.res.ColorStateList.valueOf(cTrack));
        txBar.setIndeterminateTintList(android.content.res.ColorStateList.valueOf(cAccent));
        Button cancelTxBtn = actionBtn("取消传输", cCtrl, cRed);
        cancelTxBtn.setOnClickListener(v -> {
            AuraForegroundService.cancelActiveDownload();
            if (activeUploadCancel != null) activeUploadCancel.set(true);
            toast("正在取消…");
        });
        txCard.addView(txTitleTv);
        txCard.addView(space(4));
        txCard.addView(txBar, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(8)));
        txCard.addView(space(4));
        LinearLayout txRow = new LinearLayout(this);
        txRow.setGravity(Gravity.CENTER_VERTICAL);
        txRow.addView(txMetaTv, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        txRow.addView(cancelTxBtn);
        txCard.addView(txRow);
        txCard.setVisibility(View.GONE);
        shareContentWrap.addView(txCard);
        shareContentWrap.addView(space(10));

        LinearLayout upCard = card();
        upCard.addView(label("文件直传与扫码直输", 15, cInk, true));
        upCard.addView(space(8));
        LinearLayout pickRow = new LinearLayout(this);
        View pickBtn = iconActionBtn(R.drawable.ic_share_file, "发文件", cAccent, Color.WHITE, Color.WHITE);
        pickBtn.setOnClickListener(v -> {
            Intent i = new Intent(Intent.ACTION_OPEN_DOCUMENT);
            i.addCategory(Intent.CATEGORY_OPENABLE);
            i.setType("*/*");
            i.putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true);
            startActivityForResult(i, REQ_PICK_FILES);
        });
        View camBtn = iconActionBtn(R.drawable.ic_camera, "拍照直贴", cCtrl, cInk, cCyan);
        camBtn.setOnClickListener(v -> launchCameraToClipboard());
        View scanTypeBtn = iconActionBtn(R.drawable.ic_qr, "扫码直输", cCtrl, cInk, cAccentText);
        scanTypeBtn.setOnClickListener(v -> launchScanToPcType());
        pickRow.addView(pickBtn, new LinearLayout.LayoutParams(0, dp(44), 1.08f));
        pickRow.addView(hspace(6));
        pickRow.addView(camBtn, new LinearLayout.LayoutParams(0, dp(44), 1.0f));
        pickRow.addView(hspace(6));
        pickRow.addView(scanTypeBtn, new LinearLayout.LayoutParams(0, dp(44), 1.0f));
        upCard.addView(pickRow);
        upCard.addView(space(6));
        Button imgClipBtn = actionBtn("从相册选图送到电脑剪贴板", cAccentSoft, cAccentText);
        imgClipBtn.setOnClickListener(v -> {
            Intent i = new Intent(Intent.ACTION_GET_CONTENT);
            i.setType("image/*");
            startActivityForResult(i, REQ_PICK_IMAGE);
        });
        upCard.addView(imgClipBtn, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(36)));
        upCard.addView(space(4));
        upCard.addView(toggleRow("免确认接收电脑文件", prefs.isAutoRecvFiles(), checked -> prefs.setAutoRecvFiles(checked)));
        shareContentWrap.addView(upCard);
        shareContentWrap.addView(space(10));

        LinearLayout clipCard = card();
        clipCard.addView(label("双向剪贴板与网页接力", 15, cInk, true));
        clipCard.addView(space(6));
        final EditText clipEt = edit("", "输入文字或 http(s):// 链接…", InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_MULTI_LINE);
        clipCard.addView(clipEt);
        clipCard.addView(space(8));
        LinearLayout row = new LinearLayout(this);
        Button sendClip = actionBtn("发文字", cAccent, Color.WHITE);
        sendClip.setOnClickListener(v -> {
            String t = clipEt.getText().toString();
            if (t.isEmpty()) return;
            AuraForegroundService.noteRemoteOrLocalClip(t);
            new Thread(() -> {
                boolean ok = AuraClient.postClipboardText(prefs, t);
                main.post(() -> {
                    toast(ok ? "已同步到电脑 ✓" : "发送失败");
                    if (ok) { clipEt.setText(""); refreshStateAsync(); }
                });
            }).start();
        });
        Button pushSys = actionBtn("推剪贴板", cCtrl, cInk);
        pushSys.setOnClickListener(v -> new Thread(() -> {
            if (PrivilegeManager.hasCachedPrivilege() && PrivilegeManager.pushClipboardViaPrivilege(prefs)) {
                main.post(() -> { toast("已通过 Root/Shizuku 推送 ✓"); refreshStateAsync(); });
                return;
            }
            main.post(() -> {
                String txt = readSystemClipboardText();
                if (!txt.isEmpty()) {
                    AuraForegroundService.noteRemoteOrLocalClip(txt);
                    new Thread(() -> {
                        boolean ok = AuraClient.postClipboardText(prefs, txt);
                        main.post(() -> toast(ok ? "已推送当前剪贴板 ✓" : "发送失败"));
                    }).start();
                } else toast("剪贴板为空");
            });
        }).start());
        Button openUrlBtn = actionBtn("电脑打开链接", cCtrl, cCyan);
        openUrlBtn.setOnClickListener(v -> {
            String cand = clipEt.getText().toString().trim();
            if (cand.isEmpty()) cand = readSystemClipboardText().trim();
            final String url = cand;
            if (!(url.startsWith("http://") || url.startsWith("https://"))) {
                toast("请先输入或复制 http(s):// 开头的网页链接");
                return;
            }
            new Thread(() -> {
                boolean ok = AuraClient.postOpenUrlOnPc(prefs, url);
                main.post(() -> toast(ok ? "已在电脑浏览器打开 ✓" : "打开失败，请检查连接"));
            }).start();
        });
        row.addView(sendClip, new LinearLayout.LayoutParams(0, dp(40), 0.9f));
        row.addView(hspace(6));
        row.addView(pushSys, new LinearLayout.LayoutParams(0, dp(40), 0.95f));
        row.addView(hspace(6));
        row.addView(openUrlBtn, new LinearLayout.LayoutParams(0, dp(40), 1.15f));
        clipCard.addView(row);
        clipCard.addView(space(4));
        clipCard.addView(toggleRow("双向剪贴板实时同步", prefs.isBidirectionalClip(), checked -> {
            prefs.setBidirectionalClip(checked);
            prefs.setAutoCopyClip(checked);
        }));
        shareContentWrap.addView(clipCard);
        shareContentWrap.addView(space(10));

        shareErrBox = new LinearLayout(this);
        shareErrBox.setOrientation(LinearLayout.HORIZONTAL);
        shareErrBox.setGravity(Gravity.CENTER_VERTICAL);
        shareErrBox.setBackground(roundStroke(cCard, 14, cRed));
        shareErrBox.setPadding(dp(12), dp(8), dp(10), dp(8));
        shareErrTv = label("", 12f, cRed, false);
        Button shareRetry = actionBtn("重试", cCtrl, cInk);
        shareRetry.setOnClickListener(v -> refreshStateAsync());
        shareErrBox.addView(shareErrTv, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        shareErrBox.addView(shareRetry);
        shareErrBox.setVisibility(View.GONE);
        shareContentWrap.addView(shareErrBox);
        shareContentWrap.addView(space(8));

        LinearLayout histCard = card();
        LinearLayout histHdr = new LinearLayout(this);
        histHdr.setOrientation(LinearLayout.HORIZONTAL);
        histHdr.setGravity(Gravity.CENTER_VERTICAL);
        histHdr.addView(label("电脑剪贴板", 15, cInk, true), new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        clipViewBtn = miniIconBtn(viewModeLabel(prefs.getClipViewMode()), cCtrl, cAccentText);
        clipViewBtn.setOnClickListener(v -> {
            int next = (prefs.getClipViewMode() + 1) % 3;
            prefs.setClipViewMode(next);
            clipViewBtn.setText(viewModeLabel(next));
            renderClipList(lastShareStateJson != null ? lastShareStateJson.optJSONArray("clipboard") : null);
        });
        histHdr.addView(clipViewBtn);
        histCard.addView(histHdr);
        clipHistBox = new LinearLayout(this);
        clipHistBox.setOrientation(LinearLayout.VERTICAL);
        clipHistBox.addView(space(6));
        clipHistBox.addView(label("暂无记录", 12, cDim, false));
        histCard.addView(clipHistBox);
        shareContentWrap.addView(histCard);
        shareContentWrap.addView(space(10));

        LinearLayout outCard = card();
        outCard.addView(label("电脑待接收队列", 15, cInk, true));
        outboxListBox = new LinearLayout(this);
        outboxListBox.setOrientation(LinearLayout.VERTICAL);
        outboxListBox.addView(space(6));
        outboxListBox.addView(label("拖文件到电脑「快传」将自动加密接收至此", 12, cDim, false));
        outCard.addView(outboxListBox);
        shareContentWrap.addView(outCard);
        shareContentWrap.addView(space(10));

        LinearLayout shelfCard = card();
        LinearLayout shelfHdr = new LinearLayout(this);
        shelfHdr.setOrientation(LinearLayout.HORIZONTAL);
        shelfHdr.setGravity(Gravity.CENTER_VERTICAL);
        shelfHdr.addView(label("电脑置物架", 15, cInk, true), new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        shelfViewBtn = miniIconBtn(viewModeLabel(prefs.getShelfViewMode()), cCtrl, cAccentText);
        shelfViewBtn.setOnClickListener(v -> {
            int next = (prefs.getShelfViewMode() + 1) % 3;
            prefs.setShelfViewMode(next);
            shelfViewBtn.setText(viewModeLabel(next));
            renderShelfList(lastShareStateJson != null ? lastShareStateJson.optJSONArray("shelf_files") : null);
        });
        shelfHdr.addView(shelfViewBtn);
        shelfCard.addView(shelfHdr);
        shelfListBox = new LinearLayout(this);
        shelfListBox.setOrientation(LinearLayout.VERTICAL);
        shelfListBox.addView(space(6));
        shelfListBox.addView(label("电脑端拖入置物架的文件可在此点击查看或保存", 12, cDim, false));
        shelfCard.addView(shelfListBox);
        shareContentWrap.addView(shelfCard);
        shareContentWrap.addView(space(10));

        LinearLayout recCard = card();
        LinearLayout recHdr = new LinearLayout(this);
        recHdr.setOrientation(LinearLayout.HORIZONTAL);
        recHdr.setGravity(Gravity.CENTER_VERTICAL);
        recHdr.addView(label("接收历史", 15, cInk, true));
        receivedCountBadge = label("0", 11f, cAccentText, true);
        receivedCountBadge.setBackground(round(cAccentSoft, 10));
        receivedCountBadge.setPadding(dp(8), dp(2), dp(8), dp(2));
        LinearLayout.LayoutParams rcbLp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        rcbLp.leftMargin = dp(8);
        recHdr.addView(receivedCountBadge, rcbLp);
        recHdr.addView(new View(this), new LinearLayout.LayoutParams(0, 1, 1f));
        receivedClearBtn = miniIconBtn("清空", cCtrl, cDim);
        receivedClearBtn.setVisibility(View.GONE);
        receivedClearBtn.setOnClickListener(v -> {
            prefs.clearReceivedFiles();
            lastReceivedSig = null;
            refreshReceivedFilesUi();
            toast("已清空接收历史");
        });
        recHdr.addView(receivedClearBtn);
        recCard.addView(recHdr);
        receivedListBox = new LinearLayout(this);
        receivedListBox.setOrientation(LinearLayout.VERTICAL);
        recCard.addView(receivedListBox);
        shareContentWrap.addView(recCard);
    }

    private String readSystemClipboardText() {
        try {
            ClipboardManager cm = (ClipboardManager) getSystemService(CLIPBOARD_SERVICE);
            if (cm != null && cm.hasPrimaryClip() && cm.getPrimaryClip() != null && cm.getPrimaryClip().getItemCount() > 0) {
                CharSequence cs = cm.getPrimaryClip().getItemAt(0).coerceToText(this);
                return cs == null ? "" : cs.toString();
            }
        } catch (Throwable ignored) {}
        return "";
    }

    /** BRAND NEW: Page 2 — Living Island Hub（岛仔互动 / 番茄专注 / 饮水打卡 / 电脑待办）。 */
    private void buildIslandTab(LinearLayout box) {
        islandEmptyCard = buildEmptyStateCard("灵岛等待连接电脑", "连接后可与电脑岛仔隔空互动、同步番茄钟、饮水打卡与待办清单");
        box.addView(islandEmptyCard);

        islandContentWrap = new LinearLayout(this);
        islandContentWrap.setOrientation(LinearLayout.VERTICAL);
        islandContentWrap.setLayoutTransition(makeSmoothTransition());
        box.addView(islandContentWrap);

        // 1) 掌上活体岛仔 2.0 互动舞台卡
        LinearLayout petCard = card();
        LinearLayout petHdr = new LinearLayout(this);
        petHdr.setGravity(Gravity.CENTER_VERTICAL);
        LinearLayout petTitleCol = new LinearLayout(this);
        petTitleCol.setOrientation(LinearLayout.VERTICAL);
        petTitleCol.addView(label("掌上活体岛仔", 16f, cInk, true));
        petStatsBadge = label("与电脑实时镜像 · 揉头拖曳皆有反馈", 11f, cDim, false);
        petTitleCol.addView(petStatsBadge);
        petHdr.addView(petTitleCol, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        petStateBadge = label("清醒", 11f, cCyan, true);
        petStateBadge.setBackground(roundStroke(cCtrl, 10, cCtrlStroke));
        petStateBadge.setPadding(dp(9), dp(4), dp(9), dp(4));
        petHdr.addView(petStateBadge);
        petCard.addView(petHdr);

        petOrb = new PetMoodOrbView(this, isDark);
        petOrb.setOnPetInteractListener(this::sendPetAction);
        petOrb.setOnAiBuddyTapListener(() -> pager.setCurrentPage(TAB_REMOTE, true));
        petCard.addView(petOrb, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(190)));

        TextView tipTv = label("揉揉头呼噜 · 拖着甩一甩 · 轻点/双击/长按 · 摇一摇击掌", 11f, cDim, false);
        tipTv.setGravity(Gravity.CENTER);
        petCard.addView(tipTv);
        petCard.addView(space(10));

        LinearLayout petBtns = new LinearLayout(this);
        String[] pL = new String[]{"摸头", "喂饼干", "比心", "击掌", "哄睡"};
        String[] pA = new String[]{"pat", "feed", "heart", "highfive", "sleep"};
        for (int i = 0; i < 5; i++) {
            final String act = pA[i];
            Button b = actionBtn(pL[i], i == 3 ? cAccent : cCtrl, i == 3 ? Color.WHITE : cInk);
            b.setTextSize(11.5f);
            b.setSingleLine(true);
            b.setPadding(dp(4), dp(6), dp(4), dp(6));
            b.setOnClickListener(v -> {
                v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
                petOrb.triggerBurst(act);
                sendPetAction(act);
                if ("sleep".equals(act)) main.postDelayed(this::refreshRemoteAsync, 350);
            });
            if (i == 4) petSleepBtn = b;
            petBtns.addView(b, new LinearLayout.LayoutParams(0, dp(38), 1f));
            if (i < 4) petBtns.addView(hspace(5));
        }
        petCard.addView(petBtns);
        petCard.addView(space(8));

        Button sayBtn = actionBtn("给桌面岛仔发气泡传话…", cAccentSoft, cAccentText);
        sayBtn.setOnClickListener(v -> openPetSayDialog());
        petCard.addView(sayBtn, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(38)));
        islandContentWrap.addView(petCard);
        islandContentWrap.addView(space(10));

        // 2) 专注番茄钟卡
        LinearLayout pomoCard = card();
        LinearLayout pomoHdr = new LinearLayout(this);
        pomoHdr.setGravity(Gravity.CENTER_VERTICAL);
        pomoHdr.addView(label("专注番茄钟", 15, cInk, true), new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        pomoPhaseTv = label("待机", 11.5f, cDim, true);
        pomoHdr.addView(pomoPhaseTv);
        pomoCard.addView(pomoHdr);
        pomoCard.addView(space(6));
        pomoTimeTv = label("25:00", 34f, cInk, true);
        pomoTimeTv.setFontFeatureSettings("tnum");
        pomoTimeTv.setGravity(Gravity.CENTER);
        pomoCard.addView(pomoTimeTv);
        pomoCard.addView(space(8));
        pomoBar = new MetricProgressView(this, cTrack);
        pomoCard.addView(pomoBar, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(6)));
        pomoCard.addView(space(10));
        LinearLayout pomoBtns = new LinearLayout(this);
        pomoToggleBtn = actionBtn("开始专注", cAccent, Color.WHITE);
        pomoToggleBtn.setOnClickListener(v -> sendPomoAction("toggle"));
        Button pomoReset = actionBtn("重置", cCtrl, cInk);
        pomoReset.setOnClickListener(v -> sendPomoAction("reset"));
        Button pomoSwitch = actionBtn("切阶段", cCtrl, cInk);
        pomoSwitch.setOnClickListener(v -> sendPomoAction("switch_phase"));
        pomoBtns.addView(pomoToggleBtn, new LinearLayout.LayoutParams(0, dp(40), 1.3f));
        pomoBtns.addView(hspace(6));
        pomoBtns.addView(pomoReset, new LinearLayout.LayoutParams(0, dp(40), 0.85f));
        pomoBtns.addView(hspace(6));
        pomoBtns.addView(pomoSwitch, new LinearLayout.LayoutParams(0, dp(40), 0.9f));
        pomoCard.addView(pomoBtns);
        islandContentWrap.addView(pomoCard);
        islandContentWrap.addView(space(10));

        // 3) 今日饮水打卡卡
        LinearLayout waterCard = card();
        LinearLayout waterHdr = new LinearLayout(this);
        waterHdr.setGravity(Gravity.CENTER_VERTICAL);
        waterHdr.addView(label("今日饮水打卡", 15, cInk, true), new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        waterValTv = label("0 / 2000 ml", 12.5f, cCyan, true);
        waterValTv.setFontFeatureSettings("tnum");
        waterHdr.addView(waterValTv);
        waterCard.addView(waterHdr);
        waterCard.addView(space(8));
        waterBar = new MetricProgressView(this, cTrack);
        waterCard.addView(waterBar, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(7)));
        waterCard.addView(space(10));
        LinearLayout wRow = new LinearLayout(this);
        Button w250 = actionBtn("💧 喝一杯 +250 ml", cCtrl, cCyan);
        w250.setOnClickListener(v -> sendWater(250));
        Button w500 = actionBtn("💧 喝一瓶 +500 ml", cCtrl, cInk);
        w500.setOnClickListener(v -> sendWater(500));
        wRow.addView(w250, new LinearLayout.LayoutParams(0, dp(40), 1f));
        wRow.addView(hspace(8));
        wRow.addView(w500, new LinearLayout.LayoutParams(0, dp(40), 1f));
        waterCard.addView(wRow);
        islandContentWrap.addView(waterCard);
        islandContentWrap.addView(space(10));

        // 4) 电脑待办清单同步卡
        LinearLayout todoCard = card();
        todoCard.addView(label("电脑待办清单", 15, cInk, true));
        todoCard.addView(space(8));
        LinearLayout addRow = new LinearLayout(this);
        final EditText todoEt = edit("", "添加新待办同步到电脑…", InputType.TYPE_CLASS_TEXT);
        todoEt.setSingleLine(true);
        Button addBtn = actionBtn("添加", cAccent, Color.WHITE);
        addBtn.setOnClickListener(v -> {
            final String txt = todoEt.getText().toString().trim();
            if (txt.isEmpty()) return;
            todoEt.setText("");
            new Thread(() -> {
                boolean ok = AuraClient.postTodoAdd(prefs, txt);
                main.post(() -> {
                    toast(ok ? "已添加到电脑待办 ✓" : "添加失败");
                    if (ok) main.postDelayed(this::refreshRemoteAsync, 350);
                });
            }).start();
        });
        addRow.addView(todoEt, new LinearLayout.LayoutParams(0, dp(40), 1f));
        addRow.addView(hspace(6));
        addRow.addView(addBtn, new LinearLayout.LayoutParams(dp(64), dp(40)));
        todoCard.addView(addRow);
        todoListBox = new LinearLayout(this);
        todoListBox.setOrientation(LinearLayout.VERTICAL);
        todoListBox.addView(space(6));
        todoListBox.addView(label("等待同步电脑待办…", 12, cDim, false));
        todoCard.addView(todoListBox);
        islandContentWrap.addView(todoCard);
    }

    private void sendPetAction(final String action) {
        new Thread(() -> AuraClient.postPetInteract(prefs, action), "aura-pet").start();
    }

    private void sendPomoAction(final String action) {
        new Thread(() -> {
            boolean ok = AuraClient.postPomo(prefs, action);
            if (ok) main.postDelayed(this::refreshRemoteAsync, 300);
        }, "aura-pomo").start();
    }

    private void sendWater(final int ml) {
        new Thread(() -> {
            boolean ok = AuraClient.postWater(prefs, ml);
            main.post(() -> {
                toast(ok ? ("已打卡喝水 +" + ml + " ml 💧") : "打卡失败");
                if (ok) main.postDelayed(this::refreshRemoteAsync, 300);
            });
        }, "aura-water").start();
    }

    private String petStateLabel(String s) {
        if (s == null) return "清醒";
        switch (s) {
            case "Happy": return "开心";
            case "Satisfied": return "满足";
            case "Music": return "听歌中";
            case "Focused": return "专注中";
            case "Sleeping": return "熟睡中";
            case "Dozing": return "打盹中";
            case "Curious": return "好奇";
            case "Worried": return "担心";
            case "Waking": return "醒来";
            default: return "清醒";
        }
    }

    private void launchCameraToClipboard() {
        try {
            Intent cap = new Intent(MediaStore.ACTION_IMAGE_CAPTURE);
            pendingCameraUri = null;
            if (Build.VERSION.SDK_INT >= 29) {
                ContentValues cv = new ContentValues();
                cv.put(MediaStore.Images.Media.DISPLAY_NAME, "AuraSnap_" + System.currentTimeMillis() + ".jpg");
                cv.put(MediaStore.Images.Media.MIME_TYPE, "image/jpeg");
                cv.put(MediaStore.Images.Media.RELATIVE_PATH, Environment.DIRECTORY_PICTURES + "/AuraIsle");
                pendingCameraUri = getContentResolver().insert(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, cv);
                if (pendingCameraUri != null) cap.putExtra(MediaStore.EXTRA_OUTPUT, pendingCameraUri);
            }
            startActivityForResult(cap, REQ_CAMERA_CAPTURE);
        } catch (Throwable e) {
            toast("无法打开相机：" + e.getMessage());
        }
    }

    private void refreshReceivedFilesUi() {
        if (receivedListBox == null) return;
        List<Prefs.ReceivedFile> files = prefs.getReceivedFiles();
        if (receivedCountBadge != null) {
            receivedCountBadge.setText(String.valueOf(files.size()));
            receivedCountBadge.setVisibility(files.isEmpty() ? View.GONE : View.VISIBLE);
        }
        if (receivedClearBtn != null) {
            receivedClearBtn.setVisibility(files.isEmpty() ? View.GONE : View.VISIBLE);
        }
        StringBuilder sb = new StringBuilder();
        for (Prefs.ReceivedFile f : files) sb.append(f.uri).append('|').append(f.name).append('|').append(f.timestamp).append(';');
        String sig = files.isEmpty() ? "EMPTY" : sb.toString();
        if (sig.equals(lastReceivedSig)) return;
        lastReceivedSig = sig;

        receivedListBox.removeAllViews();
        if (files.isEmpty()) {
            receivedListBox.addView(space(6));
            receivedListBox.addView(label("暂无接收记录", 12, cDim, false));
            return;
        }
        for (final Prefs.ReceivedFile f : files) {
            receivedListBox.addView(space(8));
            LinearLayout cardItem = new LinearLayout(this);
            cardItem.setOrientation(LinearLayout.VERTICAL);
            cardItem.setBackground(roundStroke(cCtrl, 14, cCtrlStroke));
            cardItem.setPadding(dp(11), dp(11), dp(11), dp(11));

            LinearLayout topRow = new LinearLayout(this);
            topRow.setOrientation(LinearLayout.HORIZONTAL);
            topRow.setGravity(Gravity.CENTER_VERTICAL);

            if (f.mime.startsWith("image/")) {
                final ImageView thumb = new ImageView(this);
                thumb.setScaleType(ImageView.ScaleType.CENTER_CROP);
                thumb.setBackground(round(cTrack, 10));
                thumb.setClipToOutline(true);
                thumb.setImageResource(R.drawable.ic_tab_share);
                thumb.setColorFilter(cDim);
                topRow.addView(thumb, new LinearLayout.LayoutParams(dp(44), dp(44)));
                new Thread(() -> {
                    try (InputStream is = getContentResolver().openInputStream(Uri.parse(f.uri))) {
                        if (is == null) return;
                        BitmapFactory.Options opts = new BitmapFactory.Options();
                        opts.inSampleSize = 4;
                        final Bitmap bmp = BitmapFactory.decodeStream(is, null, opts);
                        if (bmp != null) {
                            main.post(() -> {
                                thumb.clearColorFilter();
                                thumb.setImageBitmap(bmp);
                            });
                        }
                    } catch (Throwable ignored) {}
                }, "aura-thumb").start();
            } else {
                String ext = fileExtBadge(f.name);
                int badgeColor = fileExtColor(ext);
                FrameLayout badge = new FrameLayout(this);
                badge.setBackground(round(Color.argb(0x2A, Color.red(badgeColor), Color.green(badgeColor), Color.blue(badgeColor)), 10));
                TextView extTv = label(ext, 10.5f, badgeColor, true);
                extTv.setGravity(Gravity.CENTER);
                badge.addView(extTv, new FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
                topRow.addView(badge, new LinearLayout.LayoutParams(dp(44), dp(44)));
            }

            LinearLayout meta = new LinearLayout(this);
            meta.setOrientation(LinearLayout.VERTICAL);
            meta.setPadding(dp(10), 0, 0, 0);
            TextView nameTv = label(f.name, 13.5f, cInk, true);
            nameTv.setMaxLines(2);
            nameTv.setEllipsize(TextUtils.TruncateAt.MIDDLE);
            meta.addView(nameTv);
            meta.addView(space(3));
            String timeStr = fmtRelativeTime(f.timestamp);
            TextView subTv = label(timeStr.isEmpty() ? fmtSize(f.size) : (fmtSize(f.size) + " · " + timeStr), 11.5f, cDim, false);
            subTv.setSingleLine(true);
            meta.addView(subTv);
            topRow.addView(meta, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));

            final View.OnClickListener openAction = v -> {
                try {
                    Intent view = new Intent(Intent.ACTION_VIEW);
                    view.setDataAndType(Uri.parse(f.uri), f.mime);
                    view.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
                    startActivity(view);
                } catch (Throwable e) {
                    toast("无法打开该文件");
                }
            };
            topRow.setOnClickListener(openAction);
            cardItem.addView(topRow, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

            LinearLayout btnRow = new LinearLayout(this);
            btnRow.setOrientation(LinearLayout.HORIZONTAL);
            btnRow.setGravity(Gravity.CENTER_VERTICAL);
            Button openB = actionBtn("打开", cAccentSoft, cAccentText);
            openB.setTextSize(12f);
            openB.setPadding(0, 0, 0, 0);
            openB.setOnClickListener(openAction);
            Button shareB = actionBtn("分享", cCard, cInk);
            shareB.setTextSize(12f);
            shareB.setPadding(0, 0, 0, 0);
            shareB.setOnClickListener(v -> {
                try {
                    Intent sh = new Intent(Intent.ACTION_SEND);
                    sh.setType(f.mime);
                    sh.putExtra(Intent.EXTRA_STREAM, Uri.parse(f.uri));
                    sh.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
                    startActivity(Intent.createChooser(sh, "分享 " + f.name));
                } catch (Throwable ignored) {}
            });
            FrameLayout delWrap = new FrameLayout(this);
            delWrap.setBackground(round(cCard, 11));
            ImageView delIc = new ImageView(this);
            delIc.setImageResource(R.drawable.ic_trash);
            delIc.setColorFilter(cRed);
            delWrap.addView(delIc, new FrameLayout.LayoutParams(dp(16), dp(16), Gravity.CENTER));
            delWrap.setOnClickListener(v -> {
                try { getContentResolver().delete(Uri.parse(f.uri), null, null); } catch (Throwable ignored) {}
                prefs.removeReceivedFile(f.uri);
                lastReceivedSig = null;
                refreshReceivedFilesUi();
            });
            attachPressScale(delWrap);
            btnRow.addView(openB, new LinearLayout.LayoutParams(0, dp(34), 1f));
            btnRow.addView(hspace(6));
            btnRow.addView(shareB, new LinearLayout.LayoutParams(0, dp(34), 1f));
            btnRow.addView(hspace(6));
            btnRow.addView(delWrap, new LinearLayout.LayoutParams(dp(40), dp(34)));

            LinearLayout.LayoutParams btnRowLp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            btnRowLp.topMargin = dp(9);
            cardItem.addView(btnRow, btnRowLp);
            receivedListBox.addView(cardItem);
        }
    }

    private String fileExtBadge(String name) {
        if (name == null) return "FILE";
        int dot = name.lastIndexOf('.');
        if (dot < 0 || dot == name.length() - 1) return "FILE";
        String e = name.substring(dot + 1).toUpperCase(Locale.US);
        if (e.length() > 4) e = e.substring(0, 4);
        return e;
    }

    private int fileExtColor(String ext) {
        if ("PDF".equals(ext)) return cRed;
        if ("ZIP".equals(ext) || "RAR".equals(ext) || "7Z".equals(ext)) return cAmber;
        if ("MP4".equals(ext) || "MKV".equals(ext) || "MOV".equals(ext)) return Color.parseColor("#A78BFA");
        if ("APK".equals(ext)) return cGreen;
        if ("DOC".equals(ext) || "DOCX".equals(ext) || "TXT".equals(ext) || "MD".equals(ext)) return cCyan;
        return cAccentText;
    }

    private String fmtRelativeTime(long ts) {
        if (ts <= 0L) return "";
        long diffSec = Math.max(0L, (System.currentTimeMillis() - ts) / 1000L);
        if (diffSec < 60L) return "刚刚";
        if (diffSec < 3600L) return (diffSec / 60L) + " 分钟前";
        if (diffSec < 86400L) return (diffSec / 3600L) + " 小时前";
        return (diffSec / 86400L) + " 天前";
    }

    private Button miniIconBtn(String txt, int bg, int fg) {
        Button b = new Button(this);
        b.setAllCaps(false);
        b.setSingleLine(true);
        b.setText(txt);
        b.setTextSize(11f);
        b.setTextColor(fg);
        b.setBackground(round(bg, 9));
        b.setPadding(dp(8), dp(4), dp(8), dp(4));
        b.setMinimumWidth(0);
        b.setMinimumHeight(0);
        b.setMinWidth(0);
        b.setMinHeight(0);
        b.setIncludeFontPadding(false);
        b.setLayoutParams(new LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, dp(30)));
        return b;
    }

    private static String fmtSize(long bytes) {
        if (bytes <= 0) return "已保存";
        if (bytes < 1024) return bytes + " B";
        if (bytes < 1024 * 1024) return String.format(Locale.US, "%.1f KB", bytes / 1024.0);
        return String.format(Locale.US, "%.2f MB", bytes / (1024.0 * 1024.0));
    }

    private void updateTxProgressUi(boolean active, String dir, String name, long done, long total, long speedBps) {
        if (txCard == null) return;
        if (!active) {
            txCard.setVisibility(View.GONE);
            return;
        }
        txCard.setVisibility(View.VISIBLE);
        int pct = total > 0 ? (int) Math.min(100, (done * 100L) / total) : 0;
        txTitleTv.setText("正在" + dir + " · " + name);
        txBar.setIndeterminate(total <= 0);
        txBar.setProgress(pct);
        txMetaTv.setText(pct + "% · " + fmtRate(speedBps));
    }

    private View buildMetricTile(TextView valTv, TextView subTv, MetricProgressView bar, String labelTxt) {
        LinearLayout tile = new LinearLayout(this);
        tile.setOrientation(LinearLayout.VERTICAL);
        tile.setBackground(roundStroke(cCtrl, 14, cCtrlStroke));
        tile.setPadding(dp(12), dp(10), dp(12), dp(10));
        valTv.setFontFeatureSettings("tnum");
        tile.addView(label(labelTxt, 11f, cDim, true));
        tile.addView(space(3));
        tile.addView(valTv);
        tile.addView(space(5));
        tile.addView(bar, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(5)));
        tile.addView(space(4));
        tile.addView(subTv);
        return tile;
    }

    private View skeletonRow(int heightDp) {
        SkeletonView sv = new SkeletonView(this, isDark, 10);
        sv.setLayoutParams(new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(heightDp)));
        return sv;
    }

    private void openPetSayDialog() {
        LinearLayout box = new LinearLayout(this);
        box.setOrientation(LinearLayout.VERTICAL);
        box.setPadding(dp(18), dp(12), dp(18), dp(6));
        final EditText et = edit("", "想对电脑桌面上的岛仔说什么？", InputType.TYPE_CLASS_TEXT);
        et.setSingleLine(true);
        box.addView(et);
        box.addView(space(10));
        String[] presets = new String[]{"休息一下喝口水~", "马上回来", "代码跑完了吗？", "辛苦啦加油！"};
        LinearLayout r1 = new LinearLayout(this);
        LinearLayout r2 = new LinearLayout(this);
        for (int i = 0; i < presets.length; i++) {
            final String msg = presets[i];
            Button cb = actionBtn(msg, cCtrl, cInk);
            cb.setTextSize(11.5f);
            cb.setOnClickListener(v -> et.setText(msg));
            LinearLayout row = i < 2 ? r1 : r2;
            row.addView(cb, new LinearLayout.LayoutParams(0, dp(36), 1f));
            if (i % 2 == 0) row.addView(hspace(6));
        }
        box.addView(r1);
        box.addView(space(6));
        box.addView(r2);

        new AlertDialog.Builder(this, dialogTheme())
                .setTitle("给桌面岛仔传话")
                .setView(box)
                .setPositiveButton("发送", (d, w) -> {
                    final String txt = et.getText().toString().trim();
                    if (txt.isEmpty()) return;
                    if (petOrb != null) petOrb.triggerBurst("say");
                    new Thread(() -> {
                        boolean ok = AuraClient.postPetSay(prefs, txt);
                        main.post(() -> toast(ok ? "已送到电脑岛仔气泡 ✓" : "发送失败，请检查连接"));
                    }, "aura-pet-say").start();
                })
                .setNegativeButton("取消", null)
                .show();
    }

    private void launchScanToPcType() {
        Intent i = new Intent(this, QrScanActivity.class);
        i.putExtra(QrScanActivity.EXTRA_HINT, "扫描任意二维码/条码，直输电脑或打开网页");
        startActivityForResult(i, REQ_QR_TYPE_TO_PC);
    }

    private View buildMiniMetricTile(TextView valTv, TextView subTv, MetricProgressView bar, String labelTxt) {
        LinearLayout tile = new LinearLayout(this);
        tile.setOrientation(LinearLayout.VERTICAL);
        tile.setBackground(roundStroke(cCtrl, 12, cCtrlStroke));
        tile.setPadding(dp(8), dp(8), dp(8), dp(8));
        valTv.setFontFeatureSettings("tnum");
        valTv.setSingleLine(true);
        subTv.setSingleLine(true);
        subTv.setEllipsize(TextUtils.TruncateAt.END);
        tile.addView(label(labelTxt, 10f, cDim, true));
        tile.addView(space(2));
        tile.addView(valTv);
        tile.addView(space(4));
        tile.addView(bar, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(4)));
        tile.addView(space(3));
        tile.addView(subTv);
        return tile;
    }

    private void sendMouseClick(final String button) {
        new Thread(() -> {
            try {
                JSONObject j = new JSONObject();
                j.put("kind", "click");
                j.put("button", button);
                AuraClient.postRemoteInput(prefs, j);
            } catch (Throwable ignored) {}
        }, "aura-m-clk").start();
    }

    private void buildRemoteTab(LinearLayout box) {
        remoteEmptyCard = buildEmptyStateCard("尚未连接灵屿电脑", "连接后即可一屏总览、相对滑条调音调光、防误触鼠标与 AI 编队监控");
        box.addView(remoteEmptyCard);

        remoteContentWrap = new LinearLayout(this);
        remoteContentWrap.setOrientation(LinearLayout.VERTICAL);
        remoteContentWrap.setLayoutTransition(makeSmoothTransition());
        box.addView(remoteContentWrap);

        // Card 1: 电脑状态一屏紧凑总览 + 双快捷入口
        LinearLayout telCard = card();
        LinearLayout hdr = new LinearLayout(this);
        hdr.setOrientation(LinearLayout.HORIZONTAL);
        hdr.setGravity(Gravity.CENTER_VERTICAL);
        telTitleTv = label(prefs.getPcName(), 15.5f, cInk, true);
        hdr.addView(telTitleTv, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        pcTrustBadge = label(prefs.isTrusted() ? "已信任" : "访客", 11f, prefs.isTrusted() ? cGreen : cAmber, true);
        pcTrustBadge.setBackground(roundStroke(cCtrl, 10, cCtrlStroke));
        pcTrustBadge.setPadding(dp(8), dp(4), dp(8), dp(4));
        hdr.addView(pcTrustBadge);
        telCard.addView(hdr);

        pcErrBox = new LinearLayout(this);
        pcErrBox.setOrientation(LinearLayout.HORIZONTAL);
        pcErrBox.setGravity(Gravity.CENTER_VERTICAL);
        pcErrBox.setVisibility(View.GONE);
        pcErrorTv = label("", 11.5f, cAmber, false);
        wolOfflineBtn = miniIconBtn("⚡唤醒", cCtrl, cCyan);
        wolOfflineBtn.setOnClickListener(v -> triggerWol(prefs.getPcMac(), prefs.getHost(), prefs.getPcName()));
        Button retryBtn = miniIconBtn("重试", cCtrl, cInk);
        retryBtn.setOnClickListener(v -> refreshRemoteAsync());
        pcErrBox.addView(pcErrorTv, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        pcErrBox.addView(wolOfflineBtn);
        pcErrBox.addView(hspace(4));
        pcErrBox.addView(retryBtn);
        LinearLayout.LayoutParams errLp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        errLp.topMargin = dp(8);
        telCard.addView(pcErrBox, errLp);

        pcSkeletonBox = new LinearLayout(this);
        pcSkeletonBox.setOrientation(LinearLayout.VERTICAL);
        pcSkeletonBox.addView(space(10));
        pcSkeletonBox.addView(skeletonRow(156));
        telCard.addView(pcSkeletonBox);

        pcGridBox = new LinearLayout(this);
        pcGridBox.setOrientation(LinearLayout.VERTICAL);
        pcGridBox.setVisibility(View.GONE);
        pcGridBox.addView(space(10));
        pcGridBox.setOnClickListener(v -> showPerformanceDetailDialog());
        attachPressScale(pcGridBox);

        mCpuVal = label("—", 20f, cInk, true);
        mCpuSub = label("—", 11f, cDim, false);
        pCpu = new MetricProgressView(this, cTrack);
        mRamVal = label("—", 20f, cInk, true);
        mRamSub = label("内存", 11f, cDim, false);
        pRam = new MetricProgressView(this, cTrack);
        mGpuVal = label("—", 20f, cInk, true);
        mGpuSub = label("—", 11f, cDim, false);
        pGpu = new MetricProgressView(this, cTrack);
        mBatVal = label("—", 20f, cInk, true);
        mBatSub = label("供电", 11f, cDim, false);
        pBat = new MetricProgressView(this, cTrack);

        LinearLayout gridRow1 = new LinearLayout(this);
        gridRow1.addView(buildMetricTile(mCpuVal, mCpuSub, pCpu, "CPU"), new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        gridRow1.addView(hspace(8));
        gridRow1.addView(buildMetricTile(mRamVal, mRamSub, pRam, "内存"), new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        pcGridBox.addView(gridRow1);
        pcGridBox.addView(space(8));

        LinearLayout gridRow2 = new LinearLayout(this);
        gridRow2.addView(buildMetricTile(mGpuVal, mGpuSub, pGpu, "GPU"), new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        gridRow2.addView(hspace(8));
        gridRow2.addView(buildMetricTile(mBatVal, mBatSub, pBat, "电量"), new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        pcGridBox.addView(gridRow2);
        pcGridBox.addView(space(8));

        LinearLayout netRow = new LinearLayout(this);
        netRow.setGravity(Gravity.CENTER_VERTICAL);
        pcNetTv = label("网络  ↓ —  ·  ↑ —", 11.5f, cCyan, false);
        pcNetTv.setFontFeatureSettings("tnum");
        netRow.addView(pcNetTv, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        netRow.addView(label("点击查看详情 ›", 11f, cDim, false));
        pcGridBox.addView(netRow);
        telCard.addView(pcGridBox);

        telCard.addView(space(10));
        LinearLayout quickLaunch = new LinearLayout(this);
        View screenHero = iconActionBtn(R.drawable.ic_screenshot, "实景控屏", cAccentSoft, cAccentText, cAccentText);
        screenHero.setOnClickListener(v -> startActivity(new Intent(this, RemoteScreenActivity.class)));
        View airHero = iconActionBtn(R.drawable.ic_air_mouse, "全屏 / 飞鼠", cCtrl, cInk, cCyan);
        airHero.setOnClickListener(v -> startActivity(new Intent(this, FullscreenTouchpadActivity.class)));
        quickLaunch.addView(screenHero, new LinearLayout.LayoutParams(0, dp(40), 1f));
        quickLaunch.addView(hspace(8));
        quickLaunch.addView(airHero, new LinearLayout.LayoutParams(0, dp(40), 1f));
        telCard.addView(quickLaunch);

        trustBtn = actionBtn("申请设为信任设备", cAccent, Color.WHITE);
        trustBtn.setOnClickListener(v -> startTrustRequest());
        LinearLayout.LayoutParams tlp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(40));
        tlp.topMargin = dp(8);
        trustBtn.setVisibility(prefs.isTrusted() ? View.GONE : View.VISIBLE);
        telCard.addView(trustBtn, tlp);
        remoteContentWrap.addView(telCard);
        remoteContentWrap.addView(space(10));

        // Card 2: AI 编队与审批（位于媒体控制上方）
        LinearLayout askCard = card();
        LinearLayout aiHdr = new LinearLayout(this);
        aiHdr.setGravity(Gravity.CENTER_VERTICAL);
        aiHdr.addView(label("AI 编队与审批", 15, cInk, true), new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        aiHeaderBadge = label("空闲", 11f, cDim, true);
        aiHeaderBadge.setBackground(roundStroke(cCtrl, 10, cCtrlStroke));
        aiHeaderBadge.setPadding(dp(8), dp(3), dp(8), dp(3));
        aiHdr.addView(aiHeaderBadge);
        askCard.addView(aiHdr);

        aiConflictBox = new LinearLayout(this);
        aiConflictBox.setBackground(roundStroke(Color.argb(40, 239, 68, 68), 10, cRed));
        aiConflictBox.setPadding(dp(10), dp(7), dp(10), dp(7));
        aiConflictBox.setVisibility(View.GONE);
        aiConflictTv = label("", 11.5f, cRed, true);
        aiConflictBox.addView(aiConflictTv);
        LinearLayout.LayoutParams cfLp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        cfLp.topMargin = dp(8);
        askCard.addView(aiConflictBox, cfLp);

        aiFleetBox = new LinearLayout(this);
        aiFleetBox.setOrientation(LinearLayout.VERTICAL);
        askCard.addView(aiFleetBox);

        askListBox = new LinearLayout(this);
        askListBox.setOrientation(LinearLayout.VERTICAL);
        askCard.addView(askListBox);
        remoteContentWrap.addView(askCard);
        remoteContentWrap.addView(space(10));

        // Card 3: 媒体与显示控制
        LinearLayout mediaCard = card();
        mediaCard.addView(label("媒体与显示", 15, cInk, true));
        mediaCard.addView(space(9));

        LinearLayout nowRow = new LinearLayout(this);
        nowRow.setOrientation(LinearLayout.HORIZONTAL);
        nowRow.setGravity(Gravity.CENTER_VERTICAL);
        mediaCoverWrap = new FrameLayout(this);
        mediaCoverWrap.setBackground(roundStroke(cCtrl, 13, cCtrlStroke));
        mediaCoverIv = new ImageView(this);
        mediaCoverIv.setScaleType(ImageView.ScaleType.CENTER_CROP);
        mediaCoverIv.setImageResource(R.drawable.ic_tab_island);
        mediaCoverIv.setColorFilter(cDim);
        mediaCoverIv.setPadding(dp(11), dp(11), dp(11), dp(11));
        mediaCoverWrap.addView(mediaCoverIv, new FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        mediaCoverWrap.setClipToOutline(true);
        nowRow.addView(mediaCoverWrap, new LinearLayout.LayoutParams(dp(52), dp(52)));

        LinearLayout trackMeta = new LinearLayout(this);
        trackMeta.setOrientation(LinearLayout.VERTICAL);
        trackMeta.setPadding(dp(12), 0, 0, 0);
        mediaTrackTv = label("当前无播放媒体", 13.5f, cDim, true);
        mediaTrackTv.setSingleLine(true);
        mediaTrackTv.setEllipsize(TextUtils.TruncateAt.END);
        mediaArtistTv = label("打开音乐播放器后自动同步", 11.5f, cDim, false);
        mediaArtistTv.setSingleLine(true);
        mediaArtistTv.setEllipsize(TextUtils.TruncateAt.END);
        mediaLyricTv = label("", 11.5f, cAccentText, false);
        mediaLyricTv.setSingleLine(true);
        mediaLyricTv.setEllipsize(TextUtils.TruncateAt.END);
        mediaLyricTv.setVisibility(View.GONE);
        trackMeta.addView(mediaTrackTv);
        trackMeta.addView(space(2));
        trackMeta.addView(mediaArtistTv);
        trackMeta.addView(space(2));
        trackMeta.addView(mediaLyricTv);
        nowRow.addView(trackMeta, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        mediaCard.addView(nowRow);
        mediaCard.addView(space(10));

        LinearLayout transport = new LinearLayout(this);
        transport.setOrientation(LinearLayout.HORIZONTAL);
        transport.setGravity(Gravity.CENTER);
        View prevB = circleIconBtn(R.drawable.ic_prev, 42, cCtrl, cInk);
        prevB.setOnClickListener(v -> sendMedia("prev"));
        FrameLayout ppB = new FrameLayout(this);
        ppB.setBackground(round(cAccent, 25));
        playPauseIconIv = new ImageView(this);
        playPauseIconIv.setImageResource(R.drawable.ic_play);
        playPauseIconIv.setColorFilter(Color.WHITE);
        ppB.addView(playPauseIconIv, new FrameLayout.LayoutParams(dp(22), dp(22), Gravity.CENTER));
        ppB.setOnClickListener(v -> {
            v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
            sendMedia("play_pause");
        });
        attachPressScale(ppB);
        View nextB = circleIconBtn(R.drawable.ic_next, 42, cCtrl, cInk);
        nextB.setOnClickListener(v -> sendMedia("next"));
        transport.addView(prevB);
        transport.addView(hspace(22));
        transport.addView(ppB, new LinearLayout.LayoutParams(dp(50), dp(50)));
        transport.addView(hspace(22));
        transport.addView(nextB);
        mediaCard.addView(transport);
        mediaCard.addView(space(10));

        volSlider = new RelativeCapsuleSliderView(this);
        volSlider.configureColors(cAccent, cCtrl, cCtrlStroke, cInk, cDim);
        volSlider.setTitle("音量");
        volSlider.setIconResource(R.drawable.ic_volume, cInk);
        volSlider.setValue(50);
        volSlider.setOnIconClickListener(() -> sendMedia("mute"));
        volSlider.setOnSlideListener(new RelativeCapsuleSliderView.OnSlideListener() {
            @Override
            public void onChange(int val, boolean fromUser) {
                if (!fromUser) return;
                long now = System.currentTimeMillis();
                if (now - lastVolSendAt >= 90L) {
                    lastVolSendAt = now;
                    final int p = val;
                    new Thread(() -> AuraClient.postVolume(prefs, p), "aura-vol").start();
                } else {
                    if (pendingVolRunnable != null) main.removeCallbacks(pendingVolRunnable);
                    final int p = val;
                    pendingVolRunnable = () -> new Thread(() -> AuraClient.postVolume(prefs, p), "aura-vol-d").start();
                    main.postDelayed(pendingVolRunnable, 95L);
                }
            }

            @Override
            public void onCommit(int val) {
                if (pendingVolRunnable != null) main.removeCallbacks(pendingVolRunnable);
                final int p = val;
                new Thread(() -> AuraClient.postVolume(prefs, p), "aura-vol-end").start();
            }
        });
        mediaCard.addView(volSlider, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(42)));

        brightSlider = new RelativeCapsuleSliderView(this);
        brightSlider.configureColors(cAmber, cCtrl, cCtrlStroke, cInk, cDim);
        brightSlider.setTitle("屏幕亮度");
        brightSlider.setValue(70);
        brightSlider.setVisibility(View.GONE);
        brightSlider.setOnSlideListener(new RelativeCapsuleSliderView.OnSlideListener() {
            @Override
            public void onChange(int val, boolean fromUser) {
                if (!fromUser) return;
                long now = System.currentTimeMillis();
                if (now - lastBrightSendAt >= 120L) {
                    lastBrightSendAt = now;
                    final int p = val;
                    new Thread(() -> AuraClient.postBrightness(prefs, p), "aura-brt").start();
                } else {
                    if (pendingBrightRunnable != null) main.removeCallbacks(pendingBrightRunnable);
                    final int p = val;
                    pendingBrightRunnable = () -> new Thread(() -> AuraClient.postBrightness(prefs, p), "aura-brt-d").start();
                    main.postDelayed(pendingBrightRunnable, 130L);
                }
            }

            @Override
            public void onCommit(int val) {
                if (pendingBrightRunnable != null) main.removeCallbacks(pendingBrightRunnable);
                final int p = val;
                new Thread(() -> AuraClient.postBrightness(prefs, p), "aura-brt-end").start();
            }
        });
        LinearLayout.LayoutParams brLp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(42));
        brLp.topMargin = dp(8);
        mediaCard.addView(brightSlider, brLp);
        remoteContentWrap.addView(mediaCard);
        remoteContentWrap.addView(space(10));

        // Card 4: 无线鼠标（默认收起，顶部开关 + DPI 切换）
        LinearLayout tpCard = card();
        tpCard.setLayoutTransition(makeSmoothTransition());
        LinearLayout tpHdr = new LinearLayout(this);
        tpHdr.setGravity(Gravity.CENTER_VERTICAL);
        tpHdr.addView(label("无线鼠标", 15, cInk, true), new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        final float[] dpiSteps = new float[]{0.6f, 0.95f, 1.35f, 1.8f};
        final Button dpiBtn = miniIconBtn(formatDpiLabel(prefs.getTouchpadSensitivity()), cCtrl, cCyan);
        dpiBtn.setOnClickListener(v -> {
            float cur = prefs.getTouchpadSensitivity();
            int nextIdx = 0;
            for (int i = 0; i < dpiSteps.length; i++) {
                if (Math.abs(cur - dpiSteps[i]) < 0.15f) { nextIdx = (i + 1) % dpiSteps.length; break; }
            }
            float next = dpiSteps[nextIdx];
            prefs.setTouchpadSensitivity(next);
            if (touchpadView != null) touchpadView.setSensitivity(next);
            dpiBtn.setText(formatDpiLabel(next));
        });
        tpHdr.addView(dpiBtn);
        tpHdr.addView(hspace(8));
        inlineTouchpadSwitch = new Switch(this);
        inlineTouchpadSwitch.setChecked(prefs.isInlineTouchpadExpanded());
        styleSwitch(inlineTouchpadSwitch);
        inlineTouchpadSwitch.setOnCheckedChangeListener((b, checked) -> {
            prefs.setInlineTouchpadExpanded(checked);
            if (inlineTouchpadBody != null) {
                inlineTouchpadBody.setVisibility(checked ? View.VISIBLE : View.GONE);
            }
        });
        tpHdr.addView(inlineTouchpadSwitch);
        tpCard.addView(tpHdr);

        inlineTouchpadBody = new LinearLayout(this);
        inlineTouchpadBody.setOrientation(LinearLayout.VERTICAL);
        inlineTouchpadBody.setVisibility(prefs.isInlineTouchpadExpanded() ? View.VISIBLE : View.GONE);
        inlineTouchpadBody.addView(space(8));

        touchpadView = new TouchpadView(this, isDark);
        touchpadView.setSensitivity(prefs.getTouchpadSensitivity());
        touchpadView.setNaturalScroll(prefs.isNaturalScroll());
        touchpadView.setInputSink(TouchpadView.bindToClient(prefs));
        inlineTouchpadBody.addView(touchpadView, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(156)));
        inlineTouchpadBody.addView(space(7));

        LinearLayout mouseBar = new LinearLayout(this);
        Button mLeft = actionBtn("左键", cCtrl, cInk);
        mLeft.setTextSize(12f);
        mLeft.setPadding(0, 0, 0, 0);
        mLeft.setOnClickListener(v -> { v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK); sendMouseClick("left"); });
        Button mDbl = actionBtn("双击", cCtrl, cAccentText);
        mDbl.setTextSize(12f);
        mDbl.setPadding(0, 0, 0, 0);
        mDbl.setOnClickListener(v -> { v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK); sendMouseClick("double"); });
        Button mRight = actionBtn("右键", cCtrl, cInk);
        mRight.setTextSize(12f);
        mRight.setPadding(0, 0, 0, 0);
        mRight.setOnClickListener(v -> { v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK); sendMouseClick("right"); });
        mouseBar.addView(mLeft, new LinearLayout.LayoutParams(0, dp(36), 1.3f));
        mouseBar.addView(hspace(6));
        mouseBar.addView(mDbl, new LinearLayout.LayoutParams(0, dp(36), 0.9f));
        mouseBar.addView(hspace(6));
        mouseBar.addView(mRight, new LinearLayout.LayoutParams(0, dp(36), 1.1f));
        inlineTouchpadBody.addView(mouseBar);
        inlineTouchpadBody.addView(space(9));

        macroPresetRow = new LinearLayout(this);
        macroPresetRow.setOrientation(LinearLayout.HORIZONTAL);
        macroPresetRow.setBackground(round(cLogBg, 11));
        macroPresetRow.setPadding(dp(3), dp(3), dp(3), dp(3));
        inlineTouchpadBody.addView(macroPresetRow);
        inlineTouchpadBody.addView(space(6));

        macroKeysRow = new LinearLayout(this);
        macroKeysRow.setOrientation(LinearLayout.HORIZONTAL);
        inlineTouchpadBody.addView(macroKeysRow);
        renderMacroDeck(prefs.getMacroPreset());
        inlineTouchpadBody.addView(space(8));

        LinearLayout typeRow = new LinearLayout(this);
        typeRow.setGravity(Gravity.CENTER_VERTICAL);
        final EditText airEt = edit("", "输入文字或语音…", InputType.TYPE_CLASS_TEXT);
        airEt.setSingleLine(true);
        View scanBtnTp = circleIconBtn(R.drawable.ic_qr, 40, cCtrl, cAccentText);
        scanBtnTp.setOnClickListener(v -> launchScanToPcType());
        Button sendTxt = actionBtn("发送", cAccent, Color.WHITE);
        sendTxt.setOnClickListener(v -> {
            final String t = airEt.getText().toString();
            if (t.isEmpty()) return;
            airEt.setText("");
            new Thread(() -> {
                try {
                    JSONObject j = new JSONObject();
                    j.put("kind", "text");
                    j.put("text", t);
                    AuraClient.postRemoteInput(prefs, j);
                } catch (Throwable ignored) {}
            }).start();
        });
        Button enterBtn = actionBtn("↵", cCtrl, cInk);
        enterBtn.setPadding(0, 0, 0, 0);
        enterBtn.setOnClickListener(v -> sendRemoteKey("enter"));
        Button bsBtn = actionBtn("⌫", cCtrl, cInk);
        bsBtn.setPadding(0, 0, 0, 0);
        bsBtn.setOnClickListener(v -> sendRemoteKey("backspace"));
        typeRow.addView(airEt, new LinearLayout.LayoutParams(0, dp(40), 1f));
        typeRow.addView(hspace(5));
        typeRow.addView(scanBtnTp);
        typeRow.addView(hspace(5));
        typeRow.addView(sendTxt, new LinearLayout.LayoutParams(dp(56), dp(40)));
        typeRow.addView(hspace(4));
        typeRow.addView(enterBtn, new LinearLayout.LayoutParams(dp(36), dp(40)));
        typeRow.addView(hspace(4));
        typeRow.addView(bsBtn, new LinearLayout.LayoutParams(dp(36), dp(40)));
        inlineTouchpadBody.addView(typeRow);
        tpCard.addView(inlineTouchpadBody);
        remoteContentWrap.addView(tpCard);
        remoteContentWrap.addView(space(10));

        // Card 5: 电源控制（两行：熄屏/锁屏/静音锁屏 + 休眠/关机）
        LinearLayout pwrCard = card();
        pwrCard.addView(label("电源控制", 15, cInk, true));
        pwrCard.addView(space(10));
        LinearLayout pwrRow1 = new LinearLayout(this);
        View bOff = iconTileBtn(R.drawable.ic_screen_off, "熄屏", cCtrl, cInk, cCyan);
        bOff.setOnClickListener(v -> sendPower("screen_off"));
        View bLock = iconTileBtn(R.drawable.ic_lock, "锁屏", cCtrl, cInk, cAmber);
        bLock.setOnClickListener(v -> sendPower("lock"));
        View bBoss = iconTileBtn(R.drawable.ic_mute, "静音锁屏", cCtrl, cInk, cRed);
        bBoss.setOnClickListener(v -> {
            v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
            sendPower("mute_and_lock");
        });
        pwrRow1.addView(bOff, new LinearLayout.LayoutParams(0, dp(64), 1f));
        pwrRow1.addView(hspace(8));
        pwrRow1.addView(bLock, new LinearLayout.LayoutParams(0, dp(64), 1f));
        pwrRow1.addView(hspace(8));
        pwrRow1.addView(bBoss, new LinearLayout.LayoutParams(0, dp(64), 1f));
        pwrCard.addView(pwrRow1);
        pwrCard.addView(space(8));
        LinearLayout pwrRow2 = new LinearLayout(this);
        View bSleep = iconTileBtn(R.drawable.ic_sleep, "休眠", cCtrl, cInk, cDim);
        bSleep.setOnClickListener(v -> sendPower("sleep"));
        View bShutdown = iconTileBtn(R.drawable.ic_power_off, "关机", cCtrl, cRed, cRed);
        bShutdown.setOnClickListener(v -> {
            v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
            new AlertDialog.Builder(this, dialogTheme())
                    .setTitle("确认远程关机？")
                    .setMessage("将在 3 秒后关闭电脑 " + prefs.getPcName() + "，请确保未保存的文档已保存。")
                    .setPositiveButton("确认关机", (d, w) -> sendPower("shutdown"))
                    .setNegativeButton("取消", null)
                    .show();
        });
        pwrRow2.addView(bSleep, new LinearLayout.LayoutParams(0, dp(64), 1f));
        pwrRow2.addView(hspace(8));
        pwrRow2.addView(bShutdown, new LinearLayout.LayoutParams(0, dp(64), 1f));
        pwrCard.addView(pwrRow2);
        remoteContentWrap.addView(pwrCard);
    }

    private void renderMacroDeck(int preset) {
        if (macroPresetRow == null || macroKeysRow == null) return;
        macroPresetRow.removeAllViews();
        String[] pNames = new String[]{"效率", "窗口", "演示"};
        for (int i = 0; i < 3; i++) {
            final int idx = i;
            boolean sel = i == preset;
            TextView tv = label(pNames[i], 11.5f, sel ? cInk : cDim, sel);
            tv.setGravity(Gravity.CENTER);
            if (sel) tv.setBackground(roundStroke(cCtrl, 8, cCtrlStroke));
            tv.setPadding(dp(8), dp(6), dp(8), dp(6));
            tv.setOnClickListener(v -> {
                v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
                prefs.setMacroPreset(idx);
                renderMacroDeck(idx);
            });
            macroPresetRow.addView(tv, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        }

        macroKeysRow.removeAllViews();
        String[] labels;
        String[] codes;
        if (preset == 1) {
            labels = new String[]{"任务管理", "显桌面", "截屏", "Alt+Tab", "关标签"};
            codes = new String[]{"task_mgr", "show_desktop", "screenshot", "alt_tab", "close_tab"};
        } else if (preset == 2) {
            labels = new String[]{"上一页", "F5 放映", "Esc", "下一页", "Emoji"};
            codes = new String[]{"page_up", "f5", "esc", "page_down", "emoji"};
        } else {
            labels = new String[]{"复制", "粘贴", "撤销", "保存", "查找"};
            codes = new String[]{"copy", "paste", "undo", "save", "find"};
        }
        for (int i = 0; i < labels.length; i++) {
            final String code = codes[i];
            boolean highlight = (preset == 2 && i == 1);
            Button mb = actionBtn(labels[i], highlight ? cAccentSoft : cCtrl, highlight ? cAccentText : cInk);
            mb.setTextSize(11f);
            mb.setSingleLine(true);
            mb.setPadding(dp(2), dp(4), dp(2), dp(4));
            mb.setOnClickListener(v -> {
                v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
                sendRemoteKey(code);
            });
            macroKeysRow.addView(mb, new LinearLayout.LayoutParams(0, dp(36), 1f));
            if (i < labels.length - 1) macroKeysRow.addView(hspace(5));
        }
    }

    private void openRemoteScreenshotDialog() {
        toast("正在抓取电脑屏幕快照…");
        new Thread(() -> {
            try {
                final Bitmap bmp = AuraClient.fetchRemoteScreenshot(prefs, 1280);
                main.post(() -> {
                    ImageView iv = new ImageView(this);
                    iv.setImageBitmap(bmp);
                    iv.setAdjustViewBounds(true);
                    iv.setScaleType(ImageView.ScaleType.FIT_CENTER);
                    new AlertDialog.Builder(this, dialogTheme())
                            .setTitle("电脑屏幕快照")
                            .setView(iv)
                            .setPositiveButton("存相册", (d, w) -> new Thread(() -> {
                                ByteArrayOutputStream bos = new ByteArrayOutputStream();
                                bmp.compress(Bitmap.CompressFormat.JPEG, 92, bos);
                                Uri u = AuraClient.saveImageBytesToGallery(this, bos.toByteArray(), "AuraPC_" + System.currentTimeMillis() + ".jpg", "image/jpeg");
                                main.post(() -> toast(u != null ? "已保存到相册 Pictures/AuraIsle ✓" : "保存失败"));
                            }).start())
                            .setNeutralButton("刷新", (d, w) -> openRemoteScreenshotDialog())
                            .setNegativeButton("关闭", null)
                            .show();
                });
            } catch (Throwable e) {
                final String msg = e.getMessage() == null ? e.toString() : e.getMessage();
                main.post(() -> toast(msg));
            }
        }, "aura-shot-view").start();
    }

    private void sendRemoteKey(final String code) {
        new Thread(() -> {
            try {
                JSONObject j = new JSONObject();
                j.put("kind", "key");
                j.put("code", code);
                AuraClient.postRemoteInput(prefs, j);
            } catch (Throwable ignored) {}
        }).start();
    }

    private void refreshPrivilegeAsync(boolean allowSuExec) {
        new Thread(() -> {
            try {
                if (allowSuExec) PrivilegeManager.probeRootSuNow();
                final PrivilegeManager.Status ps = PrivilegeManager.probe(this, allowSuExec);
                main.post(() -> applyPrivilegeUi(ps));
            } catch (Throwable ignored) {}
        }, "aura-priv-poll").start();
    }

    private void applyPrivilegeUi(PrivilegeManager.Status ps) {
        if (privStatusTv == null || shizukuBtn == null) return;
        String shTxt = !ps.shizukuInstalled ? "Shizuku: 未装"
                : !ps.shizukuRunning ? "Shizuku: 未启"
                : ShizukuClient.isClipEventActive() ? ("Shizuku UserService: 事件同步(" + ps.shizukuUid + ")")
                : ps.shizukuPermitted ? ("Shizuku: 已授(" + ps.shizukuUid + ")") : "Shizuku: 待授";
        String suTxt = ps.rootSuAvailable ? "Root(su): 可用" : "Root(su): 未授/点击检测";
        privStatusTv.setText(shTxt + "  ·  " + suTxt);
        privStatusTv.setTextColor(ps.hasAnyPrivilege() ? cGreen : cDim);
        shizukuBtn.setText(ps.shizukuPermitted ? (ShizukuClient.isUserServiceBound() ? "Shizuku 已绑定 ✓" : "绑定服务")
                : ps.shizukuRunning ? "授权 Shizuku" : "检测权限");
        shizukuBtn.setTextColor(ps.shizukuPermitted ? cGreen : cInk);
    }

    private void sendMedia(String act) {
        new Thread(() -> {
            boolean ok = AuraClient.postMedia(prefs, act);
            main.post(() -> toast(ok ? "指令已发送" : "失败，请检查连接"));
        }).start();
    }

    private void sendPower(String act) {
        new Thread(() -> {
            boolean ok = AuraClient.postPower(prefs, act);
            main.post(() -> toast(ok ? "已执行" : "被拒绝，请先点击「申请设为信任设备」"));
        }).start();
    }

    private void refreshStateAsync() {
        if (!prefs.hasConnection()) return;
        new Thread(() -> {
            try {
                JSONObject st = AuraClient.fetchState(prefs);
                main.post(() -> {
                    statusBadge.setText(formatStatusBadge(true, false));
                    statusBadge.setTextColor(cGreen);
                    if (shareErrBox != null) shareErrBox.setVisibility(View.GONE);
                    updateShareLists(st);
                });
            } catch (Throwable e) {
                final String em = e.getMessage() == null ? "无法连接" : e.getMessage();
                main.post(() -> {
                    statusBadge.setText(em.contains("401") ? "凭证失效" : formatStatusBadge(false, true));
                    statusBadge.setTextColor(cRed);
                    if (shareErrBox != null) {
                        shareErrTv.setText(em.contains("401") ? "凭证失效，请前往「连接」页重连" : ("同步失败：" + em));
                        shareErrBox.setVisibility(View.VISIBLE);
                    }
                });
            }
        }).start();
    }

    private void updateShareLists(JSONObject state) {
        lastShareStateJson = state;
        JSONArray clips = state.optJSONArray("clipboard");
        String clipSig = (clips == null ? "[]" : clips.toString()) + "#" + prefs.getClipViewMode();
        if (!clipSig.equals(lastClipsSig)) {
            lastClipsSig = clipSig;
            renderClipList(clips);
        }

        JSONArray outbox = state.optJSONArray("outbox");
        String outSig = outbox == null ? "[]" : outbox.toString();
        if (!outSig.equals(lastOutboxSig)) {
            lastOutboxSig = outSig;
            outboxListBox.removeAllViews();
            if (outbox == null || outbox.length() == 0) {
                outboxListBox.addView(space(6));
                outboxListBox.addView(label("拖文件到电脑「快传」将自动加密接收至此", 12, cDim, false));
            } else {
                for (int i = 0; i < Math.min(outbox.length(), 8); i++) {
                    JSONObject f = outbox.optJSONObject(i);
                    if (f == null) continue;
                    final String fid = f.optString("id");
                    final String fname = f.optString("name");
                    final long fsize = f.optLong("size", 0L);
                    final String savedUriStr = prefs.getDownloadedOutboxUri(fid);
                    outboxListBox.addView(space(6));
                    Button fb = actionBtn(
                            savedUriStr.isEmpty() ? ("接收并打开 · " + fname) : ("✓ 已保存 · 打开 " + fname),
                            cCtrl,
                            savedUriStr.isEmpty() ? cCyan : cGreen
                    );
                    fb.setGravity(Gravity.START | Gravity.CENTER_VERTICAL);
                    fb.setOnClickListener(v -> {
                        if (!savedUriStr.isEmpty()) {
                            try {
                                Intent view = new Intent(Intent.ACTION_VIEW);
                                view.setData(Uri.parse(savedUriStr));
                                view.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
                                startActivity(view);
                                return;
                            } catch (Throwable ignored) {}
                        }
                        final AtomicBoolean cancel = new AtomicBoolean(false);
                        activeUploadCancel = cancel;
                        toast("正在加密接收 " + fname + " …");
                        new Thread(() -> {
                            Uri u = AuraClient.downloadOutboxFileResumable(this, prefs, fid, fname, cancel, (d, t, s) ->
                                    main.post(() -> updateTxProgressUi(true, "接收", fname, d, t, s))
                            );
                            main.post(() -> updateTxProgressUi(false, "接收", fname, 0, 0, 0));
                            if (u != null) {
                                prefs.markOutboxDownloaded(fid, u.toString());
                                prefs.addReceivedFile(fname, u.toString(), fsize, "application/octet-stream", System.currentTimeMillis());
                                main.post(() -> {
                                    lastOutboxSig = "";
                                    lastReceivedSig = null;
                                    toast("已保存至 Download/AuraIsle ✓");
                                    refreshStateAsync();
                                    refreshReceivedFilesUi();
                                });
                            } else {
                                main.post(() -> toast("接收中断，下次将自动续传"));
                            }
                        }).start();
                    });
                    outboxListBox.addView(fb);
                }
            }
        }

        if (shelfListBox != null) {
            JSONArray shelf = state.optJSONArray("shelf_files");
            String shSig = (shelf == null ? "[]" : shelf.toString()) + "#" + prefs.getShelfViewMode();
            if (!shSig.equals(lastShelfSig)) {
                lastShelfSig = shSig;
                renderShelfList(shelf);
            }
        }
    }

    private String viewModeLabel(int mode) {
        if (mode == 1) return "大图标";
        if (mode == 2) return "紧凑";
        return "列表";
    }

    private boolean isImageFileName(String name) {
        if (name == null) return false;
        String low = name.toLowerCase(Locale.US);
        return low.endsWith(".png") || low.endsWith(".jpg") || low.endsWith(".jpeg")
                || low.endsWith(".webp") || low.endsWith(".bmp") || low.endsWith(".gif");
    }

    private boolean isTextFileName(String name) {
        if (name == null) return false;
        String low = name.toLowerCase(Locale.US);
        String[] exts = new String[]{
                ".txt", ".md", ".json", ".toml", ".yaml", ".yml", ".xml", ".csv", ".log",
                ".rs", ".java", ".kt", ".py", ".js", ".ts", ".tsx", ".jsx", ".html", ".css",
                ".c", ".cpp", ".h", ".hpp", ".go", ".sh", ".ps1", ".bat", ".ini", ".conf", ".cfg", ".sql"
        };
        for (String e : exts) if (low.endsWith(e)) return true;
        return false;
    }

    private void loadThumbAsync(final String cacheKey, final ImageView iv, final boolean isClip, final String id, final int reqW) {
        iv.setTag(cacheKey);
        Bitmap cached = previewThumbCache.get(cacheKey);
        if (cached != null && !cached.isRecycled()) {
            iv.clearColorFilter();
            iv.setPadding(0, 0, 0, 0);
            iv.setScaleType(ImageView.ScaleType.CENTER_CROP);
            iv.setImageBitmap(cached);
            return;
        }
        new Thread(() -> {
            Bitmap bmp = isClip ? AuraClient.fetchClipImageBitmap(prefs, id) : AuraClient.fetchShelfThumb(prefs, id, reqW);
            if (bmp != null) {
                previewThumbCache.put(cacheKey, bmp);
                main.post(() -> {
                    if (cacheKey.equals(iv.getTag())) {
                        iv.clearColorFilter();
                        iv.setPadding(0, 0, 0, 0);
                        iv.setScaleType(ImageView.ScaleType.CENTER_CROP);
                        iv.setImageBitmap(bmp);
                    }
                });
            }
        }, "aura-prev-thumb").start();
    }

    private void renderClipList(JSONArray clips) {
        if (clipHistBox == null) return;
        clipHistBox.removeAllViews();
        if (clips == null || clips.length() == 0) {
            clipHistBox.addView(space(6));
            clipHistBox.addView(label("暂无记录", 12, cDim, false));
            return;
        }
        int mode = prefs.getClipViewMode();
        int max = Math.min(clips.length(), 10);
        if (mode == 1) {
            LinearLayout row = null;
            int col = 0;
            for (int i = 0; i < max; i++) {
                JSONObject c = clips.optJSONObject(i);
                if (c == null) continue;
                String kind = c.optString("kind");
                if (!"image".equals(kind) && !"text".equals(kind)) continue;
                if (col == 0) {
                    clipHistBox.addView(space(8));
                    row = new LinearLayout(this);
                    row.setOrientation(LinearLayout.HORIZONTAL);
                    clipHistBox.addView(row);
                }
                LinearLayout tile = new LinearLayout(this);
                tile.setOrientation(LinearLayout.VERTICAL);
                tile.setBackground(roundStroke(cCtrl, 13, cCtrlStroke));
                tile.setPadding(dp(8), dp(8), dp(8), dp(8));
                if ("image".equals(kind)) {
                    final String cid = c.optString("id");
                    ImageView iv = new ImageView(this);
                    iv.setBackground(round(cTrack, 9));
                    iv.setClipToOutline(true);
                    iv.setImageResource(R.drawable.ic_tab_share);
                    iv.setColorFilter(cDim);
                    iv.setPadding(dp(24), dp(24), dp(24), dp(24));
                    tile.addView(iv, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(96)));
                    tile.addView(space(6));
                    TextView tv = label("图片剪贴板 · 查看", 11.5f, cCyan, true);
                    tv.setSingleLine(true);
                    tile.addView(tv);
                    loadThumbAsync("clip_" + cid, iv, true, cid, 300);
                    tile.setOnClickListener(v -> showClipImagePreviewDialog(cid));
                } else {
                    final String txt = c.optString("text", "");
                    final String from = c.optString("from", "电脑");
                    TextView bodyTv = label(txt, 11.5f, cInk, false);
                    bodyTv.setMaxLines(4);
                    bodyTv.setEllipsize(TextUtils.TruncateAt.END);
                    bodyTv.setBackground(round(cLogBg, 9));
                    bodyTv.setPadding(dp(8), dp(8), dp(8), dp(8));
                    tile.addView(bodyTv, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(96)));
                    tile.addView(space(6));
                    TextView metaTv = label("文本 · " + from, 11f, cDim, true);
                    metaTv.setSingleLine(true);
                    tile.addView(metaTv);
                    tile.setOnClickListener(v -> showClipTextPreviewDialog(txt, from));
                }
                attachPressScale(tile);
                row.addView(tile, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
                if (col == 0) row.addView(hspace(8));
                col = (col + 1) % 2;
            }
            if (col == 1 && row != null) {
                row.addView(new View(this), new LinearLayout.LayoutParams(0, 1, 1f));
            }
            return;
        }
        for (int i = 0; i < max; i++) {
            JSONObject c = clips.optJSONObject(i);
            if (c == null) continue;
            String kind = c.optString("kind");
            if (!"image".equals(kind) && !"text".equals(kind)) continue;
            clipHistBox.addView(space(mode == 2 ? 4 : 6));
            LinearLayout row = new LinearLayout(this);
            row.setOrientation(LinearLayout.HORIZONTAL);
            row.setGravity(Gravity.CENTER_VERTICAL);
            row.setBackground(roundStroke(cCtrl, mode == 2 ? 10 : 12, cCtrlStroke));
            row.setPadding(dp(mode == 2 ? 9 : 10), dp(mode == 2 ? 6 : 9), dp(10), dp(mode == 2 ? 6 : 9));
            if ("image".equals(kind)) {
                final String cid = c.optString("id");
                if (mode == 0) {
                    ImageView th = new ImageView(this);
                    th.setBackground(round(cTrack, 8));
                    th.setClipToOutline(true);
                    th.setImageResource(R.drawable.ic_tab_share);
                    th.setColorFilter(cDim);
                    th.setPadding(dp(8), dp(8), dp(8), dp(8));
                    row.addView(th, new LinearLayout.LayoutParams(dp(38), dp(38)));
                    row.addView(hspace(9));
                    loadThumbAsync("clip_" + cid, th, true, cid, 160);
                }
                TextView tv = label(mode == 2 ? "🖼 图片剪贴板" : "图片剪贴板 · 点击预览", mode == 2 ? 12f : 13f, cCyan, mode == 0);
                tv.setSingleLine(true);
                row.addView(tv, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
                row.addView(label("查看 ›", 11f, cDim, false));
                row.setOnClickListener(v -> showClipImagePreviewDialog(cid));
            } else {
                final String txt = c.optString("text", "");
                final String from = c.optString("from", "电脑");
                TextView tv = label(txt.replace('\n', ' '), mode == 2 ? 12f : 12.5f, cInk, false);
                tv.setMaxLines(mode == 2 ? 1 : 2);
                tv.setEllipsize(TextUtils.TruncateAt.END);
                row.addView(tv, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
                row.addView(hspace(6));
                row.addView(label("查看 ›", 11f, cDim, false));
                row.setOnClickListener(v -> showClipTextPreviewDialog(txt, from));
            }
            attachPressScale(row);
            clipHistBox.addView(row);
        }
    }

    private void renderShelfList(JSONArray shelf) {
        if (shelfListBox == null) return;
        shelfListBox.removeAllViews();
        if (shelf == null || shelf.length() == 0) {
            shelfListBox.addView(space(6));
            shelfListBox.addView(label("电脑端拖入置物架的文件可在此点击查看或保存", 12, cDim, false));
            return;
        }
        int mode = prefs.getShelfViewMode();
        int max = Math.min(shelf.length(), 12);
        if (mode == 1) {
            LinearLayout row = null;
            int col = 0;
            for (int i = 0; i < max; i++) {
                JSONObject f = shelf.optJSONObject(i);
                if (f == null) continue;
                final String fid = f.optString("id");
                final String fname = f.optString("name");
                final long fsize = f.optLong("size", 0L);
                if (col == 0) {
                    shelfListBox.addView(space(8));
                    row = new LinearLayout(this);
                    row.setOrientation(LinearLayout.HORIZONTAL);
                    shelfListBox.addView(row);
                }
                LinearLayout tile = new LinearLayout(this);
                tile.setOrientation(LinearLayout.VERTICAL);
                tile.setBackground(roundStroke(cCtrl, 13, cCtrlStroke));
                tile.setPadding(dp(8), dp(8), dp(8), dp(8));
                if (isImageFileName(fname)) {
                    ImageView iv = new ImageView(this);
                    iv.setBackground(round(cTrack, 9));
                    iv.setClipToOutline(true);
                    iv.setImageResource(R.drawable.ic_tab_share);
                    iv.setColorFilter(cDim);
                    iv.setPadding(dp(24), dp(24), dp(24), dp(24));
                    tile.addView(iv, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(96)));
                    loadThumbAsync("sh_" + fid, iv, false, fid, 280);
                } else {
                    String ext = fileExtBadge(fname);
                    int bc = fileExtColor(ext);
                    FrameLayout box = new FrameLayout(this);
                    box.setBackground(round(Color.argb(0x28, Color.red(bc), Color.green(bc), Color.blue(bc)), 9));
                    TextView etv = label(ext, 18f, bc, true);
                    etv.setGravity(Gravity.CENTER);
                    box.addView(etv, new FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
                    tile.addView(box, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(96)));
                }
                tile.addView(space(6));
                TextView nt = label(fname, 12f, cInk, true);
                nt.setSingleLine(true);
                nt.setEllipsize(TextUtils.TruncateAt.MIDDLE);
                tile.addView(nt);
                TextView st = label(fmtSize(fsize), 10.5f, cDim, false);
                st.setSingleLine(true);
                tile.addView(st);
                tile.setOnClickListener(v -> showShelfPreviewDialog(fid, fname, fsize));
                attachPressScale(tile);
                row.addView(tile, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
                if (col == 0) row.addView(hspace(8));
                col = (col + 1) % 2;
            }
            if (col == 1 && row != null) {
                row.addView(new View(this), new LinearLayout.LayoutParams(0, 1, 1f));
            }
            return;
        }
        for (int i = 0; i < max; i++) {
            JSONObject f = shelf.optJSONObject(i);
            if (f == null) continue;
            final String fid = f.optString("id");
            final String fname = f.optString("name");
            final long fsize = f.optLong("size", 0L);
            shelfListBox.addView(space(mode == 2 ? 4 : 6));
            LinearLayout row = new LinearLayout(this);
            row.setOrientation(LinearLayout.HORIZONTAL);
            row.setGravity(Gravity.CENTER_VERTICAL);
            row.setBackground(roundStroke(cCtrl, mode == 2 ? 10 : 12, cCtrlStroke));
            row.setPadding(dp(mode == 2 ? 9 : 10), dp(mode == 2 ? 6 : 9), dp(10), dp(mode == 2 ? 6 : 9));
            if (mode == 0) {
                if (isImageFileName(fname)) {
                    ImageView th = new ImageView(this);
                    th.setBackground(round(cTrack, 8));
                    th.setClipToOutline(true);
                    th.setImageResource(R.drawable.ic_tab_share);
                    th.setColorFilter(cDim);
                    th.setPadding(dp(8), dp(8), dp(8), dp(8));
                    row.addView(th, new LinearLayout.LayoutParams(dp(38), dp(38)));
                    loadThumbAsync("sh_" + fid, th, false, fid, 160);
                } else {
                    String ext = fileExtBadge(fname);
                    int bc = fileExtColor(ext);
                    FrameLayout bg = new FrameLayout(this);
                    bg.setBackground(round(Color.argb(0x2A, Color.red(bc), Color.green(bc), Color.blue(bc)), 8));
                    TextView etv = label(ext, 10f, bc, true);
                    etv.setGravity(Gravity.CENTER);
                    bg.addView(etv, new FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
                    row.addView(bg, new LinearLayout.LayoutParams(dp(38), dp(38)));
                }
                row.addView(hspace(9));
                LinearLayout meta = new LinearLayout(this);
                meta.setOrientation(LinearLayout.VERTICAL);
                TextView nt = label(fname, 13f, cInk, true);
                nt.setSingleLine(true);
                nt.setEllipsize(TextUtils.TruncateAt.MIDDLE);
                meta.addView(nt);
                meta.addView(label(fmtSize(fsize), 11f, cDim, false));
                row.addView(meta, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
            } else {
                TextView nt = label(fname, 12f, cInk, false);
                nt.setSingleLine(true);
                nt.setEllipsize(TextUtils.TruncateAt.MIDDLE);
                row.addView(nt, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
                row.addView(hspace(6));
                row.addView(label(fmtSize(fsize), 10.5f, cDim, false));
            }
            row.addView(hspace(6));
            row.addView(label("查看 ›", 11f, cAccentText, true));
            row.setOnClickListener(v -> showShelfPreviewDialog(fid, fname, fsize));
            attachPressScale(row);
            shelfListBox.addView(row);
        }
    }

    private void showClipTextPreviewDialog(final String text, final String from) {
        ScrollView sv = new ScrollView(this);
        TextView tv = label(text, 13f, cInk, false);
        tv.setTextIsSelectable(true);
        tv.setBackground(roundStroke(cLogBg, 10, cCardStroke));
        tv.setPadding(dp(14), dp(12), dp(14), dp(12));
        LinearLayout wrap = new LinearLayout(this);
        wrap.setPadding(dp(16), dp(10), dp(16), dp(6));
        wrap.addView(tv, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        sv.addView(wrap);
        new AlertDialog.Builder(this, dialogTheme())
                .setTitle("剪贴板文本 · " + from)
                .setView(sv)
                .setPositiveButton("保存为 TXT", (d, w) -> new Thread(() -> {
                    Uri u = AuraClient.saveTextToDownloads(this, "AuraClip_" + System.currentTimeMillis() + ".txt", text);
                    main.post(() -> toast(u != null ? "已保存至 Download/AuraIsle ✓" : "保存失败"));
                }).start())
                .setNeutralButton("复制", (d, w) -> {
                    try {
                        ClipboardManager cm = (ClipboardManager) getSystemService(CLIPBOARD_SERVICE);
                        if (cm != null) {
                            AuraForegroundService.noteRemoteOrLocalClip(text);
                            cm.setPrimaryClip(ClipData.newPlainText("AuraIsle", text));
                            toast("已复制到手机 ✓");
                        }
                    } catch (Throwable ignored) {}
                })
                .setNegativeButton("关闭", null)
                .show();
    }

    private void showClipImagePreviewDialog(final String cid) {
        final byte[][] loadedBytes = new byte[1][];
        LinearLayout box = new LinearLayout(this);
        box.setOrientation(LinearLayout.VERTICAL);
        box.setGravity(Gravity.CENTER_HORIZONTAL);
        box.setPadding(dp(14), dp(12), dp(14), dp(6));
        final TextView hintTv = label("正在加载图片预览（不自动保存）…", 12f, cDim, false);
        final ImageView iv = new ImageView(this);
        iv.setAdjustViewBounds(true);
        iv.setScaleType(ImageView.ScaleType.FIT_CENTER);
        box.addView(hintTv);
        box.addView(iv, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(340)));

        final AlertDialog dlg = new AlertDialog.Builder(this, dialogTheme())
                .setTitle("剪贴板图片预览")
                .setView(box)
                .setPositiveButton("保存到相册", (d, w) -> {
                    final byte[] data = loadedBytes[0];
                    new Thread(() -> {
                        Uri u = data != null
                                ? AuraClient.saveImageBytesToGallery(this, data, "AuraIsle_clip_" + cid + ".png", "image/png")
                                : AuraClient.downloadClipImageToGallery(this, prefs, cid);
                        main.post(() -> toast(u != null ? "已保存到相册 Pictures/AuraIsle ✓" : "保存失败"));
                    }).start();
                })
                .setNegativeButton("关闭", null)
                .show();

        new Thread(() -> {
            final byte[] bytes = AuraClient.fetchClipImageBytes(prefs, cid);
            final Bitmap bmp = bytes == null ? null : BitmapFactory.decodeByteArray(bytes, 0, bytes.length);
            main.post(() -> {
                if (!dlg.isShowing()) return;
                if (bmp != null) {
                    loadedBytes[0] = bytes;
                    hintTv.setVisibility(View.GONE);
                    iv.setImageBitmap(bmp);
                } else {
                    hintTv.setText("图片加载失败");
                    hintTv.setTextColor(cRed);
                }
            });
        }, "aura-clip-prev").start();
    }

    private void showShelfPreviewDialog(final String fid, final String fname, final long fsize) {
        final Runnable saveAction = () -> {
            final AtomicBoolean cancel = new AtomicBoolean(false);
            activeUploadCancel = cancel;
            toast("正在保存 " + fname + " …");
            new Thread(() -> {
                Uri u = AuraClient.downloadShelfFileResumable(this, prefs, fid, fname, cancel, (d, t, s) ->
                        main.post(() -> updateTxProgressUi(true, "保存", fname, d, t, s))
                );
                main.post(() -> updateTxProgressUi(false, "保存", fname, 0, 0, 0));
                if (u != null) {
                    prefs.addReceivedFile(fname, u.toString(), fsize, "application/octet-stream", System.currentTimeMillis());
                    main.post(() -> {
                        lastReceivedSig = null;
                        toast("已保存至 Download/AuraIsle ✓");
                        refreshReceivedFilesUi();
                    });
                } else {
                    main.post(() -> toast("保存失败，请检查文件是否仍在置物架"));
                }
            }).start();
        };

        if (isImageFileName(fname)) {
            LinearLayout box = new LinearLayout(this);
            box.setOrientation(LinearLayout.VERTICAL);
            box.setGravity(Gravity.CENTER_HORIZONTAL);
            box.setPadding(dp(14), dp(10), dp(14), dp(6));
            final TextView infoTv = label(fmtSize(fsize) + " · 正在加载预览（不自动保存）…", 11.5f, cDim, false);
            final ImageView iv = new ImageView(this);
            iv.setAdjustViewBounds(true);
            iv.setScaleType(ImageView.ScaleType.FIT_CENTER);
            box.addView(infoTv);
            box.addView(space(6));
            box.addView(iv, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(340)));
            final AlertDialog dlg = new AlertDialog.Builder(this, dialogTheme())
                    .setTitle(fname)
                    .setView(box)
                    .setPositiveButton("保存到手机", (d, w) -> saveAction.run())
                    .setNegativeButton("关闭", null)
                    .show();
            new Thread(() -> {
                final Bitmap bmp = AuraClient.fetchShelfThumb(prefs, fid, 1280);
                main.post(() -> {
                    if (!dlg.isShowing()) return;
                    if (bmp != null) {
                        infoTv.setText(fmtSize(fsize) + " · 仅预览未保存");
                        iv.setImageBitmap(bmp);
                    } else {
                        infoTv.setText("预览加载失败，可点击下方保存到手机");
                        infoTv.setTextColor(cAmber);
                    }
                });
            }, "aura-sh-img-prev").start();
            return;
        }

        if (isTextFileName(fname)) {
            final String[] loadedText = new String[]{""};
            ScrollView sv = new ScrollView(this);
            LinearLayout wrap = new LinearLayout(this);
            wrap.setOrientation(LinearLayout.VERTICAL);
            wrap.setPadding(dp(14), dp(10), dp(14), dp(6));
            final TextView infoTv = label(fmtSize(fsize) + " · 正在读取预览…", 11.5f, cDim, false);
            final TextView codeTv = label("", 11.5f, cInk, false);
            codeTv.setTypeface(Typeface.MONOSPACE);
            codeTv.setTextIsSelectable(true);
            codeTv.setBackground(roundStroke(cLogBg, 10, cCardStroke));
            codeTv.setPadding(dp(12), dp(10), dp(12), dp(10));
            wrap.addView(infoTv);
            wrap.addView(space(6));
            wrap.addView(codeTv, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            sv.addView(wrap);
            final AlertDialog dlg = new AlertDialog.Builder(this, dialogTheme())
                    .setTitle(fname)
                    .setView(sv)
                    .setPositiveButton("保存到手机", (d, w) -> saveAction.run())
                    .setNeutralButton("复制", (d, w) -> {
                        if (loadedText[0].isEmpty()) return;
                        try {
                            ClipboardManager cm = (ClipboardManager) getSystemService(CLIPBOARD_SERVICE);
                            if (cm != null) {
                                AuraForegroundService.noteRemoteOrLocalClip(loadedText[0]);
                                cm.setPrimaryClip(ClipData.newPlainText(fname, loadedText[0]));
                                toast("已复制预览内容 ✓");
                            }
                        } catch (Throwable ignored) {}
                    })
                    .setNegativeButton("关闭", null)
                    .show();
            new Thread(() -> {
                final JSONObject obj = AuraClient.fetchShelfTextPreview(prefs, fid);
                main.post(() -> {
                    if (!dlg.isShowing()) return;
                    if (obj != null) {
                        String txt = obj.optString("text", "");
                        boolean trunc = obj.optBoolean("truncated", false);
                        loadedText[0] = txt;
                        infoTv.setText(fmtSize(fsize) + (trunc ? " · 仅预览前 64 KB（未保存）" : " · 仅预览未保存"));
                        codeTv.setText(txt);
                    } else {
                        infoTv.setText("无法预览该文本文件，可点击保存到手机");
                        infoTv.setTextColor(cAmber);
                    }
                });
            }, "aura-sh-txt-prev").start();
            return;
        }

        // 其他二进制文件：信息卡 + 保存按钮
        LinearLayout box = new LinearLayout(this);
        box.setOrientation(LinearLayout.VERTICAL);
        box.setGravity(Gravity.CENTER_HORIZONTAL);
        box.setPadding(dp(20), dp(18), dp(20), dp(10));
        String ext = fileExtBadge(fname);
        int bc = fileExtColor(ext);
        FrameLayout badge = new FrameLayout(this);
        badge.setBackground(round(Color.argb(0x28, Color.red(bc), Color.green(bc), Color.blue(bc)), 14));
        TextView etv = label(ext, 18f, bc, true);
        etv.setGravity(Gravity.CENTER);
        badge.addView(etv, new FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        box.addView(badge, new LinearLayout.LayoutParams(dp(72), dp(72)));
        box.addView(space(10));
        TextView nt = label(fname, 13.5f, cInk, true);
        nt.setGravity(Gravity.CENTER);
        box.addView(nt);
        box.addView(space(4));
        box.addView(label("文件大小：" + fmtSize(fsize) + " · 暂未保存到手机", 11.5f, cDim, false));
        new AlertDialog.Builder(this, dialogTheme())
                .setTitle("置物架文件")
                .setView(box)
                .setPositiveButton("保存到手机", (d, w) -> saveAction.run())
                .setNegativeButton("关闭", null)
                .show();
    }

    private void refreshRemoteAsync() {
        if (!prefs.hasConnection()) return;
        if (!firstRemoteLoaded && pcSkeletonBox != null) {
            pcSkeletonBox.setVisibility(View.VISIBLE);
            pcGridBox.setVisibility(View.GONE);
        }
        new Thread(() -> {
            try {
                JSONObject rm = AuraClient.fetchRemoteStatus(prefs);
                prefs.setCachedTelemetryJson(rm.toString());
                AuraStatusWidgetProvider.updateAll(this);
                main.post(() -> {
                    firstRemoteLoaded = true;
                    statusBadge.setText(formatStatusBadge(true, false));
                    statusBadge.setTextColor(cGreen);
                    if (pcErrBox != null) pcErrBox.setVisibility(View.GONE);
                    updateRemoteViews(rm);
                });
            } catch (Throwable e) {
                final String msg = e.getMessage() == null ? "无法连接电脑" : e.getMessage();
                if (!msg.contains("401")) tryAutoRoamIfOffline();
                main.post(() -> {
                    boolean unauth = msg.contains("401");
                    statusBadge.setText(unauth ? "凭证失效" : formatStatusBadge(false, true));
                    statusBadge.setTextColor(cRed);
                    if (pcSkeletonBox != null) pcSkeletonBox.setVisibility(View.GONE);
                    if (firstRemoteLoaded && pcGridBox != null) pcGridBox.setVisibility(View.VISIBLE);
                    if (wolOfflineBtn != null) {
                        wolOfflineBtn.setVisibility(!unauth && !prefs.getPcMac().isEmpty() ? View.VISIBLE : View.GONE);
                    }
                    if (pcErrBox != null) {
                        pcErrorTv.setText(unauth
                                ? "连接凭证已失效 (401)，请前往「连接」页重连"
                                : ("电脑离线：" + msg));
                        pcErrBox.setVisibility(View.VISIBLE);
                    }
                });
            }
        }).start();
    }

    private static String fmtRate(double bps) {
        if (bps < 1024) return "0 B/s";
        if (bps < 1024 * 1024) return String.format(Locale.US, "%.0f KB/s", bps / 1024.0);
        return String.format(Locale.US, "%.1f MB/s", bps / (1024.0 * 1024.0));
    }

    private void updateRemoteViews(JSONObject rm) {
        lastRemoteJson = rm;
        if (pcSkeletonBox != null) pcSkeletonBox.setVisibility(View.GONE);
        if (pcGridBox != null) pcGridBox.setVisibility(View.VISIBLE);

        boolean trusted = rm.optBoolean("is_trusted", prefs.isTrusted());
        if (trusted != prefs.isTrusted()) {
            prefs.setTrusted(trusted);
            refreshPairedBanner();
        }
        String pcName = rm.optString("device_name", prefs.getPcName());
        if (pcName.isEmpty()) pcName = prefs.getPcName();
        telTitleTv.setText(pcName);
        pcTrustBadge.setText(trusted ? "已信任" : "访客");
        pcTrustBadge.setTextColor(trusted ? cGreen : cAmber);
        trustBtn.setVisibility(trusted ? View.GONE : View.VISIBLE);

        double cpuP = rm.isNull("cpu_pct") ? 0 : rm.optDouble("cpu_pct");
        double cpuT = rm.isNull("cpu_temp") ? 0 : rm.optDouble("cpu_temp");
        mCpuVal.setText(rm.isNull("cpu_pct") ? "—" : String.format(Locale.US, "%.0f%%", cpuP));
        mCpuSub.setText(rm.isNull("cpu_temp") ? "温度采样中" : String.format(Locale.US, "温度 %.0f°C", cpuT));
        pCpu.setValue((float) cpuP, MetricProgressView.colorForMetric((float) cpuP, (float) cpuT, isDark));

        double ramP = rm.isNull("ram_pct") ? 0 : rm.optDouble("ram_pct");
        mRamVal.setText(rm.isNull("ram_pct") ? "—" : String.format(Locale.US, "%.0f%%", ramP));
        mRamSub.setText(rm.isNull("ram_pct") ? "等待采样" : "物理内存已用");
        pRam.setValue((float) ramP, MetricProgressView.colorForMetric((float) ramP, 0f, isDark));

        double gpuP = rm.isNull("gpu_pct") ? 0 : rm.optDouble("gpu_pct");
        double gpuT = rm.isNull("gpu_temp") ? 0 : rm.optDouble("gpu_temp");
        String pwr = rm.isNull("power_w") ? "" : String.format(Locale.US, "%.1fW", rm.optDouble("power_w"));
        String gpuTmp = rm.isNull("gpu_temp") ? "" : String.format(Locale.US, "%.0f°C", gpuT);
        String gpuSubTxt = (!gpuTmp.isEmpty() && !pwr.isEmpty()) ? (gpuTmp + " · " + pwr)
                : !pwr.isEmpty() ? ("功耗 " + pwr)
                : !gpuTmp.isEmpty() ? ("温度 " + gpuTmp) : "等待采样";
        mGpuVal.setText(rm.isNull("gpu_pct") ? "—" : String.format(Locale.US, "%.0f%%", gpuP));
        mGpuSub.setText(gpuSubTxt);
        pGpu.setValue((float) gpuP, MetricProgressView.colorForMetric((float) gpuP, (float) gpuT, isDark));

        if (rm.isNull("battery_pct")) {
            mBatVal.setText("AC");
            mBatSub.setText("台式供电");
            pBat.setValue(100f, cGreen);
        } else {
            int bp = rm.optInt("battery_pct");
            boolean chg = rm.optBoolean("charging");
            mBatVal.setText(bp + "%" + (chg ? "⚡" : ""));
            mBatSub.setText(chg ? "正在充电" : "电池供电");
            pBat.setValue((float) bp, bp <= 20 ? cRed : bp <= 40 ? cAmber : cGreen);
        }

        double down = rm.isNull("net_down_bps") ? 0 : rm.optDouble("net_down_bps");
        double up = rm.isNull("net_up_bps") ? 0 : rm.optDouble("net_up_bps");
        pcNetTv.setText("网络  ↓ " + fmtRate(down) + "   ·   ↑ " + fmtRate(up));

        String mTitle = rm.optString("media_title", "").trim();
        String mArtist = rm.optString("media_artist", "").trim();
        String mLyric = rm.optString("media_lyric", "").trim();
        boolean playing = rm.optBoolean("media_playing", false);
        if (!mTitle.isEmpty()) {
            mediaTrackTv.setText(mTitle);
            mediaTrackTv.setTextColor(cInk);
            if (mediaArtistTv != null) {
                mediaArtistTv.setText(mArtist.isEmpty() ? (playing ? "正在播放" : "已暂停") : mArtist);
            }
            if (mediaLyricTv != null) {
                if (!mLyric.isEmpty()) {
                    mediaLyricTv.setText(mLyric);
                    mediaLyricTv.setVisibility(View.VISIBLE);
                } else {
                    mediaLyricTv.setVisibility(View.GONE);
                }
            }
        } else {
            mediaTrackTv.setText("当前无播放媒体");
            mediaTrackTv.setTextColor(cDim);
            if (mediaArtistTv != null) mediaArtistTv.setText("打开音乐播放器后自动同步");
            if (mediaLyricTv != null) mediaLyricTv.setVisibility(View.GONE);
        }
        if (playPauseIconIv != null) {
            playPauseIconIv.setImageResource(playing ? R.drawable.ic_pause : R.drawable.ic_play);
        }
        String covHash = rm.optString("media_cover_hash", "").trim();
        if (mediaCoverIv != null && !covHash.equals(lastCoverHash)) {
            lastCoverHash = covHash;
            if (covHash.isEmpty()) {
                mediaCoverIv.setPadding(dp(12), dp(12), dp(12), dp(12));
                mediaCoverIv.setImageResource(R.drawable.ic_tab_island);
                mediaCoverIv.setColorFilter(cDim);
                if (mediaCoverWrap != null) mediaCoverWrap.setBackground(roundStroke(cCtrl, 14, cCtrlStroke));
            } else {
                final String reqHash = covHash;
                new Thread(() -> {
                    final Bitmap cov = AuraClient.fetchMediaCover(prefs);
                    if (cov == null) return;
                    int avg = Color.TRANSPARENT;
                    try {
                        Bitmap tiny = Bitmap.createScaledBitmap(cov, 4, 4, true);
                        int r = 0, g = 0, b = 0, cnt = 0;
                        for (int y = 0; y < 4; y++) {
                            for (int x = 0; x < 4; x++) {
                                int px = tiny.getPixel(x, y);
                                r += Color.red(px);
                                g += Color.green(px);
                                b += Color.blue(px);
                                cnt++;
                            }
                        }
                        if (tiny != cov) tiny.recycle();
                        if (cnt > 0) avg = Color.argb(140, r / cnt, g / cnt, b / cnt);
                    } catch (Throwable ignored) {}
                    final int borderCol = avg == Color.TRANSPARENT ? cCtrlStroke : avg;
                    main.post(() -> {
                        if (!reqHash.equals(lastCoverHash) || mediaCoverIv == null) return;
                        mediaCoverIv.setPadding(0, 0, 0, 0);
                        mediaCoverIv.clearColorFilter();
                        mediaCoverIv.setImageBitmap(cov);
                        if (mediaCoverWrap != null) mediaCoverWrap.setBackground(roundStroke(cCtrl, 14, borderCol));
                    });
                }, "aura-cover").start();
            }
        }
        if (volSlider != null) {
            if (!rm.isNull("volume_pct") && !volSlider.isDragging()) {
                volSlider.setValue(Math.max(0, Math.min(100, rm.optInt("volume_pct"))));
            }
            boolean muted = rm.optBoolean("volume_muted", false);
            volSlider.setMuted(muted);
            volSlider.setIconResource(muted ? R.drawable.ic_mute : R.drawable.ic_volume, muted ? cRed : cInk);
        }
        if (brightSlider != null) {
            if (rm.isNull("brightness_pct")) {
                brightSlider.setVisibility(View.GONE);
            } else {
                brightSlider.setVisibility(View.VISIBLE);
                if (!brightSlider.isDragging()) {
                    brightSlider.setValue(Math.max(0, Math.min(100, rm.optInt("brightness_pct"))));
                }
            }
        }

        // Living Island 2.0 sync (appearance + affinity + mini AI buddy)
        JSONArray fleetArr = rm.optJSONArray("ai_agents");
        JSONArray asks = rm.optJSONArray("pending_asks");
        int busyCnt = 0, waitCnt = asks == null ? 0 : asks.length(), doneCnt = 0;
        String leadTool = "";
        if (fleetArr != null) {
            for (int i = 0; i < fleetArr.length(); i++) {
                JSONObject ag = fleetArr.optJSONObject(i);
                if (ag == null) continue;
                if (leadTool.isEmpty()) leadTool = ag.optString("tool", "");
                String st = ag.optString("state", "");
                if ("Working".equals(st) || "Thinking".equals(st) || "Running".equals(st)) busyCnt++;
                else if ("Waiting".equals(st) || "NeedsApproval".equals(st)) waitCnt++;
                else if ("Done".equals(st)) doneCnt++;
            }
        }
        if (petOrb != null) {
            String ps = rm.optString("pet_state", "Awake");
            boolean pSleep = rm.optBoolean("pet_sleeping", false);
            currentPetSleeping = pSleep;
            int pShape = rm.optInt("pet_shape", 1);
            int pRgb = 0;
            JSONArray colArr = rm.optJSONArray("pet_color_rgb");
            if (colArr != null && colArr.length() >= 3) {
                pRgb = Color.rgb(colArr.optInt(0, 241), colArr.optInt(1, 226), colArr.optInt(2, 193));
            }
            petOrb.setPetState(ps);
            petOrb.setMascotAppearance(pShape, pRgb, pSleep);
            petOrb.setAiFleetStatus(busyCnt, waitCnt, doneCnt, leadTool);
            if (petStateBadge != null) petStateBadge.setText(pSleep ? "小憩中" : petStateLabel(ps));
            if (petSleepBtn != null) petSleepBtn.setText(pSleep ? "唤醒" : "哄睡");
            if (petStatsBadge != null) {
                int days = Math.max(1, rm.optInt("pet_companion_days", 1));
                int aff = rm.optInt("pet_affinity", 0);
                int today = rm.optInt("pet_today_interactions", 0);
                petStatsBadge.setText("陪伴 " + days + " 天 · 亲密度 " + aff + " · 今日 " + today + " 次");
            }
        }
        if (pomoTimeTv != null) {
            boolean pRun = rm.optBoolean("pomo_running", false);
            String pPhase = rm.optString("pomo_phase", "focus");
            int rem = rm.optInt("pomo_remaining_secs", 1500);
            int tot = Math.max(1, rm.optInt("pomo_total_secs", 1500));
            pomoTimeTv.setText(String.format(Locale.US, "%02d:%02d", rem / 60, rem % 60));
            pomoPhaseTv.setText(pRun ? ("focus".equals(pPhase) ? "● 专注中" : "● 休息中") : ("focus".equals(pPhase) ? "专注待机" : "休息待机"));
            pomoPhaseTv.setTextColor(pRun ? ("focus".equals(pPhase) ? cAccentText : cGreen) : cDim);
            pomoToggleBtn.setText(pRun ? "暂停" : "focus".equals(pPhase) ? "开始专注" : "开始休息");
            pomoBar.setValue((1f - Math.max(0f, Math.min(1f, rem / (float) tot))) * 100f, "focus".equals(pPhase) ? cAccent : cGreen);
        }
        if (waterValTv != null && waterBar != null) {
            int drunk = rm.optInt("water_drunk_ml", 0);
            int goal = Math.max(100, rm.optInt("water_goal_ml", 2000));
            waterValTv.setText(drunk + " / " + goal + " ml");
            waterBar.setValue(Math.min(100f, drunk * 100f / goal), cCyan);
        }
        JSONArray todos = rm.optJSONArray("todos");
        String todoSig = todos == null ? "[]" : todos.toString();
        if (todoListBox != null && !todoSig.equals(lastTodosSig)) {
            lastTodosSig = todoSig;
            todoListBox.removeAllViews();
            if (todos == null || todos.length() == 0) {
                todoListBox.addView(space(6));
                todoListBox.addView(label("暂无待办，在上方快速添加吧", 12, cDim, false));
            } else {
                for (int i = 0; i < todos.length(); i++) {
                    JSONObject item = todos.optJSONObject(i);
                    if (item == null) continue;
                    final int idx = item.optInt("index", i);
                    final String txt = item.optString("text", "");
                    final boolean done = item.optBoolean("done", false);
                    todoListBox.addView(space(6));
                    Button tb = actionBtn((done ? "✓  " : "○  ") + txt, cCtrl, done ? cDim : cInk);
                    tb.setGravity(Gravity.START | Gravity.CENTER_VERTICAL);
                    if (done) tb.setPaintFlags(tb.getPaintFlags() | Paint.STRIKE_THRU_TEXT_FLAG);
                    tb.setOnClickListener(v -> new Thread(() -> {
                        boolean ok = AuraClient.postTodoToggle(prefs, idx);
                        if (ok) main.postDelayed(this::refreshRemoteAsync, 250);
                    }).start());
                    todoListBox.addView(tb, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(40)));
                }
            }
        }

        // AI 冲突预警与编队列表
        JSONArray conflicts = rm.optJSONArray("ai_conflicts");
        if (aiConflictBox != null && aiConflictTv != null) {
            if (conflicts != null && conflicts.length() > 0) {
                StringBuilder sb = new StringBuilder("撞文件预警：");
                for (int i = 0; i < conflicts.length(); i++) {
                    if (i > 0) sb.append(" · ");
                    sb.append(conflicts.optString(i));
                }
                aiConflictTv.setText(sb.toString());
                aiConflictBox.setVisibility(View.VISIBLE);
            } else {
                aiConflictBox.setVisibility(View.GONE);
            }
        }
        String fleetSig = fleetArr == null ? "[]" : fleetArr.toString();
        if (aiFleetBox != null && !fleetSig.equals(lastFleetSig)) {
            lastFleetSig = fleetSig;
            aiFleetBox.removeAllViews();
            if (fleetArr != null && fleetArr.length() > 0) {
                for (int i = 0; i < Math.min(fleetArr.length(), 4); i++) {
                    JSONObject ag = fleetArr.optJSONObject(i);
                    if (ag == null) continue;
                    aiFleetBox.addView(space(6));
                    LinearLayout ar = new LinearLayout(this);
                    ar.setGravity(Gravity.CENTER_VERTICAL);
                    ar.setBackground(roundStroke(cCtrl, 12, cCtrlStroke));
                    ar.setPadding(dp(10), dp(8), dp(10), dp(8));
                    String st = ag.optString("state", "");
                    int dotC = ("Working".equals(st) || "Thinking".equals(st) || "Running".equals(st)) ? cAccent
                            : ("Waiting".equals(st) || "NeedsApproval".equals(st)) ? cAmber
                            : "Done".equals(st) ? cGreen : cDim;
                    View dot = new View(this);
                    dot.setBackground(round(dotC, 5));
                    ar.addView(dot, new LinearLayout.LayoutParams(dp(8), dp(8)));
                    LinearLayout meta = new LinearLayout(this);
                    meta.setOrientation(LinearLayout.VERTICAL);
                    meta.setPadding(dp(8), 0, dp(6), 0);
                    String tool = ag.optString("tool", "AI");
                    String proj = ag.optString("project", "");
                    TextView h = label(tool + (proj.isEmpty() ? "" : (" · " + proj)), 12f, cInk, true);
                    h.setSingleLine(true);
                    h.setEllipsize(TextUtils.TruncateAt.END);
                    String step = ag.optString("step", "");
                    TextView sub = label(step.isEmpty() ? st : step, 11f, cDim, false);
                    sub.setSingleLine(true);
                    sub.setEllipsize(TextUtils.TruncateAt.END);
                    meta.addView(h);
                    meta.addView(sub);
                    ar.addView(meta, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
                    long sec = ag.optLong("elapsed_secs", 0L);
                    String elStr = sec >= 60 ? (sec / 60 + "m" + (sec % 60) + "s") : (sec + "s");
                    TextView tm = label(elStr, 11f, dotC, true);
                    tm.setFontFeatureSettings("tnum");
                    ar.addView(tm);
                    aiFleetBox.addView(ar);
                }
            }
        }

        if (aiHeaderBadge != null) {
            int askCnt = asks == null ? 0 : asks.length();
            if (askCnt > 0) {
                aiHeaderBadge.setText(askCnt + " 待审批");
                aiHeaderBadge.setTextColor(cAmber);
            } else if (busyCnt > 0) {
                aiHeaderBadge.setText(busyCnt + " 运行中");
                aiHeaderBadge.setTextColor(cAccentText);
            } else if (doneCnt > 0) {
                aiHeaderBadge.setText(doneCnt + " 已完成");
                aiHeaderBadge.setTextColor(cGreen);
            } else {
                aiHeaderBadge.setText("空闲");
                aiHeaderBadge.setTextColor(cDim);
            }
        }

        String askSig = asks == null ? "[]" : asks.toString();
        if (!askSig.equals(lastAsksSig)) {
            lastAsksSig = askSig;
            askListBox.removeAllViews();
            if (asks != null && asks.length() > 0) {
                for (int i = 0; i < asks.length(); i++) {
                    JSONObject a = asks.optJSONObject(i);
                    if (a == null) continue;
                    final long aid = a.optLong("id");
                    askListBox.addView(space(6));
                    askListBox.addView(label(a.optString("tool") + " · " + a.optString("title"), 13, cInk, true));
                    LinearLayout ar = new LinearLayout(this);
                    Button allow = actionBtn("允许", cGreen, isDark ? Color.BLACK : Color.WHITE);
                    allow.setOnClickListener(v -> new Thread(() -> {
                        AuraClient.postAiAsk(prefs, aid, "allow");
                        main.post(() -> { toast("已允许"); refreshRemoteAsync(); });
                    }).start());
                    Button deny = actionBtn("拒绝", cRed, Color.WHITE);
                    deny.setOnClickListener(v -> new Thread(() -> {
                        AuraClient.postAiAsk(prefs, aid, "deny");
                        main.post(() -> { toast("已拒绝"); refreshRemoteAsync(); });
                    }).start());
                    ar.addView(allow, new LinearLayout.LayoutParams(0, dp(38), 1f));
                    ar.addView(hspace(8));
                    ar.addView(deny, new LinearLayout.LayoutParams(0, dp(38), 1f));
                    askListBox.addView(ar);
                }
            }
        }
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        if (resultCode != RESULT_OK) return;
        if (requestCode == REQ_QR_SCAN && data != null) {
            handleQrOrLinkText(data.getStringExtra(QrScanActivity.EXTRA_QR_RESULT));
        } else if (requestCode == REQ_QR_TYPE_TO_PC && data != null) {
            final String scanned = data.getStringExtra(QrScanActivity.EXTRA_QR_RESULT);
            if (scanned == null || scanned.trim().isEmpty()) return;
            final String clean = scanned.trim();
            if (clean.startsWith("http://") || clean.startsWith("https://")) {
                new AlertDialog.Builder(this, dialogTheme())
                        .setTitle("扫码识别到链接")
                        .setMessage(clean)
                        .setPositiveButton("在电脑打开网页", (d, w) -> new Thread(() -> {
                            boolean ok = AuraClient.postOpenUrlOnPc(prefs, clean);
                            main.post(() -> toast(ok ? "已在电脑浏览器打开 ✓" : "打开失败"));
                        }).start())
                        .setNeutralButton("直输到电脑", (d, w) -> new Thread(() -> {
                            try {
                                JSONObject j = new JSONObject();
                                j.put("kind", "text");
                                j.put("text", clean);
                                boolean ok = AuraClient.postRemoteInput(prefs, j);
                                AuraClient.postClipboardText(prefs, clean);
                                main.post(() -> toast(ok ? "已输入并同步剪贴板 ✓" : "发送失败"));
                            } catch (Throwable ignored) {}
                        }).start())
                        .setNegativeButton("取消", null)
                        .show();
            } else {
                new Thread(() -> {
                    try {
                        JSONObject j = new JSONObject();
                        j.put("kind", "text");
                        j.put("text", clean);
                        boolean ok = AuraClient.postRemoteInput(prefs, j);
                        AuraClient.postClipboardText(prefs, clean);
                        main.post(() -> toast(ok ? ("已直输到电脑：" + (clean.length() > 24 ? clean.substring(0, 24) + "…" : clean)) : "发送失败"));
                    } catch (Throwable ignored) {}
                }).start();
            }
        } else if (requestCode == REQ_CAMERA_CAPTURE) {
            if (pendingCameraUri != null) {
                final Uri capUri = pendingCameraUri;
                pendingCameraUri = null;
                toast("正在加密发送照片到电脑剪贴板…");
                new Thread(() -> {
                    boolean ok = AuraClient.postClipboardImage(prefs, getContentResolver(), capUri);
                    main.post(() -> {
                        toast(ok ? "照片已送到电脑剪贴板 ✓" : "发送失败");
                        if (ok) refreshStateAsync();
                    });
                }).start();
            } else if (data != null && data.getExtras() != null && data.getExtras().get("data") instanceof Bitmap) {
                final Bitmap bmp = (Bitmap) data.getExtras().get("data");
                new Thread(() -> {
                    boolean ok = AuraClient.postClipboardBitmap(prefs, bmp);
                    main.post(() -> toast(ok ? "照片已送到电脑剪贴板 ✓" : "发送失败"));
                }).start();
            }
        } else if (requestCode == REQ_PICK_IMAGE && data != null && data.getData() != null) {
            final Uri img = data.getData();
            toast("正在加密发送图片到电脑剪贴板…");
            new Thread(() -> {
                boolean ok = AuraClient.postClipboardImage(prefs, getContentResolver(), img);
                main.post(() -> {
                    toast(ok ? "图片已发送到电脑剪贴板 ✓" : "发送失败");
                    if (ok) refreshStateAsync();
                });
            }).start();
        } else if (requestCode == REQ_PICK_FILES && data != null) {
            final AtomicBoolean cancel = new AtomicBoolean(false);
            activeUploadCancel = cancel;
            new Thread(() -> {
                try {
                    int ok = 0, total = 0;
                    if (data.getClipData() != null) {
                        total = data.getClipData().getItemCount();
                        for (int i = 0; i < total; i++) {
                            if (cancel.get()) break;
                            Uri u = data.getClipData().getItemAt(i).getUri();
                            final String fn = AuraClient.queryDisplayName(getContentResolver(), u);
                            if (AuraClient.uploadUriWithProgress(prefs, getContentResolver(), u, cancel, (d, t, s) ->
                                    main.post(() -> updateTxProgressUi(true, "发送", fn, d, t, s))
                            )) ok++;
                        }
                    } else if (data.getData() != null) {
                        total = 1;
                        final String fn = AuraClient.queryDisplayName(getContentResolver(), data.getData());
                        if (AuraClient.uploadUriWithProgress(prefs, getContentResolver(), data.getData(), cancel, (d, t, s) ->
                                main.post(() -> updateTxProgressUi(true, "发送", fn, d, t, s))
                        )) ok++;
                    }
                    final int fo = ok, ft = total;
                    main.post(() -> {
                        updateTxProgressUi(false, "发送", "", 0, 0, 0);
                        toast(cancel.get() ? "已取消上传" : ("已发送 " + fo + "/" + ft + " 个文件到电脑置物架"));
                    });
                } catch (Throwable ignored) {}
            }).start();
        }
    }

    private LinearLayout card() {
        LinearLayout c = new LinearLayout(this);
        c.setOrientation(LinearLayout.VERTICAL);
        c.setBackground(roundStroke(cCard, 20, cCardStroke));
        c.setPadding(dp(16), dp(15), dp(16), dp(15));
        if (!isDark) c.setElevation(dp(2));
        return c;
    }

    private LinearLayout row3(String l1, Runnable r1, String l2, Runnable r2, String l3, Runnable r3) {
        LinearLayout r = new LinearLayout(this);
        Button b1 = actionBtn(l1, cCtrl, cInk); b1.setOnClickListener(v -> r1.run());
        Button b2 = actionBtn(l2, cAccent, Color.WHITE); b2.setOnClickListener(v -> r2.run());
        Button b3 = actionBtn(l3, cCtrl, cInk); b3.setOnClickListener(v -> r3.run());
        r.addView(b1, new LinearLayout.LayoutParams(0, dp(40), 1f));
        r.addView(hspace(6));
        r.addView(b2, new LinearLayout.LayoutParams(0, dp(40), 1f));
        r.addView(hspace(6));
        r.addView(b3, new LinearLayout.LayoutParams(0, dp(40), 1f));
        return r;
    }

    private void showPerformanceDetailDialog() {
        JSONObject rm = lastRemoteJson;
        if (rm == null) {
            toast("暂无性能数据");
            return;
        }
        android.widget.ScrollView sv = new android.widget.ScrollView(this);
        LinearLayout box = new LinearLayout(this);
        box.setOrientation(LinearLayout.VERTICAL);
        box.setPadding(dp(18), dp(14), dp(18), dp(12));

        // CPU
        double cpuP = rm.isNull("cpu_pct") ? 0 : rm.optDouble("cpu_pct");
        StringBuilder cpuMeta = new StringBuilder();
        if (!rm.isNull("cpu_pct")) cpuMeta.append(String.format(Locale.US, "%.1f%%", cpuP));
        if (!rm.isNull("cpu_temp")) cpuMeta.append(String.format(Locale.US, " · %.0f°C", rm.optDouble("cpu_temp")));
        if (!rm.isNull("cpu_watts")) cpuMeta.append(String.format(Locale.US, " · %.1fW", rm.optDouble("cpu_watts")));
        if (!rm.isNull("cpu_mhz")) {
            double mhz = rm.optDouble("cpu_mhz");
            cpuMeta.append(mhz >= 1000 ? String.format(Locale.US, " · %.2f GHz", mhz / 1000.0) : String.format(Locale.US, " · %.0f MHz", mhz));
        }
        box.addView(detailSection("CPU", cpuMeta.length() == 0 ? "等待采样" : cpuMeta.toString(), (float) cpuP));
        JSONArray cores = rm.optJSONArray("cpu_cores");
        if (cores != null && cores.length() > 0) {
            box.addView(space(6));
            LinearLayout coreGrid = new LinearLayout(this);
            coreGrid.setOrientation(LinearLayout.VERTICAL);
            int cols = cores.length() > 8 ? 8 : Math.max(4, cores.length());
            int rows = (cores.length() + cols - 1) / cols;
            for (int r = 0; r < rows; r++) {
                LinearLayout row = new LinearLayout(this);
                row.setOrientation(LinearLayout.HORIZONTAL);
                for (int c = 0; c < cols; c++) {
                    int idx = r * cols + c;
                    if (idx >= cores.length()) {
                        row.addView(new View(this), new LinearLayout.LayoutParams(0, dp(22), 1f));
                    } else {
                        int val = Math.max(0, Math.min(100, cores.optInt(idx, 0)));
                        LinearLayout cell = new LinearLayout(this);
                        cell.setOrientation(LinearLayout.VERTICAL);
                        cell.setGravity(Gravity.CENTER_HORIZONTAL);
                        FrameLayout track = new FrameLayout(this);
                        track.setBackground(round(cTrack, 3));
                        View fill = new View(this);
                        fill.setBackground(round(MetricProgressView.colorForMetric(val, 0f, isDark), 3));
                        int fh = Math.max(dp(2), Math.round(dp(18) * (val / 100f)));
                        track.addView(fill, new FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, fh, Gravity.BOTTOM));
                        cell.addView(track, new LinearLayout.LayoutParams(dp(12), dp(18)));
                        row.addView(cell, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
                    }
                    if (c < cols - 1) row.addView(hspace(3));
                }
                coreGrid.addView(row);
                if (r < rows - 1) coreGrid.addView(space(4));
            }
            box.addView(coreGrid);
        }
        box.addView(space(10));

        // 内存
        double ramP = rm.isNull("ram_pct") ? 0 : rm.optDouble("ram_pct");
        String ramTxt = rm.isNull("ram_pct") ? "等待采样" : String.format(Locale.US, "%.1f%%", ramP);
        if (!rm.isNull("ram_used_mb") && !rm.isNull("ram_total_mb")) {
            ramTxt += String.format(Locale.US, " · %.1f / %.1f GB", rm.optDouble("ram_used_mb") / 1024.0, rm.optDouble("ram_total_mb") / 1024.0);
        }
        box.addView(detailSection("内存", ramTxt, (float) ramP));
        box.addView(space(10));

        // GPU
        double gpuP = rm.isNull("gpu_pct") ? 0 : rm.optDouble("gpu_pct");
        String gpuName = rm.optString("gpu_name", "").trim();
        StringBuilder gpuMeta = new StringBuilder();
        if (!rm.isNull("gpu_pct")) gpuMeta.append(String.format(Locale.US, "%.1f%%", gpuP));
        if (!rm.isNull("gpu_temp")) gpuMeta.append(String.format(Locale.US, " · %.0f°C", rm.optDouble("gpu_temp")));
        if (!rm.isNull("gpu_watts")) gpuMeta.append(String.format(Locale.US, " · %.1fW", rm.optDouble("gpu_watts")));
        if (!rm.isNull("vram_used_mb") && !rm.isNull("vram_total_mb") && rm.optDouble("vram_total_mb") > 0) {
            gpuMeta.append(String.format(Locale.US, " · 显存 %.1f / %.1f GB", rm.optDouble("vram_used_mb") / 1024.0, rm.optDouble("vram_total_mb") / 1024.0));
        }
        box.addView(detailSection(gpuName.isEmpty() ? "GPU" : ("GPU · " + gpuName), gpuMeta.length() == 0 ? "等待采样" : gpuMeta.toString(), (float) gpuP));
        box.addView(space(10));

        // 磁盘
        double diskAct = rm.isNull("disk_active_pct") ? 0 : rm.optDouble("disk_active_pct");
        String diskTxt = String.format(Locale.US, "活动 %.0f%% · 读 %s · 写 %s",
                diskAct, fmtRate(rm.optDouble("disk_read_bps", 0)), fmtRate(rm.optDouble("disk_write_bps", 0)));
        box.addView(detailSection("磁盘", diskTxt, (float) diskAct));
        box.addView(space(10));

        // 网络
        String netTxt = "↓ " + fmtRate(rm.optDouble("net_down_bps", 0)) + "  ·  ↑ " + fmtRate(rm.optDouble("net_up_bps", 0));
        box.addView(detailSection("网络", netTxt, -1f));

        // 供电
        if (!rm.isNull("battery_pct") || !rm.isNull("power_w")) {
            box.addView(space(10));
            String batTxt = rm.isNull("battery_pct") ? "AC 电源" : (rm.optInt("battery_pct") + "%" + (rm.optBoolean("charging") ? " 充电中" : " 电池供电"));
            if (!rm.isNull("power_w")) batTxt += String.format(Locale.US, " · 整机 %.1fW", rm.optDouble("power_w"));
            box.addView(detailSection("供电", batTxt, rm.isNull("battery_pct") ? -1f : (float) rm.optDouble("battery_pct")));
        }

        sv.addView(box);
        new AlertDialog.Builder(this, dialogTheme())
                .setTitle("电脑性能详情")
                .setView(sv)
                .setPositiveButton("关闭", null)
                .show();
    }

    private LinearLayout detailSection(String title, String value, float pct) {
        LinearLayout sec = new LinearLayout(this);
        sec.setOrientation(LinearLayout.VERTICAL);
        sec.setBackground(roundStroke(cCtrl, 12, cCtrlStroke));
        sec.setPadding(dp(12), dp(10), dp(12), dp(10));
        sec.addView(label(title, 12f, cDim, true));
        sec.addView(space(3));
        TextView valTv = label(value, 13.5f, cInk, true);
        valTv.setFontFeatureSettings("tnum");
        sec.addView(valTv);
        if (pct >= 0f) {
            sec.addView(space(6));
            MetricProgressView bar = new MetricProgressView(this, cTrack);
            bar.setValue(pct, MetricProgressView.colorForMetric(pct, 0f, isDark));
            sec.addView(bar, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(5)));
        }
        return sec;
    }

    private void styleSwitch(Switch s) {
        int[][] states = new int[][]{
                new int[]{android.R.attr.state_checked},
                new int[]{-android.R.attr.state_checked}
        };
        int trackChecked = Color.argb(0x99, Color.red(cAccent), Color.green(cAccent), Color.blue(cAccent));
        int thumbUnchecked = isDark ? Color.parseColor("#CBD5E1") : Color.parseColor("#FFFFFF");
        s.setThumbTintList(new android.content.res.ColorStateList(states, new int[]{cAccent, thumbUnchecked}));
        s.setTrackTintList(new android.content.res.ColorStateList(states, new int[]{trackChecked, cTrack}));
    }

    private Switch toggleRow(String txt, boolean val, java.util.function.Consumer<Boolean> cb) {
        Switch s = new Switch(this);
        s.setText(txt);
        s.setTextColor(cInk);
        s.setTextSize(13f);
        s.setChecked(val);
        s.setPadding(0, dp(6), 0, dp(6));
        styleSwitch(s);
        s.setOnCheckedChangeListener((b, ch) -> cb.accept(ch));
        return s;
    }

    private LinearLayout iconActionBtn(int iconRes, String txt, int bg, int fg, int iconTint) {
        LinearLayout ll = new LinearLayout(this);
        ll.setOrientation(LinearLayout.HORIZONTAL);
        ll.setGravity(Gravity.CENTER);
        ll.setBackground(round(bg, 13));
        ll.setPadding(dp(10), dp(6), dp(10), dp(6));
        ImageView ic = new ImageView(this);
        ic.setImageResource(iconRes);
        ic.setColorFilter(iconTint);
        ll.addView(ic, new LinearLayout.LayoutParams(dp(16), dp(16)));
        TextView tv = label(txt, 12f, fg, true);
        tv.setSingleLine(true);
        LinearLayout.LayoutParams tlp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        tlp.leftMargin = dp(5);
        ll.addView(tv, tlp);
        attachPressScale(ll);
        return ll;
    }

    private LinearLayout iconTileBtn(int iconRes, String txt, int bg, int fg, int iconTint) {
        LinearLayout ll = new LinearLayout(this);
        ll.setOrientation(LinearLayout.VERTICAL);
        ll.setGravity(Gravity.CENTER);
        ll.setBackground(roundStroke(bg, 14, cCtrlStroke));
        ll.setPadding(dp(4), dp(8), dp(4), dp(8));
        ImageView ic = new ImageView(this);
        ic.setImageResource(iconRes);
        ic.setColorFilter(iconTint);
        ll.addView(ic, new LinearLayout.LayoutParams(dp(20), dp(20)));
        TextView tv = label(txt, 11f, fg, true);
        tv.setSingleLine(true);
        LinearLayout.LayoutParams tlp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        tlp.topMargin = dp(4);
        ll.addView(tv, tlp);
        attachPressScale(ll);
        return ll;
    }

    private FrameLayout circleIconBtn(int iconRes, int sizeDp, int bg, int iconTint) {
        FrameLayout fl = new FrameLayout(this);
        fl.setBackground(roundStroke(bg, sizeDp / 2, cCtrlStroke));
        ImageView ic = new ImageView(this);
        ic.setImageResource(iconRes);
        ic.setColorFilter(iconTint);
        int is = Math.round(sizeDp * 0.48f);
        fl.addView(ic, new FrameLayout.LayoutParams(dp(is), dp(is), Gravity.CENTER));
        fl.setLayoutParams(new LinearLayout.LayoutParams(dp(sizeDp), dp(sizeDp)));
        attachPressScale(fl);
        return fl;
    }

    private Button actionBtn(String txt, int bg, int fg) {
        Button b = new Button(this);
        b.setAllCaps(false);
        b.setText(txt);
        b.setTextSize(12.5f);
        b.setTextColor(fg);
        b.setBackground(round(bg, 13));
        b.setPadding(dp(10), dp(6), dp(10), dp(6));
        attachPressScale(b);
        return b;
    }

    private EditText edit(String val, String hint, int inputType) {
        EditText e = new EditText(this);
        e.setText(val);
        e.setHint(hint);
        e.setTextColor(cInk);
        e.setHintTextColor(cDim);
        e.setTextSize(13f);
        e.setInputType(inputType);
        e.setBackground(roundStroke(cCtrl, 12, cCtrlStroke));
        e.setPadding(dp(12), dp(10), dp(12), dp(10));
        return e;
    }

    private TextView label(String txt, float sp, int col, boolean bold) {
        TextView t = new TextView(this);
        t.setText(txt);
        t.setTextSize(sp);
        t.setTextColor(col);
        if (bold) t.setTypeface(Typeface.DEFAULT_BOLD);
        return t;
    }

    private GradientDrawable round(int color, int radiusDp) {
        GradientDrawable d = new GradientDrawable();
        d.setColor(color);
        d.setCornerRadius(dp(radiusDp));
        return d;
    }

    private GradientDrawable roundStroke(int color, int radiusDp, int strokeColor) {
        GradientDrawable d = new GradientDrawable();
        d.setColor(color);
        d.setCornerRadius(dp(radiusDp));
        d.setStroke(dp(1), strokeColor);
        return d;
    }

    private View space(int dpH) {
        View v = new View(this);
        v.setLayoutParams(new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(dpH)));
        return v;
    }

    private View hspace(int dpW) {
        View v = new View(this);
        v.setLayoutParams(new LinearLayout.LayoutParams(dp(dpW), 1));
        return v;
    }

    private int dp(int v) {
        return Math.round(v * getResources().getDisplayMetrics().density);
    }

    private int parseIntOr(String s, int def) {
        try { return Integer.parseInt(s); } catch (Throwable e) { return def; }
    }

    private void applyExcludeFromRecents(boolean hide) {
        try {
            android.app.ActivityManager am = (android.app.ActivityManager) getSystemService(Context.ACTIVITY_SERVICE);
            if (am == null) return;
            java.util.List<android.app.ActivityManager.AppTask> tasks = am.getAppTasks();
            if (tasks != null) {
                for (android.app.ActivityManager.AppTask t : tasks) {
                    if (t != null) t.setExcludeFromRecents(hide);
                }
            }
        } catch (Throwable ignored) {}
    }

    private void refreshNotifAppsCountLabel() {
        if (notifAppsBtn != null) {
            notifAppsBtn.setText("选择镜像通知应用（已选 " + prefs.getNotifAllowedPkgs().size() + " 个）");
        }
    }

    private void showNormalKeepAliveDialog() {
        boolean bat = KeepAliveHelper.isIgnoringBatteryOptimizations(this);
        boolean nl = KeepAliveHelper.isNotificationListenerEnabled(this);
        boolean wd = KeepAliveHelper.isWatchdogScheduled(this);
        LinearLayout box = new LinearLayout(this);
        box.setOrientation(LinearLayout.VERTICAL);
        box.setPadding(dp(18), dp(12), dp(18), dp(8));

        box.addView(label("无需 Root 或 Shizuku，完成以下配置即可大幅降低被杀后台概率：", 12f, cDim, false));
        box.addView(space(10));

        Button b1 = actionBtn((bat ? "✓ " : "○ ") + "1. 忽略电池优化（Doze 白名单）", bat ? cCtrl : cAccentSoft, bat ? cGreen : cAccentText);
        b1.setOnClickListener(v -> KeepAliveHelper.requestIgnoreBatteryOptimizations(this));
        box.addView(b1, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(40)));
        box.addView(space(6));

        Button b2 = actionBtn((nl ? "✓ " : "○ ") + "2. 开启通知监听（系统级保活与镜像）", nl ? cCtrl : cAccentSoft, nl ? cGreen : cAccentText);
        b2.setOnClickListener(v -> {
            try { startActivity(new Intent(Settings.ACTION_NOTIFICATION_LISTENER_SETTINGS)); } catch (Throwable ignored) {}
        });
        box.addView(b2, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(40)));
        box.addView(space(6));

        Button b3 = actionBtn("3. 允许自启动 / 关联启动（厂商设置）", cCtrl, cInk);
        b3.setOnClickListener(v -> KeepAliveHelper.openOemAutoStartSettings(this));
        box.addView(b3, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(40)));
        box.addView(space(8));

        TextView wdTv = label((wd ? "✓ " : "○ ") + "4. 系统定时守护任务（约 15 分钟自动巡检恢复）", 12f, wd ? cGreen : cAmber, true);
        box.addView(wdTv);
        box.addView(space(6));

        TextView tipTv = label("5. 在系统最近任务界面下拉锁定「灵屿互联」卡片；若开启了上方「隐藏最近任务卡片」，请先关闭以便加锁。", 11.5f, cDim, false);
        box.addView(tipTv);

        new AlertDialog.Builder(this, dialogTheme())
                .setTitle("普通用户保活向导")
                .setView(box)
                .setPositiveButton("刷新并启用守护", (d, w) -> {
                    KeepAliveHelper.scheduleWatchdog(this);
                    if (KeepAliveHelper.isNotificationListenerEnabled(this)) {
                        KeepAliveHelper.requestRebindNotificationListener(this);
                    }
                    if (normalKeepAliveTv != null) normalKeepAliveTv.setText(KeepAliveHelper.summaryLine(this));
                    toast("已刷新定时守护 ✓");
                })
                .setNegativeButton("关闭", null)
                .show();
    }

    private String formatDpiLabel(float sens) {
        return String.format(Locale.US, "%.1fx", sens);
    }

    private void toast(String msg) {
        try { Toast.makeText(this, msg, Toast.LENGTH_SHORT).show(); } catch (Throwable ignored) {}
    }
}
