package com.auraisle.companion;

import android.os.SystemClock;

import java.util.Arrays;

/**
 * Snapcast 式 16 样本低 RTT 中值时钟偏移滤波器。
 * 约定：`offsetUs = hostUs - localUs`（即 `hostTime ≈ localTime + offsetUs`）。
 */
public final class AudioClockSync {
    private static final int CAP = 16;
    private final long[] rtts = new long[CAP];
    private final long[] offsets = new long[CAP];
    private int count = 0;
    private int writeIdx = 0;
    private long sampleTotal = 0;
    private volatile long filteredOffsetUs = 0;
    private volatile float bestRttMs = 0f;
    private boolean initialized = false;

    public static long localClockUs() {
        return SystemClock.elapsedRealtimeNanos() / 1000L;
    }

    public synchronized void addSample(long t0, long t1, long t2, long t3) {
        if (t3 < t0 || t2 < t1) return;
        long procUs = Math.max(0L, t2 - t1);
        long rawRtt = Math.max(0L, t3 - t0);
        long rtt = Math.max(0L, rawRtt - procUs);
        if (rtt > 500_000L) return;
        long offset = ((t1 - t0) + (t2 - t3)) / 2L;

        rtts[writeIdx] = rtt;
        offsets[writeIdx] = offset;
        writeIdx = (writeIdx + 1) % CAP;
        if (count < CAP) count++;
        sampleTotal++;

        long[] orderRtt = new long[count];
        long[] orderOff = new long[count];
        for (int i = 0; i < count; i++) {
            orderRtt[i] = rtts[i];
            orderOff[i] = offsets[i];
        }
        // 按 RTT 升序选择排序（CAP <= 16，零分配压力）
        for (int i = 0; i < count - 1; i++) {
            int minI = i;
            for (int j = i + 1; j < count; j++) {
                if (orderRtt[j] < orderRtt[minI]) minI = j;
            }
            if (minI != i) {
                long tr = orderRtt[i]; orderRtt[i] = orderRtt[minI]; orderRtt[minI] = tr;
                long to = orderOff[i]; orderOff[i] = orderOff[minI]; orderOff[minI] = to;
            }
        }
        bestRttMs = orderRtt[0] / 1000f;
        int keep = Math.max(1, count / 2);
        long[] bestOffs = Arrays.copyOf(orderOff, keep);
        Arrays.sort(bestOffs);
        long median = (keep % 2 == 0)
                ? (bestOffs[keep / 2 - 1] + bestOffs[keep / 2]) / 2L
                : bestOffs[keep / 2];

        if (!initialized || sampleTotal <= 3) {
            filteredOffsetUs = median;
            initialized = true;
        } else {
            double diff = median - filteredOffsetUs;
            filteredOffsetUs = Math.round(filteredOffsetUs + 0.25 * diff);
        }
    }

    public long getOffsetUs() { return filteredOffsetUs; }
    public float getBestRttMs() { return bestRttMs; }
    public synchronized long getSamples() { return sampleTotal; }

    public synchronized void reset() {
        count = 0;
        writeIdx = 0;
        sampleTotal = 0;
        filteredOffsetUs = 0;
        bestRttMs = 0f;
        initialized = false;
    }
}
