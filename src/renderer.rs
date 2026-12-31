use std::fmt;
use std::sync::Arc;

use glam::Vec3;
use winit::event_loop::OwnedDisplayHandle;
use winit::window::Window;

use crate::camera::{Camera, FrameUniforms, LIGHT_DIRECTION};
use crate::mesh::{
    LineVertex, RasterVertex, RASTER_INDICES, Vertex, axes_lines, marker_lines, raster_quad_vertices,
};
use crate::raster::DecodedImage;
use crate::scene::{MAX_GRID_VERTICES, SURFACE_Z, SceneDocument, raster_swap_pair};

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// Число сэмплов мультисэмпльного сглаживания поверхности и линий:
/// убирает «зубчатость» и мерцание тонких линий сетки на краях пикселей.
pub const MSAA_SAMPLES: u32 = 4;

const SHADER_SOURCE: &str = include_str!("shaders/surface.wgsl");
const LINES_SHADER_SOURCE: &str = include_str!("shaders/lines.wgsl");
const RASTER_SHADER_SOURCE: &str = include_str!("shaders/raster.wgsl");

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

const QUAD_INDICES_U32: [u32; 6] = [0, 1, 2, 0, 2, 3];

/// Шаг прохода наложения для пары «заливка поверхности / слой растров».
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfacePassStep {
    Fill,
    Rasters,
}

/// Порядок отрисовки заливки и растров: каркас и линии рисуются после обоих.
pub fn surface_pass_steps(above_rasters: bool) -> [SurfacePassStep; 2] {
    if above_rasters {
        [SurfacePassStep::Rasters, SurfacePassStep::Fill]
    } else {
        [SurfacePassStep::Fill, SurfacePassStep::Rasters]
    }
}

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

/// GPU-ресурсы одного растрового слоя: текстура с привязкой и квад
/// с мировыми координатами границ. Создаются вместе со слоем документа
/// и уничтожаются вместе с ним.
struct GpuRaster {
    bind_group: wgpu::BindGroup,
    vertex_buffer: wgpu::Buffer,
    visible: bool,
}

pub struct Renderer {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    clear_color: FrameColor,
    is_minimized: bool,
    camera: Camera,
    surface_vertex_buffer: wgpu::Buffer,
    surface_vertex_buffer_capacity: usize,
    surface_index_buffer: wgpu::Buffer,
    surface_index_buffer_capacity: usize,
    surface_index_count: u32,
    surface_visible: bool,
    surface_above_rasters: bool,
    surface_opacity: f32,
    wireframe_visible: bool,
    wireframe_buffer: wgpu::Buffer,
    wireframe_vertex_count: u32,
    wireframe_buffer_capacity: usize,
    grid_visible: bool,
    rasters_visible: bool,
    line_vertex_buffer: wgpu::Buffer,
    line_vertex_count: u32,
    marker_buffer: wgpu::Buffer,
    marker_vertex_count: u32,
    selection_buffer: wgpu::Buffer,
    selection_vertex_count: u32,
    baseline_buffer: wgpu::Buffer,
    baseline_vertex_count: u32,
    baseline_buffer_capacity: usize,
    structural_buffer: wgpu::Buffer,
    structural_vertex_count: u32,
    structural_buffer_capacity: usize,
    uniform_buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    raster_bind_group_layout: wgpu::BindGroupLayout,
    raster_sampler: wgpu::Sampler,
    raster_index_buffer: wgpu::Buffer,
    raster_pipeline: wgpu::RenderPipeline,
    rasters: Vec<GpuRaster>,
    pipeline: wgpu::RenderPipeline,
    line_pipeline: wgpu::RenderPipeline,
    msaa_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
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

        let msaa_view = make_msaa_view(&device, config.width, config.height, config.format);
        let depth_view = make_depth_view(&device, config.width, config.height, MSAA_SAMPLES);

