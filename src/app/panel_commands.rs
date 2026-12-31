use super::*;

impl App {
    /// Спрашивает файл PNG/JPG в диалоге и декодирует его. Отмена диалога —
    /// тихий выход (`None`); битый или отсутствующий файл — `RasterError`.
    /// Общая часть горячей клавиши I и команды панели: дальше изображение
    /// применяет [`App::apply_raster_import`].
    pub(super) fn pick_and_load_raster(
        &mut self,
    ) -> Option<Result<(DecodedImage, std::path::PathBuf), raster::RasterError>> {
        if self.window.is_none() || self.renderer.is_none() {
            return None;
        }
        // Диалог блокирует цикл событий: окно «замерзает» на время выбора —
        // допустимо для редактора при однократном импорте.
        let path = rfd::FileDialog::new()
            .set_title("Импортировать растровый слой")
            .add_filter("Изображения PNG/JPG", &["png", "jpg", "jpeg"])
            .pick_file()?;
        Some(raster::load_raster(&path).map(|image| (image, path)))
    }

    /// Добавляет декодированное изображение как слой в документ и GPU и
    /// выбирает его. Единственная операция импорта: её вызывают и горячая
    /// клавиша I, и команда панели. Возвращает индекс нового слоя.
    pub(super) fn apply_raster_import(&mut self, image: DecodedImage, path: std::path::PathBuf) -> usize {
        let fitted = {
            let renderer = self
                .renderer
                .as_mut()
                .expect("проверка renderer перед вызовом");
            raster::fit_image(&image, renderer.max_texture_dimension())
        };
        let name = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .map(str::to_owned)
            .unwrap_or_else(|| "слой".to_owned());
        let before = self.scene.clone();
        let index =
            self.scene
                .add_raster_layer(RasterLayer::new(name, path, image.width, image.height));
        self.history.push(before);
        let layer = &self.scene.raster_layers[index];
        self.renderer
            .as_mut()
            .expect("проверка renderer перед вызовом")
            .add_raster(
                &fitted,
                layer.quad_corners(),
                layer.effective_opacity(self.scene.raster_opacity_enabled),
                layer.visible,
            );
        debug_assert_eq!(
            self.renderer
                .as_ref()
                .expect("проверка renderer перед вызовом")
                .raster_count(),
            self.scene.raster_layers.len(),
            "GPU-слои рассинхронизированы с документом"
        );
        self.cancel_structural_line_selection_internal();
        self.selected_layer = Some(index);
        self.status_message = None;
        index
    }

    /// Импорт растра по команде панели. Без окна сцены — ошибка; отмена
    /// диалога — текущий снимок без изменений.
    pub(super) fn import_raster_for_panel(&mut self) -> PanelReply {
        if self.window.is_none() || self.renderer.is_none() {
            return Err(PanelError::NoSceneWindow);
        }
        let Some(loaded) = self.pick_and_load_raster() else {
            return Ok(self.snapshot());
        };
        let (image, path) = loaded.map_err(|error| {
            eprintln!("{error}");
            self.status_message = Some(error.to_string());
            PanelError::from(error)
        })?;
        self.apply_raster_import(image, path);
        Ok(self.snapshot())
    }

    /// Выбирает растровый слой по индексу; `None` сбрасывает выбор.
    pub(super) fn select_layer(&mut self, index: Option<usize>) -> PanelReply {
        match index {
            None => self.selected_layer = None,
            Some(index) if index < self.scene.raster_layers.len() => {
                self.cancel_structural_line_selection_internal();
                self.selected_layer = Some(index);
            }
            Some(index) => return Err(PanelError::InvalidLayerIndex { index }),
        }
        Ok(self.snapshot())
    }

