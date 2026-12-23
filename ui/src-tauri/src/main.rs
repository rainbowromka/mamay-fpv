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

use mamay_fpv::engine::{self, EngineCommand, EngineEvent};
use serde_json::{Value, json};
use tauri::{AppHandle, Emitter, Manager, RunEvent, State};
use winit::event_loop::EventLoopProxy;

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
        .invoke_handler(tauri::generate_handler![engine_status])
        .setup(|app| {
            let handle = app.handle().clone();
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
    fn payload_maps_all_engine_events_to_typed_json() {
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
