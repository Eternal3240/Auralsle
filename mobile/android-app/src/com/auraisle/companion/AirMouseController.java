package com.auraisle.companion;

import android.content.Context;
import android.hardware.Sensor;
import android.hardware.SensorEvent;
import android.hardware.SensorEventListener;
import android.hardware.SensorManager;

/**
 * 陀螺仪空中飞鼠 / 演示激光笔控制器（灵感来自 Unified Remote Air Mouse）。
 * 带手抖死区（0.035 rad/s）与 28ms 节流，支持常开或「按住空中指点」模式。
 */
public final class AirMouseController implements SensorEventListener {
    private final SensorManager mgr;
    private final Sensor gyro;
    private TouchpadView.InputSink sink;
    private boolean active = false;
    private float sensitivity = 18f;
    private float accumX = 0f, accumY = 0f;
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

    public void start() {
        if (active || mgr == null || gyro == null) return;
        accumX = accumY = 0f;
        lastSendAt = System.currentTimeMillis();
        try {
            mgr.registerListener(this, gyro, SensorManager.SENSOR_DELAY_GAME);
            active = true;
        } catch (Throwable ignored) {}
    }

    public void stop() {
        if (!active || mgr == null) return;
        try { mgr.unregisterListener(this); } catch (Throwable ignored) {}
        active = false;
        accumX = accumY = 0f;
    }

    @Override
    public void onSensorChanged(SensorEvent event) {
        if (!active || event == null || event.values == null || event.values.length < 3) return;
        float pitchRate = event.values[0]; // X axis tilt up/down
        float yawRate = event.values[2];   // Z axis twist left/right
        if (Math.abs(pitchRate) < 0.035f) pitchRate = 0f;
        if (Math.abs(yawRate) < 0.035f) yawRate = 0f;
        if (pitchRate == 0f && yawRate == 0f) return;

        accumX += (-yawRate) * sensitivity;
        accumY += (-pitchRate) * sensitivity;
        long now = System.currentTimeMillis();
        if (now - lastSendAt >= 28L && (Math.abs(accumX) >= 1f || Math.abs(accumY) >= 1f)) {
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
