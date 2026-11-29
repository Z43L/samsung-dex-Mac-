import SwiftUI
import CoreProtocol
import CoreDiscovery
import CoreADB

struct ContentView: View {
    @ObservedObject var session: SessionController

    @State private var manualHost: String = ""
    @State private var manualPort: String = ""
    @State private var pairHost: String = ""
    @State private var pairPort: String = ""
    @State private var pairCode: String = ""
    @State private var showHUD: Bool = true
    @State private var showPairingSheet: Bool = false
    @State private var isDropTargeted: Bool = false

    var body: some View {
        Group {
            if session.state.isStreaming {
                monitorWorkspaceView
            } else {
                launcherStudioView
            }
        }
        .sheet(isPresented: $showPairingSheet) {
            wirelessPairingSheet
        }
    }

    // MARK: - Wireless Monitor View (Active DeX Session)

    private var monitorWorkspaceView: some View {
        ZStack(alignment: .top) {
            Color.black.ignoresSafeArea()

            DeXMetalViewport(
                renderer: session.renderer,
                mapCommandToCtrl: session.mapCommandToCtrl,
                onMouse: { session.sendMouse($0) },
                onKeyboard: { session.sendKeyboard($0) },
                onPasteFromMac: { session.pasteMacClipboardIntoDeX() },
                onDropFiles: { session.handleDroppedFiles($0) },
                isDropTargeted: $isDropTargeted
            )
            .aspectRatio(
                session.activeResolution.width / max(1, session.activeResolution.height),
                contentMode: .fit
            )
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .onHover { hovering in
                withAnimation(.easeInOut(duration: 0.2)) {
                    if !hovering { showHUD = false }
                }
            }

            if isDropTargeted {
                RoundedRectangle(cornerRadius: 16)
                    .strokeBorder(Color.accentColor, style: StrokeStyle(lineWidth: 3, dash: [10, 6]))
                    .background(Color.accentColor.opacity(0.14), in: RoundedRectangle(cornerRadius: 16))
                    .overlay {
                        VStack(spacing: 10) {
                            Image(systemName: "arrow.down.doc.fill")
                                .font(.system(size: 44))
                                .foregroundStyle(.white)
                            Text("Suelta para enviar a Samsung DeX → Descargas")
                                .font(.title3.bold())
                                .foregroundStyle(.white)
                        }
                        .padding(24)
                        .background(.ultraThinMaterial, in: RoundedRectangle(cornerRadius: 16))
                    }
                    .padding(24)
                    .allowsHitTesting(false)
            }

            if let banner = session.transferBanner {
                VStack {
                    Spacer()
                    HStack(spacing: 8) {
                        Image(systemName: "checkmark.circle.fill").foregroundStyle(.green)
                        Text(banner).font(.callout.weight(.medium))
                    }
                    .padding(.horizontal, 16)
                    .padding(.vertical, 10)
                    .background(.ultraThinMaterial, in: Capsule())
                    .shadow(radius: 10)
                    .padding(.bottom, 24)
                }
                .allowsHitTesting(false)
                .transition(.move(edge: .bottom).combined(with: .opacity))
            }

            // Invisible top hover strip to reveal HUD
            Color.clear
                .frame(height: 18)
                .contentShape(Rectangle())
                .onHover { hovering in
                    if hovering {
                        withAnimation(.easeInOut(duration: 0.2)) { showHUD = true }
                    }
                }

            if showHUD {
                floatingHUDBar
                    .padding(.top, 12)
                    .transition(.move(edge: .top).combined(with: .opacity))
            }
        }
        .frame(minWidth: 960, minHeight: 600)
    }