    /// Удаляет слой по индексу из документа и GPU; выбор переходит к слою,
    /// занявшему удалённую позицию, список пустеет — выбор сбрасывается.
    pub(super) fn delete_layer(&mut self, index: usize) -> Result<(), PanelError> {
        if index >= self.scene.raster_layers.len() {
            return Err(PanelError::InvalidLayerIndex { index });
        }
        self.rollback_active_raster_drag();
        self.rollback_active_baseline_drag();
        self.rollback_group_move_drag();
        let before = self.scene.clone();
        self.scene.remove_raster_layer(index);
        self.history.push(before);
        if let Some(renderer) = &mut self.renderer {
            debug_assert!(renderer.remove_raster(index), "GPU-слой отсутствует");
        }
        let count = self.scene.raster_layers.len();
        self.selected_layer = match self.selected_layer {
            None => None,
            Some(_) if count == 0 => None,
            Some(selected) if selected > index => Some(selected - 1),
            Some(_) => Some(index.min(count - 1)),
        };
        if let Some(edit) = &mut self.raster_edit
            && !edit.adjust_after_removal(index)
        {
            self.raster_edit = None;
            if let Some(window) = &self.window {
                window.set_cursor(CursorIcon::Default);
            }
        }
        if let Some(placement) = &mut self.baseline_placement
            && !placement.adjust_after_removal(index)
        {
            self.baseline_placement = None;
            if let Some(window) = &self.window {
                window.set_cursor(CursorIcon::Default);
            }
        }
        Ok(())
    }

    /// Перезаливает альфу всех GPU-растров с учётом текущего режима
    /// полупрозрачности (вершинный буфер 4 вершин, текстуры не трогаются).
    pub(super) fn sync_rasters_opacity_to_gpu(&mut self) {
        let enabled = self.scene.raster_opacity_enabled;
        if let Some(renderer) = &mut self.renderer {
            for (index, layer) in self.scene.raster_layers.iter().enumerate() {
                renderer.update_raster_geometry(
                    index,
                    layer.quad_corners(),
                    layer.effective_opacity(enabled),
                );
            }
        }
    }

    /// Ползунок карточки: задаёт непрозрачность слоя и автоматически включает
    /// режим полупрозрачности. Значение приходит в `0.0..=1.0` (клампится слоем).
    pub(super) fn set_raster_layer_opacity(&mut self, index: usize, opacity: f32) -> PanelReply {
        let Some(layer) = self.scene.raster_layers.get_mut(index) else {
            return Err(PanelError::InvalidLayerIndex { index });
        };
        layer.set_opacity(opacity);
        self.scene.raster_opacity_enabled = true;
        self.sync_rasters_opacity_to_gpu();
        Ok(self.snapshot())
    }

    /// Включает/выключает режим полупрозрачности без изменения `opacity` слоёв.
    pub(super) fn set_raster_opacity_enabled(&mut self, enabled: bool) -> PanelReply {
        self.scene.raster_opacity_enabled = enabled;
        self.sync_rasters_opacity_to_gpu();
        Ok(self.snapshot())
    }

    /// Сохраняет документ в файл и запоминает путь (для следующего `Ctrl+S`).
    pub(super) fn save_scene_to_path(&mut self, path: &std::path::Path) -> Result<(), PanelError> {
        let path = scene_io::with_json_extension(path.to_path_buf());
        scene_io::save_scene(&path, &self.scene)?;
        self.scene_path = Some(path);
        self.status_message = None;
        Ok(())
    }

    /// Загружает документ из файла атомарно: при ошибке чтения или формата
    /// текущая сцена и история не меняются. При успехе история очищается,
    /// активные режимы сбрасываются, GPU пересобирается (для отсутствующих
    /// картинок — плейсхолдер и `image_missing`).
    pub(super) fn load_scene_from_path(&mut self, path: &std::path::Path) -> Result<(), PanelError> {
        let loaded = scene_io::load_scene(path)?;
        self.baseline_placement = None;
        self.baseline_drag = None;
        self.raster_edit = None;
        self.group_move_drag = None;
        self.group_scale = None;
        self.structural_line_draft = None;
        self.clear_structural_line_selection_for_reset();
        self.history.clear();
        self.scene = loaded;
        self.scene_path = Some(path.to_path_buf());
        self.selected_layer = None;
        self.selection_state = None;
        self.reset_cursor_default();

        if let Some(renderer) = &mut self.renderer {
            renderer.set_surface_visible(self.scene.show_surface);
            renderer.set_grid_visible(self.scene.show_grid);
            renderer.set_rasters_visible(self.scene.show_rasters);
        }
        self.sync_terrain_to_gpu();
        self.grid_step = None;
        let missing = self.rebuild_rasters_gpu();
        self.status_message = if missing.is_empty() {
            None
        } else {
            Some(format!("Файлы картинок не найдены ({})", missing.len()))
        };
        Ok(())
    }

