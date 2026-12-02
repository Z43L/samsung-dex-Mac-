package com.dexmonitor.server;

import android.os.Build;
import android.os.Looper;
import android.view.KeyEvent;
import android.view.Surface;

import com.dexmonitor.server.audio.AudioStreamer;
import com.dexmonitor.server.clipboard.ClipboardController;
import com.dexmonitor.server.display.VirtualDisplayController;
import com.dexmonitor.server.input.InputInjector;
import com.dexmonitor.server.protocol.Protocol;
import com.dexmonitor.server.video.HardwareVideoEncoder;

import java.io.BufferedReader;
import java.io.FileReader;
import java.io.IOException;
import java.net.InetAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.util.concurrent.atomic.AtomicBoolean;

/**
 * Entry point for DeXMonitor headless Android server launched via app_process:
 *   CLASSPATH=/data/local/tmp/dex-server.dex app_process / com.dexmonitor.server.Main [options]
 */
public final class Main {
    private static final int DEFAULT_VIDEO_PORT = 27190;
    private static final int DEFAULT_CONTROL_PORT = 27191;

    public static void main(String[] args) {
        int width = 2560;
        int height = 1600;
        int dpi = 220;
        int fps = 60;
        int bitrateMbps = 24;
        boolean preferHevc = true;
        boolean enableAudio = true;
        boolean screenOff = false;
        int videoPort = DEFAULT_VIDEO_PORT;
        int controlPort = DEFAULT_CONTROL_PORT;

        for (int i = 0; i < args.length; i++) {
            String arg = args[i];
            if (arg.startsWith("--width=")) width = Integer.parseInt(arg.substring(8));
            else if (arg.startsWith("--height=")) height = Integer.parseInt(arg.substring(9));
            else if (arg.startsWith("--dpi=")) dpi = Integer.parseInt(arg.substring(6));
            else if (arg.startsWith("--fps=")) fps = Integer.parseInt(arg.substring(6));
            else if (arg.startsWith("--bitrate=")) bitrateMbps = Integer.parseInt(arg.substring(10));
            else if (arg.startsWith("--codec=")) preferHevc = !"h264".equalsIgnoreCase(arg.substring(8));
            else if (arg.startsWith("--audio=")) enableAudio = Boolean.parseBoolean(arg.substring(8));
            else if (arg.startsWith("--screen-off=")) screenOff = Boolean.parseBoolean(arg.substring(13));
            else if (arg.startsWith("--video-port=")) videoPort = Integer.parseInt(arg.substring(13));
            else if (arg.startsWith("--control-port=")) controlPort = Integer.parseInt(arg.substring(15));
        }

        // Prepare main Looper required by Android system service bindings inside app_process
        if (Looper.getMainLooper() == null) {
            Looper.prepareMainLooper();
        }

        System.out.println("[DeXMonitor] Server starting (" + width + "x" + height + "@" + dpi + "dpi, "
                + fps + "fps, " + bitrateMbps + "Mbps, hevc=" + preferHevc + ", audio=" + enableAudio + ")");

        ServerSocket videoServer = null;
        ServerSocket controlServer = null;
        Socket videoSocket = null;
        Socket controlSocket = null;
        VirtualDisplayController displayController = new VirtualDisplayController();
        HardwareVideoEncoder encoder = null;
        AudioStreamer audioStreamer = null;
        AtomicBoolean active = new AtomicBoolean(true);

        try {
            InetAddress loopback = InetAddress.getByName("127.0.0.1");
            videoServer = new ServerSocket(videoPort, 1, loopback);
            controlServer = new ServerSocket(controlPort, 1, loopback);
            videoServer.setReuseAddress(true);
            controlServer.setReuseAddress(true);

            System.out.println("DEXMONITOR_READY video=" + videoPort + " control=" + controlPort);
            System.out.flush();

            videoSocket = videoServer.accept();
            videoSocket.setTcpNoDelay(true);
            videoSocket.setSendBufferSize(512 * 1024);

            controlSocket = controlServer.accept();
            controlSocket.setTcpNoDelay(true);

            Protocol.PacketWriter videoWriter = new Protocol.PacketWriter(videoSocket.getOutputStream());
            Protocol.PacketWriter controlWriter = new Protocol.PacketWriter(controlSocket.getOutputStream());
            Protocol.PacketReader controlReader = new Protocol.PacketReader(controlSocket.getInputStream());

            encoder = new HardwareVideoEncoder(width, height, fps, bitrateMbps, preferHevc, videoWriter);
            Surface encoderSurface = encoder.prepare();

            int displayId = displayController.create("DeXMonitor", width, height, dpi, encoderSurface);
            InputInjector inputInjector = new InputInjector(displayId, width, height);
            ClipboardController clipboardController = new ClipboardController();
            final String[] lastClipboardText = new String[] { clipboardController.getText() };

            // Send handshake immediately
            String deviceName = Build.MANUFACTURER + " " + Build.MODEL;
            byte[] handshakePayload = Protocol.encodeHandshake(
                    encoder.getCodecId(), displayId, width, height, dpi, deviceName
            );
            controlWriter.writeFrame(Protocol.CHANNEL_CONTROL, Protocol.FLAG_URGENT, nowUs(), handshakePayload);

            // Start hardware video encoder
            encoder.start();

            if (screenOff) {
                VirtualDisplayController.setPhysicalScreenPower(false);
            }

            if (enableAudio) {
                audioStreamer = new AudioStreamer(controlWriter);
                audioStreamer.start();
            }

            // Telemetry + Android->Mac clipboard watcher loop
            final HardwareVideoEncoder encRef = encoder;
            final VirtualDisplayController dispRef = displayController;
            Thread telemetryThread = new Thread(() -> {
                int tick = 0;
                while (active.get()) {
                    try {
                        Thread.sleep(500);
                        tick++;
                        // Watchdog: if the virtual display fell out of ON
                        // (device dozed mid-session), power it back ON.
                        if (tick % 4 == 0) {
                            try { dispRef.ensureDisplayOn(); } catch (Throwable ignored) {}
                        }
                        // Sync Android -> Mac clipboard whenever it changes
                        String currentClip = clipboardController.getText();
                        if (currentClip != null && !currentClip.isEmpty() && !currentClip.equals(lastClipboardText[0])) {
                            lastClipboardText[0] = currentClip;
                            byte[] clipPayload = Protocol.encodeClipboard(currentClip);
                            controlWriter.writeFrame(Protocol.CHANNEL_CONTROL, (byte) 0, nowUs(), clipPayload);
                        }
                        if (tick % 2 == 0) {
                            int battery = readBatteryCapacity();
                            boolean charging = readBatteryCharging();
                            byte[] tel = Protocol.encodeTelemetry(
                                    battery, charging, encRef.getCurrentFps(), encRef.getCurrentBitrateKbps()
                            );
                            controlWriter.writeFrame(Protocol.CHANNEL_CONTROL, (byte) 0, nowUs(), tel);
                        }
                    } catch (Throwable t) {
                        if (active.get()) {
                            break;
                        }
                    }
                }
            }, "DeXMonitor-Telemetry");
            telemetryThread.setDaemon(true);
            telemetryThread.start();

            // Main control & input dispatch loop
            while (active.get()) {
                Protocol.Frame frame = controlReader.readFrame();
                if (frame == null) {
                    break;
                }
                if (frame.channel == Protocol.CHANNEL_INPUT) {
                    inputInjector.handleInputPayload(frame.payload);
                } else if (frame.channel == Protocol.CHANNEL_CONTROL) {
                    handleControlFrame(frame, encoder, inputInjector, clipboardController, lastClipboardText, controlWriter);
                }
            }
        } catch (Throwable t) {
            System.err.println("[DeXMonitor] Fatal server error: " + t);
            t.printStackTrace(System.err);
        } finally {
            active.set(false);
            VirtualDisplayController.setPhysicalScreenPower(true);
            if (audioStreamer != null) audioStreamer.stop();
            if (encoder != null) encoder.stop();
            displayController.release();
            closeQuietly(videoSocket);
            closeQuietly(controlSocket);
            closeQuietly(videoServer);
            closeQuietly(controlServer);
            System.out.println("[DeXMonitor] Server shutdown complete.");
        }
    }

