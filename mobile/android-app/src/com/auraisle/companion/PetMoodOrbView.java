package com.auraisle.companion;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.LinearGradient;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RadialGradient;
import android.graphics.RectF;
import android.graphics.Shader;
import android.hardware.Sensor;
import android.hardware.SensorEvent;
import android.hardware.SensorEventListener;
import android.hardware.SensorManager;
import android.view.Choreographer;
import android.view.HapticFeedbackConstants;
import android.view.MotionEvent;
import android.view.VelocityTracker;
import android.view.View;
import android.view.ViewConfiguration;

import java.util.ArrayList;
import java.util.Iterator;
import java.util.List;
import java.util.Locale;
import java.util.Random;

/**
 * 掌上活体岛仔 2.0（PetMoodOrbView）：
 * - Choreographer VSync 60/90/120Hz 驱动临界阻尼 2D 弹簧物理（拖拽拉扯、抛掷回弹、体积守恒挤压拉伸、速度倾角）。
 * - 连续揉头抚摸识别（左右揉动积攒开心值、微震呼噜反馈、柔光腮红、心形/星芒纯矢量粒子）。
 * - 实时眼珠视线追踪（触控跟随手指 + 静息跟随手机重力倾角）+ 自然随机双眨眼。
 * - 1:1 还原电脑端 12 款精选身体造型与配色（自动对比度五官墨色 + 顶光高光 + 投影联动）。
 * - 纯矢量道具特效（耳机音符、睡梦泡泡、专注光环、慌张汗滴、投喂小饼干碎屑），零文字 Emoji。
 * - 迷你双宠 AI 仔（Claude 螃蟹 / Ollama 羊驼 / 通用星核），同步显示工作/审批/完成状态并支持点击直跳遥控页。
 */
public final class PetMoodOrbView extends View implements SensorEventListener {
    public interface OnPetInteractListener {
        void onInteract(String action);
    }

    private static final int PK_SPARKLE = 0;
    private static final int PK_HEART = 1;
    private static final int PK_NOTE = 2;
    private static final int PK_BUBBLE = 3;
    private static final int PK_CRUMB = 4;
    private static final int PK_STAR = 5;

    private static final class Particle {
        final int kind;
        final int color;
        float x, y, vx, vy, size, rot, vrot, life, decay, phase;

        Particle(int kind, int color, float x, float y, float vx, float vy, float size, float decay, float phase) {
            this.kind = kind;
            this.color = color;
            this.x = x;
            this.y = y;
            this.vx = vx;
            this.vy = vy;
            this.size = size;
            this.rot = 0f;
            this.vrot = (phase - 3.1f) * 26f;
            this.life = 1f;
            this.decay = decay;
            this.phase = phase;
        }
    }

    private final float density;
    private final int touchSlop;
    private final Random rng = new Random();

    private final Paint auraPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint shadowPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint bodyPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint glossPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint rimPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint eyePaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint eyeHighlightPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint cheekPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint mouthPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint propPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint ringPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint particlePaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint buddyPaint = new Paint(Paint.ANTI_ALIAS_FLAG);

    private final Path bodyPath = new Path();
    private final Path scratchPath = new Path();
    private final RectF oval = new RectF();
    private final RectF buddyHit = new RectF();
    private final List<Particle> particles = new ArrayList<>();

    // 状态与外观（与电脑端实时同步）
    private String petState = "Awake";
    private boolean isDark = true;
    private int shapeIdx = 1; // 默认麻薯 Mochi
    private int bodyColor = 0xFFF1E2C1;
    private int faceStyle = 0;
    private int hatStyle = 0;
    private int headphoneStyle = 0;
    private int outlineColor = 0; // 0 = auto
    private int inkColor = 0;     // 0 = auto
    private boolean forcedSleeping = false;
    private int aiBuddyShape = 0;
    private boolean aiBuddyEnabled = false;

    // 迷你 AI 仔双宠状态
    private int aiBusy = 0;
    private int aiWaiting = 0;
    private int aiDone = 0;
    private String aiLeadTool = "";
    private Runnable aiTapListener;
    private boolean visitingHere = false;
    private Runnable shakeReturnListener;
    private long lastShakeMs = 0L;

    // VSync 弹簧物理状态
    private boolean running = false;
    private long lastFrameNs = 0L;
    private float simTime = 0f;

    private float offX = 0f, offY = 0f;
    private float velX = 0f, velY = 0f;
    private float squash = 0f, squashVel = 0f;
    private float tiltDeg = 0f;
    private float ripple = -1f;
    private int rippleColor = 0xFF38BDF8;
    private float happyBoost = 0f;
    private float blushBoost = 0f;
    private float surprisedTimer = 0f;
    private float pokeTimer = 0f;
    private float cheerTimer = 0f;
    private float eatTimer = 0f;
    private float ambientTimer = 0f;

    // 视线追踪与自然眨眼
    private float gazeX = 0f, gazeY = 0f;
    private float targetGazeX = 0f, targetGazeY = 0f;
    private float gravGazeX = 0f, gravGazeY = 0f;
    private float blinkCooldown = 2.6f;
    private float blinkProgress = 0f; // 0 = 睁眼, >0 闭眼周期
    private boolean doubleBlinkQueued = false;

    // 触控与揉头抚摸识别
    private boolean touching = false;
    private boolean dragging = false;
    private boolean longPressFired = false;
    private boolean hitOnBuddy = false;
    private float downX = 0f, downY = 0f, lastMoveX = 0f;
    private float lastDir = 0f;
    private long downTime = 0L;
    private long lastTapTime = 0L;
    private int rubFlips = 0;
    private long rubWindowStart = 0L;
    private long rubCooldownUntil = 0L;
    private float rubLevel = 0f;
    private VelocityTracker vt;
    private OnPetInteractListener listener;

    private final Runnable longPressRunnable = () -> {
        if (touching && !dragging && !hitOnBuddy && rubFlips < 2) {
            longPressFired = true;
            performHapticFeedback(HapticFeedbackConstants.LONG_PRESS);
            triggerBurst("highfive");
            if (listener != null) listener.onInteract("highfive");
        }
    };

    private final Runnable singleTapRunnable = () -> {
        if (!longPressFired) {
            triggerBurst("pat");
            if (listener != null) listener.onInteract("pat");
        }
    };

    private SensorManager sensorMgr;
    private Sensor gravSensor;
    private boolean sensorActive = false;

    private final Choreographer.FrameCallback frameCb = new Choreographer.FrameCallback() {
        @Override
        public void doFrame(long frameTimeNanos) {
            if (!running) return;
            float dt = lastFrameNs == 0L ? (1f / 60f) : ((frameTimeNanos - lastFrameNs) / 1_000_000_000f);
            lastFrameNs = frameTimeNanos;
            dt = Math.max(0.004f, Math.min(0.032f, dt));
            stepPhysics(dt);
            invalidate();
            Choreographer.getInstance().postFrameCallback(this);
        }
    };

    public PetMoodOrbView(Context ctx, boolean isDark) {
        super(ctx);
        this.isDark = isDark;
        this.density = ctx.getResources().getDisplayMetrics().density;
        this.touchSlop = ViewConfiguration.get(ctx).getScaledTouchSlop();
        this.bodyColor = isDark ? 0xFFF1E2C1 : 0xFF282A32;

        rimPaint.setStyle(Paint.Style.STROKE);
        rimPaint.setStrokeWidth(Math.max(1f, 1.3f * density));

        eyePaint.setStrokeCap(Paint.Cap.ROUND);
        eyePaint.setStrokeJoin(Paint.Join.ROUND);
        eyePaint.setStrokeWidth(3.0f * density);

        mouthPaint.setStyle(Paint.Style.STROKE);
        mouthPaint.setStrokeCap(Paint.Cap.ROUND);
        mouthPaint.setStrokeJoin(Paint.Join.ROUND);
        mouthPaint.setStrokeWidth(2.4f * density);

        ringPaint.setStyle(Paint.Style.STROKE);
        ringPaint.setStrokeWidth(2.2f * density);

        propPaint.setStrokeCap(Paint.Cap.ROUND);
        propPaint.setStrokeJoin(Paint.Join.ROUND);

        try {
            sensorMgr = (SensorManager) ctx.getSystemService(Context.SENSOR_SERVICE);
            if (sensorMgr != null) {
                gravSensor = sensorMgr.getDefaultSensor(Sensor.TYPE_GRAVITY);
                if (gravSensor == null) gravSensor = sensorMgr.getDefaultSensor(Sensor.TYPE_ACCELEROMETER);
            }
        } catch (Throwable ignored) {}
    }

    public void setOnPetInteractListener(OnPetInteractListener l) {
        this.listener = l;
    }

    public void setOnAiBuddyTapListener(Runnable r) {
        this.aiTapListener = r;
    }

    public void setVisitingHere(boolean v) {
        if (this.visitingHere != v) {
            this.visitingHere = v;
            if (v) triggerBurst("highfive");
            invalidate();
        }
    }

    public boolean isVisitingHere() {
        return visitingHere;
    }

    public void setOnShakeReturnListener(Runnable r) {
        this.shakeReturnListener = r;
    }

    public void setPetState(String state) {
        this.petState = (state == null || state.isEmpty()) ? "Awake" : state;
    }

    public void setMascotAppearance(int shapeIndex, int colorRgb, boolean sleeping) {
        setFullMascotAppearance(shapeIndex, colorRgb, this.faceStyle, this.hatStyle, this.headphoneStyle,
                this.outlineColor, this.inkColor, sleeping, this.aiBuddyShape, this.aiBuddyEnabled);
    }

    public void setFullMascotAppearance(
            int shapeIndex,
            int colorRgb,
            int faceStyle,
            int hatStyle,
            int headphoneStyle,
            int outlineRgb,
            int inkRgb,
            boolean sleeping,
            int aiBuddyShape,
            boolean aiBuddyEnabled) {
        this.shapeIdx = shapeIndex;
        int rgb = colorRgb & 0x00FFFFFF;
        if (shapeIndex == 72 && (rgb == 0 || rgb == 0xF1E2C1)) {
            this.bodyColor = 0xFFD97757; // 始终校正 Clawd 为赤陶橙，避免旧缓存/默认米黄
        } else if (rgb != 0) {
            this.bodyColor = 0xFF000000 | rgb;
        } else if (shapeIndex == 72) {
            this.bodyColor = 0xFFD97757;
        } else if (shapeIndex == 95) {
            this.bodyColor = 0xFFF6F8FC;
        }
        this.faceStyle = Math.max(0, Math.min(15, faceStyle));
        this.hatStyle = Math.max(0, Math.min(6, hatStyle));
        this.headphoneStyle = Math.max(0, Math.min(4, headphoneStyle));
        this.outlineColor = outlineRgb != 0 ? (0xFF000000 | (outlineRgb & 0x00FFFFFF)) : 0;
        this.inkColor = inkRgb != 0 ? (0xFF000000 | (inkRgb & 0x00FFFFFF)) : 0;
        this.forcedSleeping = sleeping;
        this.aiBuddyShape = aiBuddyShape;
        this.aiBuddyEnabled = aiBuddyEnabled;
    }

    public void setAiFleetStatus(int busyCount, int waitingCount, int doneCount, String leadTool) {
        this.aiBusy = Math.max(0, busyCount);
        this.aiWaiting = Math.max(0, waitingCount);
        this.aiDone = Math.max(0, doneCount);
        this.aiLeadTool = leadTool == null ? "" : leadTool;
    }

