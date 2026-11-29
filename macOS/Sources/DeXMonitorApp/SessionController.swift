import Foundation
import AppKit
import Combine
import CoreProtocol
import CoreDiscovery
import CoreADB
import DeXMedia

public enum ConnectionState: Equatable, Sendable {
    case idle
    case pairing
    case connecting(String)
    case streaming
    case error(String)

    public var isStreaming: Bool {
        if case .streaming = self { return true }
        return false
    }
}

@MainActor
public final class SessionController: ObservableObject {
    @Published public var state: ConnectionState = .idle
    @Published public var selectedProfile: DisplayProfile = .default
    @Published public var customBitrateMbps: Double = 24
    @Published public var preferHEVC: Bool = true
    @Published public var enableAudio: Bool = true
    @Published public var turnOffPhoneScreen: Bool = true
    @Published public var mapCommandToCtrl: Bool = true
    @Published public var isAudioMuted: Bool = false
    @Published public var isPhoneScreenOff: Bool = false

    @Published public var adbDevices: [ADBDevice] = []
    @Published public var activeDeviceName: String = ""
    @Published public var activeDisplayId: Int32 = 0
    @Published public var activeResolution: CGSize = CGSize(width: 2560, height: 1600)
    @Published public var activeCodec: VideoCodec = .hevc
    @Published public var transferBanner: String? = nil

    // Live telemetry
    @Published public var fps: Double = 0
    @Published public var bitrateKbps: UInt32 = 0
    @Published public var batteryLevel: Int = 100
    @Published public var isCharging: Bool = false
    @Published public var latencyMs: Double = 0
    @Published public var statusMessage: String = ""

    public let discovery = WirelessDiscoveryService()
    public let renderer: MetalVideoRenderer?

    private let adb = ADBManager()
    private var activeSerial: String?
    private var serverHandle: ServerProcessHandle?
    private var streamClient: StreamClient?
    private var videoDecoder: HardwareVideoDecoder?
    private let audioPlayer = PCMStreamAudioPlayer()
    private var pingTimer: Timer?
    private var clipboardTimer: Timer?
    private var devicePollTimer: Timer?
    private var lastPasteboardChangeCount: Int = NSPasteboard.general.changeCount
    private var lastSyncedClipboard: String = ""

    public init() {
        self.renderer = MetalVideoRenderer()
        self.discovery.start()
        Task { await refreshDevices() }
        startDevicePolling()
    }

    private func startDevicePolling() {
        devicePollTimer?.invalidate()
        devicePollTimer = Timer.scheduledTimer(withTimeInterval: 2.0, repeats: true) { [weak self] _ in
            Task { @MainActor [weak self] in
                guard let self, !self.state.isStreaming else { return }
                await self.refreshDevices()
            }
        }
    }

    public var usbDevices: [ADBDevice] {
        adbDevices.filter { !$0.isWireless }
    }

    public var wirelessDevices: [ADBDevice] {
        adbDevices.filter { $0.isWireless }
    }

    public func enableWirelessFromUSB(serial: String) async {
        state = .connecting("Activando conexión inalámbrica desde USB-C…")
        do {
            let wirelessSerial = try await adb.enableWirelessFromUSB(usbSerial: serial)
            statusMessage = "Wi-Fi activado en \(wirelessSerial). Ya puedes desconectar el cable si quieres."
            await refreshDevices()
            state = .idle
        } catch {
            state = .error(error.localizedDescription)
        }
    }

    public func refreshDevices() async {
        do {
            adbDevices = try await adb.listDevices()
        } catch {
            statusMessage = error.localizedDescription
        }
    }

