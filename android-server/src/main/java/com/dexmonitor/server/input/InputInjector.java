package com.dexmonitor.server.input;

import android.os.SystemClock;
import android.view.InputDevice;
import android.view.InputEvent;
import android.view.KeyCharacterMap;
import android.view.KeyEvent;
import android.view.MotionEvent;

import java.lang.reflect.Method;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;

/**
 * Injects mouse, scroll, and keyboard events directly into the Samsung DeX VirtualDisplay
 * using InputManagerGlobal (Android 14/15/16) with InputManager fallback.
 */
public final class InputInjector {
    private static final int INJECT_INPUT_EVENT_MODE_ASYNC = 0;

    private final int displayId;
    private final int width;
    private final int height;

    private Object inputManager;
    private Method injectMethod;
    private Method setDisplayIdMethod;

    private long downTimeMs = 0;
    private int currentButtons = 0;
    private boolean isHovering = false;

    public InputInjector(int displayId, int width, int height) throws Exception {
        this.displayId = displayId;
        this.width = width;
        this.height = height;
        initReflection();
    }

    private void initReflection() throws Exception {
        try {
            Class<?> imgClass = Class.forName("android.hardware.input.InputManagerGlobal");
            this.inputManager = imgClass.getMethod("getInstance").invoke(null);
            this.injectMethod = imgClass.getMethod("injectInputEvent", InputEvent.class, int.class);
        } catch (Throwable primary) {
            Class<?> imClass = Class.forName("android.hardware.input.InputManager");
            this.inputManager = imClass.getMethod("getInstance").invoke(null);
            this.injectMethod = imClass.getMethod("injectInputEvent", InputEvent.class, int.class);
        }

        try {
            this.setDisplayIdMethod = InputEvent.class.getMethod("setDisplayId", int.class);
        } catch (NoSuchMethodException e) {
            System.err.println("[DeXMonitor] Warning: InputEvent.setDisplayId not found");
        }
    }

    public void handleInputPayload(byte[] payload) {
        if (payload == null || payload.length < 2) {
            return;
        }
        ByteBuffer buf = ByteBuffer.wrap(payload).order(ByteOrder.BIG_ENDIAN);
        byte inputType = buf.get();
        if (inputType == 0x01 && payload.length >= 22) {
            byte action = buf.get();
            int buttons = buf.getInt();
            float normX = buf.getFloat();
            float normY = buf.getFloat();
            float scrollX = buf.getFloat();
            float scrollY = buf.getFloat();
            injectMouse(action, buttons, normX, normY, scrollX, scrollY);
        } else if (inputType == 0x02 && payload.length >= 12) {
            byte action = buf.get();
            int keyCode = buf.getInt();
            int metaState = buf.getInt();
            int repeatCount = buf.getShort() & 0xFFFF;
            injectKey(action, keyCode, metaState, repeatCount);
        }
    }