    private var floatingHUDBar: some View {
        HStack(spacing: 12) {
            HStack(spacing: 6) {
                Circle()
                    .fill(Color.green)
                    .frame(width: 8, height: 8)
                Text(session.activeDeviceName.isEmpty ? "Samsung DeX" : session.activeDeviceName)
                    .font(.system(size: 12, weight: .semibold))
                Text("· Display #\(session.activeDisplayId)")
                    .font(.system(size: 11))
                    .foregroundStyle(.secondary)
            }

            Divider().frame(height: 16)

            // Live Telemetry Pill
            HStack(spacing: 10) {
                Label(String(format: "%.0f FPS", session.fps), systemImage: "speedometer")
                Label(String(format: "%.1f Mbps", Double(session.bitrateKbps) / 1000.0), systemImage: "antenna.radiowaves.left.and.right")
                Label(String(format: "%.0f ms", session.latencyMs), systemImage: "bolt.horizontal")
                Label("\(session.batteryLevel)%", systemImage: session.isCharging ? "battery.100.bolt" : "battery.75")
            }
            .font(.system(size: 11, design: .monospaced))
            .foregroundStyle(.secondary)

            Divider().frame(height: 16)

            // Quick Actions
            HStack(spacing: 6) {
                hudButton(icon: "chevron.backward", help: "Atrás") { session.sendNav(.navigateBack) }
                hudButton(icon: "house", help: "Inicio DeX") { session.sendNav(.navigateHome) }
                hudButton(icon: "square.stack", help: "Recientes") { session.sendNav(.toggleRecents) }
                hudButton(
                    icon: session.isPhoneScreenOff ? "iphone.slash" : "iphone",
                    help: session.isPhoneScreenOff ? "Encender pantalla del S24 Ultra" : "Apagar pantalla física del S24 Ultra"
                ) { session.togglePhoneScreen() }
                hudButton(
                    icon: session.isAudioMuted ? "speaker.slash.fill" : "speaker.wave.2.fill",
                    help: session.isAudioMuted ? "Activar audio" : "Silenciar audio"
                ) { session.toggleAudioMute() }
                hudButton(icon: "doc.on.clipboard", help: "Enviar portapapeles del Mac a DeX") {
                    session.pushMacClipboardToDeX()
                }
                hudButton(icon: "arrow.clockwise", help: "Refrescar fotograma clave (IDR)") {
                    session.requestKeyframe()
                }
                hudButton(icon: "arrow.up.left.and.arrow.down.right", help: "Pantalla completa") {
                    NSApp.keyWindow?.toggleFullScreen(nil)
                }
            }

            Button(role: .destructive) {
                session.disconnect()
            } label: {
                Label("Desconectar", systemImage: "xmark.circle.fill")
                    .font(.system(size: 12, weight: .medium))
            }
            .buttonStyle(.borderedProminent)
            .tint(.red)
            .controlSize(.small)
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 8)
        .background(.ultraThinMaterial, in: Capsule())
        .overlay(Capsule().strokeBorder(Color.white.opacity(0.15), lineWidth: 1))
        .shadow(color: .black.opacity(0.35), radius: 14, y: 6)
    }

