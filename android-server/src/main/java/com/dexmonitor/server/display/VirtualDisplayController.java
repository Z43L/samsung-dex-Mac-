package com.dexmonitor.server.display;

import android.hardware.display.VirtualDisplay;
import android.os.IBinder;
import android.view.Display;
import android.view.Surface;

import java.lang.reflect.Constructor;
import java.lang.reflect.Method;

/**
 * Creates a system-decorated, trusted VirtualDisplay on Android 14/15/16 (One UI 7/8)
 * so Samsung DeX / Desktop Mode renders natively onto our encoder Surface.
 */
public final class VirtualDisplayController {
    private static final int VIRTUAL_DISPLAY_FLAG_PUBLIC = 1 << 0;
    private static final int VIRTUAL_DISPLAY_FLAG_OWN_CONTENT_ONLY = 1 << 3;
    private static final int VIRTUAL_DISPLAY_FLAG_SUPPORTS_TOUCH = 1 << 6;
    private static final int VIRTUAL_DISPLAY_FLAG_ROTATES_WITH_CONTENT = 1 << 7;
    private static final int VIRTUAL_DISPLAY_FLAG_DESTROY_CONTENT_ON_REMOVAL = 1 << 8;
    private static final int VIRTUAL_DISPLAY_FLAG_SHOULD_SHOW_SYSTEM_DECORATIONS = 1 << 9;
    private static final int VIRTUAL_DISPLAY_FLAG_TRUSTED = 1 << 10;
    private static final int VIRTUAL_DISPLAY_FLAG_OWN_DISPLAY_GROUP = 1 << 11;
    private static final int VIRTUAL_DISPLAY_FLAG_ALWAYS_UNLOCKED = 1 << 12;

    private static final int POWER_MODE_OFF = 0;
    private static final int POWER_MODE_NORMAL = 2;

    private VirtualDisplay virtualDisplay;
    private int displayId = Display.DEFAULT_DISPLAY;

    public int create(String name, int width, int height, int dpi, Surface surface) throws Exception {
        int flags = VIRTUAL_DISPLAY_FLAG_PUBLIC
                | VIRTUAL_DISPLAY_FLAG_OWN_CONTENT_ONLY
                | VIRTUAL_DISPLAY_FLAG_SUPPORTS_TOUCH
                | VIRTUAL_DISPLAY_FLAG_ROTATES_WITH_CONTENT
                | VIRTUAL_DISPLAY_FLAG_DESTROY_CONTENT_ON_REMOVAL
                | VIRTUAL_DISPLAY_FLAG_SHOULD_SHOW_SYSTEM_DECORATIONS
                | VIRTUAL_DISPLAY_FLAG_TRUSTED
                | VIRTUAL_DISPLAY_FLAG_OWN_DISPLAY_GROUP
                | VIRTUAL_DISPLAY_FLAG_ALWAYS_UNLOCKED;

        // Primary path for Android 14/15/16 (One UI 7/8): DisplayManagerGlobal + VirtualDisplayConfig.Builder
        try {
            this.virtualDisplay = createViaDisplayManagerGlobal(name, width, height, dpi, surface, flags);
        } catch (Throwable primaryError) {
            System.err.println("[DeXMonitor] DisplayManagerGlobal primary path failed, trying reduced flags: " + primaryError);
            int fallbackFlags = VIRTUAL_DISPLAY_FLAG_PUBLIC
                    | VIRTUAL_DISPLAY_FLAG_OWN_CONTENT_ONLY
                    | VIRTUAL_DISPLAY_FLAG_SUPPORTS_TOUCH
                    | VIRTUAL_DISPLAY_FLAG_ROTATES_WITH_CONTENT
                    | VIRTUAL_DISPLAY_FLAG_SHOULD_SHOW_SYSTEM_DECORATIONS
                    | VIRTUAL_DISPLAY_FLAG_TRUSTED;
            this.virtualDisplay = createViaDisplayManagerGlobal(name, width, height, dpi, surface, fallbackFlags);
        }

        if (this.virtualDisplay == null) {
            throw new IllegalStateException("Failed to create VirtualDisplay");
        }

        Display display = this.virtualDisplay.getDisplay();
        if (display == null) {
            throw new IllegalStateException("VirtualDisplay returned null Display");
        }
        this.displayId = display.getDisplayId();
        // The display can be born OFF when the device is dozing/locked:
        // power it ON explicitly or the encoder will never see a frame.
        ensureDisplayOn();
        configureDesktopFreeformMode(this.displayId);
        System.out.println("[DeXMonitor] Created VirtualDisplay id=" + displayId + " (" + width + "x" + height + " @" + dpi + "dpi)");
        return this.displayId;
    }

