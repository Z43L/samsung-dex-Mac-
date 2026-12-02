//! Phase 2 pipeline tests.
//!
//! 1. Decode the REAL Phase-0 capture (`/tmp/capture-real.h265`, the
//!    Galaxy S23 Ultra's HEVC stream recorded over Wi-Fi) — skipped
//!    gracefully when the file is absent (CI), asserted when present.
//! 2. Render a synthetic NV12 frame headlessly and verify pixel math.
//! 3. Decode + render integration when the capture exists.
//! 4. Audio memory sink accounting.

use dex_media::audio::{AudioSink, MemorySink};
use dex_media::decoder::VideoDecoder;
use dex_media::renderer::Renderer;
use dex_media::annexb::split_nalus;

const CAPTURE: &str = "/tmp/capture-real.h265";

/// Rebuild access units from the raw Annex-B capture: a new AU starts
/// when a VCL NAL (HEVC types 0–31) arrives and the current AU already
/// holds a VCL NAL. This mirrors how the live client feeds the decoder:
/// one protocol frame (one MediaCodec output buffer) at a time.
fn access_units(data: &[u8]) -> Vec<Vec<u8>> {
    use dex_media::annexb::hevc_nal_type;
    let mut aus: Vec<Vec<u8>> = Vec::new();
    let mut current: Vec<u8> = Vec::new();
    let mut current_has_vcl = false;
    for nalu in split_nalus(data) {
        let is_vcl = hevc_nal_type(nalu).map(|t| t <= 31).unwrap_or(false);
        if is_vcl && current_has_vcl {
            aus.push(std::mem::take(&mut current));
            current_has_vcl = false;
        }
        current.extend_from_slice(&[0, 0, 0, 1]);
        current.extend_from_slice(nalu);
        if is_vcl {
            current_has_vcl = true;
        }
    }
    if !current.is_empty() {
        aus.push(current);
    }
    aus
}

fn decode_real_capture() -> Option<Vec<dex_media::decoder::DecodedFrame>> {
    let data = std::fs::read(CAPTURE).ok()?;
    let mut dec = VideoDecoder::new(true).expect("decoder init");
    let mut frames = Vec::new();
    for au in access_units(&data) {
        frames.extend(dec.decode_annexb(&au, true, 0).expect("decode AU"));
    }
    frames.extend(dec.drain());
    Some(frames)
}

#[test]
fn decode_real_galaxy_capture() {
    let Some(frames) = decode_real_capture() else {
        eprintln!("capture {CAPTURE} not present — skipping (expected outside David's VM)");
        return;
    };
    assert!(frames.len() > 100, "expected >100 decoded frames, got {}", frames.len());
    assert_eq!(frames[0].width, 1920);
    assert_eq!(frames[0].height, 1080);
    assert!(frames.iter().all(|f| f.nv12.is_some() || f.is_hardware));
    eprintln!("decoded {} frames, hardware_active path used where available", frames.len());
}

#[test]
fn render_synthetic_nv12() {
    // 4x2 NV12: Y all 76 (BT.601 red luma), UV = (85, 255) -> red-ish.
    let (w, h) = (4usize, 2usize);
    let mut nv12 = vec![76u8; w * h];
    nv12.extend_from_slice(&[85, 255, 85, 255]);
    let mut renderer = Renderer::new_headless().expect("headless EGL");
    let rgba = renderer.render_nv12(&nv12, w as u32, h as u32).expect("render");
    assert_eq!(rgba.len(), w * h * 4);
    let px = &rgba[0..4];
    // BT.601 full-range approx of (76, 85, 255): R high, G low, B low.
    assert!(px[0] > 180, "R should be high, got {px:?}");
    assert!(px[1] < 90, "G should be low, got {px:?}");
    assert!(px[2] < 90, "B should be low, got {px:?}");
}

#[test]
fn decode_and_render_first_frame() {
    let Some(frames) = decode_real_capture() else {
        eprintln!("capture not present — skipping integration render");
        return;
    };
    let first = frames.iter().find(|f| f.nv12.is_some()).expect("a software frame");
    let nv12 = first.nv12.as_ref().unwrap();
    assert_eq!(split_nalus(nv12).len(), 0); // sanity: pixels are not a bitstream
    let mut renderer = Renderer::new_headless().expect("headless EGL");
    let rgba = renderer
        .render_nv12(nv12, first.width, first.height)
        .expect("render decoded frame");
    assert_eq!(rgba.len(), (first.width * first.height * 4) as usize);
    // The DeX desktop is not a black frame: expect meaningful variance.
    let distinct: std::collections::HashSet<&[u8]> =
        rgba.chunks_exact(4).step_by(4096).collect();
    assert!(distinct.len() > 4, "rendered frame looks flat/black: {} distinct samples", distinct.len());
}

#[test]
fn audio_memory_sink() {
    let mut sink = MemorySink::default();
    // 100 ms of silence at 48 kHz stereo S16 = 4800 frames = 19200 bytes.
    sink.write_pcm(&vec![0u8; 19_200]);
    assert_eq!(sink.queued_frames(), 4800);
    sink.write_pcm(&vec![0u8; 4]);
    assert_eq!(sink.queued_frames(), 4801);
}