        let scene = SceneDocument::new();
        let surface_vertices = scene.surface_vertices();
        let surface_vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("surface-vertex-buffer"),
            size: std::mem::size_of_val(&surface_vertices) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&surface_vertex_buffer, 0, bytemuck::cast_slice(&surface_vertices));

        let surface_index_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("surface-index-buffer"),
            size: std::mem::size_of_val(&QUAD_INDICES_U32) as u64,
            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(
            &surface_index_buffer,
            0,
            bytemuck::cast_slice(&QUAD_INDICES_U32),
        );

        let wireframe_buffer_capacity = 256;
        let wireframe_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("terrain-wireframe-buffer"),
            size: (std::mem::size_of::<LineVertex>() * wireframe_buffer_capacity) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("frame-uniform-buffer"),
            size: std::mem::size_of::<FrameUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("frame-bind-group-layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("frame-bind-group"),
            layout: &bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });

        let pipeline = create_pipeline(&device, &config, &bind_group_layout);

        // Буфер статических линий выделяется с запасом под самую плотную
        // сетку (шаг 1 м на всю сцену) плюс цветные оси; фактически сетка
        // ограничена окном видимости вокруг камеры и занимает намного меньше.
        // Содержимое обновляется через `set_lines` при смене масштаба или окна.
        let line_capacity = MAX_GRID_VERTICES + axes_lines(0.0).len();
        let line_vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("grid-axes-vertex-buffer"),
            size: (std::mem::size_of::<LineVertex>() * line_capacity) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let marker_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("hit-marker-vertex-buffer"),
            size: (std::mem::size_of::<LineVertex>() * marker_lines(glam::Vec3::ZERO).len()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let line_pipeline = create_line_pipeline(&device, &config, &bind_group_layout);

        // Растровые слои: текстура + сэмплер в group(1), рамка выбранного
        // слоя рисуется тем же пайплайном линий, что и сетка (небольшой
        // буфер на одну замкнутую рамку).
        let raster_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("raster-bind-group-layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                ],
            });

        let raster_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("raster-sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let raster_pipeline = create_raster_pipeline(
            &device,
            &config,
            &bind_group_layout,
            &raster_bind_group_layout,
        );

        let raster_index_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("raster-index-buffer"),
            size: std::mem::size_of_val(&RASTER_INDICES) as u64,
            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&raster_index_buffer, 0, bytemuck::cast_slice(&RASTER_INDICES));

        let selection_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("selection-outline-buffer"),
            size: (std::mem::size_of::<LineVertex>() * selection_outline_capacity()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let baseline_buffer_capacity = 256;
        let baseline_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("baseline-overlay-buffer"),
            size: (std::mem::size_of::<LineVertex>() * baseline_buffer_capacity) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let structural_buffer_capacity = 256;
        let structural_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("structural-lines-buffer"),
            size: (std::mem::size_of::<LineVertex>() * structural_buffer_capacity) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let aspect = config.width.max(1) as f32 / config.height.max(1) as f32;
        Ok(Self {
            surface,
            device,
            queue,
            config,
            clear_color: CLEAR_COLOR,
            is_minimized,
            camera: Camera::framing(Vec3::ZERO, scene.bounding_radius(), aspect),
            surface_vertex_buffer,
            surface_vertex_buffer_capacity: surface_vertices.len(),
            surface_index_buffer,
            surface_index_buffer_capacity: QUAD_INDICES_U32.len(),
            surface_index_count: QUAD_INDICES_U32.len() as u32,
            surface_visible: scene.show_surface,
            surface_above_rasters: scene.surface_above_rasters,
            surface_opacity: scene.surface_opacity,
            wireframe_visible: scene.show_wireframe,
            wireframe_buffer,
            wireframe_vertex_count: 0,
            wireframe_buffer_capacity,
            grid_visible: scene.show_grid,
            rasters_visible: scene.show_rasters,
            line_vertex_buffer,
            line_vertex_count: 0,
            marker_buffer,
            marker_vertex_count: 0,
            selection_buffer,
            selection_vertex_count: 0,
            baseline_buffer,
            baseline_vertex_count: 0,
            baseline_buffer_capacity,
            structural_buffer,
            structural_vertex_count: 0,
            structural_buffer_capacity,
            uniform_buffer,
            bind_group,
            raster_bind_group_layout,
            raster_sampler,
            raster_index_buffer,
            raster_pipeline,
            rasters: Vec::new(),
            pipeline,
            line_pipeline,
            msaa_view,
            depth_view,
        })
    }

    pub fn resize(&mut self, width: u32, height: u32) -> Result<(), RenderError> {
        match surface_size(width, height) {
            Some((width, height)) => {
                self.config.width = width;
                self.config.height = height;
                self.surface.configure(&self.device, &self.config);
                self.msaa_view =
                    make_msaa_view(&self.device, width, height, self.config.format);
                self.depth_view = make_depth_view(&self.device, width, height, MSAA_SAMPLES);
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

    pub fn camera(&self) -> &Camera {
        &self.camera
    }

    pub fn camera_mut(&mut self) -> &mut Camera {
        &mut self.camera
    }

    /// Размер вьюпорта в пикселях; `(0, 0)`, когда окно свёрнуто.
    pub fn viewport_size(&self) -> (u32, u32) {
        if self.is_minimized {
            (0, 0)
        } else {
            (self.config.width, self.config.height)
        }
    }

    /// Включает/выключает отрисовку поверхности без удаления её ресурсов.
    pub fn set_surface_visible(&mut self, visible: bool) {
        self.surface_visible = visible;
    }

    /// Задаёт флаги и параметры отображения поверхности из движка (без GPU-операций).
    pub fn set_surface_display(
        &mut self,
        show_surface: bool,
        show_wireframe: bool,
        above_rasters: bool,
        opacity: f32,
    ) {
        self.surface_visible = show_surface;
        self.wireframe_visible = show_wireframe;
        self.surface_above_rasters = above_rasters;
        if opacity.is_finite() {
            self.surface_opacity = opacity.clamp(0.0, 1.0);
        }
    }

    /// Загружает в GPU геометрию заливки поверхности и рёбра каркаса. Вызывается
    /// только при смене построенной сетки (или переключении на прежний квадрат).
    /// Буферы пересоздаются лишь при превышении ёмкости, иначе обновляются через
    /// `queue.write_buffer` с `Uint32` индексами.
    pub fn set_terrain_geometry(
        &mut self,
        vertices: &[Vertex],
        indices: &[u32],
        wireframe: &[LineVertex],
    ) {
        if vertices.len() > self.surface_vertex_buffer_capacity {
            self.surface_vertex_buffer_capacity = vertices.len().max(4).next_power_of_two();
            self.surface_vertex_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("surface-vertex-buffer"),
                size: (std::mem::size_of::<Vertex>() * self.surface_vertex_buffer_capacity) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        if !vertices.is_empty() {
            self.queue
                .write_buffer(&self.surface_vertex_buffer, 0, bytemuck::cast_slice(vertices));
        }

        if indices.len() > self.surface_index_buffer_capacity {
            self.surface_index_buffer_capacity = indices.len().max(6).next_power_of_two();
            self.surface_index_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("surface-index-buffer"),
                size: (std::mem::size_of::<u32>() * self.surface_index_buffer_capacity) as u64,
                usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        if !indices.is_empty() {
            self.queue
                .write_buffer(&self.surface_index_buffer, 0, bytemuck::cast_slice(indices));
        }
        self.surface_index_count = indices.len() as u32;

        if wireframe.len() > self.wireframe_buffer_capacity {
            self.wireframe_buffer_capacity = wireframe.len().next_power_of_two();
            self.wireframe_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("terrain-wireframe-buffer"),
                size: (std::mem::size_of::<LineVertex>() * self.wireframe_buffer_capacity) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        if !wireframe.is_empty() {
            self.queue
                .write_buffer(&self.wireframe_buffer, 0, bytemuck::cast_slice(wireframe));
        }
        self.wireframe_vertex_count = wireframe.len() as u32;
    }

    /// Включает/выключает отрисовку сетки (линий) без перестроения буферов.
    pub fn set_grid_visible(&mut self, visible: bool) {
        self.grid_visible = visible;
    }

    /// Включает/выключает отрисовку всех растров сразу без удаления текстур.
    pub fn set_rasters_visible(&mut self, visible: bool) {
        self.rasters_visible = visible;
    }

    /// Включает/выключает отрисовку одного растрового слоя по индексу без
    /// удаления его GPU-ресурсов; `false`, если индекс вне списка.
    pub fn set_raster_visible(&mut self, index: usize, visible: bool) -> bool {
        let Some(raster) = self.rasters.get_mut(index) else {
            return false;
        };
        raster.visible = visible;
        true
    }

    /// Обновляет статические линии сцены (сетку и оси); вызывается при смене
    /// масштаба или сдвиге окна видимости. Буфер выделен с запасом под
    /// максимальную сетку (шаг 1 м на всю сцену) плюс оси.
    pub fn set_lines(&mut self, lines: &[LineVertex]) {
        self.queue
            .write_buffer(&self.line_vertex_buffer, 0, bytemuck::cast_slice(lines));
        self.line_vertex_count = lines.len() as u32;
    }

    /// Показывает маркер точки попадания луча указателя; `None` прячет его.
    pub fn set_marker(&mut self, position: Option<glam::Vec3>) {
        match position {
            Some(position) => {
                let vertices = marker_lines(position);
                self.queue
                    .write_buffer(&self.marker_buffer, 0, bytemuck::cast_slice(&vertices));
                self.marker_vertex_count = vertices.len() as u32;
            }
            None => self.marker_vertex_count = 0,
        }
    }

    /// Показывает рамку выбранного растрового слоя; `None` прячет её.
    pub fn set_selection(&mut self, lines: Option<[LineVertex; 8]>) {
        match lines {
            Some(lines) => {
                self.queue
                    .write_buffer(&self.selection_buffer, 0, bytemuck::cast_slice(&lines));
                self.selection_vertex_count = lines.len() as u32;
            }
            None => self.selection_vertex_count = 0,
        }
    }

    /// Загружает вершины базисных линий и их квадратиков; пустой срез скрывает
    /// оверлей. При превышении ёмкости буфер пересоздаётся под текущий объём.
    pub fn set_baseline_lines(&mut self, lines: &[LineVertex]) {
        if lines.len() > self.baseline_buffer_capacity {
            self.baseline_buffer_capacity = lines.len().next_power_of_two();
            self.baseline_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("baseline-overlay-buffer"),
                size: (std::mem::size_of::<LineVertex>() * self.baseline_buffer_capacity) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        if !lines.is_empty() {
            self.queue
                .write_buffer(&self.baseline_buffer, 0, bytemuck::cast_slice(lines));
        }
        self.baseline_vertex_count = lines.len() as u32;
    }

    /// Загружает вершины структурных линий, квадратиков и предпросмотра; пустой
    /// срез скрывает их. При превышении ёмкости буфер пересоздаётся.
    pub fn set_structural_lines(&mut self, lines: &[LineVertex]) {
        if lines.len() > self.structural_buffer_capacity {
            self.structural_buffer_capacity = lines.len().next_power_of_two();
            self.structural_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("structural-lines-buffer"),
                size: (std::mem::size_of::<LineVertex>() * self.structural_buffer_capacity) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        if !lines.is_empty() {
            self.queue
                .write_buffer(&self.structural_buffer, 0, bytemuck::cast_slice(lines));
        }
        self.structural_vertex_count = lines.len() as u32;
    }

    /// Предел размера текстуры GPU; изображения больше уменьшаются (см.
    /// `raster::fit_image`) до загрузки в `add_raster`.
    pub fn max_texture_dimension(&self) -> u32 {
        self.device.limits().max_texture_dimension_2d
    }

    /// Загружает изображение слоя в текстуру и добавляет GPU-ресурсы в конец
    /// списка; индекс совпадает с индексом слоя в документе сцены. Квад строится
    /// по четырём углам слоя (см. `RasterLayer::quad_corners`).
    pub fn add_raster(&mut self, image: &DecodedImage, corners: [Vec3; 4], opacity: f32, visible: bool) {
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("raster-texture"),
            size: wgpu::Extent3d {
                width: image.width,
                height: image.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            // sRGB: GPU сам переводит пиксели в линейное пространство.
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2),
        });
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &image.rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * image.width),
                rows_per_image: Some(image.height),
            },
            wgpu::Extent3d {
                width: image.width,
                height: image.height,
                depth_or_array_layers: 1,
            },
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("raster-bind-group"),
            layout: &self.raster_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.raster_sampler),
                },
            ],
        });

        let vertices = raster_quad_vertices(corners, SURFACE_Z, opacity);
        let vertex_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("raster-vertex-buffer"),
            size: std::mem::size_of_val(&vertices) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.queue.write_buffer(&vertex_buffer, 0, bytemuck::cast_slice(&vertices));

        self.rasters.push(GpuRaster {
            bind_group,
            vertex_buffer,
            visible,
        });
    }

    /// Удаляет все GPU-растровые слои (перед пересборкой из документа при
    /// отмене/повторе или загрузке сцены).
    pub fn clear_rasters(&mut self) {
        self.rasters.clear();
    }

    /// Удаляет GPU-ресурсы слоя по индексу документа; `None`, если индекса нет.
    pub fn remove_raster(&mut self, index: usize) -> bool {
        if index < self.rasters.len() {
            self.rasters.remove(index);
            true
        } else {
            false
        }
    }

    /// Переставляет GPU-растр `index` в том же порядке, что и слой документа
    /// (`up = true` — выше на сцене, рисуется позже): обмениваются местами
    /// готовые `GpuRaster` (текстуры, bind-группы и буферы) без перечтения
    /// файла и без пересоздания GPU-ресурсов. `false`, если перестановка
    /// невозможна.
    pub fn move_raster(&mut self, index: usize, up: bool) -> bool {
        let Some((a, b)) = raster_swap_pair(index, self.rasters.len(), up) else {
            return false;
        };
        self.rasters.swap(a, b);
        true
    }

    /// Число загруженных растровых слоев (совпадает с документом сцены).
    pub fn raster_count(&self) -> usize {
        self.rasters.len()
    }

    /// Обновляет вершинный буфер существующего GPU-растра по индексу документа:
    /// текстура, bind-группа и порядок отрисовки не меняются, файл не перечитывается.
    /// Возвращает `false`, если индекса нет среди GPU-слоёв.
    pub fn update_raster_geometry(
        &mut self,
        index: usize,
        corners: [Vec3; 4],
        opacity: f32,
    ) -> bool {
        let Some(raster) = self.rasters.get(index) else {
            return false;
        };
        let vertices = raster_quad_vertices(corners, SURFACE_Z, opacity);
        self.queue.write_buffer(&raster.vertex_buffer, 0, bytemuck::cast_slice(&vertices));
        true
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

        let aspect = self.config.width as f32 / self.config.height as f32;
        let mut uniforms = FrameUniforms::new(self.camera.mvp_matrix(aspect), LIGHT_DIRECTION);
        uniforms.surface_params.x = self.surface_opacity;
        self.queue
            .write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&uniforms));

        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scene-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    // Кадр рисуется в мультисэмпльную текстуру и разрешается
                    // (resolve) в текстуру поверхности окна.
                    view: &self.msaa_view,
                    depth_slice: None,
                    resolve_target: Some(&view),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(self.clear_color.to_wgpu()),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            // Все объекты на Z = 0, поэтому наложение задаётся порядком отрисовки,
            // а тест глубины у поверхности, растров и линий отключён: ряби нет.
            for step in surface_pass_steps(self.surface_above_rasters) {
                match step {
                    SurfacePassStep::Fill => self.draw_surface_fill(&mut pass),
                    SurfacePassStep::Rasters => self.draw_rasters(&mut pass),
                }
            }

            pass.set_pipeline(&self.line_pipeline);
            pass.set_bind_group(0, &self.bind_group, &[]);
            if self.grid_visible {
                pass.set_vertex_buffer(0, self.line_vertex_buffer.slice(..));
                pass.draw(0..self.line_vertex_count, 0..1);
            }
            // Каркас треугольной сетки — всегда поверх растров и заливки,
            // но ниже рамок выбора и структурных линий.
            if self.wireframe_visible && self.wireframe_vertex_count > 0 {
                pass.set_vertex_buffer(0, self.wireframe_buffer.slice(..));
                pass.draw(0..self.wireframe_vertex_count, 0..1);
            }
            if self.selection_vertex_count > 0 {
                pass.set_vertex_buffer(0, self.selection_buffer.slice(..));
                pass.draw(0..self.selection_vertex_count, 0..1);
            }
            if self.baseline_vertex_count > 0 {
                pass.set_vertex_buffer(0, self.baseline_buffer.slice(..));
                pass.draw(0..self.baseline_vertex_count, 0..1);
            }
            if self.structural_vertex_count > 0 {
                pass.set_vertex_buffer(0, self.structural_buffer.slice(..));
                pass.draw(0..self.structural_vertex_count, 0..1);
            }
            if self.marker_vertex_count > 0 {
                pass.set_vertex_buffer(0, self.marker_buffer.slice(..));
                pass.draw(0..self.marker_vertex_count, 0..1);
            }
        }

        self.queue.submit(std::iter::once(encoder.finish()));
        self.queue.present(surface_texture);
        Ok(())
    }

    fn draw_surface_fill(&self, pass: &mut wgpu::RenderPass<'_>) {
        if !self.surface_visible || self.surface_index_count == 0 {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.set_vertex_buffer(0, self.surface_vertex_buffer.slice(..));
        pass.set_index_buffer(self.surface_index_buffer.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..self.surface_index_count, 0, 0..1);
    }

    fn draw_rasters(&self, pass: &mut wgpu::RenderPass<'_>) {
        if !self.rasters_visible || self.rasters.is_empty() {
            return;
        }
        // Скрытые общей или индивидуальной галочкой растры пропускаются, но их
        // текстуры и буферы остаются в `self.rasters`.
        pass.set_pipeline(&self.raster_pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.set_index_buffer(self.raster_index_buffer.slice(..), wgpu::IndexFormat::Uint16);
        for raster in &self.rasters {
            if !raster.visible {
                continue;
            }
            pass.set_bind_group(1, &raster.bind_group, &[]);
            pass.set_vertex_buffer(0, raster.vertex_buffer.slice(..));
            pass.draw_indexed(0..RASTER_INDICES.len() as u32, 0, 0..1);
        }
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

fn make_msaa_view(
    device: &wgpu::Device,
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
) -> wgpu::TextureView {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("msaa-color-texture"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: MSAA_SAMPLES,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
        texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2),
    });
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

fn make_depth_view(device: &wgpu::Device, width: u32, height: u32, samples: u32) -> wgpu::TextureView {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("depth-texture"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: samples,
        dimension: wgpu::TextureDimension::D2,
        format: DEPTH_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
        texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2),
    });
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

fn create_pipeline(
    device: &wgpu::Device,
    config: &wgpu::SurfaceConfiguration,
    bind_group_layout: &wgpu::BindGroupLayout,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("surface-shader"),
        source: wgpu::ShaderSource::Wgsl(SHADER_SOURCE.into()),
    });

    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("surface-pipeline-layout"),
        bind_group_layouts: &[Some(bind_group_layout)],
        immediate_size: 0,
    });

    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("surface-pipeline"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<Vertex>() as wgpu::BufferAddress,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![
                    0 => Float32x3,
                    1 => Float32x3,
                ],
            })],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: config.format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            cull_mode: Some(wgpu::Face::Back),
            ..Default::default()
        },
        // Заливка рисуется по порядку слоёв без теста/записи глубины: на общей
        // высоте Z = 0 ряби нет, а прозрачная поверхность смешивается с тем,
        // что нарисовано раньше неё.
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::Always),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: MSAA_SAMPLES,
            ..Default::default()
        },
        multiview_mask: None,
        cache: None,
    })
}