    /**
     * Enables freeform / resizable desktop windows on the VirtualDisplay (Samsung DeX behavior).
     */
    private void configureDesktopFreeformMode(int targetDisplayId) {
        // 1. Ensure Android/Samsung global settings allow resizing all windows in DeX
        String[][] settings = new String[][] {
                {"enable_freeform_support", "1"},
                {"freeform_window_management", "1"},
                {"enable_non_resizable_multi_window", "1"},
                {"force_resizable_activities", "1"},
                {"force_desktop_mode_on_external_displays", "1"}
        };
        for (String[] kv : settings) {
            try {
                Process p = new ProcessBuilder("settings", "put", "global", kv[0], kv[1]).start();
                p.waitFor();
            } catch (Throwable ignored) {
            }
        }

        // 2. Explicitly set WINDOWING_MODE_FREEFORM (5) on our VirtualDisplay via IWindowManager
        try {
            Class<?> smClass = Class.forName("android.os.ServiceManager");
            IBinder wmBinder = (IBinder) smClass.getMethod("getService", String.class).invoke(null, "window");
            if (wmBinder != null) {
                Class<?> stubClass = Class.forName("android.view.IWindowManager$Stub");
                Object wm = stubClass.getMethod("asInterface", IBinder.class).invoke(null, wmBinder);
                if (wm != null) {
                    try {
                        wm.getClass().getMethod("setDisplayWindowingMode", int.class, int.class)
                                .invoke(wm, targetDisplayId, 5); // WINDOWING_MODE_FREEFORM = 5
                        System.out.println("[DeXMonitor] Set WINDOWING_MODE_FREEFORM on displayId=" + targetDisplayId);
                    } catch (Throwable ignored) {
                    }
                    try {
                        // Also allow system decorations / IME on this display
                        wm.getClass().getMethod("setShouldShowSystemDecors", int.class, boolean.class)
                                .invoke(wm, targetDisplayId, true);
                    } catch (Throwable ignored) {
                    }
                }
            }
        } catch (Throwable t) {
            System.err.println("[DeXMonitor] Freeform display config note: " + t.getMessage());
        }
    }

    private VirtualDisplay createViaDisplayManagerGlobal(
            String name,
            int width,
            int height,
            int dpi,
            Surface surface,
            int flags
    ) throws Exception {
        Class<?> dmgClass = Class.forName("android.hardware.display.DisplayManagerGlobal");
        Method getInstance = dmgClass.getMethod("getInstance");
        Object dmg = getInstance.invoke(null);

        Class<?> configClass = Class.forName("android.hardware.display.VirtualDisplayConfig");
        Class<?> builderClass = Class.forName("android.hardware.display.VirtualDisplayConfig$Builder");
        Constructor<?> builderCtor = builderClass.getConstructor(String.class, int.class, int.class, int.class);
        Object builder = builderCtor.newInstance(name, width, height, dpi);

        builderClass.getMethod("setFlags", int.class).invoke(builder, flags);
        builderClass.getMethod("setSurface", Surface.class).invoke(builder, surface);

        // Request 60fps refresh rate when supported (Android 14+)
        try {
            builderClass.getMethod("setRequestedRefreshRate", float.class).invoke(builder, 60.0f);
        } catch (NoSuchMethodException ignored) {
        }

        Object config = builderClass.getMethod("build").invoke(builder);
        ShellContext shellContext = new ShellContext();

        // Find matching createVirtualDisplay overload on DisplayManagerGlobal
        for (Method method : dmgClass.getMethods()) {
            if (!method.getName().equals("createVirtualDisplay")) {
                continue;
            }
            Class<?>[] params = method.getParameterTypes();
            // Signature (Context, MediaProjection, VirtualDisplayConfig, VirtualDisplay.Callback, Executor)
            if (params.length == 5 && params[2].equals(configClass)) {
                return (VirtualDisplay) method.invoke(dmg, shellContext, null, config, null, null);
            }
            // Signature (Context, MediaProjection, VirtualDisplayConfig, VirtualDisplay.Callback, Executor, Context)
            if (params.length == 6 && params[2].equals(configClass)) {
                return (VirtualDisplay) method.invoke(dmg, shellContext, null, config, null, null, null);
            }
        }
        throw new NoSuchMethodException("No compatible DisplayManagerGlobal.createVirtualDisplay overload found");
    }

