use std::fmt;
use std::sync::Arc;

use winit::event_loop::OwnedDisplayHandle;
use winit::window::Window;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameColor {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl FrameColor {
    pub const fn opaque(r: f32, g: f32, b: f32) -> Self {
        Self { r, g, b, a: 1.0 }
    }

    pub fn is_valid(&self) -> bool {
        [self.r, self.g, self.b, self.a]
            .into_iter()
            .all(|channel| channel.is_finite() && (0.0..=1.0).contains(&channel))
    }

    pub fn to_wgpu(self) -> wgpu::Color {
        wgpu::Color {
            r: f64::from(self.r),
            g: f64::from(self.g),
            b: f64::from(self.b),
            a: f64::from(self.a),
        }
    }
}

pub const CLEAR_COLOR: FrameColor = FrameColor::opaque(0.08, 0.09, 0.12);

pub fn surface_size(width: u32, height: u32) -> Option<(u32, u32)> {
    if width == 0 || height == 0 {
        None
    } else {
        Some((width, height))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RenderError {
    SurfaceCreation(String),
    AdapterNotFound,
    DeviceCreation(String),
    SurfaceUnsupported,
    SurfaceLost,
    OutOfMemory,
}

impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SurfaceCreation(details) => write!(
                f,
                "Не удалось создать графическую поверхность окна: {details}"
            ),
            Self::AdapterNotFound => write!(
                f,
                "Не найдено совместимое графическое устройство (GPU).\n\
                 Проверьте, что на компьютере установлена видеокарта с поддержкой DirectX 12 или Vulkan, \
                 и обновите драйверы графического адаптера."
            ),
            Self::DeviceCreation(details) => write!(
                f,
                "Не удалось инициализировать графическое устройство (GPU): {details}\n\
                 Попробуйте обновить драйверы видеокарты или перезапустить приложение."
            ),
            Self::SurfaceUnsupported => write!(
                f,
                "Графический адаптер не поддерживает вывод изображения в это окно. \
                 Обновите драйверы видеокарты."
            ),
            Self::SurfaceLost => write!(
                f,
                "Графическая поверхность окна была потеряна (возможно, из-за сбоя или переключения видеокарты). \
                 Перезапустите приложение."
            ),
            Self::OutOfMemory => write!(
                f,
                "Недостаточно видеопамяти для продолжения работы. Закройте другие графические приложения и повторите запуск."
            ),
        }
    }
}

impl std::error::Error for RenderError {}

pub struct Renderer {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    clear_color: FrameColor,
    is_minimized: bool,
}

impl Renderer {
    pub async fn new(
        window: Arc<Window>,
        display_handle: OwnedDisplayHandle,
    ) -> Result<Self, RenderError> {
        let size = window.inner_size();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_with_display_handle(
            Box::new(display_handle),
        ));

        let surface = instance
            .create_surface(window)
            .map_err(|error| RenderError::SurfaceCreation(error.to_string()))?;

        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
                ..Default::default()
            })
            .await
            .map_err(|_| RenderError::AdapterNotFound)?;

        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("mamay-fpv-device"),
                ..Default::default()
            })
            .await
            .map_err(|error| RenderError::DeviceCreation(error.to_string()))?;

        device.on_uncaptured_error(Arc::new(|error| {
            eprintln!("Ошибка графического устройства: {error}");
        }));

        let (config, is_minimized) = match surface_size(size.width, size.height) {
            Some((width, height)) => {
                let config = make_surface_config(&surface, &adapter, width, height)?;
                surface.configure(&device, &config);
                (config, false)
            }
            None => (make_surface_config(&surface, &adapter, 1, 1)?, true),
        };

        Ok(Self {
            surface,
            device,
            queue,
            config,
            clear_color: CLEAR_COLOR,
            is_minimized,
        })
    }

    pub fn resize(&mut self, width: u32, height: u32) -> Result<(), RenderError> {
        match surface_size(width, height) {
            Some((width, height)) => {
                self.config.width = width;
                self.config.height = height;
                self.surface.configure(&self.device, &self.config);
                self.is_minimized = false;
            }
            None => {
                self.is_minimized = true;
            }
        }
        Ok(())
    }

    pub fn is_minimized(&self) -> bool {
        self.is_minimized
    }

    pub fn render(&mut self) -> Result<(), RenderError> {
        if self.is_minimized {
            return Ok(());
        }

        let surface_texture = match self.acquire_frame()? {
            Some(texture) => texture,
            None => return Ok(()),
        };

        let view = surface_texture
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("frame-encoder"),
            });

        {
            let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("clear-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(self.clear_color.to_wgpu()),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        }

        self.queue.submit(std::iter::once(encoder.finish()));
        self.queue.present(surface_texture);
        Ok(())
    }

    fn acquire_frame(&mut self) -> Result<Option<wgpu::SurfaceTexture>, RenderError> {
        use wgpu::CurrentSurfaceTexture as Current;

        match self.surface.get_current_texture() {
            Current::Success(texture) | Current::Suboptimal(texture) => Ok(Some(texture)),
            Current::Timeout | Current::Occluded => Ok(None),
            Current::Outdated | Current::Lost => {
                self.surface.configure(&self.device, &self.config);
                match self.surface.get_current_texture() {
                    Current::Success(texture) | Current::Suboptimal(texture) => Ok(Some(texture)),
                    Current::Timeout | Current::Occluded => Ok(None),
                    Current::Outdated | Current::Lost => Err(RenderError::SurfaceLost),
                    Current::Validation => Err(RenderError::SurfaceLost),
                }
            }
            Current::Validation => Err(RenderError::SurfaceLost),
        }
    }
}

