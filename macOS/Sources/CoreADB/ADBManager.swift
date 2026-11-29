import Foundation

public struct ADBDevice: Identifiable, Hashable, Sendable {
    public let id: String
    public let state: String
    public let model: String
    public let isWireless: Bool

    public init(id: String, state: String, model: String, isWireless: Bool) {
        self.id = id
        self.state = state
        self.model = model
        self.isWireless = isWireless
    }

    public var displayName: String {
        let cleanModel = model.replacingOccurrences(of: "_", with: " ")
        return cleanModel.isEmpty ? id : "\(cleanModel) (\(id))"
    }
}

public enum ADBError: LocalizedError, Sendable {
    case adbNotFound
    case serverDexNotFound(String)
    case commandFailed(String)
    case serverStartupTimeout(String)

    public var errorDescription: String? {
        switch self {
        case .adbNotFound:
            return "No se encontró el binario 'adb'. Instala android-platform-tools (brew install --cask android-platform-tools)."
        case .serverDexNotFound(let path):
            return "No se encontró dex-server.dex en \(path). Ejecuta scripts/build-server.sh primero."
        case .commandFailed(let detail):
            return "Error de ADB: \(detail)"
        case .serverStartupTimeout(let output):
            return "El servidor DeXMonitor en el teléfono no respondió a tiempo. Salida: \(output)"
        }
    }
}

public final class ServerProcessHandle: @unchecked Sendable {
    private let process: Process
    private let serial: String
    private let adbPath: String
    private let videoPort: Int
    private let controlPort: Int
    private let lock = NSLock()
    private var lastErrorLog: String = ""

    init(
        process: Process,
        serial: String,
        adbPath: String,
        videoPort: Int,
        controlPort: Int,
        stderrPipe: Pipe
    ) {
        self.process = process
        self.serial = serial
        self.adbPath = adbPath
        self.videoPort = videoPort
        self.controlPort = controlPort

        stderrPipe.fileHandleForReading.readabilityHandler = { [weak self] handle in
            let data = handle.availableData
            guard !data.isEmpty else {
                handle.readabilityHandler = nil
                return
            }
            let text = String(decoding: data, as: UTF8.self)
            self?.appendError(text)
        }
    }

    private func appendError(_ text: String) {
        lock.lock()
        lastErrorLog += text
        if lastErrorLog.count > 2000 {
            lastErrorLog = String(lastErrorLog.suffix(2000))
        }
        lock.unlock()
    }

    public func latestErrorSummary() -> String {
        lock.lock()
        defer { lock.unlock() }
        return lastErrorLog.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    public func stop() {
        if process.isRunning {
            process.terminate()
        }
        let cleanup = Process()
        cleanup.executableURL = URL(fileURLWithPath: adbPath)
        cleanup.arguments = ["-s", serial, "forward", "--remove", "tcp:\(videoPort)"]
        try? cleanup.run()

        let cleanup2 = Process()
        cleanup2.executableURL = URL(fileURLWithPath: adbPath)
        cleanup2.arguments = ["-s", serial, "forward", "--remove", "tcp:\(controlPort)"]
        try? cleanup2.run()
    }
}

public struct ServerLaunchConfig: Sendable {
    public let width: Int
    public let height: Int
    public let dpi: Int
    public let fps: Int
    public let bitrateMbps: Int
    public let codecName: String // "hevc" or "h264"
    public let enableAudio: Bool
    public let screenOff: Bool
    public let videoPort: Int
    public let controlPort: Int

