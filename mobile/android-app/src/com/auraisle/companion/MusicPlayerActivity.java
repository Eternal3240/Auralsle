package com.auraisle.companion;

import android.animation.ValueAnimator;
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
import android.graphics.RadialGradient;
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
import android.view.VelocityTracker;
import android.view.View;
import android.view.ViewConfiguration;
import android.view.ViewGroup;
import android.view.Window;
import android.view.WindowInsets;
import android.view.WindowManager;
import android.view.animation.DecelerateInterpolator;
import android.view.animation.OvershootInterpolator;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;
import android.widget.Toast;

import org.json.JSONObject;

import java.util.List;
import java.util.Locale;

/**
 * 1:1 复刻椒盐音乐（Moriafly/SaltPlayerSource + SaltUI）全屏播放界面：
 * - 统一复用 PC 音乐岛动态配色与极光流光背景（MusicThemeExtractor + SaltFlowBackgroundView）；
 * - 交互式双页 SaltStagePager：任意位置左右跟手拖动无缝切换「封面页 ↔ 景深歌词页」；
 * - 完整椒盐手势：封面左右滑切歌、单击切歌词、双击播放/暂停并弹居中矢量 HUD、长按打开音质面板、
 *   全屏下滑关闭（支持惯性甩出）、底部上滑打开音质面板、进度条拖动浮动时间气泡、时长点击切换剩余时间、
 *   歌词页支持译文与左/中对齐切换、惯性抛滑、参考线胶囊跳转与双击播控；
 * - 修复远端同步歌曲进度卡死在 0:00、单行歌词及高清封面升级逻辑。
 */
public class MusicPlayerActivity extends Activity {
    private Prefs prefs;
    private final Handler main = new Handler(Looper.getMainLooper());
    private String preferredPcKey = "";

    private FrameLayout host;
    private SaltFlowBackgroundView flowBg;
    private LinearLayout rootCol;
    private SaltStagePager stagePager;
    private LinearLayout coverStage;
    private LinearLayout lyricsStage;

    private TextView devicePillTv;
    private View deviceDotView;
    private View topHandleView;
    private SaltVectorIconView closeIv, moreIv;
    private LinearLayout devicePillRow;
    private PageDotsView pageDotsView;
    private FrameLayout coverWrap;
    private CoverGlowView coverGlowView;
    private FrameLayout coverFrame;
    private ImageView coverIv;
    private VinylPlaceholderView coverPlaceholder;
    private ImageView miniCoverIv;
    private TextView titleTv, artistTv;
    private TextView miniTitleTv, miniArtistTv;
    private SaltVectorIconView translateBtnIv, alignBtnIv, lrcSyncBtnIv, lrcFxBtnIv;
    private FrameLayout lrcPlayCircleWrap;
    private SaltVectorIconView lrcPlayBtnIv;
    private MetricProgressView lrcMiniProgress;
    private LinearLayout lrcPreviewWrap;
    private TextView previewLrcMainTv, previewLrcSubTv;
    private SaltLyricsView lyricsView;

    private FrameLayout progressHost;
    private MusicIslandWaveProgressView progressBar;
    private TextView scrubPreviewTv;
    private TextView elapsedTv, durationTv, specPillTv;
    private SaltVectorIconView syncBtnIv, prevBtnIv, playBtnIv, nextBtnIv, lrcBtnIv;
    private FrameLayout playCircleWrap;
    private RelativeCapsuleSliderView volBar;
    private FrameLayout centerHudWrap;
    private SaltVectorIconView centerHudIcon;

    private boolean lyricsMode = false;
    private float pageOffset = 0f;
    private boolean userSeeking = false;
    private boolean showRemainingTime = false;
    private boolean localMuted = false;
    private boolean playing = false;
    private long durationMs = 0L;
    private long posAnchorMs = 0L;
    private long posAnchorElapsed = 0L;
    private String lastCoverHash = "";
    private String lastLyricHash = "";
    private String lastTrackKey = "";
    private long lastLyricAttemptMs = 0L;
    private int lyricRetryCount = 0;
    private String onlineFallbackTriedTrackKey = "";
    private String curTitleStr = "";
    private String curArtistStr = "";
    private Bitmap currentCoverBmp;
    private MusicThemeExtractor.Palette curPalette = MusicThemeExtractor.defaultPalette();
    private int accentColor = 0xFF98E5C2;
    private int rootBottomInset = 0;
    private int cachedPcVol = 80;
    private int preMuteVol = 80;

    private final Runnable uiTick = new Runnable() {
        @Override
        public void run() {
            long est = estimatePosMs();
            if (!userSeeking) {
                progressBar.setProgress(durationMs > 0L ? Math.min(durationMs, Math.max(0L, est)) : 0L, durationMs);
            }
            if (lrcMiniProgress != null) {
                float pct = durationMs > 0L ? (Math.min(durationMs, Math.max(0L, est)) * 100f / durationMs) : 0f;
                lrcMiniProgress.setValue(pct, curPalette.accent);
            }
            elapsedTv.setText(formatTime(est));
            updateDurationText(est);
            lyricsView.updatePosition(est);
            if (lyricsView.hasParsedLyrics()) {
                String curL = lyricsView.getCurrentLineText();
                String curS = lyricsView.getCurrentSubText();
                if (!curL.isEmpty()) {
                    previewLrcMainTv.setText(curL);
                    previewLrcMainTv.setTextColor(curPalette.text);
                    previewLrcSubTv.setText(curS);
                    previewLrcSubTv.setTextColor(curPalette.muted);
                    previewLrcSubTv.setVisibility(curS.isEmpty() ? View.GONE : View.VISIBLE);
                    lrcPreviewWrap.setVisibility(View.VISIBLE);
                }
            }
            main.postDelayed(this, playing ? 100L : 650L);
        }
    };

    private final Runnable pollTick = new Runnable() {
        @Override
        public void run() {
            pollMediaAndLyrics();
            main.postDelayed(this, 1800L);
        }
    };

    private final BroadcastReceiver stateRx = new BroadcastReceiver() {
        @Override
        public void onReceive(Context context, Intent intent) {
            AuraClient.Endpoint ep = activeEp();
            JSONObject np = (ep != null && ep.key != null && AuraForegroundService.sRemoteMediaByPc.containsKey(ep.key))
                    ? AuraForegroundService.sRemoteMediaByPc.get(ep.key)
                    : AuraForegroundService.getActiveRemoteMedia(prefs);
            applyMediaJson(np);
            refreshDevicePill();
            refreshSpecPill();
            refreshVolumeBar();
        }
    };

    private AuraClient.Endpoint activeEp() {
        AudioSyncService.LiveState st = AudioSyncService.getLiveState();
        if (st.active && st.pcKey != null && !st.pcKey.isEmpty()) {
            for (Prefs.SavedPc pc : prefs.getSavedPcs()) {
                if (st.pcKey.equals(pc.stableKey())) {
                    return AuraClient.Endpoint.fromSavedPc(prefs, pc);
                }
            }
        }
        if (preferredPcKey != null && !preferredPcKey.isEmpty()) {
            for (Prefs.SavedPc pc : prefs.getSavedPcs()) {
                if (preferredPcKey.equals(pc.stableKey())) {
                    JSONObject np = AuraForegroundService.sRemoteMediaByPc.get(preferredPcKey);
                    if (np != null && !np.optString("title", "").trim().isEmpty()) {
                        return AuraClient.Endpoint.fromSavedPc(prefs, pc);
                    }
                }
            }
        }
        return AuraForegroundService.resolveActiveMediaEndpoint(prefs);
    }

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        prefs = new Prefs(this);
        if (getIntent() != null) {
            String ek = getIntent().getStringExtra(AudioSyncService.EXTRA_PC_KEY);
            if (ek != null && !ek.isEmpty()) preferredPcKey = ek;
        }
        setupEdgeToEdge();

        host = new FrameLayout(this);
        host.setBackgroundColor(0xFF0A0E17);

        flowBg = new SaltFlowBackgroundView(this);
        host.addView(flowBg, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

        rootCol = new LinearLayout(this);
        rootCol.setOrientation(LinearLayout.VERTICAL);
        host.addView(rootCol, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

        rootCol.setOnApplyWindowInsetsListener((v, insets) -> {
            int top, bot;
            if (Build.VERSION.SDK_INT >= 30) {
                android.graphics.Insets sb = insets.getInsets(WindowInsets.Type.systemBars());
                top = sb.top;
                bot = sb.bottom;
            } else {
                top = insets.getSystemWindowInsetTop();
                bot = insets.getSystemWindowInsetBottom();
            }
            rootBottomInset = bot;
            v.setPadding(0, top, 0, bot);
            return insets;
        });

        buildTopBar();
        buildCenterStages();
        buildCenterActionHud();

        setContentView(host);
        applyPaletteColors(curPalette);
        applyMediaJson(AuraForegroundService.getActiveRemoteMedia(prefs));
        refreshDevicePill();
        refreshSpecPill();
        refreshVolumeBar();
        pollMediaAndLyrics();
    }

    @SuppressWarnings("deprecation")
    private void setupEdgeToEdge() {
        Window w = getWindow();
        if (w == null) return;
        w.setStatusBarColor(Color.TRANSPARENT);
        w.setNavigationBarColor(Color.TRANSPARENT);
        if (Build.VERSION.SDK_INT >= 30) {
            w.setDecorFitsSystemWindows(false);
        } else {
            w.getDecorView().setSystemUiVisibility(
                    View.SYSTEM_UI_FLAG_LAYOUT_STABLE
                            | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN
                            | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION);
        }
    }

    private void buildTopBar() {
        LinearLayout topWrap = new LinearLayout(this);
        topWrap.setOrientation(LinearLayout.VERTICAL);
        topWrap.setGravity(Gravity.CENTER_HORIZONTAL);
        topWrap.setPadding(dp(14), dp(8), dp(14), dp(4));

        // 椒盐顶部手势抓手条（下滑关闭）
        topHandleView = new View(this);
        topHandleView.setBackground(roundRect(0x46FFFFFF, 2));
        LinearLayout.LayoutParams hLp = new LinearLayout.LayoutParams(dp(38), dp(4));
        hLp.bottomMargin = dp(10);
        topWrap.addView(topHandleView, hLp);
        attachSwipeDownDismiss(topWrap, true);

        LinearLayout top = new LinearLayout(this);
        top.setGravity(Gravity.CENTER_VERTICAL);

        closeIv = new SaltVectorIconView(this, SaltVectorIconView.KIND_CLOSE, 0xD8FFFFFF);
        closeIv.setPadding(dp(10), dp(10), dp(10), dp(10));
        closeIv.setOnClickListener(v -> {
            tapSpring(v);
            finish();
        });
        top.addView(closeIv, new LinearLayout.LayoutParams(dp(40), dp(40)));

        // 顶部居中双页指示点（严格对齐图2：轻点在封面页与纯净歌词页间切换）
        FrameLayout midWrap = new FrameLayout(this);
        pageDotsView = new PageDotsView(this);
        pageDotsView.setPadding(dp(12), dp(8), dp(12), dp(8));
        pageDotsView.setOnClickListener(v -> {
            tapSpring(v);
            stagePager.animateToPage(lyricsMode ? 0 : 1);
        });
        midWrap.addView(pageDotsView, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.CENTER));
        top.addView(midWrap, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));

        moreIv = new SaltVectorIconView(this, SaltVectorIconView.KIND_MORE, 0xD8FFFFFF);
        moreIv.setPadding(dp(10), dp(10), dp(10), dp(10));
        moreIv.setOnClickListener(v -> {
            tapSpring(v);
            showQuickFxSheet();
        });
        top.addView(moreIv, new LinearLayout.LayoutParams(dp(40), dp(40)));

        topWrap.addView(top, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        rootCol.addView(topWrap);
    }

    private void buildCenterStages() {
        stagePager = new SaltStagePager(this);
        rootCol.addView(stagePager, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f));

        // Page 0: 封面模式（完整播控面板内嵌在 Page 0，左滑进图2纯净歌词页无任何跳变）
        coverStage = new LinearLayout(this);
        coverStage.setOrientation(LinearLayout.VERTICAL);
        coverStage.setGravity(Gravity.CENTER_HORIZONTAL);
        coverStage.setClipChildren(false);
        coverStage.setClipToPadding(false);
        coverStage.setPadding(dp(22), dp(2), dp(22), dp(14));

