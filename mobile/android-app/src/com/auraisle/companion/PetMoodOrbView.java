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
    private boolean forcedSleeping = false;

    // 迷你 AI 仔双宠状态
    private int aiBusy = 0;
    private int aiWaiting = 0;
    private int aiDone = 0;
    private String aiLeadTool = "";
    private Runnable aiTapListener;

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

    public void setPetState(String state) {
        this.petState = (state == null || state.isEmpty()) ? "Awake" : state;
    }

    public void setMascotAppearance(int shapeIndex, int colorRgb, boolean sleeping) {
        this.shapeIdx = shapeIndex;
        if (colorRgb != 0) this.bodyColor = 0xFF000000 | (colorRgb & 0x00FFFFFF);
        this.forcedSleeping = sleeping;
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
            } else if (sleeping && ambientTimer >= 1.45f) {
                ambientTimer = 0f;
                particles.add(new Particle(PK_BUBBLE, 0xFF93C5FD,
                        cx + 26f * density, cy - 24f * density,
                        (8f + rng.nextFloat() * 10f) * density, -28f * density,
                        5.2f * density + rng.nextFloat() * 3.5f * density, 0.42f, rng.nextFloat() * 6.28f));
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
        if (event == null || event.values == null || event.values.length < 2) return;
        float gx = -event.values[0] / 9.8f;
        float gy = event.values[1] / 9.8f;
        gravGazeX = Math.max(-1f, Math.min(1f, gx * 1.45f));
        gravGazeY = Math.max(-1f, Math.min(1f, (gy - 0.35f) * 1.25f));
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

        buildShapePath(bodyPath, shapeIdx, r);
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

        // 细腻边缘轮廓
        int bodyLuma = luma(bodyColor);
        rimPaint.setColor(bodyLuma > 130 ? 0x22000000 : 0x38FFFFFF);
        canvas.drawPath(bodyPath, rimPaint);

        // 耳机道具（听歌态）
        if ("Music".equals(petState) && !sleeping) {
            drawHeadphones(canvas, r);
        }

        // 4) 自动对比度五官 + 眼神追踪 + 腮红 + 嘴型
        int ink = bodyLuma > 138 ? 0xFF151922 : 0xFFF8FAFC;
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
            // 拖拽 / 戳一戳惊讶大圆眼 + 小 O 嘴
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
            // 灵动椭圆瞳孔 + 高光点
            eyePaint.setStyle(Paint.Style.FILL);
            float erX = 4.4f * density;
            float erY = ("Focused".equals(petState) ? 4.8f : 5.4f) * density;
            oval.set(-ex + gx - erX, ey + gy - erY, -ex + gx + erX, ey + gy + erY);
            canvas.drawOval(oval, eyePaint);
            oval.set(ex + gx - erX, ey + gy - erY, ex + gx + erX, ey + gy + erY);
            canvas.drawOval(oval, eyePaint);
            eyeHighlightPaint.setColor(bodyLuma > 138 ? Color.WHITE : 0xFF334155);
            canvas.drawCircle(-ex + gx - 1.4f * density, ey + gy - 1.8f * density, 1.55f * density, eyeHighlightPaint);
            canvas.drawCircle(ex + gx - 1.4f * density, ey + gy - 1.8f * density, 1.55f * density, eyeHighlightPaint);
            if ("Worried".equals(petState)) {
                drawWorriedMouth(canvas, gx * 0.5f, ey + 11f * density + gy * 0.45f);
            } else {
                drawCuteSmile(canvas, gx * 0.5f, ey + 9.5f * density + gy * 0.45f, 5.8f * density, false);
            }
        }

        // 担心汗滴
        if ("Worried".equals(petState) && !sleeping) {
            drawSweatDrop(canvas, r * 0.62f, -r * 0.45f, 5.5f * density);
        }

        canvas.restore();

        // 5) 迷你 AI 仔双宠（有活跃 AI 任务时出现在右下角）
        if ((aiBusy + aiWaiting + aiDone) > 0) {
            drawMiniAiBuddy(canvas, w, h);
        }

        // 6) 纯矢量粒子（心形 / 四芒星 / 五角星 / 音符 / 泡泡 / 饼干碎）
        drawParticles(canvas);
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

    private void drawHeadphones(Canvas canvas, float r) {
        propPaint.setStyle(Paint.Style.STROKE);
        propPaint.setStrokeWidth(4.0f * density);
        propPaint.setColor(0xFF60A5FA);
        oval.set(-r * 1.06f, -r * 1.12f, r * 1.06f, r * 0.56f);
        canvas.drawArc(oval, 188f, 164f, false, propPaint);

        propPaint.setStyle(Paint.Style.FILL);
        propPaint.setColor(0xFF3B82F6);
        oval.set(-r * 1.18f, -r * 0.34f, -r * 0.88f, r * 0.32f);
        canvas.drawRoundRect(oval, 6f * density, 6f * density, propPaint);
        oval.set(r * 0.88f, -r * 0.34f, r * 1.18f, r * 0.32f);
        canvas.drawRoundRect(oval, 6f * density, 6f * density, propPaint);
        propPaint.setColor(0xFFDBEAFE);
        oval.set(-r * 1.24f, -r * 0.20f, -r * 1.11f, r * 0.18f);
        canvas.drawRoundRect(oval, 3f * density, 3f * density, propPaint);
        oval.set(r * 1.11f, -r * 0.20f, r * 1.24f, r * 0.18f);
        canvas.drawRoundRect(oval, 3f * density, 3f * density, propPaint);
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
        float bx = w - 42f * density;
        float by = h - 38f * density + (float) Math.sin(simTime * (aiBusy > 0 ? 5.2f : 2.2f)) * 2.8f * density;
        float br = 16.5f * density;
        buddyHit.set(bx - 28f * density, by - 28f * density, bx + 28f * density, by + 28f * density);

        String lower = aiLeadTool.toLowerCase(Locale.US);
        boolean isClaude = lower.contains("claude");
        boolean isOllama = lower.contains("ollama") || lower.contains("llama");
        int bCol = isClaude ? 0xFFD97757 : isOllama ? 0xFFF1F5F9 : 0xFF6366F1;
        int eyeCol = isOllama ? 0xFF0F172A : 0xFF0B0F17;

        // 投影
        shadowPaint.setColor(isDark ? 0x55000000 : 0x26000000);
        oval.set(bx - 14f * density, h - 18f * density, bx + 14f * density, h - 12f * density);
        canvas.drawOval(oval, shadowPaint);

        // 躯体
        buddyPaint.setStyle(Paint.Style.FILL);
        buddyPaint.setColor(bCol);
        if (isClaude) {
            oval.set(bx - br, by - br * 0.78f, bx + br, by + br * 0.72f);
            canvas.drawRoundRect(oval, 5f * density, 5f * density, buddyPaint);
            // 小钳子
            canvas.drawRect(bx - br - 5f * density, by - 4f * density, bx - br + 1f * density, by + 5f * density, buddyPaint);
            canvas.drawRect(bx + br - 1f * density, by - 4f * density, bx + br + 5f * density, by + 5f * density, buddyPaint);
            // 小脚
            canvas.drawRect(bx - 10f * density, by + br * 0.65f, bx - 6f * density, by + br * 0.96f, buddyPaint);
            canvas.drawRect(bx + 6f * density, by + br * 0.65f, bx + 10f * density, by + br * 0.96f, buddyPaint);
        } else if (isOllama) {
            canvas.drawCircle(bx, by, br * 0.88f, buddyPaint);
            oval.set(bx - 11f * density, by - br * 1.25f, bx - 4f * density, by - 4f * density);
            canvas.drawOval(oval, buddyPaint);
            oval.set(bx + 4f * density, by - br * 1.25f, bx + 11f * density, by - 4f * density);
            canvas.drawOval(oval, buddyPaint);
        } else {
            canvas.drawCircle(bx, by, br * 0.88f, buddyPaint);
        }

        // 小眼睛
        buddyPaint.setColor(eyeCol);
        canvas.drawCircle(bx - 5.2f * density, by - 1.5f * density, 2.2f * density, buddyPaint);
        canvas.drawCircle(bx + 5.2f * density, by - 1.5f * density, 2.2f * density, buddyPaint);

        // 状态徽章圆点（审批中琥珀脉冲 / 工作中天蓝 / 完成翠绿）
        int dotCol = aiWaiting > 0 ? 0xFFF59E0B : (aiBusy > 0 ? 0xFF38BDF8 : 0xFF34D399);
        float pulse = aiWaiting > 0 ? (1f + 0.25f * (float) Math.sin(simTime * 8f)) : 1f;
        buddyPaint.setColor(isDark ? 0xFF0D1117 : Color.WHITE);
        canvas.drawCircle(bx + 14f * density, by - 13f * density, 6.2f * density, buddyPaint);
        buddyPaint.setColor(dotCol);
        canvas.drawCircle(bx + 14f * density, by - 13f * density, 4.4f * density * pulse, buddyPaint);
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
                case PK_BUBBLE:
                    canvas.drawCircle(0f, 0f, s, particlePaint);
                    break;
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
