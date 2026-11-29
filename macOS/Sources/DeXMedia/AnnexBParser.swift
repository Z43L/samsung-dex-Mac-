import Foundation
import CoreProtocol

/// Splits an Annex-B byte stream (0x00 0x00 0x01 or 0x00 0x00 0x00 0x01) into raw NALU slices.
public enum AnnexBParser {
    public static func splitNALUs(from data: Data) -> [Data] {
        let bytes = [UInt8](data)
        let count = bytes.count
        var nalus: [Data] = []
        var i = 0
        var naluStart = -1

        while i < count {
            var startCodeLen = 0
            if i + 3 < count && bytes[i] == 0 && bytes[i + 1] == 0 && bytes[i + 2] == 0 && bytes[i + 3] == 1 {
                startCodeLen = 4
            } else if i + 2 < count && bytes[i] == 0 && bytes[i + 1] == 0 && bytes[i + 2] == 1 {
                startCodeLen = 3
            }

            if startCodeLen > 0 {
                if naluStart >= 0 && i > naluStart {
                    nalus.append(Data(bytes[naluStart..<i]))
                }
                i += startCodeLen
                naluStart = i
            } else {
                i += 1
            }
        }

        if naluStart >= 0 && naluStart < count {
            nalus.append(Data(bytes[naluStart..<count]))
        }

        return nalus
    }

    /// Converts an array of raw NALUs into AVCC/HVCC 4-byte length-prefixed format for VideoToolbox.
    public static func toLengthPrefixed(_ nalus: [Data]) -> Data {
        let total = nalus.reduce(0) { $0 + 4 + $1.count }
        var out = Data(capacity: total)
        for nalu in nalus {
            var len = UInt32(nalu.count).bigEndian
            withUnsafeBytes(of: &len) { out.append(contentsOf: $0) }
            out.append(nalu)
        }
        return out
    }

    public static func h264NALType(_ nalu: Data) -> UInt8? {
        guard let first = nalu.first else { return nil }
        return first & 0x1F
    }

    public static func hevcNALType(_ nalu: Data) -> UInt8? {
        guard let first = nalu.first else { return nil }
        return (first >> 1) & 0x3F
    }
}
