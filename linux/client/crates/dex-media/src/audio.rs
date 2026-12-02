//! Audio playback for the server's PCM stream (48 kHz, stereo, S16LE) —
//! the Linux equivalent of the AVAudioEngine `AudioPlayer` on macOS.
//!
//! Primary sink: ALSA (`default` device — on modern distros this routes
//! to PipeWire/PulseAudio through the ALSA compat layer, so no extra
//! daemon dependency is introduced). A memory sink is provided for
//! tests and headless runs.

use std::ffi::{c_char, c_int, c_uint, c_ulong, c_void, CString};
use std::fmt;

pub const SAMPLE_RATE: u32 = 48_000;
pub const CHANNELS: u32 = 2;

// ---- ALSA FFI (subset) ----
const SND_PCM_STREAM_PLAYBACK: c_int = 0;
const SND_PCM_FORMAT_S16_LE: c_int = 2;
const SND_PCM_ACCESS_RW_INTERLEAVED: c_int = 3;

extern "C" {
    fn snd_pcm_open(pcm: *mut *mut c_void, name: *const c_char, stream: c_int, mode: c_int) -> c_int;
    fn snd_pcm_set_params(
        pcm: *mut c_void,
        format: c_int,
        access: c_int,
        channels: c_uint,
        rate: c_uint,
        soft_resample: c_int,
        latency: c_uint,
    ) -> c_int;
    fn snd_pcm_writei(pcm: *mut c_void, buffer: *const c_void, size: c_ulong) -> isize;
    fn snd_pcm_recover(pcm: *mut c_void, err: c_int, silent: c_int) -> c_int;
    fn snd_pcm_drain(pcm: *mut c_void) -> c_int;
    fn snd_pcm_close(pcm: *mut c_void) -> c_int;
}

#[derive(Debug)]
pub enum AudioError {
    OpenFailed(c_int),
    ParamsFailed(c_int),
}

impl fmt::Display for AudioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AudioError::OpenFailed(rc) => write!(f, "snd_pcm_open failed: {rc}"),
            AudioError::ParamsFailed(rc) => write!(f, "snd_pcm_set_params failed: {rc}"),
        }
    }
}

impl std::error::Error for AudioError {}

pub type Result<T> = std::result::Result<T, AudioError>;

pub trait AudioSink {
    /// Queue interleaved S16LE stereo samples at 48 kHz.
    fn write_pcm(&mut self, samples: &[u8]);
    fn queued_frames(&self) -> usize;
}

pub struct AlsaSink {
    pcm: *mut c_void,
    frames: usize,
}

unsafe impl Send for AlsaSink {}

impl AlsaSink {
    pub fn open_default() -> Result<Self> {
        unsafe {
            let mut pcm: *mut c_void = std::ptr::null_mut();
            let name = CString::new("default").unwrap();
            let rc = snd_pcm_open(&mut pcm, name.as_ptr(), SND_PCM_STREAM_PLAYBACK, 0);
            if rc < 0 {
                return Err(AudioError::OpenFailed(rc));
            }
            // 200 ms latency target, like a call-grade audio path.
            let rc = snd_pcm_set_params(
                pcm,
                SND_PCM_FORMAT_S16_LE,
                SND_PCM_ACCESS_RW_INTERLEAVED,
                CHANNELS,
                SAMPLE_RATE,
                1,
                200_000,
            );
            if rc < 0 {
                snd_pcm_close(pcm);
                return Err(AudioError::ParamsFailed(rc));
            }
            Ok(AlsaSink { pcm, frames: 0 })
        }
    }
}

impl AudioSink for AlsaSink {
    fn write_pcm(&mut self, samples: &[u8]) {
        let frames = samples.len() / 4; // 2ch * 2B
        if frames == 0 {
            return;
        }
        unsafe {
            let mut written = snd_pcm_writei(self.pcm, samples.as_ptr() as *const c_void, frames as c_ulong);
            if written < 0 {
                snd_pcm_recover(self.pcm, written as c_int, 1);
                written = snd_pcm_writei(self.pcm, samples.as_ptr() as *const c_void, frames as c_ulong);
            }
            if written > 0 {
                self.frames += written as usize;
            }
        }
    }

    fn queued_frames(&self) -> usize {
        self.frames
    }
}

impl Drop for AlsaSink {
    fn drop(&mut self) {
        unsafe {
            if !self.pcm.is_null() {
                snd_pcm_drain(self.pcm);
                snd_pcm_close(self.pcm);
            }
        }
    }
}

/// Test/headless sink: keeps the samples in memory.
#[derive(Default)]
pub struct MemorySink {
    pub data: Vec<u8>,
}

impl AudioSink for MemorySink {
    fn write_pcm(&mut self, samples: &[u8]) {
        self.data.extend_from_slice(samples);
    }

    fn queued_frames(&self) -> usize {
        self.data.len() / 4
    }
}