/// Ёмкость буфера рамки выбора в вершинах: одна замкнутая рамка.
fn selection_outline_capacity() -> usize {
    8
}

fn create_raster_pipeline(
    device: &wgpu::Device,
    config: &wgpu::SurfaceConfiguration,
    frame_bind_group_layout: &wgpu::BindGroupLayout,
    raster_bind_group_layout: &wgpu::BindGroupLayout,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("raster-shader"),
        source: wgpu::ShaderSource::Wgsl(RASTER_SHADER_SOURCE.into()),
    });

    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("raster-pipeline-layout"),
        bind_group_layouts: &[Some(frame_bind_group_layout), Some(raster_bind_group_layout)],
        immediate_size: 0,
    });

    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("raster-pipeline"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<RasterVertex>() as wgpu::BufferAddress,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![
                    0 => Float32x3,
                    1 => Float32x2,
                    2 => Float32x4,
                ],
            })],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: config.format,
                // Прозрачность слоя: альфа вершин (непрозрачность слоя)
                // умножается на альфу текстуры.
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            cull_mode: Some(wgpu::Face::Back),
            ..Default::default()
        },
        // Глубина не пишется и не проверяется: растры лежат на Z = 0 вместе с
        // поверхностью и накладываются на неё и друг на друга по порядку
        // отрисовки, а линии (рисуются после) ложатся поверх растров.
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::Always),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: MSAA_SAMPLES,
            ..Default::default()
        },
        multiview_mask: None,
        cache: None,
    })
}

