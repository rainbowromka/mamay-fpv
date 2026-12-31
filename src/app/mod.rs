use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant};

use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{
    DeviceEvent, DeviceId, ElementState, MouseButton, MouseScrollDelta, WindowEvent,
};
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
    SelectedStructuralLineDto, StructuralLineContinuationDto, StructuralLineDraftDto,
};
use crate::raster::{self, DecodedImage};
use crate::raster_edit::{DragStart, RasterEditKind, RasterEditState};
use crate::renderer::{RenderError, Renderer};
use crate::scene::{
    GRID_VIEW_CELLS, RasterLayer, Rect, SURFACE_Z, SceneDocument, raster_swap_pair,
};
use crate::scene_io;
use crate::structural_lines::{
    StructuralLineContinuation, StructuralLineDraft, StructuralLineDrag,
};

mod helpers;
mod input;
mod panel_commands;
mod raster_modes;
mod structural_lines;
mod terrain;
#[cfg(test)]
mod tests;

use helpers::*;

pub const WINDOW_TITLE: &str = "Мамай FPV";
pub const INITIAL_WIDTH: u32 = 1280;
pub const INITIAL_HEIGHT: u32 = 720;

pub fn should_render(is_occluded: bool, is_minimized: bool) -> bool {
    !is_occluded && !is_minimized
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
    /// Сетка поверхности, чья геометрия последний раз загружена в GPU:
    /// `None` — ещё не синхронизировали с текущим `Renderer`,
    /// `Some(None)` — в GPU загружен прежний плоский квадрат,
    /// `Some(Some(arc))` — в GPU загружена эта сетка.
    uploaded_terrain: Option<Option<std::sync::Arc<crate::terrain::TerrainMesh>>>,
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
    /// Активная сессия рисования структурной линии (черновик живёт только в
    /// движке и не входит в документ сцены до сохранения).
    structural_line_draft: Option<StructuralLineDraft>,
    /// Индекс выделенной для редактирования структурной линии в документе.
    selected_structural_line: Option<usize>,
    /// Выбранная вершина внутри выделенной структурной линии (для `Del`).
    selected_structural_vertex: Option<usize>,
    /// Незавершённое перетаскивание вершины или всей выделенной линии мышью
    /// (существует только пока зажата ЛКМ; правки уже в документе).
    structural_line_drag: Option<StructuralLineDrag>,
    /// Снимок документа до первой смены цвета в текущем сеансе выделения
    /// линии: серия правок палитрой фиксируется в истории одним шагом.
    line_color_undo_before: Option<SceneDocument>,
    /// Активная сессия продолжения выделенной структурной линии (точки пишутся
    /// сразу в документ; `None` вне продолжения).
    structural_line_continuation: Option<StructuralLineContinuation>,
    /// Последние вершины оверлея структурных линий, загруженные в GPU.
    structural_overlay_vertices: Option<Vec<LineVertex>>,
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
        self.uploaded_terrain = None;
        self.sync_terrain_to_gpu();
        self.rebuild_rasters_gpu();
        self.window = Some(window);
        self.emit(EngineEvent::Started);
    }

    /// Уведомляет панель о закрытии окна сцены; цикл завершается вызывающей
    /// стороной после вызова.
    pub(crate) fn on_scene_window_close(&self) {
        self.emit(EngineEvent::SceneWindowClosed);
    }

    pub(super) fn fail(&mut self, event_loop: &ActiveEventLoop, error: AppError) {
        self.fatal_error = Some(error);
        event_loop.exit();
    }

    pub(super) fn resize_renderer(&mut self, event_loop: &ActiveEventLoop, width: u32, height: u32) {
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
    pub(super) fn sync_grid(&mut self) {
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

    /// После изменения сцены: запрашивает кадр и уведомляет панель свежим
    /// снимком состояния (см. `EngineEvent::SceneChanged`).
    pub(super) fn after_scene_mutation(&mut self) {
        if let Some(window) = &self.window {
            window.request_redraw();
        }
        self.emit(EngineEvent::SceneChanged(Box::new(self.snapshot())));
    }

    /// Текущий снимок сцены для панели: слои документа, выбранный индекс и
    /// активный режим редактирования растра.
    pub(super) fn snapshot(&self) -> SceneSnapshot {
        let edit_mode = self.raster_edit.as_ref().map(|edit| RasterEditModeDto {
            kind: edit.kind,
            layer: edit.layer,
        });
        let baseline_placement =
            self.baseline_placement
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
            structural_line_draft: self
                .structural_line_draft
                .as_ref()
                .map(StructuralLineDraftDto::from),
            selected_structural_line: self.selected_structural_line_dto(),
            ..SceneSnapshot::from_document(
                &self.scene,
                self.selected_layer,
                edit_mode,
                baseline_placement,
                group_scale,
            )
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
        self.clear_structural_line_selection_for_reset();
        // GPU-буферы пересоздадутся при возобновлении: сетку и рамку выбора
        // нужно загрузить заново.
        self.grid_step = None;
        self.grid_anchor = None;
        self.selection_state = None;
        self.baseline_overlay_vertices = None;
        self.structural_overlay_vertices = None;
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        self.handle_window_event(event_loop, window_id, event);
    }

    fn device_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _device_id: DeviceId,
        event: DeviceEvent,
    ) {
        self.handle_device_event(event);
    }
}
