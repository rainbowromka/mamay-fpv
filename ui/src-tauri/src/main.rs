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
/// join-хендл потока и последнее событие состояния (для запроса статуса
/// React при монтировании: push-события, ушедшие раньше подписки, теряются).
struct EngineState {
    proxy: Mutex<Option<EventLoopProxy<EngineCommand>>>,
    join: Mutex<Option<std::thread::JoinHandle<()>>>,
    last_event: Arc<Mutex<Option<EngineEvent>>>,
}

/// Сериализует событие состояния движка в JSON для React: дисциплина
/// `type` + `message` соответствует `EngineEventPayload` в `ui/src/App.tsx`.
fn engine_event_payload(event: &EngineEvent) -> Value {
    match event {
        EngineEvent::Ready => json!({ "type": "ready" }),
        EngineEvent::Started => json!({ "type": "started" }),
        EngineEvent::SceneWindowClosed => json!({ "type": "scene-window-closed" }),
        EngineEvent::Stopped => json!({ "type": "stopped" }),
        EngineEvent::Failed(message) => json!({ "type": "failed", "message": message }),
        EngineEvent::Panicked(message) => json!({ "type": "panicked", "message": message }),
    }
}

/// Пересылает событие состояния движка в React; сбой отправки означает, что
/// окно панели уже закрыто — игнорируется.
fn emit_engine_event(handle: &AppHandle, event: &EngineEvent) {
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

/// Создаёт сцену: React отправляет команду после монтирования панели,
/// движок создаёт окно сцены и GPU-ресурсы. Геометрия окна вычисляется от
/// текущей рабочей области, чтобы сцена заняла пространство справа от
/// панели без перекрытия.
#[tauri::command]
fn new_scene(state: State<'_, EngineState>, app: AppHandle) -> Result<(), String> {
    let proxy = state
        .proxy
        .lock()
        .expect("блокировка прокси")
        .clone()
        .ok_or_else(|| "движок недоступен".to_owned())?;
    proxy
        .send_event(EngineCommand::NewScene {
            geometry: scene_geometry(&app),
        })
        .map_err(|_| "движок завершил работу".to_owned())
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
        .invoke_handler(tauri::generate_handler![engine_status, new_scene])
        .setup(|app| {
            let handle = app.handle().clone();
            if let Some(panel) = panel_geometry(&handle) {
                position_panel(&handle, &panel);
            }
            let last_event: Arc<Mutex<Option<EngineEvent>>> = Arc::new(Mutex::new(None));
            let last_event_for_sink = Arc::clone(&last_event);

            let spawn = match engine::spawn_engine(Arc::new(move |event| {
                *last_event_for_sink
                    .lock()
                    .expect("блокировка события движка") = Some(event.clone());
                emit_engine_event(&handle, &event);
            })) {
                Ok(spawn) => spawn,
                Err(error) => {
                    // Поток не создан: показываем ошибку в панели, сама панель
                    // остаётся работоспособной.
                    emit_engine_event(
                        app.handle(),
                        &EngineEvent::Failed(format!(
                            "не удалось создать поток движка: {error}"
                        )),
                    );
                    app.manage(EngineState {
                        proxy: Mutex::new(None),
                        join: Mutex::new(None),
                        last_event,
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
}