    public void triggerBurst(String action) {
        float cx = getWidth() * 0.5f + offX;
        float cy = getHeight() * 0.52f + offY;
        int acc = stateAccentColor();
        ripple = 0f;
        rippleColor = acc;

        if ("heart".equals(action)) {
            happyBoost = 2.0f;
            blushBoost = 1.8f;
            velY -= 190f * density;
            squashVel += 3.0f;
            rippleColor = 0xFFFB7185;
            spawnBurst(PK_HEART, 0xFFFB7185, cx, cy - 22f * density, 7);
        } else if ("highfive".equals(action)) {
            cheerTimer = 2.1f;
            happyBoost = 2.2f;
            velY -= 250f * density;
            squashVel -= 3.8f;
            rippleColor = 0xFFFBBF24;
            spawnBurst(PK_STAR, 0xFFFBBF24, cx, cy - 16f * density, 8);
            spawnBurst(PK_SPARKLE, 0xFF38BDF8, cx, cy - 16f * density, 5);
        } else if ("feed".equals(action)) {
            eatTimer = 2.4f;
            happyBoost = 2.0f;
            blushBoost = 1.2f;
            squashVel += 3.4f;
            velY -= 110f * density;
            rippleColor = 0xFFF59E0B;
            spawnBurst(PK_CRUMB, 0xFFD97706, cx, cy - 8f * density, 6);
            spawnBurst(PK_HEART, 0xFFFB7185, cx, cy - 26f * density, 4);
        } else if ("poke".equals(action)) {
            pokeTimer = 1.4f;
            surprisedTimer = 1.1f;
            blushBoost = 1.0f;
            velX += (rng.nextBoolean() ? 1f : -1f) * 160f * density;
            squashVel += 4.2f;
            spawnBurst(PK_SPARKLE, acc, cx, cy - 14f * density, 5);
        } else if ("cheer".equals(action)) {
            cheerTimer = 2.0f;
            happyBoost = 1.8f;
            velY -= 210f * density;
            spawnBurst(PK_NOTE, 0xFFA78BFA, cx, cy - 22f * density, 6);
        } else if ("say".equals(action)) {
            happyBoost = 1.8f;
            velY -= 150f * density;
            squashVel -= 2.8f;
            spawnBurst(PK_SPARKLE, 0xFF38BDF8, cx, cy - 26f * density, 7);
            spawnBurst(PK_HEART, 0xFFFB7185, cx, cy - 28f * density, 3);
        } else if ("sleep".equals(action)) {
            squashVel += 1.6f;
            spawnBurst(PK_BUBBLE, 0xFFFBBF24, cx + 16f * density, cy - 28f * density, 3);
        } else {
            // pat
            happyBoost = 1.5f;
            blushBoost = 1.3f;
            squash = Math.min(0.24f, squash + 0.14f);
            squashVel -= 2.4f;
            spawnBurst(PK_SPARKLE, acc, cx, cy - 24f * density, 6);
        }
    }

    private void spawnBurst(int kind, int color, float x, float y, int count) {
        for (int i = 0; i < count; i++) {
            double ang = (-Math.PI * 0.14) - (Math.PI * 0.72) * (count == 1 ? 0.5 : (i / (double) (count - 1)));
            ang += (rng.nextFloat() - 0.5f) * 0.35f;
            float spd = (55f + rng.nextFloat() * 75f) * density;
            float size = (kind == PK_HEART ? (6.5f + rng.nextFloat() * 3.5f)
                    : kind == PK_STAR ? (6.0f + rng.nextFloat() * 3.5f)
                    : kind == PK_CRUMB ? (3.2f + rng.nextFloat() * 2.2f)
                    : (5.0f + rng.nextFloat() * 3.0f)) * density;
            float decay = 0.62f + rng.nextFloat() * 0.38f;
            particles.add(new Particle(
                    kind, color, x + (rng.nextFloat() - 0.5f) * 18f * density, y,
                    (float) Math.cos(ang) * spd, (float) Math.sin(ang) * spd,
                    size, decay, rng.nextFloat() * 6.28f
            ));
        }
        while (particles.size() > 36) particles.remove(0);
    }

    private void stepPhysics(float dt) {
        simTime += dt;

        // 2D 弹簧回弹（拖拽中仅跟踪手指）
        if (!dragging) {
            float k = 240f;
            float c = 14f;
            float ax = -k * offX - c * velX;
            float ay = -k * offY - c * velY;
            velX += ax * dt;
            velY += ay * dt;
            offX += velX * dt;
            offY += velY * dt;
            if (Math.abs(offX) < 0.08f && Math.abs(velX) < 0.5f) { offX = 0f; velX = 0f; }
            if (Math.abs(offY) < 0.08f && Math.abs(velY) < 0.5f) { offY = 0f; velY = 0f; }
        }

        // 体积守恒挤压拉伸弹簧
        float sk = 280f;
        float sc = 15f;
        float targetSquash = touching && !dragging ? 0.13f : (eatTimer > 0f ? (float) Math.sin(simTime * 15f) * 0.085f : 0f);
        float sa = -sk * (squash - targetSquash) - sc * squashVel;
        squashVel += sa * dt;
        squash += squashVel * dt;
        squash = Math.max(-0.24f, Math.min(0.28f, squash));

        // 倾斜角随横向位移/速度弹性跟随（对齐 PC pet.rs::follow_drag）
        float maxTilt = 20f;
        float targetTilt = Math.max(-maxTilt, Math.min(maxTilt, (offX * 0.28f - velX * 0.015f) / Math.max(0.5f, density)));
        tiltDeg += (targetTilt - tiltDeg) * Math.min(1f, dt * 14f);

        // 衰减情绪计时器
        happyBoost = Math.max(0f, happyBoost - dt);
        blushBoost = Math.max(0f, blushBoost - dt);
        surprisedTimer = Math.max(0f, surprisedTimer - dt);
        pokeTimer = Math.max(0f, pokeTimer - dt);
        cheerTimer = Math.max(0f, cheerTimer - dt);
        eatTimer = Math.max(0f, eatTimer - dt);
        rubLevel = Math.max(0f, rubLevel - dt * 0.55f);

        // 波纹
        if (ripple >= 0f) {
            ripple += dt * 1.45f;
            if (ripple > 1f) ripple = -1f;
        }

        // 视线跟随：触控优先，其次重力感应
        if (!touching) {
            targetGazeX = gravGazeX;
            targetGazeY = gravGazeY;
        }
        gazeX += (targetGazeX - gazeX) * Math.min(1f, dt * 11f);
        gazeY += (targetGazeY - gazeY) * Math.min(1f, dt * 11f);

        // 自然随机眨眼（含偶发可爱双眨）
        boolean sleeping = isSleepingNow();
        if (!sleeping && happyBoost <= 0.1f && rubLevel < 0.35f) {
            if (blinkProgress > 0f) {
                blinkProgress += dt * 6.4f;
                if (blinkProgress >= 1f) {
                    blinkProgress = 0f;
                    if (doubleBlinkQueued) {
                        doubleBlinkQueued = false;
                        blinkCooldown = 0.16f;
                    } else {
                        blinkCooldown = 2.6f + rng.nextFloat() * 2.8f;
                        doubleBlinkQueued = rng.nextFloat() < 0.24f;
                    }
                }
            } else {
                blinkCooldown -= dt;
                if (blinkCooldown <= 0f) blinkProgress = 0.001f;
            }
        } else {
            blinkProgress = 0f;
        }

        // 状态环境粒子（听歌音符 / 睡梦泡泡）
        ambientTimer += dt;
        float cx = getWidth() * 0.5f + offX;
        float cy = getHeight() * 0.52f + offY;
        if (getWidth() > 0) {
            if ("Music".equals(petState) && ambientTimer >= 1.15f) {
                ambientTimer = 0f;
                particles.add(new Particle(PK_NOTE, 0xFFA78BFA,
                        cx + 38f * density, cy - 20f * density,
                        (10f + rng.nextFloat() * 14f) * density, -36f * density,
                        7.5f * density, 0.52f, rng.nextFloat() * 6.28f));
            } else if (sleeping && ambientTimer >= 1.15f) {
                ambientTimer = 0f;
                particles.add(new Particle(PK_BUBBLE, 0xFFA5B4FC,
                        cx + 28f * density, cy - 22f * density,
                        (7f + rng.nextFloat() * 8f) * density, -28f * density,
                        8.5f * density + rng.nextFloat() * 4.5f * density, 0.44f, rng.nextFloat() * 6.28f));
            }
        }

        // 更新所有粒子
        Iterator<Particle> it = particles.iterator();
        while (it.hasNext()) {
            Particle p = it.next();
            p.life -= p.decay * dt;
            if (p.life <= 0f) {
                it.remove();
                continue;
            }
            p.x += (p.vx + (float) Math.sin(simTime * 3.6f + p.phase) * 14f * density) * dt;
            p.y += p.vy * dt;
            if (p.kind == PK_CRUMB) {
                p.vy += 260f * density * dt;
            } else {
                p.vx *= 0.985f;
                p.vy -= 18f * density * dt;
            }
            p.rot += p.vrot * dt;
        }
    }

    private boolean isSleepingNow() {
        return forcedSleeping || "Sleeping".equals(petState) || "Dozing".equals(petState);
    }

    private int stateAccentColor() {
        if (isSleepingNow()) return 0xFFF59E0B;
        switch (petState) {
            case "Happy":
            case "Satisfied": return 0xFF34D399;
            case "Focused": return 0xFF3B82F6;
            case "Music": return 0xFFA78BFA;
            case "Worried": return 0xFFF87171;
            default: return 0xFF38BDF8;
        }
    }

    @Override
    protected void onAttachedToWindow() {
        super.onAttachedToWindow();
        running = true;
        lastFrameNs = 0L;
        Choreographer.getInstance().removeFrameCallback(frameCb);
        Choreographer.getInstance().postFrameCallback(frameCb);
        if (sensorMgr != null && gravSensor != null && !sensorActive) {
            try {
                sensorMgr.registerListener(this, gravSensor, SensorManager.SENSOR_DELAY_UI);
                sensorActive = true;
            } catch (Throwable ignored) {}
        }
    }

    @Override
    protected void onDetachedFromWindow() {
        running = false;
        Choreographer.getInstance().removeFrameCallback(frameCb);
        removeCallbacks(longPressRunnable);
        removeCallbacks(singleTapRunnable);
        if (sensorMgr != null && sensorActive) {
            try { sensorMgr.unregisterListener(this); } catch (Throwable ignored) {}
            sensorActive = false;
        }
        if (vt != null) {
            vt.recycle();
            vt = null;
        }
        super.onDetachedFromWindow();
    }

    @Override
    public void onSensorChanged(SensorEvent event) {
        if (event == null || event.values == null || event.values.length < 3) return;
        float x = event.values[0], y = event.values[1], z = event.values[2];
        float gx = -x / 9.8f;
        float gy = y / 9.8f;
        gravGazeX = Math.max(-1f, Math.min(1f, gx * 1.45f));
        gravGazeY = Math.max(-1f, Math.min(1f, (gy - 0.35f) * 1.25f));
        float mag = (float) Math.sqrt(x * x + y * y + z * z);
        if (mag > 16.5f) {
            long now = System.currentTimeMillis();
            if (now - lastShakeMs > 1800L) {
                lastShakeMs = now;
                performHapticFeedback(HapticFeedbackConstants.LONG_PRESS);
                triggerBurst("highfive");
                if (visitingHere && shakeReturnListener != null) {
                    shakeReturnListener.run();
                }
            }
        }
    }

