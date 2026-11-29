import Foundation
import VideoToolbox
import CoreMedia
import CoreVideo
import CoreProtocol

/// Hardware-accelerated HEVC (H.265) / H.264 decoder powered by Apple VideoToolbox.
/// Outputs zero-copy NV12 CVPixelBuffers directly to the Metal renderer.
public final class HardwareVideoDecoder: @unchecked Sendable {
    private var formatDescription: CMVideoFormatDescription?
    private var decompressionSession: VTDecompressionSession?
    private var codec: VideoCodec = .hevc

    // Cached parameter sets
    private var vps: Data?
    private var sps: Data?
    private var pps: Data?

    private let decodeQueue = DispatchQueue(label: "com.dexmonitor.videotoolbox", qos: .userInteractive)
    private let onDecodedFrame: @Sendable (CVPixelBuffer) -> Void

    public init(onDecodedFrame: @escaping @Sendable (CVPixelBuffer) -> Void) {
        self.onDecodedFrame = onDecodedFrame
    }

    deinit {
        invalidate()
    }

    public func invalidate() {
        decodeQueue.sync {
            if let session = decompressionSession {
                VTDecompressionSessionInvalidate(session)
                decompressionSession = nil
            }
            formatDescription = nil
            vps = nil
            sps = nil
            pps = nil
        }
    }

    public func decode(frame: PacketFrame) {
        let isHevc = frame.flags.contains(.hevc)
        let payload = frame.payload
        let timestampUs = frame.timestampUs

        decodeQueue.async { [weak self] in
            self?.processPacket(payload: payload, isHevc: isHevc, timestampUs: timestampUs)
        }
    }

    private func processPacket(payload: Data, isHevc: Bool, timestampUs: Int64) {
        let expectedCodec: VideoCodec = isHevc ? .hevc : .h264
        if expectedCodec != codec {
            resetSession()
            codec = expectedCodec
        }

        let nalus = AnnexBParser.splitNALUs(from: payload)
        guard !nalus.isEmpty else { return }

        var frameNALUs: [Data] = []
        var paramSetsUpdated = false

        if isHevc {
            for nalu in nalus {
                guard let nalType = AnnexBParser.hevcNALType(nalu) else { continue }
                switch nalType {
                case 32: // VPS
                    if vps != nalu { vps = nalu; paramSetsUpdated = true }
                case 33: // SPS
                    if sps != nalu { sps = nalu; paramSetsUpdated = true }
                case 34: // PPS
                    if pps != nalu { pps = nalu; paramSetsUpdated = true }
                default:
                    frameNALUs.append(nalu)
                }
            }
            if paramSetsUpdated || decompressionSession == nil {
                if let vps, let sps, let pps {
                    createHEVCSession(vps: vps, sps: sps, pps: pps)
                }
            }
        } else {
            for nalu in nalus {
                guard let nalType = AnnexBParser.h264NALType(nalu) else { continue }
                switch nalType {
                case 7: // SPS
                    if sps != nalu { sps = nalu; paramSetsUpdated = true }
                case 8: // PPS
                    if pps != nalu { pps = nalu; paramSetsUpdated = true }
                default:
                    frameNALUs.append(nalu)
                }
            }
            if paramSetsUpdated || decompressionSession == nil {
                if let sps, let pps {
                    createH264Session(sps: sps, pps: pps)
                }
            }
        }

        guard !frameNALUs.isEmpty,
              let session = decompressionSession,
              let formatDesc = formatDescription else {
            return
        }

        let avccData = AnnexBParser.toLengthPrefixed(frameNALUs)
        decodeSample(avccData: avccData, timestampUs: timestampUs, session: session, formatDesc: formatDesc)
    }

    private func createHEVCSession(vps: Data, sps: Data, pps: Data) {
        var newDesc: CMVideoFormatDescription?
        let status: OSStatus = vps.withUnsafeBytes { vpsBuf in
            sps.withUnsafeBytes { spsBuf in
                pps.withUnsafeBytes { ppsBuf in
                    let pointers: [UnsafePointer<UInt8>] = [
                        vpsBuf.baseAddress!.assumingMemoryBound(to: UInt8.self),
                        spsBuf.baseAddress!.assumingMemoryBound(to: UInt8.self),
                        ppsBuf.baseAddress!.assumingMemoryBound(to: UInt8.self)
                    ]
                    let sizes: [Int] = [vps.count, sps.count, pps.count]
                    return CMVideoFormatDescriptionCreateFromHEVCParameterSets(
                        allocator: kCFAllocatorDefault,
                        parameterSetCount: 3,
                        parameterSetPointers: pointers,
                        parameterSetSizes: sizes,
                        nalUnitHeaderLength: 4,
                        extensions: nil,
                        formatDescriptionOut: &newDesc
                    )
                }
            }
        }
        guard status == noErr, let desc = newDesc else { return }
        rebuildDecompressionSession(with: desc)
    }

