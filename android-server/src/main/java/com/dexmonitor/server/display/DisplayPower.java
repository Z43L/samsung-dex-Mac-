package com.dexmonitor.server.display;

import android.os.IBinder;
import android.view.Display;

import java.lang.reflect.Method;

/**
 * Powers a (virtual) display ON via IDisplayManager.requestDisplayPower().
 *
 * Bug fixed (found live 2026-12-02, Galaxy S23 Ultra): when the phone is
 * dozing/locked, a VirtualDisplay created by this server is born with
 * state OFF — SurfaceFlinger never composes it, the MediaCodec encoder
 * receives zero frames (not even codec config) and the client sees a black
 * session with fps=0 while handshake/audio/telemetry all work.
 *
 * Verified present on the target device by reflective probe of
 * android.hardware.display.IDisplayManager$Stub:
 *   public abstract boolean requestDisplayPower(int, int)
 */
public final class DisplayPower {
    private static Object displayManager;      // IDisplayManager proxy
    private static Method requestDisplayPower; // boolean (int displayId, int state)
    private static boolean initFailed = false;

    private DisplayPower() {}

    private static synchronized boolean init() {
        if (displayManager != null) return true;
        if (initFailed) return false;
        try {
            Class<?> smClass = Class.forName("android.os.ServiceManager");
            IBinder binder = (IBinder) smClass.getMethod("getService", String.class)
                    .invoke(null, "display");
            if (binder == null) throw new IllegalStateException("no 'display' service binder");
            Class<?> stubClass = Class.forName("android.hardware.display.IDisplayManager$Stub");
            displayManager = stubClass.getMethod("asInterface", IBinder.class)
                    .invoke(null, binder);
            Class<?> ifaceClass = Class.forName("android.hardware.display.IDisplayManager");
            requestDisplayPower = ifaceClass.getMethod("requestDisplayPower", int.class, int.class);
            return true;
        } catch (Throwable t) {
            initFailed = true;
            System.err.println("[DeXMonitor] DisplayPower init failed: " + t);
            return false;
        }
    }

    /** Asks DisplayManager to power the given display ON. Returns the service's answer. */
    public static boolean requestOn(int displayId) {
        if (!init()) return false;
        try {
            Object result = requestDisplayPower.invoke(displayManager, displayId, Display.STATE_ON);
            boolean ok = result instanceof Boolean && (Boolean) result;
            System.out.println("[DeXMonitor] requestDisplayPower(displayId=" + displayId
                    + ", STATE_ON) -> " + ok);
            return ok;
        } catch (Throwable t) {
            System.err.println("[DeXMonitor] requestDisplayPower failed: " + t);
            return false;
        }
    }
}
