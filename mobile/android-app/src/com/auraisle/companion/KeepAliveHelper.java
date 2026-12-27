package com.auraisle.companion;

import android.app.job.JobInfo;
import android.app.job.JobScheduler;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.net.Uri;
import android.os.Build;
import android.os.PowerManager;
import android.provider.Settings;
import android.service.notification.NotificationListenerService;
import android.widget.Toast;

/**
 * 面向无 Root / 无 Shizuku 普通用户的四维保活助手：
 * 1) 忽略电池优化（Doze 白名单）
 * 2) 通知监听系统级重绑
 * 3) JobScheduler 15 分钟持久化定时守护
 * 4) 常见国产/三星厂商自启动与后台管理一键直达
 */
public final class KeepAliveHelper {
    private static final String[][] OEM_AUTOSTART_COMPONENTS = new String[][]{
            {"com.coloros.safecenter", "com.coloros.safecenter.permission.startup.StartupAppListActivity"},
            {"com.coloros.safecenter", "com.coloros.safecenter.startupapp.StartupAppListActivity"},
            {"com.oplus.battery", "com.oplus.powermanager.fuelgaue.PowerConsumptionActivity"},
            {"com.coloros.oppoguardelf", "com.coloros.powermanager.fuelgaue.PowerUsageModelActivity"},
            {"com.miui.securitycenter", "com.miui.permcenter.autostart.AutoStartManagementActivity"},
            {"com.huawei.systemmanager", "com.huawei.systemmanager.startupmgr.ui.StartupNormalAppListActivity"},
            {"com.huawei.systemmanager", "com.huawei.systemmanager.appcontrol.activity.StartupAppControlActivity"},
            {"com.iqoo.secure", "com.iqoo.secure.ui.phoneoptimize.AddWhiteListActivity"},
            {"com.iqoo.secure", "com.iqoo.secure.ui.phoneoptimize.BgStartUpManager"},
            {"com.samsung.android.lool", "com.samsung.android.sm.ui.battery.BatteryActivity"},
            {"com.meizu.safe", "com.meizu.safe.permission.SmartBGActivity"}
    };

    private KeepAliveHelper() {}

    public static boolean isIgnoringBatteryOptimizations(Context ctx) {
        if (ctx == null) return false;
        try {
            PowerManager pm = (PowerManager) ctx.getSystemService(Context.POWER_SERVICE);
            return pm != null && pm.isIgnoringBatteryOptimizations(ctx.getPackageName());
        } catch (Throwable ignored) {
            return false;
        }
    }

    public static boolean isNotificationListenerEnabled(Context ctx) {
        if (ctx == null) return false;
        try {
            String flat = Settings.Secure.getString(ctx.getContentResolver(), "enabled_notification_listeners");
            return flat != null && flat.contains(ctx.getPackageName() + "/" + AuraNotificationListener.class.getName());
        } catch (Throwable ignored) {
            return false;
        }
    }

    public static boolean isWatchdogScheduled(Context ctx) {
        if (ctx == null) return false;
        try {
            JobScheduler js = (JobScheduler) ctx.getSystemService(Context.JOB_SCHEDULER_SERVICE);
            if (js == null) return false;
            for (JobInfo info : js.getAllPendingJobs()) {
                if (info.getId() == KeepAliveWatchdogJob.JOB_ID) return true;
            }
        } catch (Throwable ignored) {}
        return false;
    }

    public static void scheduleWatchdog(Context ctx) {
        if (ctx == null) return;
        try {
            JobScheduler js = (JobScheduler) ctx.getSystemService(Context.JOB_SCHEDULER_SERVICE);
            if (js == null) return;
            ComponentName cn = new ComponentName(ctx, KeepAliveWatchdogJob.class);
            JobInfo info = new JobInfo.Builder(KeepAliveWatchdogJob.JOB_ID, cn)
                    .setPeriodic(15 * 60 * 1000L)
                    .setPersisted(true)
                    .setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)
                    .build();
            js.schedule(info);
        } catch (Throwable ignored) {}
    }

    public static void cancelWatchdog(Context ctx) {
        if (ctx == null) return;
        try {
            JobScheduler js = (JobScheduler) ctx.getSystemService(Context.JOB_SCHEDULER_SERVICE);
            if (js != null) js.cancel(KeepAliveWatchdogJob.JOB_ID);
        } catch (Throwable ignored) {}
    }

    public static void requestRebindNotificationListener(Context ctx) {
        if (ctx == null || Build.VERSION.SDK_INT < 24) return;
        try {
            NotificationListenerService.requestRebind(new ComponentName(ctx, AuraNotificationListener.class));
        } catch (Throwable ignored) {}
    }

    public static void requestIgnoreBatteryOptimizations(Context ctx) {
        if (ctx == null) return;
        try {
            if (isIgnoringBatteryOptimizations(ctx)) {
                Toast.makeText(ctx, "已加入电池白名单 ✓", Toast.LENGTH_SHORT).show();
                return;
            }
            Intent i = new Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS,
                    Uri.parse("package:" + ctx.getPackageName()));
            i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            ctx.startActivity(i);
        } catch (Throwable e) {
            try {
                Intent i2 = new Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS);
                i2.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
                ctx.startActivity(i2);
            } catch (Throwable ignored) {}
        }
    }

    public static void openOemAutoStartSettings(Context ctx) {
        if (ctx == null) return;
        for (String[] pair : OEM_AUTOSTART_COMPONENTS) {
            try {
                Intent i = new Intent();
                i.setComponent(new ComponentName(pair[0], pair[1]));
                i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
                ctx.startActivity(i);
                return;
            } catch (Throwable ignored) {}
        }
        try {
            Intent fallback = new Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                    Uri.parse("package:" + ctx.getPackageName()));
            fallback.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            ctx.startActivity(fallback);
        } catch (Throwable ignored) {}
    }

    public static String summaryLine(Context ctx) {
        boolean bat = isIgnoringBatteryOptimizations(ctx);
        boolean nl = isNotificationListenerEnabled(ctx);
        boolean wd = isWatchdogScheduled(ctx);
        return "电池白名单 " + (bat ? "✓" : "○")
                + " · 通知保活 " + (nl ? "✓" : "○")
                + " · 定时守护 " + (wd ? "✓" : "○");
    }
}
