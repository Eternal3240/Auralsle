package rikka.shizuku;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.content.Context;
import android.content.pm.ProviderInfo;
import android.database.Cursor;
import android.net.Uri;
import android.os.Bundle;
import android.os.IBinder;

import com.auraisle.companion.ShizukuClient;
import moe.shizuku.api.BinderContainer;

public class ShizukuProvider extends ContentProvider {
    public static final String METHOD_SEND_BINDER = "sendBinder";
    public static final String METHOD_GET_BINDER = "getBinder";
    private static final String EXTRA_BINDER = "moe.shizuku.privileged.api.intent.extra.BINDER";

    @Override
    public void attachInfo(Context context, ProviderInfo info) {
        super.attachInfo(context, info);
    }

    @Override
    public boolean onCreate() {
        return true;
    }

    @Override
    public Bundle call(String method, String arg, Bundle extras) {
        if (extras == null) return null;
        extras.setClassLoader(BinderContainer.class.getClassLoader());
        Bundle reply = new Bundle();
        if (METHOD_SEND_BINDER.equals(method)) {
            try {
                BinderContainer c = extras.getParcelable(EXTRA_BINDER);
                if (c != null && c.binder != null && getContext() != null) {
                    ShizukuClient.onBinderReceived(c.binder, getContext().getPackageName());
                }
            } catch (Throwable ignored) {}
            return reply;
        }
        if (METHOD_GET_BINDER.equals(method)) {
            IBinder b = ShizukuClient.getRawBinder();
            if (b == null || !b.pingBinder()) return null;
            reply.putParcelable(EXTRA_BINDER, new BinderContainer(b));
            return reply;
        }
        return reply;
    }

    @Override public Cursor query(Uri uri, String[] projection, String selection, String[] selectionArgs, String sortOrder) { return null; }
    @Override public String getType(Uri uri) { return null; }
    @Override public Uri insert(Uri uri, ContentValues values) { return null; }
    @Override public int delete(Uri uri, String selection, String[] selectionArgs) { return 0; }
    @Override public int update(Uri uri, ContentValues values, String selection, String[] selectionArgs) { return 0; }
}