    @Override
    public void onAccuracyChanged(Sensor sensor, int accuracy) {}

    @Override
    public boolean onTouchEvent(MotionEvent ev) {
        int act = ev.getActionMasked();
        float x = ev.getX();
        float y = ev.getY();
        long now = System.currentTimeMillis();

        if (vt == null) vt = VelocityTracker.obtain();
        vt.addMovement(ev);

        float cx = getWidth() * 0.5f;
        float cy = getHeight() * 0.52f;

        if (act == MotionEvent.ACTION_DOWN) {
            if (getParent() != null) getParent().requestDisallowInterceptTouchEvent(true);
            touching = true;
            dragging = false;
            longPressFired = false;
            hitOnBuddy = (aiBusy + aiWaiting + aiDone) > 0 && buddyHit.contains(x, y);
            downX = lastMoveX = x;
            downY = y;
            downTime = now;
            lastDir = 0f;
            updatePointerGaze(x - cx, y - cy);
            if (!hitOnBuddy) {
                performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
                removeCallbacks(longPressRunnable);
                postDelayed(longPressRunnable, 480L);
            }
            return true;
        } else if (act == MotionEvent.ACTION_MOVE) {
            if (hitOnBuddy) return true;
            updatePointerGaze(x - cx, y - cy);
            float dxTotal = x - downX;
            float dyTotal = y - downY;
            float distFromCenter = (float) Math.hypot(x - cx, y - cy);
            float dxStep = x - lastMoveX;

            // 连续揉头检测（左右往复小幅度移动且靠近角色区域）
            if (!dragging && distFromCenter < 76f * density && Math.abs(dxStep) > 4.5f * density) {
                float dir = dxStep > 0 ? 1f : -1f;
                lastMoveX = x;
                if (lastDir != 0f && dir != lastDir) {
                    removeCallbacks(longPressRunnable);
                    if (now - rubWindowStart > 1300L) {
                        rubFlips = 1;
                        rubWindowStart = now;
                    } else {
                        rubFlips++;
                    }
                    rubLevel = Math.min(1f, rubLevel + 0.34f);
                    blushBoost = Math.max(blushBoost, 0.9f);
                    performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
                    spawnBurst(rubFlips >= 4 ? PK_HEART : PK_SPARKLE,
                            rubFlips >= 4 ? 0xFFFB7185 : 0xFFFDE68A,
                            cx + offX, cy + offY - 36f * density, 2);
                    if (now > rubCooldownUntil) {
                        if (rubFlips == 3) {
                            happyBoost = Math.max(happyBoost, 1.8f);
                            if (listener != null) listener.onInteract("pat");
                        } else if (rubFlips >= 6) {
                            rubFlips = 0;
                            rubCooldownUntil = now + 2200L;
                            triggerBurst("heart");
                            if (listener != null) listener.onInteract("heart");
                        }
                    }
                } else if (lastDir == 0f) {
                    rubWindowStart = now;
                }
                lastDir = dir;
            }

            // 超出揉头范围开始弹性拖拽拉扯
            if (!dragging && Math.hypot(dxTotal, dyTotal) > touchSlop * 2.1f && rubFlips < 2) {
                dragging = true;
                removeCallbacks(longPressRunnable);
            }
            if (dragging) {
                float maxPull = 46f * density;
                float rawX = dxTotal;
                float rawY = dyTotal;
                float mag = (float) Math.hypot(rawX, rawY);
                if (mag > 0.01f) {
                    float eased = maxPull * (float) Math.tanh(mag / (maxPull * 1.15f));
                    offX = (rawX / mag) * eased;
                    offY = (rawY / mag) * eased;
                    squash = Math.max(-0.18f, Math.min(0.20f, (Math.abs(offX) - Math.abs(offY)) / (maxPull * 2.6f)));
                }
                surprisedTimer = 0.25f;
            }
            return true;
        } else if (act == MotionEvent.ACTION_UP || act == MotionEvent.ACTION_CANCEL) {
            touching = false;
            removeCallbacks(longPressRunnable);

            if (hitOnBuddy) {
                hitOnBuddy = false;
                if (act == MotionEvent.ACTION_UP && Math.hypot(x - downX, y - downY) < touchSlop * 1.5f) {
                    performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
                    if (aiTapListener != null) aiTapListener.run();
                }
                return true;
            }

            if (dragging) {
                vt.computeCurrentVelocity(1000);
                velX = Math.max(-900f * density, Math.min(900f * density, vt.getXVelocity() * 0.42f));
                velY = Math.max(-900f * density, Math.min(900f * density, vt.getYVelocity() * 0.42f));
                float flingSpeed = (float) Math.hypot(velX, velY);
                squashVel -= 2.8f;
                if (flingSpeed > 420f * density && act == MotionEvent.ACTION_UP) {
                    triggerBurst("poke");
                    if (listener != null) listener.onInteract("poke");
                }
                dragging = false;
            } else if (act == MotionEvent.ACTION_UP && !longPressFired && rubFlips < 2) {
                if (now - lastTapTime < 260L) {
                    removeCallbacks(singleTapRunnable);
                    lastTapTime = 0L;
                    triggerBurst("heart");
                    if (listener != null) listener.onInteract("heart");
                } else {
                    lastTapTime = now;
                    removeCallbacks(singleTapRunnable);
                    postDelayed(singleTapRunnable, 240L);
                }
            }
            rubFlips = 0;
            lastDir = 0f;
            if (vt != null) {
                vt.recycle();
                vt = null;
            }
            return true;
        }
        return true;
    }

    private void updatePointerGaze(float dx, float dy) {
        float scale = (float) Math.sqrt(dx * dx + dy * dy + (68f * density) * (68f * density));
        targetGazeX = Math.max(-1f, Math.min(1f, (dx / scale) * 1.6f));
        targetGazeY = Math.max(-1f, Math.min(1f, (dy / scale) * 1.35f));
    }

    @Override
    protected void onDraw(Canvas canvas) {
        int w = getWidth(), h = getHeight();
        if (w <= 0 || h <= 0) return;

        float cx = w * 0.5f;
        float cy = h * 0.52f;
        int acc = stateAccentColor();
        boolean sleeping = isSleepingNow();
        boolean happy = happyBoost > 0f || rubLevel > 0.35f || "Happy".equals(petState) || "Satisfied".equals(petState);
        boolean cheering = cheerTimer > 0f;

        // 1) 环境呼吸光晕
        float breathAmp = sleeping ? 0.025f : ("Music".equals(petState) ? 0.065f : 0.04f);
        float breathFreq = sleeping ? 1.5f : ("Music".equals(petState) ? 4.4f : 2.3f);
        float breath = (float) Math.sin(simTime * breathFreq) * breathAmp;
        float auraR = Math.min(w, h) * (0.44f + (happy ? 0.05f : 0f)) * (1f + breath * 1.2f);
        auraPaint.setShader(new RadialGradient(
                cx + offX * 0.45f, cy + offY * 0.45f, Math.max(1f, auraR),
                new int[]{Color.argb(isDark ? 98 : 62, Color.red(acc), Color.green(acc), Color.blue(acc)), Color.TRANSPARENT},
                new float[]{0f, 1f}, Shader.TileMode.CLAMP
        ));
        canvas.drawCircle(cx + offX * 0.45f, cy + offY * 0.45f, auraR, auraPaint);

        // 旅居金色光环与小行李箱矢量徽标
        if (visitingHere) {
            float vr = 56f * density + (float) Math.sin(simTime * 3.0f) * 3.0f * density;
            ringPaint.setColor(Color.argb(150, 250, 204, 21));
            canvas.drawCircle(cx + offX * 0.45f, cy + offY * 0.45f, vr, ringPaint);
            float lx = cx + offX + 46f * density;
            float ly = cy + offY + 26f * density;
            propPaint.setStyle(Paint.Style.FILL);
            propPaint.setColor(0xFFF59E0B);
            oval.set(lx - 9f * density, ly - 7f * density, lx + 9f * density, ly + 7f * density);
            canvas.drawRoundRect(oval, 3f * density, 3f * density, propPaint);
            propPaint.setStyle(Paint.Style.STROKE);
            propPaint.setStrokeWidth(1.6f * density);
            propPaint.setColor(0xFFFDE68A);
            oval.set(lx - 4f * density, ly - 11f * density, lx + 4f * density, ly - 6f * density);
            canvas.drawRoundRect(oval, 2f * density, 2f * density, propPaint);
        }

        // 专注同心圆光环
        if ("Focused".equals(petState) && !sleeping) {
            float fr = 58f * density + (float) Math.sin(simTime * 2.1f) * 3.5f * density;
            ringPaint.setColor(Color.argb(isDark ? 85 : 70, Color.red(acc), Color.green(acc), Color.blue(acc)));
            canvas.drawCircle(cx + offX * 0.4f, cy + offY * 0.4f, fr, ringPaint);
        }

        // 互动扩散波纹
        if (ripple >= 0f) {
            float rr = (36f + 62f * ripple) * density;
            ringPaint.setColor(Color.argb(Math.round((1f - ripple) * 190),
                    Color.red(rippleColor), Color.green(rippleColor), Color.blue(rippleColor)));
            canvas.drawCircle(cx + offX * 0.6f, cy + offY * 0.6f, rr, ringPaint);
        }

        // 2) 动态地面投影（跳起/拖动越远，影子越淡越小）
        float floatBob = sleeping
                ? (float) Math.sin(simTime * 1.5f) * 1.8f * density
                : (float) Math.sin(simTime * (cheering ? 9.0f : ("Music".equals(petState) ? 4.4f : 2.3f))) * (cheering ? 6.5f : 3.4f) * density;
        float petX = cx + offX;
        float petY = cy + offY + floatBob;
        float lift = Math.max(0f, (cy - petY) / (36f * density));
        float shadowScale = Math.max(0.55f, 1f - lift * 0.35f + squash * 0.45f);
        float shRx = 42f * density * shadowScale;
        float shRy = 7.5f * density * shadowScale;
        float shY = cy + 50f * density;
        shadowPaint.setColor(Color.argb(Math.round((isDark ? 105 : 44) * Math.max(0.35f, 1f - lift * 0.45f)), 0, 0, 0));
        oval.set(cx + offX * 0.72f - shRx, shY - shRy, cx + offX * 0.72f + shRx, shY + shRy);
        canvas.drawOval(oval, shadowPaint);

        // 3) 绘制主角色（体积守恒挤压拉伸 + 旋转倾角）
        float sx = (1f + squash + breath * 0.65f);
        float sy = Math.max(0.76f, Math.min(1.32f, 1f / (1f + squash) - breath * 0.35f));
        float r = 41f * density;

        canvas.save();
        canvas.translate(petX, petY);
        canvas.rotate(tiltDeg);
        canvas.scale(sx, sy);

        if (shapeIdx == 72) {
            drawClawdCrab(canvas, r, sleeping, happy, cheering);
            if ((headphoneStyle > 0 || ("Music".equals(petState) && !sleeping)) && !sleeping) {
                drawHeadphones(canvas, r, false);
            }
            if (hatStyle > 0) {
                drawCustomHat(canvas, r, -r * 0.44f, r * 0.68f);
            }
        } else if (shapeIdx == 95) {
            drawOllamaLlama(canvas, r, sleeping, happy, cheering);
            if ("Music".equals(petState) && !sleeping) {
                drawHeadphones(canvas, r, true);
            }
            if (hatStyle > 0) {
                drawCustomHat(canvas, r, -r * 0.46f, r * 0.54f);
            }
        } else {
            drawStandardMascot(canvas, r, sleeping, happy, cheering);
        }

        // 担心汗滴
        if ("Worried".equals(petState) && !sleeping) {
            drawSweatDrop(canvas, r * 0.62f, -r * 0.45f, 5.5f * density);
        }

        canvas.restore();

        // 5) 迷你 AI 仔双宠（启用双宠或有活跃 AI 任务时出现在右下角）
        if (aiBuddyEnabled || (aiBusy + aiWaiting + aiDone) > 0) {
            drawMiniAiBuddy(canvas, w, h);
        }

        // 6) 纯矢量粒子（心形 / 四芒星 / 五角星 / 音符 / 泡泡 / 饼干碎）
        drawParticles(canvas);
    }

