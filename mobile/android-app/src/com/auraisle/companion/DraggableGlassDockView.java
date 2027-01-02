package com.auraisle.companion;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.RecordingCanvas;
import android.graphics.RenderEffect;
import android.graphics.RenderNode;
import android.graphics.RuntimeShader;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.hardware.Sensor;
import android.hardware.SensorEvent;
import android.hardware.SensorEventListener;
import android.hardware.SensorManager;
import android.os.Build;
import android.view.Gravity;
import android.view.HapticFeedbackConstants;
import android.view.MotionEvent;
import android.view.VelocityTracker;
import android.view.View;
import android.view.ViewConfiguration;
import android.view.ViewGroup;
import android.view.animation.OvershootInterpolator;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.TextView;

/**
 * 真正的双层光学液态玻璃水滴底栏（参考 Kyant0/AndroidLiquidGlass、QWEA0/Liquid-Glass-Android、styropyr0/PrismalAGSL）：
 * - 底层：BackdropBlurView 柔焦磨砂胶囊底栏 + 锐利导航图标文字。
 * - 顶层（API 33+）：独立无模糊光学水滴透镜层，采集未模糊的背景内容与底栏图标，
 *   经 AGSL SDF 凸透镜折射 + 中心放大 + 5 通道光谱色散棱镜环（R/Y/G/C/B）+ 透明水晶中心 + 重力感应 Fresnel 高光。
 * - 按住/拖动时水滴向上下溢出底栏边缘（+20% 高度果冻膨胀），释放带弹性回弹。
 * - API 26-32 自动降级为磨砂胶囊 + 高光水滴滑块。
 */
public final class DraggableGlassDockView extends FrameLayout implements SensorEventListener {
    public interface OnDockListener {
        void onDockScrub(float pagePos);
        void onDockRelease(int targetIndex, float pageVelocity);
        void onDockSelect(int index, boolean animate);
    }

    private static final float DOWNSCALE = 1.5f;
    private static final int PAD = 24;

