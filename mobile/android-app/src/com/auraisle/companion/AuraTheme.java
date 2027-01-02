package com.auraisle.companion;

import android.app.Activity;
import android.content.Context;
import android.content.res.Configuration;
import android.graphics.Color;
import android.graphics.drawable.GradientDrawable;
import android.os.Build;
import android.view.Window;
import android.view.WindowInsetsController;

/** 统一轻量主题色板，供主界面与全部子页/弹窗共享深浅色与 Material You 动态取色。 */
public final class AuraTheme {
    public final boolean isDark;
    public final int cBg;
    public final int cCard;
    public final int cCtrl;
    public final int cTrack;
    public final int cAccent;
    public final int cAccentSoft;
    public final int cAccentText;
    public final int cGreen;
    public final int cAmber;
    public final int cRed;
    public final int cCyan;
    public final int cInk;
    public final int cDim;
    public final int cLogBg;

    private AuraTheme(boolean isDark, int accent) {
        this.isDark = isDark;
        this.cAccent = accent;
        if (isDark) {
            cBg = Color.parseColor("#090C12");
            cCard = Color.parseColor("#131924");
            cCtrl = Color.parseColor("#1E2634");
            cTrack = Color.parseColor("#2B3444");
            cAccentSoft = Color.argb(0x28, Color.red(accent), Color.green(accent), Color.blue(accent));
            cAccentText = Color.parseColor("#7CC0FF");
            cGreen = Color.parseColor("#34D399");
            cAmber = Color.parseColor("#FBBF24");
            cRed = Color.parseColor("#F87171");
            cCyan = Color.parseColor("#7DD3FC");
            cInk = Color.parseColor("#F3F6FB");
            cDim = Color.parseColor("#8F9EB2");
            cLogBg = Color.parseColor("#0B0F17");
        } else {
            cBg = Color.parseColor("#EDF1F7");
            cCard = Color.parseColor("#FFFFFFFF");
            cCtrl = Color.parseColor("#F1F4F9");
            cTrack = Color.parseColor("#DDE4EE");
            cAccentSoft = Color.argb(0x18, Color.red(accent), Color.green(accent), Color.blue(accent));
            cAccentText = Color.parseColor("#1565D8");
            cGreen = Color.parseColor("#059669");
            cAmber = Color.parseColor("#D97706");
            cRed = Color.parseColor("#DC2626");
            cCyan = Color.parseColor("#0284C7");
            cInk = Color.parseColor("#0F172A");
            cDim = Color.parseColor("#64748B");
            cLogBg = Color.parseColor("#F1F5F9");
        }
    }

    public static AuraTheme resolve(Context ctx, Prefs prefs) {
        int mode = prefs == null ? 0 : prefs.getThemeMode();
        boolean dark;
        if (mode == 1) dark = false;
        else if (mode == 2) dark = true;
        else {
            int ui = ctx.getResources().getConfiguration().uiMode & Configuration.UI_MODE_NIGHT_MASK;
            dark = ui == Configuration.UI_MODE_NIGHT_YES;
        }
        int accent = dark ? Color.parseColor("#2B8CFF") : Color.parseColor("#1677FF");
        if (prefs != null && prefs.isDynamicColor() && Build.VERSION.SDK_INT >= 31) {
            try {
                accent = ctx.getColor(dark
                        ? android.R.color.system_accent1_300
                        : android.R.color.system_accent1_600);
            } catch (Throwable ignored) {}
        }
        return new AuraTheme(dark, accent);
    }

    public static GradientDrawable round(Context ctx, int color, int radiusDp) {
        GradientDrawable d = new GradientDrawable();
        d.setColor(color);
        d.setCornerRadius(radiusDp * ctx.getResources().getDisplayMetrics().density);
        return d;
    }

    @SuppressWarnings("deprecation")
    public static void applyEdgeToEdge(Activity act, boolean isDark) {
        try {
            Window w = act.getWindow();
            if (w == null) return;
            w.setStatusBarColor(Color.TRANSPARENT);
            w.setNavigationBarColor(Color.TRANSPARENT);
            if (Build.VERSION.SDK_INT >= 30) {
                if (w.peekDecorView() == null) w.getDecorView();
                w.setDecorFitsSystemWindows(false);
                WindowInsetsController ctrl = w.getInsetsController();
                if (ctrl != null) {
                    int mask = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS
                            | WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS;
                    ctrl.setSystemBarsAppearance(!isDark ? mask : 0, mask);
                }
            }
        } catch (Throwable ignored) {}
    }
}
