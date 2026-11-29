import Foundation

public enum ProtocolConstants {
    public static let magic: UInt16 = 0x4458 // "DX"
    public static let headerSize: Int = 16
    public static let protocolVersion: UInt8 = 1
    public static let maxPayloadSize: Int = 16 * 1024 * 1024 // 16 MB safety guard
}

public enum PacketChannel: UInt8, Sendable, Equatable {
    case video = 0x01
    case audio = 0x02
    case input = 0x03
    case control = 0x04
}

public struct PacketFlags: OptionSet, Sendable, Equatable {
    public let rawValue: UInt8

    public init(rawValue: UInt8) {
        self.rawValue = rawValue
    }

    public static let config = PacketFlags(rawValue: 1 << 0)
    public static let keyframe = PacketFlags(rawValue: 1 << 1)
    public static let hevc = PacketFlags(rawValue: 1 << 2)
    public static let urgent = PacketFlags(rawValue: 1 << 3)
}

public struct PacketFrame: Sendable, Equatable {
    public let channel: PacketChannel
    public let flags: PacketFlags
    public let timestampUs: Int64
    public let payload: Data

    public init(
        channel: PacketChannel,
        flags: PacketFlags = [],
        timestampUs: Int64 = PacketFrame.nowMicroseconds(),
        payload: Data
    ) {
        self.channel = channel
        self.flags = flags
        self.timestampUs = timestampUs
        self.payload = payload
    }

    public static func nowMicroseconds() -> Int64 {
        Int64(Date().timeIntervalSince1970 * 1_000_000)
    }

    public func encode() -> Data {
        var data = Data(capacity: ProtocolConstants.headerSize + payload.count)
        data.appendBigEndian(ProtocolConstants.magic)
        data.append(channel.rawValue)
        data.append(flags.rawValue)
        data.appendBigEndian(timestampUs)
        data.appendBigEndian(UInt32(payload.count))
        data.append(payload)
        return data
    }
}

public enum FrameDecoderError: Error, Equatable, Sendable {
    case invalidMagic(UInt16)
    case unknownChannel(UInt8)
    case payloadTooLarge(UInt32)
}

/// Stateful incremental TCP stream decoder for DeXMonitor binary frames.
public final class FrameDecoder {
    private var buffer = Data()

    public init() {}

    public func reset() {
        buffer.removeAll(keepingCapacity: true)
    }

    public func append(_ chunk: Data) throws -> [PacketFrame] {
        guard !chunk.isEmpty else { return [] }
        buffer.append(chunk)
        var frames: [PacketFrame] = []

        while buffer.count >= ProtocolConstants.headerSize {
            let base = buffer.startIndex
            let magic = buffer.readUInt16BE(at: base)
            guard magic == ProtocolConstants.magic else {
                buffer.removeAll(keepingCapacity: false)
                throw FrameDecoderError.invalidMagic(magic)
            }

            let channelRaw = buffer[base + 2]
            guard let channel = PacketChannel(rawValue: channelRaw) else {
                buffer.removeAll(keepingCapacity: false)
                throw FrameDecoderError.unknownChannel(channelRaw)
            }

            let flags = PacketFlags(rawValue: buffer[base + 3])
            let timestampUs = buffer.readInt64BE(at: base + 4)
            let payloadLength = buffer.readUInt32BE(at: base + 12)

            guard payloadLength <= UInt32(ProtocolConstants.maxPayloadSize) else {
                buffer.removeAll(keepingCapacity: false)
                throw FrameDecoderError.payloadTooLarge(payloadLength)
            }

            let totalSize = ProtocolConstants.headerSize + Int(payloadLength)
            guard buffer.count >= totalSize else {
                break
            }

            let payloadStart = base + ProtocolConstants.headerSize
            let payloadEnd = base + totalSize
            let payload = Data(buffer[payloadStart..<payloadEnd])
            frames.append(PacketFrame(channel: channel, flags: flags, timestampUs: timestampUs, payload: payload))

            buffer.removeFirst(totalSize)
        }

        return frames
    }
}

// MARK: - Big-Endian Binary Helpers

public extension Data {
    mutating func appendBigEndian<T: FixedWidthInteger>(_ value: T) {
        var bigEndian = value.bigEndian
        Swift.withUnsafeBytes(of: &bigEndian) { bytes in
            self.append(contentsOf: bytes)
        }
    }

    mutating func appendFloat32BE(_ value: Float) {
        appendBigEndian(value.bitPattern)
    }

    func readUInt16BE(at index: Index) -> UInt16 {
        let b0 = UInt16(self[index])
        let b1 = UInt16(self[index + 1])
        return (b0 << 8) | b1
    }

    func readUInt32BE(at index: Index) -> UInt32 {
        let b0 = UInt32(self[index])
        let b1 = UInt32(self[index + 1])
        let b2 = UInt32(self[index + 2])
        let b3 = UInt32(self[index + 3])
        return (b0 << 24) | (b1 << 16) | (b2 << 8) | b3
    }

    func readInt32BE(at index: Index) -> Int32 {
        Int32(bitPattern: readUInt32BE(at: index))
    }

    func readInt64BE(at index: Index) -> Int64 {
        let hi = UInt64(readUInt32BE(at: index))
        let lo = UInt64(readUInt32BE(at: index + 4))
        return Int64(bitPattern: (hi << 32) | lo)
    }

    func readFloat32BE(at index: Index) -> Float {
        Float(bitPattern: readUInt32BE(at: index))
    }
}