        // 仅在封面页显示设备同步徽章，保持歌词页顶部极简纯净
        devicePillRow = new LinearLayout(this);
        devicePillRow.setGravity(Gravity.CENTER_VERTICAL);
        devicePillRow.setBackground(roundRect(0x1EFFFFFF, 14));
        devicePillRow.setPadding(dp(10), dp(5), dp(12), dp(5));
        deviceDotView = new View(this);
        deviceDotView.setBackground(roundCircle(0x99FFFFFF, 6));
        devicePillRow.addView(deviceDotView, new LinearLayout.LayoutParams(dp(6), dp(6)));
        View dotGap = new View(this);
        devicePillRow.addView(dotGap, new LinearLayout.LayoutParams(dp(6), 1));
        devicePillTv = new TextView(this);
        devicePillTv.setTextColor(0xE8FFFFFF);
        devicePillTv.setTextSize(11.2f);
        devicePillTv.setTypeface(Typeface.create(Typeface.DEFAULT, Typeface.BOLD));
        devicePillTv.setSingleLine(true);
        devicePillTv.setEllipsize(TextUtils.TruncateAt.END);
        devicePillRow.addView(devicePillTv);
        devicePillRow.setOnClickListener(v -> toggleAudioSync());
        devicePillRow.setOnLongClickListener(v -> {
            showDeviceSwitchSheet();
            return true;
        });
        LinearLayout.LayoutParams dpLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        dpLp.bottomMargin = dp(10);
        coverStage.addView(devicePillRow, dpLp);

        int dmW = getResources().getDisplayMetrics().widthPixels;
        int dmH = getResources().getDisplayMetrics().heightPixels;
        int artSize = Math.min(dmW - dp(56), Math.min((int) (dmH * 0.37f), dp(328)));

        coverWrap = new FrameLayout(this);
        coverWrap.setClipChildren(false);
        coverWrap.setClipToPadding(false);
        coverGlowView = new CoverGlowView(this);
        FrameLayout.LayoutParams glowLp = new FrameLayout.LayoutParams(
                artSize + dp(48), artSize + dp(48), Gravity.CENTER);
        coverWrap.addView(coverGlowView, glowLp);

        coverFrame = new FrameLayout(this);
        coverFrame.setBackground(roundRect(0x18FFFFFF, 18));
        coverFrame.setClipToOutline(true);

