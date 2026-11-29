import Foundation
import AVFoundation

/// Low-latency 48kHz Stereo 16-bit PCM audio player backed by AVAudioEngine.
public final class PCMStreamAudioPlayer: @unchecked Sendable {
    private let engine = AVAudioEngine()
    private let playerNode = AVAudioPlayerNode()
    private let format: AVAudioFormat
    private let queue = DispatchQueue(label: "com.dexmonitor.audio", qos: .userInteractive)
    private var isStarted = false
    private var isMuted = false

    public init() {
        self.format = AVAudioFormat(
            commonFormat: .pcmFormatFloat32,
            sampleRate: 48_000,
            channels: 2,
            interleaved: false
        )!
        engine.attach(playerNode)
        engine.connect(playerNode, to: engine.mainMixerNode, format: format)
    }

    public func start() {
        queue.async { [weak self] in
            guard let self, !self.isStarted else { return }
            do {
                try self.engine.start()
                self.playerNode.play()
                self.isStarted = true
            } catch {
                // Non-fatal: continue video without audio
            }
        }
    }

    public func stop() {
        queue.async { [weak self] in
            guard let self, self.isStarted else { return }
            self.playerNode.stop()
            self.engine.stop()
            self.isStarted = false
        }
    }

    public func setMuted(_ muted: Bool) {
        queue.async { [weak self] in
            self?.isMuted = muted
            self?.engine.mainMixerNode.outputVolume = muted ? 0.0 : 1.0
        }
    }

    public func setVolume(_ volume: Float) {
        queue.async { [weak self] in
            guard let self else { return }
            let clamped = max(0.0, min(1.0, volume))
            if !self.isMuted {
                self.engine.mainMixerNode.outputVolume = clamped
            }
        }
    }

    /// Enqueues an interleaved 16-bit little-endian stereo PCM frame from Android.
    public func enqueuePCM16(_ data: Data) {
        queue.async { [weak self] in
            guard let self, self.isStarted, !self.isMuted else { return }
            let frameCount = data.count / 4 // 2 channels * 2 bytes per sample
            guard frameCount > 0,
                  let buffer = AVAudioPCMBuffer(pcmFormat: self.format, frameCapacity: AVAudioFrameCount(frameCount)),
                  let left = buffer.floatChannelData?[0],
                  let right = buffer.floatChannelData?[1] else {
                return
            }
            buffer.frameLength = AVAudioFrameCount(frameCount)
            data.withUnsafeBytes { raw in
                let samples = raw.bindMemory(to: Int16.self)
                let scale: Float = 1.0 / 32768.0
                for i in 0..<frameCount {
                    left[i] = Float(Int16(littleEndian: samples[i * 2])) * scale
                    right[i] = Float(Int16(littleEndian: samples[i * 2 + 1])) * scale
                }
            }
            self.playerNode.scheduleBuffer(buffer)
        }
    }
}