    /// Сохранение по команде панели или горячей клавише: в известный путь без
    /// диалога (кроме `save_as`) либо через системный диалог `rfd`.
    pub(super) fn save_scene_for_panel(&mut self, save_as: bool) -> PanelReply {
        if !save_as && let Some(path) = self.scene_path.clone() {
            self.save_scene_to_path(&path)?;
            return Ok(self.snapshot());
        }
        let mut dialog = rfd::FileDialog::new()
            .set_title(if save_as {
                "Сохранить сцену как…"
            } else {
                "Сохранить сцену"
            })
            .add_filter(
                "Файл сцены Мамай (*.json)",
                &[scene_io::SCENE_FILE_EXTENSION],
            )
            .set_file_name("scene.json");
        if let Some(dir) = self
            .scene_path
            .as_ref()
            .and_then(|path| path.parent())
            .filter(|dir| dir.exists())
        {
            dialog = dialog.set_directory(dir);
        }
        let Some(path) = dialog.save_file() else {
            return Ok(self.snapshot());
        };
        self.save_scene_to_path(&path)?;
        Ok(self.snapshot())
    }

    /// Загрузка по команде панели или `Ctrl+O`: диалог `rfd` →
    /// [`App::load_scene_from_path`]. Отмена диалога — текущий снимок.
    pub(super) fn load_scene_for_panel(&mut self) -> PanelReply {
        let Some(path) = rfd::FileDialog::new()
            .set_title("Загрузить сцену")
            .add_filter(
                "Файл сцены Мамай (*.json)",
                &[scene_io::SCENE_FILE_EXTENSION],
            )
            .pick_file()
        else {
            return Ok(self.snapshot());
        };
        self.load_scene_from_path(&path)?;
        Ok(self.snapshot())
    }

    /// Отмена последней операции с растрами. Флаги интерфейса (поверхность,
    /// сетка, видимость растров, полупрозрачность, режимы привязки и сдвига)
    /// не откатываются — восстанавливаются слои и их параметры.
    pub(super) fn undo_operation(&mut self) -> PanelReply {
        self.rollback_structural_line_drag();
        self.flush_structural_line_color_history();
        if let Some(restored) = self.history.undo(&self.scene) {
            self.restore_history_scene(restored);
        } else {
            self.cancel_structural_draft_internal();
            self.cancel_structural_line_selection_internal();
        }
        Ok(self.snapshot())
    }

    /// Повтор ранее отменённой операции с растрами (см. [`App::undo_operation`]).
    pub(super) fn redo_operation(&mut self) -> PanelReply {
        self.rollback_structural_line_drag();
        self.flush_structural_line_color_history();
        if let Some(restored) = self.history.redo(&self.scene) {
            self.restore_history_scene(restored);
        } else {
            self.cancel_structural_draft_internal();
            self.cancel_structural_line_selection_internal();
        }
        Ok(self.snapshot())
    }

    pub(super) fn restore_history_scene(&mut self, mut restored: SceneDocument) {
        restored.show_surface = self.scene.show_surface;
        restored.show_grid = self.scene.show_grid;
        restored.show_rasters = self.scene.show_rasters;
        restored.raster_opacity_enabled = self.scene.raster_opacity_enabled;
        restored.baseline_mode_enabled = self.scene.baseline_mode_enabled;
        restored.group_move_enabled = self.scene.group_move_enabled;
        restored.show_structural_lines = self.scene.show_structural_lines;
        restored.show_wireframe = self.scene.show_wireframe;
        restored.surface_above_rasters = self.scene.surface_above_rasters;
        restored.surface_opacity = self.scene.surface_opacity;

        self.baseline_placement = None;
        self.baseline_drag = None;
        self.raster_edit = None;
        self.group_move_drag = None;
        self.group_scale = None;
        self.structural_line_draft = None;
        self.clear_structural_line_selection_for_reset();
        self.history.cancel_gesture();
        self.scene = restored;
        self.selected_layer = self.selected_layer.and_then(|index| {
            if self.scene.raster_layers.is_empty() {
                None
            } else {
                Some(index.min(self.scene.raster_layers.len() - 1))
            }
        });
        self.selection_state = None;
        self.reset_cursor_default();
        self.rebuild_rasters_gpu();
        self.sync_terrain_to_gpu();
        self.status_message = None;
    }

