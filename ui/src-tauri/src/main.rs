//! Панель редактора «Мамай FPV» (Tauri 2).
//!
//! Панель выполняется в главном потоке процесса с собственным циклом TAO и
//! отдельным узким окном. При старте она создаёт поток движка
//! (`mamay_fpv::engine::spawn_engine`), получает `EventLoopProxy<EngineCommand>`
//! для команд и пересылает события состояния движка в React через
//! `AppHandle.emit`. Оконные циклы TAO и winit не объединяются (см.
//! `docs/AI.md`, раздел 7).

use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use mamay_fpv::engine::{self, EngineCommand, EngineEvent, SceneWindowGeometry};
use mamay_fpv::panel::{PanelReply, SceneSnapshot};
use mamay_fpv::raster_edit::RasterEditKind;
use serde_json::{Value, json};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, RunEvent, State};
use winit::event_loop::EventLoopProxy;

/// Ширина колонки панели в физических пикселях (согласована с начальной
/// шириной окна в `tauri.conf.json`).
const PANEL_WIDTH: u32 = 380;

/// Делит рабочую область экрана на колонку панели слева и оставшуюся
/// область под окно сцены без перекрытия. Сцене гарантируется минимум
/// [`MIN_SCENE_WIDTH`] пикселей даже ценой выхода за правый край рабочей
/// области на очень узких экранах.
fn layout_work_area(work: (i32, i32, u32, u32)) -> (SceneWindowGeometry, SceneWindowGeometry) {
    const MIN_SCENE_WIDTH: u32 = 320;
    let (x, y, width, height) = work;
    let panel_width = PANEL_WIDTH.min(width);
    let scene_width = (width - panel_width).max(MIN_SCENE_WIDTH);
    (
        SceneWindowGeometry {
            x,
            y,
            width: panel_width,
            height,
        },
        SceneWindowGeometry {
            x: x + panel_width as i32,
            y,
            width: scene_width,
            height,
        },
    )
}

/// Раскладка окон по рабочей области основного монитора; `None`, если
/// монитор недоступен — тогда окна остаются с размерами по умолчанию.
fn initial_layout(app: &AppHandle) -> Option<(SceneWindowGeometry, SceneWindowGeometry)> {
    let monitor = app.primary_monitor().ok().flatten()?;
    let work = monitor.work_area();
    Some(layout_work_area((
        work.position.x,
        work.position.y,
        work.size.width,
        work.size.height,
    )))
}

/// Геометрия колонки панели в рабочей области основного монитора; `None`,
/// если монитор недоступен — тогда окно панели остаётся с размерами
/// по умолчанию.
fn panel_geometry(app: &AppHandle) -> Option<SceneWindowGeometry> {
    initial_layout(app).map(|(panel, _)| panel)
}

/// Геометрия области под окно сцены; `None` — размеры по умолчанию.
fn scene_geometry(app: &AppHandle) -> Option<SceneWindowGeometry> {
    initial_layout(app).map(|(_, scene)| scene)
}

/// Ставит окно панели в левую колонку на всю высоту рабочей области.
fn position_panel(app: &AppHandle, panel: &SceneWindowGeometry) {
    eprintln!(
        "[panel] панель: x={} y={} width={} height={}",
        panel.x, panel.y, panel.width, panel.height
    );
    if let Some(window) = app.get_webview_window("main") {
        if let Err(error) = window.set_position(PhysicalPosition::new(panel.x, panel.y)) {
            eprintln!("[panel] не удалось разместить окно панели: {error}");
        }
        if let Err(error) = window.set_size(PhysicalSize::new(panel.width, panel.height)) {
            eprintln!("[panel] не удалось задать размер окна панели: {error}");
        }
    }
}

/// Состояние движка в backend панели: прокси команд для цикла winit,
/// join-хендл потока, последнее событие состояния и последний снимок сцены
/// (для запросов React при монтировании: push-события, ушедшие раньше
/// подписки, теряются).
struct EngineState {
    proxy: Mutex<Option<EventLoopProxy<EngineCommand>>>,
    join: Mutex<Option<std::thread::JoinHandle<()>>>,
    last_event: Arc<Mutex<Option<EngineEvent>>>,
    last_scene: Arc<Mutex<Option<SceneSnapshot>>>,
}

/// Сериализует событие состояния движка в JSON для React: дисциплина
/// `type` + `message` соответствует `EngineEventPayload` в `ui/src/App.tsx`.
/// Снимки сцены идут отдельным событием `scene-event` (см.
/// [`scene_event_payload`]).
fn engine_event_payload(event: &EngineEvent) -> Value {
    match event {
        EngineEvent::Ready => json!({ "type": "ready" }),
        EngineEvent::Started => json!({ "type": "started" }),
        EngineEvent::SceneWindowClosed => json!({ "type": "scene-window-closed" }),
        EngineEvent::Stopped => json!({ "type": "stopped" }),
        EngineEvent::Failed(message) => json!({ "type": "failed", "message": message }),
        EngineEvent::Panicked(message) => json!({ "type": "panicked", "message": message }),
        EngineEvent::SceneChanged(snapshot) => scene_event_payload(snapshot),
    }
}

