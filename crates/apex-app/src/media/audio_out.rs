//! Sound through the system's output (cpal: WASAPI, CoreAudio or ALSA).
//! A player's decoding thread fills a [`Ring`] with stereo samples at the
//! device's rate; the device's callback takes them, at the volume set,
//! and gives silence while paused or when they run short.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

#[cfg(all(not(target_arch = "wasm32"), not(target_env = "ohos")))]
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

/// Samples waiting to be heard, shared with the device's callback.
#[derive(Default)]
pub struct Ring {
    buf: Mutex<VecDeque<f32>>,
    /// The volume as f32 bits (0 until set).
    volume: AtomicU32,
    pub paused: AtomicBool,
}

impl Ring {
    pub fn new(volume: f32) -> Arc<Ring> {
        let r = Ring::default();
        r.set_volume(volume);
        Arc::new(r)
    }

    pub fn set_volume(&self, v: f32) {
        self.volume.store(v.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }

    fn volume(&self) -> f32 {
        f32::from_bits(self.volume.load(Ordering::Relaxed))
    }

    /// Stereo samples waiting (pairs).
    pub fn frames(&self) -> usize {
        self.buf.lock().unwrap().len() / 2
    }

    pub fn push(&self, stereo: &[f32]) {
        self.buf.lock().unwrap().extend(stereo);
    }

    /// Fills `out` (`channels` interleaved) with what's waiting: left and
    /// right to the first two channels, their mean to a single one.
    pub fn fill(&self, out: &mut [f32], channels: usize) {
        let channels = channels.max(1);
        out.fill(0.0);
        if self.paused.load(Ordering::Relaxed) {
            return;
        }
        let vol = self.volume();
        let mut buf = self.buf.lock().unwrap();
        for f in out.chunks_mut(channels) {
            let (Some(l), Some(r)) = (buf.pop_front(), buf.pop_front()) else { break };
            if channels == 1 {
                f[0] = (l + r) * 0.5 * vol;
            } else {
                f[0] = l * vol;
                f[1] = r * vol;
            }
        }
    }
}

/// The open output: sound stops when it's dropped.
pub struct Output {
    #[cfg(all(not(target_arch = "wasm32"), not(target_env = "ohos")))]
    _stream: cpal::Stream,
    /// The HarmonyOS renderer, stopped and released with the output.
    #[cfg(target_env = "ohos")]
    renderer: ohos_audio::Renderer,
    /// Samples per second the device takes.
    pub rate: u32,
}

/// The browser version plays no sound of presentations.
#[cfg(target_arch = "wasm32")]
pub fn open(_ring: Arc<Ring>) -> Result<Output, String> {
    Err("no sound output in the browser".into())
}

/// Opens the default output device, taking its sound from `ring`.
#[cfg(all(not(target_arch = "wasm32"), not(target_env = "ohos")))]
pub fn open(ring: Arc<Ring>) -> Result<Output, String> {
    let dev = cpal::default_host().default_output_device().ok_or("no sound output")?;
    let sup = dev.default_output_config().map_err(|e| e.to_string())?;
    let format = sup.sample_format();
    let config: cpal::StreamConfig = sup.into();
    let rate = config.sample_rate;
    let stream = match format {
        cpal::SampleFormat::F32 => build::<f32>(&dev, config, ring),
        cpal::SampleFormat::I16 => build::<i16>(&dev, config, ring),
        cpal::SampleFormat::U16 => build::<u16>(&dev, config, ring),
        cpal::SampleFormat::I32 => build::<i32>(&dev, config, ring),
        f => return Err(format!("sound output format {f:?}")),
    }?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(Output { _stream: stream, rate })
}

#[cfg(all(not(target_arch = "wasm32"), not(target_env = "ohos")))]
fn build<T>(dev: &cpal::Device, config: cpal::StreamConfig, ring: Arc<Ring>) -> Result<cpal::Stream, String>
where
    T: cpal::SizedSample + cpal::FromSample<f32>,
{
    let channels = config.channels as usize;
    let mut tmp: Vec<f32> = Vec::new();
    dev.build_output_stream::<T, _, _>(
        config,
        move |out: &mut [T], _| {
            tmp.resize(out.len(), 0.0);
            ring.fill(&mut tmp, channels);
            for (o, s) in out.iter_mut().zip(&tmp) {
                *o = T::from_sample(*s);
            }
        },
        |e| crate::diag::warning(&format!("sound output: {e}")),
        None,
    )
    .map_err(|e| e.to_string())
}


/// Sound through HarmonyOS's own audio renderer (OHAudio): the same ring of
/// stereo samples, played at the device's mix rate.
#[cfg(target_env = "ohos")]
mod ohos_audio {
    use std::ffi::c_void;
    use std::sync::Arc;

