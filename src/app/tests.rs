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
        panic!(
            "ожидается физическая позиция окна: {:?}",
            attributes.position
        );
    };
    assert_eq!((position.x, position.y), (380, 0));
    let Some(winit::dpi::Size::Physical(size)) = attributes.inner_size else {
        panic!(
            "ожидается физический размер окна: {:?}",
            attributes.inner_size
        );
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
    assert!(
        selected.contains("[2. карта]"),
        "выбор не выделен: {selected}"
    );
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
    let snapshot = run_panel(&mut app, |reply| EngineCommand::DeleteRaster {
        index: 1,
        reply,
    })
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

    let error = run_panel(&mut app, |reply| EngineCommand::DeleteRaster {
        index: 9,
        reply,
    })
    .expect_err("индекс вне списка отклонён");
    assert_eq!(error, PanelError::InvalidLayerIndex { index: 9 });
    assert_eq!(
        app.scene.raster_layers.len(),
        2,
        "отклонённая команда документ не меняет"
    );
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

    // Без включённого каркаса «Поверхность» — последняя из пары и не снимается.
    let snapshot = run_panel(&mut app, |reply| EngineCommand::SetSurfaceVisible {
        visible: false,
        reply,
    })
    .expect("попытка снять последнюю поверхность возвращает снимок");
    assert!(snapshot.show_surface);
    assert!(app.scene.show_surface);

    // С включённым каркасом снять заливку поверхности можно.
    let snapshot = run_panel(&mut app, |reply| EngineCommand::SetTerrainWireframeVisible {
        visible: true,
        reply,
    })
    .expect("включение каркаса");
    assert!(snapshot.show_wireframe);
    let snapshot = run_panel(&mut app, |reply| EngineCommand::SetSurfaceVisible {
        visible: false,
        reply,
    })
    .expect("команда видимости поверхности выполняется при включённом каркасе");
    assert!(!snapshot.show_surface);
    assert!(snapshot.show_wireframe);
    assert!(snapshot.show_grid);

    let snapshot = run_panel(&mut app, |reply| EngineCommand::SetGridVisible {
        visible: false,
        reply,
    })
    .expect("команда видимости сетки выполняется без окна");
    assert!(!snapshot.show_surface);
    assert!(!snapshot.show_grid);

    // Теперь каркас — последний включённый: снять его нельзя.
    let snapshot = run_panel(&mut app, |reply| EngineCommand::SetTerrainWireframeVisible {
        visible: false,
        reply,
    })
    .expect("попытка снять последний каркас возвращает снимок");
    assert!(snapshot.show_wireframe);

    let snapshot = run_panel(&mut app, |reply| EngineCommand::SetSurfaceVisible {
        visible: true,
        reply,
    })
    .expect("повторное включение поверхности возвращает true");
    assert!(snapshot.show_surface);
    assert!(app.scene.show_surface);
    assert!(!app.scene.show_grid);

    let events = events.lock().expect("блокировка событий");
    assert!(events.iter().all(|e| matches!(e, EngineEvent::SceneChanged(_))));
    assert!(matches!(
        &events.last(),
        Some(EngineEvent::SceneChanged(s)) if s.show_surface && s.show_wireframe && !s.show_grid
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
    assert_eq!(
        events.len(),
        3,
        "три успешные команды шлют ровно три SceneChanged"
    );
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
        Some(RasterEditModeDto {
            kind: RasterEditKind::Move,
            layer: 1
        })
    );
    assert_eq!(snapshot.selected, Some(1), "включение режима выбирает слой");
    assert_eq!(
        snapshot.layers[0].index, 1,
        "верхний слой — первой строкой панели"
    );

    let snapshot = run_panel(&mut app, |reply| EngineCommand::SetRasterEditMode {
        kind: RasterEditKind::Move,
        index: None,
        reply,
    })
    .expect("выключение режима успешно");
    assert_eq!(snapshot.edit_mode, None);
    assert_eq!(
        snapshot.selected,
        Some(1),
        "выход из режима сохраняет выбор"
    );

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
    assert_eq!(
        snapshot.edit_mode, None,
        "скрытие целевого слоя сбрасывает режим"
    );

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
    assert_eq!(
        snapshot.edit_mode, None,
        "общая видимость также сбрасывает режим"
    );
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
    let miss = DragStart {
        point: glam::Vec2::new(900.0, 0.0),
        cursor_y: 0.0,
        viewport_height: 720.0,
    };
    let hit = DragStart {
        point: glam::Vec2::new(300.0, 100.0),
        cursor_y: 0.0,
        viewport_height: 720.0,
    };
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
    assert_eq!(
        app.scene.raster_layers[0].bounds, before_first,
        "чужой слой не сдвинулся"
    );
    assert_eq!(
        app.scene.raster_layers.len(),
        2,
        "число слоёв при переносе не меняется"
    );

    // Потеря фокуса сбрасывает жест, но режим остаётся активным.
    app.cancel_raster_drag();
    assert!(!app.update_raster_drag(Some(glam::Vec2::new(800.0, 800.0)), 0.0));
    assert!(app.raster_edit.is_some());
    assert_eq!(
        app.scene.raster_layers[1].center(),
        glam::Vec2::new(150.0, 150.0)
    );

    // Новый захват (теперь в новом месте) и выход по Esc: позиция и выбор сохраняются.
    let layer = app.scene.raster_layers[1].clone();
    let center_press = DragStart {
        point: layer.center(),
        cursor_y: 0.0,
        viewport_height: 720.0,
    };
    assert!(
        app.raster_edit
            .as_mut()
            .unwrap()
            .begin_drag(&layer, center_press)
    );
    assert!(app.update_raster_drag(Some(glam::Vec2::new(250.0, 150.0)), 0.0));
    app.exit_raster_edit_mode(); // путь клавиши Escape
    assert_eq!(app.raster_edit, None);
    assert_eq!(app.selected_layer, Some(1));
    assert_eq!(
        app.scene.raster_layers[1].center(),
        glam::Vec2::new(250.0, 150.0)
    );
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
    let snapshot = run_panel(&mut app, |reply| EngineCommand::DeleteRaster {
        index: 0,
        reply,
    })
    .expect("удаление нижнего слоя успешно");
    assert_eq!(
        snapshot.edit_mode,
        Some(RasterEditModeDto {
            kind: RasterEditKind::Move,
            layer: 1
        })
    );

    // Удаление самого целевого слоя выключает режим.
    let snapshot = run_panel(&mut app, |reply| EngineCommand::DeleteRaster {
        index: 1,
        reply,
    })
    .expect("удаление целевого слоя успешно");
    assert_eq!(snapshot.edit_mode, None);
    assert_eq!(snapshot.layers.len(), 1);
}

fn layer_names_in_draw_order(app: &App) -> Vec<&str> {
    app.scene
        .raster_layers
        .iter()
        .map(|l| l.name.as_str())
        .collect()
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
        Some(RasterEditModeDto {
            kind: RasterEditKind::Move,
            layer: 1
        })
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
    assert_eq!(
        snapshot.selected,
        Some(2),
        "выбор остался на том же слое «г»"
    );
    assert_eq!(app.scene.raster_layers[2].name, "г");
    assert_eq!(app.selection_state.map(|state| state.0), Some(2));
    assert_eq!(
        snapshot.edit_mode,
        Some(RasterEditModeDto {
            kind: RasterEditKind::Move,
            layer: 1
        }),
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
    let start = DragStart {
        point: layer.center(),
        cursor_y: 500.0,
        viewport_height: 720.0,
    };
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
        Some(RasterEditModeDto {
            kind: RasterEditKind::Rotate,
            layer: 1
        })
    );
    assert!(!app.raster_edit.as_ref().unwrap().is_dragging());
}

#[test]
fn pointer_ground_point_reaches_beyond_scene_bounds_and_z0() {
    let scene = SceneDocument::new();
    let camera = overview_camera(&scene);
    // Левый верхний угол кадра обзора — за пределами сцены, но точка XY
    // на плоскости Z = 0 всё равно вычисляется.
    let point =
        pointer_ground_point(&camera, VIEWPORT, (0.0, 0.0)).expect("луч пересекает плоскость");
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
        Some(RasterEditModeDto {
            kind: RasterEditKind::Move,
            layer: 0
        })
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
        Some(RasterEditModeDto {
            kind: RasterEditKind::Rotate,
            layer: 1
        })
    );
    assert_eq!(snapshot.selected, Some(1));
    assert_eq!(
        app.raster_edit.as_ref().map(|e| e.kind),
        Some(RasterEditKind::Rotate)
    );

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
        Some(RasterEditModeDto {
            kind: RasterEditKind::Move,
            layer: 1
        })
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
    assert_eq!(
        app.snapshot().layers[0].rotation,
        app.scene.raster_layers[0].rotation_degrees()
    );

    // Жест 2 отменяется Esc: угол откатывается к 32.5°, режим выключается,
    // а панель получает событие SceneChanged с откатанным углом.
    let events: Arc<Mutex<Vec<EngineEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let captured = Arc::clone(&events);
    app.event_sink = Some(Arc::new(move |event| {
        captured.lock().expect("блокировка событий").push(event);
    }));
    let layer = app.scene.raster_layers[0].clone();
    let before_esc = DragStart {
        point: glam::Vec2::ZERO,
        cursor_y: 200.0,
        viewport_height: 720.0,
    };
    assert!(
        app.raster_edit
            .as_mut()
            .unwrap()
            .begin_drag(&layer, before_esc)
    );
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
    let up_press = DragStart {
        point: glam::Vec2::ZERO,
        cursor_y: 560.0,
        viewport_height: 720.0,
    };
    assert!(
        app.raster_edit
            .as_mut()
            .unwrap()
            .begin_drag(&layer, up_press)
    );
    assert!(app.update_raster_drag(None, 200.0)); // вверх на 360 px -> +22.5°
    assert!((app.scene.raster_layers[0].rotation.to_degrees() - 55.0).abs() < 1e-3);
    app.cancel_raster_drag(); // путь потери фокуса
    assert!(!app.raster_edit.as_ref().unwrap().is_dragging());
    assert!(
        app.raster_edit.is_some(),
        "потеря фокуса не выключает режим"
    );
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
        Some(RasterEditModeDto {
            kind: RasterEditKind::Scale,
            layer: 1
        })
    );
    assert_eq!(snapshot.selected, Some(1));

    // Вся высота вьюпорта вверх (720 из 720) = +50%: 80×40 -> 120×60.
    let other_half = app.scene.raster_layers[0].half_size();
    let layer = app.scene.raster_layers[1].clone();
    let start = DragStart {
        point: layer.center(),
        cursor_y: 720.0,
        viewport_height: 720.0,
    };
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
    let start = DragStart {
        point: layer.center(),
        cursor_y: 600.0,
        viewport_height: 720.0,
    };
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
    assert_eq!(
        app.scene.raster_layers[0].effective_opacity(app.scene.raster_opacity_enabled),
        1.0
    );

    // Ползунок ставит прозрачность 25% (непрозрачность 0.75) и сам включает режим.
    let snapshot = run_panel(&mut app, |reply| EngineCommand::SetRasterLayerOpacity {
        index: 0,
        opacity: 0.75,
        reply,
    })
    .expect("ползунок успешно меняет opacity");
    assert!(
        snapshot.raster_opacity_enabled,
        "ползунок автоматически включает режим"
    );
    assert!(
        (snapshot
            .layers
            .iter()
            .find(|l| l.index == 0)
            .unwrap()
            .opacity
            - 0.75)
            .abs()
            < 1e-6
    );
    assert_eq!(
        snapshot
            .layers
            .iter()
            .find(|l| l.index == 1)
            .unwrap()
            .opacity,
        1.0
    );

    // Кламп значений вне диапазона и неверный индекс.
    let snapshot = run_panel(&mut app, |reply| EngineCommand::SetRasterLayerOpacity {
        index: 0,
        opacity: -0.5,
        reply,
    })
    .unwrap();
    assert_eq!(
        snapshot
            .layers
            .iter()
            .find(|l| l.index == 0)
            .unwrap()
            .opacity,
        0.0
    );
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
    assert_eq!(
        app.scene.raster_layers[0].effective_opacity(app.scene.raster_opacity_enabled),
        0.75
    );
    {
        let events = events.lock().expect("блокировка событий");
        assert!(events.len() >= 2, "каждое переключение T шлёт SceneChanged");
        let Some(EngineEvent::SceneChanged(snapshot)) = events.last() else {
            panic!("после T ожидается SceneChanged");
        };
        assert!(snapshot.raster_opacity_enabled);
        assert!(
            (snapshot
                .layers
                .iter()
                .find(|l| l.index == 0)
                .unwrap()
                .opacity
                - 0.75)
                .abs()
                < 1e-6
        );
    }

    // Команда панели для галочки режима выключает режим, не трогая opacity.
    let snapshot = run_panel(&mut app, |reply| EngineCommand::SetRasterOpacityEnabled {
        enabled: false,
        reply,
    })
    .unwrap();
    assert!(!snapshot.raster_opacity_enabled);
    assert_eq!(
        snapshot
            .layers
            .iter()
            .find(|l| l.index == 0)
            .unwrap()
            .opacity,
        0.75
    );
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
    let hit =
        pointer_hit(&camera, &scene, VIEWPORT, (640.0, 360.0)).expect("центр обзора — центр сцены");
    assert!(
        hit.length() < 1.0,
        "попадание далеко от центра сцены: {hit:?}"
    );
}

