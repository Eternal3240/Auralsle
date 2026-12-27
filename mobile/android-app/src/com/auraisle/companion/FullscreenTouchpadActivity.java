package com.auraisle.companion;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.res.Configuration;
import android.graphics.Bitmap;
import android.graphics.Color;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.os.Build;
import android.os.Bundle;
import android.view.Gravity;
import android.view.HapticFeedbackConstants;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.widget.Button;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.Toast;

import org.json.JSONObject;

/**
 * 沉浸式全屏触控板 + 陀螺仪空中飞鼠 / 演示激光笔（U2 + F5 + Air Mouse）。
 */
public class FullscreenTouchpadActivity extends Activity {
    private static final float[] SENS_STEPS = new float[]{0.6f, 0.95f, 1.35f, 1.8f};
    private Prefs prefs;
    private TouchpadView pad;
    private AirMouseController airMouse;
    private boolean airMousePinned = false;
    private Button airToggleBtn;
    private boolean isDark = true;
    private int cBg, cBar, cCtrl, cInk, cAccent, cStroke;
    private LinearLayout macroBar;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        AuraClient.init(this);
        prefs = new Prefs(this);
        int mode = prefs.getThemeMode();
        if (mode == 1) isDark = false;
        else if (mode == 2) isDark = true;
        else {
            int ui = getResources().getConfiguration().uiMode & Configuration.UI_MODE_NIGHT_MASK;
            isDark = ui == Configuration.UI_MODE_NIGHT_YES;
        }
        cBg = isDark ? 0xFF0D1117 : 0xFFF2F5FA;
        cBar = isDark ? 0xFF161C26 : 0xFFFFFFFF;
        cCtrl = isDark ? 0xFF232B39 : 0xFFE9EEF6;
        cInk = isDark ? 0xFFF3F6FB : 0xFF0F172A;
        cAccent = isDark ? 0xFF2B8CFF : 0xFF1E7BF5;
        cStroke = isDark ? 0x26FFFFFF : 0x1A0F172A;

        TouchpadView.InputSink sink = TouchpadView.bindToClient(prefs);
        airMouse = new AirMouseController(this);
        airMouse.setSink(sink);

        LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        root.setBackgroundColor(cBg);

        LinearLayout topBar = new LinearLayout(this);
        topBar.setOrientation(LinearLayout.HORIZONTAL);
        topBar.setGravity(Gravity.CENTER_VERTICAL);
        topBar.setBackgroundColor(cBar);
        topBar.setPadding(dp(10), dp(10), dp(10), dp(10));

        Button closeBtn = pillBtn("关闭", cCtrl, cInk);
        closeBtn.setOnClickListener(v -> finish());
        topBar.addView(closeBtn);
        topBar.addView(hspace(5));

        final Button sensBtn = pillBtn(sensLabel(prefs.getTouchpadSensitivity()), cCtrl, cInk);
        sensBtn.setOnClickListener(v -> {
            float cur = prefs.getTouchpadSensitivity();
            float next = SENS_STEPS[0];
            for (int i = 0; i < SENS_STEPS.length; i++) {
                if (Math.abs(cur - SENS_STEPS[i]) < 0.1f) {
                    next = SENS_STEPS[(i + 1) % SENS_STEPS.length];
                    break;
                }
            }
            prefs.setTouchpadSensitivity(next);
            pad.setSensitivity(next);
            sensBtn.setText(sensLabel(next));
        });
        topBar.addView(sensBtn);
        topBar.addView(hspace(5));

        airToggleBtn = pillBtn("飞鼠", cCtrl, cInk);
        airToggleBtn.setOnClickListener(v -> {
            if (!airMouse.isAvailable()) {
                toast("当前设备未检测到陀螺仪");
                return;
            }
            airMousePinned = !airMousePinned;
            if (airMousePinned) {
                airMouse.start();
                airToggleBtn.setBackground(round(cAccent, 12));
                airToggleBtn.setTextColor(Color.WHITE);
                toast("陀螺仪飞鼠已开启");
            } else {
                airMouse.stop();
                airToggleBtn.setBackground(round(cCtrl, 12));
                airToggleBtn.setTextColor(cInk);
            }
        });
        topBar.addView(airToggleBtn);
        topBar.addView(hspace(5));

        Button macroBtn = pillBtn("宏/PPT", cCtrl, cInk);
        macroBtn.setOnClickListener(v -> {
            if (macroBar != null) {
                macroBar.setVisibility(macroBar.getVisibility() == View.VISIBLE ? View.GONE : View.VISIBLE);
            }
        });
        topBar.addView(macroBtn);
        topBar.addView(new View(this), new LinearLayout.LayoutParams(0, 1, 1f));

