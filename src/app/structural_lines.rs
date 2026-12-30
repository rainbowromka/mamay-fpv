use super::*;
use crate::structural_lines::{
    self as slines, StructuralLineDraft, color_from_hex,
};

impl App {
    /// Сбрасывает активный черновик и возвращает обычный курсор без событий
    /// панели и без изменения документа или истории.
    pub(super) fn cancel_structural_draft_internal(&mut self) {
        self.structural_line_draft = None;
        self.reset_cursor_default();
    }

    /// Галочка «Показывать структурные линии»: флаг интерфейса в документе
    /// (не шаг истории); при выключении черновик отменяется.
    pub(super) fn set_structural_lines_visible(&mut self, visible: bool) -> PanelReply {
        self.scene.show_structural_lines = visible;
        if !visible {
            self.cancel_structural_draft_internal();
        }
        Ok(self.snapshot())
    }

    /// Старт рисования новой структурной линии: сбрасывает выделение растра и
    /// выключает с откатом незавершённых жестов все режимы растров. Черновик
    /// живёт в `App`, в `History` на этом этапе ничего не записывается.
    pub(super) fn start_structural_line_draft(&mut self) -> PanelReply {
        if !self.scene.show_structural_lines {
            return Err(PanelError::StructuralLinesHidden);
        }
        self.rollback_active_raster_drag();
        self.raster_edit = None;
        self.cancel_active_baseline_placement();
        self.rollback_active_baseline_drag();
        self.scene.baseline_mode_enabled = false;
        self.rollback_group_move_drag();
        self.scene.group_move_enabled = false;
        self.group_scale = None;
        self.history.cancel_gesture();
        self.selected_layer = None;
        self.selection_state = None;

        self.structural_line_draft = Some(StructuralLineDraft::new());
        if let Some(window) = &self.window {
            window.set_cursor(CursorIcon::Crosshair);
        }
        Ok(self.snapshot())
    }

    /// Отмена черновика («Удалить» в панели, `Esc`/`Del` в сцене): документ,
    /// `History` и стопка повтора не меняются.
    pub(super) fn cancel_structural_line_draft(&mut self) -> PanelReply {
        self.cancel_structural_draft_internal();
        Ok(self.snapshot())
    }

    /// Сохранение черновика при `>= 2` точках: одна линия в документ, один шаг
    /// истории, выход из режима без выделения линии. При `< 2` точках — no-op.
    pub(super) fn save_structural_line_draft(&mut self) -> PanelReply {
        if let Some(line) = self
            .structural_line_draft
            .as_ref()
            .and_then(StructuralLineDraft::to_line)
        {
            let before = self.scene.clone();
            self.scene.structural_lines.push(line);
            self.history.push(before);
            self.structural_line_draft = None;
            self.reset_cursor_default();
        }
        Ok(self.snapshot())
    }

    /// Смена цвета активного черновика из `<input type="color">` (`#rrggbb`).
    pub(super) fn set_structural_line_draft_color(&mut self, hex: &str) -> PanelReply {
        let color = color_from_hex(hex).ok_or(PanelError::InvalidStructuralLineColor)?;
        if let Some(draft) = &mut self.structural_line_draft {
            draft.set_color(color);
        }
        Ok(self.snapshot())
    }

    /// Постановка мировой точки от клика ЛКМ с известным экранным расстоянием
    /// до предыдущей точки. Отправляет панель свежий снимок только при
    /// фактическом добавлении точки (близкий клик игнорируется без `SceneChanged`).
    pub(super) fn add_structural_point(
        &mut self,
        point_world: Option<glam::Vec2>,
        screen_distance_px: Option<f32>,
    ) -> bool {
        let Some(draft) = &mut self.structural_line_draft else {
            return false;
        };
        if let Some(point) = point_world
            && draft.add_point(point, screen_distance_px)
        {
            self.after_scene_mutation();
            return true;
        }
        false
    }

    /// Клик ЛКМ в режиме рисования: поглощает клик всегда (не меняет выбор
    /// растра и не запускает растровые жесты), ставит точку на `SURFACE_Z` при
    /// пересечении луча с плоскостью и соблюдении порога 10 экранных пикселей.
    pub(super) fn begin_structural_line_press(&mut self) -> bool {
        if self.structural_line_draft.is_none() {
            return false;
        }
        let point_world = self.cursor_ground_point();
        let screen_distance = match (
            self.structural_line_draft
                .as_ref()
                .and_then(|d| d.points().last().copied()),
            self.cursor_position,
            self.renderer.as_ref(),
        ) {
            (Some(last), Some(cursor), Some(renderer)) => {
                slines::screen_distance_px(renderer.camera(), renderer.viewport_size(), last, cursor)
            }
            _ => None,
        };
        self.add_structural_point(point_world, screen_distance);
        true
    }

