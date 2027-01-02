package com.auraisle.companion;

import android.content.ContentResolver;
import android.content.ContentValues;
import android.content.Context;
import android.net.Uri;
import android.os.Build;
import android.os.Environment;
import android.provider.MediaStore;

import java.io.File;
import java.io.FileWriter;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import java.text.SimpleDateFormat;
import java.util.ArrayDeque;
import java.util.Date;
import java.util.Locale;

/**
 * 音频共享诊断日志器：内存环形缓冲（180 行）+ 私有文件落盘（上限 512KB），支持导出到 Download/AuraIsle。
 */
public final class AudioDiagLog {
    private static final int MAX_LINES = 180;
    private static final long MAX_FILE_BYTES = 512L * 1024L;
    private static final ArrayDeque<String> LINES = new ArrayDeque<>(MAX_LINES);
    private static final SimpleDateFormat FMT = new SimpleDateFormat("HH:mm:ss.SSS", Locale.US);
    private static volatile File logFile;

    private AudioDiagLog() {}

    public static synchronized void init(Context ctx) {
        if (ctx == null) return;
        File dir = ctx.getExternalFilesDir(null);
        if (dir == null) dir = ctx.getFilesDir();
        logFile = new File(dir, "audio-share-diag.log");
    }

    public static void log(String tag, String msg) {
        String ts;
        synchronized (FMT) {
            ts = FMT.format(new Date());
        }
        String line = "[" + ts + "] [" + tag + "] " + (msg == null ? "" : msg);
        File f;
        synchronized (LINES) {
            if (LINES.size() >= MAX_LINES) LINES.removeFirst();
            LINES.addLast(line);
            f = logFile;
        }
        if (f != null) {
            try {
                boolean truncate = f.exists() && f.length() > MAX_FILE_BYTES;
                try (FileWriter fw = new FileWriter(f, !truncate)) {
                    fw.write(line);
                    fw.write('\n');
                }
            } catch (Throwable ignored) {}
        }
    }

    public static String dumpText() {
        StringBuilder sb = new StringBuilder();
        synchronized (LINES) {
            for (String s : LINES) {
                sb.append(s).append('\n');
            }
        }
        return sb.toString().trim();
    }

    public static synchronized void clear() {
        synchronized (LINES) {
            LINES.clear();
        }
        File f = logFile;
        if (f != null) {
            try (FileWriter fw = new FileWriter(f, false)) {
                fw.write("");
            } catch (Throwable ignored) {}
        }
    }

    public static Uri exportToDownloads(Context ctx) {
        String content = dumpText();
        if (content.isEmpty()) content = "(暂无音频共享诊断日志)\n";
        byte[] raw = content.getBytes(StandardCharsets.UTF_8);
        if (Build.VERSION.SDK_INT >= 29) {
            Uri pending = null;
            try {
                ContentResolver cr = ctx.getContentResolver();
                ContentValues cv = new ContentValues();
                cv.put(MediaStore.Downloads.DISPLAY_NAME, "AuraIsle-audio-diag.log");
                cv.put(MediaStore.Downloads.MIME_TYPE, "text/plain");
                cv.put(MediaStore.Downloads.RELATIVE_PATH, Environment.DIRECTORY_DOWNLOADS + "/AuraIsle");
                cv.put(MediaStore.Downloads.IS_PENDING, 1);
                pending = cr.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, cv);
                if (pending == null) return null;
                try (OutputStream os = cr.openOutputStream(pending)) {
                    if (os == null) throw new IllegalStateException("openOutputStream null");
                    os.write(raw);
                    os.flush();
                }
                ContentValues done = new ContentValues();
                done.put(MediaStore.Downloads.IS_PENDING, 0);
                cr.update(pending, done, null, null);
                return pending;
            } catch (Throwable e) {
                if (pending != null) {
                    try { ctx.getContentResolver().delete(pending, null, null); } catch (Throwable ignored) {}
                }
                return null;
            }
        } else {
            try {
                File dir = ctx.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS);
                if (dir == null) return null;
                if (!dir.exists()) dir.mkdirs();
                File out = new File(dir, "AuraIsle-audio-diag.log");
                try (FileWriter fw = new FileWriter(out, false)) {
                    fw.write(content);
                }
                return Uri.fromFile(out);
            } catch (Throwable ignored) {
                return null;
            }
        }
    }
}
