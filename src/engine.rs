//! Поток движка и связь с панелью редактора.
//!
//! Движок работает в собственном потоке: он создаёт `winit::EventLoop<EngineCommand>`
//! (на Windows — с `with_any_thread(true)`), окно сцены, GPU-ресурсы и цикл
//! рендеринга (см. `docs/AI.md`, раздел 7). Панель Tauri получает
//! `EventLoopProxy<EngineCommand>` для команд и замыкание-приёмник
//! `EngineEvent` для событий состояния; сам движок не зависит от Tauri.

use std::panic::{self, AssertUnwindSafe};
use std::sync::{Arc, Mutex, Once, mpsc};

use winit::event_loop::{EventLoop, EventLoopProxy};
#[cfg(windows)]
use winit::platform::windows::EventLoopBuilderExtWindows;

use crate::app::{self, AppError};
use crate::panel::{ReplySender, SceneSnapshot};
use crate::raster_edit::RasterEditKind;

/// Команды панели редактора. Отправляются через `EventLoopProxy` и
/// выполняются в `App::user_event` в потоке движка. Варианты с `reply`
/// отвечают на конкретный `invoke` панели через канал; `NewScene` и
/// `Shutdown` — асинхронные команды без ответа.
#[derive(Debug)]
pub enum EngineCommand {
    /// Создать окно сцены и GPU-ресурсы. Геометрия окна приходит от панели;
    /// `None` — размеры по умолчанию. Повторная команда с созданным окном
    /// только обновляет запомненную геометрию. `reply` — канал подтверждения
    /// для панели: движок отвечает снимком состояния, когда окно создано (или
    /// ошибкой, если создать его не удалось). `None` — без ожидания
    /// (внутренние вызовы и тесты).
    NewScene {
        geometry: Option<SceneWindowGeometry>,
        reply: Option<ReplySender>,
    },
    /// Корректно завершить цикл движка и его поток.
    Shutdown,
    /// Показать диалог выбора файла, импортировать растр в документ и GPU.
    /// Отмена диалога отвечает текущим снимком без изменений.
    ImportRaster { reply: ReplySender },
    /// Выбрать растровый слой по индексу (`None` — сброс выбора).
    SelectRaster { index: Option<usize>, reply: ReplySender },
    /// Удалить растровый слой по индексу из документа и GPU.
    DeleteRaster { index: usize, reply: ReplySender },
    /// Включить или выключить отображение поверхности сцены (галочка «Поверхность»).
    /// Последняя из пары «Сетка»/«Поверхность» не снимается.
    SetSurfaceVisible { visible: bool, reply: ReplySender },
    /// Включить или выключить каркас построенной сетки поверхности (галочка «Сетка»).
    SetTerrainWireframeVisible { visible: bool, reply: ReplySender },
    /// Построить или перестроить треугольную сетку поверхности по текущему шагу
    /// и структурным линиям (один шаг истории).
    BuildTerrainSurface { reply: ReplySender },
    /// Задать шаг построения сетки поверхности (20…500 м, сетка не перестраивается).
    SetSurfaceGridStep { step: f32, reply: ReplySender },
    /// Рисовать заливку поверхности поверх растровых слоёв или под ними.
    SetSurfaceAboveRasters { above: bool, reply: ReplySender },
    /// Непрозрачность белой заливки поверхности (0.0…1.0).
    SetSurfaceOpacity { opacity: f32, reply: ReplySender },
    /// Включить или выключить отображение координатной сетки.
    SetGridVisible { visible: bool, reply: ReplySender },
    /// Включить или выключить отображение всех растровых слоёв сразу.
    SetRastersVisible { visible: bool, reply: ReplySender },
    /// Включить или выключить индивидуальную видимость растрового слоя.
    SetRasterVisible { index: usize, visible: bool, reply: ReplySender },
    /// Включить режим редактирования растра `kind` на слое `index` (выбирая
    /// этот слой) или выключить активный режим (`index: None`, выбор и позиция
    /// слоя при этом сохраняются).
    SetRasterEditMode { kind: RasterEditKind, index: Option<usize>, reply: ReplySender },
    /// Начать постановку базисной линии на слое `index` (сбрасывает старую линию
    /// этого слоя в резерв до завершения или отмены) или отменить текущую
    /// постановку (`index: None`).
    SetBaselinePlacement { index: Option<usize>, reply: ReplySender },
    /// Включить или выключить общий режим привязки по базисным линиям
    /// (показ линий и квадратиков и захват точек у всех видимых растров).
    SetBaselineModeEnabled { enabled: bool, reply: ReplySender },
    /// Установить галочки «Масштабировать» (`scale`) и «Поворачивать» (`rotate`)
    /// у слоя `index` для перетаскивания точек его базисной линии.
    SetBaselineOptions { index: usize, scale: bool, rotate: bool, reply: ReplySender },
    /// Включить или выключить групповой сдвиг всех растров разом (перетаскивание
    /// от любой точки сцены двигает центры всех слоёв, включая скрытые).
    SetGroupMoveEnabled { enabled: bool, reply: ReplySender },
    /// Начать указание двух опорных точек для группового масштабирования
    /// (или сбросить текущие точки и начать указание заново). Документ сцены
    /// на этом этапе не меняется.
    StartGroupScale { reply: ReplySender },
    /// Применить групповой масштаб по текущим двум точкам сессии и введённому
    /// расстоянию в метрах (`meters` — строка из поля ввода, допускаются `.` и `,`).
    ApplyGroupScale { meters: String, reply: ReplySender },
    /// Переставить растровый слой документа `index` на одну позицию выше
    /// (`up = true`, ближе к концу `raster_layers` и вверх по списку панели)
    /// или ниже (`up = false`) на сцене с синхронной перестановкой GPU-растра.
    MoveRasterLayer { index: usize, up: bool, reply: ReplySender },
    /// Установить непрозрачность слоя `index` (`0.0..=1.0`) и автоматически
    /// включить режим полупрозрачности (ползунок в карточке).
    SetRasterLayerOpacity { index: usize, opacity: f32, reply: ReplySender },
    /// Включить или выключить режим полупрозрачности целиком (значения
    /// `opacity` слоёв при выключении сохраняются).
    SetRasterOpacityEnabled { enabled: bool, reply: ReplySender },
    /// Сохранить сцену в JSON. `save_as = false` пишет в известный путь
    /// (`scene_path`), а при его отсутствии показывает диалог; `save_as = true`
    /// всегда показывает диалог «Сохранить как…». Отмена диалога — текущий
    /// снимок без изменений.
    SaveScene { save_as: bool, reply: ReplySender },
    /// Загрузить сцену из JSON через диалог выбора файла. Отмена диалога —
    /// текущий снимок без изменений; ошибка файла — `PanelError::SceneIo`.
    LoadScene { reply: ReplySender },
    /// Отменить последнюю операцию редактирования растров.
    Undo { reply: ReplySender },
    /// Повторить ранее отменённую операцию редактирования растров.
    Redo { reply: ReplySender },
    /// Включить или выключить отображение структурных линий (при выключении
    /// активный черновик отменяется).
    SetStructuralLinesVisible { visible: bool, reply: ReplySender },
    /// Начать новый черновик структурной линии (сбрасывает выделение растра и
    /// выключает с откатом растровые режимы и жесты).
    StartStructuralLine { reply: ReplySender },
    /// Отменить активный черновик структурной линии без изменения документа
    /// и истории (кнопка «Удалить» в подпанели рисования).
    CancelStructuralLine { reply: ReplySender },
    /// Сохранить активный черновик при числе точек `>= 2` в документ сцены
    /// одним шагом истории и завершить рисование.
    SaveStructuralLine { reply: ReplySender },
    /// Изменить текущий цвет активного черновика (`color` — строка `#rrggbb`).
    SetStructuralLineColor { color: String, reply: ReplySender },
    /// Завершить редактирование выделенной структурной линии и снять её
    /// выделение (действие кнопки «Сохранить» и клавиши `Enter`). Правки уже
    /// применены в документе на лету.
    SaveSelectedStructuralLine { reply: ReplySender },
    /// Удалить выделенную структурную линию целиком из документа одним шагом
    /// истории (кнопка «Удалить» в карточке выбранной линии).
    DeleteSelectedStructuralLine { reply: ReplySender },
    /// Удалить выбранную в выделенной линии вершину, если точек больше 2
    /// (действие кнопки «Удалить вершину» и клавиши `Del`).
    DeleteSelectedStructuralVertex { reply: ReplySender },
    /// Изменить цвет выделенной структурной линии на лету (`color` — `#rrggbb`).
    SetSelectedStructuralLineColor { color: String, reply: ReplySender },
    /// Начать продолжение выделенной структурной линии от начала
    /// (`from_start = true`) или от конца (`false`).
    StartStructuralLineContinuation { from_start: bool, reply: ReplySender },
    /// Выйти из режима продолжения обратно к выделенной линии, сохранив все
    /// поставленные точки (кнопка «Выйти из продолжения» и первый `Esc`).
    ExitStructuralLineContinuation { reply: ReplySender },
    /// Ответить текущим снимком состояния без изменений (начальный снимок
    /// для панели при монтировании).
    RequestSnapshot { reply: ReplySender },
}