    private void drawStandardMascot(Canvas canvas, float r, boolean sleeping, boolean happy, boolean cheering) {
        buildShapePath(bodyPath, shapeIdx, r);
        bodyPaint.setStyle(Paint.Style.FILL);
        bodyPaint.setColor(bodyColor);
        canvas.drawPath(bodyPath, bodyPaint);

        // 立体柔光高光与底部阴影层次
        canvas.save();
        canvas.clipPath(bodyPath);
        glossPaint.setShader(new RadialGradient(
                -r * 0.30f, -r * 0.36f, r * 1.15f,
                new int[]{0x52FFFFFF, 0x00FFFFFF},
                new float[]{0f, 1f}, Shader.TileMode.CLAMP
        ));
        canvas.drawRect(-r * 1.3f, -r * 1.3f, r * 1.3f, r * 1.3f, glossPaint);
        glossPaint.setShader(new LinearGradient(
                0f, -r * 0.2f, 0f, r * 1.1f,
                new int[]{0x00000000, 0x26000000},
                new float[]{0f, 1f}, Shader.TileMode.CLAMP
        ));
        canvas.drawRect(-r * 1.3f, -r * 1.3f, r * 1.3f, r * 1.3f, glossPaint);
        canvas.restore();

        // 细腻边缘轮廓（跟随自定义描边色）
        int bodyLuma = luma(bodyColor);
        rimPaint.setColor(outlineColor != 0 ? outlineColor : (bodyLuma > 130 ? 0x22000000 : 0x38FFFFFF));
        rimPaint.setStrokeWidth(Math.max(1f, (outlineColor != 0 ? 2.1f : 1.3f) * density));
        canvas.drawPath(bodyPath, rimPaint);

        // 耳机道具（听歌态）
        if ("Music".equals(petState) && !sleeping) {
            drawHeadphones(canvas, r, shapeIdx == 52 || shapeIdx == 54);
        }
        // 帽子道具（同步 PC 端 1..6）
        if (hatStyle > 0) {
            drawCustomHat(canvas, r, -r * (shapeIdx == 10 ? 0.96f : (shapeIdx == 7 ? 0.72f : 0.80f)), r * 0.72f);
        }

        // 4) 五官（同步自定义墨色或自动对比度）+ 眼神追踪 + 腮红 + 16 种脸型风格
        int ink = inkColor != 0 ? inkColor : (bodyLuma > 138 ? 0xFF151922 : 0xFFF8FAFC);
        float gx = gazeX * 5.2f * density;
        float gy = gazeY * 3.2f * density;
        float ex = 15.0f * density;
        float ey = -3.0f * density;

        // 柔光腮红
        float blushAlpha = happy ? 115f : (blushBoost > 0f ? 95f : (rubLevel * 120f));
        if (blushAlpha > 6f || "Satisfied".equals(petState)) {
            int ba = Math.max(0, Math.min(155, Math.round(Math.max(blushAlpha, "Satisfied".equals(petState) ? 75f : 0f))));
            cheekPaint.setShader(new RadialGradient(
                    -ex - 7f * density + gx * 0.45f, ey + 11f * density + gy * 0.45f, 9f * density,
                    new int[]{Color.argb(ba, 255, 107, 138), 0x00FF6B8A},
                    new float[]{0f, 1f}, Shader.TileMode.CLAMP
            ));
            canvas.drawCircle(-ex - 7f * density + gx * 0.45f, ey + 11f * density + gy * 0.45f, 9f * density, cheekPaint);
            cheekPaint.setShader(new RadialGradient(
                    ex + 7f * density + gx * 0.45f, ey + 11f * density + gy * 0.45f, 9f * density,
                    new int[]{Color.argb(ba, 255, 107, 138), 0x00FF6B8A},
                    new float[]{0f, 1f}, Shader.TileMode.CLAMP
            ));
            canvas.drawCircle(ex + 7f * density + gx * 0.45f, ey + 11f * density + gy * 0.45f, 9f * density, cheekPaint);
        }

        boolean eyeClosedBlink = blinkProgress > 0.18f && blinkProgress < 0.82f;
        eyePaint.setColor(ink);
        mouthPaint.setColor(ink);

        if (sleeping) {
            drawSleepingEyes(canvas, ex, ey, gx * 0.25f, gy * 0.25f);
            drawSmallO(canvas, 0f, ey + 11f * density, 2.2f * density);
        } else if (surprisedTimer > 0f && !happy) {
            eyePaint.setStyle(Paint.Style.FILL);
            canvas.drawCircle(-ex + gx, ey + gy, 5.4f * density, eyePaint);
            canvas.drawCircle(ex + gx, ey + gy, 5.4f * density, eyePaint);
            eyeHighlightPaint.setColor(bodyLuma > 138 ? Color.WHITE : 0xFF0F172A);
            canvas.drawCircle(-ex + gx - 1.6f * density, ey + gy - 1.7f * density, 1.8f * density, eyeHighlightPaint);
            canvas.drawCircle(ex + gx - 1.6f * density, ey + gy - 1.7f * density, 1.8f * density, eyeHighlightPaint);
            drawSmallO(canvas, gx * 0.55f, ey + 12f * density + gy * 0.45f, 3.2f * density);
        } else if (happy || cheering || eatTimer > 0f) {
            drawHappyArcEyes(canvas, ex + gx * 0.15f, ey + gy * 0.5f, gx * 0.45f);
            if (eatTimer > 0f) {
                float chomp = 1.6f + Math.abs((float) Math.sin(simTime * 15f)) * 2.6f;
                drawSmallO(canvas, gx * 0.5f, ey + 11.5f * density + gy * 0.45f, chomp * density);
            } else {
                drawCuteSmile(canvas, gx * 0.5f, ey + 9.5f * density + gy * 0.45f, 7.5f * density, true);
            }
        } else if (eyeClosedBlink) {
            eyePaint.setStyle(Paint.Style.STROKE);
            float lex = -ex + gx * 0.6f, rex = ex + gx * 0.6f, bey = ey + gy * 0.6f;
            canvas.drawLine(lex - 5f * density, bey, lex + 5f * density, bey, eyePaint);
            canvas.drawLine(rex - 5f * density, bey, rex + 5f * density, bey, eyePaint);
            drawCuteSmile(canvas, gx * 0.5f, ey + 9.5f * density + gy * 0.45f, 5.5f * density, false);
        } else {
            drawFaceByStyle(canvas, ex, ey, gx, gy, ink, bodyLuma);
            if ("Worried".equals(petState)) {
                drawWorriedMouth(canvas, gx * 0.5f, ey + 11f * density + gy * 0.45f);
            } else if (faceStyle == 10) {
                drawCuteSmile(canvas, gx * 0.5f, ey + 10.5f * density + gy * 0.45f, 9.2f * density, true);
            } else {
                drawCuteSmile(canvas, gx * 0.5f, ey + 9.5f * density + gy * 0.45f, 5.8f * density, false);
            }
        }
    }

