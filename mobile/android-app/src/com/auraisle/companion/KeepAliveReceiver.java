package com.auraisle.companion;

import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;

/**
 * 接收开机、应用升级及任务移除后的拉起广播，恢复灵屿前台互联服务。
 */
public class KeepAliveReceiver extends BroadcastReceiver {
    public static final String ACTION_RESTART = "com.auraisle.companion.RESTART_SERVICE";

    @Override
    public void onReceive(Context context, Intent intent) {
        if (context == null) return;
        try {
            AuraClient.init(context);
            Prefs prefs = new Prefs(context);
            if (!prefs.isServiceEnabled() || !prefs.hasConnection()) return;
            ShizukuClient.requestBinder(context);
            KeepAliveHelper.scheduleWatchdog(context);
            if (KeepAliveHelper.isNotificationListenerEnabled(context)) {
                KeepAliveHelper.requestRebindNotificationListener(context);
            }
            if (PrivilegeManager.hasCachedPrivilege()) {
                new Thread(() -> {
                    try {
                        PrivilegeManager.hardenProcessOomRoot();
                        PrivilegeManager.startRootWatchdog(context);
                    } catch (Throwable ignored) {}
                }, "aura-ka-revive").start();
            }
            AuraForegroundService.start(context);
        } catch (Throwable ignored) {}
    }
}
