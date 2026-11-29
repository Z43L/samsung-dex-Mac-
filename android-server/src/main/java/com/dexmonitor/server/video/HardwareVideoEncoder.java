package com.dexmonitor.server.video;

import android.media.MediaCodec;
import android.media.MediaCodecInfo;
import android.media.MediaFormat;
import android.os.Bundle;
import android.view.Surface;

import com.dexmonitor.server.protocol.Protocol;

import java.io.IOException;
import java.nio.ByteBuffer;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.concurrent.atomic.AtomicLong;

/**
 * Hardware-accelerated HEVC/H.264 MediaCodec encoder fed zero-copy from the VirtualDisplay Surface.
 */
public final class HardwareVideoEncoder {
    private final int width;
    private final int height;
    private final int fps;
    private final int bitrateBps;
    private final boolean preferHevc;
    private final Protocol.PacketWriter videoWriter;

    private MediaCodec codec;
    private Surface inputSurface;
    private boolean usingHevc;
    private Thread drainThread;
    private final AtomicBoolean running = new AtomicBoolean(false);

    // Telemetry counters
    private final AtomicInteger framesInWindow = new AtomicInteger(0);
    private final AtomicLong bytesInWindow = new AtomicLong(0);
    private volatile long windowStartNs = System.nanoTime();
    private volatile double currentFps = 0.0;
    private volatile int currentBitrateKbps = 0;

    public HardwareVideoEncoder(
            int width,
            int height,
            int fps,
            int bitrateMbps,
            boolean preferHevc,
            Protocol.PacketWriter videoWriter
    ) {
        this.width = align8(width);
        this.height = align8(height);
        this.fps = fps;
        this.bitrateBps = Math.max(2, bitrateMbps) * 1_000_000;
        this.preferHevc = preferHevc;
        this.videoWriter = videoWriter;
    }

    public Surface prepare() throws IOException {
        if (preferHevc) {
            try {
                configureCodec(MediaFormat.MIMETYPE_VIDEO_HEVC, true);
                this.usingHevc = true;
                return this.inputSurface;
            } catch (Throwable t) {
                System.err.println("[DeXMonitor] HEVC encoder unavailable, falling back to H.264: " + t.getMessage());
            }
        }
        configureCodec(MediaFormat.MIMETYPE_VIDEO_AVC, false);
        this.usingHevc = false;
        return this.inputSurface;
    }