        coverPlaceholder = new VinylPlaceholderView(this);
        coverFrame.addView(coverPlaceholder, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

        coverIv = new ImageView(this);
        coverIv.setScaleType(ImageView.ScaleType.CENTER_CROP);
        coverIv.setVisibility(View.GONE);
        coverFrame.addView(coverIv, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

        attachCoverGestures(coverFrame);
        coverWrap.addView(coverFrame, new FrameLayout.LayoutParams(artSize, artSize, Gravity.CENTER));

        LinearLayout.LayoutParams covLp = new LinearLayout.LayoutParams(artSize, artSize);
        covLp.topMargin = dp(2);
        covLp.bottomMargin = dp(14);
        coverStage.addView(coverWrap, covLp);

        // 非对称左对齐曲目标题 + 艺术家
        LinearLayout titleRow = new LinearLayout(this);
        titleRow.setGravity(Gravity.CENTER_VERTICAL);
        LinearLayout infoCol = new LinearLayout(this);
        infoCol.setOrientation(LinearLayout.VERTICAL);

        titleTv = new TextView(this);
        titleTv.setTextColor(Color.WHITE);
        titleTv.setTextSize(22f);
        titleTv.setTypeface(Typeface.create(Typeface.DEFAULT, Typeface.BOLD));
        titleTv.setSingleLine(true);
        titleTv.setEllipsize(TextUtils.TruncateAt.MARQUEE);
        titleTv.setSelected(true);
        titleTv.setLetterSpacing(-0.01f);

        artistTv = new TextView(this);
        artistTv.setTextColor(0xC6FFFFFF);
        artistTv.setTextSize(14f);
        artistTv.setSingleLine(true);
        artistTv.setEllipsize(TextUtils.TruncateAt.END);
        LinearLayout.LayoutParams arLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        arLp.topMargin = dp(3);

        infoCol.addView(titleTv);
        infoCol.addView(artistTv, arLp);
        titleRow.addView(infoCol, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        coverStage.addView(titleRow, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        // 2 行歌词预览（点击切至全屏景深歌词页）
        lrcPreviewWrap = new LinearLayout(this);
        lrcPreviewWrap.setOrientation(LinearLayout.VERTICAL);
        lrcPreviewWrap.setPadding(0, dp(10), 0, dp(4));
        lrcPreviewWrap.setOnClickListener(v -> stagePager.animateToPage(1));

        previewLrcMainTv = new TextView(this);
        previewLrcMainTv.setTextColor(0xECFFFFFF);
        previewLrcMainTv.setTextSize(14.5f);
        previewLrcMainTv.setTypeface(Typeface.create(Typeface.DEFAULT, Typeface.BOLD));
        previewLrcMainTv.setSingleLine(true);
        previewLrcMainTv.setEllipsize(TextUtils.TruncateAt.END);

        previewLrcSubTv = new TextView(this);
        previewLrcSubTv.setTextColor(0x96FFFFFF);
        previewLrcSubTv.setTextSize(12.2f);
        previewLrcSubTv.setSingleLine(true);
        previewLrcSubTv.setEllipsize(TextUtils.TruncateAt.END);
        LinearLayout.LayoutParams subLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        subLp.topMargin = dp(2);

        lrcPreviewWrap.addView(previewLrcMainTv);
        lrcPreviewWrap.addView(previewLrcSubTv, subLp);
        coverStage.addView(lrcPreviewWrap, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        // 弹性占位把封面播控区自然贴底
        coverStage.addView(new View(this), new LinearLayout.LayoutParams(1, 0, 1f));
        buildBottomControls(coverStage);

        // Page 1: 纯净沉浸景深歌词页（严格对齐图2：左对齐歌名/歌手 + ~75% 屏高滚动逐字歌词 + 极简底栏与右下角纯白圆钮）
        lyricsStage = new LinearLayout(this);
        lyricsStage.setOrientation(LinearLayout.VERTICAL);

        LinearLayout miniBar = new LinearLayout(this);
        miniBar.setGravity(Gravity.CENTER_VERTICAL);
        miniBar.setPadding(dp(24), dp(6), dp(22), dp(12));

        LinearLayout miniInfoTap = new LinearLayout(this);
        miniInfoTap.setOrientation(LinearLayout.VERTICAL);
        miniInfoTap.setOnClickListener(v -> stagePager.animateToPage(0));

        miniTitleTv = new TextView(this);
        miniTitleTv.setTextColor(Color.WHITE);
        miniTitleTv.setTextSize(22f);
        miniTitleTv.setTypeface(Typeface.create(Typeface.DEFAULT, Typeface.BOLD));
        miniTitleTv.setSingleLine(true);
        miniTitleTv.setEllipsize(TextUtils.TruncateAt.END);

        miniArtistTv = new TextView(this);
        miniArtistTv.setTextColor(0xC8FFFFFF);
        miniArtistTv.setTextSize(13.5f);
        miniArtistTv.setSingleLine(true);
        miniArtistTv.setEllipsize(TextUtils.TruncateAt.END);
        LinearLayout.LayoutParams maLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        maLp.topMargin = dp(2);

        miniInfoTap.addView(miniTitleTv);
        miniInfoTap.addView(miniArtistTv, maLp);
        miniBar.addView(miniInfoTap, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));

        // 右侧小巧无框专辑缩略图作为返回封面页线索
        miniCoverIv = new ImageView(this);
        miniCoverIv.setScaleType(ImageView.ScaleType.CENTER_CROP);
        miniCoverIv.setBackground(roundRect(0x1EFFFFFF, 9));
        miniCoverIv.setClipToOutline(true);
        miniCoverIv.setOnClickListener(v -> stagePager.animateToPage(0));
        LinearLayout.LayoutParams mcLp = new LinearLayout.LayoutParams(dp(34), dp(34));
        mcLp.leftMargin = dp(12);
        miniBar.addView(miniCoverIv, mcLp);

        lyricsStage.addView(miniBar);

        lyricsView = new SaltLyricsView(this);
        lyricsView.setPadding(0, dp(6), 0, 0);
        lyricsView.setAccentColor(accentColor);
        lyricsView.setOnSeekListener(this::performSeek);
        lyricsView.setOnDoubleTapListener(() -> togglePlayPauseWithHud());
        lyricsStage.addView(lyricsView, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f));

        lrcMiniProgress = new MetricProgressView(this, MusicThemeExtractor.withAlpha(curPalette.text, 0.14f));
        LinearLayout.LayoutParams lmpLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, dp(2));
        lmpLp.leftMargin = dp(22);
        lmpLp.rightMargin = dp(22);
        lmpLp.topMargin = dp(4);
        lyricsStage.addView(lrcMiniProgress, lmpLp);

        // 极简悬浮底栏（无边框、无底盒、无白圈遮罩，统一随音乐岛主色着色）
        LinearLayout lyricsBottomBar = new LinearLayout(this);
        lyricsBottomBar.setGravity(Gravity.CENTER_VERTICAL);
        lyricsBottomBar.setPadding(dp(20), dp(8), dp(22), dp(14));

        translateBtnIv = new SaltVectorIconView(this, SaltVectorIconView.KIND_TRANSLATE, accentColor);
        translateBtnIv.setPadding(dp(8), dp(8), dp(8), dp(8));
        translateBtnIv.setVisibility(View.GONE);
        translateBtnIv.setOnClickListener(v -> {
            tapSpring(v);
            boolean next = !lyricsView.isShowTranslation();
            lyricsView.setShowTranslation(next);
            translateBtnIv.setTint(next ? accentColor : 0x99FFFFFF);
        });
        LinearLayout.LayoutParams trLp = new LinearLayout.LayoutParams(dp(40), dp(40));
        trLp.rightMargin = dp(6);
        lyricsBottomBar.addView(translateBtnIv, trLp);

        alignBtnIv = new SaltVectorIconView(this, SaltVectorIconView.KIND_ALIGN_LEFT, 0xC8FFFFFF);
        alignBtnIv.setPadding(dp(9), dp(9), dp(9), dp(9));
        alignBtnIv.setOnClickListener(v -> {
            tapSpring(v);
            boolean next = !lyricsView.isCentered();
            lyricsView.setCentered(next);
            alignBtnIv.setKind(next ? SaltVectorIconView.KIND_ALIGN_CENTER : SaltVectorIconView.KIND_ALIGN_LEFT);
        });
        LinearLayout.LayoutParams alLp = new LinearLayout.LayoutParams(dp(40), dp(40));
        alLp.rightMargin = dp(6);
        lyricsBottomBar.addView(alignBtnIv, alLp);

        lrcSyncBtnIv = new SaltVectorIconView(this, SaltVectorIconView.KIND_AUDIO_SYNC, 0xB8FFFFFF);
        lrcSyncBtnIv.setPadding(dp(9), dp(9), dp(9), dp(9));
        lrcSyncBtnIv.setOnClickListener(v -> {
            tapSpring(v);
            toggleAudioSync();
        });
        LinearLayout.LayoutParams syLp = new LinearLayout.LayoutParams(dp(40), dp(40));
        syLp.rightMargin = dp(6);
        lyricsBottomBar.addView(lrcSyncBtnIv, syLp);

        lrcFxBtnIv = new SaltVectorIconView(this, SaltVectorIconView.KIND_MORE, 0xC0FFFFFF);
        lrcFxBtnIv.setPadding(dp(9), dp(9), dp(9), dp(9));
        lrcFxBtnIv.setOnClickListener(v -> {
            tapSpring(v);
            showQuickFxSheet();
        });
        lyricsBottomBar.addView(lrcFxBtnIv, new LinearLayout.LayoutParams(dp(40), dp(40)));

        lyricsBottomBar.addView(new View(this), new LinearLayout.LayoutParams(0, 1, 1f));

        lrcPlayCircleWrap = new FrameLayout(this);
        lrcPlayBtnIv = new SaltVectorIconView(this, SaltVectorIconView.KIND_PLAY, curPalette.text);
        lrcPlayBtnIv.setPadding(dp(10), dp(10), dp(10), dp(10));
        lrcPlayCircleWrap.addView(lrcPlayBtnIv, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        lrcPlayCircleWrap.setOnClickListener(v -> {
            v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
            tapSpring(v);
            sendMediaCmd("play_pause");
        });
        lyricsBottomBar.addView(lrcPlayCircleWrap, new LinearLayout.LayoutParams(dp(52), dp(52)));

        lyricsStage.addView(lyricsBottomBar, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, dp(72)));

        stagePager.setPages(coverStage, lyricsStage);
    }

    private void buildCenterActionHud() {
        centerHudWrap = new FrameLayout(this);
        centerHudWrap.setBackground(roundCircle(0x99121620, 74));
        centerHudWrap.setAlpha(0f);
        centerHudWrap.setVisibility(View.GONE);
        centerHudIcon = new SaltVectorIconView(this, SaltVectorIconView.KIND_PAUSE, Color.WHITE);
        centerHudIcon.setPadding(dp(20), dp(20), dp(20), dp(20));
        centerHudWrap.addView(centerHudIcon, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        host.addView(centerHudWrap, new FrameLayout.LayoutParams(dp(74), dp(74), Gravity.CENTER));
    }

    private void showCenterActionHud(boolean isNowPlaying) {
        centerHudIcon.setKind(isNowPlaying ? SaltVectorIconView.KIND_PLAY : SaltVectorIconView.KIND_PAUSE);
        centerHudWrap.animate().cancel();
        centerHudWrap.setVisibility(View.VISIBLE);
        centerHudWrap.setScaleX(0.75f);
        centerHudWrap.setScaleY(0.75f);
        centerHudWrap.setAlpha(0f);
        centerHudWrap.animate()
                .scaleX(1.0f).scaleY(1.0f).alpha(1f)
                .setDuration(140L)
                .setInterpolator(new OvershootInterpolator(1.2f))
                .withEndAction(() -> centerHudWrap.animate()
                        .scaleX(1.18f).scaleY(1.18f).alpha(0f)
                        .setStartDelay(220L)
                        .setDuration(260L)
                        .withEndAction(() -> centerHudWrap.setVisibility(View.GONE))
                        .start())
                .start();
    }

    private void togglePlayPauseWithHud() {
        boolean nextPlay = !playing;
        showCenterActionHud(nextPlay);
        sendMediaCmd("play_pause");
    }

    private void attachCoverGestures(View target) {
        final float touchSlop = ViewConfiguration.get(this).getScaledTouchSlop();
        final Runnable singleTapRunnable = () -> stagePager.animateToPage(1);
        final Runnable longPressRunnable = () -> {
            target.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS);
            showQuickFxSheet();
        };
        target.setOnTouchListener(new View.OnTouchListener() {
            float downX = 0f, downY = 0f;
            boolean swiping = false;
            boolean longPressed = false;
            long lastTapUpMs = 0L;

            @Override
            public boolean onTouch(View v, MotionEvent ev) {
                switch (ev.getActionMasked()) {
                    case MotionEvent.ACTION_DOWN:
                        downX = ev.getRawX();
                        downY = ev.getRawY();
                        swiping = false;
                        longPressed = false;
                        main.postDelayed(longPressRunnable, 500L);
                        return true;
                    case MotionEvent.ACTION_MOVE: {
                        float dx = ev.getRawX() - downX;
                        float dy = ev.getRawY() - downY;
                        if (Math.hypot(dx, dy) > touchSlop) {
                            main.removeCallbacks(longPressRunnable);
                        }
                        if (!swiping && Math.abs(dx) > touchSlop && Math.abs(dx) > Math.abs(dy) * 1.15f) {
                            swiping = true;
                            if (v.getParent() != null) v.getParent().requestDisallowInterceptTouchEvent(true);
                        }
                        if (swiping) {
                            float w = Math.max(1f, getResources().getDisplayMetrics().widthPixels);
                            v.setTranslationX(dx * 0.65f);
                            v.setRotation(Math.max(-5f, Math.min(5f, dx * 0.015f)));
                            v.setAlpha(Math.max(0.55f, 1f - Math.min(0.45f, Math.abs(dx) / w)));
                        }
                        return true;
                    }
                    case MotionEvent.ACTION_UP:
                    case MotionEvent.ACTION_CANCEL: {
                        main.removeCallbacks(longPressRunnable);
                        if (v.getParent() != null) v.getParent().requestDisallowInterceptTouchEvent(false);
                        float dx = ev.getRawX() - downX;
                        float dy = ev.getRawY() - downY;
                        if (swiping) {
                            float thresh = dp(68);
                            if (ev.getActionMasked() == MotionEvent.ACTION_UP && Math.abs(dx) > thresh) {
                                final boolean next = dx < 0;
                                v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
                                float dir = next ? -1f : 1f;
                                v.animate().translationX(dir * dp(88)).alpha(0.35f).setDuration(110L)
                                        .withEndAction(() -> {
                                            sendMediaCmd(next ? "next" : "prev");
                                            v.setTranslationX(-dir * dp(56));
                                            v.setRotation(0f);
                                            v.animate().translationX(0f).alpha(1f).setDuration(240L)
                                                    .setInterpolator(new OvershootInterpolator(0.9f)).start();
                                        }).start();
                            } else {
                                v.animate().translationX(0f).rotation(0f).alpha(1f).setDuration(240L)
                                        .setInterpolator(new OvershootInterpolator(1.0f)).start();
                            }
                        } else if (!longPressed && ev.getActionMasked() == MotionEvent.ACTION_UP
                                && Math.abs(dx) < touchSlop && Math.abs(dy) < touchSlop) {
                            long now = SystemClock.elapsedRealtime();
                            if (now - lastTapUpMs < 230L) {
                                main.removeCallbacks(singleTapRunnable);
                                lastTapUpMs = 0L;
                                v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
                                togglePlayPauseWithHud();
                            } else {
                                lastTapUpMs = now;
                                main.postDelayed(singleTapRunnable, 210L);
                            }
                        }
                        return true;
                    }
                    default:
                        return false;
                }
            }
        });
    }

    private void attachSwipeDownDismiss(View view, final boolean handleTopAlways) {
        final float touchSlop = ViewConfiguration.get(this).getScaledTouchSlop();
        view.setOnTouchListener(new View.OnTouchListener() {
            float downY = 0f, downX = 0f;
            boolean dragging = false;
            VelocityTracker vt;

            @Override
            public boolean onTouch(View v, MotionEvent ev) {
                switch (ev.getActionMasked()) {
                    case MotionEvent.ACTION_DOWN:
                        downY = ev.getRawY();
                        downX = ev.getRawX();
                        dragging = false;
                        if (vt == null) vt = VelocityTracker.obtain();
                        vt.clear();
                        vt.addMovement(ev);
                        return handleTopAlways;
                    case MotionEvent.ACTION_MOVE: {
                        if (vt != null) vt.addMovement(ev);
                        float dy = ev.getRawY() - downY;
                        float dx = ev.getRawX() - downX;
                        if (!dragging && dy > touchSlop && dy > Math.abs(dx) * 1.2f) {
                            dragging = true;
                        }
                        if (dragging && dy >= 0f) {
                            applyDismissDrag(dy);
                        }
                        return dragging || handleTopAlways;
                    }
                    case MotionEvent.ACTION_UP:
                    case MotionEvent.ACTION_CANCEL: {
                        float dy = ev.getRawY() - downY;
                        float vy = 0f;
                        if (vt != null) {
                            vt.addMovement(ev);
                            vt.computeCurrentVelocity(1000);
                            vy = vt.getYVelocity();
                            vt.recycle();
                            vt = null;
                        }
                        if (dragging) {
                            finishDismissDrag(dy, vy);
                            return true;
                        }
                        return handleTopAlways;
                    }
                    default:
                        return false;
                }
            }
        });
    }

    private void applyDismissDrag(float dy) {
        float h = Math.max(1f, getResources().getDisplayMetrics().heightPixels);
        float clamped = Math.max(0f, dy);
        rootCol.setTranslationY(clamped * 0.82f);
        float sc = 1f - Math.min(0.06f, clamped / (h * 4f));
        rootCol.setScaleX(sc);
        rootCol.setScaleY(sc);
        flowBg.setAlpha(Math.max(0.28f, 1f - clamped / (h * 0.9f)));
    }

    private void finishDismissDrag(float dy, float velY) {
        float h = getResources().getDisplayMetrics().heightPixels;
        if (dy > dp(100) || velY > 1200f) {
            rootCol.animate().translationY(h).alpha(0.3f).setDuration(190L)
                    .setInterpolator(new DecelerateInterpolator())
                    .withEndAction(() -> {
                        finish();
                        overridePendingTransition(0, android.R.anim.fade_out);
                    }).start();
        } else {
            rootCol.animate().translationY(0f).scaleX(1f).scaleY(1f).setDuration(240L)
                    .setInterpolator(new OvershootInterpolator(0.75f)).start();
            flowBg.animate().alpha(1f).setDuration(220L).start();
        }
    }

    private void buildBottomControls(LinearLayout parentStage) {
        LinearLayout bot = new LinearLayout(this);
        bot.setOrientation(LinearLayout.VERTICAL);
        bot.setPadding(0, dp(2), 0, dp(4));

        // 上滑底部区域打开音质面板
        final float touchSlop = ViewConfiguration.get(this).getScaledTouchSlop();
        bot.setOnTouchListener(new View.OnTouchListener() {
            float downY = 0f, downX = 0f;
            boolean opened = false;
            @Override
            public boolean onTouch(View v, MotionEvent ev) {
                if (ev.getActionMasked() == MotionEvent.ACTION_DOWN) {
                    downY = ev.getRawY();
                    downX = ev.getRawX();
                    opened = false;
                } else if (ev.getActionMasked() == MotionEvent.ACTION_MOVE && !opened) {
                    float dy = ev.getRawY() - downY;
                    float dx = ev.getRawX() - downX;
                    if (dy < -Math.max(dp(44), touchSlop * 2f) && Math.abs(dy) > Math.abs(dx) * 1.4f) {
                        opened = true;
                        v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
                        showQuickFxSheet();
                        return true;
                    }
                }
                return false;
            }
        });

        // 浮动拖动时间气泡 + 无球胶囊进度条
        progressHost = new FrameLayout(this);
        scrubPreviewTv = new TextView(this);
        scrubPreviewTv.setTextColor(Color.WHITE);
        scrubPreviewTv.setTextSize(11.5f);
        scrubPreviewTv.setTypeface(Typeface.create(Typeface.DEFAULT, Typeface.BOLD));
        scrubPreviewTv.setFontFeatureSettings("tnum");
        scrubPreviewTv.setBackground(roundRect(0xCC161C28, 10));
        scrubPreviewTv.setPadding(dp(9), dp(3), dp(9), dp(3));
        scrubPreviewTv.setAlpha(0f);
        scrubPreviewTv.setVisibility(View.INVISIBLE);
        FrameLayout.LayoutParams bubLp = new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.TOP | Gravity.START);
        progressHost.addView(scrubPreviewTv, bubLp);

        progressBar = new MusicIslandWaveProgressView(this);
        progressBar.setShowTimeLabels(false);
        progressBar.setPaletteColors(
                curPalette.accent,
                MusicThemeExtractor.withAlpha(curPalette.text, 0.24f),
                MusicThemeExtractor.withAlpha(curPalette.text, 0.72f));
        progressBar.setOnScrubListener(new MusicIslandWaveProgressView.OnScrubListener() {
            @Override
            public void onScrubStart() {
                userSeeking = true;
                scrubPreviewTv.setVisibility(View.VISIBLE);
                scrubPreviewTv.animate().alpha(1f).setDuration(120L).start();
            }
            @Override
            public void onScrubChanged(long progress, float ratio) {
                String txt = formatTime(progress);
                elapsedTv.setText(txt);
                updateDurationText(progress);
                scrubPreviewTv.setText(txt);
                int hostW = progressHost.getWidth();
                int bubW = scrubPreviewTv.getWidth();
                if (hostW > 0) {
                    float tx = ratio * hostW - bubW * 0.5f;
                    tx = Math.max(0f, Math.min(Math.max(0f, hostW - bubW), tx));
                    scrubPreviewTv.setTranslationX(tx);
                }
            }
            @Override
            public void onScrubEnd(long progress, boolean commit) {
                userSeeking = false;
                scrubPreviewTv.animate().alpha(0f).setDuration(160L)
                        .withEndAction(() -> scrubPreviewTv.setVisibility(View.INVISIBLE)).start();
                if (commit) performSeek(progress);
            }
        });
        FrameLayout.LayoutParams pbLp = new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, dp(26), Gravity.BOTTOM);
        progressHost.addView(progressBar, pbLp);
        bot.addView(progressHost, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, dp(48)));

        // 时间 + 居中发烧规格徽章（点击右侧总时长切换剩余时间）
        LinearLayout timeRow = new LinearLayout(this);
        timeRow.setGravity(Gravity.CENTER_VERTICAL);
        timeRow.setPadding(0, dp(1), 0, 0);

        elapsedTv = new TextView(this);
        elapsedTv.setTextColor(0xA6FFFFFF);
        elapsedTv.setTextSize(11f);
        elapsedTv.setFontFeatureSettings("tnum");
        elapsedTv.setMinWidth(dp(42));
        elapsedTv.setText("0:00");

        specPillTv = new TextView(this);
        specPillTv.setTextColor(0xD8FFFFFF);
        specPillTv.setTextSize(10.2f);
        specPillTv.setTypeface(Typeface.create(Typeface.DEFAULT, Typeface.BOLD));
        specPillTv.setBackground(roundRect(0x1EFFFFFF, 8));
        specPillTv.setPadding(dp(9), dp(3), dp(9), dp(3));
        specPillTv.setSingleLine(true);
        specPillTv.setEllipsize(TextUtils.TruncateAt.END);
        specPillTv.setOnClickListener(v -> showQuickFxSheet());

        durationTv = new TextView(this);
        durationTv.setTextColor(0xA6FFFFFF);
        durationTv.setTextSize(11f);
        durationTv.setFontFeatureSettings("tnum");
        durationTv.setMinWidth(dp(42));
        durationTv.setGravity(Gravity.END);
        durationTv.setText("0:00");
        durationTv.setOnClickListener(v -> {
            showRemainingTime = !showRemainingTime;
            v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
            updateDurationText(estimatePosMs());
        });

        FrameLayout specWrap = new FrameLayout(this);
        specWrap.addView(specPillTv, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.CENTER));
        LinearLayout.LayoutParams specWrapLp = new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        specWrapLp.leftMargin = dp(8);
        specWrapLp.rightMargin = dp(8);

        timeRow.addView(elapsedTv, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        timeRow.addView(specWrap, specWrapLp);
        timeRow.addView(durationTv, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        bot.addView(timeRow);

        // 5 键全矢量播控行
        LinearLayout ctrlRow = new LinearLayout(this);
        ctrlRow.setGravity(Gravity.CENTER_VERTICAL);
        ctrlRow.setPadding(0, dp(16), 0, dp(16));

        syncBtnIv = new SaltVectorIconView(this, SaltVectorIconView.KIND_AUDIO_SYNC, 0xB8FFFFFF);
        syncBtnIv.setPadding(dp(11), dp(11), dp(11), dp(11));
        syncBtnIv.setOnClickListener(v -> {
            tapSpring(v);
            toggleAudioSync();
        });

        prevBtnIv = new SaltVectorIconView(this, SaltVectorIconView.KIND_PREV, 0xF0FFFFFF);
        prevBtnIv.setPadding(dp(12), dp(12), dp(12), dp(12));
        prevBtnIv.setOnClickListener(v -> {
            tapSpring(v);
            sendMediaCmd("prev");
        });

        playCircleWrap = new FrameLayout(this);
        playBtnIv = new SaltVectorIconView(this, SaltVectorIconView.KIND_PLAY, Color.WHITE);
        playBtnIv.setPadding(dp(10), dp(10), dp(10), dp(10));
        playCircleWrap.addView(playBtnIv, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        playCircleWrap.setOnClickListener(v -> {
            v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
            tapSpring(v);
            sendMediaCmd("play_pause");
        });

        nextBtnIv = new SaltVectorIconView(this, SaltVectorIconView.KIND_NEXT, 0xF0FFFFFF);
        nextBtnIv.setPadding(dp(12), dp(12), dp(12), dp(12));
        nextBtnIv.setOnClickListener(v -> {
            tapSpring(v);
            sendMediaCmd("next");
        });

        lrcBtnIv = new SaltVectorIconView(this, SaltVectorIconView.KIND_LYRICS, 0xB8FFFFFF);
        lrcBtnIv.setPadding(dp(11), dp(11), dp(11), dp(11));
        lrcBtnIv.setOnClickListener(v -> {
            tapSpring(v);
            stagePager.animateToPage(lyricsMode ? 0 : 1);
        });

        ctrlRow.addView(syncBtnIv, new LinearLayout.LayoutParams(0, dp(46), 1f));
        ctrlRow.addView(prevBtnIv, new LinearLayout.LayoutParams(0, dp(52), 1f));
        LinearLayout.LayoutParams ppLp = new LinearLayout.LayoutParams(dp(62), dp(62));
        ppLp.leftMargin = dp(10);
        ppLp.rightMargin = dp(10);
        ctrlRow.addView(playCircleWrap, ppLp);
        ctrlRow.addView(nextBtnIv, new LinearLayout.LayoutParams(0, dp(52), 1f));
        ctrlRow.addView(lrcBtnIv, new LinearLayout.LayoutParams(0, dp(46), 1f));
        bot.addView(ctrlRow);

        // 底部极简半透明纤细音量条（无厚重色块突兀感，点击左侧图标一键静音/恢复）
        volBar = new RelativeCapsuleSliderView(this);
        volBar.setSubtleStyle(true);
        volBar.configureColors(
                curPalette.accent,
                MusicThemeExtractor.withAlpha(curPalette.text, 0.12f),
                Color.TRANSPARENT,
                MusicThemeExtractor.withAlpha(curPalette.text, 0.90f),
                curPalette.muted);
        volBar.setMaxValue(AudioSyncService.getLiveState().active ? 150 : 100);
        volBar.setTitle("");
        volBar.setIconResource(R.drawable.ic_volume, MusicThemeExtractor.withAlpha(curPalette.text, 0.88f));
        volBar.setOnIconClickListener(this::toggleMute);
        volBar.setOnSlideListener(new RelativeCapsuleSliderView.OnSlideListener() {
            @Override
            public void onChange(int val, boolean fromUser) {
                if (!fromUser) return;
                if (val > 0 && localMuted) {
                    localMuted = false;
                    volBar.setMuted(false);
                    volBar.setIconResource(R.drawable.ic_volume, MusicThemeExtractor.withAlpha(curPalette.text, 0.88f));
                } else if (val == 0 && !localMuted) {
                    localMuted = true;
                    volBar.setMuted(true);
                    volBar.setIconResource(R.drawable.ic_mute, 0xFFF87171);
                }
                if (AudioSyncService.getLiveState().active) {
                    prefs.setDeviceAudioVolume("local", val);
                    prefs.setDeviceAudioMuted("local", localMuted);
                    AudioSyncService.setGainLive(MusicPlayerActivity.this, val, localMuted);
                } else {
                    cachedPcVol = val;
                }
            }

            @Override
            public void onCommit(int val) {
                if (!AudioSyncService.getLiveState().active) {
                    cachedPcVol = val;
                    AuraClient.Endpoint ep = activeEp();
                    if (ep != null && ep.hasConnection()) {
                        new Thread(() -> AuraClient.postVolume(prefs, val), "aura-mp-vol").start();
                    }
                }
            }
        });
        bot.addView(volBar, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, dp(32)));
        parentStage.addView(bot, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
    }

    private void toggleMute() {
        if (AudioSyncService.getLiveState().active) {
            boolean nextMute = !prefs.isDeviceAudioMuted("local");
            prefs.setDeviceAudioMuted("local", nextMute);
            AudioSyncService.setGainLive(this, prefs.getDeviceAudioVolume("local"), nextMute);
            localMuted = nextMute;
        } else {
            if (!localMuted) {
                preMuteVol = Math.max(10, cachedPcVol);
                localMuted = true;
                cachedPcVol = 0;
            } else {
                localMuted = false;
                cachedPcVol = preMuteVol;
            }
            final int sendV = cachedPcVol;
            AuraClient.Endpoint ep = activeEp();
            if (ep != null && ep.hasConnection()) {
                new Thread(() -> AuraClient.postVolume(prefs, sendV), "aura-mp-mute").start();
            }
        }
        refreshVolumeBar();
    }

    private void tapSpring(View v) {
        v.animate().scaleX(0.86f).scaleY(0.86f).setDuration(75L)
                .withEndAction(() -> v.animate().scaleX(1f).scaleY(1f).setDuration(170L)
                        .setInterpolator(new OvershootInterpolator(1.6f)).start()).start();
    }

    private void applyPageOffset(float off) {
        pageOffset = Math.max(0f, Math.min(1f, off));
        int w = stagePager.getWidth();
        if (w <= 0) w = getResources().getDisplayMetrics().widthPixels;
        coverStage.setTranslationX(-pageOffset * w * 0.45f);
        coverStage.setAlpha(1f - pageOffset * 0.85f);
        float csc = 1f - pageOffset * 0.06f;
        coverStage.setScaleX(csc);
        coverStage.setScaleY(csc);

        lyricsStage.setTranslationX((1f - pageOffset) * w * 0.55f);
        lyricsStage.setAlpha(pageOffset);

        coverStage.setVisibility(pageOffset >= 0.995f ? View.INVISIBLE : View.VISIBLE);
        lyricsStage.setVisibility(pageOffset <= 0.005f ? View.INVISIBLE : View.VISIBLE);
        if (pageDotsView != null) pageDotsView.setOffset(pageOffset);

        boolean nowLyrics = pageOffset >= 0.5f;
        if (nowLyrics != lyricsMode) {
            lyricsMode = nowLyrics;
            lrcBtnIv.setTint(nowLyrics ? accentColor : MusicThemeExtractor.withAlpha(curPalette.text, 0.72f));
            lrcBtnIv.setBackground(nowLyrics ? roundRect(MusicThemeExtractor.withAlpha(accentColor, 0.20f), 14) : null);
        }
    }

    private static final class PageDotsView extends View {
        private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final RectF rf = new RectF();
        private final float d;
        private float off = 0f;
        private int dotRgb = Color.WHITE;

        PageDotsView(Context ctx) {
            super(ctx);
            d = ctx.getResources().getDisplayMetrics().density;
        }

        void setOffset(float offset) {
            this.off = Math.max(0f, Math.min(1f, offset));
            invalidate();
        }

        void setDotColor(int color) {
            if (this.dotRgb != color) {
                this.dotRgb = color;
                invalidate();
            }
        }

        @Override
        protected void onMeasure(int widthMeasureSpec, int heightMeasureSpec) {
            setMeasuredDimension(Math.round(52f * d), Math.round(24f * d));
        }

        @Override
        protected void onDraw(Canvas canvas) {
            float cy = getHeight() * 0.5f;
            float r = 3.0f * d;
            float w0 = (16f - 10f * off) * d;
            float w1 = (6f + 10f * off) * d;
            float gap = 6f * d;
            float totalW = w0 + gap + w1;
            float x0 = (getWidth() - totalW) * 0.5f;
            int rr = Color.red(dotRgb), gg = Color.green(dotRgb), bb = Color.blue(dotRgb);
            paint.setColor(Color.argb(Math.round(105 + 140 * (1f - off)), rr, gg, bb));
            rf.set(x0, cy - r, x0 + w0, cy + r);
            canvas.drawRoundRect(rf, r, r, paint);
            paint.setColor(Color.argb(Math.round(105 + 140 * off), rr, gg, bb));
            rf.set(x0 + w0 + gap, cy - r, x0 + w0 + gap + w1, cy + r);
            canvas.drawRoundRect(rf, r, r, paint);
        }
    }

    private void updateDurationText(long estMs) {
        if (showRemainingTime && durationMs > 0L) {
            long rem = Math.max(0L, durationMs - estMs);
            durationTv.setText("-" + formatTime(rem));
        } else {
            durationTv.setText(formatTime(durationMs));
        }
    }

    private void applyMediaJson(JSONObject np) {
        if (np == null) return;
        String t = np.optString("title", "").trim();
        String a = np.optString("artist", "").trim();
        String al = np.optString("album", "").trim();
        String lLine = np.optString("lyric_line", "").trim();
        String lSub = np.optString("lyric_sub", "").trim();
        String covHash = np.optString("cover_hash", "").trim();
        String lHash = np.optString("lyric_hash", "").trim();
        boolean isPlaying = np.optBoolean("playing", false);
        long dur = Math.max(np.optLong("duration_ms", 0L), Math.round(np.optDouble("duration_secs", 0.0) * 1000.0));
        long pMs = np.optLong("position_ms", -1L);
        long pSecMs = Math.round(np.optDouble("position_secs", 0.0) * 1000.0);
        long pos = (pMs > 0L) ? pMs : Math.max(0L, pSecMs);

        String tk = t + "|" + a;
        curTitleStr = t;
        curArtistStr = a;
        boolean trackChanged = !tk.equals(lastTrackKey);
        if (trackChanged) {
            lastTrackKey = tk;
            lastCoverHash = "";
            lastLyricHash = "";
            lastLyricAttemptMs = 0L;
            lyricRetryCount = 0;
            onlineFallbackTriedTrackKey = "";
            lyricsView.setLyricsData("", "", "");
            translateBtnIv.setVisibility(View.GONE);
            if (t.isEmpty()) {
                currentCoverBmp = null;
                coverIv.setVisibility(View.GONE);
                coverPlaceholder.setVisibility(View.VISIBLE);
                miniCoverIv.setImageDrawable(null);
                applyPaletteColors(MusicThemeExtractor.defaultPalette());
            }
        }

        AuraClient.Endpoint ep = activeEp();
        String epName = (ep != null && !ep.name.isEmpty()) ? ep.name : "灵屿电脑";
        titleTv.setText(t.isEmpty() ? "未在播放" : t);
        miniTitleTv.setText(t.isEmpty() ? "未在播放" : t);
        String sub = t.isEmpty() ? epName : (al.isEmpty() ? (a.isEmpty() ? epName : a) : (a + " · " + al));
        artistTv.setText(sub);
        miniArtistTv.setText(sub);

        if (lLine.isEmpty() && lSub.isEmpty()) {
            String curParsed = lyricsView.hasParsedLyrics() ? lyricsView.getCurrentLineText() : "";
            String curParsedSub = lyricsView.hasParsedLyrics() ? lyricsView.getCurrentSubText() : "";
            if (curParsed != null && !curParsed.isEmpty()) {
                previewLrcMainTv.setText(curParsed);
                previewLrcMainTv.setTextColor(curPalette.text);
                previewLrcSubTv.setText(curParsedSub == null ? "" : curParsedSub);
                previewLrcSubTv.setTextColor(curPalette.muted);
                previewLrcSubTv.setVisibility((curParsedSub == null || curParsedSub.isEmpty()) ? View.GONE : View.VISIBLE);
                lrcPreviewWrap.setVisibility(View.VISIBLE);
            } else {
                previewLrcMainTv.setText(t.isEmpty() ? "" : "轻点封面或左滑展开歌词");
                previewLrcMainTv.setTextColor(MusicThemeExtractor.withAlpha(curPalette.muted, 0.72f));
                previewLrcSubTv.setText("");
                previewLrcSubTv.setVisibility(View.GONE);
                lrcPreviewWrap.setVisibility(t.isEmpty() ? View.INVISIBLE : View.VISIBLE);
            }
        } else {
            previewLrcMainTv.setText(lLine);
            previewLrcMainTv.setTextColor(curPalette.text);
            previewLrcSubTv.setText(lSub);
            previewLrcSubTv.setTextColor(curPalette.muted);
            previewLrcSubTv.setVisibility(lSub.isEmpty() ? View.GONE : View.VISIBLE);
            lrcPreviewWrap.setVisibility(View.VISIBLE);
        }
        lyricsView.setFallbackLine(lLine);

        boolean stateChanged = (isPlaying != playing);
        playing = isPlaying;
        playBtnIv.setKind(playing ? SaltVectorIconView.KIND_PAUSE : SaltVectorIconView.KIND_PLAY);
        if (lrcPlayBtnIv != null) {
            lrcPlayBtnIv.setKind(playing ? SaltVectorIconView.KIND_PAUSE : SaltVectorIconView.KIND_PLAY);
        }
        lyricsView.setPlaying(playing);
        progressBar.setPlaying(playing);
        flowBg.setFlowing(playing);
        if (coverGlowView != null) coverGlowView.setPlaying(playing);
        applyCoverSaturation(playing);
        if (stateChanged || trackChanged || coverFrame.getScaleX() == 0f) {
            float sc = playing ? 1.0f : 0.88f;
            coverFrame.animate().scaleX(sc).scaleY(sc).setDuration(380L)
                    .setInterpolator(new OvershootInterpolator(playing ? 0.9f : 0.45f)).start();
        }

        if (dur > 0L) durationMs = dur;
        else if (trackChanged) durationMs = 0L;

        // 去抖动锚点：播放中且偏差 < 1400ms 时维持本机单调平滑计时，防止倒退跳帧
        long curEst = estimatePosMs();
        boolean keepSmooth = !trackChanged && !stateChanged && playing && posAnchorElapsed > 0L
                && Math.abs(pos - curEst) < 1400L;
        if (!keepSmooth) {
            posAnchorMs = Math.max(0L, pos);
            posAnchorElapsed = SystemClock.elapsedRealtime();
        }

        // 广播中本地无损封面秒开，并持续监听远程高清 |hd 升级
        if (!t.isEmpty() && currentCoverBmp == null && AudioShareCaptureService.getLiveState().active) {
            Bitmap localBmp = AuraNotificationListener.sLastLocalCoverBmp;
            if (localBmp != null && !localBmp.isRecycled()) {
                applyLoadedCover(localBmp);
            }
        }

        if (!t.isEmpty() && (!covHash.equals(lastCoverHash) || currentCoverBmp == null)) {
            final String reqHash = covHash;
            final String reqKey = tk;
            final AuraClient.Endpoint covEp = ep;
            if (!reqHash.isEmpty()) lastCoverHash = reqHash;
            new Thread(() -> {
                try {
                    if (covEp == null || !covEp.hasConnection()) return;
                    Bitmap raw = AuraClient.fetchMediaCover(prefs, covEp);
                    if (raw != null && reqKey.equals(lastTrackKey)) {
                        runOnUiThread(() -> applyLoadedCover(raw));
                    }
                } catch (Throwable ignored) {}
            }, "aura-mp-cov").start();
        }

        long nowAttempt = SystemClock.elapsedRealtime();
        boolean hashChanged = !lHash.isEmpty() && !lHash.equals(lastLyricHash);
        boolean retryDue = !t.isEmpty() && !lyricsView.hasParsedLyrics()
                && lyricRetryCount < 4
                && (nowAttempt - lastLyricAttemptMs >= 2500L);
        if (hashChanged || retryDue) {
            final String reqHash = lHash;
            final String reqKey = tk;
            final String reqTitle = curTitleStr;
            final String reqArtist = curArtistStr;
            final long reqDur = durationMs;
            final AuraClient.Endpoint lrcEp = ep;
            lastLyricAttemptMs = nowAttempt;
            lyricRetryCount++;
            new Thread(() -> {
                try {
                    String lBody = "", rawBody = "", trBody = "";
                    boolean gotPcSynced = false;
                    if (lrcEp != null && lrcEp.hasConnection()) {
                        JSONObject lrc = AuraClient.fetchMediaLyrics(prefs, lrcEp);
                        if (lrc != null && !lrc.optBoolean("noLyric", false)) {
                            lBody = lrc.optString("lyric", "");
                            rawBody = lrc.optString("rawLyric", "");
                            trBody = lrc.optString("translationLyric", "");
                            gotPcSynced = (rawBody.contains("<") && rawBody.contains(">"))
                                    || (lBody.contains("[") && lBody.contains("]"));
                        }
                    }
                    if (!gotPcSynced && !reqTitle.isEmpty() && !reqKey.equals(onlineFallbackTriedTrackKey)) {
                        onlineFallbackTriedTrackKey = reqKey;
                        OnlineLyricsClient.Result fb = OnlineLyricsClient.fetch(reqTitle, reqArtist, reqDur);
                        if (fb != null && fb.hasSyncedContent()) {
                            lBody = fb.lrc;
                            rawBody = fb.enhancedRaw;
                            trBody = fb.translationLrc;
                        }
                    }
                    final String fl = lBody, fr = rawBody, ft = trBody;
                    final boolean fPcOk = gotPcSynced;
                    if ((fr.contains("<") && fr.contains(">")) || (fl.contains("[") && fl.contains("]"))) {
                        if (reqKey.equals(lastTrackKey)) {
                            runOnUiThread(() -> {
                                if (!reqKey.equals(lastTrackKey)) return;
                                lyricsView.setLyricsData(fl, fr, ft);
                                if (lyricsView.hasParsedLyrics()) {
                                    if (fPcOk && !reqHash.isEmpty()) {
                                        lastLyricHash = reqHash;
                                    }
                                    boolean hasTr = lyricsView.hasTranslations();
                                    translateBtnIv.setVisibility(hasTr ? View.VISIBLE : View.GONE);
                                    if (hasTr) {
                                        boolean on = lyricsView.isShowTranslation();
                                        translateBtnIv.setTint(on ? accentColor : 0x99FFFFFF);
                                    }
                                }
                            });
                        }
                    }
                } catch (Throwable ignored) {}
            }, "aura-mp-lrc").start();
        }
    }

    private void applyCoverSaturation(boolean isPlaying) {
        if (coverIv == null) return;
        ColorMatrix cm = new ColorMatrix();
        cm.setSaturation(isPlaying ? 1.0f : 0.65f);
        coverIv.setColorFilter(new ColorMatrixColorFilter(cm));
    }

    private void applyPaletteColors(MusicThemeExtractor.Palette pal) {
        curPalette = pal != null ? pal : MusicThemeExtractor.defaultPalette();
        accentColor = curPalette.accent;
        int ink = curPalette.text;
        int muted = curPalette.muted;
        int softInk = MusicThemeExtractor.withAlpha(ink, 0.72f);
        int pillBg = MusicThemeExtractor.withAlpha(ink, 0.13f);
        int activeChipBg = MusicThemeExtractor.withAlpha(accentColor, 0.20f);

        if (topHandleView != null) {
            topHandleView.setBackground(roundRect(MusicThemeExtractor.withAlpha(ink, 0.30f), 2));
        }
        if (closeIv != null) closeIv.setTint(MusicThemeExtractor.withAlpha(ink, 0.88f));
        if (moreIv != null) moreIv.setTint(MusicThemeExtractor.withAlpha(ink, 0.88f));
        if (pageDotsView != null) pageDotsView.setDotColor(ink);
        if (devicePillRow != null) devicePillRow.setBackground(roundRect(pillBg, 14));
        if (devicePillTv != null) devicePillTv.setTextColor(ink);
        if (coverFrame != null) coverFrame.setBackground(roundRect(MusicThemeExtractor.withAlpha(ink, 0.10f), 18));
        if (coverGlowView != null) coverGlowView.setColor(accentColor);
        if (titleTv != null) titleTv.setTextColor(ink);
        if (artistTv != null) artistTv.setTextColor(muted);
        if (miniTitleTv != null) miniTitleTv.setTextColor(ink);
        if (miniArtistTv != null) miniArtistTv.setTextColor(muted);
        if (miniCoverIv != null) miniCoverIv.setBackground(roundRect(pillBg, 9));
        if (previewLrcMainTv != null) {
            String ptxt = previewLrcMainTv.getText() == null ? "" : previewLrcMainTv.getText().toString();
            previewLrcMainTv.setTextColor(ptxt.startsWith("轻点封面") ? MusicThemeExtractor.withAlpha(muted, 0.72f) : ink);
        }
        if (previewLrcSubTv != null) previewLrcSubTv.setTextColor(muted);
        if (progressBar != null) {
            progressBar.setPaletteColors(accentColor, MusicThemeExtractor.withAlpha(ink, 0.24f), softInk);
        }
        if (scrubPreviewTv != null) {
            scrubPreviewTv.setTextColor(ink);
            scrubPreviewTv.setBackground(roundRect(MusicThemeExtractor.withAlpha(curPalette.background, 0.88f), 10));
        }
        if (elapsedTv != null) elapsedTv.setTextColor(muted);
        if (durationTv != null) durationTv.setTextColor(muted);
        if (specPillTv != null) {
            specPillTv.setTextColor(MusicThemeExtractor.withAlpha(ink, 0.88f));
            specPillTv.setBackground(roundRect(pillBg, 8));
        }
        if (prevBtnIv != null) prevBtnIv.setTint(ink);
        if (playBtnIv != null) playBtnIv.setTint(ink);
        if (nextBtnIv != null) nextBtnIv.setTint(ink);
        if (lrcBtnIv != null) {
            lrcBtnIv.setTint(lyricsMode ? accentColor : softInk);
            lrcBtnIv.setBackground(lyricsMode ? roundRect(activeChipBg, 14) : null);
        }
        if (alignBtnIv != null) alignBtnIv.setTint(MusicThemeExtractor.withAlpha(ink, 0.82f));
        if (lrcFxBtnIv != null) lrcFxBtnIv.setTint(MusicThemeExtractor.withAlpha(ink, 0.80f));
        if (lrcPlayBtnIv != null) lrcPlayBtnIv.setTint(ink);
        if (lyricsView != null) {
            lyricsView.setAccentColor(accentColor);
            if (translateBtnIv != null && lyricsView.hasTranslations()) {
                translateBtnIv.setTint(lyricsView.isShowTranslation() ? accentColor : MusicThemeExtractor.withAlpha(ink, 0.58f));
            }
        }
        if (lrcMiniProgress != null) {
            lrcMiniProgress.setTrackColor(MusicThemeExtractor.withAlpha(ink, 0.14f));
        }
        if (centerHudWrap != null) {
            centerHudWrap.setBackground(roundCircle(MusicThemeExtractor.withAlpha(curPalette.background, 0.78f), 74));
        }
        if (centerHudIcon != null) centerHudIcon.setTint(ink);
        if (volBar != null) {
            volBar.configureColors(
                    accentColor,
                    MusicThemeExtractor.withAlpha(ink, 0.12f),
                    Color.TRANSPARENT,
                    MusicThemeExtractor.withAlpha(ink, 0.90f),
                    muted);
        }
        if (devicePillTv != null) refreshDevicePill();
        if (volBar != null) refreshVolumeBar();
    }

    private void applyLoadedCover(Bitmap raw) {
        currentCoverBmp = raw;
        coverIv.setImageBitmap(raw);
        coverIv.setVisibility(View.VISIBLE);
        applyCoverSaturation(playing);
        coverPlaceholder.setVisibility(View.GONE);
        miniCoverIv.setImageBitmap(raw);
        MusicThemeExtractor.Palette pal = MusicThemeExtractor.extract(raw);
        flowBg.setCover(raw, pal);
        applyPaletteColors(pal);
    }

    private void pollMediaAndLyrics() {
        final AuraClient.Endpoint ep = activeEp();
        if (ep == null || !ep.hasConnection()) return;
        new Thread(() -> {
            try {
                JSONObject ast = AuraClient.fetchAudioStatus(prefs, ep);
                if (ast != null && ast.has("now_playing")) {
                    JSONObject np = ast.optJSONObject("now_playing");
                    AuraForegroundService.putRemoteMedia(prefs, ep.key, np);
                    runOnUiThread(() -> {
                        applyMediaJson(np);
                        refreshDevicePill();
                        refreshSpecPill();
                    });
                }
            } catch (Throwable ignored) {}
        }, "aura-mp-poll").start();
    }

    private void performSeek(long posMs) {
        long clamped = Math.max(0L, durationMs > 0L ? Math.min(durationMs, posMs) : posMs);
        posAnchorMs = clamped;
        posAnchorElapsed = SystemClock.elapsedRealtime();
        progressBar.setProgress(clamped, durationMs);
        elapsedTv.setText(formatTime(clamped));
        updateDurationText(clamped);
        lyricsView.updatePosition(clamped);
        final AuraClient.Endpoint ep = activeEp();
        if (ep == null || !ep.hasConnection()) return;
        new Thread(() -> AuraClient.postMediaSeek(prefs, ep, clamped), "aura-mp-seek").start();
    }

    private void sendMediaCmd(String action) {
        final AuraClient.Endpoint ep = activeEp();
        if (ep == null || !ep.hasConnection()) return;
        new Thread(() -> {
            AuraClient.postMedia(prefs, ep, action);
            main.postDelayed(this::pollMediaAndLyrics, 260L);
        }, "aura-mp-cmd").start();
    }

    private void toggleAudioSync() {
        AuraClient.Endpoint ep = activeEp();
        if (ep == null || !ep.hasConnection()) {
            Toast.makeText(this, "请先连接电脑", Toast.LENGTH_SHORT).show();
            return;
        }
        AudioSyncService.LiveState st = AudioSyncService.getLiveState();
        if (st.active) {
            AudioSyncService.stopService(this);
        } else {
            prefs.setAudioTargetPcKey(ep.key);
            AudioSyncService.startForPc(this, ep.key, prefs.getAudioCodec());
        }
        main.postDelayed(() -> {
            refreshDevicePill();
            refreshSpecPill();
            refreshVolumeBar();
        }, 260L);
    }

    private void refreshDevicePill() {
        AudioSyncService.LiveState st = AudioSyncService.getLiveState();
        AuraClient.Endpoint ep = activeEp();
        String pc = st.active && !st.pcName.isEmpty()
                ? st.pcName
                : (ep != null && !ep.name.isEmpty() ? ep.name : "灵屿电脑");
        int softInk = MusicThemeExtractor.withAlpha(curPalette.text, 0.72f);
        if (st.active) {
            devicePillTv.setText(pc);
            deviceDotView.setBackground(roundCircle(accentColor, 6));
            syncBtnIv.setTint(accentColor);
            if (lrcSyncBtnIv != null) lrcSyncBtnIv.setTint(accentColor);
        } else {
            devicePillTv.setText(pc + " · 同步音频");
            deviceDotView.setBackground(roundCircle(MusicThemeExtractor.withAlpha(curPalette.muted, 0.72f), 6));
            syncBtnIv.setTint(softInk);
            if (lrcSyncBtnIv != null) lrcSyncBtnIv.setTint(softInk);
        }
    }

    private void refreshSpecPill() {
        AudioSyncService.LiveState st = AudioSyncService.getLiveState();
        if (st.active) {
            String fmt = "pcm_f32".equals(st.codec) ? "32-bit" : ("adpcm".equals(st.codec) ? "ADPCM" : "16-bit");
            String tail = prefs.isAudioFastTrack() ? "FAST" : "OReality";
            specPillTv.setText(fmt + " · 48kHz · " + st.bufferedMs + "ms · " + tail);
        } else {
            specPillTv.setText("电脑播放 · 点击调音质");
        }
    }

    private void refreshVolumeBar() {
        if (volBar == null) return;
        boolean syncOn = AudioSyncService.getLiveState().active;
        int maxV = syncOn ? 150 : 100;
        int vol;
        boolean muted;
        if (syncOn) {
            vol = prefs.getDeviceAudioVolume("local");
            muted = prefs.isDeviceAudioMuted("local");
        } else {
            vol = cachedPcVol;
            muted = localMuted || vol == 0;
        }
        int clamped = Math.max(0, Math.min(maxV, vol));
        volBar.setMaxValue(maxV);
        volBar.setMuted(muted);
        volBar.setIconResource(
                muted ? R.drawable.ic_mute : R.drawable.ic_volume,
                muted ? 0xFFF87171 : MusicThemeExtractor.withAlpha(curPalette.text, 0.88f));
        if (!volBar.isDragging()) {
            volBar.setValue(clamped);
        }
    }

    private static int contrastOn(int bg) {
        double lum = 0.299 * Color.red(bg) + 0.587 * Color.green(bg) + 0.114 * Color.blue(bg);
        return lum >= 145.0 ? 0xFF0A0E17 : Color.WHITE;
    }

    private void showDeviceSwitchSheet() {
        List<Prefs.SavedPc> pcs = prefs.getSavedPcs();
        if (pcs.size() <= 1) return;
        final Dialog[] dlgRef = new Dialog[1];
        LinearLayout box = sheetContainer("切换播放电脑", "点选设为当前播放与同步目标", () -> {
            if (dlgRef[0] != null) dlgRef[0].dismiss();
        });
        AuraClient.Endpoint cur = activeEp();
        for (Prefs.SavedPc pc : pcs) {
            boolean sel = cur != null && pc.stableKey().equals(cur.key);
            LinearLayout row = sheetOptionRow(pc.name, pc.host, sel);
            row.setOnClickListener(v -> {
                preferredPcKey = pc.stableKey();
                if (AudioSyncService.getLiveState().active) {
                    prefs.setAudioTargetPcKey(pc.stableKey());
                    AudioSyncService.startForPc(this, pc.stableKey(), prefs.getAudioCodec());
                }
                if (dlgRef[0] != null) dlgRef[0].dismiss();
                applyMediaJson(AuraForegroundService.sRemoteMediaByPc.get(pc.stableKey()));
                refreshDevicePill();
                refreshSpecPill();
                pollMediaAndLyrics();
            });
            box.addView(row);
        }
        dlgRef[0] = presentDarkSheet(box, true);
    }

    private void showQuickFxSheet() {
        final Dialog[] dlgRef = new Dialog[1];
        final Runnable[] refreshSheet = new Runnable[1];

        LinearLayout box = sheetContainer("音质与音效", "点击即刻生效，无需关闭面板试听", () -> {
            if (dlgRef[0] != null) dlgRef[0].dismiss();
        });

        box.addView(sheetSectionTitle("安卓音频通道"));
        LinearLayout chRow = new LinearLayout(this);
        chRow.setOrientation(LinearLayout.HORIZONTAL);
        final TextView hifiChip = sheetChip("系统音效 · OReality", !prefs.isAudioFastTrack());
        final TextView fastChip = sheetChip("极速直通", prefs.isAudioFastTrack());
        LinearLayout.LayoutParams c1 = new LinearLayout.LayoutParams(0, dp(40), 1f);
        LinearLayout.LayoutParams c2 = new LinearLayout.LayoutParams(0, dp(40), 1f);
        c2.leftMargin = dp(8);
        chRow.addView(hifiChip, c1);
        chRow.addView(fastChip, c2);
        box.addView(chRow, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        final TextView chHintTv = new TextView(this);
        chHintTv.setTextColor(0x8CFFFFFF);
        chHintTv.setTextSize(11f);
        LinearLayout.LayoutParams chHintLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        chHintLp.topMargin = dp(6);
        box.addView(chHintTv, chHintLp);

        box.addView(sheetSectionTitle("传输编码"));
        LinearLayout codRow = new LinearLayout(this);
        codRow.setOrientation(LinearLayout.HORIZONTAL);
        final String[][] codecs = {{"pcm", "16-bit 无损"}, {"pcm_f32", "32-bit 原声"}, {"adpcm", "ADPCM"}};
        final TextView[] codecChips = new TextView[codecs.length];
        for (int i = 0; i < codecs.length; i++) {
            final String ck = codecs[i][0];
            TextView tv = sheetChip(codecs[i][1], ck.equals(prefs.getAudioCodec()));
            codecChips[i] = tv;
            LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(0, dp(40), 1f);
            if (i > 0) lp.leftMargin = dp(8);
            codRow.addView(tv, lp);
        }
        box.addView(codRow, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        box.addView(sheetSectionTitle("均衡器"));
        final TextView[] eqChips = new TextView[6];
        for (int r = 0; r < 2; r++) {
            LinearLayout eqRow = new LinearLayout(this);
            eqRow.setOrientation(LinearLayout.HORIZONTAL);
            for (int c = 0; c < 3; c++) {
                final int idx = r * 3 + c;
                TextView tv = sheetChip(SoundProcessor.eqLabel(idx), prefs.getAudioEqPreset() == idx);
                eqChips[idx] = tv;
                LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(0, dp(40), 1f);
                if (c > 0) lp.leftMargin = dp(8);
                eqRow.addView(tv, lp);
            }
            LinearLayout.LayoutParams rlp = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            if (r > 0) rlp.topMargin = dp(8);
            box.addView(eqRow, rlp);
        }

        box.addView(sheetSectionTitle("声场角色"));
        final TextView[] roleChips = new TextView[6];
        for (int r = 0; r < 2; r++) {
            LinearLayout rr = new LinearLayout(this);
            rr.setOrientation(LinearLayout.HORIZONTAL);
            for (int c = 0; c < 3; c++) {
                final int idx = r * 3 + c;
                TextView tv = sheetChip(SoundProcessor.roleLabel(idx), prefs.getAudioChannelRole() == idx);
                roleChips[idx] = tv;
                LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(0, dp(40), 1f);
                if (c > 0) lp.leftMargin = dp(8);
                rr.addView(tv, lp);
            }
            LinearLayout.LayoutParams rlp = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            if (r > 0) rlp.topMargin = dp(8);
            box.addView(rr, rlp);
        }

        LinearLayout footRow = new LinearLayout(this);
        footRow.setOrientation(LinearLayout.HORIZONTAL);
        TextView resetBtn = sheetChip("恢复原声", false);
        resetBtn.setTextColor(0xF0FFFFFF);
        resetBtn.setBackground(roundRect(0x26FFFFFF, 12));
        footRow.addView(resetBtn, new LinearLayout.LayoutParams(0, dp(42), 1f));
        if (prefs.getSavedPcs().size() > 1) {
            TextView switchPcBtn = sheetChip("切换电脑", false);
            switchPcBtn.setTextColor(accentColor);
            switchPcBtn.setBackground(roundRect(0x20FFFFFF, 12));
            switchPcBtn.setOnClickListener(v -> {
                if (dlgRef[0] != null) dlgRef[0].dismiss();
                showDeviceSwitchSheet();
            });
            LinearLayout.LayoutParams swLp = new LinearLayout.LayoutParams(0, dp(42), 1f);
            swLp.leftMargin = dp(10);
            footRow.addView(switchPcBtn, swLp);
        }
        LinearLayout.LayoutParams fLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        fLp.topMargin = dp(16);
        box.addView(footRow, fLp);

        refreshSheet[0] = () -> {
            boolean fastNow = prefs.isAudioFastTrack();
            applyChipStyle(hifiChip, !fastNow);
            applyChipStyle(fastChip, fastNow);
            chHintTv.setText(fastNow
                    ? "低延迟直通通道，可能绕过系统音效"
                    : "保留系统杜比 / OReality 空间调音，音质更自然");
            String codNow = prefs.getAudioCodec();
            for (int i = 0; i < codecs.length; i++) {
                applyChipStyle(codecChips[i], codecs[i][0].equals(codNow));
            }
            int eqNow = prefs.getAudioEqPreset();
            for (int i = 0; i < eqChips.length; i++) {
                applyChipStyle(eqChips[i], eqNow == i);
            }
            int roleNow = prefs.getAudioChannelRole();
            for (int i = 0; i < roleChips.length; i++) {
                applyChipStyle(roleChips[i], roleNow == i);
            }
            refreshSpecPill();
        };

        hifiChip.setOnClickListener(v -> {
            if (!prefs.isAudioFastTrack()) return;
            prefs.setAudioFastTrack(false);
            if (AudioSyncService.getLiveState().active) AudioSyncService.reopenTrackLive(this);
            refreshSheet[0].run();
        });
        fastChip.setOnClickListener(v -> {
            if (prefs.isAudioFastTrack()) return;
            prefs.setAudioFastTrack(true);
            if (AudioSyncService.getLiveState().active) AudioSyncService.reopenTrackLive(this);
            refreshSheet[0].run();
        });
        for (int i = 0; i < codecs.length; i++) {
            final String ck = codecs[i][0];
            codecChips[i].setOnClickListener(v -> {
                prefs.setAudioCodec(ck);
                AudioSyncService.LiveState st = AudioSyncService.getLiveState();
                if (st.active) {
                    Intent it = new Intent(this, AudioSyncService.class)
                            .setAction(AudioSyncService.ACTION_SWITCH_CODEC)
                            .putExtra(AudioSyncService.EXTRA_CODEC, ck);
                    startService(it);
                }
                AudioShareCaptureService.updateCodecLive(ck);
                refreshSheet[0].run();
            });
        }
        for (int i = 0; i < eqChips.length; i++) {
            final int idx = i;
            eqChips[i].setOnClickListener(v -> {
                prefs.setAudioEqPreset(idx);
                AudioSyncService.setSoundFxLive(this, prefs.getAudioChannelRole(), idx);
                refreshSheet[0].run();
            });
        }
        for (int i = 0; i < roleChips.length; i++) {
            final int idx = i;
            roleChips[i].setOnClickListener(v -> {
                prefs.setAudioChannelRole(idx);
                AudioSyncService.setSoundFxLive(this, idx, prefs.getAudioEqPreset());
                refreshSheet[0].run();
            });
        }
        resetBtn.setOnClickListener(v -> {
            boolean reopen = prefs.isAudioFastTrack();
            prefs.setAudioFastTrack(false);
            prefs.setAudioChannelRole(0);
            prefs.setAudioEqPreset(0);
            if (reopen && AudioSyncService.getLiveState().active) AudioSyncService.reopenTrackLive(this);
            AudioSyncService.setSoundFxLive(this, 0, 0);
            refreshSheet[0].run();
            Toast.makeText(this, "已恢复原声立体声与系统音效", Toast.LENGTH_SHORT).show();
        });

        refreshSheet[0].run();
        dlgRef[0] = presentDarkSheet(box, true);
    }

    private Dialog presentDarkSheet(View sheetContent, boolean scrollable) {
        Dialog dlg = new Dialog(this);
        dlg.requestWindowFeature(Window.FEATURE_NO_TITLE);
        dlg.setCanceledOnTouchOutside(true);
        Window w = dlg.getWindow();
        if (w != null) {
            w.setBackgroundDrawable(new ColorDrawable(Color.TRANSPARENT));
            w.setDimAmount(0.56f);
            w.addFlags(WindowManager.LayoutParams.FLAG_DIM_BEHIND);
            w.setNavigationBarColor(Color.TRANSPARENT);
            if (Build.VERSION.SDK_INT >= 30) {
                w.setDecorFitsSystemWindows(false);
            }
            w.getDecorView().setPadding(0, 0, 0, 0);
        }
        if (scrollable) {
            ScrollView sv = new ScrollView(this);
            sv.setFillViewport(true);
            sv.setVerticalScrollBarEnabled(false);
            sv.setOverScrollMode(View.OVER_SCROLL_NEVER);
            sv.addView(sheetContent, new FrameLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            dlg.setContentView(sv, new ViewGroup.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        } else {
            dlg.setContentView(sheetContent, new ViewGroup.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        }
        dlg.show();
        if (w != null) {
            w.getDecorView().setPadding(0, 0, 0, 0);
            WindowManager.LayoutParams lp = w.getAttributes();
            lp.width = WindowManager.LayoutParams.MATCH_PARENT;
            lp.height = WindowManager.LayoutParams.WRAP_CONTENT;
            lp.gravity = Gravity.BOTTOM;
            w.setAttributes(lp);
            w.setLayout(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        }
        sheetContent.setTranslationY(dp(42));
        sheetContent.setAlpha(0f);
        sheetContent.animate().translationY(0f).alpha(1f).setDuration(220L)
                .setInterpolator(new DecelerateInterpolator()).start();
        return dlg;
    }

    private LinearLayout sheetContainer(String title, String subtitle, Runnable onClose) {
        LinearLayout box = new LinearLayout(this);
        box.setOrientation(LinearLayout.VERTICAL);
        box.setLayoutParams(new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        box.setPadding(dp(20), dp(12), dp(20), dp(20) + rootBottomInset);
        GradientDrawable bg = new GradientDrawable();
        bg.setColor(0xF6111622);
        bg.setCornerRadii(new float[]{dp(24), dp(24), dp(24), dp(24), 0, 0, 0, 0});
        box.setBackground(bg);

        View bar = new View(this);
        bar.setBackground(roundRect(0x36FFFFFF, 2));
        LinearLayout.LayoutParams blp = new LinearLayout.LayoutParams(dp(38), dp(4));
        blp.gravity = Gravity.CENTER_HORIZONTAL;
        blp.bottomMargin = dp(12);
        box.addView(bar, blp);

        LinearLayout hdr = new LinearLayout(this);
        hdr.setOrientation(LinearLayout.HORIZONTAL);
        hdr.setGravity(Gravity.CENTER_VERTICAL);
        LinearLayout titleCol = new LinearLayout(this);
        titleCol.setOrientation(LinearLayout.VERTICAL);

        TextView tv = new TextView(this);
        tv.setText(title);
        tv.setTextColor(Color.WHITE);
        tv.setTextSize(17f);
        tv.setTypeface(Typeface.create(Typeface.DEFAULT, Typeface.BOLD));
        titleCol.addView(tv);

        if (subtitle != null && !subtitle.isEmpty()) {
            TextView stv = new TextView(this);
            stv.setText(subtitle);
            stv.setTextColor(0x99FFFFFF);
            stv.setTextSize(11.5f);
            LinearLayout.LayoutParams slp = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            slp.topMargin = dp(2);
            titleCol.addView(stv, slp);
        }
        hdr.addView(titleCol, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));

        TextView closeTv = new TextView(this);
        closeTv.setText("×");
        closeTv.setTextColor(0xCCFFFFFF);
        closeTv.setTextSize(20f);
        closeTv.setGravity(Gravity.CENTER);
        closeTv.setBackground(roundCircle(0x18FFFFFF, 32));
        if (onClose != null) closeTv.setOnClickListener(v -> onClose.run());
        LinearLayout.LayoutParams clp = new LinearLayout.LayoutParams(dp(32), dp(32));
        clp.leftMargin = dp(10);
        hdr.addView(closeTv, clp);

        box.addView(hdr, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        return box;
    }

    private TextView sheetSectionTitle(String t) {
        TextView tv = new TextView(this);
        tv.setText(t);
        tv.setTextColor(0xA6FFFFFF);
        tv.setTextSize(12f);
        tv.setTypeface(Typeface.create(Typeface.DEFAULT, Typeface.BOLD));
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        lp.topMargin = dp(16);
        lp.bottomMargin = dp(8);
        tv.setLayoutParams(lp);
        return tv;
    }

    private TextView sheetChip(String label, boolean selected) {
        TextView tv = new TextView(this);
        tv.setText(label);
        tv.setTextSize(12.5f);
        tv.setSingleLine(true);
        tv.setEllipsize(TextUtils.TruncateAt.END);
        tv.setPadding(dp(10), 0, dp(10), 0);
        tv.setGravity(Gravity.CENTER);
        applyChipStyle(tv, selected);
        return tv;
    }

    private void applyChipStyle(TextView tv, boolean selected) {
        tv.setTypeface(Typeface.create(Typeface.DEFAULT, selected ? Typeface.BOLD : Typeface.NORMAL));
        tv.setTextColor(selected ? contrastOn(accentColor) : 0xE0FFFFFF);
        tv.setBackground(roundRect(selected ? accentColor : 0x18FFFFFF, 12));
    }

    private LinearLayout sheetOptionRow(String title, String host, boolean selected) {
        LinearLayout row = new LinearLayout(this);
        row.setOrientation(LinearLayout.HORIZONTAL);
        row.setGravity(Gravity.CENTER_VERTICAL);
        row.setMinimumHeight(dp(48));
        row.setPadding(dp(14), dp(10), dp(14), dp(10));
        row.setBackground(roundRect(selected ? 0x28FFFFFF : 0x16FFFFFF, 14));

        View dot = new View(this);
        dot.setBackground(roundCircle(selected ? accentColor : 0x44FFFFFF, 8));
        LinearLayout.LayoutParams dlp = new LinearLayout.LayoutParams(dp(8), dp(8));
        dlp.rightMargin = dp(12);
        row.addView(dot, dlp);

        LinearLayout col = new LinearLayout(this);
        col.setOrientation(LinearLayout.VERTICAL);
        TextView nameTv = new TextView(this);
        nameTv.setText(title);
        nameTv.setTextSize(14.5f);
        nameTv.setSingleLine(true);
        nameTv.setEllipsize(TextUtils.TruncateAt.END);
        nameTv.setTextColor(selected ? accentColor : 0xF0FFFFFF);
        nameTv.setTypeface(Typeface.create(Typeface.DEFAULT, selected ? Typeface.BOLD : Typeface.NORMAL));
        col.addView(nameTv);
        if (host != null && !host.isEmpty()) {
            TextView hostTv = new TextView(this);
            hostTv.setText(host);
            hostTv.setTextSize(11.5f);
            hostTv.setTypeface(Typeface.MONOSPACE);
            hostTv.setTextColor(0x88FFFFFF);
            col.addView(hostTv);
        }
        row.addView(col, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));

        if (selected) {
            TextView tag = new TextView(this);
            tag.setText("当前");
            tag.setTextSize(11f);
            tag.setTypeface(Typeface.create(Typeface.DEFAULT, Typeface.BOLD));
            tag.setTextColor(contrastOn(accentColor));
            tag.setBackground(roundRect(accentColor, 10));
            tag.setPadding(dp(8), dp(3), dp(8), dp(3));
            row.addView(tag);
        }

        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        lp.topMargin = dp(8);
        row.setLayoutParams(lp);
        return row;
    }

    private long estimatePosMs() {
        if (!playing || posAnchorElapsed <= 0L) return posAnchorMs;
        long d = Math.max(0L, SystemClock.elapsedRealtime() - posAnchorElapsed);
        long est = posAnchorMs + d;
        return durationMs > 0L ? Math.min(durationMs, est) : est;
    }

    private static String formatTime(long ms) {
        long s = Math.max(0L, ms / 1000L);
        return String.format(Locale.US, "%d:%02d", s / 60L, s % 60L);
    }

    private GradientDrawable roundRect(int color, int radiusDp) {
        GradientDrawable gd = new GradientDrawable();
        gd.setColor(color);
        gd.setCornerRadius(dp(radiusDp));
        return gd;
    }

    private GradientDrawable roundCircle(int color, int sizeDp) {
        GradientDrawable gd = new GradientDrawable();
        gd.setShape(GradientDrawable.OVAL);
        gd.setColor(color);
        gd.setSize(dp(sizeDp), dp(sizeDp));
        return gd;
    }

    private int dp(int v) {
        return Math.round(v * getResources().getDisplayMetrics().density);
    }

    @Override
    protected void onResume() {
        super.onResume();
        IntentFilter f = new IntentFilter(AudioSyncService.ACTION_AUDIO_STATE);
        if (Build.VERSION.SDK_INT >= 33) registerReceiver(stateRx, f, Context.RECEIVER_NOT_EXPORTED);
        else registerReceiver(stateRx, f);
        flowBg.setFlowing(playing);
        main.post(uiTick);
        main.postDelayed(pollTick, 900L);
    }

    @Override
    protected void onPause() {
        main.removeCallbacks(uiTick);
        main.removeCallbacks(pollTick);
        flowBg.setFlowing(false);
        try { unregisterReceiver(stateRx); } catch (Throwable ignored) {}
        super.onPause();
    }

    /** 交互式双页容器：支持跟手左右滑动切页（封面页 ↔ 景深歌词页）及封面页全屏下滑关闭。 */
    private final class SaltStagePager extends FrameLayout {
        private final float touchSlop;
        private int dragMode = 0; // 0 none, 1 horiz page, 2 vert dismiss
        private float downX = 0f, downY = 0f;
        private float startOffset = 0f;
        private VelocityTracker vt;
        private ValueAnimator settleAnim;

        SaltStagePager(Context ctx) {
            super(ctx);
            touchSlop = ViewConfiguration.get(ctx).getScaledTouchSlop();
        }

        void setPages(View p0, View p1) {
            removeAllViews();
            addView(p0, new LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
            addView(p1, new LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
            post(() -> applyPageOffset(pageOffset));
        }

        void animateToPage(int targetPage) {
            float goal = targetPage == 0 ? 0f : 1f;
            if (settleAnim != null) settleAnim.cancel();
            settleAnim = ValueAnimator.ofFloat(pageOffset, goal);
            settleAnim.setDuration(280L);
            settleAnim.setInterpolator(new DecelerateInterpolator(1.6f));
            settleAnim.addUpdateListener(a -> applyPageOffset((float) a.getAnimatedValue()));
            settleAnim.start();
        }

        private final int[] loc = new int[2];
        private boolean touchOnSlider = false;

        private boolean isPointInside(View v, float rawX, float rawY) {
            if (v == null || v.getVisibility() != View.VISIBLE) return false;
            v.getLocationOnScreen(loc);
            return rawX >= loc[0] && rawX <= loc[0] + v.getWidth()
                    && rawY >= loc[1] && rawY <= loc[1] + v.getHeight();
        }

        @Override
        public boolean onInterceptTouchEvent(MotionEvent ev) {
            switch (ev.getActionMasked()) {
                case MotionEvent.ACTION_DOWN:
                    if (settleAnim != null) settleAnim.cancel();
                    downX = ev.getRawX();
                    downY = ev.getRawY();
                    startOffset = pageOffset;
                    dragMode = 0;
                    touchOnSlider = isPointInside(progressBar, downX, downY)
                            || isPointInside(volBar, downX, downY);
                    if (vt == null) vt = VelocityTracker.obtain();
                    vt.clear();
                    vt.addMovement(ev);
                    return false;
                case MotionEvent.ACTION_MOVE: {
                    if (touchOnSlider) return false;
                    if (vt != null) vt.addMovement(ev);
                    float dx = ev.getRawX() - downX;
                    float dy = ev.getRawY() - downY;
                    if (Math.abs(dx) > touchSlop && Math.abs(dx) > Math.abs(dy) * 1.25f) {
                        if ((pageOffset < 0.05f && dx < 0) || (pageOffset > 0.95f && dx > 0)
                                || (pageOffset >= 0.05f && pageOffset <= 0.95f)) {
                            dragMode = 1;
                            return true;
                        }
                    } else if (pageOffset < 0.05f && dy > touchSlop && dy > Math.abs(dx) * 1.35f) {
                        dragMode = 2;
                        return true;
                    }
                    return false;
                }
                case MotionEvent.ACTION_UP:
                case MotionEvent.ACTION_CANCEL:
                    dragMode = 0;
                    touchOnSlider = false;
                    return false;
                default:
                    return false;
            }
        }

        @Override
        public boolean onTouchEvent(MotionEvent ev) {
            if (vt == null) vt = VelocityTracker.obtain();
            vt.addMovement(ev);
            switch (ev.getActionMasked()) {
                case MotionEvent.ACTION_MOVE: {
                    float dx = ev.getRawX() - downX;
                    float dy = ev.getRawY() - downY;
                    if (dragMode == 1) {
                        float w = Math.max(1f, getWidth());
                        applyPageOffset(startOffset - dx / w);
                        return true;
                    } else if (dragMode == 2) {
                        if (dy >= 0f) applyDismissDrag(dy);
                        return true;
                    }
                    return true;
                }
                case MotionEvent.ACTION_UP:
                case MotionEvent.ACTION_CANCEL: {
                    vt.computeCurrentVelocity(1000);
                    float vx = vt.getXVelocity();
                    float vy = vt.getYVelocity();
                    float dy = ev.getRawY() - downY;
                    vt.recycle();
                    vt = null;
                    if (dragMode == 1) {
                        int target = (vx < -500f) ? 1 : ((vx > 500f) ? 0 : (pageOffset >= 0.5f ? 1 : 0));
                        animateToPage(target);
                    } else if (dragMode == 2) {
                        finishDismissDrag(dy, vy);
                    }
                    dragMode = 0;
                    return true;
                }
                default:
                    return super.onTouchEvent(ev);
            }
        }
    }

    /** 封面后方柔和专辑主色光晕，无描边、播放态轻柔呼吸。 */
    private static final class CoverGlowView extends View {
        private final Paint glowP = new Paint(Paint.ANTI_ALIAS_FLAG);
        private int glowColor = 0xFF98E5C2;
        private int lastW = 0, lastH = 0, lastCol = 0;
        private boolean isPlaying = false;

        CoverGlowView(Context ctx) {
            super(ctx);
            setAlpha(0.32f);
        }

        void setColor(int color) {
            if (glowColor != color) {
                glowColor = color;
                lastCol = 0;
                invalidate();
            }
        }

        void setPlaying(boolean playing) {
            if (isPlaying != playing) {
                isPlaying = playing;
                animate().alpha(playing ? 0.50f : 0.24f).setDuration(380L).start();
            }
        }

        @Override
        protected void onDraw(Canvas canvas) {
            int w = getWidth(), h = getHeight();
            if (w <= 0 || h <= 0) return;
            if (w != lastW || h != lastH || glowColor != lastCol) {
                lastW = w;
                lastH = h;
                lastCol = glowColor;
                float r = Math.min(w, h) * 0.5f;
                glowP.setShader(new RadialGradient(
                        w * 0.5f, h * 0.5f, r,
                        new int[]{
                                Color.argb(0x70, Color.red(glowColor), Color.green(glowColor), Color.blue(glowColor)),
                                Color.argb(0x28, Color.red(glowColor), Color.green(glowColor), Color.blue(glowColor)),
                                Color.TRANSPARENT
                        },
                        new float[]{0f, 0.58f, 1f},
                        Shader.TileMode.CLAMP));
            }
            canvas.drawRect(0, 0, w, h, glowP);
        }
    }

    /** 精致渐变黑胶占位封面。 */
    private static final class VinylPlaceholderView extends View {
        private final Paint bgP = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint ringP = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint noteP = new Paint(Paint.ANTI_ALIAS_FLAG);
        private int lastH = 0;

        VinylPlaceholderView(Context ctx) {
            super(ctx);
            ringP.setStyle(Paint.Style.STROKE);
            ringP.setStrokeWidth(ctx.getResources().getDisplayMetrics().density * 1.2f);
            ringP.setColor(0x1CFFFFFF);
            noteP.setColor(0x88FFFFFF);
        }

        @Override
        protected void onDraw(Canvas canvas) {
            int w = getWidth(), h = getHeight();
            if (w <= 0 || h <= 0) return;
            if (lastH != h) {
                lastH = h;
                bgP.setShader(new LinearGradient(0f, 0f, w, h,
                        0x302C3E60, 0x38151A26, Shader.TileMode.CLAMP));
            }
            canvas.drawRect(0, 0, w, h, bgP);
            float cx = w * 0.5f, cy = h * 0.5f;
            float baseR = Math.min(w, h) * 0.34f;
            for (int i = 0; i < 4; i++) {
                canvas.drawCircle(cx, cy, baseR * (0.42f + i * 0.19f), ringP);
            }
            float s = Math.min(w, h) * 0.085f;
            noteP.setStyle(Paint.Style.FILL);
            canvas.drawOval(new RectF(cx - s * 1.35f, cy + s * 0.5f, cx - s * 0.45f, cy + s * 1.25f), noteP);
            canvas.drawOval(new RectF(cx + s * 0.35f, cy + s * 0.2f, cx + s * 1.25f, cy + s * 0.95f), noteP);
            noteP.setStyle(Paint.Style.STROKE);
            noteP.setStrokeCap(Paint.Cap.ROUND);
            noteP.setStrokeJoin(Paint.Join.ROUND);
            noteP.setStrokeWidth(s * 0.24f);
            Path stem = new Path();
            stem.moveTo(cx - s * 0.52f, cy + s * 0.85f);
            stem.lineTo(cx - s * 0.52f, cy - s * 0.95f);
            stem.lineTo(cx + s * 1.18f, cy - s * 1.3f);
            stem.lineTo(cx + s * 1.18f, cy + s * 0.55f);
            canvas.drawPath(stem, noteP);
        }
    }
}
