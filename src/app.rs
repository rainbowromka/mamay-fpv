use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant};

use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{DeviceEvent, DeviceId, ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorIcon, Window, WindowAttributes, WindowId};

use crate::baseline::{
    self, BaselinePlacement, HIT_HALF_SIZE_PX, MIN_LINE_LENGTH_PX, PlacementPress,
};
use crate::baseline_transform::{
    BaselineDragSession, BaselinePoint, SquareHitCandidate, pick_square,
};
use crate::camera::{Camera, EditorCameraController, FOV_Y_RADIANS, MoveKey};
use crate::engine::{EngineCommand, EngineEvent, SceneWindowGeometry};
use crate::group_transform::{
    GROUP_SCALE_MARKER_COLOR, GROUP_SCALE_SQUARE_SIDE_PX, GroupMoveDrag, GroupScaleSession,
    parse_real_meters,
};
use crate::history::History;
use crate::mesh::{LineVertex, axes_lines, selection_outline};
use crate::panel::{
    BaselinePlacementDto, GroupScaleDto, PanelError, PanelReply, RasterEditModeDto, SceneSnapshot,
};
use crate::raster::{self, DecodedImage};
use crate::raster_edit::{DragStart, RasterEditKind, RasterEditState};
use crate::renderer::{RenderError, Renderer};
use crate::scene::{
    GRID_VIEW_CELLS, RasterLayer, Rect, SceneDocument, SURFACE_Z, raster_swap_pair,
};
use crate::scene_io;

pub const WINDOW_TITLE: &str = "Мамай FPV";
pub const INITIAL_WIDTH: u32 = 1280;
pub const INITIAL_HEIGHT: u32 = 720;

pub fn should_render(is_occluded: bool, is_minimized: bool) -> bool {
    !is_occluded && !is_minimized
}

/// Находит точку поверхности сцены под указателем: пересечение луча
/// с плоскостью XY, если оно лежит в границах сцены; `None`, если луч не
/// попадает в поверхность.
fn pointer_hit(
    camera: &Camera,
    scene: &SceneDocument,
    viewport: (u32, u32),
    cursor: (f32, f32),
) -> Option<glam::Vec3> {
    let (width, height) = viewport;
    if width == 0 || height == 0 {
        return None;
    }
    let aspect = width as f32 / height as f32;
    let ray = camera.screen_to_ray(aspect, width as f32, height as f32, cursor.0, cursor.1);
    let t = ray.horizontal_plane_intersection(SURFACE_Z)?;
    let point = ray.at(t);
    scene.contains_xy(point).then_some(point)
}

/// Расстояние от камеры до точки под указателем вдоль луча: пересечение
/// с плоскостью XY без проверки границ сцены (колесо и pan работают и за
/// краем карты); `None`, если луч не пересекает плоскость перед камерой.
fn pointer_focus_distance(
    camera: &Camera,
    viewport: (u32, u32),
    cursor: (f32, f32),
) -> Option<f32> {
    let (width, height) = viewport;
    if width == 0 || height == 0 {
        return None;
    }
    let aspect = width as f32 / height as f32;
    let ray = camera.screen_to_ray(aspect, width as f32, height as f32, cursor.0, cursor.1);
    ray.horizontal_plane_intersection(SURFACE_Z)
}

/// Точка пересечения луча курсора с плоскостью `SURFACE_Z` в координатах XY
/// без проверки границ карты: растр можно вытащить и за пределы сцены,
/// а клик мимо границ сцены всё равно проверяется попаданием в прямоугольник
/// целевого слоя.
fn pointer_ground_point(
    camera: &Camera,
    viewport: (u32, u32),
    cursor: (f32, f32),
) -> Option<glam::Vec2> {
    let (width, height) = viewport;
    if width == 0 || height == 0 {
        return None;
    }
    let aspect = width as f32 / height as f32;
    let ray = camera.screen_to_ray(aspect, width as f32, height as f32, cursor.0, cursor.1);
    ray.horizontal_plane_intersection(SURFACE_Z)
        .map(|t| ray.at(t).truncate())
}

/// Переводит длину в экранных пикселях в метры на плоскости `SURFACE_Z` вблизи
/// мировой точки `world`: отрезок экрана `px` по диагонали проецируется на
/// плоскость. Если точка за камерой — безопасный минимум 0.5 м.
fn screen_length_to_world(
    camera: &Camera,
    viewport: (u32, u32),
    world: glam::Vec2,
    px: f32,
) -> f32 {
    let (vw, vh) = (viewport.0.max(1) as f32, viewport.1.max(1) as f32);
    let aspect = vw / vh;
    let Some((sx, sy)) = camera.world_to_screen(aspect, vw, vh, world.extend(SURFACE_Z)) else {
        return 0.5;
    };
    let offset = px * std::f32::consts::FRAC_1_SQRT_2;
    let ray_a = camera.screen_to_ray(aspect, vw, vh, sx, sy);
    let ray_b = camera.screen_to_ray(aspect, vw, vh, sx + offset, sy + offset);
    let (Some(ta), Some(tb)) = (
        ray_a.horizontal_plane_intersection(SURFACE_Z),
        ray_b.horizontal_plane_intersection(SURFACE_Z),
    ) else {
        return 0.5;
    };
    let length = (ray_b.at(tb).truncate() - ray_a.at(ta).truncate()).length();
    if length.is_finite() && length > 0.0 {
        length
    } else {
        0.5
    }
}

/// Формирует текст диагностики для заголовка окна: позиция и направление
/// камеры, а также точка сцены под указателем (или «мимо»).
fn diagnostics_text(
    camera: &Camera,
    scene: &SceneDocument,
    viewport: (u32, u32),
    cursor: Option<(f32, f32)>,
) -> (String, Option<glam::Vec3>) {
    let position = camera.position;
    let direction = (camera.target - camera.position).normalize_or_zero();
    let mut text = format!(
        "{WINDOW_TITLE} | камера ({:.2}, {:.2}, {:.2}) | взгляд ({:.2}, {:.2}, {:.2})",
        position.x, position.y, position.z, direction.x, direction.y, direction.z
    );
    let hit = cursor.and_then(|cursor| pointer_hit(camera, scene, viewport, cursor));
    match hit {
        Some(point) => {
            text.push_str(&format!(
                " | указатель ({:.2}, {:.2}, {:.2})",
                point.x, point.y, point.z
            ));
        }
        None => text.push_str(" | указатель: мимо"),
    }
    (text, hit)
}

fn window_attributes(geometry: Option<SceneWindowGeometry>) -> WindowAttributes {
    let attributes = Window::default_attributes()
        .with_title(WINDOW_TITLE)
        .with_inner_size(LogicalSize::new(
            f64::from(INITIAL_WIDTH),
            f64::from(INITIAL_HEIGHT),
        ));
    match geometry {
        Some(SceneWindowGeometry {
            x,
            y,
            width,
            height,
        }) => attributes
            .with_position(PhysicalPosition::new(x, y))
            .with_inner_size(PhysicalSize::new(width, height)),
        None => attributes,
    }
}

/// Физический код клавиши переключения режима полупрозрачности (`T`, не зависит от раскладки).
fn is_opacity_toggle_key(code: KeyCode) -> bool {
    matches!(code, KeyCode::KeyT)
}

/// Сопоставляет физические клавиши клавишам перемещения камеры редактора.
fn move_key_for(code: KeyCode) -> Option<MoveKey> {
    match code {
        KeyCode::KeyW | KeyCode::ArrowUp => Some(MoveKey::Forward),
        KeyCode::KeyS | KeyCode::ArrowDown => Some(MoveKey::Back),
        KeyCode::KeyA | KeyCode::ArrowLeft => Some(MoveKey::Left),
        KeyCode::KeyD | KeyCode::ArrowRight => Some(MoveKey::Right),
        KeyCode::KeyQ => Some(MoveKey::Up),
        KeyCode::KeyE => Some(MoveKey::Down),
        _ => None,
    }
}

fn is_boost_key(code: KeyCode) -> bool {
    matches!(code, KeyCode::ShiftLeft | KeyCode::ShiftRight)
}

