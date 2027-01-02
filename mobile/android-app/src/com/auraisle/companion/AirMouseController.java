package com.auraisle.companion;

import android.content.Context;
import android.hardware.Sensor;
import android.hardware.SensorEvent;
import android.hardware.SensorEventListener;
import android.hardware.SensorManager;

/**
 * 陀螺仪空中飞鼠 / 演示激光笔控制器：
 * - 基于真实传感器时间戳 dt 积分角速度，消除不同采样率导致的卡顿与跳速
 * - 死区 + 轻量指数低通滤波抑制手抖，支持自定义节流间隔（激光笔 12ms / 飞鼠 28ms）
 */
public final class AirMouseController implements SensorEventListener {
    private final SensorManager mgr;
    private final Sensor gyro;
    private TouchpadView.InputSink sink;
    private boolean active = false;
    private float sensitivity = 18f;
    private long throttleMs = 28L;
    private float accumX = 0f, accumY = 0f;
    private float filtPitch = 0f, filtYaw = 0f;
    private long lastTsNs = 0L;
    private long lastSendAt = 0L;

    public AirMouseController(Context ctx) {
        mgr = (SensorManager) ctx.getApplicationContext().getSystemService(Context.SENSOR_SERVICE);
        gyro = mgr != null ? mgr.getDefaultSensor(Sensor.TYPE_GYROSCOPE) : null;
    }

    public boolean isAvailable() {
        return gyro != null;
    }

    public boolean isActive() {
        return active;
    }

    public void setSink(TouchpadView.InputSink sink) {
        this.sink = sink;
    }

    public void setSensitivity(float sens) {
        this.sensitivity = Math.max(8f, Math.min(36f, sens));
    }

    public void setThrottleMs(long ms) {
        this.throttleMs = Math.max(8L, Math.min(50L, ms));
    }

    public void start() {
        if (active || mgr == null || gyro == null) return;
        accumX = accumY = filtPitch = filtYaw = 0f;
        lastTsNs = 0L;
        lastSendAt = System.currentTimeMillis();
        try {
            int delay = throttleMs <= 14L ? SensorManager.SENSOR_DELAY_FASTEST : SensorManager.SENSOR_DELAY_GAME;
            mgr.registerListener(this, gyro, delay);
            active = true;
        } catch (Throwable ignored) {}
    }

    public void stop() {
        if (!active || mgr == null) return;
        try { mgr.unregisterListener(this); } catch (Throwable ignored) {}
        active = false;
        accumX = accumY = filtPitch = filtYaw = 0f;
        lastTsNs = 0L;
    }

    @Override
    public void onSensorChanged(SensorEvent event) {
        if (!active || event == null || event.values == null || event.values.length < 3) return;
        float dt = 0.016f;
        if (lastTsNs > 0L && event.timestamp > lastTsNs) {
            dt = (event.timestamp - lastTsNs) / 1_000_000_000f;
            if (dt < 0.001f) dt = 0.001f;
            else if (dt > 0.05f) dt = 0.05f;
        }
        lastTsNs = event.timestamp;

        float pitchRate = event.values[0];
        float yawRate = event.values[2];
        if (Math.abs(pitchRate) < 0.022f) pitchRate = 0f;
        if (Math.abs(yawRate) < 0.022f) yawRate = 0f;
        filtPitch += (pitchRate - filtPitch) * 0.55f;
        filtYaw += (yawRate - filtYaw) * 0.55f;
        if (Math.abs(filtPitch) < 0.008f && Math.abs(filtYaw) < 0.008f) return;

        // 统一归一化到 60Hz 参考步长（dt * 60），保持现有 sensitivity 数值体感一致
        float stepScale = dt * 60f * sensitivity;
        accumX += (-filtYaw) * stepScale;
        accumY += (-filtPitch) * stepScale;
        long now = System.currentTimeMillis();
        if (now - lastSendAt >= throttleMs && (Math.abs(accumX) >= 1f || Math.abs(accumY) >= 1f)) {
            int dx = Math.max(-180, Math.min(180, Math.round(accumX)));
            int dy = Math.max(-180, Math.min(180, Math.round(accumY)));
            accumX -= dx;
            accumY -= dy;
            lastSendAt = now;
            if (sink != null && (dx != 0 || dy != 0)) sink.onMove(dx, dy);
        }
    }

    @Override
    public void onAccuracyChanged(Sensor sensor, int accuracy) {}
}
