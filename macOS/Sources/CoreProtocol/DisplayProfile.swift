import Foundation

public struct DisplayProfile: Identifiable, Hashable, Codable, Sendable {
    public let id: String
    public let name: String
    public let width: Int
    public let height: Int
    public let dpi: Int
    public let fps: Int
    public let bitrateMbps: Int
    public let codec: VideoCodec
    public let enableAudio: Bool
    public let turnOffPhoneScreen: Bool

    public init(
        id: String,
        name: String,
        width: Int,
        height: Int,
        dpi: Int,
        fps: Int = 60,
        bitrateMbps: Int = 16,
        codec: VideoCodec = .hevc,
        enableAudio: Bool = true,
        turnOffPhoneScreen: Bool = true
    ) {
        self.id = id
        self.name = name
        self.width = width
        self.height = height
        self.dpi = dpi
        self.fps = fps
        self.bitrateMbps = bitrateMbps
        self.codec = codec
        self.enableAudio = enableAudio
        self.turnOffPhoneScreen = turnOffPhoneScreen
    }

    public var aspectRatio: Double {
        Double(width) / Double(max(1, height))
    }

    public static let presets: [DisplayProfile] = [
        DisplayProfile(
            id: "fhd-60",
            name: "Full HD (1920×1080 · 60Hz)",
            width: 1920,
            height: 1080,
            dpi: 160,
            fps: 60,
            bitrateMbps: 14,
            codec: .hevc
        ),
        DisplayProfile(
            id: "qhd-60",
            name: "QHD 2K (2560×1440 · 60Hz)",
            width: 2560,
            height: 1440,
            dpi: 213,
            fps: 60,
            bitrateMbps: 22,
            codec: .hevc
        ),
        DisplayProfile(
            id: "macbook-16-10",
            name: "MacBook Pro 16:10 (2560×1600 · 60Hz)",
            width: 2560,
            height: 1600,
            dpi: 220,
            fps: 60,
            bitrateMbps: 24,
            codec: .hevc
        ),
        DisplayProfile(
            id: "ultrawide-21-9",
            name: "Ultrawide (3440×1440 · 60Hz)",
            width: 3440,
            height: 1440,
            dpi: 213,
            fps: 60,
            bitrateMbps: 28,
            codec: .hevc
        ),
        DisplayProfile(
            id: "uhd-4k",
            name: "4K UHD (3840×2160 · 60Hz)",
            width: 3840,
            height: 2160,
            dpi: 320,
            fps: 60,
            bitrateMbps: 34,
            codec: .hevc
        )
    ]

    public static let `default` = presets[2] // MacBook Pro 16:10 fits Mac screens beautifully
}