/// Сериализует снимок состояния сцены для React: дисциплина `type` +
/// `layers` + `selected` соответствует `SceneEventPayload` в `ui/src/App.tsx`.
fn scene_event_payload(snapshot: &SceneSnapshot) -> Value {
    serde_json::to_value(snapshot).expect("снимок сцены всегда сериализуется")
}

/// Пересылает событие состояния движка в React; сбой отправки означает, что
/// окно панели уже закрыто — игнорируется. Снимки сцены запоминаются для
/// последующего запроса React (`scene_snapshot`).
fn emit_engine_event(handle: &AppHandle, event: &EngineEvent, last_scene: &Arc<Mutex<Option<SceneSnapshot>>>) {
    if let EngineEvent::SceneChanged(snapshot) = event {
        *last_scene.lock().expect("блокировка снимка сцены") = Some(snapshot.as_ref().clone());
        let _ = handle.emit("scene-event", scene_event_payload(snapshot));
        return;
    }
    let _ = handle.emit("engine-event", engine_event_payload(event));
}

/// Возвращает последнее известное состояние движка. React запрашивает его
/// при монтировании: события, отправленные до подписки на `engine-event`,
/// иначе терялись бы, и панель зависала бы на «Движок запускается…».
#[tauri::command]
fn engine_status(state: State<'_, EngineState>) -> Option<Value> {
    state
        .last_event
        .lock()
        .expect("блокировка события движка")
        .as_ref()
        .map(engine_event_payload)
}

/// Возвращает последний известный снимок сцены (список растровых слоёв и
/// выбор). React запрашивает его при монтировании, чтобы не зависеть от
/// push-событий, ушедших до подписки на `scene-event`.
#[tauri::command]
fn scene_snapshot(state: State<'_, EngineState>) -> Option<Value> {
    state
        .last_scene
        .lock()
        .expect("блокировка снимка сцены")
        .as_ref()
        .map(scene_event_payload)
}

/// Отправляет команду панели в цикл движка и ждёт ответ по каналу.
/// `build` оборачивает отправитель ответа в команду; таймаут защищает панель
/// от зависшего движка — она показывает понятную ошибку вместо вечного
/// ожидания.
async fn send_panel_command(
    state: State<'_, EngineState>,
    build: impl FnOnce(mpsc::Sender<PanelReply>) -> EngineCommand,
) -> Result<Value, String> {
    let proxy = state
        .proxy
        .lock()
        .expect("блокировка прокси")
        .clone()
        .ok_or_else(|| "движок недоступен".to_owned())?;
    let (tx, rx) = mpsc::channel();
    proxy
        .send_event(build(tx))
        .map_err(|_| "движок завершил работу".to_owned())?;
    let reply = tauri::async_runtime::spawn_blocking(move || {
        rx.recv_timeout(Duration::from_secs(30))
    })
    .await
    .map_err(|error| format!("ожидание ответа движка прервано: {error}"))?
    .map_err(|_| "движок не ответил на команду за 30 с".to_owned())?;
    match reply {
        Ok(snapshot) => Ok(scene_event_payload(&snapshot)),
        Err(error) => Err(error.to_string()),
    }
}

/// Импортирует растровый слой: диалог выбора файла показывает движок,
/// результат возвращается как свежий снимок сцены.
#[tauri::command]
async fn import_raster(state: State<'_, EngineState>) -> Result<Value, String> {
    send_panel_command(state, |reply| EngineCommand::ImportRaster { reply }).await
}

/// Выбирает растровый слой по индексу (`null` — сброс выбора).
#[tauri::command]
async fn select_raster(state: State<'_, EngineState>, index: Option<usize>) -> Result<Value, String> {
    send_panel_command(state, |reply| EngineCommand::SelectRaster { index, reply }).await
}

/// Удаляет растровый слой по индексу.
#[tauri::command]
async fn delete_raster(state: State<'_, EngineState>, index: usize) -> Result<Value, String> {
    send_panel_command(state, |reply| EngineCommand::DeleteRaster { index, reply }).await
}

/// Включает или выключает заливку поверхности сцены (галочка «Поверхность»;
/// движок не даёт снять последнюю из пары «Сетка»/«Поверхность»).
#[tauri::command]
async fn set_surface_visible(state: State<'_, EngineState>, visible: bool) -> Result<Value, String> {
    send_panel_command(state, |reply| EngineCommand::SetSurfaceVisible { visible, reply }).await
}

