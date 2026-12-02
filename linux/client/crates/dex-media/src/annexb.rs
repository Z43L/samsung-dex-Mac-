//! Annex-B stream splitting — faithful port of Swift
//! `DeXMedia/AnnexBParser.swift`.

/// Splits an Annex-B byte stream (0x00 0x00 0x01 or 0x00 0x00 0x00 0x01)
/// into raw NALU slices (without their start codes).
pub fn split_nalus(data: &[u8]) -> Vec<&[u8]> {
    let count = data.len();
    let mut nalus = Vec::new();
    let mut i = 0usize;
    let mut nalu_start: Option<usize> = None;

    while i < count {
        let mut start_code_len = 0usize;
        if i + 3 < count && data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 0 && data[i + 3] == 1 {
            start_code_len = 4;
        } else if i + 2 < count && data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            start_code_len = 3;
        }

        if start_code_len > 0 {
            if let Some(start) = nalu_start {
                if i > start {
                    nalus.push(&data[start..i]);
                }
            }
            i += start_code_len;
            nalu_start = Some(i);
        } else {
            i += 1;
        }
    }

    if let Some(start) = nalu_start {
        if start < count {
            nalus.push(&data[start..count]);
        }
    }

    nalus
}

/// Converts raw NALUs into AVCC/HVCC 4-byte length-prefixed format.
pub fn to_length_prefixed(nalus: &[&[u8]]) -> Vec<u8> {
    let total: usize = nalus.iter().map(|n| 4 + n.len()).sum();
    let mut out = Vec::with_capacity(total);
    for nalu in nalus {
        out.extend_from_slice(&(nalu.len() as u32).to_be_bytes());
        out.extend_from_slice(nalu);
    }
    out
}

pub fn h264_nal_type(nalu: &[u8]) -> Option<u8> {
    nalu.first().map(|b| b & 0x1F)
}

pub fn hevc_nal_type(nalu: &[u8]) -> Option<u8> {
    nalu.first().map(|b| (b >> 1) & 0x3F)
}