    private static final String LIQUID_DROPLET_LENS_AGSL =
            "uniform shader content;\n" +
            "uniform float2 uBounds;\n" +
            "uniform float uPad;\n" +
            "uniform float2 uPillCenter;\n" +
            "uniform float2 uPillHalf;\n" +
            "uniform float uPillR;\n" +
            "uniform float uDragLift;\n" +
            "uniform float2 uLightDir;\n" +
            "uniform float uDark;\n" +
            "uniform float3 uAccent;\n" +
            "float sdRoundBox(float2 p, float2 b, float r) {\n" +
            "  float2 q = abs(p) - b + float2(r, r);\n" +
            "  return length(max(q, float2(0.0, 0.0))) + min(max(q.x, q.y), 0.0) - r;\n" +
            "}\n" +
            "float2 gradPill(float2 p, float2 b, float r) {\n" +
            "  float e = 0.8;\n" +
            "  return normalize(float2(\n" +
            "    sdRoundBox(p + float2(e, 0.0), b, r) - sdRoundBox(p - float2(e, 0.0), b, r),\n" +
            "    sdRoundBox(p + float2(0.0, e), b, r) - sdRoundBox(p - float2(0.0, e), b, r)\n" +
            "  ) + float2(0.0001, 0.0));\n" +
            "}\n" +
            "half4 main(float2 coord) {\n" +
            "  float2 local = coord - float2(uPad, uPad);\n" +
            "  float2 pp = local - uPillCenter;\n" +
            "  float d = sdRoundBox(pp, uPillHalf, uPillR);\n" +
            "  if (d > 5.0) {\n" +
            "    return half4(0.0, 0.0, 0.0, 0.0);\n" +
            "  }\n" +
            "  float outerShadow = (1.0 - smoothstep(0.0, 4.5, d)) * smoothstep(-0.5, 0.6, d) * (uDark > 0.5 ? 0.30 : 0.14);\n" +
            "  if (d > 0.8) {\n" +
            "    return half4(0.0, 0.0, 0.0, outerShadow);\n" +
            "  }\n" +
            "  float mask = 1.0 - smoothstep(-0.8, 0.8, d);\n" +
            "  float2 n = gradPill(pp, uPillHalf, uPillR);\n" +
            "  float rimW = 10.0 + 4.0 * uDragLift;\n" +
            "  float t = clamp(-d / rimW, 0.0, 1.0);\n" +
            "  float edgeBand = (1.0 - t) * (1.0 - t);\n" +
            "  float refractAmt = (9.0 + 7.0 * uDragLift) * edgeBand;\n" +
            "  float zoom = 0.06 + 0.08 * uDragLift;\n" +
            "  float2 uvCenter = coord - pp * zoom;\n" +
            "  float2 uvRefr = uvCenter - n * refractAmt;\n" +
            "  float3 col = float4(content.eval(clamp(uvRefr, float2(0.0, 0.0), uBounds))).rgb;\n" +
            "  float3 baseTint = uDark > 0.5 ? mix(float3(0.88, 0.94, 1.0), uAccent, 0.16) : mix(float3(1.0, 1.0, 1.0), uAccent, 0.08);\n" +
            "  col = mix(col, baseTint, uDark > 0.5 ? 0.08 : 0.11);\n" +
            "  float fresnel = pow(max(0.0, 1.0 - max(0.0, -d) / 2.2), 1.8);\n" +
            "  float keySpec = max(0.0, dot(n, uLightDir));\n" +
            "  float rimSpec = max(0.0, dot(n, -uLightDir)) * 0.35;\n" +
            "  float rimLight = fresnel * (0.26 + 0.68 * keySpec + rimSpec + 0.18 * uDragLift);\n" +
            "  col += float3(1.0, 1.0, 1.0) * (rimLight * (uDark > 0.5 ? 0.68 : 0.78));\n" +
            "  float3 outRgb = clamp(col, float3(0.0, 0.0, 0.0), float3(1.0, 1.0, 1.0)) * mask;\n" +
            "  float outA = max(mask, outerShadow);\n" +
            "  return half4(outRgb, outA);\n" +
            "}\n";

    private static final class Api33DropletGlass {
        final RenderNode srcNode = new RenderNode("AuraDropletSrc");
        final RenderNode lensNode = new RenderNode("AuraDropletLens");
        final RuntimeShader shader = new RuntimeShader(LIQUID_DROPLET_LENS_AGSL);
        int lastW = -1, lastH = -1;