/// Дополнение заголовка окна со списком растровых слоёв: имена через
/// запятую, выбранный слой в квадратных скобках; пустой список — пустая строка.
fn layers_summary(scene: &SceneDocument, selected: Option<usize>) -> String {
    if scene.raster_layers.is_empty() {
        return String::new();
    }
    let names = scene
        .raster_layers
        .iter()
        .enumerate()
        .map(|(index, layer)| {
            let label = layer.list_label(index);
            if Some(index) == selected {
                format!("[{label}]")
            } else {
                label
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!(" | слои: {names}")
}

/// Дополнение заголовка окна с сообщением об ошибке импорта.
fn status_suffix(status: Option<&str>) -> String {
    status.map(|text| format!(" | ⚠ {text}")).unwrap_or_default()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AppError {
    EventLoop(String),
    WindowCreation(String),
    Render(RenderError),
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EventLoop(details) => {
                write!(f, "Не удалось запустить оконный цикл приложения: {details}")
            }
            Self::WindowCreation(details) => {
                write!(f, "Не удалось создать окно приложения: {details}")
            }
            Self::Render(error) => write!(f, "Ошибка графики: {error}"),
        }
    }
}

impl std::error::Error for AppError {}

impl From<RenderError> for AppError {
    fn from(error: RenderError) -> Self {
        Self::Render(error)
    }
}

/// Диагностический запуск только движка без панели Tauri (см. `README.md`):
/// цикл событий создаётся в вызывающем потоке, события состояния никуда не
/// отправляются. Обычный запуск приложения идёт через Tauri-панель и
/// `crate::engine::spawn_engine`.
pub fn run() -> Result<(), AppError> {
    let event_loop = EventLoop::with_user_event()
        .build()
        .map_err(|error| AppError::EventLoop(error.to_string()))?;
    run_event_loop(event_loop, None)
}

/// Запускает цикл движка на готовом цикле событий. `event_sink` получает
/// события состояния (`Ready`, `Started`, `SceneWindowClosed` и другие) для
/// панели; `None` — standalone-запуск без панели. Панельный запуск не
/// создаёт окно сцены: оно появляется по команде `EngineCommand::NewScene`
/// из отрисованной панели; standalone-запуск открывает сцену сразу.
pub fn run_event_loop(
    event_loop: EventLoop<EngineCommand>,
    event_sink: Option<&Arc<dyn Fn(EngineEvent) + Send + Sync>>,
) -> Result<(), AppError> {
    let mut app = match event_sink {
        Some(sink) => App::with_event_sink(Arc::clone(sink)),
        None => App::default(),
    };
    app.scene_requested = event_sink.is_none();

    event_loop
        .run_app(&mut app)
        .map_err(|error| AppError::EventLoop(error.to_string()))?;
    eprintln!("[engine] run_app вернул управление");

    match app.fatal_error {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

/// Приёмник событий состояния для панели; `None` в standalone-запуске.
pub type EventSink = Arc<dyn Fn(EngineEvent) + Send + Sync>;

#[derive(Default)]
pub struct App {
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    controller: Option<EditorCameraController>,
    scene: SceneDocument,
    /// Шаг сетки, загруженный в GPU-буфер; `None` — до первой синхронизации.
    grid_step: Option<f32>,
    /// Положение камеры в XY на момент последней постройки сетки:
    /// окно видимости и затухание зависят от дистанции до камеры.
    grid_anchor: Option<glam::Vec2>,
    /// Выбранный растровый слой (индекс в `scene.raster_layers`).
    selected_layer: Option<usize>,
    /// Последнее состояние рамки выбора, загруженное в GPU: индекс, границы
    /// и угол поворота слоя; пересчитывается, только когда они изменились.
    selection_state: Option<(usize, Rect, f32)>,
    /// Активный режим редактирования растра мышью (хранится только в движке).
    raster_edit: Option<RasterEditState>,
    /// Активная постановка базисной линии (хранится только в движке).
    baseline_placement: Option<BaselinePlacement>,
    /// Активное перетаскивание квадратика базисной линии в общем режиме привязки
    /// (хранится только в движке; существует только пока зажата кнопка мыши).
    baseline_drag: Option<BaselineDragSession>,
    /// Активный жест группового сдвига всех растров разом (хранится только в
    /// движке и существует, пока зажата ЛКМ в режиме `group_move_enabled`).
    group_move_drag: Option<GroupMoveDrag>,
    /// Сессия группового масштабирования по двум опорным точкам и вводу метров
    /// (не меняет документ до команды «Применить»).
    group_scale: Option<GroupScaleSession>,
    /// Вершины общего линейного оверлея (базисные линии и маркеры группового
    /// масштаба), последний раз загруженные в GPU (`None` — буфер ещё не заполнен
    /// или пересоздан после сброса окна).
    baseline_overlay_vertices: Option<Vec<LineVertex>>,
    /// Сообщение о последней ошибке импорта растра (показывается в заголовке).
    status_message: Option<String>,
    is_occluded: bool,
    is_focused: bool,
    cursor_position: Option<(f32, f32)>,
    diagnostics_text: String,
    last_frame: Option<Instant>,
    fatal_error: Option<AppError>,
    /// Приёмник событий состояния для панели; `None` в standalone-запуске.
    event_sink: Option<EventSink>,
    /// Запрошено ли создание окна сцены. В standalone-запуске истинно сразу;
    /// панельный запуск ждёт команды `EngineCommand::NewScene`.
    scene_requested: bool,
    /// Начальная геометрия окна сцены от панели; `None` — размеры по умолчанию.
    scene_window_geometry: Option<SceneWindowGeometry>,
    /// История отмены и повтора операций с растрами.
    history: History,
    /// Путь последнего сохранения/загрузки сцены (для `Ctrl+S` без диалога).
    scene_path: Option<std::path::PathBuf>,
    /// Состояние модификаторов окна сцены для горячих клавиш Ctrl+Z/Y/S/O.
    ctrl_pressed: bool,
    shift_pressed: bool,
}

impl App {
    /// Создаёт приложение с приёмником событий состояния для панели.
    pub(crate) fn with_event_sink(sink: EventSink) -> Self {
        Self {
            event_sink: Some(sink),
            ..Self::default()
        }
    }

    /// Отправляет событие состояния панели, если приёмник подключён.
    fn emit(&self, event: EngineEvent) {
        if let Some(sink) = &self.event_sink {
            sink(event);
        }
    }

    /// Выполняет команду панели из `user_event`; возвращает `true`, если
    /// цикл движка должен завершиться.
    pub(crate) fn apply_engine_command(&mut self, command: &EngineCommand) -> bool {
        match command {
            EngineCommand::NewScene { geometry, .. } => {
                self.scene_window_geometry = *geometry;
                self.scene_requested = true;
                false
            }
            EngineCommand::Shutdown => true,
            // Команды с ответом панели не завершают цикл и обрабатываются
            // в `user_event` через `run_panel_command`.
            _ => false,
        }
    }

    /// Запрошено ли создание окна сцены (команда панели или standalone).
    #[cfg(test)]
    pub(crate) fn scene_requested(&self) -> bool {
        self.scene_requested
    }

    /// Геометрия окна сцены, запомненная последней командой `NewScene`.
    #[cfg(test)]
    pub(crate) fn scene_window_geometry(&self) -> Option<SceneWindowGeometry> {
        self.scene_window_geometry
    }

    /// Создаёт окно сцены, GPU-ресурсы и контроллер камеры, затем сообщает
    /// панели `Started`. Вызывается при первом `resumed` и по команде
    /// `NewScene`, пока окно не создано.
    fn create_scene_window(&mut self, event_loop: &ActiveEventLoop) {
        let window = match event_loop.create_window(window_attributes(self.scene_window_geometry)) {
            Ok(window) => Arc::new(window),
            Err(error) => {
                self.fail(event_loop, AppError::WindowCreation(error.to_string()));
                return;
            }
        };

        let renderer = match pollster::block_on(Renderer::new(
            Arc::clone(&window),
            event_loop.owned_display_handle(),
        )) {
            Ok(renderer) => renderer,
            Err(error) => {
                self.fail(event_loop, error.into());
                return;
            }
        };

        let mut renderer = renderer;
        renderer.set_surface_visible(self.scene.show_surface);
        renderer.set_grid_visible(self.scene.show_grid);
        renderer.set_rasters_visible(self.scene.show_rasters);
        window.request_redraw();
        self.is_focused = window.has_focus();
        self.last_frame = Some(Instant::now());
        self.controller = Some(EditorCameraController::from_camera(renderer.camera()));
        self.renderer = Some(renderer);
        self.rebuild_rasters_gpu();
        self.window = Some(window);
        self.emit(EngineEvent::Started);
    }

    /// Уведомляет панель о закрытии окна сцены; цикл завершается вызывающей
    /// стороной после вызова.
    pub(crate) fn on_scene_window_close(&self) {
        self.emit(EngineEvent::SceneWindowClosed);
    }
}

impl App {
    fn fail(&mut self, event_loop: &ActiveEventLoop, error: AppError) {
        self.fatal_error = Some(error);
        event_loop.exit();
    }

    fn resize_renderer(&mut self, event_loop: &ActiveEventLoop, width: u32, height: u32) {
        if let Some(renderer) = &mut self.renderer
            && let Err(error) = renderer.resize(width, height)
        {
            self.fail(event_loop, error.into());
        }
    }

    /// Перестраивает сетку и оси, когда шаг сетки изменился или камера
    /// уехала достаточно далеко от точки последней постройки: сетка
    /// ограничена видимой областью и окном в [`GRID_VIEW_CELLS`] клеток
    /// вокруг камеры, прозрачность затухает с расстоянием.
    fn sync_grid(&mut self) {
        let Some(renderer) = &mut self.renderer else {
            return;
        };
        let camera = *renderer.camera();
        let step = self.scene.grid_step_for_height(camera.position.z);
        let anchor = camera.position.truncate();
        let moved = self
            .grid_anchor
            .map(|last| (anchor - last).length() >= step * 2.0)
            .unwrap_or(true);
        if self.grid_step == Some(step) && !moved {
            return;
        }
        let reach = GRID_VIEW_CELLS * step;
        let window = Rect::square(anchor.x, anchor.y, reach);
        let (width, height) = renderer.viewport_size();
        let region = if width > 0 && height > 0 {
            let aspect = width as f32 / height as f32;
            camera
                .visible_ground_rect(aspect, SURFACE_Z)
                .map(|visible| visible.intersect(&window))
                .unwrap_or(window)
        } else {
            window
        };
        let mut lines = self.scene.grid_lines(step, region, camera.position);
        lines.extend_from_slice(&axes_lines(SURFACE_Z));
        renderer.set_lines(&lines);
        self.grid_step = Some(step);
        self.grid_anchor = Some(anchor);
    }

    /// Спрашивает файл PNG/JPG в диалоге и декодирует его. Отмена диалога —
    /// тихий выход (`None`); битый или отсутствующий файл — `RasterError`.
    /// Общая часть горячей клавиши I и команды панели: дальше изображение
    /// применяет [`App::apply_raster_import`].
    fn pick_and_load_raster(
        &mut self,
    ) -> Option<Result<(DecodedImage, std::path::PathBuf), raster::RasterError>> {
        if self.window.is_none() || self.renderer.is_none() {
            return None;
        }
        // Диалог блокирует цикл событий: окно «замерзает» на время выбора —
        // допустимо для редактора при однократном импорте.
        let path = rfd::FileDialog::new()
            .set_title("Импортировать растровый слой")
            .add_filter("Изображения PNG/JPG", &["png", "jpg", "jpeg"])
            .pick_file()?;
        Some(raster::load_raster(&path).map(|image| (image, path)))
    }

    /// Добавляет декодированное изображение как слой в документ и GPU и
    /// выбирает его. Единственная операция импорта: её вызывают и горячая
    /// клавиша I, и команда панели. Возвращает индекс нового слоя.
    fn apply_raster_import(&mut self, image: DecodedImage, path: std::path::PathBuf) -> usize {
        let fitted = {
            let renderer = self.renderer.as_mut().expect("проверка renderer перед вызовом");
            raster::fit_image(&image, renderer.max_texture_dimension())
        };
        let name = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .map(str::to_owned)
            .unwrap_or_else(|| "слой".to_owned());
        let before = self.scene.clone();
        let index = self.scene.add_raster_layer(RasterLayer::new(
            name,
            path,
            image.width,
            image.height,
        ));
        self.history.push(before);
        let layer = &self.scene.raster_layers[index];
        self.renderer
            .as_mut()
            .expect("проверка renderer перед вызовом")
            .add_raster(
                &fitted,
                layer.quad_corners(),
                layer.effective_opacity(self.scene.raster_opacity_enabled),
                layer.visible,
            );
        debug_assert_eq!(
            self.renderer
                .as_ref()
                .expect("проверка renderer перед вызовом")
                .raster_count(),
            self.scene.raster_layers.len(),
            "GPU-слои рассинхронизированы с документом"
        );
        self.selected_layer = Some(index);
        self.status_message = None;
        index
    }

    /// После изменения сцены: запрашивает кадр и уведомляет панель свежим
    /// снимком состояния (см. `EngineEvent::SceneChanged`).
    fn after_scene_mutation(&mut self) {
        if let Some(window) = &self.window {
            window.request_redraw();
        }
        self.emit(EngineEvent::SceneChanged(self.snapshot()));
    }

    /// Текущий снимок сцены для панели: слои документа, выбранный индекс и
    /// активный режим редактирования растра.
    fn snapshot(&self) -> SceneSnapshot {
        let edit_mode = self.raster_edit.as_ref().map(|edit| RasterEditModeDto {
            kind: edit.kind,
            layer: edit.layer,
        });
        let baseline_placement = self
            .baseline_placement
            .as_ref()
            .map(|placement| BaselinePlacementDto {
                layer: placement.layer,
                stage: placement.stage(),
            });
        let group_scale = self.group_scale.as_ref().map(GroupScaleDto::from);
        SceneSnapshot {
            scene_path: self
                .scene_path
                .as_ref()
                .map(|path| path.display().to_string()),
            can_undo: self.history.can_undo(),
            can_redo: self.history.can_redo(),
            ..SceneSnapshot::from_document(
                &self.scene,
                self.selected_layer,
                edit_mode,
                baseline_placement,
                group_scale,
            )
        }
    }

    /// Импорт растра по команде панели. Без окна сцены — ошибка; отмена
    /// диалога — текущий снимок без изменений.
    fn import_raster_for_panel(&mut self) -> PanelReply {
        if self.window.is_none() || self.renderer.is_none() {
            return Err(PanelError::NoSceneWindow);
        }
        let Some(loaded) = self.pick_and_load_raster() else {
            return Ok(self.snapshot());
        };
        let (image, path) = loaded.map_err(|error| {
            eprintln!("{error}");
            self.status_message = Some(error.to_string());
            PanelError::from(error)
        })?;
        self.apply_raster_import(image, path);
        Ok(self.snapshot())
    }

    /// Выбирает растровый слой по индексу; `None` сбрасывает выбор.
    fn select_layer(&mut self, index: Option<usize>) -> PanelReply {
        match index {
            None => self.selected_layer = None,
            Some(index) if index < self.scene.raster_layers.len() => {
                self.selected_layer = Some(index);
            }
            Some(index) => return Err(PanelError::InvalidLayerIndex { index }),
        }
        Ok(self.snapshot())
    }

    /// Удаляет слой по индексу из документа и GPU; выбор переходит к слою,
    /// занявшему удалённую позицию, список пустеет — выбор сбрасывается.
    fn delete_layer(&mut self, index: usize) -> Result<(), PanelError> {
        if index >= self.scene.raster_layers.len() {
            return Err(PanelError::InvalidLayerIndex { index });
        }
        self.rollback_active_raster_drag();
        self.rollback_active_baseline_drag();
        self.rollback_group_move_drag();
        let before = self.scene.clone();
        self.scene.remove_raster_layer(index);
        self.history.push(before);
        if let Some(renderer) = &mut self.renderer {
            debug_assert!(renderer.remove_raster(index), "GPU-слой отсутствует");
        }
        let count = self.scene.raster_layers.len();
        self.selected_layer = match self.selected_layer {
            None => None,
            Some(_) if count == 0 => None,
            Some(selected) if selected > index => Some(selected - 1),
            Some(_) => Some(index.min(count - 1)),
        };
        if let Some(edit) = &mut self.raster_edit
            && !edit.adjust_after_removal(index)
        {
            self.raster_edit = None;
            if let Some(window) = &self.window {
                window.set_cursor(CursorIcon::Default);
            }
        }
        if let Some(placement) = &mut self.baseline_placement
            && !placement.adjust_after_removal(index)
        {
            self.baseline_placement = None;
            if let Some(window) = &self.window {
                window.set_cursor(CursorIcon::Default);
            }
        }
        Ok(())
    }

    /// Перезаливает альфу всех GPU-растров с учётом текущего режима
    /// полупрозрачности (вершинный буфер 4 вершин, текстуры не трогаются).
    fn sync_rasters_opacity_to_gpu(&mut self) {
        let enabled = self.scene.raster_opacity_enabled;
        if let Some(renderer) = &mut self.renderer {
            for (index, layer) in self.scene.raster_layers.iter().enumerate() {
                renderer.update_raster_geometry(
                    index,
                    layer.quad_corners(),
                    layer.effective_opacity(enabled),
                );
            }
        }
    }

    /// Ползунок карточки: задаёт непрозрачность слоя и автоматически включает
    /// режим полупрозрачности. Значение приходит в `0.0..=1.0` (клампится слоем).
    fn set_raster_layer_opacity(&mut self, index: usize, opacity: f32) -> PanelReply {
        let Some(layer) = self.scene.raster_layers.get_mut(index) else {
            return Err(PanelError::InvalidLayerIndex { index });
        };
        layer.set_opacity(opacity);
        self.scene.raster_opacity_enabled = true;
        self.sync_rasters_opacity_to_gpu();
        Ok(self.snapshot())
    }

    /// Включает/выключает режим полупрозрачности без изменения `opacity` слоёв.
    fn set_raster_opacity_enabled(&mut self, enabled: bool) -> PanelReply {
        self.scene.raster_opacity_enabled = enabled;
        self.sync_rasters_opacity_to_gpu();
        Ok(self.snapshot())
    }

    /// Горячая клавиша `T` в окне сцены: переключает режим полупрозрачности.
    fn toggle_raster_opacity(&mut self) {
        let next = !self.scene.raster_opacity_enabled;
        if self.set_raster_opacity_enabled(next).is_ok() {
            self.after_scene_mutation();
        }
    }

    /// Сбрасывает режим редактирования, если его целевой слой перестал быть
    /// видимым (собственной или общей галочкой). Событие панели не шлёт —
    /// вызывающая команда сама уведомляет панель о результате.
    fn reset_edit_if_target_hidden(&mut self) {
        if let Some(edit) = &self.raster_edit
            && !self.scene.is_raster_layer_drawn(edit.layer)
        {
            self.rollback_active_raster_drag();
            self.raster_edit = None;
        }
        if let Some(placement) = &self.baseline_placement
            && !self.scene.is_raster_layer_drawn(placement.layer)
        {
            self.cancel_active_baseline_placement();
        }
        if let Some(drag) = &self.baseline_drag
            && !self.scene.is_raster_layer_drawn(drag.layer)
        {
            self.rollback_active_baseline_drag();
        }
    }

    /// Включает/выключает общий режим привязки по базисным линиям. Режим
    /// привязки и инструменты редактирования растра взаимоисключающие.
    fn set_baseline_mode_enabled(&mut self, enabled: bool) -> PanelReply {
        if enabled {
            self.rollback_active_raster_drag();
            self.raster_edit = None;
            self.rollback_group_move_drag();
            self.scene.group_move_enabled = false;
            self.group_scale = None;
            self.selection_state = None;
        } else {
            self.rollback_active_baseline_drag();
        }
        self.scene.baseline_mode_enabled = enabled;
        if let Some(window) = &self.window {
            window.set_cursor(CursorIcon::Default);
        }
        Ok(self.snapshot())
    }

    /// Включает/выключает групповой сдвиг всех растров разом. При включении
    /// откатывает и выключает остальные режимы мыши (режим привязки, инструменты
    /// редактирования слоя и постановку базисной линии). При выключении через
    /// панель откатывает незавершённый жест, если он был активен.
    fn set_group_move_enabled(&mut self, enabled: bool) -> PanelReply {
        if enabled {
            self.cancel_active_baseline_placement();
            self.rollback_active_raster_drag();
            self.raster_edit = None;
            self.rollback_active_baseline_drag();
            self.scene.baseline_mode_enabled = false;
            self.selection_state = None;
        } else {
            self.rollback_group_move_drag();
        }
        self.scene.group_move_enabled = enabled;
        if enabled {
            self.group_scale = None;
        }
        if let Some(window) = &self.window {
            window.set_cursor(CursorIcon::Default);
        }
        Ok(self.snapshot())
    }

    /// Начинает новую сессию группового масштабирования (кнопки «Указать две
    /// точки» или «Указать заново»). Откатывает и выключает остальные режимы
    /// мыши; документ сцены не меняется.
    fn start_group_scale(&mut self) -> PanelReply {
        self.cancel_active_baseline_placement();
        self.rollback_active_raster_drag();
        self.raster_edit = None;
        self.rollback_active_baseline_drag();
        self.scene.baseline_mode_enabled = false;
        self.rollback_group_move_drag();
        self.scene.group_move_enabled = false;
        self.selection_state = None;

        self.group_scale = Some(GroupScaleSession::start());
        if let Some(window) = &self.window {
            window.set_cursor(CursorIcon::Crosshair);
        }
        Ok(self.snapshot())
    }

    /// Применяет групповой масштаб по двум опорным точкам сессии и строке
    /// расстояния в метрах. При ошибке валидации сцена и точки остаются как были.
    fn apply_group_scale(&mut self, meters: &str) -> PanelReply {
        let Some(real_meters) = parse_real_meters(meters) else {
            return Err(PanelError::InvalidGroupScaleInput);
        };
        let before = self.scene.clone();
        let applied = {
            let Some(session) = self.group_scale.as_ref() else {
                return Err(PanelError::InvalidGroupScaleInput);
            };
            session.apply(&mut self.scene.raster_layers, real_meters)
        };
        if applied.is_none() {
            return Err(PanelError::InvalidGroupScaleInput);
        }
        self.history.push(before);
        self.group_scale = None;
        self.sync_all_rasters_geometry();
        if let Some(window) = &self.window {
            window.set_cursor(CursorIcon::Default);
        }
        Ok(self.snapshot())
    }

    /// Сохраняет документ в файл и запоминает путь (для следующего `Ctrl+S`).
    fn save_scene_to_path(&mut self, path: &std::path::Path) -> Result<(), PanelError> {
        let path = scene_io::with_json_extension(path.to_path_buf());
        scene_io::save_scene(&path, &self.scene)?;
        self.scene_path = Some(path);
        self.status_message = None;
        Ok(())
    }

    /// Загружает документ из файла атомарно: при ошибке чтения или формата
    /// текущая сцена и история не меняются. При успехе история очищается,
    /// активные режимы сбрасываются, GPU пересобирается (для отсутствующих
    /// картинок — плейсхолдер и `image_missing`).
    fn load_scene_from_path(&mut self, path: &std::path::Path) -> Result<(), PanelError> {
        let loaded = scene_io::load_scene(path)?;
        self.baseline_placement = None;
        self.baseline_drag = None;
        self.raster_edit = None;
        self.group_move_drag = None;
        self.group_scale = None;
        self.history.clear();
        self.scene = loaded;
        self.scene_path = Some(path.to_path_buf());
        self.selected_layer = None;
        self.selection_state = None;
        self.reset_cursor_default();

        if let Some(renderer) = &mut self.renderer {
            renderer.set_surface_visible(self.scene.show_surface);
            renderer.set_grid_visible(self.scene.show_grid);
            renderer.set_rasters_visible(self.scene.show_rasters);
        }
        self.grid_step = None;
        let missing = self.rebuild_rasters_gpu();
        self.status_message = if missing.is_empty() {
            None
        } else {
            Some(format!("Файлы картинок не найдены ({})", missing.len()))
        };
        Ok(())
    }

    /// Сохранение по команде панели или горячей клавише: в известный путь без
    /// диалога (кроме `save_as`) либо через системный диалог `rfd`.
    fn save_scene_for_panel(&mut self, save_as: bool) -> PanelReply {
        if !save_as
            && let Some(path) = self.scene_path.clone()
        {
            self.save_scene_to_path(&path)?;
            return Ok(self.snapshot());
        }
        let mut dialog = rfd::FileDialog::new()
            .set_title(if save_as { "Сохранить сцену как…" } else { "Сохранить сцену" })
            .add_filter("Файл сцены Мамай (*.json)", &[scene_io::SCENE_FILE_EXTENSION])
            .set_file_name("scene.json");
        if let Some(dir) = self
            .scene_path
            .as_ref()
            .and_then(|path| path.parent())
            .filter(|dir| dir.exists())
        {
            dialog = dialog.set_directory(dir);
        }
        let Some(path) = dialog.save_file() else {
            return Ok(self.snapshot());
        };
        self.save_scene_to_path(&path)?;
        Ok(self.snapshot())
    }

    /// Загрузка по команде панели или `Ctrl+O`: диалог `rfd` →
    /// [`App::load_scene_from_path`]. Отмена диалога — текущий снимок.
    fn load_scene_for_panel(&mut self) -> PanelReply {
        let Some(path) = rfd::FileDialog::new()
            .set_title("Загрузить сцену")
            .add_filter("Файл сцены Мамай (*.json)", &[scene_io::SCENE_FILE_EXTENSION])
            .pick_file()
        else {
            return Ok(self.snapshot());
        };
        self.load_scene_from_path(&path)?;
        Ok(self.snapshot())
    }

    /// Отмена последней операции с растрами. Флаги интерфейса (поверхность,
    /// сетка, видимость растров, полупрозрачность, режимы привязки и сдвига)
    /// не откатываются — восстанавливаются слои и их параметры.
    fn undo_operation(&mut self) -> PanelReply {
        let Some(restored) = self.history.undo(&self.scene) else {
            return Ok(self.snapshot());
        };
        self.restore_history_scene(restored);
        Ok(self.snapshot())
    }

    /// Повтор ранее отменённой операции с растрами (см. [`App::undo_operation`]).
    fn redo_operation(&mut self) -> PanelReply {
        let Some(restored) = self.history.redo(&self.scene) else {
            return Ok(self.snapshot());
        };
        self.restore_history_scene(restored);
        Ok(self.snapshot())
    }

    fn restore_history_scene(&mut self, mut restored: SceneDocument) {
        restored.show_surface = self.scene.show_surface;
        restored.show_grid = self.scene.show_grid;
        restored.show_rasters = self.scene.show_rasters;
        restored.raster_opacity_enabled = self.scene.raster_opacity_enabled;
        restored.baseline_mode_enabled = self.scene.baseline_mode_enabled;
        restored.group_move_enabled = self.scene.group_move_enabled;

        self.baseline_placement = None;
        self.baseline_drag = None;
        self.raster_edit = None;
        self.group_move_drag = None;
        self.group_scale = None;
        self.history.cancel_gesture();
        self.scene = restored;
        self.selected_layer = self.selected_layer.and_then(|index| {
            if self.scene.raster_layers.is_empty() {
                None
            } else {
                Some(index.min(self.scene.raster_layers.len() - 1))
            }
        });
        self.selection_state = None;
        self.reset_cursor_default();
        self.rebuild_rasters_gpu();
        self.status_message = None;
    }

    /// Перечитывает картинки слоёв с диска и пересоздаёт все GPU-растры в
    /// порядке `scene.raster_layers`. Отсутствующие/битые файлы заменяются
    /// плейсхолдером и помечаются `image_missing`, слои не удаляются. Возвращает
    /// пути пропавших файлов. Без GPU помечает только флаги слоёв.
    fn rebuild_rasters_gpu(&mut self) -> Vec<std::path::PathBuf> {
        let mut images = Vec::with_capacity(self.scene.raster_layers.len());
        let mut missing = Vec::new();
        for layer in &mut self.scene.raster_layers {
            match raster::load_raster(&layer.path) {
                Ok(image) => {
                    layer.image_missing = false;
                    images.push(image);
                }
                Err(_) => {
                    layer.image_missing = true;
                    missing.push(layer.path.clone());
                    images.push(raster::missing_placeholder_image());
                }
            }
        }
        if let Some(renderer) = &mut self.renderer {
            renderer.clear_rasters();
            let max_texture = renderer.max_texture_dimension();
            let opacity_enabled = self.scene.raster_opacity_enabled;
            for (layer, image) in self.scene.raster_layers.iter().zip(&images) {
                let fitted = raster::fit_image(image, max_texture);
                renderer.add_raster(
                    &fitted,
                    layer.quad_corners(),
                    layer.effective_opacity(opacity_enabled),
                    layer.visible,
                );
            }
            renderer.set_rasters_visible(self.scene.show_rasters);
        }
        self.selection_state = None;
        self.sync_selection();
        missing
    }

    fn reset_cursor_default(&mut self) {
        if let Some(window) = &self.window {
            window.set_cursor(CursorIcon::Default);
        }
    }

    fn undo_hotkey(&mut self) {
        if let Err(error) = self.undo_operation() {
            self.status_message = Some(error.to_string());
        }
        self.after_scene_mutation();
    }

    fn redo_hotkey(&mut self) {
        if let Err(error) = self.redo_operation() {
            self.status_message = Some(error.to_string());
        }
        self.after_scene_mutation();
    }

    fn save_scene_hotkey(&mut self, save_as: bool) {
        if let Err(error) = self.save_scene_for_panel(save_as) {
            self.status_message = Some(error.to_string());
        }
        self.after_scene_mutation();
    }

    fn load_scene_hotkey(&mut self) {
        if let Err(error) = self.load_scene_for_panel() {
            self.status_message = Some(error.to_string());
        }
        self.after_scene_mutation();
    }

    /// Клик ЛКМ в окне сцены при активной сессии группового масштабирования:
    /// ставит точку 1 или точку 2 (с проверкой минимальной экранной длины).
    fn begin_group_scale_press(&mut self) -> bool {
        let Some(session) = self.group_scale.as_ref() else {
            return false;
        };
        if !session.is_pointing() {
            return true;
        }
        let (Some(point_world), Some(renderer)) = (self.cursor_ground_point(), self.renderer.as_ref())
        else {
            return true;
        };

        let camera = renderer.camera();
        let (vw, vh) = renderer.viewport_size();
        let w = vw.max(1) as f32;
        let h = vh.max(1) as f32;
        let aspect = w / h;
        let screen_distance_px = session.a_world().and_then(|a| {
            let (ax, ay) = camera.world_to_screen(aspect, w, h, a.extend(SURFACE_Z))?;
            let (bx, by) = camera.world_to_screen(aspect, w, h, point_world.extend(SURFACE_Z))?;
            Some((bx - ax).hypot(by - ay))
        });

        let still_pointing = {
            let session = self.group_scale.as_mut().expect("сессия проверена выше");
            session.click(point_world, screen_distance_px);
            session.is_pointing()
        };
        if let Some(window) = &self.window {
            window.set_cursor(if still_pointing { CursorIcon::Crosshair } else { CursorIcon::Default });
        }
        self.after_scene_mutation();
        true
    }

    /// Задаёт галочки «Масштабировать» и «Поворачивать» в карточке слоя. Если
    /// этот слой сейчас тащится квадратиком, незавершённый жест откатывается.
    fn set_baseline_options(&mut self, index: usize, scale: bool, rotate: bool) -> PanelReply {
        if index >= self.scene.raster_layers.len() {
            return Err(PanelError::InvalidLayerIndex { index });
        }
        if self.baseline_drag.as_ref().is_some_and(|drag| drag.layer == index) {
            self.rollback_active_baseline_drag();
        }
        let layer = &mut self.scene.raster_layers[index];
        layer.baseline_scale = scale;
        layer.baseline_rotate = rotate;
        Ok(self.snapshot())
    }

    /// Включает/выключает общую видимость растров; индивидуальные флаги
    /// слоёв, список и выбор не меняются.
    fn set_rasters_visible(&mut self, visible: bool) -> PanelReply {
        self.scene.show_rasters = visible;
        if let Some(renderer) = &mut self.renderer {
            renderer.set_rasters_visible(visible);
        }
        self.reset_edit_if_target_hidden();
        Ok(self.snapshot())
    }

    /// Меняет индивидуальную видимость слоя в документе и на GPU; неверный
    /// индекс отклоняется без изменения документа, выбора и GPU.
    fn set_raster_visible(&mut self, index: usize, visible: bool) -> PanelReply {
        if !self.scene.set_raster_layer_visible(index, visible) {
            return Err(PanelError::InvalidLayerIndex { index });
        }
        if let Some(renderer) = &mut self.renderer {
            renderer.set_raster_visible(index, visible);
        }
        self.reset_edit_if_target_hidden();
        Ok(self.snapshot())
    }

    /// Включает режим редактирования (`Some(index)`) на слое документа или
    /// выключает его (`None`). Режимы взаимоисключающие: включение нового
    /// инструмента заменяет предыдущий, выбирает слой и завершает незаконченный
    /// жест (с откатом недоведённого поворота или масштаба). Выключение сохраняет выбор.
    fn set_raster_edit_mode(&mut self, kind: RasterEditKind, index: Option<usize>) -> PanelReply {
        if let Some(index) = index {
            if index >= self.scene.raster_layers.len() {
                return Err(PanelError::InvalidLayerIndex { index });
            }
            if !self.scene.is_raster_layer_drawn(index) {
                return Err(PanelError::LayerNotVisible { index });
            }
        }
        self.cancel_active_baseline_placement();
        self.rollback_active_baseline_drag();
        self.rollback_group_move_drag();
        if index.is_some() {
            self.scene.baseline_mode_enabled = false;
            self.scene.group_move_enabled = false;
            self.group_scale = None;
        }
        match index {
            None => {
                self.rollback_active_raster_drag();
                self.raster_edit = None;
            }
            Some(index) => {
                self.rollback_active_raster_drag();
                self.selected_layer = Some(index);
                self.raster_edit = Some(RasterEditState::new(kind, index));
            }
        }
        self.selection_state = None;
        Ok(self.snapshot())
    }

    /// Выключает активный режим редактирования (кнопка панели или `Esc` в окне
    /// сцены), откатывает незаконченный жест поворота/масштаба и сообщает панели свежий снимок.
    fn exit_raster_edit_mode(&mut self) {
        if self.raster_edit.is_some() {
            self.rollback_active_raster_drag();
            self.raster_edit = None;
            if let Some(window) = &self.window {
                window.set_cursor(CursorIcon::Default);
            }
            self.after_scene_mutation();
        }
    }

    /// Сбрасывает незавершённое перетаскивание при потере фокуса окна
    /// (незаконченный поворот откатывается к углу нажатия, режим не выключается).
    fn cancel_raster_drag(&mut self) {
        if self.rollback_active_raster_drag() {
            if let Some(window) = &self.window {
                window.set_cursor(CursorIcon::Default);
            }
            self.after_scene_mutation();
        }
    }

    /// Включает постановку базисной линии на слое (`Some(index)`) или отменяет
    /// текущую постановку (`None`, исходная линия слоя восстанавливается из резерва).
    /// Постановка и инструменты `raster_edit` взаимоисключающие.
    fn set_baseline_placement(&mut self, index: Option<usize>) -> PanelReply {
        if let Some(index) = index {
            if index >= self.scene.raster_layers.len() {
                return Err(PanelError::InvalidLayerIndex { index });
            }
            if !self.scene.is_raster_layer_drawn(index) {
                return Err(PanelError::LayerNotVisible { index });
            }
        }
        self.cancel_active_baseline_placement();
        self.rollback_active_raster_drag();
        self.rollback_active_baseline_drag();
        self.rollback_group_move_drag();
        self.scene.group_move_enabled = false;
        self.group_scale = None;
        self.raster_edit = None;
        self.selection_state = None;
        match index {
            Some(index) => {
                self.selected_layer = Some(index);
                self.scene.baseline_mode_enabled = true;
                self.history.begin(self.scene.clone());
                let layer = &mut self.scene.raster_layers[index];
                self.baseline_placement = Some(BaselinePlacement::start(index, layer));
                if let Some(window) = &self.window {
                    window.set_cursor(CursorIcon::Crosshair);
                }
            }
            None => {
                if let Some(window) = &self.window {
                    window.set_cursor(CursorIcon::Default);
                }
            }
        }
        Ok(self.snapshot())
    }

    /// Отменяет активную постановку без снимка/события панели: возвращает слою
    /// исходную линию из резерва и сбрасывает курсор в обычный.
    fn cancel_active_baseline_placement(&mut self) {
        if let Some(mut placement) = self.baseline_placement.take() {
            self.history.cancel_gesture();
            if let Some(layer) = self.scene.raster_layers.get_mut(placement.layer) {
                placement.cancel(layer);
            }
            if let Some(window) = &self.window {
                window.set_cursor(CursorIcon::Default);
            }
        }
    }

    /// Обработка клавиши `Esc` в окне сцены: сначала отмена указания/ввода
    /// группового масштаба или постановки базисной линии, затем откат
    /// перетаскивания в режиме привязки, выход из общего режима привязки,
    /// откат группового сдвига в жесте или выход из группового режима,
    /// и в конце — выход из инструмента редактирования растра.
    fn handle_escape(&mut self) {
        if self.group_scale.is_some() {
            self.group_scale = None;
            if let Some(window) = &self.window {
                window.set_cursor(CursorIcon::Default);
            }
            self.after_scene_mutation();
            return;
        }
        if let Some(placement) = &mut self.baseline_placement {
            let exit = match self.scene.raster_layers.get_mut(placement.layer) {
                Some(layer) => placement.escape(layer),
                None => true,
            };
            if exit {
                self.baseline_placement = None;
                self.history.cancel_gesture();
                if let Some(window) = &self.window {
                    window.set_cursor(CursorIcon::Default);
                }
            }
            self.after_scene_mutation();
            return;
        }
        if self.baseline_drag.is_some() {
            self.rollback_active_baseline_drag();
            if let Some(window) = &self.window {
                window.set_cursor(CursorIcon::Default);
            }
            self.after_scene_mutation();
            return;
        }
        if self.scene.baseline_mode_enabled {
            self.scene.baseline_mode_enabled = false;
            self.after_scene_mutation();
            return;
        }
        if self.group_move_drag.is_some() {
            self.rollback_group_move_drag();
            if let Some(window) = &self.window {
                window.set_cursor(CursorIcon::Default);
            }
            self.after_scene_mutation();
            return;
        }
        if self.scene.group_move_enabled {
            self.scene.group_move_enabled = false;
            if let Some(window) = &self.window {
                window.set_cursor(CursorIcon::Default);
            }
            self.after_scene_mutation();
            return;
        }
        self.exit_raster_edit_mode();
    }

    /// Левое нажатие в окне сцены при активной постановке базисной линии:
    /// ставит/таскает точку A или ставит точку B. Возвращает `true`, если клик
    /// поглощён постановкой и не должен идти в другие режимы.
    fn begin_baseline_press(&mut self) -> bool {
        let Some(placement) = &self.baseline_placement else {
            return false;
        };
        let index = placement.layer;
        if !self.scene.is_raster_layer_drawn(index) {
            return false;
        }
        let (Some(cursor_screen), Some(point_world), Some(renderer)) = (
            self.cursor_position,
            self.cursor_ground_point(),
            self.renderer.as_ref(),
        ) else {
            // Постановка активна, но курсор не даёт точки на плоскости — клик всё
            // равно поглощаем, чтобы не переключать выделение или инструменты.
            return true;
        };

        let camera = renderer.camera();
        let (vw, vh) = renderer.viewport_size();
        let aspect = vw.max(1) as f32 / vh.max(1) as f32;
        let (w, h) = (vw.max(1) as f32, vh.max(1) as f32);
        let placement_ref = self.baseline_placement.as_ref().expect("постановка активна");
        let a_screen = placement_ref.draft_a().and_then(|a| {
            camera.world_to_screen(aspect, w, h, a.extend(SURFACE_Z))
        });
        let min_length = placement_ref
            .draft_a()
            .map_or(0.5, |a| screen_length_to_world(camera, (vw, vh), a, MIN_LINE_LENGTH_PX));

        let result = {
            let placement = self.baseline_placement.as_mut().expect("постановка активна");
            let layer = &mut self.scene.raster_layers[index];
            placement.press(
                PlacementPress {
                    cursor_screen,
                    point_world,
                    a_screen,
                    hit_half_px: HIT_HALF_SIZE_PX,
                    min_length,
                },
                layer,
            )
        };

        if result.finished {
            self.baseline_placement = None;
            self.history.commit(&self.scene);
            if let Some(window) = &self.window {
                window.set_cursor(CursorIcon::Default);
            }
        }
        self.after_scene_mutation();
        true
    }

    /// Перемещение курсора при зажатой кнопке на квадратике A в постановке линии.
    fn update_baseline_drag(&mut self) -> bool {
        let point = self.cursor_ground_point();
        let Some(placement) = &mut self.baseline_placement else {
            return false;
        };
        let Some(layer) = self.scene.raster_layers.get(placement.layer) else {
            return false;
        };
        placement.update(point, layer)
    }

    fn end_baseline_drag(&mut self) {
        if let Some(placement) = &mut self.baseline_placement {
            placement.end_drag();
        }
    }

    /// Откатывает незавершённое перетаскивание квадратика в общем режиме
    /// привязки: слой возвращается к геометрии момента нажатия, GPU обновляется.
    /// Возвращает `true`, если активное перетаскивание было сброшено.
    fn rollback_active_baseline_drag(&mut self) -> bool {
        self.history.cancel_gesture();
        let Some(drag) = self.baseline_drag.take() else {
            return false;
        };
        if let Some(layer) = self.scene.raster_layers.get_mut(drag.layer) {
            drag.rollback(layer);
            let corners = layer.quad_corners();
            let opacity = layer.effective_opacity(self.scene.raster_opacity_enabled);
            if let Some(renderer) = &mut self.renderer {
                renderer.update_raster_geometry(drag.layer, corners, opacity);
            }
        }
        self.sync_selection();
        true
    }

    /// Левое нажатие в общем режиме привязки: ищет квадратик под курсором среди
    /// всех видимых растров с построенной линией (выделение не меняется) и
    /// начинает жест. Возвращает `true`, если жест начался или клик поглощён.
    fn begin_baseline_mode_press(&mut self) -> bool {
        if !self.scene.baseline_mode_enabled || self.baseline_placement.is_some() {
            return false;
        }
        let (Some(cursor_screen), Some(_), Some(renderer)) = (
            self.cursor_position,
            self.cursor_ground_point(),
            self.renderer.as_ref(),
        ) else {
            return false;
        };
        let camera = renderer.camera();
        let (vw, vh) = renderer.viewport_size();
        let (w, h) = (vw.max(1) as f32, vh.max(1) as f32);
        let aspect = w / h;

        let mut candidates = Vec::new();
        for (index, layer) in self.scene.raster_layers.iter().enumerate() {
            if !self.scene.is_raster_layer_drawn(index) {
                continue;
            }
            if let Some(baseline) = &layer.baseline {
                let (a, b) = baseline.world_points(layer);
                if let Some(screen) = camera.world_to_screen(aspect, w, h, a.extend(SURFACE_Z)) {
                    candidates.push(SquareHitCandidate {
                        layer: index,
                        point: BaselinePoint::A,
                        screen,
                    });
                }
                if let Some(screen) = camera.world_to_screen(aspect, w, h, b.extend(SURFACE_Z)) {
                    candidates.push(SquareHitCandidate {
                        layer: index,
                        point: BaselinePoint::B,
                        screen,
                    });
                }
            }
        }
        let Some((index, point)) =
            pick_square(&candidates, cursor_screen, HIT_HALF_SIZE_PX)
        else {
            return false;
        };
        let layer = &self.scene.raster_layers[index];
        let baseline = layer.baseline.expect("кандидат строится из существующей линии");
        let (a_world, b_world) = baseline.world_points(layer);
        let anchor_world = match point {
            BaselinePoint::A => b_world,
            BaselinePoint::B => a_world,
        };
        let min_length_world =
            screen_length_to_world(camera, (vw, vh), anchor_world, MIN_LINE_LENGTH_PX);
        let Some(session) =
            BaselineDragSession::begin(index, point, &self.scene.raster_layers[index], min_length_world)
        else {
            // Обе галочки слоя сняты: жест не начинается и растр не меняется.
            return false;
        };
        self.history.begin(self.scene.clone());
        self.baseline_drag = Some(session);
        true
    }

    /// Перемещение курсора при активном перетаскивании квадратика в режиме
    /// привязки: обновляет геометрию слоя на GPU без перечтения текстуры.
    fn update_baseline_mode_drag(&mut self) -> bool {
        let point = self.cursor_ground_point();
        let Some(drag) = &mut self.baseline_drag else {
            return false;
        };
        let index = drag.layer;
        let Some(layer) = self.scene.raster_layers.get_mut(index) else {
            return false;
        };
        if !drag.update(layer, point) {
            return false;
        }
        let corners = layer.quad_corners();
        let opacity = layer.effective_opacity(self.scene.raster_opacity_enabled);
        if let Some(renderer) = &mut self.renderer {
            renderer.update_raster_geometry(index, corners, opacity);
        }
        self.sync_selection();
        true
    }

    /// Отпускание левой кнопки после перетаскивания квадратика: фиксирует
    /// положение и отправляет панели свежий снимок (размер и угол в карточке).
    fn end_baseline_mode_drag(&mut self) -> bool {
        if self.baseline_drag.is_some() {
            self.baseline_drag = None;
            self.history.commit(&self.scene);
            self.after_scene_mutation();
            true
        } else {
            false
        }
    }

    /// Синхронизирует линии и квадратики базисных линий и янтарные опорные
    /// точки/отрезок группового масштабирования на GPU. Построенные базисные
    /// линии рисуются у видимых растров только при включённой общей галочке
    /// режима привязки; квадратик точки A постановки и маркеры группового
    /// масштабирования рисуются, пока их сессии активны. Все вершины лежат на
    /// `Z = 0` поверх растров. GPU-запись — только при изменении вершин.
    fn sync_baseline_overlay(&mut self) {
        let mut lines = Vec::new();
        let mut squares = Vec::new();
        if self.scene.baseline_mode_enabled {
            for (index, layer) in self.scene.raster_layers.iter().enumerate() {
                if !self.scene.is_raster_layer_drawn(index) {
                    continue;
                }
                if let Some(baseline) = &layer.baseline {
                    let (a, b) = baseline.world_points(layer);
                    lines.push((a, b));
                    squares.push(a);
                    squares.push(b);
                }
            }
        }
        if let Some(placement) = &self.baseline_placement
            && self.scene.is_raster_layer_drawn(placement.layer)
            && let Some(a) = placement.draft_a()
        {
            squares.push(a);
        }

        let Some(renderer) = &mut self.renderer else {
            return;
        };
        let mut vertices =
            baseline::overlay_vertices(&lines, &squares, renderer.camera(), renderer.viewport_size());
        if let Some(scale) = &self.group_scale {
            let mut scale_lines = Vec::new();
            let mut scale_squares = Vec::new();
            if let (Some(a), Some(b)) = (scale.a_world(), scale.b_world()) {
                scale_lines.push((a, b));
            }
            if let Some(a) = scale.a_world() {
                scale_squares.push(a);
            }
            if let Some(b) = scale.b_world() {
                scale_squares.push(b);
            }
            vertices.extend(baseline::overlay_vertices_styled(
                &scale_lines,
                &scale_squares,
                renderer.camera(),
                renderer.viewport_size(),
                GROUP_SCALE_MARKER_COLOR,
                GROUP_SCALE_SQUARE_SIDE_PX,
            ));
        }
        if self.baseline_overlay_vertices.as_ref() != Some(&vertices) {
            renderer.set_baseline_lines(&vertices);
            self.baseline_overlay_vertices = Some(vertices);
        }
    }

    /// Отменяет незаконченный жест с откатом угла поворота к моменту нажатия:
    /// обновляет вершинный буфер на GPU и рамку выделения без события панели.
    /// Возвращает `true`, если активный жест был отменён.
    fn rollback_active_raster_drag(&mut self) -> bool {
        self.history.cancel_gesture();
        let Some(edit) = &mut self.raster_edit else {
            return false;
        };
        let index = edit.layer;
        let Some(layer) = self.scene.raster_layers.get_mut(index) else {
            return false;
        };
        if !edit.rollback_drag(layer) {
            return false;
        }
        let opacity = layer.effective_opacity(self.scene.raster_opacity_enabled);
        if let Some(renderer) = &mut self.renderer {
            renderer.update_raster_geometry(index, layer.quad_corners(), opacity);
        }
        self.sync_selection();
        true
    }

    /// Точка плоскости `SURFACE_Z` под текущим курсором окна, если луч её
    /// пересекает и окно сцены с камерой существуют.
    fn cursor_ground_point(&self) -> Option<glam::Vec2> {
        let renderer = self.renderer.as_ref()?;
        pointer_ground_point(
            renderer.camera(),
            renderer.viewport_size(),
            self.cursor_position?,
        )
    }

    /// Начинает перетаскивание левой кнопкой: захват возможен только при
    /// попадании курсора в прямоугольник целевого слоя. Возвращает `true`,
    /// если жест начался.
    fn begin_raster_drag(&mut self) -> bool {
        let Some(edit) = &self.raster_edit else {
            return false;
        };
        if !self.scene.is_raster_layer_drawn(edit.layer) {
            return false;
        }
        let target = edit.layer;
        let Some(renderer) = &self.renderer else {
            return false;
        };
        let (_, height) = renderer.viewport_size();
        let Some(cursor) = self.cursor_position else {
            return false;
        };
        let Some(point) = self.cursor_ground_point() else {
            return false;
        };
        let start = DragStart {
            point,
            cursor_y: cursor.1,
            viewport_height: height as f32,
        };
        let started = {
            let layer = &self.scene.raster_layers[target];
            self.raster_edit
                .as_mut()
                .is_some_and(|edit| edit.begin_drag(layer, start))
        };
        if started {
            self.history.begin(self.scene.clone());
        }
        started
    }

    /// Обновляет целевой слой во время активного жеста (перенос в точку XY
    /// плоскости или поворот по экранной `cursor_y`): записывает вершины квада
    /// на GPU без перечтения текстуры и синхронизирует рамку выделения.
    fn update_raster_drag(&mut self, point: Option<glam::Vec2>, cursor_y: f32) -> bool {
        let Some(edit) = &mut self.raster_edit else {
            return false;
        };
        if !edit.is_dragging() {
            return false;
        }
        let index = edit.layer;
        let Some(layer) = self.scene.raster_layers.get_mut(index) else {
            return false;
        };
        if !edit.update_drag(layer, point, cursor_y) {
            return false;
        }
        let opacity = layer.effective_opacity(self.scene.raster_opacity_enabled);
        if let Some(renderer) = &mut self.renderer {
            renderer.update_raster_geometry(index, layer.quad_corners(), opacity);
        }
        self.sync_selection();
        true
    }

    /// Завершает перетаскивание отпусканием левой кнопки: позиция или угол
    /// фиксируются, панель получает снимок с новыми данными слоя.
    fn end_raster_drag(&mut self) -> bool {
        let was_dragging = self.raster_edit.as_ref().is_some_and(RasterEditState::is_dragging);
        if let Some(edit) = &mut self.raster_edit {
            edit.end_drag();
        }
        if was_dragging {
            self.history.commit(&self.scene);
            self.after_scene_mutation();
        }
        was_dragging
    }

    /// Обновляет вершины всех растров на GPU и рамку выделения после группового сдвига.
    fn sync_all_rasters_geometry(&mut self) {
        let opacity_enabled = self.scene.raster_opacity_enabled;
        if let Some(renderer) = &mut self.renderer {
            for (index, layer) in self.scene.raster_layers.iter().enumerate() {
                renderer.update_raster_geometry(
                    index,
                    layer.quad_corners(),
                    layer.effective_opacity(opacity_enabled),
                );
            }
        }
        self.sync_selection();
    }

    /// Левое нажатие в режиме группового сдвига: захват работает от любой точки
    /// плоскости `SURFACE_Z`, попадание в картинку растра не требуется.
    fn begin_group_move_press(&mut self) -> bool {
        if !self.scene.group_move_enabled {
            return false;
        }
        let Some(point) = self.cursor_ground_point() else {
            return false;
        };
        self.history.begin(self.scene.clone());
        self.group_move_drag = Some(GroupMoveDrag::begin(point, &self.scene.raster_layers));
        true
    }

    /// Обновляет групповой жест по текущей точке курсора на плоскости `Z = 0`.
    fn update_group_move_drag(&mut self) -> bool {
        if self.group_move_drag.is_none() {
            return false;
        }
        let point = self.cursor_ground_point();
        let changed = {
            let drag = self.group_move_drag.as_mut().expect("активность жеста проверена");
            drag.update(&mut self.scene.raster_layers, point)
        };
        if changed {
            self.sync_all_rasters_geometry();
        }
        changed
    }

    /// Отпускание левой кнопки фиксирует групповой сдвиг и сообщает панель свежий снимок.
    fn end_group_move_drag(&mut self) -> bool {
        if self.group_move_drag.take().is_some() {
            self.history.commit(&self.scene);
            self.after_scene_mutation();
            return true;
        }
        false
    }

    /// Откатывает активный групповой жест к центрам на момент нажатия кнопки мыши,
    /// не выключая сам режим. Возвращает `true`, если жест был активен.
    fn rollback_group_move_drag(&mut self) -> bool {
        self.history.cancel_gesture();
        let Some(drag) = self.group_move_drag.take() else {
            return false;
        };
        drag.rollback(&mut self.scene.raster_layers);
        self.sync_all_rasters_geometry();
        true
    }

    /// Переставляет слой документа `index` на одну позицию выше (`up = true`)
    /// или ниже на сцене с синхронной перестановкой GPU-элемента. Выбор и
    /// цель активного режима редактирования остаются на том же слое; флаги
    /// видимости и параметры слоёв не меняются. Неверный индекс — ошибка;
    /// слой уже на краю порядка наложения — текущий снимок без изменений.
    fn move_layer(&mut self, index: usize, up: bool) -> PanelReply {
        let len = self.scene.raster_layers.len();
        if index >= len {
            return Err(PanelError::InvalidLayerIndex { index });
        }
        let Some((a, b)) = raster_swap_pair(index, len, up) else {
            return Ok(self.snapshot());
        };
        self.rollback_active_raster_drag();
        self.rollback_active_baseline_drag();
        self.rollback_group_move_drag();
        let before = self.scene.clone();
        debug_assert!(self.scene.move_raster_layer(index, up));
        self.history.push(before);
        if let Some(renderer) = &mut self.renderer {
            debug_assert!(renderer.move_raster(index, up), "GPU-слои синхронны документу");
        }
        self.selected_layer = match self.selected_layer {
            Some(selected) if selected == a => Some(b),
            Some(selected) if selected == b => Some(a),
            selected => selected,
        };
        if let Some(edit) = &mut self.raster_edit {
            edit.adjust_after_swap(a, b);
        }
        if let Some(placement) = &mut self.baseline_placement {
            placement.adjust_after_swap(a, b);
        }
        self.sync_selection();
        Ok(self.snapshot())
    }

    /// Выполняет команду панели с ответом через канал (см. `EngineCommand`).
    /// Успешный ответ сопровождается `request_redraw()` и событием со снимком
    /// состояния; ошибка уходит только в ответ вызвавшему.
    fn run_panel_command(&mut self, command: EngineCommand) {
        match command {
            EngineCommand::ImportRaster { reply } => {
                let result = self.import_raster_for_panel();
                self.finish_panel_command(reply, result);
            }
            EngineCommand::SelectRaster { index, reply } => {
                let result = self.select_layer(index);
                self.finish_panel_command(reply, result);
            }
            EngineCommand::DeleteRaster { index, reply } => {
                let result = self.delete_layer(index).map(|()| self.snapshot());
                self.finish_panel_command(reply, result);
            }
            EngineCommand::SetSurfaceVisible { visible, reply } => {
                self.scene.show_surface = visible;
                if let Some(renderer) = &mut self.renderer {
                    renderer.set_surface_visible(visible);
                }
                self.finish_panel_command(reply, Ok(self.snapshot()));
            }
            EngineCommand::SetGridVisible { visible, reply } => {
                self.scene.show_grid = visible;
                if let Some(renderer) = &mut self.renderer {
                    renderer.set_grid_visible(visible);
                }
                self.finish_panel_command(reply, Ok(self.snapshot()));
            }
            EngineCommand::SetRastersVisible { visible, reply } => {
                let result = self.set_rasters_visible(visible);
                self.finish_panel_command(reply, result);
            }
            EngineCommand::SetRasterVisible { index, visible, reply } => {
                let result = self.set_raster_visible(index, visible);
                self.finish_panel_command(reply, result);
            }
            EngineCommand::SetRasterEditMode { kind, index, reply } => {
                let result = self.set_raster_edit_mode(kind, index);
                self.finish_panel_command(reply, result);
            }
            EngineCommand::SetBaselinePlacement { index, reply } => {
                let result = self.set_baseline_placement(index);
                self.finish_panel_command(reply, result);
            }
            EngineCommand::SetBaselineModeEnabled { enabled, reply } => {
                let result = self.set_baseline_mode_enabled(enabled);
                self.finish_panel_command(reply, result);
            }
            EngineCommand::SetBaselineOptions { index, scale, rotate, reply } => {
                let result = self.set_baseline_options(index, scale, rotate);
                self.finish_panel_command(reply, result);
            }
            EngineCommand::SetGroupMoveEnabled { enabled, reply } => {
                let result = self.set_group_move_enabled(enabled);
                self.finish_panel_command(reply, result);
            }
            EngineCommand::StartGroupScale { reply } => {
                let result = self.start_group_scale();
                self.finish_panel_command(reply, result);
            }
            EngineCommand::ApplyGroupScale { meters, reply } => {
                let result = self.apply_group_scale(&meters);
                self.finish_panel_command(reply, result);
            }
            EngineCommand::MoveRasterLayer { index, up, reply } => {
                let result = self.move_layer(index, up);
                self.finish_panel_command(reply, result);
            }
            EngineCommand::SetRasterLayerOpacity { index, opacity, reply } => {
                let result = self.set_raster_layer_opacity(index, opacity);
                self.finish_panel_command(reply, result);
            }
            EngineCommand::SetRasterOpacityEnabled { enabled, reply } => {
                let result = self.set_raster_opacity_enabled(enabled);
                self.finish_panel_command(reply, result);
            }
            EngineCommand::SaveScene { save_as, reply } => {
                let result = self.save_scene_for_panel(save_as);
                self.finish_panel_command(reply, result);
            }
            EngineCommand::LoadScene { reply } => {
                let result = self.load_scene_for_panel();
                self.finish_panel_command(reply, result);
            }
            EngineCommand::Undo { reply } => {
                let result = self.undo_operation();
                self.finish_panel_command(reply, result);
            }
            EngineCommand::Redo { reply } => {
                let result = self.redo_operation();
                self.finish_panel_command(reply, result);
            }
            EngineCommand::RequestSnapshot { reply } => {
                let result = Ok(self.snapshot());
                self.finish_panel_command(reply, result);
            }
            EngineCommand::NewScene { .. } | EngineCommand::Shutdown => {
                debug_assert!(false, "асинхронные команды маршрутизируются в user_event");
            }
        }
    }

    /// Отправляет ответ вызвавшему и после успеха обновляет кадр и панель.
    fn finish_panel_command(
        &mut self,
        reply: std::sync::mpsc::Sender<PanelReply>,
        result: PanelReply,
    ) {
        if result.is_ok() {
            self.after_scene_mutation();
        }
        // Панель могла закрыться, не дождавшись ответа: сбой отправки игнорируем.
        let _ = reply.send(result);
    }

    /// Переключает выбранный слой по кругу: `direction` 1 — вперёд,
    /// -1 — назад; пустой список выбора не меняет.
    fn cycle_selection(&mut self, direction: i64) {
        let count = self.scene.raster_layers.len();
        if count == 0 {
            return;
        }
        self.selected_layer = Some(match self.selected_layer {
            None if direction >= 0 => 0,
            None => count - 1,
            Some(index) => (index as i64 + direction).rem_euclid(count as i64) as usize,
        });
        self.after_scene_mutation();
    }

    /// Удаляет выбранный слой по клавише Delete: та же операция, что и у
    /// команды панели (см. [`App::delete_layer`]).
    fn delete_selected_layer(&mut self) {
        let Some(index) = self.selected_layer else {
            return;
        };
        if self.delete_layer(index).is_ok() {
            self.after_scene_mutation();
        }
    }

    /// Импорт растра по клавише I: та же операция, что и у команды панели
    /// (диалог → [`App::apply_raster_import`]). Отмена диалога — тихий выход;
    /// битый файл — сообщение в заголовке окна без аварии.
    fn import_raster(&mut self) {
        let Some(loaded) = self.pick_and_load_raster() else {
            return;
        };
        match loaded {
            Ok((image, path)) => {
                self.apply_raster_import(image, path);
                self.after_scene_mutation();
            }
            Err(error) => {
                eprintln!("{error}");
                self.status_message = Some(error.to_string());
            }
        }
    }

    /// Обновляет рамку выбранного слоя в GPU, когда выбор, границы или угол
    /// поворота слоя изменились с прошлой загрузки; `None` прячет рамку.
    fn sync_selection(&mut self) {
        let current = self
            .selected_layer
            .filter(|&index| index < self.scene.raster_layers.len())
            .map(|index| {
                let layer = &self.scene.raster_layers[index];
                (index, layer.bounds, layer.rotation)
            });
        if self.selection_state == current {
            return;
        }
        self.selection_state = current;
        let outline = current.map(|(index, _, _)| {
            selection_outline(self.scene.raster_layers[index].quad_corners(), SURFACE_Z)
        });
        if let Some(renderer) = &mut self.renderer {
            renderer.set_selection(outline);
        }
    }
}

impl ApplicationHandler<EngineCommand> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() || !self.scene_requested {
            return;
        }
        self.create_scene_window(event_loop);
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, command: EngineCommand) {
        match command {
            EngineCommand::Shutdown => {
                if self.apply_engine_command(&EngineCommand::Shutdown) {
                    event_loop.exit();
                }
            }
            EngineCommand::NewScene { geometry, reply } => {
                self.apply_engine_command(&EngineCommand::NewScene {
                    geometry,
                    reply: None,
                });
                // Команда NewScene пришла до `resumed` или при неактивном окне:
                // создаём сцену сразу, пока цикл активен.
                if self.window.is_none() {
                    self.create_scene_window(event_loop);
                }
                // Панель ждёт подтверждения: push-событие `started` могло уйти
                // до оформления подписки, и панель зависла бы на «готов».
                if let Some(reply) = reply {
                    let result = if self.window.is_some() {
                        Ok(self.snapshot())
                    } else {
                        // Окно не создано: `create_scene_window` уже сообщил
                        // панели `Failed` и завершил цикл.
                        Err(PanelError::NoSceneWindow)
                    };
                    let _ = reply.send(result);
                }
            }
            // Команды с ответом панели: выполняются в потоке движка здесь.
            command => self.run_panel_command(command),
        }
    }

    fn suspended(&mut self, _event_loop: &ActiveEventLoop) {
        self.cancel_active_baseline_placement();
        self.rollback_active_baseline_drag();
        self.rollback_group_move_drag();
        self.renderer = None;
        self.window = None;
        self.controller = None;
        self.last_frame = None;
        self.is_occluded = false;
        self.is_focused = false;
        self.raster_edit = None;
        self.group_move_drag = None;
        self.group_scale = None;
        // GPU-буферы пересоздадутся при возобновлении: сетку и рамку выбора
        // нужно загрузить заново.
        self.grid_step = None;
        self.grid_anchor = None;
        self.selection_state = None;
        self.baseline_overlay_vertices = None;
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        let Some(window) = self
            .window
            .as_ref()
            .filter(|window| window.id() == window_id)
            .cloned()
        else {
            return;
        };

        match event {
            WindowEvent::CloseRequested => {
                self.on_scene_window_close();
                // Освобождаем окно и GPU-ресурсы до возврата в цикл: так
                // уничтожение происходит в управляемом состоянии, а не после
                // разрушения HWND оконным менеджером — иначе очистка wgpu
                // может занимать секунды непредсказуемо.
                self.renderer = None;
                self.controller = None;
                self.window = None;
                self.cancel_active_baseline_placement();
                self.baseline_drag = None;
                self.group_move_drag = None;
                self.group_scale = None;
                self.grid_step = None;
                self.grid_anchor = None;
                self.selection_state = None;
                self.raster_edit = None;
                self.baseline_overlay_vertices = None;
                event_loop.exit();
            }
            WindowEvent::Focused(focused) => {
                self.is_focused = focused;
                if !focused {
                    self.ctrl_pressed = false;
                    self.shift_pressed = false;
                    if let Some(controller) = &mut self.controller {
                        controller.release_all();
                    }
                    self.cancel_raster_drag();
                    self.rollback_active_baseline_drag();
                    if self.rollback_group_move_drag() {
                        self.after_scene_mutation();
                    }
                    if let Some(placement) = &mut self.baseline_placement {
                        placement.end_drag();
                    }
                    window.set_cursor_visible(true);
                    window.set_cursor(CursorIcon::Default);
                }
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                self.ctrl_pressed = modifiers.state().control_key();
                self.shift_pressed = modifiers.state().shift_key();
            }
            WindowEvent::KeyboardInput {
                event, is_synthetic, ..
            } => {
                // Управление обрабатывается только у активного окна;
                // синтетические повторы при возврате фокуса пропускаются.
                if !self.is_focused || is_synthetic {
                    return;
                }
                let PhysicalKey::Code(code) = event.physical_key else {
                    return;
                };
                let pressed = event.state == ElementState::Pressed;
                // При зажатом Ctrl клавиши движения камеры (WASD) не работают
                // на нажатие (отпускание пропускаем, чтобы клавиша не залипала),
                // а комбинации Ctrl+Z/Y/S/O обрабатываются первыми.
                if self.ctrl_pressed && pressed && !event.repeat {
                    match code {
                        KeyCode::KeyZ => {
                            if self.shift_pressed {
                                self.redo_hotkey();
                            } else {
                                self.undo_hotkey();
                            }
                            return;
                        }
                        KeyCode::KeyY => {
                            self.redo_hotkey();
                            return;
                        }
                        KeyCode::KeyS => {
                            self.save_scene_hotkey(self.shift_pressed);
                            return;
                        }
                        KeyCode::KeyO => {
                            self.load_scene_hotkey();
                            return;
                        }
                        _ => {}
                    }
                }
                if let Some(key) = move_key_for(code).filter(|_| !self.ctrl_pressed || !pressed) {
                    if let Some(controller) = &mut self.controller {
                        controller.set_key(key, pressed);
                    }
                } else if is_boost_key(code) {
                    if let Some(controller) = &mut self.controller {
                        controller.set_boost(pressed);
                    }
                } else if pressed {
                    match code {
                        KeyCode::KeyF
                            if let (Some(controller), Some(renderer)) =
                                (&mut self.controller, &mut self.renderer) =>
                        {
                            let (width, height) = renderer.viewport_size();
                            let aspect = if width > 0 && height > 0 {
                                width as f32 / height as f32
                            } else {
                                1.0
                            };
                            controller.frame_scene(
                                renderer.camera_mut(),
                                self.scene.bounding_radius(),
                                aspect,
                            );
                        }
                        KeyCode::KeyI => self.import_raster(),
                        KeyCode::PageDown => self.cycle_selection(1),
                        KeyCode::PageUp => self.cycle_selection(-1),
                        KeyCode::Delete => self.delete_selected_layer(),
                        code if is_opacity_toggle_key(code) && !event.repeat => {
                            self.toggle_raster_opacity();
                        }
                        KeyCode::Escape => self.handle_escape(),
                        _ => {}
                    }
                }
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Right,
                ..
            } => {
                let looking = self.is_focused && state == ElementState::Pressed;
                if let Some(controller) = &mut self.controller {
                    controller.is_looking = looking;
                }
                window.set_cursor_visible(!looking);
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Middle,
                ..
            } => {
                let panning = self.is_focused && state == ElementState::Pressed;
                if let Some(controller) = &mut self.controller {
                    controller.is_panning = panning;
                }
                window.set_cursor(if panning {
                    CursorIcon::Grabbing
                } else {
                    CursorIcon::Default
                });
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => {
                if state == ElementState::Pressed {
                    if self.is_focused {
                        if self.group_scale.is_some() {
                            self.begin_group_scale_press();
                        } else if self.begin_baseline_press() {
                            if self.baseline_placement.is_some() {
                                window.set_cursor(CursorIcon::Grabbing);
                            }
                        } else if self.begin_group_move_press()
                            || self.begin_baseline_mode_press()
                            || self.begin_raster_drag()
                        {
                            window.set_cursor(CursorIcon::Grabbing);
                        }
                    }
                } else {
                    self.end_baseline_drag();
                    self.end_baseline_mode_drag();
                    self.end_raster_drag();
                    self.end_group_move_drag();
                    let cursor = if self.baseline_placement.is_some()
                        || self.group_scale.as_ref().is_some_and(GroupScaleSession::is_pointing)
                    {
                        CursorIcon::Crosshair
                    } else {
                        CursorIcon::Default
                    };
                    window.set_cursor(cursor);
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if !self.is_focused {
                    return;
                }
                // Один шаг прокрутки — одна «линия»; пиксельные дельты
                // мышей с плавным колесом приводятся к тем же линиям.
                let lines = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(position) => (position.y / 120.0) as f32,
                };
                if lines == 0.0 {
                    return;
                }
                let cursor = self.cursor_position;
                if let (Some(controller), Some(renderer)) = (&self.controller, &mut self.renderer)
                    && let Some(distance) = cursor.and_then(|cursor| {
                        pointer_focus_distance(
                            renderer.camera(),
                            renderer.viewport_size(),
                            cursor,
                        )
                    })
                {
                    controller.apply_zoom(renderer.camera_mut(), distance, lines);
                }
            }
            WindowEvent::Resized(size) => {
                self.resize_renderer(event_loop, size.width, size.height);
                if !self.is_occluded {
                    window.request_redraw();
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                let cursor_y = position.y as f32;
                self.cursor_position = Some((position.x as f32, cursor_y));
                if !self.is_focused {
                    return;
                }
                if self.baseline_placement.as_ref().is_some_and(BaselinePlacement::is_dragging) {
                    if self.update_baseline_drag() {
                        window.request_redraw();
                    }
                } else if self.baseline_drag.is_some() {
                    if self.update_baseline_mode_drag() {
                        window.request_redraw();
                    }
                } else if self.group_move_drag.is_some() {
                    if self.update_group_move_drag() {
                        window.request_redraw();
                    }
                } else if self.raster_edit.as_ref().is_some_and(RasterEditState::is_dragging) {
                    let point = self.cursor_ground_point();
                    if self.update_raster_drag(point, cursor_y) {
                        window.request_redraw();
                    }
                }
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                let size = window.inner_size();
                self.resize_renderer(event_loop, size.width, size.height);
            }
            WindowEvent::Occluded(occluded) => {
                self.is_occluded = occluded;
                if !occluded {
                    window.request_redraw();
                }
            }
            WindowEvent::RedrawRequested => {
                self.sync_grid();
                self.sync_selection();
                self.sync_baseline_overlay();

                let Some(renderer) = &mut self.renderer else {
                    return;
                };

                let now = Instant::now();
                let dt = self
                    .last_frame
                    .map(|last| now.saturating_duration_since(last))
                    .unwrap_or(Duration::ZERO);
                self.last_frame = Some(now);
                let (width, height) = renderer.viewport_size();
                // Расстояние до точки под курсором масштабирует скорость WASD.
                let focus_distance = if width > 0 && height > 0 {
                    self.cursor_position.and_then(|cursor| {
                        pointer_focus_distance(renderer.camera(), (width, height), cursor)
                    })
                } else {
                    None
                };
                if let Some(controller) = &mut self.controller {
                    controller.set_focus_distance(focus_distance);
                    controller.update_camera(renderer.camera_mut(), dt);
                }
                if width > 0 && height > 0 {
                    let (text, marker) = diagnostics_text(
                        renderer.camera(),
                        &self.scene,
                        (width, height),
                        self.cursor_position,
                    );
                    renderer.set_marker(marker);
                    let mut title = text;
                    title.push_str(&layers_summary(&self.scene, self.selected_layer));
                    title.push_str(&status_suffix(self.status_message.as_deref()));
                    if title != self.diagnostics_text {
                        window.set_title(&title);
                        self.diagnostics_text = title;
                    }
                }

                if !should_render(self.is_occluded, renderer.is_minimized()) {
                    return;
                }

                match renderer.render() {
                    Ok(()) => window.request_redraw(),
                    Err(error) => self.fail(event_loop, error.into()),
                }
            }
            _ => {}
        }
    }

    fn device_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _device_id: DeviceId,
        event: DeviceEvent,
    ) {
        if !self.is_focused {
            return;
        }
        if let DeviceEvent::MouseMotion { delta: (dx, dy) } = event
            && let Some(controller) = &mut self.controller
        {
            if controller.is_panning {
                // Сдвиг в метрах на пиксель из проекции на расстоянии фокуса:
                // захваченная точка остаётся под курсором при любом удалении.
                if let Some(renderer) = &mut self.renderer
                    && let (Some(cursor), (width, height)) =
                        (self.cursor_position, renderer.viewport_size())
                    && width > 0
                    && height > 0
                    && let Some(distance) =
                        pointer_focus_distance(renderer.camera(), (width, height), cursor)
                {
                    let world_per_pixel =
                        distance * 2.0 * (FOV_Y_RADIANS * 0.5).tan() / height as f32;
                    controller.pan(renderer.camera_mut(), dx as f32, dy as f32, world_per_pixel);
                }
            } else {
                controller.look(dx as f32, dy as f32);
            }
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    const VIEWPORT: (u32, u32) = (1280, 720);
    const ASPECT: f32 = 16.0 / 9.0;

    /// Камера общего вида на всю сцену, как при запуске приложения.
    fn overview_camera(scene: &SceneDocument) -> Camera {
        Camera::framing(glam::Vec3::ZERO, scene.bounding_radius(), ASPECT)
    }

    #[test]
    fn rendering_runs_only_when_visible_and_not_minimized() {
        assert!(should_render(false, false));
        assert!(!should_render(true, false));
        assert!(!should_render(false, true));
        assert!(!should_render(true, true));
    }

    #[test]
    fn window_attributes_use_expected_title_and_initial_size() {
        let attributes = window_attributes(None);
        assert_eq!(attributes.title, WINDOW_TITLE);
        assert!(attributes.resizable);
        assert_eq!(
            attributes.inner_size,
            Some(winit::dpi::Size::Logical(LogicalSize::new(
                f64::from(INITIAL_WIDTH),
                f64::from(INITIAL_HEIGHT),
            )))
        );
        assert_eq!(attributes.position, None);
    }

    #[test]
    fn window_attributes_apply_scene_geometry() {
        let geometry = SceneWindowGeometry {
            x: 380,
            y: 0,
            width: 1540,
            height: 1040,
        };
        let attributes = window_attributes(Some(geometry));
        assert_eq!(attributes.title, WINDOW_TITLE);
        let Some(winit::dpi::Position::Physical(position)) = attributes.position else {
            panic!("ожидается физическая позиция окна: {:?}", attributes.position);
        };
        assert_eq!((position.x, position.y), (380, 0));
        let Some(winit::dpi::Size::Physical(size)) = attributes.inner_size else {
            panic!("ожидается физический размер окна: {:?}", attributes.inner_size);
        };
        assert_eq!((size.width, size.height), (1540, 1040));
    }

    #[test]
    fn app_error_wraps_render_error_with_context() {
        let error = AppError::from(RenderError::AdapterNotFound);
        let message = error.to_string();
        assert!(message.starts_with("Ошибка графики:"));
        assert!(message.contains("графическое устройство"));
    }

    #[test]
    fn layers_summary_lists_names_and_marks_selection() {
        let mut scene = SceneDocument::new();
        assert_eq!(layers_summary(&scene, None), "");
        scene.add_raster_layer(RasterLayer::new(
            "орто".to_owned(),
            std::path::Path::new("a.png").to_path_buf(),
            100,
            100,
        ));
        scene.add_raster_layer(RasterLayer::new(
            "карта".to_owned(),
            std::path::Path::new("b.jpg").to_path_buf(),
            100,
            100,
        ));
        let summary = layers_summary(&scene, None);
        assert!(summary.starts_with(" | слои: "));
        assert!(summary.contains("1. орто"));
        assert!(summary.contains("2. карта"));
        assert!(!summary.contains('['));
        let selected = layers_summary(&scene, Some(1));
        assert!(selected.contains("[2. карта]"), "выбор не выделен: {selected}");
        assert!(selected.contains("1. орто,"));
    }

    #[test]
    fn status_suffix_wraps_message_only_when_present() {
        assert_eq!(status_suffix(None), "");
        assert_eq!(status_suffix(Some("битый файл")), " | ⚠ битый файл");
    }

    #[test]
    fn cycle_selection_walks_layers_in_a_ring() {
        let mut app = App::default();
        // Пустой список: выбор не появляется.
        app.cycle_selection(1);
        assert_eq!(app.selected_layer, None);
        for name in ["а", "б", "в"] {
            app.scene.add_raster_layer(RasterLayer::new(
                name.to_owned(),
                std::path::Path::new("x.png").to_path_buf(),
                10,
                10,
            ));
        }
        app.cycle_selection(1);
        assert_eq!(app.selected_layer, Some(0));
        app.cycle_selection(1);
        assert_eq!(app.selected_layer, Some(1));
        app.cycle_selection(-1);
        assert_eq!(app.selected_layer, Some(0));
        // Шаг назад с нуля уходит в конец списка.
        app.cycle_selection(-1);
        assert_eq!(app.selected_layer, Some(2));
        // Шаг вперёд с конца — в начало.
        app.cycle_selection(1);
        assert_eq!(app.selected_layer, Some(0));
    }

    #[test]
    fn delete_selected_layer_shifts_selection_and_clears_when_empty() {
        let mut app = App::default();
        // Без выбора — ничего не происходит.
        app.delete_selected_layer();
        assert!(app.scene.raster_layers.is_empty());
        for name in ["а", "б", "в"] {
            app.scene.add_raster_layer(RasterLayer::new(
                name.to_owned(),
                std::path::Path::new("x.png").to_path_buf(),
                10,
                10,
            ));
        }
        app.selected_layer = Some(2);
        app.delete_selected_layer();
        assert_eq!(app.scene.raster_layers.len(), 2);
        // Выбор остался на последнем месте (бывший «в» ушёл, теперь там «б»).
        assert_eq!(app.selected_layer, Some(1));
        assert_eq!(app.scene.raster_layers[1].name, "б");
        app.selected_layer = Some(0);
        app.delete_selected_layer();
        assert_eq!(app.scene.raster_layers.len(), 1);
        // Выбор сдвинулся на оставшийся слой.
        assert_eq!(app.selected_layer, Some(0));
        app.delete_selected_layer();
        assert!(app.scene.raster_layers.is_empty());
        assert_eq!(app.selected_layer, None);
    }

    /// Отправляет команду панели в `run_panel_command` и забирает ответ.
    fn run_panel(
        app: &mut App,
        command: fn(std::sync::mpsc::Sender<PanelReply>) -> EngineCommand,
    ) -> PanelReply {
        let (tx, rx) = std::sync::mpsc::channel();
        app.run_panel_command(command(tx));
        rx.recv().expect("ответ на команду панели")
    }

    #[test]
    fn panel_import_without_scene_window_reports_error() {
        let mut app = App::default();
        let error = run_panel(&mut app, |reply| EngineCommand::ImportRaster { reply })
            .expect_err("без окна сцены импорт невозможен");
        assert_eq!(error, PanelError::NoSceneWindow);
    }

    #[test]
    fn panel_select_validates_index_and_updates_selection() {
        let mut app = App::default();
        for name in ["а", "б"] {
            app.scene.add_raster_layer(RasterLayer::new(
                name.to_owned(),
                std::path::Path::new("x.png").to_path_buf(),
                10,
                10,
            ));
        }
        let snapshot = run_panel(&mut app, |reply| EngineCommand::SelectRaster {
            index: Some(1),
            reply,
        })
        .expect("выбор валидного слоя успешен");
        assert_eq!(snapshot.selected, Some(1));
        assert_eq!(app.selected_layer, Some(1));

        let error = run_panel(&mut app, |reply| EngineCommand::SelectRaster {
            index: Some(5),
            reply,
        })
        .expect_err("индекс вне списка отклонён");
        assert_eq!(error, PanelError::InvalidLayerIndex { index: 5 });
        // Отклонённая команда выбор не меняет.
        assert_eq!(app.selected_layer, Some(1));

        let snapshot = run_panel(&mut app, |reply| EngineCommand::SelectRaster {
            index: None,
            reply,
        })
        .expect("сброс выбора успешен");
        assert_eq!(snapshot.selected, None);
    }

    #[test]
    fn panel_delete_removes_layer_and_shifts_selection() {
        let mut app = App::default();
        for name in ["а", "б", "в"] {
            app.scene.add_raster_layer(RasterLayer::new(
                name.to_owned(),
                std::path::Path::new("x.png").to_path_buf(),
                10,
                10,
            ));
        }
        app.selected_layer = Some(2);
        let snapshot = run_panel(&mut app, |reply| EngineCommand::DeleteRaster { index: 1, reply })
            .expect("удаление успешно");
        assert_eq!(snapshot.layers.len(), 2);
        // В списке панели сверху — верхний на сцене («в»), внутри index = 1.
        assert_eq!(snapshot.layers[0].name, "в");
        assert_eq!(snapshot.layers[0].index, 1);
        assert_eq!(snapshot.layers[1].name, "а");
        assert_eq!(snapshot.layers[1].index, 0);
        // Выбранный «в» сдвинулся с индекса 2 на 1.
        assert_eq!(snapshot.selected, Some(1));
        assert_eq!(app.scene.raster_layers.len(), 2);

        let error = run_panel(&mut app, |reply| EngineCommand::DeleteRaster { index: 9, reply })
            .expect_err("индекс вне списка отклонён");
        assert_eq!(error, PanelError::InvalidLayerIndex { index: 9 });
        assert_eq!(app.scene.raster_layers.len(), 2, "отклонённая команда документ не меняет");
    }

    #[test]
    fn panel_snapshot_reports_current_document() {
        let mut app = App::default();
        let snapshot = run_panel(&mut app, |reply| EngineCommand::RequestSnapshot { reply })
            .expect("снимок без окна сцены допустим");
        assert!(snapshot.layers.is_empty());

        app.scene.add_raster_layer(RasterLayer::new(
            "орто".to_owned(),
            std::path::Path::new("o.png").to_path_buf(),
            100,
            100,
        ));
        let snapshot = run_panel(&mut app, |reply| EngineCommand::RequestSnapshot { reply })
            .expect("снимок без окна сцены допустим");
        assert_eq!(snapshot.layers.len(), 1);
        assert_eq!(snapshot.layers[0].name, "орто");
    }

    #[test]
    fn panel_command_emits_scene_changed_snapshot() {
        let events: Arc<Mutex<Vec<EngineEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let captured = Arc::clone(&events);
        let mut app = App::with_event_sink(Arc::new(move |event| {
            captured.lock().expect("блокировка событий").push(event);
        }));
        app.scene.add_raster_layer(RasterLayer::new(
            "а".to_owned(),
            std::path::Path::new("a.png").to_path_buf(),
            10,
            10,
        ));

        let reply = run_panel(&mut app, |reply| EngineCommand::SelectRaster {
            index: Some(0),
            reply,
        });
        assert!(reply.is_ok());

        let events = events.lock().expect("блокировка событий");
        assert_eq!(events.len(), 1);
        let EngineEvent::SceneChanged(snapshot) = &events[0] else {
            panic!("ожидается SceneChanged, получено {:?}", events[0]);
        };
        assert_eq!(snapshot.selected, Some(0));
        assert_eq!(snapshot.layers.len(), 1);
    }

    #[test]
    fn panel_visibility_commands_update_scene_and_return_snapshot() {
        let events: Arc<Mutex<Vec<EngineEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let captured = Arc::clone(&events);
        let mut app = App::with_event_sink(Arc::new(move |event| {
            captured.lock().expect("блокировка событий").push(event);
        }));
        assert!(app.scene.show_surface && app.scene.show_grid);

        let snapshot = run_panel(&mut app, |reply| EngineCommand::SetSurfaceVisible {
            visible: false,
            reply,
        })
        .expect("команда видимости поверхности выполняется без окна");
        assert!(!snapshot.show_surface);
        assert!(snapshot.show_grid);
        assert!(!app.scene.show_surface);

        let snapshot = run_panel(&mut app, |reply| EngineCommand::SetGridVisible {
            visible: false,
            reply,
        })
        .expect("команда видимости сетки выполняется без окна");
        assert!(!snapshot.show_surface);
        assert!(!snapshot.show_grid);

        let snapshot = run_panel(&mut app, |reply| EngineCommand::SetSurfaceVisible {
            visible: true,
            reply,
        })
        .expect("повторное включение возвращает true");
        assert!(snapshot.show_surface);
        assert!(app.scene.show_surface);
        assert!(!app.scene.show_grid);

        let events = events.lock().expect("блокировка событий");
        assert_eq!(events.len(), 3, "каждое изменение видимости шлёт SceneChanged");
        assert!(matches!(
            &events[0],
            EngineEvent::SceneChanged(s) if !s.show_surface && s.show_grid
        ));
        assert!(matches!(
            &events[1],
            EngineEvent::SceneChanged(s) if !s.show_surface && !s.show_grid
        ));
        assert!(matches!(
            &events[2],
            EngineEvent::SceneChanged(s) if s.show_surface && !s.show_grid
        ));
    }

    #[test]
    fn panel_raster_visibility_keeps_layers_and_selection_and_preserves_individual_flags() {
        let events: Arc<Mutex<Vec<EngineEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let captured = Arc::clone(&events);
        let mut app = App::with_event_sink(Arc::new(move |event| {
            captured.lock().expect("блокировка событий").push(event);
        }));
        for name in ["а", "б"] {
            app.scene.add_raster_layer(RasterLayer::new(
                name.to_owned(),
                std::path::Path::new("x.png").to_path_buf(),
                10,
                10,
            ));
        }
        app.selected_layer = Some(1);

        // Скрываем первый растр его галочкой.
        let snapshot = run_panel(&mut app, |reply| EngineCommand::SetRasterVisible {
            index: 0,
            visible: false,
            reply,
        })
        .expect("видимость существующего слоя меняется");
        assert!(snapshot.show_rasters);
        // Слой 0 документа — вторая строка списка панели.
        assert!(snapshot.layers[0].visible);
        assert_eq!(snapshot.layers[0].index, 1);
        assert!(!snapshot.layers[1].visible);
        assert_eq!(snapshot.layers[1].index, 0);
        assert_eq!(snapshot.layers.len(), 2);
        assert_eq!(snapshot.selected, Some(1));
        assert!(!app.scene.raster_layers[0].visible);

        // Общая галочка скрывает все, но индивидуальные галочки не сбрасывает.
        let snapshot = run_panel(&mut app, |reply| EngineCommand::SetRastersVisible {
            visible: false,
            reply,
        })
        .expect("общая видимость меняется");
        assert!(!snapshot.show_rasters);
        assert!(!app.scene.show_rasters);
        assert!(snapshot.layers[0].visible);
        assert!(!snapshot.layers[1].visible);
        assert!(!app.scene.is_raster_layer_drawn(0));
        assert!(!app.scene.is_raster_layer_drawn(1));
        assert_eq!(snapshot.layers.len(), 2);
        assert_eq!(snapshot.selected, Some(1));

        // Возврат общей галочки возвращает только индивидуально включённые.
        let snapshot = run_panel(&mut app, |reply| EngineCommand::SetRastersVisible {
            visible: true,
            reply,
        })
        .expect("общая видимость возвращается");
        assert!(snapshot.show_rasters);
        assert!(app.scene.is_raster_layer_drawn(1));
        assert!(!app.scene.is_raster_layer_drawn(0));

        // Неверный индекс: ошибка, документ и выбор неизменны, событие не шлётся.
        let error = run_panel(&mut app, |reply| EngineCommand::SetRasterVisible {
            index: 7,
            visible: false,
            reply,
        })
        .expect_err("индекс вне списка отклонён");
        assert_eq!(error, PanelError::InvalidLayerIndex { index: 7 });
        assert_eq!(app.scene.raster_layers.len(), 2);
        assert_eq!(app.selected_layer, Some(1));

        let events = events.lock().expect("блокировка событий");
        assert_eq!(events.len(), 3, "три успешные команды шлют ровно три SceneChanged");
    }

    fn add_test_layers(app: &mut App, names: &[&str]) {
        for name in names {
            app.scene.add_raster_layer(RasterLayer::new(
                (*name).to_owned(),
                std::path::Path::new("x.png").to_path_buf(),
                100,
                50,
            ));
        }
    }

    #[test]
    fn edit_mode_command_toggles_selects_target_and_validates_index() {
        let mut app = App::default();
        add_test_layers(&mut app, &["низ", "верх"]);
        app.selected_layer = Some(0);

        let snapshot = run_panel(&mut app, |reply| EngineCommand::SetRasterEditMode {
            kind: RasterEditKind::Move,
            index: Some(1),
            reply,
        })
        .expect("включение режима успешно");
        assert_eq!(
            snapshot.edit_mode,
            Some(RasterEditModeDto { kind: RasterEditKind::Move, layer: 1 })
        );
        assert_eq!(snapshot.selected, Some(1), "включение режима выбирает слой");
        assert_eq!(snapshot.layers[0].index, 1, "верхний слой — первой строкой панели");

        let snapshot = run_panel(&mut app, |reply| EngineCommand::SetRasterEditMode {
            kind: RasterEditKind::Move,
            index: None,
            reply,
        })
        .expect("выключение режима успешно");
        assert_eq!(snapshot.edit_mode, None);
        assert_eq!(snapshot.selected, Some(1), "выход из режима сохраняет выбор");

        let error = run_panel(&mut app, |reply| EngineCommand::SetRasterEditMode {
            kind: RasterEditKind::Move,
            index: Some(9),
            reply,
        })
        .expect_err("индекс вне документа отклонён");
        assert_eq!(error, PanelError::InvalidLayerIndex { index: 9 });
        assert_eq!(app.raster_edit, None);
    }

    #[test]
    fn edit_mode_rejected_for_hidden_layer_and_reset_when_target_hidden() {
        let mut app = App::default();
        add_test_layers(&mut app, &["а", "б"]);
        run_panel(&mut app, |reply| EngineCommand::SetRasterVisible {
            index: 1,
            visible: false,
            reply,
        })
        .unwrap();
        let error = run_panel(&mut app, |reply| EngineCommand::SetRasterEditMode {
            kind: RasterEditKind::Move,
            index: Some(1),
            reply,
        })
        .expect_err("скрытый слой нельзя перемещать");
        assert_eq!(error, PanelError::LayerNotVisible { index: 1 });
        assert_eq!(app.raster_edit, None);

        // Включаем режим на видимом слое 0, затем скрываем его или общий слой.
        run_panel(&mut app, |reply| EngineCommand::SetRasterEditMode {
            kind: RasterEditKind::Move,
            index: Some(0),
            reply,
        })
        .unwrap();
        let snapshot = run_panel(&mut app, |reply| EngineCommand::SetRasterVisible {
            index: 0,
            visible: false,
            reply,
        })
        .unwrap();
        assert_eq!(snapshot.edit_mode, None, "скрытие целевого слоя сбрасывает режим");

        run_panel(&mut app, |reply| EngineCommand::SetRasterVisible {
            index: 0,
            visible: true,
            reply,
        })
        .unwrap();
        run_panel(&mut app, |reply| EngineCommand::SetRasterEditMode {
            kind: RasterEditKind::Move,
            index: Some(0),
            reply,
        })
        .unwrap();
        let snapshot = run_panel(&mut app, |reply| EngineCommand::SetRastersVisible {
            visible: false,
            reply,
        })
        .unwrap();
        assert_eq!(snapshot.edit_mode, None, "общая видимость также сбрасывает режим");
    }

    #[test]
    fn move_drag_moves_only_target_on_xy_keeps_z0_and_survives_exit_and_focus_loss() {
        let mut app = App::default();
        add_test_layers(&mut app, &["низ", "верх"]);
        run_panel(&mut app, |reply| EngineCommand::SetRasterEditMode {
            kind: RasterEditKind::Move,
            index: Some(1),
            reply,
        })
        .unwrap();

        let before_first = app.scene.raster_layers[0].bounds;
        // Клик мимо картинки: центр слоя в (0,0), полуразмеры (500, 250).
        let layer_for_hit = app.scene.raster_layers[1].clone();
        assert!(!layer_for_hit.contains_point(glam::Vec2::new(900.0, 0.0)));
        let mut edit = app.raster_edit.take().unwrap();
        let miss = DragStart { point: glam::Vec2::new(900.0, 0.0), cursor_y: 0.0, viewport_height: 720.0 };
        let hit = DragStart { point: glam::Vec2::new(300.0, 100.0), cursor_y: 0.0, viewport_height: 720.0 };
        assert!(!edit.begin_drag(&layer_for_hit, miss));
        assert!(edit.begin_drag(&layer_for_hit, hit));
        app.raster_edit = Some(edit);

        // Ведём слой на (450, 250): сдвиг (+150, +150).
        assert!(app.update_raster_drag(Some(glam::Vec2::new(450.0, 250.0)), 0.0));
        let target = &app.scene.raster_layers[1];
        assert!((target.center() - glam::Vec2::new(150.0, 150.0)).length() < 1e-4);
        for corner in target.quad_corners() {
            assert_eq!(corner.z, SURFACE_Z);
        }
        assert_eq!(app.scene.raster_layers[0].bounds, before_first, "чужой слой не сдвинулся");
        assert_eq!(app.scene.raster_layers.len(), 2, "число слоёв при переносе не меняется");

        // Потеря фокуса сбрасывает жест, но режим остаётся активным.
        app.cancel_raster_drag();
        assert!(!app.update_raster_drag(Some(glam::Vec2::new(800.0, 800.0)), 0.0));
        assert!(app.raster_edit.is_some());
        assert_eq!(app.scene.raster_layers[1].center(), glam::Vec2::new(150.0, 150.0));

        // Новый захват (теперь в новом месте) и выход по Esc: позиция и выбор сохраняются.
        let layer = app.scene.raster_layers[1].clone();
        let center_press = DragStart { point: layer.center(), cursor_y: 0.0, viewport_height: 720.0 };
        assert!(app.raster_edit.as_mut().unwrap().begin_drag(&layer, center_press));
        assert!(app.update_raster_drag(Some(glam::Vec2::new(250.0, 150.0)), 0.0));
        app.exit_raster_edit_mode(); // путь клавиши Escape
        assert_eq!(app.raster_edit, None);
        assert_eq!(app.selected_layer, Some(1));
        assert_eq!(app.scene.raster_layers[1].center(), glam::Vec2::new(250.0, 150.0));
    }

    #[test]
    fn deleting_target_or_earlier_layer_updates_edit_mode_correctly() {
        let mut app = App::default();
        add_test_layers(&mut app, &["а", "б", "в"]);
        run_panel(&mut app, |reply| EngineCommand::SetRasterEditMode {
            kind: RasterEditKind::Move,
            index: Some(2),
            reply,
        })
        .unwrap();

        // Удаление слоя ниже целевого сдвигает индекс цели вверх по списку.
        let snapshot = run_panel(&mut app, |reply| EngineCommand::DeleteRaster { index: 0, reply })
            .expect("удаление нижнего слоя успешно");
        assert_eq!(
            snapshot.edit_mode,
            Some(RasterEditModeDto { kind: RasterEditKind::Move, layer: 1 })
        );

        // Удаление самого целевого слоя выключает режим.
        let snapshot = run_panel(&mut app, |reply| EngineCommand::DeleteRaster { index: 1, reply })
            .expect("удаление целевого слоя успешно");
        assert_eq!(snapshot.edit_mode, None);
        assert_eq!(snapshot.layers.len(), 1);
    }

    fn layer_names_in_draw_order(app: &App) -> Vec<&str> {
        app.scene.raster_layers.iter().map(|l| l.name.as_str()).collect()
    }

    #[test]
    fn move_layer_command_reorders_draw_order_and_panel_top_first() {
        let mut app = App::default();
        add_test_layers(&mut app, &["низ", "середина", "верх"]);

        // Поднимаем «низ» (индекс документа 0) на одну позицию выше.
        let snapshot = run_panel(&mut app, |reply| EngineCommand::MoveRasterLayer {
            index: 0,
            up: true,
            reply,
        })
        .expect("перестановка вверх успешна");
        // Порядок отрисовки — снизу вверх по raster_layers (индекс 0 рисуется первым).
        assert_eq!(layer_names_in_draw_order(&app), ["середина", "низ", "верх"]);
        // В панели первой строкой — верхний на сцене («верх»), последней — нижний.
        let panel_names: Vec<&str> = snapshot.layers.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(panel_names, ["верх", "низ", "середина"]);
        assert_eq!(
            snapshot.layers.iter().map(|l| l.index).collect::<Vec<_>>(),
            [2, 1, 0],
            "index в DTO остаётся индексом документа/GPU"
        );
        for (position, dto) in snapshot.layers.iter().enumerate() {
            assert_eq!(dto.index, app.scene.raster_layers.len() - 1 - position);
            assert_eq!(dto.name, app.scene.raster_layers[dto.index].name);
        }

        // Опускаем слой 1 («низ») обратно вниз.
        let snapshot = run_panel(&mut app, |reply| EngineCommand::MoveRasterLayer {
            index: 1,
            up: false,
            reply,
        })
        .expect("перестановка вниз успешна");
        assert_eq!(layer_names_in_draw_order(&app), ["низ", "середина", "верх"]);
        let panel_names: Vec<&str> = snapshot.layers.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(panel_names, ["верх", "середина", "низ"]);
    }

    #[test]
    fn move_layer_keeps_selection_edit_target_and_visibility_on_same_layer() {
        let mut app = App::default();
        add_test_layers(&mut app, &["а", "б", "в", "г"]);
        app.scene.raster_layers[1].visible = false;
        app.scene.raster_layers[1].set_opacity(0.4);
        app.scene.show_rasters = true;

        // Режим редактирования на «в» (индекс 2), выбор отдельно на «г» (индекс 3).
        run_panel(&mut app, |reply| EngineCommand::SetRasterEditMode {
            kind: RasterEditKind::Move,
            index: Some(2),
            reply,
        })
        .unwrap();
        run_panel(&mut app, |reply| EngineCommand::SelectRaster {
            index: Some(3),
            reply,
        })
        .unwrap();

        // Перестановка скрытого слоя «б» (1) вверх меняет местами «б» и «в».
        let snapshot = run_panel(&mut app, |reply| EngineCommand::MoveRasterLayer {
            index: 1,
            up: true,
            reply,
        })
        .expect("перестановка успешна");
        assert_eq!(layer_names_in_draw_order(&app), ["а", "в", "б", "г"]);
        // Выбор остался на слое «г» (его индекс не менялся).
        assert_eq!(snapshot.selected, Some(3));
        assert_eq!(app.scene.raster_layers[3].name, "г");
        // Цель режима редактирования следует за слоем «в» на индекс 1.
        assert_eq!(
            snapshot.edit_mode,
            Some(RasterEditModeDto { kind: RasterEditKind::Move, layer: 1 })
        );
        // Индивидуальная видимость и прозрачность переехали вместе со слоем «б».
        let hidden_dto = snapshot.layers.iter().find(|l| l.name == "б").unwrap();
        assert!(!hidden_dto.visible);
        assert_eq!(hidden_dto.index, 2);
        assert!((hidden_dto.opacity - 0.4).abs() < 1e-6);
        assert!(!app.scene.raster_layers[2].visible);
        assert!(snapshot.show_rasters);
        // Рамка выделения указывает на выбранный индекс 3.
        assert_eq!(app.selection_state.map(|state| state.0), Some(3));

        // Перестановка выбранного слоя «г» (3) вниз обменивает его с «б» (2).
        let snapshot = run_panel(&mut app, |reply| EngineCommand::MoveRasterLayer {
            index: 3,
            up: false,
            reply,
        })
        .expect("перестановка выбранного вниз успешна");
        assert_eq!(layer_names_in_draw_order(&app), ["а", "в", "г", "б"]);
        assert_eq!(snapshot.selected, Some(2), "выбор остался на том же слое «г»");
        assert_eq!(app.scene.raster_layers[2].name, "г");
        assert_eq!(app.selection_state.map(|state| state.0), Some(2));
        assert_eq!(
            snapshot.edit_mode,
            Some(RasterEditModeDto { kind: RasterEditKind::Move, layer: 1 }),
            "цель режима на индексе 1 перестановкой 2↔3 не затронута"
        );
    }

    #[test]
    fn move_layer_boundaries_and_invalid_index_keep_document_unchanged() {
        let events: Arc<Mutex<Vec<EngineEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let captured = Arc::clone(&events);
        let mut app = App::with_event_sink(Arc::new(move |event| {
            captured.lock().expect("блокировка событий").push(event);
        }));
        add_test_layers(&mut app, &["низ", "верх"]);
        app.selected_layer = Some(1);
        app.selection_state = Some((
            1,
            app.scene.raster_layers[1].bounds,
            app.scene.raster_layers[1].rotation,
        ));

        // «↑» на верхнем на сцене слое (первая строка панели): игнор с текущим снимком.
        let snapshot = run_panel(&mut app, |reply| EngineCommand::MoveRasterLayer {
            index: 1,
            up: true,
            reply,
        })
        .expect("граница списка — не ошибка");
        assert_eq!(layer_names_in_draw_order(&app), ["низ", "верх"]);
        assert_eq!(snapshot.selected, Some(1));

        // «↓» на нижнем на сцене слое (последняя строка панели): тоже игнор.
        let snapshot = run_panel(&mut app, |reply| EngineCommand::MoveRasterLayer {
            index: 0,
            up: false,
            reply,
        })
        .expect("нижняя граница — не ошибка");
        assert_eq!(layer_names_in_draw_order(&app), ["низ", "верх"]);
        assert_eq!(snapshot.selected, Some(1));

        // Индекс вне списка — ошибка без изменения документа и выбора.
        let error = run_panel(&mut app, |reply| EngineCommand::MoveRasterLayer {
            index: 9,
            up: true,
            reply,
        })
        .expect_err("индекс вне списка отклонён");
        assert_eq!(error, PanelError::InvalidLayerIndex { index: 9 });
        assert_eq!(layer_names_in_draw_order(&app), ["низ", "верх"]);
        assert_eq!(app.selected_layer, Some(1));

        // На границах команды проходят как успешные снимки, ошибка события не шлёт.
        let events = events.lock().expect("блокировка событий");
        assert_eq!(events.len(), 2, "только две Ok-команды шлют SceneChanged");
    }

    #[test]
    fn move_layer_rolls_back_unfinished_rotation_gesture_before_reorder() {
        let mut app = App::default();
        add_test_layers(&mut app, &["а", "б"]);
        app.scene.raster_layers[0].rotation = 10f32.to_radians();
        run_panel(&mut app, |reply| EngineCommand::SetRasterEditMode {
            kind: RasterEditKind::Rotate,
            index: Some(0),
            reply,
        })
        .unwrap();

        let layer = app.scene.raster_layers[0].clone();
        let start = DragStart { point: layer.center(), cursor_y: 500.0, viewport_height: 720.0 };
        assert!(app.raster_edit.as_mut().unwrap().begin_drag(&layer, start));
        assert!(app.update_raster_drag(None, 100.0));
        assert!(app.raster_edit.as_ref().unwrap().is_dragging());
        assert!((app.scene.raster_layers[0].rotation.to_degrees() - 10.0).abs() > 1.0);

        // Перестановка откатывает незавершённый жест и ведёт режим за слоем.
        let snapshot = run_panel(&mut app, |reply| EngineCommand::MoveRasterLayer {
            index: 0,
            up: true,
            reply,
        })
        .expect("перестановка во время жеста успешна");
        assert_eq!(layer_names_in_draw_order(&app), ["б", "а"]);
        assert!((app.scene.raster_layers[1].rotation.to_degrees() - 10.0).abs() < 1e-3);
        assert_eq!(
            snapshot.edit_mode,
            Some(RasterEditModeDto { kind: RasterEditKind::Rotate, layer: 1 })
        );
        assert!(!app.raster_edit.as_ref().unwrap().is_dragging());
    }

    #[test]
    fn pointer_ground_point_reaches_beyond_scene_bounds_and_z0() {
        let scene = SceneDocument::new();
        let camera = overview_camera(&scene);
        // Левый верхний угол кадра обзора — за пределами сцены, но точка XY
        // на плоскости Z = 0 всё равно вычисляется.
        let point = pointer_ground_point(&camera, VIEWPORT, (0.0, 0.0))
            .expect("луч пересекает плоскость");
        assert!(!scene.contains_xy(point.extend(SURFACE_Z)));
        assert_eq!(pointer_ground_point(&camera, (0, 0), (0.0, 0.0)), None);
    }

    #[test]
    fn rotate_and_move_modes_are_mutually_exclusive_and_tracked_in_snapshot() {
        let mut app = App::default();
        add_test_layers(&mut app, &["низ", "верх"]);

        let snapshot = run_panel(&mut app, |reply| EngineCommand::SetRasterEditMode {
            kind: RasterEditKind::Move,
            index: Some(0),
            reply,
        })
        .unwrap();
        assert_eq!(
            snapshot.edit_mode,
            Some(RasterEditModeDto { kind: RasterEditKind::Move, layer: 0 })
        );

        // Включение «Поворот» заменяет «Перемещение» (и на другом слое — тем более).
        let snapshot = run_panel(&mut app, |reply| EngineCommand::SetRasterEditMode {
            kind: RasterEditKind::Rotate,
            index: Some(1),
            reply,
        })
        .unwrap();
        assert_eq!(
            snapshot.edit_mode,
            Some(RasterEditModeDto { kind: RasterEditKind::Rotate, layer: 1 })
        );
        assert_eq!(snapshot.selected, Some(1));
        assert_eq!(app.raster_edit.as_ref().map(|e| e.kind), Some(RasterEditKind::Rotate));

        // Повторное включение «Перемещение» возвращает Move — одновременно
        // активен только один инструмент.
        let snapshot = run_panel(&mut app, |reply| EngineCommand::SetRasterEditMode {
            kind: RasterEditKind::Move,
            index: Some(1),
            reply,
        })
        .unwrap();
        assert_eq!(
            snapshot.edit_mode,
            Some(RasterEditModeDto { kind: RasterEditKind::Move, layer: 1 })
        );
    }

    #[test]
    fn rotate_drag_release_fixes_angle_esc_rolls_back_and_updates_snapshot() {
        let mut app = App::default();
        add_test_layers(&mut app, &["а"]);
        app.scene.raster_layers[0].rotation = 10f32.to_radians();

        run_panel(&mut app, |reply| EngineCommand::SetRasterEditMode {
            kind: RasterEditKind::Rotate,
            index: Some(0),
            reply,
        })
        .unwrap();

        // Жест 1: захват на картинке, сдвиг вверх на полвьюпорта (720 / 2 = 360 px) = +22.5°.
        let start = DragStart {
            point: glam::Vec2::new(20.0, 5.0),
            cursor_y: 600.0,
            viewport_height: 720.0,
        };
        let layer = app.scene.raster_layers[0].clone();
        assert!(app.raster_edit.as_mut().unwrap().begin_drag(&layer, start));
        // Повороту не нужна точка плоскости (None): работает даже у горизонта.
        assert!(app.update_raster_drag(None, 600.0 - 360.0));
        let rotated = app.scene.raster_layers[0].rotation.to_degrees();
        assert!((rotated - 32.5).abs() < 1e-3, "угол после жеста: {rotated}");
        // Поворот идёт вокруг центра слоя и на Z = 0.
        assert_eq!(app.scene.raster_layers[0].center(), layer.center());
        for corner in app.scene.raster_layers[0].quad_corners() {
            assert_eq!(corner.z, SURFACE_Z);
        }

        // Отпускание кнопки фиксирует угол и шлёт снимок с новым углом.
        assert!(app.end_raster_drag());
        assert!(!app.end_raster_drag(), "повторное отпускание — пустое");
        assert!((app.scene.raster_layers[0].rotation.to_degrees() - 32.5).abs() < 1e-3);
        assert_eq!(app.snapshot().layers[0].rotation, app.scene.raster_layers[0].rotation_degrees());

        // Жест 2 отменяется Esc: угол откатывается к 32.5°, режим выключается,
        // а панель получает событие SceneChanged с откатанным углом.
        let events: Arc<Mutex<Vec<EngineEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let captured = Arc::clone(&events);
        app.event_sink = Some(Arc::new(move |event| {
            captured.lock().expect("блокировка событий").push(event);
        }));
        let layer = app.scene.raster_layers[0].clone();
        let before_esc = DragStart { point: glam::Vec2::ZERO, cursor_y: 200.0, viewport_height: 720.0 };
        assert!(app.raster_edit.as_mut().unwrap().begin_drag(&layer, before_esc));
        assert!(app.update_raster_drag(None, 600.0)); // вниз на 400 px -> -25°
        app.exit_raster_edit_mode(); // путь клавиши Escape
        assert!(app.raster_edit.is_none());
        assert!((app.scene.raster_layers[0].rotation.to_degrees() - 32.5).abs() < 1e-3);
        {
            let events = events.lock().expect("блокировка событий");
            let Some(EngineEvent::SceneChanged(snapshot)) = events.last() else {
                panic!("после Esc должно быть событие SceneChanged");
            };
            assert_eq!(snapshot.edit_mode, None);
            assert!(
                (snapshot.layers[0].rotation - 32.5).abs() < 1e-3,
                "угол в снимке: {}",
                snapshot.layers[0].rotation
            );
        }

        // Жест 3 (снова включаем «Поворот»): потеря фокуса откатывает угол,
        // но сам режим остаётся включённым.
        run_panel(&mut app, |reply| EngineCommand::SetRasterEditMode {
            kind: RasterEditKind::Rotate,
            index: Some(0),
            reply,
        })
        .unwrap();
        let layer = app.scene.raster_layers[0].clone();
        let up_press = DragStart { point: glam::Vec2::ZERO, cursor_y: 560.0, viewport_height: 720.0 };
        assert!(app.raster_edit.as_mut().unwrap().begin_drag(&layer, up_press));
        assert!(app.update_raster_drag(None, 200.0)); // вверх на 360 px -> +22.5°
        assert!((app.scene.raster_layers[0].rotation.to_degrees() - 55.0).abs() < 1e-3);
        app.cancel_raster_drag(); // путь потери фокуса
        assert!(!app.raster_edit.as_ref().unwrap().is_dragging());
        assert!(app.raster_edit.is_some(), "потеря фокуса не выключает режим");
        assert!((app.scene.raster_layers[0].rotation.to_degrees() - 32.5).abs() < 1e-3);
    }

    #[test]
    fn scale_mode_switches_from_panel_and_scales_uniformly_with_rollback() {
        let mut app = App::default();
        add_test_layers(&mut app, &["а", "б"]);
        app.scene.raster_layers[1].bounds = Rect::new(100.0, 200.0, 180.0, 240.0); // 80×40, центр (140, 220)

        let snapshot = run_panel(&mut app, |reply| EngineCommand::SetRasterEditMode {
            kind: RasterEditKind::Scale,
            index: Some(1),
            reply,
        })
        .unwrap();
        assert_eq!(
            snapshot.edit_mode,
            Some(RasterEditModeDto { kind: RasterEditKind::Scale, layer: 1 })
        );
        assert_eq!(snapshot.selected, Some(1));

        // Вся высота вьюпорта вверх (720 из 720) = +50%: 80×40 -> 120×60.
        let other_half = app.scene.raster_layers[0].half_size();
        let layer = app.scene.raster_layers[1].clone();
        let start = DragStart { point: layer.center(), cursor_y: 720.0, viewport_height: 720.0 };
        assert!(app.raster_edit.as_mut().unwrap().begin_drag(&layer, start));
        assert!(app.update_raster_drag(None, 0.0));
        assert!((app.scene.raster_layers[1].half_size() - glam::Vec2::new(60.0, 30.0)).length() < 1e-4);
        assert!((app.scene.raster_layers[1].center() - layer.center()).length() < 1e-4);
        for corner in app.scene.raster_layers[1].quad_corners() {
            assert_eq!(corner.z, SURFACE_Z);
        }
        assert!(app.end_raster_drag());
        assert_eq!(app.scene.raster_layers[0].half_size(), other_half);
        let snapshot = app.snapshot();
        let scaled_dto = snapshot.layers.iter().find(|l| l.index == 1).unwrap();
        assert!((scaled_dto.bounds.max_x - scaled_dto.bounds.min_x - 120.0).abs() < 1e-3);

        // Esc во время второго жеста откатывает размер к зафиксированному (120×60).
        let layer = app.scene.raster_layers[1].clone();
        let start = DragStart { point: layer.center(), cursor_y: 600.0, viewport_height: 720.0 };
        assert!(app.raster_edit.as_mut().unwrap().begin_drag(&layer, start));
        assert!(app.update_raster_drag(None, 1200.0));
        app.exit_raster_edit_mode();
        assert!(app.raster_edit.is_none());
        assert!((app.scene.raster_layers[1].half_size() - glam::Vec2::new(60.0, 30.0)).length() < 1e-4);
    }

    #[test]
    fn raster_opacity_slider_auto_enables_mode_and_t_toggle_preserves_values() {
        let mut app = App::default();
        add_test_layers(&mut app, &["низ", "верх"]);
        assert!(!app.scene.raster_opacity_enabled);
        assert!(!app.snapshot().raster_opacity_enabled);
        assert_eq!(app.scene.raster_layers[0].effective_opacity(app.scene.raster_opacity_enabled), 1.0);

        // Ползунок ставит прозрачность 25% (непрозрачность 0.75) и сам включает режим.
        let snapshot = run_panel(&mut app, |reply| EngineCommand::SetRasterLayerOpacity {
            index: 0,
            opacity: 0.75,
            reply,
        })
        .expect("ползунок успешно меняет opacity");
        assert!(snapshot.raster_opacity_enabled, "ползунок автоматически включает режим");
        assert!((snapshot.layers.iter().find(|l| l.index == 0).unwrap().opacity - 0.75).abs() < 1e-6);
        assert_eq!(snapshot.layers.iter().find(|l| l.index == 1).unwrap().opacity, 1.0);

        // Кламп значений вне диапазона и неверный индекс.
        let snapshot = run_panel(&mut app, |reply| EngineCommand::SetRasterLayerOpacity {
            index: 0,
            opacity: -0.5,
            reply,
        })
        .unwrap();
        assert_eq!(snapshot.layers.iter().find(|l| l.index == 0).unwrap().opacity, 0.0);
        let err = run_panel(&mut app, |reply| EngineCommand::SetRasterLayerOpacity {
            index: 9,
            opacity: 0.5,
            reply,
        })
        .unwrap_err();
        assert_eq!(err, PanelError::InvalidLayerIndex { index: 9 });

        // Возвращаем 0.75 и проверяем T-переключение: флаг меняется, opacity сохраняется.
        run_panel(&mut app, |reply| EngineCommand::SetRasterLayerOpacity {
            index: 0,
            opacity: 0.75,
            reply,
        })
        .unwrap();
        let events: Arc<Mutex<Vec<EngineEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let captured = Arc::clone(&events);
        app.event_sink = Some(Arc::new(move |event| {
            captured.lock().expect("блокировка событий").push(event);
        }));
        app.scene.raster_layers[0].visible = true;

        // Путь клавиши T (физический KeyT): выключает режим, но opacity остаётся 0.75.
        assert!(is_opacity_toggle_key(KeyCode::KeyT));
        assert!(!is_opacity_toggle_key(KeyCode::KeyR));
        app.toggle_raster_opacity();
        assert!(!app.scene.raster_opacity_enabled);
        assert!(!app.snapshot().raster_opacity_enabled);
        assert_eq!(app.scene.raster_layers[0].opacity, 0.75);
        assert_eq!(
            app.scene.raster_layers[0].effective_opacity(app.scene.raster_opacity_enabled),
            1.0,
            "при выключенном режиме растр рисуется 100% непрозрачным"
        );
        assert_eq!(app.scene.raster_layers[0].name, "низ");
        assert!(app.scene.raster_layers[0].visible);

        // Повторный T снова включает режим с прежним значением; панель получает SceneChanged.
        app.toggle_raster_opacity();
        assert!(app.scene.raster_opacity_enabled);
        assert_eq!(app.scene.raster_layers[0].effective_opacity(app.scene.raster_opacity_enabled), 0.75);
        {
            let events = events.lock().expect("блокировка событий");
            assert!(events.len() >= 2, "каждое переключение T шлёт SceneChanged");
            let Some(EngineEvent::SceneChanged(snapshot)) = events.last() else {
                panic!("после T ожидается SceneChanged");
            };
            assert!(snapshot.raster_opacity_enabled);
            assert!((snapshot.layers.iter().find(|l| l.index == 0).unwrap().opacity - 0.75).abs() < 1e-6);
        }

        // Команда панели для галочки режима выключает режим, не трогая opacity.
        let snapshot = run_panel(&mut app, |reply| EngineCommand::SetRasterOpacityEnabled {
            enabled: false,
            reply,
        })
        .unwrap();
        assert!(!snapshot.raster_opacity_enabled);
        assert_eq!(snapshot.layers.iter().find(|l| l.index == 0).unwrap().opacity, 0.75);
    }

    #[test]
    fn move_key_mapping_matches_editor_controls() {
        assert_eq!(move_key_for(KeyCode::KeyW), Some(MoveKey::Forward));
        assert_eq!(move_key_for(KeyCode::ArrowUp), Some(MoveKey::Forward));
        assert_eq!(move_key_for(KeyCode::KeyS), Some(MoveKey::Back));
        assert_eq!(move_key_for(KeyCode::KeyA), Some(MoveKey::Left));
        assert_eq!(move_key_for(KeyCode::KeyD), Some(MoveKey::Right));
        assert_eq!(move_key_for(KeyCode::KeyQ), Some(MoveKey::Up));
        assert_eq!(move_key_for(KeyCode::KeyE), Some(MoveKey::Down));
        assert_eq!(move_key_for(KeyCode::Space), None);
        assert_eq!(move_key_for(KeyCode::KeyF), None);
        assert!(is_boost_key(KeyCode::ShiftLeft));
        assert!(is_boost_key(KeyCode::ShiftRight));
        assert!(!is_boost_key(KeyCode::ControlLeft));
    }

    #[test]
    fn pointer_hit_at_overview_center_reaches_scene_center() {
        let scene = SceneDocument::new();
        let camera = overview_camera(&scene);
        let hit = pointer_hit(&camera, &scene, VIEWPORT, (640.0, 360.0))
            .expect("центр обзора — центр сцены");
        assert!(hit.length() < 1.0, "попадание далеко от центра сцены: {hit:?}");
    }

    #[test]
    fn pointer_hit_tracks_scene_corner_at_kilometer_scale() {
        let scene = SceneDocument::new();
        let camera = overview_camera(&scene);
        let corner = glam::Vec3::new(2000.0, 2000.0, 0.0);
        let (x, y) = camera
            .world_to_screen(ASPECT, 1280.0, 720.0, corner)
            .expect("угол сцены перед камерой обзора");
        let hit = pointer_hit(&camera, &scene, VIEWPORT, (x, y))
            .expect("угол сцены должен давать попадание");
        assert!(
            (hit - corner).length() < 2.0,
            "потеря точности на километровом масштабе: {hit:?} != {corner:?}"
        );
    }

    #[test]
    fn pointer_hit_misses_beyond_scene_bounds() {
        let scene = SceneDocument::new();
        let camera = overview_camera(&scene);
        // Край экрана обзора выходит за границы сцены: попадания нет.
        assert_eq!(pointer_hit(&camera, &scene, VIEWPORT, (0.0, 0.0)), None);
        assert_eq!(pointer_hit(&camera, &scene, VIEWPORT, (1279.0, 719.0)), None);
    }

    #[test]
    fn pointer_hit_returns_none_for_empty_viewport() {
        let scene = SceneDocument::new();
        let camera = overview_camera(&scene);
        assert_eq!(pointer_hit(&camera, &scene, (0, 0), (0.0, 0.0)), None);
    }

    #[test]
    fn pointer_focus_distance_reaches_beyond_scene_bounds() {
        // Колесо и pan работают и за краем карты: расстояние до плоскости
        // считается без проверки границ, в отличие от pointer_hit.
        let scene = SceneDocument::new();
        let camera = overview_camera(&scene);
        let distance = pointer_focus_distance(&camera, VIEWPORT, (0.0, 0.0))
            .expect("луч обзора пересекает плоскость XY");
        assert!(distance > 1000.0, "расстояние слишком мало: {distance}");
    }

    #[test]
    fn pointer_focus_distance_is_none_for_horizontal_view() {
        // Камера смотрит строго по горизонтали: луч параллелен плоскости.
        let camera = Camera::new(glam::Vec3::new(0.0, -5.0, 3.0), glam::Vec3::new(10.0, -5.0, 3.0));
        assert_eq!(pointer_focus_distance(&camera, VIEWPORT, (640.0, 360.0)), None);
    }

    #[test]
    fn diagnostics_text_shows_camera_state_and_hit() {
        let scene = SceneDocument::new();
        let camera = overview_camera(&scene);
        let (text, hit) = diagnostics_text(&camera, &scene, VIEWPORT, Some((640.0, 360.0)));
        assert!(text.starts_with(WINDOW_TITLE));
        assert!(text.contains("камера ("), "нет позиции камеры: {text}");
        assert!(text.contains("взгляд ("), "нет направления камеры: {text}");
        assert!(text.contains("указатель ("), "нет точки указателя: {text}");
        assert!(hit.is_some());
    }

    #[test]
    fn diagnostics_text_marks_miss_without_hit() {
        let scene = SceneDocument::new();
        let camera = overview_camera(&scene);
        let (text, hit) = diagnostics_text(&camera, &scene, VIEWPORT, None);
        assert!(text.contains("указатель: мимо"));
        assert_eq!(hit, None);
    }

    fn run_baseline(app: &mut App, index: Option<usize>) -> PanelReply {
        let (tx, rx) = std::sync::mpsc::channel();
        app.run_panel_command(EngineCommand::SetBaselinePlacement { index, reply: tx });
        rx.recv().expect("ответ на команду постановки линии")
    }

    #[test]
    fn baseline_placement_command_toggles_restores_backup_and_excludes_edit_tools() {
        use crate::baseline::{Baseline, BaselineStage};
        use crate::panel::BaselinePlacementDto;

        let mut app = App::default();
        add_test_layers(&mut app, &["а", "б"]);
        let original = Baseline::from_world(
            &app.scene.raster_layers[1],
            glam::Vec2::new(-20.0, 0.0),
            glam::Vec2::new(20.0, 0.0),
            1.0,
        )
        .unwrap();
        app.scene.raster_layers[1].baseline = Some(original);

        // Включение инструмента и затем постановки: режимы взаимоисключающие.
        run_panel(&mut app, |reply| EngineCommand::SetRasterEditMode {
            kind: RasterEditKind::Move,
            index: Some(0),
            reply,
        })
        .unwrap();
        let snapshot = run_baseline(&mut app, Some(1)).unwrap();
        assert_eq!(snapshot.edit_mode, None, "постановка выключает инструмент редактирования");
        assert_eq!(snapshot.selected, Some(1));
        assert_eq!(
            snapshot.baseline_placement,
            Some(BaselinePlacementDto { layer: 1, stage: BaselineStage::PointA })
        );
        assert!(!snapshot.layers.iter().find(|l| l.index == 1).unwrap().has_baseline);

        // Отмена постановки командой с index=None возвращает старую линию слоя 1.
        let snapshot = run_baseline(&mut app, None).unwrap();
        assert_eq!(snapshot.baseline_placement, None);
        assert!(snapshot.layers.iter().find(|l| l.index == 1).unwrap().has_baseline);
        assert_eq!(app.scene.raster_layers[1].baseline, Some(original));

        // Старт новой постановки на слое 1 и переключение на слой 0: первая отменяется с откатом.
        run_baseline(&mut app, Some(1)).unwrap();
        let snapshot = run_baseline(&mut app, Some(0)).unwrap();
        assert_eq!(snapshot.baseline_placement.map(|p| p.layer), Some(0));
        assert_eq!(app.scene.raster_layers[1].baseline, Some(original));

        // Старт постановки автоматически включает общий режим привязки, чтобы готовая линия была видна сразу.
        app.scene.baseline_mode_enabled = false;
        let snapshot = run_baseline(&mut app, Some(1)).unwrap();
        assert!(snapshot.baseline_mode_enabled, "старт постановки включает общий режим привязки");
        assert!(!snapshot.layers.iter().find(|l| l.index == 1).unwrap().has_baseline);
        let snapshot = run_baseline(&mut app, None).unwrap();
        assert!(snapshot.baseline_mode_enabled, "режим привязки остаётся включённым после завершения постановки");

        // Обратно включение инструмента Move отменяет постановку на слое 0.
        let snapshot = run_panel(&mut app, |reply| EngineCommand::SetRasterEditMode {
            kind: RasterEditKind::Rotate,
            index: Some(0),
            reply,
        })
        .unwrap();
        assert_eq!(snapshot.baseline_placement, None);
        assert_eq!(snapshot.edit_mode.map(|m| m.layer), Some(0));

        // Ошибочные команды не трогают текущее состояние.
        assert_eq!(
            run_baseline(&mut app, Some(99)),
            Err(PanelError::InvalidLayerIndex { index: 99 })
        );
        assert_eq!(snapshot.baseline_placement, None);
    }

    #[test]
    fn baseline_placement_handles_visibility_removal_and_reorder() {
        use crate::baseline::{Baseline, BaselineStage};
        use crate::panel::BaselinePlacementDto;

        let mut app = App::default();
        add_test_layers(&mut app, &["а", "б", "в"]);

        // Скрытый слой нельзя поставить на постановку.
        run_panel(&mut app, |reply| EngineCommand::SetRasterVisible {
            index: 1,
            visible: false,
            reply,
        })
        .unwrap();
        assert_eq!(
            run_baseline(&mut app, Some(1)),
            Err(PanelError::LayerNotVisible { index: 1 })
        );

        // Запускаем постановку на видимом слое 2, скрываем его — постановка сбрасывается.
        run_baseline(&mut app, Some(2)).unwrap();
        let snapshot = run_panel(&mut app, |reply| EngineCommand::SetRasterVisible {
            index: 2,
            visible: false,
            reply,
        })
        .unwrap();
        assert_eq!(snapshot.baseline_placement, None);

        // Перестановка слоёв ведёт постановку за тем же самым слоем.
        run_panel(&mut app, |reply| EngineCommand::SetRasterVisible {
            index: 1,
            visible: true,
            reply,
        })
        .unwrap();
        run_baseline(&mut app, Some(1)).unwrap();
        let snapshot = run_panel(&mut app, |reply| EngineCommand::MoveRasterLayer {
            index: 1,
            up: true,
            reply,
        })
        .unwrap();
        assert_eq!(
            snapshot.baseline_placement,
            Some(BaselinePlacementDto { layer: 2, stage: BaselineStage::PointA })
        );

        // Удаление слоя ниже цели сдвигает индекс цели вниз на 1, удаление самой цели закрывает постановку.
        run_panel(&mut app, |reply| EngineCommand::DeleteRaster { index: 0, reply }).unwrap();
        assert_eq!(app.baseline_placement.as_ref().map(|p| p.layer), Some(1));
        let snapshot = run_panel(&mut app, |reply| EngineCommand::DeleteRaster { index: 1, reply }).unwrap();
        assert_eq!(snapshot.baseline_placement, None);

        // Общая галочка видимости растров тоже сбрасывает постановку и восстанавливает резерв.
        assert!(app.scene.set_raster_layer_visible(0, true));
        let layer0 = &mut app.scene.raster_layers[0];
        let original = Baseline::from_world(layer0, glam::Vec2::new(-10.0, 0.0), glam::Vec2::new(10.0, 0.0), 1.0).unwrap();
        app.scene.raster_layers[0].baseline = Some(original);
        run_baseline(&mut app, Some(0)).unwrap();
        assert_eq!(app.scene.raster_layers[0].baseline, None);
        let snapshot = run_panel(&mut app, |reply| EngineCommand::SetRastersVisible { visible: false, reply }).unwrap();
        assert_eq!(snapshot.baseline_placement, None);
        assert_eq!(app.scene.raster_layers[0].baseline, Some(original));
    }

    #[test]
    fn baseline_mode_command_toggles_snapshot_and_excludes_edit_tools_and_esc_exits() {
        let mut app = App::default();
        add_test_layers(&mut app, &["а", "б"]);
        assert!(!app.snapshot().baseline_mode_enabled);

        run_panel(&mut app, |reply| EngineCommand::SetRasterEditMode {
            kind: RasterEditKind::Move,
            index: Some(1),
            reply,
        })
        .unwrap();
        let snapshot = run_panel(&mut app, |reply| EngineCommand::SetBaselineModeEnabled { enabled: true, reply }).unwrap();
        assert!(snapshot.baseline_mode_enabled);
        assert_eq!(snapshot.edit_mode, None, "режим привязки выключает инструмент Move");
        assert_eq!(snapshot.selected, Some(1));

        let snapshot = run_panel(&mut app, |reply| EngineCommand::SetRasterEditMode {
            kind: RasterEditKind::Rotate,
            index: Some(0),
            reply,
        })
        .unwrap();
        assert!(!snapshot.baseline_mode_enabled, "включение инструмента выключает режим привязки");
        assert!(snapshot.edit_mode.is_some());

        run_panel(&mut app, |reply| EngineCommand::SetBaselineModeEnabled { enabled: true, reply }).unwrap();
        assert!(app.scene.baseline_mode_enabled);
        app.handle_escape();
        assert!(!app.scene.baseline_mode_enabled, "Esc вне перетаскивания выключает режим привязки");
    }

    #[test]
    fn baseline_options_command_updates_own_layer_and_validates_index() {
        let mut app = App::default();
        add_test_layers(&mut app, &["а", "б"]);
        let snapshot = run_panel(&mut app, |reply| EngineCommand::SetBaselineOptions {
            index: 1,
            scale: false,
            rotate: true,
            reply,
        })
        .unwrap();
        let l0 = snapshot.layers.iter().find(|l| l.index == 0).unwrap();
        let l1 = snapshot.layers.iter().find(|l| l.index == 1).unwrap();
        assert!(l0.baseline_scale && l0.baseline_rotate);
        assert!(!l1.baseline_scale && l1.baseline_rotate);
        assert!(!app.scene.raster_layers[1].baseline_scale);
        assert!(app.scene.raster_layers[1].baseline_rotate);

        let err = run_panel(&mut app, |reply| EngineCommand::SetBaselineOptions {
            index: 9,
            scale: true,
            rotate: false,
            reply,
        })
        .unwrap_err();
        assert_eq!(err, PanelError::InvalidLayerIndex { index: 9 });
        assert!(!app.scene.raster_layers[1].baseline_scale);
    }

    #[test]
    fn active_baseline_drag_rolls_back_on_escape_visibility_and_keeps_anchor_on_opacity_toggle() {
        use crate::baseline::Baseline;

        let mut app = App::default();
        add_test_layers(&mut app, &["а", "б"]);
        app.scene.baseline_mode_enabled = true;
        for layer in &mut app.scene.raster_layers {
            layer.bounds = Rect::new(-100.0, -50.0, 100.0, 50.0);
            layer.baseline = Baseline::from_world(
                layer,
                glam::Vec2::new(-40.0, 0.0),
                glam::Vec2::new(40.0, 0.0),
                1.0,
            );
        }
        let layer0_before = app.scene.raster_layers[0].clone();

        let session = BaselineDragSession::begin(0, BaselinePoint::B, &app.scene.raster_layers[0], 20.0).unwrap();
        app.baseline_drag = Some(session);
        let target = {
            let layer = &app.scene.raster_layers[0];
            let (_, b_world) = layer.baseline.unwrap().world_points(layer);
            b_world + glam::Vec2::new(50.0, 60.0)
        };
        app.baseline_drag
            .as_mut()
            .unwrap()
            .update(&mut app.scene.raster_layers[0], Some(target));
        let anchor = {
            let layer = &app.scene.raster_layers[0];
            layer.baseline.unwrap().world_points(layer).0
        };
        assert!((anchor - glam::Vec2::new(-40.0, 0.0)).length() < 1e-2);

        app.toggle_raster_opacity();
        assert!(app.scene.raster_opacity_enabled);
        assert!(app.baseline_drag.is_some(), "T во время жеста не сбрасывает перетаскивание");
        let wa_after_t = app.scene.raster_layers[0].baseline.unwrap().world_points(&app.scene.raster_layers[0]).0;
        assert!((wa_after_t - anchor).length() < 1e-3);

        app.handle_escape();
        assert!(app.baseline_drag.is_none(), "Esc во время перетаскивания завершает только жест");
        assert!(app.scene.baseline_mode_enabled, "режим привязки после отката жеста остаётся включён");
        assert_eq!(app.scene.raster_layers[0], layer0_before);

        // Скрытие целевого слоя сбрасывает жест с откатом, но общий режим привязки не выключает.
        let mut session = BaselineDragSession::begin(0, BaselinePoint::A, &app.scene.raster_layers[0], 20.0).unwrap();
        app.scene.raster_layers[0].set_opacity(0.5);
        session.update(&mut app.scene.raster_layers[0], Some(glam::Vec2::new(200.0, 200.0)));
        app.baseline_drag = Some(session);
        run_panel(&mut app, |reply| EngineCommand::SetRasterVisible { index: 0, visible: false, reply }).unwrap();
        assert!(app.baseline_drag.is_none());
        assert!(app.scene.baseline_mode_enabled);
        assert_eq!(app.scene.raster_layers[0].bounds, layer0_before.bounds);
        assert!((app.scene.raster_layers[0].rotation - layer0_before.rotation).abs() < 1e-6);
    }

    #[test]
    fn group_move_command_toggles_snapshot_and_excludes_other_modes() {
        let mut app = App::default();
        add_test_layers(&mut app, &["а", "б"]);
        assert!(!app.snapshot().group_move_enabled);

        run_panel(&mut app, |reply| EngineCommand::SetBaselineModeEnabled { enabled: true, reply }).unwrap();
        let snapshot = run_panel(&mut app, |reply| EngineCommand::SetGroupMoveEnabled { enabled: true, reply }).unwrap();
        assert!(snapshot.group_move_enabled);
        assert!(!snapshot.baseline_mode_enabled, "групповой сдвиг выключает режим привязки");

        run_panel(&mut app, |reply| EngineCommand::SetBaselineModeEnabled { enabled: true, reply }).unwrap();
        assert!(!app.snapshot().group_move_enabled, "режим привязки выключает групповой сдвиг");

        run_panel(&mut app, |reply| EngineCommand::SetGroupMoveEnabled { enabled: true, reply }).unwrap();
        let snapshot = run_panel(&mut app, |reply| EngineCommand::SetRasterEditMode {
            kind: RasterEditKind::Move,
            index: Some(1),
            reply,
        })
        .unwrap();
        assert!(!snapshot.group_move_enabled, "инструмент Move выключает групповой сдвиг");
        assert_eq!(snapshot.edit_mode.map(|m| m.layer), Some(1));

        run_panel(&mut app, |reply| EngineCommand::SetGroupMoveEnabled { enabled: true, reply }).unwrap();
        let snapshot = run_panel(&mut app, |reply| EngineCommand::SetBaselinePlacement { index: Some(0), reply }).unwrap();
        assert!(!snapshot.group_move_enabled, "постановка линии выключает групповой сдвиг");
        assert!(snapshot.baseline_placement.is_some());

        let snapshot = run_panel(&mut app, |reply| EngineCommand::SetGroupMoveEnabled { enabled: true, reply }).unwrap();
        assert!(snapshot.group_move_enabled);
        assert_eq!(snapshot.baseline_placement, None, "групповой сдвиг отменяет постановку линии");
        assert!(!app.scene.baseline_mode_enabled);

        assert!(!app.begin_group_move_press(), "без окна сцены/камеры жест не начинается");
        app.group_move_drag = Some(GroupMoveDrag::begin(glam::Vec2::ZERO, &app.scene.raster_layers));
        app.handle_escape();
        assert!(app.group_move_drag.is_none(), "Esc в жесте откатывает только жест");
        assert!(app.scene.group_move_enabled, "режим после отката жеста остаётся включён");

        app.handle_escape();
        assert!(!app.scene.group_move_enabled, "Esc вне жеста выключает групповой сдвиг");
        assert!(!app.snapshot().group_move_enabled);
    }

    #[test]
    fn group_move_moves_all_layers_including_hidden_and_rolls_back_without_losing_mode() {
        use crate::baseline::Baseline;
        use glam::Vec2;

        let mut app = App::default();
        add_test_layers(&mut app, &["а", "б", "в"]);
        for (i, layer) in app.scene.raster_layers.iter_mut().enumerate() {
            let offset = i as f32 * 400.0;
            layer.bounds = Rect::new(offset - 100.0, -50.0, offset + 100.0, 50.0);
            layer.rotation = 0.2 * i as f32;
            layer.baseline = Baseline::from_world(layer, Vec2::new(offset - 50.0, 0.0), Vec2::new(offset + 50.0, 0.0), 1.0);
        }
        run_panel(&mut app, |reply| EngineCommand::SetRasterVisible { index: 1, visible: false, reply }).unwrap();
        run_panel(&mut app, |reply| EngineCommand::SetGroupMoveEnabled { enabled: true, reply }).unwrap();

        run_panel(&mut app, |reply| EngineCommand::SetRasterVisible { index: 2, visible: false, reply }).unwrap();
        assert!(app.scene.group_move_enabled, "скрытие слоёв не выключает групповой сдвиг");

        let before = app.scene.raster_layers.clone();
        let pair_delta_before = before[2].center() - before[0].center();

        let mut session = GroupMoveDrag::begin(Vec2::new(-800.0, 600.0), &app.scene.raster_layers);
        session.update(&mut app.scene.raster_layers, Some(Vec2::new(-680.0, 520.0)));
        app.group_move_drag = Some(session);
        let delta = Vec2::new(120.0, -80.0);
        for (after, prev) in app.scene.raster_layers.iter().zip(&before) {
            assert!((after.center() - (prev.center() + delta)).length() < 1e-4);
            assert_eq!(after.half_size(), prev.half_size());
            assert!((after.rotation - prev.rotation).abs() < 1e-6);
            assert_eq!(after.baseline, prev.baseline);
        }
        assert!(((app.scene.raster_layers[2].center() - app.scene.raster_layers[0].center()) - pair_delta_before).length() < 1e-4);

        app.toggle_raster_opacity();
        assert!(app.group_move_drag.is_some(), "T во время группового жеста не сбрасывает перетаскивание");
        assert_eq!(app.scene.raster_layers[0].center(), before[0].center() + delta);

        app.handle_escape();
        assert!(app.group_move_drag.is_none());
        assert!(app.scene.group_move_enabled);
        assert!(app.scene.show_rasters, "общая галочка видимости растров не меняется");
        for (after, prev) in app.scene.raster_layers.iter().zip(&before) {
            assert_eq!(after.bounds, prev.bounds, "Esc вернул точные исходные центры и размеры");
        }

        // Второй жест с отпусканием кнопки фиксирует сдвиг, а выключение режима
        // командой панели во время следующего жеста откатывает его.
        let mut session = GroupMoveDrag::begin(Vec2::ZERO, &app.scene.raster_layers);
        session.update(&mut app.scene.raster_layers, Some(Vec2::new(33.0, 44.0)));
        app.group_move_drag = Some(session);
        assert!(app.end_group_move_drag());
        assert_eq!(app.scene.raster_layers[0].center(), before[0].center() + Vec2::new(33.0, 44.0));

        let committed = app.scene.raster_layers[0].center();
        let mut session = GroupMoveDrag::begin(Vec2::ZERO, &app.scene.raster_layers);
        session.update(&mut app.scene.raster_layers, Some(Vec2::new(-90.0, 15.0)));
        app.group_move_drag = Some(session);
        let snapshot = run_panel(&mut app, |reply| EngineCommand::SetGroupMoveEnabled { enabled: false, reply }).unwrap();
        assert!(!snapshot.group_move_enabled);
        assert!(app.group_move_drag.is_none());
        assert_eq!(app.scene.raster_layers[0].center(), committed);
    }

    #[test]
    fn group_move_active_drag_rolls_back_before_delete_and_reorder() {
        use glam::Vec2;

        let mut app = App::default();
        add_test_layers(&mut app, &["а", "б", "в"]);
        for (i, layer) in app.scene.raster_layers.iter_mut().enumerate() {
            layer.translate(i as f32 * 250.0, 0.0);
        }
        run_panel(&mut app, |reply| EngineCommand::SetGroupMoveEnabled { enabled: true, reply }).unwrap();

        let before_delete = app.scene.raster_layers.clone();
        let mut session = GroupMoveDrag::begin(Vec2::ZERO, &app.scene.raster_layers);
        session.update(&mut app.scene.raster_layers, Some(Vec2::new(500.0, 0.0)));
        app.group_move_drag = Some(session);
        app.delete_layer(0).unwrap();
        assert!(app.group_move_drag.is_none());
        assert_eq!(app.scene.raster_layers.len(), 2);
        assert_eq!(app.scene.raster_layers[0].center(), before_delete[1].center());
        assert_eq!(app.scene.raster_layers[1].center(), before_delete[2].center());

        let before_move = app.scene.raster_layers.clone();
        let mut session = GroupMoveDrag::begin(Vec2::ZERO, &app.scene.raster_layers);
        session.update(&mut app.scene.raster_layers, Some(Vec2::new(0.0, 300.0)));
        app.group_move_drag = Some(session);
        run_panel(&mut app, |reply| EngineCommand::MoveRasterLayer { index: 0, up: true, reply }).unwrap();
        assert!(app.group_move_drag.is_none());
        assert_eq!(app.scene.raster_layers[0].center(), before_move[1].center());
        assert_eq!(app.scene.raster_layers[1].center(), before_move[0].center());
        assert!(app.scene.group_move_enabled, "перестановка слоёв вне жеста не выключает режим");
    }

    #[test]
    fn group_scale_full_flow_applies_exact_scale_and_clears_points() {
        use crate::baseline::Baseline;
        use glam::Vec2;

        let mut app = App::default();
        add_test_layers(&mut app, &["а", "б"]);
        for (i, layer) in app.scene.raster_layers.iter_mut().enumerate() {
            let x = i as f32 * 300.0;
            layer.bounds = Rect::new(x - 50.0, -25.0, x + 50.0, 25.0);
            layer.rotation = 0.3 * (i as f32 + 1.0);
            layer.baseline = Baseline::from_world(layer, Vec2::new(x - 20.0, 0.0), Vec2::new(x + 20.0, 0.0), 1.0);
        }
        run_panel(&mut app, |reply| EngineCommand::SetRasterVisible { index: 1, visible: false, reply }).unwrap();
        let before = app.scene.raster_layers.clone();
        let baseline_len_before: f32 = {
            let l = &app.scene.raster_layers[0];
            let (a, b) = l.baseline.unwrap().world_points(l);
            (b - a).length()
        };

        let snapshot = run_panel(&mut app, |reply| EngineCommand::StartGroupScale { reply }).unwrap();
        assert_eq!(
            snapshot.group_scale,
            Some(GroupScaleDto { pointing: true, has_point_a: false, has_points: false, length_meters: None })
        );
        // Применение без двух точек — ошибка, сессия сохраняется.
        let err = run_panel(&mut app, |reply| EngineCommand::ApplyGroupScale { meters: "200".to_owned(), reply }).unwrap_err();
        assert_eq!(err, PanelError::InvalidGroupScaleInput);
        assert!(app.group_scale.is_some());

        // Ставим две точки на отрезок ровно 100 м: (100, 50) — (100, 150), середина (100, 100).
        app.group_scale.as_mut().unwrap().click(Vec2::new(100.0, 50.0), None);
        let snap_mid = app.snapshot();
        assert!(snap_mid.group_scale.unwrap().has_point_a);
        assert!(!snap_mid.group_scale.unwrap().has_points);
        assert!(snap_mid.group_scale.unwrap().pointing);
        assert_eq!(snap_mid.group_scale.unwrap().length_meters, None);
        app.group_scale.as_mut().unwrap().click(Vec2::new(100.0, 150.0), Some(60.0));
        let snap_two = app.snapshot();
        let scale_dto = snap_two.group_scale.unwrap();
        assert!(!scale_dto.pointing && scale_dto.has_points);
        assert!((scale_dto.length_meters.unwrap() - 100.0).abs() < 1e-4);

        // Невалидный ввод оставляет точки и не меняет сцену.
        for bad in ["0", "-12", "abc", "NaN", "inf", ""] {
            let err = app.apply_group_scale(bad).unwrap_err();
            assert_eq!(err, PanelError::InvalidGroupScaleInput);
            assert!(app.group_scale.is_some());
            assert_eq!(app.scene.raster_layers, before);
        }

        // Клавиша T на этапе ввода метров работает и не сбрасывает точки.
        app.toggle_raster_opacity();
        assert!(app.group_scale.is_some());

        // Ввод с запятой: "200" тоже проверим через запятую — "200,0" м при длине 100 м → k=2.
        let snapshot = run_panel(&mut app, |reply| EngineCommand::ApplyGroupScale { meters: " 200,0 ".to_owned(), reply }).unwrap();
        assert_eq!(snapshot.group_scale, None, "после успешного применения сессия и маркеры сбрасываются");
        assert!(app.group_scale.is_none());

        let mid = Vec2::new(100.0, 100.0);
        for (after, prev) in app.scene.raster_layers.iter().zip(&before) {
            assert!((after.center() - (mid + (prev.center() - mid) * 2.0)).length() < 1e-3);
            assert!((after.half_size() - prev.half_size() * 2.0).length() < 1e-4);
            assert!((after.rotation - prev.rotation).abs() < 1e-6);
            assert_eq!(after.baseline, prev.baseline);
        }
        let l = &app.scene.raster_layers[0];
        let (wa, wb) = l.baseline.unwrap().world_points(l);
        assert!(((wb - wa).length() - baseline_len_before * 2.0).abs() < 1e-2);
        assert!(!app.scene.raster_layers[1].visible, "скрытый слой масштабирован и остался скрытым");
    }

    #[test]
    fn group_scale_escape_and_mutual_exclusion_and_restart() {
        use glam::Vec2;

        let mut app = App::default();
        add_test_layers(&mut app, &["а", "б"]);
        let before = app.scene.raster_layers.clone();

        // Включаем групповой сдвиг — запуск масштаба его выключает.
        run_panel(&mut app, |reply| EngineCommand::SetGroupMoveEnabled { enabled: true, reply }).unwrap();
        let s = run_panel(&mut app, |reply| EngineCommand::StartGroupScale { reply }).unwrap();
        assert!(s.group_scale.is_some() && !s.group_move_enabled);

        app.group_scale.as_mut().unwrap().click(Vec2::ZERO, None);
        app.handle_escape();
        assert!(app.group_scale.is_none(), "Esc с одной поставленной точкой отменяет указание");
        assert_eq!(app.scene.raster_layers, before);

        // Esc после двух указанных, но неприменённых точек тоже отменяет без изменения сцены.
        run_panel(&mut app, |reply| EngineCommand::StartGroupScale { reply }).unwrap();
        {
            let session = app.group_scale.as_mut().unwrap();
            session.click(Vec2::new(0.0, 0.0), None);
            session.click(Vec2::new(100.0, 0.0), Some(100.0));
        }
        assert!(app.snapshot().group_scale.unwrap().has_points);
        app.handle_escape();
        assert!(app.group_scale.is_none() && app.snapshot().group_scale.is_none());
        assert_eq!(app.scene.raster_layers, before);

        // Кнопка «Указать заново» при активной сессии сбрасывает точки и снова включает указание.
        run_panel(&mut app, |reply| EngineCommand::StartGroupScale { reply }).unwrap();
        app.group_scale.as_mut().unwrap().click(Vec2::new(10.0, 10.0), None);
        let restarted = run_panel(&mut app, |reply| EngineCommand::StartGroupScale { reply }).unwrap();
        assert_eq!(restarted.group_scale.map(|g| g.pointing && !g.has_point_a), Some(true));

        // Обратное взаимоисключение: включение других режимов сбрасывает сессию масштаба.
        run_panel(&mut app, |reply| EngineCommand::SetGroupMoveEnabled { enabled: true, reply }).unwrap();
        assert!(app.group_scale.is_none());

        run_panel(&mut app, |reply| EngineCommand::StartGroupScale { reply }).unwrap();
        run_panel(&mut app, |reply| EngineCommand::SetBaselineModeEnabled { enabled: true, reply }).unwrap();
        assert!(app.group_scale.is_none());

        run_panel(&mut app, |reply| EngineCommand::StartGroupScale { reply }).unwrap();
        run_panel(&mut app, |reply| EngineCommand::SetRasterEditMode { kind: RasterEditKind::Rotate, index: Some(0), reply }).unwrap();
        assert!(app.group_scale.is_none());

        run_panel(&mut app, |reply| EngineCommand::StartGroupScale { reply }).unwrap();
        run_panel(&mut app, |reply| EngineCommand::SetBaselinePlacement { index: Some(1), reply }).unwrap();
        assert!(app.group_scale.is_none());

        // T во время постановки точек не сбрасывает сессию.
        run_panel(&mut app, |reply| EngineCommand::StartGroupScale { reply }).unwrap();
        app.toggle_raster_opacity();
        assert!(app.group_scale.is_some());
    }

    #[test]
    fn undo_redo_delete_import_and_move_order_via_panel_commands() {
        let mut app = App::default();
        add_test_layers(&mut app, &["низ", "середина", "верх"]);
        app.history.clear();

        let s = run_panel(&mut app, |reply| EngineCommand::DeleteRaster { index: 1, reply }).unwrap();
        assert_eq!(s.layers.len(), 2);
        assert!(s.can_undo && !s.can_redo);

        let u = run_panel(&mut app, |reply| EngineCommand::Undo { reply }).unwrap();
        assert_eq!(u.layers.len(), 3);
        assert_eq!(u.layers[0].name, "верх");
        assert!(!u.can_undo && u.can_redo);
        assert_eq!(u.scene_path, None);

        let r = run_panel(&mut app, |reply| EngineCommand::Redo { reply }).unwrap();
        assert_eq!(r.layers.len(), 2);
        assert_eq!(r.layers[0].name, "верх");
        assert_eq!(r.layers[1].name, "низ");

        // Новая операция после отмены очищает стопку повтора.
        run_panel(&mut app, |reply| EngineCommand::Undo { reply }).unwrap();
        run_panel(&mut app, |reply| EngineCommand::MoveRasterLayer { index: 0, up: true, reply }).unwrap();
        let after_new = app.snapshot();
        assert!(after_new.can_undo && !after_new.can_redo);

        // Порядок документа после обмена: ["середина", "низ", "верх"],
        // в списке панели (сверху вниз) слой "низ" стал вторым (индекс 1).
        assert_eq!(
            after_new.layers.iter().find(|l| l.index == 0).map(|l| l.name.as_str()),
            Some("середина")
        );

        // Повтор без доступных шагов — текущий снимок без ошибки.
        let noop = run_panel(&mut app, |reply| EngineCommand::Redo { reply }).unwrap();
        assert_eq!(noop, after_new);
    }

    #[test]
    fn undo_redo_group_scale_preserves_ui_flags_and_skips_invalid_input() {
        use glam::Vec2;

        let mut app = App::default();
        add_test_layers(&mut app, &["а", "б"]);
        app.scene.raster_layers[0].bounds = Rect {
            min_x: 50.0,
            min_y: 0.0,
            max_x: 150.0,
            max_y: 100.0,
        };
        let original = app.scene.raster_layers.clone();

        run_panel(&mut app, |reply| EngineCommand::StartGroupScale { reply }).unwrap();
        app.group_scale.as_mut().unwrap().click(Vec2::new(100.0, 50.0), None);
        app.group_scale.as_mut().unwrap().click(Vec2::new(100.0, 150.0), Some(60.0));

        // Ошибка валидации не записывает историю и не двигает точки.
        run_panel(&mut app, |reply| EngineCommand::ApplyGroupScale { meters: "0".to_owned(), reply })
            .unwrap_err();
        assert!(!app.snapshot().can_undo);

        run_panel(&mut app, |reply| EngineCommand::ApplyGroupScale { meters: "200".to_owned(), reply }).unwrap();
        assert!(app.snapshot().can_undo);
        let scaled = app.scene.raster_layers.clone();
        assert_ne!(scaled[0].half_size(), original[0].half_size());

        // Пользователь переключил флаги интерфейса — отмена их не переключает обратно.
        app.scene.show_grid = false;
        app.scene.raster_opacity_enabled = true;
        let u = run_panel(&mut app, |reply| EngineCommand::Undo { reply }).unwrap();
        assert!(u.can_redo);
        // Тестовые пути "x.png" нет на диске — rebuild помечает image_missing,
        // поэтому сравниваем параметры преобразования слоёв.
        for (got, expected) in app.scene.raster_layers.iter().zip(&original) {
            assert_eq!(got.bounds, expected.bounds);
            assert_eq!(got.rotation, expected.rotation);
            assert_eq!(got.baseline, expected.baseline);
        }
        assert!(!app.scene.show_grid && app.scene.raster_opacity_enabled);

        let r = run_panel(&mut app, |reply| EngineCommand::Redo { reply }).unwrap();
        for (got, expected) in app.scene.raster_layers.iter().zip(&scaled) {
            assert_eq!(got.bounds, expected.bounds);
            assert_eq!(got.rotation, expected.rotation);
        }
        assert!(r.can_undo && !r.can_redo);
        let _ = u;
    }

    #[test]
    fn double_undo_to_empty_scene_does_not_underflow_selection() {
        let mut app = App::default();
        // Оба импорта — через историю, как при реальном импорте двух растров.
        let before_first = app.scene.clone();
        app.scene.add_raster_layer(RasterLayer::new(
            "первый".into(),
            std::path::PathBuf::from("x.png"),
            10,
            10,
        ));
        app.history.push(before_first);

        // Импорт второго слоя (без окна): снимок «до» в историю + слой.
        let before_second = app.scene.clone();
        app.scene.add_raster_layer(RasterLayer::new(
            "второй".into(),
            std::path::PathBuf::from("x.png"),
            10,
            10,
        ));
        app.history.push(before_second);
        app.selected_layer = Some(1);

        let first = run_panel(&mut app, |reply| EngineCommand::Undo { reply }).unwrap();
        assert_eq!(first.layers.len(), 1);
        assert_eq!(app.selected_layer, Some(0));

        let second = run_panel(&mut app, |reply| EngineCommand::Undo { reply }).unwrap();
        assert!(second.layers.is_empty());
        assert_eq!(second.selected, None);
        assert!(second.can_redo && !second.can_undo);

        let restored = run_panel(&mut app, |reply| EngineCommand::Redo { reply }).unwrap();
        assert_eq!(restored.layers.len(), 1);
        assert_eq!(restored.layers[0].name, "первый");
    }

    #[test]
    fn cancelled_baseline_placement_creates_no_history_step() {
        let mut app = App::default();
        add_test_layers(&mut app, &["а"]);
        app.history.clear();
        run_panel(&mut app, |reply| EngineCommand::SetBaselinePlacement { index: Some(0), reply }).unwrap();
        assert!(app.baseline_placement.is_some());
        // Esc отменяет постановку целиком — история пуста.
        app.handle_escape();
        assert!(app.baseline_placement.is_none());
        assert!(!app.snapshot().can_undo);
        assert!(app.scene.raster_layers[0].baseline.is_none());
    }

    #[test]
    fn save_and_load_scene_roundtrip_and_missing_image_placeholder_flag() {
        use glam::Vec2;

        let dir = std::env::temp_dir().join(format!(
            "mamay-app-scene-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(dir.join("img")).unwrap();
        std::fs::create_dir_all(dir.join("scenes")).unwrap();

        let save_png = |path: &std::path::Path| {
            let image = image::RgbaImage::from_pixel(4, 4, image::Rgba([10, 20, 30, 255]));
            image.save(path).unwrap();
        };
        let img_a = dir.join("img/a.png");
        let img_b = dir.join("img/b.png");
        save_png(&img_a);
        save_png(&img_b);

        let mut app = App::default();
        let mut a = RasterLayer::new("а".into(), img_a.clone(), 4, 4);
        a.opacity = 0.4;
        a.rotation = 0.5;
        a.baseline = Some(crate::baseline::Baseline { a: Vec2::new(-0.5, 0.0), b: Vec2::new(0.5, 0.0) });
        app.scene.add_raster_layer(a);
        let mut b = RasterLayer::new("б".into(), img_b.clone(), 4, 4);
        b.visible = false;
        b.translate(300.0, 100.0);
        app.scene.add_raster_layer(b);
        let expected_layers = app.scene.raster_layers.clone();

        let requested = dir.join("scenes/map");
        app.save_scene_to_path(&requested).expect("сохранение в новый путь");
        let saved_file = dir.join("scenes/map.json");
        assert!(saved_file.exists(), "расширение .json добавлено");
        assert_eq!(app.snapshot().scene_path, Some(saved_file.display().to_string()));
        // Меняем сцену, потом загружаем файл: параметры и порядок совпадают,
        // история после загрузки пуста.
        app.scene.raster_layers[0].translate(999.0, 0.0);
        app.delete_layer(1).unwrap();
        app.load_scene_from_path(&saved_file).expect("загрузка сохранённой сцены");
        assert_eq!(app.scene.raster_layers, expected_layers);
        assert!(!app.snapshot().can_undo && !app.snapshot().can_redo);
        assert_eq!(app.selected_layer, None);
        assert_eq!(app.scene_path, Some(saved_file.clone()));

        // Удаляем один PNG с диска: сцена открывается, слой помечен image_missing.
        std::fs::remove_file(&img_b).unwrap();
        app.load_scene_from_path(&saved_file).expect("открытие с пропавшей картинкой");
        assert_eq!(app.scene.raster_layers.len(), 2);
        assert!(!app.scene.raster_layers[0].image_missing);
        assert!(app.scene.raster_layers[1].image_missing);
        assert_eq!(app.scene.raster_layers[1].bounds, expected_layers[1].bounds);
        assert!(app
            .snapshot()
            .layers
            .iter()
            .any(|l| l.index == 1 && l.image_missing && l.name == "б"));

        // Битый JSON не портит текущую сцену.
        let before = app.scene.clone();
        std::fs::write(&saved_file, b"broken").unwrap();
        assert!(app.load_scene_from_path(&saved_file).is_err());
        assert_eq!(app.scene, before);

        std::fs::remove_dir_all(&dir).ok();
    }
}
