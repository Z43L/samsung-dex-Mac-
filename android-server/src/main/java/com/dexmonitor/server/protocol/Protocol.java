package com.dexmonitor.server.protocol;

import java.io.BufferedInputStream;
import java.io.BufferedOutputStream;
import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.io.EOFException;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;

public final class Protocol {
    public static final int MAGIC = 0x4458; // "DX"
    public static final byte VERSION = 1;

    public static final byte CHANNEL_VIDEO = 0x01;
    public static final byte CHANNEL_AUDIO = 0x02;
    public static final byte CHANNEL_INPUT = 0x03;
    public static final byte CHANNEL_CONTROL = 0x04;

    public static final byte FLAG_CONFIG = 1 << 0;
    public static final byte FLAG_KEYFRAME = 1 << 1;
    public static final byte FLAG_HEVC = 1 << 2;
    public static final byte FLAG_URGENT = 1 << 3;

    public static final byte CODEC_H264 = 0x01;
    public static final byte CODEC_HEVC = 0x02;

    public static final byte CTRL_HANDSHAKE = 0x01;
    public static final byte CTRL_TELEMETRY = 0x02;
    public static final byte CTRL_CLIPBOARD = 0x03;
    public static final byte CTRL_COMMAND = 0x04;

    public static final byte CMD_REQUEST_KEYFRAME = 0x01;
    public static final byte CMD_SCREEN_OFF = 0x02;
    public static final byte CMD_SCREEN_ON = 0x03;
    public static final byte CMD_NAV_BACK = 0x04;
    public static final byte CMD_NAV_HOME = 0x05;
    public static final byte CMD_NAV_RECENTS = 0x06;
    public static final byte CMD_PING = 0x07;
    public static final byte CMD_PONG = 0x08;

    public static final byte INPUT_MOUSE = 0x01;
    public static final byte INPUT_KEYBOARD = 0x02;

    public static final int MAX_PAYLOAD = 16 * 1024 * 1024;

    private Protocol() {}

    public static final class Frame {
        public final byte channel;
        public final byte flags;
        public final long timestampUs;
        public final byte[] payload;

        public Frame(byte channel, byte flags, long timestampUs, byte[] payload) {
            this.channel = channel;
            this.flags = flags;
            this.timestampUs = timestampUs;
            this.payload = payload;
        }
    }

    public static final class PacketWriter {
        private final DataOutputStream out;

        public PacketWriter(OutputStream rawOut) {
            this.out = new DataOutputStream(new BufferedOutputStream(rawOut, 65536));
        }

        public synchronized void writeFrame(byte channel, byte flags, long timestampUs, byte[] payload, int offset, int length) throws IOException {
            out.writeShort(MAGIC);
            out.writeByte(channel);
            out.writeByte(flags);
            out.writeLong(timestampUs);
            out.writeInt(length);
            if (length > 0) {
                out.write(payload, offset, length);
            }
            out.flush();
        }

        public synchronized void writeFrame(byte channel, byte flags, long timestampUs, byte[] payload) throws IOException {
            writeFrame(channel, flags, timestampUs, payload, 0, payload.length);
        }
    }

    public static final class PacketReader {
        private final DataInputStream in;

        public PacketReader(InputStream rawIn) {
            this.in = new DataInputStream(new BufferedInputStream(rawIn, 65536));
        }

        public Frame readFrame() throws IOException {
            int magic;
            try {
                magic = in.readUnsignedShort();
            } catch (EOFException e) {
                return null;
            }
            if (magic != MAGIC) {
                throw new IOException("Invalid frame magic: 0x" + Integer.toHexString(magic));
            }
            byte channel = in.readByte();
            byte flags = in.readByte();
            long timestampUs = in.readLong();
            int payloadLen = in.readInt();
            if (payloadLen < 0 || payloadLen > MAX_PAYLOAD) {
                throw new IOException("Invalid payload length: " + payloadLen);
            }
            byte[] payload = new byte[payloadLen];
            in.readFully(payload);
            return new Frame(channel, flags, timestampUs, payload);
        }
    }

    public static byte[] encodeHandshake(byte codec, int displayId, int width, int height, int dpi, String deviceName) {
        byte[] nameBytes = deviceName.getBytes(StandardCharsets.UTF_8);
        int nameLen = Math.min(nameBytes.length, 65535);
        ByteBuffer buf = ByteBuffer.allocate(15 + nameLen).order(ByteOrder.BIG_ENDIAN);
        buf.put(CTRL_HANDSHAKE);
        buf.put(VERSION);
        buf.put(codec);
        buf.putInt(displayId);
        buf.putShort((short) width);
        buf.putShort((short) height);
        buf.putShort((short) dpi);
        buf.putShort((short) nameLen);
        buf.put(nameBytes, 0, nameLen);
        return buf.array();
    }

    public static byte[] encodeTelemetry(int batteryLevel, boolean isCharging, double fps, int bitrateKbps) {
        ByteBuffer buf = ByteBuffer.allocate(9).order(ByteOrder.BIG_ENDIAN);
        buf.put(CTRL_TELEMETRY);
        buf.put((byte) Math.max(0, Math.min(100, batteryLevel)));
        buf.put((byte) (isCharging ? 1 : 0));
        int fpsTenths = (int) Math.round(Math.max(0.0, Math.min(6553.5, fps)) * 10.0);
        buf.putShort((short) fpsTenths);
        buf.putInt(Math.max(0, bitrateKbps));
        return buf.array();
    }

    public static byte[] encodeClipboard(String text) {
        byte[] utf8 = text.getBytes(StandardCharsets.UTF_8);
        ByteBuffer buf = ByteBuffer.allocate(5 + utf8.length).order(ByteOrder.BIG_ENDIAN);
        buf.put(CTRL_CLIPBOARD);
        buf.putInt(utf8.length);
        buf.put(utf8);
        return buf.array();
    }

    public static byte[] encodeCommand(byte command) {
        return new byte[] { CTRL_COMMAND, command };
    }
}
