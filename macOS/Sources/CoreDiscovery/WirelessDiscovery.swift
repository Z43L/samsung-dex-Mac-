import Foundation
import Network
import CoreImage
import AppKit

public enum DiscoveredServiceKind: String, Sendable, Equatable {
    case connect = "_adb-tls-connect._tcp"
    case pairing = "_adb-tls-pairing._tcp"
}

public struct DiscoveredAndroidEndpoint: Identifiable, Hashable, Sendable {
    public let id: String
    public let name: String
    public let kind: DiscoveredServiceKind
    public let host: String?
    public let port: UInt16?

    public init(id: String, name: String, kind: DiscoveredServiceKind, host: String?, port: UInt16?) {
        self.id = id
        self.name = name
        self.kind = kind
        self.host = host
        self.port = port
    }

    public var addressString: String? {
        guard let host, let port else { return nil }
        return "\(host):\(port)"
    }
}

/// Discovers Galaxy S24 Ultra Wireless Debugging services on the local Wi-Fi network via Bonjour/mDNS.
@MainActor
public final class WirelessDiscoveryService: ObservableObject {
    @Published public private(set) var connectEndpoints: [DiscoveredAndroidEndpoint] = []
    @Published public private(set) var pairingEndpoints: [DiscoveredAndroidEndpoint] = []
    @Published public private(set) var isScanning: Bool = false

    private var connectBrowser: NWBrowser?
    private var pairingBrowser: NWBrowser?
    private let queue = DispatchQueue(label: "com.dexmonitor.discovery")
    private var resolvers: [String: NetService] = [:]
    private var resolverDelegates: [String: NetServiceResolverDelegate] = [:]

    public init() {}

    public func start() {
        stop()
        isScanning = true
        connectBrowser = makeBrowser(for: .connect)
        pairingBrowser = makeBrowser(for: .pairing)
        connectBrowser?.start(queue: queue)
        pairingBrowser?.start(queue: queue)
    }

    public func stop() {
        connectBrowser?.cancel()
        pairingBrowser?.cancel()
        connectBrowser = nil
        pairingBrowser = nil
        for service in resolvers.values {
            service.stop()
        }
        resolvers.removeAll()
        resolverDelegates.removeAll()
        isScanning = false
    }

    private func makeBrowser(for kind: DiscoveredServiceKind) -> NWBrowser {
        let descriptor = NWBrowser.Descriptor.bonjour(type: kind.rawValue, domain: "local.")
        let params = NWParameters()
        params.includePeerToPeer = true
        let browser = NWBrowser(for: descriptor, using: params)

        browser.browseResultsChangedHandler = { [weak self] results, _ in
            let discovered: [(id: String, name: String, domain: String)] = results.compactMap { result in
                if case let .service(name, _, domain, _) = result.endpoint {
                    return (id: "\(kind.rawValue)::\(name)", name: name, domain: domain)
                }
                return nil
            }
            Task { @MainActor [weak self] in
                self?.updateResults(discovered, kind: kind)
            }
        }
        return browser
    }

    private func updateResults(_ items: [(id: String, name: String, domain: String)], kind: DiscoveredServiceKind) {
        let existingList = (kind == .connect) ? connectEndpoints : pairingEndpoints
        let existingMap = Dictionary(uniqueKeysWithValues: existingList.map { ($0.id, $0) })

        var updated: [DiscoveredAndroidEndpoint] = []
        for item in items {
            if let existing = existingMap[item.id] {
                updated.append(existing)
            } else {
                let ep = DiscoveredAndroidEndpoint(id: item.id, name: item.name, kind: kind, host: nil, port: nil)
                updated.append(ep)
                resolveService(id: item.id, name: item.name, type: kind.rawValue + ".", domain: item.domain, kind: kind)
            }
        }

        if kind == .connect {
            connectEndpoints = updated
        } else {
            pairingEndpoints = updated
        }
    }

    private func resolveService(id: String, name: String, type: String, domain: String, kind: DiscoveredServiceKind) {
        let netService = NetService(domain: domain, type: type, name: name)
        let delegate = NetServiceResolverDelegate { [weak self] host, port in
            Task { @MainActor [weak self] in
                guard let self else { return }
                let resolved = DiscoveredAndroidEndpoint(id: id, name: name, kind: kind, host: host, port: port)
                if kind == .connect {
                    if let idx = self.connectEndpoints.firstIndex(where: { $0.id == id }) {
                        self.connectEndpoints[idx] = resolved
                    }
                } else {
                    if let idx = self.pairingEndpoints.firstIndex(where: { $0.id == id }) {
                        self.pairingEndpoints[idx] = resolved
                    }
                }
            }
        }
        netService.delegate = delegate
        resolvers[id] = netService
        resolverDelegates[id] = delegate
        netService.resolve(withTimeout: 5.0)
    }

    /// Generates an Android Wireless Debugging QR code payload (`WIFI:T:ADB;S:<name>;P:<pass>;;`).
    public static func generatePairingQR(serviceName: String, password: String) -> NSImage? {
        let payload = "WIFI:T:ADB;S:\(serviceName);P:\(password);;"
        guard let filter = CIFilter(name: "CIQRCodeGenerator") else { return nil }
        filter.setValue(Data(payload.utf8), forKey: "inputMessage")
        filter.setValue("M", forKey: "inputCorrectionLevel")
        guard let outputImage = filter.outputImage else { return nil }
        let scaled = outputImage.transformed(by: CGAffineTransform(scaleX: 8, y: 8))
        let rep = NSCIImageRep(ciImage: scaled)
        let nsImage = NSImage(size: rep.size)
        nsImage.addRepresentation(rep)
        return nsImage
    }
}

private final class NetServiceResolverDelegate: NSObject, NetServiceDelegate {
    private let onResolved: (String, UInt16) -> Void

    init(onResolved: @escaping (String, UInt16) -> Void) {
        self.onResolved = onResolved
    }

    func netServiceDidResolveAddress(_ sender: NetService) {
        guard sender.port > 0 else { return }
        let port = UInt16(sender.port)
        if let ip = extractIPv4(from: sender.addresses ?? []) {
            onResolved(ip, port)
        } else if let hostName = sender.hostName {
            onResolved(hostName.trimmingCharacters(in: CharacterSet(charactersIn: ".")), port)
        }
    }

    private func extractIPv4(from addresses: [Data]) -> String? {
        for data in addresses {
            var hostname = [CChar](repeating: 0, count: Int(NI_MAXHOST))
            let result = data.withUnsafeBytes { rawPtr -> Int32 in
                guard let sockaddrPtr = rawPtr.baseAddress?.assumingMemoryBound(to: sockaddr.self) else {
                    return -1
                }
                guard sockaddrPtr.pointee.sa_family == sa_family_t(AF_INET) else {
                    return -1
                }
                return getnameinfo(
                    sockaddrPtr,
                    socklen_t(data.count),
                    &hostname,
                    socklen_t(hostname.count),
                    nil,
                    0,
                    NI_NUMERICHOST
                )
            }
            if result == 0 {
                let ip = hostname.withUnsafeBufferPointer { buf -> String in
                    let bytes = buf.prefix { $0 != 0 }.map { UInt8(bitPattern: $0) }
                    return String(decoding: bytes, as: UTF8.self)
                }
                if !ip.isEmpty {
                    return ip
                }
            }
        }
        return nil
    }
}