#[test]
fn pointer_hit_tracks_scene_corner_at_kilometer_scale() {
    let scene = SceneDocument::new();
    let camera = overview_camera(&scene);
    let corner = glam::Vec3::new(2000.0, 2000.0, 0.0);
    let (x, y) = camera
        .world_to_screen(ASPECT, 1280.0, 720.0, corner)
        .expect("угол сцены перед камерой обзора");
    let hit =
        pointer_hit(&camera, &scene, VIEWPORT, (x, y)).expect("угол сцены должен давать попадание");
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
    assert_eq!(
        pointer_hit(&camera, &scene, VIEWPORT, (1279.0, 719.0)),
        None
    );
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
    let camera = Camera::new(
        glam::Vec3::new(0.0, -5.0, 3.0),
        glam::Vec3::new(10.0, -5.0, 3.0),
    );
    assert_eq!(
        pointer_focus_distance(&camera, VIEWPORT, (640.0, 360.0)),
        None
    );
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
    assert_eq!(
        snapshot.edit_mode, None,
        "постановка выключает инструмент редактирования"
    );
    assert_eq!(snapshot.selected, Some(1));
    assert_eq!(
        snapshot.baseline_placement,
        Some(BaselinePlacementDto {
            layer: 1,
            stage: BaselineStage::PointA
        })
    );
    assert!(
        !snapshot
            .layers
            .iter()
            .find(|l| l.index == 1)
            .unwrap()
            .has_baseline
    );

    // Отмена постановки командой с index=None возвращает старую линию слоя 1.
    let snapshot = run_baseline(&mut app, None).unwrap();
    assert_eq!(snapshot.baseline_placement, None);
    assert!(
        snapshot
            .layers
            .iter()
            .find(|l| l.index == 1)
            .unwrap()
            .has_baseline
    );
    assert_eq!(app.scene.raster_layers[1].baseline, Some(original));

    // Старт новой постановки на слое 1 и переключение на слой 0: первая отменяется с откатом.
    run_baseline(&mut app, Some(1)).unwrap();
    let snapshot = run_baseline(&mut app, Some(0)).unwrap();
    assert_eq!(snapshot.baseline_placement.map(|p| p.layer), Some(0));
    assert_eq!(app.scene.raster_layers[1].baseline, Some(original));

    // Старт постановки автоматически включает общий режим привязки, чтобы готовая линия была видна сразу.
    app.scene.baseline_mode_enabled = false;
    let snapshot = run_baseline(&mut app, Some(1)).unwrap();
    assert!(
        snapshot.baseline_mode_enabled,
        "старт постановки включает общий режим привязки"
    );
    assert!(
        !snapshot
            .layers
            .iter()
            .find(|l| l.index == 1)
            .unwrap()
            .has_baseline
    );
    let snapshot = run_baseline(&mut app, None).unwrap();
    assert!(
        snapshot.baseline_mode_enabled,
        "режим привязки остаётся включённым после завершения постановки"
    );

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
        Some(BaselinePlacementDto {
            layer: 2,
            stage: BaselineStage::PointA
        })
    );

    // Удаление слоя ниже цели сдвигает индекс цели вниз на 1, удаление самой цели закрывает постановку.
    run_panel(&mut app, |reply| EngineCommand::DeleteRaster {
        index: 0,
        reply,
    })
    .unwrap();
    assert_eq!(app.baseline_placement.as_ref().map(|p| p.layer), Some(1));
    let snapshot = run_panel(&mut app, |reply| EngineCommand::DeleteRaster {
        index: 1,
        reply,
    })
    .unwrap();
    assert_eq!(snapshot.baseline_placement, None);

    // Общая галочка видимости растров тоже сбрасывает постановку и восстанавливает резерв.
    assert!(app.scene.set_raster_layer_visible(0, true));
    let layer0 = &mut app.scene.raster_layers[0];
    let original = Baseline::from_world(
        layer0,
        glam::Vec2::new(-10.0, 0.0),
        glam::Vec2::new(10.0, 0.0),
        1.0,
    )
    .unwrap();
    app.scene.raster_layers[0].baseline = Some(original);
    run_baseline(&mut app, Some(0)).unwrap();
    assert_eq!(app.scene.raster_layers[0].baseline, None);
    let snapshot = run_panel(&mut app, |reply| EngineCommand::SetRastersVisible {
        visible: false,
        reply,
    })
    .unwrap();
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
    let snapshot = run_panel(&mut app, |reply| EngineCommand::SetBaselineModeEnabled {
        enabled: true,
        reply,
    })
    .unwrap();
    assert!(snapshot.baseline_mode_enabled);
    assert_eq!(
        snapshot.edit_mode, None,
        "режим привязки выключает инструмент Move"
    );
    assert_eq!(snapshot.selected, Some(1));

    let snapshot = run_panel(&mut app, |reply| EngineCommand::SetRasterEditMode {
        kind: RasterEditKind::Rotate,
        index: Some(0),
        reply,
    })
    .unwrap();
    assert!(
        !snapshot.baseline_mode_enabled,
        "включение инструмента выключает режим привязки"
    );
    assert!(snapshot.edit_mode.is_some());

    run_panel(&mut app, |reply| EngineCommand::SetBaselineModeEnabled {
        enabled: true,
        reply,
    })
    .unwrap();
    assert!(app.scene.baseline_mode_enabled);
    app.handle_escape();
    assert!(
        !app.scene.baseline_mode_enabled,
        "Esc вне перетаскивания выключает режим привязки"
    );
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

    let session =
        BaselineDragSession::begin(0, BaselinePoint::B, &app.scene.raster_layers[0], 20.0).unwrap();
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
    assert!(
        app.baseline_drag.is_some(),
        "T во время жеста не сбрасывает перетаскивание"
    );
    let wa_after_t = app.scene.raster_layers[0]
        .baseline
        .unwrap()
        .world_points(&app.scene.raster_layers[0])
        .0;
    assert!((wa_after_t - anchor).length() < 1e-3);

    app.handle_escape();
    assert!(
        app.baseline_drag.is_none(),
        "Esc во время перетаскивания завершает только жест"
    );
    assert!(
        app.scene.baseline_mode_enabled,
        "режим привязки после отката жеста остаётся включён"
    );
    assert_eq!(app.scene.raster_layers[0], layer0_before);

    // Скрытие целевого слоя сбрасывает жест с откатом, но общий режим привязки не выключает.
    let mut session =
        BaselineDragSession::begin(0, BaselinePoint::A, &app.scene.raster_layers[0], 20.0).unwrap();
    app.scene.raster_layers[0].set_opacity(0.5);
    session.update(
        &mut app.scene.raster_layers[0],
        Some(glam::Vec2::new(200.0, 200.0)),
    );
    app.baseline_drag = Some(session);
    run_panel(&mut app, |reply| EngineCommand::SetRasterVisible {
        index: 0,
        visible: false,
        reply,
    })
    .unwrap();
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

    run_panel(&mut app, |reply| EngineCommand::SetBaselineModeEnabled {
        enabled: true,
        reply,
    })
    .unwrap();
    let snapshot = run_panel(&mut app, |reply| EngineCommand::SetGroupMoveEnabled {
        enabled: true,
        reply,
    })
    .unwrap();
    assert!(snapshot.group_move_enabled);
    assert!(
        !snapshot.baseline_mode_enabled,
        "групповой сдвиг выключает режим привязки"
    );

    run_panel(&mut app, |reply| EngineCommand::SetBaselineModeEnabled {
        enabled: true,
        reply,
    })
    .unwrap();
    assert!(
        !app.snapshot().group_move_enabled,
        "режим привязки выключает групповой сдвиг"
    );

    run_panel(&mut app, |reply| EngineCommand::SetGroupMoveEnabled {
        enabled: true,
        reply,
    })
    .unwrap();
    let snapshot = run_panel(&mut app, |reply| EngineCommand::SetRasterEditMode {
        kind: RasterEditKind::Move,
        index: Some(1),
        reply,
    })
    .unwrap();
    assert!(
        !snapshot.group_move_enabled,
        "инструмент Move выключает групповой сдвиг"
    );
    assert_eq!(snapshot.edit_mode.map(|m| m.layer), Some(1));

    run_panel(&mut app, |reply| EngineCommand::SetGroupMoveEnabled {
        enabled: true,
        reply,
    })
    .unwrap();
    let snapshot = run_panel(&mut app, |reply| EngineCommand::SetBaselinePlacement {
        index: Some(0),
        reply,
    })
    .unwrap();
    assert!(
        !snapshot.group_move_enabled,
        "постановка линии выключает групповой сдвиг"
    );
    assert!(snapshot.baseline_placement.is_some());

    let snapshot = run_panel(&mut app, |reply| EngineCommand::SetGroupMoveEnabled {
        enabled: true,
        reply,
    })
    .unwrap();
    assert!(snapshot.group_move_enabled);
    assert_eq!(
        snapshot.baseline_placement, None,
        "групповой сдвиг отменяет постановку линии"
    );
    assert!(!app.scene.baseline_mode_enabled);

    assert!(
        !app.begin_group_move_press(),
        "без окна сцены/камеры жест не начинается"
    );
    app.group_move_drag = Some(GroupMoveDrag::begin(
        glam::Vec2::ZERO,
        &app.scene.raster_layers,
    ));
    app.handle_escape();
    assert!(
        app.group_move_drag.is_none(),
        "Esc в жесте откатывает только жест"
    );
    assert!(
        app.scene.group_move_enabled,
        "режим после отката жеста остаётся включён"
    );

    app.handle_escape();
    assert!(
        !app.scene.group_move_enabled,
        "Esc вне жеста выключает групповой сдвиг"
    );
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
        layer.baseline = Baseline::from_world(
            layer,
            Vec2::new(offset - 50.0, 0.0),
            Vec2::new(offset + 50.0, 0.0),
            1.0,
        );
    }
    run_panel(&mut app, |reply| EngineCommand::SetRasterVisible {
        index: 1,
        visible: false,
        reply,
    })
    .unwrap();
    run_panel(&mut app, |reply| EngineCommand::SetGroupMoveEnabled {
        enabled: true,
        reply,
    })
    .unwrap();

    run_panel(&mut app, |reply| EngineCommand::SetRasterVisible {
        index: 2,
        visible: false,
        reply,
    })
    .unwrap();
    assert!(
        app.scene.group_move_enabled,
        "скрытие слоёв не выключает групповой сдвиг"
    );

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
    assert!(
        ((app.scene.raster_layers[2].center() - app.scene.raster_layers[0].center())
            - pair_delta_before)
            .length()
            < 1e-4
    );

    app.toggle_raster_opacity();
    assert!(
        app.group_move_drag.is_some(),
        "T во время группового жеста не сбрасывает перетаскивание"
    );
    assert_eq!(
        app.scene.raster_layers[0].center(),
        before[0].center() + delta
    );

    app.handle_escape();
    assert!(app.group_move_drag.is_none());
    assert!(app.scene.group_move_enabled);
    assert!(
        app.scene.show_rasters,
        "общая галочка видимости растров не меняется"
    );
    for (after, prev) in app.scene.raster_layers.iter().zip(&before) {
        assert_eq!(
            after.bounds, prev.bounds,
            "Esc вернул точные исходные центры и размеры"
        );
    }

    // Второй жест с отпусканием кнопки фиксирует сдвиг, а выключение режима
    // командой панели во время следующего жеста откатывает его.
    let mut session = GroupMoveDrag::begin(Vec2::ZERO, &app.scene.raster_layers);
    session.update(&mut app.scene.raster_layers, Some(Vec2::new(33.0, 44.0)));
    app.group_move_drag = Some(session);
    assert!(app.end_group_move_drag());
    assert_eq!(
        app.scene.raster_layers[0].center(),
        before[0].center() + Vec2::new(33.0, 44.0)
    );

    let committed = app.scene.raster_layers[0].center();
    let mut session = GroupMoveDrag::begin(Vec2::ZERO, &app.scene.raster_layers);
    session.update(&mut app.scene.raster_layers, Some(Vec2::new(-90.0, 15.0)));
    app.group_move_drag = Some(session);
    let snapshot = run_panel(&mut app, |reply| EngineCommand::SetGroupMoveEnabled {
        enabled: false,
        reply,
    })
    .unwrap();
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
    run_panel(&mut app, |reply| EngineCommand::SetGroupMoveEnabled {
        enabled: true,
        reply,
    })
    .unwrap();

    let before_delete = app.scene.raster_layers.clone();
    let mut session = GroupMoveDrag::begin(Vec2::ZERO, &app.scene.raster_layers);
    session.update(&mut app.scene.raster_layers, Some(Vec2::new(500.0, 0.0)));
    app.group_move_drag = Some(session);
    app.delete_layer(0).unwrap();
    assert!(app.group_move_drag.is_none());
    assert_eq!(app.scene.raster_layers.len(), 2);
    assert_eq!(
        app.scene.raster_layers[0].center(),
        before_delete[1].center()
    );
    assert_eq!(
        app.scene.raster_layers[1].center(),
        before_delete[2].center()
    );

    let before_move = app.scene.raster_layers.clone();
    let mut session = GroupMoveDrag::begin(Vec2::ZERO, &app.scene.raster_layers);
    session.update(&mut app.scene.raster_layers, Some(Vec2::new(0.0, 300.0)));
    app.group_move_drag = Some(session);
    run_panel(&mut app, |reply| EngineCommand::MoveRasterLayer {
        index: 0,
        up: true,
        reply,
    })
    .unwrap();
    assert!(app.group_move_drag.is_none());
    assert_eq!(app.scene.raster_layers[0].center(), before_move[1].center());
    assert_eq!(app.scene.raster_layers[1].center(), before_move[0].center());
    assert!(
        app.scene.group_move_enabled,
        "перестановка слоёв вне жеста не выключает режим"
    );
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
        layer.baseline = Baseline::from_world(
            layer,
            Vec2::new(x - 20.0, 0.0),
            Vec2::new(x + 20.0, 0.0),
            1.0,
        );
    }
    run_panel(&mut app, |reply| EngineCommand::SetRasterVisible {
        index: 1,
        visible: false,
        reply,
    })
    .unwrap();
    let before = app.scene.raster_layers.clone();
    let baseline_len_before: f32 = {
        let l = &app.scene.raster_layers[0];
        let (a, b) = l.baseline.unwrap().world_points(l);
        (b - a).length()
    };

    let snapshot = run_panel(&mut app, |reply| EngineCommand::StartGroupScale { reply }).unwrap();
    assert_eq!(
        snapshot.group_scale,
        Some(GroupScaleDto {
            pointing: true,
            has_point_a: false,
            has_points: false,
            length_meters: None
        })
    );
    // Применение без двух точек — ошибка, сессия сохраняется.
    let err = run_panel(&mut app, |reply| EngineCommand::ApplyGroupScale {
        meters: "200".to_owned(),
        reply,
    })
    .unwrap_err();
    assert_eq!(err, PanelError::InvalidGroupScaleInput);
    assert!(app.group_scale.is_some());

    // Ставим две точки на отрезок ровно 100 м: (100, 50) — (100, 150), середина (100, 100).
    app.group_scale
        .as_mut()
        .unwrap()
        .click(Vec2::new(100.0, 50.0), None);
    let snap_mid = app.snapshot();
    assert!(snap_mid.group_scale.unwrap().has_point_a);
    assert!(!snap_mid.group_scale.unwrap().has_points);
    assert!(snap_mid.group_scale.unwrap().pointing);
    assert_eq!(snap_mid.group_scale.unwrap().length_meters, None);
    app.group_scale
        .as_mut()
        .unwrap()
        .click(Vec2::new(100.0, 150.0), Some(60.0));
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
    let snapshot = run_panel(&mut app, |reply| EngineCommand::ApplyGroupScale {
        meters: " 200,0 ".to_owned(),
        reply,
    })
    .unwrap();
    assert_eq!(
        snapshot.group_scale, None,
        "после успешного применения сессия и маркеры сбрасываются"
    );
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
    assert!(
        !app.scene.raster_layers[1].visible,
        "скрытый слой масштабирован и остался скрытым"
    );
}