        Button shotBtn = pillBtn("实景控屏", cAccent, Color.WHITE);
        shotBtn.setOnClickListener(v -> startActivity(new android.content.Intent(this, RemoteScreenActivity.class)));
        topBar.addView(shotBtn);
        root.addView(topBar, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        macroBar = new LinearLayout(this);
        macroBar.setOrientation(LinearLayout.VERTICAL);
        macroBar.setBackgroundColor(cBar);
        macroBar.setPadding(dp(10), dp(4), dp(10), dp(8));
        macroBar.setVisibility(View.GONE);

        LinearLayout pptLine = new LinearLayout(this);
        String[] pLabels = new String[]{"上一页", "F5 放映", "Esc", "下一页"};
        String[] pCodes = new String[]{"page_up", "f5", "esc", "page_down"};
        for (int i = 0; i < pLabels.length; i++) {
            final String code = pCodes[i];
            Button b = pillBtn(pLabels[i], cCtrl, cInk);
            b.setOnClickListener(v -> { v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK); sendKey(code); });
            pptLine.addView(b, new LinearLayout.LayoutParams(0, dp(34), 1f));
            if (i < pLabels.length - 1) pptLine.addView(hspace(5));
        }
        macroBar.addView(pptLine);
        macroBar.addView(space(5));