    private func hudButton(icon: String, help: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: icon)
                .font(.system(size: 12, weight: .medium))
                .frame(width: 24, height: 22)
        }
        .buttonStyle(.bordered)
        .controlSize(.small)
        .help(help)
    }

    // MARK: - Launcher Studio View (Disconnected)

    private var launcherStudioView: some View {
        HSplitView {
            // Left: Devices & Wireless Discovery
            VStack(alignment: .leading, spacing: 18) {
                HStack {
                    VStack(alignment: .leading, spacing: 4) {
                        Text("DeXMonitor")
                            .font(.system(size: 26, weight: .bold))
                        Text("Monitor inalámbrico Samsung DeX para Galaxy S24 Ultra")
                            .font(.subheadline)
                            .foregroundStyle(.secondary)
                    }
                    Spacer()
                    Button {
                        showPairingSheet = true
                    } label: {
                        Label("Emparejar Wi-Fi", systemImage: "qrcode")
                    }
                    .buttonStyle(.borderedProminent)
                }

                if case .error(let msg) = session.state {
                    HStack(spacing: 8) {
                        Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.yellow)
                        Text(msg).font(.callout)
                        Spacer()
                        Button("Cerrar") { session.state = .idle }
                            .buttonStyle(.borderless)
                    }
                    .padding(10)
                    .background(Color.red.opacity(0.15), in: RoundedRectangle(cornerRadius: 10))
                } else if case .connecting(let msg) = session.state {
                    HStack(spacing: 10) {
                        ProgressView().controlSize(.small)
                        Text(msg).font(.callout)
                    }
                    .padding(10)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(Color.accentColor.opacity(0.15), in: RoundedRectangle(cornerRadius: 10))
                }

                // USB-C Cable Devices (Auto-detected every 2s)
                GroupBox {
                    VStack(alignment: .leading, spacing: 10) {
                        HStack {
                            Label("Conexión por Cable USB-C (Ultra Baja Latencia)", systemImage: "cable.connector")
                                .font(.headline)
                            Spacer()
                            Button {
                                Task { await session.refreshDevices() }
                            } label: {
                                Image(systemName: "arrow.clockwise")
                            }
                            .buttonStyle(.borderless)
                        }

                        if session.usbDevices.isEmpty {
                            Text("Conecta tu Galaxy por cable USB-C (con Depuración USB activada) para iniciar DeX al instante sin latencia Wi-Fi.")
                                .font(.callout)
                                .foregroundStyle(.secondary)
                                .padding(.vertical, 4)
                        } else {
                            ForEach(session.usbDevices) { device in
                                HStack {
                                    Image(systemName: "cable.connector.horizontal")
                                        .foregroundStyle(.blue)
                                    VStack(alignment: .leading, spacing: 2) {
                                        Text(device.displayName).font(.body.weight(.medium))
                                        Text("USB-C Directo · Listo")
                                            .font(.caption)
                                            .foregroundStyle(.blue)
                                    }
                                    Spacer()
                                    Button("Pasar a Wi-Fi") {
                                        Task { await session.enableWirelessFromUSB(serial: device.id) }
                                    }
                                    .buttonStyle(.bordered)
                                    Button("Iniciar DeX (USB)") {
                                        Task { await session.startSession(serial: device.id) }
                                    }
                                    .buttonStyle(.borderedProminent)
                                }
                                .padding(.vertical, 4)
                            }
                        }
                    }
                    .padding(6)
                }

                // Wireless ADB Devices
                GroupBox {
                    VStack(alignment: .leading, spacing: 10) {
                        HStack {
                            Label("Dispositivos Wireless (Wi-Fi)", systemImage: "wifi")
                                .font(.headline)
                            Spacer()
                        }

                        if session.wirelessDevices.isEmpty {
                            Text("Ningún Galaxy emparejado por Wi-Fi todavía. Pulsa «Emparejar Wi-Fi» o selecciónalo en el descubrimiento mDNS de abajo.")
                                .font(.callout)
                                .foregroundStyle(.secondary)
                                .padding(.vertical, 4)
                        } else {
                            ForEach(session.wirelessDevices) { device in
                                HStack {
                                    Image(systemName: "wifi")
                                        .foregroundStyle(.green)
                                    VStack(alignment: .leading, spacing: 2) {
                                        Text(device.displayName).font(.body.weight(.medium))
                                        Text("Wireless ADB")
                                            .font(.caption)
                                            .foregroundStyle(.secondary)
                                    }
                                    Spacer()
                                    Button("Iniciar DeX (Wi-Fi)") {
                                        Task { await session.startSession(serial: device.id) }
                                    }
                                    .buttonStyle(.borderedProminent)
                                }
                                .padding(.vertical, 4)
                            }
                        }
                    }
                    .padding(6)
                }

                // Bonjour mDNS Auto-Discovery
                GroupBox {
                    VStack(alignment: .leading, spacing: 10) {
                        HStack {
                            Label("Descubrimiento Wi-Fi automático (mDNS)", systemImage: "dot.radiowaves.left.and.right")
                                .font(.headline)
                            Spacer()
                            if session.discovery.isScanning {
                                ProgressView().controlSize(.small)
                            }
                        }

                        if session.discovery.connectEndpoints.isEmpty {
                            Text("Buscando Galaxy S24 Ultra en la red Wi-Fi local… (Activa Depuración inalámbrica en Opciones de desarrollador).")
                                .font(.callout)
                                .foregroundStyle(.secondary)
                                .padding(.vertical, 4)
                        } else {
                            ForEach(session.discovery.connectEndpoints) { ep in
                                HStack {
                                    Image(systemName: "wifi.circle.fill").foregroundStyle(.teal)
                                    VStack(alignment: .leading, spacing: 2) {
                                        Text(ep.name).font(.body.weight(.medium))
                                        Text(ep.addressString ?? "Resolviendo IP…")
                                            .font(.caption.monospaced())
                                            .foregroundStyle(.secondary)
                                    }
                                    Spacer()
                                    Button("Conectar") {
                                        Task { await session.connectDiscovered(ep) }
                                    }
                                    .buttonStyle(.bordered)
                                    .disabled(ep.addressString == nil)
                                }
                            }
                        }
                    }
                    .padding(6)
                }

                // Direct IP:Port Wireless Connect
                GroupBox {
                    VStack(alignment: .leading, spacing: 8) {
                        Label("Conexión rápida por IP y puerto", systemImage: "network")
                            .font(.headline)
                        HStack {
                            TextField("IP del S24 Ultra (ej. 192.168.1.42)", text: $manualHost)
                                .textFieldStyle(.roundedBorder)
                            TextField("Puerto", text: $manualPort)
                                .textFieldStyle(.roundedBorder)
                                .frame(width: 90)
                            Button("Conectar y abrir DeX") {
                                Task { await session.connectWirelessEndpoint(host: manualHost, portString: manualPort) }
                            }
                            .buttonStyle(.borderedProminent)
                        }
                    }
                    .padding(6)
                }

                Spacer()
            }
            .padding(24)
            .frame(minWidth: 500)

            // Right: Display Profile & Stream Configuration
            VStack(alignment: .leading, spacing: 16) {
                Text("Configuración del Monitor")
                    .font(.title3.bold())

                Picker("Perfil de pantalla", selection: $session.selectedProfile) {
                    ForEach(DisplayProfile.presets) { preset in
                        Text(preset.name).tag(preset)
                    }
                }
                .pickerStyle(.menu)
                .onChange(of: session.selectedProfile) { _, newValue in
                    session.customBitrateMbps = Double(newValue.bitrateMbps)
                }

                VStack(alignment: .leading, spacing: 6) {
                    HStack {
                        Text("Bitrate de video")
                        Spacer()
                        Text("\(Int(session.customBitrateMbps)) Mbps")
                            .font(.body.monospacedDigit())
                            .foregroundStyle(.secondary)
                    }
                    Slider(value: $session.customBitrateMbps, in: 6...40, step: 2)
                }

                Toggle("Códec H.265 / HEVC (VideoToolbox HW)", isOn: $session.preferHEVC)
                Toggle("Transmitir audio al Mac (48 kHz Estéreo)", isOn: $session.enableAudio)
                Toggle("Apagar pantalla OLED del S24 Ultra al conectar", isOn: $session.turnOffPhoneScreen)
                Toggle("Mapear ⌘ Command → Ctrl (atajos Mac en DeX)", isOn: $session.mapCommandToCtrl)

                Divider()

                VStack(alignment: .leading, spacing: 6) {
                    Text("Resumen técnico")
                        .font(.headline)
                    LabeledContent("Resolución", value: "\(session.selectedProfile.width) × \(session.selectedProfile.height)")
                    LabeledContent("Densidad", value: "\(session.selectedProfile.dpi) DPI")
                    LabeledContent("Frecuencia", value: "\(session.selectedProfile.fps) Hz")
                    LabeledContent("Render", value: "Metal Zero-Copy (Apple Silicon)")
                }
                .font(.callout)

                Spacer()
            }
            .padding(24)
            .frame(minWidth: 320, maxWidth: 380)
            .background(Color(nsColor: .windowBackgroundColor))
        }
        .frame(minWidth: 880, minHeight: 580)
    }

    // MARK: - Wireless Pairing Sheet

    private var wirelessPairingSheet: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text("Emparejar Galaxy S24 Ultra sin cables")
                .font(.title2.bold())

            Text("En tu Galaxy S24 Ultra ve a **Ajustes → Opciones de desarrollador → Depuración inalámbrica → Vincular dispositivo con código de vinculación** e introduce los datos aquí:")
                .font(.callout)
                .foregroundStyle(.secondary)

            if !session.discovery.pairingEndpoints.isEmpty {
                VStack(alignment: .leading, spacing: 6) {
                    Text("Detectados en modo vinculación:")
                        .font(.caption.bold())
                    ForEach(session.discovery.pairingEndpoints) { ep in
                        Button {
                            pairHost = ep.host ?? ""
                            pairPort = ep.port.map(String.init) ?? ""
                        } label: {
                            Label("\(ep.name) (\(ep.addressString ?? "…"))", systemImage: "antenna.radiowaves.left.and.right")
                        }
                        .buttonStyle(.bordered)
                    }
                }
            }

            Form {
                TextField("Dirección IP (ej. 192.168.1.42)", text: $pairHost)
                TextField("Puerto de vinculación (5 dígitos)", text: $pairPort)
                TextField("Código de vinculación (6 dígitos)", text: $pairCode)
            }
            .formStyle(.grouped)

            HStack {
                Spacer()
                Button("Cancelar") { showPairingSheet = false }
                Button("Vincular") {
                    Task {
                        await session.pairWireless(host: pairHost, portString: pairPort, pairingCode: pairCode)
                        if case .idle = session.state {
                            showPairingSheet = false
                        }
                    }
                }
                .buttonStyle(.borderedProminent)
                .disabled(pairHost.isEmpty || pairPort.isEmpty || pairCode.isEmpty)
            }
        }
        .padding(24)
        .frame(width: 460)
    }
}
