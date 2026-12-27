package com.auraisle.companion;

import android.Manifest;
import android.app.Activity;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.ImageFormat;
import android.graphics.Paint;
import android.graphics.PorterDuff;
import android.graphics.PorterDuffXfermode;
import android.graphics.RectF;
import android.graphics.SurfaceTexture;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.hardware.camera2.CameraCaptureSession;
import android.hardware.camera2.CameraCharacteristics;
import android.hardware.camera2.CameraDevice;
import android.hardware.camera2.CameraManager;
import android.hardware.camera2.CaptureRequest;
import android.hardware.camera2.params.StreamConfigurationMap;
import android.media.Image;
import android.media.ImageReader;
import android.net.Uri;
import android.os.Bundle;
import android.os.Handler;
import android.os.HandlerThread;
import android.util.Size;
import android.view.Gravity;
import android.view.Surface;
import android.view.TextureView;
import android.view.View;
import android.view.ViewGroup;
import android.widget.Button;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.TextView;
import android.widget.Toast;

import com.google.zxing.BinaryBitmap;
import com.google.zxing.DecodeHintType;
import com.google.zxing.MultiFormatReader;
import com.google.zxing.PlanarYUVLuminanceSource;
import com.google.zxing.RGBLuminanceSource;
import com.google.zxing.Result;
import com.google.zxing.common.HybridBinarizer;

import java.io.InputStream;
import java.nio.ByteBuffer;
import java.util.Arrays;
import java.util.EnumMap;
import java.util.Map;
import java.util.concurrent.atomic.AtomicBoolean;

/**
 * 原生 Camera2 + Apache-2.0 ZXing Core 扫码界面。
 * 支持实时扫描电脑二维码、手电筒开关与从相册识别。
 */
public class QrScanActivity extends Activity {
    public static final String EXTRA_QR_RESULT = "qr_result";
    public static final String EXTRA_HINT = "qr_hint";
    private static final int REQ_CAMERA = 3001;
    private static final int REQ_GALLERY = 3002;

    private TextureView previewView;
    private HandlerThread camThread;
    private Handler camHandler;
    private CameraDevice cameraDevice;
    private CameraCaptureSession captureSession;
    private CaptureRequest.Builder previewBuilder;
    private ImageReader imageReader;
    private String backCamId;
    private boolean torchOn = false;
    private final AtomicBoolean done = new AtomicBoolean(false);
    private final AtomicBoolean decoding = new AtomicBoolean(false);
    private final MultiFormatReader qrReader = new MultiFormatReader();

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        FrameLayout root = new FrameLayout(this);
        root.setBackgroundColor(Color.BLACK);