    /// Перечитывает картинки слоёв с диска и пересоздаёт все GPU-растры в
    /// порядке `scene.raster_layers`. Отсутствующие/битые файлы заменяются
    /// плейсхолдером и помечаются `image_missing`, слои не удаляются. Возвращает
    /// пути пропавших файлов. Без GPU помечает только флаги слоёв.
    pub(super) fn rebuild_rasters_gpu(&mut self) -> Vec<std::path::PathBuf> {
        let mut images = Vec::with_capacity(self.scene.raster_layers.len());
        let mut missing = Vec::new();
        for layer in &mut self.scene.raster_layers {
            match raster::load_raster(&layer.path) {
                Ok(image) => {
                    layer.image_missing = false;
                    images.push(image);
                }
                Err(_) => {
                    layer.image_missing = true;
                    missing.push(layer.path.clone());
                    images.push(raster::missing_placeholder_image());
                }
            }
        }
        if let Some(renderer) = &mut self.renderer {
            renderer.clear_rasters();
            let max_texture = renderer.max_texture_dimension();
            let opacity_enabled = self.scene.raster_opacity_enabled;
            for (layer, image) in self.scene.raster_layers.iter().zip(&images) {
                let fitted = raster::fit_image(image, max_texture);
                renderer.add_raster(
                    &fitted,
                    layer.quad_corners(),
                    layer.effective_opacity(opacity_enabled),
                    layer.visible,
                );
            }
            renderer.set_rasters_visible(self.scene.show_rasters);
        }
        self.selection_state = None;
        self.sync_selection();
        missing
    }

    /// Включает/выключает общую видимость растров; индивидуальные флаги
    /// слоёв, список и выбор не меняются.
    pub(super) fn set_rasters_visible(&mut self, visible: bool) -> PanelReply {
        self.scene.show_rasters = visible;
        if let Some(renderer) = &mut self.renderer {
            renderer.set_rasters_visible(visible);
        }
        self.reset_edit_if_target_hidden();
        Ok(self.snapshot())
    }

    /// Меняет индивидуальную видимость слоя в документе и на GPU; неверный
    /// индекс отклоняется без изменения документа, выбора и GPU.
    pub(super) fn set_raster_visible(&mut self, index: usize, visible: bool) -> PanelReply {
        if !self.scene.set_raster_layer_visible(index, visible) {
            return Err(PanelError::InvalidLayerIndex { index });
        }
        if let Some(renderer) = &mut self.renderer {
            renderer.set_raster_visible(index, visible);
        }
        self.reset_edit_if_target_hidden();
        Ok(self.snapshot())
    }

    /// Переставляет слой документа `index` на одну позицию выше (`up = true`)
    /// или ниже на сцене с синхронной перестановкой GPU-элемента. Выбор и
    /// цель активного режима редактирования остаются на том же слое; флаги
    /// видимости и параметры слоёв не меняются. Неверный индекс — ошибка;
    /// слой уже на краю порядка наложения — текущий снимок без изменений.
    pub(super) fn move_layer(&mut self, index: usize, up: bool) -> PanelReply {
        let len = self.scene.raster_layers.len();
        if index >= len {
            return Err(PanelError::InvalidLayerIndex { index });
        }
        let Some((a, b)) = raster_swap_pair(index, len, up) else {
            return Ok(self.snapshot());
        };
        self.rollback_active_raster_drag();
        self.rollback_active_baseline_drag();
        self.rollback_group_move_drag();
        let before = self.scene.clone();
        debug_assert!(self.scene.move_raster_layer(index, up));
        self.history.push(before);
        if let Some(renderer) = &mut self.renderer {
            debug_assert!(
                renderer.move_raster(index, up),
                "GPU-слои синхронны документу"
            );
        }
        self.selected_layer = match self.selected_layer {
            Some(selected) if selected == a => Some(b),
            Some(selected) if selected == b => Some(a),
            selected => selected,
        };
        if let Some(edit) = &mut self.raster_edit {
            edit.adjust_after_swap(a, b);
        }
        if let Some(placement) = &mut self.baseline_placement {
            placement.adjust_after_swap(a, b);
        }
        self.sync_selection();
        Ok(self.snapshot())
    }