/// Прямоугольная область экрана в физических пикселях: начальная
/// геометрия окна. `None` — размеры по умолчанию (диагностический
/// запуск движка без панели).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SceneWindowGeometry {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// События состояния движка, которые панель показывает пользователю.
#[derive(Clone, Debug, PartialEq)]
pub enum EngineEvent {
    /// Цикл движка запущен и ждёт команд панели; окно сцены ещё не создано.
    Ready,
    /// Движок инициализировал окно сцены и GPU-ресурсы.
    Started,
    /// Пользователь закрыл окно сцены: цикл движка завершается.
    SceneWindowClosed,
    /// Цикл движка завершился без ошибки (обычно после `Shutdown`).
    Stopped,
    /// Движок завершился с ошибкой инициализации или работы.
    Failed(String),
    /// Поток движка паниковал; текст — сообщение паники.
    Panicked(String),
    /// Снимок состояния сцены изменился (импорт, выбор, удаление слоя,
    /// горячие клавиши окна сцены): панель обновляет отображаемый список.
    SceneChanged(Box<SceneSnapshot>),
}

/// Результат запуска потока движка: join-хендл потока и приёмник, из
/// которого после построения цикла можно забрать `EventLoopProxy` для
/// отправки команд.
pub struct EngineSpawn {
    pub join: std::thread::JoinHandle<()>,
    pub proxy: mpsc::Receiver<EventLoopProxy<EngineCommand>>,
}