        previewView = new TextureView(this);
        root.addView(previewView, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT
        ));

        View overlay = new ScanOverlayView(this);
        root.addView(overlay, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT
        ));

        String hint = getIntent() != null ? getIntent().getStringExtra(EXTRA_HINT) : null;
        TextView tip = new TextView(this);
        tip.setText(hint != null && !hint.trim().isEmpty() ? hint : "将电脑「灵屿快传」二维码置于框内");
        tip.setTextColor(Color.WHITE);
        tip.setTextSize(14f);
        tip.setTypeface(Typeface.DEFAULT_BOLD);
        tip.setGravity(Gravity.CENTER);
        FrameLayout.LayoutParams tipLp = new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.TOP | Gravity.CENTER_HORIZONTAL
        );
        tipLp.topMargin = dp(76);
        root.addView(tip, tipLp);

        LinearLayout bot = new LinearLayout(this);
        bot.setOrientation(LinearLayout.HORIZONTAL);
        bot.setGravity(Gravity.CENTER);
        Button torchBtn = pillBtn("手电筒");
        torchBtn.setOnClickListener(v -> toggleTorch(torchBtn));
        Button albumBtn = pillBtn("相册选图");
        albumBtn.setOnClickListener(v -> {
            Intent i = new Intent(Intent.ACTION_GET_CONTENT);
            i.setType("image/*");
            startActivityForResult(Intent.createChooser(i, "选择二维码图片"), REQ_GALLERY);
        });
        Button closeBtn = pillBtn("取消");
        closeBtn.setOnClickListener(v -> finish());
        bot.addView(torchBtn);
        bot.addView(hspace(14));
        bot.addView(albumBtn);
        bot.addView(hspace(14));
        bot.addView(closeBtn);

        FrameLayout.LayoutParams botLp = new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.BOTTOM | Gravity.CENTER_HORIZONTAL
        );
        botLp.bottomMargin = dp(52);
        root.addView(bot, botLp);

        setContentView(root);
        previewView.setSurfaceTextureListener(new TextureView.SurfaceTextureListener() {
            @Override
            public void onSurfaceTextureAvailable(SurfaceTexture st, int w, int h) {
                openCameraIfAllowed();
            }
            @Override public void onSurfaceTextureSizeChanged(SurfaceTexture st, int w, int h) {}
            @Override public boolean onSurfaceTextureDestroyed(SurfaceTexture st) { return true; }
            @Override public void onSurfaceTextureUpdated(SurfaceTexture st) {}
        });
    }

    private Button pillBtn(String txt) {
        Button b = new Button(this);
        b.setAllCaps(false);
        b.setText(txt);
        b.setTextColor(Color.WHITE);
        b.setTextSize(13f);
        GradientDrawable d = new GradientDrawable();
        d.setColor(0x881F2937);
        d.setCornerRadius(dp(22));
        d.setStroke(dp(1), 0x44FFFFFF);
        b.setBackground(d);
        b.setPadding(dp(18), dp(10), dp(18), dp(10));
        return b;
    }

    private View hspace(int w) {
        View v = new View(this);
        v.setLayoutParams(new LinearLayout.LayoutParams(dp(w), 1));
        return v;
    }

    private int dp(int v) {
        return Math.round(v * getResources().getDisplayMetrics().density);
    }

    @Override
    protected void onResume() {
        super.onResume();
        startCamThread();
        if (previewView.isAvailable()) openCameraIfAllowed();
    }

    @Override
    protected void onPause() {
        closeCamera();
        stopCamThread();
        super.onPause();
    }

    private void startCamThread() {
        if (camThread != null) return;
        camThread = new HandlerThread("aura-qr-cam");
        camThread.start();
        camHandler = new Handler(camThread.getLooper());
    }

    private void stopCamThread() {
        if (camThread == null) return;
        camThread.quitSafely();
        try { camThread.join(400); } catch (InterruptedException ignored) {}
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
            backCamId = null;
            for (String id : cm.getCameraIdList()) {
                CameraCharacteristics cc = cm.getCameraCharacteristics(id);
                Integer facing = cc.get(CameraCharacteristics.LENS_FACING);
                if (facing != null && facing == CameraCharacteristics.LENS_FACING_BACK) {
                    backCamId = id;
                    break;
                }
            }
            if (backCamId == null && cm.getCameraIdList().length > 0) backCamId = cm.getCameraIdList()[0];
            if (backCamId == null) {
                Toast.makeText(this, "未找到可用摄像头", Toast.LENGTH_SHORT).show();
                return;
            }
            CameraCharacteristics cc = cm.getCameraCharacteristics(backCamId);
            StreamConfigurationMap map = cc.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP);
            Size chosen = new Size(1280, 720);
            if (map != null) {
                Size[] sizes = map.getOutputSizes(ImageFormat.YUV_420_888);
                if (sizes != null) {
                    for (Size s : sizes) {
                        if (s.getWidth() >= 640 && s.getWidth() <= 1280 && s.getHeight() <= 960) {
                            chosen = s;
                            break;
                        }
                    }
                }
            }
            final Size readSize = chosen;
            imageReader = ImageReader.newInstance(readSize.getWidth(), readSize.getHeight(), ImageFormat.YUV_420_888, 2);
            imageReader.setOnImageAvailableListener(this::onFrameAvailable, camHandler);
            cm.openCamera(backCamId, new CameraDevice.StateCallback() {
                @Override
                public void onOpened(CameraDevice cam) {
                    cameraDevice = cam;
                    startPreview(readSize);
                }
                @Override public void onDisconnected(CameraDevice cam) { cam.close(); cameraDevice = null; }
                @Override public void onError(CameraDevice cam, int err) { cam.close(); cameraDevice = null; }
            }, camHandler);
        } catch (Throwable e) {
            Toast.makeText(this, "打开相机失败：" + e.getMessage(), Toast.LENGTH_SHORT).show();
        }
    }

    private void startPreview(Size readSize) {
        try {
            SurfaceTexture st = previewView.getSurfaceTexture();
            if (st == null || cameraDevice == null || imageReader == null) return;
            st.setDefaultBufferSize(readSize.getWidth(), readSize.getHeight());
            Surface previewSurface = new Surface(st);
            Surface readerSurface = imageReader.getSurface();
            previewBuilder = cameraDevice.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW);
            previewBuilder.addTarget(previewSurface);
            previewBuilder.addTarget(readerSurface);
            previewBuilder.set(CaptureRequest.CONTROL_AF_MODE, CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_PICTURE);
            cameraDevice.createCaptureSession(Arrays.asList(previewSurface, readerSurface), new CameraCaptureSession.StateCallback() {
                @Override
                public void onConfigured(CameraCaptureSession session) {
                    if (cameraDevice == null) return;
                    captureSession = session;
                    try {
                        session.setRepeatingRequest(previewBuilder.build(), null, camHandler);
                    } catch (Throwable ignored) {}
                }
                @Override public void onConfigureFailed(CameraCaptureSession session) {}
            }, camHandler);
        } catch (Throwable ignored) {}
    }

    private void onFrameAvailable(ImageReader reader) {
        Image img = null;
        try {
            img = reader.acquireLatestImage();
            if (img == null || done.get() || !decoding.compareAndSet(false, true)) return;
            Image.Plane yPlane = img.getPlanes()[0];
            ByteBuffer buf = yPlane.getBuffer();
            int rowStride = yPlane.getRowStride();
            int w = img.getWidth();
            int h = img.getHeight();
            byte[] yData = new byte[w * h];
            if (rowStride == w) {
                buf.get(yData, 0, Math.min(buf.remaining(), yData.length));
            } else {
                for (int r = 0; r < h; r++) {
                    buf.position(r * rowStride);
                    buf.get(yData, r * w, w);
                }
            }
            PlanarYUVLuminanceSource src = new PlanarYUVLuminanceSource(yData, w, h, 0, 0, w, h, false);
            try {
                Map<DecodeHintType, Object> hints = new EnumMap<>(DecodeHintType.class);
                hints.put(DecodeHintType.TRY_HARDER, Boolean.TRUE);
                Result res = qrReader.decode(new BinaryBitmap(new HybridBinarizer(src)), hints);
                if (res != null && res.getText() != null && !res.getText().isEmpty()) {
                    deliverResult(res.getText());
                }
            } catch (Throwable ignored) {
            } finally {
                qrReader.reset();
            }
        } catch (Throwable ignored) {
        } finally {
            if (img != null) img.close();
            decoding.set(false);
        }
    }

    private void toggleTorch(Button btn) {
        if (captureSession == null || previewBuilder == null) return;
        torchOn = !torchOn;
        try {
            previewBuilder.set(CaptureRequest.FLASH_MODE, torchOn ? CaptureRequest.FLASH_MODE_TORCH : CaptureRequest.FLASH_MODE_OFF);
            captureSession.setRepeatingRequest(previewBuilder.build(), null, camHandler);
            btn.setText(torchOn ? "关手电" : "手电筒");
        } catch (Throwable ignored) {}
    }

    private void deliverResult(String text) {
        if (!done.compareAndSet(false, true)) return;
        runOnUiThread(() -> {
            Intent out = new Intent();
            out.putExtra(EXTRA_QR_RESULT, text);
            setResult(RESULT_OK, out);
            finish();
        });
    }

    private void closeCamera() {
        try { if (captureSession != null) { captureSession.close(); captureSession = null; } } catch (Throwable ignored) {}
        try { if (cameraDevice != null) { cameraDevice.close(); cameraDevice = null; } } catch (Throwable ignored) {}
        try { if (imageReader != null) { imageReader.close(); imageReader = null; } } catch (Throwable ignored) {}
    }

    @Override
    public void onRequestPermissionsResult(int requestCode, String[] permissions, int[] grantResults) {
        if (requestCode == REQ_CAMERA) {
            if (grantResults.length > 0 && grantResults[0] == PackageManager.PERMISSION_GRANTED) {
                openCameraIfAllowed();
            } else {
                Toast.makeText(this, "未授予相机权限，可使用「相册选图」识别二维码", Toast.LENGTH_SHORT).show();
            }
        }
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        if (requestCode == REQ_GALLERY && resultCode == RESULT_OK && data != null && data.getData() != null) {
            final Uri uri = data.getData();
            new Thread(() -> {
                try (InputStream is = getContentResolver().openInputStream(uri)) {
                    Bitmap bmp = BitmapFactory.decodeStream(is);
                    if (bmp == null) throw new Exception("解码图片失败");
                    int w = bmp.getWidth(), h = bmp.getHeight();
                    int[] pixels = new int[w * h];
                    bmp.getPixels(pixels, 0, w, 0, 0, w, h);
                    bmp.recycle();
                    Result res = qrReader.decode(new BinaryBitmap(new HybridBinarizer(new RGBLuminanceSource(w, h, pixels))));
                    qrReader.reset();
                    if (res != null && res.getText() != null) {
                        deliverResult(res.getText());
                        return;
                    }
                } catch (Throwable ignored) {}
                runOnUiThread(() -> Toast.makeText(this, "未在图片中识别到二维码", Toast.LENGTH_SHORT).show());
            }, "aura-qr-img").start();
        }
    }

    private static final class ScanOverlayView extends View {
        private final Paint maskPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint clearPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint cornerPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final RectF box = new RectF();
        private final float d;

        ScanOverlayView(android.content.Context ctx) {
            super(ctx);
            d = ctx.getResources().getDisplayMetrics().density;
            setLayerType(LAYER_TYPE_HARDWARE, null);
            maskPaint.setColor(0x99000000);
            clearPaint.setXfermode(new PorterDuffXfermode(PorterDuff.Mode.CLEAR));
            cornerPaint.setColor(0xFF2B8CFF);
            cornerPaint.setStyle(Paint.Style.STROKE);
            cornerPaint.setStrokeWidth(4f * d);
            cornerPaint.setStrokeCap(Paint.Cap.ROUND);
        }

        @Override
        protected void onDraw(Canvas canvas) {
            int w = getWidth(), h = getHeight();
            float s = Math.min(w * 0.68f, 260f * d);
            float cx = w * 0.5f, cy = h * 0.44f;
            box.set(cx - s * 0.5f, cy - s * 0.5f, cx + s * 0.5f, cy + s * 0.5f);
            canvas.drawRect(0, 0, w, h, maskPaint);
            canvas.drawRoundRect(box, 18f * d, 18f * d, clearPaint);

            float cLen = 26f * d;
            float l = box.left, t = box.top, r = box.right, b = box.bottom;
            canvas.drawLine(l, t + cLen, l, t, cornerPaint);
            canvas.drawLine(l, t, l + cLen, t, cornerPaint);
            canvas.drawLine(r - cLen, t, r, t, cornerPaint);
            canvas.drawLine(r, t, r, t + cLen, cornerPaint);
            canvas.drawLine(l, b - cLen, l, b, cornerPaint);
            canvas.drawLine(l, b, l + cLen, b, cornerPaint);
            canvas.drawLine(r - cLen, b, r, b, cornerPaint);
            canvas.drawLine(r, b, r, b - cLen, cornerPaint);
        }
    }
}