    /// Выполняет команду панели с ответом через канал (см. `EngineCommand`).
    /// Успешный ответ сопровождается `request_redraw()` и событием со снимком
    /// состояния; ошибка уходит только в ответ вызвавшему.
    pub(super) fn run_panel_command(&mut self, command: EngineCommand) {
        match command {
            EngineCommand::ImportRaster { reply } => {
                let result = self.import_raster_for_panel();
                self.finish_panel_command(reply, result);
            }
            EngineCommand::SelectRaster { index, reply } => {
                let result = self.select_layer(index);
                self.finish_panel_command(reply, result);
            }
            EngineCommand::DeleteRaster { index, reply } => {
                let result = self.delete_layer(index).map(|()| self.snapshot());
                self.finish_panel_command(reply, result);
            }
            EngineCommand::SetSurfaceVisible { visible, reply } => {
                let result = self.set_surface_fill_visible(visible);
                self.finish_panel_command(reply, result);
            }
            EngineCommand::SetTerrainWireframeVisible { visible, reply } => {
                let result = self.set_wireframe_visible(visible);
                self.finish_panel_command(reply, result);
            }
            EngineCommand::BuildTerrainSurface { reply } => {
                let result = self.build_terrain_surface();
                self.finish_panel_command(reply, result);
            }
            EngineCommand::SetSurfaceGridStep { step, reply } => {
                let result = self.set_surface_grid_step(step);
                self.finish_panel_command(reply, result);
            }
            EngineCommand::SetSurfaceAboveRasters { above, reply } => {
                let result = self.set_surface_above_rasters(above);
                self.finish_panel_command(reply, result);
            }
            EngineCommand::SetSurfaceOpacity { opacity, reply } => {
                let result = self.set_surface_opacity(opacity);
                self.finish_panel_command(reply, result);
            }
            EngineCommand::SetGridVisible { visible, reply } => {
                self.scene.show_grid = visible;
                if let Some(renderer) = &mut self.renderer {
                    renderer.set_grid_visible(visible);
                }
                self.finish_panel_command(reply, Ok(self.snapshot()));
            }
            EngineCommand::SetRastersVisible { visible, reply } => {
                let result = self.set_rasters_visible(visible);
                self.finish_panel_command(reply, result);
            }
            EngineCommand::SetRasterVisible {
                index,
                visible,
                reply,
            } => {
                let result = self.set_raster_visible(index, visible);
                self.finish_panel_command(reply, result);
            }
            EngineCommand::SetRasterEditMode { kind, index, reply } => {
                let result = self.set_raster_edit_mode(kind, index);
                self.finish_panel_command(reply, result);
            }
            EngineCommand::SetBaselinePlacement { index, reply } => {
                let result = self.set_baseline_placement(index);
                self.finish_panel_command(reply, result);
            }
            EngineCommand::SetBaselineModeEnabled { enabled, reply } => {
                let result = self.set_baseline_mode_enabled(enabled);
                self.finish_panel_command(reply, result);
            }
            EngineCommand::SetBaselineOptions {
                index,
                scale,
                rotate,
                reply,
            } => {
                let result = self.set_baseline_options(index, scale, rotate);
                self.finish_panel_command(reply, result);
            }
            EngineCommand::SetGroupMoveEnabled { enabled, reply } => {
                let result = self.set_group_move_enabled(enabled);
                self.finish_panel_command(reply, result);
            }
            EngineCommand::StartGroupScale { reply } => {
                let result = self.start_group_scale();
                self.finish_panel_command(reply, result);
            }
            EngineCommand::ApplyGroupScale { meters, reply } => {
                let result = self.apply_group_scale(&meters);
                self.finish_panel_command(reply, result);
            }
            EngineCommand::MoveRasterLayer { index, up, reply } => {
                let result = self.move_layer(index, up);
                self.finish_panel_command(reply, result);
            }
            EngineCommand::SetRasterLayerOpacity {
                index,
                opacity,
                reply,
            } => {
                let result = self.set_raster_layer_opacity(index, opacity);
                self.finish_panel_command(reply, result);
            }
            EngineCommand::SetRasterOpacityEnabled { enabled, reply } => {
                let result = self.set_raster_opacity_enabled(enabled);
                self.finish_panel_command(reply, result);
            }
            EngineCommand::SaveScene { save_as, reply } => {
                let result = self.save_scene_for_panel(save_as);
                self.finish_panel_command(reply, result);
            }
            EngineCommand::LoadScene { reply } => {
                let result = self.load_scene_for_panel();
                self.finish_panel_command(reply, result);
            }
            EngineCommand::Undo { reply } => {
                let result = self.undo_operation();
                self.finish_panel_command(reply, result);
            }
            EngineCommand::Redo { reply } => {
                let result = self.redo_operation();
                self.finish_panel_command(reply, result);
            }
            EngineCommand::SetStructuralLinesVisible { visible, reply } => {
                let result = self.set_structural_lines_visible(visible);
                self.finish_panel_command(reply, result);
            }
            EngineCommand::StartStructuralLine { reply } => {
                let result = self.start_structural_line_draft();
                self.finish_panel_command(reply, result);
            }
            EngineCommand::CancelStructuralLine { reply } => {
                let result = self.cancel_structural_line_draft();
                self.finish_panel_command(reply, result);
            }
            EngineCommand::SaveStructuralLine { reply } => {
                let result = self.save_structural_line_draft();
                self.finish_panel_command(reply, result);
            }
            EngineCommand::SetStructuralLineColor { color, reply } => {
                let result = self.set_structural_line_draft_color(&color);
                self.finish_panel_command(reply, result);
            }
            EngineCommand::SaveSelectedStructuralLine { reply } => {
                let result = self.save_selected_structural_line();
                self.finish_panel_command(reply, result);
            }
            EngineCommand::DeleteSelectedStructuralLine { reply } => {
                let result = self.delete_selected_structural_line();
                self.finish_panel_command(reply, result);
            }
            EngineCommand::DeleteSelectedStructuralVertex { reply } => {
                let result = self.delete_selected_structural_vertex();
                self.finish_panel_command(reply, result);
            }
            EngineCommand::SetSelectedStructuralLineColor { color, reply } => {
                let result = self.set_selected_structural_line_color(&color);
                self.finish_panel_command(reply, result);
            }
            EngineCommand::StartStructuralLineContinuation { from_start, reply } => {
                let result = self.start_structural_line_continuation(from_start);
                self.finish_panel_command(reply, result);
            }
            EngineCommand::ExitStructuralLineContinuation { reply } => {
                let result = self.exit_structural_line_continuation();
                self.finish_panel_command(reply, result);
            }
            EngineCommand::RequestSnapshot { reply } => {
                let result = Ok(self.snapshot());
                self.finish_panel_command(reply, result);
            }
            EngineCommand::NewScene { .. } | EngineCommand::Shutdown => {
                debug_assert!(false, "асинхронные команды маршрутизируются в user_event");
            }
        }
    }

    /// Отправляет ответ вызвавшему и после успеха обновляет кадр и панель.
    pub(super) fn finish_panel_command(
        &mut self,
        reply: std::sync::mpsc::Sender<PanelReply>,
        result: PanelReply,
    ) {
        if result.is_ok() {
            self.after_scene_mutation();
        }
        // Панель могла закрыться, не дождавшись ответа: сбой отправки игнорируем.
        let _ = reply.send(result);
    }
}
