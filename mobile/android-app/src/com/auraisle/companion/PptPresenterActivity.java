package com.auraisle.companion;

import android.app.Activity;
import android.content.res.Configuration;
import android.graphics.Color;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.view.Gravity;
import android.view.HapticFeedbackConstants;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window;
import android.view.WindowManager;
import android.widget.Button;
import android.widget.LinearLayout;
import android.widget.TextView;

import org.json.JSONObject;

import java.net.DatagramPacket;
import java.net.DatagramSocket;
import java.net.InetAddress;
import java.util.Locale;

/**
 * PPT 演示翻页器与超低延迟 UDP 空中激光笔（严格跟随 Material You 明暗主题，零白边、零阴影）。
 * - 单后台合并 UDP 发送线程（16B AURL 包，零逐帧建线程、零 TCP 握手抖动）
 * - 支持陀螺仪晃动瞄准，也支持按住激光笔按钮手指拖动微调（无陀螺仪设备同样可用）
 */
public class PptPresenterActivity extends Activity {
    private Prefs prefs;
    private AirMouseController airMouse;
    private float laserX = 0.5f, laserY = 0.5f;
    private float touchLastX = 0f, touchLastY = 0f;
    private volatile boolean laserOn = false;
    private boolean timerRunning = false;
    private int elapsedSec = 0;

    private TextView timerTv, laserStateTv;
    private View timerDot;
    private Button laserToggleBtn, holdBtn;
    private final Handler main = new Handler(Looper.getMainLooper());
    private final LaserSender laserSender = new LaserSender();

    // 主题色令牌（Material You）
    private boolean isDark = true;
    private int cBg, cCard, cCtrl, cInk, cDim, cAccent, cAccentSoft, cAccentText, cDangerSoft, cDangerText, cDangerSolid;

    private final Runnable timerTask = new Runnable() {
        @Override
        public void run() {
            if (!timerRunning) return;
            elapsedSec++;
            timerTv.setText(String.format(Locale.US, "%02d:%02d", elapsedSec / 60, elapsedSec % 60));
            main.postDelayed(this, 1000L);
        }
    };

    /** 单后台合并 UDP 发送器：所有激光笔移动合并为最新坐标并直发 16B AURL UDP 包。 */
    private final class LaserSender {
        private final Object lock = new Object();
        private volatile boolean running = false;
        private volatile int udpPort = 0;
        private volatile int udpKey = 0;
        private volatile InetAddress hostAddr = null;
        private volatile DatagramSocket sock = null;
        private volatile int seq = 1;
        private boolean dirty = false;
        private float px = 0.5f, py = 0.5f;
        private Thread worker;

        void startHandshake(final float x, final float y) {
            px = x;
            py = y;
            ensureWorker();
            new Thread(() -> {
                try {
                    AuraClient.Endpoint ep = AuraClient.Endpoint.fromPrefs(prefs);
                    JSONObject resp = AuraClient.postRemoteLaserHandshake(prefs, x, y, true, 0);
                    if (resp != null) {
                        int port = resp.optInt("udp_port", 0);
                        int key = (int) (resp.optLong("udp_key", 0L) & 0xFFFF_FFFFL);
                        if (port > 0 && key != 0 && ep.host != null && !ep.host.isEmpty()) {
                            InetAddress addr = InetAddress.getByName(ep.host);
                            DatagramSocket ds = new DatagramSocket();
                            AuraClient.bindSocketToWifiIfVpn(PptPresenterActivity.this, ds, ep.host);
                            closeSocket();
                            hostAddr = addr;
                            udpPort = port;
                            udpKey = key;
                            sock = ds;
                            seq = 1;
                        }
                    }
                } catch (Throwable ignored) {}
            }, "aura-laser-hs").start();
        }

        void enqueueMove(float x, float y) {
            ensureWorker();
            synchronized (lock) {
                px = Math.max(0f, Math.min(1f, x));
                py = Math.max(0f, Math.min(1f, y));
                dirty = true;
                lock.notifyAll();
            }
        }

        void sendOff() {
            udpPort = 0;
            udpKey = 0;
            closeSocket();
            synchronized (lock) {
                dirty = false;
            }
            new Thread(() -> AuraClient.postRemoteLaser(prefs, laserX, laserY, false, 0), "aura-laser-off").start();
        }

        void release() {
            running = false;
            closeSocket();
            synchronized (lock) {
                lock.notifyAll();
            }
        }

        private void closeSocket() {
            DatagramSocket old = sock;
            sock = null;
            if (old != null) {
                try { old.close(); } catch (Throwable ignored) {}
            }
        }

