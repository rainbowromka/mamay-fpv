use super::*;
use crate::structural_lines::{
    self as slines, StructuralLineDraft, StructuralLineDrag, StructuralLineDragKind,
    StructuralLineHighlight, color_from_hex,
};

impl App {
    /// Сбрасывает активный черновик и возвращает обычный курсор без событий
    /// панели и без изменения документа или истории.
    pub(super) fn cancel_structural_draft_internal(&mut self) {
        self.structural_line_draft = None;
        self.reset_cursor_default();
    }

    /// Галочка «Показывать структурные линии»: флаг интерфейса в документе
    /// (не шаг истории); при выключении черновик и выделение отменяются.
    pub(super) fn set_structural_lines_visible(&mut self, visible: bool) -> PanelReply {
        self.scene.show_structural_lines = visible;
        if !visible {
            self.cancel_structural_draft_internal();
            self.cancel_structural_line_selection_internal();
        }
        Ok(self.snapshot())
    }

    pub(super) fn selected_structural_line_dto(&self) -> Option<SelectedStructuralLineDto> {
        if !self.scene.show_structural_lines {
            return None;
        }
        let index = self.selected_structural_line?;
        let line = self.scene.structural_lines.get(index)?;
        let point_count = line.points.len();
        let embedded = self.scene.is_structural_line_embedded(index);
        let selected_vertex = self.selected_structural_vertex.filter(|&v| v < point_count);
        let continuation = self.structural_line_continuation.map(|session| {
            StructuralLineContinuationDto {
                from_start: session.from_start,
                added_count: session.added_count(point_count),
            }
        });
        Some(SelectedStructuralLineDto {
            index,
            point_count,
            color: slines::color_to_hex(line.color),
            selected_vertex,
            can_delete_vertex: !embedded && selected_vertex.is_some() && point_count > 2,
            continuation,
            embedded,
        })
    }

    /// Сброс полей выделения при загрузке сцены или `restore_history_scene`
    /// (документ уже заменён/будет заменён, история и жесты очищаются снаружи).
    pub(super) fn clear_structural_line_selection_for_reset(&mut self) {
        self.selected_structural_line = None;
        self.selected_structural_vertex = None;
        self.structural_line_drag = None;
        self.line_color_undo_before = None;
        self.structural_line_continuation = None;
    }

    fn clear_structural_line_selection_fields(&mut self) {
        self.selected_structural_line = None;
        self.selected_structural_vertex = None;
        self.structural_line_drag = None;
        self.line_color_undo_before = None;
        self.structural_line_continuation = None;
    }

    /// Записывает накопленную серию смен цвета выделенной линии одним шагом
    /// истории (если снимок до цвета отличается от текущего документа).
    pub(super) fn flush_structural_line_color_history(&mut self) {
        if let Some(before) = self.line_color_undo_before.take()
            && before != self.scene
        {
            self.history.push(before);
        }
    }

    /// Откатывает незавершённое перетаскивание точки/линии к точкам на момент
    /// нажатия мыши без шага истории и без потери стопки `redo`.
    pub(super) fn rollback_structural_line_drag(&mut self) -> bool {
        let Some(drag) = self.structural_line_drag.take() else {
            return false;
        };
        self.history.cancel_gesture();
        if let Some(line) = self.scene.structural_lines.get_mut(drag.line_index) {
            line.points = drag.original_points;
        }
        self.reset_cursor_default();
        true
    }

    /// Внутренний сброс выделения структурной линии без события панели:
    /// откатывает незаконченный жест мыши, фиксирует отложенный шаг цвета в
    /// истории (правки уже в документе) и очищает выбор.
    pub(super) fn cancel_structural_line_selection_internal(&mut self) {
        if self.selected_structural_line.is_none()
            && self.structural_line_drag.is_none()
            && self.line_color_undo_before.is_none()
        {
            return;
        }
        self.rollback_structural_line_drag();
        self.flush_structural_line_color_history();
        self.clear_structural_line_selection_fields();
        self.reset_cursor_default();
    }

    pub(super) fn has_active_raster_mouse_mode(&self) -> bool {
        self.group_scale.is_some()
            || self.baseline_placement.is_some()
            || self.scene.baseline_mode_enabled
            || self.scene.group_move_enabled
            || self.raster_edit.is_some()
    }

    /// ЛКМ вне черновика: попадание по вершине или сегменту выделяет линию
    /// (сбрасывая выбор растра) и начинает потенциальное перетаскивание.
    /// Клик мимо существующих линий снимает выделение линии. Возвращает `true`,
    /// если событие поглощено и дальше в растровые обработчики идти не нужно.
    pub(super) fn begin_structural_line_selection_press(&mut self) -> bool {
        if self.structural_line_draft.is_some()
            || self.structural_line_continuation.is_some()
            || !self.scene.show_structural_lines
            || self.has_active_raster_mouse_mode()
        {
            return false;
        }
        let hit = match (self.renderer.as_ref(), self.cursor_position) {
            (Some(renderer), Some(cursor)) => slines::pick_structural_line(
                &self.scene.structural_lines,
                renderer.camera(),
                renderer.viewport_size(),
                cursor,
            ),
            _ => None,
        };
        let ground = self.cursor_ground_point();
        self.handle_structural_line_press_hit(hit, ground)
    }

    /// Ядро обработки нажатия ЛКМ по результату хит-теста (отделено от окна и
    /// GPU для автотестов).
    pub(super) fn handle_structural_line_press_hit(
        &mut self,
        hit: Option<slines::StructuralLineHit>,
        ground: Option<glam::Vec2>,
    ) -> bool {
        if self.structural_line_continuation.is_some() {
            return true;
        }
        let hit = hit.filter(|h| h.line_index() < self.scene.structural_lines.len());
        match hit {
            Some(hit) => {
                let line_index = hit.line_index();
                self.rollback_structural_line_drag();
                if self.selected_structural_line != Some(line_index) {
                    self.flush_structural_line_color_history();
                }
                self.selected_layer = None;
                self.selection_state = None;
                self.selected_structural_line = Some(line_index);
                self.selected_structural_vertex = match hit {
                    slines::StructuralLineHit::Vertex { point, .. } => Some(point),
                    slines::StructuralLineHit::Segment { .. } => None,
                };
                // Встроенная в поверхность линия только выделяется: перетаскивание не стартует.
                if !self.scene.is_structural_line_embedded(line_index)
                    && let Some(ground) = ground.filter(|g| g.is_finite())
                {
                    let original_points =
                        self.scene.structural_lines[line_index].points.clone();
                    let kind = match hit {
                        slines::StructuralLineHit::Vertex { point, .. } => {
                            StructuralLineDragKind::Vertex(point)
                        }
                        slines::StructuralLineHit::Segment { .. } => {
                            StructuralLineDragKind::WholeLine
                        }
                    };
                    self.history.begin(self.scene.clone());
                    self.structural_line_drag = Some(StructuralLineDrag {
                        line_index,
                        kind,
                        start_ground: ground,
                        original_points,
                    });
                    if let Some(window) = &self.window {
                        window.set_cursor(CursorIcon::Grabbing);
                    }
                }
                self.after_scene_mutation();
                true
            }
            None => {
                if self.selected_structural_line.is_some()
                    || self.structural_line_drag.is_some()
                {
                    self.cancel_structural_line_selection_internal();
                    self.after_scene_mutation();
                    true
                } else {
                    false
                }
            }
        }
    }

    /// Перемещение мыши при активном перетаскивании выделенной линии: считает
    /// позицию от точек на момент нажатия по дельте плоскости `Z = 0` (без
    /// накопления погрешности). Возвращает `true`, если точки изменились.
    pub(super) fn update_structural_line_drag(
        &mut self,
        point_world: Option<glam::Vec2>,
    ) -> bool {
        let Some(point) = point_world.filter(|p| p.is_finite()) else {
            return false;
        };
        let Some(drag) = self.structural_line_drag.as_ref() else {
            return false;
        };
        if self.scene.is_structural_line_embedded(drag.line_index) {
            return false;
        }
        let delta = point - drag.start_ground;
        if !delta.is_finite() {
            return false;
        }
        let kind = drag.kind;
        let original_points = &drag.original_points;
        let Some(line) = self.scene.structural_lines.get_mut(drag.line_index) else {
            return false;
        };
        match kind {
            StructuralLineDragKind::Vertex(index) => {
                let Some(&origin) = original_points.get(index) else {
                    return false;
                };
                let next = origin + delta;
                if line.points.get(index).is_none_or(|&current| current == next) {
                    false
                } else {
                    line.points[index] = next;
                    true
                }
            }
            StructuralLineDragKind::WholeLine => {
                let next: Vec<glam::Vec2> =
                    original_points.iter().map(|p| *p + delta).collect();
                if line.points == next {
                    false
                } else {
                    line.points = next;
                    true
                }
            }
        }
    }

