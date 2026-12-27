package com.auraisle.companion;

import android.app.Activity;
import android.content.Context;
import android.content.pm.ApplicationInfo;
import android.content.pm.PackageManager;
import android.content.res.ColorStateList;
import android.content.res.Configuration;
import android.graphics.Color;
import android.graphics.Typeface;
import android.graphics.drawable.ColorDrawable;
import android.graphics.drawable.Drawable;
import android.graphics.drawable.GradientDrawable;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.text.Editable;
import android.text.TextUtils;
import android.text.TextWatcher;
import android.util.LruCache;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.widget.BaseAdapter;
import android.widget.Button;
import android.widget.EditText;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.ListView;
import android.widget.ProgressBar;
import android.widget.Switch;
import android.widget.TextView;
import android.widget.Toast;

import java.text.Collator;
import java.util.ArrayList;
import java.util.Collections;
import java.util.HashSet;
import java.util.List;
import java.util.Locale;
import java.util.Set;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

/**
 * 已安装应用列表镜像通知白名单选择器：
 * - 读取真实应用名称与图标（后台异步加载 + LruCache + ViewHolder 复用）
 * - 支持搜索、显示/隐藏系统应用、快捷预设（仅微信/QQ、全选当前、清空）
 */
public class NotifAppsActivity extends Activity {
    private static final class AppItem {
        final String pkg;
        final String label;
        final boolean isSystem;
        final ApplicationInfo info;

        AppItem(String pkg, String label, boolean isSystem, ApplicationInfo info) {
            this.pkg = pkg;
            this.label = label;
            this.isSystem = isSystem;
            this.info = info;
        }
    }

    private static final class ViewHolder {
        ImageView icon;
        TextView name;
        TextView pkg;
        Switch toggle;
    }

    private final Handler main = new Handler(Looper.getMainLooper());
    private final ExecutorService iconPool = Executors.newFixedThreadPool(2);
    private final LruCache<String, Drawable> iconCache = new LruCache<>(160);
    private final List<AppItem> allApps = new ArrayList<>();
    private final List<AppItem> filteredApps = new ArrayList<>();

    private Prefs prefs;
    private Set<String> allowedPkgs = new HashSet<>();
    private PackageManager pm;
    private boolean showSystem = false;
    private String query = "";

    private boolean isDark = true;
    private int cBg, cCard, cCardStroke, cCtrl, cCtrlStroke, cTrack, cAccent, cAccentSoft, cAccentText, cInk, cDim;

    private TextView countTv;
    private ProgressBar loadingBar;
    private ListView listView;
    private AppAdapter adapter;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        prefs = new Prefs(this);
        pm = getPackageManager();
        allowedPkgs = prefs.getNotifAllowedPkgs();
        showSystem = prefs.isNotifShowSystemApps();
        initColors();

        if (getWindow() != null) {
            getWindow().setBackgroundDrawable(new ColorDrawable(cBg));
        }

        final LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        root.setBackgroundColor(cBg);

        // 顶栏
        LinearLayout topBar = new LinearLayout(this);
        topBar.setOrientation(LinearLayout.HORIZONTAL);
        topBar.setGravity(Gravity.CENTER_VERTICAL);
        topBar.setPadding(dp(12), dp(12), dp(14), dp(8));