    /// Обработка клавиш окна сцены в режиме рисования черновика. Возвращает
    /// `true`, если клавиша относится к черновику и должна быть поглощена
    /// (включая её повтор `event.repeat`); прочие клавиши возвращают `false` и
    /// уходят в управление камерой, `Ctrl+Z/Y/S/O` и `T`.
    pub(super) fn handle_structural_draft_key(&mut self, code: KeyCode, repeat: bool) -> bool {
        if self.structural_line_draft.is_none() {
            return false;
        }
        match code {
            KeyCode::Backspace => {
                if !repeat && let Some(draft) = &mut self.structural_line_draft {
                    draft.pop_point();
                    self.after_scene_mutation();
                }
                true
            }
            KeyCode::Enter => {
                if !repeat {
                    let _ = self.save_structural_line_draft();
                    self.after_scene_mutation();
                }
                true
            }
            KeyCode::Escape | KeyCode::Delete => {
                if !repeat {
                    let _ = self.cancel_structural_line_draft();
                    self.after_scene_mutation();
                }
                true
            }
            _ => false,
        }
    }

    /// Синхронизирует отдельный GPU-буфер структурных линий в `RedrawRequested`
    /// (после `sync_baseline_overlay`): перезаписывает буфер только при
    /// изменении вектора вершин.
    pub(super) fn sync_structural_overlay(&mut self) {
        if self.renderer.is_none() {
            return;
        }
        let cursor_point = if self.scene.show_structural_lines && self.structural_line_draft.is_some()
        {
            self.cursor_ground_point()
        } else {
            None
        };
        let Some(renderer) = &mut self.renderer else {
            return;
        };
        let vertices = if self.scene.show_structural_lines {
            slines::overlay_vertices(
                &self.scene.structural_lines,
                self.structural_line_draft.as_ref(),
                cursor_point,
                renderer.camera(),
                renderer.viewport_size(),
            )
        } else {
            Vec::new()
        };
        if self.structural_overlay_vertices.as_ref() != Some(&vertices) {
            renderer.set_structural_lines(&vertices);
            self.structural_overlay_vertices = Some(vertices);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::structural_lines::{StructuralLine, color_from_hex};
    use glam::{Vec2, Vec3};
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex, atomic::{AtomicUsize, Ordering}};

    static TEMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let n = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "mamay-app-sl-{}-{tag}-{n}",
                std::process::id()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).ok();
        }
    }

    type EventLog = Arc<Mutex<Vec<EngineEvent>>>;

    fn app_with_events() -> (App, EventLog) {
        let log: EventLog = Arc::new(Mutex::new(Vec::new()));
        let sink_log = Arc::clone(&log);
        let app = App::with_event_sink(Arc::new(move |event| {
            sink_log.lock().unwrap().push(event);
        }));
        (app, log)
    }

    fn scene_changed_count(log: &EventLog) -> usize {
        log.lock()
            .unwrap()
            .iter()
            .filter(|e| matches!(e, EngineEvent::SceneChanged(_)))
            .count()
    }

    fn last_snapshot(log: &EventLog) -> SceneSnapshot {
        log.lock()
            .unwrap()
            .iter()
            .rev()
            .find_map(|e| match e {
                EngineEvent::SceneChanged(s) => Some(s.clone()),
                _ => None,
            })
            .expect("должно быть событие SceneChanged")
    }

    fn run_cmd(
        app: &mut App,
        build: impl FnOnce(std::sync::mpsc::Sender<PanelReply>) -> EngineCommand,
    ) -> PanelReply {
        let (tx, rx) = std::sync::mpsc::channel();
        app.run_panel_command(build(tx));
        rx.recv().expect("движок отвечает на команду")
    }

    fn add_raster(app: &mut App, name: &str) -> usize {
        app.scene.add_raster_layer(RasterLayer::new(
            name.to_owned(),
            Path::new("nonexistent-test-image.png").to_path_buf(),
            100,
            100,
        ))
    }

    #[test]
    fn visibility_checkbox_disables_start_and_cancels_draft_via_commands() {
        let (mut app, log) = app_with_events();
        assert!(app.snapshot().show_structural_lines);
        assert_eq!(app.snapshot().structural_line_draft, None);

        // Старт на пустой сцене без растров и при выключенной видимости растров.
        app.scene.show_rasters = false;
        let snap = run_cmd(&mut app, |reply| EngineCommand::StartStructuralLine { reply }).unwrap();
        let draft = snap.structural_line_draft.expect("черновик активен");
        assert_eq!(
            draft,
            StructuralLineDraftDto { point_count: 0, color: "#00e5b0".to_owned(), can_save: false }
        );
        assert!(last_snapshot(&log).structural_line_draft.is_some());

        let snap = run_cmd(&mut app, |reply| EngineCommand::SetStructuralLinesVisible { visible: false, reply }).unwrap();
        assert!(!snap.show_structural_lines);
        assert_eq!(snap.structural_line_draft, None);
        assert!(!app.scene.show_structural_lines);

        let before_events = scene_changed_count(&log);
        let err = run_cmd(&mut app, |reply| EngineCommand::StartStructuralLine { reply }).unwrap_err();
        assert_eq!(err, PanelError::StructuralLinesHidden);
        assert_eq!(scene_changed_count(&log), before_events, "ошибка старта не шлёт SceneChanged");

        run_cmd(&mut app, |reply| EngineCommand::SetStructuralLinesVisible { visible: true, reply }).unwrap();
        assert!(app.structural_line_draft.is_none(), "возврат галочки не воскрешает черновик");
    }

    #[test]
    fn start_resets_selection_and_all_raster_modes_with_drag_rollback() {
        // Каждый растровый режим активен к моменту старта рисования.
        for setup in 0..5 {
            let (mut app, _log) = app_with_events();
            add_raster(&mut app, "а");
            add_raster(&mut app, "б");
            app.selected_layer = Some(0);
            let start_center = app.scene.raster_layers[0].center();

            match setup {
                0 => {
                    app.set_raster_edit_mode(RasterEditKind::Rotate, Some(0)).unwrap();
                    let started = {
                        let layer = &mut app.scene.raster_layers[0];
                        app.raster_edit.as_mut().unwrap().begin_drag(
                            layer,
                            DragStart { point: Vec2::ZERO, cursor_y: 100.0, viewport_height: 720.0 },
                        )
                    };
                    assert!(started);
                    assert!(app.update_raster_drag(Some(Vec2::new(120.0, 40.0)), 300.0));
                    assert!(app.scene.raster_layers[0].rotation.abs() > 1e-3);
                }
                1 => {
                    app.set_baseline_placement(Some(0)).unwrap();
                    assert!(app.baseline_placement.is_some());
                }
                2 => {
                    app.set_baseline_mode_enabled(true).unwrap();
                    assert!(app.scene.baseline_mode_enabled);
                }
                3 => {
                    app.set_group_move_enabled(true).unwrap();
                    app.group_move_drag = Some(GroupMoveDrag::begin(Vec2::ZERO, &app.scene.raster_layers));
                    let _ = app.group_move_drag.as_mut().unwrap().update(&mut app.scene.raster_layers, Some(Vec2::new(70.0, 0.0)));
                    assert_ne!(app.scene.raster_layers[0].center(), start_center);
                }
                _ => {
                    app.start_group_scale().unwrap();
                    assert!(app.group_scale.is_some());
                }
            }

            let snap = app.start_structural_line_draft().unwrap();
            assert!(snap.structural_line_draft.is_some());
            assert_eq!(app.selected_layer, None, "выделение растра сброшено при старте");
            assert!(app.raster_edit.is_none());
            assert!(app.baseline_placement.is_none());
            assert!(!app.scene.baseline_mode_enabled);
            assert!(!app.scene.group_move_enabled);
            assert!(app.group_scale.is_none());
            assert!(app.group_move_drag.is_none());
            assert_eq!(app.scene.raster_layers[0].rotation, 0.0, "незавершённый поворот растра откачен");
            assert_eq!(app.scene.raster_layers[0].center(), start_center, "центр растра не изменён");
            assert_eq!(app.scene.raster_layers.len(), 2);
            assert!(app.scene.raster_layers.iter().all(|l| l.baseline.is_none()));
            assert!(app.scene.structural_lines.is_empty(), "старт черновика не меняет структурные линии");
            assert!(!app.history.can_undo(), "старт черновика не создаёт шаг истории");
        }
    }

    #[test]
    fn enabling_raster_modes_cancels_draft_without_history_step() {
        for enable in 0..5 {
            let (mut app, _log) = app_with_events();
            add_raster(&mut app, "а");
            app.start_structural_line_draft().unwrap();
            app.add_structural_point(Some(Vec2::ZERO), None);
            app.add_structural_point(Some(Vec2::new(100.0, 0.0)), Some(50.0));
            assert!(app.structural_line_draft.is_some());

            match enable {
                0 => { app.set_raster_edit_mode(RasterEditKind::Rotate, Some(0)).unwrap(); }
                1 => { app.set_baseline_placement(Some(0)).unwrap(); }
                2 => { app.set_baseline_mode_enabled(true).unwrap(); }
                3 => { app.set_group_move_enabled(true).unwrap(); }
                _ => { app.start_group_scale().unwrap(); }
            }
            assert!(app.structural_line_draft.is_none(), "режим {enable} должен сбросить черновик");
            assert_eq!(app.snapshot().structural_line_draft, None);
            assert!(app.scene.structural_lines.is_empty());
            assert!(!app.history.can_undo(), "отмена черновика не создаёт шаг истории");
        }
    }

    #[test]
    fn clicks_threshold_backspace_and_enter_follow_scene_key_rules() {
        let (mut app, log) = app_with_events();
        add_raster(&mut app, "растр");
        app.selected_layer = Some(0);
        app.start_structural_line_draft().unwrap();

        // Первая точка ставится и панель получает SceneChanged.
        assert!(app.add_structural_point(Some(Vec2::new(10.0, 10.0)), None));
        let events_after_first = scene_changed_count(&log);
        assert_eq!(last_snapshot(&log).structural_line_draft.as_ref().unwrap().point_count, 1);
        assert!(!last_snapshot(&log).structural_line_draft.as_ref().unwrap().can_save);

        // Близкий клик (<10 px) игнорируется и не шлёт SceneChanged, выбор растра не появляется.
        assert!(!app.add_structural_point(Some(Vec2::new(12.0, 10.0)), Some(5.0)));
        assert_eq!(scene_changed_count(&log), events_after_first);
        assert_eq!(app.selected_layer, None);

        // Enter при 0/1 точках игнорируется и режим не завершается.
        assert!(app.handle_structural_draft_key(KeyCode::Enter, false));
        assert!(app.structural_line_draft.is_some());
        assert!(app.scene.structural_lines.is_empty());

        // Backspace удаляет до нуля и позволяет рисовать дальше, repeat игнорируется.
        assert!(app.handle_structural_draft_key(KeyCode::Backspace, false));
        assert_eq!(app.structural_line_draft.as_ref().unwrap().point_count(), 0);
        assert!(app.handle_structural_draft_key(KeyCode::Backspace, true));
        assert!(app.handle_structural_draft_key(KeyCode::Backspace, false));
        assert!(app.structural_line_draft.is_some());
        assert_eq!(last_snapshot(&log).structural_line_draft.as_ref().unwrap().point_count, 0);

        assert!(app.add_structural_point(Some(Vec2::new(0.0, 0.0)), None));
        assert!(app.add_structural_point(Some(Vec2::new(500.0, 0.0)), Some(50.0)));
        assert!(app.handle_structural_draft_key(KeyCode::Enter, true), "repeat Enter поглощён без сохранения");
        assert!(app.structural_line_draft.is_some());

        // Цвет черновика меняется через команду и попадает в сохранённую линию.
        let custom_hex = "#ff4400";
        let snap = run_cmd(&mut app, |reply| EngineCommand::SetStructuralLineColor { color: custom_hex.to_owned(), reply }).unwrap();
        assert_eq!(snap.structural_line_draft.as_ref().unwrap().color, custom_hex);
        assert!(app.set_structural_line_draft_color("not-a-color").is_err());
        assert_eq!(app.structural_line_draft.as_ref().unwrap().color(), color_from_hex(custom_hex).unwrap());

        assert!(app.handle_structural_draft_key(KeyCode::Enter, false));
        assert!(app.structural_line_draft.is_none(), "Enter при >=2 точках завершает режим");
        assert_eq!(app.scene.structural_lines.len(), 1);
        let line = &app.scene.structural_lines[0];
        assert_eq!(line.points, vec![Vec2::new(0.0, 0.0), Vec2::new(500.0, 0.0)]);
        assert_eq!(line.color, color_from_hex(custom_hex).unwrap());
        assert_eq!(app.selected_layer, None, "линия не выделяется и растр не выделяется");
        assert!(app.history.can_undo(), "сохранение записало ровно один шаг истории");

        // Esc и Del вне режима рисования не перехватываются этим методом.
        assert!(!app.handle_structural_draft_key(KeyCode::Delete, false));
        assert!(!app.handle_structural_draft_key(KeyCode::Escape, false));
    }

    #[test]
    fn cancel_by_esc_del_and_button_keeps_history_and_redo() {
        for cancel_via in ["esc", "del", "panel"] {
            let (mut app, _log) = app_with_events();
            let layer_idx = add_raster(&mut app, "а");
            app.selected_layer = Some(layer_idx);

            // Сначала сохраняем линию, затем отменяем её, чтобы была стопка redo.
            app.start_structural_line_draft().unwrap();
            app.add_structural_point(Some(Vec2::ZERO), None);
            app.add_structural_point(Some(Vec2::new(100.0, 0.0)), Some(30.0));
            app.save_structural_line_draft().unwrap();
            assert!(app.history.can_undo());
            app.undo_operation().unwrap();
            assert!(app.scene.structural_lines.is_empty());
            assert!(app.history.can_redo());

            // Новый черновик с точками и отмена одним из трёх способов.
            app.start_structural_line_draft().unwrap();
            app.add_structural_point(Some(Vec2::new(50.0, 50.0)), None);
            app.add_structural_point(Some(Vec2::new(250.0, 50.0)), Some(80.0));
            match cancel_via {
                "esc" => assert!(app.handle_structural_draft_key(KeyCode::Escape, false)),
                "del" => assert!(app.handle_structural_draft_key(KeyCode::Delete, false)),
                _ => {
                    run_cmd(&mut app, |reply| EngineCommand::CancelStructuralLine { reply }).unwrap();
                }
            }
            assert!(app.structural_line_draft.is_none(), "черновик удалён ({cancel_via})");
            assert!(app.scene.structural_lines.is_empty(), "документ не изменился");
            assert!(!app.history.can_undo(), "шаг истории не создан");
            assert!(app.history.can_redo(), "стопка redo не очищена");

            // Вне режима рисования Delete снова работает по выбранному растру.
            assert!(!app.handle_structural_draft_key(KeyCode::Delete, false));
            assert_eq!(app.selected_layer, None, "старт рисования сбросил выделение растра");
            app.select_layer(Some(0)).unwrap();
            app.delete_selected_layer();
            assert!(app.scene.raster_layers.is_empty(), "Del вне рисования удаляет выбранный растр");
        }
    }

    #[test]
    fn saved_lines_independent_of_rasters_and_undo_redo_keeps_ui_flag() {
        let (mut app, _log) = app_with_events();
        add_raster(&mut app, "а");
        add_raster(&mut app, "б");

        let expected_color = Vec3::new(1.0, 0.0, 1.0);
        for color in ["#ff00ff", "#00ff00"] {
            app.start_structural_line_draft().unwrap();
            app.add_structural_point(Some(Vec2::new(-1000.0, -100.0)), None);
            app.add_structural_point(Some(Vec2::new(500.0, 300.0)), Some(60.0));
            app.set_structural_line_draft_color(color).unwrap();
            app.save_structural_line_draft().unwrap();
        }
        let lines_after = app.scene.structural_lines.clone();
        assert_eq!(lines_after.len(), 2);

        // Двигаем, поворачиваем, масштабируем, скрываем, переставляем и удаляем растры.
        app.scene.raster_layers[0].translate(300.0, -200.0);
        app.scene.raster_layers[0].rotation = 1.1;
        app.scene.raster_layers[0].set_half_size(Vec2::new(50.0, 50.0));
        app.set_raster_visible(0, false).unwrap();
        app.set_rasters_visible(false).unwrap();
        app.move_layer(0, true).unwrap();
        app.delete_layer(0).unwrap();
        assert_eq!(app.scene.structural_lines, lines_after, "операции с растрами не влияют на линии");

        // Два шага назад и вперёд через undo/redo на отдельном чистом стеке истории.
        let (mut app, _log) = app_with_events();
        for color in ["#ff00ff", "#00ff00"] {
            app.start_structural_line_draft().unwrap();
            app.add_structural_point(Some(Vec2::new(-1000.0, -100.0)), None);
            app.add_structural_point(Some(Vec2::new(500.0, 300.0)), Some(60.0));
            app.set_structural_line_draft_color(color).unwrap();
            app.save_structural_line_draft().unwrap();
        }
        assert_eq!(app.scene.structural_lines, lines_after);
        app.undo_operation().unwrap();
        assert_eq!(app.scene.structural_lines.len(), 1);
        assert_eq!(app.scene.structural_lines[0], lines_after[0]);
        app.undo_operation().unwrap();
        assert!(app.scene.structural_lines.is_empty());
        app.redo_operation().unwrap();
        assert_eq!(app.scene.structural_lines.len(), 1);
        app.redo_operation().unwrap();
        assert_eq!(app.scene.structural_lines, lines_after);
        assert_eq!(app.scene.structural_lines[0].color, expected_color);
        assert!(app.structural_line_draft.is_none());

        // Флаг видимости структурных линий не откатывается историей.
        app.scene.show_structural_lines = false;
        app.undo_operation().unwrap();
        assert!(!app.scene.show_structural_lines, "флаг видимости сохраняется при undo");
        assert_eq!(app.scene.structural_lines.len(), 1, "undo откатил ровно одну последнюю линию");
        app.redo_operation().unwrap();
        assert!(!app.scene.show_structural_lines, "флаг видимости сохраняется при redo");
        assert_eq!(app.scene.structural_lines, lines_after);

        // Активный черновик сбрасывается при undo/redo, даже когда история пуста.
        let mut fresh = App::default();
        fresh.start_structural_line_draft().unwrap();
        assert!(fresh.structural_line_draft.is_some());
        fresh.undo_operation().unwrap();
        assert!(fresh.structural_line_draft.is_none());
        fresh.start_structural_line_draft().unwrap();
        fresh.redo_operation().unwrap();
        assert!(fresh.structural_line_draft.is_none());
    }

    #[test]
    fn scene_io_roundtrip_load_resets_draft_and_bad_file_preserves_scene() {
        let dir = TempDir::new("sl-load");
        let good_path = dir.0.join("good.json");
        let bad_path = dir.0.join("bad.json");

        let mut disk_scene = SceneDocument::new();
        disk_scene.show_structural_lines = false;
        let line = StructuralLine {
            points: vec![Vec2::new(-1200.0, 0.0), Vec2::new(0.0, 250.0), Vec2::new(1400.0, 500.0)],
            color: Vec3::new(0.2, 0.4, 0.8),
        };
        disk_scene.structural_lines.push(line.clone());
        crate::scene_io::save_scene(&good_path, &disk_scene).unwrap();

        // Битый файл: линия с одной точкой.
        let mut bad_json: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(&good_path).unwrap(),
        ).unwrap();
        bad_json["structural_lines"] = serde_json::json!([{"points": [[1.0, 2.0]], "color": [0.1, 0.2, 0.3]}]);
        std::fs::write(&bad_path, serde_json::to_string(&bad_json).unwrap()).unwrap();

        let (mut app, _log) = app_with_events();
        app.scene.structural_lines.push(StructuralLine {
            points: vec![Vec2::ZERO, Vec2::ONE],
            color: Vec3::ONE,
        });
        app.history.push(SceneDocument::new());
        app.start_structural_line_draft().unwrap();
        app.add_structural_point(Some(Vec2::new(5.0, 5.0)), None);

        // Ошибочная загрузка не трогает ни открытую сцену, ни историю, ни черновик.
        assert!(app.load_scene_from_path(&bad_path).is_err());
        assert_eq!(app.scene.structural_lines.len(), 1);
        assert!(app.structural_line_draft.is_some());
        assert!(app.history.can_undo());

        // Успешная загрузка сбрасывает черновик и применяет линии и галочку из файла.
        app.load_scene_from_path(&good_path).unwrap();
        assert!(app.structural_line_draft.is_none());
        assert!(!app.scene.show_structural_lines);
        assert_eq!(app.scene.structural_lines, vec![line]);
        assert!(!app.history.can_undo(), "после загрузки история очищена");
    }
}