    private void drawFaceByStyle(Canvas canvas, float ex, float ey, float gx, float gy, int ink, int bodyLuma) {
        int hi = bodyLuma > 138 ? Color.WHITE : 0xFF334155;
        eyePaint.setColor(ink);
        eyeHighlightPaint.setColor(hi);
        switch (faceStyle) {
            case 1: // Capsule 竖胶囊眼
                eyePaint.setStyle(Paint.Style.FILL);
                oval.set(-ex + gx - 3.2f * density, ey + gy - 6.8f * density, -ex + gx + 3.2f * density, ey + gy + 6.8f * density);
                canvas.drawRoundRect(oval, 3.2f * density, 3.2f * density, eyePaint);
                oval.set(ex + gx - 3.2f * density, ey + gy - 6.8f * density, ex + gx + 3.2f * density, ey + gy + 6.8f * density);
                canvas.drawRoundRect(oval, 3.2f * density, 3.2f * density, eyePaint);
                break;
            case 2: // Eyes 豆豆圆眼
                eyePaint.setStyle(Paint.Style.FILL);
                canvas.drawCircle(-ex + gx, ey + gy, 3.8f * density, eyePaint);
                canvas.drawCircle(ex + gx, ey + gy, 3.8f * density, eyePaint);
                break;
            case 3: // Line 线条眼
                eyePaint.setStyle(Paint.Style.STROKE);
                eyePaint.setStrokeWidth(2.8f * density);
                canvas.drawLine(-ex + gx - 4.8f * density, ey + gy, -ex + gx + 4.8f * density, ey + gy, eyePaint);
                canvas.drawLine(ex + gx - 4.8f * density, ey + gy, ex + gx + 4.8f * density, ey + gy, eyePaint);
                break;
            case 5: // Brow 浓眉
                eyePaint.setStyle(Paint.Style.FILL);
                canvas.drawCircle(-ex + gx, ey + gy + 1.2f * density, 4.1f * density, eyePaint);
                canvas.drawCircle(ex + gx, ey + gy + 1.2f * density, 4.1f * density, eyePaint);
                eyePaint.setStyle(Paint.Style.STROKE);
                eyePaint.setStrokeWidth(2.6f * density);
                canvas.drawLine(-ex + gx - 5.2f * density, ey + gy - 6.4f * density, -ex + gx + 4.6f * density, ey + gy - 4.8f * density, eyePaint);
                canvas.drawLine(ex + gx - 4.6f * density, ey + gy - 4.8f * density, ex + gx + 5.2f * density, ey + gy - 6.4f * density, eyePaint);
                break;
            case 6: // Sparkle 闪亮星眼
                eyePaint.setStyle(Paint.Style.FILL);
                for (float sx : new float[]{-ex + gx, ex + gx}) {
                    scratchPath.reset();
                    float s = 5.8f * density;
                    scratchPath.moveTo(sx, ey + gy - s);
                    scratchPath.quadTo(sx, ey + gy, sx + s * 0.85f, ey + gy);
                    scratchPath.quadTo(sx, ey + gy, sx, ey + gy + s);
                    scratchPath.quadTo(sx, ey + gy, sx - s * 0.85f, ey + gy);
                    scratchPath.close();
                    canvas.drawPath(scratchPath, eyePaint);
                }
                break;
            case 8: // Shades 酷酷墨镜
                eyePaint.setStyle(Paint.Style.FILL);
                oval.set(-ex + gx - 8.5f * density, ey + gy - 4.8f * density, -ex + gx + 7.2f * density, ey + gy + 5.4f * density);
                canvas.drawRoundRect(oval, 3.2f * density, 3.2f * density, eyePaint);
                oval.set(ex + gx - 7.2f * density, ey + gy - 4.8f * density, ex + gx + 8.5f * density, ey + gy + 5.4f * density);
                canvas.drawRoundRect(oval, 3.2f * density, 3.2f * density, eyePaint);
                eyePaint.setStyle(Paint.Style.STROKE);
                eyePaint.setStrokeWidth(2.6f * density);
                canvas.drawLine(-ex + gx + 6f * density, ey + gy - 2f * density, ex + gx - 6f * density, ey + gy - 2f * density, eyePaint);
                eyeHighlightPaint.setColor(0x55FFFFFF);
                canvas.drawLine(-ex + gx - 4f * density, ey + gy - 2.5f * density, -ex + gx + 1f * density, ey + gy + 2f * density, eyeHighlightPaint);
                break;
            case 9: // Droopy 半睁慵懒眼
                eyePaint.setStyle(Paint.Style.FILL);
                oval.set(-ex + gx - 4.8f * density, ey + gy - 1.5f * density, -ex + gx + 4.8f * density, ey + gy + 5.0f * density);
                canvas.drawArc(oval, 0f, 180f, true, eyePaint);
                oval.set(ex + gx - 4.8f * density, ey + gy - 1.5f * density, ex + gx + 4.8f * density, ey + gy + 5.0f * density);
                canvas.drawArc(oval, 0f, 180f, true, eyePaint);
                break;
            case 14: // Specs 圆框眼镜
                eyePaint.setStyle(Paint.Style.FILL);
                canvas.drawCircle(-ex + gx, ey + gy, 3.2f * density, eyePaint);
                canvas.drawCircle(ex + gx, ey + gy, 3.2f * density, eyePaint);
                eyePaint.setStyle(Paint.Style.STROKE);
                eyePaint.setStrokeWidth(2.0f * density);
                canvas.drawCircle(-ex + gx, ey + gy, 7.6f * density, eyePaint);
                canvas.drawCircle(ex + gx, ey + gy, 7.6f * density, eyePaint);
                canvas.drawLine(-ex + gx + 7.6f * density, ey + gy, ex + gx - 7.6f * density, ey + gy, eyePaint);
                break;
            case 4: // Glossy 水汪汪大眼
                eyePaint.setStyle(Paint.Style.FILL);
                canvas.drawCircle(-ex + gx, ey + gy, 5.8f * density, eyePaint);
                canvas.drawCircle(ex + gx, ey + gy, 5.8f * density, eyePaint);
                canvas.drawCircle(-ex + gx - 1.8f * density, ey + gy - 2.0f * density, 2.2f * density, eyeHighlightPaint);
                canvas.drawCircle(ex + gx - 1.8f * density, ey + gy - 2.0f * density, 2.2f * density, eyeHighlightPaint);
                canvas.drawCircle(-ex + gx + 1.8f * density, ey + gy + 1.8f * density, 1.0f * density, eyeHighlightPaint);
                canvas.drawCircle(ex + gx + 1.8f * density, ey + gy + 1.8f * density, 1.0f * density, eyeHighlightPaint);
                break;
            default: // Cute 萌脸 / 其他
                eyePaint.setStyle(Paint.Style.FILL);
                float erX = 4.4f * density;
                float erY = ("Focused".equals(petState) ? 4.8f : 5.4f) * density;
                oval.set(-ex + gx - erX, ey + gy - erY, -ex + gx + erX, ey + gy + erY);
                canvas.drawOval(oval, eyePaint);
                oval.set(ex + gx - erX, ey + gy - erY, ex + gx + erX, ey + gy + erY);
                canvas.drawOval(oval, eyePaint);
                canvas.drawCircle(-ex + gx - 1.4f * density, ey + gy - 1.8f * density, 1.55f * density, eyeHighlightPaint);
                canvas.drawCircle(ex + gx - 1.4f * density, ey + gy - 1.8f * density, 1.55f * density, eyeHighlightPaint);
                break;
        }
    }

    /** 1:1 复刻 PC 端 Claude Code 像素小螃蟹（Clawd，shape == 72，严格对齐 aora_face.rs:2550-2690）。 */
    private void drawClawdCrab(Canvas canvas, float r, boolean sleeping, boolean happy, boolean cheering) {
        float u = r * 0.175f;
        float rp = Math.max(1.1f, u * 0.22f);
        int rgb = bodyColor & 0x00FFFFFF;
        int baseCol = (rgb != 0 && rgb != 0xF1E2C1) ? (0xFF000000 | rgb) : 0xFFD97757;
        int hiCol = mixRgb(baseCol, Color.WHITE, 0.22f);
        int shCol = mixRgb(baseCol, Color.BLACK, 0.18f);
        int legCol = mixRgb(baseCol, Color.BLACK, 0.10f);
        int eyeCol = inkColor != 0 ? inkColor : (luma(baseCol) < 55 ? 0xFFF5F7FC : 0xFF1C1816);

        float bw = 9.4f * u;
        float bh = 5.6f * u;
        float bodyX0 = -bw * 0.5f;
        float bodyY0 = -bh * 0.5f;

        boolean dancing = "Music".equals(petState) && !sleeping;
        boolean working = "Focused".equals(petState) && !sleeping;
        float t = simTime;
        float lArmDy = sleeping ? 0.55f * u
                : cheering ? (-1.25f * u + (float) Math.sin(t * 8.5f) * 0.35f * u)
                : dancing ? (-0.95f * u + (float) Math.sin(t * 7.8f) * 0.85f * u)
                : working ? (-0.35f * u + (float) Math.sin(t * 14f) * 0.65f * u)
                : (float) Math.sin(t * 3.0f) * 0.25f * u;
        float rArmDy = sleeping ? 0.55f * u
                : cheering ? (-1.25f * u - (float) Math.sin(t * 8.5f) * 0.35f * u)
                : dancing ? (-0.95f * u - (float) Math.sin(t * 7.8f) * 0.85f * u)
                : working ? (-0.35f * u - (float) Math.sin(t * 14f) * 0.65f * u)
                : -(float) Math.sin(t * 3.0f) * 0.25f * u;

        bodyPaint.setStyle(Paint.Style.FILL);

        // 1) 底部 4 条标志性像素小腿（精确坐标 -3.45, -1.45, 1.45, 3.45）
        float legW = 1.15f * u;
        float legH = sleeping ? 0.95f * u : 1.95f * u;
        float[] legXs = new float[]{-3.45f, -1.45f, 1.45f, 3.45f};
        float walkSpeed = dancing ? 12f : (working ? 13.5f : (cheering ? 9f : (sleeping ? 0f : 3.2f)));
        float walkAmp = dancing ? 0.95f * u : (working ? 0.72f * u : (cheering ? 0.65f * u : (sleeping ? 0f : (dragging ? 0.65f * u : 0.16f * u))));
        bodyPaint.setColor(legCol);
        for (int i = 0; i < 4; i++) {
            float phase = t * walkSpeed + i * (float) (Math.PI * 0.55);
            float lift = walkAmp > 0f ? Math.max(0f, (float) Math.sin(phase)) * walkAmp : 0f;
            float strideX = (dancing || working || dragging) ? (float) Math.cos(phase) * (walkAmp * 0.35f) : 0f;
            float lx = legXs[i] * u - legW * 0.5f + strideX;
            float ly = bodyY0 + bh - 0.18f * u - lift;
            oval.set(lx, ly, lx + legW, ly + legH);
            canvas.drawRoundRect(oval, rp, rp, bodyPaint);
            if (outlineColor != 0) {
                rimPaint.setColor(outlineColor);
                rimPaint.setStrokeWidth(Math.max(0.8f, 0.45f * u));
                canvas.drawRoundRect(oval, rp, rp, rimPaint);
            }
        }

        // 2) 左右外伸像素小钳子（与身体同色 baseCol）
        float clawW = 1.55f * u;
        float clawH = 1.85f * u;
        float lClawX = bodyX0 - clawW + 0.15f * u;
        float lClawY = -clawH * 0.5f + lArmDy;
        float rClawX = bodyX0 + bw - 0.15f * u;
        float rClawY = -clawH * 0.5f + rArmDy;
        bodyPaint.setColor(baseCol);
        oval.set(lClawX, lClawY, lClawX + clawW, lClawY + clawH);
        canvas.drawRoundRect(oval, rp, rp, bodyPaint);
        oval.set(rClawX, rClawY, rClawX + clawW, rClawY + clawH);
        canvas.drawRoundRect(oval, rp, rp, bodyPaint);
        if (outlineColor != 0) {
            rimPaint.setColor(outlineColor);
            rimPaint.setStrokeWidth(Math.max(0.8f, 0.5f * u));
            oval.set(lClawX, lClawY, lClawX + clawW, lClawY + clawH);
            canvas.drawRoundRect(oval, rp, rp, rimPaint);
            oval.set(rClawX, rClawY, rClawX + clawW, rClawY + clawH);
            canvas.drawRoundRect(oval, rp, rp, rimPaint);
        }

        // 3) 方块主体 + 纤细顶高光条/底阴影条（严格匹配 PC）
        oval.set(bodyX0, bodyY0, bodyX0 + bw, bodyY0 + bh);
        bodyPaint.setColor(baseCol);
        canvas.drawRoundRect(oval, rp * 1.4f, rp * 1.4f, bodyPaint);

        oval.set(bodyX0 + 0.45f * u, bodyY0 + 0.22f * u, bodyX0 + bw - 0.45f * u, bodyY0 + 0.87f * u);
        bodyPaint.setColor(hiCol);
        canvas.drawRoundRect(oval, rp, rp, bodyPaint);

        oval.set(bodyX0 + 0.35f * u, bodyY0 + bh - 0.72f * u, bodyX0 + bw - 0.35f * u, bodyY0 + bh - 0.14f * u);
        bodyPaint.setColor(shCol);
        canvas.drawRoundRect(oval, rp, rp, bodyPaint);

        if (outlineColor != 0) {
            rimPaint.setColor(outlineColor);
            rimPaint.setStrokeWidth(Math.max(1.0f, 0.6f * u));
            oval.set(bodyX0, bodyY0, bodyX0 + bw, bodyY0 + bh);
            canvas.drawRoundRect(oval, rp * 1.4f, rp * 1.4f, rimPaint);
        }

        // 4) 像素五官（`> <` 眯眯笑眼 / `- -` 打盹 / 方块眼）
        float gx = Math.max(-0.9f * u, Math.min(0.9f * u, gazeX * 0.45f * u));
        float gy = Math.max(-0.55f * u, Math.min(0.55f * u, gazeY * 0.32f * u));
        float eyeY = -0.42f * u + gy;
        float eyeDx = 2.55f * u;
        boolean blink = blinkProgress > 0.18f && blinkProgress < 0.82f;
        eyePaint.setColor(eyeCol);

        if (happy || cheering) {
            float sw = Math.max(1.3f, 0.72f * u);
            float h = 0.78f * u;
            float w = 0.92f * u;
            eyePaint.setStyle(Paint.Style.STROKE);
            eyePaint.setStrokeWidth(sw);
            scratchPath.reset();
            float lx = -eyeDx + gx;
            scratchPath.moveTo(lx - w * 0.5f, eyeY - h);
            scratchPath.lineTo(lx + w * 0.5f, eyeY);
            scratchPath.lineTo(lx - w * 0.5f, eyeY + h);
            float rx = eyeDx + gx;
            scratchPath.moveTo(rx + w * 0.5f, eyeY - h);
            scratchPath.lineTo(rx - w * 0.5f, eyeY);
            scratchPath.lineTo(rx + w * 0.5f, eyeY + h);
            canvas.drawPath(scratchPath, eyePaint);
            cheekPaint.setShader(null);
            cheekPaint.setColor(Color.argb(175, 255, 118, 148));
            oval.set(-(eyeDx + 0.85f * u) - 0.65f * u, eyeY + 1.05f * u, -(eyeDx + 0.85f * u) + 0.65f * u, eyeY + 1.70f * u);
            canvas.drawRoundRect(oval, rp, rp, cheekPaint);
            oval.set((eyeDx + 0.85f * u) - 0.65f * u, eyeY + 1.05f * u, (eyeDx + 0.85f * u) + 0.65f * u, eyeY + 1.70f * u);
            canvas.drawRoundRect(oval, rp, rp, cheekPaint);
        } else if (sleeping || blink) {
            eyePaint.setStyle(Paint.Style.FILL);
            oval.set(-eyeDx - 0.85f * u, eyeY + 0.15f * u, -eyeDx + 0.85f * u, eyeY + 0.70f * u);
            canvas.drawRoundRect(oval, rp, rp, eyePaint);
            oval.set(eyeDx - 0.85f * u, eyeY + 0.15f * u, eyeDx + 0.85f * u, eyeY + 0.70f * u);
            canvas.drawRoundRect(oval, rp, rp, eyePaint);
        } else {
            eyePaint.setStyle(Paint.Style.FILL);
            float ew = 1.25f * u;
            float eh = 1.85f * u;
            oval.set(-eyeDx + gx - ew * 0.5f, eyeY - eh * 0.5f, -eyeDx + gx + ew * 0.5f, eyeY + eh * 0.5f);
            canvas.drawRoundRect(oval, rp, rp, eyePaint);
            oval.set(eyeDx + gx - ew * 0.5f, eyeY - eh * 0.5f, eyeDx + gx + ew * 0.5f, eyeY + eh * 0.5f);
            canvas.drawRoundRect(oval, rp, rp, eyePaint);
        }
    }