    public init(
        width: Int,
        height: Int,
        dpi: Int,
        fps: Int,
        bitrateMbps: Int,
        codecName: String,
        enableAudio: Bool,
        screenOff: Bool,
        videoPort: Int = 27190,
        controlPort: Int = 27191
    ) {
        self.width = width
        self.height = height
        self.dpi = dpi
        self.fps = fps
        self.bitrateMbps = bitrateMbps
        self.codecName = codecName
        self.enableAudio = enableAudio
        self.screenOff = screenOff
        self.videoPort = videoPort
        self.controlPort = controlPort
    }
}

public actor ADBManager {
    public init() {}

    public func resolveADBPath() throws -> String {
        let home = FileManager.default.homeDirectoryForCurrentUser.path
        var candidates: [String] = []
        if let bundled = Bundle.main.path(forResource: "adb", ofType: nil) {
            candidates.append(bundled)
        }
        candidates.append(contentsOf: [
            "/opt/homebrew/share/android-commandlinetools/platform-tools/adb",
            "/opt/homebrew/bin/adb",
            "/usr/local/bin/adb",
            "\(home)/Library/Android/sdk/platform-tools/adb",
            "/usr/bin/adb"
        ])
        for path in candidates where FileManager.default.isExecutableFile(atPath: path) {
            return path
        }
        throw ADBError.adbNotFound
    }

    public func resolveServerDexPath() throws -> String {
        if let bundled = Bundle.main.path(forResource: "dex-server", ofType: "dex") {
            return bundled
        }
        let cwd = FileManager.default.currentDirectoryPath
        let candidates = [
            "\(cwd)/android-server/build/dex-server.dex",
            "\(cwd)/../android-server/build/dex-server.dex",
            URL(fileURLWithPath: #filePath)
                .deletingLastPathComponent() // CoreADB
                .deletingLastPathComponent() // Sources
                .deletingLastPathComponent() // macOS
                .deletingLastPathComponent() // repo root
                .appendingPathComponent("android-server/build/dex-server.dex").path
        ]
        for path in candidates where FileManager.default.fileExists(atPath: path) {
            return path
        }
        throw ADBError.serverDexNotFound(candidates.first ?? "dex-server.dex")
    }

    public func listDevices() async throws -> [ADBDevice] {
        let output = try await runADB(["devices", "-l"])
        var devices: [ADBDevice] = []
        for line in output.split(separator: "\n").dropFirst() {
            let trimmed = line.trimmingCharacters(in: .whitespacesAndNewlines)
            if trimmed.isEmpty { continue }
            let parts = trimmed.split(whereSeparator: { $0.isWhitespace })
            guard parts.count >= 2 else { continue }
            let serial = String(parts[0])
            let state = String(parts[1])
            guard state == "device" else { continue }
            var model = ""
            for token in parts.dropFirst(2) where token.hasPrefix("model:") {
                model = String(token.dropFirst("model:".count))
            }
            let isWireless = serial.contains(":") || serial.contains("_adb-tls-connect")
            devices.append(ADBDevice(id: serial, state: state, model: model, isWireless: isWireless))
        }
        return devices
    }

    public func pair(host: String, port: Int, pairingCode: String) async throws -> String {
        let output = try await runADB(["pair", "\(host):\(port)", pairingCode])
        if output.lowercased().contains("failed") || output.lowercased().contains("error") {
            throw ADBError.commandFailed(output)
        }
        return output.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    public func connect(host: String, port: Int) async throws -> String {
        let output = try await runADB(["connect", "\(host):\(port)"])
        if output.lowercased().contains("failed") || output.lowercased().contains("cannot") || output.lowercased().contains("unable") {
            throw ADBError.commandFailed(output)
        }
        return output.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    public func disconnect(serial: String) async {
        _ = try? await runADB(["disconnect", serial])
    }

    /// Pushes files/folders dropped onto the DeXMonitor window to /sdcard/Download/ and scans media.
    public func pushFiles(serial: String, urls: [URL]) async throws -> [String] {
        var pushedNames: [String] = []
        for url in urls {
            let name = url.lastPathComponent
            let remotePath = "/sdcard/Download/\(name)"
            _ = try await runADB(["-s", serial, "push", url.path, remotePath])
            // Notify Android MediaStore so images/PDFs/videos appear immediately in DeX apps
            let escaped = remotePath.replacingOccurrences(of: "\"", with: "\\\"")
            _ = try? await runADB([
                "-s", serial, "shell",
                "am broadcast -a android.intent.action.MEDIA_SCANNER_SCAN_FILE -d \"file://\(escaped)\""
            ])
            pushedNames.append(name)
        }
        return pushedNames
    }

    /// Enables wireless ADB (tcpip 5555) on a USB-connected Galaxy and returns its Wi-Fi IP:5555.
    public func enableWirelessFromUSB(usbSerial: String) async throws -> String {
        _ = try await runADB(["-s", usbSerial, "tcpip", "5555"])
        try await Task.sleep(nanoseconds: 1_200_000_000)
        let ipOut = try await runADB(["-s", usbSerial, "shell", "ip route"])
        // Parse `src <IP>` from `ip route`
        for tokenPair in ipOut.split(whereSeparator: { $0.isWhitespace }).enumerated() {
            let parts = ipOut.split(whereSeparator: { $0.isWhitespace })
            if tokenPair.element == "src", tokenPair.offset + 1 < parts.count {
                let ip = String(parts[tokenPair.offset + 1])
                if ip.contains(".") && !ip.hasPrefix("127.") {
                    _ = try await connect(host: ip, port: 5555)
                    return "\(ip):5555"
                }
            }
        }
        throw ADBError.commandFailed("No se pudo detectar la IP Wi-Fi del teléfono. Asegúrate de estar conectado al mismo Wi-Fi.")
    }

    public func deployAndLaunchServer(
        serial: String,
        config: ServerLaunchConfig
    ) async throws -> ServerProcessHandle {
        let adbPath = try resolveADBPath()
        let dexPath = try resolveServerDexPath()
        let remoteDex = "/data/local/tmp/dex-server.dex"

        // 1. Push latest dex-server.dex
        _ = try await runADB(["-s", serial, "push", dexPath, remoteDex])

        // 2. Forward video & control TCP sockets
        _ = try await runADB(["-s", serial, "forward", "tcp:\(config.videoPort)", "tcp:\(config.videoPort)"])
        _ = try await runADB(["-s", serial, "forward", "tcp:\(config.controlPort)", "tcp:\(config.controlPort)"])

        // 3. Launch app_process in background and wait for DEXMONITOR_READY
        let serverCmd = [
            "CLASSPATH=\(remoteDex)",
            "app_process", "/", "com.dexmonitor.server.Main",
            "--width=\(config.width)",
            "--height=\(config.height)",
            "--dpi=\(config.dpi)",
            "--fps=\(config.fps)",
            "--bitrate=\(config.bitrateMbps)",
            "--codec=\(config.codecName)",
            "--audio=\(config.enableAudio)",
            "--screen-off=\(config.screenOff)",
            "--video-port=\(config.videoPort)",
            "--control-port=\(config.controlPort)"
        ].joined(separator: " ")

        let process = Process()
        process.executableURL = URL(fileURLWithPath: adbPath)
        process.arguments = ["-s", serial, "shell", serverCmd]

        let stdoutPipe = Pipe()
        let stderrPipe = Pipe()
        process.standardOutput = stdoutPipe
        process.standardError = stderrPipe

        try process.run()

        // Wait up to 8 seconds for DEXMONITOR_READY marker
        let ready = try await waitForReadyMarker(stdout: stdoutPipe, stderr: stderrPipe, process: process, timeoutSeconds: 8.0)
        if !ready.ok {
            if process.isRunning { process.terminate() }
            throw ADBError.serverStartupTimeout(ready.logs)
        }

        return ServerProcessHandle(
            process: process,
            serial: serial,
            adbPath: adbPath,
            videoPort: config.videoPort,
            controlPort: config.controlPort,
            stderrPipe: stderrPipe
        )
    }

    private func waitForReadyMarker(
        stdout: Pipe,
        stderr: Pipe,
        process: Process,
        timeoutSeconds: Double
    ) async throws -> (ok: Bool, logs: String) {
        final class WaitState: @unchecked Sendable {
            private let lock = NSLock()
            private var accumulated = ""
            private var resumed = false
            private let stdout: Pipe
            private let stderr: Pipe
            private let continuation: CheckedContinuation<(ok: Bool, logs: String), Error>

            init(stdout: Pipe, stderr: Pipe, continuation: CheckedContinuation<(ok: Bool, logs: String), Error>) {
                self.stdout = stdout
                self.stderr = stderr
                self.continuation = continuation
            }

            func appendAndCheck(_ text: String) -> Bool {
                lock.lock()
                defer { lock.unlock() }
                accumulated += text
                return accumulated.contains("DEXMONITOR_READY")
            }

            func append(_ text: String) {
                lock.lock()
                defer { lock.unlock() }
                accumulated += text
            }

            func finish(ok: Bool) {
                lock.lock()
                guard !resumed else {
                    lock.unlock()
                    return
                }
                resumed = true
                let logs = accumulated
                lock.unlock()

                stdout.fileHandleForReading.readabilityHandler = nil
                stderr.fileHandleForReading.readabilityHandler = nil
                continuation.resume(returning: (ok, logs))
            }
        }

        return try await withCheckedThrowingContinuation { continuation in
            let state = WaitState(stdout: stdout, stderr: stderr, continuation: continuation)

            stdout.fileHandleForReading.readabilityHandler = { handle in
                let data = handle.availableData
                guard !data.isEmpty else {
                    if !process.isRunning { state.finish(ok: false) }
                    return
                }
                let text = String(decoding: data, as: UTF8.self)
                if state.appendAndCheck(text) {
                    state.finish(ok: true)
                }
            }

            stderr.fileHandleForReading.readabilityHandler = { handle in
                let data = handle.availableData
                guard !data.isEmpty else { return }
                let text = String(decoding: data, as: UTF8.self)
                state.append(text)
            }

            DispatchQueue.global(qos: .userInitiated).asyncAfter(deadline: .now() + timeoutSeconds) {
                state.finish(ok: false)
            }
        }
    }

    private func runADB(_ arguments: [String]) async throws -> String {
        let adbPath = try resolveADBPath()
        return try await withCheckedThrowingContinuation { continuation in
            DispatchQueue.global(qos: .userInitiated).async {
                let process = Process()
                process.executableURL = URL(fileURLWithPath: adbPath)
                process.arguments = arguments

                let outPipe = Pipe()
                let errPipe = Pipe()
                process.standardOutput = outPipe
                process.standardError = errPipe

                do {
                    try process.run()
                    process.waitUntilExit()
                    let outData = outPipe.fileHandleForReading.readDataToEndOfFile()
                    let errData = errPipe.fileHandleForReading.readDataToEndOfFile()
                    let outStr = String(decoding: outData, as: UTF8.self)
                    let errStr = String(decoding: errData, as: UTF8.self)
                    if process.terminationStatus != 0 && outStr.isEmpty {
                        continuation.resume(throwing: ADBError.commandFailed(errStr.isEmpty ? "exit \(process.terminationStatus)" : errStr))
                    } else {
                        continuation.resume(returning: outStr.isEmpty ? errStr : outStr)
                    }
                } catch {
                    continuation.resume(throwing: error)
                }
            }
        }
    }
}
