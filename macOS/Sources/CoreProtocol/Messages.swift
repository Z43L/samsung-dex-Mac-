import Foundation

public enum VideoCodec: UInt8, Sendable, CaseIterable, Identifiable, Codable {
    case h264 = 0x01
    case hevc = 0x02

    public var id: UInt8 { rawValue }

    public var displayName: String {
        switch self {
        case .h264: return "H.264 (AVC)"
        case .hevc: return "H.265 (HEVC)"
        }
    }

    public var androidMimeType: String {
        switch self {
        case .h264: return "video/avc"
        case .hevc: return "video/hevc"
        }
    }
}

public enum ControlSubType: UInt8, Sendable {
    case handshake = 0x01
    case telemetry = 0x02
    case clipboard = 0x03
    case command = 0x04
}

public enum DeviceCommandType: UInt8, Sendable {
    case requestKeyframe = 0x01
    case physicalScreenOff = 0x02
    case physicalScreenOn = 0x03
    case navigateBack = 0x04
    case navigateHome = 0x05
    case toggleRecents = 0x06
    case ping = 0x07
    case pong = 0x08
}

public struct HandshakeMessage: Sendable, Equatable {
    public let protocolVersion: UInt8
    public let codec: VideoCodec
    public let displayId: Int32
    public let width: UInt16
    public let height: UInt16
    public let dpi: UInt16
    public let deviceName: String

    public init(
        protocolVersion: UInt8 = ProtocolConstants.protocolVersion,
        codec: VideoCodec,
        displayId: Int32,
        width: UInt16,
        height: UInt16,
        dpi: UInt16,
        deviceName: String
    ) {
        self.protocolVersion = protocolVersion
        self.codec = codec
        self.displayId = displayId
        self.width = width
        self.height = height
        self.dpi = dpi
        self.deviceName = deviceName
    }

    public func encodePayload() -> Data {
        let nameData = Data(deviceName.utf8)
        var data = Data(capacity: 15 + nameData.count)
        data.append(ControlSubType.handshake.rawValue)
        data.append(protocolVersion)
        data.append(codec.rawValue)
        data.appendBigEndian(displayId)
        data.appendBigEndian(width)
        data.appendBigEndian(height)
        data.appendBigEndian(dpi)
        data.appendBigEndian(UInt16(min(nameData.count, Int(UInt16.max))))
        data.append(nameData.prefix(Int(UInt16.max)))
        return data
    }

    public static func decode(from payload: Data) -> HandshakeMessage? {
        guard payload.count >= 15 else { return nil }
        let base = payload.startIndex
        guard payload[base] == ControlSubType.handshake.rawValue else { return nil }
        let version = payload[base + 1]
        guard let codec = VideoCodec(rawValue: payload[base + 2]) else { return nil }
        let displayId = payload.readInt32BE(at: base + 3)
        let width = payload.readUInt16BE(at: base + 7)
        let height = payload.readUInt16BE(at: base + 9)
        let dpi = payload.readUInt16BE(at: base + 11)
        let nameLen = Int(payload.readUInt16BE(at: base + 13))
        guard payload.count >= 15 + nameLen else { return nil }
        let nameSlice = payload[(base + 15)..<(base + 15 + nameLen)]
        let deviceName = String(decoding: nameSlice, as: UTF8.self)
        return HandshakeMessage(
            protocolVersion: version,
            codec: codec,
            displayId: displayId,
            width: width,
            height: height,
            dpi: dpi,
            deviceName: deviceName
        )
    }
}

public struct TelemetryMessage: Sendable, Equatable {
    public let batteryLevel: UInt8
    public let isCharging: Bool
    public let fps: Double
    public let bitrateKbps: UInt32

    public init(batteryLevel: UInt8, isCharging: Bool, fps: Double, bitrateKbps: UInt32) {
        self.batteryLevel = batteryLevel
        self.isCharging = isCharging
        self.fps = fps
        self.bitrateKbps = bitrateKbps
    }

    public func encodePayload() -> Data {
        var data = Data(capacity: 9)
        data.append(ControlSubType.telemetry.rawValue)
        data.append(batteryLevel)
        data.append(isCharging ? 1 : 0)
        data.appendBigEndian(UInt16(max(0, min(65535, Int((fps * 10.0).rounded())))))
        data.appendBigEndian(bitrateKbps)
        return data
    }

    public static func decode(from payload: Data) -> TelemetryMessage? {
        guard payload.count >= 9 else { return nil }
        let base = payload.startIndex
        guard payload[base] == ControlSubType.telemetry.rawValue else { return nil }
        let battery = payload[base + 1]
        let charging = payload[base + 2] != 0
        let fpsTenths = payload.readUInt16BE(at: base + 3)
        let bitrate = payload.readUInt32BE(at: base + 5)
        return TelemetryMessage(
            batteryLevel: battery,
            isCharging: charging,
            fps: Double(fpsTenths) / 10.0,
            bitrateKbps: bitrate
        )
    }
}

public struct ClipboardMessage: Sendable, Equatable {
    public let text: String

    public init(text: String) {
        self.text = text
    }

    public func encodePayload() -> Data {
        let utf8 = Data(text.utf8)
        var data = Data(capacity: 5 + utf8.count)
        data.append(ControlSubType.clipboard.rawValue)
        data.appendBigEndian(UInt32(utf8.count))
        data.append(utf8)
        return data
    }