    public int getDisplayId() {
        return displayId;
    }

    /**
     * If our VirtualDisplay is not ON (device dozed, display group powered
     * down, ...), ask DisplayManager to power it ON again. Cheap and
     * idempotent: intended to be called periodically by a watchdog.
     * Returns true if the display is ON (or was successfully requested ON).
     */
    public boolean ensureDisplayOn() {
        if (virtualDisplay == null) return false;
        Display display = virtualDisplay.getDisplay();
        if (display == null) return false;
        int state = display.getState();
        if (state == Display.STATE_ON) return true;
        System.out.println("[DeXMonitor] VirtualDisplay state=" + state + " (not ON), requesting power ON");
        return DisplayPower.requestOn(displayId);
    }

    public void setSurface(Surface surface) {
        if (virtualDisplay != null) {
            virtualDisplay.setSurface(surface);
        }
    }

    public void release() {
        if (virtualDisplay != null) {
            try {
                virtualDisplay.release();
            } catch (Throwable t) {
                System.err.println("[DeXMonitor] Error releasing VirtualDisplay: " + t.getMessage());
            }
            virtualDisplay = null;
        }
    }

    /**
     * Turns the physical Galaxy S24 Ultra OLED screen off/on without sleeping the VirtualDisplay.
     */
    public static boolean setPhysicalScreenPower(boolean on) {
        int mode = on ? POWER_MODE_NORMAL : POWER_MODE_OFF;
        try {
            IBinder token = getPhysicalDisplayToken();
            if (token == null) {
                return false;
            }
            Class<?> surfaceControl = Class.forName("android.view.SurfaceControl");
            Method setPowerMode = surfaceControl.getMethod("setDisplayPowerMode", IBinder.class, int.class);
            setPowerMode.invoke(null, token, mode);
            return true;
        } catch (Throwable t) {
            System.err.println("[DeXMonitor] Could not set physical display power mode: " + t.getMessage());
            return false;
        }
    }

    private static IBinder getPhysicalDisplayToken() {
        // Android 14/15/16 moved physical display IDs to com.android.server.display.DisplayControl
        try {
            Class<?> displayControl = Class.forName("com.android.server.display.DisplayControl");
            long[] ids = (long[]) displayControl.getMethod("getPhysicalDisplayIds").invoke(null);
            if (ids != null && ids.length > 0) {
                return (IBinder) displayControl.getMethod("getPhysicalDisplayToken", long.class).invoke(null, ids[0]);
            }
        } catch (Throwable ignored) {
        }

        // Fallback to SurfaceControl
        try {
            Class<?> surfaceControl = Class.forName("android.view.SurfaceControl");
            long[] ids = (long[]) surfaceControl.getMethod("getPhysicalDisplayIds").invoke(null);
            if (ids != null && ids.length > 0) {
                return (IBinder) surfaceControl.getMethod("getPhysicalDisplayToken", long.class).invoke(null, ids[0]);
            }
        } catch (Throwable ignored) {
        }

        try {
            Class<?> surfaceControl = Class.forName("android.view.SurfaceControl");
            return (IBinder) surfaceControl.getMethod("getInternalDisplayToken").invoke(null);
        } catch (Throwable ignored) {
        }
        return null;
    }
}