/// Включает или выключает каркас рёбер построенной сетки (галочка «Сетка»).
#[tauri::command]
async fn set_terrain_wireframe_visible(
    state: State<'_, EngineState>,
    visible: bool,
) -> Result<Value, String> {
    send_panel_command(state, |reply| EngineCommand::SetTerrainWireframeVisible {
        visible,
        reply,
    })
    .await
}

/// Построить или перестроить треугольную сетку поверхности.
#[tauri::command]
async fn build_terrain_surface(state: State<'_, EngineState>) -> Result<Value, String> {
    send_panel_command(state, |reply| EngineCommand::BuildTerrainSurface { reply }).await
}

/// Разбирает строку шага сетки: допускаются точка или запятая в дробной части,
/// число должно быть конечным и в пределах допустимого шага движка.
fn parse_surface_step(input: &str) -> Result<f32, String> {
    let normalized = input.trim().replace(',', ".");
    let parsed = normalized.parse::<f32>().map_err(|_| {
        format!("некорректный шаг сетки «{input}»: введите число от 20 до 500 м")
    })?;
    if !mamay_fpv::terrain::is_valid_surface_step(parsed) {
        return Err(format!("шаг сетки {input} вне диапазона: допустимо от 20 до 500 м"));
    }
    Ok(parsed)
}

/// Задаёт шаг построения сетки поверхности (строка из поля ввода панели).
#[tauri::command]
async fn set_surface_grid_step(
    state: State<'_, EngineState>,
    step: String,
) -> Result<Value, String> {
    let step_value = parse_surface_step(&step)?;
    send_panel_command(state, |reply| EngineCommand::SetSurfaceGridStep {
        step: step_value,
        reply,
    })
    .await
}

/// Задаёт порядок наложения заливки поверхности относительно растров.
#[tauri::command]
async fn set_surface_above_rasters(
    state: State<'_, EngineState>,
    above: bool,
) -> Result<Value, String> {
    send_panel_command(state, |reply| EngineCommand::SetSurfaceAboveRasters { above, reply }).await
}

/// Задаёт непрозрачность белой заливки поверхности (`0.0..=1.0`).
#[tauri::command]
async fn set_surface_opacity(
    state: State<'_, EngineState>,
    opacity: f32,
) -> Result<Value, String> {
    send_panel_command(state, |reply| EngineCommand::SetSurfaceOpacity { opacity, reply }).await
}

/// Включает или выключает отображение координатной сетки.
#[tauri::command]
async fn set_grid_visible(state: State<'_, EngineState>, visible: bool) -> Result<Value, String> {
    send_panel_command(state, |reply| EngineCommand::SetGridVisible { visible, reply }).await
}

/// Включает или выключает отображение всех растровых слоёв целиком.
#[tauri::command]
async fn set_rasters_visible(state: State<'_, EngineState>, visible: bool) -> Result<Value, String> {
    send_panel_command(state, |reply| EngineCommand::SetRastersVisible { visible, reply }).await
}

/// Включает или выключает отображение одного растрового слоя по индексу.
#[tauri::command]
async fn set_raster_visible(
    state: State<'_, EngineState>,
    index: usize,
    visible: bool,
) -> Result<Value, String> {
    send_panel_command(state, |reply| EngineCommand::SetRasterVisible {
        index,
        visible,
        reply,
    })
    .await
}

/// Задаёт непрозрачность слоя (`0.0..=1.0`) и включает режим полупрозрачности.
#[tauri::command]
async fn set_raster_layer_opacity(
    state: State<'_, EngineState>,
    index: usize,
    opacity: f32,
) -> Result<Value, String> {
    send_panel_command(state, |reply| EngineCommand::SetRasterLayerOpacity {
        index,
        opacity,
        reply,
    })
    .await
}

/// Включает или выключает режим полупрозрачности растров целиком.
#[tauri::command]
async fn set_raster_opacity_enabled(
    state: State<'_, EngineState>,
    enabled: bool,
) -> Result<Value, String> {
    send_panel_command(state, |reply| EngineCommand::SetRasterOpacityEnabled { enabled, reply }).await
}

/// Включает инструмент редактирования растра `kind` (`"move"`, `"rotate"`, `"scale"`) на слое `index`
/// или выключает активный режим (`index: null`). Режим хранится в движке.
#[tauri::command]
async fn set_raster_edit_mode(
    state: State<'_, EngineState>,
    kind: String,
    index: Option<usize>,
) -> Result<Value, String> {
    let kind = RasterEditKind::from_name(&kind)
        .ok_or_else(|| format!("неизвестный режим редактирования растра: {kind}"))?;
    send_panel_command(state, |reply| EngineCommand::SetRasterEditMode {
        kind,
        index,
        reply,
    })
    .await
}