    /// Отпускание ЛКМ: фиксирует жест одним шагом истории (если документ
    /// изменился) и синхронизирует снимок панели.
    pub(super) fn end_structural_line_drag(&mut self) -> bool {
        if self.structural_line_drag.take().is_some() {
            self.history.commit(&self.scene);
            self.reset_cursor_default();
            self.after_scene_mutation();
            true
        } else {
            false
        }
    }

    /// Общее удаление выбранной вершины для `Del` и кнопки «Удалить вершину»:
    /// только если выбрана вершина и остаётся ≥ 2 точек; один шаг истории,
    /// после удаления ни одна вершина не выбрана.
    fn delete_selected_vertex_internal(&mut self) {
        if self.structural_line_continuation.is_some() {
            return;
        }
        self.rollback_structural_line_drag();
        let Some(index) = self
            .selected_structural_line
            .filter(|&i| i < self.scene.structural_lines.len())
        else {
            return;
        };
        if self.scene.is_structural_line_embedded(index) {
            return;
        }
        let point_count = self.scene.structural_lines[index].points.len();
        if point_count <= 2 {
            return;
        }
        let Some(vertex) = self.selected_structural_vertex.filter(|&v| v < point_count) else {
            return;
        };
        self.flush_structural_line_color_history();
        let before = self.scene.clone();
        self.scene.structural_lines[index].points.remove(vertex);
        self.history.push(before);
        self.selected_structural_vertex = None;
    }

    pub(super) fn save_selected_structural_line(&mut self) -> PanelReply {
        self.cancel_structural_line_selection_internal();
        Ok(self.snapshot())
    }

    pub(super) fn delete_selected_structural_vertex(&mut self) -> PanelReply {
        self.delete_selected_vertex_internal();
        Ok(self.snapshot())
    }

    pub(super) fn delete_selected_structural_line(&mut self) -> PanelReply {
        if let Some(index) = self
            .selected_structural_line
            .filter(|&i| i < self.scene.structural_lines.len())
        {
            if self.scene.is_structural_line_embedded(index) {
                return Ok(self.snapshot());
            }
            self.rollback_structural_line_drag();
            self.flush_structural_line_color_history();
            let before = self.scene.clone();
            self.scene.remove_structural_line(index);
            self.history.push(before);
        }
        self.clear_structural_line_selection_fields();
        self.reset_cursor_default();
        Ok(self.snapshot())
    }

    pub(super) fn set_selected_structural_line_color(&mut self, hex: &str) -> PanelReply {
        let color = color_from_hex(hex).ok_or(PanelError::InvalidStructuralLineColor)?;
        if let Some(index) = self
            .selected_structural_line
            .filter(|&i| i < self.scene.structural_lines.len())
            && !self.scene.is_structural_line_embedded(index)
            && self.scene.structural_lines[index].color != color
        {
            if self.line_color_undo_before.is_none() {
                self.line_color_undo_before = Some(self.scene.clone());
            }
            self.scene.structural_lines[index].color = color;
        }
        Ok(self.snapshot())
    }

    /// Вход в продолжение выделенной линии от начала или от конца. Уже
    /// поставленные ранее точки не трогаются, `original_len` фиксируется один
    /// раз на сессию (повторный старт меняет только направление).
    fn start_structural_line_continuation_internal(&mut self, from_start: bool) -> bool {
        let Some(index) = self
            .selected_structural_line
            .filter(|&i| i < self.scene.structural_lines.len())
        else {
            return false;
        };
        if self.scene.is_structural_line_embedded(index) {
            return false;
        }
        let point_len = self.scene.structural_lines[index].points.len();
        if point_len < 2 {
            return false;
        }
        self.rollback_structural_line_drag();
        self.flush_structural_line_color_history();
        self.selected_structural_vertex = None;
        match &mut self.structural_line_continuation {
            Some(session) => session.from_start = from_start,
            None => {
                self.structural_line_continuation =
                    Some(StructuralLineContinuation::new(from_start, point_len));
            }
        }
        if let Some(window) = &self.window {
            window.set_cursor(CursorIcon::Crosshair);
        }
        true
    }

    pub(super) fn start_structural_line_continuation(&mut self, from_start: bool) -> PanelReply {
        if self.scene.show_structural_lines && self.structural_line_draft.is_none() {
            self.start_structural_line_continuation_internal(from_start);
        }
        Ok(self.snapshot())
    }

    fn exit_structural_line_continuation_internal(&mut self) -> bool {
        if self.structural_line_continuation.take().is_some() {
            self.reset_cursor_default();
            true
        } else {
            false
        }
    }

    /// Выход только из продолжения: точки остаются в документе, линия остаётся
    /// выделенной, курсор возвращается к обычному.
    pub(super) fn exit_structural_line_continuation(&mut self) -> PanelReply {
        self.exit_structural_line_continuation_internal();
        Ok(self.snapshot())
    }

    /// Ставит точку продолжения в документ с порогом 10 экранных пикселей от
    /// активного конца (в том числе для первой добавленной точки). Одна поставленная
    /// точка — один шаг `History` и синхронизация панели.
    pub(super) fn add_structural_continuation_point(
        &mut self,
        point_world: Option<glam::Vec2>,
        screen_distance_px: Option<f32>,
    ) -> bool {
        let Some(session) = self.structural_line_continuation else {
            return false;
        };
        let Some(index) = self
            .selected_structural_line
            .filter(|&i| i < self.scene.structural_lines.len())
        else {
            return false;
        };
        if self.scene.is_structural_line_embedded(index) {
            return false;
        }
        let Some(point) = point_world.filter(|p| p.is_finite()) else {
            return false;
        };
        if !screen_distance_px.is_some_and(|d| d.is_finite() && d >= slines::MIN_POINT_DISTANCE_PX) {
            return false;
        }
        self.flush_structural_line_color_history();
        let before = self.scene.clone();
        session.insert_point(&mut self.scene.structural_lines[index].points, point);
        self.history.push(before);
        self.after_scene_mutation();
        true
    }

    /// Клик ЛКМ в режиме продолжения: всегда поглощается (не двигает и не
    /// выбирает существующие вершины/сегменты), ставит точку при пересечении
    /// луча с `SURFACE_Z` и соблюдении порога 10 px от активного конца.
    pub(super) fn begin_structural_continuation_press(&mut self) -> bool {
        let Some(session) = self.structural_line_continuation else {
            return false;
        };
        let point_world = self.cursor_ground_point();
        let screen_distance = match (
            self.selected_structural_line
                .and_then(|i| self.scene.structural_lines.get(i)),
            self.cursor_position,
            self.renderer.as_ref(),
        ) {
            (Some(line), Some(cursor), Some(renderer)) => session
                .active_end(&line.points)
                .and_then(|end| {
                    slines::screen_distance_px(renderer.camera(), renderer.viewport_size(), end, cursor)
                }),
            _ => None,
        };
        self.add_structural_continuation_point(point_world, screen_distance);
        true
    }

    /// `Backspace` в продолжении: удаляет только добавленные в этой сессии
    /// точки, не ниже `original_len`; одна удалённая точка — один шаг истории.
    pub(super) fn remove_last_continuation_point(&mut self) -> bool {
        let Some(session) = self.structural_line_continuation else {
            return false;
        };
        let Some(index) = self
            .selected_structural_line
            .filter(|&i| i < self.scene.structural_lines.len())
        else {
            return false;
        };
        if self.scene.is_structural_line_embedded(index) {
            return false;
        }
        let before = self.scene.clone();
        if !session.remove_last_added(&mut self.scene.structural_lines[index].points) {
            return false;
        }
        self.history.push(before);
        self.after_scene_mutation();
        true
    }

