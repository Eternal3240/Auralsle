package com.auraisle.companion;

import android.Manifest;
import android.app.Activity;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.pm.PackageManager;
import android.graphics.Bitmap;
import android.graphics.Color;
import android.graphics.SurfaceTexture;
import android.graphics.drawable.GradientDrawable;
import android.hardware.camera2.CameraCaptureSession;
import android.hardware.camera2.CameraCharacteristics;
import android.hardware.camera2.CameraDevice;
import android.hardware.camera2.CameraManager;
import android.hardware.camera2.CaptureRequest;
import android.hardware.camera2.params.StreamConfigurationMap;
import android.os.Bundle;
import android.os.Handler;
import android.os.HandlerThread;
import android.os.Looper;
import android.util.Size;
import android.view.Gravity;
import android.view.Surface;
import android.view.TextureView;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowManager;
import android.widget.Button;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.TextView;
import android.widget.Toast;

import org.json.JSONObject;

import java.io.ByteArrayOutputStream;
import java.io.OutputStream;
import java.net.Inet4Address;
import java.net.InetAddress;
import java.net.NetworkInterface;
import java.net.ServerSocket;
import java.net.Socket;
import java.nio.charset.StandardCharsets;
import java.util.Collections;
import java.util.Enumeration;
import java.util.concurrent.atomic.AtomicBoolean;

/**
 * 手机相机秒传粘贴 / 离线 OCR / 局域网 MJPEG 无线摄像头（供 OBS / 浏览器直接拉流）。
 * 无白边、无阴影，跟随深色无干扰相机观感。
 */
public class CameraSnapActivity extends Activity {
    private static final int REQ_CAMERA = 4001;
    private static final int MJPEG_PORT = 45890;

    private Prefs prefs;
    private TextureView previewView;
    private TextView statusTv;
    private Button mjpegBtn;
    private CameraDevice cameraDevice;
    private CameraCaptureSession captureSession;
    private HandlerThread camThread;
    private Handler camHandler;
    private final Handler main = new Handler(Looper.getMainLooper());
    private final AtomicBoolean busySnap = new AtomicBoolean(false);
    private final AtomicBoolean mjpegRunning = new AtomicBoolean(false);
    private volatile ServerSocket mjpegServer;
    private volatile byte[] latestJpeg = new byte[0];

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        AuraClient.init(this);
        prefs = new Prefs(this);

        FrameLayout root = new FrameLayout(this);
        root.setBackgroundColor(0xFF070A10);

        previewView = new TextureView(this);
        root.addView(previewView, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

        LinearLayout topBar = new LinearLayout(this);
        topBar.setOrientation(LinearLayout.HORIZONTAL);
        topBar.setGravity(Gravity.CENTER_VERTICAL);
        topBar.setPadding(dp(12), dp(10), dp(12), dp(10));
        topBar.setBackgroundColor(0x88090E18);

        Button closeBtn = pillBtn("返回", 0xFF1E293B, Color.WHITE);
        closeBtn.setOnClickListener(v -> finish());
        mjpegBtn = pillBtn("🎥 开启局域网摄像头", 0xFF1E293B, 0xFF93C5FD);
        mjpegBtn.setOnClickListener(v -> toggleMjpegServer());
        topBar.addView(closeBtn);
        topBar.addView(hspace(8));
        topBar.addView(mjpegBtn, new LinearLayout.LayoutParams(0, dp(36), 1f));
        root.addView(topBar, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.TOP));

        LinearLayout bottom = new LinearLayout(this);
        bottom.setOrientation(LinearLayout.VERTICAL);
        bottom.setPadding(dp(14), dp(12), dp(14), dp(22));
        bottom.setBackgroundColor(0xB0090E18);

        statusTv = new TextView(this);
        statusTv.setText("对准文档或实物，一键直贴到电脑光标处");
        statusTv.setTextColor(0xFFCBD5E1);
        statusTv.setTextSize(12f);
        statusTv.setGravity(Gravity.CENTER);
        statusTv.setOnClickListener(v -> {
            if (mjpegRunning.get()) {
                String url = "http://" + getLocalIp() + ":" + MJPEG_PORT + "/stream.mjpg";
                ClipboardManager cm = (ClipboardManager) getSystemService(Context.CLIPBOARD_SERVICE);
                if (cm != null) cm.setPrimaryClip(ClipData.newPlainText("MJPEG URL", url));
                Toast.makeText(this, "已复制视频流地址：" + url, Toast.LENGTH_SHORT).show();
            }
        });
        bottom.addView(statusTv);

