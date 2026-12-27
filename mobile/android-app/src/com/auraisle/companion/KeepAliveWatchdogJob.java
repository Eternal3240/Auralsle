package com.auraisle.companion;

import android.app.job.JobParameters;
import android.app.job.JobService;

/**
 * 面向无 Root / 无 Shizuku 普通用户的定期系统守护任务（约 15 分钟周期）：
 * 仅在用户开启常驻互联且已配对时轻度检查并恢复前台服务与通知监听绑定。
 */
public class KeepAliveWatchdogJob extends JobService {
    public static final int JOB_ID = 9045;

    @Override
    public boolean onStartJob(JobParameters params) {
        try {
            AuraClient.init(this);
            Prefs prefs = new Prefs(this);
            if (prefs.isServiceEnabled() && prefs.hasConnection()) {
                if (!AuraForegroundService.isRunning()) {
                    AuraForegroundService.start(this);
                }
                if (KeepAliveHelper.isNotificationListenerEnabled(this)) {
                    KeepAliveHelper.requestRebindNotificationListener(this);
                }
            }
        } catch (Throwable ignored) {}
        return false;
    }

    @Override
    public boolean onStopJob(JobParameters params) {
        return false;
    }
}