        LinearLayout mLine = new LinearLayout(this);
        String[] mLabels = new String[]{"复制", "粘贴", "撤销", "全选", "Alt+Tab", "截屏"};
        String[] mCodes = new String[]{"copy", "paste", "undo", "select_all", "alt_tab", "screenshot"};
        for (int i = 0; i < mLabels.length; i++) {
            final String code = mCodes[i];
            Button b = pillBtn(mLabels[i], cCtrl, cInk);
            b.setTextSize(10.5f);
            b.setOnClickListener(v -> { v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK); sendKey(code); });
            mLine.addView(b, new LinearLayout.LayoutParams(0, dp(32), 1f));
            if (i < mLabels.length - 1) mLine.addView(hspace(4));
        }
        macroBar.addView(mLine);
        root.addView(macroBar, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        pad = new TouchpadView(this, isDark);
        pad.setSensitivity(prefs.getTouchpadSensitivity());
        pad.setNaturalScroll(prefs.isNaturalScroll());
        pad.setInputSink(sink);
        LinearLayout.LayoutParams padLp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f);
        padLp.setMargins(dp(10), dp(10), dp(10), dp(8));
        root.addView(pad, padLp);

        // Dedicated Hold-to-Aim Gyroscope Air-Mouse Strip
        final Button aimBtn = pillBtn("按住空中指点", cBar, cAccent);
        aimBtn.setBackground(roundStroke(cBar, 14, cStroke));
        aimBtn.setOnTouchListener((v, ev) -> {
            if (!airMouse.isAvailable()) {
                if (ev.getActionMasked() == MotionEvent.ACTION_DOWN) toast("设备不支持陀螺仪");
                return true;
            }
            int act = ev.getActionMasked();
            if (act == MotionEvent.ACTION_DOWN) {
                v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
                airMouse.start();
                aimBtn.setBackground(round(cAccent, 14));
                aimBtn.setTextColor(Color.WHITE);
                aimBtn.setText("空中指点中…");
                return true;
            } else if (act == MotionEvent.ACTION_UP || act == MotionEvent.ACTION_CANCEL) {
                if (!airMousePinned) airMouse.stop();
                aimBtn.setBackground(roundStroke(cBar, 14, cStroke));
                aimBtn.setTextColor(cAccent);
                aimBtn.setText("按住空中指点");
                return true;
            }
            return true;
        });
        LinearLayout.LayoutParams aimLp = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(42));
        aimLp.setMargins(dp(10), 0, dp(10), dp(8));
        root.addView(aimBtn, aimLp);

        LinearLayout btns = new LinearLayout(this);
        btns.setOrientation(LinearLayout.HORIZONTAL);
        btns.setPadding(dp(10), 0, dp(10), dp(14));
        Button leftBtn = bigMouseBtn("左键");
        leftBtn.setOnClickListener(v -> { v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK); sendClick("left"); });
        Button dblBtn = bigMouseBtn("双击");
        dblBtn.setOnClickListener(v -> { v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK); sendClick("double"); });
        Button rightBtn = bigMouseBtn("右键");
        rightBtn.setOnClickListener(v -> { v.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK); sendClick("right"); });
        btns.addView(leftBtn, new LinearLayout.LayoutParams(0, dp(52), 1.4f));
        btns.addView(hspace(8));
        btns.addView(dblBtn, new LinearLayout.LayoutParams(0, dp(52), 0.9f));
        btns.addView(hspace(8));
        btns.addView(rightBtn, new LinearLayout.LayoutParams(0, dp(52), 1.2f));
        root.addView(btns, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        root.setOnApplyWindowInsetsListener((v, insets) -> {
            int top = Build.VERSION.SDK_INT >= 30
                    ? insets.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout()).top
                    : insets.getSystemWindowInsetTop();
            int bot = Build.VERSION.SDK_INT >= 30
                    ? insets.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout()).bottom
                    : insets.getSystemWindowInsetBottom();
            topBar.setPadding(dp(10), top + dp(8), dp(10), dp(8));
            btns.setPadding(dp(10), 0, dp(10), bot + dp(12));
            return insets;
        });

        setContentView(root);
        configureBars();
    }

    @Override
    protected void onResume() {
        super.onResume();
        if (airMousePinned && airMouse != null) airMouse.start();
    }

    @Override
    protected void onPause() {
        if (airMouse != null) airMouse.stop();
        super.onPause();
    }

    @Override
    protected void onDestroy() {
        if (airMouse != null) airMouse.stop();
        super.onDestroy();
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
                ctrl.setSystemBarsAppearance(!isDark ? mask : 0, mask);
            }
        }
    }

    private void showRemoteScreenPopup() {
        toast("正在抓取电脑屏幕…");
        new Thread(() -> {
            try {
                final Bitmap bmp = AuraClient.fetchRemoteScreenshot(prefs, 1280);
                runOnUiThread(() -> {
                    ImageView iv = new ImageView(this);
                    iv.setImageBitmap(bmp);
                    iv.setAdjustViewBounds(true);
                    iv.setScaleType(ImageView.ScaleType.FIT_CENTER);
                    new AlertDialog.Builder(this, isDark
                            ? android.R.style.Theme_DeviceDefault_Dialog_Alert
                            : android.R.style.Theme_DeviceDefault_Light_Dialog_Alert)
                            .setTitle("电脑屏幕快照")
                            .setView(iv)
                            .setPositiveButton("关闭", null)
                            .show();
                });
            } catch (Throwable e) {
                final String msg = e.getMessage() == null ? e.toString() : e.getMessage();
                runOnUiThread(() -> toast(msg));
            }
        }, "aura-fs-shot").start();
    }

    private void sendKey(final String code) {
        new Thread(() -> {
            try {
                JSONObject j = new JSONObject();
                j.put("kind", "key");
                j.put("code", code);
                AuraClient.postRemoteInput(prefs, j);
            } catch (Throwable ignored) {}
        }).start();
    }

    private void sendClick(final String btn) {
        new Thread(() -> {
            try {
                JSONObject j = new JSONObject();
                j.put("kind", "click");
                j.put("button", btn);
                AuraClient.postRemoteInput(prefs, j);
            } catch (Throwable ignored) {}
        }).start();
    }

    private String sensLabel(float s) {
        return String.format(java.util.Locale.US, "%.1fx", s);
    }

    private GradientDrawable round(int bg, int radDp) {
        GradientDrawable d = new GradientDrawable();
        d.setColor(bg);
        d.setCornerRadius(dp(radDp));
        return d;
    }

    private GradientDrawable roundStroke(int bg, int radDp, int stroke) {
        GradientDrawable d = round(bg, radDp);
        d.setStroke(dp(1), stroke);
        return d;
    }

    private Button pillBtn(String txt, int bg, int fg) {
        Button b = new Button(this);
        b.setAllCaps(false);
        b.setSingleLine(true);
        b.setText(txt);
        b.setTextSize(11.5f);
        b.setTextColor(fg);
        b.setBackground(round(bg, 12));
        b.setPadding(dp(10), dp(4), dp(10), dp(4));
        return b;
    }

    private Button bigMouseBtn(String txt) {
        Button b = new Button(this);
        b.setAllCaps(false);
        b.setText(txt);
        b.setTextSize(13f);
        b.setTypeface(Typeface.DEFAULT_BOLD);
        b.setTextColor(cInk);
        b.setBackground(roundStroke(cBar, 16, cStroke));
        return b;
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

    private void toast(String msg) {
        Toast.makeText(this, msg, Toast.LENGTH_SHORT).show();
    }
}