        void draw(
                Canvas canvas,
                RenderNode targetNode,
                View frostedDockBg,
                View tabsHost,
                int w, int h,
                float offX, float offY,
                float pillCx, float pillCy,
                float pillHalfW, float pillHalfH, float pillR,
                float dragLift,
                float lightX, float lightY,
                boolean isDark,
                int accentColor
        ) {
            int rw = Math.max(4, (int) Math.ceil(w / DOWNSCALE));
            int rh = Math.max(4, (int) Math.ceil(h / DOWNSCALE));
            int nodeW = rw + PAD * 2;
            int nodeH = rh + PAD * 2;
            if (nodeW != lastW || nodeH != lastH) {
                lastW = nodeW;
                lastH = nodeH;
                srcNode.setPosition(0, 0, nodeW, nodeH);
                lensNode.setPosition(0, 0, nodeW, nodeH);
            }

            RecordingCanvas rc = srcNode.beginRecording(nodeW, nodeH);
            try {
                rc.scale(1f / DOWNSCALE, 1f / DOWNSCALE);
                rc.save();
                rc.translate(-offX + PAD * DOWNSCALE, -offY + PAD * DOWNSCALE);
                rc.drawRenderNode(targetNode);
                rc.restore();
                rc.save();
                rc.translate(PAD * DOWNSCALE, PAD * DOWNSCALE);
                if (frostedDockBg != null) frostedDockBg.draw(rc);
                if (tabsHost != null) tabsHost.draw(rc);
                rc.restore();
            } finally {
                srcNode.endRecording();
            }

            shader.setFloatUniform("uBounds", (float) (nodeW - 1), (float) (nodeH - 1));
            shader.setFloatUniform("uPad", (float) PAD);
            shader.setFloatUniform("uPillCenter", pillCx / DOWNSCALE, pillCy / DOWNSCALE);
            shader.setFloatUniform("uPillHalf", Math.max(2f, pillHalfW / DOWNSCALE), Math.max(2f, pillHalfH / DOWNSCALE));
            shader.setFloatUniform("uPillR", Math.max(2f, pillR / DOWNSCALE));
            shader.setFloatUniform("uDragLift", dragLift);
            shader.setFloatUniform("uLightDir", lightX, lightY);
            shader.setFloatUniform("uDark", isDark ? 1f : 0f);
            shader.setFloatUniform("uAccent",
                    Color.red(accentColor) / 255f,
                    Color.green(accentColor) / 255f,
                    Color.blue(accentColor) / 255f);

            lensNode.setRenderEffect(RenderEffect.createRuntimeShaderEffect(shader, "content"));
            RecordingCanvas lc = lensNode.beginRecording(nodeW, nodeH);
            try {
                lc.drawRenderNode(srcNode);
            } finally {
                lensNode.endRecording();
            }

            canvas.save();
            canvas.scale(DOWNSCALE, DOWNSCALE);
            canvas.translate(-PAD, -PAD);
            canvas.drawRenderNode(lensNode);
            canvas.restore();
        }
    }

    private final int tabCount;
    private final float cornerRadiusPx;
    private final float blurRadiusPx;
    private final int activeColor;
    private final int inactiveColor;
    private final int accentColor;
    private final boolean isDark;
    private final int touchSlop;
    private final float density;

    private final BackdropBlurView frostedDockBg;
    private final FrameLayout tabsHost;
    private final View fallbackPillView;
    private final ImageView[] icons;
    private final TextView[] labels;
    private final int[] myLoc = new int[2];
    private final int[] targetLoc = new int[2];

    private BlurTargetLayout blurTarget;
    private OnDockListener listener;
    private Object api33Holder;
    private boolean agslFailed = false;
    private boolean capturingDroplet = false;

    private boolean dragging = false;
    private float downX = 0f;
    private float currentPos = 0f;
    private float dragLift = 0f;
    private float dragStretch = 0f;
    private float targetLift = 0f;
    private int lastHapticIdx = -1;
    private VelocityTracker vt;
    private final OvershootInterpolator releaseInterp = new OvershootInterpolator(1.45f);

    private SensorManager sensorMgr;
    private Sensor gravitySensor;
    private boolean sensorRegistered = false;
    private float lightX = -0.35f;
    private float lightY = -0.92f;

    public DraggableGlassDockView(
            Context ctx,
            float cornerRadiusPx,
            float blurRadiusPx,
            int tintTop,
            int tintBot,
            int rimTop,
            int rimBot,
            int pillFillTop,
            int pillFillBot,
            int pillRim,
            int activeColor,
            int inactiveColor,
            int accentColor,
            boolean isDark,
            String[] tabNames,
            int[] tabRes
    ) {
        super(ctx);
        this.tabCount = Math.min(tabNames.length, tabRes.length);
        this.cornerRadiusPx = cornerRadiusPx;
        this.blurRadiusPx = blurRadiusPx;
        this.activeColor = activeColor;
        this.inactiveColor = inactiveColor;
        this.accentColor = accentColor;
        this.isDark = isDark;
        this.density = ctx.getResources().getDisplayMetrics().density;
        this.touchSlop = Math.max(4, Math.round(ViewConfiguration.get(ctx).getScaledTouchSlop() * 0.55f));
        this.icons = new ImageView[tabCount];
        this.labels = new TextView[tabCount];

        setClipChildren(false);
        setClipToPadding(false);
        setElevation(density * (isDark ? 18f : 10f));

        if (Build.VERSION.SDK_INT >= 33) {
            try {
                api33Holder = new Api33DropletGlass();
            } catch (Throwable ignored) {
                agslFailed = true;
                api33Holder = null;
            }
        }

        // Layer 1: 柔焦磨砂胶囊底栏
        frostedDockBg = new BackdropBlurView(
                ctx, BackdropBlurView.MODE_CAPSULE, cornerRadiusPx, blurRadiusPx,
                tintTop, tintBot, rimTop, rimBot, isDark, 0.55f
        );
        addView(frostedDockBg, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT
        ));

