//! Port of Swift SelfTest case 7 (Annex-B NALU parser + HVCC conversion).

use dex_media::annexb::*;

#[test]
fn splits_4byte_and_3byte_start_codes() {
    let stream: &[u8] = &[
        0x00, 0x00, 0x00, 0x01, 0x40, 0x01, 0xAA, //
        0x00, 0x00, 0x01, 0x42, 0x01, 0xBB,
    ];
    let nalus = split_nalus(stream);
    assert_eq!(nalus.len(), 2);
    assert_eq!(hevc_nal_type(nalus[0]), Some(32)); // VPS
    assert_eq!(hevc_nal_type(nalus[1]), Some(33)); // SPS

    let hvcc = to_length_prefixed(&nalus);
    assert_eq!(u32::from_be_bytes(hvcc[0..4].try_into().unwrap()), 3);
    assert_eq!(hvcc.len(), 14);
}

#[test]
fn h264_types() {
    assert_eq!(h264_nal_type(&[0x67, 0x00]), Some(7)); // SPS
    assert_eq!(h264_nal_type(&[0x68, 0x00]), Some(8)); // PPS
    assert_eq!(h264_nal_type(&[0x65, 0x00]), Some(5)); // IDR
    assert_eq!(h264_nal_type(&[]), None);
}
