//! wgpu drawing into the XComponent's native window, through its GLES back end.
//!
//! Upstream wgpu has no Vulkan surface for HarmonyOS, but its GLES back end
//! recognises `OhosNdkWindowHandle` and builds the EGL surface from the same
//! native window the glow path hands to EGL. The two back ends are exclusive:
//! the runner picks one when the surface appears, and falls back to glow when
//! this one cannot start.

use std::ffi::c_void;
use std::ptr::NonNull;
use std::task::{Context, Poll, Wake, Waker};

use egui::epaint::textures::TexturesDelta;

/// The label wgpu reports for this device.
const LABEL: &str = "apexdesk";

/// The wgpu device, its surface and egui's renderer.
pub struct WgpuBackend {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    renderer: egui_wgpu::Renderer,
    /// The largest one side of a texture may be here, taken once from the
    /// device's limits: an egui frame asks for it every time, and `Limits` is
    /// a large struct to hand back each time.
    max_texture_side: usize,
    /// Kept alive for the surface's lifetime: fields drop in declaration order,
    /// so these come last and the surface is released first.
    _adapter: wgpu::Adapter,
    _instance: wgpu::Instance,
}

impl WgpuBackend {
    /// The largest one side of a texture may be on this device.
    pub fn max_texture_side(&self) -> usize {
        self.max_texture_side
    }

    /// Creates the GLES device and its surface on `native_window`, the pointer
    /// the ability layer carries inside `RawWindow`.
    pub fn new(
        native_window: *mut c_void,
        size: (u32, u32),
        high_performance: bool,
        dithering: bool,
    ) -> Result<Self, String> {
        let Some(native_window) = NonNull::new(native_window) else {
            return Err("the XComponent has no native window".to_owned());
        };
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        // The XComponent surface is EGL's; Vulkan has no OHOS surface upstream.
        descriptor.backends = wgpu::Backends::GL;
        let instance = wgpu::Instance::new(descriptor);

        // SAFETY: the native window belongs to the ability's surface and lives
        // until the process ends; the surface is dropped when the XComponent's
        // surface is destroyed.
        let surface: wgpu::Surface<'static> = unsafe {
            instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
                raw_display_handle: Some(raw_window_handle::RawDisplayHandle::Ohos(
                    raw_window_handle::OhosDisplayHandle::new(),
                )),
                raw_window_handle: raw_window_handle::RawWindowHandle::OhosNdk(
                    raw_window_handle::OhosNdkWindowHandle::new(native_window),
                ),
            })
        }
        .map_err(|e| format!("the XComponent surface could not be created: {e}"))?;

        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: if high_performance {
                wgpu::PowerPreference::HighPerformance
            } else {
                wgpu::PowerPreference::LowPower
            },
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
            ..Default::default()
        }))
        .map_err(|e| format!("no wgpu adapter for the GLES surface: {e}"))?;

        // The surface is the whole window (3120x1880 here), which the WebGL2
        // downlevel limits cap at 2048: ask for what this adapter reports.
        let limits = adapter.limits();
        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some(LABEL),
            required_features: wgpu::Features::empty(),
            required_limits: limits,
            ..Default::default()
        }))
        .map_err(|e| format!("the wgpu device could not be created: {e}"))?;
        // A validation error must not take the whole program down: the glow
        // path stays available as a fallback.
        device.on_uncaptured_error(std::sync::Arc::new(|error| {
            log::error!("[apex-ohos] wgpu: {error}");
        }));

        let caps = surface.get_capabilities(&adapter);
        let Some(format) = caps
            .formats
            .iter()
            .copied()
            .find(|f| f.is_srgb())
            .or_else(|| caps.formats.first().copied())
        else {
            return Err("the GLES surface reports no texture format".to_owned());
        };
        let mut config = surface
            .get_default_config(&adapter, size.0.max(1), size.1.max(1))
            .ok_or_else(|| "the GLES surface is not supported by this adapter".to_owned())?;
        config.format = format;
        config.usage = wgpu::TextureUsages::RENDER_ATTACHMENT;
        config.present_mode = wgpu::PresentMode::Fifo;
        config.alpha_mode = caps.alpha_modes.first().copied().unwrap_or_default();
        config.desired_maximum_frame_latency = 2;
        surface.configure(&device, &config);

        let renderer = egui_wgpu::Renderer::new(
            &device,
            format,
            egui_wgpu::RendererOptions {
                msaa_samples: 1,
                depth_stencil_format: None,
                dithering,
                ..Default::default()
            },
        );
        let info = adapter.get_info();
        log::info!(
            "[apex-ohos] wgpu ready: {} / {:?} in {:?} ({:?}, {}x{})",
            info.name,
            info.device_type,
            info.backend,
            format,
            config.width,
            config.height
        );
        let max_texture_side = device.limits().max_texture_dimension_2d as usize;
        Ok(Self {
            surface,
            device,
            queue,
            config,
            renderer,
            max_texture_side,
            _adapter: adapter,
            _instance: instance,
        })
    }

    /// Reconfigures the surface after a resize, in pixels.
    pub fn resize(&mut self, size: (u32, u32)) {
        let (width, height) = (size.0.max(1), size.1.max(1));
        if (width, height) == (self.config.width, self.config.height) {
            return;
        }
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.device, &self.config);
        log::info!("[apex-ohos] wgpu surface resized to {width}x{height}");
    }

    /// Draws one frame and presents it.
    pub fn paint(
        &mut self,
        size: (u32, u32),
        pixels_per_point: f32,
        clear: [f32; 4],
        jobs: &[egui::ClippedPrimitive],
        delta: &mut TexturesDelta,
    ) {
        self.resize(size);
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame)
            | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
            other => {
                log::warn!("[apex-ohos] the wgpu surface gave no frame: {other:?}");
                self.surface.configure(&self.device, &self.config);
                // epaint asserts when a delta is dropped without being applied.
                delta.clear();
                return;
            }
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some(LABEL) });
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [size.0.max(1), size.1.max(1)],
            pixels_per_point,
        };
        for (id, images) in delta.set.drain() {
            for image in images {
                self.renderer
                    .update_texture(&self.device, &self.queue, id, &image);
            }
        }
        for id in delta.free.drain() {
            self.renderer.free_texture(&id);
        }
        self.renderer
            .update_buffers(&self.device, &self.queue, &mut encoder, jobs, &screen);
        {
            let mut pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some(LABEL),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color {
                                r: clear[0] as f64,
                                g: clear[1] as f64,
                                b: clear[2] as f64,
                                a: clear[3] as f64,
                            }),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                })
                .forget_lifetime();
            self.renderer.render(&mut pass, jobs, &screen);
        }
        self.queue.submit([encoder.finish()]);
        self.queue.present(frame);
        delta.clear();
    }
}

/// Drives a future to completion on the calling thread: the surface, device and
/// surface-texture futures of the GLES back end complete without an executor.
fn block_on<F: std::future::Future>(future: F) -> F::Output {
    struct Unpark(std::thread::Thread);
    impl Wake for Unpark {
        fn wake(self: std::sync::Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = Waker::from(std::sync::Arc::new(Unpark(std::thread::current())));
    let mut cx = Context::from_waker(&waker);
    let mut future = std::pin::pin!(future);
    loop {
        match future.as_mut().poll(&mut cx) {
            Poll::Ready(value) => return value,
            Poll::Pending => std::thread::park(),
        }
    }
}