    public static func decode(from payload: Data) -> ClipboardMessage? {
        guard payload.count >= 5 else { return nil }
        let base = payload.startIndex
        guard payload[base] == ControlSubType.clipboard.rawValue else { return nil }
        let len = Int(payload.readUInt32BE(at: base + 1))
        guard payload.count >= 5 + len else { return nil }
        let text = String(decoding: payload[(base + 5)..<(base + 5 + len)], as: UTF8.self)
        return ClipboardMessage(text: text)
    }
}

public struct DeviceCommandMessage: Sendable, Equatable {
    public let command: DeviceCommandType

    public init(command: DeviceCommandType) {
        self.command = command
    }

    public func encodePayload() -> Data {
        Data([ControlSubType.command.rawValue, command.rawValue])
    }

    public static func decode(from payload: Data) -> DeviceCommandMessage? {
        guard payload.count >= 2 else { return nil }
        let base = payload.startIndex
        guard payload[base] == ControlSubType.command.rawValue,
              let command = DeviceCommandType(rawValue: payload[base + 1]) else {
            return nil
        }
        return DeviceCommandMessage(command: command)
    }
}

public enum ControlMessage: Sendable, Equatable {
    case handshake(HandshakeMessage)
    case telemetry(TelemetryMessage)
    case clipboard(ClipboardMessage)
    case command(DeviceCommandMessage)

    public static func decode(from payload: Data) -> ControlMessage? {
        guard let first = payload.first, let subType = ControlSubType(rawValue: first) else {
            return nil
        }
        switch subType {
        case .handshake:
            return HandshakeMessage.decode(from: payload).map(ControlMessage.handshake)
        case .telemetry:
            return TelemetryMessage.decode(from: payload).map(ControlMessage.telemetry)
        case .clipboard:
            return ClipboardMessage.decode(from: payload).map(ControlMessage.clipboard)
        case .command:
            return DeviceCommandMessage.decode(from: payload).map(ControlMessage.command)
        }
    }
}

// MARK: - Input Messages

public enum MouseAction: UInt8, Sendable {
    case move = 0
    case down = 1
    case up = 2
    case scroll = 3
}

public struct MouseButtonMask: OptionSet, Sendable, Equatable {
    public let rawValue: UInt32
    public init(rawValue: UInt32) { self.rawValue = rawValue }

    public static let primary = MouseButtonMask(rawValue: 1 << 0)
    public static let secondary = MouseButtonMask(rawValue: 1 << 1)
    public static let middle = MouseButtonMask(rawValue: 1 << 2)
}

public struct MouseEventMessage: Sendable, Equatable {
    public let action: MouseAction
    public let buttons: MouseButtonMask
    public let x: Float
    public let y: Float
    public let scrollX: Float
    public let scrollY: Float

    public init(
        action: MouseAction,
        buttons: MouseButtonMask,
        x: Float,
        y: Float,
        scrollX: Float = 0,
        scrollY: Float = 0
    ) {
        self.action = action
        self.buttons = buttons
        self.x = x
        self.y = y
        self.scrollX = scrollX
        self.scrollY = scrollY
    }

    public func encodePayload() -> Data {
        var data = Data(capacity: 22)
        data.append(0x01) // mouse input type
        data.append(action.rawValue)
        data.appendBigEndian(buttons.rawValue)
        data.appendFloat32BE(x)
        data.appendFloat32BE(y)
        data.appendFloat32BE(scrollX)
        data.appendFloat32BE(scrollY)
        return data
    }

    public static func decode(from payload: Data) -> MouseEventMessage? {
        guard payload.count >= 22 else { return nil }
        let base = payload.startIndex
        guard payload[base] == 0x01,
              let action = MouseAction(rawValue: payload[base + 1]) else {
            return nil
        }
        let buttons = MouseButtonMask(rawValue: payload.readUInt32BE(at: base + 2))
        let x = payload.readFloat32BE(at: base + 6)
        let y = payload.readFloat32BE(at: base + 10)
        let scrollX = payload.readFloat32BE(at: base + 14)
        let scrollY = payload.readFloat32BE(at: base + 18)
        return MouseEventMessage(
            action: action,
            buttons: buttons,
            x: x,
            y: y,
            scrollX: scrollX,
            scrollY: scrollY
        )
    }
}

public enum KeyAction: UInt8, Sendable {
    case down = 0
    case up = 1
}

public struct KeyboardEventMessage: Sendable, Equatable {
    public let action: KeyAction
    public let androidKeyCode: Int32
    public let metaState: Int32
    public let repeatCount: UInt16

    public init(action: KeyAction, androidKeyCode: Int32, metaState: Int32, repeatCount: UInt16 = 0) {
        self.action = action
        self.androidKeyCode = androidKeyCode
        self.metaState = metaState
        self.repeatCount = repeatCount
    }

    public func encodePayload() -> Data {
        var data = Data(capacity: 12)
        data.append(0x02) // keyboard input type
        data.append(action.rawValue)
        data.appendBigEndian(androidKeyCode)
        data.appendBigEndian(metaState)
        data.appendBigEndian(repeatCount)
        return data
    }

    public static func decode(from payload: Data) -> KeyboardEventMessage? {
        guard payload.count >= 12 else { return nil }
        let base = payload.startIndex
        guard payload[base] == 0x02,
              let action = KeyAction(rawValue: payload[base + 1]) else {
            return nil
        }
        let keyCode = payload.readInt32BE(at: base + 2)
        let metaState = payload.readInt32BE(at: base + 6)
        let repeatCount = payload.readUInt16BE(at: base + 10)
        return KeyboardEventMessage(
            action: action,
            androidKeyCode: keyCode,
            metaState: metaState,
            repeatCount: repeatCount
        )
    }
}
