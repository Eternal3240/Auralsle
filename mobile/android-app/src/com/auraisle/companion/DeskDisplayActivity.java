package com.auraisle.companion;

import android.app.Activity;
import android.app.Dialog;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.ColorMatrix;
import android.graphics.ColorMatrixColorFilter;
import android.graphics.LinearGradient;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RectF;
import android.graphics.Shader;
import android.graphics.Typeface;
import android.graphics.drawable.ColorDrawable;
import android.graphics.drawable.GradientDrawable;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;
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
import android.widget.Button;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;
import android.widget.Toast;

import org.json.JSONArray;
import org.json.JSONObject;

import java.text.SimpleDateFormat;
import java.util.Date;
import java.util.List;
import java.util.Locale;

/**
 * 手机横屏「桌搭副屏 & 全屏流光歌词机」：
 * - SpringPagerLayout 左右弹簧滑动切换三页（流光歌词 / 性能仪表 / AI 与专注）
 * - 模式 0：流光歌词（全屏 SaltFlowBackgroundView + 无底罩纯矢量播控 + 右移景深逐字歌词 + 翻译/对齐工具）
 * - 模式 1：性能仪表（4 张无边框指标卡 + 60 点双轴双面积波形图 + 网络/磁盘/逐核柱图）
 * - 模式 2：AI 与专注（环形番茄钟 + 实时 AI 额度 + 待审批与编队列表）
 * - 全页同步 AuraTheme（深色 / 浅色 / Material You），顶栏采用真·液态玻璃悬浮胶囊，零白描边、零外阴影、零 emoji。
 */
public class DeskDisplayActivity extends Activity {
    private static final int MODE_LYRICS = 0;
    private static final int MODE_PERF = 1;
    private static final int MODE_AI = 2;

    private AuraTheme theme;
    private int cBg;
    private int cCard;
    private int cCtrl;
    private int cTrack;
    private int cInk;
    private int cDim;
    private int cBlue;
    private int cPurple;
    private int cAmber;
    private int cGreen;
    private int cRed;
    private int cAccent;
    private int cAccentSoft;
    private int cAccentText;

    private Prefs prefs;
    private volatile AuraClient.Endpoint currentEp;
    private final Handler main = new Handler(Looper.getMainLooper());
    private int mode = MODE_LYRICS;
    private boolean active = false;
    private int burnStep = 0;

    private FrameLayout root;
    private BlurTargetLayout deskBlurTarget;
    private SaltFlowBackgroundView flowBg;
    private LinearLayout contentStage;
    private SpringPagerLayout deskPager;
    private BackdropBlurView topBar;
    private LinearLayout topBarInner;
    private View topDivider;
    private Button tabLyricsBtn, tabPerfBtn, tabAiBtn, pcBtn, closeBtn;
    private View lyricsPane, perfPane, aiPane;

    // Lyrics pane views & sync state
    private ImageView coverIv;
    private ColorMatrixColorFilter pausedCoverFilter;
    private TextView songTitleTv, songArtistTv;
    private MusicIslandWaveProgressView deskWaveProgress;
    private SaltVectorIconView deskPrevIv, deskPlayIv, deskNextIv, audioSyncIconIv;
    private SaltVectorIconView lrcTransIv, lrcAlignIv;
    private LinearLayout audioSyncWrap;
    private TextView audioSyncLabelTv;
    private SaltLyricsView deskLyricsView;

    private MusicThemeExtractor.Palette curPalette = MusicThemeExtractor.defaultPalette();
    private String lastCoverHash = "";
    private String loadingCoverHash = "";
    private String lastTrackKey = "";
    private String lastLyricHash = "";
    private String loadingLyricKey = "";
    private long posAnchorMs = 0L;
    private long posAnchorAt = 0L;
    private long durMs = 0L;
    private boolean isPlaying = false;

    private final Runnable lyricPosTask = new Runnable() {
        @Override
        public void run() {
            if (!active || mode != MODE_LYRICS) return;
            long est = currentEstPosMs();
            if (deskLyricsView != null) {
                deskLyricsView.setPlaying(isPlaying);
                deskLyricsView.updatePosition(est);
            }
            if (deskWaveProgress != null && !deskWaveProgress.isScrubbing()) {
                deskWaveProgress.setPlaying(isPlaying);
                deskWaveProgress.setProgress(est, durMs);
            }
            main.postDelayed(this, 60L);
        }
    };

    // Perf pane views
    private TextView clockTv, dateTv, perfBatBadge, perfNetBadge;
    private TextView cpuValTv, cpuTempTv, cpuSubTv;
    private TextView gpuValTv, gpuTempTv, gpuSubTv;
    private TextView ramValTv, ramTotTv, ramSubTv;
    private TextView pwrValTv, pwrModeTv, pwrSubTv;
    private MetricProgressView cpuBar, gpuBar, ramBar, pwrBar;
    private TextView ioNetDownTv, ioNetUpTv, ioDiskTv, ioDiskPctTv;
    private CoreBarsView coreBarsView;
    private SparklineView sparklineView;

    private final float[] cpuHist = new float[60];
    private final float[] gpuHist = new float[60];
    private final float[] pwrHist = new float[60];
    private int histCount = 0;
    private float latestCpuPct = 0f, latestGpuPct = 0f, latestPwrW = 0f;

    // AI / Focus pane views
    private PomoRingView pomoRingView;
    private TextView pomoClockTv, pomoStateTv, pomoHintTv, pomoBadgeTv;
    private Button pomoStartBtn, pomoStopBtn;
    private LinearLayout deskAiQuotaBox, aiListBox;

    private final SimpleDateFormat clockFmt = new SimpleDateFormat("HH:mm:ss", Locale.getDefault());
    private final SimpleDateFormat dateFmt = new SimpleDateFormat("MM月dd日 EEEE", Locale.CHINA);

    private final Runnable hideTopTask = () -> {
        if (topBar != null) {
            topBar.animate().alpha(0f).setDuration(260)
                    .withEndAction(() -> topBar.setVisibility(View.GONE)).start();
        }
    };

    private final Runnable tickTask = new Runnable() {
        @Override
        public void run() {
            if (!active) return;
            Date now = new Date();
            if (clockTv != null) clockTv.setText(clockFmt.format(now));
            if (dateTv != null) dateTv.setText(dateFmt.format(now));
            burnStep++;
            if (burnStep % 60 == 0 && contentStage != null) {
                float offX = ((burnStep / 60) % 3 - 1) * dp(2);
                float offY = (((burnStep / 60) / 3) % 3 - 1) * dp(2);
                contentStage.setTranslationX(offX);
                contentStage.setTranslationY(offY);
            }
            if (mode == MODE_LYRICS) pollAudioAsync();
            else pollRemoteAsync();
            main.postDelayed(this, mode == MODE_LYRICS ? 1400L : 1800L);
        }
    };

    private final BroadcastReceiver stateReceiver = new BroadcastReceiver() {
        @Override
        public void onReceive(Context context, Intent intent) {
            if (intent != null && AudioSyncService.ACTION_AUDIO_STATE.equals(intent.getAction())) {
                updateLyricsFromJson(AuraForegroundService.sLatestRemoteMedia);
                refreshAudioSyncBtn();
            }
        }
    };

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        AuraClient.init(this);
        prefs = new Prefs(this);
        theme = AuraTheme.resolve(this, prefs);
        cBg = theme.cBg;
        cCard = theme.cCard;
        cCtrl = theme.cCtrl;
        cTrack = theme.cTrack;
        cInk = theme.cInk;
        cDim = theme.cDim;
        cAccent = theme.cAccent;
        cAccentSoft = theme.cAccentSoft;
        cAccentText = theme.cAccentText;
        cGreen = theme.cGreen;
        cAmber = theme.cAmber;
        cRed = theme.cRed;
        cBlue = theme.isDark ? 0xFF38BDF8 : 0xFF0284C7;
        cPurple = theme.isDark ? 0xFFA78BFA : 0xFF7C3AED;
        currentEp = AuraClient.Endpoint.fromPrefs(prefs);

        ColorMatrix cm = new ColorMatrix();
        cm.setSaturation(0.55f);
        pausedCoverFilter = new ColorMatrixColorFilter(cm);

        root = new FrameLayout(this);
        root.setBackgroundColor(cBg);

        deskBlurTarget = new BlurTargetLayout(this);
        deskBlurTarget.setBackdropColor(cBg);