fn create_line_pipeline(
    device: &wgpu::Device,
    config: &wgpu::SurfaceConfiguration,
    bind_group_layout: &wgpu::BindGroupLayout,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("lines-shader"),
        source: wgpu::ShaderSource::Wgsl(LINES_SHADER_SOURCE.into()),
    });

    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("lines-pipeline-layout"),
        bind_group_layouts: &[Some(bind_group_layout)],
        immediate_size: 0,
    });

    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("lines-pipeline"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<LineVertex>() as wgpu::BufferAddress,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![
                    0 => Float32x3,
                    1 => Float32x4,
                ],
            })],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: config.format,
                // Прозрачность вершин смешивается с поверхностью:
                // дальние линии сетки бледнеют, а не обрываются.
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::LineList,
            // Отсечение граней для разомкнутых линий неприменимо.
            cull_mode: None,
            ..Default::default()
        },
        // Линии лежат на Z = 0 вместе с поверхностью и растрами: рисуются
        // последними с отключённым тестом глубины и рисуются поверх них.
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::Always),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: MSAA_SAMPLES,
            ..Default::default()
        },
        multiview_mask: None,
        cache: None,
    })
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
    fn surface_pass_order_respects_above_rasters_flag() {
        assert_eq!(
            surface_pass_steps(false),
            [SurfacePassStep::Fill, SurfacePassStep::Rasters]
        );
        assert_eq!(
            surface_pass_steps(true),
            [SurfacePassStep::Rasters, SurfacePassStep::Fill]
        );
    }

    #[test]
    fn raster_quad_vertices_lie_on_surface_plane_z0() {
        let corners = [
            Vec3::new(-10.0, -20.0, 0.0),
            Vec3::new(30.0, -20.0, 0.0),
            Vec3::new(30.0, 40.0, 0.0),
            Vec3::new(-10.0, 40.0, 0.0),
        ];
        for vertex in raster_quad_vertices(corners, SURFACE_Z, 1.0) {
            assert_eq!(vertex.position[2], 0.0);
        }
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