    /// Применяет вычисленное действие `Insert` к выделенной линии. Возвращает
    /// `true`, если режим или документ изменились.
    pub(super) fn apply_insert_action(&mut self, action: Option<slines::InsertKeyAction>) -> bool {
        match action {
            Some(slines::InsertKeyAction::StartContinuation { from_start }) => {
                self.start_structural_line_continuation_internal(from_start)
            }
            Some(slines::InsertKeyAction::InsertVertex { segment, point }) => {
                if !point.is_finite() {
                    return false;
                }
                let Some(index) = self
                    .selected_structural_line
                    .filter(|&i| i < self.scene.structural_lines.len())
                else {
                    return false;
                };
                if self.scene.is_structural_line_embedded(index)
                    || segment + 1 > self.scene.structural_lines[index].points.len()
                {
                    return false;
                }
                self.flush_structural_line_color_history();
                let before = self.scene.clone();
                self.scene.structural_lines[index]
                    .points
                    .insert(segment + 1, point);
                self.history.push(before);
                self.selected_structural_vertex = None;
                true
            }
            None => false,
        }
    }

    /// Обработчик `Insert` в окне сцены (выделенная линия уже проверена):
    /// работает только вне продолжения и черновика, считает цель по экранным
    /// пикселям курсора и лучу на `Z = 0`.
    pub(super) fn handle_insert_key(&mut self) -> bool {
        if self.structural_line_continuation.is_some() || self.structural_line_draft.is_some() {
            return false;
        }
        let action = match (
            self.selected_structural_line,
            self.renderer.as_ref(),
            self.cursor_position,
        ) {
            (Some(index), Some(renderer), Some(cursor)) => {
                let ground = self.cursor_ground_point();
                self.scene.structural_lines.get(index).and_then(|line| {
                    slines::insert_action_for_line(
                        &line.points,
                        renderer.camera(),
                        renderer.viewport_size(),
                        cursor,
                        ground,
                    )
                })
            }
            _ => None,
        };
        self.apply_insert_action(action)
    }