#[test]
fn group_scale_escape_and_mutual_exclusion_and_restart() {
    use glam::Vec2;

    let mut app = App::default();
    add_test_layers(&mut app, &["а", "б"]);
    let before = app.scene.raster_layers.clone();

    // Включаем групповой сдвиг — запуск масштаба его выключает.
    run_panel(&mut app, |reply| EngineCommand::SetGroupMoveEnabled {
        enabled: true,
        reply,
    })
    .unwrap();
    let s = run_panel(&mut app, |reply| EngineCommand::StartGroupScale { reply }).unwrap();
    assert!(s.group_scale.is_some() && !s.group_move_enabled);

    app.group_scale.as_mut().unwrap().click(Vec2::ZERO, None);
    app.handle_escape();
    assert!(
        app.group_scale.is_none(),
        "Esc с одной поставленной точкой отменяет указание"
    );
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
    app.group_scale
        .as_mut()
        .unwrap()
        .click(Vec2::new(10.0, 10.0), None);
    let restarted = run_panel(&mut app, |reply| EngineCommand::StartGroupScale { reply }).unwrap();
    assert_eq!(
        restarted.group_scale.map(|g| g.pointing && !g.has_point_a),
        Some(true)
    );

    // Обратное взаимоисключение: включение других режимов сбрасывает сессию масштаба.
    run_panel(&mut app, |reply| EngineCommand::SetGroupMoveEnabled {
        enabled: true,
        reply,
    })
    .unwrap();
    assert!(app.group_scale.is_none());

    run_panel(&mut app, |reply| EngineCommand::StartGroupScale { reply }).unwrap();
    run_panel(&mut app, |reply| EngineCommand::SetBaselineModeEnabled {
        enabled: true,
        reply,
    })
    .unwrap();
    assert!(app.group_scale.is_none());

    run_panel(&mut app, |reply| EngineCommand::StartGroupScale { reply }).unwrap();
    run_panel(&mut app, |reply| EngineCommand::SetRasterEditMode {
        kind: RasterEditKind::Rotate,
        index: Some(0),
        reply,
    })
    .unwrap();
    assert!(app.group_scale.is_none());

    run_panel(&mut app, |reply| EngineCommand::StartGroupScale { reply }).unwrap();
    run_panel(&mut app, |reply| EngineCommand::SetBaselinePlacement {
        index: Some(1),
        reply,
    })
    .unwrap();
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

    let s = run_panel(&mut app, |reply| EngineCommand::DeleteRaster {
        index: 1,
        reply,
    })
    .unwrap();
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
    run_panel(&mut app, |reply| EngineCommand::MoveRasterLayer {
        index: 0,
        up: true,
        reply,
    })
    .unwrap();
    let after_new = app.snapshot();
    assert!(after_new.can_undo && !after_new.can_redo);

    // Порядок документа после обмена: ["середина", "низ", "верх"],
    // в списке панели (сверху вниз) слой "низ" стал вторым (индекс 1).
    assert_eq!(
        after_new
            .layers
            .iter()
            .find(|l| l.index == 0)
            .map(|l| l.name.as_str()),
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
    app.group_scale
        .as_mut()
        .unwrap()
        .click(Vec2::new(100.0, 50.0), None);
    app.group_scale
        .as_mut()
        .unwrap()
        .click(Vec2::new(100.0, 150.0), Some(60.0));

    // Ошибка валидации не записывает историю и не двигает точки.
    run_panel(&mut app, |reply| EngineCommand::ApplyGroupScale {
        meters: "0".to_owned(),
        reply,
    })
    .unwrap_err();
    assert!(!app.snapshot().can_undo);

    run_panel(&mut app, |reply| EngineCommand::ApplyGroupScale {
        meters: "200".to_owned(),
        reply,
    })
    .unwrap();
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
    run_panel(&mut app, |reply| EngineCommand::SetBaselinePlacement {
        index: Some(0),
        reply,
    })
    .unwrap();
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
    a.baseline = Some(crate::baseline::Baseline {
        a: Vec2::new(-0.5, 0.0),
        b: Vec2::new(0.5, 0.0),
    });
    app.scene.add_raster_layer(a);
    let mut b = RasterLayer::new("б".into(), img_b.clone(), 4, 4);
    b.visible = false;
    b.translate(300.0, 100.0);
    app.scene.add_raster_layer(b);
    let expected_layers = app.scene.raster_layers.clone();

    let requested = dir.join("scenes/map");
    app.save_scene_to_path(&requested)
        .expect("сохранение в новый путь");
    let saved_file = dir.join("scenes/map.json");
    assert!(saved_file.exists(), "расширение .json добавлено");
    assert_eq!(
        app.snapshot().scene_path,
        Some(saved_file.display().to_string())
    );
    // Меняем сцену, потом загружаем файл: параметры и порядок совпадают,
    // история после загрузки пуста.
    app.scene.raster_layers[0].translate(999.0, 0.0);
    app.delete_layer(1).unwrap();
    app.load_scene_from_path(&saved_file)
        .expect("загрузка сохранённой сцены");
    assert_eq!(app.scene.raster_layers, expected_layers);
    assert!(!app.snapshot().can_undo && !app.snapshot().can_redo);
    assert_eq!(app.selected_layer, None);
    assert_eq!(app.scene_path, Some(saved_file.clone()));

    // Удаляем один PNG с диска: сцена открывается, слой помечен image_missing.
    std::fs::remove_file(&img_b).unwrap();
    app.load_scene_from_path(&saved_file)
        .expect("открытие с пропавшей картинкой");
    assert_eq!(app.scene.raster_layers.len(), 2);
    assert!(!app.scene.raster_layers[0].image_missing);
    assert!(app.scene.raster_layers[1].image_missing);
    assert_eq!(app.scene.raster_layers[1].bounds, expected_layers[1].bounds);
    assert!(
        app.snapshot()
            .layers
            .iter()
            .any(|l| l.index == 1 && l.image_missing && l.name == "б")
    );

    // Битый JSON не портит текущую сцену.
    let before = app.scene.clone();
    std::fs::write(&saved_file, b"broken").unwrap();
    assert!(app.load_scene_from_path(&saved_file).is_err());
    assert_eq!(app.scene, before);

    std::fs::remove_dir_all(&dir).ok();
}
