package com.auraisle.companion;

import android.animation.LayoutTransition;
import android.app.Activity;
import android.app.AlertDialog;
import android.app.Dialog;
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
import android.os.SystemClock;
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
import android.view.WindowManager;
import android.view.animation.DecelerateInterpolator;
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
    private static final int TAB_AUDIO = 3;
    private static final int TAB_REMOTE = 4;
    private static final int TAB_COUNT = 5;

    private static final int REQ_PICK_FILES = 2001;
    private static final int REQ_SHIZUKU_PERM = 2002;
    private static final int REQ_QR_SCAN = 2003;
    private static final int REQ_PICK_IMAGE = 2004;
    private static final int REQ_CAMERA_CAPTURE = 2005;
    private static final int REQ_MEDIA_PERM = 2006;
    private static final int REQ_QR_TYPE_TO_PC = 2007;
    private static final int REQ_AUDIO_PROJ = 2008;
    private static final int REQ_AUDIO_MIC = 2009;
    private static final int REQ_AUDIO_ALIGN = 2010;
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
            try {
                if (w.peekDecorView() == null) w.getDecorView();
                w.setDecorFitsSystemWindows(false);
                WindowInsetsController ctrl = w.getInsetsController();
                if (ctrl != null) {
                    int mask = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS
                            | WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS;
                    ctrl.setSystemBarsAppearance(lightBars ? mask : 0, mask);
                }
            } catch (Throwable ignored) {}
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
    private TextView activePcChip;
    private TextView statusBadge;
    private final java.util.Set<String> selectedSharePcKeys = new java.util.LinkedHashSet<>();
    private Button shareTargetBtn;

    // 摇一摇隔空击掌传感器
    private SensorManager accelMgr;
    private Sensor accelSensor;
    private boolean shakeRegistered = false;
    private long lastShakeAt = 0L;

    private boolean autoScannedOnce = false;
    private boolean scanning = false;
    private long lastRoamAtMs = 0L;
    private boolean pcScreenLocked = false;
    private boolean pcHangupActive = false;
    private boolean pcUnlockHelperReady = false;
    private LinearLayout pcLockBanner;
    private View pwrHangupTile, pwrUnlockTile;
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
    private TextView savedPcsCountTv;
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
    private TextView petStateBadge, petStatsBadge, petGameBadge;
    private Button petSleepBtn, petTravelBtn;
    private boolean currentPetSleeping = false;
    private boolean currentPetOnPhone = false;
    private TextView pomoTimeTv, pomoPhaseTv;
    private MetricProgressView pomoBar;
    private Button pomoToggleBtn, pomoStopBtn;
    private TextView waterValTv;
    private MetricProgressView waterBar;
    private LinearLayout todoListBox;

    // Audio Tab
    private LinearLayout audioEmptyCard, audioContentWrap;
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
    private LinearLayout brightCard;
    private RelativeCapsuleSliderView brightSlider;
    private long lastVolSendAt = 0L;
    private long lastBrightSendAt = 0L;
    private Runnable pendingVolRunnable;
    private Runnable pendingBrightRunnable;
    private LinearLayout macroPresetRow, macroKeysRow;
    private Button trustBtn;
    private TextView aiHeaderBadge;
    private Button aiDoneAlarmBtn, aiQuotaRefreshBtn;
    private EditText activeAiPromptEt;
    private static final int REQ_AI_VOICE = 7801;
    private LinearLayout aiConflictBox, aiFleetBox, aiQuotaBox, askListBox;
    private String lastQuotasSig = "";
    private boolean aiQuotasExpanded = false;
    private TextView aiConflictTv;
    private TouchpadView touchpadView;
    private LinearLayout inlineTouchpadBody;
    private Switch inlineTouchpadSwitch;
    private TextView audioBadgeTv, audioOffsetTv, audioStatsTv, audioSyncedHeaderTv, audioMediaDiagTv, audioAlignResultTv;
    private TextView audioHeaderTitleTv;
    private TextView audioSongTitleTv, audioSongSubTv, audioSongLyricTv, audioSongLyricSubTv;
    private FrameLayout audioHeroWrap, audioSongPlayWrap;
    private MusicIslandBgView audioIslandBg;
    private SaltVectorIconView audioSongPrevIv, audioSongPlayIv, audioSongNextIv;
    private Button audioMixerBtn;
    private MusicIslandWaveProgressView audioWaveProgress;
    private RelativeCapsuleSliderView audioPcVolSlider, audioLocalVolSlider;
    private boolean audioPcMutedNow = false;
    private int audioPcVolPct = 50;
    private long pcVolDraggingUntilMs = 0L;
    private android.widget.ImageView audioSongCoverIv;
    private LinearLayout audioSongBox;
    private LinearLayout audioAdvBody;
    private TextView audioAdvSummaryTv;
    private boolean audioAdvExpanded = false;
    private TextView auraToastTv;
    private TextView clipBgStatusTv;
    private FrameLayout.LayoutParams auraToastLp;
    private final Runnable hideAuraToastTask = () -> {
        if (auraToastTv != null) {
            auraToastTv.animate().alpha(0f).translationY(-dp(10)).setDuration(180)
                    .withEndAction(() -> auraToastTv.setVisibility(View.GONE)).start();
        }
    };
    private LinearLayout audioSyncedListBox;
    private Button audioListenBtn, audioShareBtn, audioCodecF32Btn, audioCodecPcmBtn, audioCodecAdpcmBtn;
    private Button audioBuf35Btn, audioBuf55Btn, audioBuf90Btn, audioCalPulseBtn, audioAutoAlignBtn;
    private Button audioFecBtn, audioSrcAppBtn, audioSysFxBtn;
    private long lastValidSongSeenMs = 0L;
    private TextView audioProfileTv;
    private Button[] audioRoleBtns = new Button[SoundProcessor.ROLE_MAX + 1];
    private Button[] audioEqBtns = new Button[6];
    private android.widget.SeekBar audioOffsetSeek;
    private String lastAudioSongCoverHash = "";
    private volatile String loadingAudioSongCoverHash = "";
    private String lastAudioSongTrackKey = "";
    private boolean audioMusicStyled = false;
    private MusicThemeExtractor.Palette audioCurPalette = MusicThemeExtractor.defaultPalette();
    private boolean lastCalPulseActive = false;
    private long audioVolDraggingUntilMs = 0L;
    private long roleTapHoldUntilMs = 0L;
    private long lastVolPostMs = 0L;
    private JSONArray lastSyncedAudioDevices;
    private String lastAudioDevicesSig = "";
    private boolean lastAudioAnyActive = false;
    private boolean lastPcAudioOffer = false;
    private int pendingAudioShareMode = 0; // 1 = system, 2 = mic
    private String[] pendingAudioPcKeys = new String[0];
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
    private boolean activityResumed = false;
    private FrameLayout rootFrame;
    private LinearLayout urlBannerView;
    private TextView urlBannerText;
    private Button urlBannerActionBtn;
    private Runnable dismissUrlBannerTask;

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
            } else if (AuraForegroundService.ACTION_LINKS_CHANGED.equals(act)) {
                int cnt = AuraForegroundService.getConnectedPcCount();
                statusBadge.setText(formatStatusBadge(cnt > 0, false));
                statusBadge.setTextColor(cnt > 0 ? cGreen : (prefs.hasConnection() ? cAmber : cDim));
                lastSavedPcsSig = "";
                refreshPairedBanner();
                refreshSavedPcsUi();
            } else if (AudioSyncService.ACTION_AUDIO_STATE.equals(act)
                    || AudioShareCaptureService.ACTION_UPLINK_STATE.equals(act)) {
                updateSongCardFromJson(AuraForegroundService.getActiveRemoteMedia(prefs), lastPcAudioOffer);
                refreshAudioSyncUi();
            } else if (AudioShareCaptureService.ACTION_ROOT_CAPTURE_FALLBACK.equals(act)) {
                String[] fbKeys = intent.getStringArrayExtra(AudioShareCaptureService.EXTRA_PC_KEYS);
                pendingAudioPcKeys = fbKeys == null ? new String[0] : fbKeys;
                pendingAudioShareMode = 1;
                toast("Root 免弹窗内录不可用，已切换系统授权");
                if (Build.VERSION.SDK_INT >= 29) {
                    try {
                        android.media.projection.MediaProjectionManager mpm =
                                (android.media.projection.MediaProjectionManager) getSystemService(MEDIA_PROJECTION_SERVICE);
                        if (mpm != null) startActivityForResult(mpm.createScreenCaptureIntent(), REQ_AUDIO_PROJ);
                    } catch (Throwable e) {
                        pendingAudioShareMode = 0;
                        toast("无法拉起系统音频捕获：" + e.getMessage());
                    }
                }
            } else if (AuraForegroundService.ACTION_URL_HANDOFF.equals(act)) {
                String url = intent.getStringExtra(AuraForegroundService.EXTRA_URL);
                String from = intent.getStringExtra(AuraForegroundService.EXTRA_FROM);
                boolean autoOpen = intent.getBooleanExtra(AuraForegroundService.EXTRA_AUTO_OPEN, false);
                if (url != null && !url.isEmpty()) {
                    if (autoOpen && activityResumed) {
                        try {
                            Intent view = new Intent(Intent.ACTION_VIEW, Uri.parse(url));
                            view.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
                            startActivity(view);
                        } catch (Throwable ignored) {}
                    }
                    String host = url;
                    try {
                        String h = Uri.parse(url).getHost();
                        if (h != null && !h.isEmpty()) host = h;
                    } catch (Throwable ignored) {}
                    String label = "继续在手机打开 · " + (from != null && !from.isEmpty() ? from : "电脑") + " (" + host + ")";
                    showUrlHandoffBanner(label, "打开", () -> {
                        try {
                            Intent view = new Intent(Intent.ACTION_VIEW, Uri.parse(url));
                            view.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
                            startActivity(view);
                        } catch (Throwable ignored) {}
                    });
                }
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
            cTopTintStart = Color.parseColor("#BA090C12");
            cTopTintEnd = Color.parseColor("#3E090C12");
            cDockTintTop = Color.parseColor("#6A1F2735");
            cDockTintBot = Color.parseColor("#8210151E");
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
            cTopTintStart = Color.parseColor("#CAEDF1F7");
            cTopTintEnd = Color.parseColor("#44EDF1F7");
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
            else if (i == TAB_AUDIO) buildAudioTab(box);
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
        headerBar.setPadding(dp(16), dp(12), dp(14), dp(8));

        // 标题永不折行：固定 WRAP_CONTENT + singleLine
        TextView title = label("灵屿互联", 18.5f, cInk, true);
        title.setSingleLine(true);
        title.setMaxLines(1);
        LinearLayout.LayoutParams titleLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT
        );
        titleLp.rightMargin = dp(8);
        headerBar.addView(title, titleLp);

        LinearLayout rightChips = new LinearLayout(this);
        rightChips.setOrientation(LinearLayout.HORIZONTAL);
        rightChips.setGravity(Gravity.END | Gravity.CENTER_VERTICAL);

        activePcChip = label(formatActivePcChipLabel(), 10.5f, cAccentText, true);
        activePcChip.setSingleLine(true);
        activePcChip.setEllipsize(TextUtils.TruncateAt.END);
        activePcChip.setMaxWidth(dp(152));
        activePcChip.setBackground(round(isDark ? Color.argb(0x66, 0x1F, 0x29, 0x3B) : Color.argb(0xCC, 0xFF, 0xFF, 0xFF), 14));
        activePcChip.setPadding(dp(9), dp(4), dp(9), dp(4));
        activePcChip.setVisibility(prefs.getSavedPcs().isEmpty() ? View.GONE : View.VISIBLE);
        activePcChip.setOnClickListener(v -> showActivePcPickerDialog());
        attachPressScale(activePcChip);
        LinearLayout.LayoutParams pcLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT
        );
        pcLp.rightMargin = dp(6);
        rightChips.addView(activePcChip, pcLp);

        statusBadge = label(formatStatusBadge(prefs.hasConnection(), false), 10.5f, prefs.hasConnection() ? cGreen : cDim, true);
        statusBadge.setSingleLine(true);
        statusBadge.setBackground(round(isDark ? Color.argb(0x66, 0x1F, 0x29, 0x3B) : Color.argb(0xCC, 0xFF, 0xFF, 0xFF), 14));
        statusBadge.setPadding(dp(8), dp(4), dp(8), dp(4));
        statusBadge.setOnClickListener(v -> showQuickSwitcherDialog());
        attachPressScale(statusBadge);
        rightChips.addView(statusBadge);

        headerBar.addView(rightChips, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));

        topBarWrap.addView(headerBar, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.TOP
        ));

        // 3) Liquid Glass 2.0 光学折射可拖动悬浮玻璃底栏（5 Tab：连接 · 快传 · 灵岛 · 音频 · 遥控）
        dockWrap = new DraggableGlassDockView(
                this,
                dp(27),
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
                new String[]{"连接", "快传", "灵岛", "音频", "遥控"},
                new int[]{R.drawable.ic_tab_connect, R.drawable.ic_tab_share, R.drawable.ic_tab_island, R.drawable.ic_tab_audio, R.drawable.ic_tab_remote}
        );
        dockWrap.setBlurTarget(blurTarget);
        dockWrap.setOnDockListener(new DraggableGlassDockView.OnDockListener() {
            @Override
            public void onDockScrub(float pagePos) {
                // 底栏拖动不强行绑定页面滚动：页面保持静止，松手后才平稳切页
                blurTarget.invalidateWithConsumers();
            }

            @Override
            public void onDockRelease(int targetIndex, float pageVelocity) {
                pager.setCurrentPage(targetIndex, true);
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
                if (!dockWrap.isDragging()) {
                    dockWrap.setVisualPosition(pagePos);
                }
                blurTarget.invalidateWithConsumers();
            }

            @Override
            public void onPageSelected(int index) {
                pager.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
                dockWrap.pulseTabIcon(index);
                onTabActivated(index);
            }
        });

        final FrameLayout frame = new FrameLayout(this);
        this.rootFrame = frame;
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

        auraToastTv = label("", 12f, cInk, true);
        auraToastTv.setBackground(round(isDark ? 0xF0182233 : 0xF5FFFFFF, 18));
        auraToastTv.setPadding(dp(16), dp(9), dp(16), dp(9));
        auraToastTv.setMaxLines(2);
        auraToastTv.setEllipsize(TextUtils.TruncateAt.END);
        auraToastTv.setGravity(Gravity.CENTER);
        auraToastTv.setVisibility(View.GONE);
        auraToastTv.setAlpha(0f);
        auraToastLp = new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT,
                Gravity.TOP | Gravity.CENTER_HORIZONTAL
        );
        auraToastLp.topMargin = dp(68);
        auraToastLp.leftMargin = dp(20);
        auraToastLp.rightMargin = dp(20);
        frame.addView(auraToastTv, auraToastLp);

        int dockW = Math.min(dp(286), Math.max(dp(248), getResources().getDisplayMetrics().widthPixels - dp(64)));
        final FrameLayout.LayoutParams dockLp = new FrameLayout.LayoutParams(
                dockW, dp(54), Gravity.BOTTOM | Gravity.CENTER_HORIZONTAL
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
                    topBarLp.height = topInset + dp(60);
                    topBarWrap.requestLayout();
                    headerBar.setPadding(dp(20), topInset + dp(6), dp(16), dp(6));
                    if (auraToastLp != null) {
                        auraToastLp.topMargin = topInset + dp(64);
                        if (auraToastTv != null) auraToastTv.requestLayout();
                    }
                    dockLp.bottomMargin = bottomInset + dp(16);
                    dockWrap.requestLayout();
                    int scrollTop = topInset + dp(66);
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
            f.addAction(AuraForegroundService.ACTION_LINKS_CHANGED);
            f.addAction(AuraForegroundService.ACTION_URL_HANDOFF);
            f.addAction(AudioSyncService.ACTION_AUDIO_STATE);
            f.addAction(AudioShareCaptureService.ACTION_UPLINK_STATE);
            f.addAction(AudioShareCaptureService.ACTION_ROOT_CAPTURE_FALLBACK);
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
                        else if (p == TAB_ISLAND || p == TAB_REMOTE || p == TAB_AUDIO) refreshRemoteAsync();
                        if (p == TAB_AUDIO || AudioSyncService.getLiveState().active || AudioShareCaptureService.getLiveState().active) {
                            refreshAudioStatusAsync();
                        }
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
            initialTab = TAB_CONNECT;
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

    private String formatActivePcChipLabel() {
        String nm = prefs.getPcName();
        if (nm == null || nm.trim().isEmpty()) nm = "电脑";
        nm = nm.trim();
        if (nm.length() > 11) nm = nm.substring(0, 11) + "…";
        return nm + " ▾";
    }

    private void refreshActivePcChip() {
        if (activePcChip == null) return;
        java.util.List<Prefs.SavedPc> pcs = prefs.getSavedPcs();
        activePcChip.setVisibility(pcs.isEmpty() ? View.GONE : View.VISIBLE);
        activePcChip.setText(formatActivePcChipLabel());
    }

    private interface PcPickCallback {
        void onPick(Prefs.SavedPc pc);
    }

    private void presentThemedSheet(final Dialog dlg, final View sheetBody) {
        dlg.requestWindowFeature(Window.FEATURE_NO_TITLE);
        dlg.setCanceledOnTouchOutside(true);
        Window win = dlg.getWindow();
        if (win != null) {
            win.setBackgroundDrawable(new ColorDrawable(Color.TRANSPARENT));
            win.setDimAmount(0.52f);
            win.addFlags(WindowManager.LayoutParams.FLAG_DIM_BEHIND);
            win.setNavigationBarColor(Color.TRANSPARENT);
            if (Build.VERSION.SDK_INT >= 30) {
                win.setDecorFitsSystemWindows(false);
            }
            win.getDecorView().setPadding(0, 0, 0, 0);
        }
        FrameLayout outer = new FrameLayout(this);
        outer.setPadding(dp(12), dp(12), dp(12), dp(14) + lastBottomInset);
        outer.addView(sheetBody, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT
        ));
        dlg.setContentView(outer, new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT
        ));
        dlg.show();
        if (win != null) {
            win.getDecorView().setPadding(0, 0, 0, 0);
            WindowManager.LayoutParams lp = win.getAttributes();
            lp.width = WindowManager.LayoutParams.MATCH_PARENT;
            lp.height = WindowManager.LayoutParams.WRAP_CONTENT;
            lp.gravity = Gravity.BOTTOM;
            win.setAttributes(lp);
            win.setLayout(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        }
        sheetBody.setTranslationY(dp(36));
        sheetBody.setAlpha(0f);
        sheetBody.animate().translationY(0f).alpha(1f).setDuration(200L)
                .setInterpolator(new DecelerateInterpolator()).start();
    }

    private LinearLayout newThemedSheetBody(String titleText, String subtitleText, final Dialog dlg) {
        LinearLayout sheet = new LinearLayout(this);
        sheet.setOrientation(LinearLayout.VERTICAL);
        sheet.setPadding(dp(18), dp(10), dp(18), dp(18));
        sheet.setBackground(round(cCard, 24));

        View handle = new View(this);
        handle.setBackground(round(Color.argb(isDark ? 68 : 44, Color.red(cDim), Color.green(cDim), Color.blue(cDim)), 4));
        LinearLayout.LayoutParams hLp = new LinearLayout.LayoutParams(dp(36), dp(4));
        hLp.gravity = Gravity.CENTER_HORIZONTAL;
        hLp.bottomMargin = dp(12);
        sheet.addView(handle, hLp);

        LinearLayout hdr = new LinearLayout(this);
        hdr.setOrientation(LinearLayout.HORIZONTAL);
        hdr.setGravity(Gravity.CENTER_VERTICAL);
        LinearLayout titleCol = new LinearLayout(this);
        titleCol.setOrientation(LinearLayout.VERTICAL);
        titleCol.addView(label(titleText, 17f, cInk, true));
        if (subtitleText != null && !subtitleText.isEmpty()) {
            TextView sub = label(subtitleText, 12f, cDim, false);
            LinearLayout.LayoutParams subLp = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT
            );
            subLp.topMargin = dp(2);
            titleCol.addView(sub, subLp);
        }
        hdr.addView(titleCol, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));

        TextView closeBtn = label("×", 20f, cDim, true);
        closeBtn.setGravity(Gravity.CENTER);
        closeBtn.setBackground(round(cCtrl, 16));
        closeBtn.setOnClickListener(v -> dlg.dismiss());
        attachPressScale(closeBtn);
        hdr.addView(closeBtn, new LinearLayout.LayoutParams(dp(32), dp(32)));
        LinearLayout.LayoutParams hdrLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT
        );
        hdrLp.bottomMargin = dp(14);
        sheet.addView(hdr, hdrLp);
        return sheet;
    }

    private void showPcCardPickerDialog(String titleText, String subtitleText,
                                        final java.util.List<Prefs.SavedPc> pcs,
                                        String currentKey, String activeBadge,
                                        final PcPickCallback cb) {
        final Dialog dlg = new Dialog(this);
        LinearLayout sheet = newThemedSheetBody(titleText, subtitleText, dlg);

        ScrollView scroller = new ScrollView(this);
        scroller.setVerticalScrollBarEnabled(false);
        LinearLayout list = new LinearLayout(this);
        list.setOrientation(LinearLayout.VERTICAL);
        int activeFill = Color.argb(isDark ? 42 : 28, Color.red(cAccent), Color.green(cAccent), Color.blue(cAccent));
        for (int i = 0; i < pcs.size(); i++) {
            final Prefs.SavedPc pc = pcs.get(i);
            boolean cur = currentKey != null && currentKey.equals(pc.stableKey());

            LinearLayout row = new LinearLayout(this);
            row.setOrientation(LinearLayout.HORIZONTAL);
            row.setGravity(Gravity.CENTER_VERTICAL);
            row.setPadding(dp(12), dp(12), dp(12), dp(12));
            row.setBackground(round(cur ? activeFill : cCtrl, 16));

            FrameLayout badge = new FrameLayout(this);
            badge.setBackground(round(cur ? cAccent : (isDark ? Color.parseColor("#2A3344") : Color.parseColor("#E6ECF5")), 14));
            SaltVectorIconView ico = new SaltVectorIconView(this, SaltVectorIconView.KIND_LAPTOP, cur ? Color.WHITE : cInk);
            ico.setPadding(dp(11), dp(11), dp(11), dp(11));
            badge.addView(ico, new FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
            View dot = new View(this);
            dot.setBackground(roundStroke(cur || pc.syncEnabled ? cGreen : cDim, 6, cCard));
            FrameLayout.LayoutParams dotLp = new FrameLayout.LayoutParams(dp(11), dp(11), Gravity.BOTTOM | Gravity.END);
            dotLp.rightMargin = dp(1);
            dotLp.bottomMargin = dp(1);
            badge.addView(dot, dotLp);
            LinearLayout.LayoutParams bLp = new LinearLayout.LayoutParams(dp(42), dp(42));
            bLp.rightMargin = dp(12);
            row.addView(badge, bLp);

            LinearLayout info = new LinearLayout(this);
            info.setOrientation(LinearLayout.VERTICAL);
            TextView nmTv = label(pc.name, 14.5f, cInk, true);
            nmTv.setSingleLine(true);
            nmTv.setEllipsize(TextUtils.TruncateAt.END);
            info.addView(nmTv);

            String meta = pc.host + ":" + pc.port + (pc.syncEnabled ? " · 实时同步" : " · 已信任");
            TextView metaTv = label(meta, 11.5f, cDim, false);
            metaTv.setTypeface(Typeface.MONOSPACE);
            metaTv.setSingleLine(true);
            metaTv.setEllipsize(TextUtils.TruncateAt.END);
            LinearLayout.LayoutParams mLp = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT
            );
            mLp.topMargin = dp(2);
            info.addView(metaTv, mLp);
            row.addView(info, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));

            TextView pill = label(cur ? activeBadge : "切换", 11f, cur ? contrastOn(cAccent) : cInk, true);
            pill.setPadding(dp(10), dp(5), dp(10), dp(5));
            pill.setBackground(round(cur ? cAccent : (isDark ? Color.parseColor("#334155") : Color.parseColor("#DDE4F0")), 12));
            LinearLayout.LayoutParams pLp = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT
            );
            pLp.leftMargin = dp(8);
            row.addView(pill, pLp);

            row.setOnClickListener(v -> {
                dlg.dismiss();
                if (cb != null) cb.onPick(pc);
            });
            attachPressScale(row);
            LinearLayout.LayoutParams rLp = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT
            );
            if (i > 0) rLp.topMargin = dp(8);
            list.addView(row, rLp);
        }
        scroller.addView(list);
        int maxH = dp(Math.min(360, pcs.size() * 78));
        sheet.addView(scroller, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, maxH));
        presentThemedSheet(dlg, sheet);
    }

    private void showActivePcPickerDialog() {
        java.util.List<Prefs.SavedPc> pcs = prefs.getSavedPcs();
        if (pcs.isEmpty()) { toast("暂无已配对电脑"); return; }
        String activeKey = AuraClient.Endpoint.fromPrefs(prefs).key;
        showPcCardPickerDialog(
                "切换控制电脑",
                "共 " + pcs.size() + " 台已配对 · 点选设为当前主控",
                pcs,
                activeKey,
                "主控中",
                pick -> {
                    prefs.switchToSavedPc(pick);
                    lastAsksSig = "";
                    lastTodosSig = "";
                    lastFleetSig = "";
                    firstRemoteLoaded = false;
                    refreshActivePcChip();
                    refreshPairedBanner();
                    refreshSavedPcsUi();
                    updateShareTargetButtonText();
                    if (statusBadge != null) {
                        statusBadge.setText(formatStatusBadge(true, false));
                        statusBadge.setTextColor(cGreen);
                    }
                    refreshStateAsync();
                    refreshRemoteAsync();
                    toast("已切换目标：" + pick.name);
                }
        );
    }

    private java.util.List<AuraClient.Endpoint> resolveShareTargets() {
        java.util.List<AuraClient.Endpoint> out = new ArrayList<>();
        java.util.List<Prefs.SavedPc> saved = prefs.getSavedPcs();
        if (!selectedSharePcKeys.isEmpty()) {
            for (Prefs.SavedPc pc : saved) {
                if (selectedSharePcKeys.contains(pc.stableKey())) {
                    AuraClient.Endpoint ep = AuraClient.Endpoint.fromSavedPc(prefs, pc);
                    if (ep.hasConnection()) out.add(ep);
                }
            }
        }
        if (out.isEmpty()) {
            AuraClient.Endpoint def = AuraClient.Endpoint.fromPrefs(prefs);
            if (def.hasConnection()) out.add(def);
        }
        return out;
    }

    private void updateShareTargetButtonText() {
        if (shareTargetBtn == null) return;
        java.util.List<Prefs.SavedPc> pcs = prefs.getSavedPcs();
        if (pcs.size() <= 1 || selectedSharePcKeys.isEmpty()) {
            String nm = prefs.getPcName().trim();
            if (nm.isEmpty()) nm = "当前电脑";
            shareTargetBtn.setText("目标：" + nm + (pcs.size() > 1 ? " ▾" : ""));
        } else {
            shareTargetBtn.setText("目标：已选 " + selectedSharePcKeys.size() + " 台电脑 ▾");
        }
    }

    private void showShareTargetsDialog() {
        java.util.List<Prefs.SavedPc> pcs = prefs.getSavedPcs();
        if (pcs.size() <= 1) { toast("仅有一台已配对电脑"); return; }
        String[] names = new String[pcs.size()];
        boolean[] checked = new boolean[pcs.size()];
        String curHost = prefs.getHost();
        int curPort = prefs.getPort();
        for (int i = 0; i < pcs.size(); i++) {
            Prefs.SavedPc p = pcs.get(i);
            names[i] = p.name + " (" + p.host + ")";
            checked[i] = selectedSharePcKeys.isEmpty()
                    ? (curHost.equals(p.host) && curPort == p.port)
                    : selectedSharePcKeys.contains(p.stableKey());
        }
        new AlertDialog.Builder(this, dialogTheme())
                .setTitle("选择文件/文字发送目标（可多选）")
                .setMultiChoiceItems(names, checked, (d, which, isChecked) -> checked[which] = isChecked)
                .setNeutralButton("全选所有电脑", (d, w) -> {
                    selectedSharePcKeys.clear();
                    for (Prefs.SavedPc p : pcs) selectedSharePcKeys.add(p.stableKey());
                    updateShareTargetButtonText();
                })
                .setPositiveButton("确定", (d, w) -> {
                    selectedSharePcKeys.clear();
                    for (int i = 0; i < pcs.size(); i++) {
                        if (checked[i]) selectedSharePcKeys.add(pcs.get(i).stableKey());
                    }
                    updateShareTargetButtonText();
                })
                .setNegativeButton("取消", null)
                .show();
    }

    private String formatStatusBadge(boolean connected, boolean offline) {
        if (!prefs.hasConnection()) return "○ 未连接";
        int cnt = AuraForegroundService.getConnectedPcCount();
        if (cnt >= 2) {
            return "● 已连" + cnt + "台";
        }
        if (offline && cnt == 0) return "○ 离线";
        boolean live = connected || cnt > 0;
        return (live ? "● 已连接" : "● 已配置");
    }

    /** 自动根据背景亮度选择高对比文字色（防止浅色动态主题强调色配白字难以辨认）。 */
    private int contrastOn(int bg) {
        int r = Color.red(bg), g = Color.green(bg), b = Color.blue(bg);
        double lum = 0.299 * r + 0.587 * g + 0.114 * b;
        return lum > 158.0 ? 0xFF0F172A : Color.WHITE;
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
                Button wolBtn = actionBtn("局域网唤醒当前电脑 (WoL)", cCtrl, cCyan);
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
        if (audioEmptyCard != null) audioEmptyCard.setVisibility(connected ? View.GONE : View.VISIBLE);
        if (audioContentWrap != null) audioContentWrap.setVisibility(connected ? View.VISIBLE : View.GONE);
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
        } else if (idx == TAB_AUDIO) {
            refreshAudioSyncUi();
            renderSyncedAudioDevices(lastSyncedAudioDevices);
            if (prefs.hasConnection()) {
                refreshAudioStatusAsync();
                refreshRemoteAsync();
            }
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

    private void showUrlHandoffBanner(String text, String actionLabel, final Runnable onAction) {
        if (rootFrame == null) return;
        main.post(() -> {
            if (urlBannerView == null) {
                LinearLayout bar = new LinearLayout(this);
                bar.setOrientation(LinearLayout.HORIZONTAL);
                bar.setGravity(Gravity.CENTER_VERTICAL);
                bar.setPadding(dp(12), dp(8), dp(8), dp(8));
                GradientDrawable bg = new GradientDrawable();
                bg.setColor(isDark ? Color.argb(242, 22, 30, 44) : Color.argb(246, 255, 255, 255));
                bg.setCornerRadius(dp(18));
                bar.setBackground(bg);
                bar.setElevation(0f);

                TextView tv = new TextView(this);
                tv.setTextColor(cInk);
                tv.setTextSize(12f);
                tv.setSingleLine(true);
                tv.setEllipsize(android.text.TextUtils.TruncateAt.END);
                LinearLayout.LayoutParams tlp = new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
                tlp.rightMargin = dp(8);
                bar.addView(tv, tlp);

                Button actBtn = new Button(this);
                actBtn.setAllCaps(false);
                actBtn.setTextSize(11.5f);
                actBtn.setTextColor(Color.WHITE);
                actBtn.setPadding(dp(10), 0, dp(10), 0);
                actBtn.setMinHeight(0);
                actBtn.setMinimumHeight(0);
                actBtn.setMinWidth(0);
                actBtn.setMinimumWidth(0);
                actBtn.setElevation(0f);
                actBtn.setStateListAnimator(null);
                GradientDrawable abg = new GradientDrawable();
                abg.setColor(cAccent);
                abg.setCornerRadius(dp(12));
                actBtn.setBackground(abg);
                bar.addView(actBtn, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, dp(28)));

                TextView closeTv = new TextView(this);
                closeTv.setText("×");
                closeTv.setTextSize(16f);
                closeTv.setTextColor(cDim);
                closeTv.setGravity(Gravity.CENTER);
                closeTv.setOnClickListener(v -> hideUrlHandoffBanner());
                bar.addView(closeTv, new LinearLayout.LayoutParams(dp(28), dp(28)));

                FrameLayout.LayoutParams lp = new FrameLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.TOP
                );
                lp.leftMargin = dp(14);
                lp.rightMargin = dp(14);
                lp.topMargin = Math.max(dp(10), lastTopInset) + dp(60);
                rootFrame.addView(bar, lp);
                urlBannerView = bar;
                urlBannerText = tv;
                urlBannerActionBtn = actBtn;
            } else {
                FrameLayout.LayoutParams lp = (FrameLayout.LayoutParams) urlBannerView.getLayoutParams();
                if (lp != null) {
                    lp.topMargin = Math.max(dp(10), lastTopInset) + dp(60);
                    urlBannerView.setLayoutParams(lp);
                }
                GradientDrawable bg = new GradientDrawable();
                bg.setColor(isDark ? Color.argb(242, 22, 30, 44) : Color.argb(246, 255, 255, 255));
                bg.setCornerRadius(dp(18));
                urlBannerView.setBackground(bg);
                urlBannerText.setTextColor(cInk);
            }
            urlBannerText.setText(text);
            urlBannerActionBtn.setText(actionLabel);
            urlBannerActionBtn.setOnClickListener(v -> {
                hideUrlHandoffBanner();
                if (onAction != null) onAction.run();
            });
            urlBannerView.setVisibility(View.VISIBLE);
            urlBannerView.bringToFront();
            if (dismissUrlBannerTask != null) main.removeCallbacks(dismissUrlBannerTask);
            dismissUrlBannerTask = this::hideUrlHandoffBanner;
            main.postDelayed(dismissUrlBannerTask, 12_000L);
        });
    }

    private void hideUrlHandoffBanner() {
        if (dismissUrlBannerTask != null) {
            main.removeCallbacks(dismissUrlBannerTask);
            dismissUrlBannerTask = null;
        }
        if (urlBannerView != null) {
            urlBannerView.setVisibility(View.GONE);
        }
    }

    @Override
    protected void onResume() {
        super.onResume();
        activityResumed = true;
        ShizukuClient.requestBinder(this);
        if (dockWrap != null) dockWrap.setSensorActive(true);
        if (audioIslandBg != null) audioIslandBg.setHostVisible(true);
        syncShakeSensor(true);
        if (touchpadView != null) {
            touchpadView.setSensitivity(prefs.getTouchpadSensitivity());
            touchpadView.setNaturalScroll(prefs.isNaturalScroll());
        }
        if (prefs.isServiceEnabled() && prefs.hasConnection() && !AuraForegroundService.isRunning()) {
            try { AuraForegroundService.start(this); } catch (Throwable ignored) {}
        }
        if (prefs.isBidirectionalClip() && prefs.hasConnection()) {
            try {
                startService(new Intent(this, AuraForegroundService.class).setAction(AuraForegroundService.ACTION_PUSH_CLIP));
            } catch (Throwable ignored) {}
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
        refreshAudioSyncUi();
        if (normalKeepAliveTv != null) {
            final String baseLine = KeepAliveHelper.summaryLine(this);
            normalKeepAliveTv.setText(baseLine);
            if (PrivilegeManager.hasCachedPrivilege()) {
                new Thread(() -> {
                    final String rootLine = PrivilegeManager.readKeepAliveDiagSummary(this);
                    main.post(() -> {
                        if (normalKeepAliveTv != null) normalKeepAliveTv.setText(baseLine + "\n" + rootLine);
                    });
                }, "aura-ka-diag").start();
            }
        }
        if (prefs.hasConnection()) {
            if (AuraForegroundService.getConnectedPcCount() == 0) {
                try { AuraForegroundService.start(this); } catch (Throwable ignored) {}
                tryAutoRoamIfOffline();
            }
            int p = pager.getCurrentPage();
            if (p == TAB_SHARE) refreshStateAsync();
            else if (p == TAB_AUDIO) {
                refreshAudioStatusAsync();
                refreshRemoteAsync();
            }
            else if (p == TAB_ISLAND || p == TAB_REMOTE) refreshRemoteAsync();
        } else if (!prefs.getSavedPcs().isEmpty()) {
            autoSeamlessConnectAsync();
        }
    }

    @Override
    public void onWindowFocusChanged(boolean hasFocus) {
        super.onWindowFocusChanged(hasFocus);
        if (hasFocus && prefs != null && prefs.isBidirectionalClip()) {
            final java.util.List<Prefs.SavedPc> targets = prefs.getSyncEnabledPcs();
            if (targets.isEmpty()) return;
            try {
                ClipboardManager cm = (ClipboardManager) getSystemService(CLIPBOARD_SERVICE);
                if (cm != null && cm.hasPrimaryClip() && cm.getPrimaryClip() != null && cm.getPrimaryClip().getItemCount() > 0) {
                    ClipData.Item item = cm.getPrimaryClip().getItemAt(0);
                    Uri uri = item.getUri();
                    if (uri != null) {
                        boolean isImg = cm.getPrimaryClip().getDescription() != null
                                && cm.getPrimaryClip().getDescription().hasMimeType("image/*");
                        if (!isImg) {
                            String mime = getContentResolver().getType(uri);
                            isImg = mime != null && mime.startsWith("image/");
                        }
                        if (isImg) {
                            final String uKey = uri.toString();
                            if (!uKey.equals(lastFocusedClip)) {
                                lastFocusedClip = uKey;
                                final Uri fUri = uri;
                                new Thread(() -> {
                                    AuraClient.EncodedImage enc = AuraClient.prepareClipboardImage(getContentResolver(), fUri);
                                    if (enc == null) return;
                                    for (Prefs.SavedPc pc : targets) {
                                        AuraClient.Endpoint ep = AuraClient.Endpoint.fromSavedPc(prefs, pc);
                                        AuraClient.postClipboardRawBytes(prefs, ep, enc.bytes, enc.mime);
                                    }
                                }, "aura-focus-clip-img").start();
                            }
                            return;
                        }
                    }
                    CharSequence cs = item.coerceToText(this);
                    if (cs != null && cs.length() > 0) {
                        final String txt = cs.toString();
                        if (!txt.equals(lastFocusedClip)) {
                            lastFocusedClip = txt;
                            AuraForegroundService.noteRemoteOrLocalClip(txt);
                            final String foundUrl = AuraForegroundService.extractFirstUrl(txt);
                            new Thread(() -> {
                                for (Prefs.SavedPc pc : targets) {
                                    AuraClient.Endpoint ep = AuraClient.Endpoint.fromSavedPc(prefs, pc);
                                    AuraClient.postClipboardText(prefs, ep, txt);
                                }
                            }, "aura-focus-clip").start();
                            if (foundUrl != null) {
                                showUrlHandoffBanner("发现链接，点此立即在电脑打开", "打开", () -> {
                                    new Thread(() -> {
                                        boolean ok = AuraClient.postOpenUrlOnPc(prefs, foundUrl);
                                        if (!ok && AuraClient.roamByDeviceId(getApplicationContext(), prefs)) {
                                            ok = AuraClient.postOpenUrlOnPc(prefs, foundUrl);
                                        }
                                        final boolean fOk = ok;
                                        main.post(() -> toast(fOk ? "已在电脑浏览器打开链接" : "发送链接失败"));
                                    }, "aura-open-url-pc").start();
                                });
                            }
                        }
                    }
                }
            } catch (Throwable ignored) {}
        }
    }

    @Override
    protected void onPause() {
        activityResumed = false;
        tickActive = false;
        if (dockWrap != null) dockWrap.setSensorActive(false);
        if (audioIslandBg != null) audioIslandBg.setHostVisible(false);
        syncShakeSensor(false);
        if (pollTick != null) main.removeCallbacks(pollTick);
        super.onPause();
    }

    @Override
    protected void onDestroy() {
        tickActive = false;
        if (dockWrap != null) dockWrap.setSensorActive(false);
        if (audioIslandBg != null) audioIslandBg.setHostVisible(false);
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
        int connCnt = AuraForegroundService.getConnectedPcCount();
        pairedTitleTv.setText(prefs.getPcName() + (tr ? " · 已信任设备" : " · 访客权限"));
        pairedTitleTv.setTextColor(tr ? cGreen : cInk);
        String enc = prefs.isE2eeEnabled() ? " · AES-256 加密" : "";
        String multi = connCnt >= 2 ? (" · 已同时连接 " + connCnt + " 台") : "";
        pairedSubTv.setText(prefs.getHost() + ":" + prefs.getPort() + enc + multi + (tr ? " · 主控就绪" : " · 申请信任解锁电源/看屏"));
        connectTrustBtn.setVisibility(tr ? View.GONE : View.VISIBLE);
    }

    private void refreshSavedPcsUi() {
        if (savedPcsCard == null || savedPcsBox == null) return;
        List<Prefs.SavedPc> list = prefs.getSavedPcs();
        if (list.size() <= 1) {
            savedPcsCard.setVisibility(View.GONE);
            return;
        }
        int onlineCount = 0;
        StringBuilder sig = new StringBuilder();
        sig.append(prefs.getHost()).append(':').append(prefs.getPort()).append('#').append(isDark ? 'D' : 'L').append('#');
        for (Prefs.SavedPc p : list) {
            boolean online = AuraForegroundService.isPcConnected(p.stableKey());
            if (online) onlineCount++;
            sig.append(p.stableKey()).append('|').append(p.host).append(':').append(p.port)
                    .append('|').append(p.macAddr).append('|').append(p.trusted ? 'T' : 'G')
                    .append('|').append(p.syncEnabled ? 'S' : 'P')
                    .append('|').append(online ? 'O' : 'X').append(';');
        }
        if (savedPcsCountTv != null) {
            if (onlineCount >= 2) {
                savedPcsCountTv.setText("已同时连接 " + onlineCount + " 台");
                savedPcsCountTv.setTextColor(cGreen);
                savedPcsCountTv.setBackground(roundStroke(Color.argb(isDark ? 38 : 26, 16, 185, 129), 10, Color.argb(120, 16, 185, 129)));
                savedPcsCountTv.setVisibility(View.VISIBLE);
            } else if (onlineCount == 1) {
                savedPcsCountTv.setText("在线 1/" + list.size());
                savedPcsCountTv.setTextColor(cDim);
                savedPcsCountTv.setBackground(round(cCtrl, 10));
                savedPcsCountTv.setVisibility(View.VISIBLE);
            } else {
                savedPcsCountTv.setText("共 " + list.size() + " 台");
                savedPcsCountTv.setTextColor(cDim);
                savedPcsCountTv.setBackground(round(cCtrl, 10));
                savedPcsCountTv.setVisibility(View.VISIBLE);
            }
        }
        if (sig.toString().equals(lastSavedPcsSig)) return;
        lastSavedPcsSig = sig.toString();

        savedPcsCard.setVisibility(View.VISIBLE);
        savedPcsBox.removeAllViews();
        for (int idx = 0; idx < list.size(); idx++) {
            final Prefs.SavedPc pc = list.get(idx);
            final boolean cur = pc.host.equals(prefs.getHost()) && pc.port == prefs.getPort();
            final boolean online = AuraForegroundService.isPcConnected(pc.stableKey());
            if (idx > 0) savedPcsBox.addView(space(8));

            LinearLayout itemCard = new LinearLayout(this);
            itemCard.setOrientation(LinearLayout.HORIZONTAL);
            itemCard.setGravity(Gravity.CENTER_VERTICAL);
            itemCard.setPadding(dp(11), dp(10), dp(10), dp(10));
            itemCard.setBackground(round(cur ? cAccentSoft : cCtrl, 14));
            attachPressScale(itemCard);

            // 左侧状态徽章：电脑图标 + 在线指示点
            FrameLayout badgeWrap = new FrameLayout(this);
            LinearLayout.LayoutParams bwLp = new LinearLayout.LayoutParams(dp(34), dp(34));
            badgeWrap.setBackground(round(cur ? cCard : cBg, 11));
            ImageView pcIc = new ImageView(this);
            pcIc.setImageResource(R.drawable.ic_shield);
            pcIc.setColorFilter(cur ? cAccentText : (online ? cGreen : cDim));
            FrameLayout.LayoutParams icLp = new FrameLayout.LayoutParams(dp(17), dp(17), Gravity.CENTER);
            badgeWrap.addView(pcIc, icLp);
            View dot = new View(this);
            int dotCol = !pc.syncEnabled ? cDim : (online ? cGreen : cAmber);
            GradientDrawable dotBg = new GradientDrawable();
            dotBg.setShape(GradientDrawable.OVAL);
            dotBg.setColor(dotCol);
            dotBg.setStroke(dp(1), cur ? cAccentSoft : cCtrl);
            dot.setBackground(dotBg);
            FrameLayout.LayoutParams dotLp = new FrameLayout.LayoutParams(dp(9), dp(9), Gravity.BOTTOM | Gravity.END);
            dotLp.setMargins(0, 0, dp(2), dp(2));
            badgeWrap.addView(dot, dotLp);
            itemCard.addView(badgeWrap, bwLp);

            // 中部双行信息：电脑名 + 状态标签 / IP:端口 + 权限 + 互联状态
            LinearLayout meta = new LinearLayout(this);
            meta.setOrientation(LinearLayout.VERTICAL);
            meta.setPadding(dp(10), 0, dp(8), 0);

            LinearLayout titleRow = new LinearLayout(this);
            titleRow.setOrientation(LinearLayout.HORIZONTAL);
            titleRow.setGravity(Gravity.CENTER_VERTICAL);
            TextView nameTv = label(pc.name, 13.5f, cInk, true);
            nameTv.setSingleLine(true);
            nameTv.setEllipsize(TextUtils.TruncateAt.END);
            titleRow.addView(nameTv, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));

            TextView tagTv = new TextView(this);
            tagTv.setTextSize(9.5f);
            tagTv.setTypeface(Typeface.DEFAULT_BOLD);
            tagTv.setSingleLine(true);
            tagTv.setPadding(dp(6), dp(2), dp(6), dp(2));
            if (cur) {
                tagTv.setText("主控");
                tagTv.setTextColor(contrastOn(cAccent));
                tagTv.setBackground(round(cAccent, 7));
            } else if (!pc.syncEnabled) {
                tagTv.setText("已暂停");
                tagTv.setTextColor(cDim);
                tagTv.setBackground(round(cCard, 7));
            } else if (online) {
                tagTv.setText("同步中");
                tagTv.setTextColor(cGreen);
                tagTv.setBackground(round(Color.argb(isDark ? 42 : 28, 16, 185, 129), 7));
            } else {
                tagTv.setText("待连接");
                tagTv.setTextColor(cAmber);
                tagTv.setBackground(round(Color.argb(isDark ? 36 : 24, 245, 158, 11), 7));
            }
            LinearLayout.LayoutParams tagLp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            tagLp.leftMargin = dp(6);
            titleRow.addView(tagTv, tagLp);
            meta.addView(titleRow);
            meta.addView(space(3));

            String permTxt = pc.trusted ? "已信任" : "访客";
            String linkTxt = !pc.syncEnabled ? "同步已暂停" : (online ? "实时互联" : "离线等待");
            TextView subTv = label(pc.host + ":" + pc.port + " · " + permTxt + " · " + linkTxt, 10.8f, cDim, false);
            subTv.setSingleLine(true);
            subTv.setEllipsize(TextUtils.TruncateAt.END);
            meta.addView(subTv);
            itemCard.addView(meta, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));

            // 右侧操作区：多机同步开关胶囊 + (离线且有MAC时)唤醒图标
            LinearLayout actions = new LinearLayout(this);
            actions.setOrientation(LinearLayout.HORIZONTAL);
            actions.setGravity(Gravity.CENTER_VERTICAL);

            TextView syncPill = new TextView(this);
            syncPill.setText(pc.syncEnabled ? "同步" : "暂停");
            syncPill.setTextSize(10.5f);
            syncPill.setTypeface(Typeface.DEFAULT_BOLD);
            syncPill.setSingleLine(true);
            syncPill.setGravity(Gravity.CENTER);
            syncPill.setPadding(dp(8), dp(5), dp(8), dp(5));
            if (pc.syncEnabled) {
                syncPill.setTextColor(cGreen);
                syncPill.setBackground(round(Color.argb(isDark ? 34 : 22, 16, 185, 129), 10));
            } else {
                syncPill.setTextColor(cDim);
                syncPill.setBackground(round(cCard, 10));
            }
            syncPill.setOnClickListener(v -> {
                boolean next = !pc.syncEnabled;
                prefs.setSavedPcSyncEnabled(pc.host, pc.port, next);
                lastSavedPcsSig = "";
                notifyServiceSyncSettings();
                refreshSavedPcsUi();
                toast((next ? "已恢复同步 · " : "已暂停同步 · ") + pc.name);
            });
            actions.addView(syncPill);

            if (!online && !pc.macAddr.isEmpty()) {
                actions.addView(hspace(5));
                SaltVectorIconView wolPill = new SaltVectorIconView(this, SaltVectorIconView.KIND_BOLT, cCyan);
                wolPill.setPadding(dp(7), dp(7), dp(7), dp(7));
                wolPill.setBackground(round(cCard, 10));
                wolPill.setOnClickListener(v -> triggerWol(pc.macAddr, pc.host, pc.name));
                actions.addView(wolPill, new LinearLayout.LayoutParams(dp(28), dp(28)));
            }
            itemCard.addView(actions);

            // 点击切换主控电脑（不中断其他已开启同步电脑的后台连接）
            itemCard.setOnClickListener(v -> {
                if (cur) return;
                prefs.switchToSavedPc(pc);
                hostEt.setText(pc.host);
                portEt.setText(String.valueOf(pc.port));
                lastSavedPcsSig = "";
                firstRemoteLoaded = false;
                refreshSavedPcsUi();
                refreshPairedBanner();
                toast("已切换主控为 " + pc.name + "（多机继续保持同步）");
                notifyServiceSyncSettings();
                refreshRemoteAsync();
            });
            itemCard.setOnLongClickListener(v -> {
                final java.util.List<String> opts = new ArrayList<>();
                if (!cur) opts.add("设为主控电脑");
                opts.add(pc.syncEnabled ? "暂停此电脑同步" : "恢复此电脑同步");
                if (!pc.macAddr.isEmpty()) opts.add("局域网唤醒 (WoL)");
                opts.add("移除此电脑");
                new AlertDialog.Builder(this, dialogTheme())
                        .setTitle(pc.name + " (" + pc.host + ")")
                        .setItems(opts.toArray(new String[0]), (d, which) -> {
                            String pick = opts.get(which);
                            if ("设为主控电脑".equals(pick)) {
                                prefs.switchToSavedPc(pc);
                                hostEt.setText(pc.host);
                                portEt.setText(String.valueOf(pc.port));
                                lastSavedPcsSig = "";
                                firstRemoteLoaded = false;
                                refreshSavedPcsUi();
                                refreshPairedBanner();
                                notifyServiceSyncSettings();
                                refreshRemoteAsync();
                            } else if ("暂停此电脑同步".equals(pick) || "恢复此电脑同步".equals(pick)) {
                                prefs.setSavedPcSyncEnabled(pc.host, pc.port, !pc.syncEnabled);
                                lastSavedPcsSig = "";
                                notifyServiceSyncSettings();
                                refreshSavedPcsUi();
                            } else if (pick.startsWith("局域网唤醒")) {
                                triggerWol(pc.macAddr, pc.host, pc.name);
                            } else if ("移除此电脑".equals(pick)) {
                                prefs.removeSavedPc(pc.host, pc.port);
                                lastSavedPcsSig = "";
                                notifyServiceSyncSettings();
                                refreshSavedPcsUi();
                            }
                        })
                        .show();
                return true;
            });

            savedPcsBox.addView(itemCard, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        }
    }

    private void tryAutoRoamIfOffline() {
        long now = System.currentTimeMillis();
        if (now - lastRoamAtMs < 6000L) return;
        lastRoamAtMs = now;
        new Thread(() -> {
            if (AuraClient.roamByDeviceIdFast(this, prefs)) {
                main.post(() -> {
                    lastSavedPcsSig = "";
                    refreshSavedPcsUi();
                    refreshPairedBanner();
                    notifyServiceSyncSettings();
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
                        notifyServiceSyncSettings();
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
        lastRoamAtMs = 0L;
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
        LinearLayout savedHeader = new LinearLayout(this);
        savedHeader.setOrientation(LinearLayout.HORIZONTAL);
        savedHeader.setGravity(Gravity.CENTER_VERTICAL);
        savedHeader.addView(label("已配对电脑", 14.5f, cInk, true), new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        savedPcsCountTv = new TextView(this);
        savedPcsCountTv.setTextSize(10.5f);
        savedPcsCountTv.setTypeface(Typeface.DEFAULT_BOLD);
        savedPcsCountTv.setPadding(dp(8), dp(3), dp(8), dp(3));
        savedPcsCountTv.setVisibility(View.GONE);
        savedHeader.addView(savedPcsCountTv);
        savedPcsCard.addView(savedHeader);
        savedPcsCard.addView(space(9));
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
                    if (prefs.isServiceEnabled() && prefs.hasConnection()) {
                        try { AuraForegroundService.start(this); } catch (Throwable ignored) {}
                    }
                    refreshPrivilegeAsync(false);
                    if (normalKeepAliveTv != null) {
                        final String baseLine = KeepAliveHelper.summaryLine(this);
                        new Thread(() -> {
                            final String rootLine = PrivilegeManager.readKeepAliveDiagSummary(this);
                            main.post(() -> {
                                if (normalKeepAliveTv != null) normalKeepAliveTv.setText(baseLine + "\n" + rootLine);
                            });
                        }, "aura-ka-diag").start();
                    }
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
        LinearLayout themeSegRow = new LinearLayout(this);
        themeSegRow.setOrientation(LinearLayout.HORIZONTAL);
        themeSegRow.setGravity(Gravity.CENTER_VERTICAL);
        themeSegRow.setPadding(0, dp(4), 0, dp(4));
        themeSegRow.addView(label("外观模式", 13f, cInk, false),
                new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        String[] tmLabels = new String[]{"自动", "浅色", "深色"};
        int curTm = prefs.getThemeMode();
        for (int tm = 0; tm < 3; tm++) {
            final int tmIdx = tm;
            boolean sel = (tm == curTm);
            Button tb = miniIconBtn(tmLabels[tm], sel ? cAccentSoft : cCtrl, sel ? cAccentText : cDim);
            tb.setOnClickListener(v -> {
                if (prefs.getThemeMode() == tmIdx) return;
                prefs.setThemeMode(tmIdx);
                prefs.setLastTab(pager != null ? pager.getCurrentPage() : TAB_CONNECT);
                recreate();
            });
            themeSegRow.addView(tb, new LinearLayout.LayoutParams(dp(48), dp(28)));
            if (tm < 2) themeSegRow.addView(hspace(4));
        }
        svcCard.addView(themeSegRow);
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
        } else if (requestCode == REQ_AUDIO_MIC) {
            if (grantResults != null && grantResults.length > 0 && grantResults[0] == PackageManager.PERMISSION_GRANTED) {
                launchPendingAudioShare();
            } else {
                pendingAudioShareMode = 0;
                toast("需要麦克风权限才能采集音频");
            }
        } else if (requestCode == REQ_AUDIO_ALIGN) {
            if (grantResults != null && grantResults.length > 0 && grantResults[0] == PackageManager.PERMISSION_GRANTED) {
                runMobileAcousticAutoAlign();
            } else {
                toast("需要麦克风权限才能执行声学自动对齐");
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
        LinearLayout upHdr = new LinearLayout(this);
        upHdr.setGravity(Gravity.CENTER_VERTICAL);
        upHdr.addView(label("文件直传与扫码直输", 15, cInk, true), new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        shareTargetBtn = miniIconBtn("目标：当前电脑", cAccentSoft, cAccentText);
        shareTargetBtn.setOnClickListener(v -> showShareTargetsDialog());
        upHdr.addView(shareTargetBtn);
        upCard.addView(upHdr);
        updateShareTargetButtonText();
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
            final java.util.List<AuraClient.Endpoint> targets = resolveShareTargets();
            new Thread(() -> {
                int okCnt = 0;
                for (AuraClient.Endpoint ep : targets) {
                    if (AuraClient.postClipboardText(prefs, ep, t)) okCnt++;
                }
                final int fo = okCnt, ft = targets.size();
                main.post(() -> {
                    toast(fo > 0 ? ("已同步至 " + fo + "/" + ft + " 台电脑 ✓") : "发送失败");
                    if (fo > 0) { clipEt.setText(""); refreshStateAsync(); }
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
            final java.util.List<AuraClient.Endpoint> targets = resolveShareTargets();
            new Thread(() -> {
                int okCnt = 0;
                for (AuraClient.Endpoint ep : targets) {
                    if (AuraClient.postOpenUrlOnPc(prefs, ep, url)) okCnt++;
                }
                final int fo = okCnt, ft = targets.size();
                main.post(() -> toast(fo > 0 ? ("已在 " + fo + "/" + ft + " 台电脑打开 ✓") : "打开失败，请检查连接"));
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
            try {
                startService(new Intent(this, AuraForegroundService.class).setAction(AuraForegroundService.ACTION_SYNC_SETTINGS));
            } catch (Throwable ignored) {}
            updateClipBgStatusLabel();
        }));
        clipBgStatusTv = label("", 11.2f, cDim, false);
        clipBgStatusTv.setPadding(dp(2), dp(2), dp(2), 0);
        clipCard.addView(clipBgStatusTv);
        updateClipBgStatusLabel();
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
        petStateBadge.setBackground(round(cCtrl, 10));
        petStateBadge.setPadding(dp(9), dp(4), dp(9), dp(4));
        petHdr.addView(petStateBadge);
        petCard.addView(petHdr);

        petOrb = new PetMoodOrbView(this, isDark);
        petOrb.setOnPetInteractListener(this::sendPetAction);
        petOrb.setOnAiBuddyTapListener(() -> pager.setCurrentPage(TAB_REMOTE, true));
        petOrb.setOnShakeReturnListener(() -> {
            currentPetOnPhone = false;
            petOrb.setVisitingHere(false);
            if (petTravelBtn != null) petTravelBtn.setText("接岛仔来手机");
            sendPetAction("return_from_phone");
            toast("摇一摇已送岛仔回电脑（亲密度 +3）");
        });
        petCard.addView(petOrb, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(190)));

        petGameBadge = label("钓鱼 0 条 (图鉴 0/6) · 弹球最高 0 分", 11f, cCyan, false);
        petGameBadge.setGravity(Gravity.CENTER);
        petCard.addView(petGameBadge);
        petCard.addView(space(4));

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
        petTravelBtn = actionBtn("接岛仔来手机", cCtrl, cInk);
        petTravelBtn.setOnClickListener(v -> {
            boolean goPhone = !currentPetOnPhone;
            currentPetOnPhone = goPhone;
            petOrb.setVisitingHere(goPhone);
            petTravelBtn.setText(goPhone ? "送岛仔回电脑" : "接岛仔来手机");
            sendPetAction(goPhone ? "travel_to_phone" : "return_from_phone");
            toast(goPhone ? "岛仔已来手机串门（摇一摇送回）" : "岛仔已回到电脑");
        });
        LinearLayout petBottomRow = new LinearLayout(this);
        petBottomRow.addView(sayBtn, new LinearLayout.LayoutParams(0, dp(38), 1.2f));
        petBottomRow.addView(hspace(6));
        petBottomRow.addView(petTravelBtn, new LinearLayout.LayoutParams(0, dp(38), 1f));
        petCard.addView(petBottomRow);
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
        pomoStopBtn = actionBtn("停止", cCtrl, cInk);
        pomoStopBtn.setOnClickListener(v -> sendPomoAction("stop"));
        Button pomoSwitch = actionBtn("切阶段", cCtrl, cInk);
        pomoSwitch.setOnClickListener(v -> sendPomoAction("switch_phase"));
        pomoBtns.addView(pomoToggleBtn, new LinearLayout.LayoutParams(0, dp(40), 1.3f));
        pomoBtns.addView(hspace(6));
        pomoBtns.addView(pomoStopBtn, new LinearLayout.LayoutParams(0, dp(40), 0.85f));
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
            if (!ok && AuraClient.roamByDeviceId(getApplicationContext(), prefs)) {
                ok = AuraClient.postPomo(prefs, action);
            }
            final boolean fOk = ok;
            main.post(() -> {
                if (!fOk) {
                    toast("操作失败，请检查电脑连接");
                } else {
                    if ("stop".equals(action)) toast("已停止专注计时");
                    main.postDelayed(this::refreshRemoteAsync, 150L);
                    main.postDelayed(this::refreshRemoteAsync, 450L);
                }
            });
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
            cardItem.setBackground(round(cCtrl, 14));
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
        tile.setBackground(round(cCtrl, 14));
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

    private void openAiSupervisorDialog(String tool, String project, int pid, String state, String step) {
        final Dialog dlg = new Dialog(this);
        dlg.requestWindowFeature(Window.FEATURE_NO_TITLE);
        dlg.setCanceledOnTouchOutside(true);
        Window win = dlg.getWindow();
        if (win != null) {
            win.setBackgroundDrawable(new ColorDrawable(Color.TRANSPARENT));
            win.setDimAmount(0.56f);
            win.addFlags(WindowManager.LayoutParams.FLAG_DIM_BEHIND);
        }

        LinearLayout card = new LinearLayout(this);
        card.setOrientation(LinearLayout.VERTICAL);
        card.setBackground(round(cCard, 22));
        card.setPadding(dp(20), dp(18), dp(20), dp(18));

        // 顶部标题行 + 中文状态胶囊 + 纯矢量关闭键
        LinearLayout hdr = new LinearLayout(this);
        hdr.setOrientation(LinearLayout.HORIZONTAL);
        hdr.setGravity(Gravity.CENTER_VERTICAL);
        LinearLayout titleCol = new LinearLayout(this);
        titleCol.setOrientation(LinearLayout.VERTICAL);
        TextView titleTv = label(tool + (project.isEmpty() ? "" : (" · " + project)), 16.5f, cInk, true);
        titleTv.setSingleLine(true);
        titleTv.setEllipsize(TextUtils.TruncateAt.END);
        titleCol.addView(titleTv);

        String stLower = (state == null ? "" : state.trim()).toLowerCase(Locale.US);
        String stLabel;
        int stColor;
        if (stLower.isEmpty() || stLower.contains("work") || stLower.contains("run") || stLower.contains("busy")) {
            stLabel = "运行中";
            stColor = cCyan;
        } else if (stLower.contains("approv") || stLower.contains("perm") || stLower.contains("block") || stLower.contains("pending")) {
            stLabel = "待审批";
            stColor = cAmber;
        } else if (stLower.contains("wait") || stLower.contains("idle") || stLower.contains("input")) {
            stLabel = "等待输入";
            stColor = cAmber;
        } else if (stLower.contains("done") || stLower.contains("finish") || stLower.contains("complet")) {
            stLabel = "已完成";
            stColor = cGreen;
        } else {
            stLabel = state.trim();
            stColor = cCyan;
        }
        LinearLayout statusRow = new LinearLayout(this);
        statusRow.setGravity(Gravity.CENTER_VERTICAL);
        TextView statusChip = label(stLabel, 10.5f, stColor, true);
        statusChip.setSingleLine(true);
        statusChip.setIncludeFontPadding(false);
        statusChip.setGravity(Gravity.CENTER);
        statusChip.setBackground(round(Color.argb(38, Color.red(stColor), Color.green(stColor), Color.blue(stColor)), 9));
        statusChip.setPadding(dp(8), dp(3), dp(8), dp(3));
        statusRow.addView(statusChip);
        LinearLayout.LayoutParams srLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        srLp.topMargin = dp(5);
        titleCol.addView(statusRow, srLp);
        hdr.addView(titleCol, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));

        FrameLayout closeWrap = new FrameLayout(this);
        closeWrap.setBackground(round(cCtrl, 16));
        SaltVectorIconView closeX = new SaltVectorIconView(this, SaltVectorIconView.KIND_X, cDim);
        closeX.setPadding(dp(9), dp(9), dp(9), dp(9));
        closeWrap.addView(closeX, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        closeWrap.setOnClickListener(v -> dlg.dismiss());
        LinearLayout.LayoutParams cxLp = new LinearLayout.LayoutParams(dp(32), dp(32));
        cxLp.leftMargin = dp(10);
        hdr.addView(closeWrap, cxLp);
        card.addView(hdr);

        // 上下文摘要盒
        if (step != null && !step.trim().isEmpty()) {
            LinearLayout ctxBox = new LinearLayout(this);
            ctxBox.setOrientation(LinearLayout.VERTICAL);
            ctxBox.setBackground(round(cCtrl, 12));
            ctxBox.setPadding(dp(12), dp(9), dp(12), dp(9));
            TextView ctxTv = label(step.trim(), 12f, cDim, false);
            ctxTv.setMaxLines(3);
            ctxTv.setEllipsize(TextUtils.TruncateAt.END);
            ctxTv.setLineSpacing(dp(2), 1f);
            ctxBox.addView(ctxTv);
            LinearLayout.LayoutParams cbLp = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            cbLp.topMargin = dp(12);
            card.addView(ctxBox, cbLp);
        }

        // 多行追问输入框（无描边、随主题底色）
        final EditText et = edit("", "输入追问指令发给该 AI 窗口…",
                InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_MULTI_LINE);
        et.setBackground(round(cCtrl, 12));
        et.setTextColor(cInk);
        et.setHintTextColor(cDim);
        et.setPadding(dp(12), dp(10), dp(12), dp(10));
        et.setMinLines(2);
        et.setMaxLines(4);
        et.setGravity(Gravity.TOP | Gravity.START);
        activeAiPromptEt = et;
        LinearLayout.LayoutParams etLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        etLp.topMargin = dp(10);
        card.addView(et, etLp);

        // 纯矢量语音胶囊 + 主题 Switch
        LinearLayout optRow = new LinearLayout(this);
        optRow.setOrientation(LinearLayout.HORIZONTAL);
        optRow.setGravity(Gravity.CENTER_VERTICAL);
        LinearLayout voicePill = new LinearLayout(this);
        voicePill.setOrientation(LinearLayout.HORIZONTAL);
        voicePill.setGravity(Gravity.CENTER_VERTICAL);
        voicePill.setBackground(round(cCtrl, 11));
        voicePill.setPadding(dp(10), dp(7), dp(12), dp(7));
        SaltVectorIconView micIc = new SaltVectorIconView(this, SaltVectorIconView.KIND_MIC, cInk);
        voicePill.addView(micIc, new LinearLayout.LayoutParams(dp(15), dp(15)));
        voicePill.addView(hspace(5));
        TextView voiceTv = label("语音输入", 12f, cInk, true);
        voiceTv.setIncludeFontPadding(false);
        voicePill.addView(voiceTv);
        voicePill.setOnClickListener(v -> {
            try {
                Intent vi = new Intent(android.speech.RecognizerIntent.ACTION_RECOGNIZE_SPEECH);
                vi.putExtra(android.speech.RecognizerIntent.EXTRA_LANGUAGE_MODEL, android.speech.RecognizerIntent.LANGUAGE_MODEL_FREE_FORM);
                vi.putExtra(android.speech.RecognizerIntent.EXTRA_PROMPT, "说出要发给 " + tool + " 的指令");
                startActivityForResult(vi, REQ_AI_VOICE);
            } catch (Throwable e) {
                toast("当前设备暂未安装系统语音识别服务");
            }
        });
        optRow.addView(voicePill);
        optRow.addView(new View(this), new LinearLayout.LayoutParams(0, 1, 1f));
        TextView enterLbl = label("自动回车提交", 12f, cDim, false);
        optRow.addView(enterLbl);
        optRow.addView(hspace(6));
        final Switch enterSw = new Switch(this);
        enterSw.setChecked(false);
        styleSwitch(enterSw);
        optRow.addView(enterSw);
        LinearLayout.LayoutParams opLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        opLp.topMargin = dp(12);
        card.addView(optRow, opLp);

        // 等宽胶囊操作栏：取消 / 发送追问
        LinearLayout btnRow = new LinearLayout(this);
        btnRow.setOrientation(LinearLayout.HORIZONTAL);
        Button cancelBtn = actionBtn("取消", cCtrl, cInk);
        cancelBtn.setBackground(round(cCtrl, 12));
        cancelBtn.setOnClickListener(v -> dlg.dismiss());
        Button sendBtn = actionBtn("发送追问", cAccent, contrastOn(cAccent));
        sendBtn.setBackground(round(cAccent, 12));
        sendBtn.setOnClickListener(v -> {
            final String p = et.getText().toString().trim();
            final boolean autoE = enterSw.isChecked();
            if (p.isEmpty()) {
                toast("请先输入追问内容");
                return;
            }
            dlg.dismiss();
            new Thread(() -> {
                boolean ok = AuraClient.postAiPrompt(prefs, tool, project, pid, p, autoE);
                main.post(() -> toast(ok ? "已发送到电脑 " + tool + " 窗口" : "需要信任设备或连接电脑"));
            }, "aura-ai-prompt").start();
        });
        btnRow.addView(cancelBtn, new LinearLayout.LayoutParams(0, dp(40), 1f));
        btnRow.addView(hspace(10));
        btnRow.addView(sendBtn, new LinearLayout.LayoutParams(0, dp(40), 1f));
        LinearLayout.LayoutParams brLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        brLp.topMargin = dp(16);
        card.addView(btnRow, brLp);

        FrameLayout outer = new FrameLayout(this);
        outer.setPadding(dp(20), dp(20), dp(20), dp(20));
        outer.addView(card, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        dlg.setContentView(outer, new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        dlg.setOnDismissListener(d -> {
            if (activeAiPromptEt == et) activeAiPromptEt = null;
        });
        dlg.show();
        if (win != null) {
            win.setLayout(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            win.setGravity(Gravity.CENTER);
        }
        card.setScaleX(0.94f);
        card.setScaleY(0.94f);
        card.setAlpha(0f);
        card.animate().scaleX(1f).scaleY(1f).alpha(1f).setDuration(180L)
                .setInterpolator(new DecelerateInterpolator()).start();
    }

    private void openSnippetVaultDialog() {
        final LinearLayout box = new LinearLayout(this);
        box.setOrientation(LinearLayout.VERTICAL);
        box.setPadding(dp(16), dp(10), dp(16), dp(10));
        box.addView(label("正在同步电脑常用片段…", 12f, cDim, false));
        ScrollView sv = new ScrollView(this);
        sv.addView(box);
        new AlertDialog.Builder(this, dialogTheme())
                .setTitle("快捷片段库")
                .setView(sv)
                .setPositiveButton("新建片段", (d, w) -> openAddSnippetDialog())
                .setNegativeButton("关闭", null)
                .show();
        new Thread(() -> {
            try {
                final JSONArray arr = AuraClient.fetchSnippets(prefs);
                main.post(() -> {
                    box.removeAllViews();
                    if (arr.length() == 0) {
                        box.addView(label("暂无片段，点击右下角「新建片段」添加（支持 {date} / {time} / {clipboard}）", 12f, cDim, false));
                        return;
                    }
                    for (int i = 0; i < arr.length(); i++) {
                        JSONObject s = arr.optJSONObject(i);
                        if (s == null) continue;
                        final String sid = s.optString("id", "");
                        final String title = s.optString("title", "片段");
                        final String body = s.optString("body", "");
                        LinearLayout row = new LinearLayout(this);
                        row.setOrientation(LinearLayout.VERTICAL);
                        row.setBackground(round(cCtrl, 12));
                        row.setPadding(dp(12), dp(9), dp(12), dp(9));
                        row.addView(label(title, 13f, cInk, true));
                        TextView sub = label(body.length() > 64 ? body.substring(0, 64) + "…" : body, 11f, cDim, false);
                        row.addView(sub);
                        row.setOnClickListener(v -> {
                            new Thread(() -> {
                                try {
                                    JSONObject p = new JSONObject();
                                    p.put("action", "paste");
                                    p.put("id", sid);
                                    boolean ok = AuraClient.postSnippetAction(prefs, p);
                                    main.post(() -> toast(ok ? "已在电脑展开并粘贴：" + title : "发送失败"));
                                } catch (Throwable ignored) {}
                            }, "aura-snip-p").start();
                        });
                        LinearLayout.LayoutParams rlp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
                        rlp.bottomMargin = dp(7);
                        box.addView(row, rlp);
                    }
                });
            } catch (Throwable e) {
                main.post(() -> {
                    box.removeAllViews();
                    box.addView(label("加载失败：" + e.getMessage(), 12f, cDim, false));
                });
            }
        }, "aura-snip-l").start();
    }

    private void openAddSnippetDialog() {
        LinearLayout form = new LinearLayout(this);
        form.setOrientation(LinearLayout.VERTICAL);
        form.setPadding(dp(16), dp(10), dp(16), dp(6));
        EditText titleEt = edit("", "标题（如：日报模板）", InputType.TYPE_CLASS_TEXT);
        EditText trigEt = edit("", "短码（可选，如：rb）", InputType.TYPE_CLASS_TEXT);
        EditText bodyEt = edit("", "内容（支持 {date} {time} {clipboard}）", InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_MULTI_LINE);
        form.addView(titleEt);
        form.addView(space(6));
        form.addView(trigEt);
        form.addView(space(6));
        form.addView(bodyEt);
        new AlertDialog.Builder(this, dialogTheme())
                .setTitle("新建片段")
                .setView(form)
                .setPositiveButton("保存", (d, w) -> {
                    final String t = titleEt.getText().toString().trim();
                    final String tr = trigEt.getText().toString().trim();
                    final String b = bodyEt.getText().toString().trim();
                    if (t.isEmpty() || b.isEmpty()) return;
                    new Thread(() -> {
                        try {
                            JSONObject p = new JSONObject();
                            p.put("action", "add");
                            p.put("title", t);
                            p.put("trigger", tr);
                            p.put("body", b);
                            boolean ok = AuraClient.postSnippetAction(prefs, p);
                            main.post(() -> toast(ok ? "已保存片段：" + t : "保存失败"));
                        } catch (Throwable ignored) {}
                    }, "aura-snip-add").start();
                })
                .setNegativeButton("取消", null)
                .show();
    }

    private void openWatcherDialog() {
        final LinearLayout box = new LinearLayout(this);
        box.setOrientation(LinearLayout.VERTICAL);
        box.setPadding(dp(16), dp(10), dp(16), dp(10));
        final TextView stateTv = label("正在读取屏幕哨兵状态…", 12.5f, cInk, true);
        final ImageView snapIv = new ImageView(this);
        snapIv.setAdjustViewBounds(true);
        snapIv.setVisibility(View.GONE);
        box.addView(stateTv);
        box.addView(space(8));
        LinearLayout btns = new LinearLayout(this);
        Button stillBtn = miniIconBtn("静止10秒提醒", cAccentSoft, cAccentText);
        Button chgBtn = miniIconBtn("画面变化提醒", cCtrl, cInk);
        Button stopBtn = miniIconBtn("停止监测", cCtrl, cDim);
        stillBtn.setOnClickListener(v -> sendWatcherCmd("start", "still", 10, stateTv));
        chgBtn.setOnClickListener(v -> sendWatcherCmd("start", "change", 10, stateTv));
        stopBtn.setOnClickListener(v -> sendWatcherCmd("stop", "still", 10, stateTv));
        btns.addView(stillBtn, new LinearLayout.LayoutParams(0, dp(34), 1f));
        btns.addView(hspace(5));
        btns.addView(chgBtn, new LinearLayout.LayoutParams(0, dp(34), 1f));
        btns.addView(hspace(5));
        btns.addView(stopBtn, new LinearLayout.LayoutParams(0, dp(34), 0.85f));
        box.addView(btns);
        box.addView(space(8));
        box.addView(snapIv, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        new AlertDialog.Builder(this, dialogTheme())
                .setTitle("👁 屏幕/窗口哨兵")
                .setView(box)
                .setNegativeButton("关闭", null)
                .show();
        new Thread(() -> {
            try {
                final JSONObject st = AuraClient.fetchWatcherStatus(prefs);
                final JSONObject w = st.optJSONObject("watcher");
                final boolean hasSnap = st.optBoolean("has_snapshot", false);
                final Bitmap bmp = hasSnap ? AuraClient.fetchWatcherSnapshot(prefs) : null;
                main.post(() -> {
                    if (w != null) {
                        String msg = w.optString("message", "未启动");
                        boolean act = w.optBoolean("active", false);
                        stateTv.setText((act ? "● 运行中：" : "○ 状态：") + (msg.isEmpty() ? "未启动" : msg));
                    }
                    if (bmp != null) {
                        snapIv.setImageBitmap(bmp);
                        snapIv.setVisibility(View.VISIBLE);
                    }
                });
            } catch (Throwable e) {
                main.post(() -> stateTv.setText("读取失败：" + e.getMessage()));
            }
        }, "aura-watch-l").start();
    }

    private void sendWatcherCmd(String action, String mode, int secs, TextView stateTv) {
        new Thread(() -> {
            try {
                JSONObject p = new JSONObject();
                p.put("action", action);
                p.put("mode", mode);
                p.put("still_secs", secs);
                final JSONObject res = AuraClient.postWatcher(prefs, p);
                final JSONObject w = res.optJSONObject("watcher");
                main.post(() -> {
                    String msg = w != null ? w.optString("message", "已更新") : "已更新";
                    stateTv.setText("✓ " + msg);
                });
            } catch (Throwable e) {
                main.post(() -> stateTv.setText("操作失败：" + e.getMessage()));
            }
        }, "aura-watch-c").start();
    }

    private void openAppMixerDialog() {
        final LinearLayout box = new LinearLayout(this);
        box.setOrientation(LinearLayout.VERTICAL);
        box.setPadding(dp(18), dp(10), dp(18), dp(10));
        final TextView loadingTv = label("正在读取电脑应用音频会话…", 12.5f, cDim, false);
        box.addView(loadingTv);
        ScrollView sv = new ScrollView(this);
        sv.addView(box);
        final AlertDialog dlg = new AlertDialog.Builder(this, dialogTheme())
                .setTitle("应用独立混音器")
                .setView(sv)
                .setNegativeButton("关闭", null)
                .create();
        dlg.show();
        new Thread(() -> {
            try {
                final JSONArray apps = AuraClient.fetchAppMixer(prefs);
                main.post(() -> {
                    box.removeAllViews();
                    if (apps.length() == 0) {
                        box.addView(label("当前无活跃应用音频会话", 12.5f, cDim, false));
                        return;
                    }
                    for (int i = 0; i < apps.length(); i++) {
                        JSONObject a = apps.optJSONObject(i);
                        if (a == null) continue;
                        final int pid = a.optInt("pid", 0);
                        String nm = a.optString("name", "应用");
                        final int initVol = Math.max(0, Math.min(100, a.optInt("volume_pct", 100)));
                        final boolean[] mutedState = new boolean[]{a.optBoolean("muted", false)};

                        LinearLayout row = new LinearLayout(this);
                        row.setOrientation(LinearLayout.VERTICAL);
                        row.setBackground(round(cCtrl, 12));
                        row.setPadding(dp(12), dp(8), dp(12), dp(8));

                        LinearLayout hdr = new LinearLayout(this);
                        hdr.setGravity(Gravity.CENTER_VERTICAL);
                        hdr.addView(label(nm, 13f, cInk, true), new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
                        final TextView pctTv = label(initVol + "%", 11.5f, mutedState[0] ? cDim : cAccentText, true);
                        hdr.addView(pctTv);
                        hdr.addView(hspace(8));
                        final Button muteBtn = miniIconBtn(mutedState[0] ? "已静音" : "静音", mutedState[0] ? cAccentSoft : cCard, mutedState[0] ? cAccentText : cInk);
                        muteBtn.setOnClickListener(v -> {
                            mutedState[0] = !mutedState[0];
                            muteBtn.setText(mutedState[0] ? "已静音" : "静音");
                            muteBtn.setBackground(round(mutedState[0] ? cAccentSoft : cCard, 9));
                            pctTv.setTextColor(mutedState[0] ? cDim : cAccentText);
                            final boolean m = mutedState[0];
                            new Thread(() -> AuraClient.postAppMixerVolume(prefs, pid, null, m), "aura-mix-m").start();
                        });
                        hdr.addView(muteBtn);
                        row.addView(hdr);

                        android.widget.SeekBar sb = new android.widget.SeekBar(this);
                        sb.setMax(100);
                        sb.setProgress(initVol);
                        sb.setOnSeekBarChangeListener(new android.widget.SeekBar.OnSeekBarChangeListener() {
                            @Override public void onProgressChanged(android.widget.SeekBar s, int p, boolean fromUser) {
                                pctTv.setText(p + "%");
                            }
                            @Override public void onStartTrackingTouch(android.widget.SeekBar s) {}
                            @Override public void onStopTrackingTouch(android.widget.SeekBar s) {
                                final int p = s.getProgress();
                                new Thread(() -> AuraClient.postAppMixerVolume(prefs, pid, p, null), "aura-mix-v").start();
                            }
                        });
                        row.addView(sb);
                        LinearLayout.LayoutParams rlp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
                        rlp.bottomMargin = dp(8);
                        box.addView(row, rlp);
                    }
                });
            } catch (Throwable e) {
                main.post(() -> {
                    box.removeAllViews();
                    box.addView(label("读取失败：" + e.getMessage(), 12f, cDim, false));
                });
            }
        }, "aura-mix-load").start();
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
        tile.setBackground(round(cCtrl, 12));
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

    /** BRAND NEW: Page 4 — Dedicated Audio Sync & Spatial Sound Tab (4 clean borderless Material You cards). */
    private void buildAudioTab(LinearLayout box) {
        audioEmptyCard = buildEmptyStateCard("音频同步等待连接电脑", "连接后可低延迟收听电脑原声、广播手机音频、自动对齐声学延迟与独立调节声场");
        box.addView(audioEmptyCard);

        audioContentWrap = new LinearLayout(this);
        audioContentWrap.setOrientation(LinearLayout.VERTICAL);
        audioContentWrap.setLayoutTransition(makeSmoothTransition());
        box.addView(audioContentWrap);

        // Card 1: 播控与主开关（移植 PC 音乐岛动态流光配色与无边框毛玻璃美学）
        audioHeroWrap = new FrameLayout(this);
        audioHeroWrap.setBackground(round(cCard, 22));
        audioHeroWrap.setClipToOutline(true);
        audioIslandBg = new MusicIslandBgView(this);
        audioIslandBg.setIdleColor(cCard);
        audioHeroWrap.addView(audioIslandBg, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

        LinearLayout heroCard = new LinearLayout(this);
        heroCard.setOrientation(LinearLayout.VERTICAL);
        heroCard.setPadding(dp(16), dp(14), dp(16), dp(14));
        audioHeroWrap.addView(heroCard, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        LinearLayout audHdr = new LinearLayout(this);
        audHdr.setGravity(Gravity.CENTER_VERTICAL);
        audioHeaderTitleTv = label("音频同步", 16f, cInk, true);
        audHdr.addView(audioHeaderTitleTv, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        audioMixerBtn = miniIconBtn("混音", cAccentSoft, cAccentText);
        audioMixerBtn.setPadding(dp(10), 0, dp(10), 0);
        audioMixerBtn.setGravity(Gravity.CENTER);
        audioMixerBtn.setLayoutParams(new LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, dp(28)));
        audioMixerBtn.setOnClickListener(v -> openAppMixerDialog());
        audHdr.addView(audioMixerBtn);
        audHdr.addView(hspace(6));
        audioBadgeTv = label("待机", 11f, cDim, true);
        audioBadgeTv.setSingleLine(true);
        audioBadgeTv.setIncludeFontPadding(false);
        audioBadgeTv.setGravity(Gravity.CENTER);
        audioBadgeTv.setBackground(round(cCtrl, 9));
        audioBadgeTv.setPadding(dp(10), 0, dp(10), 0);
        audioBadgeTv.setLayoutParams(new LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, dp(28)));
        audHdr.addView(audioBadgeTv);
        heroCard.addView(audHdr);

        // 图3 → 图4 统一 PC 音乐岛播放块（无内框、左大图 + 右双行高亮歌词 + 动态波浪进度 + 极简矢量播控）
        audioSongBox = new LinearLayout(this);
        audioSongBox.setOrientation(LinearLayout.VERTICAL);
        audioSongBox.setPadding(0, dp(4), 0, dp(2));
        audioSongBox.setVisibility(View.GONE);

        LinearLayout songMainRow = new LinearLayout(this);
        songMainRow.setOrientation(LinearLayout.HORIZONTAL);
        songMainRow.setGravity(Gravity.CENTER_VERTICAL);
        songMainRow.setOnClickListener(v -> {
            Intent it = new Intent(this, MusicPlayerActivity.class);
            AuraClient.Endpoint aep = AuraForegroundService.resolveActiveMediaEndpoint(prefs);
            if (aep != null && aep.key != null && !aep.key.isEmpty()) {
                it.putExtra(AudioSyncService.EXTRA_PC_KEY, aep.key);
            }
            startActivity(it);
        });

        audioSongCoverIv = new android.widget.ImageView(this);
        audioSongCoverIv.setScaleType(android.widget.ImageView.ScaleType.CENTER_CROP);
        audioSongCoverIv.setBackground(round(0x20FFFFFF, 14));
        audioSongCoverIv.setClipToOutline(true);
        songMainRow.addView(audioSongCoverIv, new LinearLayout.LayoutParams(dp(68), dp(68)));
        songMainRow.addView(hspace(14));

        LinearLayout sCol = new LinearLayout(this);
        sCol.setOrientation(LinearLayout.VERTICAL);
        audioSongTitleTv = label("", 16.5f, Color.WHITE, true);
        audioSongTitleTv.setSingleLine(true);
        audioSongTitleTv.setEllipsize(TextUtils.TruncateAt.MARQUEE);
        audioSongTitleTv.setSelected(true);
        audioSongSubTv = label("", 12.2f, 0xB8FFFFFF, false);
        audioSongSubTv.setSingleLine(true);
        audioSongSubTv.setEllipsize(TextUtils.TruncateAt.END);
        audioSongLyricTv = label("", 14.0f, audioCurPalette.accent, true);
        audioSongLyricTv.setSingleLine(true);
        audioSongLyricTv.setEllipsize(TextUtils.TruncateAt.END);
        audioSongLyricSubTv = label("", 11.8f, 0x98FFFFFF, false);
        audioSongLyricSubTv.setSingleLine(true);
        audioSongLyricSubTv.setEllipsize(TextUtils.TruncateAt.END);
        audioSongLyricSubTv.setVisibility(View.GONE);
        sCol.addView(audioSongTitleTv);
        sCol.addView(audioSongSubTv);
        LinearLayout.LayoutParams al1Lp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        al1Lp.topMargin = dp(4);
        sCol.addView(audioSongLyricTv, al1Lp);
        LinearLayout.LayoutParams al2Lp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        al2Lp.topMargin = dp(1);
        sCol.addView(audioSongLyricSubTv, al2Lp);
        songMainRow.addView(sCol, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        audioSongBox.addView(songMainRow, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        audioWaveProgress = new MusicIslandWaveProgressView(this);
        audioWaveProgress.setAccentColor(audioCurPalette.accent);
        audioWaveProgress.setOnSeekListener(posMs -> {
            AuraClient.Endpoint aep = AuraForegroundService.resolveActiveMediaEndpoint(prefs);
            if (aep != null && aep.hasConnection()) {
                new Thread(() -> AuraClient.postMediaSeek(prefs, aep, posMs), "aura-aud-seek").start();
            }
        });
        LinearLayout.LayoutParams awLp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        awLp.topMargin = dp(10);
        audioSongBox.addView(audioWaveProgress, awLp);

        LinearLayout audTransRow = new LinearLayout(this);
        audTransRow.setOrientation(LinearLayout.HORIZONTAL);
        audTransRow.setGravity(Gravity.CENTER_VERTICAL);
        audTransRow.addView(new View(this), new LinearLayout.LayoutParams(0, 1, 1f));

        audioSongPrevIv = new SaltVectorIconView(this, SaltVectorIconView.KIND_PREV, 0xECFFFFFF);
        audioSongPrevIv.setPadding(dp(10), dp(10), dp(10), dp(10));
        audioSongPrevIv.setOnClickListener(v -> new Thread(() -> AuraClient.postMedia(prefs, AuraForegroundService.resolveActiveMediaEndpoint(prefs), "prev"), "aura-aud-prev").start());

        audioSongPlayWrap = new FrameLayout(this);
        audioSongPlayIv = new SaltVectorIconView(this, SaltVectorIconView.KIND_PLAY, cInk);
        audioSongPlayIv.setPadding(dp(9), dp(9), dp(9), dp(9));
        audioSongPlayWrap.addView(audioSongPlayIv, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        audioSongPlayWrap.setOnClickListener(v -> {
            v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
            new Thread(() -> AuraClient.postMedia(prefs, AuraForegroundService.resolveActiveMediaEndpoint(prefs), "play_pause"), "aura-aud-play").start();
        });
        attachPressScale(audioSongPlayWrap);

        audioSongNextIv = new SaltVectorIconView(this, SaltVectorIconView.KIND_NEXT, 0xECFFFFFF);
        audioSongNextIv.setPadding(dp(10), dp(10), dp(10), dp(10));
        audioSongNextIv.setOnClickListener(v -> new Thread(() -> AuraClient.postMedia(prefs, AuraForegroundService.resolveActiveMediaEndpoint(prefs), "next"), "aura-aud-next").start());

        audTransRow.addView(audioSongPrevIv, new LinearLayout.LayoutParams(dp(40), dp(40)));
        audTransRow.addView(hspace(18));
        audTransRow.addView(audioSongPlayWrap, new LinearLayout.LayoutParams(dp(50), dp(50)));
        audTransRow.addView(hspace(18));
        audTransRow.addView(audioSongNextIv, new LinearLayout.LayoutParams(dp(40), dp(40)));
        audTransRow.addView(new View(this), new LinearLayout.LayoutParams(0, 1, 1f));
        LinearLayout.LayoutParams trLp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        trLp.topMargin = dp(4);
        audioSongBox.addView(audTransRow, trLp);

        LinearLayout.LayoutParams sbLp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        sbLp.topMargin = dp(10);
        heroCard.addView(audioSongBox, sbLp);

        heroCard.addView(space(10));
        audioPcVolSlider = new RelativeCapsuleSliderView(this);
        audioPcVolSlider.configureColors(cAccent, cCtrl, Color.TRANSPARENT, cInk, cDim);
        audioPcVolSlider.setMaxValue(100);
        audioPcVolSlider.setTitle("电脑音量");
        audioPcVolSlider.setMuted(audioPcMutedNow);
        audioPcVolSlider.setIconResource(audioPcMutedNow ? R.drawable.ic_mute : R.drawable.ic_volume, audioPcMutedNow ? cRed : cInk);
        audioPcVolSlider.setValue(audioPcVolPct);
        audioPcVolSlider.setOnIconClickListener(() -> sendMedia("mute"));
        audioPcVolSlider.setOnSlideListener(new RelativeCapsuleSliderView.OnSlideListener() {
            @Override
            public void onChange(int val, boolean fromUser) {
                if (!fromUser) return;
                pcVolDraggingUntilMs = SystemClock.elapsedRealtime() + 5000L;
                audioPcVolPct = val;
                if (val > 0 && audioPcMutedNow) {
                    audioPcMutedNow = false;
                    audioPcVolSlider.setMuted(false);
                    audioPcVolSlider.setIconResource(R.drawable.ic_volume, audioMusicStyled ? audioCurPalette.text : cInk);
                }
                long now = System.currentTimeMillis();
                if (now - lastVolSendAt >= 90L) {
                    lastVolSendAt = now;
                    final int sendP = val;
                    new Thread(() -> AuraClient.postVolume(prefs, sendP), "aura-vol").start();
                } else {
                    if (pendingVolRunnable != null) main.removeCallbacks(pendingVolRunnable);
                    final int sendP = val;
                    pendingVolRunnable = () -> new Thread(() -> AuraClient.postVolume(prefs, sendP), "aura-vol-d").start();
                    main.postDelayed(pendingVolRunnable, 95L);
                }
            }

            @Override
            public void onCommit(int val) {
                pcVolDraggingUntilMs = 0L;
                audioPcVolPct = val;
                if (pendingVolRunnable != null) main.removeCallbacks(pendingVolRunnable);
                final int sendP = val;
                new Thread(() -> AuraClient.postVolume(prefs, sendP), "aura-vol-end").start();
            }
        });
        heroCard.addView(audioPcVolSlider, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(42)));

        heroCard.addView(space(8));
        audioLocalVolSlider = new RelativeCapsuleSliderView(this);
        boolean initLocalMuted = prefs.isDeviceAudioMuted("local");
        audioLocalVolSlider.configureColors(cAccent, cCtrl, Color.TRANSPARENT, cInk, cDim);
        audioLocalVolSlider.setMaxValue(150);
        audioLocalVolSlider.setTitle("本机音量");
        audioLocalVolSlider.setMuted(initLocalMuted);
        audioLocalVolSlider.setIconResource(initLocalMuted ? R.drawable.ic_mute : R.drawable.ic_volume, initLocalMuted ? cRed : cInk);
        audioLocalVolSlider.setValue(prefs.getDeviceAudioVolume("local"));
        audioLocalVolSlider.setOnIconClickListener(() -> {
            boolean nm = !prefs.isDeviceAudioMuted("local");
            prefs.setDeviceAudioMuted("local", nm);
            AudioSyncService.setGainLive(this, prefs.getDeviceAudioVolume("local"), nm);
            refreshAudioSyncUi();
        });
        audioLocalVolSlider.setOnSlideListener(new RelativeCapsuleSliderView.OnSlideListener() {
            @Override
            public void onChange(int val, boolean fromUser) {
                if (!fromUser) return;
                audioVolDraggingUntilMs = SystemClock.elapsedRealtime() + 5000L;
                if (val > 0 && prefs.isDeviceAudioMuted("local")) {
                    prefs.setDeviceAudioMuted("local", false);
                    audioLocalVolSlider.setMuted(false);
                    audioLocalVolSlider.setIconResource(R.drawable.ic_volume, audioMusicStyled ? audioCurPalette.text : cInk);
                }
                prefs.setDeviceAudioVolume("local", val);
                AudioSyncService.setGainLive(MainActivity.this, val, prefs.isDeviceAudioMuted("local"));
            }

            @Override
            public void onCommit(int val) {
                audioVolDraggingUntilMs = 0L;
                AudioSyncService.setGainLive(MainActivity.this, val, prefs.isDeviceAudioMuted("local"));
            }
        });
        heroCard.addView(audioLocalVolSlider, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(42)));

        // 双主按钮移到卡片最底部（符合图3优化要求）
        heroCard.addView(space(12));
        LinearLayout audActionRow = new LinearLayout(this);
        audioListenBtn = actionBtn("收听电脑音频", cAccent, Color.WHITE);
        audioListenBtn.setTextSize(13f);
        audioListenBtn.setOnClickListener(v -> onToggleAudioListen());
        audioShareBtn = actionBtn("广播手机音频", cCtrl, cInk);
        audioShareBtn.setTextSize(13f);
        audioShareBtn.setOnClickListener(v -> onToggleAudioShare());
        audActionRow.addView(audioListenBtn, new LinearLayout.LayoutParams(0, dp(42), 1f));
        audActionRow.addView(hspace(8));
        audActionRow.addView(audioShareBtn, new LinearLayout.LayoutParams(0, dp(42), 1f));
        heroCard.addView(audActionRow);

        audioContentWrap.addView(audioHeroWrap);
        audioContentWrap.addView(space(10));

        // Card 2: 声场与音质
        LinearLayout fxCard = card();
        LinearLayout fxHdr = new LinearLayout(this);
        fxHdr.setGravity(Gravity.CENTER_VERTICAL);
        fxHdr.addView(label("声场与音质", 15f, cInk, true), new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        audioFecBtn = miniIconBtn("FEC", prefs.isAudioFecEnabled() ? cAccentSoft : cCtrl, prefs.isAudioFecEnabled() ? cAccentText : cDim);
        audioFecBtn.setOnClickListener(v -> {
            boolean next = !prefs.isAudioFecEnabled();
            prefs.setAudioFecEnabled(next);
            refreshAudioSyncUi();
            if (prefs.hasConnection()) {
                new Thread(() -> {
                    try {
                        JSONObject body = new JSONObject();
                        body.put("action", "set_fec");
                        body.put("enabled", next);
                        AuraClient.postAudioRoute(prefs, AuraClient.Endpoint.fromPrefs(prefs), body);
                    } catch (Throwable ignored) {}
                }, "aura-aud-fec").start();
            }
            toast(next ? "已开启 Wi-Fi 无损纠错 (FEC)" : "已关闭 FEC 纠错");
        });
        audioSysFxBtn = miniIconBtn(prefs.isAudioFastTrack() ? "直通" : "系统音效", prefs.isAudioFastTrack() ? cCtrl : cAccentSoft, prefs.isAudioFastTrack() ? cDim : cAccentText);
        audioSysFxBtn.setOnClickListener(v -> {
            boolean nextFast = !prefs.isAudioFastTrack();
            prefs.setAudioFastTrack(nextFast);
            if (AudioSyncService.getLiveState().active) {
                AudioSyncService.reopenTrackLive(this);
            }
            refreshAudioSyncUi();
            toast(nextFast ? "已切换为极速直通通道（可能绕过系统音效）" : "已开启系统音效通道（保留杜比/OReality）");
        });
        audioSrcAppBtn = miniIconBtn("PC 声源", cCtrl, cInk);
        audioSrcAppBtn.setOnClickListener(v -> showPcAudioSourcePicker());
        fxHdr.addView(audioSysFxBtn);
        fxHdr.addView(hspace(5));
        fxHdr.addView(audioFecBtn);
        fxHdr.addView(hspace(5));
        fxHdr.addView(audioSrcAppBtn);
        fxCard.addView(fxHdr);

        audioProfileTv = label("声域记忆：" + AudioSyncService.getActiveOutputName(), 11f, cDim, false);
        audioProfileTv.setSingleLine(true);
        audioProfileTv.setEllipsize(TextUtils.TruncateAt.END);
        LinearLayout.LayoutParams pfLp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        pfLp.topMargin = dp(3);
        fxCard.addView(audioProfileTv, pfLp);

        fxCard.addView(space(9));
        fxCard.addView(label("声场角色", 11.2f, cDim, false));
        LinearLayout roleRow1 = new LinearLayout(this);
        roleRow1.setGravity(Gravity.CENTER_VERTICAL);
        LinearLayout.LayoutParams roleLp1 = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        roleLp1.topMargin = dp(5);
        LinearLayout roleRow2 = new LinearLayout(this);
        roleRow2.setGravity(Gravity.CENTER_VERTICAL);
        LinearLayout.LayoutParams roleLp2 = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        roleLp2.topMargin = dp(5);
        for (int r = 0; r <= SoundProcessor.ROLE_MAX; r++) {
            final int roleIdx = r;
            Button b = miniIconBtn(SoundProcessor.roleLabel(r), cCtrl, cDim);
            b.setOnClickListener(v -> {
                roleTapHoldUntilMs = SystemClock.elapsedRealtime() + 2000L;
                prefs.setAudioChannelRole(roleIdx);
                AudioSyncService.setSoundFxLive(this, roleIdx, prefs.getAudioEqPreset());
                refreshAudioSyncUi();
                if (prefs.hasConnection()) {
                    new Thread(() -> {
                        try {
                            JSONObject body = new JSONObject();
                            body.put("action", "set_peer_role");
                            body.put("peer_id", "__self__");
                            body.put("role", roleIdx);
                            AuraClient.postAudioRoute(prefs, AuraClient.Endpoint.fromPrefs(prefs), body);
                        } catch (Throwable ignored) {}
                    }, "aura-aud-role").start();
                }
            });
            audioRoleBtns[r] = b;
            LinearLayout.LayoutParams blp = new LinearLayout.LayoutParams(0, dp(32), 1f);
            if (r % 3 > 0) blp.leftMargin = dp(5);
            if (r < 3) roleRow1.addView(b, blp);
            else roleRow2.addView(b, blp);
        }
        fxCard.addView(roleRow1, roleLp1);
        fxCard.addView(roleRow2, roleLp2);

        fxCard.addView(space(9));
        fxCard.addView(label("均衡器", 11.2f, cDim, false));
        LinearLayout eqRow1 = new LinearLayout(this);
        eqRow1.setGravity(Gravity.CENTER_VERTICAL);
        LinearLayout.LayoutParams eqLp1 = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        eqLp1.topMargin = dp(5);
        LinearLayout eqRow2 = new LinearLayout(this);
        eqRow2.setGravity(Gravity.CENTER_VERTICAL);
        LinearLayout.LayoutParams eqLp2 = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        eqLp2.topMargin = dp(5);
        for (int e = 0; e < 6; e++) {
            final int eqIdx = e;
            Button b = miniIconBtn(SoundProcessor.eqLabel(e), cCtrl, cDim);
            b.setTextSize(11f);
            b.setOnClickListener(v -> {
                prefs.setAudioEqPreset(eqIdx);
                AudioSyncService.setSoundFxLive(this, prefs.getAudioChannelRole(), eqIdx);
                refreshAudioSyncUi();
            });
            audioEqBtns[e] = b;
            LinearLayout.LayoutParams blp = new LinearLayout.LayoutParams(0, dp(31), 1f);
            if (e % 3 > 0) blp.leftMargin = dp(5);
            if (e < 3) eqRow1.addView(b, blp);
            else eqRow2.addView(b, blp);
        }
        fxCard.addView(eqRow1, eqLp1);
        fxCard.addView(eqRow2, eqLp2);

        fxCard.addView(space(9));
        Button pcOutBtn = actionBtn("电脑输出设备 / MultiOut 多路输出", cCtrl, cCyan);
        pcOutBtn.setTextSize(12f);
        pcOutBtn.setOnClickListener(v -> showPcAudioOutputsDialog());
        fxCard.addView(pcOutBtn, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(36)));

        audioContentWrap.addView(fxCard);
        audioContentWrap.addView(space(10));

        // Card 3: 音质与校准设置（默认折叠手风琴，减少首屏信息噪点）
        LinearLayout audioAdvCard = card();
        audioAdvCard.setLayoutTransition(makeSmoothTransition());
        LinearLayout advHdr = new LinearLayout(this);
        advHdr.setGravity(Gravity.CENTER_VERTICAL);
        advHdr.addView(label("音质与校准", 15f, cInk, true),
                new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        audioAdvSummaryTv = label("", 11f, cDim, true);
        audioAdvSummaryTv.setFontFeatureSettings("tnum");
        audioAdvSummaryTv.setBackground(round(cCtrl, 10));
        audioAdvSummaryTv.setPadding(dp(9), dp(4), dp(9), dp(4));
        advHdr.addView(audioAdvSummaryTv);
        advHdr.setOnClickListener(v -> {
            audioAdvExpanded = !audioAdvExpanded;
            if (audioAdvBody != null) {
                audioAdvBody.setVisibility(audioAdvExpanded ? View.VISIBLE : View.GONE);
            }
            updateAudioAdvSummary();
        });
        audioAdvCard.addView(advHdr);

        audioAdvBody = new LinearLayout(this);
        audioAdvBody.setOrientation(LinearLayout.VERTICAL);
        audioAdvBody.setVisibility(audioAdvExpanded ? View.VISIBLE : View.GONE);
        audioAdvBody.addView(space(10));

        LinearLayout codecRow = new LinearLayout(this);
        codecRow.setGravity(Gravity.CENTER_VERTICAL);
        audioCodecPcmBtn = miniIconBtn("16-bit 无损", cAccentSoft, cAccentText);
        audioCodecPcmBtn.setOnClickListener(v -> applyAudioCodecChoice("pcm"));
        audioCodecF32Btn = miniIconBtn("32-bit 原声", cCtrl, cDim);
        audioCodecF32Btn.setOnClickListener(v -> applyAudioCodecChoice("pcm_f32"));
        audioCodecAdpcmBtn = miniIconBtn("ADPCM", cCtrl, cDim);
        audioCodecAdpcmBtn.setOnClickListener(v -> applyAudioCodecChoice("adpcm"));
        codecRow.addView(label("编码", 11.5f, cDim, false));
        codecRow.addView(hspace(8));
        codecRow.addView(audioCodecPcmBtn, new LinearLayout.LayoutParams(0, dp(32), 1.15f));
        codecRow.addView(hspace(5));
        codecRow.addView(audioCodecF32Btn, new LinearLayout.LayoutParams(0, dp(32), 1.1f));
        codecRow.addView(hspace(5));
        codecRow.addView(audioCodecAdpcmBtn, new LinearLayout.LayoutParams(0, dp(32), 0.85f));
        audioAdvBody.addView(codecRow);
        audioAdvBody.addView(space(6));

        LinearLayout bufRow = new LinearLayout(this);
        bufRow.setGravity(Gravity.CENTER_VERTICAL);
        audioBuf35Btn = miniIconBtn("低延迟 40ms", cCtrl, cDim);
        audioBuf35Btn.setOnClickListener(v -> applyAudioDelayChoice(40));
        audioBuf55Btn = miniIconBtn("均衡 55ms", cAccentSoft, cAccentText);
        audioBuf55Btn.setOnClickListener(v -> applyAudioDelayChoice(55));
        audioBuf90Btn = miniIconBtn("稳态 90ms", cCtrl, cDim);
        audioBuf90Btn.setOnClickListener(v -> applyAudioDelayChoice(90));
        bufRow.addView(label("缓冲", 11.5f, cDim, false));
        bufRow.addView(hspace(8));
        bufRow.addView(audioBuf35Btn, new LinearLayout.LayoutParams(0, dp(32), 1f));
        bufRow.addView(hspace(5));
        bufRow.addView(audioBuf55Btn, new LinearLayout.LayoutParams(0, dp(32), 1f));
        bufRow.addView(hspace(5));
        bufRow.addView(audioBuf90Btn, new LinearLayout.LayoutParams(0, dp(32), 1f));
        audioAdvBody.addView(bufRow);
        audioAdvBody.addView(space(10));

        LinearLayout offRow = new LinearLayout(this);
        offRow.setGravity(Gravity.CENTER_VERTICAL);
        audioOffsetTv = label("偏移校准：0 ms", 12f, cInk, false);
        audioOffsetTv.setFontFeatureSettings("tnum");
        Button offMinus = miniIconBtn("-10", cCtrl, cInk);
        offMinus.setOnClickListener(v -> nudgeAudioOffset(-10));
        Button offZero = miniIconBtn("归零", cCtrl, cDim);
        offZero.setOnClickListener(v -> setAudioOffsetExact(0));
        Button offPlus = miniIconBtn("+10", cCtrl, cInk);
        offPlus.setOnClickListener(v -> nudgeAudioOffset(10));
        offRow.addView(audioOffsetTv, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        offRow.addView(offMinus);
        offRow.addView(hspace(5));
        offRow.addView(offZero);
        offRow.addView(hspace(5));
        offRow.addView(offPlus);
        audioAdvBody.addView(offRow);
        audioAdvBody.addView(space(4));

        audioOffsetSeek = new android.widget.SeekBar(this);
        audioOffsetSeek.setMax(700); // -200 .. +500 ms
        audioOffsetSeek.setProgress(prefs.getAudioLocalOffsetMs() + 200);
        audioOffsetSeek.setOnSeekBarChangeListener(new android.widget.SeekBar.OnSeekBarChangeListener() {
            @Override public void onProgressChanged(android.widget.SeekBar sb, int progress, boolean fromUser) {
                if (fromUser) {
                    int val = progress - 200;
                    audioOffsetTv.setText("偏移校准：" + (val > 0 ? "+" : "") + val + " ms");
                    setAudioOffsetLiveOnly(val);
                }
            }
            @Override public void onStartTrackingTouch(android.widget.SeekBar sb) {
                audioVolDraggingUntilMs = SystemClock.elapsedRealtime() + 5000L;
            }
            @Override public void onStopTrackingTouch(android.widget.SeekBar sb) {
                audioVolDraggingUntilMs = 0L;
                setAudioOffsetExact(sb.getProgress() - 200);
            }
        });
        audioAdvBody.addView(audioOffsetSeek, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(28)));
        audioAdvBody.addView(space(6));

        LinearLayout calActRow = new LinearLayout(this);
        calActRow.setGravity(Gravity.CENTER_VERTICAL);
        audioCalPulseBtn = miniIconBtn("节拍校准", cCtrl, cCyan);
        audioCalPulseBtn.setOnClickListener(v -> toggleHostCalibrationPulse());
        audioAutoAlignBtn = miniIconBtn("自动对齐", cAccentSoft, cAccentText);
        audioAutoAlignBtn.setOnClickListener(v -> requestOrRunAcousticAutoAlign());
        calActRow.addView(audioCalPulseBtn, new LinearLayout.LayoutParams(0, dp(36), 1f));
        calActRow.addView(hspace(8));
        calActRow.addView(audioAutoAlignBtn, new LinearLayout.LayoutParams(0, dp(36), 1f));
        audioAdvBody.addView(calActRow);

        audioAlignResultTv = label("", 11f, cDim, false);
        audioAlignResultTv.setVisibility(View.GONE);
        LinearLayout.LayoutParams arLp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        arLp.topMargin = dp(7);
        audioAdvBody.addView(audioAlignResultTv, arLp);

        audioAdvCard.addView(audioAdvBody);
        audioContentWrap.addView(audioAdvCard);
        audioContentWrap.addView(space(10));

        // Card 4: 多设备路由与实时遥测
        LinearLayout routeCard = card();
        LinearLayout audListHdr = new LinearLayout(this);
        audListHdr.setGravity(Gravity.CENTER_VERTICAL);
        audioSyncedHeaderTv = label("已同步设备", 14.5f, cInk, true);
        audListHdr.addView(audioSyncedHeaderTv, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        Button audDiagBtn = miniIconBtn("诊断日志", cCtrl, cAmber);
        audDiagBtn.setOnClickListener(v -> showAudioDiagDialog());
        audListHdr.addView(audDiagBtn);
        audListHdr.addView(hspace(5));
        Button audRefreshBtn = miniIconBtn("刷新", cCtrl, cDim);
        audRefreshBtn.setOnClickListener(v -> {
            lastAudioDevicesSig = "";
            refreshAudioStatusAsync();
            renderSyncedAudioDevices(lastSyncedAudioDevices);
        });
        audListHdr.addView(audRefreshBtn);
        routeCard.addView(audListHdr);
        routeCard.addView(space(8));

        audioSyncedListBox = new LinearLayout(this);
        audioSyncedListBox.setOrientation(LinearLayout.VERTICAL);
        routeCard.addView(audioSyncedListBox);
        lastAudioDevicesSig = "";

        audioStatsTv = label("", 11f, cCyan, false);
        audioStatsTv.setFontFeatureSettings("tnum");
        audioStatsTv.setVisibility(View.GONE);
        LinearLayout.LayoutParams astLp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        astLp.topMargin = dp(9);
        routeCard.addView(audioStatsTv, astLp);

        audioMediaDiagTv = label("", 10.6f, cDim, false);
        audioMediaDiagTv.setPadding(dp(2), dp(6), dp(2), 0);
        audioMediaDiagTv.setOnClickListener(v -> {
            if (!AuraNotificationListener.isNotificationAccessEnabled(this)) {
                try { startActivity(new Intent("android.settings.ACTION_NOTIFICATION_LISTENER_SETTINGS")); } catch (Throwable ignored) {}
            }
        });
        routeCard.addView(audioMediaDiagTv, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        audioContentWrap.addView(routeCard);
        audioContentWrap.addView(space(10));

        refreshAudioSyncUi();
        renderSyncedAudioDevices(lastSyncedAudioDevices);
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
        pcTrustBadge.setBackground(round(cCtrl, 10));
        pcTrustBadge.setPadding(dp(8), dp(4), dp(8), dp(4));
        hdr.addView(pcTrustBadge);
        telCard.addView(hdr);

        pcErrBox = new LinearLayout(this);
        pcErrBox.setOrientation(LinearLayout.HORIZONTAL);
        pcErrBox.setGravity(Gravity.CENTER_VERTICAL);
        pcErrBox.setVisibility(View.GONE);
        pcErrorTv = label("", 11.5f, cAmber, false);
        wolOfflineBtn = miniIconBtn("唤醒", cCtrl, cCyan);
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

        // 电脑锁屏快捷解锁横幅（零 Emoji、零白边、跟随主题强调色）
        pcLockBanner = new LinearLayout(this);
        pcLockBanner.setOrientation(LinearLayout.HORIZONTAL);
        pcLockBanner.setGravity(Gravity.CENTER_VERTICAL);
        pcLockBanner.setBackground(round(cAccentSoft, 12));
        pcLockBanner.setPadding(dp(12), dp(8), dp(10), dp(8));
        pcLockBanner.setVisibility(View.GONE);
        TextView lockTv = label("电脑已锁屏，支持 Windows Hello PIN / 密码解锁", 12f, cAccentText, true);
        pcLockBanner.addView(lockTv, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        Button lockBtn = miniIconBtn("解锁", cAccent, Color.WHITE);
        lockBtn.setOnClickListener(v -> showRemoteUnlockDialog());
        pcLockBanner.addView(lockBtn);
        pcLockBanner.setOnClickListener(v -> showRemoteUnlockDialog());
        LinearLayout.LayoutParams lockBannerLp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        lockBannerLp.topMargin = dp(8);
        telCard.addView(pcLockBanner, lockBannerLp);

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
        screenHero.setOnClickListener(v -> {
            Intent it = new Intent(this, RemoteScreenActivity.class);
            String curHost = prefs.getHost();
            int curPort = prefs.getPort();
            for (Prefs.SavedPc pc : prefs.getSavedPcs()) {
                if (curHost.equals(pc.host) && curPort == pc.port) {
                    it.putExtra(RemoteScreenActivity.EXTRA_PC_KEY, pc.stableKey());
                    break;
                }
            }
            startActivity(it);
        });
        View airHero = iconActionBtn(R.drawable.ic_air_mouse, "全屏 / 飞鼠", cCtrl, cInk, cCyan);
        airHero.setOnClickListener(v -> startActivity(new Intent(this, FullscreenTouchpadActivity.class)));
        quickLaunch.addView(screenHero, new LinearLayout.LayoutParams(0, dp(40), 1f));
        quickLaunch.addView(hspace(8));
        quickLaunch.addView(airHero, new LinearLayout.LayoutParams(0, dp(40), 1f));
        telCard.addView(quickLaunch);

        Button deskBtn = actionBtn("横屏桌搭 / 流光歌词副屏", cCtrl, cInk);
        deskBtn.setOnClickListener(v -> startActivity(new Intent(this, DeskDisplayActivity.class)));
        LinearLayout.LayoutParams deskLp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(36));
        deskLp.topMargin = dp(8);
        telCard.addView(deskBtn, deskLp);

        LinearLayout toolRow = new LinearLayout(this);
        toolRow.setOrientation(LinearLayout.HORIZONTAL);
        LinearLayout.LayoutParams toolLp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(34));
        toolLp.topMargin = dp(7);
        toolRow.addView(iconToolPill(SaltVectorIconView.KIND_CAMERA, "相机",
                () -> startActivity(new Intent(this, CameraSnapActivity.class))),
                new LinearLayout.LayoutParams(0, dp(34), 1f));
        toolRow.addView(hspace(5));
        toolRow.addView(iconToolPill(SaltVectorIconView.KIND_LASER, "激光笔",
                () -> startActivity(new Intent(this, PptPresenterActivity.class))),
                new LinearLayout.LayoutParams(0, dp(34), 1f));
        toolRow.addView(hspace(5));
        toolRow.addView(iconToolPill(SaltVectorIconView.KIND_SNIPPET, "片段库",
                this::openSnippetVaultDialog),
                new LinearLayout.LayoutParams(0, dp(34), 1f));
        toolRow.addView(hspace(5));
        toolRow.addView(iconToolPill(SaltVectorIconView.KIND_EYE, "哨兵",
                this::openWatcherDialog),
                new LinearLayout.LayoutParams(0, dp(34), 1f));
        telCard.addView(toolRow, toolLp);

        trustBtn = actionBtn("申请设为信任设备", cAccent, Color.WHITE);
        trustBtn.setOnClickListener(v -> startTrustRequest());
        LinearLayout.LayoutParams tlp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(40));
        tlp.topMargin = dp(8);
        trustBtn.setVisibility(prefs.isTrusted() ? View.GONE : View.VISIBLE);
        telCard.addView(trustBtn, tlp);
        remoteContentWrap.addView(telCard);
        remoteContentWrap.addView(space(10));

        // Card 2: AI 助手（额度进度 + 待审批 + 编队）
        LinearLayout askCard = card();
        askCard.setLayoutTransition(makeSmoothTransition());
        LinearLayout aiHdr = new LinearLayout(this);
        aiHdr.setGravity(Gravity.CENTER_VERTICAL);
        TextView aiTitleTv = label("AI 助手", 15, cInk, true);
        aiTitleTv.setSingleLine(true);
        aiHdr.addView(aiTitleTv, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        aiQuotaRefreshBtn = miniIconBtn("刷新", cCtrl, cInk);
        aiQuotaRefreshBtn.setOnClickListener(v -> {
            if (!prefs.hasConnection()) { toast("请先连接电脑"); return; }
            aiQuotaRefreshBtn.setEnabled(false);
            aiQuotaRefreshBtn.setText("刷新中…");
            new Thread(() -> {
                boolean ok = AuraClient.postAiQuotaRefresh(prefs);
                main.post(() -> {
                    aiQuotaRefreshBtn.setEnabled(true);
                    aiQuotaRefreshBtn.setText("刷新");
                    toast(ok ? "已触发电脑刷新 AI 额度" : "触发额度刷新失败");
                    if (ok) main.postDelayed(this::refreshRemoteAsync, 1200L);
                });
            }, "aura-ai-qref").start();
        });
        aiDoneAlarmBtn = miniIconBtn(prefs.isAiDoneAlarmEnabled() ? "完工提醒 开" : "完工提醒 关",
                prefs.isAiDoneAlarmEnabled() ? cAccentSoft : cCtrl,
                prefs.isAiDoneAlarmEnabled() ? cAccentText : cDim);
        aiDoneAlarmBtn.setOnClickListener(v -> {
            boolean next = !prefs.isAiDoneAlarmEnabled();
            prefs.setAiDoneAlarmEnabled(next);
            aiDoneAlarmBtn.setText(next ? "完工提醒 开" : "完工提醒 关");
            aiDoneAlarmBtn.setBackground(round(next ? cAccentSoft : cCtrl, 9));
            aiDoneAlarmBtn.setTextColor(next ? cAccentText : cDim);
        });
        aiHdr.addView(aiQuotaRefreshBtn);
        aiHdr.addView(hspace(5));
        aiHdr.addView(aiDoneAlarmBtn);
        aiHdr.addView(hspace(5));
        aiHeaderBadge = label("空闲", 11f, cDim, true);
        aiHeaderBadge.setBackground(round(cCtrl, 10));
        aiHeaderBadge.setPadding(dp(8), dp(3), dp(8), dp(3));
        aiHdr.addView(aiHeaderBadge);
        askCard.addView(aiHdr);

        aiConflictBox = new LinearLayout(this);
        aiConflictBox.setBackground(round(Color.argb(44, 239, 68, 68), 10));
        aiConflictBox.setPadding(dp(10), dp(7), dp(10), dp(7));
        aiConflictBox.setVisibility(View.GONE);
        aiConflictTv = label("", 11.5f, cRed, true);
        aiConflictBox.addView(aiConflictTv);
        LinearLayout.LayoutParams cfLp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        cfLp.topMargin = dp(8);
        askCard.addView(aiConflictBox, cfLp);

        askListBox = new LinearLayout(this);
        askListBox.setOrientation(LinearLayout.VERTICAL);
        askCard.addView(askListBox);

        aiQuotaBox = new LinearLayout(this);
        aiQuotaBox.setOrientation(LinearLayout.VERTICAL);
        askCard.addView(aiQuotaBox);

        aiFleetBox = new LinearLayout(this);
        aiFleetBox.setOrientation(LinearLayout.VERTICAL);
        askCard.addView(aiFleetBox);
        remoteContentWrap.addView(askCard);
        remoteContentWrap.addView(space(10));

        // Card 3: 精简屏幕亮度控制（媒体播控已合并至音频页）
        brightCard = card();
        brightCard.setVisibility(View.GONE);
        brightSlider = new RelativeCapsuleSliderView(this);
        brightSlider.configureColors(cAmber, cCtrl, Color.TRANSPARENT, cInk, cDim);
        brightSlider.setTitle("屏幕亮度");
        brightSlider.setValue(70);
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
        brightCard.addView(brightSlider, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(42)));
        LinearLayout.LayoutParams brCardLp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        brCardLp.bottomMargin = dp(10);
        remoteContentWrap.addView(brightCard, brCardLp);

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
            if (checked && tabScrolls[TAB_REMOTE] != null) {
                main.postDelayed(() -> {
                    if (tabScrolls[TAB_REMOTE] != null) {
                        tabScrolls[TAB_REMOTE].smoothScrollBy(0, dp(240));
                    }
                }, 150L);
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

        // Card 5: 电源控制（3×2 精简布局：息屏不锁屏/唤醒解锁 + 锁屏/静音锁屏 + 休眠/关机）
        LinearLayout pwrCard = card();
        pwrCard.addView(label("电源控制", 15, cInk, true));
        pwrCard.addView(space(10));
        LinearLayout pwrRow1 = new LinearLayout(this);
        pwrHangupTile = iconTileBtn(R.drawable.ic_screen_off, pcHangupActive ? "黑屏中 · 亮屏" : "息屏（不锁屏）",
                pcHangupActive ? cAccentSoft : cCtrl,
                pcHangupActive ? cAccentText : cInk,
                pcHangupActive ? cAccent : cCyan);
        pwrHangupTile.setOnClickListener(v -> {
            v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
            sendPower("hangup_toggle");
            main.postDelayed(this::refreshRemoteAsync, 400L);
        });
        pwrUnlockTile = iconTileBtn(R.drawable.ic_lock, pcScreenLocked ? "一键解锁" : "唤醒解锁",
                pcScreenLocked ? cAccentSoft : cCtrl,
                pcScreenLocked ? cAccentText : cInk,
                pcScreenLocked ? cAccent : cAmber);
        pwrUnlockTile.setOnClickListener(v -> {
            v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
            showRemoteUnlockDialog();
        });
        pwrRow1.addView(pwrHangupTile, new LinearLayout.LayoutParams(0, dp(64), 1f));
        pwrRow1.addView(hspace(8));
        pwrRow1.addView(pwrUnlockTile, new LinearLayout.LayoutParams(0, dp(64), 1f));
        pwrCard.addView(pwrRow1);
        pwrCard.addView(space(8));
        LinearLayout pwrRow2 = new LinearLayout(this);
        View bLock = iconTileBtn(R.drawable.ic_lock, "锁屏", cCtrl, cInk, cAmber);
        bLock.setOnClickListener(v -> sendPower("lock"));
        View bBoss = iconTileBtn(R.drawable.ic_mute, "静音锁屏", cCtrl, cInk, cRed);
        bBoss.setOnClickListener(v -> {
            v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
            sendPower("mute_and_lock");
        });
        pwrRow2.addView(bLock, new LinearLayout.LayoutParams(0, dp(64), 1f));
        pwrRow2.addView(hspace(8));
        pwrRow2.addView(bBoss, new LinearLayout.LayoutParams(0, dp(64), 1f));
        pwrCard.addView(pwrRow2);
        pwrCard.addView(space(8));

        LinearLayout pwrRow3 = new LinearLayout(this);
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
        pwrRow3.addView(bSleep, new LinearLayout.LayoutParams(0, dp(64), 1f));
        pwrRow3.addView(hspace(8));
        pwrRow3.addView(bShutdown, new LinearLayout.LayoutParams(0, dp(64), 1f));
        pwrCard.addView(pwrRow3);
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
        updateClipBgStatusLabel();
    }

    private void updateClipBgStatusLabel() {
        if (clipBgStatusTv == null) return;
        if (RootClipboardBridge.isClipEventActive()) {
            clipBgStatusTv.setText("后台通道：" + RootClipboardBridge.getModeLabel() + "（免开 App 秒同步）");
            clipBgStatusTv.setTextColor(cGreen);
        } else if (ShizukuClient.isClipEventActive()) {
            clipBgStatusTv.setText("后台通道：Shizuku 实时监听（免开 App 秒同步）");
            clipBgStatusTv.setTextColor(cGreen);
        } else if (PrivilegeManager.hasCachedPrivilege()) {
            clipBgStatusTv.setText("后台通道：特权引擎启动中…");
            clipBgStatusTv.setTextColor(cAmber);
        } else {
            clipBgStatusTv.setText("后台通道：受 Android 10+ 限制，开启 Root 或 Shizuku 可免开 App 同步");
            clipBgStatusTv.setTextColor(cDim);
        }
    }

    private void sendMedia(String act) {
        new Thread(() -> {
            boolean ok = AuraClient.postMedia(prefs, act);
            main.post(() -> toast(ok ? "指令已发送" : "失败，请检查连接"));
        }).start();
    }

    private void showRemoteUnlockDialog() {
        final AuraClient.Endpoint ep = AuraClient.Endpoint.fromPrefs(prefs);
        final String pcKey = ep.key;
        final String[] credMode = new String[]{prefs.getSavedUnlockCredType(pcKey)};
        LinearLayout body = new LinearLayout(this);
        body.setOrientation(LinearLayout.VERTICAL);
        body.setPadding(dp(20), dp(12), dp(20), dp(6));

        String stateLine = pcScreenLocked
                ? (pcUnlockHelperReady
                    ? "电脑当前已锁屏；若启用 Windows Hello 人脸/指纹，将自动切换至所选 PIN 或登录密码输入框。"
                    : "电脑处于锁屏状态；尚未安装锁屏解锁助手服务，当前仅支持唤醒屏幕。")
                : (pcUnlockHelperReady
                    ? "电脑当前未锁屏；若处于纯黑息屏状态，点击后将直接亮屏恢复桌面。"
                    : "可唤醒屏幕；锁屏时若需输入 PIN 或密码，请先在电脑设置 → 局域网快传中安装助手服务。");
        final TextView hintTv = label(stateLine, 12f, cDim, false);
        body.addView(hintTv);
        body.addView(space(10));

        // 凭据类型分段胶囊：Windows Hello PIN / 登录密码（零白边、零 Emoji、跟随主题色）
        LinearLayout segWrap = new LinearLayout(this);
        segWrap.setOrientation(LinearLayout.HORIZONTAL);
        segWrap.setBackground(round(cCtrl, 12));
        segWrap.setPadding(dp(3), dp(3), dp(3), dp(3));
        final TextView pinPill = label("Windows Hello PIN", 12.2f, cInk, true);
        pinPill.setGravity(Gravity.CENTER);
        pinPill.setPadding(dp(8), dp(8), dp(8), dp(8));
        final TextView pwdPill = label("登录密码", 12.2f, cInk, true);
        pwdPill.setGravity(Gravity.CENTER);
        pwdPill.setPadding(dp(8), dp(8), dp(8), dp(8));
        segWrap.addView(pinPill, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        segWrap.addView(pwdPill, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        body.addView(segWrap);
        body.addView(space(10));

        final EditText secretEt = edit("", "输入 Windows Hello PIN",
                InputType.TYPE_CLASS_NUMBER | InputType.TYPE_NUMBER_VARIATION_PASSWORD);
        body.addView(secretEt);
        body.addView(space(6));

        final android.widget.CheckBox alphaPinCb = new android.widget.CheckBox(this);
        alphaPinCb.setText("含字母/符号 PIN");
        alphaPinCb.setTextColor(cDim);
        alphaPinCb.setTextSize(12f);
        body.addView(alphaPinCb);

        final android.widget.CheckBox remCb = new android.widget.CheckBox(this);
        remCb.setTextColor(cDim);
        remCb.setTextSize(12f);
        body.addView(remCb);

        final Runnable applyModeUi = () -> {
            boolean isPin = "pin".equals(credMode[0]);
            pinPill.setBackground(isPin ? round(cAccentSoft, 9) : null);
            pinPill.setTextColor(isPin ? cAccentText : cDim);
            pwdPill.setBackground(!isPin ? round(cAccentSoft, 9) : null);
            pwdPill.setTextColor(!isPin ? cAccentText : cDim);
            alphaPinCb.setVisibility(isPin ? View.VISIBLE : View.GONE);
            if (isPin) {
                secretEt.setHint("输入 Windows Hello PIN");
                secretEt.setInputType(alphaPinCb.isChecked()
                        ? (InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_PASSWORD)
                        : (InputType.TYPE_CLASS_NUMBER | InputType.TYPE_NUMBER_VARIATION_PASSWORD));
                remCb.setText("在本机记住此 PIN（仅存本机私有配置）");
            } else {
                secretEt.setHint("输入 Windows 登录密码");
                secretEt.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_PASSWORD);
                remCb.setText("在本机记住此密码（仅存本机私有配置）");
            }
            String saved = prefs.getSavedUnlockSecret(pcKey, credMode[0]);
            secretEt.setText(saved);
            if (!saved.isEmpty()) secretEt.setSelection(saved.length());
            remCb.setChecked(!saved.isEmpty());
        };
        applyModeUi.run();

        pinPill.setOnClickListener(v -> {
            if ("pin".equals(credMode[0])) return;
            credMode[0] = "pin";
            prefs.setSavedUnlockCredType(pcKey, "pin");
            applyModeUi.run();
        });
        pwdPill.setOnClickListener(v -> {
            if ("password".equals(credMode[0])) return;
            credMode[0] = "password";
            prefs.setSavedUnlockCredType(pcKey, "password");
            applyModeUi.run();
        });
        alphaPinCb.setOnCheckedChangeListener((buttonView, checked) -> {
            if ("pin".equals(credMode[0])) {
                int pos = secretEt.getSelectionStart();
                secretEt.setInputType(checked
                        ? (InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_PASSWORD)
                        : (InputType.TYPE_CLASS_NUMBER | InputType.TYPE_NUMBER_VARIATION_PASSWORD));
                if (pos >= 0 && pos <= secretEt.length()) secretEt.setSelection(pos);
            }
        });

        new AlertDialog.Builder(this, dialogTheme())
                .setTitle("唤醒并解锁 " + prefs.getPcName())
                .setView(body)
                .setPositiveButton("唤醒并解锁", (d, w) -> {
                    final String mode = credMode[0];
                    final String secret = secretEt.getText().toString();
                    prefs.setSavedUnlockCredType(pcKey, mode);
                    if (remCb.isChecked() && !secret.isEmpty()) {
                        prefs.setSavedUnlockSecret(pcKey, mode, secret);
                    } else {
                        prefs.setSavedUnlockSecret(pcKey, mode, "");
                    }
                    if (secret.isEmpty()) {
                        sendPower("wake");
                        main.postDelayed(this::refreshRemoteAsync, 350L);
                        return;
                    }
                    final String modeLabel = "pin".equals(mode) ? "PIN" : "登录密码";
                    new Thread(() -> {
                        try {
                            JSONObject r = AuraClient.postRemoteUnlock(prefs, ep, secret, mode);
                            boolean ok = r.optBoolean("ok", false);
                            boolean unlocked = r.optBoolean("unlocked", false);
                            boolean already = r.optBoolean("already_unlocked", false);
                            String code = r.optString("code", "");
                            String err = r.optString("error", "");
                            final String msg;
                            if (already) msg = "已唤醒屏幕（电脑未锁屏）";
                            else if (unlocked) msg = "已使用 " + modeLabel + " 唤醒并解锁电脑";
                            else if ("helper_not_installed".equals(code) || "helper_not_installed".equals(err)) {
                                msg = "已唤醒屏幕；请先在电脑设置 → 局域网快传安装/更新锁屏解锁助手服务";
                            } else if ("pin_not_available".equals(code) || "password_not_available".equals(code)) {
                                msg = err.isEmpty() ? ("锁屏界面未找到" + modeLabel + "输入框") : err;
                            } else if ("still_locked".equals(code) || "still_locked".equals(err)) {
                                msg = "已输入 " + modeLabel + "，但电脑仍处于锁屏状态，请核对是否选对了 PIN / 密码";
                            } else {
                                msg = ok ? "已唤醒屏幕" : ("解锁失败：" + err);
                            }
                            main.post(() -> {
                                toast(msg);
                                main.postDelayed(this::refreshRemoteAsync, 400L);
                            });
                        } catch (Throwable e) {
                            final String em = e.getMessage() == null ? "解锁请求失败" : e.getMessage();
                            main.post(() -> toast(em));
                        }
                    }, "aura-unlock").start();
                })
                .setNeutralButton("仅唤醒屏幕", (d, w) -> {
                    sendPower("wake");
                    main.postDelayed(this::refreshRemoteAsync, 350L);
                })
                .setNegativeButton("取消", null)
                .show();
    }

    private void refreshPowerStateUi() {
        if (pcLockBanner != null) {
            pcLockBanner.setVisibility(pcScreenLocked ? View.VISIBLE : View.GONE);
        }
        if (pwrHangupTile instanceof LinearLayout) {
            LinearLayout t = (LinearLayout) pwrHangupTile;
            t.setBackground(round(pcHangupActive ? cAccentSoft : cCtrl, 14));
            if (t.getChildCount() >= 2 && t.getChildAt(1) instanceof TextView) {
                TextView tv = (TextView) t.getChildAt(1);
                tv.setText(pcHangupActive ? "黑屏中 · 亮屏" : "息屏（不锁屏）");
                tv.setTextColor(pcHangupActive ? cAccentText : cInk);
            }
        }
        if (pwrUnlockTile instanceof LinearLayout) {
            LinearLayout t = (LinearLayout) pwrUnlockTile;
            t.setBackground(round(pcScreenLocked ? cAccentSoft : cCtrl, 14));
            if (t.getChildCount() >= 2 && t.getChildAt(1) instanceof TextView) {
                TextView tv = (TextView) t.getChildAt(1);
                tv.setText(pcScreenLocked ? "一键解锁" : "唤醒解锁");
                tv.setTextColor(pcScreenLocked ? cAccentText : cInk);
            }
        }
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
                // 聚合全部已启用同步电脑的待审批 AI 请求（来源 PC 单独标记，审批精准回源）
                JSONArray mergedAsks = new JSONArray();
                String actHost = prefs.getHost();
                int actPort = prefs.getPort();
                String actName = prefs.getPcName();
                String actKey = "";
                java.util.List<Prefs.SavedPc> syncPcs = prefs.getSyncEnabledPcs();
                for (Prefs.SavedPc sp : syncPcs) {
                    if (actHost.equals(sp.host) && actPort == sp.port) { actKey = sp.stableKey(); break; }
                }
                JSONArray selfAsks = rm.optJSONArray("pending_asks");
                if (selfAsks != null) {
                    for (int i = 0; i < selfAsks.length(); i++) {
                        JSONObject a = selfAsks.optJSONObject(i);
                        if (a == null) continue;
                        JSONObject copy = new JSONObject(a.toString());
                        copy.put("_pc_key", actKey);
                        copy.put("_pc_name", actName);
                        mergedAsks.put(copy);
                    }
                }
                for (Prefs.SavedPc sp : syncPcs) {
                    if (actHost.equals(sp.host) && actPort == sp.port) continue;
                    try {
                        JSONObject other = AuraClient.fetchRemoteStatus(prefs, AuraClient.Endpoint.fromSavedPc(prefs, sp));
                        JSONArray oAsks = other.optJSONArray("pending_asks");
                        if (oAsks != null) {
                            for (int i = 0; i < oAsks.length(); i++) {
                                JSONObject a = oAsks.optJSONObject(i);
                                if (a == null) continue;
                                JSONObject copy = new JSONObject(a.toString());
                                copy.put("_pc_key", sp.stableKey());
                                copy.put("_pc_name", sp.name);
                                mergedAsks.put(copy);
                            }
                        }
                    } catch (Throwable ignored) {}
                }
                rm.put("pending_asks", mergedAsks);
                prefs.setCachedTelemetryJson(rm.toString());
                JSONObject audSt = null;
                final AuraClient.Endpoint finalAudEp = AuraForegroundService.resolveActiveMediaEndpoint(prefs);
                try {
                    if (finalAudEp != null && finalAudEp.hasConnection()) {
                        audSt = AuraClient.fetchAudioStatus(prefs, finalAudEp);
                    }
                } catch (Throwable ignored) {}
                final JSONObject finalAudSt = audSt;
                AuraStatusWidgetProvider.updateAll(this);
                main.post(() -> {
                    firstRemoteLoaded = true;
                    refreshActivePcChip();
                    statusBadge.setText(formatStatusBadge(true, false));
                    statusBadge.setTextColor(cGreen);
                    if (pcErrBox != null) pcErrBox.setVisibility(View.GONE);
                    updateRemoteViews(rm);
                    if (finalAudSt != null) updateAudioStatusView(finalAudEp, finalAudSt);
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

        pcScreenLocked = rm.optBoolean("screen_locked", false);
        pcHangupActive = rm.optBoolean("hangup_active", false);
        pcUnlockHelperReady = rm.optBoolean("unlock_helper_ready", false);
        refreshPowerStateUi();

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
        String mLyricSub = rm.optString("media_lyric_sub", "").trim();
        boolean playing = rm.optBoolean("media_playing", false);
        long mPos = rm.optLong("media_pos_ms", 0L);
        long mDur = rm.optLong("media_dur_ms", 0L);
        String covHash = rm.optString("media_cover_hash", "").trim();
        if (!AudioShareCaptureService.getLiveState().active && !AudioSyncService.getLiveState().active) {
            if (!mTitle.isEmpty()) {
                try {
                    JSONObject snapNp = new JSONObject();
                    snapNp.put("title", mTitle);
                    snapNp.put("artist", mArtist);
                    snapNp.put("playing", playing);
                    snapNp.put("lyric_line", mLyric);
                    snapNp.put("lyric_sub", mLyricSub);
                    snapNp.put("position_ms", Math.max(0L, mPos));
                    snapNp.put("duration_ms", Math.max(0L, mDur));
                    snapNp.put("cover_hash", covHash);
                    updateSongCardFromJson(snapNp, true);
                } catch (Throwable ignored) {}
            } else {
                updateSongCardFromJson(null, false);
            }
        }
        if (audioPcVolSlider != null) {
            if (!rm.isNull("volume_pct") && !audioPcVolSlider.isDragging()
                    && SystemClock.elapsedRealtime() >= pcVolDraggingUntilMs) {
                audioPcVolPct = Math.max(0, Math.min(100, rm.optInt("volume_pct")));
                audioPcVolSlider.setValue(audioPcVolPct);
            }
            audioPcMutedNow = rm.optBoolean("volume_muted", false);
            audioPcVolSlider.setMuted(audioPcMutedNow);
            audioPcVolSlider.setIconResource(
                    audioPcMutedNow ? R.drawable.ic_mute : R.drawable.ic_volume,
                    audioPcMutedNow ? cRed : (audioMusicStyled ? audioCurPalette.text : cInk));
        }
        if (brightSlider != null) {
            boolean hasBright = !rm.isNull("brightness_pct");
            if (brightCard != null) brightCard.setVisibility(hasBright ? View.VISIBLE : View.GONE);
            if (hasBright && !brightSlider.isDragging()) {
                brightSlider.setValue(Math.max(0, Math.min(100, rm.optInt("brightness_pct"))));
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
            int pFace = rm.optInt("pet_face_style", 0);
            int pHat = rm.optInt("pet_hat_style", 0);
            int pHp = rm.optInt("pet_headphone_style", 0);
            int pOut = 0;
            JSONArray outArr = rm.optJSONArray("pet_outline_rgb");
            if (outArr != null && outArr.length() >= 3) {
                pOut = Color.rgb(outArr.optInt(0), outArr.optInt(1), outArr.optInt(2));
            }
            int pInk = 0;
            JSONArray inkArr = rm.optJSONArray("pet_ink_rgb");
            if (inkArr != null && inkArr.length() >= 3) {
                pInk = Color.rgb(inkArr.optInt(0), inkArr.optInt(1), inkArr.optInt(2));
            }
            int pBuddyShape = rm.optInt("pet_ai_buddy_shape", 0);
            boolean pBuddyOn = rm.optBoolean("pet_ai_buddy_enabled", false);
            petOrb.setPetState(ps);
            petOrb.setFullMascotAppearance(pShape, pRgb, pFace, pHat, pHp, pOut, pInk, pSleep, pBuddyShape, pBuddyOn);
            petOrb.setAiFleetStatus(busyCnt, waitCnt, doneCnt, leadTool);
            if (petStateBadge != null) petStateBadge.setText(pSleep ? "小憩中" : petStateLabel(ps));
            if (petSleepBtn != null) petSleepBtn.setText(pSleep ? "唤醒" : "哄睡");
            if (petStatsBadge != null) {
                int days = Math.max(1, rm.optInt("pet_companion_days", 1));
                int aff = rm.optInt("pet_affinity", 0);
                int today = rm.optInt("pet_today_interactions", 0);
                petStatsBadge.setText("陪伴 " + days + " 天 · 亲密度 " + aff + " · 今日 " + today + " 次");
            }
            boolean onPhone = rm.optBoolean("pet_on_phone", currentPetOnPhone);
            currentPetOnPhone = onPhone;
            petOrb.setVisitingHere(onPhone);
            if (petTravelBtn != null) petTravelBtn.setText(onPhone ? "送岛仔回电脑" : "接岛仔来手机");
            if (petGameBadge != null) {
                int fish = rm.optInt("pet_fish_caught", 0);
                int sp = rm.optInt("pet_fish_species_count", 0);
                int pong = rm.optInt("pet_pong_best", 0);
                petGameBadge.setText("钓鱼 " + fish + " 条 (图鉴 " + sp + "/6) · 弹球最高 " + pong + " 分");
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
            boolean hasProgress = pRun || rem < tot;
            pomoToggleBtn.setText(pRun ? "暂停" : (hasProgress ? "继续" : ("focus".equals(pPhase) ? "开始专注" : "开始休息")));
            if (pomoStopBtn != null) {
                pomoStopBtn.setText(hasProgress ? "停止" : "重置");
                pomoStopBtn.setBackground(round(hasProgress ? Color.argb(48, 239, 68, 68) : cCtrl, 13));
                pomoStopBtn.setTextColor(hasProgress ? Color.parseColor("#FCA5A5") : cInk);
            }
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
        JSONArray quotasArr = rm.optJSONArray("ai_quotas");
        String qSig = (quotasArr == null ? "[]" : quotasArr.toString()) + "|" + aiQuotasExpanded;
        if (aiQuotaBox != null && !qSig.equals(lastQuotasSig)) {
            lastQuotasSig = qSig;
            renderAiQuotas(quotasArr);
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
                    int pidVal = ag.optInt("pid", 0);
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
                    final String fTool = tool, fProj = proj, fState = st, fStep = step;
                    final int fPid = pidVal;
                    ar.setOnClickListener(v -> openAiSupervisorDialog(fTool, fProj, fPid, fState, fStep));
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
                    final String srcKey = a.optString("_pc_key", "");
                    final String srcName = a.optString("_pc_name", "");
                    AuraClient.Endpoint foundEp = AuraClient.Endpoint.fromPrefs(prefs);
                    if (!srcKey.isEmpty()) {
                        for (Prefs.SavedPc sp : prefs.getSavedPcs()) {
                            if (srcKey.equals(sp.stableKey())) { foundEp = AuraClient.Endpoint.fromSavedPc(prefs, sp); break; }
                        }
                    }
                    final AuraClient.Endpoint targetEp = foundEp;
                    String prefix = (prefs.getSavedPcs().size() > 1 && !srcName.isEmpty()) ? ("[" + srcName + "] ") : "";
                    askListBox.addView(space(6));
                    askListBox.addView(label(prefix + a.optString("tool") + " · " + a.optString("title"), 13, cInk, true));
                    LinearLayout ar = new LinearLayout(this);
                    Button allow = actionBtn("允许", cGreen, isDark ? Color.BLACK : Color.WHITE);
                    allow.setOnClickListener(v -> new Thread(() -> {
                        AuraClient.postAiAsk(prefs, targetEp, aid, "allow");
                        main.post(() -> { toast("已允许 (" + targetEp.name + ")"); refreshRemoteAsync(); });
                    }).start());
                    Button deny = actionBtn("拒绝", cRed, Color.WHITE);
                    deny.setOnClickListener(v -> new Thread(() -> {
                        AuraClient.postAiAsk(prefs, targetEp, aid, "deny");
                        main.post(() -> { toast("已拒绝 (" + targetEp.name + ")"); refreshRemoteAsync(); });
                    }).start());
                    ar.addView(allow, new LinearLayout.LayoutParams(0, dp(38), 1f));
                    ar.addView(hspace(8));
                    ar.addView(deny, new LinearLayout.LayoutParams(0, dp(38), 1f));
                    askListBox.addView(ar);
                }
            }
        }
    }

    private void onToggleAudioListen() {
        AudioSyncService.LiveState st = AudioSyncService.getLiveState();
        if (st.active) {
            AudioSyncService.stopService(this);
            return;
        }
        // 与「广播手机音频」严格互斥防回环
        if (AudioShareCaptureService.getLiveState().active) {
            AudioShareCaptureService.stopService(this);
        }
        java.util.List<Prefs.SavedPc> pcs = prefs.getSyncEnabledPcs();
        if (pcs.isEmpty() && !prefs.hasConnection()) {
            toast("请先连接一台电脑");
            return;
        }
        if (pcs.size() > 1) {
            showPcCardPickerDialog(
                    "选择收听电脑",
                    "点选要同步播放声音的主机",
                    pcs,
                    prefs.getAudioTargetPcKey(),
                    "当前",
                    pick -> {
                        prefs.setAudioTargetPcKey(pick.stableKey());
                        AudioSyncService.startForPc(this, pick.stableKey(), prefs.getAudioCodec());
                    }
            );
        } else {
            String key = pcs.isEmpty() ? "" : pcs.get(0).stableKey();
            prefs.setAudioTargetPcKey(key);
            AudioSyncService.startForPc(this, key, prefs.getAudioCodec());
        }
    }

    private void onToggleAudioShare() {
        AudioShareCaptureService.UplinkState ust = AudioShareCaptureService.getLiveState();
        if (ust.active) {
            AudioShareCaptureService.stopService(this);
            return;
        }
        if (AudioSyncService.getLiveState().active) {
            AudioSyncService.stopService(this);
        }
        if (!prefs.hasConnection()) {
            toast("请先连接一台电脑");
            return;
        }
        final java.util.List<Prefs.SavedPc> pcs = prefs.getSavedPcs();
        if (pcs.size() >= 2) {
            showMultiPcAudioShareDialog(pcs);
        } else {
            String[] keys = pcs.isEmpty() ? new String[0] : new String[]{pcs.get(0).stableKey()};
            showAudioShareModePicker(keys);
        }
    }

    private void showMultiPcAudioShareDialog(final java.util.List<Prefs.SavedPc> pcs) {
        final Dialog dlg = new Dialog(this);
        final boolean[] checked = new boolean[pcs.size()];
        java.util.Arrays.fill(checked, true);

        LinearLayout sheet = newThemedSheetBody("多设备同步广播", "可同时勾选多台电脑并发扇出", dlg);

        final Button confirmBtn = actionBtn("下一步（" + pcs.size() + " 台）", cAccent, contrastOn(cAccent));
        final LinearLayout listBox = new LinearLayout(this);
        listBox.setOrientation(LinearLayout.VERTICAL);
        for (int i = 0; i < pcs.size(); i++) {
            final int idx = i;
            final Prefs.SavedPc pc = pcs.get(i);
            final LinearLayout row = new LinearLayout(this);
            row.setOrientation(LinearLayout.HORIZONTAL);
            row.setGravity(Gravity.CENTER_VERTICAL);
            row.setPadding(dp(12), dp(11), dp(12), dp(11));
            final TextView mark = label("✓", 13f, contrastOn(cAccent), true);
            mark.setGravity(Gravity.CENTER);
            final Runnable paintRow = () -> {
                boolean on = checked[idx];
                row.setBackground(round(on ? cAccentSoft : cCtrl, 15));
                mark.setBackground(round(on ? cAccent : (isDark ? Color.parseColor("#334155") : Color.parseColor("#DCE3EE")), 12));
                mark.setText(on ? "✓" : "");
                int sel = 0;
                for (boolean b : checked) if (b) sel++;
                confirmBtn.setText(sel > 0 ? ("下一步（" + sel + " 台）") : "请至少选 1 台");
            };
            row.addView(mark, new LinearLayout.LayoutParams(dp(24), dp(24)));
            row.addView(hspace(10));
            LinearLayout info = new LinearLayout(this);
            info.setOrientation(LinearLayout.VERTICAL);
            info.addView(label(pc.name, 14f, cInk, true));
            TextView sub = label(pc.host + ":" + pc.port, 11.5f, cDim, false);
            sub.setTypeface(Typeface.MONOSPACE);
            info.addView(sub);
            row.addView(info, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
            paintRow.run();
            row.setOnClickListener(v -> { checked[idx] = !checked[idx]; paintRow.run(); });
            LinearLayout.LayoutParams rlp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            if (i > 0) rlp.topMargin = dp(8);
            listBox.addView(row, rlp);
        }
        sheet.addView(listBox);
        sheet.addView(space(14));
        confirmBtn.setOnClickListener(v -> {
            java.util.List<String> keys = new ArrayList<>();
            for (int i = 0; i < pcs.size(); i++) if (checked[i]) keys.add(pcs.get(i).stableKey());
            if (keys.isEmpty()) { toast("请至少选择一台电脑"); return; }
            dlg.dismiss();
            showAudioShareModePicker(keys.toArray(new String[0]));
        });
        sheet.addView(confirmBtn, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(44)));
        presentThemedSheet(dlg, sheet);
    }

    private void toggleAudioSendForPc(String pcKey) {
        if (AudioSyncService.getLiveState().active) {
            AudioSyncService.stopService(this);
        }
        AudioShareCaptureService.UplinkState ust = AudioShareCaptureService.getLiveState();
        if (ust.active) {
            java.util.LinkedHashSet<String> cur = new java.util.LinkedHashSet<>(AudioShareCaptureService.getLiveTargetKeys());
            if (!cur.remove(pcKey)) {
                cur.add(pcKey);
            }
            AudioShareCaptureService.updateTargets(this, cur.toArray(new String[0]));
            toast(cur.isEmpty() ? "已停止音频共享" : ("已实时更新广播目标：" + cur.size() + " 台"));
            lastAudioDevicesSig = "";
            main.postDelayed(() -> {
                refreshAudioSyncUi();
                renderSyncedAudioDevices(lastSyncedAudioDevices);
            }, 250);
        } else {
            showAudioShareModePicker(new String[]{pcKey});
        }
    }

    private void showAudioDiagDialog() {
        AudioDiagLog.init(this);
        final Dialog dlg = new Dialog(this);
        LinearLayout sheet = newThemedSheetBody("音频共享诊断日志", "实时采集与收听链路诊断记录", dlg);

        String raw = AudioDiagLog.dumpText();
        final TextView logTv = label(raw.isEmpty() ? "暂无日志，请先开启收听或广播音频后再查看。" : raw, 10f, cInk, false);
        logTv.setTypeface(Typeface.MONOSPACE);
        logTv.setTextIsSelectable(true);
        ScrollView sv = new ScrollView(this);
        sv.setVerticalScrollBarEnabled(false);
        sv.setBackground(round(cLogBg, 12));
        sv.setPadding(dp(10), dp(8), dp(10), dp(8));
        sv.addView(logTv);
        sheet.addView(sv, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(280)));
        sheet.addView(space(12));

        LinearLayout btns = new LinearLayout(this);
        Button copyB = actionBtn("复制", cCtrl, cInk);
        copyB.setOnClickListener(v -> {
            ClipboardManager cm = (ClipboardManager) getSystemService(CLIPBOARD_SERVICE);
            if (cm != null) cm.setPrimaryClip(ClipData.newPlainText("AudioDiagLog", AudioDiagLog.dumpText()));
            toast("诊断日志已复制 ✓");
        });
        Button expB = actionBtn("导出文件", cAccent, contrastOn(cAccent));
        expB.setOnClickListener(v -> {
            Uri u = AudioDiagLog.exportToDownloads(this);
            toast(u != null ? "已导出 Download/AuraIsle/AuraIsle-audio-diag.log" : "导出失败");
        });
        Button clrB = actionBtn("清空", cCtrl, cRed);
        clrB.setOnClickListener(v -> {
            AudioDiagLog.clear();
            logTv.setText("已清空诊断日志。");
        });
        btns.addView(copyB, new LinearLayout.LayoutParams(0, dp(40), 1f));
        btns.addView(hspace(6));
        btns.addView(expB, new LinearLayout.LayoutParams(0, dp(40), 1.2f));
        btns.addView(hspace(6));
        btns.addView(clrB, new LinearLayout.LayoutParams(0, dp(40), 0.9f));
        sheet.addView(btns);
        presentThemedSheet(dlg, sheet);
    }

    private void showAudioShareModePicker(final String[] targetKeys) {
        final Dialog dlg = new Dialog(this);
        int cnt = Math.max(1, targetKeys.length);
        LinearLayout sheet = newThemedSheetBody("广播手机音频", "将实时发送至 " + cnt + " 台电脑", dlg);

        if (Build.VERSION.SDK_INT >= 29) {
            LinearLayout sysCard = new LinearLayout(this);
            sysCard.setOrientation(LinearLayout.VERTICAL);
            sysCard.setPadding(dp(14), dp(13), dp(14), dp(13));
            sysCard.setBackground(round(cAccentSoft, 16));
            sysCard.addView(label("共享系统媒体音频", 14.5f, cAccentText, true));
            TextView sysSub = label("捕获播放器、视频与游戏内录音频（Android 10+）", 11.5f, cDim, false);
            LinearLayout.LayoutParams sLp = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            sLp.topMargin = dp(3);
            sysCard.addView(sysSub, sLp);
            sysCard.setOnClickListener(v -> {
                dlg.dismiss();
                pendingAudioPcKeys = targetKeys;
                pendingAudioShareMode = 1;
                if (checkSelfPermission(android.Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
                    requestPermissions(new String[]{android.Manifest.permission.RECORD_AUDIO}, REQ_AUDIO_MIC);
                } else {
                    launchPendingAudioShare();
                }
            });
            attachPressScale(sysCard);
            sheet.addView(sysCard);
            sheet.addView(space(10));
        }

        LinearLayout micCard = new LinearLayout(this);
        micCard.setOrientation(LinearLayout.VERTICAL);
        micCard.setPadding(dp(14), dp(13), dp(14), dp(13));
        micCard.setBackground(round(cCtrl, 16));
        micCard.addView(label("共享手机麦克风", 14.5f, cInk, true));
        TextView micSub = label("使用未处理原声采集环境人声或语音", 11.5f, cDim, false);
        LinearLayout.LayoutParams mLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        mLp.topMargin = dp(3);
        micCard.addView(micSub, mLp);
        micCard.setOnClickListener(v -> {
            dlg.dismiss();
            pendingAudioPcKeys = targetKeys;
            pendingAudioShareMode = 2;
            if (checkSelfPermission(android.Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
                requestPermissions(new String[]{android.Manifest.permission.RECORD_AUDIO}, REQ_AUDIO_MIC);
            } else {
                launchPendingAudioShare();
            }
        });
        attachPressScale(micCard);
        sheet.addView(micCard);
        presentThemedSheet(dlg, sheet);
    }

    private void showPcAudioOutputsDialog() {
        if (!prefs.hasConnection()) { toast("请先连接一台电脑"); return; }
        final AuraClient.Endpoint ep = AuraClient.Endpoint.fromPrefs(prefs);
        toast("正在读取电脑输出设备…");
        new Thread(() -> {
            try {
                final JSONObject res = AuraClient.fetchAudioOutputs(prefs, ep);
                final JSONArray devs = res.optJSONArray("devices");
                final String curSel = res.optString("selected_id", "");
                if (devs == null || devs.length() == 0) {
                    main.post(() -> toast("未检测到电脑音频输出设备"));
                    return;
                }
                final String[] names = new String[devs.length() + 1];
                final String[] subs = new String[devs.length() + 1];
                final String[] ids = new String[devs.length() + 1];
                names[0] = "跟随 Windows 默认输出";
                subs[0] = "系统切换播放设备时自动热切";
                ids[0] = "";
                for (int i = 0; i < devs.length(); i++) {
                    JSONObject o = devs.optJSONObject(i);
                    String id = o == null ? "" : o.optString("id", "");
                    String nm = o == null ? id : o.optString("name", id);
                    boolean isDef = o != null && o.optBoolean("is_default", false);
                    ids[i + 1] = id;
                    names[i + 1] = nm;
                    subs[i + 1] = isDef ? "当前系统默认" : "";
                }
                main.post(() -> {
                    final Dialog dlg = new Dialog(this);
                    LinearLayout sheet = newThemedSheetBody(ep.name + " · 输出设备", "选择电脑端默认音频播放设备", dlg);
                    ScrollView sv = new ScrollView(this);
                    sv.setVerticalScrollBarEnabled(false);
                    LinearLayout list = new LinearLayout(this);
                    list.setOrientation(LinearLayout.VERTICAL);
                    for (int i = 0; i < names.length; i++) {
                        final int which = i;
                        final boolean sel = curSel.equals(ids[i]);
                        LinearLayout row = new LinearLayout(this);
                        row.setOrientation(LinearLayout.HORIZONTAL);
                        row.setGravity(Gravity.CENTER_VERTICAL);
                        row.setPadding(dp(14), dp(12), dp(14), dp(12));
                        row.setBackground(round(sel ? cAccentSoft : cCtrl, 14));

                        View dot = new View(this);
                        dot.setBackground(round(sel ? cAccent : cTrack, 5));
                        LinearLayout.LayoutParams dLp = new LinearLayout.LayoutParams(dp(9), dp(9));
                        dLp.rightMargin = dp(11);
                        row.addView(dot, dLp);

                        LinearLayout col = new LinearLayout(this);
                        col.setOrientation(LinearLayout.VERTICAL);
                        TextView nmTv = label(names[i], 13.8f, sel ? cAccentText : cInk, sel);
                        nmTv.setSingleLine(true);
                        nmTv.setEllipsize(TextUtils.TruncateAt.END);
                        col.addView(nmTv);
                        if (!subs[i].isEmpty()) {
                            TextView sTv = label(subs[i], 11f, cDim, false);
                            col.addView(sTv);
                        }
                        row.addView(col, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));

                        if (sel) {
                            TextView tag = label("当前", 10.5f, contrastOn(cAccent), true);
                            tag.setPadding(dp(8), dp(3), dp(8), dp(3));
                            tag.setBackground(round(cAccent, 9));
                            row.addView(tag);
                        }

                        row.setOnClickListener(v -> {
                            dlg.dismiss();
                            new Thread(() -> {
                                try {
                                    JSONObject body = new JSONObject();
                                    body.put("output_device_id", ids[which]);
                                    AuraClient.postAudioConfig(prefs, ep, body);
                                    main.post(() -> toast("已切换电脑输出设备 ✓"));
                                } catch (Throwable e) {
                                    main.post(() -> toast("切换失败：" + e.getMessage()));
                                }
                            }).start();
                        });
                        attachPressScale(row);
                        LinearLayout.LayoutParams rlp = new LinearLayout.LayoutParams(
                                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
                        if (i > 0) rlp.topMargin = dp(8);
                        list.addView(row, rlp);
                    }
                    sv.addView(list);
                    int maxH = Math.min(dp(380), Math.round(getResources().getDisplayMetrics().heightPixels * 0.56f));
                    int estH = names.length * dp(58);
                    sheet.addView(sv, new LinearLayout.LayoutParams(
                            ViewGroup.LayoutParams.MATCH_PARENT, Math.min(maxH, estH)));
                    presentThemedSheet(dlg, sheet);
                });
            } catch (Throwable e) {
                main.post(() -> toast("读取输出设备失败：" + e.getMessage()));
            }
        }).start();
    }

    private void launchPendingAudioShare() {
        if (pendingAudioShareMode == 1 && Build.VERSION.SDK_INT >= 29) {
            if (PrivilegeManager.probe(this, false).rootSuAvailable) {
                AudioShareCaptureService.startSystemShareRootMulti(this, pendingAudioPcKeys);
                pendingAudioShareMode = 0;
                return;
            }
            try {
                android.media.projection.MediaProjectionManager mpm =
                        (android.media.projection.MediaProjectionManager) getSystemService(MEDIA_PROJECTION_SERVICE);
                if (mpm != null) {
                    startActivityForResult(mpm.createScreenCaptureIntent(), REQ_AUDIO_PROJ);
                    return;
                }
            } catch (Throwable e) {
                toast("无法拉起系统音频捕获：" + e.getMessage());
            }
            pendingAudioShareMode = 0;
        } else if (pendingAudioShareMode == 2) {
            AudioShareCaptureService.startMicShareMulti(this, pendingAudioPcKeys);
            pendingAudioShareMode = 0;
        }
    }

    private void applyAudioCodecChoice(String codec) {
        String c = AudioCodec.normalizeCodecName(codec);
        prefs.setAudioCodec(c);
        AudioShareCaptureService.updateCodecLive(c);
        if (AudioSyncService.getLiveState().active) {
            try {
                startService(new Intent(this, AudioSyncService.class)
                        .setAction(AudioSyncService.ACTION_SWITCH_CODEC)
                        .putExtra(AudioSyncService.EXTRA_CODEC, c));
            } catch (Throwable ignored) {}
        }
        refreshAudioSyncUi();
    }

    private void toggleHostCalibrationPulse() {
        if (!prefs.hasConnection()) { toast("请先连接电脑"); return; }
        final boolean next = !lastCalPulseActive;
        lastCalPulseActive = next;
        refreshAudioSyncUi();
        new Thread(() -> {
            try {
                JSONObject body = new JSONObject();
                body.put("action", "cal_pulse");
                body.put("active", next);
                AuraClient.postAudioRoute(prefs, AuraClient.Endpoint.fromPrefs(prefs), body);
            } catch (Throwable ignored) {}
        }, "aura-aud-pulse").start();
    }

    private void sendRemoteDeviceVolume(final String targetId, final int gainPct, final boolean muted, boolean immediate) {
        final String tid = (targetId == null || targetId.isEmpty()) ? "host" : targetId;
        final int g = Math.max(0, Math.min(150, gainPct));
        prefs.setDeviceAudioVolume(tid, g);
        prefs.setDeviceAudioMuted(tid, muted);
        long now = SystemClock.elapsedRealtime();
        if (!immediate && now - lastVolPostMs < 110L) return;
        lastVolPostMs = now;
        if (!prefs.hasConnection()) return;
        new Thread(() -> {
            try {
                JSONObject body = new JSONObject();
                body.put("action", "set_device_volume");
                body.put("target_id", tid);
                body.put("gain_pct", g);
                body.put("muted", muted);
                AuraClient.postAudioRoute(prefs, AuraClient.Endpoint.fromPrefs(prefs), body);
            } catch (Throwable ignored) {}
        }, "aura-aud-vol").start();
    }

    private void applyAudioDelayChoice(int delayMs) {
        prefs.setAudioSyncDelayMs(delayMs);
        AudioSyncService.setTargetLive(this, delayMs);
        refreshAudioSyncUi();
        if (prefs.hasConnection()) {
            new Thread(() -> {
                try {
                    JSONObject body = new JSONObject();
                    body.put("sync_delay_ms", delayMs);
                    AuraClient.postAudioConfig(prefs, AuraClient.Endpoint.fromPrefs(prefs), body);
                } catch (Throwable ignored) {}
            }, "aura-aud-cfg").start();
        }
    }

    private void refreshAudioStatusAsync() {
        if (!prefs.hasConnection()) return;
        final AuraClient.Endpoint ep = AuraForegroundService.resolveActiveMediaEndpoint(prefs);
        if (ep == null || !ep.hasConnection()) return;
        new Thread(() -> {
            try {
                JSONObject ast = AuraClient.fetchAudioStatus(prefs, ep);
                main.post(() -> updateAudioStatusView(ep, ast));
            } catch (Throwable ignored) {}
        }, "aura-aud-st").start();
    }

    private void updateAudioStatusView(AuraClient.Endpoint polledEp, JSONObject ast) {
        if (ast == null) return;
        boolean offer = ast.optBoolean("offer_to_client", false);
        // 严格手动开启音频共享：不再在配对或主机播放时强行拉起 AudioSyncService，
        // 仅当用户显式开启「自动跟随主机广播」时才自动收听。
        if (offer && !lastPcAudioOffer && prefs.isAutoFollowBroadcast()) {
            if (!AudioShareCaptureService.getLiveState().active && !AudioSyncService.getLiveState().active) {
                String activeKey = polledEp != null ? polledEp.key : AuraClient.Endpoint.fromPrefs(prefs).key;
                prefs.setAudioTargetPcKey(activeKey);
                AudioSyncService.startForPc(this, activeKey, prefs.getAudioCodec());
            }
        }
        lastPcAudioOffer = offer;
        lastCalPulseActive = ast.optBoolean("cal_pulse_active", false);
        if (ast.has("host_gain_pct")) {
            prefs.setDeviceAudioVolume("host", ast.optInt("host_gain_pct", 100));
            prefs.setDeviceAudioMuted("host", ast.optBoolean("host_muted", false));
        }
        if (ast.has("client_gain_pct") && SystemClock.elapsedRealtime() >= audioVolDraggingUntilMs) {
            int cg = Math.max(0, Math.min(150, ast.optInt("client_gain_pct", prefs.getDeviceAudioVolume("local"))));
            boolean cm = ast.optBoolean("client_muted", prefs.isDeviceAudioMuted("local"));
            prefs.setDeviceAudioVolume("local", cg);
            prefs.setDeviceAudioMuted("local", cm);
            AudioSyncService.setGainLive(this, cg, cm);
        }
        if (!ast.isNull("client_role") && SystemClock.elapsedRealtime() >= roleTapHoldUntilMs) {
            int cr = Math.max(0, Math.min(SoundProcessor.ROLE_MAX, ast.optInt("client_role", prefs.getAudioChannelRole())));
            if (cr != prefs.getAudioChannelRole()) {
                prefs.setAudioChannelRole(cr);
                AudioSyncService.setSoundFxLive(this, cr, prefs.getAudioEqPreset());
            }
        }
        if (ast.has("now_playing") && polledEp != null) {
            AuraForegroundService.putRemoteMedia(prefs, polledEp.key, ast.optJSONObject("now_playing"));
            if (AudioSyncService.getLiveState().active) {
                try {
                    sendBroadcast(new Intent(AudioSyncService.ACTION_AUDIO_STATE).setPackage(getPackageName()));
                } catch (Throwable ignored) {}
            }
        }
        updateSongCardFromJson(AuraForegroundService.getActiveRemoteMedia(prefs), offer);
        JSONArray arr = ast.optJSONArray("synced_devices");
        lastSyncedAudioDevices = arr;
        renderSyncedAudioDevices(arr);
        refreshAudioSyncUi();
    }

    private static CharSequence highlightLyricLine(String line, int accent, int baseColor, float frac) {
        if (line == null || line.isEmpty()) return "";
        int split = Math.max(1, Math.min(line.length(), Math.round(line.length() * frac)));
        android.text.SpannableString ss = new android.text.SpannableString(line);
        ss.setSpan(new android.text.style.ForegroundColorSpan(accent), 0, split, android.text.Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
        if (split < line.length()) {
            ss.setSpan(new android.text.style.ForegroundColorSpan(baseColor), split, line.length(), android.text.Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
        }
        return ss;
    }

    private void renderAiQuotas(JSONArray arr) {
        if (aiQuotaBox == null) return;
        aiQuotaBox.removeAllViews();
        if (arr == null || arr.length() == 0) {
            return;
        }
        int total = arr.length();
        int show = aiQuotasExpanded ? total : Math.min(4, total);
        for (int i = 0; i < show; i++) {
            JSONObject q = arr.optJSONObject(i);
            if (q == null) continue;
            aiQuotaBox.addView(space(7));
            LinearLayout card = new LinearLayout(this);
            card.setOrientation(LinearLayout.VERTICAL);
            card.setBackground(round(cCtrl, 14));
            card.setPadding(dp(11), dp(9), dp(11), dp(9));

            int accent = cAccent;
            JSONArray rgb = q.optJSONArray("accent_rgb");
            if (rgb != null && rgb.length() >= 3) {
                accent = Color.rgb(rgb.optInt(0, 120), rgb.optInt(1, 168), rgb.optInt(2, 255));
            }
            LinearLayout top = new LinearLayout(this);
            top.setGravity(Gravity.CENTER_VERTICAL);
            View dot = new View(this);
            dot.setBackground(round(accent, 4));
            top.addView(dot, new LinearLayout.LayoutParams(dp(7), dp(7)));
            top.addView(hspace(6));
            String alias = q.optString("alias", q.optString("provider", "AI")).trim();
            TextView nameTv = label(alias, 12.5f, cInk, true);
            nameTv.setSingleLine(true);
            nameTv.setEllipsize(TextUtils.TruncateAt.END);
            top.addView(nameTv, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
            String plan = q.optString("plan", "").trim();
            boolean stale = q.optBoolean("stale", false);
            boolean busy = q.optBoolean("busy", false);
            String badgeTxt = busy ? "查询中" : (stale ? "缓存" : plan);
            if (!badgeTxt.isEmpty()) {
                TextView bt = label(badgeTxt, 10.5f, busy ? cAccentText : (stale ? cAmber : cDim), true);
                bt.setBackground(round(Color.argb(isDark ? 36 : 20, Color.red(cInk), Color.green(cInk), Color.blue(cInk)), 7));
                bt.setPadding(dp(6), dp(2), dp(6), dp(2));
                top.addView(bt);
            }
            card.addView(top);

            String err = q.optString("error", "").trim();
            JSONArray ws = q.optJSONArray("windows");
            if (ws == null || ws.length() == 0) {
                card.addView(space(4));
                card.addView(label(err.isEmpty() ? "暂未获取额度" : err, 11f, err.isEmpty() ? cDim : cAmber, false));
            } else {
                for (int j = 0; j < Math.min(ws.length(), 4); j++) {
                    JSONObject w = ws.optJSONObject(j);
                    if (w == null) continue;
                    card.addView(space(6));
                    LinearLayout row = new LinearLayout(this);
                    row.setGravity(Gravity.CENTER_VERTICAL);
                    String wl = w.optString("label", "额度");
                    String vt = w.optString("value_text", "");
                    String rt = w.optString("reset_text", "");
                    TextView lTv = label(wl, 11f, cDim, false);
                    row.addView(lTv, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
                    if (!rt.isEmpty()) {
                        TextView rTv = label(rt, 10.5f, cDim, false);
                        rTv.setPadding(0, 0, dp(8), 0);
                        row.addView(rTv);
                    }
                    TextView vTv = label(vt, 11f, cInk, true);
                    vTv.setFontFeatureSettings("tnum");
                    row.addView(vTv);
                    card.addView(row);

                    if (!w.isNull("remaining_pct")) {
                        float rem = (float) Math.max(0.0, Math.min(100.0, w.optDouble("remaining_pct", 0.0)));
                        int barCol = rem <= 15f ? cRed : (rem <= 35f ? cAmber : accent);
                        MetricProgressView bar = new MetricProgressView(this, cTrack);
                        bar.setValue(rem, barCol);
                        LinearLayout.LayoutParams bLp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(6));
                        bLp.topMargin = dp(3);
                        card.addView(bar, bLp);
                    }
                }
            }
            aiQuotaBox.addView(card);
        }
        if (total > 4) {
            aiQuotaBox.addView(space(6));
            Button more = actionBtn(aiQuotasExpanded ? "收起多余账号" : ("展开其余 " + (total - 4) + " 个账号"), cCtrl, cDim);
            more.setTextSize(11.5f);
            more.setOnClickListener(v -> {
                aiQuotasExpanded = !aiQuotasExpanded;
                lastQuotasSig = "";
                refreshRemoteAsync();
            });
            aiQuotaBox.addView(more, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(34)));
        }
    }

    private void applyAudioHeroPalette(boolean active, boolean isPlaying, MusicThemeExtractor.Palette pal) {
        audioMusicStyled = active;
        MusicThemeExtractor.Palette p = pal != null ? pal : MusicThemeExtractor.defaultPalette();
        if (active) audioCurPalette = p;
        if (audioIslandBg != null) {
            audioIslandBg.setIdleColor(cCard);
            audioIslandBg.setMusicActive(active, isPlaying);
        }
        if (audioHeaderTitleTv != null) {
            audioHeaderTitleTv.setTextColor(active ? p.text : cInk);
        }
        if (audioMixerBtn != null) {
            audioMixerBtn.setBackground(round(active ? MusicThemeExtractor.withAlpha(Color.WHITE, 0.16f) : cAccentSoft, 9));
            audioMixerBtn.setTextColor(active ? p.text : cAccentText);
        }
        if (audioSongTitleTv != null && active) audioSongTitleTv.setTextColor(p.text);
        if (audioSongSubTv != null && active) audioSongSubTv.setTextColor(p.muted);
        if (audioSongLyricSubTv != null && active) audioSongLyricSubTv.setTextColor(MusicThemeExtractor.withAlpha(p.text, 0.62f));
        if (audioSongPlayIv != null && active) audioSongPlayIv.setTint(p.text);
        else if (audioSongPlayIv != null) audioSongPlayIv.setTint(cInk);
        if (audioSongPrevIv != null && active) audioSongPrevIv.setTint(p.text);
        if (audioSongNextIv != null && active) audioSongNextIv.setTint(p.text);
        if (audioWaveProgress != null && active) {
            audioWaveProgress.setPaletteColors(
                    p.accent,
                    MusicThemeExtractor.withAlpha(Color.WHITE, 0.26f),
                    MusicThemeExtractor.withAlpha(p.text, 0.72f));
        }
        int sliderTrack = active ? MusicThemeExtractor.withAlpha(Color.WHITE, 0.16f) : cCtrl;
        int sliderFill = active ? p.accent : cAccent;
        int sliderInk = active ? p.text : cInk;
        int sliderDim = active ? p.muted : cDim;
        if (audioPcVolSlider != null) {
            audioPcVolSlider.configureColors(sliderFill, sliderTrack, Color.TRANSPARENT, sliderInk, sliderDim);
            audioPcVolSlider.setIconResource(
                    audioPcMutedNow ? R.drawable.ic_mute : R.drawable.ic_volume,
                    audioPcMutedNow ? cRed : sliderInk);
        }
        if (brightSlider != null) {
            brightSlider.configureColors(cAmber, cCtrl, Color.TRANSPARENT, cInk, cDim);
        }
        if (audioLocalVolSlider != null) {
            boolean lmNow = prefs.isDeviceAudioMuted("local");
            audioLocalVolSlider.configureColors(sliderFill, sliderTrack, Color.TRANSPARENT, sliderInk, sliderDim);
            audioLocalVolSlider.setIconResource(
                    lmNow ? R.drawable.ic_mute : R.drawable.ic_volume,
                    lmNow ? cRed : sliderInk);
        }
    }

    private void updateSongCardFromJson(JSONObject np, boolean offerActive) {
        if (audioSongBox == null) return;
        String sTitle = np == null ? "" : np.optString("title", "").trim();
        boolean isPlaying = np != null && np.optBoolean("playing", false);
        boolean showSong = !sTitle.isEmpty();
        if (showSong) {
            lastValidSongSeenMs = SystemClock.elapsedRealtime();
            String sArtist = np.optString("artist", "").trim();
            String sAlbum = np.optString("album", "").trim();
            String tk = sTitle + "|" + sArtist;
            if (!tk.equals(lastAudioSongTrackKey)) {
                lastAudioSongTrackKey = tk;
                lastAudioSongCoverHash = "";
                if (audioSongCoverIv != null) audioSongCoverIv.setImageDrawable(null);
            }
            audioSongBox.setVisibility(View.VISIBLE);
            audioSongTitleTv.setText(sTitle);
            audioSongSubTv.setText(sAlbum.isEmpty() ? sArtist : (sArtist + " · " + sAlbum));
            String sLyric = np.optString("lyric_line", "").trim();
            String sSub = np.optString("lyric_sub", "").trim();
            if (!sLyric.isEmpty()) {
                audioSongLyricTv.setText(highlightLyricLine(sLyric, audioCurPalette.accent, 0xF2FFFFFF, 0.48f));
                audioSongLyricTv.setVisibility(View.VISIBLE);
            } else {
                audioSongLyricTv.setVisibility(View.GONE);
            }
            if (audioSongLyricSubTv != null) {
                if (!sSub.isEmpty()) {
                    audioSongLyricSubTv.setText(sSub);
                    audioSongLyricSubTv.setVisibility(View.VISIBLE);
                } else {
                    audioSongLyricSubTv.setVisibility(View.GONE);
                }
            }
            if (audioSongPlayIv != null) {
                audioSongPlayIv.setKind(isPlaying ? SaltVectorIconView.KIND_PAUSE : SaltVectorIconView.KIND_PLAY);
            }
            if (audioWaveProgress != null) {
                long durMs = Math.max(np.optLong("duration_ms", 0L), Math.round(np.optDouble("duration_secs", 0.0) * 1000.0));
                long pMs = np.optLong("position_ms", -1L);
                long posMs = pMs > 0L ? pMs : Math.round(np.optDouble("position_secs", 0.0) * 1000.0);
                audioWaveProgress.setPlaying(isPlaying);
                audioWaveProgress.setProgress(Math.max(0L, posMs), Math.max(0L, durMs));
            }
            applyAudioHeroPalette(true, isPlaying, audioCurPalette);

            final String covHash = np.optString("cover_hash", "").trim();
            if (AudioShareCaptureService.getLiveState().active && lastAudioSongCoverHash.isEmpty()) {
                android.graphics.Bitmap localBmp = AuraNotificationListener.sLastLocalCoverBmp;
                if (localBmp != null && !localBmp.isRecycled()) {
                    MusicThemeExtractor.Palette lp = MusicThemeExtractor.extract(localBmp);
                    if (audioSongCoverIv != null) audioSongCoverIv.setImageBitmap(localBmp);
                    if (audioIslandBg != null) audioIslandBg.setCover(localBmp, lp);
                    applyAudioHeroPalette(true, isPlaying, lp);
                    refreshAudioSyncUi();
                }
            }
            if (covHash.isEmpty()) {
                lastAudioSongCoverHash = "";
                if (!AudioShareCaptureService.getLiveState().active) {
                    if (audioSongCoverIv != null) audioSongCoverIv.setImageDrawable(null);
                    MusicThemeExtractor.Palette dp = MusicThemeExtractor.defaultPalette();
                    if (audioIslandBg != null) audioIslandBg.setCover(null, dp);
                    applyAudioHeroPalette(true, isPlaying, dp);
                }
            } else if (!covHash.equals(lastAudioSongCoverHash) && !covHash.equals(loadingAudioSongCoverHash)) {
                loadingAudioSongCoverHash = covHash;
                final String reqTrack = tk;
                final AuraClient.Endpoint covEp = AuraForegroundService.resolveActiveMediaEndpoint(prefs);
                new Thread(() -> {
                    try {
                        final android.graphics.Bitmap cov = AuraClient.fetchMediaCover(prefs, covEp);
                        if (cov != null) {
                            final MusicThemeExtractor.Palette pal = MusicThemeExtractor.extract(cov);
                            main.post(() -> {
                                if (!reqTrack.equals(lastAudioSongTrackKey)) return;
                                lastAudioSongCoverHash = covHash;
                                if (audioSongCoverIv != null) audioSongCoverIv.setImageBitmap(cov);
                                if (audioIslandBg != null) audioIslandBg.setCover(cov, pal);
                                applyAudioHeroPalette(audioMusicStyled, isPlaying, pal);
                                refreshAudioSyncUi();
                            });
                        }
                    } catch (Throwable ignored) {
                    } finally {
                        if (covHash.equals(loadingAudioSongCoverHash)) loadingAudioSongCoverHash = "";
                    }
                }, "aura-aud-cov").start();
            }
        } else {
            boolean holdForSync = AudioSyncService.getLiveState().active
                    && (SystemClock.elapsedRealtime() - lastValidSongSeenMs < 1800L);
            if (!holdForSync) {
                audioSongBox.setVisibility(View.GONE);
                applyAudioHeroPalette(false, false, null);
            }
        }
    }

    private void kickAudioDevice(String id, boolean isUplink) {
        if (!prefs.hasConnection()) return;
        new Thread(() -> {
            try {
                JSONObject body = new JSONObject();
                if (isUplink) body.put("stop_uplink", true);
                if (id != null && !id.isEmpty()) body.put("kick_id", id);
                AuraClient.postAudioConfig(prefs, AuraClient.Endpoint.fromPrefs(prefs), body);
                main.post(() -> {
                    toast("已断开该音频设备");
                    refreshAudioStatusAsync();
                });
            } catch (Throwable e) {
                main.post(() -> toast("断开失败：" + e.getMessage()));
            }
        }, "aura-aud-kick").start();
    }

    private void renderSyncedAudioDevices(JSONArray arr) {
        if (audioSyncedListBox == null) return;
        if (SystemClock.elapsedRealtime() < audioVolDraggingUntilMs) return;
        java.util.List<Prefs.SavedPc> savedPcs = prefs.getSavedPcs();
        java.util.Map<String, String> slotSt = AudioShareCaptureService.getLiveSlotStatuses();
        AudioSyncService.LiveState rxSt = AudioSyncService.getLiveState();
        AudioShareCaptureService.UplinkState upSt = AudioShareCaptureService.getLiveState();
        int remoteCount = arr == null ? 0 : arr.length();
        String sig = (arr == null ? "null" : arr.toString()) + "|" + savedPcs.size() + "|" + slotSt.toString() + "|" + rxSt.active + rxSt.pcKey + rxSt.bufferedMs + "|" + upSt.active;
        if (sig.equals(lastAudioDevicesSig)) return;
        lastAudioDevicesSig = sig;
        int totalLabel = Math.max(savedPcs.size(), remoteCount);
        if (audioSyncedHeaderTv != null) {
            audioSyncedHeaderTv.setText(totalLabel > 0 ? ("已配对与同步设备 · " + totalLabel) : "已同步设备");
        }
        audioSyncedListBox.removeAllViews();

        // 1) 始终列出全部已配对电脑，支持对任意多台独立热切换「发给它」/「收听」
        int addedRows = 0;
        for (Prefs.SavedPc pc : savedPcs) {
            final String pKey = pc.stableKey();
            final String sState = slotSt.get(pKey);
            final boolean isSendingHere = upSt.active && sState != null;
            final boolean isListeningHere = rxSt.active && pKey.equals(rxSt.pcKey);

            LinearLayout row = new LinearLayout(this);
            row.setOrientation(LinearLayout.HORIZONTAL);
            row.setGravity(Gravity.CENTER_VERTICAL);
            row.setBackground(roundStroke(cCtrl, 11, (isSendingHere || isListeningHere) ? cAccent : cCtrlStroke));
            row.setPadding(dp(10), dp(8), dp(8), dp(8));

            SaltVectorIconView pcIc = new SaltVectorIconView(this, SaltVectorIconView.KIND_LAPTOP, cAccentText);
            pcIc.setPadding(dp(1), dp(1), dp(1), dp(1));
            row.addView(pcIc, new LinearLayout.LayoutParams(dp(20), dp(20)));
            row.addView(hspace(8));

            LinearLayout col = new LinearLayout(this);
            col.setOrientation(LinearLayout.VERTICAL);
            TextView title = label(pc.name, 12.5f, cInk, true);
            title.setSingleLine(true);
            title.setEllipsize(TextUtils.TruncateAt.END);
            col.addView(title);

            String sub = pc.host;
            int subCol = cDim;
            if (isSendingHere) {
                sub = "推流中 · " + sState;
                subCol = sState.startsWith("失败") ? cRed : cAmber;
            } else if (isListeningHere) {
                sub = "收听中 · " + rxSt.transport.toUpperCase(Locale.US) + " · 缓冲 " + rxSt.bufferedMs + "ms";
                subCol = cCyan;
            }
            TextView subTv = label(sub, 10.5f, subCol, false);
            subTv.setFontFeatureSettings("tnum");
            subTv.setSingleLine(true);
            subTv.setEllipsize(TextUtils.TruncateAt.END);
            col.addView(subTv);
            row.addView(col, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));

            Button lisBtn = miniIconBtn(isListeningHere ? "停听" : "收听", isListeningHere ? cRed : cAccentSoft, isListeningHere ? Color.WHITE : cAccentText);
            lisBtn.setOnClickListener(v -> {
                if (isListeningHere) {
                    AudioSyncService.stopService(this);
                } else {
                    if (AudioShareCaptureService.getLiveState().active) AudioShareCaptureService.stopService(this);
                    prefs.setAudioTargetPcKey(pKey);
                    AudioSyncService.startForPc(this, pKey, prefs.getAudioCodec());
                }
            });
            row.addView(hspace(4));
            row.addView(lisBtn);

            Button sndBtn = miniIconBtn(isSendingHere ? "停发" : "发给它", isSendingHere ? cRed : cCard, isSendingHere ? Color.WHITE : cInk);
            sndBtn.setOnClickListener(v -> toggleAudioSendForPc(pKey));
            row.addView(hspace(4));
            row.addView(sndBtn);

            LinearLayout cardWrap = new LinearLayout(this);
            cardWrap.setOrientation(LinearLayout.VERTICAL);
            cardWrap.setBackground(round(cCtrl, 11));
            cardWrap.setPadding(dp(10), dp(8), dp(8), dp(6));
            row.setBackground(null);
            row.setPadding(0, 0, 0, 0);
            cardWrap.addView(row);
            final String volTarget = (pc.host != null && pc.host.equals(prefs.getHost())) ? "host" : pKey;
            cardWrap.addView(buildInlineDeviceVolumeRow(volTarget, prefs.getDeviceAudioVolume(volTarget), prefs.isDeviceAudioMuted(volTarget)));

            LinearLayout.LayoutParams rLp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            if (addedRows > 0) rLp.topMargin = dp(6);
            audioSyncedListBox.addView(cardWrap, rLp);
            addedRows++;
        }

        if (remoteCount == 0 && addedRows == 0) {
            TextView empty = label(prefs.hasConnection() ? "暂未读取到音频设备，点击刷新重试" : "连接电脑后可查看主机与所有同步设备", 11.5f, cDim, false);
            empty.setPadding(dp(2), dp(2), dp(2), dp(2));
            audioSyncedListBox.addView(empty);
            return;
        }
        // 2) 附加展示主控电脑上报的其他局域网收听/推流成员（如第二台手机或另一台 PC）
        for (int i = 0; i < remoteCount; i++) {
            JSONObject d = arr.optJSONObject(i);
            if (d == null) continue;
            final String role = d.optString("role", "listener");
            if ("host".equals(role)) continue;
            final String id = d.optString("id", "");
            final String name = d.optString("name", "设备");
            final String kind = d.optString("kind", "mobile");
            final String transport = d.optString("transport", "udp").toUpperCase(Locale.US);
            final String codec = d.optString("codec", "adpcm").toUpperCase(Locale.US);
            final int bufMs = d.optInt("buffered_ms", 0);
            final double rttMs = d.optDouble("rtt_ms", 0.0);
            final long loss = d.optLong("loss", 0L);

            LinearLayout row = new LinearLayout(this);
            row.setOrientation(LinearLayout.HORIZONTAL);
            row.setGravity(Gravity.CENTER_VERTICAL);
            row.setBackground(roundStroke(cCtrl, 11, cCtrlStroke));
            row.setPadding(dp(10), dp(7), dp(8), dp(7));
            SaltVectorIconView devIc = new SaltVectorIconView(
                    this, "pc".equals(kind) ? SaltVectorIconView.KIND_LAPTOP : SaltVectorIconView.KIND_PHONE, cAccentText);
            devIc.setPadding(dp(1), dp(1), dp(1), dp(1));
            row.addView(devIc, new LinearLayout.LayoutParams(dp(20), dp(20)));
            row.addView(hspace(8));

            LinearLayout col = new LinearLayout(this);
            col.setOrientation(LinearLayout.VERTICAL);
            TextView title = label(name, 12f, cInk, true);
            title.setSingleLine(true);
            title.setEllipsize(TextUtils.TruncateAt.END);
            col.addView(title);
            StringBuilder sb = new StringBuilder("uplink".equals(role) ? "推流中 · " : ("receiving".equals(role) ? "接收远端 · " : "收听 · "));
            sb.append(transport).append(" · ").append(codec);
            if (bufMs > 0) sb.append(" · ").append(bufMs).append("ms");
            if (rttMs > 0.05) sb.append(String.format(Locale.US, " · %.1fms", rttMs));
            if (loss > 0) sb.append(" · 丢").append(loss);
            TextView subTv = label(sb.toString(), 10.2f, "uplink".equals(role) ? cAmber : cCyan, false);
            subTv.setFontFeatureSettings("tnum");
            col.addView(subTv);
            row.addView(col, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));

            if ("listener".equals(role) || "uplink".equals(role)) {
                final boolean isUp = "uplink".equals(role);
                Button kickBtn = miniIconBtn("断开", cCard, cRed);
                kickBtn.setOnClickListener(v -> kickAudioDevice(id, isUp));
                row.addView(hspace(6));
                row.addView(kickBtn);
            }
            LinearLayout cardWrap = new LinearLayout(this);
            cardWrap.setOrientation(LinearLayout.VERTICAL);
            cardWrap.setBackground(round(cCtrl, 11));
            cardWrap.setPadding(dp(10), dp(7), dp(8), dp(6));
            row.setBackground(null);
            row.setPadding(0, 0, 0, 0);
            cardWrap.addView(row);
            int dGain = d.has("gain_pct") ? d.optInt("gain_pct", 100) : prefs.getDeviceAudioVolume(id);
            boolean dMute = d.has("muted") ? d.optBoolean("muted", false) : prefs.isDeviceAudioMuted(id);
            cardWrap.addView(buildInlineDeviceVolumeRow(id, dGain, dMute));

            LinearLayout.LayoutParams rLp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            if (addedRows > 0) rLp.topMargin = dp(6);
            audioSyncedListBox.addView(cardWrap, rLp);
            addedRows++;
        }
    }

    private View buildInlineDeviceVolumeRow(final String targetId, int gainPct, boolean muted) {
        final int[] curG = new int[]{Math.max(0, Math.min(150, gainPct))};
        final boolean[] curM = new boolean[]{muted};
        final RelativeCapsuleSliderView slider = new RelativeCapsuleSliderView(this);
        slider.configureColors(cAccent, cCard, Color.TRANSPARENT, cInk, cDim);
        slider.setMaxValue(150);
        slider.setTitle("音量");
        slider.setMuted(curM[0]);
        slider.setIconResource(curM[0] ? R.drawable.ic_mute : R.drawable.ic_volume, curM[0] ? cRed : cInk);
        slider.setValue(curG[0]);
        slider.setOnIconClickListener(() -> {
            curM[0] = !curM[0];
            slider.setMuted(curM[0]);
            slider.setIconResource(curM[0] ? R.drawable.ic_mute : R.drawable.ic_volume, curM[0] ? cRed : cInk);
            sendRemoteDeviceVolume(targetId, curG[0], curM[0], true);
        });
        slider.setOnSlideListener(new RelativeCapsuleSliderView.OnSlideListener() {
            @Override
            public void onChange(int val, boolean fromUser) {
                if (!fromUser) return;
                audioVolDraggingUntilMs = SystemClock.elapsedRealtime() + 5000L;
                curG[0] = val;
                if (val > 0 && curM[0]) {
                    curM[0] = false;
                    slider.setMuted(false);
                    slider.setIconResource(R.drawable.ic_volume, cInk);
                }
                sendRemoteDeviceVolume(targetId, val, curM[0], false);
            }

            @Override
            public void onCommit(int val) {
                audioVolDraggingUntilMs = 0L;
                curG[0] = val;
                sendRemoteDeviceVolume(targetId, curG[0], curM[0], true);
            }
        });
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, dp(40));
        lp.topMargin = dp(8);
        slider.setLayoutParams(lp);
        return slider;
    }

    private void requestOrRunAcousticAutoAlign() {
        if (!prefs.hasConnection()) {
            toast("请先连接一台电脑并开始收听或广播音频");
            return;
        }
        if (Build.VERSION.SDK_INT >= 23 && checkSelfPermission(android.Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            requestPermissions(new String[]{android.Manifest.permission.RECORD_AUDIO}, REQ_AUDIO_ALIGN);
            return;
        }
        runMobileAcousticAutoAlign();
    }

    private void runMobileAcousticAutoAlign() {
        if (audioAutoAlignBtn != null) {
            audioAutoAlignBtn.setEnabled(false);
            audioAutoAlignBtn.setText("对齐中…");
        }
        AcousticCalibrator.runAutoAlign(this, prefs, AuraClient.Endpoint.fromPrefs(prefs), new AcousticCalibrator.Callback() {
            @Override public void onProgress(String msg) {
                main.post(() -> {
                    if (audioAlignResultTv != null) {
                        audioAlignResultTv.setVisibility(View.VISIBLE);
                        audioAlignResultTv.setText(msg);
                        audioAlignResultTv.setTextColor(cCyan);
                    }
                });
            }
            @Override public void onDone(boolean ok, float deltaMs, float snrDb, String message) {
                main.post(() -> {
                    if (audioAutoAlignBtn != null) {
                        audioAutoAlignBtn.setEnabled(true);
                        audioAutoAlignBtn.setText("自动对齐");
                    }
                    String finalMsg = message;
                    if (ok && Math.abs(deltaMs) >= 5.0f) {
                        int curOff = prefs.getAudioLocalOffsetMs();
                        if (deltaMs < 0f) {
                            int add = Math.round(-deltaMs);
                            int nextOff = Math.max(-200, Math.min(500, curOff + add));
                            setAudioOffsetExact(nextOff);
                            finalMsg = String.format(java.util.Locale.US,
                                    "测得手机快 %.1fms（SNR %.1f dB），已自动补偿延迟至 %+dms", -deltaMs, snrDb, nextOff);
                        } else {
                            if (curOff > 0) {
                                int nextOff = Math.max(0, curOff - Math.round(deltaMs));
                                setAudioOffsetExact(nextOff);
                                finalMsg = String.format(java.util.Locale.US,
                                        "测得手机慢 %.1fms（SNR %.1f dB），已自动回调延迟至 %+dms", deltaMs, snrDb, nextOff);
                            } else {
                                finalMsg = String.format(java.util.Locale.US,
                                        "测得手机慢 %.1fms（SNR %.1f dB），已归零手机偏移；可在电脑端偏移增加 +%.0fms", deltaMs, snrDb, deltaMs);
                            }
                        }
                    }
                    if (audioAlignResultTv != null) {
                        audioAlignResultTv.setVisibility(View.VISIBLE);
                        audioAlignResultTv.setText(finalMsg);
                        audioAlignResultTv.setTextColor(ok ? cGreen : cAmber);
                    }
                    toast(finalMsg);
                    refreshAudioSyncUi();
                });
            }
        });
    }

    private void showPcAudioSourcePicker() {
        if (!prefs.hasConnection()) {
            toast("请先连接一台电脑");
            return;
        }
        new Thread(() -> {
            final java.util.List<String> labels = new ArrayList<>();
            final java.util.List<Integer> srcs = new ArrayList<>();
            final java.util.List<Integer> pids = new ArrayList<>();
            final java.util.List<String> appNames = new ArrayList<>();
            labels.add("系统声音（默认混音）"); srcs.add(0); pids.add(0); appNames.add("");
            labels.add("电脑麦克风"); srcs.add(1); pids.add(0); appNames.add("");
            try {
                JSONObject res = AuraClient.fetchAudioApps(prefs, AuraClient.Endpoint.fromPrefs(prefs));
                JSONArray apps = res.optJSONArray("apps");
                if (apps != null) {
                    for (int i = 0; i < apps.length(); i++) {
                        JSONObject a = apps.optJSONObject(i);
                        if (a == null) continue;
                        int pid = a.optInt("pid", 0);
                        String name = a.optString("name", "");
                        if (pid > 0 && !name.isEmpty()) {
                            labels.add("指定应用 · " + name + " (PID " + pid + ")");
                            srcs.add(2); pids.add(pid); appNames.add(name);
                        }
                    }
                }
            } catch (Throwable ignored) {}
            main.post(() -> {
                final Dialog dlg = new Dialog(this);
                LinearLayout sheet = newThemedSheetBody("选择电脑端采音声源", "切换后即时重新打开采音会话", dlg);
                ScrollView sv = new ScrollView(this);
                sv.setVerticalScrollBarEnabled(false);
                LinearLayout list = new LinearLayout(this);
                list.setOrientation(LinearLayout.VERTICAL);
                for (int i = 0; i < labels.size(); i++) {
                    final int which = i;
                    LinearLayout row = new LinearLayout(this);
                    row.setBackground(round(cCtrl, 13));
                    row.setPadding(dp(14), dp(12), dp(14), dp(12));
                    TextView rowTv = label(labels.get(i), 13.5f, cInk, false);
                    rowTv.setSingleLine(true);
                    rowTv.setEllipsize(TextUtils.TruncateAt.END);
                    row.addView(rowTv);
                    row.setOnClickListener(v -> {
                        dlg.dismiss();
                        final int s = srcs.get(which);
                        final int p = pids.get(which);
                        final String nm = appNames.get(which);
                        new Thread(() -> {
                            try {
                                JSONObject body = new JSONObject();
                                body.put("action", "set_source");
                                body.put("source", s);
                                if (s == 2) {
                                    body.put("pid", p);
                                    body.put("app_name", nm);
                                }
                                AuraClient.postAudioRoute(prefs, AuraClient.Endpoint.fromPrefs(prefs), body);
                                main.post(() -> {
                                    toast("已切换电脑声源：" + labels.get(which));
                                    refreshAudioStatusAsync();
                                });
                            } catch (Throwable e) {
                                main.post(() -> toast("切换声源失败：" + e.getMessage()));
                            }
                        }, "aura-aud-src").start();
                    });
                    attachPressScale(row);
                    LinearLayout.LayoutParams rlp = new LinearLayout.LayoutParams(
                            ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
                    if (i > 0) rlp.topMargin = dp(8);
                    list.addView(row, rlp);
                }
                sv.addView(list);
                int maxH = Math.min(dp(380), Math.round(getResources().getDisplayMetrics().heightPixels * 0.56f));
                int estH = labels.size() * dp(52);
                sheet.addView(sv, new LinearLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT, Math.min(maxH, estH)));
                presentThemedSheet(dlg, sheet);
            });
        }, "aura-aud-apps").start();
    }

    private void nudgeAudioOffset(int delta) {
        setAudioOffsetExact(prefs.getAudioLocalOffsetMs() + delta);
    }

    private void setAudioOffsetLiveOnly(int val) {
        int clamped = Math.max(-200, Math.min(500, val));
        prefs.setAudioLocalOffsetMs(clamped);
        AudioSyncService.setOffsetLive(this, clamped);
    }

    private void setAudioOffsetExact(int val) {
        int clamped = Math.max(-200, Math.min(500, val));
        prefs.setAudioLocalOffsetMs(clamped);
        AudioSyncService.setOffsetLive(this, clamped);
        if (audioOffsetSeek != null) audioOffsetSeek.setProgress(clamped + 200);
        refreshAudioSyncUi();
    }

    private void refreshAudioSyncUi() {
        if (audioBadgeTv == null) return;
        AudioSyncService.LiveState st = AudioSyncService.getLiveState();
        AudioShareCaptureService.UplinkState ust = AudioShareCaptureService.getLiveState();
        String codec = prefs.getAudioCodec();
        int delay = prefs.getAudioSyncDelayMs();
        int off = prefs.getAudioLocalOffsetMs();

        int coralStop = 0xFFE65C68;
        int musAccent = audioMusicStyled ? audioCurPalette.accent : cAccent;
        int musOnAccent = audioMusicStyled ? audioCurPalette.onAccent : contrastOn(cAccent);
        int musSecBg = audioMusicStyled ? MusicThemeExtractor.withAlpha(Color.WHITE, 0.16f) : cCtrl;
        int musSecFg = audioMusicStyled ? audioCurPalette.text : cInk;

        if (st.active) {
            audioBadgeTv.setText(st.connected ? String.format(java.util.Locale.US, "接收中 · %.0fms", st.rttMs) : "连接主机…");
            audioBadgeTv.setTextColor(st.connected ? (audioMusicStyled ? audioCurPalette.accent : cGreen) : cAmber);
            audioBadgeTv.setBackground(round(audioMusicStyled ? MusicThemeExtractor.withAlpha(audioCurPalette.accent, 0.20f)
                    : Color.argb(36, 16, 185, 129), 9));
            audioListenBtn.setText("停止收听");
            audioListenBtn.setBackground(round(coralStop, 14));
            audioListenBtn.setTextColor(Color.WHITE);
        } else if (ust.active) {
            audioBadgeTv.setText("发出中");
            audioBadgeTv.setTextColor(audioMusicStyled ? audioCurPalette.accent : cAmber);
            audioBadgeTv.setBackground(round(audioMusicStyled ? MusicThemeExtractor.withAlpha(audioCurPalette.accent, 0.20f)
                    : Color.argb(36, 245, 158, 11), 9));
            audioListenBtn.setText("收听电脑音频");
            audioListenBtn.setBackground(round(musAccent, 14));
            audioListenBtn.setTextColor(musOnAccent);
        } else if (lastPcAudioOffer) {
            audioBadgeTv.setText("主机广播中");
            audioBadgeTv.setTextColor(audioMusicStyled ? audioCurPalette.accent : cCyan);
            audioBadgeTv.setBackground(round(audioMusicStyled ? MusicThemeExtractor.withAlpha(audioCurPalette.accent, 0.20f) : cAccentSoft, 9));
            audioListenBtn.setText("点此收听");
            audioListenBtn.setBackground(round(musAccent, 14));
            audioListenBtn.setTextColor(musOnAccent);
        } else {
            audioBadgeTv.setText("待机");
            audioBadgeTv.setTextColor(audioMusicStyled ? audioCurPalette.muted : cDim);
            audioBadgeTv.setBackground(round(musSecBg, 9));
            audioListenBtn.setText("收听电脑音频");
            audioListenBtn.setBackground(round(musAccent, 14));
            audioListenBtn.setTextColor(musOnAccent);
        }

        if (ust.active) {
            audioShareBtn.setText("停止广播");
            audioShareBtn.setBackground(round(coralStop, 14));
            audioShareBtn.setTextColor(Color.WHITE);
        } else {
            audioShareBtn.setText("广播手机音频");
            audioShareBtn.setBackground(round(musSecBg, 14));
            audioShareBtn.setTextColor(musSecFg);
        }

        if (audioCodecF32Btn != null && audioCodecPcmBtn != null && audioCodecAdpcmBtn != null) {
            boolean isF32 = "pcm_f32".equals(codec);
            boolean isPcm = "pcm".equals(codec);
            boolean isAd = "adpcm".equals(codec);
            audioCodecF32Btn.setBackground(round(isF32 ? cAccentSoft : cCtrl, 10));
            audioCodecF32Btn.setTextColor(isF32 ? cAccentText : cDim);
            audioCodecPcmBtn.setBackground(round(isPcm ? cAccentSoft : cCtrl, 10));
            audioCodecPcmBtn.setTextColor(isPcm ? cAccentText : cDim);
            audioCodecAdpcmBtn.setBackground(round(isAd ? cAccentSoft : cCtrl, 10));
            audioCodecAdpcmBtn.setTextColor(isAd ? cAccentText : cDim);
        }
        if (audioCalPulseBtn != null) {
            audioCalPulseBtn.setText(lastCalPulseActive ? "停止节拍" : "节拍校准");
            audioCalPulseBtn.setBackground(round(lastCalPulseActive ? cRed : cCtrl, 10));
            audioCalPulseBtn.setTextColor(lastCalPulseActive ? Color.WHITE : cCyan);
        }
        if (audioLocalVolSlider != null) {
            int lg = prefs.getDeviceAudioVolume("local");
            boolean lm = prefs.isDeviceAudioMuted("local");
            audioLocalVolSlider.setMuted(lm);
            audioLocalVolSlider.setIconResource(
                    lm ? R.drawable.ic_mute : R.drawable.ic_volume,
                    lm ? cRed : (audioMusicStyled ? audioCurPalette.text : cInk));
            if (!audioLocalVolSlider.isDragging() && SystemClock.elapsedRealtime() >= audioVolDraggingUntilMs) {
                audioLocalVolSlider.setValue(lg);
            }
        }
        if (audioOffsetSeek != null && SystemClock.elapsedRealtime() >= audioVolDraggingUntilMs) {
            audioOffsetSeek.setProgress(off + 200);
        }
        if (audioBuf35Btn != null && audioBuf55Btn != null && audioBuf90Btn != null) {
            audioBuf35Btn.setBackground(round(delay == 40 ? cAccentSoft : cCtrl, 10));
            audioBuf35Btn.setTextColor(delay == 40 ? cAccentText : cDim);
            audioBuf55Btn.setBackground(round(delay == 55 ? cAccentSoft : cCtrl, 10));
            audioBuf55Btn.setTextColor(delay == 55 ? cAccentText : cDim);
            audioBuf90Btn.setBackground(round(delay == 90 ? cAccentSoft : cCtrl, 10));
            audioBuf90Btn.setTextColor(delay == 90 ? cAccentText : cDim);
        }
        if (audioOffsetTv != null) {
            if (off < -20) {
                audioOffsetTv.setText("偏移校准：" + off + " ms（偏低易拉穿缓冲）");
                audioOffsetTv.setTextColor(cAmber);
            } else {
                audioOffsetTv.setText("偏移校准：" + (off > 0 ? "+" : "") + off + " ms");
                audioOffsetTv.setTextColor(cInk);
            }
        }
        if (audioMediaDiagTv != null) {
            boolean notifOk = AuraNotificationListener.isNotificationAccessEnabled(this);
            boolean privOk = PrivilegeManager.hasCachedPrivilege();
            if (!notifOk && !privOk) {
                audioMediaDiagTv.setText("歌名同步：未授通知使用权（点此开启以读取播放曲目）");
                audioMediaDiagTv.setTextColor(cAmber);
            } else {
                audioMediaDiagTv.setText("歌名源：" + AuraNotificationListener.lastMediaCaptureDiag);
                audioMediaDiagTv.setTextColor(cDim);
            }
        }
        if (audioProfileTv != null) {
            int rNow = prefs.getAudioChannelRole();
            int eNow = prefs.getAudioEqPreset();
            if (rNow != SoundProcessor.ROLE_STEREO || eNow != SoundProcessor.EQ_FLAT) {
                audioProfileTv.setText("声域记忆：" + AudioSyncService.getActiveOutputName()
                        + " · 当前已开启 " + SoundProcessor.roleLabel(rNow) + "/" + SoundProcessor.eqLabel(eNow));
                audioProfileTv.setTextColor(cAmber);
            } else {
                audioProfileTv.setText("声域记忆：" + AudioSyncService.getActiveOutputName() + " · 原声立体声");
                audioProfileTv.setTextColor(cDim);
            }
        }
        updateAudioAdvSummary();
        if (audioSysFxBtn != null) {
            boolean fastOn = prefs.isAudioFastTrack();
            audioSysFxBtn.setBackground(round(fastOn ? cCtrl : cAccentSoft, 8));
            audioSysFxBtn.setTextColor(fastOn ? cDim : cAccentText);
            audioSysFxBtn.setText(fastOn ? "极速直通" : "系统音效");
        }
        if (audioFecBtn != null) {
            boolean fecOn = prefs.isAudioFecEnabled();
            audioFecBtn.setBackground(round(fecOn ? cAccentSoft : cCtrl, 8));
            audioFecBtn.setTextColor(fecOn ? cAccentText : cDim);
            audioFecBtn.setText(fecOn ? "FEC 开" : "FEC 关");
        }
        int curRole = prefs.getAudioChannelRole();
        for (int r = 0; r < audioRoleBtns.length; r++) {
            if (audioRoleBtns[r] != null) {
                boolean on = (curRole == r);
                audioRoleBtns[r].setBackground(round(on ? cAccentSoft : cCtrl, 9));
                audioRoleBtns[r].setTextColor(on ? cAccentText : cDim);
            }
        }
        int curEq = prefs.getAudioEqPreset();
        for (int e = 0; e < audioEqBtns.length; e++) {
            if (audioEqBtns[e] != null) {
                boolean on = (curEq == e);
                audioEqBtns[e].setBackground(round(on ? cAccentSoft : cCtrl, 9));
                audioEqBtns[e].setTextColor(on ? cAccentText : cDim);
            }
        }
        if (audioStatsTv != null) {
            if (st.active) {
                String warn = st.sourceMuted ? " · 电脑静音" : "";
                String lossPart = st.loss > 0 ? (" · 丢 " + st.loss) : "";
                String fecPart = st.fecRecovered > 0 ? (" · FEC 纠错 " + st.fecRecovered) : "";
                String clkPart = st.clockSynced ? " · 时钟已锁" : "";
                audioStatsTv.setText(String.format(java.util.Locale.US,
                        "%s · %s · 缓冲 %dms · RTT %.1fms · %d kbps%s%s%s%s",
                        st.pcName, st.transport.toUpperCase(java.util.Locale.US),
                        st.bufferedMs, st.rttMs, st.kbps, lossPart, fecPart, clkPart, warn));
                audioStatsTv.setVisibility(View.VISIBLE);
            } else if (ust.active) {
                audioStatsTv.setText(ust.statusText + " · " + ust.transport.toUpperCase(java.util.Locale.US) + " → " + ust.pcName);
                audioStatsTv.setVisibility(View.VISIBLE);
            } else {
                audioStatsTv.setVisibility(View.GONE);
            }
        }
        boolean anyActive = st.active || ust.active;
        if (anyActive != lastAudioAnyActive) {
            lastAudioAnyActive = anyActive;
            main.postDelayed(this::refreshAudioStatusAsync, 350);
        }
        if (audioSyncedListBox != null) {
            renderSyncedAudioDevices(lastSyncedAudioDevices);
        }
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        if (resultCode != RESULT_OK) return;
        if (requestCode == REQ_QR_SCAN && data != null) {
            handleQrOrLinkText(data.getStringExtra(QrScanActivity.EXTRA_QR_RESULT));
        } else if (requestCode == REQ_AI_VOICE && data != null) {
            java.util.ArrayList<String> matches = data.getStringArrayListExtra(android.speech.RecognizerIntent.EXTRA_RESULTS);
            if (matches != null && !matches.isEmpty() && activeAiPromptEt != null) {
                activeAiPromptEt.setText(matches.get(0));
                activeAiPromptEt.setSelection(matches.get(0).length());
            }
        } else if (requestCode == REQ_AUDIO_PROJ && data != null) {
            AudioShareCaptureService.startSystemShareMulti(this, resultCode, data, pendingAudioPcKeys);
            pendingAudioShareMode = 0;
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
            final java.util.List<AuraClient.Endpoint> targets = resolveShareTargets();
            new Thread(() -> {
                try {
                    int ok = 0, total = 0;
                    if (data.getClipData() != null) {
                        int nFiles = data.getClipData().getItemCount();
                        total = nFiles * targets.size();
                        for (int i = 0; i < nFiles; i++) {
                            if (cancel.get()) break;
                            Uri u = data.getClipData().getItemAt(i).getUri();
                            final String fn = AuraClient.queryDisplayName(getContentResolver(), u);
                            for (AuraClient.Endpoint ep : targets) {
                                if (cancel.get()) break;
                                if (AuraClient.uploadUriWithProgress(prefs, ep, getContentResolver(), u, cancel, (d, t, s) ->
                                        main.post(() -> updateTxProgressUi(true, "发送→" + ep.name, fn, d, t, s))
                                )) ok++;
                            }
                        }
                    } else if (data.getData() != null) {
                        total = targets.size();
                        final String fn = AuraClient.queryDisplayName(getContentResolver(), data.getData());
                        for (AuraClient.Endpoint ep : targets) {
                            if (cancel.get()) break;
                            if (AuraClient.uploadUriWithProgress(prefs, ep, getContentResolver(), data.getData(), cancel, (d, t, s) ->
                                    main.post(() -> updateTxProgressUi(true, "发送→" + ep.name, fn, d, t, s))
                            )) ok++;
                        }
                    }
                    final int fo = ok, ft = total;
                    main.post(() -> {
                        updateTxProgressUi(false, "发送", "", 0, 0, 0);
                        toast(cancel.get() ? "已取消上传" : ("已完成发送 " + fo + "/" + ft + " 次投递 ✓"));
                    });
                } catch (Throwable ignored) {}
            }).start();
        }
    }

    private LinearLayout card() {
        LinearLayout c = new LinearLayout(this);
        c.setOrientation(LinearLayout.VERTICAL);
        c.setBackground(round(cCard, 22));
        c.setPadding(dp(16), dp(15), dp(16), dp(15));
        c.setElevation(0f);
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
        final Dialog dlg = new Dialog(this);
        LinearLayout sheet = newThemedSheetBody("电脑性能详情", prefs.getPcName() + " · 实时硬件采样", dlg);
        android.widget.ScrollView sv = new android.widget.ScrollView(this);
        sv.setVerticalScrollBarEnabled(false);
        LinearLayout box = new LinearLayout(this);
        box.setOrientation(LinearLayout.VERTICAL);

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
        int maxH = Math.min(dp(500), Math.round(getResources().getDisplayMetrics().heightPixels * 0.62f));
        sheet.addView(sv, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, maxH));
        sheet.addView(space(12));
        Button doneBtn = actionBtn("完成", cCtrl, cInk);
        doneBtn.setOnClickListener(v -> dlg.dismiss());
        sheet.addView(doneBtn, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(42)));
        presentThemedSheet(dlg, sheet);
    }

    private LinearLayout detailSection(String title, String value, float pct) {
        LinearLayout sec = new LinearLayout(this);
        sec.setOrientation(LinearLayout.VERTICAL);
        sec.setBackground(round(cCtrl, 14));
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
        ll.setBackground(round(bg, 14));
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
        fl.setBackground(round(bg, sizeDp / 2));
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
        b.setTextColor(fg == Color.WHITE ? contrastOn(bg) : fg);
        b.setBackground(round(bg, 13));
        b.setPadding(dp(10), dp(6), dp(10), dp(6));
        b.setElevation(0f);
        b.setStateListAnimator(null);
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
        e.setBackground(round(cCtrl, 12));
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
        return round(color, radiusDp);
    }

    private void updateAudioAdvSummary() {
        if (audioAdvSummaryTv == null) return;
        String codec = prefs.getAudioCodec();
        String cTag = "pcm_f32".equals(codec) ? "32-bit" : ("adpcm".equals(codec) ? "ADPCM" : "16-bit");
        int delay = prefs.getAudioSyncDelayMs();
        int off = prefs.getAudioLocalOffsetMs();
        String arrow = audioAdvExpanded ? " ▴" : " ▾";
        audioAdvSummaryTv.setText(cTag + " · " + delay + "ms · " + (off > 0 ? "+" : "") + off + "ms" + arrow);
    }

    private LinearLayout iconToolPill(int iconKind, String txt, Runnable onClick) {
        LinearLayout pill = new LinearLayout(this);
        pill.setOrientation(LinearLayout.HORIZONTAL);
        pill.setGravity(Gravity.CENTER);
        pill.setBackground(round(cCtrl, 10));
        pill.setPadding(dp(4), dp(4), dp(4), dp(4));
        SaltVectorIconView ic = new SaltVectorIconView(this, iconKind, cInk);
        TextView tv = label(txt, 11.2f, cInk, true);
        tv.setSingleLine(true);
        pill.addView(ic, new LinearLayout.LayoutParams(dp(14), dp(14)));
        pill.addView(hspace(4));
        pill.addView(tv);
        pill.setOnClickListener(v -> {
            v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
            onClick.run();
        });
        attachPressScale(pill);
        return pill;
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
                    if (normalKeepAliveTv != null) {
            final String baseLine = KeepAliveHelper.summaryLine(this);
            normalKeepAliveTv.setText(baseLine);
            if (PrivilegeManager.hasCachedPrivilege()) {
                new Thread(() -> {
                    final String rootLine = PrivilegeManager.readKeepAliveDiagSummary(this);
                    main.post(() -> {
                        if (normalKeepAliveTv != null) normalKeepAliveTv.setText(baseLine + "\n" + rootLine);
                    });
                }, "aura-ka-diag").start();
            }
        }
                    toast("已刷新定时守护 ✓");
                })
                .setNegativeButton("关闭", null)
                .show();
    }

    private String formatDpiLabel(float sens) {
        return String.format(Locale.US, "%.1fx", sens);
    }

    private void toast(String msg) {
        if (msg == null || msg.isEmpty()) return;
        Runnable show = () -> {
            if (auraToastTv == null) {
                try { Toast.makeText(this, msg, Toast.LENGTH_SHORT).show(); } catch (Throwable ignored) {}
                return;
            }
            main.removeCallbacks(hideAuraToastTask);
            auraToastTv.setText(msg);
            auraToastTv.setVisibility(View.VISIBLE);
            auraToastTv.animate().cancel();
            auraToastTv.setTranslationY(-dp(10));
            auraToastTv.animate().alpha(1f).translationY(0f).setDuration(180).start();
            main.postDelayed(hideAuraToastTask, 2100L);
        };
        if (Looper.myLooper() == Looper.getMainLooper()) show.run();
        else main.post(show);
    }
}