        Button backBtn = new Button(this);
        backBtn.setAllCaps(false);
        backBtn.setText("‹ 返回");
        backBtn.setTextSize(13f);
        backBtn.setTextColor(cInk);
        backBtn.setBackground(round(cCtrl, 12));
        backBtn.setPadding(dp(10), 0, dp(12), 0);
        backBtn.setMinWidth(0);
        backBtn.setMinimumWidth(0);
        backBtn.setOnClickListener(v -> finish());
        topBar.addView(backBtn, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, dp(36)));

        TextView titleTv = label("镜像通知应用", 18f, cInk, true);
        titleTv.setPadding(dp(12), 0, 0, 0);
        topBar.addView(titleTv, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));

        countTv = label("已选 " + allowedPkgs.size() + " 个", 11.5f, cAccentText, true);
        countTv.setBackground(round(cAccentSoft, 12));
        countTv.setPadding(dp(10), dp(5), dp(10), dp(5));
        topBar.addView(countTv);
        root.addView(topBar);

        // 搜索框
        LinearLayout ctrlCard = new LinearLayout(this);
        ctrlCard.setOrientation(LinearLayout.VERTICAL);
        ctrlCard.setBackground(roundStroke(cCard, 16, cCardStroke));
        ctrlCard.setPadding(dp(12), dp(10), dp(12), dp(10));
        LinearLayout.LayoutParams ccLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        ccLp.leftMargin = dp(12);
        ccLp.rightMargin = dp(12);
        ccLp.bottomMargin = dp(8);

        EditText searchEt = new EditText(this);
        searchEt.setHint("搜索应用名称或包名…");
        searchEt.setHintTextColor(cDim);
        searchEt.setTextColor(cInk);
        searchEt.setTextSize(13f);
        searchEt.setSingleLine(true);
        searchEt.setBackground(roundStroke(cCtrl, 12, cCtrlStroke));
        searchEt.setPadding(dp(12), dp(9), dp(12), dp(9));
        searchEt.addTextChangedListener(new TextWatcher() {
            @Override public void beforeTextChanged(CharSequence s, int start, int count, int after) {}
            @Override public void onTextChanged(CharSequence s, int start, int before, int count) {}
            @Override
            public void afterTextChanged(Editable s) {
                query = s == null ? "" : s.toString().trim().toLowerCase(Locale.US);
                applyFilterAndSort();
            }
        });
        ctrlCard.addView(searchEt, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        // 系统应用开关 + 快捷按钮
        LinearLayout toolRow = new LinearLayout(this);
        toolRow.setOrientation(LinearLayout.HORIZONTAL);
        toolRow.setGravity(Gravity.CENTER_VERTICAL);
        LinearLayout.LayoutParams trLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        trLp.topMargin = dp(8);

        Switch sysSwitch = new Switch(this);
        sysSwitch.setText("显示系统应用");
        sysSwitch.setTextSize(12.5f);
        sysSwitch.setTextColor(cInk);
        sysSwitch.setChecked(showSystem);
        styleSwitch(sysSwitch);
        sysSwitch.setOnCheckedChangeListener((b, ch) -> {
            showSystem = ch;
            prefs.setNotifShowSystemApps(ch);
            applyFilterAndSort();
        });
        toolRow.addView(sysSwitch, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        ctrlCard.addView(toolRow, trLp);

        LinearLayout chipRow = new LinearLayout(this);
        chipRow.setOrientation(LinearLayout.HORIZONTAL);
        LinearLayout.LayoutParams crLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        crLp.topMargin = dp(8);

        Button wxQqBtn = chipBtn("仅微信/QQ", cAccentSoft, cAccentText);
        wxQqBtn.setOnClickListener(v -> {
            allowedPkgs.clear();
            allowedPkgs.add("com.tencent.mm");
            allowedPkgs.add("com.tencent.mobileqq");
            allowedPkgs.add("com.tencent.tim");
            allowedPkgs.add("com.tencent.qqlite");
            saveAndRefresh();
            Toast.makeText(this, "已设为仅镜像微信 / QQ", Toast.LENGTH_SHORT).show();
        });
        Button allBtn = chipBtn("全选当前", cCtrl, cInk);
        allBtn.setOnClickListener(v -> {
            for (AppItem it : filteredApps) allowedPkgs.add(it.pkg);
            saveAndRefresh();
        });
        Button clearBtn = chipBtn("清空", cCtrl, cDim);
        clearBtn.setOnClickListener(v -> {
            allowedPkgs.clear();
            saveAndRefresh();
        });
        chipRow.addView(wxQqBtn, new LinearLayout.LayoutParams(0, dp(34), 1.15f));
        chipRow.addView(hspace(6));
        chipRow.addView(allBtn, new LinearLayout.LayoutParams(0, dp(34), 1f));
        chipRow.addView(hspace(6));
        chipRow.addView(clearBtn, new LinearLayout.LayoutParams(0, dp(34), 0.78f));
        ctrlCard.addView(chipRow, crLp);
        root.addView(ctrlCard, ccLp);

        // 加载提示
        loadingBar = new ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal);
        loadingBar.setIndeterminate(true);
        loadingBar.setIndeterminateTintList(ColorStateList.valueOf(cAccent));
        root.addView(loadingBar, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(3)));

        // 应用列表
        listView = new ListView(this);
        listView.setDivider(new ColorDrawable(Color.TRANSPARENT));
        listView.setDividerHeight(dp(6));
        listView.setClipToPadding(false);
        listView.setPadding(dp(12), dp(4), dp(12), dp(24));
        adapter = new AppAdapter();
        listView.setAdapter(adapter);
        listView.setOnItemClickListener((parent, view, position, id) -> {
            if (position < 0 || position >= filteredApps.size()) return;
            AppItem item = filteredApps.get(position);
            if (allowedPkgs.contains(item.pkg)) allowedPkgs.remove(item.pkg);
            else allowedPkgs.add(item.pkg);
            prefs.setNotifAllowedPkgs(allowedPkgs);
            updateCount();
            adapter.notifyDataSetChanged();
        });
        root.addView(listView, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f));

        // Edge-to-Edge Insets
        root.setOnApplyWindowInsetsListener((v, insets) -> {
            int top, bot;
            if (Build.VERSION.SDK_INT >= 30) {
                android.graphics.Insets sys = insets.getInsets(
                        WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout());
                top = sys.top;
                bot = sys.bottom;
            } else {
                top = insets.getSystemWindowInsetTop();
                bot = insets.getSystemWindowInsetBottom();
            }
            topBar.setPadding(dp(12), top + dp(10), dp(14), dp(8));
            listView.setPadding(dp(12), dp(4), dp(12), bot + dp(20));
            return insets;
        });

        setContentView(root);
        root.post(() -> {
            setupEdgeToEdge();
            try { root.requestApplyInsets(); } catch (Throwable ignored) {}
        });

        loadAppsAsync();
    }

    private void loadAppsAsync() {
        new Thread(() -> {
            String myPkg = getPackageName();
            List<AppItem> loaded = new ArrayList<>();
            try {
                List<ApplicationInfo> raw = pm.getInstalledApplications(PackageManager.GET_META_DATA);
                if (raw != null) {
                    for (ApplicationInfo ai : raw) {
                        if (ai == null || ai.packageName == null || myPkg.equals(ai.packageName)) continue;
                        boolean isSys = (ai.flags & ApplicationInfo.FLAG_SYSTEM) != 0;
                        String lbl;
                        try {
                            CharSequence cs = pm.getApplicationLabel(ai);
                            lbl = cs == null ? ai.packageName : cs.toString().trim();
                        } catch (Throwable ignored) {
                            lbl = ai.packageName;
                        }
                        if (lbl.isEmpty()) lbl = ai.packageName;
                        loaded.add(new AppItem(ai.packageName, lbl, isSys, ai));
                    }
                }
            } catch (Throwable ignored) {}
            main.post(() -> {
                allApps.clear();
                allApps.addAll(loaded);
                loadingBar.setVisibility(View.GONE);
                applyFilterAndSort();
            });
        }, "aura-load-apps").start();
    }

    private void saveAndRefresh() {
        prefs.setNotifAllowedPkgs(allowedPkgs);
        updateCount();
        applyFilterAndSort();
    }

    private void updateCount() {
        if (countTv != null) countTv.setText("已选 " + allowedPkgs.size() + " 个");
    }

    private void applyFilterAndSort() {
        List<AppItem> next = new ArrayList<>();
        for (AppItem it : allApps) {
            if (!showSystem && it.isSystem && !allowedPkgs.contains(it.pkg)) continue;
            if (!query.isEmpty()) {
                boolean matchName = it.label.toLowerCase(Locale.US).contains(query);
                boolean matchPkg = it.pkg.toLowerCase(Locale.US).contains(query);
                if (!matchName && !matchPkg) continue;
            }
            next.add(it);
        }
        final Collator coll = Collator.getInstance(Locale.CHINA);
        Collections.sort(next, (a, b) -> {
            boolean sa = allowedPkgs.contains(a.pkg);
            boolean sb = allowedPkgs.contains(b.pkg);
            if (sa != sb) return sa ? -1 : 1;
            if (a.isSystem != b.isSystem) return a.isSystem ? 1 : -1;
            return coll.compare(a.label, b.label);
        });
        filteredApps.clear();
        filteredApps.addAll(next);
        adapter.notifyDataSetChanged();
        updateCount();
    }

    private final class AppAdapter extends BaseAdapter {
        @Override public int getCount() { return filteredApps.size(); }
        @Override public Object getItem(int position) { return filteredApps.get(position); }
        @Override public long getItemId(int position) { return position; }

        @Override
        public View getView(int position, View convertView, ViewGroup parent) {
            View row = convertView;
            ViewHolder vh;
            if (row == null) {
                LinearLayout ll = new LinearLayout(NotifAppsActivity.this);
                ll.setOrientation(LinearLayout.HORIZONTAL);
                ll.setGravity(Gravity.CENTER_VERTICAL);
                ll.setBackground(roundStroke(cCard, 14, cCardStroke));
                ll.setPadding(dp(12), dp(10), dp(12), dp(10));

                ImageView iv = new ImageView(NotifAppsActivity.this);
                iv.setScaleType(ImageView.ScaleType.FIT_CENTER);
                ll.addView(iv, new LinearLayout.LayoutParams(dp(38), dp(38)));

                LinearLayout meta = new LinearLayout(NotifAppsActivity.this);
                meta.setOrientation(LinearLayout.VERTICAL);
                meta.setPadding(dp(11), 0, dp(8), 0);
                TextView nameTv = label("", 14f, cInk, true);
                nameTv.setSingleLine(true);
                nameTv.setEllipsize(TextUtils.TruncateAt.END);
                TextView pkgTv = label("", 11f, cDim, false);
                pkgTv.setSingleLine(true);
                pkgTv.setEllipsize(TextUtils.TruncateAt.MIDDLE);
                meta.addView(nameTv);
                meta.addView(pkgTv);
                ll.addView(meta, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));

                Switch sw = new Switch(NotifAppsActivity.this);
                sw.setClickable(false);
                sw.setFocusable(false);
                styleSwitch(sw);
                ll.addView(sw);

                vh = new ViewHolder();
                vh.icon = iv;
                vh.name = nameTv;
                vh.pkg = pkgTv;
                vh.toggle = sw;
                ll.setTag(vh);
                row = ll;
            } else {
                vh = (ViewHolder) row.getTag();
            }

            final AppItem item = filteredApps.get(position);
            vh.name.setText(item.isSystem ? (item.label + " · 系统") : item.label);
            vh.pkg.setText(item.pkg);
            vh.toggle.setChecked(allowedPkgs.contains(item.pkg));

            vh.icon.setTag(item.pkg);
            Drawable cached = iconCache.get(item.pkg);
            if (cached != null) {
                vh.icon.setImageDrawable(cached);
            } else {
                vh.icon.setImageResource(R.drawable.ic_tab_island);
                final ImageView targetIv = vh.icon;
                iconPool.execute(() -> {
                    Drawable loaded = null;
                    try { loaded = pm.getApplicationIcon(item.info); } catch (Throwable ignored) {}
                    if (loaded != null) {
                        iconCache.put(item.pkg, loaded);
                        final Drawable finalIcon = loaded;
                        main.post(() -> {
                            if (item.pkg.equals(targetIv.getTag())) {
                                targetIv.setImageDrawable(finalIcon);
                            }
                        });
                    }
                });
            }
            return row;
        }
    }

    private void initColors() {
        int mode = prefs.getThemeMode();
        if (mode == 1) isDark = false;
        else if (mode == 2) isDark = true;
        else {
            int uiMode = getResources().getConfiguration().uiMode & Configuration.UI_MODE_NIGHT_MASK;
            isDark = uiMode == Configuration.UI_MODE_NIGHT_YES;
        }
        int accent = isDark ? Color.parseColor("#2B8CFF") : Color.parseColor("#1677FF");
        if (prefs.isDynamicColor() && Build.VERSION.SDK_INT >= 31) {
            try {
                accent = getColor(isDark ? android.R.color.system_accent1_300 : android.R.color.system_accent1_600);
            } catch (Throwable ignored) {}
        }
        cAccent = accent;
        if (isDark) {
            cBg = Color.parseColor("#090C12");
            cCard = Color.parseColor("#131924");
            cCardStroke = Color.parseColor("#1EFFFFFF");
            cCtrl = Color.parseColor("#1E2634");
            cCtrlStroke = Color.parseColor("#22FFFFFF");
            cTrack = Color.parseColor("#2B3444");
            cAccentSoft = Color.argb(0x28, Color.red(accent), Color.green(accent), Color.blue(accent));
            cAccentText = Color.parseColor("#7CC0FF");
            cInk = Color.parseColor("#F3F6FB");
            cDim = Color.parseColor("#8F9EB2");
        } else {
            cBg = Color.parseColor("#EDF1F7");
            cCard = Color.parseColor("#FFFFFFFF");
            cCardStroke = Color.parseColor("#100F172A");
            cCtrl = Color.parseColor("#F1F4F9");
            cCtrlStroke = Color.parseColor("#140F172A");
            cTrack = Color.parseColor("#DDE4EE");
            cAccentSoft = Color.argb(0x18, Color.red(accent), Color.green(accent), Color.blue(accent));
            cAccentText = Color.parseColor("#1565D8");
            cInk = Color.parseColor("#0F172A");
            cDim = Color.parseColor("#64748B");
        }
    }

    @SuppressWarnings("deprecation")
    private void setupEdgeToEdge() {
        try {
            Window w = getWindow();
            if (w == null) return;
            w.setStatusBarColor(Color.TRANSPARENT);
            w.setNavigationBarColor(Color.TRANSPARENT);
            boolean lightBars = !isDark;
            if (Build.VERSION.SDK_INT >= 30) {
                w.setDecorFitsSystemWindows(false);
                WindowInsetsController ctrl = w.getInsetsController();
                if (ctrl != null) {
                    int mask = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS
                            | WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS;
                    ctrl.setSystemBarsAppearance(lightBars ? mask : 0, mask);
                }
            }
        } catch (Throwable ignored) {}
    }

    private void styleSwitch(Switch s) {
        int[][] states = new int[][]{
                new int[]{android.R.attr.state_checked},
                new int[]{-android.R.attr.state_checked}
        };
        int trackChecked = Color.argb(0x99, Color.red(cAccent), Color.green(cAccent), Color.blue(cAccent));
        int thumbUnchecked = isDark ? Color.parseColor("#CBD5E1") : Color.parseColor("#FFFFFF");
        s.setThumbTintList(new ColorStateList(states, new int[]{cAccent, thumbUnchecked}));
        s.setTrackTintList(new ColorStateList(states, new int[]{trackChecked, cTrack}));
    }

    private Button chipBtn(String txt, int bg, int fg) {
        Button b = new Button(this);
        b.setAllCaps(false);
        b.setSingleLine(true);
        b.setText(txt);
        b.setTextSize(11.5f);
        b.setTextColor(fg);
        b.setBackground(round(bg, 10));
        b.setPadding(dp(6), 0, dp(6), 0);
        b.setMinWidth(0);
        b.setMinimumWidth(0);
        return b;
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

    private View hspace(int dpW) {
        View v = new View(this);
        v.setLayoutParams(new LinearLayout.LayoutParams(dp(dpW), 1));
        return v;
    }

    private int dp(int v) {
        return Math.round(v * getResources().getDisplayMetrics().density);
    }

    @Override
    protected void onDestroy() {
        iconPool.shutdownNow();
        super.onDestroy();
    }
}