    public func pairWireless(host: String, portString: String, pairingCode: String) async {
        guard let port = Int(portString.trimmingCharacters(in: .whitespacesAndNewlines)),
              !host.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
              !pairingCode.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
            state = .error("Introduce IP, puerto de emparejamiento y código de 6 dígitos.")
            return
        }
        state = .pairing
        do {
            let msg = try await adb.pair(
                host: host.trimmingCharacters(in: .whitespacesAndNewlines),
                port: port,
                pairingCode: pairingCode.trimmingCharacters(in: .whitespacesAndNewlines)
            )
            statusMessage = msg
            state = .idle
            await refreshDevices()
        } catch {
            state = .error(error.localizedDescription)
        }
    }

    public func connectWirelessEndpoint(host: String, portString: String) async {
        guard let port = Int(portString.trimmingCharacters(in: .whitespacesAndNewlines)),
              !host.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
            state = .error("Introduce una IP y puerto válidos (ej. 192.168.1.50:37451).")
            return
        }
        state = .connecting("Conectando por Wi-Fi a \(host):\(port)…")
        do {
            let msg = try await adb.connect(host: host.trimmingCharacters(in: .whitespacesAndNewlines), port: port)
            statusMessage = msg
            await refreshDevices()
            if let device = adbDevices.first(where: { $0.id.contains(host) }) ?? adbDevices.first {
                await startSession(serial: device.id)
            } else {
                state = .idle
            }
        } catch {
            state = .error(error.localizedDescription)
        }
    }

    public func connectDiscovered(_ endpoint: DiscoveredAndroidEndpoint) async {
        guard let host = endpoint.host, let port = endpoint.port else {
            state = .error("Resolviendo dirección IP de \(endpoint.name)… intenta de nuevo en 1 segundo.")
            return
        }
        await connectWirelessEndpoint(host: host, portString: String(port))
    }

    public func startSession(serial: String) async {
        disconnect()
        state = .connecting("Desplegando servidor DeXMonitor en \(serial)…")

        let launchConfig = ServerLaunchConfig(
            width: selectedProfile.width,
            height: selectedProfile.height,
            dpi: selectedProfile.dpi,
            fps: selectedProfile.fps,
            bitrateMbps: Int(customBitrateMbps),
            codecName: preferHEVC ? "hevc" : "h264",
            enableAudio: enableAudio,
            screenOff: turnOffPhoneScreen
        )

        do {
            let handle = try await adb.deployAndLaunchServer(serial: serial, config: launchConfig)
            self.activeSerial = serial
            self.serverHandle = handle
            self.isPhoneScreenOff = turnOffPhoneScreen
            self.activeResolution = CGSize(width: selectedProfile.width, height: selectedProfile.height)

            state = .connecting("Iniciando pipeline Metal + VideoToolbox…")

            let rendererRef = self.renderer
            let decoder = HardwareVideoDecoder { pixelBuffer in
                rendererRef?.enqueue(pixelBuffer: pixelBuffer)
            }
            self.videoDecoder = decoder

            if enableAudio {
                audioPlayer.start()
                audioPlayer.setMuted(isAudioMuted)
            }

            let client = StreamClient { [weak self, decoder] event in
                if case .videoFrame(let frame) = event {
                    // Decode directly off the MainActor for zero UI thread contention
                    decoder.decode(frame: frame)
                    return
                }
                self?.handleStreamEvent(event)
            }
            self.streamClient = client
            client.connect(
                host: "127.0.0.1",
                videoPort: UInt16(launchConfig.videoPort),
                controlPort: UInt16(launchConfig.controlPort)
            )
            startTimers()
        } catch {
            disconnect()
            state = .error(error.localizedDescription)
        }
    }

    public func disconnect() {
        pingTimer?.invalidate()
        pingTimer = nil
        clipboardTimer?.invalidate()
        clipboardTimer = nil

        streamClient?.disconnect()
        streamClient = nil

        videoDecoder?.invalidate()
        videoDecoder = nil

        audioPlayer.stop()
        renderer?.clear()

        serverHandle?.stop()
        serverHandle = nil
        activeSerial = nil
        transferBanner = nil

        if state.isStreaming || isConnecting {
            state = .idle
        }
        fps = 0
        bitrateKbps = 0
        latencyMs = 0
        isPhoneScreenOff = false
    }

    private var isConnecting: Bool {
        if case .connecting = state { return true }
        return false
    }

    // MARK: - Input & Device Controls

    public func sendMouse(_ event: MouseEventMessage) {
        streamClient?.sendMouse(event)
    }

    public func sendKeyboard(_ event: KeyboardEventMessage) {
        streamClient?.sendKeyboard(event)
    }

    public func togglePhoneScreen() {
        isPhoneScreenOff.toggle()
        streamClient?.sendCommand(isPhoneScreenOff ? .physicalScreenOff : .physicalScreenOn)
    }

    public func toggleAudioMute() {
        isAudioMuted.toggle()
        audioPlayer.setMuted(isAudioMuted)
    }

    public func requestKeyframe() {
        streamClient?.sendCommand(.requestKeyframe)
    }

    public func sendNav(_ cmd: DeviceCommandType) {
        streamClient?.sendCommand(cmd)
    }

    public func pushMacClipboardToDeX() {
        guard let text = NSPasteboard.general.string(forType: .string), !text.isEmpty else { return }
        lastSyncedClipboard = text
        streamClient?.sendClipboard(text)
    }

    /// Syncs Mac clipboard to Android IClipboard immediately, then sends Ctrl+V into DeX.
    public func pasteMacClipboardIntoDeX() {
        if let text = NSPasteboard.general.string(forType: .string), !text.isEmpty {
            lastSyncedClipboard = text
            streamClient?.sendClipboard(text)
        }
        Task { @MainActor [weak self] in
            try? await Task.sleep(nanoseconds: 45_000_000) // 45ms for Android IClipboard commit
            guard let self else { return }
            let ctrlMeta: Int32 = 0x00001000 // META_CTRL_ON
            self.sendKeyboard(KeyboardEventMessage(action: .down, androidKeyCode: 50, metaState: ctrlMeta, repeatCount: 0)) // KEYCODE_V
            self.sendKeyboard(KeyboardEventMessage(action: .up, androidKeyCode: 50, metaState: ctrlMeta, repeatCount: 0))
        }
    }

    /// Uploads files dropped onto the DeX monitor window straight to /sdcard/Download/ on the Galaxy.
    public func handleDroppedFiles(_ urls: [URL]) {
        guard let serial = activeSerial, !urls.isEmpty else { return }
        let count = urls.count
        transferBanner = count == 1
            ? "Enviando \(urls[0].lastPathComponent) a Samsung DeX…"
            : "Enviando \(count) archivos a Samsung DeX…"

        Task {
            do {
                let names = try await adb.pushFiles(serial: serial, urls: urls)
                await MainActor.run {
                    self.transferBanner = names.count == 1
                        ? "Enviado a Descargas: \(names[0])"
                        : "\(names.count) archivos enviados a Descargas"
                }
                try? await Task.sleep(nanoseconds: 3_500_000_000)
                await MainActor.run {
                    self.transferBanner = nil
                }
            } catch {
                await MainActor.run {
                    self.transferBanner = "Error al enviar archivo: \(error.localizedDescription)"
                }
                try? await Task.sleep(nanoseconds: 4_000_000_000)
                await MainActor.run {
                    self.transferBanner = nil
                }
            }
        }
    }

    // MARK: - Stream Events

    private nonisolated func handleStreamEvent(_ event: StreamClientEvent) {
        switch event {
        case .videoFrame(let frame):
            // Decode immediately off the main actor for zero UI thread contention
            Task { @MainActor [weak self] in
                self?.videoDecoder?.decode(frame: frame)
            }
        case .audioPCM(let data):
            audioPlayer.enqueuePCM16(data)
        case .connected:
            Task { @MainActor [weak self] in
                self?.state = .streaming
                self?.streamClient?.sendCommand(.requestKeyframe)
            }
        case .handshake(let hs):
            Task { @MainActor [weak self] in
                guard let self else { return }
                self.activeDeviceName = hs.deviceName
                self.activeDisplayId = hs.displayId
                self.activeCodec = hs.codec
                self.activeResolution = CGSize(width: Int(hs.width), height: Int(hs.height))
                self.state = .streaming
            }
        case .telemetry(let tel):
            Task { @MainActor [weak self] in
                guard let self else { return }
                self.batteryLevel = Int(tel.batteryLevel)
                self.isCharging = tel.isCharging
                self.fps = tel.fps
                self.bitrateKbps = tel.bitrateKbps
            }
        case .clipboard(let text):
            Task { @MainActor [weak self] in
                guard let self, text != self.lastSyncedClipboard else { return }
                self.lastSyncedClipboard = text
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(text, forType: .string)
                self.lastPasteboardChangeCount = NSPasteboard.general.changeCount
            }
        case .pong(let rttMs):
            Task { @MainActor [weak self] in
                self?.latencyMs = rttMs
            }
        case .disconnected(let reason):
            Task { @MainActor [weak self] in
                guard let self else { return }
                let serverErr = self.serverHandle?.latestErrorSummary() ?? ""
                let wasActive = self.state.isStreaming || self.isConnecting
                self.disconnect()
                if wasActive {
                    if !serverErr.isEmpty {
                        self.state = .error("Servidor Android cerrado:\n\(serverErr)")
                    } else if let reason, !reason.isEmpty {
                        self.state = .error("Sesión desconectada: \(reason)")
                    } else {
                        self.state = .idle
                    }
                } else {
                    self.state = .idle
                }
            }
        }
    }

    private func startTimers() {
        pingTimer?.invalidate()
        pingTimer = Timer.scheduledTimer(withTimeInterval: 2.0, repeats: true) { [weak self] _ in
            Task { @MainActor [weak self] in
                self?.streamClient?.sendPing()
            }
        }

        lastPasteboardChangeCount = NSPasteboard.general.changeCount
        clipboardTimer?.invalidate()
        clipboardTimer = Timer.scheduledTimer(withTimeInterval: 0.75, repeats: true) { [weak self] _ in
            Task { @MainActor [weak self] in
                guard let self, self.state.isStreaming else { return }
                let count = NSPasteboard.general.changeCount
                if count != self.lastPasteboardChangeCount {
                    self.lastPasteboardChangeCount = count
                    if let text = NSPasteboard.general.string(forType: .string),
                       !text.isEmpty,
                       text != self.lastSyncedClipboard {
                        self.lastSyncedClipboard = text
                        self.streamClient?.sendClipboard(text)
                    }
                }
            }
        }
    }
}
