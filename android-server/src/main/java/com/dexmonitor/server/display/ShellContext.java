package com.dexmonitor.server.display;

import android.content.AttributionSource;
import android.content.Context;
import android.content.ContextWrapper;
import android.os.Process;

/**
 * Minimal Context implementation with package name "com.android.shell" required by
 * Android 14/15/16 DisplayManagerGlobal.createVirtualDisplay() under shell UID.
 */
public final class ShellContext extends ContextWrapper {
    public static final String PACKAGE_NAME = "com.android.shell";

    public ShellContext() {
        super(null);
    }

    @Override
    public String getPackageName() {
        return PACKAGE_NAME;
    }

    @Override
    public String getOpPackageName() {
        return PACKAGE_NAME;
    }

    @Override
    public String getAttributionTag() {
        return null;
    }

    @Override
    public Context getApplicationContext() {
        return this;
    }

    @Override
    public AttributionSource getAttributionSource() {
        return new AttributionSource.Builder(Process.SHELL_UID)
                .setPackageName(PACKAGE_NAME)
                .build();
    }

    @Override
    public int getDeviceId() {
        return 0; // Context.DEVICE_ID_DEFAULT
    }
}