/// Сообщение последней паники потока движка: перехватчик ставится один раз
/// на процесс, второй поток движка в приложении не создаётся.
static PANIC_MESSAGE: Mutex<Option<String>> = Mutex::new(None);
static PANIC_HOOK_SET: Once = Once::new();

/// Момент запуска процесса для меток времени в диагностических сообщениях.
static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

fn stamp() -> String {
    let start = START.get_or_init(std::time::Instant::now);
    format!("{:>7.3}s", start.elapsed().as_secs_f64())
}

/// Формирует читаемый текст паники из `PanicHookInfo`.
fn panic_text(info: &panic::PanicHookInfo<'_>) -> String {
    let payload = if let Some(text) = info.payload().downcast_ref::<&str>() {
        (*text).to_owned()
    } else if let Some(text) = info.payload().downcast_ref::<String>() {
        text.clone()
    } else {
        "неизвестная паника".to_owned()
    };
    match info.location() {
        Some(location) => format!("{payload} ({location})"),
        None => payload,
    }
}

/// Ставит процессный перехватчик паник, запоминающий сообщение последней
/// паники для последующей передачи в панель. Существующий перехватчик
/// сохраняется и вызывается после записи сообщения.
fn install_panic_hook() {
    PANIC_HOOK_SET.call_once(|| {
        let default_hook = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            if let Ok(mut message) = PANIC_MESSAGE.lock() {
                *message = Some(panic_text(info));
            }
            default_hook(info);
        }));
    });
}

/// Создаёт поток движка. Поток строит цикл событий, отправляет
/// `EventLoopProxy` в `proxy`-канал, сообщает панели `Ready` и запускает
/// цикл рендеринга; все события состояния передаются через `sink`. Окно
/// сцены движок не создаёт: панель запрашивает его командой `NewScene`.
/// Паника потока переводится в `EngineEvent::Panicked`, а незавершённого
/// потока не остаётся.
pub fn spawn_engine(
    sink: Arc<dyn Fn(EngineEvent) + Send + Sync>,
) -> std::io::Result<EngineSpawn> {
    install_panic_hook();
    // Отсчёт меток времени диагностики ведём от создания потока движка:
    // оно происходит в начале работы приложения.
    START.get_or_init(std::time::Instant::now);
    let (proxy_tx, proxy_rx) = mpsc::channel();
    let join = std::thread::Builder::new()
        .name("engine".to_owned())
        .spawn(move || run_engine_thread(sink, proxy_tx))?;
    Ok(EngineSpawn {
        join,
        proxy: proxy_rx,
    })
}

