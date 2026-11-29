import SwiftUI
import AppKit

@main
struct DeXMonitorApp: App {
    @StateObject private var session = SessionController()

    var body: some Scene {
        WindowGroup("DeXMonitor") {
            ContentView(session: session)
        }
        .windowStyle(.titleBar)
        .commands {
            CommandMenu("DeX") {
                Button("Refrescar dispositivos") {
                    Task { await session.refreshDevices() }
                }
                .keyboardShortcut("r", modifiers: [.command])

                Divider()

                Button(session.isPhoneScreenOff ? "Encender pantalla del S24 Ultra" : "Apagar pantalla del S24 Ultra") {
                    session.togglePhoneScreen()
                }
                .disabled(!session.state.isStreaming)
                .keyboardShortcut("l", modifiers: [.command, .shift])

                Button("Enviar portapapeles a DeX") {
                    session.pushMacClipboardToDeX()
                }
                .disabled(!session.state.isStreaming)

                Divider()

                Button("Desconectar") {
                    session.disconnect()
                }
                .disabled(!session.state.isStreaming)
            }
        }

        MenuBarExtra {
            if session.state.isStreaming {
                Text("\(session.activeDeviceName) · \(Int(session.fps)) FPS · \(session.batteryLevel)%")
                Divider()
                Button(session.isPhoneScreenOff ? "Encender pantalla del teléfono" : "Apagar pantalla del teléfono") {
                    session.togglePhoneScreen()
                }
                Button(session.isAudioMuted ? "Activar audio" : "Silenciar audio") {
                    session.toggleAudioMute()
                }
                Button("Mostrar ventana Monitor") {
                    NSApp.activate(ignoringOtherApps: true)
                }
                Divider()
                Button("Desconectar") {
                    session.disconnect()
                }
            } else {
                Text("DeXMonitor — Desconectado")
                Divider()
                ForEach(session.adbDevices) { device in
                    Button("Conectar a \(device.displayName)") {
                        NSApp.activate(ignoringOtherApps: true)
                        Task { await session.startSession(serial: device.id) }
                    }
                }
                Button("Abrir DeXMonitor") {
                    NSApp.activate(ignoringOtherApps: true)
                }
                Divider()
                Button("Salir") {
                    session.disconnect()
                    NSApp.terminate(nil)
                }
            }
        } label: {
            Image(systemName: session.state.isStreaming ? "display.2" : "display")
        }
    }
}
