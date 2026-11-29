package com.dexmonitor.server.clipboard;

import android.content.ClipData;
import android.os.IBinder;

import com.dexmonitor.server.display.ShellContext;

import java.lang.reflect.Method;

/**
 * Direct binder interface to Android's IClipboard system service (Android 11-16 / One UI 7-8.5)
 * for instant bidirectional Mac <-> Samsung DeX copy/paste.
 */
public final class ClipboardController {
    private Object iClipboard;
    private Method setPrimaryClipMethod;
    private Method getPrimaryClipMethod;

    public ClipboardController() {
        init();
    }

    private void init() {
        try {
            Class<?> smClass = Class.forName("android.os.ServiceManager");
            IBinder binder = (IBinder) smClass.getMethod("getService", String.class).invoke(null, "clipboard");
            if (binder == null) {
                System.err.println("[DeXMonitor] clipboard service binder is null");
                return;
            }
            Class<?> stubClass = Class.forName("android.content.IClipboard$Stub");
            iClipboard = stubClass.getMethod("asInterface", IBinder.class).invoke(null, binder);
            if (iClipboard == null) return;

            for (Method m : iClipboard.getClass().getMethods()) {
                if (m.getName().equals("setPrimaryClip") && setPrimaryClipMethod == null) {
                    setPrimaryClipMethod = m;
                } else if (m.getName().equals("getPrimaryClip") && getPrimaryClipMethod == null) {
                    getPrimaryClipMethod = m;
                }
            }
            System.out.println("[DeXMonitor] ClipboardController initialized (set="
                    + (setPrimaryClipMethod != null ? setPrimaryClipMethod.getParameterCount() : -1)
                    + " args, get="
                    + (getPrimaryClipMethod != null ? getPrimaryClipMethod.getParameterCount() : -1) + " args)");
        } catch (Throwable t) {
            System.err.println("[DeXMonitor] ClipboardController init failed: " + t.getMessage());
        }
    }

    public boolean setText(String text) {
        if (iClipboard == null || setPrimaryClipMethod == null || text == null) {
            return false;
        }
        try {
            ClipData clip = ClipData.newPlainText("DeXMonitor", text);
            Object[] args = buildArgsForSignature(setPrimaryClipMethod.getParameterTypes(), clip);
            setPrimaryClipMethod.invoke(iClipboard, args);
            return true;
        } catch (Throwable t) {
            System.err.println("[DeXMonitor] setPrimaryClip failed: " + t);
            return false;
        }
    }

    public String getText() {
        if (iClipboard == null || getPrimaryClipMethod == null) {
            return null;
        }
        try {
            Object[] args = buildArgsForSignature(getPrimaryClipMethod.getParameterTypes(), null);
            Object result = getPrimaryClipMethod.invoke(iClipboard, args);
            if (result instanceof ClipData) {
                ClipData clip = (ClipData) result;
                if (clip.getItemCount() > 0) {
                    CharSequence cs = clip.getItemAt(0).getText();
                    return cs != null ? cs.toString() : null;
                }
            }
        } catch (Throwable ignored) {
        }
        return null;
    }

    private static Object[] buildArgsForSignature(Class<?>[] paramTypes, ClipData clip) {
        Object[] args = new Object[paramTypes.length];
        int stringIdx = 0;
        for (int i = 0; i < paramTypes.length; i++) {
            Class<?> p = paramTypes[i];
            if (p.equals(ClipData.class)) {
                args[i] = clip;
            } else if (p.equals(String.class)) {
                // First String is callingPackage, second is attributionTag (null)
                args[i] = (stringIdx == 0) ? ShellContext.PACKAGE_NAME : null;
                stringIdx++;
            } else if (p.equals(int.class) || p.equals(Integer.class)) {
                // userId = 0, deviceId = 0
                args[i] = 0;
            } else if (p.equals(boolean.class) || p.equals(Boolean.class)) {
                args[i] = false;
            } else {
                args[i] = null;
            }
        }
        return args;
    }
}