    private void configureCodec(String mimeType, boolean isHevc) throws IOException {
        MediaFormat format = MediaFormat.createVideoFormat(mimeType, width, height);
        format.setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface);
        format.setInteger(MediaFormat.KEY_BIT_RATE, bitrateBps);
        format.setInteger(MediaFormat.KEY_FRAME_RATE, fps);
        format.setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 2);
        format.setInteger(MediaFormat.KEY_PRIORITY, 0); // Realtime
        format.setLong(MediaFormat.KEY_REPEAT_PREVIOUS_FRAME_AFTER, 100_000L); // 100ms refresh for static desktop
        format.setFloat(MediaFormat.KEY_MAX_FPS_TO_ENCODER, (float) fps);
        try {
            format.setInteger(MediaFormat.KEY_LOW_LATENCY, 1);
        } catch (Throwable ignored) {
        }

        MediaCodec mc = MediaCodec.createEncoderByType(mimeType);
        mc.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE);
        this.inputSurface = mc.createInputSurface();
        this.codec = mc;
        System.out.println("[DeXMonitor] Configured encoder " + mimeType + " " + width + "x" + height + "@" + fps + "fps " + (bitrateBps / 1_000_000) + "Mbps (hevc=" + isHevc + ")");
    }

    public void start() {
        if (codec == null) {
            throw new IllegalStateException("Call prepare() before start()");
        }
        running.set(true);
        codec.start();
        windowStartNs = System.nanoTime();
        drainThread = new Thread(this::drainLoop, "DeXMonitor-VideoEncoder");
        drainThread.setPriority(Thread.MAX_PRIORITY);
        drainThread.start();
    }

    public void requestKeyframe() {
        MediaCodec mc = this.codec;
        if (mc != null && running.get()) {
            try {
                Bundle params = new Bundle();
                params.putInt(MediaCodec.PARAMETER_KEY_REQUEST_SYNC_FRAME, 0);
                mc.setParameters(params);
            } catch (Throwable ignored) {
            }
        }
    }

    public byte getCodecId() {
        return usingHevc ? Protocol.CODEC_HEVC : Protocol.CODEC_H264;
    }

    public double getCurrentFps() {
        return currentFps;
    }

    public int getCurrentBitrateKbps() {
        return currentBitrateKbps;
    }

    private void drainLoop() {
        MediaCodec.BufferInfo info = new MediaCodec.BufferInfo();
        byte[] transferBuf = new byte[512 * 1024];

        while (running.get()) {
            try {
                int index = codec.dequeueOutputBuffer(info, 25_000L);
                if (index == MediaCodec.INFO_TRY_AGAIN_LATER) {
                    updateTelemetryWindow();
                    continue;
                }
                if (index == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED) {
                    continue;
                }
                if (index < 0) {
                    continue;
                }

                try {
                    ByteBuffer outBuf = codec.getOutputBuffer(index);
                    if (outBuf != null && info.size > 0) {
                        outBuf.position(info.offset);
                        outBuf.limit(info.offset + info.size);
                        if (transferBuf.length < info.size) {
                            transferBuf = new byte[Math.max(info.size, transferBuf.length * 2)];
                        }
                        outBuf.get(transferBuf, 0, info.size);

                        byte flags = usingHevc ? Protocol.FLAG_HEVC : 0;
                        if ((info.flags & MediaCodec.BUFFER_FLAG_CODEC_CONFIG) != 0) {
                            flags |= Protocol.FLAG_CONFIG;
                        }
                        if ((info.flags & MediaCodec.BUFFER_FLAG_KEY_FRAME) != 0) {
                            flags |= Protocol.FLAG_KEYFRAME;
                        }

                        long tsUs = System.nanoTime() / 1000L;
                        videoWriter.writeFrame(Protocol.CHANNEL_VIDEO, flags, tsUs, transferBuf, 0, info.size);

                        if ((info.flags & MediaCodec.BUFFER_FLAG_CODEC_CONFIG) == 0) {
                            framesInWindow.incrementAndGet();
                            bytesInWindow.addAndGet(info.size);
                            updateTelemetryWindow();
                        }
                    }
                } finally {
                    codec.releaseOutputBuffer(index, false);
                }
            } catch (IOException ioe) {
                if (running.get()) {
                    System.err.println("[DeXMonitor] Video socket closed: " + ioe.getMessage());
                }
                running.set(false);
                break;
            } catch (Throwable t) {
                if (running.get()) {
                    System.err.println("[DeXMonitor] Video encoder loop error: " + t.getMessage());
                }
                running.set(false);
                break;
            }
        }
    }

    private void updateTelemetryWindow() {
        long now = System.nanoTime();
        long elapsedNs = now - windowStartNs;
        if (elapsedNs >= 1_000_000_000L) {
            double seconds = elapsedNs / 1_000_000_000.0;
            int frames = framesInWindow.getAndSet(0);
            long bytes = bytesInWindow.getAndSet(0);
            currentFps = frames / seconds;
            currentBitrateKbps = (int) Math.round((bytes * 8.0) / (seconds * 1000.0));
            windowStartNs = now;
        }
    }

    public void stop() {
        running.set(false);
        if (drainThread != null) {
            try {
                drainThread.join(1000);
            } catch (InterruptedException ignored) {
            }
            drainThread = null;
        }
        if (codec != null) {
            try {
                codec.stop();
            } catch (Throwable ignored) {
            }
            try {
                codec.release();
            } catch (Throwable ignored) {
            }
            codec = null;
        }
        if (inputSurface != null) {
            try {
                inputSurface.release();
            } catch (Throwable ignored) {
            }
            inputSurface = null;
        }
    }

    private static int align8(int value) {
        return (value + 7) & ~7;
    }
}