/// Начинает постановку базисной линии на слое `index` или отменяет текущую
/// постановку (`index: null`), возвращая старую линию слоя.
#[tauri::command]
async fn set_baseline_placement(
    state: State<'_, EngineState>,
    index: Option<usize>,
) -> Result<Value, String> {
    send_panel_command(state, |reply| EngineCommand::SetBaselinePlacement {
        index,
        reply,
    })
    .await
}

/// Включает или выключает общий режим привязки по базисным линиям.
#[tauri::command]
async fn set_baseline_mode_enabled(
    state: State<'_, EngineState>,
    enabled: bool,
) -> Result<Value, String> {
    send_panel_command(state, |reply| EngineCommand::SetBaselineModeEnabled { enabled, reply }).await
}

/// Задаёт галочки «Масштабировать» и «Поворачивать» у слоя `index`.
#[tauri::command]
async fn set_baseline_options(
    state: State<'_, EngineState>,
    index: usize,
    scale: bool,
    rotate: bool,
) -> Result<Value, String> {
    send_panel_command(state, |reply| EngineCommand::SetBaselineOptions {
        index,
        scale,
        rotate,
        reply,
    })
    .await
}

/// Включает или выключает групповой сдвиг всех растров разом.
#[tauri::command]
async fn set_group_move_enabled(
    state: State<'_, EngineState>,
    enabled: bool,
) -> Result<Value, String> {
    send_panel_command(state, |reply| EngineCommand::SetGroupMoveEnabled { enabled, reply }).await
}

/// Начинает указание двух опорных точек для группового масштабирования или
/// сбрасывает уже указанные точки и начинает заново («Указать заново»).
#[tauri::command]
async fn start_group_scale(state: State<'_, EngineState>) -> Result<Value, String> {
    send_panel_command(state, |reply| EngineCommand::StartGroupScale { reply }).await
}

/// Применяет групповой масштаб всех растров по двум опорным точкам и введённой
/// строке расстояния в метрах (допускаются разделители `.` и `,`).
#[tauri::command]
async fn apply_group_scale(
    state: State<'_, EngineState>,
    meters: String,
) -> Result<Value, String> {
    send_panel_command(state, |reply| EngineCommand::ApplyGroupScale { meters, reply }).await
}

/// Переставляет растровый слой документа `index` выше (`up = true`) или ниже
/// (`up = false`) в порядке наложения на сцене и в списке панели.
#[tauri::command]
async fn move_raster_layer(
    state: State<'_, EngineState>,
    index: usize,
    up: bool,
) -> Result<Value, String> {
    send_panel_command(state, |reply| EngineCommand::MoveRasterLayer {
        index,
        up,
        reply,
    })
    .await
}

/// Сохраняет сцену в JSON. При `save_as = false` движок пишет в известный путь
/// (или спрашивает его при первом сохранении), при `save_as = true` — диалог.
#[tauri::command]
async fn save_scene(state: State<'_, EngineState>, save_as: bool) -> Result<Value, String> {
    send_panel_command(state, |reply| EngineCommand::SaveScene { save_as, reply }).await
}

/// Загружает сцену из выбранного через диалог JSON-файла.
#[tauri::command]
async fn load_scene(state: State<'_, EngineState>) -> Result<Value, String> {
    send_panel_command(state, |reply| EngineCommand::LoadScene { reply }).await
}

/// Отменяет последнюю операцию с растрами.
#[tauri::command]
async fn undo_operation(state: State<'_, EngineState>) -> Result<Value, String> {
    send_panel_command(state, |reply| EngineCommand::Undo { reply }).await
}

/// Повторяет ранее отменённую операцию с растрами.
#[tauri::command]
async fn redo_operation(state: State<'_, EngineState>) -> Result<Value, String> {
    send_panel_command(state, |reply| EngineCommand::Redo { reply }).await
}

/// Включает или выключает отображение структурных линий (при выключении
/// отменяет активный черновик).
#[tauri::command]
async fn set_structural_lines_visible(
    state: State<'_, EngineState>,
    visible: bool,
) -> Result<Value, String> {
    send_panel_command(state, |reply| EngineCommand::SetStructuralLinesVisible {
        visible,
        reply,
    })
    .await
}

/// Начинает рисование новой структурной линии.
#[tauri::command]
async fn start_structural_line(state: State<'_, EngineState>) -> Result<Value, String> {
    send_panel_command(state, |reply| EngineCommand::StartStructuralLine { reply }).await
}

/// Отменяет активный черновик структурной линии (кнопка «Удалить» при рисовании).
#[tauri::command]
async fn cancel_structural_line(state: State<'_, EngineState>) -> Result<Value, String> {
    send_panel_command(state, |reply| EngineCommand::CancelStructuralLine { reply }).await
}

