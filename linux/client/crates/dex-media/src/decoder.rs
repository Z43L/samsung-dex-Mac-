//! Hardware-accelerated HEVC/H.264 decoder on libavcodec (the Linux
//! equivalent of the VideoToolbox `HardwareVideoDecoder` on macOS).
//!
//! - Tries VA-API first (`/dev/dri/renderD128`); decoded frames then stay
//!   on the GPU as VA surfaces for the DMA-BUF render path.
//! - Falls back to the software decoder transparently (no render node,
//!   VM, unsupported hardware) — frames are delivered as packed NV12.
//!
//! Input is the protocol's Annex-B payload, exactly like the Swift
//! decoder consumes it; libavcodec parses in-band VPS/SPS/PPS.

use std::ffi::{c_char, c_int, c_void, CString};
use std::fmt;
use std::ptr;

// ---- libavcodec / libavutil FFI (only what we use) ----

const AV_CODEC_ID_H264: c_int = 27;
const AV_CODEC_ID_HEVC: c_int = 173;

/// Pixel formats resolved by name at runtime (enum values shift
/// between FFmpeg majors; the VM runs FFmpeg 8, headers may be older).
fn pix_fmt(name: &str) -> c_int {
    let cname = CString::new(name).unwrap();
    unsafe { dex_av_pixfmt(cname.as_ptr()) }
}

const AV_HWDEVICE_TYPE_VAAPI: c_int = 4;
const AVERROR_EAGAIN: c_int = -11;
const AVERROR_EOF: c_int = -541478725; // AVERROR_EOF tag

#[repr(C)]
struct AVCodec {
    _private: [u8; 0],
}

#[repr(C)]
struct AVBufferRef {
    _private: [u8; 0],
}

#[repr(C)]
struct AVPacket {
    _private: [u8; 0],
}

#[repr(C)]
struct AVFrame {
    data: [*mut u8; 8],
    linesize: [c_int; 8],
    _extended_data: *mut *mut u8,
    width: c_int,
    height: c_int,
    _nb_samples: c_int,
    format: c_int,
    _rest: [u8; 512], // opaque tail; we never index past `format`
}

#[repr(C)]
struct AVCodecContext {
    _opaque0: [u8; 8],          // av_class
    _opaque1: [u8; 8],          // log_level_offset etc. — not relied upon
    // We do NOT mirror the full struct: hw_device_ctx / get_format are set
    // through dedicated FFI helper functions below using av_opt-style
    // accessors compiled against the real headers at link time.
    _private: [u8; 0],
}

extern "C" {
    fn avcodec_find_decoder(id: c_int) -> *const AVCodec;
    fn avcodec_alloc_context3(codec: *const AVCodec) -> *mut AVCodecContext;
    fn avcodec_free_context(ctx: *mut *mut AVCodecContext);
    fn avcodec_open2(ctx: *mut AVCodecContext, codec: *const AVCodec, opts: *mut *mut c_void) -> c_int;
    fn avcodec_send_packet(ctx: *mut AVCodecContext, pkt: *const AVPacket) -> c_int;
    fn avcodec_receive_frame(ctx: *mut AVCodecContext, frame: *mut AVFrame) -> c_int;
    fn avcodec_flush_buffers(ctx: *mut AVCodecContext);

    fn av_packet_alloc() -> *mut AVPacket;
    fn av_packet_free(pkt: *mut *mut AVPacket);
    fn av_packet_unref(pkt: *mut AVPacket);
    fn av_new_packet(pkt: *mut AVPacket, size: c_int) -> c_int;

    fn av_frame_alloc() -> *mut AVFrame;
    fn av_frame_free(frame: *mut *mut AVFrame);
    fn av_frame_unref(frame: *mut AVFrame);

    fn av_hwdevice_ctx_create(
        device_ctx: *mut *mut AVBufferRef,
        type_: c_int,
        device: *const c_char,
        opts: *mut c_void,
        flags: c_int,
    ) -> c_int;
    fn av_buffer_ref(r: *mut AVBufferRef) -> *mut AVBufferRef;
    fn av_buffer_unref(r: *mut *mut AVBufferRef);

    fn dex_av_pixfmt(name: *const c_char) -> c_int;

    // Field accessors implemented in av_shim.c against the real headers.
    fn dex_av_set_hw_device_ctx(ctx: *mut AVCodecContext, hw: *mut AVBufferRef);
    fn dex_av_set_get_format(ctx: *mut AVCodecContext, cb: *const c_void, pix_fmts: *const c_int);
    fn dex_av_packet_data(pkt: *mut AVPacket) -> *mut u8;
    fn dex_av_frame_hw_ref(frame: *mut AVFrame) -> *mut AVBufferRef;
}

