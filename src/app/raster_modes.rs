use super::*;

impl App {
    /// Сбрасывает режим редактирования, если его целевой слой перестал быть
    /// видимым (собственной или общей галочкой). Событие панели не шлёт —
    /// вызывающая команда сама уведомляет панель о результате.
    pub(super) fn reset_edit_if_target_hidden(&mut self) {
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
    pub(super) fn set_baseline_mode_enabled(&mut self, enabled: bool) -> PanelReply {
        if enabled {
            self.cancel_structural_draft_internal();
            self.cancel_structural_line_selection_internal();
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
    pub(super) fn set_group_move_enabled(&mut self, enabled: bool) -> PanelReply {
        if enabled {
            self.cancel_structural_draft_internal();
            self.cancel_structural_line_selection_internal();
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
    pub(super) fn start_group_scale(&mut self) -> PanelReply {
        self.cancel_structural_draft_internal();
        self.cancel_structural_line_selection_internal();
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
    pub(super) fn apply_group_scale(&mut self, meters: &str) -> PanelReply {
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

    pub(super) fn reset_cursor_default(&mut self) {
        if let Some(window) = &self.window {
            window.set_cursor(CursorIcon::Default);
        }
    }

    /// Клик ЛКМ в окне сцены при активной сессии группового масштабирования:
    /// ставит точку 1 или точку 2 (с проверкой минимальной экранной длины).
    pub(super) fn begin_group_scale_press(&mut self) -> bool {
        let Some(session) = self.group_scale.as_ref() else {
            return false;
        };
        if !session.is_pointing() {
            return true;
        }
        let (Some(point_world), Some(renderer)) =
            (self.cursor_ground_point(), self.renderer.as_ref())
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
            window.set_cursor(if still_pointing {
                CursorIcon::Crosshair
            } else {
                CursorIcon::Default
            });
        }
        self.after_scene_mutation();
        true
    }

    /// Задаёт галочки «Масштабировать» и «Поворачивать» в карточке слоя. Если
    /// этот слой сейчас тащится квадратиком, незавершённый жест откатывается.
    pub(super) fn set_baseline_options(&mut self, index: usize, scale: bool, rotate: bool) -> PanelReply {
        if index >= self.scene.raster_layers.len() {
            return Err(PanelError::InvalidLayerIndex { index });
        }
        if self
            .baseline_drag
            .as_ref()
            .is_some_and(|drag| drag.layer == index)
        {
            self.rollback_active_baseline_drag();
        }
        let layer = &mut self.scene.raster_layers[index];
        layer.baseline_scale = scale;
        layer.baseline_rotate = rotate;
        Ok(self.snapshot())
    }

    /// Включает режим редактирования (`Some(index)`) на слое документа или
    /// выключает его (`None`). Режимы взаимоисключающие: включение нового
    /// инструмента заменяет предыдущий, выбирает слой и завершает незаконченный
    /// жест (с откатом недоведённого поворота или масштаба). Выключение сохраняет выбор.
    pub(super) fn set_raster_edit_mode(&mut self, kind: RasterEditKind, index: Option<usize>) -> PanelReply {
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
            self.cancel_structural_draft_internal();
            self.cancel_structural_line_selection_internal();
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
    pub(super) fn exit_raster_edit_mode(&mut self) {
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
    pub(super) fn cancel_raster_drag(&mut self) {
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
    pub(super) fn set_baseline_placement(&mut self, index: Option<usize>) -> PanelReply {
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
                self.cancel_structural_draft_internal();
                self.cancel_structural_line_selection_internal();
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
    pub(super) fn cancel_active_baseline_placement(&mut self) {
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
    pub(super) fn handle_escape(&mut self) {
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
    pub(super) fn begin_baseline_press(&mut self) -> bool {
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
        let placement_ref = self
            .baseline_placement
            .as_ref()
            .expect("постановка активна");
        let a_screen = placement_ref
            .draft_a()
            .and_then(|a| camera.world_to_screen(aspect, w, h, a.extend(SURFACE_Z)));
        let min_length = placement_ref.draft_a().map_or(0.5, |a| {
            screen_length_to_world(camera, (vw, vh), a, MIN_LINE_LENGTH_PX)
        });

        let result = {
            let placement = self
                .baseline_placement
                .as_mut()
                .expect("постановка активна");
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
    pub(super) fn update_baseline_drag(&mut self) -> bool {
        let point = self.cursor_ground_point();
        let Some(placement) = &mut self.baseline_placement else {
            return false;
        };
        let Some(layer) = self.scene.raster_layers.get(placement.layer) else {
            return false;
        };
        placement.update(point, layer)
    }

    pub(super) fn end_baseline_drag(&mut self) {
        if let Some(placement) = &mut self.baseline_placement {
            placement.end_drag();
        }
    }

    /// Откатывает незавершённое перетаскивание квадратика в общем режиме
    /// привязки: слой возвращается к геометрии момента нажатия, GPU обновляется.
    /// Возвращает `true`, если активное перетаскивание было сброшено.
    pub(super) fn rollback_active_baseline_drag(&mut self) -> bool {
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
    pub(super) fn begin_baseline_mode_press(&mut self) -> bool {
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
        let Some((index, point)) = pick_square(&candidates, cursor_screen, HIT_HALF_SIZE_PX) else {
            return false;
        };
        let layer = &self.scene.raster_layers[index];
        let baseline = layer
            .baseline
            .expect("кандидат строится из существующей линии");
        let (a_world, b_world) = baseline.world_points(layer);
        let anchor_world = match point {
            BaselinePoint::A => b_world,
            BaselinePoint::B => a_world,
        };
        let min_length_world =
            screen_length_to_world(camera, (vw, vh), anchor_world, MIN_LINE_LENGTH_PX);
        let Some(session) = BaselineDragSession::begin(
            index,
            point,
            &self.scene.raster_layers[index],
            min_length_world,
        ) else {
            // Обе галочки слоя сняты: жест не начинается и растр не меняется.
            return false;
        };
        self.history.begin(self.scene.clone());
        self.baseline_drag = Some(session);
        true
    }

    /// Перемещение курсора при активном перетаскивании квадратика в режиме
    /// привязки: обновляет геометрию слоя на GPU без перечтения текстуры.
    pub(super) fn update_baseline_mode_drag(&mut self) -> bool {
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
    pub(super) fn end_baseline_mode_drag(&mut self) -> bool {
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
    pub(super) fn sync_baseline_overlay(&mut self) {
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
        let mut vertices = baseline::overlay_vertices(
            &lines,
            &squares,
            renderer.camera(),
            renderer.viewport_size(),
        );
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
    pub(super) fn rollback_active_raster_drag(&mut self) -> bool {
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
    pub(super) fn cursor_ground_point(&self) -> Option<glam::Vec2> {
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
    pub(super) fn begin_raster_drag(&mut self) -> bool {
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
    pub(super) fn update_raster_drag(&mut self, point: Option<glam::Vec2>, cursor_y: f32) -> bool {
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
    pub(super) fn end_raster_drag(&mut self) -> bool {
        let was_dragging = self
            .raster_edit
            .as_ref()
            .is_some_and(RasterEditState::is_dragging);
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
    pub(super) fn sync_all_rasters_geometry(&mut self) {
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
    pub(super) fn begin_group_move_press(&mut self) -> bool {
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
    pub(super) fn update_group_move_drag(&mut self) -> bool {
        if self.group_move_drag.is_none() {
            return false;
        }
        let point = self.cursor_ground_point();
        let changed = {
            let drag = self
                .group_move_drag
                .as_mut()
                .expect("активность жеста проверена");
            drag.update(&mut self.scene.raster_layers, point)
        };
        if changed {
            self.sync_all_rasters_geometry();
        }
        changed
    }

    /// Отпускание левой кнопки фиксирует групповой сдвиг и сообщает панель свежий снимок.
    pub(super) fn end_group_move_drag(&mut self) -> bool {
        if self.group_move_drag.take().is_some() {
            self.history.commit(&self.scene);
            self.after_scene_mutation();
            return true;
        }
        false
    }

    /// Откатывает активный групповой жест к центрам на момент нажатия кнопки мыши,
    /// не выключая сам режим. Возвращает `true`, если жест был активен.
    pub(super) fn rollback_group_move_drag(&mut self) -> bool {
        self.history.cancel_gesture();
        let Some(drag) = self.group_move_drag.take() else {
            return false;
        };
        drag.rollback(&mut self.scene.raster_layers);
        self.sync_all_rasters_geometry();
        true
    }

    /// Обновляет рамку выбранного слоя в GPU, когда выбор, границы или угол
    /// поворота слоя изменились с прошлой загрузки; `None` прячет рамку.
    pub(super) fn sync_selection(&mut self) {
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