    /** 1:1 复刻 PC 端 Ollama 纯白小羊驼（shape == 95，严格对齐 aora_face.rs:5901-5926）。 */
    private void drawOllamaLlama(Canvas canvas, float r, boolean sleeping, boolean happy, boolean cheering) {
        float u = Math.max(1.0f, r * 0.16f);
        int baseCol = (bodyColor & 0x00FFFFFF) != 0 ? bodyColor : 0xFFF6F8FC;
        int rimCol = outlineColor != 0 ? outlineColor : 0xFF262A34;
        int eyeCol = inkColor != 0 ? inkColor : 0xFF181A22;
        float by = 0.45f * u;
        float earWob = (happy || cheering || "Music".equals(petState)) ? (float) Math.sin(simTime * 6.5f) * 0.25f * u : 0f;

        // 两只竖长椭圆羊驼耳（带深色精致描边）
        bodyPaint.setStyle(Paint.Style.FILL);
        bodyPaint.setColor(baseCol);
        rimPaint.setColor(rimCol);
        rimPaint.setStrokeWidth(Math.max(0.9f, 0.45f * u));

        oval.set(-2.85f * u + earWob, by - 4.65f * u, -1.40f * u + earWob, by - 1.85f * u);
        canvas.drawRoundRect(oval, 0.72f * u, 0.72f * u, bodyPaint);
        canvas.drawRoundRect(oval, 0.72f * u, 0.72f * u, rimPaint);

        oval.set(1.40f * u - earWob, by - 4.65f * u, 2.85f * u - earWob, by - 1.85f * u);
        canvas.drawRoundRect(oval, 0.72f * u, 0.72f * u, bodyPaint);
        canvas.drawRoundRect(oval, 0.72f * u, 0.72f * u, rimPaint);

        // 圆润羊驼脸
        float bw = 7.6f * u;
        float bh = 6.6f * u;
        oval.set(-bw * 0.5f, by - bh * 0.5f, bw * 0.5f, by + bh * 0.5f);
        canvas.drawRoundRect(oval, bh * 0.48f, bh * 0.48f, bodyPaint);
        rimPaint.setStrokeWidth(Math.max(1.0f, 0.52f * u));
        canvas.drawRoundRect(oval, bh * 0.48f, bh * 0.48f, rimPaint);

        // 柔粉腮红
        cheekPaint.setShader(null);
        cheekPaint.setColor(Color.argb(happy ? 135 : 85, 255, 130, 150));
        canvas.drawCircle(-2.25f * u, by + 0.75f * u, 0.78f * u, cheekPaint);
        canvas.drawCircle(2.25f * u, by + 0.75f * u, 0.78f * u, cheekPaint);

        // 五官（小黑豆眼 + 精致 w 鼻口）
        float gx = gazeX * 0.55f * u;
        float gy = gazeY * 0.35f * u;
        eyePaint.setColor(eyeCol);
        mouthPaint.setColor(eyeCol);
        if (sleeping) {
            drawSleepingEyes(canvas, 1.55f * u, by - 0.12f * u, gx * 0.3f, gy * 0.3f);
        } else if (happy || cheering) {
            drawHappyArcEyes(canvas, 1.55f * u, by - 0.12f * u, gx * 0.3f);
        } else {
            eyePaint.setStyle(Paint.Style.FILL);
            canvas.drawCircle(-1.55f * u + gx, by - 0.20f * u + gy, 0.55f * u, eyePaint);
            canvas.drawCircle(1.55f * u + gx, by - 0.20f * u + gy, 0.55f * u, eyePaint);
        }
        mouthPaint.setStyle(Paint.Style.STROKE);
        mouthPaint.setStrokeWidth(Math.max(1.2f, 0.34f * u));
        scratchPath.reset();
        float mx = gx * 0.45f, my = by + 1.05f * u + gy * 0.3f;
        scratchPath.moveTo(mx - 0.9f * u, my - 0.18f * u);
        scratchPath.quadTo(mx - 0.45f * u, my + 0.62f * u, mx, my);
        scratchPath.quadTo(mx + 0.45f * u, my + 0.62f * u, mx + 0.9f * u, my - 0.18f * u);
        canvas.drawPath(scratchPath, mouthPaint);
    }

    private static int mixRgb(int a, int b, float t) {
        float k = 1f - t;
        return Color.rgb(
                Math.round(Color.red(a) * k + Color.red(b) * t),
                Math.round(Color.green(a) * k + Color.green(b) * t),
                Math.round(Color.blue(a) * k + Color.blue(b) * t));
    }

    private void buildShapePath(Path p, int shape, float r) {
        p.reset();
        switch (shape) {
            case 0: // Round 圆形
                p.addCircle(0f, 0f, r, Path.Direction.CW);
                break;
            case 7: // Capsule 胶囊
                oval.set(-r * 1.12f, -r * 0.80f, r * 1.12f, r * 0.80f);
                p.addRoundRect(oval, r * 0.80f, r * 0.80f, Path.Direction.CW);
                break;
            case 10: // 初代 islo 竖胖胶囊
                oval.set(-r * 0.84f, -r * 1.04f, r * 0.84f, r * 1.04f);
                p.addRoundRect(oval, r * 0.80f, r * 0.80f, Path.Direction.CW);
                break;
            case 12: // Cloud 云朵
                p.addCircle(0f, -r * 0.24f, r * 0.56f, Path.Direction.CW);
                p.addCircle(-r * 0.50f, r * 0.08f, r * 0.46f, Path.Direction.CW);
                p.addCircle(r * 0.50f, r * 0.08f, r * 0.46f, Path.Direction.CW);
                p.addCircle(-r * 0.28f, r * 0.30f, r * 0.44f, Path.Direction.CW);
                p.addCircle(r * 0.28f, r * 0.30f, r * 0.44f, Path.Direction.CW);
                break;
            case 35: { // Star 圆润五角星
                int pts = 10;
                for (int i = 0; i < pts; i++) {
                    double ang = -Math.PI * 0.5 + i * Math.PI / 5.0;
                    float rad = (i % 2 == 0) ? r * 1.14f : r * 0.68f;
                    float px = (float) Math.cos(ang) * rad;
                    float py = (float) Math.sin(ang) * rad;
                    if (i == 0) p.moveTo(px, py);
                    else p.lineTo(px, py);
                }
                p.close();
                break;
            }
            case 36: // Heart 圆润爱心
                p.moveTo(0f, r * 0.90f);
                p.cubicTo(-r * 1.32f, r * 0.22f, -r * 1.18f, -r * 0.98f, 0f, -r * 0.34f);
                p.cubicTo(r * 1.18f, -r * 0.98f, r * 1.32f, r * 0.22f, 0f, r * 0.90f);
                p.close();
                break;
            case 39: // Ghost 小幽灵
                p.moveTo(-r * 0.88f, r * 0.68f);
                p.lineTo(-r * 0.88f, -r * 0.12f);
                oval.set(-r * 0.88f, -r * 1.00f, r * 0.88f, r * 0.72f);
                p.arcTo(oval, 180f, 180f, false);
                p.lineTo(r * 0.88f, r * 0.68f);
                p.quadTo(r * 0.62f, r * 0.98f, r * 0.38f, r * 0.68f);
                p.quadTo(r * 0.12f, r * 0.44f, 0f, r * 0.74f);
                p.quadTo(-r * 0.22f, r * 0.98f, -r * 0.44f, r * 0.68f);
                p.quadTo(-r * 0.66f, r * 0.46f, -r * 0.88f, r * 0.68f);
                p.close();
                break;
            case 41: // Moon 胖月牙
                p.addCircle(0f, 0f, r * 1.0f, Path.Direction.CW);
                scratchPath.reset();
                scratchPath.addCircle(r * 0.42f, -r * 0.28f, r * 0.68f, Path.Direction.CW);
                p.op(scratchPath, Path.Op.DIFFERENCE);
                break;
            case 16: // Clover 四叶草
                float lr = r * 0.56f;
                float lo = r * 0.40f;
                p.addCircle(-lo, -lo, lr, Path.Direction.CW);
                p.addCircle(lo, -lo, lr, Path.Direction.CW);
                p.addCircle(-lo, lo, lr, Path.Direction.CW);
                p.addCircle(lo, lo, lr, Path.Direction.CW);
                break;
            case 70: { // Soot 毛茸煤球
                int spikes = 16;
                for (int i = 0; i < spikes; i++) {
                    double ang = i * (2.0 * Math.PI / spikes);
                    float rad = r * (i % 2 == 0 ? 1.04f : 0.86f);
                    float px = (float) Math.cos(ang) * rad;
                    float py = (float) Math.sin(ang) * rad;
                    if (i == 0) p.moveTo(px, py);
                    else p.lineTo(px, py);
                }
                p.close();
                break;
            }
            case 2: // Jelly 果冻
                p.moveTo(-r * 0.98f, r * 0.68f);
                p.cubicTo(-r * 1.05f, -r * 0.92f, r * 1.05f, -r * 0.92f, r * 0.98f, r * 0.68f);
                p.quadTo(0f, r * 1.02f, -r * 0.98f, r * 0.68f);
                p.close();
                break;
            case 1: // Mochi 麻薯（默认）
            default:
                p.moveTo(-r * 1.06f, r * 0.28f);
                p.cubicTo(-r * 1.10f, -r * 0.96f, r * 1.10f, -r * 0.96f, r * 1.06f, r * 0.28f);
                p.cubicTo(r * 1.02f, r * 0.94f, -r * 1.02f, r * 0.94f, -r * 1.06f, r * 0.28f);
                p.close();
                break;
        }
    }

