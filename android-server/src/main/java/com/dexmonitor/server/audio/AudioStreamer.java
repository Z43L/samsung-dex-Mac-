package com.dexmonitor.server.audio;

import android.media.AudioFormat;
import android.media.AudioRecord;
import android.media.MediaRecorder;

import com.dexmonitor.server.protocol.Protocol;

import java.util.concurrent.atomic.AtomicBoolean;

/**
 * Low-latency 48kHz Stereo 16-bit PCM audio capture streamed to macOS over the Control/Audio socket.
 * Fails gracefully if audio capture permission is unavailable on a given firmware.
 */
public final class AudioStreamer {
    public static final int SAMPLE_RATE = 48_000;
    public static final int CHANNEL_CONFIG = AudioFormat.CHANNEL_IN_STEREO;
    public static final int AUDIO_FORMAT = AudioFormat.ENCODING_PCM_16BIT;
    // 10ms frames: 480 samples * 2 channels * 2 bytes = 1920 bytes
    private static final int FRAME_BYTES = 1920;

    private final Protocol.PacketWriter writer;
    private final AtomicBoolean running = new AtomicBoolean(false);
    private AudioRecord recorder;
    private Thread thread;

    public AudioStreamer(Protocol.PacketWriter writer) {
        this.writer = writer;
    }

    public boolean start() {
        int minBuf = AudioRecord.getMinBufferSize(SAMPLE_RATE, CHANNEL_CONFIG, AUDIO_FORMAT);
        if (minBuf <= 0) {
            System.err.println("[DeXMonitor] AudioRecord minBufferSize invalid: " + minBuf);
            return false;
        }
        int bufSize = Math.max(minBuf, FRAME_BYTES * 8);

        // Try REMOTE_SUBMIX (8) first, which works cleanly under shell UID on Android 14/15/16
        int[] candidateSources = new int[] {
                MediaRecorder.AudioSource.REMOTE_SUBMIX,
                MediaRecorder.AudioSource.DEFAULT
        };

        for (int source : candidateSources) {
            try {
                AudioRecord candidate = new AudioRecord.Builder()
                        .setAudioSource(source)
                        .setAudioFormat(new AudioFormat.Builder()
                                .setEncoding(AUDIO_FORMAT)
                                .setSampleRate(SAMPLE_RATE)
                                .setChannelMask(CHANNEL_CONFIG)
                                .build())
                        .setBufferSizeInBytes(bufSize)
                        .build();
                if (candidate.getState() == AudioRecord.STATE_INITIALIZED) {
                    this.recorder = candidate;
                    break;
                }
                candidate.release();
            } catch (Throwable t) {
                System.err.println("[DeXMonitor] Audio source " + source + " unavailable: " + t.getMessage());
            }
        }

        if (recorder == null) {
            System.err.println("[DeXMonitor] Audio streaming disabled (no accessible audio source)");
            return false;
        }

        running.set(true);
        recorder.startRecording();
        thread = new Thread(this::captureLoop, "DeXMonitor-AudioStreamer");
        thread.start();
        System.out.println("[DeXMonitor] Audio streaming started (48kHz stereo PCM16)");
        return true;
    }

    private void captureLoop() {
        byte[] buffer = new byte[FRAME_BYTES];
        while (running.get()) {
            try {
                int read = recorder.read(buffer, 0, buffer.length);
                if (read > 0) {
                    long tsUs = System.nanoTime() / 1000L;
                    writer.writeFrame(Protocol.CHANNEL_AUDIO, (byte) 0, tsUs, buffer, 0, read);
                } else if (read < 0) {
                    break;
                }
            } catch (Throwable t) {
                if (running.get()) {
                    System.err.println("[DeXMonitor] Audio stream stopped: " + t.getMessage());
                }
                break;
            }
        }
    }

    public void stop() {
        running.set(false);
        if (recorder != null) {
            try {
                recorder.stop();
            } catch (Throwable ignored) {
            }
            try {
                recorder.release();
            } catch (Throwable ignored) {
            }
            recorder = null;
        }
        if (thread != null) {
            try {
                thread.join(500);
            } catch (InterruptedException ignored) {
            }
            thread = null;
        }
    }
}