    private func createH264Session(sps: Data, pps: Data) {
        var newDesc: CMVideoFormatDescription?
        let status: OSStatus = sps.withUnsafeBytes { spsBuf in
            pps.withUnsafeBytes { ppsBuf in
                let pointers: [UnsafePointer<UInt8>] = [
                    spsBuf.baseAddress!.assumingMemoryBound(to: UInt8.self),
                    ppsBuf.baseAddress!.assumingMemoryBound(to: UInt8.self)
                ]
                let sizes: [Int] = [sps.count, pps.count]
                return CMVideoFormatDescriptionCreateFromH264ParameterSets(
                    allocator: kCFAllocatorDefault,
                    parameterSetCount: 2,
                    parameterSetPointers: pointers,
                    parameterSetSizes: sizes,
                    nalUnitHeaderLength: 4,
                    formatDescriptionOut: &newDesc
                )
            }
        }
        guard status == noErr, let desc = newDesc else { return }
        rebuildDecompressionSession(with: desc)
    }

    private func rebuildDecompressionSession(with desc: CMVideoFormatDescription) {
        if let existing = decompressionSession {
            VTDecompressionSessionInvalidate(existing)
            decompressionSession = nil
        }
        formatDescription = desc

        let imageBufferAttrs: [CFString: Any] = [
            kCVPixelBufferPixelFormatTypeKey: kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
            kCVPixelBufferMetalCompatibilityKey: true,
            kCVPixelBufferIOSurfacePropertiesKey: [:] as CFDictionary
        ]

        let decoderSpec: [CFString: Any] = [
            kVTVideoDecoderSpecification_EnableHardwareAcceleratedVideoDecoder: true
        ]

        var session: VTDecompressionSession?
        let status = VTDecompressionSessionCreate(
            allocator: kCFAllocatorDefault,
            formatDescription: desc,
            decoderSpecification: decoderSpec as CFDictionary,
            imageBufferAttributes: imageBufferAttrs as CFDictionary,
            outputCallback: nil,
            decompressionSessionOut: &session
        )

        guard status == noErr, let created = session else { return }
        VTSessionSetProperty(created, key: kVTDecompressionPropertyKey_RealTime, value: kCFBooleanTrue)
        decompressionSession = created
    }

    private func decodeSample(
        avccData: Data,
        timestampUs: Int64,
        session: VTDecompressionSession,
        formatDesc: CMVideoFormatDescription
    ) {
        var blockBuffer: CMBlockBuffer?
        let dataCount = avccData.count
        let createStatus = CMBlockBufferCreateWithMemoryBlock(
            allocator: kCFAllocatorDefault,
            memoryBlock: nil,
            blockLength: dataCount,
            blockAllocator: kCFAllocatorDefault,
            customBlockSource: nil,
            offsetToData: 0,
            dataLength: dataCount,
            flags: 0,
            blockBufferOut: &blockBuffer
        )
        guard createStatus == kCMBlockBufferNoErr, let block = blockBuffer else { return }

        let copyStatus = avccData.withUnsafeBytes { rawPtr in
            CMBlockBufferReplaceDataBytes(
                with: rawPtr.baseAddress!,
                blockBuffer: block,
                offsetIntoDestination: 0,
                dataLength: dataCount
            )
        }
        guard copyStatus == kCMBlockBufferNoErr else { return }

        var timing = CMSampleTimingInfo(
            duration: CMTime.invalid,
            presentationTimeStamp: CMTime(value: timestampUs, timescale: 1_000_000),
            decodeTimeStamp: CMTime.invalid
        )
        var sampleSize = dataCount
        var sampleBuffer: CMSampleBuffer?
        let sbStatus = CMSampleBufferCreateReady(
            allocator: kCFAllocatorDefault,
            dataBuffer: block,
            formatDescription: formatDesc,
            sampleCount: 1,
            sampleTimingEntryCount: 1,
            sampleTimingArray: &timing,
            sampleSizeEntryCount: 1,
            sampleSizeArray: &sampleSize,
            sampleBufferOut: &sampleBuffer
        )
        guard sbStatus == noErr, let sb = sampleBuffer else { return }

        let callback = onDecodedFrame
        var infoFlags = VTDecodeInfoFlags()
        let decodeFlags: VTDecodeFrameFlags = [._EnableAsynchronousDecompression]
        VTDecompressionSessionDecodeFrame(
            session,
            sampleBuffer: sb,
            flags: decodeFlags,
            infoFlagsOut: &infoFlags
        ) { status, _, imageBuffer, _, _ in
            if status == noErr, let pixelBuffer = imageBuffer {
                callback(pixelBuffer)
            }
        }
    }

    private func resetSession() {
        if let session = decompressionSession {
            VTDecompressionSessionInvalidate(session)
            decompressionSession = nil
        }
        formatDescription = nil
        vps = nil
        sps = nil
        pps = nil
    }
}