fn make_surface_config(
    surface: &wgpu::Surface<'_>,
    adapter: &wgpu::Adapter,
    width: u32,
    height: u32,
) -> Result<wgpu::SurfaceConfiguration, RenderError> {
    let mut config = surface
        .get_default_config(adapter, width, height)
        .ok_or(RenderError::SurfaceUnsupported)?;
    config.present_mode = wgpu::PresentMode::AutoVsync;
    Ok(config)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surface_size_rejects_zero_dimensions_when_minimized() {
        assert_eq!(surface_size(0, 0), None);
        assert_eq!(surface_size(0, 720), None);
        assert_eq!(surface_size(1280, 0), None);
    }

    #[test]
    fn surface_size_accepts_regular_and_minimal_nonzero_dimensions() {
        assert_eq!(surface_size(1280, 720), Some((1280, 720)));
        assert_eq!(surface_size(3840, 2160), Some((3840, 2160)));
        assert_eq!(surface_size(1, 1), Some((1, 1)));
    }

    #[test]
    fn clear_color_is_valid_and_opaque() {
        assert!(CLEAR_COLOR.is_valid());
        assert_eq!(CLEAR_COLOR.a, 1.0);
    }

    #[test]
    fn frame_color_rejects_invalid_channels() {
        assert!(!FrameColor::opaque(-0.1, 0.5, 0.5).is_valid());
        assert!(!FrameColor::opaque(0.5, 1.1, 0.5).is_valid());
        assert!(!FrameColor::opaque(0.5, 0.5, f32::NAN).is_valid());
        assert!(!FrameColor::opaque(0.5, 0.5, f32::INFINITY).is_valid());
    }

    #[test]
    fn frame_color_converts_to_wgpu_color() {
        let color = FrameColor::opaque(0.25, 0.5, 0.75).to_wgpu();
        assert!((color.r - 0.25).abs() < f64::EPSILON);
        assert!((color.g - 0.5).abs() < f64::EPSILON);
        assert!((color.b - 0.75).abs() < f64::EPSILON);
        assert!((color.a - 1.0).abs() < f64::EPSILON);
    }

    #[test]
    fn render_errors_produce_readable_messages() {
        let errors = [
            RenderError::SurfaceCreation("test".to_owned()),
            RenderError::AdapterNotFound,
            RenderError::DeviceCreation("test".to_owned()),
            RenderError::SurfaceUnsupported,
            RenderError::SurfaceLost,
            RenderError::OutOfMemory,
        ];

        for error in errors {
            let message = error.to_string();
            assert!(
                message.chars().count() > 20,
                "слишком короткое сообщение: {message}"
            );
            assert!(
                message.contains("графич") || message.contains("видео") || message.contains("GPU")
            );
        }

        assert!(
            RenderError::AdapterNotFound
                .to_string()
                .contains("драйверы")
        );
    }
}
