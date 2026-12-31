use super::*;

impl App {
    /// Горячая клавиша `T` в окне сцены: переключает режим полупрозрачности.
    pub(super) fn toggle_raster_opacity(&mut self) {
        let next = !self.scene.raster_opacity_enabled;
        if self.set_raster_opacity_enabled(next).is_ok() {
            self.after_scene_mutation();
        }
    }

    pub(super) fn undo_hotkey(&mut self) {
        if let Err(error) = self.undo_operation() {
            self.status_message = Some(error.to_string());
        }
        self.after_scene_mutation();
    }

    pub(super) fn redo_hotkey(&mut self) {
        if let Err(error) = self.redo_operation() {
            self.status_message = Some(error.to_string());
        }
        self.after_scene_mutation();
    }

    pub(super) fn save_scene_hotkey(&mut self, save_as: bool) {
        if let Err(error) = self.save_scene_for_panel(save_as) {
            self.status_message = Some(error.to_string());
        }
        self.after_scene_mutation();
    }

    pub(super) fn load_scene_hotkey(&mut self) {
        if let Err(error) = self.load_scene_for_panel() {
            self.status_message = Some(error.to_string());
        }
        self.after_scene_mutation();
    }

    /// Переключает выбранный слой по кругу: `direction` 1 — вперёд,
    /// -1 — назад; пустой список выбора не меняет.
    pub(super) fn cycle_selection(&mut self, direction: i64) {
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
    pub(super) fn delete_selected_layer(&mut self) {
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
    pub(super) fn import_raster(&mut self) {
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

    pub(super) fn handle_window_event(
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
                self.structural_overlay_vertices = None;
                self.structural_line_draft = None;
                self.clear_structural_line_selection_for_reset();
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
                    if self.rollback_structural_line_drag() {
                        self.after_scene_mutation();
                    }
                    self.rollback_active_baseline_drag();
                    if self.rollback_group_move_drag() {
                        self.after_scene_mutation();
                    }
                    if let Some(placement) = &mut self.baseline_placement {
                        placement.end_drag();
                    }
                    window.set_cursor_visible(true);
                    window.set_cursor(CursorIcon::Default);
                } else if self.structural_line_draft.is_some()
                    || self.structural_line_continuation.is_some()
                {
                    window.set_cursor(CursorIcon::Crosshair);
                }
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                self.ctrl_pressed = modifiers.state().control_key();
                self.shift_pressed = modifiers.state().shift_key();
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic,
                ..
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
                    if self.handle_structural_draft_key(code, event.repeat) {
                        return;
                    }
                    if self.handle_structural_line_selection_key(code, event.repeat) {
                        return;
                    }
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
                        KeyCode::PageDown if self.structural_line_draft.is_none() => {
                            self.cycle_selection(1)
                        }
                        KeyCode::PageUp if self.structural_line_draft.is_none() => {
                            self.cycle_selection(-1)
                        }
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
                } else if self.structural_line_draft.is_some()
                    || self.structural_line_continuation.is_some()
                {
                    CursorIcon::Crosshair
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
                        if self.structural_line_draft.is_some() {
                            self.begin_structural_line_press();
                        } else if self.structural_line_continuation.is_some() {
                            self.begin_structural_continuation_press();
                        } else if self.group_scale.is_some() {
                            self.begin_group_scale_press();
                        } else if !self.begin_structural_line_selection_press() {
                            if self.begin_baseline_press() {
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
                    }
                } else {
                    self.end_structural_line_drag();
                    self.end_baseline_drag();
                    self.end_baseline_mode_drag();
                    self.end_raster_drag();
                    self.end_group_move_drag();
                    let cursor = if self.baseline_placement.is_some()
                        || self.structural_line_draft.is_some()
                        || self.structural_line_continuation.is_some()
                        || self
                            .group_scale
                            .as_ref()
                            .is_some_and(GroupScaleSession::is_pointing)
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
                        pointer_focus_distance(renderer.camera(), renderer.viewport_size(), cursor)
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
                if self.structural_line_draft.is_some()
                    || self.structural_line_continuation.is_some()
                {
                    // Движение мыши в рисовании/продолжении обновляет только
                    // предпросмотр сегмента (без событий состояния в панель).
                    window.request_redraw();
                    return;
                }
                if self.structural_line_drag.is_some() {
                    let point = self.cursor_ground_point();
                    if self.update_structural_line_drag(point) {
                        window.request_redraw();
                    }
                } else if self
                    .baseline_placement
                    .as_ref()
                    .is_some_and(BaselinePlacement::is_dragging)
                {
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
                } else if self
                    .raster_edit
                    .as_ref()
                    .is_some_and(RasterEditState::is_dragging)
                {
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
                self.sync_structural_overlay();
                self.sync_terrain_to_gpu();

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

    pub(super) fn handle_device_event(&mut self, event: DeviceEvent) {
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