        private void ensureWorker() {
            if (running) return;
            running = true;
            worker = new Thread(() -> {
                byte[] pkt = new byte[16];
                pkt[0] = 'A'; pkt[1] = 'U'; pkt[2] = 'R'; pkt[3] = 'L';
                while (running) {
                    float sx, sy;
                    synchronized (lock) {
                        while (running && !dirty) {
                            try { lock.wait(); } catch (InterruptedException ignored) { return; }
                        }
                        if (!running) break;
                        sx = px;
                        sy = py;
                        dirty = false;
                    }
                    int port = udpPort;
                    int key = udpKey;
                    DatagramSocket ds = sock;
                    InetAddress addr = hostAddr;
                    if (port > 0 && key != 0 && ds != null && addr != null && !ds.isClosed()) {
                        int s = seq++;
                        int xBp = Math.max(0, Math.min(10000, Math.round(sx * 10000f)));
                        int yBp = Math.max(0, Math.min(10000, Math.round(sy * 10000f)));
                        pkt[4] = (byte) (key & 0xFF);
                        pkt[5] = (byte) ((key >>> 8) & 0xFF);
                        pkt[6] = (byte) ((key >>> 16) & 0xFF);
                        pkt[7] = (byte) ((key >>> 24) & 0xFF);
                        pkt[8] = (byte) (s & 0xFF);
                        pkt[9] = (byte) ((s >>> 8) & 0xFF);
                        pkt[10] = (byte) ((s >>> 16) & 0xFF);
                        pkt[11] = (byte) ((s >>> 24) & 0xFF);
                        pkt[12] = (byte) (xBp & 0xFF);
                        pkt[13] = (byte) ((xBp >>> 8) & 0xFF);
                        pkt[14] = (byte) (yBp & 0xFF);
                        pkt[15] = (byte) ((yBp >>> 8) & 0xFF);
                        try {
                            ds.send(new DatagramPacket(pkt, pkt.length, addr, port));
                        } catch (Throwable ignored) {}
                    } else if (laserOn) {
                        AuraClient.postRemoteLaser(prefs, sx, sy, true, 0);
                    }
                }
            }, "aura-laser-tx");
            worker.setDaemon(true);
            worker.start();
        }
    }

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        AuraClient.init(this);
        prefs = new Prefs(this);
        resolveThemeColors();

        airMouse = new AirMouseController(this);
        airMouse.setSensitivity(20f);
        airMouse.setThrottleMs(12L);
        airMouse.setSink(new TouchpadView.InputSink() {
            @Override
            public void onMove(int dx, int dy) {
                if (!laserOn) return;
                laserX = Math.max(0f, Math.min(1f, laserX + dx / 860f));
                laserY = Math.max(0f, Math.min(1f, laserY + dy / 520f));
                laserSender.enqueueMove(laserX, laserY);
            }
            @Override public void onClick(String button) {}
            @Override public void onScroll(int dy) {}
            @Override public void onGestureKey(String code) {}
        });

        LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        root.setBackgroundColor(cBg);
        int topPad = getStatusBarHeight() + dp(10);
        int botPad = getNavBarHeight() + dp(16);
        root.setPadding(dp(18), topPad, dp(18), botPad);

        // 顶栏：返回 + 计时胶囊 + 归零
        LinearLayout top = new LinearLayout(this);
        top.setGravity(Gravity.CENTER_VERTICAL);
        Button backBtn = pillBtn("返回", cCard, cInk, 14);
        backBtn.setOnClickListener(v -> finish());

        LinearLayout timerPill = new LinearLayout(this);
        timerPill.setGravity(Gravity.CENTER);
        timerPill.setBackground(round(cCard, 18));
        timerPill.setPadding(dp(16), dp(8), dp(16), dp(8));
        timerDot = new View(this);
        timerDot.setBackground(round(cAccent, 6));
        LinearLayout.LayoutParams dLp = new LinearLayout.LayoutParams(dp(7), dp(7));
        dLp.rightMargin = dp(8);
        timerPill.addView(timerDot, dLp);
        timerTv = label("00:00", 20f, cInk, true);
        timerTv.setFontFeatureSettings("tnum");
        timerPill.addView(timerTv);
        timerPill.setOnClickListener(v -> {
            v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
            toggleTimer();
        });