    use super::Ring;

    type Result = i32;
    const OK: Result = 0;
    const SAMPLE_S16LE: i32 = 1;
    const ENCODING_RAW: i32 = 0;
    const USAGE_MOVIE: i32 = 10;
    const LATENCY_NORMAL: i32 = 0;

    #[repr(C)]
    pub struct Builder(*mut c_void);
    pub struct Renderer {
        pub ptr: *mut c_void,
        /// Kept alive for the callback, which points at it.
        _ring: Arc<Ring>,
    }

    #[link(name = "ohaudio")]
    unsafe extern "C" {
        fn OH_AudioStreamBuilder_Create(builder: *mut *mut c_void, kind: i32) -> Result;
        fn OH_AudioStreamBuilder_Destroy(builder: *mut c_void) -> Result;
        fn OH_AudioStreamBuilder_SetSamplingRate(builder: *mut c_void, rate: i32) -> Result;
        fn OH_AudioStreamBuilder_SetChannelCount(builder: *mut c_void, channels: i32) -> Result;
        fn OH_AudioStreamBuilder_SetSampleFormat(builder: *mut c_void, format: i32) -> Result;
        fn OH_AudioStreamBuilder_SetEncodingType(builder: *mut c_void, encoding: i32) -> Result;
        fn OH_AudioStreamBuilder_SetRendererInfo(builder: *mut c_void, usage: i32) -> Result;
        fn OH_AudioStreamBuilder_SetLatencyMode(builder: *mut c_void, mode: i32) -> Result;
        fn OH_AudioStreamBuilder_SetRendererWriteDataCallback(
            builder: *mut c_void,
            callback: Option<unsafe extern "C" fn(renderer: *mut c_void, user_data: *mut c_void, audio_data: *mut c_void, audio_data_size: i32) -> i32>,
            user_data: *mut c_void,
        ) -> Result;
        fn OH_AudioStreamBuilder_GenerateRenderer(builder: *mut c_void, renderer: *mut *mut c_void) -> Result;
        fn OH_AudioRenderer_Start(renderer: *mut c_void) -> Result;
        fn OH_AudioRenderer_Stop(renderer: *mut c_void) -> Result;
        fn OH_AudioRenderer_Release(renderer: *mut c_void) -> Result;
    }

    /// The device's mix rate: what the renderer is asked for and what the
    /// decoder resamples to.
    pub const RATE: u32 = 48_000;

    impl Drop for Renderer {
        fn drop(&mut self) {
            // SAFETY: the renderer came from the builder and is released once.
            unsafe {
                let _ = OH_AudioRenderer_Stop(self.ptr);
                let _ = OH_AudioRenderer_Release(self.ptr);
            }
        }
    }