    private void injectMouse(byte action, int buttons, float normX, float normY, float scrollX, float scrollY) {
        long now = SystemClock.uptimeMillis();
        float x = Math.max(0f, Math.min(width - 1f, normX * width));
        float y = Math.max(0f, Math.min(height - 1f, normY * height));

        MotionEvent.PointerProperties[] props = new MotionEvent.PointerProperties[1];
        props[0] = new MotionEvent.PointerProperties();
        props[0].id = 0;
        props[0].toolType = MotionEvent.TOOL_TYPE_MOUSE;

        MotionEvent.PointerCoords[] coords = new MotionEvent.PointerCoords[1];
        coords[0] = new MotionEvent.PointerCoords();
        coords[0].x = x;
        coords[0].y = y;
        coords[0].pressure = (buttons != 0) ? 1.0f : 0.0f;
        coords[0].size = 1.0f;

        int androidButtons = mapButtonMask(buttons);

        switch (action) {
            case 0: { // move / hover / drag
                if (androidButtons != 0) {
                    MotionEvent ev = MotionEvent.obtain(
                            downTimeMs, now, MotionEvent.ACTION_MOVE, 1, props, coords,
                            0, androidButtons, 1.0f, 1.0f, 0, 0, InputDevice.SOURCE_MOUSE, 0
                    );
                    dispatch(ev);
                } else {
                    if (!isHovering) {
                        isHovering = true;
                        MotionEvent enterEv = MotionEvent.obtain(
                                now, now, MotionEvent.ACTION_HOVER_ENTER, 1, props, coords,
                                0, 0, 1.0f, 1.0f, 0, 0, InputDevice.SOURCE_MOUSE, 0
                        );
                        dispatch(enterEv);
                    }
                    MotionEvent hoverEv = MotionEvent.obtain(
                            now, now, MotionEvent.ACTION_HOVER_MOVE, 1, props, coords,
                            0, 0, 1.0f, 1.0f, 0, 0, InputDevice.SOURCE_MOUSE, 0
                    );
                    dispatch(hoverEv);
                }
                break;
            }
            case 1: { // down
                if (isHovering) {
                    isHovering = false;
                    MotionEvent exitEv = MotionEvent.obtain(
                            now, now, MotionEvent.ACTION_HOVER_EXIT, 1, props, coords,
                            0, 0, 1.0f, 1.0f, 0, 0, InputDevice.SOURCE_MOUSE, 0
                    );
                    dispatch(exitEv);
                }
                if (currentButtons == 0) {
                    downTimeMs = now;
                }
                int changedButton = androidButtons & ~currentButtons;
                currentButtons = androidButtons;

                MotionEvent downEv = MotionEvent.obtain(
                        downTimeMs, now, MotionEvent.ACTION_DOWN, 1, props, coords,
                        0, androidButtons, 1.0f, 1.0f, 0, 0, InputDevice.SOURCE_MOUSE, 0
                );
                dispatch(downEv);

                if (changedButton != 0) {
                    MotionEvent pressEv = MotionEvent.obtain(
                            downTimeMs, now, MotionEvent.ACTION_BUTTON_PRESS, 1, props, coords,
                            0, androidButtons, 1.0f, 1.0f, 0, 0, InputDevice.SOURCE_MOUSE, 0
                    );
                    setActionButton(pressEv, changedButton);
                    dispatch(pressEv);
                }
                break;
            }
            case 2: { // up
                int releasedButton = currentButtons & ~androidButtons;
                currentButtons = androidButtons;

                if (releasedButton != 0) {
                    MotionEvent releaseEv = MotionEvent.obtain(
                            downTimeMs, now, MotionEvent.ACTION_BUTTON_RELEASE, 1, props, coords,
                            0, androidButtons, 1.0f, 1.0f, 0, 0, InputDevice.SOURCE_MOUSE, 0
                    );
                    setActionButton(releaseEv, releasedButton);
                    dispatch(releaseEv);
                }

                if (androidButtons == 0) {
                    MotionEvent upEv = MotionEvent.obtain(
                            downTimeMs, now, MotionEvent.ACTION_UP, 1, props, coords,
                            0, 0, 1.0f, 1.0f, 0, 0, InputDevice.SOURCE_MOUSE, 0
                    );
                    dispatch(upEv);

                    isHovering = true;
                    MotionEvent enterEv = MotionEvent.obtain(
                            now, now, MotionEvent.ACTION_HOVER_ENTER, 1, props, coords,
                            0, 0, 1.0f, 1.0f, 0, 0, InputDevice.SOURCE_MOUSE, 0
                    );
                    dispatch(enterEv);
                }
                break;
            }
            case 3: { // scroll
                coords[0].setAxisValue(MotionEvent.AXIS_HSCROLL, scrollX);
                coords[0].setAxisValue(MotionEvent.AXIS_VSCROLL, scrollY);
                MotionEvent scrollEv = MotionEvent.obtain(
                        now, now, MotionEvent.ACTION_SCROLL, 1, props, coords,
                        0, androidButtons, 1.0f, 1.0f, 0, 0, InputDevice.SOURCE_MOUSE, 0
                );
                dispatch(scrollEv);
                break;
            }
            default:
                break;
        }
    }

    public void injectKey(byte action, int keyCode, int metaState, int repeatCount) {
        long now = SystemClock.uptimeMillis();
        int keyAction = (action == 0) ? KeyEvent.ACTION_DOWN : KeyEvent.ACTION_UP;
        KeyEvent ev = new KeyEvent(
                now, now, keyAction, keyCode, repeatCount, metaState,
                KeyCharacterMap.VIRTUAL_KEYBOARD, 0, 0, InputDevice.SOURCE_KEYBOARD
        );
        dispatch(ev);
    }

    public void injectNavigationKey(int keyCode) {
        injectKey((byte) 0, keyCode, 0, 0);
        injectKey((byte) 1, keyCode, 0, 0);
    }

    private void dispatch(InputEvent event) {
        try {
            if (setDisplayIdMethod != null) {
                setDisplayIdMethod.invoke(event, displayId);
            }
            injectMethod.invoke(inputManager, event, INJECT_INPUT_EVENT_MODE_ASYNC);
        } catch (Throwable t) {
            System.err.println("[DeXMonitor] Input injection error: " + t.getMessage());
        } finally {
            if (event instanceof MotionEvent) {
                ((MotionEvent) event).recycle();
            }
        }
    }

    private static void setActionButton(MotionEvent ev, int button) {
        try {
            MotionEvent.class.getMethod("setActionButton", int.class).invoke(ev, button);
        } catch (Throwable ignored) {
        }
    }

    private static int mapButtonMask(int buttons) {
        int mask = 0;
        if ((buttons & (1 << 0)) != 0) mask |= MotionEvent.BUTTON_PRIMARY;
        if ((buttons & (1 << 1)) != 0) mask |= MotionEvent.BUTTON_SECONDARY;
        if ((buttons & (1 << 2)) != 0) mask |= MotionEvent.BUTTON_TERTIARY;
        return mask;
    }
}