    private void drawHappyArcEyes(Canvas canvas, float ex, float ey, float shiftX) {
        eyePaint.setStyle(Paint.Style.STROKE);
        float aw = 5.8f * density;
        float ah = 6.2f * density;
        scratchPath.reset();
        scratchPath.moveTo(-ex + shiftX - aw, ey + 2f * density);
        scratchPath.quadTo(-ex + shiftX, ey - ah, -ex + shiftX + aw, ey + 2f * density);
        canvas.drawPath(scratchPath, eyePaint);
        scratchPath.reset();
        scratchPath.moveTo(ex + shiftX - aw, ey + 2f * density);
        scratchPath.quadTo(ex + shiftX, ey - ah, ex + shiftX + aw, ey + 2f * density);
        canvas.drawPath(scratchPath, eyePaint);
    }

    private void drawSleepingEyes(Canvas canvas, float ex, float ey, float sx, float sy) {
        eyePaint.setStyle(Paint.Style.STROKE);
        float aw = 5.5f * density;
        float ah = 4.6f * density;
        scratchPath.reset();
        scratchPath.moveTo(-ex + sx - aw, ey + sy - 1f * density);
        scratchPath.quadTo(-ex + sx, ey + sy + ah, -ex + sx + aw, ey + sy - 1f * density);
        canvas.drawPath(scratchPath, eyePaint);
        scratchPath.reset();
        scratchPath.moveTo(ex + sx - aw, ey + sy - 1f * density);
        scratchPath.quadTo(ex + sx, ey + sy + ah, ex + sx + aw, ey + sy - 1f * density);
        canvas.drawPath(scratchPath, eyePaint);
    }

    private void drawCuteSmile(Canvas canvas, float mx, float my, float halfW, boolean big) {
        mouthPaint.setStyle(Paint.Style.STROKE);
        scratchPath.reset();
        scratchPath.moveTo(mx - halfW, my);
        scratchPath.quadTo(mx, my + (big ? 8.2f : 4.6f) * density, mx + halfW, my);
        canvas.drawPath(scratchPath, mouthPaint);
    }

    private void drawSmallO(Canvas canvas, float mx, float my, float rad) {
        mouthPaint.setStyle(Paint.Style.STROKE);
        canvas.drawCircle(mx, my, rad, mouthPaint);
    }

    private void drawWorriedMouth(Canvas canvas, float mx, float my) {
        mouthPaint.setStyle(Paint.Style.STROKE);
        float hw = 6.5f * density;
        scratchPath.reset();
        scratchPath.moveTo(mx - hw, my + 2.5f * density);
        scratchPath.quadTo(mx, my - 3.5f * density, mx + hw, my + 2.5f * density);
        canvas.drawPath(scratchPath, mouthPaint);
    }

    private void drawHeadphones(Canvas canvas, float r, boolean tallTop) {
        int bandOuter, bandInner, cupBody, cupRim, cupCore;
        switch (headphoneStyle) {
            case 1: // 赛博霓虹紫粉
                bandOuter = 0xFF2E1C48; bandInner = 0xFFE879F9;
                cupBody = 0xFF26163C; cupRim = 0xFF38BDF8; cupCore = 0xFFF472B6;
                break;
            case 2: // 复古焦糖棕金
                bandOuter = 0xFF784424; bandInner = 0xFFFBBF24;
                cupBody = 0xFF5C321A; cupRim = 0xFFF59E0B; cupCore = 0xFFFEF3C7;
                break;
            case 3: // 萌系猫耳粉白
                bandOuter = 0xFFF472B6; bandInner = 0xFFFFF1F6;
                cupBody = 0xFFFDF2F8; cupRim = 0xFFF472B6; cupCore = 0xFFFB92C4;
                break;
            case 4: // 极简曜石黑银
                bandOuter = 0xFF181A20; bandInner = 0xFFCBD5E1;
                cupBody = 0xFF1E222A; cupRim = 0xFF94A3B8; cupCore = 0xFFE2E8F0;
                break;
            default: // 0: 经典蓝白头戴
                bandOuter = 0xFF343C4C; bandInner = 0xFF94C5FF;
                cupBody = 0xFF2A303E; cupRim = 0xFF7DD3FC; cupCore = 0xFF38BDF8;
                break;
        }
        float archTop = tallTop ? -r * 1.18f : -r * 1.04f;
        float beat = 1f + Math.abs((float) Math.sin(simTime * 7.8f)) * 0.08f;

        propPaint.setStyle(Paint.Style.STROKE);
        propPaint.setStrokeWidth(5.2f * density);
        propPaint.setColor(bandOuter);
        oval.set(-r * 0.96f, archTop, r * 0.96f, r * 0.50f);
        canvas.drawArc(oval, 185f, 170f, false, propPaint);
        propPaint.setStrokeWidth(2.2f * density);
        propPaint.setColor(bandInner);
        canvas.drawArc(oval, 188f, 164f, false, propPaint);

        // 猫耳耳机专属翘起猫耳
        if (headphoneStyle == 3) {
            for (int side : new int[]{-1, 1}) {
                float ex = side * r * 0.50f;
                float ey = archTop + r * 0.14f;
                propPaint.setStyle(Paint.Style.FILL);
                propPaint.setColor(bandOuter);
                scratchPath.reset();
                scratchPath.moveTo(ex - side * 5f * density, ey + 2f * density);
                scratchPath.lineTo(ex + side * 2f * density, ey - 10f * density);
                scratchPath.lineTo(ex + side * 7f * density, ey + 4f * density);
                scratchPath.close();
                canvas.drawPath(scratchPath, propPaint);
                propPaint.setColor(bandInner);
                scratchPath.reset();
                scratchPath.moveTo(ex - side * 2.5f * density, ey + 1.5f * density);
                scratchPath.lineTo(ex + side * 1.6f * density, ey - 6f * density);
                scratchPath.lineTo(ex + side * 4f * density, ey + 2.5f * density);
                scratchPath.close();
                canvas.drawPath(scratchPath, propPaint);
            }
        }

        // 双层立体耳罩 + 律动核心
        float cw = 10.5f * density * beat;
        float ch = 22f * density * beat;
        for (int dir : new int[]{-1, 1}) {
            float cxCup = dir * (r * 0.96f);
            propPaint.setStyle(Paint.Style.FILL);
            propPaint.setColor(cupBody);
            oval.set(cxCup - cw * 0.5f, -ch * 0.5f, cxCup + cw * 0.5f, ch * 0.5f);
            canvas.drawRoundRect(oval, cw * 0.45f, cw * 0.45f, propPaint);
            propPaint.setStyle(Paint.Style.STROKE);
            propPaint.setStrokeWidth(1.5f * density);
            propPaint.setColor(cupRim);
            canvas.drawRoundRect(oval, cw * 0.45f, cw * 0.45f, propPaint);
            propPaint.setStyle(Paint.Style.FILL);
            propPaint.setColor(cupCore);
            oval.set(cxCup - cw * 0.24f, -ch * 0.26f, cxCup + cw * 0.24f, ch * 0.26f);
            canvas.drawRoundRect(oval, cw * 0.22f, cw * 0.22f, propPaint);
        }
    }

    /** 1:1 复刻 PC 端 6 款自定义帽子（1=毛线帽 2=魔法帽 3=棒球帽 4=小皇冠 5=贝雷帽 6=晴雨渔夫帽）。 */
    private void drawCustomHat(Canvas canvas, float r, float baseY, float hw) {
        float k = r / 38f;
        float sway = (float) Math.sin(simTime * 2.2f) * 1.2f * k;
        propPaint.setStrokeWidth(Math.max(1f, 1.5f * k));
        switch (hatStyle) {
            case 1: // 暖冬毛线帽
                propPaint.setStyle(Paint.Style.FILL);
                propPaint.setColor(0xFFE13A42);
                oval.set(-hw * 0.98f + sway * 0.3f, baseY - r * 0.48f, hw * 0.98f + sway * 0.3f, baseY + r * 0.36f);
                canvas.drawArc(oval, 180f, 180f, true, propPaint);
                propPaint.setColor(0xFFFFF5F5);
                oval.set(-hw * 1.08f, baseY - 3.5f * k, hw * 1.08f, baseY + 5.2f * k);
                canvas.drawRoundRect(oval, 4.2f * k, 4.2f * k, propPaint);
                canvas.drawCircle(sway * 0.65f, baseY - r * 0.50f + (float) Math.sin(simTime * 4.4f) * 1.1f * k, 5.5f * k, propPaint);
                break;
            case 2: // 魔法尖顶帽
                propPaint.setStyle(Paint.Style.FILL);
                propPaint.setColor(0xFF312E81);
                oval.set(-hw * 1.34f, baseY - 2.5f * k, hw * 1.34f, baseY + 4.5f * k);
                canvas.drawRoundRect(oval, 3.5f * k, 3.5f * k, propPaint);
                propPaint.setColor(0xFF4338CA);
                scratchPath.reset();
                scratchPath.moveTo(-hw * 0.92f, baseY);
                scratchPath.lineTo(-hw * 0.18f + sway * 0.5f, baseY - r * 0.52f);
                scratchPath.lineTo(hw * 0.28f + sway * 1.1f, baseY - r * 0.80f);
                scratchPath.lineTo(hw * 0.92f, baseY);
                scratchPath.close();
                canvas.drawPath(scratchPath, propPaint);
                propPaint.setColor(0xFFFACC15);
                oval.set(-hw * 0.88f, baseY - 6.5f * k, hw * 0.88f, baseY - 1.5f * k);
                canvas.drawRoundRect(oval, 2f * k, 2f * k, propPaint);
                canvas.drawCircle(hw * 0.28f + sway * 1.1f, baseY - r * 0.80f, 3.2f * k, propPaint);
                break;
            case 3: // 活力棒球帽
                propPaint.setStyle(Paint.Style.FILL);
                propPaint.setColor(0xFF2563EB);
                oval.set(-hw * 0.96f, baseY - r * 0.42f, hw * 0.96f, baseY + r * 0.36f);
                canvas.drawArc(oval, 180f, 180f, true, propPaint);
                propPaint.setColor(0xFF1D4ED8);
                oval.set(-hw * 0.94f, baseY - 3f * k, hw * 1.48f, baseY + 4.5f * k);
                canvas.drawRoundRect(oval, 3.5f * k, 3.5f * k, propPaint);
                propPaint.setColor(0xFFEFF6FF);
                canvas.drawCircle(hw * 0.20f, baseY - r * 0.18f, 3.0f * k, propPaint);
                break;
            case 4: { // 小皇冠
                float cw = hw * 1.54f;
                float ch = r * 0.48f;
                propPaint.setStyle(Paint.Style.FILL);
                propPaint.setColor(0xFF9F1239);
                oval.set(-cw * 0.40f, baseY - ch * 0.55f, cw * 0.40f, baseY + 1f * k);
                canvas.drawRoundRect(oval, 3f * k, 3f * k, propPaint);
                propPaint.setColor(0xFFFACC15);
                scratchPath.reset();
                scratchPath.moveTo(-cw * 0.50f, baseY + 1f * k);
                scratchPath.lineTo(-cw * 0.58f, baseY - ch * 0.86f);
                scratchPath.lineTo(-cw * 0.22f, baseY - ch * 0.34f);
                scratchPath.lineTo(0f, baseY - ch * 1.06f);
                scratchPath.lineTo(cw * 0.22f, baseY - ch * 0.34f);
                scratchPath.lineTo(cw * 0.58f, baseY - ch * 0.86f);
                scratchPath.lineTo(cw * 0.50f, baseY + 1f * k);
                scratchPath.close();
                canvas.drawPath(scratchPath, propPaint);
                propPaint.setColor(0xFFEF4444);
                canvas.drawCircle(0f, baseY - ch * 0.32f, 2.8f * k, propPaint);
                propPaint.setColor(0xFF38BDF8);
                canvas.drawCircle(-cw * 0.30f, baseY - ch * 0.24f, 2.2f * k, propPaint);
                canvas.drawCircle(cw * 0.30f, baseY - ch * 0.24f, 2.2f * k, propPaint);
                break;
            }
            case 5: // 画家贝雷帽
                propPaint.setStyle(Paint.Style.FILL);
                propPaint.setColor(0xFFBE185D);
                canvas.save();
                canvas.rotate(-10f, 0f, baseY);
                oval.set(-hw * 1.15f, baseY - r * 0.34f, hw * 1.15f, baseY + r * 0.14f);
                canvas.drawOval(oval, propPaint);
                canvas.drawRoundRect(new RectF(-2.2f * k, baseY - r * 0.44f, 2.2f * k, baseY - r * 0.28f), 2f * k, 2f * k, propPaint);
                canvas.restore();
                break;
            case 6: // 晴雨渔夫帽（草帽米金 + 深蓝织带 + 柔边勾勒）
            default:
                propPaint.setStyle(Paint.Style.FILL);
                propPaint.setColor(0xFFF5D492);
                scratchPath.reset();
                scratchPath.moveTo(-hw * 0.94f, baseY - 1.5f * k);
                scratchPath.lineTo(-hw * 0.72f, baseY - r * 0.44f);
                scratchPath.lineTo(hw * 0.72f, baseY - r * 0.44f);
                scratchPath.lineTo(hw * 0.94f, baseY - 1.5f * k);
                scratchPath.close();
                canvas.drawPath(scratchPath, propPaint);
                propPaint.setStyle(Paint.Style.STROKE);
                propPaint.setColor(0x403E2723);
                propPaint.setStrokeWidth(Math.max(1.0f, 1.1f * k));
                canvas.drawPath(scratchPath, propPaint);
                propPaint.setStyle(Paint.Style.FILL);
                propPaint.setColor(0xFFEAB868);
                scratchPath.reset();
                scratchPath.moveTo(-hw * 1.28f, baseY + 3.6f * k);
                scratchPath.lineTo(-hw * 0.94f, baseY - 2.0f * k);
                scratchPath.lineTo(hw * 0.94f, baseY - 2.0f * k);
                scratchPath.lineTo(hw * 1.28f, baseY + 3.6f * k);
                scratchPath.close();
                canvas.drawPath(scratchPath, propPaint);
                propPaint.setStyle(Paint.Style.STROKE);
                propPaint.setColor(0x403E2723);
                canvas.drawPath(scratchPath, propPaint);
                propPaint.setStyle(Paint.Style.FILL);
                propPaint.setColor(0xFF1E293B);
                oval.set(-hw * 0.92f, baseY - 5.6f * k, hw * 0.92f, baseY - 1.6f * k);
                canvas.drawRoundRect(oval, 1.8f * k, 1.8f * k, propPaint);
                break;
        }
    }

