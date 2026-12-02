//! dex-media — Phase 2 of the Linux port: Annex-B parsing, libavcodec
//! decoding (VA-API hardware when a render node exists, software
//! fallback), EGL/GLES NV12 rendering and ALSA audio playback.
//!
//! Mirrors the Swift `DeXMedia` module (AnnexBParser, VideoDecoder,
//! MetalVideoRenderer, AudioPlayer).

pub mod annexb;
pub mod audio;
pub mod decoder;
pub mod renderer;

pub use audio::{AlsaSink, AudioSink, MemorySink};
pub use decoder::{DecodedFrame, VideoDecoder};
pub use renderer::Renderer;
