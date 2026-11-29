import Foundation
import Network

public enum StreamClientEvent: Sendable {
    case connected
    case handshake(HandshakeMessage)
    case telemetry(TelemetryMessage)
    case clipboard(String)
    case pong(rttMs: Double)
    case videoFrame(PacketFrame)
    case audioPCM(Data)
    case disconnected(String?)
}

/// Manages the two low-latency TCP connections (Video + Control/Audio/Input) to the Android server.
public final class StreamClient: @unchecked Sendable {
    private var videoConnection: NWConnection?
    private var controlConnection: NWConnection?
    private let videoDecoder = FrameDecoder()
    private let controlDecoder = FrameDecoder()

    private let videoQueue = DispatchQueue(label: "com.dexmonitor.tcp.video", qos: .userInteractive)
    private let controlQueue = DispatchQueue(label: "com.dexmonitor.tcp.control", qos: .userInteractive)

    private let onEvent: @Sendable (StreamClientEvent) -> Void
    private var isStopped = false

    public init(onEvent: @escaping @Sendable (StreamClientEvent) -> Void) {
        self.onEvent = onEvent
    }

    public func connect(host: String = "127.0.0.1", videoPort: UInt16 = 27190, controlPort: UInt16 = 27191) {
        disconnect()
        isStopped = false
        videoDecoder.reset()
        controlDecoder.reset()

        let tcpOptions = NWProtocolTCP.Options()
        tcpOptions.noDelay = true
        tcpOptions.enableKeepalive = true
        let params = NWParameters(tls: nil, tcp: tcpOptions)

        let vConn = NWConnection(
            host: NWEndpoint.Host(host),
            port: NWEndpoint.Port(rawValue: videoPort)!,
            using: params
        )
        let cConn = NWConnection(
            host: NWEndpoint.Host(host),
            port: NWEndpoint.Port(rawValue: controlPort)!,
            using: params
        )

        self.videoConnection = vConn
        self.controlConnection = cConn

        vConn.stateUpdateHandler = { [weak self] state in
            guard let self, !self.isStopped else { return }
            switch state {
            case .ready:
                self.receiveVideoLoop(on: vConn)
            case .failed(let err):
                self.onEvent(.disconnected("Video socket error: \(err.localizedDescription)"))
            case .cancelled:
                break
            default:
                break
            }
        }

        cConn.stateUpdateHandler = { [weak self] state in
            guard let self, !self.isStopped else { return }
            switch state {
            case .ready:
                self.onEvent(.connected)
                self.receiveControlLoop(on: cConn)
            case .failed(let err):
                self.onEvent(.disconnected("Control socket error: \(err.localizedDescription)"))
            case .cancelled:
                break
            default:
                break
            }
        }

        vConn.start(queue: videoQueue)
        // Small stagger so Android server accepts videoSocket first, then controlSocket
        controlQueue.asyncAfter(deadline: .now() + 0.08) {
            cConn.start(queue: self.controlQueue)
        }
    }

    public func disconnect() {
        isStopped = true
        videoConnection?.cancel()
        controlConnection?.cancel()
        videoConnection = nil
        controlConnection = nil
    }

    public func sendMouse(_ event: MouseEventMessage) {
        let frame = PacketFrame(channel: .input, flags: [.urgent], payload: event.encodePayload())
        sendControlFrame(frame)
    }

    public func sendKeyboard(_ event: KeyboardEventMessage) {
        let frame = PacketFrame(channel: .input, flags: [.urgent], payload: event.encodePayload())
        sendControlFrame(frame)
    }

    public func sendCommand(_ command: DeviceCommandType) {
        let msg = DeviceCommandMessage(command: command)
        let frame = PacketFrame(channel: .control, flags: [.urgent], payload: msg.encodePayload())
        sendControlFrame(frame)
    }

    public func sendClipboard(_ text: String) {
        let msg = ClipboardMessage(text: text)
        let frame = PacketFrame(channel: .control, flags: [], payload: msg.encodePayload())
        sendControlFrame(frame)
    }

    public func sendPing() {
        let msg = DeviceCommandMessage(command: .ping)
        let frame = PacketFrame(channel: .control, flags: [.urgent], payload: msg.encodePayload())
        sendControlFrame(frame)
    }

    private func sendControlFrame(_ frame: PacketFrame) {
        guard !isStopped, let conn = controlConnection else { return }
        let wireData = frame.encode()
        conn.send(content: wireData, completion: .idempotent)
    }

    private func receiveVideoLoop(on conn: NWConnection) {
        conn.receive(minimumIncompleteLength: 1, maximumLength: 256 * 1024) { [weak self] data, _, isComplete, error in
            guard let self, !self.isStopped else { return }
            if let data, !data.isEmpty {
                do {
                    let frames = try self.videoDecoder.append(data)
                    for frame in frames where frame.channel == .video {
                        self.onEvent(.videoFrame(frame))
                    }
                } catch {
                    self.onEvent(.disconnected("Video framing error: \(error)"))
                    return
                }
            }
            if isComplete || error != nil {
                self.onEvent(.disconnected(error?.localizedDescription))
                return
            }
            self.receiveVideoLoop(on: conn)
        }
    }

    private func receiveControlLoop(on conn: NWConnection) {
        conn.receive(minimumIncompleteLength: 1, maximumLength: 64 * 1024) { [weak self] data, _, isComplete, error in
            guard let self, !self.isStopped else { return }
            if let data, !data.isEmpty {
                do {
                    let frames = try self.controlDecoder.append(data)
                    for frame in frames {
                        self.dispatchControlFrame(frame)
                    }
                } catch {
                    self.onEvent(.disconnected("Control framing error: \(error)"))
                    return
                }
            }
            if isComplete || error != nil {
                self.onEvent(.disconnected(error?.localizedDescription))
                return
            }
            self.receiveControlLoop(on: conn)
        }
    }

    private func dispatchControlFrame(_ frame: PacketFrame) {
        switch frame.channel {
        case .audio:
            onEvent(.audioPCM(frame.payload))
        case .control:
            guard let msg = ControlMessage.decode(from: frame.payload) else { return }
            switch msg {
            case .handshake(let hs):
                onEvent(.handshake(hs))
            case .telemetry(let tel):
                onEvent(.telemetry(tel))
            case .clipboard(let clip):
                onEvent(.clipboard(clip.text))
            case .command(let cmd):
                if cmd.command == .pong {
                    let rttUs = max(0, PacketFrame.nowMicroseconds() - frame.timestampUs)
                    onEvent(.pong(rttMs: Double(rttUs) / 1000.0))
                }
            }
        default:
            break
        }
    }
}