    private void drawSweatDrop(Canvas canvas, float x, float y, float s) {
        propPaint.setStyle(Paint.Style.FILL);
        propPaint.setColor(0xFF38BDF8);
        scratchPath.reset();
        scratchPath.moveTo(x, y - s);
        scratchPath.cubicTo(x + s, y + s * 0.3f, x + s * 0.8f, y + s, x, y + s);
        scratchPath.cubicTo(x - s * 0.8f, y + s, x - s, y + s * 0.3f, x, y - s);
        scratchPath.close();
        canvas.drawPath(scratchPath, propPaint);
    }

    private void drawMiniAiBuddy(Canvas canvas, int w, int h) {
        float bx = w - 48f * density;
        float by = h - 42f * density + (float) Math.sin(simTime * (aiBusy > 0 ? 5.2f : 2.2f)) * 2.6f * density;
        float br = 19f * density;
        buddyHit.set(bx - 30f * density, by - 30f * density, bx + 30f * density, by + 30f * density);

        String lower = aiLeadTool.toLowerCase(Locale.US);
        boolean isClaude = aiBuddyShape == 72 || (aiBuddyShape == 0 && lower.contains("claude"));
        boolean isOllama = aiBuddyShape == 95 || (aiBuddyShape == 0 && (lower.contains("ollama") || lower.contains("llama")));

        // 投影
        shadowPaint.setColor(isDark ? 0x55000000 : 0x26000000);
        oval.set(bx - 16f * density, h - 18f * density, bx + 16f * density, h - 12f * density);
        canvas.drawOval(oval, shadowPaint);

        // 复用 1:1 PC 造型函数绘制双宠搭档
        int savedBody = this.bodyColor;
        int savedOut = this.outlineColor;
        int savedInk = this.inkColor;
        String savedState = this.petState;
        canvas.save();
        canvas.translate(bx, by);
        boolean buddySleep = forcedSleeping || "Sleeping".equals(petState);
        boolean buddyHappy = happyBoost > 0.25f || "Happy".equals(petState);
        if (isOllama) {
            this.bodyColor = 0xFFF6F8FC;
            this.outlineColor = 0xFF262A34;
            this.inkColor = 0xFF181A22;
            drawOllamaLlama(canvas, br, buddySleep, buddyHappy, aiDone > 0 && aiBusy == 0);
        } else if (isClaude) {
            this.bodyColor = 0xFFD97757;
            this.outlineColor = 0;
            this.inkColor = 0xFF1C1816;
            drawClawdCrab(canvas, br, buddySleep, buddyHappy, aiDone > 0 && aiBusy == 0);
        } else {
            buddyPaint.setStyle(Paint.Style.FILL);
            buddyPaint.setColor(0xFF6366F1);
            canvas.drawCircle(0f, 0f, br * 0.88f, buddyPaint);
            buddyPaint.setColor(0xFF0B0F17);
            canvas.drawCircle(-5.2f * density, -1.5f * density, 2.2f * density, buddyPaint);
            canvas.drawCircle(5.2f * density, -1.5f * density, 2.2f * density, buddyPaint);
        }
        canvas.restore();
        this.bodyColor = savedBody;
        this.outlineColor = savedOut;
        this.inkColor = savedInk;
        this.petState = savedState;

        // 仅在存在活跃/待审批/刚完成任务时显示状态圆点
        if (aiBusy + aiWaiting + aiDone > 0) {
            int dotCol = aiWaiting > 0 ? 0xFFF59E0B : (aiBusy > 0 ? 0xFF38BDF8 : 0xFF34D399);
            float pulse = aiWaiting > 0 ? (1f + 0.25f * (float) Math.sin(simTime * 8f)) : 1f;
            buddyPaint.setStyle(Paint.Style.FILL);
            buddyPaint.setColor(isDark ? 0xFF0D1117 : Color.WHITE);
            canvas.drawCircle(bx + 15f * density, by - 14f * density, 5.8f * density, buddyPaint);
            buddyPaint.setColor(dotCol);
            canvas.drawCircle(bx + 15f * density, by - 14f * density, 4.0f * density * pulse, buddyPaint);
        }
    }

    private void drawParticles(Canvas canvas) {
        for (Particle p : particles) {
            float alpha = Math.max(0f, Math.min(1f, p.life));
            float sc = 0.65f + 0.45f * (float) Math.sin(alpha * Math.PI);
            int c = Color.argb(Math.round(alpha * 255), Color.red(p.color), Color.green(p.color), Color.blue(p.color));
            particlePaint.setColor(c);
            particlePaint.setStyle(p.kind == PK_BUBBLE ? Paint.Style.STROKE : Paint.Style.FILL);
            particlePaint.setStrokeWidth(1.6f * density);

            canvas.save();
            canvas.translate(p.x, p.y);
            canvas.rotate(p.rot * 0.4f);
            canvas.scale(sc, sc);
            float s = p.size;
            switch (p.kind) {
                case PK_HEART:
                    scratchPath.reset();
                    scratchPath.moveTo(0f, s * 0.72f);
                    scratchPath.cubicTo(-s * 1.15f, s * 0.1f, -s * 0.9f, -s * 0.95f, 0f, -s * 0.30f);
                    scratchPath.cubicTo(s * 0.9f, -s * 0.95f, s * 1.15f, s * 0.1f, 0f, s * 0.72f);
                    scratchPath.close();
                    canvas.drawPath(scratchPath, particlePaint);
                    break;
                case PK_SPARKLE:
                    scratchPath.reset();
                    scratchPath.moveTo(0f, -s);
                    scratchPath.quadTo(0f, 0f, s, 0f);
                    scratchPath.quadTo(0f, 0f, 0f, s);
                    scratchPath.quadTo(0f, 0f, -s, 0f);
                    scratchPath.quadTo(0f, 0f, 0f, -s);
                    scratchPath.close();
                    canvas.drawPath(scratchPath, particlePaint);
                    break;
                case PK_STAR:
                    scratchPath.reset();
                    for (int i = 0; i < 10; i++) {
                        double a = -Math.PI * 0.5 + i * Math.PI / 5.0;
                        float rad = (i % 2 == 0) ? s : s * 0.44f;
                        float px = (float) Math.cos(a) * rad;
                        float py = (float) Math.sin(a) * rad;
                        if (i == 0) scratchPath.moveTo(px, py);
                        else scratchPath.lineTo(px, py);
                    }
                    scratchPath.close();
                    canvas.drawPath(scratchPath, particlePaint);
                    break;
                case PK_NOTE:
                    canvas.drawCircle(-s * 0.25f, s * 0.38f, s * 0.34f, particlePaint);
                    particlePaint.setStyle(Paint.Style.STROKE);
                    particlePaint.setStrokeWidth(1.9f * density);
                    canvas.drawLine(s * 0.05f, s * 0.34f, s * 0.05f, -s * 0.72f, particlePaint);
                    canvas.drawLine(s * 0.05f, -s * 0.72f, s * 0.65f, -s * 0.48f, particlePaint);
                    break;
                case PK_BUBBLE: {
                    // 睡眠飘字 `z` / `Z`（取代空心圆圈，与 PC 端小憩视觉一致）
                    particlePaint.setStyle(Paint.Style.FILL);
                    particlePaint.setTypeface(android.graphics.Typeface.create(
                            android.graphics.Typeface.DEFAULT, android.graphics.Typeface.BOLD));
                    particlePaint.setTextAlign(Paint.Align.CENTER);
                    particlePaint.setTextSize(s * 1.9f);
                    canvas.drawText(s > 10.5f * density ? "Z" : "z", 0f, s * 0.6f, particlePaint);
                    break;
                }
                case PK_CRUMB:
                default:
                    canvas.drawCircle(0f, 0f, s, particlePaint);
                    break;
            }
            canvas.restore();
        }
    }

    private static int luma(int c) {
        return Math.round(Color.red(c) * 0.299f + Color.green(c) * 0.587f + Color.blue(c) * 0.114f);
    }
}