        Button resetBtn = pillBtn("归零", cCard, cDim, 14);
        resetBtn.setOnClickListener(v -> {
            v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
            elapsedSec = 0;
            timerTv.setText("00:00");
        });
        top.addView(backBtn, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, dp(38)));
        LinearLayout timerWrap = new LinearLayout(this);
        timerWrap.setGravity(Gravity.CENTER);
        timerWrap.addView(timerPill);
        top.addView(timerWrap, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        top.addView(resetBtn, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, dp(38)));
        root.addView(top);

        TextView hint = label("点击计时暂停 · 音量键盲操翻页", 11.2f, cDim, false);
        hint.setGravity(Gravity.CENTER);
        LinearLayout.LayoutParams hlp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        hlp.topMargin = dp(10);
        hlp.bottomMargin = dp(12);
        root.addView(hint, hlp);

        // 放映控制条（柔和色调层级，零白边）
        LinearLayout ctrl = new LinearLayout(this);
        Button startBtn = pillBtn("▶ 开始放映 F5", cAccentSoft, cAccentText, 14);
        startBtn.setOnClickListener(v -> {
            v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
            sendKey("f5");
        });
        Button blackBtn = pillBtn("黑屏 B", cCard, cInk, 14);
        blackBtn.setOnClickListener(v -> {
            v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
            sendKey("b");
        });
        Button escBtn = pillBtn("退出 Esc", cDangerSoft, cDangerText, 14);
        escBtn.setOnClickListener(v -> {
            v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
            sendKey("esc");
        });
        ctrl.addView(startBtn, new LinearLayout.LayoutParams(0, dp(42), 1.28f));
        ctrl.addView(hspace(8));
        ctrl.addView(blackBtn, new LinearLayout.LayoutParams(0, dp(42), 0.95f));
        ctrl.addView(hspace(8));
        ctrl.addView(escBtn, new LinearLayout.LayoutParams(0, dp(42), 0.98f));
        root.addView(ctrl);
        root.addView(vspace(14));

        // 下一页大卡片（柔和 Material You 强调容器，严格居中）
        LinearLayout nextCard = new LinearLayout(this);
        nextCard.setOrientation(LinearLayout.VERTICAL);
        nextCard.setGravity(Gravity.CENTER);
        nextCard.setPadding(dp(20), dp(16), dp(20), dp(16));
        nextCard.setBackground(round(cAccentSoft, 28));
        TextView nextTitle = label("下一页", 30f, cAccentText, true);
        nextTitle.setGravity(Gravity.CENTER);
        nextCard.addView(nextTitle, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        TextView nextSub = label("轻点前进 · 音量减", 12f, cAccentText, false);
        nextSub.setGravity(Gravity.CENTER);
        nextSub.setAlpha(0.76f);
        LinearLayout.LayoutParams nsLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        nsLp.topMargin = dp(8);
        nextCard.addView(nextSub, nsLp);
        nextCard.setOnClickListener(v -> {
            v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
            sendKey("right");
        });
        root.addView(nextCard, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1.48f));
        root.addView(vspace(12));

        // 上一页卡片（柔和主题卡片，严格居中）
        LinearLayout prevCard = new LinearLayout(this);
        prevCard.setOrientation(LinearLayout.VERTICAL);
        prevCard.setGravity(Gravity.CENTER);
        prevCard.setPadding(dp(20), dp(14), dp(20), dp(14));
        prevCard.setBackground(round(cCard, 24));
        TextView prevTitle = label("◀ 上一页", 22f, cInk, true);
        prevTitle.setGravity(Gravity.CENTER);
        prevCard.addView(prevTitle, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        TextView prevSub = label("轻点返回 · 音量加", 11.5f, cDim, false);
        prevSub.setGravity(Gravity.CENTER);
        LinearLayout.LayoutParams psLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        psLp.topMargin = dp(6);
        prevCard.addView(prevSub, psLp);
        prevCard.setOnClickListener(v -> {
            v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
            sendKey("left");
        });
        root.addView(prevCard, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 0.85f));
        root.addView(vspace(14));

        // 激光笔卡片容器（支持按住陀螺仪晃动 + 按住拖动微调）
        LinearLayout laserCard = new LinearLayout(this);
        laserCard.setOrientation(LinearLayout.VERTICAL);
        laserCard.setBackground(round(cCard, 20));
        laserCard.setPadding(dp(12), dp(10), dp(12), dp(12));

        laserStateTv = label(
                airMouse.isAvailable() ? "按住激光笔，晃动或拖动指点电脑屏幕" : "按住激光笔并拖动手指微调红点位置",
                11.2f, cDim, false);
        laserStateTv.setGravity(Gravity.CENTER);
        laserCard.addView(laserStateTv);
        laserCard.addView(vspace(9));

        LinearLayout laserRow = new LinearLayout(this);
        holdBtn = pillBtn("● 按住激光笔", cDangerSoft, cDangerText, 14);
        holdBtn.setOnTouchListener((v, ev) -> {
            int act = ev.getActionMasked();
            if (act == MotionEvent.ACTION_DOWN) {
                if (v.getParent() != null) v.getParent().requestDisallowInterceptTouchEvent(true);
                v.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS);
                touchLastX = ev.getX();
                touchLastY = ev.getY();
                laserX = 0.5f;
                laserY = 0.5f;
                holdBtn.setBackground(round(cDangerSolid, 14));
                holdBtn.setTextColor(Color.WHITE);
                setLaserActive(true);
                return true;
            } else if (act == MotionEvent.ACTION_MOVE && laserOn) {
                float dx = ev.getX() - touchLastX;
                float dy = ev.getY() - touchLastY;
                touchLastX = ev.getX();
                touchLastY = ev.getY();
                if (Math.abs(dx) > 0.4f || Math.abs(dy) > 0.4f) {
                    laserX = Math.max(0f, Math.min(1f, laserX + dx / dp(180)));
                    laserY = Math.max(0f, Math.min(1f, laserY + dy / dp(120)));
                    laserSender.enqueueMove(laserX, laserY);
                }
                return true;
            } else if (act == MotionEvent.ACTION_UP || act == MotionEvent.ACTION_CANCEL) {
                holdBtn.setBackground(round(cDangerSoft, 14));
                holdBtn.setTextColor(cDangerText);
                setLaserActive(false);
                return true;
            }
            return false;
        });
        laserToggleBtn = pillBtn("常开激光", cCtrl, cInk, 14);
        laserToggleBtn.setOnClickListener(v -> {
            v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
            setLaserActive(!laserOn);
        });
        laserRow.addView(holdBtn, new LinearLayout.LayoutParams(0, dp(50), 1.42f));
        laserRow.addView(hspace(9));
        laserRow.addView(laserToggleBtn, new LinearLayout.LayoutParams(0, dp(50), 1f));
        laserCard.addView(laserRow);
        root.addView(laserCard);

        setContentView(root);
        configureSystemBars();
        toggleTimer();
    }

    private void resolveThemeColors() {
        int mode = getResources().getConfiguration().uiMode & Configuration.UI_MODE_NIGHT_MASK;
        isDark = mode != Configuration.UI_MODE_NIGHT_NO;
        if (isDark) {
            cBg = 0xFF0B0F17;
            cCard = 0xFF151C28;
            cCtrl = 0xFF1D2636;
            cInk = 0xFFF1F5F9;
            cDim = 0xFF94A3B8;
            cAccent = 0xFF60A5FA;
            cAccentSoft = 0xFF182C4A;
            cAccentText = 0xFF93C5FD;
            cDangerSoft = 0xFF3A1A20;
            cDangerText = 0xFFFCA5A5;
            cDangerSolid = 0xFFDC2626;
        } else {
            cBg = 0xFFF4F6FA;
            cCard = 0xFFFFFFFF;
            cCtrl = 0xFFE8EEF7;
            cInk = 0xFF0F172A;
            cDim = 0xFF64748B;
            cAccent = 0xFF2563EB;
            cAccentSoft = 0xFFDBEAFE;
            cAccentText = 0xFF1D4ED8;
            cDangerSoft = 0xFFFEE2E2;
            cDangerText = 0xFFB91C1C;
            cDangerSolid = 0xFFDC2626;
        }
        if (Build.VERSION.SDK_INT >= 31) {
            try {
                if (isDark) {
                    cAccent = getColor(android.R.color.system_accent1_200);
                    cAccentSoft = getColor(android.R.color.system_accent1_800);
                    cAccentText = getColor(android.R.color.system_accent1_100);
                } else {
                    cAccent = getColor(android.R.color.system_accent1_600);
                    cAccentSoft = getColor(android.R.color.system_accent1_100);
                    cAccentText = getColor(android.R.color.system_accent1_800);
                }
            } catch (Throwable ignored) {}
        }
    }

    @SuppressWarnings("deprecation")
    private void configureSystemBars() {
        try {
            Window w = getWindow();
            if (w == null) return;
            w.setStatusBarColor(cBg);
            w.setNavigationBarColor(cBg);
            View decor = w.peekDecorView();
            if (decor == null) decor = w.getDecorView();
            if (Build.VERSION.SDK_INT >= 30) {
                w.setDecorFitsSystemWindows(false);
                android.view.WindowInsetsController ic = w.getInsetsController();
                if (ic != null) {
                    int mask = android.view.WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS
                            | android.view.WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS;
                    ic.setSystemBarsAppearance(isDark ? 0 : mask, mask);
                }
            } else if (Build.VERSION.SDK_INT >= 23 && decor != null) {
                int flags = View.SYSTEM_UI_FLAG_LAYOUT_STABLE | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN;
                if (!isDark) flags |= View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR;
                decor.setSystemUiVisibility(flags);
            }
        } catch (Throwable ignored) {}
    }

    private int getStatusBarHeight() {
        int id = getResources().getIdentifier("status_bar_height", "dimen", "android");
        return id > 0 ? getResources().getDimensionPixelSize(id) : dp(28);
    }

    private int getNavBarHeight() {
        int id = getResources().getIdentifier("navigation_bar_height", "dimen", "android");
        return id > 0 ? getResources().getDimensionPixelSize(id) : dp(16);
    }

    private void setLaserActive(boolean on) {
        laserOn = on;
        if (on) {
            airMouse.start();
            laserToggleBtn.setText("关闭激光");
            laserToggleBtn.setBackground(round(cDangerSolid, 14));
            laserToggleBtn.setTextColor(Color.WHITE);
            laserStateTv.setText("● 激光笔已激活 · 极速 UDP 直连");
            laserStateTv.setTextColor(cDangerText);
            laserSender.startHandshake(laserX, laserY);
        } else {
            airMouse.stop();
            laserToggleBtn.setText("常开激光");
            laserToggleBtn.setBackground(round(cCtrl, 14));
            laserToggleBtn.setTextColor(cInk);
            laserStateTv.setText(airMouse.isAvailable()
                    ? "按住激光笔，晃动或拖动指点电脑屏幕"
                    : "按住激光笔并拖动手指微调红点位置");
            laserStateTv.setTextColor(cDim);
            laserSender.sendOff();
        }
    }

    private void toggleTimer() {
        timerRunning = !timerRunning;
        if (timerDot != null) {
            timerDot.setBackground(round(timerRunning ? cAccent : cDim, 6));
        }
        if (timerRunning) main.postDelayed(timerTask, 1000L);
        else main.removeCallbacks(timerTask);
    }

    @Override
    public boolean onKeyDown(int keyCode, KeyEvent event) {
        if (keyCode == KeyEvent.KEYCODE_VOLUME_UP) {
            sendKey("left");
            return true;
        }
        if (keyCode == KeyEvent.KEYCODE_VOLUME_DOWN) {
            sendKey("right");
            return true;
        }
        return super.onKeyDown(keyCode, event);
    }

    @Override
    protected void onPause() {
        setLaserActive(false);
        timerRunning = false;
        main.removeCallbacks(timerTask);
        super.onPause();
    }

    @Override
    protected void onDestroy() {
        laserSender.release();
        super.onDestroy();
    }

    private void sendKey(String code) {
        new Thread(() -> AuraClient.postRemoteKey(prefs, code), "aura-ppt-k").start();
    }

    private TextView label(String txt, float sz, int col, boolean bold) {
        TextView tv = new TextView(this);
        tv.setText(txt);
        tv.setTextSize(sz);
        tv.setTextColor(col);
        if (bold) tv.setTypeface(Typeface.DEFAULT_BOLD);
        return tv;
    }

    private Button pillBtn(String txt, int bg, int fg, int radDp) {
        Button b = new Button(this);
        b.setAllCaps(false);
        b.setText(txt);
        b.setTextSize(12.2f);
        b.setTypeface(Typeface.DEFAULT_BOLD);
        b.setTextColor(fg);
        b.setBackground(round(bg, radDp));
        b.setPadding(dp(12), dp(6), dp(12), dp(6));
        b.setElevation(0f);
        b.setStateListAnimator(null);
        b.setMinimumHeight(0);
        b.setMinimumWidth(0);
        return b;
    }

    private GradientDrawable round(int color, int r) {
        GradientDrawable d = new GradientDrawable();
        d.setColor(color);
        d.setCornerRadius(dp(r));
        return d;
    }

    private View hspace(int w) { View v = new View(this); v.setLayoutParams(new LinearLayout.LayoutParams(dp(w), 1)); return v; }
    private View vspace(int h) { View v = new View(this); v.setLayoutParams(new LinearLayout.LayoutParams(1, dp(h))); return v; }
    private int dp(int v) { return Math.round(v * getResources().getDisplayMetrics().density); }
}