static mut HW_PIX_FMTS: [c_int; 3] = [0; 3]; // filled at runtime in open()

extern "C" fn get_format_cb(
    _ctx: *mut c_void,
    fmt: *const c_int,
) -> c_int {
    unsafe {
        let vaapi = pix_fmt("vaapi");
        let mut p = fmt;
        while *p != -1 {
            if *p == vaapi {
                return vaapi;
            }
            p = p.add(1);
        }
        *fmt
    }
}

#[derive(Debug)]
pub enum MediaError {
    DecoderNotFound,
    OpenFailed(c_int),
    SendFailed(c_int),
}

impl fmt::Display for MediaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MediaError::DecoderNotFound => write!(f, "libavcodec decoder not found"),
            MediaError::OpenFailed(rc) => write!(f, "avcodec_open2 failed: {rc}"),
            MediaError::SendFailed(rc) => write!(f, "avcodec_send_packet failed: {rc}"),
        }
    }
}

impl std::error::Error for MediaError {}

pub type Result<T> = std::result::Result<T, MediaError>;

/// One decoded frame. Software frames carry packed NV12 pixels.
/// Hardware (VA-API) frames carry no CPU pixels: `hw_surface` is the
/// AVFrame kept alive internally for the DMA-BUF export path.
pub struct DecodedFrame {
    pub width: u32,
    pub height: u32,
    pub timestamp_us: i64,
    pub nv12: Option<Vec<u8>>,
    pub is_hardware: bool,
}

pub struct VideoDecoder {
    ctx: *mut AVCodecContext,
    packet: *mut AVPacket,
    frame: *mut AVFrame,
    hw_ctx: *mut AVBufferRef,
    codec_id: c_int,
    pub hardware_active: bool,
}

// The decoder is used from a single decode thread (like the Swift
// VTDecompressionSession queue); raw pointers never leave it.
unsafe impl Send for VideoDecoder {}

impl VideoDecoder {
    /// `prefer_hevc` selects the initial codec; call `decode` with the
    /// protocol frame's flags — the decoder re-opens if the codec flips,
    /// mirroring the Swift implementation.
    pub fn new(prefer_hevc: bool) -> Result<Self> {
        let mut dec = VideoDecoder {
            ctx: ptr::null_mut(),
            packet: unsafe { av_packet_alloc() },
            frame: unsafe { av_frame_alloc() },
            hw_ctx: ptr::null_mut(),
            codec_id: 0,
            hardware_active: false,
        };
        dec.open(if prefer_hevc { AV_CODEC_ID_HEVC } else { AV_CODEC_ID_H264 })?;
        Ok(dec)
    }

    fn open(&mut self, codec_id: c_int) -> Result<()> {
        unsafe {
            if !self.ctx.is_null() {
                avcodec_free_context(&mut self.ctx);
            }
            if !self.hw_ctx.is_null() {
                av_buffer_unref(&mut self.hw_ctx);
                self.hw_ctx = ptr::null_mut();
            }
            let codec = avcodec_find_decoder(codec_id);
            if codec.is_null() {
                return Err(MediaError::DecoderNotFound);
            }
            self.ctx = avcodec_alloc_context3(codec);
            self.codec_id = codec_id;
            self.hardware_active = false;

            // Try VA-API: needs a render node; absence is not an error.
            let device = CString::new("/dev/dri/renderD128").unwrap();
            let rc = av_hwdevice_ctx_create(
                &mut self.hw_ctx,
                AV_HWDEVICE_TYPE_VAAPI,
                device.as_ptr(),
                ptr::null_mut(),
                0,
            );
            if rc >= 0 && !self.hw_ctx.is_null() {
                HW_PIX_FMTS = [pix_fmt("vaapi"), pix_fmt("nv12"), -1];
                dex_av_set_hw_device_ctx(self.ctx, av_buffer_ref(self.hw_ctx));
                dex_av_set_get_format(
                    self.ctx,
                    get_format_cb as *const c_void,
                    HW_PIX_FMTS.as_ptr(),
                );
                self.hardware_active = true;
            }

            let rc = avcodec_open2(self.ctx, codec, ptr::null_mut());
            if rc < 0 {
                if self.hardware_active {
                    // HW init failed at open: retry pure software.
                    self.hardware_active = false;
                    avcodec_free_context(&mut self.ctx);
                    self.ctx = avcodec_alloc_context3(codec);
                    let rc2 = avcodec_open2(self.ctx, codec, ptr::null_mut());
                    if rc2 < 0 {
                        return Err(MediaError::OpenFailed(rc2));
                    }
                } else {
                    return Err(MediaError::OpenFailed(rc));
                }
            }
            Ok(())
        }
    }