    private static void handleControlFrame(
            Protocol.Frame frame,
            HardwareVideoEncoder encoder,
            InputInjector injector,
            ClipboardController clipboardController,
            String[] lastClipboardText,
            Protocol.PacketWriter controlWriter
    ) throws IOException {
        byte[] payload = frame.payload;
        if (payload == null || payload.length < 2) return;
        byte subType = payload[0];

        if (subType == Protocol.CTRL_COMMAND) {
            byte cmd = payload[1];
            switch (cmd) {
                case Protocol.CMD_REQUEST_KEYFRAME:
                    encoder.requestKeyframe();
                    break;
                case Protocol.CMD_SCREEN_OFF:
                    VirtualDisplayController.setPhysicalScreenPower(false);
                    break;
                case Protocol.CMD_SCREEN_ON:
                    VirtualDisplayController.setPhysicalScreenPower(true);
                    break;
                case Protocol.CMD_NAV_BACK:
                    injector.injectNavigationKey(KeyEvent.KEYCODE_BACK);
                    break;
                case Protocol.CMD_NAV_HOME:
                    injector.injectNavigationKey(KeyEvent.KEYCODE_HOME);
                    break;
                case Protocol.CMD_NAV_RECENTS:
                    injector.injectNavigationKey(KeyEvent.KEYCODE_APP_SWITCH);
                    break;
                case Protocol.CMD_PING:
                    controlWriter.writeFrame(
                            Protocol.CHANNEL_CONTROL,
                            Protocol.FLAG_URGENT,
                            frame.timestampUs,
                            Protocol.encodeCommand(Protocol.CMD_PONG)
                    );
                    break;
                default:
                    break;
            }
        } else if (subType == Protocol.CTRL_CLIPBOARD && payload.length >= 5) {
            ByteBuffer buf = ByteBuffer.wrap(payload).order(ByteOrder.BIG_ENDIAN);
            buf.get(); // subType
            int len = buf.getInt();
            if (len >= 0 && payload.length >= 5 + len) {
                String text = new String(payload, 5, len, StandardCharsets.UTF_8);
                lastClipboardText[0] = text;
                clipboardController.setText(text);
            }
        }
    }

    private static int readBatteryCapacity() {
        try (BufferedReader br = new BufferedReader(new FileReader("/sys/class/power_supply/battery/capacity"))) {
            String line = br.readLine();
            return line != null ? Integer.parseInt(line.trim()) : 100;
        } catch (Throwable ignored) {
            return 100;
        }
    }

    private static boolean readBatteryCharging() {
        try (BufferedReader br = new BufferedReader(new FileReader("/sys/class/power_supply/battery/status"))) {
            String line = br.readLine();
            return line != null && ("Charging".equalsIgnoreCase(line.trim()) || "Full".equalsIgnoreCase(line.trim()));
        } catch (Throwable ignored) {
            return false;
        }
    }

    private static long nowUs() {
        return System.nanoTime() / 1000L;
    }

    private static void closeQuietly(AutoCloseable c) {
        if (c != null) {
            try {
                c.close();
            } catch (Throwable ignored) {
            }
        }
    }
}
