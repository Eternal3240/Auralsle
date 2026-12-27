package com.auraisle.companion;

import android.app.NotificationManager;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.os.Handler;
import android.os.Looper;
import android.widget.Toast;

/** 通知栏快捷「允许 / 拒绝」电脑端 AI 权限审批请求（F4）。 */
public class AiAskActionReceiver extends BroadcastReceiver {
    public static final String ACTION_ALLOW = "com.auraisle.companion.AI_ASK_ALLOW";
    public static final String ACTION_DENY = "com.auraisle.companion.AI_ASK_DENY";
    public static final String EXTRA_ASK_ID = "ask_id";
    public static final String EXTRA_NOTIF_ID = "notif_id";

    @Override
    public void onReceive(Context context, Intent intent) {
        if (intent == null || intent.getAction() == null) return;
        final String act = intent.getAction();
        final String decision = ACTION_ALLOW.equals(act) ? "allow" : ACTION_DENY.equals(act) ? "deny" : "";
        if (decision.isEmpty()) return;
        final long askId = intent.getLongExtra(EXTRA_ASK_ID, 0L);
        final int notifId = intent.getIntExtra(EXTRA_NOTIF_ID, 0);
        if (askId <= 0L) return;

        AuraClient.init(context);
        final Prefs prefs = new Prefs(context);
        final Context appCtx = context.getApplicationContext();
        final PendingResult pending = goAsync();
        new Thread(() -> {
            boolean ok = false;
            try {
                ok = AuraClient.postAiAsk(prefs, askId, decision);
                if (notifId != 0) {
                    NotificationManager nm = (NotificationManager) appCtx.getSystemService(Context.NOTIFICATION_SERVICE);
                    if (nm != null) nm.cancel(notifId);
                }
            } catch (Throwable ignored) {
            } finally {
                final boolean fOk = ok;
                new Handler(Looper.getMainLooper()).post(() -> {
                    Toast.makeText(
                            appCtx,
                            fOk ? ("allow".equals(decision) ? "已远程允许 AI 请求 ✓" : "已远程拒绝 AI 请求") : "审批发送失败，请检查局域网",
                            Toast.LENGTH_SHORT
                    ).show();
                });
                pending.finish();
            }
        }, "aura-ai-ask-btn").start();
    }
}
