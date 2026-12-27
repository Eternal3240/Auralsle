package com.auraisle.companion;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.RecordingCanvas;
import android.graphics.RenderNode;
import android.os.Build;
import android.view.View;
import android.widget.FrameLayout;

import java.util.ArrayList;
import java.util.List;

/**
 * 1:1 复刻 Dimezis/BlurView v3 的 BlurTarget 架构。
 * 在正常硬件绘制帧中把子层级（含 SpringPagerLayout.scrollX、ScrollView.scrollY 与所有动画）
 * 同步录制进自有 RenderNode；兄弟层级的 BackdropBlurView 直接读取同一个 RenderNode，
 * 彻底消除嵌套 target.draw(rc) 丢失 scrollX 以及 saveLayer(DST_IN) 破坏模糊路径的问题。
 */
public final class BlurTargetLayout extends FrameLayout {
    private final List<View> consumers = new ArrayList<>();
    private int bgColor = 0xFF0D1117;
    private Object api31Holder;
    private boolean notifying = false;

    /** 隔离 API 31+ RenderNode 调用，保证 API 26-30 安全运行。 */
    private static final class Api31Target {
        final RenderNode node = new RenderNode("AuraBlurTarget");
        boolean recorded = false;
    }

    public BlurTargetLayout(Context context) {
        super(context);
        setWillNotDraw(false);
        if (Build.VERSION.SDK_INT >= 31) {
            try {
                api31Holder = new Api31Target();
            } catch (Throwable ignored) {
                api31Holder = null;
            }
        }
    }

    public void setBackdropColor(int color) {
        this.bgColor = color;
        setBackgroundColor(color);
        invalidate();
        notifyBlurConsumers();
    }

    public int getBackdropColor() {
        return bgColor;
    }

    public void addBlurConsumer(View v) {
        if (v != null && !consumers.contains(v)) {
            consumers.add(v);
        }
    }

    public void removeBlurConsumer(View v) {
        consumers.remove(v);
    }

    public void notifyBlurConsumers() {
        if (notifying || consumers.isEmpty()) return;
        notifying = true;
        try {
            for (int i = 0; i < consumers.size(); i++) {
                View c = consumers.get(i);
                if (c != null && c.isShown()) {
                    c.invalidate();
                }
            }
        } finally {
            notifying = false;
        }
    }

    /** 滚动（scrollX / scrollY）变化时调用，强制重录 RenderNode 并同步刷新顶/底模糊层。 */
    public void invalidateWithConsumers() {
        invalidate();
        notifyBlurConsumers();
    }

    /** API 31+ 返回已录制的 RenderNode，否则返回 null。 */
    public Object getRenderNodeObject() {
        if (Build.VERSION.SDK_INT >= 31 && api31Holder != null) {
            Api31Target t = (Api31Target) api31Holder;
            return t.recorded ? t.node : null;
        }
        return null;
    }

    /** API 26-30 降级快照绘制。 */
    public void drawSnapshotToCanvas(Canvas c) {
        c.drawColor(bgColor);
        super.dispatchDraw(c);
    }

    @Override
    protected void dispatchDraw(Canvas canvas) {
        if (Build.VERSION.SDK_INT >= 31
                && api31Holder != null
                && canvas.isHardwareAccelerated()
                && getWidth() > 0
                && getHeight() > 0) {
            Api31Target t = (Api31Target) api31Holder;
            try {
                t.node.setPosition(0, 0, getWidth(), getHeight());
                RecordingCanvas rc = t.node.beginRecording(getWidth(), getHeight());
                try {
                    rc.drawColor(bgColor);
                    super.dispatchDraw(rc);
                } finally {
                    t.node.endRecording();
                }
                t.recorded = true;
                canvas.drawRenderNode(t.node);
                return;
            } catch (Throwable ignored) {
                t.recorded = false;
            }
        }
        super.dispatchDraw(canvas);
    }

    @Override
    public void onDescendantInvalidated(View child, View target) {
        super.onDescendantInvalidated(child, target);
        // 子视图（如滑动中的 ScrollView 或 SpringPagerLayout）重绘时，同步刷新本节点录制与模糊层
        invalidate();
        notifyBlurConsumers();
    }

    @Override
    protected void onSizeChanged(int w, int h, int oldw, int oldh) {
        super.onSizeChanged(w, h, oldw, oldh);
        notifyBlurConsumers();
    }
}