/// Сохраняет активный черновик структурной линии в документ (кнопка «Сохранить»).
#[tauri::command]
async fn save_structural_line(state: State<'_, EngineState>) -> Result<Value, String> {
    send_panel_command(state, |reply| EngineCommand::SaveStructuralLine { reply }).await
}

/// Задаёт цвет активного черновика структурной линии (`#rrggbb`).
#[tauri::command]
async fn set_structural_line_color(
    state: State<'_, EngineState>,
    color: String,
) -> Result<Value, String> {
    send_panel_command(state, |reply| EngineCommand::SetStructuralLineColor {
        color,
        reply,
    })
    .await
}

/// Сохраняет (закрывает) редактирование выделенной структурной линии: снимает
/// её выделение (кнопка «Сохранить» и `Enter` в сцене).
#[tauri::command]
async fn save_selected_structural_line(
    state: State<'_, EngineState>,
) -> Result<Value, String> {
    send_panel_command(state, |reply| EngineCommand::SaveSelectedStructuralLine { reply }).await
}

/// Удаляет выделенную структурную линию целиком одним шагом истории.
#[tauri::command]
async fn delete_selected_structural_line(
    state: State<'_, EngineState>,
) -> Result<Value, String> {
    send_panel_command(state, |reply| EngineCommand::DeleteSelectedStructuralLine { reply }).await
}

/// Удаляет выбранную вершину в выделенной структурной линии (если точек > 2).
#[tauri::command]
async fn delete_selected_structural_vertex(
    state: State<'_, EngineState>,
) -> Result<Value, String> {
    send_panel_command(state, |reply| EngineCommand::DeleteSelectedStructuralVertex { reply }).await
}

/// Задаёт цвет выделенной структурной линии на лету (`#rrggbb`).
#[tauri::command]
async fn set_selected_structural_line_color(
    state: State<'_, EngineState>,
    color: String,
) -> Result<Value, String> {
    send_panel_command(state, |reply| EngineCommand::SetSelectedStructuralLineColor {
        color,
        reply,
    })
    .await
}

/// Начинает продолжение выделенной структурной линии от начала или от конца.
#[tauri::command]
async fn start_structural_line_continuation(
    state: State<'_, EngineState>,
    from_start: bool,
) -> Result<Value, String> {
    send_panel_command(state, |reply| EngineCommand::StartStructuralLineContinuation {
        from_start,
        reply,
    })
    .await
}

/// Выходит из режима продолжения обратно к выделенной линии, оставляя новые точки.
#[tauri::command]
async fn exit_structural_line_continuation(
    state: State<'_, EngineState>,
) -> Result<Value, String> {
    send_panel_command(state, |reply| EngineCommand::ExitStructuralLineContinuation { reply }).await
}

/// Создаёт сцену: React отправляет команду после монтирования панели,
/// движок создаёт окно сцены и GPU-ресурсы. Геометрия окна вычисляется от
/// текущей рабочей области, чтобы сцена заняла пространство справа от
/// панели без перекрытия. Команда дожидается подтверждения движка и
/// возвращает снимок состояния: push-событие `started` могло уйти до
/// подписки панели, и она не должна считать отправку успешным выполнением.
#[tauri::command]
async fn new_scene(state: State<'_, EngineState>, app: AppHandle) -> Result<Value, String> {
    let geometry = scene_geometry(&app);
    send_panel_command(state, |reply| EngineCommand::NewScene {
        geometry,
        reply: Some(reply),
    })
    .await
}