    /// Горячие клавиши окна сцены при выделенной структурной линии (вызывается
    /// после обработчика черновика). Возвращает `true`, если клавиша поглощена
    /// и не должна попасть в общие `Del`/`Esc`/`PageUp`/`PageDown`.
    pub(super) fn handle_structural_line_selection_key(
        &mut self,
        code: KeyCode,
        repeat: bool,
    ) -> bool {
        if self.selected_structural_line.is_none() {
            return false;
        }
        match code {
            KeyCode::Escape => {
                if self.structural_line_drag.is_some() {
                    if !repeat {
                        self.rollback_structural_line_drag();
                        self.after_scene_mutation();
                    }
                } else if !repeat {
                    if self.exit_structural_line_continuation_internal() {
                        self.after_scene_mutation();
                    } else {
                        self.cancel_structural_line_selection_internal();
                        self.after_scene_mutation();
                    }
                }
                true
            }
            KeyCode::Enter => {
                if !repeat {
                    self.save_selected_structural_line().ok();
                    self.after_scene_mutation();
                }
                true
            }
            KeyCode::Insert => {
                if !repeat && self.handle_insert_key() {
                    self.after_scene_mutation();
                }
                true
            }
            KeyCode::Backspace => {
                if !repeat {
                    self.remove_last_continuation_point();
                }
                true
            }
            KeyCode::Delete => {
                if !repeat {
                    self.delete_selected_structural_vertex().ok();
                    self.after_scene_mutation();
                }
                true
            }
            KeyCode::PageUp | KeyCode::PageDown => true,
            _ => false,
        }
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
        self.cancel_structural_line_selection_internal();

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
        let cursor_point = if self.scene.show_structural_lines
            && (self.structural_line_draft.is_some()
                || self.structural_line_continuation.is_some())
        {
            self.cursor_ground_point()
        } else {
            None
        };
        let continuation_from_start = if self.structural_line_draft.is_none() {
            self.structural_line_continuation.map(|session| session.from_start)
        } else {
            None
        };
        let selection = if self.scene.show_structural_lines
            && self.structural_line_draft.is_none()
        {
            self.selected_structural_line
                .filter(|&i| i < self.scene.structural_lines.len())
                .map(|line| StructuralLineHighlight {
                    line,
                    vertex: self.selected_structural_vertex,
                })
        } else {
            None
        };
        let Some(renderer) = &mut self.renderer else {
            return;
        };
        let vertices = if self.scene.show_structural_lines {
            slines::overlay_vertices_with_selection(
                &self.scene.structural_lines,
                self.structural_line_draft.as_ref(),
                cursor_point,
                continuation_from_start,
                selection,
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
                EngineEvent::SceneChanged(s) => Some(s.as_ref().clone()),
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

    use crate::structural_lines::StructuralLineHit;

    /// Полноценный клик ЛКМ (нажатие и сразу отпускание) по цели хит-теста.
    fn click_line(app: &mut App, hit: StructuralLineHit, ground: Vec2) -> bool {
        let pressed = app.handle_structural_line_press_hit(Some(hit), Some(ground));
        app.end_structural_line_drag();
        pressed
    }

    fn seed_lines(app: &mut App) -> Vec<StructuralLine> {
        let lines = vec![
            StructuralLine {
                points: vec![Vec2::new(0.0, 0.0), Vec2::new(100.0, 0.0), Vec2::new(200.0, 50.0)],
                color: Vec3::new(0.0, 0.9, 0.7),
            },
            StructuralLine {
                points: vec![Vec2::new(0.0, 500.0), Vec2::new(300.0, 500.0)],
                color: Vec3::new(1.0, 0.0, 1.0),
            },
        ];
        app.scene.structural_lines = lines.clone();
        lines
    }

    #[test]
    fn selection_press_updates_dto_clears_raster_and_click_miss_deselects() {
        let (mut app, log) = app_with_events();
        add_raster(&mut app, "растр");
        app.selected_layer = Some(0);
        app.selection_state = Some((0, app.scene.raster_layers[0].bounds, 0.0));
        let lines = seed_lines(&mut app);

        let before_events = scene_changed_count(&log);
        assert!(click_line(&mut app, StructuralLineHit::Vertex { line: 0, point: 1 }, lines[0].points[1]));
        assert_eq!(app.selected_layer, None);
        assert!(app.selection_state.is_none());
        assert!(scene_changed_count(&log) > before_events, "выбор линии шлёт SceneChanged в панель");
        let dto = app.snapshot().selected_structural_line.expect("DTO выбранной линии");
        assert_eq!(dto.index, 0);
        assert_eq!(dto.point_count, 3);
        assert_eq!(dto.color, crate::structural_lines::color_to_hex(lines[0].color));
        assert_eq!(dto.selected_vertex, Some(1));
        assert!(dto.can_delete_vertex);

        // Переключение на сегмент второй линии сбрасывает выбранную вершину.
        assert!(click_line(&mut app, StructuralLineHit::Segment { line: 1, segment: 0 }, Vec2::new(150.0, 500.0)));
        let dto = app.snapshot().selected_structural_line.unwrap();
        assert_eq!(dto.index, 1);
        assert_eq!(dto.selected_vertex, None);
        assert!(!dto.can_delete_vertex);

        // Клик мимо снимает выделение и откатывает открытый жест без изменения точек.
        let points_before_miss = app.scene.structural_lines[1].points.clone();
        assert!(app.handle_structural_line_press_hit(None, None));
        assert!(app.snapshot().selected_structural_line.is_none());
        assert_eq!(app.scene.structural_lines[1].points, points_before_miss);
        assert!(!app.handle_structural_line_press_hit(None, None), "повторный клик мимо вне выделения не поглощается");

        // Когда линии скрыты галочкой, выделение со сцены не начинается.
        app.scene.show_structural_lines = false;
        assert!(!app.begin_structural_line_selection_press());
    }

    #[test]
    fn vertex_drag_preserves_grab_offset_z0_and_records_single_history_step() {
        let (mut app, _log) = app_with_events();
        let lines = seed_lines(&mut app);
        assert!(!app.history.can_undo());

        let vertex_index = 1;
        let original_v = lines[0].points[vertex_index];
        let press_ground = original_v + Vec2::new(3.0, -4.0);
        assert!(app.handle_structural_line_press_hit(Some(StructuralLineHit::Vertex { line: 0, point: vertex_index }), Some(press_ground)));
        assert!(!app.history.can_undo(), "начало жеста ещё не пишет историю");

        assert!(!app.update_structural_line_drag(Some(press_ground)), "без сдвига ничего не меняется");
        assert!(app.update_structural_line_drag(Some(press_ground + Vec2::new(40.0, -20.0))));
        assert_eq!(
            app.scene.structural_lines[0].points[vertex_index],
            original_v + Vec2::new(40.0, -20.0),
            "вершина двигается на дельту курсора без прыжка к точке нажатия"
        );
        assert_eq!(app.scene.structural_lines[0].points[0], lines[0].points[0], "соседняя точка не меняется");
        assert_eq!(app.scene.structural_lines[1], lines[1], "другая линия не меняется");

        assert!(app.end_structural_line_drag());
        assert!(app.structural_line_drag.is_none());
        assert!(app.history.can_undo());
        assert!(app.snapshot().selected_structural_line.is_some(), "после отпускания линия остаётся выделенной");

        // Один шаг истории на всё перетаскивание.
        app.undo_operation().unwrap();
        assert_eq!(app.scene.structural_lines[0].points, lines[0].points);
        assert!(app.snapshot().selected_structural_line.is_none(), "undo сбрасывает выделение");
    }

    #[test]
    fn vertex_click_without_move_creates_no_history_step_or_redo_loss() {
        let (mut app, _log) = app_with_events();
        let lines = seed_lines(&mut app);
        // Создаём честный undo и redo через сохранение черновика.
        app.start_structural_line_draft().unwrap();
        app.add_structural_point(Some(Vec2::ZERO), None);
        app.add_structural_point(Some(Vec2::new(50.0, 50.0)), Some(30.0));
        app.save_structural_line_draft().unwrap();
        app.undo_operation().unwrap();
        assert!(app.history.can_redo());
        app.scene.structural_lines = lines.clone();

        let v = lines[0].points[0];
        assert!(app.handle_structural_line_press_hit(Some(StructuralLineHit::Vertex { line: 0, point: 0 }), Some(v)));
        assert!(app.end_structural_line_drag());
        assert!(app.history.can_redo(), "клик без сдвига не должен чистить redo");
    }

    #[test]
    fn esc_and_focus_loss_during_drag_rollback_points_keep_selection_and_redo() {
        let (mut app, _log) = app_with_events();
        let lines = seed_lines(&mut app);
        // Подготовим непустой redo.
        app.start_structural_line_draft().unwrap();
        app.add_structural_point(Some(Vec2::ZERO), None);
        app.add_structural_point(Some(Vec2::new(50.0, 0.0)), Some(30.0));
        app.save_structural_line_draft().unwrap();
        app.undo_operation().unwrap();
        app.scene.structural_lines = lines.clone();
        assert!(app.history.can_redo());

        for via_focus in [false, true] {
            assert!(app.handle_structural_line_press_hit(Some(StructuralLineHit::Vertex { line: 0, point: 0 }), Some(lines[0].points[0])));
            assert!(app.update_structural_line_drag(Some(lines[0].points[0] + Vec2::new(150.0, 80.0))));
            assert_ne!(app.scene.structural_lines[0].points[0], lines[0].points[0]);

            if via_focus {
                assert!(app.rollback_structural_line_drag());
            } else {
                assert!(app.handle_structural_line_selection_key(KeyCode::Escape, false));
            }
            assert_eq!(app.scene.structural_lines[0].points, lines[0].points, "жест откатан");
            assert_eq!(app.snapshot().selected_structural_line.as_ref().map(|d| d.index), Some(0), "линия остаётся выделенной");
            assert!(app.history.can_redo(), "redo не потерян при откате жеста");
            assert!(app.structural_line_drag.is_none());

            app.handle_structural_line_selection_key(KeyCode::Escape, false);
            assert!(app.snapshot().selected_structural_line.is_none(), "повторный Esc вне жеста снимает выделение");
        }
    }

    #[test]
    fn whole_line_drag_moves_all_points_together_and_esc_rolls_back() {
        let (mut app, _log) = app_with_events();
        let lines = seed_lines(&mut app);
        let press_ground = Vec2::new(50.0, 3.0);
        assert!(app.handle_structural_line_press_hit(Some(StructuralLineHit::Segment { line: 0, segment: 0 }), Some(press_ground)));
        assert_eq!(app.selected_structural_vertex, None);
        let delta = Vec2::new(120.0, -75.0);
        assert!(app.update_structural_line_drag(Some(press_ground + delta)));
        let expected: Vec<Vec2> = lines[0].points.iter().map(|p| *p + delta).collect();
        assert_eq!(app.scene.structural_lines[0].points, expected, "все точки сдвинуты на один вектор");
        assert_eq!(app.scene.structural_lines[0].color, lines[0].color);
        assert!(app.end_structural_line_drag());

        // Повторное перетаскивание и отмена по Esc.
        assert!(app.handle_structural_line_press_hit(Some(StructuralLineHit::Segment { line: 0, segment: 1 }), Some(press_ground + delta)));
        assert!(app.update_structural_line_drag(Some(press_ground + delta * 2.0)));
        assert!(app.handle_structural_line_selection_key(KeyCode::Escape, false));
        assert_eq!(app.scene.structural_lines[0].points, expected, "Esc во время второго жеста вернул состояние до его начала");
        app.undo_operation().unwrap();
        assert_eq!(app.scene.structural_lines[0].points, lines[0].points, "один undo откатывает первый жест целиком");
    }

    #[test]
    fn delete_vertex_and_delete_line_rules_and_commands_via_panel() {
        let (mut app, _log) = app_with_events();
        let layer_idx = add_raster(&mut app, "растр");
        let lines = seed_lines(&mut app);

        // Выбираем вершину 0 первой линии и удаляем Del (repeat игнорируется).
        assert!(click_line(&mut app, StructuralLineHit::Vertex { line: 0, point: 0 }, lines[0].points[0]));
        assert!(app.handle_structural_line_selection_key(KeyCode::Delete, true));
        assert_eq!(app.scene.structural_lines[0].points.len(), 3);
        assert!(app.handle_structural_line_selection_key(KeyCode::Delete, false));
        assert_eq!(app.scene.structural_lines[0].points.len(), 2);
        assert_eq!(app.selected_structural_vertex, None);
        assert_eq!(app.scene.structural_lines[0].points, vec![lines[0].points[1], lines[0].points[2]]);
        assert!(app.scene.structural_lines[0].points.len() >= 2);
        // Повторный Del без выбранной вершины ничего не делает и не удаляет линию.
        assert!(app.handle_structural_line_selection_key(KeyCode::Delete, false));
        assert_eq!(app.scene.structural_lines.len(), 2);
        assert_eq!(app.scene.structural_lines[0].points.len(), 2);

        // В двухточечной линии даже с выбранной вершиной удаление запрещено.
        assert!(click_line(&mut app, StructuralLineHit::Vertex { line: 1, point: 0 }, lines[1].points[0]));
        let dto = app.snapshot().selected_structural_line.unwrap();
        assert!(!dto.can_delete_vertex, "can_delete_vertex false при 2 точках");
        assert!(app.handle_structural_line_selection_key(KeyCode::Delete, false));
        assert_eq!(app.scene.structural_lines[1].points.len(), 2);
        run_cmd(&mut app, |reply| EngineCommand::DeleteSelectedStructuralVertex { reply }).unwrap();
        assert_eq!(app.scene.structural_lines[1].points.len(), 2);

        // Пока выделена линия, Del поглощается и растр не удаляет.
        app.selected_layer = Some(layer_idx);
        assert!(app.handle_structural_line_selection_key(KeyCode::Delete, false));
        assert_eq!(app.scene.raster_layers.len(), 1, "растр не удалён Del при выделенной линии");
        assert!(app.handle_structural_line_selection_key(KeyCode::Escape, false));
        app.selected_layer = Some(layer_idx);
        assert!(!app.handle_structural_line_selection_key(KeyCode::Delete, false), "вне выделения линии Del идёт растру");

        // Кнопка «Удалить вершину» на 3-точечной линии удаляет именно выбранную вершину одним шагом истории.
        app.scene.structural_lines = lines.clone();
        click_line(&mut app, StructuralLineHit::Vertex { line: 0, point: 0 }, lines[0].points[0]);
        run_cmd(&mut app, |reply| EngineCommand::DeleteSelectedStructuralVertex { reply }).unwrap();
        assert_eq!(app.scene.structural_lines[0].points, vec![lines[0].points[1], lines[0].points[2]]);
        assert_eq!(app.selected_structural_vertex, None);
        app.undo_operation().unwrap();
        assert_eq!(app.scene.structural_lines[0].points, lines[0].points);

        // Вне выделения линии Del по-прежнему удаляет выбранный растр.
        app.select_layer(Some(layer_idx)).unwrap();
        assert!(!app.handle_structural_line_selection_key(KeyCode::Delete, false));
        app.delete_selected_layer();
        assert!(app.scene.raster_layers.is_empty());
    }

    #[test]
    fn delete_selected_line_removes_only_target_and_undo_redo_restores() {
        let (mut app, _log) = app_with_events();
        let lines = seed_lines(&mut app);
        click_line(&mut app, StructuralLineHit::Segment { line: 1, segment: 0 }, Vec2::new(100.0, 500.0));

        let snap = run_cmd(&mut app, |reply| EngineCommand::DeleteSelectedStructuralLine { reply }).unwrap();
        assert!(snap.selected_structural_line.is_none());
        assert_eq!(app.scene.structural_lines.len(), 1);
        assert_eq!(app.scene.structural_lines[0], lines[0]);

        app.undo_operation().unwrap();
        assert_eq!(app.scene.structural_lines, lines, "Ctrl+Z возвращает удалённую линию с теми же точками и цветом");
        app.redo_operation().unwrap();
        assert_eq!(app.scene.structural_lines.len(), 1, "Ctrl+Y снова удаляет её");
        assert_eq!(app.scene.structural_lines[0], lines[0]);

        // Команды удаления/сохранения без выбранной линии — безопасные no-op.
        assert!(run_cmd(&mut app, |reply| EngineCommand::DeleteSelectedStructuralLine { reply }).is_ok());
        assert!(run_cmd(&mut app, |reply| EngineCommand::DeleteSelectedStructuralVertex { reply }).is_ok());
        assert!(run_cmd(&mut app, |reply| EngineCommand::SaveSelectedStructuralLine { reply }).is_ok());
        assert_eq!(app.scene.structural_lines.len(), 1);
    }

    #[test]
    fn color_changes_live_in_document_group_into_one_history_step() {
        let (mut app, _log) = app_with_events();
        let lines = seed_lines(&mut app);
        click_line(&mut app, StructuralLineHit::Segment { line: 0, segment: 0 }, Vec2::new(50.0, 0.0));

        for hex in ["#111111", "#222222", "#ff4400"] {
            let snap = run_cmd(&mut app, |reply| EngineCommand::SetSelectedStructuralLineColor { color: hex.to_owned(), reply }).unwrap();
            assert_eq!(snap.selected_structural_line.as_ref().unwrap().color, hex);
            assert_eq!(snap.selected_structural_line.as_ref().unwrap().color, slines::color_to_hex(app.scene.structural_lines[0].color));
            assert!(!snap.can_undo, "неотложенный шаг цвета ещё не в истории");
        }
        assert_eq!(app.scene.structural_lines[0].color, color_from_hex("#ff4400").unwrap());
        assert_eq!(app.scene.structural_lines[1].color, lines[1].color, "цвет другой линии не менялся");

        // Невалидный цвет — ошибка, цвет не портится.
        let err = run_cmd(&mut app, |reply| EngineCommand::SetSelectedStructuralLineColor { color: "bad".to_owned(), reply }).unwrap_err();
        assert_eq!(err, PanelError::InvalidStructuralLineColor);
        assert_eq!(app.scene.structural_lines[0].color, color_from_hex("#ff4400").unwrap());

        // Ctrl+Z сразу после серии правок цвета (без Enter) сначала фиксирует и тут же откатывает цвет одним шагом.
        app.undo_operation().unwrap();
        assert_eq!(app.scene.structural_lines[0].color, lines[0].color, "один undo вернул исходный цвет после серии движений палитры");
        assert!(app.snapshot().selected_structural_line.is_none());

        // Повторно выделяем, меняем цвет и закрываем Enter: правки уже в документе, история — один шаг.
        click_line(&mut app, StructuralLineHit::Segment { line: 0, segment: 0 }, Vec2::new(50.0, 0.0));
        run_cmd(&mut app, |reply| EngineCommand::SetSelectedStructuralLineColor { color: "#123456".to_owned(), reply }).unwrap();
        assert!(app.handle_structural_line_selection_key(KeyCode::Enter, false));
        assert!(app.selected_structural_line.is_none());
        assert!(app.history.can_undo());
        app.undo_operation().unwrap();
        assert_eq!(app.scene.structural_lines[0].color, lines[0].color, "после Enter цвет фиксирован одним шагом истории");

        // Команда «Сохранить» панели ведёт себя как Enter (закрывает выделение и сохраняет цвет на лету).
        click_line(&mut app, StructuralLineHit::Segment { line: 1, segment: 0 }, Vec2::new(50.0, 500.0));
        run_cmd(&mut app, |reply| EngineCommand::SetSelectedStructuralLineColor { color: "#abcdef".to_owned(), reply }).unwrap();
        let snap = run_cmd(&mut app, |reply| EngineCommand::SaveSelectedStructuralLine { reply }).unwrap();
        assert!(snap.selected_structural_line.is_none());
        assert_eq!(slines::color_to_hex(app.scene.structural_lines[1].color), "#abcdef");
    }

    #[test]
    fn enter_esc_and_visibility_undo_redo_load_reset_selection_and_mutual_exclusions() {
        let (mut app, log) = app_with_events();
        add_raster(&mut app, "а");
        add_raster(&mut app, "б");
        let lines = seed_lines(&mut app);

        // Взаимоисключение: старт выделения невозможен при активных растровых режимах.
        for mode in 0..5 {
            match mode {
                0 => app.set_raster_edit_mode(RasterEditKind::Move, Some(0)).unwrap(),
                1 => app.set_baseline_mode_enabled(true).unwrap(),
                2 => app.set_baseline_placement(Some(0)).unwrap(),
                3 => app.set_group_move_enabled(true).unwrap(),
                _ => app.start_group_scale().unwrap(),
            };
            assert!(app.has_active_raster_mouse_mode());
            assert!(!app.begin_structural_line_selection_press());
            // Включение каждого режима уже сбросило выделение линии, если оно было.
            assert!(app.selected_structural_line.is_none());
        }
        // Выключаем все режимы через свежий App сценарий.
        app.raster_edit = None;
        app.scene.baseline_mode_enabled = false;
        app.baseline_placement = None;
        app.scene.group_move_enabled = false;
        app.group_scale = None;
        assert!(!app.has_active_raster_mouse_mode());

        // Выбор линии сбрасывает выбор растра; select_layer из панели снимает выбор линии.
        app.selected_layer = Some(1);
        click_line(&mut app, StructuralLineHit::Segment { line: 0, segment: 0 }, Vec2::new(10.0, 0.0));
        assert_eq!(app.selected_layer, None);
        app.select_layer(Some(1)).unwrap();
        assert!(app.selected_structural_line.is_none(), "выбор растра из панели снимает выделение линии");

        // Выбор линии при активном выборе растра в сцене: raster_edit не включён, но selected_layer сбрасывается.
        click_line(&mut app, StructuralLineHit::Segment { line: 0, segment: 0 }, Vec2::new(10.0, 0.0));
        assert_eq!(app.selected_layer, None);

        // Обратно: включение растровых режимов снимает выделение линии.
        for mode in 0..5 {
            click_line(&mut app, StructuralLineHit::Segment { line: 0, segment: 0 }, Vec2::new(10.0, 0.0));
            assert!(app.selected_structural_line.is_some());
            match mode {
                0 => app.set_raster_edit_mode(RasterEditKind::Rotate, Some(0)).unwrap(),
                1 => app.set_baseline_mode_enabled(true).unwrap(),
                2 => app.set_baseline_placement(Some(1)).unwrap(),
                3 => app.set_group_move_enabled(true).unwrap(),
                _ => app.start_group_scale().unwrap(),
            };
            assert!(app.selected_structural_line.is_none(), "режим {mode} должен снять выделение линии");
            app.raster_edit = None;
            app.scene.baseline_mode_enabled = false;
            app.baseline_placement = None;
            app.scene.group_move_enabled = false;
            app.group_scale = None;
            app.history.cancel_gesture();
        }

        // Старт черновика снимает выделение линии.
        click_line(&mut app, StructuralLineHit::Segment { line: 0, segment: 0 }, Vec2::new(10.0, 0.0));
        app.start_structural_line_draft().unwrap();
        assert!(app.selected_structural_line.is_none());
        assert!(app.structural_line_draft.is_some());
        app.cancel_structural_line_draft().unwrap();

        // Снятие галочки видимости сбрасывает выделение.
        click_line(&mut app, StructuralLineHit::Segment { line: 0, segment: 0 }, Vec2::new(10.0, 0.0));
        run_cmd(&mut app, |reply| EngineCommand::SetStructuralLinesVisible { visible: false, reply }).unwrap();
        assert!(app.selected_structural_line.is_none());
        assert_eq!(app.snapshot().selected_structural_line, None);

        // PageUp/PageDown во время выделения поглощаются и не крутят выбор растра.
        run_cmd(&mut app, |reply| EngineCommand::SetStructuralLinesVisible { visible: true, reply }).unwrap();
        click_line(&mut app, StructuralLineHit::Segment { line: 0, segment: 0 }, Vec2::new(10.0, 0.0));
        assert!(app.handle_structural_line_selection_key(KeyCode::PageDown, false));
        assert!(app.handle_structural_line_selection_key(KeyCode::PageUp, false));
        assert_eq!(app.selected_layer, None);

        // Esc вне перетаскивания снимает выделение и шлёт SceneChanged.
        let before = scene_changed_count(&log);
        assert!(app.handle_structural_line_selection_key(KeyCode::Escape, false));
        assert!(app.selected_structural_line.is_none());
        assert!(scene_changed_count(&log) > before);

        // Перетаскивание вершины, сброшенное undo во время жеста: откат жеста не ломает стек истории.
        app.handle_structural_line_press_hit(Some(StructuralLineHit::Vertex { line: 0, point: 1 }), Some(lines[0].points[1]));
        app.update_structural_line_drag(Some(lines[0].points[1] + Vec2::new(60.0, 0.0)));
        app.undo_operation().unwrap();
        assert_eq!(app.scene.structural_lines[0].points, lines[0].points, "undo при незавершённом жесте откатывает жест и возвращает чистую линию");
        assert!(app.selected_structural_line.is_none());
        assert_eq!(app.scene.structural_lines.len(), 2);
    }

    #[test]
    fn edited_lines_roundtrip_json_and_load_resets_selection() {
        let dir = TempDir::new("sl-edit-roundtrip");
        let path = dir.0.join("edited.json");
        let (mut app, _log) = app_with_events();
        seed_lines(&mut app);
        app.handle_structural_line_press_hit(Some(StructuralLineHit::Vertex { line: 0, point: 1 }), Some(Vec2::new(100.0, 0.0)));
        app.update_structural_line_drag(Some(Vec2::new(130.0, 45.0)));
        app.end_structural_line_drag();
        run_cmd(&mut app, |reply| EngineCommand::SetSelectedStructuralLineColor { color: "#336699".to_owned(), reply }).unwrap();

        // Сохранение до Enter (живое редактирование) пишет актуальные точки и цвет.
        assert!(app.save_scene_to_path(&path).is_ok(), "активное выделение не мешает сохранению JSON");
        let loaded_scene = crate::scene_io::load_scene(&path).unwrap();
        assert_eq!(loaded_scene.structural_lines[0].points[1], Vec2::new(130.0, 45.0));
        assert_eq!(slines::color_to_hex(loaded_scene.structural_lines[0].color), "#336699");
        assert_eq!(loaded_scene.structural_lines[0].points.len(), 3);

        // Загрузка сцены сбрасывает выделение линии.
        app.load_scene_from_path(&path).unwrap();
        assert!(app.selected_structural_line.is_none());
        assert_eq!(app.snapshot().selected_structural_line, None);
        assert_eq!(app.scene.structural_lines, loaded_scene.structural_lines);
    }

    #[test]
    fn insert_vertex_inserts_at_i_plus_1_with_one_history_step_and_clears_vertex() {
        let (mut app, _log) = app_with_events();
        let lines = seed_lines(&mut app);

        // Без выделенной линии ни Insert, ни применение действия ничего не меняют.
        assert!(!app.handle_structural_line_selection_key(KeyCode::Insert, false));
        assert!(!app.apply_insert_action(Some(slines::InsertKeyAction::InsertVertex {
            segment: 0,
            point: Vec2::new(50.0, 0.0),
        })));
        assert_eq!(app.scene.structural_lines, lines);
        assert!(!app.history.can_undo());

        click_line(&mut app, StructuralLineHit::Vertex { line: 0, point: 2 }, lines[0].points[2]);
        assert_eq!(app.selected_structural_vertex, Some(2));

        let new_point = Vec2::new(140.0, 25.0);
        assert!(app.handle_structural_line_selection_key(KeyCode::Insert, true), "repeat Insert поглощается");
        assert_eq!(app.scene.structural_lines[0].points.len(), 3, "repeat Insert не вставляет точку");
        // Прямое применение решения хит-теста (без окна рендерера в тесте).
        assert!(app.apply_insert_action(Some(slines::InsertKeyAction::InsertVertex {
            segment: 1,
            point: new_point,
        })));
        assert_eq!(
            app.scene.structural_lines[0].points,
            vec![lines[0].points[0], lines[0].points[1], new_point, lines[0].points[2]],
            "точка вставлена ровно на позицию segment + 1"
        );
        assert_eq!(app.selected_structural_vertex, None, "вставленная вершина не выделяется");
        assert_eq!(app.snapshot().selected_structural_line.unwrap().selected_vertex, None);
        assert_eq!(app.scene.structural_lines[1], lines[1]);

        app.undo_operation().unwrap();
        assert_eq!(app.scene.structural_lines[0].points, lines[0].points, "один Ctrl+Z убирает вставленную точку");
        app.redo_operation().unwrap();
        assert_eq!(
            app.scene.structural_lines[0].points,
            vec![lines[0].points[0], lines[0].points[1], new_point, lines[0].points[2]]
        );

        // Вставка после смены цвета фиксирует отложенный шаг цвета отдельно и понятно.
        assert!(click_line(&mut app, StructuralLineHit::Segment { line: 0, segment: 0 }, Vec2::new(50.0, 0.0)));
        app.set_selected_structural_line_color("#112233").unwrap();
        assert!(app.apply_insert_action(Some(slines::InsertKeyAction::InsertVertex {
            segment: 0,
            point: Vec2::new(50.0, 0.0),
        })));
        assert!(app.history.can_undo());
    }

    #[test]
    fn insert_action_from_geometry_starts_end_continuations_or_inserts() {
        use crate::camera::Camera;
        use crate::scene::SURFACE_Z;
        let camera = Camera::new(Vec3::new(0.0, -1500.0, 1500.0), Vec3::ZERO);
        let viewport = (1280u32, 720u32);
        let aspect = viewport.0 as f32 / viewport.1 as f32;
        let ground_at = |sx: f32, sy: f32| {
            let ray = camera.screen_to_ray(aspect, viewport.0 as f32, viewport.1 as f32, sx, sy);
            ray.at(ray.horizontal_plane_intersection(SURFACE_Z).unwrap()).truncate()
        };
        let to_screen = |p: Vec2| camera.world_to_screen(aspect, viewport.0 as f32, viewport.1 as f32, p.extend(SURFACE_Z)).unwrap();

        let (mut app, _log) = app_with_events();
        let line = StructuralLine {
            points: vec![ground_at(400.0, 360.0), ground_at(800.0, 360.0), ground_at(1000.0, 560.0)],
            color: Vec3::ONE,
        };
        app.scene.structural_lines = vec![line.clone()];
        // Даже если курсор стоит на другой невыделенной линии, Insert без выделения — no-op.
        app.scene.structural_lines.push(StructuralLine {
            points: vec![ground_at(100.0, 100.0), ground_at(150.0, 150.0)],
            color: Vec3::ONE,
        });
        assert!(!app.handle_insert_key());
        assert!(!app.handle_structural_line_selection_key(KeyCode::Insert, false));
        assert_eq!(app.scene.structural_lines[0], line);

        click_line(&mut app, StructuralLineHit::Segment { line: 0, segment: 0 }, line.points[0] + Vec2::new(50.0, 0.0));

        // У первой вершины — продолжение от начала.
        let s0 = to_screen(line.points[0]);
        let action = slines::insert_action_for_line(&line.points, &camera, viewport, (s0.0 + 4.0, s0.1), None);
        assert_eq!(action, Some(slines::InsertKeyAction::StartContinuation { from_start: true }));
        assert!(app.apply_insert_action(action));
        let dto = app.snapshot().selected_structural_line.unwrap();
        assert_eq!(dto.continuation, Some(StructuralLineContinuationDto { from_start: true, added_count: 0 }));
        assert_eq!(app.selected_structural_vertex, None);

        // Повторный Insert во время продолжения — поглощённый no-op.
        let count_before = app.scene.structural_lines[0].points.len();
        assert!(app.handle_structural_line_selection_key(KeyCode::Insert, false));
        assert_eq!(app.scene.structural_lines[0].points.len(), count_before);
        assert_eq!(app.structural_line_continuation.unwrap().original_len, count_before);

        // Выход из продолжения и Insert у последней вершины — продолжение от конца.
        assert!(app.exit_structural_line_continuation_internal());
        let s_last = to_screen(*line.points.last().unwrap());
        let action = slines::insert_action_for_line(&line.points, &camera, viewport, (s_last.0, s_last.1 - 3.0), None);
        assert_eq!(action, Some(slines::InsertKeyAction::StartContinuation { from_start: false }));
        assert!(app.apply_insert_action(action));
        assert!(!app.snapshot().selected_structural_line.unwrap().continuation.unwrap().from_start);

        // Продолжение сбрасывается, Insert в середине сегмента 0 вставляет точку между 0 и 1.
        app.exit_structural_line_continuation_internal();
        let mid_screen = {
            let a = to_screen(line.points[0]);
            let b = to_screen(line.points[1]);
            ((a.0 + b.0) * 0.5, (a.1 + b.1) * 0.5)
        };
        let ground = ground_at(mid_screen.0, mid_screen.1 + 2.0);
        let action = slines::insert_action_for_line(&line.points, &camera, viewport, (mid_screen.0, mid_screen.1 + 2.0), Some(ground));
        assert!(matches!(action, Some(slines::InsertKeyAction::InsertVertex { segment: 0, .. })));
        assert!(app.apply_insert_action(action));
        assert_eq!(app.scene.structural_lines[0].points.len(), 4);
        assert_eq!(app.scene.structural_lines[0].points[3], line.points[2]);
        assert_eq!(app.selected_structural_vertex, None);

        // Далеко от выделенной линии и у ближнего конца (<10 px) — None.
        assert_eq!(slines::insert_action_for_line(&line.points, &camera, viewport, (50.0, 50.0), Some(Vec2::ZERO)), None);
        assert_eq!(slines::insert_action_for_line(&line.points, &camera, viewport, (s_last.0 - 8.0, s_last.1), Some(ground_at(s_last.0 - 8.0, s_last.1))), None);
    }

    #[test]
    fn continuation_live_points_threshold_backspace_and_undo_steps() {
        let (mut app, log) = app_with_events();
        let lines = seed_lines(&mut app);
        click_line(&mut app, StructuralLineHit::Segment { line: 0, segment: 0 }, Vec2::new(50.0, 0.0));
        app.selected_structural_vertex = Some(1);

        for from_start in [false, true] {
            app.structural_line_continuation = None;
            app.selected_structural_line = Some(0);
            app.scene.structural_lines[0] = lines[0].clone();
            assert!(app.start_structural_line_continuation(from_start).is_ok());
            assert!(app.structural_line_continuation.is_some());
            assert_eq!(app.selected_structural_vertex, None, "старт продолжения сбрасывает выбранную вершину");
            assert!(!app.history.can_undo(), "сам вход в продолжение не создаёт шаг истории");

            // Порог 10 px от активного конца действует и для первой добавленной точки.
            let events_before = scene_changed_count(&log);
            assert!(!app.add_structural_continuation_point(Some(Vec2::new(300.0, 300.0)), Some(9.9)));
            assert!(!app.add_structural_continuation_point(Some(Vec2::new(300.0, 300.0)), None));
            assert!(!app.add_structural_continuation_point(Some(Vec2::new(f32::NAN, 0.0)), Some(50.0)));
            assert_eq!(scene_changed_count(&log), events_before, "близкий клик не шлёт SceneChanged");
            assert_eq!(app.scene.structural_lines[0].points.len(), 3);

            // Первые точки: от конца в конец, от начала — перед первой.
            assert!(app.add_structural_continuation_point(Some(Vec2::new(-500.0, 100.0)), Some(10.0)));
            assert!(app.add_structural_continuation_point(Some(Vec2::new(-800.0, 200.0)), Some(40.0)));
            let points = &app.scene.structural_lines[0].points;
            if from_start {
                assert_eq!(points[0], Vec2::new(-800.0, 200.0));
                assert_eq!(points[1], Vec2::new(-500.0, 100.0));
                assert_eq!(&points[2..], &lines[0].points);
            } else {
                assert_eq!(points[3], Vec2::new(-500.0, 100.0));
                assert_eq!(points[4], Vec2::new(-800.0, 200.0));
                assert_eq!(&points[..3], &lines[0].points);
            }
            let dto = app.snapshot().selected_structural_line.unwrap();
            assert_eq!(dto.point_count, 5);
            assert_eq!(dto.continuation.unwrap().added_count, 2);
            assert_eq!(last_snapshot(&log).selected_structural_line.unwrap().point_count, 5);
            assert!(app.history.can_undo());

            // Backspace через клавиатурный обработчик снимает только новые точки (repeat игнорируется).
            assert!(app.handle_structural_line_selection_key(KeyCode::Backspace, true));
            assert_eq!(app.scene.structural_lines[0].points.len(), 5);
            assert!(app.handle_structural_line_selection_key(KeyCode::Backspace, false));
            assert_eq!(app.scene.structural_lines[0].points.len(), 4);
            assert_eq!(app.structural_line_continuation.as_ref().map(|c| c.from_start), Some(from_start));
            assert!(app.handle_structural_line_selection_key(KeyCode::Backspace, false));
            assert_eq!(app.scene.structural_lines[0].points, lines[0].points, "исходные точки на месте");
            // Дальнейший Backspace не ниже original_len, режим остаётся активным.
            assert!(app.handle_structural_line_selection_key(KeyCode::Backspace, false));
            assert_eq!(app.scene.structural_lines[0].points, lines[0].points);
            assert!(app.structural_line_continuation.is_some());

            // Можно ставить новые точки после очистки добавленных.
            assert!(app.add_structural_continuation_point(Some(Vec2::new(700.0, -300.0)), Some(25.0)));
            assert_eq!(app.snapshot().selected_structural_line.unwrap().continuation.unwrap().added_count, 1);

            // Del в продолжении поглощается и не удаляет вершины, даже если вершина вдруг выбрана.
            app.selected_structural_vertex = Some(1);
            let len_before_del = app.scene.structural_lines[0].points.len();
            assert!(app.handle_structural_line_selection_key(KeyCode::Delete, false));
            assert_eq!(app.scene.structural_lines[0].points.len(), len_before_del);
            app.selected_structural_vertex = None;

            // Ctrl+Z откатывает ровно одну поставленную точку и сбрасывает продолжение/выделение.
            app.undo_operation().unwrap();
            assert_eq!(app.scene.structural_lines[0].points, lines[0].points);
            assert!(app.structural_line_continuation.is_none());
            assert!(app.selected_structural_line.is_none());
            app.redo_operation().unwrap();
            assert_eq!(app.scene.structural_lines[0].points.len(), 4);
            assert!(app.structural_line_continuation.is_none());

            app.scene.structural_lines[0] = lines[0].clone();
            app.history = crate::history::History::default();
        }

        // Вне продолжения Backspace при выделенной линии — поглощённый no-op.
        click_line(&mut app, StructuralLineHit::Segment { line: 0, segment: 0 }, Vec2::new(50.0, 0.0));
        assert!(app.handle_structural_line_selection_key(KeyCode::Backspace, false));
        assert_eq!(app.scene.structural_lines[0], lines[0]);
        assert!(!app.history.can_undo());
    }

    #[test]
    fn continuation_mouse_never_drags_vertices_and_esc_enter_exit_rules_hold() {
        let (mut app, log) = app_with_events();
        let lines = seed_lines(&mut app);

        for from_start in [false, true] {
            app.scene.structural_lines = lines.clone();
            click_line(&mut app, StructuralLineHit::Segment { line: 0, segment: 0 }, Vec2::new(50.0, 0.0));
            run_cmd(&mut app, |reply| EngineCommand::StartStructuralLineContinuation { from_start, reply }).unwrap();
            assert!(app.snapshot().selected_structural_line.as_ref().unwrap().continuation.is_some());

            // ЛКМ по существующей вершине/сегменту в продолжении не начинает перетаскивание.
            assert!(!app.begin_structural_line_selection_press());
            assert!(app.handle_structural_line_press_hit(
                Some(StructuralLineHit::Vertex { line: 0, point: 1 }),
                Some(lines[0].points[1])
            ));
            assert!(app.structural_line_drag.is_none());
            assert_eq!(app.scene.structural_lines[0].points, lines[0].points);
            assert_eq!(app.snapshot().selected_structural_line.as_ref().unwrap().selected_vertex, None);

            assert!(app.add_structural_continuation_point(Some(Vec2::new(600.0, 300.0)), Some(30.0)));
            assert!(app.add_structural_continuation_point(Some(Vec2::new(900.0, 500.0)), Some(40.0)));
            let after_points = app.scene.structural_lines[0].points.clone();
            assert_ne!(after_points, lines[0].points);

            // Первый Esc выходит только из продолжения (repeat Esc игнорируется).
            assert!(app.handle_structural_line_selection_key(KeyCode::Escape, true));
            assert!(app.structural_line_continuation.is_some());
            assert!(app.handle_structural_line_selection_key(KeyCode::Escape, false));
            assert!(app.structural_line_continuation.is_none());
            assert!(app.selected_structural_line.is_some(), "линия остаётся выделенной после первого Esc");
            assert_eq!(app.snapshot().selected_structural_line.unwrap().continuation, None);
            assert_eq!(app.scene.structural_lines[0].points, after_points, "точки сохранены после выхода из продолжения");

            // Второй Esc снимает выделение линии.
            assert!(app.handle_structural_line_selection_key(KeyCode::Escape, false));
            assert!(app.selected_structural_line.is_none());
            assert_eq!(app.scene.structural_lines[0].points, after_points);

            // Enter и кнопка «Сохранить»/«Завершить» завершают продолжение и снимают выделение.
            for via_command in [false, true] {
                app.scene.structural_lines = lines.clone();
                click_line(&mut app, StructuralLineHit::Segment { line: 0, segment: 0 }, Vec2::new(50.0, 0.0));
                app.start_structural_line_continuation(from_start).unwrap();
                app.add_structural_continuation_point(Some(Vec2::new(777.0, 333.0)), Some(30.0));
                let expected_points = app.scene.structural_lines[0].points.clone();
                if via_command {
                    let snap = run_cmd(&mut app, |reply| EngineCommand::SaveSelectedStructuralLine { reply }).unwrap();
                    assert!(snap.selected_structural_line.is_none());
                } else {
                    assert!(app.handle_structural_line_selection_key(KeyCode::Enter, false));
                    assert!(app.selected_structural_line.is_none());
                }
                assert!(app.structural_line_continuation.is_none());
                assert_eq!(app.scene.structural_lines[0].points, expected_points);
            }

            // Кнопка «Выйти из продолжения» через команду панели — как первый Esc.
            app.scene.structural_lines = lines.clone();
            click_line(&mut app, StructuralLineHit::Segment { line: 0, segment: 0 }, Vec2::new(50.0, 0.0));
            app.start_structural_line_continuation(true).unwrap();
            app.add_structural_continuation_point(Some(Vec2::new(-500.0, -200.0)), Some(30.0));
            let snap = run_cmd(&mut app, |reply| EngineCommand::ExitStructuralLineContinuation { reply }).unwrap();
            let dto = snap.selected_structural_line.expect("линия остаётся выделенной");
            assert_eq!(dto.continuation, None);
            assert_eq!(dto.point_count, 4);
            assert!(last_snapshot(&log).selected_structural_line.unwrap().continuation.is_none());
        }

        // Команды старта/выхода без выделенной линии — безопасные no-op.
        app.cancel_structural_line_selection_internal();
        let scene_before_noop = app.scene.clone();
        let undo_before_noop = app.history.can_undo();
        assert!(run_cmd(&mut app, |reply| EngineCommand::StartStructuralLineContinuation { from_start: true, reply }).unwrap().selected_structural_line.is_none());
        assert!(run_cmd(&mut app, |reply| EngineCommand::ExitStructuralLineContinuation { reply }).is_ok());
        assert_eq!(app.scene, scene_before_noop);
        assert_eq!(app.history.can_undo(), undo_before_noop, "команды вне сессии не создают шагов истории");
    }

    fn reset_scene_modes_for_continuation(app: &mut App) {
        app.scene.show_structural_lines = true;
        app.raster_edit = None;
        app.baseline_placement = None;
        app.scene.baseline_mode_enabled = false;
        app.scene.group_move_enabled = false;
        app.group_scale = None;
        app.structural_line_draft = None;
    }

    #[test]
    fn continuation_resets_on_draft_raster_modes_visibility_and_load() {
        let (mut app, _log) = app_with_events();
        let layer_idx = add_raster(&mut app, "а");
        add_raster(&mut app, "б");
        let lines = seed_lines(&mut app);

        for reset_kind in 0..9 {
            app.scene.structural_lines = lines.clone();
            app.history = crate::history::History::default();
            reset_scene_modes_for_continuation(&mut app);
            click_line(&mut app, StructuralLineHit::Segment { line: 0, segment: 0 }, Vec2::new(50.0, 0.0));
            app.start_structural_line_continuation(false).unwrap();
            assert!(app.add_structural_continuation_point(Some(Vec2::new(500.0, 250.0)), Some(30.0)));
            let live_points = app.scene.structural_lines[0].points.clone();

            match reset_kind {
                0 => { app.start_structural_line_draft().unwrap(); }
                1 => { app.set_raster_edit_mode(RasterEditKind::Move, Some(0)).unwrap(); }
                2 => { app.set_baseline_placement(Some(0)).unwrap(); }
                3 => { app.set_baseline_mode_enabled(true).unwrap(); }
                4 => { app.set_group_move_enabled(true).unwrap(); }
                5 => { app.start_group_scale().unwrap(); }
                6 => { app.set_structural_lines_visible(false).unwrap(); }
                7 => { app.select_layer(Some(layer_idx)).unwrap(); }
                _ => {
                    let dir = TempDir::new("sl-cont-load");
                    let path = dir.0.join("scene.json");
                    app.save_scene_to_path(&path).unwrap();
                    app.load_scene_from_path(&path).unwrap();
                }
            }
            assert!(app.structural_line_continuation.is_none(), "сброс {reset_kind} должен выключить продолжение");
            assert!(app.selected_structural_line.is_none(), "сброс {reset_kind} снимает выделение линии");
            if reset_kind != 8 {
                assert_eq!(app.scene.structural_lines[0].points, live_points, "точки, поставленные на лету, не теряются ({reset_kind})");
            } else {
                assert_eq!(app.scene.structural_lines[0].points, live_points, "после сохранения и загрузки JSON точки на месте");
            }
        }

        // Закрытие окна/сброс для restore_history_scene очищает продолжение.
        app.scene.structural_lines = lines;
        click_line(&mut app, StructuralLineHit::Segment { line: 0, segment: 0 }, Vec2::new(50.0, 0.0));
        app.start_structural_line_continuation(true).unwrap();
        app.clear_structural_line_selection_for_reset();
        assert!(app.structural_line_continuation.is_none());
        assert!(app.selected_structural_line.is_none());
    }
}