        LinearLayout btns = new LinearLayout(this);
        btns.setOrientation(LinearLayout.HORIZONTAL);
        LinearLayout.LayoutParams blp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        blp.topMargin = dp(10);
        AuraTheme th = AuraTheme.resolve(this, prefs);
        Button imgBtn = pillBtn("拍照粘贴图片", th.cAccent, Color.WHITE);
        imgBtn.setOnClickListener(v -> snapAndSend(false));
        Button ocrBtn = pillBtn("拍照 OCR 粘贴", 0xFF0F766E, Color.WHITE);
        ocrBtn.setOnClickListener(v -> snapAndSend(true));
        btns.addView(imgBtn, new LinearLayout.LayoutParams(0, dp(46), 1f));
        btns.addView(hspace(10));
        btns.addView(ocrBtn, new LinearLayout.LayoutParams(0, dp(46), 1f));
        bottom.addView(btns, blp);

        root.addView(bottom, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.BOTTOM));

        setContentView(root);
        previewView.setSurfaceTextureListener(new TextureView.SurfaceTextureListener() {
            @Override public void onSurfaceTextureAvailable(SurfaceTexture st, int w, int h) { openCameraIfAllowed(); }
            @Override public void onSurfaceTextureSizeChanged(SurfaceTexture st, int w, int h) {}
            @Override public boolean onSurfaceTextureDestroyed(SurfaceTexture st) { return true; }
            @Override public void onSurfaceTextureUpdated(SurfaceTexture st) {}
        });
    }

    @Override
    protected void onResume() {
        super.onResume();
        startCamThread();
        if (previewView.isAvailable()) openCameraIfAllowed();
    }

    @Override
    protected void onPause() {
        stopMjpegServer();
        closeCamera();
        stopCamThread();
        super.onPause();
    }

    @Override
    public void onRequestPermissionsResult(int req, String[] perms, int[] grants) {
        if (req == REQ_CAMERA && grants.length > 0 && grants[0] == PackageManager.PERMISSION_GRANTED) {
            openCameraIfAllowed();
        } else {
            Toast.makeText(this, "需要相机权限才能使用拍照快传", Toast.LENGTH_SHORT).show();
        }
    }

    private void startCamThread() {
        if (camThread != null) return;
        camThread = new HandlerThread("aura-cam-snap");
        camThread.start();
        camHandler = new Handler(camThread.getLooper());
    }

    private void stopCamThread() {
        if (camThread == null) return;
        camThread.quitSafely();
        try { camThread.join(350); } catch (InterruptedException ignored) {}
        camThread = null;
        camHandler = null;
    }

    private void openCameraIfAllowed() {
        if (checkSelfPermission(Manifest.permission.CAMERA) != PackageManager.PERMISSION_GRANTED) {
            requestPermissions(new String[]{Manifest.permission.CAMERA}, REQ_CAMERA);
            return;
        }
        try {
            CameraManager cm = (CameraManager) getSystemService(CAMERA_SERVICE);
            if (cm == null) return;
            String camId = null;
            for (String id : cm.getCameraIdList()) {
                CameraCharacteristics cc = cm.getCameraCharacteristics(id);
                Integer f = cc.get(CameraCharacteristics.LENS_FACING);
                if (f != null && f == CameraCharacteristics.LENS_FACING_BACK) {
                    camId = id;
                    break;
                }
            }
            if (camId == null && cm.getCameraIdList().length > 0) camId = cm.getCameraIdList()[0];
            if (camId == null) return;
            CameraCharacteristics cc = cm.getCameraCharacteristics(camId);
            StreamConfigurationMap map = cc.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP);
            Size chosen = new Size(1280, 720);
            if (map != null) {
                Size[] sizes = map.getOutputSizes(SurfaceTexture.class);
                if (sizes != null) {
                    for (Size s : sizes) {
                        if (s.getWidth() >= 640 && s.getWidth() <= 1280 && s.getHeight() <= 960) {
                            chosen = s;
                            break;
                        }
                    }
                }
            }
            final Size pSize = chosen;
            cm.openCamera(camId, new CameraDevice.StateCallback() {
                @Override public void onOpened(CameraDevice cam) {
                    cameraDevice = cam;
                    startPreview(pSize);
                }
                @Override public void onDisconnected(CameraDevice cam) { cam.close(); cameraDevice = null; }
                @Override public void onError(CameraDevice cam, int err) { cam.close(); cameraDevice = null; }
            }, camHandler);
        } catch (Throwable e) {
            Toast.makeText(this, "打开相机失败：" + e.getMessage(), Toast.LENGTH_SHORT).show();
        }
    }

    private void startPreview(Size sz) {
        try {
            SurfaceTexture st = previewView.getSurfaceTexture();
            if (st == null || cameraDevice == null) return;
            st.setDefaultBufferSize(sz.getWidth(), sz.getHeight());
            Surface s = new Surface(st);
            final CaptureRequest.Builder req = cameraDevice.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW);
            req.addTarget(s);
            req.set(CaptureRequest.CONTROL_AF_MODE, CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_PICTURE);
            cameraDevice.createCaptureSession(Collections.singletonList(s), new CameraCaptureSession.StateCallback() {
                @Override public void onConfigured(CameraCaptureSession sess) {
                    captureSession = sess;
                    try { sess.setRepeatingRequest(req.build(), null, camHandler); } catch (Throwable ignored) {}
                }
                @Override public void onConfigureFailed(CameraCaptureSession sess) {}
            }, camHandler);
        } catch (Throwable ignored) {}
    }

    private void closeCamera() {
        try { if (captureSession != null) { captureSession.close(); captureSession = null; } } catch (Throwable ignored) {}
        try { if (cameraDevice != null) { cameraDevice.close(); cameraDevice = null; } } catch (Throwable ignored) {}
    }

    private byte[] capturePreviewJpeg(int maxW, int quality) {
        Bitmap bmp = previewView.getBitmap();
        if (bmp == null) return null;
        try {
            Bitmap scaled = bmp;
            if (bmp.getWidth() > maxW) {
                int nh = Math.max(2, Math.round(bmp.getHeight() * (maxW / (float) bmp.getWidth())));
                scaled = Bitmap.createScaledBitmap(bmp, maxW, nh, true);
            }
            ByteArrayOutputStream bos = new ByteArrayOutputStream();
            scaled.compress(Bitmap.CompressFormat.JPEG, quality, bos);
            if (scaled != bmp) scaled.recycle();
            bmp.recycle();
            return bos.toByteArray();
        } catch (Throwable ignored) {
            return null;
        }
    }

    private void snapAndSend(final boolean ocrMode) {
        if (!busySnap.compareAndSet(false, true)) return;
        statusTv.setText(ocrMode ? "正在拍照并识别文字…" : "正在发送照片到电脑…");
        final byte[] jpg = capturePreviewJpeg(1280, 86);
        if (jpg == null || jpg.length == 0) {
            busySnap.set(false);
            statusTv.setText("取景画面未就绪");
            return;
        }
        new Thread(() -> {
            try {
                final JSONObject res = AuraClient.postCameraPaste(prefs, jpg, ocrMode, true);
                main.post(() -> {
                    if (res != null && res.optBoolean("ok", false)) {
                        String txt = res.optString("text", "");
                        if (ocrMode && !txt.isEmpty()) {
                            String shortT = txt.length() > 36 ? txt.substring(0, 36) + "…" : txt;
                            statusTv.setText("✓ OCR 已粘贴：" + shortT);
                            Toast.makeText(this, "OCR 已粘贴到电脑", Toast.LENGTH_SHORT).show();
                        } else {
                            statusTv.setText("✓ 照片已粘贴到电脑光标处");
                            Toast.makeText(this, "照片已发送到电脑", Toast.LENGTH_SHORT).show();
                        }
                    } else {
                        String err = res != null ? res.optString("error", "失败") : "需要信任设备或连接电脑";
                        statusTv.setText("发送失败：" + err);
                    }
                    busySnap.set(false);
                });
            } catch (Throwable e) {
                main.post(() -> {
                    statusTv.setText("发送失败：" + e.getMessage());
                    busySnap.set(false);
                });
            }
        }, "aura-cam-upload").start();
    }

    private void toggleMjpegServer() {
        if (mjpegRunning.get()) {
            stopMjpegServer();
            mjpegBtn.setText("🎥 开启局域网摄像头");
            mjpegBtn.setBackground(round(0xFF1E293B, 10));
            statusTv.setText("已停止局域网视频流");
            return;
        }
        mjpegRunning.set(true);
        final String url = "http://" + getLocalIp() + ":" + MJPEG_PORT + "/stream.mjpg";
        mjpegBtn.setText("⏹ 停止视频流");
        mjpegBtn.setBackground(round(0xFF991B1B, 10));
        statusTv.setText("OBS / 浏览器拉流（点击复制）：" + url);

        // 帧采集线程 (~12 FPS)
        new Thread(() -> {
            while (mjpegRunning.get()) {
                byte[] jpg = capturePreviewJpeg(960, 70);
                if (jpg != null && jpg.length > 0) latestJpeg = jpg;
                try { Thread.sleep(80L); } catch (InterruptedException ignored) { break; }
            }
        }, "aura-mjpeg-cap").start();

        // HTTP MJPEG 推流线程
        new Thread(() -> {
            try (ServerSocket srv = new ServerSocket(MJPEG_PORT)) {
                mjpegServer = srv;
                while (mjpegRunning.get()) {
                    final Socket cli = srv.accept();
                    new Thread(() -> serveMjpegClient(cli), "aura-mjpeg-cli").start();
                }
            } catch (Throwable ignored) {}
        }, "aura-mjpeg-srv").start();
    }

    private void serveMjpegClient(Socket cli) {
        try (Socket s = cli; OutputStream out = s.getOutputStream()) {
            String hdr = "HTTP/1.1 200 OK\r\n"
                    + "Content-Type: multipart/x-mixed-replace; boundary=frame\r\n"
                    + "Cache-Control: no-store\r\n"
                    + "Connection: close\r\n\r\n";
            out.write(hdr.getBytes(StandardCharsets.US_ASCII));
            while (mjpegRunning.get() && !s.isClosed()) {
                byte[] frame = latestJpeg;
                if (frame != null && frame.length > 0) {
                    String fh = "--frame\r\nContent-Type: image/jpeg\r\nContent-Length: "
                            + frame.length + "\r\n\r\n";
                    out.write(fh.getBytes(StandardCharsets.US_ASCII));
                    out.write(frame);
                    out.write("\r\n".getBytes(StandardCharsets.US_ASCII));
                    out.flush();
                }
                Thread.sleep(80L);
            }
        } catch (Throwable ignored) {}
    }

    private void stopMjpegServer() {
        mjpegRunning.set(false);
        try {
            ServerSocket srv = mjpegServer;
            mjpegServer = null;
            if (srv != null) srv.close();
        } catch (Throwable ignored) {}
    }

    private String getLocalIp() {
        try {
            String prefIp = AuraClient.getPrimaryLanIpForHost(this, new Prefs(this).getHost());
            if (prefIp != null && !prefIp.isEmpty()) return prefIp;
        } catch (Throwable ignored) {}
        try {
            Enumeration<NetworkInterface> nics = NetworkInterface.getNetworkInterfaces();
            while (nics.hasMoreElements()) {
                NetworkInterface ni = nics.nextElement();
                if (ni.isLoopback() || !ni.isUp()) continue;
                Enumeration<InetAddress> addrs = ni.getInetAddresses();
                while (addrs.hasMoreElements()) {
                    InetAddress a = addrs.nextElement();
                    if (a instanceof Inet4Address && !a.isLoopbackAddress()) {
                        return a.getHostAddress();
                    }
                }
            }
        } catch (Throwable ignored) {}
        return "127.0.0.1";
    }

    private Button pillBtn(String txt, int bg, int fg) {
        Button b = new Button(this);
        b.setAllCaps(false);
        b.setText(txt);
        b.setTextSize(12.5f);
        b.setTextColor(fg);
        b.setBackground(round(bg, 10));
        b.setPadding(dp(12), dp(6), dp(12), dp(6));
        b.setElevation(0f);
        b.setStateListAnimator(null);
        return b;
    }

    private GradientDrawable round(int color, int r) {
        GradientDrawable d = new GradientDrawable();
        d.setColor(color);
        d.setCornerRadius(dp(r));
        return d;
    }

    private View hspace(int w) {
        View v = new View(this);
        v.setLayoutParams(new LinearLayout.LayoutParams(dp(w), 1));
        return v;
    }

    private int dp(int v) {
        return Math.round(v * getResources().getDisplayMetrics().density);
    }
}