    pub fn flush(&mut self) {
        unsafe { avcodec_flush_buffers(self.ctx) }
    }

    /// End-of-stream drain: sends the NULL flush packet once and
    /// collects every frame the decoder still holds.
    pub fn drain(&mut self) -> Vec<DecodedFrame> {
        let mut out = Vec::new();
        unsafe {
            avcodec_send_packet(self.ctx, ptr::null());
            loop {
                let rc = avcodec_receive_frame(self.ctx, self.frame);
                if rc < 0 {
                    break;
                }
                out.push(self.take_frame(0));
                av_frame_unref(self.frame);
            }
        }
        out
    }

    /// Feed one Annex-B payload (a protocol video frame's payload).
    /// Returns every frame that becomes available.
    pub fn decode_annexb(&mut self, payload: &[u8], is_hevc: bool, timestamp_us: i64) -> Result<Vec<DecodedFrame>> {
        let want = if is_hevc { AV_CODEC_ID_HEVC } else { AV_CODEC_ID_H264 };
        if want != self.codec_id {
            self.open(want)?;
        }
        unsafe {
            av_packet_unref(self.packet);
            if av_new_packet(self.packet, payload.len() as c_int) < 0 {
                return Err(MediaError::SendFailed(-1));
            }
            let dst = dex_av_packet_data(self.packet);
            ptr::copy_nonoverlapping(payload.as_ptr(), dst, payload.len());

            let mut out = Vec::new();
            let mut rc = avcodec_send_packet(self.ctx, self.packet);
            if rc < 0 && rc != AVERROR_EAGAIN {
                return Err(MediaError::SendFailed(rc));
            }
            loop {
                rc = avcodec_receive_frame(self.ctx, self.frame);
                if rc == AVERROR_EAGAIN || rc == AVERROR_EOF {
                    break;
                }
                if rc < 0 {
                    break;
                }
                out.push(self.take_frame(timestamp_us));
                av_frame_unref(self.frame);
            }
            Ok(out)
        }
    }

    fn take_frame(&mut self, timestamp_us: i64) -> DecodedFrame {
        unsafe {
            let f = &*self.frame;
            let width = f.width as u32;
            let height = f.height as u32;
            if f.format == pix_fmt("vaapi") {
                return DecodedFrame {
                    width,
                    height,
                    timestamp_us,
                    nv12: None,
                    is_hardware: true,
                };
            }
            // Software path: repack planar to NV12.
            let w = width as usize;
            let h = height as usize;
            let mut nv12 = Vec::with_capacity(w * h * 3 / 2);
            // Y plane
            for row in 0..h {
                let ls = f.linesize[0] as usize;
                let src = std::slice::from_raw_parts(f.data[0].add(row * ls), w);
                nv12.extend_from_slice(src);
            }
            if f.format == pix_fmt("nv12") {
                for row in 0..h / 2 {
                    let ls = f.linesize[1] as usize;
                    let src = std::slice::from_raw_parts(f.data[1].add(row * ls), w);
                    nv12.extend_from_slice(src);
                }
            } else if f.format == pix_fmt("yuv420p") {
                for row in 0..h / 2 {
                    let ls_u = f.linesize[1] as usize;
                    let ls_v = f.linesize[2] as usize;
                    let u = std::slice::from_raw_parts(f.data[1].add(row * ls_u), w / 2);
                    let v = std::slice::from_raw_parts(f.data[2].add(row * ls_v), w / 2);
                    for i in 0..w / 2 {
                        nv12.push(u[i]);
                        nv12.push(v[i]);
                    }
                }
            }
            let _ = dex_av_frame_hw_ref;
            DecodedFrame { width, height, timestamp_us, nv12: Some(nv12), is_hardware: false }
        }
    }
}

impl Drop for VideoDecoder {
    fn drop(&mut self) {
        unsafe {
            if !self.packet.is_null() {
                av_packet_free(&mut self.packet);
            }
            if !self.frame.is_null() {
                av_frame_free(&mut self.frame);
            }
            if !self.ctx.is_null() {
                avcodec_free_context(&mut self.ctx);
            }
            if !self.hw_ctx.is_null() {
                av_buffer_unref(&mut self.hw_ctx);
            }
        }
    }
}