        // 全屏流光背景（仅流光歌词页渐变显现）
        flowBg = new SaltFlowBackgroundView(this);
        deskBlurTarget.addView(flowBg, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

        contentStage = new LinearLayout(this);
        contentStage.setOrientation(LinearLayout.VERTICAL);
        // 顶栏改为紧凑液态玻璃按需浮层，隐藏时顶部不留空带
        contentStage.setPadding(dp(18), dp(18), dp(18), dp(14));
        deskBlurTarget.addView(contentStage, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

        root.addView(deskBlurTarget, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

        buildLyricsPane();
        buildPerfPane();
        buildAiPane();

        deskPager = new SpringPagerLayout(this);
        deskPager.addView(lyricsPane);
        deskPager.addView(perfPane);
        deskPager.addView(aiPane);
        deskPager.setOnPageListener(new SpringPagerLayout.OnPageListener() {
            @Override
            public void onScroll(float pagePos) {
                float a = Math.max(0f, Math.min(1f, 1f - pagePos));
                if (flowBg != null) {
                    flowBg.setAlpha(a);
                    flowBg.setVisibility(pagePos < 0.99f ? View.VISIBLE : View.GONE);
                }
                if (deskBlurTarget != null) deskBlurTarget.invalidateWithConsumers();
            }

            @Override
            public void onPageSelected(int index) {
                deskPager.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
                onModeChanged(index);
                showTopBar();
            }
        });
        contentStage.addView(deskPager, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

        buildTopBar();
        root.addView(topBar);

        setContentView(root);
        configureBars();
        onModeChanged(MODE_LYRICS);
        showTopBar();
    }

    @Override
    public boolean dispatchTouchEvent(MotionEvent ev) {
        if (ev != null && ev.getActionMasked() == MotionEvent.ACTION_DOWN) {
            if (topBar != null && topBar.getVisibility() != View.VISIBLE) {
                showTopBar();
            } else {
                main.removeCallbacks(hideTopTask);
                main.postDelayed(hideTopTask, 4500L);
            }
        }
        return super.dispatchTouchEvent(ev);
    }

    private void buildTopBar() {
        int topTintT = theme.isDark ? 0x641F2735 : 0x86FFFFFF;
        int topTintB = theme.isDark ? 0x7E10151E : 0x6CE4EBF5;
        int topRimT = theme.isDark ? 0x36FFFFFF : 0xC8FFFFFF;
        int topRimB = theme.isDark ? 0x0EFFFFFF : 0x3CCBD5E1;

        topBar = new BackdropBlurView(
                this, BackdropBlurView.MODE_CAPSULE,
                dp(20), dp(24),
                topTintT, topTintB, topRimT, topRimB,
                theme.isDark, 0.55f
        );
        topBar.setBlurTarget(deskBlurTarget);
        topBar.setElevation(0f);
        FrameLayout.LayoutParams tp = new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT,
                Gravity.TOP | Gravity.CENTER_HORIZONTAL);
        tp.topMargin = dp(6);
        topBar.setLayoutParams(tp);

        topBarInner = new LinearLayout(this);
        topBarInner.setOrientation(LinearLayout.HORIZONTAL);
        topBarInner.setGravity(Gravity.CENTER_VERTICAL);
        topBarInner.setPadding(dp(6), dp(4), dp(6), dp(4));

        tabLyricsBtn = glassTabBtn("流光歌词");
        tabLyricsBtn.setOnClickListener(v -> { deskPager.setCurrentPage(MODE_LYRICS, true); showTopBar(); });
        tabPerfBtn = glassTabBtn("性能仪表");
        tabPerfBtn.setOnClickListener(v -> { deskPager.setCurrentPage(MODE_PERF, true); showTopBar(); });
        tabAiBtn = glassTabBtn("AI 与专注");
        tabAiBtn.setOnClickListener(v -> { deskPager.setCurrentPage(MODE_AI, true); showTopBar(); });

        topDivider = new View(this);
        topDivider.setBackgroundColor(theme.isDark ? 0x26FFFFFF : 0x1C0F172A);
        LinearLayout.LayoutParams dvLp = new LinearLayout.LayoutParams(dp(1), dp(14));
        dvLp.leftMargin = dp(5);
        dvLp.rightMargin = dp(5);

        pcBtn = glassTabBtn(shortPcName(currentEp));
        pcBtn.setOnClickListener(v -> showPcPicker());

        closeBtn = glassTabBtn("关闭");
        closeBtn.setOnClickListener(v -> finish());

        topBarInner.addView(tabLyricsBtn);
        topBarInner.addView(hspace(3));
        topBarInner.addView(tabPerfBtn);
        topBarInner.addView(hspace(3));
        topBarInner.addView(tabAiBtn);
        topBarInner.addView(topDivider, dvLp);
        topBarInner.addView(pcBtn);
        topBarInner.addView(hspace(4));
        topBarInner.addView(closeBtn);

        topBar.addView(topBarInner, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
    }

    private Button glassTabBtn(String txt) {
        Button b = pillBtn(txt, Color.TRANSPARENT, cInk);
        b.setBackground(round(Color.TRANSPARENT, 14));
        b.setPadding(dp(10), dp(4), dp(10), dp(4));
        attachPressScale(b);
        return b;
    }

    private void buildLyricsPane() {
        LinearLayout row = new LinearLayout(this);
        row.setOrientation(LinearLayout.HORIZONTAL);
        row.setGravity(Gravity.CENTER_VERTICAL);
        row.setPadding(dp(12), dp(8), dp(12), dp(4));

        // 左栏：封面 + 曲名/歌手 + 动态波浪进度 + 无底罩纯矢量播控（42%）
        LinearLayout left = new LinearLayout(this);
        left.setOrientation(LinearLayout.VERTICAL);
        left.setGravity(Gravity.CENTER_VERTICAL);
        left.setPadding(0, 0, dp(26), 0);

        int screenH = getResources().getDisplayMetrics().heightPixels;
        int coverSz = Math.min(dp(160), Math.max(dp(120), screenH * 40 / 100));
        coverIv = new ImageView(this);
        coverIv.setScaleType(ImageView.ScaleType.CENTER_CROP);
        coverIv.setBackground(round(0x22FFFFFF, 20));
        coverIv.setClipToOutline(true);
        LinearLayout.LayoutParams covLp = new LinearLayout.LayoutParams(coverSz, coverSz);
        covLp.gravity = Gravity.CENTER_HORIZONTAL;
        left.addView(coverIv, covLp);
        left.addView(vspace(12));

        songTitleTv = tv("等待音乐播放…", 17.5f, curPalette.text, true);
        songTitleTv.setSingleLine(true);
        songTitleTv.setEllipsize(TextUtils.TruncateAt.MARQUEE);
        songTitleTv.setSelected(true);
        songTitleTv.setGravity(Gravity.CENTER_HORIZONTAL);
        songArtistTv = tv("灵屿全屏歌词副屏", 12.5f, 0xB8FFFFFF, false);
        songArtistTv.setSingleLine(true);
        songArtistTv.setEllipsize(TextUtils.TruncateAt.END);
        songArtistTv.setGravity(Gravity.CENTER_HORIZONTAL);
        left.addView(songTitleTv, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        left.addView(vspace(2));
        left.addView(songArtistTv, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        left.addView(vspace(10));

        deskWaveProgress = new MusicIslandWaveProgressView(this);
        deskWaveProgress.setPaletteColors(
                curPalette.accent,
                MusicThemeExtractor.withAlpha(Color.WHITE, 0.24f),
                MusicThemeExtractor.withAlpha(curPalette.text, 0.72f));
        deskWaveProgress.setOnSeekListener(posMs -> {
            posAnchorMs = Math.max(0L, posMs);
            posAnchorAt = SystemClock.elapsedRealtime();
            final AuraClient.Endpoint ep = currentEp;
            if (ep != null && ep.hasConnection()) {
                new Thread(() -> AuraClient.postMediaSeek(prefs, ep, posMs), "aura-desk-seek").start();
            }
        });
        left.addView(deskWaveProgress, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        left.addView(vspace(8));

        LinearLayout ctrl = new LinearLayout(this);
        ctrl.setOrientation(LinearLayout.HORIZONTAL);
        ctrl.setGravity(Gravity.CENTER);

        deskPrevIv = new SaltVectorIconView(this, SaltVectorIconView.KIND_PREV, 0xEEFFFFFF);
        deskPrevIv.setPadding(dp(9), dp(9), dp(9), dp(9));
        deskPrevIv.setOnClickListener(v -> {
            v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
            sendMediaAsync("prev");
        });
        attachPressScale(deskPrevIv);

        // 纯净大号播放/暂停矢量图标（取消圆形遮罩底板）
        deskPlayIv = new SaltVectorIconView(this, SaltVectorIconView.KIND_PLAY, curPalette.text);
        deskPlayIv.setPadding(dp(7), dp(7), dp(7), dp(7));
        deskPlayIv.setOnClickListener(v -> {
            v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
            sendMediaAsync("play_pause");
        });
        attachPressScale(deskPlayIv);

        deskNextIv = new SaltVectorIconView(this, SaltVectorIconView.KIND_NEXT, 0xEEFFFFFF);
        deskNextIv.setPadding(dp(9), dp(9), dp(9), dp(9));
        deskNextIv.setOnClickListener(v -> {
            v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
            sendMediaAsync("next");
        });
        attachPressScale(deskNextIv);

        audioSyncWrap = new LinearLayout(this);
        audioSyncWrap.setOrientation(LinearLayout.HORIZONTAL);
        audioSyncWrap.setGravity(Gravity.CENTER_VERTICAL);
        audioSyncWrap.setBackground(round(0x26FFFFFF, 16));
        audioSyncWrap.setPadding(dp(10), dp(6), dp(12), dp(6));
        audioSyncIconIv = new SaltVectorIconView(this, SaltVectorIconView.KIND_AUDIO_SYNC, 0xEEFFFFFF);
        audioSyncLabelTv = tv("同步听歌", 11.5f, 0xEEFFFFFF, true);
        audioSyncLabelTv.setSingleLine(true);
        audioSyncWrap.addView(audioSyncIconIv, new LinearLayout.LayoutParams(dp(18), dp(18)));
        audioSyncWrap.addView(hspace(5));
        audioSyncWrap.addView(audioSyncLabelTv);
        audioSyncWrap.setOnClickListener(v -> {
            v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
            toggleAudioSync();
        });
        attachPressScale(audioSyncWrap);

        ctrl.addView(deskPrevIv, new LinearLayout.LayoutParams(dp(40), dp(40)));
        ctrl.addView(hspace(8));
        ctrl.addView(deskPlayIv, new LinearLayout.LayoutParams(dp(46), dp(46)));
        ctrl.addView(hspace(8));
        ctrl.addView(deskNextIv, new LinearLayout.LayoutParams(dp(40), dp(40)));
        ctrl.addView(hspace(14));
        ctrl.addView(audioSyncWrap, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, dp(32)));
        left.addView(ctrl, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        // 右栏：向右舒展推移的景深逐字歌词（58%）+ 右上角极简翻译/对齐工具
        FrameLayout rightWrap = new FrameLayout(this);
        rightWrap.setPadding(dp(24), 0, 0, 0);

        deskLyricsView = new SaltLyricsView(this);
        deskLyricsView.setCentered(false);
        deskLyricsView.setShowTranslation(true);
        deskLyricsView.setAccentColor(curPalette.accent);
        deskLyricsView.setFallbackLine("在电脑或手机上播放音乐后\n这里将实时流光同步歌词");
        deskLyricsView.setOnSeekListener(posMs -> {
            posAnchorMs = Math.max(0L, posMs);
            posAnchorAt = SystemClock.elapsedRealtime();
            final AuraClient.Endpoint ep = currentEp;
            if (ep != null && ep.hasConnection()) {
                new Thread(() -> AuraClient.postMediaSeek(prefs, ep, posMs), "aura-desk-lseek").start();
            }
        });
        deskLyricsView.setOnDoubleTapListener(() -> sendMediaAsync("play_pause"));
        rightWrap.addView(deskLyricsView, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

        LinearLayout lrcTools = new LinearLayout(this);
        lrcTools.setOrientation(LinearLayout.HORIZONTAL);
        lrcTools.setGravity(Gravity.CENTER_VERTICAL);
        lrcTools.setAlpha(0.68f);

        lrcTransIv = new SaltVectorIconView(this, SaltVectorIconView.KIND_TRANSLATE, curPalette.accent);
        lrcTransIv.setPadding(dp(7), dp(7), dp(7), dp(7));
        lrcTransIv.setOnClickListener(v -> {
            v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
            boolean next = !deskLyricsView.isShowTranslation();
            deskLyricsView.setShowTranslation(next);
            lrcTransIv.setTint(next ? curPalette.accent : 0x88FFFFFF);
        });
        attachPressScale(lrcTransIv);

        lrcAlignIv = new SaltVectorIconView(this, SaltVectorIconView.KIND_ALIGN_LEFT, 0xCCFFFFFF);
        lrcAlignIv.setPadding(dp(7), dp(7), dp(7), dp(7));
        lrcAlignIv.setOnClickListener(v -> {
            v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
            boolean nextC = !deskLyricsView.isCentered();
            deskLyricsView.setCentered(nextC);
            lrcAlignIv.setKind(nextC ? SaltVectorIconView.KIND_ALIGN_CENTER : SaltVectorIconView.KIND_ALIGN_LEFT);
        });
        attachPressScale(lrcAlignIv);

        lrcTools.addView(lrcTransIv, new LinearLayout.LayoutParams(dp(32), dp(32)));
        lrcTools.addView(hspace(4));
        lrcTools.addView(lrcAlignIv, new LinearLayout.LayoutParams(dp(32), dp(32)));
        FrameLayout.LayoutParams ltLp = new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT,
                Gravity.TOP | Gravity.END);
        ltLp.topMargin = dp(4);
        ltLp.rightMargin = dp(2);
        rightWrap.addView(lrcTools, ltLp);

        row.addView(left, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.MATCH_PARENT, 0.42f));
        row.addView(rightWrap, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.MATCH_PARENT, 0.58f));
        lyricsPane = row;
    }

    private void buildPerfPane() {
        LinearLayout col = new LinearLayout(this);
        col.setOrientation(LinearLayout.VERTICAL);
        col.setPadding(dp(2), dp(6), dp(2), dp(2));

        // 顶部状态栏行（左时钟+日期，右网络+电池徽章，中间天然留给按需浮现的紧凑顶栏）
        LinearLayout hdr = new LinearLayout(this);
        hdr.setOrientation(LinearLayout.HORIZONTAL);
        hdr.setGravity(Gravity.CENTER_VERTICAL);

        LinearLayout clockCol = new LinearLayout(this);
        clockCol.setOrientation(LinearLayout.HORIZONTAL);
        clockCol.setGravity(Gravity.BOTTOM);
        Date now = new Date();
        clockTv = tv(clockFmt.format(now), 28f, cInk, true);
        clockTv.setFontFeatureSettings("tnum");
        dateTv = tv(dateFmt.format(now), 12f, cDim, false);
        LinearLayout.LayoutParams dateLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        dateLp.leftMargin = dp(10);
        dateLp.bottomMargin = dp(4);
        clockCol.addView(clockTv);
        clockCol.addView(dateTv, dateLp);
        hdr.addView(clockCol, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));

        perfBatBadge = statusBadge(shortPcName(currentEp), cCard, cInk);
        perfNetBadge = statusBadge("↓ 0 B/s  ·  ↑ 0 B/s", cCard, cBlue);
        hdr.addView(perfNetBadge);
        hdr.addView(hspace(8));
        hdr.addView(perfBatBadge);
        col.addView(hdr, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        col.addView(vspace(8));

        // 中部 4 张无边框实时指标卡片
        LinearLayout cards = new LinearLayout(this);
        cards.setOrientation(LinearLayout.HORIZONTAL);

        cpuTempTv = chipTv("--°C", cTrack, cDim);
        cpuValTv = tv("--%", 21f, cBlue, true);
        cpuBar = new MetricProgressView(this, cTrack);
        cpuSubTv = subTv("等待采样");
        cards.addView(buildMetricCard("CPU", cpuTempTv, cpuValTv, cpuBar, cpuSubTv),
                new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        cards.addView(hspace(8));

        gpuTempTv = chipTv("--°C", cTrack, cDim);
        gpuValTv = tv("--%", 21f, cPurple, true);
        gpuBar = new MetricProgressView(this, cTrack);
        gpuSubTv = subTv("等待采样");
        cards.addView(buildMetricCard("GPU", gpuTempTv, gpuValTv, gpuBar, gpuSubTv),
                new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        cards.addView(hspace(8));

        ramTotTv = chipTv("-- GB", cTrack, cDim);
        ramValTv = tv("--%", 21f, cAmber, true);
        ramBar = new MetricProgressView(this, cTrack);
        ramSubTv = subTv("等待采样");
        cards.addView(buildMetricCard("内存", ramTotTv, ramValTv, ramBar, ramSubTv),
                new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        cards.addView(hspace(8));

        pwrModeTv = chipTv("供电", cTrack, cDim);
        pwrValTv = tv("-- W", 21f, cGreen, true);
        pwrBar = new MetricProgressView(this, cTrack);
        pwrSubTv = subTv("等待采样");
        cards.addView(buildMetricCard("整机功耗", pwrModeTv, pwrValTv, pwrBar, pwrSubTv),
                new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));

        col.addView(cards, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        col.addView(vspace(8));

        // 底部双分栏：左侧 63% 双轴双面积波形图，右侧 37% 实时 I/O 与逐核负载柱图
        LinearLayout bottomSplit = new LinearLayout(this);
        bottomSplit.setOrientation(LinearLayout.HORIZONTAL);

        sparklineView = new SparklineView(this);
        sparklineView.setBackground(round(cCard, 16));
        bottomSplit.addView(sparklineView, new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.MATCH_PARENT, 0.63f));

        LinearLayout ioCard = new LinearLayout(this);
        ioCard.setOrientation(LinearLayout.VERTICAL);
        ioCard.setBackground(round(cCard, 16));
        ioCard.setPadding(dp(12), dp(10), dp(12), dp(10));

        LinearLayout netHdr = new LinearLayout(this);
        netHdr.setGravity(Gravity.CENTER_VERTICAL);
        netHdr.addView(tv("网络", 11f, cDim, true), new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        ioNetDownTv = tv("↓ 0 B/s", 11.2f, cBlue, true);
        ioNetDownTv.setFontFeatureSettings("tnum");
        ioNetUpTv = tv("↑ 0 B/s", 11.2f, cGreen, true);
        ioNetUpTv.setFontFeatureSettings("tnum");
        netHdr.addView(ioNetDownTv);
        netHdr.addView(hspace(8));
        netHdr.addView(ioNetUpTv);
        ioCard.addView(netHdr);
        ioCard.addView(vspace(5));

        LinearLayout diskHdr = new LinearLayout(this);
        diskHdr.setGravity(Gravity.CENTER_VERTICAL);
        diskHdr.addView(tv("磁盘", 11f, cDim, true), new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        ioDiskTv = tv("读 0 B/s · 写 0 B/s", 11f, cInk, false);
        ioDiskTv.setFontFeatureSettings("tnum");
        ioDiskTv.setSingleLine(true);
        ioDiskTv.setEllipsize(TextUtils.TruncateAt.END);
        ioDiskPctTv = chipTv("--%", cTrack, cDim);
        diskHdr.addView(ioDiskTv);
        diskHdr.addView(hspace(6));
        diskHdr.addView(ioDiskPctTv);
        ioCard.addView(diskHdr);
        ioCard.addView(vspace(8));

        ioCard.addView(tv("核心负载", 11f, cDim, true));
        ioCard.addView(vspace(5));
        coreBarsView = new CoreBarsView(this, cTrack, cBlue, cAmber, cRed);
        ioCard.addView(coreBarsView, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f));

        LinearLayout.LayoutParams ioLp = new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.MATCH_PARENT, 0.37f);
        ioLp.leftMargin = dp(8);
        bottomSplit.addView(ioCard, ioLp);

        col.addView(bottomSplit, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f));
        perfPane = col;
    }

    private LinearLayout buildMetricCard(String title, TextView chip, TextView valTv,
                                         MetricProgressView bar, TextView subTv) {
        LinearLayout c = new LinearLayout(this);
        c.setOrientation(LinearLayout.VERTICAL);
        c.setBackground(round(cCard, 16));
        c.setPadding(dp(12), dp(10), dp(12), dp(10));

        LinearLayout top = new LinearLayout(this);
        top.setGravity(Gravity.CENTER_VERTICAL);
        top.addView(tv(title, 11.5f, cDim, true), new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        top.addView(chip);
        c.addView(top);
        c.addView(vspace(3));

        valTv.setFontFeatureSettings("tnum");
        valTv.setSingleLine(true);
        c.addView(valTv);
        c.addView(vspace(6));
        c.addView(bar, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(5)));
        c.addView(vspace(5));
        c.addView(subTv);
        return c;
    }

    private void buildAiPane() {
        LinearLayout row = new LinearLayout(this);
        row.setOrientation(LinearLayout.HORIZONTAL);
        row.setPadding(dp(2), dp(8), dp(2), dp(2));

        // 左侧番茄钟计时卡（顶栏标题+徽章、居中刻度圆环与清晰读数、底部等宽双按钮）
        LinearLayout left = new LinearLayout(this);
        left.setOrientation(LinearLayout.VERTICAL);
        left.setBackground(round(cCard, 18));
        left.setPadding(dp(14), dp(12), dp(14), dp(12));

        LinearLayout leftHdr = new LinearLayout(this);
        leftHdr.setOrientation(LinearLayout.HORIZONTAL);
        leftHdr.setGravity(Gravity.CENTER_VERTICAL);
        leftHdr.addView(tv("专注番茄钟", 12.5f, cDim, true),
                new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        pomoBadgeTv = chipTv("25 分钟", cAccentSoft, cAccentText);
        leftHdr.addView(pomoBadgeTv);
        left.addView(leftHdr, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        FrameLayout ringStage = new FrameLayout(this);
        int ringSz = Math.min(dp(166), Math.max(dp(134), getResources().getDisplayMetrics().heightPixels * 43 / 100));
        FrameLayout ringWrap = new FrameLayout(this);
        pomoRingView = new PomoRingView(this, cTrack, cAccent, theme.isDark);
        ringWrap.addView(pomoRingView, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

        // 使用 MATCH_PARENT 宽度 + 显式 WRAP_CONTENT 子项，避免 LinearLayout forceUniformWidth 将文字压扁至 1px
        LinearLayout ringCenter = new LinearLayout(this);
        ringCenter.setOrientation(LinearLayout.VERTICAL);
        ringCenter.setGravity(Gravity.CENTER);

        pomoClockTv = tv("25:00", 30f, cInk, true);
        pomoClockTv.setFontFeatureSettings("tnum");
        pomoClockTv.setSingleLine(true);
        pomoClockTv.setGravity(Gravity.CENTER);
        LinearLayout.LayoutParams clkLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        clkLp.gravity = Gravity.CENTER_HORIZONTAL;
        ringCenter.addView(pomoClockTv, clkLp);

        pomoStateTv = tv("已暂停 / 待机", 11.5f, cDim, true);
        pomoStateTv.setSingleLine(true);
        pomoStateTv.setGravity(Gravity.CENTER);
        LinearLayout.LayoutParams stLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        stLp.gravity = Gravity.CENTER_HORIZONTAL;
        stLp.topMargin = dp(2);
        ringCenter.addView(pomoStateTv, stLp);

        pomoHintTv = tv("点击下方开始", 10f, cDim, false);
        pomoHintTv.setSingleLine(true);
        pomoHintTv.setGravity(Gravity.CENTER);
        LinearLayout.LayoutParams htLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        htLp.gravity = Gravity.CENTER_HORIZONTAL;
        htLp.topMargin = dp(2);
        ringCenter.addView(pomoHintTv, htLp);

        ringWrap.addView(ringCenter, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.CENTER));
        ringStage.addView(ringWrap, new FrameLayout.LayoutParams(ringSz, ringSz, Gravity.CENTER));
        left.addView(ringStage, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f));

        LinearLayout pBtns = new LinearLayout(this);
        pBtns.setOrientation(LinearLayout.HORIZONTAL);
        pomoStartBtn = pillBtn("开始专注", cAccent, contrastOn(cAccent));
        pomoStartBtn.setTextSize(12f);
        pomoStartBtn.setOnClickListener(v -> new Thread(() -> AuraClient.postPomo(prefs, "toggle"), "aura-desk-pt").start());
        attachPressScale(pomoStartBtn);

        pomoStopBtn = pillBtn("停止", theme.isDark ? 0x30F87171 : 0x1CDC2626, cRed);
        pomoStopBtn.setTextSize(12f);
        pomoStopBtn.setOnClickListener(v -> new Thread(() -> {
            AuraClient.postPomo(prefs, "stop");
            main.postDelayed(this::pollRemoteAsync, 220L);
        }, "aura-desk-pr").start());
        attachPressScale(pomoStopBtn);

        pBtns.addView(pomoStartBtn, new LinearLayout.LayoutParams(0, dp(36), 1f));
        pBtns.addView(hspace(8));
        pBtns.addView(pomoStopBtn, new LinearLayout.LayoutParams(0, dp(36), 1f));
        LinearLayout.LayoutParams pbLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        pbLp.topMargin = dp(6);
        left.addView(pBtns, pbLp);

        row.addView(left, new LinearLayout.LayoutParams(dp(240), ViewGroup.LayoutParams.MATCH_PARENT));
        row.addView(hspace(10));

        // 右侧：实时 AI 额度 + 待审批 + Agent 舰队
        ScrollView sv = new ScrollView(this);
        sv.setBackground(round(cCard, 18));
        sv.setVerticalScrollBarEnabled(false);
        sv.setOnScrollChangeListener((v, sx, sy, osx, osy) -> {
            if (deskBlurTarget != null) deskBlurTarget.invalidateWithConsumers();
        });
        LinearLayout rightCol = new LinearLayout(this);
        rightCol.setOrientation(LinearLayout.VERTICAL);
        rightCol.setPadding(dp(14), dp(12), dp(14), dp(12));

        deskAiQuotaBox = new LinearLayout(this);
        deskAiQuotaBox.setOrientation(LinearLayout.VERTICAL);
        rightCol.addView(deskAiQuotaBox);

        aiListBox = new LinearLayout(this);
        aiListBox.setOrientation(LinearLayout.VERTICAL);
        aiListBox.addView(tv("AI Agent 舰队与审批", 13f, cDim, true));
        aiListBox.addView(vspace(8));
        aiListBox.addView(tv("正在读取状态…", 12f, cDim, false));
        rightCol.addView(aiListBox);

        sv.addView(rightCol);
        row.addView(sv, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.MATCH_PARENT, 1f));
        aiPane = row;
    }

    private void onModeChanged(int next) {
        mode = next;
        boolean inLyrics = (next == MODE_LYRICS);
        if (flowBg != null) {
            flowBg.setAlpha(inLyrics ? 1f : 0f);
            flowBg.setVisibility(inLyrics ? View.VISIBLE : View.GONE);
            flowBg.setFlowing(active && inLyrics && isPlaying);
        }
        root.setBackgroundColor(cBg);
        if (deskBlurTarget != null) {
            deskBlurTarget.setBackdropColor(cBg);
            deskBlurTarget.invalidateWithConsumers();
        }

        configureBars();
        refreshTopBarTabColors();
        main.removeCallbacks(lyricPosTask);
        if (inLyrics) {
            pollAudioAsync();
            if (active) main.post(lyricPosTask);
        } else {
            pollRemoteAsync();
        }
    }

    private void refreshTopBarTabColors() {
        if (topBar == null) return;
        if (mode == MODE_LYRICS) {
            int base = curPalette.background;
            int tTop = Color.argb(0x58, Color.red(base), Color.green(base), Color.blue(base));
            int tBot = Color.argb(0x72, Color.red(base), Color.green(base), Color.blue(base));
            topBar.setGlassStyle(tTop, tBot, 0x32FFFFFF, 0x0CFFFFFF, true);
            tabLyricsBtn.setBackground(round(MusicThemeExtractor.withAlpha(curPalette.accent, 0.36f), 14));
            tabLyricsBtn.setTextColor(curPalette.text);
            tabPerfBtn.setBackground(round(Color.TRANSPARENT, 14));
            tabPerfBtn.setTextColor(0xD0FFFFFF);
            tabAiBtn.setBackground(round(Color.TRANSPARENT, 14));
            tabAiBtn.setTextColor(0xD0FFFFFF);
            if (topDivider != null) topDivider.setBackgroundColor(0x2AFFFFFF);
            if (pcBtn != null) {
                pcBtn.setBackground(round(0x22FFFFFF, 14));
                pcBtn.setTextColor(curPalette.accent);
            }
            if (closeBtn != null) {
                closeBtn.setBackground(round(0x1AFFFFFF, 14));
                closeBtn.setTextColor(0xE8FFFFFF);
            }
        } else {
            int tTop = theme.isDark ? 0x641F2735 : 0x86FFFFFF;
            int tBot = theme.isDark ? 0x7E10151E : 0x6CE4EBF5;
            int rTop = theme.isDark ? 0x36FFFFFF : 0xC8FFFFFF;
            int rBot = theme.isDark ? 0x0EFFFFFF : 0x3CCBD5E1;
            topBar.setGlassStyle(tTop, tBot, rTop, rBot, theme.isDark);

            int activeBg = Color.argb(theme.isDark ? 0xD6 : 0xEA,
                    Color.red(cAccent), Color.green(cAccent), Color.blue(cAccent));
            int activeFg = contrastOn(cAccent);
            int inactiveFg = theme.isDark ? 0xD4CBD5E1 : 0xCC334155;

            tabLyricsBtn.setBackground(round(Color.TRANSPARENT, 14));
            tabLyricsBtn.setTextColor(inactiveFg);
            tabPerfBtn.setBackground(round(mode == MODE_PERF ? activeBg : Color.TRANSPARENT, 14));
            tabPerfBtn.setTextColor(mode == MODE_PERF ? activeFg : inactiveFg);
            tabAiBtn.setBackground(round(mode == MODE_AI ? activeBg : Color.TRANSPARENT, 14));
            tabAiBtn.setTextColor(mode == MODE_AI ? activeFg : inactiveFg);
            if (topDivider != null) topDivider.setBackgroundColor(theme.isDark ? 0x26FFFFFF : 0x1C0F172A);
            if (pcBtn != null) {
                pcBtn.setBackground(round(theme.isDark ? 0x1EFFFFFF : 0x140F172A, 14));
                pcBtn.setTextColor(cAccentText);
            }
            if (closeBtn != null) {
                closeBtn.setBackground(round(theme.isDark ? 0x18FFFFFF : 0x100F172A, 14));
                closeBtn.setTextColor(cInk);
            }
        }
    }

    private void applyLyricsPalette(MusicThemeExtractor.Palette pal) {
        curPalette = pal != null ? pal : MusicThemeExtractor.defaultPalette();
        if (deskLyricsView != null) deskLyricsView.setAccentColor(curPalette.accent);
        if (deskWaveProgress != null) {
            deskWaveProgress.setPaletteColors(
                    curPalette.accent,
                    MusicThemeExtractor.withAlpha(Color.WHITE, 0.24f),
                    MusicThemeExtractor.withAlpha(curPalette.text, 0.72f));
        }
        if (deskPlayIv != null) deskPlayIv.setTint(curPalette.text);
        if (deskPrevIv != null) deskPrevIv.setTint(curPalette.text);
        if (deskNextIv != null) deskNextIv.setTint(curPalette.text);
        if (lrcTransIv != null && deskLyricsView != null) {
            lrcTransIv.setTint(deskLyricsView.isShowTranslation() ? curPalette.accent : 0x88FFFFFF);
        }
        if (songTitleTv != null) songTitleTv.setTextColor(curPalette.text);
        if (songArtistTv != null) songArtistTv.setTextColor(curPalette.muted);
        refreshAudioSyncBtn();
        if (mode == MODE_LYRICS) refreshTopBarTabColors();
        if (deskBlurTarget != null) deskBlurTarget.invalidateWithConsumers();
    }

    private void showTopBar() {
        main.removeCallbacks(hideTopTask);
        topBar.setVisibility(View.VISIBLE);
        if (deskBlurTarget != null) deskBlurTarget.invalidateWithConsumers();
        topBar.animate().alpha(1f).setDuration(150).start();
        main.postDelayed(hideTopTask, 4500L);
    }

    private long currentEstPosMs() {
        long est = posAnchorMs + (isPlaying && posAnchorAt > 0L ? Math.max(0L, SystemClock.elapsedRealtime() - posAnchorAt) : 0L);
        if (durMs > 0L) est = Math.min(durMs, est);
        return Math.max(0L, est);
    }

    private void pollAudioAsync() {
        final AuraClient.Endpoint ep = currentEp;
        if (ep == null || !ep.hasConnection()) return;
        new Thread(() -> {
            JSONObject np = null;
            try {
                JSONObject st = AuraClient.fetchAudioStatus(prefs, ep);
                if (st != null) np = st.optJSONObject("now_playing");
            } catch (Throwable ignored) {}
            if (np == null || np.optString("title", "").trim().isEmpty()) {
                try {
                    JSONObject rm = AuraClient.fetchRemoteStatus(prefs, ep);
                    if (rm != null && !rm.optString("media_title", "").trim().isEmpty()) {
                        JSONObject fb = new JSONObject();
                        fb.put("title", rm.optString("media_title", ""));
                        fb.put("artist", rm.optString("media_artist", ""));
                        fb.put("playing", rm.optBoolean("media_playing", false));
                        fb.put("lyric_line", rm.optString("media_lyric", ""));
                        fb.put("lyric_sub", rm.optString("media_lyric_sub", ""));
                        fb.put("position_ms", rm.optLong("media_pos_ms", 0L));
                        fb.put("duration_ms", rm.optLong("media_dur_ms", 0L));
                        fb.put("cover_hash", rm.optString("media_cover_hash", ""));
                        np = fb;
                    }
                } catch (Throwable ignored) {}
            }
            final JSONObject finalNp = np;
            main.post(() -> {
                updateLyricsFromJson(finalNp);
                refreshAudioSyncBtn();
            });
        }, "aura-desk-aud").start();
    }

    private void updateLyricsFromJson(JSONObject np) {
        if (np == null) return;
        String title = np.optString("title", "").trim();
        if (title.isEmpty()) {
            isPlaying = false;
            lastTrackKey = "";
            lastLyricHash = "";
            songTitleTv.setText("当前未在播放");
            songArtistTv.setText("灵屿全屏歌词副屏");
            if (deskPlayIv != null) deskPlayIv.setKind(SaltVectorIconView.KIND_PLAY);
            if (coverIv != null) {
                coverIv.setColorFilter(pausedCoverFilter);
                coverIv.animate().scaleX(0.94f).scaleY(0.94f).setDuration(260).start();
            }
            if (deskLyricsView != null) {
                deskLyricsView.setLyricsData("", "", "");
                deskLyricsView.setFallbackLine("播放音乐后实时流光同步歌词");
                deskLyricsView.setPlaying(false);
            }
            if (deskWaveProgress != null) {
                deskWaveProgress.setPlaying(false);
                deskWaveProgress.setProgress(0L, 0L);
            }
            if (flowBg != null) flowBg.setFlowing(false);
            return;
        }
        String artist = np.optString("artist", "").trim();
        String album = np.optString("album", "").trim();
        String trackKey = title + "|" + artist;
        boolean trackChanged = !trackKey.equals(lastTrackKey);
        if (trackChanged) {
            lastTrackKey = trackKey;
            lastLyricHash = "";
            loadingLyricKey = "";
            durMs = 0L;
            if (deskLyricsView != null) deskLyricsView.setLyricsData("", "", "");
        }

        songTitleTv.setText(title);
        songArtistTv.setText(album.isEmpty() ? artist : (artist + " · " + album));

        String line = np.optString("lyric_line", "").trim();
        if (deskLyricsView != null) {
            deskLyricsView.setFallbackLine(line.isEmpty() ? title : line);
        }

        boolean nextPlaying = np.optBoolean("playing", false);
        long nextDur = Math.max(np.optLong("duration_ms", 0L),
                Math.round(np.optDouble("duration_secs", 0.0) * 1000.0));
        if (nextDur > 0L) durMs = nextDur;
        long pMs = np.optLong("position_ms", -1L);
        long nextPos = pMs >= 0L ? pMs : Math.round(np.optDouble("position_secs", 0.0) * 1000.0);
        long estNow = currentEstPosMs();
        if (trackChanged || nextPlaying != isPlaying || Math.abs(nextPos - estNow) > 1500L) {
            posAnchorMs = Math.max(0L, nextPos);
            posAnchorAt = SystemClock.elapsedRealtime();
        }
        if (nextPlaying != isPlaying || trackChanged) {
            isPlaying = nextPlaying;
            if (coverIv != null) {
                if (isPlaying) coverIv.clearColorFilter();
                else coverIv.setColorFilter(pausedCoverFilter);
                coverIv.animate().scaleX(isPlaying ? 1.0f : 0.94f).scaleY(isPlaying ? 1.0f : 0.94f)
                        .setDuration(280).start();
            }
        }
        if (deskPlayIv != null) {
            deskPlayIv.setKind(isPlaying ? SaltVectorIconView.KIND_PAUSE : SaltVectorIconView.KIND_PLAY);
        }
        if (flowBg != null) flowBg.setFlowing(active && mode == MODE_LYRICS && isPlaying);
        if (deskWaveProgress != null) {
            deskWaveProgress.setPlaying(isPlaying);
            deskWaveProgress.setProgress(currentEstPosMs(), durMs);
        }

        final String lrcHash = np.optString("lyric_hash", "").trim();
        final String wantLrcKey = trackKey + "#" + lrcHash;
        if ((trackChanged || (!lrcHash.isEmpty() && !lrcHash.equals(lastLyricHash)))
                && !wantLrcKey.equals(loadingLyricKey)) {
            loadingLyricKey = wantLrcKey;
            fetchSyncedLyricsAsync(currentEp, title, artist, durMs, lrcHash, trackKey);
        }

        final String covHash = np.optString("cover_hash", "").trim();
        if (!covHash.isEmpty() && !covHash.equals(lastCoverHash) && !covHash.equals(loadingCoverHash)) {
            loadingCoverHash = covHash;
            final AuraClient.Endpoint covEp = currentEp;
            final String reqTrack = trackKey;
            new Thread(() -> {
                try {
                    final Bitmap bmp = AuraClient.fetchMediaCover(prefs, covEp);
                    if (bmp != null) {
                        final MusicThemeExtractor.Palette pal = MusicThemeExtractor.extract(bmp);
                        main.post(() -> {
                            if (!reqTrack.equals(lastTrackKey)) return;
                            lastCoverHash = covHash;
                            coverIv.setImageBitmap(bmp);
                            if (isPlaying) coverIv.clearColorFilter();
                            else coverIv.setColorFilter(pausedCoverFilter);
                            if (flowBg != null) flowBg.setCover(bmp, pal);
                            applyLyricsPalette(pal);
                        });
                    }
                } catch (Throwable ignored) {
                } finally {
                    if (covHash.equals(loadingCoverHash)) loadingCoverHash = "";
                }
            }, "aura-desk-cov").start();
        } else if (covHash.isEmpty() && trackChanged) {
            lastCoverHash = "";
            coverIv.setImageDrawable(null);
            MusicThemeExtractor.Palette def = MusicThemeExtractor.defaultPalette();
            if (flowBg != null) flowBg.setCover(null, def);
            applyLyricsPalette(def);
        }
    }

    private void fetchSyncedLyricsAsync(final AuraClient.Endpoint ep, final String title, final String artist,
                                        final long songDurMs, final String lrcHash, final String reqTrackKey) {
        new Thread(() -> {
            String lrc = "", raw = "", trans = "";
            try {
                if (ep != null && ep.hasConnection()) {
                    JSONObject obj = AuraClient.fetchMediaLyrics(prefs, ep);
                    if (obj != null) {
                        lrc = obj.optString("lyric", "");
                        raw = obj.optString("raw_lyric", "");
                        trans = obj.optString("translation_lyric", "");
                    }
                }
            } catch (Throwable ignored) {}
            boolean hasSynced = (!raw.isEmpty() && raw.contains("<")) || (!lrc.isEmpty() && lrc.contains("["));
            if (!hasSynced) {
                try {
                    OnlineLyricsClient.Result ol = OnlineLyricsClient.fetch(title, artist, songDurMs);
                    if (ol != null && ol.hasSyncedContent()) {
                        lrc = ol.lrc;
                        raw = ol.enhancedRaw;
                        trans = ol.translationLrc;
                        hasSynced = true;
                    }
                } catch (Throwable ignored) {}
            }
            final String fLrc = lrc, fRaw = raw, fTrans = trans;
            final boolean fSynced = hasSynced;
            main.post(() -> {
                if (!reqTrackKey.equals(lastTrackKey)) return;
                if (fSynced) {
                    lastLyricHash = lrcHash;
                    if (deskLyricsView != null) {
                        deskLyricsView.setLyricsData(fLrc, fRaw, fTrans);
                        deskLyricsView.updatePosition(currentEstPosMs());
                    }
                }
            });
        }, "aura-desk-lrc").start();
    }

    private void pollRemoteAsync() {
        final AuraClient.Endpoint ep = currentEp;
        if (ep == null || !ep.hasConnection()) return;
        new Thread(() -> {
            try {
                final JSONObject rm = AuraClient.fetchRemoteStatus(prefs, ep);
                main.post(() -> updateRemoteViews(rm));
            } catch (Throwable ignored) {}
        }, "aura-desk-rm").start();
    }

    private void updateRemoteViews(JSONObject rm) {
        if (rm == null) return;

        double cpu = rm.isNull("cpu_pct") ? 0 : rm.optDouble("cpu_pct", 0);
        double cpuT = rm.isNull("cpu_temp") ? 0 : rm.optDouble("cpu_temp", 0);
        double cpuMhz = rm.isNull("cpu_mhz") ? 0 : rm.optDouble("cpu_mhz", 0);
        double cpuW = rm.isNull("cpu_watts") ? 0 : rm.optDouble("cpu_watts", 0);

        double gpu = rm.isNull("gpu_pct") ? 0 : rm.optDouble("gpu_pct", 0);
        double gpuT = rm.isNull("gpu_temp") ? 0 : rm.optDouble("gpu_temp", 0);
        double gpuW = rm.isNull("gpu_watts") ? 0 : rm.optDouble("gpu_watts", 0);
        long vramUsed = rm.isNull("vram_used_mb") ? -1L : rm.optLong("vram_used_mb", -1L);
        long vramTot = rm.isNull("vram_total_mb") ? -1L : rm.optLong("vram_total_mb", -1L);
        String gpuName = rm.optString("gpu_name", "").trim();

        double ram = rm.isNull("ram_pct") ? 0 : rm.optDouble("ram_pct", 0);
        long ramUsed = rm.isNull("ram_used_mb") ? -1L : rm.optLong("ram_used_mb", -1L);
        long ramTot = rm.isNull("ram_total_mb") ? -1L : rm.optLong("ram_total_mb", -1L);

        double sysW;
        if (!rm.isNull("power_w")) sysW = rm.optDouble("power_w", 0);
        else if (cpuW > 0 && gpuW > 0) sysW = cpuW + gpuW;
        else sysW = cpuW;

        boolean hasBat = !rm.isNull("battery_pct");
        int batPct = hasBat ? rm.optInt("battery_pct", 0) : -1;
        boolean charging = rm.optBoolean("charging", false);

        double downBps = rm.isNull("net_down_bps") ? 0 : rm.optDouble("net_down_bps", 0);
        double upBps = rm.isNull("net_up_bps") ? 0 : rm.optDouble("net_up_bps", 0);
        double readBps = rm.isNull("disk_read_bps") ? 0 : rm.optDouble("disk_read_bps", 0);
        double writeBps = rm.isNull("disk_write_bps") ? 0 : rm.optDouble("disk_write_bps", 0);
        double diskPct = rm.isNull("disk_active_pct") ? -1 : rm.optDouble("disk_active_pct", 0);

        latestCpuPct = (float) cpu;
        latestGpuPct = (float) gpu;
        latestPwrW = (float) sysW;

        if (perfBatBadge != null) {
            String dev = rm.optString("device_name", shortPcName(currentEp));
            if (hasBat) {
                perfBatBadge.setText(dev + " · " + batPct + "%" + (charging ? " 充电" : ""));
                perfBatBadge.setTextColor(charging ? cGreen : (batPct <= 20 ? cRed : cInk));
            } else {
                perfBatBadge.setText(dev + " · 交流供电");
                perfBatBadge.setTextColor(cInk);
            }
        }
        if (perfNetBadge != null) {
            perfNetBadge.setText("↓ " + fmtRate(downBps) + "  ·  ↑ " + fmtRate(upBps));
        }

        // Card 1: CPU
        cpuValTv.setText(String.format(Locale.US, "%.0f%%", cpu));
        cpuTempTv.setText(cpuT > 0 ? String.format(Locale.US, "%.0f°C", cpuT) : "--°C");
        cpuTempTv.setTextColor(cpuT >= 82 ? cRed : (cpuT >= 70 ? cAmber : cDim));
        cpuBar.setValue((float) cpu, MetricProgressView.colorForMetric((float) cpu, (float) cpuT, true));
        String cpuSub = "";
        if (cpuMhz > 0) cpuSub += String.format(Locale.US, "%.2f GHz", cpuMhz / 1000.0);
        if (cpuW > 0) cpuSub += (cpuSub.isEmpty() ? "" : " · ") + String.format(Locale.US, "%.1f W", cpuW);
        cpuSubTv.setText(cpuSub.isEmpty() ? "处理器负载" : cpuSub);

        // Card 2: GPU（核显共享显存 < 256MB 时自动回退型号/功耗，避免显示 0.0 / 0.1 GB）
        gpuValTv.setText(String.format(Locale.US, "%.0f%%", gpu));
        gpuTempTv.setText(gpuT > 0 ? String.format(Locale.US, "%.0f°C", gpuT) : "--°C");
        gpuTempTv.setTextColor(gpuT >= 82 ? cRed : (gpuT >= 70 ? cAmber : cDim));
        gpuBar.setValue((float) gpu, cPurple);
        String gpuSub;
        if (vramUsed >= 0 && vramTot >= 256) {
            gpuSub = String.format(Locale.US, "显存 %.1f / %.1f GB", vramUsed / 1024.0, vramTot / 1024.0);
        } else if (gpuW > 0) {
            gpuSub = String.format(Locale.US, "%.1f W", gpuW);
        } else if (!gpuName.isEmpty()) {
            gpuSub = gpuName;
        } else {
            gpuSub = "集成显卡";
        }
        gpuSubTv.setText(gpuSub);

        // Card 3: 内存
        ramValTv.setText(String.format(Locale.US, "%.0f%%", ram));
        ramTotTv.setText(ramTot > 0 ? String.format(Locale.US, "%.0f GB", ramTot / 1024.0) : "-- GB");
        ramBar.setValue((float) ram, ram >= 88 ? cRed : cAmber);
        ramSubTv.setText((ramUsed >= 0 && ramTot > 0)
                ? String.format(Locale.US, "%.1f / %.1f GB", ramUsed / 1024.0, ramTot / 1024.0)
                : "系统内存");

        // Card 4: 整机功耗
        pwrValTv.setText(String.format(Locale.US, "%.1f W", sysW));
        pwrModeTv.setText(hasBat ? (charging ? "充电中" : "电池") : "交流");
        pwrModeTv.setTextColor(charging ? cGreen : cDim);
        float pwrPct = Math.min(100f, (float) (sysW / 120.0 * 100.0));
        pwrBar.setValue(pwrPct, cGreen);
        if (hasBat) {
            pwrSubTv.setText("电量 " + batPct + "%" + (cpuW > 0 && gpuW > 0 ? String.format(Locale.US, " · C+G %.0fW", cpuW + gpuW) : ""));
        } else {
            pwrSubTv.setText(cpuW > 0 && gpuW > 0
                    ? String.format(Locale.US, "CPU %.1fW · GPU %.1fW", cpuW, gpuW)
                    : (cpuW > 0 ? String.format(Locale.US, "CPU %.1fW", cpuW) : "整机估算功耗"));
        }

        // 右侧 I/O 与逐核负载
        if (ioNetDownTv != null) ioNetDownTv.setText("↓ " + fmtRate(downBps));
        if (ioNetUpTv != null) ioNetUpTv.setText("↑ " + fmtRate(upBps));
        if (ioDiskTv != null) ioDiskTv.setText("读 " + fmtRate(readBps) + " · 写 " + fmtRate(writeBps));
        if (ioDiskPctTv != null) {
            ioDiskPctTv.setText(diskPct >= 0 ? String.format(Locale.US, "%.0f%%", diskPct) : "--%");
        }
        if (coreBarsView != null) {
            JSONArray coresArr = rm.optJSONArray("cpu_cores");
            if (coresArr != null && coresArr.length() > 0) {
                int[] cs = new int[coresArr.length()];
                for (int i = 0; i < coresArr.length(); i++) {
                    cs[i] = Math.max(0, Math.min(100, coresArr.optInt(i, 0)));
                }
                coreBarsView.setCores(cs);
            } else {
                coreBarsView.setCores(new int[]{Math.round((float) cpu)});
            }
        }

        // 60 点波形历史
        if (histCount < cpuHist.length) {
            cpuHist[histCount] = (float) cpu;
            gpuHist[histCount] = (float) gpu;
            pwrHist[histCount] = (float) sysW;
            histCount++;
        } else {
            System.arraycopy(cpuHist, 1, cpuHist, 0, cpuHist.length - 1);
            System.arraycopy(gpuHist, 1, gpuHist, 0, gpuHist.length - 1);
            System.arraycopy(pwrHist, 1, pwrHist, 0, pwrHist.length - 1);
            cpuHist[cpuHist.length - 1] = (float) cpu;
            gpuHist[gpuHist.length - 1] = (float) gpu;
            pwrHist[pwrHist.length - 1] = (float) sysW;
        }
        if (sparklineView != null) sparklineView.invalidate();

        // AI & Focus pane（环形进度弧 + AI 额度 + 待审批 + 编队）
        int pomoSec = rm.optInt("pomo_remaining_secs", 0);
        int pomoTotal = Math.max(1, rm.optInt("pomo_total_secs", 1500));
        boolean pomoRun = rm.optBoolean("pomo_running", false);
        String pomoPhase = rm.optString("pomo_phase", "focus");
        boolean isRest = "rest".equals(pomoPhase);
        float prog = Math.max(0f, Math.min(1f, 1f - pomoSec / (float) pomoTotal));

        pomoClockTv.setText(String.format(Locale.US, "%02d:%02d", pomoSec / 60, pomoSec % 60));
        pomoStateTv.setText(pomoRun ? (isRest ? "休息中" : "专注中") : (isRest ? "休息待机" : "已暂停 / 待机"));
        pomoStateTv.setTextColor(isRest ? cGreen : (pomoRun ? cBlue : cDim));
        if (pomoHintTv != null) {
            pomoHintTv.setText(pomoRun
                    ? String.format(Locale.US, "进度 %d%%", Math.round(prog * 100f))
                    : "点击下方开始");
        }
        if (pomoBadgeTv != null) {
            if (pomoRun && isRest) {
                pomoBadgeTv.setText("休息中");
                pomoBadgeTv.setBackground(round(Color.argb(0x28, Color.red(cGreen), Color.green(cGreen), Color.blue(cGreen)), 7));
                pomoBadgeTv.setTextColor(cGreen);
            } else if (pomoRun) {
                pomoBadgeTv.setText("专注中");
                pomoBadgeTv.setBackground(round(cAccentSoft, 7));
                pomoBadgeTv.setTextColor(cAccentText);
            } else {
                pomoBadgeTv.setText((pomoTotal / 60) + " 分钟");
                pomoBadgeTv.setBackground(round(cTrack, 7));
                pomoBadgeTv.setTextColor(cDim);
            }
        }
        if (pomoStartBtn != null) {
            pomoStartBtn.setText(pomoRun ? "暂停" : "开始专注");
        }
        if (pomoRingView != null) {
            pomoRingView.setState(prog, isRest ? cGreen : cAccent);
        }

        renderDeskAiQuotas(rm.optJSONArray("ai_quotas"));

        aiListBox.removeAllViews();
        aiListBox.addView(tv("AI Agent 舰队与审批", 12.5f, cDim, true));
        aiListBox.addView(vspace(6));

        JSONArray asks = rm.optJSONArray("pending_asks");
        if (asks != null && asks.length() > 0) {
            for (int i = 0; i < asks.length(); i++) {
                JSONObject a = asks.optJSONObject(i);
                if (a == null) continue;
                final long askId = a.optLong("id", 0L);
                LinearLayout card = new LinearLayout(this);
                card.setOrientation(LinearLayout.VERTICAL);
                card.setBackground(round(cCtrl, 12));
                card.setPadding(dp(12), dp(10), dp(12), dp(10));
                card.addView(tv("待审批 · " + a.optString("tool", "AI"), 12.5f, cAmber, true));
                card.addView(tv(a.optString("title", "等待确认"), 12f, cInk, false));
                LinearLayout btns = new LinearLayout(this);
                btns.setPadding(0, dp(8), 0, 0);
                Button allow = pillBtn("允许", 0xFF065F46, Color.WHITE);
                allow.setOnClickListener(v -> replyAsk(askId, "allow"));
                Button deny = pillBtn("拒绝", 0xFF991B1B, Color.WHITE);
                deny.setOnClickListener(v -> replyAsk(askId, "deny"));
                btns.addView(allow); btns.addView(hspace(8)); btns.addView(deny);
                card.addView(btns);
                LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
                lp.bottomMargin = dp(8);
                aiListBox.addView(card, lp);
            }
        }

        JSONArray agents = rm.optJSONArray("ai_agents");
        if (agents != null && agents.length() > 0) {
            for (int i = 0; i < agents.length(); i++) {
                JSONObject g = agents.optJSONObject(i);
                if (g == null) continue;
                LinearLayout item = new LinearLayout(this);
                item.setOrientation(LinearLayout.VERTICAL);
                item.setBackground(round(cCtrl, 12));
                item.setPadding(dp(12), dp(8), dp(12), dp(8));
                item.addView(tv(g.optString("tool", "Agent") + " · " + g.optString("project", "") + " (" + g.optString("state", "") + ")",
                        12f, cAccentText, true));
                String step = g.optString("step", "").trim();
                if (!step.isEmpty()) item.addView(tv(step, 11.2f, cDim, false));
                LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
                lp.bottomMargin = dp(6);
                aiListBox.addView(item, lp);
            }
        } else if (asks == null || asks.length() == 0) {
            aiListBox.addView(tv("当前暂无活跃 AI 任务或待审批请求", 12f, cDim, false));
        }
    }

    private void renderDeskAiQuotas(JSONArray quotas) {
        if (deskAiQuotaBox == null) return;
        deskAiQuotaBox.removeAllViews();
        if (quotas == null || quotas.length() == 0) return;

        deskAiQuotaBox.addView(tv("AI 额度进度", 12.5f, cDim, true));
        deskAiQuotaBox.addView(vspace(6));
        int show = Math.min(quotas.length(), 4);
        for (int i = 0; i < show; i++) {
            JSONObject q = quotas.optJSONObject(i);
            if (q == null) continue;
            LinearLayout card = new LinearLayout(this);
            card.setOrientation(LinearLayout.VERTICAL);
            card.setBackground(round(cCtrl, 12));
            card.setPadding(dp(11), dp(8), dp(11), dp(8));

            int accent = cBlue;
            JSONArray rgb = q.optJSONArray("accent_rgb");
            if (rgb != null && rgb.length() >= 3) {
                accent = Color.rgb(rgb.optInt(0, 56), rgb.optInt(1, 189), rgb.optInt(2, 248));
            }
            LinearLayout top = new LinearLayout(this);
            top.setGravity(Gravity.CENTER_VERTICAL);
            View dot = new View(this);
            dot.setBackground(round(accent, 4));
            top.addView(dot, new LinearLayout.LayoutParams(dp(7), dp(7)));
            top.addView(hspace(6));
            String alias = q.optString("alias", q.optString("provider", "AI")).trim();
            top.addView(tv(alias, 12f, cInk, true),
                    new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
            String plan = q.optString("plan", "").trim();
            if (!plan.isEmpty()) {
                top.addView(chipTv(plan, cTrack, cDim));
            }
            card.addView(top);

            JSONArray ws = q.optJSONArray("windows");
            if (ws != null && ws.length() > 0) {
                for (int j = 0; j < Math.min(ws.length(), 2); j++) {
                    JSONObject w = ws.optJSONObject(j);
                    if (w == null) continue;
                    LinearLayout wr = new LinearLayout(this);
                    wr.setGravity(Gravity.CENTER_VERTICAL);
                    LinearLayout.LayoutParams wlp = new LinearLayout.LayoutParams(
                            ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
                    wlp.topMargin = dp(5);
                    wr.addView(tv(w.optString("label", "额度"), 10.5f, cDim, false),
                            new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
                    String rt = w.optString("reset_text", "").trim();
                    if (!rt.isEmpty()) {
                        TextView rtv = tv(rt, 10f, cDim, false);
                        rtv.setPadding(0, 0, dp(6), 0);
                        wr.addView(rtv);
                    }
                    TextView vt = tv(w.optString("value_text", ""), 10.5f, cInk, true);
                    vt.setFontFeatureSettings("tnum");
                    wr.addView(vt);
                    card.addView(wr, wlp);

                    if (!w.isNull("remaining_pct")) {
                        float rem = (float) Math.max(0.0, Math.min(100.0, w.optDouble("remaining_pct", 0.0)));
                        int barCol = rem <= 15f ? cRed : (rem <= 35f ? cAmber : accent);
                        MetricProgressView bar = new MetricProgressView(this, cTrack);
                        bar.setValue(rem, barCol);
                        LinearLayout.LayoutParams blp = new LinearLayout.LayoutParams(
                                ViewGroup.LayoutParams.MATCH_PARENT, dp(4));
                        blp.topMargin = dp(3);
                        card.addView(bar, blp);
                    }
                }
            } else {
                String err = q.optString("error", "").trim();
                card.addView(vspace(3));
                card.addView(tv(err.isEmpty() ? "暂未获取额度" : err, 10.5f, err.isEmpty() ? cDim : cAmber, false));
            }
            LinearLayout.LayoutParams clp = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            clp.bottomMargin = dp(6);
            deskAiQuotaBox.addView(card, clp);
        }
        deskAiQuotaBox.addView(vspace(4));
    }

    private void replyAsk(long id, String act) {
        final AuraClient.Endpoint ep = currentEp;
        new Thread(() -> {
            boolean ok = AuraClient.postAiAsk(prefs, ep, id, act);
            main.post(() -> {
                toast(ok ? ("已发送：" + ("allow".equals(act) ? "允许" : "拒绝")) : "操作失败");
                pollRemoteAsync();
            });
        }, "aura-desk-ask").start();
    }

    private void sendMediaAsync(final String action) {
        final AuraClient.Endpoint ep = currentEp;
        new Thread(() -> {
            AuraClient.postMedia(prefs, ep, action);
            main.postDelayed(this::pollAudioAsync, 260L);
        }, "aura-desk-med").start();
    }

    private void toggleAudioSync() {
        if (AudioSyncService.getLiveState().active) {
            AudioSyncService.stopService(this);
        } else if (currentEp != null && currentEp.hasConnection()) {
            prefs.setAudioTargetPcKey(currentEp.key);
            AudioSyncService.startForPc(this, currentEp.key, prefs.getAudioCodec());
        }
        main.postDelayed(this::refreshAudioSyncBtn, 220L);
    }

    private void refreshAudioSyncBtn() {
        if (audioSyncWrap == null || audioSyncLabelTv == null || audioSyncIconIv == null) return;
        boolean on = AudioSyncService.getLiveState().active;
        audioSyncLabelTv.setText(on ? "同步中" : "同步听歌");
        int bg = on ? MusicThemeExtractor.withAlpha(cGreen, 0.34f) : MusicThemeExtractor.withAlpha(Color.WHITE, 0.18f);
        int fg = on ? 0xFFA7F3D0 : curPalette.text;
        audioSyncWrap.setBackground(round(bg, 16));
        audioSyncLabelTv.setTextColor(fg);
        audioSyncIconIv.setTint(fg);
    }

    private void showPcPicker() {
        List<Prefs.SavedPc> pcs = prefs.getSavedPcs();
        if (pcs.isEmpty()) return;
        final Dialog dlg = new Dialog(this);
        dlg.requestWindowFeature(Window.FEATURE_NO_TITLE);
        dlg.setCanceledOnTouchOutside(true);

        LinearLayout card = new LinearLayout(this);
        card.setOrientation(LinearLayout.VERTICAL);
        card.setBackground(round(cCard, 20));
        card.setPadding(dp(18), dp(16), dp(18), dp(14));

        LinearLayout hdr = new LinearLayout(this);
        hdr.setGravity(Gravity.CENTER_VERTICAL);
        hdr.addView(tv("切换副屏数据源电脑", 15.5f, cInk, true),
                new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        Button closeDlg = pillBtn("关闭", cCtrl, cInk);
        closeDlg.setOnClickListener(v -> dlg.dismiss());
        hdr.addView(closeDlg);
        card.addView(hdr);
        card.addView(vspace(12));

        ScrollView sv = new ScrollView(this);
        LinearLayout listBox = new LinearLayout(this);
        listBox.setOrientation(LinearLayout.VERTICAL);
        String curKey = currentEp == null ? "" : currentEp.key;
        for (int i = 0; i < pcs.size(); i++) {
            final Prefs.SavedPc pc = pcs.get(i);
            final AuraClient.Endpoint epItem = AuraClient.Endpoint.fromSavedPc(prefs, pc);
            boolean isCur = epItem.key != null && epItem.key.equals(curKey);
            LinearLayout item = new LinearLayout(this);
            item.setOrientation(LinearLayout.HORIZONTAL);
            item.setGravity(Gravity.CENTER_VERTICAL);
            item.setBackground(round(isCur ? cAccentSoft : cCtrl, 14));
            item.setPadding(dp(14), dp(11), dp(14), dp(11));

            LinearLayout col = new LinearLayout(this);
            col.setOrientation(LinearLayout.VERTICAL);
            col.addView(tv(pc.name, 13.8f, cInk, true));
            String addr = pc.port > 0 ? (pc.host + ":" + pc.port) : pc.host;
            col.addView(tv(addr, 11.2f, cDim, false));
            item.addView(col, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));

            if (isCur) {
                TextView badge = chipTv("当前", cAccentSoft, cAccentText);
                item.addView(badge);
            }
            item.setOnClickListener(v -> {
                currentEp = AuraClient.Endpoint.fromSavedPc(prefs, pc);
                pcBtn.setText(shortPcName(currentEp));
                lastCoverHash = "";
                lastTrackKey = "";
                lastLyricHash = "";
                pollAudioAsync();
                pollRemoteAsync();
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
            w.setBackgroundDrawable(new ColorDrawable(Color.TRANSPARENT));
            WindowManager.LayoutParams lp = w.getAttributes();
            int maxW = Math.min(dp(380), Math.max(dp(260), getResources().getDisplayMetrics().widthPixels - dp(48)));
            lp.width = maxW;
            lp.height = WindowManager.LayoutParams.WRAP_CONTENT;
            lp.dimAmount = 0.58f;
            w.setAttributes(lp);
            w.addFlags(WindowManager.LayoutParams.FLAG_DIM_BEHIND);
        }
        dlg.show();
    }

    private static String shortPcName(AuraClient.Endpoint ep) {
        String n = (ep == null || ep.name == null || ep.name.trim().isEmpty()) ? "电脑" : ep.name.trim();
        return n.length() > 8 ? (n.substring(0, 8) + "…") : n;
    }

    private static String fmtRate(double bps) {
        double v = Math.max(0.0, bps);
        if (v < 1024.0) return String.format(Locale.US, "%.0f B/s", v);
        if (v < 1024.0 * 1024.0) return String.format(Locale.US, "%.1f KB/s", v / 1024.0);
        if (v < 1024.0 * 1024.0 * 1024.0) return String.format(Locale.US, "%.1f MB/s", v / (1024.0 * 1024.0));
        return String.format(Locale.US, "%.2f GB/s", v / (1024.0 * 1024.0 * 1024.0));
    }

    @Override
    protected void onResume() {
        super.onResume();
        configureBars();
        active = true;
        IntentFilter f = new IntentFilter(AudioSyncService.ACTION_AUDIO_STATE);
        if (Build.VERSION.SDK_INT >= 33) registerReceiver(stateReceiver, f, RECEIVER_NOT_EXPORTED);
        else registerReceiver(stateReceiver, f);
        if (flowBg != null) flowBg.setFlowing(mode == MODE_LYRICS && isPlaying);
        main.post(tickTask);
        if (mode == MODE_LYRICS) main.post(lyricPosTask);
    }

    @Override
    protected void onPause() {
        active = false;
        main.removeCallbacks(tickTask);
        main.removeCallbacks(hideTopTask);
        main.removeCallbacks(lyricPosTask);
        if (flowBg != null) flowBg.setFlowing(false);
        try { unregisterReceiver(stateReceiver); } catch (Throwable ignored) {}
        super.onPause();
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
                    int lightMask = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS
                            | WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS;
                    ctrl.setSystemBarsAppearance((!theme.isDark && mode != MODE_LYRICS) ? lightMask : 0, lightMask);
                }
            }
        } catch (Throwable ignored) {}
    }

    private void attachPressScale(View v) {
        v.setOnTouchListener((view, ev) -> {
            int act = ev.getActionMasked();
            if (act == MotionEvent.ACTION_DOWN) {
                view.animate().scaleX(0.90f).scaleY(0.90f).setDuration(80).start();
            } else if (act == MotionEvent.ACTION_UP || act == MotionEvent.ACTION_CANCEL) {
                view.animate().scaleX(1f).scaleY(1f).setDuration(140).start();
            }
            return false;
        });
    }

    private TextView tv(String s, float sp, int col, boolean bold) {
        TextView t = new TextView(this);
        t.setText(s);
        t.setTextSize(sp);
        t.setTextColor(col);
        if (bold) t.setTypeface(Typeface.DEFAULT_BOLD);
        return t;
    }

    private TextView subTv(String s) {
        TextView t = tv(s, 10.8f, cDim, false);
        t.setSingleLine(true);
        t.setEllipsize(TextUtils.TruncateAt.END);
        t.setFontFeatureSettings("tnum");
        return t;
    }

    private static int contrastOn(int bg) {
        double lum = 0.299 * Color.red(bg) + 0.587 * Color.green(bg) + 0.114 * Color.blue(bg);
        return lum >= 165.0 ? 0xFF0F172A : Color.WHITE;
    }

    private TextView chipTv(String s, int bg, int fg) {
        TextView t = tv(s, 10f, fg, true);
        t.setBackground(round(bg, 7));
        t.setPadding(dp(6), dp(2), dp(6), dp(2));
        t.setSingleLine(true);
        t.setFontFeatureSettings("tnum");
        return t;
    }

    private TextView statusBadge(String s, int bg, int fg) {
        TextView t = tv(s, 11f, fg, true);
        t.setBackground(round(bg, 10));
        t.setPadding(dp(10), dp(4), dp(10), dp(4));
        t.setSingleLine(true);
        t.setFontFeatureSettings("tnum");
        return t;
    }

    private Button pillBtn(String txt, int bg, int fg) {
        Button b = new Button(this);
        b.setAllCaps(false);
        b.setSingleLine(true);
        b.setText(txt);
        b.setTextSize(11.5f);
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

    private View vspace(int h) {
        View v = new View(this);
        v.setLayoutParams(new LinearLayout.LayoutParams(1, dp(h)));
        return v;
    }

    private int dp(int v) { return Math.round(v * getResources().getDisplayMetrics().density); }
    private void toast(String msg) { Toast.makeText(this, msg, Toast.LENGTH_SHORT).show(); }

    /** 60 点实时双轴双面积折线图（左轴 % / 右轴 W，CPU/GPU 渐变填充 + 功耗折线）。 */
    private final class SparklineView extends View {
        private final Paint cpuLine = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint gpuLine = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint pwrLine = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint areaPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint gridPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint axisPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint pwrAxisPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint legendPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint dotPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Path linePath = new Path();
        private final Path areaPath = new Path();
        private final float d;

        SparklineView(Context ctx) {
            super(ctx);
            d = ctx.getResources().getDisplayMetrics().density;
            float sp = ctx.getResources().getDisplayMetrics().scaledDensity;

            cpuLine.setColor(cBlue);
            cpuLine.setStyle(Paint.Style.STROKE);
            cpuLine.setStrokeWidth(2.2f * d);
            cpuLine.setStrokeCap(Paint.Cap.ROUND);
            cpuLine.setStrokeJoin(Paint.Join.ROUND);

            gpuLine.setColor(cPurple);
            gpuLine.setStyle(Paint.Style.STROKE);
            gpuLine.setStrokeWidth(1.9f * d);
            gpuLine.setStrokeCap(Paint.Cap.ROUND);
            gpuLine.setStrokeJoin(Paint.Join.ROUND);

            pwrLine.setColor(cGreen);
            pwrLine.setStyle(Paint.Style.STROKE);
            pwrLine.setStrokeWidth(1.8f * d);
            pwrLine.setStrokeCap(Paint.Cap.ROUND);
            pwrLine.setStrokeJoin(Paint.Join.ROUND);

            gridPaint.setColor(theme.isDark ? 0x1EFFFFFF : 0x180F172A);
            gridPaint.setStrokeWidth(1f);

            axisPaint.setColor(theme.isDark ? 0x7894A3B8 : 0x9964748B);
            axisPaint.setTextSize(9.5f * sp);
            axisPaint.setFontFeatureSettings("tnum");

            pwrAxisPaint.setColor(Color.argb(0xAA, Color.red(cGreen), Color.green(cGreen), Color.blue(cGreen)));
            pwrAxisPaint.setTextSize(9.5f * sp);
            pwrAxisPaint.setFontFeatureSettings("tnum");

            legendPaint.setColor(cInk);
            legendPaint.setTextSize(10.5f * sp);
            legendPaint.setTypeface(Typeface.DEFAULT_BOLD);
            legendPaint.setFontFeatureSettings("tnum");
        }

        @Override
        protected void onDraw(Canvas canvas) {
            int w = getWidth(), h = getHeight();
            if (w <= 0 || h <= 0) return;

            float lx = 14f * d;
            float ly = 19f * d;
            lx = drawLegendItem(canvas, lx, ly, cBlue, String.format(Locale.US, "CPU %.0f%%", latestCpuPct));
            lx = drawLegendItem(canvas, lx + 14f * d, ly, cPurple, String.format(Locale.US, "GPU %.0f%%", latestGpuPct));
            drawLegendItem(canvas, lx + 14f * d, ly, cGreen, String.format(Locale.US, "功耗 %.1fW", latestPwrW));

            float padL = 36f * d, padR = 36f * d, padT = 32f * d, padB = 14f * d;
            float gw = Math.max(1f, w - padL - padR);
            float gh = Math.max(1f, h - padT - padB);

            float maxPwr = 60f;
            for (int i = 0; i < histCount; i++) {
                if (pwrHist[i] > maxPwr) maxPwr = pwrHist[i] * 1.15f;
            }

            // 左轴 % 刻度 + 水平参考网格
            String[] ticks = new String[]{"100%", "50%", "0%"};
            for (int i = 0; i < 3; i++) {
                float y = padT + gh * i / 2f;
                canvas.drawLine(padL, y, padL + gw, y, gridPaint);
                axisPaint.setTextAlign(Paint.Align.RIGHT);
                canvas.drawText(ticks[i], padL - 6f * d, y + 3.5f * d, axisPaint);
            }
            // 右轴 W 功耗刻度
            pwrAxisPaint.setTextAlign(Paint.Align.LEFT);
            canvas.drawText(String.format(Locale.US, "%.0fW", maxPwr), padL + gw + 6f * d, padT + 3.5f * d, pwrAxisPaint);
            canvas.drawText("0W", padL + gw + 6f * d, padT + gh + 3.5f * d, pwrAxisPaint);

            if (histCount < 2) return;

            drawFilledSeries(canvas, gpuHist, 100f, gpuLine,
                    Color.argb(theme.isDark ? 0x33 : 0x22, Color.red(cPurple), Color.green(cPurple), Color.blue(cPurple)),
                    padL, padT, gw, gh);
            drawFilledSeries(canvas, cpuHist, 100f, cpuLine,
                    Color.argb(theme.isDark ? 0x3A : 0x26, Color.red(cBlue), Color.green(cBlue), Color.blue(cBlue)),
                    padL, padT, gw, gh);
            drawLineOnly(canvas, pwrHist, maxPwr, pwrLine, padL, padT, gw, gh);

            float lastX = padL + gw;
            drawEndDot(canvas, lastX, padT + gh * (1f - clamp01(gpuHist[histCount - 1] / 100f)), cPurple);
            drawEndDot(canvas, lastX, padT + gh * (1f - clamp01(cpuHist[histCount - 1] / 100f)), cBlue);
            drawEndDot(canvas, lastX, padT + gh * (1f - clamp01(pwrHist[histCount - 1] / maxPwr)), cGreen);
        }

        private float drawLegendItem(Canvas canvas, float x, float y, int color, String text) {
            dotPaint.setColor(color);
            canvas.drawCircle(x + 3.5f * d, y - 3.5f * d, 3.5f * d, dotPaint);
            canvas.drawText(text, x + 11f * d, y, legendPaint);
            return x + 11f * d + legendPaint.measureText(text);
        }

        private void drawFilledSeries(Canvas canvas, float[] arr, float maxV, Paint strokeP,
                                      int topAlphaColor, float px, float py, float gw, float gh) {
            linePath.reset();
            areaPath.reset();
            int n = histCount;
            float baseY = py + gh;
            for (int i = 0; i < n; i++) {
                float x = px + gw * i / Math.max(1, n - 1);
                float y = py + gh * (1f - clamp01(arr[i] / maxV));
                if (i == 0) {
                    linePath.moveTo(x, y);
                    areaPath.moveTo(x, baseY);
                    areaPath.lineTo(x, y);
                } else {
                    linePath.lineTo(x, y);
                    areaPath.lineTo(x, y);
                }
            }
            areaPath.lineTo(px + gw, baseY);
            areaPath.close();
            areaPaint.setShader(new LinearGradient(0f, py, 0f, baseY,
                    topAlphaColor, Color.TRANSPARENT, Shader.TileMode.CLAMP));
            canvas.drawPath(areaPath, areaPaint);
            canvas.drawPath(linePath, strokeP);
        }

        private void drawLineOnly(Canvas canvas, float[] arr, float maxV, Paint strokeP,
                                  float px, float py, float gw, float gh) {
            linePath.reset();
            int n = histCount;
            for (int i = 0; i < n; i++) {
                float x = px + gw * i / Math.max(1, n - 1);
                float y = py + gh * (1f - clamp01(arr[i] / maxV));
                if (i == 0) linePath.moveTo(x, y);
                else linePath.lineTo(x, y);
            }
            canvas.drawPath(linePath, strokeP);
        }

        private void drawEndDot(Canvas canvas, float x, float y, int color) {
            dotPaint.setColor(cCard);
            canvas.drawCircle(x, y, 4.4f * d, dotPaint);
            dotPaint.setColor(color);
            canvas.drawCircle(x, y, 2.8f * d, dotPaint);
        }

        private float clamp01(float v) {
            return Math.max(0f, Math.min(1f, v));
        }
    }

    /** 番茄钟精密刻度圆环进度弧（12 点刻度 + 柔和辉光底弧 + 头部光点）。 */
    private static final class PomoRingView extends View {
        private final Paint trackP = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint tickP = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint glowP = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint arcP = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint dotP = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final RectF rf = new RectF();
        private final float strokeW;
        private final float d;
        private int accentCol;
        private float progress = 0f;

        PomoRingView(Context ctx, int trackColor, int defaultAccent, boolean isDark) {
            super(ctx);
            d = ctx.getResources().getDisplayMetrics().density;
            strokeW = 7.0f * d;
            accentCol = defaultAccent;
            trackP.setStyle(Paint.Style.STROKE);
            trackP.setStrokeWidth(strokeW);
            trackP.setColor(trackColor);
            tickP.setStyle(Paint.Style.STROKE);
            tickP.setStrokeWidth(1.5f * d);
            tickP.setStrokeCap(Paint.Cap.ROUND);
            tickP.setColor(isDark ? 0x24FFFFFF : 0x1A0F172A);
            glowP.setStyle(Paint.Style.STROKE);
            glowP.setStrokeWidth(strokeW * 2.1f);
            glowP.setStrokeCap(Paint.Cap.ROUND);
            arcP.setStyle(Paint.Style.STROKE);
            arcP.setStrokeWidth(strokeW);
            arcP.setStrokeCap(Paint.Cap.ROUND);
            arcP.setColor(accentCol);
            dotP.setStyle(Paint.Style.FILL);
        }

        void setState(float prog, int color) {
            float p = Math.max(0f, Math.min(1f, prog));
            if (Math.abs(p - progress) > 0.002f || accentCol != color) {
                progress = p;
                accentCol = color;
                arcP.setColor(color);
                invalidate();
            }
        }

        @Override
        protected void onDraw(Canvas canvas) {
            float w = getWidth(), h = getHeight();
            float s = Math.min(w, h) - strokeW * 2.3f;
            if (s <= 4f) return;
            float cx = w * 0.5f, cy = h * 0.5f, r = s * 0.5f;
            rf.set(cx - r, cy - r, cx + r, cy + r);

            // 12 刻度内圈表盘纹理
            float innerR1 = r - strokeW * 1.15f;
            float innerR2 = innerR1 - 4.5f * d;
            for (int i = 0; i < 12; i++) {
                double ang = Math.toRadians(i * 30.0 - 90.0);
                float cos = (float) Math.cos(ang);
                float sin = (float) Math.sin(ang);
                float tLen = (i % 3 == 0) ? (innerR2 - 2.0f * d) : innerR2;
                canvas.drawLine(cx + cos * innerR1, cy + sin * innerR1,
                        cx + cos * tLen, cy + sin * tLen, tickP);
            }

            canvas.drawOval(rf, trackP);
            if (progress > 0.003f) {
                float sweep = 360f * progress;
                glowP.setColor(Color.argb(0x2E, Color.red(accentCol), Color.green(accentCol), Color.blue(accentCol)));
                canvas.drawArc(rf, -90f, sweep, false, glowP);
                canvas.drawArc(rf, -90f, sweep, false, arcP);
                if (progress > 0.01f) {
                    double tipAng = Math.toRadians(-90.0 + sweep);
                    float tx = cx + (float) Math.cos(tipAng) * r;
                    float ty = cy + (float) Math.sin(tipAng) * r;
                    dotP.setColor(Color.WHITE);
                    canvas.drawCircle(tx, ty, 3.0f * d, dotP);
                    dotP.setColor(accentCol);
                    canvas.drawCircle(tx, ty, 1.8f * d, dotP);
                }
            }
        }
    }

    /** CPU 逐核负载迷你圆角柱图（<60% 冰蓝 / 60-84% 琥珀 / >=85% 珊瑚红）。 */
    private static final class CoreBarsView extends View {
        private final Paint trackPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint barPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final RectF rect = new RectF();
        private final float d;
        private final int blueCol;
        private final int amberCol;
        private final int redCol;
        private int[] cores = new int[]{0};

        CoreBarsView(Context ctx, int trackColor, int blueColor, int amberColor, int redColor) {
            super(ctx);
            d = ctx.getResources().getDisplayMetrics().density;
            trackPaint.setColor(trackColor);
            this.blueCol = blueColor;
            this.amberCol = amberColor;
            this.redCol = redColor;
        }

        void setCores(int[] next) {
            if (next == null || next.length == 0) return;
            this.cores = next;
            invalidate();
        }

        @Override
        protected void onDraw(Canvas canvas) {
            int w = getWidth(), h = getHeight();
            int n = cores.length;
            if (w <= 0 || h <= 0 || n <= 0) return;
            float gap = Math.max(2f * d, Math.min(5f * d, w * 0.025f));
            float bw = Math.max(2.5f * d, (w - gap * (n - 1)) / n);
            float r = Math.min(bw * 0.5f, 4f * d);
            for (int i = 0; i < n; i++) {
                float x = i * (bw + gap);
                if (x >= w) break;
                float x2 = Math.min(w, x + bw);
                rect.set(x, 0f, x2, h);
                canvas.drawRoundRect(rect, r, r, trackPaint);
                int pct = Math.max(0, Math.min(100, cores[i]));
                float bh = Math.max(pct > 0 ? 3f * d : 0f, h * pct / 100f);
                if (bh > 0f) {
                    int col = pct >= 85 ? redCol : (pct >= 60 ? amberCol : blueCol);
                    barPaint.setColor(col);
                    rect.set(x, h - bh, x2, h);
                    canvas.drawRoundRect(rect, r, r, barPaint);
                }
            }
        }
    }
}