    /// The renderer's callback: the ring goes to the device, silence when it
    /// runs short or the player is paused.
    unsafe extern "C" fn write_data(_renderer: *mut c_void, user_data: *mut c_void, audio_data: *mut c_void, audio_data_size: i32) -> i32 {
        let ring = unsafe { &*(user_data as *const Ring) };
        let samples = (audio_data_size.max(0) as usize) / std::mem::size_of::<i16>();
        let out = unsafe { std::slice::from_raw_parts_mut(audio_data as *mut i16, samples) };
        let mut tmp: Vec<f32> = vec![0.0; samples];
        ring.fill(&mut tmp, 2);
        for (o, s) in out.iter_mut().zip(&tmp) {
            *o = (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
        }
        0
    }

    /// Opens the system's renderer, taking its sound from the ring.
    pub fn open(ring: Arc<Ring>) -> std::result::Result<Renderer, String> {
        // The callback runs until the renderer is released; the ring is kept
        // alive by the returned handle for exactly as long.
        let user_data = Arc::as_ptr(&ring) as *mut c_void;
        // SAFETY: every handle is checked before it is used, and the builder is
        // destroyed on every path.
        unsafe {
            let mut builder: *mut c_void = std::ptr::null_mut();
            let ret = OH_AudioStreamBuilder_Create(&mut builder, 1 /* OH_AUDIO_STREAM_TYPE_RENDER */);
            if ret != OK || builder.is_null() {
                return Err(format!("OH_AudioStreamBuilder_Create failed ({ret})"));
            }
            let steps = [
                OH_AudioStreamBuilder_SetSamplingRate(builder, RATE as i32),
                OH_AudioStreamBuilder_SetChannelCount(builder, 2),
                OH_AudioStreamBuilder_SetSampleFormat(builder, SAMPLE_S16LE),
                OH_AudioStreamBuilder_SetEncodingType(builder, ENCODING_RAW),
                OH_AudioStreamBuilder_SetRendererInfo(builder, USAGE_MOVIE),
                OH_AudioStreamBuilder_SetLatencyMode(builder, LATENCY_NORMAL),
                OH_AudioStreamBuilder_SetRendererWriteDataCallback(builder, Some(write_data), user_data),
            ];
            for (i, ret) in steps.iter().enumerate() {
                if *ret != OK {
                    OH_AudioStreamBuilder_Destroy(builder);
                    return Err(format!("the audio renderer was refused at step {i} ({ret})"));
                }
            }
            let mut renderer: *mut c_void = std::ptr::null_mut();
            let ret = OH_AudioStreamBuilder_GenerateRenderer(builder, &mut renderer);
            OH_AudioStreamBuilder_Destroy(builder);
            if ret != OK || renderer.is_null() {
                return Err(format!("OH_AudioStreamBuilder_GenerateRenderer failed ({ret})"));
            }
            let ret = OH_AudioRenderer_Start(renderer);
            if ret != OK {
                OH_AudioRenderer_Release(renderer);
                return Err(format!("OH_AudioRenderer_Start failed ({ret})"));
            }
            Ok(Renderer { ptr: renderer, _ring: ring })
        }
    }
}

/// Opens the system's audio renderer, taking its sound from the ring.
#[cfg(target_env = "ohos")]
pub fn open(ring: Arc<Ring>) -> std::result::Result<Output, String> {
    let renderer = ohos_audio::open(ring)?;
    Ok(Output { renderer, rate: ohos_audio::RATE })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_fills_channels_at_volume() {
        let r = Ring::new(0.5);
        r.push(&[1.0, -1.0, 0.5, 0.5]);
        let mut out = [9.0; 6];
        r.fill(&mut out, 3);
        assert_eq!(out, [0.5, -0.5, 0.0, 0.25, 0.25, 0.0]);
        r.push(&[1.0, 0.0]);
        let mut mono = [9.0; 2];
        r.fill(&mut mono, 1);
        assert_eq!(mono, [0.25, 0.0]);
        r.push(&[1.0, 1.0]);
        r.paused.store(true, Ordering::Relaxed);
        r.fill(&mut mono, 1);
        assert_eq!(mono, [0.0, 0.0]);
        assert_eq!(r.frames(), 1);
    }
}