fn run_engine_thread(
    sink: Arc<dyn Fn(EngineEvent) + Send + Sync>,
    proxy_tx: mpsc::Sender<EventLoopProxy<EngineCommand>>,
) {
    eprintln!("[engine] поток движка создан");
    let result = panic::catch_unwind(AssertUnwindSafe(|| {
        let event_loop = build_event_loop()?;
        let proxy = event_loop.create_proxy();
        // Панель ждёт прокси до запуска цикла; ошибка отправки означает,
        // что приёмник уже уничтожен (панель закрылась) — выходим тихо.
        proxy_tx.send(proxy).map_err(|_| AppError::EventLoop(
            "панель закрылась до старта движка".to_owned(),
        ))?;
        sink(EngineEvent::Ready);
        app::run_event_loop(event_loop, Some(&sink))
    }));

    match result {
        Ok(Ok(())) => {
            eprintln!("[engine {}] цикл движка завершён без ошибки", stamp());
            sink(EngineEvent::Stopped);
            eprintln!("[engine {}] событие Stopped отправлено панели", stamp());
        }
        Ok(Err(error)) => {
            eprintln!("[engine {}] цикл движка завершён с ошибкой: {error}", stamp());
            sink(EngineEvent::Failed(error.to_string()));
        }
        Err(_) => {
            let message = PANIC_MESSAGE
                .lock()
                .ok()
                .and_then(|mut guard| guard.take())
                .unwrap_or_else(|| "паника потока движка без сообщения".to_owned());
            eprintln!("[engine {}] поток движка паниковал: {message}", stamp());
            sink(EngineEvent::Panicked(message));
        }
    }
    eprintln!("[engine {}] поток движка завершён", stamp());
}

/// Строит цикл событий движка с пользовательскими командами панели.
fn build_event_loop() -> Result<EventLoop<EngineCommand>, AppError> {
    let mut builder = EventLoop::with_user_event();
    #[cfg(windows)]
    {
        // Окно и цикл создаются и уничтожаются в потоке движка (см.
        // `docs/AI.md`, раздел 7): разрешаем цикл winit вне главного потока.
        builder.with_any_thread(true);
    }
    builder
        .build()
        .map_err(|error| AppError::EventLoop(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shutdown_command_requests_loop_exit() {
        let mut app = app::App::default();
        assert!(app.apply_engine_command(&EngineCommand::Shutdown));
    }

    #[test]
    fn new_scene_command_requests_scene_and_keeps_loop_running() {
        let mut app = app::App::default();
        let geometry = SceneWindowGeometry {
            x: 380,
            y: 0,
            width: 1540,
            height: 1040,
        };
        assert!(!app.apply_engine_command(&EngineCommand::NewScene {
            geometry: Some(geometry),
            reply: None,
        }));
        assert!(app.scene_requested());
        assert_eq!(app.scene_window_geometry(), Some(geometry));
        // Повторная команда не завершает цикл и обновляет геометрию.
        assert!(!app.apply_engine_command(&EngineCommand::NewScene {
            geometry: None,
            reply: None,
        }));
        assert_eq!(app.scene_window_geometry(), None);
    }

    #[test]
    fn scene_window_close_notifies_panel() {
        let events: Arc<Mutex<Vec<EngineEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let captured = Arc::clone(&events);
        let app = app::App::with_event_sink(Arc::new(move |event| {
            captured.lock().expect("блокировка событий").push(event);
        }));

        app.on_scene_window_close();

        let events = events.lock().expect("блокировка событий");
        assert_eq!(events.as_slice(), [EngineEvent::SceneWindowClosed]);
    }

    #[test]
    fn engine_events_are_comparable_for_panel_state() {
        assert_eq!(EngineEvent::Started, EngineEvent::Started);
        assert_ne!(EngineEvent::Ready, EngineEvent::Started);
        assert_ne!(EngineEvent::Started, EngineEvent::Stopped);
        assert_eq!(
            EngineEvent::Panicked("тест".to_owned()),
            EngineEvent::Panicked("тест".to_owned())
        );
    }

    #[test]
    fn panic_hook_captures_message_for_panel() {
        install_panic_hook();
        let worker = std::thread::spawn(|| {
            let _ = panic::catch_unwind(AssertUnwindSafe(|| {
                panic!("тестовая паника движка");
            }));
        });
        assert!(worker.join().is_ok());
        let recorded = PANIC_MESSAGE
            .lock()
            .expect("блокировка сообщения паники")
            .take();
        let message = recorded.expect("сообщение паники записано");
        assert!(message.contains("тестовая паника движка"), "текст: {message}");
    }
}