/// Ждёт завершения потока движка с ограничением по времени. В норме поток
/// завершается за доли секунды (Shutdown → выход из цикла → очистка GPU) и
/// выполняется полный `join`. Если очистка GPU затянулась (например, окно
/// сцены закрыто прямо перед выходом), панель не блокируется бесконечно:
/// процесс завершается, а ОС освобождает поток и его ресурсы.
fn join_engine_thread(join: std::thread::JoinHandle<()>) {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(join.join());
    });
    match rx.recv_timeout(Duration::from_secs(5)) {
        Ok(Ok(())) => {}
        Ok(Err(_)) => eprintln!("[panel] поток движка завершился с паникой при остановке"),
        Err(mpsc::RecvTimeoutError::Timeout) => eprintln!(
            "[panel] поток движка не завершился за 5 с: выходим без ожидания"
        ),
        Err(mpsc::RecvTimeoutError::Disconnected) => {}
    }
}

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            engine_status,
            scene_snapshot,
            new_scene,
            import_raster,
            select_raster,
            delete_raster,
            set_surface_visible,
            set_terrain_wireframe_visible,
            build_terrain_surface,
            set_surface_grid_step,
            set_surface_above_rasters,
            set_surface_opacity,
            set_grid_visible,
            set_rasters_visible,
            set_raster_visible,
            set_raster_edit_mode,
            set_baseline_placement,
            set_baseline_mode_enabled,
            set_baseline_options,
            set_group_move_enabled,
            start_group_scale,
            apply_group_scale,
            move_raster_layer,
            set_raster_layer_opacity,
            set_raster_opacity_enabled,
            save_scene,
            load_scene,
            undo_operation,
            redo_operation,
            set_structural_lines_visible,
            start_structural_line,
            cancel_structural_line,
            save_structural_line,
            set_structural_line_color,
            save_selected_structural_line,
            delete_selected_structural_line,
            delete_selected_structural_vertex,
            set_selected_structural_line_color,
            start_structural_line_continuation,
            exit_structural_line_continuation
        ])
        .setup(|app| {
            let handle = app.handle().clone();
            if let Some(panel) = panel_geometry(&handle) {
                position_panel(&handle, &panel);
            }
            let last_event: Arc<Mutex<Option<EngineEvent>>> = Arc::new(Mutex::new(None));
            let last_event_for_sink = Arc::clone(&last_event);
            let last_scene: Arc<Mutex<Option<SceneSnapshot>>> = Arc::new(Mutex::new(None));
            let last_scene_for_sink = Arc::clone(&last_scene);

            let spawn = match engine::spawn_engine(Arc::new(move |event| {
                // Снимки сцены не являются «состоянием движка»: статус панели
                // хранит только события жизненного цикла, снимки — отдельно.
                if !matches!(event, EngineEvent::SceneChanged(_)) {
                    *last_event_for_sink
                        .lock()
                        .expect("блокировка события движка") = Some(event.clone());
                }
                emit_engine_event(&handle, &event, &last_scene_for_sink);
            })) {
                Ok(spawn) => spawn,
                Err(error) => {
                    // Поток не создан: показываем ошибку в панели, сама панель
                    // остаётся работоспособной.
                    let failed = EngineEvent::Failed(format!(
                        "не удалось создать поток движка: {error}"
                    ));
                    *last_event.lock().expect("блокировка события движка") = Some(failed.clone());
                    emit_engine_event(app.handle(), &failed, &last_scene);
                    app.manage(EngineState {
                        proxy: Mutex::new(None),
                        join: Mutex::new(None),
                        last_event,
                        last_scene,
                    });
                    return Ok(());
                }
            };

            // Поток движка отправляет прокси сразу после построения цикла
            // событий, до создания окна сцены: ожидание короткое. Ошибка
            // приёма означает, что поток уже завершился с событием
            // `Failed`/`Panicked`, которое ушло в панель выше.
            let proxy = spawn.proxy.recv().ok();
            app.manage(EngineState {
                proxy: Mutex::new(proxy),
                join: Mutex::new(Some(spawn.join)),
                last_event,
                last_scene,
            });
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("не удалось создать приложение панели")
        .run(|app_handle, event| {
            if let RunEvent::ExitRequested { .. } = event {
                eprintln!("[panel] ExitRequested: завершаем движок");
                // Закрытие панели: корректно завершаем движок и дожидаемся
                // его потока, чтобы не оставлять его незавершённым.
                let state = app_handle.state::<EngineState>();
                if let Some(proxy) = state.proxy.lock().expect("блокировка прокси").take() {
                    let sent = proxy.send_event(EngineCommand::Shutdown);
                    eprintln!("[panel] Shutdown отправлен: {:?}", sent.is_ok());
                }
                if let Some(join) = state.join.lock().expect("блокировка потока").take() {
                    join_engine_thread(join);
                }
                eprintln!("[panel] движок остановлен, выходим");
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_places_panel_left_and_scene_in_remaining_space() {
        // Рабочая область 1920 × 1040 с началом в (0, 0).
        let (panel, scene) = layout_work_area((0, 0, 1920, 1040));
        assert_eq!(
            panel,
            SceneWindowGeometry {
                x: 0,
                y: 0,
                width: 380,
                height: 1040
            }
        );
        assert_eq!(
            scene,
            SceneWindowGeometry {
                x: 380,
                y: 0,
                width: 1540,
                height: 1040
            }
        );
        // Нет перекрытия по горизонтали: сцена начинается там, где кончается панель.
        assert_eq!(panel.x + panel.width as i32, scene.x);
        // Вся рабочая область покрыта без зазоров и выступов.
        assert_eq!(panel.x, 0);
        assert_eq!(panel.y, scene.y);
        assert_eq!(panel.height, scene.height);
        assert_eq!(scene.x + scene.width as i32, 1920);
    }

    #[test]
    fn layout_respects_work_area_offset() {
        // Второй монитор справа: рабочая область начинается с (1920, 0).
        let (panel, scene) = layout_work_area((1920, 0, 2560, 1400));
        assert_eq!((panel.x, panel.width), (1920, 380));
        assert_eq!((scene.x, scene.width), (2300, 2180));
        assert_eq!(panel.height, 1400);
    }

    #[test]
    fn layout_keeps_minimum_scene_width_on_narrow_screens() {
        let (panel, scene) = layout_work_area((0, 0, 500, 800));
        assert_eq!(panel.width, 380);
        assert!(scene.width >= 320, "сцена слишком узкая: {}", scene.width);
        assert_eq!(scene.x, 380);
    }

    #[test]
    fn payload_maps_all_engine_events_to_typed_json() {
        assert_eq!(engine_event_payload(&EngineEvent::Ready), json!({ "type": "ready" }));
        assert_eq!(engine_event_payload(&EngineEvent::Started), json!({ "type": "started" }));
        assert_eq!(
            engine_event_payload(&EngineEvent::SceneWindowClosed),
            json!({ "type": "scene-window-closed" })
        );
        assert_eq!(engine_event_payload(&EngineEvent::Stopped), json!({ "type": "stopped" }));
        assert_eq!(
            engine_event_payload(&EngineEvent::Failed("нет GPU".to_owned())),
            json!({ "type": "failed", "message": "нет GPU" })
        );
        assert_eq!(
            engine_event_payload(&EngineEvent::Panicked("паника".to_owned())),
            json!({ "type": "panicked", "message": "паника" })
        );
    }

    fn test_snapshot() -> SceneSnapshot {
        SceneSnapshot {
            layers: vec![mamay_fpv::panel::RasterLayerDto {
                index: 0,
                name: "орто".to_owned(),
                path: "ortho.png".to_owned(),
                opacity: 1.0,
                visible: true,
                bounds: mamay_fpv::panel::RectDto {
                    min_x: -500.0,
                    min_y: -250.0,
                    max_x: 500.0,
                    max_y: 250.0,
                },
                rotation: 0.0,
                has_baseline: false,
                baseline_scale: true,
                baseline_rotate: true,
                image_missing: false,
            }],
            selected: Some(0),
            show_surface: true,
            show_wireframe: false,
            surface_above_rasters: false,
            surface_opacity: 1.0,
            surface_grid_step: 50.0,
            surface_built: false,
            surface_dirty: false,
            surface_vertex_count: 0,
            surface_triangle_count: 0,
            show_grid: true,
            show_rasters: true,
            baseline_mode_enabled: false,
            group_move_enabled: false,
            raster_opacity_enabled: false,
            edit_mode: None,
            baseline_placement: None,
            group_scale: None,
            show_structural_lines: true,
            structural_line_draft: None,
            selected_structural_line: None,
            scene_path: None,
            can_undo: false,
            can_redo: false,
        }
    }

    #[test]
    fn scene_event_payload_serializes_snapshot_for_react() {
        let value = scene_event_payload(&test_snapshot());
        assert_eq!(value["selected"], json!(0));
        assert_eq!(value["show_surface"], json!(true));
        assert_eq!(value["show_grid"], json!(true));
        assert_eq!(value["raster_opacity_enabled"], json!(false));
        assert_eq!(value["show_rasters"], json!(true));
        assert_eq!(value["baseline_mode_enabled"], json!(false));
        assert_eq!(value["group_move_enabled"], json!(false));
        assert_eq!(value["group_scale"], Value::Null);
        assert_eq!(value["show_structural_lines"], json!(true));
        assert_eq!(value["structural_line_draft"], Value::Null);
        assert_eq!(value["selected_structural_line"], Value::Null);
        assert_eq!(value["edit_mode"], Value::Null);
        assert_eq!(value["baseline_placement"], Value::Null);
        assert_eq!(value["scene_path"], Value::Null);
        assert_eq!(value["can_undo"], json!(false));
        assert_eq!(value["can_redo"], json!(false));
        let layer = &value["layers"][0];
        assert_eq!(layer["baseline_scale"], json!(true));
        assert_eq!(layer["baseline_rotate"], json!(true));
        assert_eq!(layer["has_baseline"], json!(false));
        assert_eq!(layer["image_missing"], json!(false));
        assert_eq!(layer["index"], json!(0));
        assert_eq!(layer["name"], json!("орто"));
        assert_eq!(layer["path"], json!("ortho.png"));
        assert_eq!(layer["opacity"], json!(1.0));
        assert_eq!(layer["visible"], json!(true));
        assert_eq!(layer["rotation"], json!(0.0));
        assert_eq!(layer["bounds"]["min_x"], json!(-500.0));
        assert_eq!(layer["bounds"]["max_y"], json!(250.0));

        let mut active = test_snapshot();
        active.edit_mode = Some(mamay_fpv::panel::RasterEditModeDto {
            kind: RasterEditKind::Move,
            layer: 1,
        });
        let value = scene_event_payload(&active);
        assert_eq!(value["edit_mode"], json!({"kind": "move", "layer": 1}));

        let mut structural_draft = test_snapshot();
        structural_draft.structural_line_draft = Some(mamay_fpv::panel::StructuralLineDraftDto {
            point_count: 2,
            color: "#00e5b0".to_owned(),
            can_save: true,
        });
        let value = scene_event_payload(&structural_draft);
        assert_eq!(
            value["structural_line_draft"],
            json!({"point_count": 2, "color": "#00e5b0", "can_save": true})
        );

        let mut selected_line = test_snapshot();
        selected_line.selected_structural_line = Some(mamay_fpv::panel::SelectedStructuralLineDto {
            index: 1,
            point_count: 3,
            color: "#ff4400".to_owned(),
            selected_vertex: Some(2),
            can_delete_vertex: true,
            continuation: None,
            embedded: false,
        });
        assert_eq!(
            scene_event_payload(&selected_line)["selected_structural_line"],
            json!({"index": 1, "point_count": 3, "color": "#ff4400", "selected_vertex": 2, "can_delete_vertex": true, "continuation": null, "embedded": false})
        );
        let mut built = test_snapshot();
        built.show_wireframe = true;
        built.surface_above_rasters = true;
        built.surface_opacity = 0.5;
        built.surface_built = true;
        built.surface_vertex_count = 6561;
        built.surface_triangle_count = 12800;
        let value = scene_event_payload(&built);
        assert_eq!(value["show_wireframe"], json!(true));
        assert_eq!(value["surface_above_rasters"], json!(true));
        assert_eq!(value["surface_opacity"], json!(0.5));
        assert_eq!(value["surface_built"], json!(true));
        assert_eq!(value["surface_vertex_count"], json!(6561));
        assert_eq!(value["surface_triangle_count"], json!(12800));
        selected_line
            .selected_structural_line
            .as_mut()
            .unwrap()
            .continuation = Some(mamay_fpv::panel::StructuralLineContinuationDto {
                from_start: true,
                added_count: 2,
            });
        assert_eq!(
            scene_event_payload(&selected_line)["selected_structural_line"]["continuation"],
            json!({"from_start": true, "added_count": 2})
        );
        let mut hidden = test_snapshot();
        hidden.show_structural_lines = false;
        assert_eq!(scene_event_payload(&hidden)["show_structural_lines"], json!(false));

        let mut group_move = test_snapshot();
        group_move.group_move_enabled = true;
        let value = scene_event_payload(&group_move);
        assert_eq!(value["group_move_enabled"], json!(true));

        let mut group_scale = test_snapshot();
        group_scale.group_scale = Some(mamay_fpv::panel::GroupScaleDto {
            pointing: false,
            has_point_a: true,
            has_points: true,
            length_meters: Some(125.5),
        });
        let value = scene_event_payload(&group_scale);
        assert_eq!(
            value["group_scale"],
            json!({
                "pointing": false,
                "has_point_a": true,
                "has_points": true,
                "length_meters": 125.5
            })
        );
    }

    #[test]
    fn surface_step_parser_accepts_valid_and_rejects_bad_input() {
        assert_eq!(parse_surface_step("50").unwrap(), 50.0);
        assert_eq!(parse_surface_step(" 25,5 ").unwrap(), 25.5);
        for bad in ["", "abc", "0", "-10", "10", "500.5", "1000", "NaN", "inf"] {
            assert!(parse_surface_step(bad).is_err(), "должно быть отклонено: {bad}");
        }
    }

    #[test]
    fn unknown_edit_kind_is_rejected_before_sending() {
        assert_eq!(RasterEditKind::from_name("unknown"), None);
        assert_eq!(RasterEditKind::from_name("move"), Some(RasterEditKind::Move));
        assert_eq!(RasterEditKind::from_name("rotate"), Some(RasterEditKind::Rotate));
        assert_eq!(RasterEditKind::from_name("scale"), Some(RasterEditKind::Scale));
    }

    #[test]
    fn engine_event_payload_maps_scene_changed_to_snapshot_json() {
        let value = engine_event_payload(&EngineEvent::SceneChanged(Box::new(test_snapshot())));
        assert_eq!(value["selected"], json!(Some(0)));
        assert_eq!(value["layers"].as_array().expect("список слоёв").len(), 1);
    }

    #[test]
    fn panel_error_converts_to_readable_message() {
        let message = mamay_fpv::panel::PanelError::InvalidLayerIndex { index: 3 }.to_string();
        assert!(message.contains('3'), "нет индекса: {message}");
        let message = mamay_fpv::panel::PanelError::NoSceneWindow.to_string();
        assert!(message.contains("окно сцены"), "нет контекста: {message}");
        let message = mamay_fpv::panel::PanelError::SceneIo("файл не найден".to_owned()).to_string();
        assert_eq!(message, "файл не найден");
    }
}