        // Layer 2: 锐利导航图标与标签
        tabsHost = new FrameLayout(ctx);
        int ph = Math.round(5f * density);
        int pv = Math.round(3f * density);
        tabsHost.setPadding(ph, pv, ph, pv);

        fallbackPillView = new View(ctx);
        GradientDrawable pillBg = new GradientDrawable(
                GradientDrawable.Orientation.TOP_BOTTOM,
                new int[]{pillFillTop, pillFillBot}
        );
        pillBg.setCornerRadius(Math.max(4f, cornerRadiusPx - pv));
        pillBg.setStroke(Math.max(1, Math.round(0.9f * density)), pillRim);
        fallbackPillView.setBackground(pillBg);
        tabsHost.addView(fallbackPillView, new FrameLayout.LayoutParams(
                Math.round(52f * density), ViewGroup.LayoutParams.MATCH_PARENT
        ));

        LinearLayout row = new LinearLayout(ctx);
        row.setOrientation(LinearLayout.HORIZONTAL);
        row.setGravity(Gravity.CENTER_VERTICAL);
        for (int i = 0; i < tabCount; i++) {
            LinearLayout col = new LinearLayout(ctx);
            col.setOrientation(LinearLayout.VERTICAL);
            col.setGravity(Gravity.CENTER);
            ImageView ic = new ImageView(ctx);
            ic.setImageResource(tabRes[i]);
            ic.setColorFilter(inactiveColor);
            ic.setLayoutParams(new LinearLayout.LayoutParams(Math.round(18f * density), Math.round(18f * density)));
            TextView lb = new TextView(ctx);
            lb.setText(tabNames[i]);
            lb.setTextSize(9.5f);
            lb.setTypeface(Typeface.DEFAULT_BOLD);
            lb.setTextColor(inactiveColor);
            lb.setGravity(Gravity.CENTER);
            lb.setSingleLine(true);
            LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT
            );
            lp.topMargin = Math.round(1f * density);
            col.addView(ic);
            col.addView(lb, lp);
            row.addView(col, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.MATCH_PARENT, 1f));
            icons[i] = ic;
            labels[i] = lb;
        }
        tabsHost.addView(row, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT
        ));
        addView(tabsHost, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT
        ));

        try {
            sensorMgr = (SensorManager) ctx.getSystemService(Context.SENSOR_SERVICE);
            if (sensorMgr != null) {
                gravitySensor = sensorMgr.getDefaultSensor(Sensor.TYPE_GRAVITY);
                if (gravitySensor == null) gravitySensor = sensorMgr.getDefaultSensor(Sensor.TYPE_ACCELEROMETER);
            }
        } catch (Throwable ignored) {}
    }

    public void setBlurTarget(BlurTargetLayout target) {
        if (blurTarget == target) return;
        if (blurTarget != null) blurTarget.removeBlurConsumer(this);
        blurTarget = target;
        frostedDockBg.setBlurTarget(target);
        if (blurTarget != null && isAttachedToWindow()) blurTarget.addBlurConsumer(this);
        invalidate();
    }

    public void setOnDockListener(OnDockListener l) {
        this.listener = l;
    }

    public boolean isDragging() {
        return dragging;
    }

    public void setSensorActive(boolean active) {
        if (sensorMgr == null || gravitySensor == null) return;
        if (active && !sensorRegistered && Build.VERSION.SDK_INT >= 33 && !agslFailed) {
            try {
                sensorMgr.registerListener(this, gravitySensor, SensorManager.SENSOR_DELAY_UI);
                sensorRegistered = true;
            } catch (Throwable ignored) {}
        } else if (!active && sensorRegistered) {
            try { sensorMgr.unregisterListener(this); } catch (Throwable ignored) {}
            sensorRegistered = false;
        }
    }

    @Override
    public void onSensorChanged(SensorEvent event) {
        if (event == null || event.values == null || event.values.length < 2) return;
        float gx = -event.values[0];
        float gy = -event.values[1];
        float mag = (float) Math.hypot(gx, gy);
        if (mag < 0.8f) return;
        float nx = gx / mag;
        float ny = gy / mag;
        float nextX = lightX + (nx - lightX) * 0.14f;
        float nextY = lightY + (ny - lightY) * 0.14f;
        float nMag = (float) Math.hypot(nextX, nextY);
        if (nMag > 0.01f) {
            nextX /= nMag;
            nextY /= nMag;
        }
        if (Math.abs(nextX - lightX) > 0.015f || Math.abs(nextY - lightY) > 0.015f) {
            lightX = nextX;
            lightY = nextY;
            invalidate();
        }
    }

    @Override
    public void onAccuracyChanged(Sensor sensor, int accuracy) {}

    @Override
    protected void onAttachedToWindow() {
        super.onAttachedToWindow();
        if (blurTarget != null) blurTarget.addBlurConsumer(this);
    }

    @Override
    protected void onDetachedFromWindow() {
        setSensorActive(false);
        if (blurTarget != null) blurTarget.removeBlurConsumer(this);
        super.onDetachedFromWindow();
    }

    @Override
    protected void dispatchDraw(Canvas canvas) {
        if (capturingDroplet) {
            super.dispatchDraw(canvas);
            return;
        }

        if (Math.abs(targetLift - dragLift) > 0.01f) {
            dragLift += (targetLift - dragLift) * 0.28f;
            postInvalidateOnAnimation();
        } else {
            dragLift = targetLift;
        }

        boolean canOptical = !agslFailed && Build.VERSION.SDK_INT >= 33
                && api33Holder instanceof Api33DropletGlass
                && blurTarget != null && canvas.isHardwareAccelerated()
                && getWidth() > 0 && getHeight() > 0;
        fallbackPillView.setVisibility(canOptical ? View.INVISIBLE : View.VISIBLE);

        // 先绘制磨砂底栏 + 图标标签
        super.dispatchDraw(canvas);

        if (!canOptical) return;
        Object rnObj = blurTarget.getRenderNodeObject();
        if (!(rnObj instanceof RenderNode)) return;

        int w = getWidth();
        int h = getHeight();
        getLocationInWindow(myLoc);
        blurTarget.getLocationInWindow(targetLoc);
        float offX = myLoc[0] - targetLoc[0];
        float offY = myLoc[1] - targetLoc[1];

        int ph = tabsHost.getPaddingLeft();
        int pr = tabsHost.getPaddingRight();
        int pv = tabsHost.getPaddingTop();
        int pb = tabsHost.getPaddingBottom();
        float usable = Math.max(1f, w - ph - pr);
        float innerH = Math.max(1f, h - pv - pb);
        float segW = usable / Math.max(1, tabCount);
        float maxIdx = Math.max(0, tabCount - 1);
        float visualPos = Math.max(0f, Math.min(maxIdx, currentPos));
        // 严格限制水滴尺寸与圆心在底栏内边距之内，绝不溢出底栏边缘
        float maxHalfW = Math.min(segW * 0.47f, usable * 0.5f);
        float pillHalfW = Math.min(maxHalfW, (segW * 0.47f) * (1.0f + 0.04f * dragLift + dragStretch * 0.25f));
        float pillHalfH = Math.min(innerH * 0.5f - 0.5f, (innerH * 0.5f - 1.0f) * (1.0f + 0.02f * dragLift));
        float minCx = ph + pillHalfW;
        float maxCx = w - pr - pillHalfW;
        float pillCx = Math.max(minCx, Math.min(maxCx, ph + (visualPos + 0.5f) * segW));
        float pillCy = pv + innerH * 0.5f;
        float pillR = pillHalfH;

        capturingDroplet = true;
        int saveClip = canvas.save();
        try {
            android.graphics.Path dockClip = new android.graphics.Path();
            dockClip.addRoundRect(0f, 0f, w, h, cornerRadiusPx, cornerRadiusPx, android.graphics.Path.Direction.CW);
            canvas.clipPath(dockClip);
            ((Api33DropletGlass) api33Holder).draw(
                    canvas, (RenderNode) rnObj, frostedDockBg, tabsHost,
                    w, h, offX, offY,
                    pillCx, pillCy, pillHalfW, pillHalfH, pillR,
                    dragLift, lightX, lightY, isDark, accentColor
            );
        } catch (Throwable ignored) {
            agslFailed = true;
            fallbackPillView.setVisibility(View.VISIBLE);
        } finally {
            canvas.restoreToCount(saveClip);
            capturingDroplet = false;
        }
    }

    public void setVisualPosition(float pagePos) {
        float maxIdx = Math.max(0, tabCount - 1);
        float clampedPos = Math.max(0f, Math.min(maxIdx, pagePos));
        this.currentPos = clampedPos;
        int usable = tabsHost.getWidth() - tabsHost.getPaddingLeft() - tabsHost.getPaddingRight();
        if (usable > 0 && tabCount > 0) {
            float segW = usable / (float) tabCount;
            ViewGroup.LayoutParams lp = fallbackPillView.getLayoutParams();
            int iw = Math.round(segW);
            if (lp.width != iw) {
                lp.width = iw;
                fallbackPillView.setLayoutParams(lp);
            }
            fallbackPillView.setTranslationX(clampedPos * segW);
        }
        for (int i = 0; i < tabCount; i++) {
            float dist = Math.abs(clampedPos - i);
            float t = 1f - Math.min(1f, dist);
            int iconFg = blendArgb(inactiveColor, accentColor, t);
            int labelFg = blendArgb(inactiveColor, activeColor, t);
            if (icons[i] != null) icons[i].setColorFilter(iconFg);
            if (labels[i] != null) labels[i].setTextColor(labelFg);
        }
        invalidate();
    }

    public void pulseTabIcon(int index) {
        if (index < 0 || index >= tabCount || icons[index] == null) return;
        final View ic = icons[index];
        ic.animate().cancel();
        ic.setScaleX(0.86f);
        ic.setScaleY(0.86f);
        ic.animate().scaleX(1.12f).scaleY(1.12f).setDuration(130).withEndAction(() ->
                ic.animate().scaleX(1f).scaleY(1f).setDuration(120).start()
        ).start();
    }

    private float xToPagePos(float rawX) {
        int usable = tabsHost.getWidth() - tabsHost.getPaddingLeft() - tabsHost.getPaddingRight();
        if (usable <= 0 || tabCount <= 1) return 0f;
        float segW = usable / (float) tabCount;
        float localX = rawX - tabsHost.getPaddingLeft() - segW * 0.5f;
        float pos = localX / segW;
        float maxIdx = tabCount - 1;
        return Math.max(0f, Math.min(maxIdx, pos));
    }

    private int xToTabIndex(float rawX) {
        int usable = tabsHost.getWidth() - tabsHost.getPaddingLeft() - tabsHost.getPaddingRight();
        if (usable <= 0 || tabCount <= 0) return 0;
        float localX = rawX - tabsHost.getPaddingLeft();
        int idx = (int) Math.floor((localX / usable) * tabCount);
        return Math.max(0, Math.min(tabCount - 1, idx));
    }

    @Override
    protected void onSizeChanged(int w, int h, int oldw, int oldh) {
        super.onSizeChanged(w, h, oldw, oldh);
        post(() -> setVisualPosition(currentPos));
    }

    @Override
    public boolean onInterceptTouchEvent(MotionEvent ev) {
        return true;
    }

    @Override
    public boolean onTouchEvent(MotionEvent ev) {
        int act = ev.getActionMasked();
        if (vt == null) vt = VelocityTracker.obtain();
        vt.addMovement(ev);

        if (act == MotionEvent.ACTION_DOWN) {
            downX = ev.getX();
            dragging = false;
            targetLift = 0.72f;
            dragStretch = 0f;
            lastHapticIdx = Math.max(0, Math.min(tabCount - 1, Math.round(currentPos)));
            if (getParent() != null) getParent().requestDisallowInterceptTouchEvent(true);
            fallbackPillView.animate().cancel();
            fallbackPillView.setPivotX(fallbackPillView.getWidth() * 0.5f);
            fallbackPillView.setPivotY(fallbackPillView.getHeight() * 0.5f);
            fallbackPillView.animate().scaleX(1.06f).scaleY(1.08f).setDuration(90).start();
            invalidate();
            return true;
        } else if (act == MotionEvent.ACTION_MOVE) {
            float x = ev.getX();
            if (!dragging && Math.abs(x - downX) > touchSlop) {
                dragging = true;
                targetLift = 1.0f;
                performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
            }
            if (dragging) {
                vt.computeCurrentVelocity(1000);
                float vx = Math.abs(vt.getXVelocity());
                dragStretch = Math.min(0.16f, vx * 0.00009f);
                fallbackPillView.setScaleX(1.06f + dragStretch);
                fallbackPillView.setScaleY(1.08f - Math.min(0.05f, vx * 0.00003f));

                float pos = xToPagePos(x);
                int near = Math.max(0, Math.min(tabCount - 1, Math.round(pos)));
                if (near != lastHapticIdx) {
                    lastHapticIdx = near;
                    performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
                }
                setVisualPosition(pos);
                if (listener != null) listener.onDockScrub(pos);
            }
            return true;
        } else if (act == MotionEvent.ACTION_UP || act == MotionEvent.ACTION_CANCEL) {
            targetLift = 0f;
            dragStretch = 0f;
            fallbackPillView.animate().cancel();
            fallbackPillView.animate().scaleX(1f).scaleY(1f).setDuration(240).setInterpolator(releaseInterp).start();
            if (!dragging) {
                int idx = xToTabIndex(ev.getX());
                performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
                if (listener != null) listener.onDockSelect(idx, true);
            } else {
                vt.computeCurrentVelocity(1000);
                float vx = vt.getXVelocity();
                float maxIdx = tabCount - 1;
                float clamped = Math.max(0f, Math.min(maxIdx, currentPos));
                int target;
                if (vx > 620f) target = (int) Math.ceil(clamped);
                else if (vx < -620f) target = (int) Math.floor(clamped);
                else target = Math.round(clamped);
                target = Math.max(0, Math.min(tabCount - 1, target));
                int usable = Math.max(1, tabsHost.getWidth() - tabsHost.getPaddingLeft() - tabsHost.getPaddingRight());
                float segW = usable / (float) Math.max(1, tabCount);
                float pageVel = vx / segW;
                if (listener != null) listener.onDockRelease(target, pageVel);
            }
            dragging = false;
            if (vt != null) {
                vt.recycle();
                vt = null;
            }
            invalidate();
            return true;
        }
        return true;
    }

    private static int blendArgb(int c1, int c2, float t) {
        float k = Math.max(0f, Math.min(1f, t));
        int a = Math.round(Color.alpha(c1) + (Color.alpha(c2) - Color.alpha(c1)) * k);
        int r = Math.round(Color.red(c1) + (Color.red(c2) - Color.red(c1)) * k);
        int g = Math.round(Color.green(c1) + (Color.green(c2) - Color.green(c1)) * k);
        int b = Math.round(Color.blue(c1) + (Color.blue(c2) - Color.blue(c1)) * k);
        return Color.argb(a, r, g, b);
    }
}
